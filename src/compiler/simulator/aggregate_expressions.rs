//! Simulator aggregate expressions.

use super::*;
#[allow(unused_imports)]
use crate::{log_eprintln as eprintln, log_println as println};

/// Entries kept by the per-(object, property) shape memos before they are
/// dropped and rebuilt.
pub(super) const CLASS_PROP_MEMO_CAP: usize = 1 << 16;

/// What the parameter-dependent packed dimensions of a class property depend
/// on: the object's specialization, the declaring class and the types bound
/// to its type parameters.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct ClassParamDimsKey {
    base: String,
    sig: String,
    class: String,
    prop: String,
    bindings: Vec<Option<String>>,
    collection: bool,
    min_dims: usize,
    /// A procedural `typedef` may change what the property's type names.
    type_tables_gen: u64,
}

/// §23.10: the parameters a declaration in an instance scope sees, read
/// through the design-wide table: a name `X` is the innermost enclosing
/// scope's `<scope>.X`, else the table's own `X`. These are the bindings the
/// table has with every enclosing scope's parameters laid on it, outermost
/// first, under their names relative to that scope (`u.g.L` is `g.L` for
/// `u`, `L` for `u.g`), without a copy of the table per instance.
pub(super) struct DeclScopeParams<'a> {
    table: &'a HashMap<String, Value>,
    scope: &'a DeclScope,
    /// The `<scope>.<name>` probe, reused across lookups.
    key: std::cell::RefCell<String>,
    /// `Simulator::decl_param_rows`.
    rows: &'a std::cell::Cell<u64>,
}

impl DeclScopeParams<'_> {
    #[inline]
    fn count(&self, rows: usize) {
        self.rows.set(self.rows.get().saturating_add(rows as u64));
    }

    /// The bindings as one table, for a caller that reads the whole table.
    fn flat(&self) -> &HashMap<String, Value> {
        self.scope.flat.get_or_init(|| {
            self.count(self.table.len() * (1 + self.scope.owners.len()));
            let mut flat = self.table.clone();
            for &end in self.scope.owners.iter().rev() {
                let scope = &self.scope.prefix[..end];
                for (k, v) in self.table {
                    if let Some(rest) = k.strip_prefix(scope).and_then(|r| r.strip_prefix('.')) {
                        flat.insert(rest.to_string(), v.clone());
                    }
                }
            }
            flat
        })
    }
}

impl super::elaborate::ParamLookup for DeclScopeParams<'_> {
    fn get(&self, key: &str) -> Option<&Value> {
        if let Some(flat) = self.scope.flat.get() {
            return flat.get(key);
        }
        let mut probe = self.key.borrow_mut();
        for &end in self.scope.owners.iter() {
            probe.clear();
            probe.push_str(&self.scope.prefix[..end]);
            probe.push('.');
            probe.push_str(key);
            self.count(1);
            if let Some(v) = self.table.get(probe.as_str()) {
                return Some(v);
            }
        }
        self.count(1);
        self.table.get(key)
    }

    fn keys(&self) -> HashSet<&str> {
        self.flat().keys().map(String::as_str).collect()
    }

    fn rows(&self) -> Vec<(&str, &Value)> {
        self.flat().iter().map(|(k, v)| (k.as_str(), v)).collect()
    }

    fn as_hashmap_base(&self) -> Option<&HashMap<String, Value>> {
        self.scope.flat.get()
    }

    fn to_hashmap(&self) -> std::borrow::Cow<'_, HashMap<String, Value>> {
        std::borrow::Cow::Borrowed(self.flat())
    }
}

impl Simulator {
    /// §16.9.3: what `$past` gives before `operand` has the history it asks
    /// for: the default value of the operand's type, with its width and its
    /// sign, as `$past` has the type of its operand.
    fn past_default(&mut self, operand: Option<&Expression>) -> Value {
        let Some(a) = operand else {
            return Value::new(1);
        };
        let mut v = Value::new(self.infer_width(a).max(1));
        v.is_signed = self.expression_signed_hint(a).unwrap_or(false);
        v
    }

    /// §7.4.1: bit offset of ELEMENT `idx` of the packed multi-D signal
    /// `name`, normalized against the declared outer dimension — a descending
    /// Declared packed dimension a trailing bit/part select on `base` indexes
    /// into, when `base` is a chain of Index layers over an identifier —
    /// an ELEMENT of an unpacked array/queue/assoc (`logic [31:8] q[$];
    /// q[0][31:8]`), or a packed element (`logic [1:0][31:8] p; p[0][...]`).
    /// Index layers up to the collection's unpacked depth consume no packed
    /// dims; each further layer consumes one. Returns the ORIENTED (left,
    /// right) pair so callers can map labels for both a non-zero lower bound
    /// and an ascending range: physical = label - right (descending) /
    /// right - label (ascending). None for a plain Ident base (layers = 0 —
    /// the existing plain-signal paths own that) or when nothing is recorded.
    /// Packed dimensions of a CLASS PROPERTY (`rand u7_t [4:0][1:0] d;`),
    /// declared dimensions first and then a typedef's own, resolved from the
    /// property's declared type. Module-scope geometry tables are keyed by
    /// signal name, which a property never has, so without this an element
    /// select on a packed multi-dimensional property was a single-bit select
    /// of the whole value (`d[0][0]` read bit 0; `d[2][1] = 77` was dropped).
    pub(super) fn class_prop_packed_dims(
        &self,
        handle: usize,
        prop: &str,
    ) -> Option<Vec<(i64, i64)>> {
        self.class_prop_packed_dims_cached(handle, prop, 2)
    }

    /// §12.7.3: the same walk as [`class_prop_packed_dims`], but a property
    /// with a LONE packed dimension (`bit [15:0] row`) reports it too. A
    /// procedural `foreach (row[i])` over such a member iterates that
    /// dimension's declared range; the two-dimension minimum of
    /// [`class_prop_packed_dims`] serves element selects (`d[0][0]`), which a
    /// lone dimension never needs — the value paths already bit-select the
    /// whole property value.
    pub(super) fn class_prop_packed_dims_min1(
        &self,
        handle: usize,
        prop: &str,
    ) -> Option<Vec<(i64, i64)>> {
        self.class_prop_packed_dims_cached(handle, prop, 1)
    }

    /// §12.7.3: the PACKED dimensions of an UNPACKED-array property's ELEMENT
    /// (`bit [7:0] row [4]` → `[7:0]`; `bit [3:0][7:0] row [4]` →
    /// `[[3:0], [7:0]]`) — the dimensions the loop variables of a
    /// multi-variable `foreach (row[i, j])` walk after the member's unpacked
    /// ones. Unlike [`class_prop_packed_dims_min1`] this does not decline
    /// unpacked members (their index selects the element whose packed
    /// dimensions are asked for here) nor skip the type-query fallback for
    /// queue/associative ones (a `bit [7:0] row [$]` element is still a
    /// packed vector), so its answers are not in that function's memo.
    pub(super) fn class_prop_elem_packed_dims(
        &self,
        handle: usize,
        prop: &str,
    ) -> Option<Vec<(i64, i64)>> {
        let cn = self
            .heap
            .get(handle)
            .and_then(|o| o.as_ref())
            .map(|i| i.class_name.to_string())?;
        let mut cur = Some(cn);
        while let Some(c) = cur {
            let cd = self.module.classes.get(&c)?;
            if let Some(dt) = cd.property_types.get(prop) {
                let bindings = std::cell::RefCell::new(Vec::new());
                let bound = self.bind_type_params_in(dt, &|n| {
                    let binding = self.obj_type_param(handle, &c, n);
                    bindings.borrow_mut().push(binding.clone());
                    binding
                });
                let bdt = bound.as_ref().unwrap_or(dt);
                let bindings = bindings.into_inner();
                let dims = self.prop_type_packed_dims(handle, &c, prop, bdt, bindings, false, 1);
                if dims.is_some() {
                    return dims;
                }
                // §7.4.1: a packed ARRAY of packed structs element
                // (`cand_t [0:2] rows [4]`): the array dimensions alone.
                let su = self.packed_struct_with_dims(bdt)?;
                if !su.packed || su.dimensions.is_empty() {
                    return None;
                }
                return Self::packed_range_bounds(&su.dimensions, &self.module.parameters);
            }
            cur = cd.extends.clone();
        }
        None
    }

    /// §8.25: the specialization the object `handle` takes its value
    /// parameters from. It is the INSTANCE's (`ClassInstance::spec`), not the
    /// lexical context's: an `#(8)` object is not sized from the `#(16)`
    /// default. The executing method's lexical spec is the fallback for
    /// objects constructed without a captured spec.
    fn object_value_spec(&self, handle: usize) -> Option<(String, String)> {
        let inst = self.heap.get(handle)?.as_ref()?;
        let leaf = inst.class_name.to_string();
        let spec = inst.spec().cloned().or_else(|| {
            let lex = self.lexical_value_spec()?;
            (lex.0 == leaf).then_some(lex)
        });
        Some(spec.unwrap_or_else(|| (leaf, String::new())))
    }

    /// §12.7.3 / #1331: the module parameter table EXTENDED with the class
    /// VALUE parameters in scope for `class` in the specialization
    /// `base #(sig)`. `class row_param #(int W = 16); bit [W-1:0] row;`
    /// declares `W` on the CLASS, so the module table alone cannot resolve
    /// the range. Same argument-then-default walk as `class_parameter_value`.
    pub(super) fn class_param_table(
        &self,
        base: &str,
        sig: &str,
        class: &str,
    ) -> Option<HashMap<String, Value>> {
        let arg_value = |arg: &str| -> Option<Value> { self.eval_spec_number(arg, true) };
        let mut params = self.copy_param_table();
        let mut scopes = self.class_parameter_scopes(class);
        scopes.reverse();
        for scope in scopes {
            let def = self.module.classes.get(scope)?;
            let scope_sig = if scope == base {
                sig.to_string()
            } else {
                self.ancestor_spec(base, sig, scope).unwrap_or_default()
            };
            let args = Self::split_spec_args(&scope_sig);
            // A class parameter SHADOWS a same-named module constant rather
            // than inheriting it, so drop both kinds of name from the table
            // before recomputing this scope's own bindings.
            for tp in def.type_param_names.iter() {
                params.remove(tp);
            }
            for (name, _) in def.param_defaults.iter() {
                params.remove(name);
            }
            let mut supplied: Vec<&str> = Vec::new();
            for (index, name) in def.param_order.iter().enumerate() {
                if let Some(arg) = args.get(index).filter(|a| !a.trim().is_empty()) {
                    supplied.push(name.as_str());
                    if let Some(value) = arg_value(arg) {
                        params.insert(name.clone(), value);
                    }
                }
            }
            // A default may reference a SIBLING parameter (`#(int W, int H =
            // W * 2)`), so walk the defaults to a fixed point.
            for _ in 0..def.param_defaults.len() {
                let mut changed = false;
                for (name, initializer) in def.param_defaults.iter() {
                    if supplied.contains(&name.as_str()) || params.contains_key(name) {
                        continue;
                    }
                    let Some(initializer) = initializer else {
                        continue;
                    };
                    if let Some(value) =
                        super::elaborate::const_eval_i64_with_params(initializer, Some(&params))
                    {
                        let mut value = Value::from_u64(value as u64, 64);
                        value.is_signed = true;
                        params.insert(name.clone(), value);
                        changed = true;
                    }
                }
                if !changed {
                    break;
                }
            }
        }
        Some(params)
    }

    fn class_prop_packed_dims_cached(
        &self,
        handle: usize,
        prop: &str,
        min_dims: usize,
    ) -> Option<Vec<(i64, i64)>> {
        let key = (handle, prop.to_string(), min_dims);
        if let Some(cached) = self.class_prop_dims_memo.borrow().get(&key) {
            return cached.clone();
        }
        let r = self.class_prop_packed_dims_uncached(handle, prop, min_dims);
        let mut memo = self.class_prop_dims_memo.borrow_mut();
        // Keyed per object: a long run allocates objects without bound.
        if memo.len() >= CLASS_PROP_MEMO_CAP {
            memo.clear();
        }
        memo.insert(key, r.clone());
        r
    }

    fn class_prop_packed_dims_uncached(
        &self,
        handle: usize,
        prop: &str,
        min_dims: usize,
    ) -> Option<Vec<(i64, i64)>> {
        let cn = self
            .heap
            .get(handle)
            .and_then(|o| o.as_ref())
            .map(|i| i.class_name.to_string())?;
        let mut cur = Some(cn);
        while let Some(c) = cur {
            let cd = self.module.classes.get(&c)?;
            // A property with UNPACKED dimensions (`bit [1:0][7:0] tbl [4]`)
            // is a collection: its index selects an element, not a slice.
            if cd.array_properties.contains_key(prop) || cd.array_nd_properties.contains_key(prop) {
                return None;
            }
            if let Some(dt) = cd.property_types.get(prop) {
                // §8.25: a property declared by a class type parameter
                // (`rand T w;`, T = `logic [8:0][7:0]`) has the dimensions
                // of the type this object binds to it; the declared `T`
                // has none, so `o.w[1] = 7` wrote nothing (#576).
                let bindings = std::cell::RefCell::new(Vec::new());
                let bound = self.bind_type_params_in(dt, &|n| {
                    let binding = self.obj_type_param(handle, &c, n);
                    bindings.borrow_mut().push(binding.clone());
                    binding
                });
                let bdt = bound.as_ref().unwrap_or(dt);
                // A property with an UNPACKED dimension (queue, dynamic,
                // associative) takes no lone dimension: its single-variable
                // `foreach` iterates the COLLECTION, which the collection arms
                // own; `array_properties` and `array_nd_properties` already
                // returned above.
                let collection = cd.queue_properties.contains_key(prop)
                    || cd.assoc_properties.contains_key(prop);
                let bindings = bindings.into_inner();
                let dims = self
                    .prop_type_packed_dims(handle, &c, prop, bdt, bindings, collection, min_dims);
                if dims.is_some() {
                    return dims;
                }
                // §7.4.1: a packed ARRAY of packed structs (`cand_t [0:2] a`):
                // the array dimensions alone — the struct is the element, so
                // one dimension already selects elements, not bits (#928).
                let su = self.packed_struct_with_dims(bdt)?;
                if !su.packed || su.dimensions.is_empty() {
                    return None;
                }
                return Self::packed_range_bounds(&su.dimensions, &self.module.parameters);
            }
            cur = cd.extends.clone();
        }
        None
    }

    /// The packed dimensions of the type `dt` of property `prop`, declared by
    /// `class`, when there are at least `min_dims`. A class with parameters
    /// resolves the ranges in its own specialization, where a parameter hides
    /// a module constant of its name (§8.25, §23.9, #1331). That copies the
    /// module's whole parameter table, so each specialization does it once,
    /// not each object.
    #[allow(clippy::too_many_arguments)]
    fn prop_type_packed_dims(
        &self,
        handle: usize,
        class: &str,
        prop: &str,
        dt: &DataType,
        bindings: Vec<Option<String>>,
        collection: bool,
        min_dims: usize,
    ) -> Option<Vec<(i64, i64)>> {
        let parameterized = self.class_parameter_scopes(class).iter().any(|scope| {
            let class = self.module.classes.get(*scope);
            class.is_some_and(|c| !c.param_order.is_empty() || !c.param_defaults.is_empty())
        });
        if !parameterized {
            return self.packed_dims_in(dt, &self.module.parameters, collection, min_dims);
        }
        let (base, sig) = self.object_value_spec(handle)?;
        let key = ClassParamDimsKey {
            base,
            sig,
            class: class.to_string(),
            prop: prop.to_string(),
            bindings,
            collection,
            min_dims,
            type_tables_gen: self.type_tables_gen,
        };
        if let Some(known) = self.class_param_dims_memo.borrow().get(&key) {
            return known.clone();
        }
        let dims = self
            .class_param_table(&key.base, &key.sig, class)
            .and_then(|params| self.packed_dims_in(dt, &params, collection, min_dims));
        let mut memo = self.class_param_dims_memo.borrow_mut();
        if memo.len() >= CLASS_PROP_MEMO_CAP {
            memo.clear();
        }
        memo.insert(key, dims.clone());
        dims
    }

    /// The packed dimensions of `dt`, its ranges read with `params`, when there
    /// are at least `min_dims`. §12.7.3: `packed_full_dims_chained` reports
    /// None for a LONE packed dimension (an ordinary vector, per the bit-range
    /// convention in its own comment), but a procedural `foreach (row[i])` over
    /// `bit [15:0] row` iterates that dimension's declared range. The §20.7
    /// type-query walk reports a lone dimension, and an atom's implicit one
    /// (`int`, `byte`), without that convention.
    fn packed_dims_in(
        &self,
        dt: &DataType,
        params: &HashMap<String, Value>,
        collection: bool,
        min_dims: usize,
    ) -> Option<Vec<(i64, i64)>> {
        let enough = |dims: &Vec<(i64, i64)>| dims.len() >= min_dims;
        super::elaborate::packed_full_dims_chained(dt, params, &self.module.typedef_types)
            .filter(enough)
            .or_else(|| {
                if collection {
                    return None;
                }
                let query = super::elaborate::type_query_dims_of(
                    dt,
                    Some(params),
                    Some(&self.module.typedefs),
                    Some(&self.module.typedef_types),
                );
                Some(query.dims).filter(enough)
            })
    }

    /// If `expr` is an index chain `root[i]...[k]` whose root names a class
    /// property (a bare property of `this`, not shadowed by a local or a
    /// signal, or `obj.prop` on a handle), return the handle, the property
    /// name, and the index expressions outermost first.
    pub(super) fn prop_index_chain<'e>(
        &mut self,
        expr: &'e Expression,
    ) -> Option<(usize, String, Vec<&'e Expression>)> {
        self.prop_index_chain_inner(expr, None)
    }

    /// Same as `prop_index_chain` for an `Index` already split into its base
    /// and outermost index (the eval arm destructures the node, shadowing
    /// the whole expression).
    pub(super) fn prop_index_chain_parts<'e>(
        &mut self,
        base: &'e Expression,
        outer: &'e Expression,
    ) -> Option<(usize, String, Vec<&'e Expression>)> {
        self.prop_index_chain_inner(base, Some(outer))
    }

    pub(super) fn prop_index_chain_inner<'e>(
        &mut self,
        expr: &'e Expression,
        outer: Option<&'e Expression>,
    ) -> Option<(usize, String, Vec<&'e Expression>)> {
        let mut rev: Vec<&'e Expression> = Vec::new();
        if let Some(o) = outer {
            rev.push(o);
        }
        let mut cur = expr;
        while let ExprKind::Index { expr: b, index } = &cur.kind {
            rev.push(index);
            cur = b;
        }
        if rev.is_empty() {
            return None;
        }
        let (handle, prop) = self.prop_chain_root(cur)?;
        rev.reverse();
        Some((handle, prop, rev))
    }

    /// The object and member a plain or handle-qualified member reference
    /// names (`w`, `o.w`, `y.a.w`, `expr.w`), for the packed-property
    /// select paths.
    pub(super) fn prop_chain_root(&mut self, cur: &Expression) -> Option<(usize, String)> {
        Some(match &cur.kind {
            ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
                let name = &h.path[0].name.name;
                if self
                    .local_stack
                    .last()
                    .is_some_and(|f| f.contains_key(name))
                    // §8.4, §23.9: a property of `this` hides a same-named
                    // design variable.
                    || (self.signal_name_to_id.contains_key(name.as_str())
                        && !self.this_prop_hides(name))
                {
                    return None;
                }
                let handle = self.this_stack.last().copied().flatten()?;
                let has = self
                    .heap
                    .get(handle)
                    .and_then(|o| o.as_ref())
                    .is_some_and(|i| i.contains_prop(name));
                if !has {
                    return None;
                }
                (handle, name.clone())
            }
            ExprKind::Ident(h)
                if h.path.len() == 2 && h.path.iter().all(|s| s.selects.is_empty()) =>
            {
                let obj = self.eval_ident_handle(&h.path[0].name.name)?;
                if obj == 0 || obj >= self.heap.len() {
                    return None;
                }
                (obj, h.path[1].name.name.clone())
            }
            // `y.a.w[i][j]`: a member of an object reached through a chain
            // of handle members.
            ExprKind::Ident(h)
                if h.root.is_none()
                    && h.path.len() > 2
                    && h.path.iter().all(|s| s.selects.is_empty()) =>
            {
                let mut obj = self.eval_ident_handle(&h.path[0].name.name)?;
                for seg in &h.path[1..h.path.len() - 1] {
                    if obj == 0 || obj >= self.heap.len() {
                        return None;
                    }
                    self.prop_class_type(obj, &seg.name.name)?;
                    obj = self.member_handle(obj, &seg.name.name)?;
                }
                if obj == 0 || obj >= self.heap.len() {
                    return None;
                }
                (obj, h.path.last()?.name.name.clone())
            }
            ExprKind::MemberAccess(bx_member_access) => {let (base, member) = (&bx_member_access.expr, &bx_member_access.member);
                let obj = self.eval_handle_expr(base)?;
                if obj == 0 || obj >= self.heap.len() {
                    return None;
                }
                (obj, member.name.clone())
            }
            _ => return None,
        })
    }

    /// The packed value `prop` of `h` and its indices `idx_exprs` select
    /// into: the property itself when it is a multi-dimensional packed
    /// array, or (§7.4) an element of a fixed unpacked array property whose
    /// element type is one (`bit [3:0][7:0] arr [3]`, `arr[i][2]`), the
    /// unpacked indices consumed. Returns the value, its packed dimensions
    /// and the packed indices.
    pub(super) fn class_packed_operand(
        &mut self,
        h: usize,
        prop: &str,
        idx_exprs: &[&Expression],
    ) -> Option<(Value, Vec<(i64, i64)>, Vec<Value>, ClassPackedStore)> {
        if let Some(dims) = self.class_prop_packed_dims(h, prop) {
            let base = self.read_member_value(h, prop)?;
            let idx = idx_exprs.iter().map(|ie| self.eval_expr(ie)).collect();
            return Some((base, dims, idx, ClassPackedStore::Prop));
        }
        if idx_exprs.is_empty() {
            return None;
        }
        let (udims, _) = self.fixed_foreach_dims(h, prop)?;
        if idx_exprs.len() < udims.len() {
            return None;
        }
        let mut cn = self
            .heap
            .get(h)
            .and_then(|o| o.as_ref())
            .map(|i| i.class_name.to_string())?;
        let dt = loop {
            let cd = self.module.classes.get(&cn)?;
            if let Some(dt) = cd.property_types.get(prop) {
                break dt.clone();
            }
            cn = cd.extends.clone()?;
        };
        let pdims = super::elaborate::packed_full_dims_chained(
            &dt,
            &self.module.parameters,
            &self.module.typedef_types,
        )?;
        if pdims.len() < 2 {
            return None;
        }
        let idx: Vec<Value> = idx_exprs.iter().map(|ie| self.eval_expr(ie)).collect();
        let mut sfx = String::new();
        for v in &idx[..udims.len()] {
            sfx.push_str(&format!("[{}]", v.to_i64()?));
        }
        let elem = self.class_elem_load(h, prop, &sfx)?;
        let store = ClassPackedStore::ElemSuffix(sfx);
        Some((elem, pdims, idx[udims.len()..].to_vec(), store))
    }

    /// §7.4.2/§7.4.1: WRITE counterpart of [`Self::class_packed_operand`] —
    /// `d.arr[1][2] = v`, `d.arr[1][8:0] = v`, `d.w[i][4 +: 2] = v` (also
    /// bare `arr[1][2]` in a method). Resolves the element and its packed
    /// dims through the same walk the read uses, splices the fitted value
    /// into the addressed element(s) of the next packed dimension, and
    /// stores the element back under the same per-instance key. `None`
    /// when the lvalue is not such a member chain (the caller falls
    /// through); `Some(false)` for an x/z or out-of-range select (§11.5.1:
    /// the write selects nothing).
    pub(super) fn class_packed_elem_sel_write(
        &mut self,
        lhs: &Expression,
        val: &Value,
    ) -> Option<bool> {
        use crate::ast::expr::RangeKind;
        let (base, tail_bit, tail_range) = match &lhs.kind {
            ExprKind::Index { expr, index } => (expr, Some(index), None),
            ExprKind::RangeSelect(bx_range_select) => { let (expr, kind, left, right) = (&bx_range_select.expr, &bx_range_select.kind, &bx_range_select.left, &bx_range_select.right); (expr, None, Some((*kind, left, right))) },
            _ => return None,
        };
        // Unpacked-index chain below the trailing select.
        let mut idx_exprs: Vec<&Expression> = Vec::new();
        let mut cur = base;
        while let ExprKind::Index { expr: b, index } = &cur.kind {
            idx_exprs.push(index);
            cur = b;
        }
        idx_exprs.reverse();
        if idx_exprs.is_empty() {
            // A single select on the property itself is
            // `class_packed_elem_ref`'s case (hooked earlier).
            return None;
        }
        let (h, prop) = self.prop_chain_root(cur)?;
        let (elem, dims, pidx, store) = self.class_packed_operand(h, &prop, &idx_exprs)?;
        let depth = pidx.len();
        let &(dl, dr) = dims.get(depth)?;
        let (lo_b, hi_b) = (dl.min(dr), dl.max(dr));
        let ew = Self::packed_chain_width(elem.width as u64, &dims, depth + 1);
        // Offset of any packed selects already consumed by the operand
        // walk (`w[i][k] = v`, property itself multi-dim): the tail indexes
        // the element `pidx` addressed, not bit 0 of the property.
        let (mut lsb, _) = Self::packed_chain_slice(elem.width as u64, &dims, &pidx)?;
        let slot = |k: i64| {
            if dl >= dr { k - lo_b } else { hi_b - k }
        };
        let (first, last, n) = match (tail_bit, tail_range) {
            (Some(ix), _) => {
                let v = self.eval_expr(ix);
                if v.has_xz() || v.is_real {
                    return Some(false); // §11.5.1: x/z index selects nothing
                }
                let k = v.to_i64()?;
                if k < lo_b || k > hi_b {
                    return Some(false); // out-of-range select: no write
                }
                (k, k, 1i64)
            }
            (_, Some((kind, left, right))) => {
                let l = self.eval_expr(left);
                let r = self.eval_expr(right);
                let (a, b) = match (l.to_i64(), r.to_i64()) {
                    (Some(a), Some(b)) if !l.has_xz() && !r.has_xz() => match kind {
                        RangeKind::Constant => (a, b),
                        RangeKind::IndexedUp => (a, a + b - 1),
                        RangeKind::IndexedDown => (a - b + 1, a),
                    },
                    _ => return Some(false),
                };
                if a < lo_b || a > hi_b || b < lo_b || b > hi_b {
                    return Some(false); // out-of-range select: no write
                }
                (a, b, (a - b).abs() + 1)
            }
            _ => return None,
        };
        lsb += slot(first).min(slot(last)) as u64 * ew;
        let out_w = (n as u64 * ew) as u32;
        if lsb + out_w as u64 > elem.width as u64 {
            return None;
        }
        let piece = val.resize_for_assign(out_w);
        let mut nv = elem.clone();
        for i in 0..(out_w as usize) {
            nv.set_bit(lsb as usize + i, piece.get_bit(i));
        }
        if nv == elem {
            return Some(false);
        }
        match store {
            ClassPackedStore::Prop => {
                if let Some(Some(inst)) = self.heap.get_mut(h) {
                    inst.write_prop(&prop, nv);
                } else {
                    return Some(false);
                }
            }
            ClassPackedStore::ElemSuffix(sfx) => {
                self.class_elem_store(h, &prop, &sfx, nv);
            }
        }
        Some(true)
    }

    /// §7.4.1/§11.5.1: a part-select of a multi-dimensional packed class
    /// property, after any element selects (`w[5][8:5]`, `w[6:5]`,
    /// `y.a.w[i][4 +: 2]`): the labels of the next dimension, each
    /// spanning one element of it. None when `base` is not such a
    /// property.
    pub(super) fn class_packed_part_select(
        &mut self,
        base: &Expression,
        kind: crate::ast::expr::RangeKind,
        left: &Expression,
        right: &Expression,
    ) -> Option<Value> {
        let mut idx_exprs: Vec<&Expression> = Vec::new();
        let mut cur = base;
        while let ExprKind::Index { expr: b, index } = &cur.kind {
            idx_exprs.push(index);
            cur = b;
        }
        idx_exprs.reverse();
        let (h, prop) = self.prop_chain_root(cur)?;
        let (base_v, dims, idx, _) = self.class_packed_operand(h, &prop, &idx_exprs)?;
        let &(dl, dr) = dims.get(idx.len())?;
        let l = self.eval_expr(left);
        let r = self.eval_expr(right);
        let count = (dl - dr).unsigned_abs() + 1;
        let ew = Self::packed_chain_width(base_v.width as u64, &dims, idx.len() + 1);
        let (first, last) = match (l.to_i64(), r.to_i64()) {
            (Some(a), Some(b)) if !l.has_xz() && !r.has_xz() => match kind {
                crate::ast::expr::RangeKind::Constant => (a, b),
                crate::ast::expr::RangeKind::IndexedUp => (a, a + b - 1),
                crate::ast::expr::RangeKind::IndexedDown => (a - b + 1, a),
            },
            _ => (i64::MIN, i64::MIN),
        };
        let n = (first - last).unsigned_abs() + 1;
        let out_w = (n * ew) as u32;
        let Some((blsb, _)) = Self::packed_chain_slice(base_v.width as u64, &dims, &idx) else {
            return Some(Value::new(out_w));
        };
        let lo_b = dl.min(dr);
        let slot = |k: i64| -> Option<u64> {
            let off = k - lo_b;
            if off < 0 || off as u64 >= count {
                return None;
            }
            Some(if dl >= dr {
                off as u64
            } else {
                count - 1 - off as u64
            })
        };
        let (Some(a), Some(b)) = (slot(first), slot(last)) else {
            return Some(Value::new(out_w));
        };
        let lsb = blsb + a.min(b) * ew;
        Some(base_v.range_select((lsb + out_w as u64 - 1) as usize, lsb as usize))
    }

    /// Is `e` an index or part-select whose base is itself an index or a
    /// member access (`p[1][3:0]`, `s.f[2]`)? The cheap shape test that
    /// gates `frame_packed_chain` on the assignment and read paths.
    #[inline(always)]
    pub(super) fn select_of_select(e: &Expression) -> bool {
        let expr = match &e.kind {
            ExprKind::Index { expr, .. } => expr,
            ExprKind::RangeSelect(__z) => &__z.expr,
            _ => return false,
        };
        matches!(
            expr.kind,
            ExprKind::Index { .. } | ExprKind::MemberAccess(_) | ExprKind::Paren(_)
        ) || matches!(&expr.kind, ExprKind::Ident(h) if h.path.len() > 1)
    }

    /// §7.4.1/§11.5.1: the declared range `(left, right)` of `name` when the
    /// innermost call frame holds it as a plain one-dimensional packed vector
    /// (a task or function local, formal or return variable): the leftmost
    /// bound labels the most significant bit, so `n[0]` of `reg [0:7] n` is
    /// bit 7 and `n[1]` of `reg [8:1] n` is bit 0. A declaration that
    /// registered no range is `[w-1:0]`. None for a name the frame does not
    /// hold and for a real, string, collection, packed array or struct,
    /// whose selects keep their own paths. The frame's variable hides a
    /// design variable of its name, whose range belongs to the design.
    pub(super) fn frame_vector_range(&self, name: &str) -> Option<(i64, i64)> {
        let cur = self.local_stack.last()?.get(name)?;
        if cur.is_real || cur.width == 0 {
            return None;
        }
        let m = &self.module;
        if m.packed_signal_elem_widths.contains_key(name)
            || m.packed_struct_fields.contains_key(name)
            || m.arrays.contains_key(name)
            || m.dynamic_arrays.contains(name)
            || m.associative_arrays.contains_key(name)
            || m.queue_vars.contains(name)
            || self.dyn_name_lookup(name).is_some()
            || self.frame_name_is_string(name)
        {
            return None;
        }
        match m.packed_full_dims.get(name).map(|d| d.as_slice()) {
            None => Some((cur.width as i64 - 1, 0)),
            Some(&[(l, r)]) if l.abs_diff(r) + 1 == u64::from(cur.width) => Some((l, r)),
            Some(_) => None,
        }
    }

    /// Whether the frame variable `name` is a multi-dimension packed array
    /// (has a registered element width), so its element selects keep packed
    /// geometry even though it is frame-bound and would otherwise hide a
    /// same-named design vector with its own geometry (P2 #3039).
    pub(super) fn frame_packed_array(&self, name: &str) -> bool {
        self.module.packed_signal_elem_widths.contains_key(name)
    }

    /// Whether the frame variable `name` has a 2-state declared type
    /// (§6.11.2: it stores and reads x/z bits as 0).
    fn frame_var_two_state(&self, name: &str) -> bool {
        self.module.var_decl_types.get(name).is_some_and(|dt| {
            super::elaborate::is_type_two_state_resolved(dt, &self.module.typedef_types)
        })
    }

    /// The physical bits `[lo, hi]` a bit-select (`right` is None) or a
    /// part-select of a vector declared `range` names, from its labels
    /// (§11.5.1: `b +: w` is labels b..b+w-1, `b -: w` is b-w+1..b); bits
    /// outside the vector are included, to be dropped by the caller. None
    /// when a bound is x/z or an indexed width is not positive: the select
    /// then names no bits.
    fn frame_select_bits(
        &mut self,
        range: (i64, i64),
        kind: Option<RangeKind>,
        left: &Expression,
        right: Option<&Expression>,
    ) -> Option<(i64, i64)> {
        let a = self.eval_expr(left).to_index()?;
        let b = match (kind, right) {
            (Some(kind), Some(right)) => {
                let n = self.eval_expr(right).to_index()?;
                match kind {
                    RangeKind::Constant => n,
                    RangeKind::IndexedUp if n > 0 => a.checked_add(n - 1)?,
                    RangeKind::IndexedDown if n > 0 => a.checked_sub(n - 1)?,
                    _ => return None,
                }
            }
            _ => a,
        };
        let (pa, pb) = (
            super::event_bits::label_to_phys(range, a),
            super::event_bits::label_to_phys(range, b),
        );
        Some((pa.min(pb), pa.max(pb)))
    }

    /// §7.4.1/§11.5.1: read a bit-select (`right` is None) or a part-select
    /// of a plain vector the innermost call frame holds, at the bits its
    /// declared range labels (`frame_vector_range`). Bits outside the vector
    /// read x, or 0 in a 2-state variable. None when `base` is not such a
    /// variable.
    pub(super) fn frame_vector_select_read(
        &mut self,
        base: &Expression,
        kind: Option<RangeKind>,
        left: &Expression,
        right: Option<&Expression>,
    ) -> Option<Value> {
        let ExprKind::Ident(h) = &base.kind else {
            return None;
        };
        let name = self.frame_bound_bare_name(h)?;
        let range = self.frame_vector_range(name)?;
        let w = match self.frame_select_bits(range, kind, left, right) {
            Some((lo, hi)) => {
                let cur = self.frame_get(name)?;
                let v = cur.range_select_signed(hi, lo);
                if v.has_xz() && (lo < 0 || hi >= i64::from(cur.width)) {
                    // Out-of-range bits read as the variable's default.
                    if self.frame_var_two_state(name) {
                        let cur = self.local_stack.last()?.get(name)?;
                        let mut z = Value::zero(v.width);
                        let first = lo.max(0);
                        let last = hi.min(i64::from(cur.width) - 1);
                        if first <= last {
                            z.copy_bits_from(
                                (first - lo) as usize,
                                cur,
                                first as usize,
                                (last - first + 1) as usize,
                            );
                        }
                        return Some(z);
                    }
                }
                return Some(v);
            }
            None => match (kind, right) {
                // §11.5.1: an x/z bound reads x at the select's width; an
                // indexed width is a constant expression.
                (Some(RangeKind::Constant), _) | (None, _) => 1,
                (Some(_), Some(r)) => self
                    .eval_expr(r)
                    .to_index()
                    .and_then(|n| u32::try_from(n).ok())
                    .filter(|&n| n > 0)
                    .unwrap_or(1),
                (Some(_), None) => 1,
            },
        };
        Some(if self.frame_var_two_state(name) {
            Value::zero(w)
        } else {
            Value::new(w)
        })
    }

    /// §7.4.1/§11.5.1: write `val` through a bit-select (`right` is None) or
    /// a part-select of a plain vector the innermost call frame holds, at the
    /// bits its declared range labels (`frame_vector_range`). The write arms
    /// below resolve the label against the design's range tables, which hold
    /// module variables only, so `n[0] = 1'b1` on a local `reg [0:7] n` set
    /// bit 0 instead of bit 7, and a local beside a same-named design
    /// variable wrote that variable. Bits outside the vector, and a select
    /// with an x/z bound, write nothing. None when `base` is not such a
    /// variable.
    pub(super) fn frame_vector_select_write(
        &mut self,
        base: &Expression,
        kind: Option<RangeKind>,
        left: &Expression,
        right: Option<&Expression>,
        val: &Value,
    ) -> Option<bool> {
        let ExprKind::Ident(h) = &base.kind else {
            return None;
        };
        let name = self.frame_bound_bare_name(h)?;
        let range = self.frame_vector_range(name)?;
        let Some((lo, hi)) = self.frame_select_bits(range, kind, left, right) else {
            return Some(false);
        };
        let n = u32::try_from(hi - lo + 1).ok()?;
        let mut v = if val.is_real {
            Self::real_to_int(val.to_f64(), n)
        } else {
            val.resize_for_assign(n)
        };
        // §6.11.2: a 2-state variable stores x/z bits as 0.
        if v.has_xz() && self.frame_var_two_state(name) {
            v = v.to_two_state();
        }
        let width = i64::from(self.local_stack.last()?.get(name)?.width);
        let (first, last) = (lo.max(0), hi.min(width - 1));
        if first > last {
            return Some(false);
        }
        let changed = self.local_stack.last_mut()?.make_mut().get_mut(name)?.copy_bits_from(
            first as usize,
            &v,
            (first - lo) as usize,
            (last - first + 1) as usize,
        );
        // §6.21: a static local's live cell takes the write too.
        if changed && let Some(key) = self.packed_local_static_key(name) {
            let cur = self.local_stack.last()?.get(name)?.clone();
            self.static_local_vars.insert(key, cur);
        }
        Some(changed)
    }

    /// A select of a select of a variable the innermost call frame owns (a
    /// task or function local, formal or return value): `p[1][3:0]`,
    /// `p[0][7]`, `p[i][j][k +: 2]`, `a[i].f[3]`, `s.m[1][7:4]`. Returns the
    /// variable's identifier and name and the selects, root first. `None`
    /// for a non-frame root. A single select is also accepted when capturing
    /// a persistent local's NBA; ordinary reads/writes use `select_of_select`.
    pub(super) fn frame_packed_chain<'e>(
        &self,
        e: &'e Expression,
    ) -> Option<(
        std::borrow::Cow<'e, Expression>,
        &'e str,
        Vec<PendingSel<'e>>,
    )> {
        let mut steps = Vec::new();
        let mut cur = e;
        loop {
            match &cur.kind {
                ExprKind::Index { expr, index } => {
                    steps.push(PendingSel::Index(index));
                    cur = expr;
                }
                // §11.5.1: only the last select may be a part-select.
                ExprKind::RangeSelect(bx_range_select1) if steps.is_empty() => {let (expr, kind, left, right) = (&bx_range_select1.expr, &bx_range_select1.kind, &bx_range_select1.left, &bx_range_select1.right);
                    steps.push(PendingSel::Range {
                        kind: *kind,
                        left,
                        right,
                    });
                    cur = expr;
                }
                ExprKind::MemberAccess(bx_member_access1) => {let (expr, member) = (&bx_member_access1.expr, &bx_member_access1.member);
                    steps.push(PendingSel::Member(member.name.as_str()));
                    cur = expr;
                }
                ExprKind::Paren(x) => cur = x,
                _ => break,
            }
        }
        let ExprKind::Ident(h) = &cur.kind else {
            return None;
        };
        if h.root.is_some() || h.path.is_empty() {
            return None;
        }
        let name = h.path[0].name.name.as_str();
        if !self.local_stack.last().is_some_and(|f| {
            f.contains_key(name)
                || (self.any_struct_formal_markers && f.contains_key(&format!("{name}.")))
        }) && !self.hoisted_sub_static_names.contains(name)
        {
            return None;
        }
        steps.reverse();
        let root = if h.path.len() == 1 && h.path[0].selects.is_empty() {
            std::borrow::Cow::Borrowed(cur)
        } else {
            // Elaboration flattens module-task members into an identifier
            // path; class methods retain MemberAccess nodes. Both denote
            // the same declared packed geometry (§7.4.1 / §23.9).
            let mut prefix = Vec::new();
            for (i, segment) in h.path.iter().enumerate() {
                if i != 0 {
                    prefix.push(PendingSel::Member(segment.name.name.as_str()));
                }
                prefix.extend(segment.selects.iter().map(PendingSel::Index));
            }
            prefix.extend(steps);
            steps = prefix;
            let mut identifier = h.clone();
            identifier.path.truncate(1);
            identifier.path[0].selects.clear();
            identifier.cached_signal_id = crate::ast::cache::SignalCache::new(None);
            identifier.cached_resolved_name = crate::ast::cache::NameCache::new();
            std::borrow::Cow::Owned(Expression::new(ExprKind::Ident(Box::new(*identifier)), cur.span))
        };
        if steps.is_empty() {
            return None;
        }
        Some((root, name, steps))
    }

    /// `frame_packed_chain` placed on the variable's declared type: the
    /// identifier, name, selects and their `packed_hops`, and whether the
    /// type is 2-state. `None` for a collection (its elements have their own
    /// storage), a type with no packed layout, or a frame value whose width
    /// is not the declared one.
    #[allow(clippy::type_complexity)]
    pub(super) fn frame_packed_target<'e>(
        &self,
        e: &'e Expression,
    ) -> Option<(
        std::borrow::Cow<'e, Expression>,
        &'e str,
        Vec<PendingSel<'e>>,
        Vec<PackedHop>,
        bool,
    )> {
        let (root, name, steps) = self.frame_packed_chain(e)?;
        if self.has_array_entry(name)
            || self.has_dynamic_array(name)
            || self.has_assoc_entry(name)
            || self.has_queue_var(name)
        {
            return None;
        }
        // A suspended task keeps its typedef in the process-local frame.
        // Another task may meanwhile bind a same-named formal of a different
        // type, replacing the shared var_decl_types / packed-element tables.
        // Resolve the active declaration before consulting those tables.
        // The frame records a local's typedef name only, which is not the
        // whole type of a packed array of it (`e8_t [1:0] a`), so a type
        // whose geometry does not fit the cell falls back to the module's
        // declaration.
        let (dt, unpacked, _) = self.query_root_decl_type(name)?;
        if !unpacked.is_empty() {
            return None;
        }
        let (root, steps, hops, two) = self
            .frame_packed_geometry(&dt, root.clone(), name, &steps)
            .or_else(|| {
            let dt = self.module.var_decl_types.get(name)?;
            self.frame_packed_geometry(dt, root, name, &steps)
        })?;
        Some((root, name, steps, hops, two))
    }

    /// `frame_packed_target`'s layout of the selects `steps` of frame
    /// variable `name` declared `dt`, when it fits the variable's cell.
    #[allow(clippy::type_complexity)]
    fn frame_packed_geometry<'e, 't>(
        &'t self,
        mut dt: &'t DataType,
        mut root: std::borrow::Cow<'e, Expression>,
        name: &'e str,
        steps: &[PendingSel<'e>],
    ) -> Option<(
        std::borrow::Cow<'e, Expression>,
        Vec<PendingSel<'e>>,
        Vec<PackedHop>,
        bool,
    )> {
        let mut steps = steps.to_vec();
        let mut cell = std::borrow::Cow::Borrowed(name);
        // Unpacked structs are stored as individual frame leaves (`req.data`),
        // not as a packed value at `req`. Walk to that leaf, then use the
        // member's declared packed geometry for the remaining selects. Never
        // derive its shape from a different activation's name-keyed metadata.
        while let DataType::Struct(su) = self.resolve_dt_ref(dt)
            && !su.packed
        {
            let PendingSel::Member(member) = steps.first()? else {
                return None;
            };
            let member_dt = Self::struct_member_type(su, member)?;
            cell = std::borrow::Cow::Owned(format!("{cell}.{member}"));
            root = std::borrow::Cow::Owned(Self::append_member_expr(root.as_ref(), member));
            dt = member_dt;
            steps.remove(0);
        }
        if steps.is_empty() {
            return None;
        }
        let (hops, total, two) = self.packed_hops(dt, &steps)?;
        let valid = if let Some(cur) = self.local_stack.last().and_then(|f| f.get(cell.as_ref())) {
            !cur.is_real && cur.width == total
        } else if self.hoisted_sub_static_names.contains(name) {
            self.get_signal_value_by_name(name)
                .is_some_and(|cur| !cur.is_real && cur.width == total)
        } else {
            false
        };
        if !valid {
            return None;
        }
        Some((root, steps, hops, two))
    }

    /// The packed layout of `dt`: its packed dimensions, outermost first and
    /// through typedefs, then the element below them — a packed struct or
    /// union, or `None` for a single bit — and that element's width. An
    /// integer atom is a vector `[w-1:0]`; an enum has its base type's layout
    /// (`int` by default). `None` for a type with
    /// no packed layout (class, string, real, unpacked or tagged aggregate)
    /// or a bound that is not constant.
    pub(super) fn packed_shape<'a>(
        &'a self,
        dt: &'a DataType,
    ) -> Option<(
        Vec<(i64, i64)>,
        Option<&'a crate::ast::types::StructUnionType>,
        u32,
    )> {
        use crate::ast::types::PackedDimension;
        fn bounds(
            ds: &[PackedDimension],
            params: &HashMap<String, Value>,
            out: &mut Vec<(i64, i64)>,
        ) -> Option<()> {
            for d in ds {
                let PackedDimension::Range { left, right, .. } = d else {
                    return None;
                };
                out.push((
                    super::elaborate::const_eval_i64_with_params(left, Some(params))?,
                    super::elaborate::const_eval_i64_with_params(right, Some(params))?,
                ));
            }
            Some(())
        }
        let params = &self.module.parameters;
        let typedefs: Option<&HashMap<String, u32>> = Some(&self.module.typedefs);
        let mut dims = Vec::new();
        let mut cur = dt;
        for _ in 0..32 {
            match cur {
                DataType::TypeReference {
                    name, dimensions, ..
                } => {
                    bounds(dimensions, params, &mut dims)?;
                    cur = super::elaborate::lookup_scoped_type(name, &self.module.typedef_types)?;
                }
                DataType::IntegerVector { dimensions, .. }
                | DataType::Implicit { dimensions, .. } => {
                    bounds(dimensions, params, &mut dims)?;
                    return Some((dims, None, 1));
                }
                DataType::IntegerAtom { .. } => {
                    let w = resolve_type_width(cur, Some(params), typedefs);
                    dims.push((w as i64 - 1, 0));
                    return Some((dims, None, 1));
                }
                // §6.19: the base type lays out an enum's bits, so its range
                // labels them (`enum logic [8:1]`); the default base is int.
                DataType::Enum(e) => {
                    bounds(&e.dimensions, params, &mut dims)?;
                    let Some(b) = e.base_type.as_deref() else {
                        dims.push((31, 0));
                        return Some((dims, None, 1));
                    };
                    cur = b;
                }
                DataType::Struct(su) if su.packed && !su.tagged => {
                    bounds(&su.dimensions, params, &mut dims)?;
                    let ws = su.members.iter().flat_map(|m| {
                        let w = resolve_type_width(&m.data_type, Some(params), typedefs);
                        m.declarators.iter().map(move |_| w)
                    });
                    let w = if matches!(su.kind, crate::ast::types::StructUnionKind::Union) {
                        ws.max()?
                    } else {
                        ws.sum::<u32>()
                    };
                    return Some((dims, Some(su), w));
                }
                _ => return None,
            }
        }
        None
    }

    /// §7.2.1/§7.3.1: the bit offset of member `name` within one `su` and
    /// its declared type. The first member of a packed struct is the most
    /// significant; every member of a packed union starts at bit 0.
    pub(super) fn packed_member_at<'a>(
        &self,
        su: &'a crate::ast::types::StructUnionType,
        name: &str,
    ) -> Option<(u32, &'a DataType)> {
        let union = matches!(su.kind, crate::ast::types::StructUnionKind::Union);
        let mut off = 0u32;
        for m in su.members.iter().rev() {
            let w = resolve_type_width(
                &m.data_type,
                Some(&self.module.parameters),
                Some(&self.module.typedefs),
            );
            for d in m.declarators.iter().rev() {
                if d.name.name == name {
                    return Some((if union { 0 } else { off }, &m.data_type));
                }
                off += w;
            }
        }
        None
    }

    /// Walk the selects `steps` (root first) down the declared type `dt` and
    /// record how each addresses the value it applies to, without
    /// evaluating anything: an index or part-select takes the next packed
    /// dimension (a packed struct with none left is a vector of its bits), a
    /// member moves to its field. Also returns the width of `dt`. `None`
    /// when the type has no packed layout or a step does not fit it.
    pub(super) fn packed_hops(
        &self,
        dt: &DataType,
        steps: &[PendingSel],
    ) -> Option<(Vec<PackedHop>, u32, bool)> {
        fn width(dims: &[(i64, i64)], bw: u32) -> Option<u32> {
            dims.iter().try_fold(bw, |w, &(l, r)| {
                w.checked_mul(u32::try_from((l - r).unsigned_abs() + 1).ok()?)
            })
        }
        let (mut dims, mut agg, mut bw) = self.packed_shape(dt)?;
        let total = width(&dims, bw)?;
        let mut two = super::elaborate::is_type_two_state_resolved(dt, &self.module.typedef_types);
        let mut hops = Vec::with_capacity(steps.len());
        let mut d = 0usize;
        for step in steps {
            match step {
                PendingSel::Index(_) | PendingSel::Range { .. } => {
                    if let Some(&(l, r)) = dims.get(d) {
                        d += 1;
                        hops.push(PackedHop::Dim {
                            l,
                            r,
                            ew: width(&dims[d..], bw)?,
                        });
                    } else if agg.take().is_some() {
                        hops.push(PackedHop::Dim {
                            l: bw as i64 - 1,
                            r: 0,
                            ew: 1,
                        });
                        bw = 1;
                    } else {
                        return None;
                    }
                }
                PendingSel::Member(m) => {
                    let su = agg.filter(|_| d == dims.len())?;
                    let (off, mdt) = self.packed_member_at(su, m)?;
                    let (md, ma, mb) = self.packed_shape(mdt)?;
                    let mw = resolve_type_width(
                        mdt,
                        Some(&self.module.parameters),
                        Some(&self.module.typedefs),
                    );
                    if width(&md, mb)? != mw {
                        return None;
                    }
                    hops.push(PackedHop::Field { off, w: mw });
                    two = super::elaborate::is_type_two_state_resolved(
                        mdt,
                        &self.module.typedef_types,
                    );
                    (dims, agg, bw, d) = (md, ma, mb, 0);
                }
            }
        }
        Some((hops, total, two))
    }

    /// Evaluate the selects `steps` placed by `packed_hops`, in order. Returns
    /// the width of the select and, unless an index is x/z or out of range
    /// (§11.5.1: the select then names no bits), `(lsb, src, len)`: the `len`
    /// bits it names that exist, from bit `lsb` of the variable and bit `src`
    /// of the select's value. A part-select partly out of range keeps the
    /// bits in range only.
    pub(super) fn packed_hops_eval(
        &mut self,
        hops: &[PackedHop],
        steps: &[PendingSel],
    ) -> (u32, Option<(u64, u64, u64)>) {
        fn int(sim: &mut Simulator, e: &Expression) -> Option<i64> {
            let v = sim.eval_expr(e);
            v.to_i64().filter(|_| !v.has_xz() && !v.is_real)
        }
        let mut lsb = 0u64;
        // Every index is evaluated, in order, even past an invalid one.
        let mut ok = true;
        for (k, (hop, step)) in hops.iter().zip(steps).enumerate() {
            let (l, r, ew) = match *hop {
                // A chain that ends at a member (`s.f <= v`) names all of it.
                PackedHop::Field { off, w } if k + 1 == hops.len() => {
                    let lsb = lsb + off as u64;
                    return (w, (ok && w > 0).then_some((lsb, 0, w as u64)));
                }
                PackedHop::Field { off, .. } => {
                    lsb += off as u64;
                    continue;
                }
                PackedHop::Dim { l, r, ew } => (l, r, ew),
            };
            // Labels of the first and last element selected, and the element
            // count when they are unknown.
            let (ends, elems) = match step {
                PendingSel::Index(ix) => (int(self, ix).map(|i| (i, i)), 1),
                PendingSel::Range { kind, left, right } => {
                    let (a, n) = (int(self, left), int(self, right));
                    let up = matches!(kind, RangeKind::IndexedUp);
                    match kind {
                        RangeKind::Constant => (a.zip(n), 1),
                        _ => (
                            a.zip(n.filter(|&n| n > 0)).map(|(a, n)| {
                                let b = if up {
                                    a.saturating_add(n - 1)
                                } else {
                                    a.saturating_sub(n - 1)
                                };
                                (a, b)
                            }),
                            n.unwrap_or(1),
                        ),
                    }
                }
                PendingSel::Member(_) => (None, 1),
            };
            let Some((a, b)) = ends else {
                ok = false;
                if k + 1 == hops.len() {
                    let w = elems.max(1).saturating_mul(ew as i64);
                    return (u32::try_from(w).unwrap_or(0), None);
                }
                continue;
            };
            // Slot of a label counted from the least significant element;
            // linear, so a label outside `[l:r]` lands outside `0..count`.
            let slot = |i: i64| {
                if l >= r {
                    i.saturating_sub(r)
                } else {
                    r.saturating_sub(i)
                }
            };
            let count = (l - r).abs() + 1;
            let n = i64::try_from(a.abs_diff(b))
                .unwrap_or(i64::MAX)
                .saturating_add(1);
            let lo = slot(a).min(slot(b));
            if k + 1 < hops.len() {
                ok &= lo >= 0 && lo < count;
                if ok {
                    lsb += lo as u64 * ew as u64;
                }
                continue;
            }
            let w = u32::try_from(n.saturating_mul(ew as i64)).unwrap_or(0);
            let (first, last) = (lo.max(0), lo.saturating_add(n - 1).min(count - 1));
            if !ok || w == 0 || first > last {
                return (w, None);
            }
            let ew = ew as u64;
            return (
                w,
                Some((
                    lsb + first as u64 * ew,
                    (first - lo) as u64 * ew,
                    (last - first + 1) as u64 * ew,
                )),
            );
        }
        (0, None)
    }

    /// §7.4.1/§7.2.1/§11.5.1: store `val` through a select of a select of a
    /// packed variable the innermost call frame owns (`frame_packed_chain`).
    /// The select arms resolve a nested select of a multidimensional packed
    /// array or of a packed array of structs against the module signal table
    /// only, so the same write to a task or function local was dropped:
    /// `p[1][3:0] = v` and `p[0][7] = b` left `p` unchanged. Walk the
    /// local's declared type instead and splice the bits into its frame
    /// value. `None` when `lhs` is not such a select (the arms below take
    /// it); `Some(false)` when it names no bits.
    pub(super) fn frame_packed_select_write(
        &mut self,
        lhs: &Expression,
        val: &Value,
    ) -> Option<bool> {
        let (root, _, steps, hops, two) = self.frame_packed_target(lhs)?;
        let (w, sel) = self.packed_hops_eval(&hops, &steps);
        let Some((lsb, src, len)) = sel else {
            return Some(false);
        };
        let mut v = if val.is_real {
            Self::real_to_int(val.to_f64(), w)
        } else {
            val.resize_for_assign(w)
        };
        // §6.11.2: a 2-state variable stores x/z bits as 0.
        if two && v.has_xz() {
            v = v.to_two_state();
        }
        // §6.21: selected stores use the same live cell as whole stores.
        // A frame snapshot can be stale after a recursive static-local write.
        let mut stored = self.eval_expr(root.as_ref());
        let changed = stored.copy_bits_from(lsb as usize, &v, src as usize, len as usize);
        if changed {
            self.assign_value(root.as_ref(), &stored);
        }
        Some(changed)
    }

    /// The read of `frame_packed_select_write`'s selects, through the same
    /// walk, so a read returns the bits a write stores. The generic arms
    /// place a select below a struct member at the member's raw bit
    /// positions, so `s.f[4:1]` of a member declared `[8:1]` read the wrong
    /// bits (§7.4.1). Bits outside the variable read x, or 0 in a 2-state
    /// variable (§11.5.1).
    pub(super) fn frame_packed_select_read(&mut self, e: &Expression) -> Option<Value> {
        let (root, _, steps, hops, two) = self.frame_packed_target(e)?;
        let base = self.eval_expr(root.as_ref());
        let (w, sel) = self.packed_hops_eval(&hops, &steps);
        let w = w.max(1);
        let mut out = if two { Value::zero(w) } else { Value::new(w) };
        if let Some((lsb, src, len)) = sel {
            for b in 0..len as usize {
                out.set_bit(src as usize + b, base.get_bit(lsb as usize + b));
            }
        }
        Some(out)
    }

    /// §7.4.2: the packed dimensions of a packed array of a packed struct
    /// typedef (`e_t [0:1] b`), the struct counted as one trailing `[w-1:0]`
    /// dimension, as elaboration records them for a module variable. The
    /// other shape helpers stop at the struct and record nothing, so on a
    /// local or formal an element select took every dimension as `[n-1:0]`
    /// and `b[1]` of an ascending `[0:1]` read and wrote the wrong element.
    pub(super) fn struct_array_full_dims(&self, dt: &DataType) -> Option<Vec<(i64, i64)>> {
        if !matches!(dt, DataType::TypeReference { dimensions, .. } if !dimensions.is_empty()) {
            return None;
        }
        let (mut dims, agg, bw) = self.packed_shape(dt)?;
        agg?;
        dims.push((bw as i64 - 1, 0));
        Some(dims)
    }

    /// Bit slice (lsb, width) addressed by an index chain into a packed
    /// value of `total` bits with dimensions `dims` (outermost first), using
    /// the same slot arithmetic as the signal path: descending dimensions
    /// place index `lo` at the bottom, ascending ones at the top. None when
    /// an index is out of range or X.
    pub(super) fn packed_chain_slice(
        total: u64,
        dims: &[(i64, i64)],
        idx: &[Value],
    ) -> Option<(u64, u64)> {
        let mut w = total;
        let mut lsb: i64 = 0;
        for (k, iv) in idx.iter().enumerate() {
            let (dl, dr) = *dims.get(k)?;
            let count = (dl - dr).unsigned_abs() + 1;
            if count == 0 || w % count != 0 {
                return None;
            }
            w /= count;
            if iv.has_xz() {
                return None;
            }
            let i = iv.to_i64()?;
            let lo_b = dl.min(dr);
            let off = i - lo_b;
            if off < 0 || off as u64 >= count {
                return None;
            }
            let slot = if dl >= dr {
                off
            } else {
                (count as i64 - 1) - off
            };
            lsb += slot * w as i64;
        }
        Some((lsb as u64, w))
    }

    /// Width of the sub-array addressed by `n` indices into `dims`.
    pub(super) fn packed_chain_width(total: u64, dims: &[(i64, i64)], n: usize) -> u64 {
        let mut w = total;
        for k in 0..n.min(dims.len()) {
            let (dl, dr) = dims[k];
            let c = (dl - dr).unsigned_abs() + 1;
            if c > 0 && w % c == 0 {
                w /= c;
            }
        }
        w.max(1)
    }

    /// Cold nested-select path: walk the declaration instead of guessing
    /// bit offsets from the current value. An unpacked index changes storage;
    /// a packed index changes the region within that storage.
    pub(super) fn declared_packed_type(
        &self,
        dt: &DataType,
    ) -> Option<(DataType, Vec<(i64, i64)>, u32)> {
        self.declared_packed_type_in(dt, &self.module.parameters)
    }

    /// §23.10: the scope a declaration stored under `name` is sized in. A
    /// declaration inside an instantiated module names ITS parameters bare
    /// (`s_t [N-1:0] par`), while the design-wide table keys them by instance
    /// (`u.N`); evaluating the declaration against that table misses `N` (or
    /// hits an unrelated top-level `N`). `decl_scope_params` reads the
    /// declaration's names in this scope. `None` for a top-scope name or a
    /// prefix none of whose scopes has a parameter.
    pub(super) fn decl_param_scope(&self, name: &str) -> Option<DeclScope> {
        let (prefix, _) = name.rsplit_once('.')?;
        let mut cache = self.decl_param_scope_cache.borrow_mut();
        let cache = &mut *cache;
        if let Some((last, scope)) = &cache.last
            && last == prefix
        {
            return scope.clone();
        }
        // One pass over the table, once: a scope is looked up for every
        // evaluation of a select into an instance's packed declaration, and
        // a scan of the table per scope was quadratic in the design's size.
        let owners = cache.owners.get_or_insert_with(|| {
            self.count_decl_param_rows(self.module.parameters.len());
            let mut owners: HashSet<String> = HashSet::default();
            for key in self.module.parameters.keys() {
                for (i, _) in key.match_indices('.') {
                    if !owners.contains(&key[..i]) {
                        owners.insert(key[..i].to_string());
                    }
                }
            }
            owners
        });
        // The enclosing scopes of the prefix that have parameters, innermost
        // first: `u.g.par` sees a generate-block constant `u.g.L` as `L` and
        // `u.N` as `N`, and the innermost binding of a name wins.
        let found: Vec<usize> = prefix
            .match_indices('.')
            .map(|(i, _)| i)
            .chain(std::iter::once(prefix.len()))
            .rev()
            .filter(|&end| owners.contains(&prefix[..end]))
            .collect();
        let scope = (!found.is_empty()).then(|| DeclScope {
            prefix: prefix.into(),
            owners: found.into(),
            flat: Default::default(),
        });
        cache.last = Some((prefix.to_string(), scope.clone()));
        scope
    }

    /// §23.10: the parameters a declaration in `scope` is sized against.
    pub(super) fn decl_scope_params<'a>(&'a self, scope: &'a DeclScope) -> DeclScopeParams<'a> {
        DeclScopeParams {
            table: &self.module.parameters,
            scope,
            key: std::cell::RefCell::new(String::new()),
            rows: &self.decl_param_rows,
        }
    }

    /// Add `rows` parameter-table rows to the `decl_param_rows` work count.
    #[inline]
    fn count_decl_param_rows(&self, rows: usize) {
        self.decl_param_rows
            .set(self.decl_param_rows.get().saturating_add(rows as u64));
    }

    /// Is `e` a select or member of a variable declared in an instance, and not
    /// of a subroutine's local or a class property?
    fn instance_variable_root(&self, e: &Expression) -> bool {
        match &e.kind {
            ExprKind::Paren(x) | ExprKind::Index { expr: x, .. } => self.instance_variable_root(x),
            ExprKind::RangeSelect(sel) => self.instance_variable_root(&sel.expr),
            ExprKind::MemberAccess(access) => self.instance_variable_root(&access.expr),
            ExprKind::Ident(h) => {
                let head = h.path.first().map_or("", |s| s.name.name.as_str());
                self.frame_get(head).is_none()
                    && !self.this_prop_hides(head)
                    && !self.bare_name_is_class_channel(head)
                    && self.resolve_hier_name(h).contains('.')
            }
            _ => false,
        }
    }

    /// §23.10: `declared_packed_type_in` for the variable `name` of an
    /// instance, declared as `dt` and sized in `scope`. Nothing in it changes
    /// during a run but the typedef tables, so a declaration is laid out once:
    /// walking and copying a large struct's type on every read of a member was
    /// most of the run time of a design that reads them in interpreted code.
    fn instance_packed_type(
        &self,
        name: &str,
        dt: &DataType,
        scope: &DeclScope,
    ) -> Option<LaidOutPackedType> {
        let mut memo = self.instance_packed_types.borrow_mut();
        if memo.0 != self.type_tables_gen {
            *memo = (self.type_tables_gen, HashMap::default());
        }
        if let Some(known) = memo.1.get(name) {
            return known.clone();
        }
        let laid_out = self
            .declared_packed_type_in(dt, &self.decl_scope_params(scope))
            .map(|(element, dims, width)| (std::rc::Rc::new(element), dims.into(), width));
        memo.1.insert(name.into(), laid_out.clone());
        laid_out
    }

    /// `declared_packed_type` of the declared type `dt` of a variable with
    /// no parameter scope, kept by the identity of the shared type: the
    /// interner gives every declaration of one type the same `Rc`, and a
    /// variable whose type changes gets a new one (`insert` and `get_mut`
    /// both make one while the memo holds the old, so an address is never
    /// reused under a live key). A select of such a variable laid the type
    /// out again on every read and write, a copy of it included (§7.4).
    /// A typedef or enum declared in a procedural block moves
    /// `type_tables_gen`, which drops what is kept. The constants of an
    /// enum declared there join the design-wide parameter table, but a
    /// module-scope declaration's dimensions were sized at elaboration and
    /// do not read them (§6.19).
    fn top_packed_type(&self, dt: &std::rc::Rc<DataType>) -> Option<LaidOutPackedType> {
        let mut memo = self.top_packed_types.borrow_mut();
        let stamp = self.type_tables_gen;
        // A variable declared at run time brings a type of its own; a bound
        // keeps the held types from growing without end.
        if memo.0 != stamp || memo.1.len() >= 1 << 14 {
            *memo = (stamp, HashMap::default());
        }
        let key = std::rc::Rc::as_ptr(dt) as usize;
        if let Some((held, known)) = memo.1.get(&key)
            && std::rc::Rc::ptr_eq(held, dt)
        {
            return known.clone();
        }
        let laid_out = self
            .declared_packed_type(dt)
            .map(|(element, dims, width)| (std::rc::Rc::new(element), dims.into(), width));
        memo.1.insert(key, (dt.clone(), laid_out.clone()));
        laid_out
    }

    pub(super) fn declared_packed_type_in<P: super::elaborate::ParamLookup>(
        &self,
        dt: &DataType,
        params: &P,
    ) -> Option<(DataType, Vec<(i64, i64)>, u32)> {
        // Only an integral element has a packed layout. Rejected before the
        // width, the dimension query and the copy below, each of which walks
        // the whole type: a member read of an unpacked struct element
        // (`arr[1].m0`) asks here on every execution (§7.2, §7.4).
        match super::elaborate::resolve_typedef_chain(dt, &self.module.typedef_types) {
            DataType::Struct(su) if su.packed => {}
            DataType::IntegerVector { .. }
            | DataType::IntegerAtom { .. }
            | DataType::Implicit { .. }
            | DataType::Enum(_) => {}
            _ => return None,
        }
        let width =
            super::elaborate::resolve_type_width_env(dt, Some(params), Some(&self.module.typedefs));
        if width == 0 {
            return None;
        }
        let query = super::elaborate::type_query_dims_of(
            dt,
            Some(params),
            Some(&self.module.typedefs),
            Some(&self.module.typedef_types),
        );
        let mut dimensions = query.dims;
        let mut element =
            super::elaborate::resolve_typedef_chain(dt, &self.module.typedef_types).clone();
        self.record_type_clone(&element);
        match &mut element {
            DataType::Struct(su) if su.packed => {
                for d in &su.dimensions {
                    let crate::ast::types::PackedDimension::Range { left, right, .. } = d else {
                        return None;
                    };
                    dimensions.push((
                        super::elaborate::const_eval_i64_with_params_env(left, Some(params))?,
                        super::elaborate::const_eval_i64_with_params_env(right, Some(params))?,
                    ));
                }
                su.dimensions.clear();
            }
            DataType::IntegerVector { .. }
            | DataType::IntegerAtom { .. }
            | DataType::Implicit { .. } => {}
            DataType::Enum(_) => {
                // §6.19: an enum's base declaration supplies its bit labels,
                // including a typedef base and an implicit int base.
                dimensions = self.packed_shape(dt)?.0;
            }
            _ => return None,
        }
        Some((element, dimensions, width))
    }

    fn static_assoc_key_kind(
        &self,
        class: &str,
        member: &str,
    ) -> crate::compiler::elaborate::KeyKind {
        use crate::compiler::elaborate::KeyKind;
        let mut cur = Some(class);
        while let Some(cn) = cur {
            let Some(cd) = self.module.classes.get(cn) else {
                break;
            };
            if cd.static_collections.iter().any(|(n, is_a, _)| n == member && *is_a) {
                if let Some(kt) = cd.static_assoc_key_types.get(member) {
                    let concrete = self
                        .resolve_type_param_binding(kt)
                        .unwrap_or_else(|| kt.clone());
                    if concrete == "string" {
                        return KeyKind::String;
                    }
                }
                if let Some(&(width, signed)) = cd.static_assoc_index_props.get(member) {
                    let two_state = cd.assoc_key_decl_types.get(member).is_some_and(|dt|
                        super::elaborate::is_type_two_state_resolved(dt, &self.module.typedef_types));
                    return KeyKind::Integral { width, signed, two_state };
                }
                return KeyKind::Unknown;
            }
            cur = cd.extends.as_deref();
        }
        KeyKind::Unknown
    }

    /// §7.4, §8.25: the packed layout of one element of the collection
    /// property `prop` of class `class`, with the class's parameters bound as
    /// the object `handle` binds them, or as `spec` does for a static named
    /// without an object. `None` for an element with no packed layout
    /// (string, real, handle, unpacked struct) or one that cannot be sized.
    fn class_elem_layout(
        &self,
        class: &str,
        handle: Option<usize>,
        spec: Option<&(String, String)>,
        prop: &str,
    ) -> Option<std::rc::Rc<ClassElemLayout>> {
        let obj_spec = handle
            .and_then(|h| self.heap.get(h)?.as_ref())
            .and_then(|i| i.spec());
        let spec = obj_spec.or(spec);
        // An object built without a recorded specialization is sized by the
        // method that runs, so its answer is not one to keep.
        let keep = spec.is_some() || !self.class_is_parameterized(class);
        let sig: std::borrow::Cow<'_, str> = match spec {
            Some((base, sig)) if base != class => format!("{base}#{sig}").into(),
            Some((_, sig)) => sig.as_str().into(),
            None => "".into(),
        };
        if keep {
            let mut memo = self.class_elem_layouts.borrow_mut();
            if memo.0 != self.type_tables_gen {
                *memo = (self.type_tables_gen, HashMap::default());
            }
            if let Some(hit) = memo
                .1
                .get(class)
                .and_then(|m| m.get(prop))
                .and_then(|m| m.get(sig.as_ref()))
            {
                return hit.clone();
            }
        }
        let layout = self
            .class_elem_layout_uncached(class, handle, spec, prop)
            .map(std::rc::Rc::new);
        if keep {
            self.class_elem_layouts
                .borrow_mut()
                .1
                .entry(class.to_string())
                .or_default()
                .entry(prop.to_string())
                .or_default()
                .insert(sig.into_owned(), layout.clone());
        }
        layout
    }

    /// `class_elem_layout` worked out from the declaration, without its memo.
    /// Finds the class in the `extends` chain that declares `prop` (§8.13),
    /// binds the type and value parameters its type names from the object
    /// `handle`, or from the specialization `spec` without one (§8.25), and
    /// resolves that type to its packed dimensions and width.
    /// None when no class declares `prop`, a type parameter's type has no
    /// packed layout, a struct element's width depends on the class
    /// parameters (its members are placed with the design's), or the width
    /// differs from the one the object stores the element in.
    fn class_elem_layout_uncached(
        &self,
        class: &str,
        handle: Option<usize>,
        spec: Option<&(String, String)>,
        prop: &str,
    ) -> Option<ClassElemLayout> {
        let mut owner = class;
        let mut guard = 0;
        let cd = loop {
            let cd = self.module.classes.get(owner)?;
            if cd.property_types.contains_key(prop) {
                break cd;
            }
            guard += 1;
            if guard > 64 {
                return None;
            }
            owner = cd.extends.as_deref()?;
        };
        let dt = self.class_prop_decl_type(cd, prop)?;
        let spec = spec.cloned();
        let bound = if cd.type_param_names.is_empty() {
            None
        } else {
            self.bind_type_params_in(dt, &|n| match handle {
                Some(h) => self.obj_type_param(h, owner, n),
                None => self.resolve_type_param_with(n, &spec),
            })
        };
        let dt = match &bound {
            Some(dt) => dt,
            // A type parameter bound to a type with no packed layout.
            None if matches!(dt, DataType::TypeReference { name, .. }
                if !name.has_scope() && cd.type_param_names.contains(&name.name.name)) =>
            {
                return None;
            }
            None => dt,
        };
        let params = if self.class_chain_has_params_or_consts(owner) {
            match handle {
                Some(h) => self.object_value_spec(h),
                None => Some(spec.unwrap_or_else(|| (class.to_string(), String::new()))),
            }
            .and_then(|(base, sig)| self.class_param_table(&base, &sig, owner))
        } else {
            None
        };
        let (element, mut dims, mut width) = match &params {
            Some(params) => self.declared_packed_type_in(dt, params)?,
            None => self.declared_packed_type(dt)?,
        };
        // A member of the element is placed with the design's parameters.
        if params.is_some()
            && matches!(element, DataType::Struct(_))
            && self.declared_packed_type(dt)?.2 != width
        {
            return None;
        }
        if dims.is_empty()
            && let Some(pd) = handle.and_then(|h| self.class_prop_packed_dims(h, prop))
        {
            let total = pd.iter().try_fold(1u32, |w, &(l, r)| {
                w.checked_mul(u32::try_from(l.abs_diff(r) + 1).ok()?)
            });
            if let Some(total) = total {
                (dims, width) = (pd, total);
            }
        }
        // The width the element is stored in decides; a type parameter's
        // default type is known here by name only (`logic` of `logic [W-1:0]`).
        if handle.is_some()
            && self
                .class_prop_width_impl(class, handle, prop)
                .is_some_and(|w| w != width)
        {
            return None;
        }
        Some(ClassElemLayout {
            is_signed: super::elaborate::is_type_signed_resolved(dt, &self.module.typedef_types),
            element: std::rc::Rc::new(element),
            dims,
            width,
        })
    }

    /// The unpacked dimensions of the class collection stored as `store`,
    /// property `prop` of `class`: as declared, or else as the store was
    /// built (a dimension sized by a class parameter, §8.25).
    fn class_store_dims(
        &self,
        store: &str,
        class: &str,
        prop: &str,
    ) -> Option<Vec<crate::compiler::elaborate::Dim>> {
        use crate::compiler::elaborate::Dim;
        if let Some((shape, 0)) = self
            .coll_shape_at(store)
            .or_else(|| self.class_prop_shape(class, prop).map(|s| (s, 0)))
        {
            return Some(shape.dims.clone());
        }
        if self.is_associative_array(store) || self.member_is_static_assoc(class, prop) {
            return Some(vec![Dim::Assoc(self.static_assoc_key_kind(class, prop))]);
        }
        if self.has_dynamic_array(store)
            || self.has_queue_var(store)
            || self.member_is_static_coll(class, prop)
        {
            return Some(vec![Dim::Queue]);
        }
        if let Some((dims, _)) = self.array_any_nd_opt(store) {
            return Some(dims.iter().map(|&b| Dim::Fixed(Some(b))).collect());
        }
        let (lo, hi, _) = self.array_bounds_opt(store)?;
        Some(vec![Dim::Fixed(Some((lo, hi)))])
    }

    /// §7.4, §8.11: the element region that `below` selects under the
    /// reference `expr` to a collection property start from, for any spelling
    /// of the receiver (`p`, `this.p`, `h.p`, `a.b.p`, `arr[i].p`). `None`
    /// for anything else, and for a whole element of one packed dimension,
    /// which the collection paths own.
    fn class_coll_packed_access(
        &mut self,
        expr: &Expression,
        below: usize,
    ) -> Option<DeclaredPackedAccess> {
        if self.no_class_objects() {
            return None;
        }
        // `arr[i].p` is one name with the receiver's selects inside it.
        let chain;
        let expr = match &expr.kind {
            ExprKind::Ident(h) if h.path.iter().any(|s| !s.selects.is_empty()) => {
                if !h.path.last()?.selects.is_empty() || h.path.len() < 2 {
                    return None;
                }
                chain = Self::hier_select_chain(h, expr.span);
                &chain
            }
            _ => expr,
        };
        match &expr.kind {
            ExprKind::Ident(h) => {
                if h.path.len() == 1 {
                    if !self.this_prop_hides(&h.path[0].name.name) {
                        return None;
                    }
                } else if !(matches!(h.path[0].name.name.as_str(), "this" | "super")
                    || self.bare_name_is_class_channel(&h.path[0].name.name)
                    || self.hier_parent_handle(h).is_some())
                {
                    return None;
                }
            }
            ExprKind::MemberAccess(bx_member_access2) => {let recv = &bx_member_access2.expr;
                if !self.receiver_may_be_handle(recv) {
                    return None;
                }
            }
            _ => return None,
        }
        let (handle, prop) = self.class_prop_receiver(expr)?;
        let store_name = self.handle_collection_name(handle, &prop)?;
        let cn = self
            .heap
            .get(handle)?
            .as_ref()?
            .class_name
            .to_string();
        let unpacked_dims = self.class_store_dims(&store_name, &cn, &prop)?;
        if let Some(layout) = self.class_elem_layout(&cn, Some(handle), None, &prop) {
            return self.class_elem_access(store_name, unpacked_dims, &layout, below);
        }
        // §7.2, §7.5, §7.10: a class queue, dynamic array, associative array,
        // or fixed array whose element is an unpacked struct (`item_t q[$]`
        // with `hdr_t hdr`) keeps packed-struct fields below each element's
        // leaf signal (`<h>#q[i].hdr.len`). Only enter when there is at least
        // one packed member/select below the struct member (`below > unpacked + 1`).
        let unpacked = unpacked_dims.len();
        if below > unpacked + 1
            && (self.has_dynamic_array(&store_name) || self.is_associative_array(&store_name))
            && let Some(su) = self.collection_elem_struct(handle, &prop)
            && Self::spreads_member_wise(&su)
        {
            return Some(DeclaredPackedAccess {
                storage: store_name,
                params: None,
                is_signed: false,
                static_target: None,
                assoc_target: None,
                assoc_struct_owner: None,
                unpacked_dims,
                unpacked_struct: Some(su.clone()),
                offset: 0,
                width: 0,
                elem_width: 0,
                dimensions: Vec::new(),
                element_type: std::rc::Rc::new(DataType::Struct(su)),
                unpacked,
                invalid: false,
                from_unpacked: true,
                has_packed_or_member: false,
            });
        }
        None
    }

    /// The access of the unindexed collection `storage` of `layout` elements.
    fn class_elem_access(
        &self,
        storage: String,
        unpacked_dims: Vec<crate::compiler::elaborate::Dim>,
        layout: &ClassElemLayout,
        below: usize,
    ) -> Option<DeclaredPackedAccess> {
        let unpacked = unpacked_dims.len();
        if below <= unpacked
            && layout.dims.len() < 2
            && !matches!(*layout.element, DataType::Struct(_))
        {
            return None;
        }
        Some(DeclaredPackedAccess {
            storage,
            params: None,
            is_signed: layout.is_signed,
            static_target: None,
            assoc_target: None,
            assoc_struct_owner: None,
            unpacked_dims,
            unpacked_struct: None,
            offset: 0,
            width: layout.width,
            elem_width: layout.width,
            dimensions: layout.dims.clone(),
            element_type: std::rc::Rc::clone(&layout.element),
            unpacked,
            invalid: false,
            from_unpacked: true,
            has_packed_or_member: false,
        })
    }

    /// §7.4.1, §7.4.5: the declared width of `expr`, a chain of indices into
    /// a collection property of a class: that of a whole element, or of the
    /// packed elements its trailing indices select. `more` counts further
    /// selects to take the width below. Evaluates no index. `None` when
    /// `expr` names no such element.
    pub(super) fn class_elem_select_width(
        &mut self,
        expr: &Expression,
        more: usize,
    ) -> Option<u32> {
        let mut root = expr;
        let mut depth = more;
        loop {
            match &root.kind {
                ExprKind::Index { expr, .. } => {
                    depth += 1;
                    root = expr;
                }
                ExprKind::Paren(expr) => root = expr,
                _ => break,
            }
        }
        let name = match &root.kind {
            ExprKind::Ident(h) if h.path.last()?.selects.is_empty() => &h.path.last()?.name.name,
            ExprKind::MemberAccess(ma) => &ma.member.name,
            _ => return None,
        };
        if depth == more || self.module.classes.is_empty() || !self.coll_member_possible(name) {
            return None;
        }
        // §11.4.1: a receiver that is a call runs once, for the store.
        if let ExprKind::MemberAccess(ma) = &root.kind
            && let recv = &ma.expr
            && !matches!(recv.kind, ExprKind::Specialization(_))
            && !Self::cond_expr_is_effect_free(recv, false)
        {
            let decl = self.null_receiver_class(recv)?;
            let spec = self.spec_from_declared_type(&decl);
            let class = decl.split('#').next()?.trim().to_string();
            let unpacked = match self.class_store_dims("", &class, name) {
                Some(dims) => dims.len(),
                None => match self.class_property_decl_type(&class, name) {
                    Some((_, dims)) => dims.len(),
                    // A queue, dynamic or associative array of one dimension.
                    None => 1,
                },
            };
            let selects = depth.checked_sub(unpacked).filter(|_| unpacked > 0)?;
            return match self.class_elem_layout(&class, None, spec.as_ref(), name) {
                Some(layout) => Self::packed_select_width(&layout.dims, layout.width, selects),
                None if selects == 0 => self.class_plain_width("", &class, None, name),
                None => None,
            };
        }
        let access = match self.declared_static_packed_root(root, usize::MAX) {
            Some(DeclaredStaticAccess::Packed(access)) => Some(access),
            Some(DeclaredStaticAccess::Other) => None,
            None => self.class_coll_packed_access(root, usize::MAX),
        };
        if let Some(access) = access {
            let selects = depth.checked_sub(access.unpacked)?;
            return Self::packed_select_width(&access.dimensions, access.width, selects);
        }
        self.class_plain_elem_width(root, depth)
    }

    /// The width that `selects` indices into the packed dimensions `dims` of
    /// a `width`-bit value leave; one bit past the last dimension (§7.4.1).
    fn packed_select_width(dims: &[(i64, i64)], width: u32, selects: usize) -> Option<u32> {
        let Some(picked) = dims.get(..selects) else {
            return Some(1);
        };
        let count = picked.iter().try_fold(1u32, |n, &(l, r)| {
            n.checked_mul(u32::try_from(l.abs_diff(r) + 1).ok()?)
        })?;
        Some((width / count).max(1))
    }

    /// `class_elem_select_width` for an element with no packed layout: a real
    /// is 64 bits (§6.12), a string or a handle takes its storage cell.
    fn class_plain_elem_width(&mut self, root: &Expression, depth: usize) -> Option<u32> {
        let hidden = match &root.kind {
            ExprKind::Ident(h) if h.path.len() == 1 => {
                self.this_prop_hides(&h.path[0].name.name)
                    || self.static_array_store_key(h).is_some()
            }
            ExprKind::Ident(h) => self.head_denotes_class_object(h),
            ExprKind::MemberAccess(ma) => self.receiver_may_be_handle(&ma.expr),
            _ => false,
        };
        if !hidden {
            return None;
        }
        let store = self.expr_assoc_name(root)?;
        let (handle, class, prop) = match store.split_once('#') {
            Some((h, prop)) if let Ok(h) = h.parse::<usize>() => {
                let class = self.heap.get(h)?.as_ref()?.class_name.to_string();
                (Some(h), class, prop)
            }
            _ => {
                let (owner, prop) = store.split_once("::")?;
                (None, owner.split('#').next()?.to_string(), prop)
            }
        };
        if self.class_store_dims(&store, &class, prop)?.len() != depth
            || self.class_member_coll_type(&store).is_some_and(
                |dt| matches!(self.resolve_dt_ref(dt), DataType::Struct(su) if !su.packed),
            )
        {
            return None;
        }
        self.class_plain_width(&store, &class, handle, prop)
    }

    /// The declared (element) type of property `prop` as class `class` or
    /// the nearest ancestor that has it declares it.
    fn class_owner_prop_type(&self, class: &str, prop: &str) -> Option<&DataType> {
        let mut cur = Some(class);
        for _ in 0..64 {
            let cd = self.module.classes.get(cur?)?;
            if cd.property_types.contains_key(prop) {
                return self.class_prop_decl_type(cd, prop);
            }
            cur = cd.extends.as_deref();
        }
        None
    }

    /// The width of an element with no packed layout of the collection
    /// property `prop`, stored as `store`.
    fn class_plain_width(
        &self,
        store: &str,
        class: &str,
        handle: Option<usize>,
        prop: &str,
    ) -> Option<u32> {
        if self.class_prop_is_string(class, prop)
            || handle.is_some_and(|h| self.class_prop_param_is_string(h, prop))
        {
            return Some(super::string_members::STRING_CELL_WIDTH);
        }
        // Without an object only the defaults of the parameters are known.
        if (handle.is_some() || !self.class_is_parameterized(class))
            && let Some(w) = self.class_prop_width_impl(class, handle, prop)
        {
            return Some(w).filter(|&w| w > 0);
        }
        let bound = handle.and_then(|h| self.class_prop_type_name(h, prop));
        let cell = matches!(bound.as_deref(), Some("real" | "shortreal" | "realtime"))
            || bound.is_some_and(|b| self.resolve_typeref_class_name_str(&b).is_some())
            || self.class_owner_prop_type(class, prop).is_some_and(|dt| {
                super::elaborate::is_type_real_resolved(dt, &self.module.typedef_types)
                    || Self::collection_elem_typename(dt)
                        .is_some_and(|n| self.resolve_typeref_class_name(&n).is_some())
            });
        if cell {
            return Some(64);
        }
        self.assoc_elem_width(store)
            .or_else(|| self.array_bounds_opt(store).map(|(_, _, w)| w))
            .filter(|&w| w > 0)
    }

    /// §8.9: selected static properties share the same class cell as a
    /// whole-property write, including a member reached through an object.
    pub(super) fn declared_static_packed_root(
        &mut self,
        expr: &Expression,
        below: usize,
    ) -> Option<DeclaredStaticAccess> {
        let mut coll_only = false;
        let (class, spec, member) = match &expr.kind {
            ExprKind::Ident(h) if h.path.iter().all(|s| s.selects.is_empty()) => {
                if self.frame_bound_bare_name(h).is_some()
                    || (h.path.len() == 1 && self.dyn_name_lookup(&h.path[0].name.name).is_some())
                {
                    return None;
                }
                if h.path.len() == 1 {
                    let member = h.path[0].name.name.clone();
                    if let Some(class) = self.class_context_stack.last().cloned().flatten() {
                        (class, None, member)
                    } else {
                        let handle = self.this_stack.last().copied().flatten()?;
                        let (class, spec) =
                            self.static_member_target(handle, None, None, &member)?;
                        (class, spec, member)
                    }
                } else if h.path.len() == 2 {
                    let first = &h.path[0].name.name;
                    let member = &h.path[1].name.name;
                    if self.module.classes.contains_key(first) {
                        (first.clone(), None, member.clone())
                    } else {
                        let handle = self.eval_ident_handle(first)?;
                        let (class, spec) =
                            self.static_member_target(handle, Some(first), None, member)?;
                        (class, spec, member.clone())
                    }
                } else {
                    return None;
                }
            }
            ExprKind::MemberAccess(bx_member_access3) => {let (recv, member) = (&bx_member_access3.expr, &bx_member_access3.member);
                if let ExprKind::Ident(h) = &recv.kind
                    && h.path.len() == 1
                    && self.module.classes.contains_key(&h.path[0].name.name)
                {
                    (h.path[0].name.name.clone(), None, member.name.clone())
                } else if matches!(recv.kind, ExprKind::Specialization { .. }) {
                    // §8.25: `C#(16)::p[i]`.
                    coll_only = true;
                    let spec = self.resolve_call_spec_params(
                        Self::extract_call_spec(recv),
                        &self.current_spec,
                    )?;
                    (spec.0.clone(), Some(spec), member.name.clone())
                } else {
                    let (handle, var, resolved) = match &recv.kind {
                        ExprKind::This => (
                            self.this_stack.last().copied().flatten()?,
                            Some("this".to_string()),
                            None,
                        ),
                        ExprKind::Ident(h) if h.path.len() == 1 => (
                            self.eval_ident_handle(&h.path[0].name.name)?,
                            Some(h.path[0].name.name.clone()),
                            Some(self.resolve_hier_name(h).into_owned()),
                        ),
                        _ => return None,
                    };
                    if var.as_deref() == Some("this")
                        && let Some(ctx) = self.lexical_class()
                        && !self.member_is_static_prop(&ctx, &member.name)
                    {
                        return None;
                    }
                    let (class, spec) = self.static_member_target(
                        handle,
                        var.as_deref(),
                        resolved.as_deref(),
                        &member.name,
                    )?;
                    (class, spec, member.name.clone())
                }
            }
            _ => return None,
        };
        if !self.member_is_static_prop(&class, &member) {
            return None;
        }
        // §8.9 / §7.4: static collections retain their collection
        // backing store; their element type is not the property's shape.
        let fixed = self.static_fixed_key_in_spec(&class, &member, spec.as_ref());
        let coll = fixed.is_some() || self.member_is_static_coll(&class, &member);
        if coll_only && !coll {
            return None;
        }
        // The store whole-element accesses of the same spelling use.
        let shared = if coll {
            self.expr_assoc_name(expr)
        } else {
            None
        };
        let access = (|| {
            if coll {
                // §8.13: an inherited static has the specialization extended.
                let active = spec.clone().or_else(|| self.inherited_param_spec(&class));
                let active = active.or_else(|| {
                    let this = self.this_stack.last().copied().flatten();
                    let this_spec = this
                        .and_then(|h| self.heap.get(h)?.as_ref())
                        .and_then(|i| i.spec().cloned())
                        .filter(|(base, _)| self.class_is_a(base, &class));
                    this_spec.or_else(|| {
                        self.class_is_parameterized(&class)
                            .then(|| self.lexical_value_spec())
                            .flatten()
                    })
                });
                let store = shared.or(fixed).unwrap_or_else(|| {
                    self.spec_static_coll_key_in_class_with(&member, &class, spec.as_ref())
                });
                let layout = self.class_elem_layout(&class, None, active.as_ref(), &member)?;
                let dims = self.class_store_dims(&store, &class, &member)?;
                return self.class_elem_access(store, dims, &layout, below);
            }
            self.static_prop_key_spec(&class, &member, spec.as_ref())?;
            let (dt, unpacked) = self.class_property_decl_type(&class, &member)?;
            if !unpacked.is_empty() {
                return None;
            }
            // §8.9/§7.2.1: a PACKED struct static is one integral cell too;
            // its member and element selects slice it (an unpacked struct
            // keeps its member-wise holder, `static_struct_holder`, and has
            // no packed type here).
            let (element_type, dimensions, width) = self.declared_packed_type(&dt)?;
            Some(DeclaredPackedAccess {
                storage: String::new(),
                params: None,
                is_signed: super::elaborate::is_type_signed_resolved(
                    &dt,
                    &self.module.typedef_types,
                ),
                static_target: Some((class, spec, member)),
                assoc_target: None,
                assoc_struct_owner: None,
                unpacked_dims: Vec::new(),
                unpacked_struct: None,
                offset: 0,
                width,
                elem_width: width,
                dimensions,
                element_type: std::rc::Rc::new(element_type),
                unpacked: 0,
                invalid: false,
                from_unpacked: false,
                has_packed_or_member: false,
            })
        })();
        Some(match access {
            Some(value) => DeclaredStaticAccess::Packed(value),
            None => DeclaredStaticAccess::Other,
        })
    }

    /// §23.2.2.3, §7.4.1: the type of a packed vector whose declaration is
    /// not on file, from the dimensions elaboration recorded for it. An ANSI
    /// port of an instantiated module (`output logic [0:0][31:1] f`) is
    /// registered with its dimensions and width but no declared type, so its
    /// nested selects missed the declaration walk below and took the generic
    /// select path. For a plain vector those dimensions are all the type has.
    fn recorded_vector_type(&self, name: &str) -> Option<DataType> {
        let dims = self.module.packed_full_dims.get(name)?;
        let id = *self.signal_name_to_id.get(name)?;
        let mut total: u64 = 1;
        for &(l, r) in dims {
            total = total.checked_mul(l.abs_diff(r) + 1)?;
        }
        if dims.len() < 2 || total != u64::from(self.signal_widths[id]) {
            return None;
        }
        Some(DataType::IntegerVector {
            kind: if self.module.two_state_signals.contains(name) {
                crate::ast::types::IntegerVectorType::Bit
            } else {
                crate::ast::types::IntegerVectorType::Logic
            },
            signing: self.signal_signed[id].then_some(crate::ast::types::Signing::Signed),
            dimensions: Vec::new(),
            span: crate::ast::Span::dummy(),
        })
    }

    /// #2852: whether the head of a select chain names a scope-qualified packed
    /// object (`C::CP`, `pkg::C::CP`, `p::WX`) whose element geometry
    /// elaboration registered under the qualified key. The class-static query
    /// answers `Other` for a packed PARAMETER — the generic declared-packed path
    /// can still read it, but only where this registration exists, so it gates
    /// the fall-through instead of every qualified name.
    fn scope_qualified_packed_registered(&self, expr: &Expression) -> bool {
        fn head_ident(e: &Expression) -> Option<&crate::ast::expr::HierarchicalIdentifier> {
            match &e.kind {
                ExprKind::Index { expr, .. } => head_ident(expr),
                ExprKind::RangeSelect(bx) => head_ident(&bx.expr),
                ExprKind::MemberAccess(bx) => head_ident(&bx.expr),
                ExprKind::Paren(bx) => head_ident(bx),
                ExprKind::Ident(h) => Some(h),
                _ => None,
            }
        }
        let Some(h) = head_ident(expr) else {
            return false;
        };
        if h.path.len() < 2 {
            return false;
        }
        let joined = h
            .path
            .iter()
            .map(|s| s.name.name.as_str())
            .collect::<Vec<_>>()
            .join("::");
        self.module.packed_full_dims.contains_key(&joined)
            || self.module.packed_struct_fields.contains_key(&joined)
            || self.module.packed_signal_elem_widths.contains_key(&joined)
    }

    pub(super) fn declared_packed_access(
        &mut self,
        expr: &Expression,
    ) -> Option<DeclaredPackedAccess> {
        self.declared_packed_access_at(expr, 0)
    }

    /// `declared_packed_access` of the base of `below` further selects.
    fn declared_packed_access_at(
        &mut self,
        expr: &Expression,
        below: usize,
    ) -> Option<DeclaredPackedAccess> {
        match &expr.kind {
            ExprKind::Ident(h) if h.path.iter().all(|s| s.selects.is_empty()) => {
                if !self.class_member_names().statics.is_empty()
                    && let Some(access) = self.declared_static_packed_root(expr, below)
                {
                    match access {
                        DeclaredStaticAccess::Packed(value) => return Some(value),
                        // #2852: a class-scope packed PARAMETER (`C::CP[1]`,
                        // `C::CLP[1].f`) is a static member but not a static
                        // PROPERTY, so the query answers `Other`. Bailing here
                        // abandoned the whole declared-packed path and left the
                        // select to a plain bit-select, while the whole-vector
                        // read (`C::CP`) was already right. Elaboration
                        // registers the element geometry, the declared type, and
                        // the element field layout under the qualified key; when
                        // that registration exists, fall through to the generic
                        // path, which reads it.
                        DeclaredStaticAccess::Other => {
                            if !self.scope_qualified_packed_registered(expr) {
                                return None;
                            }
                        }
                    }
                }
                if !self.no_class_objects()
                    && let Some(access) = self.class_coll_packed_access(expr, below)
                {
                    return Some(access);
                }
                if h.path.len() == 1 {
                    let head = h.path[0].name.name.as_str();
                    // A ref redirect spells the entire fixed-array cell as
                    // one name. Its packed element still has the array's type.
                    if below > 0 && head.ends_with(']')
                        && let Some((base, label)) = head[..head.len()-1].rsplit_once('[')
                        && self.has_array_entry(base)
                        && let Ok(index) = label.parse::<i64>()
                        && self.module.var_decl_types.contains_key(base)
                    {
                        let cell = Expression::new(ExprKind::Index {
                            expr: Box::new(Self::flat_name_ident(base.to_owned(), expr.span)),
                            index: Box::new(Self::int_literal_expr(index, expr.span)),
                        }, expr.span);
                        return self.declared_packed_access_at(&cell, below);
                    }
                    if let Some((aname, canon)) = Self::aref_parts(head) {
                        let dt = self.assoc_elem_decl_type(aname)?.clone();
                        let mut unpacked_struct = None;
                        let (element_type, dimensions, width) = match (
                            self.declared_packed_type(&dt),
                            self.resolve_dt_ref(&dt),
                        ) {
                            (Some(r), _) => r,
                            (None, DataType::Struct(su)) if !su.packed => {
                                unpacked_struct = Some(su.clone());
                                (DataType::Struct(su.clone()), Vec::new(), 0)
                            }
                            _ => return None,
                        };
                        let key = self
                            .assoc_table(aname)
                            .and_then(|t| {
                                t.entries
                                    .keys()
                                    .find(|k| k.to_canon_string() == canon)
                                    .cloned()
                            })
                            .or_else(|| self.assoc_key_from_canon(aname, canon))?;
                        let elem_storage = Self::name_with_key(aname, canon);
                        let (assoc_target, assoc_struct_owner) = if unpacked_struct.is_some() {
                            (None, Some((aname.to_string(), key)))
                        } else {
                            (Some((aname.to_string(), key)), None)
                        };
                        return Some(DeclaredPackedAccess {
                            storage: elem_storage,
                            params: None,
                            is_signed: super::elaborate::is_type_signed_resolved(
                                &dt,
                                &self.module.typedef_types,
                            ),
                            static_target: None,
                            assoc_target,
                            assoc_struct_owner,
                            unpacked_dims: Vec::new(),
                            unpacked_struct,
                            offset: 0,
                            width,
                            elem_width: width,
                            dimensions,
                            element_type: std::rc::Rc::new(element_type),
                            unpacked: 0,
                            invalid: false,
                            from_unpacked: true,
                            has_packed_or_member: false,
                        });
                    }
                    if let Some((qname, id)) = Self::qref_parts(head) {
                        let elem_storage = self.qref_live_cell(qname, id)?;
                        let dt = self.assoc_elem_decl_type(qname)?.clone();
                        let mut unpacked_struct = None;
                        let (element_type, dimensions, width) = match (
                            self.declared_packed_type(&dt),
                            self.resolve_dt_ref(&dt),
                        ) {
                            (Some(r), _) => r,
                            (None, DataType::Struct(su)) if !su.packed => {
                                unpacked_struct = Some(su.clone());
                                (DataType::Struct(su.clone()), Vec::new(), 0)
                            }
                            _ => return None,
                        };
                        return Some(DeclaredPackedAccess {
                            storage: elem_storage,
                            params: None,
                            is_signed: super::elaborate::is_type_signed_resolved(
                                &dt,
                                &self.module.typedef_types,
                            ),
                            static_target: None,
                            assoc_target: None,
                            assoc_struct_owner: None,
                            unpacked_dims: Vec::new(),
                            unpacked_struct,
                            offset: 0,
                            width,
                            elem_width: width,
                            dimensions,
                            element_type: std::rc::Rc::new(element_type),
                            unpacked: 0,
                            invalid: false,
                            from_unpacked: true,
                            has_packed_or_member: false,
                        });
                    }
                }
                // §8.9: `Cls::sp.m…` / `obj.sp.m…` — the members of a static
                // packed struct, below its static root.
                if h.path.len() >= 3
                    && h.root.is_none()
                    && self
                        .class_member_names()
                        .statics
                        .contains(h.path[1].name.name.as_str())
                {
                    let mut root = h.clone();
                    root.path.truncate(2);
                    root.cached_signal_id = crate::ast::cache::SignalCache::new(None);
                    root.cached_resolved_name = crate::ast::cache::NameCache::new();
                    let mut chain = Expression::new(ExprKind::Ident(Box::new(*root)), expr.span);
                    for seg in &h.path[2..] {
                        chain = Expression::new(
                            ExprKind::MemberAccess(Box::new(MemberAccessData {
                                expr: Box::new(chain),
                                member: seg.name.clone(),
                                scoped: false,
                            })),
                            expr.span,
                        );
                    }
                    if let Some(access) = self.declared_packed_access_at(&chain, below) {
                        return Some(access);
                    }
                }
                // §8.11: a current-object property precedes a same-named
                // module declaration. Its packed layout belongs to the class.
                if (h.path.len() == 1 && self.this_prop_hides(&h.path[0].name.name))
                    || (h.path.len() > 1
                        && (matches!(h.path[0].name.name.as_str(), "this" | "super")
                            || self.bare_name_is_class_channel(&h.path[0].name.name)
                            || self.hier_parent_handle(h).is_some()))
                {
                    if let Some(access) = self.class_coll_packed_access(expr, below) {
                        return Some(access);
                    }
                    // #2852: a class-scope packed PARAMETER is not a class
                    // collection, so the probe above answers nothing; it used to
                    // end the search here and the select degraded to a bit
                    // select. With the qualified registration on file, keep
                    // walking: the generic path below reads the element geometry.
                    if !self.scope_qualified_packed_registered(expr) {
                        return None;
                    }
                }
                let (mut name, frame_bound) = match self.frame_bound_bare_name(h) {
                    Some(local) => (local.to_owned(), true),
                    None => (self.resolve_hier_name(h).into_owned(), false),
                };
                // #2852: the scope search reduces a scope-qualified constant
                // (`C::CP`, `p::WX`) to its bare member name, which names no
                // declaration of this scope — so the walk gave up and the select
                // degraded to a bit select. Elaboration registers the declared
                // type and the element geometry under the QUALIFIED key; read the
                // declaration there, but only where that key ALSO has storage of
                // its own (a cell, a collection, or a class constant) — else the
                // resolved bare name is the right object and must be kept.
                if h.path.len() > 1 && !frame_bound && !name.contains("::") {
                    let joined = h
                        .path
                        .iter()
                        .map(|s| s.name.name.as_str())
                        .collect::<Vec<_>>()
                        .join("::");
                    let registered = self.module.packed_full_dims.contains_key(&joined)
                        || self.module.packed_struct_fields.contains_key(&joined)
                        || self.module.packed_signal_elem_widths.contains_key(&joined);
                    let own_storage = self.signal_name_to_id.contains_key(&joined)
                        || self.has_array_entry(&joined)
                        || self.has_array_2d_or_nd(&joined)
                        || self.has_dynamic_array(&joined)
                        || self.has_assoc_entry(&joined)
                        || joined
                            .split_once("::")
                            .is_some_and(|(c, _)| self.module.classes.contains_key(c));
                    if registered && own_storage {
                        name = joined;
                    }
                }
                let is_assoc = self.is_associative_array(&name);
                // §7.2.1, §7.4.3: a packed struct member spelled as one
                // hierarchical name (`s.m`) has no declaration of its own;
                // walk it as the member access it is, so a slice below an
                // index into it (`s.m[1][2:1]`) selects whole elements. It
                // fell to the generic select, which read the labels as bits.
                if !is_assoc && h.path.len() >= 2 && !self.module.var_decl_types.contains_key(&name) {
                    for split in (1..h.path.len()).rev() {
                        let mut head = h.clone();
                        head.path.truncate(split);
                        head.cached_signal_id = crate::ast::cache::SignalCache::new(None);
                        head.cached_resolved_name = crate::ast::cache::NameCache::new();
                        let mut chain = Expression::new(ExprKind::Ident(Box::new(*head)), expr.span);
                        for seg in &h.path[split..] {
                            chain = Expression::new(
                                ExprKind::MemberAccess(Box::new(MemberAccessData {
                                    expr: Box::new(chain),
                                    member: seg.name.clone(),
                                    scoped: false,
                                })),
                                expr.span,
                            );
                        }
                        if let Some(access) = self.declared_packed_access_at(&chain, below) {
                            return Some(access);
                        }
                    }
                }
                let scope = self.decl_param_scope(&name);
                let class_td_key = if scope.is_none()
                    && let Some(Some(ctx)) = self.class_context_stack.last()
                    && let Some(DataType::TypeReference {
                        name: tn,
                        dimensions: tdims,
                        type_args,
                        ..
                    }) = self.module.var_decl_types.get(&name)
                    && !tn.has_scope()
                    && type_args.is_empty()
                    && self.class_chain_has_params_or_consts(ctx)
                    && self.class_local_typedef_decl(ctx, &tn.name.name).is_some()
                {
                    Some((tn.name.name.clone(), tdims.clone()))
                } else {
                    None
                };
                let specialized_dt = class_td_key
                    .as_ref()
                    .and_then(|(tn, dims)| self.class_local_specialized_decl_type(tn, dims));
                // The shared declared type `dt` is read from, for the memo of
                // its layout: a subroutine's local has a type of its own in
                // each activation, so it has none.
                let shared_dt = if specialized_dt.is_none() && !frame_bound {
                    self.module.var_decl_types.get_shared(&name).cloned()
                } else {
                    None
                };
                let recorded_type;
                let dt: &DataType = match specialized_dt.as_deref() {
                    Some(sdt) => sdt,
                    None => match self.module.var_decl_types.get(&name) {
                        Some(dt) => dt,
                        None if is_assoc => match self.assoc_elem_decl_type(&name) {
                            Some(dt) => dt,
                            None => return None,
                        },
                        None => {
                            recorded_type = self.recorded_vector_type(&name)?;
                            &recorded_type
                        }
                    },
                };
                // §23.10: a declaration inside an instantiated module sizes its
                // dimensions with THAT instance's parameters, which the
                // design-wide table keys as `<inst>.N`. Evaluated against that
                // table a bare `N` misses or hits an unrelated top-level `N`:
                // `s_t [N-1:0] par` collapsed to a 1-bit element, so
                // `par[i].a` (1-bit first member) read and wrote bit `i` of
                // the array (#816). Size the declaration in its own scope.
                let mut unpacked_struct: Option<crate::ast::types::StructUnionType> = None;
                let (element_type, mut dimensions, mut width): (std::rc::Rc<DataType>, _, _) =
                    match (&scope, is_assoc, self.resolve_dt_ref(dt)) {
                        (Some(scope), false, _) => {
                            let (element, dims, width) =
                                self.instance_packed_type(&name, dt, scope)?;
                            (element, dims.to_vec(), width)
                        }
                        (Some(scope), true, resolved) => {
                            match self.declared_packed_type_in(dt, &self.decl_scope_params(scope)) {
                                Some((element, dims, width)) => (element.into(), dims, width),
                                None => match resolved {
                                    DataType::Struct(su) if !su.packed => {
                                        unpacked_struct = Some(su.clone());
                                        (DataType::Struct(su.clone()).into(), Vec::new(), 0)
                                    }
                                    _ => return None,
                                },
                            }
                        }
                        (None, _, DataType::Struct(su))
                            if !su.packed && (is_assoc || self.has_array_entry(&name)
                                || self.has_queue_var(&name) || self.has_dynamic_array(&name)) =>
                        {
                            unpacked_struct = Some(su.clone());
                            (DataType::Struct(su.clone()).into(), Vec::new(), 0)
                        }
                        (None, _, _) => match &shared_dt {
                            Some(shared) => {
                                let (element, dims, width) = self.top_packed_type(shared)?;
                                (element, dims.to_vec(), width)
                            }
                            None => {
                                let (element, dims, width) = self.declared_packed_type(dt)?;
                                (element.into(), dims, width)
                            }
                        },
                    };
                // Elaboration recorded a vector's dimensions per instance;
                // prefer them (a `[N-1:0]` of an unresolvable `N` is width 0).
                if let Some(recorded) = self.module.packed_full_dims.get(&name)
                    && matches!(
                        *element_type,
                        DataType::IntegerVector { .. } | DataType::Implicit { .. }
                    )
                {
                    let mut total: u32 = 1;
                    for &(l, r) in recorded {
                        total = total.checked_mul(u32::try_from(l.abs_diff(r) + 1).ok()?)?;
                    }
                    dimensions = recorded.to_vec();
                    width = total;
                }
                let unpacked_dims = if let Some((shape, 0)) = self.coll_shape_at(&name) {
                    shape.dims.clone()
                } else if is_assoc {
                    vec![crate::compiler::elaborate::Dim::Assoc(
                        crate::compiler::elaborate::KeyKind::Unknown,
                    )]
                } else {
                    Vec::new()
                };
                let unpacked = if !unpacked_dims.is_empty() {
                    unpacked_dims.len()
                } else if let Some((dims, _)) = self.array_nd_opt(&name) {
                    dims.len()
                } else if self.has_array_2d(&name) {
                    2
                } else if self.has_array_entry(&name)
                    || self.has_dynamic_array(&name)
                {
                    1
                } else {
                    0
                };
                // §23.6: keep an absolute top-level access absolute after
                // resolving its declaration; a later scope hint must not
                // redirect the storage lookup to a same-named child variable.
                let storage = if !is_assoc
                    && !name.contains('.')
                    && (h.root.is_some() || h.path.len() > 1)
                    && self.name_resolve_hint.borrow().is_some()
                {
                    format!("{}.{}", self.module.name, name)
                } else {
                    name
                };
                Some(DeclaredPackedAccess {
                    storage,
                    params: scope,
                    is_signed: super::elaborate::is_type_signed_resolved(
                        dt,
                        &self.module.typedef_types,
                    ),
                    static_target: None,
                    assoc_target: None,
                    assoc_struct_owner: None,
                    unpacked_dims,
                    unpacked_struct,
                    offset: 0,
                    width,
                    elem_width: width,
                    dimensions,
                    element_type,
                    unpacked,
                    invalid: false,
                    from_unpacked: unpacked > 0,
                    has_packed_or_member: false,
                })
            }
            ExprKind::Ident(h) if self.root_member_select_shape(h) && !Self::hier_has_effect_select(h) => {
                let chain = self.root_member_select_chain(h, expr.span, false, 0)?;
                self.declared_packed_access_at(&chain, below)
            }
            ExprKind::Ident(_) => self.class_coll_packed_access(expr, below),
            ExprKind::Paren(inner) => self.declared_packed_access_at(inner, below),
            ExprKind::Index { expr: base, index } => {
                if !Self::cond_expr_is_effect_free(index, false) {
                    return None;
                }
                let mut access = self.declared_packed_access_at(base, below + 1)?;
                if access.unpacked > 0
                    || self.has_dynamic_array(&access.storage)
                    || self.has_queue_var(&access.storage)
                {
                    access.from_unpacked = true;
                    let dim_opt = (!access.unpacked_dims.is_empty())
                        .then(|| access.unpacked_dims.remove(0));
                    let is_assoc_dim = matches!(
                        dim_opt,
                        Some(crate::compiler::elaborate::Dim::Assoc(_))
                    ) || (dim_opt.is_none() && self.is_associative_array(&access.storage));
                    if is_assoc_dim {
                        if !access.invalid {
                            match self.eval_assoc_key_for_dim(
                                &access.storage,
                                dim_opt.as_ref(),
                                index,
                            ) {
                                Some(k) => {
                                    let elem_name = Self::name_with_key(
                                        &access.storage,
                                        &k.to_canon_string(),
                                    );
                                    if access.unpacked <= 1 && access.unpacked_dims.is_empty() {
                                        if access.unpacked_struct.is_some() {
                                            access.assoc_struct_owner =
                                                Some((access.storage.clone(), k));
                                        } else {
                                            access.assoc_target = Some((access.storage.clone(), k));
                                        }
                                    }
                                    access.storage = elem_name;
                                }
                                None => access.invalid = true,
                            }
                        }
                    } else {
                        let is_seq = matches!(
                            dim_opt,
                            Some(
                                crate::compiler::elaborate::Dim::Queue
                                    | crate::compiler::elaborate::Dim::Dyn
                            )
                        ) || self.has_dynamic_array(&access.storage)
                            || self.has_queue_var(&access.storage);
                        if is_seq {
                            self.dollar_bound
                                .push(self.get_queue_size(&access.storage) as i64 - 1);
                        }
                        let idx = self.eval_expr(index).to_index();
                        if is_seq {
                            self.dollar_bound.pop();
                        }
                        if !access.invalid {
                            match idx {
                                Some(i) => {
                                    let in_bounds = if is_seq {
                                        i >= 0 && (i as u64) < self.get_queue_size(&access.storage)
                                    } else if let Some(crate::compiler::elaborate::Dim::Fixed(
                                        Some((lo, hi)),
                                    )) = dim_opt
                                    {
                                        i >= lo.min(hi) && i <= lo.max(hi)
                                    } else if access.unpacked == 1
                                        && let Some((lo, hi, _)) =
                                            self.array_bounds_opt(&access.storage)
                                    {
                                        i >= lo.min(hi) && i <= lo.max(hi)
                                    } else {
                                        true
                                    };
                                    if in_bounds {
                                        access.storage.push('[');
                                        Self::push_i64(&mut access.storage, i);
                                        access.storage.push(']');
                                    } else {
                                        access.invalid = true;
                                    }
                                }
                                None => access.invalid = true,
                            }
                        }
                    }
                    access.unpacked = access.unpacked.saturating_sub(1);
                    return Some(access);
                }
                let idx = self.eval_expr(index).to_index();
                let (left, right) = access
                    .dimensions
                    .first()
                    .copied()
                    .unwrap_or((access.width as i64 - 1, 0));
                let count = u32::try_from(left.abs_diff(right) + 1).ok()?;
                if access.width % count != 0 {
                    return None;
                }
                access.width /= count;
                access.is_signed = false;
                if !access.dimensions.is_empty() {
                    access.dimensions.remove(0);
                }
                access.has_packed_or_member = true;
                if access.invalid {
                    return Some(access);
                }
                let Some(index) = idx.filter(|&i| i >= left.min(right) && i <= left.max(right))
                else {
                    access.invalid = true;
                    return Some(access);
                };
                let slot = if left >= right {
                    index - right
                } else {
                    right - index
                };
                access.offset = access
                    .offset
                    .checked_add((slot as u32).checked_mul(access.width)?)?;
                Some(access)
            }
            ExprKind::RangeSelect(bx_range_select2) => {let (base, left, right, kind) = (&bx_range_select2.expr, &bx_range_select2.left, &bx_range_select2.right, &bx_range_select2.kind);
                if !Self::cond_expr_is_effect_free(left, false)
                    || !Self::cond_expr_is_effect_free(right, false)
                {
                    return None;
                }
                let mut access = self.declared_packed_access_at(base, below + 1)?;
                if access.unpacked != 0 {
                    return None;
                }
                access.has_packed_or_member = true;
                let (dl, dr) = access
                    .dimensions
                    .first()
                    .copied()
                    .unwrap_or((access.width as i64 - 1, 0));
                let count = u32::try_from(dl.abs_diff(dr) + 1).ok()?;
                if access.width % count != 0 {
                    return None;
                }
                let stride = access.width / count;
                let a = self.eval_expr(left).to_index();
                let b = self.eval_expr(right).to_index();
                let invalid_range_width = || -> Option<u32> {
                    let elems = match kind {
                        RangeKind::Constant => {
                            if let Some((a, b)) = a.zip(b) {
                                u32::try_from(a.abs_diff(b) + 1).ok()?
                            } else {
                                let ca = a.or_else(|| {
                                    super::elaborate::const_eval_i64_with_params(
                                        left,
                                        Some(&self.module.parameters),
                                    )
                                });
                                let cb = b.or_else(|| {
                                    super::elaborate::const_eval_i64_with_params(
                                        right,
                                        Some(&self.module.parameters),
                                    )
                                });
                                ca.zip(cb)
                                    .and_then(|(x, y)| u32::try_from(x.abs_diff(y) + 1).ok())
                                    .unwrap_or(1)
                            }
                        }
                        RangeKind::IndexedUp | RangeKind::IndexedDown => {
                            b.filter(|&n| n > 0).and_then(|n| u32::try_from(n).ok())?
                        }
                    };
                    elems.checked_mul(stride)
                };
                if access.invalid || a.is_none() || b.is_none() {
                    let w = invalid_range_width()?;
                    if w == 0 {
                        return None;
                    }
                    access.invalid = true;
                    access.is_signed = false;
                    access.width = w;
                    let elems = w / stride.max(1);
                    if elems > 0 {
                        if access.dimensions.is_empty() {
                            access.dimensions.push((elems as i64 - 1, 0));
                        } else {
                            access.dimensions[0] = (elems as i64 - 1, 0);
                        }
                    }
                    return Some(access);
                }
                let (a, b) = (a?, b?);
                let (l, r) = match kind {
                    RangeKind::Constant => (a, b),
                    RangeKind::IndexedUp if b > 0 => {
                        if dl >= dr {
                            (a.checked_add(b - 1)?, a)
                        } else {
                            (a, a.checked_add(b - 1)?)
                        }
                    }
                    RangeKind::IndexedDown if b > 0 => {
                        if dl >= dr {
                            (a, a.checked_sub(b - 1)?)
                        } else {
                            (a.checked_sub(b - 1)?, a)
                        }
                    }
                    _ => return None,
                };
                if l < dl.min(dr)
                    || l > dl.max(dr)
                    || r < dl.min(dr)
                    || r > dl.max(dr)
                    || (l != r && (l > r) != (dl > dr))
                {
                    return None;
                }
                access.is_signed = false;
                let slot = if dl >= dr { r - dr } else { dr - r };
                access.offset = access
                    .offset
                    .checked_add((slot as u32).checked_mul(stride)?)?;
                access.width = u32::try_from(l.abs_diff(r) + 1).ok()?.checked_mul(stride)?;
                if access.dimensions.is_empty() {
                    access.dimensions.push((l, r));
                } else {
                    access.dimensions[0] = (l, r);
                }
                Some(access)
            }
            ExprKind::MemberAccess(bx_member_access4) => {let (base, member) = (&bx_member_access4.expr, &bx_member_access4.member);
                // §23.6, §27.4: a declaration under an indexed generate
                // scope has a stored hierarchical name. A flattened member
                // of an unpacked struct may also match that spelling, but
                // must resolve through its own variable or call-frame root.
                if Self::select_entered_member_shape(expr)
                    && let Some(name) = self.query_hier_storage(expr)
                        .or_else(|| self.constant_selected_storage(expr))
                    && let Some((owner, _)) = name.rsplit_once('.')
                    && !self.module.struct_members.contains_key(owner)
                    && let Some(access) = self
                        .declared_packed_access_at(&Self::flat_name_ident(name, expr.span), below)
                {
                    return Some(access);
                }
                // #2852: inside a class method the parser's `scope::name`
                // spelling arrives as a member access whose receiver is the
                // package or class NAME, so the walk below resolved the receiver
                // alone (`p`, `C`) and matched no declaration — the select
                // degraded to a bit select. The qualified registration IS this
                // object's own shape, so rebuild the qualified name and walk it.
                if let ExprKind::Ident(h) = &base.kind
                    && h.path.len() == 1
                    && h.path[0].selects.is_empty()
                {
                    let root = h.path[0].name.name.as_str();
                    let qualified = self.module.packages.contains(&h.path[0].name.name)
                        || self.module.classes.contains_key(root);
                    if qualified {
                        let q = format!("{}::{}", root, member.name);
                        if self.module.packed_full_dims.contains_key(&q)
                            || self.module.packed_struct_fields.contains_key(&q)
                            || self.module.packed_signal_elem_widths.contains_key(&q)
                        {
                            return self.declared_packed_access_at(
                                &Self::flat_name_ident(q, expr.span),
                                below,
                            );
                        }
                    }
                }
                if !self.class_member_names().statics.is_empty()
                    && let Some(access) = self.declared_static_packed_root(expr, below)
                {
                    match access {
                        DeclaredStaticAccess::Packed(value) => return Some(value),
                        // #2852: as in the identifier arm above — a class-scope
                        // packed parameter answers `Other` here, and the member
                        // select (`C::CLP[1].f`) must still reach the generic
                        // path that reads the qualified registration.
                        DeclaredStaticAccess::Other => {
                            if !self.scope_qualified_packed_registered(expr) {
                                return None;
                            }
                        }
                    }
                }
                // A packed value of an instance's variable is no object, so it
                // is found first: the class probe evaluates the whole receiver,
                // at every level of a nested member.
                let packed = (!self.no_class_objects() && self.instance_variable_root(base))
                    .then(|| self.declared_packed_access_at(base, below + 1));
                if !self.no_class_objects()
                    && !matches!(packed, Some(Some(_)))
                    && let Some(access) = self.class_coll_packed_access(expr, below)
                {
                    return Some(access);
                }
                let mut access = match packed {
                    Some(access) => access,
                    None => self.declared_packed_access_at(base, below + 1),
                }?;
                if access.unpacked == 0
                    && let Some(su) = access.unpacked_struct.take()
                {
                    for m in &su.members {
                        for d in &m.declarators {
                            if d.name.name == member.name {
                                // Whole members of fixed or sequential struct
                                // elements (and class collection elements)
                                // retain their own port and net storage.
                                // Only descend into their layout for a further select.
                                if below == 0
                                    && (access.assoc_struct_owner.is_none()
                                        || access.storage.contains('#'))
                                {
                                    return None;
                                }
                                if !d.dimensions.is_empty() && access.storage.contains('#') {
                                    return None;
                                }
                                // Typedef-owned unpacked bounds are resolved by
                                // the general array member path, in their package.
                                if let DataType::TypeReference { name, .. } = &m.data_type
                                    && self.typedef_unpacked_dims_of(&name.qualified()).is_some()
                                {
                                    return None;
                                }
                                // Unpacked member dimensions precede all packed
                                // selects on the element, including for queue
                                // and associative-array struct owners.
                                access.unpacked_dims = d.dimensions.iter()
                                    .map(|dim| self.fixed_dim_bounds(dim)
                                        .map(|b| crate::compiler::elaborate::Dim::Fixed(Some(b))))
                                    .collect::<Option<Vec<_>>>()?;
                                access.unpacked = access.unpacked_dims.len();
                                let next_storage = format!("{}.{}", access.storage, member.name);
                                if let Some((elem_ty, dims, w)) =
                                    self.declared_packed_type(&m.data_type)
                                {
                                    access.storage = next_storage;
                                    access.offset = 0;
                                    access.width = w;
                                    access.elem_width = w;
                                    access.dimensions = dims;
                                    access.element_type = std::rc::Rc::new(elem_ty);
                                    access.is_signed = super::elaborate::is_type_signed_resolved(
                                        &m.data_type,
                                        &self.module.typedef_types,
                                    );
                                    access.has_packed_or_member = true;
                                    return Some(access);
                                }
                                if let DataType::Struct(su2) = self.resolve_dt_ref(&m.data_type)
                                    && !su2.packed
                                {
                                    access.storage = next_storage;
                                    access.unpacked_struct = Some(su2.clone());
                                    access.element_type =
                                        std::rc::Rc::new(DataType::Struct(su2.clone()));
                                    access.has_packed_or_member = true;
                                    return Some(access);
                                }
                                return None;
                            }
                        }
                    }
                    return None;
                }
                if access.unpacked != 0 || !access.dimensions.is_empty() {
                    return None;
                }
                let DataType::Struct(su) = access.element_type.as_ref() else {
                    return None;
                };
                // Memoized per declaration root + member + struct span/width:
                // element indices in `storage` are stripped so large unpacked
                // arrays of packed structs share one entry per member instead
                // of allocating per element, and hits allocate nothing.
                // §23.10: the path of an instance stays whole, as `u[0]` and
                // `u[1]` may size the members differently.
                let path = match &access.params {
                    Some(scope) if access.storage.starts_with(&*scope.prefix) => scope.prefix.len(),
                    _ => 0,
                };
                let root_base = match access.storage[path..].find('[') {
                    Some(i) => &access.storage[..path + i],
                    None => access.storage.as_str(),
                };
                let can_memo = (access.params.is_none() || path > 0)
                    && access.static_target.is_none()
                    && !root_base.is_empty()
                    && !(su.span.start == 0 && su.span.end == 0);
                let span_key = (su.span.start, su.span.end, access.width);
                if can_memo
                    && let Some(by_member) = self.packed_struct_member_memo.borrow().get(root_base)
                    && let Some(entries) = by_member.get(member.name.as_str())
                    && let Some((_, _, _, cached)) = entries
                        .iter()
                        .find(|&&(s, e, w, _)| s == span_key.0 && e == span_key.1 && w == span_key.2)
                {
                    return match cached {
                        Some((offset, width, is_signed, element, dimensions)) => {
                            if !access.invalid {
                                access.offset = access.offset.checked_add(*offset)?;
                            }
                            access.width = *width;
                            access.is_signed = *is_signed;
                            access.dimensions = dimensions.to_vec();
                            access.element_type = std::rc::Rc::clone(element);
                            access.has_packed_or_member = true;
                            Some(access)
                        }
                        None => None,
                    };
                }
                let mut remaining = access.width;
                for m in &su.members {
                    // A member sized by the instance's parameters too.
                    let (element, dimensions, width) = match &access.params {
                        Some(scope) => self.declared_packed_type_in(
                            &m.data_type,
                            &self.decl_scope_params(scope),
                        )?,
                        None => self.declared_packed_type(&m.data_type)?,
                    };
                    for d in &m.declarators {
                        if !d.dimensions.is_empty() {
                            return None;
                        }
                        let offset = if su.kind == crate::ast::types::StructUnionKind::Union {
                            0
                        } else {
                            remaining = remaining.checked_sub(width)?;
                            remaining
                        };
                        if d.name.name == member.name {
                            let is_signed = super::elaborate::is_type_signed_resolved(
                                &m.data_type,
                                &self.module.typedef_types,
                            );
                            let element_rc = std::rc::Rc::new(element);
                            if can_memo {
                                let dims_rc: std::rc::Rc<[(i64, i64)]> =
                                    std::rc::Rc::from(dimensions.as_slice());
                                let mut memo = self.packed_struct_member_memo.borrow_mut();
                                let by_member = memo
                                    .entry(root_base.into())
                                    .or_default();
                                let entries = by_member
                                    .entry(member.name.as_str().into())
                                    .or_default();
                                entries.push((
                                    span_key.0,
                                    span_key.1,
                                    span_key.2,
                                    Some((
                                        offset,
                                        width,
                                        is_signed,
                                        std::rc::Rc::clone(&element_rc),
                                        dims_rc,
                                    )),
                                ));
                            }
                            if !access.invalid {
                                access.offset = access.offset.checked_add(offset)?;
                            }
                            access.width = width;
                            access.is_signed = is_signed;
                            access.dimensions = dimensions;
                            access.element_type = element_rc;
                            access.has_packed_or_member = true;
                            return Some(access);
                        }
                    }
                }
                if can_memo {
                    let mut memo = self.packed_struct_member_memo.borrow_mut();
                    let by_member = memo.entry(root_base.into()).or_default();
                    let entries = by_member.entry(member.name.as_str().into()).or_default();
                    entries.push((span_key.0, span_key.1, span_key.2, None));
                }
                None
            }
            _ => None,
        }
    }

    pub(super) fn needs_declared_packed_access(&self, expr: &Expression) -> bool {
        let mut cur = expr;
        let mut has_member = false;
        let mut select_count = 0usize;
        let h = loop {
            match &cur.kind {
                ExprKind::Paren(inner) => cur = inner,
                ExprKind::Index { expr: base, .. } => {
                    select_count += 1;
                    cur = base;
                 },
            ExprKind::RangeSelect(bx_range_select3) => {let base = &bx_range_select3.expr;
                    select_count += 1;
                    cur = base;
                 }
                ExprKind::MemberAccess(bx_member_access5) => {let base = &bx_member_access5.expr;
                    has_member = true;
                    cur = base;
                }
                ExprKind::Ident(h) => break h,
                ExprKind::This if has_member && !self.no_class_objects() => return true,
                // §8.4: `get().p[i][b]`, once the statement holds the
                // receiver's value; the call isn't run again here.
                ExprKind::Call { .. } if has_member && !self.no_class_objects() => {
                    return select_count != 0
                        && self.chain_member_may_be_coll(expr)
                        && self.recv_call_memo_hit(cur).is_some();
                }
                _ => return false,
            }
        };
        if select_count == 0 || h.path.is_empty() {
            return false;
        }
        let head = h.path[0].name.name.as_str();
        if h.path.len() == 1
            && (Self::aref_parts(head).is_some() || Self::qref_parts(head).is_some())
        {
            return true;
        }
        if self.ref_redirect_possible()
            && h.path.len() == 1
            && self
                .ref_alias_stack
                .last()
                .and_then(|m| m.get(head))
                .is_some_and(|s| Self::aref_parts(s).is_some() || Self::qref_parts(s).is_some())
        {
            return false;
        }
        if matches!(head, "this" | "super") {
            return !self.no_class_objects()
                && h.path.len() >= 2
                && self.coll_member_possible(&h.path.last().unwrap().name.name);
        }
        if !self.no_class_objects()
            && h.path.len() == 1
            && (self.this_prop_hides(head) || self.bare_name_is_class_channel(head))
        {
            // §8.4: `ha[i].p[j]` selects from a property of an element.
            return (self.this_prop_hides(head) && self.coll_member_possible(head))
                || (has_member && self.chain_member_may_be_coll(expr));
        }
        if has_member || self.root_member_select_shape(h) {
            return true;
        }
        if !self.no_class_objects()
            && h.path.len() >= 2
            && self.coll_member_possible(&h.path.last().unwrap().name.name)
        {
            return true;
        }
        if select_count == 1 && h.path.len() < 2 {
            return false;
        }
        let name = self
            .frame_bound_bare_name(h)
            .map(std::borrow::Cow::Borrowed)
            .unwrap_or_else(|| self.resolve_hier_name(h));
        self.module
            .packed_full_dims
            .get(name.as_ref())
            .is_some_and(|d| d.len() > 1)
            || self.module.packed_struct_fields.contains_key(name.as_ref())
            || (h.path.len() >= 2 && self.packed_leaf_of_hier(name.as_ref()).is_some())
    }

    /// Whether a member named along the select chain `expr` can be a
    /// collection property of some class.
    fn chain_member_may_be_coll(&self, expr: &Expression) -> bool {
        match &expr.kind {
            ExprKind::Paren(base) | ExprKind::Index { expr: base, .. } => {
                self.chain_member_may_be_coll(base)
            }
            ExprKind::RangeSelect(rs) => self.chain_member_may_be_coll(&rs.expr),
            ExprKind::MemberAccess(ma) => {
                self.coll_member_possible(&ma.member.name)
                    || self.chain_member_may_be_coll(&ma.expr)
            }
            _ => false,
        }
    }

    pub(super) fn needs_static_packed_access(&self, expr: &Expression) -> bool {
        let (mut base, mut had_select) = match &expr.kind {
            ExprKind::Index { expr, .. } => {
                (expr.as_ref(), true)
             },
            ExprKind::RangeSelect(bx_range_select4) => {let expr = &bx_range_select4.expr;
                (expr.as_ref(), true)
             }
            // §8.9: a member (not a whole-property) target of a static packed
            // struct (`Cls::sp.m = v`, `sp.m = v` in a method).
            ExprKind::MemberAccess(_bx_member_access6) => { (expr, false) },
            ExprKind::Ident(h) if h.path.len() >= 3 => (expr, false),
            _ => return false,
        };
        // Values are seeded lazily: an empty value map must not discard the
        // first selected write. Eligibility comes from the declarations.
        let names = self.class_member_names();
        if names.statics.is_empty() {
            return false;
        }
        let candidate = |name: &str| {
            name.as_bytes()
                .first()
                .is_some_and(|&b| names.static_first[b as usize])
                && names.statics.contains(name)
        };
        let mut in_member = false;
        loop {
            match &base.kind {
                ExprKind::Index { expr, .. } => {
                    had_select = true;
                    base = expr;
                 },
            ExprKind::RangeSelect(bx_range_select5) => {let expr = &bx_range_select5.expr;
                    had_select = true;
                    base = expr;
                 }
                ExprKind::Paren(expr) => base = expr,
                ExprKind::MemberAccess(bx_member_access7) => {let (expr, member) = (&bx_member_access7.expr, &bx_member_access7.member);
                    if (had_select || in_member) && candidate(&member.name) {
                        return true;
                    }
                    in_member = true;
                    base = expr;
                }
                _ => break,
            }
        }
        match &base.kind {
            ExprKind::Ident(h) if h.path.len() == 1 => {
                (had_select || in_member)
                    && (self.class_context_stack.last().is_some_and(Option::is_some)
                        || self.this_stack.last().copied().flatten().is_some())
                    && candidate(&h.path[0].name.name)
            }
            ExprKind::Ident(h) if h.path.len() == 2 => {
                (had_select || in_member) && candidate(&h.path[1].name.name)
            }
            ExprKind::Ident(h) if h.path.len() >= 3 => candidate(&h.path[1].name.name),
            _ => false,
        }
    }

    pub(super) fn packed_local_static_key(&self, name: &str) -> Option<String> {
        if self.in_const_param_eval || !self.static_local_names.contains(name) {
            return None;
        }
        let key = self.static_local_key_for(name)?;
        self.static_local_keys.contains(&key).then_some(key)
    }

    pub(super) fn packed_local_value(&mut self, name: &str) -> Option<Value> {
        if let Some(key) = self.packed_local_static_key(name) {
            return self.static_local_vars.get(&key).cloned();
        }
        // #2852: a class-scope packed parameter (`C::CP[1]`, `C::CLP[1].f`) has
        // no storage cell of its own: the elaborated parameter table holds a
        // placeholder for it (its initializer is evaluated on demand), so the
        // slice of a packed element read zero. Ask the class's own constant.
        if let Some((cls, member)) = name.split_once("::")
            && self.module.classes.contains_key(cls)
            && let Some(v) = self.class_scoped_const(cls, member)
        {
            return Some(v);
        }
        // §13.5.2: a selected read can take this path before the
        // ordinary alias redirect. Read the actual, not the copy-in slot.
        self.ref_alias_base_value(name).or_else(|| self.get_local_or_signal(name))
    }

    fn invalid_packed_access_val(&self, access: &DeclaredPackedAccess) -> Value {
        let mut out = if super::elaborate::is_type_two_state_resolved(
            &access.element_type,
            &self.module.typedef_types,
        ) {
            Value::zero(access.width)
        } else {
            Value::new(access.width)
        };
        out.is_signed = access.is_signed;
        out
    }

    pub(super) fn read_declared_packed_access(&mut self, expr: &Expression) -> Option<Value> {
        let Some(access) = self.declared_packed_access(expr) else {
            return self.read_partial_packed_range(expr);
        };
        if access.unpacked != 0 || access.width == 0 {
            return None;
        }
        if access.invalid {
            return Some(self.invalid_packed_access_val(&access));
        }
        let value = if let Some((class, spec, member)) = &access.static_target {
            self.static_read_in(class, spec.clone(), member)?
        } else if let Some((assoc_name, key)) = &access.assoc_target {
            match self
                .assoc_get_scalar(assoc_name, key)
                .or_else(|| self.assoc_default_val(assoc_name))
            {
                Some(v) => v,
                None => return Some(self.invalid_packed_access_val(&access)),
            }
        } else {
            match self.packed_local_value(&access.storage) {
                Some(v) => v,
                None if access.from_unpacked => {
                    return Some(self.invalid_packed_access_val(&access));
                }
                None => return None,
            }
        };
        let end = access.offset.checked_add(access.width)?;
        if end > value.width {
            return None;
        }
        let mut selected = value.range_select((end - 1) as usize, access.offset as usize);
        if selected.has_xz()
            && super::elaborate::is_type_two_state_resolved(
                &access.element_type,
                &self.module.typedef_types,
            )
        {
            selected = selected.to_two_state();
        }
        selected.is_signed = access.is_signed;
        Some(selected)
    }

    pub(super) fn write_declared_packed_access(
        &mut self,
        expr: &Expression,
        value: &Value,
    ) -> Option<bool> {
        // Each piece is (bit in the stored vector, bit in the fitted value,
        // width); a select inside its dimension is one piece.
        let (access, fit_w, partial) = match self.declared_packed_access(expr) {
            Some(access) => {
                let w = access.width;
                (access, w, None)
            }
            None => {
                let (access, w, pieces) = self.partial_packed_range_pieces(expr)?;
                (access, w, Some(pieces))
            }
        };
        if access.unpacked != 0 || fit_w == 0 {
            return None;
        }
        if access.invalid {
            return Some(false);
        }
        if partial.as_ref().is_some_and(|p| p.is_empty()) {
            return Some(false);
        }
        let single = [(access.offset, 0, access.width)];
        let pieces: &[(u32, u32, u32)] = partial.as_deref().unwrap_or(&single);
        if access.static_target.is_none()
            && access.assoc_target.is_none()
            && self.forced_names.contains(&access.storage)
        {
            return Some(false);
        }
        let fitted = if value.has_xz()
            && super::elaborate::is_type_two_state_resolved(
                &access.element_type,
                &self.module.typedef_types,
            ) {
            value.to_two_state().resize_for_assign(fit_w)
        } else {
            value.resize_for_assign(fit_w)
        };
        if let Some((assoc_name, key)) = access.assoc_target.clone() {
            if assoc_name.contains('[') && !self.is_associative_array(&assoc_name) {
                if !self.ensure_row(&assoc_name) {
                    return Some(false);
                }
            }
            let existing = self.assoc_get_scalar(&assoc_name, &key);
            let fresh = existing.is_none();
            let mut stored = existing
                .or_else(|| self.assoc_default_val(&assoc_name))
                .unwrap_or_else(|| {
                    let w = self
                        .assoc_elem_width(&assoc_name)
                        .unwrap_or(access.elem_width)
                        .max(1);
                    if super::elaborate::is_type_two_state_resolved(
                        &access.element_type,
                        &self.module.typedef_types,
                    ) {
                        Value::zero(w)
                    } else {
                        Value::new(w)
                    }
                });
            for &(dst, _, w) in pieces {
                if dst.checked_add(w)? > stored.width {
                    return None;
                }
            }
            let mut changed = false;
            for &(dst, src, w) in pieces {
                changed |= stored.copy_bits_from(dst as usize, &fitted, src as usize, w as usize);
            }
            if changed || fresh {
                let mut fitted_elem = self.fit_assoc_elem_val(&assoc_name, stored);
                if super::elaborate::is_type_two_state_resolved(
                    &access.element_type,
                    &self.module.typedef_types,
                ) && fitted_elem.has_xz()
                {
                    fitted_elem = fitted_elem.to_two_state();
                }
                let wrote = self.assoc_set_scalar(&assoc_name, key, fitted_elem);
                if wrote || fresh {
                    self.touch_queue(&assoc_name);
                }
                return Some(wrote || fresh);
            }
            return Some(false);
        }
        if access.static_target.is_none() && pieces.len() == 1 {
            let (dst, src, w) = pieces[0];
            if let Some(store) = self.whole_var_store(&access.storage) {
                match store {
                    VarStore::Table(id) if src == 0 && w == fit_w => {
                        if let Some(changed) = self.splice_signal_bits(id, dst as usize, &fitted) {
                            if changed {
                                self.touch_elem_base(&access.storage);
                            }
                            return Some(changed);
                        }
                    }
                    VarStore::Frame
                        if self.packed_local_static_key(&access.storage).is_none() =>
                    {
                        if self
                            .local_stack
                            .last()
                            .is_some_and(|f| f.contains_key(&access.storage))
                            && let Some(cur) = self
                                .local_stack
                                .last_mut()
                                .and_then(|f| f.make_mut().get_mut(&access.storage))
                        {
                            if dst.checked_add(w)? > cur.width {
                                return None;
                            }
                            return Some(cur.copy_bits_from(
                                dst as usize,
                                &fitted,
                                src as usize,
                                w as usize,
                            ));
                        }
                    }
                    _ => {}
                }
            }
        }
        if let Some((base_name, key)) = access.assoc_struct_owner.clone()
            && self.packed_local_value(&access.storage).is_none()
            && let Some(su) = self.queue_elem_struct(&base_name)
        {
            let elem_prefix = Self::name_with_key(&base_name, &key.to_canon_string());
            self.init_assoc_struct_elem_defaults(&base_name, key, &elem_prefix, &su);
        }
        let mut stored = if let Some((class, spec, member)) = &access.static_target {
            self.static_read_in(class, spec.clone(), member)?
        } else {
            match self.packed_local_value(&access.storage) {
                Some(v) => v,
                None if access.from_unpacked => {
                    if !access.has_packed_or_member && partial.is_none() {
                        return None;
                    }
                    return Some(false);
                }
                None => return None,
            }
        };
        for &(dst, _, w) in pieces {
            if dst.checked_add(w)? > stored.width {
                return None;
            }
        }
        let mut changed = false;
        for &(dst, src, w) in pieces {
            changed |= stored.copy_bits_from(dst as usize, &fitted, src as usize, w as usize);
        }
        if changed {
            if let Some((class, spec, member)) = access.static_target {
                self.static_write_in(&class, spec, &member, stored);
            } else {
                if let Some(key) = self.packed_local_static_key(&access.storage) {
                    self.static_local_vars.insert(key, stored.clone());
                }
                self.set_local_or_signal(&access.storage, stored);
            }
        }
        Some(changed)
    }

    /// §11.5.1: a part-select after an index or member that runs partly (or
    /// wholly) past its dimension reads x for its elements outside it; the
    /// generic read placed it as bits (`a[0][k +: 2]` with `k = 5` read 0).
    fn read_partial_packed_range(&mut self, expr: &Expression) -> Option<Value> {
        let (access, fit_w, pieces) = self.partial_packed_range_pieces(expr)?;
        if fit_w == 0 {
            return None;
        }
        if access.invalid {
            let mut out = if super::elaborate::is_type_two_state_resolved(
                &access.element_type,
                &self.module.typedef_types,
            ) {
                Value::zero(fit_w)
            } else {
                Value::new(fit_w)
            };
            out.is_signed = false;
            return Some(out);
        }
        let stored = if let Some((class, spec, member)) = &access.static_target {
            self.static_read_in(class, spec.clone(), member)?
        } else if let Some((assoc_name, key)) = &access.assoc_target {
            match self
                .assoc_get_scalar(assoc_name, key)
                .or_else(|| self.assoc_default_val(assoc_name))
            {
                Some(v) => v,
                None => {
                    return Some(if super::elaborate::is_type_two_state_resolved(
                        &access.element_type,
                        &self.module.typedef_types,
                    ) {
                        Value::zero(fit_w)
                    } else {
                        Value::new(fit_w)
                    });
                }
            }
        } else {
            match self.packed_local_value(&access.storage) {
                Some(v) => v,
                None if access.from_unpacked => {
                    return Some(if super::elaborate::is_type_two_state_resolved(
                        &access.element_type,
                        &self.module.typedef_types,
                    ) {
                        Value::zero(fit_w)
                    } else {
                        Value::new(fit_w)
                    });
                }
                None => return None,
            }
        };
        let mut out = Value::new(fit_w);
        for (src, dst, w) in pieces {
            if src.checked_add(w)? > stored.width {
                return None;
            }
            out.copy_bits_from(dst as usize, &stored, src as usize, w as usize);
        }
        // A two-state element reads its missing bits as 0 (§7.4.6).
        if super::elaborate::is_type_two_state_resolved(
            &access.element_type,
            &self.module.typedef_types,
        ) {
            out = out.to_two_state();
        }
        Some(out)
    }

    /// §11.5.1: a part-select after an index or member that runs partly (or
    /// wholly) past its dimension writes only its elements inside it. The
    /// declaration walk declines such a select, and the generic store then
    /// placed it wrongly: `a[0][k +: 2] = 16'hbbaa` on
    /// `logic [3:0][5:0][7:0] a` with `k = 5` wrote nothing, and
    /// `a[1][k -: 2]` with `k = 0` wrote one bit. Returns the access of the
    /// select's base, the width of the value the select stands for, and the
    /// pieces of it that land inside the dimension.
    #[allow(clippy::type_complexity)]
    fn partial_packed_range_pieces(
        &mut self,
        expr: &Expression,
    ) -> Option<(DeclaredPackedAccess, u32, Vec<(u32, u32, u32)>)> {
        let ExprKind::RangeSelect(bx_range_select6) = &expr.kind
        else {
            return None;
        };let (base, left, right, kind) = (&bx_range_select6.expr, &bx_range_select6.left, &bx_range_select6.right, &bx_range_select6.kind);
        if !matches!(
            base.kind,
            ExprKind::Index { .. } | ExprKind::MemberAccess(_)
        ) || !Self::cond_expr_is_effect_free(left, false)
            || !Self::cond_expr_is_effect_free(right, false)
        {
            return None;
        }
        let access = self.declared_packed_access_at(base, 1)?;
        if access.unpacked != 0 || access.width == 0 {
            return None;
        }
        let (dl, dr) = access
            .dimensions
            .first()
            .copied()
            .unwrap_or((access.width as i64 - 1, 0));
        let a = self.eval_expr(left).to_index()?;
        let b = self.eval_expr(right).to_index()?;
        let (l, r) = match kind {
            RangeKind::Constant => (a, b),
            RangeKind::IndexedUp if b > 0 => {
                if dl >= dr {
                    (a.checked_add(b - 1)?, a)
                } else {
                    (a, a.checked_add(b - 1)?)
                }
            }
            RangeKind::IndexedDown if b > 0 => {
                if dl >= dr {
                    (a, a.checked_sub(b - 1)?)
                } else {
                    (a.checked_sub(b - 1)?, a)
                }
            }
            _ => return None,
        };
        if l != r && (l > r) != (dl > dr) {
            return None;
        }
        let count = u32::try_from(dl.abs_diff(dr) + 1).ok()?;
        if access.width % count != 0 {
            return None;
        }
        let stride = access.width / count;
        let n = u32::try_from(l.abs_diff(r) + 1).ok()?;
        let fit_w = n.checked_mul(stride)?;
        if access.invalid {
            return Some((access, fit_w, Vec::new()));
        }
        // Element `k` of the value (from its least significant end) has
        // label `r + k*step`.
        let step: i64 = if l >= r { 1 } else { -1 };
        let (lo, hi) = (dl.min(dr), dl.max(dr));
        let mut pieces = Vec::new();
        for k in 0..n {
            let label = r + i64::from(k) * step;
            if label < lo || label > hi {
                continue;
            }
            let slot = if dl >= dr { label - dr } else { dr - label };
            let dst = access
                .offset
                .checked_add(u32::try_from(slot).ok()?.checked_mul(stride)?)?;
            pieces.push((dst, k * stride, stride));
        }
        Some((access, fit_w, pieces))
    }

    /// §7.4.1: the declared range of `dt`, directly or through a typedef,
    /// when it is a vector of one packed dimension other than `[n-1:0]`.
    pub(super) fn lone_offset_range(&self, dt: &DataType) -> Option<(i64, i64)> {
        match self.packed_shape(dt)? {
            (dims, None, _) => match dims[..] {
                [(l, r)] if r != 0 || l < 0 => Some((l, r)),
                _ => None,
            },
            _ => None,
        }
    }

    pub(super) fn select_base_elem_dim(&self, base: &Expression) -> Option<(i64, i64)> {
        let (dims, level) = self.select_base_elem_level(base)?;
        dims.get(level).copied()
    }

    /// §7.4.3, §11.5.1: width in bits of one element of the dimension a
    /// part-select on the index chain `base` addresses, when it is not the
    /// last one — `a[0][5:0]` on `logic [3:0][5:0][7:0] a` counts six 8-bit
    /// elements. None for a select of bits.
    pub(super) fn select_base_elem_stride(&self, base: &Expression) -> Option<u32> {
        let (dims, level) = self.select_base_elem_level(base)?;
        if level + 1 >= dims.len() {
            return None;
        }
        let stride: u64 = dims[level + 1..]
            .iter()
            .map(|&(l, r)| (l - r).unsigned_abs() + 1)
            .product();
        u32::try_from(stride).ok().filter(|&w| w > 1)
    }

    /// The packed dimensions of the element an index chain `base` lands in,
    /// and which of them a select on `base` addresses.
    fn select_base_elem_level(&self, base: &Expression) -> Option<(&[(i64, i64)], usize)> {
        let mut cur = base;
        let mut layers = 0usize;
        while let ExprKind::Index { expr: inner, .. } = &cur.kind {
            cur = inner;
            layers += 1;
        }
        if layers == 0 {
            return None;
        }
        let ExprKind::Ident(h) = &cur.kind else {
            return None;
        };
        let nm = self.resolve_hier_name(h);
        let dims = self.module.packed_full_dims.get(&*nm)?;
        let mut udepth = if let Some((sh, _)) = self.array_nd_opt(&*nm) {
            sh.len()
        } else if self.has_array_2d(&*nm) {
            2
        } else if self.has_array_entry(&*nm)
            || self.has_dynamic_array(&*nm)
            || self.has_assoc_entry(&*nm)
        {
            1
        } else {
            0
        };
        // Element-is-collection (array of queues): the flat element keys
        // `nm[...]` add one more unpacked layer.
        if udepth > 0 && layers > udepth {
            let elem_prefix = format!("{}[", nm);
            if self
                .module
                .dynamic_arrays
                .iter()
                .any(|k| k.starts_with(elem_prefix.as_str()))
                || self
                    .module
                    .associative_arrays
                    .keys()
                    .any(|k| k.starts_with(elem_prefix.as_str()))
            {
                udepth += 1;
            }
        }
        if layers < udepth {
            // An unpacked SLICE (a row of a 2-D array), not a packed element.
            return None;
        }
        Some((dims.as_slice(), layers - udepth))
    }

    /// `[N-1:0]` maps idx→(idx-lo)·w, an ASCENDING `[0:N-1]` mirrors the slot
    /// order (element 0 is the TOP slot). The raw `idx*elem_w` computation is
    /// only right for the normalized descending case.
    pub(super) fn packed_elem_lsb(&self, name: &str, idx: i64, elem_w: u32) -> Option<usize> {
        let lsb = match self
            .module
            .packed_full_dims
            .get(name)
            .and_then(|d| d.first())
        {
            None => idx * elem_w as i64,
            Some(&(dl, dr)) => {
                let (lo_b, hi_b) = (dl.min(dr), dl.max(dr));
                if idx < lo_b || idx > hi_b {
                    return None;
                }
                let count = hi_b - lo_b + 1;
                let off = idx - lo_b;
                let slot = if dl >= dr { off } else { count - 1 - off };
                slot * elem_w as i64
            }
        };
        (lsb >= 0).then_some(lsb as usize)
    }

    /// Whether a packed vector/array `name` is a 2-STATE (`bit`) type. Used
    /// to relativize an out-of-range element read to a known ZERO element
    /// (which a 2-state value cannot express as x; reference simulators do
    /// the same) instead of x, for a 4-state (`logic`) array keeps x.
    pub(super) fn packed_array_two_state(&self, name: &str) -> bool {
        self.module.var_decl_types.get(name).is_some_and(|dt| {
            super::elaborate::is_type_two_state_resolved(dt, &self.module.typedef_types)
        })
    }

    /// §7.4.1: bit position of LABEL `label` within one element of packed
    /// multi-D signal `name` — mirrors an ASCENDING inner dimension
    /// (`[0:W-1]` label 0 is the element's MSB). Descending or unregistered
    /// dims return the label unchanged.
    pub(super) fn packed_inner_bit(&self, name: &str, label: i64, elem_w: u32) -> Option<usize> {
        match self
            .module
            .packed_full_dims
            .get(name)
            .and_then(|d| d.get(1))
        {
            None => (label >= 0).then_some(label as usize),
            Some(&(dl, dr)) => {
                let (lo_b, hi_b) = (dl.min(dr), dl.max(dr));
                if label < lo_b || label > hi_b {
                    return None;
                }
                let count = hi_b - lo_b + 1;
                let off = label - lo_b;
                let slot = if dl >= dr { off } else { count - 1 - off };
                let _ = elem_w;
                (slot >= 0).then_some(slot as usize)
            }
        }
    }

    /// §7.4.1: whether a packed-struct MEMBER's declared (outermost) packed
    /// dimension is ASCENDING (`bit [0:15] b`), and the member's width — bit
    /// LABELS then mirror (`b[14:15]` is the LOW two bits). None for
    /// descending/undimensioned members.
    pub(super) fn struct_member_ascending(&self, root: &str, field: &str) -> Option<u32> {
        let dt = self.module.var_decl_types.get(root)?;
        let resolved = super::elaborate::resolve_typedef_chain(dt, &self.module.typedef_types);
        let crate::ast::types::DataType::Struct(su) = resolved else {
            return None;
        };
        let leaf = field.rsplit('.').next().unwrap_or(field);
        for m in &su.members {
            if !m.declarators.iter().any(|d| d.name.name == leaf) {
                continue;
            }
            let dims = match &m.data_type {
                crate::ast::types::DataType::IntegerVector { dimensions, .. } => dimensions,
                _ => return None,
            };
            // Multi-dim members (`bit [0:7][7:0] a`) are handled by the
            // ELEMENT-scaling path, which already normalizes slot order via
            // packed_full_dims — mirroring again here corrupted the offsets.
            if dims.len() != 1 {
                return None;
            }
            if let Some(crate::ast::types::PackedDimension::Range { left, right, .. }) =
                dims.first()
            {
                let l = super::elaborate::const_eval_i64_with_params(
                    left,
                    Some(&self.module.parameters),
                )?;
                let r = super::elaborate::const_eval_i64_with_params(
                    right,
                    Some(&self.module.parameters),
                )?;
                if l < r {
                    return Some((r - l + 1) as u32);
                }
            }
            return None;
        }
        None
    }

    /// §7.2.1: whether a packed-struct MEMBER's declared type is signed —
    /// slices of the parent are unsigned bit patterns, so member reads must
    /// re-stamp the declared signedness (`struct packed { int s; ... } x;`
    /// printed `x.s` as 4294967276 instead of -20). Resolves through the
    /// root's declared struct type; nested paths use the leaf member name.
    /// §7.3: `field` is a `real` or `realtime` member of the unpacked
    /// untagged union variable `root`. The union is one piece of storage, so
    /// the member holds the real's IEEE 754 bits: a write stores them
    /// (`$realtobits`) and a read takes them back (`$bitstoreal`).
    pub(super) fn union_real_member(&self, root: &str, field: &str) -> bool {
        let Some(dt) = self.module.var_decl_types.get(root) else {
            return false;
        };
        let crate::ast::types::DataType::Struct(su) =
            super::elaborate::resolve_typedef_chain(dt, &self.module.typedef_types)
        else {
            return false;
        };
        if su.packed || su.tagged || !matches!(su.kind, crate::ast::types::StructUnionKind::Union) {
            return false;
        }
        su.members.iter().any(|m| {
            m.declarators.iter().any(|d| d.name.name == field)
                && matches!(
                    super::elaborate::resolve_typedef_chain(&m.data_type, &self.module.typedef_types),
                    crate::ast::types::DataType::Real { kind, .. }
                        if !matches!(kind, crate::ast::types::RealType::ShortReal)
                )
        })
    }

    /// The value read from a `union_real_member`: its bits as a real.
    pub(super) fn union_real_read(v: Value) -> Value {
        Value::from_f64(f64::from_bits(v.to_u64().unwrap_or(0)))
    }

    pub(super) fn struct_member_signed(&self, root: &str, field: &str) -> bool {
        let Some(dt) = self.module.var_decl_types.get(root) else {
            return false;
        };
        let resolved = super::elaborate::resolve_typedef_chain(dt, &self.module.typedef_types);
        let crate::ast::types::DataType::Struct(su) = resolved else {
            return false;
        };
        // §7.2.1: a nested member keeps its own declared type's sign. Walk the
        // path through each member's type, typedefs included (`ti.m.a.v` with
        // `mid_t m; leaf_t a;`), before the leaf-name search below, which only
        // looks inside members declared as inline structs.
        let mut cur = dt;
        let mut walked = true;
        for seg in field.split('.') {
            let crate::ast::types::DataType::Struct(s) =
                super::elaborate::resolve_typedef_chain(cur, &self.module.typedef_types)
            else {
                walked = false;
                break;
            };
            match s
                .members
                .iter()
                .find(|m| m.declarators.iter().any(|d| d.name.name == seg))
            {
                Some(m) => cur = &m.data_type,
                None => {
                    walked = false;
                    break;
                }
            }
        }
        if walked {
            return super::elaborate::is_type_signed_resolved(cur, &self.module.typedef_types);
        }
        let leaf = field.rsplit('.').next().unwrap_or(field);
        fn find_signed(
            su: &crate::ast::types::StructUnionType,
            leaf: &str,
            module: &ElaboratedModule,
        ) -> bool {
            for m in &su.members {
                for d in &m.declarators {
                    if d.name.name == leaf {
                        return super::elaborate::is_type_signed_resolved(
                            &m.data_type,
                            &module.typedef_types,
                        );
                    }
                }
                if let crate::ast::types::DataType::Struct(inner) = &m.data_type {
                    if find_signed(inner, leaf, module) {
                        return true;
                    }
                }
            }
            false
        }
        find_signed(su, leaf, &self.module)
    }

    /// Leaf identifier name of an expression, if it is a plain (possibly
    /// scoped/dotted) identifier.
    /// §8.23, §8.25.1: the width of a typedef named through a class
    /// specialization or a typedef of one, nested classes included —
    /// `C#(6)::td`, `C#(.W(6))::Inner::td`, `alias_t::td`,
    /// `alias_t::Inner::td`. None for any other member chain.
    /// §8.25.1: width of `ClassName::TypeParam` under the active specialization
    /// (when compatible with `ClassName`) or `ClassName`'s default.
    pub(super) fn class_scoped_type_param_width(
        &self,
        cls_name: &str,
        tp_name: &str,
    ) -> Option<u32> {
        let cd = self.module.classes.get(cls_name)?;
        if !cd.type_param_names.iter().any(|t| t == tp_name) {
            return None;
        }
        let spec = match &self.current_spec {
            Some((b, sig)) if b == cls_name => Some((cls_name.to_string(), sig.clone())),
            Some((b, sig)) if self.class_extends(b, cls_name) => self
                .ancestor_spec(b, sig, cls_name)
                .map(|s| (cls_name.to_string(), s)),
            _ => Some((
                cls_name.to_string(),
                self.canonicalize_spec_sig(cls_name, ""),
            )),
        };
        let concrete = self.resolve_type_param_with(tp_name, &spec)?;
        atom_type_keyword_width(&concrete)
            .or_else(|| vector_fragment_width(&concrete))
            .or_else(|| self.module.typedefs.get(&concrete).copied())
            .or_else(|| self.concrete_type_width(&concrete))
    }

    /// Does the active specialization's class reach `target` through the class
    /// hierarchy (itself, an `extends` ancestor, or an `implements` interface,
    /// transitively)? A `::`-qualified type name rooted at such a class must be
    /// resolved against the active specialization rather than the module-level
    /// default width (§8.25.1).
    fn current_spec_covers(&self, target: &str) -> bool {
        let Some((base, _)) = &self.current_spec else {
            return false;
        };
        if base == target || self.class_extends(base, target) {
            return true;
        }
        let mut queue: Vec<String> = vec![base.clone()];
        let mut seen: HashSet<String> = HashSet::default();
        while let Some(cn) = queue.pop() {
            if !seen.insert(cn.clone()) {
                continue;
            }
            let Some(cd) = self.module.classes.get(&cn) else {
                continue;
            };
            if cd.implements.iter().any(|i| i == target) || cd.extends.as_deref() == Some(target) {
                return true;
            }
            queue.extend(cd.implements.iter().cloned());
            if let Some(e) = cd.extends.as_deref() {
                queue.push(e.to_string());
            }
        }
        false
    }

    pub(super) fn spec_scoped_type_width(&mut self, e: &Expression) -> Option<u32> {
        let mut links: Vec<&str> = Vec::new();
        let mut root = e;
        while let ExprKind::MemberAccess(bx_member_access8) = &root.kind {let (expr, member) = (&bx_member_access8.expr, &bx_member_access8.member);
            links.push(member.name.as_str());
            root = expr;
        }
        links.reverse();
        // `ClassName::TypeParam` (§8.25.1): inside or outside the class, a
        // scoped type parameter resolves against the active specialization
        // (when compatible with `ClassName`) or the class's default.
        if let ExprKind::Ident(h) = &root.kind
            && links.is_empty()
            && h.path.len() == 2
            && h.root.is_none()
            && h.path.iter().all(|s| s.selects.is_empty())
            && !self.signal_name_to_id.contains_key(h.path[0].name.name.as_str())
            && let Some(w) =
                self.class_scoped_type_param_width(&h.path[0].name.name, &h.path[1].name.name)
        {
            return Some(w);
        }
        // `alias_t::td` also parses as one scoped identifier.
        if let ExprKind::Ident(h) = &root.kind
            && links.is_empty()
            && h.path.len() == 1
            && h.root.is_none()
            && h.path[0].selects.is_empty()
            && h.path[0].name.name.contains("::")
        {
            let parts: Vec<&str> = h.path[0].name.name.split("::").collect();
            if parts.len() >= 2
                // A `::`-qualified MEMBER-typedef access inside a parameterized
                // class method (`$bits(r)` for `typedef logic [W-1:0] r` is
                // canonicalized to `P::r`) must resolve against the ACTIVE
                // specialization, not the module-level default width — defer to
                // the specialization-aware fall-through when `parts[0]` is the
                // current class or one of its (extends/implements) ancestors.
                && !self.current_spec_covers(parts[0])
                && !self.signal_name_to_id.contains_key(parts[0])
                && !self.var_class_types.contains_key(parts[0])
                && self.local_class_type_of(parts[0]).is_none()
                && (self.module.typedef_types.contains_key(parts[0])
                    || self.module.classes.contains_key(parts[0])
                    || (parts.len() >= 3
                        && self
                            .module
                            .classes
                            .contains_key(&format!("{}::{}", parts[0], parts[1]))))
            {
                let ident = |n: &str| crate::ast::Identifier {
                    name: n.to_string(),
                    span: crate::ast::Span::dummy(),
                };
                let tn = crate::ast::types::TypeName {
                    scopes: parts[..parts.len() - 1]
                        .iter()
                        .map(|p| crate::ast::types::TypeScope {
                            name: ident(p),
                            type_args: Vec::new(),
                        })
                        .collect(),
                    name: ident(parts[parts.len() - 1]),
                    span: crate::ast::Span::dummy(),
                    bound: Default::default(),
                };
                if let Some(w) = super::elaborate::specialized_class_scope_width(&tn, &self.module)
                {
                    return Some(w);
                }
            }
        }
        if let ExprKind::Ident(h) = &root.kind
            && links.is_empty()
            && h.path.len() >= 2
            && h.root.is_none()
            && h.path.iter().all(|s| s.selects.is_empty())
            && !self.signal_name_to_id.contains_key(h.path[0].name.name.as_str())
            && (h.path[1..].iter().any(|s| s.scoped)
                || (!self.var_class_types.contains_key(&h.path[0].name.name)
                    && self.local_class_type_of(&h.path[0].name.name).is_none()))
            && (self
                .module
                .typedef_types
                .contains_key(h.path[0].name.name.as_str())
                || self
                    .module
                    .classes
                    .contains_key(h.path[0].name.name.as_str())
                || (h.path.len() >= 3
                    && self.module.classes.contains_key(&format!(
                        "{}::{}",
                        h.path[0].name.name, h.path[1].name.name
                    ))))
        {
            let n = h.path.len();
            let tn = crate::ast::types::TypeName {
                scopes: h.path[..n - 1]
                    .iter()
                    .map(|s| crate::ast::types::TypeScope {
                        name: s.name.clone(),
                        type_args: Vec::new(),
                    })
                    .collect(),
                name: h.path[n - 1].name.clone(),
                span: crate::ast::Span::dummy(),
                bound: Default::default(),
            };
            if let Some(w) = super::elaborate::specialized_class_scope_width(&tn, &self.module) {
                return Some(w);
            }
        }
        let leaf = links.pop()?;
        match &root.kind {
            ExprKind::Specialization(_bx_specialization) => {
                let (base, sig) = self
                    .resolve_call_spec_params(Self::extract_call_spec(root), &self.current_spec)?;
                if !self.module.classes.contains_key(&base) {
                    return None;
                }
                let saved = self.current_spec.replace((base.clone(), sig.clone()));
                let bound = self.class_spec_value_params().unwrap_or_default();
                self.current_spec = saved;
                if links.is_empty()
                    && let Some(cd) = self.module.classes.get(&base)
                    && let Some(DataType::TypeReference { name: tn, dimensions, .. }) =
                        cd.typedef_targets.get(leaf)
                    && !tn.has_scope()
                    && cd.type_param_names.iter().any(|p| p == &tn.name.name)
                    && let Some(concrete) =
                        self.resolve_type_param_with(&tn.name.name, &Some((base.clone(), sig.clone())))
                    && let Some(elem_w) = atom_type_keyword_width(&concrete)
                        .or_else(|| vector_fragment_width(&concrete))
                        .or_else(|| self.module.typedefs.get(&concrete).copied())
                {
                    let mult: u64 = dimensions
                        .iter()
                        .filter_map(|d| match d {
                            crate::ast::types::PackedDimension::Range { left, right, .. } => {
                                let l = super::elaborate::const_eval_i64_with_params(left, None)?;
                                let r = super::elaborate::const_eval_i64_with_params(right, None)?;
                                Some(l.abs_diff(r) + 1)
                            }
                            _ => None,
                        })
                        .product();
                    return u32::try_from(u64::from(elem_w).saturating_mul(mult)).ok();
                }
                super::elaborate::class_scope_typedef_width(
                    &base,
                    &bound,
                    &links,
                    leaf,
                    &self.module,
                )
                .or_else(|| {
                    // §8.25: `C#(bit[7:0])::T` — the leaf is a TYPE
                    // parameter of the specialized class, sized by
                    // its binding in this specialization.
                    if !links.is_empty() {
                        return None;
                    }
                    let concrete =
                        self.resolve_type_param_with(leaf, &Some((base, sig)))?;
                    atom_type_keyword_width(&concrete)
                        .or_else(|| vector_fragment_width(&concrete))
                        .or_else(|| self.module.typedefs.get(&concrete).copied())
                })
            }
            ExprKind::Ident(h)
                if links.is_empty()
                    && h.path.len() == 1
                    && h.path[0].selects.is_empty()
                    && !self.signal_name_to_id.contains_key(h.path[0].name.name.as_str())
                    && self
                        .class_scoped_type_param_width(&h.path[0].name.name, leaf)
                        .is_some() =>
            {
                self.class_scoped_type_param_width(&h.path[0].name.name, leaf)
            }
            ExprKind::Ident(h)
                if h.path.len() == 1
                    && h.path[0].selects.is_empty()
                    && (self
                        .module
                        .typedef_types
                        .contains_key(h.path[0].name.name.as_str())
                        || (!self.signal_name_to_id.contains_key(h.path[0].name.name.as_str())
                            && !self.var_class_types.contains_key(&h.path[0].name.name)
                            && self.local_class_type_of(&h.path[0].name.name).is_none()
                            && (self
                                .module
                                .classes
                                .contains_key(h.path[0].name.name.as_str())
                                || links.first().is_some_and(|l| {
                                    self.module.classes.contains_key(&format!(
                                        "{}::{}",
                                        h.path[0].name.name, l
                                    ))
                                })))) =>
            {
                let ident = |n: &str| crate::ast::Identifier {
                    name: n.to_string(),
                    span: crate::ast::Span::dummy(),
                };
                let mut scopes = vec![crate::ast::types::TypeScope {
                    name: h.path[0].name.clone(),
                    type_args: Vec::new(),
                }];
                scopes.extend(links.iter().map(|l| crate::ast::types::TypeScope {
                    name: ident(l),
                    type_args: Vec::new(),
                }));
                let tn = crate::ast::types::TypeName {
                    scopes,
                    name: ident(leaf),
                    span: crate::ast::Span::dummy(),
                    bound: Default::default(),
                };
                super::elaborate::specialized_class_scope_width(&tn, &self.module)
            }
            _ => None,
        }
    }

    /// `std::randomize(targets) with {items}` through the joint solver
    /// (`rand_csp_solve_scope`): plain integral scalars and 1-D arrays (at
    /// their current size) are its variables. NotApplicable when a target
    /// is anything else.
    pub(super) fn std_randomize_joint(
        &mut self,
        items: &[crate::ast::decl::ConstraintItem],
        targets: &[(String, Expression)],
    ) -> rand_csp::CspOutcome {
        let (scalars, arrays) = match self.std_randomize_vars(items, targets, false) {
            Ok(v) => v,
            Err(o) => return o,
        };
        let out = self.rand_csp_solve_scope(items, &scalars, &arrays);
        if std::env::var_os("XEZIM_RAND_DBG").is_some() {
            eprintln!(
                "[rand-dbg] std::randomize joint: targets {:?} -> {:?}",
                targets.iter().map(|t| &t.0).collect::<Vec<_>>(),
                out
            );
        }
        out
    }

    /// §18.5.8.1: `std::randomize(n, a) with {a.size() == n + 1; …}` solves
    /// the sizes of the dynamic-array targets whose `size()` a constraint
    /// reads first, jointly with the other targets, then the elements with
    /// the arrays at those sizes. None when no size is read or the joint
    /// solver does not model the call; otherwise whether it succeeded.
    pub(super) fn std_randomize_sized(
        &mut self,
        items: &[crate::ast::decl::ConstraintItem],
        targets: &[(String, Expression)],
    ) -> Option<bool> {
        let (scalars, arrays) = self.std_randomize_vars(items, targets, true).ok()?;
        let mut sized: HashSet<String> = arrays
            .iter()
            .filter(|a| {
                (self.has_dynamic_array(&a.1)
                    || self.sig_contains_key(&Self::name_with_suffix(&a.1, ".size")))
                    && Self::items_read_size(items, &a.0)
            })
            .map(|a| a.0.clone())
            .collect();
        if sized.is_empty() {
            return None;
        }
        let mut arrays = arrays;
        let mut scalars = scalars;
        for round in 0..6 {
            if round > 0 && !self.rand_scope_row_owners.is_empty() {
                // §7.4.5: rows created by the last round have sizes of
                // their own to solve.
                let (s2, a2) = self.std_randomize_vars(items, targets, true).ok()?;
                sized = a2
                    .iter()
                    .filter(|a| {
                        (self.has_dynamic_array(&a.1)
                            || self.sig_contains_key(&Self::name_with_suffix(&a.1, ".size")))
                            && Self::items_read_size(items, &a.0)
                    })
                    .map(|a| a.0.clone())
                    .collect();
                scalars = s2;
                arrays = a2;
            }
            let sizes = match self.csp_scope_sizes(items, &scalars, &arrays, &sized) {
                Ok(s) => s,
                // A relaxation of the problem has no solution.
                Err(rand_csp::CspOutcome::Unsat) => return Some(false),
                Err(_) => return None,
            };
            for (name, n) in sizes {
                if let Some(a) = arrays.iter().find(|a| a.0 == name) {
                    let key = a.1.clone();
                    match self.rand_scope_row_owners.get(&key).copied() {
                        // §7.4.5: its elements are rows; new dynamic rows
                        // start empty, their sizes solved next round.
                        Some(dyn_rows) => {
                            let old = self.get_queue_size(&key);
                            for i in n..old {
                                let row = format!("{key}[{i}]");
                                self.clear_dyn_row(&row);
                                self.sig_remove(&format!("{row}.size"));
                            }
                            if dyn_rows {
                                for i in old.min(n)..n {
                                    let row = format!("{key}[{i}]");
                                    class_metadata!(
                                        self.module.dynamic_arrays,
                                        insert(row.clone())
                                    );
                                    self.set_queue_size(&row, 0);
                                }
                            }
                            self.set_queue_size(&key, n);
                        }
                        None => self.resize_random_dyn_target(&key, n),
                    }
                }
            }
            if matches!(
                self.std_randomize_joint(items, targets),
                rand_csp::CspOutcome::Sat
            ) {
                return Some(true);
            }
        }
        None
    }

    /// Whether the dynamic `std::randomize` target stored at `key` (written
    /// `written`) has dynamic rows (`T d[][]`): rows already sized, or a
    /// constraint calling `size()` on a row, which only a dynamic array or
    /// queue has (§7.5.2, §7.10.2).
    pub(super) fn scope_dyn_rows(
        &self,
        key: &str,
        written: &str,
        items: &[crate::ast::decl::ConstraintItem],
    ) -> bool {
        let n = self.get_queue_size(key);
        if (0..n).any(|i| {
            let row = format!("{key}[{i}]");
            self.has_dynamic_array(&row)
                || self.sig_contains_key(&Self::name_with_suffix(&row, ".size"))
        }) {
            return true;
        }
        let mut hit = false;
        for it in items {
            Self::csp_item_walk(it, &mut |i| {
                let mut look = |e: &Expression| {
                    Self::walk_operands(e, &mut |x| {
                        if let ExprKind::Call(bx_call) = &x.kind
                            && bx_call.args.is_empty()
                            && let ExprKind::MemberAccess(bx_member_access9) = &bx_call.func.kind
                            && bx_member_access9.member.name == "size"
                            && let ExprKind::Index { expr: b, .. } = &bx_member_access9.expr.kind
                            && let ExprKind::Ident(h) = &b.kind
                            && h.path.len() == 1
                            && h.path[0].selects.is_empty()
                            && h.path[0].name.name == written
                        {let (_func, _args) = (&bx_call.func, &bx_call.args); let (_expr, _member) = (&bx_member_access9.expr, &bx_member_access9.member);
                            hit = true;
                        }
                    })
                };
                match i {
                    crate::ast::decl::ConstraintItem::Expr(e) => look(e),
                    crate::ast::decl::ConstraintItem::Inside { expr, .. } => look(expr),
                    crate::ast::decl::ConstraintItem::Implication { condition, .. }
                    | crate::ast::decl::ConstraintItem::IfElse { condition, .. } => look(condition),
                    _ => {}
                }
            });
        }
        hit
    }

    /// Whether some item reads `name.size()`.
    pub(super) fn items_read_size(items: &[crate::ast::decl::ConstraintItem], name: &str) -> bool {
        let wrapper = [crate::ast::decl::ClassConstraint {
            is_static: false,
            is_extern: false,
            has_body: true,
            name: crate::ast::Identifier {
                name: "__inline__".to_string(),
                span: crate::ast::Span::dummy(),
            },
            items: items.to_vec(),
            span: crate::ast::Span::dummy(),
        }];
        // A row (`d[1]`) is named by an index on its base (§7.4.5).
        let nd_base = name
            .strip_suffix(']')
            .and_then(|r| r.rsplit_once('['))
            .filter(|(_, i)| i.parse::<i64>().is_ok())
            .map(|(b, _)| (b.to_string(), Vec::new()));
        let c = RandColl {
            prop: name.to_string(),
            scoped: name.to_string(),
            kind: CollKind::Dyn,
            width: 1,
            lo: 0,
            hi: 0,
            nested: false,
            is_object_elem: false,
            nd_base,
            row_tail: None,
            member: None,
        };
        Self::csp_size_solved(&c, &wrapper)
    }

    /// The joint solver's variables for `std::randomize(targets)`: plain
    /// integral scalars and 1-D arrays at their current size. An empty
    /// array is listed only with `empty` (the size phase sizes it).
    #[allow(clippy::type_complexity)]
    pub(super) fn std_randomize_vars(
        &mut self,
        items: &[crate::ast::decl::ConstraintItem],
        targets: &[(String, Expression)],
        empty: bool,
    ) -> Result<
        (
            Vec<(String, Expression, u32, bool, Option<Vec<u64>>)>,
            Vec<(String, String, Vec<i64>, u32, bool, Option<Vec<u64>>)>,
        ),
        rand_csp::CspOutcome,
    > {
        let mut scalars = Vec::new();
        let mut arrays = Vec::new();
        self.rand_scope_nd.clear();
        self.rand_scope_row_owners.clear();
        self.rand_scope_nd_dyn.clear();
        for (name, lv) in targets {
            let enum_vals = |me: &Self, n: &str| {
                me.declared_enum_members(n)
                    .filter(|m| !m.is_empty())
                    .map(|m| m.iter().map(|x| x.1).collect::<Vec<u64>>())
            };
            // §18.12 / §18.4 (#519): a multi-dimensional unpacked array
            // joins as one solver array per row (all but the last dimension
            // indexed), its bounds kept for the `foreach` levels above.
            if let ExprKind::Ident(h) = &lv.kind
                && h.root.is_none()
                && h.path.iter().all(|s| s.selects.is_empty())
            {
                let nm = self.resolve_hier_name(h).into_owned();
                let nm = self.instance_assoc_member(&nm).unwrap_or(nm);
                let shape = self.array_any_nd_opt(&nm);
                if let Some((dims, w)) = shape
                    && dims.len() >= 2
                {
                    let w = w.max(1);
                    let written = if h.path.len() == 1 && h.path[0].name.name != nm {
                        h.path[0].name.name.clone()
                    } else {
                        nm.clone()
                    };
                    let signed = match self.module.var_decl_types.get(&nm) {
                        Some(dt) => super::elaborate::is_type_signed_resolved(
                            dt,
                            &self.module.typedef_types,
                        ),
                        None => self.signed_signals.contains(&nm),
                    };
                    let ev = enum_vals(self, &nm);
                    // §7.4.5: a dynamic outer dimension (`T a[][N]`) has its
                    // current size, not the 64-slot buffer; while sizes are
                    // solved it is also a size-only array of its own.
                    let mut dims = dims;
                    let dyn_outer = self.has_dynamic_array(&nm)
                        || self.sig_contains_key(&Self::name_with_suffix(&nm, ".size"));
                    if dyn_outer {
                        let n = self.get_queue_size(&nm) as i64;
                        dims[0] = (0, n - 1);
                        self.rand_scope_row_owners.insert(nm.clone(), false);
                        self.rand_scope_nd_dyn.insert(written.clone(), 1);
                        if empty {
                            arrays.push((
                                written.clone(),
                                nm.clone(),
                                Vec::new(),
                                w,
                                signed,
                                ev.clone(),
                            ));
                        }
                    }
                    let (ll, lr) = dims[dims.len() - 1];
                    let idx: Vec<i64> = (ll.min(lr)..=ll.max(lr)).collect();
                    let mut prefixes: Vec<String> = vec![String::new()];
                    for (d, &(l, r)) in dims[..dims.len() - 1].iter().enumerate() {
                        let span: Vec<i64> = if d == 0 && dyn_outer {
                            (0..=r).collect()
                        } else {
                            (l.min(r)..=l.max(r)).collect()
                        };
                        let mut next = Vec::new();
                        for p in &prefixes {
                            for &i in &span {
                                next.push(format!("{p}[{i}]"));
                            }
                        }
                        prefixes = next;
                    }
                    self.rand_scope_nd.insert(written.clone(), dims.clone());
                    for p in prefixes {
                        arrays.push((
                            format!("{written}{p}"),
                            format!("{nm}{p}"),
                            idx.clone(),
                            w,
                            signed,
                            ev.clone(),
                        ));
                    }
                    continue;
                }
            }
            if let Some(nm) = self.array_operand_name(lv) {
                if self.has_array_2d_or_nd(&nm) {
                    return Err(rand_csp::CspOutcome::NotApplicable);
                }
                let dynamic = self.has_dynamic_array(&nm)
                    || self.sig_contains_key(&Self::name_with_suffix(&nm, ".size"));
                // §7.4.5: dynamic rows (`T d[][]`), each with its own size.
                if dynamic {
                    let written = match &lv.kind {
                        ExprKind::Ident(h)
                            if h.root.is_none()
                                && h.path.len() == 1
                                && h.path[0].selects.is_empty()
                                && h.path[0].name.name != nm =>
                        {
                            h.path[0].name.name.clone()
                        }
                        _ => nm.clone(),
                    };
                    if self.scope_dyn_rows(&nm, &written, items) {
                        let w = self.array_bounds_opt(&nm)
                            .map(|t| t.2)
                            .unwrap_or(32)
                            .max(1);
                        let signed = self.signed_signals.contains(&nm)
                            || self.module.var_decl_types.get(&nm).is_some_and(|dt| {
                                super::elaborate::is_type_signed_resolved(
                                    dt,
                                    &self.module.typedef_types,
                                )
                            });
                        let ev = enum_vals(self, &nm);
                        let n = self.get_queue_size(&nm) as i64;
                        let sizes: Vec<i64> = (0..n)
                            .map(|i| self.get_queue_size(&format!("{nm}[{i}]")) as i64)
                            .collect();
                        let m = sizes.iter().copied().max().unwrap_or(0);
                        self.rand_scope_nd
                            .insert(written.clone(), vec![(0, n - 1), (0, m - 1)]);
                        self.rand_scope_row_owners.insert(nm.clone(), true);
                        self.rand_scope_nd_dyn.insert(written.clone(), 2);
                        if empty {
                            arrays.push((
                                written.clone(),
                                nm.clone(),
                                Vec::new(),
                                w,
                                signed,
                                ev.clone(),
                            ));
                        }
                        for (i, &mi) in sizes.iter().enumerate() {
                            if mi == 0 && !empty {
                                continue;
                            }
                            arrays.push((
                                format!("{written}[{i}]"),
                                format!("{nm}[{i}]"),
                                (0..mi).collect(),
                                w,
                                signed,
                                ev.clone(),
                            ));
                        }
                        continue;
                    }
                }
                let idx: Vec<i64> = if dynamic {
                    (0..self.get_queue_size(&nm) as i64).collect()
                } else if let Some((lo, hi, _)) = self.array_bounds_opt(&nm) {
                    (lo.min(hi)..=lo.max(hi)).collect()
                } else {
                    return Err(rand_csp::CspOutcome::NotApplicable);
                };
                // §18.12: a dynamic array or queue local to an automatic
                // task is stored under a per-call key (`declare_local_dyn`);
                // the constraints name it as written, so the solver knows it
                // by that name and reads and writes its elements by the key.
                let written = match &lv.kind {
                    ExprKind::Ident(h)
                        if h.root.is_none()
                            && h.path.len() == 1
                            && h.path[0].selects.is_empty()
                            && h.path[0].name.name != nm =>
                    {
                        h.path[0].name.name.clone()
                    }
                    _ => nm.clone(),
                };
                let Some(first) = idx.first() else {
                    // An empty array has no element variables.
                    if empty && dynamic {
                        let w = self.array_bounds_opt(&nm)
                            .map(|t| t.2 as u32)
                            .unwrap_or(32);
                        let ev = enum_vals(self, &nm);
                        arrays.push((written, nm, idx, w.max(1), false, ev));
                    }
                    continue;
                };
                let Some(v0) = self.get_signal_value_by_name(&format!("{}[{}]", nm, first)) else {
                    return Err(rand_csp::CspOutcome::NotApplicable);
                };
                if v0.is_real {
                    return Err(rand_csp::CspOutcome::NotApplicable);
                }
                let w = self.array_bounds_opt(&nm)
                    .map(|t| t.2 as u32)
                    .unwrap_or(v0.width);
                // The declared element type decides the signedness: an
                // element value written by the per-item repair above may
                // carry a literal's (`bc[i] == 1` left a `bit` element
                // signed, and the solve then had no value 1 for it).
                let signed = match self.module.var_decl_types.get(&nm) {
                    Some(dt) => {
                        super::elaborate::is_type_signed_resolved(dt, &self.module.typedef_types)
                    }
                    None => v0.is_signed || self.signed_signals.contains(&nm),
                };
                let ev = enum_vals(self, &nm);
                arrays.push((written, nm, idx, w.max(1), signed, ev));
                continue;
            }
            if let Some((parent, _)) = name.rsplit_once('.') {
                // A field of a packed struct that is itself a target: a view
                // of that variable, not a variable of its own.  Compare the
                // IMMEDIATE parent: a static subroutine local's resolved name
                // is dotted the same way (`<fn>.<var>`), and matching only the
                // FIRST segment never matched `<fn>.<var>`'s parent, so every
                // static local was mistaken for a field view and dropped the
                // whole call out of the joint solver.
                if targets.iter().any(|(n, _)| n == parent) {
                    continue;
                }
            }
            if !matches!(lv.kind, ExprKind::Ident(_)) {
                // `obj.f` / `s.g.h` — a field access this solve does not model.
                // A plain identifier is only *scope*-qualified (`<fn>.<var>`),
                // which is a real variable of the call and joins below.
                return Err(rand_csp::CspOutcome::NotApplicable);
            }
            let cur = self.eval_expr(lv);
            if cur.is_real {
                return Err(rand_csp::CspOutcome::NotApplicable);
            }
            // The name the constraints write this variable by.  A static
            // subroutine local resolves to `<fn>.<var>`, but the `with {…}`
            // block names it `<var>`; the solve matches operands by the name
            // as written (`csp_solve_path`) and reads and writes through `lv`
            // (`csp.scope`), so it registers under the written name — exactly
            // as the array path above does.
            let written = match &lv.kind {
                ExprKind::Ident(h)
                    if h.root.is_none()
                        && h.path.len() == 1
                        && h.path[0].selects.is_empty()
                        && h.path[0].name.name != *name =>
                {
                    h.path[0].name.name.clone()
                }
                _ => name.clone(),
            };
            // A local wider than 64 bits joins as segments (`csp_scope`).
            let ev = enum_vals(self, name);
            scalars.push((written, lv.clone(), cur.width.max(1), cur.is_signed, ev));
        }
        Ok((scalars, arrays))
    }

    /// The root variable a `std::randomize` target names: `v`, `s.f`,
    /// `a[i]` all name `v`/`s`/`a`.
    pub(super) fn randomize_target_root(e: &Expression) -> Option<String> {
        match &e.kind {
            ExprKind::Ident(h) => h.path.first().map(|s| s.name.name.clone()),
            ExprKind::Paren(x) => { Self::randomize_target_root(x) },
            ExprKind::MemberAccess(bx_member_access10) => { let x = &bx_member_access10.expr; Self::randomize_target_root(x) },
            ExprKind::Index { expr: x, .. } => { Self::randomize_target_root(x) },
            ExprKind::RangeSelect(bx_range_select7) => { let x = &bx_range_select7.expr; Self::randomize_target_root(x) },
            _ => None,
        }
    }

    pub(super) fn expr_leaf_name(e: &Expression) -> Option<String> {
        match &e.kind {
            ExprKind::Ident(h) => h.path.last().map(|s| s.name.name.clone()),
            ExprKind::Paren(inner) => Self::expr_leaf_name(inner),
            _ => None,
        }
    }

    /// A signed integer literal, possibly under unary minus/plus or parens —
    /// the shapes whose ===/!== widening sign-extends by consensus.
    /// A negative (or explicit-plus) literal written as `-16` / `+3` — the
    /// unary-minus form §11.4.5/§11.4.6's commercial consensus sign-extends
    /// against a wider operand regardless of the expression's signedness.
    pub(super) fn expr_is_negative_literal(e: &Expression) -> bool {
        match &e.kind {
            ExprKind::Unary { op, operand } => {
                matches!(
                    op,
                    crate::ast::expr::UnaryOp::Minus | crate::ast::expr::UnaryOp::Plus
                ) && matches!(
                    &operand.kind,
                    ExprKind::Number(__n)
                        if matches!(&**__n, crate::ast::expr::NumberLiteral::Integer { .. })
                )
            }
            ExprKind::Paren(inner) => Self::expr_is_negative_literal(inner),
            _ => false,
        }
    }

    /// A streaming concatenation, looking through parentheses.
    pub(super) fn expr_is_stream(e: &Expression) -> bool {
        match &e.kind {
            ExprKind::StreamOp(_bx_stream_op) => { true },
            ExprKind::Paren(inner) => Self::expr_is_stream(inner),
            _ => false,
        }
    }

    pub fn eval_expr(&mut self, expr: &Expression) -> Value {
        self.eval_expr_ctx(expr, 0)
    }

    /// Outlined from `eval_expr_ctx` (see `exec_stmt_blocking_assign`): keeps
    /// the dispatcher's stack frame small.
    #[inline(never)]
    pub(super) fn eval_expr_system_call(
        &mut self,
        expr: &Expression,
        ctx_width: u32,
        name: &String,
        args: &Vec<Expression>,
    ) -> Value {
        let mut sys_result = self.eval_expr_system_call_body(expr, ctx_width, name, args);
        // §20/§21: an `int`/`integer`-valued function returns a SIGNED
        // value (`$countones(x) - 8 < 0`, `$fgetc(fd) < 0` on EOF, and the
        // §20.6.2/§20.7 queries `$bits(a) - 200`, `$unpacked_dimensions(a)
        // - 3`). The arms build unsigned words, and several of them return
        // early; stamp the sign here, once, from the shared result-type
        // table, so every arm is covered.
        if let Some((32, true)) = super::bytecode::system_function_result(name) {
            if sys_result.width == 32 && !sys_result.is_real {
                sys_result.is_signed = true;
            }
        }
        sys_result
    }

    /// §20.6.2: `$bits` of a class-member queue or dynamic array — bare in
    /// a method of its class, or reached through a handle (`h.q`) — is its
    /// element bits times its CURRENT size, 0 when empty. The bare form
    /// returned one element's width and the dotted form sized a module
    /// variable of the same leaf name. None for anything else (string
    /// elements included).
    fn member_dyn_coll_bits(&mut self, arg: &Expression) -> Option<u64> {
        let (handle, field, key) = match &arg.kind {
            ExprKind::Ident(h)
                if h.root.is_none() && h.path.len() == 1 && h.path[0].selects.is_empty() =>
            {
                let n = h.path[0].name.name.as_str();
                if self.local_stack.last().is_some_and(|l| l.contains_key(n)) {
                    return None;
                }
                let handle = self.this_stack.last().copied().flatten()?;
                let key = self.instance_assoc_member(n)?;
                (handle, n.to_string(), key)
            }
            ExprKind::Ident(_) => {
                let (handle, field) = self.expr_handle_prop_any(arg)?;
                let key = Self::handle_member_key(handle, &field);
                (handle, field, key)
             },
            ExprKind::MemberAccess(_bx_member_access11) => {
                let (handle, field) = self.expr_handle_prop_any(arg)?;
                let key = Self::handle_member_key(handle, &field);
                (handle, field, key)
             }
            _ => return None,
        };
        let mut cur = self
            .heap
            .get(handle)
            .and_then(|o| o.as_ref())
            .map(|i| i.class_name.to_string());
        for _ in 0..64 {
            let cd = self.module.classes.get(cur.as_deref()?)?;
            if cd.string_properties.contains(&field) || cd.static_properties.contains(&field) {
                return None;
            }
            if let Some(&(ew, _)) = cd.queue_properties.get(&field) {
                // The object's specialization types a type-parameter element.
                let ew = self.coll_elem_width(&key).unwrap_or(ew);
                return Some(self.get_queue_size(&key) * ew as u64);
            }
            if cd.properties.contains_key(&field) {
                return None;
            }
            cur = cd.extends.clone();
        }
        None
    }

    /// Whether `base` names a dynamic array, queue or associative array,
    /// whose rows' shape the declared dimensions do not give (§7.5, §7.8).
    fn query_base_is_collection(&mut self, base: &Expression) -> bool {
        if self.assoc_operand_name(base).is_some() {
            return true;
        }
        self.array_operand_name(base).is_some_and(|n| {
            self.has_dynamic_array(&n) || self.has_queue_var(&n)
        })
    }

    pub(super) fn eval_expr_system_call_body(
        &mut self,
        expr: &Expression,
        ctx_width: u32,
        name: &String,
        args: &Vec<Expression>,
    ) -> Value {
        if matches!(
            name.as_str(),
            "$bits"
                | "$size"
                | "$left"
                | "$right"
                | "$low"
                | "$high"
                | "$increment"
                | "$dimensions"
                | "$unpacked_dimensions"
        ) && let Some(first) = args.first()
        {
            let mut operand = first;
            while let ExprKind::Paren(inner) = &operand.kind {
                operand = inner;
            }
            // #1108: an array member of an instance-array element.
            if let Some(folded) = self.inst_array_member_canon(operand) {
                let mut args = args.clone();
                args[0] = folded;
                return self.eval_expr_system_call_body(expr, ctx_width, name, &args);
            }
            if let Some(store) = self.query_hier_storage(operand) {
                let mut args = args.clone();
                args[0] = Self::flat_name_ident(store, operand.span);
                return self.eval_expr_system_call_body(expr, ctx_width, name, &args);
            }
            // §20.7, §13.4.1: `$size` of a call returning an unpacked array
            // counts the elements it returns, the call running once.
            if name == "$size"
                && args.len() == 1
                && matches!(operand.kind, ExprKind::Call(_))
                && let Some(src) = self.ret_collection_operand(operand)
            {
                let n = match src {
                    Some(s) if self.is_associative_array(&s) => {
                        self.assoc_top_level_keys(&s).len() as u64
                    }
                    Some(s) => self.get_queue_size(&s),
                    None => 0,
                };
                return Value::from_u64(n, 32);
            }
            if let ExprKind::Conditional {
                then_expr,
                else_expr,
                ..
            } = &operand.kind
                && self.is_unpacked_aggregate_operand(then_expr)
                && self.is_unpacked_aggregate_operand(else_expr)
            {
                let mut args = args.clone();
                // §20.7 queries the current value of a dynamic dimension;
                // fixed dimensions and §20.6.2 $bits are type-only probes.
                args[0] = if matches!(name.as_str(), "$size" | "$left" | "$right" | "$low" | "$high" | "$increment") && self.aggregate_query_needs_value(operand) {
                    self.selected_aggregate_rhs(None, operand).unwrap_or_else(|| (**then_expr).clone())
                } else { (**then_expr).clone() };
                return self.eval_expr_system_call_body(expr, ctx_width, name, &args);
            }
        }
        match name.as_str() {
            COV_COND_FN => return self.cov_cond(args),
            // §40.3.2 coverage queries and control (expression position).
            "$coverage_control" => return self.cov_control(args),
            "$coverage_get" => return self.cov_query(args, false),
            "$coverage_get_max" => return self.cov_query(args, true),
            "$coverage_merge" => return self.cov_load(name, args),
            "$load_coverage_db" => return self.cov_load(name, args),
            // Void tasks reached in expression position: evaluate for side
            // effects and yield zero.
            "$set_coverage_db_name" => {
                self.cov_set_db_name(args);
                return Value::zero(32);
            }
            "$coverage_save" => {
                return self.cov_save(args);
            }
            // §9.4.5: retrieve a pre-evaluated intra-assignment RHS
            // (stashed by the suspend path; see make_intra_saved_expr).
            INTRA_SAVED_MARKER => {
                let idx = args
                    .first()
                    .map(|a| self.eval_expr(a).to_u64().unwrap_or(0))
                    .unwrap_or(0);
                self.intra_saved
                    .remove(&idx)
                    .unwrap_or_else(|| Value::zero(32))
            }
            INTRA_KEPT_MARKER => {
                let idx = args
                    .first()
                    .map(|a| self.eval_expr(a).to_u64().unwrap_or(0))
                    .unwrap_or(0);
                self.intra_saved
                    .get(&idx)
                    .cloned()
                    .unwrap_or_else(|| Value::zero(32))
            }
            VIF_VALUE_MARKER => {
                let token = args.first().map_or(0, |a| self.vif_handle_value(a));
                Value::from_u64(token, 32)
            }
            // `@prop` on a non-event class property: true once the property
            // differs from the value captured when the wait was armed.
            VC_CHANGED_MARKER => {
                let idx = args
                    .first()
                    .map(|a| self.eval_expr(a).to_u64().unwrap_or(0))
                    .unwrap_or(0);
                let cur = args
                    .get(1)
                    .map(|a| self.event_sample_value(a))
                    .unwrap_or_else(|| Value::zero(1));
                let changed = self.vc_saved.get(&idx).is_none_or(|(_, prev)| *prev != cur);
                Value::from_u64(changed as u64, 1)
            }
            // `@(posedge prop)` / `@(negedge prop)` on a non-signal operand:
            // true once the operand made the requested transition away from
            // the value captured when the wait was armed. Bit 0 is the edge
            // operand (§9.4.2 an edge on a multi-bit value is the LSB), and
            // an unknown bit counts as 0 for posedge / as 1 for negedge so the
            // LRM's x→1 / 1→x / x→0 / 1→z transitions still fire.
            VC_EDGE_MARKER => {
                let idx = args
                    .first()
                    .map(|a| self.eval_expr(a).to_u64().unwrap_or(0))
                    .unwrap_or(0);
                // Latch by removal: a fired wait must stay true when the
                // resumed `wait` re-evaluates this condition before the body
                // runs. `vc_release` clears the entry (already gone).
                let Some((owner, prev)) = self.vc_saved.get(&idx).cloned() else {
                    return Value::from_u64(1, 1);
                };
                let cur = args
                    .get(1)
                    .map(|a| self.event_sample_value(a))
                    .unwrap_or_else(|| Value::zero(1));
                let kind = args
                    .get(2)
                    .map(|a| self.eval_expr(a).to_u64().unwrap_or(3))
                    .unwrap_or(3);
                // §9.4.2: an edge is detected on the LSB only. LSB state: 0,
                // 1, or 2 for x/z; Table 9-2: posedge is 0→x/z/1 and x/z→1,
                // negedge is 1→x/z/0 and x/z→0.
                let state = |v: &Value| -> u8 {
                    let b = v.bit_select(0);
                    if b.has_xz() {
                        2
                    } else {
                        b.to_u64().unwrap_or(0) as u8 & 1
                    }
                };
                let (p, c) = (state(&prev), state(&cur));
                let posedge = (p == 0 && c != 0) || (p == 2 && c == 1);
                let negedge = (p == 1 && c != 1) || (p == 2 && c == 0);
                let mut hit = match kind {
                    0 => prev != cur,
                    1 => posedge,
                    2 => negedge,
                    _ => posedge || negedge,
                };
                // `iff`: an edge while the guard is false is consumed without
                // triggering (§9.4.2), so it re-baselines instead of latching.
                if hit && let Some(guard) = args.get(3) {
                    hit = self.eval_expr(guard).is_true();
                }
                if hit {
                    self.vc_saved.remove(&idx);
                    Value::from_u64(1, 1)
                } else {
                    // Re-baseline: the operand may move through several values
                    // between two re-evaluations, and the edge is relative to
                    // the value LAST SEEN, not to the arming value.
                    self.vc_saved.insert(idx, (owner, cur));
                    Value::from_u64(0, 1)
                }
            }
            // §9.4.5 marker reached from a context that cannot suspend
            // (always-block settle, function body, bytecode fallback):
            // degrade to the RHS value with the delay ignored.
            crate::intra_delay::INTRA_DELAY_MARKER => args
                .get(1)
                .map(|a| self.eval_expr(a))
                .unwrap_or_else(|| Value::zero(32)),
            // LRM §16.9.3 `$past(<sig>[, N])` — value of `<sig>` from
            // N clock cycles ago (default N=1). Only meaningful
            // inside an SVA clocked body; falls back to current
            // value when no active site (compile-time use).
            "$past" => {
                let n = args
                    .get(1)
                    .filter(|a| !matches!(a.kind, ExprKind::Null | ExprKind::Empty))
                    .map(|a| self.eval_expr(a).to_u64().unwrap_or(1) as usize)
                    .unwrap_or(1);
                if let Some((_, past)) = self.sampled_fn_via_watch(expr, args, n) {
                    return match past {
                        Some(p) => p,
                        None => self.past_default(args.first()),
                    };
                }
                // Inside a concurrent assertion the site's per-cycle ring is the
                // history (index N = N clock ticks ago, sampled values).
                if let Some(site_idx) = self.active_sva_site {
                    let sig_name = match args.first().map(|a| &a.kind) {
                        Some(ExprKind::Ident(h)) => self.resolve_hier_name(h).into_owned(),
                        _ => String::new(),
                    };
                    let n_cycles = args
                        .get(1)
                        .filter(|a| !matches!(a.kind, ExprKind::Null))
                        .map(|a| self.eval_expr(a).to_u64().unwrap_or(1) as usize)
                        .unwrap_or(1);
                    if let Some(ring) = self
                        .sva_sites
                        .get(site_idx)
                        .and_then(|s| s.past_snapshots.get(sig_name.as_str()))
                    {
                        if let Some(v) = ring.get(n_cycles) {
                            return v.clone();
                        }
                        // §16.9.3: no such tick yet (before the first clock):
                        // the expression's default value, not its current one.
                        return self.past_default(args.first());
                    }
                }
                // §16.9.3 explicit clocking (4th arg) or default
                // clocking in a procedural context.
                {
                    let n = args
                        .get(1)
                        .filter(|a| !matches!(a.kind, ExprKind::Null))
                        .map(|a| self.eval_expr(a).to_u64().unwrap_or(1) as usize)
                        .unwrap_or(1);
                    if let Some((_, past_opt)) = self.sampled_fn_via_watch(expr, args, n) {
                        if let Some(p) = past_opt {
                            return p;
                        }
                        // Not enough history yet: LRM default-value = the
                        // operand type's default (x for 4-state), at the
                        // OPERAND's width and with its sign.
                        return self.past_default(args.first());
                    }
                }
                let sig_name = match args.first().map(|a| &a.kind) {
                    Some(ExprKind::Ident(h)) => self.resolve_hier_name(h),
                    _ => std::borrow::Cow::Owned(String::new()),
                };
                let n_cycles = args
                    .get(1)
                    .map(|a| self.eval_expr(a).to_u64().unwrap_or(1) as usize)
                    .unwrap_or(1);
                // `refresh_sva_past_snapshots` pushes the CURRENT
                // value to ring[0] before body eval, so the value
                // from N cycles ago lives at ring[N] (with
                // ring[0] = current, ring[1] = 1 cycle ago, …).
                let idx = n_cycles;
                if let Some(site_idx) = self.active_sva_site {
                    if let Some(ring) = self
                        .sva_sites
                        .get(site_idx)
                        .and_then(|s| s.past_snapshots.get(&*sig_name))
                    {
                        if let Some(v) = ring.get(idx) {
                            return v.clone();
                        }
                    }
                }
                self.get_signal_value_by_name(&sig_name)
                    .unwrap_or_else(|| Value::zero(32))
            }
            // LRM §16.9.3 sampled-value edge functions, all
            // expressed in terms of `$past`: `$rose(x)` = was 0,
            // is 1 now; `$fell(x)` = was 1, is 0 now;
            // `$stable(x)` = value unchanged from previous cycle;
            // `$changed(x)` = value differs from previous cycle.
            "$rose" | "$fell" | "$stable" | "$changed" => {
                // §16.9.3 explicit clocking argument (or default
                // clocking, procedural context): sample via the
                // clock-edge watch history.
                if let Some((cur, prev_opt)) = self.sampled_fn_via_watch(expr, args, 1) {
                    let result = Self::sampled_change_fn(&name, &cur, prev_opt.as_ref());
                    return if result {
                        Value::ones(1)
                    } else {
                        Value::zero(1)
                    };
                }
                let sig_name = match args.first().map(|a| &a.kind) {
                    Some(ExprKind::Ident(h)) => self.resolve_hier_name(h),
                    _ => std::borrow::Cow::Owned(String::new()),
                };
                let cur = self
                    .get_signal_value_by_name(&sig_name)
                    .unwrap_or_else(|| Value::zero(32));
                let prev_opt = self.active_sva_site.and_then(|si| {
                    self.sva_sites
                        .get(si)
                        .and_then(|s| s.past_snapshots.get(&*sig_name))
                        .and_then(|r| r.get(1).cloned())
                });
                if Self::sampled_change_fn(&name, &cur, prev_opt.as_ref()) {
                    Value::ones(1)
                } else {
                    Value::zero(1)
                }
            }
            // String-returning formatting functions. `$sformatf`/`$psprintf`
            // take a format string followed by values and return the formatted result
            // (IEEE 1800-2023 §21.3.3).
            "$sformatf" | "$psprintf" => {
                let s = self.format_args(args, "$display");
                Value::from_string(&s)
            }
            // VHDL REAL'IMAGE in GHDL's format, for designs lowered from
            // VHDL by xezim-core (IEEE 1076-2008 §16.2.2).
            "$__vh_real_image" if xezim_core::vhdl::enabled() => {
                let r = args.first().map(|a| self.eval_expr(a).to_f64()).unwrap_or(0.0);
                Value::from_string(&xezim_core::vhdl::real_image(r))
            }
            // The operating-system services of VHDL's STD.ENV (IEEE
            // 1076-2019 §16.5) for designs lowered from VHDL: GETENV, the
            // time, the file system (xezim_core::vhdl::os_call).
            "$__vh_os" if xezim_core::vhdl::enabled() => {
                let op = args.first().map(|a| self.eval_expr(a).to_sv_string()).unwrap_or_default();
                let arg = args.get(1).map(|a| self.eval_expr(a).to_sv_string()).unwrap_or_default();
                Value::from_string(&xezim_core::vhdl::os_call(&op, &arg))
            }
            // A REAL with DIGITS decimals (TEXTIO WRITE, IEEE 1076-2008
            // §16.4).
            "$__vh_real_fixed" if xezim_core::vhdl::enabled() => {
                let r = args.first().map(|a| self.eval_expr(a).to_f64()).unwrap_or(0.0);
                let d = args
                    .get(1)
                    .and_then(|a| self.eval_expr(a).to_u64())
                    .unwrap_or(0) as usize;
                Value::from_string(&format!("{:.*}", d, r))
            }
            "$cast" => {
                // `$cast(dest, src)` as a function: succeeds (returns 1 and
                // assigns) iff src's object is assignment-compatible with
                // dest's declared class type. Returning 1 unconditionally
                // broke `if (!$cast(target, item))` dynamic type discrimination,
                // misrouting items to invalid branches.
                if args.len() >= 2 {
                    let v = self.eval_expr(&args[1]);
                    let ok = self.cast_type_ok(&args[0], Some(&args[1]), &v);
                    if !ok && std::env::var("XEZIM_CAST_DBG").is_ok() {
                        let h = v.to_u64().unwrap_or(0) as usize;
                        let src_cls = self
                            .heap
                            .get(h)
                            .and_then(|o| o.as_ref())
                            .map(|i| i.class_name.to_string())
                            .unwrap_or_else(|| "<not-an-object>".into());
                        let dest_cls = match &args[0].kind {
                            ExprKind::Ident(hh) if hh.path.len() == 1 => {
                                self.class_of_var(&hh.path[0].name.name)
                            }
                            _ => None,
                        };
                        let (ovl, glob, depth) = match &args[0].kind {
                            ExprKind::Ident(hh) if hh.path.len() == 1 => (
                                self.local_class_type_of(&hh.path[0].name.name),
                                self.var_class_types.get(&hh.path[0].name.name).cloned(),
                                self.local_type_stack.len(),
                            ),
                            _ => (None, None, 0),
                        };
                        eprintln!(
                            "[CAST] t={} FAIL src='{}' dest={:?} overlay={:?} global={:?} depth={}",
                            self.time, src_cls, dest_cls, ovl, glob, depth
                        );
                        eprintln!(
                            "[CAST]   method_local_base={:?} frames={:?}",
                            self.method_local_base,
                            self.local_type_stack
                                .iter()
                                .map(|(c, _)| c.iter().collect::<Vec<_>>())
                                .collect::<Vec<_>>()
                        );
                    }
                    if ok {
                        self.assign_value(&args[0], &v);
                        Value::from_u64(1, 32)
                    } else {
                        Value::zero(32)
                    }
                } else {
                    Value::zero(32)
                }
            }
            // §6.24.1 literal size cast `N'(x)` — lowered by the parser.
            "$__xz_size_cast" => {
                // §6.24.3: an unpacked operand packs its elements.
                if let Some(v) = self.cast_of_unpacked_operand(expr, ctx_width, name, args) {
                    return v;
                }
                let n = args
                    .first()
                    .map(|a| self.eval_expr(a).to_u64().unwrap_or(32))
                    .unwrap_or(32) as u32;
                if let Some(a) = args.get(1) {
                    // §6.24.1: the cast size is the operand's evaluation
                    // CONTEXT, as if assigned to a variable of that width —
                    // `5'(3'd7 + 3'd6)` computes the sum at 5 bits (13),
                    // not at the operands' self-determined 3 bits (5).
                    let v = self.eval_expr_ctx(a, n.max(1)).resize(n.max(1));
                    return v;
                }
                Value::zero(n.max(1))
            }
            "$clog2" => {
                let log = args
                    .first()
                    .map_or(0, |a| self.eval_expr(a).clog2_unsigned());
                let mut result = Value::from_u64(u64::from(log), 32);
                result.is_signed = true;
                result
            }
            "$bits" => {
                if let Some(arg) = args.first() {
                    // §10.9: a typed pattern sizes as its type, `$bits(T)`.
                    let named;
                    let arg = match &arg.kind {
                        ExprKind::TypedPattern { ty, .. } => match type_name_expr(ty) {
                            Some(e) => {
                                named = e;
                                &named
                            }
                            None => arg,
                        },
                        _ => arg,
                    };
                    // §5.9: the empty string literal `""` is equivalent to
                    // `"\0"` — one character, 8 bits (its VALUE stays a
                    // width-0 zero elsewhere; only the size query sees the
                    // implicit NUL).
                    if matches!(&arg.kind, ExprKind::StringLiteral(s) if s.is_empty()) {
                        return Value::from_u64(8, 32);
                    }
                    if let ExprKind::Ident(h) = &arg.kind
                        && h.root.is_none() && h.path.len() == 1 && h.path[0].selects.is_empty()
                        && let Some(bound) = self.resolve_type_param_binding(&h.path[0].name.name)
                        && let Some(width) = self.concrete_type_width(&bound)
                    {
                        return Value::from_u64(width as u64, 32);
                    }
                    // §20.6.2, §11.4.14.1: a class type or class handle is
                    // sized by the data members of its object, an associative
                    // array or a collection of collections by its current
                    // elements.
                    if let Some(bits) =
                        self.special_bits_operand(arg, std::ptr::eq(arg, &args[0]))
                    {
                        return Value::from_u64(bits, 32);
                    }
                    // §20.6.2: `$bits(logic [7:0])` — a TYPE operand.
                    if let ExprKind::TypeLiteral(dt) = &arg.kind {
                        if let Some(w) = self.bound_type_param_width(dt) {
                            return Value::from_u64(w as u64, 32);
                        }
                        if let Some(w) = self.bound_agg_width(dt) {
                            return Value::from_u64(w as u64, 32);
                        }
                        // Inside a parameterized class method the type may
                        // be sized by a CLASS value parameter
                        // (`$bits(logic [W-1:0])`), which is absent from
                        // the module parameter map — the width collapsed
                        // to 1. Overlay the active specialization, and
                        // resolve a bare TYPE-PARAMETER name through its
                        // declared default AST (`parameter type T = logic
                        // [W-1:0]`), which likewise sizes from W.
                        let resolved_dt = self.class_type_param_default(dt);
                        let target = resolved_dt.as_ref().unwrap_or(dt);
                        if let DataType::TypeReference { name, .. } = target
                            && name.has_scope()
                            && let Some(w) = super::elaborate::specialized_class_scope_width(
                                name,
                                &self.module,
                            )
                        {
                            return Value::from_u64(w as u64, 32);
                        }
                        let spec = self.class_type_env(target);
                        let params = self.spec_param_env(&spec);
                        let w = super::elaborate::resolve_type_width_with_typedef_dims(
                            target,
                            Some(&params),
                            Some(&self.module.typedefs),
                            &self.module.typedef_types,
                            &self.module.typedef_unpacked_dims,
                        )
                        .max(1);
                        return Value::from_u64(w as u64, 32);
                    }
                    // §8.23/§20.6.2: `$bits(pkg::cls::td)` — a `::`-chained
                    // scoped TYPE name parses as nested member accesses, not
                    // an Ident. Resolve it against the typedef tables by its
                    // FULL qualified key (no suffix fallback: `$bits(s.m)` on
                    // a real struct member must keep falling through to the
                    // member paths below).
                    if matches!(
                        &arg.kind,
                        ExprKind::MemberAccess(_) | ExprKind::Ident(_)
                    ) && let Some(w) = self.spec_scoped_type_width(arg)
                    {
                        return Value::from_u64(w as u64, 32);
                    }
                    if matches!(&arg.kind, ExprKind::MemberAccess(_)) {
                        if let Some(key) = Self::expr_scoped_chain_key(arg) {
                            if let Some(&w) = self.module.typedefs.get(&key) {
                                return Value::from_u64(w as u64, 32);
                            }
                        }
                    }
                    if let Some(bits) = self.member_dyn_coll_bits(arg) {
                        return Value::from_u64(bits, 32);
                    }
                    if let ExprKind::Ident(hier) = &arg.kind {
                        let name = self.resolve_hier_name(hier);
                        // A bare TYPE PARAMETER of the enclosing class
                        // (`$bits(T)` with `parameter type T = logic
                        // [W-1:0]`) parses as an identifier, not a type
                        // literal — size its default against the active
                        // specialization's value parameters.
                        if let Some(leaf) = hier.path.last().map(|s| s.name.name.clone()) {
                            let as_ty = crate::ast::types::DataType::TypeReference {
                                name: Box::new(crate::ast::types::TypeName {
                                    scopes: Vec::new(),
                                    name: crate::ast::Identifier {
                                        name: leaf,
                                        span: arg.span,
                                    },
                                    span: arg.span,
                                    bound: Default::default(),
                                }),
                                dimensions: Vec::new(),
                                type_args: Vec::new(),
                                span: arg.span,
                            };
                            if let Some(dflt) = self.class_type_param_default(&as_ty) {
                                let spec = self.class_spec_value_params();
                                let params = self.spec_param_env(&spec);
                                let w = super::elaborate::resolve_type_width_env(
                                    &dflt,
                                    Some(&params),
                                    Some(&self.module.typedefs),
                                )
                                .max(1);
                                return Value::from_u64(w as u64, 32);
                            }
                            // §8.25, §23.9: a parameter the specialization
                            // binds, ahead of the types of the module whose
                            // process called the method.
                            if hier.path.len() == 1
                                && hier.path[0].selects.is_empty()
                                && !self.frame_declares(&hier.path[0].name.name)
                                && self.is_current_class_type_param(&hier.path[0].name.name)
                                && let Some(w) = self.bound_type_param_width(&as_ty)
                            {
                                return Value::from_u64(w as u64, 32);
                            }
                        }
                        // §20.6.2: a string is sized by its current text —
                        // 8 bits a character, 0 when empty.
                        if self.expr_is_string_valued(arg) {
                            let n = self.eval_expr(arg).to_sv_string().len() as u64;
                            return Value::from_u64(8 * n, 32);
                        }
                        // IEEE 1800-2017 §23.8 name resolution: inside a
                        // class method, an unqualified identifier resolves
                        // to a class member BEFORE module scope. The
                        // module-scope `arrays`/`typedefs` tables below must
                        // NOT shadow a same-named class property (a frequent
                        // collision with common names like `i`). When `this`
                        // is bound and `name` is a property of the current
                        // class (walking inheritance), size the member from
                        // its own value — exactly as `$bits(this.name)` does.
                        if let Some(this_h) = self.this_stack.last().copied().flatten() {
                            if let Some(inst) = self.heap.get(this_h).and_then(|o| o.as_ref()) {
                                let mut cur = Some(inst.class_name.to_string());
                                let mut found_member = false;
                                while let Some(cn) = &cur {
                                    if let Some(cd) = self.module.classes.get(cn) {
                                        if cd.properties.contains_key(&*name) {
                                            found_member = true;
                                            break;
                                        }
                                        cur = cd.extends.clone();
                                    } else {
                                        break;
                                    }
                                }
                                if found_member {
                                    // §20.6.2: a fixed-size UNPACKED array
                                    // member is element_bits × the element
                                    // count; its per-instance storage is
                                    // `<handle>#<name>`, not one value.
                                    let scoped = format!("{}#{}", this_h, name);
                                    if !self.has_dynamic_array(&scoped) {
                                        if let Some((lo, hi, ew)) = self.array_bounds_opt(&scoped)
                                        {
                                            let n = (hi - lo).unsigned_abs() + 1;
                                            return Value::from_u64(n * ew as u64, 32);
                                        }
                                        if let Some(bits) = self.unpacked_nd_bits(&scoped) {
                                            return Value::from_u64(bits, 32);
                                        }
                                    }
                                    return Value::from_u64(self.eval_expr(arg).width as u64, 32);
                                }
                            }
                        }
                        // §20.6.2: a DYNAMIC array or queue is sized by its
                        // CURRENT contents — element_bits × size(), 0 when
                        // empty. Its `arrays` row holds a (0, 63)
                        // registration placeholder, which read 64 elements.
                        if self.has_dynamic_array(&*name) {
                            if let Some((_, _, ew)) = self.array_bounds_opt(&*name) {
                                let n = self.get_queue_size(&name);
                                return Value::from_u64(n * ew as u64, 32);
                            }
                        }
                        // Unpacked array: $bits = element_bits * product of
                        // dimension sizes (IEEE 1800-2017 §20.6.2). The
                        // signal's own Value holds only one element, so the
                        // array shape must be consulted explicitly.
                        if let Some((lo, hi, ew)) = self.array_bounds_opt(&*name) {
                            let n = (hi - lo).unsigned_abs() + 1;
                            return Value::from_u64(n * ew as u64, 32);
                        }
                        if let Some(((a0, a1), (b0, b1), ew)) = self.array_2d_opt(&*name) {
                            let n = ((a1 - a0).unsigned_abs() + 1) * ((b1 - b0).unsigned_abs() + 1);
                            return Value::from_u64(n * ew as u64, 32);
                        }
                        if let Some((shape, ew)) = self.array_nd_opt(&*name) {
                            let n: u64 = shape
                                .iter()
                                .map(|(l, h)| (h - l).unsigned_abs() + 1)
                                .product();
                            return Value::from_u64(n * ew as u64, 32);
                        }
                        // §8.25/§6.18: a typedef of a parameterized class
                        // (`typedef logic [W-1:0] r;`) is sized by the
                        // receiver's specialization, not the elaboration-
                        // time default the table holds.
                        if let Some(this_h) = self.this_stack.last().copied().flatten()
                            && self
                                .heap
                                .get(this_h)
                                .and_then(|o| o.as_ref())
                                .is_some_and(|i| self.class_is_parameterized(&i.class_name))
                            && !self.module.typedef_unpacked_dims.contains_key(&*name)
                            && let Some(dt) = self
                                .class_context_stack
                                .last()
                                .and_then(|c| c.as_deref())
                                .and_then(|c| self.class_typedef_target_chain(c, &name))
                                .map(|(_, dt)| dt.clone())
                                // §6.18, §8.25: the class's own typedef, its
                                // members naming other typedefs of the class
                                // inlined; the design-wide table holds them as
                                // names, sized with no parameter bound.
                                .or_else(|| self.module.typedef_types.get(&*name).cloned())
                        {
                            let values: HashMap<String, Value> =
                                self.instance_value_params(this_h).into_iter().collect();
                            let params = self.instance_param_env(&values);
                            let w = super::elaborate::resolve_type_width_env(
                                &dt,
                                Some(&params),
                                Some(&self.module.typedefs),
                            )
                            .max(1);
                            return Value::from_u64(w as u64, 32);
                        }
                        // §6.18/§23.10: a typedef declared in an INLINED
                        // child module survives only under its instance-
                        // scoped key (`dut.foo_t`) — the bare key is
                        // restored after inlining so differently
                        // parameterized instances don't collide. Resolve
                        // through the process's scope hint, outermost
                        // scope walked inward (ivtest sv_enum1).
                        let scope_typedef_w = (|| {
                            let mut h = self.name_resolve_hint.borrow().clone()?;
                            loop {
                                if let Some(&w) =
                                    self.module.typedefs.get(&format!("{}.{}", h, name))
                                {
                                    return Some(w);
                                }
                                match h.rfind('.') {
                                    Some(i) => h.truncate(i),
                                    None => return None,
                                }
                            }
                        })();
                        // §8.23: a `::`-chained scoped TYPE name
                        // (`$bits(pkg::cls::td)`) may parse as a multi-
                        // segment HierarchicalIdentifier whose package first
                        // segment `resolve_hier_name` strips, joining the
                        // rest with `.` (`pkg::cls::td` -> `cls.td`). That
                        // does not match the typedef table's `::`-qualified
                        // key, so reconstruct the `::`-joined candidates
                        // (longest first) and consult the type tables.
                        let scoped_typedef_w = if name.contains('.') && hier.path.len() >= 2 {
                            let segs: Vec<&str> = hier
                                .path
                                .iter()
                                .map(|s| s.name.name.as_str())
                                .collect();
                            let mut cands = Vec::new();
                            for start in 0..segs.len() {
                                cands.push(segs[start..].join("::"));
                            }
                            cands.into_iter().find_map(|k| self.module.typedefs.get(&k).copied())
                        } else {
                            None
                        };
                        let typedef_w = self
                            .module
                            .typedefs
                            .get(&*name)
                            .copied()
                            .or(scope_typedef_w)
                            .or(scoped_typedef_w);
                        if let Some(w) = typedef_w {
                            // §20.6.2: a typedef carrying UNPACKED dims is
                            // element_bits × the dimension sizes —
                            // `typedef int T[3:0]` is 128, not 32. The
                            // table holds only the element width, so the
                            // dims have to be folded in here.
                            let mult: u64 = Self::typedef_dims_via_tables(
                                &self.module,
                                self.class_context_stack
                                    .last()
                                    .cloned()
                                    .flatten()
                                    .unwrap_or_default()
                                    .as_str(),
                                &name,
                            )
                            .map(|dims| {
                                use crate::ast::types::UnpackedDimension;
                                dims.iter()
                                    .map(|d| match d {
                                        UnpackedDimension::Range { left, right, .. } => {
                                            let l = super::elaborate::const_eval_i64_with_params(
                                                left,
                                                Some(&self.module.parameters),
                                            )
                                            .unwrap_or(0);
                                            let r = super::elaborate::const_eval_i64_with_params(
                                                right,
                                                Some(&self.module.parameters),
                                            )
                                            .unwrap_or(0);
                                            (l - r).unsigned_abs() + 1
                                        }
                                        UnpackedDimension::Expression { expr, .. } => {
                                            super::elaborate::const_eval_i64_with_params(
                                                expr,
                                                Some(&self.module.parameters),
                                            )
                                            .unwrap_or(1)
                                            .max(1)
                                                as u64
                                        }
                                        // A dynamic/queue/assoc dimension has
                                        // no compile-time size; §20.6.2 leaves
                                        // $bits on those unspecified.
                                        _ => 1,
                                    })
                                    .product::<u64>()
                            })
                            .unwrap_or(1);
                            return Value::from_u64(w as u64 * mult.max(1), 32);
                        }
                        // §20.6.2: `$bits(<type>)` where the type is a bare
                        // keyword (`$bits(integer)`, `$bits(byte)`) — the
                        // keyword parses as an Ident, so map it to the
                        // self-determined width of the type.
                        let leaf = hier.path.last().map(|s| s.name.name.as_str()).unwrap_or("");
                        if let Some(w) = atom_type_keyword_width(leaf) {
                            return Value::from_u64(w as u64, 32);
                        }
                        // §8.25: `$bits(T)` where `T` is a parameterized-
                        // class TYPE parameter — resolve the active
                        // specialization's binding (instance
                        // `type_bindings` / `current_spec`) to the
                        // concrete type and size that instead.
                        if hier.path.len() == 1 {
                            if let Some(concrete) = self.resolve_type_param_binding(leaf) {
                                if let Some(w) = atom_type_keyword_width(&concrete) {
                                    return Value::from_u64(w as u64, 32);
                                }
                                if let Some(w) = vector_fragment_width(&concrete) {
                                    return Value::from_u64(w as u64, 32);
                                }
                                if let Some(w) = self.module.typedefs.get(&concrete) {
                                    return Value::from_u64(*w as u64, 32);
                                }
                            }
                        }
                    }
                    // §7.3.2 / §20.6.2: `$bits(u.Val)` on a tagged union member
                    // returns the member's declared width, not the whole union's.
                    if let Some(w) = self.tagged_union_member_width_of_expr(arg) {
                        return Value::from_u64(w as u64, 32);
                    }
                    // §20.6.2: `$bits(s.arr)` on a struct member declared
                    // with UNPACKED dimensions is the WHOLE array —
                    // element_bits × element count. An unpacked struct is
                    // stored as per-element leaf signals (`s.arr[0]`, …)
                    // with no `s.arr` of its own, so neither the array
                    // tables above nor the width fallback below could see
                    // past one element.
                    if let Some(flat) = self.flat_member_name(arg) {
                        if flat.contains('.') {
                            if let Some((elem_dt, Some(lists))) = self.flat_path_type(&flat) {
                                let ew = super::elaborate::resolve_type_width(
                                    &elem_dt,
                                    Some(&self.module.parameters),
                                    Some(&self.module.typedefs),
                                )
                                .max(1);
                                let n: u64 = lists.iter().map(|l| l.len() as u64).product();
                                return Value::from_u64(ew as u64 * n, 32);
                            }
                        }
                    }
                    // §7.8: `$bits(aa[i])` — the indexed ELEMENT of an
                    // associative-array collection reports its DECLARED
                    // element width, independent of the runtime value's
                    // stored width. UVM's `uvm_pack_int/unpack_int` macros
                    // size each element by `$bits`, so without this they
                    // could pack an assoc-of-shortint as 32-bit (desync).
                    if let ExprKind::Index { expr: idx_base, .. } = &arg.kind {
                        if let Some(an) = self.expr_assoc_name(idx_base) {
                            if let Some(w) = self.assoc_elem_width(&an) {
                                return Value::from_u64(w as u64, 32);
                            }
                        }
                    }
                    // §20.6.2: `$bits(o.arr)` on an unpacked-array member of
                    // an object is the whole array (element_bits × element
                    // count, the current count for a queue or dynamic array),
                    // as for `$bits(arr)` inside the class above. The member
                    // lives in the instance-scoped `<handle>#arr` storage.
                    if !matches!(arg.kind, ExprKind::Index { .. })
                        && let Some(nm) = self.expr_assoc_name(arg).filter(|n| n.contains('#'))
                    {
                        if let Some((lo, hi, ew)) = self.array_bounds_opt(&nm) {
                            let n = if self.has_dynamic_array(&nm) {
                                self.get_queue_size(&nm)
                            } else {
                                (hi - lo).unsigned_abs() + 1
                            };
                            return Value::from_u64(n * ew as u64, 32);
                        }
                        // A multi-dimensional member (`logic [7:0] md[3][4]`)
                        // counts every element of every dimension.
                        if let Some(bits) = self.unpacked_nd_bits(&nm) {
                            return Value::from_u64(bits, 32);
                        }
                    }
                    // §20.6.2: `$bits(o.md)` / `$bits(this.md)` on a fixed
                    // multi-dimensional array member counts every element.
                    if matches!(arg.kind, ExprKind::MemberAccess(_))
                        || matches!(&arg.kind, ExprKind::Ident(h) if h.path.len() == 2)
                    {
                        if let Some((h, prop)) = self.class_prop_receiver(arg)
                            && let Some(bits) =
                                self.unpacked_nd_bits(&Self::handle_member_key(h, &prop))
                        {
                            return Value::from_u64(bits, 32);
                        }
                    }
                    // §20.6.2: a ROW of a dynamic array or queue is an unpacked
                    // array too: a dynamic row (`d[i]` on `int d[][]`) counts
                    // its current elements, a fixed one (`r[i]` on `bit [7:0]
                    // r[][2]`) its declared ones. Sized by the evaluated row,
                    // both read one element's width.
                    if let ExprKind::Index { expr: base, .. } = &arg.kind {
                        if let Some(row) = self
                            .array_operand_name(arg)
                            .filter(|n| self.has_dynamic_array(n))
                            && let Some((_, _, ew)) = self.array_bounds_opt(&row)
                        {
                            return Value::from_u64(self.get_queue_size(&row) * ew as u64, 32);
                        }
                        if let Some(nm) = self
                            .array_operand_name(base)
                            .filter(|n| self.has_dynamic_array(n))
                            && let Some((_, (b0, b1), ew)) = self.array_2d_opt(&nm)
                        {
                            let n = (b1 - b0).unsigned_abs() + 1;
                            return Value::from_u64(n * ew as u64, 32);
                        }
                    }
                    // §20.6.2, §20.7 (#1805): `$bits` of an unpacked-array
                    // member of a struct element in a class array or static
                    // struct property (`$bits(h.ia[1].tail)`, `$bits(C::one.tail)`).
                    if let Some((elem_dt, udims)) = self.operand_decl_walk(arg)
                        && !udims.is_empty()
                    {
                        let ew = self.struct_or_type_bits(&elem_dt);
                        if ew > 0 {
                            let n: u64 = udims.iter().map(|&(l, r)| l.abs_diff(r) + 1).product();
                            return Value::from_u64(ew * n, 32);
                        }
                    }
                    // §20.6.2 / issue #2028 #8: `$bits` is a COMPILE-TIME size
                    // query — it returns the expression's declared width, which
                    // for a conditional is the MAX of its two arms, NOT the
                    // chosen arm's runtime value width. With a constant
                    // condition xezim folded the ternary and reported only the
                    // taken arm (`c ? 4'hF : (d + 0)` read 4 for a 1-bit
                    // constant c); the reference reports 8, the wider arm.
                    if let ExprKind::Conditional {
                        then_expr,
                        else_expr,
                        ..
                    } = &arg.kind
                    {
                        let w = self
                            .lrm_self_width(then_expr)
                            .unwrap_or(0)
                            .max(self.lrm_self_width(else_expr).unwrap_or(0))
                            .max(self.lrm_self_width(arg).unwrap_or(0));
                        if w > 0 {
                            return Value::from_u64(w as u64, 32);
                        }
                    }
                    Value::from_u64(self.eval_expr(arg).width as u64, 32)
                } else {
                    Value::zero(32)
                }
            }
            // §28.8 internal helpers emitted by `resolve_bidirectional_switches`.
            //
            // `$__wres(a, b)` — wired-net resolution, bit by bit: a `z`
            // yields to a driven value, equal values pass through, and
            // anything else (a 0/1 conflict, or an `x`) gives `x`.
            // §6.6.2 wired-AND / wired-OR net resolution, bit by bit. A
            // `z` driver yields to a driven value (as with a plain wire);
            // otherwise the two driven bits are ANDed / ORed. `x` on
            // either side gives `x` unless the other side is the
            // controlling value (0 for AND, 1 for OR), which dominates.
            "$__wand" | "$__wor" => {
                if args.len() < 2 {
                    return Value::new(1);
                }
                let is_and = name == "$__wand";
                let mut acc = self.eval_expr(&args[0]);
                for arg in &args[1..] {
                    let rhs = self.eval_expr(arg);
                    acc = acc.wired_logic(&rhs, is_and);
                }
                acc
            }
            "$__wres" => {
                if args.len() < 2 {
                    return Value::new(1);
                }
                let mut acc = self.eval_expr(&args[0]);
                for arg in &args[1..] {
                    let rhs = self.eval_expr(arg);
                    acc = acc.wire_resolve(&rhs);
                }
                acc
            }
            // `$__wres_tri(acc, ctl1, data1, ctl2, data2, ...)` — resolve the
            // tristate primitives driving a net (`bufif*`/`notif*`/MOS, each
            // lowered to `ctl ? data : z`) together with its other drivers
            // `acc`, bit by bit. A primitive whose control is 1 drives its
            // data, 0 drives nothing. One whose control is unknown drives
            // `L`/`H` (§28.4 Table 28-5, §28.7): its value OR z. Those are
            // applied after every known driver: the bit keeps the value both
            // possibilities agree on, else it is `x` — `H` beside a strong 1
            // is 1, beside a 0 or with nothing else it is `x`. The plain `?:`
            // merge gave `x` even where another driver settles the bit.
            "$__wres_tri" => {
                if args.len() < 3 {
                    return Value::new(1);
                }
                let acc = self.eval_expr(&args[0]);
                let mut drivers: Vec<(LogicBit, Value)> = Vec::with_capacity(args.len() / 2);
                for pair in args[1..].chunks(2) {
                    let [c, d] = pair else { break };
                    let ctl = self.eval_expr(c);
                    // The control's truth value, as the `?:` it came from.
                    let bits = (0..ctl.width.max(1) as usize).map(|i| ctl.get_bit(i));
                    let cb = if bits.clone().any(|b| b == LogicBit::One) {
                        LogicBit::One
                    } else if bits.into_iter().all(|b| b == LogicBit::Zero) {
                        LogicBit::Zero
                    } else {
                        LogicBit::X
                    };
                    if cb != LogicBit::Zero {
                        drivers.push((cb, self.eval_expr(d)));
                    }
                }
                let w = drivers
                    .iter()
                    .map(|(_, d)| d.width)
                    .fold(acc.width, u32::max)
                    .max(1);
                let bit = |v: &Value, i: usize, pad: LogicBit| {
                    if i < v.width as usize {
                        v.get_bit(i)
                    } else {
                        pad
                    }
                };
                let mut out = Value::zero(w);
                for i in 0..w as usize {
                    let mut b = bit(&acc, i, LogicBit::Z);
                    for (_, d) in drivers.iter().filter(|(c, _)| *c == LogicBit::One) {
                        b = Self::wire_resolve_bit(b, bit(d, i, LogicBit::Zero));
                    }
                    for (_, d) in drivers.iter().filter(|(c, _)| *c != LogicBit::One) {
                        if Self::wire_resolve_bit(b, bit(d, i, LogicBit::Zero)) != b {
                            b = LogicBit::X;
                        }
                    }
                    out.set_bit(i, b);
                }
                out
            }
            // §28.4 pull-strength marker. A lone pull driver just carries
            // its value; multi-driver resolution unwraps it (see
            // `resolve_multi_driver_nets`), so this identity path only runs
            // when a pullup/pulldown is the net's sole driver.
            // `$__supply`/`$__weak` mark the other §28.12 levels the same way.
            // §28.12 `$__sres(width, pair, ctl, value, ...)`: a net whose
            // drivers carry strengths, resolved by strength (see
            // `strength_bit`).
            "$__sres" | "$__sres_and" | "$__sres_or" => {
                let wired_and = match name.as_str() {
                    "$__sres_and" => Some(true),
                    "$__sres_or" => Some(false),
                    _ => None,
                };
                let w = args
                    .first()
                    .and_then(|a| self.eval_expr(a).to_u64())
                    .unwrap_or(1)
                    .max(1) as u32;
                let mut drv: Vec<(u8, &Expression, &Expression)> = Vec::new();
                for t in args[1..].chunks(3) {
                    let [c, k, v] = t else { break };
                    let code = self.eval_expr(c).to_u64().unwrap_or(54) as u8;
                    drv.push((code, k, v));
                }
                // Reuse the simulator's strength-resolve buffer (#1871 P2.3):
                // a strength-resolved continuous assign re-evaluates this
                // folded RHS each settle, and the resolved `Value`s are the
                // only heap-heavy part of the result.
                let mut scratch = std::mem::take(&mut self.strength_resolve_scratch);
                self.eval_strength_drivers(
                    w,
                    drv.iter().map(|&(c, k, v)| (c, Some(k), v)),
                    &mut scratch,
                );
                self.strength_resolve_scratch = scratch;
                let mut out = Value::zero(w);
                for i in 0..w as usize {
                    let strength = Self::resolve_strength_bit(&self.strength_resolve_scratch, i, wired_and);
                    out.set_bit(i, Self::strength_value_bit(strength));
                }
                out
            }
            "$__pull" | "$__supply" | "$__weak" | "$__drive" => args
                .first()
                .map(|a| self.eval_expr(a))
                .unwrap_or_else(|| Value::new(1)),
            // Strong-over-weak resolution: `$__wres_pull(strong, weak)`.
            // The STRONG chain (all non-pull drivers, already $__wres-folded)
            // wins on every bit it drives; the WEAK pull value fills only the
            // bits where strong is z. This is the pull-up/pull-down behavior
            // — a strong driver overrides the resistor, which otherwise holds
            // the net at its pull value.
            "$__wres_pull" => {
                if args.len() < 2 {
                    return Value::new(1);
                }
                let st = self.eval_expr(&args[0]);
                let wk = self.eval_expr(&args[1]);
                st.wire_resolve_pull(&wk)
            }
            // `$__tranif(own_self, own_other, ctl, active)` — the value of
            // THIS terminal of a bidirectional switch.
            "$__tranif_charge" if args.len() == 8 => self.switch_charge(args).0,
            "$__tranif" => {
                if args.len() < 4 {
                    return Value::new(1);
                }
                let me = self.eval_expr(&args[0]);
                let other = self.eval_expr(&args[1]);
                let ctl = self.eval_expr(&args[2]);
                let active_high = self.eval_expr(&args[3]).get_bit(0) == LogicBit::One;
                let w = me.width.max(other.width).max(1);
                // The switch conducts when the control matches its polarity.
                let cb = ctl.get_bit(0);
                let conducting = match (cb, active_high) {
                    (LogicBit::One, true) | (LogicBit::Zero, false) => Some(true),
                    (LogicBit::Zero, true) | (LogicBit::One, false) => Some(false),
                    _ => None, // x/z control
                };
                match conducting {
                    Some(true) => me.wire_resolve(&other),
                    Some(false) => {
                        if me.width == w && !me.is_real && !me.is_fill && !me.is_signed {
                            me
                        } else {
                            let mut m = me;
                            m.is_signed = false;
                            let mut resized = m.resize(w);
                            resized.is_signed = false;
                            resized
                        }
                    }
                    // An unknown control isolates or connects: a bit that agrees
                    // either way passes, one that differs is unknown.
                    None => me.tranif_uncertain(&other),
                }
            }
            "$signed" => {
                let mut v = args
                    .first()
                    .map(|a| self.eval_expr(a))
                    .unwrap_or(Value::zero(32));
                v.is_fill = false;
                v.is_signed = true;
                v
            }
            "$unsigned" => {
                let mut v = args
                    .first()
                    .map(|a| self.eval_expr(a))
                    .unwrap_or(Value::zero(32));
                v.is_fill = false;
                v.is_signed = false;
                v
            }
            "$time" => Value::from_u64(self.rounded_time_in_current_unit(), 64),
            // §3.14.2.3: $time/$realtime from a body whose DECLARING
            // scope has its own timescale (CU/class/package subroutine
            // bodies are rewritten to this at elaboration; the literal
            // argument is the scope's unit exponent). §20.3.2: `$stime`
            // keeps the low 32 bits there too.
            "$__xz_time_at" | "$__xz_stime_at" | "$__xz_realtime_at" => {
                let ue = args
                    .first()
                    .map(|a| self.eval_expr(a).to_f64() as i32)
                    .unwrap_or(self.module.timeunit_exp);
                match name.as_str() {
                    "$__xz_time_at" => return Value::from_u64(self.rounded_time_in_unit(ue), 64),
                    "$__xz_stime_at" => return Value::from_u64(self.rounded_time_in_unit(ue), 32),
                    _ => {}
                }
                Value::from_f64(self.real_time_in_unit(ue))
            }
            "$realtime" => Value::from_f64(self.time_in_current_unit()),
            "$stime" => Value::from_u64(self.rounded_time_in_current_unit(), 32),
            "$inferred_clock" | "$inferred_disable" if sv_parser::is_sv2023() => {
                Value::from_u64(0, 1)
            }
            "$global_clock" if sv_parser::is_sv2023() => Value::from_u64(0, 1),
            "$timeunit" if sv_parser::is_sv2023() => {
                let mut v = Value::from_u64(self.module.timeunit_exp as i64 as u64, 32);
                v.is_signed = true;
                v
            }
            "$timeprecision" if sv_parser::is_sv2023() => {
                let mut v = Value::from_u64(self.module.timeprecision_exp as i64 as u64, 32);
                v.is_signed = true;
                v
            }
            "$rose_gclk" | "$fell_gclk" | "$steady_gclk" | "$changing_gclk" | "$past_gclk"
            | "$future_gclk"
                if sv_parser::is_sv2023() =>
            {
                Value::from_u64(0, 1)
            }
            "$test$plusargs" => {
                sim_dbg_eprintln!("[DEBUG] eval $test$plusargs with {} args", args.len());
                let pat = match args.first().map(|a| &a.kind) {
                    Some(ExprKind::StringLiteral(s)) => s.clone(),
                    Some(_) => self.eval_expr(&args[0]).to_sv_string(),
                    None => String::new(),
                };
                Value::from_u64(self.test_plusarg(&pat) as u64, 32)
            }
            "$value$plusargs" => self.eval_value_plusargs(args),
            "$fopen" => self.open_file_handle(args),
            "$fclose" => self.close_file_handle(args),
            "$fwrite" => self.write_file_handle_named(args, false, "$write"),
            "$fwriteb" => self.write_file_handle_named(args, false, "$writeb"),
            "$fwriteh" | "$fwritex" => self.write_file_handle_named(args, false, "$writeh"),
            "$fwriteo" => self.write_file_handle_named(args, false, "$writeo"),
            "$fdisplay" => self.write_file_handle_named(args, true, "$display"),
            "$fdisplayb" => self.write_file_handle_named(args, true, "$displayb"),
            "$fdisplayh" | "$fdisplayx" => self.write_file_handle_named(args, true, "$displayh"),
            "$fdisplayo" => self.write_file_handle_named(args, true, "$displayo"),
            "$ftell" => {
                let fd = args
                    .first()
                    .map(|a| self.eval_file_handle_arg(a))
                    .unwrap_or(0);
                let pos = self.ftell_impl(fd);
                let mut v = Value::from_u64(pos as u32 as u64, 32);
                v.is_signed = true;
                v
            }
            "$fseek" | "$rewind" => {
                let code = self.fseek_args_impl(args, name == "$rewind");
                let mut v = Value::from_u64(code as u32 as u64, 32);
                v.is_signed = true;
                v
            }
            "$ungetc" => {
                // IEEE 1800-2023 §21.3.4.1: $ungetc returns 0 on success
                // and EOF (-1) on failure; unlike C ungetc it does not
                // return the pushed-back character.
                let raw = args
                    .first()
                    .map(|a| self.eval_expr(a).to_i64().unwrap_or(0))
                    .unwrap_or(0);
                let fd = args
                    .get(1)
                    .map(|a| self.eval_file_handle_arg(a))
                    .unwrap_or(0);
                if raw == -1 || !self.is_readable_fd(fd) {
                    Value::from_u64(u32::MAX as u64, 32)
                } else {
                    self.ungetc_buf.entry(fd).or_default().push(raw as u8);
                    self.file_eof.remove(&fd);
                    self.clear_file_error(fd);
                    Value::zero(32)
                }
            }
            "$fgets" => {
                let fd = args
                    .get(1)
                    .map(|a| self.eval_file_handle_arg(a))
                    .unwrap_or(0);
                let cap = args.first().and_then(|d| self.fgets_dest_capacity(d));
                let line = self.sv_read_line_capped(fd, true, cap);
                if !line.is_empty()
                    && let Some(dst) = args.first()
                {
                    self.assign_value(dst, &Self::sv_string_from_bytes(&line));
                }
                Value::from_u64(line.len() as u64, 32)
            }
            // §21.3.4.4 binary read; returns bytes read (0 on EOF).
            "$fread" => self.fread_impl(args),
            "$fscanf" => {
                let n = self.fscanf_impl(args);
                // EOF reports as -1 (§21.3.4.3); the match count otherwise.
                Value::from_u64(n as u32 as u64, 32)
            }
            "$feof" => {
                let fd = args
                    .first()
                    .map(|a| self.eval_file_handle_arg(a))
                    .unwrap_or(0);
                let flag = self.file_eof.contains(&fd) || !self.is_readable_fd(fd);
                Value::from_u64(flag as u64, 32)
            }
            "$fgetc" => {
                let fd = args
                    .first()
                    .map(|a| self.eval_file_handle_arg(a))
                    .unwrap_or(0);
                let result = self.read_file_byte(fd, true).map_or(u32::MAX, u32::from);
                Value::from_u64(result as u64, 32)
            }
            "$ferror" => self.ferror_impl(args),
            "$readmemh" => self.read_memory_file(args, 16),
            "$readmemb" => self.read_memory_file(args, 2),
            "$readmemd" => self.read_memory_file(args, 10),
            // PRNG system functions.
            //  - no-seed `$urandom`/`$urandom_range` draw from the OS-entropy
            //    RNG, so each run differs (riscv-dv's source of variation).
            //  - a `seed` argument selects a DETERMINISTIC per-seed stream and
            //    advances the seed in place (IEEE 1800 §20.15.2) — same seed,
            //    same sequence.
            // §19.8: overall coverage — the mean of every covergroup
            // TYPE's coverage.
            "$get_coverage" => {
                // §19.11: the mean of the covergroup types' coverages, each
                // weighted by its `type_option.weight` (default 1).
                let names: std::collections::BTreeSet<String> = self
                    .cg_heap
                    .iter()
                    .flatten()
                    .map(|i| i.cg_name.clone())
                    .collect();
                let mut sum = 0.0f64;
                let mut total = 0.0f64;
                for n in &names {
                    let w = self
                        .cg_type_option_get(n, "weight")
                        .and_then(|v| v.to_u64())
                        .unwrap_or(1) as f64;
                    sum += w * self.calculate_type_coverage(n);
                    total += w;
                }
                Value::from_f64(if total > 0.0 { sum / total } else { 0.0 })
            }
            "$__xz_checker_random_value" => {
                let width = args.first().and_then(|e| self.eval_expr(e).to_u64())
                    .and_then(|width| u32::try_from(width).ok())
                    .filter(|&width| width <= super::elaborate::max_packed_width())
                    .unwrap_or(0);
                let words: Vec<_> = (0..width.div_ceil(64))
                    .map(|_| u64::from(self.rng_u32()) | (u64::from(self.rng_u32()) << 32))
                    .collect();
                Value::from_words(&words, width)
            }
            "$urandom" => {
                if let Some(seed_arg) = args.first() {
                    // §18.13.1: `seed` is an input (`$urandom [(int seed)]`),
                    // never written back, and it initializes the generator:
                    // the calls without a seed that follow continue the
                    // sequence that seed determines, in this thread only
                    // (§18.14.2).
                    let s = self.eval_expr(seed_arg).to_u64().unwrap_or(0) as u32;
                    let next = Self::prng_next(s);
                    self.proc_rng
                        .insert(self.current_pid, SvRng::from_seed(u64::from(s)));
                    Value::from_u64(next as u64, 32)
                } else {
                    Value::from_u64(self.rng_u32() as u64, 32)
                }
            }
            "$urandom_range" => {
                let a = args
                    .first()
                    .map(|e| self.eval_expr(e).to_u64().unwrap_or(0))
                    .unwrap_or(0);
                let b = args
                    .get(1)
                    .map(|e| self.eval_expr(e).to_u64().unwrap_or(0))
                    .unwrap_or(0);
                Value::from_u64(self.rng_range_u64(a.min(b), a.max(b)), 32)
            }
            // §20.15.1, §20.15.2: `$random` and the distribution functions
            // run the Annex N generators. Each takes an inout `seed` it
            // advances in place, so the same seed replays the same stream
            // in every simulator that follows the standard.
            "$random" | "$dist_uniform" | "$dist_normal" | "$dist_exponential"
            | "$dist_poisson" | "$dist_chi_square" | "$dist_t" | "$dist_erlang" => {
                use super::annex_n;
                let seed_arg = args.first();
                if seed_arg.is_none() && name != "$random" {
                    return Value::zero(32);
                }
                // A no-seed `$random` draws from one simulation-wide seed
                // that starts at 0 (Annex N's `$random` static seed).
                let mut seed = match seed_arg {
                    Some(a) => self.eval_expr(a).to_u64().unwrap_or(0) as u32 as i32,
                    None => self.annex_n_seed,
                };
                let arg_i = |sim: &mut Self, i: usize| -> i32 {
                    args.get(i)
                        .map(|a| sim.eval_expr(a).to_i64().unwrap_or(0) as i32)
                        .unwrap_or(0)
                };
                let out = match name.as_str() {
                    "$random" => annex_n::random(&mut seed),
                    "$dist_uniform" => {
                        let (lo, hi) = (arg_i(self, 1), arg_i(self, 2));
                        annex_n::dist_uniform(&mut seed, lo, hi)
                    }
                    "$dist_normal" => {
                        let (mean, sd) = (arg_i(self, 1), arg_i(self, 2));
                        annex_n::dist_normal(&mut seed, mean, sd)
                    }
                    "$dist_exponential" => {
                        let mean = arg_i(self, 1);
                        annex_n::dist_exponential(&mut seed, mean)
                    }
                    "$dist_poisson" => {
                        let mean = arg_i(self, 1);
                        annex_n::dist_poisson(&mut seed, mean)
                    }
                    "$dist_chi_square" => {
                        let df = arg_i(self, 1);
                        annex_n::dist_chi_square(&mut seed, df)
                    }
                    "$dist_t" => {
                        let df = arg_i(self, 1);
                        annex_n::dist_t(&mut seed, df)
                    }
                    _ => {
                        let (k, mean) = (arg_i(self, 1), arg_i(self, 2));
                        annex_n::dist_erlang(&mut seed, k, mean)
                    }
                };
                match seed_arg {
                    Some(a) => {
                        let mut sv = Value::from_u64(seed as u32 as u64, 32);
                        sv.is_signed = true;
                        self.assign_value(a, &sv);
                    }
                    None => self.annex_n_seed = seed,
                }
                let mut v = Value::from_u64(out as u32 as u64, 32);
                v.is_signed = true;
                v
            }
            // §3.14.3: a `1step` delay value, one global tick (#615).
            n if n == super::elaborate::ONE_STEP_DELAY => Value::from_f64(1.0),
            "$isunknown" => {
                let v = args
                    .first()
                    .map(|a| self.eval_expr(a))
                    .unwrap_or(Value::zero(1));
                Value::from_u64(v.has_xz() as u64, 1)
            }
            // §20.5: 1 when the operand is SIGNED. Was not implemented at
            // all, so it silently answered 0 for everything — which made
            // `!$is_signed(x)` pass by accident and `$is_signed(x)` fail
            // for genuinely signed operands (ivtest struct_signed,
            // struct_member_signed). Reads already stamp the declared
            // signedness onto the value (§7.2.1 covers a `struct packed
            // signed` and a `logic signed` member), so the evaluated
            // operand is the authority.
            "$is_signed" => {
                let signed = args
                    .first()
                    .map(|a| self.eval_expr(a).is_signed)
                    .unwrap_or(false);
                Value::from_u64(signed as u64, 1)
            }
            "$realtobits" => {
                // §20.5: return the 64-bit IEEE-754 pattern of the real as an
                // INTEGER bit-vector (not a real), so it can be indexed/stored
                // as bits. `v` is a real Value whose bits already are the
                // pattern; re-emit them as a plain 64-bit integer.
                let v = args
                    .first()
                    .map(|a| self.eval_expr(a))
                    .unwrap_or(Value::zero(64));
                Value::from_u64(v.to_f64().to_bits(), 64)
            }
            "$bitstoreal" => {
                // §20.5: reinterpret the 64-bit pattern as an IEEE-754 double.
                // The old pass-through left is_real=false, so the bits were
                // read as a huge integer (0x3FF0000000000000 -> 4.6e18 instead
                // of 1.0). Rebuild the real from the raw bits.
                let v = args
                    .first()
                    .map(|a| self.eval_expr(a))
                    .unwrap_or(Value::zero(64));
                Value::from_f64(f64::from_bits(v.to_u64().unwrap_or(0)))
            }
            "$itor" => {
                let v = args
                    .first()
                    .map(|a| self.eval_expr(a))
                    .unwrap_or(Value::zero(32));
                v.itor()
            }
            // §11.4.13: a bound of a tolerance range `[A +/- B]`/`[A +%- B]`.
            n if n == xezim_core::ast::expr::TOLERANCE_BOUND_FN && args.len() == 3 => {
                let a = self.eval_expr(&args[0]);
                let b = self.eval_expr(&args[1]);
                let mode = self.eval_expr(&args[2]).to_u64().unwrap_or(0);
                Value::tolerance_bound(&a, &b, mode & 2 != 0, mode & 1 != 0)
            }
            "$rtoi" => {
                // §20.5: returns `integer` (a SIGNED 32-bit type), so %d
                // prints e.g. -3, not 4294967293; out of the 64-bit range it
                // is 0 (see `Value::rtoi`).
                let v = args
                    .first()
                    .map(|a| self.eval_expr(a))
                    .unwrap_or(Value::zero(64));
                Value::rtoi(v.to_f64())
            }
            "$ceil" => {
                let v = args
                    .first()
                    .map(|a| self.eval_expr(a))
                    .unwrap_or(Value::zero(64));
                Value::from_f64(v.to_f64().ceil())
            }
            "$floor" => {
                let v = args
                    .first()
                    .map(|a| self.eval_expr(a))
                    .unwrap_or(Value::zero(64));
                Value::from_f64(v.to_f64().floor())
            }
            "$sqrt" => {
                // §20.8.2: real result, matches C sqrt().
                let v = args
                    .first()
                    .map(|a| self.eval_expr(a))
                    .unwrap_or(Value::zero(64));
                Value::from_f64(v.to_f64().sqrt())
            }
            "$pow" => {
                let a = args
                    .first()
                    .map(|a| self.eval_expr(a))
                    .unwrap_or(Value::zero(64));
                let b = args
                    .get(1)
                    .map(|a| self.eval_expr(a))
                    .unwrap_or(Value::zero(64));
                Value::from_f64(a.to_f64().powf(b.to_f64()))
            }
            "$log10" => {
                // §20.8.2: real result, matches C log10().
                let v = args
                    .first()
                    .map(|a| self.eval_expr(a))
                    .unwrap_or(Value::zero(64));
                Value::from_f64(v.to_f64().log10())
            }
            "$exp" => {
                let v = args
                    .first()
                    .map(|a| self.eval_expr(a))
                    .unwrap_or(Value::zero(64));
                Value::from_f64(v.to_f64().exp())
            }
            "$ln" => {
                let v = args
                    .first()
                    .map(|a| self.eval_expr(a))
                    .unwrap_or(Value::zero(64));
                Value::from_f64(v.to_f64().ln())
            }
            "$log2" => {
                let v = args
                    .first()
                    .map(|a| self.eval_expr(a))
                    .unwrap_or(Value::zero(64));
                Value::from_f64(v.to_f64().log2())
            }
            // §20.8.2 real trigonometric and hyperbolic functions. Per
            // Table 20-4 each matches the equivalent C <math.h> function.
            // All take a real argument (two for $atan2/$hypot) and return a
            // real result. f64 methods below are direct C-library mirrors.
            "$sin" => {
                let v = real1(args, &mut |a| self.eval_expr(a));
                Value::from_f64(v.sin())
            }
            "$cos" => {
                let v = real1(args, &mut |a| self.eval_expr(a));
                Value::from_f64(v.cos())
            }
            "$tan" => {
                let v = real1(args, &mut |a| self.eval_expr(a));
                Value::from_f64(v.tan())
            }
            "$asin" => {
                let v = real1(args, &mut |a| self.eval_expr(a));
                Value::from_f64(v.asin())
            }
            "$acos" => {
                let v = real1(args, &mut |a| self.eval_expr(a));
                Value::from_f64(v.acos())
            }
            "$atan" => {
                let v = real1(args, &mut |a| self.eval_expr(a));
                Value::from_f64(v.atan())
            }
            // $atan2(y, x): first arg is y, second is x (Table 20-4).
            "$atan2" => {
                let (a, b) = real2(args, &mut |a| self.eval_expr(a));
                Value::from_f64(a.atan2(b))
            }
            "$hypot" => {
                let (a, b) = real2(args, &mut |a| self.eval_expr(a));
                Value::from_f64(a.hypot(b))
            }
            "$sinh" => {
                let v = real1(args, &mut |a| self.eval_expr(a));
                Value::from_f64(v.sinh())
            }
            "$cosh" => {
                let v = real1(args, &mut |a| self.eval_expr(a));
                Value::from_f64(v.cosh())
            }
            "$tanh" => {
                let v = real1(args, &mut |a| self.eval_expr(a));
                Value::from_f64(v.tanh())
            }
            "$asinh" => {
                let v = real1(args, &mut |a| self.eval_expr(a));
                Value::from_f64(v.asinh())
            }
            "$acosh" => {
                let v = real1(args, &mut |a| self.eval_expr(a));
                Value::from_f64(v.acosh())
            }
            "$atanh" => {
                let v = real1(args, &mut |a| self.eval_expr(a));
                Value::from_f64(v.atanh())
            }
            // §6.24.1: const preserves the operand's self-determined type.
            "$__xz_const_cast" => self.eval_expr(&args[0]),
            // §6.24.1 TYPE cast `int'(x)` / `real'(x)` — lowered by the
            // parser. A real → integral cast ROUNDS (§6.12.2); an integral
            // → real cast widens; otherwise resize to the type's width and
            // stamp its signedness.
            "$__xz_type_cast" => {
                // §6.24.3: an unpacked operand packs its elements.
                if let Some(v) = self.cast_of_unpacked_operand(expr, ctx_width, name, args) {
                    return v;
                }
                let dt: Box<DataType> = match args.first().map(|a| &a.kind) {
                    Some(ExprKind::TypeLiteral(dt)) => (*dt).clone(),
                    // §6.23/§6.24.1 `type(T)'(v)`: the cast target is a
                    // `$__xz_type_op` expression; resolve the operand's
                    // declared type to its width instead of folding it to 0.
                    Some(ExprKind::SystemCall(sc))
                        if sc.name.as_str() == "$__xz_type_op" && sc.args.len() == 1 =>
                    {
                        // Reuse `resolve_type_op_datatype` (§10.9's runtime
                        // `type(...)` resolution) by mixing a self-referential
                        // TypeReference the same shape it unboxes.
                        let arg = sc.args[0].clone();
                        let ty = DataType::TypeReference {
                            name: Box::new(crate::ast::types::TypeName {
                                scopes: Vec::new(),
                                name: crate::ast::Identifier {
                                    name: "$__xz_type_op".to_string(),
                                    span: expr.span,
                                },
                                span: expr.span,
                                bound: Default::default(),
                            }),
                            dimensions: Vec::new(),
                            type_args: vec![arg],
                            span: expr.span,
                        };
                        match self.resolve_type_op_datatype(&ty) {
                            Some(dt) => Box::new(dt),
                            None => Box::new(DataType::IntegerAtom {
                                kind: crate::ast::types::IntegerAtomType::Int,
                                signing: None,
                                span: expr.span,
                            }),
                        }
                    }
                    _ => {
                        return args
                            .get(1)
                            .map(|a| self.eval_expr(a))
                            .unwrap_or_else(|| Value::zero(1));
                    }
                };
                let inner_is_call =
                    matches!(args.get(1).map(|a| &a.kind), Some(ExprKind::Call(_)));
                // §6.24.1: the result is what a variable of the cast type
                // holds after being ASSIGNED the operand, so an integral
                // target is the operand's context width — `int'(a + b)` over
                // 8-bit operands sums at 32 bits, and a streaming operand
                // left-justifies in it (§11.4.14.2).
                let ctx_w = self.cast_context_width(&dt);
                // §10.8: a pattern operand takes the cast type.
                let typed = args.get(1).and_then(|a| self.eval_in_packed_type(a, &dt));
                let mut v = match (typed, args.get(1)) {
                    (Some(v), _) => v,
                    (None, Some(a)) if ctx_w > 0 && !inner_is_call => self.eval_expr_ctx(a, ctx_w),
                    (None, Some(a)) => self.eval_expr(a),
                    (None, None) => Value::zero(1),
                };
                // §6.24.1: cast of a CALL returning a dynamic array/queue
                // packs the returned elements, element 0 most significant,
                // each sliced to the target's per-element width (ivtest
                // sv_darray_function `byte_vector'(inc_array(b))`).
                if inner_is_call && self.pending_ret_collection.is_some() {
                    let w = super::elaborate::resolve_type_width(
                        &dt,
                        Some(&self.module.parameters),
                        Some(&self.module.typedefs),
                    );
                    if w > 0 {
                        let src = self.take_pending_ret_collection().unwrap();
                        if let Some(p) = self.pack_ret_collection(&src, w) {
                            v = p;
                        }
                    }
                }
                // §6.16: converting an integral value to `string` removes
                // every "\0" character — not just leading zero bytes.
                // `string'(24'hab0063)` is 2 characters, not 3.
                if matches!(
                    dt.as_ref(),
                    crate::ast::types::DataType::Simple {
                        kind: crate::ast::types::SimpleType::String,
                        ..
                    }
                ) {
                    return Self::sv_string_cast(&v);
                }
                if self.dt_is_real(&dt) {
                    let f = v.to_f64();
                    return Value::from_f64(if matches!(self.resolve_dt(&dt), crate::ast::types::DataType::Real {
                        kind: crate::ast::types::RealType::ShortReal, ..
                    }) { f as f32 as f64 } else { f });
                }
                // §6.24.1: a type cast to an UNPACKED ARRAY / QUEUE target
                // (e.g. `bit_q_t'(stream)`) yields an unpacked collection.
                // The operand's self-determined PACKED representation already
                // holds every element in order; a packed `resolve_type_width`
                // resize here would truncate to the element width and drop all
                // but one element (the uvm_reg_map byte-shift uses precisely
                // this shape: `bit_q_t'({<< {bits}})` then `{<< 8 {...}}`).
                // Return the natural width and let a downstream
                // stream-to-collection assignment distribute the bits aloud.
                if self.type_is_unpacked_collection(&dt) {
                    let mut out = if v.is_real {
                        Self::real_to_int(v.to_f64(), self.cast_context_width(&dt).max(1))
                    } else {
                        v
                    };
                    out.is_signed = super::elaborate::is_type_signed(&dt);
                    return out;
                }
                let w = self.bound_type_param_width(&dt).unwrap_or_else(|| {
                    super::elaborate::resolve_type_width(
                        &dt,
                        Some(&self.module.parameters),
                        Some(&self.module.typedefs),
                    )
                    .max(1)
                });
                let mut out = if v.is_real {
                    Self::real_to_int(v.to_f64(), w)
                } else {
                    v.resize_for_assign(w)
                };
                // §6.24.1: a 2-state target type takes x/z bits as 0.
                if super::elaborate::is_type_two_state_resolved(&dt, &self.module.typedef_types) {
                    out = out.to_two_state();
                }
                out.is_signed = super::elaborate::is_type_signed(&dt);
                out
            }
            // §6.24.1 `id'(x)` where `id` is a bare identifier: a TYPE cast
            // when `id` names a typedef, otherwise a SIZE cast (the constant
            // `id` gives the target width). Parser-lowered; resolved here
            // where both the typedef and parameter tables are visible.
            "$__xz_named_cast" => {
                // §6.24.3: an unpacked operand packs its elements.
                if let Some(v) = self.cast_of_unpacked_operand(expr, ctx_width, name, args) {
                    return v;
                }
                let inner_is_call =
                    matches!(args.get(1).map(|a| &a.kind), Some(ExprKind::Call(_)));
                // §6.24.1: a field of a struct parameter (`pt.DEPTH'(x)`) is
                // a SIZE cast, its value the operand's context width. Looked
                // up by its leaf (`DEPTH`) below it named nothing, and the
                // operand passed through at its self-determined width:
                // `pt.BHT_ARRAY_DEPTH'(en << addr)` in the VeeR branch
                // predictor shifted a 1-bit value and read 0.
                if let Some(w) = args.first().and_then(|a| self.member_cast_size(a)) {
                    let v = match args.get(1) {
                        Some(a) if !inner_is_call => self.eval_expr_ctx(a, w),
                        Some(a) => self.eval_expr(a),
                        None => Value::zero(w),
                    };
                    return v.resize_for_assign(w);
                }
                // §6.24.1: an integral target (typedef, enum, or a constant
                // size) is the operand's context width — see the type-cast
                // arm above.
                let target = args.first().and_then(|a| self.named_cast_key(a));
                let string_target = target
                    .as_deref()
                    .is_some_and(|name| self.named_cast_is_string(name));
                let ctx_w = if string_target {
                    0
                } else {
                    match target.as_deref() {
                        Some(nm) => {
                            if let Some(w) = self.scoped_typedef_width(nm) {
                                w
                            } else if let Some(dt) = self.module.typedef_types.get(nm) {
                                self.cast_context_width(dt)
                            } else if let Some(&w) = self.module.typedefs.get(nm) {
                                w.max(1)
                            } else if self.module.parameters.contains_key(nm)
                                || self.get_signal_value_by_name(nm).is_some()
                                || self.class_value_param_in_scope(nm)
                            {
                                self.eval_expr(&args[0]).to_u64().unwrap_or(32).max(1) as u32
                            } else {
                                // §8.25: a class type parameter.
                                self.bound_type_name_width(nm).unwrap_or(0)
                            }
                        }
                        None => 0,
                    }
                };
                // §10.8: a pattern operand takes the cast type.
                let typed = match (args.get(1), target.as_deref()) {
                    (Some(a), Some(nm)) if has_pattern(a) => {
                        match self.module.typedef_types.get(nm).cloned() {
                            Some(dt) => self.eval_in_packed_type(a, &dt),
                            None => None,
                        }
                    }
                    _ => None,
                };
                let mut inner_v = match (typed, args.get(1)) {
                    (Some(v), _) => v,
                    (None, Some(a)) if ctx_w > 0 && !inner_is_call => self.eval_expr_ctx(a, ctx_w),
                    (None, Some(a)) => self.eval_expr(a),
                    (None, None) => Value::zero(1),
                };
                // §6.24.1: a cast whose operand is a CALL returning a
                // dynamic array/queue packs the returned elements —
                // element 0 most significant, each sliced to the target's
                // per-element width (ivtest sv_darray_function). The
                // collection was recorded at the call's `return`; the
                // target width resolves from the cast's leaf name.
                if inner_is_call && self.pending_ret_collection.is_some() {
                    let leaf_w: Option<u32> = target.as_ref().and_then(|nm| {
                        self.module
                            .typedef_types
                            .get(nm)
                            .map(|t| {
                                super::elaborate::resolve_type_width(
                                    t,
                                    Some(&self.module.parameters),
                                    Some(&self.module.typedefs),
                                )
                            })
                            .or_else(|| self.module.typedefs.get(nm).copied())
                    });
                    if let Some(w) = leaf_w.filter(|&w| w > 0) {
                        let src = self.take_pending_ret_collection().unwrap();
                        if let Some(p) = self.pack_ret_collection(&src, w) {
                            inner_v = p;
                        }
                    }
                }
                if string_target {
                    return Self::sv_string_cast(&inner_v);
                }
                if let Some(nm) = target {
                    // (a) Full typedef (carries signedness / real-ness).
                    if let Some(dt) = self.module.typedef_types.get(&nm).cloned() {
                        if self.dt_is_real(&dt) {
                            return Value::from_f64(inner_v.to_f64());
                        }
                        // §6.24.1 cast to an UNPACKED ARRAY / QUEUE typedef
                        // (e.g. `bit_q_t'(stream)`, uvm_reg_map's byte-shift).
                        // `typedef_types` resolves the typedef to its base
                        // integral type (the queue's element), so the unpacked
                        // dims are visible only under the typedef NAME. The
                        // result is unpacked: keep the operand's
                        // self-determined PACKED width rather than collapsing
                        // to the element width, or all but one element are lost.
                        if self.type_is_unpacked_collection_name(&nm) {
                            let mut out = if inner_v.is_real {
                                Self::real_to_int(
                                    inner_v.to_f64(),
                                    self.cast_context_width(&dt).max(1),
                                )
                            } else {
                                inner_v
                            };
                            out.is_signed = super::elaborate::is_type_signed_resolved(
                                &dt,
                                &self.module.typedef_types,
                            );
                            return out;
                        }
                        // A parameterized-class-scoped target (`db::T`)
                        // is sized by the specialization its scope binds
                        // — see `scoped_typedef_width`.
                        let w = self.scoped_typedef_width(&nm).unwrap_or_else(|| {
                            super::elaborate::resolve_type_width(
                                &dt,
                                Some(&self.module.parameters),
                                Some(&self.module.typedefs),
                            )
                            .max(1)
                        });
                        let mut out = if inner_v.is_real {
                            Self::real_to_int(inner_v.to_f64(), w)
                        } else {
                            inner_v.resize(w)
                        };
                        // §6.24.1: a 2-state typedef target takes x/z as 0.
                        if super::elaborate::is_type_two_state_resolved(
                            &dt,
                            &self.module.typedef_types,
                        ) {
                            out = out.to_two_state();
                        }
                        out.is_signed = super::elaborate::is_type_signed_resolved(
                            &dt,
                            &self.module.typedef_types,
                        );
                        return out;
                    }
                    // (b) A typedef/enum known only by width (e.g. an enum
                    // typedef `state_e'(2)`) — resize to that width. Without
                    // this the enum name fell to the size-cast branch below
                    // and evaluated to 0.
                    if let Some(&w) = self.module.typedefs.get(&nm) {
                        let mut out = if inner_v.is_real {
                            Self::real_to_int(inner_v.to_f64(), w.max(1))
                        } else {
                            inner_v.resize(w.max(1))
                        };
                        out.is_signed = false;
                        return out;
                    }
                    // (c) SIZE cast: the identifier is a constant giving the
                    // width. Only when it actually names a parameter — an
                    // unknown identifier stays a pass-through (its old
                    // behaviour) rather than resizing to a garbage width.
                    if self.module.parameters.contains_key(&nm)
                        || self.get_signal_value_by_name(&nm).is_some()
                        || self.class_value_param_in_scope(&nm)
                    {
                        let n = self.eval_expr(&args[0]).to_u64().unwrap_or(32) as u32;
                        return inner_v.resize(n.max(1));
                    }
                    // (d) §8.25/§6.24.1: a class TYPE PARAMETER (`T'(v)`)
                    // casts to the type the active object or specialization
                    // binds to it.
                    if let Some(b) = self.resolve_type_param_binding(&nm)
                        && let Some(w) = self.concrete_type_width(b.trim())
                    {
                        let mut out = inner_v.resize(w.max(1));
                        out.is_signed = self.bound_type_is_signed(b.trim());
                        return out;
                    }
                }
                // Unknown cast target: pass the operand through unchanged.
                inner_v
            }
            "$shortrealtobits" => {
                let v = args
                    .first()
                    .map(|a| self.eval_expr(a))
                    .unwrap_or(Value::zero(32));
                let f = v.to_f64() as f32;
                Value::from_u64(f.to_bits() as u64, 32)
            }
            "$bitstoshortreal" => {
                let v = args
                    .first()
                    .map(|a| self.eval_expr(a))
                    .unwrap_or(Value::zero(32));
                let f = f32::from_bits(v.to_u64().unwrap_or(0) as u32);
                Value::from_f64(f as f64)
            }

            "$__xz_type_op" => {
                // §6.23 `type(expr_or_type)`: a canonical, distinct per-type
                // constant so equality/inequality comparisons fold correctly
                // (`type(bit[5:0]) != type(logic[5:0])` is true — two-state vs
                // four-state flow distinct keys). Resolve the operand to its
                // concrete DataType, then encode (kind, two-state, signed,
                // width) into a 64-bit fingerprint. Equal types resolve to
                // equal keys regardless of the spelling (the `SAMPLE` param vs
                // the `six_t` typedef both give `bit[5:0]`).
                let mut key: u64 = 0;
                if let Some(arg) = args.first() {
                    if let Some(ckey) = self.type_op_class_key(arg) {
                        key = ckey;
                    } else {
                        // Mix a self-referential TypeReference the shape
                        // `resolve_type_op_datatype` unboxes (§10.9).
                        let ty_ref = DataType::TypeReference {
                            name: Box::new(crate::ast::types::TypeName {
                                scopes: Vec::new(),
                                name: crate::ast::Identifier {
                                    name: "$__xz_type_op".to_string(),
                                    span: expr.span,
                                },
                                span: expr.span,
                                bound: Default::default(),
                            }),
                            dimensions: Vec::new(),
                            type_args: vec![arg.clone()],
                            span: expr.span,
                        };
                        let dt = self
                            .resolve_type_op_datatype(&ty_ref)
                            .or_else(|| match &arg.kind {
                                ExprKind::TypeLiteral(dt) => Some((**dt).clone()),
                                // §6.23: `type(my_t)` naming a typedef directly.
                                ExprKind::Ident(h)
                                    if h.root.is_none() && h.path.len() == 1 =>
                                {
                                    let nm = &h.path[0].name.name;
                                    self.module.typedef_types.get(nm.as_str()).cloned()
                                }
                                _ => None,
                            });
                        if let Some(dt) = dt {
                            // Fully expand typedef chains so `type(my_t)` and
                            // `type(bit [5:0])` resolve to the same concrete form.
                            let concrete = self.typedef_chain_scoped(&dt);
                            if let Some(ckey) = self.type_op_class_key_from_dt(concrete) {
                                key = ckey;
                            } else {
                                key = super::elaborate::type_op_key(
                                    concrete,
                                    &self.module.typedef_types,
                                );
                            }
                        }
                    }
                }
                Value::from_u64(key & 0x1_ffff_ffff_ffff, 53)
            }
            "$dimensions" | "$unpacked_dimensions" => {
                let unpacked_only = name == "$unpacked_dimensions";
                let n = args
                    .first()
                    .map_or(0, |arg| self.eval_dimensions_query(arg, unpacked_only));
                Self::signed_int32(n)
            }
            sn @ ("$left" | "$high" | "$right" | "$low" | "$size" | "$increment") => {
                let Some(arg) = args.first() else {
                    return Self::signed_x32();
                };
                let dim: usize = if let Some(d_expr) = args.get(1) {
                    match self.eval_expr(d_expr).to_i64() {
                        Some(d) if d >= 1 => d as usize,
                        _ => return Self::signed_x32(),
                    }
                } else {
                    1
                };
                self.eval_bound_query(sn, arg, dim)
            }
            "$get_randstate" => {
                // §18.13.4: the RNG state as an implementation-defined
                // string (16 hex digits here), round-trippable via
                // $set_randstate.
                Value::from_string(&self.process_rng(self.current_pid).to_state_string())
            }
            "$typename" | "$__xz_scoped_typename" => {
                // §20.6.1: a typed pattern has the type that prefixes it.
                if let Some(ExprKind::TypedPattern { ty, .. }) = args.first().map(|a| &a.kind) {
                    return Value::from_string(&self.typename_of_dt(ty));
                }
                if let Some(arg) = args.first() {
                    if let ExprKind::Ident(hier) = &arg.kind {
                        // IEEE 1800-2017 §20.6.1: $typename of a built-in
                        // type returns that type's name — $typename(int)
                        // is "int". A bare type keyword in a call argument
                        // parses as a single-segment Ident (see the
                        // §20.6.2 branch in parse_call_args).
                        if hier.path.len() == 1 {
                            let kw = hier.path[0].name.name.as_str();
                            if matches!(
                                kw,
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
                                    | "string"
                                    | "chandle"
                                    | "event"
                            ) {
                                // §6.12: `realtime` is `real`.
                                let kw = if kw == "realtime" { "real" } else { kw };
                                return Value::from_string(kw);
                            }
                        }
                    }
                    // §6.20.2: a typed parameter can be real, shortreal or
                    // integral independently of its initializer's type.
                    if let Some(t) = self.typename_parameter_text(arg, name == "$__xz_scoped_typename") {
                        return Value::from_string(&t);
                    }
                    // §20.6.1: an expression of type real — a real or time
                    // literal (§5.8: `1ns` is realtime), real arithmetic, a
                    // real-valued system or user function call.
                    if !matches!(arg.kind, ExprKind::Ident(_))
                        && (self.expr_is_real_static(arg) || self.call_returns_real(arg))
                    {
                        return Value::from_string("real");
                    }
                    // §20.6.1 / §11.6 / §11.8.1: an integral EXPRESSION names
                    // its self-determined type — the operand's own type
                    // when the result keeps its width, signedness and state
                    // (`i + 1` is `int`), else `bit`/`reg [signed][w-1:0]`.
                    // A selected variable, property or member (`a[1]`,
                    // `s.m`, `o.q[0]`) names its declared type.
                    if !matches!(&arg.kind, ExprKind::Ident(h)
                        if h.path.last().is_some_and(|sg| sg.selects.is_empty()))
                    {
                        if matches!(
                            &arg.kind,
                            ExprKind::Ident(_)
                                | ExprKind::MemberAccess(_)
                                | ExprKind::Index { .. }
                        ) && let Some(t) = self.typename_operand_text(arg)
                        {
                            return Value::from_string(&t);
                        }
                        if let Some(t) = self.typename_integral_expr(arg) {
                            return Value::from_string(&t.render());
                        }
                    }
                    // §20.6.1 / §25.9: a virtual-interface variable or class
                    // property (spelled out or through a typedef) names
                    // its interface type, `virtual bus_if[.mp] [#(...)]`.
                    if let Some(t) = self.vif_operand_typename(arg) {
                        return Value::from_string(&t);
                    }
                    // A Specialization expression given directly, e.g.
                    // $typename(foo#(bar#(xyz),88)) — IEEE 1800-2017 §21.7.
                    if let ExprKind::Specialization(bx_specialization1) = &arg.kind
                    {let (base, type_args_text) = (&bx_specialization1.base, &bx_specialization1.type_args_text);
                        let bn = self.expr_type_leaf_name(base);
                        let parts = self.typename_args_text_parts(type_args_text);
                        return Value::from_string(&self.class_typename_with_args(&bn, parts));
                    }
                    // A class property declared with a specialization.
                    if let Some(t) = self.prop_decl_class_typename(arg) {
                        return Value::from_string(&t);
                    }
                    // A class-typed variable: "class <name> #(<args>)".
                    if let Some((base, ta)) = self.class_declared_type_of(arg) {
                        return Value::from_string(&self.format_class_typename(&base, &ta));
                    }
                    if let Some(t) = self.class_operand_typename(arg) {
                        return Value::from_string(&t);
                    }
                    // §8.25: a bare TYPE PARAMETER of the active
                    // specialization (`$typename(T)` inside
                    // `ger#(type T)::do_it()`), resolved through the
                    // current spec to its CONCRETE bound type — not the
                    // literal param name. Pre-fix this fell through to the
                    // scalar-signal fallback and reported `logic` for a
                    // class type (`T=uvm_object`), hiding what the body
                    // actually specialized.
                    if let ExprKind::Ident(hier2) = &arg.kind {
                        if hier2.path.len() == 1 {
                            let tnp = &hier2.path[0].name.name;
                            if let Some(concrete) = self.resolve_type_param_binding(tnp) {
                                if concrete != *tnp {
                                    return Value::from_string(
                                        &self.typename_of_concrete(&concrete),
                                    );
                                }
                            }
                        }
                    }
                    if let Some(t) = self.typename_scoped_type(arg) {
                        return Value::from_string(&t);
                    }
                    // A bare `data_type` argument that names a TYPEDEF
                    // (`$typename(my_bits_t)`): per §20.6.1a the typedef
                    // resolves back to its built-in base, so "logic
                    // signed [15:0]" rather than the typedef name or a
                    // bare "logic".
                    if let ExprKind::Ident(hier_td) = &arg.kind {
                        if hier_td.path.len() == 1 && hier_td.path[0].selects.is_empty() {
                            let tdn = &hier_td.path[0].name.name;
                            // A typedef naming a class (or a specialization).
                            if let Some((b, sig)) = self.resolve_typedef_spec(tdn) {
                                return Value::from_string(
                                    &self.class_spec_typename(&b, Some(&sig)),
                                );
                            }
                            if let Some(c) =
                                self.resolve_simple_typedef_class(tdn).filter(|c| c != tdn)
                            {
                                return Value::from_string(&self.class_spec_typename(&c, None));
                            }
                            if self.module.typedef_types.contains_key(tdn)
                                || self.lookup_typedef_target(tdn).is_some()
                            {
                                if let Some(t) = self.typename_of_typedef_name(tdn) {
                                    return Value::from_string(&t);
                                }
                            }
                        }
                    }
                    // A bare class/covergroup type name, or a scalar signal.
                    if let ExprKind::Ident(hier) = &arg.kind {
                        if hier.path.len() == 1 {
                            let n = &hier.path[0].name.name;
                            if self.module.classes.contains_key(n)
                                || self.module.covergroups.contains_key(n.as_str())
                            {
                                return Value::from_string(&format!("class {}", n));
                            }
                        }
                        let leaf = hier.path.last().map(|s| s.name.name.as_str()).unwrap_or("");
                        // A signal or block-local var with a declared
                        // type: render it, so `logic [15:0] v` reports
                        // "logic [15:0]" (§20.6.1g preserves the range)
                        // instead of a bare "logic".
                        if let Some(t) = self.typename_operand_text(arg) {
                            return Value::from_string(&t);
                        }
                        // A var declared with a TYPEDEF'd type
                        // (`my_bits_t v1;`): render the typedef's base.
                        if let Some(tn) = self.var_typedef_types.get(leaf).cloned() {
                            if let Some(t) = self.typename_of_typedef_name(&tn) {
                                return Value::from_string(&t);
                            }
                        }
                        let name = self.resolve_hier_name(hier);
                        if self.signal_name_to_id.contains_key(name.as_ref()) {
                            return Value::from_string("logic");
                        }
                    }
                    // §20.6.1: a function/method CALL result takes its
                    // declared return type — `$typename(mklong())` is
                    // "longint" for `function longint mklong()`, and the
                    // builtin `weak_reference::get_id` likewise returns
                    // `longint`. `call_return_type` resolves both.
                    if let ExprKind::Call(bx_call4) = &arg.kind {
                        let ret = self.call_return_type(&bx_call4.func);
                        if let Some(ref ret) = ret
                            && matches!(
                                ret,
                                crate::ast::types::DataType::IntegerVector { .. }
                                    | crate::ast::types::DataType::IntegerAtom { .. }
                            )
                        {
                            return Value::from_string(&self.typename_of_dt(ret));
                        }
                    }
                }
                Value::from_string("logic")
            }
            "$isunbounded" => {
                if let Some(arg) = args.first() {
                    if let ExprKind::Dollar = &arg.kind {
                        return Value::from_u64(1, 1);
                    }
                    let v = self.eval_expr(arg);
                    // $ is stored as all-ones in the parameter's width
                    let all_ones = if v.width >= 64 {
                        u64::MAX
                    } else {
                        (1u64 << v.width) - 1
                    };
                    Value::from_u64(if v.to_u64() == Some(all_ones) { 1 } else { 0 }, 1)
                } else {
                    Value::zero(1)
                }
            }
            "$countbits" => {
                if args.len() >= 2 {
                    let v = self.eval_expr(&args[0]);
                    // Collect target bit values from remaining args
                    let mut targets = Vec::new();
                    for arg in &args[1..] {
                        if let ExprKind::Number(__n) = &arg.kind
                            && let NumberLiteral::UnbasedUnsized(c) = &**__n
                        {
                            targets.push(match c {
                                '0' => super::value::LogicBit::Zero,
                                '1' => super::value::LogicBit::One,
                                'x' | 'X' => super::value::LogicBit::X,
                                'z' | 'Z' => super::value::LogicBit::Z,
                                _ => super::value::LogicBit::One,
                            });
                        } else {
                            // §20.9: a control value like `1'bx`/`1'bz`/`1'b0`
                            // parses as a sized based literal (not
                            // UnbasedUnsized), so read the actual LSB LogicBit
                            // to preserve X/Z rather than collapsing via to_u64.
                            let cv = self.eval_expr(arg);
                            targets.push(cv.get_bit(0));
                        }
                    }
                    let mut count = 0u64;
                    for i in 0..v.width as usize {
                        let b = v.get_bit(i);
                        if targets.contains(&b) {
                            count += 1;
                        }
                    }
                    Value::from_u64(count, 32)
                } else {
                    Value::zero(32)
                }
            }
            "$countones" => {
                let v = args
                    .first()
                    .map(|a| self.eval_expr(a))
                    .unwrap_or(Value::zero(32));
                let mut count = 0u64;
                for i in 0..v.width as usize {
                    if v.get_bit(i) == super::value::LogicBit::One {
                        count += 1;
                    }
                }
                Value::from_u64(count, 32)
            }
            "$onehot" => {
                let v = args
                    .first()
                    .map(|a| self.eval_expr(a))
                    .unwrap_or(Value::zero(32));
                let mut count = 0u64;
                for i in 0..v.width as usize {
                    if v.get_bit(i) == super::value::LogicBit::One {
                        count += 1;
                    }
                }
                Value::from_u64(if count == 1 { 1 } else { 0 }, 1)
            }
            "$onehot0" => {
                let v = args
                    .first()
                    .map(|a| self.eval_expr(a))
                    .unwrap_or(Value::zero(32));
                let mut count = 0u64;
                for i in 0..v.width as usize {
                    if v.get_bit(i) == super::value::LogicBit::One {
                        count += 1;
                    }
                }
                Value::from_u64(if count <= 1 { 1 } else { 0 }, 1)
            }
            "$sscanf" => {
                let n = self.sscanf_impl(args);
                let mut v = Value::from_u64(n as u32 as u64, 32);
                v.is_signed = true;
                v
            }
            // §20.14 (#1839): `$countdrivers(net, …)` inspects the net's
            // resolved drivers (continuous assigns + `$__wres*` trees +
            // retained `comb_writer_counts`), populates optional output args,
            // and returns 1 when more than one active 0/1/x driver exists.
            "$countdrivers" => self.eval_countdrivers(args),
            // Annex D.3: the pattern in a memory element.
            "$getpattern" => match args.as_slice() {
                [element] => self.eval_expr(element),
                _ => Value::new(1),
            },
            // §20.15 `$q_full(q_id, status)`: system FUNCTION returning 0/1
            // and writing the status code to its second argument.
            "$q_full" => {
                let (full, status) = self.q_full_impl(args);
                self.assign_q_status(args, 1, status);
                Value::from_u64(full as u64, 32)
            }
            // §20.17.1 `$system` as a FUNCTION: returns the host shell
            // exit status (int). With no argument calls system(NULL).
            "$system" => Value::from_u64(self.system_impl(args) as u64, 32),
            // §20.17.2 `$stacktrace` as a FUNCTION: returns the call-stack
            // text as a string. Content is implementation-defined (20.17.2).
            "$stacktrace" => Value::from_string(&self.stacktrace_text()),
            // A `$name` a VPI module registered as a system FUNCTION.
            // Checked last so a builtin always wins.
            _ if self.vpi_systf_is_func(name) => {
                self.vpi_call_systf(name, args, expr.span).unwrap_or_else(|| Value::zero(32))
            }
            // §16.9.3 / §16.5.1 `$sampled(e)`: the sampled value of `e` in
            // the current time slot — its value as of the Preponed region,
            // before any active/NBA update of the slot. Where the evaluator
            // runs after a same-slot update (e.g. a concurrent assertion's
            // action block, which runs in the reactive region), the live
            // signal is newer, so swap in the Preponed snapshot of the
            // operand's signals, evaluate against those, then restore the
            // live values. Signals with no snapshot fall back to live.
            "$sampled" => {
                let a = args.first().cloned();
                // A whole unpacked array is all its cells, as for `$past`
                // (`whole_array_cells`).
                let cells = a.as_ref().and_then(|e| self.whole_array_cells(e));
                let a = cells.as_ref().map(|(e, _)| e.clone()).or(a);
                match a {
                    Some(e) => {
                        let mut ids = Vec::new();
                        let mut names = Vec::new();
                        self.collect_sva_signal_ids(&e, &mut ids);
                        ids.extend(cells.iter().flat_map(|(_, c)| c.iter().copied()));
                        ids.sort_unstable();
                        ids.dedup();
                        let index_saved = self.install_preponed(&ids);
                        // §16.5.1: an element of an unpacked array has no
                        // "signal id" through collect_sva_signal_ids, but its
                        // Preponed sample lives at the cell's id in
                        // `sva_preponed` (or in `sva_preponed_names` for
                        // dynamic arrays, queues, and associative arrays).
                        self.sva_cells_with_names(&e, &mut ids, &mut names);
                        if self.proc_sampled {
                            self.block_static_names(&e, &mut names);
                        }
                        let mut statics = Vec::new();
                        self.sampled_static_names(&e, &mut statics);
                        self.sample_statics_from_now(&statics, e.span);
                        names.append(&mut statics);
                        ids.sort_unstable();
                        ids.dedup();
                        names.sort_unstable();
                        names.dedup();
                        let saved = self.install_preponed(&ids);
                        let saved_names = self.install_preponed_names(&names);
                        let v = self.eval_expr(&e);
                        self.restore_preponed_names(saved_names);
                        self.restore_preponed(saved);
                        self.restore_preponed(index_saved);
                        v
                    }
                    None => Value::zero(32),
                }
            }
            // §40.3.2.3 cbUnresolvedSystf may register the name.
            _ if self.vpi_cb_mask != 0
                && self.vpi_resolve_unknown_systf(name)
                && self.vpi_systf_is_func(name) =>
            {
                self.vpi_call_systf(name, args, expr.span).unwrap_or_else(|| Value::zero(32))
            }
            _ => {
                self.warn_unknown_system_task(name, args);
                Value::zero(32)
            }
        }
    }

    #[inline]
    fn signed_int32(v: i64) -> Value {
        let mut rv = Value::from_u64((v as u64) & 0xFFFF_FFFF, 32);
        rv.is_signed = true;
        rv
    }

    #[inline]
    fn signed_x32() -> Value {
        let mut xv = Value::new(32);
        xv.is_signed = true;
        xv
    }

    fn hash_class_type_key(canonical_class: &str) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in canonical_class.bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x1000_0000_01b3);
        }
        (7u64 << 44) | (h & 0x0f_ffff_ffff)
    }

    /// Canonical 53-bit `$__xz_type_op` fingerprint when `arg` denotes a class,
    /// specialization, `this`, or class-scoped typedef (including `typedef
    /// type(this) self_t`). Returns `None` for non-class operands.
    fn type_op_class_key(&self, arg: &Expression) -> Option<u64> {
        match &arg.kind {
            ExprKind::Paren(inner) => self.type_op_class_key(inner),
            ExprKind::This => {
                // §6.23 / §8.11: `this` has the lexical enclosing class type
                // (and active specialization if parameterized), not the
                // dynamic derived class.
                let cls = self.class_context_stack.last().and_then(|c| c.as_deref())?;
                let spec_sig = self
                    .current_spec
                    .as_ref()
                    .filter(|(b, s)| !s.is_empty() && self.class_names_alias(b, cls))
                    .map(|(_, s)| self.canonicalize_spec_sig(cls, s))
                    .or_else(|| {
                        self.this_stack
                            .last()
                            .copied()
                            .flatten()
                            .and_then(|h| self.heap.get(h).and_then(|o| o.as_ref()))
                            .and_then(|i| i.spec())
                            .filter(|(b, s)| !s.is_empty() && self.class_names_alias(b, cls))
                            .map(|(_, s)| self.canonicalize_spec_sig(cls, &s))
                    });
                let key = match spec_sig {
                    Some(s) if !s.is_empty() => format!("{cls}#({s})"),
                    _ => cls.to_string(),
                };
                Some(Self::hash_class_type_key(&key))
            }
            ExprKind::Specialization(spec) => {
                let base = Self::class_scope_chain(&spec.base)?;
                let (cls, _) = self.resolve_class_scope_prefix(&base)?;
                let sig = self.canonicalize_spec_sig(&cls, &spec.type_args_text);
                let key = if sig.is_empty() {
                    cls
                } else {
                    format!("{cls}#({sig})")
                };
                Some(Self::hash_class_type_key(&key))
            }
            ExprKind::Ident(h) if h.root.is_none() && h.path.len() == 1 && h.path[0].selects.is_empty() => {
                let nm = h.path[0].name.name.as_str();
                if self.local_stack.last().is_some_and(|l| l.contains_key(nm))
                    || self.signal_name_to_id.contains_key(nm)
                    || self.sig_contains_key(nm)
                {
                    return None;
                }
                if let Some(bound) = self.resolve_type_param_binding(nm) {
                    if let Some((cls, sig)) = self.extract_spec_from_string(&bound) {
                        let csig = self.canonicalize_spec_sig(&cls, &sig);
                        let key = if csig.is_empty() { cls } else { format!("{cls}#({csig})") };
                        return Some(Self::hash_class_type_key(&key));
                    }
                    if self.module.classes.contains_key(&bound) {
                        return Some(Self::hash_class_type_key(&bound));
                    }
                }
                if self.module.classes.contains_key(nm) {
                    return Some(Self::hash_class_type_key(nm));
                }
                None
            }
            _ => {
                if let Some(qname) =
                    crate::compiler::packed_assignment_pattern_plan::scoped_name_key(arg)
                {
                    let mut parts: Vec<&str> = qname.split("::").collect();
                    if let Some(leaf) = parts.pop() {
                        let tn = crate::ast::types::TypeName {
                            scopes: parts
                                .iter()
                                .map(|s| crate::ast::types::TypeScope {
                                    name: crate::ast::Identifier {
                                        name: (*s).to_string(),
                                        span: arg.span,
                                    },
                                    type_args: Vec::new(),
                                })
                                .collect(),
                            name: crate::ast::Identifier {
                                name: leaf.to_string(),
                                span: arg.span,
                            },
                            span: arg.span,
                            bound: Default::default(),
                        };
                        if let Some(dt) = self.class_scope_typedef_target(&tn) {
                            let resolved = self.typedef_chain_scoped(dt);
                            if let DataType::TypeReference { name, type_args, .. } = resolved
                                && name.name.name == "$__xz_type_op"
                                && type_args.len() == 1
                                && matches!(type_args[0].kind, ExprKind::This)
                                && let Some(link) = parts.last()
                                && let Some((cls, _)) = self.resolve_class_scope_prefix(link)
                            {
                                return Some(Self::hash_class_type_key(&cls));
                            }
                            return self.type_op_class_key_from_dt(resolved);
                        }
                    }
                }
                None
            }
        }
    }

    fn type_op_class_key_from_dt(&self, dt: &DataType) -> Option<u64> {
        let DataType::TypeReference { name, dimensions, type_args, .. } = dt else {
            return None;
        };
        if !dimensions.is_empty() {
            return None;
        }
        let q = name.qualified();
        let (cls, _) = self.resolve_class_scope_prefix(&q)?;
        if type_args.is_empty() {
            Some(Self::hash_class_type_key(&cls))
        } else {
            let frags: Vec<String> = type_args
                .iter()
                .filter_map(|e| self.expr_to_spec_fragment(e))
                .collect();
            let raw = frags.join(",");
            let sig = self.canonicalize_spec_sig(&cls, &raw);
            let key = if sig.is_empty() { cls } else { format!("{cls}#({sig})") };
            Some(Self::hash_class_type_key(&key))
        }
    }

    fn unwrap_type_op(mut arg: &Expression) -> &Expression {
        loop {
            match &arg.kind {
                ExprKind::Paren(inner) => arg = inner,
                ExprKind::SystemCall(bx_system_call)
                    if bx_system_call.name == "$__xz_type_op" && bx_system_call.args.len() == 1 =>
                {let (_name, args) = (&bx_system_call.name, &bx_system_call.args);
                    arg = &args[0];
                }
                _ => return arg,
            }
        }
    }

    /// §20.7, §23.9: find a bare select-free identifier bound in the running
    /// subroutine's active frames (including enclosing frames of the same
    /// subroutine for nested `begin ... end` blocks, without escaping past
    /// `method_local_base` into a caller), returning `(name, frame_index, val)`.
    fn active_frame_bare_local<'e>(
        &self,
        hier: &'e HierarchicalIdentifier,
    ) -> Option<(&'e str, usize, &Value)> {
        if hier.path.len() != 1 || !hier.path[0].selects.is_empty() || hier.root.is_some() {
            return None;
        }
        let name = hier.path[0].name.name.as_str();
        let base = self.method_local_base.last().copied().unwrap_or(0);
        let frames = self.local_stack.get(base..).unwrap_or(&[]);
        frames
            .iter()
            .enumerate()
            .rev()
            .find_map(|(rel, f)| f.get(name).map(|v| (name, base + rel, v)))
    }

    /// §20.7, §23.9: a bare subroutine formal or local scalar/packed vector
    /// without a local collection rename at or inside the winning frame must
    /// be queried directly from its frame binding instead of module tables
    /// keyed by the same bare name.
    fn frame_scalar_query_binding<'e>(&self, arg: &'e Expression) -> Option<(&'e str, &Value)> {
        let ExprKind::Ident(hier) = &arg.kind else {
            return None;
        };
        let (name, win_idx, val) = self.active_frame_bare_local(hier)?;
        if self
            .local_dyn
            .get(win_idx..)
            .unwrap_or(&[])
            .iter()
            .rev()
            .any(|frame| frame.iter().any(|(bare, _)| bare == name))
        {
            return None;
        }
        Some((name, val))
    }

    pub(super) fn resolve_query_var_name<'e>(
        &mut self,
        arg: &'e Expression,
    ) -> Option<std::borrow::Cow<'e, str>> {
        let mut aname: Option<std::borrow::Cow<'e, str>> = None;
        if let Some((name, _)) = self.frame_scalar_query_binding(arg) {
            return Some(std::borrow::Cow::Borrowed(name));
        }
        if let ExprKind::Ident(hier) = &arg.kind {
            let mut n = self.resolve_hier_name(hier);
            if !self.has_fixed_array_dims(&n) && self.coll_shape_of(&n).is_none() {
                if let Some(scoped) = self.instance_assoc_member(&n)
                    && (self.has_fixed_array_dims(&scoped)
                        || self.coll_shape_of(&scoped).is_some()
                        || self.has_assoc_entry(&scoped)
                        || self.has_dynamic_array(&scoped))
                {
                    n = std::borrow::Cow::Owned(scoped);
                } else if !self.has_array_entry(&*n)
                    && let Some(k) = self.static_fixed_key_from_hier(hier)
                {
                    n = std::borrow::Cow::Owned(k);
                }
            }
            aname = Some(n);
        }
        if aname.as_deref().is_none_or(|n| {
            !self.has_fixed_array_dims(n) && self.coll_shape_of(n).is_none()
        }) && let Some(scoped) = self.handle_member_array_name(arg)
        {
            aname = Some(std::borrow::Cow::Owned(scoped));
        }
        if aname.as_deref().is_none_or(|n| {
            !self.has_fixed_array_dims(n) && self.coll_shape_of(n).is_none()
        }) && let Some(nm) = self
            .array_operand_name(arg)
            .filter(|n| self.has_fixed_array_dims(n) || self.coll_shape_of(n).is_some())
        {
            aname = Some(std::borrow::Cow::Owned(nm));
        }
        // §8.9, §20.7: a multidimensional static array reached through a
        // handle (`h.m`) has a store that `array_operand_name` does not name.
        if aname.as_deref().is_none_or(|n| {
            !self.has_fixed_array_dims(n) && self.coll_shape_of(n).is_none()
        }) && let Some(nm) = self
            .expr_assoc_name(arg)
            .filter(|n| self.has_fixed_array_dims(n))
        {
            aname = Some(std::borrow::Cow::Owned(nm));
        }
        aname
    }

    fn packed_dims_for_name(&self, aname: &str) -> usize {
        if let Some(pd) = self.module.packed_full_dims.get(aname) {
            return pd.len();
        }
        if let Some(pd) = self.module.packed_full_dims.get(aname) {
            return pd.len();
        }
        if self.real_signals.contains(aname)
            || self.unpacked_struct_sens.contains_key(aname)
        {
            return 0;
        }
        if self.module.string_signals.contains(aname) {
            return 1;
        }
        if let Some(dt) = self.module.var_decl_types.get(aname) {
            let mut total = 0usize;
            let mut cur = dt;
            let mut seen_resolved = true;
            for _ in 0..32 {
                match cur {
                    crate::ast::types::DataType::Simple {
                        kind: crate::ast::types::SimpleType::String,
                        ..
                    } => return total + 1,
                    crate::ast::types::DataType::IntegerAtom { .. } => return total + 1,
                    crate::ast::types::DataType::IntegerVector { dimensions, .. }
                    | crate::ast::types::DataType::Implicit { dimensions, .. } => {
                        return total + dimensions.len();
                    }
                    crate::ast::types::DataType::Real { .. }
                    | crate::ast::types::DataType::Enum(_)
                    | crate::ast::types::DataType::Simple { .. }
                    | crate::ast::types::DataType::Void(_)
                    | crate::ast::types::DataType::Interface { .. } => return total,
                    crate::ast::types::DataType::Struct(su) => {
                        return total + if su.packed { su.dimensions.len() } else { 0 };
                    }
                    crate::ast::types::DataType::TypeReference {
                        name, dimensions, ..
                    } => {
                        total += dimensions.len();
                        if let Some(next) = self.module.typedef_types.get(&name.name.name) {
                            cur = next;
                        } else {
                            seen_resolved = false;
                            break;
                        }
                    }
                }
            }
            if seen_resolved || total > 0 {
                return total;
            }
        }
        let elem_w = self.array_bounds_opt(aname)
            .map(|(_, _, w)| w)
            .or_else(|| self.array_2d_opt(aname).map(|(_, _, w)| w))
            .or_else(|| self.array_nd_opt(aname).map(|(_, w)| w))
            .or_else(|| {
                self.signal_name_to_id
                    .get(aname)
                    .map(|&id| self.signal_widths[id])
            })
            .or_else(|| self.lookup_signal_width(aname))
            .unwrap_or(0);
        usize::from(elem_w > 1)
    }

    fn eval_assoc_dim_query(&self, sn: &str, an: &str) -> Value {
        if sn == "$size" {
            let count = if let Some(table) = self.assoc_table(an)
                && !table.entries.is_empty()
            {
                table.entries.len() as u64
            } else {
                self.assoc_top_level_keys_shared(an).len() as u64
            };
            return Self::int_count(count);
        }
        if self.is_string_keyed_array(an) {
            return Self::signed_x32();
        }
        match sn {
            "$left" => Self::signed_int32(0),
            "$increment" => Self::signed_int32(-1),
            "$right" => {
                let max_val: i64 = match self.assoc_index_width_for(an) {
                    Some((w, true)) => {
                        if w >= 32 {
                            i32::MAX as i64
                        } else {
                            (1i64 << (w - 1)) - 1
                        }
                    }
                    Some((w, false)) => {
                        if w >= 32 {
                            u32::MAX as i64
                        } else {
                            (1i64 << w) - 1
                        }
                    }
                    None => i32::MAX as i64,
                };
                Self::signed_int32(max_val)
            }
            "$low" | "$high" => {
                if let Some(table) = self.assoc_table(an)
                    && !table.entries.is_empty()
                {
                    let key = if sn == "$low" {
                        table.entries.keys().next()
                    } else {
                        table.entries.keys().next_back()
                    };
                    let val = match key {
                        Some(super::assoc_store::AssocKey::Int64(v)) => Some(*v),
                        Some(super::assoc_store::AssocKey::UInt64(u)) => Some(*u as i64),
                        Some(super::assoc_store::AssocKey::WideUnsigned(w)) => {
                            Some(w.first().copied().unwrap_or(0) as i64)
                        }
                        Some(super::assoc_store::AssocKey::WideSigned { words, .. }) => {
                            Some(words.first().copied().unwrap_or(0) as i64)
                        }
                        _ => None,
                    };
                    return val.map_or_else(Self::signed_x32, Self::signed_int32);
                }
                let keys = self.assoc_top_level_keys_shared(an);
                let raw = if sn == "$low" {
                    keys.first()
                } else {
                    keys.last()
                };
                match raw.and_then(|s| s.parse::<i128>().ok()) {
                    Some(v) => Self::signed_int32(v as i64),
                    None => Self::signed_x32(),
                }
            }
            _ => Self::signed_x32(),
        }
    }

    fn eval_dimensions_query(&mut self, raw_arg: &Expression, unpacked_only: bool) -> i64 {
        let arg = Self::unwrap_type_op(raw_arg);
        // §8.25, §20.7: `p#(3)::SQ` is that specialization's array.
        if let Some((spec, flat)) = self.spec_static_nd_chain(arg) {
            let saved = match spec {
                Some(spec) => std::mem::replace(&mut self.current_spec, Some(spec)),
                None => self.current_spec.clone(),
            };
            let n = self.eval_dimensions_query(&flat, unpacked_only);
            self.current_spec = saved;
            return n;
        }
        if self.unpacked_slice_bounds(arg).is_some()
            && let ExprKind::RangeSelect(bx_range_select8) = &arg.kind
        {let base = &bx_range_select8.expr;
            return self.eval_dimensions_query(base, unpacked_only);
        }
        if let Some(q) = self.type_query_operand(arg) {
            return if unpacked_only {
                q.unpacked as i64
            } else {
                (q.dims.len() + usize::from(q.is_string)) as i64
            };
        }
        if let Some((base, k)) = Self::peel_index_selects(arg) {
            let base_unpacked = self.eval_dimensions_query(&base, true) as usize;
            if unpacked_only {
                return base_unpacked.saturating_sub(k) as i64;
            }
            if k <= base_unpacked {
                let base_total = self.eval_dimensions_query(&base, false) as usize;
                return base_total.saturating_sub(k) as i64;
            }
            if !self.query_base_is_collection(&base)
                && !(base_unpacked == 0 && self.expr_is_string_valued(&base))
            {
                let base_total = self.eval_dimensions_query(&base, false) as usize;
                return base_total.saturating_sub(k) as i64;
            }
            if base_unpacked == 0 && self.expr_is_string_valued(&base) {
                return 1;
            }
        }
        if let Some((name, val)) = self.frame_scalar_query_binding(arg) {
            if let Some(t) = self.local_typedef_type_of_ref(name)
                && let Some(dt) = self.module.typedef_types.get(t)
            {
                let q = super::elaborate::type_query_dims_of(
                    dt,
                    Some(&self.module.parameters),
                    Some(&self.module.typedefs),
                    Some(&self.module.typedef_types),
                );
                return if unpacked_only {
                    q.unpacked as i64
                } else {
                    (q.dims.len() + usize::from(q.is_string)) as i64
                };
            }
            if unpacked_only {
                return 0;
            }
            if self.frame_name_is_string(name) {
                return 1;
            }
            if val.is_real {
                return 0;
            }
            if let Some(pd) = self.module.packed_full_dims.get(name) {
                return pd.len() as i64;
            }
            return i64::from(val.width > 1);
        }
        if let Some(q) = self
            .query_operand_decl_dims(arg)
            .or_else(|| self.query_elem_member_decl_dims(arg))
        {
            return if unpacked_only {
                q.unpacked as i64
            } else {
                (q.dims.len() + usize::from(q.is_string)) as i64
            };
        }
        if let Some(an) = self.assoc_operand_name(arg) {
            let u = self.unpacked_dim_count(&an).max(1);
            if unpacked_only {
                return u as i64;
            }
            let p = self.packed_dims_for_name(&an);
            return (u + p) as i64;
        }
        if let Some(aname) = self.resolve_query_var_name(arg) {
            let u = self.unpacked_dim_count(&aname);
            if unpacked_only {
                return u as i64;
            }
            let p = self.packed_dims_for_name(&aname);
            return (u + p) as i64;
        }
        if unpacked_only {
            return 0;
        }
        if self.expr_is_string_valued(arg) || matches!(arg.kind, ExprKind::RangeSelect(_)) {
            return 1;
        }
        let w = self.eval_expr(arg).width;
        i64::from(w > 1)
    }

    fn fixed_collection_bound_query(
        &self,
        sn: &str,
        name: &str,
        index: usize,
        (lo, hi): (i64, i64),
    ) -> Value {
        // §20.7: collection shapes normalize bounds for index checks.
        // The declared range supplies the direction for the query.
        let (left, right) = self
            .unpacked_decl_dims_opt(name)
            .and_then(|bounds| bounds.get(index))
            .copied()
            .filter(|&(left, right)| (left.min(right), left.max(right)) == (lo, hi))
            .unwrap_or((lo, hi));
        let result = match sn {
            "$left" => left,
            "$right" => right,
            "$low" => lo,
            "$high" => hi,
            "$size" => hi - lo + 1,
            "$increment" => {
                if left >= right { 1 } else { -1 }
            }
            _ => 0,
        };
        Self::signed_int32(result)
    }

    /// §20.7: the packed dimensions of one element of the class property
    /// collection `base` (`h.q` of `logic [3:0][7:0] q[$]`).
    fn class_coll_elem_query_dims(
        &mut self,
        base: &Expression,
    ) -> Option<super::elaborate::TypeQueryDims> {
        let name = match self.assoc_operand_name(base) {
            Some(name) => name,
            None => self.array_operand_name(base)?,
        };
        let (handle, prop) = name.split_once('#')?;
        let dims = self.class_prop_elem_packed_dims(handle.parse().ok()?, prop)?;
        Some(super::elaborate::TypeQueryDims {
            dims,
            unpacked: 0,
            whole: None,
            is_string: false,
        })
    }

    pub(super) fn eval_bound_query(&mut self, sn: &str, raw_arg: &Expression, dim: usize) -> Value {
        let arg = Self::unwrap_type_op(raw_arg);
        // §8.25, §20.7: `p#(3)::SQ` is that specialization's array.
        if let Some((spec, flat)) = self.spec_static_nd_chain(arg) {
            let saved = match spec {
                Some(spec) => std::mem::replace(&mut self.current_spec, Some(spec)),
                None => self.current_spec.clone(),
            };
            let v = self.eval_bound_query(sn, &flat, dim);
            self.current_spec = saved;
            return v;
        }
        if let Some((sl, sr)) = self.unpacked_slice_bounds(arg) {
            if dim == 1 {
                let (lo, hi) = (sl.min(sr), sl.max(sr));
                let result = match sn {
                    "$left" => sl,
                    "$right" => sr,
                    "$low" => lo,
                    "$high" => hi,
                    "$size" => hi - lo + 1,
                    "$increment" => if sl >= sr { 1 } else { -1 },
                    _ => 0,
                };
                return Self::signed_int32(result);
            } else if let ExprKind::RangeSelect(bx_range_select9) = &arg.kind {let base = &bx_range_select9.expr;
                return self.eval_bound_query(sn, base, dim);
            }
        }
        if let Some(q) = self.type_query_operand(arg) {
            return Self::type_query_value(sn, &q, dim);
        }
        if let Some((base, k)) = Self::peel_index_selects(arg) {
            let base_coll_dim = if let Some(bname) = self.resolve_query_var_name(&base)
                && let Some(shape) = self.coll_shape_of(&bname).cloned()
            {
                Some((bname.into_owned(), shape))
            } else {
                None
            };
            if let Some((bname, shape)) = base_coll_dim {
                let target_idx = k + dim - 1;
                if target_idx < shape.dims.len() {
                    match &shape.dims[target_idx] {
                        Dim::Fixed(Some(bounds)) => {
                            return self.fixed_collection_bound_query(
                                sn, &bname, target_idx, *bounds,
                            );
                        }
                        Dim::Dyn | Dim::Queue => {
                            if dim == 1 {
                                let row = self
                                    .coll_elem_expr_key(arg)
                                    .or_else(|| self.array_operand_name(arg))
                                    .or_else(|| self.flat_member_name(arg))
                                    .unwrap_or_default();
                                let sz = if row.is_empty() {
                                    0
                                } else {
                                    self.get_queue_size(&row)
                                };
                                return Self::dynamic_query_result(sn, sz);
                            }
                            return Self::signed_x32();
                        }
                        Dim::Assoc(_) => {
                            if dim == 1 {
                                let row = self
                                    .coll_elem_expr_key(arg)
                                    .or_else(|| self.array_operand_name(arg))
                                    .or_else(|| self.flat_member_name(arg))
                                    .unwrap_or_default();
                                return if row.is_empty() {
                                    Self::signed_x32()
                                } else {
                                    self.eval_assoc_dim_query(sn, &row)
                                };
                            }
                            return Self::signed_x32();
                        }
                        Dim::Fixed(None) => return Self::signed_x32(),
                    }
                } else {
                    return self.eval_bound_query(sn, &base, dim + k);
                }
            }
            let base_unpacked = self.eval_dimensions_query(&base, true) as usize;
            if k < base_unpacked {
                return self.eval_bound_query(sn, &base, dim + k);
            }
            if !self.query_base_is_collection(&base) {
                let base_total = self.eval_dimensions_query(&base, false) as usize;
                // An element of a string array is a string: its bounds are
                // those of its current value, below.
                let string_elem = k == base_unpacked && self.expr_is_string_valued(arg);
                if k < base_total && !string_elem {
                    return self.eval_bound_query(sn, &base, dim + k);
                }
                if !string_elem && !(base_unpacked == 0 && self.expr_is_string_valued(&base)) {
                    return Self::signed_x32();
                }
            } else if base_unpacked > 0
                && self.assoc_operand_name(arg).is_none()
                && self.array_operand_name(arg).is_none()
                && !self.expr_is_string_valued(arg)
            {
                // §20.7: an element of a queue, dynamic or associative array
                // has the packed dimensions its declaration gives it.
                let p_dim = dim + k - base_unpacked;
                if let Some(q) = self.class_coll_elem_query_dims(&base) {
                    return Self::type_query_value(sn, &q, p_dim);
                }
                if k < self.eval_dimensions_query(&base, false) as usize {
                    return self.eval_bound_query(sn, &base, dim + k);
                }
            }
        }
        if let Some((name, val)) = self.frame_scalar_query_binding(arg) {
            if let Some(t) = self.local_typedef_type_of_ref(name)
                && let Some(dt) = self.module.typedef_types.get(t)
            {
                let q = super::elaborate::type_query_dims_of(
                    dt,
                    Some(&self.module.parameters),
                    Some(&self.module.typedefs),
                    Some(&self.module.typedef_types),
                );
                return Self::type_query_value(sn, &q, dim);
            }
            if self.frame_name_is_string(name) {
                return if dim == 1 {
                    let len = val.sv_string_bytes().len() as u64;
                    Self::dynamic_query_result(sn, len)
                } else {
                    Self::signed_x32()
                };
            }
            if val.is_real {
                return Self::signed_x32();
            }
            if let Some(pd) = self.module.packed_full_dims.get(name) {
                let q = super::elaborate::TypeQueryDims {
                    dims: pd.to_vec(),
                    unpacked: 0,
                    whole: None,
                    is_string: false,
                };
                return Self::type_query_value(sn, &q, dim);
            }
            if dim != 1 || val.width <= 1 {
                return Self::signed_x32();
            }
            let result = match sn {
                "$left" | "$high" => val.width as i64 - 1,
                "$right" | "$low" => 0,
                "$size" => val.width as i64,
                "$increment" => 1,
                _ => 0,
            };
            return Self::signed_int32(result);
        }
        if dim == 1 {
            if let Some(an) = self.assoc_operand_name(arg) {
                return self.eval_assoc_dim_query(sn, &an);
            }
            if let Some(nm) = self.array_operand_name(arg)
                && self.has_dynamic_array(&nm)
            {
                let size = self.get_queue_size(&nm);
                return Self::dynamic_query_result(sn, size);
            }
            if self.expr_is_string_valued(arg) {
                let mut is_array = false;
                if let ExprKind::Ident(h) = &arg.kind {
                    let rname = self.resolve_hier_name(h);
                    is_array = self
                        .instance_assoc_member(&rname)
                        .map_or_else(
                            || {
                                self.has_fixed_array_dims(&rname)
                                    || self.has_dynamic_array(&*rname)
                                    || self.has_assoc_entry(&*rname)
                            },
                            |s| {
                                self.has_fixed_array_dims(&s)
                                    || self.has_dynamic_array(&s)
                                    || self.has_assoc_entry(&s)
                            },
                        );
                }
                // §20.7: a string array reached through a handle or class
                // scope (`h.s`, `C::s`) is an array, not one string.
                if !is_array && self.eval_dimensions_query(arg, true) == 0 {
                    let len = self.eval_expr(arg).sv_string_bytes().len() as u64;
                    return Self::dynamic_query_result(sn, len);
                }
            }
        }
        if dim == 1
            && matches!(&arg.kind, ExprKind::MemberAccess(__z)
                if matches!(&__z.expr.kind, ExprKind::Specialization(_)))
            && let Some(store) = self.array_operand_name(arg)
            && let Some(bounds) = self.unpacked_decl_dims_opt(&store)
            && let Some(&(left, right)) = bounds.first()
        {
            let dims = super::elaborate::TypeQueryDims {
                dims: vec![(left, right)],
                unpacked: 1,
                whole: None,
                is_string: false,
            };
            return Self::type_query_value(sn, &dims, dim);
        }
        if let Some(rv) = self.member_array_query(sn, arg, dim) {
            return rv;
        }
        if dim == 1
            && let Some(c) = self.resolve_class_scope_array_const(arg)
        {
            let size = (c.hi - c.lo + 1).max(0) as u64;
            let result = match sn {
                "$left" => c.left,
                "$right" => c.right,
                "$high" => c.hi,
                "$low" => c.lo,
                "$size" => size as i64,
                "$increment" => if c.left >= c.right { 1 } else { -1 },
                _ => 0,
            };
            return Self::signed_int32(result);
        }
        if let Some(aname) = self.resolve_query_var_name(arg) {
            let aname = aname.as_ref();
            if let Some(shape) = self.coll_shape_of(aname).cloned() {
                if dim <= shape.dims.len() {
                    let unresolved_fixed = matches!(shape.dims[dim - 1], Dim::Fixed(None))
                        && self.extra_fixed_dims_for(aname).is_some();
                    if !unresolved_fixed {
                        return match &shape.dims[dim - 1] {
                            Dim::Fixed(Some(bounds)) => {
                                self.fixed_collection_bound_query(sn, aname, dim - 1, *bounds)
                            }
                            Dim::Dyn | Dim::Queue => {
                                if dim == 1 {
                                    Self::dynamic_query_result(sn, self.get_queue_size(aname))
                                } else {
                                    Self::signed_x32()
                                }
                            }
                            Dim::Assoc(_) => {
                                if dim == 1 {
                                    self.eval_assoc_dim_query(sn, aname)
                                } else {
                                    Self::signed_x32()
                                }
                            }
                            Dim::Fixed(None) => Self::signed_x32(),
                        };
                    }
                }
            }
            let n_unpacked = self.unpacked_dim_count(aname);
            if dim <= n_unpacked {
                let decl_sel = self
                    .unpacked_decl_dims_opt(aname)
                    .and_then(|d| d.get(dim - 1))
                    .copied()
                    .or_else(|| {
                        self.unpacked_decl_dims_of(aname)
                            .and_then(|d| d.get(dim - 1).copied())
                    });
                let (lo, hi, descending) = if let Some((l, r)) = decl_sel {
                    (l.min(r), l.max(r), l >= r)
                } else if let Some((l, h)) = self.fixed_unpacked_dim_at(aname, dim - 1) {
                    let desc = l == h
                        || (dim == 1 && self.is_descending_array(aname));
                    (l, h, desc)
                } else {
                    return Self::signed_x32();
                };
                let left = if descending { hi } else { lo };
                let right = if descending { lo } else { hi };
                let result = match sn {
                    "$left" => left,
                    "$right" => right,
                    "$high" => hi,
                    "$low" => lo,
                    "$size" => (hi - lo + 1).max(0),
                    "$increment" => if descending { 1 } else { -1 },
                    _ => 0,
                };
                return Self::signed_int32(result);
            }
            let p_idx = dim - n_unpacked - 1;
            if let Some(pd) = self.module.packed_full_dims.get(aname) {
                let Some(&(l, r)) = pd.get(p_idx) else {
                    return Self::signed_x32();
                };
                let (lo, hi, descending) = (l.min(r), l.max(r), l >= r);
                let left = if descending { hi } else { lo };
                let right = if descending { lo } else { hi };
                let result = match sn {
                    "$left" => left,
                    "$right" => right,
                    "$high" => hi,
                    "$low" => lo,
                    "$size" => (hi - lo + 1).max(0),
                    "$increment" => if descending { 1 } else { -1 },
                    _ => 0,
                };
                return Self::signed_int32(result);
            }
            if let Some(q) = self
                .query_operand_decl_dims(arg)
                .or_else(|| self.query_elem_member_decl_dims(arg))
                .filter(|q| q.unpacked >= n_unpacked && (!q.dims.is_empty() || q.whole.is_some()))
            {
                return Self::type_query_value(sn, &q, dim);
            }
            if self.real_signals.contains(aname)
                || self.unpacked_struct_sens.contains_key(aname)
                || self.module.string_signals.contains(aname)
            {
                return Self::signed_x32();
            }
            let elem_w = self.array_bounds_opt(aname)
                .map(|(_, _, w)| w)
                .or_else(|| self.array_2d_opt(aname).map(|(_, _, w)| w))
                .or_else(|| self.array_nd_opt(aname).map(|(_, w)| w));
            let packed_w = if let Some(w) = elem_w {
                w
            } else if let Some(&id) = self.signal_name_to_id.get(aname) {
                self.signal_widths[id]
            } else if let Some(w) = self.lookup_signal_width(aname) {
                w
            } else {
                self.eval_expr(arg).width as u32
            };
            if let Some(dt) = self.module.var_decl_types.get(aname) {
                let resolved =
                    super::elaborate::resolve_typedef_chain(dt, &self.module.typedef_types);
                match resolved {
                    crate::ast::types::DataType::Real { .. }
                    | crate::ast::types::DataType::Simple { .. }
                    | crate::ast::types::DataType::Void(_)
                    | crate::ast::types::DataType::Interface { .. } => {
                        return Self::signed_x32();
                    }
                    crate::ast::types::DataType::Struct(su) if !su.packed => {
                        return Self::signed_x32();
                    }
                    crate::ast::types::DataType::IntegerVector { dimensions, .. }
                    | crate::ast::types::DataType::Implicit { dimensions, .. } => {
                        if dimensions.is_empty() {
                            return Self::signed_x32();
                        }
                        if dimensions.len() == 1 {
                            if p_idx == 0 && packed_w > 0 {
                                let result = match sn {
                                    "$left" | "$high" => packed_w as i64 - 1,
                                    "$right" | "$low" => 0,
                                    "$size" => packed_w as i64,
                                    "$increment" => 1,
                                    _ => 0,
                                };
                                return Self::signed_int32(result);
                            }
                            return Self::signed_x32();
                        }
                        let q = super::elaborate::type_query_dims_of(
                            dt,
                            Some(&self.module.parameters),
                            Some(&self.module.typedefs),
                            Some(&self.module.typedef_types),
                        );
                        return Self::type_query_value(sn, &q, p_idx + 1);
                    }
                    crate::ast::types::DataType::IntegerAtom { .. }
                    | crate::ast::types::DataType::Enum(_)
                    | crate::ast::types::DataType::Struct(_) => {
                        if p_idx == 0 && packed_w > 0 {
                            let result = match sn {
                                "$left" | "$high" => packed_w as i64 - 1,
                                "$right" | "$low" => 0,
                                "$size" => packed_w as i64,
                                "$increment" => 1,
                                _ => 0,
                            };
                            return Self::signed_int32(result);
                        }
                        return Self::signed_x32();
                    }
                    crate::ast::types::DataType::TypeReference { .. } => {}
                }
            }
            if p_idx == 0 && packed_w > 1 {
                let result = match sn {
                    "$left" | "$high" => packed_w as i64 - 1,
                    "$right" | "$low" => 0,
                    "$size" => packed_w as i64,
                    "$increment" => 1,
                    _ => 0,
                };
                return Self::signed_int32(result);
            }
            return Self::signed_x32();
        }
        if let Some(q) = self
            .query_operand_decl_dims(arg)
            .or_else(|| self.query_elem_member_decl_dims(arg))
            .filter(|q| !q.dims.is_empty() || q.whole.is_some())
        {
            return Self::type_query_value(sn, &q, dim);
        }
        if dim > 1 {
            return Self::signed_x32();
        }
        let v = self.eval_expr(arg);
        if v.width == 0 || (v.width == 1 && !matches!(arg.kind, ExprKind::RangeSelect(_))) {
            return Self::signed_x32();
        }
        let result = match sn {
            "$left" | "$high" => v.width as i64 - 1,
            "$right" | "$low" => 0,
            "$size" => v.width as i64,
            "$increment" => 1,
            _ => 0,
        };
        Self::signed_int32(result)
    }
}
