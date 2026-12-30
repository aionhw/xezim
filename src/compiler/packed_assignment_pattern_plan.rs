//! IEEE 1800-2023 §10.9: the slices of an assignment pattern in a packed type.
//!
//! A pattern takes the type of its assignment-like context (§10.8), or its
//! own with a type prefix (`T'{...}`). Each slice holds an item, evaluated as
//! an assignment to the slice's type (§10.9.1, §10.9.2), or a constant. The
//! interpreter executes a plan; the bytecode compiler emits it.

use crate::ast::expr::{AssignmentPatternItem, ExprKind, Expression, MemberAccessData};
use crate::ast::types::{
    DataType, IntegerAtomType, IntegerVectorType, PackedDimension, Signing, StructUnionKind,
    StructUnionType, TypeName, UnpackedDimension,
};
use xezim_core::Value;

/// Elements per pattern level beyond which no plan is built.
const MAX_ELEMS: usize = 1 << 16;

/// Type tables a plan is built against.
pub(crate) trait PatternTypeResolver {
    /// The target of a named type.
    fn typedef_target(&mut self, name: &TypeName) -> Option<DataType>;
    /// A constant expression (packed bounds, index keys, replication counts).
    fn const_i64(&mut self, e: &Expression) -> Option<i64>;
    /// A pattern index, without changing bounds or replication evaluation.
    fn pattern_index(&mut self, e: &Expression, bounds: (i64, i64)) -> Option<i64>;
    /// Whether a bare `name:` key names a type (§10.9.2 type key).
    fn is_type_name(&mut self, name: &str) -> bool;
    /// Resolve a `Keyed(k, v)` expression that names a parameterized class-scope
    /// typedef (e.g. `PC#(integer)::cw_t` or `pkg::PC#(4)::vec_t`).
    fn specialized_type_key(&mut self, _e: &Expression) -> Option<DataType> {
        None
    }
    /// The self-determined type of `e`, when known: a declared variable, a
    /// typed pattern, a cast or a call.
    fn expr_type(&mut self, e: &Expression) -> Option<DataType>;
    /// The unpacked dimensions and element type of a typedef that carries
    /// unpacked dimensions (`typedef logic MD [][2:0];`), for §6.22.1(f)
    /// matching: such a typedef is not a packed type, so `typedef_target`
    /// declines it, but its array kind and bounds still distinguish it.
    fn typedef_unpacked(
        &mut self,
        _name: &TypeName,
    ) -> Option<(Vec<UnpackedDimension>, DataType)> {
        None
    }
}

/// The `::`-joined key of a scoped name `a::b`, written as a member-access
/// chain or, after elaboration, one multi-segment path (as `named_cast_key`
/// joins it).
pub(crate) fn scoped_name_key(e: &Expression) -> Option<String> {
    let mut links: Vec<&str> = Vec::new();
    let mut cur = e;
    loop {
        match &cur.kind {
            ExprKind::MemberAccess(bx_member_access) => {let (expr, member) = (&bx_member_access.expr, &bx_member_access.member);
                links.push(&member.name);
                cur = expr;
            }
            ExprKind::Ident(h)
                if h.root.is_none() && h.path.iter().all(|s| s.selects.is_empty()) =>
            {
                links.extend(h.path.iter().rev().map(|s| s.name.name.as_str()));
                break;
            }
            _ => return None,
        }
    }
    if links.len() < 2 {
        return None;
    }
    links.reverse();
    Some(links.join("::"))
}

/// The name of the named type `ty` as the parser writes it in an expression
/// (`$bits(T)`, `$bits(pkg::T)`): an identifier, or a member-access chain.
pub(crate) fn type_name_expr(ty: &DataType) -> Option<Expression> {
    let DataType::TypeReference {
        name,
        dimensions,
        type_args,
        ..
    } = ty
    else {
        return None;
    };
    if !dimensions.is_empty() || !type_args.is_empty() {
        return None;
    }
    let mut links = name.scopes.iter().map(|s| &s.name);
    let mut e = ident_expr(links.next().unwrap_or(&name.name));
    for id in links.chain((!name.scopes.is_empty()).then_some(&name.name)) {
        e = Expression::new(
            ExprKind::MemberAccess(Box::new(MemberAccessData {
                expr: Box::new(e),
                member: id.clone(),
                scoped: false,
            })),
            id.span,
        );
    }
    Some(e)
}

/// The type a cast or typed pattern names, when `e` is one.
pub(crate) fn named_type_of(e: &Expression) -> Option<DataType> {
    match &e.kind {
        ExprKind::TypedPattern { ty, .. } => Some((**ty).clone()),
        ExprKind::Paren(inner) => named_type_of(inner),
        ExprKind::SystemCall(bx_system_call) if bx_system_call.name == "$__xz_named_cast" && bx_system_call.args.len() == 2 => {let (_name, args) = (&bx_system_call.name, &bx_system_call.args);
            match &args[0].kind {
                ExprKind::Ident(h) if h.root.is_none() && h.path.len() == 1 => {
                    Some(type_ref(&h.path[0].name.name))
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// What fills one slice of a plan.
pub(crate) enum SliceSrc<'a> {
    /// An item, evaluated as an assignment to the slice's type.
    Expr(&'a Expression),
    /// A `default:` item, evaluated self-determined (a default
    /// correspondence is not an assignment-like context, §10.8) then
    /// fit to the slice's type.
    SelfDterm(&'a Expression),
    /// Bits no item sets.
    Const(Value),
    /// `count` copies of an item, each evaluated as an assignment to an
    /// element of `elem` bits: a `default:` over many elements. The item
    /// evaluates once (§10.9.1: the number of evaluations is undefined).
    Repeat {
        expr: &'a Expression,
        elem: u32,
        count: u32,
    },
    /// `c ? p1 : p2` with pattern operands: each operand in the slice's
    /// type; an x/z condition merges both bit by bit (§11.4.11).
    Cond {
        cond: &'a Expression,
        then: Box<PackedPlan<'a>>,
        els: Box<PackedPlan<'a>>,
    },
}

/// One slice `[offset +: width]` of a plan.
pub(crate) struct Slice<'a> {
    pub offset: u32,
    pub width: u32,
    /// The slice's type is 2-state: x/z bits convert to 0.
    pub two_state: bool,
    pub src: SliceSrc<'a>,
}

/// The value of a pattern in a packed type: slices applied in order over
/// zeros. Slices overlap only for a packed union with more than one member
/// set.
pub(crate) struct PackedPlan<'a> {
    pub width: u32,
    pub signed: bool,
    pub slices: Vec<Slice<'a>>,
    /// Members or elements no rule covers (§10.9.1, §10.9.2), for a warning.
    pub uncovered: bool,
}

/// Owned, cacheable form of [`SliceSrc`].
#[derive(Clone)]
pub(crate) enum CachedSliceSrc {
    Expr(Expression),
    SelfDterm(Expression),
    Const(Value),
    Repeat {
        expr: Expression,
        elem: u32,
        count: u32,
    },
    Cond {
        cond: Expression,
        then: Box<CachedPackedPlan>,
        els: Box<CachedPackedPlan>,
    },
}

/// Owned, cacheable form of [`Slice`].
#[derive(Clone)]
pub(crate) struct CachedSlice {
    pub offset: u32,
    pub width: u32,
    pub two_state: bool,
    pub src: CachedSliceSrc,
}

/// Owned, cacheable form of [`PackedPlan`].
#[derive(Clone)]
pub(crate) struct CachedPackedPlan {
    pub width: u32,
    pub signed: bool,
    pub slices: Box<[CachedSlice]>,
    pub uncovered: bool,
}

impl PackedPlan<'_> {
    /// Whether no two slices overlap.
    pub fn disjoint(&self) -> bool {
        let mut spans: Vec<(u32, u32)> = self.slices.iter().map(|s| (s.offset, s.width)).collect();
        spans.sort_unstable();
        spans.windows(2).all(|p| p[0].0 + p[0].1 <= p[1].0)
    }

    /// Clone into a self-contained cached plan.
    pub fn to_owned_plan(&self) -> CachedPackedPlan {
        let slices = self
            .slices
            .iter()
            .map(|s| CachedSlice {
                offset: s.offset,
                width: s.width,
                two_state: s.two_state,
                src: match &s.src {
                    SliceSrc::Expr(e) => CachedSliceSrc::Expr((*e).clone()),
                    SliceSrc::SelfDterm(e) => CachedSliceSrc::SelfDterm((*e).clone()),
                    SliceSrc::Const(v) => CachedSliceSrc::Const(v.clone()),
                    SliceSrc::Repeat { expr, elem, count } => CachedSliceSrc::Repeat {
                        expr: (*expr).clone(),
                        elem: *elem,
                        count: *count,
                    },
                    SliceSrc::Cond { cond, then, els } => CachedSliceSrc::Cond {
                        cond: (*cond).clone(),
                        then: Box::new(then.to_owned_plan()),
                        els: Box::new(els.to_owned_plan()),
                    },
                },
            })
            .collect::<Vec<_>>()
            .into_boxed_slice();
        CachedPackedPlan {
            width: self.width,
            signed: self.signed,
            slices,
            uncovered: self.uncovered,
        }
    }
}

/// Whether `e` is a pattern, or a parenthesised or conditional expression
/// with a pattern operand.
pub(crate) fn has_pattern(e: &Expression) -> bool {
    match &e.kind {
        ExprKind::AssignmentPattern(_) | ExprKind::TypedPattern { .. } => true,
        ExprKind::Paren(inner) => has_pattern(inner),
        ExprKind::Conditional {
            then_expr,
            else_expr,
            ..
        } => has_pattern(then_expr) || has_pattern(else_expr),
        _ => false,
    }
}

/// `dt` with its `count` outermost packed dimensions removed: the type of
/// `v[i]...` for a packed target `v` (§7.4.1). None when `dt` has fewer.
pub(crate) fn peel_packed_dims(
    dt: &DataType,
    count: usize,
    r: &mut dyn PatternTypeResolver,
) -> Option<DataType> {
    let mut cur = dt.clone();
    for _ in 0..count {
        let mut peeled = false;
        for _ in 0..64 {
            match cur {
                DataType::TypeReference {
                    name,
                    mut dimensions,
                    type_args,
                    span,
                } => {
                    if !dimensions.is_empty() {
                        dimensions.remove(0);
                        cur = DataType::TypeReference {
                            name,
                            dimensions,
                            type_args,
                            span,
                        };
                        peeled = true;
                        break;
                    }
                    cur = r.typedef_target(&name)?;
                }
                DataType::IntegerVector {
                    kind,
                    mut dimensions,
                    span,
                    ..
                } => {
                    if dimensions.is_empty() {
                        return None;
                    }
                    dimensions.remove(0);
                    cur = DataType::IntegerVector {
                        kind,
                        signing: None,
                        dimensions,
                        span,
                    };
                    peeled = true;
                    break;
                }
                DataType::Implicit {
                    signing,
                    dimensions,
                    span,
                } => {
                    cur = DataType::IntegerVector {
                        kind: IntegerVectorType::Logic,
                        signing,
                        dimensions,
                        span,
                    };
                }
                DataType::Struct(mut su) if su.packed => {
                    if su.dimensions.is_empty() {
                        return None;
                    }
                    su.dimensions.remove(0);
                    cur = DataType::Struct(su);
                    peeled = true;
                    break;
                }
                DataType::Enum(mut e) => {
                    if e.dimensions.is_empty() {
                        return None;
                    }
                    e.dimensions.remove(0);
                    cur = DataType::Enum(e);
                    peeled = true;
                    break;
                }
                _ => return None,
            }
        }
        if !peeled {
            return None;
        }
    }
    Some(cur)
}

/// The plan of `e`, a pattern (or a parenthesised or conditional expression
/// with pattern operands) assigned to `ty`. None when `ty` is not a packed
/// aggregate or the pattern cannot be laid out statically.
pub(crate) fn packed_plan<'a>(
    e: &'a Expression,
    ty: &DataType,
    r: &mut dyn PatternTypeResolver,
) -> Option<PackedPlan<'a>> {
    let mut b = PlanBuilder {
        r,
        uncovered: false,
    };
    if matches!(b.view(ty)?, Shape::Leaf { .. }) {
        return None;
    }
    let width = b.width(ty)?;
    let signed = b.signed(ty);
    let mut slices = Vec::new();
    b.expr(e, ty, 0, width, &mut slices)?;
    Some(PackedPlan {
        width,
        signed,
        slices: merge_repeats(slices),
        uncovered: b.uncovered,
    })
}

/// Merge runs of adjacent slices, most significant first, that hold the
/// same item at the same width into one `Repeat`.
fn merge_repeats(slices: Vec<Slice<'_>>) -> Vec<Slice<'_>> {
    let mut out: Vec<Slice<'_>> = Vec::with_capacity(slices.len());
    for s in slices {
        if let Some(prev) = out.last_mut()
            && prev.two_state == s.two_state
            && s.offset + s.width == prev.offset
        {
            let run = match &prev.src {
                SliceSrc::Expr(e) => Some((*e, prev.width, 1)),
                SliceSrc::Repeat { expr, elem, count } => Some((*expr, *elem, *count)),
                _ => None,
            };
            if let Some((expr, elem, count)) = run
                && s.width == elem
                && matches!(s.src, SliceSrc::Expr(e) if std::ptr::eq(e, expr))
            {
                prev.offset = s.offset;
                prev.width += s.width;
                prev.src = SliceSrc::Repeat {
                    expr,
                    elem,
                    count: count + 1,
                };
                continue;
            }
        }
        out.push(s);
    }
    out
}

/// The plan of a member or element of packed type `ty` that no positional
/// or member key of the enclosing pattern `items` sets: its type and
/// default keys apply (§10.9.1, §10.9.2). None when `items` has neither.
pub(crate) fn default_plan<'a>(
    items: &'a [AssignmentPatternItem],
    ty: &DataType,
    r: &mut dyn PatternTypeResolver,
    is_member: &dyn Fn(&str) -> bool,
) -> Option<PackedPlan<'a>> {
    let mut keys = Keys::default();
    for it in items {
        match it {
            AssignmentPatternItem::Default(e) => keys.default = Some(e),
            AssignmentPatternItem::Typed(t, e) => keys.types.push((t.clone(), e)),
            AssignmentPatternItem::Named(id, e) if !is_member(&id.name) => {
                let tk = id.type_key_name();
                if r.is_type_name(tk) {
                    keys.types.push((scoped_type_ref(tk), e));
                }
            }
            AssignmentPatternItem::Keyed(k, e) => {
                if let Some(key) = keyed_type_name(k, &[], r) {
                    keys.types.push((scoped_type_ref(&key), e));
                } else if let Some(dt) = r.specialized_type_key(k) {
                    keys.types.push((dt, e));
                }
            }
            _ => {}
        }
    }
    if keys.default.is_none() && keys.types.is_empty() {
        return None;
    }
    let mut b = PlanBuilder {
        r,
        uncovered: false,
    };
    let width = b.width(ty)?;
    let signed = b.signed(ty);
    let mut slices = Vec::new();
    b.unkeyed(&keys, ty, 0, width, &mut slices)?;
    Some(PackedPlan {
        width,
        signed,
        slices: merge_repeats(slices),
        uncovered: b.uncovered,
    })
}

/// §6.22.1: whether `a` and `b` are matching types.
pub(crate) fn types_match(a: &DataType, b: &DataType, r: &mut dyn PatternTypeResolver) -> bool {
    PlanBuilder {
        r,
        uncovered: false,
    }
    .types_match(a, b)
}

/// Whether `ty` is a packed aggregate (a packed struct/union, or a
/// multidimensional packed array — not a simple bit vector type, §6.11.1).
pub(crate) fn is_packed_aggregate(ty: &DataType, r: &mut dyn PatternTypeResolver) -> bool {
    let mut b = PlanBuilder {
        r,
        uncovered: false,
    };
    b.is_packed_aggregate_type(ty)
}

/// Whether `ty` is a packed type (a pattern assigned to it is one value).
pub(crate) fn is_packed(ty: &DataType, r: &mut dyn PatternTypeResolver) -> bool {
    PlanBuilder {
        r,
        uncovered: false,
    }
    .view(ty)
    .is_some()
}

/// The declared type of the variable `name`. A port collapsed onto the net
/// it connects (`port_aliases`, formal to actual) takes that net's type.
pub(crate) fn declared_type<'t>(
    name: &str,
    types: &'t xezim_core::decl_types::DeclTypeMap,
    aliases: Option<&xezim_core::shared_names::SharedNameMap<xezim_core::shared_names::SharedName>>,
) -> Option<&'t DataType> {
    let mut cur = name;
    for _ in 0..64 {
        if let Some(dt) = types.get(cur) {
            return Some(dt);
        }
        cur = aliases?.get(cur)?.as_str();
    }
    None
}

/// The declared type of the member path `path` (`m` or `m.n`) of a struct of
/// type `ty`, packed or unpacked.
pub(crate) fn member_path_type(
    ty: &DataType,
    path: &str,
    r: &mut dyn PatternTypeResolver,
) -> Option<DataType> {
    let mut cur = ty.clone();
    for seg in path.split('.') {
        let mut su = None;
        for _ in 0..64 {
            match cur {
                DataType::TypeReference {
                    ref name,
                    ref dimensions,
                    ..
                } if dimensions.is_empty() => cur = r.typedef_target(name)?,
                DataType::Struct(s) if s.dimensions.is_empty() => {
                    su = Some(s);
                    break;
                }
                _ => return None,
            }
        }
        let m = su?.members.into_iter().find(|m| {
            m.declarators
                .iter()
                .any(|d| d.name.name == seg && d.dimensions.is_empty())
        })?;
        cur = m.data_type;
    }
    Some(cur)
}

/// The width of the packed type `ty`.
pub(crate) fn packed_width(ty: &DataType, r: &mut dyn PatternTypeResolver) -> Option<u32> {
    PlanBuilder {
        r,
        uncovered: false,
    }
    .width(ty)
}

/// The packed struct at `prefix` of a flat `(path, offset, width)` layout.
/// A leaf member is a `logic` vector with the packed dimensions `dims` gives
/// for its path; overlapping members make a union.
pub(crate) fn layout_struct_type<S: AsRef<str>>(
    layout: &[(S, u32, u32)],
    prefix: &str,
    dims: &dyn Fn(&str) -> Option<Vec<(i64, i64)>>,
) -> Option<DataType> {
    use crate::ast::types::{StructDeclarator, StructMember};
    let pfx = if prefix.is_empty() {
        String::new()
    } else {
        format!("{prefix}.")
    };
    let mut kids: Vec<(&str, u32, u32)> = layout
        .iter()
        .filter_map(|(k, o, w)| {
            let leaf = k.as_ref().strip_prefix(&pfx)?;
            (!leaf.is_empty() && !leaf.contains(['.', '['])).then_some((leaf, *o, *w))
        })
        .collect();
    if kids.is_empty() {
        return None;
    }
    kids.sort_by(|a, b| b.1.cmp(&a.1));
    let lo = kids.iter().map(|k| k.1).min()?;
    let hi = kids.iter().map(|k| k.1 + k.2).max()?;
    let union = kids.iter().map(|k| k.2).sum::<u32>() > hi - lo;
    let span = crate::ast::Span::dummy();
    let members = kids
        .iter()
        .map(|&(leaf, _, w)| {
            let path = format!("{pfx}{leaf}");
            let data_type = match layout_struct_type(layout, &path, dims) {
                // A packed array of structs: the flattened rows describe one
                // element; its recorded dimensions give the count.
                Some(DataType::Struct(mut su)) => {
                    let elem_w: u32 = su
                        .members
                        .iter()
                        .map(|m| match &m.data_type {
                            DataType::IntegerVector { dimensions, .. } => dimensions
                                .iter()
                                .map(|d| match d {
                                    PackedDimension::Range { left, right, .. } => {
                                        match (lit_i64(left), lit_i64(right)) {
                                            (Some(l), Some(r)) => (l.abs_diff(r) + 1) as u32,
                                            _ => 0,
                                        }
                                    }
                                    _ => 0,
                                })
                                .product::<u32>()
                                .max(1),
                            _ => 0,
                        })
                        .sum();
                    if let Some(d) = dims(&path)
                        && elem_w > 0
                        && elem_w < w
                        && d.iter().map(|&(l, r)| l.abs_diff(r) + 1).product::<u64>()
                            * u64::from(elem_w)
                            == u64::from(w)
                    {
                        let span = crate::ast::Span::dummy();
                        su.dimensions = d
                            .iter()
                            .map(|&(l, r)| PackedDimension::Range {
                                left: Box::new(int_lit(l)),
                                right: Box::new(int_lit(r)),
                                span,
                            })
                            .collect();
                    }
                    DataType::Struct(su)
                }
                Some(other) => other,
                None => match dims(&path) {
                    Some(d)
                        if d.iter().map(|&(l, r)| l.abs_diff(r) + 1).product::<u64>()
                            == u64::from(w) =>
                    {
                        packed_dims_vector(IntegerVectorType::Logic, &d)
                    }
                    _ => logic_vector(w),
                },
            };
            StructMember {
                rand_qualifier: None,
                data_type,
                declarators: vec![StructDeclarator {
                    name: crate::ast::Identifier {
                        name: leaf.to_string(),
                        span,
                    },
                    dimensions: Vec::new(),
                    init: None,
                    span,
                }],
                span,
            }
        })
        .collect();
    Some(DataType::Struct(StructUnionType {
        kind: if union {
            StructUnionKind::Union
        } else {
            StructUnionKind::Struct
        },
        packed: true,
        tagged: false,
        soft: false,
        signing: None,
        members,
        dimensions: Vec::new(),
        span,
    }))
}

/// The value of an integer literal expression `int_lit` built (or any
/// plain decimal literal, with an optional unary minus).
fn lit_i64(e: &Expression) -> Option<i64> {
    use crate::ast::expr::{NumberLiteral, UnaryOp};
    match &e.kind {
        ExprKind::Number(bx_number) if matches!(&**bx_number, NumberLiteral::Integer { .. }) => { let NumberLiteral::Integer {  value, ..  } = &**bx_number else { unreachable!() }; value.parse().ok() },
        ExprKind::Unary {
            op: UnaryOp::Minus,
            operand,
        } => lit_i64(operand).map(|v| -v),
        _ => None,
    }
}

/// A literal integer expression.
fn int_lit(v: i64) -> Expression {
    use crate::ast::expr::{NumberBase, NumberLiteral, UnaryOp};
    let span = crate::ast::Span::dummy();
    let lit = Expression::new(
        ExprKind::Number(Box::new(NumberLiteral::Integer {
            size: None,
            signed: true,
            base: NumberBase::Decimal,
            value: v.unsigned_abs().to_string(),
            cached_val: crate::ast::cache::LiteralCache::new(None),
        })),
        span,
    );
    if v < 0 {
        Expression::new(
            ExprKind::Unary {
                op: UnaryOp::Minus,
                operand: Box::new(lit),
            },
            span,
        )
    } else {
        lit
    }
}

/// `logic [w-1:0]` (`logic` for one bit).
fn logic_vector(w: u32) -> DataType {
    packed_dims_vector(IntegerVectorType::Logic, &[(i64::from(w) - 1, 0)])
}

/// A `bit`/`logic` vector with the packed dimensions `dims`; a single
/// `[0:0]` is the scalar.
pub(crate) fn packed_dims_vector(kind: IntegerVectorType, dims: &[(i64, i64)]) -> DataType {
    let span = crate::ast::Span::dummy();
    let dimensions = if dims == [(0, 0)] {
        Vec::new()
    } else {
        dims.iter()
            .map(|&(l, r)| PackedDimension::Range {
                left: Box::new(int_lit(l)),
                right: Box::new(int_lit(r)),
                span,
            })
            .collect()
    };
    DataType::IntegerVector {
        kind,
        signing: None,
        dimensions,
        span,
    }
}

/// One level of a packed type, as a pattern sees it.
enum Shape {
    /// A packed dimension `[left:right]` over `elem`.
    Array {
        left: i64,
        right: i64,
        elem: DataType,
    },
    /// A packed struct or union, without packed dimensions.
    Struct(StructUnionType),
    /// A non-aggregate.
    Leaf { width: u32 },
}

/// A `key:` of a pattern item: a bare name or an index expression.
#[derive(Clone, Copy)]
enum Key<'a> {
    Name(&'a crate::ast::Identifier),
    Expr(&'a Expression),
}

/// Keys of one pattern level, classified by §10.9.1/§10.9.2.
#[derive(Default, Clone)]
struct Keys<'a> {
    ordered: Vec<&'a Expression>,
    keyed: Vec<(Key<'a>, &'a Expression)>,
    types: Vec<(DataType, &'a Expression)>,
    outer_types: Vec<(DataType, &'a Expression)>,
    default: Option<&'a Expression>,
}

struct PlanBuilder<'r> {
    r: &'r mut dyn PatternTypeResolver,
    uncovered: bool,
}

impl PlanBuilder<'_> {
    /// Writes for `e` assigned to the slice `[offset +: width]` of type `ty`.
    fn expr<'a>(
        &mut self,
        e: &'a Expression,
        ty: &DataType,
        offset: u32,
        width: u32,
        out: &mut Vec<Slice<'a>>,
    ) -> Option<()> {
        self.expr_with_outer(e, ty, offset, width, &[], false, out)
    }

    /// A `default:` item: evaluated self-determined (a default correspondence
    /// is not an assignment-like context, §10.8).
    fn expr_default<'a>(
        &mut self,
        e: &'a Expression,
        ty: &DataType,
        offset: u32,
        width: u32,
        out: &mut Vec<Slice<'a>>,
    ) -> Option<()> {
        self.expr_with_outer(e, ty, offset, width, &[], true, out)
    }

    fn expr_with_outer<'a>(
        &mut self,
        e: &'a Expression,
        ty: &DataType,
        offset: u32,
        width: u32,
        outer_types: &[(DataType, &'a Expression)],
        self_dterm: bool,
        out: &mut Vec<Slice<'a>>,
    ) -> Option<()> {
        match &e.kind {
            ExprKind::Paren(inner) if has_pattern(inner) => {
                self.expr_with_outer(inner, ty, offset, width, outer_types, self_dterm, out)
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } if has_pattern(e) => {
                let arm = |b: &mut Self, x: &'a Expression| -> Option<Box<PackedPlan<'a>>> {
                    let mut slices = Vec::new();
                    b.expr_with_outer(x, ty, 0, width, outer_types, self_dterm, &mut slices)?;
                    // An operand is a slice; the outer plan carries the sign.
                    Some(Box::new(PackedPlan {
                        width,
                        signed: false,
                        slices,
                        uncovered: false,
                    }))
                };
                let then = arm(self, then_expr)?;
                let els = arm(self, else_expr)?;
                out.push(Slice {
                    offset,
                    width,
                    two_state: false,
                    src: SliceSrc::Cond {
                        cond: condition,
                        then,
                        els,
                    },
                });
                Some(())
            }
            ExprKind::AssignmentPattern(items) if !matches!(self.view(ty)?, Shape::Leaf { .. }) => {
                let mut keys = self.keys(items, ty)?;
                keys.outer_types = outer_types.to_vec();
                self.level(ty, &keys, offset, out)
            }
            _ => {
                for (t, val) in outer_types.iter().rev() {
                    if self.types_match(t, ty) {
                        return self.expr(val, ty, offset, width, out);
                    }
                }
                let two_state = self.two_state(ty);
                out.push(Slice {
                    offset,
                    width,
                    two_state,
                    src: if self_dterm {
                        SliceSrc::SelfDterm(e)
                    } else {
                        SliceSrc::Expr(e)
                    },
                });
                Some(())
            }
        }
    }

    /// Writes for one pattern level of `ty` at `offset`.
    fn level<'a>(
        &mut self,
        ty: &DataType,
        keys: &Keys<'a>,
        offset: u32,
        out: &mut Vec<Slice<'a>>,
    ) -> Option<()> {
        match self.view(ty)? {
            Shape::Array { left, right, elem } => {
                let n = usize::try_from(left.abs_diff(right).checked_add(1)?).ok()?;
                if n > MAX_ELEMS {
                    return None;
                }
                let ew = self.width(&elem)?;
                // Only type and default keys: one item fills every element.
                if keys.ordered.is_empty() && keys.keyed.is_empty() {
                    let mut one = Vec::new();
                    self.unkeyed(keys, &elem, offset, ew, &mut one)?;
                    if let [
                        Slice {
                            src: SliceSrc::Expr(e),
                            width,
                            two_state,
                            ..
                        },
                    ] = one.as_slice()
                        && *width == ew
                    {
                        out.push(Slice {
                            offset,
                            width: ew.checked_mul(u32::try_from(n).ok()?)?,
                            two_state: *two_state,
                            src: SliceSrc::Repeat {
                                expr: e,
                                elem: ew,
                                count: u32::try_from(n).ok()?,
                            },
                        });
                        return Some(());
                    }
                }
                // A 1-D packed vector with only positional items whose count
                // differs from its bit width (`type(x)'{16'hA51C}` or
                // `type(x)'{4'hA, 4'h5, 4'hC, 4'hD}`) is not a bit-per-item
                // pattern; let the caller concatenate/evaluate the pattern.
                if ew == 1
                    && keys.keyed.is_empty()
                    && keys.default.is_none()
                    && keys.types.is_empty()
                    && keys.ordered.len() != n
                {
                    return None;
                }
                let mut explicit: Vec<Option<&'a Expression>> = vec![None; n];
                for (pos, e) in keys.ordered.iter().enumerate().take(n) {
                    explicit[pos] = Some(e);
                }
                if !keys.ordered.is_empty() && keys.ordered.len() != n {
                    self.uncovered = true;
                }
                for (k, e) in &keys.keyed {
                    let idx = match k {
                        Key::Expr(k) => self.r.pattern_index(k, (left, right))?,
                        Key::Name(id) => self.r.const_i64(&ident_expr(id))?,
                    };
                    let pos = if left >= right {
                        left - idx
                    } else {
                        idx - left
                    };
                    *explicit.get_mut(usize::try_from(pos).ok()?)? = Some(e);
                }
                // The first item is the leftmost index, the most significant
                // element (§7.4.1).
                for (pos, e) in explicit.into_iter().enumerate() {
                    let at = offset + (n - 1 - pos) as u32 * ew;
                    match e {
                        Some(e) => {
                            self.expr_with_outer(e, &elem, at, ew, &keys.outer_types, false, out)?
                        }
                        None => self.unkeyed(keys, &elem, at, ew, out)?,
                    }
                }
                Some(())
            }
            Shape::Struct(su) => {
                let members: Vec<(&str, &DataType)> = su
                    .members
                    .iter()
                    .flat_map(|m| {
                        m.declarators
                            .iter()
                            .map(move |d| (d.name.name.as_str(), &m.data_type))
                    })
                    .collect();
                let mut widths = Vec::with_capacity(members.len());
                for (_, t) in &members {
                    widths.push(self.width(t)?);
                }
                if !keys.ordered.is_empty() && keys.ordered.len() != members.len() {
                    self.uncovered = true;
                }
                let union = su.kind == StructUnionKind::Union;
                let total: u32 = if union {
                    widths.iter().copied().max().unwrap_or(0)
                } else {
                    widths.iter().sum()
                };
                let mut below = total;
                let mut covered = false;
                for (i, (name, mty)) in members.iter().enumerate() {
                    let w = widths[i];
                    let at = if union {
                        offset
                    } else {
                        below -= w;
                        offset + below
                    };
                    let explicit = if keys.ordered.is_empty() {
                        keys.keyed.iter().rev().find_map(|(k, e)| {
                            let hit = match k {
                                Key::Name(id) => id.name == *name,
                                Key::Expr(k) => matches!(&k.kind, ExprKind::Ident(h)
                                    if h.path.len() == 1 && h.path[0].name.name == *name),
                            };
                            hit.then_some(*e)
                        })
                    } else {
                        keys.ordered.get(i).copied()
                    };
                    match explicit {
                        Some(e) => {
                            self.expr_with_outer(e, mty, at, w, &keys.outer_types, false, out)?
                        }
                        // A union takes the members a key sets (§7.3.1).
                        None if union => {
                            if keys.types.is_empty()
                                && keys.outer_types.is_empty()
                                && keys.default.is_none()
                            {
                                continue;
                            }
                            self.unkeyed(keys, mty, at, w, out)?;
                        }
                        None => self.unkeyed(keys, mty, at, w, out)?,
                    }
                    if union {
                        covered = true;
                        // §7.3.1: bits of a soft union above the member take
                        // the union's uninitialized value, x for 4-state.
                        if w < total {
                            let pad = if self.two_state(&DataType::Struct(su.clone())) {
                                Value::zero(total - w)
                            } else {
                                Value::new(total - w)
                            };
                            out.push(Slice {
                                offset: offset + w,
                                width: total - w,
                                two_state: false,
                                src: SliceSrc::Const(pad),
                            });
                        }
                    }
                }
                if union && !covered {
                    self.uncovered = true;
                    out.push(Slice {
                        offset,
                        width: total,
                        two_state: false,
                        src: SliceSrc::Const(Value::zero(total)),
                    });
                }
                Some(())
            }
            Shape::Leaf { .. } => None,
        }
    }

    /// A member or element no positional, member or index key sets: a
    /// matching type key (the last one, §10.9.2), else `default:` (descending
    /// into an aggregate that does not take the value whole), else zero:
    /// every element shall be covered (§10.9.1, §10.9.2).
    fn unkeyed<'a>(
        &mut self,
        keys: &Keys<'a>,
        ty: &DataType,
        offset: u32,
        width: u32,
        out: &mut Vec<Slice<'a>>,
    ) -> Option<()> {
        let mut typed = None;
        for (t, e) in keys.outer_types.iter().rev() {
            if self.types_match(t, ty) {
                typed = Some(*e);
                break;
            }
        }
        if typed.is_none() {
            for (t, e) in keys.types.iter().rev() {
                if self.types_match(t, ty) {
                    typed = Some(*e);
                    break;
                }
            }
        }
        if let Some(e) = typed {
            return self.expr(e, ty, offset, width, out);
        }
        let mut combined_outer = keys.types.clone();
        combined_outer.extend(keys.outer_types.iter().cloned());
        if let Some(d) = keys.default
            && matches!(d.kind, ExprKind::AssignmentPattern(_))
            && !combined_outer.is_empty()
            && !matches!(self.view(ty), None | Some(Shape::Leaf { .. }))
        {
            return self.expr_with_outer(d, ty, offset, width, &combined_outer, true, out);
        }
        if !combined_outer.is_empty() || keys.default.is_some() {
            if self.default_descends(ty, keys.default) {
                let sub = Keys {
                    outer_types: combined_outer,
                    default: keys.default,
                    ..Keys::default()
                };
                return self.level(ty, &sub, offset, out);
            }
        }
        if let Some(d) = keys.default {
            return self.expr_default(d, ty, offset, width, out);
        }
        self.uncovered = true;
        out.push(Slice {
            offset,
            width,
            two_state: false,
            src: SliceSrc::Const(Value::zero(width)),
        });
        Some(())
    }

    fn is_packed_aggregate_type(&mut self, ty: &DataType) -> bool {
        match self.view(ty) {
            Some(Shape::Struct(_)) => true,
            Some(Shape::Array { elem, .. }) => {
                !matches!(self.view(&elem), Some(Shape::Leaf { width: 1 }))
            }
            _ => false,
        }
    }

    /// §10.9.1, §10.9.2: type and default keys descend into `ty` unless it
    /// takes the default whole: a simple bit vector, a non-aggregate, or a
    /// value whose self-determined type matches `ty`.
    fn default_descends(&mut self, ty: &DataType, default: Option<&Expression>) -> bool {
        if let Some(d) = default {
            if matches!(d.kind, ExprKind::AssignmentPattern(_)) {
                return false;
            }
            if let Some(own) = self.r.expr_type(d)
                && self.types_match(&own, ty)
            {
                return false;
            }
        }
        self.is_packed_aggregate_type(ty)
    }

    /// Sort the items of a level of `ty`. A `name:` key that names no
    /// member of a struct `ty`, and names a type, is a type key.
    fn keys<'a>(&mut self, items: &'a [AssignmentPatternItem], ty: &DataType) -> Option<Keys<'a>> {
        let members: Vec<String> = match self.view(ty)? {
            Shape::Struct(su) => su
                .members
                .iter()
                .flat_map(|m| m.declarators.iter().map(|d| d.name.name.clone()))
                .collect(),
            _ => Vec::new(),
        };
        let mut keys = Keys::default();
        for it in items {
            match it {
                AssignmentPatternItem::Ordered(e) => match &e.kind {
                    // §10.9.1, §10.9.2: `'{n{a, b}}` repeats its items.
                    ExprKind::Replication(bx_replication) => {let (count, exprs) = (&bx_replication.count, &bx_replication.exprs);
                        let c = usize::try_from(self.r.const_i64(count)?).ok()?;
                        if c.checked_mul(exprs.len())? > MAX_ELEMS {
                            return None;
                        }
                        for _ in 0..c {
                            keys.ordered.extend(exprs.iter());
                        }
                    }
                    _ => keys.ordered.push(e),
                },
                AssignmentPatternItem::Default(e) => keys.default = Some(e),
                AssignmentPatternItem::Typed(t, e) => keys.types.push((t.clone(), e)),
                AssignmentPatternItem::Named(id, e) => {
                    let tk = id.type_key_name();
                    if !members.contains(&id.name) && self.r.is_type_name(tk) {
                        keys.types.push((scoped_type_ref(tk), e));
                    } else {
                        keys.keyed.push((Key::Name(id), e));
                    }
                }
                AssignmentPatternItem::Keyed(k, e) => {
                    if let Some(key) = keyed_type_name(k, &members, self.r) {
                        keys.types.push((scoped_type_ref(&key), e));
                    } else if let Some(dt) = self.r.specialized_type_key(k) {
                        keys.types.push((dt, e));
                    } else {
                        keys.keyed.push((Key::Expr(k), e));
                    }
                }
            }
        }
        Some(keys)
    }

    fn dim(&mut self, d: &PackedDimension) -> Option<(i64, i64)> {
        let PackedDimension::Range { left, right, .. } = d else {
            return None;
        };
        Some((self.r.const_i64(left)?, self.r.const_i64(right)?))
    }

    /// The outermost level of `dt`.
    fn view(&mut self, dt: &DataType) -> Option<Shape> {
        let mut cur = dt.clone();
        for _ in 0..64 {
            match cur {
                DataType::TypeReference {
                    name,
                    dimensions,
                    type_args,
                    span,
                } => {
                    if let Some((d, rest)) = dimensions.split_first() {
                        let (left, right) = self.dim(d)?;
                        let elem = DataType::TypeReference {
                            name,
                            dimensions: rest.to_vec(),
                            type_args,
                            span,
                        };
                        return Some(Shape::Array { left, right, elem });
                    }
                    cur = self.r.typedef_target(&name)?;
                }
                DataType::IntegerVector {
                    kind,
                    dimensions,
                    span,
                    ..
                } => {
                    let Some((d, rest)) = dimensions.split_first() else {
                        return Some(Shape::Leaf { width: 1 });
                    };
                    let (left, right) = self.dim(d)?;
                    // §7.4.1: the elements of a packed array are unsigned.
                    let elem = DataType::IntegerVector {
                        kind,
                        signing: None,
                        dimensions: rest.to_vec(),
                        span,
                    };
                    return Some(Shape::Array { left, right, elem });
                }
                DataType::Implicit {
                    signing,
                    dimensions,
                    span,
                } => {
                    cur = DataType::IntegerVector {
                        kind: IntegerVectorType::Logic,
                        signing,
                        dimensions,
                        span,
                    };
                }
                // §6.11: an integer atom is a vector `[w-1:0]` of bits.
                DataType::IntegerAtom { kind, .. } => {
                    let (w, four_state) = atom_shape(kind);
                    let elem = DataType::IntegerVector {
                        kind: if four_state {
                            IntegerVectorType::Logic
                        } else {
                            IntegerVectorType::Bit
                        },
                        signing: None,
                        dimensions: Vec::new(),
                        span: crate::ast::Span::dummy(),
                    };
                    return Some(Shape::Array {
                        left: i64::from(w) - 1,
                        right: 0,
                        elem,
                    });
                }
                DataType::Struct(mut su) => {
                    if !su.packed {
                        return None;
                    }
                    if su.dimensions.is_empty() {
                        return Some(Shape::Struct(su));
                    }
                    let d = su.dimensions.remove(0);
                    let (left, right) = self.dim(&d)?;
                    return Some(Shape::Array {
                        left,
                        right,
                        elem: DataType::Struct(su),
                    });
                }
                DataType::Enum(mut e) => {
                    if e.dimensions.is_empty() {
                        let width = match e.base_type.as_deref() {
                            Some(b) => self.width(b)?,
                            None => 32,
                        };
                        return Some(Shape::Leaf { width });
                    }
                    let d = e.dimensions.remove(0);
                    let (left, right) = self.dim(&d)?;
                    return Some(Shape::Array {
                        left,
                        right,
                        elem: DataType::Enum(e),
                    });
                }
                _ => return None,
            }
        }
        None
    }

    /// The bit width of packed `dt`.
    fn width(&mut self, dt: &DataType) -> Option<u32> {
        match self.view(dt)? {
            Shape::Leaf { width } => Some(width),
            Shape::Array { left, right, elem } => {
                let n = u32::try_from(left.abs_diff(right) + 1).ok()?;
                n.checked_mul(self.width(&elem)?)
            }
            Shape::Struct(su) => {
                let union = su.kind == StructUnionKind::Union;
                let mut total: u32 = 0;
                for m in &su.members {
                    let w = self.width(&m.data_type)?;
                    for _ in &m.declarators {
                        total = if union {
                            total.max(w)
                        } else {
                            total.checked_add(w)?
                        };
                    }
                }
                Some(total)
            }
        }
    }

    /// Whether `dt` is signed: a `signed` packed struct, union or vector, or
    /// a signed integer atom (§6.11, §7.2.1).
    fn signed(&mut self, dt: &DataType) -> bool {
        let mut cur = dt.clone();
        for _ in 0..64 {
            match cur {
                DataType::TypeReference {
                    ref name,
                    ref dimensions,
                    ..
                } if dimensions.is_empty() => match self.r.typedef_target(name) {
                    Some(t) => cur = t,
                    None => return false,
                },
                DataType::IntegerVector { signing, .. } | DataType::Implicit { signing, .. } => {
                    return signing == Some(Signing::Signed);
                }
                DataType::IntegerAtom { kind, signing, .. } => {
                    return match signing {
                        Some(s) => s == Signing::Signed,
                        None => kind != IntegerAtomType::Time,
                    };
                }
                DataType::Struct(su) => {
                    return su.dimensions.is_empty() && su.signing == Some(Signing::Signed);
                }
                _ => return false,
            }
        }
        false
    }

    /// Whether every bit of `dt` is 2-state (§6.11.2).
    fn two_state(&mut self, dt: &DataType) -> bool {
        let mut cur = dt.clone();
        for _ in 0..64 {
            match cur {
                DataType::TypeReference { ref name, .. } => match self.r.typedef_target(name) {
                    Some(t) => cur = t,
                    None => return false,
                },
                DataType::IntegerVector { kind, .. } => return kind == IntegerVectorType::Bit,
                DataType::IntegerAtom { kind, .. } => return !atom_shape(kind).1,
                DataType::Enum(e) => match e.base_type {
                    Some(b) => cur = *b,
                    None => return true,
                },
                DataType::Struct(su) => {
                    return su.members.iter().all(|m| self.two_state(&m.data_type));
                }
                _ => return false,
            }
        }
        false
    }

    /// §6.22.1 matching types, as used by pattern type keys: named types
    /// match their targets, a simple bit vector matches a built-in of the
    /// same width, signing and state, and a struct, union or enum matches
    /// only its own declaration.
    fn types_match(&mut self, a: &DataType, b: &DataType) -> bool {
        match (self.signature(a), self.signature(b)) {
            (Some(x), Some(y)) => x == y,
            _ => false,
        }
    }

    /// §6.22.1(f): one unpacked dimension's matching signature: the array
    /// kind, fixed bounds, queue bound, or associative index type.
    fn unpacked_dim_sig(&mut self, d: &UnpackedDimension) -> Option<DimSig> {
        Some(match d {
            UnpackedDimension::Range { left, right, .. } => {
                DimSig::Fixed(self.r.const_i64(left)?, self.r.const_i64(right)?)
            }
            UnpackedDimension::Expression { expr, .. } => {
                let n = self.r.const_i64(expr)?;
                (n > 0).then_some(DimSig::Fixed(0, n - 1))?
            }
            UnpackedDimension::Unsized(_) => DimSig::Dynamic,
            UnpackedDimension::Queue { max_size, .. } => DimSig::Queue(match max_size {
                Some(e) => Some(self.r.const_i64(e)?),
                None => None,
            }),
            UnpackedDimension::Associative { data_type, .. } => DimSig::Assoc(match data_type {
                Some(dt) => Some(Box::new(self.signature(dt)?)),
                None => None,
            }),
        })
    }

    fn signature(&mut self, dt: &DataType) -> Option<TypeSig> {
        let mut dims: Vec<DimSig> = Vec::new();
        let mut owned: Option<DataType> = None;
        for _ in 0..64 {
            let cur = owned.as_ref().unwrap_or(dt);
            match cur {
                DataType::TypeReference {
                    name, dimensions, ..
                } if dimensions.is_empty() => {
                    if let Some((unpacked, elem)) = self.r.typedef_unpacked(name) {
                        for d in &unpacked {
                            dims.push(self.unpacked_dim_sig(d)?);
                        }
                        owned = Some(elem);
                    } else {
                        owned = Some(self.r.typedef_target(name)?);
                    }
                }
                DataType::IntegerVector {
                    kind,
                    signing,
                    dimensions,
                    ..
                } if dimensions.len() <= 1 => {
                    let state = if *kind == IntegerVectorType::Bit { 2 } else { 4 };
                    let signed = *signing == Some(Signing::Signed);
                    let leaf = match dimensions.first() {
                        Some(d) => {
                            let (left, right) = self.dim(d)?;
                            TypeSigLeaf::Vector {
                                state,
                                signed,
                                left,
                                right,
                            }
                        }
                        None => TypeSigLeaf::Bit { state, signed },
                    };
                    return Some(TypeSig { dims, leaf });
                }
                DataType::Implicit {
                    signing,
                    dimensions,
                    ..
                } if dimensions.len() <= 1 => {
                    let signed = *signing == Some(Signing::Signed);
                    let leaf = match dimensions.first() {
                        Some(d) => {
                            let (left, right) = self.dim(d)?;
                            TypeSigLeaf::Vector {
                                state: 4,
                                signed,
                                left,
                                right,
                            }
                        }
                        None => TypeSigLeaf::Bit { state: 4, signed },
                    };
                    return Some(TypeSig { dims, leaf });
                }
                DataType::IntegerAtom { kind, signing, .. } => {
                    let (w, four_state) = atom_shape(*kind);
                    let signed = match signing {
                        Some(s) => *s == Signing::Signed,
                        None => *kind != IntegerAtomType::Time,
                    };
                    let state = if four_state { 4 } else { 2 };
                    return Some(TypeSig {
                        dims,
                        leaf: TypeSigLeaf::Vector {
                            state,
                            signed,
                            left: i64::from(w) - 1,
                            right: 0,
                        },
                    });
                }
                DataType::Real { kind, .. } => {
                    use crate::ast::types::RealType;

                    // IEEE 1800-2023 §6.12 treats real and realtime as synonyms.
                    let leaf = match kind {
                        RealType::Real | RealType::RealTime => TypeSigLeaf::Real,
                        RealType::ShortReal => TypeSigLeaf::ShortReal,
                    };
                    return Some(TypeSig { dims, leaf });
                }
                DataType::Simple { kind, .. } => {
                    return Some(TypeSig {
                        dims,
                        leaf: TypeSigLeaf::Simple(*kind),
                    });
                }
                // A struct, union or enum matches only its own declaration,
                // named by its span and members; a synthesized one has none.
                DataType::Struct(su) if su.dimensions.is_empty() => {
                    if su.span == crate::ast::Span::dummy() {
                        return None;
                    }
                    let members = su
                        .members
                        .iter()
                        .flat_map(|m| m.declarators.iter().map(|d| d.name.name.clone()))
                        .collect();
                    return Some(TypeSig {
                        dims,
                        leaf: TypeSigLeaf::Struct(
                            su.span.start as usize,
                            su.span.end as usize,
                            members,
                        ),
                    });
                }
                DataType::Enum(e) if e.dimensions.is_empty() => {
                    if e.span == crate::ast::Span::dummy() {
                        return None;
                    }
                    let members = e.members.iter().map(|m| m.name.name.clone()).collect();
                    return Some(TypeSig {
                        dims,
                        leaf: TypeSigLeaf::Enum(
                            e.span.start as usize,
                            e.span.end as usize,
                            members,
                        ),
                    });
                }
                // A packed array: its outer dimension, then its element.
                other => match self.view(other)? {
                    Shape::Array { left, right, elem } => {
                        dims.push(DimSig::Packed(left, right));
                        owned = Some(elem);
                    }
                    _ => return None,
                },
            }
        }
        None
    }
}

/// Width and 4-state-ness of an integer atom (§6.11).
fn atom_shape(kind: IntegerAtomType) -> (u32, bool) {
    match kind {
        IntegerAtomType::Byte => (8, false),
        IntegerAtomType::ShortInt => (16, false),
        IntegerAtomType::Int => (32, false),
        IntegerAtomType::LongInt => (64, false),
        IntegerAtomType::Integer => (32, true),
        IntegerAtomType::Time => (64, true),
    }
}

pub(crate) fn ident_expr(id: &crate::ast::Identifier) -> Expression {
    use crate::ast::expr::{HierPathSegment, HierarchicalIdentifier};
    Expression::new(
        ExprKind::Ident(Box::new(HierarchicalIdentifier {
            root: None,
            module_scoped: false,
            path: vec![HierPathSegment {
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

pub(crate) fn parse_type_name_str(name: &str) -> TypeName {
    let span = crate::ast::Span::dummy();
    let mut parts: Vec<&str> = name.split("::").collect();
    let leaf = parts.pop().unwrap_or(name);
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
    TypeName {
        scopes,
        name: crate::ast::Identifier {
            name: leaf.to_string(),
            span,
        },
        span,
        bound: Default::default(),
    }
}

#[derive(PartialEq, Eq)]
enum TypeSigLeaf {
    Bit {
        state: u8,
        signed: bool,
    },
    Vector {
        state: u8,
        signed: bool,
        left: i64,
        right: i64,
    },
    Real,
    ShortReal,
    Simple(crate::ast::types::SimpleType),
    Struct(usize, usize, Vec<String>),
    Enum(usize, usize, Vec<String>),
}

#[derive(PartialEq, Eq)]
enum DimSig {
    Packed(i64, i64),
    Fixed(i64, i64),
    Dynamic,
    Queue(Option<i64>),
    Assoc(Option<Box<TypeSig>>),
}

#[derive(PartialEq, Eq)]
struct TypeSig {
    dims: Vec<DimSig>,
    leaf: TypeSigLeaf,
}

/// §6.22.1 matching of `a` carrying declarator unpacked dimensions
/// `a_dims` (left/right bounds, in declared order) against `b` likewise.
pub(crate) fn types_match_with_unpacked(
    a: &DataType,
    a_dims: &[(i64, i64)],
    b: &DataType,
    b_dims: &[(i64, i64)],
    r: &mut dyn PatternTypeResolver,
) -> bool {
    let mut builder = PlanBuilder {
        r,
        uncovered: false,
    };
    let sig = |builder: &mut PlanBuilder<'_>, dt: &DataType, dims: &[(i64, i64)]| {
        let mut sig = builder.signature(dt)?;
        let mut all: Vec<DimSig> = dims.iter().map(|&(l, r)| DimSig::Fixed(l, r)).collect();
        all.append(&mut sig.dims);
        sig.dims = all;
        Some(sig)
    };
    match (sig(&mut builder, a, a_dims), sig(&mut builder, b, b_dims)) {
        (Some(x), Some(y)) => x == y,
        _ => false,
    }
}

pub(crate) fn keyed_type_name(
    k: &Expression,
    members: &[String],
    r: &mut dyn PatternTypeResolver,
) -> Option<String> {
    if let ExprKind::Ident(h) = &k.kind
        && h.path.len() == 1
        && h.root.is_none()
    {
        let n = h.path[0].name.name.as_str();
        if !members.iter().any(|m| m == n) && r.is_type_name(n) {
            return Some(n.to_string());
        }
        return None;
    }
    let key = scoped_name_key(k)?;
    if r.is_type_name(&key) {
        Some(key)
    } else {
        None
    }
}

pub(crate) fn scoped_type_ref(name: &str) -> DataType {
    let span = crate::ast::Span::dummy();
    DataType::TypeReference {
        name: Box::new(parse_type_name_str(name)),
        dimensions: Vec::new(),
        type_args: Vec::new(),
        span,
    }
}

pub(crate) fn type_ref(name: &str) -> DataType {
    let span = crate::ast::Span::dummy();
    DataType::TypeReference {
        name: Box::new(TypeName {
            scopes: Vec::new(),
            name: crate::ast::Identifier {
                name: name.to_string(),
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
