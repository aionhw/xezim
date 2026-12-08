//! Native `BTreeMap`-backed storage for SystemVerilog associative arrays
//! (§7.8–§7.9) and identity tracking for queue element `ref` aliases (§7.10.3).

use super::*;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::BTreeMap;

/// Typed key in [`AssocTable`].
///
/// Key ordering matches IEEE 1800-2023 §7.8:
/// - integral keys compare numerically (signed or unsigned per the declared index type);
/// - wildcard `[*]` keys compare as unsigned arbitrary-width integers, normalized so
///   numerically equal values (`128'h41` vs `32'h41`) share the same canonical key;
/// - string keys compare lexicographically;
/// - unpacked-struct keys compare lexicographically by members in declaration order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum AssocKey {
    Int64(i64),
    UInt64(u64),
    /// Normalized little-endian 64-bit words, trailing zeros stripped (`len >= 2`).
    WideUnsigned(Vec<u64>),
    /// Two's-complement signed integer wider than 64 bits (`words.len() == ceil(width/64)`).
    WideSigned { width: u32, words: Vec<u64> },
    Str(String),
    Struct(Vec<AssocKey>),
}

impl AssocKey {
    fn variant_rank(&self) -> u8 {
        match self {
            Self::Int64(_) | Self::WideSigned { .. } => 0,
            Self::UInt64(_) | Self::WideUnsigned(_) => 1,
            Self::Str(_) => 2,
            Self::Struct(_) => 3,
        }
    }

    /// Construct an unsigned key, normalizing values <= u64::MAX into `UInt64`.
    pub(super) fn from_unsigned_words(mut words: Vec<u64>) -> Self {
        while words.last() == Some(&0) {
            words.pop();
        }
        match words.as_slice() {
            [] => Self::UInt64(0),
            &[w0] => Self::UInt64(w0),
            _ => Self::WideUnsigned(words),
        }
    }

    /// Construct a signed key of exact bit width `width`.
    pub(super) fn from_signed_words(width: u32, words: Vec<u64>) -> Self {
        let w = width.max(1);
        if w <= 64 {
            let raw = words.first().copied().unwrap_or(0);
            let masked = if w == 64 {
                raw
            } else {
                let m = (1u64 << w) - 1;
                let sbit = 1u64 << (w - 1);
                let v = raw & m;
                if (v & sbit) != 0 { v | !m } else { v }
            };
            Self::Int64(masked as i64)
        } else {
            let need = (w as usize).div_ceil(64);
            let mut out = words;
            out.resize(need, 0);
            let top_bits = w % 64;
            if top_bits != 0 {
                let top_mask = (1u64 << top_bits) - 1;
                if let Some(last) = out.last_mut() {
                    *last &= top_mask;
                }
            }
            Self::WideSigned {
                width: w,
                words: out,
            }
        }
    }

    fn extract_words(val: &Value, width: u32) -> Vec<u64> {
        let w = width.max(1) as usize;
        if w <= 64 && let Some(u) = val.to_u64() {
            let mask = if w == 64 { u64::MAX } else { (1u64 << w) - 1 };
            return vec![u & mask];
        }
        let nwords = w.div_ceil(64);
        let mut words = vec![0u64; nwords];
        let copy_bits = w.min(val.width as usize);
        for b in 0..copy_bits {
            if val.get_bit(b) == LogicBit::One {
                words[b / 64] |= 1u64 << (b % 64);
            }
        }
        if val.is_signed && copy_bits > 0 && copy_bits < w {
            let sign = val.get_bit(copy_bits - 1) == LogicBit::One;
            if sign {
                for b in copy_bits..w {
                    words[b / 64] |= 1u64 << (b % 64);
                }
            }
        }
        words
    }

    fn is_wide_signed_neg(width: u32, words: &[u64]) -> bool {
        let bit = width.saturating_sub(1) as usize;
        let wi = bit / 64;
        words
            .get(wi)
            .is_some_and(|w| ((*w >> (bit % 64)) & 1) != 0)
    }

    fn signed_word_at(width: u32, words: &[u64], idx: usize) -> u64 {
        let neg = Self::is_wide_signed_neg(width, words);
        let fill = if neg { u64::MAX } else { 0u64 };
        let top_wi = (width.saturating_sub(1) as usize) / 64;
        match idx.cmp(&top_wi) {
            Ordering::Less => words.get(idx).copied().unwrap_or(0),
            Ordering::Equal => {
                let raw = words.get(idx).copied().unwrap_or(0);
                let top_bits = (width % 64) as usize;
                if top_bits == 0 || !neg {
                    raw
                } else {
                    raw | !((1u64 << top_bits) - 1)
                }
            }
            Ordering::Greater => fill,
        }
    }

    fn cmp_signed_parts(wa: u32, a: &[u64], wb: u32, b: &[u64]) -> Ordering {
        let neg_a = Self::is_wide_signed_neg(wa, a);
        let neg_b = Self::is_wide_signed_neg(wb, b);
        if neg_a != neg_b {
            return neg_b.cmp(&neg_a);
        }
        let nwords = wa.max(wb).div_ceil(64) as usize;
        for idx in (0..nwords).rev() {
            let aw = Self::signed_word_at(wa, a, idx);
            let bw = Self::signed_word_at(wb, b, idx);
            match aw.cmp(&bw) {
                Ordering::Equal => {}
                ord => return ord,
            }
        }
        Ordering::Equal
    }

    pub(super) fn to_value(&self, width: u32, is_signed: bool) -> Value {
        let target_w = width.max(1);
        match self {
            Self::Int64(i) => {
                let mut v = if target_w <= 64 {
                    Value::from_u64(*i as u64, target_w)
                } else {
                    let mut out = Value::from_u64(*i as u64, 64);
                    out.is_signed = true;
                    out.resize(target_w)
                };
                v.is_signed = is_signed;
                v
            }
            Self::UInt64(u) => {
                let mut v = if target_w <= 64 {
                    Value::from_u64(*u, target_w)
                } else {
                    Value::from_u64(*u, 64).resize(target_w)
                };
                v.is_signed = is_signed;
                v
            }
            Self::WideUnsigned(words) => {
                let mut v = Value::zero(target_w);
                let limit = target_w as usize;
                for (wi, &w) in words.iter().enumerate() {
                    if w == 0 {
                        continue;
                    }
                    let base = wi * 64;
                    if base >= limit {
                        break;
                    }
                    for b in 0..64.min(limit - base) {
                        if (w >> b) & 1 != 0 {
                            v.set_bit(base + b, LogicBit::One);
                        }
                    }
                }
                v.is_signed = is_signed;
                v
            }
            Self::WideSigned { width: kw, words } => {
                let mut v = Value::zero(target_w);
                let neg = Self::is_wide_signed_neg(*kw, words);
                for bit in 0..(target_w as usize) {
                    let wi = bit / 64;
                    let word = Self::signed_word_at(*kw, words, wi);
                    if (word >> (bit % 64)) & 1 != 0 {
                        v.set_bit(bit, LogicBit::One);
                    }
                }
                if target_w <= 64 && neg {
                    v.is_signed = is_signed;
                } else {
                    v.is_signed = is_signed;
                }
                v
            }
            Self::Str(s) => Value::from_string(s),
            Self::Struct(_) => Value::zero(target_w),
        }
    }

    pub(super) fn to_canon_string(&self) -> String {
        match self {
            Self::Int64(v) => v.to_string(),
            Self::UInt64(v) => v.to_string(),
            Self::WideUnsigned(words) => {
                let mut s = String::with_capacity(words.len() * 16);
                for (i, w) in words.iter().rev().enumerate() {
                    if i == 0 {
                        use std::fmt::Write;
                        let _ = write!(s, "{w:x}");
                    } else {
                        use std::fmt::Write;
                        let _ = write!(s, "{w:016x}");
                    }
                }
                s
            }
            Self::WideSigned { width, words } => {
                let mut hex = String::with_capacity((*width as usize).div_ceil(4) + 2);
                let top_nibbles = ((*width as usize).div_ceil(4)).max(1);
                let mut digits = Vec::with_capacity(top_nibbles);
                for nib in 0..top_nibbles {
                    let bit = nib * 4;
                    let wi = bit / 64;
                    let shift = bit % 64;
                    let val = (words.get(wi).copied().unwrap_or(0) >> shift) & 0xf;
                    digits.push(char::from_digit(val as u32, 16).unwrap_or('0'));
                }
                hex.push('s');
                for c in digits.into_iter().rev() {
                    hex.push(c);
                }
                hex
            }
            Self::Str(s) => encode_name_key(s).into_owned(),
            Self::Struct(fields) => {
                let mut out = String::from("{");
                for (i, f) in fields.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push_str(&f.to_canon_string());
                }
                out.push('}');
                out
            }
        }
    }
}

impl Ord for AssocKey {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Int64(a), Self::Int64(b)) => a.cmp(b),
            (Self::Int64(a), Self::WideSigned { width, words }) => {
                let aw = [*a as u64];
                Self::cmp_signed_parts(64, &aw, *width, words)
            }
            (Self::WideSigned { width, words }, Self::Int64(b)) => {
                let bw = [*b as u64];
                Self::cmp_signed_parts(*width, words, 64, &bw)
            }
            (
                Self::WideSigned {
                    width: wa,
                    words: a,
                },
                Self::WideSigned {
                    width: wb,
                    words: b,
                },
            ) => Self::cmp_signed_parts(*wa, a, *wb, b),
            (Self::UInt64(a), Self::UInt64(b)) => a.cmp(b),
            (Self::UInt64(_), Self::WideUnsigned(_)) => Ordering::Less,
            (Self::WideUnsigned(_), Self::UInt64(_)) => Ordering::Greater,
            (Self::WideUnsigned(a), Self::WideUnsigned(b)) => {
                a.len().cmp(&b.len()).then_with(|| {
                    for i in (0..a.len()).rev() {
                        match a[i].cmp(&b[i]) {
                            Ordering::Equal => {}
                            ord => return ord,
                        }
                    }
                    Ordering::Equal
                })
            }
            (Self::Str(a), Self::Str(b)) => a.cmp(b),
            (Self::Struct(a), Self::Struct(b)) => a.cmp(b),
            (Self::Int64(a), Self::UInt64(b)) => (*a as i128).cmp(&(*b as i128)),
            (Self::UInt64(a), Self::Int64(b)) => (*a as i128).cmp(&(*b as i128)),
            _ => self.variant_rank().cmp(&other.variant_rank()),
        }
    }
}

impl PartialOrd for AssocKey {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) enum AssocEntry {
    Scalar(Value),
    Compound(String),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct AssocTable {
    pub entries: BTreeMap<AssocKey, AssocEntry>,
    pub evaluated_default: Option<Value>,
}

impl Simulator {
    /// Whether any class declares a wildcard-indexed associative property,
    /// and whether any declares one keyed by an unpacked structure. Every
    /// key evaluation asks; most designs have neither, so the class walks
    /// below are skipped. Recomputed when a specialization adds a class.
    fn class_assoc_key_kinds(&self) -> (bool, bool) {
        let n = self.module.classes.len();
        let (seen, wildcard, structure) = self.class_assoc_key_kinds.get();
        if seen == n {
            return (wildcard, structure);
        }
        let (mut wildcard, mut structure) = (false, false);
        for cd in self.module.classes.values() {
            wildcard |=
                !cd.wildcard_assoc_props.is_empty() || !cd.static_wildcard_assoc_props.is_empty();
            structure |= !cd.assoc_key_struct_props.is_empty()
                || !cd.static_assoc_key_struct_props.is_empty();
        }
        self.class_assoc_key_kinds.set((n, wildcard, structure));
        (wildcard, structure)
    }

    /// Whether associative array `name` was declared with the wildcard index `[*]`.
    pub(super) fn is_wildcard_assoc_array(&self, name: &str) -> bool {
        if !self.module.wildcard_assoc_arrays.is_empty()
            && self.module.wildcard_assoc_arrays.contains(name)
        {
            return true;
        }
        if !self.class_assoc_key_kinds().0 {
            return false;
        }
        if !name.contains('#') && !name.contains("::") {
            if let Some(Some(ctx)) = self.class_context_stack.last() {
                let mut cur = Some(ctx.clone());
                while let Some(c) = cur {
                    if let Some(cd) = self.module.classes.get(&c) {
                        if cd.static_wildcard_assoc_props.contains(name) {
                            return true;
                        }
                        cur = cd.extends.clone();
                    } else {
                        break;
                    }
                }
            }
        }
        if let Some((head, member)) = name.split_once('#')
            && let Some((_, member2)) = member.rsplit_once("::")
            && let Some(cls) = head.split_once('#').map(|(c, _)| c).or(Some(head))
        {
            let mut cur = Some(cls.to_string());
            while let Some(c) = cur {
                if let Some(cd) = self.module.classes.get(&c) {
                    if cd.static_wildcard_assoc_props.contains(member2) {
                        return true;
                    }
                    cur = cd.extends.clone();
                } else {
                    break;
                }
            }
        }
        if let Some((handle, rest)) = Self::parse_handle_prefix(name) {
            let member = rest.split('[').next().unwrap_or(rest);
            let mut cur = self
                .heap
                .get(handle)
                .and_then(|o| o.as_ref())
                .map(|i| i.class_name.to_string());
            while let Some(c) = cur {
                if let Some(cd) = self.module.classes.get(&c) {
                    if cd.wildcard_assoc_props.contains(member) {
                        return true;
                    }
                    cur = cd.extends.clone();
                } else {
                    break;
                }
            }
        }
        false
    }

    /// Declared unpacked-struct key type for associative array `name` (§7.8.5).
    pub(super) fn assoc_struct_key_type(&self, name: &str) -> Option<DataType> {
        if !self.module.assoc_key_struct_types.is_empty()
            && let Some(dt) = self.module.assoc_key_struct_types.get(name)
        {
            return Some(dt.clone());
        }
        if !self.class_assoc_key_kinds().1 {
            return None;
        }
        if !name.contains('#') && !name.contains("::") {
            if let Some(Some(ctx)) = self.class_context_stack.last() {
                let mut cur = Some(ctx.clone());
                while let Some(c) = cur {
                    if let Some(cd) = self.module.classes.get(&c) {
                        if let Some(dt) = cd.static_assoc_key_struct_props.get(name) {
                            return Some(dt.clone());
                        }
                        cur = cd.extends.clone();
                    } else {
                        break;
                    }
                }
            }
        }
        if let Some((head, member)) = name.split_once('#')
            && let Some((_, member2)) = member.rsplit_once("::")
            && let Some(cls) = head.split_once('#').map(|(c, _)| c).or(Some(head))
        {
            let mut cur = Some(cls.to_string());
            while let Some(c) = cur {
                if let Some(cd) = self.module.classes.get(&c) {
                    if let Some(dt) = cd.static_assoc_key_struct_props.get(member2) {
                        return Some(dt.clone());
                    }
                    cur = cd.extends.clone();
                } else {
                    break;
                }
            }
        }
        if let Some((handle, rest)) = Self::parse_handle_prefix(name) {
            let member = rest.split('[').next().unwrap_or(rest);
            let mut cur = self
                .heap
                .get(handle)
                .and_then(|o| o.as_ref())
                .map(|i| i.class_name.to_string());
            while let Some(c) = cur {
                if let Some(cd) = self.module.classes.get(&c) {
                    if let Some(dt) = cd.assoc_key_struct_props.get(member) {
                        return Some(dt.clone());
                    }
                    cur = cd.extends.clone();
                } else {
                    break;
                }
            }
        }
        None
    }

    /// Whether keys of associative array `name` are class handles (for GC tracing).
    pub(super) fn assoc_key_is_class(&self, name: &str) -> bool {
        if self.has_extra_class_colls
            && let Some((h, rel)) = Self::parse_handle_prefix(name)
            && let Some((_, _, key_is_class, _)) = self
                .heap
                .get(h)
                .and_then(Option::as_deref)
                .and_then(|i| i.extra_assoc_meta(rel))
        {
            return key_is_class;
        }
        if !self.module.assoc_key_type_names.is_empty()
            && let Some(kn) = self.module.assoc_key_type_names.get(name)
        {
            return self.module.classes.contains_key(kn.as_str());
        }
        if let Some((handle, rest)) = Self::parse_handle_prefix(name) {
            let member = rest.split('[').next().unwrap_or(rest);
            let mut cur = self
                .heap
                .get(handle)
                .and_then(|o| o.as_ref())
                .map(|i| i.class_name.to_string());
            while let Some(c) = cur {
                if let Some(cd) = self.module.classes.get(&c) {
                    if let Some(kn) = cd.assoc_key_types.get(member) {
                        return self.module.classes.contains_key(kn.as_str());
                    }
                    cur = cd.extends.clone();
                } else {
                    break;
                }
            }
        }
        false
    }

    fn assoc_key_from_dt_val(&self, dt: &DataType, val: &Value) -> Option<AssocKey> {
        let resolved = self.resolve_dt_ref(dt);
        if matches!(
            resolved,
            DataType::Simple {
                kind: crate::ast::types::SimpleType::String,
                ..
            }
        ) {
            return Some(AssocKey::Str(val.to_sv_string()));
        }
        if val.has_xz() {
            return None;
        }
        let w = super::elaborate::resolve_type_width(
            resolved,
            Some(&self.module.parameters),
            Some(&self.module.typedefs),
        )
        .max(1);
        let is_signed =
            super::elaborate::is_type_signed_resolved(resolved, &self.module.typedef_types);
        let fitted = val.resize_for_assign(w);
        let words = AssocKey::extract_words(&fitted, w);
        if is_signed {
            Some(AssocKey::from_signed_words(w, words))
        } else {
            Some(AssocKey::from_unsigned_words(words))
        }
    }

    fn eval_assoc_struct_key(&mut self, expr: &Expression, dt: &DataType) -> Option<AssocKey> {
        let resolved = self.resolve_dt_ref(dt).clone();
        let DataType::Struct(su) = resolved else {
            let v = self.eval_expr(expr);
            return self.assoc_key_from_dt_val(dt, &v);
        };
        if su.packed {
            let v = self.eval_expr(expr);
            return self.assoc_key_from_dt_val(dt, &v);
        }
        let mut fields = Vec::new();
        let unwrapped = Self::peel_pattern_parens(expr);
        if let ExprKind::AssignmentPattern(items) = &unwrapped.kind {
            let ordered = self.pattern_ordered(items);
            let mut idx = 0usize;
            for m in &su.members {
                for decl in &m.declarators {
                    let field_expr = ordered.get(idx).copied().or_else(|| {
                        items.iter().find_map(|it| match it {
                            AssignmentPatternItem::Named(nk, expr)
                                if nk.ident.name == decl.name.name =>
                            {
                                Some(expr)
                            }
                            AssignmentPatternItem::Default(e) => Some(e),
                            _ => None,
                        })
                    });
                    idx += 1;
                    let Some(fe) = field_expr else {
                        return None;
                    };
                    let fk = if matches!(
                        self.resolve_dt_ref(&m.data_type),
                        DataType::Struct(sub) if !sub.packed
                    ) {
                        self.eval_assoc_struct_key(fe, &m.data_type)?
                    } else {
                        let fv = self.eval_expr(fe);
                        self.assoc_key_from_dt_val(&m.data_type, &fv)?
                    };
                    fields.push(fk);
                }
            }
            return Some(AssocKey::Struct(fields));
        }

        // Read member-by-member using synthesized `MemberAccess` nodes so local,
        // module, array-element, and class-property structs all resolve uniformly.
        for m in &su.members {
            for decl in &m.declarators {
                let member_expr = Expression::new(
                    ExprKind::MemberAccess {
                        expr: Box::new(expr.clone()),
                        member: decl.name.clone(),
                    },
                    expr.span,
                );
                let fk = if matches!(
                    self.resolve_dt_ref(&m.data_type),
                    DataType::Struct(sub) if !sub.packed
                ) {
                    self.eval_assoc_struct_key(&member_expr, &m.data_type)?
                } else {
                    let fv = self.eval_expr(&member_expr);
                    self.assoc_key_from_dt_val(&m.data_type, &fv)?
                };
                fields.push(fk);
            }
        }
        Some(AssocKey::Struct(fields))
    }

    fn peel_pattern_parens(mut expr: &Expression) -> &Expression {
        while let ExprKind::Paren(inner) = &expr.kind {
            expr = inner.as_ref();
        }
        expr
    }

    /// Resolve `base` to its declared unpacked-struct associative key type, if any.
    pub(super) fn assoc_struct_key_type_for_expr(&mut self, base: &Expression) -> Option<DataType> {
        let an = self
            .expr_assoc_name(base)
            .or_else(|| self.plain_assoc_operand(base))?;
        self.assoc_struct_key_type(&an)
    }

    fn assoc_key_to_expr(key: &AssocKey, span: crate::ast::Span) -> Expression {
        let kind = match key {
            AssocKey::Struct(fields) => ExprKind::AssignmentPattern(
                fields
                    .iter()
                    .map(|f| AssignmentPatternItem::Ordered(Self::assoc_key_to_expr(f, span)))
                    .collect(),
            ),
            AssocKey::Str(s) => ExprKind::StringLiteral(s.clone()),
            AssocKey::Int64(v) => {
                let raw = *v as u64;
                ExprKind::Number(NumberLiteral::Integer {
                    size: Some(64),
                    signed: true,
                    base: NumberBase::Binary,
                    value: Value::from_u64(raw, 64).to_bin(),
                    cached_val: crate::ast::cache::LiteralCache::new(Some((raw, 0u64, 64u32))),
                })
            }
            AssocKey::UInt64(v) => ExprKind::Number(NumberLiteral::Integer {
                size: Some(64),
                signed: false,
                base: NumberBase::Binary,
                value: Value::from_u64(*v, 64).to_bin(),
                cached_val: crate::ast::cache::LiteralCache::new(Some((*v, 0u64, 64u32))),
            }),
            AssocKey::WideUnsigned(words) => {
                let w = (words.len() as u32 * 64).max(65);
                let val = key.to_value(w, false);
                ExprKind::Number(NumberLiteral::Integer {
                    size: Some(w),
                    signed: false,
                    base: NumberBase::Binary,
                    value: val.to_bin(),
                    cached_val: crate::ast::cache::LiteralCache::new(None),
                })
            }
            AssocKey::WideSigned { width, .. } => {
                let w = (*width).max(1);
                let val = key.to_value(w, true);
                ExprKind::Number(NumberLiteral::Integer {
                    size: Some(w),
                    signed: true,
                    base: NumberBase::Binary,
                    value: val.to_bin(),
                    cached_val: crate::ast::cache::LiteralCache::new(None),
                })
            }
        };
        Expression::new(kind, span)
    }

    /// Evaluate an unpacked-struct AA key expression once and freeze it as a canonical
    /// pattern literal so side effects and NBA schedule-time values are preserved (§7.8.5).
    pub(super) fn freeze_struct_key_expr(
        &mut self,
        expr: &Expression,
        dt: &DataType,
    ) -> Option<Expression> {
        let key = self.eval_assoc_struct_key(expr, dt)?;
        Some(Self::assoc_key_to_expr(&key, expr.span))
    }

    /// Evaluate `index` as a typed [`AssocKey`] for associative array `name`.
    /// Returns `None` if an integral index (or integral struct key field) has X/Z bits (§7.8.1/§7.8.6).
    pub(super) fn eval_assoc_key(&mut self, name: &str, index: &Expression) -> Option<AssocKey> {
        if let Some(dt) = self.assoc_struct_key_type(name) {
            return self.eval_assoc_struct_key(index, &dt);
        }
        let iv = self.eval_expr(index);
        self.assoc_key_from_val(name, &iv)
    }

    /// Convert an already-evaluated index [`Value`] into a typed [`AssocKey`].
    /// Returns `None` for non-string keys containing X/Z bits (§7.8).
    pub(super) fn assoc_key_from_val(&self, name: &str, val: &Value) -> Option<AssocKey> {
        if self.is_string_keyed_array(name) {
            return Some(AssocKey::Str(val.to_sv_string()));
        }
        if val.has_xz() {
            return None;
        }
        if self.is_wildcard_assoc_array(name) {
            // §7.8.1: wildcard `[*]` treats integral indices as unsigned regardless
            // of operand signedness and compares arbitrarily wide indices numerically.
            let words = AssocKey::extract_words(val, val.width.max(1));
            return Some(AssocKey::from_unsigned_words(words));
        }
        if let Some((kw, is_signed)) = self.assoc_index_width_for(name) {
            // §7.8.4: integral index converts to declared key type width + signedness.
            let fitted = val.resize_for_assign(kw.max(1));
            let words = AssocKey::extract_words(&fitted, kw.max(1));
            if is_signed {
                return Some(AssocKey::from_signed_words(kw, words));
            }
            return Some(AssocKey::from_unsigned_words(words));
        }
        // Fallback for class-handle or unresolved untyped index.
        let words = AssocKey::extract_words(val, val.width.max(1));
        if val.is_signed && val.width <= 64 {
            Some(AssocKey::from_signed_words(val.width, words))
        } else {
            Some(AssocKey::from_unsigned_words(words))
        }
    }

    /// Whether the element type of associative array `name` is 2-state.
    pub(super) fn is_assoc_elem_two_state(&self, name: &str) -> bool {
        if self.module.two_state_signals.contains(name) {
            return true;
        }
        if let Some(dt) = self.assoc_elem_decl_type(name) {
            return super::elaborate::is_type_two_state_resolved(dt, &self.module.typedef_types);
        }
        if let Some(pos) = name.find('#')
            && let Ok(handle) = name[..pos].parse::<usize>()
        {
            let member = name[pos + 1..].split('[').next().unwrap_or(&name[pos + 1..]);
            return self.class_prop_two_state(handle, member);
        }
        false
    }

    /// Fit `val` to the declared element width, 2-state value set, and signedness of AA `name`.
    pub(super) fn fit_assoc_elem_val(&self, name: &str, val: Value) -> Value {
        if val.is_real || self.is_string_collection(name) {
            // §6.12: a `shortreal` element holds a binary32, so a double
            // rounds to the nearest single (`1.0/3.0` reads back as the
            // f32 pattern, not the full f64), like the fixed/local-array
            // paths in `fit_block_local_array_elem`. A plain `real` element
            // keeps the double (and `is_string_collection` always keeps the
            // original).
            if val.is_real && !self.is_string_collection(name) && self.name_is_shortreal(name) {
                return Value::from_f64(val.to_f64() as f32 as f64);
            }
            return val;
        }
        let mut fitted = match self.assoc_elem_width(name) {
            Some(w) if (w != val.width || val.is_fill) && w > 0 => val.resize_for_assign(w),
            _ => val,
        };
        if fitted.has_xz() && self.is_assoc_elem_two_state(name) {
            fitted = fitted.to_two_state();
        }
        if let Some(sg) = self.assoc_elem_signed(name) {
            fitted.is_signed = sg;
        } else if !fitted.is_signed && self.signed_class_coll(name) {
            fitted = self.fit_signed_class_coll_elem(name, fitted);
        }
        fitted
    }

    /// Parse `<handle>#<rest>` in a single pass with zero `memchr` calls.
    /// Rejects any non-digit-prefixed name (identifiers, `Class#spec::...`) immediately.
    #[inline(always)]
    pub(super) fn parse_handle_prefix(name: &str) -> Option<(usize, &str)> {
        let bytes = name.as_bytes();
        let first = *bytes.first()?;
        if !first.is_ascii_digit() {
            return None;
        }
        let mut h: usize = (first - b'0') as usize;
        let mut i = 1;
        while i < bytes.len() {
            let b = bytes[i];
            if b == b'#' {
                return Some((h, &name[i + 1..]));
            }
            if !b.is_ascii_digit() {
                return None;
            }
            h = h.checked_mul(10)?.checked_add((b - b'0') as usize)?;
            i += 1;
        }
        None
    }

    /// Parse a top-level class instance collection name (`<handle>#<member>`,
    /// excluding nested `[` / `.` sub-elements and `::` statics) into
    /// `(handle, coll_slot)` when the instance's `ClassLayout` assigns it a slot.
    #[inline]
    pub(super) fn parse_class_coll_slot(&self, name: &str) -> Option<(usize, u16)> {
        let (handle, member) = Self::parse_handle_prefix(name)?;
        if member
            .as_bytes()
            .iter()
            .any(|&b| b == b'[' || b == b'.' || b == b':')
        {
            return None;
        }
        let inst = self.heap.get(handle)?.as_deref()?;
        let slot = inst.layout.as_deref()?.coll_slot_of(member)?;
        Some((handle, slot))
    }

    /// Resolve `<handle>#<rel_path>` to `(handle, rel_path)` where `rel_path`
    /// is a struct/aggregate-nested collection stored in the instance's
    /// per-object `extra` map (e.g. `st.a`, `st.in.q`, `aa[k].q`). Fast exit
    /// for designs with no nested collections or non-handle-prefixed names.
    #[inline]
    pub(super) fn parse_class_extra_coll<'a>(&self, name: &'a str) -> Option<(usize, &'a str)> {
        if !self.has_extra_class_colls {
            return None;
        }
        let (handle, rel) = Self::parse_handle_prefix(name)?;
        let inst = self.heap.get(handle)?.as_deref()?;
        if !inst.has_extra_colls() {
            return None;
        }
        // A materialized extra collection (or a plain non-row owned member).
        if inst.extra_coll(rel).is_some() {
            return Some((handle, rel));
        }
        // An as-yet-unmaterialized element ROW of a per-object dynamic-of-assoc
        // or fixed-of-collection parent (`{h}#st.d[0]`, `{h}#dd[0]`,
        // `{h}#signedarr[0]`): the row lives in `extra` once written, but
        // reads/index-checking call here before any write, so recognize it
        // from the parent metadata.
        if rel.ends_with(']')
            && (inst.coll_tail_at(rel).is_some() || inst.dyn_assoc_ancestor_legacy(rel).is_some())
        {
            return Some((handle, rel));
        }
        None
    }

    /// When instance-relative `rel` is an element row at any depth (`st.d[0]`,
    /// `v[0][5]`, trailing `]`) under a per-object `rows_external && rows_assoc`
    /// dynamic-of-assoc parent, that parent's rel (`st.d`, `v`). `None` otherwise.
    fn extra_dyn_assoc_row_parent<'a>(
        inst: &'a crate::compiler::simulator::class_state::ClassInstance,
        rel: &'a str,
    ) -> Option<&'a str> {
        inst.dyn_assoc_ancestor(rel).map(|(parent, _, _)| parent)
    }

    /// True when `name` (`<handle>#<rel>`) is an element ROW of a per-object
    /// dynamic-of-assoc parent (used by `register_coll_name` to route Assoc rows
    /// per-object). `rel` ends in `]` and its parent is `rows_external &&
    /// rows_assoc`.
    pub(super) fn parse_class_extra_assoc_row(&self, name: &str) -> bool {
        if !self.has_extra_class_colls || !name.ends_with(']') {
            return false;
        }
        let Some((handle, rel)) = Self::parse_handle_prefix(name) else {
            return false;
        };
        let Some(inst) = self.heap.get(handle).and_then(Option::as_deref) else {
            return false;
        };
        Self::extra_dyn_assoc_row_parent(inst, rel).is_some()
    }

    /// Resolve `<handle>#<rel>` to a struct/aggregate-nested 1-D QUEUE or
    /// DYNAMIC collection backed by `ExtraCollection::Seq`, returning
    /// `(handle, rel, elem_width, max_size, is_signed, is_queue)`.
    #[inline]
    pub(super) fn parse_class_extra_seq<'a>(
        &self,
        name: &'a str,
    ) -> Option<(usize, &'a str, u32, Option<u32>, bool, bool)> {
        if !self.has_extra_class_colls {
            return None;
        }
        let (handle, rel) = Self::parse_handle_prefix(name)?;
        let inst = self.heap.get(handle)?.as_deref()?;
        let (elem_width, max_size, is_signed, is_queue) = inst.extra_seq_meta(rel)?;
        Some((handle, rel, elem_width, max_size, is_signed, is_queue))
    }

    /// Resolve `<handle>#<rel>.size` for a struct/aggregate-nested 1-D sequence.
    #[inline]
    pub(super) fn parse_class_extra_seq_size<'a>(
        &self,
        name: &'a str,
    ) -> Option<(usize, &'a str)> {
        let base = name.strip_suffix(".size")?;
        let (handle, rel, ..) = self.parse_class_extra_seq(base)?;
        Some((handle, rel))
    }

    #[inline]
    fn inst_extra_seq_elem<'a>(
        inst: &super::class_state::ClassInstance,
        rel_with_idx: &'a str,
    ) -> Option<(&'a str, i64, u32)> {
        let open = rel_with_idx.rfind('[')?;
        let idx_str = &rel_with_idx[open + 1..rel_with_idx.len() - 1];
        if idx_str.is_empty() || !idx_str.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let idx = idx_str.parse::<i64>().ok()?;
        if idx < 0 {
            return None;
        }
        let base_rel = &rel_with_idx[..open];
        let elem_width = inst.extra_seq_elem_meta(base_rel)?;
        Some((base_rel, idx, elem_width))
    }

    /// Parse `<handle>#<rel>[<idx>]` for a struct/aggregate-nested 1-D sequence
    /// whose cells live in the per-object `Seq` (only when `rows_external` is
    /// false — nested-dynamic and unpacked-struct-element sequences keep their
    /// element rows/leaves in the global tables).
    #[inline]
    pub(super) fn parse_class_extra_seq_elem<'a>(
        &self,
        name: &'a str,
    ) -> Option<(usize, &'a str, i64, u32)> {
        if !self.has_extra_class_colls || !name.ends_with(']') {
            return None;
        }
        let (handle, rel_with_idx) = Self::parse_handle_prefix(name)?;
        let inst = self.heap.get(handle)?.as_deref()?;
        let (base_rel, idx, elem_width) = Self::inst_extra_seq_elem(inst, rel_with_idx)?;
        Some((handle, base_rel, idx, elem_width))
    }

    /// Parse a top-level slotted class associative array `<handle>#<member>`
    /// into `(handle, coll_slot, is_string_key)`.
    #[inline]
    pub(super) fn parse_class_assoc_slot(&self, name: &str) -> Option<(usize, u16, bool)> {
        let (handle, slot) = self.parse_class_coll_slot(name)?;
        let def = &self.heap[handle].as_deref()?.layout.as_deref()?.coll_slots[slot as usize];
        match def.kind {
            CollSlotKind::Assoc { is_string_key } => Some((handle, slot, is_string_key)),
            _ => None,
        }
    }

    /// Drop-in replacement for `self.module.associative_arrays.contains_key(name)`
    /// that also recognizes slotted per-object class associative arrays without
    /// registering them in `module.associative_arrays`.
    #[inline]
    pub(super) fn has_assoc_entry(&self, name: &str) -> bool {
        if let Some((handle, rel)) = Self::parse_handle_prefix(name)
            && let Some(inst) = self.heap.get(handle).and_then(Option::as_deref)
        {
            if !rel
                .as_bytes()
                .iter()
                .any(|&b| b == b'[' || b == b'.' || b == b':')
                && let Some(layout) = inst.layout.as_deref()
                && let Some(slot) = layout.coll_slot_of(rel)
            {
                return matches!(
                    layout.coll_slots[slot as usize].kind,
                    CollSlotKind::Assoc { .. }
                );
            }
            if self.has_extra_class_colls {
                if let Some(ec) = inst.extra_coll(rel) {
                    return matches!(ec.kind, Some(StructCollKind::Assoc))
                        || matches!(ec.data, ObjectCollection::Assoc(_));
                }
                if rel.ends_with(']') && inst.extra_assoc_meta(rel).is_some() {
                    return true;
                }
            }
        }
        !self.module.associative_arrays.is_empty()
            && self.module.associative_arrays.contains_key(name)
    }

    /// Drop-in replacement for `self.module.associative_arrays.get(name).copied()`
    /// that also recognizes slotted per-object class associative arrays and
    /// struct/aggregate-nested associative members.
    #[inline]
    pub(super) fn assoc_string_keyed_opt(&self, name: &str) -> Option<bool> {
        if let Some((handle, rel)) = Self::parse_handle_prefix(name)
            && let Some(inst) = self.heap.get(handle).and_then(Option::as_deref)
        {
            if !rel
                .as_bytes()
                .iter()
                .any(|&b| b == b'[' || b == b'.' || b == b':')
                && let Some(layout) = inst.layout.as_deref()
                && let Some(slot) = layout.coll_slot_of(rel)
            {
                return match layout.coll_slots[slot as usize].kind {
                    CollSlotKind::Assoc { is_string_key } => Some(is_string_key),
                    _ => None,
                };
            }
            if self.has_extra_class_colls {
                if let Some(ec) = inst.extra_coll(rel) {
                    return (matches!(ec.kind, Some(StructCollKind::Assoc))
                        || matches!(ec.data, ObjectCollection::Assoc(_)))
                    .then_some(ec.string_key);
                }
                if rel.ends_with(']')
                    && let Some((_, string_key, _, _)) = inst.extra_assoc_meta(rel)
                {
                    return Some(string_key);
                }
            }
        }
        if !self.module.associative_arrays.is_empty() {
            return self.module.associative_arrays.get(name).copied();
        }
        None
    }

    /// Whether any associative array exists in the simulation (module/local or
    /// class-declared). Replaces `!self.module.associative_arrays.is_empty()`
    /// fast-path guards now that slotted class AAs stay off the global map.
    #[inline]
    pub(super) fn has_any_assoc_arrays(&self) -> bool {
        !self.module.associative_arrays.is_empty()
            || !self.class_member_names().assoc_props.is_empty()
            || self.has_extra_class_colls
    }

    /// Whether any `AssocTable` may exist (in `self.assoc_tables` or in a
    /// `ClassInstance::collections` slot).
    #[inline]
    pub(super) fn has_any_assoc_tables(&self) -> bool {
        !self.assoc_tables.is_empty()
            || !self.class_member_names().assoc_props.is_empty()
            || self.has_extra_class_colls
    }

    #[inline]
    pub(super) fn assoc_table(&self, name: &str) -> Option<&AssocTable> {
        if let Some((h, rel)) = Self::parse_handle_prefix(name)
            && let Some(inst) = self.heap.get(h).and_then(Option::as_deref)
        {
            if !rel
                .as_bytes()
                .iter()
                .any(|&b| b == b'[' || b == b'.' || b == b':')
                && let Some(layout) = inst.layout.as_deref()
                && let Some(slot) = layout.coll_slot_of(rel)
            {
                return match layout.coll_slots[slot as usize].kind {
                    CollSlotKind::Assoc { .. } => inst.assoc_coll(slot),
                    _ => None,
                };
            }
            if self.has_extra_class_colls
                && let Some(ec) = inst.extra_coll(rel)
            {
                return match &ec.data {
                    ObjectCollection::Assoc(t) => Some(t),
                    _ => None,
                };
            }
        }
        self.assoc_tables.get(name)
    }

    #[inline]
    pub(super) fn assoc_table_mut(&mut self, name: &str) -> Option<&mut AssocTable> {
        if let Some((h, rel)) = Self::parse_handle_prefix(name)
            && let Some(inst) = self.heap.get_mut(h).and_then(Option::as_deref_mut)
        {
            if !rel
                .as_bytes()
                .iter()
                .any(|&b| b == b'[' || b == b'.' || b == b':')
                && let Some(slot) = inst.layout.as_deref().and_then(|l| l.coll_slot_of(rel))
            {
                let is_assoc = matches!(
                    inst.layout.as_deref()?.coll_slots[slot as usize].kind,
                    CollSlotKind::Assoc { .. }
                );
                return if is_assoc {
                    inst.assoc_coll_mut(slot)
                } else {
                    None
                };
            }
            if self.has_extra_class_colls
                && let Some(ec) = inst.extra_coll_mut(rel)
            {
                return match &mut ec.data {
                    ObjectCollection::Assoc(t) => Some(t),
                    _ => None,
                };
            }
        }
        self.assoc_tables.get_mut(name)
    }

    #[inline]
    pub(super) fn assoc_table_or_default(&mut self, name: &str) -> &mut AssocTable {
        if let Some((h, slot, _)) = self.parse_class_assoc_slot(name) {
            return self.heap[h]
                .as_deref_mut()
                .expect("live handle")
                .assoc_coll_or_default(slot);
        }
        if let Some((h, rel)) = self.parse_class_extra_coll(name) {
            let rel = rel.to_string();
            let ec = self.heap[h]
                .as_deref_mut()
                .expect("live handle")
                .extra_collection_mut_or_insert(&rel);
            if !matches!(ec.data, ObjectCollection::Assoc(_)) {
                ec.data = ObjectCollection::Assoc(Box::default());
            }
            return match &mut ec.data {
                ObjectCollection::Assoc(t) => t,
                _ => unreachable!(),
            };
        }
        self.assoc_tables.entry(name.to_string()).or_default()
    }

    #[inline]
    pub(super) fn assoc_table_insert(&mut self, name: String, table: AssocTable) {
        if let Some((h, slot, _)) = self.parse_class_assoc_slot(&name) {
            if let Some(inst) = self.heap[h].as_deref_mut() {
                inst.set_assoc_coll(slot, table);
            }
            return;
        }
        if let Some((h, rel)) = self.parse_class_extra_coll(&name) {
            if let Some(inst) = self.heap[h].as_deref_mut() {
                let rel = rel.to_string();
                inst.extra_collection_mut_or_insert(&rel).data =
                    ObjectCollection::Assoc(Box::new(table));
            }
            return;
        }
        self.assoc_tables.insert(name, table);
    }

    #[inline]
    pub(super) fn assoc_table_contains(&self, name: &str) -> bool {
        self.assoc_table(name).is_some()
    }

    /// Parse a top-level slotted class queue or dynamic array `<handle>#<member>`
    /// into `(handle, coll_slot, elem_width, max_size, is_signed, is_queue)`.
    #[inline]
    pub(super) fn parse_class_seq_slot(
        &self,
        name: &str,
    ) -> Option<(usize, u16, u32, Option<u32>, bool, bool)> {
        let (handle, slot) = self.parse_class_coll_slot(name)?;
        let def = &self.heap[handle].as_deref()?.layout.as_deref()?.coll_slots[slot as usize];
        match def.kind {
            CollSlotKind::Queue {
                elem_width,
                max_size,
                is_signed,
            } => Some((
                handle,
                slot,
                elem_width,
                max_size.map(|m| m as u32),
                is_signed,
                true,
            )),
            CollSlotKind::DynArray {
                elem_width,
                is_signed,
            } => Some((handle, slot, elem_width, None, is_signed, false)),
            _ => None,
        }
    }

    /// Parse a top-level slotted class 1-D fixed array `<handle>#<member>`
    /// into `(handle, coll_slot, lo, hi, elem_width)`.
    #[inline]
    pub(super) fn parse_class_fixed_slot(
        &self,
        name: &str,
    ) -> Option<(usize, u16, i64, i64, u32)> {
        let (handle, slot) = self.parse_class_coll_slot(name)?;
        let def = &self.heap[handle].as_deref()?.layout.as_deref()?.coll_slots[slot as usize];
        match def.kind {
            CollSlotKind::Fixed1D {
                lo,
                hi,
                elem_width,
                ..
            } => Some((handle, slot, lo, hi, elem_width)),
            _ => None,
        }
    }

    /// Parse `<handle>#<member>.size` for a slotted class queue/dynamic array.
    #[inline]
    pub(super) fn parse_class_seq_size(&self, name: &str) -> Option<(usize, u16)> {
        let base = name.strip_suffix(".size")?;
        let (handle, slot, ..) = self.parse_class_seq_slot(base)?;
        Some((handle, slot))
    }

    /// Return the authoritative sequence length for `name` when `name` is a
    /// slotted class queue/dynamic array or has a `<name>.size` entry in `signals`.
    #[inline]
    pub(super) fn seq_size_opt(&self, name: &str) -> Option<u64> {
        if let Some((h, slot, ..)) = self.parse_class_seq_slot(name) {
            return Some(self.heap[h].as_deref().map_or(0, |i| i.seq_len(slot) as u64));
        }
        if let Some((h, rel, ..)) = self.parse_class_extra_seq(name) {
            return Some(self.heap[h].as_deref().map_or(0, |i| i.extra_seq_len(rel) as u64));
        }
        self.signals
            .get(&Self::name_with_suffix(name, ".size"))
            .and_then(|v| v.to_u64())
    }

    #[inline]
    fn inst_seq_or_fixed_elem(
        inst: &super::class_state::ClassInstance,
        rel: &str,
    ) -> Option<(u16, bool, i64, i64, i64, u32)> {
        let open = rel.find('[')?;
        let member = &rel[..open];
        if member.as_bytes().iter().any(|&b| b == b'.' || b == b':') {
            return None;
        }
        let idx_str = &rel[open + 1..rel.len() - 1];
        if idx_str.is_empty()
            || idx_str
                .as_bytes()
                .iter()
                .any(|&b| b == b'[' || b == b']' || b == b'.')
        {
            return None;
        }
        let idx = idx_str.parse::<i64>().ok()?;
        let layout = inst.layout.as_deref()?;
        let slot = layout.coll_slot_of(member)?;
        let def = &layout.coll_slots[slot as usize];
        match def.kind {
            CollSlotKind::Queue { elem_width, .. } | CollSlotKind::DynArray { elem_width, .. } => {
                if idx >= 0 {
                    Some((slot, false, 0, i64::MAX, idx, elem_width))
                } else {
                    None
                }
            }
            CollSlotKind::Fixed1D {
                lo,
                hi,
                elem_width,
                ..
            } => {
                if idx >= lo && idx <= hi {
                    Some((slot, true, lo, hi, idx, elem_width))
                } else {
                    None
                }
            }
            CollSlotKind::Assoc { .. } => None,
        }
    }

    /// Parse `<handle>#<member>[<idx>]` for a slotted class 1-D sequence or fixed array.
    #[inline]
    pub(super) fn parse_class_seq_or_fixed_elem(
        &self,
        name: &str,
    ) -> Option<(usize, u16, bool, i64, i64, i64, u32)> {
        if !name.ends_with(']') {
            return None;
        }
        let (handle, rel) = Self::parse_handle_prefix(name)?;
        let inst = self.heap.get(handle)?.as_deref()?;
        let (slot, is_fixed, lo, hi, idx, elem_width) = Self::inst_seq_or_fixed_elem(inst, rel)?;
        Some((handle, slot, is_fixed, lo, hi, idx, elem_width))
    }

    /// Drop-in replacement for `self.module.queue_vars.contains(name)`.
    #[inline]
    pub(super) fn has_queue_var(&self, name: &str) -> bool {
        if let Some((handle, rel)) = Self::parse_handle_prefix(name)
            && let Some(inst) = self.heap.get(handle).and_then(Option::as_deref)
        {
            if !rel
                .as_bytes()
                .iter()
                .any(|&b| b == b'[' || b == b'.' || b == b':')
                && let Some(layout) = inst.layout.as_deref()
                && let Some(slot) = layout.coll_slot_of(rel)
            {
                return matches!(
                    layout.coll_slots[slot as usize].kind,
                    CollSlotKind::Queue { .. }
                );
            }
            if self.has_extra_class_colls {
                if let Some(ec) = inst.extra_coll(rel) {
                    return matches!(ec.kind, Some(StructCollKind::Queue));
                }
                if rel.ends_with(']')
                    && inst
                        .extra_seq_meta(rel)
                        .is_some_and(|(_, _, _, is_q)| is_q)
                {
                    return true;
                }
            }
        }
        !self.module.queue_vars.is_empty() && self.module.queue_vars.contains(name)
    }

    /// Drop-in replacement for `self.module.dynamic_arrays.contains(name)`.
    #[inline]
    pub(super) fn has_dynamic_array(&self, name: &str) -> bool {
        if let Some((handle, rel)) = Self::parse_handle_prefix(name)
            && let Some(inst) = self.heap.get(handle).and_then(Option::as_deref)
        {
            if !rel
                .as_bytes()
                .iter()
                .any(|&b| b == b'[' || b == b'.' || b == b':')
                && let Some(layout) = inst.layout.as_deref()
                && let Some(slot) = layout.coll_slot_of(rel)
            {
                return matches!(
                    layout.coll_slots[slot as usize].kind,
                    CollSlotKind::Queue { .. } | CollSlotKind::DynArray { .. }
                );
            }
            if self.has_extra_class_colls {
                if let Some(ec) = inst.extra_coll(rel) {
                    return matches!(
                        ec.kind,
                        Some(StructCollKind::Queue | StructCollKind::Dynamic)
                    );
                }
                if rel.ends_with(']') && inst.extra_seq_meta(rel).is_some() {
                    return true;
                }
            }
        }
        !self.module.dynamic_arrays.is_empty() && self.module.dynamic_arrays.contains(name)
    }

    #[inline]
    fn inst_extra_array_bounds(
        inst: &super::class_state::ClassInstance,
        rel: &str,
    ) -> Option<(i64, i64, u32)> {
        if let Some(ec) = inst.extra_coll(rel) {
            return match ec.kind {
                Some(StructCollKind::Queue | StructCollKind::Dynamic) => {
                    Some((0, 63, ec.elem_width))
                }
                Some(StructCollKind::Fixed) if ec.fixed_dims.len() == 1 => {
                    Some((ec.fixed_dims[0].0, ec.fixed_dims[0].1, ec.elem_width))
                }
                _ => None,
            };
        }
        if rel.ends_with(']')
            && let Some((_, _, p, tail)) = inst.coll_tail_at(rel)
        {
            return match tail {
                super::class_state::ExtraTailLevel::Queue { .. }
                | super::class_state::ExtraTailLevel::Dynamic => Some((0, 63, p.elem_width)),
                _ => None,
            };
        }
        None
    }

    /// Fixed outer dimensions `(dims, elem_width)` for a `StructCollKind::Fixed`
    /// collection routed per-object in `extra`.
    #[inline]
    pub(super) fn extra_fixed_dims_for(&self, name: &str) -> Option<(&[(i64, i64)], u32)> {
        let (handle, rel) = self.parse_class_extra_coll(name)?;
        self.heap[handle].as_deref()?.extra_fixed_dims(rel)
    }

    /// Dimensions and element width `(dims, elem_width)` for a plain N-D fixed
    /// scalar class property (`StructCollKind::FixedScalar`) routed in `extra`.
    #[inline]
    pub(super) fn extra_fixed_scalar_dims_for(&self, name: &str) -> Option<(&[(i64, i64)], u32)> {
        if !self.has_extra_fixed_scalar {
            return None;
        }
        let (handle, rel) = Self::parse_handle_prefix(name)?;
        self.heap.get(handle)?.as_deref()?.extra_fixed_scalar_dims(rel)
    }

    /// Declared dimension ranges `(lo, hi)` preserving descending declaration
    /// order for a plain N-D fixed scalar class property.
    #[inline]
    pub(super) fn extra_fixed_scalar_decl_dims_for(&self, name: &str) -> Option<&[(i64, i64)]> {
        if !self.has_extra_fixed_scalar {
            return None;
        }
        let (handle, rel) = Self::parse_handle_prefix(name)?;
        self.heap.get(handle)?.as_deref()?.extra_fixed_scalar_decl_dims(rel)
    }

    /// Drop-in replacement for `self.module.unpacked_decl_dims.get(name).map(Vec::as_slice)`.
    #[inline]
    pub(super) fn unpacked_decl_dims_opt(&self, name: &str) -> Option<&[(i64, i64)]> {
        if !self.module.unpacked_decl_dims.is_empty()
            && let Some(d) = self.module.unpacked_decl_dims.get(name)
        {
            return Some(d.as_slice());
        }
        self.extra_fixed_scalar_decl_dims_for(name)
    }

    /// Drop-in replacement for `self.module.descending_arrays.contains(name)`.
    #[inline]
    pub(super) fn is_descending_array(&self, name: &str) -> bool {
        (!self.module.descending_arrays.is_empty()
            && self.module.descending_arrays.contains(name))
            || self
                .extra_fixed_scalar_decl_dims_for(name)
                .and_then(|d| d.first())
                .is_some_and(|&(l, r)| l > r)
    }

    /// Drop-in replacement for `self.module.arrays_2d.get(name).copied()` covering
    /// both module/local arrays and per-object plain 2-D fixed scalar properties.
    #[inline]
    pub(super) fn array_2d_opt(&self, name: &str) -> Option<((i64, i64), (i64, i64), u32)> {
        if !self.module.arrays_2d.is_empty()
            && let Some(v) = self.module.arrays_2d.get(name).copied()
        {
            return Some(v);
        }
        let (dims, w) = self.extra_fixed_scalar_dims_for(name)?;
        if dims.len() == 2 {
            Some((dims[0], dims[1], w))
        } else {
            None
        }
    }

    /// Drop-in replacement for `self.module.arrays_nd.get(name)` covering both
    /// module/local arrays and per-object plain N-D (>2) fixed scalar properties.
    #[inline]
    pub(super) fn array_nd_opt(&self, name: &str) -> Option<(&[(i64, i64)], u32)> {
        if !self.module.arrays_nd.is_empty()
            && let Some((dims, w)) = self.module.arrays_nd.get(name)
        {
            return Some((dims.as_slice(), *w));
        }
        let (dims, w) = self.extra_fixed_scalar_dims_for(name)?;
        if dims.len() > 2 {
            Some((dims, w))
        } else {
            None
        }
    }

    /// Combined `(dims, elem_width)` lookup across `arrays_2d`, `arrays_nd`, and
    /// per-object `StructCollKind::FixedScalar` properties.
    #[inline]
    pub(super) fn array_any_nd_opt(&self, name: &str) -> Option<(Vec<(i64, i64)>, u32)> {
        if !self.module.arrays_2d.is_empty()
            && let Some((d0, d1, w)) = self.module.arrays_2d.get(name).copied()
        {
            return Some((vec![d0, d1], w));
        }
        if !self.module.arrays_nd.is_empty()
            && let Some((dims, w)) = self.module.arrays_nd.get(name)
        {
            return Some((dims.clone(), *w));
        }
        let (dims, w) = self.extra_fixed_scalar_dims_for(name)?;
        Some((dims.to_vec(), w))
    }

    #[inline]
    pub(super) fn has_array_2d(&self, name: &str) -> bool {
        self.array_2d_opt(name).is_some()
    }

    #[inline]
    pub(super) fn has_array_nd(&self, name: &str) -> bool {
        self.array_nd_opt(name).is_some()
    }

    #[inline]
    pub(super) fn has_array_2d_or_nd(&self, name: &str) -> bool {
        (!self.module.arrays_2d.is_empty() && self.module.arrays_2d.contains_key(name))
            || (!self.module.arrays_nd.is_empty() && self.module.arrays_nd.contains_key(name))
            || self
                .extra_fixed_scalar_dims_for(name)
                .is_some_and(|(dims, _)| dims.len() >= 2)
    }

    #[inline]
    pub(super) fn has_any_arrays_2d(&self) -> bool {
        !self.module.arrays_2d.is_empty() || self.has_extra_fixed_scalar
    }

    #[inline]
    pub(super) fn has_any_arrays_2d_or_nd(&self) -> bool {
        !self.module.arrays_2d.is_empty()
            || !self.module.arrays_nd.is_empty()
            || self.has_extra_fixed_scalar
    }

    #[inline]
    fn inst_extra_fixed_scalar_elem<'a>(
        inst: &super::class_state::ClassInstance,
        rest: &'a str,
    ) -> Option<(&'a str, Vec<i64>, u32)> {
        let open = rest.find('[')?;
        let rel = &rest[..open];
        let ec = inst.extra_fixed_scalar(rel)?;
        let mut s = &rest[open..];
        let mut indices = Vec::with_capacity(ec.fixed_dims.len());
        while let Some(inner) = s.strip_prefix('[') {
            let close = inner.find(']')?;
            let idx = inner[..close].parse::<i64>().ok()?;
            indices.push(idx);
            s = &inner[close + 1..];
        }
        if !s.is_empty() || indices.len() != ec.fixed_dims.len() {
            return None;
        }
        Some((rel, indices, ec.elem_width))
    }

    /// Parse `<handle>#<rel>[i0][i1]...` into `(handle, rel, indices, elem_width)`
    /// for a per-object `StructCollKind::FixedScalar` property. Returns `None` if
    /// the path does not name a `FixedScalar` property or does not carry the full
    /// dimensionality of integer bracket indices (out-of-bounds integer indices
    /// still parse here and are rejected by `fixed_scalar_flat_idx`).
    pub(super) fn parse_class_extra_fixed_scalar_elem<'a>(
        &self,
        name: &'a str,
    ) -> Option<(usize, &'a str, Vec<i64>, u32)> {
        if !self.has_extra_fixed_scalar || !name.ends_with(']') {
            return None;
        }
        let (handle, rest) = Self::parse_handle_prefix(name)?;
        let inst = self.heap.get(handle)?.as_deref()?;
        let (rel, indices, elem_width) = Self::inst_extra_fixed_scalar_elem(inst, rest)?;
        Some((handle, rel, indices, elem_width))
    }

    /// Parse `<handle>#<rel>` or `<handle>#<rel>[i0]...` (with fewer than
    /// `fixed_dims.len()` indices) for prefix enumeration on `FixedScalar`.
    pub(super) fn parse_class_extra_fixed_scalar_prefix<'a>(
        &self,
        base: &'a str,
    ) -> Option<(usize, &'a str, Vec<i64>)> {
        if !self.has_extra_fixed_scalar {
            return None;
        }
        let (handle, rest) = Self::parse_handle_prefix(base)?;
        let (rel, idx_part) = match rest.find('[') {
            Some(open) => (&rest[..open], &rest[open..]),
            None => (rest, ""),
        };
        let ec = self.heap.get(handle)?.as_deref()?.extra_fixed_scalar(rel)?;
        let mut s = idx_part;
        let mut prefix_indices = Vec::new();
        while !s.is_empty() {
            let inner = s.strip_prefix('[')?;
            let close = inner.find(']')?;
            let idx = inner[..close].parse::<i64>().ok()?;
            let dim_idx = prefix_indices.len();
            let &(lo, hi) = ec.fixed_dims.get(dim_idx)?;
            if idx < lo || idx > hi {
                return None;
            }
            prefix_indices.push(idx);
            s = &inner[close + 1..];
        }
        if prefix_indices.len() >= ec.fixed_dims.len() {
            return None;
        }
        Some((handle, rel, prefix_indices))
    }

    fn extra_fixed_scalar_keys_with_prefix(
        &self,
        base: &str,
        ec: &super::class_state::ExtraCollection,
        prefix_indices: &[i64],
    ) -> Vec<String> {
        let total = ec.fixed_scalar_total_len();
        if total == 0 {
            return Vec::new();
        }
        let rem_dims = &ec.fixed_dims[prefix_indices.len()..];
        if total <= 65536 {
            let mut out = Vec::new();
            let mut idx: Vec<i64> = rem_dims.iter().map(|&(lo, _)| lo).collect();
            if idx.iter().zip(rem_dims).any(|(&v, &(_, hi))| v > hi) {
                return out;
            }
            'outer: loop {
                let mut key = base.to_string();
                for v in &idx {
                    key = format!("{key}[{v}]");
                }
                out.push(key);
                let mut k = rem_dims.len();
                loop {
                    if k == 0 {
                        break 'outer;
                    }
                    k -= 1;
                    idx[k] += 1;
                    if idx[k] <= rem_dims[k].1 {
                        break;
                    }
                    idx[k] = rem_dims[k].0;
                }
            }
            return out;
        }
        let mut out = Vec::new();
        if let super::class_state::ObjectCollection::SparseFixed(map) = &ec.data {
            for &flat in map.keys() {
                let coords = ec.fixed_scalar_coords(flat);
                if coords.starts_with(prefix_indices) {
                    let mut key = base.to_string();
                    for v in &coords[prefix_indices.len()..] {
                        key = format!("{key}[{v}]");
                    }
                    out.push(key);
                }
            }
        }
        out
    }

    /// Element width when `name` refers to a valid (in-bounds) cell of a
    /// per-object `StructCollKind::FixedScalar` property.
    #[inline]
    pub(super) fn extra_fixed_scalar_elem_width(&self, name: &str) -> Option<u32> {
        let (handle, rel, indices, elem_width) = self.parse_class_extra_fixed_scalar_elem(name)?;
        let ec = self.heap.get(handle)?.as_deref()?.extra_fixed_scalar(rel)?;
        ec.fixed_scalar_flat_idx(&indices).map(|_| elem_width)
    }

    /// True when `name` is an intermediate fixed-size dimension row under a
    /// `tail_levels`-bearing `extra` parent (e.g. `{h}#da2d[0]`).
    #[inline]
    pub(super) fn extra_coll_is_fixed_dim(&self, name: &str) -> bool {
        let Some((handle, rel)) = self.parse_class_extra_coll(name) else {
            return false;
        };
        self.heap[handle]
            .as_deref()
            .is_some_and(|inst| inst.extra_tail_is_fixed(rel))
    }

    /// Drop-in replacement for `self.module.arrays.contains_key(name)`.
    #[inline]
    pub(super) fn has_array_entry(&self, name: &str) -> bool {
        self.array_bounds_opt(name).is_some()
    }

    /// Drop-in replacement for `self.module.arrays.get(name).copied()`.
    #[inline]
    pub(super) fn array_bounds_opt(&self, name: &str) -> Option<(i64, i64, u32)> {
        if let Some((handle, rel)) = Self::parse_handle_prefix(name)
            && let Some(inst) = self.heap.get(handle).and_then(Option::as_deref)
        {
            if !rel
                .as_bytes()
                .iter()
                .any(|&b| b == b'[' || b == b'.' || b == b':')
                && let Some(layout) = inst.layout.as_deref()
                && let Some(slot) = layout.coll_slot_of(rel)
            {
                return match layout.coll_slots[slot as usize].kind {
                    CollSlotKind::Queue { elem_width, .. }
                    | CollSlotKind::DynArray { elem_width, .. } => Some((0, 63, elem_width)),
                    CollSlotKind::Fixed1D {
                        lo,
                        hi,
                        elem_width,
                        ..
                    } => Some((lo, hi, elem_width)),
                    CollSlotKind::Assoc { .. } => None,
                };
            }
            if self.has_extra_class_colls
                && let Some(b) = Self::inst_extra_array_bounds(inst, rel)
            {
                return Some(b);
            }
            if self.has_extra_class_colls && inst.extra_coll(rel).is_some() {
                return None;
            }
        }
        if !self.module.arrays.is_empty() {
            return self.module.arrays.get(name).copied();
        }
        None
    }

    /// Width of a slotted class 1-D fixed-array element (`<handle>#<member>[i]`).
    #[inline]
    pub(super) fn slotted_elem_width(&self, name: &str) -> Option<u32> {
        let (_, _, is_fixed, _, _, _, elem_width) = self.parse_class_seq_or_fixed_elem(name)?;
        is_fixed.then_some(elem_width)
    }

    /// Drop-in replacement for `self.widths.get(name).copied()` that also
    /// serves slotted class 1-D fixed-array and per-object N-D fixed-scalar
    /// element widths.
    #[inline]
    pub(super) fn width_get(&self, name: &str) -> Option<u32> {
        self.widths
            .get(name)
            .copied()
            .or_else(|| self.slotted_elem_width(name))
            .or_else(|| self.extra_fixed_scalar_elem_width(name))
    }

    /// Drop-in replacement for `self.widths.contains_key(name)`.
    #[inline]
    pub(super) fn width_contains_key(&self, name: &str) -> bool {
        if self.widths.contains_key(name) || self.slotted_elem_width(name).is_some() {
            return true;
        }
        if let Some((handle, rel, indices, _)) = self.parse_class_extra_fixed_scalar_elem(name)
            && let Some(ec) = self.heap.get(handle).and_then(|o| o.as_deref()).and_then(|i| i.extra_fixed_scalar(rel))
        {
            return ec.fixed_scalar_contains(&indices);
        }
        false
    }

    /// Read from `self.signals`, transparently serving elements of slotted
    /// per-object sequences and 1-D fixed arrays from `ClassInstance::collections`.
    #[inline]
    pub(super) fn sig_get(&self, name: &str) -> Option<&Value> {
        let Some((handle, rel)) = Self::parse_handle_prefix(name) else {
            return self.signals.get(name);
        };
        if rel.ends_with(']')
            && let Some(inst) = self.heap.get(handle).and_then(Option::as_deref)
        {
            if let Some((slot, is_fixed, lo, _, idx, _)) = Self::inst_seq_or_fixed_elem(inst, rel)
            {
                if is_fixed {
                    if let Some((_, elems)) = inst.fixed_coll(slot) {
                        return elems.get((idx - lo) as usize);
                    }
                    return match &inst.layout.as_deref()?.coll_slots[slot as usize].kind {
                        CollSlotKind::Fixed1D { fill, .. } => Some(fill),
                        _ => None,
                    };
                }
                return inst.seq_coll(slot)?.get(idx as usize);
            }
            if self.has_extra_class_colls
                && let Some((base_rel, idx, _)) = Self::inst_extra_seq_elem(inst, rel)
            {
                return inst.extra_seq_coll(base_rel)?.get(idx as usize);
            }
            if self.has_extra_fixed_scalar
                && let Some((base_rel, indices, _)) = Self::inst_extra_fixed_scalar_elem(inst, rel)
            {
                return inst
                    .extra_fixed_scalar(base_rel)?
                    .fixed_scalar_get(&indices);
            }
        }
        self.signals.get(name)
    }

    #[inline]
    pub(super) fn sig_get_mut(&mut self, name: &str) -> Option<&mut Value> {
        let Some((handle, rel)) = Self::parse_handle_prefix(name) else {
            return self.signals.get_mut(name);
        };
        if rel.ends_with(']')
            && let Some(inst) = self.heap.get_mut(handle).and_then(Option::as_deref_mut)
        {
            if let Some((slot, is_fixed, lo, hi, idx, _)) =
                Self::inst_seq_or_fixed_elem(inst, rel)
            {
                if is_fixed {
                    let len = (hi - lo + 1) as usize;
                    let fresh = inst.fixed_coll(slot).is_none();
                    let fill = match &inst.layout.as_deref()?.coll_slots[slot as usize].kind {
                        CollSlotKind::Fixed1D { fill, .. } => fill.clone(),
                        _ => return None,
                    };
                    let elems = inst.fixed_coll_or_init(slot, lo, len, &fill);
                    if fresh {
                        self.class_gc_coll_elems = self.class_gc_coll_elems.saturating_add(len);
                    }
                    return elems.get_mut((idx - lo) as usize);
                }
                return inst.seq_coll_mut(slot)?.get_mut(idx as usize);
            }
            if self.has_extra_class_colls
                && let Some((base_rel, idx, _)) = Self::inst_extra_seq_elem(inst, rel)
            {
                return inst.extra_seq_coll_mut(base_rel)?.get_mut(idx as usize);
            }
            if self.has_extra_fixed_scalar
                && let Some((base_rel, indices, _)) = Self::inst_extra_fixed_scalar_elem(inst, rel)
            {
                return inst
                    .extra_fixed_scalar_mut(base_rel)?
                    .fixed_scalar_get_mut(&indices);
            }
        }
        self.signals.get_mut(name)
    }

    #[inline]
    pub(super) fn sig_insert(&mut self, name: String, val: Value) -> Option<Value> {
        if Self::parse_handle_prefix(&name).is_none() {
            return self.signals.insert(name, val);
        }
        if let Some(base) = name.strip_suffix(".size")
            && self.parse_class_seq_slot(base).is_some()
        {
            let base = base.to_string();
            let sz = val.to_u64().unwrap_or(0);
            self.set_queue_size(&base, sz);
            return None;
        }
        if let Some(base) = name.strip_suffix(".size")
            && self.parse_class_extra_seq(base).is_some()
        {
            let base = base.to_string();
            let sz = val.to_u64().unwrap_or(0);
            self.set_queue_size(&base, sz);
            return None;
        }
        if let Some((handle, slot, is_fixed, lo, hi, idx, elem_width)) =
            self.parse_class_seq_or_fixed_elem(&name)
        {
            if let Some((_, rest)) = name.split_once('#') {
                let member = rest.split('[').next().unwrap_or(rest);
                note_store_write(name_bit(member));
            }
            let inst = self.heap[handle].as_deref_mut()?;
            if is_fixed {
                let len = (hi - lo + 1) as usize;
                let fresh = inst.fixed_coll(slot).is_none();
                let fill = match &inst.layout.as_deref()?.coll_slots[slot as usize].kind {
                    CollSlotKind::Fixed1D { fill, .. } => fill.clone(),
                    _ => return None,
                };
                let elems = inst.fixed_coll_or_init(slot, lo, len, &fill);
                let i = (idx - lo) as usize;
                let prev = std::mem::replace(&mut elems[i], val);
                if fresh {
                    self.class_gc_coll_elems = self.class_gc_coll_elems.saturating_add(len);
                }
                return Some(prev);
            }
            let seq = inst.seq_coll_or_default(slot);
            let i = idx as usize;
            if i < seq.len() {
                return Some(std::mem::replace(&mut seq[i], val));
            }
            if i > seq.len() {
                seq.resize(i, Value::zero(elem_width.max(1)));
            }
            seq.push_back(val);
            return None;
        }
        if let Some((handle, rel, idx, elem_width)) = self.parse_class_extra_seq_elem(&name) {
            if let Some(inst) = self.heap[handle].as_deref_mut() {
                let seq = inst.extra_seq_coll_or_default(rel);
                let i = idx as usize;
                if i < seq.len() {
                    return Some(std::mem::replace(&mut seq[i], val));
                }
                if i > seq.len() {
                    seq.resize(i, Value::zero(elem_width.max(1)));
                }
                seq.push_back(val);
                return None;
            }
        }
        if let Some((handle, rel, indices, elem_width)) =
            self.parse_class_extra_fixed_scalar_elem(&name)
        {
            note_store_write(name_bit(rel));
            let is_string = self
                .heap
                .get(handle)
                .and_then(|o| o.as_deref())
                .and_then(|i| i.extra_fixed_scalar(rel))
                .and_then(|ec| ec.elem_dt.as_ref())
                .is_some_and(|dt| {
                    matches!(
                        self.resolve_dt_ref(dt),
                        crate::ast::types::DataType::Simple {
                            kind: crate::ast::types::SimpleType::String,
                            ..
                        }
                    )
                });
            let inst = self.heap.get_mut(handle)?.as_deref_mut()?;
            let ec = inst.extra_fixed_scalar_mut(rel)?;
            let prev = ec.fixed_scalar_get(&indices).cloned();
            let is_real = ec.fixed_fill.as_ref().is_some_and(|f| f.is_real);
            let two_state = !is_string
                && !is_real
                && ec.fixed_fill.as_ref().is_some_and(|f| !f.has_xz());
            let is_signed = ec.is_signed;
            let fitted = if is_string || is_real {
                val
            } else {
                let mut v = if elem_width > 0 {
                    val.resize_for_assign(elem_width)
                } else {
                    val
                };
                if two_state {
                    v = v.to_two_state();
                }
                v.is_signed = is_signed;
                v
            };
            ec.fixed_scalar_set(&indices, fitted);
            return prev;
        }
        self.signals.insert(name, val)
    }

    #[inline]
    pub(super) fn sig_remove(&mut self, name: &str) -> Option<Value> {
        if Self::parse_handle_prefix(name).is_none() {
            return self.signals.remove(name);
        }
        if let Some((handle, slot)) = self.parse_class_seq_size(name) {
            if let Some(seq) = self.heap[handle]
                .as_deref_mut()
                .and_then(|i| i.seq_coll_mut(slot))
            {
                seq.clear();
            }
            return None;
        }
        if let Some((handle, rel)) = self.parse_class_extra_seq_size(name) {
            if let Some(seq) = self.heap[handle]
                .as_deref_mut()
                .and_then(|i| i.extra_seq_coll_mut(rel))
            {
                seq.clear();
            }
            return None;
        }
        if let Some((handle, slot, is_fixed, _, _, idx, elem_width)) =
            self.parse_class_seq_or_fixed_elem(name)
        {
            if is_fixed {
                return None;
            }
            let seq = self.heap[handle].as_deref_mut()?.seq_coll_mut(slot)?;
            let i = idx as usize;
            if i + 1 == seq.len() {
                return seq.pop_back();
            }
            if i < seq.len() {
                return Some(std::mem::replace(&mut seq[i], Value::zero(elem_width.max(1))));
            }
            return None;
        }
        if let Some((handle, rel, idx, elem_width)) = self.parse_class_extra_seq_elem(name) {
            if let Some(seq) = self.heap[handle]
                .as_deref_mut()
                .and_then(|i| i.extra_seq_coll_mut(rel))
            {
                let i = idx as usize;
                if i + 1 == seq.len() {
                    return seq.pop_back();
                }
                if i < seq.len() {
                    return Some(std::mem::replace(&mut seq[i], Value::zero(elem_width.max(1))));
                }
                return None;
            }
            return None;
        }
        if let Some((handle, rel, indices, _)) = self.parse_class_extra_fixed_scalar_elem(name) {
            return self
                .heap
                .get_mut(handle)?
                .as_deref_mut()?
                .extra_fixed_scalar_mut(rel)?
                .fixed_scalar_remove(&indices);
        }
        self.signals.remove(name)
    }

    #[inline]
    pub(super) fn sig_contains_key(&self, name: &str) -> bool {
        let Some((handle, rel)) = Self::parse_handle_prefix(name) else {
            return self.signals.contains_key(name);
        };
        if let Some(inst) = self.heap.get(handle).and_then(Option::as_deref) {
            if let Some(base_rel) = rel.strip_suffix(".size") {
                if !base_rel
                    .as_bytes()
                    .iter()
                    .any(|&b| b == b'[' || b == b'.' || b == b':')
                    && let Some(layout) = inst.layout.as_deref()
                    && let Some(slot) = layout.coll_slot_of(base_rel)
                    && matches!(
                        layout.coll_slots[slot as usize].kind,
                        CollSlotKind::Queue { .. } | CollSlotKind::DynArray { .. }
                    )
                {
                    return true;
                }
                if self.has_extra_class_colls && inst.extra_seq_meta(base_rel).is_some() {
                    return true;
                }
            } else if rel.ends_with(']') {
                if let Some((slot, is_fixed, _, _, idx, _)) =
                    Self::inst_seq_or_fixed_elem(inst, rel)
                {
                    if is_fixed {
                        return true;
                    }
                    return (idx as usize) < inst.seq_len(slot);
                }
                if self.has_extra_class_colls
                    && let Some((base_rel, idx, _)) = Self::inst_extra_seq_elem(inst, rel)
                {
                    return (idx as usize) < inst.extra_seq_len(base_rel);
                }
                if self.has_extra_fixed_scalar
                    && let Some((base_rel, indices, _)) =
                        Self::inst_extra_fixed_scalar_elem(inst, rel)
                    && let Some(ec) = inst.extra_fixed_scalar(base_rel)
                {
                    return ec.fixed_scalar_contains(&indices);
                }
            }
        }
        self.signals.contains_key(name)
    }

    #[inline]
    pub(super) fn sig_keys_with_elem_prefix(&self, prefix: &str) -> Vec<String> {
        if let Some(base) = prefix.strip_suffix('[') {
            if let Some((handle, slot, ..)) = self.parse_class_seq_slot(base) {
                let n = self.heap[handle].as_deref().map_or(0, |i| i.seq_len(slot));
                return (0..n).map(|i| format!("{base}[{i}]")).collect();
            }
            if let Some((_, _, lo, hi, _)) = self.parse_class_fixed_slot(base) {
                return (lo..=hi).map(|i| format!("{base}[{i}]")).collect();
            }
            if let Some((handle, rel, ..)) = self.parse_class_extra_seq(base)
                && !self.extra_seq_rows_external(handle, rel)
            {
                let n = self.heap[handle].as_deref().map_or(0, |i| i.extra_seq_len(rel));
                return (0..n).map(|i| format!("{base}[{i}]")).collect();
            }
            if let Some((handle, rel, prefix_indices)) =
                self.parse_class_extra_fixed_scalar_prefix(base)
                && let Some(ec) = self.heap[handle]
                    .as_deref()
                    .and_then(|i| i.extra_fixed_scalar(rel))
            {
                return self.extra_fixed_scalar_keys_with_prefix(base, ec, &prefix_indices);
            }
        }
        self.signals.keys_with_elem_prefix(prefix)
    }

    #[inline]
    pub(super) fn sig_any_key_with_prefix(&self, prefix: &str) -> bool {
        if let Some(base) = prefix.strip_suffix('[') {
            if let Some((handle, slot, ..)) = self.parse_class_seq_slot(base) {
                return self.heap[handle]
                    .as_deref()
                    .is_some_and(|i| i.seq_len(slot) > 0);
            }
            if let Some((_, _, lo, hi, _)) = self.parse_class_fixed_slot(base) {
                return lo <= hi;
            }
            if let Some((handle, rel, ..)) = self.parse_class_extra_seq(base)
                && !self.extra_seq_rows_external(handle, rel)
            {
                return self.heap[handle]
                    .as_deref()
                    .is_some_and(|i| i.extra_seq_len(rel) > 0);
            }
            if let Some((handle, rel, prefix_indices)) =
                self.parse_class_extra_fixed_scalar_prefix(base)
                && let Some(ec) = self.heap[handle]
                    .as_deref()
                    .and_then(|i| i.extra_fixed_scalar(rel))
            {
                let total = ec.fixed_scalar_total_len();
                if total == 0 {
                    return false;
                }
                if total <= 65536 {
                    return true;
                }
                return matches!(
                    &ec.data,
                    super::class_state::ObjectCollection::SparseFixed(map)
                        if map.keys().any(|&flat| ec.fixed_scalar_coords(flat).starts_with(&prefix_indices))
                );
            }
        }
        self.signals.any_key_with_prefix(prefix)
    }

    #[inline]
    pub(super) fn sig_truncate_sequence(&mut self, base: &str, new_len: u64) {
        if let Some((handle, slot, ..)) = self.parse_class_seq_slot(base) {
            if let Some(seq) = self.heap[handle]
                .as_deref_mut()
                .and_then(|i| i.seq_coll_mut(slot))
            {
                seq.truncate(new_len as usize);
            }
            return;
        }
        if let Some((handle, rel, ..)) = self.parse_class_extra_seq(base)
            && !self.extra_seq_rows_external(handle, rel)
        {
            if let Some(seq) = self.heap[handle]
                .as_deref_mut()
                .and_then(|i| i.extra_seq_coll_mut(rel))
            {
                seq.truncate(new_len as usize);
            }
            return;
        }
        self.signals.truncate_sequence(base, new_len);
    }

    #[inline]
    pub(super) fn sig_elem_keys(&self, base: &str) -> Vec<String> {
        if let Some((handle, slot, ..)) = self.parse_class_seq_slot(base) {
            let n = self.heap[handle].as_deref().map_or(0, |i| i.seq_len(slot));
            return (0..n).map(|i| format!("{base}[{i}]")).collect();
        }
        if let Some((_, _, lo, hi, _)) = self.parse_class_fixed_slot(base) {
            return (lo..=hi).map(|i| format!("{base}[{i}]")).collect();
        }
        if let Some((handle, rel, ..)) = self.parse_class_extra_seq(base)
            && !self.extra_seq_rows_external(handle, rel)
        {
            let n = self.heap[handle].as_deref().map_or(0, |i| i.extra_seq_len(rel));
            return (0..n).map(|i| format!("{base}[{i}]")).collect();
        }
        if let Some((handle, rel, prefix_indices)) =
            self.parse_class_extra_fixed_scalar_prefix(base)
            && let Some(ec) = self.heap[handle]
                .as_deref()
                .and_then(|i| i.extra_fixed_scalar(rel))
        {
            return self.extra_fixed_scalar_keys_with_prefix(base, ec, &prefix_indices);
        }
        self.signals.elem_keys(base)
    }

    /// True when the 1-D struct/aggregate-nested sequence `rel` keeps its
    /// element cells outside its own `Seq` (multi-dim / unpacked-struct-element).
    pub(super) fn extra_seq_rows_external(&self, handle: usize, rel: &str) -> bool {
        let Some(inst) = self.heap[handle].as_deref() else {
            return false;
        };
        if let Some(ec) = inst.extra_coll(rel) {
            return ec.rows_external;
        }
        inst.coll_tail_at(rel).is_some_and(|(_, level, p, tail)| {
            level + 1 < p.tail_levels.len()
                && matches!(tail, ExtraTailLevel::Queue { .. } | ExtraTailLevel::Dynamic)
        })
    }

    /// Read a scalar element from `name`'s associative table.
    pub(super) fn assoc_get_scalar(&self, name: &str, key: &AssocKey) -> Option<Value> {
        let entry = self.assoc_table(name)?.entries.get(key)?;
        match entry {
            AssocEntry::Scalar(v) => Some(v.clone()),
            AssocEntry::Compound(elem) => self.get_signal_value_by_name(elem),
        }
    }

    /// Compatibility lookup by canonical key string (`key.to_canon_string()`).
    pub(super) fn assoc_get_by_canon(&self, name: &str, canon: &str) -> Option<Value> {
        if let Some(table) = self.assoc_table(name) {
            if let Some(key) = self.assoc_key_from_canon(name, canon)
                && let Some(entry) = table.entries.get(&key)
            {
                return match entry {
                    AssocEntry::Scalar(v) => Some(v.clone()),
                    AssocEntry::Compound(elem) => self.get_signal_value_by_name(elem),
                };
            }
            if let Some(val) = table
                .entries
                .iter()
                .find(|(k, _)| k.to_canon_string() == canon)
                .and_then(|(_, e)| match e {
                    AssocEntry::Scalar(v) => Some(v.clone()),
                    AssocEntry::Compound(elem) => self.get_signal_value_by_name(elem),
                })
            {
                return Some(val);
            }
        }
        let elem = Self::name_with_key(name, canon);
        self.get_signal_value_by_name(&elem)
    }

    /// Parse a canonical key string back into an `AssocKey` for AA `name`.
    pub(super) fn assoc_key_from_canon(&self, name: &str, canon: &str) -> Option<AssocKey> {
        if self.is_string_keyed_array(name) {
            return Some(AssocKey::Str(decode_name_key(canon).into_owned()));
        }
        if self.is_wildcard_assoc_array(name) {
            if let Ok(u) = canon.parse::<u64>() {
                return Some(AssocKey::UInt64(u));
            }
            if canon.chars().all(|c| c.is_ascii_hexdigit()) {
                let w = (canon.len() as u32 * 4).max(65);
                let v = Value::from_str_radix(canon, 16, w);
                return Some(AssocKey::from_unsigned_words(AssocKey::extract_words(&v, w)));
            }
            return None;
        }
        if let Some((kw, is_signed)) = self.assoc_index_width_for(name) {
            if kw > 64 {
                if is_signed {
                    let hex = canon.strip_prefix('s').unwrap_or(canon);
                    let v = Value::from_str_radix(hex, 16, kw);
                    return Some(AssocKey::from_signed_words(kw, AssocKey::extract_words(&v, kw)));
                }
                let v = Value::from_str_radix(canon, 16, kw);
                return Some(AssocKey::from_unsigned_words(AssocKey::extract_words(&v, kw)));
            }
            if is_signed {
                return canon.parse::<i64>().ok().map(AssocKey::Int64);
            }
            return canon.parse::<u64>().ok().map(AssocKey::UInt64);
        }
        if let Ok(i) = canon.parse::<i64>() {
            return Some(AssocKey::Int64(i));
        }
        if let Ok(u) = canon.parse::<u64>() {
            return Some(AssocKey::UInt64(u));
        }
        Some(AssocKey::Str(decode_name_key(canon).into_owned()))
    }

    /// Insert or update an element in `name`'s associative table addressed by canonical key string.
    pub(super) fn assoc_set_by_canon(&mut self, name: &str, canon: &str, val: Value) -> bool {
        let existing_key = self
            .assoc_table(name)
            .and_then(|t| t.entries.keys().find(|k| k.to_canon_string() == canon).cloned());
        let Some(key) = existing_key.or_else(|| self.assoc_key_from_canon(name, canon)) else {
            return false;
        };
        let fitted = self.fit_assoc_elem_val(name, val);
        self.assoc_set_scalar(name, key, fitted)
    }

    fn mark_parent_assoc_compound(&mut self, child_name: &str) {
        let mut cur = child_name.to_string();
        for _ in 0..16 {
            let Some((parent, rest)) = cur.rsplit_once('[') else {
                break;
            };
            if !rest.ends_with(']') || parent.is_empty() {
                break;
            }
            let canon = &rest[..rest.len() - 1];
            if !self.is_associative_array(parent) && !self.assoc_table_contains(parent) {
                break;
            }
            let Some(pkey) = self.assoc_key_from_canon(parent, canon) else {
                break;
            };
            let parent_was_empty = self
                .assoc_table(parent)
                .is_none_or(|t| t.entries.is_empty());
            let table = self.assoc_table_or_default(parent);
            table
                .entries
                .entry(pkey)
                .or_insert_with(|| AssocEntry::Compound(cur.clone()));
            if !parent_was_empty {
                break;
            }
            cur = parent.to_string();
        }
    }

    /// Insert or update a scalar AA element in `name`'s associative table. Returns whether changed.
    pub(super) fn assoc_set_scalar(&mut self, name: &str, key: AssocKey, val: Value) -> bool {
        let was_empty = self
            .assoc_table(name)
            .is_none_or(|t| t.entries.is_empty());
        let table = self.assoc_table_or_default(name);
        let changed = table.entries.get(&key) != Some(&AssocEntry::Scalar(val.clone()));
        table.entries.insert(key, AssocEntry::Scalar(val));
        if was_empty && (self.assoc_elem_colls.contains(name) || name.contains("].")) {
            self.mark_struct_coll_owner_present(name);
        }
        if was_empty && name.ends_with(']') {
            self.mark_parent_assoc_compound(name);
        }
        changed
    }

    /// Record a compound AA element (`struct` / nested collection) whose children live under `prefix`.
    pub(super) fn assoc_mark_compound(&mut self, name: &str, key: AssocKey, prefix: String) {
        let was_empty = self
            .assoc_table(name)
            .is_none_or(|t| t.entries.is_empty());
        let table = self.assoc_table_or_default(name);
        table
            .entries
            .entry(key)
            .or_insert(AssocEntry::Compound(prefix));
        if was_empty && name.ends_with(']') {
            self.mark_parent_assoc_compound(name);
        }
    }

    fn assoc_delete_compound_prefix(&mut self, prefix: &str) {
        let dot = Self::name_with_suffix(prefix, ".");
        let brk = Self::name_with_suffix(prefix, "[");
        if !self.queue_elem_ids.is_empty() {
            let affected: Vec<String> = self
                .queue_elem_ids
                .keys()
                .filter(|k| *k == prefix || k.starts_with(&brk) || k.starts_with(&dot))
                .cloned()
                .collect();
            for q in affected {
                self.detach_all_qrefs(&q);
            }
        }
        if let Some(owner) = super::heap_gc::StorageOwner::of(prefix) {
            let mut per_object = 0;
            if self.has_extra_class_colls
                && let Some((h, rel)) = self.parse_owned_class_rel(prefix)
                && let Some(inst) = self.heap[h].as_deref_mut()
            {
                let rel_brk = Self::name_with_suffix(rel, "[");
                let rel_dot = Self::name_with_suffix(rel, ".");
                per_object = inst.extra_retain(|k| {
                    k == rel || k.starts_with(&rel_brk) || k.starts_with(&rel_dot)
                });
            }
            let discard = |k: &str| k == prefix || k.starts_with(&brk) || k.starts_with(&dot);
            self.signals.release_matching_storage(owner, &discard);
            self.widths.release_matching_storage(owner, &discard);
            // A row the object stores itself has no design metadata; rows
            // reached through associative entries are released by name; any
            // other nesting scans the tables.
            if per_object == 0 {
                match self.nested_assoc_row_names(prefix) {
                    Some(names) => {
                        self.forget_owned_metadata_names(&names);
                        #[cfg(debug_assertions)]
                        self.debug_assert_owned_metadata_released(discard);
                    }
                    None => self.prune_owned_metadata(discard),
                }
            } else {
                #[cfg(debug_assertions)]
                self.debug_assert_owned_metadata_released(discard);
            }
            return;
        }
        self.signals.remove(prefix);
        self.widths.remove(prefix);
        for k in self.signals.keys_with_prefix(&dot) {
            self.signals.remove(&k);
            self.widths.remove(&k);
        }
        for k in self.signals.keys_with_elem_prefix(&brk) {
            self.signals.remove(&k);
            self.widths.remove(&k);
        }
        let sz = Self::name_with_suffix(prefix, ".size");
        self.signals.remove(&sz);
        if self.module.dynamic_arrays.contains(prefix) || self.module.queue_vars.contains(prefix) {
            self.signals.truncate_sequence(prefix, 0);
        }
        self.module.dynamic_arrays.remove(prefix);
        self.module.queue_vars.remove(prefix);
        self.module.queue_max_sizes.remove(prefix);
        self.module.arrays.remove(prefix);
        self.module.associative_arrays.remove(prefix);
        self.assoc_tables.remove(prefix);
        self.assoc_tables
            .retain(|k, _| !k.starts_with(&brk) && !k.starts_with(&dot));
        self.module
            .dynamic_arrays
            .retain(|k| !k.starts_with(&brk) && !k.starts_with(&dot));
        self.module
            .queue_vars
            .retain(|k| !k.starts_with(&brk) && !k.starts_with(&dot));
        self.module
            .queue_max_sizes
            .retain(|k, _| !k.starts_with(&brk) && !k.starts_with(&dot));
    }

    /// Delete one key from associative array `name`. Returns `true` if removed.
    pub(super) fn assoc_delete_key(&mut self, name: &str, key: &AssocKey) -> bool {
        let removed = self
            .assoc_table_mut(name)
            .and_then(|t| t.entries.remove(key));
        let canon = key.to_canon_string();
        let legacy_key = Self::name_with_key(name, &canon);
        let dot = Self::name_with_suffix(&legacy_key, ".");
        let brk = Self::name_with_suffix(&legacy_key, "[");
        if let Some(AssocEntry::Compound(prefix)) = &removed {
            self.assoc_delete_compound_prefix(prefix);
            return true;
        }
        let had_signal = self.signals.remove(&legacy_key).is_some();
        if had_signal {
            self.widths.remove(&legacy_key);
        }
        let had_nested = self.module.dynamic_arrays.contains(&legacy_key)
            || self.has_assoc_entry(&legacy_key)
            || self.assoc_table_contains(&legacy_key)
            || self.signals.any_key_with_prefix(&dot)
            || self.signals.any_key_with_prefix(&brk);
        if had_nested || (removed.is_none() && super::heap_gc::StorageOwner::of(name).is_some()) {
            self.assoc_delete_compound_prefix(&legacy_key);
        }
        removed.is_some() || had_signal || had_nested
    }

    /// Clear all entries of associative array `name`.
    /// When `clear_default` is `true` (e.g. `aa = '{...}` overwrite, §7.9.11),
    /// also clears `evaluated_default`, `module.assoc_defaults`, and `class_assoc_defaults`.
    /// When `clear_default` is `false` (`aa.delete()`), keeps `evaluated_default` per SV semantics.
    pub(super) fn assoc_clear(&mut self, name: &str, clear_default: bool) {
        let prefix = Self::name_with_suffix(name, "[");
        if !self.queue_elem_ids.is_empty() {
            let affected: Vec<String> = self
                .queue_elem_ids
                .keys()
                .filter(|k| k.starts_with(&prefix))
                .cloned()
                .collect();
            for q in affected {
                self.detach_all_qrefs(&q);
            }
        }
        let compound_prefixes: Vec<String> = if let Some(table) = self.assoc_table_mut(name) {
            let old = std::mem::take(&mut table.entries);
            if clear_default {
                table.evaluated_default = None;
            }
            old.into_values()
                .filter_map(|e| match e {
                    AssocEntry::Compound(p) => Some(p),
                    AssocEntry::Scalar(_) => None,
                })
                .collect()
        } else {
            Vec::new()
        };
        if clear_default {
            self.module.assoc_defaults.remove(name);
            self.class_assoc_defaults.remove(name);
        }
        let had_compound = !compound_prefixes.is_empty();
        if let Some(owner) = super::heap_gc::StorageOwner::of(name) {
            let had_sig_rows = self.signals.any_key_with_prefix(&prefix);
            let mut per_object = 0;
            if self.has_extra_class_colls
                && let Some((h, rel)) = self.parse_owned_class_rel(name)
                && let Some(inst) = self.heap[h].as_deref_mut()
            {
                let rel_brk = Self::name_with_suffix(rel, "[");
                let rel_dot = Self::name_with_suffix(rel, ".");
                per_object =
                    inst.extra_retain(|k| k.starts_with(&rel_brk) || k.starts_with(&rel_dot));
            }
            // Rows the object stores itself have no design metadata to prune.
            let elem_rows = had_sig_rows
                || self.assoc_elem_colls.contains(name)
                || self.queue_elem_struct(name).is_some();
            if per_object == 0
                && (had_compound || elem_rows || self.parse_class_assoc_slot(name).is_none())
            {
                // Rows reached through associative entries are released by
                // name; element rows and any other nesting scan the tables.
                let by_name = if elem_rows {
                    None
                } else {
                    compound_prefixes
                        .iter()
                        .filter(|p| p.starts_with(&prefix))
                        .map(|p| self.nested_assoc_row_names(p))
                        .collect::<Option<Vec<_>>>()
                };
                match by_name {
                    Some(rows) => {
                        self.signals
                            .release_matching_storage(owner, &|k| k.starts_with(&prefix));
                        self.widths
                            .release_matching_storage(owner, &|k| k.starts_with(&prefix));
                        self.forget_owned_metadata_names(&rows.concat());
                        #[cfg(debug_assertions)]
                        self.debug_assert_owned_metadata_released(|k| k.starts_with(&prefix));
                    }
                    None => self.release_owned_collection_rows(owner, |k| k.starts_with(&prefix)),
                }
            } else {
                #[cfg(debug_assertions)]
                if per_object > 0 {
                    self.debug_assert_owned_metadata_released(|k| k.starts_with(&prefix));
                }
                self.signals.release_matching_storage(owner, &|k| k.starts_with(&prefix));
                self.widths.release_matching_storage(owner, &|k| k.starts_with(&prefix));
            }
            for p in compound_prefixes {
                if !p.starts_with(&prefix) {
                    self.assoc_delete_compound_prefix(&p);
                }
            }
            return;
        }
        for p in compound_prefixes {
            self.assoc_delete_compound_prefix(&p);
        }
        for k in self.signals.keys_with_elem_prefix(&prefix) {
            self.signals.remove(&k);
            self.widths.remove(&k);
        }
        self.module.dynamic_arrays.retain(|k| !k.starts_with(&prefix));
        self.module.queue_vars.retain(|k| !k.starts_with(&prefix));
        self.module.queue_max_sizes.retain(|k, _| !k.starts_with(&prefix));
        self.module
            .associative_arrays
            .retain(|k, _| !k.starts_with(&prefix));
        self.assoc_tables.retain(|k, _| !k.starts_with(&prefix));
    }

    /// Number of populated top-level keys in associative array `name` (`O(1)` via `BTreeMap`).
    pub(super) fn assoc_len(&self, name: &str) -> usize {
        if let Some(t) = self.assoc_table(name) {
            if !t.entries.is_empty() {
                return t.entries.len();
            }
        }
        let prefix = Self::name_with_suffix(name, "[");
        let c_static = self.assoc_static_keys(&prefix).len();
        if c_static == 0 {
            let mut live_count = 0usize;
            let mut compound = false;
            for k in self.signals.elem_keys_with_prefix(&prefix) {
                live_count += 1;
                let rest = &k[prefix.len()..];
                if rest.contains("][") || rest.contains('.') {
                    compound = true;
                }
            }
            if !compound {
                return live_count;
            }
        }
        self.assoc_top_level_keys_shared(name).len()
    }

    /// Evaluate (once) and return any explicit `default:` value on associative array `name` (§7.9.11).
    pub(super) fn assoc_default_val(&mut self, name: &str) -> Option<Value> {
        if let Some(v) = self
            .assoc_table(name)
            .and_then(|t| t.evaluated_default.clone())
        {
            return Some(v);
        }
        if !self.class_assoc_defaults.is_empty()
            && let Some(v) = self.class_assoc_defaults.get(name).cloned()
        {
            let fitted = self.fit_assoc_elem_val(name, v);
            self.assoc_table_or_default(name).evaluated_default = Some(fitted.clone());
            return Some(fitted);
        }
        if let Some(def_expr) = self.module.assoc_defaults.get(name).cloned() {
            let v = match self.assoc_elem_width(name) {
                Some(w) if w > 0 => self.eval_expr_ctx(&def_expr, w),
                _ => self.eval_expr(&def_expr),
            };
            let fitted = self.fit_assoc_elem_val(name, v);
            self.assoc_table_or_default(name).evaluated_default = Some(fitted.clone());
            return Some(fitted);
        }
        None
    }

    /// Write an [`AssocKey`] into an lvalue expression `var` (used by `first`/`last`/`next`/`prev`).
    pub(super) fn write_assoc_key_var(
        &mut self,
        var: &Expression,
        key: &AssocKey,
        key_type: Option<(u32, bool)>,
        struct_dt: Option<&DataType>,
    ) {
        if let AssocKey::Struct(fields) = key
            && let Some(dt) = struct_dt
        {
            let resolved = self.resolve_dt_ref(dt).clone();
            if let DataType::Struct(su) = resolved {
                let mut fidx = 0usize;
                for m in &su.members {
                    for decl in &m.declarators {
                        if let Some(fk) = fields.get(fidx) {
                            let member_lval = Expression::new(
                                ExprKind::MemberAccess {
                                    expr: Box::new(var.clone()),
                                    member: decl.name.clone(),
                                },
                                var.span,
                            );
                            let fw = super::elaborate::resolve_type_width(
                                &m.data_type,
                                Some(&self.module.parameters),
                                Some(&self.module.typedefs),
                            )
                            .max(1);
                            let fsigned = super::elaborate::is_type_signed_resolved(
                                &m.data_type,
                                &self.module.typedef_types,
                            );
                            self.write_assoc_key_var(
                                &member_lval,
                                fk,
                                Some((fw, fsigned)),
                                Some(&m.data_type),
                            );
                        }
                        fidx += 1;
                    }
                }
                return;
            }
        }
        let arg_w = self.eval_lvalue_width(var).max(1);
        let (_, ks) = key_type.unwrap_or((arg_w, matches!(key, AssocKey::Int64(_) | AssocKey::WideSigned { .. })));
        let val = key.to_value(arg_w, ks);
        self.assign_value(var, &val);
    }

    /// Accurate bit width of a key variable lvalue (checking local frame, signal table, and widths map).
    pub(super) fn eval_lvalue_width(&mut self, expr: &Expression) -> u32 {
        let peeled = Self::peel_pattern_parens(expr);
        if let ExprKind::Ident(h) = &peeled.kind {
            if h.path.len() == 1 {
                let bare = &h.path[0].name.name;
                if let Some(v) = self.local_stack.last().and_then(|f| f.get(bare)) {
                    if v.width > 0 {
                        return v.width;
                    }
                }
            }
            let n = self.resolve_hier_name(h);
            if let Some(w) = self.lookup_signal_width(&n) {
                return w;
            }
            if let Some(&w) = self.widths.get(n.as_ref()) {
                return w;
            }
            if let Some(v) = self.get_signal_value_by_name(&n) {
                return v.width;
            }
        }
        self.infer_width(peeled)
    }

    fn collect_struct_string_leaves(
        &self,
        prefix: &str,
        su: &crate::ast::types::StructUnionType,
        out: &mut HashSet<String>,
    ) {
        for m in &su.members {
            let resolved = self.resolve_dt_ref(&m.data_type);
            for decl in &m.declarators {
                if !decl.dimensions.is_empty() {
                    continue;
                }
                let leaf = format!("{prefix}.{}", decl.name.name);
                match resolved {
                    DataType::Simple {
                        kind: crate::ast::types::SimpleType::String,
                        ..
                    } => {
                        out.insert(leaf);
                    }
                    DataType::Struct(sub) if !sub.packed => {
                        self.collect_struct_string_leaves(&leaf, sub, out);
                    }
                    _ => {}
                }
            }
        }
    }

    /// Ensure an unpacked-struct element `elem_prefix` at `key` in `base` has its declared
    /// member defaults (or type defaults) initialized before updating one member (§7.8.7).
    pub(super) fn init_assoc_struct_elem_defaults(
        &mut self,
        base: &str,
        key: AssocKey,
        elem_prefix: &str,
        su: &crate::ast::types::StructUnionType,
    ) {
        let already_exists = self
            .assoc_table(base)
            .is_some_and(|t| t.entries.contains_key(&key))
            || self.signals.contains_key(elem_prefix);
        let mut string_leaves = HashSet::default();
        self.collect_struct_string_leaves(elem_prefix, su, &mut string_leaves);
        for sk in &string_leaves {
            self.string_signals.insert(sk.clone());
        }
        if !already_exists {
            let seeds = self.struct_return_leaf_seeds(elem_prefix, su);
            for (leaf_key, leaf_val) in seeds {
                if self.signals.get(&leaf_key).is_none() {
                    let seed = if string_leaves.contains(&leaf_key) {
                        Value::from_string("")
                    } else {
                        leaf_val
                    };
                    self.signals.insert(leaf_key, seed);
                }
            }
            for sk in &string_leaves {
                if self.signals.get(sk).is_none() {
                    self.signals.insert(sk.clone(), Value::from_string(""));
                }
            }
            if self.signals.get(elem_prefix).is_none() {
                self.signals
                    .insert(elem_prefix.to_string(), Value::zero(1));
            }
        }
        self.assoc_mark_compound(base, key, elem_prefix.to_string());
    }

    /// Resolve a struct-member write receiver `b[k]` to `(elem_prefix, Some((base, key)), su)` for
    /// both class-property and module/local unpacked-struct associative arrays (§7.8.7).
    pub(super) fn resolve_assoc_struct_elem(
        &mut self,
        element: &Expression,
    ) -> Option<(String, Option<(String, AssocKey)>, crate::ast::types::StructUnionType)> {
        if let Some((elem, su)) = self.coll_assoc_struct_elem(element) {
            let top = if let ExprKind::Index { expr: base, index } = &element.kind
                && let Some(an) = self
                    .expr_assoc_name(base)
                    .or_else(|| self.plain_assoc_operand(base))
                && self.is_associative_array(&an)
                && !self.is_associative_array(&elem)
                && let Some(key) = self.eval_assoc_key(&an, index)
            {
                let canon_elem = Self::name_with_key(&an, &key.to_canon_string());
                return Some((canon_elem, Some((an, key)), su));
            } else {
                None
            };
            return Some((elem, top, su));
        }
        let ExprKind::Index { expr: base, index } = &element.kind else {
            return None;
        };
        let base_name = self
            .expr_assoc_name(base)
            .or_else(|| self.plain_assoc_operand(base))?;
        if !self.is_associative_array(&base_name) {
            return None;
        }
        let su = self.queue_elem_struct(&base_name)?;
        let key = self.eval_assoc_key(&base_name, index)?;
        let elem_prefix = Self::name_with_key(&base_name, &key.to_canon_string());
        Some((elem_prefix, Some((base_name, key)), su))
    }

    /// Lazily allocate unique per-element IDs for queue `qname` when binding a `ref` formal (§7.10.3).
    pub(super) fn ensure_queue_elem_ids(&mut self, qname: &str, size: usize) -> &mut VecDeque<u64> {
        let ids = self.queue_elem_ids.entry(qname.to_string())
            .or_insert_with(VecDeque::new);
        while ids.len() < size {
            let id = self.next_qref_id;
            self.next_qref_id = self.next_qref_id.wrapping_add(1).max(1);
            ids.push_back(id);
        }
        while ids.len() > size {
            ids.pop_back();
        }
        ids
    }

    pub(super) fn qref_track_insert(&mut self, qname: &str, idx: usize, new_size: usize) {
        let mut dropped_ids = Vec::new();
        {
            let Some(ids) = self.queue_elem_ids.get_mut(qname) else {
                return;
            };
            let id = self.next_qref_id;
            self.next_qref_id = self.next_qref_id.wrapping_add(1).max(1);
            let pos = idx.min(ids.len());
            ids.insert(pos, id);
            while ids.len() > new_size {
                if let Some(dropped_id) = ids.pop_back() {
                    dropped_ids.push(dropped_id);
                }
            }
        }
        for dropped_id in dropped_ids {
            if !self.qref_users.contains_key(&dropped_id) {
                continue;
            }
            let v = self
                .get_signal_value_by_name(&format!("{}[{}]", qname, new_size))
                .unwrap_or_else(|| Value::zero(32));
            self.detached_qref_vals.insert(dropped_id, v);
        }
    }

    pub(super) fn qref_track_remove(&mut self, qname: &str, idx: usize, detached_val: Value) {
        let Some(ids) = self.queue_elem_ids.get_mut(qname) else {
            return;
        };
        if idx < ids.len()
            && let Some(id) = ids.remove(idx)
            && self.qref_users.contains_key(&id)
        {
            self.detached_qref_vals.insert(id, detached_val);
        }
    }

    pub(super) fn detach_all_qrefs(&mut self, qname: &str) {
        let Some(ids) = self.queue_elem_ids.remove(qname) else {
            return;
        };
        for (i, id) in ids.into_iter().enumerate() {
            if !self.qref_users.contains_key(&id) {
                continue;
            }
            let v = self
                .get_signal_value_by_name(&format!("{}[{}]", qname, i))
                .unwrap_or_else(|| Value::zero(32));
            self.detached_qref_vals.insert(id, v);
        }
    }
}
