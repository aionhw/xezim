//! Inlining of pure function calls and task calls.

use super::*;

impl<'a> BytecodeCompiler<'a> {
    pub(super) fn stmt_has_break_or_continue(stmt: &Statement) -> bool {
        match &stmt.kind {
            StatementKind::Break | StatementKind::Continue => true,
            StatementKind::SeqBlock { stmts, .. } | StatementKind::ParBlock { stmts, .. } => {
                stmts.iter().any(Self::stmt_has_break_or_continue)
            }
            StatementKind::If {
                then_stmt,
                else_stmt,
                ..
            } => {
                Self::stmt_has_break_or_continue(then_stmt)
                    || else_stmt
                        .as_ref()
                        .is_some_and(|e| Self::stmt_has_break_or_continue(e))
            }
            StatementKind::Case { items, .. } => items
                .iter()
                .any(|it| Self::stmt_has_break_or_continue(&it.stmt)),
            // Don't descend into nested loops — break/continue there target the
            // inner loop, not the enclosing one.
            _ => false,
        }
    }

    /// Does `stmt` declare a variable anywhere (a block-local `VarDecl`)?
    fn stmt_declares(stmt: &Statement) -> bool {
        match &stmt.kind {
            StatementKind::VarDecl { .. } | StatementKind::ParamDecl { .. } => true,
            StatementKind::SeqBlock { stmts, .. } | StatementKind::ParBlock { stmts, .. } => {
                stmts.iter().any(Self::stmt_declares)
            }
            StatementKind::If {
                then_stmt,
                else_stmt,
                ..
            } => {
                Self::stmt_declares(then_stmt)
                    || else_stmt.as_ref().is_some_and(|e| Self::stmt_declares(e))
            }
            StatementKind::Case { items, .. } => {
                items.iter().any(|it| Self::stmt_declares(&it.stmt))
            }
            StatementKind::For { body, .. }
            | StatementKind::Foreach { body, .. }
            | StatementKind::While { body, .. }
            | StatementKind::DoWhile { body, .. }
            | StatementKind::Repeat { body, .. }
            | StatementKind::Forever { body }
            | StatementKind::TimingControl { stmt: body, .. }
            | StatementKind::Wait { stmt: body, .. } => Self::stmt_declares(body),
            _ => false,
        }
    }

    /// §7.4.1: is `dt` a vector whose packed range is not `[N-1:0]` (an
    /// ascending range, or a low bound other than 0), directly or through a
    /// typedef? A bound that does not fold counts as one.
    pub(super) fn decl_has_offset_range(&self, dt: &crate::ast::types::DataType) -> bool {
        use crate::ast::types::{DataType, PackedDimension};
        // §7.4.1: so is a packed array of a named signed type. A select of
        // one of its elements is signed, which the interpreter reads from
        // the declaration of the formal or local.
        if self
            .typedef_types
            .is_some_and(|t| signed_named_packed_elem_depth(dt, t).is_some())
        {
            return true;
        }
        let offset = |dims: &[PackedDimension]| {
            dims.iter().any(|d| match d {
                PackedDimension::Range { left, right, .. } => {
                    let c =
                        |e| crate::compiler::elaborate::const_eval_i64_with_params(e, self.params);
                    c(right) != Some(0) || c(left).is_some_and(|l| l < 0)
                }
                PackedDimension::Unsized(_) => false,
            })
        };
        let mut cur = dt;
        for _ in 0..16 {
            match cur {
                DataType::IntegerVector { dimensions, .. }
                | DataType::Implicit { dimensions, .. } => {
                    return offset(dimensions);
                }
                DataType::TypeReference {
                    name, dimensions, ..
                } => {
                    if offset(dimensions) {
                        return true;
                    }
                    match self.typedef_types.and_then(|t| t.get(&name.name.name)) {
                        Some(next) => cur = next,
                        None => return false,
                    }
                }
                _ => return false,
            }
        }
        false
    }

    /// §7.4.1, §11.5.1: does a subroutine select (`v[i]`, `v[7:4]`,
    /// `v[i +: 2]`) one of its formals, locals or its result declared with a
    /// packed range other than `[N-1:0]`? Such a select names the bits its
    /// range labels, while an inlined body's select takes the label for a
    /// raw bit position: `n[0]` of `reg [0:7] n` read bit 0. The body is not
    /// inlined then; the interpreter places the label.
    fn selects_offset_range_var(
        &self,
        ports: &[crate::ast::decl::FunctionPort],
        ret: Option<(&str, &crate::ast::types::DataType)>,
        body: &[Statement],
    ) -> bool {
        fn decls<'s>(s: &'s Statement, out: &mut Vec<(&'s str, &'s crate::ast::types::DataType)>) {
            match &s.kind {
                StatementKind::VarDecl {
                    data_type,
                    declarators,
                    ..
                } => out.extend(
                    declarators
                        .iter()
                        .filter(|d| d.dimensions.is_empty())
                        .map(|d| (d.name.name.as_str(), data_type)),
                ),
                StatementKind::SeqBlock { stmts, .. } | StatementKind::ParBlock { stmts, .. } => {
                    stmts.iter().for_each(|s| decls(s, out))
                }
                StatementKind::If {
                    then_stmt,
                    else_stmt,
                    ..
                } => {
                    decls(then_stmt, out);
                    if let Some(e) = else_stmt {
                        decls(e, out);
                    }
                }
                StatementKind::Case { items, .. } => {
                    items.iter().for_each(|it| decls(&it.stmt, out))
                }
                StatementKind::For { body, .. }
                | StatementKind::Foreach { body, .. }
                | StatementKind::While { body, .. }
                | StatementKind::DoWhile { body, .. }
                | StatementKind::Repeat { body, .. }
                | StatementKind::Forever { body } => decls(body, out),
                _ => {}
            }
        }
        let mut vars: Vec<(&str, &crate::ast::types::DataType)> = ports
            .iter()
            .filter(|p| p.dimensions.is_empty())
            .map(|p| (p.name.name.as_str(), &p.data_type))
            .chain(ret)
            .collect();
        body.iter().for_each(|s| decls(s, &mut vars));
        let names: Vec<&str> = vars
            .into_iter()
            .filter(|(_, dt)| self.decl_has_offset_range(dt))
            .map(|(n, _)| n)
            .collect();
        if names.is_empty() {
            return false;
        }
        let mut sc = super::fb_scan::FbScan::new(None);
        sc.reads_returns = true;
        for s in body {
            sc.stmt(s);
        }
        // §13.4.1: the value of a `return` is scanned too; skipping it
        // inlined `return v[0]` of `logic [0:7] v` as bit 0. A statement the
        // scan stops at leaves the rest of the body unscanned, so such a
        // body is not inlined either.
        if sc.bad.is_some() {
            return true;
        }
        // The body of an instantiated module's function names its own
        // variables instance-qualified too (`u0.n`).
        sc.names.iter().any(|(n, flags)| {
            flags & super::fb_scan::SEL != 0
                && names
                    .iter()
                    .any(|m| n == m || n.strip_suffix(m).is_some_and(|p| p.ends_with('.')))
        })
    }

    /// §7.4.1: the bounds of the one packed range of the plain vector type
    /// `dt` (`logic [0:7]`, `input [1:4]`), when both fold to values that are
    /// not negative. None for any other type.
    fn plain_vector_bounds(&self, dt: &crate::ast::types::DataType) -> Option<(i64, i64)> {
        use crate::ast::types::{DataType, PackedDimension};
        let (DataType::IntegerVector { dimensions, .. } | DataType::Implicit { dimensions, .. }) =
            dt
        else {
            return None;
        };
        let [PackedDimension::Range { left, right, .. }] = dimensions.as_slice() else {
            return None;
        };
        let c = |e| crate::compiler::elaborate::const_eval_i64_with_params(e, self.params);
        let (l, r) = (c(left)?, c(right)?);
        (l >= 0 && r >= 0).then_some((l, r))
    }

    /// §7.4.1, §11.5.1: the formals, the result type and the body (`items`)
    /// of `fd` with each vector among its formals, locals and result that
    /// is declared with a range other than `[N-1:0]` declared `[N-1:0]`
    /// instead, and every select of one rewritten from the labels of its
    /// range to bit positions. On `logic [0:7] v`, `v[i]` becomes `v[7 - i]`,
    /// `v[2:5]` becomes `v[7 - 2:7 - 5]` and `v[i +: 2]` becomes
    /// `v[7 - i -: 2]`; on `logic [8:1] v`, `v[i]` becomes `v[i - 1]`. The
    /// inlined body then selects their bits as it does those of any
    /// `[N-1:0]` vector. `qpfx` is the instance path that an instantiated
    /// module's function body names its variables under (`u0.v`).
    ///
    /// None when such a vector is used in a way not rewritten here: a range
    /// query (`$left(v)`), an assignment pattern (its keys are labels), an
    /// unpacked dimension, a statement kind not walked here, a name that
    /// could reach it under another spelling, or a name declared twice.
    fn zero_based_offset_ranges(
        &self,
        fd: &FunctionDeclaration,
        qpfx: Option<&str>,
        args: &[Expression],
        items: &[Statement],
    ) -> Option<(
        Vec<crate::ast::decl::FunctionPort>,
        crate::ast::types::DataType,
        Vec<Statement>,
    )> {
        use crate::ast::stmt::ForInit;
        use crate::ast::types::DataType;
        use crate::compiler::elaborate::{for_each_sub_expr, for_each_sub_expr_mut};
        fn locals<'s>(s: &'s Statement, out: &mut Vec<(&'s str, &'s DataType, bool)>) {
            match &s.kind {
                StatementKind::VarDecl {
                    data_type,
                    declarators,
                    ..
                } => out.extend(
                    declarators
                        .iter()
                        .map(|d| (d.name.name.as_str(), data_type, !d.dimensions.is_empty())),
                ),
                StatementKind::SeqBlock { stmts, .. } => stmts.iter().for_each(|s| locals(s, out)),
                StatementKind::If {
                    then_stmt,
                    else_stmt,
                    ..
                } => {
                    locals(then_stmt, out);
                    if let Some(e) = else_stmt {
                        locals(e, out);
                    }
                }
                StatementKind::Case { items, .. } => {
                    items.iter().for_each(|it| locals(&it.stmt, out))
                }
                StatementKind::For { init, body, .. } => {
                    for i in init {
                        if let ForInit::VarDecl {
                            data_type, name, ..
                        } = i
                        {
                            out.push((name.name.as_str(), data_type, false));
                        }
                    }
                    locals(body, out);
                }
                StatementKind::While { body, .. }
                | StatementKind::DoWhile { body, .. }
                | StatementKind::Repeat { body, .. } => locals(body, out),
                _ => {}
            }
        }
        /// Each expression and each declared type of `s`; false when `s`
        /// holds a statement kind not walked here.
        fn walk(
            s: &mut Statement,
            e: &mut dyn FnMut(&mut Expression),
            t: &mut dyn FnMut(&mut DataType),
        ) -> bool {
            match &mut s.kind {
                StatementKind::Null
                | StatementKind::Import(_)
                | StatementKind::Break
                | StatementKind::Continue
                | StatementKind::Return(None) => true,
                StatementKind::Expr(x) | StatementKind::Return(Some(x)) => {
                    e(x);
                    true
                }
                StatementKind::BlockingAssign { lvalue, rvalue } => {
                    e(lvalue);
                    e(rvalue);
                    true
                }
                StatementKind::If {
                    condition,
                    then_stmt,
                    else_stmt,
                    ..
                } => {
                    e(condition);
                    walk(then_stmt, e, t) && else_stmt.as_mut().is_none_or(|s| walk(s, e, t))
                }
                StatementKind::Case { expr, items, .. } => {
                    e(expr);
                    items.iter_mut().all(|it| {
                        it.pattern.is_none() && {
                            it.patterns.iter_mut().for_each(|p| e(p));
                            walk(&mut it.stmt, e, t)
                        }
                    })
                }
                StatementKind::For {
                    init,
                    condition,
                    step,
                    body,
                } => {
                    for i in init.iter_mut() {
                        match i {
                            ForInit::VarDecl {
                                data_type, init, ..
                            } => {
                                t(data_type);
                                e(init);
                            }
                            ForInit::Assign { lvalue, rvalue } => {
                                e(lvalue);
                                e(rvalue);
                            }
                        }
                    }
                    if let Some(c) = condition {
                        e(c);
                    }
                    step.iter_mut().for_each(|x| e(x));
                    walk(body, e, t)
                }
                StatementKind::While { condition, body }
                | StatementKind::DoWhile { body, condition } => {
                    e(condition);
                    walk(body, e, t)
                }
                StatementKind::Repeat { count, body } => {
                    e(count);
                    walk(body, e, t)
                }
                StatementKind::SeqBlock { stmts, .. } => stmts.iter_mut().all(|s| walk(s, e, t)),
                StatementKind::VarDecl {
                    data_type,
                    declarators,
                    ..
                } => {
                    t(data_type);
                    for d in declarators.iter_mut() {
                        if let Some(x) = &mut d.init {
                            e(x);
                        }
                    }
                    true
                }
                _ => false,
            }
        }
        // §11.6.1: the width of `x` as its own operands make it, counting
        // a name or operand of unknown width as 0.
        fn own_width(x: &Expression, w: &dyn Fn(&HierarchicalIdentifier) -> u32) -> u32 {
            use crate::ast::expr::{NumberLiteral, UnaryOp};
            match &x.kind {
                ExprKind::Paren(i) => own_width(i, w),
                ExprKind::Number(n) => match &**n {
                    NumberLiteral::Integer { size, .. } => size.unwrap_or(32),
                    _ => 0,
                },
                ExprKind::Ident(h) => w(h),
                ExprKind::Unary {
                    op: UnaryOp::Minus | UnaryOp::Plus | UnaryOp::BitNot,
                    operand,
                } => own_width(operand, w),
                ExprKind::Binary { op, left, right } => match op {
                    BinaryOp::Add
                    | BinaryOp::Sub
                    | BinaryOp::Mul
                    | BinaryOp::Div
                    | BinaryOp::Mod
                    | BinaryOp::BitAnd
                    | BinaryOp::BitOr
                    | BinaryOp::BitXor
                    | BinaryOp::BitXnor => own_width(left, w).max(own_width(right, w)),
                    BinaryOp::Power
                    | BinaryOp::ShiftLeft
                    | BinaryOp::ShiftRight
                    | BinaryOp::ArithShiftLeft
                    | BinaryOp::ArithShiftRight => own_width(left, w),
                    _ => 1,
                },
                ExprKind::Conditional {
                    then_expr,
                    else_expr,
                    ..
                } => own_width(then_expr, w).max(own_width(else_expr, w)),
                ExprKind::SystemCall(c) if c.name == "$clog2" => 32,
                _ => 0,
            }
        }
        // §11.6.1: whether the index `x` keeps its value as the operand of
        // the `r - x` it is rewritten to, whose unsized `r` widens its
        // context to 32 bits: a name, a literal, a select, a call or an
        // operator with a 1-bit result does, and any other operator when it
        // is 32 bits wide or more on its own (`t % 8` on an `integer t`).
        // `P + 3'd1` on a 3-bit `P` of 7 is 0 as an index, and 8 at 32 bits.
        fn keeps_value(x: &Expression, w: &dyn Fn(&HierarchicalIdentifier) -> u32) -> bool {
            use crate::ast::expr::UnaryOp;
            match &x.kind {
                ExprKind::Paren(i) => keeps_value(i, w),
                ExprKind::Unary {
                    op: UnaryOp::Minus | UnaryOp::Plus | UnaryOp::BitNot,
                    ..
                }
                | ExprKind::Conditional { .. } => own_width(x, w) >= 32,
                ExprKind::Binary { op, .. } => {
                    !matches!(
                        op,
                        BinaryOp::Add
                            | BinaryOp::Sub
                            | BinaryOp::Mul
                            | BinaryOp::Div
                            | BinaryOp::Mod
                            | BinaryOp::BitAnd
                            | BinaryOp::BitOr
                            | BinaryOp::BitXor
                            | BinaryOp::BitXnor
                            | BinaryOp::Power
                            | BinaryOp::ShiftLeft
                            | BinaryOp::ShiftRight
                            | BinaryOp::ArithShiftLeft
                            | BinaryOp::ArithShiftRight
                    ) || own_width(x, w) >= 32
                }
                ExprKind::SystemCall(c) => {
                    !matches!(c.name.as_str(), "$signed" | "$unsigned")
                }
                _ => true,
            }
        }
        // The declared width of a formal, local or result: 0 when unknown.
        let type_width = |dt: &DataType| -> u32 {
            use crate::ast::types::{IntegerAtomType, PackedDimension};
            match dt {
                DataType::IntegerAtom { kind, .. } => match kind {
                    IntegerAtomType::Byte => 8,
                    IntegerAtomType::ShortInt => 16,
                    IntegerAtomType::Int | IntegerAtomType::Integer => 32,
                    IntegerAtomType::LongInt | IntegerAtomType::Time => 64,
                },
                DataType::IntegerVector { dimensions, .. }
                | DataType::Implicit { dimensions, .. } => {
                    let c =
                        |e| crate::compiler::elaborate::const_eval_i64_with_params(e, self.params);
                    let mut w = 1u64;
                    for d in dimensions {
                        let PackedDimension::Range { left, right, .. } = d else {
                            return 0;
                        };
                        let (Some(l), Some(r)) = (c(left), c(right)) else {
                            return 0;
                        };
                        w = w.saturating_mul(l.abs_diff(r) + 1);
                    }
                    u32::try_from(w).unwrap_or(u32::MAX)
                }
                _ => 0,
            }
        };
        let mut widths: HashMap<String, u32> = HashMap::default();
        // Every name the body declares, with the range of each to rebase.
        let mut declared: Vec<(&str, Option<(i64, i64)>)> = Vec::new();
        let range_of = |dt: &DataType| -> Option<Option<(i64, i64)>> {
            if !self.decl_has_offset_range(dt) {
                return Some(None);
            }
            self.plain_vector_bounds(dt).map(Some)
        };
        for (i, p) in fd.ports.iter().enumerate() {
            let range = range_of(Self::port_effective_type(&fd.ports, i))?;
            // An assignment pattern actual is built by the formal's labels.
            if range.is_some()
                && (!p.dimensions.is_empty()
                    || args.get(i).is_some_and(|a| {
                        let mut a = a;
                        while let ExprKind::Paren(x) = &a.kind {
                            a = &**x;
                        }
                        matches!(a.kind, ExprKind::AssignmentPattern(_))
                    }))
            {
                return None;
            }
            declared.push((p.name.name.as_str(), range));
            let w = type_width(Self::port_effective_type(&fd.ports, i));
            widths.insert(p.name.name.clone(), w);
        }
        declared.push((fd.name.name.name.as_str(), range_of(&fd.return_type)?));
        widths.insert(fd.name.name.name.clone(), type_width(&fd.return_type));
        let mut decls = Vec::new();
        items.iter().for_each(|s| locals(s, &mut decls));
        for (n, dt, unpacked) in decls {
            let range = range_of(dt)?;
            if range.is_some() && unpacked {
                return None;
            }
            declared.push((n, range));
            widths.insert(n.to_string(), if unpacked { 0 } else { type_width(dt) });
        }
        if let Some(q) = qpfx {
            let spelled: Vec<_> = widths
                .iter()
                .map(|(n, &w)| (format!("{q}.{n}"), w))
                .collect();
            widths.extend(spelled);
        }
        // The width of a name an index uses: a variable of the body, else a
        // parameter; 0 when neither is known.
        let name_width = |h: &HierarchicalIdentifier| -> u32 {
            if h.root.is_none() && h.path.len() == 1 && h.path[0].selects.is_empty() {
                if let Some(&w) = widths.get(h.path[0].name.name.as_str()) {
                    return w;
                }
            }
            self.lookup_param_value(h).map_or(0, |v| v.width)
        };
        let mut seen = HashSet::default();
        if !declared.iter().all(|(n, _)| seen.insert(*n)) {
            return None;
        }
        let leaves: HashSet<&str> = declared
            .iter()
            .filter(|(_, r)| r.is_some())
            .map(|(n, _)| *n)
            .collect();
        let mut vars: HashMap<String, (i64, i64)> = HashMap::default();
        for (n, r) in declared.iter().filter_map(|(n, r)| r.map(|r| (n, r))) {
            if let Some(q) = qpfx {
                vars.insert(format!("{q}.{n}"), r);
            }
            vars.insert(n.to_string(), r);
        }
        // Does `h` end in the name of a vector being rebased, however spelled?
        let names_one = |h: &HierarchicalIdentifier| -> bool {
            h.path.last().is_some_and(|seg| {
                let n = seg.name.name.as_str();
                leaves.contains(n.rsplit('.').next().unwrap_or(n))
            })
        };
        // The range of the vector `h` names exactly, without selects.
        let var_named = |h: &HierarchicalIdentifier| -> Option<(i64, i64)> {
            if h.root.is_some() || h.path.len() != 1 || !h.path[0].selects.is_empty() {
                return None;
            }
            vars.get(h.path[0].name.name.as_str()).copied()
        };
        let var_of = |x: &Expression| -> Option<(i64, i64)> {
            match &x.kind {
                ExprKind::Ident(h) => var_named(h),
                _ => None,
            }
        };
        // A select of such a vector in parentheses, `(v)[i]`.
        let wraps_one = |x: &Expression| {
            let mut x = x;
            let mut parens = false;
            while let ExprKind::Paren(i) = &x.kind {
                x = &**i;
                parens = true;
            }
            parens && matches!(&x.kind, ExprKind::Ident(h) if names_one(h))
        };
        let span = fd.span;
        let lit = |v: i64| {
            Expression::new(
                ExprKind::Number(Box::new(crate::ast::expr::NumberLiteral::Integer {
                    size: None,
                    signed: true,
                    base: crate::ast::expr::NumberBase::Decimal,
                    value: v.to_string(),
                    cached_val: crate::ast::cache::LiteralCache::new(None),
                })),
                span,
            )
        };
        // Label `x` of range `(l, r)` as a bit position: `r - x` on an
        // ascending range, `x - r` on a descending one.
        let to_bit = |(l, r): (i64, i64), x: &mut Box<Expression>| -> Expression {
            let x = std::mem::replace(&mut **x, Expression::new(ExprKind::Empty, span));
            let (left, right) = if l < r { (lit(r), x) } else { (x, lit(r)) };
            Expression::new(
                ExprKind::Binary {
                    op: BinaryOp::Sub,
                    left: Box::new(left),
                    right: Box::new(right),
                },
                span,
            )
        };
        // §11.5.1, §11.6.1: a label or bound that names only parameters is
        // folded at its own width and sign (`fold_self_index`, as the
        // compiled select folds one) and replaced by its bit position:
        // `a[3'sb111]` on `[0:7]` is label -1, outside the range, and
        // `a[2'd3 + 2'd2]` label 1. One that does not fold that way (with an
        // x bit, say) keeps the interpreter. A formal or local shadows a
        // parameter of its name.
        let constant = |e: &Expression| {
            let mut c = true;
            for_each_sub_expr(e, &mut |y| {
                if let ExprKind::Ident(h) = &y.kind {
                    c &= !(h.root.is_none()
                        && h.path.len() == 1
                        && widths.contains_key(h.path[0].name.name.as_str()))
                        && self.lookup_param_value(h).is_some();
                }
            });
            c
        };
        let fold = |e: &Expression| {
            constant(e)
                .then(|| self.fold_self_index(e))
                .flatten()
                .and_then(|v| i64::try_from(v).ok())
        };
        // §11.5.1. Prove the full indexed part stays inside the vector.
        // For example, 1 + 8*k ranges from 1 to 25 for an unsigned
        // two-bit k. Do not widen a narrow operation or assume no wrap.
        fn bounds(
            e: &Expression,
            leaf: &dyn Fn(&Expression) -> Option<(i64, i64)>,
        ) -> Option<(i64, i64)> {
            match &e.kind {
                ExprKind::Paren(x) => bounds(x, leaf),
                ExprKind::Binary { op, left, right } => {
                    let (a, b) = bounds(left, leaf)?;
                    let (c, d) = bounds(right, leaf)?;
                    match op {
                        BinaryOp::Add => Some((a.checked_add(c)?, b.checked_add(d)?)),
                        BinaryOp::Mul => Some((a.checked_mul(c)?, b.checked_mul(d)?)),
                        _ => None,
                    }
                }
                _ => leaf(e),
            }
        }
        let label_bounds = |e: &Expression| {
            let (lo, hi) = bounds(e, &|v| match &v.kind {
                ExprKind::Number(_) => {
                    let k = fold(v)?;
                    (k >= 0).then_some((k, k))
                }
                ExprKind::Ident(h) if h.root.is_none() && h.path.len() == 1
                    && h.path[0].selects.is_empty() => {
                    let i = fd.ports.iter().position(|p| p.name.name == h.path[0].name.name)?;
                    let dt = Self::port_effective_type(&fd.ports, i);
                    let w = name_width(h);
                    ((1..32).contains(&w) && self.decl_signedness(dt, None) == Some(false)
                        && fd.ports[i].dimensions.is_empty())
                        .then(|| (0, (1i64 << w) - 1))
                }
                _ => None,
            })?;
            (hi <= i32::MAX as i64 && keeps_value(e, &name_width)).then_some((lo, hi))
        };
        // The bit position of label `x` inside range `(l, r)`.
        let bit = |(l, r): (i64, i64), x: i64| if l < r { r - x } else { x - r };
        let mut ok = true;
        let (mut named, mut visited) = (0usize, 0usize);
        let mut on_expr = |e: &mut Expression| {
            // Count the names first by the walk that also enters the
            // selects of a hierarchical name; the rewrite below must meet
            // every one of them.
            for_each_sub_expr(e, &mut |x| match &x.kind {
                ExprKind::Ident(h) if names_one(h) => named += 1,
                ExprKind::SystemCall(c)
                    if matches!(
                        c.name.as_str(),
                        "$left" | "$right" | "$low" | "$high" | "$increment" | "$dimensions"
                    ) =>
                {
                    ok = false
                }
                ExprKind::AssignmentPattern(_) => ok = false,
                _ => {}
            });
            for_each_sub_expr_mut(e, &mut |x| match &mut x.kind {
                ExprKind::Ident(h) if names_one(h) => {
                    visited += 1;
                    ok &= var_named(h).is_some();
                }
                ExprKind::Index { expr, index } => match var_of(&**expr) {
                    Some(r) => match fold(&**index) {
                        // A constant label outside the range keeps the
                        // interpreter too.
                        Some(i) if r.0.min(r.1) <= i && i <= r.0.max(r.1) => {
                            **index = lit(bit(r, i));
                        }
                        Some(_) => ok = false,
                        None => {
                            ok &= keeps_value(index, &name_width) && !constant(&**index);
                            **index = to_bit(r, index);
                        }
                    },
                    None => ok &= !wraps_one(&**expr),
                },
                ExprKind::RangeSelect(sel) => {
                    let (expr, kind) = (&sel.expr, &mut sel.kind);
                    let (left, right) = (&mut sel.left, &mut sel.right);
                    let Some(r) = var_of(&**expr) else {
                        ok &= !wraps_one(&**expr);
                        return;
                    };
                    let ascending = r.0 < r.1;
                    let inside =
                        |a: i64, b: i64| r.0.min(r.1) <= a.min(b) && a.max(b) <= r.0.max(r.1);
                    // §11.5.1: a constant part-select runs the way its range
                    // is declared. Only rebase proven in-range selects.
                    // A store through one with a
                    // run-time base wrote nothing when part of it lay outside
                    // (`g[k +: 2]` with `k` 0 on `[8:1]` left label 1).
                    let base = fold(left);
                    let width = fold(right);
                    if base.is_none() && *kind != RangeKind::Constant
                        && let Some(w) = width.filter(|w| *w > 0)
                        && let Some((lo, hi)) = label_bounds(left)
                    {
                        let up = *kind == RangeKind::IndexedUp;
                        if (up && inside(lo, hi.saturating_add(w - 1)))
                            || (!up && inside(lo.saturating_sub(w - 1), hi))
                        {
                            **left = to_bit(r, left);
                            if ascending {
                                *kind = if up { RangeKind::IndexedDown } else { RangeKind::IndexedUp };
                            }
                            return;
                        }
                    }
                    let lsb = match (*kind, base, width) {
                        (RangeKind::Constant, Some(a), Some(b))
                            if (if ascending { a <= b } else { a >= b }) && inside(a, b) =>
                        {
                            **right = lit(bit(r, b));
                            Some(a)
                        }
                        (RangeKind::IndexedUp, Some(b), Some(w))
                            if w > 0 && inside(b, b.saturating_add(w - 1)) =>
                        {
                            Some(b)
                        }
                        (RangeKind::IndexedDown, Some(b), Some(w))
                            if w > 0 && inside(b.saturating_sub(w - 1), b) =>
                        {
                            Some(b)
                        }
                        _ => None,
                    };
                    let Some(a) = lsb else {
                        ok = false;
                        return;
                    };
                    if *kind != RangeKind::Constant && ascending {
                        // Labels rising from the base are falling bits.
                        *kind = match *kind {
                            RangeKind::IndexedUp => RangeKind::IndexedDown,
                            _ => RangeKind::IndexedUp,
                        };
                    }
                    **left = lit(bit(r, a));
                }
                _ => {}
            });
        };
        let mut typed = true;
        let mut on_type = |dt: &mut DataType| {
            if !self.decl_has_offset_range(dt) {
                return;
            }
            match self.plain_vector_bounds(dt) {
                Some(r) => *dt = Self::zero_based_vector(dt, r),
                None => typed = false,
            }
        };
        let mut body = items.to_vec();
        let walked = body.iter_mut().all(|s| walk(s, &mut on_expr, &mut on_type));
        if !walked || !typed || !ok || named != visited {
            return None;
        }
        let mut ports = fd.ports.clone();
        for p in &mut ports {
            if self.decl_has_offset_range(&p.data_type) {
                let r = self.plain_vector_bounds(&p.data_type)?;
                p.data_type = Self::zero_based_vector(&p.data_type, r);
            }
        }
        let ret = match range_of(&fd.return_type)? {
            Some(r) => Self::zero_based_vector(&fd.return_type, r),
            None => fd.return_type.clone(),
        };
        Some((ports, ret, body))
    }

    /// `dt`, a plain vector type with the one range `(l, r)`, declared
    /// `[N-1:0]` instead.
    fn zero_based_vector(
        dt: &crate::ast::types::DataType,
        (l, r): (i64, i64),
    ) -> crate::ast::types::DataType {
        use crate::ast::types::{DataType, PackedDimension};
        let mut out = dt.clone();
        if let DataType::IntegerVector { dimensions, .. } | DataType::Implicit { dimensions, .. } =
            &mut out
            && let [PackedDimension::Range { left, right, .. }] = dimensions.as_mut_slice()
        {
            let lit = |v: u64, e: &Expression| {
                Expression::new(
                    ExprKind::Number(Box::new(crate::ast::expr::NumberLiteral::Integer {
                        size: None,
                        signed: true,
                        base: crate::ast::expr::NumberBase::Decimal,
                        value: v.to_string(),
                        cached_val: crate::ast::cache::LiteralCache::new(None),
                    })),
                    e.span,
                )
            };
            **left = lit(l.abs_diff(r), left);
            **right = lit(0, right);
        }
        out
    }

    pub(super) fn stmt_is_blocking(stmt: &Statement) -> bool {
        match &stmt.kind {
            StatementKind::TimingControl { .. } => true,
            StatementKind::Wait { .. } => true,
            StatementKind::Forever { .. } => true,
            StatementKind::SeqBlock { stmts, .. } | StatementKind::ParBlock { stmts, .. } => {
                stmts.iter().any(Self::stmt_is_blocking)
            }
            StatementKind::If {
                then_stmt,
                else_stmt,
                ..
            } => {
                Self::stmt_is_blocking(then_stmt)
                    || else_stmt
                        .as_ref()
                        .is_some_and(|e| Self::stmt_is_blocking(e))
            }
            StatementKind::For { body, .. } | StatementKind::While { body, .. } => {
                Self::stmt_is_blocking(body)
            }
            _ => false,
        }
    }

    /// §12.7: `stmt_is_blocking`, also through `repeat` and `do`-`while`
    /// loops and case arms: `for (...) begin n = t[r]; repeat (n) #d ...;
    /// end` suspends. The process-FSM `for` gate asks this, so such a loop
    /// with an `int` loop variable compiles (it bailed `For_init_vardecl`);
    /// the unrolling paths keep `stmt_is_blocking`.
    pub(super) fn stmt_holds_wait(stmt: &Statement) -> bool {
        match &stmt.kind {
            StatementKind::SeqBlock { stmts, .. } | StatementKind::ParBlock { stmts, .. } => {
                stmts.iter().any(Self::stmt_holds_wait)
            }
            StatementKind::If {
                then_stmt,
                else_stmt,
                ..
            } => {
                Self::stmt_holds_wait(then_stmt)
                    || else_stmt.as_ref().is_some_and(|e| Self::stmt_holds_wait(e))
            }
            StatementKind::For { body, .. }
            | StatementKind::While { body, .. }
            | StatementKind::DoWhile { body, .. }
            | StatementKind::Repeat { body, .. } => Self::stmt_holds_wait(body),
            StatementKind::Case { items, .. } => {
                items.iter().any(|it| Self::stmt_holds_wait(&it.stmt))
            }
            _ => Self::stmt_is_blocking(stmt),
        }
    }

    /// §9.4.2: does `stmt` suspend on something other than a `#` delay — an
    /// event control (`@`, including the intra-assignment `lhs = @(e) rhs`
    /// form), a `wait`, or a `wait fork`? The process-FSM For gate admits a
    /// suspending body only when this answers false: a body that suspends on
    /// `@` or `wait` keeps the loop on the AST path, where the interpreter's
    /// vectorized collapses (packed fill/copy, fused array NBA) fire — a
    /// compiled loop bypasses them (the packed-matrix workload's fill
    /// counter) — and an `@` on an array element inside a compiled loop
    /// diverges from the element-event semantics of §9.4.2
    /// (`large_array_element_events`).
    pub(super) fn stmt_suspends_beyond_delay(stmt: &Statement) -> bool {
        match &stmt.kind {
            StatementKind::TimingControl { control, stmt } => {
                matches!(control, crate::ast::stmt::TimingControl::Event(_))
                    || Self::stmt_suspends_beyond_delay(stmt)
            }
            // §9.4.5 `lhs = wait(e) rhs` waits like a `wait` statement.
            StatementKind::BlockingAssign { rvalue, .. } => matches!(
                &rvalue.kind,
                ExprKind::SystemCall(__z)
                    if matches!(
                        &**__z,
                        SystemCallData { name, .. }
                            if name == crate::intra_delay::INTRA_EVENT_MARKER
                                || name == crate::intra_delay::INTRA_EVENT_LIST_MARKER
                    )
            ),
            StatementKind::Wait { .. } | StatementKind::WaitFork => true,
            StatementKind::SeqBlock { stmts, .. } | StatementKind::ParBlock { stmts, .. } => {
                stmts.iter().any(Self::stmt_suspends_beyond_delay)
            }
            StatementKind::If {
                then_stmt,
                else_stmt,
                ..
            } => {
                Self::stmt_suspends_beyond_delay(then_stmt)
                    || else_stmt
                        .as_ref()
                        .is_some_and(|e| Self::stmt_suspends_beyond_delay(e))
            }
            StatementKind::Case { items, .. } => items
                .iter()
                .any(|it| Self::stmt_suspends_beyond_delay(&it.stmt)),
            StatementKind::For { body, .. }
            | StatementKind::While { body, .. }
            | StatementKind::DoWhile { body, .. }
            | StatementKind::Repeat { body, .. }
            | StatementKind::Forever { body }
            | StatementKind::Foreach { body, .. } => Self::stmt_suspends_beyond_delay(body),
            _ => false,
        }
    }

    /// §26.3: the function-table key a BARE call names from the body being
    /// compiled. The inlined body of a package subroutine resolves it as
    /// `inlined_body_callee` does. In free-function mode under
    /// `__free_fn__<pkg>` a name declared in several scopes resolves in that
    /// package first, which the table keeps as `pkg::name` (the bare key holds
    /// whichever declaration registered last). A contested name the package
    /// does not declare itself, or one met there inside an inlined callee of
    /// unknown package, returns `None` so the body stays on the interpreter,
    /// which resolves it at run time. Uncontested names and every other
    /// compile mode keep the bare key.
    pub(super) fn scoped_callee_name(&self, bare: String) -> Option<String> {
        if bare.contains("::") {
            return Some(bare);
        }
        if matches!(self.inline_pkg_stack.last(), Some(Some(_))) {
            return self.inlined_body_callee(bare);
        }
        if self.inline_pkg_stack.is_empty() && let Some((pkg, _)) = &self.method_pkg {
            return self.pkg_body_callee(pkg, bare);
        }
        let free_fn_pkg = self
            .method_class
            .as_deref()
            .and_then(|c| c.strip_prefix("__free_fn__"))
            .filter(|p| self.free_function_mode && !p.is_empty());
        let Some(pkg) = free_fn_pkg else {
            return Some(bare);
        };
        let Some(f) = self.functions else {
            return Some(bare);
        };
        let suffix = format!("::{bare}");
        if !f.keys().any(|k| k.ends_with(suffix.as_str())) {
            return Some(bare);
        }
        if !self.inlining_stack.is_empty() {
            return None;
        }
        let qualified = format!("{pkg}{suffix}");
        if f.contains_key(&qualified) {
            return Some(qualified);
        }
        // §26.3: a name the package does not declare binds to the one it
        // imports, as in the body of an inlined package subroutine.
        self.pkg_body_callee(pkg, bare)
    }

    /// §26.3: the table key of a function or task that the inlined body of a
    /// package subroutine calls by its bare name: the package's own
    /// declaration, else one it imports, ahead of the calling module's.
    /// `None` when another package declares the name and this one does not
    /// import it: the call stays on the interpreter. Outside such a body, the
    /// bare key.
    fn inlined_body_callee(&self, bare: String) -> Option<String> {
        match self.inline_pkg_stack.last() {
            Some(Some(pkg)) => self.pkg_body_callee(pkg, bare),
            None if self.method_pkg.is_some() => self.scoped_callee_name(bare),
            _ => Some(bare),
        }
    }

    /// `inlined_body_callee` in the body of a subroutine that `pkg` declares.
    pub(super) fn pkg_body_callee(&self, pkg: &str, bare: String) -> Option<String> {
        let declared = |key: &str| {
            self.functions.is_some_and(|f| f.contains_key(key))
                || self.tasks.is_some_and(|t| t.contains_key(key))
        };
        let own = format!("{pkg}::{bare}");
        if declared(&own) {
            return Some(own);
        }
        if let Some(key) = self
            .pkg_imports.or(self.method_pkg_imports)
            .and_then(|all| super::package_subroutine_key(all, declared, pkg, &bare))
        {
            return Some(key);
        }
        let elsewhere = self
            .pkg_callee_owners
            .is_some_and(|owners| owners.contains_key(&bare));
        (!elsewhere).then_some(bare)
    }

    /// §26.3: the function-table key of `P::name(...)`, which arrives as
    /// `Ident([P, name])` like a call through a handle or an instance. Only
    /// when `P` names no local, signal or `P.name` instance subroutine. Not in
    /// a class method, whose class members would capture the inlined body's
    /// bare names.
    pub(super) fn package_callee_name(&self, pkg: &str, name: &str) -> Option<String> {
        let functions = self.functions?;
        if (self.method_mode && !self.free_function_mode)
            || self.local_var_regs.contains_key(pkg)
            || self.local_array_regs.contains_key(pkg)
            || self.local_var_array.contains_key(pkg)
            || self.method_handle_names.contains(pkg)
            || self.lookup_signal_id_by_name(pkg).is_some()
            || functions.contains_key(&format!("{pkg}.{name}"))
        {
            return None;
        }
        let key = format!("{pkg}::{name}");
        functions.contains_key(&key).then_some(key)
    }

    /// §26.3: `package_callee_name` for a task or void function that `h`
    /// enables as a statement. Not in a class method, like there.
    pub(super) fn package_task_name(&self, h: &HierarchicalIdentifier) -> Option<String> {
        let [pkg, name] = h.path.as_slice() else {
            return None;
        };
        if self.method_mode
            || h.root.is_some()
            || !pkg.selects.is_empty()
            || !name.selects.is_empty()
        {
            return None;
        }
        let (pkg, name) = (pkg.name.name.as_str(), name.name.name.as_str());
        let has = |key: &str| {
            self.tasks.is_some_and(|t| t.contains_key(key))
                || self.functions.is_some_and(|f| f.contains_key(key))
        };
        let key = format!("{pkg}::{name}");
        (has(&key)
            && !has(&format!("{pkg}.{name}"))
            && !self.local_var_regs.contains_key(pkg)
            && self.lookup_signal_id_by_name(pkg).is_none())
        .then_some(key)
    }

    /// §26.3: a package subroutine's body names nothing of the instance that
    /// calls it, so while it is inlined bare names do not take the caller's
    /// instance scope: a package variable hoisted bare (`lim`) must not
    /// become the calling instance's own `u.lim`. Returns the caller's hint
    /// for `leave_pkg_callee_scope`.
    fn enter_pkg_callee_scope(&mut self, pkg_callee: bool) -> Option<Option<String>> {
        if !pkg_callee || self.scope_hint.is_none() {
            return None;
        }
        let saved = self.scope_hint.clone();
        self.set_scope_hint(None);
        Some(saved)
    }

    fn leave_pkg_callee_scope(&mut self, saved: Option<Option<String>>) {
        if let Some(hint) = saved {
            self.set_scope_hint(hint);
        }
    }

    pub(super) fn resolve_sra_callee(&self, func: &Expression) -> Option<String> {
        let name = match &func.kind {
            ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
                Some(h.path[0].name.name.clone())
            }
            ExprKind::Ident(h)
                if h.root.is_none()
                    && h.path.len() == 2
                    && h.path.iter().all(|s| s.selects.is_empty()) =>
            {
                self.package_callee_name(&h.path[0].name.name, &h.path[1].name.name)
            }
            _ => None,
        }?;
        self.scoped_callee_name(name)
    }

    fn unpacked_struct_scalar_members(
        &self,
        dt: &crate::ast::types::DataType,
        scope: Option<&str>,
        prefix: &str,
        depth: u32,
        out: &mut super::struct_sra::Members,
    ) -> Option<()> {
        use crate::ast::types::{DataType, StructUnionKind};
        if depth >= 8 {
            return None;
        }
        let DataType::Struct(su) = self.resolved_decl_type(dt, scope) else {
            return None;
        };
        if su.packed || !matches!(su.kind, StructUnionKind::Struct) {
            return None;
        }
        for m in &su.members {
            let member_resolved = self.resolved_decl_type(&m.data_type, scope);
            let is_nested_unpacked = matches!(
                &member_resolved,
                DataType::Struct(inner)
                    if !inner.packed && matches!(inner.kind, StructUnionKind::Struct)
            );
            let scalar = !matches!(&member_resolved, DataType::Struct(_))
                && (self.decl_is_real(&m.data_type, scope)
                    || (1..=64).contains(&self.decl_width_in(&m.data_type, scope)));
            for d in &m.declarators {
                // §7.2.2: member default initializers keep the AST path.
                if !d.dimensions.is_empty() || d.init.is_some() {
                    return None;
                }
                let path = if prefix.is_empty() {
                    d.name.name.clone()
                } else {
                    format!("{prefix}.{}", d.name.name)
                };
                if is_nested_unpacked {
                    self.unpacked_struct_scalar_members(&m.data_type, scope, &path, depth + 1, out)?;
                } else if scalar {
                    out.push((path, m.data_type.clone()));
                } else {
                    return None;
                }
            }
        }
        (!out.is_empty()).then_some(())
    }

    pub(super) fn sra_struct_members_of(
        &self,
        dt: &crate::ast::types::DataType,
        scope: Option<&str>,
    ) -> Option<super::struct_sra::Members> {
        let mut out = Vec::new();
        self.unpacked_struct_scalar_members(dt, scope, "", 0, &mut out)?;
        Some(out)
    }

    fn sra_replication_allowed(&self, ms: &super::struct_sra::Members, scope: Option<&str>) -> bool {
        use crate::ast::types::DataType;
        !ms.iter().any(|(_, dt)| {
            let DataType::TypeReference { name, .. } = dt else {
                return false;
            };
            self.typedef_unpacked_dims.is_some_and(|dims| {
                self.typedef_entry(dims, name, scope)
                    .is_some_and(|(_, d)| !d.is_empty())
            })
        })
    }

    /// `f(args).m` for a pure `f` returning an unpacked struct of scalars:
    /// inline the scalarized function for member `m` (`struct_sra`). None
    /// leaves the emitted code and the bail reason as they were.
    pub(super) fn compile_struct_member_call(
        &mut self,
        func: &Expression,
        args: &[Expression],
        member: &str,
    ) -> Option<RegId> {
        let name = self.resolve_sra_callee(func)?;
        let fd_ref = self.functions?.get(&name)?;
        let mut owned_fd;
        let fd = if let Some(items) = self.materialize_deferred_fn(&name, fd_ref) {
            owned_fd = fd_ref.clone();
            owned_fd.items = items;
            &owned_fd
        } else {
            fd_ref
        };
        let scope = Some(name.as_str());
        let (sfd, sargs) = super::struct_sra::scalarize_member_call(
            fd,
            args,
            member,
            &|dt| self.sra_struct_members_of(dt, scope),
            &|ms| self.sra_replication_allowed(ms, scope),
        )?;
        let start = self.insns.len();
        let next = self.next_reg;
        let saved_reason = self.bail_reason;
        self.struct_call_fd = Some(sfd);
        let r = self.compile_pure_call(func, &sargs);
        self.struct_call_fd = None;
        if r.is_none() {
            self.truncate_insns(start);
            self.next_reg = next;
            self.bail_reason = saved_reason;
        }
        r
    }

    /// `e` is a call to a pure function returning an unpacked struct.
    fn is_pure_struct_call(&self, e: &Expression) -> bool {
        let ExprKind::Call(c) = &e.kind else {
            return false;
        };
        let Some(cn) = self.resolve_sra_callee(&c.func) else {
            return false;
        };
        let Some(cfd) = self.functions.and_then(|f| f.get(&cn)) else {
            return false;
        };
        self.sra_struct_members_of(&cfd.return_type, Some(cn.as_str()))
            .is_some()
            && self.fn_is_pure_in(cfd, &cn)
    }

    /// Inline `f(args)` when `f` returns a scalar and takes or declares
    /// unpacked structs of scalar members: the scalarized stand-in reads
    /// `e__V` where the body read `e.V` (§7.2, §13.5). An actual that is a
    /// call to a pure function returning the struct is passed as one member
    /// select per member, each of which inlines through
    /// `compile_struct_member_call`.
    pub(super) fn compile_struct_scalar_call(
        &mut self,
        func: &Expression,
        args: &[Expression],
    ) -> Option<RegId> {
        let name = self.resolve_sra_callee(func)?;
        let fd_ref = self.functions?.get(&name)?;
        let mut owned_fd;
        let fd = if let Some(items) = self.materialize_deferred_fn(&name, fd_ref) {
            owned_fd = fd_ref.clone();
            owned_fd.items = items;
            &owned_fd
        } else {
            fd_ref
        };
        let scope = Some(name.as_str());
        let (sfd, sargs) = super::struct_sra::scalarize_scalar_call(
            fd,
            args,
            &|dt| self.sra_struct_members_of(dt, scope),
            &|ms| self.sra_replication_allowed(ms, scope),
            &|e| self.is_pure_struct_call(e),
        )?;
        let start = self.insns.len();
        let next = self.next_reg;
        let saved_reason = self.bail_reason;
        self.struct_call_fd = Some(sfd);
        let r = self.compile_pure_call(func, &sargs);
        self.struct_call_fd = None;
        if r.is_none() {
            self.truncate_insns(start);
            self.next_reg = next;
            self.bail_reason = saved_reason;
        }
        r
    }

    /// §7.6, §13.5: an input array formal receives a copy of its actual.
    /// Where the actual of an unsized (`[]`) input formal names a whole
    /// fixed-size unpacked array of at most 32 elements -- a module array, or
    /// an array formal of an enclosing inlined call -- spell that copy as the
    /// ordered pattern of its elements, left to right as declared (§7.6),
    /// which is the actual the unsized-formal binding takes. The callee then
    /// binds the elements as registers instead of the call leaving the
    /// compiled path. None when no actual changes.
    pub(super) fn expand_array_actuals(
        &self,
        ports: &[crate::ast::decl::FunctionPort],
        args: &[Expression],
    ) -> Option<Vec<Expression>> {
        use crate::ast::expr::AssignmentPatternItem;
        use crate::ast::types::UnpackedDimension;
        if ports.len() != args.len() {
            return None;
        }
        let mut out: Option<Vec<Expression>> = None;
        for (i, (p, a)) in ports.iter().zip(args).enumerate() {
            if !matches!(p.dimensions.as_slice(), [UnpackedDimension::Unsized(_)])
                || !matches!(p.direction, PortDirection::Input)
            {
                continue;
            }
            let ExprKind::Ident(h) = &a.kind else {
                continue;
            };
            if h.root.is_some() || h.path.len() != 1 || !h.path[0].selects.is_empty() {
                continue;
            }
            let name = h.path[0].name.name.as_str();
            let indices: Vec<i64> = if let Some(ab) = self.local_var_array.get(name) {
                // A register-bound array (an inlined array formal or a fixed
                // local): its registers hold elements lo, lo+1, ...
                let ix = (0..ab.regs.len() as i64).map(|k| ab.lo + k);
                if ab.descending {
                    ix.rev().collect()
                } else {
                    ix.collect()
                }
            } else {
                let scoped = self.scope_hint.as_deref().map(|sc| format!("{sc}.{name}"));
                let key = if self.arrays.contains_key(name) {
                    name.to_string()
                } else if let Some(k) = scoped.filter(|k| self.arrays.contains_key(k.as_str())) {
                    k
                } else {
                    continue;
                };
                if self.is_dynamic_collection(&key) {
                    continue;
                }
                let &(lo, hi, _) = self.arrays.get(key.as_str())?;
                if hi < lo {
                    continue;
                }
                let descending = self
                    .descending_arrays
                    .is_some_and(|d| d.contains(key.as_str()));
                if descending {
                    (lo..=hi).rev().collect()
                } else {
                    (lo..=hi).collect()
                }
            };
            if indices.is_empty() || indices.len() > 32 {
                continue;
            }
            let items: Vec<AssignmentPatternItem> = indices
                .into_iter()
                .map(|ix| {
                    AssignmentPatternItem::Ordered(Expression::new(
                        ExprKind::Index {
                            expr: Box::new(a.clone()),
                            index: Box::new(Self::array_actual_index(ix, a.span)),
                        },
                        a.span,
                    ))
                })
                .collect();
            out.get_or_insert_with(|| args.to_vec())[i] =
                Expression::new(ExprKind::AssignmentPattern(items), a.span);
        }
        out
    }

    /// An integer literal index for `expand_array_actuals`.
    fn array_actual_index(v: i64, span: crate::ast::Span) -> Expression {
        use crate::ast::expr::{NumberBase, NumberLiteral, UnaryOp};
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

    /// Inline `f(args)` ONCE when `f` returns an unpacked struct (possibly with
    /// nested unpacked structs, `if`/`case`/`while`/`repeat`/helper locals/
    /// `return '{...}`), returning `(dotted_member_path, reg_id, is_real, width)`
    /// for every leaf output.
    pub(crate) fn compile_struct_call_multi(
        &mut self,
        func: &Expression,
        args: &[Expression],
    ) -> Option<Vec<(String, RegId, bool, u32)>> {
        let name = self.resolve_sra_callee(func)?;
        if self.inlining_stack.len() >= MAX_INLINE_DEPTH
            || self.inlining_stack.iter().any(|n| *n == name)
        {
            return None;
        }
        let fd_ref = self.functions?.get(&name)?.clone();
        let mut fd = fd_ref;
        if let Some(items) = self.materialize_deferred_fn(&name, &fd) {
            fd.items = items;
        }
        let owned_args;
        let norm_args: &[Expression] = if args
            .iter()
            .any(|a| matches!(a.kind, ExprKind::NamedArg(_) | ExprKind::Empty))
        {
            owned_args = crate::compiler::simulator::Simulator::normalize_call_args(&fd.ports, args)?;
            &owned_args
        } else if args.len() < fd.ports.len()
            && fd.ports[args.len()..].iter().all(|p| {
                matches!(p.direction, PortDirection::Input)
                    && p.default
                        .as_ref()
                        .is_some_and(|d| matches!(d.kind, ExprKind::Number(_)))
            })
        {
            let mut full = args.to_vec();
            full.extend(
                fd.ports[args.len()..]
                    .iter()
                    .filter_map(|p| p.default.as_deref().cloned()),
            );
            owned_args = full;
            &owned_args
        } else {
            args
        };
        // §7.6, §13.5: a whole fixed-size array actual of an unsized input
        // formal is copied element by element (`expand_array_actuals`).
        let expanded_args;
        let norm_args: &[Expression] = match self.expand_array_actuals(&fd.ports, norm_args) {
            Some(v) => {
                expanded_args = v;
                &expanded_args
            }
            None => norm_args,
        };
        let scope = Some(name.as_str());
        // A pure struct-returning call inside the body (`return g(...)`,
        // `d = g(...)`) splits into member selects (§13.4.2).
        let multi = super::struct_sra::scalarize_multi_call(
            &fd,
            norm_args,
            &|dt| self.sra_struct_members_of(dt, scope),
            &|ms| self.sra_replication_allowed(ms, scope),
            &|e| self.is_pure_struct_call(e),
        )?;
        let sfd = multi.fd;
        let sargs = multi.args;
        let outputs_meta = multi.outputs;
        if sfd
            .ports
            .iter()
            .any(|p| self.decl_is_shortreal(&p.data_type, scope))
            || outputs_meta
                .iter()
                .any(|(_, _, dt)| self.decl_is_shortreal(dt, scope))
        {
            return None;
        }
        let is_unsized_dim = |p: &crate::ast::decl::FunctionPort| {
            matches!(
                p.dimensions.as_slice(),
                [crate::ast::types::UnpackedDimension::Unsized(_)]
            ) && matches!(p.direction, PortDirection::Input)
        };
        let dyn_array_formal = |p: &_, a: &Expression| -> bool {
            matches!(p, &crate::ast::decl::FunctionPort { .. })
                && matches!(
                    &a.kind,
                    ExprKind::AssignmentPattern(items)
                        if (1..=32).contains(&items.len())
                            && items.iter().all(|it| matches!(
                                it,
                                crate::ast::expr::AssignmentPatternItem::Ordered(_)
                            ))
                )
        };
        if sfd.ports.len() != sargs.len()
            || sfd.ports.iter().zip(&sargs).any(|(p, a)| {
                !matches!(p.direction, PortDirection::Input)
                    || (!p.dimensions.is_empty() && !(is_unsized_dim(p) && dyn_array_formal(p, a)))
            })
        {
            return None;
        }
        let qpfx = name.rsplit_once('.').map(|(p, _)| p.to_string());
        let ext = self.callee_ext_reads_ok(&name);
        if !self.fn_is_pure_in_ext(&sfd, &name, ext) {
            return None;
        }
        let items: Vec<Statement> = match sfd.items.as_slice() {
            [one] => match &one.kind {
                StatementKind::SeqBlock { stmts, .. } => stmts.to_vec(),
                _ => vec![one.clone()],
            },
            other => other.to_vec(),
        };
        if items.iter().any(Self::stmt_is_blocking)
            || self.selects_offset_range_var(&sfd.ports, None, &items)
        {
            return None;
        }

        let start = self.insns.len();
        let next = self.next_reg;
        let saved_reason = self.bail_reason;

        let mut binds: Vec<(String, (RegId, u32))> = Vec::with_capacity(sargs.len());
        let mut string_formal_names: Vec<String> = Vec::new();
        let mut real_formal_names: Vec<String> = Vec::new();
        let mut array_binds: Vec<(String, LocalArrayBind)> = Vec::new();
        let mut struct_binds: Vec<(String, (RegId, Vec<(String, FormalMember)>))> = Vec::new();
        let mut elem_struct_binds: Vec<(String, (RegId, FormalStructElems))> = Vec::new();
        for (i, (p, a)) in sfd.ports.iter().zip(&sargs).enumerate() {
            if is_unsized_dim(p) {
                let ExprKind::AssignmentPattern(pat_items) = &a.kind else {
                    self.truncate_insns(start);
                    self.next_reg = next;
                    self.bail_reason = saved_reason;
                    return None;
                };
                let is_real = self.decl_is_real(&p.data_type, scope);
                let elem_w = if is_real {
                    64
                } else {
                    self.decl_width_in(&p.data_type, scope)
                };
                if elem_w == 0 || elem_w > 64 {
                    self.truncate_insns(start);
                    self.next_reg = next;
                    self.bail_reason = saved_reason;
                    return None;
                }
                let elem_kind = self.local_kind_of(&p.data_type, scope);
                // §7.4, §6.19: an enum or packed-struct element, which has
                // no kind, still has its type's sign.
                let elem_sign = match elem_kind {
                    Some(LocalKind::Int { signed, .. }) => Some(signed),
                    Some(_) => None,
                    None if !is_real => self.elem_type_signedness(&p.data_type, scope),
                    None => None,
                };
                let mut regs = Vec::with_capacity(pat_items.len());
                for it in pat_items {
                    let crate::ast::expr::AssignmentPatternItem::Ordered(e) = it else {
                        self.truncate_insns(start);
                        self.next_reg = next;
                        self.bail_reason = saved_reason;
                        return None;
                    };
                    let slot = self.alloc_reg();
                    let Some(v) = self.compile_expr(e, if is_real { 0 } else { elem_w }) else {
                        self.truncate_insns(start);
                        self.next_reg = next;
                        self.bail_reason = saved_reason;
                        return None;
                    };
                    self.emit(Insn::Move(slot, v));
                    if is_real {
                        self.emit_to_real(slot);
                    } else {
                        self.emit(Insn::Resize(slot, elem_w));
                        if let Some(k) = elem_kind {
                            self.local_kinds.insert(slot, k);
                            self.emit_local_fit(slot);
                        } else {
                            self.emit_elem_sign(slot, elem_sign);
                        }
                    }
                    regs.push(slot);
                }
                if let Some(&first) = regs.first() {
                    self.local_array_types.insert(first, p.data_type.clone());
                }
                array_binds.push((
                    p.name.name.clone(),
                    LocalArrayBind {
                        regs,
                        lo: 0,
                        elem_w,
                        is_real,
                        elem_signed: if is_real { None } else { elem_sign },
                        descending: false,
                    },
                ));
                continue;
            }
            let formal_is_string = self.decl_is_string(&p.data_type, scope);
            let formal_is_real = self.decl_is_real(&p.data_type, scope);
            let w = if formal_is_string {
                0
            } else {
                self.port_effective_width(&sfd.ports, i, scope)
            };
            let slot = self.alloc_reg();
            if p.dimensions.is_empty() {
                self.pattern_ctx = Some(p.data_type.clone());
            }
            let Some(v) = self.compile_expr(a, w) else {
                self.truncate_insns(start);
                self.next_reg = next;
                self.bail_reason = saved_reason;
                return None;
            };
            self.emit(Insn::Move(slot, v));
            if !formal_is_real && !formal_is_string {
                self.emit_real_to_int_fit(slot, a, w);
            }
            if w > 0 && !formal_is_real {
                self.emit(Insn::Resize(slot, w));
            }
            if formal_is_real {
                self.emit_to_real(slot);
            }
            if formal_is_string {
                string_formal_names.push(p.name.name.clone());
            }
            if formal_is_real {
                real_formal_names.push(p.name.name.clone());
            }
            let eff_dt = Self::port_effective_type(&sfd.ports, i);
            self.note_local_decl_type(slot, eff_dt);
            self.note_formal_actual(slot, p, a, &items);
            if let Some(k) = self.inlined_local_kind_of(eff_dt, scope) {
                self.local_kinds.insert(slot, k);
                self.emit_local_fit(slot);
            }
            if let Some(fields) = self.packed_formal_layout(eff_dt, w) {
                struct_binds.push((p.name.name.clone(), (slot, fields)));
            }
            if let Some(elems) = self.packed_formal_elem_layout(eff_dt, w) {
                elem_struct_binds.push((p.name.name.clone(), (slot, elems)));
            }
            binds.push((p.name.name.clone(), (slot, w)));
        }

        let mut out_meta: Vec<(String, String, bool, u32)> =
            Vec::with_capacity(outputs_meta.len());
        for (member_path, scalar_var, member_dt) in &outputs_meta {
            let is_real = self.decl_is_real(member_dt, scope);
            let is_str = self.decl_is_string(member_dt, scope);
            if is_str {
                self.truncate_insns(start);
                self.next_reg = next;
                self.bail_reason = saved_reason;
                return None;
            }
            let w = if is_real {
                64
            } else {
                self.decl_width_in(member_dt, scope)
            };
            out_meta.push((member_path.clone(), scalar_var.clone(), is_real, w));
        }

        let saved_locals = std::mem::take(&mut self.local_var_regs);
        let saved_local_strings = std::mem::take(&mut self.local_var_is_string);
        let saved_local_reals = std::mem::take(&mut self.local_var_is_real);
        let saved_local_arrays = std::mem::take(&mut self.local_var_array);
        let saved_local_elems = std::mem::take(&mut self.local_var_elem);
        let saved_local_structs = std::mem::take(&mut self.local_var_struct);
        let saved_local_struct_elems = std::mem::take(&mut self.local_var_struct_elems);
        let saved_banks = std::mem::take(&mut self.local_array_regs);
        let saved_consts = std::mem::take(&mut self.local_const_vars);
        let saved_const_kinds = std::mem::take(&mut self.local_const_kinds);
        let saved_const_binds = std::mem::take(&mut self.const_var_binds);
        let saved_decl_locals = std::mem::take(&mut self.decl_local_regs);

        for (n, sb) in struct_binds {
            if let Some(pfx) = &qpfx {
                self.local_var_struct
                    .insert(format!("{pfx}.{n}"), sb.clone());
            }
            self.local_var_struct.insert(n, sb);
        }
        for (n, eb) in elem_struct_binds {
            if let Some(pfx) = &qpfx {
                self.local_var_struct_elems
                    .insert(format!("{pfx}.{n}"), eb.clone());
            }
            self.local_var_struct_elems.insert(n, eb);
        }
        for (n, ab) in array_binds {
            if let Some(pfx) = &qpfx {
                self.local_var_array.insert(format!("{pfx}.{n}"), ab.clone());
            }
            self.local_var_array.insert(n, ab);
        }
        for (n, b) in binds {
            if let Some(pfx) = &qpfx {
                self.local_var_regs.insert(format!("{pfx}.{n}"), b);
            }
            self.local_var_regs.insert(n, b);
        }
        for n in &string_formal_names {
            if let Some(pfx) = &qpfx {
                self.local_var_is_string.insert(format!("{pfx}.{n}"));
            }
            self.local_var_is_string.insert(n.clone());
        }
        for n in &real_formal_names {
            if let Some(pfx) = &qpfx {
                self.local_var_is_real.insert(format!("{pfx}.{n}"));
            }
            self.local_var_is_real.insert(n.clone());
        }

        let callee_pkg = self.inlined_callee_pkg(&name, sfd.span, false);
        let saved_hint = self.enter_pkg_callee_scope(callee_pkg.is_some());
        self.inline_pkg_stack.push(callee_pkg);
        // #1991 : same callee-scope attribution as the task
        // path — the resolved key (`pkg::f`, `inst.f`, bare) — plus the
        // leaf-named `%m` label that path seeds, so an assertion inside
        // this body names the callee and a named block in it still
        // appends to the chain.
        let saved_labels = std::mem::replace(
            &mut self.m_labels,
            vec![crate::ast::Identifier {
                name: name
                    .rsplit(|c| c == '.' || c == ':')
                    .next()
                    .unwrap_or(name.as_str())
                    .to_string(),
                span: crate::ast::Span::dummy(),
            }],
        );
        self.inline_attr_stack.push(name.clone());
        self.inlining_stack.push(name);
        let saved_fallback = self.allow_ast_fallback;
        self.allow_ast_fallback = false;
        let saved_ret = self.inline_ret;
        let saved_ret_jumps = std::mem::take(&mut self.inline_ret_jumps);
        let saved_break_patches = std::mem::take(&mut self.loop_break_patches);
        let saved_continue_patches = std::mem::take(&mut self.loop_continue_patches);
        let saved_named_block_patches = std::mem::take(&mut self.named_block_patches);
        self.inline_ret = Some((None, 0));
        let ok = self.compile_pure_body(&items);
        let body_end = self.insns.len() as u32;
        for j in std::mem::take(&mut self.inline_ret_jumps) {
            self.insns[j] = Insn::Jump(body_end);
        }
        let collected_regs: Option<Vec<(String, RegId, bool, u32)>> = if ok {
            out_meta
                .into_iter()
                .map(|(member_path, scalar_var, is_real, w)| {
                    let (reg, _) = self.local_var_regs.get(&scalar_var).copied()?;
                    Some((member_path, reg, is_real, w))
                })
                .collect()
        } else {
            None
        };
        self.inline_ret = saved_ret;
        self.inline_ret_jumps = saved_ret_jumps;
        self.loop_break_patches = saved_break_patches;
        self.loop_continue_patches = saved_continue_patches;
        self.named_block_patches = saved_named_block_patches;
        self.allow_ast_fallback = saved_fallback;
        self.inlining_stack.pop();
        self.inline_attr_stack.pop();
        self.inline_pkg_stack.pop();
        self.leave_pkg_callee_scope(saved_hint);
        self.m_labels = saved_labels;
        self.local_var_regs = saved_locals;
        self.local_var_is_string = saved_local_strings;
        self.local_var_is_real = saved_local_reals;
        self.local_var_array = saved_local_arrays;
        self.local_var_elem = saved_local_elems;
        self.local_var_struct = saved_local_structs;
        self.local_var_struct_elems = saved_local_struct_elems;
        self.local_array_regs = saved_banks;
        self.local_const_vars = saved_consts;
        self.local_const_kinds = saved_const_kinds;
        self.const_var_binds = saved_const_binds;
        self.decl_local_regs = saved_decl_locals;

        let Some(results) = collected_regs else {
            self.truncate_insns(start);
            self.next_reg = next;
            self.bail_reason = saved_reason;
            return None;
        };
        for &(_, out_slot, is_real, w) in &results {
            if w > 0 && !is_real {
                self.emit(Insn::Resize(out_slot, w));
                self.emit_local_fit(out_slot);
            }
        }
        Some(results)
    }

    /// Try to inline a zero-arg, non-blocking user task's body at this
    /// call site. Returns true if successfully inlined.
    /// Inline a call to a pure combinational function, yielding the register
    /// holding its result. Accepts only argument-contained functions: input
    /// formals and directly writable `ref` actuals, with no external reads.
    pub(super) fn compile_pure_call(
        &mut self,
        func: &Expression,
        args: &[Expression],
    ) -> Option<RegId> {
        let skip_delegation = std::mem::take(&mut self.skip_call_delegation);
        let name = match &func.kind {
            ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
                Some(h.path[0].name.name.clone())
            }
            ExprKind::Ident(h)
                if h.root.is_none()
                    && h.path.len() == 2
                    && h.path.iter().all(|s| s.selects.is_empty()) =>
            {
                self.package_callee_name(&h.path[0].name.name, &h.path[1].name.name)
            }
            _ => None,
        };
        // §23.8: a module helper's call into a child instance (`u.f(...)`)
        // names that instance's subroutine; it is only ever delegated.
        let mut hier_scope: Option<String> = None;
        let name = name.or_else(|| {
            let key = self.module_helper_callee(func)?;
            hier_scope = key.rsplit_once('.').map(|(s, _)| s.to_string());
            Some(key)
        });
        let Some(name) = name else {
            self.bail("Expr_Call_func_not_single_ident");
            return None;
        };
        let Some(name) = self.scoped_callee_name(name) else {
            self.bail("Expr_Call_pkg_scope");
            return None;
        };
        if self.inlining_stack.len() >= MAX_INLINE_DEPTH
            || self.inlining_stack.iter().any(|n| *n == name)
        {
            self.bail("Expr_Call_depth");
            return None;
        }
        // DPI import callee: not in the function table, but the interpreter
        // can execute it (exec_dpi_import_call). Emit a CallFreeFunction —
        // the exec arm falls back to the DPI dispatch when fn_decl_rc
        // misses. Admission mirrors the inlinable shape: input-only ports
        // (plus assignable `output` formals for functions like
        // uvm_re_compexecfree), no dimensions, arity matches after named-arg
        // normalization. Same register-file context as the existing
        // CallFreeFunction lowering, so method mode only. Structural only.
        if self.method_mode
            && let Some(idf) = self
                .dpi_import_fds
                .as_deref()
                .and_then(|m| m.get(&name))
                .cloned()
        {
            let args: Vec<Expression> =
                crate::compiler::simulator::Simulator::normalize_call_args(&idf.ports, args)
                    .unwrap_or_else(|| args.to_vec());
            if idf.ports.len() != args.len()
                || !idf
                    .ports
                    .iter()
                    .all(|p| matches!(p.direction, PortDirection::Input | PortDirection::Output))
                || idf.ports.iter().any(|p| !p.dimensions.is_empty())
            {
                self.bail("Expr_Call_ports");
                return None;
            }
            // §35.6.1, H.7.8: an unpacked-struct formal passes its actual's
            // members as a C struct; a register holds no members, so the
            // interpreter's import call takes the actual expression.
            if idf.ports.iter().any(|p| {
                matches!(
                    self.resolved_decl_type(&p.data_type, None),
                    crate::ast::types::DataType::Struct(su) if !su.packed
                )
            }) {
                self.bail("Expr_Call_dpi_struct");
                return None;
            }
            let mut ok = true;
            let call_start = self.insns.len();
            let call_next = self.next_reg;
            let mut arg_values: Vec<RegId> = Vec::with_capacity(args.len());
            for (i, a) in args.iter().enumerate() {
                // §13.5, §11.6.1: an integral input actual is evaluated at
                // its formal's width, as the interpreter's import call does.
                let w = self.actual_ctx_width_of(&idf.ports, i, &name, true);
                match self.compile_expr(a, w) {
                    Some(r) => arg_values.push(r),
                    None => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok {
                let dest = self.alloc_reg();
                let n = arg_values.len() as u32;
                let arg_start = self.alloc_reg();
                for _ in 1..arg_values.len() {
                    self.alloc_reg();
                }
                for (i, &v) in arg_values.iter().enumerate() {
                    let slot = (arg_start as usize + i) as RegId;
                    if slot != v {
                        self.emit(Insn::Move(slot, v));
                    }
                }
                self.emit(Insn::CallFreeFunction(CallFreeFunctionData::boxed(
                    dest,
                    Box::new(Name(name.into_boxed_str())),
                    arg_start,
                    n,
                )));
                // `output` formals of the import: the callee writes the
                // synthesized actuals in place; copy them back to the
                // caller's lvalues.
                for (i, p) in idf.ports.iter().enumerate() {
                    if matches!(p.direction, PortDirection::Output) {
                        if !self.compile_blocking_target(
                            &args[i],
                            (arg_start as usize + i) as RegId,
                            0,
                        ) {
                            ok = false;
                            break;
                        }
                    }
                }
                if ok {
                    return Some(dest);
                }
            }
            self.insns.truncate(call_start);
            self.next_reg = call_next;
            self.bail("Expr_Call_dpi");
            return None;
        }
        // A scalarized stand-in (`compile_struct_member_call`) is never
        // delegated: its formals are not the declared function's.
        let (mut fd, scalarized) = match self.struct_call_fd.take() {
            Some(fd) => (fd, true),
            None => {
                let Some(fd) = self.functions.and_then(|f| f.get(&name)).cloned() else {
                    self.bail("Expr_Call");
                    return None;
                };
                (fd, false)
            }
        };
        if self.decl_is_shortreal(&fd.return_type, Some(&name))
            || fd.ports.iter().any(|p| self.decl_is_shortreal(&p.data_type, Some(&name)))
        {
            self.bail("shortreal_call");
            return None;
        }
        if !scalarized
            && let Some(items) = self.materialize_deferred_fn(&name, &fd)
        {
            fd.items = items;
        }
        // §13.5.4 named actuals (`.re(expr)`) normalize to positional order
        // (with §13.5.3 defaults filled) so every path below — delegation and
        // inline — sees a plain positional actual list.
        let owned_args;
        let args: &[Expression] = if args
            .iter()
            .any(|a| matches!(a.kind, ExprKind::NamedArg(_) | ExprKind::Empty))
        {
            // A failed normalization (nothing bindable) keeps the call on
            // the interpreter instead of compiling a zero-argument call.
            let Some(v) =
                crate::compiler::simulator::Simulator::normalize_call_args(&fd.ports, args)
            else {
                self.bail("Expr_Call_named_args");
                return None;
            };
            owned_args = v;
            &owned_args
        } else if args.len() < fd.ports.len()
            && fd.ports[args.len()..].iter().all(|p| {
                matches!(p.direction, PortDirection::Input)
                    && p.default
                        .as_ref()
                        .is_some_and(|d| matches!(d.kind, ExprKind::Number(_)))
            })
        {
            // §13.5.3: a literal default has the same meaning in the caller
            // and callee scopes. Bind it using the usual formal conversion.
            let mut full_args = args.to_vec();
            full_args.extend(
                fd.ports[args.len()..]
                    .iter()
                    .filter_map(|p| p.default.as_deref().cloned()),
            );
            owned_args = full_args;
            &owned_args
        } else {
            args
        };
        // §7.6, §13.5: a whole fixed-size array actual of an unsized input
        // formal is copied element by element (`expand_array_actuals`).
        let expanded_args;
        let args: &[Expression] = match self.expand_array_actuals(&fd.ports, args) {
            Some(v) => {
                expanded_args = v;
                &expanded_args
            }
            None => args,
        };
        // Whether the callee may be inlined: decided at most once, for the
        // delegation shape below or the inline path after it.
        let mut fn_pure_memo: Option<bool> = None;
        let mut fn_pure = |me: &Self| -> bool {
            *fn_pure_memo.get_or_insert_with(|| {
                let ext = me.callee_ext_reads_ok(&name);
                me.fn_is_pure_in_ext(&fd, &name, ext)
            })
        };
        // class-perf delegation: a callee that cannot be INLINED (impure, or
        // a `string` formal the inline shape rejects) but whose ports are
        // all scalar inputs with a matching arity is still callable from
        // compiled code: emit CallFreeFunction and let the exec arm
        // re-enter the interpreter (exec_function_call), exactly like the
        // class-method CallMethod lowering. This keeps the caller compiled
        // — the callee's side effects run with full interpreter semantics.
        {
            let input_only_scalar = fd
                .ports
                .iter()
                .all(|p| matches!(p.direction, PortDirection::Input) && p.dimensions.is_empty());
            let arity_le = args.len() <= fd.ports.len()
                && !args
                    .iter()
                    .any(|a| matches!(a.kind, ExprKind::NamedArg(_) | ExprKind::Empty));
            let has_string_port = fd.ports.iter().any(|p| {
                matches!(
                    &p.data_type,
                    crate::ast::types::DataType::Simple {
                        kind: crate::ast::types::SimpleType::String,
                        ..
                    }
                )
            });
            // §13.4: a process body (`allow_waits`, or a timed body without
            // waits, `delegate_calls`) delegates too. A call there
            // runs the function once per execution, as the interpreter would,
            // so its writes to module variables and its system tasks need no
            // purity; only the name must reach this instance's own copy (a
            // dotted registration, or a bare one with no dotted twin). Edge
            // and comb blocks keep inlining pure callees alone: their
            // sensitivity follows the compiled reads.
            let delegable = self.method_mode
                || ((self.allow_waits || self.delegate_calls) && self.callee_ext_reads_ok(&name));
            if delegable
                && !scalarized
                && input_only_scalar
                && arity_le
                && (hier_scope.is_some() || has_string_port || !fn_pure(self))
                && !skip_delegation
            {
                // §13.4: where the call runs exactly once, in order
                // (`impure_inline_ok`), a function with effects inlines
                // (module writes compile as the caller's own stores), which
                // is far cheaper than re-entering the interpreter. Try that
                // first; a body the inliner cannot take is delegated as
                // before.
                if self.impure_inline_ok
                    && !self.comb_block
                    && !self.method_mode
                    && hier_scope.is_none()
                    && !has_string_port
                {
                    let start = self.insns.len();
                    let first_reg = self.next_reg;
                    let saved_bail = self.bail_reason;
                    self.skip_call_delegation = true;
                    if let Some(r) = self.compile_pure_call(func, args) {
                        return Some(r);
                    }
                    self.truncate_insns(start);
                    self.next_reg = first_reg;
                    self.bail_reason = saved_bail;
                }
                let call_start = self.insns.len();
                let call_next = self.next_reg;
                let mut ok = true;
                let mut arg_values: Vec<RegId> = Vec::with_capacity(args.len());
                for (i, a) in args.iter().enumerate() {
                    // §13.5, §11.6.1: as `exec_function_call` binds the
                    // actual, at its formal's width; the register reaches it
                    // as a value, too late to widen the operands.
                    let w = self.actual_ctx_width_of(&fd.ports, i, &name, false);
                    match self.compile_expr(a, w) {
                        Some(r) => arg_values.push(r),
                        None => {
                            ok = false;
                            break;
                        }
                    }
                }
                if ok {
                    let dest = self.alloc_reg();
                    let n = arg_values.len() as u32;
                    let arg_start = self.alloc_reg();
                    for _ in 1..arg_values.len() {
                        self.alloc_reg();
                    }
                    for (i, &v) in arg_values.iter().enumerate() {
                        let slot = (arg_start as usize + i) as RegId;
                        if slot != v {
                            self.emit(Insn::Move(slot, v));
                        }
                    }
                    let mut call = CallFreeFunctionData::boxed(
                        dest,
                        Box::new(Name(name.clone().into_boxed_str())),
                        arg_start,
                        n,
                    );
                    call.scope = hier_scope.take().map(String::into_boxed_str);
                    self.emit(Insn::CallFreeFunction(call));
                    // The defaulted tail is bound by exec_function_call's
                    // own §13.5.3 normalization; outputs are excluded by
                    // input_only_scalar.
                    return Some(dest);
                }
                self.insns.truncate(call_start);
                self.next_reg = call_next;
                self.bail("Expr_Call_delegate");
                return None;
            }
        }
        // A hierarchical callee runs in its own instance: never inlined here.
        if hier_scope.is_some() {
            self.bail("Expr_Call_func_not_single_ident");
            return None;
        }

        // §6.6.7 resolver dispatch: a DYNAMIC-ARRAY formal (`input real
        // drivers[]`) whose actual is a FIXED assignment pattern is
        // monomorphic at this call site — the nettype resolution machinery
        // synthesizes one Ordered element per driver — so it binds as a
        // fixed local array of per-element registers (the #129 machinery).
        // This was the single largest RNM cost: every node re-ran the
        // resolver on the AST path each settle (issue #137, ~25µs/eval for
        // a 4-term multiply-accumulate).
        let dyn_array_formal = |p: &_, a: &Expression| -> bool {
            matches!(p, &crate::ast::decl::FunctionPort { .. })
                && matches!(
                    &a.kind,
                    ExprKind::AssignmentPattern(items)
                        if (1..=32).contains(&items.len())
                            && items.iter().all(|it| matches!(
                                it,
                                crate::ast::expr::AssignmentPatternItem::Ordered(_)
                            ))
                )
        };
        let is_unsized_dim = |p: &crate::ast::decl::FunctionPort| {
            matches!(
                p.dimensions.as_slice(),
                [crate::ast::types::UnpackedDimension::Unsized(_)]
            ) && matches!(p.direction, PortDirection::Input)
        };
        let mut array_output = |p: &crate::ast::decl::FunctionPort, a: &Expression| {
            use crate::ast::types::{Lifetime, UnpackedDimension};
            if p.direction != PortDirection::Output || fd.lifetime != Some(Lifetime::Automatic) {
                return None;
            }
            let ExprKind::Ident(h) = &a.kind else {
                return None;
            };
            if h.root.is_some() || h.path.len() != 1 || !h.path[0].selects.is_empty() {
                return None;
            }
            let bank = *self.local_array_regs.get(&h.path[0].name.name)?;
            if bank.cols.is_some() {
                return None;
            }
            let number = |e: &Expression| {
                if let ExprKind::Number(n) = &e.kind {
                    self.eval_number_static(n)?.to_u64()
                } else {
                    None
                }
            };
            let (left, right) = match p.dimensions.as_slice() {
                [UnpackedDimension::Range { left, right, .. }] => (number(left)?, number(right)?),
                [UnpackedDimension::Expression { expr, .. }] => (0, number(expr)?.checked_sub(1)?),
                _ => return None,
            };
            let element = self.local_kind_of(&p.data_type, Some(&name))?;
            if !matches!(element, LocalKind::Int { .. })
                || bank.element != Some(element)
                || left.max(right) > i32::MAX as u64
                || left.abs_diff(right).checked_add(1)? != bank.len as u64
            {
                return None;
            }
            Some((
                bank,
                i64::try_from(left.min(right)).ok()?,
                left > right,
                element,
            ))
        };
        let output_bank = fd
            .ports
            .iter()
            .position(|p| p.direction == PortDirection::Output && !p.dimensions.is_empty())
            .and_then(|index| {
                if fd
                    .ports
                    .iter()
                    .enumerate()
                    .any(|(i, p)| i != index && p.direction != PortDirection::Input)
                {
                    return None;
                }
                Some((index, array_output(&fd.ports[index], args.get(index)?)?))
            });
        if self.require_read_only_calls
            && fd.ports.iter().any(|p| p.direction != PortDirection::Input)
        {
            self.bail("Expr_Call_writeback");
            return None;
        }
        if fd.ports.len() != args.len()
            || fd.ports.iter().zip(args).enumerate().any(|(i, (p, a))| {
                // §13.5.2 output formals ride the existing ref-writeback
                // machinery: the body sees a register, the caller's actual
                // is written on return. AES-style helpers
                // (`mix_column(c0.., r0..)`) are exactly this shape.
                // §13.5.2: an inout formal is copied in and out, like an
                // input that is also written back.
                (!matches!(
                    p.direction,
                    PortDirection::Input
                        | PortDirection::Ref
                        | PortDirection::Output
                        | PortDirection::Inout
                ) || !p.dimensions.is_empty())
                    && !(is_unsized_dim(p) && dyn_array_formal(p, a))
                    && output_bank.is_none_or(|(index, _)| index != i)
            })
        {
            self.bail("Expr_Call_ports");
            return None;
        }
        // REAL-typed formals or return: register binding resizes through
        // integral widths, which destroys real semantics (an integral actual
        // must CONVERT to the real formal per §13.3.1, not bit-copy). The
        // AST call path does this correctly; stay on it.
        // REAL formals/return are admitted with §13.3.1 conversion at the
        // register bind (`emit_to_real`); `Value` arithmetic and the store
        // paths are real-aware, and `resize(64)` is identity on a real. Only
        // ref/output REAL formals stay on the AST path — their write-back
        // would need the reverse conversion against the actual's own type.
        let ret_is_real = self.decl_is_real(&fd.return_type, Some(&name));
        // §13.5.2: a written-back REAL formal whose actual is itself real
        // needs no conversion on the way back, so it is admitted.
        if fd.ports.iter().zip(args).any(|(p, a)| {
            self.decl_is_real(&p.data_type, Some(&name))
                && !matches!(p.direction, PortDirection::Input)
                && !(matches!(p.direction, PortDirection::Output | PortDirection::Inout)
                    && self.lvalue_is_real(a))
        }) {
            self.bail("Expr_Call_real_ref");
            return None;
        }
        // Only inline a function that is PURE IN ITS ARGUMENTS: every name its
        // body reads must be a formal, one of its own locals, or a constant.
        // A function that reads module signals must NOT be inlined here — the
        // elaborator registers an instance's functions under BOTH the bare and
        // the instance-qualified name, so a bare-name lookup can pick the
        // un-rewritten copy whose free names belong to another scope. It also
        // keeps the AST path's sensitivity handling (which follows a callee's
        // reads) authoritative for such functions.
        // Module-signal READS are admissible when the free names resolve
        // unambiguously: a DOTTED registration's body was rewritten to
        // instance-qualified (absolute) names, and a bare registration with
        // no dotted twin can only be the top module's own copy (§13.4.2 —
        // the value may then depend on module state, and the CA dependency
        // machinery follows callee reads, so re-evaluation still triggers).
        // Writes to module state stay disqualifying either way.
        // §13.4: a function with effects (module writes, task calls,
        // system tasks) inlines where its call runs exactly once
        // (`impure_inline_ok`), outside comb blocks and method bodies (which
        // delegate such calls), when its free names resolve unambiguously.
        let impure_inline = !fn_pure(self);
        if impure_inline
            && !(self.impure_inline_ok
                && !self.comb_block
                && !self.method_mode
                && self.callee_ext_reads_ok(&name))
        {
            if std::env::var_os("XEZIM_PROBE_INLINE").is_some() {
                eprintln!("[INLINE-FAIL] fn {} reason=impure", name);
            }
            self.bail("Expr_Call_impure");
            return None;
        }
        // §6.21, §13.3.1: as for an inlined task, a static subroutine's
        // variables -- its locals, output formals and result -- keep their
        // values between calls, and an inline gives each call fresh
        // registers. Decline when one can carry a value to the next call.
        // Only plain integral and real variables: a class handle, string,
        // struct or typedef local or formal (`A t = new(v);`) needs the
        // interpreter's typed frame, which the pure-call inliner does not
        // rebuild for a body with effects.
        if impure_inline && !Self::impure_inline_types_ok(&fd) {
            self.bail("Expr_Call_impure_types");
            return None;
        }
        if impure_inline {
            let auto = matches!(fd.lifetime, Some(crate::ast::types::Lifetime::Automatic));
            let leaf = name.rsplit(['.', ':']).next().unwrap_or(name.as_str());
            let carries = |n: &str, dt: &crate::ast::types::DataType| {
                Self::static_local_carries(n, Some(dt), &fd.items)
            };
            if (!auto
                && (fd.ports.iter().any(|p| {
                    !matches!(p.direction, PortDirection::Input)
                        && carries(&p.name.name, &p.data_type)
                }) || carries(leaf, &fd.return_type)
                    || carries(&name, &fd.return_type)
                    || (fd.items.iter().any(Self::stmt_declares)
                        && Self::stmts_carry_static(&fd.items))))
                || Self::body_has_carried_static(&fd.items, auto)
            {
                self.bail("Expr_Call_static_carry");
                return None;
            }
        }
        // §13.5.2 (#1867): an inlined callee holds its `ref` formals in
        // registers and writes them back on return, which is copy-in/copy-out.
        // Admit it only when the callee cannot observe any external state
        // (`allow_ext_reads = false`) and no other writable actual can alias
        // the same variable or mutate a `ref` actual's index.
        if fd.ports.iter().any(|p| p.direction == PortDirection::Ref) {
            if !self.fn_is_pure_in_ext(&fd, &name, false)
                || Self::ref_actuals_may_overlap(&fd.ports, args)
            {
                self.bail("Expr_Call_ref_alias");
                return None;
            }
        }
        // Unwrap the body, through one level of begin/end.
        let items: Vec<Statement> = match fd.items.as_slice() {
            [one] => match &one.kind {
                StatementKind::SeqBlock { stmts, .. } => stmts.to_vec(),
                _ => vec![one.clone()],
            },
            other => other.to_vec(),
        };
        // Nothing that suspends, and no nested calls we cannot see through.
        if items.iter().any(Self::stmt_is_blocking) {
            self.bail("Expr_Call_blocking");
            return None;
        }
        // §7.4.1: a formal, local or result declared with a range other
        // than `[N-1:0]` is selected by its labels, which the inlined body
        // takes once its selects are rewritten to bit positions.
        let items = if self.selects_offset_range_var(
            &fd.ports,
            Some((fd.name.name.name.as_str(), &fd.return_type)),
            &items,
        ) {
            let qpfx = name.rsplit_once('.').map(|(p, _)| p);
            // §26.3, §13.4: the body's names are the callee's, not a
            // parameter, a local or a loop index of the caller.
            let callee_pkg = self.inlined_callee_pkg(&name, fd.span, false);
            self.inline_pkg_stack.push(callee_pkg);
            self.inlining_stack.push(name.clone());
            let saved_locals = std::mem::take(&mut self.local_var_regs);
            let saved_consts = std::mem::take(&mut self.local_const_vars);
            let saved_const_binds = std::mem::take(&mut self.const_var_binds);
            let rebased = self.zero_based_offset_ranges(&fd, qpfx, args, &items);
            self.const_var_binds = saved_const_binds;
            self.local_const_vars = saved_consts;
            self.local_var_regs = saved_locals;
            self.inlining_stack.pop();
            self.inline_pkg_stack.pop();
            let Some((ports, ret, items)) = rebased else {
                self.bail("Expr_Call_offset_range_select");
                return None;
            };
            fd.ports = ports;
            fd.return_type = ret;
            items
        } else {
            items
        };
        // A scalar return register cannot hold a whole unpacked array.
        if let crate::ast::types::DataType::TypeReference { name: tn, .. } = &fd.return_type
            && let Some(table) = self.typedef_unpacked_dims
            && self.typedef_entry(table, tn, Some(&name)).is_some_and(|(_, dims)| !dims.is_empty())
        {
            self.bail("unpacked_array_return");
            return None;
        }
        let ret_is_string = self.decl_is_string(&fd.return_type, Some(&name));
        let ret_w = if ret_is_string {
            0
        } else {
            // Resolve through the typedef table (and the instance scope): the
            // old bare `resolve_type_width(.., None)` call defaulted every
            // typedef'd return type to 32 bits, silently truncating a wide
            // result on `return`.
            self.decl_width_in(&fd.return_type, Some(&name))
        };
        let ret_signed = self.decl_signedness(&fd.return_type, Some(&name));
        // Evaluate the arguments in the CALLER's scope first, then bind them as
        // register-backed locals while compiling the body.
        let mut binds: Vec<(String, (RegId, u32))> = Vec::with_capacity(args.len());
        let mut elem_binds: Vec<(String, u32)> = Vec::new();
        let mut ref_writes: Vec<(Expression, RegId, u32)> = Vec::new();
        let mut string_formal_names: Vec<String> = Vec::new();
        let mut real_formal_names: Vec<String> = Vec::new();
        let mut array_binds: Vec<(String, LocalArrayBind)> = Vec::new();
        let mut struct_binds: Vec<(String, (RegId, Vec<(String, FormalMember)>))> = Vec::new();
        let mut elem_struct_binds: Vec<(String, (RegId, FormalStructElems))> = Vec::new();
        let mut output_elements = Vec::new();
        for (i, (p, a)) in fd.ports.iter().zip(args).enumerate() {
            if let Some((_, (bank, lo, descending, element))) =
                output_bank.filter(|(index, _)| *index == i)
            {
                // §13.5.3: initialize a private formal array and copy it back in
                // declaration order, including on an early return.
                let init = self.type_default_value_in(&p.data_type, bank.width, Some(&name));
                let mut regs = Vec::with_capacity(bank.len);
                for offset in 0..bank.len {
                    let slot = self.alloc_reg();
                    self.emit(Insn::LoadConst(slot, Box::new(init.clone())));
                    self.local_kinds.insert(slot, element);
                    let out = if descending == bank.descending {
                        offset
                    } else {
                        bank.len - 1 - offset
                    };
                    output_elements.push((bank.base + out as RegId, slot));
                    regs.push(slot);
                }
                let LocalKind::Int { signed, .. } = element else {
                    unreachable!()
                };
                if let Some(&first) = regs.first() {
                    self.local_array_types.insert(first, p.data_type.clone());
                }
                array_binds.push((
                    p.name.name.clone(),
                    LocalArrayBind {
                        regs,
                        lo,
                        elem_w: bank.width,
                        is_real: false,
                        elem_signed: Some(signed),
                        descending,
                    },
                ));
                continue;
            }
            if is_unsized_dim(p) {
                // Dynamic-array formal from a fixed assignment pattern: one
                // register per element, evaluated in the CALLER's scope. The
                // gate above already proved the shape.
                let ExprKind::AssignmentPattern(items) = &a.kind else {
                    self.bail("Expr_Call_ports");
                    return None;
                };
                let is_real = self.decl_is_real(&p.data_type, Some(&name));
                let elem_w = if is_real {
                    64
                } else {
                    self.decl_width_in(&p.data_type, Some(&name))
                };
                if elem_w == 0 || elem_w > 64 {
                    self.bail("Expr_Call_ports");
                    return None;
                }
                // §13.5: each element fits the declared element type,
                // signing included, exactly like a scalar input formal; a
                // bare resize left `input int d[]` elements unsigned, so
                // `d[0] / 2` of -6 read 2147483645.
                let elem_kind = self.local_kind_of(&p.data_type, Some(&name));
                // §7.4, §6.19: an enum or packed-struct element, which has
                // no kind, still has its type's sign.
                let elem_sign = match elem_kind {
                    Some(LocalKind::Int { signed, .. }) => Some(signed),
                    Some(_) => None,
                    None if !is_real => self.elem_type_signedness(&p.data_type, Some(&name)),
                    None => None,
                };
                let mut regs = Vec::with_capacity(items.len());
                for it in items {
                    let crate::ast::expr::AssignmentPatternItem::Ordered(e) = it else {
                        self.bail("Expr_Call_ports");
                        return None;
                    };
                    let slot = self.alloc_reg();
                    let v = self.compile_expr(e, if is_real { 0 } else { elem_w })?;
                    self.emit(Insn::Move(slot, v));
                    if is_real {
                        // §13.3.1: each element CONVERTS to the real
                        // element type, exactly like a scalar real formal.
                        self.emit_to_real(slot);
                    } else {
                        self.emit(Insn::Resize(slot, elem_w));
                        if let Some(k) = elem_kind {
                            self.local_kinds.insert(slot, k);
                            self.emit_local_fit(slot);
                        } else {
                            self.emit_elem_sign(slot, elem_sign);
                        }
                    }
                    regs.push(slot);
                }
                if let Some(&first) = regs.first() {
                    self.local_array_types.insert(first, p.data_type.clone());
                }
                array_binds.push((
                    p.name.name.clone(),
                    LocalArrayBind {
                        regs,
                        lo: 0,
                        elem_w,
                        is_real,
                        elem_signed: if is_real { None } else { elem_sign },
                        descending: false,
                    },
                ));
                continue;
            }
            // §13.5.2: a `ref` actual that is a register-backed local (a
            // block local, or a formal or local of an enclosing inlined body)
            // is copied in and written back like a signal actual. The pure
            // check above keeps the callee from naming it any other way, and
            // `ref_actuals_may_overlap` from reaching it through a second
            // writable actual, so the alias is unobservable during the call.
            let local_ref = matches!(&a.kind, ExprKind::Ident(h)
                    if self.local_var_reg_of(h).is_some()
                        && !self.local_var_is_string.contains(&h.path[0].name.name)
                        && !self.local_var_is_real.contains(&h.path[0].name.name))
                && p.dimensions.is_empty()
                && !self.decl_is_string(&p.data_type, Some(&name))
                && !self.decl_is_real(&p.data_type, Some(&name));
            if matches!(p.direction, PortDirection::Ref)
                && !local_ref
                && (matches!(&a.kind, ExprKind::Ident(h) if self.local_var_reg_of(h).is_some())
                    || self.expr_to_signal_id(a).is_none())
            {
                self.bail("Expr_Call_ref_target");
                return None;
            }
            let formal_is_string = self.decl_is_string(&p.data_type, Some(&name));
            let w = if formal_is_string {
                0
            } else {
                self.port_effective_width(&fd.ports, i, Some(&name))
            };
            let formal_is_real = self.decl_is_real(&p.data_type, Some(&name));
            let slot = self.alloc_reg();
            self.record_local_packed_type(slot, &p.data_type);
            // §13.5: the parser copies the preceding type for a bare name (`input s_t a, b`).
            self.note_local_decl_type(slot, Self::port_effective_type(&fd.ports, i));
            if matches!(p.direction, PortDirection::Output) {
                // §13.5.3: an output formal does NOT read the actual; it
                // starts at its type's default and is copied out on return.
                let init = self.type_default_value_in(&p.data_type, w, Some(&name));
                self.emit(Insn::LoadConst(slot, Box::new(init)));
            } else {
                if p.dimensions.is_empty() {
                    self.pattern_ctx = Some(p.data_type.clone());
                }
                let v = self.compile_expr(a, w)?;
                self.emit(Insn::Move(slot, v));
                // §13.5, §6.12.1: a real actual of an integral formal rounds.
                if !formal_is_real && !formal_is_string {
                    self.emit_real_to_int_fit(slot, a, w);
                }
            }
            if w > 0 && !formal_is_real {
                self.emit(Insn::Resize(slot, w));
            }
            if formal_is_real {
                // §13.3.1: an integral actual CONVERTS to the real formal.
                self.emit_to_real(slot);
            }
            if formal_is_string {
                string_formal_names.push(p.name.name.clone());
            }
            if formal_is_real {
                real_formal_names.push(p.name.name.clone());
            }
            if let Some(k) =
                self.inlined_local_kind_of(Self::port_effective_type(&fd.ports, i), Some(&name))
            {
                self.local_kinds.insert(slot, k);
                // §13.5: binding an input fits its declared type, including
                // signing before any wider use of the formal.
                self.emit_local_fit(slot);
            } else {
                // A 2-state packed array or struct formal drops x and z.
                self.emit_local_fit(slot);
            }
            binds.push((p.name.name.clone(), (slot, w)));
            self.note_formal_actual(slot, p, a, &items);
            // Nothing in the body changes a formal that is only read, under
            // its own name or the instance-qualified one (`u0.c`).
            let qualified = name
                .rsplit_once('.')
                .map(|(pfx, _)| cat_dot(pfx, &p.name.name));
            let only_read = !impure_inline
                && !self.unresolved_drivers
                && matches!(p.direction, PortDirection::Input)
                && p.dimensions.is_empty()
                && std::iter::once(&p.name.name)
                    .chain(&qualified)
                    .all(|n| super::locals::pure_body_never_writes(&items, n));
            let eff_dt = Self::port_effective_type(&fd.ports, i);
            if let Some(fields) = self.packed_layout_of(eff_dt, w, only_read) {
                struct_binds.push((p.name.name.clone(), (slot, fields)));
            }
            let formal_elems =
                self.packed_formal_elem_layout(Self::port_effective_type(&fd.ports, i), w);
            if let Some(ew) = self.decl_elem_width_in(&p.data_type, Some(&name)) {
                if ew > 0 && w >= ew && w % ew == 0 {
                    if self.decl_outer_dim_unnormalized(&p.data_type) {
                        // The member path carries the declared range. Keep the
                        // legacy zero-based element path disabled for this formal.
                        if formal_elems.is_none() || p.direction != PortDirection::Input {
                            self.bail("Expr_Call_packed_outer_dim");
                            return None;
                        }
                    } else {
                        elem_binds.push((p.name.name.clone(), ew));
                    }
                }
            }
            if let Some(elems) = formal_elems {
                elem_struct_binds.push((p.name.name.clone(), (slot, elems)));
            }
            if matches!(
                p.direction,
                PortDirection::Ref | PortDirection::Output | PortDirection::Inout
            ) {
                ref_writes.push((a.clone(), slot, w));
            }
        }
        // Elaboration rewrites an instantiated module's function body to
        // instance-qualified names, so the body assigns `u0.onehot` and reads
        // `u0.c` while these bindings are keyed on the bare spelling. Bind
        // BOTH, or the inlined body's own result variable resolves to no
        // signal and the enclosing statement bails.
        let qpfx = name.rsplit_once('.').map(|(p, _)| p.to_string());
        let saved_locals = std::mem::take(&mut self.local_var_regs);
        let saved_local_strings = std::mem::take(&mut self.local_var_is_string);
        let saved_local_reals = std::mem::take(&mut self.local_var_is_real);
        let saved_local_arrays = std::mem::take(&mut self.local_var_array);
        let saved_local_elems = std::mem::take(&mut self.local_var_elem);
        let saved_local_structs = std::mem::take(&mut self.local_var_struct);
        let saved_local_struct_elems = std::mem::take(&mut self.local_var_struct_elems);
        // §13.4: the body never sees the caller's unrolled loop constants or
        // register banks, as for an inlined task. An unrolled loop variable
        // shadows every same-named name, so a callee's own `for (int s ...)`
        // tested the caller's `s` and never ended, and a module variable `s`
        // read the caller's loop value.
        let saved_banks = std::mem::take(&mut self.local_array_regs);
        let saved_consts = std::mem::take(&mut self.local_const_vars);
        let saved_const_kinds = std::mem::take(&mut self.local_const_kinds);
        let saved_const_binds = std::mem::take(&mut self.const_var_binds);
        let saved_decl_locals = std::mem::take(&mut self.decl_local_regs);
        for (n, sb) in struct_binds {
            if let Some(pfx) = &qpfx {
                self.local_var_struct
                    .insert(format!("{pfx}.{n}"), sb.clone());
            }
            self.local_var_struct.insert(n, sb);
        }
        for (n, eb) in elem_struct_binds {
            if let Some(pfx) = &qpfx {
                self.local_var_struct_elems
                    .insert(format!("{pfx}.{n}"), eb.clone());
            }
            self.local_var_struct_elems.insert(n, eb);
        }
        for (n, ab) in array_binds {
            if let Some(pfx) = &qpfx {
                self.local_var_array
                    .insert(format!("{pfx}.{n}"), ab.clone());
            }
            self.local_var_array.insert(n, ab);
        }
        for (n, b) in binds {
            if let Some(pfx) = &qpfx {
                self.local_var_regs.insert(format!("{pfx}.{n}"), b);
            }
            self.local_var_regs.insert(n, b);
        }
        for (n, ew) in elem_binds {
            if let Some(pfx) = &qpfx {
                self.local_var_elem.insert(format!("{pfx}.{n}"), ew);
            }
            self.local_var_elem.insert(n, ew);
        }
        for n in &string_formal_names {
            if let Some(pfx) = &qpfx {
                self.local_var_is_string.insert(format!("{pfx}.{n}"));
            }
            self.local_var_is_string.insert(n.clone());
        }
        for n in &real_formal_names {
            if let Some(pfx) = &qpfx {
                self.local_var_is_real.insert(format!("{pfx}.{n}"));
            }
            self.local_var_is_real.insert(n.clone());
        }
        if ret_is_real {
            if let Some(pfx) = &qpfx {
                self.local_var_is_real
                    .insert(format!("{}.{}", pfx, fd.name.name.name));
            }
            self.local_var_is_real.insert(fd.name.name.name.clone());
        }
        if ret_is_string {
            if let Some(pfx) = &qpfx {
                self.local_var_is_string
                    .insert(format!("{}.{}", pfx, fd.name.name.name));
            }
            self.local_var_is_string.insert(fd.name.name.name.clone());
        }
        // The function's own name is its return variable (§13.4.1): give it a
        // register too, so a body that assigns it (possibly across several
        // statements) works exactly like the single-assignment form.
        let ret_slot = self.alloc_reg();
        self.note_local_decl_type(ret_slot, &fd.return_type);
        let ret_init = self.type_default_value_in(&fd.return_type, ret_w, Some(&name));
        self.emit(Insn::LoadConst(ret_slot, Box::new(ret_init)));
        if let Some(kind) = self.inlined_local_kind_of(&fd.return_type, Some(&name)) {
            self.local_kinds.insert(ret_slot, kind);
        } else if !ret_is_real
            && !ret_is_string
            && self.typedef_types.is_some_and(|types| {
                crate::compiler::elaborate::is_type_two_state_resolved(&fd.return_type, types)
            })
        {
            // §6.11.1, §7.2.1: a 2-state packed array or struct result
            // drops x and z on every store (`emit_local_fit`).
            self.two_state_packed_locals.insert(ret_slot);
        } else {
            self.two_state_packed_locals.remove(&ret_slot);
        }
        if let Some(pfx) = &qpfx {
            self.local_var_regs
                .insert(format!("{}.{}", pfx, fd.name.name.name), (ret_slot, ret_w));
        }
        self.local_var_regs
            .insert(fd.name.name.name.clone(), (ret_slot, ret_w));
        if let Some(fields) = self.packed_formal_layout(&fd.return_type, ret_w) {
            if let Some(pfx) = &qpfx {
                self.local_var_struct.insert(
                    format!("{}.{}", pfx, fd.name.name.name),
                    (ret_slot, fields.clone()),
                );
            }
            self.local_var_struct
                .insert(fd.name.name.name.clone(), (ret_slot, fields));
        }
        let callee_pkg = self.inlined_callee_pkg(&name, fd.span, false);
        let saved_hint = self.enter_pkg_callee_scope(callee_pkg.is_some());
        self.inline_pkg_stack.push(callee_pkg);
        // #1991 : same callee-scope attribution and leaf-named
        // `%m` label as the task path (see `compile_struct_call_multi`).
        let saved_labels = std::mem::replace(
            &mut self.m_labels,
            vec![crate::ast::Identifier {
                name: name
                    .rsplit(|c| c == '.' || c == ':')
                    .next()
                    .unwrap_or(name.as_str())
                    .to_string(),
                span: crate::ast::Span::dummy(),
            }],
        );
        self.inline_attr_stack.push(name.clone());
        self.inlining_stack.push(name);
        // AST fallback MUST be off inside an inlined body. `emit_fallback`
        // defers a statement to the AST interpreter, which resolves names
        // through the signal tables — but this body's locals (and the return
        // variable) live in REGISTERS that the interpreter cannot see. A
        // deferred statement therefore reads and writes the wrong storage and
        // its effect is silently lost: a pure helper whose accumulator is
        // updated in a `for` loop returned its initial value instead of the
        // sum, with no fallback counted and no diagnostic. If any statement
        // will not compile, the whole inline has to fail so the caller uses
        // the ordinary (correct) call path.
        let saved_fallback = self.allow_ast_fallback;
        // A function inlined for its effects (above) takes statement
        // fallbacks as an inlined task does: each carries the registers it
        // names (`fb_carry`) or fails the inline.
        self.allow_ast_fallback = impure_inline && saved_fallback;
        let saved_ret = self.inline_ret;
        let saved_ret_jumps = std::mem::take(&mut self.inline_ret_jumps);
        // §12.8: break/continue belong to loops in this subroutine, never
        // the caller. A failed body can leave unfinished loop frames behind.
        let saved_break_patches = std::mem::take(&mut self.loop_break_patches);
        let saved_continue_patches = std::mem::take(&mut self.loop_continue_patches);
        let saved_named_block_patches = std::mem::take(&mut self.named_block_patches);
        self.inline_ret = Some((Some(ret_slot), ret_w));
        let saved_ret_real = std::mem::replace(&mut self.inline_ret_real, ret_is_real);
        let saved_ret_ty = self.inline_ret_ty.replace(fd.return_type.clone());
        let mut ok = self.compile_pure_body(&items);
        self.inline_ret_ty = saved_ret_ty;
        self.inline_ret_real = saved_ret_real;
        // Early returns land HERE — after the body, before the output-formal
        // copy-out, which §13.5.3 performs on every return path.
        let body_end = self.insns.len() as u32;
        for j in std::mem::take(&mut self.inline_ret_jumps) {
            self.insns[j] = Insn::Jump(body_end);
        }
        self.inline_ret = saved_ret;
        self.inline_ret_jumps = saved_ret_jumps;
        self.loop_break_patches = saved_break_patches;
        self.loop_continue_patches = saved_continue_patches;
        self.named_block_patches = saved_named_block_patches;
        self.allow_ast_fallback = saved_fallback;
        self.inlining_stack.pop();
        self.inline_attr_stack.pop();
        self.inline_pkg_stack.pop();
        self.leave_pkg_callee_scope(saved_hint);
        self.m_labels = saved_labels;
        self.local_var_regs = saved_locals;
        self.local_var_is_string = saved_local_strings;
        self.local_var_is_real = saved_local_reals;
        self.local_var_array = saved_local_arrays;
        self.local_var_elem = saved_local_elems;
        self.local_var_struct = saved_local_structs;
        self.local_var_struct_elems = saved_local_struct_elems;
        self.local_array_regs = saved_banks;
        self.local_const_vars = saved_consts;
        self.local_const_kinds = saved_const_kinds;
        self.const_var_binds = saved_const_binds;
        self.decl_local_regs = saved_decl_locals;
        // §13.5.3: copy-out assigns the caller's lvalues after return. Restore
        // its locals and loop constants first, including for indexed targets.
        if ok {
            for (target, value) in output_elements {
                self.emit(Insn::Move(target, value));
            }
            for (target, value, width) in &ref_writes {
                if !self.compile_blocking_target(target, *value, *width) {
                    ok = false;
                    break;
                }
            }
        }
        if !ok {
            if std::env::var_os("XEZIM_PROBE_INLINE").is_some() {
                eprintln!(
                    "[INLINE-FAIL] fn {} reason={}",
                    fd.name.name.name,
                    self.bail_reason.unwrap_or("unknown")
                );
            }
            return None;
        }
        if ret_w > 0 && !ret_is_real {
            self.emit(Insn::Resize(ret_slot, ret_w));
            // §13.4.1, §10.7: the result has the declared return type's sign,
            // not the returned expression's (`return 8'(i * 13)` from a
            // function returning an unsigned packed struct).
            match ret_signed {
                Some(true) => self.emit(Insn::SetSigned(ret_slot)),
                Some(false) => self.emit(Insn::ClearSigned(ret_slot)),
                None => {}
            }
        }
        Some(ret_slot)
    }

    /// Compile the statements of an inlined pure function. Local `VarDecl`s
    /// become register-backed locals; a `return <expr>` assigns the return
    /// register (only valid as the final statement, which is the shape any
    /// combinational helper uses).
    pub(super) fn untyped_param_effective_dt(
        &self,
        signing: &Option<crate::ast::types::Signing>,
        init: Option<&Expression>,
        span: crate::ast::Span,
    ) -> crate::ast::types::DataType {
        use crate::ast::types::{
            DataType, IntegerVectorType, PackedDimension, RealType, Signing, SimpleType,
        };
        if let Some(e) = init {
            if self.expr_is_real_static(e) {
                return DataType::Real {
                    kind: RealType::Real,
                    span,
                };
            }
            if self.expr_is_string_static(e) {
                return DataType::Simple {
                    kind: SimpleType::String,
                    span,
                };
            }
        }
        let w = self
            .params
            .and_then(|p| init.and_then(|e| crate::compiler::elaborate::untyped_param_width(e, p)))
            .unwrap_or(32)
            .max(1);
        let eff_signing = match signing {
            Some(s) => Some(*s),
            None => match (self.params, init) {
                (Some(p), Some(e)) => Some(
                    if crate::compiler::elaborate::untyped_param_is_signed(e, p) {
                        Signing::Signed
                    } else {
                        Signing::Unsigned
                    },
                ),
                _ => Some(Signing::Signed),
            },
        };
        let int_lit = |val: String| {
            Expression::new(
                ExprKind::Number(Box::new(crate::ast::expr::NumberLiteral::Integer {
                    size: Some(32),
                    signed: false,
                    base: crate::ast::expr::NumberBase::Decimal,
                    value: val,
                    cached_val: crate::ast::cache::LiteralCache::new(None),
                })),
                span,
            )
        };
        DataType::IntegerVector {
            kind: IntegerVectorType::Logic,
            signing: eff_signing,
            dimensions: vec![PackedDimension::Range {
                left: Box::new(int_lit((w - 1).to_string())),
                right: Box::new(int_lit("0".to_string())),
                span,
            }],
            span,
        }
    }

    /// §6.21, §6.8: run a class method's static-local initializer once.
    /// The call that finds the subroutine's shared cell unset evaluates the
    /// initializer into `slot` and stores it to the cell at once, so a
    /// re-entrant call (recursion, or a callee calling back) sees it set and
    /// skips it. Every later call skips it; a `frozen` static (never written
    /// after this) also loads its value here, since the dispatch shell does
    /// not seed it. False when the initializer does not compile.
    fn emit_static_local_init(
        &mut self,
        slot: RegId,
        decl: &crate::ast::stmt::VarDeclarator,
        data_type: &crate::ast::types::DataType,
        is_class_handle: bool,
        frozen: bool,
    ) -> bool {
        let Some(expr) = decl.init.as_deref() else {
            return false;
        };
        let name: &str = &decl.name.name;
        let unset = self.alloc_reg();
        self.emit(Insn::MethodStaticUnset(LoadProcessLocalData::boxed(
            unset,
            name.into(),
        )));
        let guard = self.insns.len();
        self.emit(Insn::BranchIfFalse(unset, 0));
        if is_class_handle {
            // As a class-typed automatic local's initializer (Step 6).
            let new_cls = Some(expr)
                .filter(|e| Self::is_new_shape(e))
                .and_then(|_| self.new_type_map.get(name))
                .filter(|cls| {
                    matches!(data_type, crate::ast::types::DataType::TypeReference { name, .. }
                        if name.name.name.rsplit("::").next() == Some(cls.as_str()))
                })
                .cloned();
            let value = match new_cls {
                Some(cls) => self.compile_new_construct(expr, &cls),
                None => self.compile_expr(expr, 0),
            };
            let Some(value) = value else {
                return false;
            };
            self.emit(Insn::Move(slot, value));
        } else {
            // As a scalar automatic local's initializer: the declared
            // type's width, string conversion and real rounding (§6.8).
            let is_real = self.decl_is_real(data_type, None);
            let is_string = self.decl_is_string(data_type, None);
            let width = if is_string {
                0
            } else {
                self.decl_width(data_type)
            };
            let Some(value) = self.compile_expr(expr, width) else {
                return false;
            };
            self.emit(Insn::Move(slot, value));
            if is_string && !self.expr_has_string_type_static(expr) {
                self.emit(Insn::StrOp(StrOpData::boxed(
                    slot,
                    StrOpKind::ToStr,
                    Box::new(vec![slot]),
                )));
            }
            if matches!(self.local_kinds.get(&slot), Some(LocalKind::Int { .. })) {
                self.emit_real_to_int_fit(slot, expr, width);
            }
            if is_real {
                self.emit_to_real(slot);
            } else if width > 0 {
                self.emit(Insn::Resize(slot, width));
                self.emit_local_fit(slot);
            }
        }
        self.emit(Insn::StoreMethodStatic(StoreStaticLocalData::boxed(
            name.into(),
            slot,
        )));
        if frozen {
            let skip_load = self.insns.len();
            self.emit(Insn::Jump(0));
            let load = self.insns.len() as u32;
            self.insns[guard] = Insn::BranchIfFalse(unset, load);
            self.emit(Insn::LoadMethodStatic(LoadProcessLocalData::boxed(
                slot,
                name.into(),
            )));
            let end = self.insns.len() as u32;
            self.insns[skip_load] = Insn::Jump(end);
        } else {
            let end = self.insns.len() as u32;
            self.insns[guard] = Insn::BranchIfFalse(unset, end);
        }
        true
    }

    pub(super) fn compile_stmt_decl_item(
        &mut self,
        stmt_span: crate::ast::Span,
        data_type: &crate::ast::types::DataType,
        lifetime: &Option<crate::ast::types::Lifetime>,
        decl: &crate::ast::stmt::VarDeclarator,
    ) -> bool {
        // §6.21: a declaration hiding a frame array of an enclosing scope
        // keeps the body on the interpreter.
        if self.frame_array_vars.contains_key(decl.name.name.as_str()) {
            self.bail("frame_array_shadowed");
            return false;
        }
        if let Some(done) = self.compile_frame_array_decl(data_type, lifetime, decl) {
            return done;
        }
        if self.method_mode
            && decl.dimensions.is_empty()
            && decl.init.is_none()
            && let crate::ast::types::DataType::Interface { name, .. } = match self.typedef_types {
                Some(types) => {
                    crate::compiler::elaborate::resolve_typedef_chain(data_type, types)
                }
                None => data_type,
            }
        {
            let slot = self.alloc_reg();
            self.vif_registers
                .insert(decl.name.name.clone(), name.name.clone());
            self.local_var_regs
                .insert(decl.name.name.clone(), (slot, 32));
            self.local_kinds.insert(slot, LocalKind::Handle);
            self.emit(Insn::LoadConst(slot, Box::new(Value::zero(32))));
            return true;
        }
        if self.decl_is_shortreal(data_type, None) {
            self.bail("shortreal_local");
            return false;
        }

        // §6.18: an inlined fixed array retains its typedef dimensions.
        // Use the same register bank as an explicitly dimensioned local.
        if decl.dimensions.is_empty()
            && let crate::ast::types::DataType::TypeReference { name, .. } = data_type
            && let Some(table) = self.typedef_unpacked_dims
            && let Some((_, dims)) = self.typedef_entry(table, name, None)
            && !dims.is_empty()
        {
            use crate::ast::types::UnpackedDimension as UD;
            if dims.iter().all(|d| matches!(d, UD::Range { .. } | UD::Expression { .. })) {
                let mut array = decl.clone();
                array.dimensions = dims.clone();
                return self.compile_stmt_decl_item(stmt_span, data_type, lifetime, &array);
            }
            if !self.method_mode {
                self.bail("VarDecl_typedef_collection");
                return false;
            }
        }
        // §6.18: a local declared through a typedef that carries
        // unpacked dims is a collection too. A queue / unsized
        // array without an initializer takes the local-collection
        // path below; any other shape stays on the AST path.
        if decl.dimensions.is_empty()
            && let crate::ast::types::DataType::TypeReference { name: tn, .. } = data_type
            && let Some(dims) = self.typedef_coll_dims.get(&type_name_key(tn))
        {
            use crate::ast::types::UnpackedDimension as UD;
            if self.method_mode
                && decl.init.is_none()
                && dims.len() == 1
                && matches!(dims[0], UD::Queue { .. } | UD::Unsized(_))
            {
                let synth = Statement::new(
                    StatementKind::VarDecl {
                        data_type: data_type.clone(),
                        lifetime: lifetime.clone(),
                        declarators: vec![decl.clone()],
                    },
                    stmt_span,
                );
                self.emit(Insn::InitLocalColl(Box::new((
                    Arc::new(synth),
                    Arc::from("VarDecl_local_coll"),
                ))));
                self.local_coll_names.insert(decl.name.name.clone());
                // §6.16: `typedef string q_t[$]` elements are
                // strings, as a `string q[$]` local's are.
                if self.typedef_coll_strings.contains(&type_name_key(tn)) {
                    self.local_coll_strings.insert(decl.name.name.clone());
                    self.local_coll_elems.remove(&decl.name.name);
                } else {
                    self.local_coll_strings.remove(&decl.name.name);
                    // §7.5, §7.10: the typedef's width and sign are its
                    // element type's; its unpacked dimension adds neither.
                    let elem = (
                        self.decl_width(data_type),
                        self.decl_signedness(data_type, None),
                    );
                    self.local_coll_elems.insert(decl.name.name.clone(), elem);
                }
                return true;
            }
            self.bail("VarDecl_typedef_array");
            return false;
        }
        if !decl.dimensions.is_empty() {
            use crate::ast::types::UnpackedDimension as UD;
            if self.method_mode
                && decl.init.is_none()
                && decl.dimensions.len() == 1
                && matches!(decl.dimensions[0], UD::Queue { .. } | UD::Unsized(_))
            {
                // §7.5, §7.10: a typedef may add an entire row. The
                // scalar collection instructions cannot represent that row.
                if let crate::ast::types::DataType::TypeReference { name, .. } = data_type
                    && (self.typedef_coll_dims.contains_key(&type_name_key(name))
                        || self.typedef_unpacked_dims.is_some_and(|table|
                            table.get(&type_name_key(name)).is_some_and(|dims| !dims.is_empty())))
                {
                    self.bail("unpacked_collection_element");
                    return false;
                }
                let synth = Statement::new(
                    StatementKind::VarDecl {
                        data_type: data_type.clone(),
                        lifetime: lifetime.clone(),
                        declarators: vec![decl.clone()],
                    },
                    stmt_span,
                );
                self.emit(Insn::InitLocalColl(Box::new((
                    Arc::new(synth),
                    Arc::from("VarDecl_local_coll"),
                ))));
                self.local_coll_names.insert(decl.name.name.clone());
                if self.decl_is_string(data_type, None) {
                    self.local_coll_strings.insert(decl.name.name.clone());
                    self.local_coll_elems.remove(&decl.name.name);
                } else {
                    self.local_coll_strings.remove(&decl.name.name);
                    // §7.5, §7.10: the element type is the declared type.
                    let elem = (
                        self.decl_width(data_type),
                        self.decl_signedness(data_type, None),
                    );
                    self.local_coll_elems.insert(decl.name.name.clone(), elem);
                }
                return true;
            }
            // One constant-bounded unpacked dimension, small: a
            // register bank. (`logic [7:0] tmp [0:15]` in an
            // inlined AES shift_rows / rcon table.) Every access
            // must fold to a constant index or the enclosing
            // compile fails and rolls back.
            let dim_bounds = |me: &mut Self, d: &UD| match d {
                UD::Range { left, right, .. } => {
                    let l = me.fold_select_i64(left).and_then(|v| u64::try_from(v).ok());
                    let r = me.fold_select_i64(right).and_then(|v| u64::try_from(v).ok());
                    match (l, r) {
                        (Some(l), Some(r)) => {
                            let (lo, hi) = (l.min(r) as i64, l.max(r) as i64);
                            Some((lo, (hi - lo + 1) as usize, l > r))
                        }
                        _ => None,
                    }
                }
                UD::Expression { expr, .. } => me
                    .fold_select_i64(expr)
                    .and_then(|n| u64::try_from(n).ok())
                    .filter(|&n| n > 0)
                    .map(|n| (0i64, n as usize, false)),
                _ => None,
            };
            // §7.4.2: a two-dimensional local (`real m [0:1][0:1]`, a
            // task's scratch matrix) is one row-major bank; see `cols`.
            let (bounds, cols) = match decl.dimensions.as_slice() {
                [d] => (dim_bounds(self, d), None),
                [d1, d2] => match (dim_bounds(self, d1), dim_bounds(self, d2)) {
                    (Some((lo, rows, desc)), Some((lo2, row_len, desc2))) => (
                        rows.checked_mul(row_len).map(|n| (lo, n, desc)),
                        Some((row_len, lo2, desc2)),
                    ),
                    _ => (None, None),
                },
                _ => (None, None),
            };
            let Some((lo, len, descending)) = bounds.filter(|&(_, n, _)| n <= 256) else {
                self.bail("VarDecl_array");
                return false;
            };
            if decl.init.is_some() {
                self.bail("VarDecl_array_init");
                return false;
            }
            let ew = self.decl_width(data_type);
            let element = self.local_kind_of(data_type, None);
            // A two-dimensional bank holds plain integral or real elements.
            if cols.is_some() && !matches!(element, Some(LocalKind::Real | LocalKind::Int { .. })) {
                self.bail("VarDecl_array2_elem");
                return false;
            }
            // §7.4: the element sign, also for an enum or packed struct.
            let signed = match element {
                Some(LocalKind::Int { signed, .. }) => Some(signed),
                Some(_) => None,
                None => self.elem_type_signedness(data_type, None),
            };
            // §6.11.1: such an element of a 2-state type holds no x or z,
            // as a function's array element does (`bind_local_array`).
            let two_state = element.is_none()
                && self.typedef_types.is_some_and(|types| {
                    crate::compiler::elaborate::is_type_two_state_resolved(data_type, types)
                });
            let base = self.next_reg;
            for _ in 0..len {
                let slot = self.alloc_reg();
                let mut init = self.type_default_value(data_type, ew);
                if let Some(signed) = signed {
                    init.is_signed = signed;
                }
                self.emit(Insn::LoadConst(slot, Box::new(init)));
            }
            let Ok(base) = RegId::try_from(base) else {
                self.bail("VarDecl_array");
                return false;
            };
            self.local_array_types.insert(base, data_type.clone());
            self.local_array_regs.insert(
                decl.name.name.clone(),
                LocalArrayBank {
                    base,
                    width: ew,
                    len,
                    lo,
                    descending,
                    element,
                    signed,
                    two_state,
                    cols,
                },
            );
            return true;
        }
        // §6.16 string local: no declared width — bind at width
        // 0 so no Resize ever lands on it, and mark it for the
        // %s / string-assign paths.
        let is_string = self.decl_is_string(data_type, None);
        let decl_width = if is_string {
            0
        } else {
            self.decl_width(data_type)
        };
        // §6.21: a STATIC local persists across calls — its
        // declaration runs ONCE, initializer included (§6.8). A
        // declarator with an initializer runs it under a guard on the
        // call that finds the shared cell unset (see
        // `emit_static_local_init`); `method_static_inits` says which
        // shapes the block can keep coherent with that cell.
        if self.method_mode && matches!(lifetime, Some(crate::ast::types::Lifetime::Static)) {
            let plan = match &decl.init {
                None => None,
                Some(_) => match self
                    .method_static_inits
                    .get(&(decl.name.span.start as usize))
                    .copied()
                {
                    Some(plan)
                        if self.inlining_stack.is_empty() && (plan.frozen || plan.top_level) =>
                    {
                        Some(plan)
                    }
                    _ => {
                        self.bail("static_local_init");
                        return false;
                    }
                },
            };
            let slot = self.alloc_reg();
            let is_real = self.decl_is_real(data_type, None);
            let is_string = self.decl_is_string(data_type, None);
            let is_class_handle = self.class_local_names.contains(&decl.name.name);
            let (w, default) = if is_class_handle {
                (0, Value::zero(32))
            } else if is_real {
                (0, Value::from_f64(0.0))
            } else {
                let w = if is_string {
                    0
                } else {
                    self.decl_width(data_type)
                };
                (w, self.type_default_value(data_type, w))
            };
            if !is_class_handle && let Some(k) = self.decl_item_kind_of(data_type) {
                self.local_kinds.insert(slot, k);
            }
            if let Some(plan) = plan
                && !self.emit_static_local_init(slot, decl, data_type, is_class_handle, plan.frozen)
            {
                self.bail("VarDecl_init");
                return false;
            }
            if is_class_handle {
                self.method_handle_names.insert(decl.name.name.clone());
            } else {
                if is_real {
                    self.local_var_is_real.insert(decl.name.name.clone());
                }
                if is_string {
                    self.local_var_is_string.insert(decl.name.name.clone());
                }
            }
            self.local_var_regs
                .insert(decl.name.name.clone(), (slot, w));
            self.decl_local_regs.insert(decl.name.name.clone());
            // A frozen static is loaded and stored by the block itself; the
            // dispatch shell seeds and persists the others.
            if !plan.is_some_and(|p| p.frozen) {
                self.method_static_locals
                    .push((decl.name.name.clone(), slot, default));
            }
            return true;
        }
        // Step 6: a CLASS-typed local holds a heap HANDLE in a register.
        if self.method_mode && self.class_local_names.contains(&decl.name.name) {
            let slot = self.alloc_reg();
            let new_cls = decl
                .init
                .as_ref()
                .filter(|e| Self::is_new_shape(e))
                .and_then(|_| self.new_type_map.get(&decl.name.name))
                .filter(|cls| {
                    matches!(data_type, crate::ast::types::DataType::TypeReference { name, .. }
                        if name.name.name.rsplit("::").next() == Some(cls.as_str()))
                })
                .cloned();
            match &decl.init {
                Some(expr) if new_cls.is_some() => {
                    let cls = new_cls.expect("checked");
                    let Some(value) = self.compile_new_construct(expr, &cls) else {
                        self.bail("VarDecl_init");
                        return false;
                    };
                    self.emit(Insn::Move(slot, value));
                }
                Some(expr) => {
                    let Some(value) = self.compile_expr(expr, 0) else {
                        self.bail("VarDecl_init");
                        return false;
                    };
                    self.emit(Insn::Move(slot, value));
                }
                None => {
                    self.emit(Insn::LoadConst(slot, Box::new(Value::zero(32))));
                }
            }
            if self.method_bound_names.contains(&decl.name.name)
                && self.local_var_regs.contains_key(&decl.name.name)
            {
                self.method_shadowing_regs.insert(slot);
            }
            self.local_var_regs
                .insert(decl.name.name.clone(), (slot, 0));
            self.method_handle_names.insert(decl.name.name.clone());
            self.decl_local_regs.insert(decl.name.name.clone());
            return true;
        }
        // §6.12: a `real` local holds a real, whatever its
        // initializer (or its default, 0.0) is.
        let is_real = self.decl_is_real(data_type, None);
        let kind = if is_string {
            Some(LocalKind::Str)
        } else {
            self.decl_item_kind_of(data_type)
        };
        let slot = self.alloc_reg();
        match kind {
            Some(k) => {
                self.local_kinds.insert(slot, k);
            }
            None => {
                self.local_kinds.remove(&slot);
            }
        }
        let width = decl_width;
        match &decl.init {
            Some(expr) => {
                let Some(value) = self.compile_expr(expr, width) else {
                    self.bail("VarDecl_init");
                    return false;
                };
                self.emit(Insn::Move(slot, value));
                if is_string && !self.expr_has_string_type_static(expr) {
                    self.emit(Insn::StrOp(StrOpData::boxed(slot, StrOpKind::ToStr, Box::new(vec![slot]))));
                }
                // §6.8, §6.12.1: `longint t = r;` rounds a real initializer.
                if matches!(kind, Some(LocalKind::Int { .. })) {
                    self.emit_real_to_int_fit(slot, expr, width);
                }
            }
            // §6.21, §6.8: a block local that every path writes whole
            // before reading it (`decl_written_first`) never shows its
            // initial value, so the value is not loaded.
            None if !is_string && self.decl_written_first.contains(&decl.name.name) => {}
            None => {
                let value = if is_real {
                    Value::from_f64(0.0)
                } else {
                    self.type_default_value(data_type, width)
                };
                self.emit(Insn::LoadConst(slot, Box::new(value)));
            }
        }
        let name = &decl.name.name;
        let unloaded = decl.init.is_none() && !is_string && self.decl_written_first.contains(name);
        if is_real {
            if !unloaded {
                self.emit_to_real(slot);
            }
            self.local_var_is_real.insert(name.clone());
        } else {
            self.local_var_is_real.remove(name);
            if width > 0 && !unloaded {
                self.emit(Insn::Resize(slot, width));
                self.emit_local_fit(slot);
            }
        }
        if is_string {
            self.local_var_is_string.insert(name.clone());
        } else {
            self.local_var_is_string.remove(name);
        }
        // §7.4.1, §11.5.1: `logic [7:0][3:0] t; y = t[2];` selects element
        // 2 of the local, as it does of a subroutine's local
        // (`compile_pure_decl`). Without the element width the select
        // compiled as a bit select, and a local named like no design
        // signal has no entry in the design's tables to fall back on.
        match self
            .decl_elem_width(data_type)
            .filter(|&ew| ew > 0 && width >= ew && width % ew == 0)
        {
            Some(ew) => {
                if self.decl_outer_dim_unnormalized(data_type) {
                    self.bail("packed_outer_dim_local");
                    return false;
                }
                self.local_var_elem.insert(name.clone(), ew);
            }
            None => {
                self.local_var_elem.remove(name);
            }
        }
        self.local_var_regs.insert(name.clone(), (slot, width));
        self.record_local_packed_type(slot, data_type);
        if !is_real && width > 0 && !unloaded && !self.local_kinds.contains_key(&slot) {
            // §6.11.1: a 2-state packed array or struct drops the x and z
            // of its initial value.
            self.emit_local_fit(slot);
        }
        if let Some(fields) = self.packed_formal_layout(data_type, width) {
            self.local_var_struct.insert(name.clone(), (slot, fields));
        } else {
            self.local_var_struct.remove(name);
        }
        self.decl_local_regs.insert(name.clone());
        true
    }

    /// The kind of a scalar local a declaration statement binds: an
    /// inlined body's takes any one packed range (`inlined_local_kind_of`);
    /// elsewhere a block local with another range does not compile.
    fn decl_item_kind_of(&mut self, data_type: &crate::ast::types::DataType) -> Option<LocalKind> {
        if self.inlining_stack.is_empty() {
            self.local_kind_of(data_type, None)
        } else {
            self.inlined_local_kind_of(data_type, None)
        }
    }

    fn compile_pure_decl(
        &mut self,
        data_type: &crate::ast::types::DataType,
        d: &crate::ast::stmt::VarDeclarator,
    ) -> bool {
        if self.decl_is_shortreal(data_type, None) {
            self.bail("shortreal_local");
            return false;
        }

        // Step 6: a CLASS-typed local holds a heap HANDLE in a
        // register — default null (0), no resize (handles
        // round-trip untouched), and the name joins
        // `method_handle_names` so `.member` is a heap access.
        if self.class_local_names.contains(&d.name.name) && d.dimensions.is_empty() {
            let slot = self.alloc_reg();
            match &d.init {
                Some(e) => {
                    let Some(v) = self.compile_expr(e, 0) else {
                        return false;
                    };
                    self.emit(Insn::Move(slot, v));
                }
                None => {
                    self.emit(Insn::LoadConst(slot, Box::new(Value::zero(32))));
                }
            }
            self.local_var_regs.insert(d.name.name.clone(), (slot, 0));
            self.method_handle_names.insert(d.name.name.clone());
            return true;
        }
        let is_real = self.decl_is_real(data_type, None);
        // §6.18: implicit dimensions belong to the element type, after
        // any dimensions declared on the local itself.
        let mut shape = d.dimensions.clone();
        if let crate::ast::types::DataType::TypeReference { name, .. } = data_type
            && let Some(table) = self.typedef_unpacked_dims
            && let Some((_, dims)) = self.typedef_entry(
                table, name, self.inlining_stack.last().map(String::as_str),
            )
        {
            shape.extend_from_slice(dims);
        }
        if !shape.is_empty() {
            // A SMALL fixed-shape local array (`real row
            // [0:3]`) — the working-buffer shape every
            // interpolation helper uses — becomes one
            // register per element; a dynamic index selects
            // by compare/branch chain (see
            // `compile_local_array_read`). Anything else
            // (queues, big or non-constant shapes) keeps the
            // AST path.
            if d.init.is_some()
                || !self.bind_local_array(&d.name.name, &shape, data_type, is_real)
            {
                self.bail("Expr_Call_local_array");
                return false;
            }
            return true;
        }
        let is_string = self.decl_is_string(data_type, None);
        let w = if is_string {
            0
        } else {
            self.decl_width(data_type)
        };
        let slot = self.alloc_reg();
        let kind = self.inlined_local_kind_of(data_type, None);
        match &d.init {
            Some(e) => {
                let Some(v) = self.compile_expr(e, w) else {
                    return false;
                };
                self.emit(Insn::Move(slot, v));
                if is_string && !self.expr_has_string_type_static(e) {
                    self.emit(Insn::StrOp(StrOpData::boxed(slot, StrOpKind::ToStr, Box::new(vec![slot]))));
                }
                // §6.8, §6.12.1: `longint t = r;` rounds a real initializer.
                if matches!(kind, Some(LocalKind::Int { .. })) {
                    self.emit_real_to_int_fit(slot, e, w);
                }
            }
            None => {
                let init = self.type_default_value(data_type, w);
                self.emit(Insn::LoadConst(slot, Box::new(init)));
            }
        }
        if is_real {
            self.local_var_is_real.insert(d.name.name.clone());
            self.emit_to_real(slot);
        } else if w > 0 {
            self.emit(Insn::Resize(slot, w));
        }
        if is_string {
            self.local_var_is_string.insert(d.name.name.clone());
        }
        if let Some(ew) = self.decl_elem_width(data_type) {
            if ew > 0 && w >= ew && w % ew == 0 {
                if self.decl_outer_dim_unnormalized(data_type) {
                    self.bail("Expr_Call_packed_outer_dim");
                    return false;
                }
                self.local_var_elem.insert(d.name.name.clone(), ew);
            }
        }
        if let Some(k) = kind {
            self.local_kinds.insert(slot, k);
            self.emit_local_fit(slot);
        }
        self.local_var_regs.insert(d.name.name.clone(), (slot, w));
        self.record_local_packed_type(slot, data_type);
        if kind.is_none() && !is_real && w > 0 {
            // §6.11.1: a 2-state packed array or struct drops the x and z
            // of its initial value.
            self.emit_local_fit(slot);
        }
        if let Some(fields) = self.packed_formal_layout(data_type, w) {
            self.local_var_struct
                .insert(d.name.name.clone(), (slot, fields));
        } else {
            self.local_var_struct.remove(&d.name.name);
        }
        true
    }

    fn compile_pure_body(&mut self, items: &[Statement]) -> bool {
        // The body's own statements decide where its calls may inline.
        let saved_impure = std::mem::replace(&mut self.impure_inline_ok, false);
        let ok = self.compile_pure_body_items(items);
        self.impure_inline_ok = saved_impure;
        ok
    }

    fn compile_pure_body_items(&mut self, items: &[Statement]) -> bool {
        for st in items {
            match &st.kind {
                StatementKind::VarDecl {
                    data_type,
                    declarators,
                    ..
                } => {
                    if self.method_mode && self.class_alias_dynamic_width(data_type) {
                        self.bail("class_alias_runtime_width");
                        return false;
                    }
                    for d in declarators {
                        if !self.compile_pure_decl(data_type, d) {
                            return false;
                        }
                    }
                }
                StatementKind::ParamDecl {
                    data_type,
                    declarators,
                    ..
                } => {
                    if self.method_mode && self.class_alias_dynamic_width(data_type) {
                        self.bail("class_alias_runtime_width");
                        return false;
                    }
                    let untyped = matches!(
                        data_type,
                        crate::ast::types::DataType::Implicit { dimensions, .. }
                            if dimensions.is_empty()
                    );
                    for d in declarators {
                        let eff_dt = if untyped
                            && let crate::ast::types::DataType::Implicit { signing, .. } = data_type
                        {
                            Some(self.untyped_param_effective_dt(
                                signing,
                                d.init.as_deref(),
                                st.span,
                            ))
                        } else {
                            None
                        };
                        let dt = eff_dt.as_ref().unwrap_or(data_type);
                        if !self.compile_pure_decl(dt, d) {
                            return false;
                        }
                    }
                }
                // `return` — early or final — compiles via compile_stmt's
                // Return arm (result move + jump patched by the caller).
                StatementKind::Return(_) => {
                    if !self.compile_stmt(st) {
                        return false;
                    }
                }
                _ => {
                    if !self.compile_stmt(st) {
                        return false;
                    }
                }
            }
        }
        true
    }

    /// The result, formals and every local of `fd` are plain integral
    /// vectors or atoms, `bit`/`logic` scalars, or reals (see the
    /// effectful-inline admission in `compile_pure_call`).
    fn impure_inline_types_ok(fd: &FunctionDeclaration) -> bool {
        use crate::ast::types::DataType as DT;
        fn plain(dt: &DT) -> bool {
            matches!(
                dt,
                DT::IntegerVector { .. } | DT::IntegerAtom { .. } | DT::Real { .. } | DT::Implicit { .. }
            )
        }
        fn stmt_ok(st: &Statement) -> bool {
            match &st.kind {
                StatementKind::VarDecl {
                    data_type,
                    declarators,
                    ..
                } => plain(data_type) && declarators.iter().all(|d| d.dimensions.is_empty()),
                StatementKind::ParamDecl { .. } => true,
                StatementKind::SeqBlock { stmts, .. } | StatementKind::ParBlock { stmts, .. } => {
                    stmts.iter().all(stmt_ok)
                }
                StatementKind::If {
                    then_stmt,
                    else_stmt,
                    ..
                } => stmt_ok(then_stmt) && else_stmt.as_ref().is_none_or(|e| stmt_ok(e)),
                StatementKind::Case { items, .. } => items.iter().all(|it| stmt_ok(&it.stmt)),
                StatementKind::For { init, body, .. } => {
                    init.iter().all(|fi| match fi {
                        ForInit::VarDecl { data_type, .. } => plain(data_type),
                        ForInit::Assign { .. } => true,
                    }) && stmt_ok(body)
                }
                StatementKind::Foreach { body, .. }
                | StatementKind::While { body, .. }
                | StatementKind::DoWhile { body, .. }
                | StatementKind::Repeat { body, .. }
                | StatementKind::Forever { body } => stmt_ok(body),
                _ => true,
            }
        }
        (plain(&fd.return_type) || matches!(fd.return_type, DT::Void(_)))
            && fd
                .ports
                .iter()
                .all(|p| plain(&p.data_type) && p.dimensions.is_empty())
            && fd.items.iter().all(stmt_ok)
    }

    /// §11.3, §11.4.7, §11.4.11: every call in `e` is evaluated exactly once
    /// and in left-to-right order when `e` runs: none sits in an arm of a
    /// conditional (a condition with x/z evaluates both arms) or in the
    /// arguments of a system call other than a cast. The right operand of `&&`, `||` and `->` qualifies:
    /// it is lowered once, under the left operand's branch.
    pub(super) fn calls_evaluated_once(e: &Expression) -> bool {
        match &e.kind {
            ExprKind::Call(c) => c.args.iter().all(Self::calls_evaluated_once),
            ExprKind::Paren(x) => Self::calls_evaluated_once(x),
            ExprKind::Unary { operand, .. } => Self::calls_evaluated_once(operand),
            ExprKind::Binary { left, right, .. } => {
                Self::calls_evaluated_once(left) && Self::calls_evaluated_once(right)
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                Self::calls_evaluated_once(condition)
                    && !Self::expr_has_effect(then_expr)
                    && !Self::expr_has_effect(else_expr)
            }
            ExprKind::Index { expr, index } => {
                Self::calls_evaluated_once(expr) && Self::calls_evaluated_once(index)
            }
            // §6.24.1: a cast evaluates its operand once.
            ExprKind::SystemCall(c)
                if matches!(
                    c.name.as_str(),
                    "$__xz_size_cast" | "$__xz_type_cast" | "$__xz_named_cast" | "$signed" | "$unsigned"
                ) =>
            {
                c.args.iter().all(Self::calls_evaluated_once)
            }
            _ => !Self::expr_has_effect(e),
        }
    }

    pub(super) fn try_inline_task(&mut self, task_name: &str) -> bool {
        self.try_inline_task_args(task_name, &[], None)
    }

    /// Inline a non-blocking task call, arguments included. Input formals
    /// bind the actual's value to a register-backed local; output formals get
    /// a default-initialized register and are copied back to the caller's
    /// lvalue on return (§13.5.3 — an output does not read its actual).
    /// Everything is rolled back on failure, so a task the compiler cannot
    /// handle costs nothing and keeps the AST path.
    ///
    /// This is what lets a task-structured FSM compile at all: an AES round
    /// (`sub_bytes(); shift_rows(); mix_columns(); add_round_key(round+1);`)
    /// was ONE interpreted 280µs block per clock because a single call with
    /// an argument bailed the whole always_ff.
    /// `raw`, when given, is the call's source spelling (the hierarchical
    /// name as written, e.g. `i0.f_bare`); it feeds the callee-scope
    /// attribution recorded on `inline_attr_stack` — see that field.
    pub(super) fn try_inline_task_args(
        &mut self,
        task_name: &str,
        args: &[Expression],
        raw: Option<&str>,
    ) -> bool {
        if self.inlining_stack.len() >= MAX_INLINE_DEPTH {
            return false;
        }
        let called = task_name;
        let scoped;
        let task_name = if called.contains(['.', ':']) {
            task_name
        } else {
            let Some(key) = self.inlined_body_callee(task_name.to_string()) else {
                return false;
            };
            scoped = key;
            &scoped
        };
        if self.inlining_stack.iter().any(|n| n == task_name) {
            return false;
        }
        // §13.4.1: a VOID function called as a statement is a task enable in
        // all but name — inline it through the same machinery. (Non-void
        // returns would need a result variable; those stay on the AST.)
        let (ports, body, lifetime): (
            Vec<crate::ast::decl::FunctionPort>,
            crate::ast::shared_vec::SharedVec<Statement>,
            Option<crate::ast::types::Lifetime>,
        ) = if let Some(td) = self.tasks.and_then(|t| t.get(task_name)) {
            let body = self
                .materialize_deferred_task(task_name, td)
                .unwrap_or_else(|| td.items.clone());
            (td.ports.clone(), body, td.lifetime)
        } else if let Some(fd) = self.functions.and_then(|f| f.get(task_name)) {
            if !matches!(fd.return_type, crate::ast::types::DataType::Void(_)) {
                return false;
            }
            let body = self
                .materialize_deferred_fn(task_name, fd)
                .unwrap_or_else(|| fd.items.clone());
            (fd.ports.clone(), body, fd.lifetime)
        } else {
            return false;
        };
        if self.selects_offset_range_var(&ports, None, &body) {
            return false;
        }
        // §13.3.1: a STATIC subroutine's variables — its locals and output
        // formals — keep their values between calls; an inline gives each
        // call fresh registers. That differs only for a variable whose value
        // can carry from one call to the next (`static_local_carries`): one
        // written whole on every path before it is read behaves the same
        // either way, so the call still inlines. No written lifetime is
        // static; elaboration marks a subroutine of an `automatic` module
        // automatic (§13.3.1).
        if !matches!(lifetime, Some(crate::ast::types::Lifetime::Automatic))
            && (ports.iter().any(|p| {
                !matches!(p.direction, PortDirection::Input)
                    && Self::static_local_carries(&p.name.name, Some(&p.data_type), &body)
            }) || (body.iter().any(Self::stmt_declares) && Self::stmts_carry_static(&body)))
        {
            return false;
        }
        // §6.21: so does a static variable of any subroutine — a local of a
        // subroutine with the default (static) lifetime, or one declared
        // `static` in an automatic subroutine — when its value can be read
        // before the call writes it.
        if Self::body_has_carried_static(
            &body,
            matches!(lifetime, Some(crate::ast::types::Lifetime::Automatic)),
        ) {
            return false;
        }
        if ports.len() != args.len()
            || ports.iter().any(|p| {
                !matches!(p.direction, PortDirection::Input | PortDirection::Output)
                    || !p.dimensions.is_empty()
            })
        {
            return false;
        }
        // Process-FSM mode inlines BLOCKING task bodies too — their waits
        // compile to Wait insns like any other statement, and the register-
        // backed formals live in the process frame across suspensions.
        if !self.allow_waits && body.iter().any(Self::stmt_is_blocking) {
            return false;
        }
        let start = self.insns.len();
        let start_reg = self.next_reg;
        let qpfx = task_name.rsplit_once('.').map(|(p, _)| p.to_string());

        // Evaluate input actuals in the CALLER's scope, before any binding.
        let mut binds: Vec<(String, (RegId, u32))> = Vec::with_capacity(ports.len());
        let mut struct_binds: Vec<(String, (RegId, Vec<(String, FormalMember)>))> = Vec::new();
        let mut elem_struct_binds: Vec<(String, (RegId, FormalStructElems))> = Vec::new();
        let mut out_writes: Vec<(Expression, RegId, u32)> = Vec::new();
        let mut ok = true;
        let mut string_formals: Vec<String> = Vec::new();
        let mut real_formals: Vec<String> = Vec::new();
        for (i, (p, a)) in ports.iter().zip(args).enumerate() {
            let eff_dt = Self::port_effective_type(&ports, i);
            // §6.16 string formal: no declared width, so no Resize — a
            // resize would truncate the front of the text.
            let is_string = self.decl_is_string(eff_dt, Some(task_name));
            let is_real = self.decl_is_real(eff_dt, Some(task_name));
            let w = if is_string {
                0
            } else {
                self.port_effective_width(&ports, i, Some(task_name))
            };
            let kind = if is_string {
                Some(LocalKind::Str)
            } else {
                self.inlined_local_kind_of(eff_dt, Some(task_name))
            };
            let slot = self.alloc_reg();
            match kind {
                Some(k) => {
                    self.local_kinds.insert(slot, k);
                }
                None => {
                    self.local_kinds.remove(&slot);
                }
            }
            if matches!(p.direction, PortDirection::Output) {
                if is_string {
                    ok = false;
                    break;
                }
                // §13.5.3: an output starts at its type's default.
                let init = if is_real {
                    Value::from_f64(0.0)
                } else {
                    self.type_default_value_in(eff_dt, w, Some(task_name))
                };
                self.emit(Insn::LoadConst(slot, Box::new(init)));
                out_writes.push((a.clone(), slot, w));
            } else {
                match self.compile_expr(a, w) {
                    Some(v) => self.emit(Insn::Move(slot, v)),
                    None => {
                        ok = false;
                        break;
                    }
                }
            }
            if is_real {
                // §13.3.1: an integral actual CONVERTS to a real formal.
                self.emit_to_real(slot);
                real_formals.push(p.name.name.clone());
            } else if w > 0 {
                self.emit(Insn::Resize(slot, w));
                self.emit_local_fit(slot);
            }
            if is_string {
                string_formals.push(p.name.name.clone());
            }
            self.note_local_decl_type(slot, eff_dt);
            if let Some(fields) = self.packed_formal_layout(eff_dt, w) {
                struct_binds.push((p.name.name.clone(), (slot, fields)));
            }
            if let Some(elems) = self.packed_formal_elem_layout(eff_dt, w) {
                elem_struct_binds.push((p.name.name.clone(), (slot, elems)));
            }
            binds.push((p.name.name.clone(), (slot, w)));
        }

        if ok {
            // The body sees its own formals and locals and the module scope —
            // never the CALLER's locals, loop constants or register banks
            // (§13: a subroutine body is its own scope). Inheriting them let a
            // body's module-variable `cnt` resolve to a caller local `cnt`.
            let saved_locals = std::mem::take(&mut self.local_var_regs);
            let saved_local_strings = std::mem::take(&mut self.local_var_is_string);
            let saved_local_reals = std::mem::take(&mut self.local_var_is_real);
            let saved_local_elems = std::mem::take(&mut self.local_var_elem);
            let saved_local_structs = std::mem::take(&mut self.local_var_struct);
            let saved_local_struct_elems = std::mem::take(&mut self.local_var_struct_elems);
            let saved_local_arrays = std::mem::take(&mut self.local_var_array);
            let saved_banks = std::mem::take(&mut self.local_array_regs);
            let saved_consts = std::mem::take(&mut self.local_const_vars);
            let saved_const_kinds = std::mem::take(&mut self.local_const_kinds);
            let saved_const_binds = std::mem::take(&mut self.const_var_binds);
            let saved_decl_locals = std::mem::take(&mut self.decl_local_regs);
            let saved_loop_depth = std::mem::replace(&mut self.reg_var_loop_depth, 0);
            // `%m` inside the body names the task: a scope-printing fallback
            // is wrapped in a block carrying the task's own name.
            let leaf = called.rsplit(['.', ':']).next().unwrap_or(called);
            let saved_labels = std::mem::replace(
                &mut self.m_labels,
                vec![crate::ast::Identifier {
                    name: leaf.to_string(),
                    span: crate::ast::Span::dummy(),
                }],
            );
            let callee_pkg = match self.tasks.and_then(|t| t.get(task_name)) {
                Some(td) => self.inlined_callee_pkg(task_name, td.span, true),
                None => self
                    .functions
                    .and_then(|f| f.get(task_name))
                    .and_then(|fd| self.inlined_callee_pkg(task_name, fd.span, false)),
            };
            // A body declared in another scope prints that scope's `%m`, runs
            // on its timescale and (a package's, §26.3) names what it declares;
            // no fallback may be emitted inside it.
            let foreign =
                callee_pkg.is_some() || qpfx.as_deref() != self.scope_hint.as_deref();
            self.inline_foreign += foreign as u32;
            // Formals shadow for the body only. The qualified spellings cover
            // elaboration's instance-rewritten bodies, same as pure calls.
            for (n, sb) in struct_binds {
                if let Some(pfx) = &qpfx {
                    self.local_var_struct
                        .insert(format!("{pfx}.{n}"), sb.clone());
                }
                self.local_var_struct.insert(n, sb);
            }
            for (n, eb) in elem_struct_binds {
                if let Some(pfx) = &qpfx {
                    self.local_var_struct_elems
                        .insert(format!("{pfx}.{n}"), eb.clone());
                }
                self.local_var_struct_elems.insert(n, eb);
            }
            for (n, b) in &binds {
                if let Some(pfx) = &qpfx {
                    self.local_var_regs.insert(format!("{pfx}.{n}"), *b);
                }
                self.local_var_regs.insert(n.clone(), *b);
            }
            for n in &string_formals {
                if let Some(pfx) = &qpfx {
                    self.local_var_is_string.insert(format!("{pfx}.{n}"));
                }
                self.local_var_is_string.insert(n.clone());
            }
            for n in &real_formals {
                if let Some(pfx) = &qpfx {
                    self.local_var_is_real.insert(format!("{pfx}.{n}"));
                }
                self.local_var_is_real.insert(n.clone());
            }
            // A statement the compiler cannot handle falls back to the
            // interpreter carrying the formals and locals it names (see
            // `fb_carry`); one that cannot be carried fails the inline, and
            // the call keeps the ordinary interpreted path.
            let saved_hint = self.enter_pkg_callee_scope(callee_pkg.is_some());
            self.inline_pkg_stack.push(callee_pkg);
            // #1991 : the spelling this call was reached through.
            // A dotted raw names the target itself (its prefix is the
            // declaring instance or package); the bare attempt that wins
            // after a dotted raw failed keeps the raw for the same reason.
            // A bare call resolves in the scope the body runs in, so it
            // inherits the enclosing inline's spelling prefix; with none,
            // the caller's own scope renders it (caller-relative).
            let attr = match raw {
                Some(r) if r != called => r.to_string(),
                Some(r) if r.contains('.') => r.to_string(),
                _ => self
                    .inline_attr_stack
                    .last()
                    .and_then(|a| a.rsplit_once('.').or_else(|| a.rsplit_once("::")))
                    .map(|(p, _)| format!("{p}.{called}"))
                    .unwrap_or_else(|| called.to_string()),
            };
            self.inline_attr_stack.push(attr);
            self.inlining_stack.push(task_name.to_string());
            let saved_ret = self.inline_ret;
            let saved_ret_jumps = std::mem::take(&mut self.inline_ret_jumps);
            // Keep the caller's loop fixups out of the task's body, including
            // when a failed lowering leaves unfinished loop frames behind.
            let saved_break_patches = std::mem::take(&mut self.loop_break_patches);
            let saved_continue_patches = std::mem::take(&mut self.loop_continue_patches);
            let saved_named_block_patches = std::mem::take(&mut self.named_block_patches);
            self.inline_ret = Some((None, 0));
            for st in &body {
                if !self.compile_stmt(st) {
                    ok = false;
                    break;
                }
            }
            // `return;` sites jump here, BEFORE the §13.5.3 output copy-out.
            let body_end = self.insns.len() as u32;
            for j in std::mem::take(&mut self.inline_ret_jumps) {
                self.insns[j] = Insn::Jump(body_end);
            }
            self.inline_ret = saved_ret;
            self.inline_ret_jumps = saved_ret_jumps;
            self.loop_break_patches = saved_break_patches;
            self.loop_continue_patches = saved_continue_patches;
            self.named_block_patches = saved_named_block_patches;
            self.inlining_stack.pop();
            self.inline_attr_stack.pop();
            self.inline_pkg_stack.pop();
            self.leave_pkg_callee_scope(saved_hint);
            self.inline_foreign -= foreign as u32;
            self.m_labels = saved_labels;
            self.local_var_regs = saved_locals;
            self.local_var_is_string = saved_local_strings;
            self.local_var_is_real = saved_local_reals;
            self.local_var_elem = saved_local_elems;
            self.local_var_struct = saved_local_structs;
            self.local_var_struct_elems = saved_local_struct_elems;
            self.local_var_array = saved_local_arrays;
            self.local_array_regs = saved_banks;
            self.local_const_vars = saved_consts;
            self.local_const_kinds = saved_const_kinds;
            self.const_var_binds = saved_const_binds;
            self.decl_local_regs = saved_decl_locals;
            self.reg_var_loop_depth = saved_loop_depth;
            // The copy-out targets are the CALLER's lvalues, resolved in the
            // caller's scope: with the formals still bound, an actual named
            // like its formal (`t1(cyc, o)` into `output int o`) wrote the
            // formal's own register and the caller's `o` never changed.
            if ok {
                for (target, value, width) in &out_writes {
                    if !self.compile_blocking_target(target, *value, *width) {
                        ok = false;
                        break;
                    }
                }
            }
        }
        if !ok {
            if std::env::var_os("XEZIM_PROBE_INLINE").is_some() {
                eprintln!(
                    "[INLINE-FAIL] task {} reason={}",
                    task_name,
                    self.bail_reason.unwrap_or("unknown")
                );
            }
            // A half-emitted body writes REAL signals — roll everything back.
            self.truncate_insns(start);
            self.next_reg = start_reg;
            return false;
        }
        self.tasks_inlined += 1;
        true
    }

    /// Conservative structural test for loop bodies that the NEW for-loop
    /// compilation capabilities (register-backed `for (int i...)` vars and
    /// signal-backed `i++` steps) are allowed to handle. Nested indexing,
    /// member access, and non-assign statements go through addressing paths
    /// whose register/loop-var handling is not yet audited — those loops
    /// keep the old whole-loop AST fallback. Never regresses: these bodies
    /// always fell back before the new capabilities existed.
    /// Is this expression compilable inside a register-backed loop body?
    /// No member access anywhere; everything else resolves through
    /// `compile_expr`'s normal paths.
    fn expr_loop_simple(&self, e: &Expression) -> bool {
        match &e.kind {
            // Packed-struct member reads are lowered to bit slices. Unsupported
            // member shapes still fail strict compilation later, which rolls
            // the whole register-backed loop back to the interpreter.
            ExprKind::MemberAccess(bx_member_access) => { let expr = &bx_member_access.expr; self.expr_loop_simple(expr) },
            ExprKind::Unary { operand, .. } | ExprKind::Paren(operand) => {
                self.expr_loop_simple(operand)
            }
            ExprKind::Binary { left, right, .. } => {
                self.expr_loop_simple(left) && self.expr_loop_simple(right)
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                self.expr_loop_simple(condition)
                    && self.expr_loop_simple(then_expr)
                    && self.expr_loop_simple(else_expr)
            }
            ExprKind::Index { expr, index } => {
                self.expr_loop_simple(expr) && self.expr_loop_simple(index)
            }
            ExprKind::RangeSelect(bx_range_select) => {let (expr, left, right) = (&bx_range_select.expr, &bx_range_select.left, &bx_range_select.right);
                self.expr_loop_simple(expr)
                    && self.expr_loop_simple(left)
                    && self.expr_loop_simple(right)
            }
            ExprKind::SystemCall(bx_system_call) => {let args = &bx_system_call.args;
                args.iter().all(|a| self.expr_loop_simple(a))
             },
            ExprKind::Concatenation(args) => {
                args.iter().all(|a| self.expr_loop_simple(a))
             }
            // A call to a function `compile_pure_call` can INLINE is fine:
            // it becomes ordinary expression code with no call at all. This
            // gate used to reject every call, so one helper in a loop body
            // (`vec[i] <= onehot(code[i])` — a ubiquitous RTL shape) dragged
            // the whole loop, and every instance of the enclosing module,
            // onto the AST interpreter. Being optimistic is safe: a body that
            // fails to compile later bails the loop exactly as before,
            // because `StmtFallback` cannot be emitted while
            // `reg_var_loop_depth > 0`.
            ExprKind::Call(bx_call) => {let (func, args) = (&bx_call.func, &bx_call.args);
                args.iter().all(|a| self.expr_loop_simple(a))
                    // A PURE string method (.len/.getc/.substr/... on a
                    // string object) lowers to a single StrOp with no call at
                    // all, exactly like an inlinable free function. Optimistic
                    // admission is safe for the same reason: a body that then
                    // fails to compile bails the whole loop, because
                    // StmtFallback cannot be emitted while reg_var_loop_depth
                    // > 0.
                    && (self.call_is_inlinable(func, args)
                        || self.string_method_shape(func, func.span).is_some())
            }
            _ => true,
        }
    }

    /// Would `compile_pure_call` accept this call? Mirrors its admission
    /// tests (single-segment callee, arity, supported scalar formals,
    /// argument-pure body, nothing that suspends) so the loop gate and the
    /// compiler agree on what "call-free after inlining" means.
    fn call_is_inlinable(&self, func: &Expression, args: &[Expression]) -> bool {
        // §26.3: a package-scoped callee (`pkg::f(...)`) resolves to the
        // same function-table entry `compile_pure_call` inlines, and its
        // body may read what `compile_pure_call` lets it read (a package
        // parameter). Only the bare form was looked up here, and only with
        // the strict purity rule, so one such call in a loop body sent the
        // whole loop to the interpreter (For_init_vardecl).
        let Some(name) = self.resolve_sra_callee(func) else {
            return false;
        };
        let Some(fd_ref) = self.functions.and_then(|f| f.get(&name)) else {
            return false;
        };
        let mut owned_fd;
        let fd = if let Some(items) = self.materialize_deferred_fn(&name, fd_ref) {
            owned_fd = fd_ref.clone();
            owned_fd.items = items;
            &owned_fd
        } else {
            fd_ref
        };
        if fd.ports.len() != args.len()
            || fd.ports.iter().any(|p| {
                !matches!(p.direction, PortDirection::Input | PortDirection::Ref)
                    || !p.dimensions.is_empty()
            })
        {
            return false;
        }
        if !self.fn_is_pure_in_ext(fd, &name, self.callee_ext_reads_ok(&name)) {
            return false;
        }
        let items: Vec<Statement> = match fd.items.as_slice() {
            [one] => match &one.kind {
                StatementKind::SeqBlock { stmts, .. } => stmts.to_vec(),
                _ => vec![one.clone()],
            },
            other => other.to_vec(),
        };
        !items.iter().any(Self::stmt_is_blocking)
            && !self.selects_offset_range_var(
                &fd.ports,
                Some((fd.name.name.name.as_str(), &fd.return_type)),
                &items,
            )
    }

    /// `q.pop_front()` / `q.pop_back()` on a plain (possibly dotted) name,
    /// under any parentheses.
    fn is_queue_pop_call(e: &Expression) -> bool {
        let mut e = e;
        while let ExprKind::Paren(inner) = &e.kind {
            e = inner;
        }
        let ExprKind::Call(bx_call1) = &e.kind else {
            return false;
        };let (func, args) = (&bx_call1.func, &bx_call1.args);
        if !args.is_empty() {
            return false;
        }
        let plain = |h: &crate::ast::expr::HierarchicalIdentifier| {
            h.path.iter().all(|s| s.selects.is_empty())
        };
        let (method, recv_ok) = match &func.kind {
            ExprKind::Ident(h) if h.path.len() >= 2 => {
                (h.path.last().map(|s| s.name.name.as_str()), plain(h))
            }
            ExprKind::MemberAccess(bx_member_access1) => { let (expr, member) = (&bx_member_access1.expr, &bx_member_access1.member); (
                Some(member.name.as_str()),
                matches!(&expr.kind, ExprKind::Ident(h) if plain(h)),
            ) },
            _ => (None, false),
        };
        recv_ok && matches!(method, Some("pop_front" | "pop_back"))
    }

    pub(super) fn for_body_is_simple(&self, stmt: &Statement) -> bool {
        self.for_body_is_simple_with(stmt, false, false)
    }

    /// `for_body_is_simple`, also admitting (`local_parts`) a part-select
    /// store into a register-backed local (`tmp[(i*8)+:8] = v`), which
    /// `compile_local_select_store` lowers with a run-time base. Only loops
    /// the unroller cannot take ask for it (a loop variable initialised from
    /// a run-time value): a constant-bound loop keeps unrolling into
    /// constant selects. `const_parts` admits a constant part-select store
    /// into a signal (`v[7:0] = a[i]`), also only where the unroller comes
    /// first.
    pub(super) fn for_body_is_simple_with(
        &self,
        stmt: &Statement,
        local_parts: bool,
        const_parts: bool,
    ) -> bool {
        let expr_simple = |e: &Expression| -> bool { self.expr_loop_simple(e) };
        let lv_simple = |e: &Expression| -> bool {
            match &e.kind {
                // §11.5.1: a constant part-select of a signal
                // (`v[W-1:0] = a[i]`) is stored by the same range-store code
                // as outside a loop. Without this, a loop too long to unroll
                // ran every iteration on the AST interpreter.
                ExprKind::RangeSelect(bx_range_select0)
                    if const_parts
                        && matches!(&bx_range_select0.expr.kind, ExprKind::Ident(h)
                        if h.path.iter().all(|s| s.selects.is_empty())
                            && !(h.root.is_none()
                                && h.path.len() == 1
                                && self.local_var_regs.contains_key(h.path[0].name.name.as_str())))
                        && self.fold_const(&bx_range_select0.left).is_some()
                        && self.fold_const(&bx_range_select0.right).is_some() =>
                {
                    true
                }
                ExprKind::RangeSelect(bx_range_select1) if local_parts => {let (expr, left, right) = (&bx_range_select1.expr, &bx_range_select1.left, &bx_range_select1.right);
                    matches!(&expr.kind, ExprKind::Ident(h)
                        if h.root.is_none()
                            && h.path.len() == 1
                            && h.path[0].selects.is_empty()
                            && self.local_var_regs.contains_key(h.path[0].name.name.as_str()))
                        && expr_simple(left)
                        && expr_simple(right)
                }
                ExprKind::Ident(h) => h.path.iter().all(|s| s.selects.is_empty()),
                ExprKind::Index { expr, index } => {
                    (matches!(&expr.kind, ExprKind::Ident(h)
                        if h.path.iter().all(|s| s.selects.is_empty()))
                        // `a[i][j]` on a 2-D unpacked array — the store arm
                        // lowers it to the same row-major flat index the read
                        // uses.
                        || matches!(&expr.kind, ExprKind::Index { expr: b, index: bi }
                            if matches!(&b.kind, ExprKind::Ident(h)
                                if h.path.iter().all(|s| s.selects.is_empty()))
                                && expr_simple(bi)))
                        && expr_simple(index)
                }
                // `arr[i].m` / `s.m` on a packed struct: the assign arms
                // splice the member's static bit range, so the same two base
                // shapes above are what they can resolve.
                ExprKind::MemberAccess(bx_member_access2) => { let expr = &bx_member_access2.expr; match &expr.kind {
                    ExprKind::Ident(h) => h.path.iter().all(|s| s.selects.is_empty()),
                    ExprKind::Index { expr: base, index } => {
                        matches!(&base.kind, ExprKind::Ident(h)
                            if h.path.iter().all(|s| s.selects.is_empty()))
                            && expr_simple(index)
                    }
                    _ => false,
                } },
                _ => false,
            }
        };
        fn lv_base_name(e: &Expression) -> Option<&str> {
            match &e.kind {
                ExprKind::Index { expr, .. } => match &expr.kind {
                    ExprKind::Ident(h) => h.path.last().map(|s| s.name.name.as_str()),
                    // 2-D: peel the outer index and ask again, or widening
                    // lv_simple above smuggles `m[i][j] <= m[i][j]+1` past the
                    // alias guard.
                    ExprKind::Index { .. } => lv_base_name(expr),
                    _ => None,
                },
                // See through `.m` so `arr[i].m <= arr[i].m + 1` still reaches
                // the self-read audit below — widening lv_simple without this
                // would let exactly the aliasing case it guards slip through.
                ExprKind::MemberAccess(bx_member_access3) => { let expr = &bx_member_access3.expr; lv_base_name(expr) },
                _ => None,
            }
        }
        // Full dotted form of an Index lvalue's base ident.
        fn lv_base_full(e: &Expression) -> Option<String> {
            match &e.kind {
                ExprKind::Index { expr, .. } => match &expr.kind {
                    ExprKind::Ident(h) => Some(
                        h.path
                            .iter()
                            .map(|s| s.name.name.as_str())
                            .collect::<Vec<_>>()
                            .join("."),
                    ),
                    ExprKind::Index { .. } => lv_base_full(expr),
                    _ => None,
                },
                ExprKind::MemberAccess(bx_member_access4) => { let expr = &bx_member_access4.expr; lv_base_full(expr) },
                _ => None,
            }
        }
        // Does the rvalue read leaf `name` through a DIFFERENT dotted form
        // than `full`? Same-form self-reads (`cnt[b] <= cnt[b]+1`) resolve
        // through the identical lookup and cannot skew; the audited hazard
        // was an elaboration-rewritten dotted lvalue paired with a bare read.
        fn expr_reads_name_other_form(e: &Expression, name: &str, full: &str) -> bool {
            match &e.kind {
                ExprKind::Ident(h) => {
                    if h.path.last().is_some_and(|s| s.name.name == name) {
                        let f = h
                            .path
                            .iter()
                            .map(|s| s.name.name.as_str())
                            .collect::<Vec<_>>()
                            .join(".");
                        f != full
                    } else {
                        false
                    }
                }
                ExprKind::Unary { operand, .. } | ExprKind::Paren(operand) => {
                    expr_reads_name_other_form(operand, name, full)
                }
                ExprKind::Binary { left, right, .. } => {
                    expr_reads_name_other_form(left, name, full)
                        || expr_reads_name_other_form(right, name, full)
                }
                ExprKind::Conditional {
                    condition,
                    then_expr,
                    else_expr,
                } => {
                    expr_reads_name_other_form(condition, name, full)
                        || expr_reads_name_other_form(then_expr, name, full)
                        || expr_reads_name_other_form(else_expr, name, full)
                }
                ExprKind::Index { expr, index } => {
                    expr_reads_name_other_form(expr, name, full)
                        || expr_reads_name_other_form(index, name, full)
                }
                ExprKind::RangeSelect(bx_range_select2) => {let (expr, left, right) = (&bx_range_select2.expr, &bx_range_select2.left, &bx_range_select2.right);
                    expr_reads_name_other_form(expr, name, full)
                        || expr_reads_name_other_form(left, name, full)
                        || expr_reads_name_other_form(right, name, full)
                }
                ExprKind::SystemCall(bx_system_call1) => { let args = &bx_system_call1.args; args
                    .iter()
                    .any(|a| expr_reads_name_other_form(a, name, full)) },
            ExprKind::Concatenation(args) => { args
                    .iter()
                    .any(|a| expr_reads_name_other_form(a, name, full)) },
                _ => false,
            }
        }
        fn expr_reads_name(e: &Expression, name: &str) -> bool {
            match &e.kind {
                ExprKind::Ident(h) => h.path.last().is_some_and(|s| s.name.name == name),
                ExprKind::Unary { operand, .. } | ExprKind::Paren(operand) => {
                    expr_reads_name(operand, name)
                }
                ExprKind::Binary { left, right, .. } => {
                    expr_reads_name(left, name) || expr_reads_name(right, name)
                }
                ExprKind::Conditional {
                    condition,
                    then_expr,
                    else_expr,
                } => {
                    expr_reads_name(condition, name)
                        || expr_reads_name(then_expr, name)
                        || expr_reads_name(else_expr, name)
                }
                ExprKind::Index { expr, index } => {
                    expr_reads_name(expr, name) || expr_reads_name(index, name)
                }
                ExprKind::RangeSelect(bx_range_select3) => {let (expr, left, right) = (&bx_range_select3.expr, &bx_range_select3.left, &bx_range_select3.right);
                    expr_reads_name(expr, name)
                        || expr_reads_name(left, name)
                        || expr_reads_name(right, name)
                }
                ExprKind::SystemCall(bx_system_call2) => {let args = &bx_system_call2.args;
                    args.iter().any(|a| expr_reads_name(a, name))
                 },
            ExprKind::Concatenation(args) => {
                    args.iter().any(|a| expr_reads_name(a, name))
                 }
                _ => false,
            }
        }
        match &stmt.kind {
            StatementKind::Null | StatementKind::Import(_) => true,
            StatementKind::VarDecl { declarators, .. }
            | StatementKind::ParamDecl { declarators, .. } => declarators
                .iter()
                .all(|decl| decl.init.as_deref().map(&expr_simple).unwrap_or(true)),
            StatementKind::NonblockingAssign { lvalue, rvalue, .. }
            | StatementKind::BlockingAssign { lvalue, rvalue } => {
                // A SELF-READING array update (`ptr[i] <= ptr[i] + 1`) is
                // excluded: in an inlined instance the compiled read and
                // write paths can resolve the array through different
                // aliases (port copy vs local), skewing the pre-edge read.
                // Keep such loops on the audited AST path.
                let self_read_skewed = match (lv_base_name(lvalue), lv_base_full(lvalue)) {
                    (Some(n), Some(f)) => expr_reads_name_other_form(rvalue, n, &f),
                    _ => false,
                };
                let _ = expr_reads_name; // superseded by the form-aware audit
                // §7.10.2: `v[i] = q.pop_front();` — the pop is evaluated by
                // the interpreter into a register (it names no loop
                // variable), the loop and the store stay compiled. Such a
                // drain loop used to run whole in the AST interpreter (#1210).
                let queue_pop = matches!(stmt.kind, StatementKind::BlockingAssign { .. })
                    && Self::is_queue_pop_call(rvalue);
                lv_simple(lvalue) && (expr_simple(rvalue) || queue_pop) && !self_read_skewed
            }
            StatementKind::SeqBlock { stmts, .. } => stmts
                .iter()
                .all(|st| self.for_body_is_simple_with(st, local_parts, const_parts)),
            StatementKind::If {
                condition,
                then_stmt,
                else_stmt,
                ..
            } => {
                expr_simple(condition)
                    && self.for_body_is_simple_with(then_stmt, local_parts, const_parts)
                    && else_stmt
                        .as_ref()
                        .map(|e| self.for_body_is_simple_with(e, local_parts, const_parts))
                        .unwrap_or(true)
            }
            // Case over a simple selector with simple arm bodies. The arb
            // datapath loops a customer profile flagged (86% of wall time in
            // the For_init_vardecl AST fallback, 364µs/execution) are exactly
            // banks×entries nests of case-inside-for; a mid-body construct
            // the compiler still can't handle bails the WHOLE loop as before
            // (StmtFallback emission is forbidden inside reg-var loops), so
            // widening this filter can't smuggle a half-compiled body.
            StatementKind::Case { expr, items, .. } => {
                expr_simple(expr)
                    && items.iter().all(|it| {
                        it.pattern.is_none()
                            && it.patterns.iter().all(expr_simple)
                            && self.for_body_is_simple_with(&it.stmt, local_parts, const_parts)
                    })
            }
            // Nested `for` — both the assign-init and VarDecl-init forms.
            // The per-assign audits (simple lvalue, no member access, no
            // self-reading array update) apply recursively through the body.
            StatementKind::For {
                init,
                condition,
                step,
                body,
            } => {
                let init_ok = init.iter().all(|fi| match fi {
                    crate::ast::stmt::ForInit::Assign { lvalue, rvalue } => {
                        lv_simple(lvalue) && expr_simple(rvalue)
                    }
                    crate::ast::stmt::ForInit::VarDecl { init, .. } => expr_simple(init),
                });
                let step_ok = step.iter().all(expr_simple);
                init_ok
                    && condition.as_ref().map(|c| expr_simple(c)).unwrap_or(true)
                    && step_ok
                    && self.for_body_is_simple_with(body, local_parts, const_parts)
            }
            // A bare side-effecting expression statement — `n++;` lower to
            // `StatementKind::Expr(Unary PostIncr n)` after elaboration, NOT
            // BlockingAssign, so without this arm every counter-increment
            // inside a register-backed `for` body (a ubiquitous
            // string/counting idiom) hit the default and bailed to AST.
            // Arithmetic/incr statements on a plain local/formal are
            // register-safe; the compile phase re-audits and bails to AST if
            // they are not (e.g. a member-array lvalue with a runtime index,
            // which needs StmtFallback, unavailable under reg_var_loop_depth).
            StatementKind::Expr(e) => expr_simple(e),
            _ => false,
        }
    }

    pub(super) fn expr_has_sampled_value_call(e: &Expression) -> bool {
        let sub = |x: &Expression| Self::expr_has_sampled_value_call(x);
        match &e.kind {
            ExprKind::SystemCall(bx_system_call3) => {let (name, args) = (&bx_system_call3.name, &bx_system_call3.args);
                matches!(
                    name.as_str(),
                    "$past" | "$rose" | "$fell" | "$stable" | "$changed" | "$sampled"
                ) || args.iter().any(sub)
            }
            ExprKind::Unary { operand, .. } => sub(operand),
            ExprKind::Binary { left, right, .. } => sub(left) || sub(right),
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => sub(condition) || sub(then_expr) || sub(else_expr),
            ExprKind::Paren(i) => sub(i),
            ExprKind::Concatenation(items) => items.iter().any(sub),
            ExprKind::Replication(bx_replication) => { let (count, exprs) = (&bx_replication.count, &bx_replication.exprs); sub(count) || exprs.iter().any(sub) },
            ExprKind::Call(bx_call2) => { let args = &bx_call2.args; args.iter().any(sub) },
            _ => false,
        }
    }

    /// §13.5.2 (#1867): conservatively check whether a `ref` actual in a call
    /// could alias another writable actual (`ref`/`output`/`inout`) or have its
    /// index/select mutated by another writable actual during an inlined call.
    fn ref_actuals_may_overlap(
        ports: &[crate::ast::decl::FunctionPort],
        args: &[Expression],
    ) -> bool {
        fn actual_root_and_selects<'a>(
            mut e: &'a Expression,
            selects: &mut Vec<&'a Expression>,
        ) -> Option<&'a str> {
            loop {
                match &e.kind {
                    ExprKind::Paren(inner) => e = inner,
                    ExprKind::Index { expr, index } => {
                        selects.push(index);
                        e = expr;
                    }
                    ExprKind::RangeSelect(bx_range_select4) => {let (expr, left, right) = (&bx_range_select4.expr, &bx_range_select4.left, &bx_range_select4.right);
                        selects.push(left);
                        selects.push(right);
                        e = expr;
                    }
                    ExprKind::MemberAccess(bx_member_access5) => { let expr = &bx_member_access5.expr; e = expr },
                    ExprKind::Ident(h) if !h.path.is_empty() => {
                        for seg in &h.path {
                            for s in &seg.selects {
                                selects.push(s);
                            }
                        }
                        return Some(h.path[0].name.name.as_str());
                    }
                    _ => return None,
                }
            }
        }
        fn expr_mentions_any(e: &Expression, names: &HashSet<&str>) -> bool {
            match &e.kind {
                ExprKind::Ident(h) => {
                    h.path.iter().any(|seg| {
                        names.contains(seg.name.name.as_str())
                            || seg.selects.iter().any(|s| expr_mentions_any(s, names))
                    })
                }
                ExprKind::Paren(i) | ExprKind::Unary { operand: i, .. } => {
                    expr_mentions_any(i, names)
                }
                ExprKind::Binary { left, right, .. } | ExprKind::Range(left, right) => {
                    expr_mentions_any(left, names) || expr_mentions_any(right, names)
                }
                ExprKind::Conditional {
                    condition,
                    then_expr,
                    else_expr,
                } => {
                    expr_mentions_any(condition, names)
                        || expr_mentions_any(then_expr, names)
                        || expr_mentions_any(else_expr, names)
                }
                ExprKind::Index { expr, index } => {
                    expr_mentions_any(expr, names) || expr_mentions_any(index, names)
                }
                ExprKind::RangeSelect(bx_range_select5) => {let (expr, left, right) = (&bx_range_select5.expr, &bx_range_select5.left, &bx_range_select5.right);
                    expr_mentions_any(expr, names)
                        || expr_mentions_any(left, names)
                        || expr_mentions_any(right, names)
                }
                ExprKind::MemberAccess(bx_member_access6) => { let expr = &bx_member_access6.expr; expr_mentions_any(expr, names) },
                ExprKind::Concatenation(xs) => xs.iter().any(|x| expr_mentions_any(x, names)),
                ExprKind::Replication(bx_replication1) => {let (count, exprs) = (&bx_replication1.count, &bx_replication1.exprs);
                    expr_mentions_any(count, names)
                        || exprs.iter().any(|x| expr_mentions_any(x, names))
                }
                ExprKind::SystemCall(bx_system_call4) => { let args = &bx_system_call4.args; args.iter().any(|x| expr_mentions_any(x, names)) },
                ExprKind::Number(_) | ExprKind::StringLiteral(_) | ExprKind::Null | ExprKind::Dollar => false,
                _ => true,
            }
        }

        // Bind positional / named actuals to ports.
        let mut bound: Vec<Option<&Expression>> = vec![None; ports.len()];
        let mut pos = 0usize;
        for a in args {
            if let ExprKind::NamedArg(bx_named_arg) = &a.kind {let (name, expr) = (&bx_named_arg.name, &bx_named_arg.expr);
                if let Some(idx) = ports.iter().position(|p| p.name.name == name.name) {
                    bound[idx] = expr.as_deref();
                }
            } else {
                if pos < ports.len() {
                    bound[pos] = Some(a);
                }
                pos += 1;
            }
        }

        let mut writable_roots: Vec<(bool, &str)> = Vec::new();
        let mut ref_selects: Vec<&Expression> = Vec::new();
        for (port, actual) in ports.iter().zip(bound.iter()) {
            let is_ref = port.direction == PortDirection::Ref;
            let is_writable = matches!(
                port.direction,
                PortDirection::Ref | PortDirection::Output | PortDirection::Inout
            );
            if !is_writable {
                continue;
            }
            let Some(actual) = actual else {
                if is_ref {
                    return true;
                }
                continue;
            };
            let mut sels = Vec::new();
            let Some(root) = actual_root_and_selects(actual, &mut sels) else {
                return true;
            };
            if is_ref {
                ref_selects.extend(sels);
            }
            writable_roots.push((is_ref, root));
        }

        let mut all_writable: HashSet<&str> = HashSet::default();
        let mut ref_roots: HashSet<&str> = HashSet::default();
        for &(is_ref, root) in &writable_roots {
            if is_ref {
                if all_writable.contains(root) {
                    return true;
                }
                ref_roots.insert(root);
            } else if ref_roots.contains(root) {
                return true;
            }
            all_writable.insert(root);
        }
        ref_selects
            .iter()
            .any(|s| expr_mentions_any(s, &all_writable))
    }
}
