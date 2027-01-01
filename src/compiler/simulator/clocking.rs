//! Simulator clocking.

use super::*;
#[allow(unused_imports)]
use crate::{log_eprintln as eprintln, log_println as println};

/// An unpacked-array clocking input: its block's key, its name in the block,
/// the net it samples and its number of unpacked dimensions.
pub(super) struct ClockingArray {
    pub(super) cb: String,
    pub(super) vis: String,
    pub(super) net: String,
    pub(super) dims: usize,
}

impl ClockingArray {
    /// The hidden sample's name without a select.
    pub(super) fn sample(&self) -> String {
        format!("{}{}.{}", CB_SAMPLE_PREFIX, self.cb, self.vis)
    }
}

impl Simulator {
    /// §9.4.2, Table 9-2: edges use the clock's least significant bit,
    /// including transitions to and from X/Z. An unqualified event observes
    /// either change between the four scalar states.
    fn clocking_transition(edge: EdgeKind, prev: u8, cur: u8) -> bool {
        match edge {
            EdgeKind::Posedge => (prev == 0 && cur != 0) || (prev >= 2 && cur == 1),
            EdgeKind::Negedge => (prev == 1 && cur != 1) || (prev >= 2 && cur == 0),
            _ => prev != cur,
        }
    }

    pub(super) fn clocking_level(value: &Value) -> u8 {
        match value.get_bit(0) {
            LogicBit::Zero => 0,
            LogicBit::One => 1,
            LogicBit::X => 2,
            LogicBit::Z => 3,
        }
    }
    /// §14.16: commit a clocking drive of a SELECT of an output clockvar
    /// (`cb.v[2] <= 1`, `cb.u[1] <= 1`) after `skew` ticks, as a nonblocking
    /// update of just the selected bits or element. `target` is the net with
    /// the drive's indices frozen when it executed.
    pub(super) fn drive_clocking_select(&mut self, target: &Expression, val: Value, skew: u64) {
        // §14.16.2: drives of one output that mature together take effect
        // in the order they were issued. A whole drive of the output issued
        // before this one and maturing with it waits in `delayed_updates`,
        // which commits apart from the nonblocking updates (after them, at
        // the current time), so it moves into the nonblocking queue ahead of
        // this drive. This drive is recorded so a whole drive issued after
        // it queues behind it (`schedule_clocking_update`).
        let mut again = None;
        if let Some(id) = self.clocking_select_signal(target) {
            let when = self.time.saturating_add(skew);
            let mut moved = false;
            for value in self.take_clocking_whole_drives(id, when) {
                self.queue_clocking_whole_nba(id, value, skew);
                moved = true;
            }
            let now = self.time;
            self.clocking_select_due.retain(|&(t, _)| t >= now);
            if moved || self.clocking_select_due.contains(&(when, id)) {
                again = Some(id);
            }
            self.clocking_select_due.push((when, id));
        }
        self.exec_nba_leaf_direct(target, val, skew);
        if let Some(id) = again {
            self.supersede_clocking_drives(id, skew);
        }
    }

    /// §14.16.2: when synchronous drives of one output mature in the same
    /// time step, "the last value is the only value driven". Each drive is a
    /// nonblocking update of the bits it selects, or of the whole output, so
    /// two drives that select some of the same bits (`cb.e[0] <= 1;
    /// cb.e[0] <= 0;`, `cb.e[1:0] <= 2'b01; cb.e[0] <= 0;`, `cb.e[0] <= 1;
    /// cb.e <= 0;`) changed those bits twice in that step and woke `@(e)`
    /// with the value unchanged. In the earlier updates of signal `id` that
    /// mature with the last one queued, each bit the last one writes takes
    /// its value, so every bit changes at most once, to its last value, and
    /// the bits that no later drive selects keep the earlier drives' values.
    /// Only reached when another drive of the output is due at the same time.
    pub(super) fn supersede_clocking_drives(&mut self, id: usize, skew: u64) {
        let when = self.time.saturating_add(skew);
        let delayed = skew > 0;
        // The updates of signal `id` that commit in that step, in commit
        // order: with no skew, those of `nba_fast`, which can hold a bit
        // select, and of the nonblocking queue, as `apply_nba` interleaves
        // them. Indices only: the targets stay in the queue and are lent to
        // `queued_drive_range` (a drive runs this on every clock edge).
        let mut picked: Vec<NbaSlot> = Vec::new();
        if delayed {
            // The unified delayed-NBA map is ordered by (due_time, seq); only
            // the due-now window matters, and within it only partial entries
            // select bits (a whole write is handled as a plain whole drive).
            for (&(t, seq), payload) in self.delayed_nba_map.iter() {
                if t == when {
                    if let DelayedNba::Partial(e) = payload
                        && self.nba_entry_writes(e, id)
                    {
                        picked.push(NbaSlot::Delayed((t, seq)));
                    }
                } else if t > when {
                    break;
                }
            }
        } else {
            for (i, e) in self.nba_fast.iter().enumerate() {
                if e.signal_id == id {
                    picked.push(NbaSlot::Fast(i));
                }
            }
            for i in 0..self.nba_queue.len() {
                if self.nba_entry_writes(&self.nba_queue[i], id) {
                    picked.push(NbaSlot::Queue(i));
                }
            }
            // `nba_queue_after[i]` counts the `nba_fast` entries scheduled
            // before `Queue(i)`, so with a count of `n` it commits after
            // `Fast(n - 1)` and before `Fast(n)`: at equal keys the queued
            // write goes first. The sort is stable, so queued writes with one
            // count keep their own order.
            picked.sort_by_key(|slot| match *slot {
                NbaSlot::Fast(i) => (i, 1),
                NbaSlot::Queue(i) => (self.nba_queue_after[i] as usize, 0),
                NbaSlot::Delayed(_) => (0, 0),
            });
        }
        let Some((&last, earlier)) = picked.split_last() else {
            return;
        };
        if earlier.is_empty() {
            return;
        }
        let Some((last_id, last_lo, last_w, last_bits)) = self.queued_drive_range(last) else {
            return;
        };
        if last_id != id {
            return;
        }
        let last_value = self.nba_slot_value(last).resize(last_w);
        // A bit select in `nba_fast` holds the whole signal's value and
        // writes the bits of its mask alone.
        let last_mask = match last {
            NbaSlot::Fast(i) => self.nba_fast[i].mask.clone(),
            _ => None,
        };
        let last_hi = last_lo + last_w;
        for &slot in earlier {
            let Some((eid, lo, w, bits)) = self.queued_drive_range(slot) else {
                continue;
            };
            if eid != id {
                continue;
            }
            // A select whose bits are not known (an element of a packed array,
            // say) is superseded only by a drive of the same select, whole.
            if !(bits && last_bits) {
                if (lo, w) == (last_lo, last_w) && last_mask.is_none() {
                    *self.nba_slot_value(slot) = last_value.clone();
                }
                continue;
            }
            let (from, to) = (lo.max(last_lo), (lo + w).min(last_hi));
            if from >= to {
                continue;
            }
            let value = self.nba_slot_value(slot);
            let mut merged = value.resize(w);
            for bit in from..to {
                if last_mask
                    .as_ref()
                    .is_some_and(|m| m.get_bit_code(bit as usize) == 0)
                {
                    continue;
                }
                merged.set_bit(
                    (bit - lo) as usize,
                    last_value.get_bit((bit - last_lo) as usize),
                );
            }
            *value = merged;
        }
    }

    /// §7.4.1, §11.5.1: the physical bits a constant bit- or part-select of
    /// a plain vector drives, as `(signal, low bit, width, true)`. A select's
    /// value has its least significant bit at the lowest physical bit it
    /// covers, so `w[0:1]` of `logic [0:3] w` covers bits 2 and 3, and bit 0
    /// of its value is `w[1]`. Any other select (an element of a packed
    /// array) gives its raw index range (`delayed_lhs_select_range`) with
    /// `false`, which only an identical select supersedes.
    pub(super) fn drive_select_bits(&mut self, lhs: &Expression) -> Option<(usize, u32, u32, bool)> {
        let (base, a, b) = match &lhs.kind {
            ExprKind::RangeSelect(bx_range_select) => {let (expr, left, right, kind) = (&bx_range_select.expr, &bx_range_select.left, &bx_range_select.right, &bx_range_select.kind);
                let l = self.eval_expr(left).to_i64()?;
                let r = self.eval_expr(right).to_i64()?;
                match kind {
                    RangeKind::Constant => (expr, l, r),
                    RangeKind::IndexedUp if r > 0 => (expr, l, l + r - 1),
                    RangeKind::IndexedDown if r > 0 => (expr, l, l - r + 1),
                    _ => return None,
                }
            }
            ExprKind::Index { expr, index } => {
                let i = self.eval_expr(index).to_i64()?;
                (expr, i, i)
            }
            _ => return None,
        };
        if let ExprKind::Ident(h) = &base.kind
            && h.path.iter().all(|s| s.selects.is_empty())
            && let Some(id) = self.get_lhs_signal_id(base)
        {
            let width = self.signal_widths[id];
            if let Some(dim) =
                super::event_bits::vector_decl_dim(&self.module, self.name_for_id(id), width)
            {
                let pa = super::event_bits::label_to_phys(dim, a);
                let pb = super::event_bits::label_to_phys(dim, b);
                let (lo, hi) = (pa.min(pb), pa.max(pb));
                if lo < 0 || hi >= width as i64 {
                    return None;
                }
                return Some((id, lo as u32, (hi - lo + 1) as u32, true));
            }
        }
        let (id, lo, w) = self.delayed_lhs_select_range(lhs)?;
        Some((id, lo, w, false))
    }

    /// The value queued update `slot` writes.
    fn nba_slot_value(&mut self, slot: NbaSlot) -> &mut Value {
        match slot {
            NbaSlot::Fast(i) => &mut self.nba_fast[i].value,
            NbaSlot::Queue(i) => &mut self.nba_queue[i].value,
            NbaSlot::Delayed(key) => match self.delayed_nba_map.get_mut(&key) {
                Some(DelayedNba::Partial(e)) => &mut e.value,
                Some(DelayedNba::Whole { val, .. }) => val,
                // A `Delayed` slot is always (and only) built from a scanned
                // `DelayedNba::Partial` entry, so a missing key cannot occur.
                None => unreachable!("delayed NbaSlot key vanished"),
            },
        }
    }

    /// Whether queued update `e` writes bits of signal `id` as a plain
    /// vector: a select of it or the whole of it, outside any class object,
    /// call frame, static local or element list.
    fn nba_entry_writes(&self, e: &NbaEntry, id: usize) -> bool {
        let s = match &e.slow {
            None => return e.resolved_id == Some(id),
            Some(s) => s,
        };
        if s.elements.is_some()
            || s.struct_pattern.is_some()
            || s.static_key.is_some()
            || s.static_slice.is_some()
            || s.this_handle.is_some()
            || s.root_frame.is_some()
        {
            return false;
        }
        match &s.lhs {
            None => e.resolved_id == Some(id),
            Some(l) => {
                let base = Self::select_chain_base(l).unwrap_or(l);
                self.get_lhs_signal_id(base) == Some(id)
            }
        }
    }

    /// The signal, low bit and width that queued update `slot` writes: its
    /// select's (`drive_select_bits`), or the whole signal's, and whether
    /// those are physical bits. The target is read in place: it is taken out
    /// of the entry for the call and put back.
    fn queued_drive_range(&mut self, slot: NbaSlot) -> Option<(usize, u32, u32, bool)> {
        let whole = |sim: &Self, id: usize| Some((id, 0, sim.signal_widths[id] as u32, true));
        let entry = match slot {
            NbaSlot::Fast(i) => {
                let id = self.nba_fast[i].signal_id;
                return whole(self, id);
            }
            NbaSlot::Queue(i) => &mut self.nba_queue[i],
            NbaSlot::Delayed(key) => {
                // A whole-signal delayed write drives the whole signal; read
                // the id out and END the map borrow before `whole(self, …)`
                // re-borrows immutably.
                if let Some(DelayedNba::Whole { id, .. }) = self.delayed_nba_map.get(&key) {
                    let id = *id;
                    return whole(self, id);
                }
                match self.delayed_nba_map.get_mut(&key) {
                    Some(DelayedNba::Partial(e)) => e,
                    Some(DelayedNba::Whole { .. }) => unreachable!(),
                    None => unreachable!("delayed NbaSlot key vanished"),
                }
            }
        };
        let (lhs, resolved) = (
            entry.slow.as_mut().and_then(|s| s.lhs.take()),
            entry.resolved_id,
        );
        let range = match &lhs {
            None => resolved.and_then(|id| whole(self, id)),
            Some(l) => match &l.kind {
                ExprKind::Ident(h) if h.path.iter().all(|s| s.selects.is_empty()) => {
                    self.get_lhs_signal_id(l).and_then(|id| whole(self, id))
                }
                ExprKind::Ident(_) => None,
                _ => self.drive_select_bits(l),
            },
        };
        match slot {
            NbaSlot::Queue(i) => {
                if let Some(s) = self.nba_queue[i].slow.as_mut() {
                    s.lhs = lhs;
                }
            }
            NbaSlot::Delayed(key) => {
                if let Some(DelayedNba::Partial(e)) = self.delayed_nba_map.get_mut(&key) {
                    if let Some(s) = e.slow.as_mut() {
                        s.lhs = lhs;
                    }
                }
            }
            NbaSlot::Fast(_) => {}
        }
        range
    }

    /// §14.3: the element signals (`net[i]`, with their select `[i]`) of
    /// clockvar net `net` when it is an unpacked array, which has no signal
    /// under its own name; `None` for any other net.
    pub(super) fn clocking_array_elems(&self, net: &str) -> Option<Vec<(String, String)>> {
        if self.signal_name_to_id.contains_key(net) {
            return None;
        }
        let sels = Self::clocking_array_selects(&self.module, net).or_else(|| {
            let (lo, hi, _) = self.array_bounds_opt(net)?;
            Some((lo..=hi).map(|i| format!("[{i}]")).collect())
        })?;
        Some(
            sels.into_iter()
                .map(|s| {
                    let elem = format!("{net}{s}");
                    (s, elem)
                })
                .collect(),
        )
    }

    /// The selects (`[1]`, `[1][0]`) of every element of the fixed unpacked
    /// array `net`.
    pub(super) fn clocking_array_selects(
        module: &ElaboratedModule,
        net: &str,
    ) -> Option<Vec<String>> {
        let dims: Vec<(i64, i64)> = if let Some(&(lo, hi, _)) = module.arrays.get(net) {
            vec![(lo, hi)]
        } else if let Some(&(a, b, _)) = module.arrays_2d.get(net) {
            vec![a, b]
        } else {
            module.arrays_nd.get(net)?.0.clone()
        };
        let mut out = vec![String::new()];
        for (lo, hi) in dims {
            out = out
                .iter()
                .flat_map(|s| (lo..=hi).map(move |i| format!("{s}[{i}]")))
                .collect();
        }
        Some(out)
    }

    /// The hidden sample `net`, the clock or the source of an input of a
    /// clocking block declared in `scope`, names when it is an input of
    /// another block (`c1.a`), else `None`.
    pub(super) fn clocking_net_sample(&self, net: &str, scope: Option<&str>) -> Option<String> {
        if self.signal_name_to_id.contains_key(net) {
            return None;
        }
        let (block, input) = net.rsplit_once('.')?;
        let sample = |block: &str| {
            let decl = self.module.clocking_blocks.get(block)?;
            decl.signals.iter().find(|s| {
                !matches!(s.direction, crate::ast::types::PortDirection::Output)
                    && s.name.name.rsplit('.').next() == Some(input)
            })?;
            let mirror = Self::clocking_mirror_name(&self.module, block, input);
            self.signal_name_to_id
                .contains_key(mirror.as_str())
                .then_some(mirror)
        };
        sample(block)
            .or_else(|| {
                self.scopes_to_instance(scope?)
                    .find_map(|s| sample(&format!("{s}.{block}")))
            })
            .or_else(|| {
                let segs: Vec<&str> = block.split('.').collect();
                sample(&Self::rooted_clocking_key(&self.module, &segs)?)
            })
    }

    /// The net a clocking signal is bound to (§14.3 renaming included).
    pub(super) fn clocking_signal_net(sig: &crate::ast::decl::ClockingSignal) -> String {
        sig.bound_to
            .as_ref()
            .and_then(Self::flatten_member_path)
            .map(|segs| segs.join("."))
            .unwrap_or_else(|| sig.name.name.clone())
    }

    /// §14.13: a select chain over an unpacked-array clocking input
    /// (`cb.v[1]`, `gen[0].cb.v[i][2]`): the input, the chain's indices,
    /// outermost dimension first, and whether they are the whole chain. A
    /// part select or a member ends the indices.
    pub(super) fn clocking_array_chain<'e>(
        &self,
        e: &'e Expression,
    ) -> Option<(ClockingArray, Vec<&'e Expression>, bool)> {
        if self.clocking_array_leaves.is_empty() {
            return None;
        }
        let mut indices: Vec<&Expression> = Vec::new();
        let mut exact = true;
        let mut cur = Self::peel_parens(e);
        loop {
            match &cur.kind {
                ExprKind::Index { expr, index } => {
                    indices.push(index);
                    cur = expr;
                }
                ExprKind::RangeSelect(r) => {
                    indices.clear();
                    exact = false;
                    cur = &r.expr;
                }
                // A member of a packed structure element (`cb.v[1].x`).
                ExprKind::MemberAccess(m) if matches!(m.expr.kind, ExprKind::Index { .. }) => {
                    if Self::clocking_term_segs(cur).is_some_and(|segs| {
                        let segs: Vec<&str> = segs.iter().map(String::as_str).collect();
                        self.clocking_array_base(&segs).is_some()
                    }) {
                        break;
                    }
                    indices.clear();
                    exact = false;
                    cur = &m.expr;
                }
                _ => break,
            }
        }
        indices.reverse();
        let segs: Vec<String> = match &cur.kind {
            // The flat spelling, with the selects on the segments. The array
            // can be followed by a member of its element (`cb.v[1].x`).
            ExprKind::Ident(h) => {
                let last = h.path.len() - 1;
                let at = (1..=last).find(|&k| {
                    self.clocking_array_leaves.contains(h.path[k].name.name.as_str())
                        && (k == last || !h.path[k].selects.is_empty())
                })?;
                if at < last {
                    indices.clear();
                    exact = false;
                }
                let mut head: Vec<&Expression> = h.path[at].selects.iter().collect();
                head.extend(indices);
                indices = head;
                let mut segs = Vec::with_capacity(at + 1);
                for (k, seg) in h.path[..=at].iter().enumerate() {
                    let mut name = seg.name.name.clone();
                    if k < at {
                        for select in &seg.selects {
                            use std::fmt::Write as _;
                            let _ = write!(name, "[{}]", Self::try_const_u64(select)?);
                        }
                    }
                    segs.push(name);
                }
                segs
            }
            _ => Self::flatten_member_path(cur).or_else(|| Self::clocking_term_segs(cur))?,
        };
        let segs: Vec<&str> = segs.iter().map(String::as_str).collect();
        Some((self.clocking_array_base(&segs)?, indices, exact))
    }

    fn clocking_array_base(&self, segs: &[&str]) -> Option<ClockingArray> {
        let (leaf, owner) = segs.split_last()?;
        if !self.clocking_array_leaves.contains(*leaf) {
            return None;
        }
        // §23.8: a local handle or class property can hide a bare block
        // name. Leave its array members to ordinary object lookup.
        if let [name] = owner
            && self.data_name_shadows_iface(name)
        {
            return None;
        }
        let cb = self.resolve_clocking_key(owner)?;
        let signals = &self.module.clocking_blocks.get(&cb)?.signals;
        let sig = signals.iter().find(|s| s.name.name == *leaf).or_else(|| {
            signals
                .iter()
                .find(|s| s.name.name.rsplit('.').next() == Some(*leaf))
        })?;
        let net = Self::clocking_signal_net(sig);
        let m = &self.module;
        let dims = if m.arrays.contains_key(&net) {
            1
        } else if m.arrays_2d.contains_key(&net) {
            2
        } else {
            m.arrays_nd.get(&net)?.0.len()
        };
        Some(ClockingArray {
            cb,
            vis: sig.name.name.clone(),
            net,
            dims,
        })
    }

    /// Hand `f` every element of an array clocking input among the operands
    /// of `e`.
    pub(super) fn clocking_array_operands<'e>(
        &self,
        e: &'e Expression,
        f: &mut impl FnMut(&'e Expression),
    ) {
        if self.clocking_array_leaves.is_empty() {
            return;
        }
        if self.clocking_array_chain(e).is_some() {
            return f(e);
        }
        match &e.kind {
            ExprKind::Paren(x) | ExprKind::Unary { operand: x, .. } => {
                self.clocking_array_operands(x, f)
            }
            ExprKind::Binary { left, right, .. } => {
                self.clocking_array_operands(left, f);
                self.clocking_array_operands(right, f);
            }
            ExprKind::Conditional { condition, then_expr, else_expr } => {
                self.clocking_array_operands(condition, f);
                self.clocking_array_operands(then_expr, f);
                self.clocking_array_operands(else_expr, f);
            }
            ExprKind::Concatenation(parts) => {
                parts.iter().for_each(|x| self.clocking_array_operands(x, f));
            }
            ExprKind::SystemCall(call) => {
                call.args.iter().for_each(|x| self.clocking_array_operands(x, f));
            }
            _ => {}
        }
    }

    /// §14.13: the hidden sample signal of the clocking input that `e` reads,
    /// whole (`cb.sig`) or a member of it (`cb.s.v`). It is written at the
    /// block's clocking event, and only when the sample changes. `None` when
    /// `e` names no clocking input or selects from one, and for an input whose
    /// sample that signal may not hold in full: an array (each element has a
    /// signal of its own), one bound to an expression or to a select of a net,
    /// a real or a string.
    pub(super) fn clocking_sample_signal(&self, e: &Expression) -> Option<usize> {
        if self.clocking_meta.is_empty() {
            return None;
        }
        let names = Self::flatten_member_path(e).filter(|names| names.len() > 1)?;
        let segs: Vec<&str> = names.iter().map(String::as_str).collect();
        let (cb, at) = match self.resolve_clocking_key(&segs[..segs.len() - 1]) {
            Some(cb) => (cb, segs.len() - 1),
            None => self.clocking_member_split(&segs)?,
        };
        if at == 1 && self.names_visible_variable(segs[0]) {
            return None;
        }
        let (_, sigs) = self.clocking_meta.get(&cb)?;
        let named = |vis: &str| vis == segs[at] || vis.rsplit('.').next() == Some(segs[at]);
        let names = self.clocking_vis.get(&cb)?;
        let mut inputs = names.iter().zip(sigs).filter(|(v, _)| named(v));
        let (vis, (net, is_input)) = inputs.next()?;
        let to_exprs = self.clocking_sig_bound_expr.get(&cb);
        let to_selects = self.clocking_sig_bound_sel.get(&cb);
        if !*is_input
            || to_exprs.is_some_and(|m| m.contains_key(vis))
            || to_selects.is_some_and(|m| m.contains_key(vis))
            || inputs.next().is_some()
            || !self.clocking_snapshots.contains_key(&cb)
        {
            return None;
        }
        let &net = self.signal_name_to_id.get(net.as_str())?;
        let sample = format!("{CB_SAMPLE_PREFIX}{cb}.{vis}");
        let &sample = self.signal_name_to_id.get(sample.as_str())?;
        let plain = |flags: &[bool]| flags.get(net) != Some(&true);
        (plain(&self.signal_real)
            && plain(&self.signal_is_string)
            && self.signal_widths[sample] == self.signal_widths[net])
            .then_some(sample)
    }

    /// §14.13, §9.4.2: the terms of an event on `e`, an element of an
    /// unpacked-array clocking input or bits of one, and whether the one term
    /// is the whole element. The event is on the element's sample, which
    /// changes at the clocking event only.
    pub(super) fn clocking_array_event(
        &self,
        e: &Expression,
        edge: EdgeKind,
        iff: Option<Rc<Expression>>,
    ) -> Option<(Vec<Sensitivity>, bool)> {
        let (array, indices, exact) = self.clocking_array_chain(e)?;
        let base = array.sample();
        let term = |signal_name: String| Sensitivity {
            signal_name,
            edge,
            iff: iff.clone(),
            value_of: None,
        };
        // Every index constant: the one element, whose own sample carries
        // the edge unless a further select picks bits of it.
        if indices.len() >= array.dims
            && let Some(elem) =
                indices[..array.dims]
                    .iter()
                    .try_fold(base.clone(), |elem, index| {
                        let i = Self::constant_array_index(index, &self.module)?;
                        Some(format!("{elem}[{i}]"))
                    })
            && self.signal_name_to_id.contains_key(elem.as_str())
        {
            return Some((vec![term(elem)], exact && indices.len() == array.dims));
        }
        let mut out: Vec<Sensitivity> = Self::clocking_array_selects(&self.module, &array.net)?
            .into_iter()
            .map(|sel| term(format!("{base}{sel}")))
            .collect();
        for index in indices {
            if matches!(index.kind, ExprKind::Number(_)) {
                continue;
            }
            let on_index = EventControl::EventExpr(vec![crate::ast::stmt::EventExpr {
                edge: None,
                expr: index.clone(),
                iff: None,
                span: index.span,
            }]);
            for s in self.event_to_sens(&on_index) {
                if self.signal_name_to_id.contains_key(s.signal_name.as_str()) {
                    out.push(term(s.signal_name));
                }
            }
        }
        Some((out, false))
    }

    /// The edge and post-edge delay of a §14.3 edge output skew
    /// (`output negedge`, `output negedge #d`) of clockvar `raw` of block
    /// `cb`, or None when its skew is a plain delay.
    pub(super) fn clocking_drive_edge(&self, cb: &str, raw: &str) -> Option<(EdgeKind, u64)> {
        // §14.4: aliases of one net may declare different skews. Pending
        // drives retain their original clockvar, rather than recovering an
        // arbitrary alias from the shared physical net.
        let clockvar = Self::clockvar_key(raw);
        if let Some(e) = self
            .clocking_sig_out_edge
            .get(cb)
            .and_then(|m| m.get(clockvar))
        {
            let d = self
                .clocking_sig_out_skew
                .get(cb)
                .and_then(|m| m.get(clockvar));
            return e.map(|e| (e, d.copied().unwrap_or(0)));
        }
        let e = self.clocking_out_edge.get(cb).copied()?;
        Some((e, self.clocking_out_skew.get(cb).copied().unwrap_or(0)))
    }

    /// §14.4: the delay of a plain output skew of clockvar `raw` of block `cb`.
    pub(super) fn clocking_drive_skew(&self, cb: &str, raw: &str) -> u64 {
        self.clocking_sig_out_skew
            .get(cb)
            .and_then(|m| m.get(Self::clockvar_key(raw)))
            .or_else(|| self.clocking_out_skew.get(cb))
            .copied()
            .unwrap_or(0)
    }

    /// The key of a clockvar in the skew tables of its block. The block of an
    /// instance or of a generate block names a clockvar by the path of its
    /// signal (`i.o`), and a drive by the clockvar's own name (`o`).
    pub(super) fn clockvar_key(name: &str) -> &str {
        name.rsplit('.').next().unwrap_or(name)
    }

    /// Assign a clocking output's net now, with the width and signedness
    /// handling of a procedural assignment.
    fn drive_clocking_net(&mut self, net: &str, val: &Value) {
        let lval = Expression::new(
            ExprKind::Ident(Box::new(crate::ast::expr::HierarchicalIdentifier {
                root: None,
                module_scoped: false,
                path: vec![crate::ast::expr::HierPathSegment {
                    name: crate::ast::Identifier {
                        name: net.to_string(),
                        span: crate::ast::Span::dummy(),
                    },
                    selects: Vec::new(),
                    scoped: false,
                }],
                span: crate::ast::Span::dummy(),
                cached_signal_id: crate::ast::cache::SignalCache::new(None),
                cached_resolved_name: crate::ast::cache::NameCache::new(),
                bound: crate::ast::binding::Bound::UNSET,
            })),
            crate::ast::Span::dummy(),
        );
        self.assign_value(&lval, val);
    }

    /// `val` at the width of signal `id`, with X/Z bits zeroed when the
    /// signal is two-state, as an assignment stores it.
    fn fit_clocking_value(&self, id: usize, val: &Value) -> Value {
        let v = val.resize(self.signal_widths[id]);
        if v.has_xz() && self.signal_two_state.get(id).copied().unwrap_or(false) {
            return v.to_two_state();
        }
        v
    }

    /// §14.16.2: only synchronous drives of one output that mature in the
    /// same time step replace each other. Different skews remain pending;
    /// the inertial gate-delay queue would cancel the earlier drive. A select
    /// drive of the output due at the same time commits as a nonblocking
    /// update, so the whole drive queues behind it there and the later drive
    /// wins.
    pub(super) fn schedule_clocking_update(&mut self, id: usize, val: &Value, delay: u64) {
        let when = self.time.saturating_add(delay);
        let value = self.fit_clocking_value(id, val);
        if self.delayed_updates.count_of(id) != 0 {
            self.delayed_updates
                .retain(|(t, sid, _, _)| *sid != id || *t != when);
        }
        if self
            .clocking_select_due
            .iter()
            .any(|&(t, sid)| t == when && sid == id)
        {
            self.queue_clocking_whole_nba(id, value, delay);
            self.supersede_clocking_drives(id, delay);
            return;
        }
        self.delayed_updates.push((when, id, value, None));
    }

    /// The whole drives of signal `id` waiting in `delayed_updates` to
    /// mature at `when`, removed from it in the order they were scheduled.
    fn take_clocking_whole_drives(&mut self, id: usize, when: u64) -> Vec<Value> {
        let mut taken = Vec::new();
        if self.delayed_updates.count_of(id) == 0 {
            return taken;
        }
        self.delayed_updates.retain(|(t, sid, v, mask)| {
            let due = *sid == id && *t == when && mask.is_none();
            if due {
                taken.push(v.clone());
            }
            !due
        });
        taken
    }

    /// Queue a whole drive of signal `id` as a nonblocking update `delay`
    /// ticks from now, behind the updates already queued for that time. A
    /// later select of the signal in this time step merges into it.
    fn queue_clocking_whole_nba(&mut self, id: usize, value: Value, delay: u64) {
        if delay == 0 && !self.nba_behind_queued_partial(id) {
            self.nba_fast_index.insert(id, self.nba_fast.len());
            self.nba_fast.push(NbaFast {
                block_index: 0,
                signal_id: id,
                value,
             mask: None,
});
            return;
        }
        self.enqueue_context_nba(
            NbaEntry {
                value,
                resolved_id: Some(id),
                slow: None,
            },
            delay,
        );
    }

    /// §14.3: an output with an edge skew is driven on that edge of the
    /// block's clock. Of the drives of `cb` waiting for this transition, only
    /// the last one issued on each output is applied (§14.16.2), so an earlier
    /// value never reaches the net.
    fn mature_edge_skew_drives(&mut self, cb: &str, prev: u8, cur: u8) {
        let Some(pend) = self.clocking_edge_out_pending.remove(cb) else {
            return;
        };
        let mut keep = Vec::new();
        let mut due: Vec<(String, Value, u64, Option<Expression>)> = Vec::new();
        for (net, val, edge, delay, target) in pend {
            let hit = Self::clocking_transition(edge, prev, cur);
            if !hit {
                keep.push((net, val, edge, delay, target));
                continue;
            }
            // A whole-net drive replaces the earlier drives of the net that land at the same time.
            if target.is_none() {
                due.retain(|(n, _, d, _)| *n != net || *d != delay);
            }
            due.push((net, val, delay, target));
        }
        for (net, val, delay, target) in due {
            if let Some(t) = target {
                self.drive_clocking_select(&t, val, delay);
            } else if delay > 0
                && let Some(&id) = self.signal_name_to_id.get(net.as_str())
            {
                // Drives maturing at different times each reach the net, so
                // this does not replace the net's pending update.
                self.schedule_clocking_update(id, &val, delay);
            } else {
                self.drive_clocking_net(&net, &val);
                self.clocking_edge_drive_dirty = true;
            }
        }
        if !keep.is_empty() {
            self.clocking_edge_out_pending.insert(cb.to_string(), keep);
        }
    }

    /// LRM §14.3 clocking-block input snapshot. Each registered cb
    /// has a clock signal; on every posedge transition of that clock
    /// we snapshot the current values of input-direction signals. The
    /// snapshot is the value `cb.<sig>` returns for reads until the
    /// next posedge updates it — this is the `#1step` input-skew
    /// behavior (IEEE 1800-2023 §14.13 / §14.16) that lets clocking block
    /// monitors sample stable pre-edge state.
    /// §14.4: the per-signal output skew of the clockvar bound to `net`.
    /// The skew map is keyed by the clockvar's own name; a renamed clockvar
    /// (`output #2 q = q_drv;`) queues its drive under the bound net, so the
    /// alias map is consulted the other way round (#824).
    /// §14.5: the signals an expression bound to a clocking input reads, in
    /// first-use order. A name that is not a signal (a parameter folded
    /// away, a function) is left to the expression.
    pub(super) fn clocking_expr_operands(e: &Expression, ids: &NameMap, out: &mut Vec<String>) {
        if let Some(segs) = Self::flatten_member_path(e) {
            let net = segs.join(".");
            if ids.contains_key(net.as_str()) && !out.contains(&net) {
                out.push(net);
            }
            return;
        }
        let mut walk = |x: &Expression| Self::clocking_expr_operands(x, ids, out);
        match &e.kind {
            ExprKind::Unary { operand, .. } => walk(operand),
            ExprKind::Binary { left, right, .. } => {
                walk(left);
                walk(right);
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                walk(condition);
                walk(then_expr);
                walk(else_expr);
            }
            ExprKind::Paren(x) => walk(x),
            ExprKind::Concatenation(parts) => parts.iter().for_each(walk),
            ExprKind::Replication(bx_replication) => {let (count, exprs) = (&bx_replication.count, &bx_replication.exprs);
                walk(count);
                exprs.iter().for_each(walk);
            }
            ExprKind::Index { expr, index } => {
                walk(expr);
                walk(index);
            }
            ExprKind::RangeSelect(bx_range_select2) => {let (expr, left, right) = (&bx_range_select2.expr, &bx_range_select2.left, &bx_range_select2.right);
                walk(expr);
                walk(left);
                walk(right);
            }
            ExprKind::Call(bx_call) => {let args = &bx_call.args;
                args.iter().for_each(walk)
             },
            ExprKind::SystemCall(bx_system_call) => {let args = &bx_system_call.args;
                args.iter().for_each(walk)
             }
            ExprKind::Inside(bx_inside) => {let (expr, ranges) = (&bx_inside.expr, &bx_inside.ranges);
                walk(expr);
                ranges.iter().for_each(walk);
            }
            _ => {}
        }
    }

    /// §14.5: `e` with each operand in `ops` replaced by its sample in
    /// `snap`, kept in `intra_saved` under the slots pushed to `slots`.
    fn clocking_expr_over_samples(
        &mut self,
        e: &mut Expression,
        ops: &[(String, String)],
        snap: &HashMap<String, Value>,
        slots: &mut Vec<u64>,
    ) {
        if let Some(segs) = Self::flatten_member_path(e) {
            let net = segs.join(".");
            if let Some((_, hidden)) = ops.iter().find(|(n, _)| *n == net)
                && let Some(v) = snap.get(hidden)
            {
                let idx = self.intra_saved_next;
                self.intra_saved_next += 1;
                self.intra_saved.insert(idx, v.clone());
                slots.push(idx);
                *e = Expression::new(
                    ExprKind::SystemCall(Box::new(SystemCallData {
                        name: INTRA_KEPT_MARKER.to_string(),
                        args: vec![Self::intra_slot_literal(idx, e.span)],
                    })),
                    e.span,
                );
            }
            return;
        }
        let mut subs: Vec<&mut Expression> = Vec::new();
        match &mut e.kind {
            ExprKind::Unary { operand, .. } => subs.push(operand),
            ExprKind::Binary { left, right, .. } => {
                subs.push(left);
                subs.push(right);
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                subs.push(condition);
                subs.push(then_expr);
                subs.push(else_expr);
            }
            ExprKind::Paren(x) => subs.push(x),
            ExprKind::Concatenation(parts) => subs.extend(parts.iter_mut()),
            ExprKind::Replication(bx_replication1) => {let (count, exprs) = (&mut bx_replication1.count, &mut bx_replication1.exprs);
                subs.push(count);
                subs.extend(exprs.iter_mut());
            }
            ExprKind::Index { expr, index } => {
                subs.push(expr);
                subs.push(index);
            }
            ExprKind::RangeSelect(bx_range_select3) => {let (expr, left, right) = (&mut bx_range_select3.expr, &mut bx_range_select3.left, &mut bx_range_select3.right);
                subs.push(expr);
                subs.push(left);
                subs.push(right);
            }
            ExprKind::Call(bx_call1) => {let args = &mut bx_call1.args;
                subs.extend(args.iter_mut())
             },
            ExprKind::SystemCall(bx_system_call1) => {let args = &mut bx_system_call1.args;
                subs.extend(args.iter_mut())
             }
            ExprKind::Inside(bx_inside1) => {let (expr, ranges) = (&mut bx_inside1.expr, &mut bx_inside1.ranges);
                subs.push(expr);
                subs.extend(ranges.iter_mut());
            }
            _ => {}
        }
        for x in subs {
            self.clocking_expr_over_samples(x, ops, snap, slots);
        }
    }

    /// How many clocking blocks sample before one clocked by `clk` can tick.
    fn clocking_clock_depth(&self, clk: &str) -> usize {
        let mut clk = clk;
        let mut depth = 0;
        // Blocks that clock each other never tick: stop after each was seen.
        while depth <= self.clocking_meta.len()
            && let Some((block, _)) = clk
                .strip_prefix(CB_SAMPLE_PREFIX)
                .and_then(|n| n.rsplit_once('.'))
            && let Some((next, _)) = self.clocking_block_of_sample(block)
        {
            depth += 1;
            clk = next;
        }
        depth
    }

    /// The block whose sample is named `<key>.<input>`: an input of an
    /// instance's block keeps its path (`i.cb.i.a`).
    fn clocking_block_of_sample(&self, path: &str) -> Option<&(String, Vec<(String, bool)>)> {
        let mut key = path;
        loop {
            if let Some(meta) = self.clocking_meta.get(key) {
                return Some(meta);
            }
            key = key.rsplit_once('.')?.0;
        }
    }

    #[inline]
    pub(super) fn tick_clocking_blocks(&mut self) {
        // Idle: the body below would return at once.
        if self.clocking_meta.is_empty() {
            return;
        }
        self.tick_clocking_blocks_slow()
    }

    #[inline(never)]
    fn tick_clocking_blocks_slow(&mut self) {
        if self.clocking_meta.is_empty() {
            return;
        }
        // This runs after EVERY tick. The poll table resolves each block's
        // clock to a signal-table id once and keeps the previous level, so a
        // quiet tick costs one indexed read per block instead of cloning the
        // block's signal list and resolving its clock by name. Rebuilt when a
        // block is registered (the map only ever grows); iteration order is
        // the map's, exactly as before.
        if self.clocking_tick_cache.len() != self.clocking_meta.len() {
            let names: Vec<String> = self.clocking_meta.keys().cloned().collect();
            self.clocking_tick_cache = names
                .into_iter()
                .map(|cb| {
                    let clk = self.clocking_meta[&cb].0.clone();
                    let id = self.signal_name_to_id.get(clk.as_str()).copied();
                    let edge = self
                        .clocking_edge
                        .get(&cb)
                        .copied()
                        .unwrap_or(EdgeKind::Posedge);
                    let prev = self.clocking_prev_clock.get(&cb).copied().unwrap_or(2);
                    let block = match self.default_clocking_cb.as_ref() {
                        Some(name) if cb.starts_with("__xz_default_clocking") => name,
                        _ => &cb,
                    };
                    let skew = self
                        .module
                        .clocking_blocks
                        .get(block)
                        .and_then(|cd| cd.skew_clock.as_ref())
                        .and_then(|clock| {
                            // §23.6: as for the block clock, a hierarchical
                            // skew clock (`top.clk`) keys bare at the root.
                            let mut name = clock.name.as_str();
                            loop {
                                if let Some(id) = self.signal_name_to_id.get(name) {
                                    break Some(id);
                                }
                                match name.split_once('.') {
                                    Some((_, rest)) => name = rest,
                                    None => break None,
                                }
                            }
                        })
                        .map(|&sid| (sid, Self::clocking_level(&self.signal_table[sid])));
                    ClockingTick {
                        skew,
                        cb,
                        clk,
                        id,
                        edge,
                        prev,
                    }
                })
                .collect();
            // A block whose clock is another block's input ticks after that
            // block has sampled, in the same time slot.
            let depths: HashMap<String, usize> = self
                .clocking_tick_cache
                .iter()
                .map(|t| (t.cb.clone(), self.clocking_clock_depth(&t.clk)))
                .collect();
            self.clocking_tick_cache.sort_by_key(|t| depths[&t.cb]);
        }
        let mut cache = std::mem::take(&mut self.clocking_tick_cache);
        for ent in cache.iter_mut() {
            let cur = match ent.id {
                Some(id) => Self::clocking_level(&self.signal_table[id]),
                None => self
                    .get_signal_value_by_name(&ent.clk)
                    .map(|v| Self::clocking_level(&v))
                    .unwrap_or(2),
            };
            let prev = ent.prev;
            ent.prev = cur;
            let (before, after) = if let Some((sid, previous)) = &mut ent.skew {
                let level = Self::clocking_level(&self.signal_table[*sid]);
                (std::mem::replace(previous, level), level)
            } else {
                (prev, cur)
            };
            if !self.clocking_edge_out_pending.is_empty() && before != after {
                self.mature_edge_skew_drives(&ent.cb, before, after);
            }
            // §14.3: advance on the block's declared clock edge (posedge by
            // default; negedge / any-edge when so declared).
            let fired = Self::clocking_transition(ent.edge, prev, cur);
            if !fired {
                continue;
            }
            let cb = ent.cb.clone();
            let sigs: Vec<(String, bool)> = self
                .clocking_meta
                .get(&cb)
                .map(|(_, s)| s.clone())
                .unwrap_or_default();
            // §14.16.1: record the edge time — a drive executed AT this time
            // matures at edge + output skew instead of waiting a full cycle.
            self.clocking_last_edge.insert(cb.clone(), self.time);
            // §14.16 `##N` drives: one clocking event elapsed — mature any
            // whose countdown hits zero (honoring output skew), keep the rest.
            if let Some(mut pend) = self.clocking_cycle_pending.remove(&cb) {
                let mut keep = Vec::new();
                for (n, raw, net, val, target) in pend.drain(..) {
                    if n <= 1 {
                        if let Some((edge, d)) = self.clocking_drive_edge(&cb, &raw) {
                            self.clocking_edge_out_pending
                                .entry(cb.clone())
                                .or_default()
                                .push((net, val, edge, d, target));
                            continue;
                        }
                        let skew = self.clocking_drive_skew(&cb, &raw);
                        if let Some(t) = target {
                            self.drive_clocking_select(&t, val, skew);
                        } else if let Some(&id) = self.signal_name_to_id.get(net.as_str()) {
                            self.schedule_clocking_update(id, &val, skew);
                        }
                    } else {
                        keep.push((n - 1, raw, net, val, target));
                    }
                }
                if !keep.is_empty() {
                    self.clocking_cycle_pending.insert(cb.clone(), keep);
                }
            }
            // LRM §14.4 output skew: apply any pending output drives
            // queued by `cb.<out_sig> <= val` since the last edge.
            // Route through `assign_value` (with a synthesised Ident
            // lvalue) so width/signedness handling matches a normal
            // procedural assignment.
            // NOTE: Drive outputs BEFORE sampling inputs so that @(cb) waiters
            // see the new output values when they run in the Reactive region.
            if let Some(pending) = self.clocking_output_pending.remove(&cb) {
                for (raw, sig, val, target) in pending {
                    if let Some((edge, d)) = self.clocking_drive_edge(&cb, &raw) {
                        self.clocking_edge_out_pending
                            .entry(cb.clone())
                            .or_default()
                            .push((sig, val, edge, d, target));
                        continue;
                    }
                    // §14.4 output skew for drives maturing at THIS edge. A
                    // `#0` drive on the plain net is scheduled like one made at
                    // this event so a later drive in the same time step replaces
                    // it (§14.16.2).
                    let skew = self.clocking_drive_skew(&cb, &raw);
                    // §14.16.2: a select drive commits as a nonblocking
                    // update at any skew, `#0` included, so it takes its
                    // place among the other drives of the output that
                    // mature in this time step (`drive_clocking_select`).
                    if let Some(t) = target {
                        self.drive_clocking_select(&t, val, skew);
                        continue;
                    }
                    if let Some(&id) = self.signal_name_to_id.get(sig.as_str()) {
                        self.schedule_clocking_update(id, &val, skew);
                        continue;
                    }
                    let lval = Expression::new(
                        ExprKind::Ident(Box::new(crate::ast::expr::HierarchicalIdentifier {
                            root: None,
                            module_scoped: false,
                            path: vec![crate::ast::expr::HierPathSegment {
                                name: crate::ast::Identifier {
                                    name: sig.clone(),
                                    span: crate::ast::Span::dummy(),
                                },
                                selects: Vec::new(),
                                scoped: false,
                            }],
                            span: crate::ast::Span::dummy(),
                            cached_signal_id: crate::ast::cache::SignalCache::new(None),
                            cached_resolved_name: crate::ast::cache::NameCache::new(),
                            bound: crate::ast::binding::Bound::UNSET,
                        })),
                        crate::ast::Span::dummy(),
                    );
                    self.assign_value(&lval, &val);
                }
            }
            // Refresh the input samples. IEEE 1800-2023 §14.4 input skew:
            // - `#1step` (also the §14.3 default): the Preponed value, before
            //   this edge's updates;
            // - `#0`: the Observed-region value, after this edge's NBAs;
            // - `#N`: the value N time units before the edge (`ClockingHist`).
            // A per-signal skew overrides the block default. The `##N` /
            // default-clocking aliases share the named block's skews.
            let skey: String = if cb.starts_with("__xz_default_clocking") {
                self.default_clocking_cb
                    .clone()
                    .unwrap_or_else(|| cb.clone())
            } else {
                cb.clone()
            };
            let skey = skey.as_str();
            let in_dskew = self
                .clocking_in_skew
                .get(skey)
                .copied()
                .unwrap_or(CB_SKEW_1STEP);
            let vis_list: Vec<String> = self.clocking_vis.get(skey).cloned().unwrap_or_default();
            let mut snap = HashMap::default();
            for (i, (sig, is_input)) in sigs.iter().enumerate() {
                if *is_input {
                    let vis = vis_list.get(i).unwrap_or(sig);
                    let skew = self
                        .clocking_sig_in_skew
                        .get(skey)
                        .and_then(|m| m.get(vis))
                        .copied()
                        .unwrap_or(in_dskew);
                    // §14.3: an unpacked-array clockvar samples each element,
                    // published as `vis[i]` for `cb.sig[i]` reads.
                    if let Some(elems) = self.clocking_array_elems(sig) {
                        let leaf = vis.rsplit('.').next().unwrap_or(vis);
                        if !self.clocking_array_leaves.contains(leaf) {
                            self.clocking_array_leaves.insert(leaf.to_string());
                        }
                        for (sel, e) in elems {
                            let v = if skew == CB_SKEW_1STEP {
                                self.clocking_preponed.get(&e).cloned()
                            } else if skew == 0 {
                                None
                            } else {
                                self.clocking_hist_value(&e, self.time.saturating_sub(skew))
                            }
                            .or_else(|| self.get_signal_value_by_name(&e));
                            if let Some(v) = v {
                                snap.insert(format!("{vis}{sel}"), v);
                            }
                        }
                        continue;
                    }
                    let v = if skew == CB_SKEW_1STEP {
                        self.clocking_preponed
                            .get(sig)
                            .cloned()
                            .or_else(|| self.get_signal_value_by_name(sig))
                    } else if skew == 0 {
                        self.get_signal_value_by_name(sig)
                    } else {
                        self.clocking_hist_value(sig, self.time.saturating_sub(skew))
                            .or_else(|| self.get_signal_value_by_name(sig))
                    };
                    // §14.5: a clockvar bound to a select samples that select
                    // of the base net's sample (#823).
                    let bound_sel = self
                        .clocking_sig_bound_sel
                        .get(skey)
                        .and_then(|m| m.get(vis))
                        .cloned();
                    let v = match (v, bound_sel) {
                        (Some(v), Some(sel)) => self.eval_over_sample(sig, v, &sel),
                        (v, _) => v,
                    };
                    if let Some(v) = v {
                        snap.insert(vis.clone(), v);
                    }
                }
            }
            // §14.5: an expression-bound input samples the expression over
            // its operands' samples, taken above under their hidden names.
            if !self.clocking_sig_bound_expr.is_empty()
                && let Some(exprs) = self.clocking_sig_bound_expr.remove(skey)
            {
                for (vis, (e, ops)) in &exprs {
                    let mut x = e.clone();
                    let mut slots = Vec::new();
                    self.clocking_expr_over_samples(&mut x, ops, &snap, &mut slots);
                    let v = self.eval_expr(&x);
                    for idx in slots {
                        self.intra_saved.remove(&idx);
                    }
                    for (_, hidden) in ops {
                        snap.remove(hidden);
                    }
                    snap.insert(vis.clone(), v);
                }
                self.clocking_sig_bound_expr.insert(skey.to_string(), exprs);
            }
            // §14.13: publish each fresh sample to its hidden mirror signal so
            // `@(cb.sig)` fires at THIS edge, and only on an actual change.
            let mirror: Vec<(String, Value)> = snap
                .iter()
                .map(|(vis, v)| (vis.clone(), v.clone()))
                .collect();
            for (vis, v) in mirror {
                let hidden = format!("{}{}.{}", CB_SAMPLE_PREFIX, cb, vis);
                if let Some(&id) = self.signal_name_to_id.get(hidden.as_str()) {
                    let w = self.signal_widths[id];
                    let nv = v.resize(w);
                    if self.signal_table[id] != nv {
                        write_sig!(self, id, nv);
                        self.mark_dirty_id(id);
                        self.table_modified = true;
                        self.clocking_mirror_dirty = true;
                    }
                }
            }
            self.clocking_snapshots.insert(cb.clone(), snap);
        }
        self.clocking_tick_cache = cache;
    }

    /// §9.4.2.3/§14.13: judge the `iff` guards of the clocking-event waiters
    /// whose edge fired this slot (held by `drain_triggered_event_waiters`).
    /// The clocking event occurs after the block samples, so the guard reads
    /// this edge's clockvars (and post-NBA design state). A true guard
    /// resumes the waiter with the other clocking continuations; a false one
    /// re-arms it for the block's next clocking event.
    #[cold]
    #[inline(never)]
    pub(super) fn resolve_deferred_clocking_guards(&mut self) {
        let pending = std::mem::take(&mut self.deferred_clocking_guarded);
        for (mut waiter, g) in pending {
            // A prior guard can call a function that kills another waiter
            // already extracted into this batch. Do not evaluate or re-arm it.
            if self.killed_pids.contains(&waiter.pid) {
                continue;
            }
            let saved_hint = waiter
                .value_ctx
                .as_ref()
                .map(|c| self.name_resolve_hint.replace(c.scope.clone()));
            let ok = if !self.process_contexts.contains_key(&waiter.pid)
                && self.process_context_is_default()
            {
                self.eval_expr(&g).is_true()
            } else {
                self.eval_waiter_condition(waiter.pid, &g)
            };
            if self.killed_pids.contains(&waiter.pid) {
                if let Some(h) = saved_hint {
                    *self.name_resolve_hint.borrow_mut() = h;
                }
                continue;
            }
            if ok && waiter.remaining_events <= 1 {
                let cont = std::mem::replace(&mut waiter.continuation, ProcCont::empty());
                self.deferred_clocking_conts.push((waiter.pid, cont));
            } else {
                if ok {
                    waiter.remaining_events -= 1;
                }
                // Re-arm from the current levels: the edge just consumed
                // must not fire again.
                for (i, sid) in waiter.resolved_sensitivities.iter().enumerate() {
                    waiter.captured_prev[i] = self.term_raw_bits(sid.signal_id);
                    if let Some(v) = self.term_wide_value(sid.signal_id) {
                        if waiter.captured_prev_wide.len() < waiter.resolved_sensitivities.len() {
                            waiter
                                .captured_prev_wide
                                .resize(waiter.resolved_sensitivities.len(), None);
                        }
                        waiter.captured_prev_wide[i] = Some(v);
                    }
                }
                if waiter.value_ctx.is_some() {
                    self.rebase_value_terms(&mut waiter);
                }
                self.park_event_waiter(waiter);
            }
            if let Some(h) = saved_hint {
                *self.name_resolve_hint.borrow_mut() = h;
            }
        }
    }

    /// The guard of term `ix` decides whether this clocking edge counts: the
    /// waiter (with its continuation and event count) moves aside until
    /// `resolve_deferred_clocking_guards` judges it.
    #[cold]
    #[inline(never)]
    pub(super) fn hold_clocking_guard(&mut self, waiter: &mut EventWaiter, ix: usize) {
        let Some(g) = waiter.resolved_sensitivities[ix].iff.clone() else {
            return;
        };
        let cont = std::mem::replace(&mut waiter.continuation, ProcCont::empty());
        let mut held = waiter.clone();
        held.continuation = cont;
        self.deferred_clocking_guarded.push((held, g));
    }

    /// A clocking-event wait reached after its block's edge in the same
    /// slot (`clocking_event_due_now`): resume with this slot's clocking
    /// waiters, judging an `iff` guard after the block samples.
    pub(super) fn defer_due_clocking_wait(
        &mut self,
        pid: usize,
        terms: Vec<SensitivityId>,
        cont: ProcCont,
    ) {
        if terms.iter().any(|t| t.iff.is_some()) {
            let w = self.make_event_waiter_resolved(pid, terms, cont, true);
            self.park_clocking_guard(w);
        } else {
            self.deferred_clocking_conts.push((pid, cont));
        }
    }

    /// Hold `w` for `resolve_deferred_clocking_guards` under its first
    /// term's `iff` guard.
    #[cold]
    pub(super) fn park_clocking_guard(&mut self, w: EventWaiter) {
        match w.resolved_sensitivities.iter().find_map(|t| t.iff.clone()) {
            Some(g) => self.deferred_clocking_guarded.push((w, g)),
            None => self.park_event_waiter(w),
        }
    }

    /// Resume the clocking-event waiters (`@(cb)` / `##N`) that fired this slot,
    /// held aside by `drain_triggered_event_waiters` and run here in the
    /// Reactive region — after `apply_nba` + `tick_clocking_blocks` — so their
    /// continuations read post-edge design state and this cycle's `cb.<in>`
    /// samples (§14.13). Mirrors the Active-region waiter run loop.
    #[inline]
    pub(super) fn drain_deferred_clocking_conts(&mut self) {
        // Idle: the body below would return at once.
        if self.deferred_clocking_guarded.is_empty() && self.deferred_clocking_conts.is_empty() {
            return;
        }
        self.drain_deferred_clocking_conts_slow()
    }

    #[inline(never)]
    fn drain_deferred_clocking_conts_slow(&mut self) {
        if !self.deferred_clocking_guarded.is_empty() {
            self.resolve_deferred_clocking_guards();
        }
        if self.deferred_clocking_conts.is_empty() {
            return;
        }
        let table_mod_before = self.table_modified;
        self.table_modified = false;
        let store_writes_before = store_writes();
        let mut guard = 0u32;
        let mut guard_state = 0;
        let mut ran_any = false;
        while !self.deferred_clocking_conts.is_empty() {
            let conts = std::mem::take(&mut self.deferred_clocking_conts);
            for (pid, stmts) in conts {
                if self.finished {
                    break;
                }
                // A prior continuation may kill a sibling in this batch.
                // Dispatch already rejects killed pids; skip completion too.
                if self.killed_pids.contains(&pid) {
                    continue;
                }
                ran_any = true;
                self.run_scheduled_process(pid, &stmts);
                if !self.killed_pids.contains(&pid) && !self.is_pid_suspended(pid) {
                    self.child_finished(pid);
                }
                self.break_flag = false;
                self.continue_flag = false;
                self.return_flag = false;
            }
            guard += 1;
            if self.finished
                || (guard > 10_000
                    && !self.fixpoint_window_progressed(&mut guard, &mut guard_state))
            {
                break;
            }
        }
        let wrote_signals =
            self.table_modified || self.dirty_any || !self.changed_edge_pos.is_empty();
        self.table_modified |= table_mod_before;
        // These continuations run after the tick's edge pass. A named event
        // or signal they write (`##2; -> ev;`) had no pass left to wake its
        // `@(ev)` / `@(sig)` waiters, which then resumed one tick late
        // (a clocking-synchronised trigger was seen a clock toggle after
        // it fired). Give their writes the same edge pass the clocking
        // mirror gets above.
        if ran_any
            && !self.finished
            && (wrote_signals || !self.dirty_edge || self.dirty_edge_shadow)
        {
            self.settle_combinatorial();
            let saved = self.edge_dispatch_phase;
            self.edge_dispatch_phase = "clocking-conts";
            self.check_edges();
            self.edge_dispatch_phase = saved;
            let limit = self.cascade_limit;
            let _ = self.drain_edge_cascade(limit);
        }
        if ran_any
            && (wrote_signals
                || store_writes() != store_writes_before
                || !self.nba_fast.is_empty()
                || !self.nba_queue.is_empty()
                || !self.pending_nba_triggers.is_empty()
                || !self.packed_nba.is_empty()
                || !self.pending_nba_instance_triggers.is_empty()
                || !self.ready_condition_waiters.is_empty()
                || !self.nba_region_waiters.is_empty()
                || !self.pending_reactive.is_empty()
                || !self.reactive_conts.is_empty()
                || self.event_queue.next_time() == Some(self.time)
                || !self.inactive_queue.is_empty())
        {
            self.late_resume_epoch += 1;
        }
    }

    /// §16.4: queue a deferred assertion's report; its action block runs
    /// when the report matures. Arguments of a subroutine-call action are
    /// evaluated now, as §16.4 requires. The outcome is counted only when
    /// the report matures: a report flushed
    /// because its process resumed in the same time slot (§16.4.2), or
    /// superseded by a re-execution of its `always_comb`, is no attempt.
    pub(super) fn queue_deferred_assert(
        &mut self,
        a: &crate::ast::stmt::AssertionStatement,
        kind: crate::ast::stmt::DeferredAssertion,
        passed: bool,
        label: Option<&str>,
    ) {
        let kind_tag: u8 = match a.kind {
            crate::ast::stmt::AssertionKind::Assert => 0,
            crate::ast::stmt::AssertionKind::Assume => 1,
            crate::ast::stmt::AssertionKind::Cover => 2,
        };
        let src = self.current_src_file();
        let stat_key = Self::assert_stat_key(a.span.start as usize, src);
        self.note_assert_label(stat_key, label);
        let action = if passed { &a.action } else { &a.else_action };
        let action = action.as_deref().map(|st| self.capture_deferred_action(st));
        let scope_path = self.m_path();
        let ctl = self.imm_assert_ident(a, label);
        self.deferred_asserts.push(DeferredReport {
            pid: self.current_pid,
            kind,
            span: a.span,
            passed,
            action,
            scope_path,
            instance_scope: if self.m_block_active {
                self.m_block_scope.clone()
            } else {
                self.current_scope.clone()
            },
            named_scopes: self.m_scope_stack.clone(),
            comb_scope: self.m_block_active,
            this_handle: self.this_stack.last().copied().flatten(),
            class_context: self.class_context_stack.last().cloned().flatten(),
            ctl,
            stat_key,
            stat_kind: kind_tag,
            stat_loc: (src, a.span.start as usize),
        });
    }

    /// A deferred action with the arguments of its subroutine call fixed at
    /// their current values (literals stay, so a format string still reads
    /// as one).
    pub(super) fn capture_deferred_action(&mut self, st: &Statement) -> Statement {
        let StatementKind::Expr(e) = &st.kind else {
            return st.clone();
        };
        let kind = match &e.kind {
            ExprKind::SystemCall(bx_system_call2) => { let (name, args) = (&bx_system_call2.name, &bx_system_call2.args); ExprKind::SystemCall(Box::new(SystemCallData {
                name: name.clone(),
                args: args.iter().map(|a| self.deferred_value_arg(a)).collect(),
            })) },
            ExprKind::Call(bx_call2) => {
                let (func, args) = (&bx_call2.func, &bx_call2.args);
                let ports = self.deferred_action_ports(func);
                let args = args
                    .iter()
                    .enumerate()
                    .map(|(index, arg)| {
                        if let ExprKind::NamedArg(bx_named_arg) = &arg.kind {
                            let (name, expr) = (&bx_named_arg.name, &bx_named_arg.expr);
                            let port = ports.iter().find(|p| p.name.name == name.name);
                            return Expression::new(
                                ExprKind::NamedArg(Box::new(NamedArgData {
                                    name: name.clone(),
                                    expr: expr.as_ref().map(|arg| {
                                        Box::new(self.deferred_call_arg(arg, port))
                                    }),
                                })),
                                arg.span,
                            );
                        }
                        self.deferred_call_arg(arg, ports.get(index))
                    })
                    .collect();
                ExprKind::Call(Box::new(CallData { func: func.clone(), args }))
            }
            _ => return st.clone(),
        };
        Statement::new(StatementKind::Expr(Expression::new(kind, e.span)), st.span)
    }

    fn deferred_value_arg(&mut self, arg: &Expression) -> Expression {
        match arg.kind {
            ExprKind::StringLiteral(_) | ExprKind::Number(_) | ExprKind::Empty => arg.clone(),
            _ => {
                let value = self.eval_expr(arg);
                self.make_intra_saved_expr(value, arg.span)
            }
        }
    }

    fn deferred_call_arg(
        &mut self,
        arg: &Expression,
        port: Option<&crate::ast::decl::FunctionPort>,
    ) -> Expression {
        if port.is_some_and(|p| p.direction == crate::ast::types::PortDirection::Ref) {
            return self.freeze_lvalue_indices(arg);
        }
        self.deferred_value_arg(arg)
    }

    fn deferred_action_ports(
        &mut self,
        func: &Expression,
    ) -> Vec<crate::ast::decl::FunctionPort> {
        use crate::ast::decl::ClassMethodKind;

        let method = match &func.kind {
            ExprKind::MemberAccess(bx_member_access) => { let (expr, member) = (&bx_member_access.expr, &bx_member_access.member);
                self.get_expr_type_name(expr).map(|class| (class, member.name.as_str()))
            }
            // At module scope an instance method can be a flattened identifier.
            ExprKind::Ident(bx_ident) if (&**bx_ident).path.len() > 1 => { let path = &**bx_ident;
                let mut receiver = path.clone();
                receiver.path.pop();
                let receiver = Expression::new(ExprKind::Ident(Box::new(receiver)), func.span);
                self.get_expr_type_name(&receiver)
                    .zip(path.path.last().map(|part| part.name.name.as_str()))
            }
            ExprKind::Ident(bx_ident1) => { let path = &**bx_ident1; self
                .class_context_stack
                .last()
                .and_then(Clone::clone)
                .zip(path.path.first().map(|part| part.name.name.as_str()))
            }
            _ => None,
        };
        if let Some((class, method)) = method {
            let mut current = Some(class);
            while let Some(name) = current {
                let Some(decl) = self.module.classes.get(&name) else {
                    break;
                };
                if let Some(method) = decl.methods.get(method) {
                    return match &method.kind {
                        ClassMethodKind::Task(task) => task.ports.clone(),
                        ClassMethodKind::Function(function)
                        | ClassMethodKind::PureVirtual(function)
                        | ClassMethodKind::Extern(function) => function.ports.clone(),
                    };
                }
                current = decl.extends.clone();
            }
        }
        if let Some(task) = self.package_task_target(func) {
            return task.ports.clone();
        }
        let name = self.resolve_hier_task_target(func).or_else(|| {
            Self::flatten_member_path(func)
                .map(|parts| parts.join("."))
                .or_else(|| Self::call_target_name(func))
        });
        let Some(name) = name else {
            return Vec::new();
        };
        let package_name = self
            .pkg_scope_stack
            .last()
            .and_then(|scope| scope.as_ref())
            .map(|p| format!("{p}::{name}"));
        let scoped = self.scoped_subroutine_key(&name);
        for key in package_name
            .as_deref()
            .into_iter()
            .chain(scoped.as_deref())
            .chain([name.as_str()])
        {
            if let Some(task) = self.module.tasks.get(key) {
                return task.ports.clone();
            }
            if let Some(function) = self.module.functions.get(key) {
                return function.ports.clone();
            }
        }
        Vec::new()
    }

    /// §16.4.2 & §12.4.2.1 / §12.5.3.1: the resuming process owns its pending
    /// deferred assertion and unique/priority violation queues.
    pub(super) fn flush_deferred_reports(&mut self, pid: usize) {
        self.deferred_asserts.retain(|report| report.pid != pid);
        if !self.pending_unique_violations.is_empty() {
            self.pending_unique_violations.retain(|(p, ..)| *p != pid);
        }
    }

    /// §16.4.4: disabling a labeled assertion cancels its pending reports.
    pub(super) fn disable_deferred_assertion(
        &mut self,
        target: &crate::ast::expr::HierarchicalIdentifier,
    ) -> bool {
        if self.deferred_asserts.is_empty() {
            return false;
        }
        let mut segments = Vec::with_capacity(target.path.len());
        for part in &target.path {
            let mut segment = part.name.name.clone();
            for select in &part.selects {
                let Some(index) = self.eval_expr(select).to_i64() else {
                    return false;
                };
                segment.push_str(&format!("[{index}]"));
            }
            segments.push(segment);
        }
        let name = segments.join(".");
        let scope = self.m_path();
        let mut target = None;
        for prefix in std::iter::successors(Some(scope.as_str()), |p| {
            p.rsplit_once('.').map(|(outer, _)| outer)
        }) {
            let qualified = format!("{prefix}.{name}");
            if self.deferred_asserts.iter().any(|d| {
                d.ctl.label.is_some() && (d.scope_path == qualified || d.scope_path == name)
            }) {
                target = Some(qualified);
                break;
            }
        }
        let Some(target) = target else {
            // A compiled edge block runs without its named-block chain
            // on `m_scope_stack`, so a bare `disable a1` inside
            // `begin : b1` resolves against `%m` = the instance alone
            // and no candidate spells `t.b1.a1`. Fall back to the
            // same-instance reports carrying that label; when several
            // share it, the ones this process queued are the lexically
            // visible ones.
            if segments.len() != 1 {
                return false;
            }
            let suffix = format!(".{name}");
            let labelled: Vec<usize> = self
                .deferred_asserts
                .iter()
                .enumerate()
                .filter(|(_, d)| {
                    d.ctl.label.as_deref() == Some(name.as_str())
                        && d.scope_path.ends_with(&suffix)
                })
                .map(|(i, _)| i)
                .collect();
            let mine: Vec<usize> = labelled
                .iter()
                .copied()
                .filter(|&i| self.deferred_asserts[i].pid == self.current_pid)
                .collect();
            // Without a report of our own, only cancel when every
            // labelled report names one scope: that is the lexically
            // visible assertion, not a same-labelled one elsewhere.
            let one_scope = labelled
                .first()
                .is_some_and(|&i| {
                    labelled
                        .iter()
                        .all(|&j| self.deferred_asserts[j].scope_path == self.deferred_asserts[i].scope_path)
                });
            let matched = if !mine.is_empty() {
                mine
            } else if one_scope {
                labelled
            } else {
                return false;
            };
            let mut idx = 0usize;
            self.deferred_asserts.retain(|_| {
                let keep = !matched.contains(&idx);
                idx += 1;
                keep
            });
            return true;
        };
        self.deferred_asserts.retain(|d| {
            d.ctl.label.is_none() || (d.scope_path != target && d.scope_path != name)
        });
        true
    }

    /// The qualified spellings a `disable` target may name, innermost
    /// scope first: the target under each prefix of the disabling
    /// statement's `%m` path, then the target as written (a hierarchical
    /// name, or `$root.`-anchored). Also returns the target as written.
    /// `None` when a select does not evaluate to an index.
    fn disable_target_candidates(
        &mut self,
        target: &crate::ast::expr::HierarchicalIdentifier,
    ) -> Option<(String, Vec<String>)> {
        let mut segments = Vec::with_capacity(target.path.len());
        for part in &target.path {
            let mut segment = part.name.name.clone();
            for select in &part.selects {
                let index = self.eval_expr(select).to_i64()?;
                segment.push_str(&format!("[{index}]"));
            }
            segments.push(segment);
        }
        let name = segments.join(".");
        let scope = self.m_path();
        let mut out: Vec<String> = std::iter::successors(Some(scope.as_str()), |p| {
            p.rsplit_once('.').map(|(outer, _)| outer)
        })
        .map(|prefix| format!("{prefix}.{name}"))
        .collect();
        if let Some(stripped) = name.strip_prefix("$root.") {
            out.push(stripped.to_string());
        }
        out.push(name.clone());
        Some((name, out))
    }

    /// §16.14.6.4: `disable <assertion-label>` clears the pending
    /// (not yet matured) procedural instances of that assertion; other
    /// assertions' pending instances remain, and matured instances are
    /// not impacted. Returns true when the target names a registered
    /// procedural concurrent assertion, so the disable is consumed
    /// here rather than unwinding a block of that name.
    pub(super) fn disable_procedural_assertion(
        &mut self,
        target: &crate::ast::expr::HierarchicalIdentifier,
    ) -> bool {
        if self.sva_sites.is_empty() {
            return false;
        }
        let Some((name, candidates)) = self.disable_target_candidates(target) else {
            return false;
        };
        let mut matched: Vec<usize> = self
            .sva_sites
            .iter()
            .enumerate()
            .filter(|(_, site)| {
                site.procedural
                    && candidates.iter().any(|c| {
                        c == &site.disable_scope
                            || (!site.m_chain.is_empty()
                                && *c
                                    == format!(
                                        "{}.{}",
                                        self.hier_path(&site.scope),
                                        site.m_chain
                                            .iter()
                                            .map(|s| s
                                                .trim_start_matches([M_ROOT_MARK, M_SUBR_MARK]))
                                            .collect::<Vec<_>>()
                                            .join(".")
                                    ))
                    })
            })
            .map(|(i, _)| i)
            .collect();
        if matched.is_empty() {
            // An edge block's compiled body runs without its named-block
            // chain on `m_scope_stack`, so a bare label inside
            // `begin : b1` resolves against `%m` = the instance alone
            // and no candidate spells `t.b1.a1`. Fall back to the
            // same-instance sites whose `%m` chain ends with the target
            // as written; when several share the label, the ones this
            // process queued are the lexically visible ones.
            let inst = self.hier_path(self.running_instance_scope());
            let suffix = format!(".{name}");
            let same_instance: Vec<usize> = self
                .sva_sites
                .iter()
                .enumerate()
                .filter(|(_, site)| {
                    site.procedural
                        && site.disable_scope.ends_with(&suffix)
                        && self.hier_path(&site.scope) == inst
                })
                .map(|(i, _)| i)
                .collect();
            let mine: Vec<usize> = same_instance
                .iter()
                .copied()
                .filter(|i| {
                    self.sva_proc_pending
                        .iter()
                        .any(|p| p.0 == *i && p.1 == self.current_pid)
                })
                .collect();
            matched = if !mine.is_empty() {
                mine
            } else if same_instance.len() == 1 {
                same_instance
            } else {
                Vec::new()
            };
        }
        if matched.is_empty() {
            return false;
        }
        if !self.sva_proc_pending.is_empty() {
            self.sva_proc_pending.retain(|p| !matched.contains(&p.0));
        }
        true
    }

    /// §16.14.6.2/§16.14.6.4: disabling the outermost scope of a
    /// procedure flushes its pending procedural assertion queue.
    /// Pending entries whose site's outermost named block (the first
    /// segment below the instance scope in its `%m` chain) is the
    /// disable target are dropped; a non-outermost block or a task
    /// name matches nothing here, so those disables flush nothing.
    /// Matured instances are untouched.
    pub(super) fn flush_proc_pending_outermost(
        &mut self,
        target: &crate::ast::expr::HierarchicalIdentifier,
    ) {
        if self.sva_proc_pending.is_empty() {
            return;
        }
        let Some((_name, candidates)) = self.disable_target_candidates(target) else {
            return;
        };
        let leaf = target
            .path
            .last()
            .map(|p| p.name.name.as_str())
            .unwrap_or_default()
            .to_string();
        let bare = target.path.len() == 1;
        let inst = self.hier_path(self.running_instance_scope());
        let pending = std::mem::take(&mut self.sva_proc_pending);
        self.sva_proc_pending = pending
            .into_iter()
            .filter(|(idx, pid, _)| {
                let Some(site) = self.sva_sites.get(*idx) else {
                    return true;
                };
                let site_inst = self.hier_path(&site.scope);
                let same_instance = site_inst == inst;
                // The process's top-level label, when the queueing
                // process carries one (an assertion queued inside a
                // task still belongs to that process's queue).
                let by_process_label = self
                    .process_m_label
                    .get(pid)
                    .is_some_and(|l| l == &leaf)
                    && (candidates
                        .iter()
                        .any(|c| *c == format!("{site_inst}.{leaf}"))
                        || (bare && same_instance));
                if by_process_label {
                    return false;
                }
                // A subroutine frame heads the chain: its name is a
                // task/function, and disabling a task flushes nothing.
                if site
                    .m_chain
                    .first()
                    .is_some_and(|s| s.starts_with([M_ROOT_MARK, M_SUBR_MARK]))
                {
                    return true;
                }
                let Some(chain) = site
                    .disable_scope
                    .strip_prefix(site_inst.as_str())
                    .and_then(|rest| rest.strip_prefix('.'))
                else {
                    return true;
                };
                let mut segments = chain.split('.');
                let Some(outermost) = segments.next() else {
                    return true;
                };
                // A chain of one segment is the assertion's own label
                // in an unnamed procedure: no named outermost scope
                // for a disable to name.
                if segments.next().is_none() {
                    return true;
                }
                !(candidates
                    .iter()
                    .any(|c| *c == format!("{site_inst}.{outermost}"))
                    || (bare && same_instance && outermost == leaf))
            })
            .collect();
    }

    /// Drop the pending procedural instances queued by processes in
    /// `pids` (terminated by a disable/kill before they could mature).
    pub(super) fn flush_proc_pending_pids(&mut self, pids: &HashSet<usize>) {
        if !self.sva_proc_pending.is_empty() && !pids.is_empty() {
            self.sva_proc_pending.retain(|p| !pids.contains(&p.1));
        }
    }

    /// §16.4.4: disabling the outermost scope of a procedure flushes its
    /// deferred assertion report queue. A pending report whose outermost
    /// named scope (the head of the named-scope chain it was queued
    /// under) is the disable target is dropped; a non-outermost block or
    /// a task name matches nothing here, so those disables flush nothing.
    /// Reports queued under a subroutine frame belong to the calling
    /// process's queue and are flushed by pid at the kill sites, not by
    /// naming the subroutine.
    pub(super) fn flush_deferred_outermost(
        &mut self,
        target: &crate::ast::expr::HierarchicalIdentifier,
    ) {
        if self.deferred_asserts.is_empty() {
            return;
        }
        let Some((_name, candidates)) = self.disable_target_candidates(target) else {
            return;
        };
        let leaf = target
            .path
            .last()
            .map(|p| p.name.name.as_str())
            .unwrap_or_default()
            .to_string();
        let bare = target.path.len() == 1;
        let inst = self.hier_path(self.running_instance_scope());
        self.deferred_asserts.retain(|d| {
            let Some(outermost) = d.named_scopes.first() else {
                return true;
            };
            // A subroutine frame heads the chain: its name is a
            // task/function, and disabling a task flushes nothing.
            if outermost.starts_with([M_ROOT_MARK, M_SUBR_MARK]) {
                return true;
            }
            let qualified = if d.instance_scope.is_empty() {
                outermost.clone()
            } else {
                format!("{}.{}", d.instance_scope, outermost)
            };
            !(candidates.iter().any(|c| *c == qualified)
                || (bare && d.instance_scope == inst && *outermost == leaf))
        });
    }

    /// Drop the pending deferred reports queued by processes in `pids`
    /// (terminated by a disable/kill before they could mature).
    pub(super) fn flush_deferred_pids(&mut self, pids: &HashSet<usize>) {
        if !self.deferred_asserts.is_empty() && !pids.is_empty() {
            self.deferred_asserts.retain(|d| !pids.contains(&d.pid));
        }
    }

    /// §16.4.2 & §12.4.2.1 / §12.5.3.1 flush point: process `pid` resumed,
    /// dropping its pending deferred reports and unique/priority violations.
    #[inline]
    pub(super) fn flush_deferred_asserts(&mut self, pid: usize) {
        if !self.deferred_asserts.is_empty() || !self.pending_unique_violations.is_empty() {
            self.flush_deferred_reports(pid);
        }
        // §16.14.6.2: a flush point drops the process's pending procedural
        // concurrent assertion instances too.
        if !self.sva_proc_pending.is_empty() {
            self.sva_proc_pending.retain(|p| p.1 != pid);
        }
    }

    /// §16.4.1: only enter Postponed after the iterative regions are empty.
    pub(super) fn mature_deferred_final(&mut self) {
        let pending = std::mem::take(&mut self.deferred_asserts);
        if !self.finished {
            for report in &pending {
                self.count_deferred_report(report);
            }
        }
        self.run_deferred_actions(pending);
    }

    /// Count one matured deferred report in its statement's `assertion_stats`
    /// entry (§16.4.2).
    fn count_deferred_report(&mut self, d: &DeferredReport) {
        let entry = self.assertion_stats.entry(d.stat_key).or_insert(AssertionStat {
            kind: d.stat_kind,
            loc: Some(d.stat_loc),
            pass_count: 0,
            fail_count: 0,
        });
        if d.passed {
            if self.coverage_control.record(&d.instance_scope, d.stat_key, true) { entry.pass_count = entry.pass_count.saturating_add(1); }
        } else {
            if self.coverage_control.record(&d.instance_scope, d.stat_key, false) { entry.fail_count = entry.fail_count.saturating_add(1); }
        }
    }
    /// The pending `#0` reports alone (Observed region), counted before any
    /// of their actions run; the `final` ones wait for the Postponed region.
    pub(super) fn mature_deferred_observed(&mut self) -> bool {
        let (zero, finals): (Vec<_>, Vec<_>) = std::mem::take(&mut self.deferred_asserts)
            .into_iter()
            .partition(|d| d.kind != crate::ast::stmt::DeferredAssertion::Final);
        self.deferred_asserts = finals;
        if zero.is_empty() {
            return false;
        }
        if !self.finished {
            for d in &zero {
                self.count_deferred_report(d);
            }
        }
        self.run_deferred_actions(zero);
        true
    }

    /// Enter Observed only after pending work in the Active region set.
    #[inline]
    pub(super) fn mature_deferred_observed_if_ready(&mut self) {
        // Idle: the body below would return at once.
        if self.deferred_asserts.is_empty() && self.pending_unique_violations.is_empty() {
            return;
        }
        self.mature_deferred_observed_if_ready_slow()
    }

    #[inline(never)]
    fn mature_deferred_observed_if_ready_slow(&mut self) {
        let ready = !self.dirty_any
            && !self.vpi_synch_due()
            && !self.vpi_put_due()
            && self.event_queue.next_time() != Some(self.time)
            && self.nba_fast.is_empty()
            && self.nba_queue.is_empty()
            && self.packed_nba.is_empty()
            && self.packed_wide_nba.is_empty()
            && self.inactive_queue.is_empty();
        if !ready {
            return;
        }
        if !self.pending_unique_violations.is_empty() {
            self.drain_pending_unique_violations();
        }
        if !self.deferred_asserts.is_empty() && self.mature_deferred_observed() {
            self.late_resume_epoch += 1;
        }
    }

    /// Execute a batch of matured reports in its region.
    fn run_deferred_actions(&mut self, group: Vec<DeferredReport>) {
        for d in group {
            if self.finished {
                // Only a report with a failure action left to run is noted:
                // a cover that did not match has none (§16.14.3).
                if !d.passed && (d.action.is_some() || d.stat_kind != 2) {
                    let loc = self
                        .span_file_line_in(d.span, None)
                        .unwrap_or_else(|| "?".to_string());
                    eprintln!(
                        "[xezim] note: deferred assertion at {} failed at time {}; \
                         its action block did not run before $finish",
                        loc, self.time
                    );
                }
                continue;
            }
            // §20.12 PassOff/FailOff as the report matures.
            if self.assert_ctl_on {
                let st = self.assert_ctl_state(&d.ctl);
                if !(if d.passed {
                    st.pass_action(false)
                } else {
                    st.fail_action()
                }) {
                    continue;
                }
            }
            let Some(action) = d.action else {
                if !d.passed && d.stat_kind != 2 {
                    self.emit_severity_text_in("Error", ASSERT_DEFAULT_ERROR, &d.scope_path);
                }
                continue;
            };
            let saved_pid = std::mem::replace(&mut self.current_pid, d.pid);
            let saved_scope = std::mem::replace(&mut self.current_scope, d.instance_scope);
            let saved_named = std::mem::replace(&mut self.m_scope_stack, d.named_scopes);
            let saved_hint = self.name_resolve_hint.replace(
                (!self.current_scope.is_empty()).then(|| self.current_scope.clone()),
            );
            let saved_timescale = self.timescale_scope_override.replace(self.current_scope.clone());
            let saved_block_scope =
                std::mem::replace(&mut self.m_block_scope, self.current_scope.clone());
            let saved_block_active = std::mem::replace(&mut self.m_block_active, d.comb_scope);
            let saved_block_id = std::mem::replace(&mut self.m_block_scope_id, u32::MAX);
            self.this_stack.push(d.this_handle);
            self.class_context_stack.push(d.class_context);
            self.exec_statement(&action);
            self.class_context_stack.pop();
            self.this_stack.pop();
            self.m_block_scope_id = saved_block_id;
            self.m_block_active = saved_block_active;
            self.m_block_scope = saved_block_scope;
            self.timescale_scope_override = saved_timescale;
            self.name_resolve_hint.replace(saved_hint);
            self.m_scope_stack = saved_named;
            self.current_scope = saved_scope;
            self.current_pid = saved_pid;
        }
    }

    /// IEEE 1800-2023 §12.4.2.1 / §12.5.3.1: queue a unique/unique0/priority
    /// violation report on the currently executing process's pending queue.
    /// It matures in the Observed region of the current time step unless a
    /// flush point on `self.current_pid` clears it first. `span` is the source
    /// span of the offending if/case statement, which the report names.
    pub(super) fn queue_unique_violation(
        &mut self,
        span: crate::ast::Span,
        message: String,
        atype: u8,
    ) {
        let scope = self.instance_relative_scope(&self.m_path());
        self.pending_unique_violations
            .push((self.current_pid, span, message, atype, scope));
    }

    /// §12.4.2 / §12.5.3: queue a deferred unique/unique0/priority violation
    /// from compiled bytecode without incrementing `prof_fallback_insns`.
    pub(super) fn report_qual_violation(
        &mut self,
        qual: super::bytecode::QualKind,
        is_case: bool,
        overlap: bool,
        span: crate::ast::Span,
    ) {
        use super::bytecode::QualKind;
        use crate::ast::stmt::UniquePriority;
        if !sv_parser::is_sv2023() {
            return;
        }
        let up = match qual {
            QualKind::Unique => UniquePriority::Unique,
            QualKind::Unique0 => UniquePriority::Unique0,
            QualKind::Priority => UniquePriority::Priority,
        };
        if !self.unique_check_enabled(Some(&up)) {
            return;
        }
        let (qstr, atype) = match qual {
            QualKind::Unique => ("unique", 32u8),
            QualKind::Unique0 => ("unique0", 64u8),
            QualKind::Priority => ("priority", 128u8),
        };
        let msg = match (is_case, overlap) {
            (true, true) => format!(
                "Warning: {qstr} case statement: multiple items match ({qstr} violation)"
            ),
            (true, false) => format!(
                "Warning: {qstr} case statement: no item matches ({qstr} violation)"
            ),
            (false, true) => format!(
                "Warning: {qstr} if statement: multiple conditions are true ({qstr} violation)"
            ),
            (false, false) => format!(
                "Warning: {qstr} if statement: no condition matches ({qstr} violation)"
            ),
        };
        self.queue_unique_violation(span, msg, atype);
    }

    /// Does `count` true conditions or matching items violate `qual`? `Some`
    /// holds whether it is an overlap or a miss.
    pub(super) fn qual_violation(
        count: usize,
        has_default: bool,
        qual: super::bytecode::QualKind,
    ) -> Option<bool> {
        use super::bytecode::QualKind;
        if count > 1 && qual != QualKind::Priority {
            return Some(true);
        }
        (count == 0 && !has_default && qual != QualKind::Unique0).then_some(false)
    }

    pub(super) fn check_qual_violation(
        &mut self,
        count: usize,
        has_default: bool,
        is_case: bool,
        qual: super::bytecode::QualKind,
        span: crate::ast::Span,
    ) {
        if let Some(overlap) = Self::qual_violation(count, has_default, qual) {
            self.report_qual_violation(qual, is_case, overlap, span);
        }
    }

    /// `report_qual_violation` for a two-state stream, which runs without its
    /// comb entry's process and scope installed. A bail takes the report back
    /// (`ts_restore_saved`), because the four-state re-run queues it again.
    #[cold]
    #[inline(never)]
    pub(super) fn ts_report_qual_violation(
        &mut self,
        qual: super::bytecode::QualKind,
        is_case: bool,
        overlap: bool,
        span: crate::ast::Span,
    ) {
        let queued = self.pending_unique_violations.len();
        let saved = self.ts_fallback_enter();
        self.report_qual_violation(qual, is_case, overlap, span);
        self.ts_fallback_exit(saved);
        if self.pending_unique_violations.len() > queued {
            self.ts_save_list.push((TS_SAVE_QUAL, queued as u64, 0));
        }
    }

    /// IEEE 1800-2023 §12.4.2.1 / §12.5.3.1: mature all pending
    /// unique/unique0/priority violation reports in the Observed region,
    /// emitting each to stderr (like the reference simulator's vsim-8315 /
    /// vsim-8360 warnings) and clearing the queue. Once matured, a report can
    /// no longer be flushed.
    pub(super) fn drain_pending_unique_violations(&mut self) {
        if self.pending_unique_violations.is_empty() {
            return;
        }
        let pending = std::mem::take(&mut self.pending_unique_violations);
        for (_pid, span, msg, _atype, scope) in pending {
            let loc = self
                .span_file_line_in(span, self.scope_src_file(Some(&scope)))
                .map(|l| format!("{l}: "))
                .unwrap_or_default();
            self.record_output(format!("{loc}{msg}"));
            eprintln!("{loc}{msg}");
        }
    }

    #[inline]
    pub(super) fn drain_observed_region(&mut self) {
        // Idle: the body below would return at once.
        if self.pending_observed.is_empty() && self.pending_unique_violations.is_empty() {
            return;
        }
        self.drain_observed_region_slow()
    }

    #[inline(never)]
    fn drain_observed_region_slow(&mut self) {
        // IEEE 1800-2023 §12.4.2.1 / §12.5.3.1: mature pending unique/priority
        // violation reports once the Active region set for this time step has
        // settled.
        if !self.pending_unique_violations.is_empty()
            && !self.dirty_any
            && !self.vpi_synch_due()
            && !self.vpi_put_due()
            && self.event_queue.next_time() != Some(self.time)
            && self.nba_fast.is_empty()
            && self.nba_queue.is_empty()
            && self.packed_nba.is_empty()
            && self.packed_wide_nba.is_empty()
            && self.inactive_queue.is_empty()
        {
            self.drain_pending_unique_violations();
        }
        if self.pending_observed.is_empty() {
            return;
        }
        let probes = std::mem::take(&mut self.pending_observed);
        for probe in probes {
            // Push `this` so member references in the predicate resolve
            // against the property's owning class instance (if any).
            self.this_stack.push(probe.this_handle);
            let outcome = self.eval_expr(&probe.predicate).is_true();
            self.this_stack.pop();
            // Fold into assertion_stats so the coverage DB reflects
            // concurrent-property hits without a separate channel, on the
            // site's own entry: it was keyed by a hash of a synthetic name,
            // tagged `cover` whatever its kind, and had no location.
            let stat = self
                .assertion_stats
                .entry(probe.stat_key)
                .or_insert_with(|| AssertionStat {
                    kind: probe.kind,
                    loc: Some(probe.loc),
                    pass_count: 0,
                    fail_count: 0,
                });
            if outcome {
                if self.coverage_control.record(&probe.dedup_scope, probe.stat_key, true) { stat.pass_count = stat.pass_count.saturating_add(1); }
            } else {
                if self.coverage_control.record(&probe.dedup_scope, probe.stat_key, false) { stat.fail_count = stat.fail_count.saturating_add(1); }
            }
        }
    }

    /// A `$monitor`/`$fmonitor` argument that must NOT drive re-printing:
    /// `$time`, `$stime`, `$realtime` change every step (LRM §21.2.3).
    pub(super) fn is_monitor_time_arg(e: &Expression) -> bool {
        matches!(&e.kind, ExprKind::SystemCall(__z)
        if matches!(
            &**__z,
            SystemCallData { name, .. }
                if matches!(
                    name.as_str(),
                    "$time"
                        | "$stime"
                        | "$realtime"
                        | "$__xz_time_at"
                        | "$__xz_stime_at"
                        | "$__xz_realtime_at"
                )
        ))
    }

    /// The design root is the synthetic multi-top wrapper (§23.3.3): its
    /// children are the real tops, and it never appears in a printed path.
    pub fn root_is_multi_top(&self) -> bool {
        self.module.name == xezim_core::MULTI_TOP_WRAPPER
    }

    /// Printed hierarchical path of an instance scope in signal-key form
    /// (`u_a.u_b`; empty = the root): `<top>.u_a.u_b`. Under the multi-top
    /// wrapper the scope already starts with its own top.
    pub fn hier_path(&self, scope: &str) -> String {
        if scope.is_empty() {
            self.module.name.clone()
        } else if self.root_is_multi_top() {
            scope.to_string()
        } else {
            format!("{}.{}", self.module.name, scope)
        }
    }

    /// The instance scope currently executing — the same precedence `%m` uses:
    /// a sensitivity-driven block records `m_block_scope`, a procedural process
    /// records `current_scope`.
    /// Strip the top module's name from a `%m`-form scope (`tb.u_w` ->
    /// `u_w`; `tb` -> ``), giving the instance path signal keys use.
    pub(super) fn instance_relative_scope(&self, scope: &str) -> String {
        let top = self.module.name.as_str();
        if scope == top {
            return String::new();
        }
        match scope.strip_prefix(top) {
            Some(rest) if rest.starts_with('.') => rest[1..].to_string(),
            _ => scope.to_string(),
        }
    }

    /// The module a class (or an ancestor of it) is declared inside, if any.
    pub(super) fn class_enclosing_module(&self, handle: usize) -> Option<String> {
        let class_name = self
            .heap
            .get(handle)
            .and_then(|o| o.as_ref())
            .map(|i| i.class_name.as_str())?;
        if let Some(hit) = self.class_enclosing_cache.borrow().get(class_name) {
            return hit.clone();
        }
        let v = self.class_enclosing_module_walk(class_name);
        self.class_enclosing_cache
            .borrow_mut()
            .insert(class_name.to_string(), v.clone());
        v
    }

    /// §8/§23.9: the instance whose class an object of a class declared
    /// inside a module (not the top) belongs to — the instance holding the
    /// object's creation scope, or the module's only instance. None
    /// otherwise. Callers check `any_modclass` first.
    #[cold]
    #[inline(never)]
    pub(super) fn modclass_instance(&self, handle: usize) -> Option<String> {
        let enc = self.class_enclosing_module(handle)?;
        if enc == self.module.name {
            return None;
        }
        let paths: Vec<&str> = self
            .module
            .instances
            .iter()
            .filter(|i| i.def_name == enc)
            .map(|i| i.path.as_str())
            .collect();
        if let [only] = paths[..] {
            return Some(only.to_string());
        }
        let birth = self.heap.get(handle)?.as_ref()?.creation_scope();
        let birth = self.instance_relative_scope(birth);
        paths
            .into_iter()
            .filter(|p| birth == *p || birth.strip_prefix(*p).is_some_and(|r| r.starts_with('.')))
            .max_by_key(|p| p.len())
            .map(str::to_string)
    }

    /// §8/§23.9: the instance whose copy of class `cname` runs here, when
    /// `cname` is declared inside a (non-top) module with several instances:
    /// the instance a module-class method runs in, else the one holding the
    /// executing process. Instance-qualified class keys already own their
    /// storage and need no extra instance suffix.
    #[cold]
    #[inline(never)]
    pub(super) fn modclass_static_inst(&self, cname: &str) -> Option<String> {
        let cached = self.modclass_insts.borrow().get(cname).cloned();
        let insts = match cached {
            Some(v) => v,
            None => {
                let top = self.module.name.as_str();
                let paths = self.module.classes.get(cname).and_then(|cd| {
                    let enc = cd.declaring_module.as_deref().filter(|m| *m != top)?;
                    let paths = self
                        .module
                        .instances
                        .iter()
                        .filter(|i| i.def_name == enc)
                        .map(|i| i.path.to_string())
                        .collect::<Vec<_>>();
                    // §8.3 / §23.6: canonical module-class names already
                    // include their owner. Adding it again made reads miss
                    // the initialized cell and execute its initializer twice.
                    if cd.name == cname
                        && paths.iter().any(|owner| {
                            cname
                                .strip_prefix(owner.as_str())
                                .is_some_and(|rest| rest.starts_with('.'))
                        })
                    {
                        return None;
                    }
                    (paths.len() > 1).then(|| std::rc::Rc::new(paths))
                });
                self.modclass_insts
                    .borrow_mut()
                    .insert(cname.to_string(), paths.clone());
                paths
            }
        }?;
        let scope = {
            let a = self.activation_scope.borrow();
            match a.as_deref().filter(|s| !s.is_empty()) {
                Some(s) => s.to_string(),
                None => self.name_resolve_hint.borrow().clone().unwrap_or_default(),
            }
        };
        let scope = self.instance_relative_scope(&scope);
        insts
            .iter()
            .filter(|p| {
                scope == **p
                    || scope
                        .strip_prefix(p.as_str())
                        .is_some_and(|r| r.starts_with('.'))
            })
            .max_by_key(|p| p.len())
            .cloned()
    }

    /// `inst.name` when, in a method of a class declared inside a module,
    /// the bare `name` is an item (unpacked struct, variable) of the instance
    /// `inst` the method runs in — not a local or a property of `this`.
    pub(super) fn modclass_item(&self, name: &str) -> Option<String> {
        if self
            .local_stack
            .last()
            .is_some_and(|l| l.contains_key(name))
        {
            return None;
        }
        if let Some(th) = self.this_stack.last().copied().flatten()
            && self
                .heap
                .get(th)
                .and_then(|o| o.as_ref())
                .is_some_and(|i| i.contains_prop(name))
        {
            return None;
        }
        let q = self.modclass_scoped(name)?;
        (self.module.struct_members.contains_key(&q)
            || self.module.var_decl_types.contains_key(&q)
            || self.signal_name_to_id.contains_key(q.as_str())
            || self.sig_contains_key(&q))
        .then_some(q)
    }

    /// Is any class declared inside a module with several instances
    /// (computed once)? Only then do statics key per instance.
    #[inline]
    pub(super) fn any_multi_modclass(&self) -> bool {
        if !self.any_modclass() {
            return false;
        }
        *self.multi_modclass.get_or_init(|| {
            let top = self.module.name.as_str();
            self.module.classes.values().any(|c| {
                c.declaring_module.as_deref().is_some_and(|m| {
                    m != top
                        && self
                            .module
                            .instances
                            .iter()
                            .filter(|i| i.def_name == m)
                            .nth(1)
                            .is_some()
                })
            })
        })
    }

    /// `C::p` / `C#sig::p` -> the instance `inst`'s own cell (`C#@inst::p`,
    /// `C#sig@inst::p`); the head before `#` still names the class.
    pub(super) fn per_instance_static_key(key: &str, prop: &str, inst: &str) -> String {
        let head = key
            .strip_suffix(prop)
            .and_then(|h| h.strip_suffix("::"))
            .unwrap_or(key);
        let sep = if head.contains('#') { "@" } else { "#@" };
        format!("{}{}{}::{}", head, sep, inst, prop)
    }

    /// `inst.name` while a method of a class declared inside a module runs
    /// in instance `inst` (see `modclass_depth`); None otherwise.
    pub(super) fn modclass_scoped(&self, name: &str) -> Option<String> {
        if self.modclass_depth.get() == 0 {
            return None;
        }
        let inst = self.activation_scope.borrow();
        let inst = inst.as_deref().filter(|i| !i.is_empty())?;
        Some(format!("{}.{}", inst, name))
    }

    /// Enter the collections instance `inst` declares into the innermost
    /// rename frame as `name -> inst.name`, ahead of the frame's formals and
    /// locals (they shadow them), except names the object's class declares.
    pub(super) fn modclass_rename_frame(&mut self, handle: usize, cname: &str, inst: &str) {
        let cached = self.modclass_colls.borrow().get(inst).cloned();
        let names = match cached {
            Some(n) => n,
            None => {
                let pre = format!("{}.", inst);
                let m = &self.module;
                let mut v: Vec<String> = m
                    .arrays
                    .keys()
                    .chain(m.arrays_2d.keys())
                    .chain(m.arrays_nd.keys())
                    .chain(m.associative_arrays.keys())
                    .chain(m.dynamic_arrays.iter())
                    .chain(m.queue_vars.iter())
                    .chain(m.struct_members.keys())
                    .chain(m.instances.iter().map(|i| &*i.path))
                    .filter_map(|k| k.strip_prefix(pre.as_str()))
                    .filter(|r| !r.contains('.') && !r.contains('['))
                    .map(str::to_string)
                    .collect();
                v.sort_unstable();
                v.dedup();
                let n = std::rc::Rc::new(v);
                self.modclass_colls
                    .borrow_mut()
                    .insert(inst.to_string(), n.clone());
                n
            }
        };
        if names.is_empty() {
            return;
        }
        let props = self.class_coll_member_names(cname);
        let own = self.heap.get(handle).and_then(|o| o.as_ref());
        let entries: Vec<(String, String)> = names
            .iter()
            .filter(|n| {
                !props.contains(*n)
                    && !own.is_some_and(|i| i.contains_prop(*n))
                    && !self.collection_is_static_in(cname, n)
                    && self.static_fixed_key_in(cname, n).is_none()
            })
            .map(|n| (n.clone(), format!("{}.{}", inst, n)))
            .collect();
        if let Some(frame) = self.local_dyn.last_mut() {
            frame.splice(0..0, entries);
        }
    }

    pub(super) fn class_enclosing_module_walk(&self, class_name: &str) -> Option<String> {
        let mut cur: Option<String> = Some(class_name.to_string());
        let mut hops = 0;
        while let Some(cn) = cur {
            hops += 1;
            if hops > 64 {
                break;
            }
            let cd = self.module.classes.get(&cn)?;
            if let Some(m) = &cd.declaring_module {
                return Some(m.clone());
            }
            if let Some(enc) = &cd.enclosing {
                return Some(enc.clone());
            }
            cur = cd.extends.clone();
        }
        None
    }

    /// The instance scope `%m` names the running statement after: a comb or edge
    /// block's, else the process's. `current_scope` alone is the last process's
    /// while such a block runs.
    pub(super) fn running_instance_scope(&self) -> &str {
        if self.m_block_active || self.current_scope.is_empty() {
            &self.m_block_scope
        } else {
            &self.current_scope
        }
    }

    pub(super) fn active_instance_scope(&self) -> String {
        if !self.m_block_scope.is_empty() {
            self.m_block_scope.clone()
        } else {
            self.current_scope.clone()
        }
    }

    /// §21.2.1.7 `%m`: the hierarchical name of the scope holding the running
    /// statement — instance path, then the process's block label and the
    /// named-block chain. A subroutine or class method names its DECLARING
    /// scope (`pk.f`, `tb.u.mf`, `pk.C.show`), not the caller's.
    pub(super) fn m_path(&self) -> String {
        if self.monitor_m_active {
            // Slot-end $monitor / $strobe re-render: the path captured when
            // the task executed.
            return self.monitor_m_suffix.clone();
        }
        let first = self.m_scope_stack.first().map(|s| s.as_str());
        // A subroutine declared in a package or another instance: its
        // entry carries the absolute declaring path.
        if let Some(root) = first.and_then(|f| f.strip_prefix(M_ROOT_MARK)) {
            let mut out = root.to_string();
            for sc in &self.m_scope_stack[1..] {
                out.push('.');
                out.push_str(sc.trim_start_matches(M_SUBR_MARK));
            }
            return out;
        }
        let in_subroutine = first.is_some_and(|f| f.starts_with(M_SUBR_MARK));
        // A class method body (its entry clears the lexical chain, so any
        // subroutine it calls shows up as a marked entry instead).
        if !in_subroutine {
            if let Some(Some(cname)) = self.class_context_stack.last() {
                let mut out = self.class_m_root(cname);
                if let Some((method, _)) = self.static_local_syncs.last() {
                    out.push('.');
                    out.push_str(method.rsplit("::").next().unwrap_or(method));
                }
                for sc in &self.m_scope_stack {
                    out.push('.');
                    out.push_str(sc);
                }
                return out;
            }
        }
        // A comb/edge block names its own instance (empty = the root); a
        // process names the scope `run_process` installed.
        let inst = if self.m_block_active || self.current_scope.is_empty() {
            self.m_block_scope.as_str()
        } else {
            self.current_scope.as_str()
        };
        let mut out = self.hier_path(inst);
        if !self.m_block_active && !in_subroutine && self.func_call_stack.is_empty() {
            if let Some(l) = self.process_m_label.get(&self.current_pid) {
                out.push('.');
                out.push_str(l);
            }
        }
        for sc in &self.m_scope_stack {
            out.push('.');
            out.push_str(sc.trim_start_matches(M_SUBR_MARK));
        }
        out
    }

    /// §33.7 `%l`: the `library.cell` binding of the module instance
    /// containing the display. Every definition binds from `work` (the
    /// one library configurations resolve in), and the cell is the
    /// definition the containing instance instantiates — not the
    /// instance's hierarchical name, which is what `%m` prints.
    pub(super) fn l_path(&self) -> String {
        let scope = self.active_instance_scope();
        let cell = self
            .instance_by_path(&scope)
            .map(|i| i.def_name.to_string())
            .unwrap_or_else(|| self.current_module_def().to_string());
        format!("work.{cell}")
    }

    /// §20.12: the STATIC scope of the running statement — `m_path` with the
    /// subroutine frames dropped. Assert-control scope selection matches the
    /// scope an assertion is DECLARED in (an instance, a generate or a named
    /// block); a function or task is not a selectable scope, so the dynamic
    /// subroutine frames must not leak into the control identity (CTL02: a
    /// `$assertoff` naming the function must select nothing). Labelled
    /// assertions do not use this — their label's enclosing block may be the
    /// subroutine itself, so they match on the full `m_path` (CTL06).
    pub(super) fn static_m_path(&self) -> String {
        if self.monitor_m_active {
            return self.monitor_m_suffix.clone();
        }
        let first = self.m_scope_stack.first().map(|s| s.as_str());
        // A subroutine declared in a package or another instance: its entry
        // carries the absolute declaring path — keep the declaring scope,
        // drop the subroutine leaf.
        if let Some(root) = first.and_then(|f| f.strip_prefix(M_ROOT_MARK)) {
            let mut out = root.to_string();
            for sc in &self.m_scope_stack[1..] {
                if sc.starts_with(M_SUBR_MARK) {
                    continue;
                }
                out.push('.');
                out.push_str(sc);
            }
            return out;
        }
        let in_subroutine = first.is_some_and(|f| f.starts_with(M_SUBR_MARK));
        // A class method body: the class's declaring scope, without the
        // method segment (a method is not a selectable scope either).
        if !in_subroutine {
            if let Some(Some(cname)) = self.class_context_stack.last() {
                let mut out = self.class_m_root(cname);
                for sc in &self.m_scope_stack {
                    if sc.starts_with(M_SUBR_MARK) {
                        continue;
                    }
                    out.push('.');
                    out.push_str(sc);
                }
                return out;
            }
        }
        // A comb/Edge block names its own instance (empty = the root); a
        // process names the scope `run_process` installed.
        let inst = if self.m_block_active || self.current_scope.is_empty() {
            self.m_block_scope.as_str()
        } else {
            self.current_scope.as_str()
        };
        let mut out = self.hier_path(inst);
        if !self.m_block_active && !in_subroutine && self.func_call_stack.is_empty() {
            if let Some(l) = self.process_m_label.get(&self.current_pid) {
                out.push('.');
                out.push_str(l);
            }
        }
        for sc in &self.m_scope_stack {
            if sc.starts_with(M_SUBR_MARK) {
                continue;
            }
            out.push('.');
            out.push_str(sc);
        }
        out
    }
}

/// A queued update of a signal: an entry of `nba_fast`, `nba_queue` or
/// `delayed_nba_map` (`Simulator::supersede_clocking_drives`). The delayed
/// slot carries the map's `(due_time, seq)` key, not a positional index —
/// the single unified map is ordered by that key (#1872 P2 item 2).
#[derive(Clone, Copy)]
enum NbaSlot {
    Fast(usize),
    Queue(usize),
    Delayed((u64, u64)),
}
