//! IEEE 1800-2023 §19.6.1.3–4. A cross owns a queue of value tuples.
//! Freeze its contents at construction, before sampling mutates the design.
use super::*;
use crate::ast::decl::{Cross, CrossSelect};
use crate::ast::types::{
    IntegerAtomType, StructDeclarator, StructMember, StructUnionKind, StructUnionType,
    UnpackedDimension,
};

impl Simulator {
    pub(super) fn contains_cross_set(sel: &CrossSelect) -> bool {
        match sel {
            CrossSelect::Set { .. } => true,
            CrossSelect::And(a, b) | CrossSelect::Or(a, b) => {
                Self::contains_cross_set(a) || Self::contains_cross_set(b)
            }
            CrossSelect::Not(a) | CrossSelect::With(a, ..) => Self::contains_cross_set(a),
            _ => false,
        }
    }

    pub(super) fn bind_cross_set(
        &mut self,
        def: &CovergroupDeclaration,
        cr: &Cross,
        sel: &mut CrossSelect,
    ) {
        match sel {
            CrossSelect::And(a, b) | CrossSelect::Or(a, b) => {
                self.bind_cross_set(def, cr, a);
                self.bind_cross_set(def, cr, b);
            }
            CrossSelect::Not(a) | CrossSelect::With(a, ..) => self.bind_cross_set(def, cr, a),
            CrossSelect::Set { expr, matches } => {
                let tuples = self.cross_tuples(def, cr, expr);
                *sel = CrossSelect::Tuples {
                    tuples,
                    matches: matches.take(),
                };
            }
            _ => {}
        }
    }

    fn cross_tuples(
        &mut self,
        def: &CovergroupDeclaration,
        cr: &Cross,
        expr: &Expression,
    ) -> Vec<Vec<Expression>> {
        let span = expr.span;
        if let ExprKind::SystemCall(sc) = &expr.kind
            && matches!(sc.name.as_str(), "$__xz_type_cast" | "$__xz_named_cast")
            && let Some(arg) = sc.args.last()
        {
            return self.cross_tuples(def, cr, arg);
        }
        if let ExprKind::AssignmentPattern(rows) = &expr.kind {
            return rows
                .iter()
                .filter_map(|r| {
                    let ExprKind::AssignmentPattern(items) = &r.expr().kind else {
                        return None;
                    };
                    (items.len() == cr.items.len()).then(|| {
                        items
                            .iter()
                            .map(|e| {
                                let v = self.eval_expr(e.expr());
                                Self::int_literal_expr(v.to_i64().unwrap_or_default(), span)
                            })
                            .collect()
                    })
                })
                .collect();
        }
        let tmp = if let ExprKind::Call(call) = &expr.kind
            && let Some(name) = Self::plain_ident_name(&call.func)
            && let Some(fd) = cr.functions.iter().find(|fd| fd.name.name.name == name)
        {
            // Reuse the regular function frame and struct queue implementation.
            // Keep the implicit typedefs local to this cross invocation.
            let fields = cr
                .items
                .iter()
                .map(|id| StructMember {
                    rand_qualifier: None,
                    data_type: def
                        .items
                        .iter()
                        .find_map(|item| match item {
                            CovergroupItem::Coverpoint(cp)
                                if Self::cg_point_name(cp) == id.name =>
                            {
                                self.cg_expr_decl_type(def, &cp.expr, &[])
                            }
                            _ => None,
                        })
                        .or_else(|| self.cg_name_decl_type(def, &id.name, &[]))
                        .unwrap_or(DataType::IntegerAtom {
                            kind: IntegerAtomType::LongInt,
                            signing: None,
                            span,
                        }),
                    declarators: vec![StructDeclarator {
                        name: id.clone(),
                        dimensions: vec![],
                        init: None,
                        span,
                    }],
                    span,
                })
                .collect();
            let dt = DataType::Struct(StructUnionType {
                kind: StructUnionKind::Struct,
                packed: false,
                tagged: false,
                soft: false,
                signing: None,
                members: fields,
                dimensions: vec![],
                span,
            });
            let saved_types = ["CrossValType", "CrossQueueType"]
                .map(|k| (k, self.module.typedef_types.insert(k.into(), dt.clone())));
            let saved_dims = self.module.typedef_unpacked_dims.insert(
                "CrossQueueType".into(),
                vec![UnpackedDimension::Queue {
                    max_size: None,
                    span,
                }],
            );
            let pending = self.pending_ret_collection.take();
            self.exec_function_call(fd, &call.args);
            let result = std::mem::replace(&mut self.pending_ret_collection, pending);
            for (key, prev) in saved_types {
                self.module.typedef_types.remove(key);
                if let Some(old) = prev {
                    self.module.typedef_types.insert(key.into(), old);
                }
            }
            self.module.typedef_unpacked_dims.remove("CrossQueueType");
            if let Some(old) = saved_dims {
                self.module
                    .typedef_unpacked_dims
                    .insert("CrossQueueType".into(), old);
            }
            result
        } else {
            None
        };
        let Some(name) = tmp.clone().or_else(|| Self::plain_ident_name(expr)) else {
            return Vec::new();
        };
        let mut result = Vec::new();
        for i in 0..self.get_queue_size(&name) {
            let row: Option<Vec<_>> = cr
                .items
                .iter()
                .map(|id| {
                    let key = format!("{name}[{i}].{}", id.name);
                    let v = self.get_signal_value_by_name(&key)?.to_i64()?;
                    Some(Self::int_literal_expr(v, span))
                })
                .collect();
            if let Some(row) = row {
                result.push(row)
            }
        }
        if let Some(tmp) = tmp {
            self.cleanup_dyn_storage(&tmp);
        }
        result
    }
}
