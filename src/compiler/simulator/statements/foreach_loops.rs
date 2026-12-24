//! `foreach` loops.

use super::*;

impl Simulator {
    pub(in crate::compiler::simulator) fn exec_stmt_foreach(
        &mut self,
        stmt: &Statement,
        array: &Expression,
        vars: &[Option<crate::ast::Identifier>],
        body: &Statement,
    ) {
        // Count executed bodies, including continue/break/return iterations
        // (§12.7.3, §12.8), across every collection shape. Publish heat once
        // after the inner runner has restored loop and method scopes.
        let mut iterations = 0;
        // #1108: `foreach (lane[0].payload[i])`.
        let folded = self.inst_array_member_canon(array);
        let array = folded.as_ref().unwrap_or(array);
        // §11.4.1: an index of the selected row that calls a function is
        // evaluated once, here; the probes below see its value.
        let frozen = self.freeze_foreach_select_calls(array);
        let array = frozen.as_ref().unwrap_or(array);
        // §6.21, §12.7.3: a loop variable is automatic and local to the loop,
        // so it hides the subroutine's same-named `static` local until the
        // loop ends, as a for-init variable does (`hide_loop_static`).
        let mut hidden = None;
        if !self.static_local_names.is_empty() {
            for v in vars.iter().flatten() {
                self.hide_loop_static(&v.name, &mut hidden);
            }
        }
        self.fe_member_saves.push(Vec::new());
        self.exec_stmt_foreach_inner(stmt, array, vars, body, &mut iterations);
        if let Some(saved) = self.fe_member_saves.pop()
            && !saved.is_empty()
        {
            self.restore_loop_members(saved);
        }
        self.unhide_statics(hidden);
        self.record_ast_loop_heat(iterations);
    }

    /// A selected row of a fixed array of collections has its own store.
    /// Resolve the declaration before evaluating selectors, so a failed
    /// probe cannot repeat an index expression's side effects.
    #[cold]
    #[inline(never)]
    pub(in crate::compiler::simulator) fn foreach_selected_collection(&mut self, array: &Expression) -> Option<String> {
        let selected = match &array.kind {
            ExprKind::Ident(h) if h.path.iter().any(|p| !p.selects.is_empty()) => {
                std::borrow::Cow::Owned(Self::hier_select_chain(h, array.span))
            }
            ExprKind::Index { .. } => std::borrow::Cow::Borrowed(array),
            _ => return None,
        };
        if let Some(name) = self.class_array_of_coll_key(&selected).or_else(|| {
            self.coll_elem_expr_key(&selected)
                .filter(|n| self.has_dynamic_array(n) || self.is_associative_array(n))
        }) {
            return Some(name);
        }
        let mut indices = Vec::new();
        let mut base = selected.as_ref();
        while let ExprKind::Index { expr, index } = &base.kind {
            indices.push(index.as_ref());
            base = expr;
        }
        let ExprKind::Ident(h) = &base.kind else {
            return None;
        };
        let mut name = self.resolve_hier_name(h).into_owned();
        if let Some(local) = self.dyn_name_lookup(&name) {
            name = local.to_string();
        }
        // §7.8/§12.7.3: `foreach (aq[k][j])` over a row of an associative
        // array of collections walks that row (`aq[k]`), not `aq`'s keys.
        if indices.len() == 1 && self.is_associative_array(&name) {
            let key =
                if self.may_key_by_struct(&name) && self.assoc_struct_key_type(&name).is_some() {
                    self.eval_assoc_key(&name, indices[0])?.to_canon_string()
                } else {
                    let kv = self.eval_expr(indices[0]);
                    self.assoc_key_str(&name, &kv)
                };
            let row = format!("{}[{}]", name, key);
            return (self.has_dynamic_array(&row) || self.is_associative_array(&row))
                .then_some(row);
        }
        if self.foreach_dims(&name).is_none()
            && let Some(scoped) = self.hint_scoped(&name)
        {
            name = scoped;
        }
        let dims = self.foreach_dims(&name)?;
        if dims.len() != indices.len() {
            return None;
        }
        let mut first = name.clone();
        for &(lo, _) in &dims {
            first.push_str(&format!("[{lo}]"));
        }
        if !self.has_assoc_entry(&first)
            && !self.has_dynamic_array(&first)
        {
            return None;
        }
        for index in indices.into_iter().rev() {
            let value = self.eval_expr(index).to_i64().unwrap_or(0);
            name.push_str(&format!("[{value}]"));
        }
        Some(name)
    }

    /// `foreach (m[f()][j])`: the selected row's indices that call a
    /// function, each evaluated once (outermost first) and replaced by a
    /// literal of its value, a struct key by its pattern (§11.4.1). `None`
    /// when no index calls one.
    fn freeze_foreach_select_calls(&mut self, array: &Expression) -> Option<Expression> {
        let chain = match &array.kind {
            ExprKind::Ident(h)
                if h.path
                    .iter()
                    .any(|p| p.selects.iter().any(Self::expr_has_call_or_side_effect)) =>
            {
                Self::hier_select_chain(h, array.span)
            }
            ExprKind::Index { .. } if Self::index_chain_calls(array) => array.clone(),
            _ => return None,
        };
        Some(self.freeze_foreach_index_chain(&chain))
    }

    fn index_chain_calls(e: &Expression) -> bool {
        match &e.kind {
            ExprKind::Index { expr, index } => {
                Self::expr_has_call_or_side_effect(index) || Self::index_chain_calls(expr)
            }
            _ => false,
        }
    }

    /// `e` (`m[f()][g()]`) with each index that calls a function replaced by
    /// a literal of its value, leftmost index first; each call runs once
    /// (§11.4.1). An unpacked-struct key becomes its pattern, or an empty
    /// pattern, which names no element, when it has an X or Z member (§7.8.6).
    fn freeze_foreach_index_chain(&mut self, e: &Expression) -> Expression {
        let ExprKind::Index { expr: base, index } = &e.kind else {
            return e.clone();
        };
        let base = self.freeze_foreach_index_chain(base);
        let index = if !Self::expr_has_call_or_side_effect(index) {
            (**index).clone()
        } else if let Some(dt) = self.declared_struct_key_below(&base) {
            self.freeze_struct_key_expr(index, &dt).unwrap_or_else(|| {
                Expression::new(ExprKind::AssignmentPattern(Vec::new()), index.span)
            })
        } else {
            self.capture_index_literal(index, &base)
        };
        Expression::new(
            ExprKind::Index {
                expr: Box::new(base),
                index: Box::new(index),
            },
            e.span,
        )
    }

    /// §12.7.3, §7.8: `foreach (m[k][j])` over a row of a multi-level
    /// associative array kept as one store (a static property's
    /// `int m [K1][K2]`, whose rows are no collections of their own): the
    /// store and the row `m[k]`, whose keys are the level below it, walked
    /// as the two-variable `foreach (m[k, j])` walks them. `None` for a row
    /// that is a collection of its own (see `foreach_selected_collection`).
    fn foreach_flat_assoc_row(&mut self, array: &Expression) -> Option<(String, String)> {
        let selected = match &array.kind {
            ExprKind::Ident(h) if h.path.iter().any(|p| !p.selects.is_empty()) => {
                std::borrow::Cow::Owned(Self::hier_select_chain(h, array.span))
            }
            ExprKind::Index { .. } => std::borrow::Cow::Borrowed(array),
            _ => return None,
        };
        let ExprKind::Index { expr: base, index } = &selected.kind else {
            return None;
        };
        let name = match &base.kind {
            ExprKind::Ident(h) if h.path.iter().all(|p| p.selects.is_empty()) => {
                let name = self.resolve_hier_name(h).into_owned();
                self.dyn_name_lookup(&name)
                    .map(str::to_string)
                    .unwrap_or(name)
            }
            ExprKind::MemberAccess { .. } | ExprKind::Specialization { .. } => {
                self.expr_assoc_name(base)?
            }
            _ => return None,
        };
        if !self.is_associative_array(&name) || !self.is_assoc_of_assoc(&name) {
            return None;
        }
        let key = self.nested_level_key_of(&name, &name, index)?;
        let row = format!("{name}[{key}]");
        let row_dim = self
            .declared_dim(&row)
            .cloned()
            .or_else(|| self.static_row_dim(&row));
        (!self.has_dynamic_array(&row)
            && !self.is_associative_array(&row)
            && row_dim.is_none_or(|d| matches!(d, crate::compiler::elaborate::Dim::Assoc(_))))
        .then_some((name, row))
    }

    /// §12.7.3: a loop variable runs from its dimension's LEFT bound to its
    /// RIGHT bound. The per-dimension "declared descending" flags of the
    /// fixed array `name` (`int d [1:2][3:1]` gives `[false, true]`); the
    /// shape tables normalize every range to (lo, hi).
    pub(in crate::compiler::simulator) fn foreach_unpacked_descs(
        &self,
        name: &str,
        ndims: usize,
    ) -> Vec<bool> {
        let mut descs: Vec<bool> = self
            .unpacked_decl_dims_opt(name)
            .map(|d| d.iter().map(|&(l, r)| l > r).collect())
            .or_else(|| {
                self.unpacked_decl_dims_of(name)
                    .map(|d| d.iter().map(|&(l, r)| l > r).collect())
            })
            .unwrap_or_default();
        descs.resize(ndims, false);
        descs
    }

    /// The iteration shape of `foreach (a[i]...[k][vars])` over a FIXED
    /// unpacked array `a`: the dimensions after the `k` selected ones, then
    /// the element's packed dimensions. None for any other collection, a
    /// range select, or a row that is itself a queue, dynamic or associative
    /// array (those have their own stores; see `foreach_selected_collection`).
    fn foreach_fixed_subarray_dims(
        &self,
        array: &Expression,
        nvars: usize,
    ) -> Option<(Vec<(i64, i64)>, Vec<bool>)> {
        let is_range =
            |e: &Expression| matches!(e.kind, ExprKind::Range(..) | ExprKind::RangeSelect(_));
        let mut base = array;
        let mut k = 0usize;
        while let ExprKind::Index { expr, index } = &base.kind {
            if is_range(index) {
                return None;
            }
            k += 1;
            base = expr;
        }
        let ExprKind::Ident(h) = &base.kind else {
            return None;
        };
        if h.path.len() != 1 || h.path[0].selects.iter().any(is_range) {
            return None;
        }
        k += h.path[0].selects.len();
        if k == 0 || nvars == 0 {
            return None;
        }
        let mut name = h.path[0].name.name.clone();
        if let Some(local) = self.dyn_name_lookup(&name) {
            name = local.to_string();
        } else {
            // A bare CLASS-MEMBER base (`foreach (rows[1][i])` inside a
            // method) resolves through the running instance — the same lift
            // the plain-Ident arm below applies — else the member arm would
            // iterate the array's ELEMENTS instead of the selected one's
            // packed bits (#1331).
            let spec_key = self.spec_static_coll_key(&name);
            if let std::borrow::Cow::Owned(k) = spec_key {
                name = k;
            } else if let Some(scoped) = self.instance_assoc_member(&name) {
                name = scoped;
            }
        }
        if self.foreach_dims(&name).is_none()
            && let Some(scoped) = self.hint_scoped(&name)
        {
            name = scoped;
        }
        if self.has_dynamic_array(&name) || self.is_associative_array(&name) {
            return None;
        }
        let dims = self.foreach_dims(&name)?;
        if dims.len() < k {
            return None;
        }
        // A row (or element) that is itself a collection.
        let mut first = name.clone();
        for &(lo, _) in &dims {
            first.push_str(&format!("[{lo}]"));
        }
        if self.has_dynamic_array(&first)
            || self.has_assoc_entry(&first)
            || self.sig_contains_key(&format!("{first}.size"))
        {
            return None;
        }
        let mut rest: Vec<(i64, i64)> = dims[k..].to_vec();
        let mut descs = self.foreach_unpacked_descs(&name, dims.len())[k..].to_vec();
        if rest.len() < nvars {
            if let Some(pdims) = self.module.packed_full_dims.get(&name) {
                for &(l, r) in pdims {
                    if rest.len() >= nvars {
                        break;
                    }
                    rest.push((l.min(r), l.max(r)));
                    descs.push(l > r);
                }
            } else if rest.len() + 1 == nvars {
                // A lone packed dimension the packed tables do not record
                // (`logic [3:0] b [2]`): the element width, `[w-1:0]` unless
                // declared ascending.
                let ew = self.array_bounds_opt(&name)
                    .map(|(_, _, w)| w)
                    .or_else(|| self.array_2d_opt(&name).map(|(_, _, w)| w))
                    .or_else(|| self.array_nd_opt(&name).map(|(_, w)| w));
                if let Some(w) = ew.filter(|&w| w > 1) {
                    rest.push((0, w as i64 - 1));
                    descs.push(!self.module.ascending_packed.contains_key(&name));
                }
            }
        }
        if rest.len() < nvars {
            return None;
        }
        rest.truncate(nvars);
        descs.truncate(nvars);
        Some((rest, descs))
    }

    /// The iteration keys of an associative (or key-addressed) member store
    /// `an`: its stored element keys' first segment, sorted per §7.8.4
    /// (numeric order for integral keys, lexicographic for string keys),
    /// with whether the keys are strings. Shared by the single-variable key
    /// scan and the multi-variable member arm's associative nesting.
    fn foreach_member_keys(&self, an: &str) -> (Vec<String>, bool) {
        if let Some((_, _, lo, hi, _)) = self.parse_class_fixed_slot(an) {
            return ((lo..=hi).map(|i| i.to_string()).collect(), false);
        }
        let is_str = self.is_string_keyed_array(an);
        if self.is_associative_array(an) {
            let mut ks = self.assoc_top_level_keys(an);
            self.sort_struct_loop_keys(an, &mut ks);
            return (ks, is_str);
        }
        let prefix = format!("{}[", an);
        // An assoc-of-collections member (e.g. `bq_t all[int]`) stores
        // elements as `all[5][0]` etc. — extract the key up to the FIRST
        // `]` and dedup so multiple sub-elements don't each produce a
        // phantom key.
        let mut ks: Vec<String> = self
            .signals
            .elem_keys_with_prefix(&prefix)
            .filter_map(|k| {
                let rest = k.strip_prefix(prefix.as_str())?;
                Self::assoc_first_key_seg(rest).map(|s| s.to_string())
            })
            .collect();
        Self::sort_name_keys(&mut ks);
        ks.dedup();
        if is_str {
            Self::sort_name_keys(&mut ks);
        } else {
            let wide = self.assoc_index_width_for(an).is_some_and(|(w, _)| w > 64);
            Self::sort_int_keys(&mut ks, wide);
        }
        (ks, is_str)
    }

    /// §12.7.3: the PACKED dimensions of instance member `an`
    /// (`"<handle>#prop"`)'s ELEMENT type — the dimensions the loop
    /// variables of a multi-variable `foreach` walk after the member's
    /// unpacked ones.
    fn member_elem_packed_dims(&self, an: &str) -> Option<Vec<(i64, i64)>> {
        let (h, prop) = an.split_once('#')?;
        let handle = h.parse::<usize>().ok()?;
        self.class_prop_elem_packed_dims(handle, prop)
    }

    /// §12.7.3: a multi-variable `foreach (row[i, j])` over an ASSOCIATIVE
    /// member of packed elements (`bit [7:0] row [int]`): `vars[0]` walks
    /// the keys in §7.8.4 order (the same materialization the
    /// single-variable key scan uses), the remaining variables the
    /// element's packed dimensions.
    fn foreach_member_assoc_packed(
        &mut self,
        an: &str,
        pdims: &[(i64, i64)],
        vars: &[Option<crate::ast::Identifier>],
        body: &Statement,
        iterations: &mut u64,
    ) {
        let (keys, is_str) = self.foreach_member_keys(an);
        let Some(var) = vars[0].as_ref() else {
            return;
        };
        self.widths.insert(var.name.clone(), 32);
        // §7.8.2: the loop variable takes the AA's index type (width +
        // signedness) so a signed/narrowed key (e.g. shortint -3) keeps
        // its value instead of a failed u64 parse clobbering it to 0.
        let (kw, ks_sign) = self.assoc_index_width_for(an).unwrap_or((32, false));
        self.widths.insert(var.name.clone(), kw);
        let var_scope = (!an.contains('#'))
            .then(|| an.rsplit_once('.').map(|(scope, _)| scope.to_string()))
            .flatten();
        let n = vars.len() - 1;
        // `exec_foreach_nested_dir` takes NORMALIZED (lo,hi) pairs plus a
        // per-dimension `desc` flag: a packed `[7:0]` is (0,7) with
        // desc=true so the variable still visits 7 down to 0. Passing
        // the declared (7,0) raw hit the `hi < lo` empty-range guard
        // and ran zero iterations.
        let pd_norm: Vec<(i64, i64)> = pdims
            .iter()
            .take(n)
            .map(|&(l, r)| (l.min(r), l.max(r)))
            .collect();
        let descs: Vec<bool> = pdims.iter().take(n).map(|&(l, r)| l > r).collect();
        for key in keys {
            if self.finished {
                break;
            }
            let kv = if is_str {
                Self::name_key_value(&key)
            } else if kw > 64 {
                // Wide numeric keys are keyed by hex digits.
                Value::from_str_radix(&key, 16, kw)
            } else if ks_sign {
                let mut v = Value::from_u64(key.parse::<i64>().unwrap_or(0) as u64, kw);
                v.is_signed = true;
                v
            } else {
                // §7.9 + §7.8.2: SIGNED parse (negative keys must not
                // collapse to 0) at the DECLARED index width/signedness.
                let mut v = Value::from_u64(key.parse::<i64>().unwrap_or(0) as u64, kw);
                v.is_signed = ks_sign;
                v
            };
            if !self.bind_struct_loop_key(an, var, &key) {
                self.set_loop_var_aliased(var_scope.as_deref(), &var.name, kv);
            }
            self.continue_flag = false;
            self.exec_foreach_nested_dir(
                &pd_norm,
                &vars[1..],
                body,
                var_scope.as_deref(),
                Some(&descs),
                iterations,
            );
            // `continue` is per-iteration (clear it); a `break`/`return`
            // (both set break_flag) exits the loop and propagates — do
            // NOT clear it.
            if self.break_flag {
                break;
            }
            self.continue_flag = false;
        }
    }

    pub(in crate::compiler::simulator) fn exec_stmt_foreach_inner(
        &mut self,
        _stmt: &Statement,
        array: &Expression,
        vars: &[Option<crate::ast::Identifier>],
        body: &Statement,
        iterations: &mut u64,
    ) {
        // foreach index variables are loop-scoped (SV): save the outer
        // values and restore them when the loop exits so a same-named
        // local survives unchanged.
        let fe_names: Vec<String> = vars
            .iter()
            .filter_map(|v| v.as_ref().map(|id| id.name.clone()))
            .collect();
        let fe_saved = self.open_loop_vars(&fe_names);
        // §6.19.6: when the collection is an associative array whose KEY
        // is a named type (`int cnt [sev_e];`), the index variable HAS
        // that type — `foreach (cnt[s]) s.name()` must resolve against
        // that enum. Without the binding the hint is absent and
        // the enum-name fallback scans every enum and picks the largest, so
        // the key printed as a member of an unrelated enum (UVM's report
        // summary listed `UVM_NORADIX` where a severity belonged).
        // Registered for the loop's duration; the loop-var restore below
        // is by value, so drop the type binding on the way out too.
        let fe_key_type_var: Option<String> = (|| {
            let arr_name = Self::foreach_array_root_name(array)?;
            // `foreach (c.data[k])`, `foreach (e.cfg.files[k])`: a target
            // reached through a handle names that object's property, whose
            // class records its key type; a same-named local or
            // module-scope array is a different collection (§12.7.3).
            let receiver = self.foreach_receiver_handle(array);
            let declared = receiver.and_then(|h| self.property_assoc_key_type(h, &arr_name, false));
            let kt = match declared {
                Some(kt) => kt,
                None => {
                    // A subroutine-local array's key type lives in its
                    // frame's overlay (see the local associative-array
                    // declaration); "" there means an unnamed key type
                    // shadowing an outer array.
                    let local_kt = self.local_typedef_type_of(&format!("{}[]", arr_name));
                    if local_kt.as_deref() == Some("") {
                        return None;
                    }
                    // Module/package-scope collections record the key type
                    // in the module map; a CLASS PROPERTY records it on its
                    // class (§3b): walk `this`'s hierarchy when the module
                    // map misses — UVM's `severity_count[uvm_severity]`
                    // lives on uvm_report_server, and without this the
                    // summary printed members of an unrelated enum for
                    // every severity.
                    local_kt
                        .or_else(|| self.module.assoc_key_type_names.get(&arr_name).cloned())
                        .or_else(|| {
                            if receiver.is_some() {
                                return None;
                            }
                            let this = self.this_stack.last().copied().flatten()?;
                            self.property_assoc_key_type(this, &arr_name, false)
                        })?
                }
            };
            let v = vars.first()?.as_ref()?.name.clone();
            self.meta_note(&v);
            // §7.8.2: a packed-struct key gives the index variable that
            // struct's members (`foreach (m[k]) k.a`), as a local declared
            // with the type would get (`exec_stmt_var_decl`). The layout is
            // scoped to the loop by `restore_loop_vars`.
            if let Some(dt) = self.module.typedef_types.get(&kt).cloned() {
                if let Some(fields) = super::elaborate::packed_struct_field_layout(
                    &dt,
                    &self.module.parameters,
                    &self.module.typedefs,
                    &self.module.typedef_types,
                )
                .filter(|f| !f.is_empty())
                {
                    class_metadata!(self.module.packed_struct_fields, insert(v.clone(), fields));
                }
            }
            class_metadata!(self.var_typedef_types, insert(v.clone(), kt));
            // The loop var is a FRESH declaration (§12.7.3) — its type
            // binding shadows class properties and stale flat-map
            // entries for the loop's duration (see fe_trusted_types).
            self.fe_trusted_types.insert(v.clone());
            Some(v)
        })();
        let _fe_key_guard = &fe_key_type_var;
        // Recorded in the frame overlay, so that member accesses through the
        // loop variable classify as class-object accesses (id-collision-in-heap
        // receiver gating).
        self.bind_foreach_key_class(array, vars);
        // foreach index vars are automatic (§12.7.3); like for-init
        // vars, record them so a `fork … join_none/join_any` in the
        // body captures the per-iteration value by value (§9.3.2).
        // Truncated on every exit path of this arm.
        let fe_auto_len = self.auto_loop_vars.len();
        if self.local_stack.last().is_none() {
            for nm in &fe_names {
                self.auto_loop_vars.push(nm.clone());
            }
        }
        // §8.3.2/§6.20.2 (issue #388): `foreach (pkg::Cls::T[k])` —
        // `foreach (Cls::T[k])` from a foreign class, bare `foreach (T[k])`
        // in a method of the declaring class — iterates a class-scope ARRAY
        // constant (localparam array, header value-parameter array, static
        // fixed-array property). The constant has no module-scope
        // collection cell, so the generic arms below found no rows and the
        // body never ran.
        if vars.len() == 1 {
            if let Some(c) = self.resolve_class_scope_array_const(array) {
                let iv = vars[0].as_ref().map(|v| v.name.clone());
                if let Some(n) = &iv {
                    self.widths.insert(n.clone(), 32);
                }
                // §12.7.3: visit the indices in DECLARED order — a
                // descending `[5:4]` constant iterates 5 then 4, not the
                // normalized ascending pair.
                let order: Vec<i64> = if c.left > c.right {
                    (c.right..=c.left).rev().collect()
                } else {
                    (c.left..=c.right).collect()
                };
                'csc: for i in order {
                    if self.finished {
                        break 'csc;
                    }
                    if let Some(n) = &iv {
                        self.set_loop_var(n, Self::signed_loop_val(i));
                    }
                    self.continue_flag = false;
                    *iterations = iterations.saturating_add(1);
                    self.exec_statement(body);
                    if self.break_flag {
                        break 'csc;
                    }
                    self.continue_flag = false;
                }
                self.auto_loop_vars.truncate(fe_auto_len);
                self.restore_loop_vars(&fe_saved);
                if !self.return_flag && self.disable_target.is_none() {
                    self.break_flag = false;
                }
                return;
            }
            // §12.7.3, §6.16 (#1794, #1813, #1814, #1815): `foreach (h.s[i])`,
            // `foreach (r.txt[i])`, or `foreach (q[k][i])` over a scalar
            // `string` class property, struct member, or selected string
            // element walks its characters `0 .. len-1`.
            if let Some(len) = self.foreach_string_len(array) {
                let iv = vars[0].as_ref().map(|v| v.name.clone());
                if let Some(n) = &iv {
                    self.widths.insert(n.clone(), 32);
                }
                for i in 0..len as u64 {
                    if self.finished {
                        break;
                    }
                    if let Some(n) = &iv {
                        self.set_loop_var(n, Self::signed_loop_val(i as i64));
                    }
                    self.continue_flag = false;
                    *iterations = iterations.saturating_add(1);
                    self.exec_statement(body);
                    if self.break_flag {
                        break;
                    }
                    self.continue_flag = false;
                }
                self.auto_loop_vars.truncate(fe_auto_len);
                self.restore_loop_vars(&fe_saved);
                if !self.return_flag && self.disable_target.is_none() {
                    self.break_flag = false;
                }
                return;
            }
        }
        // §12.7.3, §7.2, §6.16 (#1816): `foreach` over a fixed-array or
        // vector member of an unpacked struct (including string arrays with a
        // trailing character variable) derives its loop dimensions and
        // declared direction from the member declaration.
        if !vars.is_empty() && self.foreach_struct_string_coll_loop(array, vars, body, iterations) {
            self.auto_loop_vars.truncate(fe_auto_len);
            self.restore_loop_vars(&fe_saved);
            if !self.return_flag && self.disable_target.is_none() {
                self.break_flag = false;
            }
            return;
        }
        if !vars.is_empty()
            && let Some((pairs, descs)) = self.foreach_struct_member_loop(array, vars.len())
        {
            self.exec_foreach_nested_dir(&pairs, vars, body, None, Some(&descs), iterations);
            self.auto_loop_vars.truncate(fe_auto_len);
            self.restore_loop_vars(&fe_saved);
            if !self.return_flag && self.disable_target.is_none() {
                self.break_flag = false;
            }
            return;
        }
        // §12.7.3, §6.16 (#1813): `foreach (q[k, i])` over a 1-D collection
        // of strings walks collection keys in `k` and each element's
        // characters `0 .. len-1` in `i`.
        if vars.len() == 2 && self.foreach_string_coll_2d(array, vars, body, iterations) {
            self.auto_loop_vars.truncate(fe_auto_len);
            self.restore_loop_vars(&fe_saved);
            if !self.return_flag && self.disable_target.is_none() {
                self.break_flag = false;
            }
            return;
        }
        // §12.7.3/§7.4.5: `foreach (a[i, j])` over a fixed array of queues
        // walks each row's own size.
        if vars.len() == 2
            && (self.indexed_coll_mask.get() != 0 || self.indexed_coll_roots.get().is_none())
            && !self.indexed_coll_roots().is_empty()
            && let Some((an, rows)) = self.fixed_rows_of_colls(array)
        {
            let iv = vars[0].as_ref().map(|v| v.name.clone());
            let jv = vars[1].as_ref().map(|v| v.name.clone());
            for n in iv.iter().chain(jv.iter()) {
                self.widths.insert(n.clone(), 32);
            }
            'rows: for i in rows {
                let inner = self.get_queue_size(&Self::name_with_index(&an, i));
                for j in 0..inner {
                    if self.finished {
                        break 'rows;
                    }
                    if let Some(n) = &iv {
                        self.set_loop_var(n, Self::signed_loop_val(i));
                    }
                    if let Some(n) = &jv {
                        self.set_loop_var(n, Self::signed_loop_val(j as i64));
                    }
                    self.continue_flag = false;
                    *iterations = iterations.saturating_add(1);
                    self.exec_statement(body);
                    if self.break_flag {
                        break 'rows;
                    }
                    self.continue_flag = false;
                }
            }
            self.auto_loop_vars.truncate(fe_auto_len);
            self.restore_loop_vars(&fe_saved);
            if !self.return_flag && self.disable_target.is_none() {
                self.break_flag = false;
            }
            return;
        }
        // §12.7.3/§7.4.5: `foreach (a[i, j, k])` over fixed dimensions
        // that end in a collection (`int a[3][3][$]`, `int a[2][2][int]`,
        // a class property too): the last variable walks each element's
        // own size or keys, not the element's packed bits.
        // §12.7.3: an omitted variable skips that dimension. Before a
        // collection dimension that leaves the element's size undefined
        // (every row has its own), so the loop is rejected rather than
        // walking the element's packed bits (it iterated 32 times over an
        // `int` row).
        if vars.len() >= 2
            && self.indexed_colls_live()
            && let Some((an, dims)) = self.fixed_dims_of_colls(array)
            && vars.len() == dims.len() + 1
            && vars[..dims.len()].iter().any(|v| v.is_none())
            && vars.last().is_some_and(Option::is_some)
        {
            let m = format!(
                "[xezim][error] foreach ({}[...]): a loop variable before a queue, dynamic or \
                 associative dimension cannot be omitted (§12.7.3: the collection's size \
                 depends on that index)",
                an
            );
            self.record_output(m.clone());
            self.stdout_writeln(&m);
            self.abort_run();
            return;
        }
        if vars.len() >= 2
            && self.indexed_colls_live()
            && let Some((an, dims)) = self.fixed_dims_of_colls(array)
            && vars.len() == dims.len() + 1
            && vars[..dims.len()].iter().all(|v| v.is_some())
            && vars.last().is_some_and(Option::is_some)
        {
            let names: Vec<Option<String>> = vars
                .iter()
                .map(|v| v.as_ref().map(|v| v.name.clone()))
                .collect();
            for n in names.iter().flatten() {
                self.widths.insert(n.clone(), 32);
            }
            let nd = dims.len();
            let mut idx: Vec<i64> = dims.iter().map(|d| d.0).collect();
            'elems: loop {
                if self.finished || self.return_flag || self.disable_target.is_some() {
                    break;
                }
                let en = idx
                    .iter()
                    .fold(an.clone(), |n, &i| Self::name_with_index(&n, i));
                let keys: Vec<Value> = if self.is_associative_array(&en) {
                    let is_str = self.is_string_keyed_array(&en);
                    let (kw, signed) = self.assoc_index_width_for(&en).unwrap_or((32, false));
                    if let (false, Some(n)) = (is_str, &names[nd]) {
                        self.widths.insert(n.clone(), kw);
                    }
                    self.assoc_top_level_keys(&en)
                        .iter()
                        .map(|k| {
                            if is_str {
                                Self::name_key_value(k)
                            } else if kw > 64 {
                                let mut v = Value::from_str_radix(k, 16, kw);
                                v.is_signed = signed;
                                v
                            } else {
                                let mut v =
                                    Value::from_u64(k.parse::<i64>().unwrap_or(0) as u64, kw);
                                v.is_signed = signed;
                                v
                            }
                        })
                        .collect()
                } else {
                    (0..self.get_queue_size(&en))
                        .map(|j| Self::signed_loop_val(j as i64))
                        .collect()
                };
                for kv in keys {
                    if self.finished || self.return_flag || self.disable_target.is_some() {
                        break 'elems;
                    }
                    for (d, n) in names[..nd].iter().enumerate() {
                        if let Some(n) = n {
                            self.set_loop_var(n, Self::signed_loop_val(idx[d]));
                        }
                    }
                    if let Some(n) = &names[nd] {
                        self.set_loop_var(n, kv);
                    }
                    self.continue_flag = false;
                    *iterations = iterations.saturating_add(1);
                    self.exec_statement(body);
                    if self.break_flag {
                        break 'elems;
                    }
                    self.continue_flag = false;
                }
                // Next element, last outer dimension fastest.
                let mut d = nd;
                loop {
                    if d == 0 {
                        break 'elems;
                    }
                    d -= 1;
                    if idx[d] != dims[d].1 {
                        idx[d] += if dims[d].0 <= dims[d].1 { 1 } else { -1 };
                        break;
                    }
                    idx[d] = dims[d].0;
                }
            }
            self.auto_loop_vars.truncate(fe_auto_len);
            self.restore_loop_vars(&fe_saved);
            if !self.return_flag && self.disable_target.is_none() {
                self.break_flag = false;
            }
            return;
        }
        // §12.7.3: `foreach (a[i][j])` inside `foreach (a[i])` iterates the
        // SELECTED sub-array: its loop variables map onto the dimensions after
        // the selected ones. The selects were dropped, so `j` walked the first
        // dimension again (2 of 3 columns of `int a[2][3]`).
        if let Some((dims, descs)) = self.foreach_fixed_subarray_dims(array, vars.len()) {
            self.exec_foreach_nested_dir(&dims, vars, body, None, Some(&descs), iterations);
            self.auto_loop_vars.truncate(fe_auto_len);
            self.restore_loop_vars(&fe_saved);
            if !self.return_flag && self.disable_target.is_none() {
                self.break_flag = false;
            }
            return;
        }
        // `foreach (obj.assoc_member[k])` — iterate that object's
        // instance-scoped associative array (base may be a 2-seg
        // Ident `b.edges` or a MemberAccess).
        {
            let selected = match &array.kind {
                ExprKind::Index { .. } => self.foreach_selected_collection(array),
                ExprKind::Ident(h) if h.path.iter().any(|p| !p.selects.is_empty()) => {
                    self.foreach_selected_collection(array)
                }
                _ => None,
            };
            if selected.is_none()
                && let Some((root, row)) = self.foreach_flat_assoc_row(array)
            {
                let mut level_vars = vec![None];
                level_vars.extend(vars.iter().cloned());
                self.foreach_assoc_levels(&root, &row, &level_vars, 1, body, iterations);
                self.auto_loop_vars.truncate(fe_auto_len);
                self.restore_loop_vars(&fe_saved);
                if !self.return_flag && self.disable_target.is_none() {
                    self.break_flag = false;
                }
                return;
            }
            if let Some(an) = selected.or_else(|| self.expr_assoc_name(array)) {
                // §12.7.3 `foreach (m[i, j])` over a DYNAMIC ARRAY OF
                // (`<h>#m[i].size`), so the two dimensions cannot be
                // iterated as a rectangle.
                if vars.len() == 2
                    && self.coll_shape_at(&an).is_none()
                    && self.sig_contains_key(&format!("{}.size", an))
                    && self.has_dynamic_array(&format!("{}[0]", an))
                {
                    let outer = self.get_queue_size(&an);
                    let iv = vars[0].as_ref().map(|v| v.name.clone());
                    let jv = vars[1].as_ref().map(|v| v.name.clone());
                    if let Some(n) = &iv {
                        self.widths.insert(n.clone(), 32);
                    }
                    if let Some(n) = &jv {
                        self.widths.insert(n.clone(), 32);
                    }
                    'rows: for i in 0..outer {
                        let inner = self.get_queue_size(&format!("{}[{}]", an, i));
                        for j in 0..inner {
                            if self.finished {
                                break 'rows;
                            }
                            if let Some(n) = &iv {
                                self.set_loop_var(n, Self::signed_loop_val(i as i64));
                            }
                            if let Some(n) = &jv {
                                self.set_loop_var(n, Self::signed_loop_val(j as i64));
                            }
                            self.continue_flag = false;
                            *iterations = iterations.saturating_add(1);
                            self.exec_statement(body);
                            if self.break_flag {
                                break 'rows;
                            }
                            self.continue_flag = false;
                        }
                    }
                    self.auto_loop_vars.truncate(fe_auto_len);
                    self.restore_loop_vars(&fe_saved);
                    if !self.return_flag && self.disable_target.is_none() {
                        self.break_flag = false;
                    }
                    return;
                }
                // Multi-var foreach over a FIXED multi-dim class member
                // (`foreach (foo[ia,ib])` on `test_t foo[0:3][0:7]`):
                // its per-instance shape is registered in
                // arrays_2d/arrays_nd — iterate the rectangle. The
                // single-var key-scan below would leave the inner
                // index X and mis-parse `i][j` composite keys.
                if vars.len() >= 2 {
                    // §12.7.3: the loop variables map onto the member's
                    // dimensions left to right — its UNPACKED dimensions
                    // first, then the element type's PACKED ones — the
                    // same nesting the module-scope arm below applies.
                    // `bit [7:0] row [4]` with `foreach (row[i, j])`
                    // iterates i over the four elements and j over each
                    // element's eight bits; the arms below bind only
                    // `vars[0]`, so `j` stayed X and writes landed
                    // nowhere (#1331). A member whose remaining dimensions
                    // are themselves collections (a declared CollShape:
                    // `int d[][]`, `T all[k][$]`) keeps its own arms below.
                    let mut dims: Vec<(i64, i64)> = match self.foreach_dims(&an) {
                        // An ASSOCIATIVE member's one dimension is its
                        // (sparse) KEY SET, not a dense range: a stray
                        // `.size` cell or dynamic-table entry must not
                        // size a rectangle that then runs zero
                        // iterations. Leave `dims` empty so the key
                        // walk below fires.
                        Some(d) if !self.is_associative_array(&an) => d,
                        _ => {
                            // A QUEUE or DYNAMIC member iterates its live
                            // size; an ASSOCIATIVE one its keys (below).
                            if !self.is_associative_array(&an)
                                && (self.has_dynamic_array(&an)
                                    || self.sig_contains_key(&format!("{}.size", an)))
                            {
                                vec![(0, self.get_queue_size(&an) as i64 - 1)]
                            } else {
                                Vec::new()
                            }
                        }
                    };
                    // A dynamic outer dimension (`T a[][N]`) iterates
                    // its current size, not the 64-slot buffer.
                    if self.has_dynamic_array(&an) && !dims.is_empty() {
                        dims[0] = (0, self.get_queue_size(&an) as i64 - 1);
                    }
                    if dims.len() >= vars.len() {
                        let descs = self.foreach_unpacked_descs(&an, dims.len());
                        self.exec_foreach_nested_dir(
                            &dims[..vars.len()],
                            vars,
                            body,
                            None,
                            Some(&descs[..vars.len()]),
                            iterations,
                        );
                        self.auto_loop_vars.truncate(fe_auto_len);
                        self.restore_loop_vars(&fe_saved);
                        return;
                    }
                    if self.coll_shape_at(&an).is_none()
                        && let Some(pdims) = self.member_elem_packed_dims(&an)
                    {
                        if dims.is_empty() {
                            // An ASSOCIATIVE member (`bit [7:0] row [int]`
                            // with `foreach (row[i, j])`): `vars[0]` walks
                            // the keys, the rest the element's packed
                            // dimensions.
                            if 1 + pdims.len() >= vars.len() {
                                self.foreach_member_assoc_packed(
                                    &an, &pdims, vars, body, iterations,
                                );
                                self.auto_loop_vars.truncate(fe_auto_len);
                                self.restore_loop_vars(&fe_saved);
                                if !self.return_flag && self.disable_target.is_none() {
                                    self.break_flag = false;
                                }
                                return;
                            }
                        } else if dims.len() + pdims.len() >= vars.len() {
                            let mut descs = self.foreach_unpacked_descs(&an, dims.len());
                            if dims.len() == 1 && self.is_descending_array(&an) {
                                descs[0] = true;
                            }
                            for &(l, r) in &pdims {
                                if dims.len() >= vars.len() {
                                    break;
                                }
                                dims.push((l.min(r), l.max(r)));
                                descs.push(l > r);
                            }
                            self.exec_foreach_nested_dir(
                                &dims[..vars.len()],
                                vars,
                                body,
                                None,
                                Some(&descs[..vars.len()]),
                                iterations,
                            );
                            self.auto_loop_vars.truncate(fe_auto_len);
                            self.restore_loop_vars(&fe_saved);
                            if !self.return_flag && self.disable_target.is_none() {
                                self.break_flag = false;
                            }
                            return;
                        }
                    }
                }
                // §12.7.3: `foreach (m[i])` with FEWER index vars than
                // dims iterates the first dimension fully — the
                // single-var fallbacks below sized it wrong (one
                // iteration on a 2-D fixed array).
                if vars.len() == 1 {
                    if let Some(mut dims) = self.foreach_dims(&an) {
                        if dims.len() >= 2 {
                            // §12.7.3: a dynamic outer dimension (`T q[$][N]`
                            // of an object) iterates its current size, as in
                            // the multi-variable loop above, not the 64-slot
                            // buffer.
                            if self.has_dynamic_array(&an) {
                                dims[0] = (0, self.get_queue_size(&an) as i64 - 1);
                            }
                            let descs = self.foreach_unpacked_descs(&an, 1);
                            self.exec_foreach_nested_dir(
                                &dims[..1],
                                vars,
                                body,
                                None,
                                Some(&descs),
                                iterations,
                            );
                            self.auto_loop_vars.truncate(fe_auto_len);
                            self.restore_loop_vars(&fe_saved);
                            if !self.return_flag && self.disable_target.is_none() {
                                self.break_flag = false;
                            }
                            return;
                        }
                    }
                }
                // §7.8, §12.7.3: `foreach (m[i, j])` over an associative
                // array of associative arrays (`int m[int][string]`) walks
                // each level's own keys. The single-var key scan below
                // visited the outer keys only and left `j` unset.
                // §12.7.3: a declared collection of collections walks each
                // level as its declaration names it. Run BEFORE `is_assoc_of_queue`
                // so a multi-dim shaped collection (e.g. `int ddd[][][]`) never
                // collapses into a 2-var fallback.
                if vars.len() >= 2 && self.foreach_shaped(&an, vars, body, iterations) {
                    self.auto_loop_vars.truncate(fe_auto_len);
                    self.restore_loop_vars(&fe_saved);
                    if !self.return_flag && self.disable_target.is_none() {
                        self.break_flag = false;
                    }
                    return;
                }
                // §7.9.1/§7.10: `foreach (all[outer, inner])` over an
                // ASSOCIATIVE ARRAY OF QUEUES (`T all[key][$]`) without a
                // walkable CollShape. The outer index walks the (sparse)
                // assoc keys, the inner index walks each key's queue.
                if vars.len() == 2 && self.is_associative_array(&an) {
                    let akeys = self.assoc_top_level_keys(&an);
                    let is_assoc_of_queue = !akeys.is_empty()
                        && akeys.iter().all(|k| {
                            let qn = format!("{}[{}]", an, k);
                            self.has_dynamic_array(&qn)
                                || self.sig_contains_key(&format!("{}.size", qn))
                        });
                    if is_assoc_of_queue {
                        let ov = vars[0].as_ref().map(|v| v.name.clone());
                        let iv = vars[1].as_ref().map(|v| v.name.clone());
                        if let Some(n) = &ov {
                            self.widths.insert(n.clone(), 32);
                        }
                        if let Some(n) = &iv {
                            self.widths.insert(n.clone(), 32);
                        }
                        let mut akeys = akeys;
                        self.sort_struct_loop_keys(&an, &mut akeys);
                        'akeys: for key in &akeys {
                            let qn = format!("{}[{}]", an, key);
                            let inner = self.get_queue_size(&qn);
                            for j in 0..inner {
                                if self.finished {
                                    break 'akeys;
                                }
                                if let Some(n) = &ov
                                    && !vars[0]
                                        .as_ref()
                                        .is_some_and(|v| self.bind_struct_loop_key(&an, v, key))
                                {
                                    let kv = if let Ok(v) = key.parse::<i64>() {
                                        Value::from_u64(v as u64, 32)
                                    } else {
                                        Self::name_key_value(key)
                                    };
                                    self.set_loop_var(n, kv);
                                }
                                if let Some(n) = &iv {
                                    self.set_loop_var(n, Self::signed_loop_val(j as i64));
                                }
                                self.continue_flag = false;
                                *iterations = iterations.saturating_add(1);
                                self.exec_statement(body);
                                if self.break_flag {
                                    break 'akeys;
                                }
                                self.continue_flag = false;
                            }
                        }
                        self.auto_loop_vars.truncate(fe_auto_len);
                        self.restore_loop_vars(&fe_saved);
                        if !self.return_flag && self.disable_target.is_none() {
                            self.break_flag = false;
                        }
                        return;
                    }
                }
                if vars.len() >= 2 && self.is_assoc_of_assoc(&an) {
                    self.foreach_assoc_levels(&an, &an, vars, 0, body, iterations);
                    self.auto_loop_vars.truncate(fe_auto_len);
                    self.restore_loop_vars(&fe_saved);
                    if !self.return_flag && self.disable_target.is_none() {
                        self.break_flag = false;
                    }
                    return;
                }
                if let Some(var) = vars.first().and_then(|v| v.as_ref()) {
                    // A queue / dynamic array carries an authoritative
                    // `<name>.size` shadow and is DENSE: iterate the
                    // logical range [0, size). Scanning the raw signal
                    // keys instead would visit stale elements left
                    // behind when the queue shrank (e.g. a reassigned
                    // `obj.q = {…}` that dropped its tail) — those keys
                    // linger in the `signals` map past the logical size
                    // and produce phantom iterations / off-by-one index
                    // counts. Only TRUE associative arrays (sparse, no
                    // `.size` shadow) fall through to the key-scan.
                    let keys: Vec<String>;
                    let is_str;
                    let mut past_end_sentinel: Option<i64> = None;
                    if let Some((lo, hi, _)) =
                        self.array_bounds_opt(&an).filter(|&(lo, hi, _)| {
                            hi >= lo
                                && !self.has_dynamic_array(&an)
                                && !self.has_assoc_entry(&an)
                        })
                    {
                        // §12.7.3: a FIXED class-member array iterates its
                        // declared range, left bound first (`[3:1]`: 3, 2, 1),
                        // whatever stray `.size` a whole-array write left.
                        let desc = self.is_descending_array(&an);
                        keys = (0..=(hi - lo))
                            .map(|k| if desc { hi - k } else { lo + k }.to_string())
                            .collect();
                        is_str = false;
                        // §12.7.3 + §9.3.2 (reference-verified): a delayed
                        // forked child reading the loop index sees the
                        // one-past-end loop-exit value (3 from `int arr[3]`
                        // or `int arr[5:4]`), not the last visited index —
                        // matching how a `for`-init variable's step
                        // overshoots its bound. Leave that sentinel in the
                        // loop frame (before restore unwinds it) so
                        // `sync_parent_frames_to_fork_children` pushes it into
                        // parked children.
                        past_end_sentinel = Some(if desc { lo - 1 } else { hi + 1 });
                    } else if let Some(sz) = self.seq_size_opt(&an) {
                        keys = (0..sz).map(|i| i.to_string()).collect();
                        is_str = false;
                    } else {
                        // An assoc-of-collections member (e.g. `bq_t all[int]`)
                        // stores elements as `all[5][0]` etc. — the helper
                        // extracts the key up to the FIRST `]` and dedups so
                        // multiple sub-elements don't each produce a phantom
                        // key.
                        let (ks, str_keys) = self.foreach_member_keys(&an);
                        keys = ks;
                        is_str = str_keys;
                    }
                    self.widths.insert(var.name.clone(), 32);
                    // §7.8.2: the loop variable takes the AA's index
                    // type (width + signedness) so a signed/narrowed
                    // key (e.g. shortint -3) keeps its value instead
                    // of a failed u64 parse clobbering it to 0.
                    let (kw, ks_sign) = self.assoc_index_width_for(&an).unwrap_or((32, false));
                    self.widths.insert(var.name.clone(), kw);
                    let var_scope = (!an.contains('#'))
                        .then(|| an.rsplit_once('.').map(|(scope, _)| scope.to_string()))
                        .flatten();
                    for key in keys {
                        if self.finished {
                            break;
                        }
                        let kv = if is_str {
                            Self::name_key_value(&key)
                        } else if kw > 64 {
                            // Wide numeric keys are keyed by hex digits.
                            Value::from_str_radix(&key, 16, kw)
                        } else if ks_sign {
                            let mut v = Value::from_u64(key.parse::<i64>().unwrap_or(0) as u64, kw);
                            v.is_signed = true;
                            v
                        } else {
                            // §7.9 + §7.8.2: SIGNED parse (negative keys
                            // must not collapse to 0) at the DECLARED
                            // index width/signedness.
                            let mut v = Value::from_u64(key.parse::<i64>().unwrap_or(0) as u64, kw);
                            v.is_signed = ks_sign;
                            v
                        };
                        if !self.bind_struct_loop_key(&an, var, &key) {
                            self.set_loop_var_aliased(var_scope.as_deref(), &var.name, kv);
                        }
                        self.continue_flag = false;
                        *iterations = iterations.saturating_add(1);
                        self.exec_statement(body);
                        // `continue` is per-iteration (clear it); a
                        // `break`/`return` (both set break_flag) exits
                        // the loop and propagates — do NOT clear it.
                        if self.break_flag {
                            break;
                        }
                        self.continue_flag = false;
                    }
                    // Leave the loop-index past-end sentinel in the loop frame
                    // so a parked fork child reading the index (reference-
                    // verified §9.3.2 live-enclosing semantics) sees the
                    // loop-exit value rather than the last visited index.
                    if let (Some(n), Some(sentinel)) =
                        (vars.first().and_then(|v| v.as_ref()), past_end_sentinel)
                    {
                        let mut sv = Self::signed_loop_val(sentinel);
                        sv.is_signed = ks_sign;
                        self.set_loop_var_aliased(var_scope.as_deref(), &n.name, sv);
                    }
                }
                self.auto_loop_vars.truncate(fe_auto_len);
                self.restore_loop_vars(&fe_saved);
                // A `break` inside the loop consumed the loop exit.
                // Only a `return` (return_flag) should propagate to
                // the enclosing function body (IEEE 1800-2023 §12.8) —
                // and a `disable` (§9.6.2), which unwinds to the block or
                // task it names: consuming it as a `break` finished the
                // disabled task's remaining statements and left the target
                // set for an unrelated later loop to trip over.
                if !self.return_flag && self.disable_target.is_none() {
                    self.break_flag = false;
                }
                return;
            }
        }
        if let ExprKind::Ident(hier) = &array.kind {
            let mut name = self.resolve_hier_name(hier);
            // Packed multi-dimensional CLASS property (`foreach (c.d[i, j])`
            // over `bit [6:0] [4:0][1:0] d`): the geometry lives on the
            // class type, not in the module-level packed tables.
            let mut prop_packed_dims: Option<Vec<(i64, i64)>> = None;
            // A subroutine-LOCAL queue/dyn array lives under its
            // per-process rename — and shadows any same-named class
            // member (§8.10). Without this, `foreach (pp[j])` over a
            // local queue inside a class method iterated ZERO times
            // (UVM's get_full_hdl_path parent_paths loop, so every
            // backdoor access lost its hdl path).
            if let Some(rn) = self.dyn_name_lookup(&name) {
                name = std::borrow::Cow::Owned(rn.to_string());
            } else {
                let spec_key = self.spec_static_coll_key(&name);
                if let std::borrow::Cow::Owned(k) = spec_key {
                    name = std::borrow::Cow::Owned(k);
                } else if let Some(scoped) = self.instance_assoc_member(&name) {
                    name = std::borrow::Cow::Owned(scoped);
                }
            }
            // §8.9, §7.4.5: `foreach (Cls::m[i, j])` over a multi-dimensional
            // static array iterates the declaring class's shared store.
            if let Some(key) = self.static_fixed_key_from_hier(hier)
                && self.has_array_2d_or_nd(&key)
            {
                name = std::borrow::Cow::Owned(key);
            }
            // §12.7.3: a declared collection of collections (see the
            // member arm).
            if vars.len() >= 2 && self.foreach_shaped(&name, vars, body, iterations) {
                self.auto_loop_vars.truncate(fe_auto_len);
                self.restore_loop_vars(&fe_saved);
                if !self.return_flag && self.disable_target.is_none() {
                    self.break_flag = false;
                }
                return;
            }
            // §7.8, §12.7.3: a multi-variable `foreach` over an
            // associative array of associative arrays (see the member arm).
            if vars.len() >= 2 && self.is_associative_array(&name) && self.is_assoc_of_assoc(&name)
            {
                let an = name.into_owned();
                self.foreach_assoc_levels(&an, &an, vars, 0, body, iterations);
                self.auto_loop_vars.truncate(fe_auto_len);
                self.restore_loop_vars(&fe_saved);
                if !self.return_flag && self.disable_target.is_none() {
                    self.break_flag = false;
                }
                return;
            }
            // `foreach (obj.member[i, j])` over a FIXED array
            // property: the hier name resolves under the VARIABLE
            // scope ("o.g2"), but the per-instance shape tables key
            // the storage `<handle>#g2` — so every dims lookup below
            // missed, none of the multi-var arms ran, and the loop
            // collapsed to a SINGLE iteration (a 1-D member survived
            // only via a later element-key scan).
            if hier.path.len() >= 2
                && hier.path.iter().all(|s| s.selects.is_empty())
                && !self.has_array_entry(&*name)
                && !self.has_array_2d_or_nd(&*name)
                && !self.has_dynamic_array(&*name)
                && !self.is_associative_array(&name)
            {
                let obj = hier.path[0].name.name.clone();
                let mut h = if obj == "this" || obj == "super" {
                    self.this_stack.last().copied().flatten()
                } else {
                    self.eval_ident_handle(&obj)
                };
                // Middle segments are handle-valued properties
                // (`o.sub.g` — follow `sub` on o's heap instance).
                for seg in &hier.path[1..hier.path.len() - 1] {
                    h = h.filter(|&x| x != 0).and_then(|x| {
                        self.heap
                            .get(x)
                            .and_then(|o| o.as_ref())
                            .and_then(|i| i.read_prop(&seg.name.name))
                            .and_then(|v| v.to_u64())
                            .map(|v| v as usize)
                    });
                }
                if let Some(h) = h.filter(|&h| h != 0) {
                    let scoped = format!(
                        "{}#{}",
                        h,
                        hier.path.last().map(|s| s.name.name.as_str()).unwrap_or("")
                    );
                    if self.has_array_entry(&scoped) || self.has_array_2d_or_nd(&scoped) {
                        name = std::borrow::Cow::Owned(scoped);
                    } else if let Some(pd) = self.class_prop_packed_dims_min1(
                        h,
                        hier.path.last().map(|s| s.name.name.as_str()).unwrap_or(""),
                    ) {
                        if pd.len() >= vars.len() {
                            prop_packed_dims = Some(pd);
                        }
                    }
                }
            }
            // Same geometry for a bare property name inside a method
            // (`foreach (d[i, j])` with `this` implied).
            if prop_packed_dims.is_none()
                && hier.path.len() == 1
                && hier.path[0].selects.is_empty()
                && self.foreach_dims(&name).is_none()
                && !self.module.packed_full_dims.contains_key(&*name)
            {
                if let Some(h) = self
                    .this_stack
                    .last()
                    .copied()
                    .flatten()
                    .filter(|&h| h != 0)
                {
                    // §12.7.3: a LONE packed dimension counts too (`bit [15:0]
                    // row; foreach (row[i])` iterates 16 times) — the width
                    // fallback below would otherwise size the loop from a
                    // same-named module/package variable, or to 1.
                    if let Some(pd) = self.class_prop_packed_dims_min1(h, &hier.path[0].name.name) {
                        if pd.len() >= vars.len() {
                            prop_packed_dims = Some(pd);
                        }
                    }
                }
            }
            // §12.7.3, §7.2.1: `foreach (frame.lanes[k])` over a packed-array
            // member of a packed-struct class property iterates the member's
            // packed dimensions.
            if prop_packed_dims.is_none()
                && hier.path.len() >= 2
                && hier.path[..hier.path.len() - 1]
                    .iter()
                    .any(|s| self.struct_prop_name_possible(&s.name.name))
                && let Some(pd) = self.struct_member_packed_dims(array)
                && pd.len() >= vars.len()
            {
                prop_packed_dims = Some(pd);
            }
            // A bare array name inside a SUBMODULE process resolves
            // under the process's instance scope ("u_s.mem"), like
            // reads/writes already do — otherwise the collection
            // lookups all miss and the foreach body never runs.
            if !self.has_array_entry(&*name)
                && !self.has_array_2d_or_nd(&*name)
                && !self.has_dynamic_array(&*name)
                && !self.is_associative_array(&name)
            {
                if let Some(scoped) = self.hint_scoped(&name) {
                    if self.has_array_entry(&scoped)
                        || self.has_array_2d_or_nd(&scoped)
                        || self.has_dynamic_array(&scoped)
                        || self.is_associative_array(&scoped)
                    {
                        name = std::borrow::Cow::Owned(scoped);
                    }
                }
            }
            // The hint above is only installed while a PROCESS runs. A
            // `foreach` inside an `always_comb` is evaluated from the
            // settle path with NO hint, so a bare name in a submodule
            // stayed unscoped, `foreach_dims` returned None and the loop
            // body never ran — the array kept its X. Fall back to a
            // UNIQUE suffix match: accept `<scope>.m` only when exactly
            // one registered array ends that way, so this can never pick
            // between same-named arrays in sibling instances.
            if !self.has_array_entry(&*name)
                && !self.has_array_2d_or_nd(&*name)
                && !self.has_dynamic_array(&*name)
                && !self.is_associative_array(&name)
                && !name.contains('.')
            {
                let suffix = format!(".{}", name);
                let mut hit: Option<String> = None;
                let mut many = false;
                for k in self
                    .module
                    .arrays
                    .keys()
                    .chain(self.module.arrays_2d.keys())
                    .chain(self.module.arrays_nd.keys())
                {
                    if let Some(prefix) = k.strip_suffix(&suffix) {
                        // §7.2, §12.7.3 (#1817): a struct variable's array
                        // member (`mi.idx`, `ma[0].idx`, nested `mo.in.deep`,
                        // `u.mo.in.deep`) has a declared variable as a prefix
                        // segment — never match it for a bare module vector.
                        // A submodule instance (`u.mem`) is not in
                        // `var_decl_types` and still matches.
                        let mut is_var_prefix =
                            self.module.var_decl_types.contains_key(prefix);
                        if !is_var_prefix {
                            let mut acc = String::with_capacity(prefix.len());
                            for seg in prefix.split('.') {
                                if !acc.is_empty() {
                                    acc.push('.');
                                }
                                acc.push_str(seg.split('[').next().unwrap_or(seg));
                                if self.module.var_decl_types.contains_key(acc.as_str()) {
                                    is_var_prefix = true;
                                    break;
                                }
                            }
                        }
                        if is_var_prefix {
                            continue;
                        }
                        if hit.is_some() {
                            many = true;
                            break;
                        }
                        hit = Some(k.clone());
                    }
                }
                if let (Some(k), false) = (hit, many) {
                    name = std::borrow::Cow::Owned(k);
                }
            }
            // The array's instance prefix ("u_s" from "u_s.mem") —
            // loop vars are ALSO bound under it (see
            // set_loop_var_aliased).
            let var_scope: Option<String> = name.rsplit_once('.').map(|(p, _)| p.to_string());
            // §12.7.3 over an unpacked-struct MEMBER array with no
            // registered shape — a member of a subroutine-local or formal
            // struct (`foreach (r.mm[i, j])` in a function). Its dimensions
            // come from the member declaration, iterated left bound to
            // right bound.
            if name.contains('.')
                && self.struct_root_possible(name.split(['.', '[']).next().unwrap_or(""))
                && self.foreach_dims(&name).is_none()
                && !self.has_dynamic_array(&*name)
                && !self.is_associative_array(&name)
            {
                if let Some((_, Some(lists))) = self.flat_path_type(&name) {
                    if vars.len() <= lists.len() {
                        let n = vars.len();
                        let dims: Vec<(i64, i64)> = lists[..n]
                            .iter()
                            .map(|l| {
                                let (a, b) = (l[0], l[l.len() - 1]);
                                (a.min(b), a.max(b))
                            })
                            .collect();
                        let descs: Vec<bool> =
                            lists[..n].iter().map(|l| l[0] > l[l.len() - 1]).collect();
                        self.exec_foreach_nested_dir(
                            &dims,
                            vars,
                            body,
                            None,
                            Some(&descs),
                            iterations,
                        );
                        self.auto_loop_vars.truncate(fe_auto_len);
                        self.restore_loop_vars(&fe_saved);
                        if !self.return_flag && self.disable_target.is_none() {
                            self.break_flag = false;
                        }
                        return;
                    }
                }
            }
            // IEEE 1800-2017 §12.7.3: one loop variable per leading
            // dimension — `foreach (m[i, j])`. A null entry (`m[, j]`)
            // skips that dimension. Only `vars[0]` was ever bound, so
            // `j` stayed X and the loop ran over the first dim alone.
            // §12.7.3: `foreach (m[i])` with FEWER index vars than
            // dims iterates the FIRST dimension fully — the 1-var
            // fallbacks below sized a 2-D fixed array wrong (one
            // iteration).
            if vars.len() == 1
                && !self.has_dynamic_array(&*name)
                && !self.is_associative_array(&name)
            {
                if let Some(dims) = self.foreach_dims(&name) {
                    if dims.len() >= 2 {
                        let descs = self.foreach_unpacked_descs(&name, 1);
                        self.exec_foreach_nested_dir(
                            &dims[..1],
                            vars,
                            body,
                            None,
                            Some(&descs),
                            iterations,
                        );
                        self.auto_loop_vars.truncate(fe_auto_len);
                        self.restore_loop_vars(&fe_saved);
                        if !self.return_flag && self.disable_target.is_none() {
                            self.break_flag = false;
                        }
                        return;
                    }
                }
            }
            if vars.len() >= 2 {
                // §12.7.3: the loop variables map onto the array's
                // dimensions left to right, unpacked first, then
                // packed. A PURELY packed array (`u7_t [4:0][1:0] a`,
                // `bit [6:0][4:0][1:0] b`) has no unpacked shape, so
                // `foreach_dims` is None; that used to fall through to
                // the single-dimension path and iterate one packed
                // dimension with every other variable x. Start from an
                // empty shape and let the packed dimensions supply
                // every variable.
                let purely_packed = prop_packed_dims.is_some()
                    || (self.foreach_dims(&name).is_none()
                        && !self.has_dynamic_array(&*name)
                        && !self.is_associative_array(&name)
                        && self
                            .module
                            .packed_full_dims
                            .get(&*name)
                            .is_some_and(|d| d.len() >= vars.len()));
                let start_dims = if purely_packed {
                    Some(Vec::new())
                } else {
                    self.foreach_dims(&name)
                };
                if let Some(mut dims) = start_dims {
                    // A dynamic outer dimension (`T a[][16]`) is backed
                    // by a fixed 64-slot buffer; iterate only the
                    // CURRENT size, like the 1-var dynamic path below.
                    if self.has_dynamic_array(&*name) {
                        let sz = self.get_queue_size(&name) as i64;
                        dims[0] = (0, sz - 1);
                    }
                    // §12.7.3: loop vars BEYOND the unpacked dimensions
                    // iterate the element's PACKED dimensions — `foreach
                    // (array[i,j])` on `logic [1:0][7:0] array[0:3]`
                    // iterates j over the [1:0] packed dim. Use the
                    // packed dimension STRUCTURE (`packed_full_dims`,
                    // outermost first) rather than the flattened element
                    // width, so multi-packed-dim elements and non-zero /
                    // negative / descending packed ranges iterate the
                    // correct index set (each dim normalized to
                    // ascending for the odometer). Fall back to the
                    // flat width only for a lone packed dim we did not
                    // record (e.g. a bare `reg [W-1:0]` element).
                    let mut descs: Vec<bool> = if purely_packed {
                        Vec::new()
                    } else {
                        self.foreach_unpacked_descs(&name, dims.len())
                    };
                    if dims.len() < vars.len() {
                        if let Some(pdims) = prop_packed_dims
                            .as_deref()
                            .or_else(|| self.module.packed_full_dims.get(&*name).map(|d| d.as_slice()))
                        {
                            for &(l, r) in pdims.iter() {
                                if dims.len() >= vars.len() {
                                    break;
                                }
                                // §12.7.3: left→right — a packed
                                // [3:0] dim iterates 3,2,1,0.
                                dims.push((l.min(r), l.max(r)));
                                descs.push(l > r);
                            }
                        } else if dims.len() + 1 == vars.len() {
                            let ew = self.array_bounds_opt(&*name)
                                .map(|(_, _, w)| w)
                                .or_else(|| self.array_2d_opt(&*name).map(|(_, _, w)| w))
                                .or_else(|| self.array_nd_opt(&*name).map(|(_, w)| w));
                            if let Some(w) = ew.filter(|&w| w > 1) {
                                dims.push((0, w as i64 - 1));
                                // §12.7.3 left→right: an unrecorded
                                // lone packed dim is `[w-1:0]` unless
                                // the ascending map says otherwise.
                                descs.push(!self.module.ascending_packed.contains_key(&*name));
                            }
                        }
                    }
                    if dims.len() >= vars.len() {
                        descs.resize(vars.len().max(descs.len()), false);
                        self.exec_foreach_nested_dir(
                            &dims[..vars.len()],
                            vars,
                            body,
                            var_scope.as_deref(),
                            Some(&descs[..vars.len()]),
                            iterations,
                        );
                        self.auto_loop_vars.truncate(fe_auto_len);
                        self.restore_loop_vars(&fe_saved);
                        if !self.return_flag && self.disable_target.is_none() {
                            self.break_flag = false;
                        }
                        return;
                    }
                }
                // §12.7.3 / §7.9.1: `foreach (all[outer, inner])` over
                // an ASSOCIATIVE ARRAY OF QUEUES (`T all[key][$]`, e.g.
                // array precedence sorting). The outer
                // var walks the sparse assoc keys (ascending for an
                // integer-keyed array), the inner var walks each key's
                // queue [0, size); higher cardinality (inner) changes
                // fastest. `foreach_dims` returns None for a sparse
                // assoc, so without this the 2-var form fell through to
                // the 1-var scan below and only ever bound `outer` —
                // `inner` stayed at its last value and the body ran
                // once per key (losing the queue elements).
                if self.is_associative_array(&name) {
                    let akeys = self.assoc_top_level_keys(&name);
                    let is_assoc_of_queue = !akeys.is_empty()
                        && akeys.iter().all(|k| {
                            let qn = format!("{}[{}]", name, k);
                            self.has_dynamic_array(&qn)
                                || self.sig_contains_key(&format!("{}.size", qn))
                        });
                    if is_assoc_of_queue {
                        let ov = vars[0].as_ref().map(|v| v.name.clone());
                        let iv = vars[1].as_ref().map(|v| v.name.clone());
                        if let Some(n) = &ov {
                            self.widths.insert(n.clone(), 32);
                        }
                        if let Some(n) = &iv {
                            self.widths.insert(n.clone(), 32);
                        }
                        let is_str = self
                            .module
                            .associative_arrays
                            .get(&*name)
                            .copied()
                            .unwrap_or(false);
                        let mut akeys = akeys;
                        self.sort_struct_loop_keys(&name, &mut akeys);
                        'akeys: for key in &akeys {
                            let qn = format!("{}[{}]", name, key);
                            let inner = self.get_queue_size(&qn);
                            for j in 0..inner {
                                if self.finished {
                                    break 'akeys;
                                }
                                if let Some(n) = &ov
                                    && !vars[0]
                                        .as_ref()
                                        .is_some_and(|v| self.bind_struct_loop_key(&name, v, key))
                                {
                                    let kv = if is_str {
                                        Self::name_key_value(key)
                                    } else {
                                        let mut v = Value::from_u64(
                                            key.parse::<i64>().unwrap_or(0) as u64,
                                            32,
                                        );
                                        v.is_signed = true;
                                        v
                                    };
                                    self.set_loop_var_aliased(var_scope.as_deref(), n, kv);
                                }
                                if let Some(n) = &iv {
                                    self.set_loop_var_aliased(
                                        var_scope.as_deref(),
                                        n,
                                        Self::signed_loop_val(j as i64),
                                    );
                                }
                                self.continue_flag = false;
                                *iterations = iterations.saturating_add(1);
                                self.exec_statement(body);
                                if self.break_flag {
                                    break 'akeys;
                                }
                                self.continue_flag = false;
                            }
                        }
                        self.auto_loop_vars.truncate(fe_auto_len);
                        self.restore_loop_vars(&fe_saved);
                        if !self.return_flag && self.disable_target.is_none() {
                            self.break_flag = false;
                        }
                        return;
                    }
                }
            }
            if let Some(var) = vars.first().and_then(|v| v.as_ref()) {
                self.widths.insert(var.name.clone(), 32);
                if self.string_signals.contains(&*name)
                    // A QUEUE/dyn array OF STRINGS is in
                    // `string_signals` too (so its elements render as
                    // strings) — but foreach over it walks ELEMENTS,
                    // not characters. Without this exclusion a
                    // `string pp[$]` in a class method iterated zero
                    // times (UVM get_full_hdl_path's parent_paths
                    // loop — every backdoor access lost its path).
                    && !self.has_dynamic_array(&*name)
                    && !self.is_associative_array(&name)
                    && !self.has_array_entry(&*name)
                    && !self.has_array_2d_or_nd(&*name)
                {
                    // foreach over a STRING iterates its characters
                    // [0..len) by CONTENT length, and must be checked
                    // BEFORE any collection-array arm: a string name can
                    // carry a stale collection-name registration (width
                    // 2, e.g. module.arrays[value] == (0,-1,1)) that
                    // would otherwise send it through the fixed-array
                    // arm iterating 2 instead of the true character
                    // count, truncating UVM's `pack_string` by 8 bytes.
                    //
                    // A QUEUE / DYNAMIC / ASSOC ARRAY OF STRINGS
                    // (`string q[$]`, `string m[int]`) is NOT a scalar
                    // string: `string_signals` holds the collection name
                    // but the loop must iterate its ELEMENTS, not its
                    // characters — treating it as a string here left
                    // `foreach (name_order[k])` over uvm's string queue
                    // of field names with zero iterations, so config was
                    // never applied (`string_signals` won because the
                    // collection-carried registration; the char count
                    // of the unbuilt queue was 0).
                    let len = self.eval_expr(array).sv_string_len() as u64;
                    for i in 0..len {
                        if self.finished {
                            break;
                        }
                        self.set_loop_var_aliased(
                            var_scope.as_deref(),
                            &var.name,
                            Self::signed_loop_val(i as i64),
                        );
                        self.continue_flag = false;
                        *iterations = iterations.saturating_add(1);
                        self.exec_statement(body);
                        if self.break_flag {
                            break;
                        }
                        self.continue_flag = false;
                    }
                } else if self.is_associative_array(&name) {
                    // §7.8.2: the loop variable takes the AA's index
                    // type (width + signedness). Use native typed keys from
                    // `assoc_tables` when populated so full-range unsigned 64b,
                    // signed >64b, wildcard, and unpacked-struct keys work
                    // without truncation or string parsing.
                    let (kw, ks_sign) = self.assoc_index_width_for(&name).unwrap_or((32, false));
                    let struct_dt = self.assoc_struct_key_type(&name);
                    let typed_keys: Option<Vec<super::assoc_store::AssocKey>> = self
                        .assoc_table(&*name)
                        .filter(|t| !t.entries.is_empty())
                        .map(|t| t.entries.keys().cloned().collect());
                    if let Some(tkeys) = typed_keys {
                        self.widths.insert(var.name.clone(), kw);
                        for key in tkeys {
                            if self.finished {
                                break;
                            }
                            if let Some(dt) = &struct_dt {
                                self.bind_struct_loop_key_as(&name, var, &key, dt);
                            } else {
                                let kv = key.to_value(kw, ks_sign);
                                self.set_loop_var_aliased(var_scope.as_deref(), &var.name, kv);
                            }
                            self.continue_flag = false;
                            *iterations = iterations.saturating_add(1);
                            self.exec_statement(body);
                            if self.break_flag {
                                break;
                            }
                            self.continue_flag = false;
                        }
                    } else {
                        self.widths.insert(var.name.clone(), kw);
                        let prefix = format!("{}[", name);
                        let mut keys: Vec<String> = self
                            .signals
                            .elem_keys_with_prefix(&prefix)
                            .filter_map(|k| {
                                let rest = k.strip_prefix(prefix.as_str())?;
                                Self::assoc_first_key_seg(rest).map(|s| s.to_string())
                            })
                            .collect();
                        Self::sort_name_keys(&mut keys);
                        keys.dedup();
                        let is_str = self
                            .module
                            .associative_arrays
                            .get(&*name)
                            .copied()
                            .unwrap_or(false)
                            || self.is_string_keyed_array(&name);
                        if is_str {
                            Self::sort_name_keys(&mut keys);
                        } else {
                            Self::sort_int_keys(&mut keys, kw > 64);
                        }
                        self.sort_struct_loop_keys(&name, &mut keys);
                        for key in keys {
                            if self.finished {
                                break;
                            }
                            if !self.bind_struct_loop_key(&name, var, &key) {
                                let kv = if is_str {
                                    Self::name_key_value(&key)
                                } else if kw > 64 {
                                    Value::from_str_radix(&key, 16, kw)
                                } else {
                                    let mut v =
                                        Value::from_u64(key.parse::<i64>().unwrap_or(0) as u64, kw);
                                    v.is_signed = ks_sign;
                                    v
                                };
                                self.set_loop_var_aliased(var_scope.as_deref(), &var.name, kv);
                            }
                            self.continue_flag = false;
                            *iterations = iterations.saturating_add(1);
                            self.exec_statement(body);
                            if self.break_flag {
                                break;
                            }
                            self.continue_flag = false;
                        }
                    }
                } else if self.has_dynamic_array(&*name)
                    || self.is_per_spec_dynamic_static(&name)
                {
                    // Queue / dynamic array: iterate 0..current size.
                    let size = self.get_queue_size(&name);
                    for i in 0..size {
                        if self.finished {
                            break;
                        }
                        self.set_loop_var_aliased(
                            var_scope.as_deref(),
                            &var.name,
                            Self::signed_loop_val(i as i64),
                        );
                        self.continue_flag = false;
                        *iterations = iterations.saturating_add(1);
                        self.exec_statement(body);
                        // `continue` is per-iteration (clear it); a
                        // `break`/`return` (both set break_flag) exits
                        // the loop and propagates — do NOT clear it.
                        if self.break_flag {
                            break;
                        }
                        self.continue_flag = false;
                    }
                } else if let Some((lo, hi, _)) = self.array_bounds_opt(&*name) {
                    // Fixed unpacked array: iterate its declared index range.
                    let descending = self.is_descending_array(&*name);
                    let mut idx = lo;
                    while idx <= hi {
                        if self.finished {
                            break;
                        }
                        let v = if descending { hi - (idx - lo) } else { idx };
                        self.set_loop_var_aliased(
                            var_scope.as_deref(),
                            &var.name,
                            Self::signed_loop_val(v),
                        );
                        self.continue_flag = false;
                        *iterations = iterations.saturating_add(1);
                        self.exec_statement(body);
                        // `continue` is per-iteration (clear it); a
                        // `break`/`return` (both set break_flag) exits
                        // the loop and propagates — do NOT clear it.
                        if self.break_flag {
                            break;
                        }
                        self.continue_flag = false;
                        idx += 1;
                    }
                    // §12.7.3 + §9.3.2 (reference-verified): a delayed
                    // forked child reading the loop index sees the
                    // one-past-end loop-exit value (3 from `int arr[3]`
                    // or `int arr[5:4]`), not the last visited index —
                    // exactly as a `for`-init variable's step overshoots
                    // its bound. Leave that sentinel in the loop frame
                    // (before `restore_loop_vars` unwinds it) so
                    // `sync_parent_frames_to_fork_children` pushes it into
                    // parked children.
                    if !self.finished && !self.break_flag && !self.return_flag {
                        let sentinel = if descending { lo - 1 } else { hi + 1 };
                        self.set_loop_var_aliased(
                            var_scope.as_deref(),
                            &var.name,
                            Self::signed_loop_val(sentinel),
                        );
                    }
                } else if self.string_signals.contains(&*name) {
                    // foreach over a string iterates its characters
                    // [0..len). Use the CONTENT length: a string is held
                    // in a fixed-width container (e.g. 1024 bits), so
                    // `width/8` is the container size (128), not the
                    // string length — the loop ran 128 times over "hi".
                    let len = self.eval_expr(array).sv_string_len() as u64;
                    for i in 0..len {
                        if self.finished {
                            break;
                        }
                        self.set_loop_var_aliased(
                            var_scope.as_deref(),
                            &var.name,
                            Self::signed_loop_val(i as i64),
                        );
                        self.continue_flag = false;
                        *iterations = iterations.saturating_add(1);
                        self.exec_statement(body);
                        if self.break_flag {
                            break;
                        }
                        self.continue_flag = false;
                    }
                } else if let Some(&(l, r)) = prop_packed_dims
                    .as_ref()
                    .and_then(|d| d.first())
                    .or_else(|| {
                        self.module
                            .packed_full_dims
                            .get(&*name)
                            .and_then(|d| d.first())
                    })
                {
                    // §12.7.3 (measured): a MULTI-packed-dim vector
                    // (`logic [3:0][7:0] w`) iterates its OUTERMOST
                    // packed dimension (4 iterations, not 32 bits),
                    // left→right — [3:0] visits 3,2,1,0. A class
                    // property of that shape, or a packed array of
                    // packed structs (`cand_t [0:2] c`, §7.4.1), too:
                    // it has no module-scope dimension record (#928).
                    // A LONE packed dimension (`logic [4:7] vec`) walks
                    // its declared bit labels 4..7 rather than 0..width-1
                    // (§10.3.3 — the width fallback below would size a
                    // `[4:7]`/`[7:4]` vector with the wrong index set).
                    let n = (l - r).abs() + 1;
                    let step: i64 = if l >= r { -1 } else { 1 };
                    let mut idx = l;
                    for _ in 0..n {
                        if self.finished {
                            break;
                        }
                        self.set_loop_var_aliased(
                            var_scope.as_deref(),
                            &var.name,
                            Self::signed_loop_val(idx),
                        );
                        self.continue_flag = false;
                        *iterations = iterations.saturating_add(1);
                        self.exec_statement(body);
                        if self.break_flag {
                            break;
                        }
                        self.continue_flag = false;
                        idx += step;
                    }
                } else {
                    // §12.7.3: a formal's live value has the callee's width,
                    // including class-specialized bounds. It shadows any
                    // module signal or stale width entry with the same name.
                    let size = self
                        .local_stack
                        .iter()
                        .rev()
                        .find_map(|frame| frame.get(&*name).map(|v| v.width))
                        .or_else(|| self.lookup_signal_width(&name))
                        .unwrap_or(1) as u64;
                    for i in 0..size {
                        if self.finished {
                            break;
                        }
                        self.set_loop_var_aliased(
                            var_scope.as_deref(),
                            &var.name,
                            Self::signed_loop_val(i as i64),
                        );
                        self.continue_flag = false;
                        *iterations = iterations.saturating_add(1);
                        self.exec_statement(body);
                        // `continue` is per-iteration (clear it); a
                        // `break`/`return` (both set break_flag) exits
                        // the loop and propagates — do NOT clear it.
                        if self.break_flag {
                            break;
                        }
                        self.continue_flag = false;
                    }
                }
            }
        }
        self.auto_loop_vars.truncate(fe_auto_len);
        self.restore_loop_vars(&fe_saved);
        if !self.return_flag && self.disable_target.is_none() {
            self.break_flag = false;
        }
    }

    /// Extract the leaf member name of a dotted/member `foreach` target,
    /// including selected elements of struct array members (`nm.names[1]`,
    /// `h.grid[1]`). Single-segment arrays (`q[k]`) return `None`.
    fn foreach_member_leaf(mut array: &Expression) -> Option<&str> {
        while let ExprKind::Index { expr, .. } = &array.kind {
            array = expr;
        }
        match &array.kind {
            ExprKind::MemberAccess(bx_member_access1) => { let member = &bx_member_access1.member; Some(member.name.as_str()) },
            ExprKind::Ident(h) if h.path.len() >= 2 => {
                Some(h.path.last().unwrap().name.name.as_str())
            }
            _ => None,
        }
    }

    /// Rebuild a `foreach` array expression into value-expression form so
    /// leading `this`, intermediate selects (`ha[1].s`, `ma[1].txt`), and
    /// dotted member chains evaluate identically to expression reads.
    fn foreach_array_value_expr(&self, array: &Expression) -> Expression {
        match &array.kind {
            ExprKind::Ident(h) => {
                if h.path.len() == 1 && h.path[0].selects.is_empty() {
                    return array.clone();
                }
                let span = array.span;
                let mut seg0 = h.path[0].clone();
                let sel0 = std::mem::take(&mut seg0.selects);
                let mut cur = if h.root.is_none() && seg0.name.name == "this" {
                    Expression::new(ExprKind::This, span)
                } else {
                    let mut h0 = h.clone();
                    h0.path = vec![seg0];
                    h0.cached_signal_id = crate::ast::cache::SignalCache::new(None);
                    h0.cached_resolved_name = crate::ast::cache::NameCache::new();
                    h0.bound = crate::ast::binding::Bound::UNSET;
                    Expression::new(ExprKind::Ident(Box::new(*h0)), span)
                };
                for ix in sel0 {
                    cur = Expression::new(
                        ExprKind::Index {
                            expr: Box::new(cur),
                            index: Box::new(ix),
                        },
                        span,
                    );
                }
                for seg in &h.path[1..] {
                    cur = Expression::new(
                        ExprKind::MemberAccess(Box::new(MemberAccessData {
                            expr: Box::new(cur),
                            member: seg.name.clone(),
                            scoped: false,
                        })),
                        span,
                    );
                    for ix in &seg.selects {
                        cur = Expression::new(
                            ExprKind::Index {
                                expr: Box::new(cur),
                                index: Box::new(ix.clone()),
                            },
                            span,
                        );
                    }
                }
                cur
            }
            ExprKind::MemberAccess(bx_member_access2) => { let (expr, member) = (&bx_member_access2.expr, &bx_member_access2.member); Expression::new(
                ExprKind::MemberAccess(Box::new(MemberAccessData {
                    scoped: bx_member_access2.scoped,
                    expr: Box::new(self.foreach_array_value_expr(expr)),
                    member: member.clone(),
                })),
                array.span,
            ) },
            ExprKind::Index { expr, index } => Expression::new(
                ExprKind::Index {
                    expr: Box::new(self.foreach_array_value_expr(expr)),
                    index: index.clone(),
                },
                array.span,
            ),
            _ => array.clone(),
        }
    }

    /// Build `recv[k0][k1]...` with literal index expressions so reading a
    /// string element does not depend on loop-variable name lookup.
    fn foreach_string_elem_expr(&self, base: &Expression, keys: &[(&str, bool)]) -> Expression {
        let span = base.span;
        let mut cur = self.foreach_array_value_expr(base);
        for &(k, is_str) in keys {
            let ix = if is_str {
                Expression::new(ExprKind::StringLiteral(k.to_string()), span)
            } else {
                let n = k.parse::<i64>().unwrap_or(0);
                let lit = |u: u128| {
                    Expression::new(
                        ExprKind::Number(Box::new(crate::ast::expr::NumberLiteral::Integer {
                            size: None,
                            signed: true,
                            base: crate::ast::expr::NumberBase::Decimal,
                            value: u.to_string(),
                            cached_val: Default::default(),
                        })),
                        span,
                    )
                };
                if n < 0 {
                    Expression::new(
                        ExprKind::Unary {
                            op: crate::ast::expr::UnaryOp::Minus,
                            operand: Box::new(lit(n.unsigned_abs() as u128)),
                        },
                        span,
                    )
                } else {
                    lit(n as u128)
                }
            };
            cur = Expression::new(
                ExprKind::Index {
                    expr: Box::new(cur),
                    index: Box::new(ix),
                },
                span,
            );
        }
        cur
    }

    /// Look up the declared type and unpacked dimensions of property `prop` on
    /// class `cn` (walking `extends`), including collection properties as
    /// unsized dimensions so selects along a chain can consume them.
    fn foreach_class_prop_decl(
        &self,
        cn: &str,
        prop: &str,
    ) -> Option<(DataType, Vec<crate::ast::types::UnpackedDimension>)> {
        use crate::ast::types::UnpackedDimension as UD;
        let sp = crate::ast::Span::dummy();
        let mut cur = Some(cn);
        for _ in 0..64 {
            let cd = self.module.classes.get(cur?)?;
            if let Some(dt) = self.class_prop_decl_type(cd, prop) {
                let mut udims = Vec::new();
                if let Some((d, _, _)) = cd.array_of_coll_properties.get(prop) {
                    for &(l, r) in d {
                        udims.push(UD::Range {
                            left: Box::new(Self::int_lit_expr(l, sp)),
                            right: Box::new(Self::int_lit_expr(r, sp)),
                            span: sp,
                        });
                    }
                    udims.push(UD::Unsized(sp));
                } else if let Some((d, _)) = cd.array_nd_properties.get(prop) {
                    for &(l, r) in d {
                        udims.push(UD::Range {
                            left: Box::new(Self::int_lit_expr(l, sp)),
                            right: Box::new(Self::int_lit_expr(r, sp)),
                            span: sp,
                        });
                    }
                } else if let Some(&(lo, hi, _)) = cd.array_properties.get(prop) {
                    udims.push(UD::Range {
                        left: Box::new(Self::int_lit_expr(lo, sp)),
                        right: Box::new(Self::int_lit_expr(hi, sp)),
                        span: sp,
                    });
                } else if cd.queue_properties.contains_key(prop)
                    || cd.assoc_properties.contains_key(prop)
                    || cd.static_collections.iter().any(|(n, ..)| n == prop)
                {
                    udims.push(UD::Unsized(sp));
                } else if let Some(&(_, lo, hi, _)) =
                    cd.static_fixed_arrays.iter().find(|(n, ..)| n == prop)
                {
                    udims.push(UD::Range {
                        left: Box::new(Self::int_lit_expr(lo, sp)),
                        right: Box::new(Self::int_lit_expr(hi, sp)),
                        span: sp,
                    });
                }
                return Some((dt.clone(), udims));
            }
            cur = cd.extends.as_deref();
        }
        None
    }

    /// §7.2, §12.7.3 (#1814, #1815, #1816): walk the declared types of a
    /// member/select chain `array` and return `(decl_dt, elem_dt, remaining_udims,
    /// is_struct_member, unpacked_chain)`. Returns `None` if the chain cannot
    /// be typed through declarations.
    pub(in crate::compiler::simulator) fn struct_member_chain_decl(
        &self,
        array: &Expression,
    ) -> Option<(
        DataType,
        DataType,
        Vec<crate::ast::types::UnpackedDimension>,
        bool,
        bool,
        bool,
    )> {
        use crate::ast::types::UnpackedDimension as UD;
        enum Step {
            Field(String),
            Select,
        }
        let mut steps: Vec<Step> = Vec::new();
        let mut cur = array;
        let root_name: Option<String>;
        let mut root_is_this = false;
        loop {
            match &cur.kind {
                ExprKind::Index { expr, .. } => {
                    steps.push(Step::Select);
                    cur = expr;
                }
                ExprKind::MemberAccess(bx_member_access3) => {let (expr, member) = (&bx_member_access3.expr, &bx_member_access3.member);
                    steps.push(Step::Field(member.name.clone()));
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
                        steps.push(Step::Field(seg.name.name.clone()));
                    }
                    for _ in &h.path[0].selects {
                        steps.push(Step::Select);
                    }
                    if h.root.is_none() && h.path[0].name.name == "this" {
                        root_is_this = true;
                        root_name = None;
                    } else {
                        root_name = Some(h.path[0].name.name.clone());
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

        let sp = crate::ast::Span::dummy();
        let mut cur_dt: Option<DataType> = None;
        let mut cur_class: Option<String> = None;
        let mut cur_udims: Vec<UD> = Vec::new();
        let mut via_class = root_is_this;

        if root_is_this {
            let hd = self.this_stack.last().copied().flatten()?;
            cur_class = self
                .heap
                .get(hd)
                .and_then(|o| o.as_ref())
                .map(|i| i.class_name.to_string());
            cur_class.as_ref()?;
        } else {
            let r = root_name.as_deref()?;
            let mut resolved_root = false;
            // 1. Active routine local/formal shadows class property & module
            // var (§6.21). Unpacked struct locals/formals record `"r."` in
            // `local_stack` and array/collection locals/formals record a
            // renamed key in `local_dyn`.
            let frame_base = self.method_local_base.last().copied().unwrap_or(0);
            let local_dot = format!("{r}.");
            let local_shadows = self.method_local_shadows(r)
                || self.local_stack.get(frame_base..).is_some_and(|fs| {
                    fs.iter().any(|f| f.contains_key(local_dot.as_str()))
                })
                || self.dyn_name_lookup_innermost(r).is_some();
            if local_shadows {
                if let Some(cn) = self.local_class_type_of(r) {
                    let base = cn.split('#').next().unwrap_or(&cn).to_string();
                    if self.module.classes.contains_key(&base) {
                        cur_class = Some(base);
                        resolved_root = true;
                    }
                }
                if !resolved_root
                    && let Some(td_name) = self.declaring_frame_typedef_of(r)
                    && let Some(dt) = self.module.typedef_types.get(&td_name)
                {
                    cur_dt = Some(dt.clone());
                    resolved_root = true;
                }
                // Check local/formal collection dims under renamed dyn key.
                let key = self.dyn_name_lookup(r).unwrap_or(r);
                if !resolved_root
                    && let Some(dt) = self
                        .module
                        .var_decl_types
                        .get(key)
                        .or_else(|| self.module.var_decl_types.get(r))
                {
                    cur_dt = Some(dt.clone());
                    resolved_root = true;
                }
                if resolved_root {
                    if let Some(dd) = self.module.unpacked_decl_dims.get(key) {
                        for &(l, r_b) in dd {
                            cur_udims.push(UD::Range {
                                left: Box::new(Self::int_lit_expr(l, sp)),
                                right: Box::new(Self::int_lit_expr(r_b, sp)),
                                span: sp,
                            });
                        }
                    } else if self.module.dynamic_arrays.contains(key)
                        || self.module.queue_vars.contains(key)
                        || self.is_associative_array(key)
                        || self.signals.contains_key(&format!("{key}.size"))
                    {
                        cur_udims.push(UD::Unsized(sp));
                    } else if let Some(&(lo, hi, _)) = self.module.arrays.get(key) {
                        let (l, r_b) = if self.module.descending_arrays.contains(key) {
                            (hi, lo)
                        } else {
                            (lo, hi)
                        };
                        cur_udims.push(UD::Range {
                            left: Box::new(Self::int_lit_expr(l, sp)),
                            right: Box::new(Self::int_lit_expr(r_b, sp)),
                            span: sp,
                        });
                    }
                }
            }
            // 2. Bare property of `this` inside a class method (§8.7).
            if !resolved_root && !local_shadows {
                let this_cls = match self.this_stack.last().copied().flatten() {
                    Some(hd) => self
                        .heap
                        .get(hd)
                        .and_then(|o| o.as_ref())
                        .map(|i| i.class_name.to_string()),
                    None => self.class_context_stack.last().cloned().flatten(),
                };
                if let Some(cn) = this_cls
                    && let Some((dt, udims)) = self.foreach_class_prop_decl(&cn, r)
                {
                    cur_dt = Some(dt);
                    cur_udims = udims;
                    via_class = true;
                    resolved_root = true;
                }
            }
            // 3. Enclosing-frame renamed local/formal or module-level variable.
            if !resolved_root {
                let dyn_key = self.dyn_name_lookup(r);
                let scoped = self.hint_scoped(r);
                let key = if let Some(dk) = dyn_key
                    && self.module.var_decl_types.contains_key(dk)
                {
                    dk
                } else if self.module.var_decl_types.contains_key(r) {
                    r
                } else if let Some(s) = scoped.as_deref()
                    && self.module.var_decl_types.contains_key(s)
                {
                    s
                } else {
                    r
                };
                if let Some(dt) = self.module.var_decl_types.get(key) {
                    cur_dt = Some(dt.clone());
                    if let Some(dd) = self.module.unpacked_decl_dims.get(key) {
                        for &(l, r_b) in dd {
                            cur_udims.push(UD::Range {
                                left: Box::new(Self::int_lit_expr(l, sp)),
                                right: Box::new(Self::int_lit_expr(r_b, sp)),
                                span: sp,
                            });
                        }
                    } else if self.module.dynamic_arrays.contains(key)
                        || self.module.queue_vars.contains(key)
                        || self.is_associative_array(key)
                        || self.signals.contains_key(&format!("{key}.size"))
                    {
                        cur_udims.push(UD::Unsized(sp));
                    } else if let Some(&(lo, hi, _)) = self.module.arrays.get(key) {
                        let (l, r_b) = if self.module.descending_arrays.contains(key) {
                            (hi, lo)
                        } else {
                            (lo, hi)
                        };
                        cur_udims.push(UD::Range {
                            left: Box::new(Self::int_lit_expr(l, sp)),
                            right: Box::new(Self::int_lit_expr(r_b, sp)),
                            span: sp,
                        });
                    }
                    resolved_root = true;
                }
            }
            // 4. Class handle variable or class name.
            if !resolved_root {
                if let Some(hd) = self.eval_ident_handle(r).filter(|&hd| hd != 0)
                    && let Some(inst) = self.heap.get(hd).and_then(|o| o.as_ref())
                {
                    cur_class = Some(inst.class_name.to_string());
                    resolved_root = true;
                } else if self.module.classes.contains_key(r) {
                    cur_class = Some(r.to_string());
                    resolved_root = true;
                }
            }
            if !resolved_root {
                return None;
            }
        }

        // If `cur_dt` names a class and `cur_class` is None, expose it once
        // unpacked dims are consumed.
        let dt_as_class = |dt: &DataType| -> Option<String> {
            let DataType::TypeReference { name, .. } = dt else {
                return None;
            };
            let cn = name.name.name.as_str();
            let base = cn.split('#').next().unwrap_or(cn);
            self.module.classes.contains_key(base).then(|| base.to_string())
        };

        let mut is_struct_member = false;
        let mut unpacked_chain = true;

        for step in steps {
            match step {
                Step::Select => {
                    if !cur_udims.is_empty() {
                        cur_udims.remove(0);
                    } else {
                        return None;
                    }
                }
                Step::Field(fname) => {
                    if !cur_udims.is_empty() {
                        return None;
                    }
                    if cur_class.is_none()
                        && let Some(dt) = &cur_dt
                        && let Some(cn) = dt_as_class(dt)
                    {
                        cur_class = Some(cn);
                    }
                    if let Some(cn) = cur_class.take() {
                        via_class = true;
                        let (pdt, pudims) = self.foreach_class_prop_decl(&cn, &fname)?;
                        cur_dt = Some(pdt);
                        cur_udims = pudims;
                        is_struct_member = false;
                    } else {
                        let dt = cur_dt.as_ref()?;
                        let resolved = self.resolve_dt_ref(dt);
                        match resolved {
                            DataType::Struct(su) => {
                                if su.kind == crate::ast::types::StructUnionKind::Union {
                                    return None;
                                }
                                if su.packed {
                                    unpacked_chain = false;
                                }
                                let (mdt, mdims) = su.members.iter().find_map(|m| {
                                    m.declarators
                                        .iter()
                                        .find(|md| md.name.name == fname)
                                        .map(|md| (m.data_type.clone(), md.dimensions.clone()))
                                })?;
                                cur_udims = self.member_dims(&mdt, &mdims).into_owned();
                                cur_dt = Some(mdt);
                                is_struct_member = true;
                            }
                            _ => return None,
                        }
                    }
                }
            }
        }

        let decl_dt = cur_dt?;
        let elem_dt = self.resolve_dt(&decl_dt);
        Some((
            decl_dt,
            elem_dt,
            cur_udims,
            is_struct_member,
            unpacked_chain,
            via_class,
        ))
    }

    /// §12.7.3, §6.16 (#1794, #1813, #1814, #1815): character length of a
    /// 1-variable `foreach` over a scalar `string` (struct member, class
    /// property, or selected element of a string collection). Returns `None`
    /// if `array` is NOT a scalar string (never misclassifying an int-array
    /// struct member named like a class string property, #1815).
    pub(in crate::compiler::simulator) fn foreach_string_len(
        &mut self,
        array: &Expression,
    ) -> Option<usize> {
        if let Some(leaf) = Self::foreach_member_leaf(array)
            && self.class_member_names().struct_members.contains(leaf)
            && let Some((_, elem_dt, udims, is_struct_member, _, _)) =
                self.struct_member_chain_decl(array)
            && is_struct_member
        {
            if Self::is_string_data_type(&elem_dt) && udims.is_empty() {
                let expr = self.foreach_array_value_expr(array);
                return Some(self.eval_expr(&expr).sv_string_bytes().len());
            }
            // Declared struct member of non-string or array type (#1815):
            // never let the class-string-property arm hijack it.
            return None;
        }
        if self.foreach_array_is_string_property(array) {
            return Some(self.string_property_text(array).sv_string_bytes().len());
        }
        // §12.7.3, §6.16 (#1813): `foreach (q[k][i])` over a single selected
        // element of a string collection.
        let selected = match &array.kind {
            ExprKind::Index { .. } => Some(std::borrow::Cow::Borrowed(array)),
            ExprKind::Ident(h) if h.path.last().is_some_and(|s| !s.selects.is_empty()) => {
                Some(std::borrow::Cow::Owned(Self::hier_select_chain(h, array.span)))
            }
            _ => None,
        };
        if let Some(sel) = selected
            && self.string_char_receiver_is_scalar(&sel)
        {
            let expr = self.foreach_array_value_expr(&sel);
            return Some(self.eval_expr(&expr).sv_string_bytes().len());
        }
        None
    }

    /// §12.7.3, §7.2 (#1816): fixed unpacked + packed iteration dimensions of
    /// an unpacked-struct member, outermost first, each with its declared
    /// direction flag (`left > right`).
    pub(in crate::compiler::simulator) fn foreach_struct_member_loop(
        &self,
        array: &Expression,
        nvars: usize,
    ) -> Option<(Vec<(i64, i64)>, Vec<bool>)> {
        let leaf = Self::foreach_member_leaf(array)?;
        if !self.class_member_names().struct_members.contains(leaf) {
            return None;
        }
        let (decl_dt, elem_dt, udims, is_struct_member, unpacked_chain, _) =
            self.struct_member_chain_decl(array)?;
        if !is_struct_member || !unpacked_chain {
            return None;
        }
        if Self::is_string_data_type(&elem_dt) && udims.len() < nvars {
            return None;
        }
        let mut pairs: Vec<(i64, i64)> = Vec::new();
        let mut descs: Vec<bool> = Vec::new();
        for d in &udims {
            let (l, r) = self.fixed_dim_bounds(d)?;
            pairs.push((l.min(r), l.max(r)));
            descs.push(l > r);
        }
        if pairs.len() < nvars {
            // Append packed dimensions for integral vectors/atoms only.
            let packed_ok = matches!(
                elem_dt,
                DataType::IntegerVector { .. }
                    | DataType::IntegerAtom { .. }
                    | DataType::Implicit { .. }
            );
            if !packed_ok {
                return None;
            }
            let pdims = self.packed_dim_bounds(&decl_dt, &self.module.parameters)?;
            if pdims.is_empty() {
                return None;
            }
            for (l, r) in pdims {
                if pairs.len() >= nvars {
                    break;
                }
                pairs.push((l.min(r), l.max(r)));
                descs.push(l > r);
            }
        }
        if pairs.is_empty() || pairs.len() < nvars {
            return None;
        }
        pairs.truncate(nvars);
        descs.truncate(nvars);
        Some((pairs, descs))
    }

    /// §12.7.3, §6.16 (#1816): `foreach (h.lb.label[k, i])` over a fixed array
    /// of strings that is a member of an unpacked struct, with one trailing
    /// variable walking each string element's characters.
    fn foreach_struct_string_coll_loop(
        &mut self,
        array: &Expression,
        vars: &[Option<crate::ast::Identifier>],
        body: &Statement,
        iterations: &mut u64,
    ) -> bool {
        let Some(leaf) = Self::foreach_member_leaf(array) else {
            return false;
        };
        if !self.class_member_names().struct_members.contains(leaf) {
            return false;
        }
        let Some((_, elem_dt, udims, is_struct_member, unpacked_chain, _)) =
            self.struct_member_chain_decl(array)
        else {
            return false;
        };
        if !is_struct_member
            || !unpacked_chain
            || !Self::is_string_data_type(&elem_dt)
            || udims.is_empty()
            || vars.len() != udims.len() + 1
            || vars.iter().any(Option::is_none)
        {
            return false;
        }
        let mut ranges: Vec<Vec<i64>> = Vec::with_capacity(udims.len());
        for d in &udims {
            let Some((l, r)) = self.fixed_dim_bounds(d) else {
                return false;
            };
            let list: Vec<i64> = if l > r {
                (r..=l).rev().collect()
            } else {
                (l..=r).collect()
            };
            ranges.push(list);
        }
        for v in vars.iter().flatten() {
            self.widths.insert(v.name.clone(), 32);
        }
        let mut tuples: Vec<Vec<i64>> = vec![Vec::new()];
        for dim in &ranges {
            let mut next = Vec::with_capacity(tuples.len() * dim.len());
            for base in &tuples {
                for &idx in dim {
                    let mut t = base.clone();
                    t.push(idx);
                    next.push(t);
                }
            }
            tuples = next;
        }
        let char_var = vars.last().and_then(|v| v.as_ref()).map(|v| v.name.clone());
        'outer: for t in tuples {
            for (k, &idx) in t.iter().enumerate() {
                if let Some(v) = &vars[k] {
                    self.set_loop_var(&v.name, Self::signed_loop_val(idx));
                }
            }
            let key_strs: Vec<String> = t.iter().map(|i| i.to_string()).collect();
            let key_refs: Vec<(&str, bool)> = key_strs.iter().map(|s| (s.as_str(), false)).collect();
            let elem_expr = self.foreach_string_elem_expr(array, &key_refs);
            let len = self.eval_expr(&elem_expr).sv_string_bytes().len() as u64;
            for ch in 0..len {
                if self.finished {
                    break 'outer;
                }
                if let Some(cv) = &char_var {
                    self.set_loop_var(cv, Self::signed_loop_val(ch as i64));
                }
                self.continue_flag = false;
                *iterations = iterations.saturating_add(1);
                self.exec_statement(body);
                if self.break_flag {
                    break 'outer;
                }
                self.continue_flag = false;
            }
        }
        true
    }

    /// §12.7.3, §6.16 (#1813): `foreach (q[k, i])` over a 1-D collection
    /// (queue, dynamic, fixed, or associative array) of `string` walks the
    /// collection's keys in `k` and each element's characters `0 .. len-1` in `i`.
    fn foreach_string_coll_2d(
        &mut self,
        array: &Expression,
        vars: &[Option<crate::ast::Identifier>],
        body: &Statement,
        iterations: &mut u64,
    ) -> bool {
        let Some((true, 1, is_var)) = self.string_receiver_shape(array) else {
            return false;
        };
        // Guard against a bare module-scope non-string variable colliding with
        // a string name elsewhere.
        if is_var
            && let ExprKind::Ident(h) = &array.kind
            && h.path.len() == 1
            && h.path[0].selects.is_empty()
        {
            let nm = h.path[0].name.name.as_str();
            let key = self.dyn_name_lookup(nm).unwrap_or(nm);
            if let Some(dt) = self.module.var_decl_types.get(key)
                && !Self::is_string_data_type(&self.resolve_dt(dt))
            {
                return false;
            }
        }
        let Some((keys, is_str, var_scope, _live, (kw, ks_sign), _)) =
            self.foreach_materialize_keys_1d(array, &[vars[0].clone()])
        else {
            return false;
        };
        let kv_name = vars[0].as_ref().map(|v| v.name.clone());
        let iv_name = vars[1].as_ref().map(|v| v.name.clone());
        if let Some(n) = &kv_name {
            self.widths.insert(n.clone(), if is_str { 1024 } else { kw });
        }
        if let Some(n) = &iv_name {
            self.widths.insert(n.clone(), 32);
        }
        'outer: for key in keys {
            if self.finished {
                break 'outer;
            }
            if let Some(n) = &kv_name {
                let kv = if is_str {
                    Self::name_key_value(&key)
                } else if kw > 64 {
                    Value::from_str_radix(&key, 16, kw)
                } else {
                    let mut v = Value::from_u64(key.parse::<i64>().unwrap_or(0) as u64, kw);
                    v.is_signed = ks_sign;
                    v
                };
                self.set_loop_var_aliased(var_scope.as_deref(), n, kv);
            }
            let elem_expr = self.foreach_string_elem_expr(array, &[(&key, is_str)]);
            let len = self.eval_expr(&elem_expr).sv_string_bytes().len() as u64;
            for ch in 0..len {
                if self.finished {
                    break 'outer;
                }
                if let Some(n) = &iv_name {
                    self.set_loop_var_aliased(
                        var_scope.as_deref(),
                        n,
                        Self::signed_loop_val(ch as i64),
                    );
                }
                self.continue_flag = false;
                *iterations = iterations.saturating_add(1);
                self.exec_statement(body);
                if self.break_flag {
                    break 'outer;
                }
                self.continue_flag = false;
            }
        }
        true
    }

    /// §12.7.3, §6.16 (#1794): whether `array` designates a scalar `string`
    /// class property (instance, inherited, chained, element-receiver, or
    /// static `C::st`), excluding string collections (`string q[$]`) which
    /// iterate their elements.
    pub(in crate::compiler::simulator) fn foreach_array_is_string_property(
        &mut self,
        array: &Expression,
    ) -> bool {
        let leaf: &str = match &array.kind {
            ExprKind::MemberAccess(bx_member_access4) => { let member = &bx_member_access4.member; member.name.as_str() },
            ExprKind::Ident(h)
                if h.path.len() >= 2 && h.path.last().is_some_and(|s| s.selects.is_empty()) =>
            {
                h.path.last().unwrap().name.name.as_str()
            }
            ExprKind::Ident(h)
                if h.path.len() == 1
                    && h.path[0].selects.is_empty()
                    && (self.this_stack.last().copied().flatten().is_some()
                        || self.class_context_stack.last().is_some_and(Option::is_some)) =>
            {
                h.path[0].name.name.as_str()
            }
            _ => return false,
        };
        if !self.class_member_names().string_props.contains(leaf) {
            return false;
        }
        self.string_char_receiver_is_scalar(array)
    }

    /// §12.7.3, §6.16 (#1794): read the value of a scalar `string` class
    /// property expression. A dotted path with an earlier select (`ha[1].s`,
    /// `hq[0].s`, `hm["a"].s`, `hh.ca[1].s`) is evaluated as a `MemberAccess`
    /// on the selected receiver element rather than as a flat signal name.
    pub(in crate::compiler::simulator) fn string_property_text(
        &mut self,
        array: &Expression,
    ) -> Value {
        let expr = self.foreach_array_value_expr(array);
        self.eval_expr(&expr)
    }
}
