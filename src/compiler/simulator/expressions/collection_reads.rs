//! Reads of module memories, formal collections and collection elements.

use super::*;

impl Simulator {
    /// §23.6/§23.9, §7.4.6: a declaration-backed module memory does not
    /// require evaluating its instance prefixes as class or struct values.
    /// Task bodies keep dotted references as MemberAccess chains; probing
    /// every prefix that way before recognizing the array repeats that work
    /// recursively at each hierarchy level.
    #[inline(never)]
    pub(super) fn declared_module_memory_read(
        &mut self,
        base: &Expression,
        index: &Expression,
    ) -> Option<Value> {
        let root = Self::member_chain_root(base)?;
        // A nearer value or interface binding retains ordinary member
        // dispatch. In particular, an identically named module memory must
        // not capture a local object's or packed struct's member.
        if self.frame_scalar_shadows(root)
            || self.dyn_name_lookup(root).is_some()
            || self
                .formal_dyn
                .last()
                .is_some_and(|f| f.iter().any(|(name, _)| name == root))
            || self.class_context_stack.last().is_some_and(Option::is_some)
            || self.this_prop_hides(root)
            || self.module.classes.contains_key(root)
            || self.module.packages.contains(root)
            || self.lookup_typedef_target(root).is_some()
            || self
                .local_vif_frame()
                .is_some_and(|f| f.bindings.contains_key(root))
            || self.iface_alias_for(root).is_some()
        {
            return None;
        }
        // Instance prefixes can also have implicit placeholder signal IDs.
        // Only a declared value shadows the instance, not that lookup entry.
        let is_value = |name: &str| {
            self.module.var_decl_types.contains_key(name)
                || self.module.parameters.contains_key(name)
        };
        if is_value(root) || self.hint_scoped(root).is_some_and(|n| is_value(&n)) {
            return None;
        }

        // Only pure, unselected names qualify. Calls, indexed receivers,
        // this/super and other runtime receivers never run during this probe.
        let mut parts = Vec::new();
        let mut current = base;
        loop {
            match &current.kind {
                ExprKind::MemberAccess(bx_member_access) => {let (expr, member) = (&bx_member_access.expr, &bx_member_access.member);
                    parts.push(member.name.as_str());
                    current = expr;
                }
                ExprKind::Ident(h)
                    if h.root.is_none() && h.path.len() == 1 && h.path[0].selects.is_empty() =>
                {
                    parts.push(h.path[0].name.name.as_str());
                    break;
                }
                _ => return None,
            }
        }
        parts.reverse();
        let mut name = parts.join(".");
        // Match the ordinary array reader's absolute-then-instance lookup.
        if !self.has_array_entry(&name) {
            name = self.hint_scoped(&name)?;
        }
        let parent = name.rsplit_once('.')?.0;
        if self.instance_by_path(parent).is_none()
            || !self.module.var_decl_types.contains_key(&name)
            || self.has_dynamic_array(&name)
            || self.has_queue_var(&name)
            || self.has_assoc_entry(&name)
            || self.has_array_2d_or_nd(&name)
        {
            return None;
        }
        let width = self.array_bounds_opt(&name)?.2.max(1);
        let &(first, lo, hi) = self.array_first_id.get(name.as_str())?;
        // Evaluate the selector only after binding succeeds, exactly once.
        // Use the same invalid-index and packed-arena handling as the
        // general fixed-array read below.
        let value = self.eval_expr(index);
        let Some(i) = value.to_index().filter(|_| !value.has_xz()) else {
            return Some(
                self.coll_missing_elem_value(&name)
                    .unwrap_or_else(|| Value::new(width)),
            );
        };
        if !(lo..=hi).contains(&i) {
            return Some(
                self.coll_missing_elem_value(&name)
                    .unwrap_or_else(|| Value::new(width)),
            );
        }
        let id = first + (i - lo) as usize;
        if is_packed_id(id) {
            return Some(self.packed.read(id));
        }
        let mut value = self.signal_table[id].clone();
        if self.signal_signed[id] {
            value.is_signed = true;
        }
        Some(value)
    }

    /// The element of `name` (store `store_name`) at the evaluated index
    /// `idx_val`: the interpreter's element read of a fixed, dynamic or
    /// associative array once the operand is resolved. Also the slow path of
    /// a compiled `LoadDynElem`, which must read exactly what this reads.
    /// A collection formal stores its unpacked elements under the activation's
    /// key. Read the element there before applying its declared packed bounds.
    pub(super) fn formal_collection_packed_read(&mut self, expr: &Expression) -> Option<Value> {
        let (h, selectors) = Self::index_chain(expr)?;
        let [seg] = h.path.as_slice() else { return None };
        let store = self.dyn_name_lookup(&seg.name.name)?;
        if !(self.has_queue_var(store) || self.has_dynamic_array(store)
            || self.is_associative_array(store))
            || self.coll_shape_at(store).is_some_and(|(shape, _)| shape.dims.len() != 1)
        {
            return None;
        }
        let dims = self.module.packed_full_dims.get(store)?;
        let (row, packed) = selectors.split_first()?;
        if packed.is_empty() || packed.len() > dims.len() { return None; }
        let width: u32 = dims.iter().map(|(a,b)| a.abs_diff(*b) as u32 + 1).product();
        let remaining: u32 = dims[packed.len()..].iter().map(|(a,b)| a.abs_diff(*b) as u32 + 1).product();
        let dims = dims.clone();
        let store = store.to_owned();
        let has_bound = self.has_dynamic_array(&store)
            && Self::expr_contains_dollar(row);
        if has_bound {
            self.dollar_bound.push(self.get_queue_size(&store) as i64 - 1);
        }
        let elem = if self.is_associative_array(&store) {
            self.assoc_read_expr(&store, &store, row, width)
        } else {
            let key = self.eval_expr(row);
            self.coll_elem_read(&store, &store, key, width)
        };
        if has_bound {
            self.dollar_bound.pop();
        }
        let indices: Vec<_> = packed.iter().map(|sel| self.eval_expr(sel)).collect();
        Some(match Self::packed_chain_slice(u64::from(width), &dims, &indices) {
            Some((lo, w)) => elem.range_select((lo + w - 1) as usize, lo as usize),
            None => Value::new(remaining),
        })
    }

    pub(in crate::compiler::simulator) fn expr_root_is_frame_local(&self, mut expr: &Expression) -> bool {
        while let ExprKind::Index { expr: inner, .. } = &expr.kind {
            expr = inner.as_ref();
        }
        if let ExprKind::Ident(h) = &expr.kind
            && h.path.len() == 1
        {
            let root = &h.path[0].name.name;
            return self.frame_scalar_shadows(root)
                || self.dyn_name_lookup(root).is_some()
                || self
                    .formal_dyn
                    .last()
                    .is_some_and(|f| f.iter().any(|(n, _)| n == root));
        }
        false
    }

    pub(in crate::compiler::simulator) fn extra_fixed_oob_elem_read(
        &mut self,
        expr: &Expression,
        first_row: Option<&str>,
        ctx_width: u32,
    ) -> Option<Value> {
        if self.heap.len() <= 1 || self.expr_root_is_frame_local(expr) {
            return None;
        }
        if let Some(row) = first_row
            && let Some(v) = self.extra_fixed_oob_row_default(row, 1, ctx_width)
        {
            return Some(v);
        }
        if first_row.is_some() {
            return None;
        }
        let mut cur = expr;
        let mut outer_count = 1usize;
        while let ExprKind::Index { expr: inner, .. } = &cur.kind {
            cur = inner.as_ref();
            outer_count += 1;
            if let Some(row) = self.coll_elem_expr_key(cur) {
                return self.extra_fixed_oob_row_default(&row, outer_count, ctx_width);
            }
        }
        None
    }

    pub(in crate::compiler::simulator) fn extra_fixed_oob_row_default(
        &self,
        row: &str,
        outer_count: usize,
        ctx_width: u32,
    ) -> Option<Value> {
        let (h_str, after_hash) = row.split_once('#')?;
        let handle_id: usize = h_str.parse().ok()?;
        let open = after_hash.find('[')?;
        let prop = &after_hash[..open];
        let inst = self.heap.get(handle_id)?.as_ref()?;
        let ec = inst.collections.as_deref()?.extra.get(prop)?;
        let mut indices = Vec::new();
        let mut rest = &after_hash[open..];
        while let Some(tail) = rest.strip_prefix('[') {
            let close = tail.find(']')?;
            indices.push(&tail[..close]);
            rest = &tail[close + 1..];
        }
        if !rest.is_empty() {
            return None;
        }
        if ec.kind == Some(StructCollKind::Fixed) {
            let total_dims = ec.fixed_dims.len() + ec.tail_levels.len();
            let total_indices = indices.len() + outer_count;
            if total_indices < total_dims {
                return None;
            }
            let fixed_checked = ec.fixed_dims.len().min(indices.len());
            let oob = ec.fixed_dims[..fixed_checked]
                .iter()
                .enumerate()
                .any(|(d, &(lo, hi))| match indices[d].parse::<i64>() {
                    Ok(v) => v < lo || v > hi,
                    Err(_) => true,
                });
            if !oob {
                return None;
            }
            let mut sample = format!("{handle_id}#{prop}");
            for &(lo, _) in &ec.fixed_dims {
                use std::fmt::Write;
                let _ = write!(sample, "[{lo}]");
            }
            let def = self.assoc_type_default(&sample, ctx_width);
            return Some(if total_indices > total_dims {
                def.range_select(0, 0)
            } else {
                def
            });
        }
        if ec.rows_external
            && !ec.tail_levels.is_empty()
            && matches!(ec.kind, Some(StructCollKind::Dynamic | StructCollKind::Queue))
        {
            let total_dims = 1 + ec.tail_levels.len();
            let total_indices = indices.len() + outer_count;
            if total_indices < total_dims {
                return None;
            }
            let mut oob = match indices.first().and_then(|s| s.parse::<u64>().ok()) {
                Some(i) => i >= ec.seq_len_raw(),
                None => true,
            };
            if !oob && indices.len() > 1 {
                let mut sub_rel = format!("{prop}[{}]", indices[0]);
                for d in 1..indices.len() {
                    let Some(tail) = ec.tail_levels.get(d - 1) else {
                        break;
                    };
                    match tail {
                        super::class_state::ExtraTailLevel::Fixed { lo, hi } => {
                            let (l, h) = ((*lo).min(*hi), (*lo).max(*hi));
                            if indices[d]
                                .parse::<i64>()
                                .is_err_and(|_| true)
                                || !indices[d]
                                    .parse::<i64>()
                                    .is_ok_and(|v| (l..=h).contains(&v))
                            {
                                oob = true;
                                break;
                            }
                        }
                        super::class_state::ExtraTailLevel::Dynamic
                        | super::class_state::ExtraTailLevel::Queue { .. } => {
                            let sub_len = inst
                                .extra_coll(&sub_rel)
                                .map_or(0, super::class_state::ExtraCollection::seq_len_raw);
                            if !indices[d].parse::<u64>().is_ok_and(|i| i < sub_len) {
                                oob = true;
                                break;
                            }
                        }
                        super::class_state::ExtraTailLevel::Assoc { .. } => break,
                    }
                    use std::fmt::Write;
                    let _ = write!(sub_rel, "[{}]", indices[d]);
                }
            }
            if !oob {
                return None;
            }
            let sample = format!("{handle_id}#{prop}");
            let def = self.assoc_type_default(&sample, ctx_width);
            return Some(if total_indices > total_dims {
                def.range_select(0, 0)
            } else {
                def
            });
        }
        None
    }

    pub(in crate::compiler::simulator) fn assoc_type_default(&self, name: &str, ctx_width: u32) -> Value {
        if self.is_string_collection(name) {
            return Value::from_string("");
        }
        if let Some(v) = self.coll_missing_elem_value(name) {
            return v;
        }
        let ew = self.assoc_elem_width(name).unwrap_or(ctx_width.max(1)).max(1);
        let mut v = if self.is_assoc_elem_two_state(name) {
            Value::zero(ew)
        } else {
            Value::new(ew)
        };
        if let Some(sg) = self.assoc_elem_signed(name) {
            v.is_signed = sg;
        }
        v
    }

    pub(in crate::compiler::simulator) fn assoc_read_expr(
        &mut self,
        name: &str,
        store_name: &str,
        index: &Expression,
        ctx_width: u32,
    ) -> Value {
        let Some(key) = self.eval_assoc_key(name, index) else {
            self.warn_invalid_assoc_index(name);
            return self.assoc_type_default(name, ctx_width);
        };
        if let Some(v) = self.assoc_get_scalar(store_name, &key) {
            return v;
        }
        if store_name != name
            && let Some(v) = self.assoc_get_scalar(name, &key)
        {
            return v;
        }
        let elem_name = Self::name_with_key(store_name, &key.to_canon_string());
        if let Some(&eid) = self.signal_name_to_id.get(elem_name.as_str()) {
            let mut v = self.signal_table[eid].clone();
            if self.signal_signed[eid] {
                v.is_signed = true;
            }
            return v;
        }
        if let Some(sv) = self.sig_get(&elem_name) {
            let mut v = sv.clone();
            if self.signed_signals.contains(&elem_name) {
                v.is_signed = true;
            }
            return v;
        }
        if let Some(def) = self
            .assoc_default_val(store_name)
            .or_else(|| (store_name != name).then(|| self.assoc_default_val(name)).flatten())
        {
            return def;
        }
        self.assoc_type_default(name, ctx_width)
    }

    pub(in crate::compiler::simulator) fn coll_elem_read(
        &mut self,
        name: &str,
        store_name: &str,
        idx_val: Value,
        ctx_width: u32,
    ) -> Value {
        if self.is_associative_array(name) {
            let Some(key) = self.assoc_key_from_packed_val(name, &idx_val) else {
                self.warn_invalid_assoc_index(name);
                return self.assoc_type_default(name, ctx_width);
            };
            if let Some(v) = self.assoc_get_scalar(store_name, &key) {
                return v;
            }
            if store_name != name
                && let Some(v) = self.assoc_get_scalar(name, &key)
            {
                return v;
            }
            let elem_name = Self::name_with_key(store_name, &key.to_canon_string());
            if let Some(&eid) = self.signal_name_to_id.get(elem_name.as_str()) {
                let mut v = self.signal_table[eid].clone();
                if self.signal_signed[eid] {
                    v.is_signed = true;
                }
                return v;
            }
            if let Some(sv) = self.sig_get(&elem_name) {
                let mut v = sv.clone();
                if self.signed_signals.contains(&elem_name) {
                    v.is_signed = true;
                }
                return v;
            }
            if let Some(def) = self
                .assoc_default_val(store_name)
                .or_else(|| (store_name != name).then(|| self.assoc_default_val(name)).flatten())
            {
                return def;
            }
            return self.assoc_type_default(name, ctx_width);
        }
        // A side-effecting selector bypasses speculative
        // probes; validate its single evaluated result here
        // before either fixed-array storage lookup.
        if !self.is_associative_array(&name) && idx_val.has_xz() {
            if let Some(v) = self.coll_missing_elem_value(&name) {
                return v;
            }
            if self.is_string_collection(&name) {
                return Value::from_string("");
            }
            if let Some(ew) = self.array_bounds_opt(&*name).map(|a| a.2) {
                return if self.module.two_state_signals.contains(&*name) {
                    Value::zero(ew.max(1))
                } else {
                    Value::new(ew.max(1))
                };
            }
            // §7.4.6 / §11.5.1: an x/z index selects no element, so the
            // read is the element type's default — never element 0, which
            // the `to_i64().unwrap_or(0)` key spelling below silently
            // read for a queue/dynamic array whose element type the
            // probes above could not name.
            let ew = self
                .assoc_elem_width(&name)
                .unwrap_or(ctx_width.max(1))
                .max(1);
            let two_state = self.module.two_state_signals.contains(&*name)
                || self.module.two_state_signals.contains(store_name)
                || name
                    .rsplit(['.', '#'])
                    .next()
                    .is_some_and(|leaf| self.module.two_state_signals.contains(leaf));
            return if two_state {
                Value::zero(ew)
            } else {
                Value::new(ew)
            };
        }
        // §7.9 / §7.10.4: an element of a queue or dynamic
        // array at or past its current SIZE does not exist, so
        // reading it yields the element type's default. Every
        // storage lookup below addresses cells that a shrink
        // left behind — `delete()`, `delete(i)` and
        // `pop_front`/`pop_back` only move `.size` — so a
        // size-4 queue that had held 8 returned its old byte
        // at `q[5]` instead of x. A queue is registered in
        // `array_first_id` over a placeholder range (0..63),
        // NOT its live length, so the bound comes from
        // `.size`. Only the cell lookups are skipped; the
        // element-default logic is the one a miss already
        // takes, so the element type still decides the default
        // (x / 0 / null / "").
        let out_of_range = !self.is_associative_array(&name)
            && self.has_dynamic_array(&*name)
            && idx_val
                .to_i64()
                .is_none_or(|i| i < 0 || i as u64 >= self.get_queue_size(&store_name));
        // Fast path for 1-D arrays: compute signal_id directly
        // via `array_first_id`. Critical for LARGE arrays
        // (e.g. xezim_mem[0:4M]) where per-element names are
        // NOT registered in `signal_name_to_id` — the
        // string-keyed fallback below would return X for
        // every element, silently corrupting reads.
        if !self.is_associative_array(&name) {
            if let Some(&(first_id, lo, hi)) = self.array_first_id.get(name) {
                // §7.4.5 / §11.5.1: an x/z index reads 0 for 2-state elements
                // and all-x for 4-state elements.
                let Some(idx) = idx_val.to_index() else {
                    if let Some(v) = self.coll_missing_elem_value(&name) {
                        return v;
                    }
                    let ew = self.array_bounds_opt(&*name)
                        .map(|a| a.2)
                        .unwrap_or(ctx_width.max(1));
                    let is_ts = self
                        .signal_two_state
                        .get(first_id)
                        .copied()
                        .unwrap_or_else(|| self.module.two_state_signals.contains(&*name));
                    return if is_ts {
                        Value::zero(ew.max(1))
                    } else {
                        Value::new(ew.max(1))
                    };
                };
                if !out_of_range && idx >= lo && idx <= hi {
                    let eid = first_id + (idx - lo) as usize;
                    // Packed-arena cell: no signal_table slot
                    // (found by the #147 race test's AST-path
                    // `$display("%h", mem[5])` — the clone
                    // below panicked on the arena id).
                    if is_packed_id(eid) {
                        return self.packed.read(eid);
                    }
                    let mut v = self.signal_table[eid].clone();
                    if self.signal_signed[eid] {
                        v.is_signed = true;
                    }
                    return v;
                }
                // §7.4.6 / Table 7-1: an invalid fixed-array
                // index yields the element type's default,
                // fitted to its width and signedness.
                if !self.has_dynamic_array(&*name) {
                    if let Some(ew) = self.array_bounds_opt(&*name).map(|a| a.2) {
                        return self
                            .coll_missing_elem_value(&name)
                            .unwrap_or_else(|| Value::new(ew.max(1)));
                    }
                }
            }
        }
        // §7.8.2: reading with an x/z index yields the element
        // type's default rather than folding to another key.
        if self.is_associative_array(&name) && idx_val.has_xz()
            && self.assoc_key_from_val(&name, &idx_val).is_none() {
            self.warn_invalid_assoc_index(&name);
            return Value::zero(ctx_width.max(1));
        }
        let idx_str = if self.is_associative_array(&name) {
            self.assoc_key_str(&name, &idx_val)
        } else {
            // §7.4.6: match the declared (signed) element
            // spelling — `nmem[-2]`, not `nmem[4294967294]`.
            idx_val.to_i64().unwrap_or(0).to_string()
        };
        let elem_name = Self::name_with_key(&store_name, &idx_str);
        if !out_of_range && let Some(&eid) = self.signal_name_to_id.get(elem_name.as_str()) {
            let mut v = self.signal_table[eid].clone();
            if self.signal_signed[eid] {
                v.is_signed = true;
            }
            return v;
        }
        let cell = if out_of_range {
            None
        } else {
            self.sig_get(&elem_name).cloned()
        };
        let mut v = if let Some(sv) = cell {
            sv
        } else if let Some(def_expr) = self.module.assoc_defaults.get(&*name).cloned() {
            self.eval_expr(&def_expr)
        } else {
            // §7.8.6: reading a NONEXISTENT element yields the
            // element type's default initial value — 0 for a
            // 2-state type, x for a 4-state one — at the
            // ELEMENT's width. A flat 1-bit x was wrong twice
            // over: `int aa[int]; aa[7]` read x instead of 0,
            // and even where x was right the 1-bit width made
            // `%h` print a single `x` for what should be `xx`.
            // (The read still must not CREATE the element —
            // `num()` is unchanged, which is why this is a
            // value-only fallback.) The declared type also
            // gives a subroutine-local array its default (it
            // read a 1-bit x) and the element's signedness,
            // so `aa[k] -= 5` on a new `int` key is -5.
            if let Some(v) = self.coll_missing_elem_value(&name) {
                v
            } else {
                let ew = self.assoc_elem_width(&name).unwrap_or(1).max(1);
                if self.module.two_state_signals.contains(&*name)
                    || name
                        .rsplit('.')
                        .next()
                        .is_some_and(|l| self.module.two_state_signals.contains(l))
                {
                    Value::zero(ew)
                } else {
                    Value::new(ew)
                }
            }
        };
        if self.signed_signals.contains(&elem_name) {
            v.is_signed = true;
        }
        return v;
    }
}
