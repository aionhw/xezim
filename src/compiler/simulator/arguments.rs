//! Simulator arguments.

use super::*;
#[allow(unused_imports)]
use crate::{log_eprintln as eprintln, log_println as println};

/// Where the dynamic members of a struct actual come from: storage below
/// `caller_base`, or a call's return staging. With `stage_members` they are
/// installed once every actual is evaluated (`install_struct_formal_colls`).
struct StructArgSource {
    caller_base: Option<String>,
    ret_staged: Option<String>,
    stage_members: bool,
}

impl Simulator {
    /// `exec_let_call` in an expression with a context width: a let instance
    /// is its parenthesized body, so it takes part in the width of the
    /// expression around it (`r8 = p::sum(a4, b4)` keeps the carry). None
    /// when `func` does not name a let (or a subroutine of that name wins).
    #[cold]
    #[inline(never)]
    pub(super) fn let_call_ctx(
        &mut self,
        func: &Expression,
        args: &[Expression],
        ctx_width: u32,
    ) -> Option<Value> {
        // A bare name (imported or compilation-unit let) or `pkg::name` (the
        // parser flattens the scope into a two-segment identifier).
        let ExprKind::Ident(h) = &func.kind else {
            return None;
        };
        if h.root.is_some() || h.path.iter().any(|s| !s.selects.is_empty()) {
            return None;
        }
        let name = h.path.last()?.name.name.as_str();
        let chain_key = match h.path.len() {
            1 => name.to_string(),
            2 if self.module.packages.contains(&h.path[0].name.name) => {
                format!("{}::{}", h.path[0].name.name, name)
            }
            _ => return None,
        };
        let ld = match h.path.len() {
            1 => self.module.lets.get(name)?.clone(),
            2 if self.module.packages.contains(&h.path[0].name.name) => {
                let qual = format!("{}::{}", h.path[0].name.name, name);
                self.module
                    .lets
                    .get(&qual)
                    .or_else(|| self.module.lets.get(name))?
                    .clone()
            }
            _ => return None,
        };
        if self.module.functions.contains_key(name) || self.module.classes.contains_key(name) {
            return None;
        }
        if let Some(Some(ctx)) = self.class_context_stack.last().cloned()
            && self.class_has_method(&ctx, name)
        {
            return None;
        }
        if self.let_call_chain.iter().any(|n| *n == chain_key) {
            // §11.13 (issue #2029 #7): a `let` body that (mutually) re-enters
            // its own expansion is a recursive declaration and is illegal;
            // report it cleanly instead of overflowing the stack.
            eprintln!(
                "Error: recursive let '{}' — a let body may not call itself, directly or mutually (IEEE 1800-2023 §11.13)",
                chain_key
            );
            return None;
        }
        let e = ld.expand(args, func.span).ok()?;
        self.let_call_chain.push(chain_key);
        let v = self.eval_expr_ctx(&e, ctx_width);
        self.let_call_chain.pop();
        Some(v)
    }

    /// IEEE 1800-2023 §11.13: a let the parser could not expand where it was
    /// written (a compilation-unit let, or a package let reached through an
    /// import or `pkg::`). The instance is the let body with the actuals
    /// substituted for the formals (typed formals cast, omitted ones taking
    /// their defaults), evaluated self-determined.
    pub(super) fn exec_let_call(&mut self, ld: &LetDeclaration, args: &[Expression]) -> Value {
        let span = args.first().map(|a| a.span).unwrap_or(ld.span);
        let key = &ld.name.name;
        if self.let_call_chain.iter().any(|n| n == key) {
            eprintln!(
                "Error: recursive let '{}' — a let body may not call itself, directly or mutually (IEEE 1800-2023 §11.13)",
                key
            );
            return Value::zero(32);
        }
        match ld.expand(args, span) {
            Ok(e) => {
                self.let_call_chain.push(key.clone());
                let v = self.eval_expr(&e);
                self.let_call_chain.pop();
                v
            }
            Err(msg) => {
                eprintln!("Error: {} (IEEE 1800-2023 §11.13)", msg);
                Value::zero(32)
            }
        }
    }

    /// Is a method's DECLARED return type a `string` AFTER resolving a TYPE
    /// PARAMETER to its concrete bound (e.g. `virtual function T do_read();`
    /// in `res#(T)`, specialized to `T=string`)? `is_string_data_type`
    /// cannot answer that — the AST holds `TypeReference("T")`, and without
    /// resolving it xezim treats the return as an integral width and
    /// truncates an N-char string to 4 chars when the method returns. Only a
    /// plainly-`string` verdict short-circuits that resize.
    pub(super) fn method_return_is_string(&self, rt: &crate::ast::types::DataType) -> bool {
        use crate::ast::types::DataType;
        if Self::is_string_data_type(rt) {
            return true;
        }
        let DataType::TypeReference { name: tn, .. } = rt else {
            return false;
        };
        // A plain class name is no type parameter, instance binding or
        // typedef (see `plain_class_ref`), so the walk below ends at once.
        if self.plain_class_ref(rt).is_some() {
            return false;
        }
        // Follow a typedef chain, then a type-parameter binding, then its
        // typedef, back to the base kind.
        let mut n = tn.name.name.to_string();
        // Guard against a self-named typedef alias (`typedef req_t #(..)
        // req_t;`) — see `p_local_is_string`.
        let mut seen: Vec<String> = Vec::new();
        loop {
            if seen.iter().any(|sn| *sn == n) || seen.len() >= 16 {
                return false;
            }
            seen.push(n.clone());
            // A type parameter in the ACTIVE specialization binds to a
            // concrete type name (`T` -> `string` / `int` / ...).
            let bound = self
                .resolve_type_param_binding(&n)
                .map(|s| s.to_string())
                .or_else(|| {
                    // `current_spec` is cleared for a BASE/inherited method
                    // reached via `super` (e.g. `super.do_read()` executes
                    // `res#(string)::do_read` with no active specialization),
                    // so fall back to the RECEIVER object's type bindings.
                    let h = self.this_stack.last().copied().flatten()?;
                    let inst = self.heap.get(h)?.as_ref()?;
                    inst.type_bindings().get(&n).cloned()
                });
            if let Some(bound) = bound {
                if bound == "string" {
                    return true;
                }
                let bdt = self.module.typedef_types.get(&bound).cloned();
                if let Some(bd) = bdt {
                    if Self::is_string_data_type(&bd) {
                        return true;
                    }
                    if let DataType::TypeReference { name: bn, .. } = &bd {
                        n = bn.name.name.to_string();
                        continue;
                    }
                }
                return false;
            }
            let bdt = self.module.typedef_types.get(&n).cloned();
            if let Some(bd) = bdt {
                if Self::is_string_data_type(&bd) {
                    return true;
                }
                if let DataType::TypeReference { name: bn, .. } = &bd {
                    n = bn.name.name.to_string();
                    continue;
                }
                return false;
            }
            return false;
        }
    }

    /// Is `dt` directly the `string` data type (no typedef/param resolution)?
    pub(super) fn is_string_data_type(dt: &crate::ast::types::DataType) -> bool {
        matches!(
            dt,
            crate::ast::types::DataType::Simple {
                kind: crate::ast::types::SimpleType::String,
                ..
            }
        )
    }

    /// §11.4.13 / §11.4.5: real operands use numeric equality, including
    /// conversion of an integral operand to real; a NaN must not match itself.
    /// Integral pairs retain wildcard equality.
    #[inline]
    pub(super) fn inside_values_equal(val: &Value, item: &Value) -> Value {
        if val.is_real || item.is_real {
            val.is_equal(item)
        } else {
            val.wildcard_eq(item)
        }
    }

    /// §12.5: a `case` item matches its expression bit for bit (`===`),
    /// which Table 11-1 does not define for a real operand. When either is
    /// real the pair compares numerically, an integral one converted to real
    /// (§11.8.2), so `case (r) 1:` matches `r = 1.0`, as `==` would.
    #[inline]
    pub(super) fn case_values_match(val: &Value, item: &Value) -> bool {
        if val.is_real || item.is_real {
            val.is_equal(item).is_true()
        } else {
            val.case_eq(item).is_true()
        }
    }

    /// IEEE 1800-2017 §12.5.4 `case (e) inside`: an item is a range, a value or
    /// an array, matched with the same rules as the `inside` OPERATOR — ranges
    /// are inclusive and x/z in an item are wildcards for integral operands.
    /// `CaseInside` fell through
    /// to exact `case_eq`, so a range item compared against a garbage value and
    /// a wildcard item never matched: both silently took `default`.
    pub(super) fn case_inside_match(&mut self, val: &Value, pat: &Expression) -> bool {
        if let ExprKind::Range(lo, hi) = &pat.kind {
            // §11.4.13: `$` as the LOW bound is the type's smallest value,
            // as the HIGH bound its largest — an unbounded end always
            // matches (the Dollar eval's u32::MAX sentinel matched nothing
            // as a low bound).
            let lo_ok = matches!(lo.kind, ExprKind::Dollar)
                || val.greater_equal(&self.eval_expr(lo)).is_true();
            let hi_ok = matches!(hi.kind, ExprKind::Dollar)
                || val.less_equal(&self.eval_expr(hi)).is_true();
            return lo_ok && hi_ok;
        }
        // An array item, also an associative one or a call returning an
        // array (§11.4.13, §13.4.1), matches any of its elements.
        if let Some(vals) = self.inside_operand_values(pat) {
            for ev in vals {
                if Self::inside_values_equal(val, &ev).is_true() {
                    return true;
                }
            }
            return false;
        }
        let pv = self.eval_expr(pat);
        Self::inside_values_equal(val, &pv).is_true()
    }

    /// IEEE 1800-2017 §6.12.2: converting a real to an integral type ROUNDS to
    /// the nearest, ties away from zero, and the integer wraps to the target
    /// width (a target wider than 64 bits keeps every bit). One rule for the
    /// simulator and the elaborator: `Value::from_real_wrapped`.
    #[inline]
    pub(super) fn real_to_int(f: f64, width: u32) -> Value {
        Value::from_real_wrapped(f, width)
    }

    /// §6.12.2: a real written into the integral slot whose current value is
    /// `p` — rounded to the slot's width, stamped with its signedness. The
    /// by-name stores (frame locals, struct leaves, collection elements) all
    /// keep the slot's own type this way.
    #[inline]
    pub(super) fn real_into_slot(p: &Value, f: f64) -> Value {
        let mut v = Self::real_to_int(f, p.width.max(1));
        v.is_signed = p.is_signed;
        v
    }

    /// §6.11.2, §13.5: whether the frame leaf `key` (`req.data`) is 2-state,
    /// from the declaration of its root in the active frame, walked member by
    /// member. A suspended task with a same-named formal of another struct
    /// type (`write_t req` with `bit` members) replaces the name-keyed tables,
    /// so those must not decide this activation's 4-state bits. None when the
    /// frame has no typedef for the root or the path is not a member chain.
    fn frame_leaf_two_state(&self, key: &str) -> Option<bool> {
        let mut segs = key.split('.');
        let root = segs.next()?;
        let ty = self.declaring_frame_typedef_of(root)?;
        let mut dt = self.module.typedef_types.get(&ty)?.clone();
        for seg in segs {
            if seg.contains('[') {
                return None;
            }
            let (mdt, dims) = self.member_decl_type(&dt, seg)?;
            if !dims.is_empty() {
                return None;
            }
            dt = mdt;
        }
        Some(
            !self.dt_is_real(&dt)
                && super::elaborate::is_type_two_state_resolved(&dt, &self.module.typedef_types),
        )
    }

    /// §6.11.3, §10.7 (#1819): convert `val` to the width, signedness,
    /// real-ness, and 2-state-ness of an existing call-frame struct leaf `p`.
    pub(super) fn fit_frame_leaf(&self, key: &str, p: &Value, val: &Value) -> Value {
        if p.is_real {
            if self.name_is_shortreal(key) {
                Value::from_f64(val.to_f64() as f32 as f64)
            } else if !val.is_real {
                Value::from_f64(val.to_f64())
            } else {
                val.clone()
            }
        } else if val.is_real {
            if p.width > 0 {
                Self::real_into_slot(p, val.to_f64())
            } else {
                val.clone()
            }
        } else if self.member_cell_is_string(key) {
            // §6.16, §7.2, §13.5.1: a `string` member is dynamic. The leaf's
            // width is the length of the text last stored there (the binder
            // copies an input formal's member in at the actual's length), not
            // a declared width, so fitting to it cut `x.kind = "ZZ"` to the
            // old one-character length.
            val.clone()
        } else if p.width > 0 {
            let mut r = self.fit_member_cell(key, p.width, val);
            if r.has_xz()
                && self
                    .frame_leaf_two_state(key)
                    .unwrap_or_else(|| self.name_is_two_state(key))
            {
                r = r.to_two_state();
            }
            if !self.member_text_overflows(key, p.width, val) {
                r.is_signed = p.is_signed;
            }
            r
        } else {
            val.clone()
        }
    }

    /// §21.2.1.2 / §6.12.2: an integral format letter (`%d`, `%h`, `%o`,
    /// `%b`, `%c`) applied to a REAL argument prints the real converted to an
    /// integer: rounded to the nearest (ties away from zero) 32-bit signed
    /// integer, the width and signedness of `integer`, so `%0d` of 15151.51
    /// is `15152`, `%0h` of -15151.51 is `ffffc4d0` and `%d` pads to 11.
    /// (Simulators agree on the 32-bit two's complement; most print the
    /// decimal signed, one prints it unsigned.)
    #[inline(never)]
    pub(super) fn real_fmt_int(v: &Value) -> Value {
        let mut i = Value::from_real_wrapped(v.to_f64(), 32);
        i.is_signed = true;
        i
    }

    /// §13.4.1: how a function's value converts to its declared return type,
    /// for `ty` already resolved through its typedefs. Anything that is not a
    /// numeric scalar (a handle, string, void, unpacked aggregate or an
    /// unresolved type) keeps its value.
    pub(super) fn ret_conv_of(ty: &DataType, typedef_types: &HashMap<String, DataType>) -> RetConv {
        match ty {
            DataType::Real { kind: crate::ast::types::RealType::ShortReal, .. } => RetConv::ShortReal,
            DataType::Real { .. } => RetConv::Real,
            DataType::IntegerVector { .. }
            | DataType::IntegerAtom { .. }
            | DataType::Enum(_)
            | DataType::Implicit { .. } => RetConv::Int {
                two_state: super::elaborate::is_type_two_state_resolved(ty, typedef_types),
            },
            DataType::Struct(su) if su.packed => RetConv::Int {
                two_state: super::elaborate::is_type_two_state_resolved(ty, typedef_types),
            },
            _ => RetConv::Keep,
        }
    }

    /// `ret_conv_of` for a free function's declared return type.
    pub(super) fn fn_ret_conv(&self, rt: &DataType) -> RetConv {
        let tt = &self.module.typedef_types;
        Self::ret_conv_of(super::elaborate::resolve_typedef_chain(rt, tt), tt)
    }

    /// `ret_conv_of` for a class method's declared return type: a typedef of
    /// the class (or an ancestor) wins over a same-named global one, and a
    /// type parameter takes the type bound on the running object (§8.25).
    pub(super) fn method_ret_conv(&self, rt: &DataType, cname: &str) -> RetConv {
        let tt = self.method_typedef_types();
        if let DataType::TypeReference {
            name, dimensions, ..
        } = rt
            && !name.has_scope()
            && dimensions.is_empty()
        {
            let tn = name.name.name.as_str();
            if self.module.classes.contains_key(tn) {
                return RetConv::Keep;
            }
            if let Some(dt) = self.class_local_typedef(cname, tn) {
                return Self::ret_conv_of(super::elaborate::resolve_typedef_chain(dt, tt), tt);
            }
            if self.class_member_names().params.contains(tn)
                || self
                    .module
                    .classes
                    .get(cname)
                    .is_some_and(|cd| cd.type_param_names.iter().any(|t| t == tn))
            {
                return match self.type_param_concrete_in(rt, cname) {
                    Some(c) => self.concrete_ret_conv(&c),
                    None => RetConv::Keep,
                };
            }
        }
        Self::ret_conv_of(super::elaborate::resolve_typedef_chain(rt, tt), tt)
    }

    /// `ret_conv_of` for a concrete type-parameter binding, given by name.
    pub(super) fn concrete_ret_conv(&self, name: &str) -> RetConv {
        if name == "shortreal" {
            return RetConv::ShortReal;
        }
        if matches!(name, "real" | "realtime") {
            return RetConv::Real;
        }
        if let Some(dt) = self.module.typedef_types.get(name) {
            let tt = &self.module.typedef_types;
            return Self::ret_conv_of(super::elaborate::resolve_typedef_chain(dt, tt), tt);
        }
        if matches!(name, "bit" | "logic" | "reg")
            || atom_type_keyword_width(name).is_some()
            || vector_fragment_width(name).is_some()
        {
            return RetConv::Int {
                two_state: self.concrete_type_two_state(name),
            };
        }
        RetConv::Keep
    }

    /// §13.4.1 / §10.7: convert a returned value to the numeric kind of its
    /// declared return type, exactly as assigning it to a variable of that
    /// type would. A real converts to an integral return by rounding
    /// (§6.12.2) — before this, `function int f(); return 7.6;` handed the
    /// caller the real 7.6 (and a 64-bit return its raw f64 bits) — and an
    /// integral value converts to a real return. Width and signedness are
    /// fitted by the caller; a 2-state return also maps X/Z to 0 (§6.3.1),
    /// which the caller applies after that fit via `ret_two_state`.
    /// `width` (0 = 64) and `signed` size an integral result for a caller
    /// that does not fit it afterwards.
    #[cold]
    #[inline(never)]
    pub(super) fn ret_convert(v: Value, conv: RetConv, width: u32, signed: Option<bool>) -> Value {
        match conv {
            RetConv::Int { .. } if v.is_real => {
                let mut r = Self::real_to_int(v.to_f64(), if width > 0 { width } else { 64 });
                if let Some(sg) = signed {
                    r.is_signed = sg;
                }
                r
            }
            RetConv::ShortReal => Value::from_f64(v.to_f64() as f32 as f64),
            RetConv::Real if !v.is_real && !v.is_fill => Value::from_f64(v.to_f64()),
            _ => v,
        }
    }

    /// Width and signedness of a class method's declared return type that
    /// the method epilogue's own fits do not cover: an enum, a packed struct
    /// or a typedef (the class's own first). `(0, None)` otherwise.
    #[cold]
    #[inline(never)]
    pub(super) fn method_ret_typedef_fit(&self, rt: &DataType, cname: &str) -> (u32, Option<bool>) {
        let tt = self.method_typedef_types();
        let dt = match rt {
            DataType::TypeReference {
                name, dimensions, ..
            } if dimensions.is_empty() => {
                let local = (!name.has_scope())
                    .then(|| self.class_local_typedef(cname, &name.name.name))
                    .flatten();
                match local {
                    Some(dt) => super::elaborate::resolve_typedef_chain(dt, tt),
                    None => super::elaborate::resolve_typedef_chain(rt, tt),
                }
            }
            DataType::Enum(_) | DataType::Struct(_) => rt,
            _ => return (0, None),
        };
        if matches!(dt, DataType::TypeReference { .. }) {
            return (0, None);
        }
        let w = resolve_type_width(
            dt,
            Some(&self.module.parameters),
            Some(self.method_typedef_widths()),
        );
        (w, Some(super::elaborate::is_type_signed_resolved(dt, tt)))
    }

    /// §13.4.1: a compiled method's declared return is integral (the method
    /// compiler admits no real return type), but its body can still produce
    /// a real, and a 64-bit `Resize` keeps a real as is: convert it by value,
    /// or a `longint` method returning `t / 1ns` handed back the f64 bits.
    /// A string result (width 0) keeps its value.
    #[cold]
    #[inline(never)]
    pub(super) fn compiled_ret_from_real(v: &Value, width: u32) -> Value {
        if width == 0 {
            return v.clone();
        }
        Self::real_to_int(v.to_f64(), width)
    }

    /// Whether `ret_convert` changes `v` (the cheap inline test).
    #[inline]
    pub(super) fn ret_needs_convert(v: &Value, conv: RetConv) -> bool {
        match conv {
            RetConv::Keep => false,
            RetConv::ShortReal => true,
            RetConv::Real => !v.is_real && !v.is_fill,
            RetConv::Int { .. } => v.is_real,
        }
    }

    /// The 2-state half of the §13.4.1 return conversion: X/Z read as 0.
    #[inline]
    pub(super) fn ret_two_state(v: Value, conv: RetConv) -> Value {
        match conv {
            RetConv::Int { two_state: true } if v.has_xz() => v.to_two_state(),
            _ => v,
        }
    }

    /// The full `a::b::c` join of a pure `::`-chain expression (nested
    /// member accesses rooted at a plain identifier), or `None` when the
    /// expression is not a pure name chain. Unlike
    /// [`Self::named_cast_key`] there is NO suffix fallback — used where a
    /// partial match would capture a same-named local.
    /// §8.9/§8.25: the store of a class-scoped static array receiver of an
    /// element select. Fixed arrays and dynamic collections both use the
    /// same store reached through an object handle or the declaring class.
    pub(super) fn class_scoped_elem_store(&mut self, e: &Expression) -> Option<String> {
        if self.class_member_names().static_or_param.is_empty() {
            return None;
        }
        // §8.23: an explicit `Cls::member` names the class scope even
        // when a property/local/signal shadows the class name; only the
        // dotted form resolves through the shadowing declaration (§8.3).
        let (head, member, scoped) = match &e.kind {
            ExprKind::Ident(h)
                if h.path.len() == 2
                    && h.root.is_none()
                    && h.path.iter().all(|s| s.selects.is_empty()) =>
            {
                (
                    h.path[0].name.name.as_str(),
                    h.path[1].name.name.as_str(),
                    h.path[1].scoped,
                )
            }
            ExprKind::MemberAccess(bx_member_access) => { let (expr, member) = (&bx_member_access.expr, &bx_member_access.member); match &expr.kind {
                ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
                    (h.path[0].name.name.as_str(), member.name.as_str(), bx_member_access.scoped)
                }
                _ => return None,
            } },
            _ => return None,
        };
        if !self.class_member_names().static_or_param.contains(member) {
            return None;
        }
        if !scoped && self.class_of_var(head).is_some()
            && let Some(handle) = self.eval_ident_handle(head)
            && let Some(instance) = self.heap.get(handle).and_then(Option::as_deref)
            && (self.collection_is_static_in(&instance.class_name, member)
                || self.static_fixed_key_in_spec(&instance.class_name, member, instance.spec()).is_some())
        {
            return self.handle_collection_name(handle, member);
        }
        if !scoped && (self.local_stack.last().is_some_and(|l| l.contains_key(head))
            || self.signal_name_to_id.contains_key(head)
            || self.enclosing_class_property_shadows(head))
        {
            return None;
        }
        if self.module.classes.contains_key(head) {
            return self
                .static_fixed_key_in(head, member)
                .or_else(|| self.class_scoped_static_coll(head, member));
        }
        let (base, sig) = self.scope_prefix_spec(head)?;
        let spec = (base, sig);
        if let Some(k) = self.static_fixed_key_in_spec(&spec.0, member, Some(&spec)) {
            self.ensure_spec_statics(&spec.0, &spec.1);
            return Some(k);
        }
        let (base, sig) = spec;
        if !self.member_is_static_coll(&base, member) {
            return None;
        }
        let saved = self.current_spec.replace((base.clone(), sig));
        let key = self.static_prop_key(&base, member);
        self.current_spec = saved;
        key
    }

    /// §8.25/§8.25.1: the specialization a class-scope prefix that is not a
    /// class name denotes — a type parameter or a typedef of a
    /// specialization (`alias_t::m`; see `resolve_class_scope_prefix`).
    /// None for any other name, after a one-probe name prefilter.
    pub(super) fn scope_prefix_spec(&self, head: &str) -> Option<(String, String)> {
        if !self.class_member_names().scope_prefixes.contains(head) {
            return None;
        }
        match self.resolve_class_scope_prefix(head)? {
            (base, Some(sig)) => Some((base, sig)),
            _ => None,
        }
    }

    /// The root name of a `a.b.c` / `a::b::c` member chain.
    pub(super) fn member_chain_root(mut e: &Expression) -> Option<&str> {
        loop {
            match &e.kind {
                ExprKind::MemberAccess(bx_member_access1) => { let expr = &bx_member_access1.expr; e = expr },
                ExprKind::Ident(h) if h.path.len() == 1 => return Some(&h.path[0].name.name),
                _ => return None,
            }
        }
    }

    pub(super) fn expr_scoped_chain_key(e: &Expression) -> Option<String> {
        let mut links: Vec<String> = Vec::new();
        let mut cur = e;
        for _ in 0..16 {
            match &cur.kind {
                ExprKind::MemberAccess(bx_member_access2) => {let (expr, member) = (&bx_member_access2.expr, &bx_member_access2.member);
                    links.push(member.name.clone());
                    cur = expr;
                }
                ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
                    links.push(h.path[0].name.name.clone());
                    links.reverse();
                    return Some(links.join("::"));
                }
                _ => return None,
            }
        }
        None
    }

    /// §6.24.1: a cast whose casting type is a constant primary is a SIZE
    /// cast. A field of a struct parameter (`pt.DEPTH'(x)`, also written
    /// `(pt.DEPTH)'(x)`) parses like a scoped type name and arrives as a
    /// named cast, but it names a value: its root is a parameter in scope.
    /// The field's value, or None for any other target.
    pub(super) fn member_cast_size(&mut self, target: &Expression) -> Option<u32> {
        // Walk to the root identifier; a bare `N'(x)` is not a field and
        // keeps the parameter arm of the caller.
        let mut root = target;
        let mut field = false;
        let h = loop {
            match &root.kind {
                ExprKind::Paren(inner) => root = inner,
                ExprKind::MemberAccess(bx_member_access3) => {let expr = &bx_member_access3.expr;
                    field = true;
                    root = expr;
                }
                ExprKind::Ident(h) => break h,
                _ => return None,
            }
        };
        // Shape first: every named cast comes through here, and a bare
        // `T'(x)` must not pay for the scoped parameter lookup.
        if !field && h.path.len() < 2 {
            return None;
        }
        // The parameter is a prefix of the path. An instance's names arrive
        // with the instance folded into the first segment (`u.pt` . `DEPTH`),
        // which no scoped lookup of a bare name finds, and a `$root`-rooted
        // path spells the instance out (`$root.u.pt.DEPTH`).
        let mut key = String::new();
        let mut is_param = match h.root.as_deref() {
            None => self.scoped_param_value(&h.path[0].name.name).is_some(),
            Some("$root") => false,
            Some(_) => return None,
        };
        let prefixes = if field { h.path.len() } else { h.path.len() - 1 };
        for seg in &h.path[..prefixes] {
            if !key.is_empty() {
                key.push('.');
            }
            key.push_str(&seg.name.name);
            is_param = is_param || self.module.parameters.contains_key(key.as_str());
        }
        if !is_param {
            return None;
        }
        // Elaboration also keys each member of a struct parameter by its
        // whole path (`u.pt.DEPTH`); take that value when there is one.
        let member_value = (!field)
            .then(|| {
                key.push('.');
                key.push_str(&h.path.last()?.name.name);
                self.module.parameters.get(key.as_str()).cloned()
            })
            .flatten();
        let v = member_value.unwrap_or_else(|| self.eval_expr(target));
        if v.has_xz() || v.is_real {
            return None;
        }
        v.to_u64()
            .filter(|&n| n > 0)
            .and_then(|n| u32::try_from(n).ok())
    }

    /// The width of a PARAMETERIZED-class-scoped integral typedef target
    /// (`db::T`, `pkg::db::T`). The stored type still carries the class
    /// parameter in its dimensions (`logic [W-1:0]`), which the design
    /// parameter table cannot size, so sizing the type directly collapses
    /// to one bit. Inside a specialization of the class or of a subclass
    /// of it (`C::T` in `C#(32)`, or in `D#(32) extends C#(W)`) the scope
    /// is the CURRENT specialization (§8.25.1), mapped through the extends
    /// clause, and the width follows it; anywhere else a bare scope binds
    /// the default specialization (a compatibility divergence from
    /// §8.25.1, which forbids the bare form — see
    /// `check_unspecialized_class_scopes`), whose width the typedefs
    /// table holds. The lexical class context decides: an argument
    /// evaluated in a caller's scope (§13.5) takes the caller's
    /// specialization, and a bare scope in module code the default, even
    /// while a callee specialization is bound.
    ///
    /// `None` for every other target — a package typedef (`pkg::r_t`), a
    /// non-parameterized class's typedef, and a real, string, or unpacked
    /// aggregate target, whose cast operand stays self-determined
    /// (§6.24.1): the typedefs table records a storage width for those
    /// too, and imposing it as the operand context silently widened
    /// `pkg::r_t'(4'd15 + 4'd1)` to a 64-bit integer addition.
    pub(super) fn scoped_typedef_width(&mut self, name: &str) -> Option<u32> {
        let (scope, _leaf) = name.rsplit_once("::")?;
        let dt = self.module.typedef_types.get(name)?.clone();
        if self.cast_context_width(&dt) == 0 || self.type_is_unpacked_collection_name(name) {
            return None;
        }
        // The scope must resolve to a parameterized class: the scope
        // itself (`db`, `Outer::Inner`), or a suffix of it when a package
        // qualifier precedes the class (`pkg::db`, `pkg::Outer::Inner`).
        let mut cand = scope;
        let class = loop {
            if self.module.classes.contains_key(cand) {
                break cand.to_string();
            }
            cand = cand.split_once("::")?.1;
        };
        if !self.class_is_parameterized(&class) {
            return None;
        }
        // §8.25.1: inside `C#(32)` — or a subclass specialization that
        // binds `C`'s parameters through its extends clause (`D#(8)
        // extends C#(X*4)`) — `C::T` is that specialization's typedef.
        // The candidate is the specialization of the lexical scope: the
        // caller's while an argument is evaluated (§13.5), else the
        // active one. Outside the class's own declaration (module code,
        // an unrelated class) there is no candidate and the bare scope
        // binds the default specialization below.
        let lexical_ok = self.lexical_context_is_a(&class)
            || self
                .class_context_stack
                .last()
                .and_then(|c| c.as_deref())
                .is_some_and(|ctx| {
                    ctx.strip_prefix(class.as_str())
                        .is_some_and(|rest| rest.starts_with("::"))
                });
        if lexical_ok {
            let relates = |sim: &Self, b: &str, s: &str| {
                b == class || sim.class_extends(&sim.spec_entry_cow(b, s), &class)
            };
            let candidate = self
                .arg_scope_caller_spec()
                .filter(|(b, s)| relates(self, b, s))
                .or_else(|| {
                    self.current_spec
                        .clone()
                        .filter(|(b, s)| relates(self, b, s))
                })
                .or_else(|| {
                    self.spec_scope_stack
                        .iter()
                        .rev()
                        .find(|(b, s)| relates(self, b, s))
                        .cloned()
                });
            if let Some((base, sig)) = candidate {
                // Map the candidate to `class`'s own specialization
                // (`D#(8)` -> `C#(32)`), then size the stored type with
                // that specialization's parameters bound.
                let entry = self.spec_entry_cow(&base, &sig).into_owned();
                let anc_sig = self
                    .ancestor_spec(&base, &sig, &class)
                    .or_else(|| self.ancestor_spec(&entry, &sig, &class));
                if let Some(anc_sig) = anc_sig {
                    let saved = self.current_spec.replace((class.clone(), anc_sig));
                    let resolved = self.resolve_dt(&dt);
                    let bound = self
                        .bind_type_params_in(&resolved, &|n| {
                            self.resolve_type_param_binding(n)
                        })
                        .unwrap_or(resolved);
                    let spec_params = self.class_spec_value_params();
                    let env = self.spec_param_env(&spec_params);
                    let w = super::elaborate::resolve_type_width_env(
                        &bound,
                        Some(&env),
                        Some(&self.module.typedefs),
                    );
                    self.current_spec = saved;
                    if w > 0 {
                        return Some(w);
                    }
                }
            }
        }
        self.module.typedefs.get(name).copied().filter(|&w| w > 0)
    }

    /// The table key of a parser-lowered named cast's target (`T'(v)`,
    /// `pkg::T'(v)`, `pkg::cls::T'(v)`). A scoped name prefers its
    /// qualified registration (`pkg::T`, `pkg::cls::T`), so a same-named
    /// module-local typedef cannot capture it; a `::`-chained scope
    /// (§8.23) parses as nested member accesses and is joined the same
    /// way, trying the longest chain first and falling back to shorter
    /// suffixes then the bare leaf.
    pub(super) fn named_cast_key(&self, e: &Expression) -> Option<String> {
        // Flatten the (possibly nested) member-access chain into
        // [root, link..., leaf].
        let mut links: Vec<String> = Vec::new();
        let mut cur = e;
        loop {
            match &cur.kind {
                ExprKind::MemberAccess(bx_member_access4) => {let (expr, member) = (&bx_member_access4.expr, &bx_member_access4.member);
                    links.push(member.name.clone());
                    cur = expr;
                }
                // `cls::N` may also arrive as one scoped identifier path.
                ExprKind::Ident(h) => {
                    links.extend(h.path.iter().rev().map(|sg| sg.name.name.clone()));
                    break;
                }
                _ => return None,
            }
        }
        links.reverse();
        let m = &self.module;
        // Try the longest join first (`pkg::cls::T`), then shorter
        // suffixes (`cls::T`), then the bare leaf — the old single-link
        // behavior is the len==2 case.
        for start in 0..links.len() {
            let key = links[start..].join("::");
            if m.typedef_types.contains_key(&key)
                || m.typedefs.contains_key(&key)
                || m.parameters.contains_key(&key)
            {
                return Some(key);
            }
        }
        links.last().cloned()
    }

    /// §6.18 / §6.24.3: a named scalar string target may be an inherited
    /// class alias, a bound type parameter, or a scoped package alias.
    pub(super) fn named_cast_is_string(&self, name: &str) -> bool {
        let classify = |dt: &DataType, scope: &str| {
            Self::is_string_data_type(dt)
                || (matches!(dt, DataType::TypeReference { .. })
                    && self.frame_formal_is_string_in(dt, scope))
        };
        let mut string = false;
        if !name.contains("::") {
            if let Some(bound) = self.resolve_type_param_binding(name) {
                string = bound == "string"
                    || self.module.typedef_types.get(&bound).is_some_and(|dt| {
                        classify(dt, bound.rsplit_once("::").map_or("", |(p, _)| p))
                    });
                return string && !self.type_is_unpacked_collection_name(name);
            }
            let mut class = self.class_context_stack.last().and_then(|c| c.as_deref());
            for _ in 0..64 {
                let Some(cd) = class.and_then(|c| self.module.classes.get(c)) else {
                    break;
                };
                if let Some(dt) = cd.typedef_targets.get(name) {
                    return classify(dt, &cd.name) && !self.type_is_unpacked_collection_name(name);
                }
                class = cd.extends.as_deref();
            }
        }
        if let Some(dt) = self.module.typedef_types.get(name) {
            string = classify(dt, name.rsplit_once("::").map_or("", |(p, _)| p));
        }
        string && !self.type_is_unpacked_collection_name(name)
    }

    /// The `1` that `++`/`--` add to or subtract from `v`, carrying `v`'s
    /// signedness: an unsigned step made the result unsigned, so `++x < 0`
    /// was false for `int x = -5`.
    pub(super) fn inc_dec_step(v: &Value) -> Value {
        let mut one = Value::from_u64(1, v.width);
        one.is_signed = v.is_signed;
        one
    }

    /// §6.24.1: the operand context width a cast to `dt` imposes — the
    /// type's width for an integral target (keyword, enum, packed struct, or
    /// a typedef chain ending in one), 0 for any other target (real, string,
    /// unpacked aggregate, class), whose operand stays self-determined.
    /// True when the typedef named `nm` (following alias chains) carries an
    /// unpacked dimension — a DYNAMIC queue `[$]`, unsized `[]`, or associative
    /// collection. Unlike `type_is_unpacked_collection`, `nm` is the typedef
    /// NAME, because `module.typedef_types` resolves a queue typedef down to its
    /// base integral element type (dropping the `[$]`), leaving the unpacked
    /// dims reachable only through `typedef_unpacked_dims`.
    pub(super) fn type_is_unpacked_collection_name(&self, nm: &str) -> bool {
        let mut cur = nm;
        for _ in 0..16 {
            if self.module.typedef_unpacked_dims.contains_key(cur) {
                return true;
            }
            match self.module.typedef_types.get(cur) {
                Some(crate::ast::types::DataType::TypeReference { name: n, .. })
                    if n.name.name != *cur =>
                {
                    cur = n.name.name.as_str();
                }
                _ => return false,
            }
        }
        false
    }

    /// True when the cast target type `dt` is an UNPACKED ARRAY / QUEUE
    /// (a dynamic `[$]`, unsized `[]`, or associative collection) rather than
    /// a packed integral type. A type cast such as `bit_q_t'(stream)` to such
    /// a target must preserve every element/bit — the result is unpacked, so
    /// collapsing it to the typedef's packed element width would throw away
    /// all but one element (see the uvm_reg_map byte-shift `bit_q_t'({<<{bits}})`).
    /// Follows typedef aliases; `cur.name` is resolved to its concrete form so
    /// `typedef bit_q_t2 bit_q_t` chains resolve too.
    pub(super) fn type_is_unpacked_collection(&self, dt: &crate::ast::types::DataType) -> bool {
        use crate::ast::types::DataType;
        let mut cur = dt;
        for _ in 0..16 {
            match cur {
                // A typedef reference: unpacked dims live on the typedef table.
                DataType::TypeReference { name, .. } => {
                    let key = name.name.name.as_str();
                    if self.module.typedef_unpacked_dims.contains_key(key) {
                        return true;
                    }
                    match self.module.typedef_types.get(key) {
                        Some(DataType::TypeReference { name: n, .. }) if n.name.name == *key => {
                            // Self-referential alias: not a collection.
                            return false;
                        }
                        Some(next) => {
                            cur = next;
                        }
                        None => return false,
                    }
                }
                _ => return false,
            }
        }
        false
    }

    pub(super) fn cast_context_width(&self, dt: &crate::ast::types::DataType) -> u32 {
        use crate::ast::types::DataType;
        let mut cur = dt;
        for _ in 0..16 {
            match cur {
                DataType::IntegerAtom { .. } | DataType::IntegerVector { .. } => break,
                DataType::Enum(_) => break,
                DataType::Struct(su) if su.packed => break,
                DataType::TypeReference { name, .. } => {
                    let key = &name.name.name;
                    match self.module.typedef_types.get(key) {
                        Some(next)
                            if !matches!(next, DataType::TypeReference { name: n, .. }
                                if &n.name.name == key) =>
                        {
                            cur = next
                        }
                        _ if self.module.typedefs.contains_key(key) => break,
                        _ => return 0,
                    }
                }
                _ => return 0,
            }
        }
        super::elaborate::resolve_type_width(
            dt,
            Some(&self.module.parameters),
            Some(&self.module.typedefs),
        )
    }

    /// Bind an ASSOCIATIVE-array actual to a formal: copy the caller's entries to
    /// `<formal>[key]` and register the formal so `.size()`/`.exists()`/indexing
    /// work inside the body. Returns `(formal, actual)`.
    ///
    /// Only tasks did this; functions bound nothing, so `arr.size()` on an assoc
    /// formal read 0.
    /// Is this formal an associative array — either via a direct unpacked
    /// `[key]` dimension (`int aa[int]`) or through an associative typedef
    /// (`typedef int edges_t[KeyType]; … ref edges_t s`), where the dim
    /// lives on the typedef rather than the port?
    pub(super) fn port_is_assoc_array(&self, port: &crate::ast::decl::FunctionPort) -> bool {
        use crate::ast::types::UnpackedDimension as UD;
        // `a[N]` with a parameter N is a fixed size, which the parser hands over as `a[key_t]`.
        if port
            .dimensions
            .iter()
            .any(|d| matches!(d, UD::Associative { .. }))
            && super::elaborate::normalize_unpacked_dims(
                &port.dimensions,
                &self.module.parameters,
                &self.module.typedef_types,
            )
            .iter()
            .any(|d| matches!(d, UD::Associative { .. }))
        {
            return true;
        }
        if let crate::ast::types::DataType::TypeReference { name, .. } = &port.data_type {
            let tn = &name.name.name;
            let concrete = self
                .resolve_type_param_binding(tn)
                .unwrap_or_else(|| tn.clone());
            // A class type is never an associative array.
            if name.scopes.is_empty() && self.module.classes.contains_key(&concrete) {
                return false;
            }
            let scoped = (!name.scopes.is_empty())
                .then(|| self.module.typedef_unpacked_dims.get(&name.qualified()))
                .flatten();
            if let Some(dims) = scoped.or_else(|| self.module.typedef_unpacked_dims.get(&concrete))
            {
                return dims.iter().any(|d| matches!(d, UD::Associative { .. }));
            }
            // CLASS-LOCAL typedef (`typedef bit edges_t[Node];` inside the
            // class): the dim lives on the
            // class's own typedef table, not the module's. Walk the current
            // class context and its ancestors.
            let mut cur = self
                .class_context_stack
                .last()
                .cloned()
                .flatten()
                .or_else(|| {
                    self.this_stack.last().copied().flatten().and_then(|h| {
                        self.heap
                            .get(h)
                            .and_then(|x| x.as_ref())
                            .map(|i| i.class_name.to_string())
                    })
                });
            while let Some(cn) = cur {
                if let Some(cd) = self.module.classes.get(&cn) {
                    if let Some(dims) = cd.typedef_unpacked_dims.get(&concrete) {
                        return dims.iter().any(|d| matches!(d, UD::Associative { .. }));
                    }
                    cur = cd.extends.clone();
                } else {
                    break;
                }
            }
            return false;
        }
        false
    }

    /// §13.5: only a bare name inherits the previous type, already
    /// copied by the parser. An implicit scalar port is one-bit logic.
    /// Keep this rule local to ports: an implicit result type has separate
    /// handling, as do unpacked formals.
    pub(super) fn port_integral(
        &self,
        port: &crate::ast::decl::FunctionPort,
    ) -> Option<(u32, bool)> {
        if port.dimensions.is_empty()
            && matches!(&port.data_type, DataType::Implicit { dimensions, .. } if dimensions.is_empty())
        {
            return Some((1, super::elaborate::is_type_signed(&port.data_type)));
        }
        self.scalar_formal_integral(&port.data_type)
    }

    /// A formal no collection, struct, array or associative binder claims:
    /// no unpacked dimensions and a built-in integral, real or string type.
    pub(super) fn port_is_plain_scalar(port: &crate::ast::decl::FunctionPort) -> bool {
        // §13.5: the parser has resolved inherited types. A remaining
        // implicit formal is integral, including scalar `input v`.
        port.dimensions.is_empty()
            // Packed arrays need per-frame element widths and range labels.
            && !matches!(&port.data_type,
                DataType::IntegerVector { dimensions, .. }
                | DataType::Implicit { dimensions, .. } if dimensions.len() > 1)
            && matches!(
                port.data_type,
                DataType::IntegerAtom { .. }
                    | DataType::Real { .. }
                    | DataType::Simple {
                        kind: crate::ast::types::SimpleType::String,
                        ..
                    }
            )
            || (port.dimensions.is_empty()
                && matches!(
                    &port.data_type,
                    DataType::IntegerVector { dimensions, .. }
                        | DataType::Implicit { dimensions, .. }
                        if dimensions.len() <= 1
                ))
    }

    /// The SHAPE a call actual may be context-sized for: a plain scalar
    /// integral-or-not INPUT port with no unpacked dimensions. An lvalue
    /// actual (`ref`/`output`/`inout`) is the caller's own variable rather
    /// than an expression, and a port with unpacked dimensions, a class
    /// handle, a struct, a collection or a `string` is not something
    /// `resize_for_assign`'s path understands. `actual_context_width` adds the
    /// second half — that the width is statically known; the AST class-method
    /// binder answers the same question from its cached `PortPlan` instead of
    /// recomputing the width on every call.
    pub(super) fn actual_ctx_shape(port: &crate::ast::decl::FunctionPort) -> bool {
        port.dimensions.is_empty()
            && Self::port_is_plain_scalar(port)
            && !matches!(
                port.direction,
                PortDirection::Output | PortDirection::Inout | PortDirection::Ref
            )
    }

    /// §11.6.1/§11.8.2: the width at which a call ACTUAL must be EVALUATED —
    /// the declared width of the FORMAL it binds. A subroutine call is one of
    /// the contexts that determine an expression's width, so `wide9(a + b)`
    /// over 8-bit `a`/`b` and a 9-bit `v` adds at 9 bits (300); evaluated
    /// self-determined the sum keeps the operands' own 8 bits and wraps (44),
    /// and resizing afterwards only zero-extends the value that already lost
    /// its carry.
    ///
    /// `None` — keep the self-determined path — whenever the rule does not
    /// cover the port or the width tables cannot answer it statically: bounds
    /// that depend on parameters (`[W-1:0]`, whose width needs the specialization
    /// to be known) or a type whose width is not a plain integral one.
    pub(super) fn actual_context_width(
        &self,
        port: &crate::ast::decl::FunctionPort,
    ) -> Option<u32> {
        Self::actual_ctx_fixed(port)
            .then(|| {
                super::elaborate::resolve_type_width(
                    &port.data_type,
                    Some(&self.module.parameters),
                    Some(&self.module.typedefs),
                )
            })
            .filter(|w| *w > 0)
    }

    /// The formals `actual_context_width` answers for: an integral input
    /// whose width is fixed by its declaration. The compiled call lowerings
    /// ask the same question so compiled and interpreted calls agree.
    pub(crate) fn actual_ctx_fixed(port: &crate::ast::decl::FunctionPort) -> bool {
        Self::actual_ctx_shape(port)
            && (matches!(port.data_type, DataType::IntegerAtom { .. })
                || Self::packed_dims_are_constant(&port.data_type))
    }

    /// `actual_context_width` for a module- or package-scope task or
    /// function, whose formal bounds may also name a parameter
    /// (`input [W-1:0] v`): such a bound resolves where the call binds, to
    /// the width the bound value is then fitted to (`fit_scalar_formal_seed`),
    /// so the actual is evaluated at that width.
    pub(super) fn free_actual_context_width(
        &self,
        port: &crate::ast::decl::FunctionPort,
    ) -> Option<u32> {
        self.actual_context_width(port).or_else(|| {
            Self::actual_ctx_shape(port)
                .then(|| self.scalar_formal_integral(&port.data_type))
                .flatten()
                .map(|(w, _)| w)
                .filter(|w| *w > 0)
        })
    }

    /// Parameter-free arithmetic bounds (including macro-expanded `[64-1:0]`)
    /// have a fixed width just like literal bounds.
    pub(super) fn packed_dims_are_constant(dt: &DataType) -> bool {
        use crate::ast::types::PackedDimension;
        // A name in a bound may be a class or callee parameter that the
        // global evaluator would resolve to a same-named package parameter.
        fn name_free(e: &Expression) -> bool {
            match &e.kind {
                ExprKind::Number(_) => true,
                ExprKind::Paren(inner) => name_free(inner),
                ExprKind::Unary { operand, .. } => name_free(operand),
                ExprKind::Binary { left, right, .. } => name_free(left) && name_free(right),
                ExprKind::Conditional { condition, then_expr, else_expr } => {
                    name_free(condition) && name_free(then_expr) && name_free(else_expr)
                }
                _ => false,
            }
        }
        match dt {
            DataType::IntegerVector { dimensions, .. } | DataType::Implicit { dimensions, .. } => {
                dimensions.iter().all(|d| match d {
                    PackedDimension::Range { left, right, .. } => {
                        name_free(left)
                            && name_free(right)
                            && crate::elaborate::const_eval_i64_with_params(left, None).is_some()
                            && crate::elaborate::const_eval_i64_with_params(right, None).is_some()
                    }
                    PackedDimension::Unsized(_) => false,
                })
            }
            _ => false,
        }
    }

    /// Defaults are assignment-context expressions too. Called with the
    /// callee's scope active so parameterized packed bounds resolve there.
    pub(super) fn eval_formal_default(
        &mut self,
        port: &crate::ast::decl::FunctionPort,
        default: &Expression,
    ) -> Value {
        if let Some(v) = self.formal_pattern_value(port, default) {
            return v;
        }
        let mut width = self.actual_context_width(port);
        if width.is_none() && Self::actual_ctx_shape(port) {
            if let DataType::IntegerVector { dimensions, .. }
            | DataType::Implicit { dimensions, .. } = &port.data_type
            {
                if let [crate::ast::types::PackedDimension::Range { left, right, .. }] =
                    dimensions.as_slice()
                {
                    let left = self.eval_expr(left);
                    let right = self.eval_expr(right);
                    if let (Some(left), Some(right)) = (left.to_i64(), right.to_i64()) {
                        width = left
                            .abs_diff(right)
                            .checked_add(1)
                            .and_then(|w| u32::try_from(w).ok());
                    }
                }
            }
        }
        match width {
            Some(w) if w > 0 => self.eval_expr_ctx(default, w),
            _ => self.eval_expr(default),
        }
    }

    /// A declared type with no packed-array, struct, enum or typedef layout
    /// to register: an integral atom, a vector with at most one packed
    /// dimension, `real`/`shortreal`/`realtime` or `string`.
    pub(super) fn type_is_plain_scalar(dt: &DataType) -> bool {
        match dt {
            DataType::IntegerAtom { .. } | DataType::Real { .. } => true,
            DataType::IntegerVector { dimensions, .. } => dimensions.len() <= 1,
            DataType::Simple { kind, .. } => {
                matches!(kind, crate::ast::types::SimpleType::String)
            }
            _ => false,
        }
    }

    /// `plain_class_ref` of a formal with no unpacked dimensions. The
    /// collection, struct and array binders, the integral width fitting and
    /// the vif probes all come back empty for such a formal, so it binds
    /// exactly like a scalar.
    pub(super) fn port_class_ref(&self, port: &crate::ast::decl::FunctionPort) -> Option<bool> {
        if !port.dimensions.is_empty() {
            return None;
        }
        self.plain_class_ref(&port.data_type)
    }

    /// An unscoped, dimension-free reference to a plain CLASS -- a class name
    /// that no typedef (module or class-local), enum or class parameter
    /// shares, so every typedef, type-parameter and layout lookup on it
    /// misses and it resolves to the class itself: `Some(false)`.
    /// `Some(true)` when the name is also a forward `typedef class`
    /// placeholder (a `Void` typedef), which answers every layout probe the
    /// same way but registers formals and locals as typedef-typed too. The
    /// name table is built from the class and typedef tables and loses a
    /// name when a procedural `typedef` or an inline-enum local adds it.
    pub(super) fn plain_class_ref(&self, dt: &DataType) -> Option<bool> {
        let DataType::TypeReference {
            name, dimensions, ..
        } = dt
        else {
            return None;
        };
        if !dimensions.is_empty() || name.has_scope() {
            return None;
        }
        let mut cell = self.plain_class_types.borrow_mut();
        let kinds = cell.get_or_insert_with(|| {
            let params = &self.class_member_names().params;
            let mut local_typedefs: HashSet<&str> = HashSet::default();
            for cd in self.module.classes.values() {
                local_typedefs.extend(cd.typedef_names.iter().map(String::as_str));
                local_typedefs.extend(cd.typedef_targets.keys().map(String::as_str));
                local_typedefs.extend(cd.typedef_unpacked_dims.keys().map(String::as_str));
            }
            self.module
                .classes
                .keys()
                .filter_map(|n| {
                    let n = n.as_str();
                    if params.contains(n)
                        || local_typedefs.contains(n)
                        || self.module.typedef_unpacked_dims.contains_key(n)
                        || self.module.typedef_elem_widths.contains_key(n)
                        || self.module.enum_members.contains_key(n)
                    {
                        return None;
                    }
                    let forward = match (
                        self.module.typedef_types.get(n),
                        self.module.typedefs.contains_key(n),
                    ) {
                        (None, false) => false,
                        (Some(DataType::Void(_)), true) => true,
                        _ => return None,
                    };
                    Some((n.to_string(), forward))
                })
                .collect()
        });
        kinds.get(name.name.name.as_str()).copied()
    }

    /// §6.18: whether the design's type tables already hold the procedural
    /// typedef `td` as it now resolves, `width` bits of `dt`. `false` when in
    /// doubt: for an array typedef, and for a type that
    /// `fixed_type_spelling` does not settle.
    pub(super) fn local_typedef_unchanged(
        &self,
        td: &crate::ast::decl::TypedefDeclaration,
        width: u32,
        dt: &DataType,
    ) -> bool {
        let name = td.name.name.as_str();
        td.dimensions.is_empty()
            && self.module.typedefs.get(name) == Some(&width)
            && self.fixed_type_spelling(dt).is_some_and(|new| {
                let held = self.module.typedef_types.get(name);
                held.and_then(|dt| self.fixed_type_spelling(dt)) == Some(new)
            })
    }

    /// A spelling of `dt` that two types share only when they are the same
    /// type, wherever each of them is written: that of a built-in type with
    /// literal packed bounds, or of a class without parameters. `None` for
    /// an enum, whose declaration also declares its constants, for a struct,
    /// and for a type whose text can name different types in different classes
    /// or specializations (§8.25): a type parameter, a parameterized class, a
    /// typedef, or a bound that is no plain number.
    fn fixed_type_spelling(&self, dt: &DataType) -> Option<String> {
        use crate::ast::types::PackedDimension;
        // The digits of a plain decimal number, which is also what
        // `fold_packed_dims_with_params` leaves of a bound that it folds.
        let number = |e: &Expression| match &e.kind {
            ExprKind::Number(n) => match &**n {
                NumberLiteral::Integer {
                    size: None,
                    base: NumberBase::Decimal,
                    value,
                    ..
                } => Some(value.clone()),
                _ => None,
            },
            _ => None,
        };
        match dt {
            DataType::IntegerVector {
                kind,
                signing,
                dimensions,
                ..
            } => {
                let mut spelling = format!("{kind:?} {signing:?}");
                for d in dimensions {
                    let PackedDimension::Range { left, right, .. } = d else {
                        return None;
                    };
                    spelling += &format!(" [{}:{}]", number(left)?, number(right)?);
                }
                Some(spelling)
            }
            DataType::IntegerAtom { kind, signing, .. } => Some(format!("{kind:?} {signing:?}")),
            DataType::Real { kind, .. } => Some(format!("{kind:?}")),
            DataType::Simple { kind, .. } => Some(format!("{kind:?}")),
            // §26.3: a class name that two packages declare is spelled with
            // its package here, so the name settles which class it is.
            DataType::TypeReference { name, .. } => {
                self.plain_class_ref(dt)?;
                let class = self.module.classes.get(&name.name.name)?;
                class
                    .param_order
                    .is_empty()
                    .then(|| format!("class {}", name.name.name))
            }
            _ => None,
        }
    }

    /// The `k`-th name whose metadata a class-method call saves (ports in
    /// order, then the return variable), or `None` when it repeats an
    /// earlier one or `k` is past the end.
    pub(super) fn formal_meta_name<'a>(
        ports: &'a [crate::ast::decl::FunctionPort],
        ret: Option<&'a str>,
        k: usize,
    ) -> Option<&'a str> {
        let name = match ports.get(k) {
            Some(p) => p.name.name.as_str(),
            None if k == ports.len() => ret?,
            None => return None,
        };
        let earlier = &ports[..k.min(ports.len())];
        (!earlier.iter().any(|p| p.name.name == name)).then_some(name)
    }

    /// §6.18, §7.4: the unpacked dimensions of a structure member: its own,
    /// then those of a dimensioned typedef it is declared with (`typedef
    /// real A[2]; struct { A m; }` has `m[0]` and `m[1]`), as the elaborator
    /// registers a module-scope variable's members.
    pub(super) fn member_decl_dims(
        &self,
        m_dt: &DataType,
        own: &[crate::ast::types::UnpackedDimension],
    ) -> Vec<crate::ast::types::UnpackedDimension> {
        let mut dims = own.to_vec();
        if let DataType::TypeReference {
            name, dimensions, ..
        } = m_dt
            && dimensions.is_empty()
            && let Some(td) = self.typedef_unpacked_dims_of(&name.name.name)
        {
            dims.extend(td.iter().cloned());
        }
        dims
    }

    /// §7.2, §7.4: the shape of each fixed unpacked array member of the
    /// procedural-block unpacked structure `base`, whose leaves live by
    /// name, as a module-scope variable's members get theirs at
    /// elaboration: a whole-array write (`s.m = '{default: 2.5}`) finds its
    /// elements through it.
    pub(super) fn register_local_struct_member_arrays(
        &mut self,
        base: &str,
        su: &crate::ast::types::StructUnionType,
        depth: u32,
    ) {
        if depth > 8 {
            return;
        }
        for m in &su.members {
            let nested = self.unpacked_struct_of(&m.data_type);
            for md in &m.declarators {
                let key = format!("{}.{}", base, md.name.name);
                let dims = self.member_decl_dims(&m.data_type, &md.dimensions);
                match (&nested, dims.as_slice()) {
                    (Some(inner), []) => {
                        let inner = inner.clone();
                        self.register_local_struct_member_arrays(&key, &inner, depth + 1);
                    }
                    (None, [_, ..]) => {
                        let Some(lists) = self.member_dim_indices(&dims) else {
                            continue;
                        };
                        // Each dimension's bounds as declared.
                        let bounds: Option<Vec<(i64, i64)>> =
                            lists.iter().map(|l| Some((*l.first()?, *l.last()?))).collect();
                        let Some(bounds) = bounds.filter(|_| !self.has_array_entry(&key) && !self.has_array_2d_or_nd(&key))
                        else {
                            continue;
                        };
                        let w = super::elaborate::resolve_type_width(
                            &m.data_type,
                            Some(&self.module.parameters),
                            Some(&self.module.typedefs),
                        )
                        .max(1);
                        self.meta_note(&key);
                        if bounds.iter().any(|&(l, r)| l > r) {
                            class_metadata!(
                                self.module.unpacked_decl_dims,
                                insert(key.clone(), bounds.clone())
                            );
                        }
                        if bounds[0].0 > bounds[0].1 {
                            class_metadata!(self.module.descending_arrays, insert(key.clone()));
                        }
                        let ranges: Vec<(i64, i64)> =
                            bounds.iter().map(|&(l, r)| (l.min(r), l.max(r))).collect();
                        match ranges[..] {
                            [(lo, hi)] => {
                                class_metadata!(self.module.arrays, insert(key, (lo, hi, w)));
                            }
                            [first, second] => {
                                class_metadata!(self.module.arrays_2d, insert(key, (first, second, w)));
                            }
                            _ => {
                                class_metadata!(self.module.arrays_nd, insert(key, (ranges, w)));
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    /// §7.2: every storage LEAF of an unpacked struct, as
    /// `(key_suffix, caller_expr, width, is_real)`. Recurses into nested
    /// unpacked structs and expands fixed member dimensions, matching the
    /// traversal `copy_unpacked_struct` uses — a struct's storage is its leaves,
    /// and anything that seeds, binds or copies one has to walk all of them.
    /// `base` is the expression the suffixes hang off; pass the actual argument
    /// to get caller-side expressions, or the formal's own name when only the
    /// keys matter.
    pub(super) fn unpacked_struct_leaves(
        &mut self,
        key_prefix: &str,
        base: &Expression,
        su: &crate::ast::types::StructUnionType,
        depth: u32,
        out: &mut Vec<(String, Expression, u32, bool)>,
    ) {
        if depth > 8 {
            return;
        }
        // Every member is listed with an expression of its own.
        self.record_struct_clone(su);
        let mk_member = |b: &Expression, name: &str| {
            Expression::new(
                ExprKind::MemberAccess(Box::new(MemberAccessData {
                    expr: Box::new(b.clone()),
                    member: crate::ast::Identifier {
                        name: name.to_string(),
                        span: b.span,
                    },
                    scoped: false,
                })),
                b.span,
            )
        };
        for m in &su.members {
            if matches!(su.kind, crate::ast::types::StructUnionKind::Union)
                && !std::ptr::eq(&su.members[0], m)
            {
                // §7.2.2/§11.4.14.1: an UNTAGGED union streams/packs as its
                // FIRST member only; the other members are alternate views
                // of the same storage and add no width.
                continue;
            }
            let mw = super::elaborate::resolve_type_width(
                &m.data_type,
                Some(&self.module.parameters),
                Some(&self.module.typedefs),
            );
            let is_real = self.dt_is_real(&m.data_type);
            let nested = self.unpacked_struct_of(&m.data_type);
            // §11.4.14.1 / §7.2.2: an UNTAGGED union member streams/packs as
            // its FIRST member only (the other members are alternate views of
            // the same storage and add no width). `unpacked_struct_of` skips
            // unions (`spreads_member_wise` excludes them), so the member
            // would otherwise become one opaque leaf of the widest member's
            // width; instead emit its first member as a leaf.
            let union_first: Option<(String, u32, bool)> =
                match self.resolve_dt_ref(&m.data_type) {
                    crate::ast::types::DataType::Struct(u)
                        if matches!(
                            u.kind,
                            crate::ast::types::StructUnionKind::Union
                        ) =>
                    {
                        u.members.first().and_then(|fm| {
                            let fmw = super::elaborate::resolve_type_width(
                                &fm.data_type,
                                Some(&self.module.parameters),
                                Some(&self.module.typedefs),
                            );
                            fm.declarators.first().map(|fmd| {
                                (
                                    fmd.name.name.clone(),
                                    fmw,
                                    self.dt_is_real(&fm.data_type),
                                )
                            })
                        })
                    }
                    _ => None,
                };
            for md in &m.declarators {
                // §7.5/§7.10: a dynamic / queue / associative member is a
                // collection of its own (`struct_coll_members`), not a leaf.
                if xezim_core::vhdl::enabled() && Self::has_coll_dim(&md.dimensions) {
                    continue;
                }
                let mkey = format!("{}.{}", key_prefix, md.name.name);
                let dims = self.member_dims(&m.data_type, &md.dimensions);
                let mexpr = mk_member(base, &md.name.name);
                match self.member_elem_indices(&dims) {
                    Some(tups) => {
                        // Every element, last dimension varying fastest —
                        // `m[2][3]` addresses elements `m[i][j]`.
                        for tup in tups {
                            let mut ekey = mkey.clone();
                            let mut eexpr = mexpr.clone();
                            for i in tup {
                                ekey.push_str(&format!("[{}]", i));
                                eexpr = Expression::new(
                                    ExprKind::Index {
                                        expr: Box::new(eexpr),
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
                                );
                            }
                            match &nested {
                                Some(inner) => self.unpacked_struct_leaves(
                                    &ekey,
                                    &eexpr,
                                    &inner.clone(),
                                    depth + 1,
                                    out,
                                ),
                                None => out.push((ekey, eexpr, mw, is_real)),
                            }
                        }
                    }
                    None => {
                        if let Some((fnm, fw, fr)) = &union_first {
                            // §11.4.14.1: an untagged union member streams as
                            // its FIRST member only.
                            out.push((
                                format!("{mkey}.{fnm}"),
                                mk_member(&mexpr, fnm),
                                *fw,
                                *fr,
                            ));
                        } else {
                            match &nested {
                                Some(inner) => self.unpacked_struct_leaves(
                                    &mkey,
                                    &mexpr,
                                    &inner.clone(),
                                    depth + 1,
                                    out,
                                ),
                                None => out.push((mkey, mexpr, mw, is_real)),
                            }
                        }
                    },
                }
            }
        }
    }

    /// Leaf keys of an unpacked struct with each leaf's §6.8 default value
    /// (0 for a 2-state member, 0.0 for a real one, x otherwise) and type.
    pub(super) fn unpacked_struct_leaf_defaults(
        &mut self,
        key_prefix: &str,
        su: &crate::ast::types::StructUnionType,
        depth: u32,
        out: &mut Vec<(String, Value, DataType)>,
    ) {
        if depth > 8 {
            return;
        }
        for m in &su.members {
            let mw = super::elaborate::resolve_type_width(
                &m.data_type,
                Some(&self.module.parameters),
                Some(&self.module.typedefs),
            );
            // §6.18: a typedef preserves the member's real type.
            let is_real = self.dt_is_real(&m.data_type);
            let mut dv = if is_real {
                Value::from_f64(0.0)
            } else if super::elaborate::is_type_two_state_resolved(
                &m.data_type,
                &self.module.typedef_types,
            ) || Self::dt_is_class_handle(&m.data_type, &self.module)
            {
                // §8.4: a class handle member starts null.
                Value::zero(mw)
            } else {
                Value::new(mw)
            };
            // §6.11.3: the leaf carries its member's signedness, which a
            // store into it keeps (a real rounds into it, §6.12.1: `-1.5`
            // into an `int` member reads -2, not 4294967294).
            if !is_real && self.type_is_signed_concrete(&m.data_type) {
                dv.is_signed = true;
            }
            let nested = self.unpacked_struct_of(&m.data_type);
            for md in &m.declarators {
                // Same keys as `unpacked_struct_leaves`: a collection member
                // has no leaf.
                if xezim_core::vhdl::enabled() && Self::has_coll_dim(&md.dimensions) {
                    continue;
                }
                let mkey = format!("{}.{}", key_prefix, md.name.name);
                let dims = self.member_dims(&m.data_type, &md.dimensions);
                // Same keys as `unpacked_struct_leaves`.
                let keys = match self.member_elem_indices(&dims) {
                    Some(tups) => tups
                        .iter()
                        .map(|t| format!("{}{}", mkey, Self::index_suffix(t)))
                        .collect(),
                    None => vec![mkey],
                };
                // §7.2.2: a member's declared default (`int a = 3;`) is the
                // leaf's initial value, for a block-local as for a module
                // variable (whose defaults run as elaboration-time
                // assignments). Scalar members only; the default is an
                // assignment to the member's type.
                let member_default = match (&md.init, &nested) {
                    (Some(init), None) if dims.is_empty() => {
                        let raw = self.eval_expr_ctx(init, mw.max(1));
                        let two_state = super::elaborate::is_type_two_state_resolved(
                            &m.data_type,
                            &self.module.typedef_types,
                        );
                        let signed = self.type_is_signed_concrete(&m.data_type);
                        Some(self.fit_local_decl_init(
                            raw,
                            mw.max(1),
                            &m.data_type,
                            two_state,
                            is_real,
                            signed,
                        ))
                    }
                    _ => None,
                };
                for k in keys {
                    match &nested {
                        Some(inner) => {
                            self.unpacked_struct_leaf_defaults(&k, &inner.clone(), depth + 1, out)
                        }
                        None => out.push((
                            k,
                            member_default.clone().unwrap_or_else(|| dv.clone()),
                            m.data_type.clone(),
                        )),
                    }
                }
            }
        }
    }

    /// A packed-struct member leaf (`s.p` of `struct { pk_t p; } s`) aliases
    /// its fields into the leaf, as a packed-struct variable does.
    pub(super) fn register_packed_leaf_layout(&mut self, key: &str, dt: &DataType) {
        self.meta_note(key);
        if let Some(fields) = self.packed_struct_layout_in_ctx(dt) {
            if !fields.is_empty() {
                class_metadata!(
                    self.module.packed_struct_fields,
                    insert(key.to_string(), fields)
                );
            }
        }
    }

    /// Leaf keys only, for seeding a frame where there is no caller expression.
    pub(super) fn unpacked_struct_leaf_keys(
        &mut self,
        base_name: &str,
        su: &crate::ast::types::StructUnionType,
    ) -> Vec<(String, u32, bool)> {
        let span = crate::ast::Span::dummy();
        let base = Expression::new(
            ExprKind::Ident(Box::new(crate::ast::expr::HierarchicalIdentifier {
                root: None,
                module_scoped: false,
                path: vec![crate::ast::expr::HierPathSegment {
                    name: crate::ast::Identifier {
                        name: base_name.to_string(),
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
        let mut out = Vec::new();
        self.unpacked_struct_leaves(base_name, &base, su, 0, &mut out);
        // The `<base>.` marker (no real leaf can be named that) lets the read
        // and write paths reject an unrelated expression with one hash lookup,
        // before flattening a name.
        self.any_struct_formal_markers = true;
        let mut keys: Vec<(String, u32, bool)> = vec![(format!("{}.", base_name), 0, false)];
        keys.extend(out.into_iter().map(|(k, _, w, r)| (k, w, r)));
        keys
    }

    /// §7.2: collapse an unpacked struct's member leaves into one packed value,
    /// laid out exactly like the packed form of the same type. Needed wherever
    /// a struct has to travel as a VALUE rather than as a set of named leaves —
    /// a function return being the case that matters: the callee's frame is
    /// gone by the time the caller assigns the result, so a name-to-name member
    /// copy is impossible.
    pub(super) fn pack_unpacked_struct(
        &mut self,
        base: &str,
        su: &crate::ast::types::StructUnionType,
    ) -> Option<Value> {
        let fields = self.struct_leaf_layout(base, su);
        let total = fields.iter().map(|(_, o, w, _)| o + w).max().unwrap_or(0);
        if total == 0 {
            return None;
        }
        let mut out = Value::new(total);
        let mut any = false;
        let mut overflow: Vec<(usize, Value)> = Vec::new();
        for (i, (key, off, w, is_real)) in fields.iter().enumerate() {
            let Some(v) = self.get_signal_value_by_name(key) else {
                continue;
            };
            any = true;
            Self::copy_leaf_bits(&mut out, *off, &v, 0, *w);
            if *w == super::string_members::STRING_CELL_WIDTH && v.width > *w && !is_real {
                overflow.push((i, v));
            }
        }
        // §6.16: a longer `string` member rides in the text tail.
        if !overflow.is_empty() {
            let pos = self.struct_string_leaf_positions(su, &fields, base.len());
            out = Self::append_struct_string_tail(out, total, &pos, &overflow);
        }
        any.then_some(out)
    }

    /// `dst[dst_off +: w] = src[src_off +: w]`, a bit past `src` reading 0
    /// (or the fill bit), as a per-bit copy would — but word by word: a
    /// struct with a 2-D packed member (`bit [256:0][511:0] wdata`) is about
    /// 150k bits, packed and spread on every call that passes it by value.
    pub(super) fn copy_leaf_bits(dst: &mut Value, dst_off: u32, src: &Value, src_off: u32, w: u32) {
        let n = if src.is_fill {
            0
        } else {
            w.min(src.width.saturating_sub(src_off))
        };
        if n > 0 {
            dst.copy_bits_from(dst_off as usize, src, src_off as usize, n as usize);
        }
        for i in n..w {
            dst.set_bit((dst_off + i) as usize, src.get_bit((src_off + i) as usize));
        }
    }

    /// Bit layout over an unpacked struct's LEAVES, as `(key, offset, width,
    /// is_real)`. Reverse declaration order with ascending offsets, matching
    /// `struct_field_layout` for a flat struct, and extended to nested members
    /// and member dimensions — which have no field of their own to lay out.
    pub(super) fn struct_leaf_layout(
        &mut self,
        base: &str,
        su: &crate::ast::types::StructUnionType,
    ) -> Vec<(String, u32, u32, bool)> {
        let mut leaves = self.unpacked_struct_leaf_keys(base, su);
        leaves.retain(|(k, _, _)| !k.ends_with('.'));
        let mut out = Vec::with_capacity(leaves.len());
        let mut off = 0u32;
        for (k, w, is_real) in leaves.into_iter().rev() {
            out.push((k, off, w, is_real));
            off += w;
        }
        out
    }

    /// §7.2/§18.4: collapse an unpacked-struct class property's per-instance
    /// cells into one packed value, laid out like `pack_unpacked_struct` so the
    /// two are interchangeable at a call boundary.
    pub(super) fn pack_class_unpacked(
        &mut self,
        handle: usize,
        prop: &str,
        su: &crate::ast::types::StructUnionType,
    ) -> Option<Value> {
        let fields = self.struct_leaf_layout("X", su);
        let total = fields.iter().map(|(_, o, w, _)| o + w).max().unwrap_or(0);
        if total == 0 {
            return None;
        }
        let mut out = Value::new(total);
        let mut any = false;
        let mut overflow: Vec<(usize, Value)> = Vec::new();
        for (i, (key, off, w, is_real)) in fields.iter().enumerate() {
            let cell = format!("{}{}", prop, &key[1..]);
            let Some(v) = self
                .heap
                .get(handle)
                .and_then(|o| o.as_ref())
                .and_then(|i| i.read_prop(&cell))
                .cloned()
            else {
                continue;
            };
            any = true;
            Self::copy_leaf_bits(&mut out, *off, &v, 0, *w);
            if *w == super::string_members::STRING_CELL_WIDTH && v.width > *w && !is_real {
                overflow.push((i, v));
            }
        }
        // §6.16: a longer `string` member rides in the text tail.
        if !overflow.is_empty() {
            let pos = self.struct_string_leaf_positions(su, &fields, 1);
            out = Self::append_struct_string_tail(out, total, &pos, &overflow);
        }
        any.then_some(out)
    }

    /// The inverse: scatter a packed value across an unpacked struct's leaves.
    pub(super) fn spread_into_unpacked_struct(
        &mut self,
        dst: &str,
        su: &crate::ast::types::StructUnionType,
        v: &Value,
    ) -> bool {
        let fields = self.struct_leaf_layout(dst, su);
        if fields.is_empty() {
            return false;
        }
        let texts = self.struct_value_texts(su, &fields, dst.len(), v);
        for (i, (leaf, off, w, is_real)) in fields.into_iter().enumerate() {
            // §6.16: a `string` member longer than its cell, from the tail.
            if let Some(t) = texts.iter().find(|(p, _)| *p == i).map(|(_, t)| t.clone()) {
                self.write_leaf_by_name(&leaf, t);
                continue;
            }
            let mut mv = Value::new(w);
            Self::copy_leaf_bits(&mut mv, 0, v, off, w);
            if is_real {
                // `Value::from_f64` stores `f.to_bits()`, and packing copied
                // those raw IEEE-754 bits into the aggregate — so recovering
                // the member is `from_bits`, not an integer cast. The cast
                // reinterpreted the bit pattern as an integer, so a struct
                // with a `real` member assigned WHOLE (function return,
                // assignment pattern) read 4.0 back as 4.6161896e18.
                let f = f64::from_bits(mv.to_u64().unwrap_or(0));
                self.write_leaf_by_name(&leaf, Value::from_f64(f));
            } else {
                self.write_leaf_by_name(&leaf, mv);
            }
        }
        if Self::spreads_member_wise(su) {
            self.mark_assoc_struct_entry(dst);
        }
        true
    }

    /// The leaves of a packed struct VALUE `v` (laid out as
    /// `pack_unpacked_struct` lays out `su`), keyed as `struct_leaf_layout`
    /// keys them under `base`.
    pub(super) fn split_packed_struct(
        &mut self,
        base: &str,
        su: &crate::ast::types::StructUnionType,
        v: &Value,
    ) -> Vec<(String, Value)> {
        let fields = self.struct_leaf_layout(base, su);
        let texts = self.struct_value_texts(su, &fields, base.len(), v);
        let mut out = Vec::with_capacity(fields.len());
        for (i, (leaf, off, w, is_real)) in fields.into_iter().enumerate() {
            // §6.16: a `string` member longer than its cell, from the tail.
            if let Some(t) = texts.iter().find(|(p, _)| *p == i).map(|(_, t)| t.clone()) {
                out.push((leaf, t));
                continue;
            }
            let mut mv = Value::new(w);
            Self::copy_leaf_bits(&mut mv, 0, v, off, w);
            if is_real {
                mv = Value::from_f64(f64::from_bits(mv.to_u64().unwrap_or(0)));
            }
            out.push((leaf, mv));
        }
        out
    }

    /// §13.5.1/§7.2: an unpacked-struct actual that is a CALL (`f()`,
    /// `q.pop_front()`) is one value: evaluate it ONCE and hand out its
    /// leaves by their keys under `base`. Reading `arg.member` per member
    /// re-ran the call for every member — a `pop_front()` actual popped once
    /// per member and bound nothing.
    pub(super) fn call_struct_leaf_values(
        &mut self,
        base: &str,
        su: &crate::ast::types::StructUnionType,
        arg: &Expression,
    ) -> Option<HashMap<String, Value>> {
        let mut e = arg;
        while let ExprKind::Paren(i) = &e.kind {
            e = i;
        }
        if !matches!(e.kind, ExprKind::Call(_)) {
            return None;
        }
        // Only this call's `return` may leave dynamic members staged.
        self.pending_ret_struct = None;
        let v = self.eval_expr(e);
        let mut leaves = self.split_packed_struct(base, su, &v);
        // §6.11.3, §13.4.1: the packed value has no sign per member.
        for (key, leaf) in &mut leaves {
            if !leaf.is_real
                && self
                    .struct_leaf_type(su, &key[base.len()..])
                    .is_some_and(|dt| self.type_is_signed_concrete(dt))
            {
                leaf.is_signed = true;
            }
        }
        Some(leaves.into_iter().collect())
    }

    /// The type of the member that leaf `tail` (`.a`, `.inner.x`,
    /// `.arr[2].y`, as `struct_leaf_layout` spells a key after its base)
    /// names in `su`.
    fn struct_leaf_type<'a>(
        &'a self,
        mut su: &'a crate::ast::types::StructUnionType,
        tail: &str,
    ) -> Option<&'a DataType> {
        let mut segs = tail.strip_prefix('.')?.split('.').peekable();
        loop {
            let seg = segs.next()?;
            let name = seg.split('[').next().unwrap_or(seg);
            let dt = &su
                .members
                .iter()
                .find(|m| m.declarators.iter().any(|d| d.name.name == name))?
                .data_type;
            if segs.peek().is_none() {
                return Some(dt);
            }
            match self.resolve_dt_ref(dt) {
                DataType::Struct(inner) => su = inner,
                _ => return None,
            }
        }
    }

    /// The lvalue naming leaf `tail` (`.a`, `.inner.x`, `.arr[2].y`, as
    /// `struct_leaf_layout` spells a key after its base) under `base`.
    pub(super) fn leaf_lvalue_of(base: &Expression, tail: &str) -> Option<Expression> {
        let mut lv = base.clone();
        for seg in tail.strip_prefix('.')?.split('.') {
            match seg.split_once('[') {
                Some((name, rest)) => {
                    let mut idx = Vec::new();
                    for part in rest.split('[') {
                        idx.push(part.trim_end_matches(']').parse::<i64>().ok()?);
                    }
                    lv = Self::append_elem_path(&lv, name, &idx);
                }
                None => lv = Self::append_member_expr(&lv, seg),
            }
        }
        Some(lv)
    }

    pub(super) fn member_dims<'a>(
        &self,
        dt: &DataType,
        declared: &'a [crate::ast::types::UnpackedDimension],
    ) -> std::borrow::Cow<'a, [crate::ast::types::UnpackedDimension]> {
        super::elaborate::struct_member_dims(dt, declared, &self.module.typedef_unpacked_dims)
    }

    /// The resolved struct type when `dt` is an UNPACKED struct whose members
    /// are stored one-per-leaf (§7.2), else `None`.
    pub(super) fn unpacked_struct_of(
        &self,
        dt: &DataType,
    ) -> Option<crate::ast::types::StructUnionType> {
        match self.resolve_dt_ref(dt) {
            DataType::Struct(su) if Self::spreads_member_wise(su) => {
                self.record_struct_clone(su);
                Some(su.clone())
            }
            _ => None,
        }
    }

    /// §13.5.2: bind an UNPACKED-struct formal member-wise. Inputs copy the
    /// caller's members in; a pure output starts its members unwritten. Returns
    /// the `(frame_key, caller_member_expr)` pairs an out/inout/ref formal must
    /// copy back on return, which ride the ordinary output-binding path.
    pub(super) fn bind_unpacked_struct_formal(
        &mut self,
        port_name: &str,
        dt: &DataType,
        dir: PortDirection,
        arg: &Expression,
        locals: &mut HashMap<String, Value>,
    ) -> Option<Vec<(String, Expression)>> {
        let su = self.unpacked_struct_of(dt)?;
        // §6.18, §7.4: a typedef of an array of structs is no struct.
        if !self.member_dims(dt, &[]).is_empty() {
            return None;
        }
        // §11.4.11, §13.5: a conditional actual is the arm its predicate
        // selects (or, when ambiguous, both arms merged), evaluated once;
        // reading `(c ? a : b).m` per member read 0.
        let selected;
        let arg = match self.selected_aggregate_formal_rhs(dt, &[], arg) {
            Some(e) => {
                selected = e;
                &selected
            }
            None => arg,
        };
        let copies_in = matches!(
            dir,
            PortDirection::Input | PortDirection::Inout | PortDirection::Ref
        );
        let copies_out = matches!(
            dir,
            PortDirection::Output | PortDirection::Inout | PortDirection::Ref
        );
        // Walk LEAVES, not top-level members: a member that is itself an
        // unpacked struct, or that carries an unpacked dimension, has no
        // storage of its own — only the leaves beneath it do. Binding only the
        // top level left `p.inner.x` and `p.arr[i]` unbound in the callee.
        let leaves = self.struct_formal_leaves_cached(port_name, arg, &su);
        self.any_struct_formal_markers = true;
        self.note_struct_root(port_name);
        locals.insert(format!("{}.", port_name), Value::zero(1));
        // A positional STRUCT pattern literal actual (`'{a, b}`) can't be read
        // member-by-member (`.a` on a pattern returns x), so bind its evaluated
        // parts positionally to the flat leaves when the shape matches.
        let leaf_count = leaves
            .iter()
            .filter(|(_, ce, _, _)| {
                matches!(
                    ce.kind,
                    ExprKind::MemberAccess(_) | ExprKind::Index { .. }
                )
            })
            .count();
        // §10.9.2: a pattern actual of a struct with dynamic members is
        // assigned to a staging struct, which then binds like a struct
        // variable actual: leaf values cannot carry a dynamic member.
        let dyn_members =
            self.struct_colls_possible() && !self.struct_coll_members(&su).is_empty();
        let stage_members = xezim_core::vhdl::enabled() || dyn_members;
        let mut pattern_tmp = if dyn_members && matches!(dir, PortDirection::Input) {
            self.stage_struct_pattern_arg(port_name, &su, arg)
        } else {
            None
        };
        let widths: Vec<_> = leaves.iter().map(|l| l.2).collect();
        let pattern_vals = if pattern_tmp.is_some() {
            None
        } else {
            self.eval_flat_struct_pattern(&su, arg, leaf_count, &widths)
                .or_else(|| {
                    let keys: Vec<_> = leaves.iter().map(|l| (l.0.clone(), l.2, l.3)).collect();
                    self.struct_pattern_leaf_values(port_name, &su, arg, &keys)
                })
        };
        // Any other pattern actual the leaf values do not take.
        if stage_members && pattern_tmp.is_none() && pattern_vals.is_none() && matches!(dir, PortDirection::Input) {
            pattern_tmp = self.stage_struct_pattern_arg(port_name, &su, arg);
        }
        let call_vals = if copies_in && pattern_vals.is_none() && pattern_tmp.is_none() {
            self.call_struct_leaf_values(port_name, &su, arg)
        } else {
            None
        };
        // §13.5/§7.2.1: the formal's DYNAMIC members are collections of its
        // own (`v.q`): fresh per call, copied in from the actual's members
        // for input/inout/ref, and copied back on return for
        // output/inout/ref (queue / dynamic kinds, through the call's
        // queue writebacks).
        // An actual that IS the same-named variable (a formal handed on to a
        // callee whose formal has its name) shares the storage for
        // output/inout/ref and keeps its contents for an input.
        // §13.4.1: an actual that is a CALL returning the struct hands its
        // dynamic members over through the return staging
        // (`stage_ret_struct_colls`), as `dst = f()` receives them.
        // The formal's member is named like a caller variable's (`x.q`), so
        // the actual's contents are staged and installed only once every
        // actual is evaluated (`install_struct_formal_colls`): installing
        // here would clobber a caller variable a later actual still reads.
        if self.struct_colls_possible() {
            let caller_base = pattern_tmp.clone().or_else(|| self.struct_arg_storage(arg));
            let ret_staged = if stage_members && caller_base.is_none() && call_vals.is_some() {
                self.pending_ret_struct.take()
            } else {
                None
            };
            let source = StructArgSource { caller_base, ret_staged, stage_members };
            self.bind_struct_formal_colls(port_name, &su, copies_in, copies_out, source);
        }
        // §6.8, §6.11.3, §13.5 (#1821): a pure `output` unpacked-struct formal
        // starts each leaf at its member type's default (0 for 2-state, x for
        // 4-state, declared signedness) rather than unsigned x.
        let mut output_seeds: HashMap<String, Value> = if !copies_in {
            let mut raw = Vec::new();
            self.unpacked_struct_leaf_defaults(port_name, &su, 0, &mut raw);
            raw.into_iter().map(|(k, v, _)| (k, v)).collect()
        } else {
            HashMap::default()
        };
        let mut leaf_pos = 0usize;
        let mut backs = Vec::new();
        for (key, caller_expr, w, is_real) in leaves.iter() {
            let (key, w, is_real) = (key.clone(), *w, *is_real);
            if copies_in {
                let v = if let Some(pv) = &pattern_vals {
                    pv[leaf_pos].clone()
                } else if let Some(t) = &pattern_tmp {
                    self.get_signal_value_by_name(&format!("{}{}", t, &key[port_name.len()..]))
                        .unwrap_or_else(|| Value::new(w))
                } else if let Some(cv) = &call_vals {
                    cv.get(&key).cloned().unwrap_or_else(|| Value::new(w))
                } else {
                    self.eval_expr(&caller_expr)
                };
                locals.insert(key.clone(), v);
                leaf_pos += 1;
            } else {
                let seed = match output_seeds.remove(&key) {
                    Some(d) if d.is_real == is_real && (is_real || d.width == w || w == 0) => d,
                    _ if is_real => Value::from_f64(0.0),
                    _ => Value::new(w),
                };
                locals.insert(key.clone(), seed);
            }
            if copies_out {
                backs.push((key, caller_expr.clone()));
            }
        }
        Some(backs)
    }

    /// The storage root of the struct actual `arg`: its members, dynamic ones
    /// included, are named below it. An object's struct (`o.s`, `s` in a
    /// method, `o.arr[1]`) is kept in the object.
    fn struct_arg_storage(&mut self, arg: &Expression) -> Option<String> {
        if !self.no_class_objects()
            && self.chain_may_name_struct_prop(arg)
            && Self::cond_expr_is_effect_free(arg, false)
            && self.frame_struct_local(arg).is_none()
        {
            if let Some((root, _)) = self.class_struct_part_storage(arg) {
                return Some(root);
            }
            if Self::receiver_prop_name(arg).is_some_and(|p| self.struct_prop_name_possible(p))
                && let Some((h, prop)) = self.class_prop_receiver(arg)
                && self.class_prop_struct(h, &prop).is_some()
            {
                return Some(format!("{h}#{prop}"));
            }
        }
        self.flat_member_name(arg)
    }

    /// §13.5, §7.2.1: give the struct formal `port_name` its own queue, dynamic
    /// and associative members, filled from `source` when it copies in, and
    /// record the ones to copy back (`pending_struct_coll_wb`).
    fn bind_struct_formal_colls(
        &mut self,
        port_name: &str,
        su: &crate::ast::types::StructUnionType,
        copies_in: bool,
        copies_out: bool,
        source: StructArgSource,
    ) {
        let StructArgSource { caller_base, ret_staged, stage_members } = source;
        let stage_root = format!(
            "__xz_arg_struct__{}.{}",
            self.queue_frame_saves.len(),
            port_name
        );
        for (sfx, kind, dt, sk) in self.struct_coll_members(su) {
            let local = format!("{}.{}", port_name, sfx);
            let caller = caller_base
                .as_ref()
                .map(|b| format!("{}.{}", b, sfx))
                .filter(|c| self.ensure_struct_member_coll(c));
            let same = caller.as_deref() == Some(local.as_str());
            if same || !stage_members {
                if !(same && copies_out) {
                    self.snapshot_queue_local(&local);
                }
                self.register_struct_member_coll_as(&local, kind, &dt, sk);
                if !same || !copies_in {
                    self.clear_coll(&local, kind);
                }
                if same { continue; }
                if let Some(caller) = caller {
                    if copies_in { self.copy_coll(&local, &caller, kind); }
                    if copies_out {
                        self.pending_struct_coll_wb.push((local, caller));
                    }
                }
                continue;
            }
            let source = caller.clone().or_else(|| {
                ret_staged
                    .as_ref()
                    .map(|r| format!("{}.{}", r, sfx))
                    .filter(|r| {
                        self.module.dynamic_arrays.contains(r)
                            || self.module.associative_arrays.contains_key(r)
                    })
            });
            let staged = match source {
                Some(src) if copies_in => {
                    let tmp = format!("{}.{}", stage_root, sfx);
                    self.register_struct_member_coll_as(&tmp, kind, &dt, sk);
                    self.clear_coll(&tmp, kind);
                    self.copy_coll_typed(&tmp, &src, kind, &dt);
                    Some(tmp)
                }
                _ => None,
            };
            self.pending_struct_coll_in
                .push((local.clone(), kind, dt, sk, staged));
            if let Some(caller) = caller
                && copies_out
            {
                self.pending_struct_coll_wb.push((local, caller));
            }
        }
    }

    /// §10.9.2/§13.5.1: assign the assignment-pattern actual `arg` of the
    /// unpacked-struct input formal `port_name` to a fresh staging struct —
    /// leaves at their declared defaults, dynamic members empty — so its
    /// struct-valued items (variables, calls) bring their dynamic members
    /// along. Returns the staging struct's name; `None` for a non-pattern.
    #[cold]
    #[inline(never)]
    pub(super) fn stage_struct_pattern_arg(
        &mut self,
        port_name: &str,
        su: &crate::ast::types::StructUnionType,
        arg: &Expression,
    ) -> Option<String> {
        let ExprKind::AssignmentPattern(items) = &arg.kind else {
            return None;
        };
        if items.is_empty() {
            return None;
        }
        let tmp = format!(
            "__xz_arg_pat_{}_{}",
            self.queue_frame_saves.len(),
            port_name
        );
        self.reset_staged_struct(&tmp, su);
        self.assign_pattern_into_struct(&tmp, su, items);
        Some(tmp)
    }

    /// Give the staging struct `tmp` of type `su` its declared defaults and
    /// empty dynamic members.
    pub(super) fn reset_staged_struct(
        &mut self,
        tmp: &str,
        su: &crate::ast::types::StructUnionType,
    ) {
        let mut leaves = Vec::new();
        self.unpacked_struct_leaf_defaults(tmp, su, 0, &mut leaves);
        for (k, dv, _) in leaves {
            if dv.is_signed {
                self.signed_signals.insert(k.clone());
            } else {
                self.signed_signals.remove(&k);
            }
            self.signals.insert(k, dv);
        }
        for (sfx, kind, dt, sk) in self.struct_coll_members(su) {
            let d = format!("{}.{}", tmp, sfx);
            self.register_struct_member_coll_as(&d, kind, &dt, sk);
            self.clear_coll(&d, kind);
        }
    }

    /// §13.5: install the dynamic members of the struct formals bound since
    /// `base` (see `bind_unpacked_struct_formal`) — each fresh for the call,
    /// holding the staged copy of its actual's member when it copies in. Run
    /// once all of the call's actuals are evaluated; the caller's same-named
    /// storage is snapshotted for restore when the callee returns.
    pub(super) fn install_struct_formal_colls(&mut self, base: usize) {
        if self.pending_struct_coll_in.len() <= base {
            return;
        }
        let pending: Vec<_> = self.pending_struct_coll_in.drain(base..).collect();
        for (local, kind, dt, sk, staged) in pending {
            self.snapshot_queue_local(&local);
            // A shape left there is another subroutine's formal's.
            class_metadata!(self.module.coll_shapes, remove(&local));
            self.register_struct_member_coll_as(&local, kind, &dt, sk);
            self.clear_coll(&local, kind);
            if let Some(tmp) = staged {
                self.copy_coll_typed(&local, &tmp, kind, &dt);
                self.clear_coll(&tmp, kind);
            }
        }
    }

    /// The frame key for a struct-member reference of ANY depth — `s.a`,
    /// `s.inner.x`, `s.arr[2]`, `s.arr[2].x` — or `None` when the innermost
    /// frame does not own that leaf. Keyed on the flattened name, because a
    /// nested or indexed member is not a single `base.member` pair: matching
    /// only that shape left every deeper leaf reading module scope.
    pub(super) fn frame_leaf_key_of(&mut self, e: &Expression) -> Option<String> {
        // Sticky gate: `<base>.` markers are created in exactly two places —
        // `bind_unpacked_struct_formal` and `unpacked_struct_leaf_keys` (the
        // struct-return path) — and both set this flag. A design that never
        // touches unpacked-struct formals/returns (all of UVM) skips the
        // root walk and marker-string allocation on every member/index eval.
        if !self.any_struct_formal_markers {
            return None;
        }
        if !matches!(
            e.kind,
            ExprKind::MemberAccess(_) | ExprKind::Index { .. }
        ) {
            return None;
        }
        // Cheap gate before the (index-evaluating) flatten: the frame records a
        // `<base>.` marker for each unpacked-struct variable it owns, so an
        // expression rooted anywhere else costs one hash lookup.
        let root = Self::expr_root_ident(e)?;
        // `"<root>."` marker probe without allocating: reuse one buffer.
        let mut marker = std::mem::take(&mut self.marker_key_scratch);
        marker.clear();
        marker.push_str(root);
        marker.push('.');
        let has = self
            .local_stack
            .last()
            .is_some_and(|l| l.contains_key(marker.as_str()));
        self.marker_key_scratch = marker;
        if !has {
            return None;
        }
        let flat = self.flat_member_name(e)?;
        self.local_stack
            .last()
            .is_some_and(|l| l.contains_key(&flat))
            .then_some(flat)
    }

    /// §7.2, §7.6: the elements, in declared left-to-right order, of a
    /// one-dimensional fixed-size array MEMBER of an unpacked struct the
    /// innermost frame owns (`i.sd` of a struct formal `i`): each element is
    /// a frame leaf `i.sd[k]`. `None` unless `e` names such a member.
    pub(super) fn frame_struct_member_elems(&mut self, e: &Expression) -> Option<Vec<Value>> {
        if !self.any_struct_formal_markers {
            return None;
        }
        let root = match &e.kind {
            ExprKind::Ident(h) if h.path.len() >= 2 => h.path[0].name.name.as_str(),
            ExprKind::MemberAccess(_) => Self::expr_root_ident(e)?,
            _ => return None,
        };
        let marker = format!("{root}.");
        let frame = self.local_stack.last()?;
        if !frame.contains_key(&marker) {
            return None;
        }
        let flat = self.flat_member_name(e)?;
        let frame = self.local_stack.last()?;
        if frame.contains_key(&flat) {
            return None; // a scalar leaf, not an array member
        }
        let pre = format!("{flat}[");
        let mut idx: Vec<i64> = frame
            .keys()
            .filter_map(|k| k.strip_prefix(&pre)?.strip_suffix(']')?.parse::<i64>().ok())
            .collect();
        if idx.is_empty() {
            return None;
        }
        // The leaves are keyed by element position, left bound first.
        idx.sort_unstable();
        let frame = self.local_stack.last()?;
        idx.iter()
            .map(|i| frame.get(&format!("{flat}[{i}]")).cloned())
            .collect()
    }

    /// IEEE 1800-2017 §7.2/§7.4.2: the stored leaf that `base[index]` names
    /// when `base` is itself an element select below a struct member —
    /// `s.mm[i][j]`, `arr[k].mm[i][j]`, `s.inner.m3[i][j][k]`. Every element
    /// of a member with two or more unpacked dimensions is its own leaf,
    /// keyed by the full index list. The generic element arms key off the
    /// `arrays_2d`/`arrays_nd` shape of a plain identifier, which a
    /// member reached through an index (`arr[k].mm`), a synthesized
    /// member-access chain (a formal's caller expression, a member-wise
    /// copy) or a block-local struct never has; they then read `s.mm[i]` and
    /// bit-selected it. `None` unless such a leaf exists, so every other
    /// select keeps its existing path.
    pub(super) fn struct_member_elem_leaf(
        &mut self,
        base: &Expression,
        index: &Expression,
    ) -> Option<String> {
        if !matches!(base.kind, ExprKind::Index { .. })
            || !self.multidim_members_possible()
            || !Self::cond_expr_is_effect_free(index, false)
        {
            return None;
        }
        // §7.2, §7.4.2 (#1801): 2-D+ unpacked array member of a struct in a
        // class property's queue, dynamic array, or associative array.
        if !self.module.classes.is_empty()
            && let Some(leaf) = self.class_elem_member_leaf(base, index)
            && (self.signal_name_to_id.contains_key(leaf.as_str()) || self.sig_contains_key(&leaf))
        {
            return Some(leaf);
        }
        let mut cur = base;
        while let ExprKind::Index { expr, index } = &cur.kind {
            if !Self::cond_expr_is_effect_free(index, false) {
                return None;
            }
            cur = expr;
        }
        let member_path = match &cur.kind {
            ExprKind::MemberAccess(_bx_member_access5) => { true },
            ExprKind::Ident(h) => h.path.len() >= 2,
            _ => false,
        };
        if !member_path
            || !Self::expr_root_first_seg(cur).is_some_and(|r| self.struct_root_possible(r))
        {
            return None;
        }
        let bflat = self.flat_member_name(base)?;
        let iv = self.eval_expr(index);
        if iv.has_xz() {
            return None;
        }
        let leaf = Self::name_with_index(&bflat, iv.to_i64()?);
        let exists = |sim: &Self, n: &str| {
            sim.signal_name_to_id.contains_key(n) || sim.sig_contains_key(n)
        };
        if exists(self, &leaf) {
            return Some(leaf);
        }
        // Inside an inlined instance the leaf carries the instance prefix.
        self.hint_scoped(&leaf).filter(|s| exists(self, s))
    }

    /// The leading identifier of a member/index chain (`s` in `s.arr[2].x`).
    pub(super) fn expr_root_ident(e: &Expression) -> Option<&str> {
        match &e.kind {
            ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
                Some(h.path[0].name.name.as_str())
            }
            ExprKind::MemberAccess(bx_member_access6) => {let expr = &bx_member_access6.expr;
                Self::expr_root_ident(expr)
             },
            ExprKind::Index { expr, .. } => {
                Self::expr_root_ident(expr)
             }
            _ => None,
        }
    }

    /// If `arg` is a positional STRUCT ASSIGNMENT-PATTERN literal
    /// (`'{a, b, c}`) with exactly the given number of flat members, evaluate
    /// its parts in declaration order. `member-access` on a literal base
    /// (`('{a,b}).x`) does not evaluate in this simulator, so binding a struct
    /// formal from a literal via `arg.<member>` reads x — this lets the struct
    /// bind paths consume a literal directly. Returns `None` when `arg` is not
    /// a simple ordered pattern (caller falls back to member-access eval).
    pub(super) fn eval_flat_struct_pattern(
        &mut self,
        su: &crate::ast::types::StructUnionType,
        arg: &Expression,
        n: usize,
        widths: &[u32],
    ) -> Option<Vec<Value>> {
        let ExprKind::AssignmentPattern(parts) = &self.unpacked_pattern(arg).kind else {
            return None;
        };
        // §10.9.2: even a one-member replication needs member type
        // context. Let the shared structure binder remove its inner braces.
        if parts.len() != n || self.struct_replication_items(su, parts, n).is_some() {
            return None;
        }
        let mut out = Vec::with_capacity(n);
        for (pos, p) in parts.iter().enumerate() {
            // Positional only; keyed (`'{"name": v}`) and `default:` forms are
            // not positionally ordinal.
            if let crate::ast::expr::AssignmentPatternItem::Ordered(e) = p {
                // §10.8: a formal member supplies expression width before
                // evaluation, including carry bits in a narrow addition.
                out.push(self.eval_expr_ctx(e, widths.get(pos).copied().unwrap_or(0)));
            } else {
                return None;
            }
        }
        Some(out)
    }

    /// The values a struct ASSIGNMENT-PATTERN actual gives the formal leaves
    /// `keys` (each `<port_name>.<member path>`), for the patterns
    /// `eval_flat_struct_pattern` does not take: `name:` items, `default:`,
    /// and nested member patterns (§10.9.2). The pattern is spread into a
    /// scratch struct exactly as `x = '{...}` would be, then each leaf is read
    /// back. `None` when `arg` is not a pattern.
    pub(super) fn struct_pattern_leaf_values(
        &mut self,
        port_name: &str,
        su: &crate::ast::types::StructUnionType,
        arg: &Expression,
        keys: &[(String, u32, bool)],
    ) -> Option<Vec<Value>> {
        let ExprKind::AssignmentPattern(items) = &self.unpacked_pattern(arg).kind else {
            return None;
        };
        if items.is_empty() {
            return None;
        }
        let id = match self.pattern_scratch_free.pop() {
            Some(id) => id,
            None => {
                self.pattern_scratch_seq += 1;
                self.pattern_scratch_seq
            }
        };
        let scratch = format!("\u{2}pat_arg_{id}");
        self.assign_pattern_into_struct(&scratch, su, items);
        let vals = keys
            .iter()
            .map(|(key, w, real)| {
                let leaf = format!("{}{}", scratch, &key[port_name.len()..]);
                let v = self.get_signal_value_by_name(&leaf);
                // The returned clone owns the bound value; recycled scratch
                // storage must not keep class handles alive after the call.
                self.sig_remove(&leaf);
                match v.unwrap_or_else(|| Value::new(*w)) {
                    v if v.is_real && !real => Self::real_to_int(v.to_f64(), *w),
                    v => v,
                }
            })
            .collect();
        self.pattern_scratch_free.push(id);
        Some(vals)
    }

    pub(super) fn bind_unpacked_struct_arg(
        &mut self,
        port_name: &str,
        dt: &DataType,
        dir: PortDirection,
        arg: &Expression,
        locals: &mut HashMap<String, Value>,
        handle: Option<usize>,
    ) -> Option<Vec<(String, Expression)>> {
        // Returns the per-member bindings — each `(local_key, caller_lvalue)` —
        // so an `output`/`inout`/`ref` formal can be written back member-wise
        // (the whole-value `output_bindings` path can't see per-member locals
        // `o.a`, `o.b`). `None` ⇒ not a member-wise struct formal.
        let su = self.method_struct_formal_type(dt, handle)?;
        // §11.4.11, §13.5: a conditional actual, as in
        // `bind_unpacked_struct_formal`.
        let selected;
        let arg = match matches!(Self::unparen(arg).kind, ExprKind::Conditional { .. })
            .then(|| self.selected_aggregate_formal_rhs(&DataType::Struct(su.clone()), &[], arg))
            .flatten()
        {
            Some(e) => {
                selected = e;
                &selected
            }
            None => arg,
        };
        let mut entries = Vec::new();
        // §7.2.1, §10.9.2: a pattern actual with dynamic members is assigned
        // to a staging struct and bound from there, as in
        // `bind_unpacked_struct_formal`.
        let dyn_members =
            self.struct_colls_possible() && !self.struct_coll_members(&su).is_empty();
        let pattern_tmp = (dyn_members && dir == PortDirection::Input)
            .then(|| self.stage_struct_pattern_arg(port_name, &su, arg))
            .flatten();
        let staged_vals = pattern_tmp.as_ref().map(|tmp| {
            self.unpacked_struct_leaf_keys(port_name, &su)
                .into_iter()
                .map(|(key, w, _)| {
                    let v = self
                        .get_signal_value_by_name(&format!("{tmp}{}", &key[port_name.len()..]))
                        .unwrap_or_else(|| Value::new(w));
                    (key, v)
                })
                .collect::<HashMap<String, Value>>()
        });
        // A positional STRUCT pattern literal argument (`'{a, b}`) can't be
        // read member-by-member (`.a` on a pattern returns x), so bind its
        // evaluated parts positionally when the shape matches the flat members.
        let flat_names: Vec<String> = su
            .members
            .iter()
            .flat_map(|m| m.declarators.iter().map(|md| md.name.name.clone()))
            .collect();
        // §7.2/§13.5.2: a member with fixed unpacked dimensions, or one that
        // is itself an unpacked struct, has no storage of its own — only its
        // leaves do. Binding it as ONE value left `a.arr[i]` and
        // `a.inner.x` unbound in the method body, so bind every leaf, as a
        // module-scope subroutine's formal does. A struct of plain members
        // keeps the per-member binding below.
        let nested_leaves = su.members.iter().any(|m| {
            self.unpacked_struct_of(&m.data_type).is_some()
                || m.declarators
                    .iter()
                    .any(|md| {
                        self.member_dim_indices(&self.member_dims(&m.data_type, &md.dimensions))
                            .is_some()
                    })
        });
        if nested_leaves {
            let mut leaves = Vec::new();
            self.unpacked_struct_leaves(port_name, arg, &su, 0, &mut leaves);
            if dyn_members {
                let colls: HashSet<String> = self
                    .struct_coll_suffixes(&su)
                    .into_iter()
                    .map(|sfx| format!("{port_name}.{sfx}"))
                    .collect();
                leaves.retain(|leaf| !colls.contains(&leaf.0));
            }
            // The `<port>.` marker routes indexed / nested member references
            // to the frame (see `frame_leaf_key_of`).
            self.any_struct_formal_markers = true;
            self.note_struct_root(port_name);
            locals.insert(format!("{}.", port_name), Value::zero(1));
            let widths: Vec<_> = leaves.iter().map(|l| l.2).collect();
            let pattern_vals = if staged_vals.is_some() {
                None
            } else {
                self.eval_flat_struct_pattern(&su, arg, leaves.len(), &widths)
                    .or_else(|| {
                        let keys: Vec<_> =
                            leaves.iter().map(|l| (l.0.clone(), l.2, l.3)).collect();
                        self.struct_pattern_leaf_values(port_name, &su, arg, &keys)
                    })
            };
            let call_vals = if pattern_vals.is_none() {
                staged_vals.or_else(|| self.call_struct_leaf_values(port_name, &su, arg))
            } else {
                None
            };
            if dyn_members {
                self.bind_method_struct_colls(port_name, &su, dir, arg, pattern_tmp, call_vals.is_some());
            }
            for (pos, (key, caller_expr, w, _)) in leaves.into_iter().enumerate() {
                let v = match (&pattern_vals, &call_vals) {
                    (Some(pv), _) => pv[pos].clone(),
                    (None, Some(cv)) => cv.get(&key).cloned().unwrap_or_else(|| Value::new(w)),
                    (None, None) => self.eval_expr(&caller_expr),
                };
                locals.insert(key.clone(), v);
                // A top-level member writes back through the same lvalue
                // form as the per-member binding below.
                let top = key
                    .strip_prefix(port_name)
                    .and_then(|k| k.strip_prefix('.'))
                    .filter(|k| flat_names.iter().any(|n| n == k));
                let lv = match top {
                    Some(m) => Self::struct_member_lvalue(arg, m),
                    None => caller_expr,
                };
                entries.push((key, lv));
            }
            return Some(entries);
        }
        let widths: Vec<_> = su
            .members
            .iter()
            .flat_map(|m| {
                let width = super::elaborate::resolve_type_width(
                    &m.data_type,
                    Some(&self.module.parameters),
                    Some(&self.module.typedefs),
                );
                m.declarators.iter().map(move |_| width)
            })
            .collect();
        let pattern_vals = if staged_vals.is_some() {
            None
        } else {
            self.eval_flat_struct_pattern(&su, arg, flat_names.len(), &widths)
            .or_else(|| {
                let mut keys = Vec::new();
                for m in &su.members {
                    let w = super::elaborate::resolve_type_width(
                        &m.data_type,
                        Some(&self.module.parameters),
                        Some(&self.module.typedefs),
                    );
                    let r = self.dt_is_real(&m.data_type);
                    for md in &m.declarators {
                        keys.push((format!("{}.{}", port_name, md.name.name), w, r));
                    }
                }
                self.struct_pattern_leaf_values(port_name, &su, arg, &keys)
            })
        };
        let call_vals = if pattern_vals.is_none() {
            staged_vals.or_else(|| self.call_struct_leaf_values(port_name, &su, arg))
        } else {
            None
        };
        if dyn_members {
            self.bind_method_struct_colls(port_name, &su, dir, arg, pattern_tmp, call_vals.is_some());
        }
        // §23.9: the `<port>.` marker tells name resolution that the frame
        // owns this struct, so the formal hides a same-named struct property
        // of the object (`class_prop_receiver`). Without it `s.n` in a method
        // with a formal `s` read and wrote the property `this.s`.
        self.any_struct_formal_markers = true;
        self.note_struct_root(port_name);
        locals.insert(format!("{}.", port_name), Value::zero(1));
        let mut member_pos = 0usize;
        for m in &su.members {
            for md in &m.declarators {
                let fname = &md.name.name;
                // A dynamic member is a collection of the formal's own, not
                // a value in the frame.
                if dyn_members
                    && Self::coll_kind_of(&self.member_dims(&m.data_type, &md.dimensions)).is_some()
                {
                    member_pos += 1;
                    continue;
                }
                let local_key = format!("{}.{}", port_name, fname);
                let v = if let Some(pv) = &pattern_vals {
                    pv[member_pos].clone()
                } else if let Some(v) = call_vals.as_ref().and_then(|cv| cv.get(&local_key)) {
                    v.clone()
                } else {
                    let member_expr = Expression::new(
                        ExprKind::MemberAccess(Box::new(MemberAccessData {
                            expr: Box::new(arg.clone()),
                            member: crate::ast::Identifier {
                                name: fname.clone(),
                                span: arg.span,
                            },
                            scoped: false,
                        })),
                        arg.span,
                    );
                    self.eval_expr(&member_expr)
                };
                member_pos += 1;
                locals.insert(local_key.clone(), v);
                // Write-back lvalue: for a plain-identifier actual emit the
                // hierarchical `Ident([s, a])` form (how source `s.a` parses)
                // so assign_value's Ident arm handles it whether the member
                // lives in the compact signal table or the runtime map; the
                // `MemberAccess` form misses the runtime-map case. Other
                // actuals (class-property `obj.prop`) wrap in `MemberAccess`,
                // which the aggregate-property path resolves.
                entries.push((local_key, Self::struct_member_lvalue(arg, fname)));
            }
        }
        Some(entries)
    }

    /// `bind_struct_formal_colls` for a class-method formal.
    fn bind_method_struct_colls(
        &mut self,
        port_name: &str,
        su: &crate::ast::types::StructUnionType,
        dir: PortDirection,
        arg: &Expression,
        pattern_tmp: Option<String>,
        from_call: bool,
    ) {
        let is_call = from_call && pattern_tmp.is_none();
        let ret_staged = if is_call { self.pending_ret_struct.take() } else { None };
        let caller_base = match pattern_tmp {
            Some(tmp) => Some(tmp),
            None if is_call => None,
            None => self.struct_arg_storage(arg),
        };
        let copies_in = dir != PortDirection::Output;
        let copies_out = dir != PortDirection::Input;
        let source = StructArgSource { caller_base, ret_staged, stage_members: true };
        self.bind_struct_formal_colls(port_name, su, copies_in, copies_out, source);
    }

    /// §7.2, §13.5.2: the unpacked struct a class-method formal of type `dt`
    /// binds member-wise (`bind_unpacked_struct_arg`), with a type-parameter
    /// formal resolved to its concrete bound type, or None when the formal
    /// is not such a struct. The method compiler reads the same answer to
    /// lay out the formal's leaves.
    pub(super) fn method_struct_formal_type(
        &self,
        dt: &DataType,
        handle: Option<usize>,
    ) -> Option<crate::ast::types::StructUnionType> {
        // Decide by borrow first: most formals are integral or class
        // handles, and cloning the declared type to learn that was a
        // per-formal, per-call copy.
        match Self::resolve_type_ref_borrowed(dt, &self.module.typedef_types) {
            DataType::Struct(su) if Self::spreads_member_wise(su) => {}
            DataType::TypeReference { .. } => {}
            _ => return None,
        }
        // §6.18, §7.4: a typedef of an array of structs is no struct.
        if !self.member_dims(dt, &[]).is_empty()
            || matches!((dt, handle), (DataType::TypeReference { name, .. }, Some(h))
                if self
                    .class_chain_typedef_dims(h, &name.name.name)
                    .is_some_and(|d| !d.is_empty()))
        {
            return None;
        }
        let dt_resolved = Self::resolve_type_ref(dt, &self.module.typedef_types);
        let dt_resolved = match dt_resolved {
            DataType::TypeReference { name, .. } => {
                let tn = &name.name.name;
                // A TYPE-PARAMETER formal (`class C #(type T); new(T f)`, or a
                // method `function int rd(T f)`) names the parameter, not a
                // typedef. Resolve it to the concrete bound type, preferring
                // the CALLEE instance's own `type_bindings` (authoritative for
                // regular method calls, where no class specialization is on
                // `current_spec`) and falling back to `current_spec` (set for
                // a constructor call). Without this the struct actual is never
                // bound member-wise and the body reads every member as x.
                let concrete = self
                    .heap
                    .get(handle.unwrap_or(0))
                    .and_then(|o| o.as_ref())
                    .and_then(|i| i.type_bindings().get(tn).cloned())
                    .or_else(|| self.resolve_type_param_with(tn, &self.current_spec))
                    .unwrap_or_else(|| tn.clone());
                if self
                    .module
                    .typedef_unpacked_dims
                    .get(concrete.as_str())
                    .is_some_and(|d| !d.is_empty())
                {
                    return None;
                }
                self.module
                    .typedef_types
                    .get(concrete.as_str())
                    .cloned()
                    .unwrap_or_else(|| DataType::TypeReference {
                        name: name.clone(),
                        dimensions: vec![],
                        type_args: vec![],
                        span: name.span,
                    })
            }
            other => other,
        };
        let DataType::Struct(su) = dt_resolved else {
            return None;
        };
        if !Self::spreads_member_wise(&su) {
            return None;
        }
        Some(su)
    }

    /// Build a member-access lvalue for the write-back of a struct formal.
    /// See `bind_unpacked_struct_arg` for why the `Ident` form is preferred.
    /// `<base>[i]` as an expression, for driving per-element decomposition.
    pub(super) fn index_expr(base: &Expression, i: i64) -> Expression {
        Expression::new(
            ExprKind::Index {
                expr: Box::new(base.clone()),
                index: Box::new(Expression::new(
                    ExprKind::Number(Box::new(NumberLiteral::Integer {
                        size: (i < 0).then_some(64),
                        signed: true,
                        base: if i < 0 {
                            NumberBase::Hex
                        } else {
                            NumberBase::Decimal
                        },
                        value: if i < 0 {
                            format!("{:016x}", i as u64)
                        } else {
                            i.to_string()
                        },
                        cached_val: crate::ast::cache::LiteralCache::new(None),
                    })),
                    base.span,
                )),
            },
            base.span,
        )
    }

    pub(super) fn struct_member_lvalue(base: &Expression, member: &str) -> Expression {
        if let ExprKind::Ident(hier) = &base.kind {
            let mut path = hier.path.clone();
            path.push(crate::ast::expr::HierPathSegment {
                name: crate::ast::Identifier {
                    name: member.to_string(),
                    span: base.span,
                },
                selects: Vec::new(),
                scoped: false,
            });
            return Expression::new(
                ExprKind::Ident(Box::new(crate::ast::expr::HierarchicalIdentifier {
                    root: hier.root.clone(),
                    module_scoped: hier.module_scoped,
                    path,
                    span: base.span,
                    cached_signal_id: crate::ast::cache::SignalCache::new(None),
                    cached_resolved_name: crate::ast::cache::NameCache::new(),
                    bound: crate::ast::binding::Bound::UNSET,
                })),
                base.span,
            );
        }
        Expression::new(
            ExprKind::MemberAccess(Box::new(MemberAccessData {
                expr: Box::new(base.clone()),
                member: crate::ast::Identifier {
                    name: member.to_string(),
                    span: base.span,
                },
                scoped: false,
            })),
            base.span,
        )
    }

    /// §13.5.2: resolve the ACTUAL of an unpacked-array formal (associative,
    /// fixed-size or multi-dimensional) to its storage key, whatever the
    /// spelling: a bare name (a caller-local, or an implicit-`this` class
    /// member under its per-process/per-instance key), an explicit member
    /// access (`c.member` / `this.member`), or a member chain (`a.b.member`).
    /// `queue_actual_storage` covers queues; the fixed-array and assoc
    /// binders share this one, so an `output`/`inout`/`ref` formal whose
    /// actual is a CLASS PROPERTY writes back to the property, not to a stray
    /// bare-named signal (`fill(prop)`).
    ///
    /// §23.6 / §26.3: a hierarchical instance or interface path (`u.A`,
    /// `m.s.A`, `i.IA`) or a package-qualified array (`pk::PA`) is not a
    /// class property: it keeps the plain hierarchical name, as before.
    pub(super) fn array_actual_storage(&mut self, arg: &Expression) -> Option<String> {
        use crate::ast::expr::ExprKind;
        let arg = Self::unparen(arg);
        // §8.14: a hidden member of the reference's declared class
        // (`base_h.p`).
        let seen = self.shadowed_coll_rewrite(arg);
        let arg = seen.as_ref().unwrap_or(arg);
        if matches!(arg.kind, ExprKind::MemberAccess(_) | ExprKind::Ident(_))
            && let Some(rebased) = self.vif_aggregate_canon(arg)
        {
            if let Some(name) = self.array_actual_storage(&rebased) {
                return Some(name);
            }
        }
        if matches!(arg.kind, ExprKind::Call(_)) {
            return self.collection_call_actual(arg);
        }
        if let Some(key) = self.class_scoped_array_store(arg) {
            return Some(key);
        }
        let ExprKind::Ident(h) = &arg.kind else {
            // An explicit member access `c.member` / `this.member` naming an
            // unpacked-array property: evaluate the receiver to its object
            // handle and resolve `<handle>#member`.
            let ExprKind::MemberAccess(bx_member_access7) = &arg.kind else {
                return None;
            };let (expr, member) = (&bx_member_access7.expr, &bx_member_access7.member);
            // Actuals are evaluated in the caller, including selected
            // handles in local/formal collections (`q[i].data`).
            let handle = self.eval_live_object_receiver(expr)?;
            let cname = self.handle_collection_name(handle, &member.name)?;
            return self.is_unpacked_array_storage(&cname).then_some(cname);
        };
        let cname = if h.path.len() == 1 {
            // A bare name: a caller-local collection (under its per-process
            // rename), or an implicit-`this` unpacked-array property stored at
            // `<handle>#member` (an assoc / fixed-array formal actual
            // `fill(A)` inside the method).
            let n = self.resolve_hier_name(h);
            if let Some(r) = self.dyn_name_lookup(&n) {
                Some(r.to_string())
            } else {
                self.instance_assoc_member(&n)
                    .or_else(|| Some(n.into_owned()))
            }
        } else if h.path.iter().all(|s| s.selects.is_empty()) {
            // A flattened member chain `a.b.member` naming an unpacked-array
            // property. HEAD is the base object; middle segments are
            // handle-valued properties; the LAST names the collection, stored
            // per instance at `<handle>#member`. A head that is no class
            // handle is a hierarchical path, resolved below.
            self.chain_collection_storage(h)
        } else {
            None
        };
        if let Some(c) = cname.filter(|c| self.is_unpacked_array_storage(c)) {
            return Some(c);
        }
        Some(self.resolve_hier_name(h).into_owned())
    }

    /// §8.9, §8.23, §8.25: the store of the array that `Cls::s`, `Cls#(..)::s`
    /// or a typedef scope names without an object; `None` for any other
    /// expression.
    pub(super) fn class_scoped_array_store(&mut self, arg: &Expression) -> Option<String> {
        let key = match &arg.kind {
            ExprKind::MemberAccess(ma)
                if matches!(ma.expr.kind, ExprKind::Specialization(_)) =>
            {
                self.expr_assoc_name(arg)
            }
            _ => self.class_scoped_elem_store(arg),
        };
        key.filter(|k| self.is_unpacked_array_storage(k))
    }

    /// `<handle>#member` storage of a select-free member chain `a.b.member`
    /// whose head is a class handle; `None` otherwise.
    pub(super) fn chain_collection_storage(
        &mut self,
        h: &crate::ast::expr::HierarchicalIdentifier,
    ) -> Option<String> {
        let head = &h.path[0].name.name;
        let leaf = &h.path.last()?.name.name;
        let mut handle = self.eval_ident_handle(head)?;
        for seg in h.path.iter().take(h.path.len() - 1).skip(1) {
            handle = self.member_handle(handle, &seg.name.name)?;
        }
        self.handle_collection_name(handle, leaf)
    }

    /// `name` is registered as unpacked-array storage (fixed, dynamic,
    /// associative or multi-dimensional).
    pub(super) fn is_unpacked_array_storage(&self, name: &str) -> bool {
        self.has_array_entry(name)
            || self.has_dynamic_array(name)
            || self.has_assoc_entry(name)
            || self.has_array_2d_or_nd(name)
    }

    /// Bind an ASSOCIATIVE-array formal. Returns `(storage, caller, prior)`:
    /// the key the body's accesses resolve to, the caller's array, and the
    /// storage key's registration before the call. `storage == caller` marks
    /// an alias (nothing to copy back or purge).
    ///
    /// IEEE 1800-2023 §13.5.1: an `input`/`output`/`inout` formal is a COPY
    /// under a per-call key (see `formal_dyn_key`), so the body's writes stay
    /// local even when the actual has the formal's own name; `output` starts
    /// empty. §13.5.2: a `ref` formal ALIASES the actual's storage, so
    /// concurrent callers' writes all land in it.
    pub(super) fn bind_assoc_param(
        &mut self,
        port: &crate::ast::decl::FunctionPort,
        arg: &Expression,
    ) -> Option<(String, String, Option<bool>)> {
        if !self.port_is_assoc_array(port) {
            return None;
        }
        let arg = self.unpacked_pattern(arg);
        // §13.5.3 / §10.9.1: an assignment-pattern actual (a formal's default,
        // `int m[string] = '{default: 0}`) has no storage to copy from: the
        // formal starts as a fresh array holding the pattern's keyed items,
        // with its `default:` recorded for absent keys.
        if matches!(
            arg.kind,
            ExprKind::AssignmentPattern(_) | ExprKind::Concatenation(_)
        ) {
            let param = port.name.name.clone();
            let key = self.formal_dyn_key(&param, &port.data_type);
            let is_string_key = port.dimensions.iter().any(|d| match d {
                crate::ast::types::UnpackedDimension::Associative {
                    data_type: Some(kt),
                    ..
                } => matches!(
                    super::elaborate::resolve_typedef_chain(kt, &self.module.typedef_types),
                    DataType::Simple {
                        kind: crate::ast::types::SimpleType::String,
                        ..
                    }
                ),
                _ => false,
            });
            class_metadata!(
                self.module.associative_arrays,
                insert(key.clone(), is_string_key)
            );
            let w = resolve_type_width(
                &port.data_type,
                Some(&self.module.parameters),
                Some(&self.module.typedefs),
            );
            if w > 0 {
                self.widths.insert(key.clone(), w);
            }
            self.register_formal_shape(&key, &port.dimensions);
            if matches!(arg.kind, ExprKind::AssignmentPattern(_)) {
                self.assign_whole_coll(&key, Some(&port.data_type), arg);
            }
            return Some((key, String::new(), None));
        }
        // §7.4.5, §7.9.9, §13.5: a selected row such as `q[i]` or
        // `m[k]` can be the associative actual, rather than its parent.
        let caller = match self.assoc_value_operand(arg) {
            Some(row) => row,
            None => self.array_actual_storage(arg)?,
        };
        let param = port.name.name.clone();
        if matches!(port.direction, PortDirection::Ref) {
            self.map_formal_dyn(&param, &caller);
            let prior = self.module.associative_arrays.get(&caller).copied();
            return Some((caller.clone(), caller, prior));
        }
        let key = self.formal_dyn_key(&param, &port.data_type);
        // §13.5.1: copied associative elements retain their packed fields.
        self.register_packed_leaf_layout(&key, &port.data_type);
        self.register_formal_shape(&key, &port.dimensions);
        let is_string_key = self.is_string_keyed_array(&caller);
        class_metadata!(
            self.module.associative_arrays,
            insert(key.clone(), is_string_key)
        );
        if !matches!(port.direction, PortDirection::Output) {
            // §13.5.1: copy every element in, including `AssocTable` (with
            // evaluated `default:`), nested row tables, and unpacked-struct member leaves.
            self.copy_assoc_entries(&key, &caller);
        }
        if let Some(w) = self.width_get(caller.as_str()) {
            self.widths.insert(key.clone(), w);
        }
        if self.string_signals.contains(caller.as_str()) {
            class_metadata!(self.string_signals, insert(key.clone()));
        }
        Some((key, caller, None))
    }

    /// Drop a formal associative array's entries and registration. Restores
    /// any PRIOR registration an enclosing call had for the same name (see
    /// `bind_assoc_param`'s captured `prior`): a nested call must not leave
    /// the array unregistered after it returns just because its own formal
    /// happens to share the name — the flat `module.associative_arrays` table
    /// is shared across nesting depths.
    pub(super) fn purge_assoc_param(&mut self, param: &str, prior: Option<bool>) {
        self.assoc_clear(param, true);
        match prior {
            // An entry predated THIS call (it belongs to an enclosing frame
            // whose bindings are still live) — put it back.
            Some(is_string_key) => {
                class_metadata!(
                    self.module.associative_arrays,
                    insert(param.to_string(), is_string_key)
                );
            }
            // This call created the registration; no enclosing frame wanted
            // it — drop it.
            None => {
                class_metadata!(self.module.associative_arrays, remove(param));
            }
        }
    }

    /// Stage an OUTPUT associative formal's element data onto a fresh temp
    /// key, so the writeback can run AFTER the caller's shadowed storage is
    /// restored. The formal's own per-call key (`@p#0`) is torn down by
    /// `pop_and_restore_queue_frame`; staging it here (before that restore)
    /// keeps the data alive for `writeback_assoc_param` to copy afterwards.
    /// Returns the temp key.
    pub(super) fn stage_assoc_formal(&mut self, param: &str) -> String {
        let id = self.next_dyn_id;
        self.next_dyn_id += 1;
        let tmp = format!("@wb#{}", id);
        if let Some(table) = self.assoc_table(param).cloned() {
            let mut moved_entries = std::collections::BTreeMap::new();
            for (ak, entry) in table.entries {
                match entry {
                    super::assoc_store::AssocEntry::Scalar(v) => {
                        moved_entries.insert(ak, super::assoc_store::AssocEntry::Scalar(v));
                    }
                    super::assoc_store::AssocEntry::Compound(_) => {
                        let dst_prefix = Self::name_with_key(&tmp, &ak.to_canon_string());
                        moved_entries.insert(
                            ak,
                            super::assoc_store::AssocEntry::Compound(dst_prefix),
                        );
                    }
                }
            }
            class_metadata!(
                self.assoc_tables,
                insert(
                    tmp.clone(),
                    super::assoc_store::AssocTable {
                        entries: moved_entries,
                        evaluated_default: table.evaluated_default,
                        compound_default: table.compound_default,
                    },
                )
            );
        }
        let pre = format!("{}[", param);
        let moved: Vec<(String, Value)> = self.sig_keys_with_elem_prefix(&pre)
            .into_iter()
            .filter_map(|k| {
                let v = self.sig_get(&k)?.clone();
                let nk = format!("{}{}", tmp, &k[param.len()..]);
                Some((nk, v))
            })
            .collect();
        for (k, v) in moved {
            self.sig_insert(k, v);
        }
        tmp
    }

    /// Stage every `output`/`inout`/`ref` associative formal of a returning
    /// call (`(formal, caller actual, is_out)`; an identity binding, formal
    /// named like its actual, has nothing to copy) before
    /// `pop_and_restore_queue_frame` tears the formal's per-call key down.
    /// Returns `(temp key, caller)` pairs for `apply_assoc_writebacks`.
    pub(super) fn stage_assoc_writebacks<'a>(
        &mut self,
        formals: impl Iterator<Item = (&'a str, &'a str, bool)>,
    ) -> Vec<(String, String)> {
        let mut staged = Vec::new();
        for (param, caller, is_out) in formals {
            if is_out && param != caller && !caller.is_empty() {
                staged.push((self.stage_assoc_formal(param), caller.to_string()));
            }
        }
        staged
    }

    /// §13.5.2: after the caller's shadowed storage (and its associative
    /// registration) is restored, copy each staged formal onto the caller's
    /// array and drop the staged keys.
    pub(super) fn apply_assoc_writebacks(&mut self, staged: Vec<(String, String)>) {
        for (tmp, caller) in staged {
            self.writeback_assoc_param(&tmp, &caller);
            self.assoc_clear(&tmp, true);
            class_metadata!(self.assoc_tables, remove(&tmp));
            self.cleanup_dyn_storage(&tmp);
        }
    }

    /// Copy a `ref`/`output`/`inout` associative formal back onto the caller's
    /// array, replacing its contents.
    pub(super) fn writeback_assoc_param(&mut self, param: &str, caller: &str) {
        // When the formal and the caller's actual share a name, the body's
        // writes landed directly in the caller's signal namespace (they
        // alias). There is nothing to copy back, and the clear-then-copy
        // below would delete the caller's data. (§13.5.2 ref aliasing.)
        if param == caller {
            return;
        }
        // §7.8.7: a row actual (`f(m[k])` of `int m[int][int]`) that did not
        // exist is created by the copy back.
        if !self.ensure_row(caller) {
            return;
        }
        self.copy_assoc_entries(caller, param);
    }

    /// §13.5.1: the per-call storage key of a fixed unpacked array formal (see
    /// `formal_dyn_key`). The element type and its packed geometry are
    /// recorded under it as a block local array's declaration does, so an
    /// element write fits, signs and selects like the declared type.
    pub(super) fn array_formal_key(&mut self, port: &crate::ast::decl::FunctionPort) -> String {
        let dt = &port.data_type;
        let key = self.formal_dyn_key(&port.name.name, dt);
        class_metadata!(self.module.var_decl_types, insert(key.clone(), dt.clone()));
        key
    }

    /// Copy a fixed unpacked ARRAY actual into the formal's element signals and
    /// register the formal as an array so `a[i]` resolves inside the body.
    /// Returns `(formal, actual, lo, hi)` so an `output`/`inout`/`ref` formal
    /// can be copied back on return (§13.5.2).
    ///
    /// Only `[lo:hi]` range dimensions were handled, and only for tasks, so the
    /// far commoner `int a[3]` size form silently passed nothing: the body read
    /// X and a `ref` write never reached the caller.
    pub(super) fn bind_array_arg(
        &mut self,
        port: &crate::ast::decl::FunctionPort,
        arg: &Expression,
    ) -> Option<(String, String, i64, i64)> {
        use crate::ast::types::UnpackedDimension as UD;
        let typedef_dims;
        let declared_dims = if port.dimensions.is_empty() {
            typedef_dims = self
                .fn_ret_coll_dims(&port.data_type)
                .or_else(|| self.typedef_fixed_nd_dims(&port.data_type))?;
            &typedef_dims
        } else {
            &port.dimensions
        };
        let dims = super::elaborate::normalize_unpacked_dims(
            declared_dims,
            &self.module.parameters,
            &self.module.typedef_types,
        );
        if matches!(dims.first(), Some(UD::Range { .. } | UD::Expression { .. }))
            && let Some(selected) = self.selected_aggregate_formal_rhs(&port.data_type, &dims, arg)
        {
            return self.bind_array_arg(port, &selected);
        }
        let arg = self.unpacked_pattern(arg);
        // #1108: an array member of an instance-array element; #1311: an
        // array of an interface through a virtual interface (§25.9).
        let folded = match self.inst_array_member_canon(arg) {
            Some(f) => Some(f),
            None => self.vif_aggregate_canon(arg),
        };
        let arg = folded.as_ref().unwrap_or(arg);
        let params = Some(&self.module.parameters);
        let (lo, hi) = match dims.first()? {
            UD::Range { left, right, .. } => {
                let l = super::elaborate::const_eval_i64_with_params(left, params)?;
                let r = super::elaborate::const_eval_i64_with_params(right, params)?;
                (l.min(r), l.max(r))
            }
            UD::Expression { expr, .. } => {
                let n = super::elaborate::const_eval_i64_with_params(expr, params)?;
                if n <= 0 {
                    return None;
                }
                (0, n - 1)
            }
            _ => return None,
        };
        let descending = match dims.first() {
            Some(UD::Range { left, right, .. }) => {
                super::elaborate::const_eval_i64_with_params(left, params)
                    > super::elaborate::const_eval_i64_with_params(right, params)
            }
            _ => false,
        };
        // §10.8 / §10.10: an input actual is an assignment-like context, so a
        // concatenation passed to an unpacked array formal is an unpacked
        // array concatenation. An array operand contributes all of its
        // elements; there is no storage to copy back.
        if let ExprKind::Concatenation(parts) = &Self::unparen(arg).kind {
            if let [_, UD::Unsized(_)] = dims.as_slice()
                && port.direction == PortDirection::Input
            {
                return self.bind_dynamic_rows_input(port, &dims, parts, lo, hi, descending);
            }
            if dims.len() != 1 {
                return None;
            }
            let w = super::elaborate::resolve_type_width(
                &port.data_type,
                Some(&self.module.parameters),
                Some(&self.module.typedefs),
            )
            .max(1);
            let param = self.array_formal_key(port);
            class_metadata!(self.module.arrays, insert(param.clone(), (lo, hi, w)));
            if descending {
                class_metadata!(self.module.descending_arrays, insert(param.clone()));
            }
            if self.assign_struct_concat(&param, parts.iter().collect()) {
                return Some((param, String::new(), lo, hi));
            }
            let expand_rows =
                port.dimensions.is_empty() || !self.concat_element_type_is_array(&port.data_type);
            let vals =
                self.unpacked_concat_operand_values(parts.iter().collect(), expand_rows, None);
            for (j, v) in vals.into_iter().take((hi - lo + 1) as usize).enumerate() {
                let idx = if descending {
                    hi - j as i64
                } else {
                    lo + j as i64
                };
                self.set_signal_value_by_name(&format!("{}[{}]", param, idx), v.resize(w));
            }
            return Some((param, String::new(), lo, hi));
        }
        // §13.5.3 / §10.9.1: an assignment-pattern actual (in practice a
        // formal's default, `byte v[2] = '{8'hA5, 8'h5A}`) has no storage to
        // copy from: register the formal and assign the pattern's items to
        // its elements, the leftmost item to the leftmost index. There is
        // nothing to copy back, so the returned caller is empty.
        if let ExprKind::AssignmentPattern(items) = &arg.kind {
            if dims.len() != 1 {
                return None;
            }
            let dt = &port.data_type;
            let w = super::elaborate::resolve_type_width(
                dt,
                Some(&self.module.parameters),
                Some(&self.module.typedefs),
            )
            .max(1);
            let param = self.array_formal_key(port);
            class_metadata!(self.module.arrays, insert(param.clone(), (lo, hi, w)));
            self.note_formal_direction(&param, descending);
            let indices: Vec<i64> = if descending {
                (lo..=hi).rev().collect()
            } else {
                (lo..=hi).collect()
            };
            let elems: Vec<Option<Expression>> = self
                .pattern_elems_for_type(items, &indices, dt)
                .into_iter()
                .map(|o| o.cloned())
                .collect();
            for (idx, item) in indices.into_iter().zip(elems) {
                if let Some(e) = item {
                    self.assign_pattern_or_leaf(&format!("{}[{}]", param, idx), dt, &e);
                }
            }
            return Some((param, String::new(), lo, hi));
        }
        // §18.5.12 / §13.5.2: resolve the actual's storage key across every
        // spelling — a bare name (a caller-local, or an implicit-`this` member
        // under `<handle>#<member>`), or an explicit member access `c.member` /
        // `this.member` / `a.b.member` (handled by `array_actual_storage`;
        // a fixed-array property actual `parity_bytes` previously returned
        // None here, dropping the writeback).
        // §7.4.6, §13.5: a slice actual of a one-dimensional formal is copied
        // in, and back for an `output`, `inout` or `ref` formal, element by
        // element left to right (#867).
        if dims.len() == 1 {
            let desc = match dims.first() {
                Some(UD::Range { left, right, .. }) => {
                    super::elaborate::const_eval_i64_with_params(left, params)
                        > super::elaborate::const_eval_i64_with_params(right, params)
                }
                _ => false,
            };
            if let Some(bound) = self.bind_slice_array_arg(port, arg, lo, hi, desc) {
                return Some(bound);
            }
        }
        // §7.5, §7.8, §7.10, §13.5.1: a fixed-size array reached through an
        // element select — a queue, dynamic-array or associative-array
        // element (`q[0]`), or a fixed-array member of such an element
        // (`ops[i].taken`) — has no whole-array storage name for
        // `array_actual_storage` to return, so the formal was bound to
        // nothing and read as all zeros (and an `inout` wrote the zeros
        // back). Copy its elements in by storage name instead.
        // Only when no whole-array storage resolves: a member actual the
        // whole-array paths own (`p.s`, `S::n`) keeps their pairing by
        // declared position and, for a `ref` formal, their true alias
        // (§13.5.2) — claiming it here copied by index label instead.
        let caller = match self.array_actual_storage(arg) {
            Some(caller) => caller,
            None => return self.bind_selected_array_arg(port, arg, &dims, lo, hi),
        };
        // §13.5.2: a `ref` formal is an ALIAS of the actual's storage: the
        // formal's name maps to the actual's key, so every read and write
        // goes to the caller's array while the call runs and nothing is
        // copied back.
        if matches!(port.direction, PortDirection::Ref)
            && (self.has_array_entry(&*caller) || self.has_array_2d_or_nd(&*caller))
        {
            self.map_formal_dyn(&port.name.name, &caller);
            return Some((caller, String::new(), lo, hi));
        }
        // §13.5.1: a fixed outer dimension with variable-size rows
        // copies each row by declaration position, not as a scalar slot.
        if matches!(dims.as_slice(), [_, UD::Queue { .. } | UD::Unsized(_)])
            && matches!(port.direction, PortDirection::Input)
            && let Some((first, last, reverse)) = self.fixed_array_top_bounds(&caller)
            && last.abs_diff(first) == hi.abs_diff(lo)
        {
            let width = self.array_bounds_opt(&caller)?.2;
            let param = self.array_formal_key(port);
            self.register_formal_shape(&param, &dims);
            self.note_formal_direction(&param, descending);
            class_metadata!(self.module.arrays, insert(param.clone(), (lo, hi, width)));
            for i in lo..=hi {
                let pos = if descending { hi - i } else { i - lo };
                let idx = if reverse { last - pos } else { first + pos };
                let src = Self::name_with_index(&caller, idx);
                let dst = Self::name_with_index(&param, i);
                self.register_dyn_row_like(&dst, &src);
                self.copy_whole_queue(&dst, &src);
            }
            return Some((param, String::new(), lo, hi));
        }
        // §13.5.2 multi-dimensional formal (`int a[R][C]`, `a[X][Y][Z]`): copy
        // every element of the caller's array in under the formal's name and
        // register the same shape, so element, `foreach`, `%p`, `$size` and
        // whole-array uses inside the body see a real array; out/inout/ref
        // copy back through `writeback_array_args`. Only the first dimension
        // was handled before: a 2-D formal read x and never wrote back.
        if dims.len() >= 2 {
            // §13.4.1: a call hands over the elements of such an array in one
            // row, in order (`f(g())`).
            let returned = !self.has_array_2d_or_nd(&*caller);
            if returned && !matches!(Self::unparen(arg).kind, ExprKind::Call(_)) {
                return None;
            }
            let callers = if returned {
                (0..self.get_queue_size(&caller)).map(|i| format!("[{i}]")).collect()
            } else {
                self.nd_formal_suffixes(&caller)?
            };
            let declared = self.declared_fixed_dims(&dims)?;
            let param = self.array_formal_key(port);
            let numeric: Vec<_> = declared
                .iter()
                .map(|&(l, r)| (l.min(r), l.max(r)))
                .collect();
            let suffixes = Self::nd_elem_suffixes(&declared);
            let w = self
                .array_2d_opt(&*caller)
                .map(|s| s.2)
                .or_else(|| self.array_nd_opt(&*caller).map(|s| s.1))
                .or_else(|| self.array_bounds_opt(&*caller).map(|s| s.2))?;
            if numeric.len() == 2 {
                class_metadata!(
                    self.module.arrays_2d,
                    insert(param.clone(), (numeric[0], numeric[1], w))
                );
            } else {
                class_metadata!(self.module.arrays_nd, insert(param.clone(), (numeric, w)));
            }
            class_metadata!(
                self.module.unpacked_decl_dims,
                insert(param.clone(), declared)
            );
            class_metadata!(self.multi_dim_array_names, insert(param.clone()));
            if param != caller {
                let w = match self.module.arrays_2d.get(&param) {
                    Some(&(_, _, w)) => w,
                    None => self.module.arrays_nd.get(&param).map_or(32, |t| t.1),
                };
                let out_default = self.output_formal_elem_default(port, w);
                // §7.2, §13.5.1: an element of an unpacked-struct array is
                // its member leaves, as in the one-dimensional case below.
                let elem_su = self
                    .p_elem_type(&caller)
                    .or_else(|| self.p_elem_type(&param))
                    .and_then(|dt| self.unpacked_struct_of(&dt));
                for (sfx, src) in suffixes.iter().zip(&callers) {
                    if let Some(su) = &elem_su {
                        let d = format!("{}{}", param, sfx);
                        if out_default.is_some() {
                            let mut leaves = Vec::new();
                            self.unpacked_struct_leaf_defaults(&d, su, 0, &mut leaves);
                            for (k, dv, _) in leaves {
                                self.sig_insert(k, dv);
                            }
                        } else {
                            let s = format!("{}{}", caller, src);
                            self.copy_unpacked_struct(&d, &s, &su.clone());
                        }
                        continue;
                    }
                    let v = match &out_default {
                        Some(d) => Some(d.clone()),
                        None => self.get_signal_value_by_name(&format!("{}{}", caller, src)),
                    };
                    if let Some(v) = v {
                        self.sig_insert(format!("{}{}", param, sfx), v);
                    }
                }
            }
            return Some((param, caller.to_string(), lo, hi));
        }
        if !self.has_array_entry(&*caller) {
            return None;
        }
        let param = self.array_formal_key(port);
        // §7.2: an element of an UNPACKED-struct array is a set of member
        // leaves. Copying `a[i]` alone brought nothing across, so a
        // `pkt_t arr[3]` formal read zero from every member.
        let elem_su = self
            .p_elem_type(&caller)
            .or_else(|| self.p_elem_type(&param))
            .and_then(|dt| self.unpacked_struct_of(&dt));
        let w = self.array_bounds_opt(&*caller).map(|t| t.2).unwrap_or(32);
        let formal_len = (hi - lo + 1).max(0) as usize;
        let caller_is_dyn = self.has_dynamic_array(&*caller);
        let caller_range = if caller_is_dyn {
            let dyn_len = self.get_queue_size(&caller) as usize;
            if dyn_len != formal_len {
                self.emit_severity_text(
                    "Error",
                    &format!(
                        "Dynamic array actual '{}' size ({}) does not match fixed array formal '{}' size ({})",
                        caller, dyn_len, port.name.name, formal_len
                    ),
                );
                return None;
            }
            (0i64, (dyn_len as i64) - 1, false)
        } else {
            let (clo, chi, _) = self.array_bounds_opt(&*caller).unwrap_or((0, -1, 32));
            (clo, chi, self.is_descending_array(&*caller))
        };
        let out_default = if param == caller {
            None
        } else {
            self.output_formal_elem_default(port, w)
        };
        let copy_len = if caller_is_dyn {
            formal_len
        } else {
            formal_len.min((caller_range.1 - caller_range.0 + 1).max(0) as usize)
        };
        for pos in 0..copy_len {
            let f_idx = if descending {
                hi - pos as i64
            } else {
                lo + pos as i64
            };
            let c_idx = if caller_range.2 {
                caller_range.1 - pos as i64
            } else {
                caller_range.0 + pos as i64
            };
            if let Some(su) = &elem_su {
                let d = format!("{}[{}]", param, f_idx);
                if out_default.is_some() {
                    let mut leaves = Vec::new();
                    self.unpacked_struct_leaf_defaults(&d, su, 0, &mut leaves);
                    for (k, dv, _) in leaves {
                        self.sig_insert(k, dv);
                    }
                    continue;
                }
                let s = format!("{}[{}]", caller, c_idx);
                self.copy_unpacked_struct(&d, &s, &su.clone());
                continue;
            }
            let v = match &out_default {
                Some(d) => Some(d.clone()),
                None => self.get_signal_value_by_name(&format!("{}[{}]", caller, c_idx)),
            };
            if let Some(v) = v {
                self.sig_insert(format!("{}[{}]", param, f_idx), v);
            }
        }
        class_metadata!(self.module.arrays, insert(param.clone(), (lo, hi, w)));
        // §7.6: a store to a descending formal (`output int o[5:3]`) starts
        // at its left bound, as for any other descending array.
        self.note_formal_direction(&param, descending);
        Some((param, caller.to_string(), lo, hi))
    }

    /// §13.5.1, §7.6: bind a fixed-size unpacked-array formal whose actual
    /// is reached through an element select — `q[0]` of a queue, dynamic or
    /// associative array of fixed-size arrays, `ops[i].taken` (a fixed-array
    /// member of a struct element), `c.q[0]` — by copying the actual's
    /// elements, paired left to right in declared order, into the formal's
    /// element storage. An `output`, `inout` or `ref` formal copies back
    /// through the slice-actual target table, as a slice actual does.
    /// `None` when the actual carries no select (the whole-array paths own
    /// it) or no candidate storage name holds its elements.
    fn bind_selected_array_arg(
        &mut self,
        port: &crate::ast::decl::FunctionPort,
        arg: &Expression,
        dims: &[crate::ast::types::UnpackedDimension],
        lo: i64,
        hi: i64,
    ) -> Option<(String, String, i64, i64)> {
        fn carries_select(e: &Expression) -> bool {
            match &e.kind {
                ExprKind::Ident(h) => h.path.iter().any(|s| !s.selects.is_empty()),
                ExprKind::Index { .. } => true,
                ExprKind::MemberAccess(bx) => carries_select(&bx.expr),
                ExprKind::Paren(inner) => carries_select(inner),
                _ => false,
            }
        }
        let arg = Self::unparen(arg);
        // A struct-member actual (`cur.taken`) can reach here too: in a
        // class method its whole-array storage name does not resolve, and
        // the formal read zeros exactly as for a selected element. The
        // candidate check below (every element present) keeps this from
        // claiming an actual the whole-array paths already bind.
        let member_actual = match &arg.kind {
            ExprKind::Ident(h) => h.path.len() >= 2,
            ExprKind::MemberAccess(_) => true,
            _ => false,
        };
        if !carries_select(arg) && !member_actual {
            return None;
        }
        let declared = self.declared_fixed_dims(dims)?;
        let cells = declared.iter().try_fold(1usize, |acc, &(l, r)| {
            acc.checked_mul(usize::try_from(l.abs_diff(r).checked_add(1)?).ok()?)
        })?;
        if cells > 1 << 20 {
            return None;
        }
        let formal_suffixes = Self::nd_elem_suffixes(&declared);
        // Evaluate each selector once, in the caller (§13.5.1); every name
        // resolution below then works on literals.
        let chain = match &arg.kind {
            ExprKind::Ident(h) => Self::hier_select_chain(h, arg.span),
            _ => arg.clone(),
        };
        let frozen = self.freeze_conditional_path(&chain, true);
        let elem_su = self.unpacked_struct_of(&port.data_type);
        for base in self.selected_actual_bases(&frozen) {
            let actual_suffixes = match self.selected_actual_suffixes(&base, &declared) {
                Some(s) if s.is_empty() => {
                    self.emit_severity_text("Error", &format!("incompatible unpacked dimensions for {base}"));
                    self.abort_run();
                    return None;
                }
                Some(s) => s,
                None => formal_suffixes.clone(),
            };
            // The candidate is the actual's storage only if every element
            // is there; a same-spelled name in another scope, or a partial
            // overlap, is not.
            let present = actual_suffixes.iter().all(|sfx| {
                let name = format!("{base}{sfx}");
                self.get_signal_value_by_name(&name).is_some()
                    || elem_su.as_ref().is_some_and(|su| {
                        let mut leaves = Vec::new();
                        self.unpacked_struct_leaf_defaults(&name, su, 0, &mut leaves);
                        !leaves.is_empty()
                            && leaves
                                .iter()
                                .all(|(k, _, _)| self.get_signal_value_by_name(k).is_some())
                    })
            });
            if !present {
                continue;
            }
            // §7.6: actual and formal element types are equivalent, so the
            // formal's element width is the width to bind at.
            let w = super::elaborate::resolve_type_width(
                &port.data_type,
                Some(&self.module.parameters),
                Some(&self.module.typedefs),
            )
            .max(1);
            let param = self.array_formal_key(port);
            let out_default = self.output_formal_elem_default(port, w);
            for (f_sfx, a_sfx) in formal_suffixes.iter().zip(&actual_suffixes) {
                let dst = format!("{param}{f_sfx}");
                if let Some(su) = &elem_su {
                    if out_default.is_some() {
                        let mut leaves = Vec::new();
                        self.unpacked_struct_leaf_defaults(&dst, su, 0, &mut leaves);
                        for (k, dv, _) in leaves {
                            self.sig_insert(k, dv);
                        }
                    } else {
                        let src = format!("{base}{a_sfx}");
                        self.copy_unpacked_struct(&dst, &src, &su.clone());
                    }
                    continue;
                }
                let v = match &out_default {
                    Some(d) => d.clone(),
                    None => self
                        .get_signal_value_by_name(&format!("{base}{a_sfx}"))
                        .unwrap_or_else(|| Value::new(w)),
                };
                self.sig_insert(dst, v.resize(w));
            }
            if declared.len() == 1 {
                class_metadata!(self.module.arrays, insert(param.clone(), (lo, hi, w)));
                self.note_formal_direction(&param, declared[0].0 > declared[0].1);
            } else {
                let numeric: Vec<_> = declared
                    .iter()
                    .map(|&(l, r)| (l.min(r), l.max(r)))
                    .collect();
                if numeric.len() == 2 {
                    class_metadata!(
                        self.module.arrays_2d,
                        insert(param.clone(), (numeric[0], numeric[1], w))
                    );
                } else {
                    class_metadata!(self.module.arrays_nd, insert(param.clone(), (numeric, w)));
                }
                class_metadata!(
                    self.module.unpacked_decl_dims,
                    insert(param.clone(), declared)
                );
                class_metadata!(self.multi_dim_array_names, insert(param.clone()));
            }
            let copies_back = !matches!(port.direction, PortDirection::Input);
            let caller = if copies_back {
                self.slice_arg_seq += 1;
                let key = format!(
                    "{}{}",
                    super::unpacked_slices::SLICE_ARG_MARKER,
                    self.slice_arg_seq
                );
                let pairs = formal_suffixes
                    .into_iter()
                    .zip(actual_suffixes)
                    .map(|(f, a)| (f, Some(format!("{base}{a}"))))
                    .collect();
                self.slice_arg_targets.insert(key.clone(), pairs);
                key
            } else {
                String::new()
            };
            return Some((param, caller, lo, hi));
        }
        None
    }

    /// Candidate storage names of a selected fixed-array actual (`q[0]`,
    /// `ops[i].taken`, `c.q[0]`), most specific first. The caller checks
    /// that a candidate actually holds the elements before using it.
    fn selected_actual_bases(&mut self, e: &Expression) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let push = |out: &mut Vec<String>, name: Option<String>| {
            if let Some(name) = name
                && !out.contains(&name)
            {
                out.push(name);
            }
        };
        if let ExprKind::MemberAccess(bx) = &e.kind {
            // A member of a selected element: `ops[i].taken`, `c.ops[i].taken`.
            for base in self.selected_actual_bases(&bx.expr) {
                push(&mut out, Some(format!("{base}.{}", bx.member.name)));
            }
        }
        push(&mut out, self.coll_elem_expr_key(e));
        push(&mut out, self.indexed_coll_name(e));
        push(&mut out, self.flat_member_name(e));
        push(&mut out, self.expr_assoc_name(e));
        out
    }

    /// The actual's element suffixes in declared order (§7.6), when its
    /// remaining dimensions are known from its storage name: a collection
    /// row's fixed dimensions, or a struct member's declared dimensions.
    /// `None` when they are not, and the formal's own order is used (the
    /// actual and formal then share bounds, as in the common case).
    /// An empty list denotes a known mismatch (fixed dimensions are nonempty).
    fn selected_actual_suffixes(&mut self, base: &str, formal: &[(i64, i64)]) -> Option<Vec<String>> {
        let rank = formal.len();
        let compatible = |bounds: &[(i64, i64)]| {
            bounds.len() == rank && bounds.iter().zip(formal).all(|(&(a,b), &(l,r))| a.abs_diff(b) == l.abs_diff(r))
        };
        if let Some((shape, depth)) = self.coll_shape_at(base) {
            let row = shape.dims.get(depth..)?;
            if row.iter().all(|d| matches!(d, Dim::Fixed(Some(_))))
            {
                let bounds: Vec<(i64, i64)> = row
                    .iter()
                    .map(|d| match d {
                        Dim::Fixed(Some(b)) => *b,
                        _ => unreachable!(),
                    })
                    .collect();
                if !compatible(&bounds) {
                    return Some(Vec::new());
                }
                // Direction lives on the root's declared dimensions.
                let root = base.split('[').next().unwrap_or(base);
                let descending = match self.unpacked_decl_dims_of(root) {
                    Some(decl) if decl.len() == shape.dims.len() => {
                        decl[depth..].iter().map(|&(l, r)| l > r).collect()
                    }
                    _ => vec![false; rank],
                };
                return Some(Self::fixed_row_suffixes(&bounds, &descending));
            }
        }
        if let Some((_, member_dims, applied)) = self.struct_member_path_decl(base) {
            let rest = member_dims.get(applied..)?;
            {
                let declared = self.declared_fixed_dims(rest)?;
                if !compatible(&declared) {
                    return Some(Vec::new());
                }
                let bounds: Vec<(i64, i64)> = declared
                    .iter()
                    .map(|&(l, r)| (l.min(r), l.max(r)))
                    .collect();
                let descending: Vec<bool> =
                    declared.iter().map(|&(l, r)| l > r).collect();
                return Some(Self::fixed_row_suffixes(&bounds, &descending));
            }
        }
        None
    }

    /// Record whether the one-dimensional array formal `param` is declared
    /// descending, for the stores of the body (§7.6).
    fn note_formal_direction(&mut self, param: &str, descending: bool) {
        if descending {
            class_metadata!(self.module.descending_arrays, insert(param.to_string()));
        } else {
            class_metadata!(self.module.descending_arrays, remove(param));
        }
    }

    /// §13.5.1: an `output` formal is not copied in: it starts at its type's
    /// default (0 for a 2-state element, x for a 4-state one, "" for a
    /// string, 0.0 for a real) and the whole formal is copied out on return,
    /// so an element the body leaves alone overwrites the caller's with
    /// that default. `None` for any other direction.
    pub(super) fn output_formal_elem_default(
        &self,
        port: &crate::ast::decl::FunctionPort,
        w: u32,
    ) -> Option<Value> {
        if !matches!(port.direction, PortDirection::Output) {
            return None;
        }
        Some(self.formal_type_default(&port.data_type, w))
    }

    pub(super) fn formal_type_default(&self, dt: &DataType, w: u32) -> Value {
        let resolved = super::elaborate::resolve_typedef_chain(dt, &self.module.typedef_types);
        if matches!(
            resolved,
            crate::ast::types::DataType::Simple {
                kind: crate::ast::types::SimpleType::String,
                ..
            }
        ) {
            return Value::from_string("");
        }
        if matches!(
            resolved,
            DataType::Simple {
                kind: crate::ast::types::SimpleType::Chandle,
                ..
            }
        ) {
            return Value::zero(w);
        }
        if self.dt_is_real(dt) {
            return Value::from_f64(0.0);
        }
        if super::elaborate::is_type_two_state_resolved(dt, &self.module.typedef_types) {
            Value::zero(w)
        } else {
            Value::new(w)
        }
    }

    /// Copy an array formal's elements back onto the caller's array, then drop
    /// the formal's element signals.
    /// `[i][j]…` element suffixes of an N-dimensional shape, row-major.
    pub(super) fn nd_elem_suffixes(dims: &[(i64, i64)]) -> Vec<String> {
        let mut out: Vec<String> = vec![String::new()];
        for &(d0, d1) in dims {
            let (lo, hi) = (d0.min(d1), d0.max(d1));
            let mut next = Vec::with_capacity(out.len() * ((hi - lo + 1).max(0) as usize));
            for prefix in &out {
                for offset in 0..=(hi - lo) {
                    let i = if d0 > d1 { d0 - offset } else { d0 + offset };
                    next.push(format!("{}[{}]", prefix, i));
                }
            }
            out = next;
        }
        out
    }

    /// §7.6: storage bounds are normalized; positional operations start at the
    /// declared left bound of each remaining dimension.
    pub(super) fn nd_ordered_suffixes(
        &self,
        name: &str,
        shape: &[(i64, i64)],
        skip: usize,
    ) -> Vec<String> {
        let declared = self.unpacked_decl_dims_of(name);
        let ordered = declared
            .as_deref()
            .filter(|dims| dims.len() == shape.len())
            .unwrap_or(shape);
        Self::nd_elem_suffixes(&ordered[skip..])
    }

    pub(super) fn declared_fixed_dims(
        &self,
        dims: &[crate::ast::types::UnpackedDimension],
    ) -> Option<Vec<(i64, i64)>> {
        use crate::ast::types::UnpackedDimension as D;
        let bound = |e: &Expression| {
            super::elaborate::const_eval_i64_with_params(e, Some(&self.module.parameters))
        };
        dims.iter()
            .map(|dim| match dim {
                D::Range { left, right, .. } => Some((bound(left)?, bound(right)?)),
                D::Expression { expr, .. } => Some((0, bound(expr)? - 1)),
                _ => None,
            })
            .collect()
    }

    /// §7.4.5, §10.10, §13.5.1: each dynamic array in a concatenation
    /// contributes a whole row to a fixed array whose element is a dynamic
    /// array. Copy the rows into the call frame with their own sizes.
    fn bind_dynamic_rows_input(
        &mut self,
        port: &crate::ast::decl::FunctionPort,
        dims: &[crate::ast::types::UnpackedDimension],
        parts: &[Expression],
        lo: i64,
        hi: i64,
        descending: bool,
    ) -> Option<(String, String, i64, i64)> {
        if hi.checked_sub(lo)?.checked_add(1)? != i64::try_from(parts.len()).ok()? {
            return None;
        }
        let rows: Vec<String> = parts
            .iter()
            .map(|part| {
                self.array_actual_storage(part)
                    .filter(|name| self.has_dynamic_array(name))
            })
            .collect::<Option<_>>()?;
        let width = super::elaborate::resolve_type_width(
            &port.data_type,
            Some(&self.module.parameters),
            Some(&self.module.typedefs),
        )
        .max(1);
        let decl = crate::ast::stmt::VarDeclarator {
            decl: Default::default(),
            name: port.name.clone(),
            dimensions: Vec::new(),
            init: None,
            span: port.span,
        };
        let folded = self.scope_sized_local_dims(dims);
        if !self.declare_local_coll_array(
            &decl,
            &port.data_type,
            folded.as_deref().unwrap_or(dims),
            1,
            width,
            Some(crate::ast::types::Lifetime::Automatic),
        ) {
            return None;
        }
        let name = self
            .dyn_name_lookup_innermost(&port.name.name)
            .unwrap_or(&port.name.name)
            .to_owned();
        self.note_formal_direction(&name, descending);
        for (i, src) in rows.into_iter().enumerate() {
            let index = if descending { hi - i as i64 } else { lo + i as i64 };
            self.copy_whole_queue(&Self::name_with_index(&name, index), &src);
        }
        Some((name, String::new(), lo, hi))
    }

    /// Element suffixes of a name registered as a multi-dimensional array.
    pub(super) fn nd_formal_suffixes(&self, name: &str) -> Option<Vec<String>> {
        if let Some((a, b, _)) = self.array_2d_opt(name) {
            return Some(self.nd_ordered_suffixes(name, &[a, b], 0));
        }
        if let Some((shape, _)) = self.array_nd_opt(name) {
            return Some(self.nd_ordered_suffixes(name, shape, 0));
        }
        None
    }

    /// After the copy-back, drop each written-back formal's elements and
    /// registrations. A class method left them behind, so a later call's
    /// same-named formal of another shape inherited them: a stale 1-D `p`
    /// turned `p[1][0]` of an `output int p[2][2]` into a 1-D select.
    pub(super) fn purge_array_formals(&mut self, wb: &[(String, String, i64, i64)]) {
        for (param, caller, ..) in wb {
            // An IDENTITY binding (formal named like the caller's actual —
            // `task bump(ref int arr[3]); ... bump(arr)`) shares the
            // caller's storage: purging the formal's keys deleted the
            // caller's whole array (audit46 a10 — post-call all-x).
            if param == caller {
                continue;
            }
            if param.starts_with('@') {
                self.cleanup_dyn_storage(param);
                continue;
            }
            let prefix = format!("{}[", param);
            for k in self.sig_keys_with_elem_prefix(&prefix) {
                self.sig_remove(&k);
            }
            self.purge_array_formal(param);
        }
    }

    /// Drop the array registrations a formal received in `bind_array_arg`.
    pub(super) fn purge_array_formal(&mut self, param: &str) {
        class_metadata!(self.module.arrays, remove(param));
        if class_metadata!(self.module.arrays_2d, remove(param)).is_some()
            | class_metadata!(self.module.arrays_nd, remove(param)).is_some()
        {
            class_metadata!(self.module.unpacked_decl_dims, remove(param));
            class_metadata!(self.multi_dim_array_names, remove(param));
        }
    }

    /// An unpacked-array operand as `(base, element suffixes)`: a whole
    /// N-D array (`v`), a row of one (`v[1]` -> base `v[1]`, suffixes over
    /// the remaining dimensions), or a plain fixed 1-D array. `None` for
    /// anything else (dynamic / associative / queue / scalar).
    pub(super) fn nd_array_operand(
        &mut self,
        e: &Expression,
    ) -> Option<(String, Vec<String>, bool)> {
        // Class-property storage wins over a module array of the same
        // name. This also covers a one-dimensional destination (a row copy
        // to `r` in a method) under its per-instance key (§8.10, §7.6).
        let unselected = match &e.kind {
            ExprKind::Ident(h) => h.path.iter().all(|seg| seg.selects.is_empty()),
            ExprKind::MemberAccess(_bx_member_access8) => { true },
            _ => false,
        };
        if unselected
            && !self.no_class_objects()
            && let Some(store) = self.expr_assoc_name(e)
            && !self.has_dynamic_array(&store)
        {
            if let Some(suffixes) = self.nd_formal_suffixes(&store) {
                return Some((store, suffixes, true));
            }
            if let Some((lo, hi, _)) = self.array_bounds_opt(&store) {
                let suffixes = self.nd_ordered_suffixes(&store, &[(lo, hi)], 0);
                return Some((store, suffixes, false));
            }
        }
        match &e.kind {
            ExprKind::Ident(h)
                if h.path.iter().all(|s| s.selects.is_empty())
                    && !self.ident_shadowed_by_non_collection(h) =>
            {
                let name = self.resolve_hier_name(h);
                if let Some(sfx) = self.nd_formal_suffixes(&name) {
                    return Some((name.to_string(), sfx, true));
                }
                if let Some((lo, hi, _)) = self.array_bounds_opt(&*name) {
                    if !self.has_dynamic_array(&*name) {
                        let desc = self.is_descending_array(&*name);
                        let mut sfx: Vec<String> = (lo..=hi).map(|i| format!("[{}]", i)).collect();
                        if desc {
                            sfx.reverse();
                        }
                        return Some((name.to_string(), sfx, false));
                    }
                }
                let name = name.into_owned();
                let store = self.class_nd_store(e, &name)?;
                let sfx = self.nd_formal_suffixes(&store)?;
                Some((store, sfx, true))
            }
            ExprKind::MemberAccess(_bx_member_access9) => {
                let store = self.class_nd_store(e, "")?;
                let sfx = self.nd_formal_suffixes(&store)?;
                Some((store, sfx, true))
            }
            // §7.4.5: a row two or more selects deep (`S::c[1][0]` of a
            // three-dimensional array), next to a class array.
            ExprKind::Index { expr, .. } if matches!(expr.kind, ExprKind::Index { .. }) => {
                if self.no_class_objects() {
                    return None;
                }
                let (base, selects) = Self::split_row_selects(e);
                // Naming the store runs a call in the receiver or an index,
                // and the caller may try another path, which runs it too.
                if Self::recv_chain_call(&base).is_some() || Self::lvalue_has_incdec_index(e) {
                    return None;
                }
                let named = match &base.kind {
                    ExprKind::Ident(h) if !self.ident_shadowed_by_non_collection(h) => {
                        self.resolve_hier_name(h).into_owned()
                    }
                    _ => String::new(),
                };
                let store = match self.class_nd_store(&base, &named) {
                    Some(store) => store,
                    None if !self.has_dynamic_array(&named) => named,
                    None => return None,
                };
                let shape = self.array_nd_opt(&store)?.0.to_vec();
                if selects.len() >= shape.len() {
                    return None;
                }
                let mut row = store.clone();
                for (select, &(lo, hi)) in selects.iter().zip(&shape) {
                    let i = self.eval_expr(select).to_index()?;
                    if !(lo.min(hi)..=lo.max(hi)).contains(&i) {
                        return None;
                    }
                    row = Self::name_with_index(&row, i);
                }
                let suffixes = self.nd_ordered_suffixes(&store, &shape, selects.len());
                Some((row, suffixes, true))
            }
            ExprKind::Index { expr, index } => {
                let name: String = match &expr.kind {
                    ExprKind::Ident(h) if h.path.iter().all(|s| s.selects.is_empty()) => {
                        let n = self.resolve_hier_name(h).into_owned();
                        if let Some(store) = self.class_nd_store(expr, &n) {
                            store
                        } else if self.has_array_2d_or_nd(&n) {
                            n
                        } else if self.is_associative_array(&n)
                            && let Some((dims, desc)) = self.coll_fixed_row_dims(&n)
                        {
                            // §7.8, §7.6: an element of an associative array
                            // of fixed-size arrays (`aa["k"]` of `int
                            // aa[string][2]`) is a row, in declared order.
                            let kv = self.eval_expr(index);
                            if kv.has_xz() {
                                return None;
                            }
                            let key = self.assoc_key_str(&n, &kv);
                            return Some((
                                format!("{n}[{key}]"),
                                Self::fixed_row_suffixes(&dims, &desc),
                                true,
                            ));
                        } else {
                            return None;
                        }
                    }
                    ExprKind::MemberAccess(_bx_member_access10) => { self.class_nd_store(expr, "")? },
                    _ => return None,
                };
                let rest: Vec<(i64, i64)> =
                    if let Some((a, b, _)) = self.array_2d_opt(&*name) {
                        vec![a, b]
                    } else if let Some((shape, _)) = self.array_nd_opt(&*name) {
                        if shape.len() < 2 {
                            return None;
                        }
                        shape.to_vec()
                    } else {
                        return None;
                    };
                // §7.10.1: in the row select of a queue of fixed-size rows
                // (`r = q[$]`), `$` is the queue's last index.
                let queue_rows = self.has_dynamic_array(&name);
                if queue_rows {
                    self.dollar_bound
                        .push(self.get_queue_size(&name) as i64 - 1);
                }
                let i = self.eval_expr(index);
                if queue_rows {
                    self.dollar_bound.pop();
                }
                let i = i.to_i64()?;
                Some((
                    format!("{}[{}]", name, i),
                    self.nd_ordered_suffixes(&name, &rest, 1),
                    true,
                ))
            }
            _ => None,
        }
    }

    /// §7.4.2/§8: the per-object store (`<handle>#m`) of a fixed
    /// multi-dimensional class member named by `e` (`c.m`, `this.m`, or a
    /// bare `m` in a method, whose resolved name is `bare`).
    fn class_nd_store(&mut self, e: &Expression, bare: &str) -> Option<String> {
        if self.no_class_objects() {
            return None;
        }
        let store = self.expr_assoc_name(e).or_else(|| {
            (!bare.is_empty())
                .then(|| self.instance_assoc_member(bare))
                .flatten()
        })?;
        (self.has_array_2d_or_nd(&store) && !self.has_dynamic_array(&store))
            .then_some(store)
    }

    /// Whether a single index selects a fixed unpacked row (§7.6)
    /// without evaluating that index or an effectful receiver.
    pub(super) fn is_fixed_row_select(&mut self, expr: &Expression) -> bool {
        let ExprKind::Index { expr: base, .. } = &expr.kind else {
            return false;
        };
        if Self::recv_chain_call(base).is_some() || Self::lvalue_has_incdec_index(base) {
            return false;
        }
        if self.class_nd_store(base, "").is_some() {
            return true;
        }
        let ExprKind::Ident(h) = &base.kind else {
            return false;
        };
        if h.path.iter().any(|seg| !seg.selects.is_empty())
            || self.ident_shadowed_by_non_collection(h)
        {
            return false;
        }
        let name = self.resolve_hier_name(h);
        self.has_array_2d_or_nd(name.as_ref())
    }

    /// `w = v` / `r = v[1]` / `v[1] = r` over multi-dimensional unpacked
    /// arrays or fixed class-property arrays. Returns true on a copy.
    pub(super) fn copy_multi_dim_array(
        &mut self,
        lvalue: &Expression,
        rvalue: &Expression,
    ) -> bool {
        // An associative array of fixed-size rows has a declared shape and no
        // 2-D table entry.
        if !self.has_any_arrays_2d_or_nd()
            && self.module.coll_shapes.is_empty()
            && self.no_class_objects()
        {
            return false;
        }
        let Some((lbase, lsfx, l_nd)) = self.nd_array_operand(lvalue) else {
            return false;
        };
        let (rbase, rsfx, r_nd) = match self.nd_array_operand(rvalue) {
            Some(op) => op,
            None => {
                // §7.6: a dynamic array or queue assigned to a fixed-size
                // subarray (`A[1] = B`, the LRM's own example) copies
                // left-to-right; a size mismatch is a run-time error and
                // no operation is performed. The dynamic source has no
                // declared shape for `nd_array_operand`, so build its
                // suffixes from its current size.
                let ExprKind::Ident(h) = &rvalue.kind else {
                    return false;
                };
                if !h.path.iter().all(|seg| seg.selects.is_empty())
                    || self.ident_shadowed_by_non_collection(h)
                {
                    return false;
                }
                let name = self.resolve_hier_name(h).into_owned();
                if !self.has_dynamic_array(&name) {
                    return false;
                }
                let size = self.get_queue_size(&name);
                if size as usize != lsfx.len() {
                    self.emit_severity_text(
                        "Error",
                        &format!(
                            "Dynamic array size mismatch assigning '{}' (size {}) to fixed array '{}' (size {})",
                            name,
                            size,
                            lbase,
                            lsfx.len()
                        ),
                    );
                    return true;
                }
                let rsfx: Vec<String> = (0..size).map(|i| format!("[{}]", i)).collect();
                (name, rsfx, false)
            }
        };
        let class_array = !self.no_class_objects()
            && (Self::class_storage_owner(&lbase).is_some()
                || Self::class_storage_owner(&rbase).is_some()
                || self.is_static_class_array(&lbase)
                || self.is_static_class_array(&rbase));
        if !(l_nd || r_nd || class_array) {
            return false;
        }
        // §7.2: an element of an unpacked-struct array is its member leaves.
        // For a class row the type belongs to the root property (§8.4).
        let elem_su = self
            .nd_elem_struct(&rbase)
            .or_else(|| self.nd_elem_struct(&lbase))
            .or_else(|| {
                if class_array {
                    let lroot = lbase.split('[').next().unwrap_or(&lbase);
                    let rroot = rbase.split('[').next().unwrap_or(&rbase);
                    self.queue_elem_struct(rroot)
                        .or_else(|| self.queue_elem_struct(lroot))
                } else {
                    self.p_elem_type(&rbase)
                        .and_then(|dt| self.unpacked_struct_of(&dt))
                }
            });
        if lbase == rbase && lsfx == rsfx {
            return true;
        }
        // §7.8.6: an element of a row an associative array does not hold
        // reads the element type's default.
        let missing = self.assoc_row_missing_value(&rbase);
        for (ls, rs) in lsfx.iter().zip(rsfx.iter()) {
            if let Some(su) = &elem_su {
                let (d, s) = (format!("{}{}", lbase, ls), format!("{}{}", rbase, rs));
                self.copy_unpacked_struct(&d, &s, su);
                continue;
            }
            let v = self
                .get_signal_value_by_name(&format!("{}{}", rbase, rs))
                .or_else(|| missing.clone())
                .unwrap_or_else(|| Value::zero(32));
            self.set_signal_value_by_name(&format!("{}{}", lbase, ls), v);
        }
        true
    }

    /// Retain each `output`/`inout`/`ref` array formal's per-call storage
    /// across `pop_and_restore_queue_frame` by detaching its key from the
    /// expiring `formal_dyn` frame (instead of cloning all element entries to
    /// a fresh `@tmp` key). The writeback then reads `param` directly and
    /// `purge_array_formals` cleans it up afterwards.
    pub(super) fn stage_array_writebacks(
        &mut self,
        wb: &[(String, String, i64, i64)],
    ) -> Vec<(String, String, i64, i64)> {
        if let Some(formals) = self.formal_dyn.last_mut() {
            for (param, caller, _, _) in wb {
                if param != caller && param.starts_with('@') {
                    formals.retain(|(_, k)| k != param);
                }
            }
        }
        wb.to_vec()
    }

    pub(super) fn writeback_array_args(&mut self, wb: &[(String, String, i64, i64)]) {
        for (param, caller, lo, hi) in wb {
            if self.writeback_slice_arg(param, caller) {
                continue;
            }
            if let Some(sfxs) = self.nd_formal_suffixes(param) {
                if param != caller {
                    let elem_su = self
                        .p_elem_type(param)
                        .or_else(|| self.p_elem_type(caller))
                        .and_then(|dt| self.unpacked_struct_of(&dt));
                    let Some(destinations) = self.nd_formal_suffixes(caller) else {
                        continue;
                    };
                    for (sfx, dst) in sfxs.iter().zip(destinations) {
                        if let Some(su) = &elem_su {
                            let (d, s) =
                                (format!("{}{}", caller, dst), format!("{}{}", param, sfx));
                            self.copy_unpacked_struct(&d, &s, &su.clone());
                            continue;
                        }
                        if let Some(v) = self.get_signal_value_by_name(&format!("{}{}", param, sfx))
                        {
                            self.set_signal_value_by_name(&format!("{}{}", caller, dst), v);
                        }
                    }
                }
                continue;
            }
            // §7.2: elements of an UNPACKED-struct array are member leaves, so
            // copying `a[i]` alone wrote nothing back — an `output pkt_t a[3]`
            // formal left every member of the caller's array untouched.
            let elem_su = self
                .p_elem_type(param)
                .or_else(|| self.p_elem_type(caller))
                .and_then(|dt| self.unpacked_struct_of(&dt));
            let formal_len = (*hi - *lo + 1).max(0) as usize;
            let p_desc = self.is_descending_array(param);
            let caller_is_dyn = self.has_dynamic_array(caller.as_str());
            let (clo, chi, c_desc) = if caller_is_dyn {
                let dyn_len = self.get_queue_size(caller) as usize;
                if dyn_len != formal_len {
                    self.emit_severity_text(
                        "Error",
                        &format!(
                            "Fixed array formal '{}' size ({}) does not match dynamic array actual '{}' size ({})",
                            param, formal_len, caller, dyn_len
                        ),
                    );
                    continue;
                }
                (0i64, (dyn_len as i64) - 1, false)
            } else if let Some((c_lo, c_hi, _)) = self.array_bounds_opt(caller.as_str()) {
                (c_lo, c_hi, self.is_descending_array(caller.as_str()))
            } else {
                (*lo, *hi, p_desc)
            };
            let copy_len = formal_len.min((chi - clo + 1).max(0) as usize);
            for pos in 0..copy_len {
                let f_idx = if p_desc { *hi - pos as i64 } else { *lo + pos as i64 };
                let c_idx = if c_desc { chi - pos as i64 } else { clo + pos as i64 };
                if let Some(su) = &elem_su {
                    let (d, s) = (
                        format!("{}[{}]", caller, c_idx),
                        format!("{}[{}]", param, f_idx),
                    );
                    self.copy_unpacked_struct(&d, &s, &su.clone());
                    continue;
                }
                if let Some(v) = self.get_signal_value_by_name(&format!("{}[{}]", param, f_idx)) {
                    self.set_signal_value_by_name(&format!("{}[{}]", caller, c_idx), v);
                }
            }
        }
    }

    /// IEEE 1800-2017 §13.5.4 named arguments (`f(.b(2), .a(1))`) and §13.5.3
    /// default arguments. Reorders the actuals into FORMAL order and fills any
    /// omitted formal from its default. Returns `None` when there are no named
    /// arguments, so callers keep their original slice.
    ///
    /// Argument binding is positional everywhere in the simulator, so without
    /// this a `.name(expr)` actual was evaluated as an opaque expression in
    /// whatever position it happened to occupy — silently binding the wrong
    /// formal, or nothing at all.
    /// §13.5.3: the default an OMITTED argument binds through the aggregate
    /// binders, like a supplied actual: one that can be an aggregate (an
    /// assignment pattern or an unpacked concatenation), or any default of a
    /// formal with unpacked dimensions or an `output`/`inout` direction (whose
    /// default names the variable copied back to). A scalar or enum default
    /// of an input keeps the scalar path, which evaluates it in the callee's
    /// scope.
    #[inline]
    pub(super) fn default_actual(port: &crate::ast::decl::FunctionPort) -> Option<&Expression> {
        let d = port.default.as_ref()?;
        (matches!(
            d.kind,
            ExprKind::AssignmentPattern(_)
                | ExprKind::TypedPattern { .. }
                | ExprKind::Concatenation(_)
        ) || !port.dimensions.is_empty()
            || matches!(port.direction, PortDirection::Output | PortDirection::Inout))
        .then_some(d)
    }

    /// §13.5.3: the values of a method's default-bound `output`/`inout`
    /// formals (`(formal, default lvalue)`), read before its frame is popped.
    #[cold]
    #[inline(never)]
    pub(super) fn snapshot_default_outs(
        &self,
        outs: &[(String, Expression)],
    ) -> Vec<(Expression, Value)> {
        outs.iter()
            .filter_map(|(pn, dflt)| {
                self.local_stack
                    .last()
                    .and_then(|l| l.get(pn).cloned())
                    .map(|v| (dflt.clone(), v))
            })
            .collect()
    }

    /// §13.5.3: copy a method's default-bound outputs back to their defaults,
    /// which name variables of the METHOD's scope (`output int o = p` is this
    /// object's `p`): applied while `this` is still current.
    #[cold]
    #[inline(never)]
    pub(super) fn apply_default_outs(&mut self, wb: Vec<(Expression, Value)>, cname: &str) {
        self.class_context_stack.push(Some(cname.to_string()));
        for (dflt, v) in wb {
            if let Some(canon) = Self::decode_event_handle_value(&v) {
                self.assign_event_handle_canon(&dflt, &canon);
            } else {
                self.assign_value(&dflt, &v);
            }
        }
        self.class_context_stack.pop();
    }

    /// §13.5.3: whether an omitted `output`/`inout` formal's default names
    /// storage the formal can be copied back to: a variable, a select or
    /// member of one, or a concatenation of those.
    pub(super) fn is_lvalue_expr(e: &Expression) -> bool {
        match &e.kind {
            ExprKind::Ident(_) => true,
            ExprKind::Index { expr, .. } => { Self::is_lvalue_expr(expr) },
            ExprKind::RangeSelect(bx_range_select) => { let expr = &bx_range_select.expr; Self::is_lvalue_expr(expr) },
            ExprKind::MemberAccess(bx_member_access11) => { let expr = &bx_member_access11.expr; Self::is_lvalue_expr(expr) },
            ExprKind::Concatenation(parts) => {
                !parts.is_empty() && parts.iter().all(Self::is_lvalue_expr)
            }
            _ => false,
        }
    }

    /// §13.5.3: normalization fills omitted named/positional slots from
    /// defaults, but their evaluation still belongs to the declaration scope.
    /// Constructed only for calls that actually require normalization.
    pub(super) fn supplied_argument_mask(
        ports: &[crate::ast::decl::FunctionPort],
        args: &[Expression],
    ) -> Vec<bool> {
        let mut supplied = vec![false; ports.len()];
        let mut pos = 0;
        for arg in args {
            match &arg.kind {
                ExprKind::NamedArg(bx_named_arg) => {let (name, expr) = (&bx_named_arg.name, &bx_named_arg.expr);
                    if let Some(i) = ports.iter().position(|p| p.name.name == name.name) {
                        supplied[i] = expr.is_some();
                    }
                }
                ExprKind::Empty => pos += 1,
                _ => {
                    if let Some(slot) = supplied.get_mut(pos) {
                        *slot = true;
                    }
                    pos += 1;
                }
            }
        }
        supplied
    }

    pub(crate) fn normalize_call_args(
        ports: &[crate::ast::decl::FunctionPort],
        args: &[Expression],
    ) -> Option<Vec<Expression>> {
        // Normalize when there are named args (`.name(expr)`) or positional gaps
        // (`f(a, , c)` — §13.5.3 default arguments). An omitted slot (`Empty`)
        // must be filled from the formal's default, not evaluated as 0.
        if !args
            .iter()
            .any(|a| matches!(a.kind, ExprKind::NamedArg(_) | ExprKind::Empty))
        {
            return None;
        }
        let mut bound: Vec<Option<Expression>> = vec![None; ports.len()];
        let mut pos = 0usize;
        for a in args {
            if let ExprKind::NamedArg(bx_named_arg1) = &a.kind {let (name, expr) = (&bx_named_arg1.name, &bx_named_arg1.expr);
                if let Some(i) = ports.iter().position(|p| p.name.name == name.name) {
                    if let Some(e) = expr {
                        bound[i] = Some((**e).clone());
                    }
                }
            } else if matches!(a.kind, ExprKind::Empty) {
                // Omitted positional argument: leave the slot unbound so it is
                // filled from the formal's default below; still consume a
                // position so later actuals align with their formals.
                pos += 1;
            } else if pos < ports.len() {
                bound[pos] = Some(a.clone());
                pos += 1;
            }
        }
        // Everything up to the last bound formal must be supplied; a gap is
        // filled from the formal's default.
        let last = bound
            .iter()
            .enumerate()
            .filter(|(i, b)| b.is_some() || ports[*i].default.is_some())
            .map(|(i, _)| i)
            .max()?;
        let zero = || {
            Expression::new(
                ExprKind::Number(Box::new(crate::ast::expr::NumberLiteral::Integer {
                    size: None,
                    signed: false,
                    base: crate::ast::expr::NumberBase::Decimal,
                    value: "0".to_string(),
                    cached_val: crate::ast::cache::LiteralCache::new(None),
                })),
                crate::ast::Span::dummy(),
            )
        };
        let mut out = Vec::with_capacity(last + 1);
        for (i, p) in ports.iter().enumerate().take(last + 1) {
            out.push(match bound[i].take() {
                Some(e) => e,
                None => p.default.as_deref().cloned().unwrap_or_else(zero),
            });
        }
        Some(out)
    }

    ///  §6.21: build the shared persistent-cell key for a `static` subroutine
    /// local, mirroring the key constructed at its declaration site (§8.25/
    /// §6.21 specialization-aware prefixing). `None` when no sync frame that
    /// DECLARES this name is open. The key's subroutine is the routine whose
    /// body declared the static (found by scanning the open sync frames for
    /// the one that registered `nm`) — NOT the innermost frame, which may be a
    /// nested helper (e.g. a timing `wait_for` wrapper around a revived task
    /// body) that merely surrounds the read/write without declaring `nm`.
    /// The persistent-store key an NBA must target when its lvalue is a
    /// `static` subroutine local. Resolved while the declaring frame is still
    /// current; see `NbaEntry::static_key`.
    pub(super) fn nba_static_key_for_lvalue(&self, lvalue: &Expression) -> Option<String> {
        if self.in_const_param_eval || self.static_local_names.is_empty() {
            return None;
        }
        let ExprKind::Ident(h) = &lvalue.kind else {
            return None;
        };
        if h.path.len() != 1 || !h.path[0].selects.is_empty() {
            return None;
        }
        let n = &h.path[0].name.name;
        if !self.static_local_names.contains(n.as_str()) {
            return None;
        }
        let k = self.static_local_key_for(n)?;
        if self.static_local_keys.contains(&k) {
            Some(k)
        } else {
            None
        }
    }

    pub(super) fn static_local_key_for(&self, nm: &str) -> Option<String> {
        // §13.4.2: a `static` local is ONE cell shared across calls of ITS OWN
        // subroutine — and nothing else. Only the CURRENT frame may claim the
        // name. Scanning outward (past frames that do not declare it) bound a
        // callee's ordinary automatic local to an ancestor's same-named
        // static: the callee then read the ancestor's cell instead of its own
        // initialiser AND corrupted that cell on write, compounding across
        // calls. Names like `cnt`/`i`/`idx` collide constantly, so nothing
        // about such a design looks wrong.
        //
        // The frame stores the key computed when the declaration executed;
        // reuse it rather than re-deriving one here, which also removes a
        // per-read `format!` from this path and cannot drift when the class /
        // specialization context differs between declaration and use.
        self.static_local_syncs
            .last()?
            .1
            .iter()
            .find(|(n, _)| n == nm)
            .map(|(_, key)| key.clone())
    }

    /// §6.21/§11.5.1: the `static` local of the current subroutine that a
    /// select or member write changes in place, and the key of its shared
    /// cell: `a` in `a[i]`, `a[7:0]`, `a[i*8 +: 8]`, `a.f` or `a.f[1:0]`.
    /// None for a write to the whole
    /// variable, which reaches its shared cell by itself, and for any other
    /// target, including a variable named like another subroutine's static
    /// or a block variable that hides one.
    pub(super) fn static_select_target<'a>(
        &self,
        lhs: &'a Expression,
    ) -> Option<(&'a str, String)> {
        let mut e = lhs;
        let mut sel = false;
        loop {
            match &e.kind {
                ExprKind::Index { expr, .. } => {
                    e = expr;
                    sel = true;
                 },
            ExprKind::RangeSelect(bx_range_select1) => {let expr = &bx_range_select1.expr;
                    e = expr;
                    sel = true;
                 },
            ExprKind::MemberAccess(bx_member_access12) => {let expr = &bx_member_access12.expr;
                    e = expr;
                    sel = true;
                 }
                ExprKind::Paren(x) => e = x,
                _ => break,
            }
        }
        let ExprKind::Ident(h) = &e.kind else {
            return None;
        };
        let seg = h.path.first()?;
        if h.root.is_some() || !(sel || h.path.len() > 1 || !seg.selects.is_empty()) {
            return None;
        }
        let n = seg.name.name.as_str();
        if !n
            .as_bytes()
            .first()
            .is_some_and(|&b| self.static_local_first[b as usize])
        {
            return None;
        }
        Some((n, self.packed_local_static_key(n)?))
    }

    /// Are the indices of the select target `e` literals and variable reads
    /// alone, so that evaluating them cannot write a variable?
    pub(super) fn select_indices_plain(e: &Expression) -> bool {
        match &e.kind {
            ExprKind::Index { expr, index } => {
                Self::init_is_plain(index) && Self::select_indices_plain(expr)
            }
            ExprKind::RangeSelect(bx_range_select2) => {let (expr, left, right) = (&bx_range_select2.expr, &bx_range_select2.left, &bx_range_select2.right);
                Self::init_is_plain(left)
                    && Self::init_is_plain(right)
                    && Self::select_indices_plain(expr)
            }
            ExprKind::MemberAccess(bx_member_access13) => {let expr = &bx_member_access13.expr;
                Self::select_indices_plain(expr)
             },
            ExprKind::Paren(expr) => {
                Self::select_indices_plain(expr)
             }
            _ => Self::init_is_plain(e),
        }
    }

    /// The select target `e` with each index that is not plain (see
    /// `select_indices_plain`) evaluated once, in order, and replaced by its
    /// value (§11.4.1). An index that is x/z or does not fit in 64 bits
    /// selects nothing in a vector (§11.5.1): it sets `bad`, for the caller
    /// to discard the write, and is replaced by an x, so the result does not
    /// run it again. The indices after it still run.
    pub(super) fn freeze_select_indices(&mut self, e: &Expression, bad: &mut bool) -> Expression {
        self.freeze_select_indices_but(e, bad, Self::init_is_plain)
    }

    /// `freeze_select_indices`, keeping the indices `keep` accepts as they
    /// are.
    pub(super) fn freeze_select_indices_but(
        &mut self,
        e: &Expression,
        bad: &mut bool,
        keep: fn(&Expression) -> bool,
    ) -> Expression {
        let index = |sim: &mut Self, x: &Expression, bad: &mut bool| -> Box<Expression> {
            if keep(x) {
                return Box::new(x.clone());
            }
            let v = sim.eval_expr(x);
            let Some(n) = v.to_i64().filter(|_| !v.has_xz()) else {
                *bad = true;
                return Box::new(Expression::new(
                    ExprKind::Number(Box::new(NumberLiteral::UnbasedUnsized('x'))),
                    x.span,
                ));
            };
            Box::new(Expression::new(
                ExprKind::Number(Box::new(NumberLiteral::Integer {
                    size: Some(64),
                    signed: true,
                    base: NumberBase::Decimal,
                    value: n.to_string(),
                    cached_val: crate::ast::cache::LiteralCache::new(Some((n as u64, 0u64, 64u32))),
                })),
                x.span,
            ))
        };
        let kind = match &e.kind {
            ExprKind::Index { expr, index: i } => ExprKind::Index {
                expr: Box::new(self.freeze_select_indices_but(expr, bad, keep)),
                index: index(self, i, bad),
            },
            ExprKind::RangeSelect(bx) => ExprKind::RangeSelect(Box::new(RangeSelectData {
                expr: Box::new(self.freeze_select_indices_but(&bx.expr, bad, keep)),
                kind: bx.kind,
                left: index(self, &bx.left, bad),
                right: index(self, &bx.right, bad),
            })),
            ExprKind::MemberAccess(bx) => ExprKind::MemberAccess(Box::new(MemberAccessData {
                expr: Box::new(self.freeze_select_indices_but(&bx.expr, bad, keep)),
                member: bx.member.clone(),
                scoped: bx.scoped,
            })),
            ExprKind::Paren(x) => return self.freeze_select_indices_but(x, bad, keep),
            _ => return e.clone(),
        };
        Expression::new(kind, e.span)
    }

    /// §6.21: copy the `static` local `name` of the current subroutine
    /// between its frame copy and its live shared cell `key`: into the cell after
    /// a write in place (`store`), out of it before one (an NBA or another
    /// activation may have written the cell since the copy was taken). A
    /// fallback frame's copy comes from a compiled method's register, which
    /// is newer than the cell, so it is never overwritten.
    pub(super) fn static_cell_sync(&mut self, name: &str, key: &str, store: bool) {
        let depth = self.local_stack.len();
        if !store && depth > 0 && self.fb_frame_depths.last() == Some(&(depth - 1)) {
            return;
        }
        let Some(copy) = self
            .local_stack
            .last_mut()
            .and_then(|f| f.make_mut().get_mut(name))
        else {
            return;
        };
        if !store {
            if let Some(v) = self.static_local_vars.get(key) {
                *copy = v.clone();
            }
            return;
        }
        match self.static_local_vars.get_mut(key) {
            Some(v) => *v = copy.clone(),
            None => {
                self.static_local_vars.insert(key.to_string(), copy.clone());
            }
        }
    }

    /// §6.21: bring the frame copies of the open calls' `static` locals and
    /// their shared cells together where the process stops (`park`) or goes on:
    /// another activation may read or write the variable in between. A string
    /// is stored on the way out, as its writes reach the frame copy alone: the
    /// innermost copy, where a subroutine called itself.
    pub(super) fn sync_static_frames(&mut self, park: bool) {
        let depth = self.local_stack.len();
        let mut stored: Vec<&str> = Vec::new();
        let calls = self.static_local_syncs.iter().rev();
        for (i, ((_, syncs), frame)) in calls.zip(self.local_stack.iter_mut().rev()).enumerate() {
            // See `static_cell_sync`: a compiled method's register is newer.
            let fallback = self.fb_frame_depths.contains(&(depth - 1 - i));
            for (name, key) in syncs {
                let Some(copy) = frame.get(name) else {
                    continue;
                };
                if park {
                    if self.static_local_keys.contains(key) || stored.contains(&key.as_str()) {
                        continue;
                    }
                    stored.push(key);
                    if self.static_local_vars.get(key) != Some(copy) {
                        self.static_local_vars.insert(key.clone(), copy.clone());
                    }
                } else if !fallback
                    && let Some(v) = self.static_local_vars.get(key)
                    && v != copy
                {
                    frame.make_mut().insert(name.clone(), v.clone());
                }
            }
        }
    }

    /// A `static_local_syncs` frame name: a pooled buffer holding `name`.
    pub(super) fn sync_frame_name(&mut self, name: &str) -> String {
        let mut s = self.sync_name_pool.pop().unwrap_or_default();
        s.clear();
        s.push_str(name);
        s
    }

    /// §6.21: on subroutine return, copy each `static` local's final value from
    /// the (about-to-be-popped) local frame back into the persistent store, then
    /// close this call's sync frame. Called before `local_stack` is popped.
    pub(super) fn sync_static_locals(&mut self) {
        if let Some((name, syncs)) = self.static_local_syncs.pop() {
            for (local_name, key) in syncs {
                // Live-sourced statics keep `static_local_vars` authoritative
                // (literal write-through + read-through); writing back the
                // recursion-window snapshot here would clobber the committed
                // value with a stale frame copy.
                if self.static_local_names.contains(&local_name) {
                    continue;
                }
                if let Some(v) = self.frame_get(&local_name).cloned() {
                    // The nearest open call that shares the variable, as a
                    // distance from the frame about to be popped: its copy is
                    // out of date. The shared cell tells it from a variable
                    // of a same-named method in another class.
                    let calls = &self.static_local_syncs;
                    let outer = calls
                        .iter()
                        .rposition(|(n, s)| *n == name && s.iter().any(|(_, k)| *k == key))
                        .map(|i| calls.len() - i);
                    let depth = self.local_stack.len();
                    if let Some(copy) = outer
                        .and_then(|up| depth.checked_sub(1 + up))
                        .and_then(|i| self.local_stack.get_mut(i))
                        .filter(|f| f.contains_key(&local_name))
                    {
                        copy.make_mut().insert(local_name, v.clone());
                    }
                    self.static_local_vars.insert(key, v);
                }
            }
            if self.sync_name_pool.len() < 64 {
                self.sync_name_pool.push(name);
            }
        }
    }

    /// §26.3: the package a BARE call from inside a package subroutine runs in.
    /// A sibling subroutine of the SAME package keeps that package as the scope
    /// its free names resolve in; anything else is left to its own declaring
    /// scope. Costs nothing unless some package-scope name is contested.
    pub(super) fn bare_call_pkg_scope(&self, name: &str, path_len: usize) -> Option<String> {
        if path_len != 1 || self.pkg_ambiguous_names.is_empty() {
            return None;
        }
        let pkg = self.pkg_scope_stack.last()?.as_ref()?;
        if self
            .module
            .pkg_subr_owner
            .get(name)
            .is_some_and(|o| o == pkg)
        {
            return Some(pkg.clone());
        }
        None
    }

    /// §18.16: draw one `randcase` branch with probability weight_i /
    /// sum(weights). Zero-weight branches are never taken; an all-zero (or
    /// empty) list selects nothing.
    pub(super) fn randcase_pick(&mut self, items: &[(Expression, Statement)]) -> Option<usize> {
        use rand::Rng;
        let weights: Vec<u64> = items
            .iter()
            .map(|(w, _)| self.eval_expr(w).to_u64().unwrap_or(0))
            .collect();
        let total: u64 = weights.iter().sum();
        if total == 0 {
            return None;
        }
        let mut draw = self.cur_rng().gen_range(0..total);
        for (i, w) in weights.iter().enumerate() {
            if *w == 0 {
                continue;
            }
            if draw < *w {
                return Some(i);
            }
            draw -= *w;
        }
        None
    }

    /// §12.7.2: a repeat count that is x/z or NEGATIVE executes zero times.
    pub(super) fn repeat_count(&mut self, count: &Expression) -> u64 {
        let v = self.eval_expr(count);
        if v.has_xz() {
            return 0;
        }
        // §12.7.2/§6.12.2: a real count converts to an integer by rounding
        // (ties away from zero); read as raw bits, `repeat (10.4)` spun ~2^62
        // times.
        if v.is_real {
            return v.to_f64().round().max(0.0) as u64;
        }
        if v.is_signed {
            v.to_i64().unwrap_or(0).max(0) as u64
        } else {
            v.to_u64().unwrap_or(0)
        }
    }

    /// Is `name` a module-scope function with no observable side effects?
    ///
    /// "Pure" here means: calling it, or not calling it, cannot be told apart
    /// from outside. It may read anything; it may not WRITE anything a later
    /// read could see, and it may not produce output. The walker whitelists —
    /// every construct it does not explicitly understand makes the function
    /// impure, so a wrong answer costs a missed optimization, never a wrong
    /// simulation.
    ///
    /// Impure: `ref`/`output`/`inout` formals (the caller sees the write), a
    /// write to anything not declared inside the function, any system task or
    /// task call, timing controls, assertions, and any call to a function that
    /// is itself impure. Recursion is treated as impure rather than solved.
    pub(super) fn fn_is_pure(&mut self, name: &str) -> bool {
        if let Some(&p) = self.fn_pure_cache.get(name) {
            return p;
        }
        // Guard against recursion: assume impure while we are deciding, so a
        // self- or mutually-recursive function settles on `false` instead of
        // looping.
        self.fn_pure_cache.insert(name.to_string(), false);
        let Some(fd) = self.fn_decl_rc(name) else {
            return false;
        };

        // Formals that let a write escape make it impure outright.
        for port in &fd.ports {
            if !matches!(port.direction, crate::ast::types::PortDirection::Input) {
                return false;
            }
        }

        // Names a write may legally target: the return value and anything
        // declared inside (formals included).
        let mut locals: HashSet<String> = HashSet::default();
        locals.insert(fd.name.name.name.clone());
        for port in &fd.ports {
            locals.insert(port.name.name.clone());
        }
        Self::collect_decl_names(&fd.items, &mut locals);

        let pure = self.stmts_are_pure(&fd.items, &locals);
        self.fn_pure_cache.insert(name.to_string(), pure);
        pure
    }

    /// Variable names declared anywhere inside a statement list.
    pub(super) fn collect_decl_names(stmts: &[Statement], out: &mut HashSet<String>) {
        for st in stmts {
            match &st.kind {
                StatementKind::VarDecl { declarators, .. }
                | StatementKind::ParamDecl { declarators, .. } => {
                    for d in declarators {
                        out.insert(d.name.name.clone());
                    }
                }
                StatementKind::SeqBlock { stmts, .. } => Self::collect_decl_names(stmts, out),
                StatementKind::If {
                    then_stmt,
                    else_stmt,
                    ..
                } => {
                    Self::collect_decl_names(std::slice::from_ref(then_stmt), out);
                    if let Some(e) = else_stmt {
                        Self::collect_decl_names(std::slice::from_ref(e), out);
                    }
                }
                StatementKind::Case { items, .. } => {
                    for it in items {
                        Self::collect_decl_names(std::slice::from_ref(&it.stmt), out);
                    }
                }
                StatementKind::For { body, .. }
                | StatementKind::While { body, .. }
                | StatementKind::Repeat { body, .. }
                | StatementKind::Foreach { body, .. } => {
                    Self::collect_decl_names(std::slice::from_ref(body), out)
                }
                _ => {}
            }
        }
    }

    pub(super) fn stmts_are_pure(&mut self, stmts: &[Statement], locals: &HashSet<String>) -> bool {
        stmts.iter().all(|st| self.stmt_is_pure(st, locals))
    }

    pub(super) fn stmt_is_pure(&mut self, st: &Statement, locals: &HashSet<String>) -> bool {
        match &st.kind {
            // A declaration-owned static can be written by this call;
            // treating it as a per-call local hides observable side effects.
            StatementKind::VarDecl {
                lifetime: Some(crate::ast::types::Lifetime::Static),
                ..
            } => false,
            StatementKind::Null
            | StatementKind::Import(_)
            | StatementKind::VarDecl { .. }
            | StatementKind::ParamDecl { .. } => true,
            StatementKind::Break | StatementKind::Continue => true,
            StatementKind::Return(e) => e.as_ref().is_none_or(|e| self.expr_is_pure(e, locals)),
            StatementKind::BlockingAssign { lvalue, rvalue } => {
                Self::lvalue_is_local(lvalue, locals)
                    && self.expr_is_pure(lvalue, locals)
                    && self.expr_is_pure(rvalue, locals)
            }
            StatementKind::SeqBlock { stmts, .. } => self.stmts_are_pure(stmts, locals),
            StatementKind::If {
                condition,
                then_stmt,
                else_stmt,
                ..
            } => {
                self.expr_is_pure(condition, locals)
                    && self.stmt_is_pure(then_stmt, locals)
                    && else_stmt
                        .as_ref()
                        .is_none_or(|e| self.stmt_is_pure(e, locals))
            }
            StatementKind::Case { expr, items, .. } => {
                self.expr_is_pure(expr, locals)
                    && items.iter().all(|it| {
                        it.patterns.iter().all(|e| self.expr_is_pure(e, locals))
                            && self.stmt_is_pure(&it.stmt, locals)
                    })
            }
            StatementKind::For {
                condition,
                step,
                body,
                ..
            } => {
                condition
                    .as_ref()
                    .is_none_or(|c| self.expr_is_pure(c, locals))
                    && step.iter().all(|e| self.expr_is_pure(e, locals))
                    && self.stmt_is_pure(body, locals)
            }
            StatementKind::While { condition, body }
            | StatementKind::DoWhile { condition, body } => {
                self.expr_is_pure(condition, locals) && self.stmt_is_pure(body, locals)
            }
            StatementKind::Repeat { count, body } => {
                self.expr_is_pure(count, locals) && self.stmt_is_pure(body, locals)
            }
            // Everything else — timing, tasks, assertions, forks, triggers,
            // nonblocking assigns — is either observable or not understood.
            _ => false,
        }
    }

    /// A write is safe only when its ultimate base name is declared inside the
    /// function. `a.b[i]` is judged by `a`.
    pub(super) fn lvalue_is_local(lv: &Expression, locals: &HashSet<String>) -> bool {
        match &lv.kind {
            ExprKind::Ident(h) => h.path.len() == 1 && locals.contains(&h.path[0].name.name),
            ExprKind::Index { expr, .. } => {
                Self::lvalue_is_local(expr, locals)
             },
            ExprKind::MemberAccess(bx_member_access15) => {let expr = &bx_member_access15.expr;
                Self::lvalue_is_local(expr, locals)
             }
            ExprKind::Paren(e) => Self::lvalue_is_local(e, locals),
            _ => false,
        }
    }

    pub(super) fn expr_is_pure(&mut self, e: &Expression, locals: &HashSet<String>) -> bool {
        match &e.kind {
            ExprKind::Number(_) | ExprKind::StringLiteral(_) | ExprKind::Ident(_) => true,
            ExprKind::Paren(x) | ExprKind::Unary { operand: x, .. } => self.expr_is_pure(x, locals),
            ExprKind::Binary { left, right, .. } => {
                self.expr_is_pure(left, locals) && self.expr_is_pure(right, locals)
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                self.expr_is_pure(condition, locals)
                    && self.expr_is_pure(then_expr, locals)
                    && self.expr_is_pure(else_expr, locals)
            }
            ExprKind::Concatenation(xs) => xs.iter().all(|x| self.expr_is_pure(x, locals)),
            ExprKind::Replication(bx_replication) => {let (count, exprs) = (&bx_replication.count, &bx_replication.exprs);
                self.expr_is_pure(count, locals)
                    && exprs.iter().all(|x| self.expr_is_pure(x, locals))
            }
            ExprKind::Index { expr, index } => {
                self.expr_is_pure(expr, locals) && self.expr_is_pure(index, locals)
            }
            ExprKind::MemberAccess(bx_member_access16) => { let expr = &bx_member_access16.expr; self.expr_is_pure(expr, locals) },
            // A nested call is fine only if it is itself pure. A system call
            // ($display, $random, $time) never is.
            ExprKind::Call(bx_call) => {let (func, args) = (&bx_call.func, &bx_call.args);
                let Some(fname) = Self::call_target_name(func) else {
                    return false;
                };
                args.iter().all(|a| self.expr_is_pure(a, locals)) && self.fn_is_pure(&fname)
            }
            _ => false,
        }
    }

    /// Name of a pure, module-scope function this expression calls directly,
    /// if it is one. Parentheses are transparent.
    pub(super) fn pure_call_name(&mut self, e: &Expression) -> Option<String> {
        let ExprKind::Call(bx_call1) = &Self::peel_parens(e).kind else {
            return None;
        };let func = &bx_call1.func;
        let name = Self::call_target_name(func)?;
        self.fn_is_pure(&name).then_some(name)
    }

    /// Does `v` absorb the other operand of this op? `0` absorbs `&`, all-ones
    /// absorbs `|` — in both cases for EVERY value the other side could take,
    /// X and Z included (`0 & x` is 0, `1 | x` is 1). X or Z anywhere in the
    /// mask itself disqualifies it. Limited to <=64 bits, the width at which
    /// `raw_bits` sees every bit.
    pub(super) fn absorbs_operand(v: &Value, want_ones: bool) -> bool {
        if v.width == 0 || v.width > 64 {
            return false;
        }
        let (bits, xz) = v.raw_bits();
        if xz != 0 {
            return false;
        }
        let mask = if v.width == 64 {
            u64::MAX
        } else {
            (1u64 << v.width) - 1
        };
        if want_ones {
            bits & mask == mask
        } else {
            bits & mask == 0
        }
    }

    /// Strip redundant parentheses so a wrapped call is still recognised.
    pub(super) fn peel_parens(e: &Expression) -> &Expression {
        let mut cur = e;
        while let ExprKind::Paren(inner) = &cur.kind {
            cur = inner;
        }
        cur
    }

    /// Bare, unqualified name of a call target; `None` for anything dotted or
    /// computed, which this analysis does not attempt to resolve.
    pub(super) fn call_target_name(name: &Expression) -> Option<String> {
        match &name.kind {
            ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
                Some(h.path[0].name.name.clone())
            }
            _ => None,
        }
    }
}

#[cfg(test)]
#[path = "struct_pattern_scratch_tests.rs"]
mod struct_pattern_scratch_tests;
