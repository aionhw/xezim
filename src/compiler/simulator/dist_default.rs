//! IEEE 1800-2023 §18.5.3: the `default :/ w` item of a distribution.
//!
//! "The default specification defines a value range that contains all
//! possible values of the self-determined type of the distribution
//! expression that are not present in any of the other defined terms."
//! The parser keeps it as a `[$:$]` range with a `DistWeight::Default`
//! weight. Here a class constraint's default item is rewritten, before the
//! solver reads it, into the ranges of the domain no other item lists (the
//! gaps), weighted so the gaps share `w` in proportion to their sizes. The
//! other weights are scaled by the same factor, so the ratio between the
//! default and the listed items is kept. Values listed with weight 0 are in
//! no gap, so the default does not admit them (§18.5.3).
//!
//! Inline constraints (`randomize() with {...}`) are rewritten the same way.
//! The rewrite needs the expression's width and every listed bound as a
//! constant. A dist on anything but a property of at most 63 bits, or with
//! a bound that is not constant, keeps its default item, which the solver
//! then reads as a `:/` item over the whole domain.

use super::*;
use crate::ast::decl::{ConstraintItem, ConstraintRange, DistWeight};

/// Fixed-point scale of the rewritten weights: a gap's share of `w` is
/// kept to 1/SCALE of the default item's weight.
const SCALE: u64 = 1 << 16;

impl Simulator {
    /// Rewrite the `default :/ w` items in `items`, constraints of the object
    /// `handle`, into explicit ranges.
    pub(super) fn expand_dist_defaults(&self, handle: usize, items: &mut [ConstraintItem]) {
        for item in items {
            self.expand_dist_default_item(handle, item);
        }
    }

    /// Whether a `default :/ w` item is anywhere in `items`.
    pub(super) fn has_dist_default(items: &[ConstraintItem]) -> bool {
        items.iter().any(|item| match item {
            ConstraintItem::Inside { dist_weights, .. } => dist_weights
                .iter()
                .any(|w| matches!(w, Some(DistWeight::Default(_)))),
            ConstraintItem::Implication { constraint, .. } => {
                Self::has_dist_default(std::slice::from_ref(constraint))
            }
            ConstraintItem::IfElse {
                then_item,
                else_item,
                ..
            } => {
                Self::has_dist_default(std::slice::from_ref(then_item))
                    || else_item
                        .as_ref()
                        .is_some_and(|e| Self::has_dist_default(std::slice::from_ref(e)))
            }
            ConstraintItem::Foreach { item, .. } | ConstraintItem::Soft(item) => {
                Self::has_dist_default(std::slice::from_ref(item))
            }
            ConstraintItem::Block(items) => Self::has_dist_default(items),
            _ => false,
        })
    }

    fn expand_dist_default_item(&self, handle: usize, item: &mut ConstraintItem) {
        match item {
            ConstraintItem::Inside {
                expr,
                range,
                is_dist: true,
                dist_weights,
                ..
            } if dist_weights
                .iter()
                .any(|w| matches!(w, Some(DistWeight::Default(_)))) =>
            {
                if let Some((r, w)) = self.dist_without_default(handle, expr, range, dist_weights) {
                    *range = r;
                    *dist_weights = w;
                }
            }
            ConstraintItem::Implication { constraint, .. } => {
                self.expand_dist_default_item(handle, constraint)
            }
            ConstraintItem::IfElse {
                then_item,
                else_item,
                ..
            } => {
                self.expand_dist_default_item(handle, then_item);
                if let Some(e) = else_item {
                    self.expand_dist_default_item(handle, e);
                }
            }
            ConstraintItem::Foreach { item, .. } | ConstraintItem::Soft(item) => {
                self.expand_dist_default_item(handle, item)
            }
            ConstraintItem::Block(items) => self.expand_dist_defaults(handle, items),
            _ => {}
        }
    }

    /// The domain `[lo, hi]` of the property `expr` names, from its current
    /// value's width and signedness.
    fn dist_property_domain(&self, handle: usize, expr: &Expression) -> Option<(i128, i128)> {
        let ExprKind::Ident(h) = &expr.kind else {
            return None;
        };
        let [seg] = h.path.as_slice() else {
            return None;
        };
        if !seg.selects.is_empty() {
            return None;
        }
        let v = self
            .heap
            .get(handle)?
            .as_ref()?
            .read_prop(&seg.name.name)?;
        if v.is_real || v.width == 0 || v.width > 63 {
            return None;
        }
        let w = v.width;
        Some(if v.is_signed {
            (-(1i128 << (w - 1)), (1i128 << (w - 1)) - 1)
        } else {
            (0, (1i128 << w) - 1)
        })
    }

    /// The ranges and weights of a dist with its default item replaced by
    /// the gaps between the other items. `None` keeps the dist as written.
    fn dist_without_default(
        &self,
        handle: usize,
        expr: &Expression,
        range: &[ConstraintRange],
        weights: &[Option<DistWeight>],
    ) -> Option<(Vec<ConstraintRange>, Vec<Option<DistWeight>>)> {
        let (dlo, dhi) = self.dist_property_domain(handle, expr)?;
        let params = Some(&self.module.parameters);
        let bound = |e: &Expression, dollar: i128| -> Option<i128> {
            if matches!(e.kind, ExprKind::Dollar) {
                return Some(dollar);
            }
            super::elaborate::const_eval_i64_with_params(e, params).map(i128::from)
        };
        let mut default_weight = None;
        let mut listed: Vec<(i128, i128)> = Vec::new();
        let mut kept_ranges = Vec::new();
        let mut kept_weights = Vec::new();
        for (i, r) in range.iter().enumerate() {
            let w = weights.get(i).cloned().flatten();
            if let Some(DistWeight::Default(e)) = &w {
                default_weight = Some(bound(e, 0)?);
                continue;
            }
            let (lo, hi) = match r {
                ConstraintRange::Value(e) => {
                    let v = bound(e, dhi)?;
                    (v, v)
                }
                ConstraintRange::Range { lo, hi } => (bound(lo, dlo)?, bound(hi, dhi)?),
            };
            listed.push((lo.min(hi), lo.max(hi)));
            kept_ranges.push(r.clone());
            kept_weights.push(Some(Self::scaled_dist_weight(w, expr.span)));
        }
        let default_weight = u64::try_from(default_weight?).ok()?;
        let gaps = Self::dist_gaps(dlo, dhi, &mut listed);
        let total: i128 = gaps.iter().map(|(lo, hi)| hi - lo + 1).sum();
        // A default of weight 0, or one with no value left, admits nothing.
        if default_weight != 0 && total != 0 {
            let mass = default_weight as f64 * SCALE as f64;
            for (lo, hi) in gaps {
                let share = (mass * (hi - lo + 1) as f64 / total as f64).round().max(1.0);
                let lit = |v: i128| Self::dist_literal(v, expr.span);
                kept_ranges.push(ConstraintRange::Range {
                    lo: lit(lo),
                    hi: lit(hi),
                });
                kept_weights.push(Some(DistWeight::Total(Self::dist_literal(
                    share as i128,
                    expr.span,
                ))));
            }
        }
        Some((kept_ranges, kept_weights))
    }

    /// `w` scaled by SCALE; no weight is `:= 1`.
    fn scaled_dist_weight(w: Option<DistWeight>, span: crate::ast::Span) -> DistWeight {
        let scaled = |e: Expression| {
            Expression::new(
                ExprKind::Binary {
                    op: crate::ast::expr::BinaryOp::Mul,
                    left: Box::new(Expression::new(ExprKind::Paren(Box::new(e)), span)),
                    right: Box::new(Self::dist_literal(SCALE as i128, span)),
                },
                span,
            )
        };
        match w {
            Some(DistWeight::Total(e)) => DistWeight::Total(scaled(e)),
            Some(DistWeight::Each(e)) => DistWeight::Each(scaled(e)),
            _ => DistWeight::Each(Self::dist_literal(SCALE as i128, span)),
        }
    }

    /// `[lo, hi]` minus the union of `listed`, as sorted disjoint ranges.
    fn dist_gaps(lo: i128, hi: i128, listed: &mut [(i128, i128)]) -> Vec<(i128, i128)> {
        listed.sort_unstable();
        let mut gaps = Vec::new();
        let mut next = lo;
        for &(l, h) in listed.iter() {
            if h < next || l > hi {
                continue;
            }
            if l > next {
                gaps.push((next, l - 1));
            }
            next = next.max(h + 1);
        }
        if next <= hi {
            gaps.push((next, hi));
        }
        gaps
    }

    /// A 64-bit literal of `v` (negated for a negative `v`).
    fn dist_literal(v: i128, span: crate::ast::Span) -> Expression {
        let lit = Expression::new(
            ExprKind::Number(crate::ast::expr::NumberLiteral::Integer {
                size: Some(64),
                signed: true,
                base: crate::ast::expr::NumberBase::Decimal,
                value: v.unsigned_abs().to_string(),
                cached_val: crate::ast::cache::LiteralCache::new(None),
            }),
            span,
        );
        if v < 0 {
            Expression::new(
                ExprKind::Unary {
                    op: crate::ast::expr::UnaryOp::Minus,
                    operand: Box::new(lit),
                },
                span,
            )
        } else {
            lit
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Simulator;

    #[test]
    fn gaps_are_the_domain_minus_the_listed_ranges() {
        let mut listed = vec![(8, 9), (0, 0), (9, 12), (20, 30)];
        assert_eq!(
            Simulator::dist_gaps(0, 15, &mut listed),
            [(1, 7), (13, 15)]
        );
        assert_eq!(Simulator::dist_gaps(0, 3, &mut []), [(0, 3)]);
        assert_eq!(Simulator::dist_gaps(0, 3, &mut [(0, 3)]), []);
    }
}
