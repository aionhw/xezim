//! Assignment-compatibility checks (part of the second-pass should-fail lint,
//! see `should_fail_lint`).
//!
//! The elaborator converts freely between types; these LRM rules reject an
//! assignment outright:
//!
//! - §6.19.3: an enum variable takes only a value of its own enum type — a
//!   member, a variable or expression of that type, or an explicit cast.
//! - §8.15: a class handle takes only a handle of its own class or of a class
//!   derived from it; a base-class handle needs `$cast`.
//! - §7.6: an unpacked array takes only an unpacked array of the same shape
//!   whose element type is equivalent (§6.22.2), never a packed value.
//! - §8.7: `new` without brackets constructs a class (or covergroup) handle.
//! - §26.3: `P::name` names an item declared in package `P`; a task, or a
//!   void function, is not called in an expression (§13.3, §13.4.1).
//! - A declaration's range, a parameter's value, a part-select's bounds and
//!   the selects of a continuous-assignment target are constant expressions
//!   (§6.20, §7.4, §11.5.1, §10.3): they cannot read a variable or a net.
//! - §6.21: an automatic variable is not written by a nonblocking assignment
//!   and not used in a procedural continuous assignment, whose target is a
//!   whole variable (§10.6.1).
//! - §6.19: an enum's base type is an integer atom type, or an integer vector
//!   type with one packed dimension at most; §7.2.1: every member of a packed
//!   struct or union is packed.
//! - A struct member reference names a member of the struct (§7.2), and an
//!   assignment target is a variable or net, not a parameter or other
//!   constant (§6.20).
//! - §11.4.12: a replication count is a non-negative, known constant, and a
//!   zero-count replication stands only beside a sized operand of a
//!   concatenation; a concatenation takes no real operand. §6.24.1: a casting
//!   size is positive; `$signed`/`$unsigned` take an integral argument.
//! - §26.6: `export P::n` exports a name the package imported from `P` and
//!   does not declare itself.
//!
//! The same rules apply to declaration initializers, `return` values and
//! subroutine input arguments, which are assignments too (§13.5).
//!
//! Types are inferred from the AST with lexical scoping. Anything not known
//! for certain — a parameter-sized width, a hierarchical or package-scoped
//! name, a cast, a parameterized class, a class whose base is not visible —
//! is `Unknown` and never produces an error.

use std::rc::Rc;
use xezim_core::hasher::{HashMap, HashSet};

use xezim_core::SourceDefinition;
use xezim_core::ast::Span;
use xezim_core::ast::decl::{
    ClassDeclaration, ClassItem, ClassMethodKind, FunctionDeclaration, FunctionPort,
    ImportDeclaration, ModuleItem, PackageItem, ParameterDeclaration, ParameterKind,
    TaskDeclaration, TypedefDeclaration,
};
use xezim_core::ast::expr::{
    BinaryOp, ExprKind, Expression, NumberBase, NumberLiteral, RangeKind, UnaryOp,
};
use xezim_core::ast::module::PortList;
use xezim_core::ast::stmt::{ForInit, Pattern, ProceduralContinuous, Statement, StatementKind, UniquePriority};
use xezim_core::ast::types::{
    DataType, EnumType, IntegerAtomType, IntegerVectorType, Lifetime, PackedDimension,
    PortDirection, RealType, Signing, SimpleType, StructUnionKind, StructUnionType, TypeName,
    UnpackedDimension,
};
use xezim_core::elaborate::ElaboratedModule;

use crate::should_fail_lint::{GenReach, GenerateSelection};

#[derive(Clone, Debug, PartialEq)]
enum Ty {
    Unknown,
    /// A scalar handle whose members the lint does not model: `virtual ifc`
    /// (§25.9) or the built-in `process` (§9.7).
    Handle,
    /// Packed integral value; `bits` only when every dimension is a literal.
    Int {
        bits: Option<u64>,
        signed: bool,
        four: bool,
        atom: bool,
    },
    /// One enum declaration: `key` identifies it, `name` is for messages.
    Enum {
        key: Rc<str>,
        name: Rc<str>,
        bits: Option<u64>,
    },
    Real {
        short: bool,
    },
    Str,
    Event,
    Chandle,
    Class(Rc<str>),
    Null,
    Void,
    Struct(Rc<StructTy>),
    /// §7.4.1: a packed array of enums or packed structs. As a whole it is
    /// an integral vector (`flat`); selecting one element (§7.4.4) gives the
    /// element type, here one dimension in.
    PackedArray {
        bits: Option<u64>,
        elem: Box<Ty>,
    },
    /// Unpacked dimensions, outermost first, around a non-unpacked element.
    Unpacked {
        dims: Vec<Dim>,
        elem: Box<Ty>,
    },
}

#[derive(Debug, PartialEq)]
struct StructTy {
    key: String,
    /// The typedef that declares it, for messages.
    name: String,
    packed: bool,
    tagged: bool,
    has_untagged_union: bool,
    has_dynamic_or_handle: bool,
    packed_bits: Option<u64>,
    members: Vec<(String, Ty)>,
}

/// A folded constant: a known integer, or a value with x/z bits.
#[derive(Clone, Copy, PartialEq)]
enum CVal {
    Int(i64),
    Xz,
}

/// What a typedef names, as an enum base type (§6.19).
#[derive(Clone, Copy)]
enum BaseKind {
    Atom,
    Vector,
    Illegal(&'static str),
}

#[derive(Clone, Debug, PartialEq)]
enum AssocKey {
    Wildcard,
    Str,
    Int {
        bits: Option<u64>,
        signed: bool,
        four: bool,
    },
    Class(Rc<str>),
    Enum(Rc<str>),
    Struct(String),
}

#[derive(Clone, Debug, PartialEq)]
enum Dim {
    Fixed { len: Option<u64>, desc: Option<bool> },
    Dynamic,
    Queue,
    Assoc(Option<AssocKey>),
}

impl Ty {
    fn int(bits: Option<u64>, signed: bool, four: bool) -> Ty {
        Ty::Int {
            bits,
            signed,
            four,
            atom: false,
        }
    }

    fn atom(bits: Option<u64>, signed: bool, four: bool) -> Ty {
        Ty::Int {
            bits,
            signed,
            four,
            atom: true,
        }
    }

    /// Integral in the §6.11.1 sense (packed), which an enum or an unpacked
    /// array can never take implicitly.
    fn is_packed_value(&self) -> bool {
        match self {
            Ty::Int { .. } | Ty::Enum { .. } | Ty::PackedArray { .. } => true,
            Ty::Struct(s) => s.packed,
            _ => false,
        }
    }

    /// The type as a whole value: a packed array of enums or structs is a
    /// 4-state integral vector (§7.4.1); only an element select keeps the
    /// element type (`index_ty`).
    fn flat(&self) -> std::borrow::Cow<'_, Ty> {
        match self {
            Ty::PackedArray { bits, .. } => std::borrow::Cow::Owned(Ty::int(*bits, false, true)),
            t => std::borrow::Cow::Borrowed(t),
        }
    }

    fn describe(&self) -> String {
        match self {
            Ty::PackedArray { .. } => self.flat().describe(),
            Ty::Int {
                bits, signed, four, ..
            } => {
                let base = if *four { "logic" } else { "bit" };
                let sign = if *signed { " signed" } else { "" };
                match bits {
                    Some(1) => format!("{base}{sign}"),
                    Some(n) => format!("{base}{sign} [{}:0]", n - 1),
                    None => format!("{base}{sign} vector"),
                }
            }
            Ty::Enum { name, .. } => format!("enum {name}"),
            Ty::Real { short: true } => "shortreal".into(),
            Ty::Real { short: false } => "real".into(),
            Ty::Str => "string".into(),
            Ty::Event => "event".into(),
            Ty::Chandle => "chandle".into(),
            Ty::Class(c) => format!("class {c}"),
            Ty::Null => "null".into(),
            Ty::Void => "void".into(),
            Ty::Struct(s) => {
                if s.packed {
                    "packed struct".into()
                } else {
                    "unpacked struct".into()
                }
            }
            Ty::Unpacked { dims, elem } => {
                let mut s = elem.describe();
                s.push_str(" $");
                for d in dims {
                    match d {
                        Dim::Fixed { len: Some(n), .. } => s.push_str(&format!("[{n}]")),
                        Dim::Fixed { len: None, .. } => s.push_str("[N]"),
                        Dim::Dynamic => s.push_str("[]"),
                        Dim::Queue => s.push_str("[$]"),
                        Dim::Assoc(_) => s.push_str("[*]"),
                    }
                }
                s
            }
            Ty::Unknown => "unknown".into(),
            Ty::Handle => "handle".into(),
        }
    }
}

/// Separator between a class's base name and its `#(...)` specialization
/// signature in a tagged `Ty::Class` (§8.25). Distinct specializations of
/// one class are distinct handle types for assignment (§8.25 / §8.15). The
/// separator cannot occur in an SV identifier.
const SPEC_TAG: &str = "#<";

/// Strip a `#(...)`-style specialization suffix from a class type name
/// (`C#<1>` → `C`); bare names pass through unchanged (§8.25).
fn class_base(n: &str) -> &str {
    match n.find(SPEC_TAG) {
        Some(i) => &n[..i],
        None => n,
    }
}

/// A unique class's bare spelling and its package-qualified spelling can
/// reach this pass through different declaration paths (§6.22.1, §26.3).
fn same_class_base(a: &str, b: &str, names: &HashMap<String, usize>) -> bool {
    let (a, b) = (class_base(a), class_base(b));
    a == b || [(a, b), (b, a)].into_iter().any(|(bare, scoped)| {
        !bare.contains("::")
            && scoped.rsplit_once("::").is_some_and(|(_, leaf)| leaf == bare)
            && names.get(bare) == Some(&1)
    })
}

/// `n` names a DIFFERENT EXPLICIT `#(...)` specialization of the same base
/// class (the LHS target `n` carries a specialization tag).
fn is_tagged_class(n: &str) -> bool {
    n.contains(SPEC_TAG)
}

/// The specialization signature text a tagged `C#<...>` carries (`C#<1>` →
/// `Some("1")`); `None` for a bare (un-specialized) class name.
fn class_tag_sig(n: &str) -> Option<&str> {
    let i = n.find(SPEC_TAG)?;
    n[i + SPEC_TAG.len()..].strip_suffix('>')
}

/// Wrap `base` in unpacked dimensions (outermost first).
fn with_dims(base: Ty, dims: &[UnpackedDimension]) -> Ty {
    if dims.is_empty() || base == Ty::Unknown {
        return base;
    }
    let mut out: Vec<Dim> = dims.iter().map(unpacked_dim).collect();
    let elem = match base {
        Ty::Unpacked { dims: inner, elem } => {
            out.extend(inner);
            *elem
        }
        other => other,
    };
    Ty::Unpacked {
        dims: out,
        elem: Box::new(elem),
    }
}

fn unpacked_dim(d: &UnpackedDimension) -> Dim {
    match d {
        UnpackedDimension::Range { left, right, .. } => {
            match (lit_i64(left), lit_i64(right)) {
                (Some(l), Some(r)) => Dim::Fixed {
                    len: Some(l.abs_diff(r) + 1),
                    desc: Some(l > r),
                },
                _ => Dim::Fixed {
                    len: None,
                    desc: None,
                },
            }
        }
        UnpackedDimension::Expression { expr, .. } => Dim::Fixed {
            len: lit_i64(expr).and_then(|n| u64::try_from(n).ok()),
            desc: Some(false),
        },
        UnpackedDimension::Unsized(_) => Dim::Dynamic,
        UnpackedDimension::Queue { .. } => Dim::Queue,
        UnpackedDimension::Associative { data_type: None, .. } => {
            Dim::Assoc(Some(AssocKey::Wildcard))
        }
        UnpackedDimension::Associative { .. } => Dim::Assoc(None),
    }
}

/// A literal integer expression (no identifiers), folded.
fn lit_i64(e: &Expression) -> Option<i64> {
    match &e.kind {
        ExprKind::Number(bx_number) if matches!(&**bx_number, NumberLiteral::Integer { .. }) => {let NumberLiteral::Integer {  value, base, ..  } = &**bx_number else { unreachable!() };
            let radix = match base {
                NumberBase::Decimal => 10,
                NumberBase::Binary => 2,
                NumberBase::Octal => 8,
                NumberBase::Hex => 16,
            };
            if value.contains('_') {
                i64::from_str_radix(&value.replace('_', ""), radix).ok()
            } else {
                i64::from_str_radix(value, radix).ok()
            }
        }
        ExprKind::Paren(i) => lit_i64(i),
        ExprKind::Unary {
            op: UnaryOp::Minus,
            operand,
        } => lit_i64(operand).map(|v| -v),
        ExprKind::Binary { op, left, right } => {
            let (l, r) = (lit_i64(left)?, lit_i64(right)?);
            match op {
                BinaryOp::Add => l.checked_add(r),
                BinaryOp::Sub => l.checked_sub(r),
                BinaryOp::Mul => l.checked_mul(r),
                _ => None,
            }
        }
        _ => None,
    }
}

fn packed_bits(dims: &[PackedDimension]) -> Option<u64> {
    let mut bits: u64 = 1;
    for d in dims {
        match d {
            PackedDimension::Range { left, right, .. } => {
                bits = bits.checked_mul(lit_i64(left)?.abs_diff(lit_i64(right)?) + 1)?
            }
            PackedDimension::Unsized(_) => return None,
        }
    }
    Some(bits)
}

/// `elem` wrapped in packed `dims` (outermost first), one `PackedArray`
/// level per dimension.
fn packed_array(elem: Ty, dims: &[PackedDimension]) -> Ty {
    let mut t = elem;
    for d in dims.iter().rev() {
        let bits = ty_packed_bits(&t).zip(packed_bits(std::slice::from_ref(d)));
        t = Ty::PackedArray {
            bits: bits.and_then(|(a, b)| a.checked_mul(b)),
            elem: Box::new(t),
        };
    }
    t
}

struct Sig {
    ret: Ty,
    ports: Vec<PortSig>,
    is_task: bool,
}

struct PortSig {
    name: String,
    dir: PortDirection,
    ty: Ty,
    has_default: bool,
}

#[derive(Clone)]
struct ClassInfo {
    base: Option<String>,
    implements: Vec<String>,
    /// Parameterized, or extends a specialization: identity is not the name.
    param: bool,
    interface: bool,
    props: HashMap<String, Ty>,
    types: HashMap<String, Ty>,
    methods: HashMap<String, Rc<Sig>>,
    params: Vec<ClassParam>,
    /// Other member names: constraints, covergroups, nested classes,
    /// parameters and enum literals declared in the class scope.
    others: HashSet<String>,
    /// Class-body `parameter` / `localparam` names (never assignable through a handle).
    const_params: HashSet<String>,
    /// §8.23: members of the enums written in class-body parameters, which
    /// `C::MEMBER` names. `None` when one is ranged, so not all are known.
    param_enums: Option<HashSet<String>>,
    /// Holds a member this pass cannot name (a ranged enum literal).
    open: bool,
}

/// §8.25: the base of a specialization level, as `spec_parent` finds it.
enum SpecParent {
    /// The base class with the level's arguments substituted into it.
    Level(String, Vec<String>),
    /// The class declares no base: the inheritance chain is complete.
    Root,
    /// This pass cannot spell the hop, so the relation is not known.
    Unknown,
}

#[derive(Clone)]
struct ClassParam {
    name: String,
    is_type: bool,

    /// Whether the header `#(...)` parameter declares a default value (§8.25
    /// / §6.20.2). A parameter with no default is *required* — a bare use of
    /// the parameterized class without `#(...)` override is illegal.
    has_default: bool,
    /// The declared default, used to resolve a bare (un-specialized) `C`
    /// handle to its default specialization when checking §8.25 assignment
    /// compatibility.
    default: Option<ParamDefault>,
    /// The declared type, of a value parameter.
    kind: ParamKind,
}

/// What the declared type of a value parameter does to its argument
/// (§6.20.2).
#[derive(Clone)]
enum ParamKind {
    Int { bits: u64, signed: bool },
    /// Packed ranges that name earlier parameters of the class.
    Ranged { dims: Vec<(Expression, Expression)>, signed: bool },
    /// `parameter P = ...`: the type of the value.
    Untyped,
    Real,
    Str,
    Enum,
    /// A type this pass does not know.
    Other,
}

#[derive(Clone)]
enum ParamDefault {
    Data(Box<Expression>),
    /// With its signature, read in the scope of the class.
    Type(Box<DataType>, String),
}

#[derive(Default)]
struct Scope {
    vars: HashMap<String, Ty>,
    // §12.7.3 needs the declared dimensions even when Ty flattens packed values.
    array_rank: HashMap<String, usize>,
    foreach_indices: HashSet<String>,
    types: HashMap<String, Ty>,
    subs: HashMap<String, Option<Rc<Sig>>>,
    /// Variables, nets and ports — unlike parameters, genvars and enum
    /// members, never part of a constant expression.
    nonconst: HashSet<String>,
    /// Automatic variables (§6.21).
    autos: HashSet<String>,
    /// Typedefs as enum base types.
    bases: HashMap<String, BaseKind>,
    /// Values of parameters that cannot be overridden here (localparams, and
    /// parameters of a definition nothing instantiates).
    consts: HashMap<String, CVal>,
    /// The values in `consts` converted to the declared type (§6.20.2), for
    /// parameters whose type is known here.
    arg_consts: HashMap<String, i64>,
    /// The scope of a parameterized class: its constants have a value per
    /// specialization (§8.25).
    generic: bool,
    /// Block-level `static` declarations, which may be `localparam`s (the
    /// parser gives both one shape): neither constant nor variable here.
    unsure: HashSet<String>,
    /// A class scope whose ancestry is not fully visible: an unqualified name
    /// may be an inherited member, so a lookup that reaches it gives up.
    opaque: bool,
    /// User-defined nettype names declared here (§6.6.5).
    nettypes: HashSet<String>,
    /// Variables/nets declared with a user-defined nettype type: a force on a
    /// bit/part/member-select of one must drive the whole net (§10.6.2).
    nettype_nets: HashSet<String>,
}

enum Layer<'a> {
    Shared(&'a Scope),
    Own(Scope),
}

impl Layer<'_> {
    fn get(&self) -> &Scope {
        match self {
            Layer::Shared(s) => s,
            Layer::Own(s) => s,
        }
    }
}

/// What the checker knows about the rest of the design.
struct Env<'e> {
    class_names: &'e HashMap<String, usize>,
    packages: &'e HashMap<String, Scope>,
    unit: Option<&'e Scope>,
    classes: &'e HashMap<String, Option<Rc<ClassInfo>>>,
    /// The classes whose parameter lists `class_spec_sig` reads: known
    /// before `classes`, while types are still collected.
    params: &'e HashMap<String, Option<Rc<ClassInfo>>>,
    /// Every name each package declares; None when it re-exports or holds
    /// items this pass does not model.
    pkg_members: &'e HashMap<String, Option<HashSet<String>>>,
}

struct Ck<'a> {
    env: Env<'a>,
    elab: &'a ElaboratedModule,
    owner: String,
    stack: Vec<Layer<'a>>,
    cur_class: Option<String>,
    /// Inside an out-of-block method body (`function c::f`), where `this`
    /// is of class `c`, not of `cur_class`.
    scoped_body: bool,
    ret: Option<Ty>,
    /// Inside an automatic task or function (§6.21).
    auto_ctx: bool,
    in_foreach: bool,
    /// The definition is declared `automatic`.
    default_auto: bool,
    /// Declarations whose legality was already reported (a type is resolved
    /// once per use).
    seen: HashSet<usize>,
    /// Parameters of the definition keep their declared values (nothing
    /// instantiates it, so nothing overrides them).
    params_fixed: bool,
    /// Inside a generate block, which may not be elaborated: counts that
    /// depend on a parameter are not judged there.
    gen_depth: u32,
    /// The conditional generate branches the elaborated design selects
    /// (§27.5); a branch no instance selects is not checked.
    gen_sel: Option<&'a GenerateSelection<'a>>,
    /// The definition is outside the hierarchy of the selected top, so no
    /// conditional generate branch of it is elaborated (§23.3.1, §27.5).
    outside_hierarchy: bool,
    /// The instances that elaborate the generate branch being walked (see
    /// `GenReach`); a nested construct is decided for those only.
    gen_reach: GenReach,
    /// Stack depth of the definition's own scope: a name declared above it
    /// is local to a generate block (or a genvar), which the elaborated
    /// parameter tables do not key by its bare name.
    body_depth: usize,
    /// The concatenation being walked as an unpacked array concatenation
    /// (§10.10): the right-hand side of an assignment to an unpacked array.
    unpacked_concat: Option<Span>,
    /// Pointer to the `expr` head of an enclosing `ExprKind::WithClause`.
    with_head: Option<usize>,
    /// Pointer to the `func` expression of an enclosing `ExprKind::Call`.
    call_func: Option<usize>,
    /// Packages a check actually read (`self.env.packages`), so Phase 1 can skip
    /// re-running packages that never depend on other packages.
    read_packages: std::cell::Cell<bool>,
    /// Pattern identifiers bound by an earlier clause of an enclosing
    /// `&&&` cond_predicate chain (§12.6.2). A bound pattern variable shadows
    /// an outer symbol of the same name in later clauses, so its subject type
    /// is the bound pattern's, not the outer symbol's.
    cond_binds: HashSet<String>,
    errs: Vec<String>,
}

impl<'a> Ck<'a> {
    fn new(env: Env<'a>, elab: &'a ElaboratedModule, owner: &str) -> Self {
        let mut stack = Vec::new();
        if let Some(u) = env.unit {
            stack.push(Layer::Shared(u));
        }
        Ck {
            env,
            elab,
            owner: owner.to_string(),
            stack,
            cur_class: None,
            scoped_body: false,
            ret: None,
            auto_ctx: false,
            in_foreach: false,
            default_auto: false,
            seen: HashSet::default(),
            params_fixed: false,
            gen_depth: 0,
            gen_sel: None,
            outside_hierarchy: false,
            gen_reach: None,
            body_depth: usize::MAX,
            unpacked_concat: None,
            with_head: None,
            call_func: None,
            read_packages: std::cell::Cell::new(false),
            cond_binds: HashSet::default(),
            errs: Vec::new(),
        }
    }

    fn push(&mut self) {
        self.stack.push(Layer::Own(Scope::default()));
    }

    fn pop(&mut self) -> Scope {
        match self.stack.pop() {
            Some(Layer::Own(s)) => s,
            _ => Scope::default(),
        }
    }

    fn top(&mut self) -> &mut Scope {
        if !matches!(self.stack.last(), Some(Layer::Own(_))) {
            self.push();
        }
        match self.stack.last_mut() {
            Some(Layer::Own(s)) => s,
            _ => unreachable!(),
        }
    }

    fn lookup_var(&self, n: &str) -> Option<Ty> {
        Some(self.var_binding(n)?.1.clone())
    }

    fn var_binding(&self, n: &str) -> Option<(&Scope, &Ty)> {
        for l in self.stack.iter().rev() {
            let s = l.get();
            if let Some(ty) = s.vars.get(n) {
                return Some((s, ty));
            }
            if s.opaque {
                return None;
            }
        }
        None
    }

    fn lookup_type(&self, n: &str) -> Option<Ty> {
        for l in self.stack.iter().rev() {
            let s = l.get();
            if let Some(t) = s.types.get(n) {
                return Some(t.clone());
            }
            if s.opaque {
                return Some(Ty::Unknown);
            }
        }
        None
    }

    fn lookup_sub(&self, n: &str) -> Option<Rc<Sig>> {
        for l in self.stack.iter().rev() {
            let s = l.get();
            if let Some(t) = s.subs.get(n) {
                return t.clone();
            }
            // Any other name in scope (a variable, a type) hides it too.
            if s.opaque || s.vars.contains_key(n) || s.types.contains_key(n) {
                return None;
            }
        }
        None
    }

    fn is_class_name(&self, n: &str) -> bool {
        self.env.class_names.get(class_base(n)) == Some(&1)
    }

    fn class(&self, n: &str) -> Option<&Rc<ClassInfo>> {
        self.env.classes.get(class_base(n)).and_then(|c| c.as_ref())
    }

    /// The class `n` with its parameter list.
    fn param_class(&self, n: &str) -> Option<&Rc<ClassInfo>> {
        self.env.params.get(class_base(n)).and_then(|c| c.as_ref())
    }

    // ---- types -------------------------------------------------------------

    fn resolve(&mut self, dt: &DataType) -> Ty {
        match dt {
            DataType::IntegerAtom { kind, signing, .. } => {
                let (bits, four) = match kind {
                    IntegerAtomType::Byte => (8, false),
                    IntegerAtomType::ShortInt => (16, false),
                    IntegerAtomType::Int => (32, false),
                    IntegerAtomType::LongInt => (64, false),
                    IntegerAtomType::Integer => (32, true),
                    IntegerAtomType::Time => (64, true),
                };
                let signed = match signing {
                    Some(Signing::Signed) => true,
                    Some(Signing::Unsigned) => false,
                    None => *kind != IntegerAtomType::Time,
                };
                Ty::atom(Some(bits), signed, four)
            }
            DataType::IntegerVector {
                kind,
                signing,
                dimensions,
                ..
            } => Ty::int(
                packed_bits(dimensions),
                *signing == Some(Signing::Signed),
                *kind != IntegerVectorType::Bit,
            ),
            DataType::Implicit {
                signing,
                dimensions,
                ..
            } => Ty::int(
                packed_bits(dimensions),
                *signing == Some(Signing::Signed),
                true,
            ),
            DataType::Real { kind, .. } => Ty::Real {
                short: *kind == RealType::ShortReal,
            },
            DataType::Simple {
                kind: SimpleType::String,
                ..
            } => Ty::Str,
            DataType::Simple {
                kind: SimpleType::Event,
                ..
            } => Ty::Event,
            DataType::Simple {
                kind: SimpleType::Chandle,
                ..
            } => Ty::Chandle,
            DataType::Void(_) => Ty::Void,
            DataType::Enum(et) => self.resolve_enum(et, None),
            DataType::Struct(su) => {
                let mut members = Vec::new();
                for m in &su.members {
                    let t = self.resolve(&m.data_type);
                    for d in &m.declarators {
                        let mt = self.with_resolved_dims(t.clone(), &d.dimensions);
                        members.push((d.name.name.clone(), mt));
                    }
                }
                if su.packed || su.soft {
                    self.check_packed_members(su, &members);
                }
                let is_untagged_union = su.kind == StructUnionKind::Union && !su.tagged;
                if is_untagged_union {
                    self.check_untagged_union_members(su, &members);
                }
                let has_untagged_union = is_untagged_union
                    || members.iter().any(|(_, t)| ty_has_untagged_union(t))
                    || su.members.iter().any(|m| {
                        matches!(&m.data_type, DataType::Struct(inner) if inner.kind == StructUnionKind::Union && !inner.tagged)
                    });
                let has_dynamic_or_handle =
                    members.iter().any(|(_, t)| ty_has_dynamic_or_handle(t));
                let packed_bits = if su.packed {
                    if su.kind == StructUnionKind::Union {
                        let max_w = members
                            .iter()
                            .map(|(_, t)| ty_packed_bits(t))
                            .try_fold(0u64, |acc, b| b.map(|v| acc.max(v)));
                        if su.tagged {
                            let tag_w = if members.len() <= 1 {
                                1u64
                            } else {
                                (members.len() as u64 - 1).ilog2() as u64 + 1
                            };
                            max_w.map(|m| m + tag_w)
                        } else {
                            max_w
                        }
                    } else {
                        members
                            .iter()
                            .map(|(_, t)| ty_packed_bits(t))
                            .try_fold(0u64, |acc, b| b.map(|v| acc + v))
                    }
                } else {
                    None
                };
                self.check_struct_member_defaults(su, has_untagged_union);
                if !su.dimensions.is_empty() {
                    return Ty::Unknown;
                }
                Ty::Struct(Rc::new(StructTy {
                    key: format!("struct@{}", su.span.start),
                    name: String::new(),
                    packed: su.packed,
                    tagged: su.tagged,
                    has_untagged_union,
                    has_dynamic_or_handle,
                    packed_bits,
                    members,
                }))
            }
            DataType::TypeReference {
                name,
                dimensions,
                type_args,
                span,
            } => {
                let n = name.name.name.as_str();
                if n == "weak_reference"
                    && (name.scopes.is_empty()
                        || (name.scopes.len() == 1 && name.scopes[0].name.name == "std"))
                {
                    self.check_weak_reference_type_args(*span, type_args);
                    let ty = if type_args.is_empty() {
                        Ty::Class("weak_reference".into())
                    } else {
                        Ty::Class(
                            format!("weak_reference{SPEC_TAG}{}>", self.type_args_sig(type_args))
                                .into(),
                        )
                    };
                    return if dimensions.is_empty() {
                        ty
                    } else {
                        self.resolve_packed_dims_on_ref(n, &ty, dimensions, *span)
                    };
                }
                let lookup = if name.has_scope() {
                    let mut path: Vec<String> =
                        name.scopes.iter().map(|s| s.name.name.clone()).collect();
                    path.push(n.to_string());
                    path.join("::")
                } else {
                    n.to_string()
                };
                self.check_class_type_args(&lookup, type_args, true);
                let base = if name.has_scope() || n.contains("::") {
                    let mut path: Vec<String> =
                        name.scopes.iter().map(|s| s.name.name.clone()).collect();
                    path.push(n.to_string());
                    self.scoped_type(&path).unwrap_or(Ty::Unknown)
                } else if let Some(t) = self.lookup_type(n) {
                    t
                } else if self.is_class_name(n) {
                    Ty::Class(n.into())
                } else if n == "process" {
                    Ty::Handle
                } else {
                    Ty::Unknown
                };
                if !type_args.is_empty() {
                    // §8.25: a specialized class name is a distinct handle
                    // type. Tag it with its `#(...)` argument signature so
                    // assigning between distinct specializations is flagged;
                    // `class()`/`class_base()` strip the tag for lookup.
                    return match &base {
                        Ty::Class(cn) if dimensions.is_empty() && !is_tagged_class(cn) => {
                            Ty::Class(
                                format!("{cn}{SPEC_TAG}{}>", self.class_spec_sig(cn, type_args))
                                    .into(),
                            )
                        }
                        _ => Ty::Unknown,
                    };
                }
                if dimensions.is_empty() {
                    base
                } else {
                    self.resolve_packed_dims_on_ref(n, &base, dimensions, *span)
                }
            }
            DataType::Interface { .. } => Ty::Handle,
        }
    }

    fn resolve_packed_dims_on_ref(
        &mut self,
        name: &str,
        base: &Ty,
        dimensions: &[PackedDimension],
        span: Span,
    ) -> Ty {
        for pd in dimensions {
            if let PackedDimension::Unsized(_) = pd {
                if self.seen.insert(span.start as usize) {
                    self.report(
                        span,
                        "an unsized packed dimension `[]` is not allowed here \
                         (IEEE 1800-2023 §7.4.1)"
                            .into(),
                    );
                }
                return Ty::Unknown;
            }
        }
        match base {
            Ty::Int {
                bits: inner_bits,
                signed,
                four,
                atom: false,
            } => {
                let mult = packed_bits(dimensions);
                let bits = inner_bits.zip(mult).and_then(|(a, b)| a.checked_mul(b));
                Ty::int(bits, *signed, *four)
            }
            // §7.4.1, §7.4.4: an element of a packed array of enums or
            // packed structs keeps its type; the array itself is integral.
            Ty::Struct(s) if s.packed => packed_array(base.clone(), dimensions),
            Ty::Enum { .. } | Ty::PackedArray { .. } => packed_array(base.clone(), dimensions),
            Ty::Unknown => Ty::Unknown,
            other => {
                if self.seen.insert(span.start as usize) {
                    self.report(
                        span,
                        format!(
                            "packed dimensions cannot be applied to non-packed type '{}' ({}) \
                             (IEEE 1800-2023 §7.4.1)",
                            name,
                            other.describe()
                        ),
                    );
                }
                Ty::Unknown
            }
        }
    }

    fn resolve_unpacked_dim(&mut self, d: &UnpackedDimension) -> Dim {
        match d {
            UnpackedDimension::Range { left, right, .. } => {
                match (self.eval_const(left), self.eval_const(right)) {
                    (Some(CVal::Int(l)), Some(CVal::Int(r))) => Dim::Fixed {
                        len: Some(l.abs_diff(r) + 1),
                        desc: Some(l > r),
                    },
                    _ => Dim::Fixed {
                        len: None,
                        desc: None,
                    },
                }
            }
            UnpackedDimension::Expression { expr, .. } => {
                let len = match self.eval_const(expr) {
                    Some(CVal::Int(n)) => u64::try_from(n).ok(),
                    _ => None,
                };
                Dim::Fixed {
                    len,
                    desc: Some(false),
                }
            }
            UnpackedDimension::Unsized(_) => Dim::Dynamic,
            UnpackedDimension::Queue { .. } => Dim::Queue,
            UnpackedDimension::Associative {
                data_type: None, ..
            } => Dim::Assoc(Some(AssocKey::Wildcard)),
            UnpackedDimension::Associative {
                data_type: Some(dt),
                ..
            } => {
                // §7.4.2, §7.8: `[N]` is a fixed-size dimension when `N`
                // names a value and an associative one only when it names a
                // type. The parser cannot tell the two apart, so a bare name
                // reaches here as an associative key type; a parameter whose
                // value is not known here (an overridable module parameter,
                // `p::N`, an imported package parameter) is still a value.
                if let DataType::TypeReference {
                    name,
                    dimensions,
                    type_args,
                    ..
                } = dt.as_ref()
                    && dimensions.is_empty()
                    && type_args.is_empty()
                    && let Some(len) = self.value_dim_len(name)
                {
                    return Dim::Fixed {
                        len,
                        desc: Some(false),
                    };
                }
                let kty = self.resolve(dt).flat().into_owned();
                let key = match kty {
                    Ty::Str => Some(AssocKey::Str),
                    Ty::Int {
                        bits, signed, four, ..
                    } => Some(AssocKey::Int { bits, signed, four }),
                    Ty::Class(c) => Some(AssocKey::Class(c)),
                    Ty::Enum { key, .. } => Some(AssocKey::Enum(key)),
                    Ty::Struct(st) if !st.packed => Some(AssocKey::Struct(st.key.clone())),
                    _ => None,
                };
                Dim::Assoc(key)
            }
        }
    }

    fn with_resolved_dims(&mut self, base: Ty, dims: &[UnpackedDimension]) -> Ty {
        if dims.is_empty() || base == Ty::Unknown {
            return base;
        }
        let mut out: Vec<Dim> = dims.iter().map(|d| self.resolve_unpacked_dim(d)).collect();
        let elem = match base {
            Ty::Unpacked { dims: inner, elem } => {
                out.extend(inner);
                *elem
            }
            other => other,
        };
        Ty::Unpacked {
            dims: out,
            elem: Box::new(elem),
        }
    }

    fn resolve_enum(&mut self, et: &EnumType, name: Option<&str>) -> Ty {
        self.check_enum_base(et);
        if !et.dimensions.is_empty() || et.members.is_empty() {
            return Ty::Unknown;
        }
        let bits = match et.base_type.as_deref() {
            Some(bt) => {
                let r = self.resolve(bt);
                ty_packed_bits(&r)
            }
            None => Some(32),
        };
        let key: Rc<str> = format!("{}@{}", et.members[0].name.name, et.span.start).into();
        let t = Ty::Enum {
            key,
            name: name.unwrap_or("<anonymous>").into(),
            bits,
        };
        // §6.19: the members are constants of the enum type, declared in the
        // scope that declares the enum.
        for m in &et.members {
            if m.range.is_none() {
                self.top().vars.insert(m.name.name.clone(), t.clone());
            }
        }
        t
    }

    fn declare_typedef(&mut self, td: &TypedefDeclaration) {
        // `typedef class C;` (parsed as a typedef of `void`) only forward-declares
        // the class; typing C as void made a call to a method returning C look
        // like a call to a void function.
        if td.forward || matches!(td.data_type, DataType::Void(_)) {
            return;
        }
        self.check_const_dims(&td.name.name, &td.data_type, &td.dimensions);
        let t = match &td.data_type {
            DataType::Enum(et) => self.resolve_enum(et, Some(&td.name.name)),
            dt => self.resolve(dt),
        };
        let t = match t {
            Ty::Struct(mut s) if matches!(td.data_type, DataType::Struct(_)) => {
                if let Some(s) = Rc::get_mut(&mut s) {
                    s.name = td.name.name.clone();
                }
                Ty::Struct(s)
            }
            t => t,
        };
        let t = self.with_resolved_dims(t, &td.dimensions);
        let base = self.base_kind(td);
        let top = self.top();
        top.types.insert(td.name.name.clone(), t);
        match base {
            Some(b) => top.bases.insert(td.name.name.clone(), b),
            None => top.bases.remove(&td.name.name),
        };
    }

    fn declare_nettype(&mut self, nt: &xezim_core::ast::decl::NettypeDeclaration) {
        let t = self.resolve(&nt.data_type);
        self.top().types.insert(nt.name.name.clone(), t);
        self.top().nettypes.insert(nt.name.name.clone());
    }

    /// Is `n` the name of a user-defined nettype (declared in the current or
    /// an enclosing scope)?
    fn lookup_nettype(&self, n: &str) -> bool {
        for l in self.stack.iter().rev() {
            let s = l.get();
            if s.nettypes.contains(n) {
                return true;
            }
            // A variable/typedef with the same name hides the nettype.
            if s.opaque || s.vars.contains_key(n) || s.types.contains_key(n) {
                return false;
            }
        }
        false
    }

    /// Is a net/var declared with a user-defined nettype as its type? Only
    /// nets (NetDeclaration) matter for the §10.6.2 whole-net force rule.
    fn declared_as_nettype(&self, dt: &DataType) -> bool {
        match dt {
            DataType::TypeReference { name, .. } => self.lookup_nettype(&name.name.name),
            _ => false,
        }
    }

    fn base_kind(&self, td: &TypedefDeclaration) -> Option<BaseKind> {
        if let Some(d) = td.dimensions.first() {
            return Some(BaseKind::Illegal(match d {
                UnpackedDimension::Unsized(_) => "a dynamic array",
                UnpackedDimension::Queue { .. } => "a queue",
                UnpackedDimension::Associative { .. } => "an associative array",
                _ => "an unpacked array",
            }));
        }
        Some(match &td.data_type {
            DataType::IntegerAtom { .. } => BaseKind::Atom,
            DataType::IntegerVector { .. } => BaseKind::Vector,
            DataType::Enum(_) => BaseKind::Illegal("an enum"),
            DataType::Struct(su) if su.kind == StructUnionKind::Union => {
                BaseKind::Illegal("a union")
            }
            DataType::Struct(_) => BaseKind::Illegal("a struct"),
            DataType::Real { .. } => BaseKind::Illegal("a real type"),
            DataType::Simple {
                kind: SimpleType::String,
                ..
            } => BaseKind::Illegal("string"),
            DataType::TypeReference {
                name,
                dimensions,
                type_args,
                ..
            } if name.scopes.is_empty() && type_args.is_empty() => {
                match self.lookup_base(&name.name.name)? {
                    BaseKind::Atom if !dimensions.is_empty() => {
                        BaseKind::Illegal("an integer atom type with a packed dimension")
                    }
                    b => b,
                }
            }
            _ => return None,
        })
    }

    fn lookup_base(&self, n: &str) -> Option<BaseKind> {
        for l in self.stack.iter().rev() {
            let s = l.get();
            if s.types.contains_key(n) {
                return s.bases.get(n).copied();
            }
            if s.opaque {
                return None;
            }
        }
        None
    }

    /// §6.19 `enum_base_type`: an integer atom type, an integer vector type
    /// with at most one packed dimension, or a typedef of either (an atom
    /// typedef taking no packed dimension).
    fn check_enum_base(&mut self, et: &EnumType) {
        let Some(base) = &et.base_type else {
            return;
        };
        let why = match &**base {
            DataType::IntegerVector { dimensions, .. } if dimensions.len() > 1 => {
                Some("a vector with more than one packed dimension")
            }
            DataType::Real { .. } => Some("a real type"),
            DataType::Simple {
                kind: SimpleType::String,
                ..
            } => Some("string"),
            DataType::TypeReference {
                name,
                dimensions,
                type_args,
                ..
            } if name.scopes.is_empty() && type_args.is_empty() => {
                match self.lookup_base(&name.name.name) {
                    Some(BaseKind::Atom) if !dimensions.is_empty() => {
                        Some("an integer atom type with a packed dimension")
                    }
                    Some(BaseKind::Illegal(w)) => Some(w),
                    _ => None,
                }
            }
            _ => None,
        };
        if let Some(w) = why
            && self.seen.insert(et.span.start as usize)
        {
            self.report(
                et.span,
                format!(
                    "an enum base type must be an integer atom or vector type, not {w} \
                     (IEEE 1800-2017 §6.19)"
                ),
            );
        }
    }

    /// §7.2.1: only packed types go in a packed struct or union.
    fn check_packed_members(&mut self, su: &StructUnionType, members: &[(String, Ty)]) {
        let kind = match su.kind {
            StructUnionKind::Struct => "struct",
            StructUnionKind::Union => "union",
        };
        let decls = su.members.iter().flat_map(|m| {
            let simple = matches!(m.data_type, DataType::Simple { .. });
            m.declarators.iter().map(move |d| (d, simple))
        });
        for ((d, simple), (name, t)) in decls.zip(members) {
            let why = match t {
                Ty::Unpacked { dims, .. } => Some(match dims[0] {
                    Dim::Dynamic => "a dynamic array",
                    Dim::Queue => "a queue",
                    Dim::Assoc(_) => "an associative array",
                    Dim::Fixed { .. } => "an unpacked array",
                }),
                Ty::Real { .. } => Some("a real"),
                Ty::Str => Some("a string"),
                Ty::Class(_) => Some("a class handle"),
                Ty::Chandle => Some("a chandle"),
                Ty::Event => Some("an event"),
                Ty::Void if !su.tagged => Some("void"),
                Ty::Struct(s) if !s.packed => Some("an unpacked struct"),
                _ if simple => Some("an event or chandle"),
                _ => None,
            };
            if let Some(w) = why
                && self.seen.insert(d.span.start as usize)
            {
                self.report(
                    d.span,
                    format!(
                        "member '{name}' of a packed {kind} must be of a packed type, not {w} \
                         (IEEE 1800-2017 §7.2.1)"
                    ),
                );
            }
        }
        // §7.3.1: every member of a hard (non-`soft`, non-`tagged`) packed
        // union shall be the same bit size.
        if su.kind == StructUnionKind::Union && su.packed && !su.soft && !su.tagged {
            let mut expected: Option<u64> = None;
            let mut span_it = su.members.iter().flat_map(|m| m.declarators.iter());
            for (d, (name, t)) in span_it.by_ref().zip(members) {
                let Some(w) = ty_packed_bits(t) else {
                    continue;
                };
                if let Some(prev) = expected {
                    if prev != w && self.seen.insert(d.span.start as usize) {
                        self.report(
                            d.span,
                            format!(
                                "member '{name}' of hard packed union has width {w}, expected {prev} \
                                 (all members must match; IEEE 1800-2023 §7.3.1)"
                            ),
                        );
                    }
                } else {
                    expected = Some(w);
                }
            }
        }
    }

    /// §7.3: dynamic types, handles, strings, chandles, and events are forbidden
    /// in untagged unions.
    fn check_untagged_union_members(&mut self, su: &StructUnionType, members: &[(String, Ty)]) {
        let decls = su.members.iter().flat_map(|m| m.declarators.iter());
        for (d, (name, t)) in decls.zip(members) {
            if ty_has_dynamic_or_handle(t) && self.seen.insert(d.span.start as usize) {
                self.report(
                    d.span,
                    format!(
                        "member '{name}' of type {} is illegal in an untagged union \
                         (IEEE 1800-2023 §7.3)",
                        t.describe()
                    ),
                );
            }
        }
    }

    /// §7.2.2: member default initializers must be constant, and are forbidden
    /// in packed structs/unions, untagged unions, and structs containing an
    /// untagged union.
    fn check_struct_member_defaults(
        &mut self,
        su: &StructUnionType,
        has_untagged_union: bool,
    ) {
        for m in &su.members {
            for d in &m.declarators {
                let Some(init) = &d.init else {
                    continue;
                };
                if su.packed || su.soft {
                    if self.seen.insert(d.span.start as usize) {
                        self.report(
                            d.span,
                            format!(
                                "packed struct/union member '{}' cannot have a default value \
                                 (IEEE 1800-2023 §7.2.2)",
                                d.name.name
                            ),
                        );
                    }
                    continue;
                }
                if has_untagged_union {
                    if self.seen.insert(d.span.start as usize) {
                        self.report(
                            d.span,
                            format!(
                                "member '{}' cannot have a default value in an untagged union \
                                 or a struct containing an untagged union (IEEE 1800-2023 §7.2.2)",
                                d.name.name
                            ),
                        );
                    }
                    continue;
                }
                let prev = self.errs.len();
                self.report_nonconst(
                    init,
                    &|| format!("default value of struct member '{}'", d.name.name),
                    "§7.2.2",
                );
                if self.errs.len() > prev {
                    self.seen.insert(d.span.start as usize);
                }
            }
        }
    }

    fn declare_param(&mut self, pd: &ParameterDeclaration) {
        match &pd.kind {
            ParameterKind::Data {
                data_type,
                assignments,
            } => {
                // A real parameter is typed (a concatenation takes no real
                // operand); other parameters stay untyped here.
                let t = match data_type {
                    DataType::Real { .. } => self.resolve(data_type),
                    _ => Ty::Unknown,
                };
                let kind = self.param_kind(data_type);
                for a in assignments {
                    let arg = a
                        .init
                        .as_ref()
                        .and_then(|e| self.param_value(&kind, e))
                        .filter(|_| !matches!(kind, ParamKind::Untyped if !a.init.as_ref().is_some_and(plain_int)));
                    let v = a.init.as_ref().and_then(|e| self.eval_const(e));
                    // A negative default of a parameter (`width_p = -1`) is a
                    // placeholder that every instantiation overrides; library
                    // modules elaborated on their own keep it.
                    let v = match v {
                        _ if !pd.local && !self.params_fixed => None,
                        Some(CVal::Int(n)) if n < 0 && !pd.local => None,
                        v => v,
                    };
                    let top = self.top();
                    top.vars.insert(a.name.name.clone(), t.clone());
                    match arg.filter(|_| v.is_some()) {
                        Some(n) => top.arg_consts.insert(a.name.name.clone(), n),
                        None => top.arg_consts.remove(&a.name.name),
                    };
                    match v {
                        Some(v) => top.consts.insert(a.name.name.clone(), v),
                        None => top.consts.remove(&a.name.name),
                    };
                }
            }
            ParameterKind::Type { assignments } => {
                for a in assignments {
                    self.top().types.insert(a.name.name.clone(), Ty::Unknown);
                }
            }
        }
    }

    fn declare_import(&mut self, imp: &ImportDeclaration) {
        self.read_packages.set(true);
        let packages = self.env.packages;
        for it in &imp.items {
            let Some(p) = packages.get(&it.package.name) else {
                continue;
            };
            match &it.item {
                // §26.3: a wildcard import is visible only where no local
                // declaration of the name exists — a layer under this scope.
                None => {
                    let own = self.pop();
                    self.stack.push(Layer::Shared(p));
                    self.stack.push(Layer::Own(own));
                }
                Some(n) => {
                    let n = &n.name;
                    if let Some(t) = p.vars.get(n) {
                        let t = t.clone();
                        self.top().vars.insert(n.clone(), t);
                        if p.nonconst.contains(n) {
                            self.top().nonconst.insert(n.clone());
                        }
                    }
                    if let Some(t) = p.types.get(n) {
                        let t = t.clone();
                        self.top().types.insert(n.clone(), t);
                        // An imported enum type brings its members along (§26.3
                        // needs them imported explicitly, but they are the same
                        // constants, so typing them is safe).
                    }
                    if let Some(s) = p.subs.get(n) {
                        let s = s.clone();
                        self.top().subs.insert(n.clone(), s);
                    }
                }
            }
        }
    }

    fn sig_of_function(&mut self, f: &FunctionDeclaration) -> Rc<Sig> {
        let ret = self.resolve(&f.return_type);
        let ports = self.port_sigs(&f.ports, &f.items);
        Rc::new(Sig {
            ret,
            ports,
            is_task: false,
        })
    }

    fn sig_of_task(&mut self, t: &TaskDeclaration) -> Rc<Sig> {
        let ports = self.port_sigs(&t.ports, &t.items);
        Rc::new(Sig {
            ret: Ty::Void,
            ports,
            is_task: true,
        })
    }

    /// A non-ANSI port redeclared in the body (`input [31:0] x; T x;`) has
    /// the redeclaration's type.
    fn port_sigs(&mut self, ports: &[FunctionPort], body: &[Statement]) -> Vec<PortSig> {
        let mut redecl: HashMap<&str, (&DataType, &[UnpackedDimension])> = HashMap::default();
        for s in body {
            if let StatementKind::VarDecl {
                data_type,
                declarators,
                ..
            }
            | StatementKind::ParamDecl {
                data_type,
                declarators,
                ..
            } = &s.kind
            {
                for d in declarators {
                    redecl.insert(d.name.name.as_str(), (data_type, &d.dimensions));
                }
            }
        }
        ports
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let redeclared = redecl.get(p.name.name.as_str()).copied();
                let (dt, dims) = redeclared.unwrap_or((&p.data_type, &p.dimensions));
                let t = if redeclared.is_none() && inherits_port_type(ports, i) {
                    Ty::Unknown
                } else {
                    self.resolve(dt)
                };
                PortSig {
                    name: p.name.name.clone(),
                    dir: p.direction,
                    ty: self.with_resolved_dims(t, dims),
                    has_default: p.default.is_some(),
                }
            })
            .collect()
    }

    /// Record every declaration of a module-like or generate scope in the
    /// top layer, in source order.
    fn declare_items(&mut self, items: &[ModuleItem]) {
        for it in items {
            match it {
                ModuleItem::TypedefDeclaration(td) => self.declare_typedef(td),
                ModuleItem::NettypeDeclaration(nt) => self.declare_nettype(nt),
                ModuleItem::ParameterDeclaration(pd) | ModuleItem::LocalparamDeclaration(pd) => {
                    self.declare_param(pd)
                }
                ModuleItem::ImportDeclaration(imp) => self.declare_import(imp),
                ModuleItem::DataDeclaration(d) => {
                    let t = self.resolve(&d.data_type);
                    let is_nettype = self.declared_as_nettype(&d.data_type);
                    for dc in &d.declarators {
                        let vt = self.with_resolved_dims(t.clone(), &dc.dimensions);
                        self.declare_value(&dc.name.name, vt);
                        self.record_array_rank(&dc.name.name, &d.data_type, dc.dimensions.len());
                        if is_nettype {
                            self.top().nettype_nets.insert(dc.name.name.clone());
                        }
                    }
                }
                ModuleItem::NetDeclaration(n) => {
                    let t = self.resolve(&n.data_type);
                    // A user-defined nettype net is still a net, but §10.6.2
                    // says a force on it must drive the WHOLE net (no
                    // select). Record such nets so the force target can be
                    // constrained.
                    let is_nettype = self.declared_as_nettype(&n.data_type);
                    for dc in &n.declarators {
                        let vt = self.with_resolved_dims(t.clone(), &dc.dimensions);
                        self.declare_value(&dc.name.name, vt);
                        if is_nettype {
                            self.top().nettype_nets.insert(dc.name.name.clone());
                        }
                    }
                }
                ModuleItem::PortDeclaration(pd) => {
                    let t = self.resolve(&pd.data_type);
                    for dc in &pd.declarators {
                        let vt = self.with_resolved_dims(t.clone(), &dc.dimensions);
                        self.declare_value(&dc.name.name, vt);
                    }
                }
                ModuleItem::GenvarDeclaration(g) => {
                    for n in &g.names {
                        self.top()
                            .vars
                            .insert(n.name.clone(), Ty::int(Some(32), true, false));
                    }
                }
                ModuleItem::FunctionDeclaration(f) if f.name.scopes.is_empty() => {
                    let s = self.sig_of_function(f);
                    self.top().subs.insert(f.name.name.name.clone(), Some(s));
                }
                ModuleItem::TaskDeclaration(t) if t.name.scopes.is_empty() => {
                    let s = self.sig_of_task(t);
                    self.top().subs.insert(t.name.name.name.clone(), Some(s));
                }
                // A let is called like a function: hide any outer binding.
                ModuleItem::LetDeclaration(l) => {
                    self.top().subs.insert(l.name.name.clone(), None);
                }
                ModuleItem::ClassDeclaration(c) => {
                    self.top().types.remove(&c.name.name);
                }
                // §23.6, §23.9: an instance or a generate block is a scope of
                // this one, so `p.s` is a hierarchical name through it even
                // when a package is named `p` too; a package item is named
                // with `::` (§26.3), never with a dot.
                ModuleItem::ModuleInstantiation(mi) => {
                    for hi in &mi.instances {
                        let n = hi.name.name.split('[').next().unwrap_or_default();
                        self.declare_scope_name(n);
                    }
                }
                ModuleItem::GenerateFor(g) => {
                    if let Some(n) = &g.name {
                        self.declare_scope_name(n);
                    }
                }
                ModuleItem::GenerateIf(g) => {
                    for n in g.branch_labels.iter().flatten() {
                        self.declare_scope_name(n);
                    }
                }
                ModuleItem::GenerateCase(g) => {
                    for n in g.arms.iter().filter_map(|a| a.label.as_ref()) {
                        self.declare_scope_name(n);
                    }
                }
                _ => {}
            }
        }
        // DPI imports: their names must not resolve to an outer subroutine.
        for it in items {
            if let ModuleItem::DPIImport(d) = it {
                if let Some(n) = dpi_name(d) {
                    self.top().subs.insert(n, None);
                }
            }
        }
    }

    fn check_ansi_port_dims(&mut self, ports: &PortList) {
        if let PortList::Ansi(ps) = ports {
            for p in ps {
                if let Some(dt) = &p.data_type {
                    self.check_const_dims(&p.name.name, dt, &p.dimensions);
                }
            }
        }
    }

    fn declare_ansi_ports(&mut self, ports: &PortList) {
        if let PortList::Ansi(ps) = ports {
            for p in ps {
                let t = match &p.data_type {
                    Some(dt) => self.resolve(dt),
                    None => Ty::Unknown,
                };
                let t = self.with_resolved_dims(t, &p.dimensions);
                self.declare_value(&p.name.name, t);
            }
        }
    }

    /// Build the ClassInfo of `c`, declared in the current scope.
    fn class_info(&mut self, c: &ClassDeclaration) -> ClassInfo {
        self.push();
        self.top().generic = !c.params.is_empty();
        for p in &c.params {
            self.declare_param(p);
        }
        let param_kinds: Vec<ParamKind> = c
            .params
            .iter()
            .map(|p| match &p.kind {
                ParameterKind::Data { data_type, .. } => self.param_kind(data_type),
                ParameterKind::Type { .. } => ParamKind::Other,
            })
            .collect();
        for it in &c.items {
            match it {
                ClassItem::Typedef(td) => self.declare_typedef(td),
                ClassItem::Nettype(nt) => self.declare_nettype(nt),
                ClassItem::Parameter(pd) => self.declare_param(pd),
                ClassItem::Import(imp) => self.declare_import(imp),
                _ => {}
            }
        }
        let mut props = HashMap::default();
        let mut methods = HashMap::default();
        let mut others = HashSet::default();
        let mut const_params = HashSet::default();
        let mut param_enums = HashSet::default();
        let mut param_enums_open = false;
        let mut open = false;
        for it in &c.items {
            match it {
                ClassItem::Constraint(k) => {
                    others.insert(k.name.name.clone());
                }
                ClassItem::Covergroup(g) => {
                    others.insert(g.name.name.clone());
                }
                ClassItem::Class(n) => {
                    others.insert(n.name.name.clone());
                }
                ClassItem::Parameter(pd) => {
                    let pnames = param_names(pd);
                    const_params.extend(pnames.iter().cloned());
                    others.extend(pnames);
                    if let ParameterKind::Data { data_type, .. } = &pd.kind {
                        param_enums_open |= enum_literals(data_type, &mut param_enums);
                    }
                }
                ClassItem::Typedef(td) => open |= enum_literals(&td.data_type, &mut others),
                _ => {}
            }
        }
        for it in &c.items {
            match it {
                ClassItem::Property(p) => {
                    open |= enum_literals(&p.data_type, &mut others);
                    let t = self.resolve(&p.data_type);
                    for d in &p.declarators {
                        let vt = self.with_resolved_dims(t.clone(), &d.dimensions);
                        props.insert(d.name.name.clone(), vt);
                    }
                }
                ClassItem::Method(m) => match &m.kind {
                    ClassMethodKind::Function(f)
                    | ClassMethodKind::PureVirtual(f)
                    | ClassMethodKind::Extern(f) => {
                        let s = self.sig_of_function(f);
                        methods.insert(f.name.name.name.clone(), s);
                    }
                    ClassMethodKind::Task(t) => {
                        let s = self.sig_of_task(t);
                        methods.insert(t.name.name.name.clone(), s);
                    }
                },
                _ => {}
            }
        }
        let type_default = |d: &DataType| ParamDefault::Type(Box::new(d.clone()), self.datatype_sig(d));
        let type_defaults: HashMap<String, ParamDefault> = c
            .params
            .iter()
            .filter_map(|p| match &p.kind {
                ParameterKind::Type { assignments } => Some(assignments),
                ParameterKind::Data { .. } => None,
            })
            .flatten()
            .filter_map(|a| Some((a.name.name.clone(), type_default(a.init.as_ref()?))))
            .collect();
        let types = self.pop().types;
        let base = c.extends.as_ref().map(|e| e.name.name.clone());
        let implements = c.implements.iter().map(|i| i.name.clone()).collect();
        ClassInfo {
            base,
            implements,
            param: !c.params.is_empty() || c.extends.as_ref().is_some_and(|e| !e.args.is_empty()),
            interface: c.is_interface,
            props,
            types,
            methods,
            others,
            const_params,
            param_enums: (!param_enums_open).then_some(param_enums),
            open,
            params: c
                .params
                .iter()
                .zip(&param_kinds)
                .flat_map(|(p, kind)| match &p.kind {
                    ParameterKind::Data { assignments, .. } => assignments
                        .iter()
                        .map(|a| ClassParam {
                            name: a.name.name.clone(),
                            is_type: false,
                            has_default: a.init.is_some(),
                            default: a.init.as_ref().map(|e| ParamDefault::Data(Box::new(e.clone()))),
                            kind: kind.clone(),
                        })
                        .collect::<Vec<_>>(),
                    ParameterKind::Type { assignments } => assignments
                        .iter()
                        .map(|a| ClassParam {
                            name: a.name.name.clone(),
                            is_type: true,
                            has_default: a.init.is_some(),
                            default: type_defaults.get(&a.name.name).cloned(),
                            kind: ParamKind::Other,
                        })
                        .collect(),
                })
                .collect(),
        }
    }

    /// §6.20.2/§8.3/§8.25: a type actual must denote a declared type, and a
    /// non-parameterized class (including one with only class-body `parameter`
    /// localparams) cannot be overridden with `#(...)`.
    /// §8.30.1: `std::weak_reference#(type T)` requires `T` to be a class type.
    fn check_weak_reference_type_args(&mut self, span: Span, args: &[Expression]) {
        if args.is_empty() {
            if self.seen.insert(span.start as usize) {
                self.report(
                    span,
                    "weak_reference requires a class type parameter (IEEE 1800-2023 §8.30.1)"
                        .to_string(),
                );
            }
            return;
        }
        if args.len() != 1 {
            if self.seen.insert(args[1].span.start as usize) {
                self.report(
                    args[1].span,
                    "weak_reference takes exactly one type parameter (IEEE 1800-2023 §8.30.1)"
                        .to_string(),
                );
            }
            return;
        }
        let actual = match &args[0].kind {
            ExprKind::NamedArg(bx_named_arg) if bx_named_arg.expr.is_some() => { let Some(value) = bx_named_arg.expr.as_ref() else { unreachable!() }; value.as_ref() },
            ExprKind::NamedArg(_bx_named_arg1) => { return },
            _ => &args[0],
        };
        self.check_type_actual(actual);
        let bad = match &actual.kind {
            ExprKind::TypeLiteral(dt) => match dt.as_ref() {
                DataType::TypeReference { name, .. } => {
                    let leaf = &name.name.name;
                    if name.scopes.is_empty() && self.enclosing_type_param(leaf) {
                        false
                    } else if leaf.starts_with("virtual ") {
                        true
                    } else {
                        let resolved = self.resolve(dt);
                        !matches!(resolved, Ty::Class(_) | Ty::Unknown | Ty::Handle)
                    }
                }
                _ => true,
            },
            ExprKind::Ident(h) if h.root.is_none() && h.path.len() == 1 => {
                let leaf = &h.path[0].name.name;
                if self.enclosing_type_param(leaf) {
                    false
                } else {
                    self.is_definite_nonclass_type(leaf) || leaf.starts_with("virtual ")
                }
            }
            ExprKind::Ident(h) if h.root.is_none() && h.path.len() >= 2 => {
                let names: Vec<String> = h.path.iter().map(|s| s.name.name.clone()).collect();
                self.scoped_type(&names)
                    .is_some_and(|t| !matches!(t, Ty::Class(_) | Ty::Unknown | Ty::Handle))
            }
            _ => true,
        };
        if bad && self.seen.insert(actual.span.start as usize) {
            self.report(
                actual.span,
                "type parameter T of std::weak_reference#(T) must be a class type (IEEE 1800-2023 §8.30.1)"
                    .to_string(),
            );
        }
    }

    fn check_class_type_args(&mut self, name: &str, args: &[Expression], reject_nonparam: bool) {
        if args.is_empty() {
            // §8.25: a bare `D` with a REQUIRED header parameter (no default,
            // §6.20.2) must be specialized — `D obj;` is illegal until every
            // such parameter is given a value. The reference simulator rejects
            // it at elaboration (vsim-7039 "parameter 'p' has not been given a
            // value"). Skip self-references (`D selfref;` inside `class D` is
            // legal) and names that are themselves currently being bound.
            if !reject_nonparam {
                return;
            }
            let required = self
                .class(name)
                .into_iter()
                .flat_map(|c| c.params.iter())
                .find(|p| !p.has_default)
                .map(|p| p.name.clone());
            let Some(fp) = required else {
                return;
            };
            if self.cur_class.as_deref() == Some(name) {
                return;
            }
            self.report(
                Span::new(0, 0),
                format!(
                    "parameterized class '{name}' has a required parameter '{fp}' with no \
                     default; use '{name}#(...)' to supply it (IEEE 1800-2023 §8.25)"
                ),
            );
            return;
        }
        let Some(params) = self.class(name).map(|c| c.params.clone()) else {
            return;
        };
        if params.is_empty() {
            if reject_nonparam
                && let Some(first) = args.first()
                && self.seen.insert(first.span.start as usize)
            {
                self.report(
                    first.span,
                    format!(
                        "class '{name}' has no parameter port list and cannot be specialized \
                         with #(...) (IEEE 1800-2023 §8.3, §8.25)"
                    ),
                );
            }
            return;
        }
        for (i, actual) in args.iter().enumerate() {
            let (param, actual) = match &actual.kind {
                ExprKind::NamedArg(bx_named_arg2) if bx_named_arg2.expr.is_some() => { let Some(value) = bx_named_arg2.expr.as_ref() else { unreachable!() }; let name = &bx_named_arg2.name; (params.iter().find(|p| p.name == name.name), value.as_ref()) },
                ExprKind::NamedArg(_bx_named_arg3) => { continue },
                _ => (params.get(i), actual),
            };
            if param.is_some_and(|p| p.is_type) {
                self.check_type_actual(actual);
            }
        }
        self.check_extends_type_param(name, args, &params);
    }

    /// §8.25: `class D4 #(type P = int) extends P;` — extending a TYPE
    /// PARAMETER is legal only when the parameter is bound to a class. A
    /// specialization that binds it to a non-class type (`D4#(int)`) makes
    /// the class extend a non-class type, which the reference simulator
    /// rejects at elaboration (vsim-8223 "extends a non-class type"). Only
    /// an EXPLICIT `#(...)` argument is checked — the generic default cannot
    /// be read here (type_lint sees only the default's presence).
    fn check_extends_type_param(
        &mut self,
        name: &str,
        args: &[Expression],
        params: &[ClassParam],
    ) {
        let Some(ci) = self.class(name) else {
            return;
        };
        let Some(base) = ci.base.as_deref() else {
            return;
        };
        // The extends target must be one of THIS class's own type parameters.
        let Some(pidx) = params.iter().position(|p| p.name == base && p.is_type) else {
            return;
        };
        // Find the bound the explicit argument gives this extends type param.
        let bound_name = match args.get(pidx).map(|a| &a.kind) {
            Some(ExprKind::NamedArg(__z)) if __z.name.name == base => match &__z.expr {
                Some(value) => self.type_arg_leaf(value),
                None => None,
            },
            Some(ExprKind::NamedArg(_)) => None,
            Some(kind) => self.type_arg_leaf_kind(kind),
            None => None,
        };
        let Some(leaf) = bound_name else {
            return;
        };
        // `leaf` is the argument's base identifier; verify it names a class.
        // A leaf that names a TYPE PARAMETER of the enclosing class (e.g. `B`
        // in `class w3 #(type B = derived_c) extends wrap_c #(B)`) is a
        // DEFERRED binding — its eventual value decides legality, so it is
        // not a non-class type here. A leaf that resolves (through a typedef)
        // to a class, or that is an unknown name, is not a non-class type
        // either.
        if self.enclosing_type_param(&leaf) {
            return;
        }
        if !self.is_definite_nonclass_type(&leaf) {
            return;
        }
        let first = args
            .get(pidx)
            .map(|a| a.span)
            .unwrap_or(Span::new(0, 0));
        if self.seen.insert(first.start as usize) {
            self.report(
                first,
                format!(
                    "class '{name}' extends non-class type '{leaf}' (IEEE 1800-2023 §8.25)"
                ),
            );
        }
    }

    /// Whether `leaf` is a DEFINITE non-class data type: no class, no
    /// typedef-to-a-class, no deferred type parameter, no unknown — just a
    /// primitive type keyword or a name that resolves to a non-class type.
    fn is_definite_nonclass_type(&self, leaf: &str) -> bool {
        // A typedef that resolves (through the scope stack) to a class is
        // legal; a definitely-non-class resolved type is not. Unknown stays
        // out (uncertain).
        if let Some(t) = self.lookup_type(leaf) {
            return !matches!(t, Ty::Class(_) | Ty::Unknown | Ty::Handle);
        }
        if self.is_class_name(leaf) {
            return false;
        }
        matches!(
            leaf,
            "bit"
                | "logic"
                | "reg"
                | "byte"
                | "shortint"
                | "int"
                | "longint"
                | "integer"
                | "time"
                | "shortreal"
                | "real"
                | "realtime"
                | "string"
                | "chandle"
                | "event"
                | "void"
        )
    }

    /// Whether `n` is a deferred TYPE PARAMETER binding rather than a
    /// concrete type: either a header `#(...)` type parameter of the current
    /// class (declared as `Ty::Unknown` in the current scope) or of the
    /// enclosing enumerated class.
    fn enclosing_type_param(&mut self, n: &str) -> bool {
        if self.top().types.get(n) == Some(&Ty::Unknown) {
            return true;
        }
        self.cur_class
            .as_deref()
            .and_then(|c| self.class(c))
            .is_some_and(|ci| ci.params.iter().any(|p| p.name == n))
    }

    /// The signatures of arguments that are all types.
    fn type_args_sig(&self, args: &[Expression]) -> String {
        args.iter()
            .map(|a| self.type_arg_sig(a))
            .collect::<Vec<_>>()
            .join(",")
    }

    fn num_sig(&self, n: &NumberLiteral) -> String {
        match n {
            NumberLiteral::Integer { value, size, .. } => match size {
                Some(sz) => format!("{sz}'{value}"),
                None => value.clone(),
            },
            NumberLiteral::Real(v) | NumberLiteral::Time(v) => format!("{v}"),
            NumberLiteral::UnbasedUnsized(c) => c.to_string(),
        }
    }

    /// §6.22.1: the type argument `e` by the type it names, so that a
    /// typedef reads like the type behind it. `?` stands for a part this
    /// pass does not know; see `same_type`.
    fn type_arg_sig(&self, e: &Expression) -> String {
        match &e.kind {
            ExprKind::Paren(x) => self.type_arg_sig(x),
            ExprKind::TypeLiteral(dt) => self.datatype_sig(dt),
            ExprKind::Specialization(x) => {
                let mut names = Vec::new();
                if !type_path(&x.base, &mut names) {
                    return "?".into();
                }
                let args = parse_spec_args(&x.type_args_text);
                self.specialized_sig(&names, args.as_deref())
            }
            _ => {
                let mut names = Vec::new();
                if type_path(e, &mut names) {
                    self.named_type_sig(&names)
                } else {
                    "?".into()
                }
            }
        }
    }

    fn datatype_sig(&self, dt: &DataType) -> String {
        match dt {
            DataType::IntegerAtom { .. } | DataType::IntegerVector { .. } => {
                let four = match dt {
                    DataType::IntegerAtom { kind, .. } => {
                        matches!(kind, IntegerAtomType::Integer | IntegerAtomType::Time)
                    }
                    DataType::IntegerVector { kind, .. } => *kind != IntegerVectorType::Bit,
                    _ => true,
                };
                match self.param_kind(dt) {
                    ParamKind::Int { bits, signed } => integral_sig(Some(bits), signed, four),
                    ParamKind::Ranged { signed, .. } => integral_sig(None, signed, four),
                    _ => "?".into(),
                }
            }
            DataType::Real { kind: RealType::ShortReal, .. } => "shortreal".into(),
            DataType::Real { .. } => "real".into(),
            DataType::Simple { kind, .. } => format!("{kind:?}").to_lowercase(),
            DataType::Void(_) => "void".into(),
            DataType::TypeReference { name, dimensions, type_args, .. }
                if dimensions.is_empty() && !name.has_specialized_scope() =>
            {
                let mut names: Vec<String> =
                    name.scopes.iter().map(|s| s.name.name.clone()).collect();
                names.push(name.name.name.clone());
                if type_args.is_empty() {
                    return self.named_type_sig(&names);
                }
                self.specialized_sig(&names, Some(type_args))
            }
            DataType::Struct(_) => "struct [?]".into(),
            DataType::Enum(_) => "enum [?]".into(),
            DataType::Interface { name, modport, .. } => match modport {
                Some(m) => format!("handle [{}.{}]", name.name, m.name),
                None => format!("handle [{}]", name.name),
            },
            _ => "?".into(),
        }
    }

    /// The class `names` with the arguments `args`, if they are known.
    fn specialized_sig(&self, names: &[String], args: Option<&[Expression]>) -> String {
        match self.named_type(names) {
            Some(Ty::Class(c)) if !is_tagged_class(&c) => {
                let sig = args.map_or_else(|| "?".into(), |a| self.class_spec_sig(&c, a));
                format!("{}{SPEC_TAG}{sig}>", self.class_leaf(&c))
            }
            _ => "?".into(),
        }
    }

    fn named_type(&self, names: &[String]) -> Option<Ty> {
        self.scoped_type(names).or_else(|| match names {
            [n] if self.is_class_name(n) => Some(Ty::Class(n.as_str().into())),
            _ => None,
        })
    }

    fn named_type_sig(&self, names: &[String]) -> String {
        if let [n] = names {
            // The parser keeps these types as names.
            match n.as_str() {
                "bit" => return integral_sig(Some(1), false, false),
                "logic" | "reg" => return integral_sig(Some(1), false, true),
                "time" => return integral_sig(Some(64), false, true),
                "byte" | "shortint" | "int" | "longint" | "integer" | "shortreal" | "real"
                | "string" | "chandle" | "event" | "void" => return n.clone(),
                "realtime" => return "real".into(),
                "process" if self.lookup_type(n).is_none() => return "handle [process]".into(),
                _ => {}
            }
            if let Some(ifc) = n.strip_prefix("virtual ") {
                return format!("handle [{}]", ifc.strip_prefix("interface ").unwrap_or(ifc));
            }
        }
        self.named_type(names).map_or_else(|| "?".into(), |t| self.type_sig(&t))
    }

    fn type_sig(&self, t: &Ty) -> String {
        match t {
            Ty::Int { bits, signed, four, .. } => integral_sig(*bits, *signed, *four),
            Ty::PackedArray { bits: Some(n), .. } => format!("packed array [{n}]"),
            Ty::PackedArray { bits: None, .. } => "packed array [?]".into(),
            Ty::Enum { key, name, .. } => format!("{name}@{key}"),
            Ty::Struct(s) => format!("{}@{}", s.name, s.key),
            Ty::Real { .. } | Ty::Str | Ty::Event | Ty::Chandle | Ty::Void => t.describe(),
            Ty::Handle => "handle [?]".into(),
            Ty::Class(c) => {
                let sig = match class_tag_sig(c) {
                    Some(sig) => sig.to_string(),
                    None => match self.param_class(c) {
                        Some(ci) if !ci.params.is_empty() => {
                            self.default_class_sig(c).unwrap_or_else(|| "?".into())
                        }
                        _ => return self.class_leaf(c).to_string(),
                    },
                };
                format!("{}{SPEC_TAG}{sig}>", self.class_leaf(c))
            }
            Ty::Unpacked { dims, elem } => {
                let mut s = format!("unpacked [{}", self.type_sig(elem));
                for d in dims {
                    match d {
                        Dim::Fixed { len: Some(n), .. } => s.push_str(&format!(" {n}")),
                        Dim::Dynamic => s.push_str(" dynamic"),
                        Dim::Queue => s.push_str(" queue"),
                        Dim::Fixed { .. } | Dim::Assoc(_) => s.push_str(" ?"),
                    }
                }
                s.push(']');
                s
            }
            Ty::Unknown | Ty::Null => "?".into(),
        }
    }

    /// The name of a class without its tag. A package class can also be
    /// declared here by its bare name (`same_class_base`), which is used then.
    fn class_leaf<'n>(&self, n: &'n str) -> &'n str {
        let base = class_base(n);
        let names = self.env.class_names;
        match base.rsplit_once("::") {
            Some((_, leaf)) if !names.contains_key(base) && names.get(leaf) == Some(&1) => leaf,
            _ => base,
        }
    }

    /// The `#(...)` specialization signature a BARE (un-specialized) `C`
    /// handle defaults to (§8.25: a bare `C` is `C#(defaults)`). `None` when
    /// any header parameter lacks a renderable default (a required parameter
    /// — illegal as a bare type anyway, cf. item 17a — or a complex default).
    fn default_class_sig(&self, base: &str) -> Option<String> {
        let ci = self.param_class(base)?;
        ci.params
            .iter()
            .all(|p| p.has_default)
            .then(|| self.class_spec_sig(base, &[]))
    }

    /// §8.25: the arguments of `class #(args)`, one for each parameter in
    /// order: named arguments are placed, omitted ones take their default,
    /// and a value is converted to the parameter's declared type, so
    /// `C#(2 + 2)`, `C#(.V(4))` and `C#(4)` read alike. `?` stands for an
    /// argument not known here and `~4` for a 4 of unknown type; see
    /// `same_spec`.
    fn class_spec_sig(&self, class: &str, args: &[Expression]) -> String {
        let Some(ci) = self.param_class(class).filter(|ci| !ci.params.is_empty()) else {
            return "?".into();
        };
        let mut slots: Vec<Option<&Expression>> = vec![None; ci.params.len()];
        for (i, a) in args.iter().enumerate() {
            let (i, value) = match &a.kind {
                ExprKind::NamedArg(n) => {
                    (ci.params.iter().position(|p| p.name == n.name.name), n.expr.as_deref())
                }
                _ => (Some(i), Some(a)),
            };
            match i.and_then(|i| slots.get_mut(i)) {
                Some(slot) => *slot = value,
                None => return "?".into(),
            }
        }
        let mut sigs: Vec<String> = Vec::new();
        for (p, arg) in ci.params.iter().zip(slots) {
            let earlier = |n: &str| {
                let i = ci.params[..sigs.len()].iter().position(|q| q.name == n)?;
                Some(sigs[i].as_str())
            };
            // A default is read in the scope of the class, where only the
            // earlier parameters are known here.
            let of_default = |n: &str| earlier(n)?.trim_start_matches('~').parse().ok();
            let of_scope = |n: &str| self.arg_const(n);
            let sig = match (arg, &p.default) {
                (Some(e), _) if p.is_type => self.type_arg_sig(e),
                (Some(e), _) => self.value_arg_sig(&p.kind, e, &of_scope, &of_default),
                (None, Some(ParamDefault::Data(e))) => {
                    self.value_arg_sig(&p.kind, e, &of_default, &of_default)
                }
                (None, Some(ParamDefault::Type(dt, sig))) => match &**dt {
                    DataType::TypeReference { name, type_args, dimensions, .. }
                        if !name.has_scope() && type_args.is_empty() && dimensions.is_empty() =>
                    {
                        earlier(&name.name.name).unwrap_or(sig).to_string()
                    }
                    _ => sig.clone(),
                },
                (None, None) => "?".into(),
            };
            sigs.push(sig);
        }
        sigs.join(",")
    }

    /// The argument `e` of a value parameter of type `kind`. `names` gives
    /// the value of a name in `e`, `bound` that of an earlier parameter.
    fn value_arg_sig(
        &self,
        kind: &ParamKind,
        e: &Expression,
        names: &dyn Fn(&str) -> Option<i64>,
        bound: &dyn Fn(&str) -> Option<i64>,
    ) -> String {
        let unknown = || "?".to_string();
        let e = peel_parens(e);
        match kind {
            ParamKind::Int { bits, signed } => fold_arg(e, names)
                .and_then(|v| cut_int(v, *bits, *signed))
                .map_or_else(unknown, |v| v.to_string()),
            ParamKind::Ranged { dims, signed } => dims
                .iter()
                .try_fold(1u64, |w, (l, r)| {
                    let n = fold_arg(l, bound)?.abs_diff(fold_arg(r, bound)?).checked_add(1)?;
                    w.checked_mul(n)
                })
                .and_then(|w| cut_int(fold_arg(e, names)?, w, *signed))
                .map_or_else(unknown, |v| v.to_string()),
            ParamKind::Untyped => match &e.kind {
                ExprKind::Number(n) => match &**n {
                    NumberLiteral::Integer { size: Some(sz), .. } => {
                        fold_arg(e, names).map_or_else(unknown, |v| format!("{sz}'{v}"))
                    }
                    _ => self.num_sig(n),
                },
                ExprKind::StringLiteral(s) => format!("\"{s}\""),
                ExprKind::Ident(_) => {
                    fold_arg(e, names).map_or_else(unknown, |v| format!("~{v}"))
                }
                _ if plain_int(e) => {
                    fold_arg(e, names).map_or_else(unknown, |v| v.to_string())
                }
                _ => unknown(),
            },
            ParamKind::Real => match &e.kind {
                ExprKind::Number(n)
                    if matches!(
                        &**n,
                        NumberLiteral::Real(_) | NumberLiteral::Integer { size: None, base: NumberBase::Decimal, .. }
                    ) =>
                {
                    self.num_sig(n)
                }
                _ => unknown(),
            },
            ParamKind::Str => match &e.kind {
                ExprKind::StringLiteral(s) => format!("\"{s}\""),
                _ => unknown(),
            },
            ParamKind::Enum => match &e.kind {
                ExprKind::Ident(h)
                    if h.root.is_none()
                        && h.path.len() == 1
                        && self
                            .elab
                            .enum_members
                            .values()
                            .flatten()
                            .any(|(m, _)| *m == h.path[0].name.name) =>
                {
                    h.path[0].name.name.clone()
                }
                _ => unknown(),
            },
            _ => unknown(),
        }
    }

    fn param_kind(&self, dt: &DataType) -> ParamKind {
        let vector = |dimensions: &[PackedDimension], signed: bool| {
            if let Some(bits) = packed_bits(dimensions) {
                return ParamKind::Int { bits, signed };
            }
            let names = |n: &str| self.arg_const(n);
            let mut dims = Vec::new();
            let mut width = Some(1u64);
            for d in dimensions {
                let PackedDimension::Range { left, right, .. } = d else {
                    return ParamKind::Other;
                };
                width = width.and_then(|w| {
                    let n = fold_arg(left, &names)?.abs_diff(fold_arg(right, &names)?);
                    w.checked_mul(n.checked_add(1)?)
                });
                dims.push(((**left).clone(), (**right).clone()));
            }
            match width {
                Some(bits) => ParamKind::Int { bits, signed },
                None => ParamKind::Ranged { dims, signed },
            }
        };
        match dt {
            DataType::IntegerAtom { kind, signing, .. } => {
                let bits = match kind {
                    IntegerAtomType::Byte => 8,
                    IntegerAtomType::ShortInt => 16,
                    IntegerAtomType::Int | IntegerAtomType::Integer => 32,
                    IntegerAtomType::LongInt | IntegerAtomType::Time => 64,
                };
                let signed = match signing {
                    Some(sg) => matches!(sg, Signing::Signed),
                    None => !matches!(kind, IntegerAtomType::Time),
                };
                ParamKind::Int { bits, signed }
            }
            DataType::IntegerVector { signing, dimensions, .. } => {
                vector(dimensions, matches!(signing, Some(Signing::Signed)))
            }
            DataType::Implicit { signing: None, dimensions, .. } if dimensions.is_empty() => {
                ParamKind::Untyped
            }
            DataType::Implicit { signing, dimensions, .. } if !dimensions.is_empty() => {
                vector(dimensions, matches!(signing, Some(Signing::Signed)))
            }
            DataType::Real { .. } => ParamKind::Real,
            DataType::Simple { kind: SimpleType::String, .. } => ParamKind::Str,
            DataType::Enum(_) => ParamKind::Enum,
            DataType::TypeReference { name, dimensions, type_args, .. }
                if dimensions.is_empty() && type_args.is_empty() =>
            {
                let ty = if name.has_scope() {
                    let mut path: Vec<String> =
                        name.scopes.iter().map(|s| s.name.name.clone()).collect();
                    path.push(name.name.name.clone());
                    self.scoped_type(&path)
                } else {
                    self.lookup_type(&name.name.name)
                };
                match ty {
                    Some(Ty::Int { bits: Some(bits), signed, .. }) => ParamKind::Int { bits, signed },
                    Some(Ty::Enum { .. }) => ParamKind::Enum,
                    Some(Ty::Real { .. }) => ParamKind::Real,
                    Some(Ty::Str) => ParamKind::Str,
                    _ => ParamKind::Other,
                }
            }
            _ => ParamKind::Other,
        }
    }

    /// The value of the constant `e` as a parameter of type `kind`.
    fn param_value(&self, kind: &ParamKind, e: &Expression) -> Option<i64> {
        let v = fold_arg(e, &|n| self.arg_const(n))?;
        match kind {
            ParamKind::Int { bits, signed } => cut_int(v, *bits, *signed),
            ParamKind::Untyped => Some(v),
            _ => None,
        }
    }

    /// The value of the parameter `n` that every instance and specialization
    /// of the scope gives it.
    fn arg_const(&self, n: &str) -> Option<i64> {
        if self.gen_depth > 0 {
            return None;
        }
        for l in self.stack.iter().rev() {
            let s = l.get();
            if s.vars.contains_key(n) {
                return s.arg_consts.get(n).copied().filter(|_| !s.generic);
            }
            if s.opaque {
                return None;
            }
        }
        None
    }

    /// §8.25: whether two class types of one base are the same
    /// specialization; None when that is not known. A bare `C` is the
    /// default specialization.
    fn same_spec_of(&self, a: &str, b: &str) -> Option<bool> {
        let sig = |n: &str| {
            class_tag_sig(n)
                .map(str::to_string)
                .or_else(|| self.default_class_sig(class_base(n)))
        };
        if a == b && !a.contains(['?', '~']) {
            return Some(true);
        }
        same_spec(&sig(a)?, &sig(b)?)
    }

    /// §8.25: the level `(class, arguments)` a class type names. A tagged
    /// `C#<..>` carries its own arguments; a bare `C` takes the declared
    /// defaults (§8.25: a bare `C` is `C#(defaults)`); a non-parameterized
    /// class has no arguments. None when the defaults are not renderable.
    fn spec_level(&self, name: &str) -> Option<(String, Vec<String>)> {
        let base = class_base(name);
        self.class(base)?;
        let sig = match class_tag_sig(name) {
            Some(s) => s.to_string(),
            None if self.param_class(base).is_some() => self.default_class_sig(base)?,
            None => String::new(),
        };
        let args = if sig.is_empty() {
            Vec::new()
        } else {
            split_sig(&sig)
                .into_iter()
                .map(|a| a.trim().to_string())
                .collect()
        };
        Some((base.to_string(), args))
    }

    /// §8.25, §8.15: the base of the level `(base, args)`, with the level's
    /// arguments substituted into the `extends` clause. `class C #(type T = B)
    /// extends T` (`class D4 #(type P = C#(real)) extends P`, §8.25) binds the
    /// base to the level's argument for `T`, so `Cn#(Cn#(Leaf,2),3)` is a
    /// direct subclass of `Cn#(Leaf,2)` — a relation the name-only chain walk
    /// of `class_chain_any` cannot see.
    fn spec_parent(&self, base: &str, args: &[String]) -> SpecParent {
        let Some(ci) = self.class(base) else {
            return SpecParent::Unknown;
        };
        if ci.interface {
            return SpecParent::Unknown;
        }
        let Some(ext) = ci.base.as_deref() else {
            return SpecParent::Root;
        };
        // Only `extends <type parameter>` is a substituted hop here. A base
        // that names a class keeps arguments this pass does not model, so the
        // walk stops rather than guess.
        let Some(j) = ci.params.iter().position(|p| p.is_type && p.name == ext) else {
            return SpecParent::Unknown;
        };
        let bound = match args.get(j) {
            // An argument this pass cannot spell (`?`, an unknown-typed `~4`)
            // is NOT the parameter's default: substituting the default would
            // move the level to a different specialization. Stop instead.
            Some(a) if a.is_empty() => match ci.params.get(j).and_then(|p| p.default.as_ref()) {
                Some(ParamDefault::Type(_, sig)) => sig.clone(),
                _ => return SpecParent::Unknown,
            },
            Some(a) if !a.contains(['?', '~']) => a.clone(),
            _ => return SpecParent::Unknown,
        };
        match self.spec_level(&bound) {
            Some((b, a)) => SpecParent::Level(b, a),
            None => SpecParent::Unknown,
        }
    }

    /// §8.25, §8.15: is the level `sub` the level `sup`, or a class derived
    /// from it, when a generic class's base depends on its own parameters?
    /// `derives` compares class NAMES along the declared `extends` chain, so
    /// it never projects a level's arguments into the base's parameters and
    /// reports two related levels as unrelated specializations. `None` when a
    /// hop cannot be spelled (an unrenderable `?` argument, a base this pass
    /// does not model): a false positive here would reject a legal design, so
    /// the caller must accept.
    #[inline(never)]
    fn spec_assignable(&self, sub: &str, sup: &str) -> Option<bool> {
        let (sup_base, sup_args) = self.spec_level(sup)?;
        let (mut base, mut args) = self.spec_level(sub)?;
        for _ in 0..32 {
            if same_class_base(&base, &sup_base, self.env.class_names)
                && same_spec(&args.join(","), &sup_args.join(",")) == Some(true)
            {
                return Some(true);
            }
            match self.spec_parent(&base, &args) {
                SpecParent::Level(b, a) => {
                    if b == base && a == args {
                        return None;
                    }
                    base = b;
                    args = a;
                }
                // No base left, and nothing on the chain matched.
                SpecParent::Root => return Some(false),
                SpecParent::Unknown => return None,
            }
        }
        None
    }

    /// The base identifier a `#(...)` type argument names (`int`, `Parent`,
    /// or `Parent#(8)` → `Parent`). Returns `None` for a non-ident argument.
    fn type_arg_leaf(&self, arg: &Expression) -> Option<String> {
        self.type_arg_leaf_kind(&arg.kind)
    }

    fn type_arg_leaf_kind(&self, kind: &ExprKind) -> Option<String> {
        match kind {
            ExprKind::Ident(h) if h.root.is_none() && h.path.len() == 1 => {
                Some(h.path[0].name.name.clone())
            }
            ExprKind::TypeLiteral(dt) => match dt.as_ref() {
                DataType::TypeReference { name, .. } if name.scopes.is_empty() => {
                    Some(name.name.name.clone())
                }
                _ => None,
            },
            _ => None,
        }
    }

    fn check_type_actual(&mut self, actual: &Expression) {
        let unknown = match &actual.kind {
            ExprKind::Ident(h)
                if h.root.is_none() && h.path.len() == 1 && h.path[0].selects.is_empty() =>
            {
                Some(h.path[0].name.name.as_str())
            }
            ExprKind::TypeLiteral(dt) => {
                if let DataType::TypeReference { name, .. } = dt.as_ref() {
                    if name.scopes.is_empty() {
                        Some(name.name.name.as_str())
                    } else {
                        None
                    }
                } else {
                    None
                }
            }
            _ => None,
        };
        if let Some(n) = unknown {
            // Virtual interface types are retained as source text by the
            // parser; their names and parameters need interface resolution.
            if !n.starts_with("virtual ")
                && !matches!(
                    n,
                    "bit"
                        | "logic"
                        | "reg"
                        | "byte"
                        | "shortint"
                        | "int"
                        | "longint"
                        | "integer"
                        | "time"
                        | "shortreal"
                        | "real"
                        | "realtime"
                        | "string"
                        | "chandle"
                        | "event"
                        | "void"
                        | "mailbox"
                        | "semaphore"
                        | "process"
                        | "weak_reference"
                )
                && self.lookup_type(n).is_none()
                && !self.env.class_names.contains_key(n)
                // SourceDefinition omits compilation-unit imports. A type
                // provided by a package may be visible through one, so its
                // visibility is uncertain here; only reject unknown names.
                && !{
                    self.read_packages.set(true);
                    self.env.packages.values().any(|p| p.types.contains_key(n))
                }
                && self.seen.insert(actual.span.start as usize)
            {
                self.report(
                    actual.span,
                    format!(
                        "type argument '{n}' is not a declared type (IEEE 1800-2017 §6.20.2, §8.25)"
                    ),
                );
            }
        }
    }

    /// Walk a class's ancestry: Some(chain) when every class on it is known
    /// and unparameterized.
    fn chain(&self, name: &str) -> Option<Vec<Rc<ClassInfo>>> {
        let mut out = Vec::new();
        let mut cur = name.to_string();
        loop {
            let ci = self.class(&cur)?.clone();
            if ci.param || out.len() > 64 {
                return None;
            }
            let next = ci.base.clone();
            out.push(ci);
            match next {
                Some(b) => cur = b,
                None => return Some(out),
            }
        }
    }

    /// Walk a class's ancestry without bailing on parameterized classes.
    /// Returns `None` only when any class on the chain is unknown (e.g. a
    /// type parameter base `extends T`) or cyclic.
    fn class_chain_any(&self, name: &str) -> Option<Vec<(String, Rc<ClassInfo>)>> {
        let pkg = name.split_once("::").map(|(p, _)| p);
        let mut out = Vec::new();
        let mut cur = name.to_string();
        loop {
            let ci = self.class(&cur)?.clone();
            if out.len() > 64 {
                return None;
            }
            let next = ci.base.as_ref().map(|b| {
                if (class_tag_sig(&cur).is_some() || out.is_empty())
                    && let Some(idx) = ci.params.iter().position(|p| p.is_type && p.name == *b)
                {
                    let sig = class_tag_sig(&cur)
                        .map(str::to_string)
                        .or_else(|| self.default_class_sig(class_base(&cur)));
                    if let Some(sig) = sig
                        && let Some(arg) = split_sig(&sig).get(idx)
                    {
                        let arg = arg.trim();
                        if !arg.is_empty() && arg != "?" {
                            return arg.to_string();
                        }
                    }
                }
                b.clone()
            });
            out.push((cur, ci));
            match next {
                Some(b) => {
                    cur = match pkg {
                        Some(p)
                            if !b.contains("::") && self.class(&format!("{p}::{b}")).is_some() =>
                        {
                            format!("{p}::{b}")
                        }
                        _ => b,
                    };
                }
                None => return Some(out),
            }
        }
    }

    /// §8.15: is class `sub` the class `sup` or derived from it?
    fn derives(&self, sub: &str, sup: &str) -> Option<bool> {
        self.derives_impl(sub, sup, false)
    }

    /// §8.15: is class `sub` strictly derived from `sup` (excluding `sub` itself)?
    fn strictly_derives(&self, sub: &str, sup: &str) -> Option<bool> {
        self.derives_impl(sub, sup, true)
    }

    fn derives_impl(&self, sub: &str, sup: &str, strict: bool) -> Option<bool> {
        let sup_ci = self.class(sup)?;
        if sup_ci.interface {
            let sup_base = class_base(sup);
            let sup_short = sup_base.rsplit("::").next();
            let matches_sup = |name: &str| {
                let cb = class_base(name);
                cb == sup_base
                    || (sup_short.is_some_and(|s| cb.rsplit("::").next() == Some(s))
                        && self.is_class_name(sup_short.unwrap()))
            };
            let mut queue: std::collections::VecDeque<String> = std::collections::VecDeque::new();
            let mut seen: HashSet<String> = HashSet::default();
            if strict {
                if let Some(sub_ci) = self.class(sub) {
                    if let Some(b) = &sub_ci.base {
                        queue.push_back(b.clone());
                    }
                    for imp in &sub_ci.implements {
                        queue.push_back(imp.clone());
                    }
                }
            } else {
                queue.push_back(sub.to_string());
            }
            while let Some(cn) = queue.pop_front() {
                if !seen.insert(cn.clone()) {
                    continue;
                }
                if matches_sup(&cn) {
                    return Some(true);
                }
                if let Some(ci) = self.class(&cn) {
                    if let Some(b) = &ci.base {
                        queue.push_back(b.clone());
                    }
                    for imp in &ci.implements {
                        queue.push_back(imp.clone());
                    }
                }
            }
            return Some(false);
        }
        // §8.25: a level of a generic class whose base is one of its own
        // parameters is not on the name-only chain (`class_chain_any` stops
        // at `extends T`), so consult the substituted walk first. It only
        // ever answers yes: an unknown or negative answer falls through to
        // the name walk.
        if (is_tagged_class(sub) || is_tagged_class(sup))
            && self.spec_assignable(sub, sup) == Some(true)
        {
            return Some(true);
        }
        let chain = self.class_chain_any(sub)?;
        let sup_short = class_base(sup).rsplit("::").next();
        for (c, _) in chain.iter().skip(usize::from(strict)) {
            let cb = class_base(c);
            let name_match = cb == class_base(sup)
                || (sup_short.is_some_and(|s| cb.rsplit("::").next() == Some(s))
                    && self.is_class_name(sup_short.unwrap()));
            if name_match {
                if class_tag_sig(c).is_some()
                    && self.param_class(class_base(sup)).is_some()
                    && self.same_spec_of(c, sup) == Some(false)
                {
                    continue;
                }
                return Some(true);
            }
        }
        Some(false)
    }

    fn class_prop(&self, class: &str, member: &str) -> Ty {
        let Some(chain) = self.chain(class) else {
            return Ty::Unknown;
        };
        for ci in chain {
            if let Some(t) = ci.props.get(member) {
                return t.clone();
            }
        }
        Ty::Unknown
    }

    fn class_method(&self, class: &str, member: &str) -> Option<Rc<Sig>> {
        for ci in self.chain(class)? {
            if let Some(s) = ci.methods.get(member) {
                return Some(s.clone());
            }
        }
        None
    }

    /// §8.30.3–§8.30.5: the builtin `std::weak_reference` instance/static
    /// methods have FIXED signatures even though the class is not in
    /// `module.classes` (so `class_method` finds none). `clear()` is a void
    /// function with no arguments (§8.30.4); `get()` takes no arguments
    /// (§8.30.3); `get_id(T obj)` takes exactly one (§8.30.5). Routing them
    /// through the generic `check_call`/`check_call_kind` rejects
    /// `wr.clear(1)` (too many arguments) and `int x = wr.clear();`
    /// (void used as a value).
    fn weak_reference_builtin_sig(member: &str) -> Option<Sig> {
        use crate::ast::types::PortDirection;
        let port = |name: &str| PortSig {
            name: name.to_string(),
            dir: PortDirection::Input,
            ty: Ty::Unknown,
            has_default: false,
        };
        Some(match member {
            "get" => Sig {
                ret: Ty::Unknown,
                ports: vec![],
                is_task: false,
            },
            "clear" => Sig {
                ret: Ty::Void,
                ports: vec![],
                is_task: false,
            },
            "get_id" => Sig {
                ret: Ty::int(Some(64), true, false),
                ports: vec![port("obj")],
                is_task: false,
            },
            _ => return None,
        })
    }

    /// Whether `member` is one of an enum written in a parameter of `class`
    /// or of its bases.
    fn class_param_enum_member(&self, class: &str, member: &str) -> bool {
        self.chain(class).is_some_and(|chain| {
            chain
                .iter()
                .any(|ci| ci.param_enums.as_ref().is_none_or(|m| m.contains(member)))
        })
    }

    /// §8.4, §8.6: a member reached through a handle of class `class` must be
    /// declared in the class or a base class, or be a built-in method
    /// (§18.6–§18.8, §18.13). False when any of the chain is not visible,
    /// parameterized, an interface class or holds a member this pass cannot
    /// name.
    fn class_lacks_member(&self, class: &str, member: &str) -> bool {
        const BUILTIN: &[&str] = &[
            "new",
            "randomize",
            "pre_randomize",
            "post_randomize",
            "srandom",
            "get_randstate",
            "set_randstate",
            "rand_mode",
            "constraint_mode",
        ];
        if BUILTIN.contains(&member) {
            return false;
        }
        if class_base(class) == "weak_reference" {
            return !matches!(member, "get" | "clear" | "get_id");
        }
        let Some(chain) = self.chain(class) else {
            return false;
        };
        if chain.iter().any(|ci| ci.interface || ci.open) {
            return false;
        }
        !chain.iter().any(|ci| {
            ci.props.contains_key(member)
                || ci.methods.contains_key(member)
                || ci.types.contains_key(member)
                || ci.others.contains(member)
                || ci.params.iter().any(|p| p.name == member)
        })
    }

    // ---- expressions -------------------------------------------------------

    fn ty_of(&self, e: &Expression) -> Ty {
        match &e.kind {
            ExprKind::Number(bx_number1) if matches!(&**bx_number1, NumberLiteral::Integer { .. }) => { let NumberLiteral::Integer {
                size,
                signed,
                base,
                value,
                ..
             } = &**bx_number1 else { unreachable!() }; Ty::int(
                Some(size.unwrap_or(32) as u64),
                *signed || (size.is_none() && *base == NumberBase::Decimal),
                value
                    .chars()
                    .any(|c| matches!(c, 'x' | 'X' | 'z' | 'Z' | '?')),
            ) },
            ExprKind::Number(bx_number2) if matches!(&**bx_number2, NumberLiteral::Real(_)) => Ty::Real { short: false },
            ExprKind::Ident(h) => {
                if h.root.is_some() || h.path.is_empty() {
                    return Ty::Unknown;
                }
                let first = &h.path[0];
                let mut t = if first.name.name == "this" {
                    match &self.cur_class {
                        Some(c) => Ty::Class(c.as_str().into()),
                        None => return Ty::Unknown,
                    }
                } else {
                    match self.lookup_var(&first.name.name) {
                        Some(t) => t,
                        None => return Ty::Unknown,
                    }
                };
                for s in &first.selects {
                    t = self.index_ty(t, s);
                }
                for seg in &h.path[1..] {
                    t = self.member_ty(t, &seg.name.name);
                    for s in &seg.selects {
                        t = self.index_ty(t, s);
                    }
                }
                t
            }
            ExprKind::Index { expr, index } => {
                let t = self.ty_of(expr);
                self.index_ty(t, index)
            }
            ExprKind::RangeSelect(bx_range_select) => { let (expr, kind, left, right) = (&bx_range_select.expr, &bx_range_select.kind, &bx_range_select.left, &bx_range_select.right); match self.ty_of(expr) {
                Ty::Unpacked { mut dims, elem } => {
                    let (len, desc) = match kind {
                        RangeKind::Constant => {
                            match (self.eval_const(left), self.eval_const(right)) {
                                (Some(CVal::Int(l)), Some(CVal::Int(r))) => {
                                    (Some(l.abs_diff(r) + 1), Some(l > r))
                                }
                                _ => (None, None),
                            }
                        }
                        RangeKind::IndexedUp => (
                            self.eval_const(right).and_then(|c| match c {
                                CVal::Int(w) if w > 0 => Some(w.unsigned_abs()),
                                _ => None,
                            }),
                            Some(false),
                        ),
                        RangeKind::IndexedDown => (
                            self.eval_const(right).and_then(|c| match c {
                                CVal::Int(w) if w > 0 => Some(w.unsigned_abs()),
                                _ => None,
                            }),
                            Some(true),
                        ),
                    };
                    dims[0] = Dim::Fixed { len, desc };
                    Ty::Unpacked { dims, elem }
                }
                t if t.is_packed_value() => Ty::int(None, false, four_state(&t)),
                _ => Ty::Unknown,
            } },
            ExprKind::MemberAccess(bx_member_access) => {let (expr, member) = (&bx_member_access.expr, &bx_member_access.member);
                // §8.23: `C::member` types in class C's scope, not through
                // a shadowing property named C.
                if bx_member_access.scoped
                    && let ExprKind::Ident(h) = &expr.kind
                    && h.path.len() == 1
                    && self.env.classes.contains_key(&h.path[0].name.name)
                {
                    return self.member_ty(
                        Ty::Class(h.path[0].name.name.as_str().into()),
                        &member.name,
                    );
                }
                let t = self.ty_of(expr);
                self.member_ty(t, &member.name)
            }
            ExprKind::Unary { op, operand } => {
                let t = self.ty_of(operand);
                match op {
                    UnaryOp::LogNot
                    | UnaryOp::BitAnd
                    | UnaryOp::BitNand
                    | UnaryOp::BitOr
                    | UnaryOp::BitNor
                    | UnaryOp::BitXor
                    | UnaryOp::BitXnor
                        if t.is_packed_value() =>
                    {
                        Ty::int(Some(1), false, four_state(&t))
                    }
                    UnaryOp::Plus | UnaryOp::Minus | UnaryOp::BitNot => match t {
                        Ty::Real { .. } if *op != UnaryOp::BitNot => t,
                        t if t.is_packed_value() => {
                            let (bits, signed) = int_shape(&t);
                            Ty::int(bits, signed, four_state(&t))
                        }
                        _ => Ty::Unknown,
                    },
                    _ => Ty::Unknown,
                }
            }
            ExprKind::Binary { op, left, right } => {
                let (l, r) = (self.ty_of(left), self.ty_of(right));
                let numeric = |t: &Ty| t.is_packed_value() || matches!(t, Ty::Real { .. });
                match op {
                    BinaryOp::Eq
                    | BinaryOp::Neq
                    | BinaryOp::CaseEq
                    | BinaryOp::CaseNeq
                    | BinaryOp::WildcardEq
                    | BinaryOp::WildcardNeq
                    | BinaryOp::LogAnd
                    | BinaryOp::LogOr
                    | BinaryOp::LogImplies
                    | BinaryOp::LogEquiv
                    | BinaryOp::Lt
                    | BinaryOp::Leq
                    | BinaryOp::Gt
                    | BinaryOp::Geq
                        if l != Ty::Unknown && r != Ty::Unknown =>
                    {
                        Ty::int(Some(1), false, false)
                    }
                    BinaryOp::Add
                    | BinaryOp::Sub
                    | BinaryOp::Mul
                    | BinaryOp::Div
                    | BinaryOp::Mod
                    | BinaryOp::Power
                    | BinaryOp::BitAnd
                    | BinaryOp::BitOr
                    | BinaryOp::BitXor
                    | BinaryOp::BitXnor
                        if numeric(&l) && numeric(&r) =>
                    {
                        if matches!(l, Ty::Real { .. }) || matches!(r, Ty::Real { .. }) {
                            Ty::Real { short: false }
                        } else {
                            let (_, ls) = int_shape(&l);
                            let (_, rs) = int_shape(&r);
                            Ty::int(None, ls && rs, four_state(&l) || four_state(&r))
                        }
                    }
                    BinaryOp::ShiftLeft
                    | BinaryOp::ShiftRight
                    | BinaryOp::ArithShiftLeft
                    | BinaryOp::ArithShiftRight
                        if l.is_packed_value() && numeric(&r) =>
                    {
                        let (bits, signed) = int_shape(&l);
                        Ty::int(bits, signed, four_state(&l))
                    }
                    _ => Ty::Unknown,
                }
            }
            ExprKind::Conditional {
                then_expr,
                else_expr,
                ..
            } => {
                let (a, b) = (self.ty_of(then_expr), self.ty_of(else_expr));
                if a == b { a } else { Ty::Unknown }
            }
            ExprKind::Call(bx_call) => { let func = &bx_call.func; match &func.kind {
                ExprKind::Ident(h)
                    if h.root.is_none()
                        && h.path.len() == 1
                        && h.path[0].selects.is_empty()
                        && h.path[0].name.name != "new" =>
                {
                    match self.lookup_sub(&h.path[0].name.name) {
                        Some(s) => s.ret.clone(),
                        None => Ty::Unknown,
                    }
                }
                _ => Ty::Unknown,
            } },
            ExprKind::Null => Ty::Null,
            ExprKind::This => match &self.cur_class {
                Some(c) => Ty::Class(c.as_str().into()),
                None => Ty::Unknown,
            },
            // A cast contributes its target type to the operand's type so the
            // assignment checks can see through it (§6.19.3: a value of enum
            // type e_t is still a value of e_t — a cast to a *different* enum
            // does not make the assignment to that enum legal). `e_t'(x)` is
            // lowered to `$__xz_named_cast(e_t, x)`; `int'(x)`/`byte'(x)` to
            // `$__xz_type_cast(int, x)` (both in xezim-parser §6.24.1).
            ExprKind::SystemCall(bx_system_call) => { let (name, args) = (&bx_system_call.name, &bx_system_call.args); match name.as_str() {
                "$__xz_named_cast" => {
                    let mut t = Ty::Unknown;
                    if let Some(target) = args.first() {
                        t = self.cast_target_ty(target);
                    }
                    t
                }
                "$__xz_type_cast" => {
                    let mut t = Ty::Unknown;
                    if let Some(target) = args.first() {
                        t = self.cast_target_ty(target);
                    }
                    t
                }
                _ => Ty::Unknown,
            } },
            _ => Ty::Unknown,
        }
    }

    /// The type a `$__xz_named_cast`/`$__xz_type_cast` target names — an
    /// `Ident`/`MemberAccess` spelling a typedef, or a `TypeLiteral`. Used so
    /// the assignment checks can see an enum-typed cast result (§6.19.3).
    fn cast_target_ty(&self, target: &Expression) -> Ty {
        if let ExprKind::TypeLiteral(dt) = &peel_parens(target).kind {
            match dt.as_ref() {
                DataType::Real { kind, .. } => {
                    return Ty::Real {
                        short: *kind == RealType::ShortReal,
                    };
                }
                DataType::Simple {
                    kind: SimpleType::String,
                    ..
                } => return Ty::Str,
                _ => {}
            }
        }
        let mut names = Vec::new();
        if !type_path(target, &mut names) {
            return Ty::Unknown;
        }
        if let [single] = names.as_slice() {
            match single.as_str() {
                "real" | "realtime" => return Ty::Real { short: false },
                "shortreal" => return Ty::Real { short: true },
                "string" => return Ty::Str,
                _ => {}
            }
        }
        self.scoped_type(&names).unwrap_or(Ty::Unknown)
    }

    // §6.19.3 / §8.23: a qualified cast keeps the declaring typedef's identity.
    fn scoped_type(&self, names: &[String]) -> Option<Ty> {
        // Elaboration can flatten package class names into one identifier.
        if names.iter().any(|n| n.contains("::")) {
            let expanded = names
                .iter()
                .flat_map(|n| n.split("::").map(str::to_string))
                .collect::<Vec<_>>();
            return self.scoped_type(&expanded);
        }
        let (leaf, scopes) = names.split_last()?;
        if scopes.is_empty() {
            return self.lookup_type(leaf);
        }
        if scopes.len() == 1
            && {
                self.read_packages.set(true);
                true
            }
            && let Some(p) = self.env.packages.get(&scopes[0])
        {
            return p.types.get(leaf).cloned().or_else(|| {
                let qualified = format!("{}::{}", scopes[0], leaf);
                self.class(&qualified).map(|_| Ty::Class(qualified.into()))
            });
        }
        let qualified = scopes.join("::");
        let mut current = if self.class(&qualified).is_some() {
            qualified
        } else if scopes.len() == 1 {
            scopes[0].clone()
        } else {
            return None;
        };
        for _ in 0..64 {
            let class = self.class(&current)?;
            if class.param {
                return None;
            }
            if let Some(t) = class
                .types
                .get(leaf)
                .or_else(|| class.types.get(&format!("{current}::{leaf}")))
            {
                return Some(t.clone());
            }
            current = class.base.clone()?;
        }
        None
    }

    fn index_ty(&self, t: Ty, index: &Expression) -> Ty {
        if matches!(index.kind, ExprKind::Range(..)) {
            return Ty::Unknown;
        }
        match t {
            Ty::Unpacked { mut dims, elem } => {
                dims.remove(0);
                if dims.is_empty() {
                    *elem
                } else {
                    Ty::Unpacked { dims, elem }
                }
            }
            Ty::PackedArray { elem, .. } => *elem,
            t if t.is_packed_value() => Ty::int(None, false, four_state(&t)),
            _ => Ty::Unknown,
        }
    }

    fn member_ty(&self, t: Ty, member: &str) -> Ty {
        match t {
            Ty::Struct(s) => s
                .members
                .iter()
                .find(|(n, _)| n == member)
                .map(|(_, t)| t.clone())
                .unwrap_or(Ty::Unknown),
            Ty::Class(c) => self.class_prop(&c, member),
            _ => Ty::Unknown,
        }
    }

    // ---- checks ------------------------------------------------------------

    /// §7.2: `s.m` names a member of struct `s`; §8.4, §8.6: `h.m` names a
    /// member of the class of handle `h`.
    fn check_struct_members(&mut self, e: &Expression) {
        let mut missing: Vec<(String, Option<Rc<str>>, Span)> = Vec::new();
        let mut wr_specs: Vec<(Span, String)> = Vec::new();
        visit_expr(e, &mut |x| {
            if let ExprKind::Specialization(bx_specialization) = &x.kind
            {let (base, type_args_text) = (&bx_specialization.base, &bx_specialization.type_args_text);
                let is_wr = match &base.kind {
                    ExprKind::Ident(h) => {
                        (h.path.len() == 1 && h.path[0].name.name == "weak_reference")
                            || (h.path.len() == 2
                                && h.path[0].name.name == "std"
                                && h.path[1].name.name == "weak_reference")
                    }
                    ExprKind::MemberAccess(bx_member_access2) => {let (expr, member) = (&bx_member_access2.expr, &bx_member_access2.member);
                        member.name == "weak_reference"
                            && matches!(&expr.kind, ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].name.name == "std")
                    }
                    _ => false,
                };
                if is_wr {
                    wr_specs.push((x.span, type_args_text.trim().to_string()));
                }
            }
            if self.check_parenthesized_field(x) {
                return;
            }
            let scoped = match &x.kind {
                ExprKind::MemberAccess(access) => access.scoped,
                ExprKind::Ident(h) => h.path.get(1).is_some_and(|s| s.scoped),
                _ => false,
            };
            let (base, members): (Ty, Vec<&xezim_core::ast::Identifier>) = match &x.kind {
                ExprKind::MemberAccess(bx_member_access3)
                    if self.scoped_body && matches!(bx_member_access3.expr.kind, ExprKind::This) =>
                {let _expr = &bx_member_access3.expr;
                    return;
                }
                // §8.23: explicit scope resolution bypasses a namesake property.
                ExprKind::MemberAccess(access) if access.scoped
                    && matches!(&access.expr.kind, ExprKind::Ident(h)
                        if h.path.len() == 1 && self.env.classes.contains_key(&h.path[0].name.name)) =>
                {
                    let ExprKind::Ident(h) = &access.expr.kind else { unreachable!() };
                    (Ty::Class(h.path[0].name.name.as_str().into()), vec![&access.member])
                }
                ExprKind::MemberAccess(bx_member_access4) => { let (expr, member) = (&bx_member_access4.expr, &bx_member_access4.member); (self.ty_of(expr), vec![member]) },
                ExprKind::Ident(h) if h.root.is_none() && h.path.len() > 1 => {
                    let mut base = if h.path[0].name.name == "this" {
                        match &self.cur_class {
                            Some(c) if !self.scoped_body => Ty::Class(c.as_str().into()),
                            _ => return,
                        }
                    } else if h.path[1].scoped
                        && self.env.classes.contains_key(&h.path[0].name.name)
                    {
                        Ty::Class(h.path[0].name.name.as_str().into())
                    } else {
                        match self.lookup_var(&h.path[0].name.name) {
                            Some(t) => t,
                            None => return,
                        }
                    };
                    // §7.2, §7.4.4: a member of an element of a packed or
                    // unpacked struct array (`tickets[0].m`).
                    for sel in &h.path[0].selects {
                        base = self.index_ty(base, sel);
                    }
                    if !h.path[0].selects.is_empty() && !matches!(base, Ty::Struct(_)) {
                        return;
                    }
                    (base, h.path[1..].iter().map(|s| &s.name).collect())
                }
                _ => return,
            };
            let mut t = base;
            for (i, m) in members.into_iter().enumerate() {
                // §18.8: `s.rand_mode()` is the built-in method of a random
                // struct variable, not a member of the struct.
                if let Ty::Struct(st) = &t
                    && m.name != "rand_mode"
                    && !st.members.iter().any(|(n, _)| *n == m.name)
                {
                    missing.push((m.name.clone(), None, m.span));
                    return;
                }
                if let Ty::Class(c) = &t
                    && self.class_lacks_member(c, &m.name)
                    && !(scoped && i == 0 && self.class_param_enum_member(c, &m.name))
                {
                    missing.push((m.name.clone(), Some(c.clone()), m.span));
                    return;
                }
                t = self.member_ty(t, &m.name);
            }
        });
        for (span, arg) in wr_specs {
            let nonclass = !self.enclosing_type_param(&arg)
                && (self.is_definite_nonclass_type(&arg)
                    || arg.starts_with("virtual ")
                    || arg
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_ascii_digit() || c == '\''));
            if nonclass && self.seen.insert(span.start as usize) {
                self.report(
                    span,
                    "type parameter T of std::weak_reference#(T) must be a class type (IEEE 1800-2023 §8.30.1)"
                        .to_string(),
                );
            }
        }
        for (m, class, span) in missing {
            let msg = match class {
                Some(c) => format!(
                    "'{m}' is not a member of class '{c}' or its base classes (IEEE 1800-2017 §8.4, §8.6)"
                ),
                None => {
                    format!("'{m}' is not a member of the struct or union (IEEE 1800-2017 §7.2)")
                }
            };
            self.report(span, msg);
        }
    }

    /// A.8.2 permits a parenthesized method-call root, even with omitted
    /// call parentheses; A.8.3's struct field select needs a hierarchical name.
    fn check_parenthesized_field(&mut self, e: &Expression) -> bool {
        let ExprKind::MemberAccess(bx_member_access5) = &e.kind else {
            return false;
        };let expr = &bx_member_access5.expr;
        let ExprKind::Paren(inner) = &expr.kind else {
            return false;
        };
        let mut receiver = inner.as_ref();
        while let ExprKind::Paren(inner) = &receiver.kind {
            receiver = inner;
        }
        if matches!(self.ty_of(receiver), Ty::Struct(_)) {
            if self.seen.insert(e.span.start as usize) {
                self.report(
                    e.span,
                    "member select cannot follow a parenthesized expression (IEEE 1800-2017 A.8.3)"
                        .into(),
                );
            }
            return true;
        }
        false
    }

    /// A parameter, genvar or enum member (not a variable, and not a
    /// block-level `static` that may be either).
    fn is_definite_const(&self, n: &str) -> bool {
        for l in self.stack.iter().rev() {
            let s = l.get();
            if s.vars.contains_key(n) {
                return !s.nonconst.contains(n) && !s.unsure.contains(n);
            }
            if s.opaque {
                return false;
            }
        }
        false
    }

    /// If `e` is `<handle>.<member>`, return `(class_name, member_name, member_span)`.
    fn handle_member_of<'b>(&self, e: &'b Expression) -> Option<(String, &'b str, Span)> {
        match &peel_parens(e).kind {
            ExprKind::MemberAccess(bx_member_access6) => { let (expr, member) = (&bx_member_access6.expr, &bx_member_access6.member); match self.ty_of(expr) {
                Ty::Class(cn) => Some((cn.to_string(), member.name.as_str(), member.span)),
                _ => None,
            } },
            ExprKind::Ident(h) if h.root.is_none() && h.path.len() >= 2 => {
                let last = h.path.last()?;
                let mut base = h.clone();
                base.path.pop();
                let base_ty = self.ty_of(&Expression::new(ExprKind::Ident(Box::new(*base)), h.span));
                match base_ty {
                    Ty::Class(cn) => {
                        Some((cn.to_string(), last.name.name.as_str(), last.name.span))
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// §6.20/§8.5: a parameter, localparam, genvar or enum member is a constant
    /// and cannot be assigned (including class parameters through a handle).
    fn check_target_is_variable(&mut self, lv: &Expression) {
        let mut cur = lv;
        loop {
            loop {
                match &cur.kind {
                    ExprKind::Index { expr, .. } => cur = expr,
                    ExprKind::RangeSelect(__z) => cur = &__z.expr,
                    ExprKind::Paren(expr) => cur = expr,
                    _ => break,
                }
            }
            if let Some((cn, member, span)) = self.handle_member_of(cur)
                && let Some(chain) = self.class_chain_any(&cn)
            {
                for (_, ci) in &chain {
                    if ci.props.contains_key(member) {
                        break;
                    }
                    if ci.params.iter().any(|p| !p.is_type && p.name == member)
                        || ci.const_params.contains(member)
                    {
                        self.report(
                            span,
                            format!(
                                "cannot assign to class parameter '{member}' through a class \
                                 handle (IEEE 1800-2023 §8.5, §6.20)"
                            ),
                        );
                        return;
                    }
                }
            }
            match &cur.kind {
                ExprKind::MemberAccess(bx_member_access7) => { let expr = &bx_member_access7.expr; cur = expr },
                ExprKind::Concatenation(xs) => {
                    for x in xs {
                        self.check_target_is_variable(x);
                    }
                    return;
                }
                ExprKind::Ident(h) if h.root.is_none() && !h.path.is_empty() => {
                    let n = &h.path[0].name.name;
                    if h.path.len() == 1 && self.is_definite_const(n) {
                        self.report(
                            h.path[0].name.span,
                            format!(
                                "'{n}' is a parameter or other constant, not a variable, and \
                                 cannot be assigned (IEEE 1800-2017 §6.20)"
                            ),
                        );
                    }
                    return;
                }
                _ => return,
            }
        }
    }

    fn report(&mut self, span: Span, msg: String) {
        let loc = xezim_core::elaborate::span_location_of(self.elab, span, &self.owner);
        self.errs.push(match loc {
            Some(l) => format!("{l}: {msg}"),
            None => msg,
        });
    }

    /// `target = rhs` where `target` has type `lt`; `what` names the target
    /// (built only for a report).
    fn check_value(&mut self, lt: &Ty, rhs: &Expression, what: impl FnOnce() -> String) {
        let lt = lt.flat();
        let lt = &*lt;
        self.uac_arity_check(lt, rhs);
        if is_new_call(rhs)
            && let Ty::Class(c) = lt
        {
            self.check_ctor_call(c, rhs);
        }
        if let Some(c) = self.typed_new_class(rhs) {
            self.check_ctor_call(&c, rhs);
        }
        // §8.12: `a = new src` — a shallow copy. The LHS must be a class
        // handle and the source must be a class handle of an assignment-
        // compatible type. Before, the source's type fell out of `ty_of` as
        // Unknown, so unrelated classes (`A a = new b1`) and even a plain int
        // (`int k = 1; a = new k`) were silently accepted, and the runtime
        // shallow-copied whatever heap object sat at integer index `k`.
        if let ExprKind::ShallowCopy { source } = &rhs.kind {
            if matches!(lt, Ty::Class(_)) {
                let rt = self.ty_of(peel_parens(source));
                match &rt {
                    Ty::Unknown => {}
                    Ty::Class(_) => {
                        if let Some(why) = self.incompatible(lt, &rt) {
                            let what = what();
                            self.report(
                                source.span,
                                format!(
                                    "cannot shallow-copy {what} from a {} source: {why}",
                                    rt.describe()
                                ),
                            );
                        }
                    }
                    _ => {
                        self.report(
                            source.span,
                            format!(
                                "a shallow copy source must be a class handle, not {}",
                                rt.describe()
                            ),
                        );
                    }
                }
            }
            return;
        }
        if is_new_call(rhs) {
            // §6.17: events are created by their declarations or aliased;
            // `new()` constructs a class, not a synchronization object.
            if matches!(lt, Ty::Event) {
                self.report(
                    rhs.span,
                    "'new' cannot construct an event (IEEE 1800-2017 §6.17, §8.7)".into(),
                );
                return;
            }
            // §7.5: sized `new[n]` / `new[n](src)` initializes only a variable
            // whose outermost dimension is dynamic `[]`.
            let is_sized_new_with_src = matches!(
                &rhs.kind,
                ExprKind::Call(__c) if matches!(&__c.func.kind, ExprKind::Call(_))
            );
            let is_bare_new = matches!(rhs.kind, ExprKind::Ident(_));
            if let Ty::Unpacked { dims, .. } = lt {
                if !matches!(dims.first(), Some(Dim::Dynamic)) || is_bare_new {
                    let what = what();
                    self.report(
                        rhs.span,
                        format!(
                            "'new' can only initialize a dynamic array, not {what} of type {} \
                             (IEEE 1800-2023 §7.5, §8.7)",
                            lt.describe()
                        ),
                    );
                }
                return;
            }
            if matches!(lt, Ty::Class(_)) {
                if is_sized_new_with_src {
                    let what = what();
                    self.report(
                        rhs.span,
                        format!(
                            "'new[]' cannot construct a class handle {what} \
                             (IEEE 1800-2023 §7.5, §8.7)"
                        ),
                    );
                }
                return;
            }
            if matches!(
                lt,
                Ty::Int { .. }
                    | Ty::Enum { .. }
                    | Ty::Real { .. }
                    | Ty::Str
                    | Ty::Chandle
                    | Ty::Void
                    | Ty::Struct(_)
            ) && (is_bare_new || matches!(rhs.kind, ExprKind::Call(_)))
            {
                let what = what();
                self.report(
                    rhs.span,
                    format!(
                        "'new' can only be assigned to a class handle or dynamic array, not to \
                         {what} of type {} (IEEE 1800-2023 §7.5, §8.7)",
                        lt.describe()
                    ),
                );
            }
            return;
        }
        let rt = match self.typed_new_class(rhs) {
            Some(c) if self.class(&c).is_some() || self.is_class_name(&c) => Ty::Class(c.into()),
            Some(_) => return,
            // §7.6: `(x + 1)` is as scalar as `x + 1` to an unpacked array.
            None if matches!(lt, Ty::Unpacked { .. }) => self.ty_of(peel_parens(rhs)),
            // §11.4.12, §6.19.3: a concatenation is an unsigned integral
            // value, never of an enum type, whatever its operands are.
            None if matches!(lt, Ty::Enum { .. })
                && matches!(
                    peel_parens(rhs).kind,
                    ExprKind::Concatenation(_) | ExprKind::Replication(_)
                ) =>
            {
                Ty::int(None, false, true)
            }
            None => self.ty_of(rhs),
        };
        if let Some(why) = self.incompatible(lt, &rt) {
            let what = what();
            self.report(
                rhs.span,
                format!(
                    "cannot assign {} to {what} of type {}: {why}",
                    rt.describe(),
                    lt.describe()
                ),
            );
        }
    }

    /// §10.10.1/§10.9.1: the mandatory legality checks for an unpacked array
    /// concatenation (UAC) that `ty_of` cannot see because a concatenation
    /// is otherwise an unsigned integral value. The reference simulator
    /// rejects, at elaboration: a UAC whose flat element count does not match
    /// a fixed-size unpacked target's width (whole array, a slice, or a single
    /// row); a UAC assigned to an associative array; an empty `{}` everywhere
    /// but a queue/dynamic target; a replication in a UAC; and an untyped
    /// assignment pattern inside a UAC whose element type is not itself an
    /// unpacked array. A nested concatenation is a single self-determined
    /// element (so `{a3, {4,5,6}}` counts 4 and a `[4]` target is legal while
    /// a `[6]` target is not), and any operand whose extent is not statically
    /// known (dynamic/queue/parameterized) makes the count fail open rather
    /// than reject.
    fn uac_arity_check(&mut self, lt: &Ty, rhs: &Expression) {
        // An unknown type drops its unpacked dimensions too
        // (`with_resolved_dims`), so the target may be a queue.
        if *lt == Ty::Unknown {
            return;
        }
        match &lt {
            Ty::Unpacked { dims, .. } => match dims.first() {
                Some(Dim::Queue) | Some(Dim::Dynamic) => {}
                Some(Dim::Assoc(_)) => {
                    if matches!(peel_parens(rhs).kind, ExprKind::Concatenation(_)) {
                        self.report(
                            rhs.span,
                            "an associative array cannot be assigned an unpacked \
                             concatenation (IEEE 1800-2023 §7.8)"
                                .into(),
                        );
                    }
                }
                Some(Dim::Fixed { len: Some(n), .. }) => {
                    let rhs = peel_parens(rhs);
                    match &rhs.kind {
                        ExprKind::Concatenation(items) => {
                            // A 2-D (or deeper) target takes rows; counting
                            // its flat items is ambiguous, so leave multi-D
                            // alone (the matching row-arities are accepted
                            // only when the pattern is explicit).
                            if dims.len() > 1 {
                                return;
                            }
                            let mut total: Option<u64> = Some(0);
                            for i in items {
                                match self.uac_item_count(i) {
                                    Some(c) => total = total.and_then(|t| t.checked_add(c)),
                                    None => {
                                        total = None;
                                        break;
                                    }
                                }
                            }
                            if let Some(total) = total
                                && total != *n
                            {
                                self.report(
                                    rhs.span,
                                    format!(
                                        "unpacked array concatenation has {total} elements, \
                                         but this target of type {} holds {n} \
                                         (IEEE 1800-2023 §10.10.1)",
                                        lt.describe()
                                    ),
                                );
                            }
                        }
                        ExprKind::Replication(_bx_replication) => {
                            self.report(
                                rhs.span,
                                format!(
                                    "a replication is a packed value and cannot be assigned \
                                     to an unpacked array of type {} (IEEE 1800-2023 §10.10.1)",
                                    lt.describe()
                                ),
                            );
                        }
                        _ => {}
                    }
                }
                Some(Dim::Fixed { len: None, .. }) => {}
                None => {}
            },
            // An empty `{}` is only legal as a queue/dynamic initializer. A
            // scalar, packed vector, struct, enum, real or string target that
            // receives `{}` must be rejected.
            _ => {
                if let ExprKind::Concatenation(items) = &peel_parens(rhs).kind
                    && items.is_empty()
                {
                    self.report(
                        rhs.span,
                        "'{ }' may only be used to initialize a queue or dynamic array, \
                         not a scalar (IEEE 1800-2023 §10.10.1)"
                            .into(),
                    );
                }
            }
        }
        // An untyped assignment pattern that appears inside a UAC element
        // position is illegal unless the element itself is an unpacked array
        // (§10.9.1); the pattern `'{...}` wants an assignment-like context of
        // its own.
        if let ExprKind::Concatenation(items) = &peel_parens(rhs).kind {
            for i in items {
                if !matches!(peel_parens(i).kind, ExprKind::AssignmentPattern(_)) {
                    continue;
                }
                let elem_unpacked = matches!(&lt, Ty::Unpacked { dims, .. } if dims.len() > 1);
                if !elem_unpacked {
                    self.report(
                        i.span,
                        "an untyped assignment pattern cannot appear inside an unpacked array \
                         concatenation unless its element is itself an unpacked array \
                         (IEEE 1800-2023 §10.9.1, §10.10.1)"
                            .into(),
                    );
                }
            }
        }
    }

    /// How many elements of the enclosing UAC a single flat item contributes:
    /// 1 for a scalar/literal, the array's declared length for a whole
    /// fixed-size 1-D unpacked array operand (so `{a2, 3, 4, 5}` with `int
    /// a2[2]` counts 5). None when the item is an unknown-size value (a
    /// dynamic/queue/parameterized operand), which the caller takes as a
    /// signal to fail open rather than reject.
    fn uac_item_count(&mut self, e: &Expression) -> Option<u64> {
        let e = peel_parens(e);
        match &e.kind {
            ExprKind::Concatenation(_) | ExprKind::AssignmentPattern(_) => return Some(1),
            // A typed unpacked-array pattern `AI3_t'{...}` contributes the
            // array's declared length, like an array operand (§10.10.1).
            ExprKind::TypedPattern { ty, .. } => {
                return match &*self.resolve(ty).flat() {
                    Ty::Unpacked { dims, .. } => match dims.first() {
                        Some(Dim::Fixed { len: Some(len), .. }) => Some(*len),
                        _ => None,
                    },
                    _ => None,
                };
            }
            ExprKind::Replication(bx_replication1) => {let count = &bx_replication1.count;
                return match self.eval_const(count) {
                    Some(CVal::Int(v)) if v > 0 => Some(v as u64),
                    _ => None,
                };
            }
            // A conditional contributes whichever branch the target takes.
            ExprKind::Conditional { then_expr, else_expr, .. } => {
                let a = self.uac_item_count(then_expr);
                let b = self.uac_item_count(else_expr);
                return match (a, b) {
                    (Some(x), Some(y)) if x == y => Some(x),
                    _ => None,
                };
            }
            _ => {}
        }
        match &*self.ty_of(e).flat() {
            Ty::Unpacked { dims, .. } => match dims.first() {
                Some(Dim::Fixed { len: Some(len), .. }) => Some(*len),
                _ => None,
            },
            // A call whose result type the lint cannot determine (a call to
            // a function of an outer scope, unresolved in class scope) has an
            // unknown extent: fail open instead of counting it as a
            // one-element scalar (§10.10.1).
            Ty::Unknown if matches!(e.kind, ExprKind::Call { .. }) => None,
            _ => Some(1),
        }
    }

    /// Why a value of type `rt` cannot be assigned to type `lt` (None when it
    /// can, or when that is not certain).
    fn incompatible(&self, lt: &Ty, rt: &Ty) -> Option<String> {
        let (lt, rt) = (lt.flat(), rt.flat());
        let (lt, rt) = (&*lt, &*rt);
        if matches!(lt, Ty::Handle) || matches!(rt, Ty::Handle) {
            return None;
        }
        if lt.is_packed_value() && matches!(rt, Ty::Unpacked { .. }) {
            return Some(
                "a packed variable cannot be assigned an unpacked array (IEEE 1800-2023 §7.6)"
                    .into(),
            );
        }
        match lt {
            Ty::Enum { key, .. } => match rt {
                Ty::Enum { key: k2, .. } if k2 != key => Some(
                    "an enum takes only its own members, values of its own type, or an explicit \
                     cast (IEEE 1800-2017 §6.19.3)"
                        .into(),
                ),
                Ty::Int { .. } | Ty::Real { .. } | Ty::Struct(_) => Some(
                    "an enum takes only its own members, values of its own type, or an explicit \
                     cast (IEEE 1800-2017 §6.19.3)"
                        .into(),
                ),
                _ => None,
            },
            Ty::Class(a) => match rt {
                Ty::Class(b) => {
                    if a == b {
                        // Identical base and specialization tag (or both bare).
                        None
                    } else if same_class_base(a, b, self.env.class_names) {
                        // Same base class, different effective specialization.
                        // §8.25: a bare `C` handle is the DEFAULT specialization
                        // (`C#(1)` when `C #(int W = 1)`), so a bare `C` and a
                        // `C#(2)` handle have DIFFERENT types. Assigning between
                        // them needs $cast. An unrenderable default (complex type
                        // or a required parameter) fails open (accepts).
                        if self.same_spec_of(a, b) != Some(false) {
                            return None;
                        }
                        if self.strictly_derives(b, a) == Some(true) {
                            return None;
                        }
                        // §8.25, §8.15: two levels of one generic class are
                        // related by inheritance when the class extends its
                        // own type parameter (`class G #(type T = P) extends
                        // T`), so `G#(G#(P))` is a plain subclass of `G#(P)`
                        // and the assignment is a legal upcast. Only a walk
                        // that proves no hop matches may report.
                        if self.spec_assignable(b, a) != Some(false) {
                            return None;
                        }
                        let sig = |n: &str| {
                            class_tag_sig(n)
                                .map(str::to_string)
                                .or_else(|| self.default_class_sig(class_base(n)))
                                .map_or_else(String::new, |s| readable_sig(&s))
                        };
                        let (ba, x, y) = (class_base(a), sig(a), sig(b));
                        Some(format!(
                            "class {ba}#({x}) cannot be assigned from class \
                             {ba}#({y}); distinct specializations of a parameterized \
                             class need $cast (IEEE 1800-2017 §8.15)"
                        ))
                    } else if self.derives(b, a) == Some(false) {
                        Some(format!(
                            "class {} is not {} or a class derived from it; a base-class handle \
                             needs $cast (IEEE 1800-2017 §8.15)",
                            class_base(b),
                            class_base(a)
                        ))
                    } else {
                        None
                    }
                }
                Ty::Int { .. }
                | Ty::Real { .. }
                | Ty::Str
                | Ty::Chandle
                | Ty::Event
                | Ty::Enum { .. }
                | Ty::Struct(_)
                | Ty::Unpacked { .. } => Some(format!(
                    "illegal assignment: cannot assign {} to class {} (only a class handle or null is allowed, IEEE 1800-2023 §6.18, §8.4)",
                    rt.describe(),
                    class_base(a)
                )),
                _ => None,
            },
            Ty::Chandle => match rt {
                Ty::Int { .. }
                | Ty::Real { .. }
                | Ty::Str
                | Ty::Class(_)
                | Ty::Event
                | Ty::Enum { .. }
                | Ty::Struct(_)
                | Ty::Unpacked { .. } => Some(format!(
                    "illegal assignment: cannot assign {} to chandle (IEEE 1800-2023 §8.4)",
                    rt.describe()
                )),
                _ => None,
            },
            Ty::Unpacked { dims: ld, elem: le } => match rt {
                t if t.is_packed_value() || matches!(t, Ty::Real { .. } | Ty::Str) => Some(
                    "an unpacked array takes only an unpacked array (IEEE 1800-2017 §7.6)".into(),
                ),
                Ty::Unpacked { dims: rd, elem: re } => {
                    if ld.len() != rd.len() {
                        return Some(format!(
                            "the arrays have {} and {} unpacked dimensions (IEEE 1800-2017 §7.6)",
                            ld.len(),
                            rd.len()
                        ));
                    }
                    for (idx, (a, b)) in ld.iter().zip(rd.iter()).enumerate() {
                        match (a, b) {
                            (Dim::Assoc(ka), Dim::Assoc(kb)) => {
                                if let (Some(x), Some(y)) = (ka, kb)
                                    && x != y
                                {
                                    return Some(
                                        "associative arrays have incompatible key types \
                                         (IEEE 1800-2023 §7.8)"
                                            .into(),
                                    );
                                }
                            }
                            (Dim::Assoc(_), _) | (_, Dim::Assoc(_)) => {
                                return Some(
                                    "an associative array is incompatible with a non-associative \
                                     array (IEEE 1800-2023 §7.8)"
                                        .into(),
                                );
                            }
                            (Dim::Fixed { len: Some(x), .. }, Dim::Fixed { len: Some(y), .. })
                                if x != y =>
                            {
                                return Some(format!(
                                    "the arrays have {x} and {y} elements (IEEE 1800-2017 §7.6)"
                                ));
                            }
                            (Dim::Fixed { .. }, Dim::Dynamic | Dim::Queue)
                            | (Dim::Dynamic | Dim::Queue, Dim::Fixed { .. })
                                if idx >= 1 =>
                            {
                                return Some(
                                    "inner (faster-varying) dimensions must match in fixed/dynamic \
                                     kind (IEEE 1800-2023 §7.6)"
                                        .into(),
                                );
                            }
                            _ => {}
                        }
                    }
                    // An enum array takes no plain integral array (§6.19.3);
                    // an enum array into an integral one is accepted, as by
                    // the reference simulator.
                    let enum_from_int =
                        matches!(**le, Ty::Enum { .. }) && matches!(**re, Ty::Int { .. });
                    if enum_from_int || self.equivalent(le, re) == Some(false) {
                        return Some(format!(
                            "element types {} and {} are not equivalent (IEEE 1800-2017 \
                             §6.22.2, §7.6)",
                            le.describe(),
                            re.describe()
                        ));
                    }
                    None
                }
                _ => None,
            },
            Ty::Struct(ls) if !ls.packed => match rt {
                Ty::Struct(rs) if !rs.packed && ls.key != rs.key => Some(
                    "unpacked struct types are nominally distinct and not assignment-compatible \
                     (IEEE 1800-2023 §6.22.1, §7.2.2)"
                        .into(),
                ),
                t if t.is_packed_value()
                    || matches!(
                        t,
                        Ty::Real { .. }
                            | Ty::Str
                            | Ty::Class(_)
                            | Ty::Null
                            | Ty::Event
                            | Ty::Chandle
                            | Ty::Unpacked { .. }
                    ) =>
                {
                    Some(
                        "an unpacked struct cannot be assigned a non-struct value \
                         (IEEE 1800-2023 §7.2.2)"
                            .into(),
                    )
                }
                _ => None,
            },
            // IEEE 1800-2017 §6.16: a string is not an integral or real value
            // and cannot be assigned to one without a cast (e.g. a `return
            // string_var;` from a function returning int).
            Ty::Int { .. } | Ty::Real { .. } if matches!(rt, Ty::Str) => Some(
                "a string cannot be assigned to an integral or real variable without a cast \
                 (IEEE 1800-2017 §6.16)"
                    .into(),
            ),
            _ => None,
        }
    }

    fn check_assign(&mut self, lv: &Expression, rv: &Expression) {
        self.check_index_write(lv);
        // Select expressions on the left can have side effects, e.g. a[i++].
        self.check_index_side_effects(lv);
        self.check_const_selects(lv);
        self.check_struct_members(lv);
        self.check_tagged_union_member_write(lv);
        self.check_target_is_variable(lv);
        // `{r1, r2} = v` with a real `r1` is a concatenation too.
        self.check_operands(lv);
        let lt = self.ty_of(lv);
        if lt == Ty::Unknown {
            return;
        }
        self.check_value(&lt, rv, || format!("'{}'", expr_name(lv)));
    }

    /// IEEE 1800-2023 §12.6 static legality of a `matches` pattern against a
    /// subject of static type `st`. Reports a tagged-union pattern whose tag is
    /// not a member of `st` (or that is used against a non-tagged-union
    /// subject), a constant-expression pattern of real type (§12.6 requires
    /// constant patterns to be of an integral type), and an identifier bound in
    /// two positions of one pattern (§12.6.1).
    fn check_pattern_against(&mut self, subject: &Expression, pat: &Pattern, span: Span) {
        // §12.6.1: within one pattern an identifier may not be bound twice.
        let mut binds: Vec<String> = Vec::new();
        self.collect_pattern_binds(pat, &mut binds);
        let mut seen: HashMap<&str, ()> = HashMap::default();
        for b in &binds {
            if seen.insert(b.as_str(), ()).is_some() {
                self.report(
                    span,
                    format!(
                        "pattern identifier '{b}' is bound in more than one position of a \
                         single pattern (IEEE 1800-2023 §12.6.1)"
                    ),
                );
                break;
            }
        }
        let subject_ty = self.ty_of(subject);
        let st = subject_ty.flat();
        // §12.6.2: a bare identifier subject that a preceding `&&&` clause
        // bound as a pattern variable is that bound value, not the outer symbol
        // of the same name — its static type is the bound pattern's, which this
        // pass cannot resolve, so the tag/subject agreement is left lenient.
        let cond_shadowed = match &peel_parens(subject).kind {
            ExprKind::Ident(h) if h.root.is_none() && h.path.len() == 1 => {
                self.cond_binds.contains(&h.path[0].name.name)
            }
            _ => false,
        };
        self.check_pattern_arm(&st, pat, span, cond_shadowed);
    }

    fn collect_pattern_binds(&self, pat: &Pattern, out: &mut Vec<String>) {
        match pat {
            Pattern::Binding(id) => out.push(id.name.clone()),
            Pattern::Tagged { inner: Some(ip), .. } => self.collect_pattern_binds(ip, out),
            Pattern::Struct(members) => {
                for (_, sub) in members {
                    self.collect_pattern_binds(sub, out);
                }
            }
            _ => {}
        }
    }

    /// Walk a clause (or nested `&&&` chain) of a cond_predicate, returning the
    /// set of pattern identifiers it binds as visible to subsequent clauses.
    fn walk_cond_clause(&mut self, e: &Expression) -> HashSet<String> {
        match &e.kind {
            ExprKind::Binary { op: BinaryOp::CondAnd, left, right } => {
                let lb = self.walk_cond_clause(left);
                let saved = self.cond_binds.clone();
                self.cond_binds.extend(lb.iter().cloned());
                self.walk_value(right, true);
                let rb = self.binds_in(right);
                self.cond_binds = saved;
                lb.union(&rb).cloned().collect()
            }
            _ => {
                self.walk_value(e, true);
                self.binds_in(e)
            }
        }
    }

    /// The set of pattern identifiers bound by any `matches` clause inside
    /// `e` (the cond_predicate operands themselves are `e matches p`).
    fn binds_in(&self, e: &Expression) -> HashSet<String> {
        let mut out = HashSet::default();
        visit_expr(e, &mut |x| {
            if let ExprKind::Matches { pattern, .. } = &x.kind {
                let mut vb = Vec::new();
                self.collect_pattern_binds(pattern, &mut vb);
                for b in vb {
                    out.insert(b);
                }
            }
        });
        out
    }

    /// §12.7.3: the loop scope can hide the unqualified head of the
    /// array expression. In `obj.items[items]` the member is qualified,
    /// whether parsed as a dotted Ident or a separate MemberAccess.
    fn foreach_array_root(e: &Expression) -> Option<&str> {
        let mut cur = peel_parens(e);
        loop {
            match &cur.kind {
                ExprKind::Index { expr, .. } => cur = peel_parens(expr),
                ExprKind::RangeSelect(sel) => cur = peel_parens(&sel.expr),
                ExprKind::MemberAccess(member) if !member.scoped => {
                    cur = peel_parens(&member.expr);
                }
                ExprKind::Ident(h) if h.root.is_none() && !h.path.iter().any(|s| s.scoped) => {
                    return h.path.first().map(|s| s.name.name.as_str());
                }
                _ => return None,
            }
        }
    }

    fn record_array_rank(&mut self, name: &str, dt: &DataType, unpacked: usize) {
        let packed = match dt {
            DataType::IntegerVector { dimensions, .. } => dimensions.len(),
            DataType::IntegerAtom { .. } => 1,
            _ => return,
        };
        self.top().array_rank.insert(name.to_owned(), unpacked + packed);
    }

    // For expression forms the type pass otherwise skips, inspect nested
    // assignments and increments without treating every identifier as a write.
    fn check_index_side_effects(&mut self, expr: &Expression) {
        if !self.in_foreach {
            return;
        }
        visit_expr(expr, &mut |e| match &e.kind {
            ExprKind::AssignExpr { lvalue, .. } => self.check_index_write(lvalue),
            ExprKind::Unary {
                op: UnaryOp::PreIncr | UnaryOp::PostIncr | UnaryOp::PreDecr | UnaryOp::PostDecr,
                operand,
            } => self.check_index_write(operand),
            _ => {}
        });
    }

    /// §12.7.3 makes the index binding read-only. A nearer declaration
    /// shadows it, and a member reached through a handle is separate storage.
    fn check_index_write(&mut self, lv: &Expression) {
        if !self.in_foreach {
            return;
        }
        match &peel_parens(lv).kind {
            ExprKind::Index { expr, .. } => self.check_index_write(expr),
            ExprKind::RangeSelect(sel) => self.check_index_write(&sel.expr),
            ExprKind::StreamOp(stream) => {
                for part in &stream.exprs {
                    self.check_index_write(part);
                }
            }
            ExprKind::Concatenation(parts) => {
                for part in parts {
                    self.check_index_write(part);
                }
            }
            ExprKind::Ident(h) if h.root.is_none() && h.path.len() == 1 => {
                let name = &h.path[0].name.name;
                if self.var_binding(name).is_some_and(|(s, _)| s.foreach_indices.contains(name)) {
                    self.report(
                        lv.span,
                        "the foreach loop index is read-only and cannot be assigned in the \
                         body (IEEE 1800-2023 §12.7.3)".into(),
                    );
                }
            }
            _ => {}
        }
    }

    fn check_pattern_arm(&mut self, st: &Ty, pat: &Pattern, span: Span, cond_shadowed: bool) {
        match pat {
            Pattern::Wildcard | Pattern::Binding(_) => {}
            Pattern::Expr(e) => {
                // §12.6: a constant expression used as a pattern shall be of
                // an integral type.
                if matches!(self.ty_of(e), Ty::Real { .. }) {
                    self.report(
                        span,
                        "a constant expression pattern shall be of an integral type \
                         (IEEE 1800-2023 §12.6)"
                            .into(),
                    );
                }
            }
            Pattern::Tagged { tag, inner } => {
                let member_ty = if let Ty::Struct(s) = st
                    && s.tagged
                {
                    s.members
                        .iter()
                        .find(|(n, _)| *n == tag.name)
                        .map(|(_, t)| t.clone())
                } else {
                    None
                };
                match member_ty {
                    Some(mt) => {
                        if let Some(ip) = inner {
                            self.check_pattern_arm(&mt, ip, span, false);
                        }
                    }
                    None => {
                        // Only object when the subject type is statically known
                        // to be a tagged union that lacks the member, or is a
                        // known non-tagged union. An unresolvable type (e.g. a
                        // nested typedef) is left to the runtime — lenient. A
                        // subject shadowed as a pattern variable by an earlier
                        // `&&&` clause (§12.6.2) also has an unknowable static
                        // type here (the bound pattern's), so it is lenient too.
                        if !(matches!(st, Ty::Unknown)) && !cond_shadowed {
                            let subject = match st {
                                Ty::Struct(_) => format!(
                                    "type {} (member '{}' absent)",
                                    st.describe(),
                                    tag.name
                                ),
                                _ => format!("non-tagged-union {}", st.describe()),
                            };
                            self.report(
                                span,
                                format!(
                                    "cannot match 'tagged {}' against {subject}: the pattern \
                                     and subject types do not agree (IEEE 1800-2023 §12.6)",
                                    tag.name
                                ),
                            );
                        }
                    }
                }
            }
            Pattern::Struct(members) => {
                // Resolve each listed member's type when the subject is a
                // struct we can name; otherwise skip (lenient) so positive
                // cases never report.
                if let Ty::Struct(s) = st {
                    for (name, sub) in members {
                        let mt = name
                            .as_ref()
                            .and_then(|id| s.members.iter().find(|(n, _)| *n == id.name))
                            .map(|(_, t)| t.clone())
                            .unwrap_or_else(|| st.clone());
                        self.check_pattern_arm(&mt, sub, span, false);
                    }
                }
            }
        }
    }

    /// §13.5: argument binding — too many or unbound arguments, and an input
    /// argument is an assignment to its formal.
    /// §13.5: argument binding — an argument past the last formal, or a
    /// formal left without an actual and without a default, is an error; an
    /// input argument is an assignment to its formal.
    fn check_call(&mut self, name: &str, sig: &Sig, args: &[Expression], span: Span) {
        let mut bound = vec![false; sig.ports.len()];
        let mut pos = 0usize;
        for a in args {
            let (i, e) = match &a.kind {
                ExprKind::NamedArg(bx_named_arg6) => {let (an, expr) = (&bx_named_arg6.name, &bx_named_arg6.expr);
                    match sig.ports.iter().position(|p| p.name == an.name) {
                        Some(i) => (i, expr.as_deref()),
                        None => return,
                    }
                }
                _ => {
                    pos += 1;
                    (pos - 1, Some(a))
                }
            };
            let Some(p) = sig.ports.get(i) else {
                self.report(
                    span,
                    format!(
                        "too many arguments to '{name}': it has {} formal argument(s) \
                         (IEEE 1800-2017 §13.5)",
                        sig.ports.len()
                    ),
                );
                return;
            };
            let Some(e) = e.filter(|e| !matches!(e.kind, ExprKind::Empty)) else {
                continue;
            };
            bound[i] = true;
            match p.dir {
                PortDirection::Input => {
                    let t = p.ty.clone();
                    self.check_value(&t, e, || format!("argument '{}' of '{name}'", p.name));
                }
                PortDirection::Output | PortDirection::Inout => {
                    self.check_index_write(e);
                    let actual_ty = self.ty_of(peel_parens(e));
                    let p_ty = p.ty.clone();
                    let need_check = matches!(
                        p_ty,
                        Ty::Unpacked { .. } | Ty::Class(_) | Ty::Struct(_) | Ty::Enum { .. }
                    ) || matches!(
                        actual_ty,
                        Ty::Unpacked { .. } | Ty::Class(_) | Ty::Struct(_) | Ty::Enum { .. }
                    );
                    if need_check && actual_ty != Ty::Unknown {
                        if let Some(why) = self.incompatible(&actual_ty, &p_ty) {
                            self.report(
                                e.span,
                                format!(
                                    "incompatible argument '{}' for {} formal '{}' of '{name}': {why}",
                                    actual_ty.describe(),
                                    if p.dir == PortDirection::Output {
                                        "output"
                                    } else {
                                        "inout"
                                    },
                                    p.name
                                ),
                            );
                        } else if p.dir == PortDirection::Inout
                            && let Some(why) = self.incompatible(&p_ty, &actual_ty)
                        {
                            self.report(
                                e.span,
                                format!(
                                    "incompatible argument '{}' for inout formal '{}' of '{name}': {why}",
                                    actual_ty.describe(),
                                    p.name
                                ),
                            );
                        }
                    }
                }
                PortDirection::Ref => {
                    let actual_ty = self.ty_of(peel_parens(e));
                    let p_ty = p.ty.clone();
                    if actual_ty != Ty::Unknown
                        && p_ty != Ty::Unknown
                        && self.not_ref_equivalent(&p_ty, &actual_ty)
                    {
                        self.report(
                            e.span,
                            format!(
                                "ref formal '{}' of '{name}' (type {}) is not equivalent to \
                                 actual argument (type {}) (IEEE 1800-2023 §13.5.2)",
                                p.name,
                                p_ty.describe(),
                                actual_ty.describe()
                            ),
                        );
                    }
                }
            }
        }
        if let Some(p) = sig
            .ports
            .iter()
            .zip(&bound)
            .find_map(|(p, b)| (!b && !p.has_default).then_some(p))
        {
            self.report(
                span,
                format!(
                    "no actual argument for formal '{}' of '{name}', which has no default \
                     (IEEE 1800-2017 §13.5)",
                    p.name
                ),
            );
        }
    }

    /// §8.7, §13.5: the actuals of `new`, `new(...)` or `C::new(...)` bound to
    /// the formals of class `c`'s own constructor. Constructors are not
    /// inherited: a class that declares none has the implicit `new()` with no
    /// formals, unless it extends a class, where `extends B(default)` (§8.17)
    /// would give it the base's.
    fn check_ctor_call(&mut self, c: &str, rhs: &Expression) {
        let Some(ci) = self.chain(c).and_then(|ch| ch.first().cloned()) else {
            return;
        };
        if ci.interface {
            return;
        }
        let sig = match ci.methods.get("new") {
            Some(s) => s.clone(),
            None if ci.base.is_none() => Rc::new(Sig {
                ret: Ty::Void,
                ports: Vec::new(),
                is_task: false,
            }),
            None => return,
        };
        let args: &[Expression] = match &rhs.kind {
            ExprKind::Call(bx_call1) => { let args = &bx_call1.args; args },
            _ => &[],
        };
        self.check_call(&format!("{c}::new"), &sig, args, rhs.span);
    }

    fn walk_expr(&mut self, e: &Expression) {
        self.check_const_selects(e);
        self.check_struct_members(e);
        self.check_operands(e);
        self.walk_value(e, true);
    }

    /// `walk_expr` for the value `e` assigned to a target of type `lt`.
    /// §10.10: a concatenation assigned to an unpacked array is an unpacked
    /// array concatenation, whose items may be real; §11.4.12 rules out real
    /// operands of a packed concatenation only.
    fn walk_rhs(&mut self, lt: &Ty, e: &Expression) {
        let cat = peel_parens(e);
        let unpacked = (matches!(lt, Ty::Unpacked { .. })
            && matches!(cat.kind, ExprKind::Concatenation(_)))
        .then_some(cat.span);
        let saved = std::mem::replace(&mut self.unpacked_concat, unpacked);
        self.walk_expr(e);
        self.unpacked_concat = saved;
    }

    /// Walk `e`; `value` is false for a call made as a statement.
    fn walk_value(&mut self, e: &Expression, value: bool) {
        let self_ptr = std::ptr::from_ref(e) as usize;
        match &e.kind {
            ExprKind::Call(bx_call2) => {let (func, args) = (&bx_call2.func, &bx_call2.args);
                self.check_builtin_call(func, e.span);
                if self.with_head != Some(self_ptr) {
                    self.check_array_manip_call(e, value, None, e.span);
                }
                for a in args {
                    self.walk_value(a, true);
                }
                let saved_cf = self
                    .call_func
                    .replace(std::ptr::from_ref(peel_parens(func)) as usize);
                match &func.kind {
                    ExprKind::Ident(h)
                        if h.root.is_none()
                            && h.path.len() == 1
                            && h.path[0].selects.is_empty() =>
                    {
                        let n = &h.path[0].name.name;
                        if n != "new"
                            && let Some(sig) = self.lookup_sub(n)
                        {
                            self.check_call(n, &sig, args, e.span);
                            self.check_call_kind(n, &sig, value, e.span);
                        }
                    }
                    ExprKind::MemberAccess(bx_member_access8) if self.package_of(&bx_member_access8.expr).is_some() => {let (expr, member) = (&bx_member_access8.expr, &bx_member_access8.member);
                        let pkg = self.package_of(expr).unwrap_or_default();
                        let n = format!("{pkg}::{}", member.name);
                        if !self.check_package_member(pkg, &member.name, member.span) {
                            self.call_func = saved_cf;
                            return;
                        }
                        self.read_packages.set(true);
                        let scope = self.env.packages.get(pkg);
                        match scope.and_then(|p| p.subs.get(&member.name)) {
                            Some(Some(sig)) => {
                                let sig = sig.clone();
                                self.check_call(&n, &sig, args, e.span);
                                self.check_call_kind(&n, &sig, value, e.span);
                            }
                            Some(None) => {}
                            None if scope.is_some_and(|p| p.vars.contains_key(&member.name)) => {
                                self.report(
                                    member.span,
                                    format!(
                                        "'{n}' is not a function or task (IEEE 1800-2017 §13.4)"
                                    ),
                                );
                            }
                            None => {}
                        }
                    }
                    ExprKind::Ident(h)
                        if h.root.is_none()
                            && h.path.len() >= 2
                            && h.path[..h.path.len() - 1]
                                .iter()
                                .all(|s| s.selects.is_empty()) =>
                    {
                        let mname = &h.path[h.path.len() - 1].name.name;
                        if (mname == "rand_mode" || mname == "constraint_mode")
                            && let Some(Ty::Class(c)) = self.lookup_var(&h.path[0].name.name)
                            && h.path.len() == 2
                            && self.class(&c).is_some_and(|ci| ci.interface)
                        {
                            self.report(
                                e.span,
                                format!(
                                    "cannot call '{mname}()' through an interface class handle \
                                     (IEEE 1800-2023 §8.26.9)"
                                ),
                            );
                        }
                    }
                    ExprKind::MemberAccess(bx_member_access9) => {let (expr, member) = (&bx_member_access9.expr, &bx_member_access9.member);
                        self.walk_value(expr, true);
                        if let Ty::Class(c) = self.ty_of(expr) {
                            if (member.name == "rand_mode" || member.name == "constraint_mode")
                                && self.class(&c).is_some_and(|ci| ci.interface)
                            {
                                self.report(
                                    e.span,
                                    format!(
                                        "cannot call '{}()' through an interface class handle \
                                         (IEEE 1800-2023 §8.26.9)",
                                        member.name
                                    ),
                                );
                            } else if let Some(sig) = self.class_method(&c, &member.name) {
                                self.check_call(&member.name, &sig, args, e.span);
                            } else if class_base(&c) == "weak_reference"
                                && let Some(sig) = Self::weak_reference_builtin_sig(&member.name)
                            {
                                // §8.30.4/§8.30.5: `clear()` (void, no args),
                                // `get()` (no args) and `get_id(obj)` (one arg)
                                // are builtins with a FIXED signature.
                                // `clear(1)` and `int x = wr.clear()` are illegal.
                                self.check_call(&member.name, &sig, args, e.span);
                                self.check_call_kind(&member.name, &sig, value, e.span);
                            }
                        }
                    }
                    _ => {}
                }
                self.call_func = saved_cf;
            }
            ExprKind::AssignExpr { lvalue, rvalue } => {
                self.walk_value(rvalue, true);
                self.check_assign(lvalue, rvalue);
            }
            ExprKind::Unary { op, operand } => {
                let increment = matches!(
                    op,
                    UnaryOp::PreIncr | UnaryOp::PostIncr | UnaryOp::PreDecr | UnaryOp::PostDecr
                );
                if increment {
                    self.check_index_write(operand);
                }
                // §6.19.4: an enum variable shall not have `++`/`--` applied
                // without first casting or operating in an integral type.
                if increment && let Ty::Enum { name, .. } = self.ty_of(operand)
                {
                    self.report(
                        operand.span,
                        format!(
                            "increment/decrement operator cannot be applied to enum variable of type '{name}' (IEEE 1800-2023 §6.19.4)"
                        ),
                    );
                }
                if increment && matches!(self.ty_of(operand), Ty::Chandle) {
                    self.report(
                        operand.span,
                        "increment/decrement operator cannot be applied to chandle variable \
                         (IEEE 1800-2023 §8.4)"
                            .into(),
                    );
                }
                self.walk_value(operand, true);
            }
            ExprKind::Binary { op: BinaryOp::CondAnd, left, right } => {
                // §12.6.2: sequential-conjunction `&&&`: each clause may bind
                // pattern variables visible to the clauses after it. Walk the
                // chain left-to-right, threading those bindings so a later
                // `e matches p` with an identifier subject named by a bound
                // variable types it as the bound pattern (lenient) rather than
                // as the outer symbol.
                let saved = self.cond_binds.clone();
                let left_binds = self.walk_cond_clause(left);
                let merged: HashSet<String> = saved.union(&left_binds).cloned().collect();
                self.cond_binds = merged;
                self.walk_value(right, true);
                self.cond_binds = saved;
            }
            ExprKind::Binary { left, right, .. } => {
                self.walk_value(left, true);
                self.walk_value(right, true);
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                self.walk_value(condition, true);
                self.walk_value(then_expr, true);
                self.walk_value(else_expr, true);
            }
            ExprKind::Concatenation(xs) => xs.iter().for_each(|x| self.walk_value(x, true)),
            // `void'(f())` is still a call made as a statement.
            ExprKind::Paren(x) => self.walk_value(x, value),
            ExprKind::Index { expr, index } => {
                self.walk_value(expr, true);
                self.walk_value(index, true);
            }
            ExprKind::MemberAccess(bx_member_access10) => {let (expr, member) = (&bx_member_access10.expr, &bx_member_access10.member);
                self.check_parenthesized_field(e);
                if self.with_head != Some(self_ptr) && self.call_func != Some(self_ptr) {
                    self.check_array_manip_call(e, value, None, e.span);
                }
                match self.package_of(expr) {
                    Some(pkg) => {
                        self.check_package_member(pkg, &member.name, member.span);
                    }
                    None => self.walk_value(expr, true),
                }
            }
            ExprKind::Ident(h) => {
                if h.path.iter().any(|segment| !segment.selects.is_empty()) {
                    self.check_index_side_effects(e);
                }
                if self.with_head != Some(self_ptr) && self.call_func != Some(self_ptr) {
                    self.check_array_manip_call(e, value, None, e.span);
                }
            }
            ExprKind::WithClause { expr, filter } => {
                self.check_array_manip_call(expr, value, Some(filter), e.span);
                let head_ptr = std::ptr::from_ref(peel_parens(expr)) as usize;
                let saved_wh = self.with_head.replace(head_ptr);
                self.walk_value(expr, value);
                self.with_head = saved_wh;
                self.walk_value(filter, true);
                self.check_wildcard_with_clause(expr, filter, e.span);
            }
            ExprKind::Matches { expr, pattern } => {
                self.walk_value(expr, true);
                self.check_pattern_against(expr, pattern, e.span);
            }
            ExprKind::SystemCall(bx_system_call1) => { let args = &bx_system_call1.args; args.iter().for_each(|x| self.walk_value(x, true)) },
            _ => self.check_index_side_effects(e),
        }
    }

    fn builtin_call_receiver<'b>(&self, e: &'b Expression) -> Option<(Ty, &'b str)> {
        let e = peel_parens(e);
        let call = match &e.kind {
            ExprKind::WithClause { expr, .. } => expr.as_ref(),
            _ => e,
        };
        let target = match &call.kind {
            ExprKind::Call(bx_call3) => { let func = &bx_call3.func; func.as_ref() },
            other => match other {
                ExprKind::MemberAccess(_bx_member_access11) => call,
            ExprKind::Ident(_) => call,
                _ => return None,
            },
        };
        match &target.kind {
            ExprKind::MemberAccess(bx_member_access12) => { let (expr, member) = (&bx_member_access12.expr, &bx_member_access12.member); Some((self.ty_of(expr), member.name.as_str())) },
            ExprKind::Ident(h) if h.path.len() >= 2 => {
                let mut base = h.clone();
                let method = &h.path.last()?.name.name;
                base.path.pop();
                Some((
                    self.ty_of(&Expression::new(ExprKind::Ident(Box::new(*base)), target.span)),
                    method.as_str(),
                ))
            }
            _ => None,
        }
    }

    fn is_wildcard_assoc_ty(ty: &Ty) -> bool {
        matches!(
            ty,
            Ty::Unpacked { dims, .. }
                if matches!(dims.first(), Some(Dim::Assoc(Some(AssocKey::Wildcard))))
        )
    }

    fn check_wildcard_with_clause(&mut self, expr: &Expression, filter: &Expression, span: Span) {
        let Some((receiver, method)) = self.builtin_call_receiver(expr) else {
            return;
        };
        if !Self::is_wildcard_assoc_ty(&receiver) {
            return;
        }
        if matches!(
            method,
            "find_index" | "find_first_index" | "find_last_index" | "unique_index"
        ) && self.seen.insert(span.start as usize)
        {
            self.report(
                span,
                format!(
                    "method '{method}' cannot be used on a wildcard `[*]` associative array \
                     (IEEE 1800-2023 §7.8.1)"
                ),
            );
            return;
        }
        let iter_name: &str = match &peel_parens(expr).kind {
            ExprKind::Call(bx_call4) if bx_call4.args.len() == 1 => { let args = &bx_call4.args; match &args[0].kind {
                ExprKind::Ident(h) if h.root.is_none() && h.path.len() == 1 => {
                    h.path[0].name.name.as_str()
                }
                _ => "item",
            } },
            _ => "item",
        };
        let mut uses_index = false;
        visit_expr(filter, &mut |x| {
            if uses_index {
                return;
            }
            match &x.kind {
                ExprKind::MemberAccess(bx_member_access13)
                    if bx_member_access13.member.name == "index"
                        && matches!(&bx_member_access13.expr.kind, ExprKind::Ident(h)
                            if h.root.is_none() && h.path.len() == 1 && h.path[0].name.name == iter_name) =>
                {let (_base, _member) = (&bx_member_access13.expr, &bx_member_access13.member);
                    uses_index = true;
                }
                ExprKind::Ident(h)
                    if h.root.is_none()
                        && h.path.len() >= 2
                        && h.path[0].name.name == iter_name
                        && h.path[1].name.name == "index" =>
                {
                    uses_index = true;
                }
                _ => {}
            }
        });
        if uses_index && self.seen.insert(filter.span.start as usize) {
            self.report(
                filter.span,
                format!(
                    "wildcard `[*]` associative array iterator '{iter_name}.index' is not allowed \
                     (IEEE 1800-2023 §7.8.1)"
                ),
            );
        }
    }

    /// §15.5.3/§7.10.2/§7.12: known built-in receiver types have a closed
    /// set of methods. Class methods with the same spellings remain legal.
    fn check_builtin_call(&mut self, func: &Expression, span: Span) {
        let Some((receiver, method)) = self.builtin_call_receiver(func) else {
            return;
        };
        if Self::is_wildcard_assoc_ty(&receiver)
            && matches!(
                method,
                "first"
                    | "last"
                    | "next"
                    | "prev"
                    | "find_index"
                    | "find_first_index"
                    | "find_last_index"
                    | "unique_index"
            )
            && self.seen.insert(span.start as usize)
        {
            self.report(
                span,
                format!(
                    "method '{method}' cannot be used on a wildcard `[*]` associative array \
                     (IEEE 1800-2023 §7.8.1)"
                ),
            );
            return;
        }
        let invalid = match &receiver {
            Ty::Event => method != "triggered",
            Ty::Unpacked { dims, .. } if dims.first() == Some(&Dim::Queue) => !matches!(
                method,
                "size"
                    | "insert"
                    | "delete"
                    | "pop_front"
                    | "pop_back"
                    | "push_front"
                    | "push_back"
                    | "find"
                    | "find_index"
                    | "find_first"
                    | "find_first_index"
                    | "find_last"
                    | "find_last_index"
                    | "min"
                    | "max"
                    | "unique"
                    | "unique_index"
                    | "reverse"
                    | "sort"
                    | "rsort"
                    | "shuffle"
                    | "sum"
                    | "product"
                    | "and"
                    | "or"
                    | "xor"
                    | "map"
            ),
            _ => false,
        };
        if invalid && self.seen.insert(span.start as usize) {
            self.report(span, format!("method '{method}' is not defined for {} (IEEE 1800-2017 §15.5.3, §7.10.2, §7.12)", receiver.describe()));
        }
    }

    /// §7.12–§7.12.5 array manipulation method compile-time legality checks:
    /// - `find*` and `map` require a `with` clause;
    /// - `reverse` and `shuffle` forbid a `with` clause and arguments;
    /// - iterator arguments require a `with` clause;
    /// - ordering methods (`sort`, `rsort`, `reverse`, `shuffle`) are illegal
    ///   on associative arrays and cannot be used in an expression (void);
    /// - reduction methods (`sum`, `product`, `and`, `or`, `xor`) cannot
    ///   reduce `string` values, and bitwise reductions (`and`, `or`, `xor`)
    ///   cannot reduce `real` values.
    fn check_array_manip_call(
        &mut self,
        call_expr: &Expression,
        value: bool,
        filter: Option<&Expression>,
        span: Span,
    ) {
        let call = peel_parens(call_expr);
        let (target, args): (&Expression, &[Expression]) = match &call.kind {
            ExprKind::Call(bx_call5) => { let (func, args) = (&bx_call5.func, &bx_call5.args); (peel_parens(func), args.as_slice()) },
            ExprKind::MemberAccess(_bx_member_access14) => (call, &[]),
            ExprKind::Ident(_) => (call, &[]),
            _ => return,
        };
        let (receiver_ty, method) = match &target.kind {
            ExprKind::MemberAccess(bx_member_access15) => { let (expr, member) = (&bx_member_access15.expr, &bx_member_access15.member); (self.ty_of(expr), member.name.as_str()) },
            ExprKind::Ident(h)
                if h.root.is_none()
                    && h.path.len() >= 2
                    && h.path.last().is_some_and(|s| s.selects.is_empty()) =>
            {
                let mut base = h.clone();
                let m = h.path.last().unwrap().name.name.as_str();
                base.path.pop();
                (
                    self.ty_of(&Expression::new(ExprKind::Ident(Box::new(*base)), target.span)),
                    m,
                )
            }
            _ => return,
        };
        let Ty::Unpacked { dims, elem } = &receiver_ty else {
            return;
        };
        let is_manip = matches!(
            method,
            "find"
                | "find_index"
                | "find_first"
                | "find_first_index"
                | "find_last"
                | "find_last_index"
                | "min"
                | "max"
                | "unique"
                | "unique_index"
                | "reverse"
                | "sort"
                | "rsort"
                | "shuffle"
                | "sum"
                | "product"
                | "and"
                | "or"
                | "xor"
                | "map"
        );
        if !is_manip {
            return;
        }
        if matches!(
            method,
            "find"
                | "find_index"
                | "find_first"
                | "find_first_index"
                | "find_last"
                | "find_last_index"
                | "map"
        ) && filter.is_none()
        {
            if self.seen.insert(span.start as usize) {
                self.report(
                    span,
                    format!(
                        "array method '{method}' requires a 'with' clause (IEEE 1800-2023 §7.12)"
                    ),
                );
            }
            return;
        }
        if matches!(method, "reverse" | "shuffle") {
            if filter.is_some() {
                if self.seen.insert(span.start as usize) {
                    self.report(
                        span,
                        format!(
                            "array ordering method '{method}' cannot be used with a 'with' clause \
                             (IEEE 1800-2023 §7.12.2)"
                        ),
                    );
                }
                return;
            }
            if !args.is_empty() {
                if self.seen.insert(span.start as usize) {
                    self.report(
                        span,
                        format!(
                            "array ordering method '{method}' does not accept arguments \
                             (IEEE 1800-2023 §7.12.2)"
                        ),
                    );
                }
                return;
            }
        }
        if !args.is_empty() && filter.is_none() {
            if self.seen.insert(span.start as usize) {
                self.report(
                    span,
                    format!(
                        "array method '{method}' iterator argument requires a 'with' clause \
                         (IEEE 1800-2023 §7.12)"
                    ),
                );
            }
            return;
        }
        if matches!(method, "sort" | "rsort" | "reverse" | "shuffle") {
            if matches!(dims.first(), Some(Dim::Assoc(_))) {
                if self.seen.insert(span.start as usize) {
                    self.report(
                        span,
                        format!(
                            "array ordering method '{method}' is not allowed on an associative array \
                             (IEEE 1800-2023 §7.12.2)"
                        ),
                    );
                }
                return;
            }
            if value {
                if self.seen.insert(span.start as usize) {
                    self.report(
                        span,
                        format!(
                            "void array method '{method}' cannot be used in an expression \
                             (IEEE 1800-2023 §7.12.2)"
                        ),
                    );
                }
                return;
            }
        }
        if matches!(method, "sum" | "product" | "and" | "or" | "xor") {
            let red_ty = if let Some(f) = filter {
                let iter_name = args
                    .first()
                    .and_then(|a| match &a.kind {
                        ExprKind::Ident(h)
                            if h.root.is_none()
                                && h.path.len() == 1
                                && h.path[0].selects.is_empty() =>
                        {
                            Some(h.path[0].name.name.as_str())
                        }
                        _ => None,
                    })
                    .unwrap_or("item");
                let iter_ty = if dims.len() == 1 {
                    (**elem).clone()
                } else {
                    Ty::Unpacked {
                        dims: dims[1..].to_vec(),
                        elem: elem.clone(),
                    }
                };
                self.push();
                self.declare_value(iter_name, iter_ty);
                let ft = self.ty_of(f);
                self.pop();
                ft
            } else if dims.len() == 1 || dims.iter().all(|d| matches!(d, Dim::Fixed { .. })) {
                (**elem).clone()
            } else {
                Ty::Unknown
            };
            let is_str = matches!(red_ty, Ty::Str)
                || filter.is_some_and(|f| matches!(peel_parens(f).kind, ExprKind::StringLiteral(_)));
            if is_str {
                if self.seen.insert(span.start as usize) {
                    self.report(
                        span,
                        format!(
                            "array reduction method '{method}' cannot reduce 'string' values \
                             (IEEE 1800-2023 §7.12.3)"
                        ),
                    );
                }
                return;
            }
            if matches!(method, "and" | "or" | "xor") && matches!(red_ty, Ty::Real { .. }) {
                if self.seen.insert(span.start as usize) {
                    self.report(
                        span,
                        format!(
                            "bitwise array reduction method '{method}' cannot reduce real values \
                             (IEEE 1800-2023 §7.12.3)"
                        ),
                    );
                }
                return;
            }
        }
    }

    /// §13.3/§13.4.1: a task, or a void function, called where a value is
    /// needed.
    fn check_call_kind(&mut self, name: &str, sig: &Sig, value: bool, span: Span) {
        if !value {
            return;
        }
        if sig.is_task {
            self.report(
                span,
                format!("task '{name}' cannot be called in an expression (IEEE 1800-2017 §13.3)"),
            );
        } else if sig.ret == Ty::Void {
            self.report(
                span,
                format!(
                    "void function '{name}' has no value to use in an expression \
                     (IEEE 1800-2017 §13.4.1)"
                ),
            );
        }
    }

    /// `P` in `P::name` when it is a package (not a class or a variable).
    fn package_of<'e>(&self, e: &'e Expression) -> Option<&'e str> {
        let ExprKind::Ident(h) = &e.kind else {
            return None;
        };
        if h.root.is_some() || h.path.len() != 1 || !h.path[0].selects.is_empty() {
            return None;
        }
        let n = h.path[0].name.name.as_str();
        (self.env.pkg_members.contains_key(n)
            && !self.env.class_names.contains_key(n)
            && self.lookup_var(n).is_none()
            && self.lookup_type(n).is_none())
        .then_some(n)
    }

    /// §26.3: `P::name` must name an item declared in package `P`. False when
    /// it does not (and the error is reported).
    fn check_package_member(&mut self, pkg: &str, name: &str, span: Span) -> bool {
        let Some(Some(members)) = self.env.pkg_members.get(pkg) else {
            return true;
        };
        if members.contains(name) {
            return true;
        }
        self.report(
            span,
            format!("'{name}' is not declared in package '{pkg}' (IEEE 1800-2017 §26.3)"),
        );
        false
    }

    fn declare_var(&mut self, dt: &DataType, name: &str, dims: &[UnpackedDimension]) -> Ty {
        let t = with_dims(self.resolve(dt), dims);
        self.declare_value(name, t.clone());
        self.record_array_rank(name, dt, dims.len());
        t
    }

    /// The name of an instance or generate block: neither a constant nor a
    /// variable (`u.x = 1` writes through it), of no type this pass models.
    fn declare_scope_name(&mut self, name: &str) {
        let top = self.top();
        top.vars.insert(name.to_string(), Ty::Unknown);
        top.unsure.insert(name.to_string());
    }

    /// A variable, net or port of type `t`.
    fn declare_value(&mut self, name: &str, t: Ty) {
        let top = self.top();
        top.vars.insert(name.to_string(), t);
        top.nonconst.insert(name.to_string());
    }

    fn declare_unsure(&mut self, name: &str, t: Ty) {
        let top = self.top();
        top.vars.insert(name.to_string(), t);
        top.unsure.insert(name.to_string());
    }

    fn mark_auto(&mut self, name: &str) {
        self.top().autos.insert(name.to_string());
    }

    fn is_auto(&self, n: &str) -> bool {
        self.var_binding(n).is_some_and(|(s, _)| s.autos.contains(n))
    }

    /// §6.21: an automatic variable is not written by a nonblocking
    /// assignment. §10.4.2 (IEEE 1800-2023 p.254): "It shall be illegal to
    /// make nonblocking assignments to automatic variables or to elements of
    /// dynamically sized array variables." The rule holds for the WHOLE
    /// automatic object, so an indexed/member-selected lvalue
    /// (`av[0] <= v`), an element of a dynamically sized automatic array
    /// (`da[0] <= v`, `q[i] <= v`, `aa[k] <= v`), and an element of a
    /// concatenation containing such a target (`{av, x} <= v`) are every bit
    /// as illegal as the bare `Ident`.
    fn check_nba_target(&mut self, lv: &Expression) {
        self.scan_nba_auto(lv);
    }

    /// Recursively walk an NBA lvalue to its root(s) and reject any automatic
    /// VARIABLE root whose storage lives in the frame (a scalar, fixed-packed
    /// array, or struct value — IEEE 1800-2023 §6.21.2/§10.4.2: "illegal to
    /// make nonblocking assignments to automatic variables"). A
    /// dynamically-sized collection root (`da[0]`, `q[i]`, `aa[k]`) is
    /// deliberately EXEMPT: its backing storage lives on the heap and xezim
    /// commits it via the context-NBA rename mechanism, so the write is not a
    /// frame-local immediate-blocking one (reference  simulators reject the
    /// NBA only as an unsupported-construct limitation).
    fn scan_nba_auto(&mut self, lv: &Expression) {
        match &lv.kind {
            ExprKind::Index { expr, .. } => {
                self.scan_nba_auto(expr);
             },
            ExprKind::RangeSelect(bx_range_select1) => {let expr = &bx_range_select1.expr;
                self.scan_nba_auto(expr);
             }
            ExprKind::Concatenation(xs) => {
                for x in xs {
                    self.scan_nba_auto(x);
                }
            }
            // Member access (`tr.sc`, `cfg.vif.data`, `auto_s.f`) names an
            // object member whose storage is outside the frame; the reference
            // simulator allows these (class/vif-handle §10.4.2 lvalues).
            ExprKind::MemberAccess(_bx_member_access16) => {}
            ExprKind::Ident(h) if h.root.is_none() && h.path.len() == 1 => {
                let n = &h.path[0].name.name;
                if self.is_auto(n) && !self.is_nba_exempt_collection(n) {
                    self.report(
                        lv.span,
                        format!(
                            "automatic variable '{}' cannot be written by a nonblocking \
                             assignment (IEEE 1800-2017 §6.21)",
                            n
                        ),
                    );
                }
            }
            _ => {}
        }
    }

    /// An automatic root whose backing storage is NOT a frame slot and so is
    /// safe to NBA (xezim resolves it via the context-NBA rename): a
    /// dynamically-sized collection (dynamic array / queue / associative
    /// array — the dims carry `Dynamic`/`Queue`/`Assoc`), a string, or a
    /// handle type.
    fn is_nba_exempt_collection(&self, n: &str) -> bool {
        match self.lookup_var(n) {
            Some(Ty::Unpacked { dims, .. }) => dims.iter().any(|d| {
                matches!(d, Dim::Dynamic | Dim::Queue | Dim::Assoc(_))
            }),
            Some(
                Ty::Str
                | Ty::Class(_)
                | Ty::Event
                | Ty::Chandle,
            ) => true,
            _ => false,
        }
    }

    /// §10.6: `assign` / `force` inside a procedure. The `assign` target is a
    /// whole variable (§10.6.1), and neither side reads an automatic variable.
    fn check_proc_continuous(&mut self, pc: &ProceduralContinuous) {
        let (lv, rv, check_lvalue, is_force) = match pc {
            ProceduralContinuous::Assign { lvalue, rvalue } => {
                (lvalue, Some(rvalue), true, false)
            }
            ProceduralContinuous::Deassign(lvalue) => (lvalue, None, true, false),
            ProceduralContinuous::Force { lvalue, rvalue } => (lvalue, Some(rvalue), false, true),
            ProceduralContinuous::Release(lvalue) => (lvalue, None, false, false),
        };
        // §10.6.1/§10.6.2 (§9.2.2.4): the LHS of a procedural `assign`/`deassign`
        // must be a whole variable — a bit-, part- or element-select is illegal
        // (matches the reference's vlog-10504), as is the field-select of a
        // locally-declared struct/union variable (the reference reports
        // "Field-select not allowed"). `force`/`release` accept those shapes
        // (a forced bit can be a select of a variable or a regular net), so
        // they are restricted only when the target is a bit/part/member-select
        // of a USER-DEFINED NETTYPE net, which must be forced as a whole
        // (§10.6.2, reference vlog-13224).
        if check_lvalue && !self.proc_assign_lvalue_ok(lv) {
            self.report(
                lv.span,
                "a procedural assign/deassign target must be a whole variable, not a bit-, \
                 part-, element- or member-select (IEEE 1800-2017 §10.6.1)".into(),
            );
        }
        if is_force && self.force_nettype_select(lv) {
            self.report(
                lv.span,
                "a force on a user-defined nettype net must drive the whole net, not a \
                 bit-, part- or member-select (IEEE 1800-2017 §10.6.2)".into(),
            );
        }
        let Some(rv) = rv else {
            return;
        };
        let mut autos: Vec<(String, Span)> = Vec::new();
        for e in [lv, rv] {
            visit_expr(e, &mut |x| {
                if let ExprKind::Ident(h) = &x.kind
                    && h.root.is_none()
                    && h.path.len() == 1
                    && self.is_auto(&h.path[0].name.name)
                {
                    autos.push((h.path[0].name.name.clone(), x.span));
                }
            });
        }
        if let Some((n, span)) = autos.into_iter().next() {
            self.report(
                span,
                format!(
                    "automatic variable '{n}' cannot be used in a procedural continuous \
                     assignment (IEEE 1800-2017 §10.6)"
                ),
            );
        }
    }

    /// §10.6.1: is `lv` a legal procedural-continuous `assign`/`deassign`
    /// target? It must be a whole variable: no bit-/part-/element-select and
    /// no field-select of a locally-declared struct/union variable (an
    /// hierarchical path through a module/interface instance, e.g.
    /// `u.s.f`, remains legal because it names storage resolved by that
    /// instance).
    fn proc_assign_lvalue_ok(&mut self, lv: &Expression) -> bool {
        if has_select(lv) {
            return false;
        }
        !self.lvalue_field_select_of_local(lv)
    }

    /// Walk `e`; return true if any `MemberAccess` names a field of a
    /// locally-declared (non-hierarchical) struct/union variable.
    fn lvalue_field_select_of_local(&mut self, e: &Expression) -> bool {
        match &e.kind {
            ExprKind::MemberAccess(bx_member_access17) => {let expr = &bx_member_access17.expr;
                // Leftmost base root: a local variable suggests a plain struct
                // field select; anything not a local variable (module/interface
                // instance or hierarchical name) is not restricted.
                let root_is_local_var = self.base_is_local_variable(expr);
                if root_is_local_var {
                    true
                } else {
                    self.lvalue_field_select_of_local(expr)
                }
            }
            ExprKind::Concatenation(xs) => xs.iter().any(|x| self.lvalue_field_select_of_local(x)),
            ExprKind::Paren(x) => self.lvalue_field_select_of_local(x),
            _ => false,
        }
    }

    /// `force` on a bit/part/member-select of a user-defined nettype net must
    /// instead drive the whole net (§10.6.2). Return true when `lv` is such a
    /// select whose base root is a nettype-declared net.
    fn force_nettype_select(&mut self, lv: &Expression) -> bool {
        match &lv.kind {
            ExprKind::Index { expr, .. } => {
                self.nettype_root(expr)
             },
            ExprKind::RangeSelect(bx_range_select2) => {let expr = &bx_range_select2.expr;
                self.nettype_root(expr)
             }
            ExprKind::MemberAccess(bx_member_access18) => {let expr = &bx_member_access18.expr;
                // A member of a nettype NET is still a select of that net
                // (nettype nets are scalar-by-definition, so a member access
                // resolves through the net).
                self.nettype_root(expr) || self.force_nettype_select(expr)
            }
            ExprKind::Concatenation(xs) => xs.iter().any(|x| self.force_nettype_select(x)),
            ExprKind::Paren(x) => self.force_nettype_select(x),
            _ => false,
        }
    }

    /// Is the leftmost root of `e` a net declared with a user-defined nettype
    /// type?
    fn nettype_root(&mut self, e: &Expression) -> bool {
        match &e.kind {
            ExprKind::MemberAccess(bx_member_access19) => { let expr = &bx_member_access19.expr; self.nettype_root(expr) },
            ExprKind::Index { expr, .. } => { self.nettype_root(expr) },
            ExprKind::RangeSelect(bx_range_select3) => { let expr = &bx_range_select3.expr; self.nettype_root(expr) },
            ExprKind::Paren(expr) => { self.nettype_root(expr) },
            ExprKind::Ident(h) => {
                h.root.is_none()
                    && h.path.len() == 1
                    && h.path[0].selects.is_empty()
                    && self.is_nettype_net(&h.path[0].name.name)
            }
            _ => false,
        }
    }

    /// Is `n` a net declared with a user-defined nettype type (in the current
    /// or an enclosing scope)?
    fn is_nettype_net(&self, n: &str) -> bool {
        for l in self.stack.iter().rev() {
            let s = l.get();
            if s.nettype_nets.contains(n) {
                return true;
            }
            if s.opaque {
                return false;
            }
            // A later variable with the same name shadows it.
            if s.vars.contains_key(n) {
                return false;
            }
        }
        false
    }

    /// Is the leftmost identifier of `e` a local (in-scope) variable?
    fn base_is_local_variable(&mut self, e: &Expression) -> bool {
        match &e.kind {
            ExprKind::MemberAccess(bx_member_access20) => { let expr = &bx_member_access20.expr; self.base_is_local_variable(expr) },
            ExprKind::Index { expr, .. } => { self.base_is_local_variable(expr) },
            ExprKind::RangeSelect(bx_range_select4) => { let expr = &bx_range_select4.expr; self.base_is_local_variable(expr) },
            ExprKind::Paren(expr) => { self.base_is_local_variable(expr) },
            ExprKind::Ident(h) => {
                h.root.is_none()
                    && h.path.len() == 1
                    && h.path[0].selects.is_empty()
                    && match self.lookup_var(&h.path[0].name.name) {
                        // A module/interface instance or generate-block label is
                        // kept in the var table as Ty::Unknown; it is not a
                        // locally-declared struct/union variable, so a member
                        // through it (`u.x`) stays a legal hierarchical target,
                        // as does one through a virtual interface.
                        Some(Ty::Unknown | Ty::Handle) => false,
                        Some(_) => true,
                        None => false,
                    }
            }
            _ => false,
        }
    }

    /// Is a simple name a variable, net or port (not a constant)?
    fn is_nonconst(&self, n: &str) -> bool {
        for l in self.stack.iter().rev() {
            let s = l.get();
            if s.vars.contains_key(n) {
                return s.nonconst.contains(n);
            }
            if s.opaque {
                return false;
            }
        }
        false
    }

    /// The first variable, net or port a constant expression reads. System
    /// function arguments (`$bits(v)`), dotted names (`intf.W`) and called
    /// function names are skipped.
    fn first_nonconst(&self, e: &Expression) -> Option<(String, Span)> {
        let sub = |x: &Expression| self.first_nonconst(x);
        let is_unscoped_member = match &e.kind {
            ExprKind::MemberAccess(m) => !m.scoped,
            ExprKind::Ident(h) => {
                h.root.is_none() && h.path.len() >= 2 && h.path.iter().all(|s| !s.scoped)
            }
            _ => false,
        };
        if is_unscoped_member
            && let Some((_, member, span)) = self.handle_member_of(e)
        {
            return Some((member.to_string(), span));
        }
        match &e.kind {
            ExprKind::Ident(h) => {
                if h.root.is_some() || h.path.len() != 1 {
                    return None;
                }
                let n = &h.path[0].name.name;
                if self.is_nonconst(n) {
                    return Some((n.clone(), h.path[0].name.span));
                }
                h.path[0].selects.iter().find_map(sub)
            }
            ExprKind::Unary { operand, .. } => sub(operand),
            ExprKind::Binary { left, right, .. } => sub(left).or_else(|| sub(right)),
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => sub(condition)
                .or_else(|| sub(then_expr))
                .or_else(|| sub(else_expr)),
            ExprKind::Paren(x) => sub(x),
            ExprKind::Index { expr, index } => sub(expr).or_else(|| sub(index)),
            ExprKind::RangeSelect(bx_range_select5) => { let (expr, left, right) = (&bx_range_select5.expr, &bx_range_select5.left, &bx_range_select5.right); sub(expr).or_else(|| sub(left)).or_else(|| sub(right)) },
            ExprKind::Range(a, b) => sub(a).or_else(|| sub(b)),
            ExprKind::Concatenation(xs) => xs.iter().find_map(sub),
            ExprKind::Replication(bx_replication2) => {let (count, exprs) = (&bx_replication2.count, &bx_replication2.exprs);
                sub(count).or_else(|| exprs.iter().find_map(sub))
            }
            ExprKind::Call(bx_call6) => { let args = &bx_call6.args; args.iter().find_map(sub) },
            _ => None,
        }
    }

    fn report_nonconst(&mut self, e: &Expression, what: &dyn Fn() -> String, section: &str) {
        if let Some((n, span)) = self.first_nonconst(e) {
            let what = what();
            self.report(
                span,
                format!(
                    "{what} must be a constant expression, but '{n}' is a variable or net \
                     (IEEE 1800-2017 {section})"
                ),
            );
        }
    }

    /// §6.9.1/§7.4: every dimension of a declaration is a constant range,
    /// packed dimensions are sized, and fixed `[N]` sizes are positive.
    fn check_const_dims(&mut self, name: &str, dt: &DataType, dims: &[UnpackedDimension]) {
        let (packed, span): (&[PackedDimension], Span) = match dt {
            DataType::IntegerVector {
                dimensions, span, ..
            }
            | DataType::Implicit {
                dimensions, span, ..
            }
            | DataType::TypeReference {
                dimensions, span, ..
            } => (dimensions, *span),
            _ => (&[], Span::dummy()),
        };
        let what = || format!("the range of '{name}'");
        for d in packed {
            match d {
                PackedDimension::Range { left, right, .. } => {
                    self.report_nonconst(left, &what, "§6.9.1");
                    self.report_nonconst(right, &what, "§6.9.1");
                }
                PackedDimension::Unsized(_) => {
                    if self.seen.insert(span.start as usize) {
                        self.report(
                            span,
                            format!(
                                "an unsized packed dimension `[]` is not allowed on '{name}' \
                                 (IEEE 1800-2023 §7.4.1)"
                            ),
                        );
                    }
                }
            }
        }
        for d in dims {
            match d {
                UnpackedDimension::Range { left, right, .. } => {
                    self.report_nonconst(left, &what, "§7.4");
                    self.report_nonconst(right, &what, "§7.4");
                }
                UnpackedDimension::Expression { expr, .. } => {
                    self.report_nonconst(expr, &what, "§7.4");
                    if matches!(self.eval_const(expr), Some(CVal::Xz) | Some(CVal::Int(..=0))) {
                        self.report(
                            expr.span,
                            format!(
                                "unpacked array '{name}' dimension size must be greater than zero \
                                 (IEEE 1800-2023 §7.4)"
                            ),
                        );
                    }
                }
                UnpackedDimension::Queue {
                    max_size: Some(bound),
                    span: dspan,
                } => {
                    let qwhat = || format!("the queue bound of '{name}'");
                    self.report_nonconst(bound, &qwhat, "§7.10");
                    if matches!(self.eval_const(bound), Some(CVal::Xz) | Some(CVal::Int(..=0)))
                        && self.seen.insert(dspan.start as usize)
                    {
                        self.report(
                            bound.span,
                            format!(
                                "bounded queue '{name}' max index must be greater than zero \
                                 (IEEE 1800-2023 §7.10)"
                            ),
                        );
                    }
                }
                UnpackedDimension::Associative {
                    data_type: Some(kdt),
                    span: dspan,
                } => {
                    let mut is_param_size = false;
                    if let DataType::TypeReference {
                        name: kname,
                        dimensions,
                        type_args,
                        ..
                    } = kdt.as_ref()
                        && dimensions.is_empty()
                        && type_args.is_empty()
                    {
                        let kn = kname.name.name.as_str();
                        if self.dim_name_reads_variable(kname) {
                            self.report(
                                *dspan,
                                format!(
                                    "unpacked array '{name}' dimension size must be a constant \
                                     expression, but '{}' is a variable (IEEE 1800-2023 §7.4)",
                                    kname.qualified(),
                                ),
                            );
                            continue;
                        }
                        if let Some(len) = self.value_dim_len(kname) {
                            is_param_size = true;
                            if len == Some(0)
                                || (!kname.has_scope()
                                    && self.lookup_const_val(kn).is_some_and(|v| v < 0))
                            {
                                self.report(
                                    *dspan,
                                    format!(
                                        "unpacked array '{name}' dimension size must be greater than zero \
                                         (IEEE 1800-2023 §7.4)"
                                    ),
                                );
                            }
                        }
                    }
                    if !is_param_size {
                        if matches!(kdt.as_ref(), DataType::Struct(_) | DataType::Enum(_))
                            && self.seen.insert(dspan.start as usize)
                        {
                            self.report(
                                *dspan,
                                format!(
                                    "associative array '{name}' cannot use an inline type \
                                     declaration as its index type (IEEE 1800-2023 §7.8)"
                                ),
                            );
                        } else {
                            let kty = self.resolve(kdt);
                            if matches!(kty, Ty::Real { .. })
                                && self.seen.insert(dspan.start as usize)
                            {
                                self.report(
                                    *dspan,
                                    format!(
                                        "associative array '{name}' cannot use real/shortreal as \
                                         its index type (IEEE 1800-2023 §7.8.2)"
                                    ),
                                );
                            } else if Self::struct_has_real_member(&kty)
                                && self.seen.insert(dspan.start as usize)
                            {
                                self.report(
                                    *dspan,
                                    format!(
                                        "associative array '{name}' index struct cannot contain \
                                         real/shortreal members (IEEE 1800-2023 §7.8.5)"
                                    ),
                                );
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// The length of an unpacked dimension `[name]` when `name` names a
    /// value rather than a type (§7.4.2): `Some(None)` for a value whose
    /// value is not known here, `None` when it is a type or unknown.
    fn value_dim_len(&self, name: &TypeName) -> Option<Option<u64>> {
        if self.dim_name_reads_variable(name) {
            return None;
        }
        let n = name.name.name.as_str();
        if let Some(scope) = name.single_scope() {
            // §26.3: `p::N`, a parameter of package `p`.
            self.read_packages.set(true);
            let p = self.env.packages.get(&scope.name)?;
            if p.types.contains_key(n) || !p.vars.contains_key(n) {
                return None;
            }
            return Some(match p.consts.get(n) {
                Some(CVal::Int(v)) => u64::try_from(*v).ok(),
                _ => None,
            });
        }
        if name.has_scope()
            || matches!(self.lookup_type(n), Some(t) if !matches!(t, Ty::Unknown))
            || self.is_class_name(n)
        {
            return None;
        }
        if let Some(v) = self.lookup_const_val(n) {
            return Some(u64::try_from(v).ok());
        }
        self.is_value_name(n).then_some(None)
    }

    fn dim_name_reads_variable(&self, name: &TypeName) -> bool {
        let n = name.name.name.as_str();
        if let Some(scope) = name.single_scope() {
            return self.env.packages.get(&scope.name).is_some_and(|package| {
                package.nonconst.contains(n) && !package.types.contains_key(n)
            });
        }
        !name.has_scope()
            && !matches!(self.lookup_type(n), Some(t) if !matches!(t, Ty::Unknown))
            && !self.is_class_name(n)
            && self.is_nonconst(n)
    }

    /// `n` names a value (a parameter, constant or variable) where it is
    /// used, not a type.
    fn is_value_name(&self, n: &str) -> bool {
        for l in self.stack.iter().rev() {
            let s = l.get();
            if s.vars.contains_key(n) {
                return true;
            }
            if s.types.contains_key(n) {
                return false;
            }
            if s.opaque {
                break;
            }
        }
        if let Some(unit) = self.stack.first()
            && unit.get().vars.contains_key(n)
        {
            return true;
        }
        self.elab.parameters.contains_key(n)
    }

    fn lookup_const_val(&self, n: &str) -> Option<i64> {
        for l in self.stack.iter().rev() {
            let s = l.get();
            if s.vars.contains_key(n) {
                return match s.consts.get(n).copied() {
                    Some(CVal::Int(v)) => Some(v),
                    _ => None,
                };
            }
            if s.opaque {
                break;
            }
        }
        if let Some(unit) = self.stack.first() {
            let s = unit.get();
            if s.vars.contains_key(n)
                && let Some(CVal::Int(v)) = s.consts.get(n).copied()
            {
                return Some(v);
            }
        }
        self.elab.parameters.get(n).and_then(|v| v.to_i64())
    }

    fn not_ref_equivalent(&self, lt: &Ty, rt: &Ty) -> bool {
        match (lt, rt) {
            (Ty::Unpacked { dims: ld, elem: le }, Ty::Unpacked { dims: rd, elem: re }) => {
                if ld.len() != rd.len() || self.equivalent(le, re) == Some(false) {
                    return true;
                }
                for (a, b) in ld.iter().zip(rd.iter()) {
                    let mismatch = match (a, b) {
                        (Dim::Fixed { len: lx, .. }, Dim::Fixed { len: ly, .. }) => {
                            lx.zip(*ly).is_some_and(|(x, y)| x != y)
                        }
                        (Dim::Dynamic, Dim::Dynamic) | (Dim::Queue, Dim::Queue) => false,
                        (Dim::Assoc(ka), Dim::Assoc(kb)) => {
                            ka.as_ref().zip(kb.as_ref()).is_some_and(|(x, y)| x != y)
                        }
                        _ => true,
                    };
                    if mismatch {
                        return true;
                    }
                }
                false
            }
            _ => self.equivalent(lt, rt) == Some(false),
        }
    }

    fn check_param_values(&mut self, pd: &ParameterDeclaration) {
        if let ParameterKind::Data { assignments, .. } = &pd.kind {
            for a in assignments {
                if let Some(init) = &a.init {
                    let what = || format!("the value of parameter '{}'", a.name.name);
                    self.report_nonconst(init, &what, "§6.20");
                    self.check_operands(init);
                }
            }
        }
    }

    /// Fold a constant expression over literals and fixed parameters.
    fn eval_const(&self, e: &Expression) -> Option<CVal> {
        match &e.kind {
            ExprKind::Number(bx_number3)
                if matches!(
                    &**bx_number3,
                    NumberLiteral::Integer { value, .. }
                        if value
                            .chars()
                            .any(|c| matches!(c, 'x' | 'X' | 'z' | 'Z' | '?'))
                ) =>
            {
                Some(CVal::Xz)
            }
            ExprKind::Number(_) => lit_i64(e).map(CVal::Int),
            ExprKind::Paren(x) => self.eval_const(x),
            ExprKind::Unary {
                op: UnaryOp::Minus,
                operand,
            } => match self.eval_const(operand)? {
                CVal::Int(v) => Some(CVal::Int(v.checked_neg()?)),
                CVal::Xz => Some(CVal::Xz),
            },
            ExprKind::Binary { op, left, right } => {
                let (l, r) = (self.eval_const(left)?, self.eval_const(right)?);
                let (CVal::Int(l), CVal::Int(r)) = (l, r) else {
                    return Some(CVal::Xz);
                };
                Some(CVal::Int(match op {
                    BinaryOp::Add => l.checked_add(r)?,
                    BinaryOp::Sub => l.checked_sub(r)?,
                    BinaryOp::Mul => l.checked_mul(r)?,
                    _ => return None,
                }))
            }
            ExprKind::Ident(h)
                if self.gen_depth == 0
                    && h.root.is_none()
                    && h.path.len() == 1
                    && h.path[0].selects.is_empty() =>
            {
                let n = &h.path[0].name.name;
                for l in self.stack.iter().rev() {
                    let s = l.get();
                    if s.vars.contains_key(n) {
                        return s.consts.get(n).copied();
                    }
                    if s.opaque {
                        return None;
                    }
                }
                None
            }
            _ => None,
        }
    }

    /// §20.7 / §20.7.1 array querying function legality checks:
    /// - `$dimensions`/`$unpacked_dimensions` take 1 argument; bound queries
    ///   take 1 or 2 arguments;
    /// - directly naming a dynamically sized type identifier is illegal;
    /// - bound queries on `dim > 1` are illegal when dimension `dim` is
    ///   variable-sized (dynamic, queue, or associative);
    /// - `$left`/`$right`/`$low`/`$high`/`$increment` on an associative array
    ///   dimension require an integral index type.
    fn check_array_query(
        &self,
        name: &str,
        args: &[Expression],
        span: Span,
        out: &mut Vec<(Span, String)>,
    ) {
        let is_dim_count = matches!(name, "$dimensions" | "$unpacked_dimensions");
        let is_bound_q = matches!(
            name,
            "$left" | "$right" | "$low" | "$high" | "$increment" | "$size"
        );
        if !is_dim_count && !is_bound_q {
            return;
        }
        if is_dim_count && args.len() != 1 {
            out.push((
                span,
                format!("{name} takes exactly 1 argument (IEEE 1800-2023 §20.7)"),
            ));
            return;
        }
        if is_bound_q && (args.is_empty() || args.len() > 2) {
            out.push((
                span,
                format!("{name} takes 1 or 2 arguments (IEEE 1800-2023 §20.7)"),
            ));
            return;
        }

        fn ty_is_dynamic(t: &Ty) -> bool {
            match t {
                Ty::Unpacked { dims, elem } => {
                    dims.iter()
                        .any(|d| matches!(d, Dim::Dynamic | Dim::Queue | Dim::Assoc(_)))
                        || ty_is_dynamic(elem)
                }
                _ => false,
            }
        }

        let mut arg0 = &args[0];
        loop {
            match &arg0.kind {
                ExprKind::Paren(inner) => arg0 = inner,
                ExprKind::SystemCall(bx_system_call2) if bx_system_call2.name == "$__xz_type_op" && bx_system_call2.args.len() == 1 => {let (_sn, sargs) = (&bx_system_call2.name, &bx_system_call2.args);
                    arg0 = &sargs[0];
                }
                _ => break,
            }
        }

        // Direct use on a dynamically sized type identifier (`$size(d_t)`).
        if let ExprKind::Ident(h) = &arg0.kind
            && h.root.is_none()
            && h.path.iter().all(|s| s.selects.is_empty())
        {
            let type_ty = if h.path.len() == 1 {
                let n = &h.path[0].name.name;
                if self.lookup_var(n).is_none() {
                    self.lookup_type(n)
                } else {
                    None
                }
            } else {
                let path: Vec<String> = h.path.iter().map(|s| s.name.name.clone()).collect();
                self.scoped_type(&path)
            };
            if type_ty.as_ref().is_some_and(ty_is_dynamic) {
                out.push((
                    arg0.span,
                    format!(
                        "{name} cannot be applied directly to dynamically sized type \
                         (IEEE 1800-2023 §20.7)"
                    ),
                ));
                return;
            }
        }

        if !is_bound_q {
            return;
        }

        let dim_n: i64 = if let Some(d_expr) = args.get(1) {
            match self.eval_const(d_expr) {
                Some(CVal::Int(n)) => n,
                _ => return,
            }
        } else {
            1
        };
        if dim_n < 1 {
            return;
        }

        if let Ty::Unpacked { dims, .. } = self.ty_of(arg0)
            && let Some(dim_kind) = dims.get((dim_n - 1) as usize)
        {
            if dim_n > 1 && matches!(dim_kind, Dim::Dynamic | Dim::Queue | Dim::Assoc(_)) {
                out.push((
                    span,
                    format!(
                        "{name} dimension {dim_n} is variable-sized; queries with \
                         dimension > 1 require a fixed-size dimension \
                         (IEEE 1800-2023 §20.7.1)"
                    ),
                ));
            }
            if name != "$size"
                && let Dim::Assoc(Some(
                    AssocKey::Str | AssocKey::Class(_) | AssocKey::Struct(_),
                )) = dim_kind
            {
                out.push((
                    span,
                    format!(
                        "{name} on associative array dimension requires an integral \
                         index type (IEEE 1800-2023 §20.7)"
                    ),
                ));
            }
        }
    }

    /// §11.4.12 operand rules (replications, real operands) and §6.24.1 size
    /// casts, everywhere in `e`.
    fn check_operands(&mut self, e: &Expression) {
        let mut errs: Vec<(Span, String)> = Vec::new();
        self.operand_errors(e, false, &mut errs);
        for (span, msg) in errs {
            self.report(span, msg);
        }
    }

    /// `sized_sibling`: `e` is an operand of a concatenation that also has an
    /// operand of positive size.
    fn operand_errors(&self, e: &Expression, sized_sibling: bool, out: &mut Vec<(Span, String)>) {
        let zero = |x: &Expression| self.zero_width(x);
        let operands = |xs: &[Expression], unpacked: bool, out: &mut Vec<(Span, String)>| {
            let sized = xs.iter().any(|x| !zero(x));
            for x in xs {
                if !unpacked && matches!(self.ty_of(x), Ty::Real { .. }) {
                    out.push((
                        x.span,
                        "a real value cannot be an operand of a concatenation \
                         (IEEE 1800-2017 §11.4.12)"
                            .into(),
                    ));
                }
                self.operand_errors(x, sized, out);
            }
        };
        match &e.kind {
            ExprKind::Concatenation(xs) => operands(xs, self.unpacked_concat == Some(e.span), out),
            ExprKind::Replication(bx_replication3) => {let (count, exprs) = (&bx_replication3.count, &bx_replication3.exprs);
                match self.eval_const(count) {
                    Some(CVal::Xz) => out.push((
                        count.span,
                        "a replication count cannot contain x or z bits \
                         (IEEE 1800-2017 §11.4.12.1)"
                            .into(),
                    )),
                    Some(CVal::Int(n)) if n < 0 => out.push((
                        count.span,
                        format!(
                            "a replication count cannot be negative ({n}) \
                             (IEEE 1800-2017 §11.4.12.1)"
                        ),
                    )),
                    // §11.4.12.2: a string replication may be zero (the
                    // empty string).
                    Some(CVal::Int(0))
                        if !sized_sibling
                            && !exprs.iter().any(|x| {
                                matches!(x.kind, ExprKind::StringLiteral(_))
                                    || self.ty_of(x) == Ty::Str
                            }) =>
                    {
                        out.push((
                            e.span,
                            "a zero replication must be an operand of a concatenation with an \
                         operand of positive size (IEEE 1800-2017 §11.4.12.1)"
                                .into(),
                        ))
                    }
                    _ => {}
                }
                operands(exprs, false, out);
            }
            ExprKind::SystemCall(bx_system_call3) => {let (name, args) = (&bx_system_call3.name, &bx_system_call3.args);
                if name == "$__xz_type_op" {
                    return;
                }
                self.check_array_query(name, args, e.span, out);
                let size = match name.as_str() {
                    "$__xz_size_cast" | "$__xz_named_cast" => args.first(),
                    _ => None,
                };
                if let Some(sz) = size
                    && matches!(self.eval_const(sz), Some(CVal::Xz) | Some(CVal::Int(..=0)))
                {
                    out.push((
                        sz.span,
                        "a casting size must be a positive constant (IEEE 1800-2017 §6.24.1)"
                            .into(),
                    ));
                }
                // §8.5: accessing a type parameter or typedef through an object
                // handle (`v.T'(x)`) is illegal.
                if matches!(name.as_str(), "$__xz_named_cast" | "$__xz_size_cast")
                    && let Some(target) = args.first()
                    && let Some((cn, member, span)) = self.handle_member_of(target)
                    && let Some(chain) = self.class_chain_any(&cn)
                {
                    for (_, ci) in &chain {
                        if ci.props.contains_key(member) {
                            break;
                        }
                        if ci.params.iter().any(|p| p.is_type && p.name == member)
                            || ci.types.contains_key(member)
                        {
                            out.push((
                                span,
                                format!(
                                    "cannot access type parameter or typedef '{member}' through \
                                     an object handle (IEEE 1800-2023 §8.5)"
                                ),
                            ));
                            break;
                        }
                    }
                }
                if matches!(name.as_str(), "$__xz_type_cast" | "$__xz_named_cast")
                    && args.len() == 2
                    && matches!(self.ty_of(&args[1]), Ty::Class(_))
                    && !crate::compiler::simulator::relax_class_handle_cast()
                {
                    let bad_target = match name.as_str() {
                        "$__xz_type_cast" => match &args[0].kind {
                            ExprKind::TypeLiteral(dt) => match dt.as_ref() {
                                DataType::IntegerAtom { .. }
                                | DataType::IntegerVector { .. } => Some("an integral type"),
                                DataType::Simple {
                                    kind: SimpleType::Chandle,
                                    ..
                                } => Some("chandle"),
                                _ => None,
                            },
                            _ => None,
                        },
                        _ => match &args[0].kind {
                            ExprKind::Ident(h) if h.root.is_none() && h.path.len() == 1 => {
                                match self.lookup_type(&h.path[0].name.name) {
                                    Some(Ty::Int { .. }) => Some("an integral type"),
                                    Some(Ty::Chandle) => Some("chandle"),
                                    _ => None,
                                }
                            }
                            _ => None,
                        },
                    };
                    if let Some(kind) = bad_target {
                        out.push((
                            e.span,
                            format!(
                                "cannot cast a class handle to {kind} (IEEE 1800-2023 §8.28, §8.4)"
                            ),
                        ));
                    }
                }
                if matches!(name.as_str(), "$signed" | "$unsigned")
                    && args
                        .first()
                        .is_some_and(|a| matches!(self.ty_of(a), Ty::Real { .. }))
                {
                    out.push((
                        e.span,
                        format!(
                            "{name} takes an integral argument, not a real \
                             (IEEE 1800-2017 §11.7)"
                        ),
                    ));
                }
                for a in args {
                    self.operand_errors(a, false, out);
                }
            }
            ExprKind::Unary { op, operand } => {
                let ot = self.ty_of(operand);
                if matches!(op, UnaryOp::LogNot) && matches!(ot, Ty::Event) {
                    out.push((
                        operand.span,
                        "an event cannot be used as an operand of '!' \
                         (IEEE 1800-2023 §6.17, §11.4.7)"
                            .into(),
                    ));
                }
                if matches!(ot, Ty::Unpacked { .. }) {
                    out.push((
                        e.span,
                        "unary operator cannot be applied to an unpacked array operand \
                         (IEEE 1800-2023 §7.4, §11.3)"
                            .into(),
                    ));
                } else if matches!(ot, Ty::Class(_) | Ty::Null) && !matches!(op, UnaryOp::LogNot) {
                    out.push((
                        e.span,
                        "unary operator cannot be applied to a class handle \
                         (IEEE 1800-2023 §8.4 Table 8-1)"
                            .into(),
                    ));
                } else if matches!(ot, Ty::Chandle) && !matches!(op, UnaryOp::LogNot) {
                    out.push((
                        e.span,
                        "unary operator cannot be applied to a chandle \
                         (IEEE 1800-2023 §8.4)"
                            .into(),
                    ));
                }
                self.operand_errors(operand, false, out);
            }
            ExprKind::Binary { op, left, right } => {
                let (lt, rt) = (self.ty_of(left), self.ty_of(right));
                if matches!(
                    op,
                    BinaryOp::LogAnd
                        | BinaryOp::LogOr
                        | BinaryOp::LogImplies
                        | BinaryOp::LogEquiv
                ) {
                    if matches!(lt, Ty::Event) {
                        out.push((
                            left.span,
                            "an event cannot be used as an operand of a logical operator \
                             (IEEE 1800-2023 §6.17, §11.4.7)"
                                .into(),
                        ));
                    }
                    if matches!(rt, Ty::Event) {
                        out.push((
                            right.span,
                            "an event cannot be used as an operand of a logical operator \
                             (IEEE 1800-2023 §6.17, §11.4.7)"
                                .into(),
                        ));
                    }
                }
                if matches!(
                    op,
                    BinaryOp::Eq
                        | BinaryOp::Neq
                        | BinaryOp::CaseEq
                        | BinaryOp::CaseNeq
                        | BinaryOp::WildcardEq
                        | BinaryOp::WildcardNeq
                ) {
                    if let (Ty::Class(a), Ty::Class(b)) = (&lt, &rt)
                        && class_base(a) != class_base(b)
                        && self.derives(a, b) == Some(false)
                        && self.derives(b, a) == Some(false)
                    {
                        out.push((
                            e.span,
                            format!(
                                "cannot compare handles of incompatible classes {a} and {b} \
                                 (IEEE 1800-2023 §8.4 Table 8-1)"
                            ),
                        ));
                    } else if (matches!(lt, Ty::Class(_)) && matches!(rt, Ty::Int { .. }))
                        || (matches!(rt, Ty::Class(_)) && matches!(lt, Ty::Int { .. }))
                    {
                        out.push((
                            e.span,
                            "cannot compare a class handle with an integral value \
                             (IEEE 1800-2023 §8.4 Table 8-1)"
                                .into(),
                        ));
                    }
                } else if matches!(
                    op,
                    BinaryOp::LogAnd
                        | BinaryOp::LogOr
                        | BinaryOp::LogImplies
                        | BinaryOp::LogEquiv
                ) {
                    if matches!(lt, Ty::Unpacked { .. }) || matches!(rt, Ty::Unpacked { .. }) {
                        out.push((
                            e.span,
                            "operator cannot be applied to an unpacked array operand \
                             (IEEE 1800-2023 §7.4, §11.4)"
                                .into(),
                        ));
                    }
                } else if matches!(lt, Ty::Unpacked { .. }) || matches!(rt, Ty::Unpacked { .. }) {
                    out.push((
                        e.span,
                        "operator cannot be applied to an unpacked array operand \
                         (IEEE 1800-2023 §7.4, §11.4)"
                            .into(),
                    ));
                } else if matches!(lt, Ty::Class(_) | Ty::Null)
                    || matches!(rt, Ty::Class(_) | Ty::Null)
                {
                    out.push((
                        e.span,
                        "operator cannot be applied to a class handle \
                         (IEEE 1800-2023 §8.4 Table 8-1)"
                            .into(),
                    ));
                }
                self.operand_errors(left, false, out);
                self.operand_errors(right, false, out);
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                self.operand_errors(condition, false, out);
                self.operand_errors(then_expr, false, out);
                self.operand_errors(else_expr, false, out);
            }
            ExprKind::Paren(x) => self.operand_errors(x, sized_sibling, out),
            ExprKind::Call(bx_call7) => {let args = &bx_call7.args;
                for a in args {
                    self.operand_errors(a, false, out);
                }
            }
            ExprKind::Index { expr, index } => {
                let base_ty = self.ty_of(expr);
                if matches!(base_ty, Ty::Chandle) {
                    out.push((
                        e.span,
                        "cannot dereference or index a chandle (IEEE 1800-2023 §8.4)".into(),
                    ));
                }
                self.check_assoc_index_type(&base_ty, index, out);
                self.operand_errors(expr, false, out);
                self.operand_errors(index, false, out);
            }
            ExprKind::MemberAccess(bx_member_access13) => {
                if bx_member_access13.scoped
                    && let ExprKind::Ident(h) = &bx_member_access13.expr.kind
                    && h.root.is_none()
                    && h.path.len() == 1
                {
                    let head = h.path[0].name.name.as_str();
                    if self.lookup_var(head).is_some()
                        && self.lookup_type(head).is_none()
                        && !self.env.classes.contains_key(head)
                        && !self.env.packages.contains_key(head)
                    {
                        out.push((
                            e.span,
                            format!(
                                "cannot use '::' scope resolution on variable '{head}' \
                                 (IEEE 1800-2023 §8.23)"
                            ),
                        ));
                    } else if let Some(ty) = self.lookup_type(head)
                        && !matches!(ty, Ty::Class(_) | Ty::Unknown)
                    {
                        out.push((
                            e.span,
                            format!(
                                "cannot use '::' scope resolution on non-class typedef '{head}' \
                                 (IEEE 1800-2023 §8.23)"
                            ),
                        ));
                    } else if let Some(ci) = self.class(head)
                        && ci.param
                        && ci.params.iter().any(|p| !p.has_default)
                        && self.cur_class.as_deref() != Some(head)
                        && self
                            .cur_class
                            .as_deref()
                            .is_none_or(|cc| self.derives(cc, head) != Some(true))
                        && (ci.params.iter().any(|p| p.name == bx_member_access13.member.name)
                            || ci.const_params.contains(&bx_member_access13.member.name))
                    {
                        out.push((
                            e.span,
                            format!(
                                "cannot access '{head}::{}' of parameterized class '{head}' \
                                 without specialization (IEEE 1800-2023 §8.25.1)",
                                bx_member_access13.member.name
                            ),
                        ));
                    }
                } else if !bx_member_access13.scoped
                    && let Some((cn, member, span)) = self.handle_member_of(e)
                    && let Some(chain) = self.class_chain_any(&cn)
                {
                    for (_, ci) in &chain {
                        if ci.props.contains_key(member) {
                            break;
                        }
                        if ci.params.iter().any(|p| p.is_type && p.name == member)
                            || ci.types.contains_key(member)
                        {
                            out.push((
                                span,
                                format!(
                                    "cannot access type parameter or typedef '{member}' through \
                                     an object handle (IEEE 1800-2023 §8.5)"
                                ),
                            ));
                            break;
                        }
                    }
                }
                if matches!(self.ty_of(&bx_member_access13.expr), Ty::Chandle) {
                    out.push((
                        e.span,
                        "cannot dereference a chandle (IEEE 1800-2023 §8.4)".into(),
                    ));
                }
                self.operand_errors(&bx_member_access13.expr, false, out);
            }
            ExprKind::Ident(h) => {
                if h.root.is_none() && h.path.len() >= 2 && h.path[1].scoped {
                    let head = h.path[0].name.name.as_str();
                    let member = h.path[1].name.name.as_str();
                    if self.lookup_var(head).is_some()
                        && self.lookup_type(head).is_none()
                        && !self.env.classes.contains_key(head)
                        && !self.env.packages.contains_key(head)
                    {
                        out.push((
                            e.span,
                            format!(
                                "cannot use '::' scope resolution on variable '{head}' \
                                 (IEEE 1800-2023 §8.23)"
                            ),
                        ));
                    } else if let Some(ty) = self.lookup_type(head)
                        && !matches!(ty, Ty::Class(_) | Ty::Unknown)
                    {
                        out.push((
                            e.span,
                            format!(
                                "cannot use '::' scope resolution on non-class typedef '{head}' \
                                 (IEEE 1800-2023 §8.23)"
                            ),
                        ));
                    } else if let Some(ci) = self.class(head)
                        && ci.param
                        && ci.params.iter().any(|p| !p.has_default)
                        && self.cur_class.as_deref() != Some(head)
                        && self
                            .cur_class
                            .as_deref()
                            .is_none_or(|cc| self.derives(cc, head) != Some(true))
                        && (ci.params.iter().any(|p| p.name == member)
                            || ci.const_params.contains(member))
                    {
                        out.push((
                            e.span,
                            format!(
                                "cannot access '{head}::{member}' of parameterized class '{head}' \
                                 without specialization (IEEE 1800-2023 §8.25.1)"
                            ),
                        ));
                    }
                } else if h.root.is_none()
                    && h.path.len() >= 2
                    && !h.path[1].scoped
                    && let Some((cn, member, span)) = self.handle_member_of(e)
                    && let Some(chain) = self.class_chain_any(&cn)
                {
                    for (_, ci) in &chain {
                        if ci.props.contains_key(member) {
                            break;
                        }
                        if ci.params.iter().any(|p| p.is_type && p.name == member)
                            || ci.types.contains_key(member)
                        {
                            out.push((
                                span,
                                format!(
                                    "cannot access type parameter or typedef '{member}' through \
                                     an object handle (IEEE 1800-2023 §8.5)"
                                ),
                            ));
                            break;
                        }
                    }
                }
                if h.root.is_none()
                    && !h.path.is_empty()
                    && (h.path.len() >= 2 || !h.path[0].selects.is_empty())
                    && matches!(self.lookup_var(&h.path[0].name.name), Some(Ty::Chandle))
                {
                    out.push((
                        e.span,
                        "cannot dereference a chandle (IEEE 1800-2023 §8.4)".into(),
                    ));
                }
                if h.root.is_none()
                    && !h.path.is_empty()
                    && h.path.iter().any(|s| !s.selects.is_empty())
                {
                    let first = &h.path[0];
                    let mut cur = if first.name.name == "this" {
                        self.cur_class
                            .as_deref()
                            .map(|c| Ty::Class(c.into()))
                            .unwrap_or(Ty::Unknown)
                    } else {
                        self.lookup_var(&first.name.name).unwrap_or(Ty::Unknown)
                    };
                    for sel in &first.selects {
                        self.check_assoc_index_type(&cur, sel, out);
                        self.operand_errors(sel, false, out);
                        cur = self.index_ty(cur, sel);
                    }
                    for seg in &h.path[1..] {
                        cur = self.member_ty(cur, &seg.name.name);
                        for sel in &seg.selects {
                            self.check_assoc_index_type(&cur, sel, out);
                            self.operand_errors(sel, false, out);
                            cur = self.index_ty(cur, sel);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// A zero-count replication, or a concatenation of only such.
    fn zero_width(&self, e: &Expression) -> bool {
        match &e.kind {
            ExprKind::Replication(bx_replication4) => { let count = &bx_replication4.count; self.eval_const(count) == Some(CVal::Int(0)) },
            ExprKind::Concatenation(xs) => !xs.is_empty() && xs.iter().all(|x| self.zero_width(x)),
            ExprKind::Paren(x) => self.zero_width(x),
            _ => false,
        }
    }

    /// §11.5.1: a part-select's bounds, and an indexed part-select's width,
    /// are constant expressions — of a packed value or fixed/dynamic unpacked
    /// array; a queue slice `q[a:b]` takes variable bounds (§7.10.1); an
    /// associative array cannot be sliced (§7.8).
    fn check_const_selects(&mut self, e: &Expression) {
        let mut found: Vec<(&Expression, &'static str)> = Vec::new();
        let mut msgs: Vec<(Span, String)> = Vec::new();
        let mut stream_ranges: HashSet<usize> = HashSet::default();
        visit_expr(e, &mut |x| {
            if let ExprKind::StreamOp(bx_stream_op) = &x.kind {let exprs = &bx_stream_op.exprs;
                for item in exprs {
                    let mut cur = item;
                    while let ExprKind::Paren(inner) = &cur.kind {
                        cur = inner;
                    }
                    if matches!(cur.kind, ExprKind::RangeSelect(_)) {
                        stream_ranges.insert(std::ptr::from_ref(cur) as usize);
                    }
                }
                return;
            }
            let ExprKind::RangeSelect(bx_range_select6) = &x.kind
            else {
                return;
            };let (expr, kind, left, right) = (&bx_range_select6.expr, &bx_range_select6.kind, &bx_range_select6.left, &bx_range_select6.right);
            let base_ty = self.ty_of(expr);
            if base_ty.is_packed_value() {
                if *kind == RangeKind::Constant {
                    found.push((left, "a part-select bound"));
                    found.push((right, "a part-select bound"));
                } else {
                    found.push((right, "an indexed part-select width"));
                }
                return;
            }
            if stream_ranges.contains(&(std::ptr::from_ref(x) as usize)) {
                return;
            }
            if let Ty::Unpacked { dims, .. } = base_ty
                && let Some(outer) = dims.first()
            {
                match outer {
                    Dim::Queue => {}
                    Dim::Assoc(_) => {
                        msgs.push((
                            x.span,
                            "a slice select cannot be applied to an associative array \
                             (IEEE 1800-2023 §7.8)"
                                .into(),
                        ));
                    }
                    Dim::Fixed { .. } | Dim::Dynamic => {
                        if *kind == RangeKind::Constant {
                            found.push((left, "an unpacked array slice bound"));
                            found.push((right, "an unpacked array slice bound"));
                            if let (Some(CVal::Int(l)), Some(CVal::Int(r))) =
                                (self.eval_const(left), self.eval_const(right))
                            {
                                match outer {
                                    Dim::Dynamic if l > r => {
                                        msgs.push((
                                            x.span,
                                            format!(
                                                "reversed slice `[{l}:{r}]` on a dynamic array is \
                                                 not allowed (IEEE 1800-2023 §7.4.6)"
                                            ),
                                        ));
                                    }
                                    Dim::Fixed { desc: Some(d), .. }
                                        if l != r && (l > r) != *d =>
                                    {
                                        msgs.push((
                                            x.span,
                                            format!(
                                                "slice `[{l}:{r}]` direction does not match \
                                                 declared array range (IEEE 1800-2023 §7.4.6)"
                                            ),
                                        ));
                                    }
                                    _ => {}
                                }
                            }
                        } else {
                            // `a[i +: 2]` (variable base, constant width) is legal per §7.4.6;
                            // variable width `a[0 +: w]` is illegal.
                            found.push((right, "an indexed array slice width"));
                        }
                    }
                }
            }
        });
        for (b, what) in found {
            self.report_nonconst(b, &|| what.to_string(), "§7.4.6, §11.5.1");
        }
        for (span, msg) in msgs {
            self.report(span, msg);
        }
    }

    /// §7.3.2: members of a tagged union cannot be assigned directly (`u.Val = 5`).
    fn check_tagged_union_member_write(&mut self, lv: &Expression) {
        match &lv.kind {
            ExprKind::Concatenation(xs) => {
                for x in xs {
                    self.check_tagged_union_member_write(x);
                }
            }
            ExprKind::Index { expr, .. } => {
                self.check_tagged_union_member_write(expr);
             },
            ExprKind::RangeSelect(bx_range_select7) => {let expr = &bx_range_select7.expr;
                self.check_tagged_union_member_write(expr);
             },
            ExprKind::Paren(expr) => {
                self.check_tagged_union_member_write(expr);
             }
            ExprKind::MemberAccess(bx_member_access21) => {let (expr, _member) = (&bx_member_access21.expr, &bx_member_access21.member);
                // §7.3.2/§11.9: a dot write into a TAGGED-union member is
                // legal when that member is the current tag and otherwise a
                // run-time error; it is NO LONGER rejected here.
                self.check_tagged_union_member_write(expr);
            }
            ExprKind::Ident(h) if h.root.is_none() && h.path.len() >= 2 => {
                let mut cur = match self.lookup_var(&h.path[0].name.name) {
                    Some(t) => t,
                    None => return,
                };
                for _ in &h.path[0].selects {
                    cur = match cur {
                        Ty::Unpacked { dims, elem } if dims.len() > 1 => Ty::Unpacked {
                            dims: dims[1..].to_vec(),
                            elem,
                        },
                        Ty::Unpacked { elem, .. } => *elem,
                        _ => break,
                    };
                }
                for seg in &h.path[1..] {
                    // §7.3.2/§11.9: a dot write into a TAGGED-union member is
                    // legal when that member is the current tag (run-time).
                    cur = self.member_ty(cur, &seg.name.name);
                    for _ in &seg.selects {
                        cur = match cur {
                            Ty::Unpacked { dims, elem } if dims.len() > 1 => Ty::Unpacked {
                                dims: dims[1..].to_vec(),
                                elem,
                            },
                            Ty::Unpacked { elem, .. } => *elem,
                            _ => break,
                        };
                    }
                }
            }
            _ => {}
        }
    }

    /// §10.3 (A.8.5): the selects of a continuous-assignment target are
    /// constant expressions (a variable target is held to this too by the
    /// reference simulator).
    fn check_cont_lvalue(&mut self, lv: &Expression) {
        let mut selects: Vec<&Expression> = Vec::new();
        let mut cur = lv;
        loop {
            match &cur.kind {
                ExprKind::Index { expr, index } => {
                    selects.push(index);
                    cur = expr;
                }
                ExprKind::RangeSelect(bx_range_select8) => {let (expr, left) = (&bx_range_select8.expr, &bx_range_select8.left);
                    selects.push(left);
                    cur = expr;
                }
                ExprKind::Ident(h) if h.root.is_none() && h.path.len() == 1 => {
                    let n = &h.path[0].name.name;
                    selects.extend(h.path[0].selects.iter());
                    let what = || format!("a select of '{n}' in a continuous assignment target");
                    for sel in selects {
                        self.report_nonconst(sel, &what, "§10.3");
                    }
                    return;
                }
                ExprKind::Concatenation(xs) => {
                    for x in xs {
                        self.check_cont_lvalue(x);
                    }
                    return;
                }
                _ => return,
            }
        }
    }

    fn walk_stmt(&mut self, s: &Statement) {
        match &s.kind {
            StatementKind::Expr(e) => {
                self.check_const_selects(e);
                self.check_struct_members(e);
                self.check_operands(e);
                self.walk_value(e, false)
            }
            StatementKind::BlockingAssign { lvalue, rvalue } => {
                let lt = self.ty_of(lvalue);
                self.walk_rhs(&lt, rvalue);
                self.check_assign(lvalue, rvalue);
            }
            StatementKind::NonblockingAssign { lvalue, rvalue, .. } => {
                let lt = self.ty_of(lvalue);
                self.walk_rhs(&lt, rvalue);
                self.check_nba_target(lvalue);
                self.check_assign(lvalue, rvalue);
            }
            StatementKind::If {
                condition,
                then_stmt,
                else_stmt,
                ..
            } => {
                self.walk_expr(condition);
                self.walk_stmt(then_stmt);
                if let Some(es) = else_stmt {
                    // §12.4.2: a unique/unique0/priority qualifier applies to
                    // the whole if-else-if chain and may not appear after any
                    // else of that chain.
                    if let StatementKind::If {
                        unique_priority: Some(up),
                        ..
                    } = &es.kind
                    {
                        let name = match up {
                            UniquePriority::Unique => "unique",
                            UniquePriority::Unique0 => "unique0",
                            UniquePriority::Priority => "priority",
                        };
                        self.report(
                            es.span,
                            format!(
                                "'{name}' cannot qualify an if that follows an else of an \
                                 if-else-if chain (IEEE 1800-2023 §12.4.2)"
                            ),
                        );
                    }
                    self.walk_stmt(es);
                }
            }
            StatementKind::Case { expr, items, .. } => {
                self.walk_expr(expr);
                let mut seen_default = false;
                for it in items {
                    // IEEE 1800-2023 §12.5: more than one default item in a
                    // case is illegal (applies to the ordinary, `inside`, and
                    // `matches` case-item forms alike).
                    if it.is_default && seen_default {
                        self.report(
                            it.span,
                            "only one default item is allowed in a case statement \
                             (IEEE 1800-2023 §12.5)"
                                .into(),
                        );
                    }
                    seen_default = seen_default || it.is_default;
                    for pattern in it.patterns.iter().chain(it.guard.iter().map(Box::as_ref)) {
                        self.check_index_side_effects(pattern);
                    }
                    if let Some(p) = &it.pattern {
                        self.check_pattern_against(expr, p, it.span);
                    }
                    self.walk_stmt(&it.stmt);
                }
            }
            StatementKind::For {
                init,
                condition,
                step,
                body,
            } => {
                self.push();
                // §12.7.1: in a for-loop initialization, either all of the
                // control variables or none of them shall be declared in the
                // loop; mixing an assignment to an existing variable with a
                // loop-local declaration is illegal.
                if init.iter().any(|i| matches!(i, ForInit::VarDecl { .. }))
                    && init.iter().any(|i| matches!(i, ForInit::Assign { .. }))
                {
                    self.report(
                        s.span,
                        "a for-loop initialization may not mix a declaration with an \
                         assignment to an existing variable (IEEE 1800-2023 §12.7.1)"
                            .into(),
                    );
                }
                for i in init {
                    match i {
                        ForInit::VarDecl {
                            data_type,
                            name,
                            init,
                        } => {
                            let t = self.declare_var(data_type, &name.name, &[]);
                            self.mark_auto(&name.name);
                            self.walk_rhs(&t, init);
                            self.check_value(&t, init, || format!("'{}'", name.name));
                        }
                        ForInit::Assign { lvalue, rvalue } => {
                            self.walk_rhs(&self.ty_of(lvalue), rvalue);
                            self.check_assign(lvalue, rvalue);
                        }
                    }
                }
                if let Some(c) = condition {
                    self.walk_expr(c);
                }
                // §12.7.1: a for-loop step may be an operator assignment, an
                // increment/decrement expression, or a function call, including
                // one to a void function. Walk each step as a statement-shaped
                // expression (value=false) so a void call is not rejected, while
                // assignments still check their RHS.
                for e in step {
                    self.walk_value(e, false);
                }
                self.walk_stmt(body);
                self.pop();
            }
            StatementKind::Foreach {
                array, vars, body, ..
            } => {
                if let Ty::Unpacked { dims, .. } = self.ty_of(array) {
                    for (dim, var) in dims.iter().zip(vars.iter()) {
                        if let (Dim::Assoc(Some(AssocKey::Wildcard)), Some(v)) = (dim, var)
                            && self.seen.insert(v.span.start as usize)
                        {
                            self.report(
                                v.span,
                                "wildcard `[*]` associative array cannot be iterated with \
                                 foreach (IEEE 1800-2023 §7.8.1)"
                                    .into(),
                            );
                        }
                    }
                }
                self.push();
                // §12.7.3: all indices are declared in one implicit scope.
                // A qualified member is distinct from the local index.
                let array_name = Self::foreach_array_root(array);
                if let ExprKind::Ident(h) = &peel_parens(array).kind
                    && h.root.is_none() && h.path.len() == 1 && h.path[0].selects.is_empty()
                    && let Some(name) = array_name
                    && let Some(&have) = self.var_binding(name).and_then(|(s, _)| s.array_rank.get(name))
                    && vars.len() > have
                {
                    self.report(array.span, format!(
                        "foreach over '{name}' names {} loop variables, but it has {have} \
                         dimension(s) (IEEE 1800-2023 §12.7.3)", vars.len()
                    ));
                }
                for v in vars.iter().flatten() {
                    if array_name == Some(v.name.as_str()) {
                        self.report(
                            v.span,
                            format!(
                                "foreach loop variable '{}' is the same identifier as the array \
                                 it iterates over (IEEE 1800-2023 §12.7.3)",
                                v.name
                            ),
                        );
                    }
                    if !self.top().foreach_indices.insert(v.name.clone()) {
                        self.report(
                            v.span,
                            format!(
                                "duplicate foreach loop variable '{}' (IEEE 1800-2023 §12.7.3)",
                                v.name
                            ),
                        );
                        continue;
                    }
                    self.declare_value(&v.name, Ty::Unknown);
                    self.mark_auto(&v.name);
                }
                let saved = std::mem::replace(&mut self.in_foreach, true);
                self.walk_stmt(body);
                self.in_foreach = saved;
                self.pop();
            }
            StatementKind::While { condition, body }
            | StatementKind::DoWhile { body, condition } => {
                self.walk_expr(condition);
                self.walk_stmt(body);
            }
            StatementKind::Repeat { count, body }
            | StatementKind::Wait { condition: count, stmt: body } => {
                self.walk_expr(count);
                self.walk_stmt(body);
            }
            StatementKind::Forever { body }
            | StatementKind::RsAction { body }
            | StatementKind::TimingControl { stmt: body, .. } => self.walk_stmt(body),
            StatementKind::Assertion(a) => {
                self.walk_expr(&a.expr);
                for action in a.action.iter().chain(&a.else_action) {
                    self.walk_stmt(action);
                }
            }
            StatementKind::WaitOrder { pass, fail, .. } => {
                for action in pass.iter().chain(fail) {
                    self.walk_stmt(action);
                }
            }
            StatementKind::SeqBlock { stmts, .. } | StatementKind::ParBlock { stmts, .. } => {
                self.push();
                for st in stmts {
                    self.walk_stmt(st);
                }
                self.pop();
            }
            StatementKind::VarDecl {
                data_type,
                declarators,
                lifetime,
            } => {
                let auto = match lifetime {
                    Some(Lifetime::Automatic) => true,
                    Some(Lifetime::Static) => false,
                    None => self.auto_ctx,
                };
                self.check_var_decl_scope_prefix(data_type);
                let t = self.resolve(data_type);
                for d in declarators {
                    self.check_const_dims(&d.name.name, data_type, &d.dimensions);
                    let vt = self.with_resolved_dims(t.clone(), &d.dimensions);
                    if let Some(init) = &d.init {
                        self.walk_rhs(&vt, init);
                        self.check_value(&vt, init, || format!("'{}'", d.name.name));
                    }
                    if *lifetime == Some(Lifetime::Static) {
                        self.declare_unsure(&d.name.name, vt);
                    } else {
                        self.declare_value(&d.name.name, vt);
                    }
                    self.record_array_rank(&d.name.name, data_type, d.dimensions.len());
                    if auto {
                        self.mark_auto(&d.name.name);
                    }
                }
            }
            StatementKind::ParamDecl {
                data_type,
                declarators,
                ..
            } => {
                let t = self.resolve(data_type);
                for d in declarators {
                    self.check_const_dims(&d.name.name, data_type, &d.dimensions);
                    let vt = self.with_resolved_dims(t.clone(), &d.dimensions);
                    if let Some(init) = &d.init {
                        self.walk_expr(init);
                        self.check_value(&vt, init, || format!("'{}'", d.name.name));
                    }
                    self.declare_unsure(&d.name.name, vt);
                }
            }
            StatementKind::Typedef(td) => self.declare_typedef(td),
            StatementKind::ProceduralContinuous(pc) => self.check_proc_continuous(pc),
            StatementKind::Return(None) => {
                // IEEE 1800-2023 §12.8: a `return` in a function that returns
                // a value shall have an expression; a bare `return` is legal
                // only in a void function (or as `return;` leaves a
                // non-returning branch of a value function — still illegal).
                if let Some(rt) = self.ret.clone()
                    && rt != Ty::Void
                    && rt != Ty::Unknown
                {
                    self.report(
                        s.span,
                        format!(
                            "return without a value in a function returning {} (IEEE 1800-2023 §12.8)",
                            rt.describe()
                        ),
                    );
                }
            }
            StatementKind::Return(Some(e)) => {
                let rt = self.ret.clone().unwrap_or(Ty::Unknown);
                self.walk_rhs(&rt, e);
                if let Some(rt) = self.ret.clone() {
                    self.check_value(&rt, e, || "the return value".to_string());
                }
            }
            StatementKind::RandCase { items } => {
                for (_, st) in items {
                    self.walk_stmt(st);
                }
            }
            _ => {}
        }
    }

    fn walk_ports(&mut self, ports: &[FunctionPort]) {
        for p in ports {
            self.check_const_dims(&p.name.name, &p.data_type, &p.dimensions);
            let t = self.declare_var(&p.data_type, &p.name.name, &p.dimensions);
            if self.auto_ctx {
                self.mark_auto(&p.name.name);
            }
            if let Some(d) = &p.default {
                self.check_value(&t, d, || format!("'{}'", p.name.name));
            }
        }
        for (i, p) in ports.iter().enumerate() {
            if inherits_port_type(ports, i) {
                self.top().vars.insert(p.name.name.clone(), Ty::Unknown);
            }
        }
    }

    /// §6.21: class methods, and subroutines of an `automatic` definition,
    /// default to automatic.
    fn subroutine_is_auto(&self, lifetime: Option<Lifetime>) -> bool {
        match lifetime {
            Some(l) => l == Lifetime::Automatic,
            None => self.cur_class.is_some() || self.default_auto,
        }
    }

    fn walk_function(&mut self, f: &FunctionDeclaration) {
        let saved_auto = self.auto_ctx;
        self.auto_ctx = self.subroutine_is_auto(f.lifetime);
        let saved_scoped = std::mem::replace(&mut self.scoped_body, !f.name.scopes.is_empty());
        self.push();
        self.check_const_dims(&f.name.name.name, &f.return_type, &[]);
        // §8.7: a constructor does not return a value, so a bare `return;`
        // (IEEE 1800-2023 §12.8) is legal in its body.
        let is_ctor = f.name.name.name == "new";
        let rt = self.resolve(&f.return_type);
        self.walk_ports(&f.ports);
        // §13.4.1: the function name is a variable of the return type.
        if !is_ctor && rt != Ty::Void {
            self.declare_value(&f.name.name.name, rt.clone());
            if self.auto_ctx {
                self.mark_auto(&f.name.name.name);
            }
        }
        let saved = self
            .ret
            .replace(if rt == Ty::Void || is_ctor { Ty::Unknown } else { rt });
        for s in &f.items {
            self.walk_stmt(s);
        }
        self.ret = saved;
        self.pop();
        self.scoped_body = saved_scoped;
        self.auto_ctx = saved_auto;
    }

    fn walk_task(&mut self, t: &TaskDeclaration) {
        let saved_auto = self.auto_ctx;
        self.auto_ctx = self.subroutine_is_auto(t.lifetime);
        let saved_scoped = std::mem::replace(&mut self.scoped_body, !t.name.scopes.is_empty());
        self.push();
        self.walk_ports(&t.ports);
        let saved = self.ret.take();
        for s in &t.items {
            self.walk_stmt(s);
        }
        self.ret = saved;
        self.pop();
        self.scoped_body = saved_scoped;
        self.auto_ctx = saved_auto;
    }

    /// §8.23 / §8.26.4: a `::` scope prefix in a variable declaration may
    /// only name a package, a real class, or a typedef of a real class (not an
    /// interface-based typedef, non-class typedef, or type parameter).
    fn check_var_decl_scope_prefix(&mut self, dt: &DataType) {
        let DataType::TypeReference { name, span, .. } = dt else {
            return;
        };
        let Some(first) = name.scopes.first() else {
            return;
        };
        let head = first.name.name.as_str();
        if head == "std"
            || head == "$unit"
            || self.env.packages.contains_key(head)
            || self.class(head).is_some()
        {
            return;
        }
        let is_non_class_typedef = self
            .lookup_type(head)
            .is_some_and(|ty| !matches!(ty, Ty::Class(_)));
        let is_type_param = self.enclosing_type_param(head);
        if (is_non_class_typedef || is_type_param) && self.seen.insert(span.start as usize) {
            self.report(
                *span,
                format!(
                    "class scope resolution '::' cannot be applied to '{head}' \
                     in a variable declaration (IEEE 1800-2023 §8.23)"
                ),
            );
        }
    }

    fn walk_class(&mut self, c: &ClassDeclaration) {
        self.push();
        self.top().generic = !c.params.is_empty();
        for p in &c.params {
            self.declare_param(p);
        }
        if let Some(base) = &c.extends {
            let args: Vec<Expression> = base
                .args
                .iter()
                .map(|p| match p {
                    xezim_core::ast::decl::ParamValue::Expr(e) => e.clone(),
                    xezim_core::ast::decl::ParamValue::Type(t) => {
                        Expression::new(ExprKind::TypeLiteral(Box::new(t.clone())), base.span)
                    }
                })
                .collect();
            self.check_class_type_args(&base.name.name, &args, false);
        }
        self.pop();
        if !c.params.is_empty() {
            return;
        }
        let name = c.name.name.as_str();
        let mut scope = Scope::default();
        match self.chain(name) {
            Some(chain) => {
                for ci in chain.iter().rev() {
                    for (n, t) in &ci.props {
                        scope.vars.insert(n.clone(), t.clone());
                        scope.nonconst.insert(n.clone());
                    }
                    for (n, s) in &ci.methods {
                        scope.subs.insert(n.clone(), Some(s.clone()));
                    }
                }
            }
            None => scope.opaque = true,
        }
        self.stack.push(Layer::Own(scope));
        for it in &c.items {
            match it {
                ClassItem::Typedef(td) => self.declare_typedef(td),
                ClassItem::Nettype(nt) => self.declare_nettype(nt),
                ClassItem::Parameter(pd) => self.declare_param(pd),
                ClassItem::Import(imp) => self.declare_import(imp),
                _ => {}
            }
        }
        let saved = self.cur_class.replace(name.to_string());
        for it in &c.items {
            match it {
                ClassItem::Property(p) => {
                    self.check_var_decl_scope_prefix(&p.data_type);
                    let t = self.resolve(&p.data_type);
                    for d in &p.declarators {
                        self.check_const_dims(&d.name.name, &p.data_type, &d.dimensions);
                        if let Some(init) = &d.init {
                            let vt = self.with_resolved_dims(t.clone(), &d.dimensions);
                            self.check_value(&vt, init, || format!("'{}'", d.name.name));
                        }
                    }
                }
                ClassItem::Method(m) => match &m.kind {
                    ClassMethodKind::Function(f) => self.walk_function(f),
                    ClassMethodKind::Task(t) => self.walk_task(t),
                    _ => {}
                },
                ClassItem::Class(inner) => self.walk_class(inner),
                _ => {}
            }
        }
        self.cur_class = saved;
        self.pop();
    }

    fn walk_items(&mut self, items: &[ModuleItem]) {
        for it in items {
            match it {
                ModuleItem::DataDeclaration(d) => {
                    self.check_var_decl_scope_prefix(&d.data_type);
                    let t = self.resolve(&d.data_type);
                    for dc in &d.declarators {
                        self.check_const_dims(&dc.name.name, &d.data_type, &dc.dimensions);
                        if let Some(init) = &dc.init {
                            let vt = self.with_resolved_dims(t.clone(), &dc.dimensions);
                            self.walk_rhs(&vt, init);
                            self.check_value(&vt, init, || format!("'{}'", dc.name.name));
                        }
                    }
                }
                ModuleItem::NetDeclaration(n) => {
                    let t = self.resolve(&n.data_type);
                    for dc in &n.declarators {
                        self.check_const_dims(&dc.name.name, &n.data_type, &dc.dimensions);
                        if let Some(init) = &dc.init {
                            let vt = self.with_resolved_dims(t.clone(), &dc.dimensions);
                            self.walk_rhs(&vt, init);
                            self.check_value(&vt, init, || format!("'{}'", dc.name.name));
                        }
                    }
                }
                ModuleItem::ContinuousAssign(ca) => {
                    for (l, r) in &ca.assignments {
                        let lt = self.ty_of(l);
                        self.walk_rhs(&lt, r);
                        self.check_cont_lvalue(l);
                        self.check_assign(l, r);
                    }
                }
                ModuleItem::PortDeclaration(pd) => {
                    for dc in &pd.declarators {
                        self.check_const_dims(&dc.name.name, &pd.data_type, &dc.dimensions);
                    }
                }
                ModuleItem::ParameterDeclaration(pd) | ModuleItem::LocalparamDeclaration(pd) => {
                    self.check_param_values(pd)
                }
                ModuleItem::AlwaysConstruct(a) => self.walk_stmt(&a.stmt),
                ModuleItem::InitialConstruct(i) => self.walk_stmt(&i.stmt),
                ModuleItem::FinalConstruct(f) => self.walk_stmt(&f.stmt),
                ModuleItem::FunctionDeclaration(f) if f.name.scopes.is_empty() => {
                    self.walk_function(f)
                }
                ModuleItem::TaskDeclaration(t) if t.name.scopes.is_empty() => self.walk_task(t),
                ModuleItem::ClassDeclaration(c) => self.walk_class(c),
                ModuleItem::TypedefDeclaration(td) if !td.forward => {
                    self.resolve(&td.data_type);
                }
                ModuleItem::GenerateRegion(g) => self.walk_block(&g.items, None),
                ModuleItem::GenerateIf(g) => {
                    let conds: Vec<Option<&Expression>> =
                        g.branches.iter().map(|(c, _)| c.as_ref()).collect();
                    let reach = match self.gen_sel {
                        Some(sel) if !conds.iter().flatten().any(|c| self.names_gen_local(c)) => {
                            sel.if_branches(&self.owner, &conds, &self.gen_reach)
                        }
                        _ => vec![self.gen_reach.clone(); conds.len()],
                    };
                    for ((_, items), reach) in g.branches.iter().zip(reach) {
                        self.walk_branch(items, reach);
                    }
                }
                ModuleItem::GenerateFor(g) => self.walk_block(&g.items, Some(&g.var)),
                ModuleItem::GenerateCase(g) => {
                    let arms: Vec<&[Expression]> =
                        g.arms.iter().map(|a| a.values.as_slice()).collect();
                    let reach = match self.gen_sel {
                        Some(sel)
                            if !self.names_gen_local(&g.selector)
                                && !arms
                                    .iter()
                                    .flat_map(|a| a.iter())
                                    .any(|v| self.names_gen_local(v)) =>
                        {
                            sel.case_arms(&self.owner, &g.selector, &arms, &self.gen_reach)
                        }
                        _ => vec![self.gen_reach.clone(); arms.len()],
                    };
                    for (arm, reach) in g.arms.iter().zip(reach) {
                        self.walk_branch(&arm.items, reach);
                    }
                }
                _ => {}
            }
        }
    }

    /// A conditional generate branch, walked only when some instance in
    /// `reach` elaborates it (§27.5), with its constructs decided for those.
    fn walk_branch(&mut self, items: &[ModuleItem], reach: GenReach) {
        if self.outside_hierarchy {
            return;
        }
        if reach.as_ref().is_some_and(|r| r.is_empty()) {
            return;
        }
        let outer = std::mem::replace(&mut self.gen_reach, reach);
        self.walk_block(items, None);
        self.gen_reach = outer;
    }

    /// Whether `e` reads a name declared inside a generate block or a genvar,
    /// whose value the elaborated tables do not hold under its bare name.
    fn names_gen_local(&self, e: &Expression) -> bool {
        let mut local = false;
        visit_expr(e, &mut |x| {
            if let ExprKind::Ident(h) = &x.kind
                && let Some(seg) = h.path.first()
            {
                let n = seg.name.name.as_str();
                local |= self.stack.iter().skip(self.body_depth).any(|l| {
                    let s = l.get();
                    s.vars.contains_key(n) || s.types.contains_key(n) || s.unsure.contains(n)
                });
            }
        });
        local
    }

    fn walk_block(&mut self, items: &[ModuleItem], genvar: Option<&str>) {
        self.gen_depth += 1;
        self.push();
        if let Some(g) = genvar {
            self.top()
                .vars
                .insert(g.to_string(), Ty::int(Some(32), true, false));
        }
        self.declare_items(items);
        self.walk_items(items);
        self.pop();
        self.gen_depth -= 1;
    }
}

/// §13.3: a subroutine port written without a data type takes the previous
/// port's type (`f(string src, dest[$])`) unless its direction is explicit, and
/// the AST does not record which; its type is left unknown.
fn inherits_port_type(ports: &[FunctionPort], i: usize) -> bool {
    i > 0
        && matches!(&ports[i].data_type, DataType::Implicit { signing: None, dimensions, .. }
            if dimensions.is_empty())
}

fn four_state(t: &Ty) -> bool {
    match &*t.flat() {
        Ty::Int { four, .. } => *four,
        _ => true,
    }
}

fn int_shape(t: &Ty) -> (Option<u64>, bool) {
    match &*t.flat() {
        Ty::Int { bits, signed, .. } => (*bits, *signed),
        _ => (None, false),
    }
}

/// The value of a constant argument over integer literals and the names
/// `names` knows, before its conversion to the type of the parameter; None
/// for any form whose value could depend on operand widths.
fn fold_arg(e: &Expression, names: &dyn Fn(&str) -> Option<i64>) -> Option<i64> {
    match &e.kind {
        ExprKind::Number(n) => {
            let NumberLiteral::Integer { size, signed, base, value, .. } = &**n else {
                return None;
            };
            let v = lit_i64(e)?;
            let bits = u64::from(size.unwrap_or(32));
            if size.is_none() && (v >= 1 << 32 || matches!(base, NumberBase::Decimal)) {
                return (!value.is_empty()).then_some(v);
            }
            cut_int(v, bits, *signed)
        }
        ExprKind::Paren(x) => fold_arg(x, names),
        ExprKind::Unary { op: UnaryOp::Minus, operand } => fold_arg(operand, names)?.checked_neg(),
        ExprKind::Binary { op, left, right } => {
            let (l, r) = (fold_arg(left, names)?, fold_arg(right, names)?);
            // A negative operand can be extended without its sign.
            let extends = |e: &Expression, v: i64| v < 0 && !plain_int(e);
            if extends(left, l) || extends(right, r) {
                return None;
            }
            let natural = l >= 0 && r >= 0;
            match op {
                BinaryOp::Add => l.checked_add(r),
                BinaryOp::Sub => l.checked_sub(r),
                BinaryOp::Mul => l.checked_mul(r),
                BinaryOp::Div if natural && r > 0 => Some(l / r),
                BinaryOp::ShiftLeft if natural && r < 31 => l.checked_mul(1 << r),
                BinaryOp::Power if natural => l.checked_pow(u32::try_from(r).ok()?),
                _ => None,
            }
        }
        ExprKind::Ident(h)
            if h.root.is_none() && h.path.len() == 1 && h.path[0].selects.is_empty() =>
        {
            names(&h.path[0].name.name)
        }
        _ => None,
    }
}

/// An expression over unsized decimal literals only, whose type is `int`.
fn plain_int(e: &Expression) -> bool {
    match &e.kind {
        ExprKind::Number(n) => matches!(
            &**n,
            NumberLiteral::Integer { size: None, base: NumberBase::Decimal, .. }
        ),
        ExprKind::Paren(x) | ExprKind::Unary { op: UnaryOp::Minus, operand: x } => plain_int(x),
        ExprKind::Binary { left, right, .. } => plain_int(left) && plain_int(right),
        _ => false,
    }
}

/// `v` converted to an integral type of `bits` bits (§6.20.2); None when it
/// is wider than this pass can hold.
fn cut_int(v: i64, bits: u64, signed: bool) -> Option<i64> {
    match bits {
        0 => None,
        1..=63 => {
            let m = 1i128 << bits;
            let c = i128::from(v).rem_euclid(m);
            i64::try_from(if signed && c >= m / 2 { c - m } else { c }).ok()
        }
        64 => Some(v),
        _ => (v >= 0).then_some(v),
    }
}

/// The names of a type written as an expression (`t`, `pkg::t`).
fn type_path(e: &Expression, out: &mut Vec<String>) -> bool {
    match &e.kind {
        ExprKind::Paren(e) => type_path(e, out),
        ExprKind::Ident(h)
            if h.root.is_none() && h.path.iter().all(|s| s.selects.is_empty()) =>
        {
            out.extend(h.path.iter().map(|s| s.name.name.clone()));
            true
        }
        ExprKind::MemberAccess(bx_member_access1) => {let (expr, member) = (&bx_member_access1.expr, &bx_member_access1.member);
            if !type_path(expr, out) {
                return false;
            }
            out.push(member.name.clone());
            true
        }
        ExprKind::TypeLiteral(dt) => {
            if let DataType::TypeReference {
                name,
                dimensions,
                type_args,
                ..
            } = &**dt
                && dimensions.is_empty()
                && type_args.is_empty()
                && !name.has_specialized_scope()
            {
                out.extend(name.scopes.iter().map(|s| s.name.name.clone()));
                out.push(name.name.name.clone());
                return true;
            }
            false
        }
        _ => false,
    }
}

/// The arguments of a specialization in an expression, of which the parser
/// keeps the text.
fn parse_spec_args(text: &str) -> Option<Vec<Expression>> {
    let src = format!("typedef c #({text}) t;");
    let mut parser = sv_parser::parse::Parser::new(crate::lexer::Lexer::new(&src).tokenize());
    let parsed = parser.parse_source_text();
    if parser.has_errors() {
        return None;
    }
    match parsed.descriptions.into_iter().next()? {
        crate::ast::Description::TypedefDecl(td) => match td.data_type {
            DataType::TypeReference { type_args, .. } => Some(type_args),
            _ => None,
        },
        _ => None,
    }
}

/// The signature of an integral type (§6.22.1: `int` and `bit signed
/// [31:0]` match). The bounds of a range are not compared, only its width.
fn integral_sig(bits: Option<u64>, signed: bool, four: bool) -> String {
    match (bits, signed, four) {
        (Some(8), true, false) => "byte".into(),
        (Some(16), true, false) => "shortint".into(),
        (Some(32), true, false) => "int".into(),
        (Some(64), true, false) => "longint".into(),
        (Some(32), true, true) => "integer".into(),
        (Some(_), ..) => Ty::int(bits, signed, four).describe(),
        (None, ..) => format!("{} [?]", type_head(&integral_sig(Some(2), signed, four))),
    }
}

/// The kind of type a signature names, without its size or its arguments.
fn type_head(sig: &str) -> &str {
    let base = class_base(sig);
    match sig {
        "byte" | "shortint" | "int" | "longint" => "bit signed",
        "integer" => "logic signed",
        _ => sig.find(" [").filter(|&i| i < base.len()).map_or(base, |i| &sig[..i]),
    }
}

/// A signature as a message shows it.
fn readable_sig(sig: &str) -> String {
    let mut out = String::new();
    let mut key = false;
    for c in sig.chars() {
        key = c == '@' || key && (c.is_alphanumeric() || matches!(c, '_' | '$'));
        if !key && c != '~' {
            out.push(c);
        }
    }
    out
}

/// The comma-separated arguments of a specialization signature.
fn split_sig(sig: &str) -> Vec<&str> {
    let (mut out, mut start, mut depth) = (Vec::new(), 0, 0i32);
    let (mut in_string, mut prev) = (false, ' ');
    for (i, c) in sig.char_indices() {
        match c {
            '"' if prev != '\\' => in_string = !in_string,
            '<' | '(' if !in_string => depth += 1,
            '>' | ')' if !in_string => depth -= 1,
            ',' if !in_string && depth == 0 => {
                out.push(&sig[start..i]);
                start = i + 1;
            }
            _ => {}
        }
        prev = c;
    }
    out.push(&sig[start..]);
    out
}

/// Whether two signatures of one class (`class_spec_sig`) name the same
/// specialization: Some(false) only when an argument certainly differs.
fn same_spec(a: &str, b: &str) -> Option<bool> {
    let (a, b) = (split_sig(a), split_sig(b));
    if a.len() != b.len() {
        return None;
    }
    let mut all = Some(true);
    for (x, y) in a.into_iter().zip(b) {
        let unknown = |s: &str| !s.starts_with('"') && class_base(s).contains('?');
        let head = |s| Some(type_head(s)).filter(|h| !h.contains('?'));
        let same = if unknown(x) || unknown(y) {
            // `bit [?]` is no `string`.
            match (x, y) {
                (x, y) if x.starts_with('"') || y.starts_with('"') => None,
                (x, y) => head(x).zip(head(y)).filter(|(m, n)| m != n).map(|_| false),
            }
        } else if x.starts_with('~') || y.starts_with('~') {
            // The types are unknown; the values are not.
            let value = |s: &str| {
                let s = s.trim_start_matches('~');
                s.rsplit_once('\'').map_or(s, |(_, v)| v).parse::<i64>().ok()
            };
            match (value(x), value(y)) {
                (Some(m), Some(n)) if m != n => Some(false),
                _ => None,
            }
        } else if x == y && (x.starts_with('"') || !x.contains(['?', '~'])) {
            Some(true)
        } else if !x.starts_with('"') && !y.starts_with('"') && class_base(x) == class_base(y) {
            match (class_tag_sig(x), class_tag_sig(y)) {
                (Some(m), Some(n)) => same_spec(m, n),
                _ => None,
            }
        } else {
            Some(false)
        };
        match same {
            Some(false) => return Some(false),
            None => all = None,
            Some(true) => {}
        }
    }
    all
}

impl Ck<'_> {
    /// §6.22.2 type equivalence of array elements: Some(false) only when the two
    /// types are definitely not equivalent.
    fn equivalent(&self, a: &Ty, b: &Ty) -> Option<bool> {
        if matches!(a, Ty::Unknown | Ty::Handle) || matches!(b, Ty::Unknown | Ty::Handle) {
            return None;
        }
        match (&*a.flat(), &*b.flat()) {
            (
                Ty::Int {
                    bits: ab,
                    signed: asg,
                    four: af,
                    ..
                },
                Ty::Int {
                    bits: bb,
                    signed: bsg,
                    four: bf,
                    ..
                },
            ) => {
                if asg != bsg || af != bf {
                    return Some(false);
                }
                match (ab, bb) {
                    (Some(x), Some(y)) => Some(x == y),
                    _ => None,
                }
            }
            (Ty::Real { short: x }, Ty::Real { short: y }) => Some(x == y),
            (Ty::Real { .. }, Ty::Int { .. }) | (Ty::Int { .. }, Ty::Real { .. }) => Some(false),
            (Ty::Str, Ty::Str) => Some(true),
            (Ty::Str, Ty::Int { .. } | Ty::Real { .. })
            | (Ty::Int { .. } | Ty::Real { .. }, Ty::Str) => Some(false),
            (Ty::Enum { key: x, .. }, Ty::Enum { key: y, .. }) => Some(x == y),
            (Ty::Struct(x), Ty::Struct(y)) if !x.packed && !y.packed => Some(x.key == y.key),
            (Ty::Struct(x), Ty::Struct(y)) if x.packed != y.packed => Some(false),
            (Ty::Class(x), Ty::Class(y)) => {
                if !same_class_base(x, y, self.env.class_names) {
                    return Some(false);
                }
                if class_tag_sig(x) == class_tag_sig(y) {
                    return Some(true);
                }
                self.same_spec_of(x, y)
            }
            (Ty::Class(_), _) | (_, Ty::Class(_)) => Some(false),
            _ => None,
        }
    }
}

fn ty_has_untagged_union(t: &Ty) -> bool {
    match t {
        Ty::Struct(s) => s.has_untagged_union,
        Ty::Unpacked { elem, .. } => ty_has_untagged_union(elem),
        _ => false,
    }
}

impl Ck<'_> {
    fn ty_contains_real(t: &Ty) -> bool {
        match t {
            Ty::Real { .. } => true,
            Ty::Struct(s) => s.members.iter().any(|(_, mt)| Self::ty_contains_real(mt)),
            Ty::Unpacked { elem, .. } => Self::ty_contains_real(elem),
            _ => false,
        }
    }

    fn struct_has_real_member(t: &Ty) -> bool {
        match t {
            Ty::Struct(s) => s.members.iter().any(|(_, mt)| Self::ty_contains_real(mt)),
            _ => false,
        }
    }

    fn check_assoc_index_type(
        &self,
        base_ty: &Ty,
        index: &Expression,
        out: &mut Vec<(Span, String)>,
    ) {
        let Ty::Unpacked { dims, .. } = base_ty else {
            return;
        };
        let Some(Dim::Assoc(Some(key_kind))) = dims.first() else {
            return;
        };
        if matches!(index.kind, ExprKind::Range(..)) {
            return;
        }
        let idx_ty = self.ty_of(index);
        let is_str_lit = matches!(peel_parens(index).kind, ExprKind::StringLiteral(_));
        match key_kind {
            AssocKey::Wildcard => {
                if !is_str_lit && matches!(idx_ty, Ty::Real { .. } | Ty::Str) {
                    out.push((
                        index.span,
                        format!(
                            "wildcard `[*]` associative array requires an integral index, not {} \
                             (IEEE 1800-2023 §7.8.1)",
                            idx_ty.describe()
                        ),
                    ));
                }
            }
            AssocKey::Int { .. } => {
                if !is_str_lit && matches!(idx_ty, Ty::Real { .. } | Ty::Str) {
                    out.push((
                        index.span,
                        format!(
                            "integral associative array index cannot be {} \
                             (IEEE 1800-2023 §7.8.4)",
                            idx_ty.describe()
                        ),
                    ));
                }
            }
            AssocKey::Str => {
                if !is_str_lit
                    && matches!(
                        idx_ty,
                        Ty::Int { .. } | Ty::PackedArray { .. } | Ty::Real { .. } | Ty::Enum { .. }
                    )
                {
                    out.push((
                        index.span,
                        format!(
                            "string-keyed associative array cannot be indexed with {} \
                             (IEEE 1800-2023 §7.8.2)",
                            idx_ty.describe()
                        ),
                    ));
                }
            }
            _ => {}
        }
    }

    /// `C::new`, `C::new(args)`, `pkg::C::new`, `C#(T)::new`: the class it constructs.
    fn typed_new_class(&self, e: &Expression) -> Option<String> {
        let mut m = match &e.kind {
            ExprKind::Call(bx_call8) => { let func = &bx_call8.func; func.as_ref() },
            _ => e,
        };
        while let ExprKind::Specialization(bx_specialization1) = &m.kind {let base = &bx_specialization1.base;
            m = base.as_ref();
        }
        let ExprKind::MemberAccess(bx_member_access22) = &m.kind else {
            return None;
        };let (expr, member) = (&bx_member_access22.expr, &bx_member_access22.member);
        if member.name != "new" {
            return None;
        }
        let mut recv = expr.as_ref();
        while let ExprKind::Specialization(bx_specialization2) = &recv.kind {let base = &bx_specialization2.base;
            recv = base.as_ref();
        }
        match &recv.kind {
            ExprKind::Ident(h)
                if h.root.is_none() && h.path.iter().all(|s| s.selects.is_empty()) =>
            {
                match h.path.as_slice() {
                    [seg] => Some(seg.name.name.clone()),
                    [pkg, cls] if self.env.packages.contains_key(&pkg.name.name) => {
                        Some(format!("{}::{}", pkg.name.name, cls.name.name))
                    }
                    _ => None,
                }
            }
            ExprKind::MemberAccess(bx_member_access23) => { let (pkg, cls) = (&bx_member_access23.expr, &bx_member_access23.member); match &pkg.kind {
                ExprKind::Ident(ph)
                    if ph.root.is_none()
                        && ph.path.len() == 1
                        && ph.path[0].selects.is_empty()
                        && self.env.packages.contains_key(&ph.path[0].name.name) =>
                {
                    Some(format!("{}::{}", ph.path[0].name.name, cls.name))
                }
                _ => None,
            } },
            _ => None,
        }
    }
}

fn ty_has_dynamic_or_handle(t: &Ty) -> bool {
    match t {
        Ty::Str | Ty::Chandle | Ty::Event | Ty::Class(_) => true,
        Ty::Struct(s) => s.has_dynamic_or_handle,
        Ty::Unpacked { dims, elem } => {
            dims.iter()
                .any(|d| matches!(d, Dim::Dynamic | Dim::Queue | Dim::Assoc(_)))
                || ty_has_dynamic_or_handle(elem)
        }
        _ => false,
    }
}

fn ty_packed_bits(t: &Ty) -> Option<u64> {
    match t {
        Ty::Int { bits, .. } | Ty::PackedArray { bits, .. } => *bits,
        Ty::Enum { bits, .. } => *bits,
        Ty::Struct(s) if s.packed => s.packed_bits,
        Ty::Void => Some(0),
        _ => None,
    }
}

fn is_new_call(e: &Expression) -> bool {
    let id = match &e.kind {
        ExprKind::Call(bx_call9) => { let func = &bx_call9.func; func },
        _ => e,
    };
    matches!(&id.kind, ExprKind::Ident(h)
        if h.root.is_none() && h.path.len() == 1 && h.path[0].selects.is_empty()
            && h.path[0].name.name == "new")
}

/// `e` without enclosing parentheses.
fn peel_parens(mut e: &Expression) -> &Expression {
    while let ExprKind::Paren(inner) = &e.kind {
        e = inner;
    }
    e
}

fn expr_name(e: &Expression) -> String {
    match &e.kind {
        ExprKind::Ident(h) => h
            .path
            .iter()
            .map(|s| {
                if s.selects.is_empty() {
                    s.name.name.clone()
                } else {
                    format!("{}[..]", s.name.name)
                }
            })
            .collect::<Vec<_>>()
            .join("."),
        ExprKind::Index { expr, .. } => {
            format!("{}[..]", expr_name(expr))
         },
            ExprKind::RangeSelect(bx_range_select9) => {let expr = &bx_range_select9.expr;
            format!("{}[..]", expr_name(expr))
         }
        ExprKind::MemberAccess(bx_member_access24) => { let (expr, member) = (&bx_member_access24.expr, &bx_member_access24.member); format!("{}.{}", expr_name(expr), member.name) },
        ExprKind::Paren(x) => expr_name(x),
        _ => "target".into(),
    }
}

fn dpi_name(d: &xezim_core::ast::decl::DPIImport) -> Option<String> {
    use xezim_core::ast::decl::DPIProto;
    Some(match &d.proto {
        DPIProto::Function(f) => f.name.name.name.clone(),
        DPIProto::Task(t) => t.name.name.name.clone(),
    })
}

/// Run the checks over every definition; returns the error messages.
pub fn check(defs: &[&SourceDefinition], elab: &ElaboratedModule) -> Vec<String> {
    check_with_selection(defs, elab, &GenerateSelection::new(elab))
}

pub(crate) fn check_with_selection(
    defs: &[&SourceDefinition],
    elab: &ElaboratedModule,
    gen_sel: &GenerateSelection<'_>,
) -> Vec<String> {
    // Phase 0: class names (a name declared twice is ambiguous and ignored).
    let mut class_names: HashMap<String, usize> = HashMap::default();
    fn count_items(items: &[ModuleItem], out: &mut HashMap<String, usize>) {
        for it in items {
            match it {
                ModuleItem::ClassDeclaration(c) => count_class(c, out),
                ModuleItem::GenerateRegion(g) => count_items(&g.items, out),
                ModuleItem::GenerateIf(g) => {
                    g.branches.iter().for_each(|(_, i)| count_items(i, out))
                }
                ModuleItem::GenerateFor(g) => count_items(&g.items, out),
                ModuleItem::GenerateCase(g) => {
                    g.arms.iter().for_each(|a| count_items(&a.items, out))
                }
                _ => {}
            }
        }
    }
    fn count_class(c: &ClassDeclaration, out: &mut HashMap<String, usize>) {
        *out.entry(c.name.name.clone()).or_default() += 1;
        for it in &c.items {
            if let ClassItem::Class(inner) = it {
                count_class(inner, out);
            }
        }
    }
    for d in defs {
        match d {
            SourceDefinition::Module(m) => count_items(&m.items, &mut class_names),
            SourceDefinition::Interface(m) => count_items(&m.items, &mut class_names),
            SourceDefinition::Program(m) => count_items(&m.items, &mut class_names),
            SourceDefinition::Class(c) => count_class(c, &mut class_names),
            SourceDefinition::Package(p) => {
                for it in &p.items {
                    if let PackageItem::Class(c) = it {
                        count_class(c, &mut class_names);
                    }
                }
            }
            _ => {}
        }
    }

    let pkg_members: HashMap<String, Option<HashSet<String>>> = defs
        .iter()
        .filter_map(|d| match d {
            SourceDefinition::Package(p) => {
                Some((p.name.name.clone(), package_member_names(&p.items)))
            }
            _ => None,
        })
        .collect();

    // Twice, so a type that names a specialization reads its arguments by the
    // parameters of the class, wherever that is declared (§8.25).
    let mut types = declared_types(defs, elab, &class_names, &pkg_members, &HashMap::default());
    if types.classes.values().flatten().any(|c| !c.params.is_empty()) {
        types = declared_types(defs, elab, &class_names, &pkg_members, &types.classes);
    }
    check_bodies(defs, elab, gen_sel, &class_names, &pkg_members, &types)
}

/// The types and classes that the definitions declare.
struct DeclaredTypes {
    unit: Scope,
    packages: HashMap<String, Scope>,
    classes: HashMap<String, Option<Rc<ClassInfo>>>,
}

/// Collect them. `params` holds the classes of an earlier call, for their
/// parameter lists.
fn declared_types(
    defs: &[&SourceDefinition],
    elab: &ElaboratedModule,
    class_names: &HashMap<String, usize>,
    pkg_members: &HashMap<String, Option<HashSet<String>>>,
    params: &HashMap<String, Option<Rc<ClassInfo>>>,
) -> DeclaredTypes {
    // Phase 1: package scopes (twice, so a package sees the ones it imports).
    let no_classes: HashMap<String, Option<Rc<ClassInfo>>> = HashMap::default();
    let empty_pkgs: HashMap<String, Scope> = HashMap::default();
    let unit = {
        let env = Env {
            class_names,
            packages: &empty_pkgs,
            unit: None,
            classes: &no_classes,
            params,
            pkg_members,
        };
        let mut ck = Ck::new(env, elab, "");
        ck.push();
        // The definitions come in no particular order, so a typedef can
        // precede one it is built from (`typedef struct packed { e_t m; }
        // s_t;` before `e_t`): declare them again until nothing changes.
        let typedefs: Vec<&TypedefDeclaration> = defs
            .iter()
            .filter_map(|d| match d {
                SourceDefinition::Typedef(td) => Some(&**td),
                _ => None,
            })
            .collect();
        for _ in 0..=typedefs.len() {
            let before = ck.top().types.clone();
            for td in &typedefs {
                ck.declare_typedef(td);
            }
            if ck.top().types == before {
                break;
            }
        }
        ck.pop()
    };
    let mut packages: HashMap<String, Scope> = HashMap::default();
    let mut need_second_pass: HashSet<&str> = HashSet::default();
    {
        let mut next: HashMap<String, Scope> = HashMap::default();
        for d in defs {
            if let SourceDefinition::Package(p) = d {
                let env = Env {
                    class_names,
                    packages: &packages,
                    unit: Some(&unit),
                    classes: &no_classes,
                    params,
                    pkg_members,
                };
                let mut ck = Ck::new(env, elab, &p.name.name);
                ck.push();
                declare_package_items(&mut ck, &p.items);
                if ck.read_packages.get() {
                    need_second_pass.insert(p.name.name.as_str());
                }
                next.insert(p.name.name.clone(), ck.pop());
            }
        }
        packages = next;
    }
    if !need_second_pass.is_empty() {
        let mut updated: Vec<(String, Scope)> = Vec::with_capacity(need_second_pass.len());
        for d in defs {
            if let SourceDefinition::Package(p) = d
                && need_second_pass.contains(p.name.name.as_str())
            {
                let env = Env {
                    class_names,
                    packages: &packages,
                    unit: Some(&unit),
                    classes: &no_classes,
                    params,
                    pkg_members,
                };
                let mut ck = Ck::new(env, elab, &p.name.name);
                ck.push();
                declare_package_items(&mut ck, &p.items);
                updated.push((p.name.name.clone(), ck.pop()));
            }
        }
        for (name, scope) in updated {
            packages.insert(name, scope);
        }
    }

    // Phase 2: class declarations, resolved in the scope that declares them.
    let mut classes: HashMap<String, Option<Rc<ClassInfo>>> = HashMap::default();
    if !class_names.is_empty() {
        fn items_have_class(items: &[ModuleItem]) -> bool {
            items.iter().any(|it| match it {
                ModuleItem::ClassDeclaration(_) => true,
                ModuleItem::GenerateRegion(g) => items_have_class(&g.items),
                ModuleItem::GenerateIf(g) => g.branches.iter().any(|(_, i)| items_have_class(i)),
                ModuleItem::GenerateFor(g) => items_have_class(&g.items),
                ModuleItem::GenerateCase(g) => g.arms.iter().any(|a| items_have_class(&a.items)),
                _ => false,
            })
        }
        let env = || Env {
            class_names,
            packages: &packages,
            unit: Some(&unit),
            classes: &no_classes,
            params,
            pkg_members,
        };
        let mut found: Vec<(String, ClassInfo)> = Vec::new();
        for d in defs {
            match d {
                SourceDefinition::Module(m) => {
                    if !items_have_class(&m.items) {
                        continue;
                    }
                    let mut ck = Ck::new(env(), elab, &m.name.name);
                    ck.push();
                    for p in &m.params {
                        ck.declare_param(p);
                    }
                    ck.declare_items(&m.items);
                    class_infos_items(&mut ck, &m.items, &mut found);
                }
                SourceDefinition::Interface(m) => {
                    if !items_have_class(&m.items) {
                        continue;
                    }
                    let mut ck = Ck::new(env(), elab, &m.name.name);
                    ck.push();
                    for p in &m.params {
                        ck.declare_param(p);
                    }
                    ck.declare_items(&m.items);
                    class_infos_items(&mut ck, &m.items, &mut found);
                }
                SourceDefinition::Program(m) => {
                    if !items_have_class(&m.items) {
                        continue;
                    }
                    let mut ck = Ck::new(env(), elab, &m.name.name);
                    ck.push();
                    for p in &m.params {
                        ck.declare_param(p);
                    }
                    ck.declare_items(&m.items);
                    class_infos_items(&mut ck, &m.items, &mut found);
                }
                SourceDefinition::Package(p) => {
                    if !p.items.iter().any(|it| matches!(it, PackageItem::Class(_))) {
                        continue;
                    }
                    let mut ck = Ck::new(env(), elab, &p.name.name);
                    let has_imports = p.items.iter().any(|it| matches!(it, PackageItem::Import(_)));
                    if !has_imports && let Some(ps) = packages.get(&p.name.name) {
                        ck.stack.push(Layer::Shared(ps));
                    } else {
                        ck.push();
                        declare_package_items(&mut ck, &p.items);
                    }
                    for it in &p.items {
                        if let PackageItem::Class(c) = it {
                            let first = found.len();
                            class_info_rec(&mut ck, c, &mut found);
                            let qualified = if c.name.name.contains("::") {
                                c.name.name.clone()
                            } else {
                                format!("{}::{}", p.name.name, c.name.name)
                            };
                            found.push((qualified, found[first].1.clone()));
                        }
                    }
                }
                SourceDefinition::Class(c) => {
                    let mut ck = Ck::new(env(), elab, &c.name.name);
                    class_info_rec(&mut ck, c, &mut found);
                }
                _ => {}
            }
        }
        for (n, ci) in found {
            if n.contains("::") || class_names.get(&n) == Some(&1) {
                classes.insert(n, Some(Rc::new(ci)));
            }
        }
    }

    DeclaredTypes { unit, packages, classes }
}

fn check_bodies(
    defs: &[&SourceDefinition],
    elab: &ElaboratedModule,
    gen_sel: &GenerateSelection<'_>,
    class_names: &HashMap<String, usize>,
    pkg_members: &HashMap<String, Option<HashSet<String>>>,
    types: &DeclaredTypes,
) -> Vec<String> {
    let DeclaredTypes { unit, packages, classes } = types;
    // Modules something instantiates (their parameters may be overridden).
    let mut instantiated: HashSet<String> = HashSet::default();
    fn instances(items: &[ModuleItem], out: &mut HashSet<String>) {
        for it in items {
            match it {
                ModuleItem::ModuleInstantiation(mi) => {
                    out.insert(mi.module_name.name.clone());
                }
                ModuleItem::GenerateRegion(g) => instances(&g.items, out),
                ModuleItem::GenerateIf(g) => g.branches.iter().for_each(|(_, i)| instances(i, out)),
                ModuleItem::GenerateFor(g) => instances(&g.items, out),
                ModuleItem::GenerateCase(g) => g.arms.iter().for_each(|a| instances(&a.items, out)),
                _ => {}
            }
        }
    }
    for d in defs {
        match d {
            SourceDefinition::Module(m) => instances(&m.items, &mut instantiated),
            SourceDefinition::Interface(m) => instances(&m.items, &mut instantiated),
            SourceDefinition::Program(m) => instances(&m.items, &mut instantiated),
            _ => {}
        }
    }

    // Module definitions the elaborated design actually reaches. §23
    // elaboration starts at the top and walks instantiations, so a definition
    // nothing reaches contributes no instance. Its parameter DEFAULTS are
    // placeholders an instantiation would have supplied, and const-folding
    // them invents errors no reference tool reports: issue #238's
    // `parameter W = 0` feeding `{{(W - 1){1'b0}}}` read as a replication
    // count of -1 and failed the run, while the module was never instantiated.
    // The negative-default arm in `declare_param` already covers a parameter
    // that is ITSELF negative; this covers a default that only becomes
    // invalid once an expression uses it.
    let mut inst_graph: HashMap<String, HashSet<String>> = HashMap::default();
    for d in defs {
        let (name, items) = match d {
            SourceDefinition::Module(m) => (&m.name.name, &m.items),
            SourceDefinition::Interface(m) => (&m.name.name, &m.items),
            SourceDefinition::Program(m) => (&m.name.name, &m.items),
            _ => continue,
        };
        let entry = inst_graph.entry(name.clone()).or_default();
        let mut kids: HashSet<String> = HashSet::default();
        instances(items, &mut kids);
        entry.extend(kids);
    }
    let mut reached: HashSet<String> = HashSet::default();
    let mut stack = vec![elab.name.clone()];
    while let Some(n) = stack.pop() {
        if !reached.insert(n.clone()) {
            continue;
        }
        if let Some(kids) = inst_graph.get(&n) {
            stack.extend(kids.iter().cloned());
        }
    }
    // Only trust the walk when the top itself is one of these definitions.
    // Elaborating something that is not a plain module definition would
    // otherwise leave `reached` empty and silence every parameter-dependent
    // check in the design, so fall back to the old predicate instead.
    let reach_known = inst_graph.contains_key(&elab.name);
    let params_fixed_for =
        |n: &String| !instantiated.contains(n) && (!reach_known || reached.contains(n));
    // §23.3.1, §27.5: a definition the selected top does not reach is not
    // elaborated, so none of its conditional generate branches is either;
    // one may hold code that is legal only under the overrides of an
    // instantiation outside the hierarchy (or under none at all).
    let outside_hierarchy = |n: &String| reach_known && !reached.contains(n);

    // Phase 3: walk every body.
    let mut errs = Vec::new();
    let env = || Env {
        class_names,
        packages,
        unit: Some(unit),
        classes,
        params: classes,
        pkg_members,
    };
    for d in defs {
        let mut ck;
        match d {
            SourceDefinition::Module(m) => {
                ck = Ck::new(env(), elab, &m.name.name);
                ck.default_auto = m.lifetime == Some(Lifetime::Automatic);
                ck.params_fixed = params_fixed_for(&m.name.name);
                ck.outside_hierarchy = outside_hierarchy(&m.name.name);
                ck.push();
                for p in &m.params {
                    ck.declare_param(p);
                }
                ck.declare_ansi_ports(&m.ports);
                ck.declare_items(&m.items);
                ck.check_ansi_port_dims(&m.ports);
                for p in &m.params {
                    ck.check_param_values(p);
                }
                ck.gen_sel = Some(gen_sel);
                ck.body_depth = ck.stack.len();
                ck.walk_items(&m.items);
            }
            SourceDefinition::Interface(m) => {
                ck = Ck::new(env(), elab, &m.name.name);
                ck.default_auto = m.lifetime == Some(Lifetime::Automatic);
                ck.params_fixed = params_fixed_for(&m.name.name);
                ck.outside_hierarchy = outside_hierarchy(&m.name.name);
                ck.push();
                for p in &m.params {
                    ck.declare_param(p);
                }
                ck.declare_ansi_ports(&m.ports);
                ck.declare_items(&m.items);
                ck.check_ansi_port_dims(&m.ports);
                for p in &m.params {
                    ck.check_param_values(p);
                }
                ck.gen_sel = Some(gen_sel);
                ck.body_depth = ck.stack.len();
                ck.walk_items(&m.items);
            }
            SourceDefinition::Program(m) => {
                ck = Ck::new(env(), elab, &m.name.name);
                ck.default_auto = m.lifetime == Some(Lifetime::Automatic);
                ck.params_fixed = params_fixed_for(&m.name.name);
                ck.outside_hierarchy = outside_hierarchy(&m.name.name);
                ck.push();
                for p in &m.params {
                    ck.declare_param(p);
                }
                ck.declare_ansi_ports(&m.ports);
                ck.declare_items(&m.items);
                ck.check_ansi_port_dims(&m.ports);
                for p in &m.params {
                    ck.check_param_values(p);
                }
                ck.gen_sel = Some(gen_sel);
                ck.body_depth = ck.stack.len();
                ck.walk_items(&m.items);
            }
            SourceDefinition::Package(p) => {
                ck = Ck::new(env(), elab, &p.name.name);
                check_package_exports(&mut ck, &p.items);
                ck.default_auto = p.lifetime == Some(Lifetime::Automatic);
                ck.push();
                declare_package_items(&mut ck, &p.items);
                for it in &p.items {
                    match it {
                        PackageItem::Function(f) if f.name.scopes.is_empty() => ck.walk_function(f),
                        PackageItem::Task(t) if t.name.scopes.is_empty() => ck.walk_task(t),
                        PackageItem::Class(c) => ck.walk_class(c),
                        _ => {}
                    }
                }
            }
            SourceDefinition::Class(c) => {
                ck = Ck::new(env(), elab, &c.name.name);
                ck.walk_class(c);
            }
            SourceDefinition::Typedef(td) => {
                ck = Ck::new(env(), elab, &td.name.name);
                ck.push();
                ck.declare_typedef(td);
            }
            _ => continue,
        }
        errs.append(&mut ck.errs);
    }
    errs
}

fn declare_package_items(ck: &mut Ck<'_>, items: &[PackageItem]) {
    for it in items {
        match it {
            PackageItem::Class(c) => {
                // §6.22.1, §26.3: a bare class name in a package signature
                // denotes the same nominal type as pkg::Class at a call site.
                let name = &c.name.name;
                let (leaf, qualified) = if let Some((_, leaf)) = name.rsplit_once("::") {
                    (leaf, name.clone())
                } else {
                    (name.as_str(), format!("{}::{name}", ck.owner))
                };
                ck.top().types.insert(leaf.to_string(), Ty::Class(qualified.into()));
            }
            PackageItem::Typedef(td) => ck.declare_typedef(td),
            PackageItem::Nettype(nt) => ck.declare_nettype(nt),
            PackageItem::Parameter(pd) => {
                // §6.20.4: in a package `parameter` is a synonym for
                // `localparam`; nothing overrides it, so its value is fixed.
                let saved = ck.params_fixed;
                ck.params_fixed = true;
                ck.declare_param(pd);
                ck.params_fixed = saved;
            }
            PackageItem::Import(imp) => ck.declare_import(imp),
            PackageItem::Data(d) => {
                let t = ck.resolve(&d.data_type);
                for dc in &d.declarators {
                    let vt = with_dims(t.clone(), &dc.dimensions);
                    ck.declare_value(&dc.name.name, vt);
                }
            }
            PackageItem::Function(f) if f.name.scopes.is_empty() => {
                let s = ck.sig_of_function(f);
                ck.top().subs.insert(f.name.name.name.clone(), Some(s));
            }
            PackageItem::Task(t) if t.name.scopes.is_empty() => {
                let s = ck.sig_of_task(t);
                ck.top().subs.insert(t.name.name.name.clone(), Some(s));
            }
            PackageItem::DPIImport(d) => {
                if let Some(n) = dpi_name(d) {
                    ck.top().subs.insert(n, None);
                }
            }
            _ => {}
        }
    }
}

fn class_info_rec(ck: &mut Ck<'_>, c: &ClassDeclaration, out: &mut Vec<(String, ClassInfo)>) {
    let ci = ck.class_info(c);
    out.push((c.name.name.clone(), ci));
    for it in &c.items {
        if let ClassItem::Class(inner) = it {
            class_info_rec(ck, inner, out);
        }
    }
}

fn class_infos_items(ck: &mut Ck<'_>, items: &[ModuleItem], out: &mut Vec<(String, ClassInfo)>) {
    for it in items {
        match it {
            ModuleItem::ClassDeclaration(c) => class_info_rec(ck, c, out),
            ModuleItem::GenerateRegion(g) => class_infos_items(ck, &g.items, out),
            ModuleItem::GenerateIf(g) => {
                for (_, items) in &g.branches {
                    class_infos_items(ck, items, out);
                }
            }
            ModuleItem::GenerateFor(g) => class_infos_items(ck, &g.items, out),
            ModuleItem::GenerateCase(g) => {
                for a in &g.arms {
                    class_infos_items(ck, &a.items, out);
                }
            }
            _ => {}
        }
    }
}

/// Every name package items declare (None when the package re-exports or
/// holds an item this pass does not model).
fn package_member_names(items: &[PackageItem]) -> Option<HashSet<String>> {
    let mut out = HashSet::default();
    let mut ranged = false;
    let mut enum_members = |dt: &DataType, out: &mut HashSet<String>| {
        if let DataType::Enum(et) = dt {
            // `A[3]` declares A0..A2; not modeled here.
            ranged |= et.members.iter().any(|m| m.range.is_some());
            out.extend(et.members.iter().map(|m| m.name.name.clone()));
        }
    };
    for it in items {
        match it {
            PackageItem::Parameter(pd) => match &pd.kind {
                ParameterKind::Data {
                    data_type,
                    assignments,
                } => {
                    enum_members(data_type, &mut out);
                    out.extend(assignments.iter().map(|a| a.name.name.clone()));
                }
                ParameterKind::Type { assignments } => {
                    out.extend(assignments.iter().map(|a| a.name.name.clone()))
                }
            },
            PackageItem::Typedef(td) => {
                out.insert(td.name.name.clone());
                enum_members(&td.data_type, &mut out);
            }
            PackageItem::Function(f) => {
                out.insert(f.name.name.name.clone());
            }
            PackageItem::Task(t) => {
                out.insert(t.name.name.name.clone());
            }
            PackageItem::Data(d) => {
                enum_members(&d.data_type, &mut out);
                out.extend(d.declarators.iter().map(|dc| dc.name.name.clone()));
            }
            PackageItem::Net(d) => {
                enum_members(&d.data_type, &mut out);
                out.extend(d.declarators.iter().map(|dc| dc.name.name.clone()));
            }
            PackageItem::Class(c) => {
                out.insert(c.name.name.clone());
            }
            PackageItem::Covergroup(cg) => {
                out.insert(cg.name.name.clone());
            }
            PackageItem::DPIImport(d) => {
                out.extend(dpi_name(d));
            }
            PackageItem::Let(l) => {
                out.insert(l.name.name.clone());
            }
            PackageItem::Checker(c) => {
                out.insert(c.name.name.clone());
            }
            PackageItem::Nettype(n) => {
                out.insert(n.name.name.clone());
            }
            PackageItem::Property(pr) => {
                out.insert(pr.name.name.clone());
            }
            PackageItem::Sequence(sq) => {
                out.insert(sq.name.name.clone());
            }
            PackageItem::Import(_) | PackageItem::DPIExport(_) | PackageItem::TimeunitsDecl(_) => {}
            PackageItem::Null | PackageItem::Export(_) => return None,
        }
    }
    (!ranged).then_some(out)
}

/// Call `f` on `e` and every sub-expression of it.
/// Names a class-scope parameter declaration declares.
fn param_names(pd: &ParameterDeclaration) -> Vec<String> {
    match &pd.kind {
        ParameterKind::Data { assignments, .. } => {
            assignments.iter().map(|a| a.name.name.clone()).collect()
        }
        ParameterKind::Type { assignments } => {
            assignments.iter().map(|a| a.name.name.clone()).collect()
        }
    }
}

/// §6.19: add the enum literals `dt` declares (also inside struct members)
/// to `out`; true when one is ranged (`A[2]` names `A0`, `A1`).
fn enum_literals(dt: &DataType, out: &mut HashSet<String>) -> bool {
    match dt {
        DataType::Enum(et) => {
            out.extend(et.members.iter().map(|m| m.name.name.clone()));
            et.members.iter().any(|m| m.range.is_some())
        }
        DataType::Struct(su) => su
            .members
            .iter()
            .fold(false, |open, m| enum_literals(&m.data_type, out) | open),
        _ => false,
    }
}

pub(crate) fn visit_expr<'e>(e: &'e Expression, f: &mut dyn FnMut(&'e Expression)) {
    f(e);
    match &e.kind {
        ExprKind::Unary { operand, .. } => visit_expr(operand, f),
        ExprKind::Binary { left, right, .. } => {
            visit_expr(left, f);
            visit_expr(right, f);
        }
        ExprKind::Conditional {
            condition,
            then_expr,
            else_expr,
        } => {
            visit_expr(condition, f);
            visit_expr(then_expr, f);
            visit_expr(else_expr, f);
        }
        ExprKind::Concatenation(xs) => xs.iter().for_each(|x| visit_expr(x, f)),
        ExprKind::Replication(bx_replication5) => {let (count, exprs) = (&bx_replication5.count, &bx_replication5.exprs);
            visit_expr(count, f);
            exprs.iter().for_each(|x| visit_expr(x, f));
        }
        ExprKind::AssignmentPattern(items) => items.iter().for_each(|i| visit_expr(i.expr(), f)),
        ExprKind::Call(bx_call10) => {let (func, args) = (&bx_call10.func, &bx_call10.args);
            visit_expr(func, f);
            args.iter().for_each(|x| visit_expr(x, f));
        }
        ExprKind::SystemCall(bx_system_call4) => { let args = &bx_system_call4.args; args.iter().for_each(|x| visit_expr(x, f)) },
        ExprKind::NamedArg(bx_named_arg7) if bx_named_arg7.expr.is_some() => { let Some(x) = bx_named_arg7.expr.as_ref() else { unreachable!() }; visit_expr(x, f) },
        ExprKind::Inside(bx_inside) => {let (expr, ranges) = (&bx_inside.expr, &bx_inside.ranges);
            visit_expr(expr, f);
            ranges.iter().for_each(|x| visit_expr(x, f));
        }
        ExprKind::MemberAccess(bx_member_access25) => { let expr = &bx_member_access25.expr; visit_expr(expr, f) },
        ExprKind::Index { expr, index } => {
            visit_expr(expr, f);
            visit_expr(index, f);
        }
        ExprKind::RangeSelect(bx_range_select10) => {let (expr, left, right) = (&bx_range_select10.expr, &bx_range_select10.left, &bx_range_select10.right);
            visit_expr(expr, f);
            visit_expr(left, f);
            visit_expr(right, f);
        }
        ExprKind::Range(a, b) => {
            visit_expr(a, f);
            visit_expr(b, f);
        }
        ExprKind::Paren(x) => { visit_expr(x, f) },
            ExprKind::Specialization(bx_specialization3) => { let x = &bx_specialization3.base; visit_expr(x, f) },
            ExprKind::ShallowCopy { source: x } => { visit_expr(x, f) },
            ExprKind::TypedPattern { pattern: x, .. } => { visit_expr(x, f) },
        ExprKind::WithClause { expr, filter } => {
            visit_expr(expr, f);
            visit_expr(filter, f);
        }
        ExprKind::StreamOp(bx_stream_op1) => {let (slice_size, exprs) = (&bx_stream_op1.slice_size, &bx_stream_op1.exprs);
            if let Some(size) = slice_size {
                visit_expr(size, f);
            }
            exprs.iter().for_each(|x| visit_expr(x, f));
        }
        ExprKind::Tagged(bx_tagged) if bx_tagged.inner.is_some() => { let Some(x) = bx_tagged.inner.as_ref() else { unreachable!() }; visit_expr(x, f) },
        ExprKind::AssignExpr { lvalue, rvalue } => {
            visit_expr(lvalue, f);
            visit_expr(rvalue, f);
        }
        ExprKind::Ident(h) => {
            for seg in &h.path {
                seg.selects.iter().for_each(|x| visit_expr(x, f));
            }
        }
        _ => {}
    }
}

/// A bit-, part- or element-select anywhere in an lvalue.
fn has_select(e: &Expression) -> bool {
    match &e.kind {
        ExprKind::Index { .. } => true,
            ExprKind::RangeSelect(_bx_range_select11) => true,
        ExprKind::Ident(h) => h.path.iter().any(|s| !s.selects.is_empty()),
        ExprKind::Concatenation(xs) => xs.iter().any(has_select),
        ExprKind::Paren(x) => has_select(x),
        _ => false,
    }
}

/// §26.6: `export P::n` needs `n` imported from `P` (by name, or by a
/// wildcard import of `P`) and not declared in this package.
fn check_package_exports(ck: &mut Ck<'_>, items: &[PackageItem]) {
    let local: HashSet<String> = local_package_names(items);
    let mut imported: Vec<(&str, Option<&str>)> = Vec::new();
    for it in items {
        if let PackageItem::Import(imp) = it {
            for i in &imp.items {
                imported.push((
                    i.package.name.as_str(),
                    i.item.as_ref().map(|n| n.name.as_str()),
                ));
            }
        }
    }
    for it in items {
        let PackageItem::Export(exp) = it else {
            continue;
        };
        for e in &exp.items {
            let Some(n) = &e.item else {
                continue;
            };
            let pkg = e.package.name.as_str();
            if pkg == "*" || n.name == "*" {
                continue;
            }
            let why = if local.contains(&n.name) {
                "is declared in this package"
            } else if !imported
                .iter()
                .any(|(p, i)| *p == pkg && i.is_none_or(|i| i == n.name))
            {
                "was not imported"
            } else {
                continue;
            };
            ck.report(
                n.span,
                format!(
                    "cannot export {pkg}::{}: the name {why} (IEEE 1800-2017 §26.6)",
                    n.name
                ),
            );
        }
    }
}

/// Names a package declares itself (not the ones it imports).
fn local_package_names(items: &[PackageItem]) -> HashSet<String> {
    let mut out = HashSet::default();
    for it in items {
        match it {
            PackageItem::Parameter(pd) => match &pd.kind {
                ParameterKind::Data { assignments, .. } => {
                    out.extend(assignments.iter().map(|a| a.name.name.clone()))
                }
                ParameterKind::Type { assignments } => {
                    out.extend(assignments.iter().map(|a| a.name.name.clone()))
                }
            },
            PackageItem::Typedef(td) => {
                out.insert(td.name.name.clone());
            }
            PackageItem::Function(f) => {
                out.insert(f.name.name.name.clone());
            }
            PackageItem::Task(t) => {
                out.insert(t.name.name.name.clone());
            }
            PackageItem::Data(d) => out.extend(d.declarators.iter().map(|dc| dc.name.name.clone())),
            PackageItem::Class(c) => {
                out.insert(c.name.name.clone());
            }
            _ => {}
        }
    }
    out
}
