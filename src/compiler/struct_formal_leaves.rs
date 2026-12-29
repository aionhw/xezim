//! Member reads of an unpacked-struct input formal in a compiled method body.
//!
//! §13.5.1, §13.5.2: the interpreter's argument binder copies an unpacked
//! struct actual into the callee's activation frame member by member, one
//! frame variable per leaf, named `<formal>.<member>` (nested structs add a
//! level per member: `t.inner.a`). The formal itself has no single value a
//! register could hold.
//!
//! This pass rewrites every spelling of such a leaf in a method body — the
//! dotted identifier `t.a` and the member-access chain `(t).a` alike — into a
//! single-segment identifier named after the frame key (`leaf_local_name`).
//! The method compiler binds that name to a register seeded from the frame
//! entry of the key, so a leaf is an ordinary typed local. The name starts
//! with a space, which no identifier (§5.6.1, escaped ones included) and no
//! dotted name the compiler joins from them (`t.a`) can contain.
//!
//! A class-handle leaf (§8.4) is rewritten only where it is a direct operand
//! of an equality (`==`, `!=`, `===`, `!==`, §11.4.5), the comparisons a
//! handle takes against `null` or another handle. Any other spelling of it
//! (a member access or method call through it, a select, an assignment, an
//! argument) is left alone.
//!
//! The pass never decides admission. Any use it leaves alone (a whole member
//! that is itself a struct, an element of an unpacked member array, a
//! construct it does not walk) still names the formal, and the caller's use
//! scan then declines the method exactly as before.

use crate::ast::expr::*;
use crate::ast::stmt::*;
use crate::ast::{Identifier, Span};
use xezim_core::hasher::HashSet;

/// The rewrite of `body` for `formal`, whose admitted leaves are `leaves`
/// (frame keys, `<formal>.<path>`), and how many leaf uses it rewrote. The
/// keys in `handles` are class-handle leaves, rewritten only as equality
/// operands. None when some identifier of the body already spells a leaf's
/// local name.
pub(crate) fn rewrite(
    body: &[Statement],
    formal: &str,
    leaves: &HashSet<String>,
    handles: &HashSet<String>,
) -> Option<(Vec<Statement>, usize)> {
    let mut rw = Rewriter {
        formal,
        leaves,
        handles,
        count: 0,
        collides: false,
        equality_operand: false,
    };
    let mut out = body.to_vec();
    for st in &mut out {
        rw.stmt(st);
    }
    (!rw.collides).then_some((out, rw.count))
}

struct Rewriter<'a> {
    formal: &'a str,
    leaves: &'a HashSet<String>,
    handles: &'a HashSet<String>,
    count: usize,
    collides: bool,
    /// The expression being walked is a direct operand (through
    /// parentheses) of an equality operator. Cleared on entry to `expr`.
    equality_operand: bool,
}

/// The register local a struct leaf with frame key `key` (`t.a`) becomes.
pub(crate) fn leaf_local_name(key: &str) -> String {
    format!(" {key}")
}

/// A single-segment identifier for the leaf `key`, carrying `selects`, with fresh
/// (unbound) resolution caches so the compiler resolves it by name.
fn leaf_ident(
    key: &str,
    selects: Vec<Expression>,
    rest: Vec<HierPathSegment>,
    span: Span,
) -> Expression {
    let mut path = Vec::with_capacity(1 + rest.len());
    path.push(HierPathSegment {
        name: Identifier {
            name: leaf_local_name(key),
            span,
        },
        selects,
        scoped: false,
    });
    path.extend(rest);
    Expression::new(
        ExprKind::Ident(Box::new(HierarchicalIdentifier {
            root: None,
            module_scoped: false,
            path,
            span,
            cached_signal_id: crate::ast::cache::SignalCache::new(None),
            cached_resolved_name: crate::ast::cache::NameCache::new(),
            bound: crate::ast::binding::Bound::UNSET,
        })),
        span,
    )
}

impl Rewriter<'_> {
    /// Is `h` a plain reference rooted at the formal: no hierarchical root,
    /// no `::` link, and no select before segment `upto`?
    fn rooted(&self, h: &HierarchicalIdentifier, upto: usize) -> bool {
        h.root.is_none()
            && !h.module_scoped
            && h.path.first().is_some_and(|s| s.name.name == self.formal)
            && h.path.iter().all(|s| !s.scoped)
            && h.path[..upto.min(h.path.len())]
                .iter()
                .all(|s| s.selects.is_empty())
    }

    fn stmt(&mut self, st: &mut Statement) {
        match &mut st.kind {
            StatementKind::Expr(e) | StatementKind::Return(Some(e)) => self.expr(e),
            StatementKind::BlockingAssign { lvalue, rvalue } => {
                self.expr(lvalue);
                self.expr(rvalue);
            }
            StatementKind::NonblockingAssign {
                lvalue,
                delay,
                rvalue,
            } => {
                self.expr(lvalue);
                if let Some(d) = delay {
                    self.expr(d);
                }
                self.expr(rvalue);
            }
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
                    // A `case ... matches` pattern binds names of its own;
                    // its item is left alone (and so declines if it uses
                    // the formal).
                    if it.pattern.is_some() {
                        continue;
                    }
                    for p in &mut it.patterns {
                        self.expr(p);
                    }
                    self.stmt(&mut it.stmt);
                }
            }
            StatementKind::For {
                init,
                condition,
                step,
                body,
            } => {
                for i in init {
                    match i {
                        ForInit::VarDecl { init, .. } => self.expr(init),
                        ForInit::Assign { lvalue, rvalue } => {
                            self.expr(lvalue);
                            self.expr(rvalue);
                        }
                    }
                }
                if let Some(c) = condition {
                    self.expr(c);
                }
                for s in step {
                    self.expr(s);
                }
                self.stmt(body);
            }
            StatementKind::Foreach { array, body, .. } => {
                self.expr(array);
                self.stmt(body);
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
            StatementKind::Forever { body } => self.stmt(body),
            StatementKind::SeqBlock { stmts, .. } => {
                for s in stmts.iter_mut() {
                    self.stmt(s);
                }
            }
            StatementKind::VarDecl { declarators, .. } => {
                for d in declarators {
                    if let Some(init) = &mut d.init {
                        self.expr(init);
                    }
                }
            }
            // Everything else is left as written.
            _ => {}
        }
    }

    /// May the leaf `key`, spelled whole, become its local here?
    fn takes(&self, key: &str, equality_operand: bool) -> bool {
        equality_operand || !self.handles.contains(key)
    }

    fn expr(&mut self, e: &mut Expression) {
        let span = e.span;
        let equality_operand = std::mem::take(&mut self.equality_operand);
        match &mut e.kind {
            ExprKind::Ident(h) => {
                if h.path.iter().any(|s| {
                    s.name
                        .name
                        .strip_prefix(' ')
                        .is_some_and(|k| self.leaves.contains(k))
                }) {
                    self.collides = true;
                    return;
                }
                // The longest leading run of segments that names a leaf:
                // `t.a` is the leaf itself, `t.s.len()` (as a call's
                // callee) a member of the string leaf `t.s`.
                if h.path.len() >= 2 {
                    let mut key = self.formal.to_string();
                    let mut found = None;
                    for (k, seg) in h.path.iter().enumerate().skip(1) {
                        key.push('.');
                        key.push_str(&seg.name.name);
                        if self.leaves.contains(&key) {
                            found = Some((k, key.clone()));
                            break;
                        }
                    }
                    if let Some((k, key)) = found
                        && self.rooted(h, k)
                        && self.takes(
                            &key,
                            equality_operand
                                && k + 1 == h.path.len()
                                && h.path[k].selects.is_empty(),
                        )
                    {
                        let mut selects = std::mem::take(&mut h.path[k].selects);
                        for s in &mut selects {
                            self.expr(s);
                        }
                        let mut rest: Vec<HierPathSegment> = h.path.drain(k + 1..).collect();
                        for seg in &mut rest {
                            for s in &mut seg.selects {
                                self.expr(s);
                            }
                        }
                        self.count += 1;
                        *e = leaf_ident(&key, selects, rest, span);
                        return;
                    }
                }
                for seg in &mut h.path {
                    for s in &mut seg.selects {
                        self.expr(s);
                    }
                }
            }
            ExprKind::MemberAccess(ma) => {
                // Peel `((t).a).b` down to its root identifier.
                let mut chain: Vec<&str> = vec![ma.member.name.as_str()];
                let mut scoped = ma.scoped;
                let mut base: &Expression = &ma.expr;
                while let ExprKind::MemberAccess(inner) = &base.kind {
                    chain.push(inner.member.name.as_str());
                    scoped |= inner.scoped;
                    base = &inner.expr;
                }
                chain.reverse();
                let key = match &base.kind {
                    ExprKind::Ident(h) if !scoped && self.rooted(h, h.path.len()) => {
                        let mut key = h
                            .path
                            .iter()
                            .map(|s| s.name.name.as_str())
                            .collect::<Vec<_>>()
                            .join(".");
                        for m in &chain {
                            key.push('.');
                            key.push_str(m);
                        }
                        Some(key)
                    }
                    _ => None,
                };
                if let Some(key) =
                    key.filter(|k| self.leaves.contains(k) && self.takes(k, equality_operand))
                {
                    self.count += 1;
                    *e = leaf_ident(&key, Vec::new(), Vec::new(), span);
                } else {
                    self.expr(&mut ma.expr);
                }
            }
            ExprKind::Unary { operand, .. } => self.expr(operand),
            ExprKind::Binary { op, left, right } => {
                let equality = matches!(
                    op,
                    BinaryOp::Eq | BinaryOp::Neq | BinaryOp::CaseEq | BinaryOp::CaseNeq
                );
                self.equality_operand = equality;
                self.expr(left);
                self.equality_operand = equality;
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
            ExprKind::Concatenation(xs) => {
                for x in xs {
                    self.expr(x);
                }
            }
            ExprKind::Replication(r) => {
                self.expr(&mut r.count);
                for x in &mut r.exprs {
                    self.expr(x);
                }
            }
            ExprKind::Call(c) => {
                self.expr(&mut c.func);
                for a in &mut c.args {
                    self.expr(a);
                }
            }
            ExprKind::SystemCall(c) => {
                for a in &mut c.args {
                    self.expr(a);
                }
            }
            ExprKind::NamedArg(n) => {
                if let Some(x) = &mut n.expr {
                    self.expr(x);
                }
            }
            ExprKind::Inside(i) => {
                self.expr(&mut i.expr);
                for r in &mut i.ranges {
                    self.expr(r);
                }
            }
            ExprKind::Index { expr, index } => {
                self.expr(expr);
                self.expr(index);
            }
            ExprKind::RangeSelect(rs) => {
                self.expr(&mut rs.expr);
                self.expr(&mut rs.left);
                self.expr(&mut rs.right);
            }
            ExprKind::Range(a, b) => {
                self.expr(a);
                self.expr(b);
            }
            ExprKind::Paren(x) => {
                self.equality_operand = equality_operand;
                self.expr(x)
            }
            ExprKind::AssignExpr { lvalue, rvalue } => {
                self.expr(lvalue);
                self.expr(rvalue);
            }
            // Literals and names of no formal; every other construct is
            // left as written.
            _ => {}
        }
    }
}
