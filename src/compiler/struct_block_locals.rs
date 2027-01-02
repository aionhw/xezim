//! Unpacked-struct locals of a process block, held as one register local
//! per member.
//!
//! §6.21, §7.2: a block may declare a variable of an unpacked struct type
//! (`s_t r;` at the top of an `always` block). The compiled block had no
//! register that could hold such a value, so every use of it went to the
//! interpreter, and a member read (`r.a`) cannot be carried there from a
//! register frame: the whole block ran interpreted.
//!
//! When every member is a scalar, the block is rewritten before it is
//! compiled. The variable becomes one local per member, named like the
//! leaves of a struct formal (`struct_formal_leaves::leaf_local_name`), and
//! its uses are spelled through them:
//!
//! ```text
//! s_t r;                       real " r.a"; real " r.b";
//! r = f(x);              =>    r = f(x);          // each output to its leaf
//! y = r.a + g(r);              y = " r.a" + g('{a: " r.a", b: " r.b"});
//! q = r;                       q.a = " r.a"; q.b = " r.b";
//! ```
//!
//! `r = f(x)` with `f` returning the struct stays whole: the compiler
//! inlines the call once and moves each output to its leaf
//! (`compile_struct_call_multi`). A whole copy in either direction becomes
//! one assignment per member, and a whole actual of an input formal an
//! assignment pattern of the leaves, which the inliner binds member by
//! member as it binds any pattern actual.
//!
//! A static variable is rewritten only when no leaf can carry a value from
//! one activation to the next (`static_local_carries`): the leaves are then
//! register values, like the block's other non-carried locals. Any use the
//! rewrite does not recognize, a nonblocking assignment, a fork, or a leaf
//! that carries leaves the variable as declared, so the block compiles (or
//! not) exactly as before.

use crate::ast::expr::*;
use crate::ast::stmt::*;
use crate::ast::types::{DataType, Lifetime};
use crate::ast::{Identifier, Span};
use xezim_core::hasher::HashSet;

use super::struct_formal_leaves::leaf_local_name;
use super::struct_sra::Members;

/// One rewritten variable: its name and, per member, the member's name and
/// the register local it became.
pub(crate) type Leaves = (String, Vec<(String, String)>);

/// What the compiler knows that the AST does not.
pub(crate) struct Env<'a> {
    /// The scalar members of an unpacked struct type, None for any other
    /// type (or a struct with a nested, array or non-scalar member).
    pub members_of: &'a dyn Fn(&DataType) -> Option<Members>,
    /// Whether argument `i` of a call to the function `func` is an input
    /// formal; None when the callee is not a function the compiler knows.
    pub arg_is_input: &'a dyn Fn(&Expression, usize) -> Option<bool>,
}

/// The block `stmts` with its unpacked-struct locals replaced by their
/// members, and the variables it replaced. None when it replaced none.
pub(crate) fn rewrite(stmts: &[Statement], env: &Env<'_>) -> Option<(Vec<Statement>, Vec<Leaves>)> {
    if stmts.iter().any(has_fork) {
        return None;
    }
    let mut out = stmts.to_vec();
    let mut done: Vec<Leaves> = Vec::new();
    let mut i = 0;
    while i < out.len() {
        let StatementKind::VarDecl {
            data_type,
            lifetime,
            declarators,
        } = &out[i].kind
        else {
            i += 1;
            continue;
        };
        let Some(members) = (env.members_of)(data_type) else {
            i += 1;
            continue;
        };
        if members.iter().any(|(m, _)| m.contains('.'))
            || declarators.len() != 1
            || !declarators[0].dimensions.is_empty()
            || declarators[0].init.is_some()
        {
            i += 1;
            continue;
        }
        let name = declarators[0].name.name.clone();
        let lifetime = *lifetime;
        let span = out[i].span;
        let Some((body, leaves)) = scalarize(&name, &members, &out[i + 1..], lifetime, env) else {
            i += 1;
            continue;
        };
        let decls: Vec<Statement> = members
            .iter()
            .zip(&leaves)
            .map(|((_, dt), (_, leaf))| {
                Statement::new(
                    StatementKind::VarDecl {
                        data_type: dt.clone(),
                        lifetime,
                        declarators: vec![VarDeclarator {
                            name: Identifier {
                                name: leaf.clone(),
                                span,
                            },
                            dimensions: Vec::new(),
                            init: None,
                            decl: crate::ast::binding::Bound::UNSET,
                            span,
                        }],
                    },
                    span,
                )
            })
            .collect();
        let n = decls.len();
        out.truncate(i);
        out.extend(decls);
        out.extend(body);
        done.push((name, leaves));
        i += n;
    }
    (!done.is_empty()).then_some((out, done))
}

/// `rest` (the statements after the declaration of `name`) spelled through
/// the leaves of `name`, and the leaves; None when some use stays whole.
fn scalarize(
    name: &str,
    members: &Members,
    rest: &[Statement],
    lifetime: Option<Lifetime>,
    env: &Env<'_>,
) -> Option<(Vec<Statement>, Vec<(String, String)>)> {
    let leaves: Vec<(String, String)> = members
        .iter()
        .map(|(m, _)| (m.clone(), leaf_local_name(&format!("{name}.{m}"))))
        .collect();
    let mut body = rest.to_vec();
    let mut w = Whole {
        name,
        members,
        env,
        ok: true,
    };
    for s in &mut body {
        w.stmt(s);
    }
    if !w.ok {
        return None;
    }
    let keys: HashSet<String> = members.iter().map(|(m, _)| format!("{name}.{m}")).collect();
    let (body, _) = super::struct_formal_leaves::rewrite(&body, name, &keys, &HashSet::default())?;
    // Nothing may name the variable whole now but `name = f(...)`.
    if body.iter().any(|s| names_whole(name, s)) {
        return None;
    }
    let is_static = !matches!(lifetime, Some(Lifetime::Automatic));
    if is_static {
        // `name = f(...)` writes every leaf whole, after its arguments are
        // read: judge each leaf as if it were `leaf = f(...)`.
        let judged: Vec<Statement> = body
            .iter()
            .map(|s| as_leaf_writes(name, &leaves, s))
            .collect();
        if members.iter().zip(&leaves).any(|((_, dt), (_, leaf))| {
            super::bytecode::BytecodeCompiler::static_local_carries(leaf, Some(dt), &judged)
        }) {
            return None;
        }
    }
    Some((body, leaves))
}

/// The block `stmts` as the carry analysis reads it, with every
/// `r = f(...)` of a split local `r` spelled as a whole write of each leaf.
pub(crate) fn judged_for_carry(
    stmts: &[Statement],
    split: &xezim_core::hasher::HashMap<String, Vec<(String, String)>>,
) -> Vec<Statement> {
    let mut out = stmts.to_vec();
    for (name, leaves) in split {
        out = out
            .iter()
            .map(|s| as_leaf_writes(name, leaves, s))
            .collect();
    }
    out
}

/// `s` with every `name = f(...)` in it spelled `leaf = f(...)` for each
/// leaf, for the carry analysis only.
fn as_leaf_writes(name: &str, leaves: &[(String, String)], s: &Statement) -> Statement {
    let mut s = s.clone();
    fn walk(name: &str, leaves: &[(String, String)], s: &mut Statement) {
        let span = s.span;
        if let StatementKind::BlockingAssign { lvalue, rvalue } = &s.kind
            && is_whole(name, lvalue)
            && matches!(rvalue.kind, ExprKind::Call(_))
        {
            let stmts: Vec<Statement> = leaves
                .iter()
                .map(|(_, leaf)| {
                    Statement::new(
                        StatementKind::BlockingAssign {
                            lvalue: Expression::new(
                                ExprKind::Ident(Box::new(plain(leaf, span))),
                                span,
                            ),
                            rvalue: rvalue.clone(),
                        },
                        span,
                    )
                })
                .collect();
            *s = Statement::new(
                StatementKind::SeqBlock {
                    name: None,
                    stmts: stmts.into(),
                },
                span,
            );
            return;
        }
        match &mut s.kind {
            StatementKind::If {
                then_stmt,
                else_stmt,
                ..
            } => {
                walk(name, leaves, then_stmt);
                if let Some(e) = else_stmt {
                    walk(name, leaves, e);
                }
            }
            StatementKind::Case { items, .. } => {
                for it in items {
                    walk(name, leaves, &mut it.stmt);
                }
            }
            StatementKind::For { body, .. }
            | StatementKind::Foreach { body, .. }
            | StatementKind::While { body, .. }
            | StatementKind::DoWhile { body, .. }
            | StatementKind::Repeat { body, .. }
            | StatementKind::Forever { body } => walk(name, leaves, body),
            StatementKind::SeqBlock { stmts, .. } => {
                for c in stmts.iter_mut() {
                    walk(name, leaves, c);
                }
            }
            _ => {}
        }
    }
    walk(name, leaves, &mut s);
    s
}

fn has_fork(s: &Statement) -> bool {
    let mut found = matches!(s.kind, StatementKind::ParBlock { .. });
    if !found {
        super::bytecode::stmt_children(s, &mut |c| found |= has_fork(c));
    }
    found
}

/// Is `e` the variable `name`, whole (no select, member or scope)?
fn is_whole(name: &str, e: &Expression) -> bool {
    matches!(&e.kind, ExprKind::Ident(h)
        if h.root.is_none()
            && !h.module_scoped
            && h.path.len() == 1
            && !h.path[0].scoped
            && h.path[0].selects.is_empty()
            && h.path[0].name.name == name)
}

/// A plain dotted name `base.member`, spelled as an identifier.
fn dotted(base: &HierarchicalIdentifier, member: &str, span: Span) -> Expression {
    let mut h = base.clone();
    h.path.push(HierPathSegment {
        name: Identifier {
            name: member.to_string(),
            span,
        },
        selects: Vec::new(),
        scoped: false,
    });
    h.cached_signal_id = crate::ast::cache::SignalCache::new(None);
    h.cached_resolved_name = crate::ast::cache::NameCache::new();
    h.bound = crate::ast::binding::Bound::UNSET;
    h.span = span;
    Expression::new(ExprKind::Ident(Box::new(h)), span)
}

fn plain(name: &str, span: Span) -> HierarchicalIdentifier {
    HierarchicalIdentifier {
        root: None,
        module_scoped: false,
        path: vec![HierPathSegment {
            name: Identifier {
                name: name.to_string(),
                span,
            },
            selects: Vec::new(),
            scoped: false,
        }],
        span,
        cached_signal_id: crate::ast::cache::SignalCache::new(None),
        cached_resolved_name: crate::ast::cache::NameCache::new(),
        bound: crate::ast::binding::Bound::UNSET,
    }
}

/// A plain variable other than `name`, whole: its identifier.
fn other_whole<'e>(name: &str, e: &'e Expression) -> Option<&'e HierarchicalIdentifier> {
    let ExprKind::Ident(h) = &e.kind else {
        return None;
    };
    (h.root.is_none()
        && !h.module_scoped
        && !h.path.is_empty()
        && h.path.iter().all(|s| s.selects.is_empty() && !s.scoped)
        && h.path[0].name.name != name)
        .then_some(&**h)
}

/// Does `e` (or anything in it) name the variable?
fn mentions(name: &str, e: &Expression) -> bool {
    let mut sc = super::fb_scan::FbScan::new(None);
    sc.expr(e);
    sc.bad.is_some()
        || sc
            .names
            .iter()
            .any(|(n, _)| n == name || n.starts_with(&format!("{name}.")))
}

/// Statement-by-statement check that `name` is not named whole any more,
/// other than as the target of a struct-returning call.
fn names_whole(name: &str, s: &Statement) -> bool {
    if let StatementKind::BlockingAssign { lvalue, rvalue } = &s.kind
        && is_whole(name, lvalue)
        && matches!(rvalue.kind, ExprKind::Call(_))
    {
        return mentions(name, rvalue);
    }
    let mut sc = super::fb_scan::FbScan::new(None);
    sc.stmt(s);
    if sc.bad.is_some() {
        // A construct the scan does not follow: look at its parts.
        let mut any = false;
        let known = super::bytecode::stmt_children(s, &mut |c| any |= names_whole(name, c));
        return any || !known || stmt_own_exprs_mention(name, s);
    }
    sc.names
        .iter()
        .any(|(n, _)| n == name || n.starts_with(&format!("{name}.")))
}

/// The expressions a compound statement holds itself (not in its children).
fn stmt_own_exprs_mention(name: &str, s: &Statement) -> bool {
    match &s.kind {
        StatementKind::If { condition, .. } | StatementKind::While { condition, .. } => {
            mentions(name, condition)
        }
        StatementKind::DoWhile { condition, .. } => mentions(name, condition),
        StatementKind::Repeat { count, .. } => mentions(name, count),
        StatementKind::Case { expr, items, .. } => {
            mentions(name, expr)
                || items
                    .iter()
                    .any(|it| it.patterns.iter().any(|p| mentions(name, p)))
        }
        StatementKind::SeqBlock { .. } => false,
        _ => true,
    }
}

/// Rewrites the whole uses of the variable that become member uses.
struct Whole<'a> {
    name: &'a str,
    members: &'a Members,
    env: &'a Env<'a>,
    ok: bool,
}

impl Whole<'_> {
    /// One assignment per member, in member order.
    fn per_member(&self, span: Span, pairs: Vec<(Expression, Expression)>) -> Statement {
        Statement::new(
            StatementKind::SeqBlock {
                name: None,
                stmts: pairs
                    .into_iter()
                    .map(|(lvalue, rvalue)| {
                        Statement::new(StatementKind::BlockingAssign { lvalue, rvalue }, span)
                    })
                    .collect(),
            },
            span,
        )
    }

    /// The value of each member in an assignment pattern of the struct, in
    /// member order; None unless every member is given once, by name or by
    /// position, and no item reads the variable.
    fn pattern_values(&self, e: &Expression) -> Option<Vec<Expression>> {
        let mut e = e;
        loop {
            match &e.kind {
                ExprKind::Paren(x) => e = x,
                ExprKind::TypedPattern { pattern, .. } => e = pattern,
                _ => break,
            }
        }
        let ExprKind::AssignmentPattern(items) = &e.kind else {
            return None;
        };
        if items.len() != self.members.len() {
            return None;
        }
        let mut vals: Vec<Option<Expression>> = vec![None; self.members.len()];
        for (k, it) in items.iter().enumerate() {
            let (slot, v) = match it {
                AssignmentPatternItem::Ordered(v) => (k, v),
                AssignmentPatternItem::Named(key, v) => (
                    self.members
                        .iter()
                        .position(|(m, _)| *m == key.ident.name)?,
                    v,
                ),
                _ => return None,
            };
            if vals[slot].is_some() || mentions(self.name, v) {
                return None;
            }
            vals[slot] = Some(v.clone());
        }
        vals.into_iter().collect()
    }

    fn stmt(&mut self, s: &mut Statement) {
        if !self.ok {
            return;
        }
        let span = s.span;
        match &mut s.kind {
            StatementKind::NonblockingAssign { lvalue, rvalue, .. } => {
                if mentions(self.name, lvalue) || mentions(self.name, rvalue) {
                    self.ok = false;
                }
            }
            StatementKind::BlockingAssign { lvalue, rvalue } => {
                if is_whole(self.name, lvalue) {
                    if matches!(rvalue.kind, ExprKind::Call(_)) {
                        self.expr(rvalue);
                        return;
                    }
                    let me = plain(self.name, span);
                    let pairs: Vec<(Expression, Expression)> =
                        if let Some(src) = other_whole(self.name, rvalue) {
                            self.members
                                .iter()
                                .map(|(m, _)| (dotted(&me, m, span), dotted(src, m, span)))
                                .collect()
                        } else if let Some(vals) = self.pattern_values(rvalue) {
                            let mut vals = vals;
                            for v in &mut vals {
                                self.expr(v);
                            }
                            self.members
                                .iter()
                                .zip(vals)
                                .map(|((m, _), v)| (dotted(&me, m, span), v))
                                .collect()
                        } else {
                            self.ok = false;
                            return;
                        };
                    *s = self.per_member(span, pairs);
                } else if is_whole(self.name, rvalue) {
                    let Some(dst) = other_whole(self.name, lvalue) else {
                        self.ok = false;
                        return;
                    };
                    let me = plain(self.name, span);
                    let pairs = self
                        .members
                        .iter()
                        .map(|(m, _)| (dotted(dst, m, span), dotted(&me, m, span)))
                        .collect();
                    *s = self.per_member(span, pairs);
                } else {
                    self.expr(lvalue);
                    self.expr(rvalue);
                }
            }
            StatementKind::Expr(e) | StatementKind::Return(Some(e)) => self.expr(e),
            StatementKind::If {
                condition,
                then_stmt,
                else_stmt,
                ..
            } => {
                self.expr(condition);
                self.stmt(then_stmt);
                if let Some(e) = else_stmt {
                    self.stmt(e);
                }
            }
            StatementKind::Case { expr, items, .. } => {
                self.expr(expr);
                for it in items {
                    for p in &mut it.patterns {
                        self.expr(p);
                    }
                    self.stmt(&mut it.stmt);
                }
            }
            StatementKind::While { condition, body }
            | StatementKind::DoWhile { body, condition } => {
                self.expr(condition);
                self.stmt(body);
            }
            StatementKind::Repeat { count, body } => {
                self.expr(count);
                self.stmt(body);
            }
            StatementKind::For {
                condition,
                step,
                body,
                ..
            } => {
                if let Some(c) = condition {
                    self.expr(c);
                }
                for e in step {
                    self.expr(e);
                }
                self.stmt(body);
            }
            StatementKind::Foreach { body, .. } | StatementKind::Forever { body } => {
                self.stmt(body)
            }
            StatementKind::SeqBlock { stmts, .. } => {
                // A nested declaration of the same name is another variable.
                if stmts.iter().any(|c| {
                    matches!(&c.kind, StatementKind::VarDecl { declarators, .. }
                        if declarators.iter().any(|d| d.name.name == self.name))
                }) {
                    self.ok = false;
                    return;
                }
                for c in stmts.iter_mut() {
                    self.stmt(c);
                }
            }
            // Anything else keeps its uses; the final check declines a
            // whole use left in it.
            _ => {}
        }
    }

    /// Whole actuals of input formals become assignment patterns.
    fn expr(&mut self, e: &mut Expression) {
        if !self.ok {
            return;
        }
        let span = e.span;
        match &mut e.kind {
            ExprKind::Call(c) => {
                for (i, a) in c.args.iter_mut().enumerate() {
                    if is_whole(self.name, a) {
                        if (self.env.arg_is_input)(&c.func, i) != Some(true) {
                            self.ok = false;
                            return;
                        }
                        // The leaf rewrite does not walk patterns: name
                        // the leaves here.
                        let items = self
                            .members
                            .iter()
                            .map(|(m, _)| {
                                let leaf = leaf_local_name(&format!("{}.{m}", self.name));
                                AssignmentPatternItem::Named(
                                    PatternNamedKey::from(Identifier {
                                        name: m.clone(),
                                        span,
                                    }),
                                    Expression::new(
                                        ExprKind::Ident(Box::new(plain(&leaf, span))),
                                        span,
                                    ),
                                )
                            })
                            .collect();
                        *a = Expression::new(ExprKind::AssignmentPattern(items), span);
                    } else {
                        self.expr(a);
                    }
                }
            }
            ExprKind::Unary { operand, .. } => self.expr(operand),
            ExprKind::Binary { left, right, .. } => {
                self.expr(left);
                self.expr(right);
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                self.expr(condition);
                self.expr(then_expr);
                self.expr(else_expr);
            }
            ExprKind::Paren(x) => self.expr(x),
            ExprKind::Index { expr, index } => {
                self.expr(expr);
                self.expr(index);
            }
            ExprKind::SystemCall(c) => {
                for a in &mut c.args {
                    self.expr(a);
                }
            }
            _ => {}
        }
    }
}
