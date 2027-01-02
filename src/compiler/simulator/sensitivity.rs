//! Simulator sensitivity.

use super::*;
#[allow(unused_imports)]
use crate::{log_eprintln as eprintln, log_println as println};

thread_local! {
    /// Origins used to exclude self-written members and packed selections
    /// before their surviving dependencies resolve to backing signal ids.
    static WHOLE_READS: RefCell<Option<ImplicitReadOrigins>> = const { RefCell::new(None) };
    /// While a function body's reads are collected: the reads of the
    /// functions it calls, kept apart from its own (`collect_callee_reads`).
    static CALLEE_READS: RefCell<Option<HashSet<String>>> = const { RefCell::new(None) };
    /// §9.2.2.2.1(b): while collecting `always_comb`/`always_latch` sensitivity,
    /// non-frame variables written inside called functions or bound to `output`
    /// formals of called tasks/functions, so they are excluded from the caller's
    /// implicit sensitivity list (#1716).
    static CALLEE_WRITES: RefCell<Option<HashSet<String>>> = const { RefCell::new(None) };
    /// While a function body's reads are collected: every name its frame
    /// declares (formals, the return variable, locals at any depth, loop
    /// variables). An index naming one is frame state, not the module
    /// parameter of the same name (`constant_array_index`).
    static FRAME_SHADOW: RefCell<Option<HashSet<String>>> = const { RefCell::new(None) };
    /// When `Some`: the reads of called functions' frame state that survive
    /// the frame filter (a block-local or loop variable, a select of a
    /// formal or local), in every spelling registered. Such a read that
    /// resolves to no signal is not an unresolved operand (§10.3.2, §13.4).
    static FRAME_LOCAL_READS: RefCell<Option<HashSet<String>>> = const { RefCell::new(None) };
    /// When `Some`: `collect_stmt_rw` puts the targets of nonblocking
    /// assignments here instead of in the write set (`star_excluded_writes`).
    static NBA_TARGETS: RefCell<Option<HashSet<String>>> = const { RefCell::new(None) };
    /// Set when `collect_stmt_rw` meets a nonblocking assignment.
    static NBA_SEEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Set by `star_sens_from_body` when the `@*` sensitivity it inferred
    /// keeps a variable the body itself writes (`take_star_kept_own_write`).
    static STAR_KEPT_OWN_WRITE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Set by `star_sens_from_body` when the `@*` sensitivity it inferred
    /// has a variable that only a dead branch of the body writes
    /// (`take_star_dead_write`).
    static STAR_DEAD_WRITE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Enclosing class while collecting reads of a static class method body,
    /// so bare static properties and nested bare static calls resolve in that
    /// class hierarchy.
    static CURRENT_SENS_CLASS: RefCell<Option<String>> = const { RefCell::new(None) };
    /// Cycle guard for recursive static class method body collection.
    static ACTIVE_CLASS_METHODS: RefCell<HashSet<(String, String)>> = RefCell::new(HashSet::default());
    /// While `collect_stmt_reads_sized` runs: signal-table widths of the
    /// packed variables no elaborated declaration sizes, and the names a
    /// packed selection looked for and did not find (`packed_base_width`).
    static PACKED_BASE_WIDTHS: RefCell<Option<PackedBaseWidths>> = const { RefCell::new(None) };
}

#[derive(Default)]
struct PackedBaseWidths {
    known: HashMap<String, u32>,
    missed: HashSet<String>,
}

/// The widths `collect_stmt_reads_sized` installed; dropping it restores the
/// enclosing ones.
pub(super) struct PackedBaseWidthsScope(Option<PackedBaseWidths>);

impl Drop for PackedBaseWidthsScope {
    fn drop(&mut self) {
        let outer = self.0.take();
        PACKED_BASE_WIDTHS.with(|c| *c.borrow_mut() = outer);
    }
}

/// §9.2.2.2.1: the width of the packed variable `name` from the signal
/// table, when `collect_stmt_reads_sized` supplied it. An instance's port
/// (`output logic [3:0] y`) has no `var_decl_types` entry, and
/// `module.signals` is emptied once the signal table is built, so without
/// this a constant select of it (`y[j-1]`) had no region and the whole
/// variable counted as self-written.
fn packed_base_width(name: &str) -> Option<u32> {
    PACKED_BASE_WIDTHS.with(|c| {
        let mut c = c.borrow_mut();
        let widths = c.as_mut()?;
        let width = widths.known.get(name).copied();
        if width.is_none() {
            widths.missed.insert(name.to_string());
        }
        width
    })
}

/// The names a function body declares below its top-level statement list:
/// a `for` loop's own variables, `foreach` loop variables and the locals of
/// nested blocks (§12.7, §13.4). Top-level locals are `local_names`'.
fn nested_frame_names(st: &Statement, top: bool, out: &mut HashSet<String>) {
    match &st.kind {
        StatementKind::VarDecl { declarators, .. }
        | StatementKind::ParamDecl { declarators, .. } => {
            if !top {
                out.extend(declarators.iter().map(|d| d.name.name.clone()));
            }
        }
        StatementKind::SeqBlock { stmts, .. } => {
            for s in stmts {
                nested_frame_names(s, false, out);
            }
        }
        StatementKind::ParBlock { stmts, .. } => {
            for s in stmts {
                nested_frame_names(s, false, out);
            }
        }
        StatementKind::If {
            then_stmt,
            else_stmt,
            ..
        } => {
            nested_frame_names(then_stmt, false, out);
            if let Some(e) = else_stmt {
                nested_frame_names(e, false, out);
            }
        }
        StatementKind::Case { items, .. } => {
            for it in items {
                nested_frame_names(&it.stmt, false, out);
            }
        }
        StatementKind::For { init, body, .. } => {
            for i in init {
                if let ForInit::VarDecl { name, .. } = i {
                    out.insert(name.name.clone());
                }
            }
            nested_frame_names(body, false, out);
        }
        StatementKind::Foreach { vars, body, .. } => {
            out.extend(vars.iter().flatten().map(|v| v.name.clone()));
            nested_frame_names(body, false, out);
        }
        StatementKind::While { body, .. }
        | StatementKind::DoWhile { body, .. }
        | StatementKind::Repeat { body, .. }
        | StatementKind::Forever { body } => nested_frame_names(body, false, out),
        StatementKind::TimingControl { stmt, .. } | StatementKind::Wait { stmt, .. } => {
            nested_frame_names(stmt, false, out)
        }
        StatementKind::RandCase { items } => {
            for (_, s) in items {
                nested_frame_names(s, false, out);
            }
        }
        _ => {}
    }
}

/// The name a read is rooted at: `s` for `s[3]`, `s.m` or `s`.
fn read_root(r: &str) -> &str {
    let end = r.find(['[', '.']).unwrap_or(r.len());
    &r[..end]
}

#[derive(Default)]
pub(super) struct ImplicitReadOrigins {
    whole: HashSet<String>,
    whole_writes: HashSet<String>,
    packed: HashMap<String, PackedAccesses>,
}

impl ImplicitReadOrigins {
    /// These reads, beside the writes of `live`: the same body without its
    /// dead branches, whose reads count and whose writes do not.
    fn with_writes_of(mut self, live: Self) -> Self {
        self.whole_writes = live.whole_writes;
        for access in self.packed.values_mut() {
            access.writes.clear();
        }
        for (name, access) in live.packed {
            let own = self.packed.entry(name).or_default();
            own.width = access.width;
            own.writes = access.writes;
        }
        self
    }
}

#[derive(Default)]
struct PackedAccesses {
    width: u64,
    reads: Vec<(u64, u64)>,
    writes: Vec<(u64, u64)>,
}

struct PackedSelection {
    name: String,
    offset: u64,
    width: u64,
    total_width: u64,
    dims: Vec<(i64, i64)>,
    dynamic: bool,
    /// The packed struct or union a member select (§7.2.1) of this selection
    /// reads: one element of it, packed dimensions taken off.
    elem: PackedElem,
}

/// The element type of a `PackedSelection`, for a member select below it.
enum PackedElem {
    /// The declared type of the selected variable, resolved on first use.
    Declared,
    /// A packed struct or union and its width.
    Known(DataType, u64),
    /// Not a packed aggregate whose layout reads no parameter.
    None,
}

/// Record `name` as read whole, when `collect_stmt_reads_whole` is collecting.
fn note_whole_read(name: &str) {
    WHOLE_READS.with(|c| {
        if let Some(set) = c.borrow_mut().as_mut() {
            set.whole.insert(name.to_string());
        }
    });
}

fn note_packed_access(selection: &PackedSelection, write: bool) {
    WHOLE_READS.with(|c| {
        if let Some(origins) = c.borrow_mut().as_mut() {
            let access = origins.packed.entry(selection.name.clone()).or_default();
            access.width = selection.total_width;
            let ranges = if write {
                &mut access.writes
            } else {
                &mut access.reads
            };
            ranges.push((selection.offset, selection.offset + selection.width));
        }
    });
}

impl Simulator {
    /// Single-dimensional vectors usually have no packed_full_dims entry.
    /// Resolve their declared range with the parameters of this instance,
    /// including overrides and localparams shadowing a name in the top.
    fn instance_vector_bounds(name: &str, module: &ElaboratedModule) -> Option<Vec<(i64, i64)>> {
        let (scope, _) = name.rsplit_once('.')?;
        let dt = module.var_decl_types.get(name)?;
        let (DataType::IntegerVector { dimensions, .. } | DataType::Implicit { dimensions, .. }) = dt else {
            return None;
        };
        if dimensions.is_empty() || Self::packed_dims_are_literal(dt) {
            return None;
        }
        let mut names = HashSet::default();
        for dim in dimensions {
            if let crate::ast::types::PackedDimension::Range { left, right, .. } = dim {
                Self::collect_leaf_idents(left, &mut names);
                Self::collect_leaf_idents(right, &mut names);
            }
        }
        let mut locals = HashMap::default();
        for param in names {
            let mut scopes = std::iter::successors(Some(scope), |s| s.rsplit_once('.').map(|(p, _)| p));
            if let Some(value) = scopes.find_map(|s| module.parameters.get(&format!("{s}.{param}"))) {
                locals.insert(param, value.clone());
            }
        }
        let env = super::elaborate::ParamEnv::Overlay { base: &module.parameters, top: &locals };
        Self::packed_range_bounds(dimensions, &env)
    }

    /// §9.2.2.2.1 / §11.5 (#844): keep the longest static packed prefix
    /// until self-written regions have been excluded. Signal ids alone lose
    /// the distinction between, for example, `ds[0]` and `ds[1]`.
    fn packed_sensitivity_selection(
        expr: &Expression,
        module: &ElaboratedModule,
    ) -> Option<PackedSelection> {
        match &expr.kind {
            ExprKind::Paren(e) => Self::packed_sensitivity_selection(e, module),
            ExprKind::Ident(h) => {
                let name = Self::resolve_hier_name_static(h, module);
                if module.arrays.contains_key(&name)
                    || module.arrays_2d.contains_key(&name)
                    || module.arrays_nd.contains_key(&name)
                    || module.dynamic_arrays.contains(&name)
                    || module.queue_vars.contains(&name)
                    || module.associative_arrays.contains_key(&name)
                {
                    return None;
                }
                let mut dims = module
                    .packed_full_dims
                    .get(&name)
                    .map(|d| d.to_vec())
                    .or_else(|| Self::instance_vector_bounds(&name, module))
                    .unwrap_or_default();
                let width = if !dims.is_empty() {
                    dims.iter().try_fold(1u64, |w, &(l, r)| {
                        w.checked_mul(l.abs_diff(r).checked_add(1)?)
                    })?
                } else {
                    let w = module
                        .signals
                        .get(&name)
                        .map(|s| s.width)
                        .or_else(|| {
                            module.var_decl_types.get(&name).map(|dt| {
                                super::elaborate::resolve_type_width(
                                    dt,
                                    Some(&module.parameters),
                                    Some(&module.typedefs),
                                )
                            })
                        })
                        .or_else(|| packed_base_width(&name))?;
                    dims.push(
                        module
                            .ascending_packed
                            .get(&name)
                            .copied()
                            .unwrap_or((i64::from(w).checked_sub(1)?, 0)),
                    );
                    u64::from(w)
                };
                (width > 0).then_some(PackedSelection {
                    name,
                    offset: 0,
                    width,
                    total_width: width,
                    dims,
                    dynamic: false,
                    elem: PackedElem::Declared,
                })
            }
            ExprKind::Index { expr: base, index } => {
                let mut selection = Self::packed_sensitivity_selection(base, module)?;
                if selection.dynamic {
                    return Some(selection);
                }
                let Some(index) = Self::constant_array_index(index, module) else {
                    selection.dynamic = true;
                    return Some(selection);
                };
                let (left, right) = *selection.dims.first()?;
                if !(left.min(right)..=left.max(right)).contains(&index) {
                    return None;
                }
                let element = selection
                    .width
                    .checked_div(left.abs_diff(right).checked_add(1)?)?;
                let pos = if left < right {
                    right - index
                } else {
                    index - right
                };
                selection.offset += u64::try_from(pos).ok()?.checked_mul(element)?;
                selection.width = element;
                selection.dims.remove(0);
                if selection.dims.is_empty() && element > 1 {
                    selection.dims.push((i64::try_from(element).ok()? - 1, 0));
                }
                Some(selection)
            }
            ExprKind::RangeSelect(bx_range_select) => {let (base, kind, left, right) = (&bx_range_select.expr, &bx_range_select.kind, &bx_range_select.left, &bx_range_select.right);
                let mut selection = Self::packed_sensitivity_selection(base, module)?;
                if selection.dynamic {
                    return Some(selection);
                }
                let (Some(a), Some(b)) = (
                    Self::constant_array_index(left, module),
                    Self::constant_array_index(right, module),
                ) else {
                    selection.dynamic = true;
                    return Some(selection);
                };
                use crate::ast::expr::RangeKind;
                let (l, r) = *selection.dims.first()?;
                let (a, b) = match kind {
                    RangeKind::Constant => (a, b),
                    RangeKind::IndexedUp if b > 0 && l >= r => (a.checked_add(b - 1)?, a),
                    RangeKind::IndexedUp if b > 0 => (a, a.checked_add(b - 1)?),
                    RangeKind::IndexedDown if b > 0 && l >= r => (a, a.checked_sub(b - 1)?),
                    RangeKind::IndexedDown if b > 0 => (a.checked_sub(b - 1)?, a),
                    _ => return None,
                };
                let lo = a.min(b);
                let hi = a.max(b);
                if lo < l.min(r) || hi > l.max(r) || (a != b && (a > b) != (l > r)) {
                    return None;
                }
                let element = selection.width.checked_div(l.abs_diff(r).checked_add(1)?)?;
                let pos = if l < r { r - hi } else { lo - r };
                selection.offset += u64::try_from(pos).ok()?.checked_mul(element)?;
                selection.width = lo.abs_diff(hi).checked_add(1)?.checked_mul(element)?;
                selection.dims[0] = (a, b);
                Some(selection)
            }
            // §7.2.1, §7.3.1: a member of one element of a packed struct or
            // union is a fixed bit range of it (`r[1].data.id`), so it is a
            // longest static prefix of its own. Below a non-constant index
            // the prefix stays the indexed variable, as above.
            ExprKind::MemberAccess(bx_member_access) => {let (base, member) = (&bx_member_access.expr, &bx_member_access.member);
                let mut selection = Self::packed_sensitivity_selection(base, module)?;
                if selection.dynamic {
                    return Some(selection);
                }
                let (elem, elem_width) =
                    match std::mem::replace(&mut selection.elem, PackedElem::None) {
                        PackedElem::Declared => Self::packed_aggregate_elem(
                            module.var_decl_types.get(&selection.name)?,
                            module,
                        )?,
                        PackedElem::Known(dt, width) => (dt, width),
                        PackedElem::None => return None,
                    };
                if selection.width != elem_width {
                    return None;
                }
                let (member_type, lsb, width) =
                    Self::packed_member_slot(&elem, &member.name, elem_width, module)?;
                selection.offset += lsb;
                selection.width = width;
                selection.dims = Self::packed_member_dims(&member_type, width, module)?;
                selection.elem = match Self::packed_aggregate_elem(&member_type, module) {
                    Some((dt, width)) => PackedElem::Known(dt, width),
                    None => PackedElem::None,
                };
                Some(selection)
            }
            _ => None,
        }
    }

    /// One element of the packed struct or union `dt` (its packed dimensions
    /// taken off) and that element's width, when no width in its layout
    /// reads an identifier: the design-wide parameter table then sizes it as
    /// every instance does.
    fn packed_aggregate_elem(dt: &DataType, module: &ElaboratedModule) -> Option<(DataType, u64)> {
        if !Self::packed_layout_is_literal(dt, module, 0) {
            return None;
        }
        let DataType::Struct(su) =
            super::elaborate::resolve_typedef_chain(dt, &module.typedef_types)
        else {
            return None;
        };
        if !su.packed || su.tagged {
            return None;
        }
        let mut su = su.clone();
        su.dimensions.clear();
        let elem = DataType::Struct(su);
        let width = super::elaborate::resolve_type_width(
            &elem,
            Some(&module.parameters),
            Some(&module.typedefs),
        );
        (width > 0).then_some((elem, u64::from(width)))
    }

    /// Whether every width in the packed type `dt` is a constant expression of
    /// literals (`[7:0]`, `[$clog2(8)-1:0]`).
    fn packed_layout_is_literal(dt: &DataType, module: &ElaboratedModule, depth: u32) -> bool {
        use crate::ast::types::PackedDimension;
        fn literal(e: &Expression) -> bool {
            match &e.kind {
                ExprKind::Number(_) => true,
                ExprKind::Paren(x) | ExprKind::Unary { operand: x, .. } => literal(x),
                ExprKind::Binary { left, right, .. } => literal(left) && literal(right),
                ExprKind::Conditional {
                    condition,
                    then_expr,
                    else_expr,
                } => literal(condition) && literal(then_expr) && literal(else_expr),
                ExprKind::SystemCall(bx_system_call) => { let args = &bx_system_call.args; args.iter().all(literal) },
                _ => false,
            }
        }
        let dims = |dims: &[PackedDimension]| {
            dims.iter().all(|d| {
                matches!(d, PackedDimension::Range { left, right, .. }
                    if literal(left) && literal(right))
            })
        };
        if depth > 16 {
            return false;
        }
        match dt {
            DataType::IntegerVector { dimensions, .. } | DataType::Implicit { dimensions, .. } => {
                dims(dimensions)
            }
            DataType::IntegerAtom { .. } => true,
            DataType::Enum(en) => {
                dims(&en.dimensions)
                    && en
                        .base_type
                        .as_deref()
                        .is_none_or(|b| Self::packed_layout_is_literal(b, module, depth + 1))
            }
            DataType::TypeReference { dimensions, .. } => {
                let resolved = super::elaborate::resolve_typedef_chain(dt, &module.typedef_types);
                dims(dimensions)
                    && !matches!(resolved, DataType::TypeReference { .. })
                    && Self::packed_layout_is_literal(resolved, module, depth + 1)
            }
            DataType::Struct(su) => {
                su.packed
                    && dims(&su.dimensions)
                    && su.members.iter().all(|m| {
                        m.declarators.iter().all(|d| d.dimensions.is_empty())
                            && Self::packed_layout_is_literal(&m.data_type, module, depth + 1)
                    })
            }
            _ => false,
        }
    }

    /// The type, least significant bit and width of member `member` of the
    /// packed struct or union `elem`, `width` bits wide. The first declared
    /// member is the most significant (§7.2.1); every member of a union
    /// starts at bit 0 (§7.3.1).
    fn packed_member_slot(
        elem: &DataType,
        member: &str,
        width: u64,
        module: &ElaboratedModule,
    ) -> Option<(DataType, u64, u64)> {
        let DataType::Struct(su) = elem else {
            return None;
        };
        let union = su.kind == crate::ast::types::StructUnionKind::Union;
        let mut slots: Vec<(&str, &DataType, u64)> = Vec::new();
        for m in &su.members {
            let w = u64::from(super::elaborate::resolve_type_width(
                &m.data_type,
                Some(&module.parameters),
                Some(&module.typedefs),
            ));
            if w == 0 {
                return None;
            }
            for d in &m.declarators {
                slots.push((d.name.name.as_str(), &m.data_type, w));
            }
        }
        let total = if union {
            slots.iter().map(|s| s.2).max()?
        } else {
            slots.iter().map(|s| s.2).sum()
        };
        if total != width {
            return None;
        }
        let mut lsb = 0u64;
        for &(name, dt, w) in slots.iter().rev() {
            let at = if union { 0 } else { lsb };
            if name == member {
                return Some((dt.clone(), at, w));
            }
            lsb += w;
        }
        None
    }

    /// The packed dimensions of a member of type `dt`, `width` bits wide,
    /// as `packed_sensitivity_selection` indexes them: the ranges written on
    /// a typedef reference, then those of the type it names
    /// (`typedef logic [1:0][3:0] lanes_t;` gives `lanes_t` both), or one
    /// `[width-1:0]` range for a type without any. `None` unless the ranges
    /// times the width of one element of the type make up `width`, which is
    /// not so when a typedef between the two carries ranges of its own.
    fn packed_member_dims(
        dt: &DataType,
        width: u64,
        module: &ElaboratedModule,
    ) -> Option<Vec<(i64, i64)>> {
        use crate::ast::types::PackedDimension;
        let outer: &[PackedDimension] = match dt {
            DataType::TypeReference { dimensions, .. } => dimensions,
            _ => &[],
        };
        let resolved = super::elaborate::resolve_typedef_chain(dt, &module.typedef_types);
        let type_width = |t: &DataType| {
            u64::from(super::elaborate::resolve_type_width(
                t,
                Some(&module.parameters),
                Some(&module.typedefs),
            ))
        };
        let (inner, element): (&[PackedDimension], u64) = match resolved {
            DataType::IntegerVector { dimensions, .. } | DataType::Implicit { dimensions, .. } => {
                (dimensions, 1)
            }
            DataType::IntegerAtom { .. } => (&[], type_width(resolved)),
            DataType::Enum(en) if en.dimensions.is_empty() => (&[], type_width(resolved)),
            DataType::Struct(su) => {
                let mut one = su.clone();
                one.dimensions.clear();
                (&su.dimensions, type_width(&DataType::Struct(one)))
            }
            _ => return None,
        };
        let mut dims = Vec::with_capacity(outer.len() + inner.len() + 1);
        let mut count = 1u64;
        for d in outer.iter().chain(inner) {
            let PackedDimension::Range { left, right, .. } = d else {
                return None;
            };
            let l = super::elaborate::const_eval_i64_with_params(left, Some(&module.parameters))?;
            let r = super::elaborate::const_eval_i64_with_params(right, Some(&module.parameters))?;
            count = count.checked_mul(l.abs_diff(r).checked_add(1)?)?;
            dims.push((l, r));
        }
        if element == 0 || count.checked_mul(element)? != width {
            return None;
        }
        if dims.is_empty() && width > 1 {
            dims.push((i64::try_from(width).ok()? - 1, 0));
        }
        Some(dims)
    }

    /// §9.2.2.2.1: whether `expr` reads or writes through a member of an
    /// indexed packed element (`r[1].f`, `r[1].s.f[2]`), the selects that
    /// take the member arm of `packed_sensitivity_selection`. A member of a
    /// plain variable (`s.f`) keeps its dotted name.
    fn member_of_indexed_element(expr: &Expression) -> bool {
        let mut cur = expr;
        loop {
            match &cur.kind {
                ExprKind::Paren(e) => { cur = e },
            ExprKind::Index { expr: e, .. } => { cur = e },
            ExprKind::RangeSelect(bx_range_select1) => { let e = &bx_range_select1.expr; cur = e },
                ExprKind::MemberAccess(bx_member_access1) => {let e = &bx_member_access1.expr;
                    if matches!(
                        e.kind,
                        ExprKind::Index { .. } | ExprKind::RangeSelect(_)
                    ) {
                        return true;
                    }
                    cur = e;
                }
                _ => return false,
            }
        }
    }

    /// Whether the select chain of `expr` has a member access in it.
    fn select_chain_has_member(expr: &Expression) -> bool {
        let mut cur = expr;
        loop {
            match &cur.kind {
                ExprKind::Paren(e) => { cur = e },
            ExprKind::Index { expr: e, .. } => { cur = e },
            ExprKind::RangeSelect(bx_range_select2) => { let e = &bx_range_select2.expr; cur = e },
                ExprKind::MemberAccess(_bx_member_access2) => { return true },
                _ => return false,
            }
        }
    }

    /// Whether a read or write of `expr` is recorded as a packed region of
    /// its variable (#844): an index or part-select chain, or one through a
    /// member of an indexed element.
    fn packed_region_select(expr: &Expression) -> bool {
        if Self::select_chain_has_member(expr) {
            Self::member_of_indexed_element(expr)
        } else {
            matches!(
                expr.kind,
                ExprKind::Index { .. } | ExprKind::RangeSelect(_)
            )
        }
    }

    pub(super) fn collect_leaf_idents(expr: &Expression, out: &mut HashSet<String>) {
        match &expr.kind {
            ExprKind::Ident(hier) if hier.path.len() == 1 => {
                out.insert(hier.path[0].name.name.clone());
            }
            ExprKind::Index { expr, index } => {
                Self::collect_leaf_idents(expr, out);
                Self::collect_leaf_idents(index, out);
            }
            ExprKind::RangeSelect(bx_range_select3) => {let (expr, left, right) = (&bx_range_select3.expr, &bx_range_select3.left, &bx_range_select3.right);
                Self::collect_leaf_idents(expr, out);
                Self::collect_leaf_idents(left, out);
                Self::collect_leaf_idents(right, out);
            }
            ExprKind::Unary { operand, .. } | ExprKind::Paren(operand) => {
                Self::collect_leaf_idents(operand, out);
            }
            ExprKind::Binary { left, right, .. } => {
                Self::collect_leaf_idents(left, out);
                Self::collect_leaf_idents(right, out);
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                Self::collect_leaf_idents(condition, out);
                Self::collect_leaf_idents(then_expr, out);
                Self::collect_leaf_idents(else_expr, out);
            }
            ExprKind::Concatenation(parts) => {
                for p in parts {
                    Self::collect_leaf_idents(p, out);
                }
            }
            ExprKind::AssignmentPattern(parts) => {
                for p in parts {
                    Self::collect_leaf_idents(p.expr(), out);
                }
            }
            ExprKind::TypedPattern { pattern, .. } => Self::collect_leaf_idents(pattern, out),
            ExprKind::Replication(bx_replication) => {let (count, exprs) = (&bx_replication.count, &bx_replication.exprs);
                Self::collect_leaf_idents(count, out);
                for e in exprs {
                    Self::collect_leaf_idents(e, out);
                }
            }
            ExprKind::Call(bx_call) => {let (func, args) = (&bx_call.func, &bx_call.args);
                Self::collect_leaf_idents(func, out);
                for a in args {
                    Self::collect_leaf_idents(a, out);
                }
            }
            ExprKind::SystemCall(bx_system_call1) => {let args = &bx_system_call1.args;
                for a in args {
                    Self::collect_leaf_idents(a, out);
                }
            }
            ExprKind::MemberAccess(bx_member_access3) => {let expr = &bx_member_access3.expr;
                Self::collect_leaf_idents(expr, out);
            }
            _ => {}
        }
    }

    pub(super) fn infer_contassign_scope_hint(
        &self,
        lhs: &Expression,
        rhs: &Expression,
    ) -> Option<String> {
        let ident_raw = |expr: &Expression| -> Option<String> {
            if let ExprKind::Ident(hier) = &expr.kind {
                Some(
                    hier.path
                        .iter()
                        .map(|s| s.name.name.as_str())
                        .collect::<Vec<_>>()
                        .join("."),
                )
            } else {
                None
            }
        };
        let ident_leaf = |expr: &Expression| -> Option<String> {
            if let ExprKind::Ident(hier) = &expr.kind {
                if hier.path.len() == 1 {
                    let name = hier.path[0].name.name.clone();
                    if !name.contains('.') {
                        return Some(name);
                    }
                }
            }
            None
        };
        let parent_n = |name: &str, n: usize| -> Option<String> {
            let mut cur = name.rsplit_once('.').map(|(p, _)| p.to_string())?;
            for _ in 0..n {
                cur = cur.rsplit_once('.').map(|(p, _)| p.to_string())?;
            }
            Some(cur)
        };

        let lhs_raw = ident_raw(lhs);
        let rhs_raw = ident_raw(rhs);
        let lhs_leaf_opt = ident_leaf(lhs);
        let rhs_leaf_opt = ident_leaf(rhs);

        // Common port-connection form after inlining:
        //   child.input  = parent_signal;
        //   parent_signal = child.output;
        // Use parent instance scope to resolve the unqualified side.
        if lhs_leaf_opt.is_none() && rhs_leaf_opt.is_some() {
            if let Some(raw) = lhs_raw.as_deref() {
                if let Some(scope) = parent_n(raw, 1) {
                    return Some(scope);
                }
            }
        }
        if lhs_leaf_opt.is_some() && rhs_leaf_opt.is_none() {
            if let Some(raw) = rhs_raw.as_deref() {
                if let Some(scope) = parent_n(raw, 1) {
                    return Some(scope);
                }
            }
        }

        // Some elaborated continuous assignments retain an absolute, dotted
        // LHS as one identifier segment while the RHS remains a relative
        // multi-segment path. Neither side is a "leaf" under the checks
        // above, so scope inference used to return None and bytecode lookup
        // could not distinguish identical RHS paths in replicated instances.
        // An exact LHS signal anchors the assignment in its direct parent.
        if let Some(raw) = lhs_raw.as_deref() {
            if self.signal_name_to_id.contains_key(raw) {
                if let Some((parent, _)) = raw.rsplit_once('.') {
                    return Some(parent.to_string());
                }
            }
        }

        let lhs_leaf = lhs_leaf_opt?;
        // A bare LHS that IS a registered signal resolves absolutely — no
        // scope hint. Without this, a top-level multi-driven net's folded
        // `b = $__wres(u1.b, u2.b)` matched the `.b`-suffix scan below and
        // got scoped into one INSTANCE (writing u2.b instead of b — the
        // net read z forever).
        if self.signal_name_to_id.contains_key(lhs_leaf.as_str()) {
            return None;
        }
        let mut leaves = HashSet::default();
        Self::collect_leaf_idents(lhs, &mut leaves);
        Self::collect_leaf_idents(rhs, &mut leaves);
        if leaves.is_empty() {
            return None;
        }
        self.best_scope_from_leaf_index(lhs_leaf.as_str(), &leaves)
    }

    pub(super) fn best_scope_from_leaf_index(
        &self,
        anchor: &str,
        leaves: &HashSet<String>,
    ) -> Option<String> {
        let parents = self.scope_parents_by_leaf.get(anchor)?;
        let mut best_parent: Option<&str> = None;
        let mut best_score = 0usize;
        let mut best_depth = 0usize;
        for parent in parents {
            let mut score = 0usize;
            for leaf in leaves {
                if self
                    .scope_parents_by_leaf
                    .get(leaf.as_str())
                    .is_some_and(|leaf_parents| {
                        leaf_parents.iter().any(|candidate| candidate == parent)
                    })
                {
                    score += 1;
                }
            }
            let depth = parent.split('.').count();
            if score > best_score
                || (score == best_score && depth > best_depth)
                // Final tie-break must be a TOTAL order (lexicographic), not
                // length: equal-length candidates fell through to iteration
                // order, which is hash-dependent and differs across CPUs.
                || (score == best_score
                    && depth == best_depth
                    && best_parent.is_none_or(|best| parent.as_ref() > best))
            {
                best_parent = Some(parent.as_ref());
                best_score = score;
                best_depth = depth;
            }
        }
        (best_score != 0).then(|| best_parent.expect("positive score has parent").to_string())
    }

    pub(super) fn infer_scope_from_rw_sets(
        &self,
        writes: &HashSet<String>,
        reads: &HashSet<String>,
    ) -> Option<String> {
        let mut leaves = HashSet::default();
        for name in writes.iter().chain(reads.iter()) {
            if !name.contains('.') && !name.contains('[') {
                leaves.insert(name.clone());
            }
        }
        // Inference exists to LOCATE a process whose names do not resolve
        // where it sits (an inlined body whose locals live under an instance
        // prefix). A process whose every bare name already resolves at its
        // own level needs NO hint — and because resolution is hint-first, a
        // wrongly inferred deep scope HIJACKS every bare name that also
        // exists inside that scope: a testbench checker reading its own
        // 292-bit `x` got the DUT-internal 128-bit `u_a.u_b.x` instead, and
        // which scope won depended on hash iteration order — ahash keys
        // differ across CPUs, so the same binary read different signals on
        // different machines. Anchor on the SMALLEST unresolved name so the
        // choice is total-ordered, not iteration-ordered.
        let anchor = leaves
            .iter()
            .filter(|n| !self.signal_name_to_id.contains_key(n.as_str()))
            .min()
            .cloned()?;
        self.best_scope_from_leaf_index(anchor.as_str(), &leaves)
    }

    /// Collect all signal names read by an expression.
    /// §9.2.2.2: pull the variable reads out of a called function's body so
    /// they contribute to an always_comb/always_latch inferred sensitivity
    /// list. Function locals/ports resolve to nothing at the signal table and
    /// are harmlessly dropped later; only module-level references (the hidden
    /// dependencies) survive. A thread-local active-set breaks (mutual)
    /// recursion so recursive functions don't loop forever here.
    /// §20.7 array query on a size-varying operand (dynamic array, queue,
    /// string). The result type is `int` — SIGNED — and an empty collection
    /// answers `$right`/`$high` with -1, not a clamped 0.
    pub(super) fn dynamic_query_result(sn: &str, size: u64) -> Value {
        let hi = size as i64 - 1;
        let r: i64 = match sn {
            "$size" => size as i64,
            "$left" | "$low" => 0,
            "$right" | "$high" => hi,
            "$increment" => -1,
            _ => 0,
        };
        let mut v = Value::from_u64((r as u64) & 0xFFFF_FFFF, 32);
        v.is_signed = true;
        v
    }

    /// Walk `start_class`'s `extends` / `enclosing` chain to find the class
    /// that declares static property `prop` (stopped if an instance property
    /// shadows it, matching `static_prop_key_inner`).
    fn declaring_static_prop_class<'a>(
        module: &'a ElaboratedModule,
        start_class: &'a str,
        prop: &str,
    ) -> Option<&'a str> {
        let mut cur = Some(start_class);
        let mut seen: HashSet<&str> = HashSet::default();
        while let Some(cn) = cur {
            if !seen.insert(cn) {
                break;
            }
            let cd = module.classes.get(cn)?;
            if cd.static_properties.contains(prop) {
                return Some(cn);
            }
            if cd.properties.contains_key(prop) {
                return None;
            }
            cur = cd.extends.as_deref().or(cd.enclosing.as_deref());
        }
        None
    }

    /// Walk `start_class`'s `extends` / `enclosing` chain to find a function
    /// method `method_name`.
    fn resolve_class_method<'a>(
        module: &'a ElaboratedModule,
        start_class: &'a str,
        method_name: &str,
    ) -> Option<(&'a str, &'a crate::ast::decl::FunctionDeclaration)> {
        let mut cur = Some(start_class);
        let mut seen: HashSet<&str> = HashSet::default();
        while let Some(cn) = cur {
            if !seen.insert(cn) {
                break;
            }
            let cd = module.classes.get(cn)?;
            if let Some(m) = cd.methods.get(method_name) {
                if let crate::ast::decl::ClassMethodKind::Function(fdecl) = &m.kind {
                    return Some((cn, fdecl));
                }
                return None;
            }
            cur = cd.extends.as_deref().or(cd.enclosing.as_deref());
        }
        None
    }

    fn resolve_class_name_or_typedef<'a>(
        module: &'a ElaboratedModule,
        name: &'a str,
    ) -> Option<&'a str> {
        if module.classes.contains_key(name) {
            return Some(name);
        }
        if let Some(crate::ast::types::DataType::TypeReference { name: tr, .. }) =
            module.typedef_types.get(name)
        {
            let target = tr.name.name.as_str();
            if module.classes.contains_key(target) {
                return Some(target);
            }
        }
        None
    }

    /// Resolve a call expression `func` that invokes a class static function
    /// (`Cls::fn()`, `pkg::Cls::fn()`, `typedef_t::fn()`, or bare `fn()`
    /// inside another static class method).
    fn resolve_call_class_method(
        func: &Expression,
        module: &ElaboratedModule,
    ) -> Option<(String, String)> {
        let ExprKind::Ident(hier) = &func.kind else {
            return None;
        };
        if !hier.path.iter().all(|s| s.selects.is_empty()) {
            return None;
        }
        match hier.path.as_slice() {
            [cls_seg, fn_seg] => {
                let cls = Self::resolve_class_name_or_typedef(module, &cls_seg.name.name)?;
                let (owner, _) = Self::resolve_class_method(module, cls, &fn_seg.name.name)?;
                Some((owner.to_string(), fn_seg.name.name.clone()))
            }
            [pkg_seg, cls_seg, fn_seg] => {
                let pkg_cls = format!("{}::{}", pkg_seg.name.name, cls_seg.name.name);
                if module.classes.contains_key(&pkg_cls) {
                    let (owner, _) =
                        Self::resolve_class_method(module, &pkg_cls, &fn_seg.name.name)?;
                    return Some((owner.to_string(), fn_seg.name.name.clone()));
                }
                None
            }
            [fn_seg] => {
                let fn_name = fn_seg.name.name.as_str();
                if module.functions.contains_key(fn_name) {
                    return None;
                }
                let cur_cls = CURRENT_SENS_CLASS.with(|c| c.borrow().clone())?;
                let (owner, _) = Self::resolve_class_method(module, &cur_cls, fn_name)?;
                Some((owner.to_string(), fn_seg.name.name.clone()))
            }
            _ => None,
        }
    }

    /// Collect reads of external variables and class static properties inside a
    /// class static function body, qualifying bare static property reads with
    /// their declaring class name (`"<OwnerCls>.<prop>"`).
    fn collect_static_method_reads(
        cls_name: &str,
        method_name: &str,
        module: &ElaboratedModule,
        reads: &mut HashSet<String>,
    ) {
        let Some((owner_cls, fdecl)) = Self::resolve_class_method(module, cls_name, method_name)
        else {
            return;
        };
        let key = (owner_cls.to_string(), method_name.to_string());
        let entered = ACTIVE_CLASS_METHODS.with(|a| a.borrow_mut().insert(key.clone()));
        if !entered {
            return;
        }
        let prev_cls = CURRENT_SENS_CLASS.with(|c| c.replace(Some(owner_cls.to_string())));
        let mut scratch_writes: HashSet<String> = HashSet::default();
        let mut body_reads: HashSet<String> = HashSet::default();
        let mut frame: HashSet<&str> = fdecl.ports.iter().map(|p| p.name.name.as_str()).collect();
        frame.insert(fdecl.name.name.name.as_str());
        let mut keep: HashSet<String> = HashSet::default();
        Self::collect_fn_local_names(&fdecl.items, module, &mut frame, &mut keep);
        for item in &fdecl.items {
            Self::collect_stmt_reads(item, module, &mut body_reads, &mut scratch_writes);
        }
        CURRENT_SENS_CLASS.with(|c| *c.borrow_mut() = prev_cls);
        ACTIVE_CLASS_METHODS.with(|a| a.borrow_mut().remove(&key));
        body_reads.retain(|r| !frame.contains(r.as_str()) || keep.contains(r));
        body_reads.retain(|r| !scratch_writes.contains(r) || frame.contains(r.as_str()));
        for r in body_reads {
            if !r.contains('.')
                && !r.contains("::")
                && let Some(prop_owner) = Self::declaring_static_prop_class(module, owner_cls, &r)
            {
                reads.insert(format!("{}.{}", prop_owner, r));
            } else {
                reads.insert(r);
            }
        }
    }

    /// Look up the proxy signal ID for a static class property read name
    /// (`"Cls.prop"`, `"pkg.Cls.prop"`, `"Derived.prop"`, `"c_t.prop"`,
    /// `"Cls.s.field"`) if already registered in `signal_name_to_id`.
    pub(super) fn lookup_static_read_proxy(
        &self,
        r: &str,
        hint: Option<&str>,
    ) -> Option<(usize, String)> {
        if self.module.classes.is_empty() || !r.contains('.') {
            return None;
        }
        let mut base = r;
        loop {
            let Some((cls_part, prop)) = base.rsplit_once('.') else {
                break;
            };
            let mut key: Option<String> = None;
            if self.module.classes.contains_key(cls_part) {
                key = self.static_prop_key(cls_part, prop);
            } else if let Some((p, c)) = cls_part.split_once('.') {
                let pkg_cls = format!("{p}::{c}");
                if self.module.classes.contains_key(&pkg_cls) {
                    key = self.static_prop_key(&pkg_cls, prop);
                }
            }
            if key.is_none()
                && let Some(sc) = hint
            {
                let q = format!("{sc}.{cls_part}");
                if self.module.classes.contains_key(&q) {
                    key = self.static_prop_key(&q, prop);
                }
            }
            if let Some(k) = key {
                let proxy = format!("{}{}", STATIC_PROXY_PREFIX, k);
                if let Some(&id) = self.signal_name_to_id.get(proxy.as_str()) {
                    return Some((id, proxy));
                }
            }
            base = cls_part;
        }
        None
    }

    /// The reads of the function `name` a call reaches (`collect_function_reads`).
    /// Inside another function's body they go to that function's
    /// `CALLEE_READS` sink, apart from its own reads, so its frame names
    /// (formals, locals) do not filter them (§13.4: the callee's `x` is not
    /// the caller's formal `x`).
    fn collect_callee_reads(name: &str, module: &ElaboratedModule, reads: &mut HashSet<String>) {
        let mut got: HashSet<String> = HashSet::default();
        Self::collect_function_reads(name, module, &mut got);
        let rest = CALLEE_READS.with(|c| match c.borrow_mut().as_mut() {
            Some(sink) => {
                sink.extend(got);
                None
            }
            None => Some(got),
        });
        if let Some(got) = rest {
            reads.extend(got);
        }
    }

    /// §26.3: the `module.functions` key of a callee named through a scope:
    /// a package function `p::f` (registered as `p::f`; the call names it
    /// as a two-segment path or as a scope member access) or a
    /// compilation-unit function `$unit::f` (registered as `f`).
    pub(super) fn scoped_function_key(
        func: &Expression,
        module: &ElaboratedModule,
    ) -> Option<String> {
        let plain = |h: &HierarchicalIdentifier| {
            h.root.is_none() && h.path.iter().all(|s| s.selects.is_empty())
        };
        let (pkg, name) = match &func.kind {
            ExprKind::Ident(h) if plain(h) && h.path.len() == 1 => {
                let bare = crate::sv_parser::strip_unit_scope_name(&h.path[0].name.name)?;
                return module
                    .functions
                    .contains_key(bare)
                    .then(|| bare.to_string());
            }
            ExprKind::Ident(h) if plain(h) && h.path.len() == 2 => {
                (h.path[0].name.name.as_str(), h.path[1].name.name.as_str())
            }
            ExprKind::MemberAccess(bx_member_access4) => { let (expr, member) = (&bx_member_access4.expr, &bx_member_access4.member); match &expr.kind {
                ExprKind::Ident(h) if plain(h) && h.path.len() == 1 => {
                    (h.path[0].name.name.as_str(), member.name.as_str())
                }
                _ => return None,
            } },
            _ => return None,
        };
        if pkg == "$unit" {
            return module
                .functions
                .contains_key(name)
                .then(|| name.to_string());
        }
        if !module.packages.contains(pkg) {
            return None;
        }
        let key = format!("{pkg}::{name}");
        module.functions.contains_key(&key).then_some(key)
    }

    /// Whether a call's `func` names a function with a body in the design
    /// (`module.functions`), as the call-site walk in `collect_expr_reads`
    /// looks it up: the scoped name, the bare name, or an instance's
    /// `<inst>.<name>` registration. A DPI import or a method is not one.
    pub(super) fn names_user_function(func: &Expression, module: &ElaboratedModule) -> bool {
        if Self::scoped_function_key(func, module).is_some() {
            return true;
        }
        let ExprKind::Ident(hier) = &func.kind else {
            return false;
        };
        let Some(seg) = hier.path.last() else {
            return false;
        };
        if hier.path.iter().any(|s| !s.selects.is_empty()) {
            return false;
        }
        let bare = seg.name.name.as_str();
        if module.dpi_imports.contains_key(bare) {
            return false;
        }
        if hier.path.len() == 1 && module.functions.contains_key(bare) {
            return true;
        }
        let full = Self::resolve_hier_name_static(hier, module);
        if module.functions.contains_key(&full) {
            return true;
        }
        hier.path.len() == 1 && {
            let suffix = format!(".{}", bare);
            module
                .functions
                .keys()
                .any(|k| k.ends_with(suffix.as_str()))
        }
    }

    /// #1126: collect with `FRAME_LOCAL_READS` armed; returns the frame-state
    /// reads of the functions `f` reached (see `collect_function_reads`).
    pub(super) fn with_frame_local_reads(f: impl FnOnce()) -> HashSet<String> {
        let outer = FRAME_LOCAL_READS.with(|c| c.replace(Some(HashSet::default())));
        f();
        FRAME_LOCAL_READS
            .with(|c| c.replace(outer))
            .unwrap_or_default()
    }

    fn collect_fn_local_names<'a>(
        items: &'a [Statement],
        module: &ElaboratedModule,
        out: &mut HashSet<&'a str>,
        keep: &mut HashSet<String>,
    ) {
        for st in items {
            match &st.kind {
                StatementKind::VarDecl { declarators, .. }
                | StatementKind::ParamDecl { declarators, .. } => {
                    for d in declarators {
                        if let Some(init) = &d.init {
                            let mut got: HashSet<String> = HashSet::default();
                            let skip = SKIP_FN_BODY_READS.with(|c| c.replace(true));
                            Self::collect_expr_reads(init, module, &mut got);
                            SKIP_FN_BODY_READS.with(|c| c.set(skip));
                            keep.extend(got.into_iter().filter(|r| !out.contains(r.as_str())));
                        }
                        out.insert(d.name.name.as_str());
                    }
                }
                _ => {}
            }
        }
    }

    pub(super) fn collect_function_reads(
        name: &str,
        module: &ElaboratedModule,
        reads: &mut HashSet<String>,
    ) {
        thread_local! {
            static ACTIVE: RefCell<HashSet<String>> = RefCell::new(HashSet::default());
        }
        let fdecl = match module.functions.get(name) {
            Some(f) => f,
            None => {
                // An inlined instance registers its functions under
                // "<inst>.<name>" while the call site still says "<name>" —
                // so `always_comb d = y(a)` inside an instance never followed
                // `y` (or its nested callees) and missed the module vars they
                // read (br_gh277b). Union the reads of every scoped match:
                // over-approximating sensitivity is safe.
                let suffix = format!(".{}", name);
                let scoped: Vec<String> = module
                    .functions
                    .keys()
                    .filter(|k| k.ends_with(suffix.as_str()))
                    .cloned()
                    .collect();
                for k in scoped {
                    Self::collect_function_reads(&k, module, reads);
                }
                return;
            }
        };
        let entered = ACTIVE.with(|a| a.borrow_mut().insert(name.to_string()));
        if !entered {
            return;
        }
        // Callee frame writes must not classify a caller's same-named
        // packed signal as wholly written (#844). Collect the function with
        // ordinary conservative dependencies, then record only its external
        // reads after removing formals and locals below.
        let outer_origins = WHOLE_READS.with(|c| c.replace(None));
        let mut scratch_writes: HashSet<String> = HashSet::default();
        let mut body_reads: HashSet<String> = HashSet::default();
        let outer = CALLEE_READS.with(|c| c.replace(Some(HashSet::default())));
        // §13.4.3: a default-argument expression is evaluated at call time, so
        // its reads are part of the caller's sensitivity too.
        for port in &fdecl.ports {
            if let Some(def) = &port.default {
                Self::collect_expr_reads(def, module, &mut body_reads);
            }
        }
        // §13.4: the formals, the return variable and the block locals are
        // frame state, not module signals the caller can be sensitive to. A
        // formal named like a design net (`uj_imm(logic [31:0] instruction_i)`
        // beside a decoder port `instruction_i`) made the calling assign
        // depend on that unrelated net — and trip the elided-port report.
        // A scope-qualified registration such as `pkg::f` retains the
        // declared name `f` for its implicit return variable (§13.4.1).
        let declared_name = fdecl.name.name.name.as_str();
        let leaf = if name
            .strip_suffix(declared_name)
            .is_some_and(|scope| scope.ends_with("::"))
        {
            declared_name
        } else {
            name.rsplit('.').next().unwrap_or(name)
        };
        let mut frame: HashSet<&str> = fdecl.ports.iter().map(|p| p.name.name.as_str()).collect();
        frame.insert(leaf);
        // A top-level local's initializer may read a design variable that
        // a LATER local (or itself: `int i = i;`) names: the read is the
        // design's (§6.8), so it stays.
        let mut keep: HashSet<String> = HashSet::default();
        // The top-level statements: a body written as one `begin ... end`
        // block declares its locals for the whole body. A block among other
        // statements declares them for itself only, and a design variable
        // of the same name may be read outside it: its locals are nested.
        let resolved = module.resolved_function_items(name, fdecl);
        let body: &[Statement] = match resolved.as_ref() {
            [
                Statement {
                    kind: StatementKind::SeqBlock { stmts, .. },
                    ..
                },
            ] => stmts,
            items => items,
        };
        Self::collect_fn_local_names(body, module, &mut frame, &mut keep);
        // #1126: the names declared below the top level (loop variables,
        // nested-block locals). They may also name a design signal read
        // elsewhere in the body, so they are not filtered; a read of one
        // that names no signal is frame state (`FRAME_LOCAL_READS`).
        let mut nested: HashSet<String> = HashSet::default();
        for item in body {
            nested_frame_names(item, true, &mut nested);
        }
        let shadow: HashSet<String> = frame
            .iter()
            .map(|n| n.to_string())
            .chain(nested.iter().cloned())
            .collect();
        let outer_shadow = FRAME_SHADOW.with(|c| c.replace(Some(shadow)));
        for item in resolved.as_ref() {
            Self::collect_stmt_reads(item, module, &mut body_reads, &mut scratch_writes);
        }
        FRAME_SHADOW.with(|c| c.replace(outer_shadow));
        let callee_reads = CALLEE_READS.with(|c| c.replace(outer)).unwrap_or_default();
        body_reads.retain(|r| !frame.contains(r.as_str()) || keep.contains(r));
        // §9.2.2.2.1(b): a variable the function also writes is not part of the
        // caller's sensitivity. A continuous assignment whose function counts
        // its calls in a module variable otherwise re-ran on its own write
        // until the settle limit (§10.3). Propagate non-frame writes into
        // `CALLEE_WRITES` so an enclosing `always_comb` excludes variables
        // written by `set_v()` even when read later by `get_v()` (#1716).
        body_reads.retain(|r| !scratch_writes.contains(r) || frame.contains(r.as_str()));
        let scope = name.rsplit_once('.').map(|(s, _)| s);
        CALLEE_WRITES.with(|c| {
            if let Some(sink) = c.borrow_mut().as_mut() {
                for w in &scratch_writes {
                    let root = read_root(w);
                    if frame.contains(root) || nested.contains(root) {
                        continue;
                    }
                    if let Some(scope) = scope
                        && !w.contains('.')
                    {
                        sink.insert(format!("{scope}.{w}"));
                    }
                    sink.insert(w.clone());
                }
            }
        });
        // The reads that remain rooted at frame state: `s[3]` of a formal
        // `s`, `i` of a loop variable.
        let frame_local: Vec<String> = body_reads
            .iter()
            .filter(|r| {
                let root = read_root(r);
                root.len() != r.len() && frame.contains(root) || nested.contains(root)
            })
            .cloned()
            .collect();
        body_reads.extend(callee_reads);
        // A bare read in the body of an INSTANCE's function names that
        // instance's variable (`internal_func_dep` inside
        // `dut.eval_with_hidden_dep` is `dut.internal_func_dep`) — the bare
        // spelling resolves to a nonexistent top-level signal and drops out of
        // the sensitivity set. Qualify it wherever only the scoped one exists.
        WHOLE_READS.with(|c| c.replace(outer_origins));
        FRAME_LOCAL_READS.with(|c| {
            if let Some(sink) = c.borrow_mut().as_mut() {
                for r in frame_local {
                    if let Some(scope) = scope
                        && !r.contains('.')
                    {
                        sink.insert(format!("{}.{}", scope, r));
                    }
                    sink.insert(r);
                }
            }
        });
        for r in body_reads {
            if let Some(scope) = scope {
                // The body may be unrewritten (bare spellings), and a same-named
                // bare signal can exist at top level too — register BOTH names;
                // a superset sensitivity is always safe, and the sensitivity
                // builder drops whichever spelling resolves to no signal.
                if !r.contains('.') {
                    let scoped = format!("{}.{}", scope, r);
                    note_whole_read(&scoped);
                    reads.insert(scoped);
                }
            }
            note_whole_read(&r);
            reads.insert(r);
        }
        ACTIVE.with(|a| {
            a.borrow_mut().remove(name);
        });
    }

    pub(super) fn constant_array_index(
        expr: &Expression,
        module: &ElaboratedModule,
    ) -> Option<i64> {
        // §23.9, §26.3: whether a name of several segments is itself a constant:
        // `u.P`, `pkg::P` or a package's enum label. False for a member `s.P` of
        // a variable, also when some parameter is called `P`.
        fn names_constant(hier: &HierarchicalIdentifier, module: &ElaboratedModule) -> bool {
            let name = Simulator::resolve_hier_name_static(hier, module);
            module.parameters.contains_key(&name)
                || name.split_once('.').is_some_and(|(pkg, label)| {
                    module.parameters.contains_key(&format!("{pkg}::{label}"))
                        || module
                            .package_enum_members
                            .get(pkg)
                            .is_some_and(|labels| labels.contains_key(label))
                })
        }
        fn is_constant(expr: &Expression, module: &ElaboratedModule) -> bool {
            match &expr.kind {
                ExprKind::Number(_) => true,
                ExprKind::Ident(hier) => hier.path.last().is_some_and(|seg| {
                    let n = seg.name.name.as_str();
                    module.parameters.contains_key(n)
                        && (hier.path.len() == 1 || names_constant(hier, module))
                        && !(hier.path.len() == 1
                            && FRAME_SHADOW
                                .with(|c| c.borrow().as_ref().is_some_and(|f| f.contains(n))))
                }),
                ExprKind::Paren(inner) => is_constant(inner, module),
                ExprKind::Unary { operand, .. } => is_constant(operand, module),
                ExprKind::Binary { left, right, .. } => {
                    is_constant(left, module) && is_constant(right, module)
                }
                ExprKind::Conditional {
                    condition,
                    then_expr,
                    else_expr,
                } => {
                    is_constant(condition, module)
                        && is_constant(then_expr, module)
                        && is_constant(else_expr, module)
                }
                _ => false,
            }
        }

        is_constant(expr, module)
            .then(|| super::elaborate::const_eval_i64_with_params(expr, Some(&module.parameters)))?
    }

    /// Dependency names for a fully-indexed multi-dimensional unpacked-array
    /// read. Constant indices select one element; genuinely dynamic indices
    /// retain the conservative matching-array dependency required for
    /// correctness.
    pub(super) fn multi_dim_elem_names(
        base: &Expression,
        outer_index: &Expression,
        module: &ElaboratedModule,
    ) -> Option<Vec<String>> {
        let mut rev_indices = vec![outer_index];
        let mut cur = base;
        while let ExprKind::Index { expr, index } = &cur.kind {
            rev_indices.push(index);
            cur = expr;
        }
        let name = match &cur.kind {
            ExprKind::Ident(h) => Self::resolve_hier_name_static(h, module),
            // #1108: a multidimensional array member of an instance-array
            // element (`lane[0].nest[1][2]`), named as its elements are
            // stored.
            ExprKind::MemberAccess(_bx_member_access5) => {
                let mut path: Vec<crate::ast::expr::HierPathSegment> = Vec::new();
                if !Self::fold_hier_path_segments(cur, &mut path)
                    || !path.iter().any(|s| !s.selects.is_empty())
                {
                    return None;
                }
                if path.len() > 1
                    && !module.name.is_empty()
                    && path[0].selects.is_empty()
                    && path[0].name.name == module.name
                {
                    path.remove(0);
                }
                let hier = HierarchicalIdentifier {
                    root: None,
                    module_scoped: false,
                    path,
                    span: cur.span,
                    cached_signal_id: crate::ast::cache::SignalCache::new(None),
                    cached_resolved_name: crate::ast::cache::NameCache::new(),
                    bound: crate::ast::binding::Bound::UNSET,
                };
                Self::resolve_hier_name_static(&hier, module)
            }
            _ => return None,
        };
        rev_indices.reverse();
        if module.dynamic_arrays.contains(&name) || module.queue_vars.contains(&name) {
            // §9.2.2.2.1: for d[i][bit], track the unpacked element
            // as well as resizing. A packed write dirties the element.
            let mut cells = vec![format!("{name}.size")];
            if let Some(&(lo, hi, _)) = module.arrays.get(&name) {
                if let Some(i) = Self::constant_array_index(rev_indices[0], module) {
                    if (lo..=hi).contains(&i) {
                        cells.push(format!("{name}[{i}]"));
                    }
                } else {
                    cells.extend((lo..=hi).map(|i| format!("{name}[{i}]")));
                }
            }
            return Some(cells);
        }
        let shape: Vec<(i64, i64)> = if let Some(&(a, b, _)) = module.arrays_2d.get(&name) {
            vec![a, b]
        } else {
            module.arrays_nd.get(&name)?.0.clone()
        };
        if rev_indices.len() != shape.len() {
            return None;
        }
        // Sparse rows have no dense array signal to fall back to when
        // a variable select covers more than 64 elements. Only enumerate
        // shapes whose rows have already been materialized.
        let assoc_rows = !module.associative_arrays.is_empty() && {
            let mut first = name.clone();
            for &(lo, hi) in &shape {
                first.push_str(&format!("[{}]", lo.min(hi)));
            }
            module.associative_arrays.contains_key(&first)
        };
        let mut total: u64 = 1;
        let choices: Vec<Vec<i64>> = shape
            .iter()
            .zip(rev_indices)
            .map(|(&(left, right), index)| {
                let lo = left.min(right);
                let hi = left.max(right);
                match Self::constant_array_index(index, module) {
                    Some(i) if (lo..=hi).contains(&i) => Some(vec![i]),
                    Some(_) => Some(Vec::new()),
                    None => {
                        total = total.saturating_mul(lo.abs_diff(hi) + 1);
                        if total > 64 && (!assoc_rows || total > module.associative_arrays.len() as u64) {
                            None
                        } else {
                            Some((lo..=hi).collect())
                        }
                    }
                }
            })
            .collect::<Option<Vec<_>>>()?;
        if choices.iter().any(Vec::is_empty) {
            return Some(Vec::new());
        }
        let mut names = vec![name];
        for dim in choices {
            let mut next = Vec::with_capacity(names.len().saturating_mul(dim.len()));
            for prefix in names {
                for index in &dim {
                    next.push(format!("{}[{}]", prefix, index));
                }
            }
            names = next;
        }
        Some(names)
    }

    /// Enumerate the per-element dependency names of an unpacked-array slice
    /// with constant bounds (`arr[2:3]`, `arr[i +: 2]`, `arr[i -: 2]`) into
    /// `out`. This stops a comb block reading one region and writing another
    /// region of the SAME array (issue #2028 #6) from collapsing both to the
    /// whole-array name, where the reader would be treated as fully
    /// self-written and dropped from its own sensitivity. Returns false when
    /// the bounds are not constant or the base is not the target, leaving the
    /// caller to fall back to whole-array registration.
    fn collect_const_unpacked_slice_elements(
        name: &str,
        kind: &crate::ast::expr::RangeKind,
        left: &Expression,
        right: &Expression,
        module: &ElaboratedModule,
        out: &mut HashSet<String>,
    ) -> bool {
        use crate::ast::expr::RangeKind;
        let (Some(a), Some(b)) = (
            Self::constant_array_index(left, module),
            Self::constant_array_index(right, module),
        ) else {
            return false;
        };
        // For an unpacked array the `:`, `+:`, `-:` bounds name the actual
        // conflict: `arr[2:3]` covers indices 2 and 3; `arr[4 +: 2]` covers
        // 4..5; `arr[7 -: 3]` covers 5..7.
        let (lo, hi) = match kind {
            RangeKind::Constant => (a.min(b), a.max(b)),
            RangeKind::IndexedUp if b > 0 => (a, a + b - 1),
            RangeKind::IndexedDown if b > 0 => (a - (b - 1), a),
            _ => return false,
        };
        let (lo, hi) = (lo.min(hi), lo.max(hi));
        for i in lo..=hi {
            out.insert(format!("{}[{}]", name, i));
        }
        true
    }

    /// Is comb read `r` (an element name as `collect_stmt_reads` spells it,
    /// `mem[5]` / `mem[1][2]`) a cell of a memory stored without element
    /// names — the packed arena's, or an unnamed bulk array's? Tried bare,
    /// then under the block's scopes.
    pub(super) fn read_names_unnamed_cell(
        &self,
        r: &str,
        scope_hint: Option<&str>,
        scope: &str,
    ) -> bool {
        if !r.ends_with(']') {
            return false;
        }
        let mut cands: Vec<std::borrow::Cow<'_, str>> = vec![std::borrow::Cow::Borrowed(r)];
        if let Some(sc) = scope_hint {
            cands.push(format!("{}.{}", sc, r).into());
        }
        if !scope.is_empty() && Some(scope) != scope_hint {
            cands.push(format!("{}.{}", scope, r).into());
        }
        for c in &cands {
            if self.signal_name_to_id.contains_key(c) {
                return false;
            }
            let mut base: &str = c;
            while let Some(p) = base.rfind('[') {
                base = &base[..p];
                if self.array_first_id.contains_key(base)
                    || self.array_nd_first_id.contains_key(base)
                {
                    return self.array_has_unnamed_cells(base);
                }
                if !base.ends_with(']') {
                    break;
                }
            }
        }
        false
    }

    /// Resolve a collected READ name to a signal id, falling back to
    /// stripping trailing member segments.
    ///
    /// §7.2: a packed struct is ONE signal (`st`), but a member read collects
    /// as `st.m` — a name nothing in the table matches. The entry then simply
    /// lost the dependency, so an `always_comb` whose only input was a struct
    /// member (`bc = st.m[8];`) computed once at time 0 and froze: stale but
    /// KNOWN values, with no X anywhere to flag the miss. Stripping from the
    /// RIGHT (`u.bus.m` → `u.bus`) finds the signal that actually carries the
    /// member's bits — a write to any part of it marks it dirty, which is
    /// exactly the §9.2.2.2 longest-static-prefix sensitivity.
    pub(super) fn resolve_read_name(&self, name: &str, top_prefix: &str) -> Option<usize> {
        self.resolve_read_name_and_key(name, top_prefix)
            .map(|(id, _)| id)
    }

    /// §23.6, §27.6: elaboration gives each instance, instance array and
    /// generate block a 1-bit placeholder signal under its name, so that
    /// hierarchical names through it validate. The placeholder names a
    /// scope: nothing writes it, and no read depends on it. It is made only
    /// for a name that has no signal yet: a compilation-unit variable of the
    /// same name (§3.12.1) keeps the signal, which is written like any
    /// other. A name that a variable or net declaration owns is therefore
    /// never a placeholder.
    pub(super) fn is_scope_placeholder(&self, id: usize, name: &str) -> bool {
        if self.signal_widths.get(id) != Some(&1)
            || self.module.var_decl_types.get(name).is_some()
            || self.module.nets.contains(name)
        {
            return false;
        }
        if self.instance_index_by_path(name).is_some() {
            return true;
        }
        // An instance array: its elements carry the paths (`u[0]`).
        let elems = format!("{name}[");
        let order = &self.instance_path_order;
        let pos =
            order.partition_point(|&i| self.module.instances[i].path.as_str() < elems.as_str());
        if order
            .get(pos)
            .is_some_and(|&i| self.module.instances[i].path.starts_with(elems.as_str()))
        {
            return true;
        }
        self.module
            .signals
            .get(name)
            .and_then(|s| s.type_name.as_deref().map(String::as_str))
            .is_some_and(|t| t == "$genblock" || self.module.interfaces.contains(t))
    }

    /// §7.2, §7.3, §8.4, §25.9: whether a dotted read that goes past `key`
    /// can name an item of what is declared under it: a member of a struct
    /// or union, a property of a class object, an item of an interface or a
    /// virtual interface, or a method of an enum, a string or an array. An
    /// integral or real variable has no such item. A compilation-unit
    /// variable that keeps the name of an instance (§3.12.1) is one: a read
    /// past it (`u.C.a`, a static property of a class declared in the
    /// instance `u`) names an item of the instance. A name with no declared
    /// type answers yes.
    pub(super) fn may_have_members(&self, key: &str) -> bool {
        self.module.var_decl_types.get(key).is_none_or(|dt| {
            !matches!(
                self.resolve_dt_ref(dt),
                DataType::IntegerVector { .. }
                    | DataType::IntegerAtom { .. }
                    | DataType::Real { .. }
                    | DataType::Implicit { .. }
            )
        })
    }

    /// §3.12.1: the name under which the variable that `$unit::x` (or
    /// `$unit::x.m`) reads is kept, without the prefix. A read keeps the
    /// prefix in some scopes (the top module's, for one), but elaboration
    /// stores the compilation-unit variable as `$unit::x` only when a variable
    /// of the top module takes `x`; otherwise it keeps `x`, also when an
    /// instance or an interface instance has the name. None when no
    /// declaration owns `x`, or when `$unit::x` is a signal of its own.
    pub(super) fn unit_read_name<'a>(&self, r: &'a str) -> Option<&'a str> {
        let rest = r.strip_prefix("$unit::")?;
        let base = rest.split(['.', '[']).next()?;
        if self
            .signal_name_to_id
            .contains_key(&format!("$unit::{base}"))
        {
            return None;
        }
        (self.signal_name_to_id.contains_key(base)
            && (self.module.var_decl_types.get(base).is_some() || self.module.nets.contains(base)))
        .then_some(rest)
    }

    /// §3.12.1, §9.2.2.2.1(b): `self_written_read` for a `$unit::x` read of
    /// a block in `scope` that writes the compilation-unit variable as `x`
    /// (`acc = 0; ...; y = $unit::acc;` in the top module). The names differ,
    /// but the read and the write reach the same variable, which the block
    /// must not wait on. Its reads, writes and their origins are judged in
    /// the bare spelling, under which the variable is stored. A scope of the
    /// block that declares its own `x` keeps the two apart: its `x` is the
    /// local variable, not the compilation-unit one.
    pub(super) fn self_written_unit_read(
        &self,
        r: &str,
        scope: &str,
        reads: &HashSet<String>,
        writes: &HashSet<String>,
        origins: &ImplicitReadOrigins,
    ) -> bool {
        let Some(rest) = self.unit_read_name(r) else {
            return false;
        };
        let base = rest.split(['.', '[']).next().unwrap_or(rest);
        let mut s = scope;
        while !s.is_empty() {
            if self.signal_name_to_id.contains_key(&format!("{s}.{base}")) {
                return false;
            }
            s = s.rfind('.').map_or("", |p| &s[..p]);
        }
        let bare = |n: &String| self.unit_read_name(n).unwrap_or(n.as_str()).to_string();
        let mut packed: HashMap<String, PackedAccesses> = HashMap::default();
        for (name, access) in &origins.packed {
            let own = packed.entry(bare(name)).or_default();
            own.width = own.width.max(access.width);
            own.reads.extend_from_slice(&access.reads);
            own.writes.extend_from_slice(&access.writes);
        }
        let origins = ImplicitReadOrigins {
            whole: origins.whole.iter().map(bare).collect(),
            whole_writes: origins.whole_writes.iter().map(bare).collect(),
            packed,
        };
        let reads: HashSet<String> = reads.iter().map(bare).collect();
        let writes: HashSet<String> = writes.iter().map(bare).collect();
        Self::self_written_read(rest, &reads, &writes, &origins)
    }

    /// §7.2: whether `name` is an unpacked struct, or an element of an
    /// unpacked array of them, whose members are signals of their own.
    pub(super) fn is_unpacked_struct_holder(&self, name: &str) -> bool {
        if self.unpacked_struct_sens.contains_key(name) {
            return true;
        }
        let mut base = name;
        loop {
            if let Some(dt) = self.module.var_decl_types.get(base) {
                return matches!(
                    self.resolve_dt_ref(dt),
                    DataType::Struct(su) if !su.packed
                        && matches!(su.kind, crate::ast::types::StructUnionKind::Struct)
                );
            }
            match base
                .strip_suffix(']')
                .and_then(|b| b.rfind('[').map(|i| &b[..i]))
            {
                Some(b) => base = b,
                None => return false,
            }
        }
    }

    pub(super) fn resolve_read_name_and_key<'a>(
        &self,
        name: &'a str,
        top_prefix: &str,
    ) -> Option<(usize, &'a str)> {
        if let Some(&id) = self.signal_name_to_id.get(name) {
            return Some((id, name));
        }
        if let Some(stripped) = name.strip_prefix(top_prefix) {
            if let Some(&id) = self.signal_name_to_id.get(stripped) {
                return Some((id, stripped));
            }
        }
        let mut rest = name;
        while let Some(cut) = rest.rfind('.') {
            rest = &rest[..cut];
            if let Some(&id) = self.signal_name_to_id.get(rest) {
                return Some((id, rest));
            }
            if let Some(stripped) = rest.strip_prefix(top_prefix) {
                if let Some(&id) = self.signal_name_to_id.get(stripped) {
                    return Some((id, stripped));
                }
            }
        }
        None
    }

    /// Resolve a whole unpacked-array read `r` (`a`, `u.lane[0].payload`, `top.a`)
    /// qualified by `scopes`, then as `r`, then without `top_prefix`, returning its
    /// contiguous `signal_table` range or `PackedMem` segment without allocating O(N) names.
    pub(super) fn resolve_whole_array_read(
        &self,
        r: &str,
        scopes: &[Option<&str>],
        top_prefix: &str,
    ) -> Option<WholeArrayRead> {
        let qualified = scopes.iter().flatten().map(|s| format!("{s}.{r}"));
        let bare =
            std::iter::once(r.to_string()).chain(r.strip_prefix(top_prefix).map(str::to_string));
        // Try the bare/absolute name FIRST, then scope-qualified candidates.
        // The read name `r` reaching here is already final (relative reads
        // were rewritten to their instance prefix, e.g. `u.source`), so a
        // bare match is authoritative — a top-level `source` must not be
        // hijacked by a spurious scope hint that happens to name a same-
        // named array in a child instance (`u.source`). Scope-qualified
        // candidates only apply when the bare name does NOT resolve (a
        // genuinely relative member reference).
        for cand in bare.chain(qualified) {
            if self.has_dynamic_array(&cand)
                || self.has_queue_var(&cand)
                || self.has_assoc_entry(&cand)
            {
                continue;
            }
            if let Some(&(first_id, lo, hi)) = self.array_first_id.get(cand.as_str()) {
                if is_packed_id(first_id) {
                    return Some(WholeArrayRead::PackedSeg(packed_mem::packed_seg_idx(
                        first_id,
                    )));
                }
                let count = (hi - lo + 1).max(0) as usize;
                let end = first_id.saturating_add(count).min(self.signal_table.len());
                return Some(WholeArrayRead::Signals {
                    first_id,
                    count: end.saturating_sub(first_id),
                });
            }
            if let Some((first_id, shape)) = self.array_nd_first_id.get(cand.as_str()) {
                if is_packed_id(*first_id) {
                    return Some(WholeArrayRead::PackedSeg(packed_mem::packed_seg_idx(
                        *first_id,
                    )));
                }
                let count = shape.iter().fold(1usize, |acc, &(lo, hi)| {
                    acc.saturating_mul((hi - lo + 1).max(0) as usize)
                });
                let end = first_id.saturating_add(count).min(self.signal_table.len());
                return Some(WholeArrayRead::Signals {
                    first_id: *first_id,
                    count: end.saturating_sub(*first_id),
                });
            }
        }
        None
    }

    /// #1108, #1110, §7.4, §10.3.2: the element signals of a whole
    /// unpacked-array read `r` (`a`, `u.lane[0].payload`, `top.a`), looked
    /// up qualified by each of `scopes`, then as `r`, then without the top
    /// module's name (`top_prefix`: the signal table keys top-level names
    /// bare). `Some(None)`: an array of the packed arena, which has no
    /// per-cell signal ids to depend on.
    pub(super) fn whole_array_read_ids(
        &self,
        r: &str,
        scopes: &[Option<&str>],
        top_prefix: &str,
    ) -> Option<Option<Vec<usize>>> {
        match self.resolve_whole_array_read(r, scopes, top_prefix)? {
            WholeArrayRead::PackedSeg(_) => Some(None),
            WholeArrayRead::Signals { first_id, count } => {
                Some(Some((first_id..first_id + count).collect()))
            }
        }
    }

    /// Append the ids of `ids` that `rids` does not hold yet, in linear time
    /// (a whole-array read can name thousands of element signals).
    pub(super) fn extend_new_ids(rids: &mut Vec<usize>, ids: Vec<usize>) {
        let have: HashSet<usize> = rids.iter().copied().collect();
        rids.extend(ids.into_iter().filter(|id| !have.contains(id)));
    }

    /// Names of ROOT-marked identifiers (`root = Some("$root")`) in an
    /// expression — substituted port actuals whose bare name collides with a
    /// child declaration (core rewrite_expr_impl, issue #128). These resolve
    /// absolutely; the CA dependency machinery uses this set to keep the
    /// scope-candidate requalification off them.
    pub(super) fn collect_rooted_ident_names(e: &Expression, out: &mut HashSet<String>) {
        match &e.kind {
            ExprKind::Ident(h) => {
                if h.root.is_some() {
                    let name = h
                        .path
                        .iter()
                        .map(|s| s.name.name.as_str())
                        .collect::<Vec<_>>()
                        .join(".");
                    out.insert(name);
                }
                for seg in &h.path {
                    for sel in &seg.selects {
                        Self::collect_rooted_ident_names(sel, out);
                    }
                }
            }
            ExprKind::Binary { left, right, .. } => {
                Self::collect_rooted_ident_names(left, out);
                Self::collect_rooted_ident_names(right, out);
            }
            ExprKind::Unary { operand, .. } => Self::collect_rooted_ident_names(operand, out),
            ExprKind::Paren(inner) => Self::collect_rooted_ident_names(inner, out),
            ExprKind::NamedArg(bx_named_arg) if bx_named_arg.expr.is_some() => { let Some(inner) = bx_named_arg.expr.as_ref() else { unreachable!() }; Self::collect_rooted_ident_names(inner, out) },
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                Self::collect_rooted_ident_names(condition, out);
                Self::collect_rooted_ident_names(then_expr, out);
                Self::collect_rooted_ident_names(else_expr, out);
            }
            ExprKind::Concatenation(parts) => {
                for p in parts {
                    Self::collect_rooted_ident_names(p, out);
                }
            }
            ExprKind::Replication(bx_replication1) => {let (count, exprs) = (&bx_replication1.count, &bx_replication1.exprs);
                Self::collect_rooted_ident_names(count, out);
                for p in exprs {
                    Self::collect_rooted_ident_names(p, out);
                }
            }
            ExprKind::Index { expr, index } => {
                Self::collect_rooted_ident_names(expr, out);
                Self::collect_rooted_ident_names(index, out);
            }
            ExprKind::RangeSelect(bx_range_select4) => {let (expr, left, right) = (&bx_range_select4.expr, &bx_range_select4.left, &bx_range_select4.right);
                Self::collect_rooted_ident_names(expr, out);
                Self::collect_rooted_ident_names(left, out);
                Self::collect_rooted_ident_names(right, out);
            }
            ExprKind::MemberAccess(bx_member_access6) => { let expr = &bx_member_access6.expr; Self::collect_rooted_ident_names(expr, out) },
            ExprKind::Call(bx_call1) => {let (func, args) = (&bx_call1.func, &bx_call1.args);
                Self::collect_rooted_ident_names(func, out);
                for a in args {
                    Self::collect_rooted_ident_names(a, out);
                }
            }
            ExprKind::SystemCall(bx_system_call2) => {let args = &bx_system_call2.args;
                for a in args {
                    Self::collect_rooted_ident_names(a, out);
                }
            }
            ExprKind::AssignmentPattern(items) => {
                for it in items {
                    Self::collect_rooted_ident_names(it.expr(), out);
                }
            }
            ExprKind::TypedPattern { pattern, .. } => {
                Self::collect_rooted_ident_names(pattern, out)
            }
            ExprKind::Inside(bx_inside) => {let (expr, ranges) = (&bx_inside.expr, &bx_inside.ranges);
                Self::collect_rooted_ident_names(expr, out);
                for r in ranges {
                    Self::collect_rooted_ident_names(r, out);
                }
            }
            _ => {}
        }
    }

    /// §14.13: the hidden sample mirror of clockvar `leaf` of block `cb`. A
    /// block of a module or interface INSTANCE (`bus.cb`) names its signals
    /// by their inlined path (`bus.data`), so `bus.cb.data` matches the
    /// signal whose last segment is `data`.
    pub(super) fn clocking_mirror_name(module: &ElaboratedModule, cb: &str, leaf: &str) -> String {
        let sig = module.clocking_blocks.get(cb).and_then(|cd| {
            cd.signals
                .iter()
                .find(|s| s.name.name == leaf)
                .or_else(|| {
                    cd.signals
                        .iter()
                        .find(|s| s.name.name.rsplit('.').next() == Some(leaf))
                })
                .map(|s| s.name.name.as_str())
        });
        format!("{}{}.{}", CB_SAMPLE_PREFIX, cb, sig.unwrap_or(leaf))
    }

    /// §14.10, §9.4.2: an event control naming clocking block `cb`, as
    /// `@(cb)` or `@cb`, waits for the block's clocking event: its clock
    /// signal on the edge the block declares.
    fn clocking_event_sens(&self, cb: &str, iff: Option<Rc<Expression>>) -> Option<Sensitivity> {
        let (clk, _) = self.clocking_meta.get(cb)?;
        // §7.2.1: a member of a packed structure is a part of the structure's
        // signal, as it is in an ordinary event control below.
        let member = (!self.signal_name_to_id.contains_key(clk.as_str()))
            .then(|| self.packed_leaf_of_hier(clk))
            .flatten();
        let (signal_name, value_of) = match member {
            Some((base, ..)) => {
                let span = crate::ast::Span::dummy();
                let segs = clk.split('.').map(|seg| crate::ast::expr::HierPathSegment {
                    name: crate::ast::Identifier {
                        name: seg.to_string(),
                        span,
                    },
                    selects: Vec::new(),
                    scoped: false,
                });
                let clock = Self::hier_ident_expr(segs.collect(), span);
                (base, Some(Rc::new(clock)))
            }
            None => (clk.clone(), None),
        };
        Some(Sensitivity {
            signal_name,
            edge: self
                .clocking_edge
                .get(cb)
                .copied()
                .unwrap_or(EdgeKind::Posedge),
            iff,
            value_of,
        })
    }

    fn clockvar_member_sensitivity(
        &self,
        segs: &[&str],
        expr: &Expression,
        edge: EdgeKind,
        iff: Option<Rc<Expression>>,
    ) -> Option<Sensitivity> {
        let (block, clockvar) = self.clocking_member_split(segs)?;
        let mirror = Self::clocking_mirror_name(&self.module, &block, segs[clockvar]);
        self.signal_name_to_id.contains_key(mirror.as_str()).then(|| Sensitivity {
            signal_name: mirror,
            edge,
            iff,
            value_of: Some(Rc::new(expr.clone())),
        })
    }

    /// The sensitivity to `e`, a chain of `clocking_member_chain` under any
    /// further selects.
    fn clocking_chain_sensitivity(
        &self,
        e: &Expression,
        edge: EdgeKind,
        iff: Option<Rc<Expression>>,
    ) -> Option<Sensitivity> {
        if self.clocking_meta.is_empty() {
            return None;
        }
        let names = Self::member_chain_names(e)?;
        let segs: Vec<&str> = names.iter().map(String::as_str).collect();
        self.clockvar_member_sensitivity(&segs, e, edge, iff)
    }

    /// The key of the clocking block that the path `segs` names from the
    /// design's root: as written, or without a leading `$root` and top
    /// module name (`top.i.cb` is `i.cb`, §23.6).
    pub(super) fn rooted_clocking_key(module: &ElaboratedModule, segs: &[&str]) -> Option<String> {
        let key = |segs: &[&str]| {
            let raw = segs.join(".");
            module.clocking_blocks.contains_key(&raw).then_some(raw)
        };
        if let Some(raw) = key(segs) {
            return Some(raw);
        }
        let rest = match segs.split_first()? {
            (&"$root", rest) => rest,
            _ => segs,
        };
        match rest.split_first()? {
            (head, tail) if *head == module.name && !tail.is_empty() => key(tail),
            _ if rest.len() < segs.len() => key(rest),
            _ => None,
        }
    }

    /// §14.13: note the hidden samples a clockvar read (`cb.s.v`, `cb.v[i]`)
    /// depends on, and the reads of its indices; `false` for any other
    /// expression.
    fn collect_clocking_reads(
        expr: &Expression,
        module: &ElaboratedModule,
        reads: &mut HashSet<String>,
    ) -> bool {
        // The path below the selects, and the selects next to it.
        let mut indices: Vec<&Expression> = Vec::new();
        let mut operands: Vec<&Expression> = Vec::new();
        let mut base = expr;
        loop {
            match &base.kind {
                ExprKind::Index { expr, index } => {
                    indices.push(index);
                    operands.push(index);
                    base = expr;
                }
                ExprKind::RangeSelect(r) => {
                    indices.clear();
                    operands.extend([&*r.left, &*r.right]);
                    base = &r.expr;
                }
                _ => break,
            }
        }
        // §27.6: `gen[1].cb.v` reads the block of copy 1.
        // Try each path shape in turn: `clocking_term_segs` also matches
        // `cb.st[1].x` (putting `[1]` into the member name `st[1]`), so
        // fall through to `member_chain_names` when no block+signal matches.
        for segs in [
            Self::flatten_member_path(base),
            Self::clocking_term_segs(base),
            Self::member_chain_names(base),
        ]
        .into_iter()
        .flatten()
        {
            let refs: Vec<&str> = segs.iter().map(String::as_str).collect();
            // The sampled expression can select a packed member of the clockvar.
            // Resolve the longest block prefix and watch the full sample so
            // writes to its fields wake dependent logic.
            for clockvar in (1..refs.len()).rev() {
                let Some(block) = Self::rooted_clocking_key(module, &refs[..clockvar]) else {
                    continue;
                };
                let member = refs[clockvar];
                let Some(sig) = module.clocking_blocks[&block]
                    .signals
                    .iter()
                    .find(|signal| signal.name.name.rsplit('.').next() == Some(member))
                else {
                    continue;
                };
                let sample = Self::clocking_mirror_name(module, &block, member);
                // §7.4: an unpacked-array input has one sample per element.
                match Self::clocking_array_selects(module, &Self::clocking_signal_net(sig)) {
                    None => {
                        reads.insert(sample);
                    }
                    Some(elements) => {
                        let mut wanted = String::new();
                        for index in indices.iter().rev() {
                            let Some(i) = Self::constant_array_index(index, module) else {
                                break;
                            };
                            use std::fmt::Write as _;
                            let _ = write!(wanted, "[{i}]");
                        }
                        reads.extend(
                            elements
                                .iter()
                                .filter(|e| wanted.starts_with(e.as_str()) || e.starts_with(&wanted))
                                .map(|e| format!("{sample}{e}")),
                        );
                    }
                }
                for operand in operands {
                    Self::collect_expr_reads(operand, module, reads);
                }
                return true;
            }
        }
        false    }

    pub(super) fn collect_expr_reads(
        expr: &Expression,
        module: &ElaboratedModule,
        reads: &mut HashSet<String>,
    ) {
        if Self::packed_region_select(expr)
            && WHOLE_READS.with(|c| c.borrow().is_some())
            && let Some(selection) = Self::packed_sensitivity_selection(expr, module)
        {
            note_packed_access(&selection, false);
            reads.insert(selection.name);
            Self::collect_lhs_index_reads(expr, module, reads);
            return;
        }
        // §14.13: a clocking-signal read (`cb.sig`, `iface.cb.sig`, either the
        // flat-Ident or MemberAccess shape) depends on the hidden sample mirror,
        // NOT on the underlying net — the sample only moves at the block's clock
        // edge. Registering the net instead made `always @(cb.sig)` re-fire on
        // the net's own (possibly mid-cycle) changes.
        //
        // PERF: `flatten_member_path` clones every path segment into a fresh
        // `Vec<String>` and the `cb` join allocates again, on EVERY expression
        // node of the design. With no clocking block declared anywhere the
        // `contains_key` below can never hit, so the whole probe is dead work —
        // skip it. Behaviour is identical: an empty map answers `false`.
        if !module.clocking_blocks.is_empty() && Self::collect_clocking_reads(expr, module, reads) {
            return;        }
        match &expr.kind {
            ExprKind::Ident(hier) => {
                let name = Self::resolve_hier_name_static(hier, module);
                // A packed struct/union member (`bar.bar0`) parses as a dotted
                // hierarchical Ident but has no leaf signal — its value is a bit
                // slice of the parent. Register the parent (when it is an actual
                // signal) so a whole-struct write (`bar = ...`) re-fires readers
                // like `assign foo = bar.bar0`. Without it the dotted name never
                // receives a change event and the reader stays X.
                // A COLLECTION query/reduction (`q.sum()`, `d.size()`)
                // parses as a dotted Ident but is NOT a member signal: the
                // name `q.sum` resolves to nothing, so the entry depended on
                // something that never exists. A continuous assign survived
                // that by accident (an unresolved read re-evaluates on every
                // settle); an `always_comb` reading `q.sum()` never re-fired
                // on an element write and returned 0 forever. Depend on what
                // element writes actually mark: the elements themselves, plus
                // the `.size` proxy for resize.
                if let Some(dot) = name.rfind('.') {
                    let (base, meth) = (&name[..dot], &name[dot + 1..]);
                    // A fixed unpacked array's reduction (`m.sum()`, #1997
                    // M16) is the same shape: its elements own signal ids,
                    // and an element write marks exactly those — depend on
                    // them. The `.size` proxy exists only for the resizable
                    // collections (a fixed array's size never changes), so
                    // it is registered for those alone.
                    let resizable = module.dynamic_arrays.contains(base)
                        || module.queue_vars.contains(base)
                        || module.associative_arrays.contains_key(base);
                    // §7.9.3: exists() reads membership. Insertion and
                    // deletion dirty the associative array's size proxy.
                    if meth == "exists" && module.associative_arrays.contains_key(base) {
                        reads.insert(format!("{base}.size"));
                        return;
                    }
                    if matches!(
                        meth,
                        "sum" | "product" | "min" | "max" | "and" | "or" | "xor" | "size" | "num"
                    ) && (resizable || module.arrays.contains_key(base))
                    {
                        let base = base.to_string();
                        if resizable {
                            reads.insert(format!("{}.size", base));
                        }
                        if let Some((lo, hi, _)) = module.arrays.get(&base) {
                            for i in *lo..=*hi {
                                reads.insert(format!("{}[{}]", base, i));
                            }
                        }
                        return;
                    }
                }
                if let Some(dot) = name.rfind('.') {
                    let parent = &name[..dot];
                    if !module.signals.contains_key(&name)
                        && (module.signals.contains_key(parent)
                            || module.packed_struct_fields.contains_key(parent))
                    {
                        reads.insert(parent.to_string());
                    }
                }
                note_whole_read(&name);
                // Whole fixed unpacked arrays register only the base array name
                // here (#1716); downstream dependency resolution maps the base
                // to element IDs, packed segments, or signal ranges in O(1)
                // string allocations instead of materializing per-element strings.
                reads.insert(name);
            }
            ExprKind::Index { expr: base, index } => {
                if let ExprKind::Ident(hier) = &base.kind {
                    let name = Self::resolve_hier_name_static(hier, module);
                    // A dynamic array / queue keeps its elements in the runtime
                    // map with no per-element id — depend on the `.size` proxy,
                    // which every mutation marks dirty (see Simulator::new).
                    if module.dynamic_arrays.contains(&name)
                        || (module.associative_arrays.contains_key(&name)
                            && !module.arrays.contains_key(&name)
                            && !module.arrays_2d.contains_key(&name)
                            && !module.arrays_nd.contains_key(&name))
                    {
                        // §9.2.2.2: an ASSOCIATIVE array had no proxy at all,
                        // so a comb block reading `aa[k]` recorded NO
                        // dependency and never re-fired. It now shares the
                        // `.size` proxy the dynamic/queue case uses.
                        reads.insert(format!("{}.size", name));
                        // ...but the proxy is only touched when the collection
                        // RESIZES. A dynamic array is registered in
                        // `module.arrays` as well, so its elements own signal
                        // ids, and an element STORE marks those ids -- never
                        // the proxy. Depending on the proxy alone left a reader
                        // of `d[i]` frozen on whatever it saw during the time-0
                        // settle: every later write, blocking or NBA, marked an
                        // id nothing depended on. (A write issued BEFORE that
                        // settle appeared to work, which is what made this look
                        // NBA-specific.) Record the element dependency too,
                        // exactly as the fixed-array arm below does.
                        if let Some((lo, hi, _)) = module.arrays.get(&name) {
                            if let Some(i) = Self::constant_array_index(index, module) {
                                if (*lo..=*hi).contains(&i) {
                                    reads.insert(format!("{}[{}]", name, i));
                                }
                            } else {
                                for i in *lo..=*hi {
                                    reads.insert(format!("{}[{}]", name, i));
                                }
                            }
                        }
                    } else if let Some((lo, hi, _)) = module.arrays.get(&name) {
                        // §9.2.2.2.1: a fixed array of associative arrays has
                        // no scalar row signals. Each row has its own proxy,
                        // dirtied on insertion, replacement and deletion.
                        let assoc_rows = !module.associative_arrays.is_empty()
                            && module.associative_arrays.contains_key(&format!("{name}[{lo}]"));
                        let collection_rows = assoc_rows || ((!module.queue_vars.is_empty() || !module.dynamic_arrays.is_empty()) && {
                            let row = format!("{name}[{lo}]");
                            module.queue_vars.contains(&row) || module.dynamic_arrays.contains(&row)
                        });
                        let suffix = if collection_rows { ".size" } else { "" };
                        if let Some(i) = Self::constant_array_index(index, module) {
                            if (*lo..=*hi).contains(&i) {
                                reads.insert(format!("{name}[{i}]{suffix}"));
                            }
                        } else if collection_rows || lo.abs_diff(*hi) < 64 {
                            for i in *lo..=*hi {
                                reads.insert(format!("{name}[{i}]{suffix}"));
                            }
                        } else {
                            note_whole_read(&name);
                            reads.insert(name);
                        }
                    } else {
                        note_whole_read(&name);
                        reads.insert(name);
                    }
                } else if let Some(elems) = Self::multi_dim_elem_names(base, index, module) {
                    for mut e in elems {
                        if module.associative_arrays.contains_key(&e) || module.queue_vars.contains(&e) || module.dynamic_arrays.contains(&e) {
                            e.push_str(".size");
                        }
                        reads.insert(e);
                    }
                    let mut cur = base.as_ref();
                    while let ExprKind::Index {
                        expr: inner,
                        index: inner_index,
                    } = &cur.kind
                    {
                        if Self::constant_array_index(inner_index, module).is_none() {
                            Self::collect_expr_reads(inner_index, module, reads);
                        }
                        cur = inner;
                    }
                } else {
                    // Non-Ident base (e.g. nested Index, RangeSelect from inlining
                    // `.data(parent[hi:lo])` then sub-module reads `data[i]` →
                    // expression becomes `parent[hi:lo][i]`). Without this recurse,
                    // the underlying signal isn't registered as a dependency and
                    // the comb-entry never re-evaluates when it changes.
                    Self::collect_expr_reads(base, module, reads);
                }
                if Self::constant_array_index(index, module).is_none() {
                    Self::collect_expr_reads(index, module, reads);
                }
            }
            ExprKind::RangeSelect(bx_range_select5) => {let (base, left, right, kind) = (&bx_range_select5.expr, &bx_range_select5.left, &bx_range_select5.right, &bx_range_select5.kind);
                // An unpacked-array slice with constant bounds enumerates its
                // elements (`arr[2]`, `arr[3]`) so a comb block reading one
                // region and writing another of the same array keeps the read
                // region as a real dependency (issue #2028 #6). Without this
                // the slice collapses to the whole-array name and `self_written_read`
                // drops it, so the block never re-fires when the read region
                // changes. Packed and non-constant operand slices keep the
                // whole-base registration below.
                if let ExprKind::Ident(hier) = &base.kind {
                    let base_name = Self::resolve_hier_name_static(hier, module);
                    if module.arrays.contains_key(&base_name)
                        && Self::collect_const_unpacked_slice_elements(
                            &base_name,
                            kind,
                            left,
                            right,
                            module,
                            reads,
                        )
                    {
                        return;
                    }
                }
                Self::collect_expr_reads(base, module, reads);
                Self::collect_expr_reads(left, module, reads);
                Self::collect_expr_reads(right, module, reads);
            }
            ExprKind::Unary { operand, .. } => Self::collect_expr_reads(operand, module, reads),
            // Streaming concat (`{<<{src}}`): the operands are ordinary reads.
            // With no arm here a continuous `assign dst = {<<{src}};` had an
            // EMPTY read set — it sampled X at the time-0 settle and never
            // re-fired when `src` changed, so the target stayed X forever
            // (procedural streaming was always fine; only the dependency
            // collection was blind to it).
            ExprKind::StreamOp(bx_stream_op) => {let (slice_size, exprs) = (&bx_stream_op.slice_size, &bx_stream_op.exprs);
                if let Some(sz) = slice_size {
                    Self::collect_expr_reads(sz, module, reads);
                }
                for e in exprs {
                    Self::collect_expr_reads(e, module, reads);
                }
            }
            ExprKind::Binary { left, right, .. } => {
                Self::collect_expr_reads(left, module, reads);
                Self::collect_expr_reads(right, module, reads);
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                Self::collect_expr_reads(condition, module, reads);
                Self::collect_expr_reads(then_expr, module, reads);
                Self::collect_expr_reads(else_expr, module, reads);
            }
            ExprKind::Concatenation(exprs) => {
                for e in exprs {
                    Self::collect_expr_reads(e, module, reads);
                }
            }
            ExprKind::AssignmentPattern(parts) => {
                for p in parts {
                    Self::collect_expr_reads(p.expr(), module, reads);
                }
            }
            ExprKind::TypedPattern { pattern, .. } => {
                Self::collect_expr_reads(pattern, module, reads)
            }
            ExprKind::Replication(bx_replication2) => {let (count, exprs) = (&bx_replication2.count, &bx_replication2.exprs);
                Self::collect_expr_reads(count, module, reads);
                for e in exprs {
                    Self::collect_expr_reads(e, module, reads);
                }
            }
            ExprKind::Call(bx_call2) => {let (func, args) = (&bx_call2.func, &bx_call2.args);
                // Resolve called task or function ports so §9.2.2.2.1 `output`
                // actuals are excluded from implicit reads (and recorded as
                // writes for `always_comb`) instead of self-retriggering (#1716).
                let resolved_task = match &func.kind {
                    ExprKind::Ident(hier) => {
                        let full = Self::resolve_hier_name_static(hier, module);
                        module.tasks.get(&full).or_else(|| {
                            hier.path
                                .last()
                                .and_then(|seg| module.tasks.get(&seg.name.name))
                        })
                    }
                    _ => None,
                };
                let resolved_fn_ports = if resolved_task.is_none() {
                    if let Some(key) = Self::scoped_function_key(func, module) {
                        module.functions.get(&key).map(|f| f.ports.as_slice())
                    } else if let ExprKind::Ident(hier) = &func.kind {
                        let full = Self::resolve_hier_name_static(hier, module);
                        module
                            .functions
                            .get(&full)
                            .or_else(|| {
                                hier.path
                                    .last()
                                    .and_then(|seg| module.functions.get(&seg.name.name))
                            })
                            .map(|f| f.ports.as_slice())
                    } else {
                        None
                    }
                } else {
                    None
                };
                let callee_ports = resolved_task
                    .map(|t| t.ports.as_slice())
                    .or(resolved_fn_ports);
                // #1126: the name of a called user function/task is not an
                // operand (§10.3.2, §13.4.1); as a read it resolves to no
                // signal, and a continuous assignment with an unresolved
                // read is evaluated at every settle.
                let static_method = Self::resolve_call_class_method(func, module);
                if resolved_task.is_none()
                    && static_method.is_none()
                    && !Self::names_user_function(func, module)
                {
                    Self::collect_expr_reads(func, module, reads);
                }
                for (idx, a) in args.iter().enumerate() {
                    let is_output_formal = callee_ports
                        .and_then(|ps| ps.get(idx))
                        .is_some_and(|p| {
                            matches!(p.direction, crate::ast::types::PortDirection::Output)
                        });
                    if is_output_formal {
                        Self::collect_lhs_index_reads(a, module, reads);
                        CALLEE_WRITES.with(|c| {
                            if let Some(sink) = c.borrow_mut().as_mut() {
                                let outer_origins = WHOLE_READS.with(|w| w.replace(None));
                                Self::collect_lhs_writes(a, module, sink);
                                WHOLE_READS.with(|w| *w.borrow_mut() = outer_origins);
                            }
                        });
                    } else {
                        Self::collect_expr_reads(a, module, reads);
                    }
                }
                // IEEE 1800-2017 §9.2.2.2: an always_comb (and always_latch)
                // is sensitive to EVERY variable read in its evaluation,
                // INCLUDING variables read inside a function it calls. Recurse
                // into the callee body so module vars referenced only inside
                // the function (e.g. `hidden`) join the inferred sensitivity
                // list; without this the block never re-fires when they change.
                // §9.2.2.2 note: `always @*` is sensitive only to the
                // function's ARGUMENTS (collected above), NOT its contents —
                // only always_comb/always_latch descend into the body. The
                // caller signals which mode applies via SKIP_FN_BODY_READS.
                if !SKIP_FN_BODY_READS.with(|c| c.get()) {
                    if let Some((cls_nm, fn_nm)) = static_method {
                        // §9.2.2.2.1: static class method calls `Cls::fn()`
                        // contribute reads of module/design variables and
                        // static class properties inside their body (#1716).
                        Self::collect_static_method_reads(&cls_nm, &fn_nm, module, reads);
                    } else if let Some(key) = Self::scoped_function_key(func, module) {
                        // §26.3: the body of `p::f` is registered as `p::f`.
                        Self::collect_callee_reads(&key, module, reads);
                    } else if let ExprKind::Ident(hier) = &func.kind
                        && let Some(seg) = hier.path.last()
                    {
                        // Prefer the fully-scoped registration: an inlined
                        // instance's call site resolves to `<inst>.<name>`, and
                        // only under THAT key do the body's bare reads get the
                        // instance prefix (see `collect_function_reads`). The
                        // bare key may also exist (from the module definition)
                        // and would collect unprefixed, unresolvable reads.
                        let full = Self::resolve_hier_name_static(hier, module);
                        if full != seg.name.name && module.functions.contains_key(&full) {
                            Self::collect_callee_reads(&full, module, reads);
                        } else {
                            Self::collect_callee_reads(&seg.name.name, module, reads);
                        }
                    }
                }
            }
            ExprKind::SystemCall(bx_system_call3) => {let (name, args) = (&bx_system_call3.name, &bx_system_call3.args);
                // §9.4.2.2 (#1717): `@*` / `always_comb` sensitivity for an
                // intra-assignment event control (`a = @(e) b`, lowered to
                // `$__xz_intra_ev(n, edge, e, b)` / the generalized list marker
                // `$__xz_intra_evl(n, b, N, …)`) reads only the RHS `b`,
                // never the intra-assignment event identifier `e`.
                if let Some((rhs_arg, _)) = Self::intra_event_shape(expr) {
                    if let ExprKind::SystemCall(bx_system_call4) = &expr.kind {let args = &bx_system_call4.args;
                        Self::collect_expr_reads(&args[rhs_arg], module, reads);
                        return;
                    }
                }
                // A named cast `some_type_e'(x)` lowers to
                // `$__xz_named_cast(some_type_e, x)`, where arg 0 is a TYPE
                // name, not a signal. Collecting it as a read leaves a name
                // that can never resolve, which pins `has_unresolved_reads`
                // and re-evaluates the entry on EVERY settle call for the
                // life of the run. Measured on Ibex: 9 of 10 permanently
                // unresolved comb entries were exactly this shape
                // (`csr_num_e`, `pmp_cfg_t`, `ibex_mubi_t`, ...).
                if matches!(name.as_str(), "$size" | "$left" | "$right" | "$low" | "$high" | "$increment")
                    && let Some(array) = args.first().and_then(crate::compiler::scoped_arrays::operand_name)
                    && (module.dynamic_arrays.contains(&array)
                        || module.queue_vars.contains(&array)
                        || module.associative_arrays.contains_key(&array))
                {
                    reads.insert(format!("{array}.size"));
                    for arg in &args[1..] {
                        Self::collect_expr_reads(arg, module, reads);
                    }
                    return;
                }
                let skip_first = name == "$__xz_named_cast";
                for a in args.iter().skip(usize::from(skip_first)) {
                    Self::collect_expr_reads(a, module, reads);
                }
            }
            ExprKind::Paren(e) => Self::collect_expr_reads(e, module, reads),
            // #1110, §13.5.4: an argument bound by name (`f(.a(x))`) reads
            // its actual as a positional one does.
            ExprKind::NamedArg(bx_named_arg1) if bx_named_arg1.expr.is_some() => { let Some(e) = bx_named_arg1.expr.as_ref() else { unreachable!() }; Self::collect_expr_reads(e, module, reads) },
            // §11.4.13: `v inside {a, [lo:hi]}` reads the tested expression
            // AND every set member — none were collected, so a comb/cont
            // assign with an `inside` RHS never re-fired and kept its time-0
            // value forever.
            ExprKind::Inside(bx_inside1) => {let (e, ranges) = (&bx_inside1.expr, &bx_inside1.ranges);
                Self::collect_expr_reads(e, module, reads);
                for r in ranges {
                    Self::collect_expr_reads(r, module, reads);
                }
            }
            ExprKind::Range(a, b) => {
                Self::collect_expr_reads(a, module, reads);
                Self::collect_expr_reads(b, module, reads);
            }
            ExprKind::Matches { expr: e, .. } => {
                Self::collect_expr_reads(e, module, reads);
            }
            // Interface-member access (`intf.member`) and other dotted refs.
            // Recursing only into the base loses the actual signal name —
            // writes to `intf.member` would not re-fire combinational blocks
            // that read it (boot_addr_i stuck at X, AXI fields stale, ...).
            // Flatten the chain into a dotted name and register THAT — do not
            // also re-register every prefix (that quadratics the dep set on
            // deep package/scope chains).
            // Per the engineering notes: do NOT guard on `module.signals`
            // containment — interface members are not yet there at the time
            // this is called.
            ExprKind::MemberAccess(bx_member_access7) => {let (e, member) = (&bx_member_access7.expr, &bx_member_access7.member);
                // §9.2.2.2, §27.6: the storage key of a nested generate
                // member includes the index on every enclosing scope.
                if Self::select_entered_member_shape(expr) {
                    let mut path = Vec::new();
                    if Self::fold_hier_path_segments(expr, &mut path)
                        && path.iter().filter(|segment| !segment.selects.is_empty()).count() >= 2
                    {
                        let hier = HierarchicalIdentifier {
                            root: None,
                            module_scoped: false,
                            path,
                            span: expr.span,
                            cached_signal_id: crate::ast::cache::SignalCache::new(None),
                            cached_resolved_name: crate::ast::cache::NameCache::new(),
                            bound: crate::ast::binding::Bound::UNSET,
                        };
                        let name = Self::resolve_hier_name_static(&hier, module);
                        note_whole_read(&name);
                        reads.insert(name);
                        return;
                    }
                }
                let mut parts: Vec<String> = vec![member.name.clone()];
                let mut cur: &Expression = e.as_ref();
                let mut flattened = false;
                loop {
                    match &cur.kind {
                        ExprKind::MemberAccess(bx_member_access8) => {let (b, m) = (&bx_member_access8.expr, &bx_member_access8.member);
                            parts.push(m.name.clone());
                            cur = b.as_ref();
                        }
                        ExprKind::Ident(h) => {
                            for seg in h.path.iter().rev() {
                                parts.push(seg.name.name.clone());
                            }
                            parts.reverse();
                            let name = parts.join(".");
                            note_whole_read(&name);
                            reads.insert(name);
                            // A member of a PACKED struct/union has no separate
                            // leaf signal — the value lives in the parent's bit
                            // slice. Register the parent when it is an actual
                            // signal so a write to the whole struct (e.g.
                            // `word1 = ...`) re-fires this reader
                            // (`assign foo = word1.high`). Without it the dotted
                            // name never receives a change event.
                            if parts.len() >= 2 {
                                let parent = parts[..parts.len() - 1].join(".");
                                if module.signals.contains_key(&parent)
                                    || module.packed_struct_fields.contains_key(&parent)
                                {
                                    reads.insert(parent);
                                }
                            }
                            flattened = true;
                            break;
                        }
                        _ => break,
                    }
                }
                if !flattened {
                    // `arr[i].field` (and deeper member chains): the leaves are
                    // per-element FIELD signals (`arr[0].field`), and a write
                    // dirties exactly those — register them, for every element
                    // when the index is not constant. Without this the only
                    // registered read was the elementless base and a field
                    // write never re-fired the block. A dynamic array's
                    // elements have no ids; depend on its `.size` proxy.
                    //
                    // §11.5.3 (#ch11): a field select on a CONSTANT-indexed
                    // element is itself a longest static prefix — the block
                    // is sensitive only to that field (`arr[1].f`), not to
                    // the whole element (`arr[1].g`). Recursing into the base
                    // would register `arr[1]`, whose `unpacked_struct_sens`
                    // expansion pulls in every sibling member and over-wakes
                    // the block. So when a constant index already pinned the
                    // precise per-element field, skip the base recursion. A
                    // VARIABLE index (`arr[i].f`) still recurses: its longest
                    // static prefix is the whole array, and the index variable
                    // is read inside the base.
                    let mut already_pinned_field = false;
                    if let ExprKind::Index { expr: ib, index } = &cur.kind {
                        if let ExprKind::Ident(h) = &ib.kind {
                            let name = Self::resolve_hier_name_static(h, module);
                            let suffix = parts.iter().rev().cloned().collect::<Vec<_>>().join(".");
                            if module.dynamic_arrays.contains(&name) {
                                reads.insert(format!("{}.size", name));
                            } else if let Some(&(lo, hi, _)) = module.arrays.get(&name) {
                                if let Some(i) = Self::constant_array_index(index, module) {
                                    if (lo..=hi).contains(&i) {
                                        let elem = format!("{}[{}]", name, i);
                                        if module.associative_arrays.contains_key(&elem)
                                            || module.queue_vars.contains(&elem)
                                            || module.dynamic_arrays.contains(&elem)
                                        {
                                            reads.insert(format!("{elem}.size"));
                                        } else {
                                            reads.insert(format!("{elem}.{suffix}"));
                                        }
                                        already_pinned_field = true;
                                    }
                                } else {
                                    for i in lo..=hi {
                                        reads.insert(format!("{}[{}].{}", name, i, suffix));
                                    }
                                }
                            } else if let Some(i) = Self::constant_array_index(index, module)
                                && !module.var_decl_types.contains_key(&name)
                                && !module.packed_full_dims.contains_key(&name)
                                && !module.packed_struct_fields.contains_key(&name)
                            {
                                // `gl[1].v` — a FOR-generate scope member
                                // (§27.6) or instance-array leaf: the storage
                                // key carries the rendered index. `gl` is
                                // neither a signal nor an array, so this fell
                                // through to depending on the bare label and a
                                // continuous assign reading a for-generate
                                // signal never re-fired (stayed X while the
                                // identical procedural read worked). Register
                                // the flat name unguarded — `module.signals`
                                // may already be drained into the compact
                                // table at this point, and a name that maps to
                                // no id is dropped at id-resolution exactly
                                // like the Ident arm's inserts. Dotted
                                // ancestors cover a packed member whose
                                // storage is the containing struct
                                // (`gl[1].s.field` -> `gl[1].s`).
                                let cand = format!("{}[{}].{}", name, i, suffix);
                                let mut rest = cand.as_str();
                                while let Some(cut) = rest.rfind('.') {
                                    rest = &rest[..cut];
                                    if rest.contains('.') {
                                        reads.insert(rest.to_string());
                                    }
                                }
                                reads.insert(cand);
                                already_pinned_field = true;
                            }
                        }
                    }
                    // Non-Ident base (`(expr).member`, indexed-member, etc.) —
                    // fall back to the prior behavior of recursing into the
                    // base expression so its inner reads get registered.
                    if !already_pinned_field {
                        Self::collect_expr_reads(e, module, reads);
                    }
                }
            }
            _ => {} // Number, StringLiteral, Dollar, Null, etc.
        }
    }

    /// Collect signal names written by an LHS expression.
    /// Targets written by an expression used as a STATEMENT: increment and
    /// decrement operators and an embedded assignment expression. Walks
    /// through parens and into both arms of a comma/concat so a compound
    /// statement expression records every target.
    pub(super) fn collect_expr_stmt_writes(
        e: &Expression,
        module: &ElaboratedModule,
        writes: &mut HashSet<String>,
    ) {
        match &e.kind {
            ExprKind::Paren(inner) => Self::collect_expr_stmt_writes(inner, module, writes),
            ExprKind::Unary { op, operand }
                if matches!(
                    op,
                    UnaryOp::PreIncr | UnaryOp::PostIncr | UnaryOp::PreDecr | UnaryOp::PostDecr
                ) =>
            {
                Self::collect_lhs_writes(operand, module, writes);
            }
            ExprKind::AssignExpr { lvalue, rvalue } => {
                Self::collect_lhs_writes(lvalue, module, writes);
                Self::collect_expr_stmt_writes(rvalue, module, writes);
            }
            _ => {}
        }
    }

    pub(super) fn collect_lhs_writes(
        lhs: &Expression,
        module: &ElaboratedModule,
        writes: &mut HashSet<String>,
    ) {
        Self::collect_lhs_writes_ex(lhs, module, writes, None)
    }

    /// Whole-array writes report the ARRAY when `arrays` is given, instead of
    /// one interned name per element: a 1M-entry memory produced a million
    /// `String`s here, which the caller turned straight back into a
    /// contiguous id range (0.75 s per SRAM block on a c906 SoC).
    pub(super) fn collect_lhs_writes_ex(
        lhs: &Expression,
        module: &ElaboratedModule,
        writes: &mut HashSet<String>,
        mut arrays: Option<&mut HashSet<String>>,
    ) {
        if Self::packed_region_select(lhs)
            && WHOLE_READS.with(|c| c.borrow().is_some())
            && let Some(selection) = Self::packed_sensitivity_selection(lhs, module)
        {
            note_packed_access(&selection, true);
            writes.insert(selection.name);
            return;
        }
        match &lhs.kind {
            ExprKind::Ident(hier) => {
                let name = Self::resolve_hier_name_static(hier, module);
                WHOLE_READS.with(|c| {
                    if let Some(origins) = c.borrow_mut().as_mut() {
                        origins.whole_writes.insert(name.clone());
                    }
                });
                writes.insert(name);
            }
            ExprKind::Index { expr: base, index } => {
                if let Some(elems) = Self::multi_dim_elem_names(base, index, module) {
                    writes.extend(elems);
                    return;
                }
                match &base.kind {
                    ExprKind::Ident(hier) => {
                        let name = Self::resolve_hier_name_static(hier, module);
                        if let Some(&(lo, hi, _)) = module.arrays.get(&name) {
                            // A CONSTANT index — a literal, or what a genvar
                            // unrolls to — names ONE element. Claiming the
                            // whole array regardless made two generate arms
                            // writing `mem[0]` and `mem[1]` two drivers of
                            // every element, so neither could skip an idle
                            // edge. An index computed at run time still
                            // claims the array, and so does one out of range,
                            // where the fold is the only thing saying so.
                            let single = Self::constant_array_index(index, module)
                                .filter(|i| (lo.min(hi)..=lo.max(hi)).contains(i));
                            if let Some(i) = single {
                                writes.insert(format!("{}[{}]", name, i));
                            } else if let Some(a) = arrays.as_deref_mut() {
                                a.insert(name);
                            } else {
                                for i in lo..=hi {
                                    writes.insert(format!("{}[{}]", name, i));
                                }
                            }
                        } else {
                            writes.insert(name);
                        }
                    }
                    ExprKind::MemberAccess(bx_member_access9) => {let (expr, member) = (&bx_member_access9.expr, &bx_member_access9.member);
                        if let ExprKind::Ident(hier) = &expr.kind {
                            let mut name = Self::resolve_hier_name_static(hier, module);
                            if !name.is_empty() {
                                name.push('.');
                                name.push_str(&member.name);
                                writes.insert(name);
                            }
                        }
                    }
                    // FIX: nested Index/RangeSelect (from inlining sliced port
                    // connections) — recurse to find the underlying signal so
                    // the write is correctly tracked.
                    _ => Self::collect_lhs_writes_ex(base, module, writes, arrays.as_deref_mut()),
                }
            }
            ExprKind::MemberAccess(bx_member_access10) => {let (expr, member) = (&bx_member_access10.expr, &bx_member_access10.member);
                if let ExprKind::Ident(hier) = &expr.kind {
                    let mut name = Self::resolve_hier_name_static(hier, module);
                    if !name.is_empty() {
                        name.push('.');
                        name.push_str(&member.name);
                        writes.insert(name);
                    }
                }
            }
            ExprKind::RangeSelect(bx_range_select6) => {let (base, left, right, kind) = (&bx_range_select6.expr, &bx_range_select6.left, &bx_range_select6.right, &bx_range_select6.kind);
                // Unpacked-array slice write with constant bounds enumerates
                // the elements it covers (`arr[0]`, `arr[1]`) rather than the
                // whole-array name, so a comb block reading a disjoint region
                // of the same array keeps that read as a dependency (issue
                // #2028 #6).
                if let ExprKind::Ident(hier) = &base.kind {
                    let base_name = Self::resolve_hier_name_static(hier, module);
                    if module.arrays.contains_key(&base_name)
                        && Self::collect_const_unpacked_slice_elements(
                            &base_name,
                            kind,
                            left,
                            right,
                            module,
                            writes,
                        )
                    {
                        return;
                    }
                }
                Self::collect_lhs_writes_ex(base, module, writes, arrays.as_deref_mut())
            }
            ExprKind::Concatenation(exprs) => {
                for e in exprs {
                    Self::collect_lhs_writes_ex(e, module, writes, arrays.as_deref_mut());
                }
            }
            _ => {}
        }
    }

    /// Collect reads/writes from a statement (for always @* / always_comb blocks).
    pub(super) fn collect_stmt_reads(
        stmt: &Statement,
        module: &ElaboratedModule,
        reads: &mut HashSet<String>,
        writes: &mut HashSet<String>,
    ) {
        Self::collect_stmt_rw(stmt, module, Some(reads), writes, None)
    }

    /// `reads` is optional — a caller that needs only the write set skips
    /// building read names at all — and `arrays` collects whole-array write
    /// targets instead of one name per element (see `collect_lhs_writes_ex`).
    pub(super) fn collect_stmt_rw(
        stmt: &Statement,
        module: &ElaboratedModule,
        mut reads: Option<&mut HashSet<String>>,
        writes: &mut HashSet<String>,
        mut arrays: Option<&mut HashSet<String>>,
    ) {
        match &stmt.kind {
            StatementKind::BlockingAssign { lvalue, rvalue }
            | StatementKind::NonblockingAssign { lvalue, rvalue, .. } => {
                if let Some(r) = reads.as_deref_mut() {
                    Self::collect_expr_reads(rvalue, module, r)
                };
                let nba = matches!(stmt.kind, StatementKind::NonblockingAssign { .. });
                if nba {
                    NBA_SEEN.with(|c| c.set(true));
                }
                if nba && NBA_TARGETS.with(|c| c.borrow().is_some()) {
                    // Only the names: no write origins (packed ranges, whole
                    // writes) for a target kept out of the write set.
                    let mut targets: HashSet<String> = HashSet::default();
                    let origins = WHOLE_READS.with(|c| c.replace(None));
                    Self::collect_lhs_writes(lvalue, module, &mut targets);
                    WHOLE_READS.with(|c| *c.borrow_mut() = origins);
                    NBA_TARGETS.with(|c| {
                        if let Some(n) = c.borrow_mut().as_mut() {
                            n.extend(targets);
                        }
                    });
                } else {
                    Self::collect_lhs_writes_ex(lvalue, module, writes, arrays.as_deref_mut());
                }
                // Also read the index expression of the LHS if it's an array/range select
                if let Some(r) = reads.as_deref_mut() {
                    Self::collect_lhs_index_reads(lvalue, module, r)
                };
            }
            StatementKind::If {
                condition,
                then_stmt,
                else_stmt,
                ..
            } => {
                if let Some(r) = reads.as_deref_mut() {
                    Self::collect_expr_reads(condition, module, r)
                };
                Self::collect_stmt_rw(
                    then_stmt,
                    module,
                    reads.as_deref_mut(),
                    writes,
                    arrays.as_deref_mut(),
                );
                if let Some(el) = else_stmt {
                    Self::collect_stmt_rw(
                        el,
                        module,
                        reads.as_deref_mut(),
                        writes,
                        arrays.as_deref_mut(),
                    );
                }
            }
            StatementKind::Case { expr, items, .. } => {
                if let Some(r) = reads.as_deref_mut() {
                    Self::collect_expr_reads(expr, module, r)
                };
                for item in items {
                    for pat in &item.patterns {
                        if let Some(r) = reads.as_deref_mut() {
                            Self::collect_expr_reads(pat, module, r)
                        };
                    }
                    if let Some(guard) = &item.guard
                        && let Some(r) = reads.as_deref_mut()
                    {
                        Self::collect_expr_reads(guard, module, r);
                    }
                    Self::collect_stmt_rw(
                        &item.stmt,
                        module,
                        reads.as_deref_mut(),
                        writes,
                        arrays.as_deref_mut(),
                    );
                }
            }
            StatementKind::For {
                init,
                condition,
                step,
                body,
            } => {
                // A loop declaration shadows the surrounding signal only in
                // this frame. Keep free reads from called functions separate.
                let locals: Vec<_> = init.iter().filter_map(|fi| match fi {
                    ForInit::VarDecl {name, ..} => Some((&name.name, writes.contains(&name.name),
                        reads.as_ref().is_some_and(|r| r.contains(&name.name)))),
                    _ => None,
                }).collect();
                let isolate = !locals.is_empty() && reads.is_some() && CALLEE_READS.with(|c| c.borrow().is_none());
                if isolate { CALLEE_READS.with(|c| c.replace(Some(HashSet::default()))); }
                for fi in init {
                    match fi {
                        ForInit::Assign { lvalue, rvalue } => {
                            if let Some(r) = reads.as_deref_mut() {
                                Self::collect_expr_reads(rvalue, module, r)
                            };
                            Self::collect_lhs_writes_ex(
                                lvalue,
                                module,
                                writes,
                                arrays.as_deref_mut(),
                            );
                        }
                        ForInit::VarDecl {
                            name, init: rvalue, ..
                        } => {
                            if let Some(r) = reads.as_deref_mut() {
                                Self::collect_expr_reads(rvalue, module, r)
                            };
                            writes.insert(name.name.clone());
                        }
                    }
                }
                if let Some(c) = condition {
                    if let Some(r) = reads.as_deref_mut() {
                        Self::collect_expr_reads(c, module, r)
                    };
                }
                // Step expressions are typically i = i + 1, parsed as
                // Binary { op: Assign, left, right }. Collect both reads and
                // LHS writes so loop variables are excluded from sensitivity.
                for s in step {
                    if let Some(r) = reads.as_deref_mut() {
                        Self::collect_expr_reads(s, module, r)
                    };
                    if let ExprKind::Binary {
                        op: BinaryOp::Assign,
                        left,
                        ..
                    } = &s.kind
                    {
                        Self::collect_lhs_writes_ex(left, module, writes, arrays.as_deref_mut());
                    }
                }
                Self::collect_stmt_rw(
                    body,
                    module,
                    reads.as_deref_mut(),
                    writes,
                    arrays.as_deref_mut(),
                );
                for (name, written, read) in locals {
                    if !written { writes.remove(name); }
                    if !read && let Some(r) = reads.as_deref_mut() { r.remove(name); }
                }
                if isolate {
                    let free = CALLEE_READS.with(|c| c.take()).unwrap_or_default();
                    if let Some(r) = reads.as_deref_mut() { r.extend(free); }
                }
            }
            StatementKind::SeqBlock { stmts, .. } | StatementKind::ParBlock { stmts, .. } => {
                for s in stmts {
                    Self::collect_stmt_rw(
                        s,
                        module,
                        reads.as_deref_mut(),
                        writes,
                        arrays.as_deref_mut(),
                    );
                }
            }
            StatementKind::Expr(e) => {
                if let Some(r) = reads.as_deref_mut() {
                    Self::collect_expr_reads(e, module, r)
                };
                // An expression STATEMENT can also write: `cnt++`, `--cnt`,
                // and `(x = y)` all assign their target. Only reads were
                // recorded here, so the target survived the implicit
                // sensitivity list (`reads - writes`) and an `always @(*)`
                // that incremented a counter re-triggered itself forever
                // (§9.4.2.2 — a variable assigned by the block is not part of
                // its own inferred sensitivity).
                Self::collect_expr_stmt_writes(e, module, writes);
            }
            StatementKind::While { condition, body }
            | StatementKind::DoWhile { body, condition } => {
                if let Some(r) = reads.as_deref_mut() {
                    Self::collect_expr_reads(condition, module, r)
                };
                Self::collect_stmt_rw(
                    body,
                    module,
                    reads.as_deref_mut(),
                    writes,
                    arrays.as_deref_mut(),
                );
            }
            StatementKind::Forever { body } => {
                Self::collect_stmt_rw(
                    body,
                    module,
                    reads.as_deref_mut(),
                    writes,
                    arrays.as_deref_mut(),
                );
            }
            StatementKind::Repeat { count, body } => {
                if let Some(r) = reads.as_deref_mut() {
                    Self::collect_expr_reads(count, module, r);
                }
                Self::collect_stmt_rw(
                    body,
                    module,
                    reads.as_deref_mut(),
                    writes,
                    arrays.as_deref_mut(),
                );
            }
            StatementKind::Foreach { vars, body, .. } => {
                for v in vars.iter().flatten() {
                    writes.insert(v.name.clone());
                }
                Self::collect_stmt_rw(
                    body,
                    module,
                    reads.as_deref_mut(),
                    writes,
                    arrays.as_deref_mut(),
                );
            }
            // §9.4.2.2: `@*` descends through timing controls (`#d stmt`,
            // `@(ev) stmt`, `wait (cond) stmt`) to collect reads/writes of the
            // guarded statement itself, NOT the delay/event/wait condition.
            StatementKind::TimingControl { stmt: inner, .. }
            | StatementKind::Wait { stmt: inner, .. }
            | StatementKind::RsAction { body: inner } => {
                Self::collect_stmt_rw(
                    inner,
                    module,
                    reads.as_deref_mut(),
                    writes,
                    arrays.as_deref_mut(),
                );
            }
            StatementKind::RandCase { items } => {
                for (weight, s) in items {
                    if let Some(r) = reads.as_deref_mut() {
                        Self::collect_expr_reads(weight, module, r);
                    }
                    Self::collect_stmt_rw(
                        s,
                        module,
                        reads.as_deref_mut(),
                        writes,
                        arrays.as_deref_mut(),
                    );
                }
            }
            StatementKind::WaitOrder { pass, fail, .. } => {
                for branch in [pass, fail].into_iter().flatten() {
                    Self::collect_stmt_rw(
                        branch,
                        module,
                        reads.as_deref_mut(),
                        writes,
                        arrays.as_deref_mut(),
                    );
                }
            }
            StatementKind::ProceduralContinuous(pc) => {
                use crate::ast::stmt::ProceduralContinuous as PC;
                if let Some(r) = reads.as_deref_mut() {
                    match pc {
                        PC::Assign { lvalue, rvalue } | PC::Force { lvalue, rvalue } => {
                            Self::collect_expr_reads(rvalue, module, r);
                            Self::collect_lhs_index_reads(lvalue, module, r);
                        }
                        PC::Deassign(lvalue) | PC::Release(lvalue) => {
                            Self::collect_lhs_index_reads(lvalue, module, r);
                        }
                    }
                }
            }
            // §9.2.2.2: a function body reached through `collect_function_reads`
            // usually ends in `return <expr>` — dropping it hid every module
            // variable the function reads only there, so an always_comb calling
            // it never re-fired on those variables.
            StatementKind::Return(Some(e)) => {
                if let Some(r) = reads.as_deref_mut() {
                    Self::collect_expr_reads(e, module, r)
                };
            }
            // §9.2.2.2.1 / §16.3: an immediate or deferred assertion's
            // condition expression contributes to implicit sensitivity, while
            // expressions used only in its action blocks do NOT contribute to
            // sensitivity (#1716). Still collect action-block writes.
            // A concurrent assertion samples on its own clock and adds nothing.
            StatementKind::Assertion(a) if !a.is_property => {
                if let Some(r) = reads.as_deref_mut() {
                    Self::collect_expr_reads(&a.expr, module, r)
                };
                for act in [&a.action, &a.else_action].into_iter().flatten() {
                    Self::collect_stmt_rw(act, module, None, writes, arrays.as_deref_mut());
                }
            }
            StatementKind::VarDecl { declarators, .. }
        | StatementKind::ParamDecl { declarators, .. } => {
                for d in declarators {
                    // A block-local is written by this block, never an external
                    // trigger — but its INITIALIZER reads are real inputs.
                    writes.insert(d.name.name.clone());
                    if let Some(init) = &d.init {
                        if let Some(r) = reads.as_deref_mut() {
                            Self::collect_expr_reads(init, module, r)
                        };
                    }
                }
            }
            _ => {}
        }
    }

    /// Collect reads from index expressions on the LHS (e.g., array[idx] — idx is read).
    pub(super) fn collect_lhs_index_reads(
        lhs: &Expression,
        module: &ElaboratedModule,
        reads: &mut HashSet<String>,
    ) {
        match &lhs.kind {
            ExprKind::Index { expr: base, index } => {
                Self::collect_expr_reads(index, module, reads);
                // Recurse into base for nested LHS like arr[i][j] or sliced lhs.
                Self::collect_lhs_index_reads(base, module, reads);
            }
            ExprKind::RangeSelect(bx_range_select7) => {let (base, left, right) = (&bx_range_select7.expr, &bx_range_select7.left, &bx_range_select7.right);
                Self::collect_expr_reads(left, module, reads);
                Self::collect_expr_reads(right, module, reads);
                Self::collect_lhs_index_reads(base, module, reads);
            }
            // The indices below a member select (`r[k].f[i]` reads `k`).
            ExprKind::MemberAccess(bx_member_access11) => {let base = &bx_member_access11.expr;
                Self::collect_lhs_index_reads(base, module, reads)
             },
            ExprKind::Paren(base) => {
                Self::collect_lhs_index_reads(base, module, reads)
             }
            _ => {}
        }
    }

    /// Static version of resolve_hier_name (doesn't need &self).
    pub(super) fn resolve_hier_name_static(
        hier: &HierarchicalIdentifier,
        _module: &ElaboratedModule,
    ) -> String {
        // PERF: the overwhelmingly common shape is a single segment. `join`
        // on a one-element `Vec<&str>` still heap-allocates the Vec and walks
        // it twice; clone the segment directly instead. Multi-segment paths
        // build the same string the `join` did, in one pass with an exact
        // up-front capacity. Result is byte-for-byte what `join(".")` returns.
        // §23.6: `$root` names the root scope — it contributes nothing to the
        // flat key (`$root.tb.x` == the absolute `tb.x`, which the top-prefix
        // strip already resolves). The parser keeps it as an ordinary first
        // segment; joining it verbatim produced a name that matched nothing,
        // so every `$root.` read was a 32-bit zero and every write vanished.
        let skip_root = usize::from(hier.path.len() > 1 && hier.path[0].name.name == "$root");
        let path = &hier.path[skip_root..];
        match path.len() {
            0 => String::new(),
            1 => path[0].name.name.clone(),
            _ => {
                let cap = path.iter().map(|s| s.name.name.len() + 1).sum::<usize>() - 1;
                let mut out = String::with_capacity(cap);
                for (i, s) in path.iter().enumerate() {
                    if i > 0 {
                        out.push('.');
                    }
                    out.push_str(s.name.name.as_str());
                    // A CONSTANT segment select is part of the flat name:
                    // `gl[1].v` names a for-generate iteration (§27.6) and
                    // `u[0].x` an instance-array element — both are stored
                    // under keys with the index rendered. Dropping the select
                    // produced `gl.v`, which names nothing, so a continuous
                    // assign reading a for-generate signal registered no
                    // dependency and stayed X forever. Non-constant selects
                    // keep the historical drop (a variable index cannot name
                    // a generate scope, §27.5).
                    for sel in &s.selects {
                        if let Some(ix) = Self::try_const_u64(sel) {
                            use std::fmt::Write as _;
                            let _ = write!(out, "[{}]", ix);
                        }
                    }
                }
                out
            }
        }
    }

    /// Resolve a hier ident to its signal_id, retrying with scope_hint prefix
    /// for bare names. Returns None if unresolved.
    pub(super) fn resolve_ident_id(
        &self,
        hier: &HierarchicalIdentifier,
        scope_hint: Option<&str>,
    ) -> Option<usize> {
        let name = Self::resolve_hier_name_static(hier, &self.module);
        if let Some(&id) = self.signal_name_to_id.get(name.as_str()) {
            return Some(id);
        }
        // §26.3: `pkg::name` of a contested package variable or parameter
        // has its own `<pkg>::<name>` cell (see `pkg_var_storage`).
        if hier.path.len() == 2
            && hier.path.iter().all(|s| s.selects.is_empty())
            && self.module.packages.contains(&hier.path[0].name.name)
            && let Some(q) = self.pkg_var_storage(&hier.path[0].name.name, &hier.path[1].name.name)
            && let Some(&id) = self.signal_name_to_id.get(q.as_str())
        {
            return Some(id);
        }
        // A rooted actual is a name of the parent (§23.3.3), never one of the
        // instance's own.
        let scope_hint = scope_hint.filter(|_| hier.root != Some(crate::ast::expr::HierRoot::Root));
        if let Some(scope) = scope_hint {
            let qualified = format!("{}.{}", scope, name);
            if let Some(&id) = self.signal_name_to_id.get(qualified.as_str()) {
                return Some(id);
            }
        }
        None
    }

    /// Read an integer literal at its own size and signedness (§5.7.1).
    fn const_integer_literal(expr: &Expression) -> Option<Value> {
        let expr = Self::unparen(expr);
        let ExprKind::Number(number) = &expr.kind else {
            return None;
        };
        matches!(&**number, NumberLiteral::Integer { .. })
            .then(|| super::elaborate::eval_const_expr_val_env(expr, &HashMap::default()))
    }

    pub(super) fn try_const_i64(expr: &Expression) -> Option<i64> {
        Self::const_integer_literal(expr)?.to_index()
    }

    /// Read a nonnegative literal that fits an unsigned array index.
    pub(super) fn try_const_u64(expr: &Expression) -> Option<u64> {
        let value = Self::const_integer_literal(expr)?;
        if value.is_signed {
            return u64::try_from(value.to_index()?).ok();
        }
        if value.has_xz() || (64..value.width).any(|bit| value.get_bit(bit as usize) == LogicBit::One) {
            return None;
        }
        value.to_u64()
    }

    /// The value of a constant select index (`v[P - 1]`, `v[64'd1]`), its
    /// literals and parameters taken at their own width and sign (§11.6.1).
    /// None when the index is not a constant integral expression.
    fn const_select_index_value(&self, index: &Expression, scope: &str) -> Option<Value> {
        fn bind(
            sim: &Simulator,
            expr: &Expression,
            scope: &str,
            params: &mut HashMap<String, Value>,
        ) -> Option<()> {
            match &expr.kind {
                ExprKind::Number(_) => Some(()),
                ExprKind::Paren(e) | ExprKind::Unary { operand: e, .. } => {
                    bind(sim, e, scope, params)
                }
                ExprKind::Binary { left, right, .. } => {
                    bind(sim, left, scope, params)?;
                    bind(sim, right, scope, params)
                }
                ExprKind::Ident(h) => {
                    let value = sim.event_param_value(h, scope)?;
                    let name = h.path.iter()
                        .map(|segment| segment.name.name.as_str())
                        .collect::<Vec<_>>()
                        .join(".");
                    params.insert(name, value.clone());
                    Some(())
                }
                _ => None,
            }
        }

        let mut params = HashMap::default();
        bind(self, index, scope, &mut params)?;
        let value = super::elaborate::eval_const_expr_val_env(index, &params);
        (!value.is_real).then_some(value)
    }

    /// Fold the constant index of a UDP or timing-check terminal to a signed
    /// 64-bit literal of the label it names, which may be negative (`n[-1]`
    /// of `wire [3:-4] n`) (§11.6.1, §29.8, §31.3).
    pub(super) fn fold_const_select_index(
        &self,
        expr: &Expression,
        scope: &str,
    ) -> Option<Expression> {
        let ExprKind::Index { expr: base, index } = &Self::unparen(expr).kind else {
            return None;
        };
        let label = self.const_select_index_value(index, scope)?.to_index()? as u64;
        let lit = Expression::new(
            ExprKind::Number(Box::new(NumberLiteral::Integer {
                size: Some(64),
                signed: true,
                base: NumberBase::Decimal,
                value: label.to_string(),
                cached_val: crate::ast::cache::LiteralCache::new(Some((label, 0, 64))),
            })),
            index.span,
        );
        Some(Expression::new(
            ExprKind::Index { expr: base.clone(), index: Box::new(lit) },
            expr.span,
        ))
    }

    /// A UDP or timing-check terminal as one bit: a 1-bit net, or a bit of a
    /// vector selected by a constant expression.
    pub(super) fn resolve_terminal_bit(&self, expr: &Expression) -> Option<BitRef> {
        match self.fold_const_select_index(expr, "") {
            Some(folded) => self.try_resolve_bit_ref(&folded, None),
            None => self.try_resolve_bit_ref(expr, None),
        }
    }

    /// §11.5.1: is `expr` a constant bit-select of a packed vector whose
    /// index is x or a label its range lacks? Such a select reads x.
    pub(super) fn const_select_names_no_bit(&self, expr: &Expression) -> bool {
        let ExprKind::Index { expr: base, index } = &Self::unparen(expr).kind else {
            return false;
        };
        let ExprKind::Ident(hier) = &base.kind else {
            return false;
        };
        let name = Self::resolve_hier_name_static(hier, &self.module);
        let Some(id) = self.resolve_ident_id(hier, None) else {
            return false;
        };
        let elem_w = self.module.packed_signal_elem_widths.get(&name).or_else(|| {
            self.module.packed_signal_elem_widths.get(self.bare_signal_name(hier, id)?)
        });
        !self.has_array_entry(&name)
            && !self.has_dynamic_array(&name)
            && !self.has_assoc_entry(&name)
            && elem_w.is_none_or(|&w| w <= 1)
            && self.const_select_index_value(index, "").is_some()
            && self.resolve_terminal_bit(expr).is_none()
    }

    /// The last segment of `hier`, which names signal `id`, as a key to its
    /// packed dimensions. None when another signal has that name: `u.bus`
    /// must not take the dimensions of the top's own `bus` (§23.6).
    fn bare_signal_name<'a>(&self, hier: &'a HierarchicalIdentifier, id: usize) -> Option<&'a str> {
        let bare = hier.path.last()?.name.name.as_str();
        self.signal_name_to_id.get(bare).is_none_or(|&i| i == id).then_some(bare)
    }

    /// Try to resolve `expr` to a single-bit reference (sig_id, bit_index).
    /// Handles bare identifiers (1-bit signals) and constant-index bit-selects.
    pub(super) fn try_resolve_bit_ref(
        &self,
        expr: &Expression,
        scope_hint: Option<&str>,
    ) -> Option<BitRef> {
        match &expr.kind {
            ExprKind::Paren(inner) => self.try_resolve_bit_ref(inner, scope_hint),
            ExprKind::Ident(hier) => {
                let id = self.resolve_ident_id(hier, scope_hint)?;
                if self.signal_widths[id] == 1 {
                    Some(BitRef {
                        sig_id: id as u32,
                        bit: 0,
                    })
                } else {
                    None
                }
            }
            ExprKind::Index { expr: base, index } => {
                let hier = if let ExprKind::Ident(h) = &base.kind {
                    h
                } else {
                    return None;
                };
                // Reject array element access (e.g. `reg mem [3:0]; mem[0]`) —
                // this is NOT a bit-select on a packed vector. Treating it as
                // such would read bit 0 of the whole-array signal storage
                // instead of element 0.
                let name = Self::resolve_hier_name_static(hier, &self.module);
                let scope_hint =
                    scope_hint.filter(|_| hier.root != Some(crate::ast::expr::HierRoot::Root));
                let scoped = scope_hint.map(|sc| format!("{sc}.{name}"));
                let unpacked = |name: &str| {
                    self.has_array_entry(name)
                        || self.has_dynamic_array(name)
                        || self.has_assoc_entry(name)
                };
                if unpacked(&name) || scoped.as_deref().is_some_and(unpacked) {
                    return None;
                }
                // Reject packed multi-D element access (`logic [N-1:0][W-1:0] p;
                // p[i]` with W>1). `p[i]` selects a W-bit element, NOT a single
                // bit — fusing it as a bit gate would read/write bit `i` instead
                // of element `i`. This was the FlooNOC "router never forwards"
                // root cause: common_cells rr_arb_tree/lzc build their index
                // tree with `assign idx_nodes[n] = idx_lut[k]` over packed-2D
                // signals; mis-fused as bit copies, the arbiter's selected
                // index came out wrong and no output valid ever asserted. Let
                // these fall through to compile_cont_assign_lhs, which emits a
                // correct elem_w-wide range read/write.
                let id = self.resolve_ident_id(hier, scope_hint)?;
                let bare = self.bare_signal_name(hier, id);
                let elem_w = self
                    .module
                    .packed_signal_elem_widths
                    .get(&name)
                    .or_else(|| self.module.packed_signal_elem_widths.get(bare?))
                    .copied();
                if elem_w.map_or(false, |w| w > 1) {
                    return None;
                }
                let bit = Self::try_const_i64(index)?;
                // §7.4.1: `bit` is a DECLARED index but `BitRef` addresses a
                // PHYSICAL bit. A descending `logic [3:1] w` keeps declared
                // bit 1 at offset 0. An ascending `logic [0:N] v` mirrors:
                // label 0 is the MSB. Subtracting only the low bound wrote
                // `v[0] = in_valid` into the LSB, which the interpreter then
                // read back as `v[N]` — a one-stage pipeline's out_valid
                // tracked in_valid and its ready bit stayed x.
                let dim = self
                    .module
                    .packed_full_dims
                    .get(&name)
                    .or_else(|| {
                        scoped
                            .as_ref()
                            .and_then(|k| self.module.packed_full_dims.get(k))
                    })
                    .or_else(|| self.module.packed_full_dims.get(bare?))
                    .and_then(|d| d.first())
                    .copied()
                    .or_else(|| {
                        self.module
                            .ascending_packed
                            .get(&name)
                            .or_else(|| {
                                scoped
                                    .as_ref()
                                    .and_then(|k| self.module.ascending_packed.get(k))
                            })
                            .or_else(|| self.module.ascending_packed.get(bare?))
                            .copied()
                    });
                let phys = match dim {
                    Some((l, r)) if l < r => r.checked_sub(bit)?,
                    Some((l, r)) => bit.checked_sub(l.min(r))?,
                    None => bit,
                };
                if (0..i64::from(self.signal_widths[id])).contains(&phys) {
                    Some(BitRef {
                        sig_id: id as u32,
                        bit: phys as u32,
                    })
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// Attempt to recognize a yosys-style gate pattern and return a fused op.
    /// Only fires when LHS and all RHS leaves are single-bit refs with no SDF delay.
    pub(super) fn try_build_fused_gate(
        &self,
        lhs: &Expression,
        rhs: &Expression,
        scope_hint: Option<&str>,
    ) -> Option<FusedGate> {
        let dst = self.try_resolve_bit_ref(lhs, scope_hint)?;
        if self
            .sdf_delays
            .get(dst.sig_id as usize)
            .copied()
            .unwrap_or(0)
            != 0
        {
            return None;
        }
        // §6.11.2, §23.3.3.2: a 2-state target drops X and Z on every write.
        // A gate evaluates four-state bits and stores them as they are, so a
        // `bit` input formal bound to a 4-state scalar (`.b(x1)`) read x.
        if self
            .signal_two_state
            .get(dst.sig_id as usize)
            .copied()
            .unwrap_or(false)
        {
            return None;
        }
        // Strip outer parens on rhs
        fn unparen(e: &Expression) -> &Expression {
            if let ExprKind::Paren(inner) = &e.kind {
                unparen(inner)
            } else {
                e
            }
        }
        let r = unparen(rhs);
        // 1) Conditional (mux): s ? t : e
        if let ExprKind::Conditional {
            condition,
            then_expr,
            else_expr,
        } = &r.kind
        {
            let s = self.try_resolve_bit_ref(condition, scope_hint)?;
            let t = self.try_resolve_bit_ref(then_expr, scope_hint)?;
            let e = self.try_resolve_bit_ref(else_expr, scope_hint)?;
            return Some(FusedGate::Mux2 { dst, s, t, e });
        }
        // 2) Unary BitNot: ~X where X is leaf or binary
        if let ExprKind::Unary {
            op: UnaryOp::BitNot,
            operand,
        } = &r.kind
        {
            let inner = unparen(operand);
            if let ExprKind::Binary { op, left, right } = &inner.kind {
                let gop = match op {
                    BinaryOp::BitAnd => GateBin::And,
                    BinaryOp::BitOr => GateBin::Or,
                    BinaryOp::BitXor => GateBin::Xor,
                    _ => return None,
                };
                let a = self.try_resolve_bit_ref(left, scope_hint)?;
                let b = self.try_resolve_bit_ref(right, scope_hint)?;
                return Some(FusedGate::Bin2 {
                    dst,
                    a,
                    b,
                    op: gop,
                    invert: true,
                });
            }
            let src = self.try_resolve_bit_ref(operand, scope_hint)?;
            return Some(FusedGate::Buf1 {
                dst,
                src,
                invert: true,
            });
        }
        // §28.5: a primitive buffer lowers to input ^ '0. For a single
        // signal bit, AND with itself has the same four-state truth table,
        // including Z -> X. Keep it on the gate path for VPI delays.
        if let ExprKind::Binary { op: BinaryOp::BitXor, left, right } = &r.kind
            && matches!(&right.kind, ExprKind::Number(n)
                if matches!(**n, crate::ast::expr::NumberLiteral::UnbasedUnsized('0')))
            && self.signal_gate_driven.get(dst.sig_id as usize) == Some(&true)
        {
            let a = self.try_resolve_bit_ref(left, scope_hint)?;
            return Some(FusedGate::Bin2 { dst, a, b: a, op: GateBin::And, invert: false });
        }
        // 3) Binary: a & b, a | b, a ^ b
        if let ExprKind::Binary { op, left, right } = &r.kind {
            let gop = match op {
                BinaryOp::BitAnd => Some(GateBin::And),
                BinaryOp::BitOr => Some(GateBin::Or),
                BinaryOp::BitXor => Some(GateBin::Xor),
                _ => None,
            };
            if let Some(gop) = gop {
                let a = self.try_resolve_bit_ref(left, scope_hint)?;
                let b = self.try_resolve_bit_ref(right, scope_hint)?;
                return Some(FusedGate::Bin2 {
                    dst,
                    a,
                    b,
                    op: gop,
                    invert: false,
                });
            }
        }
        // 4) Simple buf: leaf
        if let Some(src) = self.try_resolve_bit_ref(r, scope_hint) {
            return Some(FusedGate::Buf1 {
                dst,
                src,
                invert: false,
            });
        }
        None
    }

    pub(super) fn extract_sensitivity(
        &self,
        stmt: &Statement,
    ) -> Option<(Vec<Sensitivity>, Statement)> {
        match &stmt.kind {
            StatementKind::TimingControl {
                control,
                stmt: body,
            } => {
                if let TimingControl::Event(event) = control {
                    let sens = if matches!(event, EventControl::Star | EventControl::ParenStar) {
                        self.star_sens_from_body(body)
                    } else {
                        self.event_to_sens(event)
                    };
                    return Some((sens, *body.clone()));
                }
                None
            }
            StatementKind::SeqBlock { stmts, name } => {
                // §9.2.2.4: block-item declarations (`int x;` / `localparam` /
                // typedef) before the leading event control do not disqualify
                // it — find the event past the leading declarations.
                let decl_or_typedef = |s: &Statement| {
                    matches!(
                        s.kind,
                        StatementKind::VarDecl { .. }
                            | StatementKind::ParamDecl { .. }
                            | StatementKind::Typedef(_)
                            | StatementKind::Import(_)
                    )
                };
                let first_idx = stmts.iter().position(|s| !decl_or_typedef(s));
                if let Some(fi) = first_idx {
                    let first = &stmts[fi];
                    if let StatementKind::TimingControl {
                        control,
                        stmt: body,
                    } = &first.kind
                    {
                        if let TimingControl::Event(event) = control {
                            let sens =
                                if matches!(event, EventControl::Star | EventControl::ParenStar) {
                                    // §9.4.2.2: infer from everything the block
                                    // guards, not just the first statement.
                                    let rest = Statement::new(
                                        StatementKind::SeqBlock {
                                            name: name.clone(),
                                            stmts: {
                                                let mut v = Vec::with_capacity(stmts.len());
                                                v.extend_from_slice(&stmts[..fi]);
                                                v.push(*body.clone());
                                                v.extend_from_slice(&stmts[fi + 1..]);
                                                v.into()
                                            },
                                        },
                                        stmt.span,
                                    );
                                    self.star_sens_from_body(&rest)
                                } else {
                                    self.event_to_sens(event)
                                };
                            let mut new_stmts = Vec::with_capacity(stmts.len());
                            // Preserve the block-item declarations that precede
                            // the event control (they are part of the block).
                            new_stmts.extend_from_slice(&stmts[..fi]);
                            new_stmts.push(*body.clone());
                            new_stmts.extend_from_slice(&stmts[fi + 1..]);
                            return Some((
                                sens,
                                Statement::new(
                                    StatementKind::SeqBlock {
                                        name: name.clone(),
                                        stmts: new_stmts.into(),
                                    },
                                    stmt.span,
                                ),
                            ));
                        }
                    }
                }
                None
            }
            _ => None,
        }
    }

    /// `collect_stmt_reads`, also returning the names `stmt` reads as a whole
    /// value (for `self_written_read`).
    pub(super) fn collect_stmt_reads_whole(
        stmt: &Statement,
        module: &ElaboratedModule,
        reads: &mut HashSet<String>,
        writes: &mut HashSet<String>,
    ) -> ImplicitReadOrigins {
        let outer = WHOLE_READS.with(|c| c.replace(Some(ImplicitReadOrigins::default())));
        let outer_cw = CALLEE_WRITES.with(|c| c.replace(Some(HashSet::default())));
        Self::collect_stmt_reads(stmt, module, reads, writes);
        if let Some(cw) = CALLEE_WRITES.with(|c| c.replace(outer_cw)) {
            writes.extend(cw);
        }
        WHOLE_READS.with(|c| c.replace(outer)).unwrap_or_default()
    }

    /// `collect_stmt_reads_whole` for a block of this simulator. A constant
    /// select of a packed variable that no elaborated declaration sizes (an
    /// instance's port) gets its region from the signal table's width, so
    /// §9.2.2.2.1(b) excludes only the bits the block writes: a ready chain
    /// built from one `always_comb` per bit of an output port (`y[j] =
    /// y[j-1] & a[j]`) stays sensitive to the bits its siblings write.
    /// The block is collected again only when such a width was missing.
    /// The widths stay installed until the returned scope drops, so another
    /// collection of the same block sizes the same selections.
    pub(super) fn collect_stmt_reads_sized(
        &self,
        stmt: &Statement,
        reads: &mut HashSet<String>,
        writes: &mut HashSet<String>,
    ) -> (ImplicitReadOrigins, PackedBaseWidthsScope) {
        let scope = PackedBaseWidthsScope(
            PACKED_BASE_WIDTHS.with(|c| c.replace(Some(PackedBaseWidths::default()))),
        );
        let mut origins = Self::collect_stmt_reads_whole(stmt, &self.module, reads, writes);
        let missed = PACKED_BASE_WIDTHS
            .with(|c| {
                c.borrow_mut()
                    .as_mut()
                    .map(|w| std::mem::take(&mut w.missed))
            })
            .unwrap_or_default();
        let known: HashMap<String, u32> = missed
            .into_iter()
            .filter_map(|name| {
                let &id = self.signal_name_to_id.get(name.as_str())?;
                let width = *self.signal_widths.get(id)?;
                (width > 0).then_some((name, width))
            })
            .collect();
        if !known.is_empty() {
            PACKED_BASE_WIDTHS.with(|c| {
                *c.borrow_mut() = Some(PackedBaseWidths {
                    known,
                    missed: HashSet::default(),
                })
            });
            reads.clear();
            writes.clear();
            origins = Self::collect_stmt_reads_whole(stmt, &self.module, reads, writes);
        }
        (origins, scope)
    }

    /// §9.2.2.2.1(b): is read `r` excluded from a block's implicit sensitivity
    /// because the block writes it? Exact; a written '.'-prefix (`out` written,
    /// `out.vld` read); or a bare base that is in `reads` only as the prefix of
    /// member reads the block itself writes — `collect_expr_reads` records
    /// `decoded.op` AND `decoded`, and with `decoded.op` written the surviving
    /// `decoded` re-armed the block on its own two-step member write
    /// (`decoded.op = 0; decoded.op = x;`) every settle pass, to the limit
    /// (CVA6's decoder, which reads back the `op` it just wrote). A base with
    /// any member read the block does NOT write stays: `s.a` written, `s.b`
    /// read — `s` is the only signal that carries `s.b`.
    pub(super) fn self_written_read(
        r: &str,
        reads: &HashSet<String>,
        writes: &HashSet<String>,
        origins: &ImplicitReadOrigins,
    ) -> bool {
        fn direct(r: &str, writes: &HashSet<String>) -> bool {
            if writes.contains(r) {
                return true;
            }
            let mut base: &str = r;
            while let Some(pos) = base.rfind('.') {
                base = &base[..pos];
                if writes.contains(base) {
                    return true;
                }
            }
            false
        }
        if direct(r, writes) {
            // Packed reads and writes share a signal id, but only overlapping
            // static regions are excluded. Keep any portion read from outside
            // this block, including a whole read beside a partial write.
            if writes.contains(r)
                && !origins.whole_writes.contains(r)
                && let Some(access) = origins.packed.get(r)
                && !access.writes.is_empty()
            {
                let covered = |(mut lo, end): (u64, u64)| {
                    while lo < end {
                        let next = access
                            .writes
                            .iter()
                            .filter(|&&(a, b)| a <= lo && b > lo)
                            .map(|&(_, b)| b)
                            .max()
                            .unwrap_or(lo);
                        if next == lo {
                            return false;
                        }
                        lo = next;
                    }
                    true
                };
                if access.reads.iter().any(|&range| !covered(range))
                    || (origins.whole.contains(r) && !covered((0, access.width)))
                {
                    return false;
                }
            }
            return true;
        }
        // A base the block also reads as a whole (`out = s` beside
        // `s.a = ...`) stays: every member it does not write reaches `out`
        // through it.
        if origins.whole.contains(r) {
            return false;
        }
        let prefix = format!("{r}.");
        if !writes.iter().any(|w| w.starts_with(&prefix)) {
            return false;
        }
        let mut member_reads = reads.iter().filter(|x| x.starts_with(&prefix));
        let Some(first) = member_reads.next() else {
            return false;
        };
        direct(first, writes) && member_reads.all(|m| direct(m, writes))
    }

    /// §9.4.2.2 — the inferred sensitivity of `@*` / `@(*)`: every signal READ
    /// by the statement it guards, minus the ones that statement writes (a
    /// variable assigned by the block is not part of its own sensitivity).
    ///
    /// `event_to_sens` yields an EMPTY list for Star, and the process path
    /// then took the "just execute body" fallthrough — so an `always @(*)`
    /// never suspended and behaved like `forever`. Harmless for a pure
    /// combinational body (it re-runs and settles), but with any timing
    /// control in the body (`always @(*) begin #0; ... end`) it became an
    /// infinite delta-cycle loop that never let time advance.
    pub(super) fn star_sens_from_body(&self, body: &Statement) -> Vec<Sensitivity> {
        let mut reads: HashSet<String> = HashSet::default();
        let mut writes: HashSet<String> = HashSet::default();
        // Registration usually runs with the hint unset (the process body
        // just executed); the executing instance's own scope is the correct
        // resolution context either way.
        let hint = self.name_resolve_hint.borrow().clone().or_else(|| {
            let sc = self.active_instance_scope();
            (!sc.is_empty()).then_some(sc)
        });
        // §9.2.2.2: `@*` sensitivity excludes called-function CONTENTS.
        let skip = SKIP_FN_BODY_READS.with(|c| c.replace(true));
        NBA_SEEN.with(|c| c.set(false));
        let (mut whole, sized) =
            self.collect_stmt_reads_sized(body, &mut reads, &mut writes);
        // A branch that never runs writes nothing: `if (i == 0) m[0] = a;` in
        // iteration 1 of a generate loop is no reason to leave out `m[0]`,
        // which iteration 0 drives. Its reads still count (§9.4.2.2).
        let live = Self::without_dead_branches(body);
        STAR_DEAD_WRITE.with(|c| c.set(false));
        // A dead branch's own variables are no signals of the module, so they
        // stay out even when a signal has the same name.
        let mut dead_locals: HashSet<String> = HashSet::default();
        if let Some(live) = &live {
            let mut live_writes: HashSet<String> = HashSet::default();
            let live_whole = Self::collect_stmt_reads_whole(
                live,
                &self.module,
                &mut HashSet::default(),
                &mut live_writes,
            );
            Self::collect_local_decl_names(body, &mut dead_locals);
            dead_locals.retain(|n| writes.contains(n) && !live_writes.contains(n));
            live_writes.extend(dead_locals.iter().cloned());
            let excluded: Vec<&String> = reads
                .iter()
                .filter(|r| Self::self_written_read(r, &reads, &writes, &whole))
                .collect();
            whole = whole.with_writes_of(live_whole);
            let dead_write = excluded
                .iter()
                .any(|r| !Self::self_written_read(r, &reads, &live_writes, &whole));
            STAR_DEAD_WRITE.with(|c| c.set(dead_write));
            writes = live_writes;
        }
        let body_suspends = self.stmt_is_blocking(body)
            || Self::stmt_contains_delay_control(body)
            || Self::stmt_contains_event_control(body)
            || self.stmt_calls_blocking_task(body, hint.as_deref().unwrap_or(""), 3);
        // Only the variables the body writes that cannot wake it at `@*`
        // leave the list below (`star_excluded_writes`).
        let (writes, whole) = Self::star_excluded_writes(
            body,
            live.as_ref().unwrap_or(body),
            &self.module,
            &reads,
            writes,
            whole,
            &dead_locals,
            body_suspends,
        );
        drop(sized);
        SKIP_FN_BODY_READS.with(|c| c.set(skip));
        let top_prefix = format!("{}.", self.module.name);
        let mut out: Vec<Sensitivity> = Vec::new();
        let mut seen: HashSet<String> = HashSet::default();
        for r in reads.iter() {
            // §9.2.2.2.1: exclude reads of variables this block writes —
            // at MEMBER granularity too (same rule as the comb-entry path),
            // or the base fallback below would re-introduce the self-dep.
            if Self::self_written_read(r, &reads, &writes, &whole) {
                continue;
            }
            // Prefer the instance-scoped name when one exists, mirroring the
            // scope-first resolution the rest of the runtime performs. A
            // MEMBER read ("req.vld") that resolves to no signal falls back
            // to its '.'-base prefixes — without this, a block whose only
            // reads of a struct are member-granular had no sensitivity to it.
            if let Some(WholeArrayRead::Signals { first_id, count }) =
                self.resolve_whole_array_read(r, &[hint.as_deref()], &top_prefix)
                && count <= 256
            {
                for id in first_id..first_id + count {
                    let elem = self.name_for_id(id);
                    if !elem.is_empty() && seen.insert(elem.to_string()) {
                        out.push(Sensitivity {
                            signal_name: elem.to_string(),
                            edge: EdgeKind::AnyEdge,
                            iff: None,
                            value_of: None,
                        });
                    }
                }
                continue;
            }
            let mut matched = false;
            let mut base: &str = r.as_str();
            loop {
                let resolved = hint
                    .as_ref()
                    .map(|sc| format!("{}.{}", sc, base))
                    .filter(|q| self.signal_name_to_id.contains_key(q.as_str()));
                let key = resolved.as_deref().unwrap_or(base);
                if self.signal_name_to_id.contains_key(key) {
                    if !seen.contains(key) {
                        let s = key.to_string();
                        seen.insert(s.clone());
                        out.push(Sensitivity {
                            signal_name: s,
                            edge: EdgeKind::AnyEdge,
                            iff: None,
                            value_of: None,
                        });
                    }
                    matched = true;
                    break;
                }
                let Some(pos) = base.rfind('.') else {
                    break;
                };
                base = &base[..pos];
            }
            // §23.8 / §23.10.1: a dotted read neither scope-local nor global
            // may be an UPWARD reference (a bound module reading its host
            // through the host's module name, e.g. `inner_mod.clk` from a
            // monitor bound under an `inner_mod` instance). Run the full
            // hierarchical resolution so the block re-fires on host-signal
            // changes instead of executing exactly once at time 0.
            if !matched && r.contains('.') {
                let span = crate::ast::Span::dummy();
                let ident = crate::ast::expr::HierarchicalIdentifier {
                    root: None,
                    module_scoped: false,
                    path: vec![crate::ast::expr::HierPathSegment {
                        name: crate::ast::Identifier {
                            name: r.clone(),
                            span,
                        },
                        selects: Vec::new(),
                        scoped: false,
                    }],
                    span,
                    cached_signal_id: crate::ast::cache::SignalCache::new(None),
                    cached_resolved_name: crate::ast::cache::NameCache::new(),
                    bound: crate::ast::binding::Bound::UNSET,
                };
                let saved = self.name_resolve_hint.borrow().clone();
                *self.name_resolve_hint.borrow_mut() = hint.clone();
                let resolved = self.resolve_hier_name(&ident);
                *self.name_resolve_hint.borrow_mut() = saved;
                if resolved != *r
                    && self.signal_name_to_id.contains_key(resolved.as_ref())
                    && seen.insert(resolved.to_string())
                {
                    out.push(Sensitivity {
                        signal_name: resolved.to_string(),
                        edge: EdgeKind::AnyEdge,
                        iff: None,
                        value_of: None,
                    });
                    matched = true;
                }
            }
            if !matched
                && let Some((_, proxy)) = self.lookup_static_read_proxy(r, hint.as_deref())
                && seen.insert(proxy.clone())
            {
                out.push(Sensitivity {
                    signal_name: proxy,
                    edge: EdgeKind::AnyEdge,
                    iff: None,
                    value_of: None,
                });
            }
        }
        out
    }

    /// Collect all declaration names introduced inside `st` (`VarDecl`,
    /// `ParamDecl`, `for` init var decls, `foreach` loop variables) so
    /// `@*` never adds block-local variables to its sensitivity list.
    fn collect_local_decl_names(st: &Statement, out: &mut HashSet<String>) {
        match &st.kind {
            StatementKind::VarDecl { declarators, .. }
            | StatementKind::ParamDecl { declarators, .. } => {
                out.extend(declarators.iter().map(|d| d.name.name.clone()));
            }
            StatementKind::SeqBlock { stmts, .. } | StatementKind::ParBlock { stmts, .. } => {
                for s in stmts {
                    Self::collect_local_decl_names(s, out);
                }
            }
            StatementKind::If {
                then_stmt,
                else_stmt,
                ..
            } => {
                Self::collect_local_decl_names(then_stmt, out);
                if let Some(e) = else_stmt {
                    Self::collect_local_decl_names(e, out);
                }
            }
            StatementKind::Case { items, .. } => {
                for it in items {
                    Self::collect_local_decl_names(&it.stmt, out);
                }
            }
            StatementKind::For { init, body, .. } => {
                for i in init {
                    if let ForInit::VarDecl { name, .. } = i {
                        out.insert(name.name.clone());
                    }
                }
                Self::collect_local_decl_names(body, out);
            }
            StatementKind::Foreach { vars, body, .. } => {
                out.extend(vars.iter().flatten().map(|v| v.name.clone()));
                Self::collect_local_decl_names(body, out);
            }
            StatementKind::While { body, .. }
            | StatementKind::DoWhile { body, .. }
            | StatementKind::Repeat { body, .. }
            | StatementKind::Forever { body }
            | StatementKind::RsAction { body } => Self::collect_local_decl_names(body, out),
            StatementKind::TimingControl { stmt, .. } | StatementKind::Wait { stmt, .. } => {
                Self::collect_local_decl_names(stmt, out);
            }
            StatementKind::RandCase { items } => {
                for (_, s) in items {
                    Self::collect_local_decl_names(s, out);
                }
            }
            StatementKind::WaitOrder { pass, fail, .. } => {
                for b in [pass, fail].into_iter().flatten() {
                    Self::collect_local_decl_names(b, out);
                }
            }
            _ => {}
        }
    }

    /// §9.4.2.2: the writes that take a read of an `@*` body out of its
    /// inferred sensitivity (`self_written_read`), given the body's reads,
    /// writes and origins collected with function bodies skipped. `@*` adds
    /// every variable the statement reads, including one it also writes: the
    /// LRM's own example, `tmp1 = a & b; tmp2 = c & d; y = tmp1 | tmp2;`, is
    /// `@(a or b or c or d or tmp1 or tmp2)`. A blocking write changes the
    /// variable while the block runs, not while it waits at `@*`, so it never
    /// wakes the block, and those variables are left out (which also keeps a
    /// settle from re-running the block on its own writes). A NONBLOCKING
    /// write is different: its update lands in the NBA region, after the
    /// block is back at `@*`, and wakes it (§4.4). `dot <= b; prod <= a *
    /// dot;` must run again on the new `dot`, so a variable the body writes
    /// with `<=` stays, even when a blocking assignment writes it as well
    /// (`if (rst) d = 0; else d <= b;`): only variables written by blocking
    /// assignments alone count here. Likewise, a body that suspends (`#d`,
    /// `@(e)`, `wait`) or has no non-written external reads at all keeps its
    /// own module-scope writes in the sensitivity list: it parks at `@*`
    /// between activations, so an external write (or NBA update) to that
    /// variable must wake it. `take_star_kept_own_write` then reports that
    /// the list keeps one of the block's own writes. (`always_comb` leaves out
    /// every variable it writes, §9.2.2.2.1(b), and does not come here.)
    ///
    /// `writes` and the writes in `whole` are those of `live`, `body` without
    /// its dead branches, plus `dead_locals`, the variables those declare.
    #[allow(clippy::too_many_arguments)]
    fn star_excluded_writes(
        body: &Statement,
        live: &Statement,
        module: &ElaboratedModule,
        reads: &HashSet<String>,
        writes: HashSet<String>,
        whole: ImplicitReadOrigins,
        dead_locals: &HashSet<String>,
        body_suspends: bool,
    ) -> (HashSet<String>, ImplicitReadOrigins) {
        STAR_KEPT_OWN_WRITE.with(|c| c.set(false));
        if body_suspends {
            let mut locals = HashSet::default();
            Self::collect_local_decl_names(body, &mut locals);
            let kept = reads
                .iter()
                .any(|r| Self::self_written_read(r, reads, &writes, &whole) && !locals.contains(r));
            STAR_KEPT_OWN_WRITE.with(|c| c.set(kept));
            return (locals, ImplicitReadOrigins::default());
        }
        // Collect again only when the body has a nonblocking write and reads
        // one of its own writes; otherwise check whether blocking-write
        // exclusion leaves any surviving read.
        let own: Vec<&String> = if NBA_SEEN.with(|c| c.get()) {
            reads
                .iter()
                .filter(|r| Self::self_written_read(r, reads, &writes, &whole))
                .collect()
        } else {
            Vec::new()
        };
        let (w2, o2, kept) = if !own.is_empty() {
            let mut r2: HashSet<String> = HashSet::default();
            let mut w2: HashSet<String> = HashSet::default();
            NBA_TARGETS.with(|c| *c.borrow_mut() = Some(HashSet::default()));
            let o2 = Self::collect_stmt_reads_whole(live, module, &mut r2, &mut w2);
            let nba = NBA_TARGETS
                .with(|c| c.borrow_mut().take())
                .unwrap_or_default();
            w2.retain(|w| !nba.contains(w));
            w2.extend(dead_locals.iter().cloned());
            let o2 = whole.with_writes_of(o2);
            let kept = own
                .iter()
                .any(|r| !Self::self_written_read(r, reads, &w2, &o2));
            (w2, o2, kept)
        } else {
            (writes, whole, false)
        };
        if !reads
            .iter()
            .any(|r| !Self::self_written_read(r, reads, &w2, &o2))
        {
            let mut locals = HashSet::default();
            Self::collect_local_decl_names(body, &mut locals);
            if reads.iter().any(|r| !locals.contains(r)) {
                STAR_KEPT_OWN_WRITE.with(|c| c.set(true));
                return (locals, ImplicitReadOrigins::default());
            }
        }
        STAR_KEPT_OWN_WRITE.with(|c| c.set(kept));
        (w2, o2)
    }

    /// Did the last `star_sens_from_body` list a variable that only a dead
    /// branch of the body writes? Clears the flag. The comb-settle path takes
    /// every variable a block writes out of its dependencies, dead branches
    /// included, so it would never run the block for that variable.
    pub(super) fn take_star_dead_write() -> bool {
        STAR_DEAD_WRITE.with(|c| c.replace(false))
    }

    /// `st` without the branches a literal condition rules out, as a generate
    /// loop leaves them once its genvar is a number. `None` when it has none.
    /// A condition that names anything counts as live.
    fn without_dead_branches(st: &Statement) -> Option<Statement> {
        // Only plain decimal numbers, which are signed 32-bit (§5.7.1), and
        // operators that give the same truth value in the 64 bits used here:
        // `~1'b1` is 0 in one bit and -2 in 64.
        fn literal(e: &Expression) -> bool {
            match &e.kind {
                ExprKind::Number(n) => matches!(&**n, NumberLiteral::Integer {
                    size: None | Some(32),
                    signed: true,
                    base: NumberBase::Decimal,
                    value,
                    ..
                } if value.replace('_', "").parse::<i32>().is_ok()),
                ExprKind::Paren(e)
                | ExprKind::Unary {
                    op: UnaryOp::Plus | UnaryOp::Minus | UnaryOp::LogNot,
                    operand: e,
                } => literal(e),
                ExprKind::Binary {
                    op:
                        BinaryOp::Add
                        | BinaryOp::Sub
                        | BinaryOp::Eq
                        | BinaryOp::Neq
                        | BinaryOp::CaseEq
                        | BinaryOp::CaseNeq
                        | BinaryOp::Lt
                        | BinaryOp::Leq
                        | BinaryOp::Gt
                        | BinaryOp::Geq
                        | BinaryOp::LogAnd
                        | BinaryOp::LogOr,
                    left,
                    right,
                } => literal(left) && literal(right),
                _ => false,
            }
        }
        fn value(e: &Expression) -> Option<i64> {
            literal(e).then(|| super::elaborate::const_eval_i64_with_params(e, None))?
        }
        let taken = |s: Option<&Statement>| match s {
            Some(s) => Self::without_dead_branches(s).unwrap_or_else(|| s.clone()),
            None => Statement::new(StatementKind::Null, st.span),
        };
        match &st.kind {
            StatementKind::If {
                condition,
                then_stmt,
                else_stmt,
                ..
            } if let Some(c) = value(condition) => Some(if c != 0 {
                taken(Some(then_stmt))
            } else {
                taken(else_stmt.as_deref())
            }),
            StatementKind::Case {
                kind: CaseKind::Case,
                expr,
                items,
                ..
            } if let Some(sel) = value(expr).filter(|v| *v >= 0)
                && items.iter().all(|it| {
                    it.pattern.is_none()
                        && it.guard.is_none()
                        && it.patterns.iter().all(|p| value(p).is_some_and(|v| v >= 0))
                }) =>
            {
                let hit = items
                    .iter()
                    .find(|it| it.patterns.iter().any(|p| value(p) == Some(sel)))
                    .or_else(|| items.iter().find(|it| it.is_default));
                Some(taken(hit.map(|it| &it.stmt)))
            }
            StatementKind::SeqBlock { stmts, .. } | StatementKind::ParBlock { stmts, .. } => {
                let live: Vec<Option<Statement>> =
                    stmts.iter().map(Self::without_dead_branches).collect();
                if live.iter().all(Option::is_none) {
                    return None;
                }
                let live: Vec<Statement> = live
                    .into_iter()
                    .zip(stmts.iter())
                    .map(|(l, s)| l.unwrap_or_else(|| s.clone()))
                    .collect();
                let mut out = st.clone();
                if let StatementKind::SeqBlock { stmts, .. }
                | StatementKind::ParBlock { stmts, .. } = &mut out.kind
                {
                    *stmts = live.into();
                }
                Some(out)
            }
            StatementKind::If {
                then_stmt,
                else_stmt,
                ..
            } => {
                let t = Self::without_dead_branches(then_stmt);
                let e = else_stmt.as_deref().and_then(Self::without_dead_branches);
                if t.is_none() && e.is_none() {
                    return None;
                }
                let mut out = st.clone();
                if let StatementKind::If {
                    then_stmt,
                    else_stmt,
                    ..
                } = &mut out.kind
                {
                    if let Some(t) = t {
                        **then_stmt = t;
                    }
                    if let Some(e) = e {
                        *else_stmt = Some(Box::new(e));
                    }
                }
                Some(out)
            }
            StatementKind::Case { items, .. } => {
                let live: Vec<Option<Statement>> = items
                    .iter()
                    .map(|it| Self::without_dead_branches(&it.stmt))
                    .collect();
                if live.iter().all(Option::is_none) {
                    return None;
                }
                let mut out = st.clone();
                if let StatementKind::Case { items, .. } = &mut out.kind {
                    for (it, l) in items.iter_mut().zip(live) {
                        if let Some(l) = l {
                            it.stmt = l;
                        }
                    }
                }
                Some(out)
            }
            StatementKind::For { body, .. }
            | StatementKind::Foreach { body, .. }
            | StatementKind::While { body, .. }
            | StatementKind::DoWhile { body, .. }
            | StatementKind::Repeat { body, .. }
            | StatementKind::Forever { body }
            | StatementKind::TimingControl { stmt: body, .. } => {
                let live = Self::without_dead_branches(body)?;
                let mut out = st.clone();
                if let StatementKind::For { body, .. }
                | StatementKind::Foreach { body, .. }
                | StatementKind::While { body, .. }
                | StatementKind::DoWhile { body, .. }
                | StatementKind::Repeat { body, .. }
                | StatementKind::Forever { body }
                | StatementKind::TimingControl { stmt: body, .. } = &mut out.kind
                {
                    **body = live;
                }
                Some(out)
            }
            _ => None,
        }
    }

    /// Did the last `star_sens_from_body` keep a variable the body writes
    /// (with a nonblocking assignment)? Clears the flag. The
    /// comb-settle path cannot run such a block: it takes a block's
    /// dependencies to be what it reads minus everything it writes.
    pub(super) fn take_star_kept_own_write() -> bool {
        STAR_KEPT_OWN_WRITE.with(|c| c.replace(false))
    }

    /// §15.5.3: does `head` name an EVENT for the purposes of
    /// `@(<head>.triggered)` / `wait(<head>.triggered)`?
    ///
    /// `module.events` only holds events declared at MODULE scope — an event
    /// inside an INTERFACE (the standard UVM `@(vif.evt.triggered)` sync
    /// pattern) is absent from it, which is why keying solely on that set left
    /// hierarchical waits with an empty sensitivity that fired at t=0. Every
    /// event is backed by a 1-bit toggle signal, so an existing signal under
    /// the head name is the reliable evidence. `full` (the `<head>.triggered`
    /// name) guards the one ambiguous case: a real struct member literally
    /// called `triggered`, which resolves as a signal in its own right.
    pub(super) fn hier_event_key(&self, head: &str, leaf: &str, full: &str) -> Option<String> {
        if let Some(key) = self.package_event_key(head) {
            return Some(key);
        }
        if self.module.events.contains(head) {
            return Some(head.to_string());
        }
        if self.module.events.contains(leaf) {
            return Some(leaf.to_string());
        }
        if self.signal_name_to_id.contains_key(full) {
            return None; // a genuine member named `triggered`
        }
        let resolved = self.resolve_event_key(head);
        if self.signal_name_to_id.contains_key(resolved.as_str())
            || self.signal_name_to_id.contains_key(head)
        {
            return Some(head.to_string());
        }
        None
    }

    /// Does the event expression need value evaluation for selects or calls?
    /// §9.4.2, §8.4: a property reached through a selected class handle
    /// (`ca[1].v`) lives in the object, not in a signal of the handle array,
    /// so it is waited on as a class property and not through a select.
    pub(super) fn event_member_of_class_handle(&self, e: &Expression) -> bool {
        let e = Self::peel_parens(e);
        match &e.kind {
            ExprKind::MemberAccess(m) => self.expr_is_class_handle(&m.expr),
            ExprKind::Ident(h) if h.root.is_none() && h.path.len() >= 2 => {
                self.expr_is_class_handle(&Expression::new(
                    ExprKind::Ident(Box::new(hier_prefix(h))),
                    e.span,
                ))
            }
            _ => false,
        }
    }

    /// §9.4.2: a bit or part select a class method waits on whose base is a
    /// design signal or a clockvar rather than data of an object, with the
    /// base as one flat path. `None` for any other event expression.
    fn method_signal_select(&self, e: &Expression) -> Option<Expression> {
        let kind = match &e.kind {
            ExprKind::Paren(x) => ExprKind::Paren(Box::new(self.method_signal_select(x)?)),
            ExprKind::Index { expr, index } => ExprKind::Index {
                expr: Box::new(self.method_select_base(expr)?),
                index: index.clone(),
            },
            ExprKind::RangeSelect(r) => {
                let mut r = r.clone();
                r.expr = Box::new(self.method_select_base(&r.expr)?);
                ExprKind::RangeSelect(r)
            }
            _ => return None,
        };
        Some(Expression::new(kind, e.span))
    }

    fn method_select_base(&self, e: &Expression) -> Option<Expression> {
        if matches!(
            e.kind,
            ExprKind::Paren(_) | ExprKind::Index { .. } | ExprKind::RangeSelect(_)
        ) {
            return self.method_signal_select(e);
        }
        let flat = Self::member_chain_as_flat_ident_for_sens(e).unwrap_or_else(|| e.clone());
        let ExprKind::Ident(h) = &flat.kind else {
            return None;
        };
        if h.path.iter().any(|s| !s.selects.is_empty()) {
            return None;
        }
        let segs: Vec<&str> = h.path.iter().map(|s| s.name.name.as_str()).collect();
        // A rooted path is a resolved virtual interface (`vif_rebase_expr`).
        if h.root.is_none()
            && (self.this_prop_names_receiver(segs[0])
                || self.local_stack.last().is_some_and(|l| l.contains_key(segs[0])))
        {
            return None;
        }
        let known = |name: &str| self.signal_name_to_id.contains_key(name);
        let names_signal = if segs.len() == 1 {
            known(&self.resolve_hier_name(h))
        } else {
            known(&segs.join("."))
                || self.clocking_member_split(&segs).is_some()
                || self
                    .resolve_clocking_key(&segs[..segs.len() - 1])
                    .is_some_and(|cb| {
                        known(&Self::clocking_mirror_name(
                            &self.module,
                            &cb,
                            segs[segs.len() - 1],
                        ))
                    })
        };
        names_signal.then_some(flat)
    }

    pub(super) fn event_is_class_scoped_static(&self, e: &Expression) -> bool {
        let e = Self::peel_parens(e);
        match &e.kind {
            ExprKind::Index { expr, .. } => self.event_is_class_scoped_static(expr),
            ExprKind::RangeSelect(r) => self.event_is_class_scoped_static(&r.expr),
            ExprKind::MemberAccess(bx_member_access13) => {let base = &bx_member_access13.expr;
                if let ExprKind::Ident(h) = &Self::peel_parens(base).kind
                    && h.path.len() == 1
                    && h.path[0].selects.is_empty()
                    && self.resolve_class_scope_prefix(&h.path[0].name.name).is_some()
                {
                    return true;
                }
                if let Some(cls) = Self::expr_scoped_chain_key(base)
                    && self.module.classes.contains_key(&cls)
                {
                    return true;
                }
                false
            }
            ExprKind::Ident(h) if h.path.len() >= 2 => {
                // §6.18: `pe::s`, with `pe` a typedef of the class.
                self.resolve_class_scope_prefix(&h.path[0].name.name).is_some()
                    || {
                        let resolved = self.resolve_hier_name(h);
                        let prefix = resolved.split('.').next().unwrap_or("");
                        let cls_part = prefix.split("::").next().unwrap_or("");
                        (!cls_part.is_empty() && self.module.classes.contains_key(cls_part))
                            || resolved
                                .rsplit_once("::")
                                .is_some_and(|(cls, _)| self.module.classes.contains_key(cls))
                    }
            }
            _ => false,
        }
    }

    /// §25.9, §9.4.2: does the signal an event control waits on depend on a
    /// virtual interface, an object or a local variable? A loop resolves such
    /// a control again at each wait: `vif` can name another interface by then.
    pub(super) fn event_follows_handles(&self, event: &EventControl) -> bool {
        match event {
            EventControl::EventExpr(terms) => terms.iter().any(|t| {
                self.expr_follows_handles(&t.expr)
                    || t.iff.as_ref().is_some_and(|g| self.expr_follows_handles(g))
            }),
            EventControl::HierIdentifier(e) => self.expr_follows_handles(e),
            EventControl::Identifier(_) => false,
            // The reads of the body are not looked at one by one.
            _ => {
                self.this_stack.last().copied().flatten().is_some()
                    || !self.virtual_iface_bindings.is_empty()
                    || self.iface_alias_possible()
            }
        }
    }

    /// The binding `(object, property)` that alone decides where an event
    /// control such as `@(posedge vif.clk)` in a method waits, with `vif` a
    /// property of the object: while it names the same instance, the resolved
    /// signals of an earlier wait still hold.
    fn event_vif_slot(&self, event: &EventControl) -> Option<(usize, String)> {
        let mut slot = None;
        let one = match event {
            EventControl::EventExpr(terms) => terms.iter().all(|t| {
                self.expr_reads_one_vif(&t.expr, &mut slot)
                    && (t.iff.as_ref()).map_or(true, |g| self.expr_reads_one_vif(g, &mut slot))
            }),
            EventControl::HierIdentifier(e) => self.expr_reads_one_vif(e, &mut slot),
            _ => false,
        };
        slot.filter(|_| one)
    }

    /// Keep the resolved wait `key` of a loop when one virtual interface
    /// property decides where it waits.
    pub(super) fn cache_vif_sens(
        &mut self,
        key: (usize, u32),
        event: &EventControl,
        terms: &[SensitivityId],
        clocking: bool,
    ) {
        let Some(slot) = self.event_vif_slot(event) else {
            return;
        };
        let Some((inst, _)) = self.virtual_iface_bindings.get(&slot) else {
            return;
        };
        let wait = (slot, inst.clone(), terms.to_vec(), clocking);
        self.exec_cache_pids.insert(key.0);
        self.vif_sens_cache.waits.insert(key, wait);
    }

    /// The wait `key` as `cache_vif_sens` kept it, while the same object's
    /// virtual interface names the same instance.
    pub(super) fn cached_vif_sens(&self, key: (usize, u32)) -> Option<(Vec<SensitivityId>, bool)> {
        let (slot, inst, terms, clocking) = self.vif_sens_cache.waits.get(&key)?;
        let same = self.this_stack.last().copied().flatten() == Some(slot.0)
            && self.virtual_iface_bindings.get(slot).is_some_and(|(now, _)| now == inst);
        same.then(|| (terms.clone(), *clocking))
    }

    fn expr_reads_one_vif(&self, e: &Expression, slot: &mut Option<(usize, String)>) -> bool {
        let head = match &e.kind {
            ExprKind::Paren(x) => return self.expr_reads_one_vif(x, slot),
            ExprKind::Ident(h) if h.path.len() == 2 => {
                (!h.path.iter().any(|s| s.scoped || !s.selects.is_empty())).then(|| &h.path[0])
            }
            ExprKind::MemberAccess(m) => match &m.expr.kind {
                ExprKind::Ident(h) if h.path.len() == 1 => {
                    (!h.path[0].scoped && h.path[0].selects.is_empty()).then(|| &h.path[0])
                }
                _ => None,
            },
            _ => None,
        };
        let this = self.this_stack.last().copied().flatten().filter(|&h| h != 0);
        if let (Some(head), Some(this)) = (head, this) {
            let name = head.name.name.as_str();
            let own = !self.local_stack.last().is_some_and(|l| l.contains_key(name))
                && self.this_prop_names_receiver(name);
            if own {
                let key = (this, name.to_string());
                return match slot {
                    Some(s) => *s == key,
                    None if self.virtual_iface_bindings.contains_key(&key) => {
                        *slot = Some(key);
                        true
                    }
                    None => false,
                };
            }
        }
        !self.expr_follows_handles(e)
    }

    fn expr_follows_handles(&self, e: &Expression) -> bool {
        match &e.kind {
            ExprKind::Number(_) | ExprKind::StringLiteral(_) => false,
            ExprKind::Ident(h) => {
                let head = h.path[0].name.name.as_str();
                h.path.iter().any(|s| {
                    s.scoped || s.selects.iter().any(|x| self.expr_follows_handles(x))
                }) || matches!(head, "this" | "super")
                    || self.this_prop_names_receiver(head)
                    || self.local_stack.last().is_some_and(|l| l.contains_key(head))
                    || (h.path.len() > 1
                        && (self.class_of_var(head).is_some()
                            || self.vif_rebase_expr(e).is_some()))
            }
            ExprKind::MemberAccess(m) => {
                self.vif_rebase_expr(e).is_some() || self.expr_follows_handles(&m.expr)
            }
            ExprKind::Paren(x) | ExprKind::Unary { operand: x, .. } => self.expr_follows_handles(x),
            ExprKind::Index { expr, index } => {
                self.expr_follows_handles(expr) || self.expr_follows_handles(index)
            }
            ExprKind::RangeSelect(r) => [&r.expr, &r.left, &r.right]
                .into_iter()
                .any(|x| self.expr_follows_handles(x)),
            ExprKind::Binary { left, right, .. } => {
                self.expr_follows_handles(left) || self.expr_follows_handles(right)
            }
            _ => true,
        }
    }

    /// §9.4.2, §8.4: does the event expression, or an operand of it
    /// (`c.p + c.q[1]`, `c.b[2]`, `c.st.f`, `!C::flag`), read a property of a
    /// class object or a static one? It has no signal to be waited on. A
    /// member of an interface that a handle leads to (`c.vif.clk`) has one.
    pub(super) fn event_reads_class_state(&self, e: &Expression) -> bool {
        if self.module.classes.is_empty() {
            return false;
        }
        match &e.kind {
            ExprKind::Paren(x) | ExprKind::Unary { operand: x, .. } => {
                self.event_reads_class_state(x)
            }
            ExprKind::Binary { left, right, .. } => {
                self.event_reads_class_state(left) || self.event_reads_class_state(right)
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => [condition, then_expr, else_expr]
                .into_iter()
                .any(|x| self.event_reads_class_state(x)),
            ExprKind::Concatenation(parts) => {
                parts.iter().any(|x| self.event_reads_class_state(x))
            }
            ExprKind::Replication(r) => r.exprs.iter().any(|x| self.event_reads_class_state(x)),
            ExprKind::Inside(i) => {
                self.event_reads_class_state(&i.expr)
                    || i.ranges.iter().any(|x| self.event_reads_class_state(x))
            }
            ExprKind::Range(lo, hi) => {
                self.event_reads_class_state(lo) || self.event_reads_class_state(hi)
            }
            ExprKind::SystemCall(call) => {
                call.args.iter().any(|x| self.event_reads_class_state(x))
            }
            ExprKind::Index { expr, index } => {
                self.event_reads_class_state(expr) || self.event_reads_class_state(index)
            }
            ExprKind::RangeSelect(r) => [&r.expr, &r.left, &r.right]
                .into_iter()
                .any(|x| self.event_reads_class_state(x)),
            ExprKind::MemberAccess(_) | ExprKind::Ident(_) => {
                self.event_is_class_scoped_static(e)
                    || self.member_chain_reads_class_state(e) && !self.chain_may_name_vif(e)
            }
            _ => false,
        }
    }

    /// Is a receiver of the member chain `e` (`c` or `c.s` of `c.s.v[2]`) a
    /// class handle?
    fn member_chain_reads_class_state(&self, e: &Expression) -> bool {
        match &e.kind {
            ExprKind::Paren(x) | ExprKind::Index { expr: x, .. } => {
                self.member_chain_reads_class_state(x)
            }
            ExprKind::MemberAccess(m) => {
                self.expr_is_class_handle(&m.expr) || self.member_chain_reads_class_state(&m.expr)
            }
            ExprKind::Ident(h) if h.root.is_none() && h.path.len() >= 2 => {
                let mut prefix = hier_prefix(h);
                while !prefix.path.is_empty() {
                    let receiver = ExprKind::Ident(Box::new(prefix.clone()));
                    if self.expr_is_class_handle(&Expression::new(receiver, e.span)) {
                        return true;
                    }
                    prefix.path.pop();
                }
                false
            }
            _ => false,
        }
    }

    /// §9.4.2: a signal-only waiter cannot follow a selected handle's property
    /// or a class-scoped static event (`@(Class::static_ev)`).
    pub(super) fn event_needs_indexed_class_waiter(&self, event: &EventControl) -> bool {
        if self.module.classes.is_empty() {
            return false;
        }
        let selected = |expr: &Expression| self.event_reads_class_state(expr);
        match event {
            EventControl::EventExpr(terms) => terms.iter().any(|term| selected(&term.expr)),
            EventControl::HierIdentifier(expr) => selected(expr),
            _ => false,
        }
    }

    pub(super) fn event_expr_needs_value_wait(e: &Expression) -> bool {
        match &e.kind {
            // §9.4.2 (#1717): any computed expression (unary, binary,
            // conditional, concat, replication) as well as selects and calls
            // must trigger only when the expression RESULT changes, not when
            // an operand changes without changing the result (`@(x & 0)`).
            ExprKind::Index { .. } => true,
            ExprKind::RangeSelect(_bx_range_select8) => true,
            ExprKind::Unary { .. } => true,
            ExprKind::Binary { .. } => true,
            ExprKind::Conditional { .. } => true,
            ExprKind::Concatenation(_) => true,
            ExprKind::Replication(_bx_replication3) => true,
            ExprKind::Call(_bx_call3) => true,
            ExprKind::SystemCall(_bx_system_call5) => true,
            ExprKind::MemberAccess(bx_member_access14) => { let x = &bx_member_access14.expr; Self::event_expr_needs_value_wait(x) },
            ExprKind::Paren(x) => { Self::event_expr_needs_value_wait(x) },
            ExprKind::NamedArg(bx_named_arg2) if bx_named_arg2.expr.is_some() => { let Some(x) = bx_named_arg2.expr.as_ref() else { unreachable!() }; Self::event_expr_needs_value_wait(x) },
            _ => false,
        }
    }

    /// Every identifier a select expression reads, index and bound
    /// expressions included. Keep a direct subscript with its base so a
    /// fixed struct-array element can resolve to that element's leaves.
    pub(super) fn collect_select_operands<'a>(
        e: &'a Expression,
        out: &mut Vec<(&'a HierarchicalIdentifier, Option<&'a Expression>)>,
    ) {
        match &e.kind {
            ExprKind::Ident(h) => out.push((h, None)),
            ExprKind::NamedArg(bx_named_arg3) if bx_named_arg3.expr.is_some() => { let Some(x) = bx_named_arg3.expr.as_ref() else { unreachable!() }; Self::collect_select_operands(x, out) },
            ExprKind::MemberAccess(bx_member_access15) => { let x = &bx_member_access15.expr; Self::collect_select_operands(x, out) },
            ExprKind::Paren(x) => { Self::collect_select_operands(x, out) },
            ExprKind::Unary { operand: x, .. } => { Self::collect_select_operands(x, out) },
            ExprKind::Index { expr, index } => {
                if let ExprKind::Ident(h) = &expr.kind {
                    out.push((h, Some(e)));
                    Self::collect_select_operands(index, out);
                } else if let Some((h, indices)) = Self::index_chain(e) {
                    out.push((h, Some(e)));
                    for index in indices {
                        Self::collect_select_operands(index, out);
                    }
                } else {
                    Self::collect_select_operands(expr, out);
                    Self::collect_select_operands(index, out);
                }
            }
            ExprKind::RangeSelect(bx_range_select9) => {let (expr, left, right) = (&bx_range_select9.expr, &bx_range_select9.left, &bx_range_select9.right);
                Self::collect_select_operands(expr, out);
                Self::collect_select_operands(left, out);
                Self::collect_select_operands(right, out);
            }
            ExprKind::Binary { left, right, .. } => {
                Self::collect_select_operands(left, out);
                Self::collect_select_operands(right, out);
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                Self::collect_select_operands(condition, out);
                Self::collect_select_operands(then_expr, out);
                Self::collect_select_operands(else_expr, out);
            }
            ExprKind::Call(bx_call4) => {let parts = &bx_call4.args;
                for p in parts {
                    Self::collect_select_operands(p, out);
                }
             },
            ExprKind::SystemCall(bx_system_call6) => {let parts = &bx_system_call6.args;
                for p in parts {
                    Self::collect_select_operands(p, out);
                }
             },
            ExprKind::Concatenation(parts) => {
                for p in parts {
                    Self::collect_select_operands(p, out);
                }
             }
            ExprKind::Replication(rep) => {
                Self::collect_select_operands(&rep.count, out);
                for p in &rep.exprs {
                    Self::collect_select_operands(p, out);
                }
            }
            _ => {}
        }
    }

    /// The value of an elaboration-time constant select index in an event
    /// term: literals and parameters under `+ - *` (`v[W-1]`). None for
    /// anything that can change at run time.
    pub(super) fn event_const_index(&self, e: &Expression, scope: &str) -> Option<i64> {
        match &e.kind {
            ExprKind::Paren(x) => self.event_const_index(x, scope),
            ExprKind::Number(_) => Self::try_const_i64(e),
            ExprKind::Ident(h) => self
                .event_param_value(h, scope)
                .and_then(|v| if v.has_xz() { None } else { v.to_u64() })
                .and_then(|v| i64::try_from(v).ok()),
            ExprKind::Binary { op, left, right } => {
                let l = self.event_const_index(left, scope)?;
                let r = self.event_const_index(right, scope)?;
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

    /// The value of parameter `h` as an event expression names it (bare
    /// under the block's scope, or already qualified).
    pub(super) fn event_param_value(
        &self,
        h: &HierarchicalIdentifier,
        scope: &str,
    ) -> Option<&Value> {
        if h.path.iter().any(|s| !s.selects.is_empty()) {
            return None;
        }
        let raw = h
            .path
            .iter()
            .map(|s| s.name.name.as_str())
            .collect::<Vec<_>>()
            .join(".");
        if !scope.is_empty() {
            if let Some(v) = self.module.parameters.get(&format!("{}.{}", scope, raw)) {
                return Some(v);
            }
        }
        self.module.parameters.get(&raw).or_else(|| {
            self.module
                .parameters
                .get(self.resolve_hier_name(h).as_ref())
        })
    }

    /// §9.4.2: must an always block with this event list run as a process
    /// (a waiter that evaluates the event expressions) rather than as an
    /// edge block? An edge block watches whole signals; a level term on
    /// constant bits of a plain vector (`@(v[3])`, `@(v[7:4])`) is narrowed
    /// to those bits (`narrow_event_mask`), and an edge on one bit
    /// (`@(posedge v[3])`) was given an alias net before classification. Any
    /// other select — a runtime index (`@(mem[i])`, `@(posedge v[i])`), a
    /// part or bit of an array element (`@(mem[3][1])`), an edge left on a
    /// select, an element of a memory stored without element names
    /// (`@(big[5])`: no signal slot, no edge snapshot) — has nothing an edge
    /// block can watch.
    pub(super) fn event_needs_value_waiter(&self, sens: &[Sensitivity], scope: &str) -> bool {
        sens.iter().any(|s| {
            let name = s.signal_name.as_str();
            if let Some(sid) = self.sens_term_sid(name, scope) {
                let Some(e) = &s.value_of else {
                    return false;
                };
                // A member event is driven by changes to the sample mirror,
                // but fires only when the selected member changes.
                if name.starts_with(CB_SAMPLE_PREFIX) {
                    return true;
                }
                if !Self::event_expr_needs_value_wait(e) || self.event_member_of_class_handle(e) {
                    return false;
                }
                return s.edge != EdgeKind::AnyEdge
                    || self.narrow_event_mask(e, sid, scope).is_none();
            }
            self.sens_unnamed_cell(s)
                || s.value_of.as_ref().is_some_and(|e| {
                    // Classification runs before the post-alias leaf map
                    // exists. A scoped struct can have no container slot.
                    self.unpacked_dims_of(name) > 0
                        || Self::event_expr_needs_value_wait(e)
                            && !self.event_member_of_class_handle(e)
                            && !self.event_struct_collection(name)
                            && self.module.var_decl_types.get(name).is_some_and(|dt| {
                                matches!(
                                    self.resolve_dt_ref(dt),
                                    DataType::Struct(su)
                                        if !su.packed
                                            && matches!(su.kind, crate::ast::types::StructUnionKind::Struct)
                                )
                            })
                })
        })
    }

    /// The signal an always block's sensitivity term names: as spelled,
    /// without the top module's prefix, or under the block's instance scope
    /// (an inlined child whose rewrite left the leaf bare) — the order the
    /// edge-block registration resolves terms in.
    pub(super) fn sens_term_sid(&self, name: &str, scope: &str) -> Option<usize> {
        if let Some(&id) = self.signal_name_to_id.get(name) {
            return Some(id);
        }
        let top_prefix = format!("{}.", self.module.name);
        if let Some(&id) = name
            .strip_prefix(top_prefix.as_str())
            .and_then(|b| self.signal_name_to_id.get(b))
        {
            return Some(id);
        }
        if scope.is_empty() {
            return None;
        }
        self.signal_name_to_id
            .get(format!("{}.{}", scope, name).as_str())
            .copied()
    }

    /// Does event term `s` watch a memory cell that has no per-element name —
    /// a packed-arena cell or an unnamed bulk array's (`@(big[5])`, or the
    /// `cell` placeholder of `@(big[i])`)? No signal-id dependency or edge
    /// snapshot covers such a cell; only a waiter polling it can see it move.
    pub(super) fn sens_unnamed_cell(&self, s: &Sensitivity) -> bool {
        let name = s.signal_name.as_str();
        if self.signal_name_to_id.contains_key(name) {
            return false;
        }
        if resolve_array_elem_id(name, &self.array_first_id).is_some()
            || resolve_nd_array_elem_id(name, &self.array_nd_first_id).is_some()
        {
            return true;
        }
        s.value_of.is_some() && self.array_has_unnamed_cells(name)
    }

    /// Are the cells of the 1-D / 2-D / N-D array `base` stored without names
    /// (in the packed arena, or as an unnamed bulk array)?
    pub(super) fn array_has_unnamed_cells(&self, base: &str) -> bool {
        if let Some(&(first, lo, _)) = self.array_first_id.get(base) {
            return is_packed_id(first)
                || !self
                    .signal_name_to_id
                    .contains_key(format!("{}[{}]", base, lo).as_str());
        }
        if let Some((first, shape)) = self.array_nd_first_id.get(base) {
            if is_packed_id(*first) {
                return true;
            }
            let mut probe = String::from(base);
            for &(lo, _) in shape {
                probe.push('[');
                Self::push_i64(&mut probe, lo);
                probe.push(']');
            }
            return !self.signal_name_to_id.contains_key(probe.as_str());
        }
        false
    }

    fn event_struct_collection(&self, name: &str) -> bool {
        self.has_dynamic_array(name)
            || self.has_queue_var(name)
            || self.has_assoc_entry(name)
    }

    /// §11.2.1: every value operand of a fixed element index must be constant.
    /// The general evaluator supplies its width, signing and value separately.
    fn event_struct_index_is_constant(&self, e: &Expression) -> bool {
        let constant = |e: &Expression| self.event_struct_index_is_constant(e);
        let params = &self.module.parameters;
        match &e.kind {
            ExprKind::Number(_) | ExprKind::StringLiteral(_) | ExprKind::TypeLiteral(_) => true,
            ExprKind::Ident(h) if h.path.iter().all(|s| s.selects.is_empty()) => {
                match h.path.as_slice() {
                    [name] => {
                        self.frame_bound_bare_name(h).is_none()
                            && params.contains_key(&name.name.name)
                            // The runtime signal table also contains parameters.
                            && !self
                                .module
                                .signals
                                .contains_key(self.resolve_hier_name(h).as_ref())
                    }
                    [pkg, name] if self.module.packages.contains(&pkg.name.name) => {
                        params.contains_key(&format!("{}::{}", pkg.name.name, name.name.name))
                    }
                    _ => {
                        let name = h
                            .path
                            .iter()
                            .map(|s| s.name.name.as_str())
                            .collect::<Vec<_>>()
                            .join(".");
                        params.contains_key(&name)
                    }
                }
            }
            ExprKind::MemberAccess(bx_member_access16) => { let (expr, member) = (&bx_member_access16.expr, &bx_member_access16.member); match &expr.kind {
                ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
                    let base = &h.path[0].name.name;
                    self.frame_bound_bare_name(h).is_none()
                        && (params.contains_key(&format!("{base}.{}", member.name))
                            || self.module.packages.contains(base)
                                && params.contains_key(&format!("{base}::{}", member.name)))
                }
                _ => false,
            } },
            ExprKind::Paren(x) => constant(x),
            ExprKind::Unary { op, operand } => {
                !matches!(
                    op,
                    UnaryOp::PreIncr | UnaryOp::PreDecr | UnaryOp::PostIncr | UnaryOp::PostDecr
                ) && constant(operand)
            }
            ExprKind::Binary { left, right, .. } => constant(left) && constant(right),
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => constant(condition) && constant(then_expr) && constant(else_expr),
            ExprKind::Index { expr, index } => constant(expr) && constant(index),
            ExprKind::RangeSelect(bx_range_select10) => { let (expr, left, right) = (&bx_range_select10.expr, &bx_range_select10.left, &bx_range_select10.right); constant(expr) && constant(left) && constant(right) },
            ExprKind::Concatenation(parts) => parts.iter().all(constant),
            ExprKind::Replication(bx_replication4) => { let (count, exprs) = (&bx_replication4.count, &bx_replication4.exprs); constant(count) && exprs.iter().all(constant) },
            ExprKind::SystemCall(bx_system_call7) => {let (name, args) = (&bx_system_call7.name, &bx_system_call7.args);
                // Only pure intrinsics handled by the constant evaluator can
                // supply an index. Calls such as $time have no value operands.
                matches!(
                    name.as_str(),
                    "$signed"
                        | "$unsigned"
                        | "$clog2"
                        | "$bits"
                        | "$countbits"
                        | "$countones"
                        | "$onehot"
                        | "$onehot0"
                        | "$isunknown"
                        | "$rtoi"
                        | "$itor"
                        | "$realtobits"
                        | "$bitstoreal"
                        | "$shortrealtobits"
                        | "$__xz_size_cast"
                        | "$__xz_type_cast"
                        | "$__xz_named_cast"
                ) && args.iter().all(constant)
            }
            _ => false,
        }
    }

    fn event_struct_leaves(
        &self,
        name: &str,
        dims: usize,
        select: Option<&Expression>,
    ) -> Option<&[usize]> {
        let leaves = self.unpacked_struct_sens.get(name)?;
        if self.event_struct_collection(name) {
            return None;
        }
        let Some(select) = select else {
            return Some(leaves);
        };
        let (_, indices) = Self::index_chain(select)?;
        if dims == 0 || indices.len() != dims {
            return None;
        }
        use std::fmt::Write as _;
        let mut element = name.to_owned();
        for index in indices {
            if !self.event_struct_index_is_constant(index) {
                return None;
            }
            // Use SystemVerilog's width and signing for the selected cell.
            let v = super::elaborate::eval_const_expr_val_env(index, &self.module.parameters);
            if v.is_real || v.width > 64 {
                return None;
            }
            write!(element, "[{}]", v.to_index()?).ok()?;
        }
        self.unpacked_struct_sens.get(&element).map(Vec::as_slice)
    }

    /// §9.4.2, §25.9: rebase each virtual-interface member that is an
    /// operand of an operator expression (`@(posedge vif.clk && vif.en)`),
    /// so the event waits on the bound instance's signals. `None` when no
    /// operand changed.
    fn vif_rebase_operands(&self, e: &Expression) -> Option<Expression> {
        let sub = |x: &Expression| -> (Expression, bool) {
            match self
                .vif_rebase_expr(x)
                .or_else(|| self.vif_rebase_operands(x))
            {
                Some(r) => (r, true),
                None => (x.clone(), false),
            }
        };
        let kind = match &e.kind {
            ExprKind::Paren(inner) => {
                let (i, c) = sub(inner);
                if !c {
                    return None;
                }
                ExprKind::Paren(Box::new(i))
            }
            ExprKind::Unary { op, operand } => {
                let (o, c) = sub(operand);
                if !c {
                    return None;
                }
                ExprKind::Unary {
                    op: *op,
                    operand: Box::new(o),
                }
            }
            ExprKind::Binary { op, left, right } => {
                let (l, cl) = sub(left);
                let (r, cr) = sub(right);
                if !cl && !cr {
                    return None;
                }
                ExprKind::Binary {
                    op: *op,
                    left: Box::new(l),
                    right: Box::new(r),
                }
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                let (c0, a) = sub(condition);
                let (t, b) = sub(then_expr);
                let (f, d) = sub(else_expr);
                if !(a || b || d) {
                    return None;
                }
                ExprKind::Conditional {
                    condition: Box::new(c0),
                    then_expr: Box::new(t),
                    else_expr: Box::new(f),
                }
            }
            _ => return None,
        };
        Some(Expression::new(kind, e.span))
    }

    /// `e`, an operator expression, with each operand that is a dotted path
    /// to a signal (`u.clk`) as the one name the event controls read. None
    /// when it has no such operand.
    fn flat_instance_operands(&self, e: &Expression) -> Option<Expression> {
        let mut out = e.clone();
        let subs: Vec<&mut Expression> = match &mut out.kind {
            ExprKind::Paren(x) | ExprKind::Unary { operand: x, .. } => vec![x],
            ExprKind::Binary { left, right, .. } => vec![left, right],
            ExprKind::Conditional { condition, then_expr, else_expr } => {
                vec![condition, then_expr, else_expr]
            }
            ExprKind::Concatenation(parts) => parts.iter_mut().collect(),
            _ => return None,
        };
        let mut changed = false;
        for sub in subs {
            let flat = match &sub.kind {
                ExprKind::MemberAccess(_) => Self::member_chain_as_flat_ident_for_sens(sub)
                    .filter(|_| {
                        Self::flatten_member_path(sub).is_some_and(|path| {
                            self.signal_name_to_id.contains_key(path.join(".").as_str())
                        })
                    }),
                _ => self.flat_instance_operands(sub),
            };
            if let Some(flat) = flat {
                *sub = flat;
                changed = true;
            }
        }
        changed.then_some(out)
    }

    /// §9.4.2: signal names an event term must arm on for the collection
    /// method calls it contains (`@(q.size())`, `@(q.sum() > 0)`,
    /// `@($bits(q))`). `collect_ident_names` gathers only call arguments,
    /// so such a term armed on an empty sensitivity and an `always` block
    /// never refired when the collection resized or an element changed.
    /// A resizable collection's `.size` proxy is dirtied on resize and on
    /// element writes; a fixed array's elements are its own signals. The
    /// caller attaches the term as `value_of`, so the wake path compares
    /// the expression's value and an element write does not fire a
    /// `size()` term whose value did not change.
    fn collection_method_sens_names(&self, e: &Expression, out: &mut Vec<String>) {
        match &e.kind {
            ExprKind::Paren(inner) | ExprKind::Unary { operand: inner, .. } => {
                self.collection_method_sens_names(inner, out)
            }
            ExprKind::Binary { left, right, .. } => {
                self.collection_method_sens_names(left, out);
                self.collection_method_sens_names(right, out);
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                self.collection_method_sens_names(condition, out);
                self.collection_method_sens_names(then_expr, out);
                self.collection_method_sens_names(else_expr, out);
            }
            ExprKind::Concatenation(parts) => {
                for p in parts {
                    self.collection_method_sens_names(p, out);
                }
            }
            ExprKind::Index { expr, index } => {
                self.collection_method_sens_names(expr, out);
                self.collection_method_sens_names(index, out);
            }
            ExprKind::SystemCall(sc) => {
                // §9.4.2, §20.6.2: `@($bits(q))` changes with q's size.
                if sc.name == "$bits" {
                    for a in &sc.args {
                        if let ExprKind::Ident(h) = &a.kind {
                            self.push_collection_sens_name(h, out);
                        }
                    }
                }
                for a in &sc.args {
                    self.collection_method_sens_names(a, out);
                }
            }
            ExprKind::Call(call) => {
                let (func, args) = (&call.func, &call.args);
                let receiver = match &func.kind {
                    ExprKind::Ident(h) if h.path.len() >= 2 => {
                        let meth = &h.path.last().unwrap().name.name;
                        (matches!(
                            meth.as_str(),
                            "size" | "num" | "exists" | "sum" | "product" | "and" | "or" | "xor"
                        ) && h.path[..h.path.len() - 1]
                            .iter()
                            .all(|s| s.selects.is_empty()))
                        .then(|| {
                            let mut recv = (**h).clone();
                            recv.path.truncate(h.path.len() - 1);
                            recv
                        })
                    }
                    ExprKind::MemberAccess(m)
                        if matches!(
                            m.member.name.as_str(),
                            "size" | "num" | "exists" | "sum" | "product" | "and" | "or" | "xor"
                        ) =>
                    {
                        match &m.expr.kind {
                            ExprKind::Ident(h) => Some((**h).clone()),
                            _ => None,
                        }
                    }
                    _ => None,
                };
                if let Some(recv) = receiver {
                    self.push_collection_sens_name(&recv, out);
                }
                for a in args {
                    self.collection_method_sens_names(a, out);
                }
            }
            _ => {}
        }
    }

    fn push_collection_sens_name(
        &self,
        hier: &HierarchicalIdentifier,
        out: &mut Vec<String>,
    ) {
        let name = self.resolve_hier_name(hier).into_owned();
        if self.module.queue_vars.contains(&name)
            || self.module.dynamic_arrays.contains(&name)
            || self.module.associative_arrays.contains_key(&name)
        {
            let proxy = format!("{name}.size");
            if !out.contains(&proxy) {
                out.push(proxy);
            }
        } else if let Some((lo, hi, _)) = self.module.arrays.get(&name) {
            for i in *lo..=*hi {
                let elem = format!("{name}[{i}]");
                if !out.contains(&elem) {
                    out.push(elem);
                }
            }
        }
    }

    pub(super) fn event_to_sens(&self, event: &EventControl) -> Vec<Sensitivity> {
        // §13.5.2: inside a task, an event control on a `ref` formal waits
        // on the ACTUAL (see `ref_event_control`).
        if self.ref_redirect_possible() {
            if let Some(ev) = self.ref_event_control(event) {
                return self.event_to_sens(&ev);
            }
        }
        // Walk past Paren / RangeSelect / BitSelect / Concatenation wrappers
        // to find the underlying Ident(s). For E902 etc. that use
        // `always @(sig[5:0] or other)` the sensitivity expression is a
        // RangeSelect of an Ident; the previous code only matched bare
        // Ident and silently dropped the rest, leaving the always-block
        // never re-triggered when `sig` changed (the E902 hello-test
        // root-cause stall in cr_ifu_ibuf's pop0_shift_vld decoder).
        fn collect_ident_names<'a>(
            e: &'a Expression,
            out: &mut Vec<(&'a HierarchicalIdentifier, Option<&'a Expression>)>,
        ) {
            match &e.kind {
                ExprKind::Ident(h) => out.push((h, None)),
                ExprKind::NamedArg(bx_named_arg4) if bx_named_arg4.expr.is_some() => { let Some(inner) = bx_named_arg4.expr.as_ref() else { unreachable!() }; collect_ident_names(inner, out) },
            ExprKind::Paren(inner) => { collect_ident_names(inner, out) },
                ExprKind::RangeSelect(bx_range_select11) => { let expr = &bx_range_select11.expr; collect_ident_names(expr, out) },
                ExprKind::Index { expr, .. } => collect_ident_names(expr, out),
                // §9.4.2: call arguments are operands of an explicit event.
                ExprKind::Call(bx_call5) => {let parts = &bx_call5.args;
                    for p in parts {
                        collect_ident_names(p, out);
                    }
                 },
            ExprKind::SystemCall(bx_system_call8) => {let parts = &bx_system_call8.args;
                    for p in parts {
                        collect_ident_names(p, out);
                    }
                 },
            ExprKind::Concatenation(parts) => {
                    for p in parts {
                        collect_ident_names(p, out);
                    }
                 }
                ExprKind::Replication(rep) => {
                    for p in &rep.exprs {
                        collect_ident_names(p, out);
                    }
                }
                // §9.4.2: an ARBITRARY expression is a legal event control —
                // `always @(a + 1)` must fire on every change of `a`. These
                // shapes collected NO identifiers, so the block armed on an
                // empty sensitivity and fired once at t=0, then froze.
                // Sensitizing to every operand signal over-approximates
                // "expression value changed" the same way `@(*)` does.
                ExprKind::Binary { left, right, .. } => {
                    collect_ident_names(left, out);
                    collect_ident_names(right, out);
                }
                ExprKind::Unary { operand, .. } => collect_ident_names(operand, out),
                ExprKind::Conditional {
                    condition,
                    then_expr,
                    else_expr,
                } => {
                    collect_ident_names(condition, out);
                    collect_ident_names(then_expr, out);
                    collect_ident_names(else_expr, out);
                }
                _ => {}
            }
        }
        match event {
            EventControl::EventExpr(exprs) => {
                let mut out: Vec<Sensitivity> = Vec::with_capacity(exprs.len());
                for ee in exprs {
                    let iff = ee.iff.clone().map(Rc::new);
                    let edge = match ee.edge {
                        Some(Edge::Posedge) => EdgeKind::Posedge,
                        Some(Edge::Negedge) => EdgeKind::Negedge,
                        Some(Edge::Edge) => EdgeKind::LsbEdge,
                        None => EdgeKind::AnyEdge,
                    };
                    if let Some(key) = self.event_ref_key_static(&ee.expr) {
                        let canon = self.resolve_event_key(&key);
                        out.push(Sensitivity {
                            signal_name: canon,
                            edge,
                            iff: iff.clone(),
                            value_of: None,
                        });
                        continue;
                    }
                    // §25.8/§25.9: a term whose receiver is a bound virtual
                    // interface (`@(cfg.vif.data)`, `@(posedge d.vif.clk)`,
                    // `@(c.vif.cb)`) waits on the bound instance's signal.
                    let ee_vif;
                    let ee = match self
                        .vif_rebase_expr(&ee.expr)
                        .or_else(|| self.vif_rebase_operands(&ee.expr))
                    {
                        Some(expr) => {
                            ee_vif = crate::ast::stmt::EventExpr {
                                edge: ee.edge,
                                expr,
                                iff: ee.iff.clone(),
                                span: ee.span,
                            };
                            &ee_vif
                        }
                        None => ee,
                    };
                    // §14.13: an element of an unpacked-array clocking input
                    // changes at the clocking event, not with the net.
                    if let Some((terms, whole)) =
                        self.clocking_array_event(&ee.expr, edge, iff.clone())
                    {
                        let value_of = (!whole).then(|| Rc::new(ee.expr.clone()));
                        out.extend(terms.into_iter().map(|t| Sensitivity {
                            value_of: value_of.clone(),
                            ..t
                        }));
                        continue;
                    }
                    // §9.4.2, §23.6: a signal of an instance is an operand of an
                    // expression too (`@(posedge (u.clk && u.en))` in a task).
                    let ee_ops;
                    let ee = match self.flat_instance_operands(&ee.expr) {
                        Some(expr) => {
                            ee_ops = crate::ast::stmt::EventExpr {
                                edge: ee.edge,
                                expr,
                                iff: ee.iff.clone(),
                                span: ee.span,
                            };
                            &ee_ops
                        }
                        None => ee,
                    };                    // §14.13: normalize a plain dotted chain (`@(vif.cb)` in a
                    // subroutine body) to the flat Ident every arm below
                    // expects — the chain form collected no identifiers and
                    // armed the wait on nothing.
                    let ee_norm;
                    let ee = match Self::member_chain_as_flat_ident_for_sens(&ee.expr) {
                        Some(flat) => {
                            ee_norm = crate::ast::stmt::EventExpr {
                                edge: ee.edge,
                                expr: flat,
                                iff: ee.iff.clone(),
                                span: ee.span,
                            };
                            &ee_norm
                        }
                        None => ee,
                    };
                    // §14.13: a member or an element below a clockvar changes
                    // with the sample.
                    if let Some(sensitivity) = self.clocking_chain_sensitivity(
                        &ee.expr,
                        edge,
                        iff.clone(),
                    ) {
                        out.push(sensitivity);
                        continue;
                    }
                    // §14.3, §27.6: a clocking block through an indexed scope
                    // (`@(gen[2].cb)`) is keyed by the copy's name.
                    let ee_idx;
                    let ee = match self.clocking_indexed_term_as_ident(&ee.expr) {
                        Some(flat) => {
                            ee_idx = crate::ast::stmt::EventExpr {
                                edge: ee.edge,
                                expr: flat,
                                iff: ee.iff.clone(),
                                span: ee.span,
                            };
                            &ee_idx
                        }
                        None => ee,
                    };
                    // §23.6/§27.5: the same normalisation for a path that
                    // enters a scope through an INDEXED one
                    // (`always @(posedge gen_blk[0].u.sig)`).
                    // `rewrite_expr_impl` leaves such a path as
                    // `MemberAccess{MemberAccess{Index{MemberAccess{Ident}}}}`;
                    // neither `collect_ident_names` (no `MemberAccess` arm) nor
                    // `member_chain_as_flat_ident_for_sens` (bails on the
                    // `Index` base) collects an `Ident` from it, so the block
                    // armed on an EMPTY sensitivity, woke once at t=0 through
                    // the no-signal fallback, and never fired again — every
                    // flop inside a generate-array instance whose clock the
                    // parent substitutes as a hierarchical name was dead.
                    let ee_idx;
                    let ee = match self
                        .fold_indexed_elem_path(&ee.expr)
                        .or_else(|| self.fold_indexed_hier_path(&ee.expr))
                    {
                        Some(folded) => {
                            ee_idx = crate::ast::stmt::EventExpr {
                                edge: ee.edge,
                                expr: folded,
                                iff: ee.iff.clone(),
                                span: ee.span,
                            };
                            &ee_idx
                        }
                        None => ee,
                    };
                    let edge = match ee.edge {
                        Some(Edge::Posedge) => EdgeKind::Posedge,
                        Some(Edge::Negedge) => EdgeKind::Negedge,
                        Some(Edge::Edge) => EdgeKind::LsbEdge,
                        None => EdgeKind::AnyEdge,
                    };
                    // §15.5 an event-ARRAY element (`always @(ev[1])`).
                    // `collect_ident_names` walks past the Index to the base,
                    // which for an event array is the array name and not a
                    // 1-bit signal — so the block armed on nothing and never
                    // fired. Each element has its own backing signal, so name
                    // it directly. Only a literal index is handled here
                    // (`event_to_sens` cannot evaluate); a variable index
                    // keeps the old behaviour.
                    if let ExprKind::Index { expr: base, index } = &ee.expr.kind {
                        if let (ExprKind::Ident(bh), ExprKind::Number(n)) =
                            (&base.kind, &index.kind)
                            && let NumberLiteral::Integer { value, .. } = &**n
                        {
                            if bh.path.len() == 1 {
                                let key = format!("{}[{}]", bh.path[0].name.name, value);
                                if self.module.events.contains(key.as_str()) {
                                    out.push(Sensitivity {
                                        signal_name: self.resolve_event_key(&key),
                                        edge,
                                        iff: iff.clone(),
                                        value_of: None,
                                    });
                                    continue;
                                }
                            }
                            // §9.4.2: `@(arr[1])` on an UNPACKED array — each
                            // element is its own signal, and walking past the
                            // Index to the base name armed the wait on a
                            // signal that doesn't exist (never fired). Only a
                            // literal index resolves here; a variable index
                            // keeps the old base-name behavior.
                            let bn = self.resolve_hier_name(bh);
                            if self.has_array_entry(&*bn) {
                                out.push(Sensitivity {
                                    signal_name: format!("{}[{}]", bn, value.replace('_', "")),
                                    edge,
                                    iff: iff.clone(),
                                    value_of: None,
                                });
                                continue;
                            }
                        }
                    }
                    // §9.4.2: an event expression that SELECTS — a bit or part
                    // of a vector (`@(posedge v[3])`), an unpacked-array
                    // element through a runtime index (`@(mem[i])`), a bit of
                    // an element (`@(negedge mem[3][1])`) — is an event on the
                    // VALUE of that expression. Its terms are every operand it
                    // reads, the indices included (a change of `i` re-selects),
                    // plus a `cell` placeholder per unpacked array it selects
                    // from: an element has no name of its own here, so the
                    // waiter looks the cell up when it arms (see
                    // `resolve_cell_terms`). Every term then carries the
                    // expression (`value_of`), and the edge applies to the
                    // expression's value, not to a whole operand.
                    // Not inside a class method: there the operands are
                    // reached through handles (`vif.data[0]`), which only
                    // the waiting process can evaluate.
                    let in_method = self.this_stack.last().copied().flatten().is_some();
                    // §25.9, §14.13: except a select of a design signal or a
                    // clockvar the path names outright, once the virtual
                    // interface is resolved (`vif.cb.v[3]` is `bus.cb.v[3]`).
                    let ee_sel;
                    let mut method_select = false;
                    let ee = match in_method
                        .then(|| self.method_signal_select(&ee.expr))
                        .flatten()
                    {
                        Some(expr) => {
                            method_select = true;
                            ee_sel = crate::ast::stmt::EventExpr {
                                edge: ee.edge,
                                expr,
                                iff: ee.iff.clone(),
                                span: ee.span,
                            };
                            &ee_sel
                        }
                        None => ee,
                    };
                    let selects = Self::event_expr_needs_value_wait(&ee.expr)
                        && !in_method
                        && !self.event_member_of_class_handle(&ee.expr);
                    let value_expr = Self::peel_parens(&ee.expr);
                    let expand_structs = selects && !self.unpacked_struct_sens.is_empty();
                    let mut idents = Vec::new();
                    if selects {
                        Self::collect_select_operands(&ee.expr, &mut idents);
                    } else {
                        collect_ident_names(&ee.expr, &mut idents);
                    }
                    let term_start = out.len();
                    let mut expanded = false;
                    let mut value_of = None;
                    // §9.4.2: arm on the `.size` proxy (or fixed elements)
                    // of every collection a method call in this term reads;
                    // the non-trivial-expression block below attaches the
                    // term as `value_of` for the value comparison.
                    let mut coll_names = Vec::new();
                    self.collection_method_sens_names(&ee.expr, &mut coll_names);
                    for signal_name in coll_names {
                        out.push(Sensitivity {
                            signal_name,
                            edge,
                            iff: iff.clone(),
                            value_of: None,
                        });
                    }
                    // The elements of array clocking inputs among the operands
                    // of an expression, which the loop below passes over.
                    let mut sampled: Vec<*const HierarchicalIdentifier> = Vec::new();
                    self.clocking_array_operands(&ee.expr, &mut |operand| {
                        let Some((terms, _)) =
                            self.clocking_array_event(operand, edge, iff.clone())
                        else {
                            return;
                        };
                        out.extend(terms);
                        let mut base = operand;
                        loop {
                            base = match &base.kind {
                                ExprKind::Paren(x) | ExprKind::Index { expr: x, .. } => x,
                                ExprKind::RangeSelect(r) => &r.expr,
                                ExprKind::MemberAccess(m) => &m.expr,
                                _ => break,
                            };
                        }
                        if let ExprKind::Ident(h) = &base.kind {
                            sampled.push(&**h);
                        }
                    });
                    for &(h, select) in &idents {
                        if sampled.iter().any(|s| std::ptr::eq(*s, h)) {
                            continue;
                        }
                        if selects {
                            // A parameter in an index (`v[W-1]`) never changes.
                            if self.event_param_value(h, "").is_some() {
                                continue;
                            }
                            let bn = self.resolve_hier_name(h);
                            let dims = self.unpacked_dims_of(&bn);
                            // §9.4.2: watch the leaf slots written by assignments
                            // to an unpacked struct or fixed array of structs.
                            if expand_structs
                                && let Some(leaves) = self.event_struct_leaves(&bn, dims, select)
                            {
                                expanded = true;
                                out.extend(leaves.iter().map(|&id| Sensitivity {
                                    signal_name: self.name_for_id(id).to_string(),
                                    edge,
                                    iff: iff.clone(),
                                    value_of: None,
                                }));
                                continue;
                            }
                            if dims > 0 {
                                out.push(Sensitivity {
                                    signal_name: bn.into_owned(),
                                    edge,
                                    iff: iff.clone(),
                                    value_of: None,
                                });
                                continue;
                            }
                        }
                        // LRM §14.3: `@(cb)` naming a clocking block means the
                        // block's clock event (`@(posedge clk)`), not a signal
                        // literally called `cb`. Without this substitution the
                        // sensitivity targeted a nonexistent signal and never
                        // fired, so `@(cb)` returned at t=0 (a no-op). For an
                        // interface-scoped block `@(iface.cb)` the clocking key
                        // is the RAW dotted path (`iface.cb`); `resolve_hier_name`
                        // strips the instance prefix to `cb`, so try the raw path
                        // first, then the resolved name.
                        let segs: Vec<&str> = h.path.iter().map(|s| s.name.name.as_str()).collect();
                        // §27.6: `@(gen[1].cb)` names the block of copy 1.
                        let scoped = Self::clocking_scoped_segs(h);
                        let csegs = Self::clocking_segs(h, &scoped);
                        if let Some(sensitivity) = self.clockvar_member_sensitivity(
                            &csegs, &ee.expr, edge, iff.clone(),
                        ) {
                            out.push(sensitivity);
                            continue;
                        }
                        // §14.13 `@(cb.sig)` — sensitize to the hidden sample
                        // mirror so the event lands at the clocking edge and
                        // only when the sample actually changed.
                        if csegs.len() >= 2 {
                            if let Some(cbk) = self.resolve_clocking_key(&csegs[..csegs.len() - 1])
                            {
                                let hidden = Self::clocking_mirror_name(
                                    &self.module,
                                    &cbk,
                                    csegs[csegs.len() - 1],
                                );
                                if self.signal_name_to_id.contains_key(hidden.as_str()) {
                                    out.push(Sensitivity {
                                        signal_name: hidden,
                                        edge,
                                        iff: iff.clone(),
                                        value_of: None,
                                    });
                                    continue;
                                }
                            }
                        }
                        // §15.5.3: `@(ev.triggered)` blocks until the event
                        // fires — the wakeable signal is the EVENT, not a
                        // "triggered" leaf. Without the strip the sensitivity
                        // named nonexistent "ev.triggered", fell into the
                        // no-signal delta-yield fallback and woke at t=0
                        // (issue #68).
                        if segs.len() >= 2 && *segs.last().unwrap() == "triggered" {
                            let head = segs[..segs.len() - 1].join(".");
                            let leaf = segs[segs.len() - 2];
                            let full = segs.join(".");
                            if let Some(key) = self.hier_event_key(&head, leaf, &full) {
                                out.push(Sensitivity {
                                    signal_name: self.resolve_event_key(&key),
                                    edge,
                                    iff: iff.clone(),
                                    value_of: None,
                                });
                                continue;
                            }
                        }
                        let mut sig = self.resolve_hier_name(h);
                        // `@(bus.clk_i)` / `@(this.drv.bus.clk_i)` inside a
                        // class: `resolve_hier_name` strips the handle prefix
                        // to the LEAF, which is not a signal — late-bind the
                        // raw chain through the live handles instead (the
                        // snitch driver stall: every wait degenerated to a
                        // same-time yield and the run never left time 0).
                        if !self.signal_name_to_id.contains_key(sig.as_ref())
                            && !self.sig_contains_key(&*sig)
                        {
                            let raw = segs.join(".");
                            if let Some(resolved) = self.resolve_sens_name_via_handles(&raw) {
                                sig = std::borrow::Cow::Owned(resolved);
                            }
                        }
                        let cb_key = self
                            .resolve_clocking_key(&csegs)
                            .unwrap_or_else(|| sig.to_string());
                        if ee.edge.is_none() {
                            if let Some(s) = self.clocking_event_sens(&cb_key, iff.clone()) {
                                out.push(s);
                                continue;
                            }
                        }
                        // §9.4.2/§7.2.1: `@(s.a)` on a PACKED STRUCT field —
                        // no standalone signal backs the field (it is a slice
                        // of the base vector), so a name-keyed sensitivity
                        // armed nothing and the waiter fell into the
                        // delta-yield (spurious t=0 wake). Arm the BASE and
                        // let the wake path compare the FIELD's value against
                        // the armed snapshot (the non-trivial-expression
                        // machinery).
                        if !self.signal_name_to_id.contains_key(sig.as_ref())
                            && !self.sig_contains_key(&*sig)
                        {
                            if let Some((base, _off, _w)) = self.packed_leaf_of_hier(&sig) {
                                out.push(Sensitivity {
                                    signal_name: base,
                                    edge,
                                    iff: iff.clone(),
                                    value_of: Some(
                                        value_of
                                            .get_or_insert_with(|| Rc::new(ee.expr.clone()))
                                            .clone(),
                                    ),
                                });
                                continue;
                            }
                        }
                        out.push(Sensitivity {
                            signal_name: sig.to_string(),
                            edge,
                            iff: iff.clone(),
                            value_of: None,
                        });
                    }
                    // §9.4.2: a non-trivial event expression fires on its
                    // VALUE change, not on any operand write — attach the
                    // term expression so the wake path can compare against
                    // the armed value (guard_prev).
                    if selects
                        || method_select
                        || matches!(
                            &value_expr.kind,
                            ExprKind::Call(_)
                                | ExprKind::SystemCall(_)
                                | ExprKind::Binary { .. }
                                | ExprKind::Unary { .. }
                                | ExprKind::Conditional { .. }
                        )
                    {
                        if term_start < out.len() {
                            let expr = value_of.unwrap_or_else(|| Rc::new(ee.expr.clone()));
                            for sens in &mut out[term_start..] {
                                sens.value_of = Some(expr.clone());
                            }
                        }
                    }
                    if expanded && idents.len() > 1 {
                        let terms = out.split_off(term_start);
                        let mut seen = HashSet::default();
                        out.extend(terms.iter().filter_map(|s| {
                            seen.insert(s.signal_name.as_str()).then(|| s.clone())
                        }));
                    } else if selects && !expanded {
                        // `mem[i] ^ mem[i+1]` names `mem` and `i` twice.
                        let mut k = term_start;
                        while k < out.len() {
                            if out[term_start..k]
                                .iter()
                                .any(|o| o.signal_name == out[k].signal_name)
                            {
                                out.remove(k);
                            } else {
                                k += 1;
                            }
                        }
                    }
                    // P6: `@(posedge vif.clk)` — a virtual-interface member is a
                    // MemberAccess, which collect_ident_names doesn't gather.
                    // Resolve `vif.member` through the this-relative
                    // virtual-interface binding (`<bound>.member`) so the driver/
                    // monitor suspend on the real interface clock/reset instead
                    // of spinning on an empty sensitivity.
                    // §14.13 `@(cb.sig)` written as a MemberAccess (the shape
                    // the parser produces for a sensitivity list, and inside
                    // subroutines): sensitize to the hidden sample mirror so
                    // the event lands at the clocking edge, only on a change.
                    // Without this the sensitivity came out EMPTY and the
                    // always block fired once at t=0 and never again.
                    if idents.is_empty()
                        && !self.clocking_meta.is_empty()
                        && let Some(segs) = Self::flatten_member_path(&ee.expr)
                    {
                        let refs: Vec<_> = segs.iter().map(String::as_str).collect();
                        if let Some(sensitivity) = self.clockvar_member_sensitivity(
                            &refs, &ee.expr, edge, iff.clone(),
                        ) {
                            out.push(sensitivity);
                            continue;
                        }
                    }
                    if idents.is_empty() && ee.edge.is_none() {
                        if let Some(segs) = Self::flatten_member_path(&ee.expr) {
                            // §15.5.3 `@(<hier>.<event>.triggered)` — the
                            // MemberAccess shape the parser produces for an
                            // event reached through a hierarchical path
                            // (`@(u_if.set_opt_reg.triggered)`). The flattened
                            // Ident shape is handled in the ident loop above;
                            // this form never reached it (collect_ident_names
                            // does not walk MemberAccess), so the sensitivity
                            // came out empty and the wait returned at t=0.
                            if segs.len() >= 2 && segs[segs.len() - 1] == "triggered" {
                                let ev = segs[..segs.len() - 1].join(".");
                                let leaf = segs[segs.len() - 2].clone();
                                let full = segs.join(".");
                                if let Some(k) = self.hier_event_key(&ev, &leaf, &full) {
                                    out.push(Sensitivity {
                                        signal_name: self.resolve_event_key(&k),
                                        edge: EdgeKind::AnyEdge,
                                        iff: iff.clone(),
                                        value_of: None,
                                    });
                                    continue;
                                }
                            }
                            if segs.len() >= 2 {
                                let refs: Vec<&str> = segs.iter().map(|x| x.as_str()).collect();
                                if let Some(cbk) =
                                    self.resolve_clocking_key(&refs[..refs.len() - 1])
                                {
                                    let hidden = Self::clocking_mirror_name(
                                        &self.module,
                                        &cbk,
                                        refs[refs.len() - 1],
                                    );
                                    if self.signal_name_to_id.contains_key(hidden.as_str()) {
                                        out.push(Sensitivity {
                                            signal_name: hidden,
                                            edge,
                                            iff: iff.clone(),
                                            value_of: None,
                                        });
                                        continue;
                                    }
                                }
                            }
                        }
                    }
                    if idents.is_empty() {
                        if let ExprKind::MemberAccess(bx_member_access17) = &ee.expr.kind {let (base, member) = (&bx_member_access17.expr, &bx_member_access17.member);
                            if let ExprKind::Ident(bh) = &base.kind {
                                if bh.path.len() == 1 {
                                    let vifname = bh.path[0].name.name.clone();
                                    let bound =
                                        self.this_stack.last().copied().flatten().and_then(|h| {
                                            self.virtual_iface_bindings
                                                .get(&(h, vifname.clone()))
                                                .map(|(b, _)| b.clone())
                                        });
                                    if let Some(b) = bound {
                                        out.push(Sensitivity {
                                            signal_name: format!("{}.{}", b, member.name),
                                            edge,
                                            iff: iff.clone(),
                                            value_of: None,
                                        });
                                    }
                                }
                            }
                        }
                    }
                }
                out
            }
            EventControl::Identifier(id) => {
                // LRM §14.3: `@(cb)` where `cb` names a clocking block
                // synchronizes to that block's clock event (its declared
                // `@(posedge clk)`), NOT a signal literally called `cb`. The
                // old code built a sensitivity on a nonexistent signal `cb`,
                // which never fired — so `@(cb)` returned at t=0 (a no-op) and
                // any `@(cb); ...` sampling loop in a direct-SV testbench spun
                // instead of stepping the clock. Substitute the block's
                // clocking event. Falls through to a plain named event when
                // `id` is an ordinary `event`/signal, preserving prior behavior.
                if let Some(s) = self
                    .resolve_clocking_key(&[id.name.as_str()])
                    .and_then(|k| self.clocking_event_sens(&k, None))
                {
                    vec![s]
                } else {
                    vec![Sensitivity {
                        signal_name: {
                            let key = self.lexical_event_name(&id.name);
                            if self.module.events.contains(&key) {
                                key
                            } else {
                                id.name.clone()
                            }
                        },
                        edge: EdgeKind::AnyEdge,
                        iff: None,
                        value_of: None,
                    }]
                }
            }
            EventControl::HierIdentifier(expr) => {
                if let ExprKind::Ident(h) = &expr.kind {
                    // LRM §14.3: the BARE `@cb` form parses as a
                    // HierIdentifier (the parenthesized `@(cb)` becomes a
                    // one-term EventExpr, which already resolves clocking
                    // blocks). Without the same substitution here, `@cb` built
                    // a sensitivity on a nonexistent signal named `cb`, found
                    // no signal id, and fell into the delta-yield — returning
                    // at t=0 instead of waiting for the block's clock edge.
                    // Every `@cb;` sampling loop then spun without advancing.
                    let scoped = Self::clocking_scoped_segs(h);
                    let segs = Self::clocking_segs(h, &scoped);
                    if let Some(s) = self
                        .resolve_clocking_key(&segs)
                        .and_then(|k| self.clocking_event_sens(&k, None))
                    {
                        return vec![s];
                    }
                    vec![Sensitivity {
                        signal_name: self.resolve_hier_name(h).into_owned(),
                        edge: EdgeKind::AnyEdge,
                        iff: None,
                        value_of: None,
                    }]
                } else {
                    Vec::new()
                }
            }
            _ => Vec::new(),
        }
    }

    /// Create an EventWaiter with pre-resolved sensitivity IDs for O(1) edge checking.
    /// Render a signal's current value compactly for hang diagnostics.
    pub(super) fn hang_sig_value(&self, id: usize) -> String {
        let w = self.signal_widths.get(id).copied().unwrap_or(1);
        if w == 1 {
            ['0', '1', 'x', 'z'][self.signal_table[id].get_bit_code(0) as usize % 4].to_string()
        } else if self.signal_table[id].has_unknown() {
            format!("{}'(has x/z)", w)
        } else {
            format!("{}'h{:x}", w, self.signal_table[id].to_u64().unwrap_or(0))
        }
    }

    /// Walk a signal's driver cone backwards and append one line per hop:
    /// which block/assign drives it, and what THAT reads (with current
    /// values). Turns "resp_vld never moved" into "resp_vld <= flop clocked
    /// by gclk (now 0) <- gclk = clk & gclk_en with gclk_en=0". Depth-capped
    /// and cycle-safe; a signal with NO driver is called out explicitly —
    /// that is the signature of a dropped instance output.
    pub(super) fn describe_driver_chain(
        &self,
        sig_id: usize,
        indent: usize,
        depth: usize,
        visited: &mut std::collections::HashSet<usize>,
    ) {
        if depth == 0 || !visited.insert(sig_id) {
            return;
        }
        let pad = " ".repeat(indent);
        // Free-running clock generator?
        if let Some(cg) = self.clock_generators.iter().find(|c| c.signal_id == sig_id) {
            eprintln!(
                "[xezim][hang-report]{}'{}' is a free-running clock (half-period {}) — alive",
                pad,
                self.name_for_id(sig_id),
                cg.half_period
            );
            return;
        }
        // Edge blocks (flops) writing it: clock/sensitivity is the lead.
        let mut found = false;
        for (bi, cb) in self.compiled_edge_blocks.iter().enumerate() {
            let Some(cb) = cb else { continue };
            use super::bytecode::Insn;
            let writes = cb.instructions.iter().any(|i| {
                match i {
                    Insn::NbaAssign(id, ..)
                    | Insn::NbaAssignBitDyn(id, ..)
                    | Insn::BlockingAssign(id, ..)
                    | Insn::BlockingAssignBitDyn(id, ..) if *id as usize == sig_id => true,
                    Insn::NbaAssignConst(d) if d.signal_id as usize == sig_id => true,
                    Insn::NbaAssignRange(d) if d.signal_id as usize == sig_id => true,
                    Insn::NbaAssignRangeDyn(d) if d.signal_id as usize == sig_id => true,
                    Insn::BlockingAssignRange(d) if d.signal_id as usize == sig_id => true,
                    Insn::BlockingAssignRangeDyn(d) if d.signal_id as usize == sig_id => true,
                    Insn::NbaAssignArrayRead(d) if d.dst_sig as usize == sig_id => true,
                    Insn::NbaAssignDelayedReg(d) if d.signal_id as usize == sig_id => true,
                    _ => false,
                }
            });
            if !writes {
                continue;
            }
            found = true;
            let ident = self
                .edge_block_stall_identity(bi, 0)
                .unwrap_or_else(|| "                 edge-sensitive block".to_string());
            eprintln!(
                "[xezim][hang-report]{}'{}' (now {}) written by:",
                pad,
                self.name_for_id(sig_id),
                self.hang_sig_value(sig_id)
            );
            eprintln!("[xezim][hang-report]{}{}", pad, ident.trim_start());
            if let Some(block) = self.edge_blocks.get(bi) {
                for sid in block.resolved_sensitivities.iter().take(4) {
                    let edge = sid.edge.print_str();
                    eprintln!(
                        "[xezim][hang-report]{}  sensitive to {}{} (now {})",
                        pad,
                        edge,
                        self.name_for_id(sid.signal_id),
                        self.hang_sig_value(sid.signal_id)
                    );
                    self.describe_driver_chain(sid.signal_id, indent + 4, depth - 1, visited);
                }
            }
            break;
        }
        if found {
            return;
        }
        // Combinational entry writing it: reads are the fan-in.
        for e in &self.comb_entries {
            if !e.cold.write_signal_ids.contains(&(sig_id as u32)) {
                continue;
            }
            found = true;
            let reads: Vec<String> = e
                .cold
                .read_signal_ids
                .iter()
                .take(6)
                .map(|&r| format!("{}={}", self.name_for_id(r as usize), self.hang_sig_value(r as usize)))
                .collect();
            eprintln!(
                "[xezim][hang-report]{}'{}' (now {}) driven combinationally from: {}{}",
                pad,
                self.name_for_id(sig_id),
                self.hang_sig_value(sig_id),
                reads.join(", "),
                if e.cold.read_signal_ids.len() > 6 {
                    ", ..."
                } else {
                    ""
                }
            );
            for &r in e.cold.read_signal_ids.iter().take(4) {
                self.describe_driver_chain(r as usize, indent + 4, depth - 1, visited);
            }
            break;
        }
        if !found {
            // Only clock generators, edge blocks and comb entries were
            // searched — the three CONTINUOUS driver kinds. A variable written
            // from an `initial` block or a non-edge `always` (every testbench
            // reset `reg`) has none of those and lands here while being
            // perfectly healthy, and `module.initial_blocks` is consumed at
            // scheduling so there is nothing left to point at. Say what was
            // checked rather than asserting a dropped instance: naming that as
            // the cause sent readers hunting for a missing cell over a stable
            // `rst_b` that an initial block had correctly driven.
            eprintln!(
                "[xezim][hang-report]{}'{}' (now {}) has no continuous driver \
                 (no clock generator, edge block or continuous assign writes it) \
                 — normal for a variable driven from an initial/always block; \
                 on a NET this is the signature of a dropped/unresolved instance",
                pad,
                self.name_for_id(sig_id),
                self.hang_sig_value(sig_id)
            );
        }
    }

    /// True when `sig_id`'s driver cone reaches a live driver — a free-running
    /// clock generator, or an edge block / continuous assign whose own fan-in
    /// (transitively) reaches one — or bottoms out in a VARIABLE with no
    /// continuous driver (a testbench `reg` driven once by an `initial` block,
    /// e.g. a stable reset or constant). A signal whose cone bottoms out in a
    /// NET with no driver — an undriven wire, an unresolved/black-boxed cell,
    /// an ungenerated behavioural PLL VCO output — is the signature of a DEAD
    /// clock and returns false.
    ///
    /// The distinction matters for the dead-clock watchdog: a control signal
    /// held stable during a long reset/power-up sequence is driven by a flop
    /// clocked by a live clock (live), and a held reset is a `reg` written by
    /// an `initial` block (live) — neither has moved its value yet, but neither
    /// is dead. Only a NET with no driver is unambiguously dead. Cycle-safe via
    /// `visited`.
    pub(super) fn has_live_driver(
        &self,
        sig_id: usize,
        visited: &mut std::collections::HashSet<usize>,
    ) -> bool {
        if !visited.insert(sig_id) {
            return false;
        }
        // A free-running clock generator always toggles — live.
        if self.clock_generators.iter().any(|c| c.signal_id == sig_id) {
            return true;
        }
        // Any one live driver makes it live; the first one found does not
        // decide alone.
        let mut driven = false;
        // An edge block (flop) writing it is live iff any of ITS sensitivities
        // (clock/reset) is live — the flop fires when that clock toggles.
        for (bi, cb) in self.compiled_edge_blocks.iter().enumerate() {
            let Some(cb) = cb else { continue };
            use super::bytecode::Insn;
            let writes = cb.instructions.iter().any(|i| {
                match i {
                    Insn::NbaAssign(id, ..)
                    | Insn::NbaAssignBitDyn(id, ..)
                    | Insn::BlockingAssign(id, ..)
                    | Insn::BlockingAssignBitDyn(id, ..) if *id as usize == sig_id => true,
                    Insn::NbaAssignConst(d) if d.signal_id as usize == sig_id => true,
                    Insn::NbaAssignRange(d) if d.signal_id as usize == sig_id => true,
                    Insn::NbaAssignRangeDyn(d) if d.signal_id as usize == sig_id => true,
                    Insn::BlockingAssignRange(d) if d.signal_id as usize == sig_id => true,
                    Insn::BlockingAssignRangeDyn(d) if d.signal_id as usize == sig_id => true,
                    Insn::NbaAssignArrayRead(d) if d.dst_sig as usize == sig_id => true,
                    Insn::NbaAssignDelayedReg(d) if d.signal_id as usize == sig_id => true,
                    _ => false,
                }
            });
            if !writes {
                continue;
            }
            driven = true;
            let live = self.edge_blocks.get(bi).is_some_and(|block| {
                block
                    .resolved_sensitivities
                    .iter()
                    .any(|sid| self.has_live_driver(sid.signal_id, visited))
            });
            if live {
                return true;
            }
        }
        // A continuous assign / combinational entry writing it is live iff any
        // of its read fan-in is live — it recomputes when an input changes.
        for e in &self.comb_entries {
            if !e.cold.write_signal_ids.contains(&(sig_id as u32)) {
                continue;
            }
            driven = true;
            if e.cold
                .read_signal_ids
                .iter()
                .any(|&r| self.has_live_driver(r as usize, visited))
            {
                return true;
            }
        }
        // Every driver found is dead.
        if driven {
            return false;
        }
        // No continuous driver (no clock generator, edge block, or continuous
        // assign writes it). A NET with no driver is the dead-clock signature —
        // an undriven wire / unresolved cell / ungenerated PLL VCO output. A
        // VARIABLE with no continuous driver is normal: a `reg` driven once by
        // an `initial` block (a stable reset or constant) — treat it as live so
        // a held reset does not trip the watchdog.
        let name = self.name_for_id(sig_id);
        !(self.module.nets.contains(name) || self.module.implicit_nets.contains(name))
    }

    /// Hang diagnosis: print the longest-parked event waiters — who is
    /// stuck, on which signals, since when, and whether those signals have
    /// EVER changed since the waiter parked (`arm_bits` comparison). A
    /// dead-clock/reset hang shows up as old waiters whose awaited signals
    /// are all "unchanged since parked". Printed automatically when the run
    /// ends by --max-time without $finish, and (abbreviated) with
    /// XEZIM_PROGRESS ticks.
    pub(super) fn report_parked_waiters(&mut self, max_n: usize) {
        if self.event_waiters.is_empty()
            && self.condition_waiters.is_empty()
            && self.nba_region_waiters.is_empty()
        {
            return;
        }
        let mut order: Vec<&EventWaiter> = self.event_waiters.iter().collect();
        order.sort_by_key(|w| w.parked_time);
        eprintln!(
            "[xezim][hang-report] {} event waiter(s), {} condition waiter(s) parked at sim time {}; oldest first:",
            self.event_waiters.len(),
            self.condition_waiters.len(),
            self.time
        );
        for &w in order.iter().take(max_n) {
            let age = self.time.saturating_sub(w.parked_time);
            let mut sens_desc: Vec<String> = Vec::new();
            for (k, sid) in w.resolved_sensitivities.iter().enumerate() {
                let edge = sid.edge.print_str();
                let cur = self.term_raw_bits(sid.signal_id);
                let armed = w.arm_bits.get(k).copied().unwrap_or((0, 0));
                let moved = if cur == armed {
                    "UNCHANGED since parked"
                } else {
                    "has changed"
                };
                // LSB code: 0, 1, x (v=0), z (v=1) as `get_bit_code` spells it.
                let code = ((cur.1 & 1) << 1) | (cur.0 & 1);
                sens_desc.push(format!(
                    "{}{} (now {}, {})",
                    edge,
                    self.name_for_id(sid.signal_id),
                    ['0', '1', 'x', 'z'][code as usize % 4],
                    moved
                ));
            }
            // A compiled process FSM parks with an empty continuation; name
            // the body it belongs to instead.
            let loc = w
                .continuation
                .first()
                .and_then(|st| self.span_file_line_in(st.span, None))
                .or_else(|| {
                    let (span, _) = self.process_origin.get(&w.pid)?;
                    let at = self.span_file_line_in(*span, None)?;
                    Some(format!("a wait inside the process at {}", at))
                })
                .unwrap_or_else(|| "<unknown location>".to_string());
            let origin = self
                .process_origin
                .get(&w.pid)
                .map(|(_, kind)| *kind)
                .unwrap_or("process");
            eprintln!(
                "[xezim][hang-report]   pid {} ({}) waiting {} tick(s) (since t={}) on @({}){} — resumes at {}",
                w.pid,
                origin,
                age,
                w.parked_time,
                sens_desc.join(" or "),
                if w.remaining_events > 1 {
                    format!(" ({} qualifying events remaining)", w.remaining_events)
                } else {
                    String::new()
                },
                loc
            );
            // For signals that never moved, walk the driver cone to the root.
            let dead: Vec<usize> = w
                .resolved_sensitivities
                .iter()
                .zip(w.arm_bits.iter())
                .filter(|&(ref sid, &armed)| {
                    !is_packed_id(sid.signal_id) && self.term_raw_bits(sid.signal_id) == armed
                })
                .map(|(sid, _)| sid.signal_id)
                .collect();
            let mut visited = std::collections::HashSet::new();
            for d in dead {
                self.describe_driver_chain(d, 5, 4, &mut visited);
            }
        }
        for (pid, cont) in self.condition_waiters.iter().take(max_n) {
            let loc = cont
                .first()
                .and_then(|st| self.span_file_line_in(st.span, None))
                .unwrap_or_else(|| "<unknown location>".to_string());
            eprintln!(
                "[xezim][hang-report]   pid {} blocked in wait(condition) — resumes at {}",
                pid, loc
            );
        }
        // §15.5: a process parked on `@(procedural_var)` for a procedural
        // NBA-region variable (e.g. `uvm_wait_for_nba_region`'s `nba <= next_nba;
        // @(nba)`) lingers in `nba_region_waiters` until the Reactive region's
        // NBA commit — flush that lane before declaring a hang so a spin parked
        // there is not reported as an unexplained block.
        for (pid, cont) in self.nba_region_waiters.iter().take(max_n) {
            let loc = cont
                .first()
                .and_then(|st| self.span_file_line_in(st.span, None))
                .unwrap_or_else(|| "<unknown location>".to_string());
            eprintln!(
                "[xezim][hang-report]   pid {} parked on @(procedural-var) for the NBA region — resumes at {}",
                pid, loc
            );
        }
    }

    pub(super) fn make_event_waiter(
        &mut self,
        pid: usize,
        sens: Vec<Sensitivity>,
        continuation: ProcCont,
    ) -> EventWaiter {
        self.make_event_waiter_kind(pid, sens, continuation, false)
    }

    pub(super) fn make_event_waiter_kind(
        &mut self,
        pid: usize,
        sens: Vec<Sensitivity>,
        continuation: ProcCont,
        is_clocking: bool,
    ) -> EventWaiter {
        let resolved = self.resolve_sens_ids(&sens);
        self.make_event_waiter_resolved(pid, resolved, continuation, is_clocking)
    }

    pub(super) fn resolve_sens_ids(&self, sens: &[Sensitivity]) -> Vec<SensitivityId> {
        sens.iter()
            .filter_map(|s| {
                let name = s.signal_name.as_str();
                if let Some(&id) = self.signal_name_to_id.get(name) {
                    return Some(SensitivityId {
                        signal_id: id,
                        edge: s.edge,
                        iff: s.iff.clone(),
                        value_of: s.value_of.clone(),
                        wake_rank: self.wake_rank_of(name, id),
                        cell: false,
                        alias_t0: self.alias_t0_kind(name, id),
                    });
                }
                self.resolve_sens_cell(s)
            })
            .collect()
    }

    /// A waiter term naming no stored signal that is still an array cell
    /// (§9.4.2): an element of an array stored without per-element names
    /// (a large memory, `@(mem[5])`), or an array a select expression reads
    /// through a runtime index (`@(mem[i])`) — the latter a `cell`
    /// placeholder that `resolve_cell_terms` replaces when the waiter arms.
    #[cold]
    #[inline(never)]
    pub(super) fn resolve_sens_cell(&self, s: &Sensitivity) -> Option<SensitivityId> {
        let name = s.signal_name.as_str();
        let (id, cell) = match resolve_array_elem_id(name, &self.array_first_id)
            .or_else(|| resolve_nd_array_elem_id(name, &self.array_nd_first_id))
        {
            Some(id) => (id, false),
            None if s.value_of.is_some() && self.unpacked_dims_of(name) > 0 => (
                self.array_first_id
                    .get(name)
                    .map_or(0, |&(first, _, _)| first),
                true,
            ),
            None => return None,
        };
        Some(SensitivityId {
            signal_id: id,
            edge: s.edge,
            iff: s.iff.clone(),
            value_of: s.value_of.clone(),
            wake_rank: 0,
            cell,
            alias_t0: 0,
        })
    }

    /// Does waiter term `s` resolve to something a waiter can watch?
    pub(super) fn sens_term_resolves(&self, s: &Sensitivity) -> bool {
        self.signal_name_to_id.contains_key(s.signal_name.as_str())
            || self.resolve_sens_cell(s).is_some()
    }

    /// Scheduling depth of a waiter term: a port name collapsed onto its
    /// actual keeps its own depth (`name_wake_rank`), anything else takes
    /// its signal's.
    #[inline]
    pub(super) fn wake_rank_of(&self, name: &str, id: usize) -> u8 {
        if !self.name_wake_rank.is_empty() {
            if let Some(&r) = self.name_wake_rank.get(name) {
                return r;
            }
        }
        if self.sig_wake_rank.is_empty() {
            return 0;
        }
        self.sig_wake_rank.get(&id).copied().unwrap_or(0)
    }

    pub(super) fn make_event_waiter_resolved(
        &mut self,
        pid: usize,
        mut resolved: Vec<SensitivityId>,
        continuation: ProcCont,
        is_clocking: bool,
    ) -> EventWaiter {
        // §9.4.2 expression terms (`@(mem[i])`, `@(posedge v[3])`): remember
        // the scope they resolve in, and watch each unpacked-array cell they
        // select as its index stands now.
        let value_ctx = if resolved.iter().any(|s| s.value_of.is_some()) {
            if self.local_stack.last().is_some_and(|m| !m.is_empty())
                || self.this_stack.last().copied().flatten().is_some()
            {
                self.freeze_value_terms(&mut resolved);
            }
            let cells = resolved.iter().any(|s| {
                s.cell
                    || s.value_of
                        .as_ref()
                        .is_some_and(|e| self.expr_selects_array_cell(e))
            });
            if cells {
                self.resolve_cell_terms(&mut resolved);
            }
            Some(Box::new(WaiterValueCtx {
                scope: self.name_resolve_hint.borrow().clone(),
                cells,
            }))
        } else {
            None
        };
        // §9.4.2 value guard: capture each non-trivial term's value at arm,
        // leaving `guard_prev` empty on the common expression-free waiter.
        let guard_prev = if value_ctx.is_some() {
            let mut last: Option<(crate::ast::Span, Value)> = None;
            let mut earlier = HashMap::default();
            let cells = value_ctx.as_ref().is_some_and(|c| c.cells);
            resolved
                .iter()
                .map(|sid| {
                    let e = sid.value_of.as_deref()?;
                    // Dynamically resolved cells are appended after the fixed
                    // terms, so their expression group can recur at the end.
                    if cells
                        && let Some((span, value)) = &last
                        && *span != e.span
                    {
                        earlier.insert((span.start, span.end), value.clone());
                        if let Some(value) = earlier.remove(&(e.span.start, e.span.end)) {
                            last = Some((e.span, value));
                        }
                    }
                    Some(self.event_value_snapshot(e, &mut last))
                })
                .collect()
        } else {
            Vec::new()
        };
        // `sens` (Vec<Sensitivity>) is consumed for resolution and dropped;
        // EventWaiter only carries the resolved IDs from here on.
        //
        // Capture each sensitivity signal's current value at registration
        // once and reuse it for `arm_bits` (see the `captured_prev` field
        // doc for the NBA reasoning).
        let captured_prev: Vec<(u64, u64)> = resolved
            .iter()
            .map(|s| self.term_raw_bits(s.signal_id))
            .collect();
        let arm_bits = captured_prev.clone();
        let has_wide = resolved.iter().any(|s| {
            !is_packed_id(s.signal_id)
                && self.signal_widths.get(s.signal_id).copied().unwrap_or(0) > 64
        });
        let captured_prev_wide: Vec<Option<Value>> = if has_wide {
            resolved
                .iter()
                .map(|s| self.term_wide_value(s.signal_id))
                .collect()
        } else {
            Vec::new()
        };
        EventWaiter {
            pid,
            parked_time: self.time,
            resolved_sensitivities: resolved,
            arm_bits,
            continuation,
            captured_prev,
            captured_prev_wide,
            guard_prev,
            remaining_events: 1,
            is_clocking,
            value_ctx,
        }
    }

    /// §9.4.2: operand terms of the same expression share one snapshot.
    pub(super) fn event_value_snapshot(
        &mut self,
        e: &Expression,
        last: &mut Option<(crate::ast::Span, Value)>,
    ) -> Value {
        if let Some((span, value)) = last
            && *span == e.span
        {
            return value.clone();
        }
        let value = self.eval_expr(e);
        *last = Some((e.span, value.clone()));
        value
    }

    /// §9.4.2: the drain evaluates a waiter's expression terms outside the
    /// waiting process, where its subroutine frame (a task formal, an
    /// automatic loop variable: `@(mem[k])`) is not visible — or another
    /// process's frame is. Such a name cannot change while its process
    /// waits, so replace it by its value now.
    pub(super) fn freeze_value_terms(&mut self, terms: &mut [SensitivityId]) {
        let mut frozen: Vec<(crate::ast::Span, Option<Rc<Expression>>)> = Vec::new();
        for t in terms.iter_mut() {
            let Some(span) = t.value_of.as_ref().map(|e| e.span) else {
                continue;
            };
            let f = match frozen.iter().find(|(sp, _)| *sp == span) {
                Some((_, f)) => f.clone(),
                None => {
                    let e = t.value_of.as_ref().unwrap();
                    let in_index = self.select_index_needs_method(e);
                    let f = if in_index || self.expr_reads_frame_local(e) {
                        let mut c = (**e).clone();
                        if in_index {
                            self.freeze_method_indices(&mut c);
                        }
                        self.freeze_frame_locals(&mut c);
                        Some(Rc::new(c))
                    } else {
                        None
                    };
                    frozen.push((span, f.clone()));
                    f
                }
            };
            if let Some(f) = f {
                t.value_of = Some(f);
            }
        }
    }

    pub(super) fn expr_reads_frame_local(&self, e: &Expression) -> bool {
        match &e.kind {
            ExprKind::Ident(h) => self.frame_bound_bare_name(h).is_some(),
            // §9.4.2: an argument of a call (`$signed(sa[k].a)`) reads the
            // local like an operand does.
            ExprKind::Call(bx_call6) => {let args = &bx_call6.args;
                args.iter().any(|a| self.expr_reads_frame_local(a))
             },
            ExprKind::SystemCall(bx_system_call9) => {let args = &bx_system_call9.args;
                args.iter().any(|a| self.expr_reads_frame_local(a))
             }
            // §9.4.2: a member of a selected element (`sa[k].a`) reads the
            // index `k` like the select does.
            ExprKind::Paren(x) => { self.expr_reads_frame_local(x) },
            ExprKind::Unary { operand: x, .. } => { self.expr_reads_frame_local(x) },
            ExprKind::MemberAccess(bx_member_access18) => { let x = &bx_member_access18.expr; self.expr_reads_frame_local(x) },
            ExprKind::Index { expr, index } => {
                self.expr_reads_frame_local(expr) || self.expr_reads_frame_local(index)
            }
            ExprKind::RangeSelect(bx_range_select12) => {let (expr, left, right) = (&bx_range_select12.expr, &bx_range_select12.left, &bx_range_select12.right);
                self.expr_reads_frame_local(expr)
                    || self.expr_reads_frame_local(left)
                    || self.expr_reads_frame_local(right)
            }
            ExprKind::Binary { left, right, .. } => {
                self.expr_reads_frame_local(left) || self.expr_reads_frame_local(right)
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                self.expr_reads_frame_local(condition)
                    || self.expr_reads_frame_local(then_expr)
                    || self.expr_reads_frame_local(else_expr)
            }
            ExprKind::Concatenation(parts) => parts.iter().any(|p| self.expr_reads_frame_local(p)),
            ExprKind::Replication(rep) => rep.exprs.iter().any(|p| self.expr_reads_frame_local(p)),
            _ => false,
        }
    }

    /// Replace `e` by a literal of its current value.
    fn freeze_to_literal(&mut self, e: &mut Expression) {
        let v = self.eval_expr(e);
        let lit = if v.is_real {
            NumberLiteral::Real(v.to_f64())
        } else {
            NumberLiteral::Integer {
                size: Some(v.width.max(1)),
                signed: v.is_signed,
                base: NumberBase::Binary,
                value: v.to_bin(),
                cached_val: crate::ast::cache::LiteralCache::new(None),
            }
        };
        *e = Expression::new(ExprKind::Number(Box::new(lit)), e.span);
    }

    /// In a class method, does a select in `e` have an index that only the
    /// waiting process can evaluate (`v[idx]`, `v[cfg.idx]`)?
    fn select_index_needs_method(&self, e: &Expression) -> bool {
        self.this_stack.last().copied().flatten().is_some()
            && match &e.kind {
                ExprKind::Paren(x) | ExprKind::Unary { operand: x, .. } => {
                    self.select_index_needs_method(x)
                }
                ExprKind::Index { expr, index } => {
                    !self.reads_design_only(index) || self.select_index_needs_method(expr)
                }
                ExprKind::RangeSelect(r) => {
                    !self.reads_design_only(&r.left)
                        || !self.reads_design_only(&r.right)
                        || self.select_index_needs_method(&r.expr)
                }
                ExprKind::Binary { left, right, .. } => {
                    self.select_index_needs_method(left) || self.select_index_needs_method(right)
                }
                _ => false,
            }
    }

    /// Is an index expression made of literals and design signals alone?
    fn reads_design_only(&self, e: &Expression) -> bool {
        match &e.kind {
            ExprKind::Number(_) => true,
            ExprKind::Ident(h) => {
                let head = h.path[0].name.name.as_str();
                self.local_stack.last().is_none_or(|l| !l.contains_key(head))
                    && !self.this_prop_names_receiver(head)
                    && self
                        .signal_name_to_id
                        .contains_key(self.resolve_hier_name(h).as_ref())
            }
            ExprKind::Paren(x) | ExprKind::Unary { operand: x, .. } => self.reads_design_only(x),
            ExprKind::Binary { left, right, .. } => {
                self.reads_design_only(left) && self.reads_design_only(right)
            }
            _ => false,
        }
    }

    /// §9.4.2: as `freeze_frame_locals` does for a local, replace an index
    /// that reads the object (`vif.v[idx]`) by its value now: the drain has
    /// no `this`.
    fn freeze_method_indices(&mut self, e: &mut Expression) {
        match &mut e.kind {
            ExprKind::Paren(x) | ExprKind::Unary { operand: x, .. } => {
                self.freeze_method_indices(x)
            }
            ExprKind::Index { expr, index } => {
                self.freeze_method_index(index);
                self.freeze_method_indices(expr);
            }
            ExprKind::RangeSelect(r) => {
                self.freeze_method_index(&mut r.left);
                self.freeze_method_index(&mut r.right);
                self.freeze_method_indices(&mut r.expr);
            }
            ExprKind::Binary { left, right, .. } => {
                self.freeze_method_indices(left);
                self.freeze_method_indices(right);
            }
            _ => {}
        }
    }

    fn freeze_method_index(&mut self, index: &mut Expression) {
        if !self.reads_design_only(index) {
            self.freeze_to_literal(index);
        }
    }

    pub(super) fn freeze_frame_locals(&mut self, e: &mut Expression) {
        if let ExprKind::Ident(h) = &e.kind {
            if self.frame_bound_bare_name(h).is_some() {
                self.freeze_to_literal(e);
            }
            return;
        }
        match &mut e.kind {
            ExprKind::Call(bx_call7) => {let args = &mut bx_call7.args;
                for a in args {
                    self.freeze_frame_locals(a);
                }
             },
            ExprKind::SystemCall(bx_system_call10) => {let args = &mut bx_system_call10.args;
                for a in args {
                    self.freeze_frame_locals(a);
                }
             }
            ExprKind::Paren(x) => { self.freeze_frame_locals(x) },
            ExprKind::Unary { operand: x, .. } => { self.freeze_frame_locals(x) },
            ExprKind::MemberAccess(bx_member_access19) => { let x = &mut bx_member_access19.expr; self.freeze_frame_locals(x) },
            ExprKind::Index { expr, index } => {
                self.freeze_frame_locals(expr);
                self.freeze_frame_locals(index);
            }
            ExprKind::RangeSelect(bx_range_select13) => {let (expr, left, right) = (&mut bx_range_select13.expr, &mut bx_range_select13.left, &mut bx_range_select13.right);
                self.freeze_frame_locals(expr);
                self.freeze_frame_locals(left);
                self.freeze_frame_locals(right);
            }
            ExprKind::Binary { left, right, .. } => {
                self.freeze_frame_locals(left);
                self.freeze_frame_locals(right);
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                self.freeze_frame_locals(condition);
                self.freeze_frame_locals(then_expr);
                self.freeze_frame_locals(else_expr);
            }
            ExprKind::Concatenation(parts) => {
                for p in parts {
                    self.freeze_frame_locals(p);
                }
            }
            ExprKind::Replication(rep) => {
                for p in &mut rep.exprs {
                    self.freeze_frame_locals(p);
                }
            }
            _ => {}
        }
    }

    /// Current raw (v, x) of a waiter term's signal: a `signal_table` slot,
    /// or a packed-arena cell (a large memory's element, see `PackedMem`).
    #[inline]
    pub(super) fn term_raw_bits(&self, id: usize) -> (u64, u64) {
        if is_packed_id(id) {
            if self.packed.is_wide(id) {
                self.packed.read(id).raw_bits()
            } else {
                let (v, x, _) = self.packed.raw(id);
                (v, x)
            }
        } else {
            self.signal_table[id].raw_bits()
        }
    }

    /// The full value of a waiter term wider than 64 bits.
    #[inline]
    pub(super) fn term_wide_value(&self, id: usize) -> Option<Value> {
        if is_packed_id(id) {
            self.packed.is_wide(id).then(|| self.packed.read(id))
        } else if self.signal_widths[id] > 64 {
            Some(self.signal_table[id].clone())
        } else {
            None
        }
    }

    /// Did waiter term `sid` see an edge since `(pv, px)` / `pw`? A term
    /// with an expression (`value_of`) only asks whether its operand moved
    /// at all: the edge itself is judged on the expression's value.
    #[inline]
    pub(super) fn term_fires(
        &self,
        sid: &SensitivityId,
        pv: u64,
        px: u64,
        pw: Option<&Value>,
    ) -> bool {
        let edge = if sid.value_of.is_some() {
            EdgeKind::AnyEdge
        } else {
            sid.edge
        };
        if is_packed_id(sid.signal_id) {
            if self.packed.is_wide(sid.signal_id) {
                let cur = self.packed.read(sid.signal_id);
                if matches!(edge, EdgeKind::AnyEdge)
                    && let Some(prev) = pw
                {
                    return cur != *prev;
                }
                let (cv, cx) = cur.raw_bits();
                return lsb_edge_fires(edge, pv, px, cv, cx);
            }
            let (cv, cx) = self.term_raw_bits(sid.signal_id);
            return lsb_edge_fires(edge, pv, px, cv, cx);
        }
        self.edge_fires_prev(sid.signal_id, edge, pv, px, pw)
    }

    /// Number of unpacked dimensions of the array named `bn` (0 when it is
    /// not a fixed-size unpacked array: a vector, a collection, unknown).
    pub(super) fn unpacked_dims_of(&self, bn: &str) -> usize {
        if self.has_queue_var(bn)
            || self.has_dynamic_array(bn)
            || self.has_assoc_entry(bn)
        {
            return 0;
        }
        if let Some((dims, _)) = self.array_nd_opt(bn) {
            return dims.len();
        }
        if self.has_array_2d(bn) {
            return 2;
        }
        if self.has_array_entry(bn) || self.array_first_id.contains_key(bn) {
            return 1;
        }
        0
    }

    /// `base[i0][i1]...` as (base, indices root-first), when `e` is a chain
    /// of index selects on a plain identifier.
    pub(super) fn index_chain(
        e: &Expression,
    ) -> Option<(&HierarchicalIdentifier, Vec<&Expression>)> {
        let mut idx: Vec<&Expression> = Vec::new();
        let mut cur = e;
        let h = loop {
            match &cur.kind {
                ExprKind::Index { expr, index } => {
                    idx.push(index);
                    cur = expr;
                }
                ExprKind::Ident(h) => break h,
                _ => return None,
            }
        };
        idx.reverse();
        Some((h, idx))
    }

    /// Does `e` select an element of an unpacked array (at any depth)?
    pub(super) fn expr_selects_array_cell(&self, e: &Expression) -> bool {
        match &e.kind {
            ExprKind::Index { expr, index } => {
                if let Some((h, idx)) = Self::index_chain(e) {
                    let d = self.unpacked_dims_of(&self.resolve_hier_name(h));
                    if d > 0 && idx.len() >= d {
                        return true;
                    }
                }
                self.expr_selects_array_cell(expr) || self.expr_selects_array_cell(index)
            }
            ExprKind::RangeSelect(bx_range_select14) => {let (expr, left, right) = (&bx_range_select14.expr, &bx_range_select14.left, &bx_range_select14.right);
                self.expr_selects_array_cell(expr)
                    || self.expr_selects_array_cell(left)
                    || self.expr_selects_array_cell(right)
            }
            ExprKind::MemberAccess(bx_member_access20) => {let x = &bx_member_access20.expr;
                self.expr_selects_array_cell(x)
             },
            ExprKind::Paren(x) => {
                self.expr_selects_array_cell(x)
             },
            ExprKind::Unary { operand: x, .. } => {
                self.expr_selects_array_cell(x)
             }
            ExprKind::Binary { left, right, .. } => {
                self.expr_selects_array_cell(left) || self.expr_selects_array_cell(right)
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                self.expr_selects_array_cell(condition)
                    || self.expr_selects_array_cell(then_expr)
                    || self.expr_selects_array_cell(else_expr)
            }
            ExprKind::Concatenation(parts) => parts.iter().any(|p| self.expr_selects_array_cell(p)),
            ExprKind::Replication(rep) => rep.exprs.iter().any(|p| self.expr_selects_array_cell(p)),
            _ => false,
        }
    }

    /// Push the id of every unpacked-array cell `e` selects, each index
    /// evaluated now. An x/z or out-of-range index selects no cell (§7.4.6).
    pub(super) fn collect_selected_cells(&mut self, e: &Expression, out: &mut Vec<usize>) {
        match &e.kind {
            ExprKind::Index { expr, index } => {
                if let Some((h, idx)) = Self::index_chain(e) {
                    let bn = self.resolve_hier_name(h).into_owned();
                    let d = self.unpacked_dims_of(&bn);
                    if d > 0 && idx.len() >= d {
                        let mut name = bn;
                        let mut ok = true;
                        for ix in &idx[..d] {
                            match self.eval_expr(ix).to_index() {
                                Some(v) => {
                                    use std::fmt::Write as _;
                                    let _ = write!(name, "[{}]", v);
                                }
                                None => {
                                    ok = false;
                                    break;
                                }
                            }
                        }
                        if ok {
                            if let Some(id) = self.resolve_signal_id(&name) {
                                if !out.contains(&id) {
                                    out.push(id);
                                }
                            }
                        }
                        for ix in idx {
                            self.collect_selected_cells(ix, out);
                        }
                        return;
                    }
                }
                self.collect_selected_cells(expr, out);
                self.collect_selected_cells(index, out);
            }
            ExprKind::RangeSelect(bx_range_select15) => {let (expr, left, right) = (&bx_range_select15.expr, &bx_range_select15.left, &bx_range_select15.right);
                self.collect_selected_cells(expr, out);
                self.collect_selected_cells(left, out);
                self.collect_selected_cells(right, out);
            }
            ExprKind::NamedArg(bx_named_arg5) if bx_named_arg5.expr.is_some() => {let Some(x) = bx_named_arg5.expr.as_ref() else { unreachable!() };
                self.collect_selected_cells(x, out)
             },
            ExprKind::MemberAccess(bx_member_access21) => {let x = &bx_member_access21.expr;
                self.collect_selected_cells(x, out)
             },
            ExprKind::Paren(x) => {
                self.collect_selected_cells(x, out)
             },
            ExprKind::Unary { operand: x, .. } => {
                self.collect_selected_cells(x, out)
             }
            ExprKind::Binary { left, right, .. } => {
                self.collect_selected_cells(left, out);
                self.collect_selected_cells(right, out);
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                self.collect_selected_cells(condition, out);
                self.collect_selected_cells(then_expr, out);
                self.collect_selected_cells(else_expr, out);
            }
            ExprKind::Call(bx_call8) => {let parts = &bx_call8.args;
                for p in parts {
                    self.collect_selected_cells(p, out);
                }
             },
            ExprKind::SystemCall(bx_system_call11) => {let parts = &bx_system_call11.args;
                for p in parts {
                    self.collect_selected_cells(p, out);
                }
             },
            ExprKind::Concatenation(parts) => {
                for p in parts {
                    self.collect_selected_cells(p, out);
                }
             }
            ExprKind::Replication(rep) => {
                for p in &rep.exprs {
                    self.collect_selected_cells(p, out);
                }
            }
            _ => {}
        }
    }

    /// §9.4.2: replace a waiter's `cell` terms with the unpacked-array cells
    /// its expression terms select NOW. `@(mem[i])` watches `i` and the one
    /// element `mem[i]` names; when `i` moves, the element does too.
    pub(super) fn resolve_cell_terms(&mut self, terms: &mut Vec<SensitivityId>) {
        // One source per distinct event expression (all terms of one
        // expression carry the same one).
        let mut sources: Vec<SensitivityId> = Vec::new();
        for t in terms.iter() {
            let Some(e) = &t.value_of else { continue };
            if sources
                .iter()
                .any(|s| s.value_of.as_ref().is_some_and(|se| se.span == e.span))
            {
                continue;
            }
            if t.cell || self.expr_selects_array_cell(e) {
                sources.push(t.clone());
            }
        }
        terms.retain(|t| !t.cell);
        let mut cells: Vec<usize> = Vec::new();
        for src in sources {
            let Some(e) = src.value_of.clone() else {
                continue;
            };
            cells.clear();
            self.collect_selected_cells(&e, &mut cells);
            for &id in &cells {
                if terms.iter().any(|t| {
                    t.signal_id == id && t.value_of.as_ref().is_some_and(|te| te.span == e.span)
                }) {
                    continue;
                }
                terms.push(SensitivityId {
                    signal_id: id,
                    edge: src.edge,
                    iff: src.iff.clone(),
                    value_of: Some(e.clone()),
                    wake_rank: src.wake_rank,
                    cell: true,
                    alias_t0: src.alias_t0,
                });
            }
        }
    }

    /// True when an event control names a clocking block (`@(cb)`) or the
    /// synthesized default clocking used by `##N` — a clocking event whose
    /// waiter must resume in the Reactive region (see `EventWaiter::is_clocking`).
    pub(super) fn is_clocking_event(&self, event: &EventControl) -> bool {
        // `@(cb)` parses as an EventExpr with an edge-less ident that names a
        // clocking block; mirror the detection in `event_to_sens`.
        match event {
            EventControl::Identifier(id) => {
                id.name == "__xz_default_clocking"
                    || id.name == "__xz_default_clocking0"
                    || self.clocking_meta.contains_key(&id.name)
            }
            // The bare `@cb` form (a HierIdentifier) is a clocking event too,
            // so its waiter must resume in the Reactive region like `@(cb)`.
            EventControl::HierIdentifier(e) => {
                if let ExprKind::Ident(h) = &e.kind {
                    let scoped = Self::clocking_scoped_segs(h);
                    let segs = Self::clocking_segs(h, &scoped);
                    segs == ["__xz_default_clocking"] || self.resolve_clocking_key(&segs).is_some()
                } else {
                    false
                }
            }
            EventControl::EventExpr(exprs) => exprs.iter().any(|ee| {
                // `@(cb)` is an edge-less bare ident naming a clocking block.
                if ee.edge.is_some() {
                    return false;
                }
                // The term exactly as `event_to_sens` sees it: a receiver that
                // is a bound vif resolved to its instance (§25.9), a dotted
                // chain (`@(vif.cb)` in a method) flattened. Unrecognized, a
                // clocking waiter resumed in the Active region, before the
                // block sampled — its `vif.cb.sig` read returned the PREVIOUS
                // edge's sample.
                let rebased = self.vif_rebase_expr(&ee.expr);
                let term = rebased.as_ref().unwrap_or(&ee.expr);
                let flat = Self::member_chain_as_flat_ident_for_sens(term)
                    .or_else(|| self.clocking_indexed_term_as_ident(term));
                let term = flat.as_ref().unwrap_or(term);
                if let ExprKind::Ident(h) = &term.kind {
                    // Interface-scoped `@(iface.cb)` / vif-aliased `@(vif.cb)`
                    // key on the (alias-resolved) dotted path; resolve_hier_name
                    // strips it to `cb`. Try both.
                    let scoped = Self::clocking_scoped_segs(h);
                    let segs = Self::clocking_segs(h, &scoped);
                    if self.resolve_clocking_key(&segs).is_some() {
                        return true;
                    }
                    let sig = self.resolve_hier_name(h);
                    sig == "__xz_default_clocking" || self.clocking_meta.contains_key(&*sig)
                } else {
                    false
                }
            }),
            _ => false,
        }
    }

    /// §14.13: an explicit `@(cb)` (not the `##N` default-clocking form)
    /// whose block's clock edge is due in THIS time slot but not yet
    /// processed by `tick_clocking_blocks` — a process that reached it in
    /// the Active region after the raw edge (`@(posedge clk); @(cb);`) still
    /// sees this slot's clocking event, which the block raises after it
    /// samples. Such a continuation is resumed with the slot's clocking
    /// waiters instead of waiting a whole cycle.
    pub(super) fn clocking_event_due_now(&self, event: &EventControl) -> bool {
        if self.clocking_tick_cache.is_empty() {
            return false;
        }
        let key = match event {
            EventControl::Identifier(id) => {
                if id.name.starts_with("__xz_default_clocking") {
                    return false;
                }
                self.clocking_meta
                    .contains_key(&id.name)
                    .then(|| id.name.clone())
            }
            EventControl::HierIdentifier(e) => match &e.kind {
                ExprKind::Ident(h) => {
                    let scoped = Self::clocking_scoped_segs(h);
                    self.resolve_clocking_key(&Self::clocking_segs(h, &scoped))
                }
                _ => None,
            },
            EventControl::EventExpr(exprs) if exprs.len() == 1 && exprs[0].edge.is_none() => {
                let rebased = self.vif_rebase_expr(&exprs[0].expr);
                let term = rebased.as_ref().unwrap_or(&exprs[0].expr);
                let flat = Self::member_chain_as_flat_ident_for_sens(term)
                    .or_else(|| self.clocking_indexed_term_as_ident(term));
                let term = flat.as_ref().unwrap_or(term);
                match &term.kind {
                    ExprKind::Ident(h) => {
                        let scoped = Self::clocking_scoped_segs(h);
                        self.resolve_clocking_key(&Self::clocking_segs(h, &scoped))
                    }
                    _ => None,
                }
            }
            _ => None,
        };
        let Some(key) = key else {
            return false;
        };
        if key.starts_with("__xz_default_clocking") {
            return false;
        }
        let Some(ent) = self.clocking_tick_cache.iter().find(|t| t.cb == key) else {
            return false;
        };
        let cur = match ent.id {
            Some(id) => self.signal_table[id]
                .to_u64()
                .map(|u| (u & 1) as u8)
                .unwrap_or(2),
            None => return false,
        };
        match ent.edge {
            EdgeKind::Negedge => ent.prev == 1 && cur == 0,
            EdgeKind::Posedge => ent.prev == 0 && cur == 1,
            _ => ent.prev != cur && ent.prev != 2 && cur != 2,
        }
    }

    pub(super) fn collect_condition_read_names(e: &Expression, out: &mut HashSet<String>) {
        match &e.kind {
            ExprKind::Ident(h) => {
                for seg in &h.path {
                    out.insert(seg.name.name.clone());
                    for sel in &seg.selects {
                        Self::collect_condition_read_names(sel, out);
                    }
                }
            }
            ExprKind::MemberAccess(bx_member_access22) => {let (expr, member) = (&bx_member_access22.expr, &bx_member_access22.member);
                out.insert(member.name.clone());
                Self::collect_condition_read_names(expr, out);
            }
            ExprKind::Binary { left, right, .. } => {
                Self::collect_condition_read_names(left, out);
                Self::collect_condition_read_names(right, out);
            }
            ExprKind::Unary { operand, .. } | ExprKind::Paren(operand) => {
                Self::collect_condition_read_names(operand, out);
            }
            ExprKind::Index { expr, index } => {
                Self::collect_condition_read_names(expr, out);
                Self::collect_condition_read_names(index, out);
            }
            ExprKind::RangeSelect(bx_range_select16) => {let (expr, left, right) = (&bx_range_select16.expr, &bx_range_select16.left, &bx_range_select16.right);
                Self::collect_condition_read_names(expr, out);
                Self::collect_condition_read_names(left, out);
                Self::collect_condition_read_names(right, out);
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                Self::collect_condition_read_names(condition, out);
                Self::collect_condition_read_names(then_expr, out);
                Self::collect_condition_read_names(else_expr, out);
            }
            ExprKind::Call(bx_call9) => {let (func, args) = (&bx_call9.func, &bx_call9.args);
                Self::collect_condition_read_names(func, out);
                for a in args {
                    Self::collect_condition_read_names(a, out);
                }
            }
            ExprKind::Concatenation(parts) => {
                for p in parts {
                    Self::collect_condition_read_names(p, out);
                }
            }
            ExprKind::Replication(rep) => {
                for p in &rep.exprs {
                    Self::collect_condition_read_names(p, out);
                }
            }
            ExprKind::SystemCall(bx_system_call12) if bx_system_call12.name == VC_CHANGED_MARKER => {let (_name, args) = (&bx_system_call12.name, &bx_system_call12.args);
                if let Some(a) = args.get(1) {
                    Self::collect_condition_read_names(a, out);
                }
            }
            ExprKind::SystemCall(bx_system_call13) if bx_system_call13.name == VC_EDGE_MARKER => {let (_name, args) = (&bx_system_call13.name, &bx_system_call13.args);
                if let Some(a) = args.get(1) {
                    Self::collect_condition_read_names(a, out);
                }
            }
            _ => {}
        }
    }

    pub(super) fn collect_lvalue_target_names(lhs: &Expression, out: &mut Vec<String>) {
        match &lhs.kind {
            ExprKind::Ident(h) => {
                for seg in &h.path {
                    out.push(seg.name.name.clone());
                }
            }
            ExprKind::MemberAccess(bx_member_access23) => {let (expr, member) = (&bx_member_access23.expr, &bx_member_access23.member);
                out.push(member.name.clone());
                Self::collect_lvalue_target_names(expr, out);
            }
            ExprKind::Index { expr, .. } => {
                Self::collect_lvalue_target_names(expr, out);
             },
            ExprKind::RangeSelect(bx_range_select17) => {let expr = &bx_range_select17.expr;
                Self::collect_lvalue_target_names(expr, out);
             }
            ExprKind::Concatenation(parts) => {
                for p in parts {
                    Self::collect_lvalue_target_names(p, out);
                }
            }
            _ => {}
        }
    }

    pub(super) fn park_condition_waiter(&mut self, pid: usize, cont: ProcCont, cond: &Expression) {
        let mut reads = HashSet::default();
        Self::collect_condition_read_names(cond, &mut reads);
        // A gate that rests on `cond_polled_operand` counts only when asked for.
        let usable = |sim: &Self| sim.cond_gate_mode != 0 || !sim.cond_polled_operand.get();
        self.cond_polled_operand.set(false);
        let gate = self.cond_gate_for(cond, &reads).filter(|_| usable(self));
        let signal_gate = if gate.is_some() {
            None
        } else {
            self.cond_polled_operand.set(false);
            self.cond_signal_gate(cond).filter(|_| usable(self))
        };
        if let Some(bits) = gate {
            self.cond_waiter_gate.insert(pid, Some(bits));
            self.note_polled_waiter(pid);
        } else if let Some((sig_ids, extra_bits)) = signal_gate {
            let can_hook = !self.settling
                && (sig_ids.iter().all(|&id| self.waiter_signal_hooked(id))
                    || self.may_hook_waiter_signal());
            if can_hook {
                for &id in &sig_ids {
                    if !self.waiter_signal_hooked(id) {
                        self.hook_waiter_signal(id);
                    }
                }
                let nsig = self.signal_table.len();
                self.event_waiters.cond_index(&sig_ids, nsig);
                self.cond_waiter_sig_gate
                    .insert(pid, sig_ids.into_boxed_slice());
                self.cond_waiter_gate.insert(pid, extra_bits);
                self.note_polled_waiter(pid);
            } else {
                self.cond_waiter_gate.insert(pid, None);
            }
        } else {
            self.cond_waiter_gate.insert(pid, None);
        }
        self.cond_waiter_reads.insert(pid, reads);
        self.cond_read_union_dirty = true;
        self.cond_waiter_conditions.insert(pid, cond.clone());
        self.condition_waiters.push((pid, cont));
    }

    /// The gate just built for waiter `pid` holds: if it rests on an operand
    /// that used to leave a wait ungated, the waiter keeps its old place in
    /// the time step (`cond_waiter_polled`).
    fn note_polled_waiter(&mut self, pid: usize) {
        if self.cond_polled_operand.get() {
            self.cond_waiter_polled.insert(pid, false);
        }
    }

    /// Resolve a `wait(expr)` condition that `cond_gate_for` declined into a
    /// sorted, deduplicated list of `signal_table` `signal_id`s (plus any
    /// handle/property `name_key`s for virtual-interface receivers or hybrid
    /// class-property operands). Returns `None` if any operand cannot be
    /// safely resolved or has side effects, leaving the waiter ungated.
    pub(super) fn cond_signal_gate(
        &mut self,
        cond: &Expression,
    ) -> Option<(Vec<usize>, Option<Box<[NameKey]>>)> {
        if !Self::cond_triggered_monotone(cond) {
            return None;
        }
        let handle = self
            .this_stack
            .last()
            .copied()
            .flatten()
            .filter(|&h| h != 0);
        let cls_ctx = match handle {
            Some(h) => self
                .heap
                .get(h)
                .and_then(|o| o.as_ref())
                .map(|i| (h, i.class_name.to_string())),
            None => self
                .class_context_stack
                .last()
                .cloned()
                .flatten()
                .map(|c| (0usize, c)),
        };
        let mut sig_ids = Vec::new();
        let mut extra_names = HashSet::default();
        if !self.collect_cond_signal_ids(
            cond,
            &mut sig_ids,
            &mut extra_names,
            cls_ctx.as_ref().map(|(h, c)| (*h, c.as_str())),
            4,
        ) {
            return None;
        }
        sig_ids.sort_unstable();
        sig_ids.dedup();
        let extra_bits = if extra_names.is_empty() {
            None
        } else {
            Some(extra_names.iter().map(|n| name_key(n)).collect())
        };
        Some((sig_ids, extra_bits))
    }

    fn cond_expr_has_call(e: &Expression) -> bool {
        match &e.kind {
            ExprKind::Call(_bx_call10) => true,
            ExprKind::RandomizeWith(_bx_randomize_with) => true,
            ExprKind::AssignExpr { .. } => true,
            ExprKind::ShallowCopy { .. } => true,
            ExprKind::Paren(x) | ExprKind::Unary { operand: x, .. } => Self::cond_expr_has_call(x),
            ExprKind::Binary { left, right, .. } | ExprKind::Range(left, right) => {
                Self::cond_expr_has_call(left) || Self::cond_expr_has_call(right)
            }
            ExprKind::MemberAccess(bx_member_access24) => { let expr = &bx_member_access24.expr; Self::cond_expr_has_call(expr) },
            ExprKind::Index { expr, index } => {
                Self::cond_expr_has_call(expr) || Self::cond_expr_has_call(index)
            }
            ExprKind::RangeSelect(bx_range_select18) => {let (expr, left, right) = (&bx_range_select18.expr, &bx_range_select18.left, &bx_range_select18.right);
                Self::cond_expr_has_call(expr)
                    || Self::cond_expr_has_call(left)
                    || Self::cond_expr_has_call(right)
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                Self::cond_expr_has_call(condition)
                    || Self::cond_expr_has_call(then_expr)
                    || Self::cond_expr_has_call(else_expr)
            }
            ExprKind::Concatenation(parts) => parts.iter().any(Self::cond_expr_has_call),
            ExprKind::Replication(bx_replication5) => {let (count, exprs) = (&bx_replication5.count, &bx_replication5.exprs);
                Self::cond_expr_has_call(count) || exprs.iter().any(Self::cond_expr_has_call)
            }
            ExprKind::Ident(h) => h
                .path
                .iter()
                .any(|s| s.selects.iter().any(Self::cond_expr_has_call)),
            _ => false,
        }
    }

    fn strip_top_prefix<'a>(&self, name: &'a str) -> &'a str {
        let top = self.module.name.as_str();
        if !top.is_empty()
            && name.len() > top.len()
            && name.as_bytes()[top.len()] == b'.'
            && name.starts_with(top)
        {
            &name[top.len() + 1..]
        } else {
            name
        }
    }

    fn is_unpacked_array_or_coll(&self, name: &str) -> bool {
        let bare = self.strip_top_prefix(name);
        let check = |n: &str| {
            self.has_array_entry(n)
                || self.module.arrays_2d.contains_key(n)
                || self.module.arrays_nd.contains_key(n)
                || self.has_dynamic_array(n)
                || self.has_assoc_entry(n)
                || self.has_queue_var(n)
        };
        check(name) || (bare != name && check(bare))
    }

    fn resolve_signal_name_to_id(&self, name: &str) -> Option<usize> {
        let valid = |id: usize| (!is_packed_id(id) && id < self.signal_table.len()).then_some(id);
        if self.sig_contains_key(name) {
            return None;
        }
        if !name.contains('.') {
            if let Some(h) = self.name_resolve_hint.borrow().as_deref() {
                let mut k = self.hint_key_scratch.borrow_mut();
                k.clear();
                k.push_str(h);
                k.push('.');
                k.push_str(name);
                if self.sig_contains_key(k.as_str()) {
                    return None;
                }
                if let Some(&id) = self.signal_name_to_id.get(k.as_str()) {
                    return valid(id);
                }
            }
        }
        if let Some(&id) = self.signal_name_to_id.get(name) {
            return valid(id);
        }
        let bare = self.strip_top_prefix(name);
        if bare != name {
            if self.sig_contains_key(bare) {
                return None;
            }
            if let Some(&id) = self.signal_name_to_id.get(bare) {
                return valid(id);
            }
        }
        if let Some(id) = resolve_array_elem_id(name, &self.array_first_id)
            .or_else(|| resolve_nd_array_elem_id(name, &self.array_nd_first_id))
        {
            return valid(id);
        }
        if bare != name
            && let Some(id) = resolve_array_elem_id(bare, &self.array_first_id)
                .or_else(|| resolve_nd_array_elem_id(bare, &self.array_nd_first_id))
        {
            return valid(id);
        }
        if let Some((base, _, _)) = self.packed_leaf_of_hier(name) {
            let in_frame = self
                .local_stack
                .last()
                .is_some_and(|l| l.contains_key(&base))
                || self
                    .ref_alias_stack
                    .last()
                    .is_some_and(|m| m.contains_key(&base));
            if !in_frame && !self.sig_contains_key(&base) {
                if let Some(&id) = self.signal_name_to_id.get(base.as_str()) {
                    return valid(id);
                }
                let base_bare = self.strip_top_prefix(&base);
                if base_bare != base
                    && !self.sig_contains_key(base_bare)
                    && let Some(&id) = self.signal_name_to_id.get(base_bare)
                {
                    return valid(id);
                }
            }
        }
        None
    }

    /// Record any handle names and index expressions on the virtual-interface
    /// prefix of `e` before `vif_rebase_expr` replaces that prefix.
    fn collect_vif_prefix_deps(
        &mut self,
        e: &Expression,
        sig_ids: &mut Vec<usize>,
        extra_names: &mut HashSet<String>,
        cls_ctx: Option<(usize, &str)>,
        budget: u8,
    ) -> bool {
        fn walk_recv(
            sim: &mut Simulator,
            r: &Expression,
            sig_ids: &mut Vec<usize>,
            extra_names: &mut HashSet<String>,
            cls_ctx: Option<(usize, &str)>,
            budget: u8,
        ) -> bool {
            match &r.kind {
                ExprKind::Paren(inner) => {
                    walk_recv(sim, inner, sig_ids, extra_names, cls_ctx, budget)
                }
                ExprKind::This => true,
                ExprKind::Ident(h) => {
                    for seg in &h.path {
                        if seg.name.name != "this" && seg.name.name != "super" {
                            extra_names.insert(seg.name.name.clone());
                        }
                        for sel in &seg.selects {
                            if !sim.collect_cond_signal_ids(
                                sel,
                                sig_ids,
                                extra_names,
                                cls_ctx,
                                budget,
                            ) {
                                return false;
                            }
                        }
                    }
                    if h.path.len() == 1
                        && h.path[0].selects.is_empty()
                        && let Some(id) = sim.resolve_signal_name_to_id(&h.path[0].name.name)
                    {
                        sig_ids.push(id);
                    }
                    true
                }
                ExprKind::MemberAccess(bx_member_access25) => {let (expr, member) = (&bx_member_access25.expr, &bx_member_access25.member);
                    extra_names.insert(member.name.clone());
                    walk_recv(sim, expr, sig_ids, extra_names, cls_ctx, budget)
                }
                ExprKind::Index { expr, index } => {
                    if !sim.collect_cond_signal_ids(index, sig_ids, extra_names, cls_ctx, budget) {
                        return false;
                    }
                    walk_recv(sim, expr, sig_ids, extra_names, cls_ctx, budget)
                }
                _ => false,
            }
        }
        match &e.kind {
            ExprKind::Ident(h) if h.path.len() >= 2 => {
                // Only record prefix segments up to the leaf signal: if the
                // whole path is a vif chain, the last segment is the signal.
                for seg in &h.path[..h.path.len() - 1] {
                    if seg.name.name != "this" && seg.name.name != "super" {
                        extra_names.insert(seg.name.name.clone());
                    }
                    for sel in &seg.selects {
                        if !self.collect_cond_signal_ids(
                            sel,
                            sig_ids,
                            extra_names,
                            cls_ctx,
                            budget,
                        ) {
                            return false;
                        }
                    }
                }
                if h.path.len() >= 2
                    && let Some(id) = self.resolve_signal_name_to_id(&h.path[0].name.name)
                    && self.viface_var_aliases.contains_key(&h.path[0].name.name)
                {
                    sig_ids.push(id);
                }
                true
            }
            ExprKind::MemberAccess(bx_member_access26) => {let recv = &bx_member_access26.expr;
                if self.vif_recv_target(recv).is_some() {
                    walk_recv(self, recv, sig_ids, extra_names, cls_ctx, budget)
                } else {
                    self.collect_vif_prefix_deps(recv, sig_ids, extra_names, cls_ctx, budget)
                }
            }
            ExprKind::Index { expr, .. } => {
                self.collect_vif_prefix_deps(expr, sig_ids, extra_names, cls_ctx, budget)
             },
            ExprKind::RangeSelect(bx_range_select19) => {let expr = &bx_range_select19.expr;
                self.collect_vif_prefix_deps(expr, sig_ids, extra_names, cls_ctx, budget)
             }
            _ => false,
        }
    }

    /// §25.9: may a `wait` that reads a clocking input through `e` rest on
    /// the sample of the instance its virtual interface is bound to now?
    /// `None` when `e` goes through no virtual interface. `Some(true)` when
    /// the handle is a property of an object, not static, reached through
    /// names that note their writes: binding it again notes its name
    /// (`try_bind_virtual_iface_inner`). `Some(false)` for every other
    /// handle, whose binding can change without a note the waiter sees: a
    /// static property, a formal, a local, a module or package variable, an
    /// element of a collection, and one that is null now.
    fn cond_vif_noted(&self, e: &Expression, cls_ctx: Option<(usize, &str)>) -> Option<bool> {
        // The receivers along the path, the longest first.
        let mut recvs: Vec<Expression> = Vec::new();
        let mut cur = e;
        loop {
            match &cur.kind {
                ExprKind::Index { expr, .. } | ExprKind::Paren(expr) => cur = expr,
                ExprKind::RangeSelect(select) => cur = &select.expr,
                ExprKind::MemberAccess(access) => cur = &access.expr,
                ExprKind::Ident(h) => {
                    if h.root.is_some() {
                        return None;
                    }
                    for n in (1..h.path.len()).rev() {
                        recvs.push(Self::hier_ident_expr(h.path[..n].to_vec(), cur.span));
                    }
                    break;
                }
                _ => break,
            }
            recvs.push(cur.clone());
        }
        // The first handle on the path decides: the rest names items of the
        // instance.
        let Some((recv, bound)) = recvs
            .iter()
            .rev()
            .find_map(|r| self.vif_recv_target(r).map(|(bound, _)| (r, bound)))
        else {
            // Nothing is bound. A name that may be a handle is a null one,
            // though an instance of that name gives the path a sample.
            let head = recvs.last().and_then(Self::member_path_head);
            let null_handle = (cls_ctx.is_some() && self.chain_may_name_vif(e))
                || head.is_some_and(|n| {
                    self.vif_frame_alias(n).is_some()
                        || self
                            .module
                            .var_decl_types
                            .get(self.vif_variable_name(n).as_ref())
                            .is_some_and(|dt| self.is_virtual_iface_type(dt))
                });
            return null_handle.then_some(false);
        };
        let Some((this_h, this_cls)) = cls_ctx else {
            return Some(false);
        };
        let (name, owner) = match &recv.kind {
            ExprKind::Ident(h) if h.path.iter().all(|s| s.selects.is_empty()) => {
                let (last, owner) = h.path.split_last()?;
                let owner =
                    (!owner.is_empty()).then(|| Self::hier_ident_expr(owner.to_vec(), recv.span));
                (last.name.name.as_str(), owner)
            }
            ExprKind::MemberAccess(access) => {
                (access.member.name.as_str(), Some((*access.expr).clone()))
            }
            _ => return Some(false),
        };
        let object = match owner {
            // A bare name: a formal or a local hides the property.
            None => {
                let hidden = self.iface_alias_for(name).is_some()
                    || self
                        .local_stack
                        .last()
                        .is_some_and(|l| l.contains_key(name));
                if hidden { 0 } else { this_h }
            }
            Some(owner) => match &owner.kind {
                ExprKind::This => this_h,
                ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].name.name == "this" => this_h,
                _ if self.cond_operand_gated(&owner, this_h, this_cls) => {
                    self.vif_owner_of_expr(&owner).map_or(0, |(_, h)| h)
                }
                _ => 0,
            },
        };
        let class = self
            .heap
            .get(object)
            .and_then(|o| o.as_ref())
            .map(|o| o.class_name.as_str());
        let own_property = class
            .and_then(|class| self.class_vif_decl(class, name))
            .and_then(|(decl, _)| self.module.classes.get(decl))
            .is_some_and(|decl| !decl.static_properties.contains(name));
        Some(
            object != 0
                && own_property
                && self
                    .virtual_iface_bindings
                    .get(&(object, name.to_string()))
                    .is_some_and(|(instance, _)| *instance == bound),
        )
    }

    fn collect_cond_signal_ids(
        &mut self,
        e: &Expression,
        sig_ids: &mut Vec<usize>,
        extra_names: &mut HashSet<String>,
        cls_ctx: Option<(usize, &str)>,
        budget: u8,
    ) -> bool {
        if budget > 0
            && matches!(
                e.kind,
                ExprKind::Ident(_)
                    | ExprKind::MemberAccess(_)
                    | ExprKind::Index { .. }
                    | ExprKind::RangeSelect(_)
            )
            && !Self::cond_expr_has_call(e)
            && let Some(rebased) = self.vif_rebase_expr(e)
        {
            if !self.collect_vif_prefix_deps(e, sig_ids, extra_names, cls_ctx, budget - 1) {
                return false;
            }
            // The rebased path names an instance: whether it reached a sample
            // is asked here, where the handle's own name is still known.
            let polled = self.cond_polled_operand.replace(false);
            let resolved =
                self.collect_cond_signal_ids(&rebased, sig_ids, extra_names, cls_ctx, budget - 1);
            let sampled = self.cond_polled_operand.get();
            self.cond_polled_operand.set(polled || sampled);
            return resolved && (!sampled || self.cond_vif_noted(e, cls_ctx) != Some(false));
        }

        // §14.13: a clocking input changes with its sample, not with the net.
        if let Some(id) = self.clocking_sample_signal(e) {
            // §25.9: `vif.cb.sig` where `vif` is bound to an instance of its
            // own name isn't rebased above, so its handle is added here.
            match self.cond_vif_noted(e, cls_ctx) {
                Some(false) => return false,
                Some(true)
                    if !self.collect_vif_prefix_deps(e, sig_ids, extra_names, cls_ctx, budget) =>
                {
                    return false;
                }
                _ => {}
            }
            self.cond_polled_operand.set(true);
            sig_ids.push(id);
            return true;
        }
        // An element of an array clocking input has a sample of its own.
        if let Some((terms, _)) = self.clocking_array_event(e, EdgeKind::AnyEdge, None) {
            for term in &terms {
                let Some(&id) = self.signal_name_to_id.get(term.signal_name.as_str()) else {
                    return false;
                };
                sig_ids.push(id);
            }
            return true;
        }

        match &e.kind {
            ExprKind::Number(_)
            | ExprKind::StringLiteral(_)
            | ExprKind::Null
            | ExprKind::TypeLiteral(_) => true,
            ExprKind::This => cls_ctx.is_some(),
            ExprKind::Paren(inner) => {
                self.collect_cond_signal_ids(inner, sig_ids, extra_names, cls_ctx, budget)
            }
            ExprKind::Unary { op, operand } => {
                !matches!(
                    op,
                    UnaryOp::PreIncr
                        | UnaryOp::PostIncr
                        | UnaryOp::PreDecr
                        | UnaryOp::PostDecr
                        | UnaryOp::HashHash
                ) && self.collect_cond_signal_ids(operand, sig_ids, extra_names, cls_ctx, budget)
            }
            ExprKind::Binary { op, left, right } => {
                !matches!(
                    op,
                    BinaryOp::Assign
                        | BinaryOp::HashHash
                        | BinaryOp::Throughout
                        | BinaryOp::Within
                        | BinaryOp::Intersect
                        | BinaryOp::SeqAnd
                        | BinaryOp::SeqOr
                        | BinaryOp::Until
                        | BinaryOp::SUntil
                        | BinaryOp::SvaAnd
                        | BinaryOp::SvaDisableIff
                        | BinaryOp::OrMinusArrow
                        | BinaryOp::OrFatArrow
                ) && self.collect_cond_signal_ids(left, sig_ids, extra_names, cls_ctx, budget)
                    && self.collect_cond_signal_ids(right, sig_ids, extra_names, cls_ctx, budget)
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                self.collect_cond_signal_ids(condition, sig_ids, extra_names, cls_ctx, budget)
                    && self.collect_cond_signal_ids(
                        then_expr,
                        sig_ids,
                        extra_names,
                        cls_ctx,
                        budget,
                    )
                    && self.collect_cond_signal_ids(
                        else_expr,
                        sig_ids,
                        extra_names,
                        cls_ctx,
                        budget,
                    )
            }
            ExprKind::Concatenation(parts) => parts
                .iter()
                .all(|p| self.collect_cond_signal_ids(p, sig_ids, extra_names, cls_ctx, budget)),
            ExprKind::Replication(bx_replication6) => {let (count, exprs) = (&bx_replication6.count, &bx_replication6.exprs);
                self.collect_cond_signal_ids(count, sig_ids, extra_names, cls_ctx, budget)
                    && exprs.iter().all(|p| {
                        self.collect_cond_signal_ids(p, sig_ids, extra_names, cls_ctx, budget)
                    })
            }
            ExprKind::Inside(bx_inside2) => {let (expr, ranges) = (&bx_inside2.expr, &bx_inside2.ranges);
                self.collect_cond_signal_ids(expr, sig_ids, extra_names, cls_ctx, budget)
                    && ranges.iter().all(|r| {
                        self.collect_cond_signal_ids(r, sig_ids, extra_names, cls_ctx, budget)
                    })
            }
            ExprKind::Range(lo, hi) => {
                self.collect_cond_signal_ids(lo, sig_ids, extra_names, cls_ctx, budget)
                    && self.collect_cond_signal_ids(hi, sig_ids, extra_names, cls_ctx, budget)
            }
            ExprKind::SystemCall(bx_system_call14) if bx_system_call14.name == VC_CHANGED_MARKER => { let (_name, args) = (&bx_system_call14.name, &bx_system_call14.args); args
                .get(1)
                .is_some_and(|a| {
                    self.collect_cond_signal_ids(a, sig_ids, extra_names, cls_ctx, budget)
                }) },
            ExprKind::SystemCall(bx_system_call15) if bx_system_call15.name == VC_EDGE_MARKER => {let (_name, args) = (&bx_system_call15.name, &bx_system_call15.args);
                args.get(1).is_some_and(|a| {
                    self.collect_cond_signal_ids(a, sig_ids, extra_names, cls_ctx, budget)
                }) && args.get(3).is_none_or(|iff| {
                    self.collect_cond_signal_ids(iff, sig_ids, extra_names, cls_ctx, budget)
                })
            }
            ExprKind::SystemCall(bx_system_call16)
                if matches!(bx_system_call16.name.as_str(), "$signed" | "$unsigned") && bx_system_call16.args.len() == 1 =>
            {let (_name, args) = (&bx_system_call16.name, &bx_system_call16.args);
                self.collect_cond_signal_ids(&args[0], sig_ids, extra_names, cls_ctx, budget)
            }
            ExprKind::SystemCall(bx_system_call17)
                if matches!(bx_system_call17.name.as_str(), "$__xz_type_cast" | "$__xz_named_cast")
                    && bx_system_call17.args.len() == 2 =>
            {let (_name, args) = (&bx_system_call17.name, &bx_system_call17.args);
                self.collect_cond_signal_ids(&args[1], sig_ids, extra_names, cls_ctx, budget)
            }
            ExprKind::SystemCall(bx_system_call18)
                if bx_system_call18.name == "$__xz_size_cast" && bx_system_call18.args.len() == 2 =>
            {let (_name, args) = (&bx_system_call18.name, &bx_system_call18.args);
                super::elaborate::const_eval_i64_with_params(&args[0], Some(&self.module.parameters))
                    .is_some()
                    && self.collect_cond_signal_ids(
                        &args[1],
                        sig_ids,
                        extra_names,
                        cls_ctx,
                        budget,
                    )
            }
            ExprKind::Call(_bx_call11) => {
                if let Some((this_h, this_cls)) = cls_ctx
                    && self.cond_operand_gated(e, this_h, this_cls)
                {
                    Self::collect_condition_read_names(e, extra_names);
                    return true;
                }
                false
            }
            ExprKind::RangeSelect(bx_range_select20) => {let (expr, left, right) = (&bx_range_select20.expr, &bx_range_select20.left, &bx_range_select20.right);
                if budget > 0
                    && let Some(folded) = self.fold_indexed_hier_path(e)
                {
                    return self.collect_cond_signal_ids(
                        &folded,
                        sig_ids,
                        extra_names,
                        cls_ctx,
                        budget - 1,
                    );
                }
                self.collect_cond_signal_ids(expr, sig_ids, extra_names, cls_ctx, budget)
                    && self.collect_cond_signal_ids(left, sig_ids, extra_names, cls_ctx, budget)
                    && self.collect_cond_signal_ids(right, sig_ids, extra_names, cls_ctx, budget)
            }
            ExprKind::Index { expr, index } => {
                if budget > 0
                    && let Some(folded) = self
                        .fold_indexed_elem_path(e)
                        .or_else(|| self.fold_indexed_hier_path(e))
                {
                    return self.collect_cond_signal_ids(
                        &folded,
                        sig_ids,
                        extra_names,
                        cls_ctx,
                        budget - 1,
                    );
                }
                if let Some((this_h, this_cls)) = cls_ctx
                    && self.cond_operand_gated(e, this_h, this_cls)
                {
                    Self::collect_condition_read_names(e, extra_names);
                    return true;
                }
                // Peel nested Index nodes: `base[idx_0][idx_1]...`
                let mut indices = vec![index.as_ref()];
                let mut base = expr.as_ref();
                while let ExprKind::Index {
                    expr: inner,
                    index: idx,
                } = &base.kind
                {
                    indices.push(idx.as_ref());
                    base = inner.as_ref();
                }
                indices.reverse();
                // Check if `base` names an unpacked array/collection: only constant
                // unpacked element indices can resolve to individual `signal_id`s.
                let base_name_opt: Option<String> = match &base.kind {
                    ExprKind::Ident(h) if h.path.iter().all(|s| s.selects.is_empty()) => {
                        let head = h.path[0].name.name.as_str();
                        let shadowed = (h.path.len() == 1
                            && (self
                                .local_stack
                                .last()
                                .is_some_and(|l| l.contains_key(head))
                                || self
                                    .ref_alias_stack
                                    .last()
                                    .is_some_and(|m| m.contains_key(head))
                                || self.dyn_name_lookup(head).is_some()))
                            || self.bare_name_is_class_channel(head);
                        if shadowed {
                            return false;
                        }
                        Some(self.resolve_hier_name(h).into_owned())
                    }
                    ExprKind::MemberAccess(_bx_member_access27) => {
                        Self::member_chain_as_flat_ident_for_sens(base).and_then(|flat| {
                            if let ExprKind::Ident(h) = &flat.kind {
                                let head = h.path[0].name.name.as_str();
                                if self.bare_name_is_class_channel(head) {
                                    return None;
                                }
                                Some(self.resolve_hier_name(h).into_owned())
                            } else {
                                None
                            }
                        })
                    }
                    _ => None,
                };
                if let Some(base_name) = base_name_opt
                    && self.is_unpacked_array_or_coll(&base_name)
                {
                    if self.has_dynamic_array(&base_name)
                        || self.has_assoc_entry(&base_name)
                        || self.has_queue_var(&base_name)
                    {
                        return false;
                    }
                    let dims = if self.module.arrays_2d.contains_key(&base_name) {
                        2
                    } else if let Some(d) = self.module.arrays_nd.get(&base_name) {
                        d.0.len()
                    } else if self.has_array_entry(&base_name) {
                        1
                    } else {
                        return false;
                    };
                    if indices.len() < dims {
                        return false;
                    }
                    let mut elem_name = base_name;
                    for idx_expr in &indices[..dims] {
                        let Some(k) = super::elaborate::const_eval_i64_with_params(
                            idx_expr,
                            Some(&self.module.parameters),
                        ) else {
                            return false;
                        };
                        use std::fmt::Write as _;
                        let _ = write!(elem_name, "[{}]", k);
                    }
                    let Some(elem_id) = self.resolve_signal_name_to_id(&elem_name) else {
                        return false;
                    };
                    sig_ids.push(elem_id);
                    return indices[dims..].iter().all(|rem| {
                        self.collect_cond_signal_ids(rem, sig_ids, extra_names, cls_ctx, budget)
                    });
                }
                self.collect_cond_signal_ids(base, sig_ids, extra_names, cls_ctx, budget)
                    && indices.iter().all(|idx| {
                        self.collect_cond_signal_ids(idx, sig_ids, extra_names, cls_ctx, budget)
                    })
            }
            ExprKind::MemberAccess(bx_member_access28) => {let (recv, member) = (&bx_member_access28.expr, &bx_member_access28.member);
                if Self::cond_triggered_event(e).is_some()
                    || Self::is_parenless_zero_arg_builtin(&member.name)
                {
                    return false;
                }
                if self.any_events_possible()
                    && (self.class_event_names().contains(member.name.as_str())
                        || self.module.events.contains(member.name.as_str()))
                {
                    return false;
                }
                // Virtual-interface identity-guard fallback (`vif.ready` when
                // `vif` is bound to an instance also named `vif`).
                if let ExprKind::Ident(vh) = &recv.kind
                    && vh.path.len() == 1
                    && vh.path[0].selects.is_empty()
                {
                    let seg0 = &vh.path[0].name.name;
                    if let Some(bound) = self.iface_alias_for(seg0) {
                        extra_names.insert(seg0.clone());
                        if let Some(vid) = self.resolve_signal_name_to_id(seg0) {
                            sig_ids.push(vid);
                        }
                        let resolved = format!("{}.{}", bound, member.name);
                        if let Some(id) = self.resolve_signal_name_to_id(&resolved) {
                            sig_ids.push(id);
                            return true;
                        }
                        return false;
                    }
                    if let Some(Some(this_h)) = self.this_stack.last().copied()
                        && let Some(cn) = self
                            .heap
                            .get(this_h)
                            .and_then(|o| o.as_ref())
                            .map(|i| i.class_name.as_str())
                        && self.class_vif_decl(cn, seg0).is_some()
                    {
                        extra_names.insert(seg0.clone());
                        if let Some((bound, _)) = self
                            .virtual_iface_bindings
                            .get(&(this_h, seg0.clone()))
                        {
                            let resolved = format!("{}.{}", bound, member.name);
                            if let Some(id) = self.resolve_signal_name_to_id(&resolved) {
                                sig_ids.push(id);
                                return true;
                            }
                        }
                        return false;
                    }
                }
                if let Some((this_h, this_cls)) = cls_ctx
                    && self.cond_operand_gated(e, this_h, this_cls)
                {
                    Self::collect_condition_read_names(e, extra_names);
                    return true;
                }
                if let ExprKind::Ident(h) = &recv.kind
                    && h.root.is_none()
                    && h.path.len() == 1
                    && h.path[0].selects.is_empty()
                {
                    let scope = &h.path[0].name.name;
                    if self.scoped_enum_literal(scope, &member.name) {
                        return true;
                    }
                }
                if budget > 0
                    && let Some(folded) = self
                        .inst_array_member_canon_parts(recv, member)
                        .or_else(|| self.indexed_modport_member(e))
                        .or_else(|| self.fold_indexed_hier_path(e))
                {
                    return self.collect_cond_signal_ids(
                        &folded,
                        sig_ids,
                        extra_names,
                        cls_ctx,
                        budget - 1,
                    );
                }
                if budget > 0
                    && let Some(flat) = Self::member_chain_as_flat_ident_for_sens(e)
                {
                    return self.collect_cond_signal_ids(
                        &flat,
                        sig_ids,
                        extra_names,
                        cls_ctx,
                        budget - 1,
                    );
                }
                false
            }
            ExprKind::Ident(h) => {
                if h.path.is_empty() || Self::cond_triggered_event(e).is_some() {
                    return false;
                }
                if self.any_events_possible() {
                    if h.path.len() == 1 {
                        let n = h.path[0].name.name.as_str();
                        if self.local_event_handle(n).is_some()
                            || self.module.events.contains(n)
                            || self.event_aliases.contains_key(n)
                            || (!self.ref_binding_stack.is_empty()
                                && self
                                    .ref_binding_stack
                                    .iter()
                                    .rev()
                                    .any(|m| m.contains_key(n)))
                            || (self.this_stack.last().copied().flatten().is_some()
                                && self.class_event_names().contains(n))
                        {
                            return false;
                        }
                    } else {
                        let leaf = h.path.last().unwrap().name.name.as_str();
                        if self.class_event_names().contains(leaf)
                            || self.module.events.contains(leaf)
                        {
                            return false;
                        }
                    }
                }
                if h.path.len() == 1 && h.path[0].selects.is_empty() {
                    let name = h.path[0].name.name.as_str();
                    if self
                        .ref_alias_stack
                        .last()
                        .is_some_and(|m| m.contains_key(name))
                    {
                        return false;
                    }
                    if self
                        .local_stack
                        .last()
                        .is_some_and(|l| l.contains_key(name))
                    {
                        if let Some((this_h, this_cls)) = cls_ctx
                            && self.cond_operand_gated(e, this_h, this_cls)
                        {
                            extra_names.insert(name.to_string());
                            return true;
                        }
                        return false;
                    }
                    if !self.in_const_param_eval
                        && !self.static_local_names.is_empty()
                        && self.static_local_names.contains(name)
                        && self
                            .static_local_key_for(name)
                            .is_some_and(|k| self.static_local_keys.contains(&k))
                    {
                        return false;
                    }
                    if self.dyn_name_lookup(name).is_some() {
                        return false;
                    }
                    if let Some((this_h, this_cls)) = cls_ctx {
                        if self.cond_operand_gated(e, this_h, this_cls) {
                            extra_names.insert(name.to_string());
                            return true;
                        }
                        if self.class_member_names().vif_props.contains(name)
                            || self.this_has_prop_vif(name)
                        {
                            return false;
                        }
                        if self.class_enum_member(this_cls, name).is_some()
                            || self
                                .module
                                .classes
                                .get(this_cls)
                                .is_some_and(|cd| cd.param_defaults.iter().any(|(n, _)| n == name))
                        {
                            return true;
                        }
                        if self.static_prop_key(this_cls, name).is_some()
                            || self.class_parameterless_function(this_cls, name)
                            || self.is_static_method(this_cls, name)
                        {
                            return false;
                        }
                    }
                    if self.has_dynamic_array(name)
                        || self.has_assoc_entry(name)
                        || self.has_queue_var(name)
                        || self.module.functions.contains_key(name)
                        || self.module.lets.contains_key(name)
                    {
                        return false;
                    }
                    let resolved = self.resolve_hier_name(h);
                    if let Some(id) = self.resolve_signal_name_to_id(resolved.as_ref()) {
                        sig_ids.push(id);
                        return true;
                    }
                    let hint = self.name_resolve_hint.borrow().clone().unwrap_or_default();
                    if self.event_param_value(h, &hint).is_some() {
                        return true;
                    }
                    if !self.sig_contains_key(resolved.as_ref())
                        && !self.sig_contains_key(name)
                        && self
                            .module
                            .enum_members
                            .values()
                            .any(|ms| ms.iter().any(|(n, _)| n == name))
                    {
                        return true;
                    }
                    return false;
                }

                // Multi-segment or selected `Ident`.
                if let Some((this_h, this_cls)) = cls_ctx
                    && self.cond_operand_gated(e, this_h, this_cls)
                {
                    Self::collect_condition_read_names(e, extra_names);
                    return true;
                }
                let all_no_selects = h.path.iter().all(|s| s.selects.is_empty());
                if all_no_selects {
                    let dotted = h
                        .path
                        .iter()
                        .map(|s| s.name.name.as_str())
                        .collect::<Vec<_>>()
                        .join(".");
                    if self
                        .local_stack
                        .last()
                        .is_some_and(|l| l.contains_key(&dotted))
                    {
                        return false;
                    }
                    if h.path.len() == 2 {
                        let h0 = h.path[0].name.name.as_str();
                        let h1 = h.path[1].name.name.as_str();
                        if h0 == "process" {
                            return true;
                        }
                        if self.scoped_enum_literal(h0, h1) {
                            return true;
                        }
                        if self.module.packages.contains(&h.path[0].name.name) {
                            let qual = format!("{h0}::{h1}");
                            if self.module.parameters.contains_key(&qual) {
                                return true;
                            }
                        }
                    }
                    if h.path.len() == 3
                        && h.path[0].name.name == "std"
                        && h.path[1].name.name == "process"
                    {
                        return true;
                    }
                    if (self.this_stack.last().copied().flatten().is_some()
                        || !self.local_stack.is_empty())
                        && let Some(target) = self.resolve_sens_name_via_handles(&dotted)
                        && let Some(id) = self.resolve_signal_name_to_id(&target)
                    {
                        for seg in &h.path[..h.path.len() - 1] {
                            if seg.name.name != "this" && seg.name.name != "super" {
                                extra_names.insert(seg.name.name.clone());
                            }
                        }
                        sig_ids.push(id);
                        return true;
                    }
                }
                let head = h.path[0].name.name.as_str();
                let is_vif_head = h.path.len() >= 2
                    && (self.vif_name_possible(head) || self.this_has_prop_vif(head));
                if is_vif_head {
                    extra_names.insert(head.to_string());
                    if let Some(vid) = self.resolve_signal_name_to_id(head) {
                        sig_ids.push(vid);
                    }
                } else if self.hier_parent_handle(h).is_some()
                    || self.bare_name_is_class_channel(head)
                    || self.module.classes.contains_key(head)
                {
                    return false;
                }
                let scoped = Self::clocking_scoped_segs(h);
                let csegs = Self::clocking_segs(h, &scoped);
                if (csegs.len() >= 2
                    && self
                        .resolve_clocking_key(&csegs[..csegs.len() - 1])
                        .is_some())
                    || self.resolve_clocking_key(&csegs).is_some()
                {
                    return false;
                }
                if all_no_selects {
                    let leaf = h.path.last().unwrap().name.name.as_str();
                    let joined = h
                        .path
                        .iter()
                        .map(|s| s.name.name.as_str())
                        .collect::<Vec<_>>()
                        .join(".");
                    let scoped_fn = h
                        .path
                        .iter()
                        .map(|s| s.name.name.as_str())
                        .collect::<Vec<_>>()
                        .join("::");
                    if self.module.functions.contains_key(&joined)
                        || (self.module.packages.contains(&h.path[0].name.name)
                            && self.module.functions.contains_key(&scoped_fn))
                    {
                        return false;
                    }
                    // Reject parenless enum / collection / string builtins when
                    // the prefix could be a collection, string, or enum var.
                    if (Self::is_parenless_zero_arg_builtin(leaf)
                        || matches!(leaf, "num" | "first" | "last" | "next" | "prev" | "name"))
                        && !is_vif_head
                    {
                        let pfx = h.path[..h.path.len() - 1]
                            .iter()
                            .map(|s| s.name.name.as_str())
                            .collect::<Vec<_>>()
                            .join(".");
                        if self.is_unpacked_array_or_coll(&pfx)
                            || self.signal_name_to_id.get(pfx.as_str()).is_some_and(|&id| {
                                self.signal_is_string.get(id).copied().unwrap_or(false)
                            })
                            || self.type_name_of_var(&pfx).is_some_and(|tn| {
                                self.module.enum_members.contains_key(&tn)
                            })
                        {
                            return false;
                        }
                    }
                }
                // Check intermediate selects (must be constant, e.g. generate scope).
                if h.path[..h.path.len() - 1].iter().any(|s| {
                    s.selects
                        .iter()
                        .any(|sel| Self::try_const_u64(sel).is_none())
                }) {
                    return false;
                }
                let last_sels = &h.path.last().unwrap().selects;
                if last_sels.is_empty() {
                    let resolved = self.resolve_hier_name(h);
                    if self.is_unpacked_array_or_coll(resolved.as_ref()) {
                        return false;
                    }
                    if let Some(id) = self.resolve_signal_name_to_id(resolved.as_ref()) {
                        sig_ids.push(id);
                        return true;
                    }
                    let hint = self.name_resolve_hint.borrow().clone().unwrap_or_default();
                    return self.event_param_value(h, &hint).is_some();
                }
                // Last segment has selects: recurse on selects and resolve base.
                for sel in last_sels {
                    if !self.collect_cond_signal_ids(sel, sig_ids, extra_names, cls_ctx, budget) {
                        return false;
                    }
                }
                let mut base_h = h.clone();
                base_h.path.last_mut().unwrap().selects.clear();
                base_h.cached_signal_id = crate::ast::cache::SignalCache::new(None);
                base_h.cached_resolved_name = crate::ast::cache::NameCache::new();
                let base_name = self.resolve_hier_name(&base_h);
                if self.is_unpacked_array_or_coll(base_name.as_ref()) {
                    if self.has_dynamic_array(base_name.as_ref())
                        || self.has_assoc_entry(base_name.as_ref())
                        || self.has_queue_var(base_name.as_ref())
                    {
                        return false;
                    }
                    let mut elem = base_name.into_owned();
                    for sel in last_sels {
                        let Some(k) = super::elaborate::const_eval_i64_with_params(
                            sel,
                            Some(&self.module.parameters),
                        ) else {
                            return false;
                        };
                        use std::fmt::Write as _;
                        let _ = write!(elem, "[{}]", k);
                    }
                    if let Some(id) = self.resolve_signal_name_to_id(&elem) {
                        sig_ids.push(id);
                        return true;
                    }
                    return false;
                }
                if let Some(id) = self.resolve_signal_name_to_id(base_name.as_ref()) {
                    sig_ids.push(id);
                    return true;
                }
                false
            }
            _ => false,
        }
    }

    /// Can the bulk re-schedule skip this waiter until a write notes one of
    /// the names its condition reads? Only when every operand lives in the
    /// string-keyed stores, whose every mutation notes its name in
    /// `STORE_WRITES`: a property or static of the parking process's
    /// `this` object, a local of the running method (fork children note
    /// their writes into it on merge), a property reached through such a
    /// handle, or a collection builtin on one of them. Anything else (an RTL
    /// signal, a `ref` formal, a call, a system function) keeps the
    /// unconditional re-schedule. Returns the `name_key` of each of `reads`.
    pub(super) fn cond_gate_for(
        &self,
        cond: &Expression,
        reads: &HashSet<String>,
    ) -> Option<Box<[NameKey]>> {
        // The running method's object, or (in a static method) none: then
        // only the class's statics count as its members.
        let handle = self
            .this_stack
            .last()
            .copied()
            .flatten()
            .filter(|&h| h != 0);
        let cls = match handle {
            Some(h) => self
                .heap
                .get(h)
                .and_then(|o| o.as_ref())?
                .class_name
                .to_string(),
            None => self.class_context_stack.last().cloned().flatten()?,
        };
        if !Self::cond_triggered_monotone(cond)
            || !self.cond_operand_gated(cond, handle.unwrap_or(0), &cls)
        {
            return None;
        }
        Some(reads.iter().map(|n| name_key(n)).collect())
    }

    /// `<ev>.triggered` as a whole operand: a two-or-more segment name ending
    /// in `triggered`, or a member access of it. Returns the event operand.
    fn cond_triggered_event(e: &Expression) -> Option<Expression> {
        match &e.kind {
            ExprKind::Ident(h)
                if h.path.len() >= 2
                    && h.path
                        .last()
                        .is_some_and(|s| s.name.name == "triggered" && s.selects.is_empty()) =>
            {
                Some(Expression::new(ExprKind::Ident(Box::new(hier_prefix(h))), e.span))
            }
            ExprKind::MemberAccess(bx_member_access29) if bx_member_access29.member.name == "triggered" => {let (expr, _member) = (&bx_member_access29.expr, &bx_member_access29.member);
                Some((**expr).clone())
            }
            _ => None,
        }
    }

    /// §15.5.3: `.triggered` turns false at the end of its time slot with no
    /// write anyone could note, so a gated waiter may only depend on it where
    /// that change cannot make the condition true: as an operand of `&&`,
    /// `||` or parentheses. A trigger, which can, notes `triggered`.
    fn cond_triggered_monotone(e: &Expression) -> bool {
        fn mentions_triggered(e: &Expression) -> bool {
            let mut names = HashSet::default();
            Simulator::collect_condition_read_names(e, &mut names);
            names.contains("triggered")
        }
        if Self::cond_triggered_event(e).is_some() {
            return true;
        }
        match &e.kind {
            ExprKind::Binary {
                op: BinaryOp::LogAnd | BinaryOp::LogOr,
                left,
                right,
            } => Self::cond_triggered_monotone(left) && Self::cond_triggered_monotone(right),
            ExprKind::Paren(inner) => Self::cond_triggered_monotone(inner),
            _ => !mentions_triggered(e),
        }
    }

    /// §6.19 / §8.23 / §26.3: `scope::lit` names an enum literal declared by
    /// class or package `scope`. A literal is a constant, so a wait reading
    /// it never needs a re-check for it.
    fn scoped_enum_literal(&self, scope: &str, lit: &str) -> bool {
        if self.module.classes.contains_key(scope) {
            self.class_enum_member(scope, lit).is_some()
        } else {
            self.package_enum_member(scope, lit).is_some()
        }
    }

    /// §7.2, §7.8, §7.10: the struct type of `e` when it is an element of a
    /// collection property whose elements are structs (`aa[k]`, `h.q[i]`),
    /// or a struct member of one (`aa[k].inner`). Its members live in the
    /// collection's storage, whose writes the condition-waiter gate sees by
    /// the property's name, so a `wait` reading them needs no unconditional
    /// re-check. `None` for anything else.
    fn cond_coll_elem_struct(
        &self,
        e: &Expression,
        this_h: usize,
    ) -> Option<&crate::ast::types::StructUnionType> {
        match &e.kind {
            ExprKind::Index { expr, .. } => {
                let (h, prop) = match &expr.kind {
                    ExprKind::Ident(id)
                        if id.root.is_none()
                            && id.path.len() == 1
                            && id.path[0].selects.is_empty() =>
                    {
                        let n = id.path[0].name.name.as_str();
                        let base = self.method_local_base.last().copied().unwrap_or(0);
                        // §13.5.2: a `ref` argument is the caller's variable,
                        // whatever property of the object shares its name.
                        if self.cond_formal_shadows(n)
                            || self
                                .local_stack
                                .get(base..)
                                .unwrap_or(&[])
                                .iter()
                                .any(|m| m.contains_key(n))
                        {
                            return None;
                        }
                        (this_h, n)
                    }
                    ExprKind::MemberAccess(access) => (
                        self.eval_handle_expr(&access.expr)?,
                        access.member.name.as_str(),
                    ),
                    _ => return None,
                };
                if h == 0
                    || !self
                        .heap
                        .get(h)
                        .and_then(|o| o.as_ref())
                        .is_some_and(|i| i.coll_slot_def(prop).is_some())
                {
                    return None;
                }
                let dt = self.class_member_coll_type(&format!("{h}#{prop}"))?;
                match self.resolve_dt_ref(dt) {
                    DataType::Struct(su) => Some(su),
                    _ => None,
                }
            }
            ExprKind::MemberAccess(access) => {
                let su = self.cond_coll_elem_struct(&access.expr, this_h)?;
                let (dt, dims) = Self::struct_member_decl_ref(su, &access.member.name)?;
                if !dims.is_empty() {
                    return None;
                }
                match self.resolve_dt_ref(dt) {
                    DataType::Struct(inner) => Some(inner),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// Member `name` of `su` holds data, not a handle: a class or interface
    /// handle reaches storage the gate does not see, and an event or chandle
    /// is no value it could compare.
    fn cond_data_member(&self, su: &crate::ast::types::StructUnionType, name: &str) -> bool {
        use crate::ast::types::SimpleType;
        let Some((dt, _)) = Self::struct_member_decl_ref(su, name) else {
            return false;
        };
        match self.resolve_dt_ref(dt) {
            DataType::IntegerVector { .. }
            | DataType::IntegerAtom { .. }
            | DataType::Real { .. }
            | DataType::Enum(_)
            | DataType::Struct(_)
            | DataType::Implicit { .. } => true,
            DataType::Simple { kind, .. } => matches!(kind, SimpleType::String),
            _ => false,
        }
    }

    /// §13.5.2: `n` is a `ref` argument of the running subroutine, or one of
    /// its collection arguments or locals (bound in its rename table). Either
    /// is the caller's or the frame's storage, which notes its writes under
    /// another name than a property of the object that shares `n`.
    fn cond_formal_shadows(&self, n: &str) -> bool {
        self.ref_alias_stack
            .last()
            .is_some_and(|m| m.contains_key(n))
            || self
                .ref_binding_stack
                .last()
                .is_some_and(|m| m.contains_key(n))
            || self
                .ref_identity_stack
                .last()
                .is_some_and(|v| v.iter().any(|f| f == n))
            || self.dyn_name_lookup(n).is_some()
    }

    /// §7.5, §7.10: `n` is a queue or a dynamic array declared by the running
    /// subroutine, whose storage is `@n#<id>` in the signal map, so that every
    /// write to it notes `n`, under whatever name a callee or a fork child
    /// knows it. `false` for a `ref` argument that stands for another name,
    /// for a static one (its storage is named after the subroutine), for an
    /// associative array and for rows of collections, whose tables are
    /// written without a note.
    fn cond_local_sequence(&self, n: &str) -> bool {
        self.dyn_name_lookup(n).is_some_and(|key| {
            let own = key.strip_prefix('@').and_then(|k| k.rsplit_once('#'));
            own.is_some_and(|(name, _)| name == n)
                && (self.has_queue_var(key) || self.has_dynamic_array(key))
                && !self.has_assoc_entry(key)
                && !self.local_coll_shapes.contains_key(key)
        })
    }

    /// `cond_gate_for`'s operand check.
    pub(super) fn cond_operand_gated(&self, e: &Expression, this_h: usize, this_cls: &str) -> bool {
        let this_member = |n: &str| {
            if this_h == 0 {
                return self.static_prop_key(this_cls, n).is_some()
                    || self.member_is_static_coll(this_cls, n);
            }
            self.heap
                .get(this_h)
                .and_then(|o| o.as_ref())
                .is_some_and(|i| i.contains_prop(n) || i.coll_slot_def(n).is_some())
                || self.class_prop_type_name(this_h, n).is_some()
                || self.static_prop_key(this_cls, n).is_some()
        };
        let ref_formal = |n: &str| self.cond_formal_shadows(n);
        let method_local = |n: &str| {
            let base = self.method_local_base.last().copied().unwrap_or(0);
            !ref_formal(n)
                && self
                    .local_stack
                    .get(base..)
                    .unwrap_or(&[])
                    .iter()
                    .any(|m| m.contains_key(n))
        };
        // A property of the class object `h` (0 when not one), a collection
        // property among them: its storage notes every write by the
        // property's name (`ClassInstance::coll_at_mut`).
        let obj_prop = |h: usize, n: &str| {
            h != 0
                && self
                    .heap
                    .get(h)
                    .and_then(|o| o.as_ref())
                    .is_some_and(|i| i.contains_prop(n) || i.coll_slot_def(n).is_some())
        };
        // `ev.triggered` re-checks on every trigger (`note_event_trigger`)
        // and on writes to the names reaching the event.
        if let Some(ev) = Self::cond_triggered_event(e) {
            return self.cond_operand_gated(&ev, this_h, this_cls);
        }
        match &e.kind {
            ExprKind::Number(_) | ExprKind::StringLiteral(_) | ExprKind::This => true,
            ExprKind::Ident(h) => {
                if h.root.is_some() {
                    return false;
                }
                let head = h.path[0].name.name.as_str();
                if h.path.len() == 1 && self.cond_local_sequence(head) {
                    self.cond_polled_operand.set(true);
                    return h.path[0]
                        .selects
                        .iter()
                        .all(|x| self.cond_operand_gated(x, this_h, this_cls));
                }
                if ref_formal(head) {
                    return false;
                }
                // `Cls::LIT` / `pkg::LIT` outside a subroutine body.
                if h.path.len() == 2
                    && h.path.iter().all(|s| s.selects.is_empty())
                    && !method_local(head)
                    && !this_member(head)
                    && self.scoped_enum_literal(head, &h.path[1].name.name)
                {
                    return true;
                }
                let head_ok = if method_local(head) {
                    !self
                        .local_vif_frame()
                        .is_some_and(|f| f.bindings.contains_key(head))
                } else {
                    this_member(head)
                        && !self.class_member_names().vif_props.contains(head)
                        && !self.this_has_prop_vif(head)
                };
                if !head_ok
                    || !h.path.iter().all(|s| {
                        s.selects
                            .iter()
                            .all(|x| self.cond_operand_gated(x, this_h, this_cls))
                    })
                {
                    return false;
                }
                // `a.b.c`: every later segment a property of the object the
                // path reaches so far.
                let mut cur = if h.path.len() > 1 {
                    self.eval_ident_handle(head).unwrap_or(0)
                } else {
                    0
                };
                for seg in &h.path[1..] {
                    if !obj_prop(cur, &seg.name.name) {
                        return false;
                    }
                    cur = self.member_handle(cur, &seg.name.name).unwrap_or(0);
                }
                true
            }
            ExprKind::MemberAccess(bx_member_access30) => {let (expr, member) = (&bx_member_access30.expr, &bx_member_access30.member);
                // `Cls::LIT` / `pkg::LIT` inside a subroutine body, which the
                // elaborator leaves as a member access of the scope name.
                if let ExprKind::Ident(h) = &expr.kind
                    && h.root.is_none()
                    && h.path.len() == 1
                    && h.path[0].selects.is_empty()
                    && !method_local(&h.path[0].name.name)
                    && !this_member(&h.path[0].name.name)
                    && self.scoped_enum_literal(&h.path[0].name.name, &member.name)
                {
                    return true;
                }
                self.cond_operand_gated(expr, this_h, this_cls)
                    && (obj_prop(self.eval_handle_expr(expr).unwrap_or(0), &member.name)
                        || self
                            .cond_coll_elem_struct(expr, this_h)
                            .is_some_and(|su| self.cond_data_member(su, &member.name)))
            }
            // A collection builtin on a gated operand (`m_q.size()`). A
            // user-defined method with the same name can read other fields;
            // gating only on its receiver misses those dependencies and can
            // repeatedly resume a false wait when call setup notes writes.
            ExprKind::Call(bx_call12) => {let (func, args) = (&bx_call12.func, &bx_call12.args);
                let ExprKind::MemberAccess(bx_member_access31) = &func.kind else {
                    return false;
                };let (expr, member) = (&bx_member_access31.expr, &bx_member_access31.member);
                // A mailbox's `num()` changes on put and get, which note no
                // write (§15.4.3).
                if member.name == "num"
                    && self
                        .eval_handle_expr(expr)
                        .is_some_and(|h| self.mailboxes.contains_key(&h))
                {
                    return false;
                }
                matches!(
                    member.name.as_str(),
                    "size" | "num" | "exists" | "first" | "last" | "next" | "prev"
                ) && !self.class_expr_has_method(expr, &member.name)
                    && self.cond_operand_gated(expr, this_h, this_cls)
                    && args
                        .iter()
                        .all(|a| self.cond_operand_gated(a, this_h, this_cls))
            }
            ExprKind::Binary { left, right, .. } => {
                self.cond_operand_gated(left, this_h, this_cls)
                    && self.cond_operand_gated(right, this_h, this_cls)
            }
            ExprKind::Unary { operand, .. } | ExprKind::Paren(operand) => {
                self.cond_operand_gated(operand, this_h, this_cls)
            }
            ExprKind::Index { expr, index } => {
                self.cond_operand_gated(expr, this_h, this_cls)
                    && self.cond_operand_gated(index, this_h, this_cls)
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                self.cond_operand_gated(condition, this_h, this_cls)
                    && self.cond_operand_gated(then_expr, this_h, this_cls)
                    && self.cond_operand_gated(else_expr, this_h, this_cls)
            }
            ExprKind::SystemCall(bx_system_call19) if bx_system_call19.name == VC_CHANGED_MARKER => { let (_name, args) = (&bx_system_call19.name, &bx_system_call19.args); args
                .get(1)
                .is_some_and(|a| self.cond_operand_gated(a, this_h, this_cls)) },
            ExprKind::SystemCall(bx_system_call20) if bx_system_call20.name == VC_EDGE_MARKER => { let (_name, args) = (&bx_system_call20.name, &bx_system_call20.args); args
                .get(1)
                .is_some_and(|a| self.cond_operand_gated(a, this_h, this_cls)) },
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::Span;

    fn ident(name: &str) -> Expression {
        let span = Span::new(0, 0);
        Simulator::hier_ident_expr(Simulator::iface_path_segs(name, span), span)
    }

    fn index(base: Expression, i: u32) -> Expression {
        let span = Span::new(0, 0);
        let number = crate::ast::expr::NumberLiteral::Integer {
            size: None,
            signed: false,
            base: crate::ast::expr::NumberBase::Decimal,
            value: i.to_string(),
            cached_val: Default::default(),
        };
        let index = Expression::new(ExprKind::Number(Box::new(number)), span);
        Expression::new(
            ExprKind::Index {
                expr: Box::new(base),
                index: Box::new(index),
            },
            span,
        )
    }

    fn member(base: Expression, name: &str) -> Expression {
        let span = Span::new(0, 0);
        Expression::new(
            ExprKind::MemberAccess(Box::new(MemberAccessData {
                expr: Box::new(base),
                member: crate::ast::Identifier {
                    name: name.to_string(),
                    span,
                },
                scoped: false,
            })),
            span,
        )
    }

    /// §7.2.1, §7.4.5, §9.2.2.2.1: a member of an indexed packed struct
    /// element is its own bit region, and a member typed by a typedef with
    /// packed ranges of its own (`lanes_t f`) is indexed by those ranges:
    /// `r[0].f[0]` is four bits, not bit 0. A region one bit wide there let
    /// a write of `r[0].f[0][0]` cover a read of all of `r[0].f[0]`.
    #[test]
    fn indexed_member_region_uses_typedef_ranges() {
        let sim = crate::simulate(
            r#"module test;
  typedef logic [1:0][3:0] lanes_t;
  typedef struct packed { logic [3:0] tag; lanes_t f; } e_t;
  e_t [1:0] r;
endmodule"#,
            1,
        )
        .expect("simulate");
        let region = |e: &Expression| {
            Simulator::packed_sensitivity_selection(e, &sim.module)
                .map(|s| (s.name, s.offset, s.width, s.dynamic))
        };
        let r0 = || index(ident("r"), 0);
        // `r` is 24 bits: r[1] is 23:12 and r[0] 11:0. In an element, `tag`
        // is 11:8 and `f` 7:0, so `f[1]` is 7:4 and `f[0]` 3:0.
        assert_eq!(
            region(&member(r0(), "tag")),
            Some(("r".into(), 8, 4, false))
        );
        assert_eq!(region(&member(r0(), "f")), Some(("r".into(), 0, 8, false)));
        assert_eq!(
            region(&index(member(r0(), "f"), 1)),
            Some(("r".into(), 4, 4, false))
        );
        assert_eq!(
            region(&index(member(r0(), "f"), 0)),
            Some(("r".into(), 0, 4, false))
        );
        assert_eq!(
            region(&index(index(member(index(ident("r"), 1), "f"), 0), 2)),
            Some(("r".into(), 14, 1, false))
        );
    }
}
