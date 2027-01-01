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
    /// Relative leaf paths, frozen when the pattern is assigned (§7.9.11).
    pub compound_default: Option<Box<HashMap<String, Value>>>,
}

impl Simulator {
    /// Resolve before packed member extraction, which has no representation
    /// for the individual leaves of a missing unpacked element.
    pub(super) fn read_assoc_field(
        &mut self,
        expr: &Expression,
        member: &crate::ast::Identifier,
    ) -> Option<Value> {
        if let ExprKind::Index { expr: base, index } = &expr.kind
            && let Some((name, width, signed, two_state)) =
                self.assoc_union_field(base, &member.name)
        {
            let mut value = self
                .assoc_read_expr(&name, &name, index, width)
                .resize(width);
            if two_state {
                value = value.to_two_state();
            }
            value.is_signed = signed;
            return Some(value);
        }
        if matches!(
            expr.kind,
            ExprKind::MemberAccess(_) | ExprKind::Index { .. }
        ) && Self::cond_expr_is_effect_free(expr, false)
            && let Some(path) = self.flat_member_name(expr)
            && let Some(v) = self.compound_default_leaf(&path, &member.name)
        {
            return Some(v);
        }
        None
    }

    /// §7.3: a member of an untagged union uses the element's shared storage.
    pub(super) fn assoc_union_field(
        &mut self,
        base: &Expression,
        field: &str,
    ) -> Option<(String, u32, bool, bool)> {
        use crate::ast::types::{DataType, StructUnionKind};
        if !Self::cond_expr_is_effect_free(base, false) {
            return None;
        }
        let name = self
            .plain_assoc_operand(base)
            .or_else(|| self.expr_assoc_name(base))?;
        let dt = self
            .class_member_coll_type(&name)
            .or_else(|| self.p_elem_type_ref(&name))?;
        let DataType::Struct(su) = self.resolve_dt_ref(dt) else {
            return None;
        };
        if su.packed
            || su.tagged
            || !matches!(su.kind, StructUnionKind::Union)
            || !self.is_associative_array(&name)
        {
            return None;
        }
        let m = su
            .members
            .iter()
            .find(|m| m.declarators.iter().any(|d| d.name.name == field))?;
        let types = &self.module.typedef_types;
        Some((
            name,
            self.coll_field_width(su, field)?,
            super::elaborate::is_type_signed_resolved(&m.data_type, types),
            super::elaborate::is_type_two_state_resolved(&m.data_type, types),
        ))
    }

    pub(super) fn ensure_compound_default(&mut self, base: &str) {
        if !self.module.assoc_defaults.is_empty()
            && self
                .assoc_table(base)
                .is_none_or(|t| t.compound_default.is_none())
            && let Some(expr) = self.module.assoc_defaults.get(base).cloned()
        {
            self.capture_compound_default(base, &expr);
        }
    }

    /// Reading a default never allocates a key. A nested field keeps the
    /// suffix after the element index (e.g. ".inner.x").
    pub(super) fn compound_default_leaf(&mut self, path: &str, member: &str) -> Option<Value> {
        let (head, suffix) = path.rsplit_once(']')?;
        let (base, key) = head.rsplit_once('[')?;
        self.ensure_compound_default(base);
        let table = self.assoc_table(base)?;
        let defaults = table.compound_default.as_ref()?;
        if !table.entries.is_empty()
            && self
                .assoc_key_from_canon(base, key)
                .is_some_and(|k| table.entries.contains_key(&k))
        {
            return None;
        }
        defaults.get(&format!("{suffix}.{member}")).cloned()
    }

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
                || !cd.static_assoc_key_struct_props.is_empty()
                || cd.assoc_key_types.values().any(|key| cd.type_param_names.contains(key));
        }
        self.class_assoc_key_kinds.set((n, wildcard, structure));
        (wildcard, structure)
    }

    /// Whether associative array `name` was declared with the wildcard index `[*]`.
    pub(super) fn is_wildcard_assoc_array(&self, name: &str) -> bool {
        if self.module.wildcard_assoc_arrays.contains(name) {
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
        if let Some(pos) = name.find('#')
            && let Ok(handle) = name[..pos].parse::<usize>()
        {
            let member = name[pos + 1..].split('[').next().unwrap_or(&name[pos + 1..]);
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
                    if Self::class_declares_member(cd, member) {
                        return false;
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
        if let Some(dt) = self.module.assoc_key_struct_types.get(name) {
            return Some(dt.clone());
        }
        // §7.4.5: a row of a declared nested collection is keyed as its own
        // dimension is declared (`m[k]` of `s_t m [uk_t][string]` by string),
        // whatever the root's key type.
        if name.ends_with(']')
            && let Some(dim) = self.declared_dim(name)
        {
            return self.row_struct_key_type(dim);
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
        if let Some(pos) = name.find('#')
            && let Ok(handle) = name[..pos].parse::<usize>()
        {
            let member = name[pos + 1..].split('[').next().unwrap_or(&name[pos + 1..]);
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
                    if let Some(key) = cd.assoc_key_types.get(member) {
                        let binding = self.obj_type_param(handle, &cd.name, key)?;
                        return self.named_struct_key_type(&binding);
                    }
                    if Self::class_declares_member(cd, member) {
                        return None;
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
            && let Some((h, rel)) = self.parse_class_extra_coll(name)
            && let Some((_, _, key_is_class, _)) = self
                .heap
                .get(h)
                .and_then(Option::as_deref)
                .and_then(|i| i.extra_assoc_meta(rel))
        {
            return key_is_class;
        }
        if let Some(kn) = self.module.assoc_key_type_names.get(name) {
            return self.module.classes.contains_key(kn.as_str());
        }
        if let Some(pos) = name.find('#')
            && let Ok(handle) = name[..pos].parse::<usize>()
        {
            let member = name[pos + 1..].split('[').next().unwrap_or(&name[pos + 1..]);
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
                    if Self::class_declares_member(cd, member) {
                        break;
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
        // §13.4.1: a key that a call returns is one value: the call runs
        // once and the key is its value's members, not one call per member.
        if let ExprKind::Call { .. } = &unwrapped.kind {
            let v = self.eval_expr(unwrapped);
            return self.struct_key_of_packed(&su, &v);
        }

        // Read member-by-member using synthesized `MemberAccess` nodes so local,
        // module, array-element, and class-property structs all resolve uniformly.
        for m in &su.members {
            for decl in &m.declarators {
                let member_expr = Expression::new(
                    ExprKind::MemberAccess(Box::new(MemberAccessData {
                        expr: Box::new(expr.clone()),
                        member: decl.name.clone(),
                        scoped: false,
                    })),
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

    /// The key of unpacked-struct type `su` that `v` holds packed, its
    /// first member in the most significant bits (a call's result).
    fn struct_key_of_packed(
        &mut self,
        su: &crate::ast::types::StructUnionType,
        v: &Value,
    ) -> Option<AssocKey> {
        let leaves: HashMap<String, Value> =
            self.split_packed_struct("$k", su, v).into_iter().collect();
        self.struct_key_of_leaves("$k", su, &leaves)
    }

    /// [`Self::assoc_key_from_val`] for an index computed as a value, as a
    /// compiled method computes every index (§7.8.5): a key of `name`'s
    /// unpacked-struct type arrives packed and is split into its members,
    /// as the interpreter keys such an index (`eval_assoc_struct_key`).
    pub(super) fn assoc_key_from_packed_val(
        &mut self,
        name: &str,
        val: &Value,
    ) -> Option<AssocKey> {
        if self.may_key_by_struct(name)
            && let Some(dt) = self.assoc_struct_key_type(name)
            && let DataType::Struct(su) = self.resolve_dt_ref(&dt).clone()
            && !su.packed
        {
            return self.struct_key_of_packed(&su, val);
        }
        self.assoc_key_from_val(name, val)
    }

    /// The key of unpacked-struct type `su` whose members are the `leaves`
    /// under `prefix` (`$k.a`, `$k.u.b`, as `split_packed_struct` names
    /// them); `None` when a member has no leaf or an X or Z integral value.
    fn struct_key_of_leaves(
        &self,
        prefix: &str,
        su: &crate::ast::types::StructUnionType,
        leaves: &HashMap<String, Value>,
    ) -> Option<AssocKey> {
        let mut fields = Vec::new();
        for m in &su.members {
            for decl in &m.declarators {
                let name = format!("{}.{}", prefix, decl.name.name);
                let fk = match self.resolve_dt_ref(&m.data_type) {
                    DataType::Struct(sub) if !sub.packed => {
                        let sub = sub.clone();
                        self.struct_key_of_leaves(&name, &sub, leaves)?
                    }
                    _ => self.assoc_key_from_dt_val(&m.data_type, leaves.get(&name)?)?,
                };
                fields.push(fk);
            }
        }
        Some(AssocKey::Struct(fields))
    }

    /// Whether any associative array may be keyed by an unpacked struct
    /// (§7.8.5), so a key's evaluation must ask [`Self::assoc_struct_key_type`].
    pub(super) fn may_have_struct_assoc_keys(&self) -> bool {
        !self.module.assoc_key_struct_types.is_empty() || self.class_assoc_key_kinds().1
    }

    /// Whether the associative array stored as `name` may be keyed by an
    /// unpacked struct: as [`Self::may_have_struct_assoc_keys`], or a row of
    /// a nested collection (`mu[1]` of `s_t mu [int][uk_t]`), whose key type
    /// is its declared dimension's (§7.8.5, §7.4.5).
    pub(super) fn may_key_by_struct(&self, name: &str) -> bool {
        name.ends_with(']') || self.may_have_struct_assoc_keys()
    }

    /// §7.4.5, §8.9: the declared dimension the row `row` of a static
    /// collection selects (`m[k]` of `static int m [uk_t][string]`) when the
    /// collection is stored under its bare name. Such a store has no row
    /// shape of its own (a `C::m` store has its class's, see
    /// `root_coll_shape`); its declaring class's shape names each level.
    /// Walks the classes, so callers ask once per loop level.
    pub(super) fn static_row_dim(&self, row: &str) -> Option<crate::compiler::elaborate::Dim> {
        let p = row.find('[')?;
        let (store, selects) = row.split_at(p);
        if store.contains(['#', ':', '@', '.']) || self.root_coll_shape(store).is_some() {
            return None;
        }
        let depth = Self::select_count(selects)?;
        let shape = self.module.classes.values().find_map(|cd| {
            cd.static_collections
                .iter()
                .any(|(n, _, _)| n == store)
                .then(|| self.class_prop_shape(&cd.name, store))
                .flatten()
        })?;
        shape.dims.get(depth).cloned()
    }

    /// §7.8.5, §7.4.5: the unpacked-struct key type of a row of a nested
    /// collection (`mu[1]` of `s_t mu [int][uk_t]`, `mk[k]` of
    /// `s_t mk [uk_t][uk_t]`), from the declared dimension `dim` it selects.
    fn row_struct_key_type(&self, dim: &crate::compiler::elaborate::Dim) -> Option<DataType> {
        use crate::compiler::elaborate::{Dim, KeyKind};
        let Dim::Assoc(KeyKind::Typed(t)) = dim else {
            return None;
        };
        self.named_struct_key_type(t)
    }

    fn named_struct_key_type(&self, name: &str) -> Option<DataType> {
        let dt = self.module.typedef_types.get(name)?;
        let dt = super::elaborate::resolve_typedef_chain(dt, &self.module.typedef_types);
        matches!(dt, DataType::Struct(su) if !su.packed).then(|| dt.clone())
    }

    /// §7.8.6: whether an index whose value has an X or Z bit names no
    /// element. That is so for an integral key, not for an index of an
    /// unpacked struct type: read as one vector, such an index has X bits
    /// wherever its array's struct key type is not resolved.
    pub(super) fn xz_key_is_invalid(&mut self, index: &Expression) -> bool {
        self.unpacked_struct_type_of(index).is_none()
    }

    /// §7.8.5: the key of type `dt` that `canon` spells
    /// ([`AssocKey::to_canon_string`]). Each field takes the text that keys
    /// back to the same spelling. A spelling that two keys share (a string
    /// field holding a comma) names neither, and gives `None`.
    fn struct_key_from_canon(&self, dt: &DataType, canon: &str) -> Option<AssocKey> {
        let mut keys = self.canon_key_parses(dt, canon, 2);
        if keys.len() == 1 { keys.pop() } else { None }
    }

    /// §7.8.5, §12.7.3: binds the `foreach` variable `var` to the key of
    /// `arr` that `canon` spells, member by member, as a variable of `arr`'s
    /// unpacked-struct key type holds it. False when `arr` is not keyed by an
    /// unpacked struct, or when `canon` spells none of its keys.
    pub(super) fn bind_struct_loop_key(
        &mut self,
        arr: &str,
        var: &crate::ast::Identifier,
        canon: &str,
    ) -> bool {
        if !self.may_key_by_struct(arr) {
            return false;
        }
        let Some(dt) = self.assoc_struct_key_type(arr) else {
            return false;
        };
        let Some(key) = self.struct_key_from_canon(&dt, canon) else {
            return false;
        };
        self.bind_struct_loop_key_as(arr, var, &key, &dt);
        true
    }

    /// The names [`Self::bind_struct_loop_key`] sets for the key `canon` of
    /// `arr`: the members of `var` and, inside a frame, its `<var>.` marker.
    /// Empty when `arr` is not keyed by an unpacked struct.
    pub(super) fn struct_loop_key_names(&self, arr: &str, var: &str, canon: &str) -> Vec<String> {
        if !self.may_key_by_struct(arr) {
            return Vec::new();
        }
        let Some(dt) = self.assoc_struct_key_type(arr) else {
            return Vec::new();
        };
        let Some(key) = self.struct_key_from_canon(&dt, canon) else {
            return Vec::new();
        };
        let mut leaves = Vec::new();
        self.struct_key_leaves(var, &key, &dt, None, &mut leaves);
        let mut names: Vec<String> = leaves.into_iter().map(|(n, _, _)| n).collect();
        if !self.local_stack.is_empty() {
            names.push(format!("{}.", var));
        }
        names
    }

    /// [`Self::bind_struct_loop_key`] for a `foreach` whose body blocks. Its
    /// scope saved what the members hide (`BlockScopeSave::loop_vars`), and
    /// the loop can outlast any synchronous loop running meanwhile, so the
    /// binding records nothing in `fe_member_saves`.
    pub(super) fn bind_blocking_struct_loop_key(
        &mut self,
        arr: &str,
        var: &str,
        canon: &str,
    ) -> bool {
        self.fe_member_saves.push(Vec::new());
        let id = crate::ast::Identifier {
            name: var.to_string(),
            span: crate::ast::Span::dummy(),
        };
        let bound = self.bind_struct_loop_key(arr, &id, canon);
        self.fe_member_saves.pop();
        bound
    }

    /// [`Self::bind_struct_loop_key`] for the key `key` of `arr`, whose
    /// unpacked-struct key type is `dt`.
    pub(super) fn bind_struct_loop_key_as(
        &mut self,
        arr: &str,
        var: &crate::ast::Identifier,
        key: &AssocKey,
        dt: &DataType,
    ) {
        // The variable has the key's type for the loop (`i.a`, `t = i`),
        // as a local declared with it would; `restore_loop_vars` drops it.
        if let Some(tn) = self.struct_loop_key_type_name(arr, dt) {
            class_metadata!(self.var_typedef_types, insert(var.name.clone(), tn));
            self.fe_trusted_types.insert(var.name.clone());
        }
        // Each member is set where a scalar loop variable is (`set_loop_var`),
        // shadowing a same-named variable, formal or property, whose members
        // the loop's end restores (`restore_loop_members`).
        let mut leaves = Vec::new();
        self.struct_key_leaves(&var.name, key, dt, None, &mut leaves);
        if !self.local_stack.is_empty() {
            // The `<var>.` marker of an unpacked-struct local, so reads of
            // `var.m` find the leaves (see `declare_local`).
            let marker = format!("{}.", var.name);
            self.note_loop_member(&marker);
            self.any_struct_formal_markers = true;
            self.set_loop_var(&marker, Value::new(0));
        }
        for (leaf, v, mdt) in leaves {
            if let Some(mdt) = mdt {
                self.register_packed_leaf_layout(&leaf, &mdt);
            }
            self.note_loop_member(&leaf);
            self.set_loop_var(&leaf, v);
        }
    }

    /// The members of a variable `prefix` of unpacked-struct type `dt`
    /// holding `key`, as `(name, value, member type)` leaves (`k.a`,
    /// `k.u.b`), each at its member's declared width and signedness.
    fn struct_key_leaves(
        &self,
        prefix: &str,
        key: &AssocKey,
        dt: &DataType,
        member: Option<(&DataType, u32, bool)>,
        out: &mut Vec<(String, Value, Option<DataType>)>,
    ) {
        if let AssocKey::Struct(fields) = key
            && let DataType::Struct(su) = self.resolve_dt_ref(dt).clone()
        {
            let mut fidx = 0usize;
            for m in &su.members {
                for decl in &m.declarators {
                    if let Some(fk) = fields.get(fidx) {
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
                        let name = format!("{}.{}", prefix, decl.name.name);
                        let member = Some((&m.data_type, fw, fsigned));
                        self.struct_key_leaves(&name, fk, &m.data_type, member, out);
                    }
                    fidx += 1;
                }
            }
            return;
        }
        let (mdt, w, signed) = match member {
            Some((mdt, w, signed)) => (Some(mdt.clone()), w, signed),
            None => (None, 32, false),
        };
        out.push((prefix.to_string(), key.to_value(w, signed), mdt));
    }

    /// Records the loop member `leaf`'s value before the innermost active
    /// `foreach` first binds it, so the loop's end puts it back.
    fn note_loop_member(&mut self, leaf: &str) {
        let Some(top) = self.fe_member_saves.last() else {
            return;
        };
        if top.iter().any(|(n, _, _)| n == leaf) {
            return;
        }
        let saved = match self.local_stack.last() {
            Some(frame) => (leaf.to_string(), true, frame.get(leaf).cloned()),
            None => (leaf.to_string(), false, self.get_signal_value_by_name(leaf)),
        };
        if let Some(top) = self.fe_member_saves.last_mut() {
            top.push(saved);
        }
    }

    /// §12.7.3: puts back the members a `foreach` bound (see
    /// `note_loop_member`), whichever way the loop ended.
    pub(super) fn restore_loop_members(&mut self, saved: Vec<(String, bool, Option<Value>)>) {
        for (leaf, in_frame, prior) in saved.into_iter().rev() {
            if in_frame {
                if let Some(frame) = self.local_stack.last_mut() {
                    let frame = frame.make_mut();
                    match prior {
                        Some(v) => {
                            frame.insert(leaf, v);
                        }
                        None => {
                            frame.remove(&leaf);
                        }
                    }
                }
            } else {
                match prior {
                    Some(v) => self.set_signal_value_by_name(&leaf, v),
                    None => {
                        self.sig_remove(&leaf);
                    }
                }
            }
        }
    }

    /// §7.4.5, §7.8.5: the unpacked-struct key type of the dimension that
    /// an index of `base` selects (`base[i]`), from the root's declaration:
    /// `uk_t` for `g[k1]` of `int g [uk_t][uk_t]`. No index is evaluated.
    pub(super) fn declared_struct_key_below(&mut self, base: &Expression) -> Option<DataType> {
        let mut depth = 0usize;
        let mut cur = base;
        while let ExprKind::Index { expr, .. } = &cur.kind {
            depth += 1;
            cur = expr;
        }
        let root = self
            .expr_assoc_name(cur)
            .or_else(|| self.assoc_array_storage_name(cur))?;
        if depth == 0 {
            return self.assoc_struct_key_type(&root);
        }
        let (shape, below) = self.coll_shape_at(&root)?;
        let dim = shape.dims.get(below + depth)?.clone();
        self.row_struct_key_type(&dim)
    }

    /// The typedef name of `arr`'s unpacked-struct key type `dt`: its
    /// declared name, or a row's declared dimension's (§7.4.5).
    fn struct_loop_key_type_name(&self, arr: &str, dt: &DataType) -> Option<String> {
        use crate::compiler::elaborate::{Dim, KeyKind};
        let known = |tn: &String| {
            self.module.typedefs.contains_key(tn) || self.module.typedef_types.contains_key(tn)
        };
        if let DataType::TypeReference { name, .. } = dt
            && known(&name.name.name)
        {
            return Some(name.name.name.clone());
        }
        if let Some(Dim::Assoc(KeyKind::Typed(t))) = self.declared_dim(arr)
            && known(t)
        {
            return Some(t.clone());
        }
        if let Some(t) = self.module.assoc_key_type_names.get(arr)
            && known(t)
        {
            return Some(t.clone());
        }
        // A class property, as the object's class or a base declares it
        // (`<handle>#m`), or a static one named in its class's methods.
        let (start, member) = match arr.split_once('#') {
            Some((h, m)) => (
                h.parse::<usize>()
                    .ok()
                    .and_then(|h| self.heap.get(h))
                    .and_then(|o| o.as_ref())
                    .map(|i| i.class_name.to_string()),
                m,
            ),
            None => (self.class_context_stack.last().cloned().flatten(), arr),
        };
        let mut cur = start;
        while let Some(c) = cur {
            let cd = self.module.classes.get(&c)?;
            if let Some(t) = cd
                .assoc_key_types
                .get(member)
                .or_else(|| cd.static_assoc_key_types.get(member))
            {
                let t = self
                    .resolve_type_param_binding(t)
                    .unwrap_or_else(|| t.clone());
                return known(&t).then_some(t);
            }
            if Self::class_declares_member(cd, member) {
                return None;
            }
            cur = cd.extends.clone();
        }
        None
    }

    /// §7.8.5, §12.7.3: puts the keys of `arr` (as
    /// [`AssocKey::to_canon_string`] spells them) in key order when `arr` is
    /// keyed by an unpacked struct, member by member in declaration order.
    pub(super) fn sort_struct_loop_keys(&self, arr: &str, keys: &mut [String]) {
        if !self.may_key_by_struct(arr) {
            return;
        }
        let Some(dt) = self.assoc_struct_key_type(arr) else {
            return;
        };
        keys.sort_by_cached_key(|k| self.struct_key_from_canon(&dt, k));
    }

    /// The keys of type `dt` spelled `canon`, at most `limit` of them.
    fn canon_key_parses(&self, dt: &DataType, canon: &str, limit: usize) -> Vec<AssocKey> {
        let resolved = self.resolve_dt_ref(dt);
        if let DataType::Struct(su) = resolved
            && !su.packed
        {
            let Some(body) = canon.strip_prefix('{').and_then(|s| s.strip_suffix('}')) else {
                return Vec::new();
            };
            let fields: Vec<&DataType> = su
                .members
                .iter()
                .flat_map(|m| m.declarators.iter().map(move |_| &m.data_type))
                .collect();
            let mut out = Vec::new();
            self.canon_field_parses(&fields, body, &mut Vec::new(), &mut out, limit);
            return out;
        }
        if matches!(
            resolved,
            DataType::Simple {
                kind: crate::ast::types::SimpleType::String,
                ..
            }
        ) {
            return vec![AssocKey::Str(decode_name_key(canon).into_owned())];
        }
        // An integral field: decimal, or hex digits when wide (`s` marks a
        // signed one). The spelling of the key a candidate makes decides.
        let mut cands = Vec::new();
        if let Ok(i) = canon.parse::<i64>() {
            let mut v = Value::from_u64(i as u64, 64);
            v.is_signed = true;
            cands.push(v);
        }
        if let Ok(u) = canon.parse::<u64>() {
            cands.push(Value::from_u64(u, 64));
        }
        let hex = canon.strip_prefix('s').unwrap_or(canon);
        if !hex.is_empty() && hex.chars().all(|c| c.is_ascii_hexdigit()) {
            cands.push(Value::from_str_radix(
                hex,
                16,
                (hex.len() as u32 * 4).max(1),
            ));
        }
        let mut out: Vec<AssocKey> = Vec::new();
        for v in cands {
            if let Some(k) = self.assoc_key_from_dt_val(dt, &v)
                && k.to_canon_string() == canon
                && !out.contains(&k)
            {
                out.push(k);
            }
        }
        out.truncate(limit);
        out
    }

    /// The struct keys whose remaining fields `fields` spell `rest`, after
    /// the fields in `acc`, added to `out` until it holds `limit`.
    fn canon_field_parses(
        &self,
        fields: &[&DataType],
        rest: &str,
        acc: &mut Vec<AssocKey>,
        out: &mut Vec<AssocKey>,
        limit: usize,
    ) {
        let Some((first, more)) = fields.split_first() else {
            return;
        };
        if more.is_empty() {
            for k in self.canon_key_parses(first, rest, limit) {
                if out.len() >= limit {
                    return;
                }
                let mut key = acc.clone();
                key.push(k);
                out.push(AssocKey::Struct(key));
            }
            return;
        }
        for (i, _) in rest.match_indices(',') {
            for k in self.canon_key_parses(first, &rest[..i], limit) {
                if out.len() >= limit {
                    return;
                }
                acc.push(k);
                self.canon_field_parses(more, &rest[i + 1..], acc, out, limit);
                acc.pop();
            }
        }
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
                ExprKind::Number(Box::new(NumberLiteral::Integer {
                    size: Some(64),
                    signed: true,
                    base: NumberBase::Binary,
                    value: Value::from_u64(raw, 64).to_bin(),
                    cached_val: crate::ast::cache::LiteralCache::new(Some((raw, 0u64, 64u32))),
                }))
            }
            AssocKey::UInt64(v) => ExprKind::Number(Box::new(NumberLiteral::Integer {
                size: Some(64),
                signed: false,
                base: NumberBase::Binary,
                value: Value::from_u64(*v, 64).to_bin(),
                cached_val: crate::ast::cache::LiteralCache::new(Some((*v, 0u64, 64u32))),
            })),
            AssocKey::WideUnsigned(words) => {
                let w = (words.len() as u32 * 64).max(65);
                let val = key.to_value(w, false);
                ExprKind::Number(Box::new(NumberLiteral::Integer {
                    size: Some(w),
                    signed: false,
                    base: NumberBase::Binary,
                    value: val.to_bin(),
                    cached_val: crate::ast::cache::LiteralCache::new(None),
                }))
            }
            AssocKey::WideSigned { width, .. } => {
                let w = (*width).max(1);
                let val = key.to_value(w, true);
                ExprKind::Number(Box::new(NumberLiteral::Integer {
                    size: Some(w),
                    signed: true,
                    base: NumberBase::Binary,
                    value: val.to_bin(),
                    cached_val: crate::ast::cache::LiteralCache::new(None),
                }))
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

    pub(super) fn eval_assoc_key_for_dim(
        &mut self,
        storage: &str,
        dim: Option<&crate::compiler::elaborate::Dim>,
        index: &Expression,
    ) -> Option<AssocKey> {
        use crate::compiler::elaborate::{Dim, KeyKind};
        if self.is_associative_array(storage)
            && (self.module.assoc_index_widths.contains_key(storage)
                || self.module.associative_arrays.contains_key(storage)
                || self.assoc_struct_key_type(storage).is_some()
                || storage.contains('#')
                || storage.contains("::"))
        {
            return self.eval_assoc_key(storage, index);
        }
        if let Some(Dim::Assoc(kk)) = dim {
            let iv = self.eval_expr(index);
            return match kk {
                KeyKind::String => Some(AssocKey::Str(iv.to_sv_string())),
                KeyKind::Wildcard => {
                    if iv.has_xz() {
                        return None;
                    }
                    let words = AssocKey::extract_words(&iv, iv.width.max(1));
                    Some(AssocKey::from_unsigned_words(words))
                }
                KeyKind::Integral { width, signed, two_state } => {
                    let kw = (*width).max(1);
                    let mut fitted = iv.resize_for_assign(kw);
                    if fitted.has_xz() {
                        if !two_state {
                            return None;
                        }
                        fitted = fitted.to_two_state();
                    }
                    let words = AssocKey::extract_words(&fitted, kw);
                    if *signed {
                        Some(AssocKey::from_signed_words(kw, words))
                    } else {
                        Some(AssocKey::from_unsigned_words(words))
                    }
                }
                _ => self.eval_assoc_key(storage, index),
            };
        }
        self.eval_assoc_key(storage, index)
    }

    fn class_key_two_state(&self, name: &str) -> bool {
        let (mut class, member) = if let Some((c, m)) = name.rsplit_once("::") {
            (Some(c.split('#').next().unwrap_or(c)), m)
        } else if let Some((h, m)) = name.split_once('#') {
            (
                h.parse::<usize>()
                    .ok()
                    .and_then(|id| self.heap.get(id))
                    .and_then(Option::as_deref)
                    .map(|o| o.class_name.as_str()),
                m,
            )
        } else {
            (
                self.class_context_stack.last().and_then(|c| c.as_deref()),
                name,
            )
        };
        while let Some(cd) = class.and_then(|c| self.module.classes.get(c)) {
            if let Some(dt) = cd.assoc_key_decl_types.get(member) {
                return super::elaborate::is_type_two_state_resolved(
                    dt,
                    &self.module.typedef_types,
                );
            }
            class = cd.extends.as_deref();
        }
        false
    }

    /// IEEE 1800-2023 §§7.8.4, 7.8.6: test validity after assignment
    /// conversion. Truncation can discard unknowns even for four-state keys.
    pub(super) fn convert_unknown_index(&self, name: &str, val: &Value) -> Option<Value> {
        use crate::compiler::elaborate::{Dim, KeyKind};
        let (width, signed, two_state) = match self.declared_dim(name) {
            Some(Dim::Assoc(KeyKind::Integral {
                width,
                signed,
                two_state,
            })) => (*width, *signed, *two_state),
            _ => {
                let (width, signed) = self.assoc_index_width_for(name)?;
                let two_state = self.module.assoc_two_state_keys.contains(name)
                    || self.class_key_two_state(name);
                (width, signed, two_state)
            }
        };
        let mut fitted = val.resize_for_assign(width.max(1));
        fitted.is_signed = signed;
        if two_state {
            Some(fitted.to_two_state())
        } else {
            (!fitted.has_xz()).then_some(fitted)
        }
    }

    /// Convert an already-evaluated index [`Value`] into a typed [`AssocKey`].
    /// Returns `None` if an integral key still contains X/Z after conversion.
    pub(super) fn assoc_key_from_val(&self, name: &str, val: &Value) -> Option<AssocKey> {
        if self.is_string_keyed_array(name) {
            return Some(AssocKey::Str(val.to_sv_string()));
        }
        let converted;
        let val = if val.has_xz() {
            converted = self.convert_unknown_index(name, val)?;
            &converted
        } else {
            val
        };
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

    /// Parse a top-level class instance collection name (`<handle>#<member>`,
    /// excluding nested `[` / `.` sub-elements and `::` statics) into
    /// `(handle, coll_slot)` when the instance's `ClassLayout` assigns it a slot.
    #[inline]
    pub(super) fn parse_class_coll_slot(&self, name: &str) -> Option<(usize, u16)> {
        if !name.as_bytes().contains(&b'#') {
            return None;
        }
        let (h_str, member) = name.split_once('#')?;
        if member
            .as_bytes()
            .iter()
            .any(|&b| b == b'[' || b == b'.')
        {
            return None;
        }
        let handle = h_str.parse::<usize>().ok()?;
        let inst = self.heap.get(handle)?.as_deref()?;
        let slot = inst.layout.as_deref()?.coll_slot_of(member)?;
        Some((handle, slot))
    }

    /// Resolve `<handle>#<rel_path>` to `(handle, rel_path)` where `rel_path`
    /// is a struct/aggregate-nested collection stored in the instance's
    /// per-object `extra` map (e.g. `st.a`, `st.in.q`, `aa[k].q`). Fast exit
    /// for designs with no nested collections or no `#`.
    #[inline]
    pub(super) fn parse_class_extra_coll<'a>(&self, name: &'a str) -> Option<(usize, &'a str)> {
        if !self.has_extra_class_colls || !name.as_bytes().contains(&b'#') {
            return None;
        }
        let (h_str, rel) = name.split_once('#')?;
        let handle = h_str.parse::<usize>().ok()?;
        let inst = self.heap.get(handle)?.as_deref()?;
        // A materialized extra collection (or a plain non-row owned member).
        if inst.extra_coll(rel).is_some() {
            return Some((handle, rel));
        }
        // An as-yet-unmaterialized element ROW of a per-object dynamic-of-assoc
        // or fixed-of-collection parent (`{h}#st.d[0]`, `{h}#dd[0]`,
        // `{h}#signedarr[0]`): the row lives in `extra` once written, but
        // reads/index-checking call here before any write, so recognize it
        // from the parent metadata.
        if Self::extra_dyn_assoc_row_parent(inst, rel).is_some()
            || inst.coll_tail_at(rel).is_some()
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
        if !self.has_extra_class_colls || !name.as_bytes().contains(&b'#') || !name.ends_with(']') {
            return false;
        }
        let Some((h_str, rel)) = name.split_once('#') else {
            return false;
        };
        let Ok(handle) = h_str.parse::<usize>() else {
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
        let (handle, rel) = self.parse_class_extra_coll(name)?;
        let (elem_width, max_size, is_signed, is_queue) =
            self.heap[handle].as_deref()?.extra_seq_meta(rel)?;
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

    /// Parse `<handle>#<rel>[<idx>]` for a struct/aggregate-nested 1-D sequence
    /// whose cells live in the per-object `Seq` (only when `rows_external` is
    /// false — nested-dynamic and unpacked-struct-element sequences keep their
    /// element rows/leaves in the global tables).
    #[inline]
    pub(super) fn parse_class_extra_seq_elem<'a>(
        &self,
        name: &'a str,
    ) -> Option<(usize, &'a str, i64, u32)> {
        if !name.ends_with(']') || !name.as_bytes().contains(&b'#') {
            return None;
        }
        let open = name.rfind('[')?;
        let idx_str = &name[open + 1..name.len() - 1];
        if idx_str.is_empty() || !idx_str.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let idx = idx_str.parse::<i64>().ok()?;
        if idx < 0 {
            return None;
        }
        let (handle, rel) = self.parse_class_extra_coll(&name[..open])?;
        let elem_width = self.heap[handle].as_deref()?.extra_seq_elem_meta(rel)?;
        Some((handle, rel, idx, elem_width))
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

    #[inline]
    pub(super) fn slotted_assoc_info(&self, name: &str) -> Option<bool> {
        self.parse_class_assoc_slot(name).map(|(_, _, s)| s)
    }

    /// Drop-in replacement for `self.module.associative_arrays.contains_key(name)`
    /// that also recognizes slotted per-object class associative arrays without
    /// registering them in `module.associative_arrays`.
    #[inline]
    pub(super) fn has_assoc_entry(&self, name: &str) -> bool {
        self.module.associative_arrays.contains_key(name)
            || self.slotted_assoc_info(name).is_some()
            || (self.has_extra_class_colls
                && self.parse_owned_class_rel(name).is_some_and(|(h, rel)| {
                    self.heap[h]
                        .as_deref()
                        .is_some_and(|i| i.extra_assoc_meta(rel).is_some())
                }))
    }

    /// Drop-in replacement for `self.module.associative_arrays.get(name).copied()`
    /// that also recognizes slotted per-object class associative arrays and
    /// struct/aggregate-nested associative members.
    #[inline]
    pub(super) fn assoc_string_keyed_opt(&self, name: &str) -> Option<bool> {
        self.module
            .associative_arrays
            .get(name)
            .copied()
            .or_else(|| self.slotted_assoc_info(name))
            .or_else(|| {
                self.parse_class_extra_coll(name).and_then(|(h, rel)| {
                    self.heap[h]
                        .as_deref()?
                        .extra_assoc_meta(rel)
                        .map(|(_, string_key, _, _)| string_key)
                })
            })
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
        if let Some((h, slot, _)) = self.parse_class_assoc_slot(name) {
            return self.heap[h].as_deref()?.assoc_coll(slot);
        }
        if let Some((h, rel)) = self.parse_class_extra_coll(name) {
            return match &self.heap[h].as_deref()?.extra_coll(rel)?.data {
                ObjectCollection::Assoc(t) => Some(t),
                _ => None,
            };
        }
        self.assoc_tables.get(name)
    }

    #[inline]
    pub(super) fn assoc_table_mut(&mut self, name: &str) -> Option<&mut AssocTable> {
        if let Some((h, slot, _)) = self.parse_class_assoc_slot(name) {
            return self.heap[h].as_deref_mut()?.assoc_coll_mut(slot);
        }
        if let Some((h, rel)) = self.parse_class_extra_coll(name) {
            return match &mut self.heap[h].as_deref_mut()?.extra_coll_mut(rel)?.data {
                ObjectCollection::Assoc(t) => Some(t),
                _ => None,
            };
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
        class_metadata!(self.assoc_tables, entry(name.to_string())).or_default()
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
        class_metadata!(self.assoc_tables, insert(name, table));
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

    /// Parse `<handle>#<member>[<idx>]` for a slotted class 1-D sequence or fixed array.
    #[inline]
    pub(super) fn parse_class_seq_or_fixed_elem(
        &self,
        name: &str,
    ) -> Option<(usize, u16, bool, i64, i64, i64, u32)> {
        if !name.ends_with(']') || !name.as_bytes().contains(&b'#') {
            return None;
        }
        let open = name.find('[')?;
        let base = &name[..open];
        let idx_str = &name[open + 1..name.len() - 1];
        if idx_str.is_empty()
            || idx_str
                .as_bytes()
                .iter()
                .any(|&b| b == b'[' || b == b']' || b == b'.')
        {
            return None;
        }
        let idx = idx_str.parse::<i64>().ok()?;
        let (handle, slot) = self.parse_class_coll_slot(base)?;
        let def = &self.heap[handle].as_deref()?.layout.as_deref()?.coll_slots[slot as usize];
        match def.kind {
            CollSlotKind::Queue { elem_width, .. } | CollSlotKind::DynArray { elem_width, .. } => {
                if idx >= 0 {
                    Some((handle, slot, false, 0, i64::MAX, idx, elem_width))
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
                    Some((handle, slot, true, lo, hi, idx, elem_width))
                } else {
                    None
                }
            }
            CollSlotKind::Assoc { .. } => None,
        }
    }

    /// Drop-in replacement for `self.module.queue_vars.contains(name)`.
    #[inline]
    pub(super) fn has_queue_var(&self, name: &str) -> bool {
        self.module.queue_vars.contains(name)
            || self
                .parse_class_seq_slot(name)
                .is_some_and(|(_, _, _, _, _, is_q)| is_q)
            || self
                .parse_class_extra_seq(name)
                .is_some_and(|(_, _, _, _, _, is_q)| is_q)
    }

    /// Drop-in replacement for `self.module.dynamic_arrays.contains(name)`.
    #[inline]
    pub(super) fn has_dynamic_array(&self, name: &str) -> bool {
        self.module.dynamic_arrays.contains(name)
            || self.parse_class_seq_slot(name).is_some()
            || self.parse_class_extra_seq(name).is_some()
    }

    #[inline]
    pub(super) fn slotted_array_bounds(&self, name: &str) -> Option<(i64, i64, u32)> {
        let (handle, slot) = self.parse_class_coll_slot(name)?;
        let def = &self.heap[handle].as_deref()?.layout.as_deref()?.coll_slots[slot as usize];
        match def.kind {
            CollSlotKind::Queue { elem_width, .. } | CollSlotKind::DynArray { elem_width, .. } => {
                Some((0, 63, elem_width))
            }
            CollSlotKind::Fixed1D {
                lo,
                hi,
                elem_width,
                ..
            } => Some((lo, hi, elem_width)),
            CollSlotKind::Assoc { .. } => None,
        }
    }

    /// Per-object `(lo, hi, elem_width)` for a struct/aggregate-nested 1-D
    /// queue/dynamic array or 1-D fixed-outer-of-collection parent, mirroring
    /// `slotted_array_bounds`.
    #[inline]
    pub(super) fn extra_array_bounds(&self, name: &str) -> Option<(i64, i64, u32)> {
        if let Some((_, _, elem_width, _, _, _)) = self.parse_class_extra_seq(name) {
            return Some((0, 63, elem_width));
        }
        if let Some((handle, rel)) = self.parse_class_extra_coll(name)
            && let Some((dims, elem_width)) =
                self.heap[handle].as_deref()?.extra_fixed_dims(rel)
            && dims.len() == 1
        {
            return Some((dims[0].0, dims[0].1, elem_width));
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
        if !self.has_extra_class_colls {
            return None;
        }
        let (handle, rel) = self.parse_owned_class_rel(name)?;
        self.heap.get(handle)?.as_deref()?.extra_fixed_scalar_dims(rel)
    }

    /// Declared dimension ranges `(lo, hi)` preserving descending declaration
    /// order for a plain N-D fixed scalar class property.
    #[inline]
    pub(super) fn extra_fixed_scalar_decl_dims_for(&self, name: &str) -> Option<&[(i64, i64)]> {
        if !self.has_extra_class_colls {
            return None;
        }
        let (handle, rel) = self.parse_owned_class_rel(name)?;
        self.heap.get(handle)?.as_deref()?.extra_fixed_scalar_decl_dims(rel)
    }

    /// Drop-in replacement for `self.module.unpacked_decl_dims.get(name).map(Vec::as_slice)`.
    #[inline]
    pub(super) fn unpacked_decl_dims_opt(&self, name: &str) -> Option<&[(i64, i64)]> {
        self.module
            .unpacked_decl_dims
            .get(name)
            .map(|d| d.as_slice())
            .or_else(|| self.extra_fixed_scalar_decl_dims_for(name))
    }

    /// Drop-in replacement for `self.module.descending_arrays.contains(name)`.
    #[inline]
    pub(super) fn is_descending_array(&self, name: &str) -> bool {
        self.module.descending_arrays.contains(name)
            || self
                .extra_fixed_scalar_decl_dims_for(name)
                .and_then(|d| d.first())
                .is_some_and(|&(l, r)| l > r)
    }

    /// Drop-in replacement for `self.module.arrays_2d.get(name).copied()` covering
    /// both module/local arrays and per-object plain 2-D fixed scalar properties.
    #[inline]
    pub(super) fn array_2d_opt(&self, name: &str) -> Option<((i64, i64), (i64, i64), u32)> {
        if let Some(v) = self.module.arrays_2d.get(name).copied() {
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
        if let Some((dims, w)) = self.module.arrays_nd.get(name) {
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
        if let Some((d0, d1, w)) = self.module.arrays_2d.get(name).copied() {
            return Some((vec![d0, d1], w));
        }
        if let Some((dims, w)) = self.module.arrays_nd.get(name) {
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
        self.has_array_2d(name) || self.has_array_nd(name)
    }

    #[inline]
    pub(super) fn has_any_arrays_2d(&self) -> bool {
        !self.module.arrays_2d.is_empty() || self.has_extra_class_colls
    }

    #[inline]
    pub(super) fn has_any_arrays_2d_or_nd(&self) -> bool {
        !self.module.arrays_2d.is_empty()
            || !self.module.arrays_nd.is_empty()
            || self.has_extra_class_colls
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
        if !self.has_extra_class_colls || !name.ends_with(']') {
            return None;
        }
        let (handle, rest) = self.parse_owned_class_rel(name)?;
        let open = rest.find('[')?;
        let rel = &rest[..open];
        let ec = self.heap.get(handle)?.as_deref()?.extra_fixed_scalar(rel)?;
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
        Some((handle, rel, indices, ec.elem_width))
    }

    /// Parse `<handle>#<rel>` or `<handle>#<rel>[i0]...` (with fewer than
    /// `fixed_dims.len()` indices) for prefix enumeration on `FixedScalar`.
    pub(super) fn parse_class_extra_fixed_scalar_prefix<'a>(
        &self,
        base: &'a str,
    ) -> Option<(usize, &'a str, Vec<i64>)> {
        if !self.has_extra_class_colls {
            return None;
        }
        let (handle, rest) = self.parse_owned_class_rel(base)?;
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
        self.module.arrays.contains_key(name)
            || self.slotted_array_bounds(name).is_some()
            || self.extra_array_bounds(name).is_some()
    }

    /// Whether `name` is a FIXED-size 1-D unpacked array (compile-time known
    /// bounds), as opposed to a resizable queue / dynamic array (separately
    /// `has_dynamic_array`) or a 2-D/ND collection. A fixed array cannot grow
    /// or absorb a streaming remainder, so it is never a "flexible" stream
    /// target — its width must count toward the fixed-target total.
    #[inline]
    pub(super) fn is_fixed_1d_array(&self, name: &str) -> bool {
        (self.module.arrays.contains_key(name) || self.slotted_array_bounds(name).is_some())
            && !self.has_dynamic_array(name)
    }

    /// Drop-in replacement for `self.module.arrays.get(name).copied()`.
    #[inline]
    pub(super) fn array_bounds_opt(&self, name: &str) -> Option<(i64, i64, u32)> {
        self.module
            .arrays
            .get(name)
            .copied()
            .or_else(|| self.slotted_array_bounds(name))
            .or_else(|| self.extra_array_bounds(name))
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
        if !name.as_bytes().contains(&b'#') {
            return self.signals.get(name);
        }
        if let Some((handle, slot, is_fixed, lo, _, idx, _)) =
            self.parse_class_seq_or_fixed_elem(name)
        {
            let inst = self.heap[handle].as_deref()?;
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
        if let Some((handle, rel, idx, _)) = self.parse_class_extra_seq_elem(name) {
            return self.heap[handle]
                .as_deref()?
                .extra_seq_coll(rel)?
                .get(idx as usize);
        }
        if let Some((handle, rel, indices, _)) = self.parse_class_extra_fixed_scalar_elem(name) {
            return self
                .heap
                .get(handle)?
                .as_deref()?
                .extra_fixed_scalar(rel)?
                .fixed_scalar_get(&indices);
        }
        self.signals.get(name)
    }

    #[inline]
    pub(super) fn sig_get_mut(&mut self, name: &str) -> Option<&mut Value> {
        if !name.as_bytes().contains(&b'#') {
            return self.signals.get_mut(name);
        }
        if let Some((handle, slot, is_fixed, lo, hi, idx, _)) =
            self.parse_class_seq_or_fixed_elem(name)
        {
            let inst = self.heap[handle].as_deref_mut()?;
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
        if let Some((handle, rel, idx, _)) = self.parse_class_extra_seq_elem(name) {
            return self.heap[handle]
                .as_deref_mut()?
                .extra_seq_coll_mut(rel)?
                .get_mut(idx as usize);
        }
        if let Some((handle, rel, indices, _)) = self.parse_class_extra_fixed_scalar_elem(name) {
            return self
                .heap
                .get_mut(handle)?
                .as_deref_mut()?
                .extra_fixed_scalar_mut(rel)?
                .fixed_scalar_get_mut(&indices);
        }
        self.signals.get_mut(name)
    }

    #[inline]
    pub(super) fn sig_insert(&mut self, name: String, val: Value) -> Option<Value> {
        if self.has_static_class_arrays
            && let Some(scope_end) = name.rfind("::")
            && let Some(index_start) = name[scope_end..].find('[')
        {
            let base = &name[..scope_end + index_start];
            let proxy = format!("{STATIC_PROXY_PREFIX}{base}");
            if let Some(&id) = self.signal_name_to_id.get(proxy.as_str())
                && self.signals.get(&name) != Some(&val)
            {
                self.mark_proxy_dirty(id);
            }
        }
        if !name.as_bytes().contains(&b'#') {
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
                // A hidden member (`Base::p`) wakes the waiters on `p`.
                note_store_write(name_key(member.rsplit("::").next().unwrap_or(member)));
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
            note_store_write(name_key(rel.rsplit("::").next().unwrap_or(rel)));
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
        if !name.as_bytes().contains(&b'#') {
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
        if !name.as_bytes().contains(&b'#') {
            return self.signals.contains_key(name);
        }
        if self.parse_class_seq_size(name).is_some() {
            return true;
        }
        if self.parse_class_extra_seq_size(name).is_some() {
            return true;
        }
        if let Some((handle, slot, is_fixed, _, _, idx, _)) =
            self.parse_class_seq_or_fixed_elem(name)
        {
            if is_fixed {
                return true;
            }
            return self.heap[handle]
                .as_deref()
                .is_some_and(|i| (idx as usize) < i.seq_len(slot));
        }
        if let Some((handle, rel, idx, _)) = self.parse_class_extra_seq_elem(name) {
            return self.heap[handle]
                .as_deref()
                .is_some_and(|i| (idx as usize) < i.extra_seq_len(rel));
        }
        if let Some((handle, rel, indices, _)) = self.parse_class_extra_fixed_scalar_elem(name) {
            return self
                .heap
                .get(handle)
                .and_then(|o| o.as_deref())
                .and_then(|i| i.extra_fixed_scalar(rel))
                .is_some_and(|ec| ec.fixed_scalar_contains(&indices));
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
        // §7.8.5: an element of an array keyed by an unpacked struct is named
        // by the key's spelling, which only the declared key type reads back.
        if let Some(dt) = self.assoc_struct_key_type(name) {
            return self.struct_key_from_canon(&dt, canon);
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

    /// §7.8, §7.9: a write of a whole unpacked struct to `elem`, or to
    /// anything below an element of an associative array (`aa[k].in`,
    /// `aa[k].arr[1]`, `aa[k][j]`), makes each enclosing element `base[key]`
    /// of an associative array an entry of that array, as a member write does
    /// ([`Self::init_assoc_struct_elem_defaults`]). Once a table holds an
    /// entry, `num()`, `foreach`, `exists()` and the traversal methods read
    /// the table and not the element leaves, so an element written whole and
    /// left off the table was lost. The element writers that every
    /// whole-struct write ends in call this after they write the leaves: a
    /// copy from another struct ([`Self::copy_unpacked_struct`]), a value
    /// spread over the leaves ([`Self::spread_into_unpacked_struct`]) and an
    /// assignment pattern ([`Self::assign_pattern_into_struct`]). The walk
    /// runs from the root out, so an outer entry exists before the row under
    /// it is asked whether it is an associative array; a name with no
    /// associative element is left alone.
    pub(super) fn mark_assoc_struct_entry(&mut self, elem: &str) {
        if !elem.ends_with(']') && !elem.contains("].") {
            return;
        }
        let mut open = 0;
        while let Some(i) = elem[open..].find('[').map(|p| open + p) {
            let Some(j) = elem[i..].find(']').map(|p| i + p) else {
                return;
            };
            open = j + 1;
            let base = &elem[..i];
            if base.is_empty()
                || !(self.is_associative_array(base) || self.assoc_table_contains(base))
            {
                continue;
            }
            let Some(key) = self.assoc_key_from_canon(base, &elem[i + 1..j]) else {
                continue;
            };
            if self
                .assoc_table(base)
                .is_some_and(|t| t.entries.contains_key(&key))
            {
                continue;
            }
            // A write below the element (`aa[k].in = v`) leaves its other
            // members at their declared defaults (§7.2.1), as a member write
            // does.
            if elem.as_bytes().get(j + 1) == Some(&b'.')
                && let Some(su) = self.queue_elem_struct(base)
            {
                let base = base.to_string();
                self.init_assoc_struct_elem_defaults(&base, key, &elem[..=j], &su);
            } else {
                self.assoc_mark_compound(base, key, elem[..=j].to_string());
            }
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
            if self.has_extra_class_colls
                && let Some((h, rel)) = self.parse_owned_class_rel(prefix)
                && let Some(inst) = self.heap[h].as_deref_mut()
            {
                let rel_brk = Self::name_with_suffix(rel, "[");
                let rel_dot = Self::name_with_suffix(rel, ".");
                inst.extra_retain(|k| {
                    k == rel || k.starts_with(&rel_brk) || k.starts_with(&rel_dot)
                });
            }
            self.release_owned_collection_rows(owner, |k| {
                k == prefix || k.starts_with(&brk) || k.starts_with(&dot)
            });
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
            self.touch_queue(name);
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
        let changed = removed.is_some() || had_signal || had_nested;
        if changed {
            self.touch_queue(name);
        }
        changed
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
        // Wake implicit readers of num(), exists() and element values only
        // when the delete removes entries. Empty deletes must settle.
        if self.assoc_table(name).is_some_and(|t| !t.entries.is_empty()) {
            self.touch_queue(name);
        }
        let compound_prefixes: Vec<String> = if let Some(table) = self.assoc_table_mut(name) {
            let old = std::mem::take(&mut table.entries);
            if clear_default {
                table.evaluated_default = None;
                table.compound_default = None;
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
            class_metadata!(self.module.assoc_defaults, remove(name));
            class_metadata!(self.class_assoc_defaults, remove(name));
        }
        if let Some(owner) = super::heap_gc::StorageOwner::of(name) {
            if self.has_extra_class_colls
                && let Some((h, rel)) = self.parse_owned_class_rel(name)
                && let Some(inst) = self.heap[h].as_deref_mut()
            {
                let rel_brk = Self::name_with_suffix(rel, "[");
                let rel_dot = Self::name_with_suffix(rel, ".");
                inst.extra_retain(|k| k.starts_with(&rel_brk) || k.starts_with(&rel_dot));
            }
            self.release_owned_collection_rows(owner, |k| k.starts_with(&prefix));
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
                                ExprKind::MemberAccess(Box::new(MemberAccessData {
                                    expr: Box::new(var.clone()),
                                    member: decl.name.clone(),
                                    scoped: false,
                                })),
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
            class_metadata!(self.string_signals, insert(sk.clone()));
        }
        if !already_exists {
            let seeds = self.struct_return_leaf_seeds(elem_prefix, su);
            self.ensure_compound_default(base);
            if let Some(defaults) = self.assoc_table(base).and_then(|t| t.compound_default.clone()) {
                for (suffix, value) in *defaults {
                    let leaf = format!("{elem_prefix}{suffix}");
                    if self.signals.get(&leaf).is_none() {
                        self.signals.insert(leaf, value);
                    }
                }
            }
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
                // §7.8.1: an element of a row of a multidimensional array
                // (`aa[i][j]`), a row the expression does not name: its
                // table is the element's name up to the last select.
                elem.strip_suffix(']')
                    .and_then(|e| e.rsplit_once('['))
                    .filter(|(base, _)| {
                        self.is_associative_array(base) && !self.is_associative_array(&elem)
                    })
                    .and_then(|(base, canon)| {
                        Some((base.to_string(), self.assoc_key_from_canon(base, canon)?))
                    })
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
        let ids = class_metadata!(self.queue_elem_ids, entry(qname.to_string()))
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
        let Some(ids) = class_metadata!(self.queue_elem_ids, remove(qname)) else {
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
