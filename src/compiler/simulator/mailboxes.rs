//! Simulator mailboxes.

use super::*;
#[allow(unused_imports)]
use crate::{log_eprintln as eprintln, log_println as println};

/// Marks a queued `mbx_patterns` token so it is not taken for a struct
/// shadow id or for a small scalar message. The token also carries
/// `is_fill`, which no 64-bit message has, so a `longint` message whose
/// value matches a token is still delivered as a number.
const MBX_PATTERN_TAG: u64 = 0x5a50_0000_0000_0000;

impl Simulator {
    /// Hand a put/try_put value to a parked mailbox get/peek waiter. The assign
    /// to the waiter's destination MUST run in the WAITER's process context
    /// (its local_stack holds the get/peek's output formal), not the putter's,
    /// so the continuation's `ScopePop` output writebacks propagate the value
    /// back to the original caller. Assigning in the putter's context writes
    /// the wrong frame, so the waiter reads a stale/null handle (item data=0).
    /// Swap to the waiter's saved context, assign, re-save, restore the putter's
    /// context, then schedule the continuation.
    /// Wake processes parked in `semaphore.get()` now that the count rose,
    /// FIFO and in order (§15.3.3): a waiter is served only when the FULL
    /// count it needs is available, and it is NOT skipped in favour of a
    /// later, smaller request — that would starve a large getter.
    pub(super) fn wake_semaphore_waiters(&mut self, handle: usize) {
        loop {
            let count = self.semaphores.get(&handle).copied().unwrap_or(0);
            let next_n = self
                .semaphore_get_waiters
                .front(handle)
                .map(|w| w.n);
            match next_n {
                Some(n) if count >= n => {
                    let w = self
                        .semaphore_get_waiters
                        .pop_front(handle)
                        .unwrap();
                    *self.semaphores.get_mut(&handle).unwrap() = count - n;
                    // UVM's sequencer relies on the order that `wake_now`
                    // keeps (item_done sets the id, then
                    // pipeline_lock.put()).
                    if w.cont.is_empty() {
                        self.child_finished(w.pid);
                    } else {
                        self.wake_now(w.pid, w.cont);
                    }
                }
                _ => break,
            }
        }
    }

    /// Resume a blocked process in this time step because the running one
    /// released it: a semaphore key, a mailbox message or slot, an event of an
    /// object, `resume()`, `disable`, or the end of a process it waits for.
    ///
    /// §4.7, §9.4.3: a `wait (cond)` that an earlier write in this time step
    /// made true is already runnable. It is queued ahead of the released
    /// process, which could otherwise undo the condition before the waiter
    /// resumes.
    pub(super) fn wake_now(&mut self, pid: usize, cont: ProcCont) {
        if !self.ready_condition_waiters.is_empty() {
            self.queue_ready_condition_waiters();
        }
        self.event_queue.schedule(self.time, pid, cont);
    }

    /// Move every ready condition waiter to the event queue at the current
    /// time, in pid order, the same way `drain_condition_waiters` does.
    fn queue_ready_condition_waiters(&mut self) {
        for (cpid, cont) in self.take_ready_condition_waiters() {
            self.event_queue.schedule(self.time, cpid, cont);
        }
    }

    /// The same, ahead of what the queue holds: the children that a fork
    /// starts go to its front, and an earlier write made these runnable
    /// first.
    pub(super) fn queue_ready_condition_waiters_first(&mut self) {
        if self.ready_condition_waiters.is_empty() {
            return;
        }
        for (cpid, cont) in self.take_ready_condition_waiters().into_iter().rev() {
            self.event_queue.schedule_front(self.time, cpid, cont);
        }
    }

    fn take_ready_condition_waiters(&mut self) -> Vec<(usize, ProcCont)> {
        let ready = std::mem::take(&mut self.ready_condition_waiters);
        let mut ready: Vec<_> = ready.into_iter().collect();
        ready.sort_by_key(|&(p, _)| p);
        for &(cpid, _) in &ready {
            self.unindex_cond_waiter(cpid);
            self.cond_waiter_conditions.remove(&cpid);
        }
        ready
    }

    /// Allocate a built-in `mailbox` / `semaphore` / `weak_reference` object
    /// (§8.30, §15.3, §15.4) on the class heap and register its state;
    /// `args` are the constructor arguments.
    pub(super) fn alloc_builtin_container(&mut self, kind: &str, args: &[Expression]) -> usize {
        let handle = self.heap.push(Some(Box::new(ClassInstance::shell(
            kind.to_string(),
            self.active_instance_scope(),
        ))));
        if kind == "semaphore" {
            let n = args
                .first()
                .map(|a| self.eval_expr(a).to_u64().unwrap_or(0) as i64)
                .unwrap_or(0);
            self.semaphores.insert(handle, n);
        } else if kind == "weak_reference" {
            let referent = args
                .first()
                .map(|a| self.eval_expr(a).to_u64().unwrap_or(0) as usize)
                .unwrap_or(0);
            self.alloc_weak_reference(handle, referent);
        } else {
            self.mailboxes
                .insert(handle, std::collections::VecDeque::new());
            self.record_mailbox_bound(handle, args);
        }
        handle
    }

    pub(super) fn mailbox_decl_is_typed(&self, dt: &DataType) -> bool {
        matches!(self.resolve_dt_ref(dt), DataType::TypeReference { name, type_args, .. }
            if name.name.name == "mailbox" && !type_args.is_empty())
    }

    /// Keep the declared parameterization with the mailbox across aliases.
    pub(super) fn alloc_typed_container(
        &mut self,
        kind: &str,
        args: &[Expression],
        typed: bool,
    ) -> usize {
        let handle = self.alloc_builtin_container(kind, args);
        if kind == "mailbox" && typed {
            self.typed_mailboxes.insert(handle);
        }
        handle
    }

    pub(super) fn alloc_lvalue_container(
        &mut self,
        kind: &str,
        args: &[Expression],
        target: &Expression,
    ) -> usize {
        let typed = kind == "mailbox"
            && self
                .receiver_decl_type(target, 0)
                .is_some_and(|(dt, _)| self.mailbox_decl_is_typed(&dt));
        self.alloc_typed_container(kind, args, typed)
    }

    /// §8.30.2: register a newly constructed `std::weak_reference#(T)` instance.
    pub(super) fn alloc_weak_reference(&mut self, handle: usize, referent: usize) {
        let live_ref = if referent != 0 && self.heap.get(referent).is_some_and(|o| o.is_some()) {
            referent
        } else {
            0
        };
        self.weak_references.insert(handle, live_ref);
        if live_ref != 0 {
            self.weak_ref_by_referent
                .entry(live_ref)
                .or_default()
                .push(handle);
        }
    }

    /// §8.30.3: `weak_reference::get()` — returns the referent handle or null (0).
    pub(super) fn weak_ref_get(&self, handle: usize) -> Value {
        let referent = self.weak_references.get(&handle).copied().unwrap_or(0);
        let live = referent != 0 && self.heap.get(referent).is_some_and(|o| o.is_some());
        Value::from_u64(if live { referent as u64 } else { 0 }, 32)
    }

    /// §8.30.4: `weak_reference::clear()` — atomically clears the referent to null
    /// and wakes any `wait (wr.get() == null)` condition waiters.
    pub(super) fn weak_ref_clear(&mut self, handle: usize) {
        if let Some(slot) = self.weak_references.get_mut(&handle) {
            let old_ref = std::mem::replace(slot, 0);
            if old_ref != 0 {
                if let Some(list) = self.weak_ref_by_referent.get_mut(&old_ref) {
                    list.retain(|&h| h != handle);
                    if list.is_empty() {
                        self.weak_ref_by_referent.remove(&old_ref);
                    }
                }
                if !self.condition_waiters.is_empty() {
                    self.promote_true_ungated_waiters();
                }
            }
        }
    }

    /// §8.30.5: `static function longint get_id(T obj)` — returns 0 for null,
    /// or a unique, deterministic nonzero `longint` per live referent object.
    pub(super) fn weak_ref_get_id(&mut self, obj_arg: Option<&Expression>) -> Value {
        // §8.30.5: the single `obj` positional may be given by name
        // (`::get_id(.obj(b))`). The call-binding keeps the named arg as a
        // `NamedArg` node, which eval_expr would not treat as the handle.
        let obj_arg = obj_arg.map(|a| match &a.kind {
            ExprKind::NamedArg(n) => n
                .expr
                .as_deref()
                .unwrap_or(a),
            _ => a,
        });
        let referent = obj_arg
            .map(|a| self.eval_expr(a).to_u64().unwrap_or(0) as usize)
            .unwrap_or(0);
        let id = if referent != 0 && self.heap.get(referent).is_some_and(|o| o.is_some()) {
            if let Some(&existing) = self.weak_ref_ids.get(&referent) {
                existing
            } else {
                let id = self.next_weak_ref_id;
                self.next_weak_ref_id += 1;
                self.weak_ref_ids.insert(referent, id);
                id
            }
        } else {
            0
        };
        let mut v = Value::from_u64(id as u64, 64);
        v.is_signed = true;
        v
    }

    pub(super) fn record_mailbox_bound(&mut self, handle: usize, args: &[Expression]) {
        let bound = args
            .first()
            .map(|a| self.eval_expr(a).to_u64().unwrap_or(0) as usize)
            .unwrap_or(0);
        if bound > 0 {
            self.mailbox_bound.insert(handle, bound);
        }
    }

    pub(super) fn park_mailbox_put(&mut self, handle: usize, waiter: MailboxPutWaiter) {
        self.mailbox_put_by_pid.insert(waiter.pid, handle);
        self.mailbox_put_waiters
            .entry(handle)
            .or_default()
            .push_back(waiter);
    }

    pub(super) fn cancel_mailbox_put(&mut self, pid: usize) {
        let Some(handle) = self.mailbox_put_by_pid.remove(&pid) else {
            return;
        };
        if let Some(waiters) = self.mailbox_put_waiters.get_mut(&handle) {
            let waiter = waiters
                .iter()
                .position(|w| w.pid == pid)
                .and_then(|i| waiters.remove(i));
            if waiters.is_empty() {
                self.mailbox_put_waiters.remove(&handle);
            }
            if let Some(waiter) = waiter {
                self.discard_mailbox_pattern(&waiter.value);
            }
        }
    }

    pub(super) fn rebuild_mailbox_put_index(&mut self) {
        self.mailbox_put_by_pid.clear();
        for (&handle, waiters) in &self.mailbox_put_waiters {
            for waiter in waiters {
                self.mailbox_put_by_pid.insert(waiter.pid, handle);
            }
        }
        // An older checkpoint may still contain a cancelled producer.
        let cancelled: Vec<_> = self
            .mailbox_put_by_pid
            .keys()
            .filter(|pid| self.killed_pids.contains(pid))
            .copied()
            .collect();
        for pid in cancelled {
            self.cancel_mailbox_put(pid);
        }
        // Legacy checkpoints can contain orphaned tokens. Once restored,
        // normal delivery, cancellation and sweep release tokens directly.
        if !self.mbx_patterns.is_empty() {
            let live: HashSet<_> = self
                .mailboxes
                .values()
                .flatten()
                .chain(
                    self.mailbox_put_waiters
                        .values()
                        .flatten()
                        .map(|w| &w.value),
                )
                .filter_map(Self::mailbox_pattern_token)
                .collect();
            self.mbx_patterns.retain(|token, _| live.contains(token));
        }
    }

    pub(super) fn release_mailbox_storage(&mut self, handle: usize) {
        self.mbx_msg_kinds.remove(&handle);
        self.typed_mailboxes.remove(&handle);
        if let Some(messages) = self.mailboxes.remove(&handle) {
            for value in messages {
                self.discard_mailbox_pattern(&value);
            }
            self.mailbox_bound.remove(&handle);
        }
        if let Some(waiters) = self.mailbox_put_waiters.remove(&handle) {
            for waiter in waiters {
                self.mailbox_put_by_pid.remove(&waiter.pid);
                self.discard_mailbox_pattern(&waiter.value);
            }
        }
        self.mailbox_get_waiters.remove_handle(handle);
    }

    fn mailbox_pattern_token(value: &Value) -> Option<u64> {
        if value.width == 64 && value.is_fill {
            value.to_u64()
        } else {
            None
        }
    }

    pub(super) fn discard_mailbox_pattern(&mut self, value: &Value) {
        if let Some(token) = Self::mailbox_pattern_token(value) {
            self.mbx_patterns.remove(&token);
        }
    }

    /// §15.4.1 — a slot just freed on a bounded mailbox: admit one parked `put`
    /// (store its value, resume the producer). No-op for an unbounded mailbox or
    /// when no producer is waiting.
    pub(super) fn admit_mailbox_put_waiter(&mut self, handle: usize) {
        let bound = self.mailbox_bound.get(&handle).copied().unwrap_or(0);
        if bound == 0 {
            return;
        }
        let len = self.mailboxes.get(&handle).map(|q| q.len()).unwrap_or(0);
        if len >= bound {
            return;
        }
        if let Some(w) = self
            .mailbox_put_waiters
            .get_mut(&handle)
            .and_then(|q| q.pop_front())
        {
            self.mailbox_put_by_pid.remove(&w.pid);
            if self.mailbox_put_waiters[&handle].is_empty() {
                self.mailbox_put_waiters.remove(&handle);
            }
            self.mbx_enqueue(handle, w.value, w.kind);
            if w.cont.is_empty() {
                self.child_finished(w.pid);
            } else {
                self.wake_now(w.pid, w.cont);
            }
        }
    }

    /// §15.4: after any put, deliver queued items to parked get/peek
    /// waiters until one side runs dry. A peek delivery leaves the item in
    /// the box (so a subsequent parked GET can consume the same item — the
    /// sequencer's get_next_item peek followed by item_done's try_get); a
    /// get delivery consumes it.
    pub(super) fn drain_mailbox_get_waiters(&mut self, handle: usize) {
        loop {
            let front = match self.mailboxes.get(&handle).and_then(|q| q.front().cloned()) {
                Some(v) => v,
                None => break,
            };
            let kind = self.mbx_front_kind(handle);
            let waiter = self.mailbox_get_waiters.pop_front(handle);
            let Some(w) = waiter else { break };
            let MailboxGetWaiter {
                pid,
                lvalue,
                cont,
                is_peek,
            } = w;
            if !is_peek {
                self.mbx_dequeue(handle);
                // A consumed slot may admit a parked bounded-put producer.
                self.admit_mailbox_put_waiter(handle);
            }
            if env_set_cached!("XEZIM_MBX_DBG") {
                eprintln!(
                    "[MBX] t={} DRAIN deliver to pid={} is_peek={} handle={}",
                    self.time, pid, is_peek, handle
                );
            }
            self.deliver_to_mailbox_waiter(pid, &lvalue, front, cont, !is_peek, &kind);
        }
    }

    /// The member-wise struct an aggregate mailbox message rides in, when
    /// this argument names one. `None` for a packed struct or any scalar —
    /// those round-trip through the queued `Value` as before.
    pub(super) fn mbx_struct_arg(
        &mut self,
        arg: &Expression,
    ) -> Option<(String, crate::ast::types::StructUnionType)> {
        let name = Self::plain_ident_name(arg)?;
        let (resolved, su) = self.struct_copy_target(name.clone());
        if let Some(s) = su {
            return Some((resolved, s));
        }
        // A formal typed by a class TYPE PARAMETER — `mailbox #(T)` with
        // `put(T t)` / `get(output T t)` inside `class box #(type T)`. Its
        // declared type is the parameter NAME, which `struct_copy_target`
        // cannot resolve, so the message fell back to the scalar path and the
        // members never travelled. Resolve the binding under the active
        // specialization first.
        let dt = self.module.var_decl_types.get(&name).cloned()?;
        let DataType::TypeReference { name: tn, .. } = &dt else {
            return None;
        };
        let concrete = self.resolve_type_param_binding(&tn.name.name)?;
        let base = concrete.split('#').next().unwrap_or(&concrete).to_string();
        let tdt = self.module.typedef_types.get(&base).cloned()?;
        self.unpacked_struct_of(&tdt).map(|su| (name, su))
    }

    /// Copy an unpacked-struct message into a shadow variable; the returned
    /// value is the id that names it, to be queued in the message's place.
    pub(super) fn mbx_stash_struct(
        &mut self,
        src: &str,
        su: &crate::ast::types::StructUnionType,
    ) -> Value {
        let id = match self.mbx_free_ids.pop() {
            Some(id) => id,
            None => {
                self.mbx_msg_seq += 1;
                self.mbx_msg_seq
            }
        };
        let shadow = format!("__mbx_msg_{id}");
        self.copy_unpacked_struct(&shadow, src, su);
        Value::from_u64(id, 64)
    }

    /// Copy a stashed message out into `dst`. Read-only in the stash, so a
    /// `peek` can run any number of times before the message is consumed.
    pub(super) fn mbx_unstash_struct(
        &mut self,
        dst: &str,
        su: &crate::ast::types::StructUnionType,
        tok: &Value,
    ) -> bool {
        let Some(id) = tok.to_u64() else {
            return false;
        };
        if id == 0 {
            return false;
        }
        let shadow = format!("__mbx_msg_{id}");
        self.copy_unpacked_struct(dst, &shadow, su);
        true
    }

    /// A consumed slot releases its shadow id for the next `put`.
    pub(super) fn mbx_release_msg(&mut self, tok: &Value) {
        if let Some(id) = tok.to_u64() {
            if id != 0 && !self.mbx_free_ids.contains(&id) {
                self.mbx_free_ids.push(id);
            }
        }
    }

    /// The value a mailbox `put` queues for `arg`: an unpacked struct is
    /// stashed member-wise and queued as its shadow id, and an assignment
    /// pattern is queued as a `mbx_patterns` token.
    pub(super) fn mbx_message(&mut self, arg: &Expression) -> Value {
        if let ExprKind::AssignmentPattern(items) = &self.unpacked_pattern(arg).kind {
            if !items.is_empty() {
                let items = self.snapshot_pattern_items(items, arg.span);
                self.mbx_msg_seq += 1;
                let tok = MBX_PATTERN_TAG | self.mbx_msg_seq;
                self.mbx_patterns.insert(tok, items);
                let mut v = Value::from_u64(tok, 64);
                v.is_fill = true;
                return v;
            }
        }
        match self.mbx_struct_arg(arg) {
            Some((src, su)) => self.mbx_stash_struct(&src, &su),
            None => self.eval_expr(arg),
        }
    }

    /// `items` with every leaf expression replaced by a literal of its value
    /// now (IEEE 1800-2017 §15.4.3, §13.5.1: `put` takes the message by value
    /// at the call). Nested patterns keep their shape and `name:` /
    /// `default:` keys, so the copy can still be spread by member name into
    /// whatever type receives it.
    fn snapshot_pattern_items(
        &mut self,
        items: &[AssignmentPatternItem],
        span: crate::ast::Span,
    ) -> Vec<AssignmentPatternItem> {
        items
            .iter()
            .map(|item| match item {
                AssignmentPatternItem::Ordered(e) => {
                    AssignmentPatternItem::Ordered(self.snapshot_pattern_leaf(e, span))
                }
                AssignmentPatternItem::Named(n, e) => {
                    AssignmentPatternItem::Named(n.clone(), self.snapshot_pattern_leaf(e, span))
                }
                AssignmentPatternItem::Typed(t, e) => {
                    AssignmentPatternItem::Typed(t.clone(), self.snapshot_pattern_leaf(e, span))
                }
                AssignmentPatternItem::Default(e) => {
                    AssignmentPatternItem::Default(self.snapshot_pattern_leaf(e, span))
                }
                AssignmentPatternItem::Keyed(k, e) => AssignmentPatternItem::Keyed(
                    self.snapshot_pattern_leaf(k, span),
                    self.snapshot_pattern_leaf(e, span),
                ),
            })
            .collect()
    }

    fn snapshot_pattern_leaf(&mut self, e: &Expression, span: crate::ast::Span) -> Expression {
        if let ExprKind::AssignmentPattern(sub) = &self.unpacked_pattern(e).kind {
            return Expression::new(
                ExprKind::AssignmentPattern(self.snapshot_pattern_items(sub, span)),
                span,
            );
        }
        if matches!(e.kind, ExprKind::Number(_)) {
            return e.clone();
        }
        let v = self.eval_expr(e);
        let lit = if v.is_real {
            NumberLiteral::Real(v.to_f64())
        } else {
            NumberLiteral::Integer {
                size: Some(v.width.max(1)),
                signed: v.is_signed,
                base: NumberBase::Binary,
                value: v.to_bin(),
                cached_val: crate::ast::cache::LiteralCache::new(None),
            }
        };
        Expression::new(ExprKind::Number(Box::new(lit)), span)
    }

    /// Deliver a pattern message (see `mbx_message`) as `lvalue = '{...}`, so
    /// the destination's type gives the pattern its context. `false` when `v`
    /// is not a pattern token.
    fn mbx_deliver_pattern(&mut self, lvalue: &Expression, v: &Value, consume: bool) -> bool {
        let Some(tok) = Self::mailbox_pattern_token(v) else {
            return false;
        };
        let Some(items) = (if consume {
            self.mbx_patterns.remove(&tok)
        } else {
            self.mbx_patterns.get(&tok).cloned()
        }) else {
            return false;
        };
        let span = lvalue.span;
        self.exec_statement(&Statement::new(
            StatementKind::BlockingAssign {
                lvalue: lvalue.clone(),
                rvalue: Expression::new(ExprKind::AssignmentPattern(items), span),
            },
            span,
        ));
        true
    }

    /// Captured message syntax can be the only owner of a class handle.
    /// The token itself is not that handle (§8.7 / §15.4.3).
    pub(super) fn mbx_pattern_items(&self, value: &Value) -> Option<&[AssignmentPatternItem]> {
        self.mbx_patterns
            .get(&Self::mailbox_pattern_token(value)?)
            .map(Vec::as_slice)
    }

    /// Write one delivered message into a parked waiter's lvalue, taking the
    /// aggregate path when the destination is an unpacked struct. Must run
    /// with the waiter's process context restored, so the lvalue's frame-local
    /// name resolves to that process's storage. A `consume`d (`get`, not
    /// `peek`) struct message frees its stash id; only a struct destination
    /// says the value IS one — a scalar message's value is not an id.
    pub(super) fn mbx_assign_delivered(
        &mut self,
        lvalue: &Expression,
        v: &Value,
        consume: bool,
        kind: &mailbox_types::MbxMsgKind,
    ) {
        let folded = Self::lvalue_has_incdec_index(lvalue)
            .then(|| self.rewrite_lvalue_index_side_effects(lvalue))
            .flatten();
        let lvalue = folded.as_ref().unwrap_or(lvalue);
        if self.mbx_deliver_pattern(lvalue, v, consume) {
            return;
        }
        if let Some((dst, su)) = self.mbx_struct_arg(lvalue) {
            self.mbx_unstash_struct(&dst, &su, v);
            if consume {
                self.mbx_release_msg(v);
            }
            return;
        }
        // §6.16, §15.4.2: a `string` destination is dynamically sized, so
        // the delivered message must not be resized to a destination width:
        // `infer_lhs_width` reports the CURRENT contents' width for a
        // subroutine local (an empty local resized the message to one bit,
        // silently delivering ""), a 32-bit default for a class property
        // (only the last four characters survived), and the fixed signal
        // width for a module variable. Integral destinations keep the
        // resize, so an untyped mailbox still truncates/extends per
        // assignment semantics.
        if self.lvalue_is_string_target(lvalue) {
            // §6.16: assigning an integral value to a `string` drops
            // every NUL byte, embedded and trailing included — the same
            // conversion a blocking assignment makes. A message that
            // was put as a `string` keeps its NULs (they are content,
            // e.g. from %u), so the queued type decides.
            if *kind != mailbox_types::MbxMsgKind::String && !v.is_real {
                let stripped = v.sv_string_strip_nul();
                self.assign_value(lvalue, &stripped);
            } else {
                self.assign_value(lvalue, v);
            }
            return;
        }
        let width = self.infer_lhs_width(lvalue);
        self.assign_value(lvalue, &v.resize(width));
    }

    pub(super) fn deliver_to_mailbox_waiter(
        &mut self,
        pid: usize,
        lvalue: &Expression,
        v: Value,
        cont: ProcCont,
        consume: bool,
        kind: &mailbox_types::MbxMsgKind,
    ) {
        if let Some(ctx) = self.process_contexts.remove(&pid) {
            let saved = self.take_process_context();
            self.restore_process_context(ctx);
            self.mbx_assign_delivered(lvalue, &v, consume, kind);
            let ctx = self.take_process_context();
            self.process_contexts.insert(pid, ctx);
            self.restore_process_context(saved);
        } else {
            self.mbx_assign_delivered(lvalue, &v, consume, kind);
        }
        // §9.3.2: even a terminal get must pass through the fork-frame
        // merge before join observes the captured output variable.
        if !cont.is_empty() || self.fork_baselines.contains_key(&pid) {
            self.wake_now(pid, cont);
        } else {
            self.child_finished(pid);
        }
    }
}
