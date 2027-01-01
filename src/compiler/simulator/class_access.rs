//! Simulator class access.

use super::*;

impl Simulator {
    /// `%m` prefix of class `cname`: its declaring package, enclosing class
    /// chain or declaring module instance, then the class name. A class of
    /// the compilation unit renders at unit scope — the class chain alone,
    /// under no instance (xrun: `$unit_0x…::cls`).
    pub(super) fn class_m_root(&self, cname: &str) -> String {
        let mut path = self.class_source_name(cname).to_string();
        let mut outer = cname.to_string();
        for _ in 0..16 {
            match self
                .module
                .classes
                .get(&outer)
                .and_then(|cd| cd.enclosing.clone())
            {
                Some(enc) => {
                    path = format!("{}.{}", enc, path);
                    outer = enc;
                }
                None => break,
            }
        }
        if let Some(pkg) = self.module.class_decl_pkg.get(&outer) {
            return format!("{}.{}", pkg, path);
        }
        let creation = self
            .this_stack
            .last()
            .copied()
            .flatten()
            .and_then(|h| self.heap.get(h).and_then(|o| o.as_ref()))
            .map(|i| self.instance_relative_scope(i.creation_scope()))
            .unwrap_or_default();
        let decl_module = self
            .module
            .classes
            .get(&outer)
            .and_then(|cd| cd.declaring_module.clone());
        let inst = match decl_module {
            Some(m) if m == self.module.name => String::new(),
            Some(m) => {
                let paths: Vec<&str> = self
                    .module
                    .instances
                    .iter()
                    .filter(|i| i.def_name == m)
                    .map(|i| i.path.as_str())
                    .collect();
                let within = paths.iter().find(|p| {
                    creation == **p
                        || creation
                            .strip_prefix(**p)
                            .is_some_and(|r| r.starts_with('.'))
                });
                match (within, paths.as_slice()) {
                    (Some(p), _) => p.to_string(),
                    (None, [only]) => only.to_string(),
                    _ => creation,
                }
            }
            None => {
                // §3.12.1: a class declared at compilation-unit scope — no
                // declaring module, no package owner — renders at unit
                // scope: the class chain alone (`cls`, `acls`, `S`), under
                // no instance, wherever the object was created and however
                // the method is reached (a static call has no `this` at
                // all). xrun prints `$unit_0x…::cls`; the canonical golden
                // is `cls.m`. This generalizes the former multi-top-only
                // early return.
                return path;
            }
        };
        // §23.6: instance-qualified class keys already contain this owner.
        // `%m` adds the instance separately, so include its path only once.
        let class_path = path
            .strip_prefix(inst.as_str())
            .and_then(|rest| rest.strip_prefix('.'))
            .unwrap_or(&path);
        format!("{}.{}", self.hier_path(&inst), class_path)
    }

    /// The `m_scope_stack` a subroutine starts with: its leaf name, marked as
    /// a subroutine frame. A package subroutine or one declared in another
    /// instance or generate block (`u.mf`, `g.f`) also carries its absolute
    /// declaring path; a `$unit` one (§3.12.1) renders at unit scope; a bare
    /// module subroutine is named from the caller's instance.
    pub(super) fn subroutine_m_entry(
        &self,
        full: &str,
        span: crate::ast::Span,
        pkg: Option<&str>,
    ) -> Vec<String> {
        let (prefix, leaf) = match full.split_once("::").or_else(|| full.rsplit_once('.')) {
            Some((p, l)) => (Some(p), l),
            None => (None, full),
        };
        let owner = prefix.is_none().then(|| {
            // The package whose declaration this body IS (spans compare
            // the hoisted bare copy with the package-qualified one).
            [
                pkg,
                self.module.func_decl_scope.get(leaf).map(|p| p.as_str()),
                self.module.pkg_subr_owner.get(leaf).map(|p| p.as_str()),
            ]
            .into_iter()
            .flatten()
            .find(|p| {
                let key = format!("{}::{}", p, leaf);
                self.module.functions.get(&key).map(|f| f.span) == Some(span)
                    || self.module.tasks.get(&key).map(|t| t.span) == Some(span)
            })
        });
        match (prefix, owner.flatten()) {
            (Some(p), _) => {
                // A dotted spelling whose prefix names a PACKAGE — the
                // parser normalizes `cpkg::pkg_fn` to `cpkg.pkg_fn`, and a
                // nested call inside an inlined package body qualifies the
                // callee the same way. The tables hold the declaration
                // under the `::` spelling and the package renders at root
                // scope; `hier_path` would wrongly nest it under the top
                // instance (`top.cpkg.pkg_fn`).
                let root = if self
                    .module
                    .functions
                    .contains_key(&format!("{}::{}", p, leaf))
                    || self
                        .module
                        .tasks
                        .contains_key(&format!("{}::{}", p, leaf))
                {
                    p.to_string()
                } else {
                    self.hier_path(p)
                };
                vec![
                    format!("{}{}", M_ROOT_MARK, root),
                    format!("{}{}", M_SUBR_MARK, leaf),
                ]
            }
            (None, Some(pk)) => vec![
                format!("{}{}", M_ROOT_MARK, pk),
                format!("{}{}", M_SUBR_MARK, leaf),
            ],
            // §3.12.1: a `$unit` subroutine — this body is the injected
            // compilation-unit copy (span match) — renders at unit scope
            // (`ufn`), under no instance.
            (None, None)
                if self
                    .module
                    .unit_subr_scope
                    .get(leaf)
                    .is_some_and(|s| *s == span) =>
            {
                vec![format!("{}{}", M_ROOT_MARK, leaf)]
            }
            (None, None) => vec![format!("{}{}", M_SUBR_MARK, leaf)],
        }
    }

    /// The `m_scope_stack` chain for the callee-scope ATTRIBUTION an inline
    /// was reached through (`AssertImmData.callee`): the same chain
    /// `subroutine_m_entry` builds for the declaration the attribution
    /// names, with the span taken from the tables' own entry instead of a
    /// caller-supplied one. A `P::name` attribution is already the
    /// package-qualified spelling; a dotted attribution carries its
    /// declaring instance prefix, or names a package reached through a
    /// dotted spelling (the tables hold only the bare leaf then, so the
    /// span comes from it); a bare attribution goes through the owner
    /// lookup, then the `$unit` marking.
    pub(super) fn subroutine_key_m_entry(&self, key: &str) -> Vec<String> {
        if let Some((pkg, leaf)) = key.rsplit_once("::") {
            return vec![
                format!("{}{}", M_ROOT_MARK, pkg),
                format!("{}{}", M_SUBR_MARK, leaf),
            ];
        }
        let leaf = key.rsplit('.').next().unwrap_or(key);
        // The tables' entry for this spelling; a package reached through a
        // dotted spelling registers only the bare leaf, so fall back to it
        // for the span the owner lookup compares.
        let span = self
            .module
            .functions
            .get(key)
            .map(|f| f.span)
            .or_else(|| self.module.tasks.get(key).map(|t| t.span))
            .or_else(|| self.module.functions.get(leaf).map(|f| f.span))
            .or_else(|| self.module.tasks.get(leaf).map(|t| t.span));
        // §3.12.1: a `$unit` subroutine — the entry this attribution
        // resolves to is the injected compilation-unit copy — renders at
        // unit scope (`ufn`), under no instance.
        if let Some(span) = span
            && self
                .module
                .unit_subr_scope
                .get(leaf)
                .is_some_and(|s| *s == span)
        {
            return vec![format!("{}{}", M_ROOT_MARK, leaf)];
        }
        self.subroutine_m_entry(key, span.unwrap_or_else(crate::ast::Span::dummy), None)
    }

    #[inline]
    pub(super) fn check_monitor(&mut self) {
        // Idle: the body below would return at once. `$monitoroff` pauses
        // only the `$monitor` (§21.2.3); `$fmonitor` tasks have no
        // on/off counterpart (§21.3.2) and keep printing until `$fclose`.
        if (self.monitor_paused || self.monitor.is_none()) && self.fmonitors.is_empty() {
            return;
        }
        self.check_monitor_slow()
    }

    #[inline(never)]
    fn check_monitor_slow(&mut self) {
        // No `sync_table_to_hashmap()` here: this runs at the end of
        // EVERY time slot, and the sync mirrors the whole design
        // (every signal and array element) into the name-keyed copy
        // whenever anything was written — O(design) per slot, so a
        // $monitor beside a 64K-entry memory made simulation ~1000x
        // slower than the same design without one. Argument reads
        // consult `signal_table` first (see `lookup_signal_value` /
        // `get_signal_value_by_name`), exactly as the $strobe drain
        // already relies on; the mirror is only for dump/inspection
        // paths, which sync on demand.
        // LRM §21.2.3: a monitor prints once when armed, then again only
        // when one of its monitored arguments changes — EXCLUDING the time
        // functions (otherwise it would print every time step). Snapshot
        // the non-time argument values and compare against the last print.
        // The $fmonitor* variants watch args[1..] (args[0] is the file
        // descriptor) and write to that descriptor instead of stdout;
        // §21.3.2 allows any number of them beside the one $monitor.
        let mut jobs: Vec<(
            String,
            Vec<Expression>,
            String,
            String,
            Option<Vec<Value>>,
            Option<usize>,
        )> = Vec::new();
        if !self.monitor_paused
            && let Some((tn, args)) = self.monitor.clone()
        {
            jobs.push((
                tn,
                args,
                self.monitor_scope.clone(),
                self.monitor_m_suffix.clone(),
                self.monitor_arg_prev.clone(),
                None,
            ));
        }
        for (i, (tn, args, scope, suffix, prev, _raw)) in self.fmonitors.iter().enumerate() {
            jobs.push((
                tn.clone(),
                args.clone(),
                scope.clone(),
                suffix.clone(),
                prev.clone(),
                Some(i),
            ));
        }
        for (tn, args, scope, suffix, prev, fidx) in jobs {
            let is_file = tn.starts_with("$fmonitor");
            let watch: &[Expression] = if is_file {
                args.get(1..).unwrap_or(&[])
            } else {
                &args[..]
            };
            let cur: Vec<Value> = watch
                .iter()
                .filter(|a| !Self::is_monitor_time_arg(a))
                .map(|a| self.eval_expr(a))
                .collect();
            if prev.as_deref() == Some(cur.as_slice()) {
                continue;
            }
            // Reinstall the ARMING scope so a `%m` in the format string
            // names the instance that armed the monitor, not whatever the
            // slot-end check happens to run under.
            let saved_block = std::mem::take(&mut self.m_block_scope);
            let saved_suffix = std::mem::replace(&mut self.monitor_m_suffix, suffix);
            self.m_block_scope = scope;
            self.monitor_m_active = true;
            if is_file {
                let tn2 = format!("$monitor{}", &tn["$fmonitor".len()..]);
                let _ = self.write_file_handle_named(&args, true, &tn2);
            } else {
                let m = self.format_args(&args, &tn);
                self.record_output(m.clone());
                self.stdout_writeln(&m);
            }
            self.monitor_m_active = false;
            self.m_block_scope = saved_block;
            self.monitor_m_suffix = saved_suffix;
            match fidx {
                Some(i) => {
                    if let Some(m) = self.fmonitors.get_mut(i) {
                        m.4 = Some(cur);
                    }
                }
                None => self.monitor_arg_prev = Some(cur),
            }
        }
    }

    /// The receiver of `a.b.method(...)` as an expression, built ONCE per
    /// call site (keyed by the identifier's span) and reused: rebuilding it
    /// per call cloned every path segment string and, worse, discarded the
    /// identifier's resolved-name cache, so each call re-resolved from
    /// scratch. Same context-insensitive caching the AST node itself uses.
    pub(super) fn method_receiver_expr(
        &mut self,
        hier: &HierarchicalIdentifier,
        keep: usize,
    ) -> std::rc::Rc<Expression> {
        // The cached receiver node carries its own resolution cells, which
        // the first evaluation fills under ITS scope hint. Keyed by span
        // alone, every instance of a module executing the same source line
        // then read the first instance's resolution: `q.push_back(..)` in
        // ten sibling instances pushed into one instance's queue. The
        // scope hint is part of the key (interned, so the hot path pays one
        // string hash and no clone).
        let hint_id = match self.name_resolve_hint.borrow().as_deref() {
            None => 0,
            Some(h) => match self.method_receiver_hint_ids.get(h) {
                Some(&id) => id,
                None => {
                    let id = self.method_receiver_hint_ids.len() as u32 + 1;
                    self.method_receiver_hint_ids.insert(h.to_string(), id);
                    id
                }
            },
        };
        // The hint alone is not enough: a loop body or a display runs with
        // NO hint, and every instance's inlined copy of the same source line
        // shares one span. The inliner already prefixed the head identifier
        // per instance (`u0.q` / `u1.q`), so interning it too keeps the
        // entry per instance — `q.size()` inside a `for` in ten siblings
        // otherwise read the first sibling's queue.
        // §7.9 / §23.6: generated calls may share a dummy span and head
        // (`g.s.q.push_back`, `g.s.aa.num`). Keep the entire receiver in
        // the key; its first segment alone aliases distinct members.
        let receiver;
        let head = if keep == 1 && hier.root.is_none() {
            hier.path[0].name.name.as_str()
        } else {
            receiver = format!("{}{}", if hier.root.is_some() { "$root." } else { "" },
                hier.path[..keep].iter().map(|s| s.name.name.as_str()).collect::<Vec<_>>().join("."));
            receiver.as_str()
        };
        let cacheable = hier.path[..keep].iter().all(|s| s.selects.is_empty());
        let head_id = match self.method_receiver_hint_ids.get(head) {
            Some(&id) => id,
            None => {
                let id = self.method_receiver_hint_ids.len() as u32 + 1;
                self.method_receiver_hint_ids.insert(head.to_string(), id);
                id
            }
        };
        let key = (
            hier.span.start as usize,
            hier.span.end as usize,
            keep,
            hint_id,
            head_id,
        );
        if cacheable && let Some(e) = self.method_receiver_cache.get(&key) {
            return e.clone();
        }
        let base = HierarchicalIdentifier {
            root: hier.root.clone(),
            module_scoped: hier.module_scoped,
            path: hier.path[..keep].to_vec(),
            span: hier.span,
            cached_signal_id: crate::ast::cache::SignalCache::new(None),
            cached_resolved_name: crate::ast::cache::NameCache::new(),
            bound: crate::ast::binding::Bound::UNSET,
        };
        let e = std::rc::Rc::new(Expression::new(ExprKind::Ident(Box::new(base)), hier.span));
        if cacheable {
            self.method_receiver_cache.insert(key, e.clone());
        }
        e
    }

    /// Resolved flat name of a hierarchical identifier, BORROWED from the
    /// node's own cache whenever it has one (`Cow::Borrowed`), so the hot
    /// read paths stop allocating a String per resolution. The lifetime is
    /// the node's, not `self`'s, so callers can keep the name across `&mut
    /// self` calls. Owned only on the frame-dependent paths (per-process
    /// local-dyn rename, package-ambiguous free names) and the first
    /// computation of an uncacheable shape.
    /// `cg::type_option.<field>` — the covergroup TYPE's option table,
    /// seeded from the body's `type_option.f = v;` items and the §19.7.1
    /// defaults (weight 1, goal 90, strobe 0, merge_instances 0).
    pub(super) fn cg_type_option_get(&mut self, cg: &str, field: &str) -> Option<Value> {
        if !self.module.covergroups.contains_key(cg) {
            return None;
        }
        if !self.cg_type_options.contains_key(cg) {
            let mut t: HashMap<String, Value> = HashMap::default();
            t.insert("weight".into(), Value::from_u64(1, 32));
            t.insert("goal".into(), Value::from_u64(90, 32));
            t.insert("strobe".into(), Value::from_u64(0, 1));
            t.insert("merge_instances".into(), Value::from_u64(0, 1));
            t.insert("comment".into(), Value::from_string(""));
            let seeds: Vec<(String, Expression)> = self
                .module
                .covergroups
                .get(cg)
                .map(|d| {
                    d.items
                        .iter()
                        .filter_map(|it| match it {
                            CovergroupItem::TypeOption { name, val } => {
                                Some((name.clone(), val.clone()))
                            }
                            _ => None,
                        })
                        .collect()
                })
                .unwrap_or_default();
            for (n, e) in seeds {
                let v = self.eval_expr(&e);
                t.insert(n, v);
            }
            self.cg_type_options.insert(cg.to_string(), t);
        }
        self.cg_type_options
            .get(cg)
            .and_then(|t| t.get(field))
            .cloned()
    }

    /// The covergroup instance of a `cg.option.<name>` access: the path
    /// before `option`, so `o.cc.option.<name>` reaches a covergroup held
    /// by a class object. The caller checks the `option` segment.
    pub(super) fn cg_option_target(&mut self, hier: &HierarchicalIdentifier) -> Option<usize> {
        if hier.path.len() < 3 || hier.path.iter().any(|s| !s.selects.is_empty()) {
            return None;
        }
        let head = Expression::new(
            ExprKind::Ident(Box::new(HierarchicalIdentifier {
                root: hier.root.clone(),
                module_scoped: hier.module_scoped,
                path: hier.path[..hier.path.len() - 2].to_vec(),
                span: hier.span,
                cached_signal_id: crate::ast::cache::SignalCache::new(None),
                cached_resolved_name: crate::ast::cache::NameCache::new(),
                bound: crate::ast::binding::Bound::UNSET,
            })),
            hier.span,
        );
        let h = self.eval_expr(&head).to_u64()? as usize;
        self.cg_index(h)
    }

    /// Evaluate an option expression of covergroup instance `idx` in the
    /// instance's own scope (`cg_bin_scope`), so one set from a constructor
    /// argument reads back as the value the coverage uses.
    pub(super) fn cg_eval_in_inst_scope(&mut self, idx: usize, e: &Expression) -> Option<Value> {
        let inst = self.cg_heap.get(idx)?.as_ref()?;
        let scope = Self::cg_bin_scope(inst);
        if scope.is_empty() {
            return Some(self.eval_expr(e));
        }
        let frame = scope.iter().cloned().collect();
        let owner = inst.owner;
        let scope_hint = inst
            .cg_name
            .rsplit_once('.')
            .filter(|_| !inst.cg_name.contains("::"))
            .map(|(scope, _)| scope.to_string());
        let saved_hint = scope_hint.map(|scope| self.name_resolve_hint.replace(Some(scope)));
        self.push_local_frame(frame);
        self.this_stack.push(owner);
        let value = self.eval_expr(e);
        self.this_stack.pop();
        self.pop_local_frame();
        if let Some(saved_hint) = saved_hint {
            self.name_resolve_hint.replace(saved_hint);
        }
        Some(value)
    }

    /// §19.7 `cg.option.<name>`: the value set at run time, else by the
    /// covergroup body, else the option's default. A body option is read in
    /// the instance's own scope (`cg_bin_scope`), so one set from a
    /// constructor argument reads back as the value the coverage uses.
    pub(super) fn cg_option_read(&mut self, idx: usize, field: &str) -> Option<Value> {
        let inst = self.cg_heap.get(idx)?.as_ref()?;
        if let Some(v) = inst.options.get(field) {
            return Some(v.clone());
        }
        let body = self.module.covergroups.get(&inst.cg_name).and_then(|d| {
            d.items.iter().find_map(|it| match it {
                CovergroupItem::Option { name, val } if name == field => Some(val.clone()),
                _ => None,
            })
        });
        if let Some(e) = body {
            return self.cg_eval_in_inst_scope(idx, &e);
        }
        let n = match field {
            "weight" | "at_least" => 1,
            "goal" => 100,
            "auto_bin_max" => 64,
            "per_instance" | "detect_overlap" | "cross_num_print_missing" | "get_inst_coverage" => {
                0
            }
            "name" | "comment" => return Some(Value::from_string("")),
            _ => return None,
        };
        Some(Value::from_u64(n, 32))
    }

    /// The `[cg, type_option, field]` shape of a scoped type-option access.
    pub(super) fn cg_type_option_path(
        &self,
        hier: &HierarchicalIdentifier,
    ) -> Option<(String, String)> {
        if hier.path.len() == 3
            && hier.path.iter().all(|s| s.selects.is_empty())
            && hier.path[1].name.name == "type_option"
            && self
                .module
                .covergroups
                .contains_key(&hier.path[0].name.name)
        {
            Some((
                hier.path[0].name.name.clone(),
                hier.path[2].name.name.clone(),
            ))
        } else {
            None
        }
    }

    /// §6.20.2/§26.3 (issue #425): the qualified key `pkg::leaf` when it names
    /// a COLLECTION. Unpacked-array package localparams keep their QUALIFIED
    /// registration only — the `pkg::LIM` shape key plus per-element signals
    /// `pkg::LIM[i]` — because a bare hoist would leak the name past the
    /// import machinery (§26.2.2) and collide with a module's own same-named
    /// array; contested package variables likewise get their own `pkg::name`
    /// storage. `None` when the qualified spelling names no collection
    /// (ordinary package variables hoist bare as before).
    ///
    /// #2852: a PACKED parameter with recorded geometry (`packed_full_dims`)
    /// or an element field layout (`packed_struct_fields`) is likewise a
    /// qualified object — its element/member selects slice the flat vector,
    /// so they need the qualified registration to survive resolution. Without
    /// it `p::P[i]` / `p::P[i].f` stripped to the bare name and bound to a
    /// same-named local or hoisted signal in the using scope. A scalar packed
    /// param records neither table and still hoists bare, as before. The
    /// geometry tables are NOT storage, though: a hit routes reads to the
    /// qualified key, so that key must also HOLD the value (a `parameters`
    /// entry or a signal cell). A non-contested package variable records its
    /// geometry under `pkg::name` while its value hoists under the bare
    /// name — for it the qualifier must still be stripped.
    pub(super) fn pkg_qual_collection_key(&self, pkg: &str, leaf: &str) -> Option<String> {
        let q = format!("{}::{}", pkg, leaf);
        // The four unpacked-collection tables ARE storage: a hit means the
        // qualified spelling names a cell of its own.
        if self.has_array_entry(&q)
            || self.has_array_2d_or_nd(&q)
            || self.has_dynamic_array(&q)
            || self.has_assoc_entry(&q)
        {
            return Some(q);
        }
        let geometry = self.module.packed_full_dims.contains_key(&q)
            || self.module.packed_struct_fields.contains_key(&q)
            // #2852: an array of a typedef'd enum (`e1_t [1:0] EE`) records only
            // an element width — its single normalized range is deliberately
            // left out of `packed_full_dims` — but that width is exactly what
            // lets the runtime slice `EE[1]` as an element instead of a bit.
            || self.module.packed_signal_elem_widths.contains_key(&q);
        let storage = self.module.parameters.contains_key(&q)
            || self.signal_name_to_id.contains_key(q.as_str());
        (geometry && storage).then_some(q)
    }

    /// §26.3: the name in the parameter table of the constant or enumeration
    /// label that `h` writes with its package (`pkg::NAME`).
    /// `resolve_hier_name` drops the package, and the bare name can be the
    /// constant of another package that some module imports, or no name at
    /// all. None for an unpacked array, whose elements have names of their own
    /// (`pkg_qual_collection_key`), and for any other name.
    pub(super) fn package_constant_name(&self, h: &HierarchicalIdentifier) -> Option<String> {
        let [pkg, name] = h.path.as_slice() else {
            return None;
        };
        if !name.scoped || h.path.iter().any(|seg| !seg.selects.is_empty()) {
            return None;
        }
        self.package_parameter(&pkg.name.name, &name.name.name)
    }

    /// §26.3: the constant or enumeration label that `h` writes with its
    /// package, or the member of a struct constant (`pkg::S.m`). It decides
    /// the sign, the width and the type of the operand (§11.6.1, §11.8.1):
    /// the bare name that `resolve_hier_name` gives can be a constant of
    /// another type, of another package or of the module.
    pub(super) fn package_constant_value(&self, h: &HierarchicalIdentifier) -> Option<&Value> {
        let [pkg, name, members @ ..] = h.path.as_slice() else {
            return None;
        };
        if !name.scoped || h.path.iter().any(|seg| !seg.selects.is_empty()) {
            return None;
        }
        let mut key = self.package_parameter(&pkg.name.name, &name.name.name)?;
        for member in members {
            key.push('.');
            key.push_str(&member.name.name);
        }
        self.module
            .parameters
            .get(key.as_str())
            .filter(|v| v.width > 0)
    }

    /// `pkg::name`, if the package `pkg` has a constant `name` that is no
    /// unpacked array.
    fn package_parameter(&self, pkg: &str, name: &str) -> Option<String> {
        if !self.module.packages.contains(pkg) {
            return None;
        }
        let key = format!("{pkg}::{name}");
        (self.module.parameters.contains_key(key.as_str())
            && !(self.has_array_entry(&key)
                || self.has_array_2d_or_nd(&key)
                || self.has_dynamic_array(&key)
                || self.has_assoc_entry(&key)))
        .then_some(key)
    }

    /// Whether `name`, which `resolve_hier_name` gives for `h`, may be another
    /// variable than the one `h` writes with its package or class: the search
    /// drops `pkg::` and `C::`. The bare name is known to be the package's own
    /// variable when no other package and no module declares it (§26.3); a
    /// variable whose name is shared is stored as `pkg::name`
    /// (`pkg_var_storage`).
    pub(super) fn scope_is_lost(&self, h: &HierarchicalIdentifier, name: &str) -> bool {
        if !h.path.iter().any(|seg| seg.scoped) || name.contains("::") {
            return false;
        }
        let [pkg, var, ..] = h.path.as_slice() else {
            return true;
        };
        let (pkg, var) = (pkg.name.name.as_str(), var.name.name.as_str());
        let own = self.module.packages.contains(pkg)
            && self
                .module
                .pkg_var_decls
                .contains_key(format!("{pkg}::{var}").as_str())
            && self.pkg_var_storage(pkg, var).is_none()
            && name
                .strip_prefix(var)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(['.', '[']));
        !own
    }

    pub(super) fn resolve_hier_name<'h>(
        &self,
        hier: &'h HierarchicalIdentifier,
    ) -> std::borrow::Cow<'h, str> {
        if self.name_stats_on {
            self.name_stats[1].set(self.name_stats[1].get() + 1);
        }
        // The two probes below are context-sensitive, so they used to run
        // AHEAD of the memo and re-pay on every read and write of an ordinary
        // name: a `local_dyn` frame scan for the first, and a hash of
        // `pkg_ambiguous_names` (plus, for a contested leaf, `format!`-ing a
        // qualified name and walking the scope chain) for the second. Both are
        // provably inert here, and then the memo answers with exactly what the
        // original order reaches one step later:
        //   * a multi-segment path takes neither probe (both need one segment);
        //   * the renamed-local probe has nothing to find with no frame live;
        //   * the package probe is guarded by `pkg_ambiguous_names`, whose
        //     members are fixed at construction, so the filter rejects a leaf
        //     it cannot contain.
        let probes_inert = hier.path.len() != 1
            || (self.local_dyn.is_empty()
                && !crate::compiler::simulator::write_tracking::shape_bit_may_be_set(
                    self.pkg_ambiguous_filter,
                    hier.path[0].name.name.as_str(),
                ));
        if probes_inert {
            if let Some(cached) = hier.cached_resolved_name.get() {
                return std::borrow::Cow::Borrowed(cached.as_str());
            }
        }
        if hier.path.len() == 1 && hier.path[0].selects.is_empty() {
            if let Some(uq) = self.dyn_name_lookup(&hier.path[0].name.name) {
                return std::borrow::Cow::Owned(uq.to_string());
            }
        }
        // §8.6, §23.9: in a method the class's own collection hides a
        // variable of the same name outside the class.
        if !self.clashing_class_colls.is_empty()
            && hier.path.len() == 1
            && hier.path[0].selects.is_empty()
            && let Some(k) = self.own_clashing_coll(&hier.path[0].name.name)
        {
            return std::borrow::Cow::Owned(k);
        }
        // §8.6, §23.9: in a module-scoped class method (where per-node
        // caching is bypassed), a method local/formal or `this` property
        // shadows any enclosing module-instance or hierarchical signal of the
        // same name. Check them before `resolve_hier_name_slow` /
        // `resolve_hier_name_uncached` scans the design hierarchy (#3039).
        if hier.root.is_none()
            && hier.path.len() == 1
            && self.module_class_method_active()
        {
            let leaf = hier.path[0].name.name.as_str();
            if self
                .local_stack
                .last()
                .is_some_and(|frame| frame.contains_key(leaf))
            {
                return std::borrow::Cow::Borrowed(leaf);
            }
            if hier.path[0].selects.is_empty()
                && !self.clashing_class_colls.contains(leaf)
                && let Some(Some(this_h)) = self.this_stack.last().copied()
                && this_h != 0
                && self
                    .heap
                    .get(this_h)
                    .and_then(|o| o.as_ref())
                    .is_some_and(|inst| inst.read_prop(leaf).is_some())
            {
                return std::borrow::Cow::Borrowed(leaf);
            }
        }
        if !self.pkg_ambiguous_names.is_empty() && hier.path.len() == 1 {
            let leaf = hier.path[0].name.name.as_str();
            if self.pkg_ambiguous_names.contains(leaf)
                && !self
                    .local_stack
                    .last()
                    .is_some_and(|l| l.contains_key(leaf))
            {
                if let Some(Some(pkg)) = self.pkg_scope_stack.last() {
                    let qual = format!("{}::{}", pkg, leaf);
                    if self.signal_name_to_id.contains_key(qual.as_str()) {
                        return std::borrow::Cow::Owned(qual);
                    }
                } else if !self.contested_pkg_vars.is_empty()
                    && self.contested_pkg_vars.contains(leaf)
                    // A module-local declaration that SHADOWS the wildcard
                    // import (§26.3) wins: the runtime must not redirect the
                    // shadowing bare name to the package var.
                    && !self.module.wildcard_shadowed.contains(leaf)
                {
                    if let Some(qual) = self.contested_pkg_var_in_scope(leaf) {
                        return std::borrow::Cow::Owned(qual);
                    }
                }
            }
        }
        if let Some(cached) = hier.cached_resolved_name.get() {
            return std::borrow::Cow::Borrowed(cached.as_str());
        }
        let owned = self.resolve_hier_name_slow(hier);
        // The slow path memoizes every cacheable shape: borrow that copy.
        if let Some(cached) = hier.cached_resolved_name.get() {
            return std::borrow::Cow::Borrowed(cached.as_str());
        }
        std::borrow::Cow::Owned(owned)
    }

    /// §26.3: the storage of a contested package variable `leaf` (see
    /// `split_contested_package_vars`) referenced bare OUTSIDE a package
    /// subroutine (those resolve in their own package before reaching here):
    /// in a method of a package class that class's package's; in a module /
    /// interface / program the package the design unit imports it from —
    /// unless the scope declares the name itself. `None` keeps the plain
    /// resolution.
    #[cold]
    #[inline(never)]
    pub(super) fn contested_pkg_var_in_scope(&self, leaf: &str) -> Option<String> {
        let qual_in = |pkg: &str| -> Option<String> {
            let q = format!("{}::{}", pkg, leaf);
            self.signal_name_to_id.contains_key(q.as_str()).then_some(q)
        };
        if let Some(Some(ctx)) = self.class_context_stack.last() {
            if let Some(pkg) = self.module.class_decl_pkg.get(ctx.as_str()) {
                return qual_in(pkg);
            }
        }
        self.scope_import_pkg(leaf, &|pkg| {
            self.signal_name_to_id
                .contains_key(format!("{}::{}", pkg, leaf).as_str())
        })
        .map(|pkg| format!("{}::{}", pkg, leaf))
    }

    /// §26.3: the package the running design unit (module / interface /
    /// program instance) imports `leaf` from, among the packages for which
    /// `has(pkg)` holds — an explicit `import P::leaf` first, else a unique
    /// wildcard import. `None` when the scope declares `leaf` itself or no
    /// single package supplies it.
    #[inline(never)]
    pub(super) fn scope_import_pkg(
        &self,
        leaf: &str,
        has: &dyn Fn(&str) -> bool,
    ) -> Option<String> {
        if self.module.def_pkg_imports.is_empty() {
            return None;
        }
        // The running design unit: the instance scope of the process.
        let scope: Option<String> = match self.activation_scope.borrow().as_deref() {
            Some(s) => Some(s.to_string()),
            None => self.name_resolve_hint.borrow().clone(),
        };
        let scope = scope.unwrap_or_default();
        let def: String = if scope.is_empty() {
            if self.module.wildcard_shadowed.contains(leaf)
                || self.module.foreign_displaced.contains(leaf)
            {
                return None;
            }
            self.module.name.clone()
        } else {
            let mut cur: &str = scope.as_str();
            loop {
                let local = format!("{}.{}", cur, leaf);
                if self.signal_name_to_id.contains_key(local.as_str())
                    || self.sig_contains_key(&local)
                {
                    return None;
                }
                if let Some(inst) = self.instance_by_path(cur) {
                    break inst.def_name.to_string();
                }
                match cur.rsplit_once('.') {
                    Some((p, _)) => cur = p,
                    None => return None,
                }
            }
        };
        let imports = self.module.def_pkg_imports.get(&def)?;
        if let Some((pkg, _)) = imports
            .iter()
            .find(|(_, item)| item.as_deref() == Some(leaf))
        {
            return has(pkg).then(|| pkg.clone());
        }
        let mut hit: Option<&String> = None;
        for (pkg, item) in imports {
            if item.is_some() || !has(pkg) {
                continue;
            }
            if hit.is_some_and(|h| h != pkg) {
                return None; // §26.3: imported from two packages
            }
            hit = Some(pkg);
        }
        hit.cloned()
    }

    /// The name of the class collection that a path ending in one of
    /// `clashing_class_colls` selects: the class's store for `C::q` (§8.23),
    /// the path itself for `obj.q` (§8.4), which the object resolves. The
    /// scope search would reduce either to the variable `q` outside the class.
    #[cold]
    #[inline(never)]
    fn clashing_member_path(&self, hier: &HierarchicalIdentifier) -> Option<String> {
        let (leaf, heads) = hier.path.split_last()?;
        let member = leaf.name.name.as_str();
        if !self.clashing_class_colls.contains(member)
            || hier.path.iter().any(|s| !s.selects.is_empty())
        {
            return None;
        }
        let head = heads[0].name.name.as_str();
        if heads.len() == 1
            && self.module.classes.contains_key(head)
            && (leaf.scoped || !self.enclosing_class_property_shadows(head))
        {
            return self
                .member_is_static_coll(head, member)
                .then(|| self.spec_static_coll_key_in_class(member, head));
        }
        let segs: Vec<String> = heads.iter().map(|s| s.name.name.clone()).collect();
        if heads.len() == 1 {
            self.class_of_var(head)?;
        } else {
            self.declared_class_of_dotted_prefix(&segs)?;
        }
        Some(format!("{}.{}", segs.join("."), member))
    }

    pub(super) fn resolve_hier_name_slow(&self, hier: &HierarchicalIdentifier) -> String {
        // Not memoized: the class can depend on the scope and the active
        // specialization.
        if hier.path.len() > 1
            && !self.clashing_class_colls.is_empty()
            && let Some(name) = self.clashing_member_path(hier)
        {
            return name;
        }
        // Per-process local dynamic arrays: resolve the bare name through the
        // current process's per-frame rename map and BYPASS the AST-node cache.
        // The cache is shared across concurrent processes (they share AST
        // nodes), so it must not memoize a name that differs per invocation.
        // Single-segment only — `obj.arr`/`a.b.c` are never local-dyn.
        if hier.path.len() == 1 && hier.path[0].selects.is_empty() {
            if let Some(uq) = self.dyn_name_lookup(&hier.path[0].name.name) {
                return uq.to_string();
            }
        }
        // §26.3: a free name inside a package subroutine names THAT package's
        // declaration. Package-scope declarations are hoisted into the shared
        // tables under their bare name as well as `<pkg>::<name>`, and the bare
        // key is last-writer-wins across packages — so `p1::next_step`'s body
        // read p2's `step`. Redirect to the running package's own entry. Only
        // names more than one package declares are ambiguous (the set is empty
        // otherwise), a local of that name still wins, and the result is
        // deliberately NOT memoized: it depends on the call frame, not the node.
        if !self.pkg_ambiguous_names.is_empty() && hier.path.len() == 1 {
            let leaf = hier.path[0].name.name.as_str();
            if self.pkg_ambiguous_names.contains(leaf)
                && !self
                    .local_stack
                    .last()
                    .is_some_and(|l| l.contains_key(leaf))
            {
                if let Some(Some(pkg)) = self.pkg_scope_stack.last() {
                    let qual = format!("{}::{}", pkg, leaf);
                    if self.signal_name_to_id.contains_key(qual.as_str()) {
                        return qual;
                    }
                } else if !self.contested_pkg_vars.is_empty()
                    && self.contested_pkg_vars.contains(leaf)
                    // A module-local declaration that SHADOWS the wildcard
                    // import (§26.3) wins: the runtime must not redirect the
                    // shadowing bare name to the package var.
                    && !self.module.wildcard_shadowed.contains(leaf)
                {
                    if let Some(qual) = self.contested_pkg_var_in_scope(leaf) {
                        return qual;
                    }
                }
            }
        }
        // §23.6, §25.9: a member through a virtual-interface variable named
        // hierarchically (`hb.v.d`) names the instance the variable is bound
        // to now, so it is not memoized on the node.
        if hier.path.len() >= 3
            && let Some(name) = self.hier_vif_member_name(hier)
        {
            return name;
        }
        // §23.8: a name in a method of a class declared inside a (non-top)
        // module resolves in the instance the method runs for (the resolve
        // hint). Every instance shares the class body's AST nodes, so the
        // per-node cache below would pin the first instance's variable.
        if self.any_modclass()
            && hier.root.is_none()
            && hier.path[0].name.name != "$root"
            && !hier.path[0].name.name.contains("::")
            // #2852: the `::` test above only sees the single-segment spelling
            // `p::W`; the parser's two-segment form (`path = [p, W]`) slipped
            // through, so inside a class method a qualified package read with a
            // class-static homonym (`p::W[1]` beside `static … W`) took the
            // class-scope lift and returned the CLASS member. A qualified name
            // with registered package geometry belongs to the package arm below.
            && !(hier.path.len() >= 2
                && hier.path[0].selects.is_empty()
                && self.module.packages.contains(&hier.path[0].name.name)
                && self
                    .pkg_qual_collection_key(&hier.path[0].name.name, &hier.path[1].name.name)
                    .is_some())
            && self.module_class_method_active()
        {
            return self.resolve_hier_name_uncached(hier);
        }
        // Per-hier cache: first call resolves and memoizes the result on the
        // AST node; every subsequent call on the same node returns in O(1)
        // without HashMap lookups, path-join allocation, or hint bookkeeping.
        // This is the dominant win for tight loops like `ram0.mem[i][7:0] = 0`
        // where the same hier objects are re-visited thousands of times.
        // The hint side-effect is deliberately skipped on the cached path:
        // hints only steer the suffix-scan fallback for ambiguous
        // unqualified names, and a resolved (cached) name no longer needs
        // that guidance.
        if let Some(cached) = hier.cached_resolved_name.get() {
            return cached.clone();
        }
        // A parent-rooted ident (an EXPRESSION port actual substituted into a
        // child body — see core's mark_actual_rooted): its name is already the
        // absolute flattened parent name, and the executing child block's
        // scope hint must NOT redirect it to a same-named child signal.
        if hier.root.is_some() {
            let raw = hier
                .path
                .iter()
                .map(|s| s.name.name.as_str())
                .collect::<Vec<_>>()
                .join(".");
            if self.signal_name_to_id.contains_key(raw.as_str())
                || self.sig_contains_key(raw.as_str())
                || self.has_array_entry(raw.as_str())
                || self.has_array_2d_or_nd(raw.as_str())
                || self.has_dynamic_array(raw.as_str())
                || self.has_assoc_entry(raw.as_str())
                || self.module.struct_members.contains_key(raw.as_str())
                // §7.2.1: a member of a packed structure is a part of its
                // variable, not a signal.
                || hier.path.len() > 1 && self.packed_leaf_of_hier(&raw).is_some()
            {
                let _ = hier.cached_resolved_name.set(raw.clone());
                return raw;
            }
            // Not a table name (parameter, iterator var, …) — fall through to
            // the normal resolution below.
        }
        // §23.6: `$root.` names the root scope and contributes nothing to
        // the flat key — strip it so `$root.tb.x` resolves exactly like the
        // absolute `tb.x` (the top-prefix strip finishes the job). Joining it
        // verbatim matched nothing: reads were 32-bit zeros, writes vanished.
        if hier.path.len() > 1 && hier.path[0].name.name == "$root" {
            let stripped: String = {
                let mut out = String::new();
                for (i, seg) in hier.path[1..].iter().enumerate() {
                    if i > 0 {
                        out.push('.');
                    }
                    out.push_str(seg.name.name.as_str());
                    // Constant segment selects are part of the flat key
                    // (`$root.tb.u_a.gl[1].x` names a for-generate scope).
                    for sel in &seg.selects {
                        if let Some(ix) = Self::try_const_u64(sel) {
                            use std::fmt::Write as _;
                            let _ = write!(out, "[{}]", ix);
                        }
                    }
                }
                out
            };
            // Do NOT memoize through the shared-node cache here — go through
            // the generic top-prefix logic below on a rebuilt name instead.
            if let Some(rest) = stripped.strip_prefix(&format!("{}.", self.module.name)) {
                // §7.2.1: a member of a packed struct of the design is a bit
                // slice of its variable, never a signal of its own.
                if self.signal_name_to_id.contains_key(rest)
                    || self.sig_contains_key(rest)
                    || self.unit_scope_decl_exists(rest)
                    || self.packed_leaf_of_hier(rest).is_some()
                {
                    let _ = hier.cached_resolved_name.set(rest.to_string());
                    return rest.to_string();
                }
            }
            let _ = hier.cached_resolved_name.set(stripped.clone());
            return stripped;
        }
        // §26.3: a PACKAGE-scoped reference (`P::s`, `P::s.x`) resolves to the
        // package variable's BARE storage name — the package prefix carries no
        // hierarchy at runtime. Without this, `P::s.x` searched for a signal
        // "P.s.x" and read x while the bare "s.x" member path worked. Only a
        // registered package name is stripped, and never when a same-named
        // SIGNAL exists (an instance path must win).
        if hier.path.len() >= 2
            && hier.path[0].selects.is_empty()
            && self.module.packages.contains(&hier.path[0].name.name)
            && !self
                .signal_name_to_id
                .contains_key(hier.path[0].name.name.as_str())
            && !self.sig_contains_key(&hier.path[0].name.name)
        {
            // §26.3: a contested package variable has its own storage.
            let mut qual = self.pkg_var_storage(&hier.path[0].name.name, &hier.path[1].name.name);
            // §6.20.2/§26.3 (issue #425): an UNPACKED-ARRAY package
            // localparam keeps its QUALIFIED registration only — the
            // `pkg::LIM` shape key plus per-element signals `pkg::LIM[i]` —
            // because a bare hoist would leak the name past the import
            // machinery (§26.2.2) and collide with a module's own
            // same-named array. Stripping the package prefix here resolved
            // `pkg::LIM[3]` to a bare `LIM` that exists nowhere, so the
            // element select fell through to a bit-select of a phantom
            // scalar and read 0 at run time (the const paths were already
            // fixed). Keep the qualified spelling when it names a
            // collection; package VARIABLES still hoist bare as before.
            if qual.is_none() {
                qual =
                    self.pkg_qual_collection_key(&hier.path[0].name.name, &hier.path[1].name.name);
            }
            let stripped: String = qual
                .as_deref()
                .into_iter()
                .chain(
                    hier.path[1 + qual.is_some() as usize..]
                        .iter()
                        .map(|s| s.name.name.as_str()),
                )
                .collect::<Vec<_>>()
                .join(".");
            let _ = hier.cached_resolved_name.set(stripped.clone());
            return stripped;
        }
        // §3.12.1: `$unit::x` is carried as the reserved name "$unit::x", which
        // only EXISTS where a local declaration shadows the compilation-unit
        // variable. Unshadowed, the $unit variable lives under its plain name,
        // so drop the qualifier — going through the generic resolver instead
        // would let the suffix scan bind the reference to some *other*
        // module's shadow copy.
        if let Some(bare) = hier
            .path
            .first()
            .and_then(|s| crate::sv_parser::strip_unit_scope_name(&s.name.name))
        {
            if !self.unit_scope_decl_exists(&hier.path[0].name.name) {
                // The unit's own storage, by its plain name: a scope search
                // would bind a generate block's declaration of the same name.
                if hier.path.len() == 1 && self.unit_scope_decl_exists(bare) {
                    let _ = hier.cached_resolved_name.set(bare.to_string());
                    return bare.to_string();
                }
                let mut stripped = hier.clone();
                stripped.path[0].name.name = bare.to_string();
                // §3.12.1: the unit's storage has this flat name; a scope
                // hint must not find a module's declaration of the name.
                if self.unit_scope_decl_exists(bare) {
                    stripped.root = Some(crate::ast::expr::HierRoot::Root);
                }
                stripped.cached_signal_id = crate::ast::cache::SignalCache::new(None);
                stripped.cached_resolved_name = crate::ast::cache::NameCache::new();
                let resolved = self.resolve_hier_name_uncached(&stripped);
                let _ = hier.cached_resolved_name.set(resolved.clone());
                return resolved;
            }
        }
        let resolved = self.resolve_hier_name_uncached(hier);
        // OnceCell::set returns Err if already set (race) — ignore; value
        // would be identical anyway.
        let _ = hier.cached_resolved_name.set(resolved.clone());
        resolved
    }

    /// Whether the reserved `$unit::<name>` storage really exists here — i.e.
    /// this scope shadows the compilation-unit declaration, so the qualified
    /// reference has its own object. An unpacked array / queue / assoc array
    /// lives in its own table rather than in `signals`, so all of them have to
    /// be consulted: missing one made `$unit::arr[i]` fall back to the bare
    /// name and read the module's own array.
    pub(super) fn unit_scope_decl_exists(&self, name: &str) -> bool {
        self.signal_name_to_id.contains_key(name)
            || self.sig_contains_key(name)
            || self.has_array_entry(name)
            || self.has_array_2d_or_nd(name)
            || self.has_dynamic_array(name)
            || self.has_assoc_entry(name)
            || self.module.struct_members.contains_key(name)
    }

    /// §23.9: does the scope of the running process declare `raw`, stored as
    /// `key`? A variable without a cell of its own (an array, a queue, an
    /// unpacked structure) is hidden by a formal or a local of that name,
    /// whose frame holds its parts.
    fn scope_declares(&self, key: &str, raw: &str) -> bool {
        self.signal_name_to_id.contains_key(key)
            || self.unit_scope_decl_exists(key)
                && (self.modclass_depth.get() > 0
                    || !self.local_stack.last().is_some_and(|frame| {
                        frame.keys().any(|k| {
                            k.strip_prefix(raw)
                                .is_some_and(|rest| rest.is_empty() || rest.starts_with(['.', '[']))
                        })
                    }))
    }

    #[inline]
    pub(super) fn instance_by_path(&self, path: &str) -> Option<&crate::elaborate::ElabInstance> {
        self.instance_index_by_path(path)
            .map(|idx| &self.module.instances[idx])
    }

    /// The index in `module.instances` of the first instance whose path is
    /// `path`, as a scan in declaration order finds it: `instance_path_order`
    /// is sorted by path and then by index, so the first entry not below
    /// `path` is that instance.
    #[inline]
    pub(super) fn instance_index_by_path(&self, path: &str) -> Option<usize> {
        let order = &self.instance_path_order;
        let pos = order.partition_point(|&idx| self.module.instances[idx].path.as_str() < path);
        order
            .get(pos)
            .copied()
            .filter(|&idx| self.module.instances[idx].path == path)
    }

    /// §25.5: a modport-qualified hierarchical reference (`inst.mp.var`)
    /// names the instance's own variable — the modport view only restricts
    /// directions. Drop a path segment that names a modport of the interface
    /// instance the preceding prefix resolves to, so the name lands on the
    /// real variable instead of a phantom `inst.mp.var` copy that only the
    /// writing path ever populated. `None` when no segment is dropped.
    pub(super) fn strip_modport_segments(&self, raw: &str) -> Option<String> {
        // Only an inner segment can be a modport; most names have none, and
        // they leave here without allocating.
        let n = raw.split('.').count();
        if n < 3
            || !raw
                .split('.')
                .skip(1)
                .take(n - 2)
                .any(|seg| self.modport_names.contains(seg))
        {
            return None;
        }
        let mut segs: Vec<&str> = raw.split('.').collect();
        let mut changed = false;
        let mut i = 1;
        while i + 1 < segs.len() {
            let prefix = segs[..i].join(".");
            let is_modport = self.instance_by_path(&prefix).is_some_and(|inst| {
                self.module
                    .modport_member_dirs
                    .contains_key(&(inst.def_name.to_string(), segs[i].to_string()))
            });
            if is_modport {
                segs.remove(i);
                changed = true;
            } else {
                i += 1;
            }
        }
        changed.then(|| segs.join("."))
    }

    /// §23.9: `scope` and its enclosing generate blocks, ending at the nearest
    /// enclosing instance, or at the outermost block of the top module.
    pub(super) fn scopes_to_instance<'s>(&self, scope: &'s str) -> impl Iterator<Item = &'s str> {
        let mut next = Some(scope);
        std::iter::from_fn(move || {
            let s = next?;
            next = match self.instance_by_path(s) {
                Some(_) => None,
                None => s.rsplit_once('.').map(|(outer, _)| outer),
            };
            Some(s)
        })
    }

    pub(super) fn resolve_hier_name_uncached(&self, hier: &HierarchicalIdentifier) -> String {
        // §23.9 / §13.5 (#534): an unpacked-array FORMAL of the running
        // method is bound under its bare name (with a frame marker); it
        // shadows a same-named class array constant or module array, so the
        // class-scope lift below must not take the name.
        if hier.root.is_none()
            && hier.path.len() == 1
            && let Some(frame) = self.local_stack.last()
            && frame.contains_key(&format!("\u{1}array_formal:{}", hier.path[0].name.name))
        {
            return hier.path[0].name.name.clone();
        }
        // §25.3 / §23.8: a hierarchical reference through an interface port
        // names its connected instance, before ordinary suffix fallbacks.
        if !self.module.interface_port_aliases.is_empty() {
            let mut raw = String::new();
            for (i, seg) in hier.path.iter().enumerate() {
                if seg.name.name == "$root" && i == 0 {
                    continue;
                }
                if !raw.is_empty() {
                    raw.push('.');
                }
                raw.push_str(&seg.name.name);
                if i + 1 < hier.path.len() {
                    for select in &seg.selects {
                        if let Some(index) = Self::try_const_u64(select) {
                            use std::fmt::Write as _;
                            let _ = write!(raw, "[{index}]");
                        }
                    }
                }
            }
            let resolve = |name: &str| -> Option<String> {
                if let Some(cached) = self.interface_resolve_cache.borrow().get(name) {
                    return cached.clone();
                }
                let bound = xezim_core::elaborate::interface_ports::resolve(
                    name,
                    &self.module.interface_port_aliases,
                    &self.module.name,
                );
                // An enclosing hint can itself end in a port name. Rebasing
                // a relative name headed by that same port would duplicate
                // it (actual.port.member). Only accept a binding that names
                // declared storage or a subroutine; otherwise ordinary scope
                // lookup must continue (§23.8).
                let known = bound != name
                    && (self.signal_name_to_id.contains_key(bound.as_ref())
                        || self.sig_contains_key(bound.as_ref())
                        || self.module.parameters.contains_key(bound.as_ref())
                        || self.has_array_entry(bound.as_ref())
                        || self.has_array_2d_or_nd(bound.as_ref())
                        || self.has_dynamic_array(bound.as_ref())
                        || self.has_assoc_entry(bound.as_ref())
                        || self.module.struct_members.contains_key(bound.as_ref())
                        || self.module.functions.contains_key(bound.as_ref())
                        || self.module.tasks.contains_key(bound.as_ref())
                        || self.instance_by_path(bound.as_ref()).is_some());
                let res = known.then(|| bound.into_owned());
                self.interface_resolve_cache
                    .borrow_mut()
                    .insert(name.to_string(), res.clone());
                res
            };
            if let Some(bound) = resolve(&raw) {
                return bound;
            }
            // A rewritten absolute name such as `p.pv` already names its
            // declaration. Prefixing the hint `p` again could turn it into
            // `p.p.pv`, where `p.p` happens to be an interface-port alias.
            let declared = raw.contains('.')
                && (self.signal_name_to_id.contains_key(raw.as_str())
                    || self.sig_contains_key(&raw)
                    || self.has_array_entry(&raw)
                    || self.has_array_2d_or_nd(&raw)
                    || self.has_dynamic_array(&raw)
                    || self.has_queue_var(&raw)
                    || self.has_assoc_entry(&raw)
                    || self.module.struct_members.contains_key(&raw)
                    || self.module.functions.contains_key(&raw)
                    || self.module.tasks.contains_key(&raw));
            if !declared
                && hier.root.is_none()
                && let Some(qualified) = self.hint_scoped(&raw)
                && let Some(bound) = resolve(&qualified)
            {
                return bound;
            }
        }
        let common_prefix_len = |a: &str, b: &str| -> usize {
            let mut n = 0usize;
            for (sa, sb) in a.split('.').zip(b.split('.')) {
                if sa == sb {
                    n += 1;
                } else {
                    break;
                }
            }
            n
        };
        fn parent_of(s: &str) -> &str {
            s.rsplit_once('.').map(|(p, _)| p).unwrap_or("")
        }
        let raw = hier
            .path
            .iter()
            .map(|s| s.name.name.as_str())
            .collect::<Vec<_>>()
            .join(".");
        // §25.5: a modport-qualified reference names the instance's own
        // variable; strip modport segments before any lookup.
        let raw = if self.modport_names.is_empty() {
            raw
        } else {
            self.strip_modport_segments(&raw).unwrap_or(raw)
        };
        // §23.6: a declared aggregate head is already bound. Its missing
        // leaf may use the aggregate fallback, but must not be searched for
        // beneath an unrelated hinted or generated scope.
        let declared_aggregate_head = hier.path.len() >= 2
            && self.module.var_decl_types.get(&hier.path[0].name.name).is_some_and(|dt| {
                matches!(super::elaborate::resolve_typedef_chain(dt, &self.module.typedef_types),
                    DataType::Struct(_))
            });
        // §8/§23.9: in a method of a class declared inside a module, a
        // dotted name headed by an item of the object's instance (an
        // unpacked struct, an interface or module instance) is that
        // instance's.
        if hier.path.len() >= 2 && self.modclass_depth.get() > 0 {
            let inst = self.activation_scope.borrow().clone();
            if let Some(inst) = inst.filter(|i| !i.is_empty()) {
                let head = format!("{}.{}", inst, hier.path[0].name.name);
                let full = format!("{}.{}", inst, raw);
                if self.signal_name_to_id.contains_key(full.as_str())
                    || self.sig_contains_key(&full)
                    || self.module.struct_members.contains_key(&head)
                    || self.instance_by_path(&head).is_some()
                    || self.signal_name_to_id.contains_key(head.as_str())
                    || self.module.var_decl_types.contains_key(&head)
                {
                    return full;
                }
            }
        }
        // `a.b.c` where `a.b` carries a bit layout (a nested packed struct, or
        // an untagged union whose members share one storage): the dotted name
        // IS the leaf. Without this the suffix-scan fallback below collapses it
        // to the last segment (`c`) and writes a stray module-scope signal.
        if hier.path.len() >= 2 && self.packed_leaf_of_hier(&raw).is_some() {
            return raw;
        }
        // `p.a` where `p` is an unpacked STRUCT variable: the dotted name is a
        // member access, not a hierarchical instance path. The suffix scan below
        // would collapse it to the last segment, so `p.a = 5` silently wrote an
        // unrelated module-scope signal that happened to be called `a`.
        if hier.path.len() >= 2
            && self
                .module
                .struct_members
                .contains_key(&hier.path[0].name.name)
        {
            return raw;
        }
        // LRM §25.9: if the leading segment names a virtual-interface
        // alias — a formal arg in the current task call frame, or a
        // plain `virtual <iface>` variable (`vif = bus;`) — rewrite the
        // path to use the bound interface instance name. Has to fire
        // before the class-property dispatch below so a task formal
        // `vif` doesn't get shadowed by a same-named class prop.
        if hier.path.len() >= 2 {
            let first = hier.path[0].name.name.as_str();
            if let Some(bound) = self.iface_alias_for(first) {
                let rest = hier
                    .path
                    .iter()
                    .skip(1)
                    .map(|s| s.name.name.as_str())
                    .collect::<Vec<_>>()
                    .join(".");
                return format!("{}.{}", bound, rest);
            }
            if let Some(name) = self.hier_vif_member_name(hier) {
                return name;
            }
        }
        // LRM §25.8 virtual-interface late-dispatch. When the inner
        // segment of `<vif>.<member>...` is a class property declared
        // `virtual <iface_t>`, replace it with the bound interface
        // instance name. Two recognised shapes:
        //   `vif.member`           → this_stack's class.virtual_iface[vif]
        //   `obj.vif.member`       → obj's class.virtual_iface[vif]
        if hier.path.len() >= 2 {
            let segs: Vec<&str> = hier.path.iter().map(|s| s.name.name.as_str()).collect();
            // Form 1: bare `vif.member.…` — `vif` looked up against
            // the current `this` instance.
            if let Some(Some(this_h)) = self.this_stack.last() {
                let cls_name = if let Some(Some(inst)) = self.heap.get(*this_h) {
                    Some(inst.class_name.to_string())
                } else {
                    None
                };
                if let Some(cn) = cls_name {
                    let cls_has_vif = self.class_vif_decl(&cn, segs[0]).is_some();
                    if cls_has_vif {
                        if let Some((bound, _mp)) = self
                            .virtual_iface_bindings
                            .get(&(*this_h, segs[0].to_string()))
                        {
                            let rest = segs[1..].join(".");
                            return format!("{}.{}", bound, rest);
                        }
                    }
                }
            }
            // Form 2: `obj.vif.member.…` — `obj` is a local class
            // handle whose class has `vif` as virtual-iface.
            if hier.path.len() >= 3 {
                let obj_name = segs[0];
                let obj_handle_v = if let Some(locals) = self.local_stack.last() {
                    locals.get(obj_name).cloned()
                } else {
                    None
                }
                .or_else(|| self.get_signal_value_by_name(obj_name));
                if let Some(v) = obj_handle_v {
                    let handle = v.to_u64().unwrap_or(0) as usize;
                    if handle != 0 && handle < self.heap.len() {
                        if let Some(Some(inst)) = self.heap.get(handle) {
                            let cn = inst.class_name.to_string();
                            let cls_has_vif = self.class_vif_decl(&cn, segs[1]).is_some();
                            if cls_has_vif {
                                if let Some((bound, _mp)) = self
                                    .virtual_iface_bindings
                                    .get(&(handle, segs[1].to_string()))
                                {
                                    let rest = segs[2..].join(".");
                                    return format!("{}.{}", bound, rest);
                                }
                            }
                        }
                    }
                }
            }
        }
        // Scope-qualified shadowing for SINGLE-SEGMENT bare names — LRM
        // §22.4 / §23.6: a local declaration in the enclosing scope
        // shadows a same-named member brought in via wildcard package
        // import. If `hint.name` resolves, prefer it over the global
        // bare name. Without this, two modules' anon-enum members
        // (e.g. cv32e40p_alu_div::FINISH=2 vs
        // cv32e40p_pkg::mult_state_e::FINISH=4) share one global slot;
        // whichever was registered last wins and the divider's FSM
        // truncates State_SN into a 2-bit register, losing FINISH.
        // §23.6 ordering: the current activation's own scope wins first
        // — the scope-qualified key for a scoped process, the bare
        // key for a top-scope process (its own module declares the name).
        // The resolve hint guides only names that scope does NOT declare:
        // the hint is routinely set by an unrelated hierarchical reference
        // earlier in the same block (a u_child.x = 1 write right before a
        // loop), and letting it win over the current scope's own
        // declaration resolves a simple name DOWNWARD into the instance
        // — illegal per §23.6 — which the per-hier cache then
        // froze, silently retargeting the parent's NBAs into the child.
        // §26.3: a bare name inside a method of a class declared in a
        // package resolves to that package's own parameter or package
        // variable, even without the running module importing it. The
        // class's declaring package scope is searched before the module or
        // instance activation scope, so it fires here — before the
        // `activation_scope` own-module lookup below — but after the
        // class-member check (a class property beats the package name;
        // class properties resolve on their own path before this resolver).
        // (The contested-variable case is handled earlier via
        // `contested_pkg_var_in_scope`.)
        if hier.path.len() == 1 && !raw.contains('.') {
            let pkg: Option<String> = self
                .class_context_stack
                .last()
                .and_then(|c| c.as_ref())
                .and_then(|ctx| self.module.class_decl_pkg.get(ctx.as_str()))
                .map(|s| s.as_str())
                // §26.3: a bare name inside a package FUNCTION/task body
                // (no class) names that package's own parameter or variable
                // too — `p2::helper` returning `Q` reads `p2::Q`.
                .or_else(|| {
                    self.pkg_scope_stack.last().and_then(|p| p.as_ref()).map(|p| p.as_str())
                })
                .map(ToOwned::to_owned);
            if let Some(pkg) = pkg {
                let qual = format!("{}::{}", pkg, raw);
                if self.module.parameters.get(&qual).is_some()
                    || self.signal_name_to_id.contains_key(qual.as_str())
                {
                    return qual;
                }
                // §26.3: `raw` may be IMPORTED into the class's declaring
                // package (`import gp::*;` inside `p`, class method reading
                // bare `raw`). The package declares no `p::raw`; resolve
                // through `p`'s imports to the exporting package's own name.
                if let Some(imports) = self.module.def_pkg_imports.get(&pkg) {
                    let mut wildcard: Option<String> = None;
                    for (src, item) in imports {
                        match item.as_deref() {
                            Some(leaf) if leaf == raw => {
                                let q = format!("{}::{}", src, raw);
                                if self.module.parameters.get(&q).is_some()
                                    || self.signal_name_to_id.contains_key(q.as_str())
                                {
                                    return q;
                                }
                            }
                            None if self.module.parameters.get(&format!("{}::{}", src, raw)).is_some()
                                || self.signal_name_to_id.contains_key(&format!("{}::{}", src, raw))
                            => {
                                // §26.3: refuse to guess when two wildcard
                                // imports could both supply it; fall through to
                                // ordinary resolution instead.
                                if wildcard.is_some() {
                                    wildcard = None;
                                    break;
                                }
                                wildcard = Some(src.clone());
                            }
                            _ => {}
                        }
                    }
                    if let Some(src) = wildcard {
                        return format!("{}::{}", src, raw);
                    }
                }
            }
        }
        if !raw.contains('.') {
            // Mirrors the bytecode compiler's lookup_signal_id scope-first
            // order, gated on `activation_scope`: the own-scope lookup uses
            // the ACTIVATION's scope (never the ratcheted hint, never a stale
            // current_pid), and compile-time evals — which leave
            // activation_scope None and deliberately install the correct
            // scope through the resolve hint — keep their hint-first
            // order.
            let activation = self.activation_scope.borrow();
            match activation.as_deref() {
                // Top-scope activation: its own module's names are the
                // bare keys.
                Some("") => {
                    if self.signal_name_to_id.contains_key(raw.as_str())
                        || self.scope_declares(&raw, &raw)
                    {
                        return raw;
                    }
                }
                // Instance-scoped activation: the scope-qualified key.
                // When the scope does not declare the name, fall through
                // — the bare key may be another module's hoisted
                // name or a shared enum-member slot, and the hint (the
                // own scope at activation entry) plus the pre-existing
                // fallbacks own that decision.
                Some(scope) => {
                    let scoped = format!("{}.{}", scope, raw);
                    if self.signal_name_to_id.contains_key(scoped.as_str()) {
                        return scoped;
                    }
                    // §23.9: the scope's own unpacked array / queue / assoc
                    // array (kept out of the signal table) shadows a
                    // same-named one of the top module.
                    if self.scope_declares(&scoped, &raw) {
                        return scoped;
                    }
                    // An input-port net of this instance, left out as
                    // unobserved, would have been found right here.
                    self.signal_name_to_id.check_miss(scoped.as_str());
                    // §23.9: a name a generate block does not declare is the
                    // enclosing scope's, up to the instance or the top. The
                    // hint below may name a scope an earlier hierarchical
                    // reference of this activation entered (`ar[i].a = a`),
                    // and a name never resolves downward into it (§23.6).
                    let mut outermost = scope;
                    for outer in self.scopes_to_instance(scope).skip(1) {
                        let scoped = format!("{}.{}", outer, raw);
                        if self.scope_declares(&scoped, &raw) {
                            return scoped;
                        }
                        outermost = outer;
                    }
                    if self.instance_by_path(outermost).is_none()
                        && self.scope_declares(&raw, &raw)
                    {
                        return raw;
                    }
                }
                // No activation (build/detection eval): hint-first, the
                // order those contexts are built around. A stale
                // current_pid's scope bound `user`'s bare enum member `C`
                // to the sibling shadower's local `int C`, and a
                // testbench's bare `d` to the child formal `u1.d`
                // (self-loop, x forever).
                None => {}
            }
            if let Some(hint) = self.name_resolve_hint.borrow().as_ref() {
                let scoped = format!("{}.{}", hint, raw);
                if self.signal_name_to_id.contains_key(scoped.as_str()) {
                    return scoped;
                }
            }
        } else if !declared_aggregate_head && !self.signal_name_to_id.contains_key(raw.as_str()) {
            // A DOTTED reference from a hinted scope (`core.seq` inside a
            // class method of an object built in `u_w`, or inside a
            // nested block of `u_w`) names a sibling instance's member:
            // try it under the hint and each parent scope (§23.6 upward
            // resolution). Only when the raw name is not itself a signal,
            // so an absolute path keeps winning.
            let hint = self.name_resolve_hint.borrow().clone();
            if let Some(hint) = hint.as_deref() {
                let mut scope = hint;
                loop {
                    let scoped = format!("{}.{}", scope, raw);
                    if self.signal_name_to_id.contains_key(scoped.as_str()) {
                        return scoped;
                    }
                    match scope.rsplit_once('.') {
                        Some((p, _)) => scope = p,
                        None => break,
                    }
                }
            }
        }
        // Exact dotted name match first.
        if self.signal_name_to_id.contains_key(raw.as_str()) {
            return raw;
        }
        // Fast paths to avoid the O(N) suffix scan below. Critical for tight
        // memory-init loops (e.g. c910 testbench wipe).
        //
        // 1) raw is a known array / queue / assoc / dynamic array name.
        // 2) raw starts with the top testbench module's name (e.g. `tb.`),
        //    but arrays/signals are keyed without that prefix. Try stripping
        //    the first segment and re-checking.
        let check_known_or_signal = |name: &str, this: &Self| -> bool {
            this.has_array_entry(name)
                || this.has_array_2d_or_nd(name)
                || this.has_dynamic_array(name)
                // An UNPACKED STRUCT has no container signal — its leaves are
                // the storage — so a hierarchical reference to the struct
                // itself (a bound checker's `host_mod.payload` read via §23.8
                // upward naming, then rendered by %p) found no "signal" and
                // fell through to x. The struct-variable registry knows the
                // container name.
                || this.module.struct_members.contains_key(name)
                // ... and when that registry is empty (submodule-local
                // typedef structs), the declared-type table still knows the
                // container by its scoped name.
                || this.module.var_decl_types.contains_key(name)
        };
        if check_known_or_signal(&raw, self) {
            return raw;
        }
        if let Some((head, rest)) = raw.split_once('.') {
            if (self.module.classes.contains_key(head) || self.class_of_var(head).is_none())
                && !self
                    .local_stack
                    .last()
                    .is_some_and(|f| f.contains_key(head))
                && (self.signal_name_to_id.contains_key(rest)
                    || check_known_or_signal(rest, self)
                    // §23.6: `top.u.s.m` names member `m` of `u.s`.
                    || (head == self.module.name && self.packed_leaf_of_hier(rest).is_some()))
            {
                return rest.to_string();
            }
        }
        let leaf = hier
            .path
            .last()
            .map(|s| s.name.name.clone())
            .unwrap_or_default();
        if leaf.is_empty() {
            return raw;
        }

        // Heuristic fallback for unresolved single-segment names:
        // choose a suffix match guided by the most recent hierarchical hint.
        // Skip the O(N) suffix scan if the "leaf" already contains dots —
        // that means the parser flattened a deep hier path into one segment
        // (testbench probes like `assign x = x_soc.x_cpu_sub_system_axi.....fifo_full`),
        // and no key in signal_name_to_id can end with `.<full_dotted_path>`
        // since the table is keyed by the full path itself, not nested deeper.
        // On c910, this scan over 35.7M signals dominated time-0 settle
        // (575s / 11K probes).
        //
        // §8.5 / §23.9: inside a class method a bare name its class (or an
        // ancestor) declares as a property IS that property. The leaf scan
        // below matched any design signal with that last segment — e.g. the
        // member `h` of an unpacked-struct variable `r` (`r.h`) — so a
        // method's `h = new` constructed nothing and every later `g.h.<m>`
        // read x.
        if hier.path.len() == 1 && hier.path[0].selects.is_empty() {
            if let Some(Some(ctx)) = self.class_context_stack.last() {
                if self.prop_owners(ctx).contains_key(leaf.as_str()) {
                    return raw;
                }
            }
        }
        // A name the running subroutine declares (§13.3, a task's loop variable
        // `i`) is that local, not a design net: no search among the signals,
        // parameters and generate iterations (§27.4) that share it.
        let local = hier.path.len() == 1
            && (self.local_stack.last()).is_some_and(|l| l.contains_key(leaf.as_str()));
        if hier.path.len() == 1 && !local && !leaf.contains('.') {
            // An elided input port with this leaf could have been the match
            // this heuristic picked before the port was left out.
            if !self.module.elided_port_leaves.is_empty()
                && self.module.elided_port_leaves.contains(leaf.as_str())
            {
                names::report_elided_lookup(&leaf);
            }
            // Use leaf-name reverse index — O(1) instead of O(N) scan.
            let candidates: Vec<&str> = self
                .leaf_name_to_ids
                .get(leaf.as_str())
                .map(|ids| ids.iter().filter_map(|&id| self.name_opt(id)).collect())
                .unwrap_or_default();
            self.leaf_name_candidates
                .set(self.leaf_name_candidates.get().saturating_add(candidates.len() as u64));
            if !candidates.is_empty() {
                let hint_owned = self.name_resolve_hint.borrow().clone().unwrap_or_default();
                let mut best: Option<&str> = None;
                let mut best_score: isize = -1;
                for key in candidates {
                    let key_parent = parent_of(key);
                    let score = common_prefix_len(&hint_owned, key_parent) as isize;
                    match best {
                        None => {
                            best = Some(key);
                            best_score = score;
                        }
                        Some(prev) => {
                            let prefer = if score != best_score {
                                score > best_score
                            } else {
                                let kd = key.split('.').count();
                                let pd = prev.split('.').count();
                                kd < pd || (kd == pd && key.len() < prev.len())
                            };
                            if prefer {
                                best = Some(key);
                                best_score = score;
                            }
                        }
                    }
                }
                if let Some(k) = best {
                    return k.to_string();
                }
            }
        }
        // §8.25.1: a 2-segment path `[alias, member]` where the leading
        // segment is a TYPE-DEF specialization alias for a PARAMETERIZED
        // class (`w_t = wrapper#(e_t)`) and the member is a STATIC
        // associative-array collection. Element access (`w_t::map[k]`,
        // `size()`, `foreach`) must read/store under the SAME per-spec key
        // (`wrapper#e_t::map`) that an in-method bare access uses
        // (`spec_static_coll_key`); otherwise the suffix scan below collapses
        // this to bare `map`, so an in-method write (per-spec) is never seen
        // by a module-scope read (bare). Only STATIC COLLECTIONS are
        // intercepted — scalar statics keep their own resolution path.
        if hier.path.len() == 2
            && (hier.path[1].scoped
                || !self.enclosing_class_property_shadows(&hier.path[0].name.name))
        {
            if let Some((base, sig)) = self.resolve_typedef_spec(&hier.path[0].name.name) {
                let member = &hier.path[1].name.name;
                if self.member_is_static_coll(&base, member) {
                    return format!(
                        "{}#{}::{}",
                        base,
                        self.canonicalize_spec_sig(&base, &sig),
                        member
                    );
                }
            }
            // §8.9: a 2-segment path `[Class, member]` where the leading
            // segment is a PLAIN (non-typedef) CLASS name and the member is a
            // STATIC collection whose bare name COLLIDES across classes.
            // Such collisions are stored per DECLARING class
            // (`{DeclClass}::{member}`), so a module-scope read like
            // `A.settings.size()` / `A.settings[k]` must resolve to that
            // per-class key, not collapse to the bare `settings` (which would
            // hit whichever sibling stored under the bare name).
            if hier.path[0].selects.is_empty() {
                let lead = hier.path[0].name.name.clone();
                // The leading segment may be a class-LOCAL through a typedef
                // alias (`this_type` inside a base method — each class
                // declares `typedef base this_type`), so resolve it to the
                // concrete class first; a real class name resolves to itself.
                let cls = self
                    .resolve_typeref_class_name_str(&lead)
                    .filter(|c| self.module.classes.contains_key(c))
                    .unwrap_or(lead.clone());
                if self.module.classes.contains_key(&cls) {
                    let member = &hier.path[1].name.name;
                    if self.member_is_static_coll(&cls, member) {
                        if let Some(key) = self.static_prop_key(&cls, member) {
                            // Per-declaring-class storage (§8.9). A static
                            // collection COLLIDES when two classes declare it;
                            // and a derived class that REDECLARES a static
                            // collection (rather than merely inheriting it) also
                            // gets its OWN cell keyed by the declaring class —
                            // `d::m_q` must not share `b::m_q` when `d` declares
                            // its own `static m_q`. Inherited-only access (the
                            // sole declarer is an ancestor) keeps the bare name,
                            // sharing the ancestor's single cell. NOT the
                            // `#spec` case here — that is
                            // handled by the typedef-alias block above and by
                            // `spec_static_coll_key`, and intercepting it would
                            // split storage for a parameterized subclass
                            // (`simple_seq_lib::typewide` reading a per-spec key
                            // that registration writes under the bare name).
                            if self.static_coll_name_collides(member)
                                || self.class_declares_coll(&cls, member)
                            {
                                return key;
                            }
                        }
                    }
                }
            }
        }

        // Multi-segment suffix fallback: for paths like "uut.picorv32_core.cpu_state",
        // look for keys ending with ".uut.picorv32_core.cpu_state", preferring the one
        // closest (by common-prefix) to the current scope hint.
        // Use leaf_name_to_ids index to narrow candidates to signals whose
        // last `.`-segment matches the leaf — turns the O(N) scan over
        // 35M signals into O(M) where M is the number of signals sharing
        // that leaf name (usually small).
        if hier.path.len() > 1 && !declared_aggregate_head {
            let suffix = format!(".{}", raw);
            let candidates: Vec<&str> = if let Some(ids) = self.leaf_name_to_ids.get(leaf.as_str())
            {
                ids.iter()
                    .filter_map(|&id| self.name_opt(id))
                    .filter(|k: &&str| k.ends_with(&suffix) || *k == raw.as_str())
                    .collect()
            } else {
                Vec::new()
            };
            if !candidates.is_empty() {
                let hint_owned = self.name_resolve_hint.borrow().clone().unwrap_or_default();
                let mut best: Option<&str> = None;
                let mut best_score: isize = -1;
                for key in candidates {
                    let key_parent = parent_of(key);
                    let score = common_prefix_len(&hint_owned, key_parent) as isize;
                    match best {
                        None => {
                            best = Some(key);
                            best_score = score;
                        }
                        Some(prev) => {
                            let prefer = if score != best_score {
                                score > best_score
                            } else {
                                let kd = key.split('.').count();
                                let pd = prev.split('.').count();
                                kd < pd || (kd == pd && key.len() < prev.len())
                            };
                            if prefer {
                                best = Some(key);
                                best_score = score;
                            }
                        }
                    }
                }
                if let Some(k) = best {
                    return k.to_string();
                }
            }
        }

        // IEEE 1800-2023 §23.8 (upward name referencing) / §23.10.1 (a module
        // inserted with `bind` resolves names in the scope of the bind
        // TARGET, i.e. through the target instance's own scope chain): a
        // hierarchical name whose first segment did not resolve as a downward
        // path is searched UPWARD through the enclosing instance scopes.
        // Starting at the executing scope (for a bound monitor: the bound
        // instance, whose parent is the bind target) and walking one segment
        // up at a time, at each ancestor scope P the first segment can match
        //   a) an instance declared in P — the reference resolves under
        //      `P.first`, or
        //   b) the MODULE DEFINITION name of P's own instance (§23.8: the
        //      first name may be "the name of a module", meaning the nearest
        //      enclosing instance of that module) — the reference resolves
        //      under P itself. With P = "" this also covers naming the
        //      top-level module.
        // xezim inlines a bound module as a regular child of the target
        // (§23.11), so this walk is exactly what lets the bound module read
        // the target's — and any enclosing scope's — signals by naming those
        // scopes (e.g. `dut_top.top_secret` from a monitor bound under
        // `dut_top.sub.core`).
        if (hier.path.len() > 1 || raw.contains('.')) && !self.module.instances.is_empty() {
            let Some((first, rest)) = raw.split_once('.') else {
                return raw;
            };
            let exists = |name: &str, this: &Self| -> bool {
                this.signal_name_to_id.contains_key(name) || check_known_or_signal(name, this)
            };
            // Does scope path `p` ("" = top) instantiate a module named `d`?
            // §23.11: bound instances preserve their hosts' source
            // definition names, including names that contain suffixes.
            let def_matches = |p: &str, d: &str, this: &Self| -> bool {
                if p.is_empty() {
                    return this.module.name == d;
                }
                this.instance_by_path(p).is_some_and(|i| i.def_name == d)
            };
            let hint_owned = self.name_resolve_hint.borrow().clone();
            // Walk from the stable executing scope first; the transient
            // resolve hint is a fallback for call sites that only set it.
            // The hint is a RATCHET (every resolution re-points it at the
            // resolved signal's parent), so a block's second upward
            // reference can start the walk from the wrong ancestor — add
            // the edge/comb block's own scope as a last resort so
            // `host.sig <= other_scope.x` still finds the host after the
            // RHS resolution moved the hint.
            let mut starts: Vec<&str> = Vec::new();
            if !self.current_scope.is_empty() {
                starts.push(self.current_scope.as_str());
            }
            if let Some(h) = hint_owned.as_deref() {
                if !h.is_empty() && !starts.contains(&h) {
                    starts.push(h);
                }
            }
            if !self.m_block_scope.is_empty() && !starts.contains(&self.m_block_scope.as_str()) {
                starts.push(self.m_block_scope.as_str());
            }
            if starts.is_empty() {
                starts.push("");
            }
            for &start in &starts {
                let mut p: &str = start;
                loop {
                    // b) `first` names the module DEFINITION of scope `p`.
                    if def_matches(p, first, self) {
                        let full = if p.is_empty() {
                            rest.to_string()
                        } else {
                            format!("{}.{}", p, rest)
                        };
                        if exists(&full, self) {
                            return full;
                        }
                    }
                    // a) `first` names an instance declared in scope `p`.
                    let inst = if p.is_empty() {
                        first.to_string()
                    } else {
                        format!("{}.{}", p, first)
                    };
                    if self.instance_by_path(&inst).is_some() {
                        let full = format!("{}.{}", inst, rest);
                        if exists(&full, self) {
                            return full;
                        }
                    }
                    if p.is_empty() {
                        break;
                    }
                    p = parent_of(p);
                }
            }
        }

        if self.signal_name_to_id.contains_key(leaf.as_str()) {
            return leaf;
        }

        // Last-resort compatibility fallback.
        leaf
    }

    #[inline]
    fn declared_signal_value(&self, id: usize) -> Value {
        let mut v = self.signal_table[id].clone();
        v.is_signed |= self.signal_signed[id];
        v.is_real |= self.signal_real[id];
        v
    }

    /// Resolve in the current instance on every ambiguous leaf read. A
    /// registered spelling also rules out the unpacked-struct fallback.
    #[inline]
    pub(super) fn registered_leaf_read(
        &self,
        hier: &HierarchicalIdentifier,
        leaf: &str,
    ) -> Option<Value> {
        let name = self.resolve_hier_name(hier);
        if name.as_ref() != leaf {
            return None;
        }
        let &id = self.signal_name_to_id.get(leaf)?;
        hier.cached_signal_id.set(Some(id));
        Some(self.declared_signal_value(id))
    }

    /// Fast signal read avoiding String allocation.
    #[inline]
    pub(super) fn fast_signal_read(&self, hier: &HierarchicalIdentifier) -> Value {
        let is_ambiguous_leaf = hier.path.len() == 1 && !hier.path[0].name.name.contains('.');
        if !is_ambiguous_leaf && let Some(id) = hier.cached_signal_id.get() {
            return self.declared_signal_value(id);
        }
        let name = self.resolve_hier_name(hier);
        if let Some(&id) = self.signal_name_to_id.get(name.as_ref()) {
            hier.cached_signal_id.set(Some(id));
            return self.declared_signal_value(id);
        }
        // Fallback
        let mut v = self.sig_get(&*name).cloned().unwrap_or_else(|| {
            if let Some(close) = name.rfind(']')
                && name.as_bytes().get(close + 1) == Some(&b'.')
                && let Some(arr_base) = Self::strip_trailing_index_groups(&name[..=close])
                && !self.module.z_init_signals.contains(arr_base)
                && let Some(oob) =
                    self.unpacked_struct_member_oob_default(arr_base, &name[close + 2..])
            {
                return oob;
            }
            // §7.4.6: an out-of-range element read (`mem[9]` of `mem[0:3]`
            // names no signal) yields x at the ELEMENT width, not a 1-bit
            // x that a store then zero-extends.
            let w = name
                .rfind('[')
                .and_then(|p| self.array_first_id.get(&name[..p]))
                .map(|&(first, _, _)| {
                    if is_packed_id(first) {
                        self.packed.width(first)
                    } else {
                        self.signal_widths.get(first).copied().unwrap_or(1)
                    }
                })
                .unwrap_or(1);
            Value::new(w.max(1))
        });
        if self.signed_signals.contains(&*name) {
            v.is_signed = true;
        }
        v
    }

    fn strip_trailing_index_groups(mut s: &str) -> Option<&str> {
        let mut stripped = false;
        while let Some(rest) = s.strip_suffix(']') {
            let open = rest.rfind('[')?;
            s = &rest[..open];
            stripped = true;
        }
        (stripped && !s.is_empty()).then_some(s)
    }

    /// §7.4.6 Table 7-1: OOB / invalid-index member read on an array of
    /// unpacked structs yields the member type's default value (NOT any
    /// declared struct member initializer).
    pub(super) fn unpacked_struct_member_oob_default(
        &self,
        arr_name: &str,
        member_path: &str,
    ) -> Option<Value> {
        let mut cur_su = self.queue_elem_struct(arr_name)?;
        let mut parts = member_path.split('.').peekable();
        while let Some(seg) = parts.next() {
            let member = cur_su
                .members
                .iter()
                .find(|m| m.declarators.iter().any(|d| d.name.name == seg))?;
            if parts.peek().is_some() {
                cur_su = match self.resolve_dt_ref(&member.data_type) {
                    crate::ast::types::DataType::Struct(su) if Self::spreads_member_wise(su) => {
                        su.clone()
                    }
                    _ => return None,
                };
                continue;
            }
            let resolved_dt = self.resolve_dt_ref(&member.data_type);
            if matches!(resolved_dt, crate::ast::types::DataType::Real { .. }) {
                return Some(Value::from_f64(0.0));
            }
            let w = resolve_type_width(
                &member.data_type,
                Some(&self.module.parameters),
                Some(&self.module.typedefs),
            )
            .max(1);
            let mut v = if super::elaborate::is_type_two_state_resolved(
                &member.data_type,
                &self.module.typedef_types,
            ) {
                Value::zero(w)
            } else {
                Value::new(w)
            };
            v.is_signed = super::elaborate::is_type_signed_resolved(
                &member.data_type,
                &self.module.typedef_types,
            );
            return Some(v);
        }
        None
    }

    #[inline(always)]
    pub(super) fn vector_ref_bits(&self, src: VectorRef, width: u8) -> (u64, u64) {
        let value = &self.signal_table[src.sig_id as usize];
        value.slice_bits_swar(src.lo as usize, width as usize)
    }

    #[inline(always)]
    pub(super) fn vector_gate_eval(&self, op: &VectorGate) -> (VectorRef, u8, u64, u64) {
        let (dst, width, mut val, xz) = match *op {
            VectorGate::Buf {
                dst,
                src,
                width,
                invert,
            } => {
                let (sv, sx) = self.vector_ref_bits(src, width);
                let mask = if width == 64 {
                    u64::MAX
                } else {
                    (1u64 << width) - 1
                };
                if invert {
                    (dst, width, (!sv) & !sx & mask, sx & mask)
                } else {
                    (dst, width, sv & mask, sx & mask)
                }
            }
            VectorGate::Bin {
                dst,
                a,
                b,
                width,
                op,
                invert,
            } => {
                let (av, ax) = self.vector_ref_bits(a, width);
                let (bv, bx) = self.vector_ref_bits(b, width);
                let mask = if width == 64 {
                    u64::MAX
                } else {
                    (1u64 << width) - 1
                };
                let (rv, rx) = match op {
                    GateBin::And => {
                        let one = (av & !ax) & (bv & !bx);
                        let zero = (!av & !ax) | (!bv & !bx);
                        (one & mask, (!(one | zero)) & mask)
                    }
                    GateBin::Or => {
                        let one = (av & !ax) | (bv & !bx);
                        let zero = (!av & !ax) & (!bv & !bx);
                        (one & mask, (!(one | zero)) & mask)
                    }
                    GateBin::Xor => {
                        let unknown = (ax | bx) & mask;
                        ((av ^ bv) & !unknown & mask, unknown)
                    }
                };
                let rv = if invert { (!rv) & !rx & mask } else { rv };
                (dst, width, rv, rx)
            }
            VectorGate::Mux {
                dst,
                s,
                t,
                e,
                width,
            } => {
                let (sv, sx) = self.vector_ref_bits(s, width);
                let mask = if width == 64 {
                    u64::MAX
                } else {
                    (1u64 << width) - 1
                };
                // Each lane has its own select. Uniform known selects only
                // need one data slice, including its X/Z plane.
                if sx == 0 && (sv == 0 || sv == mask) {
                    let (v, x) = self.vector_ref_bits(if sv == 0 { e } else { t }, width);
                    return (dst, width, v & mask, x & mask);
                }
                let (tv, tx) = self.vector_ref_bits(t, width);
                let (ev, ex) = self.vector_ref_bits(e, width);
                if sx == 0 {
                    return (
                        dst,
                        width,
                        ((sv & tv) | (!sv & ev)) & mask,
                        ((sv & tx) | (!sv & ex)) & mask,
                    );
                }
                let known_one = sv & !sx & mask;
                let known_zero = !sv & !sx & mask;
                // On an ambiguous select only equal known data bits survive
                // the conditional merge (Table 11-21), including for Z/Z.
                let equal_known = !(tv ^ ev | tx | ex) & mask;
                (
                    dst,
                    width,
                    (known_one & tv) | (known_zero & ev) | (sx & equal_known & tv),
                    (known_one & tx) | (known_zero & ex) | (sx & !equal_known & mask),
                )
            }
        };
        let mask = if width == 64 {
            u64::MAX
        } else {
            (1u64 << width) - 1
        };
        val &= mask;
        (dst, width, val, xz & mask)
    }

    #[inline(always)]
    pub(super) fn fused_vector_commit(
        &mut self,
        dst: VectorRef,
        width: u8,
        src_v: u64,
        src_x: u64,
        sdf_any: bool,
    ) -> bool {
        let id = dst.sig_id as usize;
        let (base_v, base_x) = self.signal_table[id].raw_bits();
        let high = dst.lo + width as u32 - 1;
        let (new_v, new_x) =
            Self::compose_inline_range_bits(base_v, base_x, src_v, src_x, dst.lo, high);
        let mask = if width == 64 {
            u64::MAX
        } else {
            ((1u64 << width) - 1) << dst.lo
        };
        let changed = ((base_v ^ new_v) | (base_x ^ new_x)) & mask;
        if sdf_any && self.sdf_delays.get(id).copied().unwrap_or(0) > 0 && self.time > 0 {
            // §28.16 inertial delay: a range back at its current value must
            // still reach the pending update, to cancel it.
            if self.forced_signals.is_empty() || !self.forced_signals.contains_key(&id) {
                let mut range = Value::new(width as u32);
                range.set_inline_bits((new_v & mask) >> dst.lo, (new_x & mask) >> dst.lo);
                self.schedule_delayed_bits(
                    id, dst.lo, width as u32, &range, 0, None, None, false,
                );
            }
            return false;
        }
        if changed == 0 {
            return false;
        }
        // §10.6.2: a forced net keeps its forced value against its gate driver.
        if !self.forced_signals.is_empty() && self.forced_signals.contains_key(&id) {
            return false;
        }
        self.signal_table[id].set_inline_bits(new_v, new_x);
        self.signal_table[id].is_signed = self.signal_signed[id];
        self.sync_mirror(id);
        self.table_modified = true;
        self.after_signal_write_premirrored_masked(id, changed);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// §23.8 / §25.3: a port-scoped lookup hint cannot duplicate that port
    /// in the physical interface path, including assertion clock lookups.
    #[test]
    fn interface_port_hint_resolves_declared_clock() {
        let sim = crate::simulate(
            r#"
interface bus_if; logic clk; endinterface
module agent(bus_if bus); endmodule
module top; bus_if bus(); agent a(bus); initial #1 $finish; endmodule
module control; endmodule
"#,
            2,
        )
        .unwrap();
        let span = crate::ast::Span::new(0, 0);
        let expression =
            Simulator::hier_ident_expr(Simulator::iface_path_segs("bus.clk", span), span);
        let ExprKind::Ident(hier) = expression.kind else {
            unreachable!()
        };
        for hint in ["top.a.bus", "top.a", "top.bus"] {
            *sim.name_resolve_hint.borrow_mut() = Some(hint.to_string());
            let resolved = sim.resolve_hier_name_uncached(&hier);
            // Both the formal port path and the physical path may remain
            // valid names, but they must select the same signal storage.
            assert_eq!(
                sim.signal_name_to_id.get(resolved.as_str()),
                sim.signal_name_to_id.get("top.bus.clk"),
                "{hint}: {resolved}"
            );
            assert!(sim.signal_name_to_id.contains_key(resolved.as_str()));
        }
    }
}
