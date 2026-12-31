//! Simulator coverage.

use super::*;

struct CrossAxis {
    shape: CpShape,
    real: bool,
}

// A sign or parentheses do not introduce arithmetic rounding into a literal bound.
fn literal_bound(e: &Expression) -> bool {
    use crate::ast::expr::UnaryOp;
    match &e.kind {
        ExprKind::Number(_) => true,
        ExprKind::Paren(inner)
        | ExprKind::Unary {
            op: UnaryOp::Plus | UnaryOp::Minus,
            operand: inner,
        } => literal_bound(inner),
        _ => false,
    }
}

// Resolve lo + i * width from the shortest round-trip decimal operands.
// This keeps 3 * 0.1 at the same binary64 boundary as the literal 0.3,
// including after cancellation when a range crosses zero (§19.5.1).
fn decimal_steps(lo: f64, width: f64) -> Option<(i128, i128, i32)> {
    fn parts(v: f64) -> Option<(i128, i32)> {
        let text = format!("{v:e}");
        let (digits, exp) = text.split_once('e')?;
        let fraction = digits.split_once('.').map_or(0, |(_, f)| f.len() as i32);
        Some((
            digits.replace('.', "").parse().ok()?,
            exp.parse::<i32>().ok()? - fraction,
        ))
    }
    // Small integer operands already have an exact common scale.
    if lo.abs() <= (1u64 << 53) as f64
        && width <= (1u64 << 53) as f64
        && lo.fract() == 0.0
        && width.fract() == 0.0
    {
        return Some((lo as i128, width as i128, 0));
    }
    let (low, le) = parts(lo)?;
    let (step, we) = parts(width)?;
    let exp = if low == 0 { we } else { le.min(we) };
    let scale = |n: i128, e: i32| {
        if n == 0 {
            Some(0)
        } else {
            n.checked_mul(10_i128.checked_pow((e - exp) as u32)?)
        }
    };
    Some((scale(low, le)?, scale(step, we)?, exp))
}

fn interval_boundary(lo: f64, width: f64, decimal: Option<(i128, i128, i32)>, i: u64) -> f64 {
    if let Some((low, step, exp)) = decimal
        && let Some(value) = step
            .checked_mul(i128::from(i))
            .and_then(|n| low.checked_add(n))
    {
        if exp == 0 {
            return value as f64;
        }
        if let Ok(bound) = format!("{value}e{exp}").parse() {
            return bound;
        }
    }
    // A common decimal scale can overflow. Compute the binary64 boundary
    // with one rounding so distinct adjacent real samples stay distinct.
    (i as f64).mul_add(width, lo)
}

#[derive(Clone, Copy)]
enum SampleType {
    Real,
    Integral(u32, bool),
    Other,
}

impl Simulator {
    /// Resolve a formal where the covergroup was declared (§19.8.1).
    fn cg_sample_type(&self, group: &str, owner: Option<usize>, dt: &DataType) -> SampleType {
        let mut dt = dt;
        if let DataType::TypeReference {
            name, dimensions, ..
        } = dt
            && dimensions.is_empty()
            && !name.has_scope()
        {
            let leaf = &name.name.name;
            if let Some((class, _)) = group.rsplit_once("::") {
                if let Some(bound) = owner.and_then(|h| self.obj_type_param(h, class, leaf)) {
                    if self.concrete_type_real(&bound) {
                        return SampleType::Real;
                    }
                    if let Some(w) = self.concrete_type_width(&bound) {
                        return SampleType::Integral(
                            w,
                            self.concrete_type_signed(&bound).unwrap_or(false),
                        );
                    }
                }
                if let Some(local) = self.class_local_typedef(class, leaf) {
                    dt = local;
                }
            } else if let Some((scope, _)) = group.rsplit_once('.')
                && let Some(local) = self.module.typedef_types.get(&format!("{scope}.{leaf}"))
            {
                dt = local;
            }
        }
        if super::elaborate::is_type_real_resolved(dt, &self.module.typedef_types) {
            SampleType::Real
        } else if let Some((w, signed)) = self.scalar_formal_integral(dt) {
            SampleType::Integral(w, signed)
        } else {
            SampleType::Other
        }
    }

    fn cg_real_points(
        &mut self,
        def: &CovergroupDeclaration,
        owner: Option<usize>,
    ) -> HashSet<String> {
        // Give expression type inference the declared formals, including when
        // the coverage query precedes the first sample.
        let mut frame = HashMap::default();
        if let Some(obj) = owner
            .and_then(|h| self.heap.get(h))
            .and_then(Option::as_ref)
        {
            for name in obj.prop_keys() {
                let real = self
                    .class_property_decl_type(&obj.class_name, name)
                    .is_some_and(|(dt, dims)| {
                        dims.is_empty()
                            && matches!(
                                self.cg_sample_type(&def.name.name, owner, &dt),
                                SampleType::Real
                            )
                    });

                frame.insert(
                    name.to_string(),
                    if real {
                        Value::from_f64(0.0)
                    } else {
                        Value::zero(1)
                    },
                );
            }
        }
        for port in def.ports.iter().chain(&def.sample_ports) {
            let value = match self.cg_sample_type(&def.name.name, owner, &port.data_type) {
                SampleType::Real => Value::from_f64(0.0),
                _ => Value::zero(1),
            };
            frame.insert(port.name.name.clone(), value);
        }
        let scope = def
            .name
            .name
            .rsplit_once('.')
            .filter(|_| !def.name.name.contains("::"));
        let saved_hint =
            scope.map(|(scope, _)| self.name_resolve_hint.replace(Some(scope.to_owned())));
        self.push_local_frame(frame);
        let points = def
            .items
            .iter()
            .filter_map(|item| match item {
                CovergroupItem::Coverpoint(cp)
                    if cp.is_real || self.expr_is_real_static(&cp.expr) =>
                {
                    Some(Self::cg_point_name(cp))
                }
                _ => None,
            })
            .collect();
        self.pop_local_frame();
        if let Some(hint) = saved_hint {
            *self.name_resolve_hint.borrow_mut() = hint;
        }
        points
    }

    // Preserve numeric order in the interval representation shared with
    // integral bins. Both signed zeroes denote the same sample.
    fn cg_real_key(f: f64) -> Option<i64> {
        if f.is_nan() {
            return None;
        }
        let bits = (if f == 0.0 { 0.0 } else { f }).to_bits() as i64;
        Some(if bits < 0 {
            i64::MIN.wrapping_sub(bits)
        } else {
            bits
        })
    }

    fn cg_real_bound(e: &Expression, dollar: f64, env: &super::elaborate::ParamEnv) -> Option<f64> {
        if matches!(e.kind, ExprKind::Dollar) {
            return Some(dollar);
        }
        let v = super::elaborate::eval_const_expr_val_env(e, env);
        (!v.has_xz()).then(|| {
            let f = v.to_f64();
            if f == 0.0 { 0.0 } else { f }
        })
    }

    fn cg_real_value_range(
        r: &ConstraintRange,
        env: &super::elaborate::ParamEnv,
    ) -> Option<(f64, f64)> {
        let (lo, hi) = match r {
            ConstraintRange::Value(e) => {
                let v = Self::cg_real_bound(e, f64::NAN, env)?;
                (v, v)
            }
            ConstraintRange::Range { lo, hi } => (
                Self::cg_real_bound(lo, f64::NEG_INFINITY, env)?,
                Self::cg_real_bound(hi, f64::INFINITY, env)?,
            ),
        };
        (!lo.is_nan() && !hi.is_nan()).then_some((lo, hi))
    }

    fn cg_real_ranges(
        &self,
        values: &[ConstraintRange],
        ctor: &[(String, Value)],
    ) -> Vec<(i64, i64)> {
        let params: HashMap<String, Value> = ctor.iter().cloned().collect();
        let env = super::elaborate::ParamEnv::Overlay {
            base: &self.module.parameters,
            top: &params,
        };
        values
            .iter()
            .filter_map(|r| {
                let (lo, hi) = Self::cg_real_value_range(r, &env)?;
                (lo <= hi).then_some((Self::cg_real_key(lo)?, Self::cg_real_key(hi)?))
            })
            .collect()
    }

    /// §19.5.1: distribute whole real intervals and singletons in declaration
    /// order. The ranges in CgBin are inclusive ordered keys, even for a
    /// half-open interval. Its counter name retains the original endpoints.
    fn cg_real_array_bins(
        &self,
        def: &CovergroupDeclaration,
        cp: &crate::ast::decl::Coverpoint,
        bin: &crate::ast::decl::CoverBin,
        base: &str,
        ctor: &[(String, Value)],
        sample: Option<f64>,
    ) -> Option<Vec<CgBin>> {
        if bin.is_wildcard || bin.with_filter.is_some() || !bin.transitions.is_empty() {
            return None;
        }
        let params = ctor.iter().cloned().collect();
        let env = super::elaborate::ParamEnv::Overlay {
            base: &self.module.parameters,
            top: &params,
        };
        // §19.7.1, Table 19-4: the group width is inherited unless the point overrides it.
        let option = cp
            .options
            .iter()
            .find(|(n, _)| n == "real_interval")
            .map(|(_, e)| e)
            .or_else(|| {
                def.items.iter().find_map(|it| match it {
                    CovergroupItem::TypeOption { name, val } if name == "real_interval" => {
                        Some(val)
                    }
                    _ => None,
                })
            });
        let width = match option {
            Some(e) => Self::cg_real_bound(e, f64::NAN, &env)?,
            None => 1.0,
        };
        if !(width.is_finite() && width > 0.0) {
            return None;
        }
        let mut segments = Vec::new();
        for r in &bin.values {
            let (lo, hi) = Self::cg_real_value_range(r, &env)?;
            if lo > hi {
                continue; // §11.4.13: a reversed range is empty.
            }
            segments.push((r, lo, hi, 1, None));
        }
        if sample.is_some_and(|v| !segments.iter().any(|&(_, lo, hi, _, _)| lo <= v && v <= hi)) {
            return Some(Vec::new());
        }
        let mut total = 0u64;
        for (r, lo, hi, count, decimal) in &mut segments {
            let (lo, hi) = (*lo, *hi);
            if lo.is_finite() && hi.is_finite() && lo < hi {
                // Count from the original low bound to avoid cumulative drift.
                let span = hi - lo;
                let steps = if span.is_infinite() {
                    hi / width - lo / width
                } else {
                    span / width
                }
                .floor();
                // Decline a partition finer than the representable spacing:
                // rounding can otherwise assign the low endpoint to a later slot.
                let spacing = (lo.next_up() - lo).max(hi - hi.next_down());
                if width < spacing || steps >= (1u64 << 53) as f64 {
                    return None;
                }
                let steps = steps as u64;
                let check_edge = steps != 0 && span / steps as f64 != width;
                if check_edge || (steps > 1 && sample.is_none_or(|v| lo <= v && v <= hi)) {
                    *decimal = decimal_steps(lo, width);
                }
                // §19.5.1: LO + N*W and HI - N*W may round at both the
                // multiplication and the bound. Preserve an explicit literal
                // remainder when neither bound came from a computation.
                let partial = check_edge && {
                    let slack = match r {
                        ConstraintRange::Range { lo, hi }
                            if literal_bound(lo) && literal_bound(hi) =>
                        {
                            0.0
                        }
                        _ => {
                            // At f64::MAX only the lower neighbor is finite.
                            let ulp = if width == f64::MAX {
                                width - width.next_down()
                            } else {
                                width.next_up() - width
                            };
                            steps as f64 * ulp + 2.0 * spacing
                        }
                    };
                    hi - interval_boundary(lo, width, *decimal, steps) > slack
                };
                *count = (steps + u64::from(partial)).max(1);
            }
            total = total.checked_add(*count)?;
        }
        let n = match &bin.array_size {
            Some(e) => u64::try_from(self.cg_const_i64(e, ctor)?).ok()?,
            None => total.max(1),
        };
        // Bound materialization as for integral open arrays. A fixed bin can
        // span many more intervals because its adjacent ranges coalesce.
        if n == 0 || total.min(n) > 1 << 20 {
            return None;
        }
        let per = (total / n).max(1);
        let mut bins: Vec<CgBin> = Vec::new();
        let mut seen = HashSet::default();
        let mut offset = 0;
        let mut previous = None;
        for (r, lo, hi, count, decimal) in segments {
            let start = offset;
            offset += count;
            if sample.is_some_and(|value| value < lo || value > hi) {
                continue;
            }
            let single = matches!(r, ConstraintRange::Value(_));
            let boundary = |i: u64| match i {
                0 => lo,
                i if i == count => hi,
                i => interval_boundary(lo, width, decimal, i),
            };
            let slot = |i: u64| ((start + i) / per).min(n - 1);
            // A sample reaches at most one slot per source range. Search the
            // same boundaries used by a query, including its closed last bin.
            let slots = if let Some(value) = sample {
                let mut left = 0;
                let mut right = count;
                while right - left > 1 {
                    let mid = left + (right - left) / 2;
                    if boundary(mid) <= value {
                        left = mid;
                    } else {
                        right = mid;
                    }
                }
                slot(left)..=slot(left)
            } else {
                slot(0)..=slot(count - 1)
            };
            let mut edge = boundary((*slots.start() * per).saturating_sub(start));
            for j in slots {
                let first = edge;
                let end = if j == n - 1 {
                    count
                } else {
                    count.min((j + 1) * per - start)
                };
                let last = boundary(end);
                edge = last;
                let closed = end == count;
                if !closed && first == last {
                    continue; // rounded half-open interval contains no value
                }
                let l = Self::cg_real_key(first)?;
                let h = Self::cg_real_key(last)?;
                let range = (l, h - i64::from(!closed));
                if bin.array_size.is_some() && previous == Some(j) {
                    bins.last_mut()?.ranges.push(range);
                } else if bin.array_size.is_some() || seen.insert((l, h, closed, single)) {
                    let key = if bin.array_size.is_some() {
                        format!("{base}[{j}]")
                    } else if single {
                        format!("{base}[{first:?}]")
                    } else {
                        let bracket = if closed { ']' } else { ')' };
                        format!("{base}[{first:?}:{last:?}{bracket}")
                    };
                    bins.push(CgBin {
                        key: Some(key),
                        name: bin.name.name.clone(),
                        ranges: vec![range],
                    });
                }
                previous = Some(j);
            }
        }
        Some(bins)
    }

    /// The covergroup definition `new` instantiates for a type name: inside
    /// a class, the class's OWN `Class::cg` (walking `extends`) wins over
    /// the bare name, so a derived class that redeclares `cg` gets its own
    /// coverpoints (§19.3); elsewhere the bare name.
    pub(super) fn covergroup_def_for(&self, tname: &str) -> Option<CovergroupDeclaration> {
        // Both lookups below can only hit a key equal to `tname` or ending in
        // `::tname`.
        if !tname.contains(':') {
            let leaves = self.covergroup_leaf_names.get_or_init(|| {
                let mut set: HashSet<String> = HashSet::default();
                for k in self.module.covergroups.keys() {
                    set.insert(k.clone());
                    if let Some((_, leaf)) = k.rsplit_once("::") {
                        set.insert(leaf.to_string());
                    }
                    // An instance's covergroup, `<inst>.cg`.
                    if let Some((_, leaf)) = k.rsplit_once('.') {
                        set.insert(leaf.to_string());
                    }
                }
                set
            });
            if !leaves.contains(tname) {
                return None;
            }
        }
        let ctx: Option<String> = self
            .this_stack
            .last()
            .copied()
            .flatten()
            .filter(|&h| h != 0)
            .and_then(|h| {
                self.heap
                    .get(h)
                    .and_then(|o| o.as_ref())
                    .map(|i| i.class_name.to_string())
            })
            .or_else(|| self.class_context_stack.last().cloned().flatten());
        let mut cur = ctx;
        while let Some(cn) = cur {
            let base = cn.split('#').next().unwrap_or(&cn).to_string();
            let key = format!("{}::{}", base, tname);
            if let Some(d) = self.module.covergroups.get(&key) {
                // The instance remembers the QUALIFIED key (sampling and
                // coverage look the definition up by the instance's name).
                let mut d = d.clone();
                d.name.name = key;
                return Some(d);
            }
            cur = self
                .module
                .classes
                .get(&base)
                .and_then(|cd| cd.extends.clone());
        }
        // §19.3: a covergroup declared in a module instance is registered as
        // `<inst>.cg`; the running process's instance scope (a declaration
        // initializer carries its instance) picks that instance's type.
        if !tname.contains(':') {
            let scope = self.active_instance_scope();
            let mut p: &str = &scope;
            while !p.is_empty() {
                let key = format!("{}.{}", p, tname);
                if let Some(d) = self.module.covergroups.get(&key) {
                    return Some(d.clone());
                }
                p = p.rsplit_once('.').map(|(a, _)| a).unwrap_or("");
            }
        }
        self.module.covergroups.get(tname).cloned()
    }

    /// §19.3, §19.4: `cg[i] = new(args)` whose element type `tname` is a
    /// covergroup builds an instance of that covergroup into the element.
    /// The target's type says what `new` builds (§8.7): left to the plain
    /// assignment, `new(args)` was taken for the enclosing class's
    /// constructor, which a constructor re-entered until the stack
    /// overflowed. False when `tname` names no covergroup.
    pub(super) fn construct_covergroup_into(
        &mut self,
        tname: &str,
        lvalue: &Expression,
        rvalue: &Expression,
    ) -> bool {
        if self.module.covergroups.is_empty() || self.module.classes.contains_key(tname) {
            return false;
        }
        let Some(cg_def) = self.covergroup_def_for(tname) else {
            return false;
        };
        let args: &[Expression] = match &rvalue.kind {
            ExprKind::Call(bx_call) => { let args = &bx_call.args; args },
            _ => &[],
        };
        let handle = self.instantiate_covergroup(&cg_def, args);
        self.assign_value(lvalue, &handle);
        true
    }

    fn bind_bin_sets(
        &mut self,
        def: &CovergroupDeclaration,
        args: &[Expression],
    ) -> Option<Box<CovergroupDeclaration>> {
        if !def.items.iter().any(|it| {
            matches!(it, CovergroupItem::Coverpoint(cp)
            if cp.bins.iter().any(|b| b.set_expr.is_some()))
                || matches!(it, CovergroupItem::Cross(cr) if cr.bins.iter().any(|b| Self::contains_cross_set(&b.select)))
        }) {
            return None;
        }
        let mut bound = Box::new(def.clone());
        for item in &mut bound.items {
            if let CovergroupItem::Cross(cr) = item {
                let mut bins = std::mem::take(&mut cr.bins);
                for bin in &mut bins {
                    self.bind_cross_set(def, cr, &mut bin.select);
                }
                cr.bins = bins;
                continue;
            }
            let CovergroupItem::Coverpoint(cp) = item else {
                continue;
            };
            if !cp.bins.iter().any(|b| b.set_expr.is_some()) {
                continue;
            }
            let width = self.infer_width(&cp.expr).clamp(1, 64);
            let signed = self.expression_signed_hint(&cp.expr).unwrap_or(false);
            for bin in &mut cp.bins {
                let Some(set) = &bin.set_expr else { continue };
                let lit = |v| Self::int_literal_expr(v, set.span);
                // §19.5.1.1: the coverpoint name denotes its full domain.
                // Keep it as one range so a wide point needs no enumeration.
                if bin.with_filter.is_some() {
                    let (lo, hi) = if signed {
                        let max = (1i64 << (width - 1)).wrapping_sub(1);
                        (!max, max)
                    } else {
                        (0, (u64::MAX >> (64 - width)) as i64)
                    };
                    bin.values.push(ConstraintRange::Range {
                        lo: lit(lo),
                        hi: lit(hi),
                    });
                    continue;
                }
                // §19.5.1.2: evaluate the array once in the constructor's
                // scope, including array arguments, in declaration order.
                let actual = Self::plain_ident_name(set)
                    .and_then(|name| def.ports.iter().position(|p| p.name.name == name))
                    .and_then(|i| args.get(i))
                    .unwrap_or(set);
                let values = if let Some((array, method, filter, iterator)) = self.locator_call(actual) {
                    // §19.5.1.2: snapshot an array locator result when
                    // constructing the group, including a bare q.unique.
                    let picks = self.locator_indices_named(
                        &array, &method, filter.as_ref(), iterator.as_deref(),
                    );
                    let tmp = self.materialize_locator_temp(&array, &method, &picks);
                    let values = (0..picks.len())
                        .filter_map(|i| self.get_signal_value_by_name(&format!("{tmp}[{i}]")))
                        .collect();
                    self.cleanup_dyn_storage(&tmp);
                    self.cleanup_chained_locator_temps();
                    values
                } else {
                    self.unpacked_item_values(actual).unwrap_or_default()
                };
                for value in values {
                    let mut value = value.resize_for_assign(width);
                    value.is_signed = signed;
                    if let Some(n) = value.to_i64() {
                        bin.values.push(ConstraintRange::Value(lit(n)));
                    }
                }
            }
        }
        Some(bound)
    }

    fn cg_bound_definition<'a>(
        &'a self,
        name: &str,
        instances: &[&'a CovergroupInstance],
    ) -> Option<&'a CovergroupDeclaration> {
        instances
            .first()
            .and_then(|i| i.bound_bins.as_deref())
            .or_else(|| self.module.covergroups.get(name))
    }

    pub(super) fn instantiate_covergroup(
        &mut self,
        cg_def: &CovergroupDeclaration,
        args: &[Expression],
    ) -> Value {
        // §13.5.3, §13.5.4: the actuals bind like any subroutine call's,
        // `.name(expr)` to the named formal and an omitted one from its
        // default; they were taken by position only.
        let named;
        let args: &[Expression] = match Self::normalize_call_args(&cg_def.ports, args) {
            Some(v) => {
                named = v;
                &named
            }
            None => args,
        };
        let handle = self.cg_heap.len();
        let owner = self
            .this_stack
            .last()
            .copied()
            .flatten()
            .filter(|&h| h != 0);
        // An embedded (class-body) covergroup is one variable per object, so
        // an object re-instantiating the same covergroup type — a derived
        // constructor's `cg = new` after the base constructor's — leaves the
        // older instance unreachable. Drop it so it no longer counts in type
        // coverage (§19.11; the reference simulator does not count it).
        // Only an embedded covergroup (`Class::cg`): an object may hold any
        // number of instances of a covergroup type declared outside it
        // (`cg_t a, b;`, `cg_t arr[4];`), and building one dropped the rest.
        let embedded = cg_def
            .name
            .name
            .rsplit_once("::")
            .is_some_and(|(c, _)| self.module.classes.contains_key(c));
        if owner.is_some() && embedded {
            for slot in self.cg_heap.iter_mut() {
                if slot
                    .as_ref()
                    .is_some_and(|i| i.owner == owner && i.cg_name == cg_def.name.name)
                {
                    *slot = None;
                }
            }
        }
        let instance = CovergroupInstance {
            bound_bins: self.bind_bin_sets(cg_def, args),
            real_points: self.cg_real_points(cg_def, owner),
            cg_name: cg_def.name.name.clone(),
            owner,
            ctor_args: {
                let mut bound = Vec::new();
                for (i, port) in cg_def.ports.iter().enumerate() {
                    // §13.5, §11.6.1: an input actual (or default) is
                    // context-determined by its formal, so `new(x + y)` over
                    // 8-bit operands into an `int` formal keeps the carry.
                    let v = if let Some(a) = args.get(i) {
                        match self.actual_context_width(port) {
                            Some(w) => self.eval_expr_ctx(a, w),
                            None => self.eval_expr(a),
                        }
                    } else if let Some(d) = &port.default {
                        self.eval_formal_default(port, d)
                    } else {
                        Value::zero(32)
                    };
                    bound.push((port.name.name.clone(), v));
                }
                bound
            },
            ctor_refs: cg_def
                .ports
                .iter()
                .enumerate()
                .filter(|(_, p)| matches!(p.direction, crate::ast::types::PortDirection::Ref))
                .filter_map(|(i, p)| args.get(i).map(|a| (p.name.name.clone(), a.clone())))
                .collect(),
            class_params: owner
                .map(|h| {
                    let mut ps = self.instance_value_params(h);
                    ps.retain(|(n, _)| !cg_def.ports.iter().any(|p| &p.name.name == n));
                    ps
                })
                .unwrap_or_default(),
            point_hits: HashMap::default(),
            bin_hits: HashMap::default(),
            trans_pos: HashMap::default(),
            cross_hits: HashMap::default(),
            cross_bin_hits: HashMap::default(),
            sample_count: 0,
            stopped: false,
            stopped_items: HashSet::default(),
            options: HashMap::default(),
        };
        self.cg_check_cross_with_names(cg_def, owner, &Self::cg_bin_scope(&instance));
        let cg_name = instance.cg_name.clone();
        self.cg_heap.push(Some(instance));
        self.apply_pending_covergroup(handle, &cg_name);

        // Register automatic sampling if event is present (§19.3/§19.4).
        if let Some(event) = &cg_def.event {
            self.register_covergroup_event(handle, owner, cg_def, event);
        }

        // Tagged so a covergroup handle can never be mistaken for a class
        // handle: both are small heap indices, and the receiver dispatch
        // probed `cg_heap` first — class object 1 was dispatched as
        // covergroup 1 and its method body never ran.
        Value::from_u64((CG_HANDLE_TAG + handle) as u64, 32)
    }

    /// §19.3/§19.4: arm automatic sampling of instance `handle` on its
    /// declared clocking event. Each term is armed by what it names: an
    /// event property of an object (`@m_e`, `@(o.ev)`) on that object's
    /// event slot, a class property or handle member (`@m_z`,
    /// `@(posedge clk)` in the class, `@(o.clk)`) as a value waiter, and
    /// anything else (a module signal or named event) on the signal
    /// sensitivity path. A `ref` formal in a term is replaced by its
    /// actual first, so `@(e)` over `ref event e` arms on the event the
    /// constructor was passed. The bare forms (`@m_z`) parse as an
    /// identifier, not an event-expression list, and an edge term on a
    /// property used to fall through to a signal lookup of the property's
    /// name — dropped when no module signal shared it, and armed on that
    /// unrelated signal when one did — so an embedded covergroup never
    /// sampled on its own clocking event.
    fn register_covergroup_event(
        &mut self,
        handle: usize,
        owner: Option<usize>,
        cg_def: &CovergroupDeclaration,
        event: &EventControl,
    ) {
        let refs: Vec<(String, Expression)> = self
            .cg_heap
            .get(handle)
            .and_then(|i| i.as_ref())
            .map(|i| i.ctor_refs.clone())
            .unwrap_or_default();
        let formals: HashSet<String> =
            cg_def.ports.iter().map(|p| p.name.name.clone()).collect();
        let terms: Vec<(Expression, Option<Edge>, Option<Expression>)> = match event {
            EventControl::EventExpr(terms) => terms
                .iter()
                .map(|t| (t.expr.clone(), t.edge, t.iff.clone()))
                .collect(),
            EventControl::Identifier(id) => {
                vec![(Self::cg_ident_expr(id), None, None)]
            }
            EventControl::HierIdentifier(expr) => vec![(expr.clone(), None, None)],
            EventControl::Star | EventControl::ParenStar => Vec::new(),
        };
        let mut resolved: Vec<SensitivityId> = Vec::new();
        for (expr, edge, iff) in terms {
            if let ExprKind::SystemCall(sc) = &expr.kind
                && sc.name == "$__xz_block_event"
                && let [when, target] = sc.args.as_slice()
                && let ExprKind::StringLiteral(kind) = &when.kind
                && let ExprKind::Ident(h) = &target.kind
            {
                let name = h.path.iter().map(|seg| seg.name.name.as_str())
                    .collect::<Vec<_>>().join(".");
                let events = self.cg_task_events.entry(name).or_default();
                let event = (handle, kind == "end");
                if !events.contains(&event) {
                    events.push(event);
                }
                continue;
            }
            let expr = Self::cg_subst_refs(&expr, &refs);
            if edge.is_none()
                && let Some(slot) = self.cg_event_slot(owner, &expr)
            {
                self.cg_instance_event_waiters
                    .entry(slot)
                    .or_default()
                    .push((handle, iff));
                continue;
            }
            let mut reads = HashSet::default();
            Self::collect_condition_read_names(&expr, &mut reads);
            let owner_prop = owner.is_some_and(|h| {
                self.heap.get(h).and_then(|o| o.as_ref()).is_some_and(|o| {
                    reads.iter().any(|n| o.contains_prop(n))
                })
            });
            let formal = reads.iter().any(|n| formals.contains(n));
            if owner_prop || formal {
                self.push_cg_member_waiter(handle, owner, expr, edge, iff, reads);
                continue;
            }
            // A module signal / named event keeps the sensitivity path.
            let term = EventControl::EventExpr(vec![EventExpr {
                edge,
                expr: expr.clone(),
                iff: iff.clone(),
                span: expr.span,
            }]);
            let mut armed = false;
            for s in self.event_to_sens(&term) {
                let Some(&id) = self.signal_name_to_id.get(s.signal_name.as_str()) else {
                    continue;
                };
                armed = true;
                if self.module.events.contains(s.signal_name.as_str()) {
                    self.cg_named_event_waiters
                        .entry(id)
                        .or_default()
                        .push((handle, s.iff.as_deref().cloned()));
                } else {
                    resolved.push(SensitivityId {
                        signal_id: id,
                        edge: s.edge,
                        iff: s.iff.clone(),
                        value_of: None,
                        wake_rank: 0,
                        cell: false,
                        alias_t0: 0,
                    });
                }
            }
            if !armed {
                // No signal names it: a handle member (`@(o.clk)`), a
                // `ref` actual in a class, or another value with no
                // signal id. Poll its value like a property term.
                self.push_cg_member_waiter(handle, owner, expr, edge, iff, reads);
            }
        }
        if !resolved.is_empty() {
            self.cg_event_waiters.push((handle, resolved));
        }
    }

    fn cg_ident_expr(id: &crate::ast::Identifier) -> Expression {
        Expression::new(
            ExprKind::Ident(Box::new(crate::ast::expr::HierarchicalIdentifier {
                root: None,
                module_scoped: false,
                path: vec![crate::ast::expr::HierPathSegment {
                    name: id.clone(),
                    selects: Vec::new(),
                    scoped: false,
                }],
                span: id.span,
                cached_signal_id: crate::ast::cache::SignalCache::new(None),
                cached_resolved_name: crate::ast::cache::NameCache::new(),
                bound: crate::ast::binding::Bound::UNSET,
            })),
            id.span,
        )
    }

    /// `expr` with each `ref` formal it names replaced by the actual the
    /// constructor was passed (§19.3).
    fn cg_subst_refs(expr: &Expression, refs: &[(String, Expression)]) -> Expression {
        if refs.is_empty() {
            return expr.clone();
        }
        let span = expr.span;
        let kind = match &expr.kind {
            ExprKind::Ident(h) if h.root.is_none() && !h.path.is_empty() => {
                let Some((_, actual)) =
                    refs.iter().find(|(n, _)| n == &h.path[0].name.name)
                else {
                    return expr.clone();
                };
                if !h.path[0].selects.is_empty() {
                    return expr.clone();
                }
                let mut acc = actual.clone();
                for seg in &h.path[1..] {
                    if !seg.selects.is_empty() {
                        return expr.clone();
                    }
                    acc = Expression::new(
                        ExprKind::MemberAccess(Box::new(MemberAccessData {
                            expr: Box::new(acc),
                            member: seg.name.clone(),
                            scoped: false,
                        })),
                        span,
                    );
                }
                return acc;
            }
            ExprKind::MemberAccess(m) => ExprKind::MemberAccess(Box::new(MemberAccessData {
                expr: Box::new(Self::cg_subst_refs(&m.expr, refs)),
                member: m.member.clone(),
                scoped: m.scoped,
            })),
            ExprKind::Paren(inner) => {
                ExprKind::Paren(Box::new(Self::cg_subst_refs(inner, refs)))
            }
            ExprKind::Unary { op, operand } => ExprKind::Unary {
                op: *op,
                operand: Box::new(Self::cg_subst_refs(operand, refs)),
            },
            ExprKind::Binary { op, left, right } => ExprKind::Binary {
                op: *op,
                left: Box::new(Self::cg_subst_refs(left, refs)),
                right: Box::new(Self::cg_subst_refs(right, refs)),
            },
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => ExprKind::Conditional {
                condition: Box::new(Self::cg_subst_refs(condition, refs)),
                then_expr: Box::new(Self::cg_subst_refs(then_expr, refs)),
                else_expr: Box::new(Self::cg_subst_refs(else_expr, refs)),
            },
            ExprKind::Index { expr, index } => ExprKind::Index {
                expr: Box::new(Self::cg_subst_refs(expr, refs)),
                index: Box::new(Self::cg_subst_refs(index, refs)),
            },
            ExprKind::RangeSelect(r) => ExprKind::RangeSelect(Box::new(RangeSelectData {
                expr: Box::new(Self::cg_subst_refs(&r.expr, refs)),
                left: Box::new(Self::cg_subst_refs(&r.left, refs)),
                right: Box::new(Self::cg_subst_refs(&r.right, refs)),
                kind: r.kind.clone(),
            })),
            ExprKind::Concatenation(parts) => ExprKind::Concatenation(
                parts.iter().map(|p| Self::cg_subst_refs(p, refs)).collect(),
            ),
            ExprKind::Call(c) => ExprKind::Call(Box::new(CallData {
                func: Box::new(Self::cg_subst_refs(&c.func, refs)),
                args: c.args.iter().map(|a| Self::cg_subst_refs(a, refs)).collect(),
                ..(**c).clone()
            })),
            _ => return expr.clone(),
        };
        Expression::new(kind, span)
    }

    /// The (object, event name) slot a clocking term names when it is an
    /// event property — of the owning object (`@m_e`) or of an object
    /// reached through a handle (`@(o.ev)`) — else None.
    fn cg_event_slot(
        &mut self,
        owner: Option<usize>,
        expr: &Expression,
    ) -> Option<(usize, String)> {
        let (recv, leaf): (Option<Expression>, String) = match &expr.kind {
            ExprKind::Ident(h) if h.root.is_none() && h.path.len() == 1 => {
                (None, h.path[0].name.name.clone())
            }
            ExprKind::Ident(h) if h.root.is_none() && h.path.len() >= 2 => {
                let mut prefix = (**h).clone();
                let leaf = prefix.path.pop()?.name.name;
                (
                    Some(Expression::new(ExprKind::Ident(Box::new(prefix)), expr.span)),
                    leaf,
                )
            }
            ExprKind::MemberAccess(m) => {
                (Some((*m.expr).clone()), m.member.name.clone())
            }
            _ => return None,
        };
        let handle = match recv {
            None => owner?,
            Some(recv) => {
                if let Some(h) = owner {
                    self.this_stack.push(Some(h));
                }
                let h = self.eval_handle_expr(&recv);
                if owner.is_some() {
                    self.this_stack.pop();
                }
                h.filter(|&h| h != 0)?
            }
        };
        let is_event = self.class_prop_declared_event(handle, &leaf)
            || (self
                .heap
                .get(handle)
                .and_then(|o| o.as_ref())
                .is_some_and(|o| o.contains_prop(&leaf))
                && self.class_prop_is_event(handle, &leaf));
        is_event.then_some((handle, leaf))
    }

    fn push_cg_member_waiter(
        &mut self,
        handle: usize,
        owner: Option<usize>,
        expr: Expression,
        edge: Option<Edge>,
        iff: Option<Expression>,
        reads: HashSet<String>,
    ) {
        let prev = self.cg_eval_in(handle, owner, &expr);
        self.cg_member_waiters.push(CgMemberWaiter {
            handle,
            owner,
            expr,
            edge: match edge {
                Some(Edge::Posedge) => EdgeKind::Posedge,
                Some(Edge::Negedge) => EdgeKind::Negedge,
                Some(Edge::Edge) => EdgeKind::LsbEdge,
                None => EdgeKind::AnyEdge,
            },
            iff,
            prev,
            reads,
        });
    }

    /// Evaluate a clocking term / guard in instance `handle`'s scope: its
    /// constructor formals bound and its owning object as `this`, as
    /// sampling itself evaluates coverpoint expressions.
    fn cg_eval_in(&mut self, handle: usize, owner: Option<usize>, expr: &Expression) -> Value {
        let frame: HashMap<String, Value> = self
            .cg_heap
            .get(handle)
            .and_then(|i| i.as_ref())
            .map(|i| i.ctor_args.iter().cloned().collect())
            .unwrap_or_default();
        let has_args = !frame.is_empty();
        if has_args {
            self.push_local_frame(frame);
        }
        if let Some(h) = owner {
            self.this_stack.push(Some(h));
        }
        let v = self.eval_expr(expr);
        if owner.is_some() {
            self.this_stack.pop();
        }
        if has_args {
            self.pop_local_frame();
        }
        v
    }

    /// §19.3/§19.4: re-read every value-armed clocking term (only those
    /// reading one of `names`, when given) and sample each instance whose
    /// term made its edge since the last look. Called on a write naming a
    /// term's operand, so sequential toggles in one time step each sample
    /// with the values of that moment, and on every edge pass, so a change
    /// no write hook saw (an NBA commit, `randomize()`) still samples
    /// before time advances.
    pub(super) fn poll_cg_member_waiters(&mut self, names: Option<&[String]>) {
        if self.cg_member_waiters.is_empty() || self.cg_member_polling {
            return;
        }
        self.cg_member_polling = true;
        for _ in 0..16 {
            let mut waiters = std::mem::take(&mut self.cg_member_waiters);
            let mut triggered: Vec<(usize, Option<Expression>)> = Vec::new();
            for w in &mut waiters {
                if names.is_some_and(|ns| !ns.iter().any(|n| w.reads.contains(n))) {
                    continue;
                }
                if self
                    .cg_heap
                    .get(w.handle)
                    .and_then(|i| i.as_ref())
                    .is_none()
                {
                    continue;
                }
                let cur = self.cg_eval_in(w.handle, w.owner, &w.expr);
                let fired = Self::cg_edge_fires(&w.prev, &cur, w.edge);
                w.prev = cur;
                if fired {
                    triggered.push((w.handle, w.iff.clone()));
                }
            }
            // A sample below may construct another covergroup; its waiter
            // lands in the fresh vec and joins the restored set.
            let fresh = std::mem::replace(&mut self.cg_member_waiters, waiters);
            self.cg_member_waiters.extend(fresh);
            if triggered.is_empty() {
                break;
            }
            let mut sampled: Vec<usize> = Vec::new();
            for (handle, iff) in triggered {
                if sampled.contains(&handle) {
                    continue;
                }
                if self.sample_covergroup_guarded(handle, iff.as_ref()) {
                    sampled.push(handle);
                }
            }
        }
        self.cg_member_polling = false;
    }

    /// §9.4.2 edge of a clocking term's value: posedge/negedge/edge read
    /// bit 0 (0→x/z/1 and x/z→1 are posedges), a plain term any change.
    fn cg_edge_fires(prev: &Value, cur: &Value, edge: EdgeKind) -> bool {
        let lsb = |v: &Value| {
            let (bits, xz) = v.raw_bits_fast();
            ((bits & 1) == 1 && (xz & 1) == 0, (bits & 1) == 0 && (xz & 1) == 0)
        };
        let (p_one, p_zero) = lsb(prev);
        let (c_one, c_zero) = lsb(cur);
        match edge {
            EdgeKind::Posedge => (p_zero && !c_zero) || (!p_one && c_one),
            EdgeKind::Negedge => (p_one && !c_one) || (!p_zero && c_zero),
            EdgeKind::LsbEdge => {
                (p_zero && !c_zero)
                    || (!p_one && c_one)
                    || (p_one && !c_one)
                    || (!p_zero && c_zero)
            }
            EdgeKind::AnyEdge => prev != cur,
        }
    }

    /// Decode a tagged covergroup handle to its `cg_heap` index.
    pub(super) fn cg_index(&self, handle: usize) -> Option<usize> {
        if handle < CG_HANDLE_TAG {
            return None;
        }
        let i = handle - CG_HANDLE_TAG;
        if i < self.cg_heap.len() && self.cg_heap[i].is_some() {
            Some(i)
        } else {
            None
        }
    }

    /// §19.8 coverage query on one coverpoint/cross of the covergroup
    /// instance at `idx`: `get_inst_coverage` over this instance,
    /// `get_coverage` over every instance of the type. `None` when the
    /// covergroup has no item by that name.
    pub(super) fn cg_item_query(
        &self,
        idx: usize,
        item: &str,
        method: &str,
    ) -> Option<(f64, u64, u64)> {
        let inst = self.cg_heap.get(idx)?.as_ref()?;
        let cg_name = inst.cg_name.clone();
        // With `merge_instances` an instance reports its type's coverage,
        // unless `option.get_inst_coverage` enables per-instance tracking
        // (§19.7).
        if method == "get_inst_coverage"
            && (!self.cg_merge_instances(&cg_name) || self.cg_get_inst_coverage(inst))
        {
            return self
                .cg_named_item_counts(&cg_name, item, &[inst])
                .map(|(c, t, w)| (Self::cg_item_pct(c, t, w), c, t));
        }
        self.cg_type_item_counts(&cg_name, item)
    }

    fn cg_type_instances(&self, cg_name: &str) -> Vec<std::borrow::Cow<'_, CovergroupInstance>> {
        self.cg_heap.iter().enumerate().filter_map(|(id, g)| {
            let g = g.as_ref()?;
            (g.cg_name == cg_name).then(|| self.cg_with_history(id, g))
        }).collect()
    }

    /// §19.8/§19.11 TYPE coverage of one coverpoint or cross: over the
    /// union of the instances' bins with `merge_instances` (§19.11.3),
    /// else the instances' coverages weighted by the item's
    /// `option.weight` in each instance (§19.11.3), with their bin
    /// counts summed.
    pub(super) fn cg_type_item_counts(&self, cg_name: &str, item: &str) -> Option<(f64, u64, u64)> {
        let groups = self.cg_type_instances(cg_name);
        let insts: Vec<_> = groups.iter().map(|g| g.as_ref()).collect();
        if self.cg_merge_instances(cg_name) || insts.is_empty() {
            let (c, t, w) = self.cg_named_item_counts(cg_name, item, &insts)?;
            return Some((Self::cg_item_pct(c, t, w), c, t));
        }
        let (mut pct, mut c, mut t, mut wsum) = (0.0, 0, 0, 0.0);
        for i in &insts {
            let (ic, it, iw) =
                self.cg_named_item_counts(cg_name, item, std::slice::from_ref(i))?;
            pct += iw * Self::cg_item_pct(ic, it, iw);
            wsum += iw;
            c += ic;
            t += it;
        }
        let pct = if wsum > 0.0 {
            pct / wsum
        } else {
            // Every instance weights the item zero: keep the plain mean.
            let mut mean = 0.0;
            for i in &insts {
                let (ic, it, iw) =
                    self.cg_named_item_counts(cg_name, item, std::slice::from_ref(i))?;
                mean += Self::cg_item_pct(ic, it, iw);
            }
            mean / insts.len() as f64
        };
        Some((pct, c, t))
    }

    /// Coverage (percent) and covered / total bin counts of instance
    /// `handle`, summed over its coverpoints and crosses; with
    /// `merge_instances`, those of its type.
    pub(super) fn cg_instance_counts(&self, handle: usize) -> (f64, u64, u64) {
        let Some(inst) = self.cg_heap.get(handle).and_then(|x| x.as_ref()) else {
            return (0.0, 0, 0);
        };
        if self.cg_merge_instances(&inst.cg_name) && !self.cg_get_inst_coverage(inst) {
            return self.cg_type_counts(&inst.cg_name);
        }
        let (c, t) = self.cg_bin_totals(&inst.cg_name, &[inst]);
        (self.calculate_coverage(handle), c, t)
    }

    /// §19.7 `option.get_inst_coverage`: only applies when
    /// `type_option.merge_instances` is set; when true,
    /// `get_inst_coverage` tracks this instance instead of reporting the
    /// type coverage. Set in the covergroup definition (its expression
    /// sees the instance's constructor formals); a procedural write is
    /// honoured too.
    pub(super) fn cg_get_inst_coverage(&self, inst: &CovergroupInstance) -> bool {
        if let Some(v) = inst.options.get("get_inst_coverage") {
            return v.to_u64().unwrap_or(0) != 0;
        }
        let Some(def) = self.module.covergroups.get(&inst.cg_name) else {
            return false;
        };
        let scope = Self::cg_bin_scope(inst);
        self.cg_option_i64(def, &[], "get_inst_coverage", &scope)
            .is_some_and(|v| v != 0)
    }

    /// Type coverage (percent) and bin counts: of the instances' hits added
    /// up with `merge_instances`, else summed over the instances.
    pub(super) fn cg_type_counts(&self, cg_name: &str) -> (f64, u64, u64) {
        let groups = self.cg_type_instances(cg_name);
        let insts: Vec<_> = groups.iter().map(|g| g.as_ref()).collect();
        let (c, t) = if self.cg_merge_instances(cg_name) {
            self.cg_bin_totals(cg_name, &insts)
        } else {
            insts.iter().fold((0, 0), |(c, t), i| {
                let (ic, it) = self.cg_bin_totals(cg_name, std::slice::from_ref(i));
                (c + ic, t + it)
            })
        };
        (self.calculate_type_coverage(cg_name), c, t)
    }

    /// Covered and total bins over every coverpoint and cross of a
    /// covergroup (implicit coverpoints included).
    pub(super) fn cg_bin_totals(&self, cg_name: &str, insts: &[&CovergroupInstance]) -> (u64, u64) {
        let Some(def) = self.module.covergroups.get(cg_name) else {
            return (0, 0);
        };
        let (mut covered, mut total) = (0u64, 0u64);
        for item in &def.items {
            if let Some((c, t, _)) = self.cg_item_counts(def, item, insts) {
                covered += c;
                total += t;
            }
        }
        let at_least = self.cg_at_least(def, &[], insts);
        for name in Self::cg_implicit_points(def) {
            let (c, t) = self.cg_implicit_point_counts(def, &name, insts, at_least);
            covered += c;
            total += t;
        }
        (covered, total)
    }

    /// Write a coverage query's `covered` / `total` output arguments.
    pub(super) fn cg_assign_counts(&mut self, args: &[Expression], covered: u64, total: u64) {
        if let [c, t, ..] = args {
            self.assign_value(c, &Value::from_u64(covered, 32));
            self.assign_value(t, &Value::from_u64(total, 32));
        }
    }

    /// `cg_type::get_coverage()` / `cg_type::cp::get_coverage()`: the
    /// covergroup type (key) and item a receiver names, when it names a
    /// covergroup type rather than a variable.
    pub(super) fn cg_type_receiver(&self, recv: &Expression) -> Option<(String, Option<String>)> {
        let (name, item) = match &recv.kind {
            ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
                (h.path[0].name.name.as_str(), None)
            }
            ExprKind::Ident(h)
                if h.path.len() == 2 && h.path.iter().all(|s| s.selects.is_empty()) =>
            {
                (
                    h.path[0].name.name.as_str(),
                    Some(h.path[1].name.name.clone()),
                )
            }
            ExprKind::MemberAccess(bx_member_access) => { let (expr, member) = (&bx_member_access.expr, &bx_member_access.member); match &expr.kind {
                ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
                    (h.path[0].name.name.as_str(), Some(member.name.clone()))
                }
                _ => return None,
            } },
            _ => return None,
        };
        // A variable (or a class's own covergroup variable) is an instance.
        if self
            .local_stack
            .last()
            .is_some_and(|l| l.contains_key(name))
            || self.signal_name_to_id.contains_key(name)
            || self
                .this_stack
                .last()
                .copied()
                .flatten()
                .and_then(|h| self.heap.get(h).and_then(|o| o.as_ref()))
                .is_some_and(|o| o.contains_prop(name))
        {
            return None;
        }
        let def = self.covergroup_def_for(name)?;
        Some((def.name.name, item))
    }

    pub(super) fn exec_cg_method_call(
        &mut self,
        handle: usize,
        method_name: &str,
        _args: &[Expression],
    ) -> Value {
        match method_name {
            // IEEE 1800-2017 §19.8: both coverage queries return a REAL
            // percentage. This used to return the number as an INTEGER
            // Value (from_u64), so `%f`-family display reinterpreted the
            // integer's bits as an f64 and printed 0.0 even when the
            // computed coverage was 100.
            "get_inst_coverage" | "get_coverage" => {
                // §19.8: get_inst_coverage() covers THIS instance,
                // get_coverage() the covergroup TYPE. The optional
                // `(covered, total)` arguments receive the bin counts.
                let Some(cg_name) = self
                    .cg_heap
                    .get(handle)
                    .and_then(|x| x.as_ref())
                    .map(|i| i.cg_name.clone())
                else {
                    return Value::from_f64(0.0);
                };
                let (pct, covered, total) = if method_name == "get_inst_coverage" {
                    self.cg_instance_counts(handle)
                } else {
                    self.cg_type_counts(&cg_name)
                };
                self.cg_assign_counts(_args, covered, total);
                Value::from_f64(pct)
            }
            "start" | "stop" => {
                // §19.8: a stopped instance ignores its samples.
                if let Some(Some(inst)) = self.cg_heap.get_mut(handle) {
                    inst.stopped = method_name == "stop";
                }
                Value::zero(32)
            }
            "sample" => {
                // §19.8.1 `with function sample(formals)`: bind the call's
                // arguments to the formals (fitted to their declared width)
                // for the duration of this sample. They were dropped before,
                // so every coverpoint over a sample argument read x.
                let formals: Vec<crate::ast::decl::FunctionPort> = self
                    .cg_heap
                    .get(handle)
                    .and_then(|x| x.as_ref())
                    .and_then(|i| self.module.covergroups.get(&i.cg_name))
                    .map(|d| d.sample_ports.clone())
                    .unwrap_or_default();
                // §13.5.3–§13.5.4: resolve named arguments (`.name(expr)`) and
                // omitted positional slots (`, expr, `) to formal order.
                let normalized = Self::normalize_call_args(&formals, _args);
                let args = normalized.as_deref().unwrap_or(_args);
                let mut frame: HashMap<String, Value> = HashMap::default();
                for (i, port) in formals.iter().enumerate() {
                    let mut v = match args.get(i) {
                        Some(a) => self.eval_expr(a),
                        None => match &port.default {
                            Some(d) => self.eval_expr(d),
                            None => Value::zero(32),
                        },
                    };
                    if let Some(inst) = self.cg_heap[handle].as_ref() {
                        match self.cg_sample_type(&inst.cg_name, inst.owner, &port.data_type) {
                            SampleType::Real => v = Value::from_f64(v.to_f64()),
                            SampleType::Integral(w, signed) => {
                                if v.is_real {
                                    v = Value::from_real_wrapped(v.to_f64(), w);
                                } else if w > 0 && w != v.width {
                                    v = v.resize(w);
                                }
                                v.is_signed = signed;
                            }
                            SampleType::Other => {}
                        }
                    }
                    frame.insert(port.name.name.clone(), v);
                }
                self.sample_covergroup_with(handle, frame, None);
                Value::zero(32)
            }
            _ => Value::zero(32),
        }
    }

    /// §19.8 get_inst_coverage(): coverage of a single instance.
    pub(super) fn calculate_coverage(&self, handle: usize) -> f64 {
        let inst = if let Some(Some(i)) = self.cg_heap.get(handle) {
            i
        } else {
            return 0.0;
        };
        self.coverage_over_instances(&inst.cg_name, std::slice::from_ref(&inst))
    }

    /// §19.8/§19.11 get_coverage(): TYPE coverage — merged over every
    /// live instance of the covergroup type (a bin counts as covered
    /// when ANY instance hit it).
    pub(super) fn calculate_type_coverage(&self, cg_name: &str) -> f64 {
        let groups = self.cg_type_instances(cg_name);
        let insts: Vec<_> = groups.iter().map(|g| g.as_ref()).collect();
        if insts.is_empty() {
            return 0.0;
        }
        if self.cg_merge_instances(cg_name) {
            self.coverage_over_instances(cg_name, &insts)
        } else {
            // §19.11 `type_option.merge_instances = 0` (the default): type
            // coverage is the weighted average of the instances' coverages
            // using each instance's `option.weight` (§19.7, #1883).
            let def = self.module.covergroups.get(cg_name);
            let mut weighted_sum = 0.0f64;
            let mut total_weight = 0.0f64;
            for i in &insts {
                let w = i
                    .options
                    .get("weight")
                    .and_then(|v| v.to_i64())
                    .or_else(|| {
                        let d = def?;
                        let scope = Self::cg_bin_scope(i);
                        self.cg_option_i64(d, &[], "weight", &scope)
                    })
                    .unwrap_or(1)
                    .max(0) as f64;
                if w > 0.0 {
                    weighted_sum +=
                        w * self.coverage_over_instances(cg_name, std::slice::from_ref(i));
                    total_weight += w;
                }
            }
            if total_weight > 0.0 {
                weighted_sum / total_weight
            } else {
                0.0
            }
        }
    }

    /// `type_option.merge_instances = 1`: type coverage is computed over
    /// the union of the instances' bins instead of averaged.
    pub(super) fn cg_merge_instances(&self, cg_name: &str) -> bool {
        if let Some(v) = self
            .cg_type_options
            .get(cg_name)
            .and_then(|t| t.get("merge_instances"))
        {
            return v.to_u64().unwrap_or(0) != 0;
        }
        self.module.covergroups.get(cg_name).is_some_and(|d| {
            d.items.iter().any(|it| {
                matches!(it, CovergroupItem::TypeOption { name, val }
                    if name == "merge_instances"
                        && super::elaborate::const_eval_i64_with_params(val, None).unwrap_or(0) != 0)
            })
        })
    }

    /// IEEE 1800-2017 §19.8/§19.11 coverage of a covergroup over `insts`:
    /// one instance for get_inst_coverage, every instance of the type for a
    /// merged get_coverage.
    ///
    /// Each coverpoint and cross contributes the fraction of its bins that
    /// were hit at least `option.at_least` times (hits summed over `insts`),
    /// weighted by its `option.weight`; a crossed variable with no
    /// coverpoint of its own is an implicit coverpoint of weight 1 (§19.6).
    /// A coverpoint or cross with no bin left (every bin ignored) is
    /// excluded from both the numerator and the denominator
    /// (§19.11.1(a)/§19.11.2(a)). A covergroup with no items has 100%
    /// coverage.
    pub(super) fn coverage_over_instances(
        &self,
        cg_name: &str,
        insts: &[&CovergroupInstance],
    ) -> f64 {
        let def = if let Some(d) = self.cg_bound_definition(cg_name, insts) {
            d
        } else {
            return 0.0;
        };
        let mut total_weight = 0.0f64;
        let mut coverage_sum = 0.0f64;
        let mut excluded_weight = 0.0f64;
        for item in &def.items {
            if let Some((covered, total, weight)) = self.cg_item_counts(def, item, insts) {
                if total == 0 {
                    excluded_weight += weight;
                    continue;
                }
                total_weight += weight;
                coverage_sum += Self::cg_fraction(covered, total) * weight;
            }
        }
        let at_least = self.cg_at_least(def, &[], insts);
        for name in Self::cg_implicit_points(def) {
            let (covered, total) = self.cg_implicit_point_counts(def, &name, insts, at_least);
            if total == 0 {
                continue;
            }
            total_weight += 1.0;
            coverage_sum += Self::cg_fraction(covered, total);
        }
        if total_weight == 0.0 {
            // No item contributes: the covergroup denominator is zero
            // (§19.11). That case is unchanged here — a covergroup whose
            // only items are excluded with nonzero weight still reports
            // 0.0, and one with no items (or only zero-weight items)
            // still reports 100.0.
            if excluded_weight > 0.0 {
                0.0
            } else {
                100.0
            }
        } else {
            (coverage_sum / total_weight) * 100.0
        }
    }

    pub(super) fn cg_fraction(covered: u64, total: u64) -> f64 {
        if total == 0 {
            0.0
        } else {
            (covered as f64 / total as f64).min(1.0)
        }
    }

    /// Coverage (percent) of one coverpoint or cross queried directly.
    /// With no bin left the denominator is zero: 0.0 for a nonzero
    /// weight, 100.0 for weight 0 (§19.11.1(b)(c)/§19.11.2(b)(c)); the
    /// covered/total counts themselves stay 0/0 (§19.11.1(d)/§19.11.2(d)).
    pub(super) fn cg_item_pct(covered: u64, total: u64, weight: f64) -> f64 {
        if total == 0 {
            if weight == 0.0 {
                100.0
            } else {
                0.0
            }
        } else {
            Self::cg_fraction(covered, total) * 100.0
        }
    }

    /// Crossed variables that have no coverpoint of their own (§19.6), in
    /// first-seen order.
    pub(super) fn cg_implicit_points(def: &crate::ast::decl::CovergroupDeclaration) -> Vec<String> {
        let declared: HashSet<&str> = def
            .items
            .iter()
            .filter_map(|it| match it {
                CovergroupItem::Coverpoint(cp) => cp.name.as_ref().map(|n| n.name.as_str()),
                _ => None,
            })
            .collect();
        let mut out: Vec<String> = Vec::new();
        for it in &def.items {
            if let CovergroupItem::Cross(cr) = it {
                for id in &cr.items {
                    if !declared.contains(id.name.as_str()) && !out.contains(&id.name) {
                        out.push(id.name.clone());
                    }
                }
            }
        }
        out
    }

    /// Automatic-bin shape over a sampled width (§19.5.1): (value space,
    /// values per bin, bin count).
    pub(super) fn cg_auto_shape(width: u32, auto_bin_max: u64) -> (u64, u64, u64) {
        let space = if width >= 63 { u64::MAX } else { 1u64 << width };
        if space <= auto_bin_max {
            (space, 1, space)
        } else {
            (space, (space / auto_bin_max).max(1), auto_bin_max)
        }
    }

    /// The automatic bin of value `v`, or None outside the value space.
    pub(super) fn cg_auto_bin_of(v: i64, (space, group, nbins): (u64, u64, u64)) -> Option<u64> {
        if v < 0 || (space != u64::MAX && v as u64 >= space) {
            return None;
        }
        Some((v as u64 / group).min(nbins.saturating_sub(1)))
    }

    /// The class an embedded covergroup belongs to (`Class::cg`), when
    /// the covergroup was declared in a class body. The qualification
    /// lives on the instance's covergroup name, not the declaration's.
    fn cg_embedded_class(
        def: &CovergroupDeclaration,
        insts: &[&CovergroupInstance],
    ) -> Option<String> {
        insts
            .first()
            .map(|i| i.cg_name.as_str())
            .into_iter()
            .chain(std::iter::once(def.name.name.as_str()))
            .find_map(|n| {
                n.rsplit_once("::")
                    .map(|(c, _)| c.to_string())
                    .filter(|c| !c.is_empty() && !c.contains('.'))
            })
    }

    /// The declared type of the plain name `name` where covergroup
    /// `def` was declared: a constructor/sample formal, a property of
    /// the embedding class, then a design variable.
    pub(super) fn cg_name_decl_type(
        &self,
        def: &CovergroupDeclaration,
        name: &str,
        insts: &[&CovergroupInstance],
    ) -> Option<DataType> {
        if let Some(port) = def
            .ports
            .iter()
            .chain(&def.sample_ports)
            .find(|p| p.name.name == name)
        {
            return Some(port.data_type.clone());
        }
        if let Some(class) = Self::cg_embedded_class(def, insts)
            && let Some((dt, dims)) = self.class_property_decl_type(&class, name)
            && dims.is_empty()
        {
            return Some(dt);
        }
        if let Some(dt) = self.module.var_decl_types.get(name) {
            return Some(dt.clone());
        }
        for cg_name in insts
            .first()
            .map(|i| i.cg_name.as_str())
            .into_iter()
            .chain(std::iter::once(def.name.name.as_str()))
        {
            if !cg_name.contains("::")
                && let Some((scope, _)) = cg_name.rsplit_once('.')
                && let Some(dt) = self
                    .module
                    .var_decl_types
                    .get(&format!("{scope}.{name}"))
            {
                return Some(dt.clone());
            }
        }
        self.var_typedef_types
            .get(name)
            .map(|tn| Self::scoped_type_ref(tn))
    }

    /// The declared type of a coverpoint expression, for the shapes a
    /// coverpoint commonly samples: a variable, a class property, a
    /// cast, or a function call. `None` when the shape is not typed
    /// here; such a point keeps the width-based automatic bins.
    pub(super) fn cg_expr_decl_type(
        &self,
        def: &CovergroupDeclaration,
        e: &Expression,
        insts: &[&CovergroupInstance],
    ) -> Option<DataType> {
        match &e.kind {
            ExprKind::Paren(x) => self.cg_expr_decl_type(def, x, insts),
            ExprKind::Ident(h) => {
                if h.path.len() == 1 && h.path[0].selects.is_empty() {
                    self.cg_name_decl_type(def, &h.path[0].name.name, insts)
                } else if h.path.len() == 2 && h.path.iter().all(|s| s.selects.is_empty()) {
                    let root = &h.path[0].name.name;
                    let member = &h.path[1].name.name;
                    if let Some(class) = self.class_of_var(root)
                        && let Some((dt, dims)) =
                            self.class_property_decl_type(&class, member)
                        && dims.is_empty()
                    {
                        return Some(dt);
                    }
                    self.module
                        .var_decl_types
                        .get(&format!("{root}.{member}"))
                        .cloned()
                } else {
                    None
                }
            }
            ExprKind::MemberAccess(bx) => {
                let class = match &bx.expr.kind {
                    ExprKind::This => Self::cg_embedded_class(def, insts),
                    ExprKind::Ident(h)
                        if h.path.len() == 1 && h.path[0].selects.is_empty() =>
                    {
                        self.class_of_var(&h.path[0].name.name)
                    }
                    _ => None,
                }?;
                let (dt, dims) = self.class_property_decl_type(&class, &bx.member.name)?;
                dims.is_empty().then_some(dt)
            }
            ExprKind::Call(bx) => {
                let ExprKind::Ident(h) = &bx.func.kind else {
                    return None;
                };
                if h.path.len() != 1 || !h.path[0].selects.is_empty() {
                    return None;
                }
                self.module
                    .functions
                    .get(&h.path[0].name.name)
                    .map(|fd| fd.return_type.clone())
            }
            ExprKind::SystemCall(bx) => match bx.name.as_str() {
                "$__xz_type_cast" => match bx.args.first().map(|a| &a.kind) {
                    Some(ExprKind::TypeLiteral(dt)) => Some((**dt).clone()),
                    _ => None,
                },
                "$__xz_named_cast" => bx
                    .args
                    .first()
                    .and_then(|a| self.named_cast_key(a))
                    .map(|k| Self::scoped_type_ref(&k)),
                _ => None,
            },
            _ => None,
        }
    }

    /// §19.5.3: the named constants `(name, signed value)` of the enum
    /// type `dt` denotes, following typedef aliases. An enum
    /// coverpoint's automatic bins are one per constant — the base
    /// width and `option.auto_bin_max` do not enter into it. `None`
    /// for any other type, including a packed array of an enum.
    fn cg_enum_members_of_dt(
        &self,
        def: &CovergroupDeclaration,
        dt: &DataType,
        insts: &[&CovergroupInstance],
    ) -> Option<Vec<(String, i64)>> {
        let sign_extend = |raw: Vec<(String, u64)>, width: u32, signed: bool| {
            raw.into_iter()
                .map(|(n, v)| {
                    let v = if signed && width > 0 && width < 64 && (v >> (width - 1)) & 1 == 1 {
                        (v | !((1u64 << width) - 1)) as i64
                    } else {
                        v as i64
                    };
                    (n, v)
                })
                .collect::<Vec<_>>()
        };
        let mut cur = dt.clone();
        let mut named: Option<Vec<(String, u64)>> = None;
        for _ in 0..16 {
            match &cur {
                DataType::Enum(et) => {
                    if !et.dimensions.is_empty() {
                        return None;
                    }
                    let width = super::elaborate::resolve_type_width(
                        &cur,
                        Some(&self.module.parameters),
                        Some(&self.module.typedefs),
                    )
                    .max(1);
                    let signed = super::elaborate::is_type_signed_resolved(
                        &cur,
                        &self.module.typedef_types,
                    );
                    let members = match named {
                        Some(raw) => sign_extend(raw, width, signed),
                        None => super::elaborate::enum_members_values(
                            et,
                            width,
                            signed,
                            &self.module.parameters,
                        )
                        .into_iter()
                        .filter_map(|(n, _, v)| v.to_i64().map(|i| (n, i)))
                        .collect(),
                    };
                    return (!members.is_empty()).then_some(members);
                }
                DataType::TypeReference {
                    name, dimensions, ..
                } => {
                    if !dimensions.is_empty() {
                        return None;
                    }
                    if named.is_none() {
                        let key = if name.has_scope() {
                            name.qualified()
                        } else {
                            name.name.name.clone()
                        };
                        named = self.module.enum_members.get(&key).cloned();
                    }
                    let next = if name.has_scope() {
                        super::elaborate::lookup_scoped_type(
                            name,
                            &self.module.typedef_types,
                        )
                        .cloned()
                    } else {
                        Self::cg_embedded_class(def, insts)
                            .and_then(|c| {
                                self.class_local_typedef(&c, &name.name.name).cloned()
                            })
                            .or_else(|| self.lookup_typedef_target(&name.name.name))
                    };
                    match next {
                        Some(n) => cur = n,
                        None => break,
                    }
                }
                _ => return None,
            }
        }
        // The declaration itself is out of reach (a class-scoped
        // typedef): the elaborated member table still names the
        // constants, and a member constant carries the base type.
        let raw = named.filter(|m| !m.is_empty())?;
        let first = self.module.parameters.get(&raw[0].0);
        let width = first.map_or(32, |v| v.width).max(1);
        let signed = first.is_some_and(|v| v.is_signed);
        Some(sign_extend(raw, width, signed))
    }

    /// §19.5.3 enum constants of a coverpoint expression, when the
    /// expression is enum-typed.
    fn cg_enum_members(
        &self,
        def: &CovergroupDeclaration,
        e: &Expression,
        insts: &[&CovergroupInstance],
    ) -> Option<Vec<(String, i64)>> {
        let dt = self.cg_expr_decl_type(def, e, insts)?;
        self.cg_enum_members_of_dt(def, &dt, insts)
    }

    /// §19.5.3/§19.6 enum constants of a crossed variable with no
    /// coverpoint of its own, when the variable is enum-typed.
    fn cg_enum_members_named(
        &self,
        def: &CovergroupDeclaration,
        name: &str,
        insts: &[&CovergroupInstance],
    ) -> Option<Vec<(String, i64)>> {
        let dt = self.cg_name_decl_type(def, name, insts)?;
        self.cg_enum_members_of_dt(def, &dt, insts)
    }

    /// One automatic bin per enum constant (§19.5.3), named
    /// `auto[<constant>]`, less any constant an `ignore_bins` or
    /// `illegal_bins` value excludes.
    fn cg_enum_auto_bins(
        members: Vec<(String, i64)>,
        excl: &[(i64, i64)],
    ) -> Vec<CgBin> {
        members
            .into_iter()
            .filter(|(_, v)| !Self::cg_in_ranges(*v, excl))
            .map(|(n, v)| CgBin {
                key: None,
                name: format!("auto[{n}]"),
                ranges: vec![(v, v)],
            })
            .collect()
    }

    /// Width of the values sampled for `name`, else `hint`, else 1.
    pub(super) fn cg_sampled_width(
        name: &str,
        insts: &[&CovergroupInstance],
        hint: Option<u32>,
    ) -> u32 {
        insts
            .iter()
            .filter_map(|i| i.point_hits.get(name))
            .flat_map(|h| h.keys())
            .next()
            .map(|v| v.width)
            .or(hint)
            .unwrap_or(1)
    }

    /// Covered and total automatic bins of an implicit coverpoint (§19.6).
    /// An enum variable's bins are its named constants (§19.5.3).
    pub(super) fn cg_implicit_point_counts(
        &self,
        def: &CovergroupDeclaration,
        name: &str,
        insts: &[&CovergroupInstance],
        at_least: u64,
    ) -> (u64, u64) {
        if let Some(members) = self.cg_enum_members_named(def, name, insts) {
            let mut hits = vec![0u64; members.len()];
            for i in insts {
                for (v, &c) in i.point_hits.get(name).into_iter().flatten() {
                    if v.has_xz() {
                        continue;
                    }
                    if let Some(sv) = v.to_i64() {
                        for (k, (_, mv)) in members.iter().enumerate() {
                            if sv == *mv {
                                hits[k] += c;
                            }
                        }
                    }
                }
            }
            let covered = hits.iter().filter(|&&c| c >= at_least).count() as u64;
            return (covered, members.len() as u64);
        }
        let shape = Self::cg_auto_shape(Self::cg_sampled_width(name, insts, None), 64);
        let mut hits: HashMap<u64, u64> = HashMap::default();
        for i in insts {
            for (v, &c) in i.point_hits.get(name).into_iter().flatten() {
                if v.has_xz() {
                    continue;
                }
                if let Some(b) = Self::cg_auto_bin_of(v.to_u64().unwrap_or(0) as i64, shape) {
                    *hits.entry(b).or_insert(0) += c;
                }
            }
        }
        let covered = hits.values().filter(|&&c| c >= at_least).count() as u64;
        (covered, shape.2)
    }

    /// Covered and total bins, and the weight, of ONE coverpoint or cross.
    pub(super) fn cg_named_item_counts(
        &self,
        cg_name: &str,
        item_name: &str,
        insts: &[&CovergroupInstance],
    ) -> Option<(u64, u64, f64)> {
        let def = self.cg_bound_definition(cg_name, insts)?;
        let item = def.items.iter().find(|it| match it {
            CovergroupItem::Coverpoint(cp) => cp.name.as_ref().is_some_and(|n| n.name == item_name),
            CovergroupItem::Cross(cr) => cr.name.as_ref().is_some_and(|n| n.name == item_name),
            _ => false,
        });
        match item {
            Some(item) => self.cg_item_counts(def, item, insts),
            None if Self::cg_implicit_points(def).iter().any(|n| n == item_name) => {
                let at_least = self.cg_at_least(def, &[], insts);
                let (c, t) = self.cg_implicit_point_counts(def, item_name, insts, at_least);
                Some((c, t, 1.0))
            }
            None => None,
        }
    }

    /// Constant bounds of one bin range (`v` or `[lo:hi]`), with §19.3
    /// constructor formals and parameters visible.
    pub(super) fn cg_range_bounds(
        &self,
        r: &ConstraintRange,
        ctor: &[(String, Value)],
    ) -> Option<(i64, i64)> {
        let ev = |e: &Expression| self.cg_const_i64(e, ctor);
        match r {
            ConstraintRange::Value(e) => ev(e).map(|v| (v, v)),
            ConstraintRange::Range { lo, hi } => {
                let (l, h) = (ev(lo)?, ev(hi)?);
                Some((l.min(h), l.max(h)))
            }
        }
    }

    /// Constant value of a bin bound or option: constructor formals and the
    /// owning class's value parameters first, then the design's parameters,
    /// then both together (`[K:N+M]` mixing the two scopes).
    pub(super) fn cg_const_i64(&self, e: &Expression, ctor: &[(String, Value)]) -> Option<i64> {
        if ctor.is_empty() {
            return super::elaborate::const_eval_i64_with_params(e, Some(&self.module.parameters));
        }
        let params: HashMap<String, Value> = ctor.iter().cloned().collect();
        if let Some(v) = super::elaborate::const_eval_i64_with_params(e, Some(&params)) {
            return Some(v);
        }
        if let Some(v) =
            super::elaborate::const_eval_i64_with_params(e, Some(&self.module.parameters))
        {
            return Some(v);
        }
        let all = super::elaborate::ParamEnv::Overlay {
            base: &self.module.parameters,
            top: &params,
        };
        super::elaborate::const_eval_i64_with_params_env(e, Some(&all))
    }

    /// The names a bin bound or option of covergroup instance `inst` sees
    /// besides the design's parameters: its constructor formals, then the
    /// owning specialization's value parameters (§19.5, §8.25).
    pub(super) fn cg_bin_scope(
        inst: &CovergroupInstance,
    ) -> std::borrow::Cow<'_, [(String, Value)]> {
        if inst.class_params.is_empty() {
            return std::borrow::Cow::Borrowed(inst.ctor_args.as_slice());
        }
        let mut v = inst.class_params.clone();
        v.extend(inst.ctor_args.iter().cloned());
        std::borrow::Cow::Owned(v)
    }

    /// §19.7 option `name` of a coverpoint or cross (`item_opts`), else
    /// the covergroup's own `option.name`.
    pub(super) fn cg_option_i64(
        &self,
        def: &crate::ast::decl::CovergroupDeclaration,
        item_opts: &[(String, Expression)],
        name: &str,
        ctor: &[(String, Value)],
    ) -> Option<i64> {
        item_opts
            .iter()
            .find_map(|(n, v)| (n == name).then(|| self.cg_const_i64(v, ctor)).flatten())
            .or_else(|| {
                def.items.iter().find_map(|it| match it {
                    CovergroupItem::Option { name: n, val } if n == name => {
                        self.cg_const_i64(val, ctor)
                    }
                    _ => None,
                })
            })
    }

    /// §19.7 (#1883): resolve an item/instance option with precedence:
    /// item declaration option > procedural instance write (`cg.option.<name>`)
    /// (for a single instance) > covergroup declaration option.
    pub(super) fn cg_inst_option_i64(
        &self,
        def: &crate::ast::decl::CovergroupDeclaration,
        item_opts: &[(String, Expression)],
        name: &str,
        insts: &[&CovergroupInstance],
        ctor: &[(String, Value)],
    ) -> Option<i64> {
        item_opts
            .iter()
            .find_map(|(n, v)| (n == name).then(|| self.cg_const_i64(v, ctor)).flatten())
            .or_else(|| {
                if insts.len() == 1 {
                    insts[0].options.get(name).and_then(|v| v.to_i64())
                } else {
                    None
                }
            })
            .or_else(|| {
                def.items.iter().find_map(|it| match it {
                    CovergroupItem::Option { name: n, val } if n == name => {
                        self.cg_const_i64(val, ctor)
                    }
                    _ => None,
                })
            })
    }

    /// §19.7 `option.at_least` (default 1) of an item. §19.11.1: in a
    /// cumulative computation a bin is covered only when its cumulative
    /// hit count reaches the maximum `at_least` of all the instances
    /// being accumulated, each instance's option seeing its own
    /// constructor formals.
    pub(super) fn cg_at_least(
        &self,
        def: &crate::ast::decl::CovergroupDeclaration,
        item_opts: &[(String, Expression)],
        insts: &[&CovergroupInstance],
    ) -> u64 {
        if insts.is_empty() {
            return self
                .cg_inst_option_i64(def, item_opts, "at_least", insts, &[])
                .unwrap_or(1)
                .max(1) as u64;
        }
        insts
            .iter()
            .map(|i| {
                let scope = Self::cg_bin_scope(i);
                self.cg_inst_option_i64(
                    def,
                    item_opts,
                    "at_least",
                    std::slice::from_ref(i),
                    &scope,
                )
                .unwrap_or(1)
                .max(1) as u64
            })
            .max()
            .unwrap_or(1)
    }

    /// §19.5.6 / §19.5.7: values of `ignore_bins` and `illegal_bins` are
    /// excluded from every other bin of the coverpoint (explicit, array
    /// and automatic), so they count neither toward the bins nor toward
    /// the coverage denominator. Merged, sorted, inclusive ranges. This
    /// is the static shape, so a bin with an `iff` guard (§19.5) is left
    /// out: its exclusion is conditional, the values stay countable
    /// while the guard is false, and sampling applies the exclusion
    /// only while the guard holds.
    pub(super) fn cg_excluded_ranges(
        &self,
        cp: &crate::ast::decl::Coverpoint,
        ctor: &[(String, Value)],
    ) -> Vec<(i64, i64)> {
        let v: Vec<(i64, i64)> = cp
            .bins
            .iter()
            .filter(|b| {
                matches!(
                    b.kind,
                    crate::ast::decl::CoverBinKind::Ignore
                        | crate::ast::decl::CoverBinKind::Illegal
                ) && !b.is_wildcard
                    && b.transitions.is_empty()
                    && b.iff_guard.is_none()
            })
            .flat_map(|b| self.cg_bin_value_ranges(b, ctor))
            .collect();
        Self::cg_merge_ranges(v)
    }

    pub(super) fn cg_merge_ranges(mut v: Vec<(i64, i64)>) -> Vec<(i64, i64)> {
        v.sort_unstable();
        let mut merged: Vec<(i64, i64)> = Vec::new();
        for (l, h) in v {
            match merged.last_mut() {
                Some(last) if l <= last.1.saturating_add(1) => last.1 = last.1.max(h),
                _ => merged.push((l, h)),
            }
        }
        merged
    }

    pub(super) fn cg_in_ranges(v: i64, ranges: &[(i64, i64)]) -> bool {
        ranges.iter().any(|&(l, h)| v >= l && v <= h)
    }

    /// Number of values in `[lo, hi]` not covered by `excl` (merged ranges).
    pub(super) fn cg_count_outside(lo: i64, hi: i64, excl: &[(i64, i64)]) -> u64 {
        if hi < lo {
            return 0;
        }
        let mut n = (hi - lo) as u64 + 1;
        for &(el, eh) in excl {
            let (a, b) = (el.max(lo), eh.min(hi));
            if a <= b {
                n -= (b - a) as u64 + 1;
            }
        }
        n
    }

    /// The bins of a coverpoint that count toward coverage (§19.5): its
    /// explicit `bins`, or automatic bins when it declares none.
    pub(super) fn cg_point_shape(
        &self,
        def: &crate::ast::decl::CovergroupDeclaration,
        cp: &crate::ast::decl::Coverpoint,
        insts: &[&CovergroupInstance],
        width_hint: Option<u32>,
    ) -> CpShape {
        let scope = insts
            .first()
            .map(|i| Self::cg_bin_scope(i))
            .unwrap_or_default();
        let ctor: &[(String, Value)] = &scope;
        let cp_name = Self::cg_point_name(cp);
        if cp.is_real
            || insts
                .first()
                .is_some_and(|i| i.real_points.contains(&cp_name))
        {
            use crate::ast::decl::CoverBinKind;
            let excl = Self::cg_merge_ranges(
                cp.bins
                    .iter()
                    .filter(|b| matches!(b.kind, CoverBinKind::Ignore | CoverBinKind::Illegal))
                    .flat_map(|b| self.cg_real_ranges(&b.values, ctor))
                    .collect(),
            );
            let mut bins = Vec::new();
            for b in cp.bins.iter().filter(|b| b.kind == CoverBinKind::Bins) {
                let key = format!("{}.{}", cp_name, b.name.name);
                if b.array_form
                    && let Some(array) = self.cg_real_array_bins(def, cp, b, &key, ctor, None)
                {
                    bins.extend(array);
                } else {
                    bins.push(CgBin {
                        key: Some(key),
                        name: b.name.name.clone(),
                        ranges: self.cg_real_ranges(&b.values, ctor),
                    });
                }
            }
            bins.retain(|b| {
                b.ranges
                    .iter()
                    .any(|&(lo, hi)| !excl.iter().any(|&(l, h)| l <= lo && hi <= h))
            });
            return CpShape {
                bins,
                auto: None,
                enum_auto: false,
                excl,
            };
        }
        let excl = self.cg_excluded_ranges(cp, ctor);
        let explicit: Vec<&crate::ast::decl::CoverBin> = cp
            .bins
            .iter()
            .filter(|b| matches!(b.kind, crate::ast::decl::CoverBinKind::Bins))
            .collect();
        if explicit.is_empty() {
            // §19.5.3: an enum coverpoint's automatic bins are one per
            // named constant; the base width and `option.auto_bin_max`
            // apply only to any other integral coverpoint.
            if let Some(members) = self.cg_enum_members(def, &cp.expr, insts) {
                return CpShape {
                    bins: Self::cg_enum_auto_bins(members, &excl),
                    auto: None,
                    enum_auto: true,
                    excl,
                };
            }
            let auto_bin_max = self
                .cg_inst_option_i64(def, &cp.options, "auto_bin_max", insts, ctor)
                .filter(|&n| n > 0)
                .unwrap_or(64) as u64;
            let (space, group, nbins) = Self::cg_auto_shape(
                Self::cg_sampled_width(&cp_name, insts, width_hint),
                auto_bin_max,
            );
            // An automatic bin wholly excluded by ignore/illegal values
            // has no value associated with it and does not contribute
            // (§19.11.1); a partly excluded bin keeps its remaining
            // values.
            let mut bins = Vec::new();
            if group == 1 && space <= 1 << 20 {
                for v in 0..space as i64 {
                    if !Self::cg_in_ranges(v, &excl) {
                        bins.push(CgBin {
                            key: None,
                            name: format!("auto[{}]", v),
                            ranges: vec![(v, v)],
                        });
                    }
                }
            } else {
                for k in 0..nbins {
                    let lo = (k * group) as i64;
                    let hi = if k + 1 == nbins {
                        space.saturating_sub(1).min(i64::MAX as u64) as i64
                    } else {
                        ((k + 1) * group - 1) as i64
                    };
                    if Self::cg_count_outside(lo, hi, &excl) == 0 {
                        continue;
                    }
                    bins.push(CgBin {
                        key: None,
                        name: format!("auto[{}]", k),
                        ranges: vec![(lo, hi)],
                    });
                }
            }
            return CpShape {
                bins,
                auto: Some((space, group, nbins)),
                enum_auto: false,
                excl,
            };
        }
        let ignored = self.cg_ignored_sequences(cp, ctor);
        let mut bins = Vec::new();
        for b in &explicit {
            let key = format!("{}.{}", cp_name, b.name.name);
            let constant = b
                .values
                .iter()
                .all(|r| self.cg_range_bounds(r, ctor).is_some());
            let ranges = self.cg_bin_value_ranges(b, ctor);
            if b.array_form && !b.transitions.is_empty() {
                // §19.5.2 `name[] = (...)`: one bin per value sequence.
                for (label, atoms) in self.cg_trans_sequences(b, ctor) {
                    if !Self::cg_trans_remains(&atoms, &ignored) {
                        continue;
                    }
                    bins.push(CgBin {
                        key: Some(format!("{}[{}]", key, label.unwrap_or_default())),
                        name: b.name.name.clone(),
                        ranges: Vec::new(),
                    });
                }
            } else if b.array_form && b.array_size.is_some() && !b.is_wildcard {
                // §19.5.1 `name[N]`: bins `cp.name[0]` .. `cp.name[N-1]`; one
                // whose values are all excluded, or that got none, is not a
                // bin.
                if let Some(fa) = self.cg_fixed_array(b, ctor) {
                    for j in 0..fa.0 {
                        let r = Self::cg_fixed_bin_ranges(j, &fa);
                        if r.iter()
                            .any(|&(l, h)| Self::cg_count_outside(l, h, &excl) > 0)
                        {
                            bins.push(CgBin {
                                key: Some(format!("{}[{}]", key, j)),
                                name: b.name.name.clone(),
                                ranges: r,
                            });
                        }
                    }
                }
            } else if b.array_form && !b.is_wildcard {
                // §19.5.1 `name[]`: one bin per value, `cp.name[<value>]`;
                // §19.5.1.1 only the values its `with` filter admits.
                let mut n = 0u64;
                for (l, h) in Self::cg_merge_ranges(ranges) {
                    for v in l..=h {
                        if n >= 1 << 20 {
                            break;
                        }
                        if !Self::cg_in_ranges(v, &excl) {
                            bins.push(CgBin {
                                key: Some(format!("{}[{}]", key, v)),
                                name: b.name.name.clone(),
                                ranges: vec![(v, v)],
                            });
                            n += 1;
                        }
                    }
                }
            } else if !b.transitions.is_empty()
                && !ignored.is_empty()
                && !self
                    .cg_trans_sequences(b, ctor)
                    .iter()
                    .any(|(_, atoms)| Self::cg_trans_remains(atoms, &ignored))
            {
                // §19.5.5: every sequence of the bin contains an ignored one.
            } else if (b.values.is_empty() && b.set_expr.is_none())
                || !constant
                || ranges
                    .iter()
                    .any(|&(l, h)| Self::cg_count_outside(l, h, &excl) > 0)
            {
                // A scalar bin exists unless every one of its values is
                // excluded or filtered out by its `with` (bins whose ranges
                // are not constants, and transition/wildcard bins, always
                // count).
                bins.push(CgBin {
                    key: Some(key),
                    name: b.name.name.clone(),
                    ranges,
                });
            }
        }
        CpShape {
            bins,
            auto: None,
            enum_auto: false,
            excl,
        }
    }

    /// Hits of each bin of `shape` for the coverpoint `cp_name`, summed
    /// over `insts`.
    pub(super) fn cg_shape_hits(
        cp_name: &str,
        shape: &CpShape,
        insts: &[&CovergroupInstance],
    ) -> Vec<u64> {
        let mut hits = vec![0u64; shape.bins.len()];
        if shape.enum_auto {
            // §19.5.3: a sampled value hits the bin of its named
            // constant, by signed value; any other value hits none.
            for i in insts {
                for (v, &c) in i.point_hits.get(cp_name).into_iter().flatten() {
                    if v.has_xz() {
                        continue;
                    }
                    let Some(sv) = v.to_i64() else {
                        continue;
                    };
                    if Self::cg_in_ranges(sv, &shape.excl) {
                        continue;
                    }
                    for (k, b) in shape.bins.iter().enumerate() {
                        if Self::cg_in_ranges(sv, &b.ranges) {
                            hits[k] += c;
                        }
                    }
                }
            }
            return hits;
        }
        match shape.auto {
            Some(auto) => {
                let index: HashMap<i64, usize> = shape
                    .bins
                    .iter()
                    .enumerate()
                    .map(|(k, b)| (b.ranges[0].0, k))
                    .collect();
                for i in insts {
                    for (v, &c) in i.point_hits.get(cp_name).into_iter().flatten() {
                        if v.has_xz() {
                            continue;
                        }
                        let v = v.to_u64().unwrap_or(0) as i64;
                        if Self::cg_in_ranges(v, &shape.excl) {
                            continue;
                        }
                        if let Some(b) = Self::cg_auto_bin_of(v, auto) {
                            let lo = (b * auto.1) as i64;
                            if let Some(&k) = index.get(&lo) {
                                hits[k] += c;
                            }
                        }
                    }
                }
            }
            None => {
                for (k, b) in shape.bins.iter().enumerate() {
                    if let Some(key) = &b.key {
                        hits[k] = insts
                            .iter()
                            .filter_map(|i| i.bin_hits.get(key))
                            .sum::<u64>();
                    }
                }
            }
        }
        hits
    }

    /// The name a coverpoint is recorded under.
    pub(super) fn cg_point_name(cp: &crate::ast::decl::Coverpoint) -> String {
        cp.name
            .as_ref()
            .map(|n| n.name.clone())
            .unwrap_or_else(|| format!("{:?}", cp.expr))
    }

    /// The name a cross is recorded under.
    pub(super) fn cg_cross_name(cr: &crate::ast::decl::Cross) -> String {
        cr.name.as_ref().map(|n| n.name.clone()).unwrap_or_else(|| {
            cr.items
                .iter()
                .map(|i| i.name.as_str())
                .collect::<Vec<_>>()
                .join("_")
        })
    }

    /// The bins a crossed item contributes (§19.6): its coverpoint's bins,
    /// or automatic bins of the sampled width for a crossed variable.
    fn cg_cross_axis(
        &self,
        def: &crate::ast::decl::CovergroupDeclaration,
        name: &str,
        insts: &[&CovergroupInstance],
        width_hint: Option<u32>,
    ) -> CrossAxis {
        let cp = def.items.iter().find_map(|d| match d {
            CovergroupItem::Coverpoint(cp) if cp.name.as_ref().is_some_and(|n| n.name == name) => {
                Some(cp)
            }
            _ => None,
        });
        match cp {
            Some(cp) => CrossAxis {
                shape: self.cg_point_shape(def, cp, insts, width_hint),
                real: cp.is_real || insts.first().is_some_and(|i| i.real_points.contains(name)),
            },
            // §19.6/§19.5.3: a crossed enum variable's implicit
            // coverpoint bins are its named constants.
            None if let Some(members) = self.cg_enum_members_named(def, name, insts) => CrossAxis {
                real: false,
                shape: CpShape {
                    bins: Self::cg_enum_auto_bins(members, &[]),
                    auto: None,
                    enum_auto: true,
                    excl: Vec::new(),
                },
            },
            None => {
                let (space, group, nbins) =
                    Self::cg_auto_shape(Self::cg_sampled_width(name, insts, width_hint), 64);
                let bins = (0..nbins)
                    .map(|k| {
                        let lo = (k * group) as i64;
                        let hi = if k + 1 == nbins {
                            space.saturating_sub(1).min(i64::MAX as u64) as i64
                        } else {
                            ((k + 1) * group - 1) as i64
                        };
                        CgBin {
                            key: None,
                            name: format!("auto[{}]", k),
                            ranges: vec![(lo, hi)],
                        }
                    })
                    .collect();
                CrossAxis {
                    real: false,
                    shape: CpShape {
                        bins,
                        auto: Some((space, group, nbins)),
                        enum_auto: false,
                        excl: Vec::new(),
                    },
                }
            }
        }
    }

    /// Indices of the bins of `shape` that value `v` falls into.
    pub(super) fn cg_axis_bins_of(shape: &CpShape, v: i64) -> Vec<usize> {
        if Self::cg_in_ranges(v, &shape.excl) {
            return Vec::new();
        }
        if let Some(auto) = shape.auto {
            let Some(b) = Self::cg_auto_bin_of(v, auto) else {
                return Vec::new();
            };
            let lo = (b * auto.1) as i64;
            return shape
                .bins
                .iter()
                .position(|x| x.ranges[0].0 == lo)
                .into_iter()
                .collect();
        }
        shape
            .bins
            .iter()
            .enumerate()
            .filter(|(_, b)| Self::cg_in_ranges(v, &b.ranges))
            .map(|(k, _)| k)
            .collect()
    }

    /// The §19.11.3 name a bin is compared by when instances merge: its
    /// hit-counter key (`cp.b`, `cp.b[value]`, `cp.b[index]`,
    /// `cp.b[transition]`) for a declared bin, and its value range for
    /// an automatic bin (`auto[value]` / `auto[low:high]`; ignored
    /// values do not rename it).
    fn cg_bin_identity(bin: &CgBin) -> String {
        match &bin.key {
            Some(key) => key.clone(),
            None => format!("auto{:?}", bin.ranges),
        }
    }

    /// §19.11.3 merged counts of a cross over several instances (see
    /// `cg_item_counts`). `None` when an instance's product space is too
    /// large to enumerate, leaving the caller on the single-shape path.
    fn cg_cross_union_counts(
        &self,
        def: &crate::ast::decl::CovergroupDeclaration,
        cr: &crate::ast::decl::Cross,
        cr_name: &str,
        insts: &[&CovergroupInstance],
        at_least: u64,
    ) -> Option<(u64, u64)> {
        let user: Vec<&crate::ast::decl::CrossBin> = cr
            .bins
            .iter()
            .filter(|b| matches!(b.kind, crate::ast::decl::CoverBinKind::Bins))
            .collect();
        let mut auto: Vec<(Vec<String>, u64)> = Vec::new();
        let mut nonempty = vec![false; user.len()];
        for inst in insts {
            let axes: Vec<CrossAxis> = cr
                .items
                .iter()
                .map(|it| self.cg_cross_axis(def, &it.name, &[*inst], None))
                .collect();
            let n_prod = axes
                .iter()
                .fold(1u64, |t, a| t.saturating_mul(a.shape.bins.len() as u64));
            if n_prod == 0 || n_prod > 1 << 20 {
                return None;
            }
            let scope = Self::cg_bin_scope(inst);
            let ctor: &[(String, Value)] = &scope;
            let identity = |prod: &[usize]| -> Vec<String> {
                prod.iter()
                    .enumerate()
                    .map(|(k, &j)| Self::cg_bin_identity(&axes[k].shape.bins[j]))
                    .collect()
            };
            // Every automatic product of this instance joins the union,
            // hit or not; a user bin is in the union when some instance
            // has a product it selects.
            let mut prod = vec![0usize; axes.len()];
            'enumerate: loop {
                match self.cg_cross_owner(cr, &axes, &prod, ctor, None) {
                    CrossOwner::Excluded(_) => {}
                    CrossOwner::Auto => {
                        let id = identity(&prod);
                        if !auto.iter().any(|(n, _)| *n == id) {
                            auto.push((id, 0));
                        }
                    }
                    CrossOwner::User(js) => {
                        for j in js {
                            nonempty[j] = true;
                        }
                    }
                }
                for k in (0..prod.len()).rev() {
                    prod[k] += 1;
                    if prod[k] < axes[k].shape.bins.len() {
                        continue 'enumerate;
                    }
                    prod[k] = 0;
                }
                break;
            }
            for (t, &c) in inst.cross_hits.get(cr_name).into_iter().flatten() {
                for prod in Self::cg_tuple_products(&axes, t) {
                    if matches!(
                        self.cg_cross_owner(cr, &axes, &prod, ctor, None),
                        CrossOwner::Auto
                    ) {
                        let id = identity(&prod);
                        match auto.iter_mut().find(|(n, _)| *n == id) {
                            Some((_, h)) => *h += c,
                            None => auto.push((id, c)),
                        }
                    }
                }
            }
        }
        let mut covered = auto.iter().filter(|(_, c)| *c >= at_least).count() as u64;
        for (j, b) in user.iter().enumerate() {
            let key = format!("{}.{}", cr_name, b.name.name);
            if nonempty[j]
                && insts
                    .iter()
                    .filter_map(|i| i.cross_bin_hits.get(&key))
                    .sum::<u64>()
                    >= at_least
            {
                covered += 1;
            }
        }
        let total = auto.len() as u64 + nonempty.iter().filter(|&&n| n).count() as u64;
        Some((covered, total))
    }

    /// Covered and total bin counts, and the weight, of one covergroup item
    /// over `insts` (§19.8/§19.11). `None` for option items.
    pub(super) fn cg_item_counts(
        &self,
        def: &crate::ast::decl::CovergroupDeclaration,
        item: &CovergroupItem,
        insts: &[&CovergroupInstance],
    ) -> Option<(u64, u64, f64)> {
        let scope = insts
            .first()
            .map(|i| Self::cg_bin_scope(i))
            .unwrap_or_default();
        let ctor: &[(String, Value)] = &scope;
        match item {
            CovergroupItem::Coverpoint(cp) => {
                let at_least = self.cg_at_least(def, &cp.options, insts);
                let cp_name = Self::cg_point_name(cp);
                // §19.11.3: with several instances the bins are the union
                // of the instances' bins, compared by bin name — an array
                // bin `b[value]`, a fixed-array bin `b[index]`, a scalar
                // or transition bin by its name, an automatic bin by its
                // `auto[value]` / `auto[low:high]` range. Each instance's
                // shape sees its own constructor formals (its bin ranges
                // and `auto_bin_max`), and an overlapping bin's cumulative
                // count is the sum over the instances containing it.
                let (covered, total) = if insts.len() > 1 {
                    let mut union: Vec<(String, u64)> = Vec::new();
                    for inst in insts {
                        let shape = self.cg_point_shape(def, cp, &[*inst], None);
                        let hits = Self::cg_shape_hits(&cp_name, &shape, &[*inst]);
                        for (bin, &h) in shape.bins.iter().zip(&hits) {
                            let id = Self::cg_bin_identity(bin);
                            match union.iter_mut().find(|(n, _)| *n == id) {
                                Some((_, c)) => *c += h,
                                None => union.push((id, h)),
                            }
                        }
                    }
                    (
                        union.iter().filter(|(_, c)| *c >= at_least).count() as u64,
                        union.len() as u64,
                    )
                } else {
                    let shape = self.cg_point_shape(def, cp, insts, None);
                    let hits = Self::cg_shape_hits(&cp_name, &shape, insts);
                    (
                        hits.iter().filter(|&&c| c >= at_least).count() as u64,
                        shape.bins.len() as u64,
                    )
                };
                // §19.7 option.weight (default 1) weights this coverpoint in
                // the covergroup's mean.
                let weight = cp
                    .options
                    .iter()
                    .find_map(|(n, v)| {
                        (n == "weight")
                            .then(|| self.cg_const_i64(v, ctor))
                            .flatten()
                    })
                    .unwrap_or(1)
                    .max(0) as f64;
                Some((covered, total, weight))
            }
            CovergroupItem::Cross(cr) => {
                let cr_name = Self::cg_cross_name(cr);
                let at_least = self.cg_at_least(def, &cr.options, insts);
                let weight = cr
                    .options
                    .iter()
                    .find_map(|(n, v)| {
                        (n == "weight")
                            .then(|| self.cg_const_i64(v, ctor))
                            .flatten()
                    })
                    .unwrap_or(1)
                    .max(0) as f64;
                // §19.11.3: with several instances the cross bins are the
                // union over the instances, an automatic cross bin named
                // by its product of axis bin names and a user bin by its
                // name; overlapping bins' counts add up. Each instance's
                // axes see its own constructor formals.
                if insts.len() > 1 {
                    if let Some((covered, total)) =
                        self.cg_cross_union_counts(def, cr, &cr_name, insts, at_least)
                    {
                        return Some((covered, total, weight));
                    }
                }
                // §19.6 automatic cross bins: the Cartesian product of the
                // crossed items' bins; a sampled tuple hits the product of
                // the bins each of its values falls into. §19.6.1: the
                // products a user bin selects belong to that bin, and the
                // products an ignore_bins or illegal_bins selects to none;
                // the remaining products stay automatic bins.
                let axes: Vec<CrossAxis> = cr
                    .items
                    .iter()
                    .map(|it| self.cg_cross_axis(def, &it.name, insts, None))
                    .collect();
                let n_prod = axes
                    .iter()
                    .fold(1u64, |t, a| t.saturating_mul(a.shape.bins.len() as u64));
                let mut hits: HashMap<Vec<usize>, u64> = HashMap::default();
                for i in insts {
                    for (t, &c) in i.cross_hits.get(&cr_name).into_iter().flatten() {
                        for prod in Self::cg_tuple_products(&axes, t) {
                            *hits.entry(prod).or_insert(0) += c;
                        }
                    }
                }
                if cr.bins.is_empty() {
                    let covered = hits.values().filter(|&&c| c >= at_least).count() as u64;
                    return Some((covered, n_prod, weight));
                }
                let user: Vec<&crate::ast::decl::CrossBin> = cr
                    .bins
                    .iter()
                    .filter(|b| matches!(b.kind, crate::ast::decl::CoverBinKind::Bins))
                    .collect();
                let mut nonempty = vec![false; user.len()];
                let mut auto_total = 0u64;
                if n_prod > 0 && n_prod <= 1 << 20 {
                    let mut prod = vec![0usize; axes.len()];
                    'enumerate: loop {
                        match self.cg_cross_owner(cr, &axes, &prod, ctor, None) {
                            CrossOwner::Excluded(_) => {}
                            CrossOwner::Auto => auto_total += 1,
                            CrossOwner::User(js) => {
                                for j in js {
                                    nonempty[j] = true;
                                }
                            }
                        }
                        for k in (0..prod.len()).rev() {
                            prod[k] += 1;
                            if prod[k] < axes[k].shape.bins.len() {
                                continue 'enumerate;
                            }
                            prod[k] = 0;
                        }
                        break;
                    }
                } else if n_prod > 0 {
                    auto_total = n_prod;
                    nonempty.iter_mut().for_each(|n| *n = true);
                }
                let mut covered = 0u64;
                for (prod, &c) in &hits {
                    if c >= at_least
                        && matches!(
                            self.cg_cross_owner(cr, &axes, prod, ctor, None),
                            CrossOwner::Auto
                        )
                    {
                        covered += 1;
                    }
                }
                for (j, b) in user.iter().enumerate() {
                    let key = format!("{}.{}", cr_name, b.name.name);
                    if nonempty[j]
                        && insts
                            .iter()
                            .filter_map(|i| i.cross_bin_hits.get(&key))
                            .sum::<u64>()
                            >= at_least
                    {
                        covered += 1;
                    }
                }
                let total = auto_total + nonempty.iter().filter(|&&n| n).count() as u64;
                Some((covered, total, weight))
            }
            _ => None,
        }
    }

    /// Which bins own a cross product (§19.6.1): an ignore_bins or
    /// illegal_bins selecting it removes it; otherwise the user bins that
    /// select it, else it is an automatic bin. `guards` (at sampling) masks
    /// the bins whose `iff` is false.
    fn cg_cross_owner(
        &self,
        cr: &crate::ast::decl::Cross,
        axes: &[CrossAxis],
        prod: &[usize],
        ctor: &[(String, Value)],
        guards: Option<&[bool]>,
    ) -> CrossOwner {
        let mut user = Vec::new();
        let mut j = 0usize;
        for (bi, b) in cr.bins.iter().enumerate() {
            let live = guards.is_none_or(|g| g.get(bi).copied().unwrap_or(true));
            match b.kind {
                crate::ast::decl::CoverBinKind::Ignore
                | crate::ast::decl::CoverBinKind::Illegal => {
                    if live && self.cg_select(&b.select, cr, axes, prod, ctor) {
                        return CrossOwner::Excluded(bi);
                    }
                }
                crate::ast::decl::CoverBinKind::Bins => {
                    if live && self.cg_select(&b.select, cr, axes, prod, ctor) {
                        user.push(j);
                    }
                    j += 1;
                }
                crate::ast::decl::CoverBinKind::Default => {}
            }
        }
        if user.is_empty() {
            CrossOwner::Auto
        } else {
            CrossOwner::User(user)
        }
    }

    /// §19.6.1 select_expression over one product of the cross's bins.
    fn cg_select(
        &self,
        sel: &crate::ast::decl::CrossSelect,
        cr: &crate::ast::decl::Cross,
        axes: &[CrossAxis],
        prod: &[usize],
        ctor: &[(String, Value)],
    ) -> bool {
        use crate::ast::decl::CrossSelect;
        match sel {
            CrossSelect::Binsof { cp, bin, intersect } => {
                let Some(k) = cr.items.iter().position(|i| i.name == cp.name) else {
                    return false;
                };
                let b = &axes[k].shape.bins[prod[k]];
                if bin.as_ref().is_some_and(|bn| b.name != bn.name) {
                    return false;
                }
                match intersect {
                    None => true,
                    Some(rs) => {
                        let want: Vec<(i64, i64)> = if axes[k].real {
                            self.cg_real_ranges(rs, ctor)
                        } else {
                            rs.iter()
                                .filter_map(|r| self.cg_range_bounds(r, ctor))
                                .collect()
                        };
                        b.ranges
                            .iter()
                            .any(|&(l, h)| want.iter().any(|&(a, c)| l <= c && a <= h))
                    }
                }
            }
            CrossSelect::Not(a) => !self.cg_select(a, cr, axes, prod, ctor),
            CrossSelect::And(a, b) => {
                self.cg_select(a, cr, axes, prod, ctor) && self.cg_select(b, cr, axes, prod, ctor)
            }
            CrossSelect::Or(a, b) => {
                self.cg_select(a, cr, axes, prod, ctor) || self.cg_select(b, cr, axes, prod, ctor)
            }
            CrossSelect::With(a, e, policy) => {
                self.cg_select(a, cr, axes, prod, ctor)
                    && self.cg_with_holds(e, cr, axes, prod, ctor, policy.as_ref())
            }
            CrossSelect::Set { .. } => false,
            CrossSelect::Tuples { tuples, matches } => {
                let needed = self.cg_match_count(matches.as_ref(), axes, prod, ctor);
                let mut seen = HashSet::default();
                for row in tuples {
                    let values: Option<Vec<_>> = row.iter()
                        .map(|e| self.cg_const_i64(e, ctor)).collect();
                    if let Some(vs) = values
                        && vs.len() == prod.len()
                        && vs.iter().enumerate().all(|(k, &v)| {
                            let shape = &axes[k].shape;
                            Self::cg_in_ranges(v, &shape.bins[prod[k]].ranges)
                                && !Self::cg_in_ranges(v, &shape.excl)
                        }) {
                        seen.insert(vs);
                        if seen.len() >= needed { return true; }
                    }
                }
                false
            }
            CrossSelect::All => true,
        }
    }

    // §19.6.1.2: matches $ requires every distinct tuple in this product.
    fn cg_match_count(&self, policy: Option<&crate::ast::decl::CrossMatches>,
        axes: &[CrossAxis], prod: &[usize], ctor: &[(String, Value)]) -> usize {
        use crate::ast::decl::CrossMatches;
        match policy {
            None => 1,
            Some(CrossMatches::Count(e)) => self.cg_const_i64(e, ctor).unwrap_or(1).max(1) as usize,
            Some(CrossMatches::All) => prod.iter().enumerate().fold(1usize, |n,(k,&b)| {
                let shape = &axes[k].shape;
                let mut total = 0i128;
                for &(l,h) in &shape.bins[b].ranges {
                    total += h as i128 - l as i128 + 1;
                    for &(a,z) in &shape.excl {
                        total -= (z.min(h) as i128 - a.max(l) as i128 + 1).max(0);
                    }
                }
                n.saturating_mul(usize::try_from(total).unwrap_or(usize::MAX))
            }),
        }
    }

    /// `select with (expr)`: true when `expr`, with each crossed item's name
    /// bound to a value of its bin in `prod`, holds for some value tuple.
    fn cg_with_holds(
        &self,
        e: &Expression,
        cr: &crate::ast::decl::Cross,
        axes: &[CrossAxis],
        prod: &[usize],
        ctor: &[(String, Value)],
        policy: Option<&crate::ast::decl::CrossMatches>,
    ) -> bool {
        let mut needed = self.cg_match_count(policy, axes, prod, ctor);
        const MAX_VALUES: usize = 256;
        const MAX_TUPLES: usize = 1 << 16;
        // A crossed implicit coverpoint over a wide type (`cross a, b`
        // with `int a, b`) has automatic bins spanning millions of
        // values each; enumerating the first MAX_VALUES of every bin
        // for every product of bins made `get_coverage` effectively
        // hang (§19.6.1.2). Small bins still enumerate exactly. For a
        // wide bin, probe the values a `with` expression can
        // distinguish at a boundary: range ends, -1/0/1, the other
        // axes' range ends clamped into this bin (where an equality
        // or ordering against another crossed item can change), and
        // the expression's own constants +-1.
        let mut consts: Vec<i64> = Vec::new();
        fn collect_consts(e: &Expression, out: &mut Vec<i64>) {
            match &e.kind {
                ExprKind::Number(_) => {
                    if let Some(v) =
                        super::elaborate::const_eval_i64_with_params(e, None)
                    {
                        out.push(v);
                    }
                }
                ExprKind::Unary { operand, .. } => collect_consts(operand, out),
                ExprKind::Binary { left, right, .. } => {
                    collect_consts(left, out);
                    collect_consts(right, out);
                }
                ExprKind::Paren(inner) => collect_consts(inner, out),
                ExprKind::Conditional {
                    condition,
                    then_expr,
                    else_expr,
                } => {
                    collect_consts(condition, out);
                    collect_consts(then_expr, out);
                    collect_consts(else_expr, out);
                }
                _ => {}
            }
        }
        collect_consts(e, &mut consts);
        let sets: Vec<Vec<i64>> = prod
            .iter()
            .enumerate()
            .map(|(k, &b)| {
                let ranges = &axes[k].shape.bins[b].ranges;
                let total: i128 = ranges
                    .iter()
                    .map(|&(l, h)| h as i128 - l as i128 + 1)
                    .sum();
                let mut vs: Vec<i64> = Vec::new();
                let push = |v: i64, vs: &mut Vec<i64>| {
                    if Self::cg_in_ranges(v, ranges)
                        && !Self::cg_in_ranges(v, &axes[k].shape.excl)
                        && !vs.contains(&v)
                    {
                        vs.push(v);
                    }
                };
                if total <= MAX_VALUES as i128 {
                    for &(l, h) in ranges {
                        for v in l..=h {
                            push(v, &mut vs);
                        }
                    }
                } else {
                    for &(l, h) in ranges {
                        for v in [l, l.saturating_add(1), h.saturating_sub(1), h, -1, 0, 1] {
                            push(v.clamp(l, h), &mut vs);
                        }
                        for (j, &bj) in prod.iter().enumerate() {
                            if j != k {
                                for &(ol, oh) in &axes[j].shape.bins[bj].ranges {
                                    for v in [ol.saturating_sub(1), ol, ol.saturating_add(1), oh.saturating_sub(1), oh, oh.saturating_add(1)] {
                                        push(v.clamp(l, h), &mut vs);
                                    }
                                }
                            }
                        }
                        for &c in &consts {
                            for v in [c.saturating_sub(1), c, c.saturating_add(1), c.saturating_neg()] {
                                push(v.clamp(l, h), &mut vs);
                            }
                        }
                    }
                }
                vs
            })
            .collect();
        if sets.iter().any(|s| s.is_empty()) {
            return false;
        }
        let mut params: HashMap<String, Value> = ctor.iter().cloned().collect();
        let mut idx = vec![0usize; sets.len()];
        for _ in 0..MAX_TUPLES {
            for (k, it) in cr.items.iter().enumerate() {
                params.insert(it.name.clone(), Value::from_u64(sets[k][idx[k]] as u64, 64));
            }
            if super::elaborate::const_eval_i64_with_params(e, Some(&params))
                .is_some_and(|v| v != 0)
            {
                needed = needed.saturating_sub(1);
                if needed == 0 { return true; }
            }
            let mut k = idx.len();
            loop {
                if k == 0 {
                    return false;
                }
                k -= 1;
                idx[k] += 1;
                if idx[k] < sets[k].len() {
                    break;
                }
                idx[k] = 0;
            }
        }
        false
    }

    /// The transition sequences of a bin (§19.5.2), each with its label: a
    /// scalar bin keeps its sequences as they are written (label None); an
    /// array bin `name[]` gets one bin per value sequence its sets and
    /// ranges expand to, labelled like `1=>2`.
    pub(super) fn cg_trans_sequences(
        &self,
        bin: &crate::ast::decl::CoverBin,
        ctor: &[(String, Value)],
    ) -> Vec<(Option<String>, Vec<TransAtom>)> {
        use crate::ast::decl::TransRepeatKind;
        const MAX_SEQS: usize = 4096;
        let mut out = Vec::new();
        for set in &bin.transitions {
            let mut atoms: Vec<TransAtom> = Vec::new();
            for step in set {
                let ranges: Vec<(i64, i64)> = step
                    .values
                    .iter()
                    .filter_map(|r| self.cg_range_bounds(r, ctor))
                    .collect();
                let (kind, min, max) = match &step.repeat {
                    None => (TransRepeatKind::Consecutive, 1, Some(1)),
                    Some(rep) => {
                        let lo = self.cg_const_i64(&rep.lo, ctor).unwrap_or(1).max(0) as u32;
                        let hi = match &rep.hi {
                            None => Some(lo),
                            Some(h) if matches!(h.kind, ExprKind::Dollar) => None,
                            Some(h) => {
                                Some(self.cg_const_i64(h, ctor).unwrap_or(lo as i64).max(0) as u32)
                            }
                        };
                        (rep.kind, lo, hi)
                    }
                };
                atoms.push(TransAtom {
                    ranges,
                    kind,
                    min,
                    max,
                });
            }
            if !bin.array_form {
                out.push((None, atoms));
                continue;
            }
            // Expand every step's values into single-value steps.
            let mut seqs: Vec<(Vec<String>, Vec<TransAtom>)> = vec![(Vec::new(), Vec::new())];
            for a in &atoms {
                let mut vals: Vec<i64> = Vec::new();
                for &(l, h) in &a.ranges {
                    let mut v = l;
                    while v <= h && vals.len() < 64 {
                        vals.push(v);
                        v += 1;
                    }
                }
                let rep = match (a.kind, a.min, a.max) {
                    (TransRepeatKind::Consecutive, 1, Some(1)) => String::new(),
                    (k, lo, hi) => {
                        let op = match k {
                            TransRepeatKind::Consecutive => "*",
                            TransRepeatKind::Goto => "->",
                            TransRepeatKind::NonConsecutive => "=",
                        };
                        match hi {
                            Some(h) if h == lo => format!("[{}{}]", op, lo),
                            Some(h) => format!("[{}{}:{}]", op, lo, h),
                            None => format!("[{}{}:$]", op, lo),
                        }
                    }
                };
                let mut next = Vec::new();
                for (label, seq) in &seqs {
                    for &v in &vals {
                        if next.len() >= MAX_SEQS {
                            break;
                        }
                        let mut l2 = label.clone();
                        l2.push(format!("{}{}", v, rep));
                        let mut s2 = seq.clone();
                        s2.push(TransAtom {
                            ranges: vec![(v, v)],
                            ..a.clone()
                        });
                        next.push((l2, s2));
                    }
                }
                seqs = next;
            }
            out.extend(seqs.into_iter().map(|(l, s)| (Some(l.join("=>")), s)));
        }
        out
    }

    /// §19.5.1 `name[N]`: the bin's values, in the order written, spread
    /// over N bins, each taking `len / N` of them and the last one also the
    /// remainder (one value per bin when there are fewer values than bins).
    /// Returns (N, values per bin, the value list as ordered ranges).
    pub(super) fn cg_fixed_array(
        &self,
        bin: &crate::ast::decl::CoverBin,
        ctor: &[(String, Value)],
    ) -> Option<(u64, u64, Vec<(i64, i64)>)> {
        let n = self.cg_const_i64(bin.array_size.as_ref()?, ctor)?.max(0) as u64;
        let segs = self.cg_bin_value_ranges(bin, ctor);
        let m: u64 = segs.iter().map(|&(l, h)| (h - l) as u64 + 1).sum();
        Some((n, m / n.max(1), segs))
    }

    /// The sub-bins of a fixed-size array bin that value `v` falls in.
    pub(super) fn cg_fixed_bins_of(
        v: i64,
        (n, per, segs): &(u64, u64, Vec<(i64, i64)>),
    ) -> Vec<u64> {
        let mut out = Vec::new();
        let mut off = 0u64;
        for &(l, h) in segs {
            if v >= l && v <= h {
                let p = off + (v - l) as u64;
                let j = if *per == 0 { p } else { (p / per).min(n - 1) };
                if j < *n && !out.contains(&j) {
                    out.push(j);
                }
            }
            off += (h - l) as u64 + 1;
        }
        out
    }

    /// The value ranges of sub-bin `j` of a fixed-size array bin.
    pub(super) fn cg_fixed_bin_ranges(
        j: u64,
        (n, per, segs): &(u64, u64, Vec<(i64, i64)>),
    ) -> Vec<(i64, i64)> {
        let m: u64 = segs.iter().map(|&(l, h)| (h - l) as u64 + 1).sum();
        let (start, end) = if *per == 0 {
            (j, j + 1)
        } else if j + 1 == *n {
            (j * per, m)
        } else {
            (j * per, (j + 1) * per)
        };
        let end = end.min(m);
        let mut out = Vec::new();
        let mut off = 0u64;
        for &(l, h) in segs {
            let len = (h - l) as u64 + 1;
            let (a, b) = (start.max(off), end.min(off + len));
            if a < b {
                out.push((l + (a - off) as i64, l + (b - off) as i64 - 1));
            }
            off += len;
        }
        out
    }

    /// The `bin_hits` keys a matching value adds for bin `bin`: the bin
    /// itself, or its array element (`name[value]` for `name[]`, the
    /// sub-bin index for `name[N]`).
    /// §19.5.1.1: whether bin `bin`'s `with (expr)` filter admits value `v`
    /// (`item` bound to it). The filter is a constant expression of `item`.
    pub(super) fn cg_with_admits(
        &self,
        bin: &crate::ast::decl::CoverBin,
        v: i64,
        ctor: &[(String, Value)],
    ) -> bool {
        let Some(f) = &bin.with_filter else {
            return true;
        };
        let mut e = f.clone();
        let lit = Expression::new(
            ExprKind::Number(Box::new(crate::ast::expr::NumberLiteral::Integer {
                size: None,
                signed: true,
                base: crate::ast::expr::NumberBase::Decimal,
                value: v.to_string(),
                cached_val: crate::ast::cache::LiteralCache::new(None),
            })),
            f.span,
        );
        Self::subst_ident_expr(&mut e, "item", &lit);
        self.cg_const_bool(&e, ctor).unwrap_or(true)
    }

    /// Whether `with` filter `f` uses `item` only compared to constants, so
    /// its result changes only at cut points pushed onto `cuts`.
    fn cg_with_cuts(
        f: &Expression,
        ctor: &[(String, Value)],
        sim: &Self,
        cuts: &mut Vec<i64>,
    ) -> bool {
        use crate::ast::expr::{BinaryOp as B, UnaryOp as U};
        let point = |c: i64, cuts: &mut Vec<i64>| {
            cuts.push(c);
            cuts.extend(c.checked_add(1));
        };
        if !Self::cg_mentions_item(f) {
            return true;
        }
        match &f.kind {
            _ if Self::cg_is_item(f) => {
                point(0, cuts);
                true
            }
            ExprKind::Paren(x)
            | ExprKind::Unary {
                op: U::LogNot,
                operand: x,
            } => Self::cg_with_cuts(x, ctor, sim, cuts),
            ExprKind::Binary {
                op: B::LogAnd | B::LogOr | B::LogImplies | B::LogEquiv,
                left,
                right,
            } => {
                Self::cg_with_cuts(left, ctor, sim, cuts)
                    && Self::cg_with_cuts(right, ctor, sim, cuts)
            }
            ExprKind::Binary {
                op: B::Eq | B::Neq | B::CaseEq | B::CaseNeq | B::Lt | B::Leq | B::Gt | B::Geq,
                left,
                right,
            } => {
                let other = match (Self::cg_is_item(left), Self::cg_is_item(right)) {
                    (true, false) => right,
                    (false, true) => left,
                    _ => return false,
                };
                match sim.cg_const_i64(other, ctor) {
                    Some(c) if !Self::cg_mentions_item(other) => {
                        point(c, cuts);
                        true
                    }
                    _ => false,
                }
            }
            ExprKind::Inside(bx_inside) if Self::cg_is_item(&bx_inside.expr) => {let (_expr, ranges) = (&bx_inside.expr, &bx_inside.ranges);
                ranges.iter().all(|r| match &r.kind {
                    ExprKind::Range(lo, hi) => {
                        match (sim.cg_const_i64(lo, ctor), sim.cg_const_i64(hi, ctor)) {
                            (Some(l), Some(h)) => {
                                point(l.min(h), cuts);
                                point(l.max(h), cuts);
                                true
                            }
                            _ => false,
                        }
                    }
                    _ => match sim.cg_const_i64(r, ctor) {
                        Some(c) => {
                            point(c, cuts);
                            true
                        }
                        None => false,
                    },
                })
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                Self::cg_with_cuts(condition, ctor, sim, cuts)
                    && Self::cg_with_cuts(then_expr, ctor, sim, cuts)
                    && Self::cg_with_cuts(else_expr, ctor, sim, cuts)
            }
            _ => false,
        }
    }

    /// Whether `e` is the bare `item` of a `with` filter.
    fn cg_is_item(e: &Expression) -> bool {
        match &e.kind {
            ExprKind::Paren(x) => Self::cg_is_item(x),
            ExprKind::Ident(h) => {
                h.path.len() == 1 && h.path[0].selects.is_empty() && h.path[0].name.name == "item"
            }
            _ => false,
        }
    }

    /// Whether `e` may read `item`. A form not walked here counts as reading
    /// it, so `cg_with_cuts` declines and every value is checked.
    fn cg_mentions_item(e: &Expression) -> bool {
        match &e.kind {
            ExprKind::Number(_) => false,
            ExprKind::Ident(h) => h.path.len() == 1 && h.path[0].name.name == "item",
            ExprKind::Paren(x) | ExprKind::Unary { operand: x, .. } => Self::cg_mentions_item(x),
            ExprKind::Binary { left, right, .. } | ExprKind::Range(left, right) => {
                Self::cg_mentions_item(left) || Self::cg_mentions_item(right)
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => [condition, then_expr, else_expr]
                .iter()
                .any(|x| Self::cg_mentions_item(x)),
            ExprKind::Inside(bx_inside1) => {let (expr, ranges) = (&bx_inside1.expr, &bx_inside1.ranges);
                Self::cg_mentions_item(expr) || ranges.iter().any(Self::cg_mentions_item)
            }
            ExprKind::Concatenation(xs) => xs.iter().any(Self::cg_mentions_item),
            ExprKind::Index { expr, index } => {
                Self::cg_mentions_item(expr) || Self::cg_mentions_item(index)
            }
            _ => true,
        }
    }

    /// The constant value ranges of bin `bin`, in the order written, keeping
    /// only the values its `with` filter admits (§19.5.1.1): a filtered
    /// bin's values, and an array bin's distribution, are those values. At
    /// most 1 << 20 values are tried, so a wide range with a selective filter
    /// stays bounded.
    pub(super) fn cg_bin_value_ranges(
        &self,
        bin: &crate::ast::decl::CoverBin,
        ctor: &[(String, Value)],
    ) -> Vec<(i64, i64)> {
        let segs: Vec<(i64, i64)> = bin
            .values
            .iter()
            .filter_map(|r| self.cg_range_bounds(r, ctor))
            .collect();
        let Some(f) = &bin.with_filter else {
            return segs;
        };
        let mut cuts = Vec::new();
        if Self::cg_with_cuts(f, ctor, self, &mut cuts) {
            cuts.sort_unstable();
            cuts.dedup();
            let mut out: Vec<(i64, i64)> = Vec::new();
            let mut keep = |a: i64, b: i64| match out.last_mut() {
                Some(last) if last.1.checked_add(1) == Some(a) => last.1 = b,
                _ => out.push((a, b)),
            };
            for &(l, h) in &segs {
                let mut a = l;
                for &c in cuts.iter().filter(|&&c| c > l && c <= h) {
                    if self.cg_with_admits(bin, a, ctor) {
                        keep(a, c - 1);
                    }
                    a = c;
                }
                if self.cg_with_admits(bin, a, ctor) {
                    keep(a, h);
                }
            }
            return out;
        }
        let mut out: Vec<(i64, i64)> = Vec::new();
        let mut tried = 0u64;
        'segs: for (l, h) in segs {
            let mut run: Option<(i64, i64)> = None;
            for v in l..=h {
                if tried >= 1 << 20 {
                    out.extend(run);
                    break 'segs;
                }
                tried += 1;
                if self.cg_with_admits(bin, v, ctor) {
                    run = Some(run.map_or((v, v), |(a, _)| (a, v)));
                } else if let Some(r) = run.take() {
                    out.push(r);
                }
            }
            out.extend(run);
        }
        out
    }

    /// A constant Boolean: `inside` (values and `[lo:hi]` ranges), `&&`,
    /// `||`, `!` and parentheses here, anything else through the constant
    /// evaluator. None when it is not constant.
    fn cg_const_bool(&self, e: &Expression, ctor: &[(String, Value)]) -> Option<bool> {
        use crate::ast::expr::{BinaryOp, UnaryOp};
        let num = |x: &Expression| self.cg_const_i64(x, ctor);
        match &e.kind {
            ExprKind::Paren(x) => self.cg_const_bool(x, ctor),
            ExprKind::Unary {
                op: UnaryOp::LogNot,
                operand,
            } => self.cg_const_bool(operand, ctor).map(|b| !b),
            ExprKind::Binary {
                op: BinaryOp::LogAnd,
                left,
                right,
            } => Some(self.cg_const_bool(left, ctor)? && self.cg_const_bool(right, ctor)?),
            ExprKind::Binary {
                op: BinaryOp::LogOr,
                left,
                right,
            } => Some(self.cg_const_bool(left, ctor)? || self.cg_const_bool(right, ctor)?),
            ExprKind::Inside(bx_inside2) => {let (expr, ranges) = (&bx_inside2.expr, &bx_inside2.ranges);
                let v = num(expr)?;
                for r in ranges {
                    let hit = match &r.kind {
                        ExprKind::Range(lo, hi) => (num(lo)?..=num(hi)?).contains(&v),
                        _ => num(r)? == v,
                    };
                    if hit {
                        return Some(true);
                    }
                }
                Some(false)
            }
            _ => num(e).map(|r| r != 0),
        }
    }

    pub(super) fn cg_value_bin_keys(
        &self,
        bin: &crate::ast::decl::CoverBin,
        base_key: &str,
        vi: Option<i64>,
        ctor: &[(String, Value)],
    ) -> Vec<String> {
        if !bin.array_form {
            return vec![base_key.to_string()];
        }
        let Some(v) = vi else {
            return Vec::new();
        };
        if bin.array_size.is_none() {
            return vec![format!("{}[{}]", base_key, v)];
        }
        match self.cg_fixed_array(bin, ctor) {
            Some(fa) => Self::cg_fixed_bins_of(v, &fa)
                .into_iter()
                .map(|j| format!("{}[{}]", base_key, j))
                .collect(),
            None => Vec::new(),
        }
    }

    /// The product bins (one bin index per axis) a sampled value tuple hits.
    fn cg_tuple_products(axes: &[CrossAxis], t: &[Value]) -> Vec<Vec<usize>> {
        if t.len() != axes.len() || t.iter().any(|v| v.has_xz()) {
            return Vec::new();
        }
        let mut combos: Vec<Vec<usize>> = vec![Vec::new()];
        for (k, v) in t.iter().enumerate() {
            let value = if v.is_real {
                Self::cg_real_key(v.to_f64())
            } else if axes[k].shape.enum_auto {
                // §19.5.3 enum bins match by signed constant value.
                v.to_i64()
            } else {
                v.to_u64().map(|i| i as i64)
            };
            let Some(value) = value else {
                return Vec::new();
            };
            let ids = Self::cg_axis_bins_of(&axes[k].shape, value);
            let mut next = Vec::with_capacity(combos.len() * ids.len());
            for c in &combos {
                for &id in &ids {
                    let mut c2 = c.clone();
                    c2.push(id);
                    next.push(c2);
                }
            }
            combos = next;
        }
        combos
    }

    /// Sample on the covergroup's event, whose `iff` term is `guard`.
    pub(super) fn sample_covergroup_guarded(
        &mut self,
        handle: usize,
        guard: Option<&Expression>,
    ) -> bool {
        self.sample_covergroup_with(handle, HashMap::default(), guard)
    }

    pub(super) fn sample_task_events(&mut self, name: &str, end: bool) {
        if let Some(events) = self.cg_task_events.get(name).cloned() {
            for (handle, on_end) in events {
                if end == on_end {
                    self.sample_covergroup_guarded(handle, None);
                }
            }
        }
    }

    /// Sample every covergroup waiting on a fired event.
    pub(super) fn sample_event_covergroups(&mut self, waiters: Vec<(usize, Option<Expression>)>) {
        for (handle, iff) in waiters {
            self.sample_covergroup_guarded(handle, iff.as_ref());
        }
    }

    /// Sample instance `handle` with the §19.8.1 `with function sample`
    /// formals bound to `sample_args`. They share one frame with the §19.3
    /// constructor formals: a second frame on top hid the first, so a
    /// covergroup with both never saw its sample arguments.
    pub(super) fn sample_covergroup_with(
        &mut self,
        handle: usize,
        sample_args: HashMap<String, Value>,
        guard: Option<&Expression>,
    ) -> bool {
        let (owner, mut ctor_args, ctor_refs) =
            match self.cg_heap.get(handle).and_then(|x| x.as_ref()) {
                Some(i) if !i.stopped => (i.owner, i.ctor_args.clone(), i.ctor_refs.clone()),
                _ => return false,
            };
        // §19.3: a `ref` formal reads its actual's CURRENT value.
        for (n, e) in &ctor_refs {
            let v = self.eval_expr(e);
            if let Some(slot) = ctor_args.iter_mut().find(|(k, _)| k == n) {
                slot.1 = v;
            }
        }
        let mut frame = sample_args;
        for (n, v) in ctor_args {
            frame.entry(n).or_insert(v);
        }
        let has_args = !frame.is_empty();
        if has_args {
            self.push_local_frame(frame);
        }
        if let Some(h) = owner {
            self.this_stack.push(Some(h));
        }
        // An instance covergroup is named `<instance path>.cg`, so the text
        // before the last dot is the scope its operand names resolve in. A
        // class covergroup is `Class::cg` and resolves through `this_stack`,
        // so it is skipped. The hint is restored after sampling because the
        // caller may be sampling from a different scope.
        let scope = self
            .cg_heap
            .get(handle)
            .and_then(|x| x.as_ref())
            .filter(|i| !i.cg_name.contains("::"))
            .and_then(|i| i.cg_name.rsplit_once('.').map(|(s, _)| s.to_string()));
        let saved_hint = scope
            .as_ref()
            .map(|s| self.name_resolve_hint.replace(Some(s.clone())));
        // The guard reads the instance's scope (its object and formals).
        let sampled = guard.is_none_or(|g| self.eval_expr(g).is_true());
        if sampled {
            self.sample_covergroup_inner(handle);
        }
        if let Some(h) = saved_hint {
            *self.name_resolve_hint.borrow_mut() = h;
        }
        if owner.is_some() {
            self.this_stack.pop();
        }
        if has_args {
            self.pop_local_frame();
        }
        sampled
    }

    pub(super) fn sample_covergroup_inner(&mut self, handle: usize) {
        let cg_name = if let Some(Some(inst)) = self.cg_heap.get(handle) {
            inst.cg_name.clone()
        } else {
            return;
        };
        // Per-instance sample tally — feeds the end-of-sim coverage DB.
        if let Some(Some(inst)) = self.cg_heap.get_mut(handle) {
            inst.sample_count += 1;
        }

        let def = if let Some(d) = self.cg_heap[handle].as_ref()
            .and_then(|i| self.cg_bound_definition(&cg_name, &[i])).cloned() {
            d
        } else {
            return;
        };

        let stopped_items = self
            .cg_heap
            .get(handle)
            .and_then(|x| x.as_ref())
            .map(|i| i.stopped_items.clone())
            .unwrap_or_default();
        self.cg_sample_implicit_points(handle, &def, &stopped_items);
        for item in &def.items {
            if !stopped_items.is_empty() {
                let item_name = match item {
                    CovergroupItem::Coverpoint(cp) => Some(Self::cg_point_name(cp)),
                    CovergroupItem::Cross(cr) => Some(Self::cg_cross_name(cr)),
                    _ => None,
                };
                if item_name.is_some_and(|n| stopped_items.contains(&n)) {
                    continue;
                }
            }
            match item {
                CovergroupItem::Coverpoint(cp) => {
                    // LRM §19.5 `iff (guard)` — skip the sample when the
                    // guard expression is false (or X/Z): no hit, no bin
                    // and no transition step.
                    if let Some(guard) = &cp.iff_guard {
                        if !self.eval_expr(guard).is_true() {
                            continue;
                        }
                    }
                    let val = self.eval_expr(&cp.expr);
                    let cp_name = Self::cg_point_name(cp);
                    let real = self.cg_heap[handle]
                        .as_ref()
                        .is_some_and(|i| i.real_points.contains(&cp_name));
                    let vi = if val.has_xz() {
                        None
                    } else if real {
                        Self::cg_real_key(val.to_f64())
                    } else {
                        val.to_i64()
                    };
                    let ctor: Vec<(String, Value)> = self
                        .cg_heap
                        .get(handle)
                        .and_then(|x| x.as_ref())
                        .map(|i| Self::cg_bin_scope(i).into_owned())
                        .unwrap_or_default();
                    // §19.5.6/§19.5.7: an ignored or illegal value is in no
                    // other bin. A guarded-off ignore/illegal bin excludes
                    // nothing: its `iff` (§19.5) makes it inactive, so the
                    // value belongs to its ordinary bin again.
                    let has_excl = cp.bins.iter().any(|b| {
                        matches!(
                            b.kind,
                            crate::ast::decl::CoverBinKind::Ignore
                                | crate::ast::decl::CoverBinKind::Illegal
                        )
                    });
                    let excluded = has_excl
                        && vi.is_some_and(|v| {
                            // The guard-active ignore/illegal bins only;
                            // evaluating a guard needs `&mut self`, so
                            // collect their indices first.
                            let active: Vec<usize> = cp
                                .bins
                                .iter()
                                .enumerate()
                                .filter(|(_, b)| {
                                    matches!(
                                        b.kind,
                                        crate::ast::decl::CoverBinKind::Ignore
                                            | crate::ast::decl::CoverBinKind::Illegal
                                    )
                                })
                                .filter(|(_, b)| {
                                    b.iff_guard
                                        .as_ref()
                                        .is_none_or(|g| self.eval_expr(g).is_true())
                                })
                                .map(|(i, _)| i)
                                .collect();
                            if real {
                                active.iter().any(|&i| {
                                    Self::cg_in_ranges(
                                        v,
                                        &self.cg_real_ranges(&cp.bins[i].values, &ctor),
                                    )
                                })
                            } else {
                                let ranges: Vec<(i64, i64)> = active
                                    .iter()
                                    .filter(|&&i| {
                                        !cp.bins[i].is_wildcard
                                            && cp.bins[i].transitions.is_empty()
                                    })
                                    .flat_map(|&i| self.cg_bin_value_ranges(&cp.bins[i], &ctor))
                                    .collect();
                                Self::cg_in_ranges(v, &Self::cg_merge_ranges(ranges))
                            }
                        });
                    // `default` bins count only the values no other value
                    // bin (bins, ignore_bins or illegal_bins) holds.
                    let mut bin_increments: Vec<String> = Vec::new();
                    let mut illegal_hits: Vec<String> = Vec::new();
                    let mut any_value_match = false;
                    let mut default_bin_keys: Vec<String> = Vec::new();
                    for bin in &cp.bins {
                        let base_key = format!("{}.{}", cp_name, bin.name.name);
                        if bin.kind == crate::ast::decl::CoverBinKind::Default {
                            // §19.5: a `default` bin's own `iff` guard
                            // keeps it from counting while false.
                            if bin
                                .iff_guard
                                .as_ref()
                                .is_none_or(|g| self.eval_expr(g).is_true())
                            {
                                default_bin_keys.push(base_key);
                            }
                            continue;
                        }
                        if !bin.transitions.is_empty() {
                            continue;
                        }
                        let array = if real
                            && bin.array_form
                            && vi.is_some()
                            && bin.kind == crate::ast::decl::CoverBinKind::Bins
                        {
                            self.cg_real_array_bins(
                                &def,
                                cp,
                                bin,
                                &base_key,
                                &ctor,
                                Some(val.to_f64()),
                            )
                        } else {
                            None
                        };
                        let matched = if let Some(bins) = &array {
                            !bins.is_empty()
                        } else if real {
                            vi.is_some_and(|v| {
                                Self::cg_in_ranges(v, &self.cg_real_ranges(&bin.values, &ctor))
                            })
                        } else if bin.is_wildcard {
                            // LRM §19.5 wildcard match: bit-wise compare with
                            // the bin pattern; pattern bits that are X/Z/?
                            // are don't-cares.
                            bin.values.iter().any(|r| match r {
                                ConstraintRange::Value(e) => {
                                    let pat = self.eval_expr(e);
                                    val.wildcard_eq(&pat).is_true()
                                }
                                // Wildcard with [lo:hi] isn't standard;
                                // treat as plain range.
                                ConstraintRange::Range { lo, hi } => {
                                    let l = self.eval_expr(lo);
                                    let h = self.eval_expr(hi);
                                    val.greater_equal(&l).is_true() && val.less_equal(&h).is_true()
                                }
                            })
                        } else {
                            self.value_in_ranges(&val, &bin.values)
                        };
                        // §19.5.1.1: a value the bin's `with` filter rejects
                        // is not in the bin at all (a `default` bin may take it).
                        if !matched || vi.is_some_and(|v| !self.cg_with_admits(bin, v, &ctor)) {
                            continue;
                        }
                        // §19.5: a bin's own `iff` guard keeps it from
                        // counting while false (#605). A value bin still
                        // owns the value, so no `default` bin takes it;
                        // a guarded-off ignore/illegal bin is inactive
                        // and owns nothing, so `default` may take it.
                        let guard_active = bin
                            .iff_guard
                            .as_ref()
                            .is_none_or(|g| self.eval_expr(g).is_true());
                        if guard_active || bin.kind == crate::ast::decl::CoverBinKind::Bins {
                            any_value_match = true;
                        }
                        if !guard_active {
                            continue;
                        }
                        match bin.kind {
                            crate::ast::decl::CoverBinKind::Bins if !excluded => {
                                if let Some(bins) = array {
                                    bin_increments.extend(bins.into_iter().filter_map(|b| b.key));
                                } else {
                                    bin_increments
                                        .extend(self.cg_value_bin_keys(bin, &base_key, vi, &ctor));
                                }
                            }
                            crate::ast::decl::CoverBinKind::Illegal => illegal_hits.push(base_key),
                            _ => {}
                        }
                    }
                    if !any_value_match {
                        bin_increments.extend(default_bin_keys);
                    }
                    for (key, kind) in self.cg_step_transitions(handle, cp, &cp_name, vi, &ctor) {
                        match kind {
                            crate::ast::decl::CoverBinKind::Bins => bin_increments.push(key),
                            crate::ast::decl::CoverBinKind::Illegal => illegal_hits.push(key),
                            _ => {}
                        }
                    }
                    for key in &illegal_hits {
                        self.cg_illegal_hit(&cg_name, key, &Self::cg_value_text(&val));
                    }
                    if let Some(Some(inst)) = self.cg_heap.get_mut(handle) {
                        *inst
                            .point_hits
                            .entry(cp_name)
                            .or_default()
                            .entry(val)
                            .or_insert(0) += 1;
                        for k in bin_increments.into_iter().chain(illegal_hits) {
                            *inst.bin_hits.entry(k).or_insert(0) += 1;
                        }
                    }
                }
                CovergroupItem::Cross(cr) => {
                    // LRM §19.6 `iff (guard)` — skip the cross sample
                    // when the guard expression is false.
                    if let Some(guard) = &cr.iff_guard {
                        if !self.eval_expr(guard).is_true() {
                            continue;
                        }
                    }
                    // Cross items name COVERPOINTS, not signals — resolve each
                    // to its coverpoint's expression in this covergroup and
                    // eval, so the tuple captures the actual sampled values.
                    let mut tuple = Vec::new();
                    for id in &cr.items {
                        let mut val = None;
                        for it in &def.items {
                            if let CovergroupItem::Coverpoint(cp) = it {
                                let cp_name = cp.name.as_ref().map(|n| n.name.as_str());
                                if cp_name == Some(id.name.as_str()) {
                                    val = Some(self.eval_expr(&cp.expr));
                                    break;
                                }
                            }
                        }
                        // §19.6: a crossed variable with no coverpoint of its
                        // own is an implicit coverpoint, sampled for the whole
                        // covergroup (`cg_sample_implicit_points`), not here.
                        let val = match val {
                            Some(v) => v,
                            None => self.eval_expr(&Self::cg_implicit_point_expr(id)),
                        };
                        tuple.push(val);
                    }
                    let cr_name = Self::cg_cross_name(cr);
                    // §19.6.1: the user bins the sampled tuple falls in (a
                    // bin whose `iff` is false takes nothing); a tuple in an
                    // illegal_bins is an error.
                    let mut bin_increments: Vec<String> = Vec::new();
                    let mut illegal: Vec<String> = Vec::new();
                    if !cr.bins.is_empty() {
                        let guards: Vec<bool> = cr
                            .bins
                            .iter()
                            .map(|b| {
                                b.iff_guard
                                    .as_ref()
                                    .is_none_or(|g| self.eval_expr(g).is_true())
                            })
                            .collect();
                        if let Some(Some(inst)) = self.cg_heap.get(handle) {
                            let insts = [inst];
                            let scope = Self::cg_bin_scope(inst);
                            let ctor: &[(String, Value)] = &scope;
                            let axes: Vec<CrossAxis> = cr
                                .items
                                .iter()
                                .zip(&tuple)
                                .map(|(it, v)| {
                                    self.cg_cross_axis(&def, &it.name, &insts, Some(v.width))
                                })
                                .collect();
                            let user: Vec<&crate::ast::decl::CrossBin> = cr
                                .bins
                                .iter()
                                .filter(|b| matches!(b.kind, crate::ast::decl::CoverBinKind::Bins))
                                .collect();
                            let mut hit = vec![false; user.len()];
                            for prod in Self::cg_tuple_products(&axes, &tuple) {
                                match self.cg_cross_owner(cr, &axes, &prod, ctor, Some(&guards)) {
                                    CrossOwner::User(js) => {
                                        for j in js {
                                            hit[j] = true;
                                        }
                                    }
                                    CrossOwner::Excluded(bi)
                                        if cr.bins[bi].kind
                                            == crate::ast::decl::CoverBinKind::Illegal =>
                                    {
                                        let key = format!("{}.{}", cr_name, cr.bins[bi].name.name);
                                        if !illegal.contains(&key) {
                                            illegal.push(key);
                                        }
                                    }
                                    _ => {}
                                }
                            }
                            for (j, b) in user.iter().enumerate() {
                                if hit[j] {
                                    bin_increments.push(format!("{}.{}", cr_name, b.name.name));
                                }
                            }
                        }
                    }
                    if !illegal.is_empty() {
                        let text = format!(
                            "({})",
                            tuple
                                .iter()
                                .map(Self::cg_value_text)
                                .collect::<Vec<_>>()
                                .join(", ")
                        );
                        for key in &illegal {
                            let body = format!(
                                "Illegal cross bin hit at values {}: {}.{}",
                                text, cg_name, key
                            );
                            self.emit_severity_text("Error", &body);
                        }
                    }
                    bin_increments.extend(illegal);
                    if let Some(Some(inst)) = self.cg_heap.get_mut(handle) {
                        *inst
                            .cross_hits
                            .entry(cr_name.clone())
                            .or_default()
                            .entry(tuple)
                            .or_insert(0) += 1;
                        for k in bin_increments {
                            *inst.cross_bin_hits.entry(k).or_insert(0) += 1;
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// §19.5.7: sampling a value (or transition) of an `illegal_bins` is a
    /// run-time error; it counts toward `--error-exit`, and the run goes on.
    pub(super) fn cg_illegal_hit(&mut self, cg_name: &str, bin_key: &str, value: &str) {
        let body = format!(
            "Illegal bin hit at value {}: {}.{}",
            value, cg_name, bin_key
        );
        self.emit_severity_text("Error", &body);
    }

    /// A sampled value as an illegal-bin message shows it: decimal, or
    /// binary when it has x or z bits.
    pub(super) fn cg_value_text(val: &Value) -> String {
        if val.has_xz() {
            format!("{}'b{}", val.width, val.to_bin_string())
        } else if val.is_real {
            val.to_f64().to_string()
        } else if val.is_signed {
            val.to_i64().unwrap_or(0).to_string()
        } else {
            val.to_u64().unwrap_or(0).to_string()
        }
    }
}
