//! Simulator statement assignments.

use super::*;
#[allow(unused_imports)]
use crate::{log_eprintln as eprintln, log_println as println};

impl Simulator {
    pub(super) fn eval_number(&self, num: &NumberLiteral) -> Value {
        match num {
            NumberLiteral::Integer {
                size,
                signed,
                base,
                value,
                cached_val,
            } => {
                let r_for_w = match base {
                    NumberBase::Binary => 2,
                    NumberBase::Octal => 8,
                    NumberBase::Hex => 16,
                    NumberBase::Decimal => 10,
                };
                // §5.7.1: an UNSIZED literal is at least 32 bits, but must not
                // drop digits the source wrote — `'h123456789ABCDEF0` is 64 bits
                // of value and a flat 32 kept only the low half, silently.
                // The cached triple already carries the width the literal
                // was parsed at; an UNSIZED literal used to recompute it from
                // its text on every evaluation.
                let cached = cached_val.get();
                let w = match size {
                    Some(sz) => *sz,
                    None => match cached {
                        Some((_, _, cw)) => cw,
                        None => Value::unsized_integer_width(value, r_for_w, *signed),
                    },
                };
                // §5.7.1: an unsized all-x/all-z literal ('bx, 'hz, 'b?) is a
                // FILL — it must replicate to the consuming context, not stop
                // at 32 bits with zero-extension above.
                let xz_fill = size.is_none() && Value::unsized_xz_fill_char(value).is_some();
                // Fast path: return cached value (avoids re-parsing string)
                if let Some((vb, xz, cw)) = cached {
                    if cw == w {
                        let mut v = Value::from_inline(vb, xz, w);
                        v.is_signed = *signed;
                        v.is_fill = xz_fill;
                        return v;
                    }
                }
                let r = match base {
                    NumberBase::Binary => 2,
                    NumberBase::Octal => 8,
                    NumberBase::Hex => 16,
                    NumberBase::Decimal => 10,
                };
                let mut v = Value::from_literal_text(value, r, w);
                // §5.7.1/§27.4: a NEGATIVE literal whose TEXT carries the minus
                // sign (spelled `-2`, as `genvar_const_expr` substitutes a
                // negative genvar into a generate body) carries a sign `..1`
                // MSB. Mirror the cached fast-path's inline-storage
                // convention — width-`w` signed bits held sign-extended in the
                // 64-bit inline word (`genvar_const_expr` caches `(value as
                // u64, 0, 32)` = the 64-bit two's-complement already) — so a
                // widen in an unsigned expression context (a delay's 64-bit
                // tick arithmetic) keeps the sign instead of zero-extending
                // `-2` to 4294967294 (`-2 + 5` must be 3, not 4294967299).
                if *signed
                    && value.starts_with('-')
                    && w > 0
                    && w <= 64
                {
                    if let Some((vb, xz)) = v.inline_bits()
                        && (vb >> (w - 1)) & 1 == 1
                        && (xz >> (w - 1)) & 1 == 0
                        && w < 64
                    {
                        v = Value::from_inline(vb | (u64::MAX << w as u32), xz, w);
                    }
                }
                // Cache inline values (width <= 64)
                if w <= 64 {
                    if let Some((vb, xz)) = v.inline_bits() {
                        cached_val.set(Some((vb, xz, w)));
                    }
                }
                v.is_signed = *signed;
                v.is_fill = xz_fill;
                v
            }
            NumberLiteral::Real(f) => Value::from_f64(*f),
            // §5.8: a time literal in a value context scales to the MODULE's
            // timeunit, snapped to the precision so the result is exact —
            // `30000ps` under `timescale 1ns/1ps` must compare EQUAL to a
            // `$time` delta of 30, not 29.999999999999996 (the raw
            // secs/unit_s float residue). Computed as
            // round(secs * 10^-prec) / 10^(unit−prec), each by an exact power
            // of ten: a division by `10f64.powi(-15)` put `9200s` under
            // `1ns/1fs` 2048 fs short (§3.14.1).
            // (Delay contexts route through eval_delay_ticks instead.)
            NumberLiteral::Time(s) => {
                let (unit_exp, prec_exp) = self.current_timescale_exp();
                Value::from_f64(super::elaborate::time_literal_in_units(
                    *s, unit_exp, prec_exp,
                ))
            }
            // §5.7.1: unbased-unsized literal — a 1-bit FILL value; binary ops
            // and resize replicate it to the consuming context's width.
            NumberLiteral::UnbasedUnsized(c) => Value::fill_of(*c),
        }
    }

    /// Active tag of a tagged-union subject (§7.3.2), if it is one.
    pub(super) fn subject_union_tag(&mut self, subject: &Expression) -> Option<String> {
        if let Some((hint, _, su)) = self.tagged_union_dt_of_expr(subject) {
            let v = if let Some(ref n) = hint {
                self.get_local_or_signal(n)
                    .unwrap_or_else(|| self.eval_expr(subject))
            } else {
                self.eval_expr(subject)
            };
            if let Some((_, tag, _, _)) = self.decode_tagged_union_val(&su, &v, hint.as_deref()) {
                return Some(tag);
            }
        }
        if let ExprKind::Ident(h) = &Self::unparen(subject).kind {
            let n = self.resolve_hier_name(h);
            return self.active_union_tag.get(&*n).cloned();
        }
        None
    }

    fn match_pattern_val(
        &mut self,
        val: &Value,
        dt: Option<&DataType>,
        pat: &Pattern,
        kind: Option<&crate::ast::stmt::CaseKind>,
        binds: &mut Vec<(String, Value, Option<DataType>)>,
        storage_hint: Option<&str>,
    ) -> bool {
        match pat {
            Pattern::Wildcard => true,
            Pattern::Binding(id) => {
                binds.push((id.name.clone(), val.clone(), dt.cloned()));
                true
            }
            Pattern::Expr(e) => {
                let rhs = self.eval_expr(e);
                let tw = val.width.max(rhs.width).max(1);
                let a = val.resize(tw);
                let b = rhs.resize(tw);
                // §12.6.1: in a pattern-matching case, `casez` ignores z bits
                // and `casex` ignores x and z bits during each bit comparison;
                // an unqualified `case` compares them exactly.
                let eq = match kind {
                    Some(crate::ast::stmt::CaseKind::Casez) => a.casez_eq(&b),
                    Some(crate::ast::stmt::CaseKind::Casex) => a.casex_eq(&b),
                    _ => a.case_eq(&b),
                };
                eq.is_true()
            }
            Pattern::Tagged { tag, inner } => {
                let Some(su) = dt.and_then(|d| self.resolve_tagged_su(d)) else {
                    return false;
                };
                let Some((_, active_tag, mw, mdt)) =
                    self.decode_tagged_union_val(&su, val, storage_hint)
                else {
                    return false;
                };
                if active_tag != tag.name {
                    return false;
                }
                match inner {
                    None => true,
                    Some(ip) => {
                        let mv = self.extract_tagged_member_value(val, mw, &mdt, storage_hint);
                        self.match_pattern_val(&mv, Some(&mdt), ip, kind, binds, None)
                    }
                }
            }
            Pattern::Struct(members) => {
                let Some(dt) = dt else {
                    return false;
                };
                let DataType::Struct(su) = self.resolve_dt(dt) else {
                    return false;
                };
                // Collect member (name, offset, width, dt) MSB-first matching how the
                // struct payload was packed into `val`.
                let mut raw: Vec<(String, u32, DataType)> = Vec::new();
                for m in &su.members {
                    let mw = super::elaborate::resolve_type_width(
                        &m.data_type,
                        Some(&self.module.parameters),
                        Some(&self.module.typedefs),
                    );
                    for d in &m.declarators {
                        raw.push((d.name.name.clone(), mw, m.data_type.clone()));
                    }
                }
                let mut fields: Vec<(String, u32, u32, DataType)> = Vec::with_capacity(raw.len());
                let mut off = 0u32;
                for (mn, mw, mdt) in raw.into_iter().rev() {
                    fields.push((mn, off, mw, mdt));
                    off += mw;
                }
                fields.reverse();
                for (i, (name, sub)) in members.iter().enumerate() {
                    let target = match name {
                        Some(id) => fields.iter().find(|(n, _, _, _)| *n == id.name),
                        None => fields.get(i),
                    };
                    let Some((_, foff, fw, fdt)) = target else {
                        return false;
                    };
                    let mut fv = if *fw > 0 {
                        val.range_select((*foff + *fw - 1) as usize, *foff as usize)
                    } else {
                        Value::zero(1)
                    };
                    fv.is_signed =
                        super::elaborate::is_type_signed_resolved(fdt, &self.module.typedef_types);
                    if !self.match_pattern_val(&fv, Some(fdt), sub, kind, binds, None) {
                        return false;
                    }
                }
                true
            }
        }
    }

    /// Test a §12.6 pattern against `subject`, collecting `.v` bindings along
    /// with their static `DataType` when known (so chained `&&&` clauses can
    /// match against a nested tagged union or struct bound by an earlier clause).
    pub(super) fn match_pattern_typed(
        &mut self,
        subject: &Expression,
        pat: &Pattern,
        kind: Option<&crate::ast::stmt::CaseKind>,
        binds: &mut Vec<(String, Value, Option<DataType>)>,
    ) -> bool {
        match pat {
            Pattern::Wildcard => true,
            Pattern::Binding(id) => {
                let dt = self.pattern_subject_dt(subject);
                let v = self.eval_expr(subject);
                binds.push((id.name.clone(), v, dt));
                true
            }
            Pattern::Tagged { tag, inner } => {
                // The subject is usually a named union value whose type is known
                // statically, but it may also be a function call (e.g.
                // `case (f(...)) matches tagged Num .n: ...`), whose return type
                // resolves via call_return_datatype. Evaluate it once and decode
                // the active tag.
                let su_hint = self
                    .tagged_union_dt_of_expr(subject)
                    .map(|(hint, _, su)| (su, hint))
                    .or_else(|| {
                        let dt = self.call_return_datatype(subject)?;
                        let su = self.resolve_tagged_su(&dt)?;
                        Some((su, None))
                    });
                if let Some((su, hint)) = su_hint {
                    let v = if let Some(ref n) = hint {
                        self.get_local_or_signal(n)
                            .unwrap_or_else(|| self.eval_expr(subject))
                    } else {
                        self.eval_expr(subject)
                    };
                    let Some((_, active_tag, mw, mdt)) =
                        self.decode_tagged_union_val(&su, &v, hint.as_deref())
                    else {
                        return false;
                    };
                    if active_tag != tag.name {
                        return false;
                    }
                    return match inner {
                        None => true,
                        Some(ip) => {
                            let mv =
                                self.extract_tagged_member_value(&v, mw, &mdt, hint.as_deref());
                            self.match_pattern_val(&mv, Some(&mdt), ip, kind, binds, None)
                        }
                    };
                }
                match self.subject_union_tag(subject) {
                    Some(cur) if cur == tag.name => match inner {
                        Some(ip) => self.match_pattern_typed(subject, ip, kind, binds),
                        None => true,
                    },
                    _ => false,
                }
            }
            Pattern::Expr(e) => {
                let a = self.eval_expr(subject);
                let b = self.eval_expr(e);
                let tw = a.width.max(b.width).max(1);
                let a = a.resize(tw);
                let b = b.resize(tw);
                // §12.6.1: casez ignores z bits, casex ignores x and z bits.
                let eq = match kind {
                    Some(crate::ast::stmt::CaseKind::Casez) => a.casez_eq(&b),
                    Some(crate::ast::stmt::CaseKind::Casex) => a.casex_eq(&b),
                    _ => a.case_eq(&b),
                };
                eq.is_true()
            }
            // §12.6 structure pattern `'{a: .x, b: 3}`: members bind by name
            // when named, positionally otherwise.
            Pattern::Struct(members) => {
                if let Some(dt) = self.pattern_subject_dt(subject)
                    && matches!(self.resolve_dt(&dt), DataType::Struct(_))
                    && self.struct_members_ordered(subject).is_none()
                {
                    let val = self.eval_expr(subject);
                    return self.match_pattern_val(&val, Some(&dt), pat, kind, binds, None);
                }
                let Some(ordered) = self.struct_members_ordered(subject) else {
                    return false;
                };
                for (i, (name, sub)) in members.iter().enumerate() {
                    let target = match name {
                        Some(id) => ordered
                            .iter()
                            .find(|(n, _)| *n == id.name)
                            .map(|(_, e)| e.clone()),
                        None => ordered.get(i).map(|(_, e)| e.clone()),
                    };
                    let Some(t) = target else { return false };
                    if !self.match_pattern_typed(&t, sub, kind, binds) {
                        return false;
                    }
                }
                true
            }
        }
    }

    fn pattern_subject_dt(&mut self, subject: &Expression) -> Option<DataType> {
        let s = Self::unparen(subject);
        if let ExprKind::Ident(h) = &s.kind
            && h.path.len() == 1
            && h.path[0].selects.is_empty()
        {
            let name = &h.path[0].name.name;
            if let Some(dt) = self.pattern_binding_types.get(name) {
                return Some(dt.clone());
            }
            if let Some(dt) = self.module.var_decl_types.get(name) {
                return Some(dt.clone());
            }
        }
        None
    }

    /// Test a §12.6 pattern against `subject`, collecting `.v` bindings.
    #[allow(dead_code)]
    pub(super) fn match_pattern(
        &mut self,
        subject: &Expression,
        pat: &Pattern,
        binds: &mut Vec<(String, Value)>,
    ) -> bool {
        let mut typed = Vec::new();
        let ok = self.match_pattern_typed(subject, pat, None, &mut typed);
        if ok {
            for (n, v, _) in typed {
                binds.push((n, v));
            }
        }
        ok
    }

    /// Make pattern bindings visible as locals; returns state to undo them.
    #[allow(dead_code)]
    pub(super) fn push_pattern_bindings(
        &mut self,
        binds: &[(String, Value)],
    ) -> (bool, Vec<(String, Option<Value>)>) {
        let pushed = if self.local_stack.is_empty() {
            self.push_local_frame(HashMap::default());
            true
        } else {
            false
        };
        let mut saved = Vec::with_capacity(binds.len());
        if let Some(f) = self.local_stack.last_mut() {
            let f = f.make_mut();
            for (n, v) in binds {
                saved.push((n.clone(), f.insert(n.clone(), v.clone())));
            }
        }
        (pushed, saved)
    }

    #[allow(dead_code)]
    pub(super) fn pop_pattern_bindings(&mut self, st: (bool, Vec<(String, Option<Value>)>)) {
        let (pushed, saved) = st;
        if let Some(f) = self.local_stack.last_mut() {
            let f = f.make_mut();
            for (n, prev) in saved {
                match prev {
                    Some(v) => {
                        f.insert(n, v);
                    }
                    None => {
                        f.remove(&n);
                    }
                }
            }
        }
        if pushed {
            self.pop_local_frame();
        }
    }

    /// Push typed §12.6 pattern bindings (values + optional static `DataType`)
    /// into scope; returns undo state for `pop_pattern_bindings_typed`.
    pub(super) fn push_pattern_bindings_typed(
        &mut self,
        binds: &[(String, Value, Option<DataType>)],
    ) -> (
        bool,
        Vec<(String, Option<Value>)>,
        Vec<(String, Option<DataType>)>,
    ) {
        let pushed = if self.local_stack.is_empty() {
            self.push_local_frame(HashMap::default());
            true
        } else {
            false
        };
        let mut saved = Vec::with_capacity(binds.len());
        let mut saved_types = Vec::new();
        if let Some(f) = self.local_stack.last_mut() {
            let f = f.make_mut();
            for (n, v, dt) in binds {
                saved.push((n.clone(), f.insert(n.clone(), v.clone())));
                let prev_dt = match dt {
                    Some(d) => self.pattern_binding_types.insert(n.clone(), d.clone()),
                    None => self.pattern_binding_types.remove(n),
                };
                saved_types.push((n.clone(), prev_dt));
            }
        }
        (pushed, saved, saved_types)
    }

    pub(super) fn pop_pattern_bindings_typed(
        &mut self,
        st: (
            bool,
            Vec<(String, Option<Value>)>,
            Vec<(String, Option<DataType>)>,
        ),
    ) {
        let (pushed, saved, saved_types) = st;
        for (n, prev) in saved_types.into_iter().rev() {
            match prev {
                Some(dt) => {
                    self.pattern_binding_types.insert(n, dt);
                }
                None => {
                    self.pattern_binding_types.remove(&n);
                }
            }
        }
        if let Some(f) = self.local_stack.last_mut() {
            let f = f.make_mut();
            for (n, prev) in saved.into_iter().rev() {
                match prev {
                    Some(v) => {
                        f.insert(n, v);
                    }
                    None => {
                        f.remove(&n);
                    }
                }
            }
        }
        if pushed {
            self.pop_local_frame();
        }
    }

    pub(super) fn pop_pattern_binding_frames(
        &mut self,
        frames: Vec<(
            bool,
            Vec<(String, Option<Value>)>,
            Vec<(String, Option<DataType>)>,
        )>,
    ) {
        for frame in frames.into_iter().rev() {
            self.pop_pattern_bindings_typed(frame);
        }
    }

    /// True if `expr` is a §12.6.2 / §12.6.3 `cond_predicate` (`matches` or
    /// `&&&`-chained clauses, possibly wrapped in parentheses).
    pub(crate) fn cond_uses_pattern_match(expr: &Expression) -> bool {
        match &expr.kind {
            ExprKind::Matches { .. } => true,
            ExprKind::Paren(inner) => Self::cond_uses_pattern_match(inner),
            ExprKind::Binary {
                op: BinaryOp::CondAnd,
                ..
            } => true,
            _ => false,
        }
    }

    fn flatten_cond_predicate<'a>(expr: &'a Expression, out: &mut Vec<&'a Expression>) {
        let e = Self::unparen(expr);
        if let ExprKind::Binary {
            op: BinaryOp::CondAnd,
            left,
            right,
        } = &e.kind
        {
            Self::flatten_cond_predicate(left, out);
            Self::flatten_cond_predicate(right, out);
        } else {
            out.push(e);
        }
    }

    /// IEEE 1800-2023 §12.6.2 / §12.6.3: evaluate a `cond_predicate`
    /// left-to-right with short-circuit conjunction. Each `matches` clause
    /// pushes its `.name` bindings immediately so subsequent clauses AND the
    /// enclosing `if` true-arm / `?:` consequent see them. On a definite false
    /// clause, remaining clauses are skipped, all pushed frames are popped,
    /// and `(1'b0, [])` is returned. On true or ambiguous (X/Z from a Boolean
    /// filter clause), returns `(1'b1 | 1'bx, frames)` with bindings STILL
    /// active; the caller MUST pop `frames` via `pop_pattern_binding_frames`.
    #[allow(clippy::type_complexity)]
    pub(super) fn eval_cond_predicate(
        &mut self,
        expr: &Expression,
    ) -> (
        Value,
        Vec<(
            bool,
            Vec<(String, Option<Value>)>,
            Vec<(String, Option<DataType>)>,
        )>,
    ) {
        let mut clauses: Vec<&Expression> = Vec::new();
        Self::flatten_cond_predicate(expr, &mut clauses);
        let mut frames = Vec::new();
        let mut saw_x = false;
        for clause in clauses {
            if let ExprKind::Matches {
                expr: subj,
                pattern,
            } = &clause.kind
            {
                let mut binds = Vec::new();
                if !self.match_pattern_typed(subj, pattern, None, &mut binds) {
                    self.pop_pattern_binding_frames(frames);
                    return (Value::zero(1), Vec::new());
                }
                if !binds.is_empty() {
                    frames.push(self.push_pattern_bindings_typed(&binds));
                }
            } else {
                let v = self.eval_expr(clause);
                match v.is_nonzero() {
                    Some(false) => {
                        self.pop_pattern_binding_frames(frames);
                        return (Value::zero(1), Vec::new());
                    }
                    Some(true) => {}
                    None => {
                        saw_x = true;
                    }
                }
            }
        }
        if saw_x {
            (Value::new(1), frames)
        } else {
            (Value::ones(1), frames)
        }
    }

    /// §12.6.1: run the first item whose pattern matches (and whose `&&&`
    /// guard holds), with its `.v` bindings in scope; else the `default` item.
    pub(super) fn exec_case_matches(
        &mut self,
        subject: &Expression,
        items: &[CaseItem],
        kind: &crate::ast::stmt::CaseKind,
        unique_priority: Option<&crate::ast::stmt::UniquePriority>,
        span: crate::ast::Span,
    ) {
        use crate::ast::stmt::UniquePriority;
        // The case expression in a "matches" case is evaluated exactly once.
        // A named/member subject is a cheap read (no re-evaluation), but a
        // function-call subject would be re-invoked per item unless we hoist
        // its evaluation here.
        let hoisted: Option<(Value, Option<DataType>)> =
            if matches!(&Self::unparen(subject).kind, ExprKind::Call(_)) {
                let dt = self.call_return_datatype(subject);
                Some((self.eval_expr(subject), dt))
            } else {
                None
            };
        // Only `unique`/`unique0` need to inspect every item so the overlap
        // report can count the matching alternatives. A plain or `priority`
        // case selects the first passing item (§12.6.1), so later guards must
        // not be evaluated once that item has been found.
        let mut default_idx: Option<usize> = None;
        let mut match_count = 0usize;
        let scan = matches!(
            unique_priority,
            Some(UniquePriority::Unique) | Some(UniquePriority::Unique0)
        );
        struct ItemVerdict {
            idx: usize,
            binds: Vec<(String, Value, Option<DataType>)>,
        }
        let mut verdicts: Vec<ItemVerdict> = Vec::with_capacity(items.len());
        for (i, item) in items.iter().enumerate() {
            if item.is_default {
                if default_idx.is_none() {
                    default_idx = Some(i);
                }
                continue;
            }
            let Some(pat) = &item.pattern else { continue };
            let mut binds: Vec<(String, Value, Option<DataType>)> = Vec::new();
            let matched = match &hoisted {
                Some((v, dt)) => {
                    self.match_pattern_val(v, dt.as_ref(), pat, Some(kind), &mut binds, None)
                }
                None => self.match_pattern_typed(subject, pat, Some(kind), &mut binds),
            };
            if !matched {
                continue;
            }
            // Bindings are visible to both the guard and the body.
            let st = self.push_pattern_bindings_typed(&binds);
            let pass = match &item.guard {
                Some(g) => self.eval_expr(g).is_true(),
                None => true,
            };
            self.pop_pattern_bindings_typed(st);
            if pass {
                // A priority match suppresses the no-match diagnostic even
                // though it ends the scan immediately (§12.6.1).
                match_count += 1;
                verdicts.push(ItemVerdict { idx: i, binds });
                // §12.6.3: later guards may have side effects.
                if !scan {
                    break;
                }
            }
        }
        // Report BEFORE executing the matched arm so an overlapped case still
        // emits its violation report.
        if sv_parser::is_sv2023()
            && unique_priority.is_some()
            && self.unique_check_enabled(unique_priority)
        {
            let qual = match unique_priority {
                Some(UniquePriority::Unique) => "unique",
                Some(UniquePriority::Unique0) => "unique0",
                Some(UniquePriority::Priority) => "priority",
                None => "",
            };
            let atype = match unique_priority {
                Some(UniquePriority::Unique) => 32,
                Some(UniquePriority::Unique0) => 64,
                Some(UniquePriority::Priority) => 128,
                None => 0,
            };
            if match_count > 1
                && !matches!(unique_priority, Some(UniquePriority::Priority))
            {
                self.queue_unique_violation(span, format!(
                    "Warning: {qual} case statement: multiple items match ({qual} \
                     violation)",
                    qual = qual
                ), atype);
            } else if match_count == 0
                && default_idx.is_none()
                && matches!(
                    unique_priority,
                    Some(UniquePriority::Unique) | Some(UniquePriority::Priority)
                )
            {
                self.queue_unique_violation(span, format!(
                    "Warning: {qual} case statement: no item matches ({qual} violation)",
                    qual = qual
                ), atype);
            }
        }
        // Execute the first passing item (reproducing its bindings), else the
        // default item.
        if let Some(ItemVerdict { idx, binds }) = verdicts.into_iter().next() {
            let st = self.push_pattern_bindings_typed(&binds);
            self.exec_statement(&items[idx].stmt);
            self.pop_pattern_bindings_typed(st);
        } else if let Some(i) = default_idx {
            self.exec_statement(&items[i].stmt);
        }
    }

    /// IEEE 1800-2017 §9.3.2. A declaration at the head of a `fork` belongs to
    /// the fork BLOCK, not to a spawned process. Execute those in the forking
    /// process, then return only the statements that are actually processes.
    ///
    /// Every top-level item between `fork` and `join*` used to be spawned,
    /// declarations included. So `fork automatic int j = i; begin ... j ... end
    /// join_none` spawned two siblings with independently cloned frames: the
    /// declaration landed in one frame and the body read `j` from the other,
    /// as X. It appeared to work outside a loop only because a process with no
    /// captured loop variable gets no local frame at all, and the declaration
    /// then fell through to the global signal map, which the sibling shared.
    ///
    /// Running them here, BEFORE `inherit_fork_child_context` snapshots the
    /// context, gives each child its own copy at fork time — the per-spawn
    /// capture the construct exists for.
    /// Returns the statements to spawn. The declared names are appended to
    /// `auto_loop_vars` for the caller's spawn loop, which is what makes
    /// `inherit_fork_child_context` copy them into each child's frame by value.
    /// The caller must truncate `auto_loop_vars` back afterwards.
    ///
    /// Without that, a declaration executed in a process that has no local
    /// frame lands in the shared `signals` map, so every child reads whatever
    /// the LAST fork iteration wrote — the exact capture bug the construct
    /// exists to avoid (all five children saw `local_i == 4`).
    pub(super) fn exec_fork_block_decls<'a>(
        &mut self,
        stmts: &'a [Statement],
    ) -> (Vec<&'a Statement>, usize, bool) {
        let saved_auto_len = self.auto_loop_vars.len();
        let fork_has_scope = if !self.local_stack.is_empty() && Self::stmts_declare_vars(stmts) {
            if let Some(sv) = self.block_scope_enter(stmts) {
                self.block_scope_saves.push(sv);
                true
            } else {
                false
            }
        } else {
            false
        };
        let mut processes = Vec::with_capacity(stmts.len());
        for s in stmts {
            match &s.kind {
                StatementKind::VarDecl {
                    lifetime,
                    declarators,
                    ..
                } => {
                    self.exec_statement(s);
                    if self.local_stack.is_empty()
                        && !matches!(lifetime, Some(crate::ast::types::Lifetime::Static))
                    {
                        for d in declarators {
                            self.auto_loop_vars.push(d.name.name.clone());
                        }
                    }
                }
                StatementKind::ParamDecl { declarators, .. } => {
                    self.exec_statement(s);
                    if self.local_stack.is_empty() {
                        for d in declarators {
                            self.auto_loop_vars.push(d.name.name.clone());
                        }
                    }
                }
                _ => processes.push(s),
            }
        }
        (processes, saved_auto_len, fork_has_scope)
    }

    /// Collapse a canonical full-dimension packed fill into one write.
    ///
    /// The hot stimulus shape is
    /// `for (int i = LO; i <= HI; i++) packed_prefix[i] = invariant;`.
    /// Interpreting it element-by-element is expensive because the generic
    /// packed-index lvalue path rebuilds dimension and name state per store.
    /// When the loop covers one complete declared packed dimension and the RHS
    /// is pure and loop-invariant, the final operation is one replication.
    /// Uncertain shapes use the ordinary loop.
    pub(super) fn try_exec_full_packed_fill(
        &mut self,
        init: &[ForInit],
        condition: Option<&Expression>,
        step: &[Expression],
        body: &Statement,
    ) -> bool {
        if self.warn_x
            || self.vcd_writer.is_some()
            || !self.port_dumps.is_empty()
            || self.xtrace_file.is_some()
            || self.xtrace_writer.is_some()
            || self.fst_file.is_some()
            || self.fst_writer.is_some()
            || !self.forced_signals.is_empty()
            || !self.forced_names.is_empty()
            || !self.active_force_exprs.is_empty()
        {
            return false;
        }

        let [
            ForInit::VarDecl {
                name: loop_id,
                init: start_expr,
                ..
            },
        ] = init
        else {
            return false;
        };
        let loop_name = loop_id.name.as_str();
        let Some(condition) = condition else {
            return false;
        };
        let ExprKind::Binary {
            op: cmp,
            left,
            right: bound_expr,
        } = &condition.kind
        else {
            return false;
        };
        if !matches!(cmp, BinaryOp::Lt | BinaryOp::Leq)
            || Self::plain_ident_name(left).as_deref() != Some(loop_name)
            || !Self::packed_fill_expr_is_pure(bound_expr, loop_name)
        {
            return false;
        }
        let [step_expr] = step else { return false };
        let ExprKind::Unary { op, operand } = &step_expr.kind else {
            return false;
        };
        if !matches!(op, UnaryOp::PreIncr | UnaryOp::PostIncr)
            || Self::plain_ident_name(operand).as_deref() != Some(loop_name)
            || !Self::packed_fill_expr_is_pure(start_expr, loop_name)
        {
            return false;
        }
        // The collapse assumes the trip count cannot change while procedural
        // writes trigger eager settle work. Numeric constant expressions are
        // sufficient for the hot stimulus loops; parameter/signal bounds use
        // the normal implementation until const metadata is available here.
        let mut bound_reads: HashSet<String> = HashSet::default();
        Self::collect_leaf_idents(start_expr, &mut bound_reads);
        Self::collect_leaf_idents(bound_expr, &mut bound_reads);
        if !bound_reads.is_empty() {
            return false;
        }

        let Some(start) = self.eval_expr(start_expr).to_i64() else {
            return false;
        };
        let Some(bound) = self.eval_expr(bound_expr).to_i64() else {
            return false;
        };
        let end = if matches!(cmp, BinaryOp::Lt) {
            match bound.checked_sub(1) {
                Some(v) => v,
                None => return false,
            }
        } else {
            bound
        };
        if end < start {
            return false;
        }
        let count = match usize::try_from(end - start + 1) {
            Ok(n) if n > 1 && n <= (1 << 20) => n,
            _ => return false,
        };

        let body_stmts: &[Statement] = match &body.kind {
            StatementKind::SeqBlock { stmts, .. } => stmts,
            _ => std::slice::from_ref(body),
        };
        if body_stmts.is_empty() {
            return false;
        }

        // Evaluate invariant RHSes only after proving none reads a destination
        // written by this collapsed loop.
        let mut dest_roots: HashSet<String> = HashSet::default();
        for st in body_stmts {
            let StatementKind::BlockingAssign { lvalue, .. } = &st.kind else {
                return false;
            };
            let ExprKind::Index {
                expr: prefix,
                index,
            } = &lvalue.kind
            else {
                return false;
            };
            if Self::plain_ident_name(index).as_deref() != Some(loop_name) {
                return false;
            }
            let Some((root, _)) = Self::packed_fill_root_and_depth(prefix) else {
                return false;
            };
            let Some(leaf) = root.path.last().map(|s| s.name.name.clone()) else {
                return false;
            };
            if !dest_roots.insert(leaf) {
                return false;
            }
        }

        let mut writes: Vec<(Expression, Value)> = Vec::with_capacity(body_stmts.len());
        for st in body_stmts {
            let StatementKind::BlockingAssign { lvalue, rvalue } = &st.kind else {
                return false;
            };
            if !Self::packed_fill_expr_is_pure(rvalue, loop_name) {
                return false;
            }
            let mut rhs_reads: HashSet<String> = HashSet::default();
            Self::collect_leaf_idents(rvalue, &mut rhs_reads);
            if rhs_reads.iter().any(|n| dest_roots.contains(n)) {
                return false;
            }

            let ExprKind::Index { expr: prefix, .. } = &lvalue.kind else {
                return false;
            };
            let Some((root, depth)) = Self::packed_fill_root_and_depth(prefix) else {
                return false;
            };
            let root_name = self.resolve_hier_name(root);
            if self.has_array_entry(&*root_name)
                || self.has_array_2d_or_nd(&*root_name)
                || self.has_dynamic_array(&*root_name)
                || self.has_assoc_entry(&*root_name)
            {
                return false;
            }
            let Some(&(decl_l, decl_r)) = self
                .module
                .packed_full_dims
                .get(&*root_name)
                .and_then(|dims| dims.get(depth))
            else {
                return false;
            };
            let (decl_lo, decl_hi) = (decl_l.min(decl_r), decl_l.max(decl_r));
            if start != decl_lo || end != decl_hi || count != (decl_hi - decl_lo + 1) as usize {
                return false;
            }

            let elem_w = self.infer_lhs_width(lvalue).max(1);
            let prefix_w = self.infer_lhs_width(prefix).max(1);
            if (elem_w as usize).saturating_mul(count) != prefix_w as usize {
                return false;
            }
            let piece = self.eval_expr(rvalue).resize_for_assign(elem_w);
            let fill = Value::concat_refs(std::iter::repeat_n(&piece, count));
            writes.push(((**prefix).clone(), fill));
        }

        for (target, fill) in writes {
            self.assign_value(&target, &fill);
            self.settle_after_proc_write();
        }
        self.packed_blocking_fill_collapses += 1;
        true
    }

    /// Root identifier and number of already-consumed packed dimensions for a
    /// plain `root[i][j]...` prefix.
    pub(super) fn packed_fill_root_and_depth(
        mut expr: &Expression,
    ) -> Option<(&HierarchicalIdentifier, usize)> {
        let mut depth = 0usize;
        while let ExprKind::Index { expr: inner, .. } = &expr.kind {
            depth += 1;
            expr = inner;
        }
        match &expr.kind {
            ExprKind::Ident(h) => Some((h, depth)),
            _ => None,
        }
    }

    pub(super) fn packed_fill_expr_is_pure(expr: &Expression, loop_name: &str) -> bool {
        match &expr.kind {
            ExprKind::Number(_) | ExprKind::StringLiteral(_) => true,
            ExprKind::Ident(h) => {
                !(h.path.len() == 1 && h.path[0].name.name == loop_name)
                    && h.path.iter().all(|p| {
                        p.selects
                            .iter()
                            .all(|s| Self::packed_fill_expr_is_pure(s, loop_name))
                    })
            }
            ExprKind::Paren(e) => Self::packed_fill_expr_is_pure(e, loop_name),
            ExprKind::Unary { op, operand } => {
                !matches!(
                    op,
                    UnaryOp::PreIncr | UnaryOp::PostIncr | UnaryOp::PreDecr | UnaryOp::PostDecr
                ) && Self::packed_fill_expr_is_pure(operand, loop_name)
            }
            ExprKind::Binary { op, left, right } => {
                !matches!(op, BinaryOp::Assign)
                    && Self::packed_fill_expr_is_pure(left, loop_name)
                    && Self::packed_fill_expr_is_pure(right, loop_name)
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                Self::packed_fill_expr_is_pure(condition, loop_name)
                    && Self::packed_fill_expr_is_pure(then_expr, loop_name)
                    && Self::packed_fill_expr_is_pure(else_expr, loop_name)
            }
            ExprKind::Concatenation(parts) => parts
                .iter()
                .all(|e| Self::packed_fill_expr_is_pure(e, loop_name)),
            ExprKind::Replication(bx_replication) => {let (count, exprs) = (&bx_replication.count, &bx_replication.exprs);
                Self::packed_fill_expr_is_pure(count, loop_name)
                    && exprs
                        .iter()
                        .all(|e| Self::packed_fill_expr_is_pure(e, loop_name))
            }
            ExprKind::Index { expr, index } => {
                Self::packed_fill_expr_is_pure(expr, loop_name)
                    && Self::packed_fill_expr_is_pure(index, loop_name)
            }
            ExprKind::RangeSelect(bx_range_select) => {let (expr, left, right) = (&bx_range_select.expr, &bx_range_select.left, &bx_range_select.right);
                Self::packed_fill_expr_is_pure(expr, loop_name)
                    && Self::packed_fill_expr_is_pure(left, loop_name)
                    && Self::packed_fill_expr_is_pure(right, loop_name)
            }
            _ => false,
        }
    }

    /// §7.2, §13.4.1: hand over the returned array `name` of unpacked
    /// structs, its elements `idx` in order, through a store of its own that
    /// records the element type, so the caller copies each element member by
    /// member. Frame teardown wipes a subroutine-local array before the
    /// caller reads it, which left the copy empty.
    pub(super) fn snapshot_ret_structs(
        &mut self,
        name: &str,
        idx: &[i64],
        su: &crate::ast::types::StructUnionType,
    ) {
        let snap = Self::RET_STRUCT_SNAP;
        if name != snap {
            let w = self.array_bounds_opt(name).map_or(32, |t| t.2);
            class_metadata!(self.module.arrays, insert(snap.to_string(), (0, -1, w)));
            class_metadata!(self.module.dynamic_arrays, insert(snap.to_string()));
            class_metadata!(
                self.module.var_decl_types,
                insert(snap.to_string(), DataType::Struct(su.clone()))
            );
            for (pos, i) in idx.iter().enumerate() {
                self.copy_unpacked_struct(&format!("{snap}[{pos}]"), &format!("{name}[{i}]"), su);
            }
            self.set_queue_size(snap, idx.len() as u64);
        }
        self.pending_ret_collection = Some(snap.to_string());
    }

    /// §7.6/§13.4.1: snapshot a fixed unpacked return in declaration
    /// order before its local storage is restored or destroyed. The reserved
    /// return store has zero-based indices, independently of the source range.
    pub(super) fn snapshot_ret_fixed(&mut self, name: &str) -> bool {
        if self.has_dynamic_array(name) {
            return false;
        }
        let Some((lo, hi, _)) = self.array_bounds_opt(name) else {
            // §7.4.5, §13.4.1: a multi-dimensional fixed return hands over
            // its leaves, left to right in every dimension.
            let Some(leaves) = self.ret_fixed_leaf_names(name) else {
                return false;
            };
            const RET_SNAP: &str = "__xz_ret_coll__";
            for (pos, leaf) in leaves.iter().enumerate() {
                if let Some(v) = self.get_signal_value_by_name(leaf) {
                    self.set_signal_value_by_name(&format!("{RET_SNAP}[{pos}]"), v);
                }
            }
            self.set_queue_size(RET_SNAP, leaves.len() as u64);
            self.pending_ret_collection = Some(RET_SNAP.to_string());
            return true;
        };
        let descending = self.is_descending_array(name);
        // §7.2, §13.4.1: an unpacked-struct element has member leaves and no
        // value of its own. Its copy goes to a store of its own that records
        // the element type, so the caller copies it member by member too.
        if let Some(su) = self.queue_elem_struct(name) {
            let idx: Vec<i64> = if descending {
                (lo..=hi).rev().collect()
            } else {
                (lo..=hi).collect()
            };
            self.snapshot_ret_structs(name, &idx, &su);
            return true;
        }
        const RET_SNAP: &str = "__xz_ret_coll__";
        for pos in 0..=(hi - lo) {
            let idx = if descending { hi - pos } else { lo + pos };
            if let Some(v) = self.get_signal_value_by_name(&format!("{name}[{idx}]")) {
                self.set_signal_value_by_name(&format!("{RET_SNAP}[{pos}]"), v);
            }
        }
        self.set_queue_size(RET_SNAP, (hi - lo + 1) as u64);
        self.pending_ret_collection = Some(RET_SNAP.to_string());
        true
    }

    /// §13.4.1: `return '{..}` of a function whose result is a fixed array of
    /// more dimensions or of unpacked structures is `f = '{..}; return f;`,
    /// as such a value is only ever held element by element.
    pub(super) fn return_fixed_array_pattern(&mut self, e: &Expression) {
        if !matches!(self.unpacked_pattern(e).kind, ExprKind::AssignmentPattern(_)) {
            return;
        }
        let Some(dt) = self.return_frame_type() else {
            return;
        };
        let of_structs = |sim: &mut Self| {
            sim.fn_ret_coll_dims(&dt).is_some_and(|dims| {
                matches!(
                    dims.first(),
                    Some(
                        crate::ast::types::UnpackedDimension::Range { .. }
                            | crate::ast::types::UnpackedDimension::Expression { .. }
                    )
                )
            }) && sim.unpacked_struct_of(&dt).is_some()
        };
        if self.typedef_fixed_nd_dims(&dt).is_none() && !of_structs(self) {
            return;
        }
        let Some(name) = self.return_variable_name() else {
            return;
        };
        let target = Self::bare_ident_expr(name.clone(), e.span);
        let stmt = Statement::new(
            StatementKind::BlockingAssign { lvalue: target.clone(), rvalue: e.clone() },
            e.span,
        );
        self.exec_stmt_blocking_assign(&stmt, &target, e);
        let stored = self.dyn_name_lookup(&name).map_or(name, str::to_string);
        self.snapshot_ret_fixed(&stored);
    }

    /// The variable of the running function that holds its result.
    fn return_variable_name(&self) -> Option<String> {
        if let Some(ReturnPatternType::Method(m)) = self.fn_ret_frames.last()
            && let crate::ast::decl::ClassMethodKind::Function(f) = &m.kind
        {
            return Some(f.name.name.name.clone());
        }
        self.func_call_stack.last().cloned()
    }

    /// The element names of the multi-dimensional fixed unpacked array
    /// `name` of scalar elements, left to right in every dimension (§7.4.5,
    /// §7.6); `None` for a one-dimensional, dynamic or struct-element array.
    pub(super) fn ret_fixed_leaf_names(&self, name: &str) -> Option<Vec<String>> {
        if !self.has_array_2d_or_nd(name)
            || self.has_dynamic_array(name)
            || self.queue_elem_struct(name).is_some()
        {
            return None;
        }
        let (dims, _) = self.unpacked_decl_shape(name)?;
        if dims.len() < 2
            || dims
                .iter()
                .try_fold(1u64, |n, &(l, r)| n.checked_mul(l.abs_diff(r) + 1))
                .is_none_or(|n| n > 1 << 20)
        {
            return None;
        }
        let lists: Vec<Vec<i64>> = dims
            .iter()
            .map(|&(l, r)| if l <= r { (l..=r).collect() } else { (r..=l).rev().collect() })
            .collect();
        Some(
            Self::cartesian_indices(&lists)
                .into_iter()
                .map(|t| {
                    let mut leaf = name.to_string();
                    for i in t {
                        leaf.push('[');
                        leaf.push_str(&i.to_string());
                        leaf.push(']');
                    }
                    leaf
                })
                .collect(),
        )
    }

    /// The multi-dimensional fixed array a call's returned elements are
    /// copied into (`A = f(..)` with `A` declared `int A[2][3]`); `None` for
    /// any other destination, which `pending_coll_dst` resolves.
    fn pending_coll_dst_nd(&self, lvalue: &Expression) -> Option<String> {
        let ExprKind::Ident(h) = &lvalue.kind else {
            return None;
        };
        if h.path.iter().any(|seg| !seg.selects.is_empty()) {
            return None;
        }
        let bare = h.path.last().map(|s| s.name.name.as_str()).unwrap_or("");
        let n = self
            .dyn_name_lookup(bare)
            .map(|s| s.to_string())
            .unwrap_or_else(|| self.resolve_hier_name(h).into_owned());
        self.has_array_2d_or_nd(&n).then_some(n)
    }

    /// §7.4.6 Table 7-1: assign declared member defaults when reading an
    /// out-of-bounds / missing element of a flat/module unpacked-struct array.
    /// Class-property collections return `false` so they fall through to
    /// [`Self::assign_struct_memberwise`].
    fn try_assign_oob_struct_defaults(
        &mut self,
        dst: &str,
        rvalue: &Expression,
        su: &crate::ast::types::StructUnionType,
    ) -> bool {
        let ExprKind::Index { expr: base_e, .. } = &rvalue.kind else {
            return false;
        };
        if !Self::cond_expr_is_effect_free(base_e, false)
            || self.class_prop_struct_of(base_e).is_some()
        {
            return false;
        }
        let Some(bn) = self.flat_member_name(base_e) else {
            return false;
        };
        if bn.contains('#')
            || self.instance_assoc_member(&bn).is_some()
            || self.resolve_locator_storage(&bn) != bn
            || self
                .this_stack
                .last()
                .copied()
                .flatten()
                .is_some_and(|h| self.class_prop_struct(h, &bn).is_some())
        {
            return false;
        }
        if !(self.has_array_entry(&bn)
            || self.has_array_2d_or_nd(&bn)
            || self.has_dynamic_array(&bn)
            || self.is_associative_array(&bn))
        {
            return false;
        }
        // §7.9.11 applies to a whole missing element as well as field reads.
        let explicit = self.is_associative_array(&bn)
            && self
                .assoc_table(&bn)
                .is_some_and(|t| t.compound_default.is_some())
            && Self::cond_expr_is_effect_free(rvalue, false)
            && self.flat_member_name(rvalue).is_some();
        let mut leaves = Vec::new();
        self.unpacked_struct_leaf_defaults(dst, su, 0, &mut leaves);
        for (k, dv, _) in leaves {
            let value = explicit
                .then(|| {
                    self.assoc_table(&bn)?
                        .compound_default
                        .as_ref()?
                        .get(&k[dst.len()..])
                        .cloned()
                })
                .flatten()
                .unwrap_or(dv);
            self.set_signal_value_by_name(&k, value);
        }
        true
    }

    /// The full path's step after evaluating a call RHS: a collection the
    /// call just returned (`pending_ret_collection`) is copied whole into a
    /// collection target. `true` when the assignment is done.
    pub(super) fn assign_pending_ret_collection(&mut self, lvalue: &Expression) -> bool {
        let Some(src) = self.take_pending_ret_collection() else {
            return false;
        };
        // §13.4, §7.9.9: an associative array returned by the call.
        if src == Self::RET_ASSOC_SNAP {
            let Some(dst) = self.ret_assoc_operand_name(lvalue) else {
                return false;
            };
            self.copy_assoc_entries(&dst, &src);
            self.settle_after_proc_write();
            return true;
        }
        let dst: Option<String> = self
            .pending_coll_dst(lvalue)
            .or_else(|| self.pending_coll_dst_nd(lvalue));
        let Some(dst) = dst else {
            return false;
        };
        if dst != src {
            if let Some((lo, hi, _)) = self.array_bounds_opt(&dst)
                && !self.has_dynamic_array(&dst)
            {
                // §7.6: whole-array assignment pairs elements in each
                // declaration's order, including descending/nonzero ranges.
                let descending = self.is_descending_array(&dst);
                if src == Self::RET_STRUCT_SNAP
                    && let Some(su) = self.queue_elem_struct(&src)
                {
                    let avail = self.get_queue_size(&src);
                    if avail == (hi - lo + 1) as u64 {
                        for pos in 0..=(hi - lo) {
                            let idx = if descending { hi - pos } else { lo + pos };
                            self.copy_unpacked_struct(
                                &Self::name_with_index(&dst, idx),
                                &Self::name_with_index(&src, pos),
                                &su,
                            );
                        }
                    }
                } else {
                    for pos in 0..=(hi - lo) {
                        let idx = if descending { hi - pos } else { lo + pos };
                        if let Some(v) = self.get_signal_value_by_name(&format!("{src}[{pos}]")) {
                            self.set_signal_value_by_name(&format!("{dst}[{idx}]"), v);
                        }
                    }
                }
            } else if let Some(leaves) = self.ret_fixed_leaf_names(&dst)
                && self.get_queue_size(&src) == leaves.len() as u64
            {
                // §7.6: a multi-dimensional fixed destination takes the
                // returned elements left to right in every dimension.
                for (pos, leaf) in leaves.iter().enumerate() {
                    if let Some(v) = self.get_signal_value_by_name(&format!("{src}[{pos}]")) {
                        self.set_signal_value_by_name(leaf, v);
                    }
                }
            } else {
                self.copy_whole_queue(&dst, &src);
            }
        }
        self.settle_after_proc_write();
        true
    }

    /// Take the pending collection return for a consumer that reads it by
    /// name. A compiled `RetCollection` defers its `__xz_ret_coll__[i]`
    /// snapshot (the values wait in `vm_ret_vals`); materialize it here so
    /// every by-name reader sees this call's elements, not an older snapshot.
    pub(super) fn take_pending_ret_collection(&mut self) -> Option<String> {
        const RET_SNAP: &str = "__xz_ret_coll__";
        let src = self.pending_ret_collection.take()?;
        if src == RET_SNAP
            && let Some(vals) = self.vm_ret_vals.take()
        {
            for (i, v) in vals.iter().enumerate() {
                let name = format!("{RET_SNAP}[{i}]");
                self.set_signal_value_by_name(&name, v.clone());
                if !self.width_contains_key(&name) {
                    self.widths.insert(name, 32);
                }
            }
            self.set_queue_size(RET_SNAP, vals.len() as u64);
        }
        Some(src)
    }

    /// §13.5.1: a collection returned by an actual expression is evaluated
    /// once in the caller and copied before the callee's frame is entered.
    pub(super) fn collection_call_actual(&mut self, arg: &Expression) -> Option<String> {
        self.ret_collection_operand(arg).flatten()
    }

    /// §13.4.1: when `arg` is a call returning an unpacked array, evaluate
    /// it once and name the store holding the returned elements:
    /// `Some(None)` when the call ran but handed back no collection, `None`
    /// (nothing evaluated) when `arg` is no such call.
    pub(super) fn ret_collection_operand(&mut self, arg: &Expression) -> Option<Option<String>> {
        let arg = Self::unparen(arg);
        let ExprKind::Call(bx_call) = &arg.kind else {
            return None;
        };let func = &bx_call.func;
        // §7.10.2.4, §7.10.2.5: a pop of a queue of fixed-size rows.
        if let Some(src) = self.pop_row_operand(arg) {
            return Some(Some(src));
        }
        let data_type = if matches!(&func.kind, ExprKind::MemberAccess(bx_member_access)
            if matches!(bx_member_access.expr.kind, ExprKind::Call(_)))
        {
            // §13.4.1: resolve a call receiver from its declared return
            // type without executing it during the collection probe.
            let decl = self.call_return_type(func)?;
            self.fn_ret_coll_dims(&decl)
                .or_else(|| self.typedef_fixed_nd_dims(&decl))?;
            decl
        } else {
            if !self.call_returns_collection(func) {
                return None;
            }
            self.call_return_type(func)
                .or_else(|| self.static_call_return_type(func))?
        };
        Some(self.eval_ret_collection(arg, data_type))
    }

    /// §8.10: the declared return type of a static method called through
    /// its class, `C::f()`, which `call_return_type` (resolving a receiver
    /// object) does not answer.
    fn static_call_return_type(&self, func: &Expression) -> Option<DataType> {
        let ExprKind::Ident(h) = &func.kind else {
            return None;
        };
        let [cls, m] = h.path.as_slice() else {
            return None;
        };
        if !self.module.classes.contains_key(&cls.name.name) {
            return None;
        }
        self.class_method_return_type(&cls.name.name, &m.name.name)
    }

    fn eval_ret_collection(&mut self, arg: &Expression, data_type: DataType) -> Option<String> {
        let width = resolve_type_width(
            &data_type,
            Some(&self.module.parameters),
            Some(&self.module.typedefs),
        );
        self.pending_ret_collection = None;
        self.vm_ret_vals = None;
        self.eval_expr(arg);
        let name = self.take_pending_ret_collection()?;
        if name == "__xz_ret_coll__" {
            // A returned value has a zero-based sequence, even when its
            // source was a fixed array with another declared range (§7.6).
            // The return side channel supplies size and leaves; collection
            // consumers also need its type and storage classification.
            class_metadata!(self.module.arrays, insert(name.clone(), (0, -1, width)));
            class_metadata!(self.module.dynamic_arrays, insert(name.clone()));
            class_metadata!(self.module.var_decl_types, insert(name.clone(), data_type));
        } else if name == Self::RET_ASSOC_SNAP {
            // §21.2.1.7: the element type of a returned associative array
            // (an enum prints its labels, a string is quoted).
            class_metadata!(self.module.var_decl_types, insert(name.clone(), data_type));
        }
        Some(name)
    }

    /// Resolve the whole-collection storage name that a collection-return
    /// assignment `q = f(..)` writes into, for the destination expression
    /// `lvalue`. This is the exact resolution shared by the historic
    /// `assign_pending_ret_collection` copy and the compiled flat-value fast
    /// path: a rename-frame local / dynamic-array name (via [`dyn_name_lookup`])
    /// or an [`expr_assoc_name`] instance-scoped collection; the associative
    /// case is excluded (an assoc assign keeps the AST copy path).
    pub(super) fn pending_coll_dst(&mut self, lvalue: &Expression) -> Option<String> {
        let byname = if let ExprKind::Ident(h) = &lvalue.kind {
            let bare = h.path.last().map(|s| s.name.name.as_str()).unwrap_or("");
            let n = self
                .dyn_name_lookup(bare)
                .map(|s| s.to_string())
                .unwrap_or_else(|| {
                    // §8.25: a specialization has its own static collections.
                    let n = self.resolve_hier_name(h).into_owned();
                    self.spec_static_coll_key(&n).into_owned()
                });
            (self.has_dynamic_array(&n) || self.has_array_entry(&n))
                .then_some(n)
        } else {
            None
        };
        byname.or_else(|| {
            self.expr_assoc_name(lvalue)
                .filter(|an| !self.is_associative_array(an))
        })
    }
    /// Snapshot the operands before replacing any destination elements (§10.10).
    fn assign_unpacked_concat<'e>(
        &mut self,
        lname: &str,
        exprs: &'e [Expression],
        check_rows: bool,
        first_row: Option<(&'e Expression, super::unpacked_slices::UnpackedLayout<'e>)>,
    ) {
        if self.assign_fixed_rows_concat(lname, exprs) {
            return;
        }
        let is_dyn = self.has_dynamic_array(lname) || self.class_queue_prop(lname);
        let elem_is_scalar = self.foreach_dims(lname).is_none_or(|d| d.len() == 1);
        let items: Vec<_> = exprs.iter().collect();
        // §10.10 / §7.8: in a queue (or array) of ASSOCIATIVE
        // arrays, an associative operand (`q = {src}`) is one
        // whole element: its entries are copied into it.
        // Evaluated as one value, the element kept no entries.
        if self.concat_has_assoc_rows(lname) {
            self.assign_assoc_rows_concat(lname, &items, is_dyn);
            return;
        }
        // §10.10: into a queue or dynamic array whose elements are themselves
        // arrays (`q = {r1, row_t'{1, 2}}` of `row_t q[$]`), an item of the
        // element type is ONE element. Flattened into element values, every
        // row was lost.
        if is_dyn
            && !self.concat_has_non_array_elements(lname)
            && let Some(rows) = self.concat_whole_row_items(exprs)
        {
            let span = exprs[0].span;
            let pat = Expression::new(
                ExprKind::AssignmentPattern(
                    rows.into_iter().map(AssignmentPatternItem::Ordered).collect(),
                ),
                span,
            );
            if self.assign_whole_coll(lname, None, &pat) {
                return;
            }
        }
        // Expand queue/array elements in concat (e.g. q = {q, 4})
        let (lo, hi, _w) = self.array_bounds_opt(lname)
            .unwrap_or((0, -1, 32));
        let descending = self.is_descending_array(lname);
        // §15.5/§25.7: an event or virtual-interface array element is a bind
        // through `event_aliases` / a vif token, not a numeric signal value.
        // `eq = {e1, e2}` was silent because the aliases were never set, and
        // `vq = {i1, null, i2}` wrote no vif tokens (#1875).
        if self.is_event_collection(lname) || self.is_vif_collection(lname) {
            self.assign_unpacked_concat_handles(lname, &items, lo, hi, descending);
            return;
        }
        let expand_rows = check_rows && elem_is_scalar && self.concat_has_non_array_elements(lname);
        let all_vals = self.unpacked_concat_operand_values(items, expand_rows, first_row);
        // §7.10.5: drop elements above a bounding queue's bound before
        // writing, so out-of-bound cells never land in signals (#1875).
        let write_n = usize::try_from(self.bounded_write_len(lname, all_vals.len()))
            .unwrap_or(all_vals.len());
        for (i, v) in all_vals.into_iter().take(write_n).enumerate() {
            let idx = if descending { hi - i as i64 } else { lo + i as i64 };
            // Dynamic arrays/queues grow to fit; only fixed
            // arrays are bounded by their declared range.
            if !is_dyn && (idx < lo || idx > hi) {
                break;
            }
            // §10.10: each item is an element-typed value.
            let v = if is_dyn {
                self.fit_queue_push_elem(lname, v)
            } else {
                v
            };
            self.set_signal_value_by_name(&format!("{}[{}]", lname, idx), v);
        }
        if is_dyn {
            self.set_queue_size(lname, write_n as u64);
        }
    }

    pub(super) fn concat_has_assoc_rows(&self, lname: &str) -> bool {
        self.coll_shape_at(lname)
            .is_some_and(|(shape, d)| matches!(shape.dims.get(d + 1), Some(Dim::Assoc(_))))
    }

    /// §10.10: evaluate and copy every associative operand before touching
    /// the destination. A selected row or a ref formal can alias it.
    pub(super) fn assign_assoc_rows_concat(
        &mut self,
        lname: &str,
        items: &[&Expression],
        is_dyn: bool,
    ) {
        enum Operand {
            Assoc(String),
            Scalar(Value),
        }
        let mut operands = Vec::with_capacity(items.len());
        for expr in items {
            let expr = Self::unparen(expr);
            if let Some(source) = self.assoc_value_operand(expr) {
                let snapshot = format!("@concat_assoc#{}", self.next_dyn_id);
                self.next_dyn_id += 1;
                self.copy_assoc_entries(&snapshot, &source);
                operands.push(Operand::Assoc(snapshot));
            } else {
                operands.push(Operand::Scalar(self.eval_expr(expr)));
            }
        }
        let (lo, hi, _) = self.array_bounds_opt(lname).unwrap_or((0, -1, 32));
        let descending = self.is_descending_array(lname)
            || self
                .unpacked_decl_dims_opt(lname)
                .and_then(|dims| dims.first())
                .is_some_and(|&(left, right)| left > right);
        let write_n = self.bounded_write_len(lname, operands.len());
        for (i, operand) in operands.into_iter().enumerate() {
            let idx = if descending {
                hi - i as i64
            } else {
                lo + i as i64
            };
            let in_bounds = i < write_n && (is_dyn || (lo..=hi).contains(&idx));
            match operand {
                Operand::Assoc(snapshot) => {
                    if in_bounds {
                        self.store_assoc_elem(&format!("{lname}[{idx}]"), &snapshot);
                    }
                    self.cleanup_dyn_storage(&snapshot);
                }
                Operand::Scalar(value) => {
                    if in_bounds {
                        self.set_signal_value_by_name(&format!("{lname}[{idx}]"), value);
                    }
                }
            }
        }
        if is_dyn {
            self.set_queue_size(lname, write_n as u64);
        }
    }

    pub(super) fn is_event_collection(&self, name: &str) -> bool {
        let root = name.split('[').next().unwrap_or(name);
        self.module.events.contains(root)
    }
    pub(super) fn is_vif_collection(&self, name: &str) -> bool {
        let root = name.split('[').next().unwrap_or(name);
        self.vif_collection(root)
    }

    /// §15.5/§25.10: assign the elements of a QUEUE or DYNAMIC (or fixed)
    /// array of EVENT or VIRTUAL-INTERFACE handles from an unpacked-array
    /// concatenation (`eq = {e1, e2}`, `vq = {i1, null, i2}`): each element
    /// is a bind, not a numeric value. Events re-alias `event_aliases[
    /// <elem>]` to the operand's canonical key so `@(elem)` / `->` cross-
    /// wake; virtual-interface elements store the instance's handle token
    /// (0 = null).
    pub(super) fn assign_unpacked_concat_handles(
        &mut self,
        lname: &str,
        items: &[&Expression],
        lo: i64,
        hi: i64,
        descending: bool,
    ) {
        let is_event = self.is_event_collection(lname);
        let is_vif = self.is_vif_collection(lname);
        let is_dyn = self.has_dynamic_array(lname) || self.class_queue_prop(lname);
        for (i, e) in items.iter().enumerate() {
            let idx = if descending { hi - i as i64 } else { lo + i as i64 };
            if !is_dyn && (idx < lo || idx > hi) {
                break;
            }
            let cell = format!("{}[{}]", lname, idx);
            if is_event {
                let lkey = cell.clone();
                if let Some(target) = self.event_handle_capture_key(e) {
                    note_event_trigger();
                    if *target == lkey {
                        self.event_aliases.remove(&lkey);
                    } else {
                        self.event_aliases.insert(lkey, target);
                    }
                } else {
                    // `null` / a handle value: mirror `try_event_handle_assign`.
                    let v = self.eval_expr(e);
                    let canon = Self::decode_event_handle_value(&v).or_else(|| {
                        let sv = v.to_sv_string();
                        (sv == Self::EVENT_NULL_KEY)
                            .then(|| Self::EVENT_NULL_KEY.to_string())
                    });
                    if let Some(canon) = canon {
                        note_event_trigger();
                        if canon.as_str() == lkey {
                            self.event_aliases.remove(&lkey);
                        } else {
                            self.event_aliases.insert(lkey, canon);
                        }
                    }
                }
                continue;
            }
            if is_vif {
                let bound = self.vif_operand(e).flatten().or_else(|| {
                    if matches!(e.kind, ExprKind::Null) {
                        None
                    } else {
                        self.resolve_vif_rhs_name_strict(e)
                    }
                });
                let token = bound.as_deref().map_or(0, Self::iface_handle_token);
                if token != 0 {
                    self.vif_tokens_stored = true;
                }
                self.set_signal_value_by_name(&cell, Value::from_u64(token, 32));
                continue;
            }
        }
        if is_dyn {
            self.set_queue_size(lname, items.len() as u64);
        }
    }

    /// The extra conditions for `n = r` (both bare names) to reduce to a
    /// plain evaluate + assign: no `new`, no vif binding to carry, no
    /// struct copy or spread, and no collection / array / associative copy
    /// (the full path's whole-aggregate forms all need the target to be one).
    pub(super) fn simple_ident_copy_ok(
        &mut self,
        lh: &HierarchicalIdentifier,
        n: &str,
        r: &str,
    ) -> bool {
        if r == "new"
            || self.vif_name_possible(r)
            || self.struct_capable_names().contains(r)
            || self.has_dynamic_array(n)
            || self.instance_assoc_member(n).is_some()
        {
            return false;
        }
        let ln = self.resolve_hier_name(lh);
        if self.has_array_entry(ln.as_ref())
            || self.has_array_2d_or_nd(ln.as_ref())
            || self.is_associative_array(&ln)
        {
            return false;
        }
        if !self.struct_root_possible(n) {
            return true;
        }
        let dst = match self.dyn_name_lookup(n) {
            Some(uq) => uq.to_string(),
            None => n.to_string(),
        };
        let struct_decl = self.module.var_decl_types.get(&dst).is_some_and(|dt| {
            matches!(self.resolve_dt_ref(dt), DataType::Struct(su) if Self::spreads_member_wise(su))
        });
        // §8.10 / §13.3: a bare name that is an INTEGRAL property of the
        // running object (`this.s`) is a scalar, not the module/package-scope
        // variable that a same-named STRUCT type may declare (`var_decl_types`
        // is keyed by the bare name and shared by every scope). UVM's
        // field-automation macros assign `s = __rdone__` for an `int s` while
        // some unrelated global `s` is a struct: without this, the whole-struct
        // copy path diverts the write and `s` silently stays 0.
        // Checked only once a struct target was found, the one answer it
        // can change.
        (!struct_decl && self.struct_copy_target_ref(&dst).1.is_none())
            || self.this_integral_prop(n)
    }

    /// Does `flat_member_name(e)` evaluate nothing but plain reads? Its only
    /// evaluations are the indices of an `Index` chain (a selected
    /// identifier yields no name); a literal or a name the plain read path
    /// answers is one.
    pub(super) fn flat_name_pure(&self, e: &Expression) -> bool {
        match &e.kind {
            ExprKind::MemberAccess(bx_member_access1) => {let expr = &bx_member_access1.expr;
                matches!(expr.kind, ExprKind::This) || self.flat_name_pure(expr)
            }
            ExprKind::Index { expr, index } => {
                self.flat_name_pure(expr)
                    && match &index.kind {
                        ExprKind::Number(_) => true,
                        ExprKind::Ident(ih) => self.plain_ident_read(ih).is_some(),
                        _ => false,
                    }
            }
            _ => true,
        }
    }

    /// The handle held by `name`, with its declared class, when `name` is a
    /// class-handle variable of the innermost frame. Value and type both come
    /// from that one frame: its slot in `local_type_stack`, which is kept in
    /// lockstep with `local_stack`, not an outer frame's same-named local.
    /// Inside a class method the frame must be one of the method's own (see
    /// `local_class_type_of`).
    pub(super) fn frame_class_handle(&self, name: &str) -> Option<(usize, &str)> {
        let depth = self.local_stack.len().checked_sub(1)?;
        if self.method_local_base.last().is_some_and(|&b| depth < b) {
            return None;
        }
        let v = self.local_stack[depth].get(name)?;
        let cls = self.local_type_stack.get(depth)?.0.get(name)?;
        Some((v.to_u64()? as usize, cls.as_str()))
    }

    /// Whether `name` is a scalar INTEGRAL property of the running method's
    /// object (`this`), regardless of any same-named variable or struct type
    /// in module/package scope. Returns false when `name` is currently a
    /// frame local (the innermost frame shadows the property) or when no
    /// `this` is bound. Used to keep the whole-struct copy branch from
    /// diverting `s = v` when a global `s` is an unrelated struct.
    pub(super) fn this_integral_prop(&self, name: &str) -> bool {
        // A frame local shadows the property (§13.3): a scalar local under its
        // name, an unpacked-struct local under its `<name>.` marker (its
        // leaves live under `<name>.<member>`; the bare name is never a key).
        if self
            .local_stack
            .last()
            .is_some_and(|f| f.contains_key(name) || f.contains_key(&format!("{}.", name)))
        {
            return false;
        }
        let Some(Some(h)) = self.this_stack.last().copied() else {
            return false;
        };
        let Some(Some(inst)) = self.heap.get(h) else {
            return false;
        };
        let owners = self.prop_owners(&inst.class_name);
        let Some((_, cd)) = owners.get(name) else {
            return false;
        };
        let Some(prop) = cd.properties.get(name) else {
            return false;
        };
        // Collections and structs: not an integral scalar target.
        if cd.array_properties.contains_key(name)
            || cd.assoc_properties.contains_key(name)
            || cd.queue_properties.contains_key(name)
            || cd.array_nd_properties.contains_key(name)
        {
            return false;
        }
        // A class-handle / enum / covergroup-typed property is routed via
        // `class_prop_type_named`; leave it to the other guards.
        if self.class_prop_type_named(&inst.class_name, name).is_some() {
            return false;
        }
        // A struct-typed property (declared via typedef) is a real struct
        // copy target, not an integral scalar.
        if let Some(tn) = prop.type_name.as_ref() {
            if self.module.typedef_types.get(tn.as_str()).is_some_and(|dt| {
                matches!(
                    Self::resolve_type_ref(dt, &self.module.typedef_types),
                    crate::ast::types::DataType::Struct(_)
                )
            }) {
                return false;
            }
        }
        true
    }

    /// Whether `name`, not a variable of the innermost frame, is a
    /// class-handle property of the running method's object — the next scope
    /// out (§8.11) after the frame, ahead of any same-named variable outside
    /// the class.
    pub(super) fn this_class_handle_prop(&self, name: &str) -> bool {
        if self
            .local_stack
            .last()
            .is_some_and(|f| f.contains_key(name))
        {
            return false;
        }
        let Some(Some(h)) = self.this_stack.last().copied() else {
            return false;
        };
        let Some(Some(inst)) = self.heap.get(h) else {
            return false;
        };
        // §8.25: a property typed by a TYPE PARAMETER (`REQ req;` of a
        // `uvm_sequence #(item)` base) is a class handle when the parameter
        // is bound to a class. Only the parameter's name came back, so the
        // property was taken for a same-named struct variable elsewhere —
        // a monitor task's `output pkt_s req` formal while it waits — and
        // `req = item::type_id::create()` spread the handle over struct
        // members, leaving `req` unchanged.
        match self.class_prop_type_named(&inst.class_name, name) {
            Some(t) if self.module.classes.contains_key(&t) => true,
            Some(t) => self.bound_prop_class(inst, name, &t).is_some(),
            None => false,
        }
    }

    /// §8.11 / §13.3: a member path through a class-handle variable of the
    /// innermost frame (`item.item`, `item.item.len`), read by following the
    /// handles. The flat name of the same spelling may belong to an unrelated
    /// struct variable elsewhere — a module-scope `item` with a member `item`
    /// — which the local name shadows (#258). `None` for anything else, or
    /// when a segment is not a plain property, so the general paths decide.
    #[inline(never)]
    pub(super) fn frame_handle_path_read(&self, expr: &Expression) -> Option<Value> {
        let root = match &expr.kind {
            ExprKind::Ident(h) if h.path.len() >= 2 => h.path[0].name.name.as_str(),
            ExprKind::MemberAccess(_bx_member_access2) => {
                let mut e = expr;
                while let ExprKind::MemberAccess(bx_member_access3) = &e.kind {let inner = &bx_member_access3.expr;
                    e = inner;
                }
                match &e.kind {
                    ExprKind::Ident(h) => h.path.first()?.name.name.as_str(),
                    _ => return None,
                }
            }
            _ => return None,
        };
        let (mut h, cls) = self.frame_class_handle(root)?;
        // §13.5.2: a `ref` formal is read THROUGH to the actual; the frame's
        // copy goes stale once the caller reassigns the handle while this
        // call waits. A formal aliased to module-visible storage reads the
        // handle from that storage now; one bound by identity is left to the
        // general path.
        if self.ref_redirect_possible() {
            if let Some(storage) = self.ref_alias_stack.last().and_then(|m| m.get(root)) {
                h = self.ref_alias_peek(storage)?.to_u64()? as usize;
            } else if self
                .ref_identity_stack
                .last()
                .is_some_and(|v| v.iter().any(|n| n == root))
            {
                return None;
            }
        }
        let mut path: [&str; 8] = [""; 8];
        let mut path_len = 0;
        fn collect_names<'a>(e: &'a Expression, out: &mut [&'a str; 8], len: &mut usize) -> Option<()> {
            match &e.kind {
                ExprKind::Ident(h)
                    if h.root.is_none() && h.path.iter().all(|s| s.selects.is_empty()) =>
                {
                    for s in &h.path {
                        if *len >= 8 { return None; }
                        out[*len] = s.name.name.as_str();
                        *len += 1;
                    }
                    Some(())
                }
                ExprKind::MemberAccess(bx_member_access4) => {let (expr, member) = (&bx_member_access4.expr, &bx_member_access4.member);
                    collect_names(expr, out, len)?;
                    if *len >= 8 { return None; }
                    out[*len] = member.name.as_str();
                    *len += 1;
                    Some(())
                }
                _ => None,
            }
        }
        collect_names(expr, &mut path, &mut path_len)?;
        let segs = &path[1..path_len];
        let mut cur_cls: &str = cls;
        for (i, seg) in segs.iter().enumerate() {
            // §8.10 / §8.14: the member is the one the handle's DECLARED
            // class sees. A static, or a property the object's class
            // re-declares, is stored elsewhere — the general paths decide.
            let decl = self.prop_owners(cur_cls);
            let (owner, cd) = decl.get(*seg)?;
            if cd.static_properties.contains(*seg) {
                return None;
            }
            if cd
                .property_types
                .get(*seg)
                .is_some_and(|dt| self.object_prop_is_event(h, &cd.name, seg, dt))
            {
                return None;
            }
            let inst = self.heap.get(h)?.as_ref()?;
            if self.prop_owners(&inst.class_name).get(*seg)?.0 != *owner {
                return None;
            }
            let v = inst.read_prop(*seg)?;
            if i + 1 == segs.len() {
                return Some(v.clone());
            }
            let next_cls = self
                .class_prop_type_named(owner, seg)
                .filter(|t| self.module.classes.contains_key(t))?;
            cur_cls = self.module.classes.get_key_value(&next_cls)?.0.as_str();
            h = v.to_u64()? as usize;
        }
        None
    }

    /// §7.2.1, §13.4.1: `o.s.arr[1] = f()`, an element of an array that is a
    /// member of an object's struct, takes the members of the call's result.
    /// So does `o.arr[1]` of a struct with dynamic members.
    fn try_assign_call_to_member_elem(&mut self, lhs: &Expression, call: &Expression) -> bool {
        const BUILT: &str = "__xz_elem_call__";
        if !self.chain_may_name_struct_prop(lhs) {
            return false;
        }
        let target = |sim: &mut Self| {
            sim.class_member_struct_elem(lhs).or_else(|| {
                sim.class_struct_part_storage(lhs)
                    .filter(|(_, su)| sim.struct_has_collection_member(su))
            })
        };
        let Some((_, su)) = target(self) else {
            return false;
        };
        self.pending_ret_struct = None;
        let value = self.eval_expr(call);
        self.reset_staged_struct(BUILT, &su);
        self.spread_into_unpacked_struct(BUILT, &su, &value);
        if self.pending_ret_struct.is_some() {
            self.copy_ret_struct_colls(BUILT, &su);
        }
        // The call may have changed the array or an index.
        let Some((path, _)) = target(self) else {
            return true;
        };
        if let Some(open) = path.rfind('[')
            && self.is_queue_store(&path[..open])
        {
            let index = path[open + 1..path.len() - 1].parse::<i64>().unwrap_or(-1);
            let index = Value::from_val_xz_words(&[index as u64], &[0], 64, true);
            if self.prepare_sequence_write(&path[..open], &index).is_none() {
                return true;
            }
        }
        self.copy_unpacked_struct(&path, BUILT, &su);
        true
    }

    /// §7.2.2, §7.8.6, §7.10.1, §10.9.2: a collection element
    /// takes its declared unpacked struct type and is stored member by member.
    fn try_assign_collection_struct_value(&mut self, lhs: &Expression, rhs: &Expression) -> bool {
        if !matches!(lhs.kind, ExprKind::Index { .. })
            || !Self::cond_expr_is_effect_free(lhs, false)
        {
            return false;
        }
        let rhs = self.unpacked_pattern(Self::unparen(rhs));
        if matches!(rhs.kind, ExprKind::Call(_)) {
            return self.try_assign_call_to_member_elem(lhs, rhs);
        }
        // A pattern is read once, when its members are stored.
        if !matches!(rhs.kind, ExprKind::AssignmentPattern(_))
            && !Self::cond_expr_is_effect_free(rhs, false)
        {
            return false;
        }
        if !matches!(
            rhs.kind,
            ExprKind::AssignmentPattern(_) | ExprKind::Ident(_) | ExprKind::MemberAccess(_)
                | ExprKind::Index { .. }
        ) {
            return false;
        }
        // §10.9.2: an element of a fixed array inside an object's struct
        // (`o.s.arr[0] = '{...}`), built apart since the pattern may read it.
        if matches!(rhs.kind, ExprKind::AssignmentPattern(_))
            && self.chain_may_name_struct_prop(lhs)
            && let Some((path, su)) = self.class_member_struct_elem(lhs)
            && self.elem_kept_in_object(&path)
            && let Some(built) = self.stage_struct_pattern_arg("__xz_elem_pattern__", &su, rhs)
        {
            self.copy_unpacked_struct(&path, &built, &su);
            return true;
        }
        // §7.10.1: prepare the queue element once, before spreading
        // the struct into field stores. This also covers local and ref queues.
        let target = if let ExprKind::Index { expr, index } = &lhs.kind
            && let ExprKind::Ident(h) = &expr.kind
            && let name = self.resolve_hier_name(h)
            && let key = self.dyn_name_lookup(&name).unwrap_or(&name)
            && (self.is_queue_store(key)
                || (self.has_dynamic_array(key) && self.is_static_collection_store(key)))
            && self.queue_elem_struct_cow(key).is_some()
        {
            let key = key.to_owned();
            let Some(label) = self.eval_index_of_queue(&key, index).to_index() else {
                self.warn_invalid_queue_write(&key, None, self.get_queue_size(&key));
                return true;
            };
            format!("{key}[{label}]")
        } else if (!self.no_class_objects() || self.has_any_assoc_arrays())
            && let Some(target) = self.class_struct_element_path(lhs)
        {
            target
        } else {
            return false;
        };
        let Some((base, _)) = target.split_once('[') else {
            return false;
        };
        let assoc_row = if self.is_associative_array(base) {
            None
        } else if let ExprKind::Index { expr: parent, .. } = &lhs.kind {
            self.class_struct_element_path(parent)
                .filter(|row| matches!(self.declared_dim(row), Some(Dim::Assoc(_))))
        } else {
            None
        };
        let queue_index = if self.is_queue_store(base) {
            let Some(index) = target[base.len()..].strip_prefix('[')
                .and_then(|s| s.strip_suffix(']')).and_then(|s| s.parse::<i64>().ok())
            else {
                return false;
            };
            Some(index)
        } else if self.is_associative_array(base) || assoc_row.is_some() {
            None
        } else if self.has_dynamic_array(base)
            && (base.contains('#') || self.is_static_collection_store(base))
        {
            // §7.5: a class's dynamic array; a write outside it is ignored.
            let index = target[base.len()..].strip_prefix('[')
                .and_then(|s| s.strip_suffix(']')).and_then(|s| s.parse::<u64>().ok());
            if index.is_none_or(|i| i >= self.get_queue_size(base)) {
                return false;
            }
            None
        } else {
            return false;
        };
        let su = if let Some((dt, dims, nidx)) = self.struct_member_path_decl(&target) {
            if dims.len() != nidx {
                return false;
            }
            self.unpacked_struct_of(&dt)
        } else {
            let fully_indexed = self.coll_shape_at(&target).map_or_else(
                || Self::select_count(&target[base.len()..]) == Some(1),
                |(shape, depth)| shape.dims.len() == depth,
            );
            if !fully_indexed {
                return false;
            }
            self.queue_elem_struct(base)
        };
        let Some(su) = su else {
            return false;
        };
        let prepare_store = |sim: &mut Self| {
            if let Some(index) = queue_index {
                let index = Value::from_val_xz_words(&[index as u64], &[0], 64, true);
                sim.prepare_sequence_write(base, &index).is_some()
            } else {
                assoc_row.as_deref().is_none_or(|row| sim.ensure_row(row))
            }
        };
        if let ExprKind::AssignmentPattern(items) = &rhs.kind {
            if !prepare_store(self) {
                return true;
            }
            self.assign_pattern_into_struct(&target, &su, items);
            return true;
        }
        let src = self
            .class_prop_receiver(rhs)
            .filter(|(h, prop)| self.class_prop_struct(*h, prop).is_some())
            .map(|(h, prop)| Self::handle_member_key(h, &prop))
            .or_else(|| self.flat_member_name(rhs));
        if let Some(src) = src
            && self.struct_storage_exists(&src, &su)
        {
            if !prepare_store(self) {
                return true;
            }
            self.copy_unpacked_struct(&target, &src, &su);
            return true;
        }
        false
    }

    /// Borrowed view of [`Self::struct_copy_target`] for predicate callers
    /// that only need to inspect whether `dst` spreads member by member
    /// without cloning the struct type (§7.2, §11.4.11, #1765).
    pub(super) fn struct_copy_target_ref<'a>(
        &'a self,
        dst: &str,
    ) -> (Option<String>, Option<&'a crate::ast::types::StructUnionType>) {
        // A whole dynamic/fixed/associative ARRAY of structs is not itself a
        // struct target: `b = a` copies elements (the collection copy), and
        // spreading it member-wise would drop every element's leaves.
        if self.has_dynamic_array(dst)
            || self.has_array_entry(dst)
            || self.has_assoc_entry(dst)
        {
            return (None, None);
        }
        let spread_of = |name: &str| {
            self.p_elem_type_ref(name)
                .map(|dt| match self.resolve_dt_ref(dt) {
                    DataType::Struct(su) if Self::spreads_member_wise(su) => Some(su),
                    _ => None,
                })
        };
        let (scoped, su) = match spread_of(dst) {
            Some(su) => (None, su),
            None => match self.hint_scoped(dst) {
                Some(scoped) => match spread_of(&scoped) {
                    Some(su) => (Some(scoped), su),
                    None => (None, None),
                },
                None => (None, None),
            },
        };
        // §13.3 / §8.11: a class-handle variable of the running subroutine,
        // or a class-handle property of its object, is not a struct, whatever
        // a same-named variable elsewhere is declared as — `var_decl_types`
        // is keyed by the bare name and shared by every process (#258).
        // Checked only once a struct was found, the one answer it can change.
        if su.is_some()
            && (self.frame_class_handle(dst).is_some() || self.this_class_handle_prop(dst))
        {
            return (None, None);
        }
        (scoped, su)
    }

    /// The member-wise struct type of whole-value copy target `dst`, with the
    /// name it was found under: `dst` itself or, when `dst` has no declared
    /// type, `dst` under the resolution hint.
    pub(super) fn struct_copy_target(
        &self,
        dst: String,
    ) -> (String, Option<crate::ast::types::StructUnionType>) {
        let (scoped, su) = self.struct_copy_target_ref(&dst);
        let owned = su.map(|s| {
            self.record_struct_clone(s);
            s.clone()
        });
        (scoped.unwrap_or(dst), owned)
    }

    /// `name = <literal | unary | binary | name>` on a select-free
    /// single-segment target. Every special form the full path tests for
    /// keys on an aggregate, call, pattern or `new` RHS, on a selected or
    /// dotted target, or on a target that is an event, a virtual-interface
    /// variable, a vif property or a possibly-struct property; none can
    /// match here (a bare-name RHS adds the conditions in
    /// `simple_ident_copy_ok`), so the statement is the full path's final
    /// width-sized evaluate + assign.
    pub(super) fn simple_blocking_assign(
        &mut self,
        lvalue: &Expression,
        rvalue: &Expression,
    ) -> bool {
        // A call RHS: the full path's call forms are `new`, a queue pop and
        // an array locator, each named by the callee's last segment.
        let rhs_call = match &rvalue.kind {
            ExprKind::Call(bx_call1) => {let func = &bx_call1.func;
                let callee = match &func.kind {
                    ExprKind::Ident(fh) => fh.path.last().map(|s| s.name.name.as_str()),
                    ExprKind::MemberAccess(bx_member_access5) => { let member = &bx_member_access5.member; Some(member.name.as_str()) },
                    _ => None,
                };
                match callee {
                    Some(m)
                        if m != "new"
                            && m != "pop_front"
                            && m != "pop_back"
                            && !Self::is_locator_method(m) => {}
                    _ => return false,
                }
                true
            }
            _ => false,
        };
        let rhs_ident = match &rvalue.kind {
            ExprKind::Number(_) | ExprKind::Binary { .. } | ExprKind::Unary { .. } => None,
            ExprKind::Call(_bx_call2) => { None },
            ExprKind::Ident(rh)
                if rh.path.len() == 1 && rh.root.is_none() && rh.path[0].selects.is_empty() =>
            {
                Some(rh.path[0].name.name.as_str())
            }
            _ => return false,
        };
        let ExprKind::Ident(h) = &lvalue.kind else {
            return false;
        };
        if h.path.len() != 1 || h.root.is_some() || !h.path[0].selects.is_empty() {
            return false;
        }
        let n = h.path[0].name.name.as_str();
        // §8.10 / §13.3: a struct elsewhere (another class's struct property,
        // a module struct) named like an integral property of `this` does
        // not make the bare name a struct target (see `simple_ident_copy_ok`).
        if self.module.events.contains(n)
            || self.class_member_names().vif_props.contains(n)
            || (self.struct_capable_names().contains(n) && !self.this_integral_prop(n))
            || self
                .module
                .var_decl_types
                .get(n)
                .is_some_and(|dt| self.is_virtual_iface_type(dt))
        {
            return false;
        }
        if let Some(r) = rhs_ident {
            if !self.simple_ident_copy_ok(h, n, r) {
                return false;
            }
        }
        // A call's value is spread over a member-wise struct target.
        if rhs_call && self.struct_root_possible(n) {
            let dst = match self.dyn_name_lookup(n) {
                Some(uq) => uq.to_string(),
                None => n.to_string(),
            };
            // §8.10: an integral property of `this` is a scalar target even
            // when a same-named struct exists elsewhere (see
            // `simple_ident_copy_ok`).
            if self.struct_copy_target_ref(&dst).1.is_some() && !self.this_integral_prop(n) {
                return false;
            }
        }
        let w = {
            let iw = self.infer_lhs_width(lvalue);
            if iw == 0 { 32 } else { iw }
        };
        let w = if Self::rhs_takes_context(rvalue) {
            self.assign_rhs_ctx(lvalue, w)
        } else {
            w
        };
        let val = self.eval_expr_ctx(rvalue, w);
        let val = self.fit_rhs_for_string_target(lvalue, rvalue, val);
        if rhs_call && self.assign_pending_ret_collection(lvalue) {
            return true;
        }
        self.assign_value(lvalue, &val);
        self.settle_after_proc_write();
        true
    }

    /// A member chain of select-free names ending in `this` or a one-segment
    /// identifier (`a.b.c`, `this.a`): evaluating or naming it evaluates no
    /// index and calls nothing.
    pub(super) fn member_chain_is_plain(e: &Expression) -> bool {
        match &e.kind {
            ExprKind::MemberAccess(bx_member_access6) => { let expr = &bx_member_access6.expr; Self::member_chain_is_plain(expr) },
            ExprKind::This => true,
            ExprKind::Ident(h) => h.root.is_none() && h.path.iter().all(|s| s.selects.is_empty()),
            _ => false,
        }
    }

    /// Does a member chain below its last member name a method anywhere (a
    /// parenless call when evaluated)?
    pub(super) fn chain_names_method(&self, e: &Expression) -> bool {
        match &e.kind {
            ExprKind::MemberAccess(bx_member_access7) => {let (expr, member) = (&bx_member_access7.expr, &bx_member_access7.member);
                self.class_member_names()
                    .methods
                    .contains(member.name.as_str())
                    || self.chain_names_method(expr)
            }
            _ => false,
        }
    }

    /// `h.p = rhs` / `this.p = rhs`, `h` a select-free one-segment name and
    /// `p` a property no class can hold as a vif, a struct or a collection.
    /// The full path's special forms key on a pattern, `new`, pop, locator,
    /// stream, tagged, concatenation, conditional or struct-property RHS, on
    /// a vif, struct or collection target (the class name sets), or on a
    /// declared struct type for `h` or `h.p` (probed); none can match here,
    /// so the statement is the full path's width-sized evaluate + assign.
    pub(super) fn member_target_assign(
        &mut self,
        lvalue: &Expression,
        rvalue: &Expression,
    ) -> bool {
        let ExprKind::MemberAccess(bx_member_access8) = &lvalue.kind else {
            return false;
        };let (base, member) = (&bx_member_access8.expr, &bx_member_access8.member);
        let recv: Option<&str> = match &base.kind {
            ExprKind::This => None,
            ExprKind::Ident(h)
                if h.path.len() == 1 && h.root.is_none() && h.path[0].selects.is_empty() =>
            {
                let n = h.path[0].name.name.as_str();
                if matches!(n, "super" | "this") {
                    return false;
                }
                Some(n)
            }
            _ => return false,
        };
        // The full path's call forms are `new`, a queue pop and an array
        // locator, each named by the callee's last segment; a member or
        // dotted RHS naming a locator is a locator call too.
        let rhs_call = match &rvalue.kind {
            ExprKind::Number(_)
            | ExprKind::Null
            | ExprKind::This
            | ExprKind::Unary { .. }
            | ExprKind::Binary { .. } => false,
            ExprKind::Ident(rh) => {
                if rh.root.is_some()
                    || rh.path.len() > 2
                    || rh.path.iter().any(|s| !s.selects.is_empty())
                    || rh.path.last().is_some_and(|s| {
                        s.name.name == "new" || Self::is_locator_method(&s.name.name)
                    })
                {
                    return false;
                }
                false
            }
            ExprKind::MemberAccess(bx_member_access9) => {let (rb, rm) = (&bx_member_access9.expr, &bx_member_access9.member);
                // A deeper chain's receiver is evaluated by the collection
                // probes too; it must be a plain read (no parenless call).
                if Self::is_locator_method(&rm.name)
                    || !Self::member_chain_is_plain(rvalue)
                    || self.chain_names_method(rb)
                {
                    return false;
                }
                false
            }
            ExprKind::Call(bx_call3) => {let func = &bx_call3.func;
                let callee = match &func.kind {
                    ExprKind::Ident(fh) => fh.path.last().map(|s| s.name.name.as_str()),
                    ExprKind::MemberAccess(bx_member_access10) => { let member = &bx_member_access10.member; Some(member.name.as_str()) },
                    _ => None,
                };
                match callee {
                    Some(m)
                        if m != "new"
                            && m != "pop_front"
                            && m != "pop_back"
                            && !Self::is_locator_method(m) => {}
                    _ => return false,
                }
                // The pop probe names a member callee's receiver; an index in
                // it would be evaluated there as well.
                if let ExprKind::MemberAccess(bx_member_access11) = &func.kind {let fr = &bx_member_access11.expr;
                    if !Self::member_chain_is_plain(fr) {
                        return false;
                    }
                }
                true
            }
            _ => return false,
        };
        let p = member.name.as_str();
        if self.class_member_names().vif_props.contains(p)
            || self.struct_prop_name_possible(p)
            || self.coll_member_possible(p)
            || Self::receiver_prop_name(rvalue).is_some_and(|q| self.struct_prop_name_possible(q))
        {
            return false;
        }
        if let Some(n) = recv {
            if self.struct_prop_name_possible(n)
                || self.dyn_name_lookup(n).is_some()
                || self.module.classes.contains_key(n)
                || self.module.packages.contains(n)
            {
                return false;
            }
            // The whole-struct copy targets: `h.p` declared, or `h` a struct
            // with a member `p` (the flat-path type), or either under the
            // scope hint.
            let mut dst = String::with_capacity(n.len() + p.len() + 1);
            dst.push_str(n);
            dst.push('.');
            dst.push_str(p);
            if self.module.var_decl_types.contains_key(dst.as_str())
                || self
                    .module
                    .var_decl_types
                    .get(n)
                    .is_some_and(|dt| matches!(self.resolve_dt_ref(dt), DataType::Struct(_)))
            {
                return false;
            }
            if self.name_resolve_hint.borrow().is_some()
                && self.struct_copy_target_ref(&dst).1.is_some()
            {
                return false;
            }
        }
        let w = {
            let iw = self.infer_lhs_width(lvalue);
            if iw == 0 { 32 } else { iw }
        };
        let val = self.eval_expr_ctx(rvalue, w);
        let val = self.fit_rhs_for_string_target(lvalue, rvalue, val);
        if rhs_call {
            // The full path takes a returned collection here; a member
            // target is never its destination.
            self.pending_ret_collection = None;
        }
        self.assign_value(lvalue, &val);
        self.settle_after_proc_write();
        true
    }

    /// Whether `flat` names a whole multi-dimensional unpacked array or a
    /// row of one (`m`, `m[1]` of `m[2][3]`), rather than one element.
    pub(super) fn names_nd_subarray(&self, flat: &str) -> bool {
        let mut base = flat;
        let mut selects = 0;
        loop {
            if self.has_array_2d(base) {
                return selects < 2;
            }
            if let Some((dims, _)) = self.array_nd_opt(base) {
                return selects < dims.len();
            }
            match base.strip_suffix(']').and_then(|b| b.rfind('[')) {
                Some(open) => {
                    base = &base[..open];
                    selects += 1;
                }
                None => return false,
            }
        }
    }

    /// §7.2: the unpacked struct an element of the multi-dimensional array
    /// `flat` names, or a row of, has as its type (`m`, `m[1]`).
    pub(super) fn nd_elem_struct(&self, flat: &str) -> Option<crate::ast::types::StructUnionType> {
        let mut base = flat;
        loop {
            if self.has_array_2d_or_nd(base) {
                let dt = self.module.var_decl_types.get(base)?;
                return self.unpacked_struct_of(dt);
            }
            let open = base.strip_suffix(']').and_then(|b| b.rfind('['))?;
            base = &base[..open];
        }
    }

    /// Whether `e` is a multi-dimensional unpacked-struct array, or a select
    /// of one, named by a plain identifier.
    fn nd_struct_array_root(&mut self, e: &Expression) -> bool {
        let mut root = e;
        while let ExprKind::Index { expr, .. } = &root.kind {
            root = expr;
        }
        match &root.kind {
            ExprKind::Ident(h) if h.path.iter().all(|s| s.selects.is_empty()) => {
                let name = self.resolve_hier_name(h).into_owned();
                self.nd_elem_struct(&name).is_some()
            }
            _ => false,
        }
    }

    pub(super) fn exec_stmt_blocking_assign(
        &mut self,
        stmt: &Statement,
        lvalue: &Expression,
        rvalue: &Expression,
    ) {
        // §13.4.1: `x = f()[0].b[1]` selects from an array that the call
        // returns, which no held value of the call carries.
        if matches!(rvalue.kind, ExprKind::MemberAccess(_) | ExprKind::Index { .. })
            && let Some(call) = Self::recv_chain_call(rvalue)
            && self.recv_call_memo_hit(call).is_none()
            && let Some(held) = self.held_call_select(rvalue)
        {
            self.exec_stmt_blocking_assign(stmt, lvalue, &held);
            return;
        }
        if (Self::recv_chain_call(rvalue).is_some() || Self::recv_chain_call(lvalue).is_some())
            && let Some(base) = self.pin_stmt_recv_calls(&[rvalue, lvalue])
        {
            // Rebuilt aggregate paths must retain the held receiver too;
            // cloning a call would give it a new memo key (§11.4.11).
            if self.is_unpacked_aggregate_operand(lvalue) || self.is_unpacked_aggregate_operand(rvalue) {
                // A member of an unpacked-struct call result (`f().v`,
                // `q.pop_front().v`) is read from the held call by layout;
                // a frozen copy would hold it as an untyped value.
                if xezim_core::vhdl::enabled() && self.unpacked_call_member(rvalue) {
                    let lvalue = self.freeze_conditional_path(lvalue, true);
                    self.exec_stmt_blocking_assign_body(stmt, &lvalue, rvalue);
                } else {
                    let rvalue = self.freeze_conditional_path(rvalue, true);
                    let lvalue = self.freeze_conditional_path(lvalue, true);
                    self.exec_stmt_blocking_assign_body(stmt, &lvalue, &rvalue);
                }
            } else {
                self.exec_stmt_blocking_assign_body(stmt, lvalue, rvalue);
            }
            self.recv_call_memo.truncate(base);
            return;
        }
        if let ExprKind::SystemCall(bx_system_call) = &rvalue.kind
            && bx_system_call.name == "$__xz_named_cast"
            && self.unpacked_bitstream_cast_assign(stmt, lvalue, &bx_system_call.args)
        {let (_name, _args) = (&bx_system_call.name, &bx_system_call.args);
            return;
        }
        self.exec_stmt_blocking_assign_body(stmt, lvalue, rvalue)
    }

    /// A bare queue/dynamic-array streaming target (`q` in `{>>{q, tail}}
    /// = src`): names a dynamic array or queue via a select-free ident that
    /// is NOT an associative array or a col-of-col shape (which the
    /// `dyn_stream_operand` path handles).
    pub(super) fn is_plain_stream_queue(&mut self, e: &Expression) -> bool {
        let Some((name, _)) = self.stream_queue_info(e) else {
            return false;
        };
        !self.is_associative_array(&name) && !self.root_coll_shape(&name).is_some()
    }

    pub(super) fn stream_array_store_name(&mut self, e: &Expression) -> Option<String> {
        let e = match &e.kind {
            ExprKind::Paren(i) => i.as_ref(),
            _ => e,
        };
        if let Some(name) = self.array_operand_name(e) {
            return Some(name);
        }
        let ExprKind::Ident(h) = &e.kind else {
            return None;
        };
        if !h.path.last().is_some_and(|s| s.selects.is_empty()) {
            return None;
        }
        let name = self.resolve_hier_name(h);
        (self.has_array_entry(&*name)
            || self.has_dynamic_array(&*name)
            || self.has_array_2d_or_nd(&*name))
        .then(|| name.into_owned())
    }

    /// `(declared store name, element width)` for a bare queue/dynamic-array
    /// stream target, or `None`.
    fn stream_queue_info(&mut self, e: &Expression) -> Option<(String, u32)> {
        let name = self.stream_array_store_name(e)?;
        if !self.has_dynamic_array(&name) && !self.has_array_entry(&name) {
            return None;
        }
        let ew = self
            .array_bounds_opt(&name)
            .map(|t| t.2)
            .unwrap_or(8)
            .max(1);
        Some((name, ew))
    }

    /// Whether a stream LHS target is a resizable (flexible) collection:
    /// an associative / col-of-col / bare queue / dynamic array — i.e.
    /// anything the fixed-only width accounting must not count as a
    /// reserved-width target. A FIXED 1-D unpacked array is NOT flexible
    /// (its element count/width must be matched exactly).
    pub(super) fn stream_target_resizable(&mut self, e: &Expression) -> bool {
        if self.dyn_stream_operand(e).is_some() {
            return true;
        }
        if !self.is_plain_stream_queue(e) {
            return false;
        }
        // A bare queue/dynamic-array target is flexible, but a FIXED 1-D
        // array is not (mirrors the `r2` predicate in the fixed-total width
        // check below).
        !self
            .stream_array_store_name(e)
            .is_some_and(|n| self.is_fixed_1d_array(&n))
    }

    /// §11.4.14.3: the total fixed width of the targets AFTER index `i` in
    /// a streaming concat, used by a resizable target to decide how many
    /// bits it may absorb (the resizable rows after it are left empty, so
    /// only the fixed ones reserve width).
    fn stream_after_fixed_width(&mut self, exprs: &[Expression], i: usize) -> usize {
        let mut width = 0usize;
        for x in &exprs[i + 1..] {
            if !self.stream_target_resizable(x) {
                width += self.infer_lhs_width(x) as usize;
            }
        }
        width
    }

    /// Total streamed width (in bits) of a single stream LHS target.
    /// A bare FIXED 1-D unpacked array contributes its element count times
    /// the element width (matching `stream_elem_order` distribution); every
    /// other target falls back to `infer_lhs_width`. Used by the
    /// §11.4.14.3 fixed-total width check so a fixed-array target is sized
    /// exactly, not `infer_lhs_width`'s raw signal-table estimate.
    pub(super) fn stream_target_width_bits(&mut self, e: &Expression) -> u32 {
        if let Some(n) = self.stream_array_store_name(e) {
            if self.is_fixed_1d_array(&n)
                && let Some((lo, hi, ew)) = self.array_bounds_opt(&n)
            {
                let width = match self.stream_elem_order(&n) {
                    Some((names, ew)) => names.len() as u64 * ew as u64,
                    None => {
                        let span = hi.saturating_sub(lo).saturating_add(1);
                        span as u64 * ew as u64
                    }
                };
                return width.min(u32::MAX as u64) as u32;
            }
        }
        self.infer_lhs_width(e)
    }

    /// `lhs = T'(operand)` with `T` an unpacked array / queue type: assign
    /// the operand's bit stream (`unpacked_bitstream_cast_rhs`). Returns
    /// false (nothing done) for any other cast.
    #[cold]
    #[inline(never)]
    pub(super) fn unpacked_bitstream_cast_assign(
        &mut self,
        stmt: &Statement,
        lvalue: &Expression,
        args: &[Expression],
    ) -> bool {
        let Some(stream) = self.unpacked_bitstream_cast_rhs(args) else {
            return false;
        };
        self.exec_stmt_blocking_assign_body(stmt, lvalue, &stream);
        true
    }

    /// §6.24.3: a bit-stream cast to an UNPACKED array / queue type
    /// (`barr_t'(32'h01020304)`, `q8_t'(24'habcdef)`, `q8_t'(ba)`) unpacks
    /// the operand's bit stream into the target's elements, leftmost element
    /// first — exactly `{>>{operand}}` assigned to the target (§11.4.14), whose
    /// unpacking also sizes a dynamic array or queue from the stream length.
    /// The cast was a pass-through of the packed operand, which an unpacked
    /// target stored as all-zero (or x) elements. A call operand keeps the
    /// collection-return path of the cast itself.
    pub(super) fn unpacked_bitstream_cast_rhs(&self, args: &[Expression]) -> Option<Expression> {
        let inner = args.get(1)?;
        let nm = self.named_cast_key(args.first()?)?;
        if !self.type_is_unpacked_collection_name(&nm) {
            // The members of an unpacked struct take the bits the same way.
            // A pattern is assigned, not cast, to its own type.
            let mut operand = inner;
            while let ExprKind::Paren(i) = &operand.kind {
                operand = i;
            }
            if !self.design_has_unpacked_structs()
                || matches!(
                    operand.kind,
                    ExprKind::AssignmentPattern(_) | ExprKind::TypedPattern { .. }
                )
            {
                return None;
            }
            self.unpacked_struct_of(self.module.typedef_types.get(&nm)?)?;
        } else if matches!(inner.kind, ExprKind::Call(_)) {
            return None;
        }
        Some(Expression::new(
            ExprKind::StreamOp(Box::new(StreamOpData {
                left_to_right: false,
                slice_size: None,
                exprs: vec![inner.clone()],
            })),
            inner.span,
        ))
    }

    /// §7.6 / §8.3.2: copy a class/package array constant in declared order.
    fn try_class_const_array_copy(&mut self, lhs: &Expression, rhs: &Expression) -> bool {
        if !matches!(lhs.kind, ExprKind::Ident(_)) {
            return false;
        }
        let Some(leaf) = Self::receiver_prop_name(rhs) else {
            return false;
        };
        if !self.class_member_names().constant_arrays.contains(leaf)
            && !matches!(rhs.kind, ExprKind::MemberAccess(_))
        {
            return false;
        }
        let Some(name) = self.array_operand_name(lhs) else {
            return false;
        };
        if self.has_dynamic_array(&name) {
            return false;
        }
        let Some((lo, hi, _)) = self.array_bounds_opt(&name) else {
            return false;
        };
        let Some(c) = self.resolve_class_scope_array_const(rhs) else {
            return false;
        };
        let count = (hi - lo + 1).min(c.hi - c.lo + 1).max(0) as usize;
        let (left, right) = self
            .unpacked_decl_dims_opt(&name)
            .and_then(|d| d.first())
            .copied()
            .unwrap_or_else(|| {
                if self.is_descending_array(&name) {
                    (hi, lo)
                } else {
                    (lo, hi)
                }
            });
        for i in 0..count {
            let src = if c.left > c.right {
                c.left - i as i64
            } else {
                c.left + i as i64
            };
            let dst = if left > right {
                left - i as i64
            } else {
                left + i as i64
            };
            let value = self
                .class_scope_array_const_elem(&c, src)
                .unwrap_or(Value::zero(32));
            let key = format!("{name}[{dst}]");
            let value = self.fit_block_local_array_elem(&name, &key, value);
            self.set_signal_value_by_name(&key, value);
        }
        true
    }

    /// §10.4.1: whether an item of the pattern `rvalue` reads the variable
    /// that `lvalue` writes (its root name, as any segment of a name in the
    /// item). Keys and replication counts are constant expressions and are
    /// not looked at; a function reading the target is not seen either.
    fn pattern_reads_target(lvalue: &Expression, rvalue: &Expression) -> bool {
        use crate::ast::expr::AssignmentPatternItem as Item;
        let mut root = lvalue;
        loop {
            match &root.kind {
                ExprKind::Index { expr, .. } => root = expr,
                ExprKind::RangeSelect(__z) => root = &__z.expr,
                ExprKind::MemberAccess(__z) => root = &__z.expr,
                ExprKind::Paren(expr) => root = expr,
                _ => break,
            }
        }
        // `this.arr = '{this.arr[1], ...}`: any `this` in an item may read it.
        let var = match &root.kind {
            ExprKind::Ident(h) => match h.path.first() {
                Some(s) => s.name.name.as_str(),
                None => return false,
            },
            ExprKind::This => "this",
            _ => return false,
        };
        fn reads(e: &Expression, var: &str) -> bool {
            match &e.kind {
                ExprKind::AssignmentPattern(items) => items.iter().any(|item| match item {
                    Item::Ordered(x)
                    | Item::Named(_, x)
                    | Item::Typed(_, x)
                    | Item::Default(x)
                    | Item::Keyed(_, x) => reads(x, var),
                }),
                ExprKind::Replication(bx_replication1) => { let exprs = &bx_replication1.exprs; exprs.iter().any(|x| reads(x, var)) },
                ExprKind::Paren(x) => reads(x, var),
                _ => {
                    let mut hit = false;
                    super::elaborate::for_each_sub_expr(e, &mut |x| {
                        hit |= match &x.kind {
                            ExprKind::Ident(h) => h.path.iter().any(|s| s.name.name == var),
                            ExprKind::This => var == "this",
                            // `arr = '{this.arr[1], ...}`
                            ExprKind::MemberAccess(bx_member_access12) => {let (expr, member) = (&bx_member_access12.expr, &bx_member_access12.member);
                                matches!(expr.kind, ExprKind::This) && member.name == var
                            }
                            _ => false,
                        };
                    });
                    hit
                }
            }
        }
        reads(rvalue, var)
    }

    /// §11.4.12.1, §10.9.1: whether the pattern `rvalue` replicates an item
    /// with a side effect (`'{2{f()}}`). The replicated items are evaluated
    /// exactly once; the store matches each copy to an element and would
    /// evaluate it once per element.
    fn pattern_replicates_effect(rvalue: &Expression) -> bool {
        let ExprKind::AssignmentPattern(items) = &rvalue.kind else {
            return false;
        };
        items.iter().any(|item| {
            let x = Self::unparen(item.expr());
            match &x.kind {
                ExprKind::Replication(bx_replication2) => {let exprs = &bx_replication2.exprs;
                    exprs.iter().any(Self::pattern_item_has_effect)
                }
                ExprKind::AssignmentPattern(_) => Self::pattern_replicates_effect(x),
                _ => false,
            }
        })
    }

    /// Whether evaluating the pattern item `e` has a side effect. An item
    /// already captured (`$__xz_intra_kept(k)`) only reads its slot.
    fn pattern_item_has_effect(e: &Expression) -> bool {
        use crate::ast::expr::AssignmentPatternItem as Item;
        match &Self::unparen(e).kind {
            ExprKind::SystemCall(bx_system_call1)
                if bx_system_call1.name == INTRA_KEPT_MARKER || bx_system_call1.name == INTRA_SAVED_MARKER =>
            {let _name = &bx_system_call1.name;
                false
            }
            ExprKind::AssignmentPattern(items) => items.iter().any(|item| match item {
                Item::Ordered(x)
                | Item::Named(_, x)
                | Item::Typed(_, x)
                | Item::Default(x)
                | Item::Keyed(_, x) => Self::pattern_item_has_effect(x),
            }),
            ExprKind::Replication(bx_replication3) => { let exprs = &bx_replication3.exprs; exprs.iter().any(Self::pattern_item_has_effect) },
            _ => !Self::cond_expr_is_effect_free(e, false),
        }
    }

    pub(super) fn exec_stmt_blocking_assign_body(
        &mut self,
        stmt: &Statement,
        lvalue: &Expression,
        rvalue: &Expression,
    ) {
        // §8.25.1: `pkg::Class::static_coll` as a target — the whole
        // collection, an element, or a field below it — is assigned
        // through the same base shape the parameterized spelling
        // strips to, so both name one store.
        if let Some(canon) = self.pkg_class_static_canon(lvalue, true) {
            self.exec_stmt_blocking_assign_body(stmt, &canon, rvalue);
            return;
        }
        // §23.6, §25.9: a virtual-interface variable named hierarchically
        // (`top.vif = a;`) is assigned as its bare name is.
        let hier_lvalue = match &lvalue.kind {
            ExprKind::Ident(h) => h.path.len() >= 2,
            ExprKind::Index { .. } => true,
            _ => false,
        };
        if hier_lvalue && self.any_vif_possible() {
            if let Some(lv) = self.hier_vif_lvalue(lvalue) {
                self.exec_stmt_blocking_assign_body(stmt, &lv, rvalue);
                return;
            }
        }
        // §11.4.1: an lvalue index with a side effect (`x[i++] = v`)
        // is evaluated exactly ONCE. The assign_value machinery
        // re-evaluates the index in several candidate branches, so
        // fold side-effecting indices before any aggregate probe. A
        // compound assign (`x[i++] += 2`) was desugared by the parser
        // into `x[i++] = x[i++] + 2` with a CLONED lvalue (same span)
        // on the RHS — point that clone at the same folded index so
        // the increment still happens once.
        if Self::lvalue_has_incdec_index(lvalue) {
            if let Some(new_lhs) = self.rewrite_lvalue_index_side_effects(lvalue) {
                let new_rhs: Expression = match &rvalue.kind {
                    ExprKind::Binary { op, left, right }
                        if left.span == lvalue.span
                            && std::mem::discriminant(&left.kind)
                                == std::mem::discriminant(&lvalue.kind) =>
                    {
                        Expression::new(
                            ExprKind::Binary {
                                op: *op,
                                left: Box::new(new_lhs.clone()),
                                right: right.clone(),
                            },
                            rvalue.span,
                        )
                    }
                    _ => (*rvalue).clone(),
                };
                // The frozen target can still be an unpacked aggregate.
                // Keep its member-wise assignment paths instead of forcing
                // the value-only scalar store.
                self.exec_stmt_blocking_assign_body(stmt, &new_lhs, &new_rhs);
                return;
            }
        }
        // §7.6, §11.3.2: parentheses preserve an unpacked row operand.
        // Capture side-effecting selects before the copy and scalar probes.
        let rvalue = Self::unparen(rvalue);
        // §10.9.2: `s = '{...}` to a module-scope unpacked struct of `real`
        // members. Every item is evaluated first, in order, and then each
        // member stored by id, so an item that reads `s` sees its old value.
        if let ExprKind::AssignmentPattern(items) = &rvalue.kind
            && let ExprKind::Ident(h) = &lvalue.kind
            && let Some(targets) = self.struct_pattern_store_ids(h, items)
        {
            let vals: Vec<Value> = targets.iter().map(|&(_, e)| self.eval_expr(e)).collect();
            let mut changed = false;
            for (&(id, _), v) in targets.iter().zip(&vals) {
                let resized = self.fit_value_to_signal(id, v);
                if self.signal_table[id] != resized {
                    self.mark_dirty_id(id);
                    write_sig!(self, id, resized);
                    self.table_modified = true;
                    changed = true;
                }
            }
            if changed && (!self.condition_waiters.is_empty() || !self.cg_member_waiters.is_empty()) {
                self.check_condition_waiters_for_write(lvalue);
            }
            self.settle_after_proc_write();
            return;
        }
        // §7.2: `s.m = expr` to a `real` member of a module-scope unpacked
        // struct, with an ordinary right-hand side: evaluate it as the
        // general path below does (`eval_assign_rhs` at the target's width,
        // then a fill into a real target) and store by id. Calls, `new`,
        // patterns and concatenations keep the general path, which treats
        // them specially.
        if let ExprKind::Ident(h) = &lvalue.kind
            && h.path.len() == 2
            && !matches!(
                rvalue.kind,
                ExprKind::Call { .. } | ExprKind::AssignmentPattern(_) | ExprKind::Concatenation(_)
            )
            && !matches!(&rvalue.kind, ExprKind::Ident(r) if r.path.len() == 1 && r.path[0].name.name == "new")
            && let Some(id) = self.struct_member_store_id(h)
            && self.signal_real[id]
        {
            let iw = self.infer_lhs_width(lvalue);
            let val = self.eval_assign_rhs(lvalue, rvalue, if iw == 0 { 32 } else { iw });
            let val = self.fill_into_real_target(lvalue, val);
            if !self.finished {
                self.store_member_by_id(id, lvalue, &val);
            }
            self.settle_after_proc_write();
            return;
        }
        let row_source = self.has_any_arrays_2d_or_nd()
            && self.is_fixed_row_select(rvalue);
        let frozen_rhs = if row_source && Self::is_effect_select_read(rvalue) {
            self.rewrite_lvalue_index_side_effects(rvalue)
        } else {
            self.freeze_member_read_selects(rvalue)
        };
        let rvalue = frozen_rhs.as_ref().unwrap_or(rvalue);
        if row_source && self.copy_multi_dim_array(lvalue, rvalue) {
            self.settle_after_proc_write();
            return;
        }
        // §7.6: a fixed class array of unpacked structs copies its fields,
        // before the collection and scalar paths can consume either operand.
        if !self.no_class_objects()
            && matches!(
                rvalue.kind,
                ExprKind::Ident(_) | ExprKind::MemberAccess(_) | ExprKind::Index { .. }
            )
            && (self.lvalue_root_is_unpacked_struct_prop(lvalue, true)
                || self.lvalue_root_is_unpacked_struct_prop(rvalue, true))
            && Self::operand_chain_effect_free(lvalue)
            && Self::operand_chain_effect_free(rvalue)
            && self.copy_multi_dim_array(lvalue, rvalue)
        {
            self.settle_after_proc_write();
            return;
        }
        if !self.no_class_objects()
            && has_pattern(rvalue)
            && Self::cond_expr_is_effect_free(lvalue, false)
            && let ExprKind::Index { expr: parent, index } = &lvalue.kind
            && let Some(row) = self.class_struct_element_path(parent)
            && let Some((shape, depth)) = self.coll_shape_at(&row)
            && depth + 1 == shape.dims.len()
            && matches!(shape.dims[depth], Dim::Assoc(_))
            && let Some((root, _)) = row.split_once('[')
            && let Some(ty) = self.class_member_coll_type(root).cloned()
            && let Some(value) = self.eval_in_packed_type(rvalue, &ty)
        {
            if self.ensure_row(&row) {
                if let Some(key) = self.eval_assoc_key(&row, index) {
                    let fitted = self.fit_assoc_elem_val(&row, value);
                    if self.assoc_set_scalar(&row, key, fitted) {
                        self.touch_queue(&row);
                    }
                } else {
                    self.warn_invalid_assoc_index(&row);
                }
            }
            self.settle_after_proc_write();
            return;
        }
        if self.assign_class_scalar_row(lvalue, rvalue)
            || self.assign_class_struct_row(lvalue, rvalue)
        {
            self.settle_after_proc_write();
            return;
        }
        // #1108: a whole array member of an instance-array element on either
        // side (`w = lane[0].payload`, `lane[1].payload = '{...}`).
        // An element select is folded where it is read or written.
        let whole =
            |e: &Expression| matches!(e.kind, ExprKind::MemberAccess(_) | ExprKind::Ident(_));
        if self.has_indexed_scopes() && (whole(lvalue) || whole(rvalue)) {
            let l = whole(lvalue)
                .then(|| self.inst_array_member_canon(lvalue))
                .flatten();
            let r = whole(rvalue)
                .then(|| self.inst_array_member_canon(rvalue))
                .flatten();
            if l.is_some() || r.is_some() {
                let lvalue = l.as_ref().unwrap_or(lvalue);
                let rvalue = r.as_ref().unwrap_or(rvalue);
                self.exec_stmt_blocking_assign_body(stmt, lvalue, rvalue);
                return;
            }
        }
        // #1311, §25.9, §7.6: a whole unpacked variable of an interface
        // reached through a virtual interface on either side
        // (`vif.arr = w`, `w = cfg.vif.arr`) is the bound instance's variable.
        if whole(lvalue) || whole(rvalue) {
            let l = whole(lvalue)
                .then(|| self.vif_aggregate_canon(lvalue))
                .flatten();
            let r = whole(rvalue)
                .then(|| self.vif_aggregate_canon(rvalue))
                .flatten();
            if l.is_some() || r.is_some() {
                let lvalue = l.as_ref().unwrap_or(lvalue);
                let rvalue = r.as_ref().unwrap_or(rvalue);
                self.exec_stmt_blocking_assign_body(stmt, lvalue, rvalue);
                return;
            }
        }
        // §11.4.14.3: structs that an array, a collection or a class object
        // holds take the stream member by member.
        if matches!(rvalue.kind, ExprKind::StreamOp(_))
            && self.assign_stream_to_structs(stmt, lvalue, rvalue)
        {
            return;
        }
        if let Some(pattern) = self.unpacked_typed_pattern(rvalue) {
            self.exec_stmt_blocking_assign_body(stmt, lvalue, pattern);
            return;
        }
        // IEEE 1800-2023 §10.9: positional LHS assignment pattern
        // destructuring `'{l1, l2, ...} = rhs`, including the typed
        // assignment pattern expression form `U'{a, b, c} = A`.
        if matches!(
            lvalue.peel_typed_pattern().kind,
            ExprKind::AssignmentPattern(_)
        ) {
            if self.exec_lhs_assignment_pattern_assign(lvalue, rvalue) {
                self.settle_after_proc_write();
            }
            return;
        }
        // §25.9, §10.9.1: a pattern of virtual interfaces is held as instances,
        // not as values.
        if !Self::lvalue_has_incdec_index(lvalue) && self.bind_vif_array_aggregate(lvalue, rvalue) {
            return;
        }
        // §10.4.1, §10.9.1, §10.9.2: the right-hand side is evaluated before
        // the target is written, but a pattern store reads each item just
        // before it writes that item's element, so a pattern reading its own
        // target (`a = '{a[1], a[0]}`) read elements it had already written.
        // Capture every item first, as an intra-assignment delay does (keys,
        // nesting and element types kept), then store the captured values.
        // A replicated item with a side effect (`'{2{f()}}`) is captured the
        // same way, so it is evaluated once (§11.4.12.1), not per element.
        if matches!(rvalue.kind, ExprKind::AssignmentPattern(_))
            && (Self::pattern_reads_target(lvalue, rvalue)
                || Self::pattern_replicates_effect(rvalue))
        {
            let (saved, release) = self.capture_intra_rhs(lvalue, rvalue, rvalue.span);
            self.exec_stmt_blocking_assign_body(stmt, lvalue, &saved);
            if let Some(release) = release
                && let StatementKind::Expr(e) = &release.kind
                && let ExprKind::SystemCall(bx_system_call2) = &e.kind
            {let (name, args) = (&bx_system_call2.name, &bx_system_call2.args);
                self.exec_system_task(name, args);
            }
            return;
        }
        // §7.6, §7.2: a whole multi-dimensional array of unpacked structs,
        // or a row of one, copies element by element and member by member.
        // Ahead of the element and struct paths below, which took a row
        // (`b[1] = a[0]`) for one element.
        if self.has_any_arrays_2d_or_nd()
            && self.nd_struct_array_root(lvalue)
            && self.copy_multi_dim_array(lvalue, rvalue)
        {
            self.settle_after_proc_write();
            return;
        }
        // §7.4.6, §7.6: a slice of an unpacked array on either side pairs
        // its elements left to right with the other side's (#867).
        if matches!(rvalue.kind, ExprKind::RangeSelect(_))
            && let Some(dst) = self.expr_assoc_name(lvalue).or_else(|| self.pending_coll_dst(lvalue))
        {
            let dst_is_dyn =
                self.has_dynamic_array(&dst) || self.class_queue_prop(&dst);
            let dst_fixed = (!dst_is_dyn)
                .then(|| self.array_bounds_opt(&dst))
                .flatten();
            if (dst_is_dyn || (dst_fixed.is_some() && self.queue_elem_struct(&dst).is_some()))
                && let Some((src, idx, width)) = self.collection_slice_indices(rvalue)
                && let src_struct = self.queue_elem_struct(&src)
                && (dst_is_dyn || src_struct.is_some())
            {
                // Resolve the source and evaluate its bounds once, before
                // choosing scalar or member-wise copying.
                let Some(su) = src_struct else {
                    let values = self.collection_values_at(&src, &idx, width);
                    self.set_queue_size(&dst, values.len() as u64);
                    for (position, value) in values.into_iter().enumerate() {
                        let value = self.fit_queue_push_elem(&dst, value);
                        self.set_signal_value_by_name(
                            &Self::name_with_index(&dst, position as i64),
                            value,
                        );
                    }
                    self.settle_after_proc_write();
                    return;
                };
                let (copy_src, staged) = if dst == src {
                    let saved = self.pending_ret_collection.take();
                    self.snapshot_ret_structs(&src, &idx, &su);
                    self.pending_ret_collection = saved;
                    (Self::RET_STRUCT_SNAP, true)
                } else {
                    (src.as_str(), false)
                };
                if dst_is_dyn {
                    for (pos, i) in idx.iter().enumerate() {
                        let si = if staged { pos as i64 } else { *i };
                        self.copy_unpacked_struct(
                            &Self::name_with_index(&dst, pos as i64),
                            &Self::name_with_index(copy_src, si),
                            &su,
                        );
                    }
                    self.set_queue_size(&dst, idx.len() as u64);
                } else if let Some((lo, hi, _)) = dst_fixed
                    && idx.len() as i64 == hi - lo + 1
                {
                    let descending = self.is_descending_array(&dst);
                    for (pos, i) in idx.iter().enumerate() {
                        let di = if descending {
                            hi - pos as i64
                        } else {
                            lo + pos as i64
                        };
                        let si = if staged { pos as i64 } else { *i };
                        self.copy_unpacked_struct(
                            &Self::name_with_index(&dst, di),
                            &Self::name_with_index(copy_src, si),
                            &su,
                        );
                    }
                }
                self.settle_after_proc_write();
                return;
            }
        }
        if self.assign_unpacked_slice(lvalue, rvalue) {
            self.settle_after_proc_write();
            return;
        }
        if let Some(selected) = self.selected_aggregate_rhs(Some(lvalue), rvalue) {
            self.exec_stmt_blocking_assign(stmt, lvalue, &selected);
            return;
        }
        // §25.9: a static virtual-interface property binds by name before
        // any value path below stores (and returns).
        self.bind_static_vif(lvalue, rvalue);
        // §11.9: a whole-union write that is NOT a `tagged` expression moves
        // the active tag along with the value — `b = a` makes `b.Valid` a read
        // of the member `a` holds — and any other such write (a function
        // result, a pattern) drops the tag a previous `tagged` assignment
        // left, or the inactive-member check refused `b.Valid` against a
        // stale `Invalid` and raised a spurious run-time error. Ahead of the
        // simple-assign fast path, which is where `b = a` stores and returns;
        // a design without tagged unions pays the one `is_empty` test.
        if (!self.active_union_tag.is_empty() || !self.tagged_union_strings.is_empty())
            && !matches!(rvalue.kind, ExprKind::Tagged(_))
        {
            if let Some((Some(lname), _, _)) = self.tagged_union_dt_of_expr(lvalue) {
                let rname = self
                    .tagged_union_dt_of_expr(rvalue)
                    .and_then(|(n, _, _)| n);
                let src_tag = rname
                    .as_deref()
                    .and_then(|rn| self.active_union_tag.get(rn).cloned());
                match src_tag {
                    Some(tag) => {
                        class_metadata!(self.active_union_tag, insert(lname.clone(), tag));
                    }
                    None => {
                        class_metadata!(self.active_union_tag, remove(&lname));
                    }
                }
                let src_str = rname
                    .as_deref()
                    .and_then(|rn| self.tagged_union_strings.get(rn).cloned());
                match src_str {
                    Some(s) => {
                        class_metadata!(self.tagged_union_strings, insert(lname, s));
                    }
                    None => {
                        class_metadata!(self.tagged_union_strings, remove(&lname));
                    }
                }
            } else if let ExprKind::Ident(lh) = &lvalue.kind {
                if lh.path.len() == 1 && lh.path[0].selects.is_empty() {
                    let lname = self.resolve_hier_name(lh);
                    let src_tag = match &rvalue.kind {
                        ExprKind::Ident(rh)
                            if rh.path.len() == 1 && rh.path[0].selects.is_empty() =>
                        {
                            let rname = self.resolve_hier_name(rh);
                            self.active_union_tag.get(&*rname).cloned()
                        }
                        _ => None,
                    };
                    match src_tag {
                        Some(tag) => {
                            class_metadata!(self.active_union_tag, insert(lname.to_string(), tag));
                        }
                        None => {
                            class_metadata!(self.active_union_tag, remove(&*lname));
                        }
                    }
                }
            }
        }
        // §15.5.5: a class-member event takes the other event's object.
        if self.any_events_possible() && self.bind_instance_event_assign(lvalue, rvalue) {
            return;
        }
        // §15.5.5: handle assignment on frame-local / formal / ref / module
        // event variables before `simple_blocking_assign`.
        if self.any_events_possible() && self.try_event_handle_assign(lvalue, rvalue) {
            return;
        }
        // §11.4.11/§7.2/§7.6: `s = c ? a : b` of unpacked structs or arrays
        // assigns the selected operand (dynamic members included; an array
        // whole, not evaluated as one value).
        if xezim_core::vhdl::enabled() && Self::is_conditional(rvalue)
            && (self.root_may_hold_struct(lvalue) || self.expr_is_unpacked_coll(lvalue))
            && let Some(sel) = self.struct_cond_operand(rvalue)
        {
            self.exec_stmt_blocking_assign_body(stmt, lvalue, sel);
            return;
        }
        // §13.4.1: assign an unpacked struct to the function result
        // by spreading it over the return variable's leaves.
        // The plain copy below stored it as one value nobody reads.
        if let ExprKind::Ident(h) = &lvalue.kind
            && let ExprKind::Ident(_) = &rvalue.kind
            && h.path.len() == 1
            && h.path[0].selects.is_empty()
            && self
                .func_call_stack
                .last()
                .is_some_and(|f| *f == h.path[0].name.name)
            && self.ret_var_struct_assign(&h.path[0].name.name, rvalue)
        {
            self.settle_after_proc_write();
            return;
        }
        if self.bind_vif_member(lvalue, rvalue) {
            self.settle_after_proc_write();
            return;
        }
        // §7.6: a fixed array member of a structure that a subroutine frame
        // or an object holds takes a whole array element by element, left to
        // right. Such a member has no store of its own to copy into.
        if matches!(
            rvalue.kind,
            ExprKind::Ident(_) | ExprKind::MemberAccess(_) | ExprKind::Index { .. }
        ) && let Some((items, release)) = self.held_struct_array_copy(lvalue, rvalue)
        {
            self.exec_stmt_blocking_assign_body(stmt, lvalue, &items);
            if let Some(release) = release {
                self.exec_statement(&release);
            }
            return;
        }
        if self.simple_blocking_assign(lvalue, rvalue) || self.member_target_assign(lvalue, rvalue)
        {
            return;
        }
        // §7.4.5/§25.10: `v2[0][1] = bus` — one element of a MULTI-dimensional
        // vif array binds by name, ahead of the collection-row store below,
        // which took the write as a value copy and bound nothing (#925).
        if self.vif_nd_elem_lvalue(lvalue)
            && !Self::lvalue_has_incdec_index(lvalue)
            && self.try_bind_virtual_iface(lvalue, rvalue)
        {
            return;
        }
        // (A side-effecting lvalue index is folded first, below, and
        // comes back through here.)
        if (matches!(rvalue.kind, ExprKind::AssignmentPattern(_))
            || self.lvalue_may_name_struct_coll(lvalue))
            && self.try_struct_aggregate_assign(stmt, lvalue, rvalue)
        {
            self.settle_after_proc_write();
            return;
        }
        // §15.5.5: `event_var = other_event / null / q[i]` re-binds
        // the HANDLE, it does not copy a value.
        if self.any_events_possible() && self.try_event_handle_assign(lvalue, rvalue) {
            return;
        }
        let sized_new = Self::sized_new_parts(rvalue);
        let row_sized_new: Option<String> = sized_new
            .is_some()
            .then(|| self.sized_new_row_lvalue(lvalue))
            .flatten();
        if self.indexed_colls_live()
            && row_sized_new.is_none()
            && (self.may_name_indexed_coll(lvalue) || self.may_name_indexed_coll(rvalue))
            && !Self::lvalue_has_incdec_index(lvalue)
            && self.try_indexed_coll_assign(lvalue, rvalue)
        {
            self.settle_after_proc_write();
            return;
        }
        // §7.9.9: a whole row of a multidimensional associative array.
        if self.has_coll_rows
            && row_sized_new.is_none()
            && (matches!(lvalue.kind, ExprKind::Index { .. })
                || matches!(rvalue.kind, ExprKind::Index { .. }))
            && !Self::lvalue_has_incdec_index(lvalue)
            && self.try_assoc_row_assign(lvalue, rvalue)
        {
            self.settle_after_proc_write();
            return;
        }
        // LRM §25.8 virtual-interface binding. When the LHS is a
        // class-property write whose property is declared
        // `virtual <iface_t>`, the assignment isn't a value copy:
        // we capture the RHS interface instance's NAME and store
        // it as a binding. Later `obj.vif.member` accesses look up
        // the binding and dispatch to `<bound>.<member>`. This
        // short-circuits the normal Value-copy assignment path.
        if self.try_bind_virtual_iface(lvalue, rvalue) {
            return;
        }
        // IEEE 1800-2017 §10.9.2/§10.10: an assignment pattern written
        // to an aggregate whose leaves are separate signals (unpacked
        // struct, unpacked array of them, associative array) must be
        // spread, not collapsed into one packed value. This is also
        // what makes a DECLARATION initializer work — elaboration
        // lowers `T v[int] = '{...}` to `v = '{...}` in an initial block.
        // §10.9.2: a whole-ARRAY pattern on a CLASS PROPERTY whose
        // elements are unpacked structs — expand per element so each
        // lands in the cells the READ path uses, by the same store rule
        // as the whole-element write above. Must precede the spread
        // below: `assign_class_fixed_array_pattern` writes the
        // instance-scoped SIGNAL names (`<h>#arr[i].<m>`) that nothing
        // reads back, which is what left every element 0.
        if let ExprKind::AssignmentPattern(items) = &rvalue.kind {
            // A fixed class-array element uses its heap leaves even when
            // a module array has the same name as the property (§8.4).
            if matches!(lvalue.kind, ExprKind::Index { .. })
                && self.lvalue_root_is_unpacked_struct_prop(lvalue, false)
                && Self::operand_chain_effect_free(lvalue)
                && self.class_unpacked_elem_is_heap_owned(lvalue)
                && let Some((_, _, su)) = self.class_unpacked_array_prop_of(lvalue)
            {
                self.assign_class_unpacked_elem(lvalue, rvalue, &su);
                self.settle_after_proc_write();
                return;
            }
            if let Some((handle, prop, su)) = self
                .lvalue_root_is_unpacked_struct_prop(lvalue, true)
                .then(|| self.class_unpacked_array_prop_of(lvalue))
                .flatten()
            {
                let probe0 = Self::index_expr(lvalue, 0);
                if self.class_unpacked_elem_is_heap_owned(&probe0) {
                    let class_name = self
                        .heap
                        .get(handle)
                        .and_then(|o| o.as_ref())
                        .map(|i| i.class_name.to_string());
                    let decl = class_name.and_then(|cls| {
                        let cdef = self.module.classes.get(&cls)?;
                        let dt = cdef.property_types.get(&prop)?.clone();
                        let &(lo, hi, _) = cdef.array_properties.get(&prop)?;
                        let (lo, hi) = self.inst_fixed_bounds(cdef, handle, &prop, (lo, hi));
                        let scoped = format!("{handle}#{prop}");
                        let desc = self
                            .unpacked_decl_dims_opt(&scoped)
                            .or_else(|| cdef.array_prop_decl_dims.get(&prop).map(Vec::as_slice))
                            .and_then(|d| d.first())
                            .is_some_and(|&(l, r)| l > r);
                        let indices: Vec<i64> = if desc {
                            (lo..=hi).rev().collect()
                        } else {
                            (lo..=hi).collect()
                        };
                        Some((dt, indices))
                    });
                    if let Some((prop_dt, indices)) = decl {
                        let outer_types: Vec<(DataType, Expression)> = items
                            .iter()
                            .filter_map(|it| {
                                self.array_pattern_type_key(it)
                                    .map(|(dt, e)| (dt, e.clone()))
                            })
                            .collect();
                        let items_no_default: Vec<AssignmentPatternItem> = items
                            .iter()
                            .filter(|it| !matches!(it, AssignmentPatternItem::Default(_)))
                            .cloned()
                            .collect();
                        let explicit_elems: Vec<bool> = self
                            .pattern_elems_for_type(&items_no_default, &indices, &prop_dt)
                            .into_iter()
                            .map(|o| o.is_some())
                            .collect();
                        let elems: Vec<Option<Expression>> = self
                            .pattern_elems_for_type(items, &indices, &prop_dt)
                            .into_iter()
                            .map(|o| o.cloned())
                            .collect();
                        for (k, (idx, item)) in indices.into_iter().zip(elems).enumerate() {
                            let Some(item) = item.or_else(|| {
                                (!outer_types.is_empty()).then(|| {
                                    Expression::new(
                                        ExprKind::AssignmentPattern(Vec::new()),
                                        rvalue.span,
                                    )
                                })
                            }) else {
                                continue;
                            };
                            let elem = Self::index_expr(lvalue, idx);
                            let slot_outer: &[_] = if explicit_elems.get(k).copied().unwrap_or(false)
                            {
                                &[]
                            } else {
                                &outer_types
                            };
                            self.assign_class_unpacked_elem_with_types(
                                &elem,
                                &item,
                                &su,
                                slot_outer,
                            );
                        }
                        self.settle_after_proc_write();
                        return;
                    }
                    let ord: Vec<Expression> =
                        self.pattern_ordered(items).into_iter().cloned().collect();
                    if !ord.is_empty() {
                        for (i, item) in ord.iter().enumerate() {
                            let elem = Self::index_expr(lvalue, i as i64);
                            self.assign_class_unpacked_elem(&elem, item, &su);
                        }
                        self.settle_after_proc_write();
                        return;
                    }
                }
            }
        }
        // §5.9: a string literal written to an unpacked byte array
        // spreads one character per element.
        if self.assign_string_literal_to_byte_array(lvalue, rvalue) {
            self.settle_after_proc_write();
            return;
        }
        // §10.9.1, §10.10, §7.6: a pattern or an unpacked array
        // concatenation written to a row of a multi-dimensional unpacked
        // array, or to an element of a collection of fixed-size arrays,
        // spreads over the row's elements. Ahead of the packed-target store
        // below, which took the row for one value.
        if matches!(lvalue.kind, ExprKind::Index { .. })
            && matches!(
                self.unpacked_pattern(rvalue).kind,
                ExprKind::AssignmentPattern(_) | ExprKind::Concatenation(_)
            )
            && self.assign_unpacked_row(lvalue, rvalue)
        {
            self.settle_after_proc_write();
            return;
        }
        // §10.10, §7.6: so does an unpacked concatenation written to a row or
        // to a fixed-array structure member, from the target's left bound.
        if self.has_coll_rows
            && let ExprKind::Concatenation(parts) = &rvalue.kind
            && matches!(lvalue.kind, ExprKind::Ident(_))
            && let Some(dest) = self.pending_coll_dst(lvalue)
            && self.assign_fixed_rows_concat(&dest, parts)
        {
            self.settle_after_proc_write();
            return;
        }
        if matches!(rvalue.kind, ExprKind::Concatenation(_))
            && self.assign_unpacked_concat_elems(lvalue, rvalue)
        {
            self.settle_after_proc_write();
            return;
        }
        if self.try_assign_collection_struct_value(lvalue, rvalue) {
            self.settle_after_proc_write();
            return;
        }
        // §10.8, §10.9: a pattern written to a packed target takes the
        // target's declared type. The element-wise
        // spread below is for unpacked targets.
        if has_pattern(rvalue)
            && let Some(ty) = self.lvalue_pattern_type(lvalue)
            && let Some(v) = self.eval_in_packed_type(rvalue, &ty)
        {
            self.assign_value(lvalue, &v);
            self.settle_after_proc_write();
            return;
        }
        if self.assign_class_nested_struct_value(lvalue, rvalue) {
            self.settle_after_proc_write();
            return;
        }
        if let ExprKind::AssignmentPattern(items) = &rvalue.kind {
            let spread = self.assign_class_fixed_array_pattern(lvalue, items)
                || self.assign_class_collection_pattern(lvalue, items)
                || if matches!(&lvalue.kind, ExprKind::Ident(_)) {
                    self.pattern_aggregate_names(lvalue)
                        .into_iter()
                        .any(|n| self.assign_pattern_aggregate(&n, items))
                } else {
                    // `assoc[key] = '{...}` resolves its key precisely;
                    // everything else goes through the flattened path.
                    self.assign_coll_struct_pattern(lvalue, items)
                        || self.assign_pattern_element(lvalue, rvalue)
                        || match self.flat_member_name(lvalue) {
                            Some(flat) => self.assign_pattern_flat(&flat, items),
                            None => false,
                        }
                };
            if spread {
                self.settle_after_proc_write();
                return;
            }
        }
        // `d[i] = new[n]` on an array of dynamic arrays (§7.5.1): the
        // ELEMENT is the dynamic array. Only a bare-identifier lvalue ever
        // got its size shadow written, so `d[i].size()` reported the
        // backing buffer instead of `n`.
        // §7.5.1 dynamic-array `new[n]` / `new[n](src)`.
        //   - `new[n](src)` copies min(n, src.size()) elements from `src`
        //     and default-initialises the rest. It was ignored entirely:
        //     the size came out as 1 and the data was lost.
        //   - `d[i] = new[n]` on an array of dynamic arrays sizes the
        //     ELEMENT; only a bare-identifier lvalue ever got a size.
        // §7.5.1 dynamic-array `new[n]` and `new[n](src)`.
        //   `new[n]`      parses as Call{Ident(new), [n]}
        //   `new[n](src)` parses as Call{Call{Ident(new), [n]}, [src]}
        // The second form was never recognised: the size came out as 1
        // and the source data was lost. `new[n](src)` copies
        // min(n, src.size()) elements and default-initialises the rest.
        // A `d[i] = new[n]` lvalue sizes the ELEMENT of an array of
        // dynamic arrays.
        if let Some((n_expr, src_expr)) = sized_new {
            if let Some(row) = row_sized_new {
                if !self.ensure_row(&row) {
                    let _ = self.eval_expr(n_expr);
                    if let Some(src) = src_expr {
                        let _ = self.eval_expr(src);
                    }
                    self.settle_after_proc_write();
                    return;
                }
                if !self.has_dynamic_array(&row) {
                    class_metadata!(self.module.dynamic_arrays, insert(row.clone()));
                }
                self.fill_sized_new(&row, n_expr, src_expr);
                self.settle_after_proc_write();
                return;
            }
            let target = match &lvalue.kind {
                ExprKind::Ident(lh) => Some(self.resolve_hier_name(lh)),
                // `dq[1] = new[n]` on an array-of-dynamic-arrays
                // class property: the element collection's key.
                _ => self
                    .class_array_of_coll_key(lvalue)
                    .or_else(|| self.flat_member_name(lvalue))
                    .map(std::borrow::Cow::Owned),
            };
            // A class-property dynamic array (`c.p = new[n]`)
            // lives under the instance-scoped `<handle>#p`, which
            // is never in the module-scope `dynamic_arrays` set —
            // fall back to the collection resolver so the size and
            // element cells are written. Restricted to
            // non-associative collections (dynamic arrays /
            // queues); `new[n]` is invalid for assoc arrays.
            //
            // §8.9/§10 scope: an unqualified single-segment name in a
            // class METHOD/constructor resolves to a class member of
            // `this` BEFORE an ENCLOSING (inlined) frame's same-named
            // dynamic-array local or `ref` formal. The current frame's
            // OWN local/formal shadows the member (§8.10). Without
            // this, a constructor's `value = new[1]` with `value` both
            // a member of the new object and a live `ref` formal of
            // the caller's task resolved the LHS to the caller's
            // formal and sized the CALLER's array instead of the
            // object's member (UVM 4251: burst_read's 64-element
            // `value` collapsed to 1). Prefer the `this`-scoped member
            // store over the enclosing-frame/renamed resolution below.
            let member_store: Option<std::borrow::Cow<str>> = if let ExprKind::Ident(lh) =
                &lvalue.kind
                && lh.path.len() == 1
                && lh.path[0].selects.is_empty()
            {
                let bare = &lh.path[0].name.name;
                let current_frame_local = self.dyn_name_lookup_innermost(bare).is_some();
                if !current_frame_local {
                    self.instance_assoc_member(bare)
                        .map(std::borrow::Cow::Owned)
                } else {
                    None
                }
            } else {
                None
            };
            let name = member_store.or_else(|| {
                target
                    .filter(|n| self.has_dynamic_array(n.as_ref()))
                    .or_else(|| {
                        self.expr_assoc_name(lvalue)
                            .filter(|an| !self.is_associative_array(an))
                            .map(std::borrow::Cow::Owned)
                    })
            });
            if let Some(name) = name {
                self.fill_sized_new(&name, n_expr, src_expr);
                self.settle_after_proc_write();
                return;
            }
        }
        // §13.4.1: `f = d[i];` in the function `f` — the return variable of
        // an unpacked-struct type is a set of leaves in the frame, so a whole
        // element is spread over them.
        if let ExprKind::Ident(h) = &lvalue.kind
            && matches!(
                rvalue.kind,
                ExprKind::Index { .. } | ExprKind::MemberAccess(_)
            )
            && h.path.len() == 1
            && h.path[0].selects.is_empty()
            && self
                .func_call_stack
                .last()
                .is_some_and(|f| *f == h.path[0].name.name)
            && self.ret_var_struct_assign(&h.path[0].name.name, rvalue)
        {
            self.settle_after_proc_write();
            return;
        }
        // §7.2.1: `b = a` between unpacked-struct VARS whose type has
        // a DYNAMIC member (queue/dynamic/assoc) — the pack/scatter
        // value path cannot carry variable-size members, so `b.d[]`
        // arrived empty. Copy member-wise (the copier now clones
        // dynamic members element-by-element).
        // Only flatten when the LHS root can possibly hold an unpacked
        // struct or an element of a struct collection; `rflat` is computed
        // lazily only once the LHS is confirmed to be a struct target.
        let l_may_be_struct = match &lvalue.kind {
            ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
                let r = h.path[0].name.name.as_str();
                self.struct_root_possible(r)
                    || self.struct_prop_name_possible(r)
                    || self.coll_member_possible(r)
                    || self.dyn_name_lookup(r).is_some()
            }
            _ => {
                let _ = self.struct_root_possible("");
                !self.struct_root_names.is_empty() || !self.struct_capable_names().is_empty()
            }
        };
        let l_pure = l_may_be_struct && self.flat_name_pure(lvalue);
        // These are aggregate-shape probes, not the actual assignment.
        // Leave mutating selectors for the eventual read/write path.
        let l_probe_safe = l_may_be_struct && Self::cond_expr_is_effect_free(lvalue, false);
        let mut lflat = l_probe_safe
            .then(|| self.flat_member_name(lvalue))
            .flatten();
        let mut rflat_cache: Option<Option<String>> = None;
        let eval_rflat = |sim: &mut Self, cache: &mut Option<Option<String>>| -> Option<String> {
            if let Some(cached) = cache {
                if sim.flat_name_pure(rvalue) {
                    return cached.clone();
                }
            }
            let v = Self::cond_expr_is_effect_free(rvalue, false)
                .then(|| sim.flat_member_name(rvalue))
                .flatten();
            *cache = Some(v.clone());
            v
        };
        if let Some(dst) = &lflat {
            let su_opt = if !self.struct_root_possible(dst) {
                None
            } else {
                self.module.var_decl_types.get(dst).cloned().and_then(|dt| {
                    match self.resolve_dt(&dt) {
                        DataType::Struct(su) if Self::spreads_member_wise(&su) => Some(su),
                        _ => None,
                    }
                })
            };
            if let Some(su) = su_opt {
                let dst = dst.clone();
                if let Some(src) = eval_rflat(self, &mut rflat_cache)
                    && dst != src
                {
                    let has_dyn = su.members.iter().any(|m| {
                        m.declarators.iter().any(|d| {
                            d.dimensions.iter().any(|dim| {
                                matches!(
                                    dim,
                                    crate::ast::types::UnpackedDimension::Unsized(_)
                                        | crate::ast::types::UnpackedDimension::Queue { .. }
                                        | crate::ast::types::UnpackedDimension::Associative { .. }
                                )
                            })
                        })
                    });
                    // A COLLECTION of structs (`ab = aa`) is not one struct:
                    // its declared type is the element's. The collection
                    // copies below own it.
                    let whole_coll = |sim: &Self, n: &str| {
                        sim.has_assoc_entry(n)
                            || sim.has_dynamic_array(n)
                            || sim.has_array_entry(n)
                            || sim.names_nd_subarray(n)
                    };
                    let has_dyn = has_dyn && !whole_coll(self, &dst) && !whole_coll(self, &src);
                    if has_dyn && self.struct_storage_exists(&src, &su) {
                        self.copy_unpacked_struct(&dst, &src, &su);
                        self.settle_after_proc_write();
                        return;
                    }
                }
            }
        }
        if !l_pure && l_probe_safe {
            lflat = self.flat_member_name(lvalue);
        }
        // §7.10.2.4, §7.10.2.5: `r = q.pop_front()` on a queue of fixed-size
        // rows copies the removed row, as from a call returning an array.
        if let Some(src) = self.pop_row_operand(rvalue) {
            self.pending_ret_collection = Some(src.clone());
            if !self.assign_pending_ret_collection(lvalue) {
                // A slice or a row of a fixed array takes it element-wise.
                self.copy_ret_row_to_part(lvalue, &src);
                self.settle_after_proc_write();
            }
            return;
        }
        // `s = q.pop_front()` on a queue of unpacked structs: the popped
        // element's members must reach `s` before the queue shifts — a
        // packed return value cannot carry them.
        if let Some(dst) = &lflat {
            if let Some((obj, pop)) = self.queue_pop_call(rvalue) {
                if let Some(su) = self.queue_elem_struct(&obj) {
                    let sz = self.get_queue_size(&obj);
                    if sz > 0 {
                        let idx = if pop == "pop_front" { 0 } else { sz - 1 };
                        let src = format!("{}[{}]", obj, idx);
                        self.copy_unpacked_struct(dst, &src, &su);
                    }
                    self.eval_builtin_method(&obj, &pop, &[]);
                    self.settle_after_proc_write();
                    return;
                }
            }
        }
        // IEEE 1800-2023 §10.6: whole-struct assignment whose TARGET
        // is an unpacked-struct CLASS property (`c.first = rhs`,
        // `first = rhs.first` inside `copy`). Decompose member-wise so
        // each side is read/written by its (working) field path — the
        // RHS is never materialized as a single (broken) struct Value.
        if self
            .try_decompose_struct_class_prop_assign(lvalue, rvalue)
            .is_some()
        {
            self.settle_after_proc_write();
            return;
        }
        // §10.6 mirror case: the SOURCE is an unpacked-struct class
        // property (`p = o.orig`, incl. through a ternary — UVM's
        // factory pair copy). The whole-struct read of a class prop
        // through a frame-held handle has no flat signals to
        // assemble, so decompose member-wise from the RHS side too.
        if self
            .try_decompose_struct_class_prop_read_assign(lvalue, rvalue)
            .is_some()
        {
            self.settle_after_proc_write();
            return;
        }
        // §7.6: `d = o.s.f` of a queue or dynamic array `d`.
        if let Some(items) = self.class_struct_fixed_member(rvalue)
            && let Some(dst) = self.queue_actual_storage(lvalue)
            && self.has_dynamic_array(&dst)
        {
            self.exec_stmt_blocking_assign_body(stmt, lvalue, &items);
            return;
        }
        // §7.2.2: a nested unpacked-struct MEMBER of an element of a class
        // property's collection (`arr[0].inner = arr[2].inner`,
        // `s.inner = q[1].inner`) is a whole structure whose leaves live in
        // the object (`<handle>#arr[0].inner.<m>`); copy it member by member.
        if !self.no_class_objects()
            && matches!(
                rvalue.kind,
                ExprKind::Ident(_) | ExprKind::MemberAccess(_) | ExprKind::Index { .. }
            )
            && Self::cond_expr_is_effect_free(rvalue, false)
            && let Some(su) = [lvalue, rvalue].into_iter().find_map(|e| {
                (matches!(&e.kind, ExprKind::MemberAccess(__z)
                    if self.struct_member_name_possible(&__z.member.name))
                    && Self::is_struct_elem_ref(e)
                    && self.chain_may_name_struct_prop(e))
                .then(|| self.struct_elem_type(e))
                .flatten()
                .or_else(|| {
                    (self.chain_may_name_struct_prop(e) && Self::is_struct_elem_ref(e))
                        .then(|| self.class_member_struct_elem(e))
                        .flatten()
                        .map(|(_, su)| su)
                })
            })
        {
            self.assign_struct_memberwise(lvalue, rvalue, &su, 0);
            self.settle_after_proc_write();
            return;
        }
        // §7.2: whole-struct write into an ELEMENT of an
        // instance-scoped collection (`slices[i] = slice;` inside a
        // class method — UVM's uvm_hdl_path_concat::add_slice). The
        // generic arm below can't resolve the container (`p_elem_type`
        // only knows module-scope names), so the copy fell to a packed
        // store and every member of the element stayed blank.
        // §7.2/§18.4: ...unless the READ path owns this element's
        // leaves. A CLASS PROPERTY that is a fixed array of unpacked
        // structs is resolved on the read side by `class_unpacked_leaf`
        // into the instance property map (`arr[i].<m>`) — which is also
        // where a per-leaf write (`arr[i].m = v`) and a scalar-struct
        // property write land. Only the whole-element path below routed
        // to the instance-scoped SIGNAL name `<h>#arr[i].<m>`, so the
        // value was written and then unreachable and every such element
        // read back 0. Ask the read resolver where the leaves live and
        // decompose into the same cells. A genuine queue/dynamic/assoc
        // element is NOT claimed by it and keeps the signal-name copy
        // below (UVM uvm_hdl_path_concat::add_slice).
        if self.lvalue_root_is_unpacked_struct_prop(lvalue, false)
            && self.queue_pop_call(rvalue).is_none()
            && self.class_unpacked_elem_is_heap_owned(lvalue)
            // A whole fixed-array property must reach the array-copy path.
            && self.fixed_array_operand(lvalue).is_none()
        {
            if let Some((_, _, su)) = self.class_unpacked_array_prop_of(lvalue) {
                self.assign_class_unpacked_elem(lvalue, rvalue, &su);
                self.settle_after_proc_write();
                return;
            }
        }
        if l_may_be_struct && self.queue_pop_call(rvalue).is_none() {
            if !l_pure && l_probe_safe {
                lflat = self.flat_member_name(lvalue);
            }
            if let Some(dst) = &lflat {
                // Only a BARE element lvalue (`slices[i] = ...`) — a
                // member path (`arr[0].meta.f = v`) must fall through
                // to the leaf/aggregate arms, else a scalar write was
                // spread over the whole element.
                if let Some(cut) = dst.rfind('[').filter(|_| dst.ends_with(']')) {
                    let cont = dst[..cut].to_string();
                    if !cont.is_empty() {
                        let cont_s = self.resolve_locator_storage(&cont);
                        if let Some(su) = self.queue_elem_struct(&cont_s) {
                            // This is the actual aggregate copy, not a shape
                            // probe. Capture an impure RHS selector once so
                            // the pure name probes can retain every member.
                            if Self::lvalue_has_incdec_index(rvalue)
                                && let Some(rhs) = self.rewrite_lvalue_index_side_effects(rvalue)
                            {
                                self.exec_stmt_blocking_assign_body(stmt, lvalue, &rhs);
                                return;
                            }
                            let dst_s = format!("{}{}", cont_s, &dst[cut..]);
                            let src = eval_rflat(self, &mut rflat_cache);
                            if let Some(src) = &src {
                                if self.struct_storage_exists(src, &su) {
                                    self.copy_unpacked_struct(&dst_s, src, &su);
                                    self.settle_after_proc_write();
                                    return;
                                }
                            }
                            if self.try_assign_oob_struct_defaults(&dst_s, rvalue, &su) {
                                self.settle_after_proc_write();
                                return;
                            }
                            if Self::is_struct_elem_ref(rvalue) {
                                self.assign_struct_memberwise(lvalue, rvalue, &su, 0);
                                self.settle_after_proc_write();
                                return;
                            }
                            // §13.4.1: a call's result carries its dynamic
                            // members through the return staging.
                            self.pending_ret_struct = None;
                            let v = self.eval_expr(rvalue);
                            if self.spread_into_unpacked_struct(&dst_s, &su, &v) {
                                if self.pending_ret_struct.is_some() {
                                    self.copy_ret_struct_colls(&dst_s, &su);
                                }
                                self.settle_after_proc_write();
                                return;
                            }
                        }
                    }
                }
            }
        }
        // IEEE 1800-2017 §7.2: assigning one unpacked struct to another
        // copies every member. Their leaves live in separate signals, so
        // evaluating the RHS to a packed value and storing it writes a
        // container nobody ever reads — `y = x` left every member of `y`
        // at X. Covers struct variables, array/queue elements and
        // struct members, in any combination.
        if !l_pure && l_probe_safe {
            lflat = self.flat_member_name(lvalue);
        }
        if let Some(dst) = lflat {
            // §7.2/§23.10: inside an INLINED child's process the lvalue
            // may still carry the child's own spelling — a reference
            // through a nested instance (`li.us2` in a non-top holder)
            // is not in `local_names`, so the inlining rewrite leaves
            // it unprefixed. Reads survive via the runtime scope hint;
            // this type lookup bypassed it, so the whole-struct copy
            // silently declined and every member stayed x — while the
            // identical code at top level worked.
            let (dst, spread_su) = self.struct_copy_target(dst);
            if let Some(su) = spread_su {
                // §7.4.2: a multi-dimensional array of structs, or a row of
                // one, is a collection too; it copies element by element
                // below.
                let dst_is_collection = self.has_dynamic_array(&dst)
                    || self.has_array_entry(&dst)
                    || self.names_nd_subarray(&dst)
                    || self.has_assoc_entry(&dst);
                // Freeze only after the destination is known to be a struct;
                // rejected speculative probes must not execute selectors. The
                // LHS was already frozen by the assignment-entry path above.
                if !dst_is_collection
                    && Self::lvalue_has_incdec_index(rvalue)
                    && let Some(rhs) = self.rewrite_lvalue_index_side_effects(rvalue)
                {
                    self.exec_stmt_blocking_assign_body(stmt, lvalue, &rhs);
                    return;
                }
                let src = eval_rflat(self, &mut rflat_cache);
                if let Some(src) = &src
                    && *src != dst
                    && self.struct_storage_exists(src, &su)
                {
                    self.copy_unpacked_struct(&dst, src, &su.clone());
                    self.settle_after_proc_write();
                    return;
                }
                if !dst_is_collection
                    && self.try_assign_oob_struct_defaults(&dst, rvalue, &su)
                {
                    self.settle_after_proc_write();
                    return;
                }
                // §7.2: an element of a CLASS-PROPERTY collection
                // (`r = q[i]` in a method, `r = c.q[i]`) has its
                // leaves under the instance, not under the flat name.
                if Self::is_struct_elem_ref(rvalue)
                    && !self.has_dynamic_array(&dst)
                    && !self.has_array_entry(&dst)
                    && !self.names_nd_subarray(&dst)
                    && !self.has_assoc_entry(&dst)
                {
                    self.assign_struct_memberwise(lvalue, rvalue, &su, 0);
                    self.settle_after_proc_write();
                    return;
                }
                // §13.4.1: the RHS is a VALUE, not a set of
                // named leaves — a call returning a struct, or
                // a CLASS PROPERTY whose members live in the
                // instance rather than the signal table.
                // Scatter it across the members rather than
                // storing a container nobody reads.
                // A COLLECTION target is not a single struct:
                // `q2 = q1` copies elements, and spreading one
                // packed value into `q2.<member>` would destroy
                // that.
                if !dst_is_collection
                    && matches!(
                        &rvalue.kind,
                        ExprKind::Call(_)
                            | ExprKind::Ident(_)
                            | ExprKind::MemberAccess(_)
                            | ExprKind::Index { .. }
                    )
                {
                    self.pending_ret_struct = None;
                    let v = self.eval_expr(rvalue);
                    if self.spread_into_unpacked_struct(&dst, &su.clone(), &v) {
                        if self.pending_ret_struct.is_some() {
                            self.copy_ret_struct_colls(&dst, &su);
                        }
                        self.settle_after_proc_write();
                        return;
                    }
                }
            }
        }
        // `collection[key] = new(...)`: a bare `new` assigned to an
        // associative-array / array ELEMENT of class type. The element's
        // class comes from the COLLECTION's element type (keyed by the
        // base name), not from a var-named lvalue — so the generic
        // `new`-resolution (which keys off `var_class_types[lhs_var]`)
        // can't see it and stores X. Handles context-keyed array element
        // allocations (`m_rsc[cntxt] = new`); without this the stored element
        // remains X/null.
        if let ExprKind::Index { expr: base, .. } = &lvalue.kind {
            let is_new = match &rvalue.kind {
                ExprKind::Call(bx_call4) => { let func = &bx_call4.func; matches!(&func.kind,
                    ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].name.name == "new") },
                ExprKind::Ident(h) => h.path.len() == 1 && h.path[0].name.name == "new",
                _ => false,
            };
            if is_new {
                // §15.3/§15.4: the element type may be a MAILBOX or
                // SEMAPHORE rather than a class. Everything below
                // resolves a class and gives up when it finds none, so
                // `mb[i] = new()` on a container array fell through
                // leaving the element unallocated — a non-null handle
                // with nothing behind it, so every put vanished.
                // Allocate here, before the class walk.
                if let Some(kind) = self.lvalue_container_kind(lvalue) {
                    let cargs: &[Expression] = match &rvalue.kind {
                        ExprKind::Call(bx_call5) => { let args = &bx_call5.args; args },
                        _ => &[],
                    };
                    let handle = self.alloc_lvalue_container(kind, cargs, lvalue);
                    self.assign_value(lvalue, &Value::from_u64(handle as u64, 32));
                    self.settle_after_proc_write();
                    return;
                }
                // Walk a chained-Index base (`foo[i][j] = new(...)` on a
                // multi-dim member) to the root Ident — the element
                // class is keyed by the base collection's name.
                let mut root = base.as_ref();
                while let ExprKind::Index { expr: inner, .. } = &root.kind {
                    root = inner.as_ref();
                }
                // §4c/: `obj.member[k] = new(...)` — the collection is
                // a MEMBER of a class handle (`mid.base[i] = new(...)`
                // in do_unpack, or the flattened nested
                // `a.mid.base[i] = new(...)`). The root unwraps to a
                // MemberAccess or a flattened >=3-seg Ident. Resolve
                // the element class from the RECEIVER's runtime class
                // property so the bare `new(...)` constructs the
                // declared element type instead of the enclosing
                // `this` class (which would run a component ctor and
                // trip the UVM ILLCRT guard deep inside the library).
                let recv_member: Option<(Expression, String)> = match &root.kind {
                    ExprKind::MemberAccess(bx_member_access13) => {let (recv, member) = (&bx_member_access13.expr, &bx_member_access13.member);
                        Some(((**recv).clone(), member.name.clone()))
                    }
                    ExprKind::Ident(ih) if ih.path.len() >= 3 => {
                        let mut p = ih.clone();
                        let member = p.path.pop().unwrap().name.name.clone();
                        p.cached_signal_id = crate::ast::cache::SignalCache::new(None);
                        Some((Expression::new(ExprKind::Ident(Box::new(*p)), lvalue.span), member))
                    }
                    _ => None,
                };
                if let Some((recv, member_name)) = recv_member {
                    let this_recv = matches!(&recv.kind, ExprKind::Ident(rh)
                        if rh.path.len() == 1 && rh.path[0].name.name == "this");
                    let handle = if this_recv {
                        self.this_stack.last().copied().flatten().unwrap_or(0)
                    } else {
                        self.eval_handle_expr(&recv).unwrap_or(0)
                    };
                    if handle != 0 {
                        let hcn = self
                            .heap
                            .get(handle)
                            .and_then(|o| o.as_ref())
                            .map(|i| i.class_name.to_string());
                        let mut mtn: Option<String> = None;
                        let mut decl_cn: Option<String> = None;
                        let mut cur = hcn;
                        while let Some(cn) = cur {
                            if let Some(cd) = self.module.classes.get(&cn) {
                                if let Some(tn) = cd
                                    .properties
                                    .get(&member_name)
                                    .and_then(|s| s.type_name.as_deref().cloned())
                                {
                                    mtn = Some(tn);
                                    decl_cn = Some(cn);
                                    break;
                                }
                                cur = cd.extends.clone();
                            } else {
                                break;
                            }
                        }
                        // §8.25: an element type that is a class type
                        // parameter takes this object's binding (#576).
                        if mtn
                            .as_deref()
                            .is_some_and(|t| !self.module.classes.contains_key(t))
                            && let Some(b) = self.prop_class_or_spec_type(handle, &member_name)
                        {
                            mtn = Some(b);
                        }
                        if let Some(t) = mtn.as_deref()
                            && self.construct_covergroup_into(t, lvalue, rvalue)
                        {
                            return;
                        }
                        if let Some(mcls) = mtn.as_deref().and_then(|t| {
                            self.resolve_typedef_spec(t)
                                .map(|(b, s)| (b.clone(), Some((b, s))))
                                .or_else(|| {
                                    self.resolve_simple_typedef_class(t)
                                        .filter(|c| self.module.classes.contains_key(c))
                                        .map(|c| (c, None))
                                })
                                .or_else(|| {
                                    self.extract_spec_from_string(t)
                                        .filter(|(b, _)| self.module.classes.contains_key(b))
                                        .map(|(b, s)| (b.clone(), Some((b, s))))
                                })
                                .or_else(|| {
                                    self.module
                                        .classes
                                        .contains_key(t)
                                        .then(|| (t.to_string(), None))
                                })
                        }) {
                            let ctor_args: &[Expression] = match &rvalue.kind {
                                ExprKind::Call(bx_call6) => { let args = &bx_call6.args; args },
                                _ => &[],
                            };
                            let (cn, spec) = mcls;
                            // §8.8, §8.25: an element of `C #(args) arr[N]`
                            // takes those args, read where they mean the
                            // same as in the declaring class: through
                            // `this`, or for a class without parameters.
                            let type_args = decl_cn
                                .as_deref()
                                .filter(|d| {
                                    spec.is_none()
                                        && (this_recv
                                            || self.this_stack.last().copied().flatten()
                                                == Some(handle)
                                            || !self.class_is_parameterized(d))
                                })
                                .and_then(|d| self.module.classes.get(d))
                                .and_then(|d| d.property_type_args.get(&member_name))
                                .filter(|ta| !ta.is_empty())
                                .cloned();
                            if let Some(cd) = self.module.classes.get(&cn).cloned() {
                                let v = if let Some(ta) = type_args {
                                    self.instantiate_class_with_type_args(
                                        &cd,
                                        ctor_args,
                                        Some(ta.as_slice()),
                                    )
                                } else if let Some((b, s)) = spec {
                                    let saved = self.current_spec.take();
                                    self.current_spec = Some((b, s));
                                    let r = self.instantiate_class(&cd, ctor_args);
                                    self.current_spec = saved;
                                    r
                                } else {
                                    self.instantiate_class(&cd, ctor_args)
                                };
                                self.assign_value(lvalue, &v);
                                return;
                            }
                        }
                    }
                }
                if let ExprKind::Ident(bh) = &root.kind {
                    let bname = bh
                        .path
                        .last()
                        .map(|s| s.name.name.clone())
                        .unwrap_or_default();
                    // §4c: `h.assoc[k] = new` — the collection is a
                    // property of the object `h` (a handle variable,
                    // module scope included). Resolve the element
                    // class from the RECEIVER's runtime class; the
                    // maps below only cover module-scope collections
                    // and the current class context.
                    let mut elem_from_type_param = false;
                    let recv_elem_cls: Option<String> =
                        if bh.path.len() == 2 && bh.path[0].selects.is_empty() {
                            let recv = self
                                .eval_ident_handle(&bh.path[0].name.name)
                                .filter(|&h| h != 0);
                            // §8.25: an element type that is a class type
                            // parameter takes the receiver's binding (#576).
                            let bound = recv.and_then(|h| {
                                self.prop_class_or_spec_type(h, &bname)
                                    .filter(|_| !self.module.classes.contains_key(&bname))
                            });
                            elem_from_type_param = bound
                                .as_deref()
                                .is_some_and(|b| self.extract_spec_from_string(b).is_some());
                            bound.or_else(|| recv
                                .and_then(|h| {
                                    self.heap
                                        .get(h)
                                        .and_then(|o| o.as_ref())
                                        .map(|i| i.class_name.to_string())
                                })
                                .and_then(|mut cn| {
                                    loop {
                                        let cd = self.module.classes.get(&cn)?;
                                        if let Some(tn) = cd
                                            .properties
                                            .get(&bname)
                                            .and_then(|sig| sig.type_name.as_deref().cloned())
                                        {
                                            break Some(tn);
                                        }
                                        match cd.extends.clone() {
                                            Some(p) => cn = p,
                                            None => break None,
                                        }
                                    }
                                }))
                        } else {
                            None
                        };
                    // §8.10: when the collection is a MEMBER of the
                    // enclosing class, its declared element type wins
                    // over any global bare-name lookup.
                    // `declared_collection_elem_class` matches
                    // `var_decl_types` by bare/leaf name across the
                    // whole design, so `pool[key] = new(key)` inside
                    // uvm_pool::get picked up an unrelated `pool`
                    // declared elsewhere and constructed THAT class —
                    // UVM's hdl-path pool handed back a uvm_pool where
                    // a uvm_queue belonged, and every backdoor path
                    // read empty.
                    let member_elem_cls: Option<String> = {
                        let mut found = None;
                        let mut cur = self.class_context_stack.last().cloned().flatten();
                        let mut seen: HashSet<String> = HashSet::default();
                        while let Some(cn) = cur {
                            if !seen.insert(cn.clone()) {
                                break;
                            }
                            match self.module.classes.get(&cn) {
                                Some(cd) => {
                                    if let Some(tn) = cd
                                        .properties
                                        .get(&bname)
                                        .and_then(|s| s.type_name.as_deref().cloned())
                                    {
                                        found = Some(tn);
                                        break;
                                    }
                                    cur = cd.extends.clone();
                                }
                                None => break,
                            }
                        }
                        found
                    };
                    // §8.10 precedence: a true frame-LOCAL shadows a
                    // class member, which in turn shadows any
                    // global-by-bare-name map. `var_class_types` and
                    // `declared_collection_elem_class` are both keyed
                    // by bare name across the whole design, so
                    // `pool[key] = new(key)` inside uvm_pool::get
                    // picked up an unrelated `pool` declared elsewhere
                    // and constructed THAT class — UVM's hdl-path pool
                    // handed back a uvm_pool where a uvm_queue
                    // belonged, and every backdoor path read empty.
                    // A method-LOCAL collection stores under a
                    // per-process RENAMED key; its declared element
                    // type shadows a same-named class member (§8.10).
                    let local_elem_cls = self.local_class_type_of(&bname).or_else(|| {
                        self.dyn_name_lookup(&bname)
                            .map(str::to_string)
                            .and_then(|rn| {
                                self.module
                                    .array_elem_class
                                    .get(&rn)
                                    .cloned()
                                    .or_else(|| self.declared_collection_elem_class(&rn))
                            })
                    });
                    let elem_cls = recv_elem_cls
                        .or_else(|| local_elem_cls)
                        .or_else(|| member_elem_cls)
                        .or_else(|| self.module.array_elem_class.get(&bname).cloned())
                        .or_else(|| self.var_class_types.get(&bname).cloned())
                        .or_else(|| self.declared_collection_elem_class(&bname))
                        .or_else(|| {
                            // A method-LOCAL collection stores under a
                            // per-process RENAMED key — consult it too.
                            self.dyn_name_lookup(&bname)
                                .map(str::to_string)
                                .and_then(|rn| {
                                    self.module
                                        .array_elem_class
                                        .get(&rn)
                                        .cloned()
                                        .or_else(|| self.declared_collection_elem_class(&rn))
                                })
                        })
                        .or_else(|| {
                            // Class-MEMBER collection (static or instance):
                            // resolve the element class from the current
                            // class's property type, walking the hierarchy.
                            // This is static `m_rsc[cntxt]=new`
                            // (a pool per context) — the local/array
                            // maps above don't cover class members.
                            let mut cur = self.class_context_stack.last().cloned().flatten();
                            while let Some(cn) = cur {
                                if let Some(cd) = self.module.classes.get(&cn) {
                                    if let Some(tn) = cd
                                        .properties
                                        .get(&bname)
                                        .and_then(|s| s.type_name.as_deref().cloned())
                                    {
                                        return Some(tn);
                                    }
                                    cur = cd.extends.clone();
                                } else {
                                    break;
                                }
                            }
                            None
                        });
                    // `obj.p[i] = new(...)` from OUTSIDE a class
                    // method: resolve `obj`'s handle (incl. `this`),
                    // read its class, and look up the property's
                    // element type. Sequential (not an or_else
                    // closure) because it needs `&mut self`.
                    let elem_cls = if elem_cls.is_some() {
                        elem_cls
                    } else if bh.path.len() >= 2 {
                        let obj_name = bh.path[0].name.name.clone();
                        let member = bh.path.last().unwrap().name.name.clone();
                        let handle = if obj_name == "this" {
                            self.this_stack.last().copied().flatten().unwrap_or(0)
                        } else {
                            self.eval_ident_handle(&obj_name).unwrap_or(0)
                        };
                        let mut found = None;
                        if handle != 0 {
                            let hcn = self
                                .heap
                                .get(handle)
                                .and_then(|x| x.as_ref())
                                .map(|i| i.class_name.to_string());
                            let mut cur = hcn;
                            while let Some(cn) = cur {
                                if let Some(cd) = self.module.classes.get(&cn) {
                                    if let Some(tn) = cd
                                        .properties
                                        .get(&member)
                                        .and_then(|s| s.type_name.as_deref().cloned())
                                    {
                                        found = Some(tn);
                                        break;
                                    }
                                    cur = cd.extends.clone();
                                } else {
                                    break;
                                }
                            }
                        }
                        found
                    } else {
                        None
                    };
                    // §6.18, §6.20.3, §23.10: an element type that is a
                    // typedef or type parameter of a module INSTANCE
                    // (`typedef P#(W) lp; lp d[2];` in instance `u`) is
                    // recorded under its bare name, which names nothing at
                    // the design level once the instance is elaborated: the
                    // type lives under the instance scope (`u.lp`). Try that
                    // name before the bare one.
                    let elem_cls = self.instance_scoped_elem_type(bh, elem_cls);
                    if let Some(t) = elem_cls.as_deref()
                        && self.construct_covergroup_into(t, lvalue, rvalue)
                    {
                        return;
                    }
                    // The element type is often a TYPEDEF alias (e.g.
                    // `typedef elem_pool pool_t;` or a parameterized alias).
                    // The maps above record the TYPEDEF name, which isn't a key in
                    // `module.classes` — so filtering by `contains_key`
                    // alone rejected it, `new` was dropped, and the
                    // stored element had no resolvable class. Method calls
                    // on it (`add`/`num`/`exists`) then silently no-op'd,
                    // breaking assoc-array-of-typedef'd-class construction.
                    // Resolve the typedef to the underlying class, and
                    // carry a `(base, sig)` spec for parameterized
                    // typedefs so the element's type-param members bind.
                    let elem_cls: Option<(String, Option<(String, String)>)> = match elem_cls {
                        Some(cn) if self.module.classes.contains_key(&cn) => Some((cn, None)),
                        // §6.20.3: the declared element type is a
                        // class TYPE PARAMETER (`PARAM pool[string]`
                        // in generic `class Base#(type PARAM)` —
                        // i.e. `uvm_pool`'s `T`). It is neither a
                        // module.classes key nor a typedef; bind it
                        // to the concrete class via the active
                        // instance/spec so `pool[key] = new` builds
                        // the right element class (e.g. `myitem` for
                        // `Base#(myitem)`, or `uvm_event#(uvm_object)`
                        // for `uvm_object_string_pool`).
                        //
                        // evaluate a single time (the bound class's
                        // keys would falsify the `contains_key(c)`
                        // guard that the typedef arms rely on).
                        Some(cn)
                            if self
                                .resolve_type_param_binding(&cn)
                                .map(|b| {
                                    let base = self
                                        .extract_spec_from_string(&b)
                                        .map(|(base, _)| base)
                                        .unwrap_or(b);
                                    self.module.classes.contains_key(&base)
                                })
                                .unwrap_or(false) =>
                        {
                            let bound = self.resolve_type_param_binding(&cn).unwrap();
                            let tup = self
                                .extract_spec_from_string(&bound)
                                .unwrap_or_else(|| (bound.clone(), String::new()));
                            let (base, sig) = tup;
                            let spec = if sig.is_empty() {
                                None
                            } else {
                                Some((base.clone(), sig))
                            };
                            elem_from_type_param = true;
                            Some((base, spec))
                        }
                        Some(cn) => self
                            .resolve_simple_typedef_class(&cn)
                            .filter(|c| self.module.classes.contains_key(c))
                            .map(|c| (c, None))
                            .or_else(|| {
                                self.resolve_typedef_spec(&cn)
                                    .filter(|(b, _)| self.module.classes.contains_key(b))
                                    .map(|(b, s)| (b.clone(), Some((b, s))))
                            })
                            .or_else(|| {
                                // §8.25: the binding is itself
                                // a SPECIALIZED name
                                // (`queue#(string)` — UVM's
                                // string pool of hdl-path
                                // queues).
                                self.extract_spec_from_string(&cn)
                                    .filter(|(b, _)| self.module.classes.contains_key(b))
                                    .map(|(b, s)| (b.clone(), Some((b, s))))
                            }),
                        None => None,
                    };
                    if let Some((cn, spec)) = elem_cls {
                        let ctor_args: &[Expression] = match &rvalue.kind {
                            ExprKind::Call(bx_call7) => { let args = &bx_call7.args; args },
                            _ => &[],
                        };
                        if let Some(h) = self.copy_for_handle_new(&cn, ctor_args) {
                            self.assign_value(lvalue, &h);
                            return;
                        }
                        if let Some(cd) = self.module.classes.get(&cn).cloned() {
                            // The collection's element may be a
                            // DIRECTLY parameterized class
                            // (`param_obj #(int) m_aa[string]`). The
                            // base-class maps above record only
                            // `param_obj`; recover the `#(int)` args
                            // from the collection's declared element
                            // type and bind them so the instance
                            // records the correct specialization
                            // (its `type_name`/`get_object_type`),
                            // mirroring the plain `lvalue = new()`
                            // path via `instantiate_class_with_type_args`.
                            // §8.25: an element type that is a type
                            // parameter takes the class and arguments of
                            // its binding (resolved above). The tables
                            // below are keyed by the collection's bare
                            // name, which another scope's variable can
                            // share: UVM's `uvm_config_db #(string)::set`
                            // declares a local `uvm_pool #(string,
                            // uvm_resource #(T)) pool`, whose arguments
                            // then built a user `pool_c`'s `pool[key] =
                            // new` element (a `queue_c #(concat_c)`) with
                            // `T` bound to `string`, and the collector
                            // freed what its queue held.
                            let mut ta: Option<Vec<Expression>> = None;
                            if elem_from_type_param {
                            } else if let Some(dt) = self.module.var_decl_types.get(&bname).or_else(|| {
                                self.module.var_decl_types.get(
                                    &self
                                        .dyn_name_lookup(&bname)
                                        .map(str::to_string)
                                        .unwrap_or_default(),
                                )
                            }) {
                                if let crate::ast::types::DataType::TypeReference {
                                    type_args,
                                    ..
                                } = dt
                                {
                                    if !type_args.is_empty() {
                                        ta = Some(type_args.clone());
                                    }
                                }
                            }
                            if ta.is_none() && !elem_from_type_param {
                                ta = self
                                    .module
                                    .class_type_args
                                    .get(&bname)
                                    .cloned()
                                    .or_else(|| self.this_property_type_args(&bname))
                                    .or_else(|| self.var_type_args.get(&bname).cloned());
                            }
                            let v = if let Some(ta_args) = ta {
                                self.instantiate_class_with_type_args(
                                    &cd,
                                    ctor_args,
                                    Some(ta_args.as_slice()),
                                )
                            } else if let Some((b, s)) = spec {
                                let saved = self.current_spec.take();
                                self.current_spec = Some((b, s));
                                let r = self.instantiate_class(&cd, ctor_args);
                                self.current_spec = saved;
                                r
                            } else {
                                self.instantiate_class(&cd, ctor_args)
                            };
                            self.assign_value(lvalue, &v);
                            return;
                        }
                    }
                }
            }
        }
        // Dynamic-array sizing: `arr = new[size]`. The postfix `[size]`
        // parses as `Call{ Ident(new), [size] }`. When the lvalue is a
        // dynamic array (not a class handle — that would be a `new obj`
        // copy), register `size` zero-initialised elements.
        if let ExprKind::Call(bx_call8) = &rvalue.kind {let (func, args) = (&bx_call8.func, &bx_call8.args);
            let is_new = matches!(&func.kind, ExprKind::Ident(h)
                if h.path.len() == 1 && h.path[0].name.name == "new");
            if is_new && args.len() == 1 {
                if let ExprKind::Ident(lh) = &lvalue.kind {
                    let mut lname = self.resolve_hier_name(lh);
                    if !(self.has_dynamic_array(&*lname)
                        || self.has_array_entry(&*lname))
                    {
                        // A class-member dynamic array reached either
                        // via the CURRENT instance (`base` → this
                        // context) or through an OBJECT HANDLE path
                        // (`a.mid.base`, a flattened 3+ segment Ident).
                        // Per-instance storage is `<handle>#member`,
                        // not a module-scope array. Resolve that
                        // scoped name so `= new[size]` sizes the right
                        // instance's collection.
                        let member = lh.path.last().map(|s| s.name.name.clone());
                        let scoped: Option<String> = self
                            .instance_assoc_member(&lname)
                            .or_else(|| {
                                // Receiver path = all-but-last segment:
                                // `a.mid.base` → receiver `a.mid`.
                                let recv: Option<Expression> = if lh.path.len() >= 2 {
                                    let p = hier_prefix(lh);
                                    Some(Expression::new(ExprKind::Ident(Box::new(p)), lvalue.span))
                                } else {
                                    None
                                };
                                let h = recv
                                    .as_ref()
                                    .and_then(|r| self.eval_handle_expr(r))
                                    .unwrap_or(0);
                                let m = member.clone().unwrap_or_default();
                                if h != 0 {
                                    self.handle_collection_name(h, &m)
                                } else {
                                    None
                                }
                            })
                            .or_else(|| self.expr_assoc_name(lvalue));
                        if let Some(s) = scoped {
                            lname = std::borrow::Cow::Owned(s);
                        }
                    }
                    if self.has_dynamic_array(&*lname)
                        || self.has_array_entry(&*lname)
                        || lname.contains('#')
                    {
                        let size = self.eval_expr(&args[0]).to_u64().unwrap_or(0);
                        let w = self.array_bounds_opt(&*lname).map(|t| t.2).unwrap_or(32);
                        // Drop any stale elements, then size + zero-fill.
                        let prefix = format!("{}[", lname);
                        let stale: Vec<String> = self.sig_keys_with_elem_prefix(&prefix);
                        for k in stale {
                            self.sig_remove(&k);
                        }
                        // A per-object-routed class property (already on the
                        // instance's `extra` map) resolves its element width
                        // via `array_bounds_opt`; don't re-insert its owned
                        // name into the global tables.
                        if !self.has_dynamic_array(&*lname) {
                            class_metadata!(
                                self.module.dynamic_arrays,
                                insert(lname.to_string())
                            );
                        }
                        if !self.has_array_entry(&*lname) {
                            class_metadata!(self.module.arrays, entry(lname.to_string()))
                                .or_insert((0, 63, w));
                        }
                        // A STRUCT-element array keeps each member in its
                        // own leaf signal (`arr[i].path`); registering a
                        // packed container instead made every later
                        // member read slice a zero container while the
                        // member write went to the leaf — `slices[t].path`
                        // read blank (UVM's uvm_hdl_path_concat).
                        let elem_su = self.queue_elem_struct(&lname);
                        for i in 0..size {
                            let elem = format!("{}[{}]", lname, i);
                            match &elem_su {
                                Some(su) => {
                                    for (k, lw, is_real) in
                                        self.unpacked_struct_leaf_keys(&elem, su)
                                    {
                                        let sv = if is_real {
                                            Value::from_f64(0.0)
                                        } else {
                                            Value::zero(lw)
                                        };
                                        self.sig_insert(k, sv);
                                    }
                                }
                                None => {
                                    self.set_signal_value_by_name(&elem, Value::zero(w));
                                }
                            }
                        }
                        self.set_queue_size(&lname, size);
                        self.settle_after_proc_write();
                        return;
                    }
                }
            }
        }
        // Tagged union assignment: `un = tagged Name (inner);` or `un = cond ? tagged ... : tagged ...;`
        if let Some((lname_opt, _, su)) = self.tagged_union_dt_of_expr(lvalue)
            && let Some((tag_name, v, str_payload)) = self.eval_tagged_rhs(&su, rvalue)
        {
            if let Some(lname) = lname_opt {
                class_metadata!(self.active_union_tag, insert(lname.clone(), tag_name));
                match str_payload {
                    Some(s) => {
                        class_metadata!(self.tagged_union_strings, insert(lname, s));
                    }
                    None => {
                        class_metadata!(self.tagged_union_strings, remove(&lname));
                    }
                }
            }
            self.assign_value(lvalue, &v);
            self.settle_after_proc_write();
            return;
        }
        if let ExprKind::Tagged(bx_tagged) = &rvalue.kind {let (tag, inner) = (&bx_tagged.tag, &bx_tagged.inner);
            if let ExprKind::Ident(lh) = &lvalue.kind {
                let lname = self.resolve_hier_name(lh);
                let (tag_name, inner_expr) = Self::extract_tag_and_inner(tag, inner);
                class_metadata!(self.active_union_tag, insert(lname.to_string(), tag_name));
                if let Some(inner_expr) = inner_expr {
                    let v = self.eval_expr(inner_expr);
                    self.set_local_or_signal(&lname, v);
                } else {
                    let w = self.lookup_signal_width(&lname).unwrap_or(1);
                    self.set_local_or_signal(&lname, Value::zero(w));
                }
                self.settle_after_proc_write();
                return;
            }
        }
        // String-typed lvalue assigned a concatenation:
        // `str = {a, b, ...}` where `str` is a declared `string`.
        // The lvalue type forces string (byte) concatenation even
        // when the operands look like packed bit vectors — otherwise
        // ' ' (0x20) would shift into '@' (0x40) and produce garbage.
        if let (ExprKind::Ident(lh), ExprKind::Concatenation(parts)) = (&lvalue.kind, &rvalue.kind)
        {
            let lname = self.resolve_hier_name(lh);
            // Take the byte-concat path when EITHER the lvalue is a
            // declared `string` OR the RHS is itself string-valued (a
            // concat containing a string literal/operand). The latter is
            // needed because a `string` local declared inside a class
            // method isn't always registered in `string_signals`, so
            // `lk = {a, "_delimiter_", b}` would otherwise fall to
            // numeric bit-concat and read as "".
            // A string QUEUE is in `string_signals` too (so its
            // elements render as strings), but `q = {...}` on it is a
            // QUEUE assignment — `q = {}` clears it — not a byte concat.
            let in_frame = matches!(self.local_stack.last(), Some(f) if f.contains_key(&*lname));
            let lhs_is_queue = self.has_dynamic_array(&*lname)
                || self.has_array_entry(&*lname)
                || self
                    .instance_assoc_member(&lname)
                    .is_some_and(|scoped| !in_frame && self.class_queue_prop(&scoped))
                // §8.9: or a static one through an object, with a store of
                // its class.
                || (lname.contains('.')
                    && !self.clashing_class_colls.is_empty()
                    && self
                        .expr_assoc_name(lvalue)
                        .is_some_and(|store| self.has_dynamic_array(&store)));
            if !lhs_is_queue && parts.iter().any(|p| self.operand_has_string_type(p)) {
                let mut out: Vec<u8> = Vec::new();
                for p in parts {
                    let pv = self.eval_expr(p);
                    let bytes = pv.sv_string_bytes_cow();
                    if self.operand_has_string_type(p) {
                        out.extend_from_slice(&bytes);
                    } else {
                        out.extend(bytes.iter().copied().filter(|&b| b != 0));
                    }
                }
                let sval = Value::from_bytes(&out);
                // Store the byte-concat result with correct scoping:
                //  - a method-LOCAL string lives in the current call frame
                //    (VarDecl frame isolation), and reads consult the frame
                //    BEFORE signals, so write the frame slot directly;
                //  - otherwise route through `assign_value`, which scopes a
                //    class MEMBER lvalue to its instance (`<handle>#m_name`)
                //    — writing the bare name lost `component::m_name =
                //    {m_parent.get_full_name(), ".", get_name()}`, leaving
                //    every non-top component's get_full_name() empty.
                // §13.5.2 (#1825): an aliased `ref` formal (bound to caller
                // storage in `ref_alias_stack`) must write through to the
                // caller via `assign_value` -> `ref_alias_write`, not take the
                // frame-slot shortcut (whose copy is not copied back on exit).
                let is_ref_aliased = lh.root.is_none()
                    && lh.path.len() == 1
                    && lh.path[0].selects.is_empty()
                    && self
                        .ref_alias_stack
                        .last()
                        .is_some_and(|m| m.contains_key(lh.path[0].name.name.as_str()));
                if !is_ref_aliased
                    && self
                        .local_stack
                        .last()
                        .is_some_and(|f| f.contains_key(&*lname))
                    && let Some(slot) = self
                        .local_stack
                        .last_mut()
                        .and_then(|f| f.make_mut().get_mut(&*lname))
                {
                    *slot = sval;
                    // §13.4.2: this direct frame write still updates the
                    // shared cell of a static local or output formal.
                    if !self.in_const_param_eval
                        && self.static_local_names.contains(&*lname)
                        && let Some(key) = self.static_local_key_for(&lname)
                    {
                        self.static_cell_sync(&lname, &key, true);
                    }
                } else {
                    self.assign_value(lvalue, &sval);
                }
                self.settle_after_proc_write();
                return;
            }
        }
        // Class associative-array member element write
        // (`m[key] = rhs` or `obj.m[key] = rhs`) — route through
        // `assign_value`, which maps the base to its instance-
        // scoped store.
        if let ExprKind::Index { expr: base, .. } = &lvalue.kind {
            if let Some(an) = self.expr_assoc_name(base) {
                // §7.6: a row of a multi-dimensional property is an array.
                if self.has_array_nd(&an) && self.copy_multi_dim_array(lvalue, rvalue) {
                    self.settle_after_proc_write();
                    return;
                }
                // §11.6.1: the element's declared width is the context of
                // the right-hand side (`aa[k] = (1 << 70) - 1`).
                let v = match self.assoc_store_ctx_width(&an) {
                    Some(w) => self.eval_expr_ctx(rvalue, w),
                    None => self.eval_expr(rvalue),
                };
                let v = self.fill_into_real_target(lvalue, v);
                let v = self.fit_rhs_for_string_target(lvalue, rvalue, v);
                self.assign_value(lvalue, &v);
                self.settle_after_proc_write();
                return;
            }
        }
        // Whole associative-array copy between class members
        // (`a.m = b.m`) — clear the destination, copy every entry.
        // §13.5.2: a bare-ident operand that names the CURRENT call's
        // own queue/dyn-array formal (bound in the top `local_dyn`
        // frame by `bind_queue_param`) must not be hijacked here by a
        // same-named property — `expr_assoc_name` resolves it to
        // `<handle>#member`, so `get_value_array(ref u64_t value[])`
        // with body `value = this.value` resolved BOTH sides to the
        // property and self-copied (the formal's ref writeback stayed
        // empty), and the mirror `this.value = value` did the same in
        // reverse (the property kept its stale content). Decline so
        // the statement reaches the `resolve_coll` ladder, which
        // prefers the current frame's formal over the property.
        let bare_is_current_formal = |e: &Expression| {
            matches!(e.kind, ExprKind::Ident(ref lh)
            if lh.path.len() == 1
                && self
                    .local_dyn
                    .last()
                    .is_some_and(|f| f.iter().any(|(k, _)| k == &lh.path[0].name.name)))
        };
        // §7.9.9: a whole associative-array copy with a class property on ONE
        // side and a plain module, local or formal associative variable on the
        // other (`h.m = src`, `dst = h.m`, `this.m = s` with `s` a formal).
        // Neither this path (which wanted a property on both sides) nor the
        // plain-variable copy (which wants a plain name on the left) took it,
        // so it fell to a scalar assignment that copied no entries. A bare
        // formal resolves through the call frame, never to a same-named
        // property (see above).
        let (lf, rf) = (
            bare_is_current_formal(lvalue),
            bare_is_current_formal(rvalue),
        );
        let formal_operand = lf || rf;
        let (l_assoc, r_assoc) = if formal_operand {
            (None, None)
        } else {
            (self.expr_assoc_name(lvalue), self.expr_assoc_name(rvalue))
        };
        // §7.9.9 / §7.10.2.5: a whole associative-array copy with a plain
        // variable on one side, or a popped associative element (see
        // `assoc_copy_with_plain_side`).
        if self.has_any_assoc_arrays()
            && (formal_operand
            || l_assoc.is_some() != r_assoc.is_some()
            // §7.9.9: plain associative assignment replaces all entries too.
            || (l_assoc.is_none() && r_assoc.is_none()
                && matches!(&lvalue.kind, ExprKind::Ident(h) if h.path.len() == 1
                    && self.has_assoc_entry(
                        self.dyn_name_lookup(&h.path[0].name.name).unwrap_or(&h.path[0].name.name)))
                && matches!(&rvalue.kind, ExprKind::Ident(_)))
            || matches!(
                &rvalue.kind,
                ExprKind::Call(__c)
                    if __c.args.is_empty()
                        && self.callee_method_name_is(&__c.func, |m| matches!(m, "pop_front" | "pop_back"))
            ))
            && self.assoc_copy_with_plain_side(lvalue, rvalue, lf, rf, &l_assoc, &r_assoc)
        {
            return;
        }
        if !formal_operand {
            if let (Some(dst), Some(src)) = (l_assoc, r_assoc) {
                // A QUEUE / DYNAMIC-ARRAY copy (`a.q = b.q`) must copy
                // elements + size, not re-key assoc entries. Distinguish
                // by whether the collection is a true assoc array.
                let dst_is_assoc = self.is_associative_array(&dst);
                if dst_is_assoc && self.is_associative_array(&src) {
                    self.copy_assoc_entries(&dst, &src);
                    self.touch_queue(&dst);
                    self.settle_after_proc_write();
                    return;
                }
                // §7.6: fixed arrays pair their elements from the left
                // bounds, whatever their index ranges.
                if !dst_is_assoc
                    && !self.has_dynamic_array(&dst)
                    && !self.has_dynamic_array(&src)
                    && self.copy_multi_dim_array(lvalue, rvalue)
                {
                    self.settle_after_proc_write();
                    return;
                }
                // §7.6, §7.2: a FIXED class-property array of unpacked
                // structs from a queue or dynamic array (`fx = da`): each
                // element member by member, from the destination's left
                // bound, into the instance cells its reads use.
                if !dst_is_assoc
                    && self.has_dynamic_array(&src)
                    && let Some((_, lo, hi)) = self.fixed_array_operand(lvalue)
                    && let Some(su) = self
                        .queue_elem_struct(&src)
                        .or_else(|| self.queue_elem_struct(&dst))
                {
                    let n = self.get_queue_size(&src).min((hi - lo + 1) as u64);
                    let descending = self.is_descending_array(&dst);
                    for i in 0..n {
                        let index = if descending { hi - i as i64 } else { lo + i as i64 };
                        self.copy_unpacked_struct(
                            &format!("{dst}[{index}]"),
                            &format!("{src}[{i}]"),
                            &su,
                        );
                    }
                    self.settle_after_proc_write();
                    return;
                }
                if !dst_is_assoc
                    && self.has_dynamic_array(&src)
                    && (self.has_dynamic_array(&dst)
                        || self.sig_contains_key(&format!("{}.size", dst)))
                {
                    // §7.4.5, §7.6: elements that are arrays are copied with
                    // their own sizes and elements.
                    if self.names_coll_of_rows(&src) {
                        self.copy_dyn_tree(&dst, &src);
                        self.settle_after_proc_write();
                        return;
                    }
                    let sz = self.get_queue_size(&src);
                    // Clear stale dst elements beyond the new size.
                    let old_sz = self.get_queue_size(&dst);
                    for i in sz..old_sz {
                        self.sig_remove(&format!("{}[{}]", dst, i));
                    }
                    // An unpacked-struct element has no `<src>[i]` signal,
                    // only its member leaves.
                    let member_wise = self.queue_elem_struct(&src).is_some();
                    let copied = src != dst && self.copy_plain_elems(&dst, &src, sz);
                    for i in if copied { sz } else { 0 }..sz {
                        self.coll_elem_copies += 1;
                        if member_wise {
                            self.queue_copy_elem(&src, i, &dst, i);
                        } else if let Some(v) =
                            self.get_signal_value_by_name(&format!("{}[{}]", src, i))
                        {
                            self.set_signal_value_by_name(&format!("{}[{}]", dst, i), v);
                        }
                    }
                    self.set_queue_size(&dst, sz);
                    if !self.in_edge_block {
                        self.settle_combinatorial();
                    }
                    return;
                }
                // Copying a fixed source into a dynamic destination must
                // translate its index bounds and resize the destination.
                if !self.has_dynamic_array(&dst) {
                    let dst_prefix = format!("{}[", dst);
                    let dst_keys: Vec<String> = self.sig_keys_with_elem_prefix(&dst_prefix);
                    for k in dst_keys {
                        self.sig_remove(&k);
                    }
                    // Re-key each `<src>[k]` entry as `<dst>[k]` — the
                    // suffix from `src.len()` already includes `[k]`.
                    let src_prefix = format!("{}[", src);
                    let entries: Vec<(String, Value)> = self.sig_keys_with_elem_prefix(&src_prefix)
                        .into_iter()
                        .filter_map(|k| {
                            let v = self.sig_get(&k)?.clone();
                            Some((format!("{}{}", dst, &k[src.len()..]), v))
                        })
                        .collect();
                    for (k, v) in entries {
                        self.sig_insert(k, v);
                    }
                    return;
                }
            }
        } // !formal_operand
        // Slice assignment for N-dimensional unpacked arrays where LHS
        // and RHS both supply fewer indices than dimensions:
        //   B[i][j] = A[p][q];   // with A, B both 3D ⇒ copy inner dim
        {
            fn unwrap_nd(e: &Expression) -> (&Expression, Vec<&Expression>) {
                let mut cur = e;
                let mut rev_idxs: Vec<&Expression> = Vec::new();
                while let ExprKind::Index {
                    expr: inner_e,
                    index: inner_i,
                } = &cur.kind
                {
                    rev_idxs.push(inner_i.as_ref());
                    cur = inner_e.as_ref();
                }
                (cur, rev_idxs)
            }
            let (lbase, lrev) = unwrap_nd(lvalue);
            let (rbase, rrev) = unwrap_nd(rvalue);
            // §23.9: a class property (`h.n`, a bare `n` in a method) is not
            // the module array of the same name; the copy below takes it.
            if let (ExprKind::Ident(lh), ExprKind::Ident(rh)) = (&lbase.kind, &rbase.kind)
                && (self.no_class_objects()
                    || !self.module.arrays_nd.is_empty()
                        && self.expr_assoc_name(lbase).is_none()
                        && self.expr_assoc_name(rbase).is_none())
            {
                let lname = self.resolve_hier_name(lh);
                let rname = self.resolve_hier_name(rh);
                let lshape = self.array_nd_opt(&*lname).map(|(s, w)| (s.to_vec(), w));
                let rshape = self.array_nd_opt(&*rname).map(|(s, w)| (s.to_vec(), w));
                if let (Some((ls, _)), Some((rs, _))) = (lshape, rshape) {
                    if ls.len() == rs.len() && lrev.len() < ls.len() && lrev.len() == rrev.len() {
                        let given = lrev.len();
                        let mut l_prefix = lname.clone();
                        let mut r_prefix = rname.clone();
                        for i in (0..given).rev() {
                            let lv = self.eval_expr(lrev[i]).to_u64().unwrap_or(0) as i64;
                            let rv = self.eval_expr(rrev[i]).to_u64().unwrap_or(0) as i64;
                            l_prefix = std::borrow::Cow::Owned(format!("{}[{}]", l_prefix, lv));
                            r_prefix = std::borrow::Cow::Owned(format!("{}[{}]", r_prefix, rv));
                        }
                        if ls[given..]
                            .iter()
                            .zip(&rs[given..])
                            .all(|(&(l, h), &(r, t))| h - l == t - r)
                        {
                            let left = self.nd_ordered_suffixes(&lname, &ls, given);
                            let right = self.nd_ordered_suffixes(&rname, &rs, given);
                            let pairs = left
                                .into_iter()
                                .zip(right)
                                .map(|(l, r)| (format!("{l_prefix}{l}"), format!("{r_prefix}{r}")));
                            // §7.2: an element of an unpacked-struct array is
                            // its member leaves.
                            let elem_su = self
                                .nd_elem_struct(&rname)
                                .or_else(|| self.nd_elem_struct(&lname));
                            for (lp, rp) in pairs {
                                if let Some(su) = &elem_su {
                                    self.copy_unpacked_struct(&lp, &rp, &su.clone());
                                    continue;
                                }
                                let v =
                                    self.get_signal_value_by_name(&rp).unwrap_or(Value::zero(1));
                                self.set_signal_value_by_name(&lp, v);
                            }
                            self.settle_after_proc_write();
                            return;
                        }
                    }
                }
            }
        }
        // Handle LHS streaming concat: {<<slice {a, b, c, ...}} = rhs;
        // Handle RHS streaming concat to a dynamic array/queue target:
        //   queue_of_packed = {<<slice {a, b, c, ...}};
        // Distribute the streamed bits element-by-element (MSB first).
        if let ExprKind::StreamOp(_bx_stream_op) = &rvalue.kind {
            // §11.4.14.3: an unpacked struct target takes the stream member by
            // member, first member from the leftmost bits.
            if let Some((sname, su)) = self.stream_struct_operand(lvalue) {
                let w: u32 =
                    self.struct_leaf_layout(&sname, &su).iter().map(|(_, _, w, _)| *w).sum();
                if w > 0 {
                    let mut sv = self.eval_expr_ctx(rvalue, w);
                    if sv.width > w {
                        sv = sv.range_select(sv.width as usize - 1, (sv.width - w) as usize);
                    }
                    self.spread_into_unpacked_struct(&sname, &su, &sv.resize(w));
                    self.settle_after_proc_write();
                    return;
                }
            }
            if let Some(lname) = self.stream_array_store_name(lvalue) {
                // §11.4.14.3: a FIXED-size target fills its elements in
                // stream order (leftmost element first: a descending `[2:0]`
                // array from index 2, a 2-D array row by row); elements the
                // stream does not reach are zero.
                if !self.has_dynamic_array(&lname)
                    && (self.has_array_entry(&lname) || self.has_array_2d_or_nd(&lname))
                    && let Some((names, elem_w)) = self.stream_elem_order(&lname)
                {
                    let sv = self.eval_expr_ctx(rvalue, 0);
                    let total = sv.width as usize;
                    let ew = elem_w as usize;
                    for (k, en) in names.iter().enumerate() {
                        let piece = if (k + 1) * ew <= total {
                            sv.range_select(total - k * ew - 1, total - (k + 1) * ew)
                        } else if k * ew < total {
                            // A partial last element: the stream's low bits,
                            // left-justified (zero padding on the right).
                            let rem = total - k * ew;
                            let mut v = Value::zero(elem_w);
                            v.copy_bits_from(ew - rem, &sv, 0, rem);
                            v
                        } else {
                            Value::zero(elem_w)
                        };
                        self.set_signal_value_by_name(en, piece.resize(elem_w));
                    }
                    self.settle_after_proc_write();
                    return;
                }
                if self.has_array_entry(&*lname) {
                    let elem_w = self
                        .lookup_signal_width(&format!("{}[0]", lname))
                        .unwrap_or_else(|| {
                            self.array_bounds_opt(&*lname).map(|t| t.2).unwrap_or(8)
                        })
                        .max(1);
                    // Evaluate stream raw (no pad) by using ctx 0.
                    let sv = self.eval_expr_ctx(rvalue, 0);
                    let total = sv.width as usize;
                    let n_elems = total.div_ceil(elem_w as usize);
                    self.set_queue_size(&lname, n_elems as u64);
                    for k in 0..n_elems {
                        let hi = total.saturating_sub(k * elem_w as usize).saturating_sub(1);
                        let lo_raw = total.saturating_sub((k + 1) * elem_w as usize);
                        let lo = lo_raw;
                        // A partial last element is left-justified: the
                        // stream's low bits occupy the high side of the
                        // element, padded with zeros on the right (matches
                        // the FIXED-array target below and IEEE
                        // 1800-2023 §11.4.14.2, e.g. `{>>{12'habc}}` into
                        // `byte d[]` yields `ab c0`).
                        let piece = if hi >= lo {
                            if k * elem_w as usize + (elem_w as usize) > total
                                && (k * elem_w as usize) < total
                            {
                                let rem = total - k * elem_w as usize;
                                let mut v = Value::zero(elem_w);
                                v.copy_bits_from(elem_w as usize - rem, &sv, 0, rem);
                                v
                            } else {
                                sv.range_select(hi, lo)
                            }
                        } else {
                            Value::zero(elem_w)
                        };
                        // Write through the canonical setter: elements
                        // of a registered queue/array live in the
                        // COMPACT signal table, and a raw
                        // `signals.insert` leaves that table's zeros
                        // shadowing the streamed bytes on read.
                        let ename = format!("{}[{}]", lname, k);
                        self.set_signal_value_by_name(&ename, piece.resize(elem_w));
                        self.widths.insert(ename, elem_w);
                    }
                    self.settle_after_proc_write();
                    return;
                }
            }
        }
        if let ExprKind::StreamOp(bx_stream_op1) = &lvalue.kind
        {let (left_to_right, slice_size, exprs) = (&bx_stream_op1.left_to_right, &bx_stream_op1.slice_size, &bx_stream_op1.exprs);
            // §11.4.14.1, §11.4.14.3: a class handle target unpacks into its
            // object's members; a null one takes nothing.
            let expanded = self.expand_class_stream_operands(exprs);
            let exprs = expanded.as_ref().unwrap_or(exprs);
            // Gather RHS bits: if it's a dynamic array/queue of a packed
            // element type, concatenate elements with index 0 at the MSB.
            let rhs_val = if let ExprKind::Ident(rhier) = &rvalue.kind {
                let rname = self.resolve_hier_name(rhier);
                if self.has_array_entry(&*rname)
                    || self.has_dynamic_array(&*rname)
                {
                    let n = self.get_queue_size(&rname) as usize;
                    let mut buf = String::with_capacity(rname.len() + 16);
                    {
                        use std::fmt::Write;
                        let _ = write!(&mut buf, "{rname}[0]");
                    }
                    let elem_w = self
                        .lookup_signal_width(&buf)
                        .unwrap_or_else(|| {
                            self.array_bounds_opt(&*rname).map(|t| t.2).unwrap_or(8)
                        });
                    let mut vals = Vec::with_capacity(n);
                    for i in 0..n {
                        use std::fmt::Write;
                        buf.clear();
                        let _ = write!(&mut buf, "{rname}[{i}]");
                        let mut ev = self
                            .get_signal_value_by_name(&buf)
                            .unwrap_or_else(|| Value::zero(elem_w));
                        if ev.width != elem_w {
                            ev.is_signed = false;
                            ev = ev.resize(elem_w);
                        }
                        vals.push(ev);
                    }
                    Value::concat_refs(vals.iter())
                } else {
                    self.eval_expr(rvalue)
                }
            } else {
                self.eval_expr(rvalue)
            };
            // Apply inverse stream op on rhs_val: the stream op is its own inverse
            // per slice, so we re-apply it to obtain the "ordered" bits.
            let ordered = if !*left_to_right {
                rhs_val
            } else {
                // §11.4.14.4: the slice-size legality check applies to BOTH
                // streaming directions (`{>> 0 {a}} = rhs` errors just like
                // `{<< 0 {a}} = rhs`), though only `<<` (left-to-right)
                // reverses the per-slice bits before distribution.
                let slice = self.stream_slice_size_bits(slice_size.as_deref());
                // An unpack `<<` distributes the same slice permutation as
                // the packing direction (`reverse_slices`), even across a
                // short final partial chunk. (A naive "round-trip" design
                // using `inverse_slices` diverges from the reference
                // simulators; the LRM stream-to-target layout is
                // non-involutive.)
                if slice > 0 {
                    rhs_val.reverse_slices(slice)
                } else {
                    rhs_val
                }
            };
            if self.unpack_struct_streams(stmt, exprs, &ordered) {
                return;
            }
            // Distribute `ordered` MSB-first to each target in source order.
            let total = ordered.width as usize;
            // §11.4.14.3: when every target is FIXED (no queue, no dynamic
            // array, no associative / col-of-col to absorb a remainder), the
            // fixed widths MUST sum to the stream length — a shorter or
            // longer stream is a fatal error (`{>>{a, b}} = 16'h0` with a
            // 24-bit target). `dyn_last`/`dyn_stream_operand`/queue targets
            // below make the sum moot, so only run the check when none of
            // those appear. A FIXED 1-D unpacked array is NOT a flexible
            // absorber: its known element count/width counts toward the
            // fixed total, so it must not satisfy the flexible predicates.
            let has_flexible = exprs.iter().enumerate().any(|(i, e)| {
                let is_last = i == exprs.len() - 1;
                // Genuinely resizable / assoc / col-of-col target: absorbs
                // the stream remainder regardless of position.
                let r1 = self.dyn_stream_operand(e).is_some();
                // A bare queue/dynamic-array target is flexible, but a FIXED
                // 1-D array is not (its width must be matched exactly).
                let store = self.stream_array_store_name(e);
                let queue_is_fixed = store
                    .as_deref()
                    .is_some_and(|n| self.is_fixed_1d_array(n));
                let r2 = self.is_plain_stream_queue(e) && !queue_is_fixed;
                let r3 = is_last
                    && store.as_deref().is_some_and(|n| {
                        self.has_dynamic_array(n)
                            || self.has_array_2d_or_nd(n)
                            || (self.has_array_entry(n) && !self.is_fixed_1d_array(n))
                    });
                let r = r1 || r2 || r3;
                r
            });
            if !has_flexible {
                let fixed: usize = exprs
                    .iter()
                    .map(|x| self.stream_target_width_bits(x) as usize)
                    .sum();
                // §11.4.14.3: a stream WIDER than the sum of fixed targets is
                // legal — the excess low-order bits are discarded (verified on
                // the reference simulator: `{>>{sa1,sa2,sa3}} = 32'h11223344`
                // unpacks `11_22_33` with no warning). Only a source NARROWER
                // than the fixed targets (not enough bits to fill them) is a
                // fatal error.
                if fixed > total {
                    self.emit_severity_text(
                        "Error",
                        &format!(
                            "Width do not match between LHS and RHS: streaming concat target ({} bits) exceeds the source ({})",
                            fixed, total
                        ),
                    );
                    self.saw_fatal = true;
                }
            }
            // The last target may be a whole dynamic collection, which takes
            // the remainder of the stream.
            let mut dyn_last: Option<String> = None;
            let mut dyn_last_elem_w: u32 = 8;
            for (i, e) in exprs.iter().enumerate() {
                let is_last = i == exprs.len() - 1;
                if is_last
                    && self.dyn_stream_operand(e).is_none()
                    && let Some(n) = self.stream_array_store_name(e)
                    && (self.has_dynamic_array(&n)
                        || self.has_array_entry(&n)
                        || self.has_array_2d_or_nd(&n))
                {
                    let ew = match self.stream_elem_order(&n) {
                        Some((_, ew)) if !self.has_dynamic_array(&n) => ew,
                        _ => self
                            .lookup_signal_width(&format!("{}[0]", n))
                            .unwrap_or_else(|| {
                                self.array_bounds_opt(&n).map(|t| t.2).unwrap_or(8)
                            }),
                    };
                    dyn_last = Some(n);
                    dyn_last_elem_w = ew;
                }
            }
            let mut msb = total; // bit position just above the MSB
            for (i, e) in exprs.iter().enumerate() {
                let is_last = i == exprs.len() - 1;
                // §11.4.14.4: a `with [range]` / slice operand targets a
                // sub-range of a collection: only the selected elements are
                // written, the rest of the array is unmodified. Its range
                // "is evaluated immediately before its corresponding array
                // is streamed", so it may read a target unpacked to its left
                // by this same statement (`p.payload with [0 +: p.len]`).
                let ranged = if Self::stream_operand_has_range(e) {
                    self.stream_operand_elems(e, true, Some(msb))
                } else {
                    None
                };
                if is_last && dyn_last.is_some() {
                    // Every earlier target took its width off the top.
                    let remaining = msb as u32;
                    let elem_w = dyn_last_elem_w.max(1);
                    let n_elems = (remaining / elem_w) as usize;
                    let dname = dyn_last.clone().unwrap();
                    // §11.4.14.3: a FIXED array fills in stream order (the
                    // left bound first, row by row); only a dynamic array or
                    // queue is resized and filled from index 0.
                    let fixed_order = if self.has_dynamic_array(&dname) {
                        None
                    } else {
                        self.stream_elem_order(&dname).map(|(names, _)| names)
                    };
                    if fixed_order.is_none() {
                        self.set_queue_size(&dname, n_elems as u64);
                    }
                    let mut dyn_name_buf = if fixed_order.is_none() {
                        String::with_capacity(dname.len() + 16)
                    } else {
                        String::new()
                    };
                    for k in 0..n_elems {
                        let hi = msb.saturating_sub(k * elem_w as usize).saturating_sub(1);
                        let lo = msb.saturating_sub((k + 1) * elem_w as usize);
                        if hi >= lo {
                            let slice_v = ordered.range_select(hi, lo);
                            if let Some(names) = &fixed_order {
                                let Some(ename) = names.get(k) else {
                                    break;
                                };
                                self.set_signal_value_by_name(ename, slice_v);
                            } else {
                                use std::fmt::Write;
                                dyn_name_buf.clear();
                                let _ = write!(&mut dyn_name_buf, "{dname}[{k}]");
                                self.set_signal_value_by_name(&dyn_name_buf, slice_v);
                            }
                        }
                    }
                } else if let Some((names, ew, prefix_bits)) = ranged.as_ref() {
                    // Collection-with-range target: unpack the operand's
                    // portion of the stream into the selected elements,
                    // MSB-first, leaving the array's other elements alone.
                    // Elements of the requested range that lie below the
                    // array's declared low bound still CONSUME their share
                    // of the stream (the streaming destination below the
                    // start of a fixed array consumes the out-of-range
                    // bytes) but are not written anywhere, so the writable
                    // region is offset `prefix_bits` down from the top of
                    // the full requested range.
                    let w_full = (names.len() as usize) * (*ew as usize) + *prefix_bits;
                    let ew = *ew as usize;
                    if w_full == 0 {
                        continue;
                    }
                    let hi = msb.saturating_sub(1);
                    let lo = msb.saturating_sub(w_full);
                    let portion = if hi >= lo {
                        ordered.range_select(hi, lo)
                    } else {
                        Value::zero(w_full as u32)
                    };
                    let top = w_full - prefix_bits;
                    for (k, en) in names.iter().enumerate() {
                        let piece = if k * ew + ew <= top {
                            portion.range_select(top - k * ew - 1, top - (k + 1) * ew)
                        } else {
                            Value::zero(ew as u32)
                        };
                        self.set_signal_value_by_name(en, piece.resize(ew as u32));
                    }
                    msb = lo;
                } else if let Some((name, ew)) = self.dyn_stream_operand(e) {
                    // §11.4.14.3, §11.4.14.4: an associative array or a
                    // collection of collections takes its elements' share,
                    // leaving the bits the targets after it need.
                    let after = self.stream_after_fixed_width(exprs, i);
                    let avail = msb.saturating_sub(after);
                    let taken = self.dyn_stream_unpack(&name, ew, &ordered, msb, avail);
                    msb -= taken;
                } else if self.is_plain_stream_queue(e)
                    && let Some((name, ew)) = self.stream_queue_info(e)
                {
                    // §11.4.14.3: a plain queue or dynamic array target in
                    // ANY stream position resizes to take the bits the
                    // targets after it leave, then fills from index 0 MSB
                    // first — a non-last queue gets a partial share, the
                    // elements after it get the rest (`{>>{q, tail}} = src`
                    // gives q the top three bytes and tail the last). The
                    // col-of-col/assoc `dyn_stream_operand` branch above
                    // does not reach a bare `q[$]` / `d[]`, which live in
                    // the arrays table, not coll_shapes.
                    let after = self.stream_after_fixed_width(exprs, i);
                    let avail = msb.saturating_sub(after);
                    let ewu = (ew as usize).max(1);
                    let mut n_elems = avail / ewu;
                    // A FIXED 1-D array cannot be resized: it takes, at most,
                    // its declared element count. Any source bits beyond that
                    // remain for the targets after it (`{>>{fa, tail}}` with
                    // a 2-byte `fa` must leave the third byte to `tail`).
                    if self.is_fixed_1d_array(&name) {
                        let cap = self
                            .stream_elem_order(&name)
                            .map(|(names, _)| names.len())
                            .or_else(|| {
                                self.array_bounds_opt(&name)
                                    .map(|(lo, hi, _)| hi.saturating_sub(lo) as usize + 1)
                            })
                            .unwrap_or(n_elems);
                        n_elems = n_elems.min(cap);
                    }
                    self.set_queue_size(&name, n_elems as u64);
                    let mut nb = String::with_capacity(name.len() + 16);
                    let taken = n_elems.saturating_mul(ewu);
                    for k in 0..n_elems {
                        nb.clear();
                        use std::fmt::Write;
                        let _ = write!(&mut nb, "{name}[{k}]");
                        let hi = msb - k * ewu - 1;
                        let lo = msb - (k + 1) * ewu;
                        let piece = if hi >= lo {
                            ordered.range_select(hi, lo)
                        } else {
                            Value::zero(ew)
                        };
                        self.set_signal_value_by_name(&nb, piece.resize(ew));
                    }
                    msb = msb.saturating_sub(taken);
                } else if let Some((sname, su)) = self.stream_struct_operand(e) {
                    // §11.4.14.3: an unpacked struct target takes its share
                    // member by member.
                    let w: usize = self
                        .struct_leaf_layout(&sname, &su)
                        .iter()
                        .map(|(_, _, w, _)| *w as usize)
                        .sum();
                    if w == 0 {
                        continue;
                    }
                    let lo = msb.saturating_sub(w);
                    let mut slice_v = Value::zero(w as u32);
                    if msb > lo {
                        let got = ordered.range_select(msb - 1, lo);
                        slice_v.copy_bits_from(w - (msb - lo), &got, 0, msb - lo);
                    }
                    self.spread_into_unpacked_struct(&sname, &su, &slice_v);
                    msb = lo;
                } else {
                    let w = self.infer_lhs_width(e) as usize;
                    if w == 0 {
                        continue;
                    }
                    let hi = msb.saturating_sub(1);
                    let lo = msb.saturating_sub(w);
                    let slice_v = if hi >= lo {
                        ordered.range_select(hi, lo)
                    } else {
                        Value::zero(w as u32)
                    };
                    self.assign_value(e, &slice_v);
                    msb = lo;
                }
            }
            self.settle_after_proc_write();
            return;
        }
        // Handle array locator methods with `with` clause: qs = arr.find with (filter)
        // §7.12.1 array locator methods (`find`, `min`, `max`, `unique`,
        // and the `_index` forms), with or without a `with (...)`
        // clause. They RETURN a queue and never modify the source.
        // `q.min()` parses as a Call, which the old match missed, so the
        // result was a packed scalar written to a queue container signal
        // that nothing reads — the destination came back as X.
        if let Some((arr_name, mname, filter, iter_name)) = self.locator_call(rvalue) {
            // §7.12.1: the destination may be a collection reached through
            // selects — a struct's dynamic member (`fa[1].q`), an element of
            // a fixed array of queues (`q3[0]`, `s.sp[3]`).
            let lsel = match &lvalue.kind {
                ExprKind::Ident(_) => None,
                _ => self.expr_assoc_name(lvalue),
            };
            if let Some(lname) = lsel {
                let idxs = self.locator_indices_named(
                    &arr_name,
                    &mname,
                    filter.as_ref(),
                    iter_name.as_deref(),
                );
                self.materialize_locator(&lname, &arr_name, &mname, &idxs);
                self.settle_after_proc_write();
                return;
            }
            if let ExprKind::Ident(lhier) = &lvalue.kind {
                // The destination may itself be a renamed subroutine
                // local or a class-member queue — same storage rules
                // as the receiver.
                let lname = self.resolve_locator_storage(&self.resolve_hier_name(lhier));
                let idxs = self.locator_indices_named(
                    &arr_name,
                    &mname,
                    filter.as_ref(),
                    iter_name.as_deref(),
                );
                self.materialize_locator(&lname, &arr_name, &mname, &idxs);
                self.settle_after_proc_write();
                return;
            }
        }
        // §7.12.5: SV-2023 array `map()` method.
        if self.eval_array_map(lvalue, rvalue) {
            self.settle_after_proc_write();
            return;
        }
        // Handle queue = array.locator_method (no with clause)
        // Detect via MemberAccess or hierarchical ident (e.g. s.unique_index)

        // An untracked lvalue (e.g. a module-scope class handle like
        // `component c;`) infers width 0; assigning then truncates
        // the RHS to 0 bits — wrong for a handle. Default unknown width
        // to 32 (handles/ints) so `c = factory.create_...()` keeps the
        // returned handle.
        let w = {
            let iw = self.infer_lhs_width(lvalue);
            if iw == 0 { 32 } else { iw }
        };
        // §8.7 / §8.8: `c = new;` (bare, no parens) or `c = new(args)` (with
        // constructor arguments).  Resolve the class type from the
        // lvalue's declared type, then construct via
        // `instantiate_class_with_type_args`.  The bare `new` expression
        // is `Ident([new])`; `new(args)` is `Call(func=Ident([new]), args=...)`.
        // §8.7 / §8.8: `c = new;` (bare, no parens) or `c = new(args)` (with
        // constructor arguments).  Resolve the class type from the
        // lvalue's declared type, then construct via
        // `instantiate_class_with_type_args`.  The bare `new` expression
        // is `Ident([new])`; `new(args)` is `Call(func=Ident([new]), args=...)`.
        // §8.7 / §8.8: `c = new;` (bare, no parens) or `c = new()`/`c = new(args)`
        // (with constructor arguments).  When args are non-empty AND the
        // lvalue is typed as a class handle (not a dynamic array), route
        // through instantiation so the constructor dispatches correctly
        // (the heartbeat fix: `new(name, cntxt, objection)` with a class
        // handle arg).  The `sized_new` handler above catches dynamic
        // array allocation. The parentheseless shallow-copy form
        // `new src` is a distinct `ShallowCopy` node (LRM 8.8 fn 23) and
        // never reaches here — so a parenthesized `new(args)` is ALWAYS
        // a constructor call, even a single class-handle argument.
        // §7.2, §8.4: a class-handle member of an unpacked-struct class
        // property (`r.h = new();` with `struct { C h; } r;`). The property's
        // type names a struct, not a class, so the lookups below found no
        // class to construct and stored a handle to nothing.
        let rv_is_new = match &rvalue.kind {
            ExprKind::Ident(h) => h.path.len() == 1 && h.path[0].name.name == "new",
            ExprKind::Call(bx_call9) => { let func = &bx_call9.func; matches!(
                &func.kind,
                ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].name.name == "new"
            ) },
            _ => false,
        };
        let struct_member_cls = if rv_is_new {
            self.struct_handle_leaf(lvalue)
                .map(|(_, c)| c)
                .or_else(|| self.scoped_type_param_class(lvalue))
                .or_else(|| self.below_type_param_class(lvalue))
        } else {
            None
        };
        let (is_new_call, ctor_args): (bool, &[Expression]) = match &rvalue.kind {
            ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].name.name == "new" => (true, &[]),
            ExprKind::Call(bx_call10)
                if matches!(
                    &bx_call10.func.kind,
                    ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].name.name == "new"
                ) && (bx_call10.args.is_empty() || {
                    // Non-empty bx_call10.args: only treat as class instantiation when
                    // the lvalue's type is a class AND it's NOT a single-arg
                    // class-handle (shallow copy).
                    let is_class = struct_member_cls
                        .clone()
                        .or_else(|| self.get_expr_type_name(lvalue))
                        .and_then(|tn| self.resolve_type_param_binding(&tn).or(Some(tn)))
                        .map(|tn| {
                            self.resolve_simple_typedef_class(&tn)
                                .as_ref()
                                .map(|r| {
                                    self.module.classes.contains_key(r)
                                        || self.module.covergroups.contains_key(r)
                                })
                                .unwrap_or_else(|| {
                                    if self.module.classes.contains_key(&tn)
                                        || self.module.covergroups.contains_key(&tn)
                                    {
                                        return true;
                                    }
                                    // Â§8.25: a type parameter may bind to
                                    // a SPECIALIZED class name `Base#(bx_call10.args)`
                                    // (e.g. `T obj` where T = `pkg#(int)` â
                                    // factory registry create_object).
                                    // The specialized name isn't a key in
                                    // module.classes, but its base is.
                                    self.extract_spec_from_string(&tn)
                                        .map(|(base, _)| self.module.classes.contains_key(&base))
                                        .unwrap_or(false)
                                        // A typedef alias to a parameterized
                                        // class (`typedef C#(int) c_t;`).
                                        || self.resolve_typedef_spec(&tn).is_some()
                                })
                        })
                        .unwrap_or(false);
                    if !is_class { false } else { true }
                }) =>
            {let (_func, args) = (&bx_call10.func, &bx_call10.args);
                (true, args.as_slice())
            }
            _ => (false, &[]),
        };
        if is_new_call {
            // §15.3/§15.4: a parenthesis-less `new` into a mailbox or
            // semaphore (`mb = new;`) arrives here as a bare identifier;
            // the argument-carrying form is handled by the container arm
            // below, which only sees `new(...)` calls.
            if let Some(kind) = self.lvalue_container_kind(lvalue) {
                let handle = self.alloc_lvalue_container(kind, ctor_args, lvalue);
                self.assign_value(lvalue, &Value::from_u64(handle as u64, 32).resize(w));
                self.settle_after_proc_write();
                return;
            }
            let type_name = struct_member_cls.or_else(|| self.get_expr_type_name(lvalue));
            // §6.20.3 type-parameter construction: if the declared
            // type is a class type parameter (e.g. `T obj = new;`),
            // resolve it through the current instance's bindings to
            // the concrete class. A non-parameter name resolves to
            // None and passes through unchanged.
            let type_name =
                type_name.map(|tn| self.resolve_type_param_binding(&tn).unwrap_or(tn.clone()));
            // §8.25: a member target (`other.h = new`) takes the binding of
            // the object that owns the member, not the running
            // specialization's (#596).
            let type_name = self.member_target_class(lvalue).or(type_name);
            if let Some(tname) = type_name {
                // §8.25: the type-parameter resolved to a SPECIALIZED
                // class name `Base#(args)` (e.g. `T obj = new()` where
                // `T` is bound to `pkg#(int)` — a factory's `create_object`
                // doing `T obj; obj = new(...)`). The plain-name lookup
                // below only finds the unspecialized `Base` in module.classes,
                // so extract the specialization and carry it through
                // `current_spec`: `instantiate_class_with_type_args`
                // snapshots `current_spec` onto the instance's `spec`,
                // and later virtual dispatch on the instance restores
                // it (so the instance's inherited methods resolve `T`
                // correctly). Mirrors the factory `create` path.
                if let Some((base, sig)) = self.extract_spec_from_string(&tname) {
                    if let Some(class_def) = self.module.classes.get(&base).cloned() {
                        self.ensure_spec_statics(&base, &sig);
                        let saved_spec = self.current_spec.clone();
                        self.current_spec = Some((base.clone(), sig));
                        let handle = self.instantiate_class(&class_def, ctor_args);
                        self.current_spec = saved_spec;
                        self.assign_value(lvalue, &handle.resize(w));
                        self.settle_after_proc_write();
                        return;
                    }
                }
                // A class-MEMBER `prop = new(...)` whose declared type
                // is a TYPEDEF ALIAS to a parameterized class (UVM's
                // `uvm_component.event_pool` / `uvm_event_pool` =
                // `uvm_object_string_pool#(uvm_event#(uvm_object))`).
                // `get_expr_type_name` above returned just the BASE
                // class (no `#(...)`), so neither `extract_spec_..`
                // nor `resolve_ctor_type_args` finds the type args,
                // and the pool would be built with `T` = its default
                // (`uvm_object`). Recover the spec from the member's
                // alias and construct the correct specialization.
                // The same alias on a module-scope or procedural variable
                // (`typedef C#(int) c_t; c_t h; h = new;`): the lookup below
                // only follows NON-parameterized aliases, so `h` stayed null
                // and every call through it was silently dropped.
                let member_spec = match self.receiver_member_spec(lvalue) {
                    Some(s) => Some(s),
                    None => self
                        .this_member_typedef_spec(lvalue)
                        .or_else(|| self.resolve_typedef_spec(&tname)),
                };
                if let Some((base, sig)) = member_spec {
                    if let Some(class_def) = self.module.classes.get(&base).cloned() {
                        self.ensure_spec_statics(&base, &sig);
                        let saved_spec = self.current_spec.clone();
                        self.current_spec = Some((base.clone(), sig));
                        let handle = self.instantiate_class(&class_def, ctor_args);
                        self.current_spec = saved_spec;
                        self.assign_value(lvalue, &handle.resize(w));
                        self.settle_after_proc_write();
                        return;
                    }
                }
                let cls = if self.module.classes.contains_key(&tname) {
                    tname.clone()
                } else if let Some(resolved) = self.resolve_simple_typedef_class(&tname) {
                    resolved
                } else {
                    tname.clone()
                };
                if let Some(class_def) = self.module.classes.get(&cls).cloned() {
                    let lname_opt = if let ExprKind::Ident(lh) = &lvalue.kind {
                        Some(self.resolve_hier_name(lh))
                    } else {
                        None
                    };
                    let ta_cloned = self.resolve_ctor_type_args(lvalue, lname_opt.as_deref());
                    let handle = self.instantiate_class_with_type_args(
                        &class_def,
                        ctor_args,
                        ta_cloned.as_deref(),
                    );
                    self.assign_value(lvalue, &handle.resize(w));
                    self.settle_after_proc_write();
                    return;
                }
                // Bare `cg c1 = new;` / `cg c1 = new();` —
                // same handle-as-u32 form as classes, just routed
                // through the covergroup heap so sample_covergroup /
                // instantiate_covergroup wire up.
                if let Some(cg_def) = self.covergroup_def_for(&tname) {
                    let handle = self.instantiate_covergroup(&cg_def, ctor_args);
                    self.assign_value(lvalue, &handle.resize(w));
                    self.settle_after_proc_write();
                    return;
                }
            }
        }
        // Struct assignment-pattern decomposition for UNPACKED structs.
        // xezim stores unpacked-struct members as separate signals
        // (`LHS.field1`, `LHS.field2`). A whole-struct assignment
        // `t = '{1.5, 1'b1}` must therefore write each pattern element
        // to its per-field signal — building a single packed blob and
        // storing it under `t` would leave `t.field1` stale.
        //
        // Fires only when (a) RHS is an ordered AssignmentPattern and
        // (b) the LHS resolves to an unpacked struct typedef whose
        // members each have a registered `<lhs>.<member>` signal.
        // Ordered patterns align positionally with declaration order.
        if let ExprKind::AssignmentPattern(items) = &rvalue.kind {
            if items
                .iter()
                .all(|it| matches!(it, AssignmentPatternItem::Ordered(_)))
            {
                let lhs_name_opt = if let ExprKind::Ident(lh) = &lvalue.kind {
                    Some(self.resolve_hier_name(lh))
                } else {
                    None
                };
                if let Some(lhs_name) = lhs_name_opt {
                    let tname = self.get_expr_type_name(lvalue);
                    let struct_members: Option<Vec<(String, u32, u32, bool)>> = tname
                        .as_ref()
                        .and_then(|tn| self.module.typedef_types.get(tn.as_str()))
                        .and_then(|dt| {
                            let resolved = Self::resolve_type_ref(dt, &self.module.typedef_types);
                            self.struct_field_layout(&resolved)
                        });
                    if let Some(members) = struct_members {
                        // Declaration order = reverse of struct_field_layout
                        // (which packs the last member at the LSB).
                        let mut decl_order = members.clone();
                        decl_order.reverse();
                        let n_match = decl_order.len() == items.len();
                        // Storage model detection:
                        //  - whole-value local (initial/method local stored in
                        //    a call frame, or a signal var WITHOUT per-field
                        //    signals) → update field bits in the whole Value.
                        //  - per-field signals (`<lhs>.<field>` exist, the
                        //    unpacked-struct elaboration scheme) → write each
                        //    field to its own signal.
                        let is_frame_local = self
                            .local_stack
                            .last()
                            .is_some_and(|f| f.contains_key(&*lhs_name));
                        let has_field_sigs = decl_order.iter().all(|(fn_, _, _, _)| {
                            let dotted = format!("{}.{}", lhs_name, fn_);
                            self.sig_contains_key(&dotted)
                                || self.signal_name_to_id.contains_key(dotted.as_str())
                        });
                        let whole_value_store = is_frame_local || !has_field_sigs;
                        if n_match {
                            if whole_value_store {
                                // Update field bits in the whole Value.
                                let cur = if is_frame_local {
                                    self.local_stack
                                        .last()
                                        .unwrap()
                                        .get(&*lhs_name)
                                        .cloned()
                                        .unwrap_or_else(|| Value::zero(65))
                                } else {
                                    self.get_signal_value_by_name(&lhs_name)
                                        .unwrap_or_else(|| Value::zero(65))
                                };
                                let mut cur = cur;
                                // Ensure cur is wide enough for the struct.
                                let total: u32 = decl_order.iter().map(|(_, _, w, _)| *w).sum();
                                if cur.width < total {
                                    cur = cur.resize(total);
                                }
                                for ((_fn_, off, w, fr), item) in
                                    decl_order.iter().zip(items.iter())
                                {
                                    let fr = *fr;
                                    let w = *w;
                                    let off = *off;
                                    let fv = self.eval_expr(item.expr());
                                    let mut piece = if fr && !fv.is_real {
                                        Value::from_f64(fv.to_f64())
                                    } else {
                                        fv
                                    };
                                    let _ = fr;
                                    piece = piece.resize(w);
                                    for b in 0..w {
                                        cur.set_bit((off + b) as usize, piece.get_bit(b as usize));
                                    }
                                }
                                if is_frame_local {
                                    self.local_stack
                                        .last_mut()
                                        .unwrap()
                                        .make_mut()
                                        .insert(lhs_name.to_string(), cur);
                                } else {
                                    self.set_signal_value_by_name(&lhs_name, cur);
                                }
                            } else {
                                // Per-field separate signals.
                                for ((fn_, _off, fw, fr), item) in
                                    decl_order.iter().zip(items.iter())
                                {
                                    let fr = *fr;
                                    let fw = *fw;
                                    let fv = self.eval_expr(item.expr());
                                    let dotted = format!("{}.{}", lhs_name, fn_);
                                    let mut fv = fv;
                                    if fr && !fv.is_real {
                                        fv = Value::from_f64(fv.to_f64());
                                    }
                                    let _ = fw;
                                    self.set_signal_value_by_name(&dotted, fv);
                                }
                            }
                            self.settle_after_proc_write();
                            return;
                        }
                    }
                }
            }
        }
        // Resolve a whole constant array before scalar evaluation or the
        // generic collection resolver can treat a class constant as a property.
        if self.try_class_const_array_copy(lvalue, rvalue) {
            self.settle_after_proc_write();
            return;
        }
        // §10.10: `cfg.r = {…}` writes a queue member before the right side runs as a value.
        // §8.9: so does a static queue reached through the object.
        if (matches!(&lvalue.kind, ExprKind::MemberAccess(_))
            || matches!(
                &lvalue.kind,
                ExprKind::Ident(hi)
                    if hi.path.len() >= 2
                        && hi.path.last().is_some_and(|p| p.selects.is_empty())
                        && hi.path[..hi.path.len() - 1].iter().any(|p| !p.selects.is_empty())
            ))
            && let ExprKind::Concatenation(_) = &rvalue.kind
            && let Some(n) = self
                .expr_assoc_name(lvalue)
                .filter(|n| self.class_queue_prop(n) || self.has_array_entry(n))
            && self.assign_whole_coll(&n, None, rvalue)
        {
            self.settle_after_proc_write();
            return;
        }
        // §10.10: consume typed elements before the scalar RHS evaluation,
        // which would run each call operand once and discard its members.
        if let ExprKind::Concatenation(parts) = &rvalue.kind
            && let Some(name) = self.pending_coll_dst(lvalue)
            && self.assign_struct_concat(&name, parts.iter().collect())
        {
            self.settle_after_proc_write();
            return;
        }
        // §10.10: the element-wise store below reads a fixed row itself.
        // A speculative packed evaluation would also execute its selectors.
        let mut check_remaining_rows = true;
        let first_row = match (&lvalue.kind, &rvalue.kind) {
            (ExprKind::Ident(h), ExprKind::Concatenation(parts)) => {
                let mut nested = false;
                let first = parts.iter().find_map(|part| {
                    // A conditional or cast item can stand for a row too.
                    nested |= matches!(
                        Self::unparen(part).kind,
                        ExprKind::Conditional { .. } | ExprKind::SystemCall(_)
                    );
                    self.fixed_row_concat_shape(part).map(|row| (part, row))
                });
                check_remaining_rows = nested || first.is_some();
                first.filter(|_| {
                    !self.ident_shadowed_by_non_collection(h)
                        && self.array_operand_name(lvalue).is_some_and(|dst| {
                            (self.has_array_entry(&dst) || self.class_queue_prop(&dst))
                                && !self.names_nd_subarray(&dst)
                                && self.concat_has_non_array_elements(&dst)
                        })
                })
            }
            _ => None,
        };
        if let ExprKind::Concatenation(parts) = &rvalue.kind
            && let ExprKind::Ident(hier) = &lvalue.kind
            && hier.path.iter().all(|part| part.selects.is_empty())
        {
            // §10.10, §8.9: a name rooted at a class handle (`h.q`, `h.fu`)
            // is shadowed for the module-scope lookup but is still an
            // unpacked array of the object (`<handle>#q`), or a static
            // collection of its class.
            let name = (!self.ident_shadowed_by_non_collection(hier))
                .then(|| {
                    let name = self.resolve_hier_name(hier);
                    self.instance_assoc_member(&name)
                        .unwrap_or_else(|| name.into_owned())
                })
                .filter(|name| self.has_array_entry(name));
            let target = name.or_else(|| {
                self.expr_assoc_name(lvalue).filter(|n| {
                    self.class_queue_prop(n) || self.has_array_entry(n)
                })
            });
            if let Some(name) = target {
                self.assign_unpacked_concat(&name, parts, check_remaining_rows, first_row);
                self.settle_after_proc_write();
                return;
            }
        }
        // §8.8: `lhs = C::new(...)` builds a `C`, not the class `lhs` is
        // declared with (the `new` branch below), and the bare `C::new`
        // constructs too rather than reading a name.
        let typed_ctor = Self::typed_ctor_call(rvalue)
            .and_then(|(prefix, args)| self.construct_typed_ctor(&prefix, args));
        let val = if first_row.is_some() {
            Value::zero(w)
        } else if let Some(v) = typed_ctor {
            v
        } else if let ExprKind::Call(bx_call11) = &rvalue.kind {let (func, args) = (&bx_call11.func, &bx_call11.args);
            if let ExprKind::Ident(hier) = &func.kind {
                let method_name = hier.path.last().unwrap().name.name.as_str();
                if method_name == "new" {
                    // `mailbox`/`semaphore` allocation (§15.3/§15.4):
                    // `m = new(bound)`. The declared container type is found via the class
                    // property / local-decl maps, which get_expr_type_name
                    // misreports (it returns the enclosing class name for
                    // a property, or None for an untracked local).
                    if let Some(kind) = self.lvalue_container_kind(lvalue) {
                        let handle = self.alloc_lvalue_container(kind, args, lvalue);
                        self.assign_value(lvalue, &Value::from_u64(handle as u64, 32).resize(w));
                        self.settle_after_proc_write();
                        return;
                    }
                    let type_name = self.get_expr_type_name(lvalue);
                    // §6.20.3 type-parameter construction: resolve a
                    // declared type that is a class type parameter (e.g.
                    // `T obj; obj = new(n);`) through the current
                    // instance's bindings to the concrete class so its
                    // real `new` runs. Plain class names are unchanged.
                    let type_name =
                        type_name.map(|tn| self.resolve_type_param_binding(&tn).unwrap_or(tn));
                    if let Some(h) = type_name
                        .as_deref()
                        .and_then(|cn| self.copy_for_handle_new(cn, args))
                    {
                        self.assign_value(lvalue, &h.resize(w));
                        self.settle_after_proc_write();
                        return;
                    }
                    // §8.25: `o.h = new()`, `h` declared by a type parameter:
                    // the active specialization is not `o`'s (outside the
                    // class, or inside another specialization), so the name
                    // stayed the parameter's or took the wrong binding. Bind
                    // it through the object that owns the member (#576).
                    // The owner's binding comes first even when the running
                    // specialization names a class: inside `W #(A)`,
                    // `other.h = new()` with `other` a `W #(B)` builds a `B`
                    // (#596).
                    let type_name = self.member_target_class(lvalue).or(type_name);
                    // §15.3, §15.4, §6.18: a built-in class named with its
                    // specialization (`mailbox #(int)`) or through a typedef.
                    let type_name = type_name.map(|tn| {
                        self.builtin_container_kind(&tn)
                            .map(str::to_string)
                            .unwrap_or(tn)
                    });
                    if let Some(tname) = type_name {
                        if matches!(tname.as_str(), "semaphore" | "mailbox" | "weak_reference") {
                            let handle = self.alloc_lvalue_container(&tname, args, lvalue);
                            Value::from_u64(handle as u64, 32)
                        } else if let Some(class_def) = self.module.classes.get(&tname).cloned() {
                            let lname_opt = if let ExprKind::Ident(lh) = &lvalue.kind {
                                Some(self.resolve_hier_name(lh))
                            } else {
                                None
                            };
                            let ta_cloned =
                                self.resolve_ctor_type_args(lvalue, lname_opt.as_deref());
                            self.instantiate_class_with_type_args(
                                &class_def,
                                args,
                                ta_cloned.as_deref(),
                            )
                        } else if let Some(cg_def) = self.covergroup_def_for(&tname) {
                            self.instantiate_covergroup(&cg_def, args)
                        } else {
                            // Could be dynamic array new[size]
                            if let Some(arg) = args.first() {
                                let size = self.eval_expr(arg);
                                // `d = new[n]` and also `d[i] = new[n]` on an
                                // array of dynamic arrays — the element is the
                                // dynamic array, named flat as `d[i]`.
                                let target = match &lvalue.kind {
                                    ExprKind::Ident(lhier) => Some(self.resolve_hier_name(lhier)),
                                    _ => {
                                        let f = self.flat_member_name(lvalue);
                                        f.filter(|n| self.has_dynamic_array(n))
                                            .map(std::borrow::Cow::Owned)
                                    }
                                };
                                if let Some(name) = target {
                                    self.sig_insert(format!("{}.size", name), size.clone());
                                }
                                // Do not assign to lvalue (array) itself
                                self.settle_after_proc_write();
                                return;
                            } else {
                                // `lhs = new()` where the LHS type
                                // (`tname`) is known but not a modelled
                                // class/covergroup — typically a typedef
                                // of a parameterized class such as
                                // `typedef pool#(...) id_actions_array`.
                                // Construct an opaque instance tagged
                                // with that type. CRUCIAL: never fall
                                // back to evaluating the bare `new()` as
                                // a generic call — `new` on an
                                // assignment RHS denotes the LHS type's
                                // constructor, but the generic path
                                // re-binds it to the *enclosing* class's
                                // `new`, which for initialization routines
                                // (`id_actions = new();`) recurses
                                // new -> initialize -> new … forever.
                                let h = self.heap.push(Some(Box::new(ClassInstance::shell(
                                    tname.clone(),
                                    self.active_instance_scope(),
                                ))));
                                Value::from_u64(h as u64, 32)
                            }
                        }
                    } else {
                        // Dynamic array new[size] without explicit type name
                        if let Some(arg) = args.first() {
                            let size = self.eval_expr(arg);
                            if let ExprKind::Ident(lhier) = &lvalue.kind {
                                let name = self.resolve_hier_name(lhier);
                                self.sig_insert(format!("{}.size", name), size.clone());
                            }
                            self.settle_after_proc_write();
                            return;
                        } else {
                            // `lhs = new()` with an unknown LHS type:
                            // opaque instance. NEVER eval the bare
                            // `new()` generically — it re-binds to the
                            // enclosing class's constructor and
                            // recurses.
                            let h = self.heap.push(Some(Box::new(ClassInstance::shell(
                                String::new(),
                                self.active_instance_scope(),
                            ))));
                            Value::from_u64(h as u64, 32)
                        }
                    }
                } else {
                    self.eval_assign_rhs(lvalue, rvalue, w)
                }
            } else {
                self.eval_assign_rhs(lvalue, rvalue, w)
            }
        } else {
            self.eval_assign_rhs(lvalue, rvalue, w)
        };
        let val = self.fill_into_real_target(lvalue, val);
        let val = self.fit_rhs_for_string_target(lvalue, rvalue, val);
        // A collection RETURNED by the call in `rvalue` (recorded at
        // its `return` statement): copy it into a collection lvalue.
        if matches!(&rvalue.kind, ExprKind::Call(_)) {
            if let Some(src) = self.take_pending_ret_collection() {
                let dst: Option<std::borrow::Cow<str>> = {
                    let byname = if let ExprKind::Ident(h) = &lvalue.kind {
                        // The LHS may itself be a renamed local dyn
                        // (`byte_array b;` inside an initial/method).
                        let bare = h.path.last().map(|s| s.name.name.as_str()).unwrap_or("");
                        let n = self
                            .dyn_name_lookup(bare)
                            .map(|s| std::borrow::Cow::Owned(s.to_string()))
                            .unwrap_or_else(|| self.resolve_hier_name(h));
                        self.has_dynamic_array(&*n).then_some(n)
                    } else {
                        None
                    };
                    byname.or_else(|| {
                        self.expr_assoc_name(lvalue)
                            .filter(|an| !self.is_associative_array(an))
                            .map(std::borrow::Cow::Owned)
                    })
                };
                if let Some(dst) = dst {
                    if dst != src {
                        self.copy_whole_queue(&dst, &src);
                    }
                    self.settle_after_proc_write();
                    return;
                }
            }
        }
        let resolve_coll = |sim: &mut Self, e: &Expression| -> Option<(String, bool)> {
            if let ExprKind::Ident(h) = &e.kind {
                // A method-local queue / dynamic array lives under its
                // per-call storage key (`declare_local_dyn`), which shadows
                // any same-named property.
                if h.path.len() == 1 && h.path[0].selects.is_empty() {
                    let bare = h.path[0].name.name.as_str();
                    if let Some(uq) = sim.dyn_name_lookup(bare).filter(|uq| *uq != bare) {
                        if sim.has_dynamic_array(uq) {
                            return Some((uq.to_string(), false));
                        }
                    }
                }
                if !sim.ident_shadowed_by_non_collection(h) {
                    let n = Self::resolve_hier_name_static(h, &sim.module);
                    // A bare identifier naming a COLLECTION MEMBER of
                    // `this` must resolve to its `<handle>#member` storage
                    // even when a same-named value-param / dyn-array is
                    // registered from an enclosing frame. Prefer the
                    // `this`-scoped member; a true local (instance_assoc_member
                    // returns None) falls through to the bare name below.
                    // Without this, a deep `Store::do_write` whose `val = t`
                    // ran while an outer `make(T val)` value-param `val` was
                    // still live in `module.dynamic_arrays` resolved the LHS
                    // to bare `"val"` and the queue copy was dropped (§13.5.2).
                    // §13.5.2/§8.24 name resolution: the CURRENT call's own
                    // queue/dyn-array formal (bound in the top `local_dyn`
                    // frame by `bind_queue_param`) shadows a same-named
                    // property — only an ENCLOSING frame's registration
                    // loses to the property. Without this, a whole-array
                    // copy whose LHS formal shadows the property
                    // (`uvm_reg_item::get_value_array(ref u64_t value[])`
                    // — body `value = this.value`) resolved the LHS to the
                    // property store: the property was clobbered and the
                    // ref writeback shipped an empty array.
                    let formal_in_current_frame = sim
                        .local_dyn
                        .last()
                        .is_some_and(|f| f.iter().any(|(k, _)| k == &n));
                    if sim.has_dynamic_array(&n) {
                        if !formal_in_current_frame {
                            if let Some(m) = sim.instance_assoc_member(&n) {
                                return Some((m, true));
                            }
                        }
                        return Some((n, false));
                    }
                }
            }
            // An object's collection PROPERTY (`d.data`, `this.data`)
            // lives under "<handle>#member" — resolve it like element
            // accesses already do, else a whole-array copy involving
            // a property is silently dropped.
            // Fixed arrays use their declared bounds in the mixed copy.
            sim.expr_assoc_name(e)
                .filter(|an| sim.has_dynamic_array(an))
                .map(|an| (an, true))
        };
        let l_res = resolve_coll(self, lvalue);
        let r_res = resolve_coll(self, rvalue);
        // Extract the resolved names now — the both-collection `if let`
        // below consumes `l_res`/`r_res`. Used by the mixed
        // dynamic↔fixed path after it.
        let l_dyn = l_res.as_ref().map(|(n, _)| n.clone());
        let r_dyn = r_res.as_ref().map(|(n, _)| n.clone());
        if xz_copy_debug_enabled() {
            eprintln!("[CPDBG] l={:?} r={:?}", l_res, r_res);
        }
        if let (Some((lname, l_is_prop)), Some((rname, r_is_prop))) = (l_res, r_res) {
            // `r = q` between queues / dynamic arrays (§7.6): copy every
            // element and the size. Nothing did this — the RHS was read as
            // a scalar container signal that queues do not have, so the
            // destination stayed empty whatever its element type.
            if lname != rname
                && (l_is_prop || self.has_dynamic_array(&lname))
                && (r_is_prop || self.has_dynamic_array(&rname))
            {
                // Rows that are themselves dynamic arrays or queues
                // (`int d[][]`) are copied with their sizes and elements.
                self.copy_dyn_tree(&lname, &rname);
                self.settle_after_proc_write();
                return;
            }
        }
        // Mixed dynamic↔fixed whole-array copy (`c.p = tmp`): one side is
        // a dynamic array / collection property (resolved above via
        // resolve_coll) and the other is a fixed array. The
        // both-dynamic case above and the both-fixed case below
        // already have dedicated paths; this only catches the
        // cross-kind mix. Element copy uses descending-index handling
        // on the fixed side (§7.2.1) and 0-based indices on the
        // dynamic side. A dynamic-array destination is resized to the
        // fixed source's length (§7.6).
        let l_fix = self.fixed_array_operand(lvalue);
        let r_fix = self.fixed_array_operand(rvalue);
        // LHS dynamic array/prop  ←  RHS fixed array
        if let (Some(dst), Some((src, lo, hi))) = (l_dyn.clone(), r_fix) {
            let desc = self.is_descending_array(&src);
            let n = (hi - lo + 1) as u64;
            // §7.6, §7.2: an unpacked-struct element has no value of its own,
            // only member leaves: copy each element member by member.
            let su = self
                .queue_elem_struct(&src)
                .or_else(|| self.queue_elem_struct(&dst));
            for i in 0..n {
                let ridx = if desc { hi - i as i64 } else { lo + i as i64 };
                if let Some(su) = &su {
                    let (d, s) = (format!("{dst}[{i}]"), format!("{src}[{ridx}]"));
                    self.copy_unpacked_struct(&d, &s, su);
                    continue;
                }
                let v = self
                    .get_signal_value_by_name(&format!("{}[{}]", src, ridx))
                    .unwrap_or_else(|| Value::zero(32));
                self.set_signal_value_by_name(&format!("{}[{}]", dst, i), v);
            }
            self.set_queue_size(&dst, n);
            if !self.in_edge_block {
                self.settle_combinatorial();
            }
            return;
        }
        // §7.6, §13.5.1: a fixed-size array MEMBER of an unpacked-struct
        // formal or local (`d = i.sd`) has no array of its own; its elements
        // are leaves of the subroutine frame (`i.sd[0]`...). Copy them into a
        // dynamic-array destination, which takes their count. It was read as
        // one scalar, leaving a one-element array or none.
        if let Some(dst) = l_dyn.clone()
            && r_dyn.is_none()
            && let Some(vals) = self.frame_struct_member_elems(rvalue)
        {
            let n = vals.len() as u64;
            for (i, v) in vals.into_iter().enumerate() {
                self.set_signal_value_by_name(&format!("{}[{}]", dst, i), v);
            }
            self.set_queue_size(&dst, n);
            if !self.in_edge_block {
                self.settle_combinatorial();
            }
            return;
        }
        // LHS fixed array  ←  RHS dynamic array/prop
        // Multi-dimensional unpacked arrays: whole copy (`w = v`) and
        // row copy (`r = v[1]`, `v[1] = r`) go element-wise by suffix;
        // the arms below only know one dimension.
        if self.copy_multi_dim_array(lvalue, rvalue) {
            self.settle_after_proc_write();
            return;
        }
        // §7.6: a subarray the copies above do not name (`v[1][0]` of a
        // three-dimensional array, a row into a queue or dynamic array, a
        // row of a class property) is read element by element and stored as
        // the pattern of those values. It was read as one scalar. Only a
        // design with multidimensional storage has one.
        if r_dyn.is_none()
            && self.has_any_arrays_2d_or_nd()
            && matches!(
                rvalue.kind,
                ExprKind::Index { .. } | ExprKind::RangeSelect(_)
            )
            && let Some((pattern, release)) = self.unpacked_array_snapshot(rvalue, rvalue.span)
        {
            self.exec_stmt_blocking_assign_body(stmt, lvalue, &pattern);
            if let Some(release) = release {
                self.exec_statement(&release);
            }
            return;
        }
        if let (Some((dst, lo, hi)), Some(src)) = (l_fix, r_dyn.clone()) {
            let desc = self.is_descending_array(&dst);
            let cap = (hi - lo + 1).max(0) as u64;
            let rsize = self.get_queue_size(&src);
            if rsize != cap {
                self.emit_severity_text(
                    "Error",
                    &format!(
                        "Dynamic array size mismatch assigning '{}' (size {}) to fixed array '{}' (size {})",
                        src, rsize, dst, cap
                    ),
                );
                return;
            }
            let n = rsize;
            let su = self
                .queue_elem_struct(&src)
                .or_else(|| self.queue_elem_struct(&dst));
            for i in 0..n {
                let lidx = if desc { hi - i as i64 } else { lo + i as i64 };
                if let Some(su) = &su {
                    let (d, s) = (format!("{dst}[{lidx}]"), format!("{src}[{i}]"));
                    self.copy_unpacked_struct(&d, &s, su);
                    continue;
                }
                let v = self
                    .get_signal_value_by_name(&format!("{}[{}]", src, i))
                    .unwrap_or_else(|| Value::zero(32));
                self.set_signal_value_by_name(&format!("{}[{}]", dst, lidx), v);
            }
            if !self.in_edge_block {
                self.settle_combinatorial();
            }
            return;
        }
        // Assoc-to-assoc and fixed-array-to-fixed-array copies key on
        // the PLAIN resolved names (they predate the collection
        // resolver above and must not be gated behind it — `s = a`
        // between fixed arrays broke when they were). A dotted path rooted
        // at a class-handle variable (`c2.bits = c1.bits`) is a class-member
        // access (collection members were already handled by `resolve_coll`
        // above under `<handle>#member`), never a module-scope array whose
        // bare name happens to match the leaf segment.
        if let (ExprKind::Ident(lhier), ExprKind::Ident(rhier)) = (&lvalue.kind, &rvalue.kind)
            && !self.ident_shadowed_by_non_collection(lhier)
            && !self.ident_shadowed_by_non_collection(rhier)
        {
            let lname = self.resolve_hier_name(lhier);
            let rname = self.resolve_hier_name(rhier);
            if self.is_associative_array(&lname) && self.is_associative_array(&rname) {
                let (lname_s, rname_s) = (lname.into_owned(), rname.into_owned());
                self.copy_assoc_entries(&lname_s, &rname_s);
                if let Some(su) = self.queue_elem_struct(&rname_s) {
                    for key in self.assoc_top_level_keys(&rname_s) {
                        let (d, s) =
                            (format!("{}[{}]", lname_s, key), format!("{}[{}]", rname_s, key));
                        self.copy_unpacked_struct(&d, &s, &su);
                        if self.get_signal_value_by_name(&d).is_none() {
                            self.set_signal_value_by_name(&d, Value::zero(1));
                        }
                    }
                }
                self.touch_queue(&lname_s);
                self.settle_after_proc_write();
                return;
            }
            if self.has_array_entry(&*lname) && self.has_array_entry(&*rname)
            {
                let (llo, lhi, _) = self.array_bounds_opt(&*lname).unwrap();
                let (rlo, rhi, _) = self.array_bounds_opt(&*rname).unwrap();
                let lsize = (lhi - llo + 1).max(0) as usize;
                let rsize = (rhi - rlo + 1).max(0) as usize;
                if !self.has_dynamic_array(&*lname)
                    && self.has_dynamic_array(&*rname)
                {
                    let dsz = self.get_queue_size(&rname);
                    if dsz != lsize as u64 {
                        self.emit_severity_text(
                            "Error",
                            &format!(
                                "Dynamic array size mismatch assigning '{}' (size {}) to fixed array '{}' (size {})",
                                rname, dsz, lname, lsize
                            ),
                        );
                        return;
                    }
                }
                // §7.2 / §7.6: an unpacked struct element consists of
                // member leaves; its container scalar carries no value.
                if let Some(su) = self.queue_elem_struct(&rname) {
                    let dynamic_dst = self.has_dynamic_array(&*lname);
                    let count = if dynamic_dst { self.get_queue_size(&rname) as usize }
                        else { lsize.min(rsize) };
                    let l_desc = self.is_descending_array(&*lname);
                    let r_desc = self.is_descending_array(&*rname);
                    for i in 0..count {
                        let li = if dynamic_dst { i as i64 } else if l_desc { lhi-i as i64 } else { llo+i as i64 };
                        let ri = if r_desc { rhi-i as i64 } else { rlo+i as i64 };
                        self.copy_unpacked_struct(&format!("{lname}[{li}]"), &format!("{rname}[{ri}]"), &su);
                    }
                    if dynamic_dst { self.set_queue_size(&lname, count as u64); }
                    self.settle_after_proc_write();
                    return;
                }
                // §7.6: assigning a FIXED array to a DYNAMIC array
                // resizes the destination to the source's size —
                // the placeholder (0,63) registration made this look
                // like fixed-to-fixed and left the old size in place.
                if self.has_dynamic_array(&*lname)
                    && !self.has_dynamic_array(&*rname)
                {
                    let r_desc = self.is_descending_array(&*rname);
                    for i in 0..rsize {
                        let ridx = if r_desc {
                            rhi - i as i64
                        } else {
                            rlo + i as i64
                        };
                        let rval = self
                            .get_signal_value_by_name(&format!("{}[{}]", rname, ridx))
                            .unwrap_or(Value::zero(32));
                        self.set_signal_value_by_name(&format!("{}[{}]", lname, i), rval);
                    }
                    self.set_queue_size(&lname, rsize as u64);
                    self.settle_after_proc_write();
                    return;
                }
                let count = lsize.min(rsize);
                let l_desc = self.is_descending_array(&*lname);
                let r_desc = self.is_descending_array(&*rname);
                for i in 0..count {
                    let ridx = if r_desc {
                        rhi - i as i64
                    } else {
                        rlo + i as i64
                    };
                    let lidx = if l_desc {
                        lhi - i as i64
                    } else {
                        llo + i as i64
                    };
                    let rval = self
                        .get_signal_value_by_name(&format!("{}[{}]", rname, ridx))
                        .unwrap_or(Value::zero(32));
                    self.set_signal_value_by_name(&format!("{}[{}]", lname, lidx), rval);
                }
                self.settle_after_proc_write();
                return;
            }
        }
        if let ExprKind::Ident(lhier) = &lvalue.kind {
            let lname = if self.ident_shadowed_by_non_collection(lhier) {
                std::borrow::Cow::Borrowed("")
            } else {
                let mut n = self.resolve_hier_name(lhier);
                // An instance-scoped queue/array member (`q` inside a method,
                // or `obj.q`) lives under `<handle>#q`, not the bare name.
                if let Some(s) = self.instance_assoc_member(&n) {
                    n = std::borrow::Cow::Owned(s);
                }
                n
            };
            if self.has_array_entry(&*lname) {
                // Queue/array slice assignment: lq = rq[a:b]
                if let ExprKind::RangeSelect(bx_range_select1) = &rvalue.kind
                {let (rbase, left, right) = (&bx_range_select1.expr, &bx_range_select1.left, &bx_range_select1.right);
                    if let ExprKind::Ident(rhier) = &rbase.kind {
                        let mut rname = self.resolve_hier_name(rhier);
                        // Same instance scoping as the LHS: a member queue
                        // slice (`instr_list[a:b]`) reads `<handle>#name`.
                        if let Some(s) = self.instance_assoc_member(&rname) {
                            rname = std::borrow::Cow::Owned(s);
                        }
                        if self.has_array_entry(&*rname) {
                            let (r_lo_a, r_hi_a, _) = self.array_bounds_opt(&*rname).unwrap();
                            let r_is_dyn = self.has_dynamic_array(&*rname);
                            let r_upper: i64 = if r_is_dyn {
                                (self.get_queue_size(&rname) as i64) - 1
                            } else {
                                r_hi_a
                            };
                            self.dollar_bound.push(r_upper);
                            let l = self.eval_expr(left).to_i64().unwrap_or(0);
                            let r = self.eval_expr(right).to_i64().unwrap_or(0);
                            self.dollar_bound.pop();
                            // Per IEEE 7.10.1: if l > r the slice is empty.
                            let results: Vec<Value> = if l > r {
                                Vec::new()
                            } else {
                                let lo = l.max(r_lo_a);
                                let hi = r.min(r_upper);
                                if hi < lo {
                                    Vec::new()
                                } else {
                                    (lo..=hi)
                                        .map(|idx| {
                                            self.get_signal_value_by_name(&format!(
                                                "{}[{}]",
                                                rname, idx
                                            ))
                                            .unwrap_or(Value::zero(32))
                                        })
                                        .collect()
                                }
                            };
                            let (l_lo, l_hi, _) = self.array_bounds_opt(&*lname).unwrap();
                            let is_dyn = self.has_dynamic_array(&*lname);
                            for (i, v) in results.iter().enumerate() {
                                let idx = l_lo + i as i64;
                                // Dynamic arrays / queues start
                                // with `l_hi = -1` (empty). Skip
                                // the bound check there — the
                                // assignment is what GROWS them.
                                if !is_dyn && idx > l_hi {
                                    break;
                                }
                                self.set_signal_value_by_name(
                                    &format!("{}[{}]", lname, idx),
                                    v.clone(),
                                );
                            }
                            if is_dyn {
                                self.set_queue_size(&lname, results.len() as u64);
                            }
                            self.settle_after_proc_write();
                            return;
                        }
                    }
                }
                if let ExprKind::AssignmentPattern(items) = &rvalue.kind {
                    let is_dyn = self.has_dynamic_array(&*lname);
                    let (lo, hi, _w) = self.array_bounds_opt(&*lname)
                        .unwrap_or((0, -1, 32));
                    let descending = self.is_descending_array(&*lname);
                    if (self.is_event_collection(&lname) || self.is_vif_collection(&lname))
                        && items
                            .iter()
                            .all(|it| matches!(it, AssignmentPatternItem::Ordered(_)))
                    {
                        let exprs: Vec<&Expression> = items.iter().map(|it| it.expr()).collect();
                        self.assign_unpacked_concat_handles(&lname, &exprs, lo, hi, descending);
                        self.settle_after_proc_write();
                        return;
                    }
                    for (i, item) in items.iter().enumerate() {
                        let idx = if descending {
                            hi - i as i64
                        } else {
                            lo + i as i64
                        };
                        // Dynamic arrays grow to fit; fixed arrays clip.
                        if !is_dyn && (idx < lo || idx > hi) {
                            break;
                        }
                        let v = self.eval_expr(item.expr());
                        self.set_signal_value_by_name(&format!("{}[{}]", lname, idx), v);
                    }
                    if is_dyn {
                        self.set_queue_size(&lname, items.len() as u64);
                    }
                    self.settle_after_proc_write();
                    return;
                }
                if let ExprKind::Concatenation(exprs) = &rvalue.kind {
                    self.assign_unpacked_concat(&lname, exprs, check_remaining_rows, first_row);
                    self.settle_after_proc_write();
                    return;
                }
            }
        }
        // When assigning a locator/reduction method result to a queue, store as single-element queue
        if let ExprKind::Ident(lhier) = &lvalue.kind
            && !self.ident_shadowed_by_non_collection(lhier)
        {
            let lname = self.resolve_hier_name(lhier);
            if self.has_dynamic_array(&*lname)
                && self.has_array_entry(&*lname)
            {
                if let ExprKind::MemberAccess(bx_member_access14) = &rvalue.kind {let member = &bx_member_access14.member;
                    let mname = member.name.as_str();
                    if matches!(
                        mname,
                        "min"
                            | "max"
                            | "unique"
                            | "find"
                            | "find_first"
                            | "find_last"
                            | "find_index"
                            | "find_first_index"
                            | "find_last_index"
                            | "sum"
                            | "product"
                    ) {
                        if !val.has_xz() {
                            self.set_signal_value_by_name(&format!("{}[0]", lname), val);
                            self.set_queue_size(&lname, 1);
                        } else {
                            self.set_queue_size(&lname, 0);
                        }
                        self.settle_after_proc_write();
                        return;
                    }
                }
            }
        }
        self.assign_value(lvalue, &val);
        self.settle_after_proc_write();
    }

    /// IEEE 1800-2023 §10.9: destructure `rvalue` into a positional
    /// LHS assignment pattern `'{l1, l2, ...} = rvalue` (typed form
    /// `U'{a, b, c} = A` included). Captures all RHS
    /// element/member values before writing any LHS target.
    fn exec_lhs_assignment_pattern_assign(
        &mut self,
        lvalue: &Expression,
        rvalue: &Expression,
    ) -> bool {
        use crate::ast::expr::AssignmentPatternItem;

        let ExprKind::AssignmentPattern(lhs_items) = &lvalue.peel_typed_pattern().kind else {
            return false;
        };
        if lhs_items.is_empty()
            || !lhs_items
                .iter()
                .all(|it| matches!(it, AssignmentPatternItem::Ordered(_)))
        {
            return false;
        }
        let values = self.resolve_lhs_pattern_rhs_values(rvalue, lhs_items.len());
        let mut any_assigned = false;
        for (item, val) in lhs_items.iter().zip(values.iter()) {
            if let AssignmentPatternItem::Ordered(target) = item {
                self.assign_value(target, val);
                any_assigned = true;
            }
        }
        any_assigned
    }

    /// Resolve `rvalue` into a sequence of `Value`s in order for LHS
    /// assignment pattern destructuring:
    /// 1. Unpacked fixed-size array (leftmost index to rightmost).
    /// 2. Dynamic array or queue (0..size).
    /// 3. Unpacked struct (member declaration order).
    /// 4. Packed struct (member declaration order).
    /// 5. Typed RHS assignment pattern (positional items in order).
    /// 6. Packed scalar/vector (sliced MSB-to-LSB into `n` chunks).
    pub(in crate::compiler::simulator) fn resolve_lhs_pattern_rhs_values(
        &mut self,
        rvalue: &Expression,
        n: usize,
    ) -> Vec<Value> {
        use crate::ast::expr::AssignmentPatternItem;

        let rvalue = Self::unparen(rvalue);

        // 1. Unpacked fixed-size array
        if let Some((src, lo, hi)) = self.fixed_array_operand(rvalue) {
            let desc = self.is_descending_array(&src);
            let count = (hi - lo + 1).max(0) as usize;
            let mut vals = Vec::with_capacity(count);
            for i in 0..count {
                let ridx = if desc { hi - i as i64 } else { lo + i as i64 };
                let elem_name = format!("{}[{}]", src, ridx);
                let v = self
                    .get_local_or_signal(&elem_name)
                    .unwrap_or_else(|| Value::zero(32));
                vals.push(v);
            }
            return vals;
        }

        // 2. Dynamic array or queue
        if let Some(src) = self.expr_assoc_name(rvalue)
            && (self.has_dynamic_array(&src) || self.class_queue_prop(&src))
        {
            let sz = self.get_queue_size(&src) as usize;
            let mut vals = Vec::with_capacity(sz);
            for i in 0..sz {
                let elem_name = format!("{}[{}]", src, i);
                let v = self
                    .get_local_or_signal(&elem_name)
                    .unwrap_or_else(|| Value::zero(32));
                vals.push(v);
            }
            return vals;
        }

        // 3 & 4. Unpacked struct or packed struct
        if Self::cond_expr_is_effect_free(rvalue, false)
            && let Some(src) = self.flat_member_name(rvalue)
        {
            if let Some(dt) = self.module.var_decl_types.get(&src).cloned()
                && let DataType::Struct(su) = self.resolve_dt(&dt)
                && Self::spreads_member_wise(&su)
            {
                let mut vals = Vec::new();
                for m in &su.members {
                    for md in &m.declarators {
                        let sname = format!("{}.{}", src, md.name.name);
                        let v = self
                            .struct_leaf_value(&sname)
                            .unwrap_or_else(|| Value::zero(32));
                        vals.push(v);
                    }
                }
                return vals;
            }
            if let Some(fields) = self.module.packed_struct_fields.get(&src).cloned() {
                let whole = self.eval_expr(rvalue);
                if let Some(member_order) = self.module.struct_members.get(&src).cloned() {
                    let mut vals = Vec::with_capacity(member_order.len());
                    for mname in member_order.iter() {
                        if let Some((_, off, w)) = fields.iter().find(|(f, _, _)| f == mname) {
                            vals.push(whole.range_select((*off + *w - 1) as usize, *off as usize));
                        }
                    }
                    return vals;
                }
                let mut sorted: Vec<_> = fields.iter().collect();
                sorted.sort_by(|a, b| b.1.cmp(&a.1));
                return sorted
                    .into_iter()
                    .map(|(_, off, w)| whole.range_select((*off + *w - 1) as usize, *off as usize))
                    .collect();
            }
            if let Some(member_order) = self.module.struct_members.get(&src).cloned() {
                let mut vals = Vec::with_capacity(member_order.len());
                for mname in member_order.iter() {
                    let sname = format!("{}.{}", src, mname);
                    let v = self
                        .struct_leaf_value(&sname)
                        .unwrap_or_else(|| Value::zero(32));
                    vals.push(v);
                }
                return vals;
            }
        }

        // 5. Typed RHS assignment pattern unwrapped by `unpacked_typed_pattern`
        if let ExprKind::AssignmentPattern(items) = &rvalue.kind {
            return items
                .iter()
                .filter_map(|it| match it {
                    AssignmentPatternItem::Ordered(e) => Some(self.eval_expr(e)),
                    _ => None,
                })
                .collect();
        }

        // 6. Packed scalar / vector: slice MSB-to-LSB into `n` chunks
        let whole = self.eval_expr(rvalue);
        if n == 0 {
            return Vec::new();
        }
        let w = whole.width as usize;
        if w >= n {
            let elem_w = w / n;
            let mut vals = Vec::with_capacity(n);
            for i in 0..n {
                let hi = w - i * elem_w - 1;
                let lo = w - (i + 1) * elem_w;
                vals.push(whole.range_select(hi, lo));
            }
            vals
        } else {
            vec![whole; n]
        }
    }

    /// The element type of an array of class handles declared in a module
    /// instance, under the instance scope when the bare recorded name is
    /// not a type at the design level (§6.18, §6.20.3, §23.10). `elem` is
    /// the bare name found for the array; the array's own resolved name
    /// (`u.d`) gives the scope, and the array's recorded element type (or
    /// its declared type) is read under that name when no bare name was
    /// found.
    pub(super) fn instance_scoped_elem_type(
        &self,
        bh: &HierarchicalIdentifier,
        elem: Option<String>,
    ) -> Option<String> {
        let full = self.resolve_hier_name(bh).into_owned();
        let elem = elem
            .or_else(|| self.module.array_elem_class.get(&full).cloned())
            .or_else(|| match self.module.var_decl_types.get(&full) {
                // A fixed array inlined from an instance records only its
                // declared type.
                Some(DataType::TypeReference { name, type_args, .. })
                    if name.scopes.is_empty() && type_args.is_empty() =>
                {
                    Some(name.name.name.clone())
                }
                _ => None,
            })?;
        let Some((scope, _)) = full.rsplit_once('.') else {
            return Some(elem);
        };
        if self.module.classes.contains_key(&elem) || elem.contains('.') || elem.contains("::") {
            return Some(elem);
        }
        // The instance's own typedef shadows a same-named one elsewhere.
        let scoped = format!("{scope}.{elem}");
        if self.lookup_typedef_target(&scoped).is_some() {
            return Some(scoped);
        }
        Some(elem)
    }
}
