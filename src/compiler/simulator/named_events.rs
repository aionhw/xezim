//! Simulator named events.

use super::*;
#[allow(unused_imports)]
use crate::{log_eprintln as eprintln, log_println as println};

impl Simulator {
    /// §15.5.5 null event handle sentinel (`ev = null`).
    pub(super) const EVENT_NULL_KEY: &'static str = "\x01evnull";
    /// Sentinel object ID for null class-member events in `event_obj_ids`.
    pub(super) const EVENT_OBJ_NULL_ID: u64 = 0;
    /// Marker prefix encoding an event handle's canonical sync-object key in a
    /// procedural frame `Value` without needing extra `Simulator` fields.
    pub(super) const EVENT_HANDLE_PREFIX: &'static str = "\x04evh:";

    /// Look up the canonical synchronization-object key for an event name
    /// (single hop: alias entries always store canonical targets, so `a = b;
    /// b = c;` keeps `a` bound to `b`'s original object rather than following
    /// `b` transitively — IEEE 1800-2023 §15.5.5.1).
    pub(super) fn resolve_event_key(&self, name: &str) -> String {
        Self::resolve_event_key_ref(&self.event_aliases, name).to_string()
    }

    pub(super) fn resolve_event_key_ref<'a>(
        aliases: &'a HashMap<String, String>,
        name: &'a str,
    ) -> &'a str {
        aliases.get(name).map(String::as_str).unwrap_or(name)
    }

    pub(super) fn is_event_data_type(&self, dt: &DataType) -> bool {
        matches!(
            self.resolve_dt_ref(dt),
            DataType::Simple {
                kind: crate::ast::types::SimpleType::Event,
                ..
            }
        )
    }

    pub(super) fn class_dt_is_event(&self, cn: &str, dt: &DataType) -> bool {
        if self.is_event_data_type(dt) {
            return true;
        }
        let mut cur = dt;
        for _ in 0..16 {
            match cur {
                DataType::Simple {
                    kind: crate::ast::types::SimpleType::Event,
                    ..
                } => return true,
                DataType::TypeReference { name, .. } if name.scopes.is_empty() => {
                    if let Some(next) = self.class_local_typedef(cn, &name.name.name) {
                        cur = next;
                    } else {
                        return self.is_event_data_type(cur);
                    }
                }
                _ => return self.is_event_data_type(cur),
            }
        }
        false
    }

    /// The spellings that can name the `event` type as a class type argument:
    /// `event` and the typedefs of it (§6.18).
    fn event_type_names(&self) -> &HashSet<String> {
        self.event_type_names_cell.get_or_init(|| {
            let mut names: HashSet<String> = HashSet::default();
            names.insert("event".to_string());
            let mut add = |n: &str| {
                names.insert(n.to_string());
                names.insert(n.rsplit(['.', ':']).next().unwrap_or(n).to_string());
            };
            for (n, dt) in &self.module.typedef_types {
                if self.is_event_data_type(dt) {
                    add(n);
                }
            }
            for (cn, cd) in &self.module.classes {
                for (n, dt) in cd.typedef_targets.iter() {
                    if self.class_dt_is_event(cn, dt) {
                        add(n);
                    }
                }
            }
            names
        })
    }

    /// Does `bound`, what a class type parameter is bound to, name `event`?
    pub(super) fn type_binding_is_event(&self, bound: &str) -> bool {
        let bound = bound.trim();
        self.event_type_names().contains(bound)
            && (bound == "event"
                || self
                    .resolve_type_binding_dt(bound)
                    .is_some_and(|dt| self.is_event_data_type(&dt)))
    }

    /// The type parameter of class `cn` that `dt` names, through the class's
    /// own typedefs.
    fn class_dt_type_param<'a>(&'a self, cn: &str, mut dt: &'a DataType) -> Option<&'a str> {
        let cd = self.module.classes.get(cn)?;
        if cd.type_param_names.is_empty() {
            return None;
        }
        for _ in 0..16 {
            let DataType::TypeReference {
                name,
                dimensions,
                type_args,
                ..
            } = dt
            else {
                return None;
            };
            if !dimensions.is_empty() || !type_args.is_empty() || !name.scopes.is_empty() {
                return None;
            }
            let tn = name.name.name.as_str();
            if cd.type_param_names.iter().any(|t| t == tn) {
                return Some(tn);
            }
            dt = self.class_local_typedef(cn, tn)?;
        }
        None
    }

    /// §8.25: is `dt`, the type of a formal, local or return value of a method
    /// of class `cn`, `event` for the object `handle` (0: for the active
    /// specialization), a type parameter bound to `event` included?
    pub(super) fn method_dt_is_event(&self, handle: usize, cn: &str, dt: &DataType) -> bool {
        self.class_dt_is_event(cn, dt)
            || self.class_dt_type_param(cn, dt).is_some_and(|tp| {
                (handle != 0)
                    .then(|| self.obj_type_param(handle, cn, tp))
                    .flatten()
                    .or_else(|| self.resolve_type_param_with(tp, &self.current_spec))
                    .is_some_and(|b| self.type_binding_is_event(&b))
            })
    }

    /// §8.25: is property `field` of the object `handle`, declared `dt` in
    /// class `cn`, an `event`, a type parameter bound to `event` included?
    /// `note_event_type_params` lists the latter by name, so other properties
    /// are decided without looking a binding up.
    pub(super) fn object_prop_is_event(
        &self,
        handle: usize,
        cn: &str,
        field: &str,
        dt: &DataType,
    ) -> bool {
        self.class_dt_is_event(cn, dt)
            || (self.event_param_prop(cn, field, dt)
                && self
                    .class_dt_type_param(cn, dt)
                    .and_then(|tp| self.obj_type_param(handle, cn, tp))
                    .is_some_and(|b| self.type_binding_is_event(&b)))
    }

    /// Is property `field` of class `cn`, declared `dt`, one that a type
    /// parameter makes an `event` in some object constructed so far?
    pub(super) fn event_param_prop(&self, cn: &str, field: &str, dt: &DataType) -> bool {
        self.class_event_prop_names
            .as_ref()
            .is_some_and(|n| n.contains(field))
            && self.class_dt_type_param(cn, dt).is_some()
    }

    /// §8.25: a class that binds a type parameter of a base to `event`
    /// (`extends C#(event)`) runs the methods of `C` with events, so it shares
    /// no compiled plan with a class extending another specialization: a
    /// `(class, "event")` key for the object `handle` of such a class.
    #[inline]
    pub(super) fn event_binding_spec(&self, handle: usize) -> Option<(String, String)> {
        if self.event_param_classes.is_empty() {
            return None;
        }
        let inst = self.heap.get(handle)?.as_ref()?;
        self.event_param_classes
            .contains(inst.class_name.as_str())
            .then(|| (inst.class_name.to_string(), "event".to_string()))
    }

    /// §8.25, §15.5: list the properties of the new object `handle` that a
    /// type parameter of its class (`chain[0]`) or of an ancestor makes an
    /// `event`, beside the ones declared so (`class_event_names`).
    pub(super) fn note_event_type_params(
        &mut self,
        handle: usize,
        chain: &[std::sync::Arc<super::elaborate::ElaboratedClass>],
    ) {
        let named = {
            let names = self.event_type_names();
            self.heap
                .get(handle)
                .and_then(|o| o.as_ref())
                .is_some_and(|i| i.type_bindings().values().any(|b| names.contains(b.trim())))
                || chain.iter().any(|cd| {
                    cd.extends_type_args.iter().any(|a| names.contains(a.trim()))
                        || cd.type_param_defaults.iter().any(|(_, d)| names.contains(d.trim()))
                })
        };
        if !named {
            return;
        }
        let mut found: Vec<String> = Vec::new();
        let binds = chain.iter().any(|cd| {
            cd.type_param_names.iter().any(|tp| {
                self.obj_type_param(handle, &cd.name, tp)
                    .is_some_and(|b| self.type_binding_is_event(&b))
            })
        });
        if !binds {
            return;
        }
        if let Some(leaf) = chain.first()
            && !self.event_param_classes.contains(&leaf.name)
        {
            self.event_param_classes.insert(leaf.name.clone());
        }
        for cd in chain {
            for (p, dt) in cd.property_types.iter() {
                if let Some(tp) = self.class_dt_type_param(&cd.name, dt)
                    && self
                        .obj_type_param(handle, &cd.name, tp)
                        .is_some_and(|b| self.type_binding_is_event(&b))
                {
                    found.push(p.clone());
                }
            }
        }
        let known = self.class_event_names();
        found.retain(|p| !known.contains(p));
        if found.is_empty() {
            return;
        }
        let mut names = (*known).clone();
        names.extend(found);
        self.class_event_prop_names = Some(std::rc::Rc::new(names));
        // `ident_slow` lists these names too.
        self.class_member_names_cell = std::cell::OnceCell::new();
    }

    pub(super) fn note_event_handle_live(&mut self) {
        if self.next_event_obj_id == 0 {
            self.next_event_obj_id = 1;
        }
    }

    pub(super) fn fresh_unbacked_event_key(&mut self, name: &str) -> String {
        format!("\u{3}ev#{}@{}", name, self.fresh_event_obj_id())
    }

    pub(super) fn encode_event_handle_value(canon_key: &str) -> Value {
        let mut s = String::with_capacity(Self::EVENT_HANDLE_PREFIX.len() + canon_key.len());
        s.push_str(Self::EVENT_HANDLE_PREFIX);
        s.push_str(canon_key);
        Value::from_string(&s)
    }

    pub(super) fn decode_event_handle_value(v: &Value) -> Option<String> {
        let min_bits = (Self::EVENT_HANDLE_PREFIX.len() as u32) * 8;
        if v.is_real || v.width < min_bits || !v.width.is_multiple_of(8) || v.has_xz() {
            return None;
        }
        let msb_off = (v.width - 8) as usize;
        let mut top = 0u8;
        for b in 0..8 {
            if v.get_bit(msb_off + b) == LogicBit::One {
                top |= 1u8 << b;
            }
        }
        if top != 0x04 {
            return None;
        }
        v.to_sv_string()
            .strip_prefix(Self::EVENT_HANDLE_PREFIX)
            .map(str::to_string)
    }

    /// Locate `name` inside the current subroutine/block call frame (scanning
    /// through loop-variable frames, stopping at the enclosing call frame).
    fn active_local_event_slot(&self, name: &str) -> Option<(usize, &Value)> {
        if self.local_stack.is_empty() {
            return None;
        }
        for idx in (0..self.local_stack.len()).rev() {
            if let Some(v) = self.local_stack[idx].get(name) {
                return Some((idx, v));
            }
            let is_loop_frame = self
                .local_gen_stack
                .get(idx)
                .is_some_and(|g| self.loop_frame_gens.contains(g));
            if !is_loop_frame {
                break;
            }
        }
        None
    }

    pub(super) fn local_event_handle(&self, name: &str) -> Option<String> {
        let (_, v) = self.active_local_event_slot(name)?;
        Self::decode_event_handle_value(v)
    }

    pub(super) fn is_shadowed_by_non_event_local(&self, name: &str) -> bool {
        self.active_local_event_slot(name)
            .is_some_and(|(_, v)| Self::decode_event_handle_value(v).is_none())
    }

    pub(super) fn try_assign_local_event_handle(&mut self, name: &str, canon: &str) -> bool {
        let Some((idx, v)) = self.active_local_event_slot(name) else {
            return false;
        };
        if Self::decode_event_handle_value(v).is_none() {
            return false;
        }
        self.local_stack[idx]
            .make_mut()
            .insert(name.to_string(), Self::encode_event_handle_value(canon));
        true
    }

    pub(super) fn any_events_possible(&mut self) -> bool {
        !self.module.events.is_empty()
            || !self.event_aliases.is_empty()
            || self.next_event_obj_id > 0
            || !self.class_event_names().is_empty()
    }

    pub(super) fn expr_could_be_event(e: &Expression) -> bool {
        let mut cur = e;
        while let ExprKind::Paren(inner) = &cur.kind {
            cur = inner;
        }
        matches!(
            cur.kind,
            ExprKind::Null | ExprKind::Ident(_) | ExprKind::MemberAccess(_) | ExprKind::Index { .. }
        )
    }

    pub(super) fn parse_instance_event_obj_id(canon: &str) -> Option<u64> {
        canon.strip_prefix("\u{2}obj")?.parse::<u64>().ok()
    }

    pub(super) fn parse_instance_event_slot_key(canon: &str) -> Option<(usize, String)> {
        let rest = canon.strip_prefix("\u{2}inst")?;
        let (h, field) = rest.split_once('#')?;
        let handle = h.parse::<usize>().ok()?;
        Some((handle, field.to_string()))
    }

    /// A bare `-> e` / `->> e` inside a subroutine dispatched from ANOTHER
    /// scope (§23.4: `mm.fire_m()`, `pif.fire_i()`) must fire the event of
    /// the subroutine's LEXICAL home, not the caller's same-named event.
    /// The hierarchical-call dispatcher parks the callee's home scope in
    /// `name_resolve_hint`; return the hint-qualified event name when that
    /// event exists, else the raw name (same-module calls and already-
    /// hierarchical names keep their existing resolution).
    pub(super) fn lexical_event_name(&self, raw: &str) -> String {
        if raw.contains('.') {
            return raw.to_string();
        }
        if let Some(q) = self.modclass_scoped(raw)
            && self.signal_name_to_id.contains_key(q.as_str())
        {
            return q;
        }
        if self.contested_pkg_vars.contains(raw) {
            let qualified = match self.pkg_scope_stack.last().and_then(|p| p.as_deref()) {
                Some(pkg) => self.pkg_var_storage(pkg, raw),
                None if !self.module.events.contains(raw) => self.contested_pkg_var_in_scope(raw),
                None => None,
            };
            if let Some(key) = qualified.filter(|key| self.module.events.contains(key)) {
                return key;
            }
        }
        let hint = self.name_resolve_hint.borrow().clone();
        if let Some(hint) = hint.filter(|h| !h.is_empty()) {
            for q in [
                format!("{}.{}", hint, raw),
                format!("{}.{}.{}", self.module.name, hint, raw),
            ] {
                if self.signal_name_to_id.contains_key(&q) {
                    return q;
                }
            }
        }
        raw.to_string()
    }

    /// Evaluate a hierarchical expression or member chain into a dotted/indexed
    /// signal name string (e.g. `u.ev`, `ua[0].ev`, `m.l.ev`, `vif.ev`).
    pub(super) fn hier_expr_to_string<'a>(
        &'a self,
        e: &'a Expression,
    ) -> Option<std::borrow::Cow<'a, str>> {
        use std::borrow::Cow;
        match &e.kind {
            ExprKind::Ident(h) => {
                if h.path.is_empty() {
                    return None;
                }
                let first = h.path[0].name.name.as_str();
                let head = if let Some(bound) = self.iface_alias_for(first) {
                    Cow::Owned(bound)
                } else if first == "this" {
                    if let Some(Some(this_h)) = self.this_stack.last() {
                        if h.path.len() >= 2 {
                            let member = &h.path[1].name.name;
                            if let Some((bound, _)) =
                                self.virtual_iface_bindings.get(&(*this_h, member.clone()))
                            {
                                let mut out = bound.clone();
                                for seg in &h.path[2..] {
                                    out.push('.');
                                    out.push_str(&seg.name.name);
                                    for sel in &seg.selects {
                                        let i = self.eval_scalar_self(sel)?;
                                        use std::fmt::Write as _;
                                        let _ = write!(out, "[{}]", i);
                                    }
                                }
                                return Some(Cow::Owned(out));
                            }
                        }
                    }
                    Cow::Borrowed(first)
                } else if let Some(Some(this_h)) = self.this_stack.last() {
                    if let Some((bound, _)) = self
                        .virtual_iface_bindings
                        .get(&(*this_h, first.to_string()))
                    {
                        Cow::Borrowed(bound.as_str())
                    } else {
                        Cow::Borrowed(first)
                    }
                } else {
                    Cow::Borrowed(first)
                };
                // Most probes are ordinary scalar names that are not events.
                // Borrow them; an actual event result becomes owned below.
                if h.path.len() == 1 && h.path[0].selects.is_empty() {
                    return Some(head);
                }
                let mut out = head.into_owned();
                for sel in &h.path[0].selects {
                    let i = self.eval_scalar_self(sel)?;
                    use std::fmt::Write as _;
                    let _ = write!(out, "[{}]", i);
                }
                for seg in &h.path[1..] {
                    out.push('.');
                    out.push_str(&seg.name.name);
                    for sel in &seg.selects {
                        let i = self.eval_scalar_self(sel)?;
                        use std::fmt::Write as _;
                        let _ = write!(out, "[{}]", i);
                    }
                }
                Some(Cow::Owned(out))
            }
            ExprKind::MemberAccess(bx_member_access) => {let (expr, member) = (&bx_member_access.expr, &bx_member_access.member);
                if let ExprKind::Ident(h) = &expr.kind {
                    if h.path.len() == 1 && h.path[0].name.name == "this" {
                        if let Some(Some(this_h)) = self.this_stack.last() {
                            if let Some((bound, _)) = self
                                .virtual_iface_bindings
                                .get(&(*this_h, member.name.clone()))
                            {
                                return Some(Cow::Borrowed(bound.as_str()));
                            }
                        }
                    }
                }
                let mut base = self.hier_expr_to_string(expr)?;
                base.to_mut().push('.');
                base.to_mut().push_str(&member.name);
                Some(base)
            }
            ExprKind::Index { expr, index } => {
                let mut base = self.hier_expr_to_string(expr)?;
                let i = self.eval_scalar_self(index)?;
                use std::fmt::Write as _;
                let _ = write!(base.to_mut(), "[{}]", i);
                Some(base)
            }
            ExprKind::Paren(inner) => self.hier_expr_to_string(inner),
            _ => None,
        }
    }

    /// If `e` is a plain reference to an event variable (optionally with a
    /// constant/variable element select: `ev`, `ev_arr[i]`, `u.ev`, `ua[0].ev`),
    /// return its storage key (`ev` / `ev_arr[3]` / `u.ev`). Detection is by the
    /// declared-events set, so ordinary signals never take this path.
    pub(super) fn event_ref_key(&mut self, e: &Expression) -> Option<String> {
        // §15.5: a selected event is captured at arm time. Only evaluate
        // runtime selectors after the base is known to be an event, so
        // probing an ordinary expression cannot duplicate its side effects.
        if let ExprKind::Index { expr, index } = &e.kind {
            if let Some(base) = self.event_ref_key(expr) {
                let index = self.eval_expr(index).to_i64()?;
                return Some(format!("{base}[{index}]"));
            }
        }
        if let ExprKind::Ident(h) = &e.kind {
            if h.path.last().is_some_and(|p| !p.selects.is_empty()) {
                let mut base = h.clone();
                let selects = std::mem::take(&mut base.path.last_mut()?.selects);
                let base_expr = Expression::new(ExprKind::Ident(Box::new(*base)), e.span);
                if let Some(mut key) = self.event_ref_key(&base_expr) {
                    for select in selects {
                        let index = self.eval_expr(&select).to_i64()?;
                        use std::fmt::Write as _;
                        let _ = write!(key, "[{index}]");
                    }
                    return Some(key);
                }
            }
        }
        self.event_ref_key_static(e)
    }

    /// Read-only classification for sensitivity construction. Runtime
    /// selectors are evaluated only by the process arming the wait.
    pub(super) fn event_ref_key_static(&self, e: &Expression) -> Option<String> {
        let mut e = e;
        while let ExprKind::Paren(inner) = &e.kind {
            e = inner;
        }
        if let ExprKind::Ident(h) = &e.kind
            && h.root.is_none()
            && h.path.len() == 1
            && h.path[0].selects.is_empty()
            && self.is_shadowed_by_non_event_local(&h.path[0].name.name)
        {
            return None;
        }
        // §9.4.2.4: a sequence with formals names its instance, and one of a
        // clocking block is keyed by the block (`cb::s`).
        if !self.module.property_decls.is_empty()
            && let Some(seq) = self.seq_ref(e)
            && self.module.events.contains(seq.key.as_str())
        {
            return Some(seq.key);
        }
        let name = self.hier_expr_to_string(e)?;
        if let Some(key) = self.package_event_key(&name) {
            return Some(key);
        }
        let declared = |key: &str| {
            self.module.events.contains(key)
                || (key.ends_with(']')
                    && key
                        .rfind('[')
                        .is_some_and(|i| self.module.events.contains(&key[..i])))
        };
        // §8/§23.9: in a method of a class declared inside a module, the
        // object's instance declares the event.
        if let Some(scoped) = self.modclass_scoped(&name)
            && declared(&scoped)
        {
            return Some(scoped);
        }
        // §26.3: package subroutines retain their declaration scope even
        // when the calling module declares a same-named event.
        if !self.contested_pkg_vars.is_empty() && self.contested_pkg_vars.contains(name.as_ref()) {
            let lexical = self.lexical_event_name(&name);
            if lexical != name && declared(&lexical) {
                return Some(lexical);
            }
        }
        if declared(&name) {
            return Some(name.into_owned());
        }
        if let Some(rest) = name
            .strip_prefix(self.module.name.as_str())
            .and_then(|rest| rest.strip_prefix('.'))
        {
            if declared(rest) {
                return Some(rest.to_string());
            }
        }
        if let Some(hint) = self.name_resolve_hint.borrow().as_ref() {
            let scoped = format!("{}.{}", hint, name);
            if declared(&scoped) {
                return Some(scoped);
            }
        }
        if self.contested_pkg_vars.contains(name.as_ref())
            && let ExprKind::Ident(h) = &e.kind
        {
            let resolved = self.resolve_hier_name(h);
            if declared(&resolved) {
                return Some(resolved.into_owned());
            }
        }
        let canon = Self::resolve_event_key_ref(&self.event_aliases, name.as_ref());
        if declared(canon) {
            return Some(canon.to_string());
        }
        None
    }

    /// §26.3: package spelling to the package event's actual storage cell.
    pub(super) fn package_event_key(&self, name: &str) -> Option<String> {
        let (pkg, leaf) = name.split_once("::").or_else(|| name.split_once('.'))?;
        if leaf.contains('.') || leaf.contains("::") || !self.module.packages.contains(pkg) {
            return None;
        }
        let qualified = format!("{pkg}::{leaf}");
        if !self.module.events.contains(&qualified)
            || !self.module.pkg_var_decls.contains_key(&qualified)
        {
            return None;
        }
        let key = self
            .pkg_var_storage(pkg, leaf)
            .unwrap_or_else(|| leaf.to_string());
        self.signal_name_to_id
            .contains_key(key.as_str())
            .then_some(key)
    }

    /// §15.5.5 handle-assignment interception for `lhs = rhs` where `lhs`
    /// is an event variable. Returns true when the statement was consumed
    /// as an alias/null re-binding (the caller must then skip the normal
    /// value assignment).
    pub(super) fn try_event_handle_assign(
        &mut self,
        lvalue: &Expression,
        rvalue: &Expression,
    ) -> bool {
        let mut lv = lvalue;
        while let ExprKind::Paren(inner) = &lv.kind {
            lv = inner;
        }
        let mut target_kind: Option<(&'static str, String)> = None;
        if let ExprKind::Ident(h) = &lv.kind
            && h.root.is_none()
            && h.path.len() == 1
            && h.path[0].selects.is_empty()
        {
            let n = h.path[0].name.name.as_str();
            if self.local_event_handle(n).is_some() {
                target_kind = Some(("local", n.to_string()));
            } else if self.is_shadowed_by_non_event_local(n) {
                return false;
            } else if !self.ref_binding_stack.is_empty() && self.ref_bound_event_key(n).is_some() {
                target_kind = Some(("ref", n.to_string()));
            }
        }
        let lkey = if target_kind.is_some() {
            String::new()
        } else {
            let Some(k) = self.event_ref_key(lv) else {
                return false;
            };
            k
        };
        let target = if let Some(canon) = self.event_handle_capture_key(rvalue) {
            canon
        } else {
            // A handle pulled out of a container (`e = q[0]`) or returned
            // from an event-typed call: try decoding an encoded handle first.
            let v = self.eval_expr(rvalue);
            if let Some(canon) = Self::decode_event_handle_value(&v) {
                canon
            } else {
                let sv = v.to_sv_string();
                if !sv.is_empty()
                    && (sv == Self::EVENT_NULL_KEY
                        || sv.starts_with("\u{2}obj")
                        || sv.starts_with("\u{2}inst")
                        || sv.starts_with("\u{3}ev#")
                        || self.module.events.contains(sv.as_str())
                        || self.event_aliases.contains_key(sv.as_str())
                        || self.event_triggered_time.contains_key(sv.as_str()))
                {
                    self.resolve_event_key(&sv)
                } else {
                    return false;
                }
            }
        };
        note_event_trigger();
        match target_kind {
            Some(("local", lname)) => {
                self.try_assign_local_event_handle(&lname, &target);
            }
            Some(("ref", rname)) => {
                self.with_ref_binding_below(&rname, |sim, bound| {
                    sim.assign_event_handle_canon(bound, &target);
                });
            }
            _ => {
                if target == lkey {
                    self.event_aliases.remove(&lkey);
                } else {
                    self.event_aliases.insert(lkey, target);
                }
            }
        }
        true
    }

    pub(super) fn assign_event_handle_canon(&mut self, lvalue: &Expression, target: &str) -> bool {
        let mut lv = lvalue;
        while let ExprKind::Paren(inner) = &lv.kind {
            lv = inner;
        }
        if let ExprKind::Ident(h) = &lv.kind
            && h.root.is_none()
            && h.path.len() == 1
            && h.path[0].selects.is_empty()
        {
            let n = h.path[0].name.name.as_str();
            if self.try_assign_local_event_handle(n, target) {
                note_event_trigger();
                return true;
            }
            if self.is_shadowed_by_non_event_local(n) {
                return false;
            }
            if !self.ref_binding_stack.is_empty() && self.ref_bound_event_key(n).is_some() {
                return self
                    .with_ref_binding_below(n, |sim, bound| {
                        sim.assign_event_handle_canon(bound, target)
                    })
                    .unwrap_or(false);
            }
        }
        if let Some(slot) = self
            .instance_event_slot(lv)
            .filter(|k| self.class_prop_declared_event(k.0, &k.1))
        {
            self.bind_instance_event_canon(slot, target);
            return true;
        }
        let Some(lkey) = self.event_ref_key(lv) else {
            return false;
        };
        note_event_trigger();
        if target == lkey {
            self.event_aliases.remove(&lkey);
        } else {
            self.event_aliases.insert(lkey, target.to_string());
        }
        true
    }

    /// Truth of a `wait` condition. A bare named-event operand (`wait(ev)`) is
    /// true only in the time slot the event was triggered, like
    /// `ev.triggered` (§15.5.3) — the reference simulator waits for each new
    /// trigger. The event's stored value stays set after its first trigger, so
    /// every later `wait(ev)` used to fall straight through.
    pub(super) fn wait_condition_true(&mut self, cond: &Expression) -> bool {
        if matches!(cond.kind, ExprKind::Ident(_))
            && (!self.module.events.is_empty() || !self.event_aliases.is_empty())
        {
            if let Some(t) = self.event_triggered_now(cond) {
                return t;
            }
        }
        self.eval_expr(cond).is_true()
    }

    fn is_canon_event_triggered_at(&self, canon: &str, now: u64) -> bool {
        if canon == Self::EVENT_NULL_KEY {
            return false;
        }
        if let Some(id) = Self::parse_instance_event_obj_id(canon) {
            if id == Self::EVENT_OBJ_NULL_ID {
                return false;
            }
            return self.event_triggered_time.get(canon) == Some(&now)
                || self.event_obj_slots.get(&id).is_some_and(|slots| {
                    slots.iter().any(|s| {
                        self.event_triggered_time
                            .get(Self::instance_event_stamp_key(s).as_str())
                            == Some(&now)
                    })
                });
        }
        if let Some(slot) = Self::parse_instance_event_slot_key(canon) {
            if self.event_obj_ids.get(&slot) == Some(&Self::EVENT_OBJ_NULL_ID) {
                return false;
            }
            return self.event_triggered_time.get(canon) == Some(&now);
        }
        self.event_triggered_time.get(canon) == Some(&now)
    }

    fn instance_slot_triggered_now(&self, k: &(usize, String), now: u64) -> bool {
        match self.event_obj_ids.get(k) {
            Some(&Self::EVENT_OBJ_NULL_ID) => false,
            Some(id) => {
                let obj_key = format!("\u{2}obj{id}");
                self.event_triggered_time.get(obj_key.as_str()) == Some(&now)
                    || self
                        .event_triggered_time
                        .get(Self::instance_event_stamp_key(k).as_str())
                        == Some(&now)
            }
            None => {
                let stamp = Self::instance_event_stamp_key(k);
                if let Some(aliased) = self.event_aliases.get(&stamp) {
                    self.is_canon_event_triggered_at(aliased, now)
                } else {
                    self.event_triggered_time.get(stamp.as_str()) == Some(&now)
                }
            }
        }
    }

    /// §15.5.3 `.triggered` truth for an event reference (aliases chased,
    /// element keys and container-stored string handles included). None if
    /// `e` is not recognizably an event reference.
    pub(super) fn event_triggered_now(&mut self, e: &Expression) -> Option<bool> {
        let now = self.time;
        let mut e = e;
        while let ExprKind::Paren(inner) = &e.kind {
            e = inner;
        }
        if matches!(e.kind, ExprKind::Null) {
            return Some(false);
        }
        // `e.triggered` on a frame-local / formal event handle, or `ref event`.
        if let ExprKind::Ident(h) = &e.kind
            && h.root.is_none()
            && h.path.len() == 1
            && h.path[0].selects.is_empty()
        {
            let n = h.path[0].name.name.as_str();
            if let Some(canon) = self.local_event_handle(n) {
                return Some(self.is_canon_event_triggered_at(&canon, now));
            }
            if self.is_shadowed_by_non_event_local(n) {
                return None;
            }
            if !self.ref_binding_stack.is_empty()
                && let Some(canon) = self.ref_bound_event_key(n)
            {
                return Some(self.is_canon_event_triggered_at(&canon, now));
            }
            if self.module.events.contains(n)
                && self.local_stack.iter().any(|f| f.contains_key(n))
                && !self
                    .signal_name_to_id
                    .contains_key(self.resolve_event_key(n).as_str())
            {
                let k = self.unbacked_event_key(n);
                return Some(self.event_triggered_time.get(k.1.as_str()) == Some(&now));
            }
        }
        // `h.evs[i].triggered` — an element of a class event array.
        if let Some(k) = self.expr_instance_event_elem(e) {
            return Some(self.instance_slot_triggered_now(&k, now));
        }
        // `h.ce.triggered` / `this.ce.triggered` — a per-instance class event.
        if let Some(k) = self.expr_handle_event_field(e) {
            return Some(self.instance_slot_triggered_now(&k, now));
        }
        // A bare `ce.triggered` in a method of its class is `this.ce`, the
        // field `-> ce` stamps; looked up as a module event it never fired.
        if let ExprKind::Ident(h) = &e.kind
            && h.path.len() == 1
            && h.path[0].selects.is_empty()
            && !self
                .local_stack
                .last()
                .is_some_and(|l| l.contains_key(h.path[0].name.name.as_str()))
            && let Some(k) = self.resolve_this_event_field(&h.path[0].name.name)
        {
            return Some(self.instance_slot_triggered_now(&k, now));
        }
        // `ev.triggered` / `C::ev.triggered` on a static class event.
        if let Some(k) = self.static_class_event_key(e) {
            return Some(self.instance_slot_triggered_now(&k, now));
        }
        // §16.13.6: an assertion can read a sequence's end point in the
        // Observed region before its associated named event is fired.
        if self.active_sva_site.is_some()
            && let Some(value) = self.seq_method_read(e, "triggered")
        {
            return Some(value.is_true());
        }
        let mut keys: Vec<String> = Vec::new();
        if let Some(k) = self.event_ref_key(e) {
            keys.push(k);
        } else if let ExprKind::Ident(h) = &e.kind {
            if let Some(seg) = h.path.last() {
                if seg.selects.is_empty() {
                    keys.push(seg.name.name.clone());
                }
            }
            keys.push(self.resolve_hier_name(h).into_owned());
        }
        // Container element (`q[0].triggered`): the element VALUE is the key.
        if let ExprKind::Ident(h) = &e.kind {
            if h.path.len() == 1 && !h.path[0].selects.is_empty() {
                let v = self.eval_expr(e);
                let sv = v.to_sv_string();
                if !sv.is_empty()
                    && (self.module.events.contains(sv.as_str())
                        || self.event_aliases.contains_key(sv.as_str())
                        || self.event_triggered_time.contains_key(sv.as_str()))
                {
                    keys.push(sv);
                }
            }
        }
        if keys.is_empty() {
            return None;
        }
        let mut known_event = false;
        for k in &keys {
            let canon = self.resolve_event_key(k);
            if canon == Self::EVENT_NULL_KEY {
                known_event = true;
                continue;
            }
            if self.is_canon_event_triggered_at(&canon, now) {
                return Some(true);
            }
            if Self::parse_instance_event_obj_id(&canon).is_some()
                || Self::parse_instance_event_slot_key(&canon).is_some()
                || self.module.events.contains(canon.as_str())
                || self.event_triggered_time.contains_key(canon.as_str())
            {
                known_event = true;
            }
        }
        if known_event { Some(false) } else { None }
    }

    /// If `name` (used in `->name` / `@name`) denotes a CLASS-FIELD event
    /// of the current `this`, return the per-instance synchronization key
    /// `(this_handle, field_name)`. Returns `None` when execution is not
    /// inside a class method (`this` unset) or when `name` is not a property
    /// of the current instance — in which case the caller falls back to the
    /// module-scope named-event path (`signal_table`-backed). Per SV §8.16 a
    /// class member name shadows a same-named module signal inside a method,
    /// so the this-relative field wins when present.
    /// §6.21: does a local of the running method (`event e;` in a task)
    /// shadow the class member `name`? Only the method's own frames count,
    /// not its callers'.
    pub(super) fn method_local_shadows(&self, name: &str) -> bool {
        let base = self.method_local_base.last().copied().unwrap_or(0);
        self.local_stack
            .get(base..)
            .is_some_and(|frames| frames.iter().any(|f| f.contains_key(name)))
    }

    pub(super) fn resolve_this_event_field(&self, name: &str) -> Option<(usize, String)> {
        let handle = self.this_stack.last().copied().flatten()?;
        if self.method_local_shadows(name) {
            return None;
        }
        let inst = self.heap.get(handle).and_then(|o| o.as_ref())?;
        if inst.contains_prop(name) && self.class_prop_is_event(handle, name) {
            Some((handle, name.to_string()))
        } else {
            None
        }
    }

    /// §8.9, §15.5: a STATIC class property declared `event` — `ev` inside a
    /// method of its class, or `C::ev` anywhere. It is one object shared by
    /// every instance, so it is keyed like an instance event with handle 0
    /// and the property's static cell name. It has no backing signal: a wait
    /// on it fell through to the NBA-region yield and woke at once.
    pub(super) fn static_class_event_key(&self, e: &Expression) -> Option<(usize, String)> {
        // §8.25 / §15.5: specialized triggers and waits use the same cell.
        if let Some(spec) =
            self.resolve_call_spec_params(Self::extract_call_spec(e), &self.current_spec)
            && let ExprKind::MemberAccess(bx_member_access1) = &e.kind
        {let member = &bx_member_access1.member;
            return self.static_class_event_key_named_spec(&spec.0, &member.name, Some(&spec));
        }
        let (cls, field): (String, &str) = match &e.kind {
            ExprKind::Ident(h) if h.path.iter().all(|s| s.selects.is_empty()) => {
                match h.path.as_slice() {
                    [one] => (
                        self.class_context_stack.last().cloned().flatten()?,
                        one.name.name.as_str(),
                    ),
                    [c, f] => (c.name.name.clone(), f.name.name.as_str()),
                    _ => return None,
                }
            }
            ExprKind::MemberAccess(bx_member_access2) => { let (expr, member) = (&bx_member_access2.expr, &bx_member_access2.member); match &expr.kind {
                ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
                    (h.path[0].name.name.clone(), member.name.as_str())
                }
                _ => return None,
            } },
            _ => return None,
        };
        if self.module.classes.contains_key(&cls) {
            self.static_class_event_key_named(&cls, field)
        } else {
            let Some((base, sig)) = self.resolve_class_scope_prefix(&cls) else {
                return self.handle_static_event_key(&cls, field);
            };
            let spec = sig.map(|sig| (base.clone(), sig));
            self.static_class_event_key_named_spec(&base, field, spec.as_ref())
        }
    }

    /// §8.9: the static event `field` named through the handle variable
    /// `var`, which needs no object: the event of the variable's class.
    fn handle_static_event_key(&self, var: &str, field: &str) -> Option<(usize, String)> {
        if !self.class_member_names().static_or_param.contains(field) {
            return None;
        }
        let (class, spec) = self.declared_class_own_spec(var, None)?;
        self.static_class_event_key_named_spec(&class, field, spec.as_ref())
    }

    pub(super) fn static_class_event_key_named(
        &self,
        cls: &str,
        field: &str,
    ) -> Option<(usize, String)> {
        self.static_class_event_key_named_spec(cls, field, None)
    }

    pub(super) fn static_class_event_key_named_spec(
        &self,
        cls: &str,
        field: &str,
        spec: Option<&(String, String)>,
    ) -> Option<(usize, String)> {
        if !self.class_member_names().static_or_param.contains(field) {
            return None;
        }
        let mut cur = Some(cls.to_string());
        let mut seen: HashSet<String> = HashSet::default();
        while let Some(cn) = cur {
            if !seen.insert(cn.clone()) {
                break;
            }
            let cd = self.module.classes.get(&cn)?;
            if let Some(dt) = cd.property_types.get(field) {
                if !cd.static_properties.contains(field) || !self.class_dt_is_event(&cn, dt) {
                    return None;
                }
                return self.static_prop_key_spec(cls, field, spec).map(|k| (0, k));
            }
            cur = cd.extends.clone();
        }
        None
    }

    /// The static class event a `->` names, from its flattened name
    /// (`ev`, `C::ev`) or its target expression.
    pub(super) fn static_class_event_trigger_key(
        &self,
        name: &str,
        target: Option<&Expression>,
    ) -> Option<(usize, String)> {
        if let Some(k) = target.and_then(|t| self.static_class_event_key(t)) {
            return Some(k);
        }
        match name.rsplit_once("::") {
            Some((c, f)) => self.static_class_event_key_named(c, f).or_else(|| {
                let leaf = c.rsplit("::").next()?;
                self.static_class_event_key_named(leaf, f)
            }),
            None if !name.contains('.') => {
                let cls = self.class_context_stack.last().cloned().flatten()?;
                self.static_class_event_key_named(&cls, name)
            }
            None => None,
        }
    }

    /// Is `field` of the class object `handle` declared `event` (searching
    /// the `extends` chain)? A property with no recorded type is assumed to
    /// be an event, as the callers always have been. A plain variable
    /// (`bit on;`) is NOT: `@on` on it is a value-change wait, never woken
    /// by `->` (see `class_prop_value_change_cond`).
    pub(super) fn class_prop_is_event(&self, handle: usize, field: &str) -> bool {
        let Some(inst) = self.heap.get(handle).and_then(|o| o.as_ref()) else {
            return false;
        };
        let mut cur = Some(inst.class_name.to_string());
        let mut seen: HashSet<String> = HashSet::default();
        while let Some(cn) = cur {
            if !seen.insert(cn.clone()) {
                break;
            }
            let Some(cd) = self.module.classes.get(&cn) else {
                break;
            };
            if let Some(dt) = cd.property_types.get(field) {
                return self.object_prop_is_event(handle, &cn, field, dt);
            }
            cur = cd.extends.clone();
        }
        true
    }

    /// `@prop` / `@(h.prop)` on a NON-event class property (§9.4.2: any
    /// change of the expression value triggers). Returns a condition that
    /// becomes true when the property differs from its value right now, to
    /// be parked as a `wait` — the same wake path `wait(prop)` uses, driven
    /// by ordinary property writes. `None` when the control is anything
    /// else (an event property, a signal, an edge-qualified term, ...).
    pub(super) fn class_prop_value_change_cond(
        &mut self,
        event: &EventControl,
    ) -> Option<Expression> {
        // §13.5.2: `@(x)` on a `ref` formal aliased to a property waits for
        // a change of that property.
        if let Some(ev) = self.ref_event_on_pinned_prop(event) {
            return self.class_prop_value_change_cond(&ev);
        }
        let exprs = if let EventControl::EventExpr(terms) = event
            && terms.len() > 1
        {
            if terms.iter().any(|t| t.edge.is_some() || t.iff.is_some()) {
                return None;
            }
            // Validate all terms before allocating any saved values. Each
            // field needs its own snapshot: a change to a can leave (a | b)
            // unchanged, but must still trigger @(a or b).
            terms
                .iter()
                .map(|term| {
                    self.class_prop_value_change_expr(&EventControl::EventExpr(vec![term.clone()]))
                })
                .collect::<Option<Vec<_>>>()?
        } else {
            vec![self.class_prop_value_change_expr(event)?]
        };
        let mut conds = exprs.into_iter().map(|expr| self.value_change_cond(expr));
        let first = conds.next()?;
        Some(conds.fold(first, |left, right| {
            let span = left.span;
            Expression::new(
                ExprKind::Binary {
                    op: BinaryOp::LogOr,
                    left: Box::new(left),
                    right: Box::new(right),
                },
                span,
            )
        }))
    }

    // A receiver can be null when an always block first arms. Its declared
    // class still identifies the property to sample.
    fn selected_receiver_value_property(&self, e: &Expression) -> bool {
        let (class, field) = match &e.kind {
            ExprKind::MemberAccess(m) => (self.get_expr_type_name(&m.expr), &m.member.name),
            ExprKind::Ident(h) if h.root.is_none() && h.path.len() >= 2 => {
                let receiver = Expression::new(ExprKind::Ident(Box::new(hier_prefix(h))), e.span);
                (self.get_expr_type_name(&receiver), &h.path.last().unwrap().name.name)
            }
            _ => return false,
        };
        class
            .and_then(|class| self.class_property_decl_type(&class, field))
            .is_some_and(|(dt, dims)| dims.is_empty() && !self.is_event_data_type(&dt))
    }

    fn expr_has_non_event_prop(&mut self, expr: &Expression) -> bool {
        match &expr.kind {
            ExprKind::Paren(inner) => self.expr_has_non_event_prop(inner),
            ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
                let fname = &h.path[0].name.name;
                if self.method_local_shadows(fname) {
                    return false;
                }
                self.this_stack
                    .last()
                    .copied()
                    .flatten()
                    .filter(|&h| !self.class_prop_is_event(h, fname))
                    .and_then(|h| self.heap.get(h).and_then(|o| o.as_ref()))
                    .is_some_and(|inst| inst.contains_prop(fname.as_str()))
            }
            ExprKind::Binary { left, right, .. } => {
                self.expr_has_non_event_prop(left) || self.expr_has_non_event_prop(right)
            }
            ExprKind::Unary { operand, .. } => self.expr_has_non_event_prop(operand),
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                self.expr_has_non_event_prop(condition)
                    || self.expr_has_non_event_prop(then_expr)
                    || self.expr_has_non_event_prop(else_expr)
            }
            // §9.4.2, §11.4.12: a concatenation or replication of class
            // properties (`@({a, cfg.p})`) waits for a change of its value
            // like any other expression of them.
            ExprKind::Concatenation(parts) => {
                parts.iter().any(|p| self.expr_has_non_event_prop(p))
             },
            ExprKind::Replication(bx_replication) => {let parts = &bx_replication.exprs;
                parts.iter().any(|p| self.expr_has_non_event_prop(p))
             }
            ExprKind::Call(bx_call) => {let func = &bx_call.func;
                // §9.4.2 (#1717): event control on an object method call
                // (`@(p.get_status())`) or aggregate method (`@(AOR.size())`,
                // `@(stream.size())`) waits for the call's return value to
                // change rather than falling through to a t=0 unblock.
                match &func.kind {
                    ExprKind::MemberAccess(bx_member_access4) => {let recv = &bx_member_access4.expr;
                        self.eval_handle_expr(recv).is_some_and(|h| h != 0)
                            || self.expr_assoc_name(recv).is_some()
                            || matches!(&recv.kind, ExprKind::Ident(h) if {
                                let nm = self.resolve_hier_name(h);
                                self.module.dynamic_arrays.contains(&*nm)
                                    || self.module.queue_vars.contains(&*nm)
                                    || self.is_associative_array(&nm)
                                    || self.dyn_name_lookup(&nm).is_some()
                            })
                    }
                    ExprKind::Ident(h) if h.path.len() >= 2 => {
                        let recv = Self::hier_receiver_expr(h, func.span);
                        self.eval_handle_expr(&recv).is_some_and(|hd| hd != 0)
                            || self.expr_assoc_name(&recv).is_some()
                            || matches!(&recv.kind, ExprKind::Ident(rh) if {
                                let nm = self.resolve_hier_name(rh);
                                self.module.dynamic_arrays.contains(&*nm)
                                    || self.module.queue_vars.contains(&*nm)
                                    || self.is_associative_array(&nm)
                                    || self.dyn_name_lookup(&nm).is_some()
                            })
                    }
                    _ => false,
                }
            }
            ExprKind::SystemCall(bx_system_call) if bx_system_call.name == "$bits" => {let (_name, args) = (&bx_system_call.name, &bx_system_call.args);
                // §9.4.2 (#1717): `@($bits(stream))` on a dynamic array/queue
                // or class property waits for `$bits(...)` to change.
                args.iter().any(|a| {
                    self.expr_has_non_event_prop(a)
                        || self.expr_assoc_name(a).is_some()
                        || matches!(&a.kind, ExprKind::Ident(h) if {
                            let nm = self.resolve_hier_name(h);
                            self.module.dynamic_arrays.contains(&*nm)
                                || self.module.queue_vars.contains(&*nm)
                                || self.is_associative_array(&nm)
                                || self.dyn_name_lookup(&nm).is_some()
                        })
                })
            }
            _ => {
                self.selected_receiver_value_property(expr)
                    || self.expr_handle_prop_any(expr)
                        .is_some_and(|(h, f)| !self.class_prop_is_event(h, &f))
                    || (self.chain_rooted_at_handle(expr)
                        && !self.chain_may_name_vif(expr)
                        && self
                            .expr_instance_prop_field_general(expr)
                            .is_some_and(|(h, f)| !self.class_prop_is_event(h, &f)))
            }
        }
    }

    /// `event_reads_class_state` of an expression that is no reference to an
    /// event, whose trigger is waited for and not its value (§15.5.2).
    fn event_reads_class_value(&mut self, expr: &Expression) -> bool {
        let leaf = match &expr.kind {
            ExprKind::MemberAccess(m) => Some(m.member.name.as_str()),
            ExprKind::Ident(h) => h.path.last().map(|s| s.name.name.as_str()),
            _ => None,
        };
        if self.event_is_class_scoped_static(expr) {
            return self.static_class_event_key(expr).is_none();
        }
        !leaf.is_some_and(|n| n == "triggered" || self.class_event_names().contains(n))
            && self.event_reads_class_state(expr)
    }

    fn class_prop_value_change_expr(&mut self, event: &EventControl) -> Option<Expression> {
        let expr = Self::event_control_single_expr(event)?;
        if !self.expr_has_non_event_prop(&expr) && !self.event_reads_class_value(&expr) {
            return None;
        }
        Some(expr)
    }

    /// `@(vif)` / `@(vifs[i])` / `@(cfg.vif)`: an event control on a
    /// virtual-interface VARIABLE, not on a member of the interface. §9.4.2
    /// makes it a wait for a change of the operand's value, and §25.9 makes
    /// that value the instance the variable refers to, so the wait resumes
    /// when the variable is assigned a different instance (or null). Such an
    /// operand has no signal: a bare property read back a constant, so the
    /// wait never resumed, and an element (`@(vifs[0])`) armed on nothing and
    /// returned at once, spinning its loop at one time step. `None` for an
    /// edge or `iff` term, or any term that is not such a variable.
    pub(super) fn vif_value_change_cond(&mut self, event: &EventControl) -> Option<Expression> {
        let EventControl::EventExpr(terms) = event else {
            return None;
        };
        if self.module.interfaces.is_empty()
            || terms
                .iter()
                .any(|t| t.edge.is_some() || t.iff.is_some() || !self.vif_handle_term(&t.expr))
        {
            return None;
        }
        let mut conds = Vec::with_capacity(terms.len());
        for t in terms {
            conds.push(self.value_change_cond(Self::vif_value_expr(t.expr.clone())));
        }
        let mut conds = conds.into_iter();
        let first = conds.next()?;
        Some(conds.fold(first, |left, right| {
            let span = left.span;
            Expression::new(
                ExprKind::Binary {
                    op: BinaryOp::LogOr,
                    left: Box::new(left),
                    right: Box::new(right),
                },
                span,
            )
        }))
    }

    /// Is `e` a declared virtual-interface variable — a bare name, a
    /// property reached through handles, or an element of a collection of
    /// them — rather than a member of the interface it refers to?
    fn vif_handle_term(&self, e: &Expression) -> bool {
        let mut e = e;
        while let ExprKind::Paren(inner) = &e.kind {
            e = inner;
        }
        let mut base = e;
        while let ExprKind::Index { expr, .. } = &base.kind {
            base = expr;
        }
        let name = match &base.kind {
            ExprKind::Ident(h) if h.root.is_none() => match h.path.last() {
                Some(s) => s.name.name.as_str(),
                None => return false,
            },
            ExprKind::MemberAccess(bx_member_access5) => { let member = &bx_member_access5.member; member.name.as_str() },
            _ => return false,
        };
        if !self.vif_name_possible(name) && !self.vif_tokens_stored {
            return false;
        }
        self.vif_operand(e).is_some() || self.vif_recv_target(e).is_some()
    }

    /// `$__xz_vif_value(e)`.
    fn vif_value_expr(e: Expression) -> Expression {
        let span = e.span;
        Expression::new(
            ExprKind::SystemCall(Box::new(SystemCallData {
                name: VIF_VALUE_MARKER.to_string(),
                args: vec![e],
            })),
            span,
        )
    }

    /// The `$__xz_vif_value` of `e` (see [`VIF_VALUE_MARKER`]).
    pub(super) fn vif_handle_value(&self, e: &Expression) -> u64 {
        let bound = match self.vif_operand(e) {
            Some(b) => b,
            None => self.vif_recv_target(e).map(|(b, _)| b),
        };
        bound.map_or(0, |b| Self::iface_handle_token(&b))
    }

    /// `@(posedge prop)` / `@(negedge prop)` / `@(edge prop)` where the term is
    /// a NON-signal operand — a class property, a static, or a procedural
    /// local. §9.4.2 makes the wait edge-sensitive on the operand's value, but
    /// such an operand has no signal id to arm, so `event_to_sens` produced a
    /// sensitivity that resolved to nothing and the wait degenerated to a
    /// same-time yield: it returned in the current time step (or after the NBA
    /// region) instead of blocking, so a handshake task waiting on its own
    /// flag-class-property spun for the whole run. Arm the value instead: a
    /// snapshot plus an edge-aware condition, parked on the ordinary
    /// value-change wake path. `None` when the control has no edge, more than
    /// one term, an `iff`, an `event` operand, or still names a real signal
    /// (those keep the signal-sensitivity path).
    pub(super) fn class_prop_edge_cond(&mut self, event: &EventControl) -> Option<Expression> {
        // §13.5.2: `@(posedge x)` on a formal aliased to a property.
        if let Some(ev) = self.ref_event_on_pinned_prop(event) {
            return self.class_prop_edge_cond(&ev);
        }
        let EventControl::EventExpr(terms) = event else {
            return None;
        };
        // A plain value change of one operand (`@x`, no edge, no `iff`) keeps
        // `class_prop_value_change_cond` or the signal path.
        let plain = terms.iter().all(|t| t.edge.is_none() && t.iff.is_none());
        if plain && terms.len() == 1 {
            return None;
        }
        // §9.4.2: validate every term of an `or` list before arming any
        // snapshot. A list of real signals keeps the signal-sensitivity path.
        let mut props = 0;
        for t in terms {
            if self.edge_wait_operand(&t.expr) {
                props += 1;
            }
        }
        if props == 0 || (plain && props == terms.len()) {
            return None;
        }
        // A list MIXING such operands with signals (`@(posedge clk or posedge
        // h.rst)`) is one wait on all of them: a signal term is armed by its
        // value like the rest, which is only sound for a plain variable or
        // net — not an event, a clocking block or a cell placeholder.
        if props < terms.len() {
            for t in terms {
                if !self.edge_wait_operand(&t.expr) && !self.plain_signal_term(t) {
                    return None;
                }
            }
        }
        let mut conds = Vec::with_capacity(terms.len());
        for t in terms {
            let code = match t.edge {
                Some(Edge::Posedge) => 1,
                Some(Edge::Negedge) => 2,
                Some(Edge::Edge) => 3,
                None => 0,
            };
            conds.push(self.edge_value_change_cond(t.expr.clone(), code, t.iff.clone()));
        }
        let mut conds = conds.into_iter();
        let first = conds.next()?;
        Some(conds.fold(first, |left, right| {
            let span = left.span;
            Expression::new(
                ExprKind::Binary {
                    op: BinaryOp::LogOr,
                    left: Box::new(left),
                    right: Box::new(right),
                },
                span,
            )
        }))
    }

    /// Is the event term `t` a plain signal operand whose value the
    /// condition-waiter machinery can sample?
    fn plain_signal_term(&self, t: &crate::ast::stmt::EventExpr) -> bool {
        let ev = EventControl::EventExpr(vec![t.clone()]);
        if self.is_clocking_event(&ev) {
            return false;
        }
        let sens = self.event_to_sens(&ev);
        !sens.is_empty()
            && sens.iter().all(|s| {
                s.value_of.is_none()
                    && self.signal_name_to_id.contains_key(s.signal_name.as_str())
                    && !self.module.events.contains(s.signal_name.as_str())
            })
    }

    /// A term usable as an edge-sensitive value-change wait: something with no
    /// backing signal that the condition-waiter machinery can re-evaluate — a
    /// property of `this` or of a class handle, a static member, or a local of
    /// the running method.
    fn edge_wait_operand(&mut self, e: &Expression) -> bool {
        // Fast path for the common `@(posedge clk)` of a module process: a
        // bare signal name outside any class context and not shadowed by a
        // procedural local keeps the signal path.
        if let ExprKind::Ident(h) = &e.kind
            && h.root.is_none()
            && h.path.len() == 1
            && h.path[0].selects.is_empty()
            && self.this_stack.last().copied().flatten().is_none()
            && self
                .signal_name_to_id
                .contains_key(h.path[0].name.name.as_str())
            && !self
                .local_stack
                .iter()
                .any(|f| f.contains_key(h.path[0].name.name.as_str()))
        {
            return false;
        }
        if self.selected_receiver_value_property(e) || self.event_reads_class_value(e) {
            return true;
        }
        if let Some((h, f)) = self.expr_handle_prop_any(e) {
            return !self.class_prop_is_event(h, &f);
        }
        // §9.4.2/§11.5.1: an edge on a SELECT of such an operand
        // (`@(posedge bus[1])`) is detected on the selected value. The
        // select-free name tiers below never matched it, so it fell to the
        // signal path, armed on nothing and returned at once.
        match &e.kind {
            ExprKind::Paren(inner) => return self.edge_wait_operand(inner),
            ExprKind::Binary { left, right, .. } => {
                return self.edge_wait_operand(left) || self.edge_wait_operand(right);
            }
            ExprKind::Unary { operand, .. } => return self.edge_wait_operand(operand),
            // §9.4.2: an edge of a concatenation is the edge of its LSB.
            ExprKind::Concatenation(parts) => {
                return parts.iter().any(|p| self.edge_wait_operand(p));
             },
            ExprKind::Replication(bx_replication1) => {let parts = &bx_replication1.exprs;
                return parts.iter().any(|p| self.edge_wait_operand(p));
             }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                return self.edge_wait_operand(condition)
                    || self.edge_wait_operand(then_expr)
                    || self.edge_wait_operand(else_expr);
            }
            ExprKind::Index { expr: base, .. } => {
                return self.edge_select_base(base);
             },
            ExprKind::RangeSelect(bx_range_select) => {let base = &bx_range_select.expr;
                return self.edge_select_base(base);
             }
            ExprKind::Ident(h)
                if h.root.is_none() && h.path.len() == 1 && !h.path[0].selects.is_empty() =>
            {
                return self.class_operand_name(&h.path[0].name.name);
            }
            _ => {}
        }
        // A property reached through a selected or nested receiver
        // (`@(posedge subs[1].clk)`, `@(posedge b.sub.clk)`): the receiver is
        // evaluated now, as §9.4.2 samples the event expression when the wait
        // executes. Only a chain rooted at a class handle qualifies; one
        // through a virtual interface keeps the signal path (§25.9).
        if self.chain_rooted_at_handle(e)
            && !self.chain_may_name_vif(e)
            && let Some((h, f)) = self.expr_instance_prop_field_general(e)
        {
            return !self.class_prop_is_event(h, &f);
        }
        // `h.STATIC` — the receiver is a class handle, but a static property
        // lives in the class's shared cell, not in the instance's property
        // map, so the instance branch above misses it.
        let dotted = match &e.kind {
            ExprKind::MemberAccess(bx_member_access6) => { let (expr, member) = (&bx_member_access6.expr, &bx_member_access6.member); match &expr.kind {
                ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
                    Some((h.path[0].name.name.clone(), member.name.clone()))
                }
                _ => None,
            } },
            ExprKind::Ident(h)
                if h.path.len() == 2 && h.path.iter().all(|s| s.selects.is_empty()) =>
            {
                Some((h.path[0].name.name.clone(), h.path[1].name.name.clone()))
            }
            _ => None,
        };
        if let Some((recv, field)) = dotted
            && self.eval_ident_handle(&recv).is_some()
            && self.class_member_names().static_or_param.contains(&field)
        {
            return true;
        }
        let name = match &e.kind {
            ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
                h.path[0].name.name.clone()
            }
            _ => return false,
        };
        // Only a name with no signal id behind it: a real signal keeps the
        // edge-triggered waiter (which also honours `iff`, clocking and the
        // NBA-region handoff that `uvm_wait_for_nba_region` relies on). A
        // procedural variable lives in `signals` without an id — that is the
        // shape this fallback is for.
        if self.signal_name_to_id.contains_key(name.as_str())
            || self.resolve_sens_name_via_handles(name.as_str()).is_some()
        {
            return false;
        }
        // A procedural local of the running subroutine or block. The frame
        // stack is scanned as a whole: a `fork ... join_none` body carries its
        // own frames, and `method_local_base` only marks METHOD frames.
        if self
            .local_stack
            .iter()
            .any(|f| f.contains_key(name.as_str()))
        {
            return true;
        }
        // A bare name of a property of `this`, a static member, or a plain
        // block-scope variable held in the value store with no signal id.
        self.this_stack
            .last()
            .copied()
            .flatten()
            .and_then(|h| self.heap.get(h).and_then(|o| o.as_ref()))
            .is_some_and(|inst| inst.contains_prop(name.as_str()))
            || self.class_member_names().static_or_param.contains(&name)
            || self.sig_contains_key(name.as_str())
    }

    /// The operand of a select in an edge wait (`bus` of `bus[1]`, `subs[1].v`
    /// of `subs[1].v[3:0]`): a class property, static or procedural local —
    /// never a module signal or memory, whose selects `event_to_sens` arms.
    fn edge_select_base(&mut self, base: &Expression) -> bool {
        match &base.kind {
            ExprKind::Paren(inner) => self.edge_select_base(inner),
            ExprKind::Index { expr, .. } => {
                self.edge_select_base(expr)
             },
            ExprKind::RangeSelect(bx_range_select1) => {let expr = &bx_range_select1.expr;
                self.edge_select_base(expr)
             }
            ExprKind::Ident(h) if h.root.is_none() && h.path.len() == 1 => {
                self.class_operand_name(&h.path[0].name.name)
            }
            ExprKind::This => false,
            _ => self.edge_wait_operand(base),
        }
    }

    /// Does the bare `name` denote a procedural local, a property of `this`
    /// or a static class member, with no signal behind it?
    fn class_operand_name(&self, name: &str) -> bool {
        if self.local_stack.iter().any(|f| f.contains_key(name)) {
            return true;
        }
        if self.signal_name_to_id.contains_key(name) {
            return false;
        }
        self.this_stack
            .last()
            .copied()
            .flatten()
            .and_then(|h| self.heap.get(h).and_then(|o| o.as_ref()))
            .is_some_and(|inst| inst.contains_prop(name))
            || self
                .class_context_stack
                .last()
                .and_then(|c| c.as_deref())
                .is_some_and(|c| self.static_prop_key(c, name).is_some())
    }

    /// Is `e` a member chain (`a.b`, `a[i].b`, `this.a[i].b`) whose root is
    /// `this` or a name holding a class handle, with a select or more than
    /// one hop below it — the shapes only `expr_instance_prop_field_general`
    /// resolves?
    fn chain_rooted_at_handle(&self, e: &Expression) -> bool {
        // `this`, a handle, or a property / local holding a collection of
        // handles (`subs` of `subs[1].clk`).
        let root_ok = |me: &Self, n: &str| {
            n == "this"
                || n == "super"
                || me.class_operand_name(n)
                || me.eval_ident_handle(n).is_some_and(|h| h != 0)
        };
        match &e.kind {
            ExprKind::Ident(h) => {
                h.root.is_none()
                    && h.path.len() >= 2
                    && (h.path.len() > 2 || !h.path[0].selects.is_empty())
                    && h.path.last().is_some_and(|s| s.selects.is_empty())
                    && h.path[1..h.path.len() - 1]
                        .iter()
                        .all(|s| s.selects.len() <= 1)
                    && root_ok(self, &h.path[0].name.name)
            }
            ExprKind::MemberAccess(bx_member_access7) => {let expr = &bx_member_access7.expr;
                let mut cur = expr.as_ref();
                let mut nested = false;
                loop {
                    match &cur.kind {
                        ExprKind::MemberAccess(bx_member_access8) => {let expr = &bx_member_access8.expr;
                            nested = true;
                            cur = expr;
                         },
            ExprKind::Index { expr, .. } => {
                            nested = true;
                            cur = expr;
                         }
                        ExprKind::Paren(inner) => cur = inner,
                        ExprKind::This => return nested,
                        ExprKind::Ident(h) => {
                            return (nested || h.path.len() > 1 || !h.path[0].selects.is_empty())
                                && h.root.is_none()
                                && root_ok(self, &h.path[0].name.name);
                        }
                        _ => return false,
                    }
                }
            }
            _ => false,
        }
    }

    /// Sample a scalar class property in an event expression. A listener
    /// can be armed before the handle's initial assignment runs.
    pub(super) fn event_sample_value(&mut self, expr: &Expression) -> Value {
        if self.module.classes.is_empty() {
            return self.eval_expr(expr);
        }
        let member = match &expr.kind {
            ExprKind::MemberAccess(access)
                if matches!(&access.expr.kind, ExprKind::Ident(h)
                    if h.path.len() == 1 && h.path[0].selects.is_empty()) =>
            {
                Some(((*access.expr).clone(), access.member.name.as_str()))
            }
            ExprKind::Ident(h)
                if h.path.len() == 2 && h.path.iter().all(|segment| segment.selects.is_empty()) =>
            {
                let base = super::signal_map::hier_prefix(h);
                Some((
                    Expression::new(ExprKind::Ident(Box::new(base)), expr.span),
                    h.path[1].name.name.as_str(),
                ))
            }
            _ => None,
        };
        if let Some((base, property)) = member
            && let Some(class) = self.get_expr_type_name(&base)
            && let Some((ty, dims)) = self.class_property_decl_type(&class, property)
            && dims.is_empty()
            && !self.member_is_static_prop(&class, property)
            && self.eval_handle_expr(&base).is_none_or(|handle| handle == 0)
        {
            let mut value = Value::all_x(self.resolve_type_width_in_process_scope(&ty));
            value.is_signed = self.type_is_signed_concrete(&ty);
            return value;
        }
        self.eval_expr(expr)
    }

    /// Arm `expr` and return the condition that becomes true on the `code`
    /// transition (1 = posedge, 2 = negedge, 3 = any edge, 0 = any change)
    /// while the optional `iff` guard holds.
    fn edge_value_change_cond(
        &mut self,
        expr: Expression,
        code: u64,
        iff: Option<Expression>,
    ) -> Expression {
        let val = self.event_sample_value(&expr);
        let idx = self.vc_saved_next;
        self.vc_saved_next += 1;
        self.vc_saved.insert(idx, (self.current_pid, val));
        let span = expr.span;
        let num = |v: u64| {
            Expression::new(
                ExprKind::Number(Box::new(NumberLiteral::Integer {
                    size: None,
                    signed: false,
                    base: NumberBase::Decimal,
                    value: v.to_string(),
                    cached_val: crate::ast::cache::LiteralCache::new(None),
                })),
                span,
            )
        };
        Expression::new(
            ExprKind::SystemCall(Box::new(SystemCallData {
                name: VC_EDGE_MARKER.to_string(),
                args: {
                    let mut a = vec![num(idx), expr, num(code)];
                    a.extend(iff);
                    a
                },
            })),
            span,
        )
    }

    pub(super) fn value_change_cond(&mut self, expr: Expression) -> Expression {
        // §25.9: a virtual-interface variable's value is the instance it
        // refers to (`@(cfg.vif)`), which its plain read does not carry.
        let expr = if !self.module.interfaces.is_empty()
            && !matches!(&expr.kind, ExprKind::SystemCall(__z) if matches!(&**__z, SystemCallData { name, .. } if name == VIF_VALUE_MARKER))
            && self.vif_handle_term(&expr)
        {
            Self::vif_value_expr(expr)
        } else {
            expr
        };
        let val = self.event_sample_value(&expr);
        let idx = self.vc_saved_next;
        self.vc_saved_next += 1;
        self.vc_saved.insert(idx, (self.current_pid, val));
        let span = expr.span;
        Expression::new(
            ExprKind::SystemCall(Box::new(SystemCallData {
                name: VC_CHANGED_MARKER.to_string(),
                args: vec![
                    Expression::new(
                        ExprKind::Number(Box::new(NumberLiteral::Integer {
                            size: None,
                            signed: false,
                            base: NumberBase::Decimal,
                            value: idx.to_string(),
                            cached_val: crate::ast::cache::LiteralCache::new(None),
                        })),
                        span,
                    ),
                    expr,
                ],
            })),
            span,
        )
    }

    /// Drop the armed value of a resumed value-change wait.
    pub(super) fn vc_release(&mut self, cond: &Expression) {
        if let ExprKind::Binary {
            op: BinaryOp::LogOr,
            left,
            right,
        } = &cond.kind
        {
            // Release even snapshots skipped by short-circuit evaluation.
            self.vc_release(left);
            self.vc_release(right);
        }
        if let ExprKind::SystemCall(bx_system_call1) = &cond.kind {let (name, args) = (&bx_system_call1.name, &bx_system_call1.args);
            if name == VC_CHANGED_MARKER || name == VC_EDGE_MARKER {
                if let Some(ExprKind::Number(n)) = args.first().map(|a| &a.kind)
                    && let NumberLiteral::Integer { value, .. } = &**n
                {
                    if let Ok(idx) = value.parse::<u64>() {
                        self.vc_saved.remove(&idx);
                    }
                }
            }
        }
    }

    /// §9.6.2/§9.7: canceled processes cannot resume their captured waits.
    pub(super) fn vc_cancel_process(&mut self, pid: usize) {
        self.vc_saved.retain(|_, (owner, _)| *owner != pid);
        // Same-slot clocking waits are parked outside event_waiters until
        // Reactive. Every kill/disable path must purge these waits too.
        self.deferred_clocking_conts.retain(|(p, _)| *p != pid);
        self.deferred_clocking_guarded.retain(|(w, _)| w.pid != pid);
        // Every kill site passes here: a process killed while suspended in
        // an imported task unwinds it by the §35.9 disable protocol.
        if !self.dpi_tasks.is_empty() {
            self.dpi_task_killed(pid);
        }
    }

    /// The Wait statement a value-change waiter resumes into.
    pub(super) fn vc_wait_stmt(
        cond: Expression,
        body: &Statement,
        span: crate::ast::Span,
    ) -> Statement {
        Statement::new(
            StatementKind::Wait {
                condition: cond,
                stmt: Box::new(body.clone()),
            },
            span,
        )
    }

    /// Extract the field name from an `@name` event control, whether it
    /// parsed as a bare `Identifier` (`@ev`) or a `HierIdentifier`
    /// (`@this.ev`, which the elaborator rewrites a class-method `@ev` into).
    /// Returns the leaf name when the control targets a single unqualified
    /// name, else `None` (multi-segment paths, event expressions, `*`).
    pub(super) fn event_control_field_name(&self, event: &EventControl) -> Option<String> {
        if let EventControl::Identifier(id) = event {
            return Some(id.name.clone());
        }
        let expr = Self::event_control_single_expr(event)?;
        if let ExprKind::Ident(h) = &expr.kind {
            if h.path.len() == 1 && h.path[0].selects.is_empty() {
                return Some(h.path[0].name.name.clone());
            }
        }
        None
    }

    /// The identity key of an event-valued operand, for `==`/`!=`/`===`/`!==` (§15.5.4):
    /// the alias-resolved storage key of a declared event, or the null key for
    /// a `null` literal. `None` when the operand is not an event, so ordinary
    /// comparisons are untouched.
    pub(super) fn event_operand_key(&mut self, e: &Expression) -> Option<String> {
        let mut e = e;
        while let ExprKind::Paren(inner) = &e.kind {
            e = inner;
        }
        if matches!(e.kind, ExprKind::Null) {
            return Some(Self::EVENT_NULL_KEY.to_string());
        }
        if let ExprKind::Ident(h) = &e.kind
            && h.root.is_none()
            && h.path.len() == 1
            && h.path[0].selects.is_empty()
        {
            let n = h.path[0].name.name.as_str();
            if let Some(canon) = self.local_event_handle(n) {
                return Some(canon);
            }
            if self.is_shadowed_by_non_event_local(n) {
                return None;
            }
            if !self.ref_binding_stack.is_empty()
                && let Some(canon) = self.ref_bound_event_key(n)
            {
                return Some(canon);
            }
        }
        if let Some(k) = self.event_ref_key(e) {
            return Some(self.resolve_event_key(&k));
        }
        self.class_event_operand_key(e)
    }

    pub(super) fn event_handle_capture_key(&mut self, e: &Expression) -> Option<String> {
        let mut e = e;
        while let ExprKind::Paren(inner) = &e.kind {
            e = inner;
        }
        let canon = match self.event_operand_key(e) {
            Some(c) => c,
            None => {
                if let ExprKind::Call(bx_call1) = &e.kind
                    && self
                        .call_return_type(&bx_call1.func)
                        .is_some_and(|dt| self.is_event_data_type(&dt))
                {let _func = &bx_call1.func;
                    let v = self.eval_expr(e);
                    if let Some(c) = Self::decode_event_handle_value(&v) {
                        return Some(c);
                    }
                }
                return None;
            }
        };
        if let Some(slot) = Self::parse_instance_event_slot_key(&canon) {
            let id = match self.event_obj_ids.get(&slot).copied() {
                Some(Self::EVENT_OBJ_NULL_ID) => return Some(Self::EVENT_NULL_KEY.to_string()),
                Some(id) => id,
                None => {
                    let id = self.fresh_event_obj_id();
                    self.event_obj_ids.insert(slot.clone(), id);
                    self.event_obj_slots.entry(id).or_default().push(slot);
                    id
                }
            };
            return Some(format!("\u{2}obj{id}"));
        }
        Some(canon)
    }

    pub(super) fn event_bool_value(&mut self, e: &Expression) -> Option<Value> {
        let mut cur = e;
        while let ExprKind::Paren(inner) = &cur.kind {
            cur = inner;
        }
        if matches!(cur.kind, ExprKind::Null) {
            return None;
        }
        if let ExprKind::Index { expr, .. } = &cur.kind {
            if let ExprKind::Ident(h) = &expr.kind
                && h.path.len() == 1
            {
                let n = h.path[0].name.name.as_str();
                if self.module.queue_vars.contains(n)
                    || self.module.dynamic_arrays.contains(n)
                    || self.module.associative_arrays.contains_key(n)
                {
                    return None;
                }
            }
        } else if let ExprKind::Ident(h) = &cur.kind
            && h.path.len() == 1
            && !h.path[0].selects.is_empty()
        {
            let n = h.path[0].name.name.as_str();
            if self.module.queue_vars.contains(n)
                || self.module.dynamic_arrays.contains(n)
                || self.module.associative_arrays.contains_key(n)
            {
                return None;
            }
        }
        let canon = self.event_operand_key(cur)?;
        Some(if canon == Self::EVENT_NULL_KEY {
            Value::zero(1)
        } else {
            Value::ones(1)
        })
    }

    /// §15.5.5: the identity key of the class event in slot `k`: the null key
    /// once the property holds `null`, else the event object the slot holds, or
    /// the slot itself while it has never shared one.
    fn class_event_canon(&self, k: &(usize, String)) -> String {
        match self.event_obj_ids.get(k).copied() {
            Some(Self::EVENT_OBJ_NULL_ID) => Self::EVENT_NULL_KEY.to_string(),
            Some(id) => format!("\u{2}obj{id}"),
            None => {
                let stamp = Self::instance_event_stamp_key(k);
                self.event_aliases.get(&stamp).cloned().unwrap_or(stamp)
            }
        }
    }

    /// `class_event_canon` of the class-property event that `e` names.
    fn class_event_operand_key(&mut self, e: &Expression) -> Option<String> {
        if let Some(k) = self.expr_instance_event_elem(e) {
            return Some(self.class_event_canon(&k));
        }
        let leaf = match &e.kind {
            ExprKind::Ident(h) => h
                .path
                .last()
                .filter(|s| s.selects.is_empty())?
                .name
                .name
                .as_str(),
            ExprKind::MemberAccess(bx_member_access9) => { let member = &bx_member_access9.member; member.name.as_str() },
            _ => return None,
        };
        let mut root = e;
        while let ExprKind::MemberAccess(bx_member_access10) = &root.kind {let expr = &bx_member_access10.expr;
            root = expr;
        }
        if !self.class_event_names().contains(leaf)
            || !(matches!(root.kind, ExprKind::This) || Self::cond_expr_is_effect_free(e, false))
        {
            return None;
        }
        let k = self
            .instance_event_slot(e)
            .filter(|k| self.class_prop_declared_event(k.0, &k.1))?;
        Some(self.class_event_canon(&k))
    }

    /// `.triggered` stamp key for a per-instance class event. Instance events
    /// have no backing signal (the handle is dynamic), so they cannot use the
    /// name-keyed signal path; this gives them a distinct key in the same
    /// `event_triggered_time` table. The `\x02` prefix cannot collide with a
    /// user identifier.
    pub(super) fn instance_event_stamp_key(key: &(usize, String)) -> String {
        format!("\u{2}inst{}#{}", key.0, key.1)
    }

    /// §15.5 an event that is a CLASS PROPERTY reached through a handle:
    /// `h.ce`, `this.ce`, or a dotted name the `->` parser flattened. Returns
    /// the per-instance `(handle, field)` identity. `resolve_this_event_field`
    /// only covers a BARE field name on `this`, so `@(h.ce)` and `-> h.ce`
    /// from outside the class had no identity at all — the waiter fell into
    /// the delta-yield and woke at t=0, and the trigger fired a name nothing
    /// was listening to.
    /// Resolve a dotted sensitivity NAME through class-handle and
    /// virtual-interface hops to a concrete signal name, at WAIT time.
    /// `this.drv.bus.clk_i`: `this` -> live handle; `.drv` -> property
    /// handle; `.bus` -> `virtual_iface_bindings` -> bound instance name;
    /// the remaining tail joins that instance path. Snitch-style class
    /// drivers block on exactly this shape (`@(posedge this.drv.bus.clk_i)`),
    /// and without runtime resolution the waiter fell into the
    /// "not a real signal" same-time yield — a time-0 livelock.
    pub(super) fn resolve_sens_name_via_handles(&self, dotted: &str) -> Option<String> {
        if !dotted.contains('.') {
            return None;
        }
        let segs: Vec<&str> = dotted.split('.').collect();
        let mut i;
        let mut handle: usize = if segs[0] == "this" || segs[0] == "super" {
            i = 1;
            self.this_stack.last().copied().flatten()?
        } else if let Some(h) = self.eval_ident_handle(segs[0]) {
            i = 1;
            h
        } else if self.this_stack.last().copied().flatten().is_some() {
            // Class-scope shorthand: `bus.clk_i` inside a method is
            // `this.bus.clk_i` (§8.11) — the driver classes' own
            // `@(posedge bus.clk_i)` waits are exactly this shape.
            i = 0;
            self.this_stack.last().copied().flatten()?
        } else {
            return None;
        };
        while i < segs.len() {
            let cn = self
                .heap
                .get(handle)
                .and_then(|o| o.as_ref())
                .map(|o| o.class_name.to_string())?;
            // Own or inherited (§8.13), instance or static.
            if self.class_vif_decl(&cn, segs[i]).is_some() {
                let (bound, _) = self.vif_prop_target(&cn, handle, segs[i])?;
                let rest = segs[i + 1..].join(".");
                if rest.is_empty() {
                    return None;
                }
                let target = format!("{bound}.{rest}");
                return self
                    .signal_name_to_id
                    .contains_key(target.as_str())
                    .then_some(target);
            }
            let v = self
                .heap
                .get(handle)
                .and_then(|o| o.as_ref())?
                .read_prop(segs[i])?
                .clone();
            let h2 = v.to_u64()? as usize;
            if h2 == 0 || self.heap.get(h2).and_then(|o| o.as_ref()).is_none() {
                return None;
            }
            handle = h2;
            i += 1;
        }
        None
    }

    pub(super) fn resolve_handle_event_field(&mut self, dotted: &str) -> Option<(usize, String)> {
        let (h, f) = self.resolve_handle_prop_any(dotted)?;
        if self.class_prop_is_event(h, &f) {
            Some((h, f))
        } else {
            None
        }
    }

    /// `recv.field` -> `(handle, field)` for ANY property (event or not).
    pub(super) fn resolve_handle_prop_any(&mut self, dotted: &str) -> Option<(usize, String)> {
        let (recv, field) = dotted.rsplit_once('.')?;
        if recv.contains('.') {
            return None; // deeper chains are not modelled
        }
        let handle = if recv == "this" || recv == "super" {
            self.this_stack.last().copied().flatten()?
        } else {
            self.eval_ident_handle(recv)?
        };
        let inst = self.heap.get(handle).and_then(|o| o.as_ref())?;
        if inst.contains_prop(field) {
            Some((handle, field.to_string()))
        } else {
            None
        }
    }

    /// The same, from an EXPRESSION (`@(h.ce)`, `h.ce.triggered`).
    pub(super) fn expr_handle_event_field(&mut self, e: &Expression) -> Option<(usize, String)> {
        let (h, f) = self.expr_handle_prop_any(e)?;
        if self.class_prop_is_event(h, &f) {
            Some((h, f))
        } else {
            None
        }
    }

    /// As `expr_handle_event_field`, for a property of any type.
    pub(super) fn expr_handle_prop_any(&mut self, e: &Expression) -> Option<(usize, String)> {
        let dotted = match &e.kind {
            ExprKind::MemberAccess(bx_member_access11) => {let (expr, member) = (&bx_member_access11.expr, &bx_member_access11.member);
                let recv = match &expr.kind {
                    ExprKind::This => "this".to_string(),
                    ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
                        h.path[0].name.name.clone()
                    }
                    _ => return None,
                };
                format!("{}.{}", recv, member.name)
            }
            // `h.ce` also reaches here as a two-segment HIERARCHICAL name,
            // which is how `@(h.ce)` parses — the receiver is a class handle,
            // not an instance path, so the hierarchical resolver finds nothing.
            ExprKind::Ident(h)
                if h.path.len() == 2 && h.path.iter().all(|s| s.selects.is_empty()) =>
            {
                format!("{}.{}", h.path[0].name.name, h.path[1].name.name)
            }
            _ => return None,
        };
        self.resolve_handle_prop_any(&dotted)
    }

    /// §15.5: an event CLASS PROPERTY reached through an ARBITRARY receiver
    /// expression — `direct.ev` (property-of-`this` handle), `m_events[key].ev`
    /// (assoc element, runtime key), `q[0].ev` (queue element), `h.grp.ev`
    /// (chained handles). `resolve_handle_event_field` only accepts a
    /// select-free single-segment receiver, so all of these fell into the
    /// delta-yield and woke at t=0 — which is exactly the UVM objection spin:
    /// `uvm_objection::wait_for`'s `@(m_events[obj].all_dropped)` returned
    /// immediately, so `wait_for_self_and_siblings_to_drop` re-entered it
    /// forever and simulation never left the time step (GitHub #109, UVM
    /// 1800.2-2017). The receiver is EVALUATED here (per §9.4.2 the event
    /// expression is sampled when the wait executes), and the field must be a
    /// declared `event` property of the object's class — a non-event member
    /// keeps its existing (value-change) path.
    pub(super) fn expr_instance_event_field_general(
        &mut self,
        e: &Expression,
    ) -> Option<(usize, String)> {
        let key = self.expr_instance_prop_field_general(e)?;
        self.class_prop_is_event(key.0, &key.1).then_some(key)
    }

    /// §15.5, §7.4: an element of a class event-ARRAY property (`evs[i]` in a
    /// method of its class, `this.evs[i]`, `h.evs[i]`), keyed `(handle,
    /// "evs[i]")` with the index evaluated now. Waits, triggers and
    /// `.triggered` all use this key. `None` for anything else, decided by
    /// the expression's shape before anything is evaluated.
    pub(super) fn expr_instance_event_elem(&mut self, e: &Expression) -> Option<(usize, String)> {
        let mut e = e;
        while let ExprKind::Paren(inner) = &e.kind {
            e = inner;
        }
        let (base, index): (std::borrow::Cow<'_, Expression>, &Expression) = match &e.kind {
            ExprKind::Index { expr, index } => (std::borrow::Cow::Borrowed(&**expr), &**index),
            ExprKind::Ident(h)
                if h.root.is_none()
                    && h.path.last().is_some_and(|s| s.selects.len() == 1)
                    && h.path[..h.path.len() - 1]
                        .iter()
                        .all(|s| s.selects.is_empty()) =>
            {
                let mut b = h.clone();
                b.path.last_mut()?.selects.clear();
                b.cached_signal_id = crate::ast::cache::SignalCache::new(None);
                b.cached_resolved_name = crate::ast::cache::NameCache::new();
                let base = Expression::new(ExprKind::Ident(Box::new(*b)), e.span);
                (std::borrow::Cow::Owned(base), &h.path.last()?.selects[0])
            }
            _ => return None,
        };
        let (handle, field) = match &base.kind {
            ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
                let n = h.path[0].name.name.as_str();
                if self.local_stack.last().is_some_and(|l| l.contains_key(n))
                    || !self.class_event_names().contains(n)
                {
                    return None;
                }
                (self.this_stack.last().copied().flatten()?, n.to_string())
            }
            _ => {
                let leaf = match &base.kind {
                    ExprKind::Ident(h) => h.path.last().map(|s| s.name.name.as_str()),
                    ExprKind::MemberAccess(bx_member_access12) => { let member = &bx_member_access12.member; Some(member.name.as_str()) },
                    _ => None,
                };
                if !leaf.is_some_and(|n| self.class_event_names().contains(n)) {
                    return None;
                }
                self.expr_instance_prop_field_general(&base)?
            }
        };
        if !self.class_event_array_prop(handle, &field) {
            return None;
        }
        let iv = self.eval_expr(index);
        let i = iv.to_i64().filter(|_| !iv.has_xz())?;
        Some((handle, format!("{}[{}]", field, i)))
    }

    /// Is `field` a fixed-size array of `event` declared by the class of
    /// object `handle` or an ancestor?
    pub(super) fn class_event_array_prop(&self, handle: usize, field: &str) -> bool {
        let Some(inst) = self.heap.get(handle).and_then(|o| o.as_ref()) else {
            return false;
        };
        let mut cur = Some(inst.class_name.as_str());
        let mut hops = 0;
        while let Some(cn) = cur {
            let Some(cd) = self.module.classes.get(cn) else {
                return false;
            };
            if let Some(dt) = cd.property_types.get(field) {
                return self.object_prop_is_event(handle, cn, field, dt)
                    && (cd.array_properties.contains_key(field)
                        || cd.array_nd_properties.contains_key(field));
            }
            hops += 1;
            if hops > 64 {
                return false;
            }
            cur = cd.extends.as_deref();
        }
        false
    }

    /// Resolve a property through a nested or selected object receiver.
    /// Classification is separate so ordinary properties cannot accidentally
    /// fall through to the unsuspendable event fallback.
    pub(super) fn expr_instance_prop_field_general(
        &mut self,
        e: &Expression,
    ) -> Option<(usize, String)> {
        // Split <receiver-expr>.<field>: a MemberAccess head, or a
        // multi-segment hierarchical ident whose LAST segment is select-free.
        let (recv_expr, field): (Expression, String) = match &e.kind {
            ExprKind::MemberAccess(bx_member_access13) => { let (expr, member) = (&bx_member_access13.expr, &bx_member_access13.member); ((**expr).clone(), member.name.clone()) },
            ExprKind::Ident(h)
                if h.path.len() >= 2 && h.path.last().is_some_and(|s| s.selects.is_empty()) =>
            {
                let mut recv = h.clone();
                let field = recv.path.pop()?.name.name;
                (Expression::new(ExprKind::Ident(Box::new(*recv)), e.span), field)
            }
            _ => return None,
        };
        let handle = match &recv_expr.kind {
            ExprKind::This => self.this_stack.last().copied().flatten()?,
            ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
                let n = h.path[0].name.name.as_str();
                if n == "this" || n == "super" {
                    self.this_stack.last().copied().flatten()?
                } else {
                    self.eval_ident_handle(n)?
                }
            }
            // Selects / chains: evaluate the receiver expression to a handle.
            _ => {
                let h = self.eval_expr(&recv_expr).to_u64()? as usize;
                if h == 0 {
                    return None; // null handle
                }
                h
            }
        };
        let inst = self.heap.get(handle).and_then(|o| o.as_ref())?;
        if !inst.contains_prop(&field) {
            return None;
        }
        Some((handle, field))
    }

    /// §5 diagnosability: (settle-cap hit count, last hit time). Nonzero
    /// hits mean some time steps may not have fully converged.
    pub fn settle_limit_report(&self) -> (u64, u64) {
        (self.settle_limit_hits, self.settle_limit_last_time)
    }

    /// IEEE 1800 §13.5.2: identify the caller's storage for direct reads and
    /// writes through a `ref` formal. A chained ref keeps its original alias,
    /// and a simple automatic local is identified by its frame generation.
    /// The callee's local frame is already on top when this is called.
    pub(super) fn ref_alias_target(&mut self, arg: &Expression) -> Option<String> {
        self.ref_alias_target_at(arg, 1)
    }

    pub(super) fn ref_alias_target_at(
        &mut self,
        arg: &Expression,
        caller_depth: usize,
    ) -> Option<String> {
        // §13.5.2: `ref arr[i]` — the ELEMENT identity is frozen at CALL
        // time; a later change to `i` must not retarget the alias (the old
        // copy-out re-evaluated the index at return and wrote a different
        // element).
        let is_caller_local = |sim: &Self, nm: &str| -> bool {
            let base = sim.method_local_base.last().copied().unwrap_or(0);
            let end = sim.local_stack.len().saturating_sub(caller_depth);
            sim.local_stack
                .get(base..end)
                .is_some_and(|fs| fs.iter().any(|f| f.contains_key(nm)))
        };
        if let ExprKind::Index { expr: base, index } = &arg.kind {
            if let ExprKind::Ident(bh) = &base.kind {
                if bh.path.len() == 1 && bh.path[0].selects.is_empty() {
                    let bname = bh.path[0].name.name.clone();
                    let caller_local = is_caller_local(self, &bname)
                        || self.dyn_name_lookup(&bname).is_some();
                    if !caller_local
                        && self.has_array_entry(bname.as_str())
                        && !self.has_dynamic_array(&bname)
                        && !self.has_queue_var(&bname)
                        && !self.has_assoc_entry(&bname)
                    {
                        let idx = self.eval_expr(index).to_i64()?;
                        if self.get_array_elem_id(&bname, idx).is_some() {
                            return Some(format!("{}[{}]", bname, idx));
                        }
                    }
                    // An element of a module-scope queue, dynamic or
                    // associative array, frozen at call time as above.
                    if !caller_local
                        && self
                            .ref_binding_stack
                            .last()
                            .is_none_or(|m| !m.contains_key(&bname))
                        && (self.has_dynamic_array(&bname)
                            || self.has_queue_var(&bname)
                            || self.has_assoc_entry(&bname))
                    {
                        if self.has_assoc_entry(&bname) {
                            let key = self.eval_assoc_key(&bname, index)?;
                            let canon = key.to_canon_string();
                            let in_table = self
                                .assoc_table(&bname)
                                .is_some_and(|t| t.entries.contains_key(&key));
                            if in_table {
                                return Some(format!(
                                    "{}{}\x1f{}",
                                    super::ref_aliases::REF_AELEM_PREFIX,
                                    bname,
                                    canon
                                ));
                            }
                            let cell = format!("{}[{}]", bname, canon);
                            if self.sig_contains_key(&cell)
                                || self.signal_name_to_id.contains_key(cell.as_str())
                            {
                                return Some(cell);
                            }
                        } else {
                            let sz = self.get_queue_size(&bname);
                            self.dollar_bound.push(sz as i64 - 1);
                            let iv = self.eval_expr(index);
                            self.dollar_bound.pop();
                            let idx = iv.to_i64().filter(|&i| !iv.has_xz() && i >= 0)?;
                            if (idx as u64) < sz {
                                let id = self.ensure_queue_elem_ids(&bname, sz as usize)
                                    [idx as usize];
                                return Some(format!(
                                    "{}{}\x1f{}",
                                    super::ref_aliases::REF_QELEM_PREFIX,
                                    bname,
                                    id
                                ));
                            }
                        }
                    }
                }
            }
            return None;
        }
        let h = match &arg.kind {
            ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => h,
            _ => return None,
        };
        let name = h.path[0].name.name.as_str();
        // Chained ref: the caller's alias frame is still top-of-stack here
        // (the callee's is pushed just after resolution).
        if let Some(frozen) = self.ref_alias_stack.last().and_then(|m| m.get(name)) {
            return Some(frozen.clone());
        }
        // A caller-frame local is named by its frame generation, not by
        // resolving its spelling in the callee's scope.
        let frame_end = self.local_stack.len().saturating_sub(caller_depth);
        let frame_start = self.method_local_base.last().copied().unwrap_or(0);
        if let Some(local) = self.local_stack.get(frame_start..frame_end)
            .and_then(|frames| frames.iter().rposition(|f| f.contains_key(name)))
        {
            return self.ref_frame_alias_target(frame_start + local, name);
        }
        if self
            .ref_binding_stack
            .last()
            .is_some_and(|m| m.contains_key(name))
        {
            return None; // ref-bound in the caller but not aliasable
        }
        // Aggregates keep their dedicated formal machinery.
        if self.has_array_entry(name)
            || self.has_dynamic_array(name)
            || self.has_queue_var(name)
            || self.has_assoc_entry(name)
        {
            return None;
        }
        // A class property reached via `this` resolves differently inside the
        // callee — reject when the surrounding context could capture it.
        if let Some(Some(handle)) = self.this_stack.last() {
            if self
                .heap
                .get(*handle)
                .and_then(|o| o.as_ref())
                .is_some_and(|i| i.contains_prop(name))
            {
                return None;
            }
        }
        // Plain module-visible variable storage only (including child-instance
        // variables reached by bare name under `name_resolve_hint`).
        if let Some(scoped) = self.hint_scoped(name)
            && (self.signal_name_to_id.contains_key(scoped.as_str())
                || self.sig_contains_key(&scoped))
        {
            return Some(scoped);
        }
        if self.signal_name_to_id.contains_key(name) || self.sig_contains_key(name) {
            Some(name.to_string())
        } else {
            None
        }
    }

    /// §15.5 / §13.5.2: an event passed as a `ref` formal. `-> x` and `@x`
    /// inside the subroutine must act on the CALLER's event, but the formal
    /// name is not itself a declared event, so the trigger fired a name with
    /// no sync object and the caller's waiter hung forever. `ref_binding_stack`
    /// already maps the formal to the caller's actual expression; resolve it
    /// to that event's key. Innermost frame first, so nested calls resolve to
    /// the nearest binding.
    fn with_ref_binding_below<R>(
        &mut self,
        name: &str,
        f: impl FnOnce(&mut Self, &Expression) -> R,
    ) -> Option<R> {
        let idx = self
            .ref_binding_stack
            .iter()
            .rposition(|m| m.contains_key(name))?;
        let bound = self.ref_binding_stack[idx].get(name)?.clone();
        let tail = self.ref_binding_stack.split_off(idx);
        let out = f(self, &bound);
        self.ref_binding_stack.extend(tail);
        Some(out)
    }

    pub(super) fn ref_bound_event_key(&mut self, name: &str) -> Option<String> {
        self.with_ref_binding_below(name, |sim, bound| {
            if let Some(key) = sim.event_ref_key(bound) {
                return Some(sim.resolve_event_key(&key));
            }
            sim.event_operand_key(bound)
        })
        .flatten()
    }

    /// The single un-edged, unguarded expression of an event control (`@e`,
    /// `@(e)`, `@ev[1]`, `@(h.ce)`), or None for edge terms / `iff`-guarded
    /// terms (§9.4.2.3, #1717) / multi-term lists / `*`.
    pub(super) fn event_control_single_expr(event: &EventControl) -> Option<Expression> {
        let mut expr = match event {
            EventControl::HierIdentifier(e) => e,
            EventControl::EventExpr(terms)
                if terms.len() == 1 && terms[0].edge.is_none() && terms[0].iff.is_none() =>
            {
                &terms[0].expr
            }
            _ => return None,
        };
        // §9.4.2: redundant parentheses cannot change the kind of wait.
        while let ExprKind::Paren(inner) = &expr.kind {
            expr = inner;
        }
        Some(expr.clone())
    }

    /// If this event control names a single DECLARED event variable — `@ev`,
    /// `@(ev)`, `@ev_arr[i]` — return its storage key (`ev`, `ev_arr[3]`).
    /// `None` for edge-qualified terms, multi-term lists, `*`, and anything
    /// that is not a declared event, all of which keep their existing paths.
    pub(super) fn event_control_event_key(&mut self, event: &EventControl) -> Option<String> {
        if let EventControl::Identifier(id) = event {
            if let Some(canon) = self.local_event_handle(&id.name) {
                return Some(canon);
            }
            if self.is_shadowed_by_non_event_local(&id.name) {
                return None;
            }
            if !self.ref_binding_stack.is_empty()
                && let Some(k) = self.ref_bound_event_key(&id.name)
            {
                return Some(k);
            }
            let q = self.lexical_event_name(&id.name);
            if self.module.events.contains(&q) || self.event_aliases.contains_key(&q) {
                return Some(self.resolve_event_key(&q));
            }
            if !self.current_scope.is_empty() {
                let scoped = format!("{}.{}", self.current_scope, id.name);
                if self.module.events.contains(&scoped) || self.event_aliases.contains_key(&scoped) {
                    return Some(self.resolve_event_key(&scoped));
                }
            }
            if self.module.events.contains(&id.name) || self.event_aliases.contains_key(&id.name) {
                return Some(self.resolve_event_key(&id.name));
            }
            return None;
        }
        let expr = Self::event_control_single_expr(event)?;
        if let ExprKind::Ident(h) = &expr.kind
            && h.root.is_none()
            && h.path.len() == 1
            && h.path[0].selects.is_empty()
        {
            let n = h.path[0].name.name.clone();
            if let Some(canon) = self.local_event_handle(&n) {
                return Some(canon);
            }
            if self.is_shadowed_by_non_event_local(&n) {
                return None;
            }
            if !self.ref_binding_stack.is_empty()
                && let Some(k) = self.ref_bound_event_key(&n)
            {
                return Some(k);
            }
        }
        if let Some(k) = self.event_ref_key(&expr) {
            return Some(self.resolve_event_key(&k));
        }
        None
    }

    /// Wake every process parked on `@<field>` for instance `key` (an edge
    /// trigger: only processes already waiting when `-><field>` fires resume).
    /// Each woken continuation is scheduled for the current time so it runs in
    /// the same slot's remaining active region — mirroring how a blocking
    /// `->e` resumes an `@e` waiter for a module-scope named event.
    pub(super) fn fire_instance_event(&mut self, key: (usize, String)) {
        // §15.5.5: every slot holding the same event object fires with it.
        // §15.5.5.2: firing a null class-member event is a no-op.
        let (obj_id, slots) = match self.event_obj_ids.get(&key).copied() {
            Some(Self::EVENT_OBJ_NULL_ID) => return,
            Some(id) => (
                Some(id),
                self.event_obj_slots.get(&id).cloned().unwrap_or_default(),
            ),
            None => {
                let stamp = Self::instance_event_stamp_key(&key);
                if let Some(aliased) = self.event_aliases.get(&stamp).cloned() {
                    self.fire_canon_event(&aliased);
                    return;
                }
                (None, vec![key])
            }
        };
        if let Some(id) = obj_id {
            let now = self.time;
            let obj_key = format!("\u{2}obj{id}");
            self.event_triggered_time.insert(obj_key.clone(), now);
            self.wake_event_waiters(&(0, obj_key));
        }
        for key in slots {
            self.fire_instance_event_slot(&key);
        }
    }

    /// The event `key` has been triggered: resume the processes waiting for
    /// it, in this time slot. One whose `iff` condition is false stays parked
    /// (§9.4.2.3).
    fn wake_event_waiters(&mut self, key: &(usize, String)) {
        let mut held: Vec<u64> = Vec::new();
        for (seq, pid, guard) in self.instance_event_waiters.guards(key) {
            if !self.event_guard_true(pid, &guard) {
                held.push(seq);
            }
        }
        let woken = self.instance_event_waiters.take_key(key, &held);
        let mut ended: Vec<usize> = Vec::new();
        for (pid, cont) in woken {
            if self.instance_event_waiters.is_linked(pid) {
                self.end_linked_wait(pid);
                ended.push(pid);
            } else if ended.contains(&pid) {
                // Another term of a list with the same event.
                continue;
            }
            self.wake_now(pid, cont);
        }
    }

    /// The value of the `iff` condition `guard` for the parked process `pid`,
    /// read in that process's scope and not in the one of the trigger.
    fn event_guard_true(&mut self, pid: usize, guard: &Expression) -> bool {
        // The task the process waits in, or the module its block is in.
        let task_scope = self.process_contexts.get(&pid).and_then(|ctx| {
            ctx.task_cleanup
                .iter()
                .rev()
                .find_map(|t| t.frame_scope_hint.clone())
        });
        let saved_activation = self.activation_scope.replace(task_scope.clone());
        let saved_pkgs = std::mem::take(&mut self.pkg_scope_stack);
        let scope = task_scope
            .filter(|s| !s.is_empty())
            .or_else(|| self.process_scope_hint.get(&pid).cloned());
        let saved_scope =
            std::mem::replace(&mut self.current_scope, scope.clone().unwrap_or_default());
        let saved_hint = self.name_resolve_hint.replace(scope);
        // A process without a stored context has no frames of its own.
        let aside = (!self.process_contexts.contains_key(&pid)
            && !self.process_context_is_default())
        .then(|| self.take_process_context());
        let held = self.eval_waiter_condition(pid, guard);
        if let Some(ctx) = aside {
            self.restore_process_context(ctx);
        }
        *self.name_resolve_hint.borrow_mut() = saved_hint;
        *self.activation_scope.borrow_mut() = saved_activation;
        self.pkg_scope_stack = saved_pkgs;
        self.current_scope = saved_scope;
        held
    }

    /// §9.4.2: one term of the event list that `pid` waits for has occurred.
    /// Drop what the process parked for the other terms.
    pub(super) fn end_linked_wait(&mut self, pid: usize) {
        self.instance_event_waiters.remove_pid(pid);
        self.event_waiters.remove_where(true, |p| p == pid);
        // A condition waiter that is being re-checked sits in the event queue.
        self.event_queue.remove_pid(pid);
        self.condition_waiters.retain(|(p, _)| *p != pid);
        self.ready_condition_waiters.retain(|(p, _)| *p != pid);
        self.unindex_cond_waiter(pid);
        if let Some(cond) = self.cond_waiter_conditions.remove(&pid) {
            self.vc_release(&cond);
        }
    }

    /// §9.4.2, §15.5: the receiver of a class event waited for through a null
    /// handle (`@(c.m)` before `c = new`). There is no event to wait for yet,
    /// so the process waits for an object first (`object_wait_cond`), as
    /// `@(c.x)` does. `None` for every other control: a static event has no
    /// receiver object (§8.9), and an edge needs a value.
    pub(super) fn null_event_receiver(&mut self, event: &EventControl) -> Option<Expression> {
        if self.module.classes.is_empty() {
            return None;
        }
        let mut e = match event {
            EventControl::HierIdentifier(e) => e,
            EventControl::EventExpr(terms) if terms.len() == 1 && terms[0].edge.is_none() => {
                &terms[0].expr
            }
            _ => return None,
        };
        while let ExprKind::Paren(inner) = &e.kind {
            e = inner;
        }
        let field = match &e.kind {
            ExprKind::MemberAccess(m) => m.member.name.as_str(),
            ExprKind::Ident(h)
                if h.root.is_none()
                    && h.path.len() >= 2
                    && h.path.last().is_some_and(|s| s.selects.is_empty()) =>
            {
                h.path.last()?.name.name.as_str()
            }
            _ => return None,
        };
        // `string_props` lists the properties of a type parameter's type,
        // which `class_event_names` has once such an object exists.
        if !self.class_event_names().contains(field)
            && !self.class_member_names().string_props.contains(field)
        {
            return None;
        }
        let receiver = match &e.kind {
            ExprKind::MemberAccess(m) => (*m.expr).clone(),
            ExprKind::Ident(h) => {
                Expression::new(ExprKind::Ident(Box::new(hier_prefix(h))), e.span)
            }
            _ => return None,
        };
        if matches!(receiver.kind, ExprKind::This)
            || self.eval_handle_expr(&receiver).is_some_and(|h| h != 0)
        {
            return None;
        }
        let declared = self.null_receiver_class(&receiver)?;
        let (class, _) = Self::strip_class_specialization(&declared);
        let var = Self::plain_ident_name(&receiver);
        self.class_declares_event(&class, field, || {
            self.spec_for_null_receiver(var.as_deref(), &declared)
        })
        .then_some(receiver)
    }

    /// §8.13, §8.25: does an object of `class` have a non-static `event`
    /// property `field`, a type parameter bound to `event` included? `spec`
    /// gives the specialization of `class`; a base has the arguments of the
    /// `extends` clause that names it.
    fn class_declares_event(
        &self,
        class: &str,
        field: &str,
        spec: impl FnOnce() -> Option<(String, String)>,
    ) -> bool {
        let mut path: Vec<&super::elaborate::ElaboratedClass> = Vec::new();
        let mut cur = Some(class);
        let dt = loop {
            let Some(cd) = cur.and_then(|cn| self.module.classes.get(cn)) else {
                return false;
            };
            path.push(cd);
            if path.len() > 64 {
                return false;
            }
            if let Some(dt) = cd.property_types.get(field) {
                break dt;
            }
            cur = cd.extends.as_deref();
        };
        let Some((owner, derived)) = path.split_last() else {
            return false;
        };
        if owner.static_properties.contains(field)
            || owner.array_properties.contains_key(field)
            || owner.array_nd_properties.contains_key(field)
            || owner.queue_properties.contains_key(field)
            || owner.assoc_properties.contains_key(field)
        {
            return false;
        }
        if self.class_dt_is_event(&owner.name, dt) {
            return true;
        }
        let Some(tp) = self.class_dt_type_param(&owner.name, dt) else {
            return false;
        };
        let mut spec = spec();
        for (cd, base) in derived.iter().zip(&path[1..]) {
            let args: Vec<String> = (cd.extends_type_args.iter())
                .map(|a| {
                    let a = a.trim();
                    cd.type_param_names
                        .iter()
                        .any(|t| t == a)
                        .then(|| self.resolve_type_param_with(a, &spec))
                        .flatten()
                        .unwrap_or_else(|| a.to_string())
                })
                .collect();
            spec = (!args.is_empty()).then(|| (base.name.clone(), args.join(",")));
        }
        self.resolve_type_param_with(tp, &spec)
            .is_some_and(|b| self.type_binding_is_event(&b))
    }

    /// The condition that `receiver` refers to an object.
    pub(super) fn object_wait_cond(receiver: Expression) -> Expression {
        let span = receiver.span;
        Expression::new(
            ExprKind::Binary {
                op: BinaryOp::Neq,
                left: Box::new(receiver),
                right: Box::new(Expression::new(ExprKind::Null, span)),
            },
            span,
        )
    }

    /// Has the wait of an event list that `park_event_list` parked ended?
    /// `Some(true)` when only a null receiver got its object, so the process
    /// waits for the list again: the last operand holds and no awaited value
    /// has changed.
    pub(super) fn linked_wait_ended(&mut self, cond: &Expression) -> Option<bool> {
        let (values, rearm) = match &cond.kind {
            ExprKind::Binary {
                op: BinaryOp::LogOr,
                left,
                right,
            } if matches!(right.kind, ExprKind::Paren(_)) => (Some(&**left), &**right),
            _ => (None, cond),
        };
        if values.is_some_and(|v| self.eval_expr(v).is_true()) {
            return Some(false);
        }
        self.eval_expr(rearm).is_true().then_some(true)
    }

    /// Can term `e` of an event list name an event that has no signal: a class
    /// property, or a local or formal of the running subroutine?
    fn term_may_be_unbacked_event(&mut self, e: &Expression) -> bool {
        let mut e = e;
        loop {
            e = match &e.kind {
                ExprKind::Paren(inner) => inner,
                ExprKind::Index { expr, .. } => expr,
                _ => break,
            };
        }
        let leaf = match &e.kind {
            ExprKind::Ident(h) => match h.path.last() {
                Some(s) => s.name.name.as_str(),
                None => return false,
            },
            ExprKind::MemberAccess(m) => m.member.name.as_str(),
            _ => return false,
        };
        self.class_event_names().contains(leaf)
            || (!self.local_stack.is_empty() && self.local_event_handle(leaf).is_some())
    }

    /// Does a list of several terms name an event without a signal?
    pub(super) fn event_list_has_class_event(&mut self, event: &EventControl) -> bool {
        matches!(event, EventControl::EventExpr(terms)
            if terms.len() > 1 && terms.iter().any(|t| self.term_may_be_unbacked_event(&t.expr)))
    }

    /// What a process waits for at an event list (§9.4.2) that the signal
    /// sensitivities alone do not cover: one with a class event, or one that
    /// mixes a declared event with values that have no signal. `None` for
    /// every other list, and when no term can be waited for.
    pub(super) fn event_list_plan(&mut self, event: &EventControl) -> Option<EventListPlan> {
        let EventControl::EventExpr(terms) = event else {
            return None;
        };
        if terms.len() < 2 || !self.any_events_possible() {
            return None;
        }
        if !self.event_list_has_class_event(event) {
            let declared = terms.iter().any(|t| {
                t.edge.is_none()
                    && Self::plain_ident_name(&t.expr).is_some_and(|n| self.module.events.contains(&n))
            });
            if !declared || !terms.iter().any(|t| self.edge_wait_operand(&t.expr)) {
                return None;
            }
        }
        let mut plan = EventListPlan::default();
        let (mut named, mut class_event) = (false, false);
        for t in terms {
            // §15.5.2: an event is waited for by its trigger. The list keeps
            // the event a handle refers to now (§15.5.5).
            if t.edge.is_none()
                && let Some(canon) = self
                    .static_class_event_key(&t.expr)
                    .map(|k| self.class_event_canon(&k))
                    .or_else(|| self.event_operand_key(&t.expr))
            {
                named = true;
                class_event |= self.term_may_be_unbacked_event(&t.expr);
                self.plan_event_term(canon, t.iff.clone(), &mut plan);
                continue;
            }
            let one = EventControl::EventExpr(vec![t.clone()]);
            if let Some(receiver) = self.null_event_receiver(&one) {
                plan.receivers.push(Self::object_wait_cond(receiver));
                continue;
            }
            let mut inner = &t.expr;
            while let ExprKind::Paren(p) = &inner.kind {
                inner = p;
            }
            let cond = if t.edge.is_none() && t.iff.is_none() {
                match self.vif_value_change_cond(&one) {
                    Some(c) => Some(c),
                    None => match self.class_prop_value_change_cond(&one) {
                        Some(c) => Some(c),
                        // An automatic local is sampled in its frame.
                        None if Self::plain_ident_name(inner)
                            .is_some_and(|n| self.is_shadowed_by_non_event_local(&n)) =>
                        {
                            Some(self.value_change_cond(inner.clone()))
                        }
                        None => None,
                    },
                }
            } else {
                self.class_prop_edge_cond(&one)
            };
            match cond {
                Some(c) => plan.conds.push(c),
                None => {
                    let sens = self.event_to_sens(&one);
                    plan.sens.extend(sens);
                }
            }
        }
        for s in plan.sens.iter_mut() {
            if !self.signal_name_to_id.contains_key(s.signal_name.as_str())
                && let Some(resolved) = self.resolve_sens_name_via_handles(&s.signal_name)
            {
                s.signal_name = resolved;
            }
        }
        let resolved: Vec<bool> = plan.sens.iter().map(|s| self.sens_term_resolves(s)).collect();
        let mut keep = resolved.into_iter();
        plan.sens.retain(|_| keep.next().unwrap_or(false));
        // A class event can also be an alias of one that has a signal.
        let used = !plan.keys.is_empty()
            || !plan.guarded.is_empty()
            || !plan.receivers.is_empty()
            || (named && !plan.conds.is_empty())
            || (class_event && !plan.sens.is_empty());
        if !used {
            for c in &plan.conds {
                self.vc_release(c);
            }
            return None;
        }
        Some(plan)
    }

    /// Add the event with canonical name `canon` to `plan`, as
    /// `park_canon_event_wait_cont` waits for a single one.
    fn plan_event_term(
        &mut self,
        canon: String,
        iff: Option<Expression>,
        plan: &mut EventListPlan,
    ) {
        let key = if canon == Self::EVENT_NULL_KEY {
            return;
        } else if let Some(id) = Self::parse_instance_event_obj_id(&canon) {
            if id == Self::EVENT_OBJ_NULL_ID {
                return;
            }
            (0, canon)
        } else if let Some(slot) = Self::parse_instance_event_slot_key(&canon) {
            slot
        } else if canon.starts_with("\u{3}ev#") {
            (0, canon)
        } else if self.signal_name_to_id.contains_key(canon.as_str()) {
            plan.sens.push(Sensitivity {
                signal_name: canon,
                edge: EdgeKind::AnyEdge,
                iff: iff.map(std::rc::Rc::new),
                value_of: None,
            });
            return;
        } else {
            self.unbacked_event_key(&canon)
        };
        match iff {
            Some(guard) => plan.guarded.push((key, guard)),
            None => plan.keys.push(key),
        }
    }

    /// Park `pid` for the terms of `plan`; `cont` runs once, when the first
    /// of them occurs.
    pub(super) fn park_event_list(
        &mut self,
        pid: usize,
        plan: EventListPlan,
        event: &EventControl,
        span: crate::ast::Span,
        cont: ProcCont,
    ) {
        // Intra-assignment waits share one id; a linked wait needs its own.
        let pid = if is_intra_nba_pid(pid) {
            self.alloc_intra_cond_pid()
        } else {
            pid
        };
        let null = || Box::new(Statement::new(StatementKind::Null, span));
        // §9.4.2.3: a trigger while the guard is false leaves the process
        // waiting for the whole list.
        for (key, guard) in plan.guarded {
            self.instance_event_waiters.push(InstanceEventWaiter {
                key: InstanceEventKeys::Linked(vec![key]),
                pid,
                continuation: cont.clone(),
                guard: Some(guard),
            });
        }
        let any = |left: Expression, right: Expression| {
            Expression::new(
                ExprKind::Binary {
                    op: BinaryOp::LogOr,
                    left: Box::new(left),
                    right: Box::new(right),
                },
                span,
            )
        };
        let values = plan.conds.into_iter().reduce(any);
        // A null receiver that gets its object makes the process wait for the
        // list again, now with that object's event (`linked_wait_ended`).
        let rearm = (plan.receivers.into_iter().reduce(any))
            .map(|r| Expression::new(ExprKind::Paren(Box::new(r)), span));
        // The runner skips this statement when a value has changed. Nested in
        // the wait, it would be cached anew at every wait.
        let again = rearm.is_some().then(|| {
            Statement::new(
                StatementKind::TimingControl {
                    control: TimingControl::Event(event.clone()),
                    stmt: null(),
                },
                span,
            )
        });
        if let Some(cond) = values.into_iter().chain(rearm).reduce(any) {
            let wait = Statement::new(
                StatementKind::Wait {
                    condition: cond.clone(),
                    stmt: null(),
                },
                span,
            );
            let mut continuation = ProcCont::from_vec([wait].into_iter().chain(again).collect());
            continuation.next = Some(Arc::new(cont.clone()));
            self.park_condition_waiter(pid, continuation, &cond);
        }
        if !plan.sens.is_empty() {
            let w = self.make_event_waiter_kind(pid, plan.sens, cont.clone(), false);
            self.park_event_waiter(w);
        }
        self.instance_event_waiters.push(InstanceEventWaiter {
            key: InstanceEventKeys::Linked(plan.keys),
            pid,
            continuation: cont,
            guard: None,
        });
    }

    fn fire_instance_event_slot(&mut self, key: &(usize, String)) {
        let now = self.time;
        // §15.5.3: `<h>.<ev>.triggered` must read 1 for the rest of this slot.
        // Instance events have no backing signal, so stamp the same table the
        // name-keyed path uses, under a synthetic per-instance key.
        let stamp = Self::instance_event_stamp_key(key);
        self.event_triggered_time.insert(stamp, now);
        if !self.cg_instance_event_waiters.is_empty() {
            if let Some(w) = self.cg_instance_event_waiters.get(key).cloned() {
                self.sample_event_covergroups(w);
            }
        }
        self.wake_event_waiters(key);
    }

    /// The class-member event slot `e` names — `h.evs[i]`, `ev` in a method of
    /// its class, a static `ev` / `C::ev`, `h.ev`, `this.ev`, `q[i].ev` — or None.
    fn instance_event_slot(&mut self, e: &Expression) -> Option<(usize, String)> {
        if let Some(k) = self.expr_instance_event_elem(e) {
            return Some(k);
        }
        if let ExprKind::Ident(h) = &e.kind
            && h.root.is_none()
            && h.path.len() == 1
            && h.path[0].selects.is_empty()
            && let Some(k) = self.resolve_this_event_field(&h.path[0].name.name)
        {
            return Some(k);
        }
        if let Some(k) = self.static_class_event_key(e) {
            return Some(k);
        }
        if let Some(k) = self.expr_handle_event_field(e) {
            return Some(k);
        }
        self.expr_instance_event_field_general(e)
    }

    fn detach_instance_event_slot(&mut self, slot: &(usize, String), new_id: Option<u64>) {
        let old = match new_id {
            Some(id) => self.event_obj_ids.insert(slot.clone(), id),
            None => self.event_obj_ids.remove(slot),
        };
        let mut heir = None;
        if let Some(prev) = old.filter(|&p| p != Self::EVENT_OBJ_NULL_ID)
            && let Some(v) = self.event_obj_slots.get_mut(&prev)
        {
            v.retain(|s| s != slot);
            heir = v.first().cloned();
            if v.is_empty() {
                self.event_obj_slots.remove(&prev);
            }
        }
        // §15.5.5: a process already blocked on the slot stays blocked on
        // its old event, woken through another slot still holding it, or the
        // old object's `\x02obj` key, or never.
        if old != new_id {
            let to = heir
                .or_else(|| {
                    old.filter(|&prev| prev != Self::EVENT_OBJ_NULL_ID)
                        .map(|prev| (0, format!("\u{2}obj{prev}")))
                })
                .unwrap_or_else(|| (usize::MAX, String::new()));
            self.instance_event_waiters.rekey(slot, &to);
        }
    }

    fn sync_instance_event_prop(&mut self, slot: &(usize, String), non_null: bool) {
        if let Some(Some(inst)) = self.heap.get_mut(slot.0) {
            let v = if non_null {
                Value::ones(1)
            } else {
                Value::zero(1)
            };
            if let Some(s) = inst.slot_for_key(&slot.1) {
                inst.fields[s as usize] = v;
            } else if let Some(prop) = inst.get_unslotted_prop_mut(&slot.1) {
                *prop = v;
            }
        }
    }

    fn bind_instance_event_id(&mut self, slot: (usize, String), id: u64) {
        self.event_aliases
            .remove(&Self::instance_event_stamp_key(&slot));
        self.detach_instance_event_slot(&slot, Some(id));
        if id != Self::EVENT_OBJ_NULL_ID {
            let slots = self.event_obj_slots.entry(id).or_default();
            if !slots.contains(&slot) {
                slots.push(slot.clone());
            }
        }
        self.sync_instance_event_prop(&slot, id != Self::EVENT_OBJ_NULL_ID);
        note_event_trigger();
    }

    fn bind_instance_event_canon(&mut self, slot: (usize, String), target: &str) {
        if target == Self::EVENT_NULL_KEY {
            self.bind_instance_event_id(slot, Self::EVENT_OBJ_NULL_ID);
            return;
        }
        if let Some(id) = Self::parse_instance_event_obj_id(target) {
            self.bind_instance_event_id(slot, id);
            return;
        }
        if let Some(src) = Self::parse_instance_event_slot_key(target) {
            if let Some(aliased) = self.event_aliases.get(target).cloned() {
                self.bind_instance_event_canon(slot, &aliased);
                return;
            }
            let id = match self.event_obj_ids.get(&src).copied() {
                Some(id) => id,
                None => {
                    let id = self.fresh_event_obj_id();
                    self.event_obj_ids.insert(src.clone(), id);
                    self.event_obj_slots.entry(id).or_default().push(src);
                    id
                }
            };
            self.bind_instance_event_id(slot, id);
            return;
        }
        self.detach_instance_event_slot(&slot, None);
        self.event_aliases
            .insert(Self::instance_event_stamp_key(&slot), target.to_string());
        self.sync_instance_event_prop(&slot, true);
        note_event_trigger();
    }

    /// §15.5.5 `ev = other_ev` / `ev = null` assigning to a class-member
    /// event: binds the slot to the target event's synchronization object (or
    /// the null sentinel `EVENT_OBJ_NULL_ID`), returning `true` when consumed.
    pub(super) fn bind_instance_event_assign(
        &mut self,
        lvalue: &Expression,
        rvalue: &Expression,
    ) -> bool {
        fn leaf_name(e: &Expression) -> Option<&str> {
            let mut cur = e;
            while let ExprKind::Paren(inner) = &cur.kind {
                cur = inner;
            }
            if let ExprKind::Index { expr, .. } = &cur.kind {
                cur = expr;
            }
            match &cur.kind {
                ExprKind::Ident(h) => h.path.last().map(|s| s.name.name.as_str()),
                ExprKind::MemberAccess(bx_member_access14) => { let member = &bx_member_access14.member; Some(member.name.as_str()) },
                _ => None,
            }
        }
        let Some(lv_leaf) = leaf_name(lvalue) else {
            return false;
        };
        let names = self.class_event_names();
        if names.is_empty() || !names.contains(lv_leaf) {
            return false;
        }
        let Some(slot) = self
            .instance_event_slot(lvalue)
            .filter(|k| self.class_prop_declared_event(k.0, &k.1))
        else {
            return false;
        };
        let mut rv = rvalue;
        while let ExprKind::Paren(inner) = &rv.kind {
            rv = inner;
        }
        let target = if matches!(rv.kind, ExprKind::Null) {
            Self::EVENT_NULL_KEY.to_string()
        } else if let Some(canon) = self.event_handle_capture_key(rv) {
            canon
        } else {
            let v = self.eval_expr(rv);
            if let Some(canon) = Self::decode_event_handle_value(&v) {
                canon
            } else {
                let sv = v.to_sv_string();
                if !sv.is_empty()
                    && (sv == Self::EVENT_NULL_KEY
                        || sv.starts_with("\u{2}obj")
                        || sv.starts_with("\u{2}inst")
                        || sv.starts_with("\u{3}ev#")
                        || self.module.events.contains(sv.as_str())
                        || self.event_aliases.contains_key(sv.as_str())
                        || self.event_triggered_time.contains_key(sv.as_str()))
                {
                    self.resolve_event_key(&sv)
                } else {
                    return false;
                }
            }
        };
        self.bind_instance_event_canon(slot, &target);
        true
    }

    /// Every property name some class declares `event`, built on first use: a
    /// quick filter, not proof that a given object's property is an event.
    pub(super) fn class_event_names(&mut self) -> std::rc::Rc<HashSet<String>> {
        if let Some(n) = &self.class_event_prop_names {
            return n.clone();
        }
        let n: HashSet<String> = self
            .module
            .classes
            .values()
            .flat_map(|cd| {
                cd.property_types
                    .iter()
                    .filter_map(|(p, dt)| self.class_dt_is_event(&cd.name, dt).then(|| p.clone()))
            })
            .collect();
        let n = std::rc::Rc::new(n);
        self.class_event_prop_names = Some(n.clone());
        n
    }

    /// Is `field` of the object `handle` declared `event` (`class_prop_is_event`
    /// assumes so when no declaration is found)?
    pub(super) fn class_prop_declared_event(&self, handle: usize, field: &str) -> bool {
        let Some(inst) = self.heap.get(handle).and_then(|o| o.as_ref()) else {
            return false;
        };
        let base = field.split('[').next().unwrap_or(field);
        let mut cur = Some(inst.class_name.as_str());
        for _ in 0..64 {
            let Some(cd) = cur.and_then(|c| self.module.classes.get(c)) else {
                return false;
            };
            if let Some(dt) = cd.property_types.get(base) {
                return self.object_prop_is_event(handle, &cd.name, base, dt);
            }
            cur = cd.extends.as_deref();
        }
        false
    }

    fn fresh_event_obj_id(&mut self) -> u64 {
        self.next_event_obj_id += 1;
        self.next_event_obj_id
    }

    /// Resolve signal-backed event spellings once. Event signal IDs are stable
    /// for the compiled design; aliases and covergroup listeners remain live.
    pub(super) fn named_event_plan(&mut self, event: EventId) -> std::rc::Rc<NamedEventPlan> {
        if let Some(plan) = self.event_triggered_time.plan(event) {
            return plan;
        }
        let raw = self.event_triggered_time.name(event).as_ref();
        let trimmed = raw.trim_start_matches('.');
        let mut candidates = vec![raw.to_string(), trimmed.to_string()];
        candidates.push(format!("{}.{}", self.module.name, trimmed));
        candidates.sort();
        candidates.dedup();
        let mut targets = Vec::new();
        for candidate in candidates {
            if let Some(&signal_id) = self.signal_name_to_id.get(candidate.as_str()) {
                let stamp = self.event_triggered_time.intern(&candidate);
                let name = self.event_triggered_time.name(stamp).clone();
                targets.push(NamedEventTarget {
                    name,
                    signal_id,
                    stamp,
                });
            }
        }
        // Preserve distinct spellings even when they map to the same signal:
        // writes, trigger stamps and covergroup sampling occur in name order.
        self.event_triggered_time.set_plan(
            event,
            NamedEventPlan {
                targets: targets.into_boxed_slice(),
            },
        )
    }

    /// Fire a named event NOW: toggle its 1-bit signal (the edge `@(e)`
    /// waiters arm on) and stamp `event_triggered_time` for `.triggered`.
    /// Shared by the blocking `-> e` statement and the NBA-region flush of
    /// deferred `->> e` triggers.
    /// The `instance_event_waiters` key of a declared event that has no
    /// signal (a subroutine's local `event e;`): handle 0 and the event's
    /// canonical name, which no class property spells, qualified by the
    /// generation of the frame declaring it so that two activations' locals
    /// stay apart. A forked child shares its parent's frame generations.
    pub(super) fn unbacked_event_key(&self, canon: &str) -> (usize, String) {
        let fgen = self
            .local_stack
            .iter()
            .rposition(|f| f.contains_key(canon))
            .and_then(|i| self.local_gen_stack.get(i));
        match fgen {
            Some(g) => (0, format!("\u{3}ev#{}@{}", canon, g)),
            None => (0, format!("\u{3}ev#{}", canon)),
        }
    }

    pub(super) fn fire_named_event(&mut self, raw_name: &str) {
        // §15.5.5: resolve the live handle once before delegating.
        let canon = Self::resolve_event_key_ref(&self.event_aliases, raw_name).to_string();
        self.fire_canon_event(&canon);
    }

    /// §6.17, §15.5.5: record the events a declaration initializer merged
    /// (`event done = ack;`). Runs once, after the pre-time-0 initializers
    /// and before any procedure starts.
    pub(super) fn record_static_event_merges(&mut self) {
        if self.event_aliases.is_empty() {
            return;
        }
        let mut merges: Vec<(String, String)> = self
            .event_aliases
            .iter()
            .filter(|(alias, canon)| {
                self.module.events.contains(alias.as_str())
                    && self.module.events.contains(canon.as_str())
                    && self.signal_name_to_id.get(alias.as_str()).is_some()
            })
            .map(|(a, c)| (c.clone(), a.clone()))
            .collect();
        merges.sort();
        for (canon, alias) in merges {
            self.static_event_merges.entry(canon).or_default().push(alias);
        }
    }

    /// A trigger of `canon` also toggles the signal of each event merged
    /// into it by a declaration initializer that still aliases it: a static
    /// `always @(done)` waits on that signal (§6.17).
    fn toggle_static_event_merges(&mut self, canon: &str) {
        let Some(aliases) = self.static_event_merges.get(canon).cloned() else {
            return;
        };
        for alias in aliases {
            if Self::resolve_event_key_ref(&self.event_aliases, &alias) != canon {
                continue;
            }
            let Some(&signal_id) = self.signal_name_to_id.get(alias.as_str()) else {
                continue;
            };
            let cur = self
                .get_signal_value_by_name(&alias)
                .unwrap_or(Value::zero(1));
            let new_val = if cur.bits_first() == LogicBit::One {
                Value::zero(1)
            } else {
                Value::ones(1)
            };
            self.note_event_toggle(signal_id);
            self.fast_signal_write_id(signal_id, &new_val);
        }
    }

    pub(super) fn fire_canon_event(&mut self, canon: &str) {
        if canon == Self::EVENT_NULL_KEY {
            return;
        }
        if let Some(id) = Self::parse_instance_event_obj_id(canon) {
            if id == Self::EVENT_OBJ_NULL_ID {
                return;
            }
            if self.in_pre_process_settle {
                self.pending_t0_triggers.push(canon.to_string());
                return;
            }
            let now = self.time;
            self.event_triggered_time.insert(canon.to_string(), now);
            self.wake_event_waiters(&(0, canon.to_string()));
            let slots = self.event_obj_slots.get(&id).cloned().unwrap_or_default();
            for slot in slots {
                self.fire_instance_event_slot(&slot);
            }
            self.settle_combinatorial();
            return;
        }
        if let Some(key) = Self::parse_instance_event_slot_key(canon) {
            if self.in_pre_process_settle {
                self.pending_t0_triggers.push(canon.to_string());
                return;
            }
            self.fire_instance_event(key);
            self.settle_combinatorial();
            return;
        }
        if canon.starts_with("\u{3}ev#") {
            if self.in_pre_process_settle {
                self.pending_t0_triggers.push(canon.to_string());
                return;
            }
            let now = self.time;
            self.event_triggered_time.insert(canon.to_string(), now);
            self.wake_event_waiters(&(0, canon.to_string()));
            self.settle_combinatorial();
            return;
        }
        let unbacked = (!self.instance_event_waiters.is_empty()
            || self.local_stack.iter().any(|f| f.contains_key(canon)))
        .then(|| self.unbacked_event_key(canon));
        if self.in_pre_process_settle {
            // §9.2.2.2: waiters register during the time-0 active region.
            // Keep the name, so deferred delivery follows the existing rules.
            self.pending_t0_triggers.push(canon.to_string());
            return;
        }
        let event = self.event_triggered_time.intern(canon);
        let plan = self.named_event_plan(event);
        // §15.5.4: a process may resume after several triggers in one
        // time slot. Advance once per trigger, irrespective of aliases.
        if !self.wait_order_remaining.is_empty() {
            let fired = |id: &EventId| *id == event || plan.targets.iter().any(|t| t.stamp == *id);
            for state in self.wait_order_remaining.values_mut() {
                let Some(pending) = state else { continue };
                if pending.last().is_some_and(fired) {
                    pending.pop();
                } else if pending.iter().any(fired) {
                    *state = None;
                }
            }
        }
        if !self.static_event_merges.is_empty() {
            self.toggle_static_event_merges(canon);
        }
        for target in &plan.targets {
            // Retain scope-aware reads: subroutine frames and scope hints can
            // affect the old name lookup even though its write ID is fixed.
            let cur = self
                .get_signal_value_by_name(&target.name)
                .unwrap_or(Value::zero(1));
            let new_val = if cur.bits_first() == LogicBit::One {
                Value::zero(1)
            } else {
                Value::ones(1)
            };
            sim_dbg_eprintln!(
                "[DEBUG] firing event {} (new_val={:?}) at time {}",
                target.name,
                new_val,
                self.time
            );
            // §15.5.2: a second toggle before a drain must not hide the first.
            self.note_event_toggle(target.signal_id);
            self.fast_signal_write_id(target.signal_id, &new_val);
            self.event_triggered_time.mark(target.stamp, self.time);
            if !self.cg_named_event_waiters.is_empty() {
                let waiters = self.cg_named_event_waiters.get(&target.signal_id).cloned();
                if let Some(waiters) = waiters {
                    self.sample_event_covergroups(waiters);
                }
            }
        }
        // Unregistered and dynamic names still have a .triggered stamp.
        self.event_triggered_time.mark(event, self.time);
        // §15.5: wake `@e` on an event with no signal (a subroutine's local
        // `event e;`), parked by name in `run_process_stmts`.
        if plan.targets.is_empty()
            && let Some(key) = unbacked
        {
            let now = self.time;
            // Its `.triggered` stamp, kept apart per activation like the wait.
            self.event_triggered_time.insert(key.1.clone(), now);
            self.wake_event_waiters(&key);
        }
        // Preserve scheduler, force, VPI and combinational checkpoints. A
        // listener-only guard would skip work unrelated to this event's fanout.
        self.settle_combinatorial();
    }

    /// IEEE 1800-2017 §6.16 string methods that MUTATE the receiver
    /// (`putc`, `itoa`, `hextoa`, `octtoa`, `bintoa`, `realtoa`) plus `atoreal`.
    /// Every one of them was a silent no-op / returned 0.
    ///
    /// `recv` is the receiver expression; it is assigned back in place. Called
    /// from both the `MemberAccess` dispatch and the flattened `Ident([s, m])`
    /// one, which is how a statement like `s.putc(0, "J");` actually parses.
    pub(super) fn string_method(
        &mut self,
        recv: &Expression,
        mname: &str,
        args: &[Expression],
    ) -> Option<Value> {
        // §6.16.4 `s.putc(i, c)` and §6.16.10 `s.itoa/hextoa/octtoa/bintoa/
        // realtoa(v)` MODIFY the receiver in place. Every one of them was a
        // silent no-op.
        if mname == "putc" && args.len() == 2 {
            let mut cur = self.eval_expr(recv);
            let idx = Self::sv_int_arg(&self.eval_expr(&args[0]));
            let mut cv = self.eval_expr(&args[1]).resize_for_assign(8);
            if cv.has_xz() {
                cv = cv.to_two_state();
            }
            let ch = (cv.to_u64().unwrap_or(0) & 0xFF) as u8;
            // §6.16.4: an out-of-range index or a null character leaves the
            // string unchanged.
            if cur.sv_string_putc_in_place(i64::from(idx), ch) {
                self.assign_value(recv, &cur);
            }
            return Some(Value::zero(1));
        }
        // §6.16.6 compare/icompare — strcmp-style lexicographic difference:
        // 0 when equal, negative/positive otherwise. Neither was implemented,
        // so both returned 0 and `compare()` looked case-insensitive.
        if matches!(mname, "compare" | "icompare") && args.len() == 1 {
            let a = self.eval_expr(recv);
            let mut b = self.eval_expr(&args[0]);
            if !self.operand_has_string_type(&args[0]) && !b.is_real {
                b = b.sv_string_strip_nul();
            }
            let d = a.sv_string_cmp(&b, mname == "icompare");
            let mut v = Value::from_u64(d as u64, 32);
            v.is_signed = true;
            return Some(v);
        }
        if matches!(mname, "itoa" | "hextoa" | "octtoa" | "bintoa" | "realtoa") && args.len() == 1 {
            let v = self.eval_expr(&args[0]);
            let sv = match mname {
                "itoa" => Self::sv_int_toa(&v, 10),
                "hextoa" => Self::sv_int_toa(&v, 16),
                "octtoa" => Self::sv_int_toa(&v, 8),
                "bintoa" => Self::sv_int_toa(&v, 2),
                // §6.16.10 `realtoa`: the ASCII DECIMAL representation, which
                // is `%g` (6 significant digits, trailing zeros stripped,
                // exponent form when needed) — not `%f`. It printed
                // "11.100000" for 11.1, and "100000000000000000000.000000"
                // where 1e+20 was wanted (ivtest sv_string6).
                _ => Value::from_string(&Self::format_g(v.to_f64(), 6, false)),
            };
            self.assign_value(recv, &sv);
            return Some(Value::zero(1));
        }
        // §6.16.9 `atoreal` — the longest valid real prefix, 0.0 on no match.
        if mname == "atoreal" && args.is_empty() {
            let recv_val = self.eval_expr(recv);
            return Some(Value::from_f64(Self::sv_atoreal(&recv_val)));
        }
        None
    }
}
