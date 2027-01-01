//! Named sequences reached from procedural code (§9.4.2.4, §16.13.6).
//!
//! `@(s)`, `s.triggered` and `s.matched` name a sequence by its key in
//! `property_decls`: its own name, or the path of the instance that declares
//! it (`u.s`). An instance with actual arguments (`s(a)`, §16.8) is tracked as
//! a declaration of its own, whose body has the formals replaced.

use super::*;
use crate::ast::stmt::{EventControl, TimingControl};

/// A sequence that a procedure or an assertion refers to: its key in
/// `property_decls`, and the body to declare under that key when it is an
/// instance with arguments met for the first time.
pub(super) struct SeqRef {
    pub(super) key: String,
    body: Option<Expression>,
}

impl Simulator {
    /// §16.13.6: the named sequence `head` names in `head.triggered`,
    /// `head.matched` or `@(head)`, when its end points can be tracked: one
    /// with its own clock. Any other is left as before.
    pub(super) fn seq_ref(&self, head: &Expression) -> Option<SeqRef> {
        seq_ref_in(&self.module, head)
    }

}

/// `Simulator::seq_ref` before there is a simulator.
fn seq_ref_in(module: &ElaboratedModule, head: &Expression) -> Option<SeqRef> {
    let mut e = head;
    while let ExprKind::Paren(inner) = &e.kind {
        e = inner;
    }
    let (name, args): (&Expression, &[Expression]) = match &e.kind {
        ExprKind::Call(call) => (&call.func, &call.args),
        _ => (e, &[]),
    };
    let decls = &module.property_decls;
    let key = Simulator::sva_named_key_in(module, name)
        .filter(|k| decls.contains_key(k.as_str()))?;
    let formals = module.property_params.get(key.as_str());
    if formals.is_none_or(|p| p.is_empty()) {
        let body = decls.get(key.as_str())?;
        return (args.is_empty() && matches!(body.kind, ExprKind::SvaClocked(_)))
            .then_some(SeqRef { key, body: None });
    }
    let actuals = Simulator::sva_bind_actuals_in(module, &key, args);
    let mut instance = format!("{key}(");
    for formal in formals.into_iter().flat_map(|p| p.iter()) {
        actual_text(actuals.get(formal)?, &mut instance)?;
        instance.push(',');
    }
    instance.push(')');
    if decls.contains_key(instance.as_str()) {
        return Some(SeqRef { key: instance, body: None });
    }
    let body = super::elaborate::rewrite_expr(
        decls.get(key.as_str())?,
        "",
        &actuals,
        &std::collections::HashSet::new(),
        &HashMap::default(),
    );
    matches!(body.kind, ExprKind::SvaClocked(_))
        .then_some(SeqRef { key: instance, body: Some(body) })
}

/// §9.4.2.4: declare each sequence that an event control names as an event:
/// one with actual arguments, and one of an instance, an interface or a
/// generate block. (Every other sequence of the top module is an event
/// already.) Answers the names, and adds every sequence so named to `awaited`.
/// Only these are monitored, as a design can hold many copies of a sequence
/// that only its assertions use.
pub(super) fn declare_sequence_events(
    module: &mut ElaboratedModule,
    deferred: &[DeferredAlways],
    awaited: &mut HashSet<String>,
) -> Vec<String> {
    let leaf = |key: &str| key.rsplit(['.', ':']).next().unwrap_or(key).to_string();
    let leaves: HashSet<String> = module.property_decls.keys().map(|k| leaf(k)).collect();
    // The names of the event controls, by the last segment as written.
    let names_one = |e: &Expression| {
        let mut e = e;
        loop {
            e = match &e.kind {
                ExprKind::Paren(x) => x,
                ExprKind::Call(call) => &call.func,
                ExprKind::MemberAccess(m) => return leaves.contains(&m.member.name),
                ExprKind::Ident(h) => {
                    return h.path.last().is_some_and(|s| {
                        s.selects.is_empty() && leaves.contains(&leaf(&s.name.name))
                    });
                }
                _ => return false,
            };
        }
    };
    let collect = |st: &Statement, out: &mut Vec<Expression>| {
        crate::should_fail_lint::for_each_stmt(st, &mut |s| {
            let StatementKind::TimingControl { control: TimingControl::Event(event), .. } = &s.kind
            else {
                return;
            };
            match event {
                EventControl::EventExpr(terms) => out.extend(
                    terms
                        .iter()
                        .filter(|t| t.edge.is_none() && names_one(&t.expr))
                        .map(|t| t.expr.clone()),
                ),
                EventControl::HierIdentifier(e) if names_one(e) => out.push(e.clone()),
                EventControl::Identifier(id) if leaves.contains(&leaf(&id.name)) => {
                    out.push(plain_name(&id.name, id.span));
                }
                _ => {}
            }
        });
    };
    let mut found = Vec::new();
    for ib in module.initial_blocks.iter().chain(&module.program_initial_blocks) {
        collect(&ib.stmt, &mut found);
    }
    for p in &module.pending_initial {
        let mut any = Vec::new();
        collect(&p.source, &mut any);
        if !any.is_empty() {
            collect(&p.materialize_ref().stmt, &mut found);
        }
    }
    for ab in &module.always_blocks {
        collect(&ab.stmt, &mut found);
    }
    for d in deferred {
        match d {
            DeferredAlways::Eager(ab) => collect(&ab.stmt, &mut found),
            DeferredAlways::Lazy { header, .. } => {
                if let Some(header) = header {
                    collect(header, &mut found);
                }
            }
        }
    }
    for t in module.tasks.values() {
        t.items.iter().for_each(|st| collect(st, &mut found));
    }
    for cd in module.classes.values() {
        for m in cd.methods.values() {
            if let crate::ast::decl::ClassMethodKind::Task(t) = &m.kind {
                t.items.iter().for_each(|st| collect(st, &mut found));
            }
        }
    }
    let mut names = Vec::new();
    for e in &found {
        if let Some(seq) = seq_ref_in(module, e) {
            awaited.insert(seq.key.clone());
            if let Some(body) = seq.body {
                module.property_decls.insert(seq.key.as_str(), Rc::new(body));
            } else if !seq.key.contains(['.', '(', ':']) {
                continue;
            }
            names.push(seq.key);
        } else if let Some(last) = Simulator::flatten_member_path(e).and_then(|p| p.last().cloned())
        {
            // Through a virtual interface: any instance's sequence of the name.
            let last = leaf(&last);
            names.extend(
                module
                    .property_decls
                    .keys()
                    .filter(|k| {
                        k.contains('.')
                            && leaf(k) == last
                            && !module.property_params.contains_key(k.as_str())
                    })
                    .map(|k| k.to_string()),
            );
        }
    }
    names.sort_unstable();
    names.dedup();
    awaited.extend(names.iter().cloned());
    names
}

/// `e` as text that tells one actual argument from another, None for a form
/// that has no static value to tell apart.
fn actual_text(e: &Expression, out: &mut String) -> Option<()> {
    use std::fmt::Write as _;
    match &e.kind {
        ExprKind::Paren(x) => actual_text(x, out)?,
        ExprKind::Ident(h) => {
            for (i, seg) in h.path.iter().enumerate() {
                if i > 0 {
                    out.push('.');
                }
                out.push_str(&seg.name.name);
                for select in &seg.selects {
                    out.push('[');
                    actual_text(select, out)?;
                    out.push(']');
                }
            }
        }
        ExprKind::Number(n) => match &**n {
            NumberLiteral::Integer { size, signed, base, value, .. } => {
                let _ = write!(out, "{size:?}{signed}{base:?}{value}");
            }
            other => {
                let _ = write!(out, "{other:?}");
            }
        },
        ExprKind::MemberAccess(m) => {
            actual_text(&m.expr, out)?;
            out.push('.');
            out.push_str(&m.member.name);
        }
        ExprKind::Index { expr, index } => {
            actual_text(expr, out)?;
            out.push('[');
            actual_text(index, out)?;
            out.push(']');
        }
        ExprKind::RangeSelect(r) => {
            actual_text(&r.expr, out)?;
            let _ = write!(out, "[{:?} ", r.kind);
            actual_text(&r.left, out)?;
            out.push(':');
            actual_text(&r.right, out)?;
            out.push(']');
        }
        ExprKind::Unary { op, operand } => {
            let _ = write!(out, "{op:?}(");
            actual_text(operand, out)?;
            out.push(')');
        }
        ExprKind::Binary { op, left, right } => {
            out.push('(');
            actual_text(left, out)?;
            let _ = write!(out, " {op:?} ");
            actual_text(right, out)?;
            out.push(')');
        }
        ExprKind::Conditional { condition, then_expr, else_expr } => {
            for x in [condition, then_expr, else_expr] {
                actual_text(x, out)?;
                out.push('?');
            }
        }
        ExprKind::Concatenation(parts) => {
            for x in parts {
                actual_text(x, out)?;
                out.push('&');
            }
        }
        // §16.8.1: a typed formal wraps its actual in an implicit cast.
        // The declaration key and port position already identify the type.
        ExprKind::SystemCall(call) if call.name == "$__xz_type_cast"
            && matches!(call.args.first().map(|a| &a.kind), Some(ExprKind::TypeLiteral(_))) =>
        {
            actual_text(call.args.get(1)?, out)?;
        }
        ExprKind::SystemCall(call) => {
            out.push_str(&call.name);
            for x in &call.args {
                actual_text(x, out)?;
                out.push('&');
            }
        }
        _ => return None,
    }
    Some(())
}

/// `name` as an expression.
fn plain_name(name: &str, span: crate::ast::Span) -> Expression {
    let name = crate::ast::Identifier { name: name.to_string(), span };
    let path = vec![crate::ast::expr::HierPathSegment { name, selects: Vec::new(), scoped: false }];
    Simulator::hier_ident_expr(path, span)
}
