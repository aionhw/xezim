//! Simulator construction.

use super::*;
#[allow(unused_imports)]
use crate::{log_eprintln as eprintln, log_println as println};

/// §6.20.2, §25.9: what an interface header parameter holds, which decides
/// how its value is spelled in a virtual-interface type key.
#[derive(Clone, Copy, PartialEq, Eq)]
enum VifParamKind {
    Type,
    Real,
    Value,
}

impl Simulator {
    /// Register the object-scoped dynamic or queue member `scoped` in the
    /// array tables with the shape a module-scope declaration of the same
    /// form gets: a fixed tail (`T a[][N]`, `T a[][N][M]`) makes it a 2-D or
    /// N-D array whose outer dimension is the dynamic one, so `a[i][j]`
    /// names an element instead of a bit of a scalar row (§7.4.5); any other
    /// member is a 1-D collection, rows of a dynamic tail (`T a[][]`) being
    /// collections of their own once `a[i] = new[n]` sizes them.
    pub(super) fn register_dyn_member_shape(
        &mut self,
        cdef: &crate::compiler::elaborate::ElaboratedClass,
        overrides: &HashMap<String, Value>,
        prop: &str,
        scoped: &str,
        width: u32,
    ) {
        let params = super::elaborate::ParamEnv::Overlay {
            base: &self.module.parameters,
            top: overrides,
        };
        let fixed_tail: Option<Vec<(i64, i64)>> =
            cdef.dynamic_tail_properties.get(prop).and_then(|tail| {
                tail.iter()
                    .map(|d| match d {
                        crate::ast::types::UnpackedDimension::Range { left, right, .. } => {
                            let l = super::elaborate::const_eval_i64_with_params_env(
                                left,
                                Some(&params),
                            )?;
                            let r = super::elaborate::const_eval_i64_with_params_env(
                                right,
                                Some(&params),
                            )?;
                            Some((l.min(r), l.max(r)))
                        }
                        crate::ast::types::UnpackedDimension::Expression { expr, .. } => {
                            match super::elaborate::const_eval_i64_with_params_env(
                                expr,
                                Some(&params),
                            ) {
                                Some(n) if n > 0 => Some((0, n - 1)),
                                _ => None,
                            }
                        }
                        _ => None,
                    })
                    .collect()
            });
        match fixed_tail.as_deref() {
            Some([d2]) => {
                class_metadata!(self.module.arrays, remove(scoped));
                class_metadata!(
                    self.module.arrays_2d,
                    insert(scoped.to_string(), ((0, 63), *d2, width))
                );
            }
            Some(dims) if dims.len() >= 2 => {
                class_metadata!(self.module.arrays, remove(scoped));
                let mut shape = vec![(0, 63)];
                shape.extend_from_slice(dims);
                class_metadata!(
                    self.module.arrays_nd,
                    insert(scoped.to_string(), (shape, width))
                );
            }
            _ => {
                class_metadata!(
                    self.module.arrays,
                    insert(scoped.to_string(), (0, 63, width))
                );
            }
        }
    }

    pub(super) fn property_type_names_specialization(dt: Option<&DataType>) -> bool {
        matches!(dt, Some(DataType::TypeReference { name, type_args, .. })
            if type_args.is_empty() && name.scopes.iter().any(|scope| !scope.type_args.is_empty()))
    }

    /// §8.25: bind the declaring object's parameters before resolving a
    /// property named through another class's specialization.
    pub(super) fn instance_scoped_property_type(
        &self,
        cdef: &super::elaborate::ElaboratedClass,
        prop: &str,
        instance: &ClassInstance,
    ) -> Option<DataType> {
        let dt = self.class_prop_decl_type(cdef, prop)?;
        if !Self::property_type_names_specialization(Some(dt)) {
            return None;
        }
        let instance_params = instance.unslotted_props_map();
        let mut declaring_params = None;
        if cdef.name != instance.class_name.as_str()
            && let Some(values) = instance_params
        {
            let mut visible = HashSet::default();
            for scope in self.class_parameter_scopes(&cdef.name) {
                let Some(class) = self.module.classes.get(scope) else {
                    continue;
                };
                for (name, _) in class.param_defaults.iter() {
                    if visible.insert(name.as_str())
                        && let Some(value) = values.get(&format!("{scope}::{name}"))
                    {
                        declaring_params
                            .get_or_insert_with(|| values.clone())
                            .insert(name.clone(), value.clone());
                    }
                }
            }
        }
        let params = match declaring_params.as_ref().or(instance_params) {
            Some(top) => super::elaborate::ParamEnv::Overlay {
                base: &self.module.parameters,
                top,
            },
            None => super::elaborate::ParamEnv::Single(&self.module.parameters),
        };
        super::elaborate::specialized_decl_type_in(dt, &self.module, &params)
            .filter(super::elaborate::packed_specialized_type)
    }

    pub(super) fn instance_scoped_property_width(
        &self,
        cdef: &super::elaborate::ElaboratedClass,
        prop: &str,
        instance: &ClassInstance,
    ) -> Option<u32> {
        let dt = self.instance_scoped_property_type(cdef, prop, instance)?;
        let width = resolve_type_width(
            &dt,
            Some(&self.module.parameters),
            Some(&self.module.typedefs),
        );
        (width > 0).then_some(width)
    }

    /// Resolve a property's packed width from its declaration (following
    /// class-local typedefs and class/instance value parameters) when
    /// elaboration's static width may differ (inherited packed typedefs or
    /// parameter-sized ranges).
    fn resolve_prop_packed_width(
        &self,
        cdef: &crate::compiler::elaborate::ElaboratedClass,
        prop: &str,
        instance: &ClassInstance,
        spec: &Option<(String, String)>,
        params_cache: &mut Option<Option<HashMap<String, Value>>>,
    ) -> Option<u32> {
        if let Some(width) = self.instance_scoped_property_width(cdef, prop, instance) {
            return Some(width);
        }
        let raw_dt = cdef.property_types.get(prop)?;
        let decl_dt = self.class_prop_decl_type(cdef, prop)?;
        let via_typedef = !std::ptr::eq(decl_dt, raw_dt);
        let (dims, is_packed_struct) = match decl_dt {
            DataType::IntegerVector { dimensions, .. } if !dimensions.is_empty() => {
                (dimensions.as_slice(), false)
            }
            DataType::Implicit { dimensions, .. } if !dimensions.is_empty() => {
                (dimensions.as_slice(), false)
            }
            DataType::Struct(su) if su.packed && via_typedef => (su.dimensions.as_slice(), true),
            _ => return None,
        };
        let param_dependent = dims.iter().any(|d| {
            matches!(d, crate::ast::types::PackedDimension::Range { left, right, .. }
                if super::elaborate::const_eval_i64_with_params(left, None).is_none()
                    || super::elaborate::const_eval_i64_with_params(right, None).is_none())
        }) || self.packed_dims_name_class_param(&cdef.name, dims);
        if !param_dependent && !is_packed_struct && !via_typedef {
            return None;
        }
        if !param_dependent && !is_packed_struct {
            let w = super::elaborate::resolve_type_width(decl_dt, None, Some(&self.module.typedefs));
            return (w > 0).then_some(w);
        }
        let params = params_cache
            .get_or_insert_with(|| {
                let mut params: HashMap<String, Value> = HashMap::default();
                let mut cur = Some(cdef.name.as_str());
                let mut guard = 0usize;
                while let Some(cn) = cur {
                    guard += 1;
                    if guard > 64 {
                        break;
                    }
                    let Some(c) = self.module.classes.get(cn) else {
                        break;
                    };
                    for (pname, _) in c.param_defaults.iter() {
                        if let Some(v) = instance.get_unslotted_prop(pname) {
                            params.entry(pname.clone()).or_insert_with(|| v.clone());
                        }
                    }
                    // §8.25: a TYPE parameter sizes a range through `$bits`
                    // (`logic [$bits(TD)-1:0] last;`): bind it to a value
                    // whose width is that of the concrete type this
                    // specialization selects, so the range folds against
                    // the instance actually being built.
                    for tp in c.type_param_names.iter() {
                        if params.contains_key(tp) {
                            continue;
                        }
                        let owned = if let Some((base, signature)) = spec
                            && base != cn
                            && let Some(sig) = self.ancestor_spec(base, signature, cn)
                        {
                            Some((cn.to_string(), sig))
                        } else {
                            spec.clone()
                        };
                        let bound = self
                            .resolve_type_param_with(tp, &owned)
                            .or_else(|| self.resolve_type_param_binding(tp));
                        if let Some(w) =
                            bound.as_deref().and_then(|b| self.concrete_type_width(b))
                        {
                            params.insert(tp.clone(), Value::from_u64(u64::from(w), w));
                        }
                    }
                    cur = c.extends.as_deref();
                }
                (!params.is_empty()).then_some(params)
            })
            .as_ref();
        if param_dependent && params.is_none() {
            return None;
        }
        let env_opt = params.map(|p| super::elaborate::ParamEnv::Overlay {
            base: &self.module.parameters,
            top: p,
        });
        if param_dependent
            && !dims.iter().all(|d| match d {
                crate::ast::types::PackedDimension::Range { left, right, .. } => {
                    super::elaborate::const_eval_i64_with_params_env(left, env_opt.as_ref())
                        .is_some()
                        && super::elaborate::const_eval_i64_with_params_env(
                            right,
                            env_opt.as_ref(),
                        )
                        .is_some()
                }
                _ => true,
            })
        {
            return None;
        }
        let w = match env_opt {
            Some(env) => super::elaborate::resolve_type_width_env(
                decl_dt,
                Some(&env),
                Some(&self.module.typedefs),
            ),
            None => {
                super::elaborate::resolve_type_width(decl_dt, None, Some(&self.module.typedefs))
            }
        };
        (w > 0).then_some(w)
    }

    /// Shallow copy constructor: clone `src_handle`'s instance (scalar
    /// properties plus instance-scoped queue/assoc members) into a fresh heap
    /// object. Returns the new handle.
    pub(super) fn copy_construct(&mut self, src_handle: usize) -> Value {
        let src_inst = match self.heap.get(src_handle) {
            Some(Some(i)) => i.clone(),
            _ => return Value::zero(32),
        };
        let class_name = src_inst.class_name.to_string();
        let new_handle = self.heap.push(Some(src_inst));
        if self.has_extra_class_colls {
            self.rewrite_cloned_extra_compounds(src_handle, new_handle);
        }
        // Walk the class hierarchy to clone instance-scoped collections.
        let mut classes = Vec::new();
        let mut cur = Some(class_name);
        while let Some(cn) = cur {
            if let Some(cd) = self.module.classes.get(&cn).cloned() {
                cur = cd.extends.clone();
                classes.push(cd);
            } else {
                break;
            }
        }
        let mut seen_props: HashSet<String> = HashSet::default();
        // §8.14: the names the more derived classes declare.
        let mut hidden: HashSet<&str> = HashSet::default();
        for cd in &classes {
            // §8.12 item 2: "The object handle of an embedded covergroup shall
            // be set to null in the new object."
            let base = cd.name.split('#').next().unwrap_or(&cd.name);
            for (prop, sig) in cd.properties.iter() {
                let is_first = seen_props.insert(prop.clone());
                if sig.type_name.as_deref() == Some(prop)
                    && self
                        .module
                        .covergroups
                        .contains_key(&format!("{}::{}", base, prop))
                {
                    let key = if is_first {
                        prop.clone()
                    } else {
                        format!("{}::{}", cd.name, prop)
                    };
                    if let Some(Some(inst)) = self.heap.get_mut(new_handle) {
                        if inst.contains_prop(&key) {
                            inst.write_prop(&key, Value::zero(32));
                        }
                    }
                }
            }
            for (prop, &(w, max)) in cd.queue_properties.iter() {
                if !Self::coll_decl_live(&cd.name, prop, &hidden) {
                    continue;
                }
                if self
                    .heap
                    .get(new_handle)
                    .and_then(|o| o.as_deref())
                    .and_then(|inst| inst.coll_slot_def(prop))
                    .is_some_and(|(_, d)| {
                        matches!(
                            d.kind,
                            CollSlotKind::Queue { .. } | CollSlotKind::DynArray { .. }
                        )
                    })
                    // Per-object `extra`-routed plain 1-D property (see
                    // `class_prop_extra_seq_1d`): `src_inst.clone()` already
                    // cloned its `extra` metadata and `VecDeque<Value>` in
                    // place, so the global owned-table teardown/rebuild below
                    // is skipped.
                    || self
                        .heap
                        .get(new_handle)
                        .and_then(|o| o.as_deref())
                        .and_then(|inst| inst.extra_coll(prop))
                        .is_some_and(|ec| {
                            !ec.rows_external
                                && matches!(
                                    ec.kind,
                                    Some(super::class_state::StructCollKind::Queue)
                                        | Some(super::class_state::StructCollKind::Dynamic)
                                )
                        })
                    // Per-object `extra`-routed dynamic-of-assoc parent (see
                    // `class_prop_dyn_of_assoc_parent`, `rows_external &&
                    // rows_assoc`): `src_inst.clone()` already cloned the parent
                    // counter and every assoc element row in place, so the
                    // global owned-table teardown/rebuild below is skipped.
                    || self
                        .heap
                        .get(new_handle)
                        .and_then(|o| o.as_deref())
                        .and_then(|inst| inst.extra_coll(prop))
                        .is_some_and(|ec| {
                            ec.rows_external
                                && ec.rows_assoc
                                && matches!(
                                    ec.kind,
                                    Some(super::class_state::StructCollKind::Dynamic)
                                )
                        })
                    // Per-object `extra`-routed fixed-of-collection (Category A)
                    // or multi-dim dynamic/queue-of-collection (Category B)
                    // parent: `src_inst.clone()` already cloned the parent and
                    // any materialized element rows in place (their `Compound`
                    // names were moved to the copy above).
                    || self
                        .heap
                        .get(new_handle)
                        .and_then(|o| o.as_deref())
                        .and_then(|inst| {
                            let root = prop.split('[').next().unwrap_or(prop);
                            inst.extra_coll(root)
                        })
                        .is_some_and(|ec| {
                            matches!(ec.kind, Some(super::class_state::StructCollKind::Fixed))
                                || (ec.rows_external
                                    && !ec.tail_levels.is_empty()
                                    && matches!(
                                        ec.kind,
                                        Some(
                                            super::class_state::StructCollKind::Dynamic
                                                | super::class_state::StructCollKind::Queue
                                        )
                                    ))
                        })
                {
                    // Slotted 1-D sequence: `src_inst.clone()` already cloned
                    // `ObjectCollection::Seq(VecDeque<Value>)` in place.
                    continue;
                }
                let s_name = format!("{}#{}", src_handle, prop);
                let n_name = format!("{}#{}", new_handle, prop);
                if self.signed_class_colls.contains(&s_name) {
                    class_metadata!(self.signed_class_colls, insert(n_name.clone()));
                }
                if cd.queue_property_names.contains(prop) || self.has_queue_var(&s_name)
                {
                    class_metadata!(self.module.queue_vars, insert(n_name.clone()));
                }
                class_metadata!(self.module.dynamic_arrays, insert(n_name.clone()));
                if let Some(&t) = self.module.arrays_2d.get(&s_name) {
                    class_metadata!(self.module.arrays_2d, insert(n_name.clone(), t));
                } else if let Some(t) = self.module.arrays_nd.get(&s_name).cloned() {
                    class_metadata!(self.module.arrays_nd, insert(n_name.clone(), t));
                } else {
                    class_metadata!(self.module.arrays, insert(n_name.clone(), (0, 63, w)));
                }
                if let Some(m) = max {
                    class_metadata!(self.module.queue_max_sizes, insert(n_name.clone(), m));
                }
                let sz = self.get_queue_size(&s_name);
                self.set_queue_size(&n_name, sz);
                for i in 0..sz {
                    if let Some(v) = self.get_signal_value_by_name(&format!("{}[{}]", s_name, i)) {
                        self.set_signal_value_by_name(&format!("{}[{}]", n_name, i), v);
                    }
                }
                // §8.12/§7.4.5: rows of a dynamic outer dimension over unpacked
                // arrays (`a[i][j]`, a dynamic row's own size) are copied too,
                // each dynamic row registered under the copy.
                if cd.dynamic_tail_properties.contains_key(prop) {
                    for k in self.sig_keys_with_elem_prefix(&format!("{}[", s_name)) {
                        let Some(v) = self.sig_get(&k).cloned() else {
                            continue;
                        };
                        let nk = format!("{}{}", n_name, &k[s_name.len()..]);
                        if let Some(row) = k.strip_suffix(".size") {
                            let nrow = format!("{}{}", n_name, &row[s_name.len()..]);
                            if self.has_dynamic_array(row) {
                                class_metadata!(self.module.dynamic_arrays, insert(nrow.clone()));
                            }
                            if let Some(t) = self.array_bounds_opt(row) {
                                class_metadata!(self.module.arrays, insert(nrow, t));
                            }
                        }
                        self.sig_insert(nk, v);
                    }
                }
            }
            for (prop, &is_str) in cd.assoc_properties.iter() {
                if !Self::coll_decl_live(&cd.name, prop, &hidden) {
                    continue;
                }
                let root = prop.split('[').next().unwrap_or(prop);
                let extra_kind = self
                    .heap
                    .get(new_handle)
                    .and_then(|o| o.as_deref())
                    .and_then(|inst| inst.extra_coll(root))
                    .and_then(|ec| {
                        (ec.rows_external && (ec.rows_assoc || !ec.tail_levels.is_empty()))
                            .then_some(ec.kind)
                            .flatten()
                    });
                if matches!(
                    extra_kind,
                    Some(
                        super::class_state::StructCollKind::Assoc
                            | super::class_state::StructCollKind::Fixed
                            | super::class_state::StructCollKind::Dynamic
                            | super::class_state::StructCollKind::Queue
                    )
                ) {
                    // Per-object `extra`-routed assoc-of-assoc (Category C) or
                    // fixed-of-assoc (Category A): `src_inst.clone()` already
                    // cloned the parent and every nested row in `extra`, and
                    // their `Compound` names were moved to the copy above.
                    continue;
                }
                let s_name = format!("{}#{}", src_handle, prop);
                let n_name = format!("{}#{}", new_handle, prop);
                let slotted = self
                    .heap
                    .get(new_handle)
                    .and_then(|o| o.as_deref())
                    .and_then(|inst| inst.coll_slot_def(prop))
                    .is_some_and(|(_, d)| matches!(d.kind, CollSlotKind::Assoc { .. }));
                if !slotted {
                    class_metadata!(
                        self.module.associative_arrays,
                        insert(n_name.clone(), is_str)
                    );
                }
                if let Some(&kw) = self.module.assoc_index_widths.get(&s_name) {
                    class_metadata!(self.module.assoc_index_widths, insert(n_name.clone(), kw));
                }
                if slotted {
                    let s_pre = format!("{}[", s_name);
                    let has_compound = self
                        .assoc_table(&s_name)
                        .is_some_and(|t| {
                            t.entries
                                .values()
                                .any(|e| matches!(e, super::assoc_store::AssocEntry::Compound(_)))
                        });
                    let has_legacy_rows = self.sig_any_key_with_prefix(&s_pre);
                    // §7.9.11: a runtime `default:` rides the per-object
                    // AssocTable's evaluated_default (copied by src_inst.clone()),
                    // so only a declaration-level default expression forces the
                    // slow copy path.
                    let has_ext_default = self.module.assoc_defaults.contains_key(&s_name);
                    if !has_compound && !has_legacy_rows && !has_ext_default {
                        // Fast path: `src_inst.clone()` already copied the per-object
                        // `AssocTable` (including `evaluated_default`) in place.
                        continue;
                    }
                    // Clear the cloned slot on `new_handle` before `copy_assoc_entries`
                    // runs `assoc_clear`, so cloned `Compound` prefixes pointing at
                    // `src_handle` are never swept from the source object.
                    if let Some(Some(inst)) = self.heap.get_mut(new_handle)
                        && let Some((slot, _)) = inst.coll_slot_def(prop)
                    {
                        inst.take_assoc_coll(slot);
                    }
                }
                // Preserve row registrations for nested queue/dynamic-array rows before copying.
                let s_pre = format!("{}[", s_name);
                let row_metas: Vec<(String, bool, Option<(i64, i64, u32)>)> = self.sig_keys_with_elem_prefix(&s_pre)
                    .into_iter()
                    .filter_map(|k| {
                        let rest = &k[s_pre.len()..];
                        let row = rest.strip_suffix(".size")?;
                        let srow = format!("{s_pre}{row}");
                        Some((
                            format!("{n_name}[{row}"),
                            self.has_dynamic_array(&srow),
                            self.array_bounds_opt(&srow),
                        ))
                    })
                    .collect();
                self.copy_assoc_entries(&n_name, &s_name);
                for (nrow, is_dyn, arr_t) in row_metas {
                    if is_dyn {
                        class_metadata!(self.module.dynamic_arrays, insert(nrow.clone()));
                    }
                    if let Some(t) = arr_t {
                        class_metadata!(self.module.arrays, insert(nrow, t));
                    }
                }
            }
            // §8.12: a shallow copy copies every property's value — a fixed
            // array member too. Its elements live outside the instance map
            // (`<handle>#arr[i]`), so the copy had no storage at all and read
            // back 32-bit zeros.
            for prop in cd
                .array_properties
                .keys()
                .chain(cd.array_nd_properties.keys())
            {
                if !Self::coll_decl_live(&cd.name, prop, &hidden) {
                    continue;
                }
                if self
                    .heap
                    .get(new_handle)
                    .and_then(|o| o.as_deref())
                    .is_some_and(|inst| {
                        inst.coll_slot_def(prop)
                            .is_some_and(|(_, d)| matches!(d.kind, CollSlotKind::Fixed1D { .. }))
                            || inst.extra_coll(prop).is_some_and(|ec| {
                                matches!(
                                    ec.kind,
                                    Some(
                                        super::class_state::StructCollKind::Fixed
                                            | super::class_state::StructCollKind::FixedScalar
                                    )
                                )
                            })
                    })
                {
                    // Slotted 1-D fixed array or `extra`-routed Category A
                    // fixed-of-collection: `src_inst.clone()` already cloned
                    // the collection and any materialized rows in place.
                    continue;
                }
                let s_name = format!("{}#{}", src_handle, prop);
                let n_name = format!("{}#{}", new_handle, prop);
                if let Some(t) = self.array_bounds_opt(&s_name) {
                    class_metadata!(self.module.arrays, insert(n_name.clone(), t));
                }
                if let Some(&t) = self.module.arrays_2d.get(&s_name) {
                    class_metadata!(self.module.arrays_2d, insert(n_name.clone(), t));
                }
                if let Some(t) = self.module.arrays_nd.get(&s_name).cloned() {
                    class_metadata!(self.module.arrays_nd, insert(n_name.clone(), t));
                }
                for k in self.sig_keys_with_elem_prefix(&format!("{}[", s_name)) {
                    let Some(v) = self.sig_get(&k).cloned() else {
                        continue;
                    };
                    let nk = format!("{}{}", n_name, &k[s_name.len()..]);
                    if let Some(w) = self.width_get(&k) {
                        self.widths.insert(nk.clone(), w);
                    }
                    self.sig_insert(nk, v);
                }
            }
            hidden.extend(cd.properties.keys().map(String::as_str));
        }
        // §8.12: an object's contents include its `rand_mode` and
        // `constraint_mode` state (§18.6). `rand_mode(0)`/`constraint_mode(0)`
        // record the disabled member/constraint names keyed by handle, so a
        // shallow copy must re-key them to the new object's handle.
        if let Some(disabled) = self.rand_mode_disabled.get(&src_handle).cloned() {
            self.rand_mode_disabled.insert(new_handle, disabled);
        }
        if let Some(disabled) = self.constraint_mode_disabled.get(&src_handle).cloned() {
            self.constraint_mode_disabled.insert(new_handle, disabled);
        }
        // §8.12 / §18.4/§18.14: a shallow copy captures the source's RNG stream
        // and randc / dist schedule state so the copy randomizes exactly like the
        // source from its current position. As the reference simulator does, both
        // the source and the copy then hold private per-object streams at the
        // same position: the source leaves the caller/process stream and the copy
        // starts from the same state, so later interleaved `randomize()` calls on
        // the two objects stay in lockstep.
        let src_stream = if let Some(&h) = self
            .obj_rng
            .get(&src_handle)
            .or_else(|| self.obj_default_rng.get(&src_handle))
        {
            h
        } else {
            // Replicate `cur_rng()` precedence: innermost object on the
            // randomize stack that owns a stream, else the process stream.
            match self
                .obj_rng_stack
                .iter()
                .rev()
                .copied()
                .find(|h| self.obj_rng.contains_key(h))
            {
                Some(h) => self.obj_rng[&h],
                None => *self.process_rng(self.current_pid),
            }
        };
        self.obj_rng.insert(src_handle, src_stream);
        self.obj_rng.insert(new_handle, src_stream);
        // Clone (not move) each per-instance randc/dist schedule to the copy.
        let src_keys: Vec<(usize, String)> = self
            .randc_used
            .keys()
            .chain(self.randc_pending.keys())
            .chain(self.dist_decks.keys())
            .filter(|(h, _)| *h == src_handle)
            .cloned()
            .collect();
        for (_, name) in src_keys {
            let src_key = (src_handle, name.clone());
            let dst_key = (new_handle, name);
            if let Some(v) = self.randc_used.get_mut(&src_key).cloned() {
                self.randc_used.insert(dst_key.clone(), v);
            }
            if let Some(v) = self.randc_pending.get_mut(&src_key).cloned() {
                self.randc_pending.insert(dst_key.clone(), v);
            }
            if let Some(v) = self.dist_decks.get_mut(&src_key).cloned() {
                self.dist_decks.insert(dst_key, v);
            }
        }
        let wide_src: Vec<(usize, String)> = self
            .randc_wide
            .keys()
            .filter(|(h, _)| *h == src_handle)
            .cloned()
            .collect();
        for (_, name) in wide_src {
            if let Some(v) = self.randc_wide.get(&(src_handle, name.clone())).copied() {
                self.randc_wide.insert((new_handle, name), v);
            }
        }
        let wide_pend: Vec<(usize, String)> = self
            .randc_wide_pending
            .keys()
            .filter(|(h, _)| *h == src_handle)
            .cloned()
            .collect();
        for (_, name) in wide_pend {
            if let Some(v) =
                self.randc_wide_pending
                    .get(&(src_handle, name.clone()))
                    .cloned()
            {
                self.randc_wide_pending.insert((new_handle, name), v);
            }
        }
        let picked: Vec<String> = self
            .dist_picked_once
            .iter()
            .filter(|(h, _)| *h == src_handle)
            .map(|(_, n)| n.clone())
            .collect();
        for name in picked {
            if self.dist_picked_once.contains(&(src_handle, name.clone())) {
                self.dist_picked_once.insert((new_handle, name));
            }
        }
        // §8.12: instance handles are copied, so a live virtual-interface
        // binding of the source object is shared by the copy. A declared
        // `virtual I vi` property binds in `virtual_iface_bindings` keyed by
        // (handle, prop); a type-parameterized vif property (`T vi` where T
        // is `virtual I`) binds in `prop_vif_bindings` keyed by handle.
        // Re-key each binding to the copy's handle so reads/writes through it
        // resolve to the same interface instance.
        let src_vifs: Vec<((usize, String), (String, Option<String>))> = self
            .virtual_iface_bindings
            .iter_mut()
            .filter(|((h, _), _)| *h == src_handle)
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        for ((_, prop), binding) in src_vifs {
            self.virtual_iface_bindings
                .insert((new_handle, prop), binding);
        }
        if let Some(bindings) = self.prop_vif_bindings.get(&src_handle).cloned() {
            self.prop_vif_bindings.insert(new_handle, bindings);
        }
        Value::from_u64(new_handle as u64, 32)
    }

    /// §8.12: rewrite the cloned `AssocEntry::Compound` row names in
    /// `extra` from `{src_handle}#` to `{new_handle}#` wherever the row is
    /// itself one of the copy's per-object collections, so a `delete` or
    /// write through the copy reaches the copy's row and not the source
    /// object's. Covers every per-object parent: dynamic, queue, fixed and
    /// associative properties and struct-member collections alike.
    fn rewrite_cloned_extra_compounds(&mut self, src_handle: usize, new_handle: usize) {
        let src_pre = format!("{}#", src_handle);
        let new_pre = format!("{}#", new_handle);
        if let Some(Some(inst)) = self.heap.get_mut(new_handle)
            && let Some(colls) = inst.collections.as_deref_mut()
        {
            let rows: HashSet<String> = colls.extra.keys().cloned().collect();
            for ec in colls.extra.values_mut() {
                if let super::class_state::ObjectCollection::Assoc(table) = &mut ec.data {
                    for entry in table.entries.values_mut() {
                        if let super::assoc_store::AssocEntry::Compound(p) = entry
                            && let Some(rel) = p.strip_prefix(&src_pre)
                            && rows.contains(rel)
                        {
                            *p = format!("{}{}", new_pre, rel);
                        }
                    }
                }
            }
        }
    }

    /// Extract the leaf identifier name from a type-argument expression
    /// (e.g. `Base` from the `#(Base)` specialization arg). Returns None for
    /// non-identifier type args (literals, complex type exprs, etc.).
    pub(super) fn leaf_ident_name(e: &Expression) -> Option<String> {
        match &e.kind {
            ExprKind::Ident(h) => h.path.last().map(|s| s.name.name.clone()),
            // A package-scoped name (`pk::pkt_t`, `pkg::MyClass`) parses as a
            // MemberAccess, not a multi-segment Ident. A class-specialization
            // scoped type (`box#(PX)::item_t`, #1771) must retain its canonical
            // specialization prefix rather than collapsing to `item_t`.
            ExprKind::MemberAccess(bx_member_access) => {let (expr, member) = (&bx_member_access.expr, &bx_member_access.member);
                if matches!(&expr.kind, ExprKind::Specialization(_))
                    && let Some(scope_frag) = Self::leaf_ident_name(expr)
                {
                    Some(format!("{}::{}", scope_frag, member.name))
                } else {
                    Some(member.name.clone())
                }
            }
            // A NAMED type connection carries its argument as a TypeLiteral
            // (`.T(int)`, `.T(logic [63:0])`). Render it to the same textual
            // form a type-parameter DEFAULT uses, so both routes name the type
            // identically.
            ExprKind::TypeLiteral(dt) => crate::elaborate::data_type_to_spec_fragment(dt),
            // A SPECIALIZED class name `C#(int)` used as a type argument.
            // Render the full `base#(args)` string (whitespace-normalized to
            // match `current_spec`/`extract_spec_from_string`), so the
            // recorded type binding can later drive a `T obj; obj = new()`
            // construction of the SPECIALIZED class — not just the base.
            ExprKind::Specialization(bx_specialization) => {let (base, type_args_text) = (&bx_specialization.base, &bx_specialization.type_args_text);
                let bn = Self::leaf_ident_name(base)?;
                Some(format!(
                    "{}#({})",
                    bn,
                    Self::normalize_spec_ws(type_args_text)
                ))
            }
            _ => None,
        }
    }

    /// True when a `#(...)` specialization argument is DEFINITELY a type
    /// name (§8.25): a bare single-segment identifier naming a built-in
    /// type keyword, a declared class, or a typedef. A literal / operator
    /// expression / call is never a type; a bare identifier that names a
    /// variable or constant is a value.
    pub(super) fn is_definite_type_arg(&self, e: &Expression) -> bool {
        // A NAMED type connection parses its builtin-type argument as a
        // TypeLiteral (`.T(int)` -> TypeLiteral), where the positional form
        // yields a bare Ident. Without this arm the literal counted as a VALUE
        // arg, so every later type arg shifted one type-parameter slot to the
        // left — `#(.T(int), .C(other))` bound `T <- other` and left `C`
        // unbound entirely.
        if matches!(&e.kind, ExprKind::TypeLiteral(_)) {
            return true;
        }
        if let ExprKind::Ident(h) = &e.kind {
            if h.path.is_empty() || h.path.iter().any(|s| !s.selects.is_empty()) {
                return false;
            }
            let n = h.path[h.path.len() - 1].name.name.as_str();
            if h.path.len() == 1 {
                return atom_type_keyword_width(n).is_some()
                    || n == "string"
                    || self.module.classes.contains_key(n)
                    || self.module.typedefs.contains_key(n)
                    || self.resolve_type_param_binding(n).is_some();
            }
            // A PACKAGE-SCOPED type name (`pk::pkt_t`) is still a type
            // argument. Only the leaf is checked, and only against declared
            // classes/typedefs — a scoped CONSTANT (`pk::WIDTH`) resolves to
            // neither and stays a value argument. Without this a scoped type
            // arg was classified as a value, so it was matched against the
            // value parameters and dropped, leaving the type parameter unbound.
            return self.is_known_type_leaf(n);
        }
        // `pk::pkt_t` parses as a MemberAccess over the package name, so the
        // multi-segment Ident arm above never sees it. `box#(PX)::item_t`
        // (#1771) parses as a MemberAccess over a Specialization.
        if let ExprKind::MemberAccess(bx_member_access1) = &e.kind {let (expr, member) = (&bx_member_access1.expr, &bx_member_access1.member);
            if matches!(&expr.kind, ExprKind::Ident(h)
                if h.path.len() == 1 && h.path[0].selects.is_empty())
            {
                return self.is_known_type_leaf(&member.name);
            }
            if let ExprKind::Specialization(bx_specialization1) = &expr.kind {let base = &bx_specialization1.base;
                let cls_leaf = match &base.kind {
                    ExprKind::Ident(h) => h.path.last().map(|s| s.name.name.as_str()),
                    ExprKind::MemberAccess(bx_member_access2) => { let m = &bx_member_access2.member; Some(m.name.as_str()) },
                    _ => None,
                };
                if cls_leaf.is_some_and(|c| self.module.classes.contains_key(c)) {
                    return self.is_known_type_leaf(&member.name);
                }
            }
        }
        // A SPECIALIZED class name used as a type argument — `C#(int)` in
        // `registry#(C#(int))` (`object_registry#(impl#(bitstream))`).
        // The bare Ident / MemberAccess arms above only see unspecialized names;
        // without this the specialized arg was classed as a VALUE, breaking positional
        // parameter binding — the type param went unbound and silently fell
        // back to its declared default, so a later `T obj; obj = new()` built
        // the default class instead of the specialized one.
        if let ExprKind::Specialization(bx_specialization2) = &e.kind {let base = &bx_specialization2.base;
            let leaf = match &base.kind {
                ExprKind::Ident(h) => h.path.last().map(|s| s.name.name.as_str()),
                ExprKind::MemberAccess(bx_member_access3) => { let member = &bx_member_access3.member; Some(member.name.as_str()) },
                _ => None,
            };
            if let Some(n) = leaf {
                return self.is_known_type_leaf(n);
            }
        }
        false
    }

    /// True when `n` names a declared class or typedef — the leaf test shared
    /// by the scoped-type-argument arms of `is_definite_type_arg`.
    pub(super) fn is_known_type_leaf(&self, n: &str) -> bool {
        self.module.classes.contains_key(n)
            || self.module.typedefs.contains_key(n)
            || self.module.typedef_types.contains_key(n)
    }

    /// Map a specialization's `#(...)` argument list onto the class's
    /// parameters by NAME (§8.25). Positional lists map by slot in
    /// `param_order` (type and value parameters interleave in declaration
    /// order). A named connection (`.W(32)`) arrives as a `NamedArg` and
    /// binds by its name. A list whose names were dropped (a cache written
    /// before the parser kept them) is recovered structurally: A.4.1.1 requires
    /// a list to be all-named or all-positional, so if any slot is
    /// kind-inconsistent (a value expression on a TYPE-parameter slot, or a
    /// definite type name on a value-parameter slot) the list must have been
    /// named — pair type-name args with TYPE params and value exprs with
    /// VALUE params, each in declaration order.
    pub(super) fn class_param_arg_map(
        &self,
        class_def: &crate::compiler::elaborate::ElaboratedClass,
        ta: &[Expression],
    ) -> HashMap<String, Expression> {
        // `param_order` is serde-defaulted: a compiled module cached by an
        // older xezim has it empty. Reconstruct the legacy assumption
        // (value params first, type params after) so those caches keep
        // binding the way they used to.
        let legacy_order: Vec<String>;
        let order: &[String] = if class_def.param_order.is_empty()
            && !(class_def.param_defaults.is_empty() && class_def.type_param_names.is_empty())
        {
            legacy_order = class_def
                .param_defaults
                .iter()
                .map(|(n, _)| n.clone())
                .chain(class_def.type_param_names.iter().cloned())
                .collect();
            &legacy_order
        } else {
            &class_def.param_order
        };
        // §8.25 named assignments (`#(.W(5))`) carry their parameter's name:
        // bind each by that name, whatever its position.
        if ta
            .iter()
            .any(|a| matches!(a.kind, ExprKind::NamedArg(_)))
        {
            let mut map: HashMap<String, Expression> = HashMap::default();
            for (i, arg) in ta.iter().enumerate() {
                match &arg.kind {
                    ExprKind::NamedArg(bx_named_arg) => {let (name, expr) = (&bx_named_arg.name, &bx_named_arg.expr);
                        if let Some(x) = expr {
                            if order.iter().any(|p| *p == name.name) {
                                map.insert(name.name.clone(), (**x).clone());
                            }
                        }
                    }
                    _ => {
                        if let Some(p) = order.get(i) {
                            map.insert(p.clone(), arg.clone());
                        }
                    }
                }
            }
            return map;
        }
        let is_type_param = |n: &str| class_def.type_param_names.iter().any(|t| t == n);
        // Kind-consistency scan: positional unless some slot mismatches.
        let mut positional = true;
        for (i, arg) in ta.iter().enumerate() {
            let Some(pname) = order.get(i) else { break };
            if is_type_param(pname) {
                // A type arg is always a bare identifier (possibly a class
                // not yet checked as definite); anything else is a value.
                // A package-scoped name counts too, but only when it really
                // resolves to a type — `pk::pkt_t` is a type argument while
                // `pk::WIDTH` is a value.
                let ident_ok = matches!(&arg.kind, ExprKind::Ident(h)
                    if h.path.len() == 1 && h.path[0].selects.is_empty())
                    || self.is_definite_type_arg(arg);
                if !ident_ok {
                    positional = false;
                    break;
                }
            } else if self.is_definite_type_arg(arg) {
                positional = false;
                break;
            }
        }
        let mut map: HashMap<String, Expression> = HashMap::default();
        if positional {
            for (i, arg) in ta.iter().enumerate() {
                if let Some(pname) = order.get(i) {
                    map.insert(pname.clone(), arg.clone());
                }
            }
        } else {
            let type_params: Vec<&String> = order.iter().filter(|n| is_type_param(n)).collect();
            let value_params: Vec<&String> = order.iter().filter(|n| !is_type_param(n)).collect();
            let (mut ti, mut vi) = (0usize, 0usize);
            for arg in ta {
                if self.is_definite_type_arg(arg) {
                    if let Some(p) = type_params.get(ti) {
                        map.insert((*p).clone(), arg.clone());
                        ti += 1;
                    }
                } else if let Some(p) = value_params.get(vi) {
                    map.insert((*p).clone(), arg.clone());
                    vi += 1;
                }
            }
        }
        map
    }

    /// Resolve a class TYPE-parameter name through the current `this`
    /// instance's recorded bindings. Returns the concrete class name if `tn`
    /// is a type parameter bound on the active instance (e.g. `T -> Base`
    /// inside a `Mk#(Base)` method), else None (so a plain class name passes
    /// through unchanged at the call site).
    pub(super) fn resolve_type_param_binding(&self, tn: &str) -> Option<String> {
        // §13.5: an actual argument is evaluated in the CALLER's scope.
        // The callee specialization is already bound while its arguments
        // are evaluated (`db::f(T'(x))` inside `seq#(logic [63:0])`), so
        // a type parameter the caller class declares resolves against
        // the caller's specialization on the scope stack, not against
        // a same-named parameter of the callee (`db`'s `T = int`
        // truncated the argument to 32 bits).
        if let Some(caller) = self.arg_scope_caller_spec() {
            let declares = {
                let entry = self.spec_entry_cow(&caller.0, &caller.1).into_owned();
                let mut cur = Some(entry.as_str());
                let mut found = false;
                for _ in 0..64 {
                    let Some(cd) = cur.and_then(|c| self.module.classes.get(c)) else {
                        break;
                    };
                    if cd.type_param_names.iter().any(|t| t == tn) {
                        found = true;
                        break;
                    }
                    cur = cd.extends.as_deref();
                }
                found
            };
            if declares
                && let Some(v) = self.resolve_type_param_with(tn, &Some(caller))
            {
                return Some(v);
            }
        }
        self.resolve_type_param_with(tn, &self.current_spec)
    }

    /// The caller specialization whose scope an expression is being
    /// evaluated in, when that is not the active specialization's own
    /// body: while a call's actual arguments are evaluated the callee
    /// specialization is already bound as `current_spec`, the caller's
    /// sits on `spec_scope_stack`, and the lexical class context is
    /// still the caller's class (§13.5). Inside the callee's body the
    /// lexical context is the callee's defining class — the active
    /// specialization's class or an ancestor of it (an inherited
    /// method) — and this returns None, so the active specialization
    /// governs. A nested class's lexical context is inside its outer
    /// class's scope.
    pub(super) fn arg_scope_caller_spec(&self) -> Option<(String, String)> {
        let ctx = self.class_context_stack.last().and_then(|c| c.as_deref())?;
        let (base, sig) = self.current_spec.as_ref()?;
        let entry = self.spec_entry_cow(base, sig);
        if entry.as_ref() == ctx || self.class_is_a(&entry, ctx) {
            return None;
        }
        self.spec_scope_stack
            .iter()
            .rev()
            .find(|(cb, cs)| {
                let ce = self.spec_entry_cow(cb, cs);
                ce.as_ref() == ctx
                    || self.class_is_a(&ce, ctx)
                    || self.class_is_a(ctx, &ce)
                    || ctx
                        .strip_prefix(ce.as_ref())
                        .is_some_and(|rest| rest.starts_with("::"))
            })
            .cloned()
    }

    /// Resolve a class VALUE parameter `name` from the active specialization
    /// (`current_spec`). This is the value-param counterpart of
    /// [`resolve_type_param_with`] (which handles TYPE params): a static
    /// method such as `registry#(T,"base_class")::get_type_name()`
    /// references the string value parameter `Tname`, but no instance is
    /// constructed for a static call, so the binding only exists in the
    /// specialization's argument list. Without this, the bare identifier fell
    /// through to the class default value (e.g. `<unknown>`) instead of the
    /// specialized value (`base_class`), so the factory's type-name lookup and
    /// `is_type_registered` always failed.
    ///
    /// Returns None when no specialization is active or `name` is not a value
    /// parameter (type parameters are handled by `resolve_type_param_with`).
    /// `module.parameters` overlaid with the ACTIVE class specialization's
    /// value parameters, or `None` when no class spec is active (the caller
    /// then uses `module.parameters` directly, so the common path is free).
    /// If `dt` names a TYPE PARAMETER of the active class specialization and
    /// that parameter is using its DEFAULT, return the default's declared
    /// type so the caller can size it against the current value parameters.
    /// Returns None for an explicitly-bound type param (the binding is
    /// already a concrete type name) or outside a class.
    pub(super) fn class_type_param_default(
        &self,
        dt: &crate::ast::types::DataType,
    ) -> Option<crate::ast::types::DataType> {
        use crate::ast::types::DataType;
        let DataType::TypeReference { name, .. } = dt else {
            return None;
        };
        let tn = name.name.name.as_str();
        let (base, sig) = self.current_spec.as_ref()?;
        let cd = self.module.classes.get(base)?;
        if !cd.type_param_names.iter().any(|t| t == tn) {
            return None;
        }
        // An EXPLICIT binding wins — decided by slot in the specialization's
        // argument list, not by `resolve_type_param_binding` (which falls back
        // to the default fragment and so cannot tell the two apart). Only a
        // type param left at its default is resolved from the default AST.
        if let Some(idx) = cd.param_order.iter().position(|p| p == tn) {
            let frags = Self::split_spec_args(sig);
            if let Some(f) = frags.get(idx).map(|f| f.trim()).filter(|f| !f.is_empty()) {
                // An unspecified type param is filled in with its own default
                // FRAGMENT, which is lossy for a parameterized type (`logic
                // [W-1:0]` renders as `logic`). Matching that fragment means
                // the default is in force, so prefer the exact default AST;
                // anything else is an explicit binding and wins.
                let is_default_frag = cd
                    .type_param_defaults
                    .iter()
                    .any(|(n, d)| n == tn && d.trim() == f);
                if !is_default_frag {
                    return None;
                }
            }
        }
        cd.type_param_default_types
            .iter()
            .find(|(n, _)| n == tn)
            .map(|(_, d)| d.clone())
    }

    /// The design parameters with `spec` (`class_spec_value_params`) laid
    /// over them, borrowed: copying the design's whole parameter table on
    /// every evaluation inside a class method cost time linear in the
    /// design's parameter count (#1276).
    pub(super) fn spec_param_env<'a>(
        &'a self,
        spec: &'a Option<HashMap<String, Value>>,
    ) -> super::elaborate::ParamEnv<'a> {
        match spec {
            Some(top) => super::elaborate::ParamEnv::Overlay {
                base: &self.module.parameters,
                top,
            },
            None => super::elaborate::ParamEnv::Single(&self.module.parameters),
        }
    }

    /// Just the active specialization's value parameters, which
    /// `spec_param_env` lays over `module.parameters` instead of copying
    /// every design parameter.
    pub(super) fn class_spec_value_params(&mut self) -> Option<HashMap<String, Value>> {
        let (base, _) = self.current_spec.clone()?;
        let names: Vec<String> = {
            let cd = self.module.classes.get(&base)?;
            cd.param_order
                .iter()
                .filter(|n| !cd.type_param_names.iter().any(|t| t == *n))
                .cloned()
                .collect()
        };
        if names.is_empty() {
            return None;
        }
        let mut m = HashMap::default();
        for n in names {
            if let Some(v) = self.resolve_value_param_from_spec(&n) {
                m.insert(n, v);
            }
        }
        Some(m)
    }

    /// §8.5, §6.20.4: the parameters that size a type written inside a class
    /// method: the active specialization's value parameters
    /// (`class_spec_value_params`) plus the class-body constants the packed
    /// dimensions of `dt` name (`localparam int W = 4;` ...
    /// `$bits(logic [W-1:0])`), own or inherited. The design parameter map
    /// holds a class constant only under its class-qualified name, so the
    /// dimension was dropped and the type came out one bit wide (#1273).
    pub(super) fn class_type_env(&mut self, dt: &DataType) -> Option<HashMap<String, Value>> {
        let mut env = self.class_spec_value_params();
        let Some(Some(ctx)) = self.class_context_stack.last().cloned() else {
            return env;
        };
        let mut names: Vec<String> = Vec::new();
        Self::type_dim_idents(dt, 0, &mut names);
        for n in names {
            if env.as_ref().is_some_and(|m| m.contains_key(&n)) || !self.class_body_const(&ctx, &n)
            {
                continue;
            }
            let v = self.eval_expr(&super::vpi_model::ident_expr(&n));
            env.get_or_insert_with(HashMap::default).insert(n, v);
        }
        env
    }

    /// Whether `name` is a body constant (`parameter` / `localparam`, not a
    /// header parameter) of class `cls` or of a class it extends.
    fn class_body_const(&self, cls: &str, name: &str) -> bool {
        let mut cur = self.module.classes.get(cls);
        let mut depth = 0;
        while let Some(cd) = cur {
            if cd.param_defaults.iter().any(|(n, _)| n == name) {
                return !cd.param_order.iter().any(|p| p == name);
            }
            depth += 1;
            if depth > 64 {
                break;
            }
            cur = cd.extends.as_ref().and_then(|e| self.module.classes.get(e));
        }
        false
    }

    /// The plain identifiers the packed dimensions of `dt` read.
    fn type_dim_idents(dt: &DataType, depth: u32, out: &mut Vec<String>) {
        use crate::ast::types::PackedDimension;
        if depth > 8 {
            return;
        }
        let dims = |dimensions: &[PackedDimension], out: &mut Vec<String>| {
            for d in dimensions {
                if let PackedDimension::Range { left, right, .. } = d {
                    for e in [left, right] {
                        Self::walk_operands(e, &mut |x| {
                            if let ExprKind::Ident(h) = &x.kind
                                && h.path.len() == 1
                                && !out.contains(&h.path[0].name.name)
                            {
                                out.push(h.path[0].name.name.clone());
                            }
                        });
                    }
                }
            }
        };
        match dt {
            DataType::IntegerVector { dimensions, .. }
            | DataType::Implicit { dimensions, .. }
            | DataType::TypeReference { dimensions, .. } => dims(dimensions, out),
            DataType::Struct(su) => {
                for m in &su.members {
                    Self::type_dim_idents(&m.data_type, depth + 1, out);
                }
            }
            DataType::Enum(et) => {
                if let Some(bt) = &et.base_type {
                    Self::type_dim_idents(bt, depth + 1, out);
                }
            }
            _ => {}
        }
    }

    /// Resolve a value parameter `name` against the ACTIVE specialization,
    /// and if it is not declared there, against each ENCLOSING caller
    /// specialization on `spec_scope_stack` (`eval_call` pushes the caller's
    /// spec when it enters a parameterized `C#(params)::method`). §13.5.1: an
    /// actual argument is evaluated in the CALLER's scope, so a value
    /// parameter of an enclosing specialization (e.g. `string FIELD` of
    /// `uvm_utils` passed into `uvm_config_db#(uvm_object)::get`) must
    /// resolve to its bound value even though `current_spec` is the callee
    /// while the args are bound.
    pub(super) fn resolve_value_param_from_spec(&mut self, name: &str) -> Option<Value> {
        if let Some(v) = self.resolve_value_param_in_current(name) {
            return Some(v);
        }
        // §8.25/§6.20.2: a STATIC method of a class that is not itself
        // parameterized but extends a specialization (`class d extends
        // holder #(int, "ext", 9)`) has no instance and no active
        // specialization; a parameter it inherits takes the value that
        // extends clause binds, not the base's default.
        if self.current_spec.is_none()
            && name
                .as_bytes()
                .first()
                .is_some_and(|b| self.class_member_names().param_first[*b as usize])
            && self.class_member_names().params.contains(name)
            && let Some(Some(ctx)) = self.class_context_stack.last()
            && let Some(spec) = self.inherited_param_spec(&ctx.clone())
        {
            self.current_spec = Some(spec);
            let v = self.resolve_value_param_in_current(name);
            self.current_spec = None;
            if v.is_some() {
                return v;
            }
        }
        // Not declared by the leaf/callee spec — walk the caller chain,
        // innermost first (nearest caller wins).
        let chain: Vec<(String, String)> = self.spec_scope_stack.clone();
        for cs in chain.iter().rev() {
            let saved = self.current_spec.clone();
            self.current_spec = Some(cs.clone());
            let v = self.resolve_value_param_in_current(name);
            self.current_spec = saved;
            if v.is_some() {
                return v;
            }
        }
        None
    }

    /// §6.20.2, §8.25 (#1788): convert a class header value parameter's value
    /// to its declared data type's width, two-state/four-state value set, and
    /// signing, leaving untyped (`parameter P = ...`), string, real, class,
    /// and unpacked-array parameters unchanged.
    pub(super) fn fit_class_value_param(
        &self,
        cd: &super::elaborate::ElaboratedClass,
        pname: &str,
        v: Value,
        extra_params: Option<&HashMap<String, Value>>,
    ) -> Value {
        use crate::ast::types::{DataType, Signing, SimpleType};
        if cd.array_properties.contains_key(pname)
            || cd.array_prop_decl_dims.contains_key(pname)
            || cd.string_properties.contains(pname)
        {
            return v;
        }
        let Some(raw_dt) = cd.param_types.get(pname).or_else(|| cd.property_types.get(pname)) else {
            return v;
        };
        let mut resolved = raw_dt.clone();
        for _ in 0..16 {
            let DataType::TypeReference { name: tn, dimensions, .. } = &resolved else {
                break;
            };
            if !dimensions.is_empty() {
                break;
            }
            let next = if tn.scopes.is_empty() {
                let mut found = None;
                let mut c_opt = Some(cd);
                for _ in 0..32 {
                    let Some(c) = c_opt else { break };
                    if let Some(t) = c.typedef_targets.get(&tn.name.name) {
                        found = Some(t);
                        break;
                    }
                    c_opt = c
                        .extends
                        .as_deref()
                        .and_then(|e| self.module.classes.get(e).map(|x| x.as_ref()));
                }
                found
            } else {
                None
            }
            .or_else(|| super::elaborate::lookup_scoped_type(tn, &self.module.typedef_types));
            match next {
                Some(n) => resolved = n.clone(),
                None => break,
            }
        }
        match &resolved {
            // §6.20.2: untyped parameter with no range keeps the override's
            // width; `parameter signed P = ...` forces signedness only.
            DataType::Implicit {
                signing,
                dimensions,
                ..
            } if dimensions.is_empty() => {
                if matches!(signing, Some(Signing::Signed)) && !v.is_real {
                    let mut out = v;
                    out.is_signed = true;
                    return out;
                }
                return v;
            }
            DataType::Simple {
                kind: SimpleType::String | SimpleType::Chandle | SimpleType::Event,
                ..
            }
            | DataType::Real { .. }
            | DataType::Void(_) => return v,
            DataType::Struct(su) if !su.packed => return v,
            DataType::TypeReference { name: tn, .. }
                if self.module.classes.contains_key(&tn.name.name)
                    || cd.type_param_names.iter().any(|tp| tp == &tn.name.name) =>
            {
                return v;
            }
            _ => {}
        }
        let env = match extra_params {
            Some(top) => super::elaborate::ParamEnv::Overlay { base: &self.module.parameters, top },
            None => super::elaborate::ParamEnv::Single(&self.module.parameters),
        };
        let width = super::elaborate::resolve_type_width_env(
            &resolved, Some(&env), Some(&self.module.typedefs),
        );
        let width = (width > 0).then_some(width);
        let Some(width) = width else {
            return v;
        };
        let two_state = super::elaborate::is_type_two_state_resolved(
            &resolved,
            &self.module.typedef_types,
        );
        let is_signed =
            super::elaborate::is_type_signed_resolved(&resolved, &self.module.typedef_types);
        let mut out = if v.is_real {
            Value::from_u64((v.to_f64().round() as i64) as u64, width)
        } else {
            v.resize_for_assign(width)
        };
        if two_state {
            out = out.to_two_state();
        }
        out.is_signed = is_signed;
        out
    }

    /// Convert a class value parameter `pname` declared on `class_name` to its
    /// declared type (§6.20.2, §8.25, #1788).
    fn fit_named_class_value_param(
        &mut self,
        class_name: &str,
        pname: &str,
        value: Value,
    ) -> Value {
        let Some(cd) = self.module.classes.get(class_name).cloned() else {
            return value;
        };
        let mut deps = Vec::new();
        if let Some(dt) = cd.param_types.get(pname).or_else(|| cd.property_types.get(pname)) {
            Self::type_dim_idents(self.resolve_dt_ref(dt), 0, &mut deps);
        }
        if deps.is_empty() {
            return self.fit_class_value_param(&cd, pname, value, None);
        }
        let mut params = HashMap::default();
        for dep in deps {
            if let Some(v) = self.resolve_value_param_in_current(&dep) {
                params.insert(dep, v);
            }
        }
        self.fit_class_value_param(&cd, pname, value, Some(&params))
    }

    pub(super) fn resolve_value_param_in_current(&mut self, name: &str) -> Option<Value> {
        // Ordinary RTL reads have no specialization. Avoid allocating a
        // recursion-guard key for every such signal or memory address.
        self.current_spec.as_ref()?;
        // Cycle guard: a value param's specialization argument can itself
        // be a bare name that resolves back into value-param resolution for
        // the same class/specialization (e.g. class factories, where a
        // registry class specializes its base by passing its own `Tname`
        // param through, kept symbolic through parameterized-inheritance
        // chains). Without a guard the resolution recurses infinitely and
        // blows the stack. A cyclic value param cannot be concretely resolved
        // at this site — fall back to its declared default.
        if VALPARAM_RESOLVING.with(|r| r.borrow().iter().any(|n| n == name)) {
            return None;
        }
        VALPARAM_RESOLVING.with(|r| r.borrow_mut().push(name.to_string()));
        let _guard = ValparamResolveGuard;
        let (base, sig) = self.current_spec.clone()?;
        let (idx, local_init, first_parent) = {
            let cd = self.module.classes.get(&base)?;
            // Type parameters are resolved elsewhere — don't shadow them.
            if cd.type_param_names.iter().any(|t| t == name) {
                return None;
            }
            // Match `param_order` exactly like `class_param_arg_map` (with the
            // same legacy fallback for older caches lacking `param_order`).
            let idx = if cd.param_order.is_empty()
                && !(cd.param_defaults.is_empty() && cd.type_param_names.is_empty())
            {
                cd.param_defaults
                    .iter()
                    .map(|(n, _)| n)
                    .chain(cd.type_param_names.iter())
                    .position(|p| p == name)
            } else {
                cd.param_order.iter().position(|p| p == name)
            };
            let local_init = if idx.is_none() {
                cd.param_defaults
                    .iter()
                    .find(|(n, _)| n == name)
                    .and_then(|(_, e)| e.clone())
            } else {
                None
            };
            (idx, local_init, cd.extends.clone())
        };
        let Some(idx) = idx else {
            // Not a positional class parameter — but a class-BODY localparam
            // is a class constant that may be sized from the parameters
            // (`localparam int MYW = W;`). Its property value was baked at
            // elaboration from the DEFAULTS, so every specialization read the
            // default. Re-evaluate the declared initializer with the active
            // specialization bound; the cycle guard above covers a
            // self-referential initializer.
            if let Some(init) = local_init {
                let value = self.eval_class_constant(&base, &init);
                return Some(self.fit_named_class_value_param(&base, name, value));
            }
            // Declared by an ANCESTOR: `return W;` in a method inherited
            // from `Base#(N*3)` runs with the LEAF spec active, and W is
            // not a leaf parameter — compute the ancestor's specialization
            // from the leaf bindings (ancestor_spec evaluates expression
            // extends-args) and read the argument there. Without this,
            // every inherited parameter read fell back to its default.
            let mut cur = first_parent;
            while let Some(anc) = cur {
                let Some((declares, ancestor_idx, ancestor_init, next_parent)) =
                    self.module.classes.get(&anc).map(|acd| {
                        (
                            acd.param_order.iter().any(|p| p == name)
                                || acd.param_defaults.iter().any(|(n, _)| n == name),
                            acd.param_order.iter().position(|p| p == name),
                            acd.param_defaults
                                .iter()
                                .find(|(n, _)| n == name)
                                .and_then(|(_, e)| e.clone()),
                            acd.extends.clone(),
                        )
                    })
                else {
                    break;
                };
                if declares {
                    let Some(asig) = self.ancestor_spec(&base, &sig, &anc) else {
                        break;
                    };
                    if let Some(aidx) = ancestor_idx {
                        let frags = Self::split_spec_args(&asig);
                        if let Some(frag) = frags.get(aidx).cloned() {
                            let saved = self.current_spec.clone();
                            self.current_spec = Some((anc.clone(), asig.clone()));
                            let v = self.eval_spec_arg_fragment(&frag, Some((anc.as_str(), name)));
                            let v = v.map(|value| self.fit_named_class_value_param(&anc, name, value));
                            self.current_spec = saved;
                            if v.is_some() {
                                return v;
                            }
                        }
                    }
                    if let Some(init) = ancestor_init {
                        let saved = self.current_spec.clone();
                        self.current_spec = Some((anc.clone(), asig));
                        let v = self.eval_class_constant(&anc, &init);
                        let v = self.fit_named_class_value_param(&anc, name, v);
                        self.current_spec = saved;
                        return Some(v);
                    }
                    break;
                }
                cur = next_parent;
            }
            return None;
        };
        // Split the specialization's raw arg text on TOP-LEVEL commas (a naive
        // split would break on commas inside a string literal or a nested
        // call), then evaluate the fragment at `name`'s position.
        let frags = Self::split_spec_args(&sig);
        // A slot spelled as the parameter's own name is one a named list
        // left at its default (see `canonicalize_spec_sig`).
        if let Some(frag) = frags.get(idx).filter(|f| f.trim() != name) {
            return self
                .eval_spec_arg_fragment(frag, Some((base.as_str(), name)))
                .map(|v| self.fit_named_class_value_param(&base, name, v));
        }
        // §6.20.2: the specialization leaves `name` at a default that could
        // not be folded into its signature (`int W = $bits(U)`) — evaluate
        // the default here, with this specialization active, so it follows
        // the parameters before it.
        let init = self
            .module
            .classes
            .get(&base)?
            .param_defaults
            .iter()
            .find(|(n, _)| n == name)
            .and_then(|(_, e)| e.clone())?;
        let v = self.eval_class_constant(&base, &init);
        Some(self.fit_named_class_value_param(&base, name, v))
    }

    /// §23.9: the value of `init`, the initializer of a constant that `class`
    /// declares. It sees the scope of that class only: a local or a formal of
    /// the method that reads the constant, or a property of its object, may
    /// have the name of a parameter in it.
    fn eval_class_constant(&mut self, class: &str, init: &Expression) -> Value {
        let frame = self.take_pooled_frame();
        self.class_context_stack.push(Some(class.to_string()));
        self.this_stack.push(None);
        self.push_local_frame(frame);
        let v = self.eval_expr(init);
        self.pop_local_frame();
        self.this_stack.pop();
        self.class_context_stack.pop();
        v
    }

    /// Fragment `idx` of `split_spec_args(sig)`, borrowed: the same
    /// top-level split, without building the list.
    pub(super) fn spec_arg_at(sig: &str, idx: usize) -> Option<&str> {
        let mut depth: i32 = 0;
        let mut in_str = false;
        let mut prev = '\0';
        let mut start = 0usize;
        let mut k = 0usize;
        for (i, ch) in sig.char_indices() {
            match (in_str, ch) {
                (false, '"') => in_str = true,
                (true, '"') if prev != '\\' => in_str = false,
                (true, _) => {}
                (false, '(' | '[' | '{') => depth += 1,
                (false, ')' | ']' | '}') => depth -= 1,
                (false, ',') if depth == 0 => {
                    if k == idx {
                        return Some(&sig[start..i]);
                    }
                    k += 1;
                    start = i + 1;
                }
                (false, _) => {}
            }
            prev = ch;
        }
        // The last fragment is listed only when it is not blank.
        let last = &sig[start..];
        (k == idx && !last.trim().is_empty()).then_some(last)
    }

    /// Split a specialization argument-list text on top-level commas,
    /// respecting string literals, parentheses, brackets and braces so that
    /// `#("a,b", f(1,2))` yields two fragments, not four.
    pub(super) fn split_spec_args(sig: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut cur = String::new();
        let mut depth: i32 = 0;
        let mut in_str = false;
        let mut prev = '\0';
        for ch in sig.chars() {
            match (in_str, ch) {
                (false, '"') => {
                    in_str = true;
                    cur.push(ch);
                }
                (true, '"') if prev != '\\' => {
                    in_str = false;
                    cur.push(ch);
                }
                (true, _) => {
                    cur.push(ch);
                }
                (false, '(' | '[' | '{') => {
                    depth += 1;
                    cur.push(ch);
                }
                (false, ')' | ']' | '}') => {
                    depth -= 1;
                    cur.push(ch);
                }
                (false, ',') if depth == 0 => {
                    out.push(std::mem::take(&mut cur));
                }
                (false, _) => {
                    cur.push(ch);
                }
            }
            prev = ch;
        }
        if !cur.trim().is_empty() {
            out.push(cur);
        }
        out
    }

    /// Evaluate a single specialization argument fragment to a `Value`.
    /// Handles the shapes that appear in value-parameter positions: string
    /// literals (factory type names like `"base_class"`), numeric
    /// literals, and bare name references (enum members / parameters), the
    /// last by constructing an identifier expression and deferring to the
    /// normal evaluator.
    pub(super) fn eval_spec_arg_fragment(
        &mut self,
        frag: &str,
        ctx: Option<(&str, &str)>,
    ) -> Option<Value> {
        let t = frag.trim();
        if t.is_empty() {
            return None;
        }
        let bytes = t.as_bytes();
        // String literal "..."
        if bytes[0] == b'"' && bytes.len() >= 2 && bytes[bytes.len() - 1] == b'"' {
            let inner = std::str::from_utf8(&bytes[1..bytes.len() - 1]).ok()?;
            let w = (inner.len() * 8).max(8) as u32;
            let mut val = Value::zero(w);
            for (i, byte) in inner.bytes().rev().enumerate() {
                for bit in 0..8 {
                    if (byte >> bit) & 1 == 1 && i * 8 + bit < val.width as usize {
                        val.set_bit(i * 8 + bit, LogicBit::One);
                    }
                }
            }
            return Some(val);
        }
        // Numeric literal (plain decimal or sized `'h/'d/'b/'o, optional sign).
        // Evaluate in the parameter's context: typed integral parameters extend
        // narrow unsigned operands to 32 bits before unary negation (§11.6.1,
        // #1798, #1800); untyped parameters negate at the literal's own width.
        let param_ctx = ctx
            .and_then(|(cls, param)| self.value_param_integral_context(cls, param));
        if let Some(v) = self.eval_spec_number(t, param_ctx.is_some()) {
            return Some(v);
        }
        // §6.20.2, §10.9: an assignment-pattern argument (`C#('{Member: 55})`).
        // Neither path above spells it and the bare-name fallback below reads
        // the whole text as an identifier (x), so an overridden struct-valued
        // parameter read x while its DEFAULT — kept as a real AST node — read
        // fine. Re-parse the pattern and evaluate it under the parameter's
        // DECLARED type, which is what puts each keyed item at its member's
        // bit offset (`'{B: 2, A: 1}` is not the concatenation `'{1, 2}`).
        if t.starts_with("'{") {
            if let Some(pat) = Self::parse_spec_arg_expr(t) {
                let pat = match pat.kind {
                    ExprKind::TypedPattern { pattern, .. } => *pattern,
                    _ => pat,
                };
                let e = ctx
                    .and_then(|(cls, param)| self.class_param_decl_type(cls, param))
                    .map(|dt| {
                        Expression::new(
                            ExprKind::TypedPattern {
                                ty: Box::new(dt),
                                pattern: Box::new(pat.clone()),
                            },
                            crate::ast::Span::dummy(),
                        )
                    })
                    .unwrap_or_else(|| pat.clone());
                let v = self.eval_expr(&e);
                if !v.has_unknown() {
                    return Some(v);
                }
                // A keyed pattern the typed path could not place (an unknown
                // member name, a type the table lacks) still reads better
                // than x through the plain evaluator.
                let v = self.eval_expr(&pat);
                if !v.has_unknown() {
                    return Some(v);
                }
                return Some(v);
            }
        }
        // §6.20.2, §6.24.1, §8.25 (#1800): an expression fragment that is not a
        // bare identifier (a system call like `$clog2(8)` or `$signed(4'hB)`,
        // a cast like `int'(5)`, an operator expression, or a real literal) —
        // re-parse and evaluate in the parameter's declared width if typed.
        let is_bare_ident = {
            let mut ok = !bytes.is_empty()
                && (bytes[0].is_ascii_alphabetic() || bytes[0] == b'_');
            let mut i = 0;
            while ok && i < bytes.len() {
                if bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'$' {
                    i += 1;
                } else if i + 1 < bytes.len() && bytes[i] == b':' && bytes[i + 1] == b':' {
                    i += 2;
                } else {
                    ok = false;
                }
            }
            ok
        };
        if !is_bare_ident {
            if let Some(expr) = Self::parse_spec_arg_expr(t) {
                let mut v = if let Some((w, _)) = param_ctx {
                    self.eval_expr_ctx(&expr, w)
                } else {
                    self.eval_expr(&expr)
                };
                if let Some((_, signed)) = param_ctx
                    && !v.is_real
                {
                    v.is_signed = signed;
                }
                return Some(v);
            }
        }
        // Bare name reference — delegate to the normal identifier evaluator
        // (resolves enum members, parameters, static constants).
        let expr = Expression::new(
            ExprKind::Ident(Box::new(crate::ast::expr::HierarchicalIdentifier {
                root: None,
                module_scoped: false,
                path: vec![crate::ast::expr::HierPathSegment {
                    name: crate::ast::Identifier {
                        name: t.to_string(),
                        span: crate::ast::Span::dummy(),
                    },
                    selects: Vec::new(),
                    scoped: false,
                }],
                span: crate::ast::Span::dummy(),
                cached_signal_id: crate::ast::cache::SignalCache::new(None),
                cached_resolved_name: crate::ast::cache::NameCache::new(),
                bound: crate::ast::binding::Bound::UNSET,
            })),
            crate::ast::Span::dummy(),
        );
        Some(self.eval_expr(&expr))
    }

    /// §6.20.2, §11.6.1 (#1800): declared `(width, is_signed)` of a class
    /// value parameter when it has an integral data type (through typedefs),
    /// or `None` for untyped (`parameter P = ...`), string, real, enum, struct,
    /// or class parameters.
    pub(super) fn value_param_integral_context(
        &self,
        class_name: &str,
        pname: &str,
    ) -> Option<(u32, bool)> {
        use crate::ast::types::{DataType, IntegerAtomType, Signing};
        let dt = self.class_param_decl_type(class_name, pname)?;
        let resolved = self.resolve_dt(&dt);
        match &resolved {
            DataType::IntegerAtom { kind, signing, .. } => {
                let w = match kind {
                    IntegerAtomType::Byte => 8,
                    IntegerAtomType::ShortInt => 16,
                    IntegerAtomType::Int | IntegerAtomType::Integer => 32,
                    IntegerAtomType::LongInt | IntegerAtomType::Time => 64,
                };
                let default_signed = !matches!(kind, IntegerAtomType::Time);
                let is_signed = match signing {
                    Some(Signing::Signed) => true,
                    Some(Signing::Unsigned) => false,
                    None => default_signed,
                };
                Some((w, is_signed))
            }
            DataType::IntegerVector { signing, .. } => {
                let w = resolve_type_width(
                    &resolved,
                    Some(&self.module.parameters),
                    Some(&self.module.typedefs),
                );
                if w == 0 {
                    return None;
                }
                let is_signed = matches!(signing, Some(Signing::Signed));
                Some((w, is_signed))
            }
            DataType::Implicit {
                signing,
                dimensions,
                ..
            } if !dimensions.is_empty() || signing.is_some() => {
                let w = resolve_type_width(
                    &resolved,
                    Some(&self.module.parameters),
                    Some(&self.module.typedefs),
                );
                if w == 0 {
                    return None;
                }
                let is_signed = matches!(signing, Some(Signing::Signed));
                Some((w, is_signed))
            }
            _ => None,
        }
    }

    /// §5.7.1, §6.20.2 (#1798, #1800): whether `t` is a numeric literal
    /// specialization fragment (with optional leading `+` or `-`).
    pub(super) fn is_spec_number(t: &str) -> bool {
        let s = t.trim();
        let body = s.strip_prefix('-').or_else(|| s.strip_prefix('+')).unwrap_or(s).trim();
        Self::parse_spec_number(body).is_some()
    }

    /// §5.7.1, §6.20.2 (#1798, #1800): evaluate a numeric specialization
    /// Box a signed `i64` constant parameter value at 32-bit signed when it
    /// fits in `i32`, else 64-bit signed, so negative values sign-extend
    /// properly when read back via `Value::to_i64` (#1798, #1799).
    pub(super) fn signed_i64_value(v: i64) -> Value {
        let w = if i32::try_from(v).is_ok() { 32 } else { 64 };
        let mut val = Value::from_u64(v as u64, w);
        val.is_signed = true;
        val
    }

    /// §5.7.1, §6.20.2 (#1798, #1800): evaluate a numeric specialization
    /// fragment with proper unary sign negation. For a `typed` integral
    /// parameter an unsigned operand narrower than 32 bits extends to 32 bits
    /// (and wider unsigned magnitudes with top bit set gain a sign bit up to
    /// 64 bits) before negation (§11.6.1); for an untyped parameter negation
    /// happens at the literal's own width and signing (`-8'd5` is 8-bit
    /// unsigned 251, `-'d5` is 32-bit unsigned).
    pub(super) fn eval_spec_number(&self, t: &str, typed: bool) -> Option<Value> {
        let s = t.trim();
        let (neg, body) = if let Some(b) = s.strip_prefix('-') {
            (true, b.trim())
        } else if let Some(b) = s.strip_prefix('+') {
            (false, b.trim())
        } else {
            (false, s)
        };
        let nl = Self::parse_spec_number(body)?;
        let mut v = self.eval_number(&nl);
        if neg {
            if typed && !v.is_signed {
                let w = if v.width < 32 {
                    32
                } else if v.width < 64
                    && v.to_u64()
                        .is_some_and(|u| (u >> (v.width - 1)) != 0)
                {
                    (v.width + 1).min(64)
                } else {
                    v.width
                };
                v = v.resize(w);
                v.is_signed = true;
            }
            v = v.negate();
        }
        Some(v)
    }

    /// §5.7.1, §6.20.2 (#1798, #1800): evaluate a numeric specialization
    /// fragment as a signed `i64` (preserving sign on `-5`, `8'shFB`, `3'sb101`).
    pub(super) fn spec_number_i64(&self, t: &str) -> Option<i64> {
        self.eval_spec_number(t, true)?.to_i64()
    }

    /// Parse a specialization-argument numeric MAGNITUDE into a `NumberLiteral`
    /// (no leading `+` or `-` — sign negation is performed by `eval_spec_number`).
    /// Handles plain decimal integers (`42`) and optionally-sized based literals
    /// (`'h10`, `8'd3`, `8'sd5`, `16'hFF`, upper- and lower-case base letters).
    pub(super) fn parse_spec_number(t: &str) -> Option<NumberLiteral> {
        let s = t.trim();
        if s.is_empty() || s.starts_with('-') || s.starts_with('+') {
            return None;
        }
        // Optionally-sized based literal: `[size]'[sS]?<base><digits>`.
        if let Some(pos) = s.find('\'') {
            let size_part = s[..pos].trim();
            let size = if size_part.is_empty() {
                None
            } else {
                if !size_part.bytes().all(|c| c.is_ascii_digit()) {
                    return None;
                }
                Some(size_part.parse::<u32>().ok()?)
            };
            let rest = &s[pos + 1..];
            let (signed, rest) = match rest.chars().next() {
                Some('s' | 'S') => (true, &rest[1..]),
                _ => (false, rest),
            };
            let (base, val_str) = match rest.chars().next() {
                Some('b' | 'B') => (NumberBase::Binary, &rest[1..]),
                Some('d' | 'D') => (NumberBase::Decimal, &rest[1..]),
                Some('h' | 'H') => (NumberBase::Hex, &rest[1..]),
                Some('o' | 'O') => (NumberBase::Octal, &rest[1..]),
                _ => return None,
            };
            let val_str = val_str.trim();
            if val_str.is_empty() {
                return None;
            }
            let valid_digit = |c: u8| match base {
                NumberBase::Binary => matches!(c, b'0' | b'1' | b'_' | b'x' | b'X' | b'z' | b'Z' | b'?'),
                NumberBase::Octal => matches!(c, b'0'..=b'7' | b'_' | b'x' | b'X' | b'z' | b'Z' | b'?'),
                NumberBase::Decimal => matches!(c, b'0'..=b'9' | b'_' | b'x' | b'X' | b'z' | b'Z' | b'?'),
                NumberBase::Hex => matches!(c, b'0'..=b'9' | b'a'..=b'f' | b'A'..=b'F' | b'_' | b'x' | b'X' | b'z' | b'Z' | b'?'),
            };
            if !val_str.bytes().all(valid_digit) {
                return None;
            }
            return Some(NumberLiteral::Integer {
                size,
                signed,
                base,
                value: val_str.to_string(),
                cached_val: crate::ast::cache::LiteralCache::new(None),
            });
        }
        // Plain unsigned decimal magnitude: signed 32-bit if it fits `i32`,
        // unsigned 32-bit (or wider) otherwise (#1798, #1800).
        if s.bytes().all(|c| c.is_ascii_digit() || c == b'_') && s.bytes().any(|c| c.is_ascii_digit()) {
            let clean: String = s.chars().filter(|&c| c != '_').collect();
            let signed = clean.parse::<u128>().is_ok_and(|u| u <= i32::MAX as u128);
            return Some(NumberLiteral::Integer {
                size: None,
                signed,
                base: NumberBase::Decimal,
                value: clean,
                cached_val: crate::ast::cache::LiteralCache::new(None),
            });
        }
        None
    }

    /// Resolve a type-parameter name `tn` to its concrete type, using (in order)
    /// the current object's bindings (instance context) then a given active
    /// `spec = (base, sig)` (static context — `tn`'s position in `base`'s
    /// type_param_names picks the matching comma element of `sig`). E.g.
    /// `resource#(T)` where `T` is `config_db#(int)`'s own param → `int`.
    pub(super) fn resolve_type_param_with(
        &self,
        tn: &str,
        spec: &Option<(String, String)>,
    ) -> Option<String> {
        // Every answer below comes from `tn`'s position in some class's
        // parameter list (instance bindings are keyed by type-parameter
        // names too), so a name that no class declares as a parameter
        // resolves to nothing.
        if !self.class_member_names().params.contains(tn) {
            return None;
        }
        // When the ACTIVE specialization DIRECTLY declares `tn`, its sig
        // argument is authoritative over an instance's cached binding. The
        // cached `this.type_bindings()` can be stale for a parameterized type
        // built recursively: constructing `uvm_resource#(T)` inside
        // `uvm_config_db_default_implementation_t#(T=uvm_bitstream_t)` came up
        // with the OUTER instance bound as `T ->
        // uvm_config_db_default_implementation_t#(uvm_bitstream_t)` (the
        // full specialization) instead of `T -> uvm_bitstream_t`, so the
        // child `uvm_resource` recorded the impl type and a `$cast` to
        // `uvm_resource#(uvm_bitstream_t)` failed (any UVM_agent's `is_active`
        // config read). Prefer the exact type argument of the active spec.
        if let Some((base, sig)) = spec {
            if let Some(cd) = self.get_class_def(base) {
                // The sig fragment index for an INTERLEAVED type/value param
                // list (`Mix #(int A, type T, int B)`) comes from the full
                // `param_order`, not `type_param_names` (which would wrong-
                // index `T` onto the `A` slot).
                let order: &[String] = if cd.param_order.is_empty() {
                    &cd.type_param_names
                } else {
                    &cd.param_order
                };
                if let Some(idx) = order.iter().position(|p| p == tn) {
                    // `param_order` interleaves value parameters so a TYPE
                    // parameter's fragment index is right. The name itself
                    // still has to be a type parameter. A value parameter's
                    // fragment is a number (`H` -> `32` on `my_seq #(32, 194)`).
                    // Returning it made `is_definite_type_arg` treat
                    // `item #(H, D)` as a type-argument list, the values were
                    // dropped, and `new` built the default specialization.
                    if !cd.type_param_names.iter().any(|t| t == tn) {
                        return None;
                    }
                    if let Some(v) = Self::spec_arg_at(sig, idx) {
                        let v = v.trim();
                        if !v.is_empty() {
                            return Some(v.to_string());
                        }
                    }
                }
            }
        }
        if let Some(h) = self.this_stack.last().copied().flatten() {
            if let Some(c) = self
                .heap
                .get(h)
                .and_then(|o| o.as_ref())
                .and_then(|inst| inst.type_bindings().get(tn).cloned())
            {
                return Some(c);
            }
        }
        if let Some((base, sig)) = spec {
            // The specialization's own class entry: its `extends` is the
            // bound base when that is a type parameter (§8.25).
            let entry = self.spec_entry_cow(base, sig);
            if let Some(cd) = self.get_class_def(&entry) {
                if let Some(idx) = cd.type_param_names.iter().position(|p| p == tn) {
                    if let Some(v) = Self::spec_arg_at(sig, idx) {
                        let v = v.trim();
                        if !v.is_empty() {
                            return Some(v.to_string());
                        }
                    }
                    // §8.25.4 trailing-unbound fallback: the active
                    // specialization omitted this type param (e.g.
                    // `callbacks#(T)` elides the defaulted `CB`), so the
                    // sig fragment is missing. Use the param's declared
                    // default (e.g. `CB = base_callback`). Without this, an
                    // in-body `typeid#(CB)::get()` resolves `CB` to the
                    // bare literal instead of `base_callback`, flipping the
                    // `get()` if/else and breaking the base-callback `typeid_map` write.
                    if let Some((_, default)) = cd.type_param_defaults.iter().find(|(n, _)| n == tn)
                    {
                        let d = default.trim();
                        if !d.is_empty() {
                            return Some(d.to_string());
                        }
                    }
                }
                // §8.25: `tn` is a type parameter declared in an ANCESTOR of
                // the spec's base class (e.g. `Tregistry` in
                // `registry_common`, inherited by `object_registry`).
                // Walk the extends chain to find which ancestor declares `tn`,
                // then resolve the corresponding type arg from the extends
                // clause. The arg is often `this_type` (a typedef for the
                // current specialization) or another type param of `base`.

                let mut cur_extends = cd.extends.clone();
                let mut cur_type_args = cd.extends_type_args.clone();
                let mut level = 0;
                while let Some(ancestor) = cur_extends {
                    level += 1;
                    if level > 16 {
                        break;
                    }
                    let acd = match self.module.classes.get(&ancestor) {
                        Some(c) => c,
                        None => break,
                    };
                    // Find `tn` in the ancestor's full param_order (type +
                    // value params interleaved). `extends_type_args` stores
                    // ALL args positionally, so we index by param_order.
                    if let Some(idx) = acd.param_order.iter().position(|p| p == tn) {
                        // A projection `BASE#[i]` depends on the binding one
                        // level down: the ancestor-spec path below derives it.
                        if let Some(arg) = cur_type_args
                            .get(idx)
                            .filter(|a| Self::spec_projection(a).is_none())
                        {
                            let arg = arg.trim();
                            // Check if arg is a type param of the ORIGINAL
                            // spec base class
                            if let Some(bidx) = cd.type_param_names.iter().position(|p| p == arg) {
                                let sig_frags = Self::split_spec_args(sig);
                                if let Some(v) = sig_frags.get(bidx) {
                                    let v = v.trim();
                                    if !v.is_empty() {
                                        return Some(v.to_string());
                                    }
                                }
                            }
                            // Check if arg is a value param of the base class
                            // (resolve from the sig by position in param_order)
                            if let Some(bidx) = cd.param_order.iter().position(|p| p == arg) {
                                let sig_frags = Self::split_spec_args(sig);
                                if let Some(v) = sig_frags.get(bidx) {
                                    let v = v.trim();
                                    if !v.is_empty() {
                                        return Some(v.to_string());
                                    }
                                }
                            }
                            // Otherwise return the arg verbatim (a concrete
                            // class name like `uvm_registry_object_creator`)
                            if arg != "<unknown>" {
                                return Some(arg.to_string());
                            }
                        } else {
                            // §6.20.3: the extends clause omits `tn`, so the
                            // ancestor's specialization uses its DECLARED
                            // DEFAULT there — `class d #(int X) extends
                            // pbase;` still sees `pbase`'s `T = int`. The
                            // default may follow an earlier parameter
                            // (`type U = T`), so derive the ancestor's whole
                            // specialization and read `tn`'s slot from it.
                            if let Some(asig) = self.ancestor_spec(base, sig, &ancestor) {
                                let asig = self.canonicalize_spec_sig(&ancestor, &asig);
                                if let Some(v) = Self::spec_arg_at(&asig, idx) {
                                    let v = v.trim();
                                    if !v.is_empty() {
                                        return Some(v.to_string());
                                    }
                                }
                            }
                        }
                        break;
                    }
                    cur_extends = acd.extends.clone();
                    cur_type_args = acd.extends_type_args.clone();
                }
            }
        }
        self.inherited_type_param(tn, spec)
    }

    /// §8.25, §6.20.2: `tn` is a type parameter of an ANCESTOR of the
    /// executing method's class, bound by the `extends` clauses between them
    /// (`class d extends drv #(item)` naming `REQ`, or the defaulted
    /// `RSP = REQ`). A class that is not itself parameterized has no
    /// specialization and its objects carry no bindings, so `RSP::type_id::
    /// create()`, `REQ x = new` and `r = new` in such a class resolved `tn`
    /// to nothing and built nothing. The ancestor's specialization as the
    /// method's class binds it answers; an argument that is one of the
    /// method's class's own type parameters resolves through `spec` / `this`.
    #[cold]
    #[inline(never)]
    pub(super) fn inherited_type_param(
        &self,
        tn: &str,
        spec: &Option<(String, String)>,
    ) -> Option<String> {
        let ctx = self.class_context_stack.last()?.as_deref()?;
        let ctx_cd = self.module.classes.get(ctx)?;
        if ctx_cd.type_param_names.iter().any(|t| t == tn) {
            return None;
        }
        let mut decl: Option<&str> = None;
        let mut cur: Option<&str> = ctx_cd.extends.as_deref();
        let mut guard = 0;
        while let Some(cn) = cur {
            guard += 1;
            if guard > 64 {
                return None;
            }
            let cd = self.module.classes.get(cn)?;
            if cd.type_param_names.iter().any(|t| t == tn) {
                decl = Some(cn);
                break;
            }
            if cd.typedef_names.iter().any(|t| t == tn) {
                return None;
            }
            cur = cd.extends.as_deref();
        }
        let (base, sig) = self.static_receiver_spec(ctx, decl?)?;
        let cd = self.module.classes.get(&base)?;
        let order: &[String] = if cd.param_order.is_empty() {
            &cd.type_param_names
        } else {
            &cd.param_order
        };
        let idx = order.iter().position(|p| p == tn)?;
        let v = Self::spec_arg_at(&sig, idx)?.trim();
        if v.is_empty() {
            return None;
        }
        if ctx_cd.type_param_names.iter().any(|t| t == v) {
            return self.resolve_type_param_with(v, spec);
        }
        Some(v.to_string())
    }

    /// Resolve any type-parameter names inside an extracted call spec's sig
    /// through the ENCLOSING spec, so `resource#(T)::get_type()` invoked
    /// from inside `config_db#(int)` keys `resource#(int)` — the same
    /// per-spec cell the concrete resource uses.
    /// §8.25: the specialization against which a `C#(T)` written in the
    /// running code resolves its parameter names — the lexical class's. While
    /// a specialized static call's actuals are evaluated, `current_spec` is
    /// already the CALLEE's (`eval_call`), so `registry#(B)::add(seq#(T)::cb)`
    /// in `drv#(byte)` read `T` as `registry`'s parameter; the caller's spec
    /// is the nearest one on `spec_scope_stack` that applies to the lexical
    /// class.
    pub(super) fn lexical_spec(&self) -> Option<(String, String)> {
        let Some(Some(lex)) = self.class_context_stack.last() else {
            return self.current_spec.clone();
        };
        let applies = |(b, _): &(String, String)| b == lex || self.class_is_a(lex, b);
        if self.current_spec.as_ref().is_none_or(|c| applies(c)) {
            return self.current_spec.clone();
        }
        self.spec_scope_stack
            .iter()
            .rev()
            .find(|s| applies(s))
            .cloned()
            .or_else(|| self.current_spec.clone())
    }

    pub(super) fn resolve_call_spec_params(
        &self,
        spec: Option<(String, String)>,
        enclosing: &Option<(String, String)>,
    ) -> Option<(String, String)> {
        let (base, sig) = spec?;
        let resolved = Self::split_spec_args(&sig)
            .iter()
            .map(|part| self.resolve_spec_arg(part, enclosing))
            .collect::<Vec<_>>()
            .join(",");
        let canon_sig = self.canonicalize_spec_sig(&base, &resolved);
        Some((base, canon_sig))
    }

    /// One argument of a static call's specialization with the enclosing
    /// class's parameters substituted; recurses into named (`.N(v)`) and
    /// nested (`C#(...)`) arguments.
    pub(super) fn resolve_spec_arg(
        &self,
        part: &str,
        enclosing: &Option<(String, String)>,
    ) -> String {
        let p = part.trim();
        if let Some((n, v)) = Self::named_spec_arg(p) {
            return format!(".{}({})", n, self.resolve_spec_arg(v, enclosing));
        }
        if let Some(r) = self.resolve_type_param_with(p, enclosing) {
            return Self::normalize_spec_ws(&r);
        }
        // Top-level VALUE parameter of the enclosing class — resolve
        // to the enclosing specialization's argument at that param's
        // position. E.g. inside `Mid#(int,"hello")`, the static call
        // `Inner#(Name)::get()` must specialize Inner with "hello",
        // not the symbolic bare name `Name` (which, left symbolic,
        // loops forever in `resolve_value_param_from_spec` when
        // Inner's static method reads `Name`, or falls back to the
        // wrong default). Mirrors the value-param substitution the
        // nested-`Class#(args)` branch below already performs.
        if let Some((eb, es)) = enclosing {
            if let Some(ecd) = self.module.classes.get(eb) {
                if let Some(idx) = ecd.param_order.iter().position(|x| x == p) {
                    let frags = Self::split_spec_args(es);
                    if let Some(v) = frags.get(idx) {
                        return v.trim().to_string();
                    }
                }
            }
        }
        // Resolve a class-local TYPEDEF name (e.g. `special_comp_type`,
        // a `typedef special_comp#(N) special_comp_type;` inside
        // `special_comp#(N)`) to its concrete specialization through
        // the enclosing spec. Without this, a static initializer
        // (`register_cb(special_comp_type, special_cb_type)` →
        // `callbacks#(special_comp_type,...)::m_register_pair`)
        // keys the typeid under the bare typedef name, while the
        // matching `add`/query uses the explicit `special_comp#(1)`
        // form — the two never meet and typewide callbacks
        // cross-propagate across value specializations.
        // `resolve_typedef_spec` reads `self.current_spec`, which the
        // caller (`eval_expr_ctx`) leaves set to `enclosing` for
        // this purpose.
        if let Some((tb, ts)) = self.resolve_typedef_spec(p) {
            let ts = Self::normalize_spec_ws(&ts);
            return format!("{}#({})", tb, ts);
        }
        // Resolve a `Class#(args)` part whose args contain bare
        // type/value-parameter names of the enclosing class — e.g.
        // `special_comp#(N)` inside `special_comp#(N)`'s own
        // `run_phase`, where callback macro expands to
        // `callbacks#(special_comp#(N),CB)::get_first`. The
        // literal `N` (a value param) must resolve to the enclosing
        // specialization's value (1 or 2), else every instance's
        // do_callbacks keys the SAME `special_comp#(N)` cell —
        // distinct from the `#(1)`/`#(2)` cells that `add` and
        // `m_register_pair` populate.
        if let Some((cb, cs)) = self.extract_spec_from_string(p) {
            let r_sig = Self::split_spec_args(&cs)
                .iter()
                .map(|frag| self.resolve_spec_arg(frag, enclosing))
                .collect::<Vec<_>>()
                .join(",");
            let r_sig = self.canonicalize_spec_sig(&cb, &r_sig);
            return format!("{}#({})", cb, r_sig);
        }
        // §25.9: a virtual-interface type argument (`virtual I#(T)`), written
        // out or named through a typedef (`vif_t`): its own arguments may
        // name the enclosing class's parameters, so `cfg_db#(virtual
        // my_if#(T))` inside `mon#(int)` is `cfg_db#(virtual my_if#(int))`
        // (issue #320). Left symbolic, every specialization of the enclosing
        // class shared one `#(T)` table and none met the module's.
        let aliased = self.typedef_alias_frag(p);
        let p = aliased.as_deref().unwrap_or(p);
        if let Some((name, args, modport)) = self.parse_vif_frag(p) {
            let args = args
                .iter()
                .map(|a| self.resolve_spec_arg(a, enclosing))
                .collect();
            return self.canonical_vif_frag(&name, args, modport);
        }
        Self::normalize_spec_ws(p)
    }

    /// Split a virtual-interface type fragment — `virtual [interface]
    /// I[#(args)][.modport]` in any spacing, including the canonical form —
    /// into the interface name, its raw `#(...)` arguments and the modport.
    /// None for anything else, including a class named `virtualI`.
    pub(super) fn parse_vif_frag(
        &self,
        frag: &str,
    ) -> Option<(String, Vec<String>, Option<String>)> {
        if self.module.interfaces.is_empty() {
            return None;
        }
        let rest = frag.trim().strip_prefix("virtual")?;
        if !rest.starts_with(char::is_whitespace) {
            return None;
        }
        let head_end = rest.find(['#', '.']).unwrap_or(rest.len());
        let head: String = rest[..head_end]
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        let name = if self.module.interfaces.contains(&head) {
            head
        } else {
            let h = head.strip_prefix("interface")?;
            if !self.module.interfaces.contains(h) {
                return None;
            }
            h.to_string()
        };
        let mut tail = rest[head_end..].trim_start();
        let mut args = Vec::new();
        if let Some(t) = tail.strip_prefix('#') {
            let t = t.trim_start().strip_prefix('(')?;
            let mut depth = 1i32;
            let mut close = None;
            for (i, ch) in t.char_indices() {
                match ch {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            close = Some(i);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            let close = close?;
            args = Self::split_spec_args(&t[..close])
                .into_iter()
                .map(|a| a.trim().to_string())
                .filter(|a| !a.is_empty())
                .collect();
            tail = t[close + 1..].trim_start();
        }
        let modport = match tail.strip_prefix('.') {
            Some(m) => Some(m.chars().filter(|c| !c.is_whitespace()).collect::<String>()),
            None if tail.is_empty() => None,
            None => return None,
        };
        Some((name, args, modport))
    }

    /// §6.20.2, §6.22.1, §25.9 (#1767, #1843): default fragment for
    /// interface parameter `i`, evaluating dependent default expressions
    /// (`B = A + 1`, `D = $clog2(B) + 2`, `W = $bits(T) + A`, a real
    /// `S = R * 2.0`) with earlier interface parameters bound.
    fn vif_param_default(
        &self,
        iface: &str,
        i: usize,
        defs: &[(String, Option<String>)],
        kinds: &[VifParamKind],
        earlier_names: &[String],
        bound: &[String],
    ) -> Option<String> {
        if let Some(d) = defs.get(i).and_then(|(_, d)| d.clone()) {
            return Some(d);
        }
        let init = self
            .module
            .interface_param_default_exprs
            .get(iface)?
            .get(i)?
            .1
            .as_ref()?;
        let mut ptab: HashMap<String, Value> = HashMap::default();
        if !self.bind_vif_default_operands(init, earlier_names, bound, kinds, &mut ptab) {
            return None;
        }
        if kinds.get(i) == Some(&VifParamKind::Real) {
            let v = super::elaborate::eval_const_expr_val_env(init, &ptab);
            if v.has_xz() {
                return None;
            }
            return Some(Self::vif_real_text(v.to_f64()));
        }
        super::elaborate::const_eval_i64_with_params(init, Some(&ptab)).map(|n| n.to_string())
    }

    /// §6.20.2, §25.9: the kind of each header parameter of interface
    /// `iface`. A type parameter has a rendered default and no default
    /// expression; a real one's default expression converts to `real`.
    fn vif_param_kinds(&self, iface: &str, defs: &[(String, Option<String>)]) -> Vec<VifParamKind> {
        let exprs = self.module.interface_param_default_exprs.get(iface);
        defs.iter()
            .enumerate()
            .map(
                |(i, (_, d))| match exprs.and_then(|v| v.get(i)).and_then(|(_, e)| e.as_ref()) {
                    Some(Expression {
                        kind: ExprKind::SystemCall(__z),
                        ..
                    }) if matches!(
                        &**__z,
                        SystemCallData { name, args, .. }
                            if name == "$__xz_type_cast"
                                && matches!(
                                    args.first().map(|a| &a.kind),
                                    Some(ExprKind::TypeLiteral(dt))
                                        if matches!(**dt, DataType::Real { .. })
                                )
                    ) =>
                    {
                        VifParamKind::Real
                    }
                    None if d.is_some() => VifParamKind::Type,
                    _ => VifParamKind::Value,
                },
            )
            .collect()
    }

    /// §5.7.2: a real parameter's value as a key fragment.
    fn vif_real_text(f: f64) -> String {
        format!("{}", f)
    }

    /// §6.20.2, §25.9 (#1843): a value written for an interface parameter,
    /// spelled by value: `32'd4`, `4'b0100` and `'h4` are `4`; `3`, `3.0`
    /// and `30e-1` for a real parameter are one real. Anything else (a type,
    /// a name, a value with x or z bits) is kept as written.
    fn vif_value_text(&self, kind: Option<VifParamKind>, text: &str) -> Option<String> {
        let t = text.trim();
        let (neg, body) = match t.strip_prefix('-') {
            Some(b) => (true, b.trim_start()),
            None => (false, t),
        };
        let int = || {
            let lit = Self::parse_spec_number(body)?;
            let e = Expression::new(ExprKind::Number(Box::new(lit)), crate::ast::Span::dummy());
            super::elaborate::const_eval_i64_with_params(&e, None)
                .map(|n| if neg { n.wrapping_neg() } else { n })
        };
        match kind? {
            VifParamKind::Value => int().map(|n| n.to_string()),
            VifParamKind::Real => {
                let f = match int() {
                    Some(n) => n as f64,
                    None => {
                        let digits: String = body.chars().filter(|c| *c != '_').collect();
                        if !digits.starts_with(|c: char| c.is_ascii_digit()) {
                            return None;
                        }
                        let f = digits.parse::<f64>().ok()?;
                        if neg { -f } else { f }
                    }
                };
                Some(Self::vif_real_text(f))
            }
            VifParamKind::Type => None,
        }
    }

    /// `bind_default_operands` for an interface parameter's default: an
    /// earlier real parameter binds as a real, and `$bits(T)` of an earlier
    /// type parameter as that type's width (§20.6.2).
    fn bind_vif_default_operands(
        &self,
        e: &Expression,
        earlier: &[String],
        bound: &[String],
        kinds: &[VifParamKind],
        ptab: &mut HashMap<String, Value>,
    ) -> bool {
        let earlier_at = |nm: &str| earlier.iter().position(|p| p == nm);
        match &e.kind {
            ExprKind::Paren(x) | ExprKind::Unary { operand: x, .. } => {
                self.bind_vif_default_operands(x, earlier, bound, kinds, ptab)
            }
            ExprKind::Binary { left, right, .. } => {
                self.bind_vif_default_operands(left, earlier, bound, kinds, ptab)
                    && self.bind_vif_default_operands(right, earlier, bound, kinds, ptab)
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                self.bind_vif_default_operands(condition, earlier, bound, kinds, ptab)
                    && self.bind_vif_default_operands(then_expr, earlier, bound, kinds, ptab)
                    && self.bind_vif_default_operands(else_expr, earlier, bound, kinds, ptab)
            }
            ExprKind::SystemCall(bx_system_call) if bx_system_call.name == "$clog2" => { let (_name, args) = (&bx_system_call.name, &bx_system_call.args); args
                .iter()
                .all(|a| self.bind_vif_default_operands(a, earlier, bound, kinds, ptab)) },
            // The conversion of a real parameter's default (see
            // `vif_param_kinds`).
            ExprKind::SystemCall(bx_system_call1) if bx_system_call1.name == "$__xz_type_cast" && bx_system_call1.args.len() == 2 => {let (_name, args) = (&bx_system_call1.name, &bx_system_call1.args);
                self.bind_vif_default_operands(&args[1], earlier, bound, kinds, ptab)
            }
            ExprKind::SystemCall(bx_system_call2) if bx_system_call2.name == "$bits" && bx_system_call2.args.len() == 1 => {let (_name, args) = (&bx_system_call2.name, &bx_system_call2.args);
                let ExprKind::Ident(h) = &args[0].kind else {
                    return false;
                };
                let [seg] = h.path.as_slice() else {
                    return false;
                };
                let nm = &seg.name.name;
                if !seg.selects.is_empty() {
                    return false;
                }
                let Some(j) = earlier_at(nm) else {
                    // A built-in type keyword (`$bits(int)`) needs no binding.
                    return atom_type_keyword_width(nm).is_some();
                };
                if kinds.get(j) != Some(&VifParamKind::Type) {
                    return false;
                }
                let Some(w) = self.spec_type_text_bits(&bound[j]) else {
                    return false;
                };
                ptab.insert(nm.clone(), Value::zero(w));
                true
            }
            ExprKind::Ident(h)
                if h.path.len() == 1
                    && h.path[0].selects.is_empty()
                    && earlier_at(&h.path[0].name.name)
                        .is_some_and(|j| kinds.get(j) == Some(&VifParamKind::Real)) =>
            {
                let nm = &h.path[0].name.name;
                let Some(j) = earlier_at(nm) else {
                    return false;
                };
                let Ok(f) = bound[j].trim().parse::<f64>() else {
                    return false;
                };
                ptab.insert(nm.clone(), Value::from_f64(f));
                true
            }
            _ => self.bind_default_operands(e, earlier, bound, ptab),
        }
    }

    /// §20.6.2: the width of the type a key fragment spells (`int`,
    /// `logic[7:0]`, a typedef name, `box#(5)::item_t`).
    fn spec_type_text_bits(&self, text: &str) -> Option<u32> {
        let t = text.trim();
        match t {
            "bit" | "logic" | "reg" => return Some(1),
            "real" | "realtime" => return Some(64),
            "shortreal" => return Some(32),
            _ => {}
        }
        atom_type_keyword_width(t.split_whitespace().next()?)
            .filter(|_| {
                t.split_whitespace()
                    .skip(1)
                    .all(|w| w == "signed" || w == "unsigned")
            })
            .or_else(|| vector_fragment_width(t))
            .or_else(|| self.concrete_type_width(t))
    }

    /// The canonical (`normalize_spec_ws`) key of `virtual name#(args).modport`
    /// (§6.22.1): named arguments moved to their slots and omitted parameters
    /// filled with the interface's defaults (including dependent defaults that
    /// read earlier parameters, #1767), so `virtual I`, `virtual interface
    /// I#(int)` and `virtual I#(.T(int), .N(4))` key one specialization.
    pub(super) fn canonical_vif_frag(
        &self,
        name: &str,
        mut args: Vec<String>,
        modport: Option<String>,
    ) -> String {
        if let Some(defs) = self.module.interface_param_defaults.get(name) {
            let kinds = self.vif_param_kinds(name, defs);
            let mut slots: Vec<Option<String>> = vec![None; defs.len().max(args.len())];
            for (k, a) in args.iter().enumerate() {
                match Self::named_spec_arg(a) {
                    Some((n, v)) => {
                        if let Some(i) = defs.iter().position(|(p, _)| p == n) {
                            slots[i] = (!v.is_empty()).then(|| v.to_string());
                        }
                    }
                    None => {
                        if let Some(slot) = slots.get_mut(k) {
                            *slot = Some(a.clone());
                        }
                    }
                }
            }
            // §6.20.2 (#1843): a value matches by value, not by spelling.
            for (i, slot) in slots.iter_mut().enumerate() {
                if let Some(v) = slot
                    && let Some(t) = self.vif_value_text(kinds.get(i).copied(), v)
                {
                    *v = t;
                }
            }
            args.clear();
            let mut earlier_names: Vec<String> = Vec::with_capacity(defs.len());
            let mut hole_at: Option<usize> = None;
            for (i, s) in slots.iter().enumerate() {
                let val = s.clone().or_else(|| {
                    self.vif_param_default(name, i, defs, &kinds, &earlier_names, &args)
                });
                match val {
                    Some(v) => {
                        args.push(v);
                        if let Some((pname, _)) = defs.get(i) {
                            earlier_names.push(pname.clone());
                        }
                    }
                    None => {
                        hole_at = Some(i);
                        break;
                    }
                }
            }
            // Keep explicit arguments that appear after an unresolvable default
            // by name instead of silently dropping them (#1767).
            if let Some(start) = hole_at {
                for (j, s) in slots.iter().enumerate().skip(start + 1) {
                    if let (Some(v), Some((pname, _))) = (s, defs.get(j)) {
                        args.push(format!(".{}({})", pname, v));
                    }
                }
            }
        }
        let mut out = format!("virtual {}", name);
        if !args.is_empty() {
            out.push_str("#(");
            out.push_str(&args.join(","));
            out.push(')');
        }
        if let Some(mp) = modport {
            out.push('.');
            out.push_str(&mp);
        }
        Self::normalize_spec_ws(&out)
    }

    /// §6.18: a typedef name used as a specialization argument stands for
    /// its target type. Rendered for the target shapes a specialization key
    /// can spell the same way when written out — a virtual interface (raw
    /// arguments, resolved by the caller) and a one-keyword built-in — so
    /// `cfg_db#(vif_t)` and `cfg_db#(virtual my_if#(int))` share statics.
    /// None for classes and every other target (their keys are unchanged).
    pub(super) fn typedef_alias_frag(&self, name: &str) -> Option<String> {
        use crate::ast::types::DataType;
        let name = name.trim();
        // §6.18: a typedef stands for its target type — including one
        // declared at MODULE scope (`typedef my_pkg::Cfg CfgTQ;`), not
        // only a class-member alias. Restrict the module-table opening to
        // plain class targets so builtin-type typedefs keep their
        // existing (verbatim) keying.
        let module_class_alias = self
            .module
            .typedef_types
            .get(name)
            .map(|dt| {
                matches!(
                    dt,
                    DataType::TypeReference {
                        dimensions,
                        type_args,
                        ..
                    } if dimensions.is_empty() && type_args.is_empty()
                )
            })
            .unwrap_or(false);
        if !self.class_member_names().alias_typedefs.contains(name)
            && !module_class_alias
        {
            return None;
        }
        let mut cur = name.to_string();
        for _ in 0..8 {
            if self.module.classes.contains_key(&cur) {
                // The chain reached a CLASS. The original name already
                // spells that class (nothing to rewrite); an alias step
                // in, though, stands for the class it names — spell it
                // so the caller canonicalizes it like a direct naming.
                return if cur != name { Some(cur) } else { None };
            }
            // §6.22.1: a typedef carrying unpacked dimensions stands
            // for the ARRAY type, not its element type — never spell
            // it as the element here (`typedef int T[4]` is not `int`).
            // The lookup is class-context-aware like
            // `lookup_typedef_target`: the bare leaf a method writes
            // must find the class-qualified entry (`A::T`).
            if self
                .typedef_unpacked_dims_of(&cur)
                .is_some_and(|d| !d.is_empty())
            {
                return None;
            }
            let dt = self.lookup_typedef_target(&cur)?;
            match &dt {
                DataType::Interface {
                    name: iname,
                    modport,
                    type_args,
                    ..
                } => {
                    let mut out = format!("virtual {}", iname.name);
                    if !type_args.is_empty() {
                        let frags: Vec<String> = type_args
                            .iter()
                            .map(|e| match &e.kind {
                                ExprKind::Ident(h) if h.path.len() == 1 => {
                                    Some(h.path[0].name.name.clone())
                                }
                                _ => self.expr_to_spec_fragment(e),
                            })
                            .collect::<Option<_>>()?;
                        out.push_str(&format!("#({})", frags.join(",")));
                    }
                    if let Some(mp) = modport {
                        out.push('.');
                        out.push_str(&mp.name);
                    }
                    return Some(out);
                }
                // Built-in scalar/vector atoms and reals canonicalize to match
                // direct spellings (`typedef int unsigned u32_t` -> `bit[31:0]`).
                DataType::IntegerAtom { .. }
                | DataType::IntegerVector { .. }
                | DataType::Real { .. }
                | DataType::Simple { .. } => {
                    return crate::elaborate::data_type_to_spec_fragment(&dt);
                }
                DataType::TypeReference {
                    name: tn,
                    dimensions,
                    type_args,
                    ..
                } if dimensions.is_empty() && type_args.is_empty() => {
                    // Follow the target whether it is bare (`Cfg`) or
                    // scoped (`my_pkg::Cfg`): both are class keys in
                    // `module.classes`.
                    let target = if tn.has_scope() {
                        tn.qualified()
                    } else {
                        tn.name.name.clone()
                    };
                    if target == cur {
                        return None;
                    }
                    cur = target;
                }
                _ => return None,
            }
        }
        None
    }

    /// The unpacked dimensions a typedef `name` carries, in the enclosing
    /// class context (its class-local typedefs first) or the design.
    pub(super) fn typedef_unpacked_dims_of(
        &self,
        name: &str,
    ) -> Option<&Vec<crate::ast::types::UnpackedDimension>> {
        if let Some(Some(ctx)) = self.class_context_stack.last() {
            let mut cur = Some(ctx.as_str());
            let mut hops = 0;
            while let Some(cn) = cur {
                hops += 1;
                let Some(cd) = self.module.classes.get(cn).filter(|_| hops < 64) else {
                    break;
                };
                // §8.25: a type parameter hides a same-named typedef.
                if cd.type_param_names.iter().any(|t| t == name) {
                    return None;
                }
                if let Some(d) = cd.typedef_unpacked_dims.get(name) {
                    return Some(d);
                }
                // §6.18, §8.23: a typedef name several classes declare
                // is keyed class-qualified (`A::T`) in the class table;
                // the bare leaf a method of the declaring class writes
                // must find it, preferring this class's own qualified
                // spelling (package and specialization dropped as in
                // `lookup_typedef_target`). Only the class's own table
                // is probed: the module table keys a class typedef by
                // its bare class prefix (`agent::T`), so probing it
                // here would let a same-named class in another package
                // (`pkg2::agent` with a scalar `typedef longint T`)
                // steal this spelling's dimensions from the `agent`
                // that declared them. Elaboration already records
                // every unpacked typedef of `cd` in its own table.
                let bare = cn.split('<').next().unwrap_or(cn);
                let own = [
                    format!("{cn}::{name}"),
                    format!("{bare}::{name}"),
                    format!("{}::{name}", bare.rsplit("::").next().unwrap_or(bare)),
                ];
                for key in &own {
                    if let Some(d) = cd.typedef_unpacked_dims.get(key) {
                        return Some(d);
                    }
                }
                let mut leaf: Vec<(&String, &Vec<crate::ast::types::UnpackedDimension>)> = cd
                    .typedef_unpacked_dims
                    .iter()
                    .filter(|(k, _)| k.rsplit("::").next() == Some(name))
                    .collect();
                leaf.sort_by(|a, b| a.0.cmp(b.0));
                if leaf.len() == 1 {
                    return Some(leaf[0].1);
                }
                if cd.typedef_targets.contains_key(name)
                    || cd
                        .typedef_targets
                        .keys()
                        .any(|k| k.rsplit("::").next() == Some(name))
                {
                    // This class declares the typedef and it carries no
                    // unpacked dimensions; no outer table may answer.
                    return None;
                }
                cur = cd.extends.as_deref();
            }
        }
        self.module.typedef_unpacked_dims.get(name)
    }

    /// §6.22.1: the canonical text of the type a typedef `name` stands for
    /// when it carries unpacked dimensions (`typedef T tq_t[$]` in
    /// `mon#(int)` -> `int[$]`); None for any other name. Two typedefs of
    /// MATCHING types — same element type, same kind of array, the same
    /// bounds for a fixed-size one — give the same text.
    pub(super) fn unpacked_typedef_type_key(&self, name: &str, depth: u32) -> Option<String> {
        use crate::ast::types::UnpackedDimension as U;
        if depth > 8 {
            return None;
        }
        // `pkg::td`: a package typedef is tabled under its bare name.
        let name = match name.rsplit_once("::") {
            Some((pkg, leaf))
                if self.module.packages.contains(pkg)
                    && self.typedef_unpacked_dims_of(name).is_none() =>
            {
                leaf
            }
            _ => name,
        };
        let Some(dims) = self
            .typedef_unpacked_dims_of(name)
            .filter(|d| !d.is_empty())
        else {
            // A typedef of an unpacked typedef (`typedef intq_t q3_t;`), or of
            // a type parameter bound to one, names the same type.
            let DataType::TypeReference {
                name: tn,
                dimensions,
                type_args,
                ..
            } = self.lookup_typedef_target(name)?
            else {
                return None;
            };
            if !dimensions.is_empty() || !type_args.is_empty() {
                return None;
            }
            let mut target = if tn.has_scope() {
                format!(
                    "{}::{}",
                    tn.scopes
                        .iter()
                        .map(|s| s.name.name.as_str())
                        .collect::<Vec<_>>()
                        .join("::"),
                    tn.name.name
                )
            } else {
                tn.name.name.clone()
            };
            if let Some(b) = self.resolve_type_param_binding(&target) {
                target = b;
            }
            if target == name {
                return None;
            }
            return self.unpacked_typedef_type_key(&target, depth + 1);
        };
        let elem = self.lookup_typedef_target(name)?;
        let mut out = self.type_key_of_elem(&elem, depth)?;
        let params = &self.module.parameters;
        let ev = |e: &Expression| super::elaborate::const_eval_i64_with_params(e, Some(params));
        for d in dims {
            match d {
                U::Queue { max_size: None, .. } => out.push_str("[$]"),
                U::Queue {
                    max_size: Some(m), ..
                } => out.push_str(&format!("[$:{}]", ev(m)?)),
                U::Unsized(_) => out.push_str("[]"),
                U::Associative {
                    data_type: None, ..
                } => out.push_str("[*]"),
                U::Associative {
                    data_type: Some(k), ..
                } => out.push_str(&format!("[{}]", self.type_key_of_elem(k, depth)?)),
                U::Range { left, right, .. } => {
                    out.push_str(&format!("[{}:{}]", ev(left)?, ev(right)?))
                }
                U::Expression { expr, .. } => out.push_str(&format!("[0:{}]", ev(expr)? - 1)),
            }
        }
        Some(out)
    }

    /// The canonical text of an element (or key) type for
    /// `unpacked_typedef_type_key`: a type parameter follows its binding, a
    /// typedef its target; built-in types render with their signing.
    pub(super) fn type_key_of_elem(&self, dt: &DataType, depth: u32) -> Option<String> {
        match dt {
            DataType::TypeReference {
                name,
                dimensions,
                type_args,
                ..
            } if dimensions.is_empty() && type_args.is_empty() && !name.has_scope() => {
                let mut n = name.name.name.clone();
                if let Some(b) = self.resolve_type_param_binding(&n) {
                    n = b;
                }
                if let Some(k) = self.unpacked_typedef_type_key(&n, depth + 1) {
                    return Some(k);
                }
                if !self.module.classes.contains_key(&n)
                    && let Some(t) = self.lookup_typedef_target(&n)
                    && !matches!(&t, DataType::TypeReference { name: tn, .. } if tn.name.name == n)
                    && depth < 8
                {
                    return self.type_key_of_elem(&t, depth + 1);
                }
                Some(crate::elaborate::canonicalize_builtin_type_fragment(&n).unwrap_or(n))
            }
            _ => crate::elaborate::data_type_to_spec_fragment(dt),
        }
    }

    /// §6.22.1: the key that stands, in specialization keys, for the
    /// unpacked array type the typedef `name` names: the first (by name)
    /// design-level typedef of a matching type. `db#(intq_t)` and
    /// `db#(tq_t)` (`typedef T tq_t[$]` inside `mon#(int)`) are one
    /// specialization. When no design-level typedef spells the type (a
    /// class-local `typedef int T[4]`), the type's own canonical text
    /// is the key, dimensions included — the bare leaf would collide
    /// with a same-named typedef of another type in another class, and
    /// the element type alone would collapse `box#(int[4])` onto
    /// `box#(int)`. None when `name` is no unpacked typedef; the
    /// name set is the fast reject, so a fragment that is no unpacked
    /// typedef never pays for a type-key computation.
    pub(super) fn unpacked_typedef_rep(&self, name: &str) -> Option<String> {
        let names = self.unpacked_typedef_names.get_or_init(|| {
            let mut set: HashSet<String> = HashSet::default();
            let add = |n: &str, set: &mut HashSet<String>| {
                set.insert(n.to_string());
                if let Some((_, leaf)) = n.rsplit_once("::") {
                    set.insert(leaf.to_string());
                }
            };
            for n in self.module.typedef_unpacked_dims.keys() {
                add(n, &mut set);
            }
            for cd in self.module.classes.values() {
                for n in cd.typedef_unpacked_dims.keys() {
                    add(n, &mut set);
                }
            }
            // Aliases of those (`typedef intq_t q3_t;`), to a fixed point.
            let aliases: Vec<(&String, &String)> = self
                .module
                .typedef_types
                .iter()
                .chain(
                    self.module
                        .classes
                        .values()
                        .flat_map(|c| c.typedef_targets.iter()),
                )
                .filter_map(|(n, dt)| match dt {
                    DataType::TypeReference {
                        name: tn,
                        dimensions,
                        type_args,
                        ..
                    } if dimensions.is_empty() && type_args.is_empty() => Some((n, &tn.name.name)),
                    _ => None,
                })
                .collect();
            loop {
                let before = set.len();
                for (n, t) in &aliases {
                    if set.contains(t.as_str()) && !set.contains(n.as_str()) {
                        add(n, &mut set);
                    }
                }
                if set.len() == before {
                    break;
                }
            }
            set
        });
        if !names.contains(name)
            && !name
                .rsplit_once("::")
                .is_some_and(|(_, leaf)| names.contains(leaf))
        {
            return None;
        }
        let key = self.unpacked_typedef_type_key(name, 0)?;
        let reps = self.unpacked_typedef_reps.get_or_init(|| {
            // Typedefs declared at design level (module, package, $unit),
            // keyed by their type outside any class context.
            let mut names: Vec<&String> = self
                .module
                .typedef_unpacked_dims
                .keys()
                .filter(|n| {
                    // Not a class's own typedef (bare, or `cls::td`).
                    !self
                        .module
                        .classes
                        .values()
                        .any(|c| c.typedef_targets.contains_key(n.as_str()))
                        && !n
                            .rsplit_once("::")
                            .is_some_and(|(h, _)| self.module.classes.contains_key(h))
                })
                .collect();
            names.sort_by_key(|n| (n.contains("::"), n.as_str()));
            let mut m: HashMap<String, String> = HashMap::default();
            for n in names {
                if let Some(k) = self.unpacked_typedef_type_key(n, 0) {
                    m.entry(k).or_insert_with(|| n.clone());
                }
            }
            m
        });
        Some(reps.get(&key).cloned().unwrap_or(key))
    }

    /// Normalize layout whitespace outside of double-quoted string literals so that
    /// sig fragments that differ only in spacing (the parser's spaced
    /// reconstruction `special_comp # ( 1 )` vs a typedef-resolved
    /// `special_comp#(1)`) key to the same per-spec static cell.
    pub(super) fn normalize_spec_ws(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        let mut in_str = false;
        let mut chars = s.char_indices().peekable();
        while let Some((index, ch)) = chars.next() {
            if ch == '"' {
                in_str = !in_str;
                out.push(ch);
            } else if in_str {
                out.push(ch);
            } else if ch.is_whitespace() {
                let mut next = index + ch.len_utf8();
                while let Some(&(i, c)) = chars.peek() {
                    if !c.is_whitespace() {
                        break;
                    }
                    next = i + c.len_utf8();
                    chars.next();
                }
                // §6.11 / §8.25: `byte unsigned` is a qualified builtin,
                // while `byteunsigned` can name an unrelated typedef.
                let word = out
                    .rsplit(|c: char| !c.is_alphanumeric() && c != '_')
                    .next()
                    .unwrap_or("");
                let integral = matches!(
                    word,
                    "byte"
                        | "shortint"
                        | "int"
                        | "longint"
                        | "integer"
                        | "time"
                        | "bit"
                        | "logic"
                        | "reg"
                );
                let tail = &s[next..];
                let signing = tail
                    .strip_prefix("unsigned")
                    .or_else(|| tail.strip_prefix("signed"))
                    .is_some_and(|rest| {
                        rest.chars()
                            .next()
                            .is_none_or(|c| !c.is_alphanumeric() && c != '_')
                    });
                // §25.9: `virtual bus_if` is an interface type, while
                // `virtualbus_if` can name an unrelated class.
                let vif = word == "virtual"
                    && tail.starts_with(|c: char| c.is_alphabetic() || c == '_');
                if (integral && signing) || vif {
                    out.push(' ');
                }
            } else {
                out.push(ch);
            }
        }
        out
    }

    pub(super) fn instantiate_class(
        &mut self,
        class_def: &crate::compiler::elaborate::ElaboratedClass,
        args: &[Expression],
    ) -> Value {
        self.instantiate_class_with_type_args(class_def, args, None)
    }

    /// Resolve a class PROPERTY's declared `#(...)` specialization args by
    /// walking the current `this` instance's class hierarchy. Locals are in
    /// `var_type_args` and module-level decls in `class_type_args`, but a
    /// class property typed with a parameterized type
    /// (`special_comp#(1) a1;`) had neither, so `this.a1 = new(...)` bound no
    /// type-args and value parameters defaulted — collapsing `#(1)`/`#(2)`
    /// to `#(0)`. Elaboration now records these in
    /// `ElaboratedClass::property_type_args`; this looks them up.
    pub(super) fn this_property_type_args(&self, prop_name: &str) -> Option<Vec<Expression>> {
        let h = self.this_stack.last().copied().flatten()?;
        let class_name = self
            .heap
            .get(h)
            .and_then(|o| o.as_ref())?
            .class_name
            .as_str();
        let mut cur = self.module.classes.get(class_name).cloned();
        while let Some(c) = cur {
            if let Some(ta) = c.property_type_args.get(prop_name) {
                return Some(ta.clone());
            }
            cur = c
                .extends
                .as_ref()
                .and_then(|e| self.module.classes.get(e).cloned());
        }
        None
    }

    /// Resolve the declared `#(...)` specialization args to use when
    /// constructing `lvalue = new(...)`. Checks module-level decls, then
    /// procedural locals, then class properties of the current `this`
    /// instance. `resolved_name` is the lvalue's `resolve_hier_name` result
    /// (used as the key for the first two); the property fallback keys off
    /// the lvalue's leaf identifier so `this.prop` and bare `prop` both work.
    pub(super) fn resolve_ctor_type_args(
        &self,
        lvalue: &Expression,
        resolved_name: Option<&str>,
    ) -> Option<Vec<Expression>> {
        if let Some(n) = resolved_name {
            if let Some(dt) = self.module.var_decl_types.get(n)
                && let Some(args) = self.scoped_class_type_args(dt)
            {
                return Some(args);
            }
            if let Some(ta) = self.module.class_type_args.get(n) {
                return Some(ta.clone());
            }
            if let Some(ta) = self.var_type_args.get(n) {
                return Some(ta.clone());
            }
        }
        if let Some(ta) = self.member_target_type_args(lvalue) {
            return Some(ta);
        }
        if let ExprKind::Ident(lh) = &lvalue.kind {
            if let Some(leaf) = lh.path.last() {
                if let Some(ta) = self.this_property_type_args(&leaf.name.name) {
                    return Some(ta);
                }
            }
        }
        None
    }

    /// §8.8, §8.25: `obj.m = new` (or `this.m = new`) where the class of
    /// `obj` declares `C #(args) m;` constructs that specialization, as a
    /// bare `m = new` in a method of `obj` would. Only where `args` mean the
    /// same in the running scope: `obj` is `this`, or the declaring class
    /// has no parameters (a parameterized owner's member specialization is
    /// `receiver_member_spec`'s).
    fn member_target_type_args(&self, lvalue: &Expression) -> Option<Vec<Expression>> {
        let (owner, cn, prop) = self.member_target_decl(lvalue)?;
        let cd = self.module.classes.get(&cn)?;
        let is_this = self.this_stack.last().copied().flatten() == Some(owner);
        if !is_this && self.class_is_parameterized(&cn) {
            return None;
        }
        cd.property_type_args
            .get(&prop)
            .filter(|ta| !ta.is_empty())
            .cloned()
    }

    /// For a `new` target naming a member through an object (`obj.m`,
    /// `this.m`): the object, the class in its chain that declares the
    /// member, and the member's name. `None` for any other target, a null
    /// object, or a collection member (an element of one is constructed on
    /// the element path of `exec_stmt_blocking_assign_body`).
    fn member_target_decl(&self, lvalue: &Expression) -> Option<(usize, String, String)> {
        let (owner, prop) = match &lvalue.kind {
            ExprKind::MemberAccess(bx_member_access4) => {let (expr, member) = (&bx_member_access4.expr, &bx_member_access4.member);
                (self.eval_handle_expr(expr)?, member.name.as_str())
            }
            ExprKind::Ident(h)
                if h.path.len() == 2 && h.path.iter().all(|s| s.selects.is_empty()) =>
            {
                (
                    self.eval_ident_handle(&h.path[0].name.name)?,
                    h.path[1].name.name.as_str(),
                )
            }
            _ => return None,
        };
        if owner == 0 {
            return None;
        }
        let mut cur = Some(self.heap.get(owner)?.as_ref()?.class_name.to_string());
        for _ in 0..64 {
            let cn = cur?;
            let cd = self.module.classes.get(&cn)?;
            if cd.properties.contains_key(prop) {
                let coll = cd.array_properties.contains_key(prop)
                    || cd.array_nd_properties.contains_key(prop)
                    || cd.queue_properties.contains_key(prop)
                    || cd.assoc_properties.contains_key(prop);
                if coll {
                    return None;
                }
                return Some((owner, cn, prop.to_string()));
            }
            cur = cd.extends.clone();
        }
        None
    }

    /// When the lvalue is a class MEMBER whose declared type is a TYPEDEF
    /// ALIAS to a PARAMETERIZED class — e.g. UVM's
    /// `typedef uvm_object_string_pool#(uvm_event#(uvm_object))
    /// uvm_event_pool;  ...  uvm_event_pool event_pool;` — recover the
    /// target specialization `(base, sig)` so a later
    /// `event_pool = new(...)` binds the pool's `T` to the concrete
    /// element (`uvm_event#(uvm_object)`) instead of the class default
    /// (`uvm_object`). The field's own `#(...)` is empty (the args live on
    /// the alias target), so `get_expr_type_name` returns just the base
    /// class and `resolve_ctor_type_args` finds no args.
    ///
    /// Returns the specialization only when the member's raw declared type
    /// is a typedef alias (not a direct class/`#` spelling). Walks the
    /// `this`-instance inheritance chain so a base-class property (e.g.
    /// `uvm_component.event_pool`) resolves from a derived component.
    pub(super) fn this_member_typedef_spec(&self, lvalue: &Expression) -> Option<(String, String)> {
        // §8.8: `obj.m = new` through another object (or an element of its
        // member array) declares `m` in `obj`'s class, not in `this`'s.
        if let Some((owner, cn, prop)) = self.member_target_decl(lvalue)
            && self.this_stack.last().copied().flatten() != Some(owner)
            && !self.class_is_parameterized(&cn)
        {
            let raw = self.module.classes.get(&cn)?.properties.get(&prop)?.type_name.as_ref()?;
            return self.resolve_typedef_spec(raw);
        }
        let leaf = match &lvalue.kind {
            ExprKind::Ident(h) => h.path.last()?.name.name.clone(),
            ExprKind::MemberAccess(bx_member_access5) => { let member = &bx_member_access5.member; member.name.clone() },
            _ => return None,
        };
        let h = self.this_stack.last().copied().flatten()?;
        let this_cn = self
            .heap
            .get(h)
            .and_then(|o| o.as_ref())?
            .class_name
            .as_str();
        let mut cur = Some(this_cn);
        while let Some(cn) = cur {
            let cd = self.module.classes.get(cn)?;
            if let Some(prop) = cd.properties.get(&leaf) {
                if let Some(raw) = &prop.type_name {
                    // `raw` is the declared type name. If it is a typedef
                    // alias to a parameterized class, `resolve_typedef_spec`
                    // follows it. Base classes / non-aliases yield None.
                    if let Some(spec) = self.resolve_typedef_spec(raw) {
                        return Some(spec);
                    }
                }
                return None;
            }
            cur = cd.extends.as_deref();
        }
        None
    }

    /// §8.25: `obj.m = new` where `obj` is another object of a parameterized
    /// class and `m` is declared through that class's parameters (`self_t
    /// m;` with `typedef G#(T) self_t;`, or `G#(T) m;`): the specialization
    /// `(base, sig)` those parameters name on `obj`, as a method of `obj`
    /// executing `m = new` would build. `None` when the lvalue has no such
    /// receiver or the member's type takes no parameters.
    pub(super) fn receiver_member_spec(&mut self, lvalue: &Expression) -> Option<(String, String)> {
        let (recv, prop) = Self::split_trailing_member(lvalue)?;
        // Only a receiver that names an object (no call to run twice).
        fn names_object(e: &Expression) -> bool {
            match &e.kind {
                ExprKind::Ident(_) => true,
                ExprKind::MemberAccess(bx_member_access6) => { let expr = &bx_member_access6.expr; names_object(expr) },
                ExprKind::Index { expr, index } => {
                    names_object(expr)
                        && matches!(index.kind, ExprKind::Ident(_) | ExprKind::Number(_))
                }
                _ => false,
            }
        }
        if !names_object(&recv) {
            return None;
        }
        let h = self.eval_expr(&recv).to_u64()? as usize;
        if h == 0 || self.this_stack.last().copied().flatten() == Some(h) {
            return None;
        }
        let inst = self.heap.get(h)?.as_ref()?;
        if inst.spec().is_none() && inst.type_bindings().is_empty() {
            return None;
        }
        let (cls, spec) = (inst.class_name.to_string(), inst.spec().cloned());
        // The class in `obj`'s chain that declares `m`, and its declared type.
        let mut cur = Some(cls.as_str());
        let mut decl = None;
        for _ in 0..64 {
            let Some(cd) = cur.and_then(|c| self.module.classes.get(c)) else {
                break;
            };
            if let Some(sig) = cd.properties.get(&prop) {
                decl = Some((
                    sig.type_name.clone()?,
                    cd.property_type_args.get(&prop).cloned(),
                ));
                break;
            }
            cur = cd.extends.as_deref();
        }
        let (tn, args) = decl?;
        let saved_spec = std::mem::replace(&mut self.current_spec, spec);
        self.this_stack.push(Some(h));
        self.class_context_stack.push(Some(cls));
        let out = match args.filter(|a| !a.is_empty()) {
            // `G#(T) m;`: the arguments resolved through `obj`'s bindings.
            Some(type_args) => {
                let dt = DataType::TypeReference {
                    name: Box::new(crate::ast::types::TypeName {
                        scopes: Vec::new(),
                        name: crate::ast::Identifier {
                            name: tn.to_string(),
                            span: crate::ast::Span::dummy(),
                        },
                        span: crate::ast::Span::dummy(),
                        bound: Default::default(),
                    }),
                    dimensions: Vec::new(),
                    type_args,
                    span: crate::ast::Span::dummy(),
                };
                self.spec_from_typedef_dt(&dt)
            }
            // `self_t m;`: a typedef of a specialization.
            None => self.resolve_typedef_spec(&tn),
        };
        self.class_context_stack.pop();
        self.this_stack.pop();
        self.current_spec = saved_spec;
        out
    }

    /// Value parameters of the running instance, for a specialization
    /// argument evaluated in that instance's scope (`item #(H, D)` inside
    /// `my_seq #(32, 194)`). A static/free frame is a boundary: its caller's
    /// object does not supply the callee's lexical parameters.
    pub(super) fn enclosing_value_params(&mut self) -> Option<HashMap<String, Value>> {
        let lexical = self.class_context_stack.last()?.as_ref()?.clone();
        let mut map: HashMap<String, Value> = HashMap::default();
        let mut names = Vec::new();
        let instance = self
            .this_stack
            .last()
            .copied()
            .flatten()
            .and_then(|h| self.heap.get(h))
            .and_then(|o| o.as_ref());
        let mut cn: Option<&str> = Some(&lexical);
        for _ in 0..64 {
            let Some(cd) = cn.and_then(|c| self.module.classes.get(c)) else {
                break;
            };
            for (n, _) in cd.param_defaults.iter() {
                if cd.type_param_names.iter().any(|t| t == n) {
                    continue;
                }
                if !names.contains(n) {
                    names.push(n.clone());
                }
                if let Some(v) = instance.and_then(|inst| {
                    inst.read_prop(&format!("{}::{}", cd.name, n))
                        .or_else(|| inst.read_prop(n))
                }) {
                    map.entry(n.clone()).or_insert_with(|| v.clone());
                }
            }
            cn = cd.extends.as_deref();
        }
        let saved = self.current_spec.clone();
        self.current_spec = self.lexical_value_spec();
        for name in names {
            if let Some(value) = self.resolve_value_param_in_current(&name) {
                map.insert(name, value);
            }
        }
        self.current_spec = saved;
        (!map.is_empty()).then_some(map)
    }

    /// IEEE 1800-2017 §6.20.2 / §8.25: the value of the declared default `e`
    /// of a parameter of `chain[0]` (the declaring class, `chain[1..]` its
    /// ancestors) for an object under construction. A default belongs to the
    /// CLASS's scope, where the parameters before it are visible with the
    /// values THIS specialization bound (`int D = W*2`) — not to the `new`
    /// call site, where `W` read x or, worse, a same-named parameter of the
    /// calling module.
    pub(super) fn eval_param_default(
        &mut self,
        e: &Expression,
        chain: &[std::sync::Arc<crate::compiler::elaborate::ElaboratedClass>],
        instance: &ClassInstance,
        leaf_spec: &Option<(String, String)>,
    ) -> Value {
        let Some(decl) = chain.first() else {
            return self.eval_expr(e);
        };
        // The parameters bound so far on this chain, the declaring class's
        // shadowing its ancestors'.
        let mut frame = self.take_pooled_frame();
        for c in chain {
            for (pn, _) in c.param_defaults.iter() {
                if let Some(v) = instance.get_unslotted_prop(pn) {
                    frame.entry(pn.clone()).or_insert_with(|| v.clone());
                }
            }
        }
        // A type parameter in the default (`int W = $bits(U)`) resolves
        // through the declaring class's specialization.
        let leaf = instance.class_name.as_str();
        let leaf_spec = leaf_spec
            .clone()
            .or_else(|| self.current_spec.clone().filter(|(b, _)| b == leaf));
        let spec = if decl.name == leaf {
            leaf_spec
        } else if let Some((_, lsig)) = leaf_spec {
            self.ancestor_spec(leaf, &lsig, &decl.name).map(|s| {
                (
                    decl.name.clone(),
                    self.canonicalize_spec_sig(&decl.name, &s),
                )
            })
        } else {
            self.static_receiver_spec(leaf, &decl.name)
        };
        let saved_spec = std::mem::replace(&mut self.current_spec, spec);
        self.class_context_stack.push(Some(decl.name.clone()));
        self.this_stack.push(None);
        self.push_local_frame(frame);
        let v = self.eval_expr(e);
        self.pop_local_frame();
        self.this_stack.pop();
        self.class_context_stack.pop();
        self.current_spec = saved_spec;
        v
    }

    /// §8.23/§8.25: the `#(...)` arguments for building `nested` — a class
    /// declared inside a parameterized class, which the elaborator gives the
    /// enclosing class's parameters first — from inside a method of the
    /// enclosing object: that object's binding of each such parameter.
    /// `None` when `nested` is no such class or `this` is not an object of
    /// the enclosing class.
    pub(super) fn enclosing_param_args(
        &self,
        nested: &crate::compiler::elaborate::ElaboratedClass,
    ) -> Option<Vec<Expression>> {
        let enc = nested.enclosing.as_deref()?;
        let enc_cd = self.module.classes.get(enc)?;
        if enc_cd.param_order.is_empty() {
            return None;
        }
        let h = self.this_stack.last().copied().flatten()?;
        let inst = self.heap.get(h)?.as_ref()?;
        if inst.class_name != enc && !self.class_extends(&inst.class_name, enc) {
            return None;
        }
        let span = crate::ast::Span::dummy();
        let mut out = Vec::new();
        for p in nested.param_order.iter() {
            if !enc_cd.param_order.contains(p) {
                break;
            }
            let e = if enc_cd.type_param_names.contains(p) {
                let b = self.obj_type_param(h, enc, p)?;
                let b = b.trim();
                if b.chars()
                    .all(|c| c.is_alphanumeric() || c == '_' || c == ':')
                {
                    Expression::new(
                        ExprKind::Ident(Box::new(crate::ast::expr::HierarchicalIdentifier {
                            root: None,
                            module_scoped: false,
                            path: vec![crate::ast::expr::HierPathSegment {
                                name: crate::ast::Identifier {
                                    name: b.to_string(),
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
                } else {
                    Expression::new(
                        ExprKind::TypeLiteral(Box::new(self.bound_type_dt(b)?)),
                        span,
                    )
                }
            } else {
                let v = inst.get_unslotted_prop(p)?;
                if v.has_xz() {
                    return None;
                }
                Expression::new(
                    ExprKind::Number(Box::new(crate::ast::expr::NumberLiteral::Integer {
                        size: None,
                        signed: false,
                        base: crate::ast::expr::NumberBase::Decimal,
                        value: v.to_u64()?.to_string(),
                        cached_val: crate::ast::cache::LiteralCache::new(None),
                    })),
                    span,
                )
            };
            out.push(e);
        }
        (!out.is_empty()).then_some(out)
    }

    /// Whether an unslotted class-PROPERTY queue / plain dynamic array
    /// (`int qq[$:8]`, `typedef int da_t[]; da_t d;`, `bit [W-1:0] q[$]`) is a
    /// plain 1-D sequence with a scalar/packed-leaf element that can live
    /// per-object on the instance's `extra` map instead of the global owned
    /// `{h}#...` metadata tables. Returns `(StructCollKind, is_signed)`.
    ///
    /// Mirrors the struct-member admission in `extra_seq_scalar_1d` and the
    /// slotted-eligible `slottable_1d_seq_meta`: nested collections
    /// (dynamic-of-assoc, multi-dim shapes), unpacked member-wise struct and
    /// class-handle elements stay on the global path, as do
    /// type-parameter-typed elements (their derived element type is not fixed
    /// until after `new()`'s property loop).
    fn class_prop_extra_seq_1d(
        &self,
        cdef: &crate::compiler::elaborate::ElaboratedClass,
        chain: &[std::sync::Arc<crate::compiler::elaborate::ElaboratedClass>],
        prop: &str,
    ) -> Option<(super::class_state::StructCollKind, bool)> {
        use crate::ast::types::{DataType, UnpackedDimension as UD};
        // Only a bare (path-free) simple property name; `[`, `.` and `::` names
        // are nested / M3 / multi-dim and stay global.
        if prop.bytes().any(|b| matches!(b, b'[' | b'.')) {
            return None;
        }
        // Leave associative, dynamic-of-assoc and multi-dim-shape collections
        // on the global tables (M3 routes the dynamic-of-assoc rows).
        if cdef.assoc_properties.contains_key(prop)
            || cdef.dynamic_tail_properties.contains_key(prop)
            || cdef.dynamic_assoc_properties.contains_key(prop)
            || cdef.prop_coll_shapes.contains_key(prop)
        {
            return None;
        }
        let kind = if cdef.queue_property_names.contains(prop) {
            super::class_state::StructCollKind::Queue
        } else {
            super::class_state::StructCollKind::Dynamic
        };
        let Some(raw_dt) = cdef.property_types.get(prop) else {
            return None;
        };
        let has_type_params = chain.iter().any(|c| !c.type_param_names.is_empty());
        let is_type_param = |tn: &str| {
            chain
                .iter()
                .any(|c| c.type_param_names.iter().any(|t| t == tn))
        };
        // Type-parameter-typed elements are unresolved at `new()` time (their
        // bindings are fixed later in `instantiate_class_in_scope`); keep them
        // on the global path.
        if has_type_params
            && (matches!(raw_dt, DataType::TypeReference { name, .. }
                if is_type_param(name.name.name.as_str()))
                || self
                    .bind_type_params_in(
                        raw_dt,
                        &|name| is_type_param(name).then(|| "int".to_string()),
                    )
                    .is_some())
        {
            return None;
        }
        let decl_dt = self.class_prop_decl_type(cdef, prop).unwrap_or(raw_dt);
        let end_dt = self.typedef_chain_end(decl_dt);
        // A typedef that spans unpacked dimensions (`typedef int d2[][4]; d2 m;`)
        // is only a plain 1-D sequence when it carries exactly one unsized/queue
        // dimension; anything else keeps its rows global.
        if let DataType::TypeReference { name, .. } = decl_dt {
            let tn = name.name.name.as_str();
            if let Some(dims) = cdef
                .typedef_unpacked_dims
                .get(tn)
                .or_else(|| self.module.typedef_unpacked_dims.get(tn))
            {
                let plain_1d = dims.len() == 1
                    && matches!(
                        dims[0],
                        UD::Queue { .. } | UD::Unsized(_)
                    );
                if !plain_1d {
                    return None;
                }
            }
        }
        // Class handles and unresolved type refs are deferred (their GC trace
        // would need the global tables); unpacked member-wise structs keep
        // their rows external.
        if self.is_class_type(end_dt)
            || matches!(end_dt, DataType::TypeReference { .. })
            || matches!(end_dt, DataType::Struct(su) if !su.packed || Self::spreads_member_wise(su))
        {
            return None;
        }
        let is_signed = cdef.property_types.get(prop).is_some_and(|dt| {
            matches!(
                dt,
                DataType::IntegerAtom { .. } | DataType::IntegerVector { .. }
            ) && super::elaborate::is_type_signed_resolved(dt, &self.module.typedef_types)
        });
        Some((kind, is_signed))
    }

    /// Associative key metadata `(string_key, assoc_index_width, key_is_class)`
    /// for each associative dimension in `tail`.
    pub(super) fn assoc_tail_key_meta(
        &self,
        tail: &[crate::ast::types::UnpackedDimension],
    ) -> Option<Vec<(bool, Option<(u32, bool)>, bool)>> {
        use crate::ast::types::UnpackedDimension as UD;
        if tail.is_empty() {
            return None;
        }
        let mut out = Vec::with_capacity(tail.len());
        for dim in tail {
            let UD::Associative { data_type, .. } = dim else {
                return None;
            };
            let string_key = self.string_keyed_dim(dim);
            let (index, key_type) = super::elaborate::assoc_key_type_info(
                data_type.as_deref(),
                &self.module.parameters,
                &self.module.typedefs,
                &self.module.typedef_types,
            );
            let key_is_class =
                key_type.as_deref().is_some_and(|t| self.module.classes.contains_key(t));
            out.push((string_key, index, key_is_class));
        }
        Some(out)
    }

    /// Whether an unslotted class-PROPERTY dynamic-of-assoc member
    /// (`int dw[][string]`, `int d2[][Key]`, `int v[][int][string]`) is a
    /// per-object `rows_external && rows_assoc` Dynamic parent whose element
    /// rows (assoc collections `prop[0]`, `prop[0][5]`, ...) live in the same
    /// instance `extra` map. Returns per-level `(string_key,
    /// assoc_index_width, key_is_class)` derived from the declared assoc tail
    /// (mirroring the struct-member admission in `extra_dyn_of_assoc`). The
    /// parent's size rides its `extra` Seq-of-zeros counter; depth-1 rows
    /// materialize on first `new[]` by `register_dynamic_assoc_tail`, and
    /// deeper nested rows lazily on write.
    fn class_prop_dyn_of_assoc_parent(
        &self,
        cdef: &crate::compiler::elaborate::ElaboratedClass,
        prop: &str,
    ) -> Option<Vec<(bool, Option<(u32, bool)>, bool)>> {
        // Only a bare (path-free) simple property name; `[`, `.` and `::` names
        // are nested / M3-discarded struct paths.
        if prop.bytes().any(|b| matches!(b, b'[' | b'.')) {
            return None;
        }
        let tail = cdef.dynamic_assoc_properties.get(prop)?;
        self.assoc_tail_key_meta(tail)
    }

    /// Resolve one `KeyKind` associative dimension into `(string_key,
    /// assoc_index_width, key_is_class)`, resolving class-local type params and
    /// typedefs against `cdef` and `instance`.
    pub(super) fn resolve_coll_key_meta(
        &self,
        cdef: &crate::compiler::elaborate::ElaboratedClass,
        kk: &super::elaborate::KeyKind,
        instance: &super::class_state::ClassInstance,
        chain_refs: &[&crate::compiler::elaborate::ElaboratedClass],
        ci: usize,
    ) -> (bool, Option<(u32, bool)>, bool) {
        use crate::ast::types::{DataType, SimpleType};
        use super::elaborate::KeyKind;
        match kk {
            KeyKind::String => (true, None, false),
            KeyKind::Wildcard => (false, None, false),
            KeyKind::Integral { width, signed, .. } => (false, Some((*width, *signed)), false),
            KeyKind::Typed(tn) => {
                let resolved_name = if cdef.type_param_names.iter().any(|t| t == tn) {
                    Self::carried_type_binding(instance.type_bindings(), chain_refs, ci, tn)
                        .unwrap_or_else(|| tn.clone())
                } else {
                    tn.clone()
                };
                let base_name = resolved_name.split('#').next().unwrap_or(&resolved_name);
                if base_name == "string" {
                    (true, None, false)
                } else if self.module.classes.contains_key(base_name) {
                    (false, None, true)
                } else if let Some((w, signed)) = match base_name {
                    "byte" => Some((8, true)),
                    "shortint" => Some((16, true)),
                    "int" => Some((32, true)),
                    "longint" => Some((64, true)),
                    "integer" => Some((32, true)),
                    "time" => Some((64, false)),
                    "bit" | "logic" | "reg" => Some((1, false)),
                    _ => None,
                } {
                    (false, Some((w, signed)), false)
                } else if let Some(dt) = cdef
                    .typedef_targets
                    .get(base_name)
                    .or_else(|| self.module.typedef_types.get(base_name))
                {
                    let r = super::elaborate::resolve_typedef_chain(
                        dt,
                        &self.module.typedef_types,
                    );
                    if matches!(r, DataType::Simple { kind: SimpleType::String, .. }) {
                        (true, None, false)
                    } else if let DataType::TypeReference { name: tr, .. } = r
                        && self.module.classes.contains_key(&tr.name.name)
                    {
                        (false, None, true)
                    } else {
                        let w = super::elaborate::resolve_type_width(
                            r,
                            Some(&self.module.parameters),
                            Some(&self.module.typedefs),
                        );
                        if w > 0 {
                            let signed = super::elaborate::is_type_signed_resolved(
                                r,
                                &self.module.typedef_types,
                            );
                            (false, Some((w, signed)), false)
                        } else {
                            (false, None, false)
                        }
                    }
                } else if let Some(&w) = self.module.typedefs.get(base_name) {
                    (false, Some((w, false)), false)
                } else {
                    (false, None, false)
                }
            }
            KeyKind::Unknown => (false, None, false),
        }
    }

    /// Whether a class-PROPERTY associative array whose element is recursively
    /// associative (`int sz[int][string]`, `Leaf lf[string][int]`,
    /// `int w[string][string]`) is a per-object `rows_external && rows_assoc`
    /// Assoc parent whose nested rows (`prop[k]`, `prop[k][k2]`, ...) live in
    /// the same instance `extra` map. Returns per-level `(string_key,
    /// assoc_index_width, key_is_class)` starting at level 0 (the property
    /// itself), derived from `prop_coll_shapes` (where every dim is `Dim::Assoc`).
    fn class_prop_assoc_of_assoc_parent(
        &self,
        cdef: &crate::compiler::elaborate::ElaboratedClass,
        prop: &str,
        instance: &super::class_state::ClassInstance,
        chain: &[std::sync::Arc<crate::compiler::elaborate::ElaboratedClass>],
        ci: usize,
    ) -> Option<Vec<(bool, Option<(u32, bool)>, bool)>> {
        use super::elaborate::Dim;
        if !Self::is_assoc_of_assoc_prop(cdef, prop) {
            return None;
        }
        let shape = cdef.prop_coll_shapes.get(prop)?;
        let chain_refs: Vec<&crate::compiler::elaborate::ElaboratedClass> =
            chain.iter().map(|c| c.as_ref()).collect();
        let mut out = Vec::with_capacity(shape.dims.len());
        for (level, dim) in shape.dims.iter().enumerate() {
            let Dim::Assoc(kk) = dim else {
                return None;
            };
            let (string_key, index, key_is_class) =
                self.resolve_coll_key_meta(cdef, kk, instance, &chain_refs, ci);
            let index = if level == 0 && index.is_none() && !string_key && !key_is_class {
                cdef.assoc_index_props.get(prop).copied()
            } else {
                index
            };
            out.push((string_key, index, key_is_class));
        }
        Some(out)
    }

    /// Build per-level `ExtraTailLevel` descriptors for the tail dimensions
    /// `[outer_len..]` of a Category A (`Fixed`) or Category B (`Dynamic`/`Queue`)
    /// multi-dim collection property.
    fn build_extra_tail_levels(
        &self,
        cdef: &crate::compiler::elaborate::ElaboratedClass,
        prop: &str,
        shape: &super::elaborate::CollShape,
        outer_len: usize,
        first_queue_cap: Option<u32>,
        instance: &super::class_state::ClassInstance,
        chain: &[std::sync::Arc<crate::compiler::elaborate::ElaboratedClass>],
        ci: usize,
    ) -> Option<Vec<super::class_state::ExtraTailLevel>> {
        use super::class_state::ExtraTailLevel;
        use super::elaborate::Dim;
        let chain_refs: Vec<&crate::compiler::elaborate::ElaboratedClass> =
            chain.iter().map(|c| c.as_ref()).collect();
        let mut tail_levels = Vec::with_capacity(shape.dims.len() - outer_len);
        for (i, dim) in shape.dims[outer_len..].iter().enumerate() {
            let abs_dim = outer_len + i;
            let level = match dim {
                Dim::Queue => {
                    let max_size = shape
                        .queue_max_size_at(abs_dim)
                        .or_else(|| if i == 0 { first_queue_cap } else { None });
                    ExtraTailLevel::Queue { max_size }
                }
                Dim::Dyn => ExtraTailLevel::Dynamic,
                Dim::Fixed(Some((lo, hi))) => ExtraTailLevel::Fixed { lo: *lo, hi: *hi },
                Dim::Fixed(None) => return None,
                Dim::Assoc(kk) => {
                    let (string_key, index, key_is_class) =
                        self.resolve_coll_key_meta(cdef, kk, instance, &chain_refs, ci);
                    let index = if i == 0 && index.is_none() && !string_key && !key_is_class {
                        let pfx = format!("{prop}[");
                        cdef.assoc_index_props
                            .iter()
                            .find(|(k, _)| k.starts_with(&pfx))
                            .map(|(_, &v)| v)
                    } else {
                        index
                    };
                    ExtraTailLevel::Assoc {
                        string_key,
                        assoc_index_width: index,
                        key_is_class,
                    }
                }
            };
            tail_levels.push(level);
        }
        Some(tail_levels)
    }

    /// Populate `rows_external`, `rows_assoc`, `assoc_tail_meta`, and `tail_levels`
    /// on a parent `ExtraCollection` from its resolved `tail_levels`.
    pub(super) fn apply_extra_tail_levels(
        ec: &mut super::class_state::ExtraCollection,
        tail_levels: Vec<super::class_state::ExtraTailLevel>,
    ) {
        ec.rows_external = true;
        ec.rows_assoc = matches!(
            tail_levels.first(),
            Some(super::class_state::ExtraTailLevel::Assoc { .. })
        );
        if let Some(super::class_state::ExtraTailLevel::Assoc {
            string_key,
            assoc_index_width,
            key_is_class,
        }) = tail_levels.first()
        {
            ec.string_key = *string_key;
            ec.assoc_index_width = *assoc_index_width;
            ec.key_is_class = *key_is_class;
            ec.assoc_tail_meta = tail_levels[1..]
                .iter()
                .filter_map(|t| match t {
                    super::class_state::ExtraTailLevel::Assoc {
                        string_key,
                        assoc_index_width,
                        key_is_class,
                    } => Some((*string_key, *assoc_index_width, *key_is_class)),
                    _ => None,
                })
                .collect();
        }
        ec.tail_levels = tail_levels;
    }

    /// True when a bare N-D fixed-size class property in `array_nd_properties`
    /// is a plain scalar/enum/real/string/packed-struct array with no nested
    /// collection, unpacked struct, class handle, or type-parameter element type.
    pub(super) fn class_prop_fixed_scalar_nd(
        &self,
        cdef: &crate::compiler::elaborate::ElaboratedClass,
        chain: &[std::sync::Arc<crate::compiler::elaborate::ElaboratedClass>],
        prop: &str,
    ) -> bool {
        use crate::ast::types::{DataType, SimpleType};
        if prop.bytes().any(|b| matches!(b, b'[' | b'.')) {
            return false;
        }
        if cdef.array_of_coll_properties.contains_key(prop)
            || cdef.assoc_properties.contains_key(prop)
            || cdef.queue_properties.contains_key(prop)
            || cdef.dynamic_tail_properties.contains_key(prop)
            || cdef.dynamic_assoc_properties.contains_key(prop)
            || cdef.prop_coll_shapes.contains_key(prop)
            || cdef.virtual_iface_properties.contains_key(prop)
        {
            return false;
        }
        let Some(raw_dt) = cdef.property_types.get(prop) else {
            return false;
        };
        let has_type_params = chain.iter().any(|c| !c.type_param_names.is_empty());
        let is_type_param = |tn: &str| {
            chain
                .iter()
                .any(|c| c.type_param_names.iter().any(|t| t == tn))
        };
        if has_type_params
            && (matches!(raw_dt, DataType::TypeReference { name, .. }
                if is_type_param(name.name.name.as_str()))
                || self
                    .bind_type_params_in(
                        raw_dt,
                        &|name| is_type_param(name).then(|| "int".to_string()),
                    )
                    .is_some())
        {
            return false;
        }
        let decl_dt = self.class_prop_decl_type(cdef, prop).unwrap_or(raw_dt);
        let end_dt = self.typedef_chain_end(decl_dt);
        if self.is_class_type(end_dt) {
            return false;
        }
        match end_dt {
            DataType::IntegerAtom { .. }
            | DataType::IntegerVector { .. }
            | DataType::Implicit { .. }
            | DataType::Enum(_)
            | DataType::Real { .. }
            | DataType::Simple {
                kind: SimpleType::String,
                ..
            } => true,
            DataType::Struct(su) => su.packed && !Self::spreads_member_wise(su),
            _ => false,
        }
    }

    /// Build the `(outer_fixed_dims, tail_levels)` descriptor for a Category A
    /// class property (`array_of_coll_properties`, e.g. `int dd[4][string]`,
    /// `int two[2][int][string]`, `int signedarr[2][$]`, `int f4[2][2][string][int]`).
    pub(super) fn class_prop_fixed_of_coll_parent(
        &self,
        cdef: &crate::compiler::elaborate::ElaboratedClass,
        prop: &str,
        instance: &super::class_state::ClassInstance,
        chain: &[std::sync::Arc<crate::compiler::elaborate::ElaboratedClass>],
        ci: usize,
    ) -> Option<(Vec<(i64, i64)>, Vec<super::class_state::ExtraTailLevel>)> {
        use super::elaborate::Dim;
        if prop.bytes().any(|b| matches!(b, b'[' | b'.')) {
            return None;
        }
        let (outer_shape, _, coll_kind) = cdef.array_of_coll_properties.get(prop)?;
        let shape = cdef.prop_coll_shapes.get(prop)?;
        let outer_len = outer_shape.len();
        if outer_len == 0 || shape.dims.len() <= outer_len {
            return None;
        }
        if !shape.dims[..outer_len]
            .iter()
            .all(|d| matches!(d, Dim::Fixed(_)))
        {
            return None;
        }
        let first_queue_cap = match coll_kind {
            super::elaborate::CollDimKind::Queue(cap) => *cap,
            _ => None,
        };
        let tail_levels = self.build_extra_tail_levels(
            cdef,
            prop,
            shape,
            outer_len,
            first_queue_cap,
            instance,
            chain,
            ci,
        )?;
        Some((outer_shape.clone(), tail_levels))
    }

    /// Build `(outer_kind, tail_levels)` for a Category B class property
    /// (`int d[][]`, `int dq[][$]`, `int ddd[][][]`, `int qq[$][$]`,
    /// `int qqq[$][string]`, `q_t tq[]`, `int da2d[][2][string]`). Keeps M3/M4
    /// (`dynamic_assoc_properties`), type-parameter-bound elements/keys,
    /// unpacked member-wise structs, and dynamic-of-fixed-scalar arrays on their
    /// existing paths.
    pub(super) fn class_prop_dyn_of_coll_parent(
        &self,
        cdef: &crate::compiler::elaborate::ElaboratedClass,
        prop: &str,
        instance: &super::class_state::ClassInstance,
        chain: &[std::sync::Arc<crate::compiler::elaborate::ElaboratedClass>],
        ci: usize,
    ) -> Option<(
        super::class_state::StructCollKind,
        Vec<super::class_state::ExtraTailLevel>,
    )> {
        use crate::ast::types::DataType;
        use super::elaborate::{Dim, KeyKind};
        if prop.bytes().any(|b| matches!(b, b'[' | b'.'))
            || cdef.dynamic_assoc_properties.contains_key(prop)
        {
            return None;
        }
        let shape = cdef.prop_coll_shapes.get(prop)?;
        if shape.dims.len() < 2 {
            return None;
        }
        let kind = match shape.dims.first()? {
            Dim::Dyn => super::class_state::StructCollKind::Dynamic,
            Dim::Queue => super::class_state::StructCollKind::Queue,
            _ => return None,
        };
        if !shape.dims[1..]
            .iter()
            .any(|d| matches!(d, Dim::Dyn | Dim::Queue | Dim::Assoc(_)))
        {
            return None;
        }
        let raw_dt = cdef.property_types.get(prop)?;
        let has_type_params = chain.iter().any(|c| !c.type_param_names.is_empty());
        let is_type_param =
            |tn: &str| chain.iter().any(|c| c.type_param_names.iter().any(|t| t == tn));
        if has_type_params {
            if matches!(raw_dt, DataType::TypeReference { name, .. } if is_type_param(name.name.name.as_str()))
                || self
                    .bind_type_params_in(raw_dt, &|name| is_type_param(name).then(|| "int".to_string()))
                    .is_some()
            {
                return None;
            }
            if shape.dims[1..].iter().any(|d| {
                matches!(d, Dim::Assoc(KeyKind::Typed(tn)) if is_type_param(tn))
            }) {
                return None;
            }
        }
        let decl_dt = self.class_prop_decl_type(cdef, prop).unwrap_or(raw_dt);
        let end_dt = self.typedef_chain_end(decl_dt);
        if matches!(end_dt, DataType::Struct(su) if !su.packed || Self::spreads_member_wise(su)) {
            return None;
        }
        if matches!(end_dt, DataType::TypeReference { .. }) && !self.is_class_type(end_dt) {
            return None;
        }
        let tail_levels =
            self.build_extra_tail_levels(cdef, prop, shape, 1, None, instance, chain, ci)?;
        Some((kind, tail_levels))
    }

    pub(super) fn instantiate_class_with_type_args(
        &mut self,
        class_def: &crate::compiler::elaborate::ElaboratedClass,
        args: &[Expression],
        type_args: Option<&[Expression]>,
    ) -> Value {
        self.instantiate_class_in_scope(class_def, args, type_args, None)
    }

    /// §13.5.1: typed constructor actuals retain the caller's specialization.
    pub(super) fn instantiate_class_in_scope(
        &mut self,
        class_def: &crate::compiler::elaborate::ElaboratedClass,
        args: &[Expression],
        type_args: Option<&[Expression]>,
        caller_spec: Option<Option<(String, String)>>,
    ) -> Value {
        // §8.21: actually creating an abstract (or interface) class object
        // is illegal. Most spellings are rejected at elaboration, but a
        // factory `create()` inside the abstract class itself — and a
        // generic registry whose type parameter is bound to an abstract
        // class — can only be judged when the `new` executes: registering
        // an abstract class is legal, creating one is not.
        if class_def.is_interface || class_def.is_virtual || class_def.has_pure_virtual {
            let kind = if class_def.is_interface {
                "interface"
            } else {
                "abstract"
            };
            let m = format!(
                "[xezim][fatal] Cannot instantiate {kind} class '{}' (t={})",
                class_def.name, self.time
            );
            self.record_output(m.clone());
            self.stdout_writeln(&m);
            self.abort_run();
            return Value::zero(32);
        }
        // Per-specialization static initialization for a PARAMETERIZED
        // class: run its static-call initializers (e.g. callback registration
        // macro expansions: `static bit = callbacks#(T,CB)::m_register_pair(...)`)
        // ONCE PER specialization, with `current_spec` set to this
        // specialization. A value-parameterized class is modeled as a
        // single elaborated class (value params are instance properties),
        // so its statics cannot run once at startup — the class-local
        // typedef `typedef C#(N) this_type;` needs an active spec to
        // resolve `N`, otherwise every specialization collapses onto one
        // bare-typedef typeid and typewide callbacks cross-propagate.
        // Triggering at first instantiation matches the LRM semantics
        // (a specialization's statics initialize before first use) and
        // runs before any `add`/query that needs the registration.
        // §8.23/§8.25: a nested class built without its own `#(...)` takes
        // the enclosing class's parameters from the enclosing object.
        let nested_args;
        let type_args = match type_args {
            Some(t) if !t.is_empty() => Some(t),
            _ => match self.enclosing_param_args(class_def) {
                Some(a) => {
                    nested_args = a;
                    Some(nested_args.as_slice())
                }
                None => type_args,
            },
        };
        let class_name_owned = class_def.name.clone();
        let active_targets_leaf = self
            .current_spec
            .as_ref()
            .is_some_and(|(base, _)| self.class_names_alias(base, &class_name_owned));
        let mut computed_spec = None;
        if self.class_is_parameterized(&class_name_owned) {
            // §8.25.1: two specializations are the SAME when their parameter
            // values are the same — so an unspecialized `C c = new();` and an
            // explicit `C #(<the defaults>) c = new();` are one specialization
            // and must share one set of `static` members.
            //
            // Only an explicit `#(...)` list used to produce a spec; a bare
            // `new()` left `spec = None` and fell back to the shared
            // UNspecialized static cell, so the two spellings keyed different
            // cells. `canonicalize_spec_sig` already pads absent trailing
            // positions with their declared defaults, so handing it an empty
            // sig yields exactly the all-defaults form the explicit spelling
            // canonicalizes to.
            let raw_sig: Option<String> = match type_args {
                Some(ta) if !ta.is_empty() => {
                    // §8.25 (#1842): an argument computed from the enclosing
                    // specialization's parameters (`box #(W + 1)` in a
                    // method of `holder #(2)`) keys by the value it folds to.
                    let frags: Vec<String> = ta
                        .iter()
                        .filter_map(|e| {
                            self.expr_to_spec_fragment(e)
                                .or_else(|| self.fold_enclosing_param_expr(e))
                        })
                        .collect();
                    (frags.len() == ta.len()).then(|| frags.join(","))
                }
                // An UNSPECIALIZED `new()` (or a `create()` whose receiver
                // lost its `#(...)` args) of a parameterized class built
                // while a specialization of the SAME class is active: carry
                // the active spec's type-argument signature instead of
                // falling back to the declared DEFAULTS. The factory
                // `reg_agent#(dut_rw)::type_id::create("bus",..)` resolves
                // `current_spec=("reg_agent","test.dut_rw")` for the call,
                // and the registry's body constructs with a bare `new()` —
                // dropping the args rebuilt `reg_agent#(int)` (the default),
                // so its member `reg_driver#(DO)` bound `DO` to `int` and
                // `DO::rw` silently no-op'd. The bare `new` takes the active
                // specialization of this same class (reconciling scoped
                // `test.reg_agent` vs bare `reg_agent` spellings behind
                // `same_class_declaration`).
                _ => {
                    let leaf = class_name_owned
                        .split('#')
                        .next()
                        .unwrap_or(&class_name_owned);
                    let inherited = self.current_spec.as_ref().filter(|(base, sig)| {
                        !sig.trim().is_empty()
                            && self.class_names_alias(base.split('#').next().unwrap_or(base), leaf)
                    });
                    Some(inherited.map(|(_, sig)| sig.clone()).unwrap_or_default())
                }
            };
            if let Some(raw_sig) = raw_sig {
                let sig = self.canonicalize_spec_sig(&class_name_owned, &raw_sig);
                let effective_sig = if sig.is_empty() {
                    self.module
                        .classes
                        .get(&class_name_owned)
                        .map(|cd| {
                            cd.type_param_defaults
                                .iter()
                                .map(|(_, d)| d.as_str())
                                .collect::<Vec<_>>()
                                .join(",")
                        })
                        .unwrap_or_default()
                } else {
                    sig.clone()
                };
                if !effective_sig.is_empty() {
                    computed_spec = Some((class_name_owned.clone(), effective_sig.clone()));
                    let saved = self.current_spec.take();
                    self.current_spec = Some((class_name_owned.clone(), effective_sig.clone()));
                    self.ensure_spec_statics(&class_name_owned, &effective_sig);
                    self.current_spec = saved;
                }
            }
        } else if class_def.declaring_module.is_some()
            && self.any_multi_modclass()
            && let Some((base, sig)) = self.inherited_setup_spec(&class_name_owned)
        {
            self.ensure_spec_statics(&base, &sig);
        }
        // §8.25: a class whose base is a type parameter (`class wrap_c
        // #(type BASE = base_c) extends BASE`) has its own class entry for
        // each specialization binding another base (`wrap_c #(derived_c)`);
        // the object is an instance of that entry, so every hierarchy walk
        // from it sees the bound base. The specialization stays keyed by
        // the declared class (statics, `$typename`).
        let dependent = self.is_dep_class(&class_name_owned);
        let spec_entry = if dependent {
            self.spec_entry_for_new(&class_name_owned, type_args, computed_spec.as_ref())
        } else {
            None
        };
        // §8.25/§25.9: a property typed by a bare TYPE PARAMETER is a
        // virtual-interface property in every specialization whose `#(...)`
        // binds that parameter to `virtual <iface>` — e.g. the `T vif` of a
        // `uvm_driver#(T)` built through `drv#(virtual bus_if)`. The active
        // spec (an explicit `#(...)` list, or `current_spec` carried by a
        // static `create()`), not the padded default of `computed_spec`, is
        // what names the interface.
        let param_vif_entry = if dependent {
            None
        } else {
            let active = self
                .current_spec
                .clone()
                .filter(|_| active_targets_leaf)
                .or_else(|| computed_spec.clone());
            active.and_then(|(b, sig)| self.ensure_param_vif_class(&b, &sig))
        };
        let class_def: &crate::compiler::elaborate::ElaboratedClass = param_vif_entry
            .as_deref()
            .or(spec_entry.as_deref())
            .unwrap_or(class_def);
        let handle = self.heap.reserve();
        // §8.25: map the specialization's `#(...)` args onto the leaf
        // class's parameters BY NAME (type and value params interleave in
        // `param_order`), so value-parameter overrides land on the right
        // parameter and type args never clobber a value parameter.
        let arg_map: HashMap<String, Expression> = type_args
            .map(|ta| self.class_param_arg_map(class_def, ta))
            .unwrap_or_default();
        // The whole ancestor chain used to be DEEP-CLONED here on every
        // `new()` (ElaboratedClass includes method ASTs) — 30% of a UVM
        // testbench run. `module.classes` now stores Arcs, so the chain
        // walk below bumps refcounts; the leaf reuses its map Arc when the
        // caller's reference IS that object (pointer-verified), and only
        // an off-map def (factory-synthesized) pays a real clone.
        let leaf_from_map = self
            .module
            .classes
            .get(&class_def.name)
            .filter(|c| std::sync::Arc::as_ptr(c) == class_def as *const _)
            .cloned();
        let leaf_in_map = leaf_from_map.is_some();
        let cached_tpl = leaf_from_map.as_ref().and_then(|la| {
            self.inst_templates
                .borrow()
                .get(class_def.name.as_str())
                .filter(|t| {
                    t.chain
                        .first()
                        .is_some_and(|c0| std::sync::Arc::ptr_eq(c0, la))
                })
                .cloned()
        });
        let (tpl, owned_chain);
        let classes_to_init: &[std::sync::Arc<crate::compiler::elaborate::ElaboratedClass>] =
            if let Some(t) = cached_tpl {
                tpl = Some(t);
                &tpl.as_ref().unwrap().chain
            } else {
                let leaf_arc =
                    leaf_from_map.unwrap_or_else(|| std::sync::Arc::new(class_def.clone()));
                let mut chain = vec![leaf_arc];
                let mut cur: Option<&str> = class_def.extends.as_deref();
                let mut seen: Vec<&str> = vec![class_def.name.as_str()];
                while let Some(cname) = cur {
                    if seen.contains(&cname) {
                        break;
                    }
                    seen.push(cname);
                    if let Some(cdef) = self.module.classes.get(cname) {
                        chain.push(std::sync::Arc::clone(cdef));
                        cur = cdef.extends.as_deref();
                    } else {
                        break;
                    }
                }
                tpl = leaf_in_map.then(|| self.inst_template(&chain));
                owned_chain = chain;
                &owned_chain
            };
        let inst_name = match tpl.as_ref() {
            Some(t) => t.layout.class_name.clone(),
            None => ClassName::new(&class_def.name),
        };
        let mut instance = ClassInstance::shell(inst_name, self.active_instance_scope());
        let chain_has_params = match tpl.as_ref() {
            Some(t) => t.has_value_params,
            None => classes_to_init.iter().any(|c| !c.param_defaults.is_empty()),
        };
        // §8.25 / §8.13: `class D extends B #(8);` supplies B's VALUE
        // parameters. `classes_to_init` is leaf-first, so entry `i`'s
        // `extends_type_args` binds entry `i+1`'s parameters. Without this an
        // inherited property (and any method return) sized by a base parameter
        // used the base's DEFAULT — `extends base #(8)` still reported 4 bits.
        //
        // Fragments are the textual `#(...)` args: a numeric literal binds
        // directly; a bare identifier is resolved against the LEAF's own
        // parameters (`class D #(int N) extends B #(N);`), which are known
        // here from `arg_map`/defaults even though the leaf is bound last.
        let ancestor_value_args: HashMap<String, HashMap<String, Value>> = if !chain_has_params {
            HashMap::default()
        } else {
            // An actual `#(...)` argument is an expression in the
            // specialization site's scope. Inside a method that is the
            // running instance, so `item #(H, D)` sees this object's
            // value parameters. Evaluating it with an empty map used the
            // global default (32) and the new object's properties
            // disagreed with the specialization `$cast` checks.
            let enclosing_params = self.enclosing_value_params();
            let mut leaf_params: HashMap<String, Value> = HashMap::default();
            for (pname, pdefault) in class_def.param_defaults.iter() {
                // An actual argument belongs to the specialization site's
                // scope; a default to the class's, where the parameters
                // before it are visible (§6.20.2, `int B = A*2`).
                let v = match (arg_map.get(pname), pdefault) {
                    (Some(e), _) => {
                        crate::elaborate::const_eval_class_param_i64(e, enclosing_params.as_ref())
                    }
                    (None, Some(e)) => {
                        crate::elaborate::const_eval_class_param_i64(e, Some(&leaf_params))
                    }
                    (None, None) => None,
                };
                if let Some(v) = v {
                    leaf_params.insert(pname.clone(), Self::signed_i64_value(v));
                }
            }
            let mut out: HashMap<String, HashMap<String, Value>> = HashMap::default();
            for (wi, pair) in classes_to_init.windows(2).enumerate() {
                let (child, parent) = (&pair[0], &pair[1]);
                if child.extends_type_args.is_empty() {
                    continue;
                }
                // The child's own parameter values, against which a bare
                // name or expression in its `extends B #(N)` resolves: the
                // leaf's, or — one level further up (`class leaf extends
                // mid #(8); class mid #(int N) extends base #(N);`) — the
                // values the hop below bound, else the child's defaults.
                // Resolving only against the leaf's parameters dropped `N`,
                // so `base`'s properties kept the default width (§8.25).
                let child_params: std::borrow::Cow<HashMap<String, Value>> = if wi == 0 {
                    std::borrow::Cow::Borrowed(&leaf_params)
                } else {
                    let mut m = out.get(&child.name).cloned().unwrap_or_default();
                    for (pname, pdefault) in child.param_defaults.iter() {
                        if m.contains_key(pname) {
                            continue;
                        }
                        if let Some(v) = pdefault
                            .as_ref()
                            .and_then(|e| crate::elaborate::const_eval_class_param_i64(e, Some(&m)))
                        {
                            m.insert(pname.clone(), Self::signed_i64_value(v));
                        }
                    }
                    std::borrow::Cow::Owned(m)
                };
                let leaf_params: &HashMap<String, Value> = &child_params;
                let mut binds: HashMap<String, Value> = HashMap::default();
                for (i, pname) in parent.param_order.iter().enumerate() {
                    if parent.type_param_names.iter().any(|t| t == pname) {
                        continue;
                    }
                    let Some(frag) = child.extends_type_args.get(i) else {
                        continue;
                    };
                    let frag = frag.trim();
                    if frag.is_empty() {
                        continue;
                    }
                    if let Some((p, k)) = Self::spec_projection(frag) {
                        // `BASE#[k]`: argument k of the child's binding of its
                        // base type parameter (`wrap_c #(pbase#(8))`).
                        if let Some(v) = self
                            .child_type_binding(&class_name_owned, class_def, child, p, type_args)
                            .and_then(|b| Self::project_spec_arg(&b, k))
                            .and_then(|f| self.spec_number_i64(&f))
                        {
                            binds.insert(pname.clone(), Self::signed_i64_value(v));
                        }
                        continue;
                    }
                    // §8.25/§6.20.2: a STRING value parameter bound by the
                    // extends clause (`extends holder #(int, "ext")`) — the
                    // integer folds below cannot carry it, so the instance
                    // kept the base's default.
                    if let Some(s) = frag
                        .strip_prefix('"')
                        .and_then(|r| r.strip_suffix('"'))
                        .filter(|s| !s.contains('"') && !s.contains('\\'))
                    {
                        binds.insert(pname.clone(), Value::from_string(s));
                        continue;
                    }
                    if let Some(v) = self.spec_number_i64(frag) {
                        binds.insert(pname.clone(), Self::signed_i64_value(v));
                    } else if let Some(v) = leaf_params.get(frag) {
                        binds.insert(pname.clone(), v.clone());
                    } else {
                        // EXPRESSION arg (`extends Base#(N * 3)` or, mixed
                        // with type args, `extends Stack#(logic[W-1:0], W*2)`):
                        // the textual fragment is neither a literal nor a bare
                        // leaf param — evaluate the parsed extends expression
                        // against the leaf's bindings. `extends_args` is 1:1
                        // only when every argument is an expression (the type
                        // args it filters are dropped); `extends_param_values`
                        // keeps every `ParamValue::Expr` positionally, so use
                        // it as the longer alignment source.
                        let expr = if child.extends_args.len() == child.extends_type_args.len() {
                            child.extends_args.get(i)
                        } else {
                            child.extends_param_values.get(i).and_then(|pv| match pv {
                                crate::ast::decl::ParamValue::Expr(e) => Some(e),
                                crate::ast::decl::ParamValue::Type(_) => None,
                            })
                        };
                        if let Some(e) = expr {
                            if let Some(v) = crate::elaborate::const_eval_class_param_i64(
                                e,
                                Some(&leaf_params),
                            ) {
                                binds.insert(pname.clone(), Self::signed_i64_value(v));
                            }
                        }
                    }
                }
                if !binds.is_empty() {
                    out.insert(parent.name.clone(), binds);
                }
            }
            out
        };
        // §8.10: a property redeclared in a derived class is a SEPARATE
        // variable — the chain has one copy per declaring class. Seeding
        // everything under the bare name collapsed them into one slot (the
        // loop runs root-to-leaf, so the derived silently overwrote the
        // base's), and a base method's write became visible to the derived —
        // including across TYPES, where a base `string` read back a derived
        // `int`'s bits. The leaf-most declarer keeps the bare key; every
        // other declarer stores under `"<Class>::<name>"`.
        // A chain from the class table has its per-property facts in a
        // template (see `InstTemplate`); an off-table definition derives them.
        let leaf_declarer: HashMap<&str, &str> = if tpl.is_some() {
            HashMap::default()
        } else {
            let mut names: HashMap<&str, &str> = HashMap::default();
            for cdef in classes_to_init {
                for name in cdef.properties.keys().filter(|n| !n.contains("::")) {
                    names.entry(name.as_str()).or_insert(cdef.name.as_str());
                }
            }
            names
        };
        if let Some(t) = tpl.as_ref() {
            for sp in &t.shadowed_props {
                if !self.shadowed_prop_names.contains(sp.as_str()) {
                    self.shadowed_prop_mask |= meta_key_bits(sp);
                    self.shadowed_prop_names.insert(sp.clone());
                }
            }
            // The object is not on the heap yet, so no parked waiter reads
            // these properties: seeding them notes no name.
            if t.property_seed_keys.is_none() {
                // Attach the shared layout and seed `fields` directly from
                // `t.layout.defaults` without cloning `t.base_props` into
                // `instance.properties`.
                instance.layout = Some(std::rc::Rc::clone(&t.layout));
                instance.fields = t.layout.defaults.clone().into_boxed_slice();
                debug_assert_eq!(
                    instance.fields.len(),
                    t.layout.keys.len(),
                    "ClassLayout fields/keys length mismatch"
                );
            }
        }
        for (ci, cdef) in classes_to_init
            .iter()
            .enumerate()
            .rev()
            .filter(|_| chain_has_params || tpl.is_none())
        {
            // §8.10/§8.25: seed this class AFTER its ancestors' parameters,
            // so a derived property can hide a same-named base parameter.
            if let Some(t) = tpl.as_ref() {
                if let (Some(keys), Some(bp)) = (&t.property_seed_keys, &t.base_props) {
                    for key in &keys[ci] {
                        instance.insert_unslotted_prop(key.clone(), bp[key].clone());
                    }
                }
            } else {
                for (prop_name, prop_sig) in cdef.properties.iter() {
                    if prop_name.contains("::") {
                        continue;
                    }
                    if cdef.static_properties.contains(prop_name)
                        || cdef.assoc_properties.contains_key(prop_name)
                    {
                        // §8.14: see `inst_template`.
                        if leaf_declarer
                                .get(prop_name.as_str())
                                .is_some_and(|l| *l != cdef.name.as_str())
                            && !self.shadowed_prop_names.contains(prop_name.as_str())
                        {
                            self.shadowed_prop_mask |= meta_key_bits(prop_name);
                            self.shadowed_prop_names.insert(prop_name.clone());
                        }
                        continue;
                    }
                    let seed = if leaf_declarer
                        .get(prop_name.as_str())
                        .is_some_and(|l| *l != cdef.name.as_str())
                    {
                        2 | if self.prop_seeds_x(cdef, prop_name) {
                            SEED_X
                        } else {
                            0
                        }
                    } else {
                        1 | if self.prop_seeds_x(cdef, prop_name) {
                            SEED_X
                        } else {
                            0
                        }
                    };
                    let key = if seed & 3 == 2 {
                        if !self.shadowed_prop_names.contains(prop_name.as_str()) {
                            self.shadowed_prop_mask |= meta_key_bits(prop_name);
                            self.shadowed_prop_names.insert(prop_name.clone());
                        }
                        format!("{}::{}", cdef.name, prop_name)
                    } else {
                        prop_name.clone()
                    };
                    if seed & SEED_X != 0 {
                        let mut v = Value::new(prop_sig.width.max(1));
                        v.is_signed = prop_sig.is_signed;
                        instance.write_prop(&key, v);
                        continue;
                    }
                    instance.write_prop(&key, prop_sig.value.to_value());
                }
            }
            // Bind class VALUE parameters (§8.25): each parameter gets the
            // specialization's argument (on the leaf class only, matched by
            // NAME through `arg_map` — never by raw slot, since type and
            // value params interleave), falling back to its declared
            // default. `param_defaults` also carries class-body localparams,
            // which are not overridable and always take their default.
            let is_leaf = cdef.name == class_def.name;
            let store_param = |instance: &mut ClassInstance, name: &String, value: Value| {
                // A property declared on a base class still uses that
                // class's parameter if a derived declaration hides it.
                if classes_to_init[..ci].iter().any(|child| {
                    child.properties.contains_key(name)
                        || child.param_defaults.iter().any(|(param, _)| param == name)
                }) {
                    instance.insert_unslotted_prop(format!("{}::{name}", cdef.name), value.clone());
                }
                instance.insert_unslotted_prop(name.clone(), value);
            };
            for (pname, pdefault) in cdef.param_defaults.iter() {
                // Value param not supplied via explicit `#(...)` type_args?
                // If an active specialization (current_spec) targets THIS
                // exact class, bind the value param from it. This covers
                // `static this_type m_inst; m_inst = new()` inside a static
                // method dispatched on a typedef specialization
                // (`AliasT::get()` where `AliasT` is
                // `typedef Common#(int,"alpha") AliasT;`): the bare `new()`
                // carries no type_args, but current_spec holds the bindings.
                if is_leaf
                    && active_targets_leaf
                    && arg_map.get(pname).is_none()
                    && let Some(v) = self.resolve_value_param_from_spec(pname)
                {
                    let v = self.fit_class_value_param(
                        cdef,
                        pname,
                        v,
                        instance.unslotted_props_map(),
                    );
                    store_param(&mut instance, pname, v);
                    continue;
                }
                // An ancestor's parameter supplied by the `extends B#(..)`
                // clause wins over its declared default.
                if !is_leaf {
                    if let Some(v) = ancestor_value_args
                        .get(&cdef.name)
                        .and_then(|m| m.get(pname))
                    {
                        let v = self.fit_class_value_param(
                            cdef,
                            pname,
                            v.clone(),
                            instance.unslotted_props_map(),
                        );
                        store_param(&mut instance, pname, v);
                        continue;
                    }
                }
                if let Some(a) = arg_map.get(pname).filter(|_| is_leaf) {
                    // §6.20.2, §11.6.1 (#1800): an operator expression actual
                    // for a typed integral parameter evaluates in the
                    // parameter's declared width context (`c#(-8'd5)` → -5,
                    // `8'd200 + 8'd100` → 300).
                    let v = if matches!(
                        a.kind,
                        ExprKind::Unary { .. }
                            | ExprKind::Binary { .. }
                            | ExprKind::Paren(_)
                            | ExprKind::Conditional { .. }
                    ) && let Some((w, _)) =
                        self.value_param_integral_context(&cdef.name, pname)
                    {
                        self.eval_expr_ctx(a, w)
                    } else {
                        self.eval_expr(a)
                    };
                    let v = self.fit_class_value_param(
                        cdef,
                        pname,
                        v,
                        instance.unslotted_props_map(),
                    );
                    store_param(&mut instance, pname, v);
                } else if let Some(e) = pdefault {
                    let v = if matches!(e.kind, ExprKind::Number(_) | ExprKind::StringLiteral(_)) {
                        self.eval_expr(e)
                    } else {
                        self.eval_param_default(
                            e,
                            &classes_to_init[ci..],
                            &instance,
                            &computed_spec,
                        )
                    };
                    let v = self.fit_class_value_param(
                        cdef,
                        pname,
                        v,
                        instance.unslotted_props_map(),
                    );
                    store_param(&mut instance, pname, v);
                }
            }
        }
        // §8.25: a property whose packed range references a class PARAMETER was
        // seeded from the class's elaborated signature — that is, at the
        // class's DEFAULT parameter value, so `bit [W-1:0] pw` in a `P#(16)`
        // came out 8 bits wide. A later WHOLE assignment re-widened it, which
        // is why this only showed as silent data loss on bit- and part-select
        // writes above the default width (and a wrong `$bits` until the first
        // whole write). The bindings this instance actually carries are only
        // complete now, after the loop above, so re-resolve those ranges here.
        // With no parameter anywhere on the chain the bindings gathered below
        // are always empty and every property is skipped.
        let scan_prop_widths = tpl.as_ref().map_or_else(
            || {
                chain_has_params
                    || classes_to_init.iter().any(|c| !c.typedef_targets.is_empty())
                    || classes_to_init.iter().any(|c| !c.type_param_names.is_empty())
            },
            |t| t.scan_prop_widths,
        );
        let mut cdef_params: Vec<Option<Option<HashMap<String, Value>>>> = if scan_prop_widths {
            vec![None; classes_to_init.len()]
        } else {
            Vec::new()
        };
        if scan_prop_widths {
            for (ci, cdef) in classes_to_init.iter().enumerate() {
                let pcache = &mut cdef_params[ci];
                for prop in cdef.property_types.keys() {
                    if cdef.queue_properties.contains_key(prop)
                        || cdef.array_properties.contains_key(prop)
                        || cdef.array_nd_properties.contains_key(prop)
                        || cdef.assoc_properties.contains_key(prop)
                    {
                        continue;
                    }
                    let Some(w) = self
                        .resolve_prop_packed_width(cdef, prop, &instance, &computed_spec, pcache)
                    else {
                        continue;
                    };
                    // Resize the property's packed width in `fields[slot]` (or
                    // the unslotted side map) once the specialization's value
                    // parameters are known.
                    instance.resize_prop(prop, w);
                    instance.resize_prop(&format!("{}::{}", cdef.name, prop), w);
                }
            }
        }
        // Register per-instance associative-array members under an
        // instance-scoped name `<handle>#<member>` so the existing
        // signal-keyed assoc machinery gives each instance its own map.
        let mut hidden_collections: HashSet<&str> = HashSet::default();
        for (ci, cdef) in classes_to_init.iter().enumerate() {
            // §7.4.5 / #1714 E.6 (Category A): fixed-outer array-of-collections
            // (`int dd[4][string]`, `int two[2][int][string]`, `int signedarr[2][$]`,
            // `int f4[2][2][string][int]`) routed per-object as
            // `StructCollKind::Fixed` with a per-level `tail_levels` descriptor;
            // element rows materialize lazily in `extra` on first write so zero
            // owned `{h}#...` keys land in `ClassMetadataKeys`.
            for (prop, &(_, arr_w, _)) in cdef.array_of_coll_properties.iter() {
                if !Self::coll_decl_live(&cdef.name, prop, &hidden_collections) {
                    continue;
                }
                let Some((mut fixed_dims, tail_levels)) = self.class_prop_fixed_of_coll_parent(
                    cdef,
                    prop,
                    &instance,
                    &classes_to_init,
                    ci,
                ) else {
                    continue;
                };
                let width = if scan_prop_widths {
                    self.resolve_prop_packed_width(
                        cdef,
                        prop,
                        &instance,
                        &computed_spec,
                        &mut cdef_params[ci],
                    )
                } else {
                    None
                }
                .unwrap_or(arr_w);
                let is_signed = cdef.property_types.get(prop).is_some_and(|dt| {
                    matches!(
                        self.resolve_dt_ref(dt),
                        DataType::IntegerAtom { .. }
                            | DataType::IntegerVector { .. }
                            | DataType::Enum(_)
                    ) && super::elaborate::is_type_signed_resolved(dt, &self.module.typedef_types)
                });
                if let Some(bounds) = cdef
                    .param_sized_props
                    .get(prop)
                    .and_then(|dims| self.param_sized_decl_dims(dims, &instance, &classes_to_init))
                    .filter(|bounds| bounds.len() == fixed_dims.len())
                {
                    for (dim, &(l, r)) in fixed_dims.iter_mut().zip(&bounds) {
                        *dim = (l.min(r), l.max(r));
                    }
                    let scoped = format!("{handle}#{prop}");
                    self.note_member_decl_dims(cdef, prop, &scoped, Some(&bounds));
                }
                let ec = instance.extra_collection_mut_or_insert(prop);
                ec.kind = Some(super::class_state::StructCollKind::Fixed);
                ec.fixed_dims = fixed_dims;
                ec.elem_dt = cdef.property_types.get(prop).cloned();
                ec.elem_width = width;
                ec.is_signed = is_signed;
                Self::apply_extra_tail_levels(ec, tail_levels);
                self.has_extra_class_colls = true;
            }
            for (prop, &is_str) in cdef.assoc_properties.iter() {
                let root = prop.split('[').next().unwrap_or(prop);
                if !Self::coll_decl_live(&cdef.name, prop, &hidden_collections)
                    || instance.extra_coll(root).is_some_and(|ec| {
                        matches!(ec.kind, Some(super::class_state::StructCollKind::Fixed))
                    })
                {
                    continue;
                }
                if instance
                    .coll_slot_def(prop)
                    .is_some_and(|(_, d)| matches!(d.kind, CollSlotKind::Assoc { .. }))
                {
                    // Slotted per-object associative array: metadata lives on
                    // `ClassLayout::coll_slots` and entries live lazily inside
                    // `ClassInstance::collections`, so `new()` does zero global
                    // map inserts.
                    continue;
                }
                if let Some(tail_meta) = self.class_prop_assoc_of_assoc_parent(
                    cdef,
                    prop,
                    &instance,
                    &classes_to_init,
                    ci,
                ) {
                    // §7.8: a class-property assoc-of-assoc member (`int sz[int][string]`,
                    // `Leaf lf[string][int]`, `int w[string][string]`) is routed
                    // per-object as a `rows_external && rows_assoc` Assoc parent:
                    // level 0 rides the parent's `ExtraCollection` fields and
                    // nested levels ride `assoc_tail_meta`, with nested rows
                    // (`sz[2]`, ...) lazily materialized in `extra` on write.
                    let width = if scan_prop_widths {
                        self.resolve_prop_packed_width(
                            cdef,
                            prop,
                            &instance,
                            &computed_spec,
                            &mut cdef_params[ci],
                        )
                    } else {
                        None
                    }
                    .unwrap_or_else(|| cdef.properties.get(prop).map_or(32, |s| s.width));
                    let (string_key, index, key_is_class) = tail_meta[0];
                    let ec = instance.extra_collection_mut_or_insert(prop);
                    ec.kind = Some(super::class_state::StructCollKind::Assoc);
                    ec.rows_external = true;
                    ec.rows_assoc = true;
                    ec.elem_dt = cdef.property_types.get(prop).cloned();
                    if ec.elem_width == 0 {
                        ec.elem_width = width;
                    }
                    ec.string_key = string_key;
                    ec.assoc_index_width = index;
                    ec.key_is_class = key_is_class;
                    ec.assoc_tail_meta = tail_meta[1..].to_vec();
                    if cdef.property_types.get(prop).is_some_and(|dt| {
                        matches!(
                            dt,
                            DataType::IntegerAtom { .. } | DataType::IntegerVector { .. }
                        ) && super::elaborate::is_type_signed_resolved(
                            dt,
                            &self.module.typedef_types,
                        )
                    }) {
                        ec.is_signed = true;
                    }
                    self.has_extra_class_colls = true;
                    continue;
                }
                class_metadata!(
                    self.module.associative_arrays,
                    insert(format!("{}#{}", handle, prop), is_str)
                );
            }
            // §8.25: a key sized by a class parameter takes this object's
            // specialization, not the default `assoc_index_props` holds.
            for (prop, kdt) in cdef.assoc_key_decl_types.iter() {
                let root = prop.split('[').next().unwrap_or(prop);
                if !Self::coll_decl_live(&cdef.name, prop, &hidden_collections)
                    || instance.extra_coll(root).is_some_and(|ec| {
                        matches!(ec.kind, Some(super::class_state::StructCollKind::Fixed))
                    })
                {
                    continue;
                }
                if let Some(kw) = self.param_sized_key_width(kdt, &instance, &classes_to_init) {
                    let signed = cdef.assoc_index_props.get(prop).is_some_and(|&(_, s)| s);
                    if let Some(ec) = instance.extra_coll_mut(prop)
                        && ec.rows_external
                        && ec.rows_assoc
                        && matches!(ec.kind, Some(super::class_state::StructCollKind::Assoc))
                    {
                        ec.assoc_index_width = Some((kw, signed));
                        continue;
                    }
                    class_metadata!(
                        self.module.assoc_index_widths,
                        insert(format!("{}#{}", handle, prop), (kw, signed))
                    );
                }
            }
            // Per-instance queue / dynamic-array members. Register the instance-
            // scoped name `<handle>#<member>` in the array tables (mirroring the
            // package/module array path) so push_back/size/index/foreach resolve
            // to independent storage with size starting at 0.
            for (prop, &(width, max)) in cdef.queue_properties.iter() {
                let root = prop.split('[').next().unwrap_or(prop);
                if !Self::coll_decl_live(&cdef.name, prop, &hidden_collections)
                    || instance.extra_coll(root).is_some_and(|ec| {
                        matches!(ec.kind, Some(super::class_state::StructCollKind::Fixed))
                    })
                {
                    continue;
                }
                if instance.coll_slot_def(prop).is_some_and(|(_, d)| {
                    matches!(
                        d.kind,
                        CollSlotKind::Queue { .. } | CollSlotKind::DynArray { .. }
                    )
                }) {
                    // Slotted plain 1-D queue / dynamic array: metadata lives on
                    // `ClassLayout::coll_slots` and elements live lazily in
                    // `ClassInstance::collections`, so `new()` does zero global
                    // map or signal inserts.
                    continue;
                }
                let width = if scan_prop_widths {
                    self.resolve_prop_packed_width(
                        cdef,
                        prop,
                        &instance,
                        &computed_spec,
                        &mut cdef_params[ci],
                    )
                    .unwrap_or(width)
                } else {
                    width
                };
                let scoped = format!("{}#{}", handle, prop);
                // The declared queue bound (`[$:N]`), when value-parameterized,
                // resolves against this specialization's value parameters.
                let cap_of = |bound: &crate::ast::expr::Expression| {
                    let mut bindings: HashMap<String, Value> = HashMap::default();
                    for (name, _) in cdef.param_defaults.iter() {
                        if let Some(value) = ancestor_value_args
                            .get(&cdef.name)
                            .and_then(|args| args.get(name))
                            .or_else(|| instance.get_unslotted_prop(name))
                        {
                            bindings.insert(name.clone(), value.clone());
                        }
                    }
                    let env = super::elaborate::ParamEnv::Overlay {
                        base: &self.module.parameters,
                        top: &bindings,
                    };
                    super::elaborate::const_eval_i64_with_params_env(bound, Some(&env))
                        .and_then(Self::bounded_queue_capacity)
                };
                let capacity = cdef
                    .queue_property_bounds
                    .get(prop)
                    .and_then(|bound| cap_of(bound))
                    .or(max);
                // §7.10: an unslotted plain-1-D class-property queue/dynamic
                // array is stored per-object on the instance's `extra` map
                // (mirroring the struct-member routing in `register_coll_name`),
                // so no owned `{h}#...` global metadata keys are produced and
                // the collection dies with the object. `ObjectCollection::Empty`
                // starts length 0 without a `.size` signal or heap allocation.
                if let Some((kind, tail_levels)) = self.class_prop_dyn_of_coll_parent(
                    cdef,
                    prop,
                    &instance,
                    &classes_to_init,
                    ci,
                ) {
                    let is_signed = cdef
                        .property_types
                        .get(prop)
                        .is_some_and(|dt| {
                            let decl_dt = self.class_prop_decl_type(cdef, prop).unwrap_or(dt);
                            let end_dt = self.typedef_chain_end(decl_dt);
                            matches!(
                                end_dt,
                                DataType::IntegerAtom { .. }
                                    | DataType::IntegerVector { .. }
                                    | DataType::Enum(_)
                            ) && super::elaborate::is_type_signed_resolved(
                                end_dt,
                                &self.module.typedef_types,
                            )
                        });
                    let ec = instance.extra_collection_mut_or_insert(prop);
                    ec.kind = Some(kind);
                    ec.elem_dt = cdef.property_types.get(prop).cloned();
                    ec.elem_width = width;
                    ec.is_signed = is_signed;
                    ec.max_size = match kind {
                        super::class_state::StructCollKind::Queue => capacity,
                        _ => None,
                    };
                    Self::apply_extra_tail_levels(ec, tail_levels);
                    self.has_extra_class_colls = true;
                } else if cdef.dynamic_tail_properties.contains_key(prop) {
                    // The object is not on the heap yet: its value parameters
                    // are read from the instance being built.
                    let mut overrides: HashMap<String, Value> = HashMap::default();
                    for (pn, _) in cdef.param_defaults.iter() {
                        if let Some(v) = instance.get_unslotted_prop(pn) {
                            overrides.insert(pn.clone(), v.clone());
                        }
                    }
                    self.register_dyn_member_shape(cdef, &overrides, prop, &scoped, width);
                    class_metadata!(self.module.dynamic_arrays, insert(scoped.clone()));
                    if let Some(capacity) = capacity {
                        class_metadata!(
                            self.module.queue_max_sizes,
                            insert(scoped.clone(), capacity)
                        );
                    }
                } else if let Some((kind, is_signed)) =
                    self.class_prop_extra_seq_1d(cdef, classes_to_init, prop)
                {
                    let ec = instance.extra_collection_mut_or_insert(prop);
                    ec.kind = Some(kind);
                    ec.elem_width = width;
                    ec.is_signed = is_signed;
                    ec.max_size = match kind {
                        super::class_state::StructCollKind::Queue => capacity,
                        _ => None,
                    };
                    ec.rows_external = false;
                    self.has_extra_class_colls = true;
                } else if let Some(tail_meta) = self.class_prop_dyn_of_assoc_parent(cdef, prop) {
                    // §7.5/§7.8: a class-property dynamic-of-assoc member
                    // (`int dw[][string]`, `int v[][int][string]`) is routed
                    // per-object as a `rows_external && rows_assoc` Dynamic
                    // parent: its element rows (`dw[0]`, `v[0]`, `v[0][5]`, ...)
                    // live in this instance's `extra` map and die with it, so no
                    // owned `{h}#v` / `{h}#v[i]` metadata keys are produced. The
                    // parent's size rides its `extra` Seq-of-zeros counter; depth-1
                    // rows materialize on `new[]` and deeper levels lazily on
                    // write with key metadata seeded from `assoc_tail_meta`.
                    let (string_key, index, key_is_class) = tail_meta[0];
                    let ec = instance.extra_collection_mut_or_insert(prop);
                    ec.kind = Some(super::class_state::StructCollKind::Dynamic);
                    ec.rows_external = true;
                    ec.rows_assoc = true;
                    ec.elem_dt = cdef.property_types.get(prop).cloned();
                    if ec.elem_width == 0 {
                        ec.elem_width = width;
                    }
                    ec.string_key = string_key;
                    ec.assoc_index_width = index;
                    ec.key_is_class = key_is_class;
                    ec.assoc_tail_meta = tail_meta[1..].to_vec();
                    if cdef.property_types.get(prop).is_some_and(|dt| {
                        matches!(
                            dt,
                            DataType::IntegerAtom { .. } | DataType::IntegerVector { .. }
                        ) && super::elaborate::is_type_signed_resolved(
                            dt,
                            &self.module.typedef_types,
                        )
                    }) {
                        ec.is_signed = true;
                    }
                    self.has_extra_class_colls = true;
                } else {
                    if cdef.property_types.get(prop).is_some_and(|dt| {
                        matches!(
                            dt,
                            DataType::IntegerAtom { .. } | DataType::IntegerVector { .. }
                        ) && super::elaborate::is_type_signed_resolved(
                            dt,
                            &self.module.typedef_types,
                        )
                    }) {
                        class_metadata!(self.signed_class_colls, insert(scoped.clone()));
                    }
                    if cdef.queue_property_names.contains(prop) {
                        class_metadata!(self.module.queue_vars, insert(scoped.clone()));
                    }
                    class_metadata!(self.module.dynamic_arrays, insert(scoped.clone()));
                    class_metadata!(self.module.arrays, insert(scoped.clone(), (0, 63, width)));
                    if let Some(capacity) = capacity {
                        class_metadata!(
                            self.module.queue_max_sizes,
                            insert(scoped.clone(), capacity)
                        );
                    }
                    self.set_queue_size(&scoped, 0);
                }
            }
            // Per-instance fixed-size array members (`reg_t gpr[4]`): register
            // the instance-scoped name as a real fixed array and default every
            // element to 0 so index reads / foreach see a populated range.
            for (prop, &(lo, hi, width)) in cdef.array_properties.iter() {
                if !Self::coll_decl_live(&cdef.name, prop, &hidden_collections)
                    || instance.extra_coll(prop).is_some_and(|ec| {
                        matches!(ec.kind, Some(super::class_state::StructCollKind::Fixed))
                    })
                {
                    continue;
                }
                if instance
                    .coll_slot_def(prop)
                    .is_some_and(|(_, d)| matches!(d.kind, CollSlotKind::Fixed1D { .. }))
                {
                    // Slotted plain 1-D fixed array: bounds and default fill live
                    // on `ClassLayout::coll_slots` and element storage allocates
                    // lazily on first write, so `new()` does zero allocations.
                    continue;
                }
                let width = if scan_prop_widths {
                    self.resolve_prop_packed_width(
                        cdef,
                        prop,
                        &instance,
                        &computed_spec,
                        &mut cdef_params[ci],
                    )
                    .unwrap_or(width)
                } else {
                    width
                };
                let scoped = format!("{}#{}", handle, prop);
                // §8.25: sized by a value parameter — this object's size.
                let bounds = cdef
                    .param_sized_props
                    .get(prop)
                    .and_then(|dims| self.param_sized_decl_dims(dims, &instance, &classes_to_init))
                    .filter(|bounds| bounds.len() == 1);
                let (lo, hi) = bounds
                    .as_ref()
                    .map(|bounds| {
                        let (l, r) = bounds[0];
                        (l.min(r), l.max(r))
                    })
                    .unwrap_or((lo, hi));
                class_metadata!(self.module.arrays, insert(scoped.clone(), (lo, hi, width)));
                self.note_member_decl_dims(cdef, prop, &scoped, bounds.as_deref());
                // §6.8, §7.4: each element starts at its type's default — x
                // for a 4-state element; an unpacked-struct element as its
                // member leaves.
                // An unpacked-struct element keeps its member cells in the
                // instance (`sta[1].f`), where member reads and writes go.
                let (fill, elem_su) = self.class_array_elem_fill(cdef, prop, width);
                // Consecutive scalar elements share the same key prefix.
                // Keep their Values in the existing dense run while preserving
                // every indexed cell, its declared width and its typed default.
                let dense = elem_su.is_none() && lo < hi && (0..1_000_000_000).contains(&lo);
                if dense {
                    self.signals.register_element_run(&scoped, false);
                }
                // Width ranges use the same canonical indices as dense values.
                let shared_width = dense && hi < 1_000_000_000;
                if shared_width {
                    self.widths.declare_fixed(&scoped, lo as u64, hi as u64, width);
                }
                let mut elem = String::with_capacity(scoped.len() + 12);
                elem.push_str(&scoped);
                elem.push('[');
                let elem_pfx = elem.len();
                for i in lo..=hi {
                    elem.truncate(elem_pfx);
                    Self::push_i64(&mut elem, i);
                    elem.push(']');
                    if let Some(su) = &elem_su {
                        let mut cells = Vec::new();
                        self.struct_leaf_plain_defaults(
                            &format!("{}[{}]", prop, i),
                            su,
                            0,
                            &mut cells,
                        );
                        for (k, v) in cells {
                            instance.insert_unslotted_prop(k, v);
                        }
                    }
                    if !shared_width {
                        self.widths.insert(elem.clone(), width);
                    }
                    self.sig_insert(elem.clone(), fill.clone());
                }
            }
            // Per-instance MULTI-dim fixed array members (`test_t foo[0:3][0:7]`):
            // register the full shape so nested index access and multi-var
            // foreach resolve, and default every element to 0 (a class-handle
            // element's default is null). Oversized shapes stay lazy.
            for (prop, (shape, width)) in cdef.array_nd_properties.iter() {
                if !Self::coll_decl_live(&cdef.name, prop, &hidden_collections)
                    || instance.extra_coll(prop).is_some_and(|ec| {
                        matches!(ec.kind, Some(super::class_state::StructCollKind::Fixed))
                    })
                {
                    continue;
                }
                let width = if scan_prop_widths {
                    self.resolve_prop_packed_width(
                        cdef,
                        prop,
                        &instance,
                        &computed_spec,
                        &mut cdef_params[ci],
                    )
                    .unwrap_or(*width)
                } else {
                    *width
                };
                let scoped = format!("{}#{}", handle, prop);
                // §8.25: sized by a value parameter — this object's shape.
                let own_bounds = cdef
                    .param_sized_props
                    .get(prop)
                    .and_then(|dims| self.param_sized_decl_dims(dims, &instance, &classes_to_init))
                    .filter(|bounds| bounds.len() == shape.len());
                let own_shape = own_bounds.as_ref().map(|bounds| {
                    bounds.iter().map(|&(l, r)| (l.min(r), l.max(r))).collect()
                });
                let shape = own_shape.as_ref().unwrap_or(shape);
                let (mut fill, elem_su) = self.class_array_elem_fill(cdef, prop, width);
                let elem_dt = if elem_su.is_none() {
                    self.class_prop_elem_type(cdef, prop)
                        .cloned()
                        .or_else(|| cdef.property_types.get(prop).cloned())
                } else {
                    None
                };
                if elem_dt.as_ref().is_some_and(|dt| {
                    let resolved = self.resolve_dt_ref(dt);
                    super::elaborate::is_type_real_resolved(resolved, &self.module.typedef_types)
                        || matches!(
                            resolved,
                            DataType::TypeReference { name, .. }
                                if !name.has_scope()
                                    && instance
                                        .type_bindings()
                                        .get(&name.name.name)
                                        .is_some_and(|b| self.concrete_type_real(b.trim()))
                        )
                }) {
                    fill = Value::from_f64(0.0);
                }
                if elem_su.is_none()
                    && self.class_prop_fixed_scalar_nd(cdef, &classes_to_init, prop)
                {
                    if elem_dt.as_ref().is_some_and(|dt| {
                        matches!(
                            self.resolve_dt_ref(dt),
                            DataType::Simple {
                                kind: crate::ast::types::SimpleType::String,
                                ..
                            }
                        )
                    }) {
                        fill = Value::from_string("");
                    }
                    let is_signed = elem_dt.as_ref().is_some_and(|dt| {
                        matches!(
                            self.resolve_dt_ref(dt),
                            DataType::IntegerAtom { .. }
                                | DataType::IntegerVector { .. }
                                | DataType::Implicit { .. }
                                | DataType::Enum(_)
                                | DataType::Struct(_)
                        ) && super::elaborate::is_type_signed_resolved(
                            dt,
                            &self.module.typedef_types,
                        )
                    });
                    self.note_member_decl_dims(cdef, prop, &scoped, own_bounds.as_deref());
                    let decl_dims = own_bounds
                        .or_else(|| cdef.array_prop_decl_dims.get(prop).cloned())
                        .filter(|dd| dd.len() == shape.len())
                        .unwrap_or_default();
                    let ec = instance.extra_collection_mut_or_insert(prop);
                    ec.kind = Some(super::class_state::StructCollKind::FixedScalar);
                    ec.fixed_dims = shape.clone();
                    ec.fixed_decl_dims = decl_dims;
                    ec.elem_width = width;
                    ec.is_signed = is_signed;
                    ec.elem_dt = elem_dt;
                    ec.fixed_fill = Some(fill);
                    self.has_extra_class_colls = true;
                    continue;
                }
                self.note_member_decl_dims(cdef, prop, &scoped, own_bounds.as_deref());
                if shape.len() == 2 {
                    class_metadata!(
                        self.module.arrays_2d,
                        insert(scoped.clone(), (shape[0], shape[1], width))
                    );
                } else {
                    class_metadata!(
                        self.module.arrays_nd,
                        insert(scoped.clone(), (shape.clone(), width))
                    );
                }
                let total: i64 = shape.iter().map(|&(lo, hi)| (hi - lo + 1).max(0)).product();
                // §6.8, §7.4: x for a 4-state element type (see above).
                if total > 0 && total <= 65536 {
                    let mut idx: Vec<i64> = shape.iter().map(|d| d.0).collect();
                    'fill: loop {
                        let mut name = scoped.clone();
                        for v in &idx {
                            name = format!("{}[{}]", name, v);
                        }
                        if let Some(su) = &elem_su {
                            let mut cells = Vec::new();
                            let cell = format!("{}{}", prop, &name[scoped.len()..]);
                            self.struct_leaf_plain_defaults(&cell, su, 0, &mut cells);
                            for (k, v) in cells {
                                instance.insert_unslotted_prop(k, v);
                            }
                        }
                        self.widths.insert(name.clone(), width);
                        self.sig_insert(name, fill.clone());
                        let mut k = shape.len();
                        loop {
                            if k == 0 {
                                break 'fill;
                            }
                            k -= 1;
                            idx[k] += 1;
                            if idx[k] <= shape[k].1 {
                                break;
                            }
                            idx[k] = shape[k].0;
                        }
                    }
                }
            }
            // The chain is leaf-first: a base declaration cannot change the
            // shape of a property hidden by the derived class (§8.14).
            if classes_to_init.len() > 1 {
                hidden_collections.extend(cdef.properties.keys().map(String::as_str));
            }
        }
        // Record concrete bindings for the leaf class's TYPE parameters
        // (e.g. `T -> Base` for `Mk#(Base)`). A later unqualified `obj =
        // new()` whose declared type is one of these params resolves through
        // these bindings to construct the right class (see the `new`
        // dispatch). Type and value params may be INTERLEAVED
        // (e.g. `component_registry#(type T, string Tname)` — type first),
        // so look each type param up by NAME in `arg_map` (which maps args by
        // `param_order` slot, or by kind for the recovered named form §8.26).
        for tp_name in class_def.type_param_names.iter() {
            let mut bound: Option<String> = None;
            if let Some(ta) = arg_map.get(tp_name) {
                if let Some(concrete) = Self::leaf_ident_name(ta) {
                    // The type arg may itself be a type PARAMETER of the enclosing
                    // parameterized context (`uvm_resource#(T)` where `T` is
                    // config_db's own param) — resolve it to the concrete type so
                    // the instance's binding is `T -> int`, not `T -> T`.
                    //
                    // A type arg that is a SPECIALIZATION of the ENCLOSING class's
                    // own parameter (`uvm_callback_iter#(special_comp#(N),...)` on
                    // a special_comp#(N) instance) carries a bare value-parameter
                    // name `N` in its `#(...)`. leaf_ident_name returns the raw
                    // `special_comp#(N)` string, so binding `T -> "special_comp#(N)"`
                    // captures N as literal text and every later `T`-param
                    // resolution inside the iterator's methods (`first()` calling
                    // `uvm_callbacks#(T,CB)::get_first`) ends up at the un-
                    // specialized `special_comp` cell — empty typewide queue,
                    // so `get_first`/`first()` returned null. Resolve the
                    // `#(N)` args through the ACTIVE specialization here, so the
                    // binding is the concrete `special_comp#(1)`.
                    let concrete = if concrete.contains('(')
                        && matches!(ta.kind, ExprKind::Specialization(_))
                    {
                        self.expr_to_spec_fragment(ta).unwrap_or(concrete)
                    } else {
                        concrete
                    };
                    // §25.9: `virtual my_if#(T)` binds the enclosing context's
                    // `T` inside its own `#(...)`.
                    let concrete = match self.parse_vif_frag(&concrete) {
                        Some((iname, args, modport)) => {
                            let args = args
                                .iter()
                                .map(|a| {
                                    self.resolve_type_param_binding(a)
                                        .unwrap_or_else(|| a.clone())
                                })
                                .collect();
                            self.canonical_vif_frag(&iname, args, modport)
                        }
                        None => concrete,
                    };
                    bound = Some(
                        self.resolve_type_param_binding(&concrete)
                            .unwrap_or(concrete),
                    );
                }
            } else if active_targets_leaf {
                // A bare constructor in this specialization inherits its
                // type arguments from the active class (§8.25).
                bound = self.resolve_type_param_binding(tp_name);
            }
            // Only when the specialization SUPPLIED nothing for this parameter.
            // If an argument was given but could not be reduced to a type name,
            // the parameter is still explicitly specialized — substituting the
            // declared default there would bind the wrong type outright (and
            // then clamp values to it), which is worse than leaving it unbound.
            if bound.is_none() && !arg_map.contains_key(tp_name) {
                // §8.25: a type parameter the specialization does not supply
                // takes its DECLARED DEFAULT — `class box #(type CLASS_T =
                // simple_payload)` instantiated as `box#(.PAYLOAD_T(int))`
                // still binds `CLASS_T -> simple_payload`. Without this the
                // parameter stayed unbound and a property declared `CLASS_T o;`
                // was never constructed by `o = new()`, reading back x; the
                // same class only worked when the default was written out
                // explicitly in the `#(...)` list.
                if let Some((_, dflt)) = class_def
                    .type_param_defaults
                    .iter()
                    .find(|(n, _)| n == tp_name)
                {
                    let dflt = dflt.trim();
                    if !dflt.is_empty() {
                        // §8.25.4(ii): a default may reference a SIBLING type
                        // parameter of the same class (`uvm_sequencer#(type
                        // REQ, type RSP=REQ)`). Resolve it through THIS
                        // specialization's own concrete bindings — the arg
                        // map first, then a parameter already bound on the
                        // instance — so RSP binds REQ's concrete argument
                        // (e.g. simple_item), not the literal name "REQ";
                        // a $cast against the specialization then matches.
                        let resolved = if class_def.type_param_names.iter().any(|n| n == dflt) {
                            arg_map
                                .get(dflt)
                                .and_then(Self::leaf_ident_name)
                                .or_else(|| instance.type_bindings().get(dflt).cloned())
                                .or_else(|| self.resolve_type_param_binding(dflt))
                                .unwrap_or_else(|| dflt.to_string())
                        } else {
                            self.resolve_type_param_binding(dflt)
                                .unwrap_or_else(|| dflt.to_string())
                        };
                        bound = Some(resolved);
                    }
                }
            }
            if let Some(resolved) = bound {
                instance.type_bindings_mut().insert(tp_name.clone(), resolved);
            }
        }
        // Capture the active specialization on the instance when it targets
        // THIS class, so a later VIRTUAL method call can restore it
        // (`current_spec` is otherwise lost once the constructing static
        // call returns). This is what lets a typedef-specialization singleton
        // — `static this_type m_inst; m_inst = new()` inside a static method
        // dispatched on `typedef Common#(int,"alpha") AliasT;` — answer
        // value-parameter lookups in later virtual calls.
        //
        // §8.25 (#1842): for a class with value parameters only, the
        // specialization computed for THIS `new` is the object's own when
        // the active one belongs to an unrelated class or the `new` has an
        // explicit `#(...)` list. A `box #(W + 1)` built in a method of
        // `holder #(2)` was left without one, and a `box #(7)` built in a
        // method of `box #(5)` took `box #(5)`, so their methods sized
        // `W`-dependent types by the other specialization. A type argument
        // (`C#(T)`) can lose its own `#(...)` in the computed signature, so
        // a class with type parameters keeps the active one.
        let c_base = class_name_owned
            .split('#')
            .next()
            .unwrap_or(&class_name_owned);
        let current_targets = self.current_spec.as_ref().is_some_and(|(b, _)| {
            active_targets_leaf || b == c_base || self.class_extends(b, c_base)
        });
        let explicit_args = type_args.is_some_and(|t| !t.is_empty());
        let active_spec = if computed_spec.is_some()
            && (explicit_args || !current_targets)
            && self
                .get_class_def(&class_name_owned)
                .is_some_and(|cd| cd.type_param_names.is_empty())
        {
            computed_spec.as_ref()
        } else {
            self.current_spec.as_ref().or(computed_spec.as_ref())
        };
        if let Some((b, sig)) = active_spec {
            if active_targets_leaf || b == c_base {
                instance.set_spec(Some((c_base.to_string(), sig.clone())));
            } else if self.class_extends(b, c_base) {
                if let Some(anc_sig) = self.ancestor_spec(b, sig, c_base) {
                    let anc_sig = self.canonicalize_spec_sig(c_base, &anc_sig);
                    instance.set_spec(Some((c_base.to_string(), anc_sig)));
                }
            }
        }
        // §8.25: retain typed defaults before parameter fields initialize.
        if caller_spec.is_some() && instance.spec().is_none() {
            instance.set_spec(computed_spec.clone());
        }
        self.heap.place(handle, Some(Box::new(instance)));
        // §18.14.1: each object owns an independent RNG stream seeded from the
        // creating thread's stream at `new()`.
        let obj_stream = self.process_rng(self.current_pid).child_stream();
        self.obj_default_rng.insert(handle, obj_stream);
        // §8.25 / §6.20.2: the ELEMENT width of a fixed-array or queue member
        // follows this specialization too (`bit [W-1:0] a[2]`, `T q[$]`).
        // The per-instance storage registered above used the class table's
        // default-parameter width; now that the object carries its parameter
        // and type bindings, re-register any member whose width moved.
        let chain_is_param = chain_has_params
            || classes_to_init
                .iter()
                .any(|c| !c.type_param_names.is_empty());
        if chain_is_param {
            self.respec_member_elem_widths(handle, &classes_to_init);
            self.note_event_type_params(handle, &classes_to_init);
        }
        // Per-instance TYPE-PARAM-BOUND collection members
        // (`#(type T=int) data;` instantiated with T bound to a queue/array
        // typedef such as `typedef int a_i[];`). These live only in
        // `cd.properties` generically and never reach `queue_properties` /
        // `array_properties`, so whole-assignment / size / index / `%p` paths
        // had no array table entry and treated `data` as a scalar. Register
        // `<handle>#member` as a dynamic array once this instance's type
        // bindings (set above) resolve the parameter to a concrete collection
        // type.
        let all_candidates: Vec<(usize, String)>;
        let candidates: &[(usize, String)] = match tpl.as_ref() {
            Some(t) => &t.coll_candidates,
            None => {
                let mut v = Vec::new();
                for (ci, cdef) in classes_to_init.iter().enumerate() {
                    for (prop, sig) in cdef.properties.iter() {
                        if !(cdef.queue_properties.contains_key(prop)
                            || cdef.assoc_properties.contains_key(prop)
                            || cdef.array_properties.contains_key(prop)
                            || cdef.array_nd_properties.contains_key(prop)
                            || cdef.static_collections.iter().any(|(n, ..)| n == prop)
                            || sig.type_name.is_none())
                        {
                            v.push((ci, prop.clone()));
                        }
                    }
                }
                all_candidates = v;
                &all_candidates
            }
        };
        for (ci, prop) in candidates {
            let cdef = &classes_to_init[*ci];
            let Some(sig) = cdef.properties.get(prop) else {
                continue;
            };
            {
                if !self.prop_bound_collection(handle, &cdef.name, prop) {
                    continue;
                }
                let raw = sig.type_name.as_deref().unwrap_or(prop);
                let concrete = self
                    .heap
                    .get(handle)
                    .and_then(|o| o.as_ref())
                    .and_then(|i| i.type_bindings().get(raw).cloned())
                    .unwrap_or_else(|| raw.to_string());
                let w = self
                    .module
                    .typedef_elem_widths
                    .get(&concrete)
                    .copied()
                    .unwrap_or(sig.width)
                    .max(1);
                let scoped = format!("{}#{}", handle, prop);
                class_metadata!(self.module.dynamic_arrays, insert(scoped.clone()));
                class_metadata!(self.module.arrays, insert(scoped.clone(), (0, 63, w)));
                self.set_queue_size(&scoped, 0);
            }
        }
        // Re-evaluate scalar property initializers against the live parameter
        // table and instance context, before the constructor runs (SV applies
        // member initializers prior to `new`'s body). `elaborate_class`
        // computed them with no params, so defaults like `= NUM_HARTS` /
        // `= XLEN` would otherwise be 0. Base-class first so derived overrides.
        self.this_stack.push(Some(handle));
        // §7.2.2: an unpacked-struct property starts with its members'
        // declared defaults (its own initializer, if any, runs below and
        // overrides them). The member cells used to stay absent and read 0.
        if let Some(t) = tpl.as_ref().filter(|t| !t.struct_cells.is_empty()) {
            if let Some(Some(inst)) = self.heap.get_mut(handle) {
                for (key, v) in &t.struct_cells {
                    inst.insert_unslotted_prop(key.clone(), v.clone());
                }
            }
        }
        {
            let mut defs = tpl
                .as_ref()
                .map(|t| t.struct_defaults.clone())
                .unwrap_or_default();
            // Fixed struct arrays use heap member cells too. Their bounds may
            // depend on this object's parameters, not the cached class shape.
            for cdef in classes_to_init {
                for prop in cdef
                    .array_properties
                    .keys()
                    .chain(cdef.array_nd_properties.keys())
                {
                    let Some(su) = self
                        .class_prop_struct(handle, prop)
                        .filter(|su| Self::spreads_member_wise(su))
                    else {
                        continue;
                    };
                    let shape = if let Some(&(lo, hi, _)) = cdef.array_properties.get(prop) {
                        vec![self.inst_fixed_bounds(cdef, handle, prop, (lo, hi))]
                    } else {
                        self.inst_nd_shape(cdef, handle, prop)
                            .unwrap_or_else(|| cdef.array_nd_properties[prop].0.clone())
                    };
                    for suffix in Self::nd_index_suffixes(&shape) {
                        self.struct_member_defaults(
                            &format!("{}{}", prop, suffix),
                            &su,
                            0,
                            &mut defs,
                        );
                    }
                }
            }
            for (key, init, mdt) in defs {
                let w = super::elaborate::resolve_type_width(
                    &mdt,
                    Some(&self.module.parameters),
                    Some(&self.module.typedefs),
                )
                .max(1);
                let raw = self.eval_expr_ctx(&init, w);
                let two_state =
                    super::elaborate::is_type_two_state_resolved(&mdt, &self.module.typedef_types);
                let is_real = self.dt_is_real(&mdt);
                let signed = self.type_is_signed_concrete(&mdt);
                let v = self.fit_local_decl_init(raw, w, &mdt, two_state, is_real, signed);
                if let Some(Some(inst)) = self.heap.get_mut(handle) {
                    inst.insert_unslotted_prop(key, v);
                }
            }
        }
        self.this_stack.pop();
        let simple = tpl.as_ref().filter(|t| t.root_without_initializers);
        if simple.is_some_and(|t| !t.has_constructor)
            && args.is_empty()
            && self.pending_vm_value_args.is_none()
            && self.pending_call_static_class.is_none()
        {
            return Value::from_u64(handle as u64, 32);
        }
        // An empty entry still roots the receiver during argument evaluation
        // and nested allocations. No base or property callbacks are pending.
        let direct = simple.is_some_and(|t| t.has_constructor);
        let pending = if direct { Vec::new() } else { classes_to_init.to_vec() };
        self.pending_class_initializers.insert(handle, pending);
        let saved_spec = self.clone_spec_pooled();
        if let Some(caller_spec) = caller_spec {
            self.current_spec = caller_spec;
        } else if computed_spec.is_some() {
            self.current_spec = computed_spec.clone();
        }
        if direct {
            self.exec_method_in_class_hierarchy(handle, &class_def.name, "new", args);
            self.pending_class_initializers.remove(&handle);
        } else {
            self.exec_method_call(handle, "new", args);
        }
        // A declaration without an executable constructor still initializes
        // its fields. Normal constructor dispatch drains the pending classes.
        while let Some(class) = self
            .pending_class_initializers
            .get(&handle)
            .and_then(|classes| classes.last())
            .map(|cd| cd.name.clone())
        {
            self.initialize_pending_class_properties(handle, &class);
        }
        self.restore_spec_pooled(saved_spec);
        Value::from_u64(handle as u64, 32)
    }

    /// §8.4: a method call on a null handle. At the top level (a module or
    /// testbench process body) the run aborts, like the reference simulator;
    /// inside class code (deep library code, where an emulation gap can leave
    /// a handle null) the call is reported once per site and skipped, the
    /// policy `blocking_call_on_null_receiver` and the property-read path
    /// apply.
    pub(super) fn report_null_handle_call(&mut self, method_name: &str) {
        let in_method = self.this_stack.last().copied().flatten().is_some()
            || self.class_context_stack.last().cloned().flatten().is_some()
            || !self.local_stack.is_empty();
        let m = format!(
            "[xezim][error] null handle at time {} — method `{}` called on a null \
             class handle (§8.4); the call runs nothing{}",
            self.time,
            method_name,
            if in_method { "" } else { ", aborting" }
        );
        if in_method {
            if self.null_call_reported.insert(method_name.to_string()) {
                self.record_output(m.clone());
                self.stdout_writeln(&m);
            }
            return;
        }
        self.record_output(m.clone());
        self.stdout_writeln(&m);
        self.abort_run();
    }

    /// §8.4: a method call through a null handle whose receiver is declared
    /// `decl` (a class name, possibly specialized). Only an access to a
    /// non-static member or a virtual method is illegal through null, so a
    /// non-virtual method runs, bound to the declared class as §8.20 binds
    /// it for a live object, with a null `this`. None when `decl` declares
    /// no such method, a static one (it dispatches elsewhere) or a virtual
    /// one (illegal through null; the caller reports it).
    pub(super) fn call_on_null_receiver(
        &mut self,
        decl: &str,
        method_name: &str,
        args: &[Expression],
    ) -> Option<Value> {
        self.call_on_null_receiver_of(None, decl, method_name, args)
    }

    /// `call_on_null_receiver` for a receiver that is the variable `var`,
    /// whose declaration names its specialization (`C #(8) h`).
    pub(super) fn call_on_null_receiver_of(
        &mut self,
        var: Option<&str>,
        decl: &str,
        method_name: &str,
        args: &[Expression],
    ) -> Option<Value> {
        let resolved = self.class_through_typedefs(decl)?;
        let decl = resolved.as_str();
        let base = decl.split('#').next().unwrap_or(decl).trim();
        if method_name == "new"
            || !self.class_has_method(base, method_name)
        {
            return None;
        }
        // §8.10, §8.23: a static method needs no object, so it runs on the
        // declared class of any null receiver: a variable, an element of a
        // collection or a function's result.
        if self.is_static_method(base, method_name) {
            let saved = self
                .spec_for_null_receiver(var, decl)
                .map(|s| std::mem::replace(&mut self.current_spec, Some(s)));
            let v = self.exec_static_method_via_object(base, method_name, args, 0);
            if let Some(prev) = saved {
                self.current_spec = prev;
            }
            return v;
        }
        // A virtual method through null is illegal (§8.4); the caller's own
        // handling (a report, or its later fallbacks) stays in charge.
        let target = self.nonvirtual_target_class(base, method_name)?;
        // §8.25: the declared specialization supplies the body's parameters.
        let saved = self
            .spec_for_null_receiver(var, decl)
            .map(|s| std::mem::replace(&mut self.current_spec, Some(s)));
        let v = self.exec_method_in_class_hierarchy(0, &target, method_name, args);
        if let Some(prev) = saved {
            self.current_spec = prev;
        }
        Some(v)
    }

    /// The declared class of a receiver expression whose value is null: a
    /// variable, a property, an element of a collection of handles, a
    /// function's return type.
    pub(super) fn null_receiver_class(&mut self, expr: &Expression) -> Option<String> {
        // With no object, a bare name is a property of the class in scope;
        // the general lookups answer with that class itself.
        let in_class_scope = self.this_stack.last().copied().flatten().is_none();
        in_class_scope
            .then(|| self.context_class_prop_class(expr))
            .flatten()
            .or_else(|| self.receiver_static_class(expr, 0))
            .or_else(|| self.call_return_class(expr))
            .or_else(|| self.get_expr_type_name(expr))
            .or_else(|| {
                // An element of an array of handles that an object holds.
                let mut array = expr;
                while let ExprKind::Index { expr, .. } | ExprKind::Paren(expr) = &array.kind {
                    array = expr;
                }
                if let ExprKind::Ident(h) = &array.kind
                    && let [.., holder, last] = h.path.as_slice()
                    && holder.selects.is_empty()
                    && (!last.selects.is_empty() || !std::ptr::eq(array, expr))
                {
                    let holder = Expression::new(ExprKind::Ident(Box::new(hier_prefix(h))), expr.span);
                    let member = MemberAccessData {
                        expr: Box::new(holder),
                        member: last.name.clone(),
                        scoped: false,
                    };
                    let member = ExprKind::MemberAccess(Box::new(member));
                    return self.receiver_static_class(&Expression::new(member, expr.span), 0);
                }
                let member = matches!(array.kind, ExprKind::MemberAccess(_));
                (member && !std::ptr::eq(array, expr))
                    .then(|| self.receiver_static_class(array, 0))?
            })
            .and_then(|t| self.class_through_typedefs(&t))
    }

    /// The declared class of a bare property of the class whose scope is
    /// current when no object is (`sp` in `static int y = sp.m();`, a
    /// static property initializer).
    fn context_class_prop_class(&self, expr: &Expression) -> Option<String> {
        let ExprKind::Ident(h) = &expr.kind else {
            return None;
        };
        if h.root.is_some() || h.path.len() != 1 || !h.path[0].selects.is_empty() {
            return None;
        }
        let ctx = self.class_context_stack.last()?.as_deref()?;
        self.class_prop_type_named(ctx, &h.path[0].name.name)
    }

    /// §13.4, §8.11, §23.9 (#1830): the declared return `DataType` of a call
    /// expression without evaluating it (a method of the class in scope, a free
    /// function, a static method `C::mk()`, or a method of a receiver).
    pub(super) fn call_return_datatype(&mut self, expr: &Expression) -> Option<DataType> {
        let ExprKind::Call(bx_call) = &expr.kind else {
            return None;
        };let func = &bx_call.func;
        match &func.kind {
            ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
                let name = &h.path[0].name.name;
                if let Some(ctx) = self.class_context_stack.last().and_then(|c| c.as_deref()) {
                    if let Some(dt) = self.class_method_return_type(ctx, name) {
                        return Some(dt);
                    }
                }
                self.fn_decl_rc(name).map(|fd| fd.return_type.clone())
            }
            ExprKind::Ident(h)
                if h.path.len() >= 2 && h.path.iter().all(|s| s.selects.is_empty()) =>
            {
                let method = &h.path.last()?.name.name;
                if h.path.len() == 2 {
                    let head = &h.path[0].name.name;
                    if self.module.classes.contains_key(head) {
                        if let Some(dt) = self.class_method_return_type(head, method) {
                            return Some(dt);
                        }
                    }
                    let pkg_fn = format!("{head}::{method}");
                    if let Some(fd) = self.fn_decl_rc(&pkg_fn) {
                        return Some(fd.return_type.clone());
                    }
                }
                let recv = Expression::new(ExprKind::Ident(Box::new(hier_prefix(h))), func.span);
                let cls = self.receiver_class_of(&recv)?;
                self.class_method_return_type(&cls, method)
            }
            ExprKind::MemberAccess(bx_member_access7) => {let (recv, member) = (&bx_member_access7.expr, &bx_member_access7.member);
                let cls = match &recv.kind {
                    ExprKind::Ident(rh)
                        if rh.path.len() == 1
                            && rh.path[0].selects.is_empty()
                            && self.module.classes.contains_key(&rh.path[0].name.name) =>
                    {
                        rh.path[0].name.name.clone()
                    }
                    ExprKind::Call(_bx_call1) => { self.call_return_class(recv)? },
                    _ => self.receiver_class_of(recv)?,
                };
                self.class_method_return_type(&cls, &member.name)
            }
            _ => None,
        }
    }

    /// The declared return class of a call receiver: a free function
    /// (`get_null().m()`) or a method of a live object (`h.nullh().m()`).
    fn call_return_class(&mut self, expr: &Expression) -> Option<String> {
        match self.call_return_datatype(expr)? {
            crate::ast::types::DataType::TypeReference { name, .. } => Some(name.name.name),
            _ => None,
        }
    }

    /// §8.14: the DECLARED class of a receiver expression, never the
    /// runtime class of the object it holds: a variable's declared type, a
    /// property's declared type, or a call's declared return type
    /// (resolved recursively, so `b.vself()` where `b` is base-typed and
    /// holds a derived object still yields the base return type, not the
    /// covariant override's). `None` when it cannot be pinned.
    /// True when `tn` names a type parameter (or a class-local alias
    /// of one) anywhere in `start`'s extends chain (§8.25): such a
    /// type has no declared class and must not resolve to a global
    /// class of the same name.
    fn type_name_is_type_param_in_chain(&self, start: &str, tn: &str) -> bool {
        let mut cur = Some(start.split('#').next().unwrap_or(start));
        let mut guard = 0;
        while let Some(cname) = cur {
            guard += 1;
            if guard > 64 {
                return true;
            }
            let Some(cd) = self.module.classes.get(cname) else {
                return false;
            };
            if cd.type_param_names.iter().any(|n| n == tn) {
                return true;
            }
            if let Some(crate::ast::types::DataType::TypeReference {
                name: tname, ..
            }) = cd.typedef_targets.get(tn)
                && cd.type_param_names.contains(&tname.name.name)
            {
                return true;
            }
            cur = cd
                .extends
                .as_deref()
                .map(|e| e.split('#').next().unwrap_or(e));
        }
        false
    }

    /// The declared class of a property, or `None` when the property
    /// is declared with a type parameter (§8.25): that is a final
    /// answer, never a fall-through to a global class of the same name.
    fn prop_declared_class(&self, cls: &str, member: &str) -> Option<String> {
        let mut cur = Some(cls.split('#').next().unwrap_or(cls));
        let mut guard = 0;
        while let Some(cname) = cur {
            guard += 1;
            if guard > 64 {
                return None;
            }
            let cd = self.module.classes.get(cname)?;
            if let Some(dt) = cd.property_types.get(member) {
                if let crate::ast::types::DataType::TypeReference { name, .. } = dt
                    && self.type_name_is_type_param_in_chain(cname, &name.name.name)
                {
                    return None;
                }
                break;
            }
            cur = cd.extends.as_deref();
        }
        self.prop_class_type_from_class(cls, member, None)
    }

    pub(super) fn declared_receiver_class(&mut self, expr: &Expression) -> Option<String> {
        // A receiver reached through a struct member (`h.c`, `this.h.c`
        // inside a class) has no class-typed intermediate property;
        // the dotted-prefix walk resolves it (§7.2, §8.14).
        fn flatten(e: &Expression, out: &mut Vec<String>) -> bool {
            match &e.kind {
                ExprKind::This => {
                    out.push("this".to_string());
                    true
                }
                ExprKind::Ident(h) => {
                    if h.path.iter().any(|s| !s.selects.is_empty()) {
                        return false;
                    }
                    out.extend(h.path.iter().map(|s| s.name.name.clone()));
                    true
                }
                ExprKind::MemberAccess(bx) => {
                    flatten(&bx.expr, out) && {
                        out.push(bx.member.name.clone());
                        true
                    }
                }
                ExprKind::Paren(inner) => flatten(inner, out),
                _ => false,
            }
        }
        let mut segs = Vec::new();
        if flatten(expr, &mut segs) && segs.len() >= 2 {
            if let Some(c) = self.declared_class_of_dotted_prefix(&segs) {
                return Some(c);
            }
        }
        match &expr.kind {
            ExprKind::Paren(inner) => self.declared_receiver_class(inner),
            ExprKind::This => self
                .class_context_stack
                .last()
                .and_then(|c| c.clone())
                .or_else(|| {
                    self.this_stack
                        .last()
                        .copied()
                        .flatten()
                        .and_then(|h| self.heap.get(h).and_then(|o| o.as_ref()))
                        .map(|i| i.class_name.to_string())
                }),
            ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
                let name = &h.path[0].name.name;
                if name == "super" {
                    let ctx = self.class_context_stack.last().and_then(|c| c.clone())?;
                    return self
                        .module
                        .classes
                        .get(&ctx)
                        .and_then(|cd| cd.extends.clone());
                }
                // No property fallback: a shadowing non-class local
                // must not be re-typed as the property it shadows.
                // `class_of_var` already resolves properties of `this`,
                // except a type-parameter property, which has no
                // declared class (§8.25).
                if let Some(ctx) = self
                    .class_context_stack
                    .last()
                    .and_then(|c| c.as_deref())
                    .map(str::to_string)
                    && self.prop_declared_class(&ctx, name).is_none()
                    && self
                        .module
                        .classes
                        .get(ctx.split('#').next().unwrap_or(&ctx))
                        .is_some_and(|cd| {
                            let mut cur = Some(cd);
                            let mut found = false;
                            let mut guard = 0;
                            while let Some(c) = cur {
                                guard += 1;
                                if guard > 64 {
                                    break;
                                }
                                if c.property_types.contains_key(name) {
                                    found = true;
                                    break;
                                }
                                cur = c
                                    .extends
                                    .as_deref()
                                    .and_then(|e| {
                                        self.module
                                            .classes
                                            .get(e.split('#').next().unwrap_or(e))
                                    });
                            }
                            found
                        })
                {
                    return None;
                }
                self.class_of_var(name)
            }
            ExprKind::Ident(h) if h.path.len() >= 2 => {
                let mut cls = self.declared_receiver_class(&Expression::new(
                    ExprKind::Ident(Box::new(crate::ast::expr::HierarchicalIdentifier {
                        root: h.root.clone(),
                        module_scoped: h.module_scoped,
                        path: h.path[..1].to_vec(),
                        span: h.span,
                        cached_signal_id: crate::ast::cache::SignalCache::new(None),
                        cached_resolved_name: crate::ast::cache::NameCache::new(),
                        bound: crate::ast::binding::Bound::UNSET,
                    })),
                    expr.span,
                ))?;
                for seg in &h.path[1..] {
                    if !seg.selects.is_empty() {
                        return None;
                    }
                    cls = self.prop_declared_class(&cls, &seg.name.name)?;
                }
                Some(cls)
            }
            ExprKind::MemberAccess(bx) => {
                let base_cls = self.declared_receiver_class(&bx.expr)?;
                self.prop_declared_class(&base_cls, &bx.member.name)
            }
            ExprKind::Call(_) => match self.call_return_datatype_static(expr)? {
                crate::ast::types::DataType::TypeReference { name, .. } => {
                    self.class_through_typedefs(&name.name.name)
                }
                _ => None,
            },
            _ => None,
        }
        .map(|c| c.split('#').next().unwrap_or(&c).trim().to_string())
    }

    /// The declared class at the end of a dotted receiver prefix
    /// (`o.h.c`), walking class property types and struct member types
    /// (typedef'd or anonymous, at module, local or property scope).
    /// `None` unless every step is declared and the last names a class,
    /// so a plain integer member is never taken for a handle.
    pub(super) fn declared_class_of_dotted_prefix(&self, segs: &[String]) -> Option<String> {
        // Walk state: a named type, or an anonymous struct type whose
        // members are read directly.
        enum Walk {
            Named(String),
            Struct(DataType),
        }
        fn walk_of(dt: &DataType) -> Option<Walk> {
            match dt {
                DataType::TypeReference { name, .. } => {
                    Some(Walk::Named(name.name.name.clone()))
                }
                DataType::Struct(_) => Some(Walk::Struct(dt.clone())),
                _ => None,
            }
        }
        let root = segs.first()?;
        let ctx = self
            .class_context_stack
            .last()
            .and_then(|c| c.as_deref())
            .map(str::to_string)
            .or_else(|| {
                self.this_stack
                    .last()
                    .copied()
                    .flatten()
                    .and_then(|h| self.heap.get(h).and_then(|o| o.as_ref()))
                    .map(|i| i.class_name.to_string())
            });
        // An anonymous struct variable at module scope may have no
        // whole-variable declared type, while its member does
        // (`h.c` -> `cnt` in the dotted declaration table).
        // A property of `this`, own or inherited, possibly an
        // anonymous struct. It shadows a same-name module variable,
        // so it is resolved before the module tables below (§8.14).
        let prop_walk = |this: &Self| -> Option<Walk> {
            let ctx = ctx.as_deref()?;
            let mut cur = Some(ctx);
            while let Some(cname) = cur {
                let cd = this.module.classes.get(cname)?;
                if let Some(dt) = cd.property_types.get(root) {
                    return walk_of(dt);
                }
                cur = cd.extends.as_deref();
            }
            None
        };
        let mut skip = 0usize;
        let mut walk = if root == "this" {
            Walk::Named(ctx.clone()?)
        } else if root == "super" {
            let ctx = ctx?;
            Walk::Named(self.module.classes.get(&ctx)?.extends.clone()?)
        } else if let Some(tn) = self.local_typedef_type_of(root) {
            // A struct local shadowing a property keeps its own type;
            // the frame overlay only holds live locals, never module
            // variables.
            Walk::Named(tn)
        } else if let Some(tn) = self.class_of_var(root) {
            Walk::Named(tn)
        } else if let Some(w) = prop_walk(self) {
            w
        } else if segs.len() >= 2
            && !self.var_typedef_types.contains_key(root)
            && self.module.var_decl_types.get(root).is_none()
            && let Some(dt) = self
                .module
                .var_decl_types
                .get(&format!("{}.{}", root, segs[1]))
        {
            // An anonymous struct variable at module scope may have no
            // whole-variable declared type, while its member does
            // (`h.c` -> `cnt` in the dotted declaration table).
            skip = 1;
            walk_of(dt)?
        } else if let Some(tn) = self.var_typedef_types.get(root) {
            Walk::Named(tn.clone())
        } else if let Some(dt) = self.module.var_decl_types.get(root) {
            // A module-scope variable: `holder_t h;` or an anonymous
            // `struct { cnt c; } h;` (§7.2).
            walk_of(dt)?
        } else if let Some(tn) = self
            .module
            .signals
            .get(root)
            .and_then(|sig| sig.type_name.clone())
        {
            Walk::Named(tn.to_string())
        } else {
            return None;
        };
        for seg in &segs[1 + skip..] {
            // A named type may be a typedef chain ending at a struct;
            // resolve through it before reading the segment.
            for _ in 0..8 {
                let Walk::Named(tn) = &walk else { break };
                if self.module.classes.contains_key(tn.split('#').next().unwrap_or(tn)) {
                    break;
                }
                let Some(dt) = self.module.typedef_types.get(tn) else {
                    break;
                };
                let resolved = Self::resolve_type_ref_borrowed(dt, &self.module.typedef_types);
                match walk_of(resolved) {
                    Some(w) => walk = w,
                    None => return None,
                }
            }
            walk = match &walk {
                Walk::Struct(dt) => {
                    let DataType::Struct(su) = dt else {
                        return None;
                    };
                    let mut found = None;
                    for m in &su.members {
                        if m.declarators.iter().any(|d| &d.name.name == seg) {
                            found = walk_of(&m.data_type);
                            break;
                        }
                    }
                    found?
                }
                Walk::Named(tn) => {
                    let base = tn.split('#').next().unwrap_or(tn);
                    let mut cur = Some(base);
                    let mut found = None;
                    while let Some(cname) = cur {
                        let cd = self.module.classes.get(cname)?;
                        if let Some(dt) = cd.property_types.get(seg) {
                            // A type-parameter property (§8.25) has no
                            // declared class: `T` must not resolve to a
                            // global class named `T`.
                            if let crate::ast::types::DataType::TypeReference {
                                name, ..
                            } = dt
                                && self
                                    .type_name_is_type_param_in_chain(cname, &name.name.name)
                            {
                                return None;
                            }
                            found = walk_of(dt);
                            break;
                        }
                        cur = cd.extends.as_deref();
                    }
                    found?
                }
            };
        }
        match walk {
            Walk::Named(tn) => self
                .class_through_typedefs(&tn)
                .map(|c| c.split('#').next().unwrap_or(&c).trim().to_string()),
            Walk::Struct(_) => None,
        }
    }

    /// §13.4/§8.14: the declared return `DataType` of a call, resolving
    /// the callee against the receiver's DECLARED class (unlike
    /// `call_return_datatype`, whose receiver resolution prefers the
    /// runtime class and so picks a covariant override's return type).
    pub(super) fn call_return_datatype_static(
        &mut self,
        expr: &Expression,
    ) -> Option<DataType> {
        let (dt, declaring) = self.call_return_datatype_and_class(expr)?;
        // A return type naming a type parameter of the declaring
        // class (§8.25) has no declared class: `T` must not resolve
        // to a global class named `T`.
        if let crate::ast::types::DataType::TypeReference { name, .. } = &dt
            && let Some(decl) = &declaring
        {
            if self.type_name_is_type_param_in_chain(decl, &name.name.name) {
                return None;
            }
        }
        Some(dt)
    }

    fn call_return_datatype_and_class(
        &mut self,
        expr: &Expression,
    ) -> Option<(DataType, Option<String>)> {
        let ExprKind::Call(bx_call) = &expr.kind else {
            return None;
        };
        let func = &bx_call.func;
        match &func.kind {
            ExprKind::Paren(inner) => {
                let wrapped = Expression::new(
                    ExprKind::Call(Box::new(crate::ast::expr::CallData {
                        func: Box::new((**inner).clone()),
                        args: bx_call.args.clone(),
                    })),
                    expr.span,
                );
                self.call_return_datatype_and_class(&wrapped)
            }
            ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
                let name = &h.path[0].name.name;
                if let Some(ctx) = self.class_context_stack.last().and_then(|c| c.as_deref()) {
                    if let Some(dt) = self.class_method_return_type(ctx, name) {
                        return Some((dt, Some(ctx.to_string())));
                    }
                }
                self.fn_decl_rc(name).map(|fd| (fd.return_type.clone(), None))
            }
            ExprKind::Ident(h) if h.path.len() >= 2 => {
                let method = &h.path.last()?.name.name;
                if h.path.len() == 2 {
                    let head = &h.path[0].name.name;
                    if self.module.classes.contains_key(head) {
                        if let Some(dt) = self.class_method_return_type(head, method) {
                            return Some((dt, Some(head.to_string())));
                        }
                    }
                    let pkg_fn = format!("{head}::{method}");
                    if let Some(fd) = self.fn_decl_rc(&pkg_fn) {
                        return Some((fd.return_type.clone(), None));
                    }
                }
                let recv = Expression::new(ExprKind::Ident(Box::new(hier_prefix(h))), func.span);
                let cls = self.declared_receiver_class(&recv)?;
                self.class_method_return_type(&cls, method)
                    .map(|dt| (dt, Some(cls)))
            }
            ExprKind::MemberAccess(bx) => {
                let cls = self.declared_receiver_class(&bx.expr)?;
                self.class_method_return_type(&cls, &bx.member.name)
                    .map(|dt| (dt, Some(cls)))
            }
            _ => None,
        }
    }

    /// The class of a receiver: its object's runtime class when it is live,
    /// else its declared class.
    fn receiver_class_of(&self, recv: &Expression) -> Option<String> {
        let h = self.eval_handle_expr(recv).unwrap_or(0);
        self.receiver_static_class(recv, h)
            .or_else(|| self.get_expr_type_name(recv))
            .map(|c| c.split('#').next().unwrap_or(&c).trim().to_string())
    }

    /// `t` when it names a class (possibly specialized), or the class a
    /// typedef chain from it ends at (§6.18).
    pub(super) fn class_through_typedefs(&self, t: &str) -> Option<String> {
        let mut t = t.trim().to_string();
        for _ in 0..8 {
            let base = t.split('#').next().unwrap_or(&t).trim();
            if self.module.classes.contains_key(base) {
                return Some(t);
            }
            match self.module.typedef_types.get(base) {
                Some(crate::ast::types::DataType::TypeReference { name, .. }) => {
                    t = name.name.name.clone();
                }
                _ => return None,
            }
        }
        None
    }

    pub(super) fn exec_method_call_with_static(
        &mut self,
        handle: usize,
        method_name: &str,
        args: &[Expression],
        static_class: Option<&str>,
    ) -> Value {
        let prev = self.pending_call_static_class.take();
        self.pending_call_static_class = static_class.map(str::to_string);
        let res = self.exec_method_call(handle, method_name, args);
        self.pending_call_static_class = prev;
        res
    }

    pub(super) fn exec_method_call(
        &mut self,
        handle: usize,
        method_name: &str,
        args: &[Expression],
    ) -> Value {
        let call_static_class = self.pending_call_static_class.take();
        // Ctor-time binding for NON-virtual methods: a call on the object
        // UNDER CONSTRUCTION starts its search at the constructing class,
        // not the runtime leaf. A virtual method still dispatches by the
        // object's dynamic type (§8.20); §8.7 warns only that properties
        // it refers to may not have been initialized yet when it is
        // called from a constructor — the derived override runs.
        if method_name != "new" {
            let ctor_class = match self.ctor_class_stack.last() {
                Some((ch, cc))
                    if *ch == handle
                        && self.class_has_method(cc, method_name)
                        && self.nonvirtual_target_class(cc, method_name).is_some() =>
                {
                    Some(cc.clone())
                }
                _ => None,
            };
            if let Some(cc) = ctor_class {
                return self.exec_method_in_class_hierarchy(handle, &cc, method_name, args);
            }
        }
        // IEEE 1800-2023 §9.7 process class: kill/await/suspend/resume on a
        // process handle (>= PROCESS_HANDLE_BASE). These are intercepted here,
        // before any user-class dispatch.
        if let Some(pid) = Self::proc_handle_to_pid(handle as u64) {
            match method_name {
                "status" => {
                    return Value::from_u64(self.proc_status(pid) as u64, 32);
                }
                "kill" => {
                    self.proc_kill(pid);
                    return Value::zero(32);
                }
                "await" => {
                    // Block the calling process until `pid` terminates.
                    // The continuation is the remaining statement stream —
                    // captured by the CALLER (run_process_stmts) which passes
                    // an empty args slice; the real continuation is handled
                    // at the StatementKind::MethodCall dispatch site below.
                    // For the method-call-via-exec_method_call path (used by
                    // inline task calls), we mark the suspension here.
                    //
                    // NOTE: await() needs the caller's continuation, which
                    // exec_method_call doesn't have. The actual blocking is
                    // done at the call site (see the MethodCall dispatch in
                    // run_process_stmts). If we reach here, it means await()
                    // was called in a context without continuation capture
                    // — treat as a no-op (target already terminated).
                    return Value::zero(32);
                }
                "suspend" => {
                    self.proc_suspend(pid);
                    return Value::zero(32);
                }
                "resume" => {
                    self.proc_resume(pid);
                    return Value::zero(32);
                }
                _ => {} // fall through to srandom/randstate etc.
            }
        }
        // IEEE 1800-2023 §18.13/§18.14 random stability. `srandom(seed)`,
        // `get_randstate()` and `set_randstate(s)` are built-ins of BOTH the
        // §9.7 `process` class (`process::self().srandom(...)` — the token
        // handle is >= PROCESS_HANDLE_BASE) and of every class object
        // (`obj.srandom(...)`, `this.srandom(...)`). They are intercepted here,
        // ahead of user-method dispatch, unless the class actually defines an
        // override of its own.
        if matches!(method_name, "srandom" | "get_randstate" | "set_randstate")
            && !self
                .heap
                .get(handle)
                .and_then(|o| o.as_ref())
                .map(|i| self.class_has_method(&i.class_name, method_name))
                .unwrap_or(false)
        {
            if let Some(v) = self.exec_rand_state_method(handle, method_name, args) {
                return v;
            }
        }
        if method_name == "randomize" {
            // §18.11: `obj.randomize(null)` is the in-line constraint CHECKER —
            // it randomizes nothing and just reports whether the object's
            // current values satisfy its active constraints.
            if Self::is_randomize_check_args(args) {
                return self.exec_randomize_check(handle, &[]);
            }
            // §18.11: a member subset — `obj.randomize(a, b)`. Each argument
            // names a property of the object, so restrict the solve to those
            // and leave the rest as state.
            let subset: Option<HashSet<String>> = if args.is_empty() {
                None
            } else {
                let mut names: HashSet<String> = HashSet::default();
                for a in args {
                    match &a.kind {
                        ExprKind::Ident(h) if h.path.len() == 1 => {
                            names.insert(h.path[0].name.name.clone());
                        }
                        _ => return self.exec_randomize(handle),
                    }
                }
                Some(names)
            };
            let saved = std::mem::replace(&mut self.randomize_subset, subset);
            let r = self.exec_randomize(handle);
            self.randomize_subset = saved;
            return r;
        }

        // Built-in weak_reference#(T) methods (§8.30)
        if self.weak_references.contains_key(&handle) {
            match method_name {
                "get" => return self.weak_ref_get(handle),
                "clear" => {
                    self.weak_ref_clear(handle);
                    return Value::zero(32);
                }
                "get_id" => return self.weak_ref_get_id(args.first()),
                _ => {}
            }
        }
        if handle == 0
            && method_name == "get_id"
            && call_static_class
                .as_deref()
                .is_some_and(|c| self.builtin_container_kind(c) == Some("weak_reference"))
        {
            return self.weak_ref_get_id(args.first());
        }

        // Built-in mailbox / semaphore methods
        if self.mailboxes.contains_key(&handle) {
            match method_name {
                "put" => {
                    if let Some(arg) = args.first() {
                        // An UNPACKED struct has no single value to queue;
                        // stash it member-wise and queue its shadow id.
                        let kind = self.mbx_msg_kind(arg);
                        let v = self.mbx_message(arg);
                        // LRM §15.4.2: if a blocking get is waiting on this
                        // mailbox, hand the value directly to the waiter
                        // (skipping the queue) and reschedule its
                        // continuation at the current time.
                        // Push, then drain: a single-waiter handoff left a
                        // peek-woken item in the box while a GET waiter on the
                        // same mailbox stayed parked forever (peek+get pair on
                        // one FIFO — the sequencer get_next_item/item_done
                        // shape). The drain keeps delivering while items and
                        // waiters remain.
                        self.mbx_enqueue(handle, v, kind);
                        self.drain_mailbox_get_waiters(handle);
                    }
                    return Value::zero(32);
                }
                "get" | "peek" => {
                    let kind = self.mbx_front_kind(handle);
                    let val = if method_name == "get" {
                        self.mbx_dequeue(handle)
                    } else {
                        self.mailboxes.get(&handle).and_then(|q| q.front().cloned())
                    };
                    if val.is_none() {
                        // A blocking get/peek reached the SYNCHRONOUS
                        // dispatcher with the box empty: this context cannot
                        // suspend, so the call returns without a value —
                        // silently wrong. The suspend-aware inliner should
                        // have caught the call chain; warn loudly (once) so
                        // the gap is visible instead of reading as data
                        // corruption.
                        static WARNED: std::sync::atomic::AtomicBool =
                            std::sync::atomic::AtomicBool::new(false);
                        if !WARNED.swap(true, std::sync::atomic::Ordering::Relaxed) {
                            eprintln!(
                                "[xezim][warning] blocking mailbox {}() on an EMPTY mailbox reached a synchronous \
                                 context that cannot suspend (t={}); the call returns without a value. \
                                 This usually means a blocking call chain was not inlined — please report.",
                                method_name, self.time
                            );
                        }
                    }
                    if let (Some(v), Some(arg)) = (&val, args.first()) {
                        self.mbx_assign_delivered(arg, v, method_name == "get", &kind);
                    } else if method_name == "get"
                        && let Some(v) = &val
                    {
                        self.discard_mailbox_pattern(v);
                    }
                    // A consuming `get` frees a slot — admit a parked producer.
                    if method_name == "get" {
                        self.admit_mailbox_put_waiter(handle);
                    }
                    return Value::zero(32);
                }
                "try_put" => {
                    if let Some(arg) = args.first() {
                        // §15.4.1: a bounded mailbox that is full rejects try_put
                        // (returns 0). A full box has no parked get-waiter (those
                        // park only on empty), so len>=bound is the whole test.
                        let bound = self.mailbox_bound.get(&handle).copied().unwrap_or(0);
                        if bound > 0 {
                            let len = self.mailboxes.get(&handle).map(|q| q.len()).unwrap_or(0);
                            if len >= bound {
                                return Value::zero(32);
                            }
                        }
                        let kind = self.mbx_msg_kind(arg);
                        let v = self.mbx_message(arg);
                        // Push-then-drain — see the blocking `put` arm.
                        self.mbx_enqueue(handle, v, kind);
                        self.drain_mailbox_get_waiters(handle);
                    }
                    return Value::from_u64(1, 32);
                }
                "try_get" | "try_peek" => {
                    // §15.4.6, §15.4.8: a message of another type stays in
                    // the box, and the call returns a negative integer.
                    if let Some(arg) = args.first()
                        && self.mbx_front_mismatch(handle, arg)
                    {
                        return Self::mbx_type_mismatch_result();
                    }
                    let kind = self.mbx_front_kind(handle);
                    let val = if method_name == "try_get" {
                        self.mbx_dequeue(handle)
                    } else {
                        self.mailboxes.get(&handle).and_then(|q| q.front().cloned())
                    };
                    if let (Some(v), Some(arg)) = (&val, args.first()) {
                        self.mbx_assign_delivered(arg, v, method_name == "try_get", &kind);
                        if method_name == "try_get" {
                            self.admit_mailbox_put_waiter(handle);
                        }
                        return Value::from_u64(1, 32);
                    } else if method_name == "try_get"
                        && let Some(v) = &val
                    {
                        self.discard_mailbox_pattern(v);
                    }
                    return Value::zero(32);
                }
                "num" => {
                    let n = self.mailboxes.get(&handle).map(|q| q.len()).unwrap_or(0);
                    return Self::int_count(n as u64);
                }
                _ => {}
            }
        }
        if self.semaphores.contains_key(&handle) {
            match method_name {
                "put" => {
                    let n = args
                        .first()
                        .map(|a| self.eval_expr(a).to_u64().unwrap_or(1))
                        .unwrap_or(1) as i64;
                    *self.semaphores.get_mut(&handle).unwrap() += n;
                    self.wake_semaphore_waiters(handle);
                    return Value::zero(32);
                }
                "get" => {
                    let n = args
                        .first()
                        .map(|a| self.eval_expr(a).to_u64().unwrap_or(1))
                        .unwrap_or(1) as i64;
                    let count = self.semaphores.get_mut(&handle).unwrap();
                    if *count >= n {
                        *count -= n;
                    }
                    return Value::zero(32);
                }
                "try_get" => {
                    let n = args
                        .first()
                        .map(|a| self.eval_expr(a).to_u64().unwrap_or(1))
                        .unwrap_or(1) as i64;
                    let count = self.semaphores.get_mut(&handle).unwrap();
                    if *count >= n {
                        *count -= n;
                        return Value::from_u64(1, 32);
                    }
                    return Value::zero(32);
                }
                _ => {}
            }
        }
        let class_name = if let Some(Some(inst)) = self.heap.get(handle) {
            inst.class_name.to_string()
        } else {
            // §8.4: calling a method through a null handle dereferences
            // null; the reference simulator reports it and aborts. This
            // ran nothing and returned 0 silently, so a test whose handle
            // was never constructed printed no trace at all. A static
            // method needs no object (§8.7) — the receiver's declared
            // class dispatches it earlier; any static method of that name
            // keeps the silent path for the shapes that still reach here.
            if !self
                .module
                .classes
                .values()
                .any(|cd| cd.static_methods.contains(method_name))
            {
                self.report_null_handle_call(method_name);
            }
            return Value::zero(32);
        };
        // LRM §8.7/§8.23: a STATIC method is resolved/stored separately from
        // instance methods and never dereferences `this`; a call through an
        // object handle (e.g. `req.get_type()`) must dispatch statically, even
        // when the object is live. Dispatch here (the common funnel) so every
        // instance-path route resolves static methods correctly.
        if self.is_static_method(&class_name, method_name) {
            if let Some(res) =
                self.exec_static_method_via_object(&class_name, method_name, args, handle)
            {
                return res;
            }
        }
        if args.len() <= 1
            && self.pending_vm_value_args.is_none()
            && !self.compiled_method_plans.is_empty()
            && compiled_methods_enabled()
        {
            if let Some(md) = self.method_defining_class(&class_name, method_name) {
                let spec_id = self.instance_spec_id(handle);
                if let Some(entry) =
                    self.vm_fast_entry_for(&md.class, method_name, &md.method, spec_id)
                {
                    match &entry.accessor {
                        FastAccessor::Getter(field) if args.is_empty() => {
                            let value = self
                                .heap
                                .get(handle)
                                .and_then(|o| o.as_ref())
                                .and_then(|inst| inst.read_prop(field.as_ref()))
                                .cloned()
                                .unwrap_or_else(|| Value::zero(1));
                            let mut result = value;
                            if result.is_real && !entry.is_class_result && !entry.is_void_result {
                                result = Self::compiled_ret_from_real(&result, entry.result_width);
                            }
                            if entry.result_width > 0 && result.width != entry.result_width {
                                result = result.resize_for_assign(entry.result_width);
                            }
                            if !entry.is_class_result && !entry.is_void_result && !result.is_real {
                                result.is_signed = entry.result_signed;
                            }
                            return result;
                        }
                        FastAccessor::Setter(field) if args.len() == 1 => {
                            let arg_val = self.eval_expr(&args[0]);
                            let fitted = {
                                let mut v = arg_val;
                                if let Some(w) = entry.coerce.first().map(|c| c.1)
                                    && w > 0
                                    && v.width != w
                                {
                                    v = v.resize_for_assign(w);
                                }
                                self.fit_class_prop(handle, field.as_ref(), &v)
                            };
                            if let Some(o) = self.heap.get_mut(handle).and_then(|o| o.as_mut()) {
                                o.write_prop(field.as_ref(), fitted);
                            }
                            return Value::zero(32);
                        }
                        _ => {}
                    }
                }
            }
        }
        self.pending_call_static_class = call_static_class;
        self.exec_method_in_class_hierarchy(handle, &class_name, method_name, args)
    }
}
