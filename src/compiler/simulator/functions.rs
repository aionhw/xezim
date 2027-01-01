//! Simulator functions.

use super::*;
#[allow(unused_imports)]
use crate::{log_eprintln as eprintln, log_println as println};

impl Simulator {
    pub(super) fn fit_string_formal_arg(
        &mut self,
        dt: &DataType,
        dims_empty: bool,
        expr: &Expression,
        val: Value,
    ) -> Value {
        let is_string = dims_empty && !val.is_real && self.method_return_is_string(dt);
        self.fit_string_actual(is_string, expr, val)
    }

    pub(super) fn fit_string_actual(
        &mut self,
        is_string: bool,
        expr: &Expression,
        val: Value,
    ) -> Value {
        if is_string
            && !val.is_real
            && !matches!(&expr.kind, ExprKind::SystemCall(__z) if matches!(&**__z, SystemCallData { name, .. } if name == INTRA_SAVED_MARKER))
            && !self.operand_has_string_type(expr)
        {
            val.sv_string_strip_nul()
        } else {
            val
        }
    }

    /// Park the scope of a hierarchical call a compiled body delegates
    /// (`CallFreeFunction` with a scope): names resolve and `$time` scales
    /// in the callee's instance for the call, as in `exec_scoped_fn_call`.
    pub(super) fn enter_scoped_free_call(
        &mut self,
        scope: &str,
    ) -> (Option<String>, Option<String>) {
        let hint = self.name_resolve_hint.replace(Some(scope.to_string()));
        let ts = self.timescale_scope_override.replace(scope.to_string());
        (hint, ts)
    }

    /// Restore what `enter_scoped_free_call` parked.
    pub(super) fn exit_scoped_free_call(&mut self, saved: (Option<String>, Option<String>)) {
        *self.name_resolve_hint.borrow_mut() = saved.0;
        self.timescale_scope_override = saved.1;
    }

    /// Execute a function dispatched under a hierarchical key (`mm.f()`,
    /// `pif.f()`): §23.4 keeps the body's name resolution in the CALLEE's
    /// lexical home — `name_resolve_hint` parked for the body's duration —
    /// so bare event triggers and reads bind there, not in the caller.
    /// Mirrors the flat-Ident dispatch arm's save/restore discipline.
    pub(super) fn exec_scoped_fn_call(
        &mut self,
        fd: &FunctionDeclaration,
        args: &[Expression],
        joined: &str,
    ) -> Value {
        let scope = joined.rsplit_once('.').map(|(s, _)| s.to_string());
        let saved = self.name_resolve_hint.borrow().clone();
        if let Some(sc) = &scope {
            *self.name_resolve_hint.borrow_mut() = Some(sc.clone());
        }
        let saved_ts = self.timescale_scope_override.take();
        if let Some(_sc) = &scope {
            self.timescale_scope_override = scope.clone();
        }
        let r = self.exec_function_call(fd, args);
        self.timescale_scope_override = saved_ts;
        *self.name_resolve_hint.borrow_mut() = saved;
        r
    }

    /// Refcounted handle to a module-scope function declaration. Clones the
    /// AST at most once per name; every later call is a pointer copy. Returns
    /// `None` for a name this module does not declare, exactly like the map
    /// lookup it replaces.
    pub(super) fn fn_decl_rc(&mut self, name: &str) -> Option<std::rc::Rc<FunctionDeclaration>> {
        if let Some(rc) = self.fn_decl_cache.get(name) {
            return Some(rc.clone());
        }
        let mut fd = self.module.functions.get(name)?.clone();
        // §13.4/§23.6: only called declarations materialize a private body.
        // This cache has one lexical name, so memoized widths and resolved
        // signals can be enabled without contaminating shared elaboration ASTs.
        fd.items = crate::ast::cache::with_fresh_scope_caches(|| {
            let mut items = match self.module.materialize_function_body(name, &fd) {
                Some(mat) => mat.into_vec(),
                None => fd.items.to_vec(),
            };
            if self.module.deferred_function_bodies.contains_key(name)
                && !self.module.packages.is_empty()
            {
                let pkgs: std::collections::HashSet<String> =
                    self.module.packages.iter().cloned().collect();
                items = items
                    .iter()
                    .map(|s| super::elaborate::flatten_pkg_member_refs(s, &pkgs))
                    .collect();
            }
            items.into()
        });
        let rc = std::rc::Rc::new(fd);
        self.fn_decl_cache.insert(name.to_string(), rc.clone());
        Some(rc)
    }

    /// DPI import FUNCTION prototypes by SV-visible name, for the bytecode
    /// compiler: a compiled body may call an import directly (e.g.
    /// `uvm_re_compexecfree` under `uvm_re_match`), and the pure-call planner
    /// needs the import's ports to shape the `CallFreeFunction` emission. The
    /// table is immutable after elaboration, so build it once. Task imports
    /// are not callable as expressions and are excluded.
    pub(super) fn dpi_import_fd_table(
        &mut self,
    ) -> std::rc::Rc<HashMap<String, crate::ast::decl::FunctionDeclaration>> {
        if let Some(rc) = &self.dpi_import_fds {
            return rc.clone();
        }
        let mut m: HashMap<String, crate::ast::decl::FunctionDeclaration> = HashMap::default();
        for (name, spec) in &self.module.dpi_imports {
            if let crate::ast::decl::DPIProto::Function(fd) = &spec.proto {
                m.insert(name.clone(), fd.clone());
            }
        }
        let rc = std::rc::Rc::new(m);
        self.dpi_import_fds = Some(rc.clone());
        rc
    }

    /// `fn_decl_rc` for tasks: the task table is never modified after
    /// elaboration, so one shared copy per name serves every call.
    pub(super) fn task_decl_rc(&mut self, name: &str) -> Option<std::rc::Rc<TaskDeclaration>> {
        if let Some(rc) = self.task_decl_cache.get(name) {
            return Some(rc.clone());
        }
        let mut td = self.module.tasks.get(name)?.clone();
        td.items = crate::ast::cache::with_fresh_scope_caches(|| {
            let mut items = match self.module.materialize_task_body(name, &td) {
                Some(mat) => mat.into_vec(),
                None => td.items.to_vec(),
            };
            if self.module.deferred_task_bodies.contains_key(name)
                && !self.module.packages.is_empty()
            {
                let pkgs: std::collections::HashSet<String> =
                    self.module.packages.iter().cloned().collect();
                items = items
                    .iter()
                    .map(|s| super::elaborate::flatten_pkg_member_refs(s, &pkgs))
                    .collect();
            }
            items.into()
        });
        let rc = std::rc::Rc::new(td);
        self.task_decl_cache.insert(name.to_string(), rc.clone());
        Some(rc)
    }

    pub(super) fn exec_function_call(
        &mut self,
        fd: &FunctionDeclaration,
        args: &[Expression],
    ) -> Value {

        // §6.21 / §13.4.2: a function's locals take ITS lifetime, not the
        // calling task's. A static function called from an automatic task
        // shares its locals across calls, so the caller's per-invocation
        // renaming (`current_auto_task`) is suspended for the call.
        if self.current_auto_task.is_none()
            || matches!(fd.lifetime, Some(crate::ast::types::Lifetime::Automatic))
        {
            return self.exec_function_call_body(fd, args);
        }
        let prev_auto = self.current_auto_task.take();
        let v = self.exec_function_call_body(fd, args);
        self.current_auto_task = prev_auto;
        v
    }

    pub(super) fn exec_function_call_body(
        &mut self,
        fd: &FunctionDeclaration,
        args: &[Expression],
    ) -> Value {
        self.pending_vif_return = None;
        // §26.3: the package this body belongs to. Taken before anything else
        // runs, so a call appearing in an argument (evaluated below, in the
        // CALLER's scope) cannot pick it up. A scoped `pkg::f()` dispatch names
        // the package outright; a bare call to an imported one is recovered
        // from its declaring scope.
        let pkg_scope = self
            .pending_pkg_scope
            .take()
            .or_else(|| self.subroutine_decl_scope(&fd.name.name.name, fd.span, false));
        let normalized = Self::normalize_call_args(&fd.ports, args);
        let supplied = normalized
            .as_ref()
            .map(|_| Self::supplied_argument_mask(&fd.ports, args));
        // The formals' and return variable's metadata are written below.
        for port in fd.ports.iter() {
            self.meta_note(&port.name.name);
        }
        self.meta_note(&fd.name.name.name);
        let args: &[Expression] = normalized.as_deref().unwrap_or(args);
        let arg_supplied = |i: usize| {
            i < args.len()
                && supplied
                    .as_ref()
                    .is_none_or(|mask| mask.get(i).copied().unwrap_or(false))
        };

        // Dedup by borrowed name: the formal list is tiny, so a linear
        // scan beats a HashSet plus one String allocation per formal on
        // EVERY call.
        let mut metadata_names: Vec<&str> = Vec::new();
        let formal_metadata: Vec<FormalMetadataSnapshot> = fd
            .ports
            .iter()
            .map(|port| port.name.name.as_str())
            .chain(std::iter::once(fd.name.name.name.as_str()))
            .filter(|name| {
                if metadata_names.contains(name) {
                    false
                } else {
                    metadata_names.push(name);
                    true
                }
            })
            .map(|name| self.snapshot_formal_metadata(name))
            .collect();

        // Set up local scope with parameters
        let mut locals = self.take_pooled_frame();
        // The callee frame's type overlay, pushed together with `locals`.
        let mut frame_types = self.take_pooled_types();
        self.push_queue_frame();
        let formal_dyn = self.begin_formal_dyn();
        let struct_coll_in_base = self.pending_struct_coll_in.len();
        // `output`/`inout`/`ref` formals copy back to the caller's actual on
        // return (e.g. `get_int_arg_value(string s, ref int val)`).
        let mut output_bindings: Vec<(String, Expression)> = Vec::new();
        let mut default_output_bindings = Vec::new();
        let mut ref_aliases: HashMap<String, String> = HashMap::default();
        let mut array_writebacks: Vec<(String, String, i64, i64)> = Vec::new();
        let mut array_inputs: Vec<(String, String, i64, i64)> = Vec::new();
        let mut assoc_params: Vec<(String, String, bool, Option<bool>)> = Vec::new();
        let mut queue_writebacks: Vec<(String, String)> = Vec::new();
        // `output`/`inout`/`ref` STRUCT formals are bound member-wise (locals
        // `o.a`, `o.b`), so they bypass the whole-value `output_bindings`
        // path — collect their `(local_key, caller_lvalue)` pairs to copy
        // each member back to the caller's actual on return.
        let struct_output_writebacks: Vec<(String, Expression)> = Vec::new();
        // §8.6: class methods have automatic lifetime.
        let static_fn = !matches!(fd.lifetime, Some(crate::ast::types::Lifetime::Automatic))
            && self.module.functions.contains_key(&fd.name.name.name);
        let mut static_outputs = Vec::new();
        // Install scalar formal types after supplied arguments have been
        // evaluated. A caller's variable may have the same bare name.
        let mut scalar_formals: Vec<usize> = Vec::new();
        let alias_ports = self.frame_array_alias_ports(fd);
        for (i, port) in fd.ports.iter().enumerate() {
            let is_out = matches!(
                port.direction,
                PortDirection::Output | PortDirection::Inout | PortDirection::Ref
            );
            // §13.5.3: an omitted argument binds the formal's DEFAULT through
            // the same aggregate binders as a supplied actual. Skipping them
            // left an array / queue / associative default to the scalar path,
            // which stored it as one packed value, so `v[0]` became a bit
            // select of it.
            let actual = args
                .get(i)
                .filter(|_| arg_supplied(i))
                .or_else(|| Self::default_actual(port));
            // An ASSOCIATIVE-array formal: functions bound nothing at all, so
            // `arr.size()` inside the body read 0.
            if let Some(actual) = actual {
                if let Some((param, caller, prior)) = self.bind_assoc_param(port, actual) {
                    self.register_formal_type_metadata(&port.name.name, &port.data_type, false);
                    assoc_params.push((param, caller, is_out, prior));
                    continue;
                }
                // §13.5.2: bind member-wise, and for an output/inout/ref struct
                // formal record the copy-back — only the copy-IN existed, so a
                // function taking `output pkt_t p` left the caller's variable
                // untouched. An ARRAY of structs is not this case: it belongs to
                // the array binder below, which copies element by element.
                if port.dimensions.is_empty() {
                    if let Some(backs) = self.bind_unpacked_struct_formal(
                        &port.name.name,
                        &port.data_type,
                        port.direction,
                        actual,
                        &mut locals,
                    ) {
                        // §13.4.2: struct FORMALS bind member-wise (above) but are
                        // skipped by the plain-formal registration, so
                        // `register_formal_type_metadata` below never ran, and a
                        // whole-struct reference to the formal (`y = arg`,
                        // `return arg`) had no type, so `p_elem_type` missed it:
                        // the RHS evaluated to a zeroed container instead of the
                        // members. Register the same struct metadata here too.
                        self.register_formal_type_metadata(
                            &port.name.name,
                            &port.data_type,
                            port.dimensions.is_empty(),
                        );
                        output_bindings.extend(backs);
                        queue_writebacks.append(&mut self.pending_struct_coll_wb);
                        continue;
                    }
                }
            }
            if let Some(actual) = actual {
                // §6.18/§6.20.3: a typedef'd (or type-param-bound) formal
                // carries its unpacked dims on the TYPE, not the port —
                // `function void set(my_array_t val)` bound as a scalar.
                let eff_dims: Vec<crate::ast::types::UnpackedDimension> =
                    if port.dimensions.is_empty() {
                        if let crate::ast::types::DataType::TypeReference { name, .. } =
                            &port.data_type
                        {
                            let tn = &name.name.name;
                            let concrete = self
                                .resolve_type_param_binding(tn)
                                .unwrap_or_else(|| tn.clone());
                            self.module
                                .typedef_unpacked_dims
                                .get(&concrete)
                                .cloned()
                                .unwrap_or_default()
                        } else {
                            Vec::new()
                        }
                    } else {
                        port.dimensions.clone()
                    };
                // §13.5.1: an input array formal that the compiled body copies
                // into its frame array at entry binds to the actual's storage
                // without a copy of its own (`frame_array_alias_ports`).
                let bind_dir = if arg_supplied(i)
                    && alias_ports.as_deref().is_some_and(|p| p.contains(&i))
                    && self.frame_array_alias_actual_ok(args, i, port)
                {
                    PortDirection::Ref
                } else {
                    port.direction
                };
                if let Some((store, caller)) = self.bind_queue_param(
                    &port.name.name,
                    &eff_dims,
                    port.dimensions.is_empty(),
                    actual,
                    &port.data_type,
                    bind_dir,
                    None,
                ) {
                    self.register_formal_type_metadata(&port.name.name, &port.data_type, false);
                    if is_out && !caller.is_empty() {
                        queue_writebacks.push((store, caller));
                    }
                    continue;
                }
            }
            // Unpacked ARRAY formal: functions never bound one, so the body read
            // X and a `ref` write never reached the caller (§13.5.2).
            if let Some(actual) = actual
                && let Some(info) = self.bind_array_arg(port, actual)
            {
                // Keep fixed-array formals visible to class-scope lookup (§13.5).
                locals.insert(
                    format!("\u{1}array_formal:{}", port.name.name),
                    Value::zero(1),
                );
                // §7.4.1 / §13.5 / §21.2.1.7: every unpacked formal
                // retains its element type, including packed geometry.
                self.register_formal_type_metadata(&port.name.name, &port.data_type, false);
                if is_out {
                    if !info.1.is_empty() {
                        array_writebacks.push(info);
                    }
                } else {
                    // An INPUT array formal is dropped on return too: left
                    // registered, a later call whose same-named formal
                    // took the scalar path found it and behaved
                    // differently (#327's "warming").
                    array_inputs.push(info);
                }
                continue;
            }
            // §13.5.3 (1800-2023): an omitted `output`/`inout` argument with a
            // default binds the default as its actual, so `output o = a`
            // copies `o` back to `a` on return.
            if is_out {
                let ref_storage = if port.direction == PortDirection::Ref && arg_supplied(i) {
                    self.ref_call_alias_target(port, &args[i])
                } else {
                    None
                };
                if let Some(storage) = ref_storage {
                    ref_aliases.insert(port.name.name.clone(), storage);
                } else if let Some(actual) =
                    actual.filter(|a| arg_supplied(i) || Self::is_lvalue_expr(a))
                {
                    if arg_supplied(i) {
                        output_bindings.push((port.name.name.clone(), actual.clone()));
                    } else {
                        default_output_bindings.push((port.name.name.clone(), actual.clone()));
                    }
                }
            }
            if port.dimensions.is_empty() && self.is_event_data_type(&port.data_type) {
                let canon = if port.direction == PortDirection::Output {
                    self.fresh_unbacked_event_key(&port.name.name)
                } else if arg_supplied(i) {
                    self.event_handle_capture_key(&args[i])
                        .unwrap_or_else(|| Self::EVENT_NULL_KEY.to_string())
                } else if let Some(def) = &port.default {
                    self.in_subroutine_default_scope(None, None, |sim| {
                        sim.push_local_frame_typed(locals.clone(), frame_types.clone());
                        sim.push_pending_formal_dyn(&formal_dyn);
                        let canon = sim
                            .event_handle_capture_key(def)
                            .unwrap_or_else(|| Self::EVENT_NULL_KEY.to_string());
                        sim.pop_pending_formal_dyn();
                        sim.pop_local_frame();
                        canon
                    })
                } else {
                    self.fresh_unbacked_event_key(&port.name.name)
                };
                self.note_event_handle_live();
                let val = Self::encode_event_handle_value(&canon);
                self.register_formal_type_metadata(&port.name.name, &port.data_type, true);
                locals.insert(port.name.name.clone(), val);
                continue;
            }
            let mut val = if port.direction == PortDirection::Output {
                let default = if self.port_class_ref(port).is_some()
                    || self.is_virtual_iface_type(&port.data_type)
                {
                    Value::zero(32)
                } else {
                    let width = super::elaborate::resolve_type_width(
                        &port.data_type,
                        Some(&self.module.parameters),
                        Some(&self.module.typedefs),
                    );
                    self.formal_type_default(&port.data_type, width.max(1))
                };
                // §13.4.2: all invocations of a static function share the
                // formal, including writes made before a recursive call.
                if static_fn && !self.is_virtual_iface_type(&port.data_type) {
                    let (func, name) = (&fd.name.name.name, &port.name.name);
                    let key = match self.subroutine_decl_scope(func, fd.span, false) {
                        Some(pkg) => format!("{pkg}::{func}::{name}"),
                        None => format!("{func}::{name}"),
                    };
                    self.static_local_first[name.as_bytes()[0] as usize] = true;
                    self.static_local_names.insert(name.clone());
                    self.static_local_keys.insert(key.clone());
                    let value = self
                        .static_local_vars
                        .entry(key.clone())
                        .or_insert(default)
                        .clone();
                    static_outputs.push((name.clone(), key));
                    value
                } else {
                    default
                }
            } else if arg_supplied(i) {
                // §11.6.1/§11.8.2: the ACTUAL is context-determined by this
                // formal's declared width (see `actual_ctx_shape`), so
                // `fwide9(x + y)` over 8-bit x, y adds at 9 bits. `fit_scalar_-
                // formal_seed` below only resizes the value that is handed it,
                // which cannot restore a carry the self-determined width
                // already dropped.
                let value = match self.formal_pattern_value(port, &args[i]) {
                    Some(v) => v,
                    None => match self.free_actual_context_width(port) {
                        Some(w) => self.eval_expr_ctx(&args[i], w),
                        None => self.eval_expr(&args[i]),
                    },
                };
                let value = self.fit_string_formal_arg(
                    &port.data_type,
                    port.dimensions.is_empty(),
                    &args[i],
                    value,
                );
                self.vif_argument_value(port, &args[i], value)
            } else if let Some(def) = &port.default {
                // §13.5.3: a default may reference EARLIER formals (`int b =
                // a + 1`). Push the partially-bound frame so they resolve —
                // evaluated bare, `a` was unknown and the default was x.
                self.in_subroutine_default_scope(None, None, |sim| {
                    sim.push_local_frame_typed(locals.clone(), frame_types.clone());
                    sim.push_pending_formal_dyn(&formal_dyn);
                    // Defaults may index previously bound formals. Expose
                    // their types for this expression, then restore the caller.
                    let prior_types: Vec<_> = scalar_formals
                        .iter()
                        .map(|&j| {
                            let p = &fd.ports[j];
                            let saved = sim.snapshot_formal_metadata(&p.name.name);
                            sim.register_formal_type_metadata(
                                &p.name.name,
                                &p.data_type,
                                p.dimensions.is_empty(),
                            );
                            saved
                        })
                        .collect();
                    let value = sim.eval_formal_default(port, def);
                    let value = sim.fit_string_formal_arg(
                        &port.data_type,
                        port.dimensions.is_empty(),
                        def,
                        value,
                    );
                    let value = sim.vif_argument_value(port, def, value);
                    for saved in prior_types.into_iter().rev() {
                        sim.restore_formal_metadata(saved);
                    }
                    sim.pop_pending_formal_dyn();
                    sim.pop_local_frame();
                    value
                })
            } else if port.dimensions.is_empty() && self.method_return_is_string(&port.data_type) {
                Value::zero(0)
            } else {
                Value::zero(32)
            };
            val = self.fit_scalar_formal_seed(port, val);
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
                // A class name can also key the typedef WIDTH table, so the
                // class check must run FIRST — otherwise a class-typed formal
                // lands in the typedef maps and `class_of_var` misses it
                // (id-collision-in-heap receiver gating).
                if self.module.classes.contains_key(&type_name) {
                    frame_types
                        .0
                        .insert(port.name.name.clone(), type_name.clone());
                    class_metadata!(
                        self.var_class_types,
                        insert(port.name.name.clone(), type_name)
                    );
                    self.note_formal_type_args(&port.name.name, type_args);
                } else if self.module.enum_members.contains_key(&type_name)
                    || self.module.typedefs.contains_key(&type_name)
                {
                    frame_types
                        .1
                        .insert(port.name.name.clone(), type_name.clone());
                    class_metadata!(
                        self.var_typedef_types,
                        insert(port.name.name.clone(), type_name)
                    );
                } else if let Some(concrete) = self.resolve_type_param_binding(&type_name) {
                    // The formal is typed with a class TYPE PARAMETER
                    // (`IMP imp` inside a parameterized class, e.g. the
                    // uvm_tlm_*_socket `new(name, parent, IMP imp=null)`).
                    // `type_name` is not a real class name, so the branches
                    // above silently skip it and `class_of_var` falls back to
                    // a STALE same-named entry left in the flat
                    // `var_class_types` by an unrelated scope (UVM's
                    // config_db methods declare a local `imp` of concrete type
                    // `uvm_config_db_implementation_t`). The local's record is
                    // not scrubbed like a formal's, so `$cast(imp, parent)`
                    // resolved `imp` to that WRONG class and failed it
                    // (UVM/TLM2/NOIMP on a valid initiator socket). Record the
                    // resolved concrete class so `$cast`/`new` see the right
                    // type. Mirrors the local-VarDecl path (§8.25).
                    let cn_is_class = self.module.classes.contains_key(&concrete)
                        || (concrete.contains('#')
                            && self
                                .module
                                .classes
                                .contains_key(concrete.split('#').next().unwrap_or(&concrete)));
                    if cn_is_class {
                        frame_types
                            .0
                            .insert(port.name.name.clone(), concrete.clone());
                        class_metadata!(
                            self.var_class_types,
                            insert(port.name.name.clone(), concrete)
                        );
                    }
                }
            }
            scalar_formals.push(i);
            locals.insert(port.name.name.clone(), val);
        }
        for i in scalar_formals {
            let port = &fd.ports[i];
            self.register_formal_type_metadata(
                &port.name.name,
                &port.data_type,
                port.dimensions.is_empty(),
            );
        }
        // Initialize return variable (function name). Size it to the
        // declared return type's width so a bit-select write
        // `retname[i] = ...` for i >= 32 (e.g. unpack field routines
        // filling a 64-bit integral type) actually lands — a hardcoded
        // 32-bit cell silently dropped the upper half. Also register the
        // width in `self.widths` so a later `retname = <narrow>` assignment
        // zero-extends back to the declared width (mirroring a typed
        // VarDecl), instead of leaving a 32-bit value that drops the high
        // bits on subsequent bit-select writes.
        let ret_name = fd.name.name.name.clone();
        // §6.20.2 / §8.25: a method returning a TYPE PARAMETER (`function T
        // get();`) returns the type bound in this specialization.
        let ret_tp = self
            .local_type_param_concrete(&fd.return_type)
            .and_then(|c| Some((self.concrete_type_width(&c)?, c)));
        let ret_w = match &ret_tp {
            Some((w, _)) => *w,
            None => match self.class_param_sized_width(&fd.return_type) {
                Some(w) => w,
                None => super::elaborate::resolve_type_width(
                    &fd.return_type,
                    Some(&self.module.parameters),
                    Some(&self.module.typedefs),
                ),
            },
        }
        .max(1);
        self.widths.insert(ret_name.clone(), ret_w);
        // §6.11.1: the return variable carries the return type's SIGNEDNESS —
        // the width-fitted frame-write path stamps stored values from
        // `signed_signals`, so an unregistered signed return type (`function
        // integer f`) silently went unsigned and `f >>>= 3` shifted
        // logically (ivtest cfunc_assign_op_vec asr3).
        // A typedef'd return type (`function lane_t f`) is signed through
        // its definition (§6.18).
        let ret_signed = match &ret_tp {
            Some((_, c)) => self.concrete_type_signed(c).unwrap_or(false),
            None => super::elaborate::is_type_signed_resolved(
                &fd.return_type,
                &self.module.typedef_types,
            ),
        };
        if ret_signed {
            class_metadata!(self.signed_signals, insert(ret_name.clone()));
        } else {
            class_metadata!(self.signed_signals, remove(&ret_name));
        }
        // §13.4.1: the return variable is a VARIABLE of the return type — its
        // initial value is the type default: x for a 4-state type, 0 for a
        // 2-state one. An empty `function integer y(); endfunction` returns
        // 'bx (ivtest br_gh337); seeding zero unconditionally masked that.
        let mut ret_init = if self.is_event_data_type(&fd.return_type) {
            self.note_event_handle_live();
            let k = self.fresh_unbacked_event_key(&ret_name);
            Self::encode_event_handle_value(&k)
        } else if self.dt_is_real(&fd.return_type) {
            Value::from_f64(0.0)
        } else if Self::dt_is_class_handle(&fd.return_type, &self.module) {
            // §8.4: a class handle starts as `null`, so the return variable of
            // a class-typed function does too. A path that falls off the end
            // without assigning it (UVM's `find_wrapper_by_name` does this for
            // an unknown name) must yield null, not x: `h == null` is then 1.
            Value::zero(ret_w)
        } else if let Some((_, c)) = &ret_tp {
            // §6.18 / §8.25: a method whose return type is a CLASS TYPE
            // PARAMETER (`function T get();` with `T` bound to a class in the
            // specialization) returns a handle of the concrete class, which
            // also starts null. `dt_is_class_handle` above saw only a
            // class-scoped `T` (a `TypeReference`, so not itself a class);
            // resolve the bound class here and seed null the same way (the
            // UVM `find_wrapper_by_name` path — a `function T find()` that
            // falls off the end — must yield a null handle, not x).
            let base = c
                .strip_suffix(" unsigned")
                .or_else(|| c.strip_suffix(" signed"))
                .unwrap_or(c)
                .trim_end();
            if Self::dt_name_is_class_handle(base, &self.module) {
                Value::zero(ret_w)
            } else if self.concrete_type_two_state(c) {
                Value::zero(ret_w)
            } else {
                Value::new(ret_w)
            }
        } else if self
            .return_var_two_state(&fd.return_type, None, pkg_scope.as_deref())
            .unwrap_or_else(|| super::elaborate::is_type_two_state(&fd.return_type))
        {
            // §6.18: a typedef'd 2-state type (`function int_t f()`) starts
            // at 0 too, through the typedefs of the function's own scope.
            Value::zero(ret_w)
        } else {
            Value::new(ret_w)
        };
        ret_init.is_signed = ret_signed;
        // §13.3.1/§13.4.1: a STATIC-lifetime function's implicit return
        // variable persists across calls — a path that exits without
        // assigning returns the PREVIOUS call's value, not a fresh default.
        // Only module-scope functions without an `automatic` qualifier
        // qualify (class methods default to automatic, §8.6).
        let static_ret_key = (!matches!(fd.lifetime, Some(crate::ast::types::Lifetime::Automatic))
            && self.module.functions.contains_key(&ret_name))
        .then(|| format!("{}::{}", pkg_scope.as_deref().unwrap_or("-"), ret_name));
        let seeded = static_ret_key
            .as_ref()
            .and_then(|k| self.static_fn_ret.get(k).cloned())
            .unwrap_or(ret_init);
        locals.insert(ret_name.clone(), seeded);
        // §13.4.1: the return variable is a variable of the return type, so it
        // needs the same structural metadata a declaration gets. It had none:
        // a `function pkt_t f(); f.a = ...;` member write found no field layout
        // for the function name and was dropped, while the identical write to a
        // local of that type worked. For an UNPACKED return type the members
        // live in the frame under `<fn>.<member>`, like any other local.
        self.register_formal_type_metadata(&ret_name, &fd.return_type, true);
        if let Some(su) = self.unpacked_struct_of(&fd.return_type) {
            // The seeds depend only on the declared type (cached per body).
            let seed_key = (ret_name.clone(), fd.span.start as usize);
            let seeds = match self.struct_ret_seed_cache.get(&seed_key) {
                Some(s) => s.clone(),
                None => {
                    let s = std::rc::Rc::new(self.struct_return_leaf_seeds(&ret_name, &su));
                    if self.module.functions.contains_key(&ret_name) {
                        self.struct_ret_seed_cache.insert(seed_key, s.clone());
                    }
                    s
                }
            };
            for (k, seed) in seeds.iter().cloned() {
                locals.insert(k, seed);
            }
        }
        // Register the return variable's declared type (mirroring the port
        // loop above) so a bare `funcname = new(...)` assignment can resolve
        // the class to construct: `get_expr_type_name` / the generic `new`
        // path key off `var_class_types` / `var_typedef_types`. Without this,
        // an implicit `function C f(); ... f = new();` returns null because
        // the `new` falls through to a context-free eval that yields 0.
        if let DataType::TypeReference { name: tn, .. } = &fd.return_type {
            let type_name = if Self::is_process_state_type_ref(tn) {
                "process::state".to_string()
            } else {
                tn.name.name.clone()
            };
            // Class check first — see the port loop above (a class name can
            // also key the typedef width table).
            if self.module.classes.contains_key(&type_name) {
                frame_types.0.insert(ret_name.clone(), type_name.clone());
                class_metadata!(self.var_class_types, insert(ret_name.clone(), type_name));
            } else if self.module.enum_members.contains_key(&type_name)
                || self.module.typedefs.contains_key(&type_name)
            {
                frame_types.1.insert(ret_name.clone(), type_name.clone());
                class_metadata!(self.var_typedef_types, insert(ret_name.clone(), type_name));
            }
        }
        // Mark string-typed return var / params for character indexing.
        // §23.8: a formal's name is local to THIS frame. Recording it in the
        // shared `string_signals` set must not leak past the return — a string
        // formal named `value` (e.g. uvm `pack_string`) would otherwise make a
        // LATER function's integral `value` (e.g. `pack_field_int`) resolve
        // as a string, so `value[i]` byte-selects instead of bit-selecting.
        // Track only the names newly added here (HashSet::insert returns false
        // when the name is already present from an active caller frame, so
        // recursion/nesting is handled) and remove exactly those on exit.
        let mut frame_string_signals: Vec<String> = Vec::new();
        // §6.21/§23.8: make the string-flag registry frame-scoped. A nested
        // frame's non-string local removes its bare name from `string_signals`
        // (the block-local decl clears stale flags), which would otherwise
        // permanently clobber an enclosing scope's `string m`; snapshot here
        // and restore below so a frame leaks neither an add nor a remove.
        self.string_signals_removed.push(Vec::new());
        // §13.4 / §6.21: a non-string formal shadows any string flag its name
        // carries from another scope for the duration of this frame, the way
        // a non-string local declaration does.
        let mut formal_string_mask: u64 = 0;
        for (i, port) in fd.ports.iter().enumerate() {
            let is_str = self.dt_is_string(&port.data_type);
            if is_str && i < 64 {
                formal_string_mask |= 1u64 << i;
            }
            if !is_str {
                self.forget_string_flag(&port.name.name);
            }
        }
        let ret_is_string = self.dt_is_string(&fd.return_type);
        if ret_is_string {
            if class_metadata!(self.string_signals, insert(ret_name.clone())) {
                frame_string_signals.push(ret_name.clone());
            }
        }
        for (i, port) in fd.ports.iter().enumerate() {
            let is_str = if i < 64 {
                (formal_string_mask & (1u64 << i)) != 0
            } else {
                self.dt_is_string(&port.data_type)
            };
            if is_str {
                if class_metadata!(self.string_signals, insert(port.name.name.clone())) {
                    frame_string_signals.push(port.name.name.clone());
                }
            }
        }
        // §25.9: virtual-interface FORMALS of a free FUNCTION. Only the
        // task and class-method paths registered these aliases, so a
        // `virtual bus_if v` formal of a function was never bound — `v.data`
        // inside the body resolved to a phantom and every access read 0.
        let mut iface_alias_frame: HashMap<String, String> = HashMap::default();
        for (i, port) in fd.ports.iter().enumerate() {
            // §13.5.3: an omitted argument binds the formal's DEFAULT (§10.9.1),
            // so a virtual-interface formal with a default still aliases the
            // interface the default names (a supplied actual wins; the default
            // only fills an omitted slot).
            let supplied_arg = args.get(i).filter(|_| arg_supplied(i));
            if let Some((f, b)) = self.vif_formal_alias(port, supplied_arg, &locals) {
                iface_alias_frame.insert(f, b);
            } else if !self.vif_collection_formal(port)
                && !matches!(port.direction, PortDirection::Output)
                && Self::formal_may_carry_vif(&port.data_type)
                && matches!(
                    self.typedef_chain_scoped(&port.data_type),
                    DataType::TypeReference { .. } | DataType::Implicit { .. }
                )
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
        let vif_frame = if iface_alias_frame.is_empty() {
            None
        } else {
            self.consume_vif_argument_return();
            Some(Box::new(VifAliasFrame {
                is_task_frame: false,
                bindings: iface_alias_frame,
            }))
        };
        self.local_iface_aliases.push(vif_frame);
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
        self.commit_formal_dyn(formal_dyn);
        self.push_local_frame_typed(locals, frame_types);
        // §6.21, §13.4.2: the caller's task lifetime governs the actuals,
        // but the function's declarations belong to its own activation.
        let caller_static_task = self.current_static_task.take();
        self.open_decl_shadow_frame();
        for port in &fd.ports {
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
                if self.module.classes.contains_key(&type_name) {
                    self.record_local_class_type(&port.name.name, &type_name);
                    self.note_formal_type_args(&port.name.name, type_args);
                } else if self.module.enum_members.contains_key(&type_name)
                    || self.module.typedefs.contains_key(&type_name)
                {
                    self.record_local_typedef_type(&port.name.name, &type_name);
                }
            }
        }
        let saved_return_value = self.return_value.take();
        let saved_break = self.break_flag;
        let saved_continue = self.continue_flag;
        let saved_return = self.return_flag;
        self.break_flag = false;
        self.continue_flag = false;
        self.return_flag = false;
        // §13.4: a free (module/package) function body must NOT see the
        // caller's class context. Without this shield a bare name in the body
        // that collides with a caller property resolves to `<handle>#<member>`
        // (instance_assoc_member outranks the bound formal), so the body
        // mutates the caller's property directly and the copy-out writeback
        // then clobbers it with the stale formal. Args were already bound
        // above, in the caller's context.
        self.this_stack.push(None);
        self.class_context_stack.push(None);
        self.method_local_base
            .push(self.local_stack.len().saturating_sub(1));
        // Track the running subroutine name so `%m` inside a package function
        // resolves to `<pkg>.<name>` (see the `%m` formatter). Popped after the
        // body; recursion keeps the stack ordered.
        self.func_call_stack.push(fd.name.name.name.clone());
        // §13.4: record whether THIS function returns a collection (queue /
        // unsized dynamic array) so a later `return '{...}` literal can be
        // snapshotted as a whole collection (same snapshot the Ident-return
        // path uses). Popped with `func_call_stack` below; nesting stays
        // ordered.
        self.fn_ret_collection_stack.push(
            self.fn_returns_collection(&fd.return_type)
                || self.typedef_fixed_nd_dims(&fd.return_type).is_some(),
        );
        let ret_ctx = self
            .scalar_formal_integral(&fd.return_type)
            .map_or(0, |(w, _)| w);
        self.fn_ret_ctx_stack.push(ret_ctx);
        let frame = self.return_pattern_type(fd);
        self.fn_ret_frames.push(frame);
        // §13.4.1: a function returning a queue, dynamic or associative
        // array (through a typedef) has a return VARIABLE of that type: the
        // body may fill it in place (`f.push_back(v)`, `f[k] = v`, `f = new[n]`,
        // `f = {a, b}`). Declare it as a collection local; falling off the end
        // returns it like `return f;`.
        let ret_coll = self
            .fn_ret_coll_dims(&fd.return_type)
            .or_else(|| self.typedef_fixed_nd_dims(&fd.return_type));
        let ret_is_assoc = matches!(
            ret_coll.as_ref().and_then(|d| d.first()),
            Some(crate::ast::types::UnpackedDimension::Associative { .. })
        );
        self.fn_ret_assoc_stack.push(ret_is_assoc);
        if ret_coll.is_some() {
            // The scalar return variable seeded above gives way to the
            // collection (an element write `f[i] = v` must not bit-select it).
            if let Some(frame) = self.local_stack.last_mut() {
                frame.make_mut().remove(&ret_name);
            }
            self.widths.remove(&ret_name);
            let decl = Statement::new(
                StatementKind::VarDecl {
                    data_type: fd.return_type.clone(),
                    lifetime: None,
                    declarators: vec![crate::ast::stmt::VarDeclarator {
                        decl: crate::ast::binding::Bound::UNSET,
                        name: fd.name.name.clone(),
                        dimensions: Vec::new(),
                        init: None,
                        span: fd.span,
                    }],
                },
                fd.span,
            );
            self.exec_statement(&decl);
        }
        // §3.12.1 / §23.4: actuals bind in the caller above; the body
        // resolves free names in its own lexical scope. In particular a
        // root/unit helper must not inherit a child's same-named signals.
        let body_scope = fd
            .name
            .name
            .name
            .rsplit_once('.')
            .map(|(scope, _)| scope.to_string());
        let saved_body_hint = self.name_resolve_hint.replace(body_scope.clone());
        let body_scope = body_scope.unwrap_or_default();
        let saved_body_activation = self.activation_scope.replace(Some(body_scope.clone()));
        let saved_body_scope = std::mem::replace(&mut self.current_scope, body_scope);
        self.pkg_scope_stack.push(pkg_scope.clone());
        let m_fn_entry = self.subroutine_m_entry(
            &fd.name.name.name,
            fd.span,
            self.pkg_scope_stack.last().and_then(|p| p.as_deref()),
        );
        let saved_m_scope_fn = std::mem::replace(&mut self.m_scope_stack, m_fn_entry);
        // §6.21: open a static-local sync frame keyed by this subroutine name.
        let sync_name = self.sync_frame_name(&fd.name.name.name);
        let has_live_outputs = !static_outputs.is_empty();
        self.static_local_syncs.push((sync_name, static_outputs));
        // class-perf free-function tier: a package/module-scope function may
        // run as bytecode exactly like a class method. `this` is null here
        // (pushed above), mirroring the interpreter's frame; the plan is
        // keyed by a synthetic class name derived from the declaring scope,
        // so class-dependent plan inputs (member admission sets, extends
        // walks) all see an empty class and every admission decision
        // degrades to the free-function rules. A compiled body hands its
        // result over as `return_value` and the epilogue below runs
        // unchanged, exactly as after an interpreted `return`.
        // Register-backed formals cannot expose writes during a recursive call.
        self.in_function_depth += 1;
        let compiled = if !has_live_outputs && compiled_methods_enabled() {
            if !aliased_formals {
                self.try_run_compiled_free_function(fd, pkg_scope.as_deref())
            } else {
                let body_refs: Vec<&Statement> = fd.items.iter().collect();
                let exact = self.ref_alias_stack.last().is_some_and(|a| {
                    self.ref_copy_is_exact(
                        a,
                        &output_bindings,
                        &default_output_bindings,
                        None,
                        &body_refs,
                    )
                });
                if exact {
                    let parked = std::mem::take(self.ref_alias_stack.last_mut().unwrap());
                    self.refresh_ref_redirect_hot();
                    let res = self.try_run_compiled_free_function(fd, pkg_scope.as_deref());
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
        if let Some(cval) = compiled {
            // §13.4.1: a compiled body that ends without a `return` leaves an
            // array in the variable named like the function, read below.
            if ret_coll.is_none() || self.pending_ret_collection.is_some() {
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
            // Execute function body
            let typedef_undo_mark = self.local_typedef_undo.len();
            for stmt in &fd.items {
                self.exec_statement(stmt);
                if self.return_value.is_some() || self.return_flag {
                    break;
                }
            }
            if self.local_typedef_undo.len() > typedef_undo_mark {
                self.restore_local_typedefs(typedef_undo_mark);
            }
        }
        self.in_function_depth -= 1;
        if ret_coll.is_some() && self.return_value.is_none() {
            // Hand the return variable's elements over as `return f;` does
            // (evaluating the bare name would call the function again).
            let n = self
                .dyn_name_lookup(&ret_name)
                .map(str::to_string)
                .unwrap_or_else(|| ret_name.clone());
            if self.has_dynamic_array(&n) || self.is_associative_array(&n) {
                if ret_is_assoc {
                    self.snapshot_ret_assoc(&n);
                } else if let Some(su) = self.queue_elem_struct(&n) {
                    let len = self.get_queue_size(&n) as i64;
                    let idx: Vec<i64> = (0..len).collect();
                    self.snapshot_ret_structs(&n, &idx, &su);
                } else {
                    const RET_SNAP: &str = "__xz_ret_coll__";
                    // §7.10.5: a bounded-queue function return is truncated
                    // at the value boundary (a whole-queue copy would keep
                    // the bound). The reserved store is a plain queue, so
                    // cap its size at the bound here; `copy_whole_queue` reads
                    // that size, so the caller sees the bound, not the
                    // overflow (#1875), and a shorter queue keeps its length.
                    self.copy_whole_queue(RET_SNAP, &n);
                    if let Some(max) = self.queue_max_size_for(&n) {
                        let len = self.get_queue_size(RET_SNAP).min(u64::from(max));
                        self.set_queue_size(RET_SNAP, len);
                    }
                    self.pending_ret_collection = Some(RET_SNAP.to_string());
                }
                self.return_value = Some(Value::zero(32));
            } else if self.snapshot_ret_fixed(&n) {
                self.return_value = Some(Value::zero(32));
            }
        }
        // §23.8: stop leaking this frame's string formal names into the
        // global set now that the body is done (see frame_string_signals).
        // §6.21/§23.8: also restore the frame-scoped snapshot (see the push
        // at entry), so this frame's non-string locals can't leak a `remove`.
        self.close_decl_shadow_frame();
        for n in &frame_string_signals {
            class_metadata!(self.string_signals, remove(n));
        }
        if let Some(removed) = self.string_signals_removed.pop() {
            for n in removed {
                class_metadata!(self.string_signals, insert(n));
            }
        }
        for (name, _) in output_bindings.iter().chain(&default_output_bindings) {
            if self.static_local_names.contains(name)
                && let Some(key) = self.static_local_key_for(name)
            {
                self.static_cell_sync(name, &key, false);
            }
        }
        self.sync_static_locals();
        self.current_static_task = caller_static_task;
        *self.name_resolve_hint.borrow_mut() = saved_body_hint;
        *self.activation_scope.borrow_mut() = saved_body_activation;
        self.current_scope = saved_body_scope;
        self.apply_default_formal_outputs(&default_output_bindings);
        let vif_alias_ended = self.local_iface_aliases.pop().flatten();
        self.func_call_stack.pop();
        self.fn_ret_collection_stack.pop();
        self.fn_ret_assoc_stack.pop();
        self.fn_ret_ctx_stack.pop();
        self.fn_ret_frames.pop();
        self.pkg_scope_stack.pop();
        self.m_scope_stack = saved_m_scope_fn;
        self.this_stack.pop();
        self.class_context_stack.pop();
        self.method_local_base.pop();
        let mut result = if let Some(rv) = self.return_value.take() {
            rv
        } else if let Some(su) = self.unpacked_struct_of(&fd.return_type) {
            // §13.4.1: an UNPACKED-struct return type has no single container —
            // the function-name variable's members live in the frame as leaves.
            // Reading the bare name yielded x, so a function assigning
            // `f.a = ...` or `f = '{...}` returned nothing at all. Collapse the
            // leaves into the packed form while the frame is still live; the
            // caller's assignment scatters them back. Its dynamic members are
            // staged for the caller as `return f;` stages them.
            if xezim_core::vhdl::enabled() && self.struct_colls_possible() && !self.struct_coll_members(&su).is_empty() {
                let ret_var = Self::bare_ident_expr(ret_name.clone(), fd.name.name.span);
                self.stage_ret_struct_colls(&ret_var);
            }
            self.pack_unpacked_struct(&ret_name, &su)
                .unwrap_or_else(|| Value::new(32))
        } else {
            // Return value from function-name variable
            self.local_stack
                .last()
                .and_then(|l| l.get(&ret_name).cloned())
                .unwrap_or(Value::zero(32))
        };
        self.return_value = saved_return_value;
        // §13.4.1: the return value takes the function's declared type — a
        // `function signed [7:0]` truncates its result to 8 bits (150 -> -106),
        // a `function [3:0]` to 4 bits. The return var was sized 32 and never
        // narrowed, so `s_sum = a + b` returned the full-width sum. Resize
        // integral returns to the declared width/signedness (skip real, string,
        // and void — those aren't width-narrowed scalars).
        // An UNPACKED-struct return is already the exact width of its packed
        // leaves. `resolve_type_width` does not count a member's unpacked
        // dimensions, so resizing to it truncated a struct with an array member
        // and dropped the members laid out above the cut.
        if let Some(k) = static_ret_key {
            self.static_fn_ret.insert(k, result.clone());
        }
        let unpacked_struct_ret = self.unpacked_struct_of(&fd.return_type).is_some();
        // §13.4.1: a real returned from an integral function (or the
        // reverse) converts by value first; the fit below then sizes it.
        let ret_conv = self.fn_ret_conv(&fd.return_type);
        if Self::ret_needs_convert(&result, ret_conv) {
            result = Self::ret_convert(result, ret_conv, 0, None);
        }
        if !result.is_real
            && !unpacked_struct_ret
            && !ret_is_string
            && !self.is_event_data_type(&fd.return_type)
            && !matches!(
                fd.return_type,
                crate::ast::types::DataType::Void { .. } | crate::ast::types::DataType::Real { .. }
            )
        {
            let w = super::elaborate::resolve_type_width(
                &fd.return_type,
                Some(&self.module.parameters),
                Some(&self.module.typedefs),
            );
            if w > 0 && (w != result.width || result.is_fill) {
                result = result.resize_for_assign(w);
            }
            // §13.4.1, §6.18: the result has the return type's sign, through
            // a typedef too.
            result.is_signed = ret_signed;
            result = Self::ret_two_state(result, ret_conv);
        }
        // Assoc / fixed-array formals copy element-wise, but the copy is
        // applied only after the caller's shadowed storage is restored
        // below — a callee local with the same bare name as the caller's
        // actual would otherwise let the restore wipe the output writeback.
        let assoc_params = std::mem::take(&mut assoc_params);
        let array_writebacks = std::mem::take(&mut array_writebacks);
        let staged_arrays = self.stage_array_writebacks(&array_writebacks);
        // Capture the callee's queue formals now; the caller's shadowed
        // storage is restored below, and only then is the writeback
        // applied — see `stage_queue_param`.
        let mut staged_wb: Vec<(String, String)> = Vec::new();
        for (param, caller) in &queue_writebacks {
            if caller.is_empty() || param == caller {
                continue;
            }
            let tmp = self.stage_queue_param(param);
            staged_wb.push((tmp, caller.clone()));
        }
        // An assoc formal's per-call key (`@p#0`) is itself torn down by the
        // restore below, so its element data is staged onto a temp key while
        // the storage is still live (mirroring ``stage_queue_param``); fixed-
        // array formals keep bare keys that survive, so their writeback reads
        // ``param`` directly after the restore.
        let assoc_wb = self.stage_assoc_writebacks(
            assoc_params
                .iter()
                .map(|(p, c, out, _)| (p.as_str(), c.as_str(), *out)),
        );
        // Copy `output`/`inout`/`ref` formals back to the caller's actuals
        // before popping this frame's locals.
        let writebacks: Vec<(String, Value, Expression)> = output_bindings
            .iter()
            .filter_map(|(pn, caller)| {
                self.local_stack
                    .last()
                    .and_then(|l| l.get(pn).cloned())
                    .map(|v| (pn.clone(), v, caller.clone()))
            })
            .collect();
        // Member-wise struct output formals: snapshot each member local
        // (`o.a`, `o.b`) before the frame is popped, then write it back to
        // the caller's actual member.
        let struct_wb: Vec<(Expression, Value)> = struct_output_writebacks
            .iter()
            .filter_map(|(local_key, caller_lval)| {
                self.local_stack
                    .last()
                    .and_then(|l| l.get(local_key).cloned())
                    .map(|v| (caller_lval.clone(), v))
            })
            .collect();
        if ref_frame {
            let frame = self.ref_alias_stack.pop().unwrap();
            self.ref_pins_release(&frame);
            self.ref_binding_stack.pop();
            self.ref_identity_stack.pop();
            self.refresh_ref_redirect_hot();
        }
        self.pop_local_frame();
        // A vif binding an out/inout formal ended with propagates to the
        // caller's actual — instance prop or another plain name — whatever
        // the actual held on entry.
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
        // `return`/`break`/`continue` are frame-local — restore the caller's
        // flags so the function body can't terminate the caller's loop/block.
        self.break_flag = saved_break;
        self.continue_flag = saved_continue;
        self.return_flag = saved_return;
        self.pop_and_restore_queue_frame();
        // The caller's shadowed storage is restored above — only now can we
        // write back assoc formals (from the staged temp key) and fixed-array
        // formals (from the surviving bare keys), then purge each formal
        // registration. See the deferred-capture block before the pop.
        self.apply_assoc_writebacks(assoc_wb);
        for (param, caller, _is_out, prior) in assoc_params {
            if param == caller {
                // Formal aliases the caller's namespace; the body's writes
                // already live there. Restore the prior registration (a
                // nested same-name formal must not leave the flat
                // `module.associative_arrays` entry wrong).
                match prior {
                    Some(v) => {
                        class_metadata!(self.module.associative_arrays, insert(param.clone(), v));
                    }
                    None => {
                        class_metadata!(self.module.associative_arrays, remove(&param));
                    }
                }
                continue;
            }
            self.purge_assoc_param(&param, prior);
        }
        self.writeback_array_args(&staged_arrays);
        self.purge_array_formals(&staged_arrays);
        self.purge_array_formals(&array_writebacks);
        self.purge_array_formals(&array_inputs);
        for (tmp, caller) in staged_wb {
            self.writeback_queue_param(&tmp, &caller);
            self.drop_staged_queue(&tmp);
        }
        for saved in formal_metadata.into_iter().rev() {
            self.restore_formal_metadata(saved);
        }
        result
    }

    /// §26.3: the scope a bare-named subroutine body runs in: the package a
    /// design unit imports it from, else the package whose qualified entry is
    /// this very body, so one reached only from another package's code still
    /// runs in its own package.
    pub(super) fn subroutine_decl_scope(
        &self,
        name: &str,
        span: crate::ast::Span,
        task: bool,
    ) -> Option<String> {
        if let Some(scope) = self.module.func_decl_scope.get(name) {
            return Some(scope.clone());
        }
        let pkg = self.module.pkg_subr_owner.get(name)?;
        let key = format!("{pkg}::{name}");
        let declared = if task {
            self.module.tasks.get(&key).map(|t| t.span)
        } else {
            self.module.functions.get(&key).map(|f| f.span)
        };
        (declared == Some(span)).then(|| pkg.clone())
    }

    /// Execute a module-level task call with arguments.
    pub(super) fn exec_task_call(&mut self, td: &TaskDeclaration, args: &[Expression]) {
        // §26.3: the package this body belongs to — see `exec_function_call`.
        // Taken before the arguments are bound, which happens in the CALLER's
        // scope.
        let pkg_scope = self
            .pending_pkg_scope
            .take()
            .or_else(|| self.subroutine_decl_scope(&td.name.name.name, td.span, true));
        let mut cleanup = self.bind_task_frame(td, args, None);
        self.enter_free_task_scope(td, &mut cleanup);
        self.open_decl_shadow_frame();
        // §23.8/§13.3.2: an instance or free task body resolves names
        // lexically, without a class-method caller's `this`/class context.
        // Its task-scope `static` locals are keyed by that context, so with
        // it each CALLING CLASS got its own copy of a cell §13.3.2 makes
        // single "regardless of the number of concurrent activations".
        // `push_instance_task_context` self-guards on the caller having a
        // `this`, so module/package callers are unaffected.
        self.push_instance_task_context(&mut cleanup);
        self.pkg_scope_stack.push(pkg_scope);
        // Execute task body
        let typedef_undo_mark = self.local_typedef_undo.len();
        for stmt in &td.items {
            self.exec_statement(stmt);
            if self.return_value.is_some() || self.return_flag || self.break_flag {
                break;
            }
        }
        if self.local_typedef_undo.len() > typedef_undo_mark {
            self.restore_local_typedefs(typedef_undo_mark);
        }
        self.pkg_scope_stack.pop();
        self.close_decl_shadow_frame();
        // §9.6.2: `disable <task>` terminates this invocation and no more —
        // the caller resumes. Clear the unwind signal here, or it would leak
        // out and keep later loops from clearing `break_flag`. An instance's
        // task is registered under its qualified name (`u0.early`) while the
        // body's `disable early` names the leaf.
        let tname = td.name.name.name.as_str();
        let tleaf = tname.rsplit('.').next().unwrap_or(tname);
        if matches!(self.disable_target.as_deref(), Some(t) if t == tname || t == tleaf) {
            let kids = self.fork_children_since(self.current_pid, cleanup.first_fork_pid);
            for pid in kids {
                self.proc_kill(pid);
            }
            self.disable_target = None;
            self.disable_check_pending = false;
            self.break_flag = false;
        }
        self.unwind_task_frame(cleanup);
    }

    /// §13.3 / §23.4: arguments bind in the caller, then the free task
    /// body resolves in its declaration's scope, including across suspension.
    pub(super) fn enter_free_task_scope(
        &mut self,
        td: &TaskDeclaration,
        cleanup: &mut TaskCleanup,
    ) {
        let scope = td
            .name
            .name
            .name
            .rsplit_once('.')
            .map(|(scope, _)| scope.to_string())
            .unwrap_or_default();
        cleanup.prev_hint = self.name_resolve_hint.borrow().clone();
        cleanup.frame_scope_hint = Some(scope.clone());
        *self.name_resolve_hint.borrow_mut() = (!scope.is_empty()).then(|| scope.clone());
        let activation = self.activation_scope.replace(Some(scope.clone()));
        let current = std::mem::replace(&mut self.current_scope, scope);
        cleanup.caller_body_scope = Some((activation, current));
    }

    /// Replay the deferred teardown of an inlined (or synchronous) task call:
    /// the work that `exec_task_call` runs after the body. Mirrors the original
    /// inline cleanup exactly.
    pub(super) fn unwind_task_frame(&mut self, mut c: TaskCleanup) {
        if !self.cg_task_events.is_empty() && let Some(name) = &c.task_name {
            self.sample_task_events(name, true);
        }
        // §13.5.2: the aliased leaves of a `ref` struct formal.
        self.ref_frame_flush();
        // A suspended call can resume after another activation updated the
        // same static output. Copy the current cell back into its frame.
        for (name, _) in c.output_bindings.iter().chain(&c.default_output_bindings) {
            if self.static_local_names.contains(name)
                && let Some(key) = self.static_local_key_for(name)
            {
                self.static_cell_sync(name, &key, false);
            }
        }
        // §13.5.3: a default may name an earlier formal.
        self.apply_default_formal_outputs(&c.default_output_bindings);
        if c.frame_scope_hint.is_some() {
            *self.name_resolve_hint.borrow_mut() = c.prev_hint.clone();
        }
        if let Some((activation, scope)) = c.caller_body_scope.take() {
            *self.activation_scope.borrow_mut() = activation;
            self.current_scope = scope;
        }
        if let Some(tn) = &c.task_name
            && !self.task_cleanup.iter().any(|frame| frame.task_name.as_ref() == Some(tn))
        {
            if let Some(set) = self.active_task_pids.get_mut(tn) {
                set.remove(&self.current_pid);
            }
        }
        // §21.2.1.7 `%m`: restore the caller's lexical scope.
        self.m_scope_stack = c.saved_m_scope;
        self.current_static_task = c.prev_static;
        self.current_auto_task = c.prev_auto;
        if c.pushed_method_this {
            self.this_stack.pop();
            self.class_context_stack.pop();
            self.method_local_base.pop();
            self.current_spec = c.saved_spec;
        }
        if c.modclass.take().is_some() {
            self.modclass_depth.set(self.modclass_depth.get() - 1);
            let scope = self
                .task_cleanup
                .iter()
                .rev()
                .find_map(|t| t.frame_scope_hint.clone())
                .or_else(|| self.process_scope_hint.get(&self.current_pid).cloned())
                .unwrap_or_default();
            *self.activation_scope.borrow_mut() = Some(scope.clone());
            self.current_scope = scope;
        }
        // §13.5.2/§25.9: preserve output identities before removing the
        // callee's binding frame, including an explicit null result.
        let vif_outputs: Vec<_> = c
            .output_bindings
            .iter()
            .filter_map(|(name, actual)| {
                self.local_vif_frame()?.bindings.get(name)?;
                Some((
                    actual.clone(),
                    self.iface_alias_for(name).unwrap_or_default(),
                ))
            })
            .collect();
        self.ref_binding_stack.pop();
        if let Some(frame) = self.ref_alias_stack.pop() {
            self.ref_pins_release(&frame);
        }
        self.ref_identity_stack.pop();
        self.refresh_ref_redirect_hot();
        self.local_iface_aliases.pop();
        if c.pushed_string_formals {
            self.task_string_formals.pop();
        }
        self.continue_flag = c.saved_continue;
        self.sync_static_locals();
        let locals = self.pop_local_frame_take().unwrap_or_default();
        for (port_name, caller_expr) in &c.output_bindings {
            if let Some(val) = locals.get(port_name) {
                if let Some(canon) = Self::decode_event_handle_value(val) {
                    self.assign_event_handle_canon(caller_expr, &canon);
                } else {
                    self.assign_value(caller_expr, val);
                }
            }
        }
        for (actual, bound) in vif_outputs {
            if bound.is_empty() {
                let null = Expression::new(ExprKind::Null, actual.span);
                self.bind_static_vif(&actual, &null);
                self.try_bind_virtual_iface(&actual, &null);
                self.assign_value(&actual, &Value::zero(32));
            } else {
                self.vif_bind_actual(&actual, &bound);
            }
        }
        let mut staged_wb: Vec<(String, String)> = Vec::new();
        for (param, caller) in &c.queue_writebacks.clone() {
            if caller.is_empty() || param == caller {
                continue;
            }
            let tmp = self.stage_queue_param(param);
            staged_wb.push((tmp, caller.clone()));
        }
        // Assoc / fixed-array formals copy element-wise, but the copy must be
        // APPLIED only after the caller's shadowed storage is restored below:
        // if the callee declares a local with the same bare name as the
        // caller's actual, the restore (`pop_and_restore_queue_frame`) wipes
        // the caller's bare-name elements — destroying an output/inout/ref
        // writeback done now. Mirror the function path (and the queue staging
        // above). An assoc or fixed-array formal's per-call key is torn down
        // by the restore, so its element data is staged onto a temp key.
        let assoc_params = std::mem::take(&mut c.assoc_params);
        let wb = c.array_writebacks.clone();
        let staged_arrays = self.stage_array_writebacks(&wb);
        let array_params = std::mem::take(&mut c.array_params);
        let assoc_wb = self.stage_assoc_writebacks(
            assoc_params
                .iter()
                .map(|(p, c, out)| (p.as_str(), c.as_str(), *out)),
        );
        self.break_flag = c.saved_break || self.dpi_unwinding;
        self.return_flag = c.saved_return || self.dpi_unwinding;
        self.pop_and_restore_queue_frame();
        // The caller's shadowed storage is restored above — now apply the
        // deferred assoc (from staged temp keys) and fixed-array writebacks,
        // then purge each formal.
        self.apply_assoc_writebacks(assoc_wb);
        for (param_name, caller_name, _is_out) in assoc_params {
            // `is_out` element copy already applied from the staged temp key
            // above — the formal's per-call key is gone by now, so calling
            // ``writeback_assoc_param`` again would wipe the restored
            // caller's data. Purge the formal's entries/registration alone.
            if param_name == caller_name {
                continue; // identity binding — the keys ARE the caller's
            }
            self.assoc_clear(&param_name, true);
            class_metadata!(self.assoc_tables, remove(&param_name));
            class_metadata!(self.module.associative_arrays, remove(&param_name));
            if !self.module.assoc_defaults.is_empty() {
                class_metadata!(self.module.assoc_defaults, remove(&param_name));
            }
        }
        self.writeback_array_args(&staged_arrays);
        self.purge_array_formals(&staged_arrays);
        for param_name in &array_params {
            let prefix = format!("{}[", param_name);
            let keys: Vec<String> = self.sig_keys_with_elem_prefix(&prefix);
            for k in keys {
                self.sig_remove(&k);
            }
            self.purge_array_formal(param_name);
        }
        for (tmp, caller) in staged_wb {
            self.writeback_queue_param(&tmp, &caller);
            self.drop_staged_queue(&tmp);
        }
        for saved in c.formal_metadata.into_iter().rev() {
            self.restore_formal_metadata(saved);
        }
        // The caller's own aliased copies: another process may have written
        // their actuals while the callee was parked.
        self.ref_frame_refresh();
    }

    /// Register the structural metadata a task/function FORMAL needs so that
    /// member and element selects on it resolve — the same registration a
    /// local `VarDecl` performs (see the packed-struct local path). Formals
    /// were bound as a flat `Value` in `local_stack` with NO metadata, so
    /// `p.field` on a struct-typed formal found no layout and read 0, while
    /// the identical struct declared as a LOCAL worked. Applies to ANSI and
    /// non-ANSI formals alike (both land here), and only to formals with no
    /// unpacked dimensions — unpacked-array formals own a separate copy-in
    /// path.
    /// ONE step through the typedef table. `resolve_typedef_chain` walks to the
    /// end and discards intermediate PACKED DIMENSIONS, so `typedef T1 [3:0] T2;`
    /// would collapse to `logic [7:0]` and the array-ness would be lost. The
    /// immediate definition is what carries the dims.
    pub(super) fn typedef_one_step(&self, dt: &DataType) -> DataType {
        if let DataType::TypeReference { name, .. } = dt {
            if let Some(inner) = self.module.typedef_types.get(&name.name.name) {
                return inner.clone();
            }
        }
        dt.clone()
    }

    /// §13.4: does a function's DECLARED return type denote a collECTION
    /// (queue, or unsized dynamic array)? A queue-typed typedef (e.g.
    /// `typedef chandle data_q[$];` for the uvm_regex_cache's
    /// `optional_data` = `DATA_T[$]`) is a `TypeReference` whose queue-ness
    /// lives in `typedef_unpacked_dims`, not the return `DataType` itself.
    /// Used by the `Return` handler to route a queue-LITERAL return value
    /// (`return '{a,b}` / `return '{}`) through the whole-collection snapshot
    /// so the caller's `q = f()` copies the full queue (an empty `'{}` must
    /// yield size 0, and `'{a,b}` must keep both elements).
    /// §7.10.5: the bounded-queue capacity (element count) implied by a
    /// function return type's leading `[$:N]` dimension, if any. `None` for
    /// an unbounded queue, a fixed array, or a non-collection type.
    pub(super) fn ret_queue_max_size(&self, dt: &DataType) -> Option<u32> {
        use crate::ast::types::UnpackedDimension as UD;
        let dims = self.fn_ret_coll_dims(dt)?;
        let Some(UD::Queue {
            max_size: Some(bound),
            ..
        }) = dims.first()
        else {
            return None;
        };
        // The bound is a constant expression (usually an integer literal).
        let b = crate::elaborate::const_eval_i64_with_params(
            bound,
            Some(&self.module.parameters),
        )?;
        Self::bounded_queue_capacity(b)
    }

    /// The unpacked dimensions of a function return type that names a
    /// queue, dynamic or associative array typedef, or a one-dimensional
    /// fixed unpacked array; `None` otherwise.
    pub(super) fn fn_ret_coll_dims(
        &self,
        dt: &DataType,
    ) -> Option<Vec<crate::ast::types::UnpackedDimension>> {
        use crate::ast::types::UnpackedDimension as UD;
        let dims = self.named_type_unpacked_dims(dt)?;
        (matches!(
            dims.first(),
            Some(UD::Queue { .. } | UD::Unsized(_) | UD::Associative { .. })
        ) || (dims.len() == 1
            && matches!(dims.first(), Some(UD::Range { .. } | UD::Expression { .. }))))
        .then_some(dims)
    }

    /// §7.4.5, §6.18: the dimensions of a type that names a fixed unpacked
    /// array of two or more dimensions (`typedef int arr_t [2][3];`).
    pub(super) fn typedef_fixed_nd_dims(
        &self,
        dt: &DataType,
    ) -> Option<Vec<crate::ast::types::UnpackedDimension>> {
        use crate::ast::types::UnpackedDimension as UD;
        self.named_type_unpacked_dims(dt).filter(|dims| {
            dims.len() >= 2
                && dims
                    .iter()
                    .all(|d| matches!(d, UD::Range { .. } | UD::Expression { .. }))
        })
    }

    /// §6.18: the unpacked dimensions of the typedef `dt` names.
    pub(super) fn named_type_unpacked_dims(
        &self,
        dt: &DataType,
    ) -> Option<Vec<crate::ast::types::UnpackedDimension>> {
        let DataType::TypeReference {
            name, dimensions, ..
        } = dt
        else {
            return None;
        };
        // A class type is never a collection.
        if !dimensions.is_empty()
            || (name.scopes.is_empty() && self.module.classes.contains_key(&name.name.name))
        {
            return None;
        }
        let start = self
            .class_context_stack
            .last()
            .and_then(|c| c.as_deref())
            .unwrap_or("");
        if name.scopes.is_empty() {
            Self::typedef_dims_via_tables(&self.module, start, &name.name.name)
        } else {
            Self::typedef_dims_via_tables(&self.module, start, &name.qualified())
                .or_else(|| Self::typedef_dims_via_tables(&self.module, start, &name.name.name))
        }
    }

    /// Is `func` a call of a module/package function whose return type is
    /// a queue, dynamic or associative array typedef?
    pub(super) fn call_returns_collection(&self, func: &Expression) -> bool {
        self.call_ret_coll_dims(func).is_some()
    }

    /// The unpacked dimensions of the collection `func` returns
    /// ([`Self::fn_ret_coll_dims`]), `None` when it returns none.
    pub(super) fn call_ret_coll_dims(
        &self,
        func: &Expression,
    ) -> Option<Vec<crate::ast::types::UnpackedDimension>> {
        // §13.4: a METHOD returning a collection (`o.build().size()`,
        // `B::make().size()`): the receiver's class, or the scope class of a
        // static call, declares it. Only module functions were recognized,
        // so the collection method ran on nothing and answered 0.
        let (recv, mname): (Option<std::borrow::Cow<'_, Expression>>, &str) = match &func.kind {
            ExprKind::Ident(h) if h.path.len() >= 2 => {
                let mname = h.path[h.path.len() - 1].name.name.as_str();
                // §26.3: `pkg::f()` names the package's function.
                if h.path.len() == 2 && self.module.packages.contains(&h.path[0].name.name) {
                    return self.pkg_function_ret_coll_dims(&h.path[0].name.name, mname);
                }
                let mut r = h.clone();
                r.path.pop();
                r.cached_signal_id = crate::ast::cache::SignalCache::new(None);
                (
                    Some(std::borrow::Cow::Owned(Expression::new(
                        ExprKind::Ident(Box::new(*r)),
                        func.span,
                    ))),
                    mname,
                )
            }
            ExprKind::MemberAccess(bx_member_access) => { let (expr, member) = (&bx_member_access.expr, &bx_member_access.member); (
                Some(std::borrow::Cow::Borrowed(&**expr)),
                member.name.as_str(),
            ) },
            _ => (None, ""),
        };
        if let Some(recv) = recv {
            let class = match &recv.kind {
                ExprKind::Ident(rh)
                    if rh.path.len() == 1
                        && self.module.classes.contains_key(&rh.path[0].name.name) =>
                {
                    Some(rh.path[0].name.name.clone())
                }
                ExprKind::Ident(rh)
                    if rh.path.len() == 1
                        && self.module.packages.contains(&rh.path[0].name.name) =>
                {
                    return self.pkg_function_ret_coll_dims(&rh.path[0].name.name, mname);
                }
                // §8.11: `this.f()` is a method of the executing class.
                ExprKind::This => self.class_context_stack.last().cloned().flatten(),
                _ => self.get_expr_type_name(&recv),
            };
            return class.and_then(|cn| self.class_method_ret_coll_dims(&cn, mname)?);
        }
        let ExprKind::Ident(h) = &func.kind else {
            return None;
        };
        let seg = h.path.last()?;
        // §8.20, §23.9: a bare call inside a class method binds to the class
        // chain before a module function of the same name.
        if let Some(cls) = self.class_context_stack.last().and_then(|c| c.as_deref())
            && let Some(found) = self.class_method_ret_coll_dims(cls, &seg.name.name)
        {
            return found;
        }
        let fd = self.module.functions.get(&seg.name.name)?;
        self.fn_ret_coll_dims(&fd.return_type)
            .or_else(|| self.typedef_fixed_nd_dims(&fd.return_type))
    }

    /// The collection dimensions of what the method `name` that `cls`'s
    /// chain declares first returns (its prototype's return type: an
    /// `extern` or `pure virtual` declaration counts); `None` when no class
    /// in the chain declares it.
    #[allow(clippy::type_complexity)]
    fn class_method_ret_coll_dims(
        &self,
        cls: &str,
        name: &str,
    ) -> Option<Option<Vec<crate::ast::types::UnpackedDimension>>> {
        use crate::ast::decl::ClassMethodKind as Kind;
        let mut cur = self.module.classes.get(cls);
        // The extends chain is acyclic; the bound guards a malformed one.
        for _ in 0..=self.module.classes.len() {
            let cd = cur?;
            if let Some(m) = cd.methods.get(name) {
                return Some(match &m.kind {
                    Kind::Function(f) | Kind::Extern(f) | Kind::PureVirtual(f) => {
                        self.fn_ret_coll_dims(&f.return_type)
                            .or_else(|| self.typedef_fixed_nd_dims(&f.return_type))
                    }
                    Kind::Task(_) => None,
                });
            }
            cur = self.module.classes.get(cd.extends.as_deref()?);
        }
        None
    }

    /// The collection dimensions of what package `pkg`'s function `name`
    /// returns.
    fn pkg_function_ret_coll_dims(
        &self,
        pkg: &str,
        name: &str,
    ) -> Option<Vec<crate::ast::types::UnpackedDimension>> {
        let key = format!("{pkg}::{name}");
        self.module
            .functions
            .get(&key)
            .or_else(|| {
                self.module.functions.get(name).filter(|_| {
                    self.module.pkg_subr_owner.get(name).map(|s| s.as_str()) == Some(pkg)
                })
            })
            .and_then(|fd| {
                self.fn_ret_coll_dims(&fd.return_type)
                    .or_else(|| self.typedef_fixed_nd_dims(&fd.return_type))
            })
    }

    pub(super) fn fn_returns_collection(&self, dt: &DataType) -> bool {
        self.fn_ret_coll_dims(dt).is_some_and(|dims| {
            !matches!(
                dims.first(),
                Some(crate::ast::types::UnpackedDimension::Associative { .. })
            )
        })
    }

    /// Does some `name.<rest>` key exist in `packed_signal_elem_widths`?
    /// Backed by the lazily-built prefix index — see `elem_dotted_bases`.
    pub(super) fn elem_base_has_dotted(&self, name: &str) -> bool {
        let mut cell = self.elem_dotted_bases.borrow_mut();
        let set = cell.get_or_insert_with(|| {
            let mut s: HashSet<String> = HashSet::default();
            for key in self.module.packed_signal_elem_widths.keys() {
                let bytes = key.as_bytes();
                for (i, b) in bytes.iter().enumerate() {
                    if *b == b'.' {
                        s.insert(key[..i].to_string());
                    }
                }
            }
            s
        });
        set.contains(name)
    }

    /// Keep the prefix index in step with a key being INSERTED into
    /// `packed_signal_elem_widths`. No-op until the index is first built —
    /// the build scan will see the key.
    pub(super) fn note_elem_width_key(&self, key: &str) {
        if !key.contains('.') {
            return;
        }
        if let Some(set) = self.elem_dotted_bases.borrow_mut().as_mut() {
            let bytes = key.as_bytes();
            for (i, b) in bytes.iter().enumerate() {
                if *b == b'.' {
                    set.insert(key[..i].to_string());
                }
            }
        }
    }

    /// Whether the metadata registered under `name` makes member or element
    /// selects of it resolve: a packed struct's field layout, or the
    /// dimensions of a multidimensional packed array.
    pub(super) fn formal_meta_has_selects(&self, name: &str) -> bool {
        self.module.struct_members.contains_key(name)
            || self.module.packed_struct_fields.contains_key(name)
            || self.module.packed_signal_elem_widths.contains_key(name)
            || self
                .module
                .packed_full_dims
                .get(name)
                .is_some_and(|d| d.len() > 1)
    }

    /// The running process is back in its task frames. The select metadata
    /// of a formal is keyed by the formal's NAME in tables every process
    /// shares, and a call restores the caller's entry when it returns: an
    /// activation that parks finds, on resuming, whatever another process's
    /// call (the same task's other activation, or a task with a formal of
    /// that name) registered or restored meanwhile, so `s.a` of a packed
    /// struct formal read nothing. Install this process's own again,
    /// outermost frame first.
    pub(super) fn reinstall_struct_formal_meta(&mut self) {
        if self.ref_park_flags & super::ref_aliases::REF_PARK_META == 0
            || !self
                .task_cleanup
                .iter()
                .any(|c| !c.struct_formal_meta.is_empty())
        {
            return;
        }
        let frames = std::mem::take(&mut self.task_cleanup);
        for c in &frames {
            for (name, own) in &c.struct_formal_meta {
                let same = self.module.struct_members.get(name).map(|m| m.as_slice())
                    == own.struct_members.as_deref()
                    && self
                        .module
                        .packed_struct_fields
                        .get(name)
                        .map(|f| f.as_slice())
                        == own.packed_fields.as_deref()
                    && self.module.packed_full_dims.get(name).map(|d| d.as_slice())
                        == own.packed_dimensions.as_deref()
                    && self.module.packed_signal_elem_widths.get(name).copied()
                        == own
                            .packed_element_widths
                            .iter()
                            .find(|(k, _)| k == name)
                            .map(|(_, w)| *w);
                if !same {
                    self.restore_formal_parts(name, own.clone());
                }
            }
        }
        self.task_cleanup = frames;
    }

    pub(super) fn snapshot_formal_metadata(&self, name: &str) -> FormalMetadataSnapshot {
        FormalMetadataSnapshot {
            name: name.to_string(),
            parts: self.snapshot_formal_parts(name),
        }
    }

    /// Formal-metadata write barrier: called before any write to the
    /// tables `snapshot_formal_parts` reads, with the written key. Every open
    /// class-method save (see `MetaFrame`) that names the key's base and has
    /// no snapshot yet takes it now.
    #[inline]
    pub(super) fn meta_note(&mut self, key: &str) {
        if self.meta_pending != 0 {
            // The innermost save's filter covers every open save's names.
            let bits = meta_key_bits(key);
            if self
                .meta_frames
                .last()
                .is_some_and(|f| f.cum_bloom & bits == bits)
            {
                self.meta_note_slow(key, bits);
            }
        }
    }

    #[inline(never)]
    pub(super) fn meta_note_slow(&mut self, key: &str, bits: u64) {
        // `packed_signal_elem_widths` also keys `name.member` under `name`.
        let base = key.split('.').next().unwrap_or(key);
        for i in (0..self.meta_frames.len()).rev() {
            let frame = &self.meta_frames[i];
            if frame.full || frame.unsaved_bloom & bits != bits {
                continue;
            }
            let plan = frame.plan.clone();
            let saved = frame.saved;
            let n = plan.meta_ks.len();
            if n > 64 {
                // More than 64 names: the first write saves all of them.
                if plan.meta_ks.iter().any(|&k| plan.meta_name(k) == base) {
                    for &k in &plan.meta_ks {
                        let snap = self.snapshot_formal_parts(plan.meta_name(k));
                        self.meta_frames[i].parts.push((k, snap));
                    }
                    self.meta_frames[i].full = true;
                    self.meta_pending -= 1;
                }
            } else {
                for pos in 0..n {
                    let bit = 1u64 << pos;
                    if plan.meta_bits[pos] != bits || saved & bit != 0 {
                        continue;
                    }
                    let k = plan.meta_ks[pos];
                    if plan.meta_name(k) != base {
                        continue;
                    }
                    let snap = self.snapshot_formal_parts(base);
                    let frame = &mut self.meta_frames[i];
                    frame.parts.push((k, snap));
                    frame.saved |= bit;
                    frame.unsaved_bloom = (0..n)
                        .filter(|p| frame.saved & (1u64 << p) == 0)
                        .fold(0, |acc, p| acc | plan.meta_bits[p]);
                    if frame.saved.count_ones() as usize == n {
                        frame.full = true;
                        self.meta_pending -= 1;
                    }
                    break;
                }
            }
            if self.meta_pending == 0 {
                break;
            }
        }
    }

    /// `snapshot_formal_metadata` without the owned name, for a caller that
    /// keeps the name itself.
    pub(super) fn snapshot_formal_parts(&self, name: &str) -> FormalMetaParts {
        // Fast path: no dotted `name.<member>` key exists, so the only
        // possible entry is the exact key — one lookup instead of a scan of
        // the whole design-sized map.
        let packed_element_widths = if self.elem_base_has_dotted(name) {
            self.module
                .packed_signal_elem_widths
                .iter()
                .filter(|(key, _)| {
                    key.as_str() == name
                        || key
                            .strip_prefix(name)
                            .is_some_and(|rest| rest.starts_with('.'))
                })
                .map(|(key, width)| (key.clone(), *width))
                .collect()
        } else {
            self.module
                .packed_signal_elem_widths
                .get_key_value(name)
                .map(|(key, width)| vec![(key.clone(), *width)])
                .unwrap_or_default()
        };
        FormalMetaParts {
            declared_type: self.module.var_decl_types.get_shared(name).cloned(),
            struct_members: self.module.struct_members.get(name).map(|m| m.to_vec()),
            packed_fields: self
                .module
                .packed_struct_fields
                .get(name)
                .map(|f| f.to_vec()),
            packed_element_widths,
            packed_dimensions: self.module.packed_full_dims.get(name).map(|d| d.to_vec()),
            class_type: self.var_class_types.get(name).cloned(),
            typedef_type: self.var_typedef_types.get(name).cloned(),
            mixed_packed: self.mixed_packed_vars.contains(name),
        }
    }

    pub(super) fn clear_formal_metadata(&mut self, name: &str) {
        self.meta_note(name);
        class_metadata!(self.module.var_decl_types, remove(name));
        class_metadata!(self.module.struct_members, remove(name));
        class_metadata!(self.module.packed_struct_fields, remove(name));
        self.clear_formal_elem_widths(name);
        class_metadata!(self.module.packed_full_dims, remove(name));
        class_metadata!(self.var_class_types, remove(name));
        class_metadata!(self.var_typedef_types, remove(name));
        class_metadata!(self.mixed_packed_vars, remove(name));
        class_metadata!(self.mixed_local_two_state, remove(name));
    }

    /// The `packed_signal_elem_widths` part of `clear_formal_metadata`.
    pub(super) fn clear_formal_elem_widths(&mut self, name: &str) {
        self.meta_note(name);
        if self.elem_base_has_dotted(name) {
            let metadata = &mut self.class_metadata_keys;
            self.module.packed_signal_elem_widths.retain(|key, _| {
                let keep = key.as_str() != name
                    && !key
                        .strip_prefix(name)
                        .is_some_and(|rest| rest.starts_with('.'));
                if !keep {
                    metadata.forget(
                        super::heap_gc::ClassMetadataField::ModulePackedSignalElemWidths,
                        key,
                    );
                }
                keep
            });
            // Every `name.…` key is gone; later calls for this base take the
            // fast path again. (Deeper stale prefixes like `name.sub` may
            // linger — over-approximation, costs a scan, never correctness.)
            if let Some(set) = self.elem_dotted_bases.borrow_mut().as_mut() {
                set.remove(name);
            }
        } else {
            class_metadata!(self.module.packed_signal_elem_widths, remove(name));
        }
    }

    /// Start logging the declarations of the activation whose frame was just
    /// pushed (see `decl_shadow_log`).
    pub(super) fn open_decl_shadow_frame(&mut self) {
        if let Some(&frame_gen) = self.local_gen_stack.last() {
            self.decl_shadow_log.push(DeclShadowFrame {
                frame_gen,
                epoch: self.nested_run_epoch,
                saves: Vec::new(),
                fresh_strings: Vec::new(),
                fresh_names: Vec::new(),
            });
        }
    }

    /// Record what a declaration of `name` (of type `dt`) in the logging
    /// activation is about to overwrite — once per name, and only when there
    /// is something to put back: a fresh name has no metadata, and one whose
    /// recorded type is trivially the same gets identical metadata again.
    pub(super) fn note_decl_shadow(&mut self, name: &str, dt: &DataType) {
        let Some(top) = self.decl_shadow_log.last() else {
            return;
        };
        if self.local_gen_stack.last() != Some(&top.frame_gen) {
            return;
        }
        match self.module.var_decl_types.get(name) {
            Some(old) if Self::dt_trivially_equal(old, dt) => return,
            None if !self.width_contains_key(name) => {
                // §6.21: a fresh `string` local still adds its name to the
                // global `string_signals` set, where a later task's same-named
                // enum formal read as text (`256 >= 16` compared false). Take
                // just that flag back when the activation ends.
                if self.dt_is_string(dt)
                    && !self.string_signals.contains(name)
                    && let Some(top) = self.decl_shadow_log.last_mut()
                    && !top.fresh_strings.iter().any(|n| n == name)
                {
                    top.fresh_strings.push(name.to_string());
                }
                // What the declaration registers under the bare name goes when
                // the activation ends (`drop_fresh_local_geometry`).
                if let Some(top) = self.decl_shadow_log.last_mut()
                    && !top.fresh_names.iter().any(|n| n == name)
                {
                    top.fresh_names.push(name.to_string());
                }
                return;
            }
            _ => {}
        }
        if top.saves.iter().any(|d| d.meta.name == name) {
            return;
        }
        // No liveness filter: the displaced entries may belong to a task
        // SUSPENDED in another process (its frames are swapped out, so
        // neither `local_stack` nor the signal maps show them). A function
        // run meanwhile — a predictor's `uvm_reg_bus_op rw` while a
        // register task holds `uvm_reg_item rw` — would otherwise leave its
        // struct layout behind, and the task's `rw.status = ...` then wrote
        // a bit slice into the handle. Putting back a finished call's stale
        // entries is harmless: it is the state from before this call.
        let save = DeclShadow {
            width: self.width_get(name),
            signed: self.signed_signals.contains(name),
            real: self.real_signals.contains(name),
            string: self.string_signals.contains(name),
            meta: self.take_formal_metadata(name),
        };
        if let Some(top) = self.decl_shadow_log.last_mut() {
            top.saves.push(save);
        }
    }

    /// Two declared types that are the same built-in or plain named type
    /// (no packed dimensions or type arguments). Anything else compares
    /// unequal.
    pub(super) fn dt_trivially_equal(a: &DataType, b: &DataType) -> bool {
        match (a, b) {
            (DataType::Simple { kind: x, .. }, DataType::Simple { kind: y, .. }) => x == y,
            (DataType::Real { kind: x, .. }, DataType::Real { kind: y, .. }) => x == y,
            (
                DataType::IntegerAtom {
                    kind: k1,
                    signing: s1,
                    ..
                },
                DataType::IntegerAtom {
                    kind: k2,
                    signing: s2,
                    ..
                },
            ) => k1 == k2 && s1 == s2,
            (
                DataType::IntegerVector {
                    kind: k1,
                    signing: s1,
                    dimensions: d1,
                    ..
                },
                DataType::IntegerVector {
                    kind: k2,
                    signing: s2,
                    dimensions: d2,
                    ..
                },
            ) => k1 == k2 && s1 == s2 && d1.is_empty() && d2.is_empty(),
            (
                DataType::TypeReference {
                    name: n1,
                    dimensions: d1,
                    type_args: t1,
                    ..
                },
                DataType::TypeReference {
                    name: n2,
                    dimensions: d2,
                    type_args: t2,
                    ..
                },
            ) => {
                n1.name.name == n2.name.name
                    && n1.qualified() == n2.qualified()
                    && d1.is_empty()
                    && d2.is_empty()
                    && t1.is_empty()
                    && t2.is_empty()
            }
            _ => false,
        }
    }

    /// `snapshot_formal_metadata` that MOVES the entries out instead of
    /// cloning them: the declaration about to run re-registers its own.
    pub(super) fn take_formal_metadata(&mut self, name: &str) -> FormalMetadataSnapshot {
        self.meta_note(name);
        let packed_element_widths = if self.elem_base_has_dotted(name) {
            let snap = self.snapshot_formal_parts(name).packed_element_widths;
            for (k, _) in &snap {
                class_metadata!(self.module.packed_signal_elem_widths, remove(k));
            }
            snap
        } else {
            class_metadata!(self.module.packed_signal_elem_widths, remove_entry(name))
                .into_iter()
                .collect()
        };
        FormalMetadataSnapshot {
            name: name.to_string(),
            parts: FormalMetaParts {
                declared_type: class_metadata!(self.module.var_decl_types, remove(name)),
                struct_members: class_metadata!(self.module.struct_members, remove(name))
                    .map(|m| m.to_vec()),
                packed_fields: class_metadata!(self.module.packed_struct_fields, remove(name))
                    .map(|f| f.to_vec()),
                packed_element_widths,
                packed_dimensions: class_metadata!(self.module.packed_full_dims, remove(name))
                    .map(|d| d.to_vec()),
                class_type: class_metadata!(self.var_class_types, remove(name)),
                typedef_type: class_metadata!(self.var_typedef_types, remove(name)),
                mixed_packed: class_metadata!(self.mixed_packed_vars, remove(name)),
            },
        }
    }

    /// End the logging activation (its frame still on top): put back what
    /// its declarations displaced, unless other processes ran meanwhile.
    pub(super) fn close_decl_shadow_frame(&mut self) {
        let Some(&frame_gen) = self.local_gen_stack.last() else {
            return;
        };
        let Some(pos) = self
            .decl_shadow_log
            .iter()
            .rposition(|f| f.frame_gen == frame_gen)
        else {
            return;
        };
        // Anything above belongs to an activation that never closed (an
        // unwound body); it can no longer be restored safely.
        self.decl_shadow_log.truncate(pos + 1);
        let Some(frame) = self.decl_shadow_log.pop() else {
            return;
        };
        if frame.epoch != self.nested_run_epoch {
            return;
        }
        for n in &frame.fresh_strings {
            class_metadata!(self.string_signals, remove(n));
        }
        for n in &frame.fresh_names {
            self.drop_fresh_local_geometry(n);
        }
        self.restore_decl_shadows(frame.saves);
    }

    /// §23.9/#916: a FRESH local (no earlier metadata under its name) of a
    /// non-plain type — a packed-of-packed `u8_t [0:7] v`, a vector with an
    /// offset range, a struct, a typedef — registered its geometry under the
    /// bare name; nothing was saved for it, so nothing put it back when the
    /// activation ended. Another subroutine's plain local `v` running
    /// compiled (its declaration never reaches the interpreter) then read the
    /// stale geometry on a fallback statement: `v[col*8 +: 8] = …` on a
    /// `logic [63:0] v` landed as a one-byte element write. The name's
    /// metadata goes back to absent, as before the call. A plain name whose
    /// declaration registered nothing but its width keeps the cheap path.
    fn drop_fresh_local_geometry(&mut self, name: &str) {
        let m = &self.module;
        let non_plain = m
            .var_decl_types
            .get(name)
            .is_some_and(|dt| !Self::decl_type_is_plain(dt));
        if !non_plain
            && !m.packed_full_dims.contains_key(name)
            && !m.packed_signal_elem_widths.contains_key(name)
            && !m.packed_struct_fields.contains_key(name)
            && !m.struct_members.contains_key(name)
        {
            return;
        }
        drop(self.take_formal_metadata(name));
        self.widths.remove(name);
        class_metadata!(self.signed_signals, remove(name));
        class_metadata!(self.real_signals, remove(name));
        class_metadata!(self.string_signals, remove(name));
        class_metadata!(self.mixed_packed_vars, remove(name));
        class_metadata!(self.mixed_local_two_state, remove(name));
    }

    /// A declared type whose registration is only its width and signedness:
    /// an integer atom, a real, a string or class handle, or a vector with at
    /// most one packed dimension (an offset range still registers
    /// `packed_full_dims`, which the callers check separately). Anything else
    /// (a typedef, a struct, an enum, a packed-of-packed vector) registers
    /// geometry under the bare name.
    pub(super) fn decl_type_is_plain(dt: &DataType) -> bool {
        match dt {
            DataType::IntegerAtom { .. } | DataType::Real { .. } | DataType::Simple { .. } => true,
            DataType::IntegerVector { dimensions, .. } | DataType::Implicit { dimensions, .. } => {
                dimensions.len() <= 1
            }
            _ => false,
        }
    }

    pub(super) fn restore_decl_shadows(&mut self, saves: Vec<DeclShadow>) {
        for d in saves.into_iter().rev() {
            let name = d.meta.name.clone();
            match d.width {
                Some(w) => {
                    self.widths.insert(name.clone(), w);
                }
                None => {
                    self.widths.remove(&name);
                }
            }
            if d.signed {
                class_metadata!(self.signed_signals, insert(name.clone()));
            } else {
                class_metadata!(self.signed_signals, remove(&name));
            }
            if d.real {
                class_metadata!(self.real_signals, insert(name.clone()));
            } else {
                class_metadata!(self.real_signals, remove(&name));
            }
            if d.string {
                class_metadata!(self.string_signals, insert(name));
            } else {
                class_metadata!(self.string_signals, remove(&name));
            }
            self.restore_formal_metadata(d.meta);
        }
    }

    pub(super) fn restore_formal_metadata(&mut self, saved: FormalMetadataSnapshot) {
        self.restore_formal_parts(&saved.name, saved.parts);
    }

    /// `restore_formal_metadata` for a snapshot taken by
    /// `snapshot_formal_parts`.
    pub(super) fn restore_formal_parts(&mut self, name: &str, saved: FormalMetaParts) {
        self.displace_local_meta(name);
        self.meta_note(name);
        // Each table ends up holding exactly the snapshot's entry for the
        // name: overwritten in place or removed, without the clear pass.
        macro_rules! put {
            ($field:ident, $saved:expr) => {
                match $saved {
                    Some(value) => match self.$field.get_mut(name) {
                        Some(slot) => *slot = value,
                        None => {
                            class_metadata!(self.$field, insert(name.to_owned(), value));
                        }
                    },
                    None => {
                        class_metadata!(self.$field, remove(name));
                    }
                }
            };
        }
        match saved.declared_type {
            Some(ty) => {
                class_metadata!(
                    self.module.var_decl_types,
                    insert_shared(name.to_string(), ty)
                );
            }
            None => {
                class_metadata!(self.module.var_decl_types, remove(name));
            }
        }
        macro_rules! put_shared {
            ($field:ident, $saved:expr) => {
                match $saved {
                    Some(value) => {
                        class_metadata!(self.module.$field, insert(name.to_owned(), value));
                    }
                    None => {
                        class_metadata!(self.module.$field, remove(name));
                    }
                }
            };
        }
        put_shared!(struct_members, saved.struct_members);
        put_shared!(packed_struct_fields, saved.packed_fields);
        let mut elem_widths = saved.packed_element_widths;
        if elem_widths.iter().all(|(key, _)| key == name) && !self.elem_base_has_dotted(name) {
            // Only the exact key can be involved: overwrite or remove it.
            match elem_widths.pop() {
                Some((key, width)) => match self.module.packed_signal_elem_widths.get_mut(name) {
                    Some(slot) => *slot = width,
                    None => {
                        class_metadata!(self.module.packed_signal_elem_widths, insert(key, width));
                    }
                },
                None => {
                    class_metadata!(self.module.packed_signal_elem_widths, remove(name));
                }
            }
        } else {
            self.clear_formal_elem_widths(name);
            for (key, width) in elem_widths {
                if key != name {
                    self.note_formal_meta_key(name, &key);
                }
                self.note_elem_width_key(&key);
                class_metadata!(self.module.packed_signal_elem_widths, insert(key, width));
            }
        }
        put_shared!(packed_full_dims, saved.packed_dimensions);
        put!(var_class_types, saved.class_type);
        put!(var_typedef_types, saved.typedef_type);
        if saved.mixed_packed {
            class_metadata!(self.mixed_packed_vars, insert(name.to_string()));
            self.refresh_mixed_local_two_state(name);
        } else {
            class_metadata!(self.mixed_packed_vars, remove(name));
            class_metadata!(self.mixed_local_two_state, remove(name));
        }
    }

    /// §7.4.1/§13.5: a plain vector formal or return variable of a class
    /// method binds without `register_formal_type_metadata`, so a range
    /// other than `[w-1:0]` (`input logic [0:7] f`) was never recorded and
    /// `f[0]` read and wrote bit 0, or another scope's range under the name
    /// was used. Record the variable's own range, or drop that entry, behind
    /// the method's metadata save (`meta_note`).
    pub(super) fn note_plain_formal_range(&mut self, name: &str, dt: &DataType) {
        // A plain formal also shadows a module array's element width.
        if self.module.packed_signal_elem_widths.contains_key(name) {
            self.meta_note(name);
            class_metadata!(self.module.packed_signal_elem_widths, remove(name));
        }
        let dims = match dt {
            DataType::IntegerVector { dimensions, .. } | DataType::Implicit { dimensions, .. }
                if dimensions.len() == 1 =>
            {
                super::elaborate::packed_full_dims_of(dt, &self.module.parameters)
            }
            _ => None,
        };
        match dims {
            Some(d) if self.module.packed_full_dims.get(name).map(|x| x.as_slice()) != Some(d.as_slice()) => {
                self.meta_note(name);
                class_metadata!(self.module.packed_full_dims, insert(name.to_string(), d));
            }
            None if self.module.packed_full_dims.contains_key(name) => {
                self.meta_note(name);
                class_metadata!(self.module.packed_full_dims, remove(name));
            }
            _ => {}
        }
    }

    pub(super) fn register_formal_type_metadata(
        &mut self,
        name: &str,
        dt: &DataType,
        no_unpacked_dims: bool,
    ) {
        // `clear_formal_metadata` notes `name` before any write.
        self.displace_local_meta(name);
        self.clear_formal_metadata(name);
        // §8.25, §13.5: a formal of a packed struct named through a class
        // specialization (`box#(PX)::item_t x`) is that specialization's
        // struct; the bare `item_t` names the default specialization's. An
        // argument read from the executing class is bound first (§6.20.2).
        let bound = self.scope_args_bound_in_ctx(dt);
        let spec = self.design_specialized_decl_type(bound.as_ref().unwrap_or(dt));
        let dt = spec.as_ref().unwrap_or(dt);
        if let Some(members) = super::elaborate::struct_member_names(dt, &self.module.typedef_types)
            && !members.is_empty()
        {
            class_metadata!(
                self.module.struct_members,
                insert(name.to_string(), members)
            );
        }
        class_metadata!(
            self.module.var_decl_types,
            insert(name.to_string(), dt.clone())
        );
        if let DataType::TypeReference {
            name: type_name,
            type_args,
            ..
        } = dt
        {
            let type_name = type_name.name.name.clone();
            // Class check first — a class name can also key the typedef
            // WIDTH table, which misfiled class-typed formals into the
            // typedef maps (`class_of_var` missed them).
            if self.module.classes.contains_key(&type_name) {
                class_metadata!(self.var_class_types, insert(name.to_string(), type_name));
                self.note_formal_type_args(name, type_args);
            } else if self.module.enum_members.contains_key(&type_name)
                || self.module.typedefs.contains_key(&type_name)
            {
                class_metadata!(self.var_typedef_types, insert(name.to_string(), type_name));
            }
        }
        if !no_unpacked_dims {
            // §7.4.1 / §13.5: unpacked formals still have a packed element
            // type. Keep that geometry below their unpacked indices.
            if let Some(dims) = super::elaborate::packed_full_dims_chained(
                dt,
                &self.module.parameters,
                &self.module.typedef_types,
            )
            .filter(|dims| dims.len() > 1)
            {
                class_metadata!(self.module.packed_full_dims, insert(name.to_string(), dims));
                if let Some(width) = self.ast_decl_elem_width(dt) {
                    class_metadata!(
                        self.module.packed_signal_elem_widths,
                        insert(name.to_string(), width)
                    );
                }
            }
            return;
        }
        // A built-in scalar or a plain class has no element width, struct
        // layout or typedef-carried shape: only a vector's own
        // non-normalized range can apply.
        if Self::type_is_plain_scalar(dt) || self.plain_class_ref(dt).is_some() {
            if let Some(fdims) = super::elaborate::packed_full_dims_of(dt, &self.module.parameters)
            {
                class_metadata!(
                    self.module.packed_full_dims,
                    insert(name.to_string(), fdims)
                );
            }
            return;
        }
        let dt1 = self.typedef_one_step(dt);
        if let Some(ew) = super::elaborate::packed_inner_elem_width(
            dt,
            &self.module.parameters,
            &self.module.typedefs,
        )
        .or_else(|| {
            super::elaborate::packed_inner_elem_width(
                &dt1,
                &self.module.parameters,
                &self.module.typedefs,
            )
        }) {
            class_metadata!(
                self.module.packed_signal_elem_widths,
                insert(name.to_string(), ew)
            );
        }
        if let Some(fdims) = super::elaborate::packed_full_dims_of(dt, &self.module.parameters)
            .or_else(|| super::elaborate::packed_full_dims_of(&dt1, &self.module.parameters))
            .or_else(|| {
                super::elaborate::packed_full_dims_chained(
                    dt,
                    &self.module.parameters,
                    &self.module.typedef_types,
                )
            })
            .or_else(|| self.struct_array_full_dims(dt))
        {
            class_metadata!(
                self.module.packed_full_dims,
                insert(name.to_string(), fdims)
            );
        }
        if let DataType::Struct(su) = self.resolve_dt_in_ctx(dt) {
            for m in &su.members {
                let (ew, fd) = super::elaborate::packed_member_meta(
                    &m.data_type,
                    &self.module.parameters,
                    &self.module.typedefs,
                    &self.module.typedef_types,
                );
                for mdecl in &m.declarators {
                    let key = format!("{}.{}", name, mdecl.name.name);
                    // §7.2: a packed member of an unpacked formal is a
                    // frame cell with its own field offsets.
                    if !su.packed
                        && let Some(fields) = self.packed_struct_layout_in_ctx(&m.data_type)
                        && !fields.is_empty()
                    {
                        self.note_formal_meta_key(name, &key);
                        self.meta_note(&key);
                        class_metadata!(self.module.packed_struct_fields, insert(key.clone(), fields));
                    }
                    if ew.is_some() || fd.is_some() {
                        self.note_formal_meta_key(name, &key);
                    }
                    if let Some(ew) = ew {
                        self.note_elem_width_key(&key);
                        class_metadata!(
                            self.module.packed_signal_elem_widths,
                            insert(key.clone(), ew)
                        );
                    }
                    // §7.4.1: every dimension, so `a.f0[i][j][k]` of a
                    // typedef-element member selects an element at each index.
                    if let Some(fd) = &fd {
                        self.meta_note(&key);
                        class_metadata!(self.module.packed_full_dims, insert(key, fd.clone()));
                    }
                }
            }
        }
        if let Some(fields) = self.packed_struct_layout_in_ctx(dt)
            && !fields.is_empty()
            && self
                .module
                .packed_struct_fields
                .get(name)
                .is_none_or(|cur| cur.as_slice() != fields.as_slice())
        {
            class_metadata!(
                self.module.packed_struct_fields,
                insert(name.to_string(), fields)
            );
        }
        if self.packed_type_is_mixed(dt) {
            class_metadata!(self.mixed_packed_vars, insert(name.to_string()));
            self.set_mixed_local_two_state(name, dt);
        } else {
            class_metadata!(self.mixed_local_two_state, remove(name));
        }
    }

    pub(super) fn resolve_dt_in_ctx(&self, dt: &DataType) -> DataType {
        if let Some(Some(ctx)) = self.class_context_stack.last().as_ref() {
            let mut cur = dt;
            for _ in 0..16 {
                let DataType::TypeReference {
                    name,
                    dimensions,
                    type_args,
                    ..
                } = cur
                else {
                    break;
                };
                if !dimensions.is_empty() || !type_args.is_empty() || name.has_scope() {
                    break;
                }
                match self.class_local_typedef(ctx, &name.name.name) {
                    Some(next) => cur = next,
                    None => break,
                }
            }
            return self.resolve_dt(cur);
        }
        self.resolve_dt(dt)
    }

    /// IEEE 1800-2023 §8.25, §8.25.1, §6.20.2 (#1754): evaluate value arguments
    /// in a class-scoped type reference (`box#(W)::item_t`, `box#(V * 2)::item_t`)
    /// that read a parameter or constant of the executing class (or an ancestor)
    /// in the method's own scope, replacing them with integer literals so the
    /// downstream sizing and layout paths do not resolve them against the target
    /// class's defaults.
    ///
    /// Returns `None` without cloning or evaluating when `dt` is not a
    /// parameterized class-scoped reference or none of its value arguments
    /// mentions a parameter/constant of the executing class hierarchy.
    pub(super) fn scope_args_bound_in_ctx(&mut self, dt: &DataType) -> Option<DataType> {
        let DataType::TypeReference {
            name,
            dimensions,
            type_args,
            span,
        } = dt
        else {
            return None;
        };
        if !name.has_scope() || !name.scopes.iter().any(|s| !s.type_args.is_empty()) {
            return None;
        }
        let ctx = self.class_context_stack.last().cloned().flatten()?;
        if !self.class_chain_has_params_or_consts(&ctx) {
            return None;
        }
        let mut needs_bind = false;
        'scan: for scope in &name.scopes {
            if scope.type_args.is_empty() {
                continue;
            }
            let Some(target_cls) = self.module.classes.get(&scope.name.name) else {
                continue;
            };
            for (idx, arg) in scope.type_args.iter().enumerate() {
                let Some(val_expr) = Self::scope_value_arg_expr(target_cls, idx, arg) else {
                    continue;
                };
                if self.expr_reads_class_param_or_const(&ctx, val_expr) {
                    needs_bind = true;
                    break 'scan;
                }
            }
        }
        if !needs_bind {
            return None;
        }

        let mut new_name = name.clone();
        let mut changed = false;
        for scope in &mut new_name.scopes {
            if scope.type_args.is_empty() {
                continue;
            }
            let Some(target_cls) = self.module.classes.get(&scope.name.name).cloned() else {
                continue;
            };
            for (idx, arg) in scope.type_args.iter_mut().enumerate() {
                let val_expr = match Self::scope_value_arg_expr(&target_cls, idx, arg) {
                    Some(e) if self.expr_reads_class_param_or_const(&ctx, e) => e.clone(),
                    _ => continue,
                };
                let val = self.eval_expr(&val_expr);
                if val.has_xz() {
                    continue;
                }
                let Some(n) = val.to_i64() else {
                    continue;
                };
                let lit = Self::int_literal_expr(n, val_expr.span);
                match &mut arg.kind {
                    ExprKind::NamedArg(bx_named_arg) if bx_named_arg.expr.is_some() => {let Some(inner) = bx_named_arg.expr.as_mut() else { unreachable!() };
                        **inner = lit;
                    }
                    _ => {
                        *arg = lit;
                    }
                }
                changed = true;
            }
        }
        changed.then(|| DataType::TypeReference {
            name: new_name,
            dimensions: dimensions.clone(),
            type_args: type_args.clone(),
            span: *span,
        })
    }

    fn scope_value_arg_expr<'a>(
        target_cls: &crate::elaborate::ElaboratedClass,
        idx: usize,
        arg: &'a Expression,
    ) -> Option<&'a Expression> {
        match &arg.kind {
            ExprKind::NamedArg(bx_named_arg1) if bx_named_arg1.expr.is_some() => {let Some(inner) = bx_named_arg1.expr.as_ref() else { unreachable!() }; let pn = &bx_named_arg1.name;
                if target_cls.type_param_names.iter().any(|t| t == &pn.name)
                    || matches!(inner.kind, ExprKind::TypeLiteral(_))
                {
                    None
                } else {
                    Some(inner.as_ref())
                }
            }
            ExprKind::NamedArg(_bx_named_arg2) => None,
            ExprKind::TypeLiteral(_) => None,
            _ => {
                if target_cls
                    .param_order
                    .get(idx)
                    .is_some_and(|pn| target_cls.type_param_names.iter().any(|t| t == pn))
                {
                    None
                } else {
                    Some(arg)
                }
            }
        }
    }

    /// §7.2.1, §8.25: `dt` named through a class specialization
    /// (`box#(PX)::item_t`) as the packed type that specialization defines,
    /// its arguments read with the design's constants. `None` when a value
    /// argument reads a parameter or constant of the executing class, or one
    /// of the named class that the design's constants do not fold (`W` in a
    /// method of `box#(W)`): only the executing specialization binds it
    /// (`scope_args_bound_in_ctx`, §6.20.2), and a design-scope reading would
    /// take the class default.
    pub(super) fn design_specialized_decl_type(&self, dt: &DataType) -> Option<DataType> {
        let DataType::TypeReference { name, .. } = dt else {
            return None;
        };
        let ctx = self.class_context_stack.last().and_then(|c| c.as_deref());
        for scope in name.scopes.iter().filter(|s| !s.type_args.is_empty()) {
            let Some(target) = self.module.classes.get(&scope.name.name) else {
                continue;
            };
            for (idx, arg) in scope.type_args.iter().enumerate() {
                let Some(e) = Self::scope_value_arg_expr(target, idx, arg) else {
                    continue;
                };
                if ctx.is_some_and(|c| self.expr_reads_class_param_or_const(c, e))
                    || (self.expr_reads_class_param_or_const(&scope.name.name, e)
                        && super::elaborate::const_eval_i64_with_params(
                            e,
                            Some(&self.module.parameters),
                        )
                        .is_none())
                {
                    return None;
                }
            }
        }
        super::elaborate::specialized_decl_type(dt, &self.module)
            .filter(super::elaborate::packed_specialized_type)
    }

    pub(super) fn int_literal_expr(v: i64, span: crate::ast::Span) -> Expression {
        let lit = Expression::new(
            ExprKind::Number(Box::new(crate::ast::expr::NumberLiteral::Integer {
                size: None,
                signed: false,
                base: crate::ast::expr::NumberBase::Decimal,
                value: v.unsigned_abs().to_string(),
                cached_val: crate::ast::cache::LiteralCache::new(None),
            })),
            span,
        );
        if v < 0 {
            Expression::new(
                ExprKind::Unary {
                    op: crate::ast::expr::UnaryOp::Minus,
                    operand: Box::new(lit),
                },
                span,
            )
        } else {
            lit
        }
    }

    /// True when `start_class` or any ancestor declares a value parameter or
    /// class-body constant (stored in `param_defaults` / `param_order`).
    pub(super) fn class_chain_has_params_or_consts(&self, start_class: &str) -> bool {
        let mut cur = Some(start_class);
        let mut guard = 0usize;
        while let Some(cn) = cur {
            guard += 1;
            if guard > 64 {
                break;
            }
            let Some(cd) = self.module.classes.get(cn) else {
                break;
            };
            if !cd.param_defaults.is_empty()
                || cd.param_order.iter().any(|p| !cd.type_param_names.contains(p))
            {
                return true;
            }
            cur = cd.extends.as_deref();
        }
        false
    }

    fn class_chain_has_named_value_param_or_const(&self, start_class: &str, ident: &str) -> bool {
        let mut cur = Some(start_class);
        let mut guard = 0usize;
        while let Some(cn) = cur {
            guard += 1;
            if guard > 64 {
                break;
            }
            let Some(cd) = self.module.classes.get(cn) else {
                break;
            };
            if cd.type_param_names.iter().any(|t| t == ident) {
                return false;
            }
            if cd.param_defaults.iter().any(|(p, _)| p == ident)
                || cd.param_order.iter().any(|p| p == ident)
            {
                return true;
            }
            cur = cd.extends.as_deref();
        }
        false
    }

    fn expr_reads_class_param_or_const(&self, ctx: &str, e: &Expression) -> bool {
        match &e.kind {
            ExprKind::Ident(h) if h.root.is_none() && h.path.len() == 1 => {
                self.class_chain_has_named_value_param_or_const(ctx, &h.path[0].name.name)
            }
            ExprKind::Paren(inner) => self.expr_reads_class_param_or_const(ctx, inner),
            ExprKind::Unary { operand, .. } => self.expr_reads_class_param_or_const(ctx, operand),
            ExprKind::Binary { left, right, .. } => {
                self.expr_reads_class_param_or_const(ctx, left)
                    || self.expr_reads_class_param_or_const(ctx, right)
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                self.expr_reads_class_param_or_const(ctx, condition)
                    || self.expr_reads_class_param_or_const(ctx, then_expr)
                    || self.expr_reads_class_param_or_const(ctx, else_expr)
            }
            ExprKind::Concatenation(parts) => parts
                .iter()
                .any(|p| self.expr_reads_class_param_or_const(ctx, p)),
            ExprKind::Replication(bx_replication) => {let (count, exprs) = (&bx_replication.count, &bx_replication.exprs);
                self.expr_reads_class_param_or_const(ctx, count)
                    || exprs
                        .iter()
                        .any(|p| self.expr_reads_class_param_or_const(ctx, p))
            }
            ExprKind::Call(bx_call) => {let (func, args) = (&bx_call.func, &bx_call.args);
                self.expr_reads_class_param_or_const(ctx, func)
                    || args
                        .iter()
                        .any(|a| self.expr_reads_class_param_or_const(ctx, a))
            }
            ExprKind::SystemCall(bx_system_call) => { let args = &bx_system_call.args; args
                .iter()
                .any(|a| self.expr_reads_class_param_or_const(ctx, a)) },
            ExprKind::Index { expr, index } => {
                self.expr_reads_class_param_or_const(ctx, expr)
                    || self.expr_reads_class_param_or_const(ctx, index)
            }
            ExprKind::RangeSelect(bx_range_select) => {let (expr, left, right) = (&bx_range_select.expr, &bx_range_select.left, &bx_range_select.right);
                self.expr_reads_class_param_or_const(ctx, expr)
                    || self.expr_reads_class_param_or_const(ctx, left)
                    || self.expr_reads_class_param_or_const(ctx, right)
            }
            ExprKind::MemberAccess(bx_member_access1) => { let expr = &bx_member_access1.expr; self.expr_reads_class_param_or_const(ctx, expr) },
            _ => false,
        }
    }

    /// IEEE 1800-2023 §7.2.1, §7.4, §8.25 (#1756): specialize a class-local
    /// typedef's target type by folding all packed ranges under the executing
    /// specialization's and object's bound value parameters, so `declared_packed_type`
    /// sizes collection-element member selects (`q[1].data`, `a[2].data`, `d[1].data`)
    /// with the object's parameter values rather than `self.module.parameters`.
    fn class_specialized_decl_type(&mut self, ctx: &str, tname: &str) -> Option<DataType> {
        let (owner, target) = self.class_typedef_target_chain(ctx, tname)?;
        let owner = owner.to_string();
        let target = target.clone();

        let mut top: HashMap<String, Value> = HashMap::default();
        self.populate_class_chain_params(ctx, &mut top);
        if let Some(spec_map) = self.class_spec_value_params() {
            top.extend(spec_map);
        }
        if let Some(h) = self.this_stack.last().copied().flatten() {
            top.extend(self.instance_value_params(h));
        }
        if owner != ctx {
            let spec = match &self.current_spec {
                Some((b, _)) if *b == ctx || self.class_extends(ctx, b) => {
                    self.current_spec.clone()
                }
                _ => self.inherited_param_spec(ctx),
            };
            if let Some((base, sig)) = spec
                && let Some(ancestor_params) = self.class_typedef_spec_params(&base, &sig, &owner)
            {
                top.extend(ancestor_params);
            }
        }
        // Re-evaluate class-body constants (localparams not in `param_order`)
        // along `owner`'s chain on top of the active value parameters so a
        // static method or specialization override sees the bound constant.
        let mut chain: Vec<String> = Vec::new();
        let mut cur = Some(owner.as_str());
        while let Some(cn) = cur {
            if chain.len() >= 64 {
                break;
            }
            let Some(cd) = self.module.classes.get(cn) else {
                break;
            };
            chain.push(cn.to_string());
            cur = cd.extends.as_deref();
        }
        for cn in chain.iter().rev() {
            let Some(cd) = self.module.classes.get(cn) else {
                continue;
            };
            for (pn, init) in cd.param_defaults.iter() {
                if cd.param_order.iter().any(|p| p == pn) {
                    continue;
                }
                if let Some(init) = init {
                    let env = super::elaborate::ParamEnv::Overlay {
                        base: &self.module.parameters,
                        top: &top,
                    };
                    if let Some(v) =
                        super::elaborate::const_eval_i64_with_params_env(init, Some(&env))
                    {
                        top.insert(pn.clone(), Value::from_u64(v as u64, 32));
                    }
                }
            }
        }

        let env = super::elaborate::ParamEnv::Overlay {
            base: &self.module.parameters,
            top: &top,
        };
        let mut changed = false;
        let folded = self.fold_member_dt_env(&target, &env, &mut changed);
        Some(folded)
    }

    /// Memoized entry point for [`Self::class_specialized_decl_type`] used by
    /// `declared_packed_access` (#1756). Keeps up to 16 states per
    /// `(class, typedef_name)` keyed by `(current_spec, spec_scope_stack,
    /// this instance's value parameters)` and invalidated by `type_tables_gen`.
    pub(super) fn class_local_specialized_decl_type(
        &mut self,
        tname_ref: &str,
        dimensions: &[crate::ast::types::PackedDimension],
    ) -> Option<Rc<DataType>> {
        const DECL_TYPE_MEMO_WAYS: usize = 16;

        let ctx_ref = self.class_context_stack.last()?.as_deref()?;
        if !self.class_chain_has_params_or_consts(ctx_ref) {
            return None;
        }
        self.class_local_typedef_decl(ctx_ref, tname_ref)?;

        let resolving = class_state::VALPARAM_RESOLVING.with(|r| !r.borrow().is_empty());
        if !dimensions.is_empty() || resolving {
            let ctx_owned = ctx_ref.to_string();
            let tname_owned = tname_ref.to_string();
            let mut specialized = self.class_specialized_decl_type(&ctx_owned, &tname_owned)?;
            if !dimensions.is_empty() {
                match &mut specialized {
                    DataType::Struct(su) => {
                        let mut merged = dimensions.to_vec();
                        merged.extend(std::mem::take(&mut su.dimensions));
                        su.dimensions = merged;
                    }
                    DataType::IntegerVector {
                        dimensions: vdims, ..
                    }
                    | DataType::Implicit {
                        dimensions: vdims, ..
                    } => {
                        let mut merged = dimensions.to_vec();
                        merged.extend(std::mem::take(vdims));
                        *vdims = merged;
                    }
                    _ => {}
                }
            }
            return Some(Rc::new(specialized));
        }

        if self.decl_type_memo_gen != self.type_tables_gen {
            self.decl_type_memo.clear();
            self.decl_type_memo_gen = self.type_tables_gen;
        }
        let this_h = self.this_stack.last().copied().flatten();
        if let Some(entries) = self
            .decl_type_memo
            .get(ctx_ref)
            .and_then(|m| m.get(tname_ref))
        {
            for entry in entries {
                if entry.spec == self.current_spec
                    && entry.spec_scope == self.spec_scope_stack
                    && self.instance_value_params_are(this_h, &entry.inst_params)
                {
                    return entry.result.clone();
                }
            }
        }

        let ctx_owned = ctx_ref.to_string();
        let tname_owned = tname_ref.to_string();
        let result = self
            .class_specialized_decl_type(&ctx_owned, &tname_owned)
            .map(Rc::new);
        let inst_params = this_h
            .map(|h| self.instance_value_params(h))
            .unwrap_or_default();
        let entry = class_state::DeclTypeMemoEntry {
            spec: self.current_spec.clone(),
            spec_scope: self.spec_scope_stack.clone(),
            inst_params,
            result: result.clone(),
        };
        let bucket = self
            .decl_type_memo
            .entry(ctx_owned)
            .or_default()
            .entry(tname_owned)
            .or_default();
        if bucket.len() >= DECL_TYPE_MEMO_WAYS {
            bucket.remove(0);
        }
        bucket.push(entry);
        result
    }

    /// Follow lexical alias links, retaining the owner of the final target.
    fn follow_class_local_typedef<'a>(
        &'a self,
        cls_name: &str,
        init_dt: &DataType,
    ) -> Option<(&'a str, &'a DataType)> {
        let mut local = None;
        let mut owner = cls_name;
        let mut cur = init_dt;
        for _ in 0..16 {
            let DataType::TypeReference { name, dimensions, type_args, .. } = cur else {
                break;
            };
            if !dimensions.is_empty() || !type_args.is_empty() || name.has_scope() {
                break;
            }
            let Some((next_owner, next)) = self.class_local_typedef_decl(owner, &name.name.name) else {
                break;
            };
            local = Some((next_owner, next));
            owner = next_owner;
            cur = next;
        }
        local
    }

    fn populate_class_chain_params(&self, cls_name: &str, params: &mut HashMap<String, Value>) {
        let mut chain = Vec::new();
        let mut c = Some(cls_name.to_string());
        while let Some(cn) = c {
            if chain.len() >= 64 {
                break;
            }
            let Some(cd) = self.module.classes.get(&cn) else {
                break;
            };
            chain.push(cd);
            c = cd.extends.clone();
        }
        for cd in chain.iter().rev() {
            for (pn, init) in cd.param_defaults.iter() {
                if let Some(init) = init {
                    let env = super::elaborate::ParamEnv::Overlay {
                        base: &self.module.parameters,
                        top: params,
                    };
                    if let Some(v) =
                        super::elaborate::const_eval_i64_with_params_env(init, Some(&env))
                    {
                        params.insert(pn.clone(), Value::from_u64(v as u64, 32));
                    }
                }
            }
        }
    }

    /// Value bindings for a typedef declared in an ancestor of the active
    /// specialization (§6.18, §8.25).
    fn class_typedef_spec_params(
        &mut self,
        base: &str,
        signature: &str,
        owner: &str,
    ) -> Option<HashMap<String, Value>> {
        let sig = self.ancestor_spec(base, signature, owner)?;
        let saved = self.current_spec.replace((owner.to_string(), sig));
        let mut params = self.class_spec_value_params().unwrap_or_default();
        self.current_spec = saved;
        // Evaluate body constants after the specialization is bound. The
        // derived class may declare a constant with the same name.
        for (name, init) in self.module.classes.get(owner)?.param_defaults.iter() {
            if params.contains_key(name) {
                continue;
            }
            let env = super::elaborate::ParamEnv::Overlay {
                base: &self.module.parameters,
                top: &params,
            };
            if let Some(value) = init.as_ref().and_then(|expr| {
                super::elaborate::const_eval_i64_with_params_env(expr, Some(&env))
            }) {
                params.insert(name.clone(), Value::from_u64(value as u64, 32));
            }
        }
        Some(params)
    }

    /// Resolve a scoped inherited typedef using the ancestor's bindings,
    /// for both scalar widths and the member layout of packed structs.
    pub(super) fn scoped_inherited_typedef(
        &mut self,
        name: &crate::ast::types::TypeName,
    ) -> Option<(DataType, HashMap<String, Value>)> {
        let scope = name.scopes.last()?;
        let base = &scope.name.name;
        let (owner, target) = self.class_local_typedef_decl(base, &name.name.name)?;
        let (owner, target) = self.follow_class_local_typedef(owner, target).unwrap_or((owner, target));
        if owner == base {
            return None;
        }
        let owner = owner.to_string();
        let target = target.clone();
        let args = scope
            .type_args
            .iter()
            .map(|arg| self.expr_to_spec_fragment(arg))
            .collect::<Option<Vec<_>>>()?;
        let sig = self.canonicalize_spec_sig(base, &args.join(","));
        let bindings = self.class_typedef_spec_params(base, &sig, &owner)?;
        // §6.18, §8.25 (#1734): return ONLY the class overlay bindings; callers
        // layer them over `&self.module.parameters` via `ParamEnv::Overlay`.
        let mut params: HashMap<String, Value> = HashMap::default();
        self.populate_class_chain_params(&owner, &mut params);
        params.extend(bindings);
        Some((target, params))
    }

    /// True when `dt` (following design typedef aliases) resolves to a struct
    /// or union, avoiding unnecessary parameter-overlay construction for
    /// non-struct locals in `packed_struct_layout_in_ctx` (#1734).
    fn names_struct_type(&self, dt: &DataType) -> bool {
        matches!(self.resolve_dt_ref(dt), DataType::Struct(_))
    }

    pub(super) fn packed_struct_layout_in_ctx(
        &mut self,
        dt: &DataType,
    ) -> Option<Vec<(String, u32, u32)>> {
        let bound_scope;
        let dt = match self.scope_args_bound_in_ctx(dt) {
            Some(b) => {
                bound_scope = b;
                &bound_scope
            }
            None => dt,
        };
        // §7.2.1, §8.25: a packed struct named through a specialization
        // (`box#(PX)::item_t x`) has the member layout of the struct that
        // specialization defines; class-scope arguments are bound above.
        if let Some(st) = self.design_specialized_decl_type(dt) {
            return super::elaborate::packed_struct_field_layout(
                &st,
                &self.module.parameters,
                &self.module.typedefs,
                &self.module.typedef_types,
            );
        }
        if let DataType::TypeReference {
            name,
            dimensions,
            type_args,
            ..
        } = dt
            && dimensions.is_empty()
            && type_args.is_empty()
            && name.has_scope()
            && let Some(scope) = name.scopes.last()
            && let Some(cls) = self.module.classes.get(&scope.name.name).cloned()
            && let Some((owner, target_dt)) = self.class_local_typedef_decl(&cls.name, &name.name.name)
        {
            let target_dt = self
                .follow_class_local_typedef(owner, target_dt)
                .map_or_else(|| target_dt.clone(), |(_, dt)| dt.clone());
            if !self.names_struct_type(&target_dt) {
                return None;
            }
            if let Some((target, top)) = self.scoped_inherited_typedef(name) {
                let env = super::elaborate::ParamEnv::Overlay {
                    base: &self.module.parameters,
                    top: &top,
                };
                return super::elaborate::packed_struct_field_layout_env(
                    &target,
                    &env,
                    &self.module.typedefs,
                    &self.module.typedef_types,
                );
            }
            if !scope.type_args.is_empty() || self.class_chain_has_value_params(&cls.name) {
                let mut params: HashMap<String, Value> = HashMap::default();
                self.populate_class_chain_params(&cls.name, &mut params);
                let mut overridden: HashSet<String> = HashSet::default();
                for (i, arg) in scope.type_args.iter().enumerate() {
                    let (pn, e) = match &arg.kind {
                        ExprKind::NamedArg(bx_named_arg3) if bx_named_arg3.expr.is_some() && (!cls.type_param_names.iter().any(|t| t == &bx_named_arg3.name.name)) => {let Some(e) = bx_named_arg3.expr.as_ref() else { unreachable!() }; let pn = &bx_named_arg3.name;
                            (pn.name.clone(), e.as_ref())
                        }
                        ExprKind::NamedArg(_bx_named_arg4) => { continue },
                        _ => match cls.param_order.get(i) {
                            Some(pn) if !cls.type_param_names.iter().any(|t| t == pn) => {
                                (pn.clone(), arg)
                            }
                            _ => continue,
                        },
                    };
                    let val = {
                        let env = super::elaborate::ParamEnv::Overlay {
                            base: &self.module.parameters,
                            top: &params,
                        };
                        super::elaborate::const_eval_i64_with_params_env(e, Some(&env))
                            .map(|v| Value::from_u64(v as u64, 32))
                    }
                    .unwrap_or_else(|| self.eval_expr(e));
                    params.insert(pn.clone(), val);
                    overridden.insert(pn);
                }
                if !overridden.is_empty() {
                    for (pn, init) in cls.param_defaults.iter() {
                        if !overridden.contains(pn)
                            && let Some(init) = init
                        {
                            let env = super::elaborate::ParamEnv::Overlay {
                                base: &self.module.parameters,
                                top: &params,
                            };
                            if let Some(v) =
                                super::elaborate::const_eval_i64_with_params_env(init, Some(&env))
                            {
                                params.insert(pn.clone(), Value::from_u64(v as u64, 32));
                            }
                        }
                    }
                }
                let env = super::elaborate::ParamEnv::Overlay {
                    base: &self.module.parameters,
                    top: &params,
                };
                return super::elaborate::packed_struct_field_layout_env(
                    &target_dt,
                    &env,
                    &self.module.typedefs,
                    &self.module.typedef_types,
                )
                .or_else(|| Self::untagged_union_layout(&self.module, &target_dt));
            }
            return super::elaborate::packed_struct_field_layout(
                &target_dt,
                &self.module.parameters,
                &self.module.typedefs,
                &self.module.typedef_types,
            )
            .or_else(|| Self::untagged_union_layout(&self.module, &target_dt));
        }
        if let Some(Some(ctx)) = self.class_context_stack.last().cloned() {
            let local = self
                .follow_class_local_typedef(&ctx, dt)
                .map(|(owner, dt)| (owner.to_string(), dt.clone()));
            if local.is_some() || self.class_chain_has_value_params(&ctx) {
                let target_dt = local.as_ref().map_or(dt, |(_, target)| target);
                if !self.names_struct_type(target_dt) {
                    return None;
                }
                if self.class_chain_has_value_params(&ctx) {
                    let mut params: HashMap<String, Value> = HashMap::default();
                    self.populate_class_chain_params(&ctx, &mut params);
                    if let Some(spec_map) = self.class_spec_value_params() {
                        params.extend(spec_map);
                    }
                    if let Some(h) = self.this_stack.last().copied().flatten() {
                        params.extend(self.instance_value_params(h));
                    }
                    if let Some((owner, _)) = &local
                        && *owner != ctx
                        && let Some((base, sig)) = self.current_spec.clone()
                    {
                        if let Some(spec) = self.class_typedef_spec_params(&base, &sig, owner) {
                            params.extend(spec);
                        }
                    }
                    let env = super::elaborate::ParamEnv::Overlay {
                        base: &self.module.parameters,
                        top: &params,
                    };
                    return super::elaborate::packed_struct_field_layout_env(
                        target_dt,
                        &env,
                        &self.module.typedefs,
                        &self.module.typedef_types,
                    )
                    .or_else(|| Self::untagged_union_layout(&self.module, target_dt));
                }
                return super::elaborate::packed_struct_field_layout(
                    target_dt,
                    &self.module.parameters,
                    &self.module.typedefs,
                    &self.module.typedef_types,
                )
                .or_else(|| Self::untagged_union_layout(&self.module, target_dt));
            }
        }
        self.formal_struct_layout(dt)
    }

    /// `packed_struct_field_layout` of a formal's type, memoized per named
    /// type (see `formal_struct_layouts`).
    fn formal_struct_layout(&mut self, dt: &DataType) -> Option<Vec<(String, u32, u32)>> {
        let layout = |m: &ElaboratedModule| {
            super::elaborate::packed_struct_field_layout(
                dt,
                &m.parameters,
                &m.typedefs,
                &m.typedef_types,
            )
            .or_else(|| Self::untagged_union_layout(m, dt))
        };
        let key = match dt {
            DataType::TypeReference {
                name,
                dimensions,
                type_args,
                ..
            } if dimensions.is_empty()
                && type_args.is_empty()
                && name.scopes.iter().all(|s| s.type_args.is_empty()) =>
            {
                name.qualified()
            }
            _ => return layout(&self.module),
        };
        if let Some((built_gen, fields)) = self.formal_struct_layouts.get(&key) {
            if *built_gen == self.type_tables_gen {
                return fields.clone();
            }
        }
        let fields = layout(&self.module);
        self.formal_struct_layouts
            .insert(key, (self.type_tables_gen, fields.clone()));
        fields
    }

    /// §7.3: the member layout of an unpacked untagged union, which is one
    /// piece of storage every member starts at bit 0 of (a variable of the
    /// type is registered the same way at elaboration). None for any other
    /// type.
    fn untagged_union_layout(
        m: &ElaboratedModule,
        dt: &DataType,
    ) -> Option<Vec<(String, u32, u32)>> {
        let DataType::Struct(su) = super::elaborate::resolve_typedef_chain(dt, &m.typedef_types)
        else {
            return None;
        };
        if su.packed || su.tagged || !matches!(su.kind, crate::ast::types::StructUnionKind::Union) {
            return None;
        }
        super::elaborate::flatten_struct_fields(dt, &m.parameters, &m.typedefs, &m.typedef_types)
    }

    fn apply_default_formal_outputs(&mut self, bindings: &[(String, Expression)]) {
        let default_outputs: Vec<_> = bindings
            .iter()
            .map(|(name, actual)| {
                let value = self
                    .local_stack
                    .last()
                    .and_then(|locals| locals.get(name))
                    .cloned();
                let binding = self
                    .local_vif_frame()
                    .and_then(|frame| frame.bindings.get(name))
                    .cloned();
                (actual.clone(), value, binding)
            })
            .collect();
        for (actual, value, binding) in default_outputs {
            if let Some(value) = value {
                if let Some(canon) = Self::decode_event_handle_value(&value) {
                    self.assign_event_handle_canon(&actual, &canon);
                } else {
                    self.assign_value(&actual, &value);
                }
            }
            if let Some(binding) = binding {
                if binding.is_empty() {
                    let null = Expression::new(ExprKind::Null, actual.span);
                    self.bind_static_vif(&actual, &null);
                    self.try_bind_virtual_iface(&actual, &null);
                    self.assign_value(&actual, &Value::zero(32));
                } else {
                    self.vif_bind_actual(&actual, &binding);
                }
            }
        }
    }

    /// §13.5.3: evaluate defaults in the declaration's receiver/specialization;
    /// supplied actuals continue to evaluate in the caller's context.
    fn in_subroutine_default_scope<R>(
        &mut self,
        receiver: Option<&(Option<usize>, String)>,
        spec: Option<(String, String)>,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        self.this_stack
            .push(receiver.and_then(|(handle, _)| *handle));
        self.class_context_stack
            .push(receiver.map(|(_, class)| class.clone()));
        self.local_iface_aliases.push(None);
        let saved = std::mem::replace(&mut self.current_spec, spec);
        let result = f(self);
        self.current_spec = saved;
        self.local_iface_aliases.pop();
        self.class_context_stack.pop();
        self.this_stack.pop();
        result
    }

    /// A method task supplies its specialization, receiver and declaring
    /// class so defaults and formal types resolve in the declaration scope.
    pub(super) fn bind_task_frame(
        &mut self,
        td: &TaskDeclaration,
        args: &[Expression],
        method_ctx: Option<(Option<(String, String)>, Option<usize>, String)>,
    ) -> TaskCleanup {
        use crate::ast::types::PortDirection;
        let type_ctx = method_ctx.as_ref().map(|(spec, _, _)| spec.clone());
        let default_spec = type_ctx.clone().flatten();
        let default_receiver = method_ctx
            .as_ref()
            .map(|(_, handle, class)| (*handle, class.clone()));
        let normalized = Self::normalize_call_args(&td.ports, args);
        let supplied = normalized
            .as_ref()
            .map(|_| Self::supplied_argument_mask(&td.ports, args));
        let args: &[Expression] = normalized.as_deref().unwrap_or(args);
        let arg_supplied = |i: usize| {
            i < args.len()
                && supplied
                    .as_ref()
                    .is_none_or(|mask| mask.get(i).copied().unwrap_or(false))
        };
        // §13.5.2: a `ref` actual that is a property of an object, or a
        // hierarchical or member name, aliases storage only the CALLER's
        // scope can resolve; freeze it before the callee's frame exists.
        let scope_aliases: Vec<Option<String>> = if td
            .ports
            .iter()
            .any(|p| matches!(p.direction, PortDirection::Ref))
        {
            td.ports
                .iter()
                .enumerate()
                .map(|(i, port)| {
                    (matches!(port.direction, PortDirection::Ref) && arg_supplied(i))
                        .then(|| self.ref_scope_alias_target(port, &args[i]))
                        .flatten()
                })
                .collect()
        } else {
            Vec::new()
        };
        // §8.25: a formal typed by one of the class's type parameters has
        // the type bound in the CALLEE's specialization. Resolve each under
        // it now — the arguments below evaluate in the caller's context,
        // where the parameter means something else or nothing.
        let has_type_context = type_ctx.is_some();
        let saved_type_context =
            type_ctx.map(|spec| std::mem::replace(&mut self.current_spec, spec));
        let bound_types: Vec<Option<String>> = if has_type_context {
            td.ports
                .iter()
                .map(|port| self.formal_type_param_binding(&port.data_type))
                .collect()
        } else {
            vec![None; td.ports.len()]
        };
        let vif_formal_indices: Vec<usize> = td
            .ports
            .iter()
            .enumerate()
            .filter_map(|(i, port)| {
                let is_vif = if let Some(bound) = bound_types[i].as_deref() {
                    // §8.25: the callee's concrete type takes precedence over
                    // any same-named typedef in the surrounding context.
                    self.bound_type_is_vif(bound)
                } else {
                    self.is_virtual_iface_type(&port.data_type)
                };
                is_vif.then_some(i)
            })
            .collect();
        // Resolve output handle types in the callee's specialization before
        // restoring the caller's context. Automatic formals start null.
        let output_class_indices: Vec<usize> = td
            .ports
            .iter()
            .enumerate()
            .filter_map(|(i, port)| {
                (port.direction == PortDirection::Output && self.port_class_ref(port).is_some())
                    .then_some(i)
            })
            .collect();
        // §8.25, §15.5: so is a formal typed by a parameter bound to `event`.
        let event_formals: Vec<bool> = td
            .ports
            .iter()
            .map(|port| {
                port.dimensions.is_empty()
                    && match &default_receiver {
                        Some((handle, class)) => {
                            self.method_dt_is_event(handle.unwrap_or(0), class, &port.data_type)
                        }
                        None => self.is_event_data_type(&port.data_type),
                    }
            })
            .collect();
        if let Some(saved) = saved_type_context {
            self.current_spec = saved;
        }
        // Dedup by borrowed name: the formal list is tiny, so a linear
        // scan beats a HashSet plus one String allocation per formal on
        // EVERY call.
        let mut metadata_names: Vec<&str> = Vec::new();
        let formal_metadata: Vec<FormalMetadataSnapshot> = td
            .ports
            .iter()
            .map(|port| port.name.name.as_str())
            .filter(|name| {
                if metadata_names.contains(name) {
                    false
                } else {
                    metadata_names.push(name);
                    true
                }
            })
            .map(|name| self.snapshot_formal_metadata(name))
            .collect();
        // Evaluate input args and collect output/ref arg expressions
        let mut locals = self.take_pooled_frame();
        // The callee frame's type overlay, pushed together with `locals`.
        let mut frame_types = self.take_pooled_types();
        let mut output_bindings: Vec<(String, Expression)> = Vec::new();
        let mut default_output_bindings = Vec::new();
        let mut bound_vifs: Vec<_> = td
            .ports
            .iter()
            .enumerate()
            .filter_map(|(i, port)| {
                if vif_formal_indices.contains(&i) && port.direction != PortDirection::Output {
                    // §13.5.3: an omitted argument binds the formal's DEFAULT
                    // (§10.9.1). A virtual-interface formal's default names the
                    // interface instance the body must dispatch to; resolving
                    // it alongside a supplied actual keeps the formal bound, so
                    // `show()` reads the default's interface and an `inout`/
                    // `output` default copies that binding back to the actual.
                    args.get(i)
                        .filter(|_| arg_supplied(i))
                        .and_then(|a| self.resolve_vif_rhs_name_strict(a))
                        .map(|bound| (i, bound))
                } else {
                    None
                }
            })
            .collect();
        let mut assoc_params: Vec<(String, String, bool)> = Vec::new(); // (param_name, caller_array_name, is_out)
        let mut array_params: Vec<String> = Vec::new(); // param names with unpacked Range dim
        let mut identity_formals: Vec<String> = Vec::new(); // ref aggregates bound by identity
        self.push_queue_frame();
        let formal_dyn = self.begin_formal_dyn();
        let struct_coll_in_base = self.pending_struct_coll_in.len();
        let mut array_writebacks: Vec<(String, String, i64, i64)> = Vec::new();
        let mut queue_writebacks: Vec<(String, String)> = Vec::new();
        let static_task =
            method_ctx.is_none() && td.lifetime != Some(crate::ast::types::Lifetime::Automatic);
        let mut static_outputs = Vec::new();
        let mut leaf_aliases: Vec<(String, String)> = Vec::new();
        for (i, port) in td.ports.iter().enumerate() {
            // §8.25: use the receiver when sizing a suspending method's
            // formals, before the caller's frame is replaced.
            let method_width = match &default_receiver {
                Some((Some(handle), class)) if port.dimensions.is_empty() =>
                    self.method_formal_param_width(*handle, class, &port.data_type),
                _ => None,
            };
            // A type-parameter formal's bound type: a typedef (an unpacked
            // struct binds member-wise below) or a class.
            let bound = bound_types[i].as_deref();
            let data_type = match bound.and_then(|b| self.module.typedef_types.get(b)) {
                Some(dt) => std::borrow::Cow::Owned(dt.clone()),
                None => std::borrow::Cow::Borrowed(&port.data_type),
            };
            // §13.3: a formal is a variable of its declared type — give it the
            // same structural metadata a local declaration gets, or member and
            // element selects on it silently read 0.
            self.register_formal_type_metadata(
                &port.name.name,
                &data_type,
                port.dimensions.is_empty(),
            );
            if let Some(b) = bound {
                let base = b.split('#').next().unwrap_or(b);
                if self.module.classes.contains_key(base) {
                    frame_types.0.insert(port.name.name.clone(), b.to_string());
                    class_metadata!(
                        self.var_class_types,
                        insert(port.name.name.clone(), b.to_string())
                    );
                } else if self.module.enum_members.contains_key(b)
                    || self.module.typedefs.contains_key(b)
                {
                    frame_types.1.insert(port.name.name.clone(), b.to_string());
                }
            } else if let DataType::TypeReference { name: tn, .. } = &port.data_type {
                let type_name = &tn.name.name;
                if self.module.classes.contains_key(type_name) {
                    frame_types
                        .0
                        .insert(port.name.name.clone(), type_name.clone());
                } else if self.module.enum_members.contains_key(type_name)
                    || self.module.typedefs.contains_key(type_name)
                {
                    frame_types
                        .1
                        .insert(port.name.name.clone(), type_name.clone());
                }
            }
            // §13.5.3: an omitted argument binds the formal's DEFAULT through
            // the aggregate binders below, like a supplied actual (see
            // `exec_function_call_body`).
            let actual = args
                .get(i)
                .filter(|_| arg_supplied(i))
                .or_else(|| Self::default_actual(port));
            // §13.5, §6.18: an associative formal declared through a typedef
            // (`output aa_t a`) is one too — as for functions. Checked first: the
            // struct and queue binders below would claim a typedef of struct
            // elements.
            let is_assoc = self.port_is_assoc_array(port);
            if let Some(actual) = actual.filter(|_| is_assoc) {
                let assoc_is_out = matches!(
                    port.direction,
                    PortDirection::Output | PortDirection::Inout | PortDirection::Ref
                );
                if let Some((param_name, caller_name, _)) = self.bind_assoc_param(port, actual) {
                    assoc_params.push((param_name, caller_name, assoc_is_out));
                }
                continue;
            }
            // Unpacked array formal (`int a[2:0]` or `int a[3]`): copy the
            // caller's elements in, and copy them back for an out/inout/ref.
            if let Some(actual) = actual
                && let Some(info) = self.bind_array_arg(port, actual)
            {
                // Keep fixed-array formals visible to class-scope lookup (§13.5).
                locals.insert(
                    format!("\u{1}array_formal:{}", port.name.name),
                    Value::zero(1),
                );
                if matches!(
                    port.direction,
                    PortDirection::Output | PortDirection::Inout | PortDirection::Ref
                ) && !info.1.is_empty()
                {
                    array_writebacks.push(info.clone());
                }
                // A `ref` alias names the caller's own storage.
                if !(matches!(port.direction, PortDirection::Ref) && info.1.is_empty()) {
                    array_params.push(info.0);
                }
                continue;
            }
            // §7.10 / §13.5.2: a QUEUE or DYNAMIC-ARRAY formal. Only functions
            // bound one; a task bound nothing, so the body operated on storage
            // named after the FORMAL and an output/inout/ref never reached the
            // caller's collection — `task push(ref int q[$]); q.push_back(v);`
            // left the caller's queue empty. Worse, that formal-named storage
            // persisted across calls, so the next call saw the previous one's
            // elements.
            if let Some(actual) = actual {
                let eff_dims: Vec<crate::ast::types::UnpackedDimension> =
                    if port.dimensions.is_empty() {
                        if let (false, crate::ast::types::DataType::TypeReference { name, .. }) =
                            (self.port_class_ref(port).is_some(), &port.data_type)
                        {
                            let tn = &name.name.name;
                            let concrete = bound
                                .map(str::to_string)
                                .or_else(|| self.resolve_type_param_binding(tn))
                                .unwrap_or_else(|| tn.clone());
                            self.module
                                .typedef_unpacked_dims
                                .get(&concrete)
                                .cloned()
                                .unwrap_or_default()
                        } else {
                            Vec::new()
                        }
                    } else {
                        port.dimensions.clone()
                    };
                if let Some((store, caller)) = self.bind_queue_param(
                    &port.name.name,
                    &eff_dims,
                    port.dimensions.is_empty(),
                    actual,
                    &port.data_type,
                    port.direction,
                    None,
                ) {
                    if matches!(
                        port.direction,
                        PortDirection::Output | PortDirection::Inout | PortDirection::Ref
                    ) && !caller.is_empty()
                    {
                        queue_writebacks.push((store, caller));
                    }
                    continue;
                }
            }
            // §13.5.2: an UNPACKED-struct formal. Tasks bound nothing at all —
            // the member leaves live in the frame under `<formal>.<member>`
            // (functions already bind them that way), so the body read x from
            // every member of an input, and an output/inout/ref struct formal
            // copied nothing back to the caller's variable.
            if let Some(actual) = actual.filter(|_| port.dimensions.is_empty()) {
                if let Some(backs) = self.bind_unpacked_struct_formal(
                    &port.name.name,
                    &data_type,
                    port.direction,
                    actual,
                    &mut locals,
                ) {
                    // §13.5.2: each leaf of a `ref` struct formal is aliased
                    // to the member of the actual it copies, where that
                    // member is storage the callee can name.
                    if matches!(port.direction, PortDirection::Ref) && arg_supplied(i) {
                        for (key, caller_leaf) in &backs {
                            if let Some(storage) = self.ref_leaf_alias_target(caller_leaf) {
                                leaf_aliases.push((key.clone(), storage));
                            }
                        }
                    }
                    output_bindings.extend(backs);
                    queue_writebacks.append(&mut self.pending_struct_coll_wb);
                    continue;
                }
            }
            match port.direction {
                PortDirection::Output | PortDirection::Inout => {
                    if event_formals[i] {
                        let canon = if port.direction == PortDirection::Output {
                            self.fresh_unbacked_event_key(&port.name.name)
                        } else if arg_supplied(i) {
                            self.event_handle_capture_key(&args[i])
                                .unwrap_or_else(|| Self::EVENT_NULL_KEY.to_string())
                        } else if let Some(default) = &port.default {
                            self.in_subroutine_default_scope(
                                default_receiver.as_ref(),
                                default_spec.clone(),
                                |sim| {
                                    sim.push_local_frame_typed(locals.clone(), frame_types.clone());
                                    sim.push_pending_formal_dyn(&formal_dyn);
                                    let canon = sim
                                        .event_handle_capture_key(default)
                                        .unwrap_or_else(|| Self::EVENT_NULL_KEY.to_string());
                                    sim.pop_pending_formal_dyn();
                                    sim.pop_local_frame();
                                    canon
                                },
                            )
                        } else {
                            self.fresh_unbacked_event_key(&port.name.name)
                        };
                        self.note_event_handle_live();
                        locals.insert(
                            port.name.name.clone(),
                            Self::encode_event_handle_value(&canon),
                        );
                        if let Some(a) =
                            actual.filter(|a| arg_supplied(i) || Self::is_lvalue_expr(a))
                        {
                            if arg_supplied(i) {
                                output_bindings.push((port.name.name.clone(), a.clone()));
                            } else {
                                default_output_bindings.push((port.name.name.clone(), a.clone()));
                            }
                        }
                        continue;
                    }
                    // §13.5.3 (1800-2023): an omitted argument with a default
                    // binds the default as its actual, so `output o = a`
                    // copies `o` back to `a` on return.
                    let val = if port.direction == PortDirection::Output {
                        let name = &port.name.name;
                        // A class type parameter is bound in the callee. Its
                        // value set and default can differ even for types of
                        // the same width (or without an integral width).
                        let concrete = bound.and_then(|b| self.resolve_type_binding_dt(b));
                        let dt = concrete.as_ref().unwrap_or(&data_type);
                        let default = if vif_formal_indices.contains(&i)
                            || output_class_indices.contains(&i)
                            || concrete
                                .as_ref()
                                .is_some_and(|dt| self.type_ref_is_class_handle(dt))
                        {
                            Value::zero(32)
                        } else {
                            let width = super::elaborate::resolve_type_width(
                                dt,
                                Some(&self.module.parameters),
                                Some(&self.module.typedefs),
                            );
                            self.formal_type_default(dt, method_width.unwrap_or(width).max(1))
                        };
                        // §13.3.2: all invocations of a static task share the
                        // formal. An NBA to it may mature after the copy-out.
                        if static_task && !vif_formal_indices.contains(&i) {
                            let task = &td.name.name.name;
                            let key = match self.subroutine_decl_scope(task, td.span, true) {
                                Some(pkg) => format!("{pkg}::{task}::{name}"),
                                None => format!("{task}::{name}"),
                            };
                            self.static_local_first[name.as_bytes()[0] as usize] = true;
                            self.static_local_names.insert(name.clone());
                            self.static_local_keys.insert(key.clone());
                            let value = self
                                .static_local_vars
                                .entry(key.clone())
                                .or_insert(default)
                                .clone();
                            static_outputs.push((name.clone(), key));
                            value
                        } else {
                            default
                        }
                    } else {
                        let is_vif = vif_formal_indices.contains(&i)
                            && !self.vif_collection_formal(port);
                        if arg_supplied(i) {
                            let value = self.eval_expr(&args[i]);
                            let value = self.fit_string_formal_arg(
                                &port.data_type,
                                port.dimensions.is_empty(),
                                &args[i],
                                value,
                            );
                            self.vif_argument_value_resolved(is_vif, false, &args[i], value)
                        } else if let Some(default) = &port.default {
                            self.in_subroutine_default_scope(
                                default_receiver.as_ref(),
                                default_spec.clone(),
                                |sim| {
                                    sim.push_local_frame_typed(locals.clone(), frame_types.clone());
                                    sim.push_pending_formal_dyn(&formal_dyn);
                                    let value = sim.eval_expr(default);
                                    let value = sim.fit_string_formal_arg(
                                        &port.data_type,
                                        port.dimensions.is_empty(),
                                        default,
                                        value,
                                    );
                                    let value = sim.vif_argument_value_resolved(
                                        is_vif, false, default, value,
                                    );
                                    sim.pop_pending_formal_dyn();
                                    sim.pop_local_frame();
                                    value
                                },
                            )
                        } else if port.dimensions.is_empty()
                            && self.method_return_is_string(&port.data_type)
                        {
                            Value::zero(0)
                        } else {
                            Value::zero(32)
                        }
                    };
                    let val = self.fit_formal_with_width(port, val, method_width);
                    locals.insert(port.name.name.clone(), val);
                    if let Some(a) = actual.filter(|a| arg_supplied(i) || Self::is_lvalue_expr(a)) {
                        if arg_supplied(i) {
                            output_bindings.push((port.name.name.clone(), a.clone()));
                        } else {
                            default_output_bindings.push((port.name.name.clone(), a.clone()));
                        }
                    }
                }
                PortDirection::Ref => {
                    // §15.5: a `ref event` formal is bound by IDENTITY, not by
                    // value — `-> x` fires the caller's sync object (resolved
                    // through `ref_binding_stack`). Copying a value back on
                    // return would rewrite the event's 1-bit toggle signal with
                    // the stale value captured at call time, cancelling the
                    // edge before the main loop delivered it: the trigger
                    // "happened" and the caller's `@e` waiter still hung.
                    if event_formals[i] {
                        continue;
                    }
                    static REF_DBG: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
                    if *REF_DBG.get_or_init(|| std::env::var_os("XEZIM_REF_DBG").is_some()) {
                        eprintln!(
                            "[REFDBG] task-ref formal={} dims={}",
                            port.name.name,
                            port.dimensions.len()
                        );
                    }
                    // §13.5.2: a ref formal with UNPACKED dimensions
                    // (`ref int arr[3]`) binds an AGGREGATE by identity —
                    // element accesses route through the ref binding, and a
                    // scalar return copy-back clobbered the caller's whole
                    // array with the placeholder x (audit46 a10: the
                    // reference keeps '{11,12,13}).
                    if !port.dimensions.is_empty() {
                        identity_formals.push(port.name.name.clone());
                        continue;
                    }
                    let val = if arg_supplied(i) {
                        let is_vif = vif_formal_indices.contains(&i)
                            && !self.vif_collection_formal(port);
                        let value = scope_aliases.get(i).and_then(Option::as_deref)
                            .and_then(|key| self.ref_alias_peek(key))
                            .unwrap_or_else(|| self.eval_expr(&args[i]));
                        self.vif_argument_value_resolved(is_vif, false, &args[i], value)
                    } else {
                        Value::zero(32)
                    };
                    locals.insert(port.name.name.clone(), val);
                    if arg_supplied(i) {
                        output_bindings.push((port.name.name.clone(), args[i].clone()));
                    }
                }
                _ => {
                    if event_formals[i] {
                        let canon = if arg_supplied(i) {
                            self.event_handle_capture_key(&args[i])
                                .unwrap_or_else(|| Self::EVENT_NULL_KEY.to_string())
                        } else if let Some(def) = &port.default {
                            self.in_subroutine_default_scope(
                                default_receiver.as_ref(),
                                default_spec.clone(),
                                |sim| {
                                    sim.push_local_frame_typed(locals.clone(), frame_types.clone());
                                    sim.push_pending_formal_dyn(&formal_dyn);
                                    let canon = sim
                                        .event_handle_capture_key(def)
                                        .unwrap_or_else(|| Self::EVENT_NULL_KEY.to_string());
                                    sim.pop_pending_formal_dyn();
                                    sim.pop_local_frame();
                                    canon
                                },
                            )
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
                    let is_vif =
                        vif_formal_indices.contains(&i) && !self.vif_collection_formal(port);
                    let mut val = if arg_supplied(i) {
                        // §13.5, §11.6.1: as a function's (`exec_function_call`),
                        // a task's input actual is context-determined by its
                        // formal; `t(x + y)` over 8-bit operands lost the carry.
                        // A module- or package-scope task's formal sized by a
                        // parameter (`input [W-1:0] v`) gives its width too.
                        let width = if method_ctx.is_none() {
                            self.free_actual_context_width(port)
                        } else {
                            method_width.or_else(|| self.actual_context_width(port))
                        };
                        let value = match self.formal_pattern_value(port, &args[i]) {
                            Some(v) => v,
                            None => match width {
                                Some(w) => self.eval_expr_ctx(&args[i], w),
                                None => self.eval_expr(&args[i]),
                            },
                        };
                        let value = self.fit_string_formal_arg(
                            &port.data_type,
                            port.dimensions.is_empty(),
                            &args[i],
                            value,
                        );
                        self.vif_argument_value_resolved(is_vif, false, &args[i], value)
                    } else if let Some(def) = &port.default {
                        // Caller omitted this arg → apply the formal's default
                        // value (was incorrectly using 0). E.g.
                        // `start(..., int priority = -1)`: a missing arg must be -1, not 0.
                        // §13.5.3: a later default may use an earlier formal.
                        self.in_subroutine_default_scope(
                            default_receiver.as_ref(),
                            default_spec.clone(),
                            |sim| {
                                sim.push_local_frame_typed(locals.clone(), frame_types.clone());
                                sim.push_pending_formal_dyn(&formal_dyn);
                                let value = sim.eval_formal_default(port, def);
                                let value = sim.fit_string_formal_arg(
                                    &port.data_type,
                                    port.dimensions.is_empty(),
                                    def,
                                    value,
                                );
                                let value =
                                    sim.vif_argument_value_resolved(is_vif, false, def, value);
                                sim.pop_pending_formal_dyn();
                                sim.pop_local_frame();
                                value
                            },
                        )
                    } else if port.dimensions.is_empty()
                        && self.method_return_is_string(&port.data_type)
                    {
                        Value::zero(0)
                    } else {
                        Value::zero(32)
                    };
                    val = self.fit_formal_with_width(port, val, method_width);
                    // Preserve runtime-bound type-parameter signing, without
                    // resolving its width through a module default.
                    if !Self::type_is_plain_scalar(&port.data_type)
                        && self.type_is_signed_concrete(&port.data_type)
                    {
                        val.is_signed = true;
                    }
                    locals.insert(port.name.name.clone(), val);
                }
            }
            if arg_supplied(i)
                && let Some((_, bound)) = bound_vifs.iter().find(|(index, _)| *index == i)
            {
                locals.insert(
                    port.name.name.clone(),
                    Value::from_u64(Self::iface_handle_token(bound), 32),
                );
            }
        }
        // §13.5.3 / §25.9: defaults have been evaluated once in the
        // declaration scope. Record their resolved instance for the task's
        // per-frame alias table.
        for (i, port) in td.ports.iter().enumerate() {
            if args.get(i).filter(|_| arg_supplied(i)).is_some() || !vif_formal_indices.contains(&i)
            {
                continue;
            }
            if let Some(bound) = locals
                .get(&port.name.name)
                .and_then(|v| v.to_u64())
                .filter(|&token| token != 0)
                .and_then(|token| self.iface_by_token(token))
                .map(str::to_string)
            {
                bound_vifs.push((i, bound));
            }
        }
        self.install_struct_formal_colls(struct_coll_in_base);
        // The select metadata of this activation's formals (see
        // `TaskCleanup::struct_formal_meta`).
        let mut struct_formal_meta: Vec<(String, FormalMetaParts)> = Vec::new();
        for port in td.ports.iter().filter(|p| p.dimensions.is_empty()) {
            // A built-in scalar registers no layout.
            if Self::type_is_plain_scalar(&port.data_type) {
                continue;
            }
            let name = port.name.name.as_str();
            if self.formal_meta_has_selects(name)
                && !struct_formal_meta.iter().any(|(n, _)| n == name)
            {
                struct_formal_meta.push((name.to_string(), self.snapshot_formal_parts(name)));
                self.ref_park_flags |= super::ref_aliases::REF_PARK_META;
            }
        }
        self.commit_formal_dyn(formal_dyn);
        self.push_local_frame_typed(locals, frame_types);
        // §6.21: open a static-local sync frame keyed by this task name.
        let sync_name = self.sync_frame_name(&td.name.name.name);
        self.static_local_syncs.push((sync_name, static_outputs));
        // LRM §25.9: virtual-interface formals. When a formal's
        // declared data type names a known interface, register an
        // alias from the formal name to the caller's actual ident.
        // The alias frame is consulted by `resolve_hier_name` so
        // `vif.member` inside the task body resolves to
        // `<bound>.member` for the duration of this call.
        let mut iface_alias_frame: HashMap<String, String> = HashMap::default();
        for (i, port) in td.ports.iter().enumerate() {
            if !self.vif_collection_formal(port) && vif_formal_indices.contains(&i) {
                iface_alias_frame.insert(
                    port.name.name.clone(),
                    bound_vifs
                        .iter()
                        .find(|(index, _)| *index == i)
                        .map(|(_, bound)| bound.clone())
                        .unwrap_or_default(),
                );
            }
        }
        let vif_frame = if iface_alias_frame.is_empty() {
            None
        } else {
            Some(Box::new(VifAliasFrame {
                is_task_frame: true,
                bindings: iface_alias_frame,
            }))
        };
        self.local_iface_aliases.push(vif_frame);
        // SV-2023: redirect NBAs targeting a `ref` formal back to the caller's
        // actual variable (IEEE 1800-2023 §13.5.2).
        let mut ref_map: HashMap<String, Expression> = HashMap::default();
        // §13.5.2 true aliasing: where the actual is module-visible storage,
        // record a redirect so reads/writes of the formal go THROUGH to it
        // during the call (see `ref_alias_stack`). The callee's local frame is
        // already pushed here, so `ref_alias_target` treats the SECOND-from-
        // top frame as the caller when rejecting caller-local actuals.
        let mut alias_map: HashMap<String, String> = HashMap::default();
        for (i, port) in td.ports.iter().enumerate() {
            if matches!(port.direction, crate::ast::types::PortDirection::Ref) && arg_supplied(i) {
                if let Some(frozen) = scope_aliases
                    .get(i)
                    .cloned()
                    .flatten()
                    .or_else(|| self.ref_alias_target(&args[i]))
                {
                    alias_map.insert(port.name.name.clone(), frozen);
                }
                // Chained identity binding: an actual that is itself the
                // caller's identity-bound formal resolves to the caller's
                // actual (the callee's frames are not pushed yet, so the top
                // of the stacks is the caller's). Without this a formal named
                // like its actual rewrote `a` to `a` forever.
                let mut actual = args[i].clone();
                if let ExprKind::Ident(h) = &actual.kind {
                    if h.path.len() == 1 && h.path[0].selects.is_empty() {
                        let n = h.path[0].name.name.clone();
                        if self
                            .ref_identity_stack
                            .last()
                            .is_some_and(|v| v.iter().any(|x| *x == n))
                        {
                            if let Some(up) = self
                                .ref_binding_stack
                                .last()
                                .and_then(|m| m.get(&n))
                                .cloned()
                            {
                                actual = up;
                            }
                        }
                    }
                }
                ref_map.insert(port.name.name.clone(), actual);
            }
        }
        if !leaf_aliases.is_empty()
            && let Some(marker) = self.ref_leaf_frame_marker()
        {
            alias_map.extend(leaf_aliases);
            alias_map.extend([marker]);
            self.ref_park_flags |= super::ref_aliases::REF_PARK_LEAVES;
        }
        if alias_map.values().any(|s| Self::is_ref_elem_storage(s)) {
            self.ref_park_flags |= super::ref_aliases::REF_PARK_ELEMS;
        }
        // An aliased ref writes through during the call — a return copy-out
        // would CLOBBER writes other processes made to the actual while this
        // call was suspended (observed: an observer's write overwritten by
        // the callee's stale copy).
        output_bindings.retain(|(n, _)| !alias_map.contains_key(n));
        self.ref_binding_stack.push(ref_map);
        // A `ref` formal whose actual has the SAME name (`sum(ref int cnt)`
        // called as `sum(cnt)`) cannot be steered by the alias map: the
        // redirect would rewrite the name to itself (see
        // `ref_formal_redirect_hier`). Drop its frame copy instead, so plain
        // resolution reaches the actual's storage for reads and writes.
        if let Some(frame) = self.local_stack.last_mut() {
            let frame = frame.make_mut();
            for (formal, storage) in &alias_map {
                if formal == storage {
                    frame.remove(formal);
                }
            }
        }
        self.ref_pins_acquire(&alias_map);
        self.ref_alias_stack.push(alias_map);
        self.ref_identity_stack.push(identity_formals);
        self.refresh_ref_redirect_hot();
        // §13.5 / §6.16: record the `string` FORMALS of this frame so `s[i]`
        // writes a character instead of hitting the frame-local bit-slice
        // arm. Kept per process, keyed by this frame's generation, rather
        // than in the global `string_signals` set (see
        // `task_string_formals`).
        let pushed_string_formals = match self.local_gen_stack.last() {
            Some(&fgen) => match self.task_frame_strings(fgen, &td.ports) {
                Some(entry) => {
                    self.task_string_formals.push(entry);
                    true
                }
                None => false,
            },
            None => false,
        };
        self.return_value = None;
        let saved_break = self.break_flag;
        let saved_continue = self.continue_flag;
        let saved_return = self.return_flag;
        self.break_flag = false;
        self.continue_flag = false;
        self.return_flag = false;
        let prev_static = self.current_static_task.take();
        if matches!(td.lifetime, Some(crate::ast::types::Lifetime::Static)) {
            self.current_static_task = Some(td.name.name.name.clone());
        }
        // §6.21: an `automatic` task's locals are per-invocation — they need
        // the same per-call array isolation class methods get (see the
        // enumerator-lifetime in `exec_stmt_var_decl`). A default (unmarked)
        // module task is static and shares its locals, so only an explicit
        // `automatic` lifetime sets this.
        let prev_auto = self.current_auto_task.take();
        if matches!(td.lifetime, Some(crate::ast::types::Lifetime::Automatic)) {
            self.current_auto_task = Some(td.name.name.name.clone());
        }
        // §9.6.2 bookkeeping: this pid is now executing an invocation of
        // the named task, so a cross-process `disable <task>` can find it.
        let tname = td.name.name.name.clone();
        if !self.cg_task_events.is_empty() {
            self.sample_task_events(&tname, false);
        }
        self.active_task_pids
            .entry(tname.clone())
            .or_default()
            .insert(self.current_pid);
        // §21.2.1.7 `%m`: entering a task RESETS the lexical scope to just
        // this task (leaf name — the decl name may be instance-qualified),
        // saving the caller's scope for restoration on return.
        let m_entry = self.subroutine_m_entry(&tname, td.span, self.pending_pkg_scope.as_deref());
        let saved_m_scope = std::mem::replace(&mut self.m_scope_stack, m_entry);
        TaskCleanup {
            frame_scope_hint: None,
            prev_hint: None,
            caller_body_scope: None,
            saved_m_scope,
            task_name: Some(tname),
            first_fork_pid: self.next_pid,
            array_writebacks,
            queue_writebacks,
            output_bindings,
            default_output_bindings,
            assoc_params,
            array_params,
            pushed_string_formals,
            saved_break,
            saved_continue,
            saved_return,
            prev_static,
            prev_auto,
            pushed_method_this: false,
            saved_spec: None,
            formal_metadata,
            struct_formal_meta,
            modclass: None,
        }
    }

    /// §23.8: an instance (module / interface) task body resolves names in
    /// its own scope — a calling class method's `this` must not be visible,
    /// or an unqualified call binds to the caller's method instead of the
    /// interface's or its imported package's subroutine. Unwound with the
    /// method frame (`pushed_method_this`).
    pub(super) fn push_instance_task_context(&mut self, cleanup: &mut TaskCleanup) {
        if cleanup.pushed_method_this || self.this_stack.last().copied().flatten().is_none() {
            return;
        }
        cleanup.saved_spec = self.current_spec.clone();
        cleanup.pushed_method_this = true;
        self.this_stack.push(None);
        self.class_context_stack.push(None);
        self.method_local_base
            .push(self.local_stack.len().saturating_sub(1));
        self.current_spec = None;
    }

    pub(super) fn push_task_method_this(
        &mut self,
        handle_opt: Option<usize>,
        mclass: String,
        cleanup: &mut TaskCleanup,
    ) {
        cleanup.saved_spec = self.current_spec.clone();
        cleanup.pushed_method_this = true;
        // A method task body starts its own `%m` chain; the caller's comes
        // back with `saved_m_scope` on return.
        self.m_scope_stack.clear();
        self.this_stack.push(handle_opt);
        self.class_context_stack.push(Some(mclass.clone()));
        // §23 / §13.4: record the base of THIS method's own locals so
        // `get_expr_type_name`'s `in_any_frame` check only sees the current
        // inlined method's locals — not a caller's same-named local that
        // leaked into the flat `var_class_types` map (e.g. a `uvm_sequence_base
        // seq` local on the sequencer shadowing a sequence subclass's `seq`
        // member, breaking virtual dispatch of `body()` in nested
        // sequence-`start()` calls). The synchronous method path pushes this
        // right after binding the locals frame; mirror it here.
        self.method_local_base
            .push(self.local_stack.len().saturating_sub(1));
        if let Some(spec) = self.task_method_spec(handle_opt, &mclass) {
            self.current_spec = Some(spec);
        }
        // §8/§23.9: see `modclass_depth`.
        if let Some(h) = handle_opt
            && self.any_modclass()
            && let Some(inst) = self.modclass_instance(h)
        {
            self.modclass_rename_frame(h, &mclass, &inst);
            self.modclass_depth.set(self.modclass_depth.get() + 1);
            *self.activation_scope.borrow_mut() = Some(inst.clone());
            // The resolve hint too, kept across a suspend (`frame_scope_hint`).
            if cleanup.frame_scope_hint.is_none() {
                cleanup.prev_hint = self.name_resolve_hint.borrow().clone();
            }
            *self.name_resolve_hint.borrow_mut() = Some(inst.clone());
            cleanup.frame_scope_hint = Some(inst.clone());
            cleanup.modclass = Some(inst);
        }
    }

    /// The class specialization a method task's body runs under — what
    /// `push_task_method_this` makes `current_spec` — or `None` when the
    /// caller's stays in force. `bind_task_frame` resolves the formals'
    /// type parameters under it before `this` is pushed.
    pub(super) fn task_method_spec(
        &self,
        handle_opt: Option<usize>,
        mclass: &str,
    ) -> Option<(String, String)> {
        let mut spec = None;
        if let Some(h) = handle_opt {
            if let Some(inst) = self.heap.get(h).and_then(|o| o.as_ref()) {
                let cn = inst.class_name.to_string();
                let bindings = inst.type_bindings().clone();
                let differs = match self.current_spec.as_ref() {
                    None => true,
                    Some((b, s)) => {
                        *b != self.class_origin(&cn)
                            || inst
                                .spec()
                                .is_some_and(|(ib, is)| ib != b || is != s)
                    }
                };
                if differs {
                    if inst.spec().is_some() {
                        spec = inst.spec().cloned();
                    } else if let Some(cd) = self.module.classes.get(&cn) {
                        let mut param_names = cd.param_order.clone();
                        if param_names.is_empty() {
                            param_names = cd.type_param_names.clone();
                        }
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
                                spec = Some((cn, sig_frags.join(",")));
                            }
                        }
                    }
                }
            }
        }
        // §8.25 (generic receiver specialization). The synchronous method path
        // (`exec_method_in_class_hierarchy`) seeds `current_spec` from the
        // CONCRETE receiver's extends chain when the method is DECLARED in a
        // PARAMETERIZED ancestor. The task path had only the instance's own
        // bindings, which for a non-parameterized leaf carry nothing — so a
        // virtual TASK inherited from a parameterized base (`class d extends
        // pbase;` with an inherited `task body()` that uses `T`, e.g.
        // `T::type_id::create`) resolved `T` to the unknown-type fallback,
        // `logic`, and every create returned null: the run reported UVM_ERROR 0
        // while driving no transactions at all. Mirror the function path here.
        if let Some(s) = handle_opt.and_then(|h| self.inherited_method_spec(h, mclass)) {
            spec = Some(s);
        }
        spec
    }
}

#[cfg(test)]
#[path = "callable_runtime_body_tests.rs"]
mod callable_runtime_body_tests;
