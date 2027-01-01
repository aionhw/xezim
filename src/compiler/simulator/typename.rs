//! IEEE 1800-2017 §20.6.1 `$typename`: the text naming the type of a data
//! type or of an expression.
//!
//! Declared types render as the reference simulator spells them: a 4-state
//! vector is `reg` (`logic [7:0]` reads `reg[7:0]`), but `logic` once it has
//! more than one packed or unpacked dimension, or is a member of a packed
//! aggregate; packed and unpacked ranges follow the keyword with no space.
//! Equivalent packed vector types expanded from typedefs list the outer
//! ranges before the typedef's own ranges. Unpacked ones come after a `$` (`int$[0:1]`,
//! `int$[]` for a queue or dynamic array, `int$[string]` for an associative
//! one). An integer atom is named by its keyword alone (`int unsigned` reads
//! `int`).
//!
//! An integral EXPRESSION (§11.6, §11.8.1) names its self-determined type:
//! the type of the first operand whose width, signedness and 2-/4-state
//! the result keeps (`i + 1` is `int`, `1 + i` the literal's `bit
//! signed[31:0]`), else `bit`/`reg` with the result's sign and range.

use super::*;
use crate::ast::types::{
    IntegerAtomType as A, IntegerVectorType as V, PackedDimension, RealType, Signing, SimpleType,
    StructUnionKind, TypeName, UnpackedDimension,
};

/// The self-determined type of an integral expression: width, signedness,
/// 2-/4-state, and the declared type's text when the value keeps it.
#[derive(Debug, Clone)]
pub(super) struct TnType {
    width: u32,
    signed: bool,
    four: bool,
    name: Option<String>,
}

impl TnType {
    pub(super) fn integral_geometry(&self) -> Option<(u32, bool, bool)> {
        (!self.is_string()).then_some((self.width, self.signed, self.four))
    }

    fn generic(width: u32, signed: bool, four: bool) -> Self {
        TnType {
            width,
            signed,
            four,
            name: None,
        }
    }

    fn named(width: u32, signed: bool, four: bool, name: &str) -> Self {
        TnType {
            width,
            signed,
            four,
            name: Some(name.to_string()),
        }
    }

    /// §11.6.1 / §11.8.1: a context-determined operator's result — the wider
    /// width, signed only when every operand is, 4-state when any is. It keeps
    /// the type of the FIRST operand that has exactly those facts (an unnamed
    /// literal included: `1 + i` stays `bit signed[31:0]`).
    fn merge(ops: &[&TnType], extra_four: bool) -> Self {
        let width = ops.iter().map(|t| t.width).max().unwrap_or(1);
        let signed = ops.iter().all(|t| t.signed);
        let four = extra_four || ops.iter().any(|t| t.four);
        let name = ops
            .iter()
            .find(|t| t.width == width && t.signed == signed && t.four == four)
            .and_then(|t| t.name.clone());
        TnType {
            width,
            signed,
            four,
            name,
        }
    }

    /// §11.4.2: `/`, `%` and `**` can yield x (a zero divisor, `0 ** -1`),
    /// so the result is 4-state; an `int` becomes `integer`, any other
    /// 2-state type loses its name.
    fn forced_four(self) -> Self {
        if self.four {
            return self;
        }
        let name = match self.name.as_deref() {
            Some("int") => Some("integer".into()),
            Some("int unsigned") => Some("integer unsigned".into()),
            _ => None,
        };
        TnType {
            four: true,
            name,
            ..self
        }
    }

    fn unsized_string() -> Self {
        TnType::named(0, false, false, "string")
    }

    fn is_string(&self) -> bool {
        self.width == 0 && self.name.as_deref() == Some("string")
    }

    pub(super) fn render(&self) -> String {
        if let Some(n) = &self.name {
            return n.clone();
        }
        let mut s = String::from(if self.four { "reg" } else { "bit" });
        if self.signed {
            s.push_str(" signed");
        }
        if self.width > 1 {
            s.push_str(&format!("[{}:0]", self.width - 1));
        }
        s
    }
}

/// One unpacked dimension of a declared type, as `$typename` writes it.
#[derive(Debug, Clone)]
pub(super) enum TnDim {
    Fixed(i64, i64),
    /// A dynamic array: `[]`.
    Unsized,
    Queue(Option<i64>),
    /// An associative array, by its index type: `[string]`.
    Assoc(String),
}

/// The declared type a `$typename` operand names: the type, the unpacked
/// dimensions still unselected (outermost first), whether it is a member of
/// a packed aggregate (keeps `logic`), and the selects past the unpacked
/// dimensions (bit or part selects of the vector).
struct TnOperand {
    dt: DataType,
    dims: Vec<TnDim>,
    packed_member: bool,
    vec_selects: Vec<Expression>,
}

impl Simulator {
    /// §20.6.1 `$typename` text of a data type with no unpacked dimensions
    /// of its own: a typedef resolves to its definition, a struct/enum
    /// typedef keeps its scoped name.
    pub(super) fn typename_of_dt(&self, dt: &DataType) -> String {
        self.tn_base_text(dt, false)
            .unwrap_or_else(|| "logic".to_string())
    }

    /// `$typename(T)` of a TYPEDEF name: its definition with the typedef's
    /// own unpacked dimensions (`typedef byte q_t[$]` reads `byte$[]`).
    pub(super) fn typename_of_typedef_name(&self, tdn: &str) -> Option<String> {
        let target = self.lookup_typedef_target(tdn)?;
        let base = match &target {
            DataType::Struct(_) | DataType::Enum(_) => {
                self.tn_named_aggregate(&target, &Self::tn_type_name(tdn))
            }
            _ => self.tn_base_text(&target, false),
        }?;
        if tdn.contains("::") {
            let dims = self
                .module
                .typedef_unpacked_dims
                .get(tdn)
                .map(|d| self.tn_dims_of(d))
                .unwrap_or_default();
            return Some(self.tn_with_dims(base, &target, &dims));
        }
        let ctx = self.class_context_stack.last().cloned().flatten();
        let dims = Self::typedef_dims_via_tables(&self.module, ctx.as_deref().unwrap_or(""), tdn)
            .map(|d| self.tn_dims_of(&d))
            .unwrap_or_default();
        Some(self.tn_with_dims(base, &target, &dims))
    }

    /// A `TypeName` for the `::`-joined spelling `n` (`pk::t`).
    fn tn_type_name(n: &str) -> TypeName {
        let span = crate::ast::Span::dummy();
        let ident = |s: &str| crate::ast::Identifier {
            name: s.to_string(),
            span,
        };
        let mut parts: Vec<&str> = n.split("::").collect();
        let leaf = parts.pop().unwrap_or(n);
        TypeName {
            scopes: parts
                .into_iter()
                .map(|p| crate::ast::types::TypeScope {
                    name: ident(p),
                    type_args: Vec::new(),
                })
                .collect(),
            name: ident(leaf),
            span,
            bound: Default::default(),
        }
    }

    /// §20.6.1: `$typename(pk::t)` — a package-scoped TYPE operand, which
    /// parses as a two-segment name (or a member access).
    pub(super) fn typename_scoped_type(&self, arg: &Expression) -> Option<String> {
        let (pkg, leaf) = match &arg.kind {
            ExprKind::Ident(h)
                if h.root.is_none()
                    && h.path.len() == 2
                    && h.path.iter().all(|s| s.selects.is_empty()) =>
            {
                (h.path[0].name.name.as_str(), h.path[1].name.name.as_str())
            }
            ExprKind::MemberAccess(bx_member_access) => { let (expr, member) = (&bx_member_access.expr, &bx_member_access.member); match &expr.kind {
                ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
                    (h.path[0].name.name.as_str(), member.name.as_str())
                }
                _ => return None,
            } },
            _ => return None,
        };
        if !self.module.packages.contains(pkg) {
            return None;
        }
        let key = format!("{}::{}", pkg, leaf);
        if !self.module.typedef_types.contains_key(&key) {
            return None;
        }
        self.typename_of_typedef_name(&key)
    }

    /// Append the unpacked dimensions, innermost first, after `$` (a
    /// `string` element takes no `$`). More than one unpacked dimension
    /// turns a `reg` element into `logic`.
    fn tn_with_dims(&self, base: String, elem: &DataType, dims: &[TnDim]) -> String {
        if dims.is_empty() {
            return base;
        }
        let mut s = if dims.len() > 1 {
            self.tn_base_text(elem, true).unwrap_or(base)
        } else {
            base
        };
        let is_string = matches!(
            self.resolve_dt_ref(elem),
            DataType::Simple {
                kind: SimpleType::String,
                ..
            }
        );
        if !is_string {
            s.push('$');
        }
        for d in dims {
            match d {
                TnDim::Fixed(l, r) => s.push_str(&format!("[{}:{}]", l, r)),
                TnDim::Queue(None) => s.push_str("[$]"),
                TnDim::Queue(Some(max)) => s.push_str(&format!("[$:{max}]")),
                TnDim::Unsized => s.push_str("[]"),
                TnDim::Assoc(k) => s.push_str(&format!("[{}]", k)),
            }
        }
        s
    }

    fn tn_const(&self, e: &Expression) -> Option<i64> {
        crate::elaborate::const_eval_i64_with_params(e, Some(&self.module.parameters))
    }

    /// The `$typename` form of declared unpacked dimensions.
    fn tn_dims_of(&self, dims: &[UnpackedDimension]) -> Vec<TnDim> {
        dims.iter()
            .map(|d| match d {
                UnpackedDimension::Range { left, right, .. } => {
                    match (self.tn_const(left), self.tn_const(right)) {
                        (Some(l), Some(r)) => TnDim::Fixed(l, r),
                        _ => TnDim::Unsized,
                    }
                }
                UnpackedDimension::Expression { expr, .. } => match self.tn_const(expr) {
                    Some(n) => TnDim::Fixed(0, n - 1),
                    None => TnDim::Unsized,
                },
                UnpackedDimension::Unsized(_) => TnDim::Unsized,
                UnpackedDimension::Queue { max_size, .. } => {
                    TnDim::Queue(max_size.as_deref().and_then(|e| self.tn_const(e)))
                }
                UnpackedDimension::Associative { data_type, .. } => TnDim::Assoc(
                    data_type
                        .as_deref()
                        .and_then(|k| self.tn_base_text(k, false))
                        .unwrap_or_else(|| "*".to_string()),
                ),
            })
            .collect()
    }

    /// The text of a type with no unpacked dimensions; `logic_kw` keeps a
    /// 4-state vector `logic` (see the module notes). `None` for a class or
    /// an anonymous aggregate, which other paths name.
    fn tn_base_text(&self, dt: &DataType, logic_kw: bool) -> Option<String> {
        match dt {
            DataType::TypeReference {
                name, dimensions, ..
            } => {
                let n = name.name.name.as_str();
                if self.module.interfaces.contains(n) {
                    return Some(format!("virtual {}", n));
                }
                if name.scopes.is_empty() && self.module.classes.contains_key(n) {
                    return None;
                }
                let target = if name.scopes.is_empty() {
                    self.lookup_typedef_target(n)
                } else {
                    self.module.typedef_types.get(&name.qualified()).cloned()
                }?;
                let expanded_vector = !dimensions.is_empty()
                    && matches!(self.resolve_dt_ref(&target), DataType::IntegerVector { .. });
                let mut s = match &target {
                    DataType::Struct(_) | DataType::Enum(_) => {
                        self.tn_named_aggregate(&target, name)
                    }
                    _ => self.tn_base_text(&target, logic_kw || expanded_vector),
                }?;
                // §20.6.1: the equivalent built-in vector has the dimensions
                // written on the type name outside the typedef's own shape.
                if expanded_vector {
                    let tail = s.split_off(s.find('[').unwrap_or(s.len()));
                    for dim in dimensions {
                        let PackedDimension::Range { left, right, .. } = dim else {
                            return None;
                        };
                        s.push_str(&format!("[{}:{}]", self.tn_const(left)?, self.tn_const(right)?));
                    }
                    s.push_str(&tail);
                    return Some(s);
                }
                for d in dimensions.iter().rev() {
                    if let PackedDimension::Range { left, right, .. } = d
                        && let (Some(l), Some(r)) = (self.tn_const(left), self.tn_const(right))
                    {
                        s.push_str(&format!("[{}:{}]", l, r));
                    }
                }
                Some(s)
            }
            DataType::IntegerVector {
                kind,
                signing,
                dimensions,
                ..
            } => {
                let kw = match kind {
                    V::Bit => "bit",
                    _ if logic_kw || dimensions.len() > 1 => "logic",
                    _ => "reg",
                };
                let mut s = kw.to_string();
                if matches!(signing, Some(Signing::Signed)) {
                    s.push_str(" signed");
                }
                for d in dimensions {
                    if let PackedDimension::Range { left, right, .. } = d {
                        match (self.tn_const(left), self.tn_const(right)) {
                            (Some(l), Some(r)) => s.push_str(&format!("[{}:{}]", l, r)),
                            _ => return Some(kw.to_string()),
                        }
                    }
                }
                Some(s)
            }
            DataType::IntegerAtom { kind, signing, .. } => {
                let base = match kind {
                    A::Byte => "byte",
                    A::ShortInt => "shortint",
                    A::Int => "int",
                    A::LongInt => "longint",
                    A::Integer => "integer",
                    A::Time => "time",
                };
                let modifier = match signing {
                    Some(Signing::Unsigned) if !matches!(kind, A::Time) => " unsigned",
                    Some(Signing::Signed) if matches!(kind, A::Time) => " signed",
                    _ => "",
                };
                Some(format!("{base}{modifier}"))
            }
            DataType::Real { kind, .. } => Some(
                match kind {
                    RealType::ShortReal => "shortreal",
                    // §6.12: `realtime` is `real`.
                    RealType::Real | RealType::RealTime => "real",
                }
                .to_string(),
            ),
            DataType::Simple { kind, .. } => Some(
                match kind {
                    SimpleType::String => "string",
                    SimpleType::Chandle => "chandle",
                    SimpleType::Event => "event",
                }
                .to_string(),
            ),
            DataType::Implicit { .. } => Some("logic".to_string()),
            // §25.9: a virtual interface renders as it is declared, the
            // modport before the parameter values (`virtual pbus_if.m
            // #(16)`). Positional values are evaluated; a named one keeps
            // its `.NAME(...)`.
            DataType::Interface {
                name,
                modport,
                type_args,
                ..
            } => {
                let mut s = format!("virtual {}", name.name);
                if let Some(mp) = modport {
                    s.push('.');
                    s.push_str(&mp.name);
                }
                if !type_args.is_empty() {
                    let render = |e: &Expression| {
                        self.tn_const(e)
                            .map(|v| v.to_string())
                            .unwrap_or_else(|| "?".to_string())
                    };
                    let parts: Vec<String> = type_args
                        .iter()
                        .map(|a| match &a.kind {
                            ExprKind::NamedArg(bx_named_arg) => { let (name, expr) = (&bx_named_arg.name, &bx_named_arg.expr); format!(
                                ".{}({})",
                                name.name,
                                expr.as_deref().map(render).unwrap_or_default()
                            ) },
                            _ => render(a),
                        })
                        .collect();
                    s.push_str(&format!(" #({})", parts.join(", ")));
                }
                Some(s)
            }
            DataType::Struct(su) => {
                let (cn, tn, extra_dims) = self.class_typedef_of_struct(su)?;
                let mut s = self.tn_named_aggregate(
                    dt,
                    &Self::tn_type_name(&format!("{cn}::{tn}")),
                )?;
                for d in su.dimensions[..extra_dims].iter().rev() {
                    if let PackedDimension::Range { left, right, .. } = d
                        && let (Some(l), Some(r)) = (self.tn_const(left), self.tn_const(right))
                    {
                        s.push_str(&format!("[{}:{}]", l, r));
                    }
                }
                Some(s)
            }
            DataType::Enum(_) | DataType::Void(_) => None,
        }
    }

    /// §20.6.1 (#1753): recover the class typedef name of a packed struct/union
    /// member that `inline_class_member_typedefs` expanded in `typedef_targets`,
    /// so `$typename` prints the typedef name as before.
    fn class_typedef_of_struct(
        &self,
        su: &crate::ast::types::StructUnionType,
    ) -> Option<(String, String, usize)> {
        let matches_cand = |cand: &crate::ast::types::StructUnionType| -> Option<usize> {
            if cand.span == su.span
                && cand.kind == su.kind
                && cand.packed == su.packed
                && cand.members.len() == su.members.len()
                && su.dimensions.len() >= cand.dimensions.len()
                && cand.members.iter().zip(su.members.iter()).all(|(a, b)| {
                    a.declarators.len() == b.declarators.len()
                        && a.declarators
                            .iter()
                            .zip(b.declarators.iter())
                            .all(|(da, db)| da.name.name == db.name.name)
                })
            {
                Some(su.dimensions.len() - cand.dimensions.len())
            } else {
                None
            }
        };
        if let Some(Some(ctx)) = self.class_context_stack.last() {
            let mut cur = Some(ctx.as_str());
            let mut depth = 0usize;
            while let Some(cn) = cur {
                if depth >= 64 {
                    break;
                }
                depth += 1;
                let Some(cd) = self.module.classes.get(cn) else {
                    break;
                };
                let mut names: Vec<&String> = cd.typedef_targets.keys().collect();
                names.sort();
                for tn in names {
                    if let Some(DataType::Struct(cand)) = cd.typedef_targets.get(tn)
                        && let Some(extra) = matches_cand(cand)
                    {
                        return Some((cn.to_string(), tn.clone(), extra));
                    }
                }
                cur = cd.extends.as_deref();
            }
        }
        let mut classes: Vec<&String> = self.module.classes.keys().collect();
        classes.sort();
        for cn in classes {
            let Some(cd) = self.module.classes.get(cn) else {
                continue;
            };
            let mut names: Vec<&String> = cd.typedef_targets.keys().collect();
            names.sort();
            for tn in names {
                if let Some(DataType::Struct(cand)) = cd.typedef_targets.get(tn)
                    && let Some(extra) = matches_cand(cand)
                {
                    return Some((cn.clone(), tn.clone(), extra));
                }
            }
        }
        None
    }

    /// §20.6.1: a struct, union or enum typedef is named with its scope —
    /// `struct pk::s_t` for a package typedef, `struct top.s_t` for one
    /// declared in a module — after `packed` / the enum's base type.
    fn tn_named_aggregate(&self, target: &DataType, name: &TypeName) -> Option<String> {
        let n = name.name.name.as_str();
        let scoped = if !name.scopes.is_empty() {
            name.qualified()
        } else if let Some((owner, _)) = n.split_once("::")
            && self.module.typedef_types.contains_key(n)
            && (self.module.packages.contains(owner) || self.module.classes.contains_key(owner))
            // §20.6.1: elaboration can add an owner without changing the
            // identifier's span. An escaped token still spans its backslash.
            && (name.name.span.end - name.name.span.start) as usize != n.len() + 1
        {
            n.to_string()
        } else {
            let suffix = format!("::{}", n);
            let mut pk: Vec<&String> = self
                .module
                .typedef_types
                .keys()
                .filter(|k| {
                    k.ends_with(&suffix)
                        && self.module.packages.contains(&k[..k.len() - suffix.len()])
                })
                .collect();
            pk.sort();
            let mut owner: Vec<&String> = self
                .module
                .classes
                .iter()
                .filter(|(_, cd)| cd.typedef_targets.contains_key(n))
                .map(|(c, _)| c)
                .collect();
            owner.sort();
            match (pk.first(), owner.first()) {
                (Some(k), _) => k.to_string(),
                // A class-scope typedef: `C::t`.
                (None, Some(c)) => format!("{}::{}", c, n),
                (None, None) => format!("{}.{}", self.module.name, n),
            }
        };
        match target {
            DataType::Struct(su) => {
                let kw = match su.kind {
                    StructUnionKind::Struct => "struct",
                    _ => "union",
                };
                let packed = if su.packed { " packed" } else { "" };
                let mut fields = String::new();
                for member in &su.members {
                    let ty = self.tn_base_text(&member.data_type, true)?;
                    for decl in &member.declarators {
                        let dims = self.tn_dims_of(&decl.dimensions);
                        let text = self.tn_with_dims(ty.clone(), &member.data_type, &dims);
                        fields.push_str(&format!("{text} {};", decl.name.name));
                    }
                }
                Some(format!("{kw}{packed}{{{fields}}}{scoped}"))
            }
            DataType::Enum(et) => {
                let (width, signed) = match et.base_type.as_deref() {
                    Some(base) => {
                        let t = self.tn_type_of_dt(base, true)?;
                        (t.width, t.signed)
                    }
                    None => (32, true),
                };
                let members = self.enum_members_named(&name.qualified())?;
                let sign = if signed { "s" } else { "" };
                let values = members
                    .iter()
                    .map(|(id, bits)| format!("{id}={width}'{sign}d{bits}"))
                    .collect::<Vec<_>>()
                    .join(",");
                Some(format!("enum{{{values}}}{scoped}"))
            }
            _ => None,
        }
    }

    /// The integral type facts of a declared type; `logic_kw` as for
    /// [`tn_base_text`]. An enum reads as its base type.
    fn tn_type_of_dt(&self, dt: &DataType, logic_kw: bool) -> Option<TnType> {
        let mut t = self.tn_type_of_resolved(dt, logic_kw)?;
        // §20.6.1, §7.4.1: packed dimensions written on a typedef name
        // (`lane_t [0:1]`) make a packed array of the typedef's type.
        if let DataType::TypeReference { dimensions, .. } = dt
            && !dimensions.is_empty()
        {
            let mut w = t.width as u64;
            for d in dimensions {
                if let PackedDimension::Range { left, right, .. } = d {
                    let (l, r) = (self.tn_const(left)?, self.tn_const(right)?);
                    w *= (l - r).unsigned_abs() + 1;
                }
            }
            t.width = u32::try_from(w).ok()?;
            t.name = self.tn_base_text(dt, logic_kw);
        }
        Some(t)
    }

    fn tn_type_of_resolved(&self, dt: &DataType, logic_kw: bool) -> Option<TnType> {
        let cur = self.resolve_dt_ref(dt);
        match cur {
            DataType::IntegerAtom { kind, signing, .. } => {
                let (w, four) = match kind {
                    A::Byte => (8, false),
                    A::ShortInt => (16, false),
                    A::Int => (32, false),
                    A::LongInt => (64, false),
                    A::Integer => (32, true),
                    A::Time => (64, true),
                };
                let signed =
                    !matches!(signing, Some(Signing::Unsigned)) && !matches!(kind, A::Time);
                Some(TnType {
                    width: w,
                    signed,
                    four,
                    name: self.tn_base_text(cur, logic_kw),
                })
            }
            DataType::IntegerVector {
                kind,
                signing,
                dimensions,
                ..
            } => {
                let mut w: u64 = 1;
                for d in dimensions {
                    if let PackedDimension::Range { left, right, .. } = d {
                        let l = self.tn_const(left)?;
                        let r = self.tn_const(right)?;
                        w *= (l - r).unsigned_abs() + 1;
                    }
                }
                Some(TnType {
                    width: w as u32,
                    signed: matches!(signing, Some(Signing::Signed)),
                    four: !matches!(kind, V::Bit),
                    name: self.tn_base_text(cur, logic_kw),
                })
            }
            DataType::Enum(et) => match et.base_type.as_deref() {
                Some(b) => self.tn_type_of_dt(b, false),
                None => Some(TnType::named(32, true, false, "int")),
            },
            DataType::Simple {
                kind: SimpleType::String,
                ..
            } => Some(TnType::unsized_string()),
            _ => None,
        }
    }

    /// The unpacked dimensions of the design or block variable `h` names
    /// (declared `dt`), outermost first: a typedef's own dims, else the
    /// registered fixed, queue, dynamic or associative shape.
    fn tn_var_dims(&self, h: &HierarchicalIdentifier, dt: &DataType) -> Vec<TnDim> {
        if let DataType::TypeReference { name, .. } = dt {
            let ctx = self.class_context_stack.last().cloned().flatten();
            if let Some(d) = Self::typedef_dims_via_tables(
                &self.module,
                ctx.as_deref().unwrap_or(""),
                &name.name.name,
            )
            .filter(|d| !d.is_empty())
            {
                return self.tn_dims_of(&d);
            }
        }
        let resolved = self.resolve_hier_name(h);
        self.tn_store_dims(resolved.split('[').next().unwrap_or(&resolved))
    }

    /// The registered fixed, queue, dynamic or associative shape of the
    /// store `base`.
    fn tn_store_dims(&self, base: &str) -> Vec<TnDim> {
        if let Some(d) = self.unpacked_decl_dims_opt(base) {
            return d.iter().map(|&(l, r)| TnDim::Fixed(l, r)).collect();
        }
        if self.has_queue_var(base) {
            return vec![TnDim::Queue(
                self.queue_max_size_for(base).map(|n| i64::from(n) - 1),
            )];
        }
        if self.has_dynamic_array(base) {
            return vec![TnDim::Unsized];
        }
        if let Some(string_keyed) = self.assoc_string_keyed_opt(base) {
            let key = if string_keyed {
                "string".to_string()
            } else {
                self.module
                    .assoc_key_type_names
                    .get(base)
                    .cloned()
                    .unwrap_or_else(|| "int".to_string())
            };
            return vec![TnDim::Assoc(key)];
        }
        Vec::new()
    }

    /// §6.20.2, §23.10, §26.3: find the declaration in the active instance
    /// or in its imported package. The value supplies the final width only
    /// when the declaration specifies signing without a range.
    fn tn_parameter(&self, path: &str, qualified: bool) -> Option<TnOperand> {
        // §20.6.1: a class value parameter has the type in its own
        // declaration, including when it is read from a static method.
        let class_param = |class: &str, name: &str| {
            // An array or collection property is an operand of its own.
            if self.tn_class_array_prop(class, name) {
                return None;
            }
            self.class_param_decl_type(class, name).map(|dt| TnOperand {
                dt,
                dims: Vec::new(),
                packed_member: true,
                vec_selects: Vec::new(),
            })
        };
        if qualified {
            let (pkg, leaf) = path.split_once('.')?;
            if !self.module.packages.contains(pkg) {
                return class_param(pkg, leaf);
            }
            return self.tn_parameter_decl(&format!("{pkg}::{leaf}"));
        }
        let types = &self.module.param_decl_types;
        let has_type = |key: &str| {
            types.contains_key(key)
                || (self.module.unpacked_decl_dims.contains_key(key)
                    && self.module.parameters.contains_key(key))
        };
        let first = path.split('.').next()?;
        let base = self.method_local_base.last().copied().unwrap_or(0);
        if self
            .local_stack
            .get(base..)
            .unwrap_or_default()
            .iter()
            .rev()
            .any(|frame| frame.contains_key(first) || frame.contains_key(path))
            || self
                .class_context_stack
                .last()
                .and_then(Option::as_deref)
                .is_some_and(|class| {
                    self.class_property_decl_type(class, first).is_some()
                        || self.tn_class_array_prop(class, first)
                })
        {
            return None;
        }
        if !path.contains('.')
            && let Some(class) = self.class_context_stack.last().and_then(Option::as_deref)
            && let Some(op) = class_param(class, path)
        {
            return Some(op);
        }
        if self.query_root_decl_type(first).is_some() && !has_type(first) {
            return None;
        }
        let mut scope = self
            .name_resolve_hint
            .borrow()
            .clone()
            .or_else(|| self.process_scope_hint.get(&self.current_pid).cloned())
            .unwrap_or_default();
        let key = loop {
            let key = if scope.is_empty() {
                path.to_owned()
            } else {
                format!("{scope}.{path}")
            };
            if has_type(&key) {
                break key;
            }
            if self.module.var_decl_types.contains_key(&key)
                || self.module.typedef_types.contains_key(&key)
                || self.var_typedef_types.contains_key(&key)
                || self.module.signals.get(&key).is_some_and(|s| !s.is_const)
            {
                return None;
            }
            if scope.is_empty() {
                if path.contains('.') {
                    return None;
                }
                let pkg = self.scope_import_pkg(path, &|p| has_type(&format!("{p}::{path}")))?;
                break format!("{pkg}::{path}");
            }
            scope.truncate(scope.rfind('.').unwrap_or(0));
        };
        self.tn_parameter_decl(&key)
    }

    fn tn_parameter_decl(&self, key: &str) -> Option<TnOperand> {
        let mut dt = self.module.param_decl_types
            .get(key)
            .or_else(|| {
                self.module.unpacked_decl_dims.get(key)?;
                self.module.parameters.get(key)?;
                self.module.var_decl_types.get(key)
            })?
            .clone();
        if let DataType::Implicit {
            signing,
            dimensions,
            span,
        } = dt
        {
            let dimensions = if dimensions.is_empty() {
                let width = self.module.parameters.get(key)?.width.max(1);
                vec![PackedDimension::Range {
                    left: Box::new(Self::int_lit_expr(i64::from(width) - 1, span)),
                    right: Box::new(Self::int_lit_expr(0, span)),
                    span,
                }]
            } else {
                dimensions
            };
            dt = DataType::IntegerVector {
                kind: V::Logic,
                signing,
                dimensions,
                span,
            };
        }
        let dims = self
            .module
            .unpacked_decl_dims
            .get(key)
            .into_iter()
            .flatten()
            .map(|&(l, r)| TnDim::Fixed(l, r))
            .collect();
        Some(TnOperand {
            dt,
            dims,
            packed_member: true,
            vec_selects: Vec::new(),
        })
    }

    fn tn_parameter_operand(&self, e: &Expression, qualified: bool) -> Option<TnOperand> {
        match &e.kind {
            ExprKind::Paren(inner) => self.tn_parameter_operand(inner, qualified),
            ExprKind::Index { expr, index } => {
                let mut op = self.tn_parameter_operand(expr, qualified)?;
                Self::tn_select(&mut op, index);
                Some(op)
            }
            ExprKind::Ident(h) if h.root.is_none() => {
                let (last, owners) = h.path.split_last()?;
                if owners.iter().any(|s| !s.selects.is_empty()) {
                    return None;
                }
                let path = h
                    .path
                    .iter()
                    .map(|s| s.name.name.as_str())
                    .collect::<Vec<_>>()
                    .join(".");
                let mut op = self.tn_parameter(&path, qualified)?;
                for index in &last.selects {
                    Self::tn_select(&mut op, index);
                }
                Some(op)
            }
            ExprKind::MemberAccess(_bx_member_access1) => {
                let path = crate::compiler::packed_assignment_pattern_plan::scoped_name_key(e)?;
                self.tn_parameter(&path.replace("::", "."), qualified)
            }
            _ => None,
        }
    }

    /// Resolve a `$typename` operand naming a variable, a class property, a
    /// struct member or an element of one of those to its declared type.
    fn tn_operand(&mut self, e: &Expression) -> Option<TnOperand> {
        match &e.kind {
            ExprKind::Paren(inner) => self.tn_operand(inner),
            ExprKind::Ident(h) if h.root.is_none() => {
                let (last, owners) = h.path.split_last()?;
                if owners.iter().any(|s| !s.selects.is_empty()) {
                    return None;
                }
                let name = last.name.name.as_str();
                // The operand without its trailing selects.
                let whole = if last.selects.is_empty() {
                    std::borrow::Cow::Borrowed(e)
                } else {
                    let mut bare = h.clone();
                    bare.path.last_mut()?.selects.clear();
                    bare.cached_resolved_name = crate::ast::cache::NameCache::new();
                    bare.cached_signal_id = crate::ast::cache::SignalCache::new(None);
                    std::borrow::Cow::Owned(Expression::new(ExprKind::Ident(bare), e.span))
                };
                let own_class = (owners.is_empty() && !self.method_local_shadows(name))
                    .then(|| self.class_context_stack.last().cloned().flatten())
                    .flatten();
                let mut op = if let Some(op) =
                    own_class.and_then(|class| self.tn_class_store_operand(&whole, &class, name))
                {
                    op
                } else if owners.is_empty() {
                    let (dt, fixed, is_prop) = self.query_root_decl_type(name)?;
                    let dt = dt.into_owned();
                    let dims = if is_prop {
                        fixed.iter().map(|&(l, r)| TnDim::Fixed(l, r)).collect()
                    } else {
                        let mut bare = h.clone();
                        bare.path = vec![crate::ast::expr::HierPathSegment {
                            name: last.name.clone(),
                            selects: Vec::new(),
                            scoped: false,
                        }];
                        bare.cached_resolved_name = crate::ast::cache::NameCache::new();
                        bare.cached_signal_id = crate::ast::cache::SignalCache::new(None);
                        self.tn_var_dims(&bare, &dt)
                    };
                    TnOperand {
                        dt,
                        dims,
                        packed_member: false,
                        vec_selects: Vec::new(),
                    }
                } else {
                    let (first, rest) = owners.split_first()?;
                    let dt = match self.query_root_decl_type(&first.name.name) {
                        Some((dt, fixed, _)) if fixed.is_empty() => dt.into_owned(),
                        Some(_) => return None,
                        None => self.tn_class_root(&first.name.name)?,
                    };
                    let mut op = TnOperand {
                        dt,
                        dims: Vec::new(),
                        packed_member: false,
                        vec_selects: Vec::new(),
                    };
                    for seg in rest {
                        op = self.tn_member(op, &seg.name.name)?;
                    }
                    self.tn_member_of(op, name, &whole)?
                };
                if owners.is_empty() && !self.method_local_shadows(name)
                    && let Some(class) = self.class_context_stack.last().and_then(Option::as_deref)
                {
                    self.tn_specialize_property(&mut op.dt, class, name, &whole);
                }
                for s in &last.selects {
                    Self::tn_select(&mut op, s);
                }
                Some(op)
            }
            ExprKind::MemberAccess(bx_member_access2) => {let (expr, member) = (&bx_member_access2.expr, &bx_member_access2.member);
                let op = match self.tn_operand(expr) {
                    Some(op) => op,
                    None => TnOperand {
                        dt: self.tn_class_receiver(expr)?,
                        dims: Vec::new(),
                        packed_member: false,
                        vec_selects: Vec::new(),
                    },
                };
                self.tn_member_of(op, &member.name, e)
            }
            ExprKind::Index { expr, index } => {
                let mut op = self.tn_operand(expr)?;
                Self::tn_select(&mut op, index);
                Some(op)
            }
            _ => None,
        }
    }

    /// Select into `op`: an unpacked dimension first, then the vector.
    fn tn_select(op: &mut TnOperand, sel: &Expression) {
        if op.vec_selects.is_empty() && !op.dims.is_empty() {
            op.dims.remove(0);
        } else {
            op.vec_selects.push(sel.clone());
        }
    }

    /// Member `m` of the (fully selected) struct or class value `op`.
    fn tn_member(&self, op: TnOperand, m: &str) -> Option<TnOperand> {
        if !op.dims.is_empty() || !op.vec_selects.is_empty() {
            return None;
        }
        let packed = matches!(self.resolve_dt_ref(&op.dt), DataType::Struct(su) if su.packed);
        let (dt, fixed) = self.member_decl_type(&op.dt, m)?;
        Some(TnOperand {
            dt,
            dims: fixed.iter().map(|&(l, r)| TnDim::Fixed(l, r)).collect(),
            packed_member: packed || op.packed_member,
            vec_selects: Vec::new(),
        })
    }

    /// Member `m` of `op`; `e` is the whole member operand, whose store
    /// gives the shape that the declaration alone does not.
    fn tn_member_of(&mut self, op: TnOperand, m: &str, e: &Expression) -> Option<TnOperand> {
        let class = match &op.dt {
            DataType::TypeReference { name, .. }
                if op.dims.is_empty() && op.vec_selects.is_empty() =>
            {
                Some(name.name.name.clone())
            }
            _ => None,
        };
        let mut member = self.tn_member(op, m)
            .or_else(|| self.tn_class_store_operand(e, class.as_deref()?, m))?;
        if let Some(class) = class {
            self.tn_specialize_property(&mut member.dt, &class, m, e);
        }
        Some(member)
    }

    /// §8.25, §20.6.1: resolve the declaration without evaluating the
    /// receiver. A null handle still has a declared specialization.
    fn tn_specialize_property(&self, dt: &mut DataType, class: &str, prop: &str, e: &Expression) {
        if !matches!(dt, DataType::TypeReference { .. } | DataType::IntegerVector { .. })
            || !self.class_is_parameterized(class)
        {
            return;
        }
        let Some(cd) = self.module.classes.get(class) else { return };
        if !cd.property_types.contains_key(prop) {
            return;
        }
        let spec = match &e.kind {
            ExprKind::Ident(h) if h.path.len() == 2 => {
                let root = &h.path[0].name.name;
                if root == "this" {
                    self.lexical_value_spec()
                } else {
                    self.declared_class_spec(root, None).and_then(|(_, spec)| spec)
                        .or_else(|| self.resolve_typedef_spec(root))
                }
            }
            ExprKind::Ident(h) if h.path.len() == 1 => self.lexical_value_spec(),
            ExprKind::MemberAccess(access) => match &access.expr.kind {
                ExprKind::This => self.lexical_value_spec(),
                ExprKind::Ident(h) if h.path.len() == 1 =>
                    self.declared_class_spec(&h.path[0].name.name, None).and_then(|(_, spec)| spec),
                ExprKind::Specialization(_) => Self::extract_call_spec(e)
                    .map(|(_, sig)| (class.to_string(), self.canonicalize_spec_sig(class, &sig))),
                _ => None,
            },
            _ => None,
        };
        let Some((base, sig)) = spec.as_ref().filter(|(base, _)| base == class) else { return };
        if let Some(bound) = self.bind_type_params_in(dt, &|n| {
            cd.type_param_names.iter().any(|p| p == n)
                .then(|| self.resolve_type_param_with(n, &spec)).flatten()
        }) {
            *dt = bound;
        }
        if let DataType::IntegerVector { dimensions, .. } = dt
            && !dimensions.is_empty()
            && let Some(params) = self.class_param_table(base, sig, class)
        {
            for dim in dimensions {
                if let PackedDimension::Range { left, right, span } = dim
                    && let (Some(l), Some(r)) = (
                        super::elaborate::const_eval_i64_with_params(left, Some(&params)),
                        super::elaborate::const_eval_i64_with_params(right, Some(&params)),
                    )
                {
                    **left = Self::int_lit_expr(l, *span);
                    **right = Self::int_lit_expr(r, *span);
                }
            }
        }
    }

    /// Whether `class` declares or inherits `name` as a property with
    /// unpacked dimensions.
    fn tn_class_array_prop(&self, class: &str, name: &str) -> bool {
        let mut cur = Some(class);
        for _ in 0..64 {
            let Some(cd) = cur.and_then(|c| self.module.classes.get(c)) else {
                return false;
            };
            if cd.properties.contains_key(name) {
                return cd.queue_properties.contains_key(name)
                    || cd.assoc_properties.contains_key(name)
                    || cd.array_of_coll_properties.contains_key(name)
                    || cd.param_sized_props.contains_key(name)
                    || cd.prop_coll_shapes.contains_key(name)
                    || cd.array_properties.contains_key(name)
                    || cd.array_nd_properties.contains_key(name)
                    || cd.static_nd_arrays.contains_key(name)
                    || cd.static_fixed_arrays.iter().any(|(n, ..)| n == name)
                    || cd.static_collections.iter().any(|(n, ..)| n == name);
            }
            cur = cd.extends.as_deref();
        }
        false
    }

    /// §8.25, §20.6.1: the property `m` of class `class` that `e` names, when
    /// it is a queue, a dynamic or associative array, or an array sized by a
    /// class parameter. Its dimensions come from the store that `e` reaches.
    fn tn_class_store_operand(
        &mut self,
        e: &Expression,
        class: &str,
        m: &str,
    ) -> Option<TnOperand> {
        let mut cur = Some(class.split('#').next().unwrap_or(class));
        let mut dt = None;
        for _ in 0..64 {
            let cd = self.module.classes.get(cur?)?;
            if cd.properties.contains_key(m) {
                // An array of collections has no one-dimensional store.
                if cd.prop_coll_shapes.contains_key(m)
                    || self.class_property_decl_type(cur?, m).is_some()
                {
                    return None;
                }
                if let Some(key @ DataType::IntegerAtom { .. }) = cd.assoc_key_decl_types.get(m) {
                    return Some(TnOperand {
                        dt: cd.property_types.get(m)?.clone(),
                        dims: vec![TnDim::Assoc(self.tn_base_text(key, false)?)],
                        packed_member: false,
                        vec_selects: Vec::new(),
                    });
                }
                dt = cd.property_types.get(m).cloned();
                break;
            }
            cur = cd.extends.as_deref();
        }
        let dt = dt?;
        let store = match self.assoc_operand_name(e) {
            Some(name) => {
                // Without a recorded index type the text would be a guess.
                if self.assoc_string_keyed_opt(&name) != Some(true)
                    && !self.module.assoc_key_type_names.contains_key(&name)
                {
                    return None;
                }
                name
            }
            None => self.resolve_query_var_name(e)?.into_owned(),
        };
        let mut dims = self.tn_store_dims(&store);
        if dims.is_empty() {
            dims = self
                .foreach_dims(&store)?
                .into_iter()
                .map(|(l, r)| TnDim::Fixed(l, r))
                .collect();
        }
        Some(TnOperand {
            dt,
            dims,
            packed_member: false,
            vec_selects: Vec::new(),
        })
    }

    /// The class a member operand is selected from when `expr` is not a
    /// variable: `this`, `super`, or a class scope (`C::m`, `C#(3)::m`).
    fn tn_class_receiver(&self, expr: &Expression) -> Option<DataType> {
        match &expr.kind {
            ExprKind::Paren(inner) => self.tn_class_receiver(inner),
            ExprKind::This => self.tn_class_root("this"),
            ExprKind::Specialization(_) => self.tn_class_root(&Self::class_scope_chain(expr)?),
            ExprKind::Ident(h) if h.root.is_none() && h.path.len() == 1 => {
                self.tn_class_root(&h.path[0].name.name)
            }
            _ => None,
        }
    }

    /// The class that `name` stands for as the first part of an operand.
    fn tn_class_root(&self, name: &str) -> Option<DataType> {
        let class = match name {
            "this" => self.class_context_stack.last()?.clone()?,
            "super" => {
                let ctx = self.class_context_stack.last()?.as_deref()?;
                self.module.classes.get(ctx)?.extends.clone()?
            }
            _ if self.module.classes.contains_key(name) => name.to_string(),
            _ => match self.resolve_typedef_spec(name) {
                Some((class, _)) => class,
                None => self.resolve_simple_typedef_class(name)?,
            },
        };
        Some(Self::class_type_ref(&class))
    }

    /// The declared type of a scalar operand, excluding packed bit selects.
    pub(super) fn typename_scalar_decl(&mut self, e: &Expression) -> Option<DataType> {
        let operand = self
            .tn_operand(e)
            .or_else(|| self.tn_parameter_operand(e, false))?;
        (operand.dims.is_empty() && operand.vec_selects.is_empty()).then_some(operand.dt)
    }

    /// §20.6.1: the `$typename` text of a variable, property or member
    /// operand (and its elements). `None` for a class handle or a shape it
    /// cannot resolve, which the caller's other paths name.
    pub(super) fn typename_operand_text(&mut self, e: &Expression) -> Option<String> {
        let op = self
            .tn_operand(e)
            .or_else(|| self.tn_parameter_operand(e, false))?;
        self.tn_render_operand(e, op)
    }

    pub(super) fn typename_parameter_text(
        &mut self,
        e: &Expression,
        qualified: bool,
    ) -> Option<String> {
        if let ExprKind::MemberAccess(access) = &e.kind
            && let Some((_, signature)) = Self::extract_call_spec(e)
            && let Some(class) = Self::class_scope_chain(&access.expr)
            && let Some(dt) = self.class_param_decl_type(&class, &access.member.name)
            && self.module.classes.get(&class).is_some_and(|cd| {
                cd.param_defaults.iter().any(|(name, _)| name == &access.member.name)
            })
        {
            let old = self.current_spec.clone();
            let signature = self.canonicalize_spec_sig(&class, &signature);
            self.current_spec = Some((class, signature));
            let result = self.tn_class_parameter_text(dt);
            self.current_spec = old;
            if result.is_some() {
                return result;
            }
        }
        let op = self.tn_parameter_operand(e, qualified)?;
        if let ExprKind::Ident(hier) = &e.kind
            && hier.root.is_none()
            && let [seg] = hier.path.as_slice()
            && seg.selects.is_empty()
            && let Some(class) = self.class_context_stack.last().and_then(Option::as_deref)
            && self.class_param_decl_type(class, &seg.name.name).is_some()
        {
            return self.tn_class_parameter_text(op.dt);
        }
        self.tn_render_operand(e, op)
    }

    fn tn_class_parameter_text(&mut self, mut dt: DataType) -> Option<String> {
        let mut scoped = self.class_type_env(&dt);
        if let Some(handle) = self.this_stack.last().copied().flatten() {
            for (name, value) in self.instance_value_params(handle) {
                scoped
                    .get_or_insert_with(HashMap::default)
                    .entry(name)
                    .or_insert(value);
            }
        }
        let params = self.spec_param_env(&scoped);
        if let DataType::IntegerVector { dimensions, .. } = &mut dt {
            for dim in dimensions {
                if let PackedDimension::Range { left, right, span } = dim
                    && let (Some(l), Some(r)) = (
                        super::elaborate::const_eval_i64_with_params_env(left, Some(&params)),
                        super::elaborate::const_eval_i64_with_params_env(right, Some(&params)),
                    )
                {
                    **left = Self::int_lit_expr(l, *span);
                    **right = Self::int_lit_expr(r, *span);
                }
            }
        }
        self.tn_base_text(&dt, true)
    }

    fn tn_render_operand(&mut self, e: &Expression, op: TnOperand) -> Option<String> {
        if op.vec_selects.is_empty() {
            let base = match &op.dt {
                DataType::TypeReference { name, .. } => {
                    let target = if name.scopes.is_empty() {
                        self.lookup_typedef_target(&name.name.name)
                    } else {
                        self.module.typedef_types.get(&name.qualified()).cloned()
                    };
                    match target {
                        Some(t @ (DataType::Struct(_) | DataType::Enum(_))) => {
                            self.tn_named_aggregate(&t, name)?
                        }
                        _ => self.tn_base_text(&op.dt, op.packed_member)?,
                    }
                }
                _ => self.tn_base_text(&op.dt, op.packed_member)?,
            };
            return Some(self.tn_with_dims(base, &op.dt, &op.dims));
        }
        self.typename_integral_expr(e).map(|t| t.render())
    }

    /// The integral type of a variable operand after its selects.
    fn tn_operand_type(&mut self, e: &Expression) -> Option<TnType> {
        let op = self
            .tn_operand(e)
            .or_else(|| self.tn_parameter_operand(e, false))?;
        if !op.dims.is_empty() {
            return None;
        }
        let base = self.tn_type_of_dt(&op.dt, op.packed_member)?;
        match op.vec_selects.as_slice() {
            [] => Some(base),
            [sel] => {
                let w = match &sel.kind {
                    ExprKind::Range(l, r) => {
                        let (l, r) = (self.tn_const(l)?, self.tn_const(r)?);
                        (l - r).unsigned_abs() as u32 + 1
                    }
                    _ => 1,
                };
                Some(TnType::generic(w, false, base.four))
            }
            _ => None,
        }
    }

    /// Is `e` a string operand (a literal or a `string` variable)?
    fn tn_is_string(&mut self, e: &Expression) -> bool {
        match &e.kind {
            ExprKind::StringLiteral(_) => true,
            ExprKind::Paren(i) => self.tn_is_string(i),
            ExprKind::Ident(_) => {
                self.tn_operand_type(e).is_some_and(|t| t.is_string())
             },
            ExprKind::MemberAccess(_bx_member_access3) => {
                self.tn_operand_type(e).is_some_and(|t| t.is_string())
             },
            ExprKind::Index { .. } => {
                self.tn_operand_type(e).is_some_and(|t| t.is_string())
             }
            _ => false,
        }
    }

    /// §20.6.1 / §11.6.1 / §11.8.1: the self-determined type of an integral
    /// expression. `None` for a shape it does not type.
    pub(super) fn typename_integral_expr(&mut self, e: &Expression) -> Option<TnType> {
        use crate::ast::expr::{BinaryOp as B, UnaryOp as U};
        match &e.kind {
            ExprKind::Paren(i) => self.typename_integral_expr(i),
            ExprKind::Number(n) => match &**n {
                NumberLiteral::Integer { signed, value, .. } => {
                    let four = value
                        .chars()
                        .any(|c| matches!(c, 'x' | 'X' | 'z' | 'Z' | '?'));
                    Some(TnType::generic(
                        super::elaborate::number_literal_width(n),
                        *signed,
                        four,
                    ))
                }
                NumberLiteral::UnbasedUnsized(c) => Some(TnType::generic(
                    1,
                    false,
                    matches!(c, 'x' | 'X' | 'z' | 'Z'),
                )),
                _ => None,
            },
            ExprKind::Ident(_) => {
                self.tn_operand_type(e).filter(|t| !t.is_string())
             },
            ExprKind::MemberAccess(_bx_member_access4) => {
                self.tn_operand_type(e).filter(|t| !t.is_string())
             },
            ExprKind::Index { .. } => {
                self.tn_operand_type(e).filter(|t| !t.is_string())
             }
            ExprKind::RangeSelect(bx_range_select) => {let (expr, kind, left, right) = (&bx_range_select.expr, &bx_range_select.kind, &bx_range_select.left, &bx_range_select.right);
                let inner = self.typename_integral_expr(expr)?;
                let w = match kind {
                    crate::ast::expr::RangeKind::Constant => {
                        (self.tn_const(left)? - self.tn_const(right)?).unsigned_abs() + 1
                    }
                    _ => self.tn_const(right)?.max(1) as u64,
                };
                Some(TnType::generic(w as u32, false, inner.four))
            }
            ExprKind::Unary { op, operand } => {
                let t = self.typename_integral_expr(operand)?;
                match op {
                    U::Plus
                    | U::Minus
                    | U::BitNot
                    | U::PreIncr
                    | U::PreDecr
                    | U::PostIncr
                    | U::PostDecr => Some(t),
                    _ => Some(TnType::generic(1, false, t.four)),
                }
            }
            ExprKind::Binary { op, left, right } => {
                let l = self.typename_integral_expr(left)?;
                let r = self.typename_integral_expr(right)?;
                match op {
                    B::Add | B::Sub | B::Mul | B::BitAnd | B::BitOr | B::BitXor | B::BitXnor => {
                        Some(TnType::merge(&[&l, &r], false))
                    }
                    B::Div | B::Mod => Some(TnType::merge(&[&l, &r], false).forced_four()),
                    // §11.4.3: a power takes its left operand's type.
                    B::Power => Some(l.forced_four()),
                    B::ShiftLeft | B::ShiftRight | B::ArithShiftLeft | B::ArithShiftRight => {
                        Some(l)
                    }
                    B::Eq
                    | B::Neq
                    | B::CaseEq
                    | B::CaseNeq
                    | B::WildcardEq
                    | B::WildcardNeq
                    | B::Lt
                    | B::Leq
                    | B::Gt
                    | B::Geq
                    | B::LogAnd
                    | B::LogOr
                    | B::LogImplies
                    | B::LogEquiv => Some(TnType::generic(1, false, l.four || r.four)),
                    _ => None,
                }
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                let c = self.typename_integral_expr(condition)?;
                let a = self.typename_integral_expr(then_expr)?;
                let b = self.typename_integral_expr(else_expr)?;
                Some(TnType::merge(&[&a, &b], c.four))
            }
            ExprKind::Concatenation(parts) => {
                if !parts.is_empty() && parts.iter().all(|p| self.tn_is_string(p)) {
                    return Some(TnType::unsized_string());
                }
                let mut w = 0u32;
                let mut four = false;
                for p in parts {
                    let t = self.typename_integral_expr(p)?;
                    w += t.width;
                    four |= t.four;
                }
                Some(TnType::generic(w, false, four))
            }
            // The reference simulator types a replication 4-state.
            ExprKind::Replication(bx_replication) => {let (count, exprs) = (&bx_replication.count, &bx_replication.exprs);
                let n = self.tn_const(count)?.max(0) as u32;
                let mut w = 0u32;
                for p in exprs {
                    w += self.typename_integral_expr(p)?.width;
                }
                Some(TnType::generic(n * w, false, true))
            }
            ExprKind::SystemCall(bx_system_call) => { let (name, args) = (&bx_system_call.name, &bx_system_call.args); self.tn_system_call(name, args) },
            ExprKind::Call(bx_call) => {let func = &bx_call.func;
                if self.callee_method_name_is(func, |m| matches!(m, "size" | "num" | "len")) {
                    return Some(TnType::named(32, true, false, "int"));
                }
                // A function result reads as a 2-state value of the return
                // type's width and sign.
                let ExprKind::Ident(h) = &func.kind else {
                    return None;
                };
                if h.path.len() != 1 {
                    return None;
                }
                let rt = self
                    .module
                    .functions
                    .get(&h.path[0].name.name)?
                    .return_type
                    .clone();
                self.tn_type_of_dt(&rt, true)
            }
            _ => None,
        }
    }

    fn tn_system_call(&mut self, name: &str, args: &[Expression]) -> Option<TnType> {
        match name {
            "$signed" | "$unsigned" => {
                let t = self.typename_integral_expr(args.first()?)?;
                Some(TnType::generic(t.width, name == "$signed", t.four))
            }
            // §6.24.1: a type cast names the target type.
            "$__xz_type_cast" => match &args.first()?.kind {
                ExprKind::TypeLiteral(dt) => self.tn_type_of_dt(dt, false),
                _ => None,
            },
            // A size cast keeps the operand's sign and state.
            "$__xz_size_cast" => {
                let w = self.tn_const(args.first()?)?;
                let t = self.typename_integral_expr(args.get(1)?)?;
                Some(TnType::generic(w as u32, t.signed, t.four))
            }
            // `id'(v)`: a typedef names its type, a constant sizes.
            "$__xz_named_cast" => {
                let id = match &args.first()?.kind {
                    ExprKind::Ident(h) if h.path.len() == 1 => h.path[0].name.name.clone(),
                    _ => return None,
                };
                if let Some(dt) = self.lookup_typedef_target(&id) {
                    return self.tn_type_of_dt(&dt, false);
                }
                let w = self.tn_const(args.first()?)?;
                let t = self.typename_integral_expr(args.get(1)?)?;
                Some(TnType::generic(w as u32, t.signed, t.four))
            }
            "$clog2" | "$countones" | "$countbits" | "$bits" => {
                Some(TnType::generic(32, true, false))
            }
            "$time" => Some(TnType::named(64, false, true, "time")),
            _ => None,
        }
    }
}
