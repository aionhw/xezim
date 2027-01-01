//! Unpacked-struct results and locals of compiled free functions (§7.2,
//! §13.4.1).
//!
//! The interpreter keeps an unpacked struct variable of a subroutine
//! activation member-wise: one frame variable per leaf, `<var>.<member>`,
//! the function's implicit result variable included. Its result is packed
//! from those leaves at return (`pack_unpacked_struct`) unless a `return`
//! handed over a value.
//!
//! `struct_body_plan` rewrites a function body so that the method compiler
//! sees only scalars: each flat unpacked-struct local becomes one local per
//! member, each member reference of such a local or of the result variable
//! becomes a reference to that member's local (the leaf name of
//! `struct_formal_leaves`), and each whole assignment of one (`s = '{..}`,
//! `s = t`, `return '{..}`, `return d`) becomes member assignments. A whole
//! assignment from a call (`s = f(..)`, `return f(..)`) stays, for the
//! compiler to inline once over the members. The compiled body leaves its
//! result in the result variable's leaves, which the runner writes to the
//! frame and packs exactly as the interpreter's epilogue does.

use super::*;
use crate::ast::stmt::{Statement, StatementKind};
use crate::compiler::bytecode::LocalKind;
use crate::compiler::struct_formal_leaves::{leaf_local_name, rewrite};

/// A flat unpacked struct: its members in declaration order.
#[derive(Debug, Clone)]
pub(crate) struct FlatStruct {
    pub members: Vec<(String, DataType, LocalKind)>,
}

/// The rewritten body of a compiled function with unpacked-struct locals or
/// an unpacked-struct result (see the module comment).
#[derive(Debug, Clone)]
pub(crate) struct StructBodyPlan {
    pub body: Vec<Statement>,
    /// The result variable's leaves (`<fn>.<member>`) and kinds, in member
    /// order; empty when the result is no struct.
    pub result_leaves: Vec<(String, LocalKind)>,
    /// Each struct variable (the result variable and the locals) by name:
    /// its members, leaf locals and kinds in member order.
    pub struct_vars: Vec<(String, Vec<(String, String, LocalKind)>)>,
}

impl Simulator {
    /// `unpacked_struct_leaves` for a struct actual, cached per call site.
    /// A member read of a plain variable (`own.V`) is spelled as the dotted
    /// name a body would write, whose resolution cache then persists.
    pub(super) fn struct_formal_leaves_cached(
        &mut self,
        port_name: &str,
        arg: &Expression,
        su: &crate::ast::types::StructUnionType,
    ) -> std::rc::Rc<Vec<(String, Expression, u32, bool)>> {
        // The scope the actual resolves in is part of the key: a body shared
        // by several instances names a different variable in each.
        let scope = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            self.current_scope.hash(&mut h);
            self.name_resolve_hint.borrow().hash(&mut h);
            h.finish()
        };
        let key = (
            arg as *const Expression as usize,
            arg.span.start,
            arg.span.end,
            scope,
        );
        if let Some((p, n, v)) = self.struct_leaf_cache.get(&key)
            && p == port_name
            && *n == su.members.len()
        {
            return v.clone();
        }
        let mut leaves = Vec::new();
        self.unpacked_struct_leaves(port_name, arg, su, 0, &mut leaves);
        // One plain name (a variable or net of the caller's scope); a
        // dotted actual can reach through an object, which the member
        // access resolves and a dotted name would not.
        let plain_base = matches!(&arg.kind, ExprKind::Ident(h)
            if h.root.is_none()
                && !h.module_scoped
                && h.path.len() == 1
                && h.path[0].selects.is_empty()
                && !h.path[0].scoped);
        let leaves = std::rc::Rc::new(leaves);
        if plain_base && !(arg.span.start == 0 && arg.span.end == 0) {
            let mut leaves = (*leaves).clone();
            for (_, e, _, _) in leaves.iter_mut() {
                if let ExprKind::MemberAccess(m) = &e.kind
                    && !m.scoped
                    && let ExprKind::Ident(h) = &m.expr.kind
                {
                    let mut h = (**h).clone();
                    h.path.push(crate::ast::expr::HierPathSegment {
                        name: m.member.clone(),
                        selects: Vec::new(),
                        scoped: false,
                    });
                    h.cached_signal_id = crate::ast::cache::SignalCache::new(None);
                    h.cached_resolved_name = crate::ast::cache::NameCache::new();
                    let span = e.span;
                    *e = Expression::new(ExprKind::Ident(Box::new(h)), span);
                }
            }
            let leaves = std::rc::Rc::new(leaves);
            self.struct_leaf_cache.insert(
                key,
                (port_name.to_string(), su.members.len(), leaves.clone()),
            );
            return leaves;
        }
        leaves
    }

    /// `dt` as a flat unpacked struct whose members are all plain real or
    /// integral scalars without initializers, or None.
    pub(super) fn flat_struct_of(&self, dt: &DataType) -> Option<FlatStruct> {
        let su = self.unpacked_struct_of(dt)?;
        if !matches!(su.kind, crate::ast::types::StructUnionKind::Struct) {
            return None;
        }
        let mut members = Vec::new();
        for m in &su.members {
            if self.unpacked_struct_of(&m.data_type).is_some() {
                return None;
            }
            for d in &m.declarators {
                if d.init.is_some() || !self.member_dims(&m.data_type, &d.dimensions).is_empty() {
                    return None;
                }
                let mut leaves = Vec::new();
                let probe = crate::ast::types::StructUnionType {
                    members: vec![m.clone()],
                    ..su.clone()
                };
                self.struct_formal_scalar_leaves("x", &probe, 0, &mut leaves);
                let kind = leaves
                    .into_iter()
                    .find(|(k, _)| *k == format!("x.{}", d.name.name))
                    .map(|(_, k)| k)?;
                if !matches!(kind, LocalKind::Real | LocalKind::Int { .. }) {
                    return None;
                }
                members.push((d.name.name.clone(), m.data_type.clone(), kind));
            }
        }
        (!members.is_empty()).then_some(FlatStruct { members })
    }

    /// The scalar body of `fd` (see the module comment), `Ok(None)` when
    /// `fd` has no unpacked-struct result or local, or `Err` naming a shape
    /// the rewrite does not take.
    pub(super) fn struct_body_plan(
        &self,
        fd: &crate::ast::decl::FunctionDeclaration,
        body: &[Statement],
    ) -> Result<Option<StructBodyPlan>, &'static str> {
        let fname = fd.name.name.name.as_str();
        let mut vars: Vec<(String, FlatStruct)> = Vec::new();
        let result = match self.unpacked_struct_of(&fd.return_type) {
            Some(_) => {
                let fs = self
                    .flat_struct_of(&fd.return_type)
                    .ok_or("struct_result_shape")?;
                vars.push((fname.to_string(), fs));
                true
            }
            None => false,
        };
        let mut locals = Vec::new();
        for st in body {
            self.collect_struct_locals(st, &mut locals)?;
        }
        for (name, fs) in locals {
            if vars.iter().any(|(n, _)| *n == name) || fd.ports.iter().any(|p| p.name.name == name)
            {
                return Err("struct_local_shadow");
            }
            vars.push((name, fs));
        }
        if vars.is_empty() {
            return Ok(None);
        }
        // Struct formals a whole assignment may copy from.
        let mut sources = vars.clone();
        for p in &fd.ports {
            if p.dimensions.is_empty()
                && p.direction == crate::ast::types::PortDirection::Input
                && let Some(fs) = self.flat_struct_of(&p.data_type)
            {
                sources.push((p.name.name.clone(), fs));
            }
        }
        let ctx = Expand {
            vars: &vars,
            sources: &sources,
            result: result.then_some(fname),
        };
        let mut out = Vec::with_capacity(body.len());
        for st in body {
            out.extend(ctx.stmt(st)?);
        }
        for (name, fs) in &vars {
            let keys: xezim_core::hasher::HashSet<String> = fs
                .members
                .iter()
                .map(|(m, ..)| format!("{name}.{m}"))
                .collect();
            out = rewrite(&out, name, &keys, &Default::default())
                .ok_or("struct_leaf_name")?
                .0;
        }
        // A struct local still named whole (`obj.s = x`, `g(x)`) has no
        // storage left once its members are locals.
        let mut scan = crate::compiler::fb_scan::FbScan::new(None);
        for st in &out {
            scan.stmt(st);
        }
        if vars
            .iter()
            .skip(usize::from(result))
            .any(|(n, _)| scan.names.iter().any(|(m, _)| m == n || m.starts_with(&format!("{n}."))))
        {
            return Err("struct_local_whole_use");
        }
        let leaves_of = |name: &str, fs: &FlatStruct| -> Vec<(String, LocalKind)> {
            fs.members
                .iter()
                .map(|(m, _, k)| (format!("{name}.{m}"), *k))
                .collect()
        };
        Ok(Some(StructBodyPlan {
            body: out,
            result_leaves: if result {
                leaves_of(fname, &vars[0].1)
            } else {
                Vec::new()
            },
            struct_vars: vars
                .iter()
                .map(|(n, fs)| {
                    (
                        n.clone(),
                        fs.members
                            .iter()
                            .map(|(m, _, kind)| {
                                (m.clone(), leaf_local_name(&format!("{n}.{m}")), *kind)
                            })
                            .collect(),
                    )
                })
                .collect(),
        }))
    }

    fn collect_struct_locals(
        &self,
        st: &Statement,
        out: &mut Vec<(String, FlatStruct)>,
    ) -> Result<(), &'static str> {
        if let StatementKind::VarDecl {
            data_type,
            lifetime,
            declarators,
        } = &st.kind
            && self.unpacked_struct_of(data_type).is_some()
        {
            if matches!(lifetime, Some(crate::ast::types::Lifetime::Static)) {
                return Err("struct_local_static");
            }
            let fs = self.flat_struct_of(data_type).ok_or("struct_local_shape")?;
            for d in declarators {
                if d.init.is_some() || !d.dimensions.is_empty() {
                    return Err("struct_local_shape");
                }
                if out.iter().any(|(n, _)| *n == d.name.name) {
                    return Err("struct_local_shadow");
                }
                out.push((d.name.name.clone(), fs.clone()));
            }
            return Ok(());
        }
        for s in Self::sub_stmts(st) {
            self.collect_struct_locals(s, out)?;
        }
        Ok(())
    }
}

struct Expand<'a> {
    vars: &'a [(String, FlatStruct)],
    sources: &'a [(String, FlatStruct)],
    result: Option<&'a str>,
}

fn ident_name(e: &Expression) -> Option<&str> {
    let mut e = e;
    while let ExprKind::Paren(x) = &e.kind {
        e = x;
    }
    match &e.kind {
        ExprKind::Ident(h)
            if h.root.is_none()
                && !h.module_scoped
                && h.path.len() == 1
                && h.path[0].selects.is_empty()
                && !h.path[0].scoped =>
        {
            Some(h.path[0].name.name.as_str())
        }
        _ => None,
    }
}

fn dotted(name: &str, member: &str, span: crate::ast::Span) -> Expression {
    let seg = |n: &str| crate::ast::expr::HierPathSegment {
        name: crate::ast::Identifier {
            name: n.to_string(),
            span,
        },
        selects: Vec::new(),
        scoped: false,
    };
    Expression::new(
        ExprKind::Ident(Box::new(crate::ast::expr::HierarchicalIdentifier {
            root: None,
            module_scoped: false,
            path: vec![seg(name), seg(member)],
            span,
            cached_signal_id: crate::ast::cache::SignalCache::new(None),
            cached_resolved_name: crate::ast::cache::NameCache::new(),
            bound: crate::ast::binding::Bound::UNSET,
        })),
        span,
    )
}

/// Does `e` name `var` anywhere (as a whole or through a member)?
fn mentions(e: &Expression, var: &str) -> bool {
    let mut scan = crate::compiler::fb_scan::FbScan::new(None);
    scan.expr(e);
    scan.names
        .iter()
        .any(|(n, _)| n == var || n.starts_with(&format!("{var}.")))
}

impl Expand<'_> {
    fn flat(&self, name: &str) -> Option<&FlatStruct> {
        self.vars.iter().find(|(n, _)| n == name).map(|(_, f)| f)
    }

    /// The member assignments `target.m = <member m of rhs>`, or None when
    /// `rhs` is a call (kept whole), or Err for another shape.
    fn members_of(
        &self,
        target: &str,
        fs: &FlatStruct,
        rhs: &Expression,
        span: crate::ast::Span,
    ) -> Result<Option<Vec<Statement>>, &'static str> {
        use crate::ast::expr::AssignmentPatternItem as It;
        let mut rhs = rhs;
        while let ExprKind::Paren(x) = &rhs.kind {
            rhs = x;
        }
        let rhs = rhs.peel_typed_pattern();
        let assign = |m: &str, v: Expression| {
            Statement::new(
                StatementKind::BlockingAssign {
                    lvalue: dotted(target, m, span),
                    rvalue: v,
                },
                span,
            )
        };
        match &rhs.kind {
            ExprKind::Call(_) => Ok(None),
            ExprKind::AssignmentPattern(items) => {
                // §10.9.2: every item is evaluated before any member is
                // written; an item naming the target would see a member
                // written by an earlier one.
                let mut vals: Vec<Option<Expression>> = vec![None; fs.members.len()];
                let mut ordered = 0usize;
                let mut default: Option<&Expression> = None;
                for it in items {
                    match it {
                        It::Ordered(e) => {
                            let slot = vals.get_mut(ordered).ok_or("struct_pattern_shape")?;
                            *slot = Some(e.clone());
                            ordered += 1;
                        }
                        It::Named(k, e) => {
                            let i = fs
                                .members
                                .iter()
                                .position(|(m, ..)| *m == k.ident.name)
                                .ok_or("struct_pattern_shape")?;
                            vals[i] = Some(e.clone());
                        }
                        It::Default(e) => default = Some(e),
                        _ => return Err("struct_pattern_shape"),
                    }
                }
                if ordered != 0 && ordered != fs.members.len() {
                    return Err("struct_pattern_shape");
                }
                let mut out = Vec::with_capacity(vals.len());
                for (i, v) in vals.into_iter().enumerate() {
                    let v = v
                        .or_else(|| default.cloned())
                        .ok_or("struct_pattern_shape")?;
                    if matches!(v.kind, ExprKind::AssignmentPattern(_)) || mentions(&v, target) {
                        return Err("struct_pattern_shape");
                    }
                    out.push(assign(&fs.members[i].0, v));
                }
                Ok(Some(out))
            }
            _ => {
                let src = ident_name(rhs).ok_or("struct_assign_shape")?;
                // A whole read of the result variable keeps the interpreter's
                // reading of the bare function name.
                if self.result == Some(src) {
                    return Err("struct_result_read");
                }
                let sfs = self
                    .sources
                    .iter()
                    .find(|(n, _)| n == src)
                    .map(|(_, f)| f)
                    .ok_or("struct_assign_shape")?;
                let same = sfs.members.len() == fs.members.len()
                    && sfs
                        .members
                        .iter()
                        .zip(&fs.members)
                        .all(|(a, b)| a.0 == b.0 && a.2 == b.2);
                if !same {
                    return Err("struct_assign_type");
                }
                if src == target {
                    return Ok(Some(Vec::new()));
                }
                Ok(Some(
                    fs.members
                        .iter()
                        .map(|(m, ..)| assign(m, dotted(src, m, span)))
                        .collect(),
                ))
            }
        }
    }

    fn block(stmts: Vec<Statement>, span: crate::ast::Span) -> Statement {
        Statement::new(
            StatementKind::SeqBlock {
                name: None,
                stmts: stmts.into(),
            },
            span,
        )
    }

    /// `st` rewritten: possibly several statements in its place.
    fn stmt(&self, st: &Statement) -> Result<Vec<Statement>, &'static str> {
        let span = st.span;
        match &st.kind {
            StatementKind::VarDecl {
                data_type,
                lifetime,
                declarators,
            } if declarators
                .iter()
                .any(|d| self.flat(&d.name.name).is_some()) =>
            {
                let mut out = Vec::new();
                for d in declarators {
                    let fs = self.flat(&d.name.name).ok_or("struct_local_shape")?;
                    let _ = data_type;
                    for (m, mdt, _) in &fs.members {
                        let mut leaf = d.clone();
                        leaf.name.name = leaf_local_name(&format!("{}.{m}", d.name.name));
                        out.push(Statement::new(
                            StatementKind::VarDecl {
                                data_type: mdt.clone(),
                                lifetime: lifetime.clone(),
                                declarators: vec![leaf],
                            },
                            span,
                        ));
                    }
                }
                Ok(out)
            }
            StatementKind::BlockingAssign { lvalue, rvalue } => {
                if let Some(t) = ident_name(lvalue)
                    && let Some(fs) = self.flat(t)
                {
                    return match self.members_of(t, fs, rvalue, span)? {
                        Some(v) => Ok(vec![Self::block(v, span)]),
                        None => Ok(vec![st.clone()]),
                    };
                }
                Ok(vec![st.clone()])
            }
            StatementKind::Return(Some(e)) if self.result.is_some() => {
                let t = self.result.unwrap();
                let fs = self.flat(t).ok_or("struct_result_shape")?;
                match self.members_of(t, fs, e, span)? {
                    Some(mut v) => {
                        v.push(Statement::new(StatementKind::Return(None), span));
                        Ok(vec![Self::block(v, span)])
                    }
                    None => Ok(vec![st.clone()]),
                }
            }
            _ => {
                let mut st = st.clone();
                self.children(&mut st)?;
                Ok(vec![st])
            }
        }
    }

    /// Rewrite the statements nested in `st` in place.
    fn children(&self, st: &mut Statement) -> Result<(), &'static str> {
        let one = |s: &mut Statement| -> Result<(), &'static str> {
            let mut v = self.stmt(s)?;
            *s = if v.len() == 1 {
                v.pop().unwrap()
            } else {
                Self::block(v, s.span)
            };
            Ok(())
        };
        match &mut st.kind {
            StatementKind::If {
                then_stmt,
                else_stmt,
                ..
            } => {
                one(then_stmt)?;
                if let Some(e) = else_stmt {
                    one(e)?;
                }
            }
            StatementKind::Case { items, .. } => {
                for it in items.iter_mut() {
                    one(&mut it.stmt)?;
                }
            }
            StatementKind::For { body, .. }
            | StatementKind::While { body, .. }
            | StatementKind::DoWhile { body, .. }
            | StatementKind::Repeat { body, .. }
            | StatementKind::Forever { body, .. } => one(body)?,
            StatementKind::Foreach { body, .. } => one(body)?,
            StatementKind::SeqBlock { stmts, .. } => {
                let mut out = Vec::with_capacity(stmts.len());
                for s in stmts.iter() {
                    out.extend(self.stmt(s)?);
                }
                *stmts = out.into();
            }
            StatementKind::ParBlock { .. } => return Err("struct_par_block"),
            _ => {}
        }
        Ok(())
    }
}
