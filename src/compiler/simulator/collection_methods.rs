//! Simulator collection methods.

use super::aggregate_assignments::PushedRow;
use super::*;

// §7.9: the backing store can omit leading zeros in a hexadecimal
// numeric key. Compare significant digits before comparing their values.
fn wide_key_order(a: &str, b: &str) -> std::cmp::Ordering {
    let a = a.trim_start_matches('0');
    let b = b.trim_start_matches('0');
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

/// Names the staged copy of a struct formal's queue or dynamic array member
/// between the callee's return and the copy back (`stage_queue_param`).
const STRUCT_MEMBER_WB: &str = "@wbs#";
use crate::compiler::packed_assignment_pattern_plan::PatternTypeResolver;
#[allow(unused_imports)]
use crate::{log_eprintln as eprintln, log_println as println};

/// How an element of an aggregate comparison is tested (§11.4.5,
/// §11.4.6). `Logical` is `==`/`!=`: x where an x/z bit leaves the relation
/// open. `Case` is `===`/`!==`: the 4-state bits match exactly, never x.
/// `Wildcard` is `==?`/`!=?`: x/z bits of the right operand match anything,
/// x/z bits of the left one leave the relation open.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum PatternCmpMode {
    Logical,
    Case,
    Wildcard,
}

impl PatternCmpMode {
    /// The mode of an equality operator and whether it asks for equality
    /// (`==`, `===`, `==?`) rather than inequality; `None` for any other
    /// operator.
    pub(super) fn of(op: BinaryOp) -> Option<(Self, bool)> {
        Some(match op {
            BinaryOp::Eq => (Self::Logical, true),
            BinaryOp::Neq => (Self::Logical, false),
            BinaryOp::CaseEq => (Self::Case, true),
            BinaryOp::CaseNeq => (Self::Case, false),
            BinaryOp::WildcardEq => (Self::Wildcard, true),
            BinaryOp::WildcardNeq => (Self::Wildcard, false),
            _ => return None,
        })
    }

    /// The 1-bit equality of the integral pair `a`, `b` under this mode.
    pub(super) fn eq(self, a: &Value, b: &Value) -> Value {
        match self {
            Self::Logical => a.is_equal(b),
            Self::Case => a.case_eq(b),
            Self::Wildcard => a.wildcard_eq(b),
        }
    }
}

/// An associative array's index type, for `item.index` (§7.12.4) and
/// `_index` locator results (§7.12.1).
#[derive(Clone, Copy)]
pub(super) enum AssocKeyTy {
    Str,
    Int { width: u32, signed: bool },
}

impl AssocKeyTy {
    /// Stored key `k` as a value of this type.
    pub(super) fn value(self, k: &str) -> Value {
        if let AssocKeyTy::Int { width, signed } = self
            && width > 64
        {
            // Keyed by hex digits (`assoc_key_str`).
            let mut v = Value::from_str_radix(k, 16, width);
            v.is_signed = signed;
            return v;
        }
        match (self, k.parse::<i128>()) {
            (AssocKeyTy::Int { width, signed }, Ok(n)) => {
                let mut v = Value::from_u64(n as u64, width.clamp(1, 64));
                v.is_signed = signed;
                v
            }
            _ => Simulator::name_key_value(k),
        }
    }
}

/// An `int` array index (§7.12.1, §7.12.4).
fn int_index_i64(i: i64) -> Value {
    let mut v = Value::from_u64((i as u64) & 0xFFFF_FFFF, 32);
    v.is_signed = true;
    v
}

/// The select of a picked element: its stored key, or its index.
pub(super) enum Sel<'a> {
    Key(&'a str),
    Idx(i64),
}

impl std::fmt::Display for Sel<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Sel::Key(k) => f.write_str(k),
            Sel::Idx(p) => write!(f, "{}", p),
        }
    }
}

/// The elements a locator method picked (§7.12.1): positions in the
/// array's index order, or in the key list of an associative array.
pub(super) struct LocatorPicks {
    assoc: Option<(Arc<Vec<String>>, AssocKeyTy)>,
    fixed: Option<(i64, i64, bool)>,
    picks: Vec<usize>,
}

impl LocatorPicks {
    pub(super) fn len(&self) -> usize {
        self.picks.len()
    }

    #[inline]
    fn idx_at(&self, pos: usize) -> i64 {
        match self.fixed {
            Some((_lo, hi, true)) => hi - pos as i64,
            Some((lo, _hi, false)) => lo + pos as i64,
            None => pos as i64,
        }
    }

    pub(super) fn sel(&self, i: usize) -> Sel<'_> {
        let p = self.picks[i];
        match &self.assoc {
            Some((k, _)) => Sel::Key(&k[p]),
            None => Sel::Idx(self.idx_at(p)),
        }
    }

    /// The `_index` result for pick `i`.
    pub(super) fn index_value(&self, i: usize) -> Value {
        let p = self.picks[i];
        match &self.assoc {
            Some((k, ty)) => ty.value(&k[p]),
            None => int_index_i64(self.idx_at(p)),
        }
    }
}

/// §7.12.1, §7.12.2: the ordering keys of `sort`/`rsort`, `min`/`max` and
/// `unique`, one per element: each value (the element, or its `with`
/// expression) compared as its type compares it, at its full width, signed
/// or unsigned, a `real` as a real, or a `string` lexicographically.
/// An x/z bit counts as 0 for total ordering (`min`/`max`/`sort`/`rsort`).
pub(super) enum OrderKeys {
    /// Every value fits 128 bits: the value mapped to an order-preserving
    /// unsigned integer.
    Narrow(Vec<u128>),
    /// Wider values: the words of the mapped value, most significant first.
    Wide(Vec<Box<[u64]>>),
    /// String values: byte slices in lexicographical order (§11.4.8).
    Str(Vec<Vec<u8>>),
}

impl OrderKeys {
    pub(super) fn of(vals: &[Value]) -> OrderKeys {
        Self::of_typed(vals, false)
    }

    pub(super) fn of_typed(vals: &[Value], is_str: bool) -> OrderKeys {
        if is_str {
            return OrderKeys::Str(vals.iter().map(|v| v.sv_string_bytes()).collect());
        }
        if vals.iter().any(|v| v.is_real) {
            // IEEE 754 total order of the real value.
            return OrderKeys::Narrow(
                vals.iter()
                    .map(|v| {
                        let b = v.to_f64().to_bits();
                        (if b >> 63 == 1 { !b } else { b | 1 << 63 }) as u128
                    })
                    .collect(),
            );
        }
        let w = vals.iter().map(|v| v.width).max().unwrap_or(0);
        if w <= 128 {
            return OrderKeys::Narrow(vals.iter().map(Self::narrow).collect());
        }
        let n = w.div_ceil(64) as usize;
        OrderKeys::Wide(vals.iter().map(|v| Self::wide(v, n)).collect())
    }

    pub(super) fn narrow(v: &Value) -> u128 {
        let w = v.width.min(128);
        let mut raw = v.to_u128();
        if w < 128 {
            raw &= (1u128 << w) - 1;
        }
        if !v.is_signed {
            return raw;
        }
        if w > 0 && w < 128 && (raw >> (w - 1)) & 1 == 1 {
            raw |= !0u128 << w;
        }
        raw ^ (1u128 << 127)
    }

    fn wide(v: &Value, n: usize) -> Box<[u64]> {
        let mut words = vec![0u64; n];
        let width = v.width as usize;
        if !v.words_if_clean(&mut words) {
            for (k, slot) in words.iter_mut().enumerate() {
                let lo = k * 64;
                if lo >= width {
                    break;
                }
                *slot = v.range_select((lo + 63).min(width - 1), lo).to_u128() as u64;
            }
        }
        if v.is_signed {
            if width > 0 && (words[(width - 1) / 64] >> ((width - 1) % 64)) & 1 == 1 {
                for bit in width..n * 64 {
                    words[bit / 64] |= 1 << (bit % 64);
                }
            }
            words[n - 1] ^= 1 << 63;
        }
        words.reverse();
        words.into_boxed_slice()
    }

    pub(super) fn cmp(&self, i: usize, j: usize) -> std::cmp::Ordering {
        match self {
            OrderKeys::Narrow(k) => k[i].cmp(&k[j]),
            OrderKeys::Wide(k) => k[i].cmp(&k[j]),
            OrderKeys::Str(k) => k[i].cmp(&k[j]),
        }
    }

    /// The positions whose value has not occurred before (`unique`),
    /// preserving 4-state X/Z distinction (`===` semantics, §7.12.1).
    pub(super) fn first_of_each_4state(vals: &[Value], is_str: bool) -> Vec<usize> {
        if is_str {
            let mut seen: HashSet<Vec<u8>> = HashSet::default();
            return (0..vals.len())
                .filter(|&i| seen.insert(vals[i].sv_string_bytes()))
                .collect();
        }
        if vals.iter().any(|v| v.is_real) {
            let mut seen: HashSet<u64> = HashSet::default();
            return (0..vals.len())
                .filter(|&i| seen.insert(vals[i].to_f64().to_bits()))
                .collect();
        }
        let max_w = vals.iter().map(|v| v.width).max().unwrap_or(0);
        if max_w <= 64 && vals.iter().all(|v| !v.has_xz()) {
            let mut seen: HashSet<u128> = HashSet::default();
            return (0..vals.len())
                .filter(|&i| seen.insert(Self::narrow(&vals[i])))
                .collect();
        }
        let mut picked: Vec<usize> = Vec::new();
        for i in 0..vals.len() {
            let vi = &vals[i];
            if !picked.iter().any(|&p| vals[p].case_eq(vi).is_true()) {
                picked.push(i);
            }
        }
        picked
    }
}

impl Simulator {
    /// §7.10.5: an insertion into a full bounded queue discards the old
    /// tail unless it appends, in which case the new element is discarded.
    fn insert_queue_elem(&mut self, name: &str, mut index: u64, mut size: u64, arg: &Expression) {
        // §7.10.2, §13.5.1: a row popped by the argument leaves its queue
        // first, which can be this one (`qq.push_back(qq.pop_front())`).
        let popped = if self.has_coll_rows && matches!(arg.kind, ExprKind::Call(_)) {
            self.pop_pushed_row(name, arg)
        } else {
            None
        };
        if popped.is_some() {
            let now = self.get_queue_size(name);
            if index == size {
                index = now;
            }
            size = now;
        }
        let full = self
            .queue_max_size_for(name)
            .is_some_and(|max| size >= u64::from(max));
        if index > size {
            return;
        }
        if full && index == size {
            if popped.is_some() {
                // The pop has run; a full queue takes no element.
            } else if matches!(
                self.unpacked_pattern(arg).kind,
                ExprKind::AssignmentPattern(_) | ExprKind::Concatenation(_)
            ) {
                self.eval_row_value_for_effects(arg);
            } else {
                let _ = self.queue_eval_arg(name, arg);
            }
        } else {
            let end = size - u64::from(full);
            // §13.5.1 / §7.10.2: the scalar input to insert/push_front is
            // evaluated before the queue changes (for all scalar types incl.
            // `string`, `real`, handles, integrals), so `sq.push_front(sq[1])`
            // captures the pre-shift value.
            let saved = if popped.is_none()
                && index < end
                && !matches!(arg.kind, ExprKind::Number(_) | ExprKind::StringLiteral(_))
                && !crate::compiler::packed_assignment_pattern_plan::has_pattern(arg)
                && self.queue_elem_struct(name).is_none()
                && (!self.has_coll_rows
                    || self
                        .coll_shape_at(name)
                        .is_none_or(|(shape, depth)| depth + 1 == shape.dims.len()))
            {
                let value = self.queue_eval_arg(name, arg);
                Some(Self::fit_queue_elem_to(self.integral_queue_elem(name), value))
            } else {
                None
            };
            let slot = Self::name_with_index(name, index as i64);
            // §13.5.1: so is a row. One of this queue's own rows moves up
            // with the others; the row a full queue drops is held aside.
            let mut row = if popped.is_some() {
                popped
            } else if saved.is_none() && self.has_coll_rows {
                let named = self.pushed_row_source(&slot, arg);
                if named.is_none() && index < end {
                    self.hold_struct_row(&slot, arg)
                        .map(PushedRow::Collection)
                        .or_else(|| self.pushed_row_literal(&slot, arg))
                } else {
                    named
                }
            } else {
                None
            };
            if index < end
                && let Some(PushedRow::Collection(src)) = &mut row
                && let Some(rest) = src.strip_prefix(name).and_then(|r| r.strip_prefix('['))
                && let Some((k, below)) = rest.split_once(']')
                && let Ok(k) = k.parse::<u64>()
                && k >= index
            {
                *src = if k < end {
                    format!("{name}[{}]{below}", k + 1)
                } else {
                    self.hold_dropped_row(src)
                };
            }
            let grow_extra = !full
                && self.parse_class_extra_seq(name).is_some_and(|(h, rel, ew, ..)| {
                    if self.extra_seq_rows_external(h, rel) {
                        if let Some(inst) = self.heap[h].as_deref_mut() {
                            let seq = inst.extra_seq_coll_or_default(rel);
                            if seq.len() <= size as usize {
                                seq.resize(size as usize + 1, Value::zero(ew.max(1)));
                            }
                        }
                        true
                    } else {
                        false
                    }
                });
            if index < end && (full || !self.queue_shift_fast(name, index, end, true)) {
                for i in (index..end).rev() {
                    self.queue_move_elem(name, i, i + 1);
                }
            }
            // The last row moved to an index no row had.
            if index < end && !full && self.has_coll_rows {
                self.register_new_row(&Self::name_with_index(name, end as i64));
            }
            if let Some(value) = saved {
                self.set_signal_value_by_name(&slot, value);
            } else if let Some(row) = row {
                self.store_pushed_row(&slot, row);
            } else {
                self.queue_store_elem(name, &slot, arg);
            }
            if self.queue_elem_ids.contains_key(name) {
                let final_len = if full { size } else { size + 1 };
                self.qref_track_insert(name, index as usize, final_len as usize);
            }
            if grow_extra {
                return;
            }
        }
        self.set_queue_size(name, size + 1);
    }

    /// Run `arg`, a pop of a queue of arrays pushed into the queue of arrays
    /// `name`, and give the row it removed. `None`, with nothing evaluated,
    /// for any other argument.
    fn pop_pushed_row(&mut self, name: &str, arg: &Expression) -> Option<PushedRow> {
        let row_kind = |sim: &Self, coll: &str| {
            sim.coll_shape_at(coll)
                .and_then(|(shape, depth)| shape.dims.get(depth + 1))
                .map(|d| matches!(d, Dim::Queue | Dim::Dyn))
        };
        let to_coll_row = row_kind(self, name)?;
        let (obj, method) = self.row_queue_pop_call(arg)?;
        if !to_coll_row || !row_kind(self, &obj)? {
            let src = self.pop_row_operand(arg)?;
            let vals = (0..self.get_queue_size(&src))
                .filter_map(|j| self.get_signal_value_by_name(&format!("{src}[{j}]")))
                .collect();
            return Some(PushedRow::Elements(vals));
        }
        let n = self.get_queue_size(&obj);
        let row = if n == 0 {
            PushedRow::Elements(Vec::new())
        } else {
            let k = if method == "pop_front" { 0 } else { n - 1 };
            PushedRow::Collection(self.hold_dropped_row(&format!("{obj}[{k}]")))
        };
        self.eval_builtin_method(&obj, &method, &[]);
        Some(row)
    }

    /// Copy the row `src`, which the queue is about to drop, to a reserved
    /// store and name that store.
    fn hold_dropped_row(&mut self, src: &str) -> String {
        const HELD: &str = "__xz_held_row__";
        let bounds = self.array_bounds_opt(src).unwrap_or((0, -1, 32));
        class_metadata!(self.module.arrays, insert(HELD.to_string(), bounds));
        class_metadata!(self.module.dynamic_arrays, insert(HELD.to_string()));
        match self.queue_elem_struct(src) {
            Some(su) => class_metadata!(
                self.module.var_decl_types,
                insert(HELD.to_string(), DataType::Struct(su))
            ),
            None => class_metadata!(self.module.var_decl_types, remove(HELD)),
        };
        self.copy_whole_queue(HELD, src);
        HELD.to_string()
    }

    /// If `e` names a plain object-typed lvalue holding a live class handle,
    /// returns that handle; otherwise `None`. Used by `std::randomize(obj)`
    /// to dispatch to the object's own randomize rather than scalar-drawing
    /// into the pointer. Scalar variables are excluded even when their value
    /// happens to equal a valid handle: only a declared class-typed operand
    /// is treated as `obj.randomize()`.
    pub(super) fn plain_handle_operand(&mut self, e: &Expression) -> Option<usize> {
        let root = Self::expr_leaf_name(e)?;
        let obj_typed = self
            .module
            .var_decl_types
            .get(&root)
            .is_some_and(|dt| self.plain_class_ref(dt).is_some());
        if !obj_typed {
            return None;
        }
        let h = self.eval_expr(e).to_u64().unwrap_or(0) as usize;
        if h == 0 {
            return None;
        }
        let live = self
            .heap
            .get(h)
            .and_then(|x| x.as_ref())
            .map(|i| !i.class_name.is_empty())
            .unwrap_or(false);
        live.then_some(h)
    }

    /// Evaluate an array reduction (`sum`/`product`/`min`/`max`/`and`/`or`/`xor`)
    /// with a `with (item...)` expression, binding `item` to each element.
    /// LRM §7.12.2: in-place sort/rsort/unique on `arr` with the
    /// per-element key expression `filter` (binds `item` to each
    /// element). Mirrors `reduce_with`'s `item` plumbing.
    /// The unpacked-struct type of `e` IF it names a class-property struct
    /// (members stored in the heap). `None` for non-class-property operands
    /// (those are handled by the signal-namespace struct path).
    pub(super) fn class_prop_struct_of(
        &mut self,
        e: &Expression,
    ) -> Option<crate::ast::types::StructUnionType> {
        if self.no_class_objects()
            || !Self::receiver_prop_name(e).is_some_and(|p| self.struct_prop_name_possible(p))
        {
            return None;
        }
        let (h, p) = self.class_prop_receiver(e)?;
        let su = self.class_prop_struct(h, &p)?;
        Self::spreads_member_wise(&su).then(|| (*su).clone())
    }

    /// Declared ELEMENT width (bits) of the collection named `name`, where
    /// `name` is a collection storage key (a `<handle>#member` class property,
    /// a bare module/local name, or a static `Owner::member` key). The width
    /// is what an element STORE normalizes toward, so it is what two stored
    /// elements must be compared at: two sides of an array `==` can live in
    /// differently-sized slots (e.g. push_back'd narrow elements kept in
    /// 32-bit storage, or a value stored from a wider local) yet still hold
    /// the same logical element value. Returns `None` when the element type
    /// cannot be resolved (caller keeps the raw `Value` comparison).
    pub(super) fn coll_elem_width(&self, name: &str) -> Option<u32> {
        // Class-property collection key `<handle>#member` (drop a trailing
        // index if a full element key was passed).
        if let Some((owner, member)) = name.split_once('#') {
            if let Ok(h) = owner.parse::<usize>() {
                let base = member.split('[').next().unwrap_or(member);
                return self.class_prop_width_of(h, base);
            }
            return None;
        }
        // Bare module/local/static-owned name: `module.arrays` records the
        // element width as the 3rd tuple member.
        self.array_bounds_opt(name).map(|t| t.2)
    }

    /// One element pair of an unpacked-array comparison, compared as VALUES
    /// of the collection's declared element type under `mode`. The stored
    /// slots may differ in width/signedness (a 32-bit sign-extended
    /// push_back slot vs an 8-bit pattern slot, a value stored from an
    /// unsigned `logic [15:0]` local vs the solver-drawn signed element): the
    /// storage metadata is not part of the LRM value, so both sides are
    /// resized to the declared element width `ew` first. A `None` width
    /// compares the stored values as they are.
    pub(super) fn coll_elem_cmp(
        a: &Value,
        b: &Value,
        ew: Option<u32>,
        mode: PatternCmpMode,
    ) -> PatCmp {
        let r = match ew {
            Some(0) => return PatCmp::Equal,
            Some(w) => mode.eq(&a.resize(w), &b.resize(w)),
            None => return Self::struct_leaf_cmp(a, b, mode),
        };
        Self::pat_cmp_of(&r)
    }

    /// One member or leaf pair of an unpacked-struct comparison under
    /// `mode`. The two may be stored with different widths and flags (a
    /// function result, a pattern item): those are not part of the value.
    fn struct_leaf_cmp(a: &Value, b: &Value, mode: PatternCmpMode) -> PatCmp {
        if a == b && !a.has_unknown() {
            return PatCmp::Equal;
        }
        Self::pat_cmp_of(&mode.eq(a, b))
    }

    /// IEEE 1800-2017 §7.2 / §11.8.1: the equality operators on two
    /// dynamic-array / queue operands compare element by element (after a
    /// length check). Each operand is resolved to its storage name — a bare
    /// dyn-array formal / local, or a `<handle>#member` collection property —
    /// and every element is compared. Returns `None` when neither operand is
    /// a dynamic array / queue (caller falls through to the packed-scalar
    /// path).
    pub(super) fn compare_dyn_arrays(
        &mut self,
        left: &Expression,
        right: &Expression,
        mode: PatternCmpMode,
    ) -> Option<PatCmp> {
        let ln = self.dyn_cmp_operand_name(left)?;
        let rn = self.dyn_cmp_operand_name(right)?;
        // NO same-storage shortcut: a queue holding an x element makes
        // `q == q` x (§11.4.5), so self-comparison runs the element walk
        // like any other pair.
        let ls = self.get_queue_size(&ln);
        let rs = self.get_queue_size(&rn);
        if ls != rs {
            return Some(PatCmp::Unequal);
        }
        // Width for default values when an element is unset.
        let w = self.array_bounds_opt(&ln)
            .map(|t| t.2)
            .or_else(|| self.array_bounds_opt(&rn).map(|t| t.2))
            .unwrap_or(32);
        let ew = self
            .coll_elem_width(&ln)
            .or_else(|| self.coll_elem_width(&rn));
        if let Some(su) = self
            .queue_elem_struct(&ln)
            .or_else(|| self.queue_elem_struct(&rn))
        {
            let mut acc = PatCmp::Equal;
            for i in 0..ls {
                let lp = format!("{}[{}]", ln, i);
                let rp = format!("{}[{}]", rn, i);
                let l_leaves = self.unpacked_struct_leaf_keys(&lp, &su);
                let r_leaves = self.unpacked_struct_leaf_keys(&rp, &su);
                for ((lk, lw, _), (rk, _, _)) in l_leaves.iter().zip(r_leaves.iter()) {
                    let lv = self
                        .get_signal_value_by_name(lk)
                        .unwrap_or_else(|| Value::zero(*lw));
                    let rv = self
                        .get_signal_value_by_name(rk)
                        .unwrap_or_else(|| Value::zero(*lw));
                    acc = acc.and(Self::coll_elem_cmp(&lv, &rv, Some(*lw), mode));
                    if acc == PatCmp::Unequal {
                        return Some(PatCmp::Unequal);
                    }
                }
                acc = acc.and(self.stored_colls_cmp(&lp, &rp, &su, mode));
            }
            return Some(acc);
        }
        let mut acc = PatCmp::Equal;
        for i in 0..ls {
            let lv = self
                .get_signal_value_by_name(&format!("{}[{}]", ln, i))
                .unwrap_or_else(|| Value::zero(w));
            let rv = self
                .get_signal_value_by_name(&format!("{}[{}]", rn, i))
                .unwrap_or_else(|| Value::zero(w));
            acc = acc.and(Self::coll_elem_cmp(&lv, &rv, ew, mode));
            if acc == PatCmp::Unequal {
                break;
            }
        }
        Some(acc)
    }

    /// Resolve an expression to a dynamic-array / queue storage name, or None
    /// if it does not name a dynamic array / queue. Handles bare formals /
    /// locals (`q` registered in `dynamic_arrays`), and `<handle>#member`
    /// collection properties (via [`Self::expr_assoc_name`]).
    pub(super) fn dyn_cmp_operand_name(&mut self, e: &Expression) -> Option<String> {
        if let ExprKind::Ident(h) = &e.kind {
            // A method-local queue under its per-call storage key.
            if let [seg] = h.path.as_slice() {
                let bare = seg.name.name.as_str();
                if seg.selects.is_empty() {
                    if let Some(uq) = self.dyn_name_lookup(bare).filter(|uq| *uq != bare) {
                        if self.has_dynamic_array(uq) {
                            return Some(uq.to_string());
                        }
                    }
                }
            }
            // A bare-identifier dyn array / queue formal or local registered
            // in `dynamic_arrays`. Consult `this`-scoped members first so a
            // member name hidden by an unrelated outer bare registration
            // still resolves to its own `<handle>#member` storage.
            // `resolve_hier_name_static` of one segment is the name itself.
            let registered = if self.ident_shadowed_by_non_collection(h) {
                false
            } else {
                match h.path.as_slice() {
                    [seg] => self.has_dynamic_array(seg.name.name.as_str()),
                    _ => {
                        let n = Self::resolve_hier_name_static(h, &self.module);
                        self.has_dynamic_array(&n)
                    }
                }
            };
            if registered {
                let n = Self::resolve_hier_name_static(h, &self.module);
                if let Some(m) = self.instance_assoc_member(&n) {
                    return Some(m);
                }
                return Some(n);
            }
        }
        let an = self.expr_assoc_name(e)?;
        if self.is_associative_array(&an) {
            return None;
        }
        Some(an)
    }

    /// Resolve an expression to an ASSOCIATIVE-array storage name, or `None`
    /// if it does not name one (the caller then falls through). Mirrors
    /// [`Self::dyn_cmp_operand_name`] but for associative arrays.
    pub(super) fn assoc_cmp_operand_name(&mut self, e: &Expression) -> Option<String> {
        if let ExprKind::Ident(h) = &e.kind {
            // A method-local associative array under its per-call storage key.
            if let [seg] = h.path.as_slice()
                && seg.selects.is_empty()
                && let Some(uq) = self
                    .dyn_name_lookup(seg.name.name.as_str())
                    .filter(|uq| *uq != seg.name.name.as_str())
                && self.has_assoc_entry(uq)
            {
                return Some(uq.to_string());
            }
            // A bare-identifier associative-array formal or local/signal
            // registered in `associative_arrays`. Mirror the dyn-array path:
            // a single segment (or flattened hierarchical name) that is a
            // registered signal assoc array resolves to itself, shadowed by
            // `this`-scoped members only when it isn't a plain collection.
            // The registration test is a lookup; the shadowing probe runs
            // only for a registered name.
            let registered = match h.path.as_slice() {
                [seg] => self.has_assoc_entry(seg.name.name.as_str()),
                _ => {
                    let n = Self::resolve_hier_name_static(h, &self.module);
                    self.has_assoc_entry(&n)
                }
            } && !self.ident_shadowed_by_non_collection(h);
            if registered {
                let n = Self::resolve_hier_name_static(h, &self.module);
                if let Some(m) = self.instance_assoc_member(&n) {
                    return Some(m);
                }
                return Some(n);
            }
        }
        let an = self.expr_assoc_name(e)?;
        if !self.is_associative_array(&an) {
            return None;
        }
        Some(an)
    }

    /// IEEE 1800-2017 §7.12 / §11.4.5: the equality operators on two
    /// associative arrays compare them as order-independent sets of (key,
    /// value) pairs: same element count, then every key of the left must
    /// exist on the right with a value equal at the declared element width.
    /// Returns `None` when neither operand is an associative array (caller
    /// falls through to the packed scalar path). A class-property
    /// associative array previously fell through to the packed-scalar path
    /// and always evaluated to x.
    pub(super) fn compare_assoc_arrays(
        &mut self,
        left: &Expression,
        right: &Expression,
        mode: PatternCmpMode,
    ) -> Option<PatCmp> {
        let ln = self.assoc_cmp_operand_name(left)?;
        let rn = self.assoc_cmp_operand_name(right)?;
        let lkeys = self.assoc_key_strs(&ln);
        let rkeys = self.assoc_key_strs(&rn);
        if lkeys.len() != rkeys.len() {
            return Some(PatCmp::Unequal);
        }
        let rset: std::collections::HashSet<&String> = rkeys.iter().collect();
        let ew = self
            .coll_elem_width(&ln)
            .or_else(|| self.coll_elem_width(&rn));
        if let Some(su) = self
            .queue_elem_struct(&ln)
            .or_else(|| self.queue_elem_struct(&rn))
        {
            let mut acc = PatCmp::Equal;
            for k in &lkeys {
                if !rset.contains(k) {
                    return Some(PatCmp::Unequal);
                }
                let lp = format!("{}[{}]", ln, k);
                let rp = format!("{}[{}]", rn, k);
                let l_leaves = self.unpacked_struct_leaf_keys(&lp, &su);
                let r_leaves = self.unpacked_struct_leaf_keys(&rp, &su);
                for ((lk, lw, _), (rk, _, _)) in l_leaves.iter().zip(r_leaves.iter()) {
                    let lv = self
                        .get_signal_value_by_name(lk)
                        .unwrap_or_else(|| Value::zero(*lw));
                    let rv = self
                        .get_signal_value_by_name(rk)
                        .unwrap_or_else(|| Value::zero(*lw));
                    acc = acc.and(Self::coll_elem_cmp(&lv, &rv, Some(*lw), mode));
                    if acc == PatCmp::Unequal {
                        return Some(PatCmp::Unequal);
                    }
                }
                acc = acc.and(self.stored_colls_cmp(&lp, &rp, &su, mode));
            }
            return Some(acc);
        }
        let mut acc = PatCmp::Equal;
        for k in &lkeys {
            if !rset.contains(k) {
                return Some(PatCmp::Unequal);
            }
            let lv = self
                .assoc_get_by_canon(&ln, k)
                .unwrap_or_else(|| Value::zero(ew.unwrap_or(32)));
            let rv = self
                .assoc_get_by_canon(&rn, k)
                .unwrap_or_else(|| Value::zero(ew.unwrap_or(32)));
            acc = acc.and(Self::coll_elem_cmp(&lv, &rv, ew, mode));
            if acc == PatCmp::Unequal {
                break;
            }
        }
        Some(acc)
    }

    /// §7.4.3, §11.4.5: the equality operators on two fixed-size unpacked
    /// arrays — module-level OR class-property, accessed as bare `a`,
    /// `this.a`, or `obj.a` (`rhs_.sa == lhs.sa` in a class method's
    /// `compare`/`do_compare` is the common case) — compare element by
    /// element, left bound against left bound.
    fn compare_fixed_arrays(
        &mut self,
        left: &Expression,
        right: &Expression,
        mode: PatternCmpMode,
    ) -> Option<PatCmp> {
        let (Some((ln, llo, lhi)), Some((rn, rlo, rhi))) = (
            self.fixed_array_operand(left),
            self.fixed_array_operand(right),
        ) else {
            return None;
        };
        let lsize = (lhi - llo + 1) as usize;
        let rsize = (rhi - rlo + 1) as usize;
        if lsize != rsize {
            return Some(PatCmp::Unequal);
        }
        let l_desc = self.is_descending_array(&ln);
        let r_desc = self.is_descending_array(&rn);
        let ew = self
            .coll_elem_width(&ln)
            .or_else(|| self.coll_elem_width(&rn));
        let su = self
            .queue_elem_struct(&ln)
            .or_else(|| self.queue_elem_struct(&rn));
        let mut acc = PatCmp::Equal;
        for i in 0..lsize {
            let lidx = if l_desc {
                lhi - i as i64
            } else {
                llo + i as i64
            };
            let ridx = if r_desc {
                rhi - i as i64
            } else {
                rlo + i as i64
            };
            // §7.2: a struct element compares member by member.
            if let Some(su) = &su {
                let (l, r) = (format!("{ln}[{lidx}]"), format!("{rn}[{ridx}]"));
                acc = acc.and(self.stored_struct_cmp(&l, &r, su, mode));
                if acc == PatCmp::Unequal {
                    break;
                }
                continue;
            }
            let lv = self
                .get_signal_value_by_name(&format!("{}[{}]", ln, lidx))
                .unwrap_or(Value::zero(1));
            let rv = self
                .get_signal_value_by_name(&format!("{}[{}]", rn, ridx))
                .unwrap_or(Value::zero(1));
            acc = acc.and(Self::coll_elem_cmp(&lv, &rv, ew, mode));
            if acc == PatCmp::Unequal {
                break;
            }
        }
        Some(acc)
    }

    /// §7.4.5, §11.4.5: the equality operators on multi-dimensional unpacked
    /// arrays (or a row of one) compare element by element by suffix; a
    /// missing element makes the pair unequal. `None` unless an operand is
    /// multi-dimensional (the 1-D comparators see no shape).
    fn compare_nd_arrays(
        &mut self,
        left: &Expression,
        right: &Expression,
        mode: PatternCmpMode,
    ) -> Option<PatCmp> {
        if !self.has_any_arrays_2d_or_nd() {
            return None;
        }
        let (Some((lb, ls, l_nd)), Some((rb, rs, r_nd))) =
            (self.nd_array_operand(left), self.nd_array_operand(right))
        else {
            return None;
        };
        if !(l_nd || r_nd) {
            return None;
        }
        if ls.len() != rs.len() {
            return Some(PatCmp::Unequal);
        }
        let ew = self
            .coll_elem_width(&lb)
            .or_else(|| self.coll_elem_width(&rb));
        // §7.2: an element of an unpacked-struct array compares member by
        // member.
        let leaves = self
            .p_elem_type(&lb)
            .or_else(|| self.p_elem_type(&rb))
            .and_then(|dt| self.unpacked_struct_of(&dt))
            .map(|su| {
                let sfx = self.struct_leaf_suffixes(&su);
                (su, sfx)
            });
        let mut acc = PatCmp::Equal;
        for (a, b) in ls.iter().zip(rs.iter()) {
            if let Some((su, sfx)) = &leaves {
                for s in sfx {
                    let lv = self.struct_leaf_value(&format!("{lb}{a}.{s}"));
                    let rv = self.struct_leaf_value(&format!("{rb}{b}.{s}"));
                    acc = acc.and(match (lv, rv) {
                        (Some(x), Some(y)) => Self::struct_leaf_cmp(&x, &y, mode),
                        _ => PatCmp::Unequal,
                    });
                }
                acc = acc.and(self.stored_colls_cmp(
                    &format!("{lb}{a}"),
                    &format!("{rb}{b}"),
                    su,
                    mode,
                ));
                if acc == PatCmp::Unequal {
                    break;
                }
                continue;
            }
            let lv = self.get_signal_value_by_name(&format!("{}{}", lb, a));
            let rv = self.get_signal_value_by_name(&format!("{}{}", rb, b));
            let (Some(lv), Some(rv)) = (lv, rv) else {
                return Some(PatCmp::Unequal);
            };
            acc = acc.and(Self::coll_elem_cmp(&lv, &rv, ew, mode));
            if acc == PatCmp::Unequal {
                break;
            }
        }
        Some(acc)
    }
    /// §11.4.5, §16.9.3: a fixed-size unpacked array against `$past` or
    /// `$sampled` of a whole one (`mem == $past(mem)`). The call's value is
    /// the concatenation of the cells in declared order
    /// (`whole_array_cells`), compared with the array's elements in the same
    /// order. `None` for any other pair.
    fn compare_fixed_array_sampled(
        &mut self,
        left: &Expression,
        right: &Expression,
        mode: PatternCmpMode,
    ) -> Option<PatCmp> {
        let sampled = |me: &Self, e: &Expression| match &e.kind {
            ExprKind::SystemCall(bx_system_call)
                if matches!(bx_system_call.name.as_str(), "$past" | "$sampled") =>
            {let (_name, args) = (&bx_system_call.name, &bx_system_call.args);
                args.first()
                    .and_then(|a| me.whole_array_cell_list(a))
                    .map(|(_, _, ids)| ids.len())
            }
            _ => None,
        };
        // The call's side, kept for `==?`/`!=?`: only the right operand's
        // unknown bits are wildcards.
        let (arr, call, n, call_left) = match (sampled(self, left), sampled(self, right)) {
            (_, Some(n)) => (left, right, n, false),
            (Some(n), None) => (right, left, n, true),
            (None, None) => return None,
        };
        // The other operand's cells, in declared order: a whole array of any
        // number of dimensions, or a class's fixed-size array property.
        let cells: Vec<String> = if let Some((name, indices, _)) = self.whole_array_cell_list(arr) {
            indices
                .iter()
                .map(|ix| {
                    ix.iter()
                        .fold(name.clone(), |base, &i| Self::name_with_index(&base, i))
                })
                .collect()
        } else {
            let (name, lo, hi) = self.fixed_array_operand(arr)?;
            let order: Vec<i64> = if self.is_descending_array(&name) {
                (lo..=hi).rev().collect()
            } else {
                (lo..=hi).collect()
            };
            order
                .into_iter()
                .map(|i| Self::name_with_index(&name, i))
                .collect()
        };
        if cells.len() != n {
            return Some(PatCmp::Unequal);
        }
        let v = self.eval_expr(call);
        if n == 0 || v.width as usize % n != 0 {
            return None;
        }
        let ew = v.width / n as u32;
        let mut acc = PatCmp::Equal;
        for (k, cell) in cells.iter().enumerate() {
            let a = self
                .get_signal_value_by_name(cell)
                .unwrap_or_else(|| Value::new(ew));
            let low = (n - 1 - k) * ew as usize;
            let b = v.range_select(low + ew as usize - 1, low);
            let (l, r) = if call_left { (&b, &a) } else { (&a, &b) };
            acc = acc.and(Self::coll_elem_cmp(l, r, Some(ew), mode));
            if acc == PatCmp::Unequal {
                break;
            }
        }
        Some(acc)
    }

    /// A fresh queue store for a comparison snapshot of the collection
    /// stored as `name` (element width `w`), element type carried along;
    /// the caller drops it with `drop_slice_operand`.
    fn make_cmp_tmp_store(&mut self, name: &str, w: u32) -> String {
        let id = self.next_dyn_id;
        self.next_dyn_id += 1;
        let tmp = format!("__xz_slice_cmp_{id}__");
        // A class-property collection's element type lives in the class,
        // not in `var_decl_types` under its `<handle>#member` store name.
        let dt = self
            .p_elem_type(name)
            .or_else(|| self.class_member_coll_type(name).cloned());
        if let Some(dt) = dt {
            class_metadata!(self.module.var_decl_types, insert(tmp.clone(), dt));
        }
        class_metadata!(self.module.arrays, insert(tmp.clone(), (0, -1, w)));
        class_metadata!(self.module.dynamic_arrays, insert(tmp.clone()));
        tmp
    }

    /// Copy the unpacked-struct elements `idx` of the collection `base`
    /// names into the snapshot store `tmp`, leaf by leaf through the
    /// read path: a class-property queue filled by its declaration
    /// initializer holds its elements only in the object, so the
    /// signal-table leaves the plain element copy reads are absent
    /// until a leaf read (`c.q[0].x`). Only a plain name/member chain
    /// is re-read; a call base would run again. Returns whether the
    /// leaf copy ran.
    fn copy_struct_leaves(
        &mut self,
        base: &Expression,
        idx: &[i64],
        tmp: &str,
        su: &crate::ast::types::StructUnionType,
    ) -> bool {
        if !matches!(
            base.kind,
            ExprKind::Ident(_) | ExprKind::MemberAccess(_)
        ) {
            return false;
        }
        let suffixes = self.struct_leaf_suffixes(su);
        for (k, &i) in idx.iter().enumerate() {
            let mut v = Value::from_u64(i as u64, 64);
            v.is_signed = true;
            let elem = Expression::new(
                ExprKind::Index {
                    expr: Box::new(base.clone()),
                    index: Box::new(Expression::new(
                        ExprKind::Number(Box::new(NumberLiteral::Integer {
                            size: Some(64),
                            signed: true,
                            base: NumberBase::Binary,
                            value: v.to_bin(),
                            cached_val: crate::ast::cache::LiteralCache::new(
                                v.inline_bits().map(|(b, xz)| (b, xz, 64)),
                            ),
                        })),
                        base.span,
                    )),
                },
                base.span,
            );
            // The packed element as well as its leaves: the pattern
            // comparison reads the element value, the sequence
            // comparison its leaves.
            let packed = self.eval_expr(&elem);
            self.set_signal_value_by_name(&format!("{tmp}[{k}]"), packed);
            for s in &suffixes {
                let mut leaf = elem.clone();
                for seg in s.split('.') {
                    leaf = Self::append_member_expr(&leaf, seg);
                }
                let value = self.eval_expr(&leaf);
                self.write_struct_leaf(&format!("{tmp}[{k}].{s}"), value, false);
            }
        }
        true
    }

    /// Snapshot a whole unpacked-struct-element sequence operand into a
    /// fresh store (`copy_struct_leaves`), so its leaves compare like a
    /// slice's; `None` for any other operand.
    fn snapshot_struct_seq(
        &mut self,
        e: &Expression,
        name: &str,
        idx: &[i64],
    ) -> Option<String> {
        let su = self.queue_elem_struct(name)?;
        let w = self.coll_elem_width(name).unwrap_or(32);
        let tmp = self.make_cmp_tmp_store(name, w);
        if !self.copy_struct_leaves(e, idx, &tmp, &su) {
            self.drop_slice_operand(&tmp);
            return None;
        }
        self.set_queue_size(&tmp, idx.len() as u64);
        Some(tmp)
    }

    /// A one-dimensional unpacked sequence operand of an equality
    /// comparison, resolved to its storage name and element indices in
    /// comparison order, plus whether it was a SLICE of a collection
    /// (§7.10.1: a queue slice is a queue, a dynamic-array slice a dynamic
    /// array, a fixed-array slice an unpacked array — each compares
    /// element by element, §11.4.5). A whole fixed array, dynamic array
    /// or queue resolves the same way; `None` for any other operand
    /// (a packed part-select included: its base is no collection).
    fn seq_cmp_operand(
        &mut self,
        e: &Expression,
    ) -> Option<(String, Vec<i64>, bool, Option<String>)> {
        if matches!(e.kind, ExprKind::RangeSelect(_)) {
            // Snapshot the slice into a store of its own: the other
            // operand's evaluation may reuse the slice's storage (two
            // slices of collection-returning calls share the reserved
            // return store, so `geta()[0:2] == getb()[0:2]` compared
            // getb's elements with themselves) or write the source
            // collection. The caller drops the store
            // (`drop_slice_operand`) once the comparison is done.
            let tmp = self.materialize_slice_store(e)?;
            let len = self.get_queue_size(&tmp) as i64;
            return Some((tmp.clone(), (0..len).collect(), true, Some(tmp)));
        }
        if let Some((name, lo, hi)) = self.fixed_array_operand(e) {
            let idx: Vec<i64> = if self.is_descending_array(&name) {
                (lo..=hi).rev().collect()
            } else {
                (lo..=hi).collect()
            };
            if let Some(tmp) = self.snapshot_struct_seq(e, &name, &idx) {
                let len = idx.len() as i64;
                return Some((tmp.clone(), (0..len).collect(), false, Some(tmp)));
            }
            return Some((name, idx, false, None));
        }
        let name = self.dyn_cmp_operand_name(e)?;
        let len = self.get_queue_size(&name) as i64;
        let idx: Vec<i64> = (0..len).collect();
        if let Some(tmp) = self.snapshot_struct_seq(e, &name, &idx) {
            return Some((tmp.clone(), (0..len).collect(), false, Some(tmp)));
        }
        Some((name, idx, false, None))
    }

    /// The element-wise comparison of two resolved sequence operands
    /// (`seq_cmp_operand` storage names and index lists) under `mode`;
    /// the caller has checked the lengths match. An unpacked-struct
    /// element compares leaf by leaf (§7.2).
    fn compare_seq_elements(
        &mut self,
        ln: &str,
        li: &[i64],
        rn: &str,
        ri: &[i64],
        mode: PatternCmpMode,
    ) -> PatCmp {
        let ew = self.coll_elem_width(ln).or_else(|| self.coll_elem_width(rn));
        let su = self
            .queue_elem_struct(ln)
            .or_else(|| self.queue_elem_struct(rn));
        let leaves = su.as_ref().map(|su| (su, self.struct_leaf_suffixes(su)));
        let mut acc = PatCmp::Equal;
        for (a, b) in li.iter().zip(ri.iter()) {
            match &leaves {
                Some((su, sfx)) => {
                    for s in sfx {
                        let lv = self.struct_leaf_value(&format!("{ln}[{a}].{s}"));
                        let rv = self.struct_leaf_value(&format!("{rn}[{b}].{s}"));
                        acc = acc.and(match (lv, rv) {
                            (Some(x), Some(y)) => Self::struct_leaf_cmp(&x, &y, mode),
                            _ => PatCmp::Unequal,
                        });
                    }
                    let (l, r) = (format!("{ln}[{a}]"), format!("{rn}[{b}]"));
                    acc = acc.and(self.stored_colls_cmp(&l, &r, su, mode));
                }
                None => {
                    let w = ew.unwrap_or(32);
                    let lv = self
                        .get_signal_value_by_name(&format!("{ln}[{a}]"))
                        .unwrap_or_else(|| Value::zero(w));
                    let rv = self
                        .get_signal_value_by_name(&format!("{rn}[{b}]"))
                        .unwrap_or_else(|| Value::zero(w));
                    acc = acc.and(Self::coll_elem_cmp(&lv, &rv, ew, mode));
                }
            }
            if acc == PatCmp::Unequal {
                break;
            }
        }
        acc
    }

    /// §7.10.1, §11.4.5: an equality operator with a SLICE of an unpacked
    /// collection on either side (`q[0:7] == sync`, `d[1:2] == d[3:4]`)
    /// compares the slice's elements, in order, with the other operand's
    /// — another slice, or a whole fixed/dynamic array or queue. The
    /// slice resolved to no storage name in the whole-array comparators,
    /// so it fell through to the packed-scalar path: against a queue it
    /// read x, against another slice it always read equal. `None` unless
    /// one operand is a collection slice and the other a sequence.
    fn compare_slice_sequences(
        &mut self,
        left: &Expression,
        right: &Expression,
        mode: PatternCmpMode,
    ) -> Option<PatCmp> {
        // A direct collection-returning call is
        // `compare_ret_collections`' operand; resolving it here would
        // run it into the reserved return store the other operand's
        // evaluation may reuse.
        if matches!(left.kind, ExprKind::Call(_)) || matches!(right.kind, ExprKind::Call(_)) {
            return None;
        }
        let (ln, li, l_slice, l_tmp) = self.seq_cmp_operand(left)?;
        let Some((rn, ri, r_slice, r_tmp)) = self.seq_cmp_operand(right) else {
            if let Some(tmp) = &l_tmp {
                self.drop_slice_operand(tmp);
            }
            return None;
        };
        let r = if !l_slice && !r_slice {
            None
        } else if li.len() != ri.len() {
            Some(PatCmp::Unequal)
        } else {
            Some(self.compare_seq_elements(&ln, &li, &rn, &ri, mode))
        };
        if let Some(tmp) = &l_tmp {
            self.drop_slice_operand(tmp);
        }
        if let Some(tmp) = &r_tmp {
            self.drop_slice_operand(tmp);
        }
        r
    }

    /// The element-wise comparison of two unpacked arrays — fixed,
    /// multi-dimensional, associative, dynamic or queue — under `mode`;
    /// `None` unless both operands are one (§7.4.3, §11.4.5).
    pub(super) fn compare_unpacked_arrays(
        &mut self,
        left: &Expression,
        right: &Expression,
        mode: PatternCmpMode,
    ) -> Option<PatCmp> {
        // A slice operand is claimed before the whole-array comparators
        // probe it: probing a slice of a collection-returning call runs
        // the call into the reserved return store and leaves it pending,
        // after which the slice itself no longer resolves.
        if (matches!(left.kind, ExprKind::RangeSelect(_))
            || matches!(right.kind, ExprKind::RangeSelect(_)))
            && let Some(c) = self.compare_slice_sequences(left, right, mode)
        {
            return Some(c);
        }
        if let Some(c) = self.compare_nd_arrays(left, right, mode) {
            return Some(c);
        }
        if let Some(c) = self.compare_fixed_arrays(left, right, mode) {
            return Some(c);
        }
        if let Some(c) = self.compare_fixed_array_sampled(left, right, mode) {
            return Some(c);
        }
        if let Some(c) = self.compare_assoc_arrays(left, right, mode) {
            return Some(c);
        }
        if let Some(c) = self.compare_dyn_arrays(left, right, mode) {
            return Some(c);
        }
        self.compare_ret_collections(left, right, mode)
    }

    /// §11.4.5, §13.4.1: an equality operator with a call returning a
    /// one-dimensional fixed-size, dynamic array or queue on either side
    /// compares the returned elements, in order, with the other operand's —
    /// another such call, or a one-dimensional unpacked array. Each call runs
    /// once, the left operand first; read as a scalar the call compared as
    /// `x`. `None`, with nothing evaluated, for any other pair.
    fn compare_ret_collections(
        &mut self,
        left: &Expression,
        right: &Expression,
        mode: PatternCmpMode,
    ) -> Option<PatCmp> {
        use crate::ast::types::UnpackedDimension as UD;
        let seq_call = |me: &Self, e: &Expression| match &e.kind {
            ExprKind::Call(bx_call) => { let func = &bx_call.func; me
                .call_ret_coll_dims(func)
                .is_some_and(|d| d.len() == 1 && !matches!(d[0], UD::Associative { .. })) },
            _ => false,
        };
        // §7.10.2.4: a pop of a queue of fixed-size rows returns a row too.
        let lc = seq_call(self, left) || self.is_pop_row_call(left);
        let rc = seq_call(self, right) || self.is_pop_row_call(right);
        if !lc && !rc {
            return None;
        }
        // A returned collection lives in a reserved store the other call
        // may reuse: keep the left one's elements under a store of its own.
        let ret_seq = |me: &mut Self, e: &Expression, keep: Option<&str>| -> (String, Vec<i64>) {
            let src = match me.ret_collection_operand(e) {
                Some(src) => src,
                // The return type did not resolve: run the call as is.
                None => {
                    me.pending_ret_collection = None;
                    me.vm_ret_vals = None;
                    let _ = me.eval_expr(e);
                    me.take_pending_ret_collection()
                }
            };
            let Some(src) = src else {
                return (String::new(), Vec::new());
            };
            let src = match keep {
                Some(k) if src != k => {
                    if let Some(dt) = me.module.var_decl_types.get(&src).cloned() {
                        me.module.var_decl_types.insert(k.to_string(), dt);
                    } else {
                        me.module.var_decl_types.remove(k);
                    }
                    let w = me.array_bounds_opt(&src).map_or(32, |t| t.2);
                    me.module.arrays.insert(k.to_string(), (0, -1, w));
                    me.module.dynamic_arrays.insert(k.to_string());
                    me.copy_whole_queue(k, &src);
                    k.to_string()
                }
                _ => src,
            };
            let len = me.get_queue_size(&src) as i64;
            (src, (0..len).collect())
        };
        // Evaluate the operands left first. The non-call operand is a
        // whole array or queue, or a slice of one (§7.10.1, snapshotted
        // by `seq_cmp_operand`); a left call's returned collection is
        // kept under its own store whenever the right operand's
        // evaluation may reuse the reserved return store (another call,
        // or a slice of one).
        let (ln, li, l_tmp) = if lc {
            let keep = (rc || matches!(right.kind, ExprKind::RangeSelect(_)))
                .then_some("__xz_cmp_ret__");
            let (n, idx) = ret_seq(self, left, keep);
            (n, idx, None)
        } else {
            let (n, idx, _slice, tmp) = self.seq_cmp_operand(left)?;
            (n, idx, tmp)
        };
        let right_side = if rc {
            let (n, idx) = ret_seq(self, right, None);
            Some((n, idx, None))
        } else {
            self.seq_cmp_operand(right)
                .map(|(n, idx, _slice, tmp)| (n, idx, tmp))
        };
        let Some((rn, ri, r_tmp)) = right_side else {
            if let Some(tmp) = &l_tmp {
                self.drop_slice_operand(tmp);
            }
            return None;
        };
        let r = if li.len() != ri.len() {
            PatCmp::Unequal
        } else {
            self.compare_seq_elements(&ln, &li, &rn, &ri, mode)
        };
        if let Some(tmp) = &l_tmp {
            self.drop_slice_operand(tmp);
        }
        if let Some(tmp) = &r_tmp {
            self.drop_slice_operand(tmp);
        }
        Some(r)
    }

    /// IEEE 1800-2017 §11.4.5 / §7.2: `==` and `!=` on unpacked structs compare
    /// them member by member. Their leaves live in separate signals, so the
    /// packed-value path compared two container signals that do not exist and
    /// always yielded X. A differing member decides; otherwise an x/z leaf
    /// makes the result x, as for vectors. `None` when either side is not an
    /// unpacked struct with storage.
    pub(super) fn compare_unpacked_structs(
        &mut self,
        lhs: &Expression,
        rhs: &Expression,
        mode: PatternCmpMode,
    ) -> Option<PatCmp> {
        // A slice is an unpacked array (§7.4.6), never one struct
        // element: `c.q[0:1] == c.q[0:1]` is the array comparison.
        if matches!(lhs.kind, ExprKind::RangeSelect(_))
            || matches!(rhs.kind, ExprKind::RangeSelect(_))
        {
            return None;
        }
        // §11.3.2: a struct computed by an operand (`v == f()`, `(c ? a : b)`)
        // is held, so that it is computed once and its members can be read.
        let computed = |e: &Expression| {
            matches!(e.kind, ExprKind::Call(_) | ExprKind::Conditional { .. })
        };
        if computed(lhs) || computed(rhs) {
            return self.compare_computed_structs(lhs, rhs, mode, computed(lhs), computed(rhs));
        }
        // A struct in an object keeps its members in the heap: compare member
        // by member through the read paths, which find those of a variable or
        // a local too. (IEEE 1800-2023 §11.4.5, §7.2, §10.6)
        if let Some(su) = self
            .object_struct_type(lhs)
            .or_else(|| self.object_struct_type(rhs))
        {
            return self.compare_struct_members(lhs, rhs, &su, mode);
        }
        // Signal-namespace unpacked structs (members are separate signals):
        // flatten to leaves and compare each, so a nested struct / string
        // member is read by its own leaf signal rather than a whole-struct
        // container that does not exist.
        let (a, b) = (self.flat_member_name(lhs)?, self.flat_member_name(rhs)?);
        // A whole array of structs is compared as an array.
        if [&a, &b]
            .into_iter()
            .any(|n| self.has_array_entry(n) || self.has_array_2d_or_nd(n) || self.has_assoc_entry(n))
        {
            return None;
        }
        // Only a member-wise struct needs its type owned.
        let su = {
            let dt = self.p_elem_type_ref(&a)?;
            match self.resolve_dt_ref(&dt) {
                DataType::Struct(su) if Self::spreads_member_wise(su) => su.clone(),
                _ => return None,
            }
        };
        if !self.struct_storage_exists(&a, &su) || !self.struct_storage_exists(&b, &su) {
            return None;
        }
        Some(self.stored_struct_cmp(&a, &b, &su, mode))
    }

    /// The type of the unpacked struct that `e` names in an object: a
    /// property, an element of one, or a struct member below it.
    fn object_struct_type(
        &mut self,
        e: &Expression,
    ) -> Option<crate::ast::types::StructUnionType> {
        if self.no_class_objects() {
            return None;
        }
        self.struct_elem_type(e)
            .or_else(|| self.class_prop_struct_of(e))
            .or_else(|| self.class_nested_struct_read(e))
            .or_else(|| self.class_member_struct_elem(e).map(|(_, su)| su))
            .or_else(|| self.class_struct_row_elem(e))
    }

    /// The type of the unpacked struct that `e` names or computes.
    fn struct_operand_type(
        &mut self,
        e: &Expression,
    ) -> Option<crate::ast::types::StructUnionType> {
        match &e.kind {
            ExprKind::Paren(inner) => return self.struct_operand_type(inner),
            ExprKind::Conditional { then_expr, else_expr, .. } => {
                return self
                    .struct_operand_type(then_expr)
                    .or_else(|| self.struct_operand_type(else_expr));
            }
            ExprKind::Call(_) => {
                let dt = self.expr_type(e)?;
                return self.unpacked_struct_of(&dt);
            }
            ExprKind::Ident(_) | ExprKind::MemberAccess(_) | ExprKind::Index { .. } => {}
            _ => return None,
        }
        if let Some(su) = self.object_struct_type(e) {
            return Some(su);
        }
        let name = self.flat_member_name(e)?;
        let su = match self.resolve_dt_ref(self.p_elem_type_ref(&name)?) {
            DataType::Struct(su) if Self::spreads_member_wise(su) => su.clone(),
            _ => return None,
        };
        self.struct_storage_exists(&name, &su).then_some(su)
    }

    /// `compare_unpacked_structs` with an operand that is a call or a
    /// conditional: each of those is evaluated once, the left one first, into
    /// a scratch struct of its own.
    fn compare_computed_structs(
        &mut self,
        lhs: &Expression,
        rhs: &Expression,
        mode: PatternCmpMode,
        hold_l: bool,
        hold_r: bool,
    ) -> Option<PatCmp> {
        // The operand that only names a struct settles the type cheaply.
        let (first, second) = if hold_l { (rhs, lhs) } else { (lhs, rhs) };
        let su = match self.struct_operand_type(first) {
            Some(su) => su,
            None if hold_l && hold_r => self.struct_operand_type(second)?,
            None => return None,
        };
        let depth = self.struct_cmp_depth;
        self.struct_cmp_depth += 1;
        let l = hold_l.then(|| self.hold_struct_operand(lhs, &su, &format!("__xz_cmp_l{depth}__")));
        let r = hold_r.then(|| self.hold_struct_operand(rhs, &su, &format!("__xz_cmp_r{depth}__")));
        let acc = self.compare_struct_members(
            l.as_ref().unwrap_or(lhs),
            r.as_ref().unwrap_or(rhs),
            &su,
            mode,
        );
        self.struct_cmp_depth = depth;
        acc
    }

    /// The struct value `e` of type `su`, evaluated now. The scratch struct it
    /// may be held in is reused by the next caller at this nesting level.
    pub(super) fn hold_struct_value(
        &mut self,
        e: &Expression,
        su: &crate::ast::types::StructUnionType,
    ) -> Expression {
        let depth = self.struct_cmp_depth;
        self.struct_cmp_depth += 1;
        let held = self.hold_struct_operand(e, su, &format!("__xz_held_{depth}__"));
        self.struct_cmp_depth = depth;
        held
    }

    /// A copy of the struct value `e` of type `su`, by name. The scratch struct
    /// is reused by the next caller at this nesting level.
    pub(super) fn hold_struct_copy(
        &mut self,
        e: &Expression,
        su: &crate::ast::types::StructUnionType,
    ) -> String {
        let depth = self.struct_cmp_depth;
        let name = format!("__xz_held_{depth}__");
        self.struct_cmp_depth += 1;
        self.reset_scratch_struct(&name, su);
        self.assign_pattern_or_leaf(&name, &DataType::Struct(su.clone()), e);
        self.struct_cmp_depth = depth;
        name
    }

    /// Evaluate `e` into the scratch struct `name` of type `su`, returned as
    /// an expression.
    fn hold_struct_operand(
        &mut self,
        e: &Expression,
        su: &crate::ast::types::StructUnionType,
        name: &str,
    ) -> Expression {
        let dt = DataType::Struct(su.clone());
        // §11.4.11: a conditional is the arm its predicate selects.
        let selected = self.selected_aggregate_formal_rhs(&dt, &[], e);
        let e = match &selected {
            Some(arm)
                if matches!(
                    arm.kind,
                    ExprKind::Ident(_) | ExprKind::MemberAccess(_) | ExprKind::Index { .. }
                ) =>
            {
                return arm.clone();
            }
            Some(arm) => arm,
            None => e,
        };
        self.reset_scratch_struct(name, su);
        self.assign_pattern_or_leaf(name, &dt, e);
        Self::name_expr(name, e.span)
    }

    /// §7.2, §11.4.5: two unpacked structs of type `su`, compared member by
    /// member through the read paths of the expressions that name them.
    /// `None` when an operand is a whole array of such structs.
    fn compare_struct_members(
        &mut self,
        lhs: &Expression,
        rhs: &Expression,
        su: &crate::ast::types::StructUnionType,
        mode: PatternCmpMode,
    ) -> Option<PatCmp> {
        for e in [lhs, rhs] {
            if !self.no_class_objects()
                && Self::receiver_prop_name(e).is_some_and(|p| self.struct_prop_name_possible(p))
                && let Some((h, prop)) = self.class_prop_receiver(e)
                && self.whole_class_array_prop(e, h, &prop)
            {
                return None;
            }
        }
        let mut acc = self.struct_values_cmp(lhs, rhs, su, mode);
        if acc == PatCmp::Unequal || !self.struct_colls_possible() {
            return Some(acc);
        }
        for (sfx, _, dt, _) in self.struct_coll_members(su) {
            let sfx = format!(".{sfx}");
            let l = self.struct_coll_storage(&Self::append_leaf_path(lhs, &sfx));
            let r = self.struct_coll_storage(&Self::append_leaf_path(rhs, &sfx));
            let c = match (l, r) {
                (Some(l), Some(r)) => {
                    let elem = self.unpacked_struct_of(&dt);
                    self.coll_contents_cmp(&l, &r, elem.as_ref(), mode)
                }
                (None, None) => PatCmp::Equal,
                // A member never written has no storage yet: it is empty.
                (Some(n), None) | (None, Some(n)) => {
                    let empty = if self.is_associative_array(&n) {
                        self.assoc_key_strs(&n).is_empty()
                    } else {
                        self.get_queue_size(&n) == 0
                    };
                    if empty { PatCmp::Equal } else { PatCmp::Unequal }
                }
            };
            acc = acc.and(c);
            if acc == PatCmp::Unequal {
                break;
            }
        }
        Some(acc)
    }

    /// The members of `compare_struct_members` that are not queues, dynamic or
    /// associative arrays: a nested struct member by member, a fixed array
    /// element by element (§7.4.3).
    fn struct_values_cmp(
        &mut self,
        lhs: &Expression,
        rhs: &Expression,
        su: &crate::ast::types::StructUnionType,
        mode: PatternCmpMode,
    ) -> PatCmp {
        let mut acc = PatCmp::Equal;
        for m in &su.members {
            let inner = self.unpacked_struct_of(&m.data_type);
            for md in &m.declarators {
                let dims = self.member_dims(&m.data_type, &md.dimensions);
                let tuples = if dims.is_empty() {
                    vec![Vec::new()]
                } else if let Some(t) = self.member_elem_indices(&dims) {
                    t
                } else {
                    continue;
                };
                let lm = Self::append_member_expr(lhs, &md.name.name);
                let rm = Self::append_member_expr(rhs, &md.name.name);
                for t in tuples {
                    let pick = |e: &Expression| {
                        t.iter()
                            .fold(None, |a: Option<Expression>, &i| {
                                Some(Self::append_index_expr(a.as_ref().unwrap_or(e), i))
                            })
                    };
                    let (le, re) = (pick(&lm), pick(&rm));
                    let (le, re) = (le.as_ref().unwrap_or(&lm), re.as_ref().unwrap_or(&rm));
                    acc = acc.and(match &inner {
                        Some(inner) => self.struct_values_cmp(le, re, inner, mode),
                        None => {
                            let lv = self.eval_expr(le);
                            let rv = self.eval_expr(re);
                            Self::struct_leaf_cmp(&lv, &rv, mode)
                        }
                    });
                    if acc == PatCmp::Unequal {
                        return acc;
                    }
                }
            }
        }
        acc
    }

    /// §7.2, §11.4.5: the unpacked structs of type `su` stored as `a` and `b`,
    /// compared leaf by leaf. A dynamic member compares as the collection it
    /// is: same size (same keys) and equal elements (§7.2.1).
    pub(super) fn stored_struct_cmp(
        &mut self,
        a: &str,
        b: &str,
        su: &crate::ast::types::StructUnionType,
        mode: PatternCmpMode,
    ) -> PatCmp {
        let mut acc = PatCmp::Equal;
        for sfx in self.struct_leaf_suffixes(su) {
            let av = self.struct_leaf_value(&format!("{a}.{sfx}"));
            let bv = self.struct_leaf_value(&format!("{b}.{sfx}"));
            acc = acc.and(match (av, bv) {
                (Some(x), Some(y)) => Self::struct_leaf_cmp(&x, &y, mode),
                _ if mode == PatternCmpMode::Logical => PatCmp::Unknown,
                _ => PatCmp::Unequal,
            });
        }
        acc.and(self.stored_colls_cmp(a, b, su, mode))
    }

    /// The queue, dynamic and associative array members of the structs of type
    /// `su` stored as `a` and `b` (`stored_struct_cmp`).
    fn stored_colls_cmp(
        &mut self,
        a: &str,
        b: &str,
        su: &crate::ast::types::StructUnionType,
        mode: PatternCmpMode,
    ) -> PatCmp {
        let mut acc = PatCmp::Equal;
        if !self.struct_colls_possible() {
            return acc;
        }
        for (sfx, _, dt, _) in self.struct_coll_members(su) {
            if acc == PatCmp::Unequal {
                break;
            }
            let elem = self.unpacked_struct_of(&dt);
            acc = acc.and(self.coll_contents_cmp(
                &format!("{a}.{sfx}"),
                &format!("{b}.{sfx}"),
                elem.as_ref(),
                mode,
            ));
        }
        acc
    }

    /// IEEE 1800-2017 §11.4.5 / §10.9: `==`, `!=`, `===`, `!==` between an
    /// unpacked aggregate and an assignment pattern. The pattern is in an
    /// assignment-like context, so it takes the type of the other operand and
    /// the comparison runs element by element (member by member for a
    /// struct), each element against its pattern item — `index:`, `N{..}`,
    /// `default:` and nested patterns resolve exactly as for an assignment.
    /// The packed-concatenation value of the pattern compared against the
    /// array's (nonexistent) container signal and always came out 0.
    /// `None` when the other operand is not an unpacked aggregate.
    pub(super) fn compare_with_pattern(
        &mut self,
        op: BinaryOp,
        left: &Expression,
        right: &Expression,
    ) -> Option<Value> {
        let (x, items) = match (&left.kind, &right.kind) {
            (ExprKind::AssignmentPattern(_), ExprKind::AssignmentPattern(_)) => return None,
            (_, ExprKind::AssignmentPattern(it)) => (left, it),
            (ExprKind::AssignmentPattern(it), _) => (right, it),
            _ => return None,
        };
        if let Some(v) = self.compare_packed_with_pattern(op, left, right, x) {
            return Some(v);
        }
        let (mode, want_eq) = PatternCmpMode::of(op)?;
        Some(self.pattern_cmp(x, items, mode)?.value(want_eq))
    }

    /// §10.9: a bare pattern compared with a PACKED operand `x` takes `x`'s
    /// type, as the source of an assignment to `x` would (§10.8), and is one
    /// packed value of that type. The two operands then compare bit for
    /// bit like any integral pair: `==` is x where an x/z bit leaves the
    /// relation open (§11.4.5), `==?` masks the right operand's x/z bits
    /// (§11.4.6). The type comes from wherever `x` is declared — a variable,
    /// a member, an element, a class property or a function result — so an
    /// unsized item is sized by its element, not concatenated at 32 bits.
    /// `None` when `x` is not of a packed aggregate type.
    fn compare_packed_with_pattern(
        &mut self,
        op: BinaryOp,
        left: &Expression,
        right: &Expression,
        x: &Expression,
    ) -> Option<Value> {
        let (mode, want_eq) = PatternCmpMode::of(op)?;
        let dt = self.expr_type(x)?;
        let (l, r) = if std::ptr::eq(x, left) {
            let pv = self.eval_in_packed_type(right, &dt)?;
            (self.eval_expr(left), pv)
        } else {
            let pv = self.eval_in_packed_type(left, &dt)?;
            (pv, self.eval_expr(right))
        };
        if l.is_real || r.is_real {
            return None;
        }
        Some(Self::pat_cmp_of(&mode.eq(&l, &r)).value(want_eq))
    }

    /// Copy a collection slice's elements (`q[0:7]`, §7.10.1) into a
    /// fresh queue store and return the store's name (for
    /// `drop_slice_operand`), so the whole-queue comparison paths can
    /// take the slice as an operand. The element type rides along, so
    /// unpacked-struct and string elements keep their member-wise /
    /// textual comparison. `None` when `x` is not a slice of a
    /// one-dimensional unpacked collection (a slice of a
    /// multi-dimensional array, whose elements are rows, is not
    /// claimed here).
    fn materialize_slice_store(&mut self, x: &Expression) -> Option<String> {
        let (name, idx, w) = self.collection_slice_indices(x)?;
        if self.has_array_2d_or_nd(&name) {
            return None;
        }
        let tmp = self.make_cmp_tmp_store(&name, w);
        let leaf_copied = match (&x.kind, self.queue_elem_struct(&name)) {
            (ExprKind::RangeSelect(rs), Some(su)) => {
                self.copy_struct_leaves(&rs.expr, &idx, &tmp, &su)
            }
            _ => false,
        };
        if !leaf_copied {
            for (k, i) in idx.iter().enumerate() {
                self.queue_copy_elem(&name, i, &tmp, k as u64);
            }
        }
        self.set_queue_size(&tmp, idx.len() as u64);
        Some(tmp)
    }

    /// `materialize_slice_store`, as an expression naming the store.
    fn materialize_slice_operand(&mut self, x: &Expression) -> Option<(Expression, String)> {
        let tmp = self.materialize_slice_store(x)?;
        let span = x.span;
        let held = Self::name_expr(&tmp, span);
        Some((held, tmp))
    }

    /// An expression naming the store `name`.
    fn name_expr(name: &str, span: crate::ast::Span) -> Expression {
        Expression::new(
            ExprKind::Ident(Box::new(crate::ast::expr::HierarchicalIdentifier {
                root: None,
                module_scoped: false,
                path: vec![crate::ast::expr::HierPathSegment {
                    name: crate::ast::Identifier {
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
            })),
            span,
        )
    }

    /// Drop a store `materialize_slice_store` made: a slice compared
    /// inside a loop must not leave a queue store (and its element
    /// signals) behind per iteration.
    fn drop_slice_operand(&mut self, tmp: &str) {
        for k in self.sig_elem_keys(tmp) {
            self.sig_remove(&k);
            self.widths.remove(&k);
        }
        let size_key = format!("{tmp}.size");
        self.sig_remove(&size_key);
        self.widths.remove(&size_key);
        class_metadata!(self.module.arrays, remove(tmp));
        class_metadata!(self.module.dynamic_arrays, remove(tmp));
        class_metadata!(self.module.var_decl_types, remove(tmp));
    }

    /// The element-wise comparison of `x` with the pattern `items`; `None`
    /// when `x` is not an unpacked array, queue or struct.
    pub(super) fn pattern_cmp(
        &mut self,
        x: &Expression,
        items: &[AssignmentPatternItem],
        mode: PatternCmpMode,
    ) -> Option<PatCmp> {
        // Fixed unpacked array of any rank: the declared dimensions, each
        // positional item filling the LEFT bound first (§10.10).
        let fixed = self
            .fixed_array_operand(x)
            .map(|(n, lo, hi)| (n, vec![(lo, hi)]));
        let fixed = fixed.or_else(|| match &x.kind {
            ExprKind::Ident(h) if h.path.iter().all(|s| s.selects.is_empty()) => {
                let n = self.resolve_hier_name(h).to_string();
                self.has_array_2d_or_nd(&n)
                    .then(|| self.foreach_dims(&n).map(|d| (n, d)))
                    .flatten()
            }
            _ => None,
        });
        if let Some((name, dims)) = fixed {
            let dims = match self.foreach_dims(&name) {
                Some(d) if d.len() > dims.len() => d,
                _ => dims,
            };
            let descending: Vec<bool> = match self
                .unpacked_decl_dims_opt(&name)
                .filter(|d| d.len() == dims.len())
            {
                Some(decl) => decl.iter().map(|&(l, r)| l > r).collect(),
                None => (0..dims.len())
                    .map(|k| k == 0 && self.is_descending_array(&name))
                    .collect(),
            };
            return Some(self.pattern_cmp_dims(x, &dims, &descending, items, mode));
        }
        // §7.10.1: a SLICE of a queue, dynamic array or fixed unpacked
        // array is itself such a collection, so it compares with a
        // pattern element by element like the whole collection. It
        // resolved to no storage name above and fell through to the
        // packed-scalar path, where `q[0:7] == '{0,0,0,0,0,0,0,1}` read
        // 0. Materialize the slice's elements under a queue store of
        // their own (the base expression — a call, a member — runs once,
        // in `collection_slice_indices`) and compare that.
        if matches!(x.kind, ExprKind::RangeSelect(_))
            && let Some((held, tmp)) = self.materialize_slice_operand(x)
        {
            let r = self.pattern_cmp(&held, items, mode);
            self.drop_slice_operand(&tmp);
            return r;
        }
        // Queue / dynamic array: as many elements as the pattern has items.
        if !matches!(x.kind, ExprKind::Index { .. }) {
            if let Some(name) = self.dyn_cmp_operand_name(x) {
                let n = self.get_queue_size(&name) as i64;
                if n != self.pattern_ordered(items).len() as i64
                    && !items
                        .iter()
                        .any(|it| matches!(it, AssignmentPatternItem::Default(_)))
                {
                    return Some(PatCmp::Unequal);
                }
                if n == 0 {
                    return Some(PatCmp::Equal);
                }
                return Some(self.pattern_cmp_dims(x, &[(0, n - 1)], &[false], items, mode));
            }
        }
        // Unpacked struct: member by member (§10.9.2 binding rules).
        let su = self.unpacked_struct_type_of(x)?;
        let mut acc = PatCmp::Equal;
        for (name, _, _, item, _) in self.bind_struct_pattern_items(&su, items) {
            let Some(item) = item else {
                return Some(PatCmp::Unequal);
            };
            let member = Self::append_member_expr(x, &name);
            acc = acc.and(self.pattern_elem_cmp(member, item, mode));
            if acc == PatCmp::Unequal {
                break;
            }
        }
        Some(acc)
    }

    /// One dimension of [`Self::pattern_cmp`]: `x[i]` for every index of
    /// `dims[0]` against its item; a nested pattern descends one dimension,
    /// any other item covers the whole sub-array.
    pub(super) fn pattern_cmp_dims(
        &mut self,
        x: &Expression,
        dims: &[(i64, i64)],
        descending: &[bool],
        items: &[AssignmentPatternItem],
        mode: PatternCmpMode,
    ) -> PatCmp {
        let (lo, hi) = dims[0];
        let indices: Vec<i64> = if descending.first().copied().unwrap_or(false) {
            (lo..=hi).rev().collect()
        } else {
            (lo..=hi).collect()
        };
        let elems = self.pattern_elems(items, &indices);
        let mut acc = PatCmp::Equal;
        for (k, e) in elems.into_iter().enumerate() {
            let Some(e) = e else {
                return PatCmp::Unequal;
            };
            let mut idx = Value::from_u64(indices[k] as u64, 64);
            idx.is_signed = true;
            let elem = Expression::new(
                ExprKind::Index {
                    expr: Box::new(x.clone()),
                    index: Box::new(Expression::new(
                        ExprKind::Number(Box::new(NumberLiteral::Integer {
                            size: Some(64),
                            signed: true,
                            base: NumberBase::Binary,
                            value: idx.to_bin(),
                            cached_val: crate::ast::cache::LiteralCache::new(idx.inline_bits().map(|(v, xz)| (v, xz, 64))),
                        })),
                        x.span,
                    )),
                },
                x.span,
            );
            let r = if dims.len() > 1 {
                let inner = descending.get(1..).unwrap_or(&[]);
                match &self.unpacked_pattern(e).kind {
                    ExprKind::AssignmentPattern(sub) => {
                        self.pattern_cmp_dims(&elem, &dims[1..], inner, sub, mode)
                    }
                    _ => {
                        let fill = [AssignmentPatternItem::Default(e.clone())];
                        self.pattern_cmp_dims(&elem, &dims[1..], inner, &fill, mode)
                    }
                }
            } else {
                self.pattern_elem_cmp(elem, e, mode)
            };
            acc = acc.and(r);
            if acc == PatCmp::Unequal {
                break;
            }
        }
        acc
    }

    /// One leaf of a pattern comparison: `elem == item` (`===` for a case
    /// comparison) through the ordinary operator, so string, real, struct
    /// and nested-pattern elements keep their own rules.
    pub(super) fn pattern_elem_cmp(
        &mut self,
        elem: Expression,
        item: &Expression,
        mode: PatternCmpMode,
    ) -> PatCmp {
        // §10.9: an item is assignment-like to its ELEMENT — an integral
        // item converts to the element type first, so `-1` matches a
        // `bit [7:0]` element holding 255.
        let item = self.unpacked_pattern(item);
        if !matches!(item.kind, ExprKind::AssignmentPattern(_))
            && !self.operand_is_string(&elem)
            && self.unpacked_struct_type_of(&elem).is_none()
        {
            let ev = self.eval_expr(&elem);
            if !ev.is_real && ev.width > 0 {
                let iv = self.eval_expr_ctx(item, ev.width);
                if !iv.is_real {
                    let iv = iv.resize_for_assign(ev.width);
                    return Self::pat_cmp_of(&mode.eq(&ev, &iv));
                }
            }
        }
        let span = elem.span;
        let op = match mode {
            PatternCmpMode::Case => BinaryOp::CaseEq,
            PatternCmpMode::Wildcard => BinaryOp::WildcardEq,
            PatternCmpMode::Logical => BinaryOp::Eq,
        };
        let cmp = Expression::new(
            ExprKind::Binary {
                op,
                left: Box::new(elem),
                right: Box::new(item.clone()),
            },
            span,
        );
        let v = self.eval_expr(&cmp);
        Self::pat_cmp_of(&v)
    }

    pub(super) fn pat_cmp_of(v: &Value) -> PatCmp {
        if v.has_unknown() {
            PatCmp::Unknown
        } else if v.to_u64() == Some(1) {
            PatCmp::Equal
        } else {
            PatCmp::Unequal
        }
    }

    /// The unpacked-struct type of an operand, whichever storage holds it:
    /// a class-collection element, a class property, or member signals.
    pub(super) fn unpacked_struct_type_of(
        &mut self,
        x: &Expression,
    ) -> Option<crate::ast::types::StructUnionType> {
        if let Some(su) = self.struct_elem_type(x) {
            return Some(su);
        }
        if let Some(su) = self.class_prop_struct_of(x) {
            return Some(su);
        }
        let a = self.flat_member_name(x)?;
        let dt = self.p_elem_type_ref(&a)?;
        match self.resolve_dt_ref(&dt) {
            DataType::Struct(su) if Self::spreads_member_wise(su) => Some(su.clone()),
            _ => None,
        }
    }

    /// IEEE 1800-2023 §7.3.2/§11.9: resolve `dt` to a tagged union if it is one.
    pub(super) fn resolve_tagged_su(
        &self,
        dt: &DataType,
    ) -> Option<crate::ast::types::StructUnionType> {
        let mut cur = dt.clone();
        for _ in 0..64 {
            match cur {
                DataType::TypeReference {
                    ref name,
                    ref dimensions,
                    ..
                } => {
                    if !dimensions.is_empty() {
                        cur = self.lookup_typedef_dt(name)?;
                        continue;
                    }
                    cur = self.lookup_typedef_dt(name)?;
                }
                DataType::Struct(su)
                    if su.tagged
                        && matches!(su.kind, crate::ast::types::StructUnionKind::Union) =>
                {
                    return Some(su);
                }
                _ => return None,
            }
        }
        None
    }

    fn lookup_typedef_dt(&self, name: &crate::ast::types::TypeName) -> Option<DataType> {
        if name.has_scope() {
            return super::elaborate::lookup_scoped_type(name, &self.module.typedef_types)
                .cloned();
        }
        self.module
            .typedef_types
            .get(&name.name.name)
            .cloned()
            .or_else(|| {
                self.lookup_hint_scoped_typedef(&name.name.name)
                    .map(|(_, dt)| dt)
            })
    }

    /// Tagged union `StructUnionType` for a storage name (plain var, `arr[i]`, or `s.u`).
    /// Whether `dt` is or holds a tagged union (§7.3.2), not following
    /// typedef names: `design_has_tagged_unions` scans the typedefs too.
    pub(super) fn dt_has_tagged_union(dt: &DataType) -> bool {
        match dt {
            DataType::Struct(su) => {
                (su.tagged && matches!(su.kind, crate::ast::types::StructUnionKind::Union))
                    || su
                        .members
                        .iter()
                        .any(|m| Self::dt_has_tagged_union(&m.data_type))
            }
            _ => false,
        }
    }

    /// Whether any tagged union type exists in the design (§7.3.2). Every
    /// member read, dotted name read and assignment asks whether its
    /// operand is a tagged union; a design without one skips the type walk.
    /// A procedural local declared later with such a type sets it too.
    pub(super) fn design_has_tagged_unions(&self) -> bool {
        match self.tagged_union_presence.get() {
            1 => return false,
            2 => return true,
            _ => {}
        }
        let found = self
            .module
            .typedef_types
            .values()
            .any(Self::dt_has_tagged_union)
            || self
                .module
                .var_decl_types
                .values()
                .any(Self::dt_has_tagged_union)
            || self
                .module
                .classes
                .values()
                .any(|c| c.property_types.values().any(Self::dt_has_tagged_union));
        self.tagged_union_presence.set(if found { 2 } else { 1 });
        found
    }

    pub(super) fn tagged_union_dt_of_name(
        &self,
        name: &str,
    ) -> Option<(DataType, crate::ast::types::StructUnionType)> {
        if !self.design_has_tagged_unions() {
            return None;
        }
        if let Some(dt) = self.pattern_binding_types.get(name).cloned() {
            if let Some(su) = self.resolve_tagged_su(&dt) {
                return Some((dt, su));
            }
        }
        let bare = name.split('[').next().unwrap_or(name);
        if let Some(dt) = self
            .module
            .var_decl_types
            .get(name)
            .or_else(|| self.module.var_decl_types.get(bare))
            .cloned()
        {
            if let Some(su) = self.resolve_tagged_su(&dt) {
                return Some((dt, su));
            }
        }
        if name.contains('.') {
            if let Some((dt, None)) = self.flat_path_type(name) {
                if let Some(su) = self.resolve_tagged_su(&dt) {
                    return Some((dt, su));
                }
            }
        }
        None
    }

    /// Resolve a tagged-union expression (`u`, `arr[i]`, `s.u`, function return var)
    /// to `(optional_storage_name, declared_dt, su)`.
    pub(super) fn tagged_union_dt_of_expr(
        &mut self,
        expr: &Expression,
    ) -> Option<(Option<String>, DataType, crate::ast::types::StructUnionType)> {
        if !self.design_has_tagged_unions() {
            return None;
        }
        let expr = Self::unparen(expr);
        match &expr.kind {
            ExprKind::Ident(h) => {
                if h.path.len() == 1 && h.path[0].selects.is_empty() {
                    if self
                        .func_call_stack
                        .last()
                        .is_some_and(|f| *f == h.path[0].name.name)
                        && let Some(ret_dt) = self.return_frame_type()
                        && let Some(su) = self.resolve_tagged_su(&ret_dt)
                    {
                        return Some((Some(h.path[0].name.name.clone()), ret_dt, su));
                    }
                    let n = self
                        .frame_bound_bare_name(h)
                        .map(str::to_owned)
                        .unwrap_or_else(|| self.resolve_hier_name(h).into_owned());
                    let (dt, su) = self.tagged_union_dt_of_name(&n)?;
                    return Some((Some(n), dt, su));
                }
                if let Some(flat) = self.flat_member_name(expr)
                    && let Some((dt, su)) = self.tagged_union_dt_of_name(&flat)
                {
                    return Some((Some(flat), dt, su));
                }
                None
            }
            ExprKind::Index { .. } => {
                if !Self::cond_expr_is_effect_free(expr, false) {
                    return None;
                }
                if let Some(flat) = self.flat_member_name(expr)
                    && let Some((dt, su)) = self.tagged_union_dt_of_name(&flat)
                {
                    return Some((Some(flat), dt, su));
                }
                if !self.no_class_objects()
                    && let Some((handle, prop)) = self.class_prop_receiver(expr)
                    && let Some(cn) = self
                        .heap
                        .get(handle)
                        .and_then(|o| o.as_ref())
                        .map(|i| i.class_name.to_string())
                    && let Some((dt, unpacked)) = self.class_property_decl_type(&cn, &prop)
                    && unpacked.is_empty()
                    && let Some(su) = self.resolve_tagged_su(&dt)
                {
                    return Some((None, dt, su));
                }
                None
             },
            ExprKind::MemberAccess(_bx_member_access) => {
                if !Self::cond_expr_is_effect_free(expr, false) {
                    return None;
                }
                if let Some(flat) = self.flat_member_name(expr)
                    && let Some((dt, su)) = self.tagged_union_dt_of_name(&flat)
                {
                    return Some((Some(flat), dt, su));
                }
                if !self.no_class_objects()
                    && let Some((handle, prop)) = self.class_prop_receiver(expr)
                    && let Some(cn) = self
                        .heap
                        .get(handle)
                        .and_then(|o| o.as_ref())
                        .map(|i| i.class_name.to_string())
                    && let Some((dt, unpacked)) = self.class_property_decl_type(&cn, &prop)
                    && unpacked.is_empty()
                    && let Some(su) = self.resolve_tagged_su(&dt)
                {
                    return Some((None, dt, su));
                }
                None
             }
            _ => None,
        }
    }

    /// Extract `(tag_name, inner_expr)` from `ExprKind::Tagged` (including `tagged '{ m: v }`).
    pub(super) fn extract_tag_and_inner<'a>(
        tag: &crate::ast::Identifier,
        inner: &'a Option<Box<Expression>>,
    ) -> (String, Option<&'a Expression>) {
        if !tag.name.is_empty() {
            return (tag.name.clone(), inner.as_deref());
        }
        if let Some(ie) = inner.as_deref()
            && let ExprKind::AssignmentPattern(items) = &Self::unparen(ie).kind
        {
            for it in items {
                if let AssignmentPatternItem::Named(id, e) = it {
                    return (id.name.clone(), Some(e));
                }
            }
        }
        (String::new(), inner.as_deref())
    }

    pub(super) fn tagged_layout(
        &self,
        su: &crate::ast::types::StructUnionType,
    ) -> (u32, u32, Vec<(String, u32, DataType)>) {
        super::elaborate::tagged_union_layout(
            su,
            Some(&self.module.parameters),
            Some(&self.module.typedefs),
            Some(&self.module.typedef_types),
            Some(&self.module.typedef_unpacked_dims),
        )
    }

    /// Encode a `tagged Tag (inner)` expression into a tagged-union `Value`
    /// with tag bits in the MSBs `[max_w .. max_w + tag_w]` and payload LSB-aligned.
    pub(super) fn encode_tagged_union_expr(
        &mut self,
        su: &crate::ast::types::StructUnionType,
        tag: &crate::ast::Identifier,
        inner: &Option<Box<Expression>>,
    ) -> Option<(String, Value, Option<String>)> {
        let (tag_name, inner_expr) = Self::extract_tag_and_inner(tag, inner);
        let (tag_w, max_w, members) = self.tagged_layout(su);
        let (tag_idx, (_, mw, mdt)) = members
            .iter()
            .enumerate()
            .find(|(_, (n, _, _))| *n == tag_name)?;
        let mw = *mw;
        let mdt = mdt.clone();
        let total_w = (tag_w + max_w).max(1);
        let mut out = Value::zero(total_w);
        for b in 0..tag_w {
            let bit = if ((tag_idx >> b) & 1) != 0 {
                LogicBit::One
            } else {
                LogicBit::Zero
            };
            out.set_bit((max_w + b) as usize, bit);
        }
        let mut str_payload: Option<String> = None;
        if let Some(ie) = inner_expr
            && mw > 0
        {
            let resolved_mdt = self.resolve_dt(&mdt);
            let ie_u = Self::unparen(ie);
            if let Some(inner_su) = self.resolve_tagged_su(&mdt)
                && let ExprKind::Tagged(bx_tagged) = &ie_u.kind
                && let Some((_, sub_val, sub_str)) =
                    self.encode_tagged_union_expr(&inner_su, &bx_tagged.tag, &bx_tagged.inner)
            {let (_st, _si) = (&bx_tagged.tag, &bx_tagged.inner);
                let copy_w = mw.min(sub_val.width) as usize;
                out.copy_bits_from(0, &sub_val, 0, copy_w);
                str_payload = sub_str;
            } else if matches!(
                resolved_mdt,
                DataType::Simple {
                    kind: crate::ast::types::SimpleType::String,
                    ..
                }
            ) {
                let sv = self.eval_expr(ie);
                let s = sv.to_sv_string();
                str_payload = Some(s.clone());
                let packed_s = Value::from_string(&s).resize(mw);
                out.copy_bits_from(0, &packed_s, 0, mw as usize);
            } else {
                let mut mv = if matches!(
                    &ie_u.kind,
                    ExprKind::AssignmentPattern(_) | ExprKind::TypedPattern { .. }
                ) {
                    let pat = self.unpacked_pattern(ie_u);
                    self.eval_in_packed_type(pat, &mdt)
                        .or_else(|| self.unpacked_struct_pattern_value(pat, &mdt))
                        .unwrap_or_else(|| self.eval_expr_ctx(ie, mw))
                } else {
                    self.eval_expr_ctx(ie, mw)
                };
                if mv.is_real {
                    mv = Value::from_u64(mv.to_f64().to_bits(), 64);
                }
                let fitted = if mv.width == mw {
                    mv
                } else {
                    mv.resize_for_assign(mw)
                };
                out.copy_bits_from(0, &fitted, 0, mw as usize);
            }
        }
        Some((tag_name, out, str_payload))
    }

    /// Evaluate `rhs` in the context of target tagged union `su` (including `cond ? a : b`).
    pub(super) fn eval_tagged_rhs(
        &mut self,
        su: &crate::ast::types::StructUnionType,
        rhs: &Expression,
    ) -> Option<(String, Value, Option<String>)> {
        let u = Self::unparen(rhs);
        match &u.kind {
            ExprKind::Tagged(bx_tagged1) => { let (tag, inner) = (&bx_tagged1.tag, &bx_tagged1.inner); self.encode_tagged_union_expr(su, tag, inner) },
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                let cv = self.eval_expr(condition);
                if cv.is_true() {
                    self.eval_tagged_rhs(su, then_expr)
                } else if !cv.has_xz() {
                    self.eval_tagged_rhs(su, else_expr)
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// Fallback evaluation for an untyped `ExprKind::Tagged` (e.g. comparison or call arg)
    /// when no target type was propagated down.
    pub(super) fn eval_tagged_expr_untyped(
        &mut self,
        tag: &crate::ast::Identifier,
        inner: &Option<Box<Expression>>,
    ) -> Value {
        let (tag_name, inner_expr) = Self::extract_tag_and_inner(tag, inner);
        if !tag_name.is_empty() {
            let candidates: Vec<crate::ast::types::StructUnionType> = self
                .module
                .typedef_types
                .values()
                .filter_map(|dt| {
                    let su = self.resolve_tagged_su(dt)?;
                    let has_tag = su
                        .members
                        .iter()
                        .any(|m| m.declarators.iter().any(|d| d.name.name == tag_name));
                    has_tag.then_some(su)
                })
                .collect();
            if let Some(su) = candidates.into_iter().next()
                && let Some((_, v, _)) = self.encode_tagged_union_expr(&su, tag, inner)
            {
                return v;
            }
        }
        match inner_expr {
            Some(ie) => self.eval_expr(ie),
            None => Value::zero(1),
        }
    }

    /// Decode the active tag `(idx, name, member_width, member_dt)` from `v`'s MSB bits
    /// (preferring MSB bits over `active_union_tag` so NBA/returns/array copies stay in sync).
    pub(super) fn decode_tagged_union_val(
        &self,
        su: &crate::ast::types::StructUnionType,
        v: &Value,
        name_hint: Option<&str>,
    ) -> Option<(usize, String, u32, DataType)> {
        let (tag_w, max_w, members) = self.tagged_layout(su);
        if v.width >= max_w + tag_w {
            let mut idx = 0usize;
            let mut valid = true;
            for b in 0..tag_w {
                match v.get_bit((max_w + b) as usize) {
                    LogicBit::Zero => {}
                    LogicBit::One => idx |= 1usize << b,
                    LogicBit::X | LogicBit::Z => {
                        valid = false;
                        break;
                    }
                }
            }
            if valid && let Some((n, mw, mdt)) = members.get(idx) {
                return Some((idx, n.clone(), *mw, mdt.clone()));
            }
        }
        if let Some(hint) = name_hint
            && let Some(tag_name) = self.active_union_tag.get(hint)
            && let Some((idx, (n, mw, mdt))) = members
                .iter()
                .enumerate()
                .find(|(_, (n, _, _))| n == tag_name)
        {
            return Some((idx, n.clone(), *mw, mdt.clone()));
        }
        None
    }

    /// Extract a tagged union's active member payload as a `Value` of the member's
    /// declared width, signedness, real-ness, or string payload.
    pub(super) fn extract_tagged_member_value(
        &self,
        v: &Value,
        mw: u32,
        mdt: &DataType,
        storage_hint: Option<&str>,
    ) -> Value {
        let resolved_mdt = self.resolve_dt(mdt);
        if matches!(
            resolved_mdt,
            DataType::Simple {
                kind: crate::ast::types::SimpleType::String,
                ..
            }
        ) {
            if let Some(s) = storage_hint.and_then(|n| self.tagged_union_strings.get(n)) {
                return Value::from_string(s);
            }
            let slice = if mw > 0 && v.width >= mw {
                v.range_select((mw - 1) as usize, 0)
            } else {
                v.clone()
            };
            return Value::from_string(&slice.to_sv_string());
        }
        if mw == 0 {
            return Value::zero(1);
        }
        let mut sub = v.range_select((mw - 1) as usize, 0);
        if matches!(resolved_mdt, DataType::Real { .. }) {
            return Value::from_f64(f64::from_bits(sub.to_u64().unwrap_or(0)));
        }
        sub.is_signed = super::elaborate::is_type_signed_resolved(mdt, &self.module.typedef_types);
        sub
    }

    /// Checked member read on a tagged union value.
    pub(super) fn tagged_union_member_read(
        &mut self,
        base: Option<&str>,
        su: &crate::ast::types::StructUnionType,
        v: &Value,
        member: &str,
    ) -> Value {
        let decoded = self.decode_tagged_union_val(su, v, base);
        if let Some((_, active_tag, mw, mdt)) = decoded {
            if active_tag == member {
                return self.extract_tagged_member_value(v, mw, &mdt, base);
            }
            let body = format!(
                "Read of inactive tagged union member '{}.{}' (active member is '{}')",
                base.unwrap_or("<union>"),
                member,
                active_tag
            );
            if relax_tagged_member() {
                self.emit_severity_text("Warning", &body);
            } else {
                self.emit_severity_text("Error", &body);
                self.saw_fatal = true;
            }
        } else {
            let body = format!(
                "Read of inactive tagged union member '{}.{}' (active member is '<uninitialized>')",
                base.unwrap_or("<union>"),
                member
            );
            if relax_tagged_member() {
                self.emit_severity_text("Warning", &body);
            } else {
                self.emit_severity_text("Error", &body);
                self.saw_fatal = true;
            }
        }
        let (_, _, members) = self.tagged_layout(su);
        let mw = members
            .iter()
            .find(|(n, _, _)| n == member)
            .map(|(_, w, _)| *w)
            .unwrap_or(v.width);
        Value::new(mw.max(1))
    }

    /// Write a dot-selected member of a NAMED tagged union
    /// (`t.Byte = 8'h3C`), validating the active tag at run time (§7.3.2/
    /// §11.9). Returns `Some(true)` when this store is a tagged-union member
    /// write and was handled (whether or not it was an error), `Some(false)`
    /// on an error (after the run-time message was raised), or `None` when
    /// `lhs` is not a tagged-union member write (caller falls through).
    pub(super) fn try_tagged_union_member_write(
        &mut self,
        lhs: &Expression,
        val: &Value,
    ) -> Option<bool> {
        if !self.design_has_tagged_unions() {
            return None;
        }
        // Resolve `ROOT.member` from either the MemberAccess shape or a
        // two-segment dotted Ident (module-scope signals parse that way).
        let mut base_owned: Option<Expression> = None;
        let (base_lookup, member) = match &lhs.kind {
            ExprKind::MemberAccess(bm) => (bm.expr.as_ref(), bm.member.name.as_str()),
            ExprKind::Ident(h) if h.path.len() == 2 && h.path[0].selects.is_empty() => {
                let prefix = Expression::new(
                    ExprKind::Ident(Box::new(crate::ast::expr::HierarchicalIdentifier {
                        root: h.root,
                        module_scoped: h.module_scoped,
                        path: h.path[..1].to_vec(),
                        span: h.span,
                        cached_signal_id: crate::ast::cache::SignalCache::new(None),
                        cached_resolved_name: crate::ast::cache::NameCache::new(),
                        bound: crate::ast::binding::Bound::UNSET,
                    })),
                    lhs.span,
                );
                base_owned = Some(prefix);
                (base_owned.as_ref().unwrap(), h.path[1].name.name.as_str())
            }
            _ => return None,
        };
        if !matches!(base_lookup.kind, ExprKind::Ident(_)) {
            // Only a bare named receiver is handled here; a nested member
            // chain or an indexed element falls through to the generic path.
            return None;
        }
        let Some((Some(root), _dt, su)) = self.tagged_union_dt_of_expr(base_lookup) else {
            return None;
        };
        let cur = self
            .get_local_or_signal(&root)
            .unwrap_or_else(|| Value::new(self.lookup_signal_width(&root).unwrap_or(1)));
        if let Some(out) =
            self.tagged_union_member_write(Some(&root), &su, &cur, member, val)
        {
            // Store the rebuilt whole union back to the root signal. Prefer
            // the owned prefix expression when it was synthesized (dotted
            // Ident), else reuse the borrowed base from the MemberAccess.
            if let Some(b) = base_owned {
                self.assign_value(&b, &out);
            } else {
                self.assign_value(base_lookup, &out);
            }
            return Some(!self.finished);
        }
        Some(false)
    }

    /// IEEE 1800-2023 §7.3.2/§11.9: dot-writing a member of a tagged union
    /// is legal only when that member is the current tag. The member's
    /// payload is replaced in place (tag bits and the other members'
    /// storage are left untouched). If a different member is active, this
    /// is a run-time error, mirroring `tagged_union_member_read`.
    /// Returns the rebuilt whole union value on success, `None` on the
    /// mismatch/uninitialized error (after raising it).
    pub(super) fn tagged_union_member_write(
        &mut self,
        base: Option<&str>,
        su: &crate::ast::types::StructUnionType,
        v: &Value,
        member: &str,
        rhs: &Value,
    ) -> Option<Value> {
        let (tag_w, max_w, members) = self.tagged_layout(su);
        let tag_idx = members.iter().position(|(n, _, _)| n == member)?;
        let mw: u32 = members[tag_idx].1;
        if let Some((_, active_tag, _, _)) = self.decode_tagged_union_val(su, v, base) {
            if active_tag != member {
                let body = format!(
                    "Write to inactive tagged union member '{}.{}' (active member is '{}')",
                    base.unwrap_or("<union>"),
                    member,
                    active_tag
                );
                if relax_tagged_member() {
                    self.emit_severity_text("Warning", &body);
                    // Fall through: switch the active member to the written
                    // member so the write takes effect and the run continues
                    // (reference simulators keep running with the new value).
                } else {
                    self.emit_severity_text("Error", &body);
                    self.saw_fatal = true;
                    return None;
                }
            }
        } else {
            let body = format!(
                "Write to inactive tagged union member '{}.{}' (active member is '<uninitialized>')",
                base.unwrap_or("<union>"),
                member
            );
            if relax_tagged_member() {
                self.emit_severity_text("Warning", &body);
            } else {
                self.emit_severity_text("Error", &body);
                self.saw_fatal = true;
                return None;
            }
        }
        // Rebuild the whole-union value: payload LSB-aligned with the tag
        // bits switched to the written member. When the tag already matched
        // this rewrites its own index, which is a no-op; when relaxing a
        // mismatch it moves the active member so later reads see the value.
        let total_w = (tag_w + max_w).max(1);
        let mut out = v.clone();
        if out.width < total_w {
            out = out.resize(total_w);
        }
        for b in 0..tag_w {
            let bit = if ((tag_idx >> b) & 1) != 0 {
                LogicBit::One
            } else {
                LogicBit::Zero
            };
            out.set_bit((max_w + b) as usize, bit);
        }
        if mw > 0 {
            let mut fitted = if rhs.is_real {
                Value::from_u64(rhs.to_f64().to_bits(), 64).resize(mw)
            } else {
                rhs.resize_for_assign(mw)
            };
            if fitted.width != mw {
                fitted = fitted.resize(mw);
            }
            out.copy_bits_from(0, &fitted, 0, mw as usize);
        }
        return Some(out);
    }

    /// IEEE 1800-2023 §7.3.2/§11.9: a tagged union stores ONE member at a
    /// time. Reading the active member yields the stored value; reading any
    /// other member is a run-time error.
    pub(super) fn tagged_union_member(&mut self, base: &str, member: &str) -> Option<Value> {
        if let Some((_, su)) = self.tagged_union_dt_of_name(base) {
            let v = self
                .get_local_or_signal(base)
                .unwrap_or_else(|| Value::new(self.lookup_signal_width(base).unwrap_or(1)));
            return Some(self.tagged_union_member_read(Some(base), &su, &v, member));
        }
        let tag = self.active_union_tag.get(base)?.clone();
        let w = self.lookup_signal_width(base).unwrap_or(32);
        if tag == member {
            Some(
                self.get_local_or_signal(base)
                    .unwrap_or_else(|| Value::new(w)),
            )
        } else {
            let body = format!(
                "Read of inactive tagged union member '{}.{}' (active member is '{}')",
                base, member, tag
            );
            if relax_tagged_member() {
                self.emit_severity_text("Warning", &body);
            } else {
                self.emit_severity_text("Error", &body);
                self.saw_fatal = true;
            }
            Some(Value::new(w))
        }
    }

    /// Checked member-chain read rooted at a tagged union (`u.Val`, `arr[i].Val`,
    /// `ip.Jmp.JmpC.addr`, `u.Pair.a`).
    pub(super) fn read_tagged_union_member_chain(&mut self, expr: &Expression) -> Option<Value> {
        if !self.design_has_tagged_unions() {
            return None;
        }
        let mut chain: Vec<String> = Vec::new();
        let mut root_match: Option<(Option<String>, DataType, crate::ast::types::StructUnionType, Expression)> = None;
        let mut cur = Self::unparen(expr);
        loop {
            match &cur.kind {
                ExprKind::MemberAccess(bx_member_access1) => {let (base, member) = (&bx_member_access1.expr, &bx_member_access1.member);
                    chain.push(member.name.clone());
                    let b = Self::unparen(base);
                    if let Some((name_opt, dt, su)) = self.tagged_union_dt_of_expr(b) {
                        root_match = Some((name_opt, dt, su, b.clone()));
                        break;
                    }
                    cur = b;
                }
                ExprKind::Ident(h) if h.path.len() >= 2 => {
                    for cut in (1..h.path.len()).rev() {
                        let prefix = Expression::new(
                            ExprKind::Ident(Box::new(crate::ast::expr::HierarchicalIdentifier {
                                root: h.root,
                                module_scoped: h.module_scoped,
                                path: h.path[..cut].to_vec(),
                                span: h.span,
                                cached_signal_id: crate::ast::cache::SignalCache::new(None),
                                cached_resolved_name: crate::ast::cache::NameCache::new(),
                                bound: crate::ast::binding::Bound::UNSET,
                            })),
                            expr.span,
                        );
                        if let Some((name_opt, dt, su)) = self.tagged_union_dt_of_expr(&prefix) {
                            // Ensure intermediate segments have no index selects that we skipped
                            if h.path[cut..].iter().all(|s| s.selects.is_empty()) {
                                for s in h.path[cut..].iter().rev() {
                                    chain.push(s.name.name.clone());
                                }
                                root_match = Some((name_opt, dt, su, prefix));
                                break;
                            }
                        }
                    }
                    break;
                }
                _ => break,
            }
        }
        let (base_opt, _root_dt, root_su, root_expr) = root_match?;
        chain.reverse();
        let first_m = chain.first()?.clone();
        let root_val = if let Some(ref b) = base_opt {
            self.get_local_or_signal(b)
                .unwrap_or_else(|| self.eval_expr(&root_expr))
        } else {
            self.eval_expr(&root_expr)
        };
        let mut cur_val = self.tagged_union_member_read(base_opt.as_deref(), &root_su, &root_val, &first_m);
        if self.saw_fatal && self.decode_tagged_union_val(&root_su, &root_val, base_opt.as_deref()).is_none_or(|d| d.1 != first_m) {
            return Some(cur_val);
        }
        let (_, _, root_members) = self.tagged_layout(&root_su);
        let mut cur_dt = root_members
            .iter()
            .find(|(n, _, _)| n == &first_m)
            .map(|(_, _, dt)| dt.clone())?;
        for seg in &chain[1..] {
            if let Some(next_su) = self.resolve_tagged_su(&cur_dt) {
                let next_val = self.tagged_union_member_read(None, &next_su, &cur_val, seg);
                let (_, _, next_members) = self.tagged_layout(&next_su);
                cur_dt = next_members
                    .iter()
                    .find(|(n, _, _)| n == seg)
                    .map(|(_, _, dt)| dt.clone())?;
                cur_val = next_val;
            } else if let Some(fields) = super::elaborate::flatten_struct_fields(
                &cur_dt,
                &self.module.parameters,
                &self.module.typedefs,
                &self.module.typedef_types,
            ) && let Some((_, off, w)) = fields.iter().find(|(n, _, _)| n == seg)
            {
                let mut sub = cur_val.range_select((off + w - 1) as usize, *off as usize);
                if let DataType::Struct(st) = self.resolve_dt(&cur_dt)
                    && let Some(m) = st.members.iter().find(|m| m.declarators.iter().any(|d| d.name.name == *seg))
                {
                    sub.is_signed =
                        super::elaborate::is_type_signed_resolved(&m.data_type, &self.module.typedef_types);
                    cur_dt = m.data_type.clone();
                }
                cur_val = sub;
            } else {
                let DataType::Struct(st) = self.resolve_dt(&cur_dt) else {
                    return None;
                };
                if !Self::spreads_member_wise(&st) {
                    return None;
                }
                let leaves: HashMap<String, Value> =
                    self.split_packed_struct("", &st, &cur_val).into_iter().collect();
                cur_val = leaves.get(&format!(".{}", seg))?.clone();
                if let Some(m) = st.members.iter().find(|m| m.declarators.iter().any(|d| d.name.name == *seg)) {
                    cur_val.is_signed =
                        super::elaborate::is_type_signed_resolved(&m.data_type, &self.module.typedef_types);
                    cur_dt = m.data_type.clone();
                }
            }
        }
        Some(cur_val)
    }

    /// Declared bit width of a tagged union member expression (`$bits(u.Val)` -> 8, not 9).
    pub(super) fn tagged_union_member_width_of_expr(&mut self, arg: &Expression) -> Option<u32> {
        if !self.design_has_tagged_unions() {
            return None;
        }
        let mut chain: Vec<String> = Vec::new();
        let mut cur_dt: Option<DataType> = None;
        let mut cur = Self::unparen(arg);
        loop {
            match &cur.kind {
                ExprKind::MemberAccess(bx_member_access2) => {let (base, member) = (&bx_member_access2.expr, &bx_member_access2.member);
                    chain.push(member.name.clone());
                    let b = Self::unparen(base);
                    if let Some((_, dt, _)) = self.tagged_union_dt_of_expr(b) {
                        cur_dt = Some(dt);
                        break;
                    }
                    cur = b;
                }
                ExprKind::Ident(h) if h.path.len() >= 2 => {
                    for cut in (1..h.path.len()).rev() {
                        let prefix = Expression::new(
                            ExprKind::Ident(Box::new(crate::ast::expr::HierarchicalIdentifier {
                                root: h.root,
                                module_scoped: h.module_scoped,
                                path: h.path[..cut].to_vec(),
                                span: h.span,
                                cached_signal_id: crate::ast::cache::SignalCache::new(None),
                                cached_resolved_name: crate::ast::cache::NameCache::new(),
                                bound: crate::ast::binding::Bound::UNSET,
                            })),
                            arg.span,
                        );
                        if let Some((_, dt, _)) = self.tagged_union_dt_of_expr(&prefix)
                            && h.path[cut..].iter().all(|s| s.selects.is_empty())
                        {
                            for s in h.path[cut..].iter().rev() {
                                chain.push(s.name.name.clone());
                            }
                            cur_dt = Some(dt);
                            break;
                        }
                    }
                    break;
                }
                _ => break,
            }
        }
        let mut dt = cur_dt?;
        chain.reverse();
        for seg in chain {
            let DataType::Struct(st) = self.resolve_dt(&dt) else {
                return None;
            };
            let (m, d) = st
                .members
                .iter()
                .find_map(|m| m.declarators.iter().find(|d| d.name.name == seg).map(|d| (m, d)))?;
            let dims = self.member_dims(&m.data_type, &d.dimensions);
            let _ = dims;
            dt = m.data_type.clone();
        }
        let w = super::elaborate::resolve_type_width_with_typedef_dims(
            &dt,
            Some(&self.module.parameters),
            Some(&self.module.typedefs),
            &self.module.typedef_types,
            &self.module.typedef_unpacked_dims,
        );
        Some(w)
    }

    /// Format a tagged union value for `%p` (`'{tagged <Tag>:<rendered>}` or `'{tagged <Tag>:void}`).
    pub(super) fn render_p_tagged_union_val(
        &mut self,
        v: &Value,
        su: &crate::ast::types::StructUnionType,
        storage_hint: Option<&str>,
    ) -> String {
        if let Some((_, tag, mw, mdt)) = self.decode_tagged_union_val(su, v, storage_hint) {
            if matches!(self.resolve_dt(&mdt), DataType::Void(_)) || mw == 0 {
                return format!("'{{tagged {tag}:void}}");
            }
            let mv = self.extract_tagged_member_value(v, mw, &mdt, storage_hint);
            let rendered = match self.resolve_dt(&mdt) {
                DataType::Struct(inner_su) if inner_su.tagged => {
                    self.render_p_tagged_union_val(&mv, &inner_su, storage_hint)
                }
                DataType::Struct(inner_su) if inner_su.packed => self.render_p_packed(&mv, &inner_su),
                DataType::Struct(inner_su) => self
                    .render_p_plain_struct_value(&inner_su, &mv)
                    .unwrap_or_else(|| mv.to_dec_string()),
                _ => self.render_p_value_typed(&mv, &mdt),
            };
            return format!("'{{tagged {tag}:{rendered}}}");
        }
        "'{}".to_string()
    }

    /// Format an arbitrary expression as `%p` if its declared type is a tagged union.
    pub(super) fn render_p_tagged_union_expr(&mut self, arg: &Expression) -> Option<String> {
        let (hint, _, su) = self.tagged_union_dt_of_expr(arg)?;
        let v = if let Some(ref n) = hint {
            self.get_local_or_signal(n).unwrap_or_else(|| self.eval_expr(arg))
        } else {
            self.eval_expr(arg)
        };
        Some(self.render_p_tagged_union_val(&v, &su, hint.as_deref()))
    }

    /// Whether `e` is shaped like a locator call (`q.find with (..)`,
    /// `q.unique()`), without resolving its receiver.
    pub(super) fn ends_in_locator(e: &Expression) -> bool {
        match &e.kind {
            ExprKind::Paren(inner) => Self::ends_in_locator(inner),
            ExprKind::WithClause { expr, .. } => Self::ends_in_locator(expr),
            ExprKind::Call(bx_call1) => { let func = &bx_call1.func; Self::ends_in_locator(func) },
            ExprKind::MemberAccess(bx_member_access3) => { let member = &bx_member_access3.member; Self::is_locator_method(&member.name) },
            ExprKind::Ident(h) => {
                h.path.len() >= 2 && Self::is_locator_method(&h.path[h.path.len() - 1].name.name)
            }
            _ => false,
        }
    }

    /// IEEE 1800-2017 §7.12.1 array LOCATOR methods. They select elements and
    /// RETURN a queue — none of them modifies the source array.
    pub(super) fn is_locator_method(m: &str) -> bool {
        matches!(
            m,
            "find"
                | "find_index"
                | "find_first"
                | "find_first_index"
                | "find_last"
                | "find_last_index"
                | "min"
                | "max"
                | "unique"
                | "unique_index"
        )
    }

    /// §8.10: is this BARE name, in the CURRENT scope, a class-typed
    /// receiver holding a live object? Such a receiver dispatches its USER
    /// methods — never a collection builtin — even when an outer call
    /// frame or the module scope registered a same-named queue (UVM's
    /// `paths`/`queue` locals made `paths.size()` on a fresh uvm_queue
    /// handle report another subroutine's element count).
    pub(super) fn bare_receiver_is_class_handle(&self, name: &str) -> bool {
        // The most recent DECLARATION binding wins: a method-local bound to
        // an enum typedef (`uvm_severity s;`) is an enum value even when the
        // flat `var_class_types` map holds a class type for the same bare
        // name from another scope, and even when its small integer payload
        // matches a live heap index — that exact collision dispatched UVM's
        // severity walk to heap object #1 (a uvm_callbacks_base) whenever
        // s==1, so the report summary lost its zero-count severity rows.
        if self
            .var_typedef_types
            .get(name)
            .is_some_and(|tn| self.module.enum_members.contains_key(tn))
        {
            return false;
        }
        let statically_class_typed = self.local_class_type_of(name).is_some()
            || self.this_stack.last().copied().flatten().is_some_and(|h| {
                self.class_prop_type_name(h, name).is_some_and(|tn| {
                    self.module.classes.contains_key(&tn)
                        || tn
                            .split('#')
                            .next()
                            .is_some_and(|b| self.module.classes.contains_key(b))
                })
            })
            || (self.dyn_name_lookup(name).is_none() && self.var_class_types.contains_key(name));
        statically_class_typed
            && self
                .eval_ident_handle(name)
                .is_some_and(|h| h != 0 && self.heap.get(h).and_then(|o| o.as_ref()).is_some())
    }

    /// Resolve a locator receiver's STORAGE name (§7.12.1). The parse-level
    /// name is not the storage key for two common shapes: a subroutine-local
    /// queue lives under its per-process rename, and a class-member
    /// collection lives at `<handle>#<member>` — this-relative for the bare
    /// name, or reached through object handles for `obj.member`. Without
    /// this, a locator on a class-member queue saw size 0 and every
    /// `find*`/`unique`/`min`/`max` inside a class method returned empty
    /// (UVM's `grant_queued_locks` then mistook a REQ entry for a leading
    /// lock and granted arbitration no driver asked for).
    pub(super) fn resolve_locator_storage(&self, name: &str) -> String {
        let registered = |s: &Self, n: &str| {
            s.has_array_entry(n)
                || s.has_array_2d_or_nd(n)
                || s.has_dynamic_array(n)
                || s.is_associative_array(n)
        };
        // §8.10: inside a method a bare name that is a collection property
        // of `this` names the object's store, ahead of a module or package
        // collection registered under the same bare name. A subroutine-local
        // collection (`local_dyn`) shadows the module/package one first.
        if !name.contains('.')
            && let Some(r) = self.dyn_name_lookup(name)
        {
            return r.to_string();
        }
        if registered(self, name) {
            if !name.contains('.')
                && self.this_stack.last().copied().flatten().is_some()
                && let Some(r) = self.instance_assoc_member(name)
            {
                return r;
            }
            return name.to_string();
        }
        if !name.contains('.') {
            if let Some(r) = self.instance_assoc_member(name) {
                return r;
            }
            return name.to_string();
        }
        // `obj.member` / `a.b.member`: walk handles through the heap.
        let segs: Vec<&str> = name.split('.').collect();
        let mut handle: usize = match segs[0] {
            "this" | "super" => self.this_stack.last().copied().flatten().unwrap_or(0),
            head => self.eval_ident_handle(head).unwrap_or(0),
        };
        if handle == 0 {
            return name.to_string();
        }
        for seg in &segs[1..segs.len() - 1] {
            let next = self
                .heap
                .get(handle)
                .and_then(|o| o.as_ref())
                .and_then(|i| i.read_prop(*seg))
                .and_then(|v| v.to_u64())
                .unwrap_or(0) as usize;
            if next == 0 {
                return name.to_string();
            }
            handle = next;
        }
        self.handle_collection_name(handle, segs[segs.len() - 1])
            .unwrap_or_else(|| name.to_string())
    }

    /// The declared top-level bounds `(lo, hi, descending)` of a fixed unpacked
    /// array (1-D or multi-D), or `None` for a queue, dynamic, or associative array.
    pub(super) fn fixed_array_top_bounds(&self, name: &str) -> Option<(i64, i64, bool)> {
        if self.module.dynamic_arrays.contains(name) || self.is_associative_array(name) {
            return None;
        }
        if let Some((dims, _)) = self.unpacked_decl_shape(name)
            && let Some(&(l, r)) = dims.first()
        {
            let desc = l > r
                || (l == r && self.is_descending_array(name));
            return Some((l.min(r), l.max(r), desc));
        }
        if let Some(&(lo, hi, _)) = self.module.arrays.get(name) {
            let desc = self.is_descending_array(name);
            return Some((lo.min(hi), lo.max(hi), desc));
        }
        if let Some(((l, r), _, _)) = self.array_2d_opt(name) {
            let desc = self
                .unpacked_decl_dims_opt(name)
                .and_then(|d| d.first())
                .is_some_and(|&(dl, dr)| dl > dr);
            return Some((l.min(r), l.max(r), desc));
        }
        if let Some((dims, _)) = self.array_nd_opt(name)
            && let Some(&(l, r)) = dims.first()
        {
            let desc = self
                .unpacked_decl_dims_opt(name)
                .and_then(|d| d.first())
                .is_some_and(|&(dl, dr)| dl > dr);
            return Some((l.min(r), l.max(r), desc));
        }
        None
    }

    /// Suffixes for dimensions `1..` of a multi-dimensional fixed array `name`
    /// (`[0]`, `[1]`, ... for 2-D), or `None` when `name` is 1-D.
    pub(super) fn fixed_array_row_suffixes(&self, name: &str) -> Option<Vec<String>> {
        if let Some((a, b, _)) = self.array_2d_opt(name) {
            return Some(self.nd_ordered_suffixes(name, &[a, b], 1));
        }
        if let Some((shape, _)) = self.array_nd_opt(name)
            && shape.len() >= 2
        {
            return Some(self.nd_ordered_suffixes(name, shape, 1));
        }
        None
    }

    /// The next fixed dimension of an array or selected row (§7.12.3).
    pub(super) fn fixed_reduction_dimension<'n>(
        &self,
        name: &'n str,
    ) -> Option<(&'n str, (i64, i64), bool)> {
        self.fixed_reduction_dimension_dir(name)
            .map(|(root, bounds, rows, _desc)| (root, bounds, rows))
    }

    fn fixed_reduction_dimension_dir<'n>(
        &self,
        name: &'n str,
    ) -> Option<(&'n str, (i64, i64), bool, bool)> {
        let mut root = name;
        let mut depth = 0;
        loop {
            let shape = if let Some((outer, inner, _)) = self.array_2d_opt(root) {
                Some(([outer, inner].get(depth).copied()?, depth == 0))
            } else if let Some((dims, _)) = self.array_nd_opt(root) {
                Some((*dims.get(depth)?, depth + 1 < dims.len()))
            } else if depth == 0 {
                self.array_bounds_opt(root)
                    .map(|(lo, hi, _)| ((lo, hi), false))
            } else {
                None
            };
            if let Some((bounds, rows)) = shape {
                if depth == 0 && self.has_dynamic_array(root) {
                    return Some((root, (0, self.get_queue_size(root) as i64 - 1), rows, false));
                }
                let (left, right) = bounds;
                let desc = self
                    .unpacked_decl_dims_opt(root)
                    .and_then(|d| d.get(depth))
                    .map(|&(dl, dr)| dl > dr)
                    .unwrap_or_else(|| {
                        left > right
                            || (depth == 0 && self.is_descending_array(root))
                    });
                return Some((root, (left.min(right), left.max(right)), rows, desc));
            }
            let (parent, index) = root.strip_suffix(']')?.rsplit_once('[')?;
            index.parse::<i64>().ok()?;
            root = parent;
            depth += 1;
        }
    }

    /// Element storage names in a reduction. Fixed dimensions retain their
    /// declared index values and associative arrays visit populated keys.
    pub(super) fn reduction_elem_names(&self, obj: &str) -> Vec<String> {
        if self.is_associative_array(obj) {
            self.assoc_top_level_keys(obj)
                .into_iter()
                .map(|k| format!("{}[{}]", obj, k))
                .collect()
        } else if let Some((_, (lo, hi), _, desc)) = self.fixed_reduction_dimension_dir(obj) {
            if desc {
                (lo..=hi).rev().map(|i| format!("{obj}[{i}]")).collect()
            } else {
                (lo..=hi).map(|i| format!("{obj}[{i}]")).collect()
            }
        } else {
            (0..self.get_queue_size(obj))
                .map(|i| format!("{}[{}]", obj, i))
                .collect()
        }
    }

    /// Does `name` store a collection a `with`-clause reduction or sort can
    /// walk? A `<handle>#<member>` class collection counts.
    pub(super) fn is_with_receiver_storage(&self, name: &str) -> bool {
        self.has_array_entry(name)
            || self.has_array_2d_or_nd(name)
            || self.has_dynamic_array(name)
            || name.contains('#')
            || self.is_associative_array(name)
    }

    pub(super) fn is_reduction_with_receiver(&self, name: &str, method: &str) -> bool {
        self.is_with_receiver_storage(name)
            || (Self::is_array_reduction(BuiltinM::classify(method))
                && self.fixed_reduction_dimension(name).is_some())
    }

    pub(super) fn reduction_row_alias(&self, name: &str) -> Option<&str> {
        let row = self.item_alias.as_deref()?;
        if name != self.locator_iter {
            return None;
        }
        self.fixed_reduction_dimension(row)?;
        Some(row)
    }

    /// Check if `func` (and `args`) is a §7.12.4 iterator `.index([dim])` call
    /// or bare `.index` member access, or a reduction method on a row iterator.
    pub(super) fn reduction_iterator_method_with_args(
        &mut self,
        func: &Expression,
        args: &[Expression],
    ) -> Option<Value> {
        let (receiver, method) = match &func.kind {
            ExprKind::Ident(h) if h.root.is_none() => {
                let [receiver, method] = h.path.as_slice() else {
                    return None;
                };
                if !receiver.selects.is_empty() || !method.selects.is_empty() {
                    return None;
                }
                (&receiver.name.name, &method.name.name)
            }
            ExprKind::MemberAccess(bx_member_access4) => {let (expr, member) = (&bx_member_access4.expr, &bx_member_access4.member);
                let ExprKind::Ident(h) = &expr.kind else {
                    return None;
                };
                let [receiver] = h.path.as_slice() else {
                    return None;
                };
                if h.root.is_some() || !receiver.selects.is_empty() {
                    return None;
                }
                (&receiver.name.name, &member.name)
            }
            _ => return None,
        };
        if !self.with_iter_indices.is_empty() && args.len() <= 1 {
            if let Some(pos) = self
                .with_iter_indices
                .iter()
                .rposition(|(it, custom_idx, _, _)| {
                    it == receiver
                        && (custom_idx.as_deref() == Some(method.as_str()) || method == "index")
                })
            {
                let default_ix = self.with_iter_indices[pos].2.clone();
                if let Some(dim_arg) = args.first() {
                    let dv = self.eval_expr(dim_arg);
                    if let Some(d) = dv.to_i64()
                        && d >= 1
                    {
                        let d_idx = (d - 1) as usize;
                        if d_idx == 0 {
                            return Some(default_ix);
                        }
                        if let Some((_, _, v, _)) = self.with_iter_indices.get(d_idx) {
                            return Some(v.clone());
                        }
                    }
                }
                return Some(default_ix);
            }
        }
        if !args.is_empty() {
            return None;
        }
        self.item_alias.as_ref()?;
        let op = BuiltinM::classify(method);
        if !Self::is_array_reduction(op) {
            return None;
        }
        let row = self.reduction_row_alias(receiver)?.to_string();
        let (_, _, contains_rows) = self.fixed_reduction_dimension(&row)?;
        (!contains_rows).then(|| self.reduce_array(&row, op))
    }

    pub(super) fn reduction_iterator_method(&self, func: &Expression) -> Option<Value> {
        let (receiver, method) = match &func.kind {
            ExprKind::Ident(h) if h.root.is_none() => {
                let [receiver, method] = h.path.as_slice() else {
                    return None;
                };
                if !receiver.selects.is_empty() || !method.selects.is_empty() {
                    return None;
                }
                (&receiver.name.name, &method.name.name)
            }
            ExprKind::MemberAccess(bx_member_access5) => {let (expr, member) = (&bx_member_access5.expr, &bx_member_access5.member);
                let ExprKind::Ident(h) = &expr.kind else {
                    return None;
                };
                let [receiver] = h.path.as_slice() else {
                    return None;
                };
                if h.root.is_some() || !receiver.selects.is_empty() {
                    return None;
                }
                (&receiver.name.name, &member.name)
            }
            _ => return None,
        };
        if !self.with_iter_indices.is_empty() {
            if let Some((_, _, ix, _)) =
                self.with_iter_indices
                    .iter()
                    .rev()
                    .find(|(it, custom_idx, _, has_idx_field)| {
                        it == receiver
                            && (custom_idx.as_deref() == Some(method.as_str())
                                || (method == "index" && !*has_idx_field))
                    })
            {
                return Some(ix.clone());
            }
        }
        self.item_alias.as_ref()?;
        let op = BuiltinM::classify(method);
        if !Self::is_array_reduction(op) {
            return None;
        }
        let row = self.reduction_row_alias(receiver)?;
        let (_, _, contains_rows) = self.fixed_reduction_dimension(row)?;
        (!contains_rows).then(|| self.reduce_array(row, op))
    }

    /// Clean up any intermediate `@locator#N` temporaries created during
    /// chained locator evaluation.
    pub(super) fn cleanup_chained_locator_temps(&mut self) {
        if self.chained_locator_temps.is_empty() {
            return;
        }
        let temps = std::mem::take(&mut self.chained_locator_temps);
        for t in temps {
            self.cleanup_dyn_storage(&t);
        }
    }

    /// `(array, method, filter, iter_name)` when `e` is a locator call on an
    /// array/queue, with or without a `with (...)` clause. `q.min()` parses as
    /// a Call, while `q.min` (no parens) parses as a 2-segment identifier.
    /// If a 2nd index argument `find(it, idx)` is present, `iter_name` encodes
    /// `"it\x00idx"`.
    pub(super) fn locator_call(
        &mut self,
        e: &Expression,
    ) -> Option<(String, String, Option<Expression>, Option<String>)> {
        // `(a.find with (..))[k]` parenthesizes the whole locator; strip it.
        let mut e = e;
        while let ExprKind::Paren(inner) = &e.kind {
            e = inner;
        }
        let (inner, filter) = match &e.kind {
            ExprKind::WithClause { expr, filter } => (expr.as_ref(), Some((**filter).clone())),
            _ => (e, None),
        };
        // A custom iterator name from `find(x) with (x > 3)` (and optional 2nd
        // index argument `find(x, idx)`).
        let mut iter_name: Option<String> = None;
        let target = match &inner.kind {
            ExprKind::Call(bx_call2) => {let (func, args) = (&bx_call2.func, &bx_call2.args);
                if let Some(a0) = args.first()
                    && let ExprKind::Ident(h) = &a0.kind
                    && h.path.len() == 1
                    && h.path[0].selects.is_empty()
                {
                    let mut nm = h.path[0].name.name.clone();
                    if let Some(a1) = args.get(1)
                        && let ExprKind::Ident(h1) = &a1.kind
                        && h1.path.len() == 1
                        && h1.path[0].selects.is_empty()
                    {
                        nm.push('\x00');
                        nm.push_str(&h1.path[0].name.name);
                    }
                    iter_name = Some(nm);
                }
                func.as_ref()
            }
            _ => inner,
        };
        // Flatten a receiver of Ident / nested-MemberAccess segments to a
        // dotted path (`s.arb_q.find` parses as MemberAccess{MemberAccess}).
        fn flatten_dotted(sim: &Simulator, e: &Expression) -> Option<String> {
            match &e.kind {
                ExprKind::Ident(h) if h.path.iter().all(|s| s.selects.is_empty()) => {
                    Some(sim.resolve_hier_name(h).into_owned())
                }
                ExprKind::MemberAccess(bx_member_access6) => {let (expr, member) = (&bx_member_access6.expr, &bx_member_access6.member);
                    Some(format!("{}.{}", flatten_dotted(sim, expr)?, member.name))
                }
                _ => None,
            }
        }
        let (arr, mname) = match &target.kind {
            ExprKind::MemberAccess(bx_member_access7) => {let (expr, member) = (&bx_member_access7.expr, &bx_member_access7.member);
                // §8.10, §8.23: a specialization's static handle can
                // declare its own min/max. A storage key containing '#'
                // alone does not identify a collection in this case.
                if Self::is_locator_method(&member.name)
                    && let ExprKind::MemberAccess(recv) = &expr.kind
                    && let Some((class, _)) = Self::extract_call_spec(&recv.expr)
                    && self.class_declares_static_scalar(&class, &recv.member.name)
                {
                    return None;
                }
                let arr = match flatten_dotted(self, expr) {
                    Some(a) => a,
                    // Chained locator receiver: `a.find(x) with (...).unique()`
                    None if Self::is_locator_method(&member.name)
                        && Self::ends_in_locator(expr) =>
                    {
                        let (inner_arr, inner_m, inner_f, inner_it) = self.locator_call(expr)?;
                        let picks = self.locator_indices_named(
                            &inner_arr,
                            &inner_m,
                            inner_f.as_ref(),
                            inner_it.as_deref(),
                        );
                        let tmp = self.materialize_locator_temp(&inner_arr, &inner_m, &picks);
                        self.chained_locator_temps.push(tmp.clone());
                        tmp
                    }
                    // A receiver reached through selects — a struct's
                    // dynamic member (`fa[1].q`), an element of a fixed
                    // array of queues (`q3[1]`, `s.sp[2]`), a row of a
                    // nested collection (`m["a"]`) — names its store
                    // through the collection resolvers.
                    None if Self::is_locator_method(&member.name) => self
                        .expr_assoc_name(expr)
                        .or_else(|| self.coll_elem_expr_key(expr))
                        .or_else(|| self.flat_member_name(expr))?,
                    None => return None,
                };
                (arr, member.name.clone())
            }
            // `q.find` flattens to a 2-seg Ident; `s.arb_q.find` to 3-seg.
            // The last segment is the method, the rest the receiver path.
            ExprKind::Ident(h)
                if h.path.len() >= 2 && h.path.iter().all(|s| s.selects.is_empty()) =>
            {
                // Chained parenless locators (`a.unique.min`): if the segment
                // before the last is itself a locator method, evaluate the prefix!
                if h.path.len() >= 3
                    && Self::is_locator_method(&h.path[h.path.len() - 1].name.name)
                    && Self::is_locator_method(&h.path[h.path.len() - 2].name.name)
                {
                    let mut prefix = h.clone();
                    let last_m = prefix.path.pop().unwrap().name.name;
                    let prefix_expr = Expression::new(ExprKind::Ident(Box::new(*prefix)), e.span);
                    let (inner_arr, inner_m, inner_f, inner_it) =
                        self.locator_call(&prefix_expr)?;
                    let picks = self.locator_indices_named(
                        &inner_arr,
                        &inner_m,
                        inner_f.as_ref(),
                        inner_it.as_deref(),
                    );
                    let tmp = self.materialize_locator_temp(&inner_arr, &inner_m, &picks);
                    self.chained_locator_temps.push(tmp.clone());
                    (tmp, last_m)
                } else {
                    // §26.3: `P::q.max()` names the package queue `q`, stored
                    // under its bare name (see `flat_member_name`).
                    let skip = usize::from(
                        h.path.len() >= 3
                            && self.module.packages.contains(&h.path[0].name.name)
                            && !self
                                .signal_name_to_id
                                .contains_key(h.path[0].name.name.as_str())
                            && !self.sig_contains_key(&h.path[0].name.name),
                    );
                    let base = h.path[skip..h.path.len() - 1]
                        .iter()
                        .map(|s| s.name.name.as_str())
                        .collect::<Vec<_>>()
                        .join(".");
                    (base, h.path.last().unwrap().name.name.clone())
                }
            }
            _ => return None,
        };
        if !Self::is_locator_method(&mname) {
            return None;
        }
        let arr = self.resolve_locator_storage(&arr);
        // A `<handle>#member` / `@local#N` result is already verified as a
        // collection by its resolver; anything else must be registered.
        if arr.contains('#')
            || self.has_array_entry(&arr)
            || self.has_array_2d_or_nd(&arr)
            || self.has_dynamic_array(&arr)
            || self.is_associative_array(&arr)
        {
            Some((arr, mname, filter, iter_name))
        } else {
            None
        }
    }

    pub(super) fn split_iter_and_idx(raw: Option<&str>) -> (Option<&str>, Option<&str>) {
        match raw {
            Some(s) => match s.split_once('\x00') {
                Some((it, ix)) => (Some(it), Some(ix)),
                None => (Some(s), None),
            },
            None => (None, None),
        }
    }

    pub(super) fn locator_indices_named(
        &mut self,
        arr: &str,
        method: &str,
        filter: Option<&Expression>,
        raw_iter_name: Option<&str>,
    ) -> LocatorPicks {
        let (iter_name, idx_arg) = Self::split_iter_and_idx(raw_iter_name);
        // §7.12.1: an associative array is searched in first()/next() key
        // order (§7.9); picks index that key list.
        let assoc = self.is_associative_array(arr).then(|| {
            (
                self.assoc_top_level_keys_shared(arr),
                self.assoc_key_ty(arr),
            )
        });
        let fixed = if assoc.is_none() {
            self.fixed_array_top_bounds(arr)
        } else {
            None
        };
        let size = match (&assoc, fixed) {
            (Some((k, _)), _) => k.len(),
            (None, Some((lo, hi, _))) => (hi - lo + 1).max(0) as usize,
            (None, None) => self.get_queue_size(arr) as usize,
        };
        if size == 0 {
            return LocatorPicks {
                assoc,
                fixed,
                picks: Vec::new(),
            };
        }
        let elem_su = self.queue_elem_struct(arr);
        let pfields = if elem_su.is_none() {
            self.coll_packed_elem_fields(arr)
        } else {
            None
        };
        let psigns = pfields
            .as_ref()
            .map(|f| self.coll_packed_elem_field_signs(arr, f))
            .unwrap_or_default();
        let has_idx_field = elem_su.as_ref().is_some_and(|su| {
            su.members
                .iter()
                .any(|m| m.declarators.iter().any(|d| d.name.name == "index"))
        }) || pfields
            .as_ref()
            .is_some_and(|fs| fs.iter().any(|(f, _, _)| f == "index"));

        let it = iter_name.unwrap_or("item");
        let idx_m = idx_arg.unwrap_or("index");
        let it_index_key = format!("{}.{}", it, idx_m);
        let default_index_key = (idx_arg.is_some() && !has_idx_field)
            .then(|| format!("{}.index", it));
        let pfield_keys: Vec<String> = pfields
            .as_ref()
            .map(|fs| fs.iter().map(|(fname, _, _)| format!("{}.{}", it, fname)).collect())
            .unwrap_or_default();

        let pushed_frame = if self.local_stack.is_empty() {
            self.push_local_frame(HashMap::default());
            true
        } else {
            false
        };
        let saved_it = self.local_stack.last().and_then(|f| f.get(it).cloned());
        let saved_it_index = self
            .local_stack
            .last()
            .and_then(|f| f.get(&it_index_key).cloned());
        let saved_default_index = default_index_key
            .as_ref()
            .and_then(|k| self.local_stack.last()?.get(k).cloned());
        let saved_bare_idx = idx_arg.and_then(|k| self.local_stack.last()?.get(k).cloned());

        let saved_alias = self.item_alias.take();
        let saved_iter = std::mem::replace(&mut self.locator_iter, it.to_string());
        let with_class = self.bind_with_iter_class(arr, iter_name);
        self.with_iter_indices.push((
            it.to_string(),
            idx_arg.map(str::to_string),
            Value::zero(32),
            has_idx_field,
        ));

        let is_first = matches!(method, "find_first" | "find_first_index");
        let is_last = matches!(method, "find_last" | "find_last_index");
        let keyed = matches!(method, "min" | "max" | "unique" | "unique_index");
        let mut keys: Vec<Value> = Vec::with_capacity(if keyed { size } else { 0 });
        let mut picked_direct: Vec<usize> = Vec::new();

        let mut elem_buf = String::with_capacity(arr.len() + 16);
        let bind_and_eval = |sim: &mut Self, i: usize, elem_buf: &mut String| -> (Value, Option<Value>) {
            let decl_idx = match fixed {
                Some((_lo, hi, true)) => hi - i as i64,
                Some((lo, _hi, false)) => lo + i as i64,
                None => i as i64,
            };
            elem_buf.clear();
            match &assoc {
                Some((k, _)) => {
                    let _ = std::fmt::Write::write_fmt(elem_buf, format_args!("{}[{}]", arr, k[i]));
                }
                None => {
                    let _ = std::fmt::Write::write_fmt(elem_buf, format_args!("{}[{}]", arr, decl_idx));
                }
            }
            if elem_su.is_some() {
                sim.item_alias = Some(elem_buf.clone());
            }
            let v = if let Some((k, _)) = &assoc {
                sim.assoc_get_by_canon(arr, &k[i])
                    .unwrap_or_else(|| Value::zero(32))
            } else {
                sim.get_signal_value_by_name(elem_buf)
                    .unwrap_or_else(|| Value::zero(32))
            };
            let ix = match &assoc {
                Some((k, ty)) => ty.value(&k[i]),
                None => int_index_i64(decl_idx),
            };
            if let Some(top) = sim.with_iter_indices.last_mut() {
                top.2 = ix.clone();
            }
            if let Some(f) = sim.local_stack.last_mut() {
                let f = f.make_mut();
                if let Some(slot) = f.get_mut(it) {
                    *slot = v.clone();
                } else {
                    f.insert(it.to_string(), v.clone());
                }
                if idx_arg.is_some() || !has_idx_field {
                    if let Some(slot) = f.get_mut(&it_index_key) {
                        *slot = ix.clone();
                    } else {
                        f.insert(it_index_key.clone(), ix.clone());
                    }
                }
                if let Some(def_k) = &default_index_key {
                    if let Some(slot) = f.get_mut(def_k) {
                        *slot = ix.clone();
                    } else {
                        f.insert(def_k.clone(), ix.clone());
                    }
                }
                if let Some(bare_ix) = idx_arg {
                    if let Some(slot) = f.get_mut(bare_ix) {
                        *slot = ix;
                    } else {
                        f.insert(bare_ix.to_string(), ix);
                    }
                }
                if let Some(fields) = &pfields {
                    for (k, (_, off, w)) in fields.iter().enumerate() {
                        let mut slice = v.range_select((off + w - 1) as usize, *off as usize);
                        slice.is_signed = psigns.get(k).copied().unwrap_or(false);
                        if let Some(slot) = f.get_mut(&pfield_keys[k]) {
                            *slot = slice;
                        } else {
                            f.insert(pfield_keys[k].clone(), slice);
                        }
                    }
                }
            }
            let fv = filter.map(|f| sim.eval_expr(f));
            (v, fv)
        };

        // Short-circuit `find_first*` (forward) and `find_last*` (reverse) on first match.
        if is_first {
            for i in 0..size {
                let (_v, fv) = bind_and_eval(self, i, &mut elem_buf);
                if fv.is_none_or(|v| v.is_true()) {
                    picked_direct.push(i);
                    break;
                }
            }
        } else if is_last {
            for i in (0..size).rev() {
                let (_v, fv) = bind_and_eval(self, i, &mut elem_buf);
                if fv.is_none_or(|v| v.is_true()) {
                    picked_direct.push(i);
                    break;
                }
            }
        } else {
            for i in 0..size {
                let (v, fv) = bind_and_eval(self, i, &mut elem_buf);
                match fv {
                    Some(fv) => {
                        if !keyed && fv.is_true() {
                            picked_direct.push(i);
                        }
                        if keyed {
                            keys.push(fv);
                        }
                    }
                    None => {
                        if !keyed {
                            picked_direct.push(i);
                        }
                        if keyed {
                            keys.push(v);
                        }
                    }
                }
            }
        }

        self.with_iter_indices.pop();
        if let Some(f) = self.local_stack.last_mut() {
            let f = f.make_mut();
            for pk in &pfield_keys {
                f.remove(pk);
            }
            match saved_it {
                Some(v) => {
                    f.insert(it.to_string(), v);
                }
                None => {
                    f.remove(it);
                }
            }
            match saved_it_index {
                Some(v) => {
                    f.insert(it_index_key, v);
                }
                None => {
                    f.remove(&it_index_key);
                }
            }
            if let Some(def_k) = default_index_key {
                match saved_default_index {
                    Some(v) => {
                        f.insert(def_k, v);
                    }
                    None => {
                        f.remove(&def_k);
                    }
                }
            }
            if let Some(bare_ix) = idx_arg {
                match saved_bare_idx {
                    Some(v) => {
                        f.insert(bare_ix.to_string(), v);
                    }
                    None => {
                        f.remove(bare_ix);
                    }
                }
            }
        }
        self.item_alias = saved_alias;
        self.locator_iter = saved_iter;
        self.unbind_with_iter_class(with_class);
        if pushed_frame {
            self.pop_local_frame();
        }

        let is_str = if keyed {
            match filter {
                Some(f) => {
                    let bare_elem = matches!(&f.kind, ExprKind::Ident(h)
                        if h.path.len() == 1 && h.path[0].name.name == it);
                    self.expr_is_string_valued(f)
                        || (bare_elem
                            && (self.is_string_collection(arr)
                                || self.class_coll_holds_strings(arr)))
                        || self.sort_key_is_string(arr, f, iter_name)
                }
                None => self.is_string_collection(arr) || self.class_coll_holds_strings(arr),
            }
        } else {
            false
        };

        let picked: Vec<usize> = match method {
            "find" | "find_index" | "find_first" | "find_first_index" | "find_last"
            | "find_last_index" => picked_direct,
            "min" => {
                let k = OrderKeys::of_typed(&keys, is_str);
                (0..size).min_by(|&i, &j| k.cmp(i, j)).into_iter().collect()
            }
            "max" => {
                let k = OrderKeys::of_typed(&keys, is_str);
                (0..size).max_by(|&i, &j| k.cmp(i, j)).into_iter().collect()
            }
            "unique" | "unique_index" => OrderKeys::first_of_each_4state(&keys, is_str),
            _ => Vec::new(),
        };
        LocatorPicks {
            assoc,
            fixed,
            picks: picked,
        }
    }

    /// Write a locator result into the destination queue `dst`. The `_index`
    /// forms yield the indices themselves; the rest copy the elements
    /// (member-wise for unpacked structs).
    pub(super) fn materialize_locator(
        &mut self,
        dst: &str,
        arr: &str,
        method: &str,
        picks: &LocatorPicks,
    ) {
        let index_form = method.ends_with("_index");
        for i in 0..picks.len() {
            if index_form {
                let v = picks.index_value(i);
                self.set_signal_value_by_name(&format!("{}[{}]", dst, i), v);
            } else {
                self.queue_copy_elem(arr, picks.sel(i), dst, i as u64);
            }
        }
        self.set_queue_size(dst, picks.len() as u64);
        if !dst.starts_with("@locator#") {
            self.cleanup_chained_locator_temps();
        }
    }

    /// §7.12.1: a locator used inside an expression owns its result only
    /// until that expression consumes it. A unique key allows nested calls.
    pub(super) fn materialize_locator_temp(
        &mut self,
        arr: &str,
        method: &str,
        picks: &LocatorPicks,
    ) -> String {
        let tmp = format!("@locator#{}", self.next_dyn_id);
        self.next_dyn_id += 1;
        let index_form = method.ends_with("_index");
        let (ew, signed) = if index_form {
            if self.is_associative_array(arr) {
                match self.assoc_key_ty(arr) {
                    AssocKeyTy::Str => (8, false),
                    AssocKeyTy::Int { width, signed } => (width.max(1), signed),
                }
            } else {
                (32, true)
            }
        } else {
            self.array_elem_sign_width(arr)
        };
        class_metadata!(self.module.dynamic_arrays, insert(tmp.clone()));
        class_metadata!(self.module.arrays, insert(tmp.clone(), (0, -1, ew)));
        if signed {
            class_metadata!(self.signed_signals, insert(tmp.clone()));
        }
        if index_form {
            if self.is_associative_array(arr) && self.is_string_keyed_array(arr) {
                class_metadata!(self.string_signals, insert(tmp.clone()));
            } else {
                let dt = crate::ast::types::DataType::IntegerAtom {
                    kind: crate::ast::types::IntegerAtomType::Int,
                    signing: Some(if signed {
                        crate::ast::types::Signing::Signed
                    } else {
                        crate::ast::types::Signing::Unsigned
                    }),
                    span: crate::ast::Span::new(0, 0),
                };
                class_metadata!(self.module.var_decl_types, insert(tmp.clone(), dt));
            }
        } else {
            if self.is_string_collection(arr) || self.class_coll_holds_strings(arr) {
                class_metadata!(self.string_signals, insert(tmp.clone()));
            }
            if let Some(dt) = self.coll_elem_decl_type(arr) {
                class_metadata!(self.module.var_decl_types, insert(tmp.clone(), dt));
            }
            if let Some(fields) = self.module.packed_struct_fields.get(arr).cloned() {
                class_metadata!(self.module.packed_struct_fields, insert(tmp.clone(), fields));
            }
            if let Some(cls) = self.module.array_elem_class.get(arr).cloned() {
                class_metadata!(self.module.array_elem_class, insert(tmp.clone(), cls));
            }
        }
        self.materialize_locator(&tmp, arr, method, picks);
        if !index_form {
            let mut rows = Vec::new();
            if let Some(su) = self.queue_elem_struct(arr) {
                let members = self.struct_coll_suffixes(&su);
                for i in 0..picks.len() {
                    rows.extend(members.iter().map(|member| format!("{tmp}[{i}].{member}")));
                }
            } else {
                for i in 0..picks.len() {
                    let row = format!("{tmp}[{i}]");
                    if self.has_assoc_entry(&row) {
                        rows.push(row);
                    }
                }
            }
            if !rows.is_empty() {
                class_metadata!(self.local_coll_elems, insert(tmp.clone(), rows));
            }
        }
        self.cleanup_chained_locator_temps();
        tmp
    }

    /// IEEE 1800-2023 §7.12.5: evaluate `lvalue = arr.map([iter[, idx]]) with (expr)`.
    /// Supports queues, dynamic arrays, non-zero/descending fixed arrays, and
    /// associative arrays as both source and destination, including type-changing
    /// maps (`int` -> `string`, etc.), without hiding enclosing subroutine locals.
    pub(super) fn eval_array_map(&mut self, lvalue: &Expression, rvalue: &Expression) -> bool {
        let mut e = rvalue;
        while let ExprKind::Paren(inner) = &e.kind {
            e = inner;
        }
        let ExprKind::WithClause { expr: inner, filter } = &e.kind else {
            return false;
        };
        let mut raw_iter: Option<String> = None;
        let target = match &inner.kind {
            ExprKind::Call(bx_call3) => {let (func, args) = (&bx_call3.func, &bx_call3.args);
                if let Some(a0) = args.first()
                    && let ExprKind::Ident(h) = &a0.kind
                    && h.path.len() == 1
                    && h.path[0].selects.is_empty()
                {
                    let mut nm = h.path[0].name.name.clone();
                    if let Some(a1) = args.get(1)
                        && let ExprKind::Ident(h1) = &a1.kind
                        && h1.path.len() == 1
                        && h1.path[0].selects.is_empty()
                    {
                        nm.push('\x00');
                        nm.push_str(&h1.path[0].name.name);
                    }
                    raw_iter = Some(nm);
                }
                func.as_ref()
            }
            _ => inner.as_ref(),
        };
        fn flatten_dotted(sim: &Simulator, e: &Expression) -> Option<String> {
            match &e.kind {
                ExprKind::Ident(h) if h.path.iter().all(|s| s.selects.is_empty()) => {
                    Some(sim.resolve_hier_name(h).into_owned())
                }
                ExprKind::MemberAccess(bx_member_access8) => {let (expr, member) = (&bx_member_access8.expr, &bx_member_access8.member);
                    Some(format!("{}.{}", flatten_dotted(sim, expr)?, member.name))
                }
                _ => None,
            }
        }
        let arr_raw = match &target.kind {
            ExprKind::MemberAccess(bx_member_access9) if bx_member_access9.member.name == "map" => {let (expr, _member) = (&bx_member_access9.expr, &bx_member_access9.member);
                match flatten_dotted(self, expr) {
                    Some(a) => a,
                    None if Self::ends_in_locator(expr) => {
                        let Some((inner_arr, inner_m, inner_f, inner_it)) =
                            self.locator_call(expr)
                        else {
                            return false;
                        };
                        let picks = self.locator_indices_named(
                            &inner_arr,
                            &inner_m,
                            inner_f.as_ref(),
                            inner_it.as_deref(),
                        );
                        let tmp = self.materialize_locator_temp(&inner_arr, &inner_m, &picks);
                        self.chained_locator_temps.push(tmp.clone());
                        tmp
                    }
                    None => {
                        let Some(a) = self
                            .expr_assoc_name(expr)
                            .or_else(|| self.coll_elem_expr_key(expr))
                            .or_else(|| self.flat_member_name(expr))
                        else {
                            return false;
                        };
                        a
                    }
                }
            }
            ExprKind::Ident(h)
                if h.path.len() >= 2
                    && h.path.iter().all(|s| s.selects.is_empty())
                    && h.path.last().is_some_and(|s| s.name.name == "map") =>
            {
                let skip = usize::from(
                    h.path.len() >= 3
                        && self.module.packages.contains(&h.path[0].name.name)
                        && !self
                            .signal_name_to_id
                            .contains_key(h.path[0].name.name.as_str())
                        && !self.signals.contains_key(&h.path[0].name.name),
                );
                h.path[skip..h.path.len() - 1]
                    .iter()
                    .map(|s| s.name.name.as_str())
                    .collect::<Vec<_>>()
                    .join(".")
            }
            _ => return false,
        };
        let arr = self.resolve_locator_storage(&arr_raw);
        if !(arr.contains('#')
            || self.module.arrays.contains_key(&arr)
            || self.has_array_2d_or_nd(&arr)
            || self.module.dynamic_arrays.contains(&arr)
            || self.is_associative_array(&arr))
        {
            self.cleanup_chained_locator_temps();
            return false;
        }
        let dst = match &lvalue.kind {
            ExprKind::Ident(lhier) => self.resolve_locator_storage(&self.resolve_hier_name(lhier)),
            _ => match self
                .expr_assoc_name(lvalue)
                .or_else(|| self.coll_elem_expr_key(lvalue))
                .or_else(|| self.flat_member_name(lvalue))
            {
                Some(d) => self.resolve_locator_storage(&d),
                None => {
                    self.cleanup_chained_locator_temps();
                    return false;
                }
            },
        };

        let (iter_name, idx_arg) = Self::split_iter_and_idx(raw_iter.as_deref());
        let assoc = self.is_associative_array(&arr).then(|| {
            (
                self.assoc_top_level_keys_shared(&arr),
                self.assoc_key_ty(&arr),
            )
        });
        let fixed = if assoc.is_none() {
            self.fixed_array_top_bounds(&arr)
        } else {
            None
        };
        let size = match (&assoc, fixed) {
            (Some((k, _)), _) => k.len(),
            (None, Some((lo, hi, _))) => (hi - lo + 1).max(0) as usize,
            (None, None) => self.get_queue_size(&arr) as usize,
        };

        let elem_su = self.queue_elem_struct(&arr);
        let pfields = if elem_su.is_none() {
            self.coll_packed_elem_fields(&arr)
        } else {
            None
        };
        let psigns = pfields
            .as_ref()
            .map(|f| self.coll_packed_elem_field_signs(&arr, f))
            .unwrap_or_default();
        let has_idx_field = elem_su.as_ref().is_some_and(|su| {
            su.members
                .iter()
                .any(|m| m.declarators.iter().any(|d| d.name.name == "index"))
        }) || pfields
            .as_ref()
            .is_some_and(|fs| fs.iter().any(|(f, _, _)| f == "index"));

        let it = iter_name.unwrap_or("item");
        let idx_m = idx_arg.unwrap_or("index");
        let it_index_key = format!("{}.{}", it, idx_m);
        let default_index_key =
            (idx_arg.is_some() && !has_idx_field).then(|| format!("{}.index", it));
        let pfield_keys: Vec<String> = pfields
            .as_ref()
            .map(|fs| {
                fs.iter()
                    .map(|(fname, _, _)| format!("{}.{}", it, fname))
                    .collect()
            })
            .unwrap_or_default();

        let pushed_frame = if self.local_stack.is_empty() {
            self.push_local_frame(HashMap::default());
            true
        } else {
            false
        };
        let saved_it = self.local_stack.last().and_then(|f| f.get(it).cloned());
        let saved_it_index = self
            .local_stack
            .last()
            .and_then(|f| f.get(&it_index_key).cloned());
        let saved_default_index = default_index_key
            .as_ref()
            .and_then(|k| self.local_stack.last()?.get(k).cloned());
        let saved_bare_idx = idx_arg.and_then(|k| self.local_stack.last()?.get(k).cloned());

        let saved_alias = self.item_alias.take();
        let saved_iter = std::mem::replace(&mut self.locator_iter, it.to_string());
        let with_class = self.bind_with_iter_class(&arr, iter_name);
        self.with_iter_indices.push((
            it.to_string(),
            idx_arg.map(str::to_string),
            Value::zero(32),
            has_idx_field,
        ));

        let mut results: Vec<Value> = Vec::with_capacity(size);
        let mut elem_buf = String::with_capacity(arr.len() + 16);
        for i in 0..size {
            let decl_idx = match fixed {
                Some((_lo, hi, true)) => hi - i as i64,
                Some((lo, _hi, false)) => lo + i as i64,
                None => i as i64,
            };
            elem_buf.clear();
            match &assoc {
                Some((k, _)) => {
                    let _ =
                        std::fmt::Write::write_fmt(&mut elem_buf, format_args!("{}[{}]", arr, k[i]));
                }
                None => {
                    let _ = std::fmt::Write::write_fmt(
                        &mut elem_buf,
                        format_args!("{}[{}]", arr, decl_idx),
                    );
                }
            }
            if elem_su.is_some() {
                self.item_alias = Some(elem_buf.clone());
            }
            let v = if let Some((k, _)) = &assoc {
                self.assoc_get_by_canon(&arr, &k[i])
                    .unwrap_or_else(|| Value::zero(32))
            } else {
                self.get_signal_value_by_name(&elem_buf)
                    .unwrap_or_else(|| Value::zero(32))
            };
            let ix = match &assoc {
                Some((k, ty)) => ty.value(&k[i]),
                None => int_index_i64(decl_idx),
            };
            if let Some(top) = self.with_iter_indices.last_mut() {
                top.2 = ix.clone();
            }
            if let Some(f) = self.local_stack.last_mut() {
                let f = f.make_mut();
                if let Some(slot) = f.get_mut(it) {
                    *slot = v.clone();
                } else {
                    f.insert(it.to_string(), v.clone());
                }
                if idx_arg.is_some() || !has_idx_field {
                    if let Some(slot) = f.get_mut(&it_index_key) {
                        *slot = ix.clone();
                    } else {
                        f.insert(it_index_key.clone(), ix.clone());
                    }
                }
                if let Some(def_k) = &default_index_key {
                    if let Some(slot) = f.get_mut(def_k) {
                        *slot = ix.clone();
                    } else {
                        f.insert(def_k.clone(), ix.clone());
                    }
                }
                if let Some(bare_ix) = idx_arg {
                    if let Some(slot) = f.get_mut(bare_ix) {
                        *slot = ix;
                    } else {
                        f.insert(bare_ix.to_string(), ix);
                    }
                }
                if let Some(fields) = &pfields {
                    for (k, (_, off, w)) in fields.iter().enumerate() {
                        let mut slice = v.range_select((off + w - 1) as usize, *off as usize);
                        slice.is_signed = psigns.get(k).copied().unwrap_or(false);
                        if let Some(slot) = f.get_mut(&pfield_keys[k]) {
                            *slot = slice;
                        } else {
                            f.insert(pfield_keys[k].clone(), slice);
                        }
                    }
                }
            }
            results.push(self.eval_expr(filter));
        }

        self.with_iter_indices.pop();
        if let Some(f) = self.local_stack.last_mut() {
            let f = f.make_mut();
            for pk in &pfield_keys {
                f.remove(pk);
            }
            match saved_it {
                Some(v) => {
                    f.insert(it.to_string(), v);
                }
                None => {
                    f.remove(it);
                }
            }
            match saved_it_index {
                Some(v) => {
                    f.insert(it_index_key, v);
                }
                None => {
                    f.remove(&it_index_key);
                }
            }
            if let Some(def_k) = default_index_key {
                match saved_default_index {
                    Some(v) => {
                        f.insert(def_k, v);
                    }
                    None => {
                        f.remove(&def_k);
                    }
                }
            }
            if let Some(bare_ix) = idx_arg {
                match saved_bare_idx {
                    Some(v) => {
                        f.insert(bare_ix.to_string(), v);
                    }
                    None => {
                        f.remove(bare_ix);
                    }
                }
            }
        }
        self.item_alias = saved_alias;
        self.locator_iter = saved_iter;
        self.unbind_with_iter_class(with_class);
        if pushed_frame {
            self.pop_local_frame();
        }
        self.cleanup_chained_locator_temps();

        // Store the mapped values into destination `dst`.
        if self.is_associative_array(&dst) {
            self.assoc_clear(&dst, false);
            if let Some((keys, _)) = &assoc {
                for (i, v) in results.into_iter().enumerate() {
                    self.set_signal_value_by_name(&format!("{}[{}]", dst, keys[i]), v);
                }
            } else {
                for (i, v) in results.into_iter().enumerate() {
                    self.set_signal_value_by_name(&format!("{}[{}]", dst, i), v);
                }
            }
        } else if let Some((dlo, dhi, d_desc)) = self.fixed_array_top_bounds(&dst) {
            let cap = (dhi - dlo + 1).max(0) as usize;
            let dst_is_str = self.is_string_collection(&dst) || self.class_coll_holds_strings(&dst);
            let dst_is_real = self.coll_elem_is_real(&dst);
            let (dw, dsigned) = self.array_elem_sign_width(&dst);
            for (i, mut v) in results.into_iter().take(cap).enumerate() {
                let d_idx = if d_desc { dhi - i as i64 } else { dlo + i as i64 };
                if !dst_is_str && !dst_is_real && !v.is_real {
                    v = v.resize(dw);
                    v.is_signed = dsigned;
                } else if dst_is_real && !v.is_real {
                    v = Value::from_f64(v.to_f64());
                }
                self.set_signal_value_by_name(&format!("{}[{}]", dst, d_idx), v);
            }
        } else {
            let old_size = self.get_queue_size(&dst) as usize;
            let new_size = results.len();
            for (i, v) in results.into_iter().enumerate() {
                self.set_signal_value_by_name(&format!("{}[{}]", dst, i), v);
            }
            if new_size < old_size {
                self.signals.truncate_sequence(&dst, new_size as u64);
            }
            self.set_queue_size(&dst, new_size as u64);
        }
        true
    }

    /// Will `sort_with` order by the STRING text of each element's key?
    /// `expr_is_string_valued`/`call_returns_string` resolve loop-locals only
    /// when their declared type is on record, but a `q.sort with (item.f)` /
    /// `(item.m())` binds `item` (or the declared iterator) to the collection
    /// ELEMENT, whose declared type is the collection's element class/string.
    /// Resolve the key against that type so the UVM phase-hopper shape
    /// (`succ_q.sort with (item.get_full_name())`) orders lexicographically
    /// too (§11.4.8), matching bare-string sorting.
    pub(super) fn sort_key_is_string(
        &self,
        arr: &str,
        filter: &Expression,
        iter: Option<&str>,
    ) -> bool {
        use crate::ast::expr::ExprKind;
        let is_loopvar = |expr: &Expression| {
            matches!(&expr.kind, ExprKind::Ident(h) if h.path.len() == 1
                && { let nm = &h.path[0].name.name; nm == "item" || iter.is_some_and(|it| nm == it) })
        };
        // A string collection's element is itself a string.
        let elem_is_string = self.is_string_collection(arr);
        match &filter.kind {
            // Bare `item` / declared iterator over a STRING collection.
            ExprKind::Ident(h) if h.path.len() == 1 => {
                let nm = &h.path[0].name.name;
                (nm == "item" || iter.is_some_and(|it| nm == it)) && elem_is_string
            }
            // `item.<field>` — a string-typed property of the element class.
            ExprKind::MemberAccess(bx_member_access10)
                if is_loopvar(&bx_member_access10.expr) && !elem_is_string =>
            {let (_base, member) = (&bx_member_access10.expr, &bx_member_access10.member);
                if let Some(cls) = self.elem_class_of_arr(arr) {
                    return self.class_prop_is_string(&cls, &member.name);
                }
                false
            }
            // `item.<meth>(...)` — an element method returning `string`.
            ExprKind::Call(bx_call4) if is_loopvar(&bx_call4.func) => {let func = &bx_call4.func;
                self.sort_call_key_is_string(arr, elem_is_string, func)
            }
            ExprKind::Call(bx_call5) => { let func = &bx_call5.func; self.sort_call_key_is_string(arr, elem_is_string, func) },
            ExprKind::Paren(inner) => self.sort_key_is_string(arr, inner, iter),
            _ => false,
        }
    }

    /// Whether class collection store `<handle>#<member>` holds strings.
    pub(super) fn class_coll_holds_strings(&self, store: &str) -> bool {
        let Some((h, m)) = store.split_once('#') else {
            return false;
        };
        h.parse::<usize>()
            .ok()
            .and_then(|h| self.heap.get(h)?.as_ref().map(|o| (h, o)))
            .is_some_and(|(h, o)| {
                self.class_prop_is_string(&o.class_name, m)
                    || self.class_prop_param_is_string(h, m)
            })
    }

    /// Is `prop` on `cls` (or an ancestor) a STRING-typed class property?
    /// Static/declared check (no runtime handle) — `string_properties` is
    /// populated at registration for exactly this.
    pub(super) fn class_prop_is_string(&self, cls: &str, prop: &str) -> bool {
        let mut cur = Some(cls.to_string());
        while let Some(cname) = cur {
            if let Some(cd) = self.module.classes.get(&cname) {
                if cd.string_properties.contains(prop)
                    || self.class_prop_typedef_is_string(cd, prop)
                {
                    return true;
                }
                if Self::class_declares_member(cd, prop) {
                    break;
                }
                cur = cd.extends.clone();
            } else {
                break;
            }
        }
        // Fall back to the declared property type (typedef'd strings may not
        // be in `string_properties`).
        self.class_prop_type_named(cls, prop).as_deref() == Some("string")
    }

    pub(super) fn sort_call_key_is_string(
        &self,
        arr: &str,
        elem_is_string: bool,
        func: &Expression,
    ) -> bool {
        use crate::ast::decl::ClassMethodKind;
        use crate::ast::expr::ExprKind;
        use crate::ast::types::{DataType, SimpleType};
        let ExprKind::MemberAccess(bx_member_access11) = &func.kind else {
            return false;
        };let (base, member) = (&bx_member_access11.expr, &bx_member_access11.member);
        // Only a method on the LOOP VARIABLE is element-typed here; a method
        // on some other receiver is out of scope for a collection sort.
        if !matches!(&base.kind, ExprKind::Ident(h) if h.path.len() == 1) {
            return false;
        }
        if elem_is_string {
            return false;
        }
        let Some(cls) = self.elem_class_of_arr(arr) else {
            return false;
        };
        let mn = &member.name;
        let mut cur = Some(cls);
        while let Some(cname) = cur {
            if let Some(cd) = self.module.classes.get(&cname) {
                if let Some(cm) = cd.methods.get(mn) {
                    if let ClassMethodKind::Function(fd)
                    | ClassMethodKind::Extern(fd)
                    | ClassMethodKind::PureVirtual(fd) = &cm.kind
                    {
                        return matches!(
                            &fd.return_type,
                            DataType::Simple {
                                kind: SimpleType::String,
                                ..
                            }
                        );
                    }
                    return false;
                }
                cur = cd.extends.clone();
            } else {
                break;
            }
        }
        false
    }

    /// Resolve the DECLARED ELEMENT CLASS of a collection by its (leaf)
    /// name — the name-based `collection_element_class_named` core, so the
    /// gate path costs two str slices and no synthetic `Expression`.
    pub(super) fn elem_class_of_arr(&self, arr: &str) -> Option<String> {
        // §23.9: a local collection keeps its element type under its
        // activation's key even when a nested call reuses the bare name.
        if let Some(key) = self.dyn_name_lookup(arr)
            && key != arr
            && let Some(class) = self.collection_element_class_named(key)
        {
            return Some(class);
        }
        let leaf = arr.rsplit('.').next().unwrap_or(arr);
        let leaf = leaf.split('[').next().unwrap_or(leaf);
        self.collection_element_class_named(leaf).or_else(|| {
            // §13.3.1: a local of a static task or function is declared
            // under its scoped name (`t.a`), which the leaf misses, so a
            // write `a[0].m = v` through a local handle array was dropped.
            let scoped = arr.split('[').next().unwrap_or(arr);
            (scoped.len() > leaf.len())
                .then(|| self.collection_element_class_named(scoped))
                .flatten()
        })
    }

    /// The named key type of associative array `arr` in scope: a local's
    /// typedef, else the module-scope table.
    fn scope_assoc_key_type(&self, arr: &str) -> Option<String> {
        let local_kt = self.local_typedef_type_of(&format!("{}[]", arr));
        if local_kt.as_deref() == Some("") {
            return None;
        }
        local_kt.or_else(|| self.module.assoc_key_type_names.get(arr).cloned())
    }

    /// The named key type of associative array `arr`: in scope (a local's
    /// `@name#N` store by its name), else a class member's (`<handle>#m`)
    /// from its declaring class.
    pub(super) fn assoc_key_type_name(&self, arr: &str) -> Option<String> {
        let local = arr
            .strip_prefix('@')
            .and_then(|s| s.rsplit_once('#'))
            .map(|(n, _)| n);
        if let Some(kt) = self
            .scope_assoc_key_type(arr)
            .or_else(|| local.and_then(|n| self.scope_assoc_key_type(n)))
        {
            return Some(kt);
        }
        let (h, member) = arr.split_once('#')?;
        let mut cur: &str = self
            .heap
            .get(h.parse::<usize>().ok()?)?
            .as_ref()?
            .class_name
            .as_str();
        for _ in 0..16 {
            let cd = self.module.classes.get(cur)?;
            if let Some(kt) = cd.assoc_key_types.get(member) {
                return Some(kt.clone());
            }
            if Self::class_declares_member(cd, member) {
                return None;
            }
            cur = cd.extends.as_deref()?;
        }
        None
    }

    /// The CLASS an associative collection's loop variable names, when its
    /// KEY type is a class handle — `foreach (m_successors[succ])` over
    /// `bit m_successors[uvm_phase]` binds `succ` to the KEY (§12.7.3), and
    /// the element class (`bit`) says nothing about it. Consults the
    /// scope-visible key type (frame overlay, then the module-scope
    /// `assoc_key_type_names` map) and resolves it to a registered class.
    /// Returns None unless the key type names a class.
    pub(super) fn assoc_key_class_of_arr(&self, arr: &str) -> Option<String> {
        let kt = self.scope_assoc_key_type(arr)?;
        let cls = if self.module.classes.contains_key(&kt) {
            kt
        } else {
            // A typedef'd / specialized class key (`k_t k[c_t]`).
            self.resolve_typeref_class_name_str(&kt)?
        };
        self.module.classes.contains_key(&cls).then_some(cls)
    }

    /// The object holding the collection property a `foreach` target
    /// names: `c` in `foreach (c.data[k])`, `e.cfg` in
    /// `foreach (e.cfg.files[k])`, `objs[i]` in `foreach (objs[i].q[k])`.
    /// None for a bare collection name. §12.7.3: the loop variable has the
    /// type of the collection's index, which the property's declaring class
    /// records, so the anchor is the WHOLE prefix; its head alone (`e`) is a
    /// different class, the key type was missed, and an enum key's `name()`
    /// fell to the design-wide by-value scan (§6.19.5.6).
    pub(super) fn foreach_receiver_handle(&self, array: &Expression) -> Option<usize> {
        let recv = match &array.kind {
            ExprKind::Index { expr: b, .. } => &**b,
            _ => array,
        };
        match &recv.kind {
            ExprKind::MemberAccess(access) => self.eval_handle_expr(&access.expr),
            ExprKind::Ident(h) if h.path.len() >= 2 => {
                self.eval_handle_expr(&Self::hier_receiver_expr(h, recv.span))
            }
            _ => None,
        }
    }

    /// Like [`Self::assoc_key_class_of_arr`], but falls back to the
    /// receiver-relative class walk — for a loop inside a class method the
    /// key type lives on the property's declaring class
    /// (`assoc_key_types` / `static_assoc_key_types`), not in any
    /// module-scope map. The anchor is the foreach receiver when the array
    /// expression names one, `this` otherwise (the same chain the §6.19.6
    /// enum-key binding above walks).
    pub(super) fn assoc_key_class_of_foreach(
        &self,
        arr: &str,
        array: &Expression,
    ) -> Option<String> {
        // §12.7.3: a target reached through a handle names that object's
        // property, so its declared key type comes first; a same-named
        // local or module-scope array is a different collection.
        let receiver = self.foreach_receiver_handle(array);
        let kt = match receiver.and_then(|h| self.property_assoc_key_type(h, arr, true)) {
            Some(kt) => kt,
            None => {
                if let Some(cls) = self.assoc_key_class_of_arr(arr) {
                    return Some(cls);
                }
                if receiver.is_some() {
                    return None;
                }
                self.property_assoc_key_type(self.this_stack.last().copied().flatten()?, arr, true)?
            }
        };
        let cls = if self.module.classes.contains_key(&kt) {
            kt
        } else {
            self.resolve_typeref_class_name_str(&kt)?
        };
        self.module.classes.contains_key(&cls).then_some(cls)
    }

    /// The key type that the class of the object `handle` refers to, or a
    /// class it extends, declares for its associative-array property `arr`
    /// (§7.8); `statics` also consults its static properties.
    pub(super) fn property_assoc_key_type(
        &self,
        handle: usize,
        arr: &str,
        statics: bool,
    ) -> Option<String> {
        let mut cur = self
            .heap
            .get(handle)
            .and_then(|o| o.as_ref())
            .map(|i| i.class_name.to_string());
        let mut seen: HashSet<String> = HashSet::default();
        while let Some(cn) = cur {
            if !seen.insert(cn.clone()) {
                break;
            }
            let cd = self.module.classes.get(&cn)?;
            let statics = statics.then_some(&cd.static_assoc_key_types);
            if let Some(kt) = cd.assoc_key_types.get(arr).or_else(|| statics?.get(arr)) {
                return Some(kt.clone());
            }
            if Self::class_declares_member(cd, arr) {
                return None;
            }
            cur = cd.extends.clone();
        }
        None
    }

    /// LRM §7.12.2: `q.sort()/.rsort()/.unique() with (item.field)`.
    ///
    /// Computes each element's key, then permutes the queue by INDEX rather
    /// than by value — an unpacked-struct element has no packed value to carry
    /// around, so the old "collect values, reorder, write back" shape reordered
    /// nothing. `item` binds to the element's value for scalars and to its flat
    /// name for structs (see `item_alias`).
    pub(super) fn sort_with(
        &mut self,
        arr: &str,
        method: &str,
        filter: &Expression,
        raw_iter: Option<&str>,
    ) {
        let (iter, idx_arg) = Self::split_iter_and_idx(raw_iter);
        let fixed = self.fixed_array_top_bounds(arr);
        let size = match fixed {
            Some((lo, hi, _)) => (hi - lo + 1).max(0) as usize,
            None => self.get_queue_size(arr) as usize,
        };
        if size == 0 {
            return;
        }
        let elem_su = self.queue_elem_struct(arr);
        let pfields = if elem_su.is_none() {
            self.coll_packed_elem_fields(arr)
        } else {
            None
        };
        let psigns = pfields
            .as_ref()
            .map(|f| self.coll_packed_elem_field_signs(arr, f))
            .unwrap_or_default();
        let has_idx_field = elem_su.as_ref().is_some_and(|su| {
            su.members
                .iter()
                .any(|m| m.declarators.iter().any(|d| d.name.name == "index"))
        }) || pfields
            .as_ref()
            .is_some_and(|fs| fs.iter().any(|(f, _, _)| f == "index"));

        let it = iter.unwrap_or("item");
        let idx_m = idx_arg.unwrap_or("index");
        let it_index_key = format!("{}.{}", it, idx_m);
        let default_index_key =
            (idx_arg.is_some() && !has_idx_field).then(|| format!("{}.index", it));
        let pfield_keys: Vec<String> = pfields
            .as_ref()
            .map(|fs| {
                fs.iter()
                    .map(|(fname, _, _)| format!("{}.{}", it, fname))
                    .collect()
            })
            .unwrap_or_default();

        let pushed_frame = if self.local_stack.is_empty() {
            self.push_local_frame(HashMap::default());
            true
        } else {
            false
        };
        let saved_it = self.local_stack.last().and_then(|f| f.get(it).cloned());
        let saved_it_index = self
            .local_stack
            .last()
            .and_then(|f| f.get(&it_index_key).cloned());
        let saved_default_index = default_index_key
            .as_ref()
            .and_then(|k| self.local_stack.last()?.get(k).cloned());
        let saved_bare_idx = idx_arg.and_then(|k| self.local_stack.last()?.get(k).cloned());

        let saved_alias = self.item_alias.take();
        let saved_iter = std::mem::replace(&mut self.locator_iter, it.to_string());
        let with_class = self.bind_with_iter_class(arr, iter);
        self.with_iter_indices.push((
            it.to_string(),
            idx_arg.map(str::to_string),
            Value::zero(32),
            has_idx_field,
        ));

        let bare_elem = match &filter.kind {
            ExprKind::Ident(h) if h.path.len() == 1 => h.path[0].name.name == it,
            _ => false,
        };
        let str_keys = self.expr_is_string_valued(filter)
            || (bare_elem && (self.is_string_collection(arr) || self.class_coll_holds_strings(arr)))
            || self.sort_key_is_string(arr, filter, iter);

        let mut keys: Vec<Value> = Vec::with_capacity(size);
        let mut elem_buf = String::with_capacity(arr.len() + 16);
        for i in 0..size {
            let decl_idx = match fixed {
                Some((_lo, hi, true)) => hi - i as i64,
                Some((lo, _hi, false)) => lo + i as i64,
                None => i as i64,
            };
            elem_buf.clear();
            let _ = std::fmt::Write::write_fmt(&mut elem_buf, format_args!("{}[{}]", arr, decl_idx));
            if elem_su.is_some() {
                self.item_alias = Some(elem_buf.clone());
            }
            let v = self
                .get_signal_value_by_name(&elem_buf)
                .unwrap_or_else(|| Value::zero(32));
            let ix = int_index_i64(decl_idx);
            if let Some(top) = self.with_iter_indices.last_mut() {
                top.2 = ix.clone();
            }
            if let Some(f) = self.local_stack.last_mut() {
                let f = f.make_mut();
                if let Some(slot) = f.get_mut(it) {
                    *slot = v.clone();
                } else {
                    f.insert(it.to_string(), v.clone());
                }
                if idx_arg.is_some() || !has_idx_field {
                    if let Some(slot) = f.get_mut(&it_index_key) {
                        *slot = ix.clone();
                    } else {
                        f.insert(it_index_key.clone(), ix.clone());
                    }
                }
                if let Some(def_k) = &default_index_key {
                    if let Some(slot) = f.get_mut(def_k) {
                        *slot = ix.clone();
                    } else {
                        f.insert(def_k.clone(), ix.clone());
                    }
                }
                if let Some(bare_ix) = idx_arg {
                    if let Some(slot) = f.get_mut(bare_ix) {
                        *slot = ix;
                    } else {
                        f.insert(bare_ix.to_string(), ix);
                    }
                }
                if let Some(fields) = &pfields {
                    for (k, (_, off, w)) in fields.iter().enumerate() {
                        let mut slice = v.range_select((off + w - 1) as usize, *off as usize);
                        slice.is_signed = psigns.get(k).copied().unwrap_or(false);
                        if let Some(slot) = f.get_mut(&pfield_keys[k]) {
                            *slot = slice;
                        } else {
                            f.insert(pfield_keys[k].clone(), slice);
                        }
                    }
                }
            }
            let kv = self.eval_expr(filter);
            keys.push(kv);
        }

        self.with_iter_indices.pop();
        if let Some(f) = self.local_stack.last_mut() {
            let f = f.make_mut();
            for pk in &pfield_keys {
                f.remove(pk);
            }
            match saved_it {
                Some(v) => {
                    f.insert(it.to_string(), v);
                }
                None => {
                    f.remove(it);
                }
            }
            match saved_it_index {
                Some(v) => {
                    f.insert(it_index_key, v);
                }
                None => {
                    f.remove(&it_index_key);
                }
            }
            if let Some(def_k) = default_index_key {
                match saved_default_index {
                    Some(v) => {
                        f.insert(def_k, v);
                    }
                    None => {
                        f.remove(&def_k);
                    }
                }
            }
            if let Some(bare_ix) = idx_arg {
                match saved_bare_idx {
                    Some(v) => {
                        f.insert(bare_ix.to_string(), v);
                    }
                    None => {
                        f.remove(bare_ix);
                    }
                }
            }
        }
        self.item_alias = saved_alias;
        self.locator_iter = saved_iter;
        self.unbind_with_iter_class(with_class);
        if pushed_frame {
            self.pop_local_frame();
        }

        let mut order: Vec<usize> = (0..size).collect();
        let keys = OrderKeys::of_typed(&keys, str_keys);
        match method {
            // `sort_by` is stable, so equal keys keep their order.
            "sort" => {
                order.sort_by(|&i, &j| keys.cmp(i, j));
            }
            "rsort" => {
                order.sort_by(|&i, &j| keys.cmp(j, i));
            }
            // `unique` is a LOCATOR (§7.12.1): it returns a queue and must not
            // reorder or shrink the source. Handled by the locator path.
            _ => return,
        }

        self.queue_permute(arr, &order);
    }

    /// `vals` in ascending (or, `reverse`, descending) order of their values
    /// (§7.12.2, `OrderKeys`); equal values keep their order.
    pub(super) fn sorted_by_order_keys(vals: Vec<Value>, reverse: bool) -> Vec<Value> {
        // Integral elements of up to 128 bits: each value travels with its
        // key, mapped once (one allocation, no index indirection).
        if vals.iter().all(|v| !v.is_real && v.width <= 128) {
            let mut pairs: Vec<(u128, Value)> = vals
                .into_iter()
                .map(|v| (OrderKeys::narrow(&v), v))
                .collect();
            if reverse {
                pairs.sort_by(|a, b| b.0.cmp(&a.0));
            } else {
                pairs.sort_by(|a, b| a.0.cmp(&b.0));
            }
            return pairs.into_iter().map(|(_, v)| v).collect();
        }
        let keys = OrderKeys::of(&vals);
        let mut order: Vec<usize> = (0..vals.len()).collect();
        if reverse {
            order.sort_by(|&i, &j| keys.cmp(j, i));
        } else {
            order.sort_by(|&i, &j| keys.cmp(i, j));
        }
        let mut slots: Vec<Option<Value>> = vals.into_iter().map(Some).collect();
        order.into_iter().filter_map(|i| slots[i].take()).collect()
    }

    /// The index type of associative array `arr`. Wildcard indices are not
    /// rejected, though §7.12.1 and §7.12.4 forbid them here.
    pub(super) fn assoc_key_ty(&self, arr: &str) -> AssocKeyTy {
        if self.is_string_keyed_array(arr) {
            return AssocKeyTy::Str;
        }
        let (width, signed) = self.assoc_index_width_for(arr).unwrap_or((32, true));
        AssocKeyTy::Int { width, signed }
    }

    /// §7.12: the iterator of an array method's `with` clause (`item`, or
    /// the declared name) has the type of the collection's element. For a
    /// collection of class handles, record that class in the frame, so a
    /// method called through a null element is bound to it (§8.4). Returns
    /// the entries displaced, for `unbind_with_iter_class`.
    pub(super) fn bind_with_iter_class(
        &mut self,
        arr: &str,
        iter: Option<&str>,
    ) -> Option<Vec<(String, Option<String>)>> {
        if self.module.classes.is_empty() {
            return None;
        }
        let class = self.coll_elem_class(arr)?;
        let frame = self.local_type_stack.last_mut()?;
        let it = iter.unwrap_or("item");
        Some(vec![(
            it.to_string(),
            frame.0.insert(it.to_string(), class),
        )])
    }

    pub(super) fn unbind_with_iter_class(&mut self, saved: Option<Vec<(String, Option<String>)>>) {
        let (Some(saved), Some(frame)) = (saved, self.local_type_stack.last_mut()) else {
            return;
        };
        for (name, prev) in saved.into_iter().rev() {
            match prev {
                Some(c) => {
                    frame.0.insert(name, c);
                }
                None => {
                    frame.0.remove(&name);
                }
            }
        }
    }

    fn is_array_reduction(op: BuiltinM) -> bool {
        matches!(
            op,
            BuiltinM::Sum | BuiltinM::Product | BuiltinM::And | BuiltinM::Or | BuiltinM::Xor
        )
    }

    /// §7.12.3: retain the result type and the X/Z plane through the fold.
    fn combine_reduction(op: BuiltinM, left: Value, mut right: Value) -> Value {
        let signed = left.is_signed;
        if !right.is_real && !left.is_real {
            right.is_signed = signed;
            if right.width != left.width {
                right = right.resize_for_assign(left.width);
            }
        }
        let mut result = match op {
            BuiltinM::Sum => left.add(&right),
            BuiltinM::Product => left.mul(&right),
            BuiltinM::And => left.bitwise_and(&right),
            BuiltinM::Or => left.bitwise_or(&right),
            BuiltinM::Xor => left.bitwise_xor(&right),
            BuiltinM::Min if right.less_than(&left).is_true() => right,
            BuiltinM::Max if right.greater_than(&left).is_true() => right,
            _ => left,
        };
        if !result.is_real {
            result.is_signed = signed;
        }
        result
    }

    fn empty_reduction_default(&self, root: &str, width: u32, signed: bool) -> Value {
        if self.coll_elem_is_real(root) {
            Value::from_f64(0.0)
        } else {
            let mut value = Value::zero(width);
            value.is_signed = signed;
            value
        }
    }

    fn reduce_array(&self, name: &str, op: BuiltinM) -> Value {
        let root = self
            .fixed_reduction_dimension(name)
            .map_or(name, |(root, ..)| root);
        let (width, signed) = self.array_elem_sign_width(root);
        let identity = u64::from(op == BuiltinM::Product);
        let mut acc: Option<Value> = None;
        let step = |acc: &mut Option<Value>, mut value: Value| {
            if !value.is_real {
                value.is_signed = signed;
                if value.width != width {
                    value = value.resize_for_assign(width);
                }
            }
            let prefix = acc.take().or_else(|| {
                matches!(op, BuiltinM::Sum | BuiltinM::Product).then(|| {
                    if value.is_real {
                        Value::from_f64(identity as f64)
                    } else {
                        let mut start = Value::from_u64(identity, width);
                        start.is_signed = signed;
                        start
                    }
                })
            });
            *acc = Some(match prefix {
                Some(prefix) => Self::combine_reduction(op, prefix, value),
                None => value,
            });
        };
        if self.is_associative_array(name) {
            if let Some(table) = self.assoc_table(name)
                && !table.entries.is_empty()
            {
                for entry in table.entries.values() {
                    if let Some(value) = match entry {
                        super::assoc_store::AssocEntry::Scalar(v) => Some(v.clone()),
                        super::assoc_store::AssocEntry::Compound(elem) => {
                            self.get_signal_value_by_name(elem)
                        }
                    } {
                        step(&mut acc, value);
                    }
                }
                return acc
                    .unwrap_or_else(|| self.empty_reduction_default(root, width, signed));
            }
        }
        for ename in self.reduction_elem_names(name) {
            let Some(value) = self.get_signal_value_by_name(&ename) else {
                continue;
            };
            step(&mut acc, value);
        }
        acc.unwrap_or_else(|| self.empty_reduction_default(root, width, signed))
    }

    pub(super) fn reduce_with(
        &mut self,
        arr: &str,
        method: &str,
        filter: &Expression,
        raw_iter: Option<&str>,
    ) -> Value {
        let (iter, idx_arg) = Self::split_iter_and_idx(raw_iter);
        // §7.8 / §7.12.3: an associative array reduces over its populated
        // keys in key order, and `item.index` is the key.
        let assoc = self.is_associative_array(arr).then(|| {
            (
                self.assoc_top_level_keys_shared(arr),
                self.assoc_key_ty(arr),
            )
        });
        let fixed = self.fixed_reduction_dimension_dir(arr);
        let size = match &assoc {
            Some((k, _)) => k.len() as u64,
            None => fixed.map_or_else(
                || self.get_queue_size(arr),
                |(_, (lo, hi), _, _)| hi.saturating_sub(lo).saturating_add(1).max(0) as u64,
            ),
        };
        let elem_su = self.queue_elem_struct(arr);
        let alias_elements = fixed.is_some_and(|(_, _, rows, _)| rows) || elem_su.is_some();
        let pfields = self.coll_packed_elem_fields(arr);
        let psigns = pfields
            .as_ref()
            .map(|f| self.coll_packed_elem_field_signs(arr, f))
            .unwrap_or_default();
        let has_idx_field = elem_su.as_ref().is_some_and(|su| {
            su.members
                .iter()
                .any(|m| m.declarators.iter().any(|d| d.name.name == "index"))
        }) || pfields
            .as_ref()
            .is_some_and(|fs| fs.iter().any(|(f, _, _)| f == "index"));

        let it = iter.unwrap_or("item");
        let idx_m = idx_arg.unwrap_or("index");
        let it_index_key = format!("{}.{}", it, idx_m);
        let default_index_key =
            (idx_arg.is_some() && !has_idx_field).then(|| format!("{}.index", it));
        let pfield_keys: Vec<String> = pfields
            .as_ref()
            .map(|fs| {
                fs.iter()
                    .map(|(fname, _, _)| format!("{}.{}", it, fname))
                    .collect()
            })
            .unwrap_or_default();

        let saved_alias = self.item_alias.take();
        let saved_iter = std::mem::replace(&mut self.locator_iter, it.to_string());
        let pushed_frame = if self.local_stack.is_empty() {
            self.push_local_frame(HashMap::default());
            true
        } else {
            false
        };
        let saved_it = self.local_stack.last().and_then(|f| f.get(it).cloned());
        let saved_it_index = self
            .local_stack
            .last()
            .and_then(|f| f.get(&it_index_key).cloned());
        let saved_default_index = default_index_key
            .as_ref()
            .and_then(|k| self.local_stack.last()?.get(k).cloned());
        let saved_bare_idx = idx_arg.and_then(|k| self.local_stack.last()?.get(k).cloned());

        let with_class = self.bind_with_iter_class(arr, iter);
        self.with_iter_indices.push((
            it.to_string(),
            idx_arg.map(str::to_string),
            Value::zero(32),
            has_idx_field,
        ));
        let op = BuiltinM::classify(method);
        let mut acc: Option<Value> = None;
        let mut elem_buf = String::with_capacity(arr.len() + 16);
        for i in 0..size {
            let key = assoc.as_ref().map(|(k, ty)| (k[i as usize].as_str(), *ty));
            let index = match fixed {
                Some((_, (_lo, hi), _, true)) => hi - i as i64,
                Some((_, (lo, _hi), _, false)) => lo + i as i64,
                None => i as i64,
            };
            elem_buf.clear();
            match key {
                Some((k, _)) => {
                    let _ = std::fmt::Write::write_fmt(&mut elem_buf, format_args!("{arr}[{k}]"));
                }
                None => {
                    let _ =
                        std::fmt::Write::write_fmt(&mut elem_buf, format_args!("{arr}[{index}]"));
                }
            }
            let elem = if let Some((k, _)) = key {
                self.assoc_get_by_canon(arr, k)
                    .unwrap_or_else(|| Value::zero(32))
            } else {
                self.get_signal_value_by_name(&elem_buf)
                    .unwrap_or_else(|| Value::zero(32))
            };
            if alias_elements {
                self.item_alias = Some(elem_buf.clone());
            }
            // §7.12.4: `item.index` is the element's index (an int), or the
            // key of an associative array.
            let ix = match key {
                Some((k, ty)) => ty.value(k),
                None => Self::signed_loop_val(index),
            };
            if let Some(top) = self.with_iter_indices.last_mut() {
                top.2 = ix.clone();
            }
            if let Some(f) = self.local_stack.last_mut() {
                let f = f.make_mut();
                if let Some(slot) = f.get_mut(it) {
                    *slot = elem.clone();
                } else {
                    f.insert(it.to_string(), elem.clone());
                }
                if idx_arg.is_some() || !has_idx_field {
                    if let Some(slot) = f.get_mut(&it_index_key) {
                        *slot = ix.clone();
                    } else {
                        f.insert(it_index_key.clone(), ix.clone());
                    }
                }
                if let Some(def_k) = &default_index_key {
                    if let Some(slot) = f.get_mut(def_k) {
                        *slot = ix.clone();
                    } else {
                        f.insert(def_k.clone(), ix.clone());
                    }
                }
                if let Some(bare_ix) = idx_arg {
                    if let Some(slot) = f.get_mut(bare_ix) {
                        *slot = ix;
                    } else {
                        f.insert(bare_ix.to_string(), ix);
                    }
                }
                if let Some(fields) = &pfields {
                    for (k, (_, off, w)) in fields.iter().enumerate() {
                        let mut slice = elem.range_select((off + w - 1) as usize, *off as usize);
                        slice.is_signed = psigns.get(k).copied().unwrap_or(false);
                        if let Some(slot) = f.get_mut(&pfield_keys[k]) {
                            *slot = slice;
                        } else {
                            f.insert(pfield_keys[k].clone(), slice);
                        }
                    }
                }
            }
            let value = self.eval_expr(filter);
            acc = Some(match acc {
                Some(previous) => Self::combine_reduction(op, previous, value),
                None => value,
            });
        }
        // §7.12.3: when reducing an empty array with a `with` clause, the
        // result is 0 of the `with` expression's self-determined type/width.
        let empty_default = if acc.is_none() {
            let root = fixed.map_or(arr, |(root, ..)| root);
            let (ew, esigned) = self.array_elem_sign_width(root);
            let dummy = if self.coll_elem_is_real(root) {
                Value::from_f64(0.0)
            } else {
                let mut v = Value::zero(ew);
                v.is_signed = esigned;
                v
            };
            if Self::cond_expr_is_effect_free(filter, false) {
                if let Some(f) = self.local_stack.last_mut() {
                    let f = f.make_mut();
                    f.insert(it.to_string(), dummy.clone());
                    if idx_arg.is_some() || !has_idx_field {
                        f.insert(it_index_key.clone(), Value::zero(32));
                    }
                    if let Some(def_k) = &default_index_key {
                        f.insert(def_k.clone(), Value::zero(32));
                    }
                    if let Some(bare_ix) = idx_arg {
                        f.insert(bare_ix.to_string(), Value::zero(32));
                    }
                    if let Some(fields) = &pfields {
                        for (k, (_, _, w)) in fields.iter().enumerate() {
                            let mut slice = Value::zero(*w);
                            slice.is_signed = psigns.get(k).copied().unwrap_or(false);
                            f.insert(pfield_keys[k].clone(), slice);
                        }
                    }
                }
                let probe = self.eval_expr(filter);
                Some(if probe.is_real {
                    Value::from_f64(0.0)
                } else {
                    let mut z = Value::zero(probe.width.max(1));
                    z.is_signed = probe.is_signed;
                    z
                })
            } else {
                Some(if dummy.is_real {
                    Value::from_f64(0.0)
                } else {
                    dummy
                })
            }
        } else {
            None
        };

        self.with_iter_indices.pop();
        self.item_alias = saved_alias;
        self.locator_iter = saved_iter;
        if let Some(f) = self.local_stack.last_mut() {
            let f = f.make_mut();
            for pk in &pfield_keys {
                f.remove(pk);
            }
            match saved_it {
                Some(v) => {
                    f.insert(it.to_string(), v);
                }
                None => {
                    f.remove(it);
                }
            }
            match saved_it_index {
                Some(v) => {
                    f.insert(it_index_key, v);
                }
                None => {
                    f.remove(&it_index_key);
                }
            }
            if let Some(def_k) = default_index_key {
                match saved_default_index {
                    Some(v) => {
                        f.insert(def_k, v);
                    }
                    None => {
                        f.remove(&def_k);
                    }
                }
            }
            if let Some(bare_ix) = idx_arg {
                match saved_bare_idx {
                    Some(v) => {
                        f.insert(bare_ix.to_string(), v);
                    }
                    None => {
                        f.remove(bare_ix);
                    }
                }
            }
        }
        self.unbind_with_iter_class(with_class);
        if pushed_frame {
            self.pop_local_frame();
        }
        match acc {
            Some(value) if matches!(op, BuiltinM::Min | BuiltinM::Max) => {
                let mut value = value.resize(value.width.max(32));
                value.is_signed = false;
                value
            }
            Some(value) => value,
            None => empty_default.unwrap_or_else(|| Value::zero(32)),
        }
    }

    /// The subroutine call a method-call receiver is reached through
    /// (`f()` in `f().m()` or `f().a.b.m()`), if the receiver is a call
    /// followed only by member selects.
    pub(super) fn recv_call_node(expr: &Expression) -> Option<&Expression> {
        match &expr.kind {
            ExprKind::Call(_bx_call6) => { Some(expr) },
            ExprKind::MemberAccess(bx_member_access13) => { let expr = &bx_member_access13.expr; Self::recv_call_node(expr) },
            ExprKind::Paren(inner) => Self::recv_call_node(inner),
            _ => None,
        }
    }

    /// The handle a `recv_call_node`-shaped receiver names, given the call's
    /// result: walk the member selects after the call as handle properties
    /// (0 when one is not a handle).
    pub(super) fn recv_chain_handle(&self, call_handle: usize, expr: &Expression) -> usize {
        match &expr.kind {
            ExprKind::Call(_bx_call7) => { call_handle },
            ExprKind::MemberAccess(bx_member_access14) => {let (expr, member) = (&bx_member_access14.expr, &bx_member_access14.member);
                let h = self.recv_chain_handle(call_handle, expr);
                if h == 0 {
                    return 0;
                }
                self.member_handle(h, &member.name).unwrap_or(0)
            }
            ExprKind::Paren(inner) => self.recv_chain_handle(call_handle, inner),
            _ => 0,
        }
    }

    /// True if `expr` contains a function/method/system/`new` call anywhere —
    /// such initializers may recurse or have side effects, so they are not
    /// re-evaluated at instantiation.
    pub(super) fn expr_contains_call(expr: &Expression) -> bool {
        match &expr.kind {
            ExprKind::Call(_bx_call8) => true,
            ExprKind::SystemCall(_bx_system_call1) => true,
            ExprKind::Binary { left, right, .. } => {
                Self::expr_contains_call(left) || Self::expr_contains_call(right)
            }
            ExprKind::Unary { operand, .. } => Self::expr_contains_call(operand),
            ExprKind::Paren(inner) => Self::expr_contains_call(inner),
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                Self::expr_contains_call(condition)
                    || Self::expr_contains_call(then_expr)
                    || Self::expr_contains_call(else_expr)
            }
            ExprKind::Index { expr, index } => {
                Self::expr_contains_call(expr) || Self::expr_contains_call(index)
            }
            ExprKind::Concatenation(parts) => parts.iter().any(Self::expr_contains_call),
            ExprKind::MemberAccess(bx_member_access15) => { let expr = &bx_member_access15.expr; Self::expr_contains_call(expr) },
            _ => false,
        }
    }

    /// Bind a queue / dynamic-array FORMAL (`int q[$]`, `int d[]`, or a
    /// typedef carrying those dims) into the call frame. Returns `None` when
    /// the formal is not a queue/dynamic array, else `Some((storage, caller))`:
    /// the key the formal's body accesses resolve to, and the caller's
    /// collection to copy back to on return (empty when nothing is copied
    /// back).
    ///
    /// IEEE 1800-2023 §13.5.1: an `input` formal is a COPY. It lives under a
    /// per-call key (`@q#N`, mapped in the frame's rename table like an
    /// automatic local), so writes in the body never reach the caller — not
    /// even when the actual has the formal's own name — and recursive or
    /// concurrent calls each own their copy. An `output` formal starts empty;
    /// `output`/`inout` copy back on return.
    ///
    /// §13.5.2: a `ref` formal is an ALIAS of the actual's storage: the
    /// formal's name maps to the actual's key, so every read and write goes
    /// to the caller's collection while the call runs (two concurrently
    /// forked tasks pushing into one `ref` queue both land), and nothing is
    /// copied back.
    ///
    /// §7.10 / §13.5: a slice actual (`q[1:$]`, `q[a+:n]`) binds exactly the
    /// slice's elements; `q[n:$]` past the end and `q[3:1]` bind none.
    pub(super) fn bind_queue_param(
        &mut self,
        pname: &str,
        dims: &[crate::ast::types::UnpackedDimension],
        dims_from_type: bool,
        arg: &Expression,
        queue_data_type: &crate::ast::types::DataType,
        dir: PortDirection,
        elem_width_override: Option<u32>,
    ) -> Option<(String, String)> {
        use crate::ast::types::UnpackedDimension;
        self.meta_note(pname);
        if !matches!(
            dims.first(),
            Some(UnpackedDimension::Queue { .. }) | Some(UnpackedDimension::Unsized(_))
        ) {
            return None;
        }
        if let Some(selected) = self.selected_aggregate_formal_rhs(queue_data_type, dims, arg) {
            return self.bind_queue_param(
                pname,
                dims,
                dims_from_type,
                &selected,
                queue_data_type,
                dir,
                elem_width_override,
            );
        }
        // A queue literal / assignment pattern (`{"a", "b"}` or `'{...}`) passed
        // directly as the actual: bind each top-level element as one queue
        // entry.
        let literal_elems: Option<Vec<&Expression>> = match &self.unpacked_pattern(arg).kind {
            ExprKind::Concatenation(parts) => Some(parts.iter().collect()),
            ExprKind::AssignmentPattern(items) => Some(self.pattern_ordered(items)),
            _ => None,
        };
        // When the queue's element type is a struct, copy the struct's
        // packed_struct_fields layout to the queue's name so that
        // `driver[i].field` MemberAccess on queue elements works.
        // Record the formal's ELEMENT type so the callee's `push_back` of an
        // unpacked struct writes member leaves (and the writeback copies them
        // back) — without it a `ref rec_t items[$]` came back with the right
        // SIZE and every member blank.
        class_metadata!(
            self.module.var_decl_types,
            insert(pname.to_string(), queue_data_type.clone())
        );
        let resolved_dt = Self::resolve_type_ref(queue_data_type, &self.module.typedef_types);
        if let crate::ast::types::DataType::Struct(su) = resolved_dt {
            if !su.packed {
                // Record the element typedef name so MemberAccess reads can
                // recover per-field `is_real` (real fields) via struct_field_layout.
                if let crate::ast::types::DataType::TypeReference { name: tn, .. } = queue_data_type
                {
                    class_metadata!(
                        self.var_typedef_types,
                        insert(pname.to_string(), tn.name.name.clone())
                    );
                }
                // Collect struct fields with cumulative offsets. SV packs
                // struct members with the LAST member at the LSB.
                let mut offset: u32 = 0;
                let mut fields: Vec<(String, u32, u32)> = Vec::new();
                for m in su.members.iter().rev() {
                    let fw = resolve_type_width(
                        &m.data_type,
                        Some(&self.module.parameters),
                        Some(&self.module.typedefs),
                    );
                    for d in &m.declarators {
                        fields.push((d.name.name.clone(), offset, fw));
                        offset += fw;
                    }
                }
                class_metadata!(
                    self.module.packed_struct_fields,
                    insert(pname.to_string(), fields)
                );
            }
        }
        if let Some(parts) = literal_elems {
            let key = self.formal_dyn_key(pname, queue_data_type);
            self.register_formal_shape(&key, dims);
            let width = elem_width_override
                .or_else(|| self.declared_collection_elem_width(queue_data_type))
                .unwrap_or(32);
            class_metadata!(self.module.arrays, insert(key.clone(), (0, -1, width)));
            class_metadata!(self.module.dynamic_arrays, insert(key.clone()));
            // §10.10: a queue or array operand of `{..}` contributes all of
            // its elements (`{jal}`, `{q, X}`).
            if matches!(arg.kind, ExprKind::Concatenation(_))
                && !parts
                    .iter()
                    .any(|p| matches!(p.kind, ExprKind::AssignmentPattern(_)))
            {
                if self.assign_struct_concat(&key, parts.clone()) {
                    return Some((key, String::new()));
                }
                let expand_rows = dims.len() == 1
                    && (dims_from_type || !self.concat_element_type_is_array(queue_data_type));
                let vals = self.unpacked_concat_operand_values(parts, expand_rows, None);
                let n = vals.len() as u64;
                for (j, v) in vals.into_iter().enumerate() {
                    self.set_signal_value_by_name(&format!("{}[{}]", key, j), v);
                }
                self.set_queue_size(&key, n);
                return Some((key, String::new()));
            }
            // An element that is itself a `'{..}` pattern (a dynamic array of
            // UNPACKED structs) is scattered member-wise, not evaluated. So is
            // one that names or computes such a struct (§7.2, §10.9.2).
            let struct_elem = dims.len() == 1 && self.unpacked_struct_of(queue_data_type).is_some();
            for (j, part) in parts.iter().enumerate() {
                if struct_elem
                    || matches!(
                        self.unpacked_pattern(part).kind,
                        ExprKind::AssignmentPattern(_)
                    )
                {
                    self.assign_pattern_or_leaf(&format!("{}[{}]", key, j), queue_data_type, part);
                    continue;
                }
                let v = self.eval_expr(part);
                self.set_signal_value_by_name(&format!("{}[{}]", key, j), v);
            }
            self.set_queue_size(&key, parts.len() as u64);
            return Some((key, String::new()));
        }
        if let Some((vals, w)) = self.collection_slice_values(arg) {
            let key = self.formal_dyn_key(pname, queue_data_type);
            self.register_formal_shape(&key, dims);
            let w = elem_width_override
                .or_else(|| self.declared_collection_elem_width(queue_data_type))
                .unwrap_or(w);
            class_metadata!(self.module.arrays, insert(key.clone(), (0, -1, w)));
            class_metadata!(self.module.dynamic_arrays, insert(key.clone()));
            let n = vals.len() as u64;
            for (j, v) in vals.into_iter().enumerate() {
                self.set_signal_value_by_name(&format!("{}[{}]", key, j), v);
            }
            self.set_queue_size(&key, n);
            return Some((key, String::new()));
        }
        // §25.9/§25.10: an interface INSTANCE array as the actual of a
        // virtual-interface collection formal (`new(2, intf)` with
        // `InputInterface intf[2]`): each element binds to the matching
        // instance, held as its handle token. No collection variable backs
        // the actual, so the copy below had nothing to copy and every
        // element of the formal read null (#925).
        if let ExprKind::Ident(h) = &arg.kind
            && h.root.is_none()
            && h.path.len() == 1
            && h.path[0].selects.is_empty()
            && self.is_virtual_iface_type(queue_data_type)
            && let Some(insts) = self.iface_instance_array(&h.path[0].name.name)
        {
            let key = self.formal_dyn_key(pname, queue_data_type);
            self.register_formal_shape(&key, dims);
            class_metadata!(self.module.arrays, insert(key.clone(), (0, -1, 32)));
            class_metadata!(self.module.dynamic_arrays, insert(key.clone()));
            self.vif_tokens_stored = true;
            for (j, inst) in insts.iter().enumerate() {
                self.set_signal_value_by_name(
                    &format!("{}[{}]", key, j),
                    Value::from_u64(Self::iface_handle_token(inst), 32),
                );
            }
            self.set_queue_size(&key, insts.len() as u64);
            return Some((key, String::new()));
        }
        let cname = self.queue_actual_storage_in(arg, !matches!(dir, PortDirection::Input))?;
        if matches!(dir, PortDirection::Ref) {
            // §13.5.2: alias — the formal resolves to the actual's storage.
            self.map_formal_dyn(pname, &cname);
            return Some((cname, String::new()));
        }
        let caller_fixed = (!self.has_dynamic_array(&*cname)
            && !self.has_assoc_entry(&*cname))
        .then(|| self.array_bounds_opt(&*cname))
        .flatten()
        .map(|(lo, hi, w)| (lo, hi, w, self.is_descending_array(&*cname)));
        let size = if matches!(dir, PortDirection::Output) {
            0
        } else if let Some((clo, chi, _, _)) = caller_fixed {
            (chi - clo + 1).max(0) as u64
        } else {
            self.get_queue_size(&cname)
        };
        let w = caller_fixed
            .map(|(_, _, cw, _)| cw)
            .or_else(|| self.array_bounds_opt(&*cname).map(|t| t.2))
            .unwrap_or(32);
        let w = elem_width_override
            .or_else(|| self.declared_collection_elem_width(queue_data_type))
            .unwrap_or(w);
        let key = self.formal_dyn_key(pname, queue_data_type);
        self.register_formal_shape(&key, dims);
        // A queue of unpacked structs keeps its members as separate leaves
        // (`q[0].addr`); those are copied element-wise below.
        let elem_struct = (cname != key)
            .then(|| self.queue_elem_struct(&cname))
            .flatten();
        let caller_elem_idx = |j: u64| -> i64 {
            match caller_fixed {
                Some((clo, chi, _, desc)) => {
                    if desc {
                        chi - j as i64
                    } else {
                        clo + j as i64
                    }
                }
                None => j as i64,
            }
        };
        let vals: Vec<Value> = if elem_struct.is_some() {
            Vec::new()
        } else {
            (0..size)
                .map(|j| {
                    let cidx = caller_elem_idx(j);
                    self.get_signal_value_by_name(&format!("{}[{}]", cname, cidx))
                        .unwrap_or_else(|| Value::zero(w))
                })
                .collect()
        };
        class_metadata!(self.module.arrays, insert(key.clone(), (0, -1, w)));
        class_metadata!(self.module.dynamic_arrays, insert(key.clone()));
        if let Some(su) = &elem_struct {
            for j in 0..size {
                let cidx = caller_elem_idx(j);
                let (src, dst) = (format!("{}[{}]", cname, cidx), format!("{}[{}]", key, j));
                self.copy_unpacked_struct(&dst, &src, su);
            }
        }
        for (j, v) in vals.into_iter().enumerate() {
            self.set_signal_value_by_name(&format!("{}[{}]", key, j), v);
        }
        // §13.5.1: a by-value `int o[][]` gets a copy of each row too; read
        // as one value per row it arrived with every row empty (#595).
        if cname != key {
            for j in 0..size {
                let srow = format!("{cname}[{j}]");
                if self.has_dynamic_array(&srow) {
                    let drow = format!("{key}[{j}]");
                    self.register_dyn_row_like(&drow, &srow);
                    self.copy_dyn_tree(&drow, &srow);
                }
            }
        }
        self.set_queue_size(&key, size);
        Some((key, cname))
    }

    /// §13.5.1: use the formal's complete element width, not a packed array's
    /// inner stride or the previous 32-bit placeholder for literal actuals.
    fn declared_collection_elem_width(&self, dt: &DataType) -> Option<u32> {
        if let DataType::TypeReference { name, .. } = dt
            && (self.local_type_param_concrete(dt).is_some()
                || super::elaborate::lookup_scoped_type(name, &self.module.typedefs).is_none())
        {
            return None;
        }
        Some(resolve_type_width(
            dt,
            Some(&self.module.parameters),
            Some(&self.module.typedefs),
        ))
    }

    /// The per-call storage key of a queue / dynamic-array / associative
    /// formal (see `bind_queue_param`): an `@name#N` key like an automatic
    /// local's, entered in the callee frame's rename table by
    /// `commit_formal_dyn` and torn down with the frame.
    pub(super) fn formal_dyn_key(
        &mut self,
        pname: &str,
        dt: &crate::ast::types::DataType,
    ) -> String {
        let id = self.next_dyn_id;
        self.next_dyn_id += 1;
        let mut key = String::with_capacity(pname.len() + 12);
        key.push('@');
        key.push_str(pname);
        key.push('#');
        Self::push_i64(&mut key, id as i64);
        self.map_formal_dyn(pname, &key);
        // The element type under the per-call key too: a queue of unpacked
        // structs spreads its members by it, and a class-element queue
        // constructs its `push_back(new(..))` elements by it. A plain
        // integral / real / enum element needs no entry of its own
        // (`p_elem_type_ref` maps the key back to the formal's), which spares
        // a type clone on every call.
        let plain = matches!(
            Self::resolve_type_ref_borrowed(dt, &self.module.typedef_types),
            DataType::IntegerAtom { .. }
                | DataType::IntegerVector { .. }
                | DataType::Real { .. }
                | DataType::Enum(_)
        );
        if !plain {
            class_metadata!(self.module.var_decl_types, insert(key.clone(), dt.clone()));
        }
        if let Some(dims) = super::elaborate::packed_full_dims_chained(
            dt,
            &self.module.parameters,
            &self.module.typedef_types,
        )
        .filter(|dims| dims.len() > 1)
        {
            class_metadata!(self.module.packed_full_dims, insert(key.clone(), dims));
            if let Some(width) = self.ast_decl_elem_width(dt) {
                class_metadata!(
                    self.module.packed_signal_elem_widths,
                    insert(key.clone(), width)
                );
            }
        } else if let Some(range) = self.lone_offset_range(dt) {
            class_metadata!(self.module.packed_full_dims, insert(key.clone(), vec![range]));
        }
        if let crate::ast::types::DataType::TypeReference { name: tn, .. } = dt {
            if self.module.classes.contains_key(&tn.name.name) {
                class_metadata!(
                    self.module.array_elem_class,
                    insert(key.clone(), tn.name.name.clone())
                );
            }
        }
        key
    }

    /// Queue the rename-table entry `pname -> target` for the call being set
    /// up (a by-value formal's own key, or a `ref` formal's alias of the
    /// actual's storage); `commit_formal_dyn` enters it in the callee frame.
    /// The entry also SHADOWS any enclosing renamed local of the same name:
    /// without it `dyn_name_lookup` walks up and redirects the callee's
    /// formal to the caller's storage.
    pub(super) fn map_formal_dyn(&mut self, pname: &str, target: &str) {
        self.pending_formal_dyn
            .push((pname.to_string(), target.to_string()));
    }

    /// Start binding a call's formals: the callee's (empty) rename frame,
    /// just pushed by `push_queue_frame`, is held aside so every actual
    /// resolves in the CALLER's view, and the formals' entries queue up from
    /// the returned base (see `map_formal_dyn`).
    pub(super) fn begin_formal_dyn(&mut self) -> FormalDynSetup {
        let names = self.local_dyn.pop().unwrap_or_default();
        let formals = self.formal_dyn.pop().unwrap_or_default();
        (self.pending_formal_dyn.len(), names, formals)
    }

    /// Reinstate the callee frame held by `begin_formal_dyn` with the
    /// formals queued since `base` entered in it, once all the call's
    /// actuals are evaluated.
    pub(super) fn commit_formal_dyn(&mut self, (base, mut names, mut formals): FormalDynSetup) {
        for (pname, target) in self.pending_formal_dyn.drain(base..) {
            match names.iter_mut().find(|(k, _)| *k == pname) {
                Some(slot) => slot.1 = pname.clone(),
                None => names.push((pname.clone(), pname.clone())),
            }
            match formals.iter_mut().find(|(k, _)| *k == pname) {
                Some(slot) => slot.1 = target,
                None => formals.push((pname, target)),
            }
        }
        self.local_dyn.push(names);
        self.formal_dyn.push(formals);
    }

    /// §13.5.3: a default may read an EARLIER array formal. Show the call's
    /// formals queued so far, as `commit_formal_dyn` will enter them, in a
    /// scratch callee frame while a default is evaluated; supplied actuals
    /// are bound before it and never see it.
    pub(super) fn push_pending_formal_dyn(&mut self, (base, names, formals): &FormalDynSetup) {
        let mut names = names.clone();
        let mut formals = formals.clone();
        for (pname, target) in &self.pending_formal_dyn[*base..] {
            match names.iter_mut().find(|(k, _)| k == pname) {
                Some(slot) => slot.1 = pname.clone(),
                None => names.push((pname.clone(), pname.clone())),
            }
            match formals.iter_mut().find(|(k, _)| k == pname) {
                Some(slot) => slot.1 = target.clone(),
                None => formals.push((pname.clone(), target.clone())),
            }
        }
        self.local_dyn.push(names);
        self.formal_dyn.push(formals);
    }

    /// Drop the scratch frame `push_pending_formal_dyn` entered.
    pub(super) fn pop_pending_formal_dyn(&mut self) {
        self.local_dyn.pop();
        self.formal_dyn.pop();
    }

    /// The storage key of a queue / dynamic-array (or fixed unpacked array)
    /// ACTUAL: a plain name (a caller-local one under its per-process rename
    /// `@q#7`), or a member chain `obj.q` / `a.b.q` mapped to the owning
    /// object's `<handle>#q` storage. `None` when `arg` names no collection.
    pub(super) fn queue_actual_storage(&mut self, arg: &Expression) -> Option<String> {
        self.queue_actual_storage_in(arg, false)
    }

    /// [`queue_actual_storage`]; `alloc_row` (an `output`, `inout` or `ref`
    /// actual) also creates a row of a collection of collections that
    /// exists but holds no storage yet: a row of a dynamic array of queues
    /// below its size, or a missing associative entry, which §7.8.7
    /// allocates for a `ref` actual (§13.5.2).
    pub(super) fn queue_actual_storage_in(
        &mut self,
        arg: &Expression,
        alloc_row: bool,
    ) -> Option<String> {
        let arg = Self::unparen(arg);
        // §25.9: a collection held behind a bound virtual interface names the
        // bound instance's own storage. Resolve that rebasing before the
        // member-chain probe below treats the interface token as a heap handle.
        if matches!(arg.kind, ExprKind::MemberAccess(_) | ExprKind::Ident(_))
            && let Some(rebased) = self.vif_aggregate_canon(arg)
        {
            if let Some(name) = self.queue_actual_storage_in(&rebased, alloc_row) {
                return Some(name);
            }
        }
        if matches!(arg.kind, ExprKind::Call(_)) {
            return self.collection_call_actual(arg).filter(|name| {
                self.has_array_entry(name) || self.has_dynamic_array(name)
            });
        }
        // §13.5.2 (#854): resolve selected rows through one path, which
        // captures side-effectful receivers and evaluates selectors once.
        // Repeated probes would consume an actual's selectors again.
        if let ExprKind::Index { expr: base, index } = &arg.kind {
            let name = self.indexed_coll_name_gated(arg);
            let is_collection = name.as_deref().is_some_and(|name| {
                self.has_array_entry(name)
                    || self.has_dynamic_array(name)
                    || (alloc_row
                        && self.declared_dim(name).is_some()
                        && self.ensure_row(name)
                        && self.has_dynamic_array(name))
            });
            if is_collection {
                return name;
            }
            // §13.5.1, §7.10: a row of a subroutine-local queue of queues
            // (`show(lq[0])`) lives under the local's per-call key
            // (`@lq#7[0]`), which the lookup above does not reach. The
            // formal was bound to the row read as one value: `size()` gave
            // 0 and `foreach` walked the bits of its element type.
            let ExprKind::Ident(h) = &base.kind else {
                return None;
            };
            if h.root.is_none()
                && h.path.len() == 1
                && h.path[0].selects.is_empty()
                && Self::cond_expr_is_effect_free(index, false)
                && let Some(store) = self.dyn_name_lookup(&h.path[0].name.name).map(str::to_string)
            {
                let key = format!("{store}[{}]", self.eval_expr(index).to_i64()?);
                let row = self.has_dynamic_array(&key)
                    || self.coll_shape_at(&key).is_some_and(|(shape, depth)| {
                        depth >= 1
                            && matches!(shape.dims.get(depth), Some(Dim::Queue | Dim::Dyn))
                    });
                return row.then_some(key);
            }
            return None;
        }
        // §7.8, §13.5.2: a queue or dynamic-array member of an unpacked
        // struct (`s.q`, `this.s.q`), stored under its flattened name.
        if matches!(&arg.kind, ExprKind::MemberAccess(_))
            || matches!(&arg.kind, ExprKind::Ident(h) if h.path.len() >= 2)
        {
            if let Some(n) = self.class_struct_coll_name(arg)
                && self.ensure_struct_member_coll(&n)
            {
                return Some(n);
            }
            // §13.5, §8.23: a static array or queue of a class (`Cls::q`).
            if let Some(n) = self.class_scoped_array_store(arg) {
                return (self.has_array_entry(&n) || self.has_dynamic_array(&n)).then_some(n);
            }
            // A dotted name with no selects (`s.q` of a block or module
            // variable), which `class_struct_coll_name` leaves to the
            // flattened-name paths.
            if let ExprKind::Ident(h) = &arg.kind
                && h.path.iter().all(|seg| seg.selects.is_empty())
                && h.path
                    .last()
                    .is_some_and(|seg| self.struct_coll_member_possible(&seg.name.name))
                && self.root_may_hold_struct(arg)
                && let Some(n) = self.flat_member_name(arg)
                && self.ensure_struct_member_coll(&n)
            {
                return Some(n);
            }
        }
        // An element of a fixed array of queues / dynamic arrays
        // (`sub_program[hart]`).
        let indexed = match &arg.kind {
            ExprKind::Ident(h) if h.path.last().is_some_and(|s| !s.selects.is_empty()) => {
                self.selected_ident_coll_name(arg)
            }
            _ => None,
        };
        if let Some(n) = indexed.filter(|n| self.has_dynamic_array(n)) {
            return Some(n);
        }
        // §8.14: a hidden member of the reference's declared class
        // (`base_h.p`).
        let seen = self.shadowed_coll_rewrite(arg);
        let arg = seen.as_ref().unwrap_or(arg);
        // §7.2.1/§7.5: a dynamic / queue member of an unpacked STRUCT (`s.d`,
        // `s.in.q`, `a[k].q`) is a collection of its own, named by its path
        // wherever the struct lives (a variable, a formal, a subroutine
        // local) — it has no owning object handle to resolve.
        let member_path = match &arg.kind {
            ExprKind::Ident(h) => h.path.len() >= 2,
            ExprKind::MemberAccess { .. } => true,
            _ => false,
        };
        if xezim_core::vhdl::enabled() && member_path
            && self.struct_colls_possible()
            && let Some(n) = self.flat_member_name(arg)
            && self.ensure_struct_member_coll(&n)
            && self.module.dynamic_arrays.contains(&n)
        {
            return Some(n);
        }
        let cname = match &arg.kind {
            ExprKind::Ident(h) if h.path.len() == 1 => {
                let mut n = self.resolve_hier_name(h);
                // A subroutine-LOCAL queue actual lives under its
                // per-process rename (`@paths#7`). Resolving it to the bare
                // name made the formal look IDENTITY-bound to its own bare
                // storage, so the writeback was skipped and the callee's
                // results never reached the caller's local (UVM's
                // `get_full_hdl_path(paths)` returned an empty path list —
                // every backdoor access read 0).
                if let Some(r) = self.dyn_name_lookup(&n) {
                    n = std::borrow::Cow::Owned(r.to_string());
                } else if let Some(s) = self.instance_assoc_member(&n) {
                    n = std::borrow::Cow::Owned(s);
                }
                n.into_owned()
            }
            // §13.5.2: a queue/dynamic-array member of ANOTHER object passed
            // as the actual — `cb.doit(comp.q)` / `cb.doit(this.q)`, or a
            // member chain of any depth (`a.b.c.q`, parsed as a flattened
            // Ident path of plain segments). The HEAD is the base object;
            // each MIDDLE segment is a handle-valued property of the object
            // the preceding segment resolves to; the LAST segment names the
            // collection, stored per instance at `<handle>#member`.
            // (Scope-qualified names like `pkg::Class::queue` are a different
            // AST shape and resolve via static-property tables elsewhere.)
            ExprKind::Ident(h)
                if h.path.len() >= 2 && h.path.iter().all(|s| s.selects.is_empty()) =>
            {
                let head = &h.path[0].name.name;
                let leaf = h.path.last().unwrap().name.name.clone();
                // §13.5: a class receiver owns its member even when a module
                // array has the same leaf name. Hierarchical lookup can fall
                // back to that leaf, which is not a binding for the full path.
                // A head that is no variable names a scope: `top.a` is the
                // top module's own `a` (§23.6).
                let object = self.eval_ident_handle(head);
                if !self.bare_name_is_class_channel(head) {
                    let path = self.resolve_hier_name(h);
                    if (path.as_ref() != leaf || object.is_none()) && self.has_dynamic_array(&path)
                    {
                        return Some(path.into_owned());
                    }
                }
                let object = h.path[1..h.path.len() - 1]
                    .iter()
                    .fold(object, |obj, seg| self.member_handle(obj?, &seg.name.name));
                if let Some(name) = object.and_then(|obj| self.handle_collection_name(obj, &leaf)) {
                    name
                } else {
                    // §25.9: `o.v.a` of a virtual interface is in the
                    // instance that is bound to it.
                    let path = self.resolve_hier_name(h).into_owned();
                    let (owner, _) = path.rsplit_once('.')?;
                    if !self.is_interface_instance(owner) || !self.has_dynamic_array(&path) {
                        return None;
                    }
                    path
                }
            }
            ExprKind::MemberAccess(bx_member_access16) => {let (expr, member) = (&bx_member_access16.expr, &bx_member_access16.member);
                if bx_member_access16.scoped
                    && let ExprKind::Ident(h) = &expr.kind
                    && h.path.len() == 1
                    && self.module.classes.contains_key(&h.path[0].name.name)
                    && self.member_is_static_coll(&h.path[0].name.name, &member.name)
                {
                    self.class_scoped_static_coll(&h.path[0].name.name, &member.name)?
                } else {
                // Only a name some class declares as a collection can name
                // one here; anything else is answered before the receiver is
                // evaluated, which for a struct receiver (`s.m0`, a
                // method-local or a property) packed the whole struct to
                // learn it was no handle (§7.2, §8.4).
                if !self.coll_member_possible(&member.name) {
                    return None;
                }
                // Actuals are evaluated in the caller, including selected
                // handles in local/formal collections (`q[i].data`).
                let handle = self.eval_live_object_receiver(expr)?;
                self.handle_collection_name(handle, &member.name)?
                }
            }
            _ => return None,
        };
        if !self.has_array_entry(&*cname)
            && !self.has_dynamic_array(&*cname)
        {
            return None;
        }
        Some(cname)
    }

    /// §7.10 / §7.4.6: the elements of a SLICE of an unpacked collection
    /// used as a value (`q[1:$]`, `q[a+:n]`, `fixed[1:3]`), with the
    /// element width; `None` when `arg` is not such a slice (or one this
    /// helper does not model: an array of unpacked structs).
    /// For a queue or dynamic array an empty or reversed range (`q[3:1]`,
    /// `q[4:$]` on four elements) yields no elements, and bounds beyond
    /// either end are clamped (§7.10.1).
    pub(super) fn collection_slice_indices(
        &mut self,
        arg: &Expression,
    ) -> Option<(String, Vec<i64>, u32)> {
        let ExprKind::RangeSelect(bx_range_select) = &arg.kind
        else {
            return None;
        };let (base, kind, left, right) = (&bx_range_select.expr, &bx_range_select.kind, &bx_range_select.left, &bx_range_select.right);
        let name = match &base.kind {
            ExprKind::Index { .. } => self.queue_actual_storage(base),
            ExprKind::Call(_bx_call9) => self.queue_actual_storage(base),
            ExprKind::Ident(h) if h.path.len() > 1 => {
                self.expr_assoc_name(base).or_else(|| self.array_operand_name(base))
            }
            ExprKind::MemberAccess(_bx_member_access17) => {
                self.expr_assoc_name(base).or_else(|| self.array_operand_name(base))
            }
            _ => self.array_operand_name(base).or_else(|| {
                let ExprKind::Ident(h) = &base.kind else {
                    return None;
                };
                (!self.ident_shadowed_by_non_collection(h)).then(|| {
                    let mut nm = self.resolve_hier_name(h).into_owned();
                    if let Some(r) = self.dyn_name_lookup(&nm) {
                        nm = r.to_string();
                    } else if let Some(s) = self.instance_assoc_member(&nm) {
                        nm = s;
                    }
                    nm
                })
            }),
        }?;
        let (lo_a, hi_a, w, is_class_queue) = if let Some(t) = self.array_bounds_opt(&*name) {
            (t.0, t.1, t.2, false)
        } else if self.class_queue_prop(&name) {
            (0, -1, 32, true)
        } else {
            return None;
        };
        let live_size = self
            .live_coll_size(&name)
            .or_else(|| is_class_queue.then(|| self.get_queue_size(&name)));
        let is_dyn = live_size.is_some();
        let upper = live_size.map_or(hi_a, |n| n as i64 - 1);
        self.dollar_bound.push(upper);
        let l = self.eval_expr(left).to_index();
        let r = self.eval_expr(right).to_index();
        self.dollar_bound.pop();
        let Some((l, r)) = l.zip(r) else {
            return Some((name, Vec::new(), w));
        };
        let (from, to) = match kind {
            RangeKind::Constant => (l, r),
            RangeKind::IndexedUp if r > 0 => (l, l.saturating_add(r - 1)),
            RangeKind::IndexedDown if r > 0 => (l.saturating_sub(r - 1), l),
            _ => return Some((name, Vec::new(), w)),
        };
        let lo_b = if is_dyn { 0 } else { lo_a };
        let descending = !is_dyn && self.is_descending_array(&name);
        let (lo, hi) = if descending && *kind == RangeKind::Constant {
            (to, from)
        } else {
            (from, to)
        };
        let (lo, hi) = (lo.max(lo_b), hi.min(upper));
        let mut idx: Vec<i64> = if lo > hi {
            Vec::new()
        } else {
            (lo..=hi).collect()
        };
        if descending {
            idx.reverse();
        }
        Some((name, idx, w))
    }

    pub(super) fn collection_slice_values(
        &mut self,
        arg: &Expression,
    ) -> Option<(Vec<Value>, u32)> {
        let (name, idx, w) = self.collection_slice_indices(arg)?;
        if self.queue_elem_struct(&name).is_some() {
            return None;
        }
        Some((self.collection_values_at(&name, &idx, w), w))
    }

    pub(super) fn collection_values_at(&self, name: &str, indices: &[i64], width: u32) -> Vec<Value> {
        indices.iter().map(|&i| {
            self.get_signal_value_by_name(&Self::name_with_index(name, i))
                .or_else(|| self.coll_missing_elem_value(name))
                .unwrap_or_else(|| Value::zero(width))
        }).collect()
    }

    /// §13.5.2: stage a queue FORMAL's contents so the caller's shadowed
    /// storage can be restored BEFORE the ref/output writeback is applied.
    /// When `param` is already a per-call `@param#id` key, detach it from the
    /// expiring `formal_dyn` frame so it survives `pop_and_restore_queue_frame`
    /// in place with zero element copies.
    pub(super) fn stage_queue_param(&mut self, param: &str) -> String {
        if param.starts_with('@') {
            if let Some(formals) = self.formal_dyn.last_mut() {
                formals.retain(|(_, k)| k != param);
            }
            return param.to_string();
        }
        let id = self.next_dyn_id;
        self.next_dyn_id += 1;
        // §7.2.1: a member of a struct formal (`o.d`), of any dynamic kind.
        if param.contains('.') {
            let tmp = format!("{STRUCT_MEMBER_WB}{id}");
            if let Some(entry) = self.module.associative_arrays.get(param).copied() {
                class_metadata!(self.module.associative_arrays, insert(tmp.clone(), entry));
                self.copy_assoc_entries(&tmp, param);
                return tmp;
            }
            self.register_dyn_row_like(&tmp, param);
            if let Some((_, dt, _)) = self.struct_member_coll_of(param) {
                class_metadata!(self.module.var_decl_types, insert(tmp.clone(), dt));
            }
            self.copy_dyn_tree(&tmp, param);
            return tmp;
        }
        let tmp = format!("@wb#{}", id);
        let sz_key = format!("{}.size", param);
        let pre = format!("{}[", param);
        let mut moved_keys: Vec<String> = self.sig_keys_with_elem_prefix(&pre);
        if self.sig_contains_key(&sz_key) {
            moved_keys.push(sz_key.clone());
        }
        let moved: Vec<(String, Value)> = moved_keys
            .iter()
            .filter_map(|k| self.sig_get(k).map(|v| (k, v)))
            .map(|(k, v)| {
                let nk = if **k == sz_key {
                    format!("{}.size", tmp)
                } else {
                    format!("{}{}", tmp, &k[param.len()..])
                };
                (nk, v.clone())
            })
            .collect();
        for (k, v) in moved {
            self.sig_insert(k, v);
        }
        // The size may live in the compact table rather than `signals`.
        let sz = self.get_queue_size(param);
        if let Some(e) = self.array_bounds_opt(param) {
            class_metadata!(self.module.arrays, insert(tmp.clone(), e));
        }
        if self.has_dynamic_array(param) {
            class_metadata!(self.module.dynamic_arrays, insert(tmp.clone()));
        }
        if let Some(dt) = self.module.var_decl_types.get(param).cloned() {
            class_metadata!(self.module.var_decl_types, insert(tmp.clone(), dt));
        }
        for j in 0..sz {
            let (d, s2) = (format!("{}[{}]", tmp, j), format!("{}[{}]", param, j));
            if self.sig_contains_key(&d) {
                continue;
            }
            if let Some(v) = self.get_signal_value_by_name(&s2) {
                self.sig_insert(d, v);
            }
        }
        // §13.5.2: a row that is a collection itself is staged with its own
        // size and elements, like the outer array.
        if self.has_coll_rows {
            for j in 0..sz {
                let (d, s2) = (format!("{tmp}[{j}]"), format!("{param}[{j}]"));
                if self.has_dynamic_array(&s2) {
                    self.register_dyn_row_like(&d, &s2);
                    self.copy_dyn_tree(&d, &s2);
                }
            }
        }
        self.set_queue_size(&tmp, sz);
        tmp
    }

    /// Drop a staged queue temp created by `stage_queue_param`.
    pub(super) fn drop_staged_queue(&mut self, tmp: &str) {
        if tmp.starts_with("@wb#") {
            self.drop_seq_rows(tmp);
        } else if tmp.starts_with(STRUCT_MEMBER_WB) {
            if self.has_assoc_entry(tmp) {
                self.assoc_clear(tmp, true);
                class_metadata!(self.assoc_tables, remove(tmp));
                class_metadata!(self.module.associative_arrays, remove(tmp));
            } else {
                self.drop_seq_rows(tmp);
            }
        }
        self.cleanup_dyn_storage(tmp);
    }

    /// Copy a queue param's contents back to the caller's queue on return
    /// (ref/output/inout). The caller's queue may have grown or shrunk, so its
    /// stale element signals are cleared first.
    pub(super) fn writeback_queue_param(&mut self, param: &str, caller: &str) {
        if caller.is_empty() || param == caller {
            return;
        }
        if param.starts_with(STRUCT_MEMBER_WB) {
            if self.has_assoc_entry(param) {
                self.writeback_assoc_param(param, caller);
            } else {
                self.clear_coll(caller, StructCollKind::Queue);
                self.copy_whole_queue(caller, param);
            }
            return;
        }
        let size = self.get_queue_size(param);
        let w = self.array_bounds_opt(param).map(|t| t.2).unwrap_or(32);
        // §7.7: when the actual is a fixed-size array (`output int d[]`
        // passed `f_off[5:2]`), validate runtime size compatibility and write
        // back elements in left-to-right order WITHOUT overwriting the caller's
        // fixed-array metadata or bounds.
        if !self.has_dynamic_array(caller)
            && !self.has_assoc_entry(caller)
            && let Some((clo, chi, _)) = self.array_bounds_opt(caller)
        {
            let cap = (chi - clo + 1).max(0) as u64;
            if size != cap {
                self.emit_severity_text(
                    "Error",
                    &format!(
                        "Dynamic array formal '{}' size ({}) does not match fixed array actual '{}' size ({})",
                        param, size, caller, cap
                    ),
                );
                return;
            }
            let c_desc = self.is_descending_array(caller);
            let elem_su = self
                .p_elem_type(param)
                .or_else(|| self.p_elem_type(caller))
                .and_then(|dt| self.unpacked_struct_of(&dt));
            for j in 0..size {
                let cidx = if c_desc { chi - j as i64 } else { clo + j as i64 };
                let row = format!("{param}[{j}]");
                if self.has_coll_rows && self.has_dynamic_array(&row) {
                    // §13.5.2: a dynamic row goes back whole (see below).
                    let d = format!("{caller}[{cidx}]");
                    self.register_dyn_row_like(&d, &row);
                    self.copy_dyn_tree(&d, &row);
                } else if let Some(su) = &elem_su {
                    let (d, s) = (format!("{caller}[{cidx}]"), format!("{param}[{j}]"));
                    self.copy_unpacked_struct(&d, &s, su);
                } else if let Some(v) = self.get_signal_value_by_name(&format!("{param}[{j}]")) {
                    self.set_signal_value_by_name(&format!("{caller}[{cidx}]"), v);
                }
            }
            return;
        }
        // §13.5.2: an output or inout array is copied back whole, so a row
        // that is itself a dynamic array or queue (`output real s[][]`, and
        // deeper) carries its own size and elements. Copied as one value per
        // row, every row of the actual came back empty.
        let nested = self.has_coll_rows
            && (0..size).any(|j| self.has_dynamic_array(&format!("{param}[{j}]")));
        let vals: Vec<Value> = if nested {
            Vec::new()
        } else {
            (0..size)
                .map(|j| {
                    self.get_signal_value_by_name(&format!("{}[{}]", param, j))
                        .unwrap_or_else(|| Value::zero(w))
                })
                .collect()
        };
        // The actual's old rows are replaced, not merged into.
        if self.has_coll_rows {
            self.drop_seq_rows(caller);
        }
        let stale: Vec<String> = self.sig_keys_with_elem_prefix(&format!("{}[", caller));
        for k in stale {
            self.sig_remove(&k);
        }
        class_metadata!(self.module.arrays, insert(caller.to_string(), (0, -1, w)));
        class_metadata!(self.module.dynamic_arrays, insert(caller.to_string()));
        if nested {
            self.copy_dyn_tree(caller, param);
            return;
        }
        // §7.2: an element of an UNPACKED-struct queue is a set of member
        // leaves, not one value — copying `q[j]` alone moved nothing, so a
        // `ref pkt_t q[$]` came back with the right SIZE and every member
        // zero. Copy those elements member-wise.
        let elem_su = self
            .p_elem_type(param)
            .or_else(|| self.p_elem_type(caller))
            .and_then(|dt| self.unpacked_struct_of(&dt));
        if let Some(su) = elem_su {
            for j in 0..size {
                let (d, s) = (format!("{}[{}]", caller, j), format!("{}[{}]", param, j));
                self.copy_unpacked_struct(&d, &s, &su);
            }
            self.set_queue_size(caller, size);
            return;
        }
        for (j, v) in vals.into_iter().enumerate() {
            self.set_signal_value_by_name(&format!("{}[{}]", caller, j), v);
        }
        self.set_queue_size(caller, size);
    }

    /// LRM §8.4: evaluate a value argument destined for a queue/array
    /// element store. When the queue/array's element type is a class
    /// (registered via `module.array_elem_class`) and the arg is a
    /// bare `new(<args>)` call, construct an instance of that class
    /// and return its handle. Otherwise fall back to regular eval.
    pub(super) fn queue_eval_arg(&mut self, container_name: &str, arg: &Expression) -> Value {
        // §25.9: an element of a virtual-interface collection holds a vif
        // HANDLE — the instance the argument names (`vq.push_back(bus)`) or is
        // bound to (`vq.push_back(cfg.vif)`), as its handle token. Evaluating
        // the argument as a value yields neither: an interface instance has no
        // value and a vif property reads only its binding's existence.
        if self.vif_collection(container_name)
            && let Some(inst) = self.resolve_vif_rhs_name_strict(arg)
        {
            self.vif_tokens_stored = true;
            return Value::from_u64(Self::iface_handle_token(&inst), 32);
        }
        let class_name = self.module.array_elem_class.get(container_name).cloned();
        if let Some(cn) = class_name {
            // NOTE: a BARE `new` is deliberately not accepted here. `new` is
            // legal only in an assignment to a class handle (§8.7), so
            // `q.push_back(new)` is invalid SystemVerilog — the reference
            // simulator rejects it with a syntax error, and accepting it would
            // be an accepts-invalid. The `new(...)` Call form below is
            // pre-existing behavior.
            if let ExprKind::Call(bx_call10) = &arg.kind
            {let (func, call_args) = (&bx_call10.func, &bx_call10.args);
                let is_new = match &func.kind {
                    ExprKind::Ident(h) => h.path.last().is_some_and(|s| s.name.name == "new"),
                    _ => false,
                };
                if is_new {
                    if let Some(class_def) = self.module.classes.get(&cn).cloned() {
                        return self
                            .instantiate_class_with_type_args(&class_def, call_args, None)
                            .resize(32);
                    }
                }
            }
        }
        let v = self.eval_expr(arg);
        if self.is_string_collection(container_name)
            && !v.is_real
            && !self.operand_has_string_type(arg)
        {
            v.sv_string_strip_nul()
        } else {
            v
        }
    }

    /// §7.12.3: a reduction's result has the ELEMENT type — width AND
    /// signedness. Summing `byte fixed[4]` with u64 accumulation and a plain
    /// 32-bit result read 439 where the element-typed answer is -73 (0xB7 as
    /// signed 8-bit), and min/max compared signed elements unsigned.
    pub(super) fn array_elem_sign_width(&self, obj: &str) -> (u32, bool) {
        // An associative array (module, local or class property) has its
        // element type on record — elements need not start at key 0.
        if self.is_associative_array(obj) {
            if let Some(dt) = self.assoc_elem_decl_type(obj) {
                let w = self.assoc_elem_width(obj).unwrap_or_else(|| {
                    super::elaborate::resolve_type_width(
                        dt,
                        Some(&self.module.parameters),
                        Some(&self.module.typedefs),
                    )
                });
                let signed =
                    super::elaborate::is_type_signed_resolved(dt, &self.module.typedef_types);
                return (w.max(1), signed);
            }
        }
        let w = self.array_bounds_opt(obj)
            .map(|(_, _, w)| w)
            .or_else(|| self.array_2d_opt(obj).map(|(_, _, w)| w))
            .or_else(|| self.array_nd_opt(obj).map(|(_, w)| w))
            .or_else(|| {
                self.get_signal_value_by_name(&format!("{}[0]", obj))
                    .map(|v| v.width)
            })
            .unwrap_or(32)
            .max(1);
        let signed = self
            .module
            .var_decl_types
            .get(obj)
            .is_some_and(|dt| {
                super::elaborate::is_type_signed_resolved(dt, &self.module.typedef_types)
            })
            || self.signed_signals.contains(obj)
            || self.signed_class_coll(obj);
        (w, signed)
    }

    /// Whether `coll` is the instance-scoped storage of a class queue /
    /// dynamic-array property with a signed integral element type (see
    /// `signed_class_colls`).
    #[inline]
    pub(super) fn signed_class_coll(&self, coll: &str) -> bool {
        (!self.signed_class_colls.is_empty() && self.signed_class_colls.contains(coll))
            || self
                .parse_class_seq_slot(coll)
                .is_some_and(|(_, _, _, _, is_signed, _)| is_signed)
            || self
                .parse_class_extra_seq(coll)
                .is_some_and(|(_, _, _, _, is_signed, _)| is_signed)
            || (self.has_extra_class_colls
                && self.parse_owned_class_rel(coll).is_some_and(|(h, rel)| {
                    self.heap
                        .get(h)
                        .and_then(|o| o.as_deref())
                        .and_then(|i| i.extra_fixed_scalar(rel))
                        .is_some_and(|ec| ec.is_signed)
                }))
    }

    /// §6.11.1: an element stored into a signed-element class collection
    /// takes the element type's width and signedness, not the rvalue's.
    #[inline(never)]
    pub(super) fn fit_signed_class_coll_elem(&self, coll: &str, val: Value) -> Value {
        let mut v = match self.array_bounds_opt(coll) {
            Some((_, _, w)) if w > 0 && w != val.width => val.resize(w),
            _ => val,
        };
        v.is_signed = true;
        v
    }

    /// Direct value-based execution for `Insn::CallCollMethod` in bytecode VM.
    /// Avoids allocating synthetic AST `Expression` literals for `size`, `num`,
    /// `exists`, `delete` (0 and 1 arg), `first`, `last`, `next`, `prev`, and
    /// scalar queue `push_back`, `push_front`, `pop_front`, `pop_back`, `insert`.
    /// Returns `None` when the receiver or element shape requires the full
    /// expression-based fallback (`eval_builtin_method` / `exec_method_call`).
    pub(super) fn try_exec_coll_method_values(
        &mut self,
        raw_name: &str,
        mname: &str,
        base: usize,
        n_args: usize,
    ) -> Option<Value> {
        let bm = BuiltinM::classify(mname);
        if bm == BuiltinM::Other {
            return None;
        }
        let resolved = self.spec_static_coll_key(raw_name);
        let obj_name: &str = &resolved;
        // If `obj_name` is a bare name that could collide with a class handle,
        // class static, enum, or mailbox/semaphore, defer to the full path.
        if !obj_name
            .as_bytes()
            .iter()
            .any(|&b| matches!(b, b'#' | b'.' | b'[' | b':'))
            && !obj_name.starts_with('@')
        {
            if self.bare_receiver_is_class_handle(obj_name)
                || self.module.classes.contains_key(obj_name)
                || self.var_typedef_types.contains_key(obj_name)
                || self.module.enum_members.contains_key(obj_name)
            {
                return None;
            }
        }
        if matches!(bm, BuiltinM::Num)
            && let Some(handle) = self.resolve_container_handle(obj_name)
            && (self.mailboxes.contains_key(&handle) || self.semaphores.contains_key(&handle))
        {
            return None;
        }
        // Check if `obj_name` is actually a class handle whose class declares a method `mname`.
        if matches!(
            bm,
            BuiltinM::PushBack
                | BuiltinM::PushFront
                | BuiltinM::PopFront
                | BuiltinM::PopBack
                | BuiltinM::Insert
                | BuiltinM::Size
                | BuiltinM::Delete
                | BuiltinM::First
                | BuiltinM::Last
        ) && !obj_name.contains('#')
        {
            if let Some(h) = self
                .get_local_signal_or_static(obj_name)
                .and_then(|v| v.to_u64())
                .filter(|&h| h != 0)
            {
                if let Some(cn) = self
                    .heap
                    .get(h as usize)
                    .and_then(|o| o.as_ref())
                    .map(|i| i.class_name.clone())
                    && self.class_has_method(&cn, mname)
                {
                    return None;
                }
            }
        }

        match (bm, n_args) {
            (BuiltinM::Size | BuiltinM::Len, 0) => {
                if self.is_associative_array(obj_name) {
                    return Some(Self::int_count(self.assoc_len(obj_name) as u64));
                }
                if let Some(v) = self.sig_get(&Self::name_with_suffix(obj_name, ".size")) {
                    return Some(Self::int_count(v.to_u64().unwrap_or(0)));
                }
                if self.has_dynamic_array(obj_name) {
                    return Some(Self::int_count(self.get_queue_size(obj_name)));
                }
                if let Some((lo, hi, _)) = self.array_bounds_opt(obj_name) {
                    return Some(Self::int_count((hi - lo + 1) as u64));
                }
                if self.class_queue_prop(obj_name) {
                    return Some(Self::int_count(self.get_queue_size(obj_name)));
                }
                None
            }
            (BuiltinM::Num, 0) => {
                if self.is_associative_array(obj_name) {
                    return Some(Self::int_count(self.assoc_len(obj_name) as u64));
                }
                Some(Self::int_count(
                    self.assoc_top_level_keys_shared(obj_name).len() as u64,
                ))
            }
            (BuiltinM::Exists, 1) => {
                let kv = self
                    .vm_regs
                    .get(base)
                    .cloned()
                    .unwrap_or_else(|| Value::zero(32));
                if self.is_associative_array(obj_name) {
                    let Some(key) = self.assoc_key_from_packed_val(obj_name, &kv) else {
                        return Some(Value::from_u64(0, 1));
                    };
                    if self
                        .assoc_table(obj_name)
                        .is_some_and(|t| t.entries.contains_key(&key))
                    {
                        return Some(Value::from_u64(1, 1));
                    }
                    let elem_name = Self::name_with_key(obj_name, &key.to_canon_string());
                    if self.sig_contains_key(&elem_name)
                        || self.signal_name_to_id.contains_key(elem_name.as_str())
                        || self.has_dynamic_array(&elem_name)
                    {
                        return Some(Value::from_u64(1, 1));
                    }
                    let found = self.sig_contains_key(&Self::name_with_suffix(&elem_name, ".size"))
                        || self.sig_any_key_with_prefix(&Self::name_with_suffix(&elem_name, "["))
                        || self.sig_any_key_with_prefix(&Self::name_with_suffix(&elem_name, "."));
                    return Some(Value::from_u64(found as u64, 1));
                }
                let key = self.assoc_key_str(obj_name, &kv);
                let elem_name = Self::name_with_key(obj_name, &key);
                if self.sig_contains_key(&elem_name)
                    || self.signal_name_to_id.contains_key(elem_name.as_str())
                    || self.has_dynamic_array(&elem_name)
                {
                    return Some(Value::from_u64(1, 1));
                }
                if self
                    .assoc_elem_decl_type(obj_name)
                    .is_some_and(|dt| !self.assoc_elem_typedef_is_array(obj_name, dt))
                    && !self
                        .coll_shape_at(obj_name)
                        .is_some_and(|(shape, depth)| shape.dims.get(depth + 1).is_some())
                {
                    return Some(Value::from_u64(0, 1));
                }
                let found = self.sig_contains_key(&Self::name_with_suffix(&elem_name, ".size"))
                    || self.sig_any_key_with_prefix(&Self::name_with_suffix(&elem_name, "["))
                    || self.sig_any_key_with_prefix(&Self::name_with_suffix(&elem_name, "."));
                Some(Value::from_u64(found as u64, 1))
            }
            (BuiltinM::Delete, 0 | 1) => {
                if n_args == 0
                    && self.dynamic_assoc_dims.contains_key(obj_name)
                    && self.has_dynamic_array(obj_name)
                {
                    self.clear_dynamic_assoc_rows(obj_name, 0);
                    self.set_queue_size(obj_name, 0);
                    return Some(Value::zero(32));
                }
                if self.is_associative_array(obj_name) {
                    if n_args == 1 {
                        let kv = self
                            .vm_regs
                            .get(base)
                            .cloned()
                            .unwrap_or_else(|| Value::zero(32));
                        if let Some(key) = self.assoc_key_from_packed_val(obj_name, &kv) {
                            self.assoc_delete_key(obj_name, &key);
                        }
                    } else {
                        self.assoc_clear(obj_name, false);
                    }
                    return Some(Value::zero(32));
                }
                if self.has_array_entry(obj_name)
                    || self.has_dynamic_array(obj_name)
                    || self.class_queue_prop(obj_name)
                    || (obj_name.contains("::")
                        && self.sig_contains_key(&Self::name_with_suffix(obj_name, ".size")))
                {
                    if n_args == 1 {
                        let iv = self
                            .vm_regs
                            .get(base)
                            .cloned()
                            .unwrap_or_else(|| Value::zero(32));
                        let cur_size = self.get_queue_size(obj_name) as usize;
                        if !iv.has_xz()
                            && let Some(idx_i) = iv.to_i64()
                            && idx_i >= 0
                            && (idx_i as usize) < cur_size
                        {
                            let idx = idx_i as usize;
                            if self.queue_elem_ids.contains_key(obj_name) {
                                let detached_v = self.queue_elem_value(obj_name, idx_i);
                                self.qref_track_remove(obj_name, idx, detached_v);
                            }
                            if !self.queue_shift_fast(obj_name, idx as u64, cur_size as u64, false)
                            {
                                for i in idx..cur_size - 1 {
                                    self.queue_move_elem(obj_name, (i + 1) as u64, i as u64);
                                }
                            }
                            self.set_queue_size(obj_name, (cur_size - 1) as u64);
                        }
                    } else {
                        if self.queue_elem_ids.contains_key(obj_name) {
                            self.detach_all_qrefs(obj_name);
                        }
                        self.clear_dynamic_assoc_rows(obj_name, 0);
                        self.set_queue_size(obj_name, 0);
                    }
                    return Some(Value::zero(32));
                }
                None
            }
            (BuiltinM::PopFront, 0) => {
                let cur_size = self.get_queue_size(obj_name);
                if cur_size > 0 {
                    let val = self.popped_elem_value(obj_name, 0);
                    if self.queue_elem_ids.contains_key(obj_name) {
                        self.qref_track_remove(obj_name, 0, val.clone());
                    }
                    if !self.queue_shift_fast(obj_name, 0, cur_size, false) {
                        for i in 1..cur_size {
                            self.queue_move_elem(obj_name, i, i - 1);
                        }
                    }
                    self.set_queue_size(obj_name, cur_size - 1);
                    return Some(val);
                }
                Some(
                    self.coll_missing_elem_value(obj_name)
                        .or_else(|| {
                            self.is_string_collection(obj_name)
                                .then(|| Value::from_string(""))
                        })
                        .unwrap_or_else(|| Value::zero(32)),
                )
            }
            (BuiltinM::PopBack, 0) => {
                let cur_size = self.get_queue_size(obj_name);
                if cur_size > 0 {
                    let val = self.popped_elem_value(obj_name, cur_size as i64 - 1);
                    if self.queue_elem_ids.contains_key(obj_name) {
                        self.qref_track_remove(obj_name, (cur_size - 1) as usize, val.clone());
                    }
                    self.set_queue_size(obj_name, cur_size - 1);
                    return Some(val);
                }
                Some(
                    self.coll_missing_elem_value(obj_name)
                        .or_else(|| {
                            self.is_string_collection(obj_name)
                                .then(|| Value::from_string(""))
                        })
                        .unwrap_or_else(|| Value::zero(32)),
                )
            }
            (BuiltinM::PushBack | BuiltinM::PushFront, 1) | (BuiltinM::Insert, 2) => {
                // Only fast-path scalar queue elements (not unpacked structs or nested collections).
                if self.has_array_2d(obj_name)
                    || self.queue_elem_struct(obj_name).is_some()
                    || (self.has_coll_rows
                        && self
                            .coll_shape_at(obj_name)
                            .is_some_and(|(shape, depth)| depth + 1 < shape.dims.len()))
                    || (obj_name.ends_with(']') && self.is_declared_row(obj_name))
                {
                    return None;
                }
                let cur_size = self.get_queue_size(obj_name);
                let (index, mut val) = if bm == BuiltinM::Insert {
                    let iv = self
                        .vm_regs
                        .get(base)
                        .cloned()
                        .unwrap_or_else(|| Value::zero(32));
                    let idx = match iv.to_u64() {
                        Some(i)
                            if !iv.has_xz()
                                && !(iv.is_signed && iv.to_i64().is_some_and(|v| v < 0))
                                && i <= cur_size =>
                        {
                            i
                        }
                        _ => return Some(Value::zero(32)),
                    };
                    let v = self
                        .vm_regs
                        .get(base + 1)
                        .cloned()
                        .unwrap_or_else(|| Value::zero(32));
                    (idx, v)
                } else {
                    let v = self
                        .vm_regs
                        .get(base)
                        .cloned()
                        .unwrap_or_else(|| Value::zero(32));
                    let idx = if bm == BuiltinM::PushBack {
                        cur_size
                    } else {
                        0
                    };
                    (idx, v)
                };
                let full = self
                    .queue_max_size_for(obj_name)
                    .is_some_and(|max| cur_size >= u64::from(max));
                if index > cur_size {
                    return Some(Value::zero(32));
                }
                if !(full && index == cur_size) {
                    let end = cur_size - u64::from(full);
                    if val.is_fill && !val.is_real {
                        if self.coll_elem_is_real(obj_name) {
                            val = Value::from_f64(val.to_f64());
                        } else if let Some((_, _, w)) = self.array_bounds_opt(obj_name)
                            && w > 0
                        {
                            val = val.resize(w);
                        }
                    }
                    let val = self.fit_coll_store_elem(obj_name, val);
                    if index < end
                        && (full || !self.queue_shift_fast(obj_name, index, end, true))
                    {
                        for i in (index..end).rev() {
                            self.queue_move_elem(obj_name, i, i + 1);
                        }
                    }
                    let slot = Self::name_with_index(obj_name, index as i64);
                    self.set_signal_value_by_name(&slot, val);
                    if self.queue_elem_ids.contains_key(obj_name) {
                        let final_len = if full { cur_size } else { cur_size + 1 };
                        self.qref_track_insert(obj_name, index as usize, final_len as usize);
                    }
                }
                self.set_queue_size(obj_name, cur_size + 1);
                Some(Value::zero(32))
            }
            (BuiltinM::First | BuiltinM::Last | BuiltinM::Next | BuiltinM::Prev, 1)
                if self.is_associative_array(obj_name) =>
            {
                if self.assoc_struct_key_type(obj_name).is_some() {
                    return None;
                }
                let index_type = self.assoc_index_width_for(obj_name);
                let is_str = self.is_string_keyed_array(obj_name);
                let is_wild = self.is_wildcard_assoc_array(obj_name);
                let cur_val = self
                    .vm_regs
                    .get(base)
                    .cloned()
                    .unwrap_or_else(|| Value::zero(32));
                let arg_w = cur_val.width.max(1);
                let table_has_keys = self
                    .assoc_tables
                    .get(obj_name)
                    .is_some_and(|t| !t.entries.is_empty());
                if table_has_keys {
                    let found_key = if bm == BuiltinM::First {
                        self.assoc_tables
                            .get(obj_name)
                            .and_then(|t| t.entries.keys().next().cloned())
                    } else if bm == BuiltinM::Last {
                        self.assoc_tables
                            .get(obj_name)
                            .and_then(|t| t.entries.keys().next_back().cloned())
                    } else {
                        let Some(cur_key) = self.assoc_key_from_val(obj_name, &cur_val) else {
                            return Some(Value::zero(32));
                        };
                        self.assoc_tables.get(obj_name).and_then(|t| {
                            use std::ops::Bound;
                            if bm == BuiltinM::Next {
                                t.entries
                                    .range((Bound::Excluded(&cur_key), Bound::Unbounded))
                                    .next()
                                    .map(|(k, _)| k.clone())
                            } else {
                                t.entries
                                    .range((Bound::Unbounded, Bound::Excluded(&cur_key)))
                                    .next_back()
                                    .map(|(k, _)| k.clone())
                            }
                        })
                    };
                    if let Some(found) = found_key {
                        let mut status = 1i64;
                        if !is_str && !is_wild && index_type.is_some_and(|(kw, _)| arg_w < kw) {
                            status = -1;
                        }
                        let (_, ks) = index_type.unwrap_or((
                            arg_w,
                            matches!(
                                found,
                                super::assoc_store::AssocKey::Int64(_)
                                    | super::assoc_store::AssocKey::WideSigned { .. }
                            ),
                        ));
                        let mut new_v = found.to_value(arg_w, ks);
                        if !is_str {
                            new_v.is_signed = cur_val.is_signed;
                        }
                        if let Some(slot) = self.vm_regs.get_mut(base) {
                            *slot = new_v;
                        }
                        return Some(Self::signed_loop_val(status));
                    }
                    return Some(Value::zero(32));
                }
                let keys = self.assoc_top_level_keys_shared(obj_name);
                if keys.is_empty() {
                    return Some(Value::zero(32));
                }
                let wide = index_type.filter(|&(kw, _)| kw > 64 && !is_str);
                let all_numeric =
                    wide.is_none() && !is_str && keys.iter().all(|k| k.parse::<i128>().is_ok());
                let result_key = if bm == BuiltinM::First {
                    Some(keys[0].clone())
                } else if bm == BuiltinM::Last {
                    Some(keys[keys.len() - 1].clone())
                } else {
                    let (cur_num, cur_str) = if all_numeric {
                        (
                            self.assoc_key_str(obj_name, &cur_val).parse::<i128>().ok(),
                            String::new(),
                        )
                    } else if wide.is_some() {
                        (None, self.assoc_key_str(obj_name, &cur_val))
                    } else {
                        (None, cur_val.to_sv_string())
                    };
                    let order = |k: &str| {
                        if all_numeric {
                            k.parse::<i128>().ok().cmp(&cur_num)
                        } else if wide.is_some() {
                            wide_key_order(k, &cur_str)
                        } else {
                            (*decode_name_key(k)).cmp(cur_str.as_str())
                        }
                    };
                    let found = if bm == BuiltinM::Next {
                        keys.iter().find(|k| order(k).is_gt())
                    } else {
                        keys.iter().rev().find(|k| order(k).is_lt())
                    };
                    found.cloned()
                };
                if let Some(key) = result_key {
                    let mut status = 1i64;
                    if (all_numeric || wide.is_some())
                        && index_type.is_some_and(|(kw, _)| arg_w < kw)
                    {
                        status = -1;
                    }
                    let new_v = if let Some((kw, _)) = wide {
                        let mut v = Value::from_str_radix(&key, 16, kw).resize(arg_w);
                        v.is_signed = cur_val.is_signed;
                        v
                    } else if all_numeric {
                        let key_int = key.parse::<i128>().unwrap_or(0);
                        let mut v = Value::from_u64(key_int as u64, arg_w);
                        v.is_signed = cur_val.is_signed;
                        v
                    } else {
                        Self::name_key_value(&key)
                    };
                    if let Some(slot) = self.vm_regs.get_mut(base) {
                        *slot = new_v;
                    }
                    return Some(Self::signed_loop_val(status));
                }
                Some(Value::zero(32))
            }
            _ => None,
        }
    }

    pub(super) fn eval_builtin_method(
        &mut self,
        obj_name: &str,
        mname: &str,
        args: &[Expression],
    ) -> Option<Value> {
        // One string match classifies the method up front; every check below
        // is then an integer compare, and a name this function does not
        // implement returns before the receiver-key allocation and the scans
        // (the sequential `mname == ".."` chain cost a memcmp per arm).
        let bm = BuiltinM::classify(mname);
        if bm == BuiltinM::Other {
            return None;
        }
        let package_store = if !obj_name.contains([':', '.', '#', '['])
            && self.contested_pkg_vars.contains(obj_name)
            && !self.frame_scalar_shadows(obj_name)
            && self.dyn_name_lookup(obj_name).is_none()
            && self.instance_assoc_member(obj_name).is_none()
        {
            if let Some(Some(pkg)) = self.pkg_scope_stack.last() {
                self.pkg_qual_collection_key(pkg, obj_name)
            } else {
                self.contested_pkg_var_in_scope(obj_name)
            }
        } else {
            None
        };
        let obj_name = package_store.as_deref().unwrap_or(obj_name);
        // Per-specialization keying for STATIC collection properties of
        // parameterized classes (e.g. `static T m_q[$]` in `uvmq#(T)`):
        // rewrite the bare member name to the spec-aware storage key so each
        // specialization gets its own element/size cells. No-op for instance
        // methods and non-static/non-collection names.
        if env_set_cached!("XEZIM_BM_CENSUS") {
            eprintln!(
                "[bm] {} {} this={}",
                obj_name,
                mname,
                self.this_stack.last().copied().flatten().is_some()
            );
        }
        // §13.5.2: a built-in method of an aliased `ref` formal (`s.len()`)
        // reads the caller's storage now; the frame keeps the call-time copy.
        if self.ref_redirect_possible() {
            self.ref_alias_refresh_slot(obj_name);
        }
        let _resolved = self.spec_static_coll_key(obj_name);
        let obj_name: &str = &_resolved;
        // §8.10: inside a class method, a MEMBER collection shadows any
        // same-named module/package-scope collection. Several callers gate
        // on the bare name being registered globally before trying the
        // instance scope, so `queue.size()` inside `uvm_queue` read a phase-
        // graph function's global-by-bare-name local `queue[$]` instead of
        // `<this>#queue` — every pool queue reported a phantom size and null
        // elements (backdoor hdl paths came back empty). Rewrite centrally:
        // bare name + declared by the current class + not a true local.
        let _inst_scoped;
        let obj_name = if !obj_name
            .as_bytes()
            .iter()
            .any(|&b| matches!(b, b'#' | b'.' | b'['))
        {
            // §8.10 precedence for a BARE receiver — see
            // `bare_receiver_is_class_handle`.
            if self.bare_receiver_is_class_handle(obj_name) {
                return None;
            }
            // A bare CLASS-NAME receiver (`uvm_config_db#(T)` flattened to
            // `uvm_config_db`) is a STATIC-method call, not a collection.
            // Without this, `uvm_config_db::exists(...)` (and any other
            // class static whose name collides with a collection builtin)
            // fell through to the assoc-array `exists` handler and answered
            // 0 without ever running the class method body. Resolve the
            // specialization base (or bare name) against the class table
            // and bail so the class-static dispatch owns the call.
            if self.module.classes.contains_key(obj_name)
                || obj_name
                    .split('#')
                    .next()
                    .is_some_and(|b| self.module.classes.contains_key(b))
            {
                return None;
            }
            match self.dyn_name_lookup(obj_name) {
                None => match self.instance_assoc_member(obj_name) {
                    Some(scoped) => {
                        _inst_scoped = scoped;
                        _inst_scoped.as_str()
                    }
                    // §23.9 / §8.10: a bare name that is a scalar of the
                    // running frame or of `this` is not the module-level
                    // collection of that name (`str.len()` on a `string
                    // str` formal beside a module `string str[$]`).
                    None if (self.has_dynamic_array(obj_name)
                        || self.has_array_entry(obj_name)
                        || self.has_assoc_entry(obj_name))
                        && self.scalar_hides_module_coll(obj_name) =>
                    {
                        return None;
                    }
                    None => obj_name,
                },
                // A local under its per-call storage key: a same-named
                // registration elsewhere (another subroutine's bare local)
                // must not capture the call.
                Some(uq) if uq != obj_name => {
                    _inst_scoped = uq.to_string();
                    _inst_scoped.as_str()
                }
                Some(_) => obj_name,
            }
        } else {
            obj_name
        };
        // §6.19.6 — Enum methods first/last/next/prev/num on an enum-typed
        // signal. Look up the signal's type_name → enum_members[type_name]
        // (Vec<(name, value)> in declaration order, which IS the LRM
        // iteration order). Type info is on signal_type_names (keyed by
        // signal_id), since `self.module.signals` may not be the storage.
        // §6.19.6: first/last/num take no argument; next/prev take an OPTIONAL
        // count N (default 1) — `c.next(2)` steps two forward with wrapping.
        // A queue, dynamic or associative array of enumeration elements has
        // its own `num`, `first`, `last`, `next` and `prev` (§7.9, §7.10).
        if ((matches!(bm, BuiltinM::First | BuiltinM::Last | BuiltinM::Num) && args.is_empty())
            || (matches!(bm, BuiltinM::Next | BuiltinM::Prev) && args.len() <= 1))
            && !self.is_associative_array(obj_name)
            && !self.has_dynamic_array(obj_name)
        {
            let step_n: u64 = if matches!(bm, BuiltinM::Next | BuiltinM::Prev) {
                args.first()
                    .map(|a| self.eval_expr(a).to_u64().unwrap_or(1))
                    .unwrap_or(1)
            } else {
                0
            };
            let tn_opt: Option<String> = self
                .signal_name_to_id
                .get(obj_name)
                .and_then(|id| self.signal_type_names.get(id).cloned());
            // Anonymous `enum {...} v;` variables have no typedef name, so the
            // member list is keyed by the variable name itself (§6.19.6).
            // The flat signal-name lookup collides across scopes: a
            // METHOD-LOCAL `uvm_severity s;` resolved through whatever OTHER
            // `s` the table held (UVM is full of `string s;`/enum locals of
            // other types), so the walk in `reset_severity_counts()` stepped
            // through a foreign 2-member enum and cycled 0,1,0,… — the
            // missing `UVM_ERROR : 0` rows in every UVM report summary. The
            // DECLARATION recorded the local's true typedef in
            // `var_typedef_types`; that binding is the nearest scope, so it
            // takes precedence; the flat signal type and the anonymous-enum
            // key remain as fallbacks.
            let members_opt = self
                .var_typedef_types
                .get(obj_name)
                .and_then(|tn| self.module.enum_members.get(tn))
                .or_else(|| {
                    tn_opt
                        .as_ref()
                        .and_then(|tn| self.module.enum_members.get(tn))
                })
                .or_else(|| self.module.enum_members.get(obj_name))
                .cloned();
            {
                if let Some(members) = members_opt {
                    if members.is_empty() {
                        return Some(Value::zero(32));
                    }
                    // All enum members share the typedef's base width.
                    let mw = self
                        .signal_name_to_id
                        .get(members[0].0.as_str())
                        .and_then(|id| self.signal_widths.get(*id).copied())
                        .unwrap_or(32);
                    // §6.19: the result carries the ENUM's signedness (base
                    // type; default `int` is signed), so `es.first()` on
                    // `enum shortint {A=-1,...}` reads -1, not 65535.
                    let esigned = self.lookup_signal_signed(obj_name);
                    let emask: u64 = if mw >= 64 { u64::MAX } else { (1u64 << mw) - 1 };
                    let mk = |raw: u64| {
                        let mut v = Value::from_u64(raw & emask, mw);
                        v.is_signed = esigned;
                        v
                    };
                    return Some(match bm {
                        BuiltinM::Num => Self::int_count(members.len() as u64),
                        BuiltinM::First => mk(members[0].1),
                        BuiltinM::Last => mk(members[members.len() - 1].1),
                        BuiltinM::Next | BuiltinM::Prev => {
                            // Read the receiver like an ordinary identifier —
                            // LOCAL FRAME first. `get_signal_value_by_name`
                            // consults only the flat table, so a method-local
                            // (`uvm_severity s`) read whatever same-named
                            // variable that table held: `pos` never matched,
                            // next() answered the invalid-value default and
                            // UVM's severity walk cycled instead of advancing.
                            let cur_v = self
                                .get_local_or_signal(obj_name)
                                .or_else(|| self.get_signal_value_by_name(obj_name));
                            let cur_xz = cur_v.as_ref().is_some_and(|v| v.has_xz());
                            let cur = cur_v.as_ref().map(|v| v.to_u64().unwrap_or(0)).unwrap_or(0);
                            // Compare at the enum's WIDTH: the member table and
                            // the variable can hold the same value at different
                            // widths (a signed enum sign-extends on read), so a
                            // raw u64 compare never matched and every next/prev
                            // fell through to the invalid-value default.
                            let pos = if cur_xz {
                                None
                            } else {
                                members
                                    .iter()
                                    .position(|(_, v)| (*v & emask) == (cur & emask))
                            };
                            if let Some(p) = pos {
                                // LRM §6.19.6: next(N)/prev(N) step N places with
                                // wrapping (next of last -> first, prev of first
                                // -> last). N defaults to 1; N==0 returns current.
                                let len = members.len() as u64;
                                let step = (step_n % len) as usize;
                                let new_p = if bm == BuiltinM::Next {
                                    (p + step) % members.len()
                                } else {
                                    (p + members.len() - step) % members.len()
                                };
                                mk(members[new_p].1)
                            } else if self.module.two_state_signals.contains(obj_name) {
                                // §6.19.6: an invalid value maps to the base
                                // type's DEFAULT — 0 for 2-state.
                                Value::zero(mw)
                            } else {
                                // ... and x for a 4-state base.
                                Value::new(mw)
                            }
                        }
                        _ => unreachable!(),
                    });
                }
            }
        }
        // If obj_name is a mailbox/semaphore handle variable, don't treat it as
        // an array — bail (None) so the call falls through to the handle-based
        // container dispatch. The handle lives in a signal for a module/local
        // var, but in the instance's property map for a class member (e.g.
        // a container class's `local mailbox m`), so check both: a signal-only check
        // mis-routes a class-property mailbox's `num()`/`get()` to the array
        // path and reads 0.
        if matches!(
            mname,
            "num" | "put" | "get" | "peek" | "try_put" | "try_get" | "try_peek"
        ) {
            if let Some(handle) = self.resolve_container_handle(obj_name) {
                if self.mailboxes.contains_key(&handle) || self.semaphores.contains_key(&handle) {
                    return None;
                }
            }
        }
        if bm == BuiltinM::Size || bm == BuiltinM::Len {
            if let Some((h, slot, ..)) = self.parse_class_seq_slot(obj_name) {
                let len = self.heap[h].as_deref().map_or(0, |i| i.seq_len(slot) as u64);
                return Some(Self::int_count(len));
            }
            if let Some((h, rel, ..)) = self.parse_class_extra_seq(obj_name) {
                let len = self.heap[h].as_deref().map_or(0, |i| i.extra_seq_len(rel) as u64);
                return Some(Self::int_count(len));
            }
            // An associative array's size() == num(): count populated keys.
            if self.is_associative_array(obj_name) {
                return Some(Self::int_count(self.assoc_len(obj_name) as u64));
            }
            if let Some(v) = self.sig_get(&Self::name_with_suffix(obj_name, ".size")) {
                return Some(Self::int_count(v.to_u64().unwrap_or(0)));
            }
            // Dynamic-array/queue size may live in the compact signal table
            // (e.g. package- or module-scope `arr[] = {...}` whose `.size`
            // entry was materialised at elaboration time). A queue with NO
            // `.size` entry anywhere has never been touched — it is empty; do
            // NOT fall through to the `arrays` bounds, which are a (0, 63)
            // registration placeholder, not a length (a fresh module-scope
            // queue read size()==64).
            if self.has_dynamic_array(obj_name) {
                if let Some(v) =
                    self.get_signal_value_by_name(&Self::name_with_suffix(obj_name, ".size"))
                {
                    return Some(Self::int_count(v.to_u64().unwrap_or(0)));
                }
                return Some(Self::int_count(0));
            }
            if let Some((lo, hi, _)) = self.array_bounds_opt(obj_name) {
                return Some(Self::int_count((hi - lo + 1) as u64));
            }
            // Fallback for strings (value may be a frame-local/parameter).
            // Counts the content bytes — including embedded/trailing NULs,
            // which §21.2.1.4 unformatted dumps legitimately contain.
            let base_val = self
                .get_local_signal_or_static(obj_name)
                .or_else(|| self.get_signal_value_by_name(obj_name));

            if let Some(base) = base_val {
                return Some(Self::int_count(base.sv_string_len() as u64));
            }
            return Some(Self::int_count(0));
        }
        // §6.16.9 str.getc(i) — the byte value of character i (0 past the end).
        // Was unimplemented (returned 0), which made string glob matchers compare
        // every char as 0==0 — exact matches passed by accident but `*`/`?`
        // wildcards were never detected.
        if bm == BuiltinM::Getc {
            if let Some(idx_arg) = args.first() {
                let idx = Self::sv_int_arg(&self.eval_expr(idx_arg));
                let b = if idx >= 0 {
                    self.get_local_signal_or_static(obj_name)
                        .map_or(0, |v| v.sv_string_getc(idx as usize))
                } else {
                    0
                };
                return Some(Self::sv_byte(b));
            }
            return Some(Value::zero(8));
        }
        if bm == BuiltinM::Substr {
            if let Some(first) = args.first() {
                if let Some(second) = args.get(1) {
                    let start = Self::sv_int_arg(&self.eval_expr(first));
                    let end = Self::sv_int_arg(&self.eval_expr(second));
                    if start >= 0 && end >= start
                        && let Some(base) = self.get_local_signal_or_static(obj_name)
                    {
                        return Some(base.sv_string_slice(start as usize, end as usize));
                    }
                }
            }
            return Some(Value::zero(0));
        }
        // A class-handle receiver whose class defines a queue-builtin-named
        // method (e.g. `queue#(T)::push_back/get/size`) must dispatch the
        // USER method, never be treated as a native queue. The flattened
        // `Call{Ident}` path is guarded by `prefer_user_method`; this covers
        // the MemberAccess dispatch path (audit class-b gap). Return None so
        // the class-method dispatch below takes over. A real queue/array never
        // resolves `obj_name` to a live heap instance, so this is precise.
        if matches!(
            mname,
            "push_back"
                | "push_front"
                | "pop_front"
                | "pop_back"
                | "sort"
                | "rsort"
                | "reverse"
                | "shuffle"
                | "insert"
                | "get"
                | "size"
                | "delete"
                | "first"
                | "last"
        ) {
            if let Some(h) = self
                .get_local_signal_or_static(obj_name)
                .and_then(|v| v.to_u64())
                .filter(|&h| h != 0)
            {
                let cn = self
                    .heap
                    .get(h as usize)
                    .and_then(|o| o.as_ref())
                    .map(|i| i.class_name.to_string());
                if let Some(cn) = cn {
                    if self.class_has_method(&cn, mname) {
                        return None;
                    }
                }
            }
        }
        // §7.8.7, §7.10.1: a mutating method writes its receiver: a declared
        // row it selects is created first if its parent allows, else the
        // write is ignored (§7.4.5).
        if matches!(
            bm,
            BuiltinM::PushBack | BuiltinM::PushFront | BuiltinM::Insert
        ) && obj_name.ends_with(']')
            && self.is_declared_row(obj_name)
            && !self.ensure_row(obj_name)
        {
            return Some(Value::zero(32));
        }
        if bm == BuiltinM::PushBack {
            if let Some(arg) = args.first() {
                // LRM §8.4: if the queue's element type is a class and
                // the arg is a bare `new(...)` call, construct the
                // class instead of `eval_expr`-ing the call (which
                // returns 0 because the bare `new` has no class
                // context). The resulting handle is what gets pushed.
                let cur_size = self.get_queue_size(obj_name);
                self.insert_queue_elem(obj_name, cur_size, cur_size, arg);
            }
            return Some(Value::zero(32));
        }
        if bm == BuiltinM::PushFront {
            if let Some(arg) = args.first() {
                let cur_size = self.get_queue_size(obj_name);
                self.insert_queue_elem(obj_name, 0, cur_size, arg);
            }
            return Some(Value::zero(32));
        }
        if bm == BuiltinM::PopFront {
            let cur_size = self.get_queue_size(obj_name);
            if cur_size > 0 {
                let val = self.popped_elem_value(obj_name, 0);
                if self.queue_elem_ids.contains_key(obj_name) {
                    self.qref_track_remove(obj_name, 0, val.clone());
                }
                if !self.queue_shift_fast(obj_name, 0, cur_size, false) {
                    for i in 1..cur_size {
                        self.queue_move_elem(obj_name, i, i - 1);
                    }
                }
                self.set_queue_size(obj_name, cur_size - 1);
                return Some(val);
            }
            return Some(
                self.coll_missing_elem_value(obj_name)
                    .or_else(|| {
                        self.is_string_collection(obj_name)
                            .then(|| Value::from_string(""))
                    })
                    .unwrap_or_else(|| Value::zero(32)),
            );
        }
        if bm == BuiltinM::PopBack {
            let cur_size = self.get_queue_size(obj_name);
            if cur_size > 0 {
                let val = self.popped_elem_value(obj_name, cur_size as i64 - 1);
                if self.queue_elem_ids.contains_key(obj_name) {
                    self.qref_track_remove(obj_name, (cur_size - 1) as usize, val.clone());
                }
                self.set_queue_size(obj_name, cur_size - 1);
                return Some(val);
            }
            return Some(
                self.coll_missing_elem_value(obj_name)
                    .or_else(|| {
                        self.is_string_collection(obj_name)
                            .then(|| Value::from_string(""))
                    })
                    .unwrap_or_else(|| Value::zero(32)),
            );
        }
        if bm == BuiltinM::Sort || bm == BuiltinM::Rsort {
            let reverse = bm == BuiltinM::Rsort;
            let fixed = self.fixed_array_top_bounds(obj_name);
            let cur_size = match fixed {
                Some((lo, hi, _)) => (hi - lo + 1).max(0) as usize,
                None => self.get_queue_size(obj_name) as usize,
            };
            if cur_size > 1 {
                let idx_at = |pos: usize| -> i64 {
                    match fixed {
                        Some((_lo, hi, true)) => hi - pos as i64,
                        Some((lo, _hi, false)) => lo + pos as i64,
                        None => pos as i64,
                    }
                };
                // §7.12.2 + §11.4.8: a STRING element collection sorts
                // lexicographically, not by its little-endian packed-byte
                // integer ("uvm" would sort before "common.run").
                let is_str = self.is_string_collection(obj_name)
                    || self.class_coll_holds_strings(obj_name);
                let mut elements = Vec::with_capacity(cur_size);
                let mut key_buf = String::with_capacity(obj_name.len() + 16);
                for i in 0..cur_size {
                    key_buf.clear();
                    let _ = std::fmt::Write::write_fmt(
                        &mut key_buf,
                        format_args!("{}[{}]", obj_name, idx_at(i)),
                    );
                    if let Some(v) = self.get_signal_value_by_name(&key_buf) {
                        elements.push(v);
                    }
                }
                if is_str {
                    let keys = OrderKeys::of_typed(&elements, true);
                    let mut order: Vec<usize> = (0..elements.len()).collect();
                    if reverse {
                        order.sort_by(|&i, &j| keys.cmp(j, i));
                    } else {
                        order.sort_by(|&i, &j| keys.cmp(i, j));
                    }
                    let mut slots: Vec<Option<Value>> =
                        elements.into_iter().map(Some).collect();
                    elements = order.into_iter().filter_map(|i| slots[i].take()).collect();
                } else {
                    elements = Self::sorted_by_order_keys(elements, reverse);
                }
                for (i, v) in elements.into_iter().enumerate() {
                    key_buf.clear();
                    let _ = std::fmt::Write::write_fmt(
                        &mut key_buf,
                        format_args!("{}[{}]", obj_name, idx_at(i)),
                    );
                    self.set_signal_value_by_name(&key_buf, v);
                }
            }
            return Some(Value::zero(32));
        }
        if bm == BuiltinM::Reverse {
            let cur_size = match self.fixed_array_top_bounds(obj_name) {
                Some((lo, hi, _)) => (hi - lo + 1).max(0) as usize,
                None => self.get_queue_size(obj_name) as usize,
            };
            if cur_size > 1 {
                self.queue_reverse_in_place(obj_name, cur_size);
            }
            return Some(Value::zero(32));
        }
        // LRM §7.12.1 array `shuffle()` — Fisher-Yates in place using
        // the simulator's PRNG so seeded runs are reproducible.
        if bm == BuiltinM::Shuffle {
            use rand::Rng;
            let cur_size = match self.fixed_array_top_bounds(obj_name) {
                Some((lo, hi, _)) => (hi - lo + 1).max(0) as usize,
                None => self.get_queue_size(obj_name) as usize,
            };
            if cur_size > 1 {
                let mut order: Vec<usize> = (0..cur_size).collect();
                // Fisher-Yates over the index order, then move the elements.
                for i in (1..cur_size).rev() {
                    let j = self.cur_rng().gen_range(0..=i);
                    order.swap(i, j);
                }
                self.queue_permute(obj_name, &order);
            }
            return Some(Value::zero(32));
        }
        if bm == BuiltinM::Insert {
            if args.len() >= 2 {
                let iv = self.eval_expr(&args[0]);
                let cur_size = self.get_queue_size(obj_name);
                // §7.10.2.2: an index with x/z bits, a negative one or one
                // past `size()` leaves the queue unchanged.
                let idx = match iv.to_u64() {
                    Some(i)
                        if !iv.has_xz()
                            && !(iv.is_signed && iv.to_i64().is_some_and(|v| v < 0))
                            && i <= cur_size =>
                    {
                        i
                    }
                    _ => return Some(Value::zero(32)),
                };
                self.insert_queue_elem(obj_name, idx, cur_size, &args[1]);
            }
            return Some(Value::zero(32));
        }
        if bm == BuiltinM::Num {
            // §15.4.2: a mailbox's `num()` counts queued messages, which live in
            // `self.mailboxes` (keyed by handle), not in `obj[i]` signal slots.
            // This expression path (e.g. `m.num()` inside `$display(...)`) must
            // resolve the handle before falling back to the queue/assoc count.
            if let Some(handle) = self.resolve_container_handle(obj_name)
                && let Some(q) = self.mailboxes.get(&handle)
            {
                return Some(Self::int_count(q.len() as u64));
            }
            if self.is_associative_array(obj_name) {
                return Some(Self::int_count(self.assoc_len(obj_name) as u64));
            }
            return Some(Self::int_count(
                self.assoc_top_level_keys_shared(obj_name).len() as u64
            ));
        }
        if Self::is_array_reduction(bm) {
            return Some(self.reduce_array(obj_name, bm));
        }
        if bm == BuiltinM::Min || bm == BuiltinM::Max {
            let fixed = self.fixed_array_top_bounds(obj_name);
            let cur_size = match fixed {
                Some((lo, hi, _)) => (hi - lo + 1).max(0) as usize,
                None => self.get_queue_size(obj_name) as usize,
            };
            let idx_at = |pos: usize| -> i64 {
                match fixed {
                    Some((_lo, hi, true)) => hi - pos as i64,
                    Some((lo, _hi, false)) => lo + pos as i64,
                    None => pos as i64,
                }
            };
            let is_str =
                self.is_string_collection(obj_name) || self.class_coll_holds_strings(obj_name);
            let mut vals = Vec::with_capacity(cur_size);
            let mut key_buf = String::with_capacity(obj_name.len() + 16);
            for i in 0..cur_size {
                key_buf.clear();
                let _ = std::fmt::Write::write_fmt(
                    &mut key_buf,
                    format_args!("{}[{}]", obj_name, idx_at(i)),
                );
                if let Some(v) = self.get_signal_value_by_name(&key_buf) {
                    vals.push(v);
                }
            }
            if vals.is_empty() {
                return Some(Value::zero(32));
            }
            let keys = OrderKeys::of_typed(&vals, is_str);
            let pick = if bm == BuiltinM::Min {
                (0..vals.len()).min_by(|&i, &j| keys.cmp(i, j))
            } else {
                (0..vals.len()).max_by(|&i, &j| keys.cmp(i, j))
            };
            return Some(pick.map_or_else(|| Value::zero(32), |i| vals.swap_remove(i)));
        }
        if bm == BuiltinM::Unique || bm == BuiltinM::UniqueIndex {
            // §7.12.1: a locator method RETURNS a queue; it must not modify the
            // source. `r = q.unique()` / `r = q.unique_index()` is handled by the
            // locator path in BlockingAssign; a bare call (`void'(q.unique_index())`)
            // is a no-op.
            return Some(Value::zero(32));
        }
        if (bm == BuiltinM::Find
            || bm == BuiltinM::FindFirst
            || bm == BuiltinM::FindLast
            || bm == BuiltinM::FindIndex
            || bm == BuiltinM::FindFirstIndex
            || bm == BuiltinM::FindLastIndex)
            && (self.has_array_entry(obj_name)
                || self.is_associative_array(obj_name)
                || self.has_dynamic_array(obj_name))
        {
            let cur_size = self.get_queue_size(obj_name) as usize;
            let mut results = Vec::new();
            if let Some(callback) = args.first() {
                for i in 0..cur_size {
                    if let Some(v) = self.get_signal_value_by_name(&format!("{}[{}]", obj_name, i))
                    {
                        let idx_match = if mname.contains("index") {
                            Value::from_u64(i as u64, 32)
                        } else {
                            v.clone()
                        };
                        if let ExprKind::Binary {
                            op: BinaryOp::LogAnd,
                            ..
                        }
                        | ExprKind::Binary { op: _, .. } = &callback.kind
                        {
                            // Simple "with" clause: evaluate with item substituted
                            // For now just collect all non-zero
                            if v.to_u64().unwrap_or(0) != 0 {
                                results.push(idx_match);
                            }
                        } else {
                            results.push(idx_match);
                        }
                    }
                }
            }
            if mname.contains("first") {
                results.truncate(1);
            }
            if mname.contains("last") && !results.is_empty() {
                let last = results.pop().unwrap();
                results = vec![last];
            }
            return Some(if results.is_empty() {
                Value::zero(32)
            } else {
                results[0].clone()
            });
        }
        if bm == BuiltinM::Exists {
            if let Some(arg) = args.first() {
                if self.is_associative_array(obj_name) {
                    let Some(key) = self.eval_assoc_key(obj_name, arg) else {
                        return Some(Value::from_u64(0, 1));
                    };
                    if self
                        .assoc_table(obj_name)
                        .is_some_and(|t| t.entries.contains_key(&key))
                    {
                        return Some(Value::from_u64(1, 1));
                    }
                    let elem_name = Self::name_with_key(obj_name, &key.to_canon_string());
                    if self.sig_contains_key(&elem_name)
                        || self.signal_name_to_id.contains_key(elem_name.as_str())
                        || self.has_dynamic_array(&elem_name)
                    {
                        return Some(Value::from_u64(1, 1));
                    }
                    let found = self.sig_contains_key(&Self::name_with_suffix(&elem_name, ".size"))
                        || self.sig_any_key_with_prefix(&Self::name_with_suffix(&elem_name, "["))
                        || self.sig_any_key_with_prefix(&Self::name_with_suffix(&elem_name, "."));
                    return Some(Value::from_u64(found as u64, 1));
                }
                let kv = self.eval_expr(arg);
                let key = self.assoc_key_str(obj_name, &kv);
                let elem_name = Self::name_with_key(obj_name, &key);
                if self.sig_contains_key(&elem_name)
                    || self.signal_name_to_id.contains_key(elem_name.as_str())
                    || self.has_dynamic_array(&elem_name)
                {
                    return Some(Value::from_u64(1, 1));
                }
                if self
                    .assoc_elem_decl_type(obj_name)
                    .is_some_and(|dt| !self.assoc_elem_typedef_is_array(obj_name, dt))
                    && !self
                        .coll_shape_at(obj_name)
                        .is_some_and(|(shape, depth)| shape.dims.get(depth + 1).is_some())
                {
                    return Some(Value::from_u64(0, 1));
                }
                let found = self.sig_contains_key(&Self::name_with_suffix(&elem_name, ".size"))
                    || self.sig_any_key_with_prefix(&Self::name_with_suffix(&elem_name, "["))
                    || self.sig_any_key_with_prefix(&Self::name_with_suffix(&elem_name, "."));
                return Some(Value::from_u64(found as u64, 1));
            }
        }
        if bm == BuiltinM::Delete {
            if args.is_empty()
                && self.dynamic_assoc_dims.contains_key(obj_name)
                && self.has_dynamic_array(obj_name)
            {
                self.clear_dynamic_assoc_rows(obj_name, 0);
                self.set_queue_size(obj_name, 0);
                return Some(Value::zero(32));
            }
            if self.is_associative_array(obj_name) {
                if let Some(arg) = args.first() {
                    if let Some(key) = self.eval_assoc_key(obj_name, arg) {
                        self.assoc_delete_key(obj_name, &key);
                    }
                } else {
                    self.assoc_clear(obj_name, false);
                }
                return Some(Value::zero(32));
            }
            // §7.10.2.3: a queue keyed per specialization (`C#int::q`,
            // §8.25) is known by its size shadow alone.
            if self.has_array_entry(obj_name)
                || self.has_dynamic_array(obj_name)
                || (obj_name.contains("::")
                    && self.sig_contains_key(&Self::name_with_suffix(obj_name, ".size")))
            {
                if let Some(arg) = args.first() {
                    let iv = self.eval_expr(arg);
                    let cur_size = self.get_queue_size(obj_name) as usize;
                    if !iv.has_xz()
                        && let Some(idx_i) = iv.to_i64()
                        && idx_i >= 0
                        && (idx_i as usize) < cur_size
                    {
                        let idx = idx_i as usize;
                        if self.queue_elem_ids.contains_key(obj_name) {
                            let detached_v = self.queue_elem_value(obj_name, idx_i);
                            self.qref_track_remove(obj_name, idx, detached_v);
                        }
                        // Member-wise, for the same reason as `insert`.
                        if !self.queue_shift_fast(obj_name, idx as u64, cur_size as u64, false) {
                            for i in idx..cur_size - 1 {
                                self.queue_move_elem(obj_name, (i + 1) as u64, i as u64);
                            }
                        }
                        self.set_queue_size(obj_name, (cur_size - 1) as u64);
                    }
                } else {
                    if self.queue_elem_ids.contains_key(obj_name) {
                        self.detach_all_qrefs(obj_name);
                    }
                    self.clear_dynamic_assoc_rows(obj_name, 0);
                    self.set_queue_size(obj_name, 0);
                }
                return Some(Value::zero(32));
            }
        }
        if (bm == BuiltinM::First
            || bm == BuiltinM::Last
            || bm == BuiltinM::Next
            || bm == BuiltinM::Prev)
            && self.is_associative_array(obj_name)
        {
            let index_type = self.assoc_index_width_for(obj_name);
            let struct_dt = self.assoc_struct_key_type(obj_name);
            let is_str = self.is_string_keyed_array(obj_name);
            let is_wild = self.is_wildcard_assoc_array(obj_name);
            let table_has_keys = self
                .assoc_table(obj_name)
                .is_some_and(|t| !t.entries.is_empty());
            if table_has_keys {
                let found_key = if bm == BuiltinM::First {
                    self.assoc_table(obj_name)
                        .and_then(|t| t.entries.keys().next().cloned())
                } else if bm == BuiltinM::Last {
                    self.assoc_table(obj_name)
                        .and_then(|t| t.entries.keys().next_back().cloned())
                } else if let Some(arg) = args.first() {
                    let Some(cur_key) = self.eval_assoc_key(obj_name, arg) else {
                        return Some(Value::zero(32));
                    };
                    self.assoc_table(obj_name).and_then(|t| {
                        use std::ops::Bound;
                        if bm == BuiltinM::Next {
                            t.entries
                                .range((Bound::Excluded(&cur_key), Bound::Unbounded))
                                .next()
                                .map(|(k, _)| k.clone())
                        } else {
                            t.entries
                                .range((Bound::Unbounded, Bound::Excluded(&cur_key)))
                                .next_back()
                                .map(|(k, _)| k.clone())
                        }
                    })
                } else {
                    None
                };
                if let Some(found) = found_key {
                    let mut status = 1i64;
                    if let Some(arg) = args.first() {
                        if struct_dt.is_none() && !is_str && !is_wild {
                            let arg_w = self.eval_lvalue_width(arg);
                            if index_type.is_some_and(|(kw, _)| arg_w < kw) {
                                status = -1;
                            }
                        }
                        self.write_assoc_key_var(arg, &found, index_type, struct_dt.as_ref());
                    }
                    return Some(Self::signed_loop_val(status));
                }
                return Some(Value::zero(32));
            }
            let keys = self.assoc_top_level_keys_shared(obj_name);
            let wide =
                index_type.filter(|&(kw, _)| kw > 64 && !is_str);
            let all_numeric = wide.is_none()
                && !is_str
                && keys.iter().all(|k| k.parse::<i128>().is_ok());
            if keys.is_empty() {
                return Some(Value::zero(32));
            }
            let result_key = if bm == BuiltinM::First {
                Some(keys[0].clone())
            } else if bm == BuiltinM::Last {
                Some(keys[keys.len() - 1].clone())
            } else {
                if let Some(arg) = args.first() {
                    let cur_val = self.eval_expr(arg);
                    let (cur_num, cur_str) = if all_numeric {
                        (
                            self.assoc_key_str(obj_name, &cur_val).parse::<i128>().ok(),
                            String::new(),
                        )
                    } else if wide.is_some() {
                        (None, self.assoc_key_str(obj_name, &cur_val))
                    } else {
                        (None, cur_val.to_sv_string())
                    };
                    let order = |k: &str| {
                        if all_numeric {
                            k.parse::<i128>().ok().cmp(&cur_num)
                        } else if wide.is_some() {
                            wide_key_order(k, &cur_str)
                        } else {
                            (*decode_name_key(k)).cmp(cur_str.as_str())
                        }
                    };
                    let found = if bm == BuiltinM::Next {
                        keys.iter().find(|k| order(k).is_gt())
                    } else {
                        keys.iter().rev().find(|k| order(k).is_lt())
                    };
                    found.cloned()
                } else {
                    None
                }
            };
            if let Some(key) = result_key {
                let mut status = 1;
                if let Some(arg) = args.first() {
                    // §7.9.8: a narrower integral argument receives the
                    // truncated key and the method returns a signed -1.
                    let width = self.eval_lvalue_width(arg);
                    if (all_numeric || wide.is_some())
                        && index_type.is_some_and(|(kw, _)| width < kw)
                    {
                        status = -1;
                    }
                    if let Some((kw, ks)) = wide {
                        let mut v = Value::from_str_radix(&key, 16, kw);
                        v.is_signed = ks;
                        self.assign_value(arg, &v);
                    } else if all_numeric {
                        let key_int = key.parse::<i128>().unwrap_or(0);
                        self.assign_value(arg, &Value::from_u64(key_int as u64, width));
                    } else {
                        let key_val = Self::name_key_value(&key);
                        self.assign_value(arg, &key_val);
                    }
                }
                return Some(Self::signed_loop_val(status));
            } else {
                return Some(Value::zero(32));
            }
        }
        None
    }
}
