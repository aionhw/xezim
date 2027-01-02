//! Simulator type metadata.

use super::*;

/// `local_meta_owner` value for a name whose installed metadata a
/// subroutine formal wrote (see `Simulator::displace_local_meta`).
const FORMAL_META_OWNER: u32 = u32::MAX;

/// The entries a swap clears under a name before it installs a
/// declaration's (`Simulator::apply_local_meta`).
#[derive(Clone, Copy)]
enum OutgoingMeta<'a> {
    /// The installed declaration's, just captured.
    Captured(&'a LocalMeta),
    /// A formal's: every dotted key they can be under, whatever the table
    /// (`Simulator::take_formal_displaced_keys`). A key a table lacks is
    /// skipped.
    Keys(&'a HashSet<String>),
}

impl Simulator {
    /// Resolve a VarDecl's declared `DataType` to the class (or class TYPE
    /// parameter) it names — the same resolution the interpreted VarDecl
    /// exec applies before recording (§8.25 specialization via the active
    /// `type_bindings` / `current_spec`, then a typedef/alias, then the
    /// bare name).
    pub(super) fn derive_var_decl_class_name(
        &self,
        data_type: &crate::ast::types::DataType,
    ) -> Option<String> {
        if let crate::ast::types::DataType::TypeReference { name, .. } = data_type {
            // §8.25: the declared type may be a TYPE PARAMETER of the
            // enclosing parameterized class — resolve it through the active
            // specialization FIRST so the recorded type is the bound class,
            // not the literal parameter name.
            if let Some(bound) = self.resolve_type_param_binding(&name.name.name) {
                return Some(bound);
            }
            // Resolve a typedef/scoped alias (e.g.
            // `uvm_resource_types::rsrc_q_t`) to its concrete class; fall
            // back to the bare name otherwise.
            return Some(
                self.resolve_typeref_class_name(name)
                    .unwrap_or_else(|| name.name.name.clone()),
            );
        }
        None
    }

    /// Record ONLY the type metadata a VarDecl exec writes — the class type
    /// (frame overlay + `var_class_types`), `#()` type args
    /// (`var_type_args`), container kind (`var_container_types`), and the
    /// typedef/enum name (`var_typedef_types` + frame overlay). Shared by
    /// the interpreted decl path and the compiled-method entry pre-record
    /// (class-perf Step 9c) so `$cast`/`new` see the SAME type picture on
    /// both paths. `class_name` is `derive_var_decl_class_name(data_type)`;
    /// the interpreter passes its own already-derived binding.
    pub(super) fn record_var_decl_type_metadata(
        &mut self,
        data_type: &crate::ast::types::DataType,
        name: &str,
        class_name: Option<&str>,
    ) {
        // Record a class-typed local's type so a later
        // separate `name = new();` knows what to construct.
        // Covergroup-typed locals (§19.8) are recorded too:
        // get_expr_type_name consults this map, and both the
        // bare `c = new;` and `c = new();` assignment paths
        // already route a covergroup type name to
        // instantiate_covergroup — they just never saw it
        // for a procedural local.
        if let Some(cn) = class_name {
            // §8.25: `class_name` may be a resolved
            // VALUE-PARAMETERIZED specialization (e.g. `T me;`
            // where T → `base#(1)`), which is NOT a bare key in
            // `module.classes`. Accept it when its base class
            // is real, so the var's type is recorded and
            // `$cast`/`new` resolve the specialization later.
            let cn_is_class = self.module.classes.contains_key(cn)
                || self.module.covergroups.contains_key(cn)
                || (cn.contains('#')
                    && self
                        .module
                        .classes
                        .contains_key(cn.split('#').next().unwrap_or(cn)));
            if cn_is_class {
                self.record_local_class_type(name, cn);
                class_metadata!(
                    self.var_class_types,
                    insert(name.to_string(), cn.to_string())
                );
                // A typedef'd local (e.g. `table_q_t rq` where
                // `table_q_t = shared#(Foo[$])`) resolves to
                // `cn` but hides the type_args inside the
                // typedef chain. Record them so a separate
                // `rq = new()` constructs the right
                // specialization with type_bindings populated
                // (§8.25 — otherwise `T` stays unbound).
                if let crate::ast::types::DataType::TypeReference { name: tref, .. } = data_type {
                    if let Some((_, Some(ta))) = self.resolve_typeref_class_with_type_args(tref) {
                        class_metadata!(self.var_type_args, insert(name.to_string(), ta));
                    }
                }
            } else if self.resolve_type_param_binding(cn).is_some() {
                // `cn` is a class TYPE parameter (e.g. `T obj;`
                // inside a parameterized-class method). Record
                // the param name so a separate `obj = new()`
                // resolves it to the concrete class.
                //
                // `resolve_type_param_binding` covers BOTH the
                // instance path (a method's `this` instance
                // `type_bindings`) AND the static path (the
                // active specialization `current_spec`). The
                // latter matters for STATIC methods of a
                // parameterized class — e.g.
                // `callbacks#(T,CB)::get_first` declares
                // `CB cb;` with no `this`. Without the static
                // branch, `cb` was never registered, so a bare
                // `$cast(cb, ...)` assignment and any later
                // `new()` could not resolve CB, and the return
                // value came back null to the caller.
                self.record_local_class_type(name, cn);
                class_metadata!(
                    self.var_class_types,
                    insert(name.to_string(), cn.to_string())
                );
            }
        }
        // Record a parameterized local's declared `#(...)` type
        // args so a SEPARATE `name = new(...)` constructs the right
        // specialization (`resource#(T) r; r=new`).
        // A typedef'd local (e.g. `table_q_t rq` where `table_q_t =
        // shared#(Foo[$])`) has EMPTY explicit type_args but
        // the args are hidden in the typedef chain — resolve
        // them so the new() populates type_bindings (§8.25).
        // Clear a stale same-named entry when this decl has none.
        let resolved_ta =
            if let crate::ast::types::DataType::TypeReference { name: tref, .. } = data_type {
                self.resolve_typeref_class_with_type_args(tref)
                    .and_then(|(_, ta)| ta)
            } else {
                None
            };
        if let Some(ta) = self.scoped_class_type_args(data_type) {
            class_metadata!(self.var_type_args, insert(name.to_string(), ta));
        } else if let crate::ast::types::DataType::TypeReference { type_args, .. } = data_type {
            if !type_args.is_empty() {
                class_metadata!(
                    self.var_type_args,
                    insert(name.to_string(), type_args.clone())
                );
            } else if let Some(ta) = resolved_ta {
                class_metadata!(self.var_type_args, insert(name.to_string(), ta));
            } else {
                class_metadata!(self.var_type_args, remove(name));
            }
        } else {
            class_metadata!(self.var_type_args, remove(name));
        }
        // §15.3/§15.4: record a mailbox/semaphore-typed local so
        // a later separate `name = new(bound)` allocates the right
        // container. Clear any stale same-named entry from another
        // frame (var_container_types is a flat map like
        // var_class_types) when this decl isn't a container.
        match class_name.and_then(|t| self.builtin_container_kind(t)) {
            Some(k) => {
                class_metadata!(
                    self.var_container_types,
                    insert(name.to_string(), k.to_string())
                );
            }
            None => {
                class_metadata!(self.var_container_types, remove(name));
            }
        }
        // LRM §6.19.6: track typedef-typed locals so
        // `local.next()`/`.first()`/etc. find their
        // enum-member list. We extract the bare type
        // name from a TypeReference data_type. Gated on
        // `plain_class_ref != Some(false)` so this recorder
        // matches the interpreter's inline recording in
        // `exec_stmt_var_decl` byte-for-byte (a name the
        // class tables mark as a param/non-class skips it).
        if let (false, crate::ast::types::DataType::TypeReference { name: tref, .. }) =
            (self.plain_class_ref(data_type) == Some(false), data_type)
        {
            let tn = tref.name.name.clone();
            // A local declared with a class TYPE PARAMETER
            // (`T e;` in a parameterized class) isn't in the
            // flat typedef/enum tables under `T`. Resolve the
            // active specialization's binding (T -> e_t) so
            // `e.first()/.next()/.last()/.prev()/.num()/`
            // names find the CONCRETE enum-member list
            // (else they fall through to a generic 0).
            let tn = if self.module.enum_members.contains_key(&tn)
                || self.module.typedefs.contains_key(&tn)
                || self.module.typedef_types.contains_key(&tn)
            {
                tn
            } else if self.current_spec.is_some() {
                self.resolve_type_param_binding(&tn).unwrap_or_else(|| tn)
            } else {
                tn
            };
            if self.module.enum_members.contains_key(&tn)
                || self.module.typedefs.contains_key(&tn)
                || self.module.typedef_types.contains_key(&tn)
            {
                class_metadata!(self.var_typedef_types, insert(name.to_string(), tn.clone()));
                // Record the frame-scoped typedef too so a
                // method-local enum type is resolvable without
                // the flat `var_class_types`/`var_typedef_types`
                // collision across unrelated frames (a same-
                // named formal `VISITOR v` in another method
                // must not shadow this `uvm_verbosity v;`
                // local). `local_typedef_type_of` reads the
                // innermost active frame. §6.19.6.
                self.record_local_typedef_type(name, &tn);
            }
        }
    }

    /// Innermost-first overlay lookup for a frame-local's class type.
    /// When inside a class method (`method_local_base` is populated), only
    /// scans frames belonging to THIS method so a caller's same-named local
    /// does not shadow an instance property of `this`.
    pub(super) fn local_class_type_of(&self, name: &str) -> Option<String> {
        let frames = if let Some(&base) = self.method_local_base.last() {
            self.local_type_stack.get(base..).unwrap_or(&[])
        } else {
            &self.local_type_stack[..]
        };
        frames.iter().rev().find_map(|(c, _)| c.get(name).cloned())
    }

    /// Innermost-first overlay lookup for a frame-local's declared
    /// typedef/enum type. Mirrors `local_class_type_of` for the typedef
    /// flavor. Kept frame-scoped so an unrelated method's same-named
    /// formal/local never shadows the currently executing method's own
    /// declaration (`local_typedef_type_of` starts from the top of
    /// `local_type_stack`, which holds only the ACTIVE call frames).
    pub(super) fn local_typedef_type_of(&self, name: &str) -> Option<String> {
        self.local_typedef_type_of_ref(name).map(str::to_string)
    }

    /// Borrowed variant of [`Self::local_typedef_type_of`] avoiding allocation on hot paths.
    pub(super) fn local_typedef_type_of_ref(&self, name: &str) -> Option<&str> {
        let frames = if let Some(&base) = self.method_local_base.last() {
            self.local_type_stack.get(base..).unwrap_or(&[])
        } else {
            &self.local_type_stack[..]
        };
        frames
            .iter()
            .rev()
            .find_map(|(_, t)| t.get(name).map(String::as_str))
    }

    /// The typedef `name` has in the innermost active frame that declares
    /// it, None when that frame gives it none (a class-handle formal). Unlike
    /// `local_typedef_type_of`, a callee's formal hides a caller's same-named
    /// enum local.
    pub(super) fn declaring_frame_typedef_of(&self, name: &str) -> Option<String> {
        let base = self.method_local_base.last().copied().unwrap_or(0);
        let top = self.local_stack.len().min(self.local_type_stack.len());
        (base..top)
            .rev()
            .find(|&i| {
                self.local_stack[i].contains_key(name)
                    || self.local_type_stack[i].1.contains_key(name)
            })
            .and_then(|i| self.local_type_stack[i].1.get(name).cloned())
    }

    /// The name-keyed metadata registered for local `name` now. Only a
    /// struct-typed local has `name.member` entries. The first capture of a
    /// declaration scans the tables for them; a later one (`known`, the same
    /// declaration's last capture) reads just the keys that one found, so a
    /// swap costs the local's own entries, not the size of the tables (#943).
    /// Every capture that scans is counted in `local_meta_scans`.
    fn capture_local_meta(&mut self, name: &str, known: Option<&LocalMeta>) -> LocalMeta {
        let members = self.module.struct_members.contains_key(name)
            || self.module.packed_struct_fields.contains_key(name);
        let known = known.filter(|k| k.members == members);
        if members && known.is_none() {
            self.local_meta_scans += 1;
        }
        let m = &self.module;
        let pfx = format!("{name}.");
        fn pick_name_map<V: Clone, W>(
            map: &xezim_core::shared_names::SharedNameMap<V>,
            name: &str,
            pfx: &str,
            members: bool,
            known: Option<&[(String, W)]>,
        ) -> Vec<(String, V)> {
            let bare = map.get(name).map(|v| (name.to_string(), v.clone()));
            match known {
                _ if !members => bare.into_iter().collect(),
                Some(keys) => {
                    bare.into_iter()
                        .chain(keys.iter().filter(|(k, _)| k != name).filter_map(|(k, _)| {
                            map.get(k.as_str()).map(|v| (k.clone(), v.clone()))
                        }))
                        .collect()
                }
                None => (map.iter())
                    .filter(|(k, _)| *k == name || k.starts_with(pfx))
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect(),
            }
        }
        fn pick_shared<T: Clone, W>(
            map: &xezim_core::shared_names::SharedSliceMap<T>,
            name: &str,
            pfx: &str,
            members: bool,
            known: Option<&[(String, W)]>,
        ) -> Vec<(String, Vec<T>)> {
            let bare = map.get(name).map(|v| (name.to_string(), v.to_vec()));
            match known {
                _ if !members => bare.into_iter().collect(),
                Some(keys) => bare
                    .into_iter()
                    .chain(keys.iter().filter(|(k, _)| k != name).filter_map(|(k, _)| {
                        map.get(k.as_str()).map(|v| (k.clone(), v.to_vec()))
                    }))
                    .collect(),
                None => map
                    .iter()
                    .filter(|(k, _)| *k == name || k.starts_with(pfx))
                    .map(|(k, v)| (k.clone(), v.to_vec()))
                    .collect(),
            }
        }
        LocalMeta {
            members,
            typedef: self.var_typedef_types.get(name).cloned(),
            class: self.var_class_types.get(name).cloned(),
            container: self.var_container_types.get(name).cloned(),
            type_args: self.var_type_args.get(name).cloned(),
            decl_types: if members && known.is_none() {
                m.var_decl_types
                    .get_key_value(name)
                    .into_iter()
                    .chain(m.var_decl_types.with_prefix(&pfx))
                    .map(|(key, ty)| (key.clone(), ty.clone()))
                    .collect()
            } else {
                pick_name_map(
                    m.var_decl_types.as_map(),
                    name,
                    &pfx,
                    members,
                    known.map(|k| &k.decl_types[..]),
                )
            },
            struct_members: pick_shared(
                &m.struct_members,
                name,
                &pfx,
                members,
                known.map(|k| &k.struct_members[..]),
            ),
            packed_fields: pick_shared(
                &m.packed_struct_fields,
                name,
                &pfx,
                members,
                known.map(|k| &k.packed_fields[..]),
            ),
            elem_widths: {
                let map = &m.packed_signal_elem_widths;
                let bare = map.get(name).map(|v| (name.to_string(), *v));
                match known.map(|k| &k.elem_widths[..]) {
                    _ if !members => bare.into_iter().collect(),
                    Some(keys) => bare
                        .into_iter()
                        .chain(keys.iter().filter(|(k, _)| k != name).filter_map(|(k, _)| {
                            map.get(k.as_str()).map(|v| (k.clone(), *v))
                        }))
                        .collect(),
                    None => map
                        .iter()
                        .filter(|(k, _)| *k == name || k.starts_with(&pfx))
                        .map(|(k, v)| (k.clone(), *v))
                        .collect(),
                }
            },
            full_dims: pick_shared(
                &m.packed_full_dims,
                name,
                &pfx,
                members,
                known.map(|k| &k.full_dims[..]),
            ),
            width: self.width_get(name),
            signed: self.signed_signals.contains(name),
            real: self.real_signals.contains(name),
            string: self.string_signals.contains(name),
        }
    }

    /// Make `meta` the name-keyed metadata of local `name` again, replacing
    /// `out`, the installed entries.
    fn apply_local_meta(&mut self, name: &str, meta: &LocalMeta, out: OutgoingMeta<'_>) {
        macro_rules! restore {
            ($($field:ident).+, $value:expr) => {
                if let Some(value) = $value {
                    class_metadata!(self.$($field).+, insert(name.to_owned(), value.clone()));
                } else {
                    class_metadata!(self.$($field).+, remove(name));
                }
            };
        }
        macro_rules! flag {
            ($field:ident, $on:expr) => {
                if $on {
                    class_metadata!(self.$field, insert(name.to_owned()));
                } else {
                    class_metadata!(self.$field, remove(name));
                }
            };
        }
        restore!(var_typedef_types, &meta.typedef);
        restore!(var_class_types, &meta.class);
        restore!(var_container_types, &meta.container);
        restore!(var_type_args, &meta.type_args);
        if let Some(w) = meta.width {
            self.widths.insert(name.to_owned(), w);
        } else {
            self.widths.remove(name);
        }
        flag!(signed_signals, meta.signed);
        flag!(real_signals, meta.real);
        flag!(string_signals, meta.string);

        // Clear the outgoing shape, then install the saved shape.
        macro_rules! replace_members {
            ($field:ident, $old:ident, $new:expr, $insert:ident) => {
                class_metadata!(self.module.$field, remove(name));
                match out {
                    OutgoingMeta::Captured(out) => {
                        for (key, _) in &out.$old {
                            class_metadata!(self.module.$field, remove(key.as_str()));
                        }
                    }
                    OutgoingMeta::Keys(keys) => {
                        for key in keys {
                            class_metadata!(self.module.$field, remove(key.as_str()));
                        }
                    }
                }
                for (key, value) in $new {
                    class_metadata!(self.module.$field, $insert(key.clone(), value.clone()));
                }
            };
        }
        replace_members!(var_decl_types, decl_types, &meta.decl_types, insert_shared);
        replace_members!(struct_members, struct_members, &meta.struct_members, insert);
        replace_members!(
            packed_struct_fields,
            packed_fields,
            &meta.packed_fields,
            insert
        );
        replace_members!(
            packed_signal_elem_widths,
            elem_widths,
            &meta.elem_widths,
            insert
        );
        replace_members!(packed_full_dims, full_dims, &meta.full_dims, insert);
    }

    /// Capture the installed metadata of `name`, which declaration `origin`
    /// registered, into `local_meta_cache` and return a copy of it.
    fn save_installed_meta(&mut self, name: &str, origin: u32) -> LocalMeta {
        let list = self.local_meta_cache.entry(name.to_string()).or_default();
        let at = list.iter().position(|(o, _)| *o == origin);
        let known = at.map(|i| std::mem::take(&mut list[i].1));
        let meta = self.capture_local_meta(name, known.as_ref());
        let list = self
            .local_meta_cache
            .get_mut(name)
            .expect("entry made above");
        match at {
            Some(i) => list[i].1 = meta.clone(),
            None => list.push((origin, meta.clone())),
        }
        meta
    }

    /// A frame-local `name` declared by `stmt` is being declared in the
    /// current frame: record the claim in the running process's context, and
    /// when another declaration's metadata is installed under the name, save
    /// it before this one registers its own. Frames running the same
    /// declaration share the installed entries.
    pub(super) fn claim_local_meta(&mut self, name: &str, stmt: &Statement) {
        let Some(&g) = self.local_gen_stack.last() else {
            return;
        };
        let origin = MetaOrigin {
            span: (stmt.span.start as usize, stmt.span.end as usize),
            class: self.class_context_stack.last().cloned().flatten(),
            spec: self.current_spec.clone(),
        };
        let id = match self.local_meta_origin_ids.get(&origin) {
            Some(&id) => id,
            None => {
                let id = self.local_meta_origins.len() as u32;
                self.local_meta_origins.push(origin.clone());
                self.local_meta_origin_ids.insert(origin, id);
                id
            }
        };
        // The frame's claims are the tail of the list (deeper frames popped
        // theirs). A declaration run again (a loop body) moves its claim to
        // the end, so the list stays bounded by the frame's declarations and
        // the one executed last wins.
        let tail = self
            .local_meta_claims
            .iter()
            .rposition(|c| c.frame != g)
            .map_or(0, |i| i + 1);
        let again = self.local_meta_claims[tail..]
            .iter()
            .position(|c| c.name == name && c.origin == id);
        match again {
            Some(i) if tail + i + 1 == self.local_meta_claims.len() => {}
            Some(i) => {
                let c = self.local_meta_claims.remove(tail + i);
                self.local_meta_claims.push(c);
            }
            None => self.local_meta_claims.push(MetaClaim {
                frame: g,
                name: name.to_string(),
                origin: id,
            }),
        }
        match self.local_meta_owner.get(name).copied() {
            Some(o) if o == id => {}
            // A formal's registration displaced the last local: what is
            // installed is no local's, so there is nothing to save.
            Some(FORMAL_META_OWNER) => {
                self.local_meta_owner.insert(name.to_string(), id);
            }
            Some(o) => {
                self.save_installed_meta(name, o);
                self.local_meta_owner.insert(name.to_string(), id);
            }
            None => {
                self.local_meta_owner.insert(name.to_string(), id);
            }
        }
    }

    /// A subroutine formal `name` is about to register (or restore) its own
    /// type metadata under the name, in the tables every process shares.
    /// When a frame-local declaration's metadata is installed there, cache
    /// it first and mark the name as displaced by a formal, so the process
    /// that owns the local installs it again when it resumes
    /// (`reapply_local_meta`). Without this, a task parked with a formal `t`
    /// (`get_next_item(output REQ t)`) left its class type on another
    /// process's `txn_t t;` local: that local still counted as installed and
    /// read as the class (§6.21, §13.3).
    pub(super) fn displace_local_meta(&mut self, name: &str) {
        if self.local_meta_owner.is_empty() {
            return;
        }
        match self.local_meta_owner.get(name).copied() {
            None | Some(FORMAL_META_OWNER) => {}
            Some(o) => {
                self.save_installed_meta(name, o);
                self.local_meta_owner
                    .insert(name.to_string(), FORMAL_META_OWNER);
            }
        }
    }

    /// A formal is writing the dotted key `key` under `name`. When the name's
    /// local is displaced, record it: the swap that installs the local again
    /// clears it without scanning the tables (`take_formal_displaced_keys`).
    pub(super) fn note_formal_meta_key(&mut self, name: &str, key: &str) {
        if self.local_meta_owner.get(name) != Some(&FORMAL_META_OWNER) {
            return;
        }
        let keys = self.formal_meta_keys.entry(name.to_string()).or_default();
        if !keys.contains(key) {
            keys.insert(key.to_string());
        }
    }

    /// Every key a formal-displaced `name` can hold besides the bare name, in
    /// any table: those of the name's declarations the cache knows, which
    /// their first capture found by scanning, and those formals wrote since a
    /// local was displaced (`formal_meta_keys`, taken). Only the keys are
    /// read, once each.
    fn take_formal_displaced_keys(&mut self, name: &str) -> HashSet<String> {
        let mut keys = self.formal_meta_keys.remove(name).unwrap_or_default();
        // No struct is installed: only the bare name holds entries.
        if !self.module.struct_members.contains_key(name)
            && !self.module.packed_struct_fields.contains_key(name)
        {
            keys.clear();
            return keys;
        }
        for (_, meta) in self.local_meta_cache.get(name).into_iter().flatten() {
            let cached = (meta.decl_types.iter().map(|(k, _)| k))
                .chain(meta.struct_members.iter().map(|(k, _)| k))
                .chain(meta.packed_fields.iter().map(|(k, _)| k))
                .chain(meta.elem_widths.iter().map(|(k, _)| k))
                .chain(meta.full_dims.iter().map(|(k, _)| k));
            for key in cached {
                if key != name && !keys.contains(key) {
                    keys.insert(key.clone());
                }
            }
        }
        keys
    }

    /// The running process's frames may hold locals whose metadata another
    /// process's declaration displaced since: install them again, a later
    /// claim of a name (an inner frame's, or the declaration executed last in
    /// a frame) winning over an earlier one. Only contested names (those with
    /// a `local_meta_cache` entry) are looked at, and a swap moves just the
    /// name's own entries, so the work is bounded by the process's claims of
    /// contested names, whatever the size of the tables (#943).
    pub(super) fn reapply_local_meta(&mut self) {
        if self.local_meta_cache.is_empty() || self.local_meta_claims.is_empty() {
            return;
        }
        self.local_meta_reapplies += 1;
        let claims = std::mem::take(&mut self.local_meta_claims);
        // The names a later claim decided.
        let mut decided: HashSet<&str> = HashSet::default();
        for c in claims.iter().rev() {
            if !self.local_meta_cache.contains_key(&c.name) || !decided.insert(&c.name) {
                continue;
            }
            self.install_local_meta(&c.name, c.origin);
        }
        self.local_meta_claims = claims;
    }

    /// Install the cached metadata of declaration `origin` under `name`,
    /// saving the installed declaration's first.
    fn install_local_meta(&mut self, name: &str, origin: u32) {
        let Some(cur) = self.local_meta_owner.get(name).copied() else {
            return;
        };
        if cur == origin {
            return;
        }
        let Some(at) = (self.local_meta_cache.get(name))
            .and_then(|l| l.iter().position(|(o, _)| *o == origin))
        else {
            return;
        };
        // A formal's entries are installed (see `displace_local_meta`): they
        // belong to the formal's call, which restores its own on return, so
        // they are only cleared here, not captured or cached. Clear just the
        // keys they can be under (`take_formal_displaced_keys`), not the
        // tables' `name.*`: a struct formal named like its caller's local
        // (UVM's `format_row(row)`, §13.5) made every return scan the whole
        // design.
        let (keys, captured);
        let out = if cur == FORMAL_META_OWNER {
            keys = self.take_formal_displaced_keys(name);
            OutgoingMeta::Keys(&keys)
        } else {
            captured = self.save_installed_meta(name, cur);
            OutgoingMeta::Captured(&captured)
        };
        let list = self.local_meta_cache.get_mut(name).expect("checked above");
        let meta = std::mem::take(&mut list[at].1);
        self.apply_local_meta(name, &meta, out);
        let list = self.local_meta_cache.get_mut(name).expect("checked above");
        list[at].1 = meta;
        if let Some(o) = self.local_meta_owner.get_mut(name) {
            *o = origin;
        }
        self.local_meta_swaps += 1;
    }

    /// Frame generation `g` is gone: drop its claims (and any of a frame
    /// above it). True when one was of a contested name: the process's
    /// remaining claims may need their own declaration's metadata back.
    /// Re-checking after every other pop rescanned every live frame per
    /// call, so a displaced outer local made each later call pay for the
    /// whole stack (#833).
    fn release_local_meta(&mut self, g: u64) -> bool {
        let mut restorable = false;
        while let Some(c) = self.local_meta_claims.last() {
            if c.frame < g {
                break;
            }
            restorable = restorable || self.local_meta_cache.contains_key(&c.name);
            self.local_meta_claims.pop();
        }
        restorable
    }

    /// Push a local frame, keeping the type overlay in lockstep.
    /// Monotonic frame-generation source for `local_gen_stack`. Each pushed
    /// frame slot gets a distinct generation so separate activations that
    /// reuse a slot index remain distinguishable (regression 3627).
    pub(super) fn next_frame_gen(&mut self) -> u64 {
        self.frame_gen += 1;
        self.frame_gen
    }

    /// Run a `StmtFallback` that names register-backed locals: they are
    /// bound in a fresh interpreter frame for the statement's duration and
    /// copied back to their registers afterwards (see `FbLocal`). A fresh
    /// frame, not the caller's: a compiled block has no interpreter frame of
    /// its own, and one that runs nested (a comb entry settling inside a
    /// task) must not see — or write — the task's locals.
    #[inline(never)]
    pub(super) fn fb_exec_stmt_with_locals(
        &mut self,
        locals: &[super::bytecode::FbLocal],
        s: &Statement,
    ) {
        let at = self.fb_frame_push(locals);
        self.exec_statement(s);
        self.fb_frame_pop(locals, at);
    }

    /// `fb_exec_stmt_with_locals` for an `EvalExprFallback`.
    #[inline(never)]
    pub(super) fn fb_eval_expr_with_locals(
        &mut self,
        locals: &[super::bytecode::FbLocal],
        e: &Expression,
        ctxw: u32,
    ) -> Value {
        let at = self.fb_frame_push(locals);
        let v = self.eval_expr_ctx(e, ctxw);
        self.fb_frame_pop(locals, at);
        v
    }

    /// Bind each carried local to its register's value, retyped to the
    /// declaration (the register may hold an unstamped flag), in a new
    /// frame. The interpreter also types a local BY NAME — `widths` fits a
    /// write, `signed_signals`/`real_signals` stamp it, `string_signals`
    /// makes it text for `%p` and concatenation — registrations an
    /// interpreted declaration makes and a compiled one never did; they are
    /// set for the statement's duration and restored after it. Returns the
    /// frame depth and the mark of the saved registrations.
    pub(super) fn fb_frame_push(
        &mut self,
        locals: &[super::bytecode::FbLocal],
    ) -> (usize, usize, usize) {
        use super::bytecode::LocalKind;
        let depth = self.local_stack.len();
        let mark = self.fb_meta_saves.len();
        let geom_mark = self.fb_geom_saves.len();

        // A compiled method's output / ref formal lives in its register; the
        // carried frame is its only copy for the statement's duration, so the
        // call's ref redirection of the name is set aside until it ends (the
        // method epilogue writes the register back as usual).
        let mut unbound = Vec::new();
        for l in locals.iter().filter(|l| l.via_binding) {
            let name = l.name.as_ref();
            let binding = self
                .ref_binding_stack
                .last_mut()
                .and_then(|m| m.remove(name));
            let alias = self.ref_alias_stack.last_mut().and_then(|m| m.remove(name));
            if binding.is_some() || alias.is_some() {
                unbound.push((name.to_string(), binding, alias));
            }
        }
        self.fb_unbound_refs.push(unbound);
        let mut f = self.take_pooled_frame();
        for l in locals {
            let v = Self::fb_fit(self.vm_regs[l.reg as usize].clone(), l.kind);
            f.insert(l.name.to_string(), v);
            let name = l.name.as_ref();
            let cur = (
                self.width_get(name),
                self.signed_signals.contains(name),
                self.real_signals.contains(name),
                self.string_signals.contains(name),
            );
            let want = match l.kind {
                LocalKind::Int { width, signed, .. } => (Some(width), signed, false, false),
                LocalKind::Real => (Some(64), false, true, false),
                // Text is exempt from width fitting; leave `widths` alone.
                LocalKind::Str => (cur.0, false, false, true),
                LocalKind::Handle => cur,
            };
            if cur != want {
                self.fb_meta_saves
                    .push((name.to_string(), cur.0, cur.1, cur.2, cur.3));
                self.fb_meta_apply(name, want);
            }
            // §23.9/#916: a register-bound local is a plain vector, real or
            // string (`local_kind_of` binds nothing else), so any geometry
            // registered under its bare name — `packed_full_dims` and the
            // element width of an interpreted subroutine's packed-of-packed
            // `v`, a struct layout, a typedef'd declared type — belongs to
            // ANOTHER declaration of the name (that subroutine may be the
            // caller, still live). The interpreter would slice this local by
            // it (`v[col*8 +: 8] = …` on a `logic [63:0] v` became a one-byte
            // element write), so it is set aside for the statement's duration.
            if !matches!(l.kind, LocalKind::Handle) {
                self.fb_strip_geometry(name);
            }
        }
        self.fb_frame_depths.push(depth);
        // §6.11.1: each write to a 2-state carried local drops X/Z then and
        // there (`lvalue_is_two_state_local`), not only at the copy-back: a
        // loop run as one fallback (`foreach (m[i]) s += m[i];`) otherwise
        // carried `s = x` into every later trip.
        self.fb_two_state_marks.push(self.fb_two_state_names.len());
        for l in locals {
            if let LocalKind::Int {
                two_state: true, ..
            } = l.kind
            {
                self.fb_two_state_names.push(l.name.clone());
            }
        }
        self.push_local_frame(f);
        for l in locals {
            if let Some(class) = &l.class {
                self.record_local_class_type(&l.name, class);
            }
        }
        (depth, mark, geom_mark)
    }

    /// Take the bare-name geometry of carried local `name` out of the type
    /// tables for a fallback's duration (see `fb_frame_push`); the common
    /// case — nothing registered — costs the lookups only.
    fn fb_strip_geometry(&mut self, name: &str) {
        let m = &self.module;
        let non_plain = m
            .var_decl_types
            .get(name)
            .is_some_and(|dt| !Self::decl_type_is_plain(dt));
        if !non_plain
            && !m.packed_full_dims.contains_key(name)
            && !m.packed_signal_elem_widths.contains_key(name)
            && !m.packed_struct_fields.contains_key(name)
        {
            return;
        }
        let meta = self.take_formal_metadata(name);
        self.fb_geom_saves.push(meta);
    }

    pub(super) fn fb_meta_apply(&mut self, name: &str, m: (Option<u32>, bool, bool, bool)) {
        match m.0 {
            Some(w) => {
                self.widths.insert(name.to_string(), w);
            }
            None => {
                self.widths.remove(name);
            }
        }
        if m.1 {
            class_metadata!(self.signed_signals, insert(name.to_string()));
        } else {
            class_metadata!(self.signed_signals, remove(name));
        }
        if m.2 {
            class_metadata!(self.real_signals, insert(name.to_string()));
        } else {
            class_metadata!(self.real_signals, remove(name));
        }
        if m.3 {
            class_metadata!(self.string_signals, insert(name.to_string()));
        } else {
            class_metadata!(self.string_signals, remove(name));
        }
    }

    /// Pop the frame `fb_frame_push` made and copy each local back to its
    /// register, fitted to its declaration as a compiled assignment would.
    pub(super) fn fb_frame_pop(
        &mut self,
        locals: &[super::bytecode::FbLocal],
        at: (usize, usize, usize),
    ) {
        let (depth, mark, geom_mark) = at;
        self.fb_frame_depths.pop();
        if let Some(m) = self.fb_two_state_marks.pop() {
            self.fb_two_state_names.truncate(m);
        }
        while self.fb_geom_saves.len() > geom_mark {
            if let Some(meta) = self.fb_geom_saves.pop() {
                self.restore_formal_metadata(meta);
            }
        }
        while self.fb_meta_saves.len() > mark {
            if let Some((name, w, sg, re, st)) = self.fb_meta_saves.pop() {
                self.fb_meta_apply(&name, (w, sg, re, st));
            }
        }
        // The statement ran to completion (no fallback that carries locals
        // can suspend, return or disable an outer scope), so exactly our
        // frame is on top; anything else is dropped rather than misread.
        while self.local_stack.len() > depth + 1 {
            self.pop_local_frame();
        }
        if self.local_stack.len() != depth + 1 {
            return;
        }
        if let Some(mut f) = self.pop_local_frame_take() {
            for l in locals {
                if let Some(v) = f.remove(l.name.as_ref()) {
                    let v = Self::fb_fit(v, l.kind);
                    let slot = &mut self.vm_regs[l.reg as usize];
                    if *slot != v {
                        *slot = v;
                    }
                }
            }
            if self.frame_pool.len() < 64 {
                f.clear();
                self.frame_pool.push(f);
            }
        }
        for (name, binding, alias) in self.fb_unbound_refs.pop().unwrap_or_default() {
            if let (Some(b), Some(m)) = (binding, self.ref_binding_stack.last_mut()) {
                m.insert(name.clone(), b);
            }
            if let (Some(a), Some(m)) = (alias, self.ref_alias_stack.last_mut()) {
                m.insert(name, a);
            }
        }
    }

    /// A value as the declared local holds it: integral at its width and
    /// signedness, a real as a real (§6.12, §10.7).
    pub(super) fn fb_fit(v: Value, kind: super::bytecode::LocalKind) -> Value {
        use super::bytecode::LocalKind;
        match kind {
            LocalKind::Int {
                width,
                signed,
                two_state,
            } => {
                let mut v = if v.is_real {
                    Self::real_to_int(v.to_f64(), width.max(1))
                } else if v.width != width || v.is_fill {
                    v.resize_for_assign(width)
                } else {
                    v
                };
                if two_state && v.has_xz() {
                    v = v.to_two_state();
                }
                v.is_signed = signed;
                v
            }
            LocalKind::Real => {
                if v.is_real {
                    v
                } else {
                    Value::from_f64(v.to_f64())
                }
            }
            LocalKind::Str => v,
            LocalKind::Handle => v,
        }
    }

    pub(super) fn push_local_frame(&mut self, f: HashMap<String, Value>) {
        let types = self.take_pooled_types();
        self.push_local_frame_typed(f, types);
    }

    /// §12.7.1: a variable declared in a `for` header has the header's data
    /// type. Returns its initial value, fitted to the declared width and
    /// carrying the declared signedness rather than the initializer's
    /// (§6.11.1), so `for (bit [3:0] i = 2; i > -1; i--)` compares unsigned
    /// and never runs (§11.8.1). Registers the width and signedness by name,
    /// as a block declaration does: the frame-write path fits every later
    /// write to the variable, the step included, from them. Both the
    /// synchronous `for` and the lowering for a body that blocks declare
    /// through here.
    pub(super) fn declare_for_init_var(
        &mut self,
        data_type: &DataType,
        name: &str,
        e: &Expression,
    ) -> Value {
        // §6.19.5: the variable has its type before its initializer runs
        // (`for (e_t s = s.first(); ...)`), in this frame only.
        if let DataType::TypeReference { name: tref, .. } = data_type {
            let tn = if tref.has_scope() {
                tref.qualified()
            } else {
                tref.name.name.clone()
            };
            if self.module.enum_members.contains_key(&tn)
                || self.module.typedef_types.contains_key(&tn)
            {
                self.record_local_typedef_type(name, &tn);
            } else if self.module.enum_members.contains_key(&tref.name.name)
                || self.module.typedef_types.contains_key(&tref.name.name)
            {
                self.record_local_typedef_type(name, &tref.name.name);
            }
        }
        let v = self.eval_expr(e);
        let w = super::elaborate::resolve_type_width(
            data_type,
            Some(&self.module.parameters),
            Some(&self.module.typedefs),
        );
        self.widths.insert(name.to_string(), w);
        let mut v = v.resize(w);
        // §6.11.2: a 2-state variable takes an x or z bit as 0.
        if v.has_xz()
            && super::elaborate::is_type_two_state_resolved(data_type, &self.module.typedef_types)
        {
            v = v.to_two_state();
        }
        v.is_signed = self.type_is_signed_concrete(data_type);
        if v.is_signed {
            class_metadata!(self.signed_signals, insert(name.to_string()));
        } else {
            class_metadata!(self.signed_signals, remove(name));
        }
        v
    }

    /// The frame a loop pushes for its loop variables in a process that has
    /// no call frame (see `loop_frame_gens`).
    pub(super) fn push_loop_frame(&mut self) {
        self.push_local_frame(HashMap::default());
        if let Some(&g) = self.local_gen_stack.last() {
            self.loop_frame_gens.insert(g);
        }
    }

    pub(super) fn pop_loop_frame(&mut self) {
        self.sync_parent_frames_to_fork_children();
        if let Some(g) = self.local_gen_stack.last() {
            // §9.3.2: a surviving fork child still owns its capture frame.
            // Keep that generation classified as a process frame after the
            // parent leaves the loop; task/call-frame lifetime rules differ.
            let inherited = self.fork_baselines.keys().any(|pid| {
                self.process_contexts
                    .get(pid)
                    .is_some_and(|ctx| ctx.local_gen_stack.contains(g))
            });
            if !inherited {
                self.loop_frame_gens.remove(g);
            }
        }
        self.pop_local_frame();
    }

    /// §6.21: is a declaration executed here a local of an `initial` /
    /// `always` / `final` block — no call frame, only loop-variable frames?
    pub(super) fn in_process_block_scope(&self) -> bool {
        // A call frame is far more common than a loop frame: test the
        // innermost frame first, and skip the lookups when no loop frame is
        // open at all.
        match self.local_gen_stack.last() {
            None => true,
            Some(_) if self.loop_frame_gens.is_empty() => false,
            Some(g) => {
                self.loop_frame_gens.contains(g)
                    && self
                        .local_gen_stack
                        .iter()
                        .all(|g| self.loop_frame_gens.contains(g))
            }
        }
    }

    /// Push a local frame together with its type overlay (the declared
    /// class / typedef names of its variables, see `local_type_stack`). A
    /// subroutine collects its formals' types while binding them and hands
    /// them over here: recording them with `record_local_*` before the push
    /// wrote them into the CALLER's overlay instead.
    pub(super) fn push_local_frame_typed(
        &mut self,
        f: HashMap<String, Value>,
        types: (HashMap<String, String>, HashMap<String, String>),
    ) {
        if self.name_stats_on {
            self.name_stats[2].set(self.name_stats[2].get() + 1);
        }
        self.local_stack.push(LocalFrame::from_map(f));
        let fgen = self.next_frame_gen();
        self.local_gen_stack.push(fgen);
        self.local_type_stack.push(types);
    }

    /// An empty type-overlay pair from the pool (capacity retained) or a
    /// fresh one.
    pub(super) fn take_pooled_types(
        &mut self,
    ) -> (HashMap<String, String>, HashMap<String, String>) {
        self.local_type_pool.pop().unwrap_or_default()
    }

    /// The type bound to the class type parameter `dt` names under the
    /// current specialization, or `None` when `dt` names no type parameter.
    pub(super) fn formal_type_param_binding(&self, dt: &DataType) -> Option<String> {
        let DataType::TypeReference { name: tn, .. } = dt else {
            return None;
        };
        let type_name = &tn.name.name;
        if self.module.classes.contains_key(type_name)
            || self.module.enum_members.contains_key(type_name)
            || self.module.typedefs.contains_key(type_name)
        {
            return None;
        }
        self.resolve_type_param_binding(type_name)
    }

    /// Return a popped `local_type_stack` pair to the pool: only lookups ever
    /// read these maps, so a cleared map with retained capacity is as good as
    /// a fresh one.
    pub(super) fn recycle_local_types(
        &mut self,
        pair: Option<(HashMap<String, String>, HashMap<String, String>)>,
    ) {
        if let Some(mut pair) = pair {
            // A pair that never allocated is free to drop and to rebuild.
            let (c0, c1) = (pair.0.capacity(), pair.1.capacity());
            if (c0 | c1) != 0 && self.local_type_pool.len() < 64 && c0 <= 16 && c1 <= 16 {
                if !pair.0.is_empty() {
                    pair.0.clear();
                }
                if !pair.1.is_empty() {
                    pair.1.clear();
                }
                self.local_type_pool.push(pair);
            }
        }
    }

    /// Pop a local frame, keeping the type overlay in lockstep. The frame
    /// map is recycled into `frame_pool` (capacity kept, contents cleared);
    /// use `pop_local_frame_take` when the caller needs the contents.
    pub(super) fn pop_local_frame(&mut self) {
        let pair = self.local_type_stack.pop();
        self.recycle_local_types(pair);
        if let Some(g) = self.local_gen_stack.pop() {
            if !self.local_meta_claims.is_empty() && self.release_local_meta(g) {
                self.reapply_local_meta();
            }
            if self.task_string_formals.last().is_some_and(|e| e.fgen == g) {
                self.task_string_formals.pop();
            }
        }
        if let Some(f) = self.local_stack.pop() {
            if self.frame_pool.len() < 64 {
                if let Some(m) = f.try_unwrap_or_clear() {
                    self.frame_pool.push(m);
                }
            }
        }
    }

    /// Pop a local frame and hand the map to the caller (writeback reads).
    pub(super) fn pop_local_frame_take(&mut self) -> Option<HashMap<String, Value>> {
        let pair = self.local_type_stack.pop();
        self.recycle_local_types(pair);
        if let Some(g) = self.local_gen_stack.pop() {
            if !self.local_meta_claims.is_empty() && self.release_local_meta(g) {
                self.reapply_local_meta();
            }
            if self.task_string_formals.last().is_some_and(|e| e.fgen == g) {
                self.task_string_formals.pop();
            }
        }
        self.local_stack.pop().map(LocalFrame::into_map)
    }

    /// Read a name from the innermost subroutine frame. Routing the frame
    /// reads through one place makes their cost measurable (XEZIM_NAME_STATS
    /// slot 4) — frames hold a mean of 1.8 entries, so whether hashing a
    /// String key is worth it at all is an empirical question.
    #[inline]
    pub(super) fn frame_get(&self, name: &str) -> Option<&Value> {
        if self.name_stats_on {
            self.name_stats[4].set(self.name_stats[4].get() + 1);
        }
        self.local_stack.last().and_then(|l| l.get(name))
    }

    /// A frame map from the pool (capacity retained) or a fresh one.
    pub(super) fn take_pooled_frame(&mut self) -> HashMap<String, Value> {
        self.frame_pool.pop().unwrap_or_default()
    }

    /// Leaf-segment index over `module.parameters` (built once).
    pub(super) fn param_leaf_index(&self) -> &HashMap<String, Vec<String>> {
        self.param_leaf_index_cell.get_or_init(|| {
            let mut idx: HashMap<String, Vec<String>> = HashMap::default();
            for name in self.module.parameters.keys() {
                let leaf = name.rsplit('.').next().unwrap_or(name.as_str());
                idx.entry(leaf.to_string()).or_default().push(name.clone());
            }
            idx
        })
    }

    /// Leaf-segment (`::`-suffix) index over `module.var_decl_types`
    /// (built once) — see `var_decl_leaf_index_cell`.
    pub(super) fn var_decl_leaf_index(&self) -> &HashMap<String, Vec<String>> {
        self.var_decl_leaf_index_cell.get_or_init(|| {
            let mut idx: HashMap<String, Vec<String>> = HashMap::default();
            for name in self.module.var_decl_types.keys() {
                let leaf = name.rsplit(':').next().unwrap_or(name.as_str());
                idx.entry(leaf.to_string()).or_default().push(name.clone());
            }
            idx
        })
    }

    /// §6.18, §8.4: the class a module-level variable declared with the type
    /// `tn` is a handle of: `tn` itself, or the class its typedefs name
    /// (`typedef P #(12) P12; P12 h;`). None for any other type, a typedef of
    /// an array of handles included.
    fn class_of_module_type(&self, tn: &str) -> Option<String> {
        if self.module.classes.contains_key(tn) {
            return Some(tn.to_string());
        }
        let mut at = tn;
        for _ in 0..16 {
            if self.module.typedef_unpacked_dims.contains_key(at) {
                return None;
            }
            let DataType::TypeReference {
                name, dimensions, ..
            } = self.module.typedef_types.get(at)?
            else {
                return None;
            };
            if !dimensions.is_empty() {
                return None;
            }
            if name.has_scope() {
                let scoped = name.qualified();
                if self.module.classes.contains_key(&scoped) {
                    return Some(scoped);
                }
            }
            at = name.name.name.as_str();
            if self.module.classes.contains_key(at) {
                return Some(at.to_string());
            }
        }
        None
    }

    pub(super) fn class_of_var(&self, vname: &str) -> Option<String> {
        // Frame-local overlay first (see local_type_stack): the innermost
        // live frame's declaration wins over the shared global map.
        if let Some(c) = self.local_class_type_of(vname) {
            if self.module.classes.contains_key(&c) {
                return Some(c);
            }
            if c.contains('#') {
                let base = c.split('#').next().unwrap_or(&c);
                if self.module.classes.contains_key(base) {
                    return Some(c);
                }
            }
        }
        // A class name IS its own class — `ClassName::static_prop` writes
        // and reads route here with vname = the class name. Without this,
        // `container::the_obj = new` fails to find the static cell and the
        // write is silently lost.
        if self.module.classes.contains_key(vname) {
            return Some(vname.to_string());
        }
        // §23.9 / §6.21: a non-class formal or local of the active routine
        // (unless typed via an unresolved class type parameter resolved below)
        // shadows any `this` property or outer class variable of the same name.
        if !self.method_local_base.is_empty()
            && self.method_local_shadows(vname)
            && !self
                .var_class_types
                .get(vname)
                .is_some_and(|c| self.resolve_type_param_binding(c).is_some())
        {
            return None;
        }
        // Member of `this` (the current object) — IEEE 1800-2023 §8.14:
        // inside a class method, properties of `this` take precedence over
        // outer / unrelated procedural locals in `var_class_types`.
        // Borrow the instance's class name (no heap allocation per lookup)
        // so the probe in `class_prop_type_named` stays cheap on hot
        // class-method paths.
        if let Some(h) = self.this_stack.last().copied().flatten() {
            if let Some(inst) = self.heap.get(h).and_then(|o| o.as_ref()) {
                if let Some(tn) = self.class_prop_type_named(&inst.class_name, vname) {
                    if self.module.classes.contains_key(&tn) || tn.contains('#') {
                        return Some(tn);
                    }
                    // A property typed by a class TYPE PARAMETER comes back as
                    // the parameter's NAME, which is no class. Resolve it, as
                    // `class_prop_type_named` leaves to its callers.
                    if let Some(c) = self.bound_prop_class(inst, vname, &tn) {
                        return Some(c);
                    }
                    return None;
                }
                // Non-class property of `this` (`string`, `int`, queue, etc.):
                // `class_prop_type_named` returns None for builtins, so stop
                // here rather than falling through to an outer/module var.
                if let Some((_, cd)) = self.prop_owners(&inst.class_name).get(vname) {
                    if !cd.static_properties.contains(vname)
                        || cd.string_properties.contains(vname)
                    {
                        return None;
                    }
                } else if self.class_declares_nonstatic_collection(&inst.class_name, vname) {
                    return None;
                }
            }
        }
        if let Some(Some(cls)) = self.class_context_stack.last() {
            if let Some(tn) = self.class_prop_type_named(cls, vname) {
                if self.module.classes.contains_key(&tn) || tn.contains('#') {
                    return Some(tn);
                }
                return None;
            }
            if let Some((_, cd)) = self.prop_owners(cls).get(vname) {
                if cd.static_properties.contains(vname) && cd.string_properties.contains(vname) {
                    return None;
                }
            }
        }
        // Procedural locals record their class at VarDecl exec time.
        if let Some(c) = self.var_class_types.get(vname) {
            if self.module.classes.contains_key(c) {
                return Some(c.clone());
            }
            // The VarDecl may have already resolved a type parameter to a
            // value-parameterized specialization (`T me;` where T → `base#(1)`).
            // The base is a real class, so the specialization IS the var's
            // class — otherwise `class_of_var` returns None and `$cast`
            // degenerates to the permissive path (§8.25 value-param identity).
            if c.contains('#') {
                let base = c.split('#').next().unwrap_or(c);
                if self.module.classes.contains_key(base) {
                    return Some(c.clone());
                }
            }
            // A local declared with a TYPE PARAMETER as its type
            // (`T me;` inside a parameterized-class method). Resolve T
            // to its concrete specialization via the active
            // `current_spec`, so `$cast(me, obj)` and member access use
            // the correct dynamic type. Without this, `class_of_var`
            // returns None (T is not a real class) and `$cast` falls back
            // to the permissive path (always succeeds), corrupting
            // dynamic type filtering (LRM §6.20.2/§8.25).
            if let Some(resolved) = self.resolve_type_param_binding(c) {
                if self.module.classes.contains_key(&resolved) {
                    return Some(resolved);
                }
                // The resolved type may be a value-parameterized
                // specialization like `special_comp#(1)` (a type param
                // bound to a value-parameterized class). Return it WITH
                // the `#(args)` so callers like `$cast`'s cast_type_ok
                // can strip the base class for the hierarchy check and
                // compare the value params. Without this, class_of_var
                // returns None and `$cast` falls back to permissive,
                // accepting an object of type `special_comp#(2)` as a
                // `special_comp#(1)` (LRM §8.25: value-param differences
                // make distinct, non-assignable types).
                if resolved.contains('#') {
                    return Some(resolved);
                }
            }
        }
        if let Some(sig) = self.module.signals.get(vname) {
            if let Some(tn) = &sig.type_name {
                if let Some(class) = self.class_of_module_type(tn) {
                    return Some(class);
                }
            }
        }
        // Module-level class handles are only in the compact signal table.
        if let Some(&id) = self.signal_name_to_id.get(vname) {
            if let Some(tn) = self.signal_type_names.get(&id) {
                if let Some(class) = self.class_of_module_type(tn) {
                    return Some(class);
                }
            }
        }
        // Static class property: walk the class context hierarchy to find
        // which class declares `vname` as static. This is essential for
        // `obj.static_prop = val` inside a method body — the object is a
        // static variable, not a local or signal, so the checks above miss it.
        // Without this, the write falls through to instance storage and the
        // shared static cell is never updated.
        if let Some(Some(ctx)) = self.class_context_stack.last().cloned() {
            let mut cur = Some(ctx);
            while let Some(cname) = cur {
                if let Some(cd) = self.module.classes.get(&cname) {
                    if cd.static_properties.contains(vname) {
                        return Some(cname.clone());
                    }
                    cur = cd.extends.clone();
                } else {
                    break;
                }
            }
        }
        None
    }

    /// id-collision-in-heap guard, bare-name form: can this single,
    /// select-free identifier denote a class-object lvalue in the current
    /// scope? The heap-divert arms in `assign_value` and the ident read path
    /// reinterpreted the VALUE stored under a head as a heap handle whenever
    /// it happened to be a small live index — but a packed-struct variable
    /// splices its members into one integral value (IEEE 1800-2017 §7.8), so
    /// `sv.delay_counter` with `sv == 32'd1` diverted a plain struct-field
    /// write into `heap[1].delay_counter`. Mirrors
    /// `bare_receiver_is_class_handle`'s static conjunct (an enum local
    /// shadows the flat class map) WITHOUT its runtime-liveness conjunct —
    /// the colliding value is live by construction, so only the declared
    /// shape of the name discriminates (§8.4 class-handle dereference).
    pub(super) fn bare_name_is_class_channel(&self, name: &str) -> bool {
        if name == "this" || name == "super" {
            return true;
        }
        // The declared typedef of `name` in the ACTIVE frames: the flat
        // `var_typedef_types` map keeps whatever an earlier, finished
        // activation declared under the name (`uvm_severity s;` in a report
        // method), which turned every later `s.f = v` through an unrelated
        // class handle `s` into a dropped write.
        let declared_td = if self.local_stack.is_empty() {
            self.var_typedef_types.get(name).cloned()
        } else {
            self.declaring_frame_typedef_of(name)
        };
        if declared_td
            .as_ref()
            .is_some_and(|tn| self.module.enum_members.contains_key(tn))
        {
            return false;
        }
        if self.class_of_var(name).is_some() {
            return true;
        }
        // A typedef ALIAS of a class (`typedef C alias_t; alias_t al;`, or a
        // parameterized `typedef pc#(16) pc16_t; pc16_t pp;`): the name's
        // declared type resolves through the alias to the class, so the
        // bare name IS a class-object channel. Procedural locals carry
        // their declared typedef name in `var_typedef_types`;
        // module/package-scope variables are only in `var_decl_types`.
        // (id-collision-in-heap review regression 2 — resolved here, in
        // the classification helper, not in `class_of_var`.)
        let declared_tn = declared_td.or_else(|| {
            self.module
                .var_decl_types
                .get(name)
                .and_then(|dt| match dt {
                    DataType::TypeReference { name, .. } => Some(name.name.name.clone()),
                    _ => None,
                })
        });
        if declared_tn
            .as_deref()
            .and_then(|tn| self.resolve_typeref_class_name_str(tn))
            .is_some()
        {
            return true;
        }
        // Class-PROPERTY rung (§6.20.2/§8.25): a bare name that is a property
        // of the enclosing class context is a class-object channel when the
        // property's CONCRETE type is a class. `class_prop_type_named` passes
        // a type-parameter name through (§6.20.3), so resolve it against the
        // running method's instance bindings first: a property declared with a
        // class TYPE PARAMETER (`class p #(type CFG = cfg_c); CFG a;`) named no
        // class, so `a.member = v` failed this receiver gate, fell out of the
        // MemberAccess lvalue arm, and the write was silently dropped.
        if let Some(ctx) = self.class_context_stack.last().cloned().flatten()
            && let Some(tn) = self.class_prop_type_named(&ctx, name)
        {
            let mut concrete = tn;
            if let Some(h) = self
                .this_stack
                .last()
                .copied()
                .flatten()
                .filter(|&h| h != 0)
            {
                let inst = self.heap.get(h).and_then(|o| o.as_ref());
                if let Some(inst) = inst {
                    if let Some(bound) = inst.type_bindings().get(&concrete) {
                        concrete = bound.clone();
                    } else if let Some(bound) = self.carried_ancestor_param(
                        &inst.class_name,
                        &ctx,
                        inst.type_bindings(),
                        &concrete,
                    ) {
                        concrete = bound;
                    }
                }
            }
            if self.resolve_typeref_class_name_str(&concrete).is_some() {
                return true;
            }
        }
        false
    }

    /// id-collision-in-heap guard, shared name-only segment ladder: do
    /// these dotted segments denote a class-object lvalue? Rungs, in
    /// order: a `this`/`super` root; a one-segment bare class channel or
    /// handle-collection element; a class-channel root; a frame-dotted
    /// local member holding a handle (`stor.handle`); a registered
    /// class-typed composed signal (`mod.h`); a struct member whose
    /// DECLARED type is a class (`dotted_name_declared_class`); a
    /// class-channel leaf. `head_denotes_class_object` (selects-aware)
    /// and `receiver_may_be_handle` (MemberAccess flattening) layer their
    /// shape-specific discrimination on top of this ladder.
    pub(super) fn dotted_segments_denote_class_object(&self, segs: &[&str]) -> bool {
        if segs.is_empty() {
            return false;
        }
        let first = segs[0];
        if first == "this" || first == "super" {
            return true;
        }
        if segs.len() == 1 {
            return self.bare_name_is_class_channel(first)
                || self
                    .elem_class_of_arr(first)
                    .is_some_and(|c| self.module.classes.contains_key(&c));
        }
        if self.bare_name_is_class_channel(first) {
            return true;
        }
        // A composed declaration is authoritative. A same-named class
        // variable in the observer cannot turn a struct/net into a handle.
        if segs.len() > 1 {
            let dotted = segs.join(".");
            let name = dotted
                .strip_prefix(&format!("{}.", self.module.name))
                .unwrap_or(&dotted);
            if let Some(dt) = self.module.var_decl_types.get(name) {
                return self
                    .declared_typeref_name(dt)
                    .and_then(|tn| self.resolve_typeref_class_name_str(&tn))
                    .is_some();
            }
            if let Some(sig) = self.module.signals.get(name) {
                return sig
                    .type_name
                    .as_deref()
                    .and_then(|tn| self.resolve_typeref_class_name_str(tn))
                    .is_some();
            }
        }
        let dotted = segs.join(".");
        if self
            .local_stack
            .last()
            .is_some_and(|l| l.contains_key(&dotted))
        {
            return true;
        }
        if let Some(&id) = self.signal_name_to_id.get(dotted.as_str()) {
            if let Some(tn) = self.signal_type_names.get(&id) {
                if self.module.classes.contains_key(tn) {
                    return true;
                }
            }
        }
        if let Some(sig) = self.module.signals.get(dotted.as_str()) {
            if let Some(tn) = &sig.type_name {
                if self.module.classes.contains_key(tn.as_str()) {
                    return true;
                }
            }
        }
        // A struct member whose DECLARED type is a class (`stor.handle` —
        // an unpacked-struct member holding a handle).
        if self.dotted_name_declared_class(segs).is_some() {
            return true;
        }
        self.bare_name_is_class_channel(segs[segs.len() - 1])
    }

    /// id-collision-in-heap guard, multi-segment head form (selects
    /// preserved) — used by the write-side prefix-eval arm. The head denotes
    /// a class object through any of:
    ///   1. a `this`/`super` root,
    ///   2. a class-typed ROOT variable — the head names a property chain
    ///      of class handles (`h.direct.tag`),
    ///   3. a frame-dotted local member holding a handle (`stor.handle`,
    ///      the §4c automatic-struct precedent),
    ///   4. a registered class-typed composed signal (module-scope unpacked
    ///      struct member holding a handle, `mod.h`),
    ///   5. a class-typed LEAF — a handle-collection element (`ch[0]`) or a
    ///      bare class-typed leaf (`mod.h`).
    /// Anything else (`ov.inner`, `u.sv`, `u_if.iv`, `q[0]` of struct
    /// elements) names struct/hierarchical storage whose spliced member
    /// value must NOT be read back as a heap handle. The name-only rungs
    /// delegate to `dotted_segments_denote_class_object`; the single-segment
    /// and leaf rungs stay local because a segment list cannot express
    /// selects (a selected name is a collection ELEMENT, classified by its
    /// element class, never by the collection variable's own channel test).
    pub(super) fn head_denotes_class_object(&self, head: &HierarchicalIdentifier) -> bool {
        if head.path.is_empty() {
            return false;
        }
        let first = head.path[0].name.name.as_str();
        if first == "this" || first == "super" {
            return true;
        }
        if head.path.len() == 1 {
            let seg = &head.path[0];
            if seg.selects.is_empty() {
                return self.bare_name_is_class_channel(first);
            }
            return self
                .elem_class_of_arr(&seg.name.name)
                .is_some_and(|c| self.module.classes.contains_key(&c));
        }
        let head_segs: Vec<&str> = head.path.iter().map(|s| s.name.name.as_str()).collect();
        if self.dotted_segments_denote_class_object(&head_segs) {
            return true;
        }
        // Selects-aware leaf rung: a selected leaf (`stor.q[0]`) is a
        // collection element — its ELEMENT class decides.
        let leaf = head.path.last().unwrap();
        if !leaf.selects.is_empty() {
            return self
                .elem_class_of_arr(&leaf.name.name)
                .is_some_and(|c| self.module.classes.contains_key(&c));
        }
        false
    }

    /// §8.4, §8.23, §23.7: whether `h` (`obj.v`, `Cls::v`, or `T::v` for a
    /// typedef `T` of a class) names a class property but resolves to a
    /// module variable with the property's name. The resolver falls back to
    /// the last segment when it can't bind the path.
    pub(super) fn leaf_captures_property(&self, h: &HierarchicalIdentifier) -> bool {
        if h.path.len() < 2 || self.module.classes.is_empty() {
            return false;
        }
        let named = !self.no_class_objects() && self.head_denotes_class_object(h)
            || h.path.len() == 2
                && h.path[0].selects.is_empty()
                && self.class_of_module_type(&h.path[0].name.name).is_some();
        named && self.resolve_hier_name(h) == h.path[h.path.len() - 1].name.name
    }

    /// id-collision-in-heap guard, receiver-expression form: may this
    /// receiver's VALUE legitimately be read back as a heap handle? Used by
    /// the late write-side fall-throughs (the MemberAccess tail divert and
    /// the part-select member base) whose only liveness evidence was the
    /// receiver's integral value — the exact misread this bug fixes. Static
    /// name shapes are discriminated (`this`, a class-channel identifier, a
    /// handle-collection element, a chained class receiver); exotic receivers
    /// (method results, concatenations) keep the legacy value-based attempt,
    /// which still requires a live object declaring the property.
    pub(super) fn receiver_may_be_handle(&mut self, recv: &Expression) -> bool {
        match &recv.kind {
            ExprKind::This => true,
            ExprKind::Ident(h) => self.head_denotes_class_object(h),
            ExprKind::Index { expr: base, .. } => match &base.kind {
                ExprKind::Ident(bh) if bh.path.len() == 1 && bh.path[0].selects.is_empty() => self
                    .elem_class_of_arr(&bh.path[0].name.name)
                    .is_some_and(|c| self.module.classes.contains_key(&c)),
                _ => true,
            },
            ExprKind::MemberAccess(bx_member_access) => {let expr = &bx_member_access.expr;
                // A frame-dotted local member holding a handle
                // (`stor.handle`, the §4c automatic-struct precedent) or a
                // registered class-typed composed signal (`mod.h`) — the
                // flattened head forms go through the shared
                // `dotted_segments_denote_class_object` ladder (the same
                // rungs `head_denotes_class_object` uses for cases 3/4/6)
                // before the structural recursion. A dot-free flat name
                // keeps only the composed-signal table probes: the
                // ladder's single-segment rung answers a different
                // question there.
                if let Some(flat) = self.flat_member_name(recv) {
                    if flat.contains('.') {
                        let segs: Vec<&str> = flat.split('.').collect();
                        if self.dotted_segments_denote_class_object(&segs) {
                            return true;
                        }
                    } else {
                        if let Some(&id) = self.signal_name_to_id.get(flat.as_str()) {
                            if let Some(tn) = self.signal_type_names.get(&id) {
                                if self.class_of_module_type(tn).is_some() {
                                    return true;
                                }
                            }
                        }
                        if let Some(sig) = self.module.signals.get(flat.as_str()) {
                            if let Some(tn) = &sig.type_name {
                                if self.class_of_module_type(tn).is_some() {
                                    return true;
                                }
                            }
                        }
                    }
                }
                self.receiver_may_be_handle(expr)
            }
            _ => true,
        }
    }

    /// id-collision-in-heap guard supplement: the declared CLASS type of a
    /// dotted name chain, resolved from the root's declaration through
    /// `lookup_type_member` (the same walk `get_expr_type_name` uses for
    /// `stor.handle`-style paths). An unpacked-struct MEMBER holding a class
    /// handle resolves to its class, while a packed-struct field chain
    /// (`ov_r.inner`), a hierarchical prefix (`u2.sv_sub`) or a struct
    /// typedef leaf resolves to a non-class or nothing — exactly the
    /// discrimination the value-based heap diverts need.
    pub(super) fn dotted_name_declared_class(&self, segs: &[&str]) -> Option<String> {
        if segs.len() < 2 {
            return None;
        }
        let root = segs[0];
        let mut tn = if let Some(t) = self.var_class_types.get(root) {
            t.clone()
        } else if let Some(t) = self.var_typedef_types.get(root) {
            t.clone()
        } else if self.module.classes.contains_key(root) {
            root.to_string()
        } else if let Some(Some(ctx)) = self.class_context_stack.last().cloned() {
            self.class_prop_type_named(&ctx, root)?
        } else if let Some(dt) = self.module.var_decl_types.get(root) {
            // Module/package-scope root (id-collision-in-heap review
            // regression 1): `S gx;` — the root is not a procedural local
            // or formal, so no runtime map above records it; its DECLARED
            // type starts the member walk instead.
            self.declared_typeref_name(dt)?
        } else {
            // A package-qualified module-scope declaration is keyed under
            // its qualified name (`pkg::gx`), so the bare root misses the
            // direct probe above — mirror `declared_collection_elem_class`'s
            // leaf-index fallback so those roots start the walk too.
            let leaf = root.rsplit(':').next().unwrap_or(root);
            let mut hit = None;
            if let Some(keys) = self.var_decl_leaf_index().get(leaf) {
                for key in keys {
                    if let Some(dt) = self.module.var_decl_types.get(key) {
                        if let Some(t) = self.declared_typeref_name(dt) {
                            hit = Some(t);
                            break;
                        }
                    }
                }
            }
            hit?
        };
        for seg in &segs[1..] {
            tn = self.lookup_type_member(&tn, seg)?;
        }
        if self.module.classes.contains_key(&tn) {
            Some(tn)
        } else if tn.contains('#') {
            let base = tn.split('#').next().unwrap_or(&tn);
            if self.module.classes.contains_key(base) {
                Some(tn)
            } else {
                None
            }
        } else {
            None
        }
    }

    /// Module-scope root rung of `dotted_name_declared_class`: the DECLARED
    /// `DataType` of a module/package-scope variable (`S gx;`), whose
    /// `TypeReference` name starts the member walk. A typedef ALIAS of a
    /// class (`typedef C alias_t; alias_t al;`) resolves to that class first
    /// so `al.cfg.f` walks the class's own members; anything else (a struct
    /// typedef) walks under its own name, where `lookup_type_member`'s
    /// struct arm or the final class check rejects non-class chains.
    pub(super) fn declared_typeref_name(&self, dt: &DataType) -> Option<String> {
        let DataType::TypeReference { name, .. } = dt else {
            return None;
        };
        let tn = name.name.name.clone();
        Some(self.resolve_typeref_class_name_str(&tn).unwrap_or(tn))
    }

    /// id-collision-in-heap guard, name-only form for the read-side prefix
    /// walk, which collapses selects when it builds candidate names: a
    /// one-segment prefix may have been selected (`ch[0].x`), so handle-
    /// collection element channels are accepted alongside bare class
    /// channels. Struct collections still fail (their element typedef is
    /// not a class). The ladder itself is shared with the write-side
    /// guards (`dotted_segments_denote_class_object`).
    pub(super) fn dotted_prefix_is_class_channel(&self, segs: &[&str]) -> bool {
        self.dotted_segments_denote_class_object(segs)
    }

    /// §7.2: every unpacked-struct variable with a container signal, keyed by
    /// that signal's id, listing its scalar member leaves (nested structs
    /// flattened, `m.n`). A struct with an array or union member gets an
    /// empty list: the compiler then leaves its whole-struct copies to the
    /// interpreter.
    pub(super) fn build_unpacked_struct_leaves(&self) -> super::bytecode::UnpackedStructLeaves {
        fn flatten(
            sim: &Simulator,
            full: &str,
            rel: &str,
            dt: &DataType,
            out: &mut Vec<(String, String)>,
        ) -> bool {
            match sim.resolve_dt(dt) {
                DataType::Struct(su) if !su.packed => {
                    if !matches!(su.kind, crate::ast::types::StructUnionKind::Struct) {
                        return false;
                    }
                    for m in &su.members {
                        for d in &m.declarators {
                            if !d.dimensions.is_empty() {
                                return false;
                            }
                            let n = &d.name.name;
                            let rel = if rel.is_empty() {
                                n.clone()
                            } else {
                                format!("{rel}.{n}")
                            };
                            if !flatten(sim, &format!("{full}.{n}"), &rel, &m.data_type, out) {
                                return false;
                            }
                        }
                    }
                    true
                }
                _ => {
                    if sim.signal_name_to_id.get(full).is_none() {
                        return false;
                    }
                    out.push((rel.to_string(), full.to_string()));
                    true
                }
            }
        }
        let mut map = super::bytecode::UnpackedStructLeaves::default();
        for (name, dt) in &self.module.var_decl_types {
            let DataType::Struct(su) = self.resolve_dt(dt) else {
                continue;
            };
            if su.packed || !matches!(su.kind, crate::ast::types::StructUnionKind::Struct) {
                continue;
            }
            let Some(&id) = self.signal_name_to_id.get(name.as_str()) else {
                // §7.2, §10.4.1, §10.4.2 (#1810): an unpacked ARRAY of unpacked
                // structs (`stage[i] <= stage[i-1]`) has no container signal of
                // its own, only element cells `stage[lo]` alongside member
                // leaves. Mark its first element id with an empty leaf list so
                // `compile_unpacked_struct_copy` declines whole-element copies
                // to the interpreter instead of copying stale element cells.
                if let Some(&(first_id, ..)) = self.array_first_id.get(name.as_str()) {
                    map.entry(first_id).or_default();
                } else if let Some((first_id, ..)) = self.array_nd_first_id.get(name.as_str()) {
                    map.entry(*first_id).or_default();
                } else if let Some(&(lo, _, _)) = self.module.arrays.get(name.as_str())
                    && let Some(&first_id) = self.signal_name_to_id.get(&format!("{name}[{lo}]"))
                {
                    map.entry(first_id).or_default();
                }
                continue;
            };
            let mut leaves = Vec::new();
            if !flatten(self, name, "", dt, &mut leaves) {
                leaves.clear();
            }
            map.insert(id, leaves);
            // Also register the first element cell when an array of unpacked
            // structs happens to have a container signal too (#1810).
            if let Some(&(first_id, ..)) = self.array_first_id.get(name.as_str()) {
                map.entry(first_id).or_default();
            } else if let Some((first_id, ..)) = self.array_nd_first_id.get(name.as_str()) {
                map.entry(*first_id).or_default();
            }
        }
        map
    }

    /// Every signal below each unpacked-struct VARIABLE (`s.a`, `s.arr[1]`,
    /// `s.in.x`), keyed by the variable's name: what a whole-struct read
    /// depends on. An unpacked array of structs is keyed by each element
    /// (`pa[0]`) and by the array (`pa`). Covers instance-scoped structs too,
    /// which have member leaves but no container signal. One pass over the
    /// signal names.
    pub(super) fn build_unpacked_struct_sens(&self) -> HashMap<String, Vec<usize>> {
        let mut names: HashSet<&str> = HashSet::default();
        for (name, dt) in &self.module.var_decl_types {
            if let DataType::Struct(su) = self.resolve_dt_ref(dt)
                && !su.packed
                && matches!(su.kind, crate::ast::types::StructUnionKind::Struct)
            {
                names.insert(name.as_str());
            }
        }
        let mut out: HashMap<String, Vec<usize>> = HashMap::default();
        if names.is_empty() {
            return out;
        }
        for (name, &id) in self.signal_name_to_id.iter() {
            let name: &str = name.as_ref();
            for (pos, _) in name.match_indices('.') {
                let prefix = &name[..pos];
                if names.contains(prefix) {
                    out.entry(prefix.to_string()).or_default().push(id);
                    continue;
                }
                // §7.2, §9.2.2.2: a member of an element of an unpacked
                // array of unpacked structs (`pa[0].a`). A read of the
                // element (`c = pa[0]`) or of the whole array (`ra = pa`)
                // depends on it, as a whole-struct read does on its members.
                let mut base = prefix;
                while base.ends_with(']')
                    && let Some(open) = base.rfind('[')
                {
                    base = &base[..open];
                }
                if base.len() < prefix.len() && names.contains(base) {
                    out.entry(prefix.to_string()).or_default().push(id);
                    out.entry(base.to_string()).or_default().push(id);
                }
            }
        }
        for v in out.values_mut() {
            v.sort_unstable();
            v.dedup();
        }
        out
    }

    /// §6.18, §6.12: whether a declared type is `real`, `shortreal` or
    /// `realtime`, directly or through any chain of typedefs (a package or
    /// class scope included), or is a class type parameter the running
    /// §6.16, §6.18 (#1828): whether `dt` is `string` or a typedef chain
    /// (without packed dimensions or type arguments) that resolves to `string`.
    pub(super) fn typedef_chain_is_string(&self, dt: &DataType) -> bool {
        let mut cur = dt;
        for _ in 0..16 {
            match cur {
                DataType::Simple {
                    kind: crate::ast::types::SimpleType::String,
                    ..
                } => return true,
                DataType::TypeReference {
                    name,
                    dimensions,
                    type_args,
                    ..
                } if dimensions.is_empty() && type_args.is_empty() => {
                    let next = if name.has_scope() {
                        let q = name.qualified();
                        self.module
                            .typedef_types
                            .get(&q)
                            .or_else(|| self.module.typedef_types.get(&name.name.name))
                    } else {
                        self.module.typedef_types.get(&name.name.name)
                    };
                    match next {
                        Some(t) => cur = t,
                        None => return false,
                    }
                }
                _ => return false,
            }
        }
        false
    }

    /// §6.16, §6.18 (#1828): string counterpart of `dt_is_real` — true for
    /// `string`, a typedef chain resolving to `string`, or a class-scope
    /// typedef / bound type parameter resolving to `string`.
    pub(super) fn dt_is_string(&self, dt: &DataType) -> bool {
        match dt {
            DataType::Simple {
                kind: crate::ast::types::SimpleType::String,
                ..
            } => true,
            DataType::TypeReference {
                name,
                dimensions,
                type_args,
                ..
            } if dimensions.is_empty() && type_args.is_empty() => {
                if !name.has_scope()
                    && let Some(ctx) = self.class_context_stack.last().and_then(|c| c.as_deref())
                {
                    if let Some(td) = self.class_local_typedef(ctx, &name.name.name) {
                        return !matches!(td, DataType::TypeReference { name: n, .. }
                            if n.name.name == name.name.name)
                            && self.dt_is_string(td);
                    }
                    if self.frame_formal_is_string_in(dt, ctx) {
                        return true;
                    }
                }
                self.typedef_chain_is_string(dt)
            }
            _ => false,
        }
    }

    /// specialization binds to one (§8.25). Every place that classifies a
    /// variable, member, formal, return value or cast target as real asks
    /// here, so an alias behaves as the type it names.
    pub(super) fn dt_is_real(&self, dt: &DataType) -> bool {
        match dt {
            DataType::Real { .. } => true,
            DataType::TypeReference {
                name, dimensions, ..
            } => {
                if dimensions.is_empty()
                    && !name.has_scope()
                    && let Some(ctx) = self.class_context_stack.last().and_then(|c| c.as_deref())
                {
                    // A typedef of the running method's class, then a type
                    // parameter of it.
                    if let Some(td) = self.class_local_typedef(ctx, &name.name.name) {
                        return !matches!(td, DataType::TypeReference { name: n, .. }
                            if n.name.name == name.name.name)
                            && self.dt_is_real(td);
                    }
                    // The receiver's own binding first: it also answers for
                    // a parameter that shares its name with a typedef of an
                    // enclosing scope (§8.25).
                    if let Some(bound) = self
                        .this_stack
                        .last()
                        .copied()
                        .flatten()
                        .and_then(|h| self.obj_type_param(h, ctx, &name.name.name))
                        .or_else(|| self.local_type_param_concrete(dt))
                    {
                        return self.concrete_type_real(bound.trim());
                    }
                }
                super::elaborate::is_type_real_resolved(dt, &self.module.typedef_types)
            }
            _ => false,
        }
    }

    /// `dt_is_real` for a formal or the return type of a method of class
    /// `cname` called on `handle`, before the call has made that class the
    /// running context.
    pub(super) fn method_dt_is_real(&self, handle: usize, cname: &str, dt: &DataType) -> bool {
        match dt {
            DataType::Real { .. } => true,
            DataType::TypeReference {
                name, dimensions, ..
            } => {
                if dimensions.is_empty() && !name.has_scope() {
                    if let Some(td) = self.class_local_typedef(cname, &name.name.name) {
                        return !matches!(td, DataType::TypeReference { name: n, .. }
                            if n.name.name == name.name.name)
                            && self.method_dt_is_real(handle, cname, td);
                    }
                    if let Some(bound) = self.obj_type_param(handle, cname, &name.name.name) {
                        return self.concrete_type_real(bound.trim());
                    }
                }
                super::elaborate::is_type_real_resolved(dt, &self.module.typedef_types)
            }
            _ => false,
        }
    }

    /// `dt_is_real` for the type a type-parameter binding names.
    pub(super) fn concrete_type_real(&self, name: &str) -> bool {
        matches!(name, "real" | "shortreal" | "realtime")
            || self.module.typedef_types.get(name).is_some_and(|dt| {
                super::elaborate::is_type_real_resolved(dt, &self.module.typedef_types)
            })
    }

    /// Count of struct members copied by the owning declared-type lookups of
    /// the assignment and typing paths (a struct adds `members.len()`, any
    /// other type adds 1). Used to pin #1765 deterministically.
    pub fn type_clone_rows(&self) -> u64 {
        self.type_clone_rows_count.get()
    }

    /// How often a procedural declaration changed the design's type tables
    /// (§6.18). Every change drops what is kept from them.
    pub fn type_table_edits(&self) -> u64 {
        self.type_tables_gen
    }

    /// Count of the lookups of a member or typedef name that asked every
    /// class of the design (§8.23), which grow with the number of classes.
    pub fn class_table_scans(&self) -> u64 {
        self.class_table_scan_count.get()
    }

    pub(super) fn record_class_table_scan(&self) {
        self.class_table_scan_count
            .set(self.class_table_scan_count.get().saturating_add(1));
    }

    pub(super) fn record_type_clone(&self, dt: &DataType) {
        let rows = match dt {
            DataType::Struct(su) => su.members.len() as u64,
            _ => 1,
        };
        self.type_clone_rows_count
            .set(self.type_clone_rows_count.get().saturating_add(rows));
    }

    pub(super) fn record_struct_clone(&self, su: &crate::ast::types::StructUnionType) {
        self.type_clone_rows_count
            .set(self.type_clone_rows_count.get().saturating_add(su.members.len() as u64));
    }

    /// Follow a typedef chain to the underlying type.
    pub(super) fn resolve_dt(&self, dt: &DataType) -> DataType {
        let resolved = self.resolve_dt_ref(dt);
        self.record_type_clone(resolved);
        resolved.clone()
    }

    /// `resolve_dt` as a borrow: the result is either `dt` itself or an entry
    /// of the typedef table, so read-only callers (type predicates, `matches!`)
    /// need no clone.
    pub(super) fn resolve_dt_ref<'a>(&'a self, dt: &'a DataType) -> &'a DataType {
        let mut cur = dt;
        for _ in 0..16 {
            if let DataType::TypeReference { name, .. } = cur {
                // §26.3 (#1842): `pkg::t` names the package's typedef even when
                // a block-local typedef has since taken the bare name `t`.
                let next = if name.has_scope() {
                    super::elaborate::lookup_scoped_type(name, &self.module.typedef_types)
                } else {
                    self.module.typedef_types.get(&name.name.name)
                };
                if let Some(next) = next {
                    // §8.27: `typedef class C;` leaves a void placeholder
                    // under C. The class itself is the type.
                    if matches!(next, DataType::Void(_))
                        && self.module.classes.contains_key(&name.name.name)
                    {
                        break;
                    }
                    cur = next;
                    continue;
                }
            }
            break;
        }
        cur
    }

    /// §7.4.1/§6.20.2: the packed struct or union `dt` denotes, with the
    /// packed dimensions written on the typedef references that lead to it
    /// folded into its `dimensions`, outermost first — `cand_t [0:2]` is a
    /// packed array of three `cand_t`, and so is `carr_t` for `typedef cand_t
    /// [0:2] carr_t`; `carr_t [1:0] x` is `[1:0][0:2]` of `cand_t`. Borrowed
    /// when no reference adds dimensions, so the common scalar struct costs
    /// no clone. `None` when the chain does not end in a struct or union.
    pub(super) fn packed_struct_with_dims<'a>(
        &'a self,
        dt: &'a DataType,
    ) -> Option<std::borrow::Cow<'a, crate::ast::types::StructUnionType>> {
        use crate::ast::types::PackedDimension;
        let mut outer: Vec<PackedDimension> = Vec::new();
        let mut cur = dt;
        for _ in 0..16 {
            match cur {
                DataType::TypeReference {
                    name, dimensions, ..
                } => {
                    outer.extend(dimensions.iter().cloned());
                    let next = if name.has_scope() {
                        super::elaborate::lookup_scoped_type(name, &self.module.typedef_types)?
                    } else {
                        self.module.typedef_types.get(&name.name.name)?
                    };
                    if matches!(next, DataType::Void(_)) {
                        return None;
                    }
                    cur = next;
                }
                DataType::Struct(su) => {
                    if outer.is_empty() {
                        return Some(std::borrow::Cow::Borrowed(su));
                    }
                    let mut out = su.clone();
                    outer.append(&mut out.dimensions);
                    out.dimensions = outer;
                    return Some(std::borrow::Cow::Owned(out));
                }
                _ => return None,
            }
        }
        None
    }

    /// §20.6.1 `$typename` of a virtual-interface operand: a variable (module
    /// scope or local) or a class property `h.p` whose declared type is
    /// `virtual <iface>` or a typedef chain ending there. None otherwise.
    pub(super) fn vif_operand_typename(&mut self, arg: &Expression) -> Option<String> {
        let ExprKind::Ident(hier) = &arg.kind else {
            return None;
        };
        if hier.path.iter().any(|s| !s.selects.is_empty()) {
            return None;
        }
        let dt = match hier.path.len() {
            1 => self
                .module
                .var_decl_types
                .get(hier.path[0].name.name.as_str())
                .cloned(),
            2 => {
                let h = self.eval_ident_handle(hier.path[0].name.name.as_str())?;
                let cn = self
                    .heap
                    .get(h)
                    .and_then(|o| o.as_ref())
                    .map(|i| i.class_name.to_string())?;
                let prop = hier.path[1].name.name.as_str();
                let mut cur = Some(cn);
                let mut found = None;
                while let Some(c) = cur {
                    let cd = self.module.classes.get(&c)?;
                    if let Some(dt) = cd.property_types.get(prop) {
                        found = Some(dt.clone());
                        break;
                    }
                    cur = cd.extends.clone();
                }
                found
            }
            _ => None,
        }?;
        if !Self::dt_is_virtual_iface(&dt, &self.module) {
            return None;
        }
        // Parameter values evaluate in the calling scope, which also sees a
        // `localparam` of a top wrapped for elaboration (`top.P`).
        let resolved =
            super::elaborate::resolve_typedef_chain(&dt, &self.module.typedef_types).clone();
        if let DataType::Interface {
            name,
            modport,
            type_args,
            ..
        } = &resolved
        {
            if !type_args.is_empty() {
                let mut s = format!("virtual {}", name.name);
                if let Some(mp) = modport {
                    s.push('.');
                    s.push_str(&mp.name);
                }
                let mut parts = Vec::with_capacity(type_args.len());
                for a in type_args {
                    let (named, e) = match &a.kind {
                        ExprKind::NamedArg(bx_named_arg) => { let (name, expr) = (&bx_named_arg.name, &bx_named_arg.expr); (Some(&name.name), expr.as_deref()) },
                        _ => (None, Some(a)),
                    };
                    let v = match e {
                        Some(e) => match self.eval_expr(e).to_i64() {
                            Some(v) => v.to_string(),
                            None => "?".to_string(),
                        },
                        None => String::new(),
                    };
                    parts.push(match named {
                        Some(n) => format!(".{}({})", n, v),
                        None => v,
                    });
                }
                s.push_str(&format!(" #({})", parts.join(", ")));
                return Some(s);
            }
        }
        Some(self.typename_of_dt(&resolved))
    }

    /// `$typename` of a resolved CONCRETE type string (a type parameter's
    /// binding, from `resolve_type_param_binding`): `class <n>` for a class /
    /// covergroup (or a class specialization), or the base keyword with the
    /// packed range for a built-in / typedef'd vector.
    pub(super) fn typename_of_concrete(&self, concrete: &str) -> String {
        // A class (or a specialization `foo#(...)` whose base is a class).
        if self.module.classes.contains_key(concrete)
            || self.module.covergroups.contains_key(concrete)
        {
            return format!("class {}", concrete);
        }
        if let Some(n) = concrete.split('#').next() {
            if self.module.classes.contains_key(n) {
                // A specialization (`box#(byte)`): every parameter listed,
                // spelled as for a declared class type.
                if let Some((b, sig)) = self.extract_spec_from_string(concrete) {
                    return self.class_spec_typename(&b, Some(&sig));
                }
            }
            if self.module.classes.contains_key(n) || self.module.covergroups.contains_key(n) {
                return format!("class {}", concrete);
            }
        }
        // A typedef of a built-in / vector, e.g. `uvm_bitstream_t` ->
        // `logic signed [4095:0]`. Resolve the target and render it.
        if self.module.typedef_types.contains_key(concrete)
            || self.lookup_typedef_target(concrete).is_some()
        {
            let target = self.lookup_typedef_target(concrete).unwrap_or_else(|| {
                crate::ast::types::DataType::Implicit {
                    signing: None,
                    dimensions: Vec::new(),
                    span: crate::ast::Span::dummy(),
                }
            });
            return self.typename_of_dt(&target);
        }
        // Otherwise a built-in vector/atom keyword (`bit[7:0]`, `logic signed[15:0]`, ...)
        // or the type name itself. Route parameterized vector fragments back
        // through `typename_of_dt` so normalization (e.g. `reg` vs `logic`)
        // matches IEEE 1800-2023 §20.6.1.
        if concrete.contains('[') || concrete.contains(' ') {
            let head = concrete
                .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .next()
                .unwrap_or("");
            if matches!(
                head,
                "bit"
                    | "logic"
                    | "reg"
                    | "byte"
                    | "shortint"
                    | "int"
                    | "longint"
                    | "integer"
                    | "time"
                    | "real"
                    | "shortreal"
                    | "realtime"
            ) && let Some(dt) = self.resolve_type_binding_dt(concrete)
            {
                return self.typename_of_dt(&dt);
            }
        }
        concrete.to_string()
    }

    /// Declared `(first, last)` index span of ONE fixed unpacked dimension,
    /// enforcing the same 4096-element cap as [`Self::fixed_dim_indices`]
    /// without allocating an index vector.
    pub(super) fn fixed_dim_span(
        &self,
        dim: &crate::ast::types::UnpackedDimension,
    ) -> Option<(i64, i64)> {
        use crate::ast::types::UnpackedDimension as UD;
        // `m[N]` (N a parameter) parses as an associative dim keyed by "type" N.
        let dims = super::elaborate::normalize_unpacked_dims(
            std::slice::from_ref(dim),
            &self.module.parameters,
            &self.module.typedef_types,
        );
        let p = Some(&self.module.parameters);
        match dims.first()? {
            UD::Expression { expr, .. } => {
                match super::elaborate::const_eval_i64_with_params(expr, p) {
                    Some(n) if n > 0 && n <= 4096 => Some((0, n - 1)),
                    _ => None,
                }
            }
            UD::Range { left, right, .. } => {
                let l = super::elaborate::const_eval_i64_with_params(left, p)?;
                let r = super::elaborate::const_eval_i64_with_params(right, p)?;
                if (l - r).abs() >= 4096 {
                    None
                } else {
                    Some((l, r))
                }
            }
            _ => None,
        }
    }

    /// Constant indices of ONE fixed unpacked dimension in DECLARED order,
    /// left bound first: `[1:0]` gives `[1, 0]`, `[0:1]` and `[2]` give
    /// `[0, 1]`. That is an unpacked array's element order (IEEE 1800-2017
    /// §7.4.2): an assignment pattern fills the left bound first (§10.10)
    /// and `%p` prints it first (§21.2.1.7). `None` for a dynamic, queue or
    /// associative dimension, or one whose bounds do not resolve.
    pub(super) fn fixed_dim_indices(
        &self,
        dim: &crate::ast::types::UnpackedDimension,
    ) -> Option<Vec<i64>> {
        let (l, r) = self.fixed_dim_span(dim)?;
        if l <= r {
            Some((l..=r).collect())
        } else {
            Some((r..=l).rev().collect())
        }
    }

    /// Number of fixed unpacked dimensions of a struct member, enforcing the
    /// same acceptance rules as [`Self::member_dim_indices`] without
    /// allocating any index vectors.
    pub(super) fn member_dim_count(
        &self,
        dims: &[crate::ast::types::UnpackedDimension],
    ) -> Option<usize> {
        if dims.is_empty() {
            return None;
        }
        let mut total: u64 = 1;
        for d in dims {
            let (l, r) = self.fixed_dim_span(d)?;
            let len = l.abs_diff(r) + 1;
            total = total.saturating_mul(len);
        }
        if total == 0 || total > (1 << 20) {
            return None;
        }
        Some(dims.len())
    }

    /// IEEE 1800-2017 §7.4.2: the SHAPE of a struct member's unpacked
    /// dimensions — one constant index list per dimension, outermost first,
    /// each in declared order. `bit [7:0] mm [2][2]` has two dimensions and
    /// its elements are `mm[i][j]`; every one of them is its own leaf.
    ///
    /// This is the one place a member's element layout comes from: leaf
    /// enumeration, defaults, whole-struct copy, member-wise assignment,
    /// assignment patterns and `%p` all walk it. It used to report only the
    /// FIRST dimension, so everything past `mm[i]` was invisible to those
    /// consumers and a member with two or more unpacked dimensions was lost
    /// by every copy, pattern, formal and local.
    ///
    /// `None` when the member has no unpacked dimension, when any dimension
    /// is not a fixed range, or when the element count would explode.
    pub(super) fn member_dim_indices(
        &self,
        dims: &[crate::ast::types::UnpackedDimension],
    ) -> Option<Vec<Vec<i64>>> {
        if dims.is_empty() {
            return None;
        }
        let mut out: Vec<Vec<i64>> = Vec::with_capacity(dims.len());
        for d in dims {
            out.push(self.fixed_dim_indices(d)?);
        }
        let total: u64 = out.iter().map(|l| l.len() as u64).product();
        if total == 0 || total > (1 << 20) {
            return None;
        }
        Some(out)
    }

    /// IEEE 1800-2017 §20.7 `$left`/`$right`/`$low`/`$high`/`$size`/
    /// `$increment` of an unpacked-struct MEMBER array that has no registered
    /// shape — a member of a block-local, formal or array-element struct, or
    /// a sub-array (`$size(s.mm[1])`) — answered from the member's declared
    /// dimensions. `None` for anything else, including a member whose shape
    /// is registered (the general path answers it).
    /// §20.7: an array query answered from a type's dimensions — a signed
    /// `int`, or x for a dimension the type does not have.
    pub(super) fn type_query_value(
        sn: &str,
        q: &super::elaborate::TypeQueryDims,
        dim: usize,
    ) -> Value {
        let Some(r) = super::elaborate::type_query_bound(sn, q, dim) else {
            let mut xv = Value::new(32);
            xv.is_signed = true;
            return xv;
        };
        let mut rv = Value::from_u64((r as u64) & 0xFFFF_FFFF, 32);
        rv.is_signed = true;
        rv
    }

    /// §20.7, §7.4.5: the dimensions of an array-query operand read from its
    /// DECLARED type — unpacked first, then packed — for an operand whose
    /// storage registers no packed shape: a class property (`m`, `this.m`,
    /// `o.m`) or a member of a subroutine formal or local struct (`a.w`). A
    /// multi-dimensional packed variable there is stored as one flattened
    /// vector, so the queries reported the flattened width (`$size(a.wdata)`
    /// 131584 for `bit [256:0][511:0]`, not 257). A bare design variable is
    /// left to its registered shape. `None` when a step of the path is
    /// unknown or carries a select, or an inner step has an unpacked
    /// dimension.
    #[cold]
    #[inline(never)]
    pub(super) fn query_operand_decl_dims(
        &self,
        arg: &Expression,
    ) -> Option<super::elaborate::TypeQueryDims> {
        let (dt, mut udims) = self.operand_path_decl(arg)?;
        if let DataType::TypeReference { name, .. } = &dt
            && self.module.classes.contains_key(&name.name.name)
        {
            return None;
        }
        let inner = super::elaborate::type_query_dims_of(
            &dt,
            Some(&self.module.parameters),
            Some(&self.module.typedefs),
            Some(&self.module.typedef_types),
        );
        let unpacked = udims.len();
        udims.extend(inner.dims);
        Some(super::elaborate::TypeQueryDims {
            dims: udims,
            unpacked,
            whole: inner.whole,
            is_string: inner.is_string,
        })
    }

    /// §11.6: walk a plain path using declarations only, even when
    /// an intermediate class handle is null.
    pub(super) fn operand_path_decl(&self, arg: &Expression) -> Option<(DataType, Vec<(i64, i64)>)> {
        fn path<'e>(e: &'e Expression, out: &mut Vec<&'e str>) -> Option<()> {
            match &e.kind {
                ExprKind::Ident(h) => {
                    for s in &h.path {
                        if !s.selects.is_empty() {
                            return None;
                        }
                        out.push(s.name.name.as_str());
                    }
                    Some(())
                }
                ExprKind::This => {
                    out.push("this");
                    Some(())
                }
                ExprKind::MemberAccess(bx_member_access1) => {let (expr, member) = (&bx_member_access1.expr, &bx_member_access1.member);
                    path(expr, out)?;
                    out.push(member.name.as_str());
                    Some(())
                }
                _ => None,
            }
        }
        let mut segs: Vec<&str> = Vec::new();
        path(arg, &mut segs)?;
        let (first, rest) = segs.split_first()?;
        let (mut dt, mut udims) = if *first == "this" {
            let ctx = self.class_context_stack.last()?.as_deref()?;
            (Self::class_type_ref(ctx), Vec::new())
        } else {
            let (dt, udims, is_prop) = self.query_root_decl_type(first)?;
            if rest.is_empty() && !is_prop {
                return None;
            }
            (dt.into_owned(), udims)
        };
        for seg in rest {
            if !udims.is_empty() {
                return None;
            }
            (dt, udims) = self.member_decl_type(&dt, seg)?;
        }
        Some((dt, udims))
    }

    /// §7.4.5, §20.7 (#1805): walk the declared types of an array-query operand
    /// through selects and class/struct member steps (e.g. `h.ia[1].tail`,
    /// `holder::sa[1].tail`, `holder::one.tail`, `this.ia[1].tail`, `ia[1].tail`).
    /// Returns `(element_dt, fixed_unpacked_dims)` when the walk traverses at
    /// least one struct member below the root, ends at a non-class type, and
    /// every remaining unpacked dimension is fixed.
    pub(super) fn operand_decl_walk(
        &self,
        arg: &Expression,
    ) -> Option<(DataType, Vec<(i64, i64)>)> {
        self.operand_decl_walk_impl(arg, false)
    }

    /// Peel one leading packed dimension from `dt` when an index consumes a
    /// packed array or vector dimension during a declaration-only walk
    /// (§7.4.1, §20.7).
    fn peel_leading_packed_dim(&self, dt: &DataType) -> Option<DataType> {
        if let Some(su) = self.packed_struct_with_dims(dt)
            && !su.dimensions.is_empty()
        {
            let mut out = su.into_owned();
            out.dimensions.remove(0);
            return Some(DataType::Struct(out));
        }
        let mut cur = dt;
        for _ in 0..16 {
            match cur {
                DataType::TypeReference {
                    name,
                    dimensions,
                    type_args,
                    span,
                } => {
                    if !dimensions.is_empty() {
                        let mut dims = dimensions.clone();
                        dims.remove(0);
                        return Some(DataType::TypeReference {
                            name: name.clone(),
                            dimensions: dims,
                            type_args: type_args.clone(),
                            span: *span,
                        });
                    }
                    let next = if name.has_scope() {
                        super::elaborate::lookup_scoped_type(name, &self.module.typedef_types)?
                    } else {
                        self.module.typedef_types.get(&name.name.name)?
                    };
                    if matches!(next, DataType::Void(_)) {
                        return None;
                    }
                    cur = next;
                }
                DataType::IntegerVector {
                    kind,
                    signing,
                    dimensions,
                    span,
                } => {
                    if dimensions.is_empty() {
                        return None;
                    }
                    let mut dims = dimensions.clone();
                    dims.remove(0);
                    return Some(DataType::IntegerVector {
                        kind: *kind,
                        signing: *signing,
                        dimensions: dims,
                        span: *span,
                    });
                }
                DataType::Implicit {
                    signing,
                    dimensions,
                    span,
                } => {
                    if dimensions.is_empty() {
                        return None;
                    }
                    let mut dims = dimensions.clone();
                    dims.remove(0);
                    return Some(DataType::Implicit {
                        signing: *signing,
                        dimensions: dims,
                        span: *span,
                    });
                }
                _ => return None,
            }
        }
        None
    }

    fn operand_decl_walk_impl(
        &self,
        arg: &Expression,
        allow_packed: bool,
    ) -> Option<(DataType, Vec<(i64, i64)>)> {
        enum Step<'a> {
            Field(&'a str),
            Select,
        }
        let mut steps: Vec<Step<'_>> = Vec::new();
        let mut cur = arg;
        let root_name: Option<&str>;
        let mut root_is_this = false;
        loop {
            match &cur.kind {
                ExprKind::Paren(inner) => cur = inner,
                ExprKind::Index { expr, .. } => {
                    steps.push(Step::Select);
                    cur = expr;
                }
                ExprKind::MemberAccess(bx_member_access2) => {let (expr, member) = (&bx_member_access2.expr, &bx_member_access2.member);
                    steps.push(Step::Field(member.name.as_str()));
                    cur = expr;
                }
                ExprKind::This => {
                    root_is_this = true;
                    root_name = None;
                    break;
                }
                ExprKind::Ident(h) if !h.path.is_empty() => {
                    for seg in h.path[1..].iter().rev() {
                        for _ in &seg.selects {
                            steps.push(Step::Select);
                        }
                        steps.push(Step::Field(seg.name.name.as_str()));
                    }
                    for _ in &h.path[0].selects {
                        steps.push(Step::Select);
                    }
                    if h.root.is_none() && h.path[0].name.name == "this" {
                        root_is_this = true;
                        root_name = None;
                    } else {
                        root_name = Some(h.path[0].name.name.as_str());
                    }
                    break;
                }
                _ => return None,
            }
        }
        steps.reverse();
        if steps.is_empty() {
            return None;
        }
        let mut cur_dt: Option<DataType> = None;
        let mut cur_class: Option<String> = None;
        let mut cur_dims: Vec<Option<(i64, i64)>> = Vec::new();
        if root_is_this {
            let ctx = self
                .this_stack
                .last()
                .copied()
                .flatten()
                .and_then(|h| {
                    self.heap
                        .get(h)
                        .and_then(|o| o.as_ref())
                        .map(|i| i.class_name.to_string())
                })
                .or_else(|| self.class_context_stack.last().cloned().flatten())?;
            cur_class = Some(ctx);
        } else {
            let r = root_name?;
            let in_frame = self.name_in_method_frame(r);
            if in_frame {
                if let Some(c) = self.local_class_type_of(r) {
                    cur_class = Some(c);
                } else if let Some(t) = self.local_typedef_type_of(r)
                    && let Some(dt) = self.module.typedef_types.get(&t)
                {
                    cur_dt = Some(dt.clone());
                } else if let Some(dt) = self.module.var_decl_types.get(r) {
                    cur_dt = Some(dt.clone());
                }
            }
            if cur_class.is_none() && cur_dt.is_none() && !in_frame {
                let ctx = self
                    .this_stack
                    .last()
                    .copied()
                    .flatten()
                    .and_then(|h| {
                        self.heap
                            .get(h)
                            .and_then(|o| o.as_ref())
                            .map(|i| i.class_name.to_string())
                    })
                    .or_else(|| self.class_context_stack.last().cloned().flatten());
                if let Some(cn) = ctx
                    && let Some((dt, dims)) = self.class_member_walk_type(&cn, r)
                {
                    cur_dt = Some(dt);
                    cur_dims = dims;
                }
            }
            if cur_class.is_none() && cur_dt.is_none() {
                if self.module.classes.contains_key(r) {
                    cur_class = Some(r.to_string());
                } else if let Some(c) = self.var_class_types.get(r) {
                    cur_class = Some(c.clone());
                } else if let Some(dt) = self.module.var_decl_types.get(r) {
                    cur_dt = Some(dt.clone());
                    if let Some(dd) = self.module.unpacked_decl_dims.get(r) {
                        cur_dims = dd.iter().copied().map(Some).collect();
                    } else if self.module.dynamic_arrays.contains(r)
                        || self.module.queue_vars.contains(r)
                        || self.is_associative_array(r)
                    {
                        cur_dims = vec![None];
                    } else if let Some(&(lo, hi, _)) = self.module.arrays.get(r) {
                        let pair = if self.module.descending_arrays.contains(r) {
                            (hi, lo)
                        } else {
                            (lo, hi)
                        };
                        cur_dims = vec![Some(pair)];
                    }
                } else if let Some(hd) = self.eval_ident_handle(r).filter(|&h| h != 0)
                    && let Some(inst) = self.heap.get(hd).and_then(|o| o.as_ref())
                {
                    cur_class = Some(inst.class_name.to_string());
                } else {
                    return None;
                }
            }
        }
        let mut saw_struct_member = false;
        for step in steps {
            match step {
                Step::Select => {
                    if !cur_dims.is_empty() {
                        cur_dims.remove(0);
                    } else if allow_packed
                        && let Some(next_dt) = cur_dt
                            .as_ref()
                            .and_then(|dt| self.peel_leading_packed_dim(dt))
                    {
                        cur_dt = Some(next_dt);
                    } else {
                        return None;
                    }
                }
                Step::Field(fname) => {
                    if !cur_dims.is_empty() {
                        return None;
                    }
                    if cur_class.is_none()
                        && let Some(DataType::TypeReference { name, .. }) = cur_dt.as_ref()
                    {
                        let base = name
                            .name
                            .name
                            .split('#')
                            .next()
                            .unwrap_or(&name.name.name);
                        if self.module.classes.contains_key(base) {
                            cur_class = Some(base.to_string());
                        }
                    }
                    if let Some(cn) = cur_class.take() {
                        let (pdt, pdims) = self.class_member_walk_type(&cn, fname)?;
                        cur_dt = Some(pdt);
                        cur_dims = pdims;
                    } else {
                        let (mdt, mdims) = {
                            let dt = cur_dt.as_ref()?;
                            let su = match self.resolve_dt_ref(dt) {
                                DataType::Struct(su) if Self::spreads_member_wise(su) => {
                                    std::borrow::Cow::Borrowed(su)
                                }
                                _ if allow_packed => {
                                    let su = self.packed_struct_with_dims(dt)?;
                                    if !su.dimensions.is_empty() {
                                        return None;
                                    }
                                    su
                                }
                                _ => return None,
                            };
                            su.members.iter().find_map(|m| {
                                m.declarators
                                    .iter()
                                    .find(|d| d.name.name == fname)
                                    .map(|d| (m.data_type.clone(), d.dimensions.clone()))
                            })?
                        };
                        let eff = self.member_dims(&mdt, &mdims);
                        let dims: Vec<Option<(i64, i64)>> = eff
                            .iter()
                            .map(|d| self.fixed_dim_bounds(d))
                            .collect();
                        cur_dt = Some(mdt);
                        cur_dims = dims;
                        saw_struct_member = true;
                    }
                }
            }
        }
        if !saw_struct_member {
            return None;
        }
        let dt = cur_dt?;
        if let DataType::TypeReference { name, .. } = &dt
            && self.module.classes.contains_key(&name.name.name)
        {
            return None;
        }
        let mut fixed_udims = Vec::with_capacity(cur_dims.len());
        for d in cur_dims {
            fixed_udims.push(d?);
        }
        Some((dt, fixed_udims))
    }

    fn name_in_method_frame(&self, name: &str) -> bool {
        let frames = match self.method_local_base.last() {
            Some(&base) => self.local_stack.get(base..).unwrap_or(&[]),
            None => &self.local_stack[..],
        };
        let marker = format!("{name}.");
        frames
            .iter()
            .rev()
            .any(|m| m.contains_key(name) || m.contains_key(marker.as_str()))
    }

    fn class_member_walk_type(
        &self,
        cn: &str,
        prop: &str,
    ) -> Option<(DataType, Vec<Option<(i64, i64)>>)> {
        let mut cur: Option<&str> = Some(cn);
        for _ in 0..64 {
            let c = cur?;
            let cd = self
                .module
                .classes
                .get(c)
                .or_else(|| self.module.classes.get(c.split('#').next().unwrap_or(c)))?;
            let static_coll = cd.static_collections.iter().any(|(n, ..)| n == prop);
            let static_fixed = cd
                .static_fixed_arrays
                .iter()
                .find(|(n, ..)| n == prop)
                .map(|(_, lo, hi, _)| (*lo, *hi));
            if let Some(dt) = cd.property_types.get(prop) {
                let dims: Vec<Option<(i64, i64)>> =
                    if let Some((d, _, _)) = cd.array_of_coll_properties.get(prop) {
                        let mut v: Vec<Option<(i64, i64)>> =
                            d.iter().map(|&(lo, hi)| Some((lo, hi))).collect();
                        v.push(None);
                        v
                    } else if let Some(d) = cd.param_sized_props.get(prop) {
                        d.iter().map(|dim| self.fixed_dim_bounds(dim)).collect()
                    } else if let Some((d, _)) = cd.array_nd_properties.get(prop) {
                        d.iter().map(|&(l, r)| Some((l, r))).collect()
                    } else if let Some(&(lo, hi, _)) = cd.array_properties.get(prop) {
                        vec![Some((lo, hi))]
                    } else if let Some((lo, hi)) = static_fixed {
                        vec![Some((lo, hi))]
                    } else if cd.queue_properties.contains_key(prop)
                        || cd.assoc_properties.contains_key(prop)
                        || static_coll
                    {
                        vec![None]
                    } else {
                        Vec::new()
                    };
                return Some((dt.clone(), dims));
            }
            cur = cd.extends.as_deref();
        }
        None
    }

    /// §7.4.5, §20.7 (#1805): `TypeQueryDims` for an unpacked-array member of
    /// a struct element reached through a class array or static struct property.
    #[cold]
    #[inline(never)]
    pub(super) fn query_elem_member_decl_dims(
        &self,
        arg: &Expression,
    ) -> Option<super::elaborate::TypeQueryDims> {
        let (dt, mut udims) = self.operand_decl_walk_impl(arg, true)?;
        let inner = super::elaborate::type_query_dims_of(
            &dt,
            Some(&self.module.parameters),
            Some(&self.module.typedefs),
            Some(&self.module.typedef_types),
        );
        let unpacked = udims.len();
        udims.extend(inner.dims);
        Some(super::elaborate::TypeQueryDims {
            dims: udims,
            unpacked,
            whole: inner.whole,
            is_string: inner.is_string,
        })
    }

    /// Total bit width of a scalar, packed, or unpacked-struct element type
    /// for `$bits` (§20.6.2, #1805).
    pub(super) fn struct_or_type_bits(&mut self, dt: &DataType) -> u64 {
        if let Some(su) = self.unpacked_struct_of(dt) {
            let fields = self.struct_leaf_layout("X", &su);
            return fields.iter().map(|(_, _, w, _)| *w as u64).sum();
        }
        super::elaborate::resolve_type_width(
            dt,
            Some(&self.module.parameters),
            Some(&self.module.typedefs),
        ) as u64
    }

    /// A `TypeReference` naming class `cn`.
    pub(super) fn class_type_ref(cn: &str) -> DataType {
        let span = crate::ast::Span::dummy();
        DataType::TypeReference {
            name: Box::new(crate::ast::types::TypeName {
                scopes: Vec::new(),
                name: crate::ast::Identifier {
                    name: cn.to_string(),
                    span,
                },
                span,
                bound: Default::default(),
            }),
            dimensions: Vec::new(),
            type_args: Vec::new(),
            span,
        }
    }

    /// A `TypeReference` naming `tn`, splitting any `a::b::c` qualifiers into
    /// `scopes` so `lookup_scoped_type` finds qualified package or class types.
    pub(super) fn scoped_type_ref(tn: &str) -> DataType {
        if !tn.contains("::") {
            return Self::class_type_ref(tn);
        }
        let span = crate::ast::Span::dummy();
        let mut parts = tn.split("::").collect::<Vec<_>>();
        let leaf = parts.pop().unwrap_or(tn);
        let scopes = parts
            .into_iter()
            .map(|s| crate::ast::types::TypeScope {
                name: crate::ast::Identifier {
                    name: s.to_string(),
                    span,
                },
                type_args: Vec::new(),
            })
            .collect();
        DataType::TypeReference {
            name: Box::new(crate::ast::types::TypeName {
                scopes,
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
        }
    }

    /// The declared type and unpacked dimensions of the variable `name`
    /// heading an array-query operand (see `query_operand_decl_dims`): a
    /// formal or local of the running subroutine, else a property of the
    /// method's class (flagged `true`), else a design variable.
    pub(super) fn query_root_decl_type(
        &self,
        name: &str,
    ) -> Option<(std::borrow::Cow<'_, DataType>, Vec<(i64, i64)>, bool)> {
        use std::borrow::Cow;
        let frames = match self.method_local_base.last() {
            Some(&base) => self.local_stack.get(base..).unwrap_or(&[]),
            None => &self.local_stack[..],
        };
        let marker = format!("{}.", name);
        let in_frame = frames
            .iter()
            .rev()
            .any(|m| m.contains_key(name) || m.contains_key(marker.as_str()));
        if in_frame {
            if let Some(t) = self.local_typedef_type_of_ref(name) {
                let dt = self.module.typedef_types.get(t)?;
                return Some((Cow::Borrowed(dt), Vec::new(), false));
            }
            if let Some(c) = self.local_class_type_of(name) {
                return Some((Cow::Owned(Self::class_type_ref(&c)), Vec::new(), false));
            }
        } else if let Some(Some(ctx)) = self.class_context_stack.last()
            && let Some((dt, udims)) = self.class_property_decl_type(ctx, name)
        {
            return Some((Cow::Owned(dt), udims, true));
        }
        if let Some(dt) = self.module.var_decl_types.get(name) {
            return Some((Cow::Borrowed(dt), Vec::new(), false));
        }
        self.var_class_types
            .get(name)
            .map(|c| (Cow::Owned(Self::class_type_ref(c)), Vec::new(), false))
    }

    /// The declared type and unpacked dimensions of member `seg` of a value
    /// of type `dt`: a property of a class, or a member of a struct.
    /// `O(dims.len())` declared `(left, right)` bounds of fixed unpacked
    /// dimensions, without materializing per-element index vectors.
    pub(super) fn fixed_dim_bounds(&self, dim: &crate::ast::types::UnpackedDimension) -> Option<(i64, i64)> {
        use crate::ast::types::UnpackedDimension as UD;
        let dims = super::elaborate::normalize_unpacked_dims(
            std::slice::from_ref(dim),
            &self.module.parameters,
            &self.module.typedef_types,
        );
        let p = Some(&self.module.parameters);
        match dims.first()? {
            UD::Expression { expr, .. } => {
                match super::elaborate::const_eval_i64_with_params(expr, p) {
                    Some(n) if n > 0 => Some((0, n - 1)),
                    _ => None,
                }
            }
            UD::Range { left, right, .. } => {
                let l = super::elaborate::const_eval_i64_with_params(left, p)?;
                let r = super::elaborate::const_eval_i64_with_params(right, p)?;
                Some((l, r))
            }
            _ => None,
        }
    }

    pub(super) fn member_dim_bounds(
        &self,
        dims: &[crate::ast::types::UnpackedDimension],
    ) -> Option<Vec<(i64, i64)>> {
        if dims.is_empty() {
            return None;
        }
        let mut out = Vec::with_capacity(dims.len());
        for d in dims {
            out.push(self.fixed_dim_bounds(d)?);
        }
        Some(out)
    }

    pub(super) fn member_decl_type(
        &self,
        dt: &DataType,
        seg: &str,
    ) -> Option<(DataType, Vec<(i64, i64)>)> {
        if let DataType::TypeReference { name, .. } = dt {
            let cn = name.name.name.as_str();
            let base = cn.split('#').next().unwrap_or(cn);
            if self.module.classes.contains_key(base) {
                return self.class_property_decl_type(base, seg);
            }
        }
        let DataType::Struct(su) = self.resolve_dt_ref(dt) else {
            return None;
        };
        let (mdt, dims) = su.members.iter().find_map(|m| {
            m.declarators
                .iter()
                .find(|md| md.name.name == seg)
                .map(|md| (m.data_type.clone(), md.dimensions.clone()))
        })?;
        let udims = if dims.is_empty() {
            Vec::new()
        } else {
            self.member_dim_bounds(&dims)?
        };
        Some((mdt, udims))
    }

    /// The declared type and (left, right) fixed unpacked dimensions of property
    /// `prop` of class `cn` or an ancestor; `None` for a queue, dynamic, associative or
    /// parameter-sized property.
    pub(super) fn class_property_decl_type(
        &self,
        cn: &str,
        prop: &str,
    ) -> Option<(DataType, Vec<(i64, i64)>)> {
        let mut cur = Some(cn);
        let mut guard = 0;
        while let Some(c) = cur {
            guard += 1;
            if guard > 64 {
                return None;
            }
            let cd = self.module.classes.get(c)?;
            if cd.properties.contains_key(prop) {
                if cd.queue_properties.contains_key(prop)
                    || cd.assoc_properties.contains_key(prop)
                    || cd.array_of_coll_properties.contains_key(prop)
                    || cd.param_sized_props.contains_key(prop)
                    || cd.static_collections.iter().any(|(n, ..)| n == prop)
                    || cd.prop_coll_shapes.contains_key(prop)
                {
                    return None;
                }
                let udims = if let Some((shape, _)) = cd.array_nd_properties.get(prop) {
                    shape.clone()
                } else if let Some(&(lo, hi, _)) = cd.array_properties.get(prop) {
                    vec![(lo, hi)]
                } else if let Some((shape, _)) = cd.static_nd_arrays.get(prop) {
                    // §8.9: static array properties have their own tables.
                    shape.clone()
                } else if let Some(&(_, lo, hi, _)) =
                    cd.static_fixed_arrays.iter().find(|(n, ..)| n == prop)
                {
                    vec![(lo, hi)]
                } else {
                    Vec::new()
                };
                // §7.4.2: those tables hold (low, high); a descending
                // dimension keeps its declared direction here.
                let udims = match cd.array_prop_decl_dims.get(prop) {
                    Some(dims) if dims.len() == udims.len() => dims.clone(),
                    _ => udims,
                };
                return Some((cd.property_types.get(prop)?.clone(), udims));
            }
            cur = cd.extends.as_deref();
        }
        None
    }

    pub(super) fn member_array_query(
        &mut self,
        sn: &str,
        arg: &Expression,
        dim: usize,
    ) -> Option<Value> {
        match &arg.kind {
            ExprKind::Index { .. } => { },
            ExprKind::MemberAccess(_bx_member_access3) => { }
            ExprKind::Ident(h) if h.path.len() >= 2 => {}
            _ => return None,
        }
        if !Self::expr_root_first_seg(arg).is_some_and(|r| self.struct_root_possible(r)) {
            return None;
        }
        let flat = self.flat_member_name(arg)?;
        if !flat.contains('.') || self.has_fixed_array_dims(&flat) {
            return None;
        }
        let (_, bounds) = self.flat_path_dim_bounds(&flat)?;
        let &(left, right) = bounds?.get(dim.checked_sub(1)?)?;
        let (lo, hi) = (left.min(right), left.max(right));
        let result = match sn {
            "$left" => left,
            "$right" => right,
            "$low" => lo,
            "$high" => hi,
            "$size" => hi - lo + 1,
            "$increment" => {
                if left >= right {
                    1
                } else {
                    -1
                }
            }
            _ => return None,
        };
        let mut rv = Value::from_u64((result as u64) & 0xFFFF_FFFF, 32);
        rv.is_signed = true;
        Some(rv)
    }

    /// Every element of a member with fixed unpacked dimensions, as one index
    /// tuple each, in element order (last dimension varying fastest) — the
    /// cartesian product of [`member_dim_indices`].
    pub(super) fn member_elem_indices(
        &self,
        dims: &[crate::ast::types::UnpackedDimension],
    ) -> Option<Vec<Vec<i64>>> {
        self.member_dim_indices(dims)
            .map(|lists| Self::cartesian_indices(&lists))
    }

    /// Cheap gate for the member-wise struct paths that must flatten a name
    /// first: can a variable whose name (or instance-local last segment, or
    /// leading scope segment) is `root` hold an UNPACKED struct — itself, as
    /// an array / queue / associative element, or as a block-local? One hash
    /// probe, so the ordinary element selects and nonblocking assignments of
    /// a design pay nothing for the struct handling.
    pub(super) fn struct_root_possible(&mut self, root: &str) -> bool {
        if !self.struct_root_names_built {
            self.struct_root_names_built = true;
            let names: Vec<String> = self
                .module
                .var_decl_types
                .iter()
                .filter(|(_, dt)| {
                    matches!(self.resolve_dt_ref(dt),
                        DataType::Struct(su) if Self::spreads_member_wise(su))
                })
                .map(|(n, _)| n.clone())
                .collect();
            for n in names {
                self.note_struct_root(&n);
            }
        }
        self.struct_root_names.contains(root)
    }

    /// Record `name` for `struct_root_possible`: the full name, its first
    /// segment and its last segment (an instance-local variable is written
    /// under its bare name inside the instance).
    pub(super) fn note_struct_root(&mut self, name: &str) {
        let first = name.split(['.', '[']).next().unwrap_or(name);
        let last = name.rsplit('.').next().unwrap_or(name);
        let last = last.split('[').next().unwrap_or(last);
        for n in [name, first, last] {
            if !self.struct_root_names.contains(n) {
                self.struct_root_names.insert(n.to_string());
            }
        }
    }

    /// Does any unpacked struct type of the design have a member with two or
    /// more unpacked dimensions? Only such a member has element leaves that
    /// `struct_member_elem_leaf` must find, so a design without one skips
    /// that name flattening entirely. Computed once over the declared
    /// variable, typedef and class-property types; a block-local struct of
    /// a new anonymous type updates it through `note_struct_type`.
    #[inline]
    pub(super) fn multidim_members_possible(&mut self) -> bool {
        match self.multidim_members {
            Some(b) => b,
            None => self.compute_multidim_members(),
        }
    }

    #[cold]
    pub(super) fn compute_multidim_members(&mut self) -> bool {
        let found = self
            .module
            .var_decl_types
            .values()
            .chain(self.module.typedef_types.values())
            .chain(
                self.module
                    .classes
                    .values()
                    .flat_map(|c| c.property_types.values()),
            )
            .any(|dt| self.dt_has_multidim_member(dt, 0));
        self.multidim_members = Some(found);
        found
    }

    /// `multidim_members_possible` bookkeeping for a type declared at run
    /// time (a block-local struct).
    pub(super) fn note_struct_type(&mut self, dt: &DataType) {
        if self.multidim_members == Some(false) && self.dt_has_multidim_member(dt, 0) {
            self.multidim_members = Some(true);
        }
    }

    pub(super) fn dt_has_multidim_member(&self, dt: &DataType, depth: u32) -> bool {
        if depth > 8 {
            return false;
        }
        let DataType::Struct(su) = self.resolve_dt_ref(dt) else {
            return false;
        };
        su.members.iter().any(|m| {
            m.declarators.iter().any(|d| d.dimensions.len() >= 2)
                || self.dt_has_multidim_member(&m.data_type, depth + 1)
        })
    }

    /// The first path segment of the identifier at the root of a
    /// member/index chain (`s` in `s.mm[1][0]`, `arr` in `arr[2].x`).
    pub(crate) fn expr_root_first_seg(e: &Expression) -> Option<&str> {
        match &e.kind {
            ExprKind::Ident(h) => h.path.first().map(|s| s.name.name.as_str()),
            ExprKind::MemberAccess(bx_member_access4) => {let expr = &bx_member_access4.expr;
                Self::expr_root_first_seg(expr)
             },
            ExprKind::Index { expr, .. } => {
                Self::expr_root_first_seg(expr)
             }
            _ => None,
        }
    }

    /// `[i][j]...` for an element index tuple — the key suffix of a member
    /// element's leaf.
    pub(super) fn index_suffix(tup: &[i64]) -> String {
        let mut s = String::with_capacity(tup.len() * 4);
        for &i in tup {
            s.push('[');
            Self::push_i64(&mut s, i);
            s.push(']');
        }
        s
    }

    /// §6.11.3, §7.2, §10.7, §13.4.1 (#1822): registered signedness of a
    /// block-local unpacked struct leaf stored directly in `signals` (with a
    /// `widths` entry, not in `signal_name_to_id`, not a call-frame leaf, not
    /// real or string).
    pub(super) fn local_struct_leaf_signed(&self, flat: &str, val: &Value) -> Option<bool> {
        if val.is_real
            || self.signal_name_to_id.contains_key(flat)
            || !flat.contains('.')
            || self.local_stack.last().is_some_and(|f| f.contains_key(flat))
            || self.real_signals.contains(flat)
            || self.string_signals.contains(flat)
            || self.member_cell_is_string(flat)
        {
            return None;
        }
        self.widths.get(flat)?;
        let cur = self.sig_get(flat)?;
        if cur.is_real {
            return None;
        }
        Some(self.signed_signals.contains(flat))
    }

    /// Write one flattened leaf, honouring the declared width / signedness /
    /// real-ness when the signal is registered. An associative-array element
    /// has no pre-registered signal, so it is created at its natural width.
    pub(super) fn write_leaf_by_name(&mut self, flat: &str, val: Value) {
        if let Some(&id) = self.signal_name_to_id.get(flat) {
            let width = self.signal_widths[id];
            let mut resized = if self.signal_real[id] {
                if val.is_real {
                    val
                } else {
                    Value::from_f64(val.to_f64())
                }
            } else if val.is_real {
                Self::real_to_int(val.to_f64(), width)
            } else if self.member_text_overflows(flat, width, &val) {
                // §6.16: a `string` member keeps a longer text whole.
                val
            } else {
                val.resize(width)
            };
            resized.is_signed = self.signal_signed[id];
            self.set_signal_value_by_name(flat, resized);
            return;
        }
        let mut val = self.fit_coll_elem_leaf(flat, val);
        if let Some(signed) = self.local_struct_leaf_signed(flat, &val) {
            val.is_signed = signed;
        }
        self.set_signal_value_by_name(flat, val);
    }

    // =====================================================================
    // IEEE 1800-2017 §18.4 — aggregate CLASS properties
    //
    // A class property whose type is a struct/union needs its members to be
    // reachable both from OUTSIDE (`bus.packed_struct_inst.payload`) and from
    // INSIDE the class (a bare `packed_struct_inst.payload` in a constraint).
    // Class properties live in `heap[h].properties` (a name → Value map), not
    // in the signal table, so the ordinary struct paths — which key off flat
    // signal names — never reached them: reads returned X and the constraint
    // solver had nothing to pin.
    //
    // §18.4 also fixes the SEMANTICS: a packed struct/union is a raw integral
    // type, so its members alias bit slices of ONE value (a union's members
    // all alias offset 0), and "the rules in 18.3 restricting the random
    // values of an enum variable shall not apply" to an enum member of one.
    // An UNPACKED struct is solved member by member, each member its own cell.
    // =====================================================================

    /// Split `e` into its receiver expression and trailing member name,
    /// accepting BOTH parse shapes: `MemberAccess{Ident(a), b}` (what a
    /// constraint body produces) and a flattened `Ident([a, b])`.
    pub(super) fn split_trailing_member(e: &Expression) -> Option<(Expression, String)> {
        match &e.kind {
            ExprKind::MemberAccess(bx_member_access5) => {let (expr, member) = (&bx_member_access5.expr, &bx_member_access5.member);
                Some(((**expr).clone(), member.name.clone()))
            }
            ExprKind::Ident(h) if h.path.len() >= 2 => {
                if h.path.iter().any(|s| !s.selects.is_empty()) {
                    return None;
                }
                let mut base = h.clone();
                let last = base.path.pop()?;
                base.cached_signal_id = crate::ast::cache::SignalCache::new(None);
                base.cached_resolved_name = crate::ast::cache::NameCache::new();
                Some((
                    Expression {
                        kind: ExprKind::Ident(Box::new(*base)),
                        span: e.span,
                        cached_width: crate::ast::cache::WidthCache::new(None),
                    },
                    last.name.name,
                ))
            }
            _ => None,
        }
    }

    /// Resolve a receiver expression to the `(handle, property)` pair it names:
    /// a bare `prop` inside a class method/constraint (implicit `this`), or an
    /// `<obj>.prop` access from outside.
    /// A packed integer vector whose every dimension is a literal range
    /// (`[15:0]`, not `[W-1:0]`): its width is known without any parameter
    /// or class type-argument lookup. A scalar `bit`/`logic`/`reg` (no
    /// dimension) is one bit wide (§6.11): a class-method formal `bit a`
    /// bound to the literal `1` kept the actual's 32 bits, so `%b` printed
    /// 32 digits and `a` given 2 read nonzero (#272).
    pub(super) fn packed_dims_are_literal(dt: &DataType) -> bool {
        use crate::ast::types::PackedDimension;
        match dt {
            DataType::Implicit { dimensions, .. } if dimensions.is_empty() => false,
            DataType::IntegerVector { dimensions, .. } | DataType::Implicit { dimensions, .. } => {
                dimensions.iter().all(|d| match d {
                    PackedDimension::Range { left, right, .. } => {
                        matches!(left.kind, ExprKind::Number(_))
                            && matches!(right.kind, ExprKind::Number(_))
                    }
                    PackedDimension::Unsized(_) => false,
                })
            }
            _ => false,
        }
    }

    /// Superset of the property names `class_prop_struct` can answer for: a
    /// declared (or typedef-resolved) struct type, or a type-parameter type
    /// whose binding may be a struct. Class and typedef tables are fixed at
    /// run time, so any other name is never a struct property and its
    /// receiver need not be evaluated to find that out.
    pub(super) fn struct_prop_name_possible(&self, prop: &str) -> bool {
        let set = self.struct_capable_names();
        !set.is_empty() && set.contains(prop)
    }

    pub(super) fn struct_capable_names(&self) -> &HashSet<String> {
        self.struct_capable_prop_names.get_or_init(|| {
            let mut set: HashSet<String> = HashSet::default();
            for cd in self.module.classes.values() {
                for (name, dt) in cd.property_types.iter() {
                    // A static of a class-local struct typedef (`typedef
                    // struct {..} e_t; static e_t one;` in a parameterized
                    // class) through the class chain first.
                    let dt = if cd.static_properties.contains(name) {
                        self.class_prop_decl_type(cd, name).unwrap_or(dt)
                    } else {
                        dt
                    };
                    let dt = Self::resolve_type_ref(dt, &self.module.typedef_types);
                    if matches!(dt, DataType::Struct(_)) {
                        set.insert(name.clone());
                    }
                }
                for (name, sig) in cd.properties.iter() {
                    let Some(tn) = sig.type_name.as_ref() else {
                        continue;
                    };
                    let capable = cd.type_param_names.contains(tn)
                        || self
                            .module
                            .typedef_types
                            .get(tn.as_str())
                            .is_some_and(|dt| {
                                matches!(
                                    Self::resolve_type_ref(dt, &self.module.typedef_types),
                                    DataType::Struct(_)
                                )
                            });
                    if capable {
                        set.insert(name.clone());
                    }
                }
            }
            set
        })
    }

    /// §7.2: could `member` name a member of an unpacked struct whose own
    /// type is an unpacked struct (`inner` of `arr[k].inner`)? The cheap gate
    /// in front of the whole-struct copy of such a member: the design's
    /// struct types are fixed at run time, so the set is built once.
    pub(super) fn struct_member_name_possible(&self, member: &str) -> bool {
        self.struct_member_names().0.contains(member)
    }

    /// §7.2, §7.4: could `member` name a member of an unpacked struct that
    /// has unpacked dimensions?
    pub(super) fn struct_array_member_possible(&self, member: &str) -> bool {
        self.struct_member_names().1.contains(member)
    }

    /// The names of the members of unpacked structs that are unpacked
    /// structs, and of those that have unpacked dimensions.
    fn struct_member_names(&self) -> &(HashSet<String>, HashSet<String>) {
        self.struct_member_names
            .get_or_init(|| {
                let mut set: HashSet<String> = HashSet::default();
                let mut arrays: HashSet<String> = HashSet::default();
                let mut work: Vec<DataType> = Vec::new();
                work.extend(self.module.typedef_types.values().cloned());
                work.extend(self.module.var_decl_types.values().cloned());
                for cd in self.module.classes.values() {
                    work.extend(cd.property_types.values().cloned());
                    work.extend(cd.typedef_targets.values().cloned());
                }
                let mut seen: HashSet<String> = HashSet::default();
                let mut budget = 65536usize;
                while let Some(dt) = work.pop() {
                    if budget == 0 {
                        break;
                    }
                    budget -= 1;
                    let Some(su) = self.unpacked_struct_of(&dt) else {
                        continue;
                    };
                    if !seen.insert(format!("{:?}", su.span)) {
                        continue;
                    }
                    for m in &su.members {
                        if self.unpacked_struct_of(&m.data_type).is_some() {
                            set.extend(m.declarators.iter().map(|d| d.name.name.clone()));
                        }
                        arrays.extend(
                            m.declarators
                                .iter()
                                .filter(|d| !self.member_dims(&m.data_type, &d.dimensions).is_empty())
                                .map(|d| d.name.name.clone()),
                        );
                        work.push(m.data_type.clone());
                    }
                }
                (set, arrays)
            })
    }

    /// Could `member` be a dynamic/queue/associative member of a struct some
    /// class property resolves to? The class/typedef tables are fixed at run
    /// time, so the answer is computed once.
    #[inline]
    pub(super) fn struct_coll_member_possible(&self, member: &str) -> bool {
        let names = self.struct_coll_member_names();
        !names.is_empty()
            && self.struct_coll_member_len_mask.get() & (1u64 << (member.len() & 63)) != 0
            && names.contains(member)
    }

    /// Whether any struct type declares a dynamic member at all — the gate
    /// every struct-collection path checks first.
    #[inline]
    pub(super) fn struct_colls_possible(&self) -> bool {
        !self.struct_coll_member_names().is_empty()
    }

    /// The set [`struct_coll_member_possible`] consults: member names that
    /// some reachable struct type declares with a dynamic/queue/associative
    /// dimension, nested structs included. The walk seeds from every class
    /// property's declared type and every named typedef — a type-parameter
    /// binding can only name a typedef (inline struct type arguments are not
    /// resolvable), and `resolve_dt_ref` resolves through exactly these
    /// tables, so the set is a sound superset of what the probe can match.
    #[inline]
    pub(super) fn struct_coll_member_names(&self) -> &HashSet<String> {
        match self.struct_coll_member_prop_names.get() {
            Some(set) => set,
            None => self.init_struct_coll_member_names(),
        }
    }
}
