//! Streams of unpacked structs held in an array, a queue, an associative
//! array or a class object (§11.4.14).
//!
//! §11.4.14.1 streams an unpacked array element by element and an unpacked
//! struct member by member, whatever holds them; §11.4.14.3 unpacks in the
//! same order. Such a struct has no value of its own: only its leaves
//! (`sa[1].a`) are stored. So an operand that reaches one is replaced by its
//! leaves, spelled as the select chains a statement would use. A whole struct
//! variable, formal or local keeps `stream_struct_operand`.

use super::enum_receivers::Rank;
use super::*;

/// An operand of a stream that holds unpacked structs.
struct StructStream {
    /// The operand without its parentheses.
    base: Expression,
    /// Rows `base` selects of its first dimension, first streamed first; all
    /// of them when `None`.
    rows: Option<(i64, i64)>,
    dt: DataType,
    rank: Rank,
    /// Bits one struct streams.
    bits: usize,
}

impl Simulator {
    /// Whether `dt` itself is an unpacked struct, not following typedefs.
    pub(super) fn dt_has_unpacked_struct(dt: &DataType) -> bool {
        matches!(dt, DataType::Struct(su) if Self::spreads_member_wise(su))
    }

    /// Whether any unpacked struct type exists in the design; a design
    /// without one skips the type walk of every stream operand. A procedural
    /// local declared later with such a type sets it too.
    pub(super) fn design_has_unpacked_structs(&self) -> bool {
        match self.unpacked_struct_presence.get() {
            1 => return false,
            2 => return true,
            _ => {}
        }
        let has = Self::dt_has_unpacked_struct;
        let found = self.module.typedef_types.values().any(has)
            || self.module.var_decl_types.values().any(has)
            || self.module.classes.values().any(|c| {
                c.property_types.values().any(has) || c.typedef_targets.values().any(has)
            });
        self.unpacked_struct_presence.set(if found { 2 } else { 1 });
        found
    }

    /// `e` as a stream operand made of unpacked structs, or `None`: any other
    /// type, or a struct `stream_struct_operand` finds whole.
    fn struct_stream(&mut self, e: &Expression) -> Option<StructStream> {
        if !self.design_has_unpacked_structs() {
            return None;
        }
        let mut e = e;
        while let ExprKind::Paren(i) = &e.kind {
            e = i;
        }
        let (base, range) = match &e.kind {
            ExprKind::Ident(_) | ExprKind::MemberAccess(_) | ExprKind::Index { .. } => (e, None),
            ExprKind::RangeSelect(r) => (r.expr.as_ref(), Some(r)),
            _ => return None,
        };
        let (dt, rank) = self.receiver_decl_type(base, 0)?;
        // §11.4.14.1: an unpacked struct streams member by member; an UNTAGGED
        // union element streams as its FIRST member only (the others are
        // alternate views of the same storage). Both are routed here so the
        // normally-whole-struct path can also run a collection of unions.
        let su = self.unpacked_struct_of(&dt);
        let bits = if let Some(su) = &su {
            self.struct_leaf_layout("X", su)
                .iter()
                .map(|(_, _, w, _)| *w as usize)
                .sum()
        } else if let Some(w) = self.union_first_width(&dt) {
            w as usize
        } else {
            return None;
        };
        let rows = match range {
            None => None,
            Some(_) if rank.is_element() => return None,
            Some(r) => {
                use crate::ast::expr::RangeKind;
                let l = self.eval_expr(&r.left).to_i64()?;
                let w = self.eval_expr(&r.right).to_i64()?;
                Some(match r.kind {
                    RangeKind::Constant => (l.min(w), l.max(w)),
                    RangeKind::IndexedUp => (l, l + w - 1),
                    RangeKind::IndexedDown => (l - w + 1, l),
                })
            }
        };
        if rank.is_element() && self.stream_struct_operand(base).is_some() {
            return None;
        }
        let open = self.is_open_array(base, rank);
        let rank = if open { Rank::Open } else { rank };
        (bits > 0).then(|| StructStream { base: base.clone(), rows, dt, rank, bits })
    }

    /// Whether the first dimension of `e` is that of a queue, a dynamic array
    /// or an associative array, which hold the elements they have now.
    fn is_open_array(&mut self, e: &Expression, rank: Rank) -> bool {
        matches!(rank, Rank::Open)
            || !rank.is_element()
                && (self.assoc_operand_name(e).is_some()
                    || self.array_operand_name(e).is_some_and(|n| self.has_dynamic_array(&n)))
    }

    fn array_query(&mut self, name: &str, e: &Expression) -> Option<i64> {
        let q = Expression::new(
            ExprKind::SystemCall(Box::new(SystemCallData {
                name: name.to_string(),
                args: vec![e.clone()],
            })),
            e.span,
        );
        self.eval_expr(&q).to_i64()
    }

    /// The elements of the first dimension of array `e`, in stream order: a
    /// fixed dimension from its left bound, a queue or dynamic array from
    /// index 0, an associative array in index order.
    fn stream_rows(&mut self, e: &Expression, open: bool) -> Vec<Expression> {
        const MAX: i64 = 1 << 20;
        if open {
            if let Some(store) = self.assoc_operand_name(e) {
                let keys = self.assoc_top_level_keys_shared(&store);
                return keys
                    .iter()
                    .map(|k| {
                        let v = self.assoc_foreach_key_value(&store, k);
                        let index = if self.is_string_keyed_array(&store) {
                            Expression::new(ExprKind::StringLiteral(k.clone()), e.span)
                        } else {
                            Self::literal_of(&v, e.span)
                        };
                        Expression::new(
                            ExprKind::Index { expr: Box::new(e.clone()), index: Box::new(index) },
                            e.span,
                        )
                    })
                    .collect();
            }
            let n = self.array_query("$size", e).unwrap_or(0).clamp(0, MAX);
            return (0..n).map(|i| Self::index_expr(e, i)).collect();
        }
        let (Some(l), Some(r)) = (self.array_query("$left", e), self.array_query("$right", e))
        else {
            return Vec::new();
        };
        if (l - r).abs() >= MAX {
            return Vec::new();
        }
        if l <= r {
            (l..=r).map(|i| Self::index_expr(e, i)).collect()
        } else {
            (r..=l).rev().map(|i| Self::index_expr(e, i)).collect()
        }
    }

    /// The structs `s` streams, in order.
    fn struct_stream_elems(&mut self, s: &StructStream) -> Vec<Expression> {
        let mut level = match (s.rank.is_element(), s.rows) {
            (true, _) => return vec![s.base.clone()],
            (false, None) => self.stream_rows(&s.base, matches!(s.rank, Rank::Open)),
            (false, Some((lo, hi))) => {
                let down = !matches!(s.rank, Rank::Open)
                    && self.array_query("$left", &s.base) > self.array_query("$right", &s.base);
                let mut rows: Vec<_> =
                    (lo..=hi).take(1 << 20).map(|i| Self::index_expr(&s.base, i)).collect();
                if down {
                    rows.reverse();
                }
                rows
            }
        };
        // Every row has the type of the first.
        while let Some((_, rank)) = level.first().and_then(|e| self.receiver_decl_type(e, 0)) {
            if rank.is_element() {
                break;
            }
            let open = self.is_open_array(&level[0], rank);
            level = level.iter().flat_map(|e| self.stream_rows(e, open)).collect();
        }
        level
    }

    /// The storage leaves of the struct `e` names, first member first, with
    /// their widths.
    fn struct_expr_leaves(&mut self, e: &Expression, dt: &DataType) -> Vec<(Expression, u32)> {
        if let Some(su) = self.unpacked_struct_of(dt) {
            let mut leaves = Vec::new();
            self.unpacked_struct_leaves("X", e, &su, 0, &mut leaves);
            leaves.into_iter().map(|(_, x, w, _)| (x, w)).collect()
        } else if let Some((fmd, w)) = self.union_first_member(dt) {
            // §11.4.14.1: an untagged union element streams as its FIRST
            // member only.
            let leaf = Expression::new(
                ExprKind::MemberAccess(Box::new(crate::ast::expr::MemberAccessData {
                    expr: Box::new(e.clone()),
                    member: crate::ast::Identifier {
                        name: fmd.clone(),
                        span: e.span,
                    },
                    scoped: false,
                })),
                e.span,
            );
            vec![(leaf, w)]
        } else {
            Vec::new()
        }
    }

    /// The first declared member of an untagged union type `dt` (following
    /// typedefs), if `dt` is one, as `(name, width)`; `None` otherwise.
    fn union_first_member(&mut self, dt: &DataType) -> Option<(String, u32)> {
        let DataType::Struct(u) = self.resolve_dt_ref(dt) else {
            return None;
        };
        if !matches!(
            u.kind,
            crate::ast::types::StructUnionKind::Union
        ) || u.packed {
            return None;
        }
        let fm = u.members.first()?;
        let name = fm.declarators.first()?.name.name.clone();
        let w = super::elaborate::resolve_type_width(
            &fm.data_type,
            Some(&self.module.parameters),
            Some(&self.module.typedefs),
        );
        (w > 0).then_some((name, w))
    }

    /// The streamed width in bits of a whole untagged union element type
    /// (its first member's width), or `None` when `dt` is not an untagged
    /// union.
    fn union_first_width(&mut self, dt: &DataType) -> Option<u32> {
        self.union_first_member(dt).map(|(_, w)| w)
    }

    /// §11.4.14.1: the bits stream operand `e` holds when it reaches
    /// unpacked structs in an array, a collection or a class object.
    pub(super) fn struct_stream_packed(&mut self, e: &Expression) -> Option<Value> {
        let s = self.struct_stream(e)?;
        let mut vals = Vec::new();
        for x in self.struct_stream_elems(&s) {
            for (leaf, w) in self.struct_expr_leaves(&x, &s.dt) {
                let mut v = self.eval_expr(&leaf);
                if v.is_real {
                    v = Value::from_u64(v.to_f64().to_bits(), 64);
                }
                v.is_signed = false;
                vals.push(if v.width == w { v } else { v.resize(w) });
            }
        }
        Some(Value::concat_refs(vals.iter()))
    }

    /// The bits a stream target takes when nothing about it can grow.
    fn fixed_stream_bits(&mut self, e: &Expression) -> usize {
        let Some(s) = self.struct_stream(e) else {
            if self.dyn_stream_operand(e).is_some() || self.is_plain_stream_queue(e) {
                let fixed = matches!(&e.kind, ExprKind::Ident(h)
                    if self.is_fixed_1d_array(&self.resolve_hier_name(h)));
                if !fixed {
                    return 0;
                }
            }
            return self.stream_target_width_bits(e) as usize;
        };
        if matches!(s.rank, Rank::Open) && self.assoc_operand_name(&s.base).is_none() {
            return s.rows.map_or(0, |(lo, hi)| (hi - lo + 1).max(0) as usize * s.bits);
        }
        self.struct_stream_elems(&s).len() * s.bits
    }

    /// §11.4.14.3: unpack `ordered`, the stream after any slice reordering,
    /// into `exprs` when one of them reaches unpacked structs. Each target
    /// takes its share from the left; the first queue or dynamic array takes
    /// all the targets after it do not need. False, with nothing done, when
    /// no target holds such a struct.
    pub(super) fn unpack_struct_streams(
        &mut self,
        stmt: &Statement,
        exprs: &[Expression],
        ordered: &Value,
    ) -> bool {
        if !self.design_has_unpacked_structs()
            || !exprs.iter().any(|e| self.struct_stream(e).is_some())
        {
            return false;
        }
        let total = ordered.width as usize;
        let fixed: Vec<usize> = exprs.iter().map(|e| self.fixed_stream_bits(e)).collect();
        let need: usize = fixed.iter().sum();
        if need > total {
            self.emit_severity_text(
                "Error",
                &format!(
                    "Width do not match between LHS and RHS: streaming concat target ({need} bits) exceeds the source ({total})"
                ),
            );
            self.saw_fatal = true;
            return true;
        }
        let mut spare = total - need;
        let mut msb = total;
        for (e, fixed) in exprs.iter().zip(fixed) {
            let s = self.struct_stream(e);
            let mut share = fixed;
            if let Some(s) = &s {
                if matches!(s.rank, Rank::Open)
                    && let Some(store) = self
                        .array_operand_name(&s.base)
                        .filter(|n| self.has_dynamic_array(n))
                {
                    match s.rows {
                        None => {
                            let n = spare / s.bits;
                            self.set_queue_size(&store, n as u64);
                            share = n * s.bits;
                            spare -= share;
                        }
                        // §11.4.14.4: the array grows to hold the range.
                        Some((_, hi)) if hi >= 0 && hi as u64 >= self.get_queue_size(&store) => {
                            self.set_queue_size(&store, hi as u64 + 1);
                        }
                        Some(_) => {}
                    }
                }
            } else if share == 0 {
                share = spare;
                spare = 0;
            }
            if share == 0 {
                continue;
            }
            let piece = ordered.range_select(msb - 1, msb - share);
            msb -= share;
            let Some(s) = s else {
                let target = Self::plain_stream(e);
                self.exec_stmt_blocking_assign_body(stmt, &target, &Self::literal_of(&piece, e.span));
                continue;
            };
            let mut at = share;
            for x in self.struct_stream_elems(&s) {
                for (leaf, w) in self.struct_expr_leaves(&x, &s.dt) {
                    let w = w as usize;
                    if w == 0 || w > at {
                        break;
                    }
                    let v = piece.range_select(at - 1, at - w);
                    at -= w;
                    self.assign_value(&leaf, &v);
                }
            }
        }
        self.settle_after_proc_write();
        true
    }

    /// `{>>{e}}`.
    pub(super) fn plain_stream(e: &Expression) -> Expression {
        Expression::new(
            ExprKind::StreamOp(Box::new(StreamOpData {
                left_to_right: false,
                slice_size: None,
                exprs: vec![e.clone()],
            })),
            e.span,
        )
    }

    /// §11.4.14.2, §11.4.14.3: `lvalue = {>>{...}}` with unpacked structs in
    /// an array, a collection or a class object as the target. The stream is
    /// left-justified in a wider target. False for any other target.
    pub(super) fn assign_stream_to_structs(
        &mut self,
        stmt: &Statement,
        lvalue: &Expression,
        rvalue: &Expression,
    ) -> bool {
        let Some(s) = self.struct_stream(lvalue) else {
            return false;
        };
        let w = self.fixed_stream_bits(lvalue);
        let mut v = self.eval_expr_ctx(rvalue, w as u32);
        let v_bits = v.width as usize;
        let want = if w == 0 { v_bits.div_ceil(s.bits) * s.bits } else { w };
        if v_bits > want {
            v = v.range_select(v_bits - 1, v_bits - want);
        } else if v_bits < want {
            let pad = Value::zero((want - v_bits) as u32);
            v = Value::concat_refs([&v, &pad].into_iter());
        }
        self.unpack_struct_streams(stmt, std::slice::from_ref(lvalue), &v)
    }

    /// Whether `e` is an unpacked struct, or an array a class object or a
    /// struct holds: a cast packs its elements and members (§6.24.3).
    pub(super) fn cast_operand_is_member_wise(&mut self, e: &Expression) -> bool {
        let mut e = e;
        while let ExprKind::Paren(i) = &e.kind {
            e = i;
        }
        let member = match &e.kind {
            ExprKind::Ident(h) => h.path.len() > 1,
            ExprKind::MemberAccess(_) => true,
            ExprKind::Index { .. } => false,
            _ => return false,
        };
        let structs = self.design_has_unpacked_structs();
        if !structs && (!member || self.no_class_objects()) {
            return false;
        }
        let Some((dt, rank)) = self.receiver_decl_type(e, 0) else {
            return false;
        };
        (structs && self.unpacked_struct_of(&dt).is_some()) || (member && !rank.is_element())
    }
}
