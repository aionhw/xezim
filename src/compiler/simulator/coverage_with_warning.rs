//! §19.5, §19.6.1.2: in a cross bin's `with (expr)` the crossed items stand
//! for the values of a candidate value tuple, and the only other names
//! `expr` may use as variables are constants, instance constants of the
//! enclosing class and the covergroup's non-ref arguments. A name outside
//! those, such as the module variable `x` a coverpoint samples instead of
//! the coverpoint `cx` itself, cannot be evaluated there, so no value tuple
//! whose result depends on it is selected. That used to happen without a
//! word. The clause is evaluated when the covergroup instance is
//! constructed, so that is where the names are checked.

use super::*;

/// System functions whose argument may be a type, or a data object that is
/// only queried and not read (§20.6, §20.7).
const TYPE_QUERIES: &[&str] = &[
    "$bits",
    "$typename",
    "$isunbounded",
    "$left",
    "$right",
    "$low",
    "$high",
    "$increment",
    "$size",
    "$dimensions",
    "$unpacked_dimensions",
];

fn with_exprs<'a>(sel: &'a crate::ast::decl::CrossSelect, out: &mut Vec<&'a Expression>) {
    use crate::ast::decl::CrossSelect;
    match sel {
        CrossSelect::Not(a) => with_exprs(a, out),
        CrossSelect::And(a, b) | CrossSelect::Or(a, b) => {
            with_exprs(a, out);
            with_exprs(b, out);
        }
        CrossSelect::With(a, e, _) => {
            with_exprs(a, out);
            out.push(e);
        }
        CrossSelect::Binsof { .. } | CrossSelect::Set { .. } | CrossSelect::Tuples { .. } | CrossSelect::All => {}
    }
}

impl Simulator {
    /// Check the `with` clauses of the cross bins of covergroup `cg_def`,
    /// constructed with `scope` (its arguments and the owning class's value
    /// parameters) inside object `owner`, and warn once per clause that
    /// names something it cannot be evaluated over.
    pub(super) fn cg_check_cross_with_names(
        &mut self,
        cg_def: &CovergroupDeclaration,
        owner: Option<usize>,
        scope: &[(String, Value)],
    ) {
        // The names do not depend on the instance: check each declaration
        // once, not at every construction.
        let key = (cg_def.span.start as usize, cg_def.span.end as usize);
        if !self.cg_with_checked.insert(key) {
            return;
        }
        let mut props: HashSet<&str> = HashSet::default();
        let mut classes: HashSet<&str> = HashSet::default();
        let mut cur = owner
            .and_then(|h| self.heap.get(h))
            .and_then(|o| o.as_ref())
            .map(|o| o.class_name.as_str());
        while let Some(cn) = cur {
            let Some(cd) = self.module.classes.get(cn) else {
                break;
            };
            // The elaborated class does not record which properties are
            // `const`, so an owning class's property is never reported.
            if !classes.insert(cn) {
                break;
            }
            props.extend(cd.properties.keys().map(String::as_str));
            cur = cd.extends.as_deref();
        }
        for it in &cg_def.items {
            let CovergroupItem::Cross(cr) = it else {
                continue;
            };
            let mut exprs = Vec::new();
            for b in &cr.bins {
                with_exprs(&b.select, &mut exprs);
            }
            if exprs.is_empty() {
                continue;
            }
            let mut params: HashMap<String, Value> = scope.iter().cloned().collect();
            for item in &cr.items {
                params.insert(item.name.clone(), Value::from_u64(0, 64));
            }
            for e in exprs {
                let foreign = Self::cg_with_foreign_names(e, &params, &props);
                if !foreign.is_empty() {
                    Self::cg_warn_unevaluable_with(cr, &foreign);
                }
            }
        }
    }

    /// The names `e` uses as variables that are neither a crossed item nor
    /// a covergroup argument (both in `params`), a constant `params`
    /// resolves, nor a property of the owning class (`props`). The called
    /// function of a call and the operand of a type query are not variables.
    fn cg_with_foreign_names(
        e: &Expression,
        params: &HashMap<String, Value>,
        props: &HashSet<&str>,
    ) -> Vec<String> {
        let mut skip: HashSet<usize> = HashSet::default();
        let mut out: Vec<String> = Vec::new();
        crate::type_lint::visit_expr(e, &mut |x| match &x.kind {
            ExprKind::Call(bx_call) => {let func = &bx_call.func;
                skip.insert(&**func as *const Expression as usize);
            }
            ExprKind::SystemCall(bx_system_call) if TYPE_QUERIES.contains(&bx_system_call.name.as_str()) => {let (_name, args) = (&bx_system_call.name, &bx_system_call.args);
                skip.extend(args.iter().map(|a| a as *const Expression as usize));
            }
            ExprKind::Ident(h) if !skip.contains(&(x as *const Expression as usize)) => {
                let Some(first) = h.path.first() else {
                    return;
                };
                let name = first.name.name.as_str();
                if h.root.is_none()
                    && (params.contains_key(name) || (h.path.len() == 1 && props.contains(name)))
                {
                    return;
                }
                if super::elaborate::const_eval_i64_with_params(x, Some(params)).is_none() {
                    let shown = h
                        .path
                        .iter()
                        .map(|s| s.name.name.as_str())
                        .collect::<Vec<_>>()
                        .join(".");
                    if !out.contains(&shown) {
                        out.push(shown);
                    }
                }
            }
            _ => {}
        });
        out
    }

    /// Warn that a `with` expression of a bin of cross `cr` names
    /// `foreign`, which it cannot be evaluated over.
    fn cg_warn_unevaluable_with(cr: &crate::ast::decl::Cross, foreign: &[String]) {
        let points: Vec<&str> = cr.items.iter().map(|i| i.name.as_str()).collect();
        let cross = cr
            .name
            .as_ref()
            .map(|n| n.name.clone())
            .unwrap_or_else(|| points.join(", "));
        let names = foreign
            .iter()
            .map(|n| format!("'{n}'"))
            .collect::<Vec<_>>()
            .join(", ");
        eprintln!(
            "[xezim][warning] the `with` expression of a bin of cross '{}' names {}, which is \
             not one of its crossed items ({}), a covergroup argument or a constant, so it \
             cannot be evaluated over their values and no value tuple that depends on it is \
             selected (IEEE 1800-2023 §19.5, §19.6.1.2)",
            cross,
            names,
            points.join(", ")
        );
    }
}
