//! Simulator jit runtime.

use super::*;

pub(super) struct CaseComparison {
    selector: Value,
    width: u32,
    unsigned: bool,
}

impl Simulator {
    #[inline]
    pub(crate) fn jit_load_signal_slice_xz(&self, id: usize, lo: u32, w: u32) -> u64 {
        self.signal_table
            .get(id)
            .filter(|v| lo < v.width)
            .map_or(0, |v| v.slice_bits_swar(lo as usize, w as usize).1)
    }

    /// JIT bridge: Path B X/Z pre-check. Returns true if ANY signal in
    /// `ids` currently has X or Z bits set (i.e. its raw_bits xz part
    /// is non-zero). Called from the JIT-emitted prelude. When true,
    /// the JIT bails (returns 1) without writing anything, and the
    /// dispatch in `exec_bytecode` runs the interpreter for that
    /// execution while keeping the JIT armed for next time.
    pub(crate) fn jit_inputs_have_xz(&self, ids: &[u32]) -> bool {
        for &id in ids {
            let i = id as usize;
            if i >= self.signal_table.len() {
                continue;
            }
            let (_v, x) = self.signal_table[i].raw_bits();
            if x != 0 {
                return true;
            }
            // Wide signals: raw_bits truncates at 64 bits. Check the
            // tail explicitly so we don't miss X/Z above bit 63.
            if self.signal_widths[i] > 64 {
                let val = &self.signal_table[i];
                for bit in 64..val.width as usize {
                    match val.get_bit(bit) {
                        LogicBit::X | LogicBit::Z => return true,
                        _ => {}
                    }
                }
            }
        }
        false
    }

    /// JIT bridge: mirror `Insn::BlockingAssign` — width-mask the
    /// incoming val_bits, compare against current signal value, mark
    /// dirty + propagate if changed. Preserves `is_signed` from the
    /// signal's declared sign so readers get correct arithmetic.
    #[inline]
    /// JIT bridge: the X/Z plane of a signal (see `xezim_jit_load_signal_xz`).
    pub(crate) fn jit_load_signal_xz(&self, id: usize) -> u64 {
        if is_packed_id(id) {
            return self.packed.raw(id).1;
        }
        if id >= self.signal_table.len() {
            return 0;
        }
        self.signal_table[id].raw_bits().1
    }

    /// JIT bridge: 4-state blocking write. Mirrors `jit_store_signal` but
    /// carries the X/Z plane instead of forcing the value 2-state.
    pub(crate) fn jit_store_signal_4s(
        &mut self,
        id: usize,
        val_bits: u64,
        xz_bits: u64,
        width: u32,
    ) {
        if is_packed_id(id) {
            let sig_w = self.packed.width(id);
            let w = if width == 0 { sig_w } else { width };
            let mask = if w >= 64 { u64::MAX } else { (1u64 << w) - 1 };
            self.packed_store(id, val_bits & mask, xz_bits & mask);
            return;
        }
        if id >= self.signal_table.len() {
            return;
        }
        // §6.11.1: a two-state destination drops x/z, as the VM's stores do.
        let (val_bits, xz_bits) = self.ts_scrub_two_state(id, val_bits, xz_bits);
        let sig_w = self.signal_widths[id];
        let w = if width == 0 { sig_w } else { width };
        let mask = if w >= 64 { u64::MAX } else { (1u64 << w) - 1 };
        let forced = !self.forced_signals.is_empty() && self.forced_signals.contains_key(&id);
        // No-change fast exit on raw planes — the overwhelmingly common case
        // in a settled design — before any Value is built. Only exact-width
        // Inline storage takes it; everything else falls through to the
        // full compare (resize semantics, Wide, real).
        if w == sig_w && !forced {
            if let Some([ov, ox]) = self.signal_inline_bits.get(id) {
                if *ov == val_bits & mask && *ox == xz_bits & mask {
                    return;
                }
            } else if let Some((ov, ox)) = self.signal_table[id].inline_planes() {
                if ov == val_bits & mask && ox == xz_bits & mask {
                    return;
                }
            }
        }
        // A whole store to an inline integral signal changes the planes in
        // place and reports the write as the two-state executor's stores do
        // (`ts_store_xz`): the mirror, the dirty mark and the write observer,
        // without building a `Value` and running every hook of `write_sig!`.
        // The cases that need those hooks (`--warn-x`, a value trace, a
        // forced target) keep the full path, as the two-state executor
        // leaves them to the VM.
        if w == sig_w
            && !forced
            && !self.warn_x
            && self.value_trace_ids.is_none()
            && self.soa_read_ok.get(id).copied().unwrap_or(false)
        {
            let (v, x) = (val_bits & mask, xz_bits & mask);
            if let Some((ov, ox)) = self.signal_table[id].inline_planes() {
                self.signal_table[id].set_inline_planes(v, x);
                self.sync_mirror(id);
                self.mark_dirty_id(id);
                self.table_modified = true;
                self.after_signal_write_premirrored_masked(id, (v ^ ov) | (x ^ ox));
                return;
            }
        }
        let mut new_val = Value::from_inline(val_bits & mask, xz_bits & mask, w);
        if w != sig_w {
            new_val = new_val.resize(sig_w);
        }
        new_val.is_signed = self.signal_signed[id];
        if forced {
            // §23.3.3: before the compare (see `note_port_store`).
            self.note_port_store(id, 0, &new_val, None);
        }
        if self.signal_table[id] != new_val {
            self.mark_dirty_id(id);
            write_sig!(self, id, new_val);
            self.table_modified = true;
        }
    }

    pub(crate) fn jit_store_signal(&mut self, id: usize, val_bits: u64, width: u32) {
        if is_packed_id(id) {
            let sig_w = self.packed.width(id);
            let w = if width == 0 { sig_w } else { width };
            let mask = if w >= 64 { u64::MAX } else { (1u64 << w) - 1 };
            self.packed_store(id, val_bits & mask, 0);
            return;
        }
        if id >= self.signal_table.len() {
            return;
        }
        let sig_w = self.signal_widths[id];
        let w = if width == 0 { sig_w } else { width };
        let mut new_val = Value::from_u64(val_bits, w);
        if w != sig_w {
            new_val = new_val.resize(sig_w);
        }
        new_val.is_signed = self.signal_signed[id];
        if !self.forced_signals.is_empty() && self.forced_signals.contains_key(&id) {
            // §23.3.3: before the compare (see `note_port_store`).
            self.note_port_store(id, 0, &new_val, None);
        }
        if self.signal_table[id] != new_val {
            self.mark_dirty_id(id);
            write_sig!(self, id, new_val);
            self.table_modified = true;
        }
    }

    /// JIT bridge: mirror `Insn::NbaAssign` — push an `NbaFast` entry.
    /// `apply_nba` later commits to `signal_table` at the end-of-cycle.
    #[inline]
    /// JIT bridge: 4-STATE non-blocking schedule. Mirrors `jit_schedule_nba`
    /// but carries the X/Z plane. Without it the JIT dropped every unknown on
    /// its way to `signal_table` — an uninitialised `val <= (val << 1) + 1`
    /// settled to a concrete number instead of staying x.
    pub(crate) fn jit_schedule_nba_4s(
        &mut self,
        id: usize,
        val_bits: u64,
        xz_bits: u64,
        width: u32,
    ) {
        if is_packed_id(id) {
            let sig_w = self.packed.width(id);
            let w = if width == 0 { sig_w } else { width };
            let mask = if w >= 64 { u64::MAX } else { (1u64 << w) - 1 };
            self.queue_packed_nba(id, val_bits & mask, xz_bits & mask);
            return;
        }
        if id >= self.signal_table.len() {
            return;
        }
        // §6.11.1: a two-state destination drops x/z, as the VM's stores do.
        let (val_bits, xz_bits) = self.ts_scrub_two_state(id, val_bits, xz_bits);
        let sig_w = self.signal_widths[id];
        let w = if width == 0 { sig_w } else { width };
        let mask = if w >= 64 { u64::MAX } else { (1u64 << w) - 1 };
        let mut val = Value::from_inline(val_bits & mask, xz_bits & mask, w);
        if w != sig_w {
            val = val.resize(sig_w);
        }
        val.is_signed = self.signal_signed[id];
        self.jit_queue_nba_whole(id, val);
    }

    pub(crate) fn jit_schedule_nba(&mut self, id: usize, val_bits: u64, width: u32) {
        if is_packed_id(id) {
            let sig_w = self.packed.width(id);
            let w = if width == 0 { sig_w } else { width };
            let mask = if w >= 64 { u64::MAX } else { (1u64 << w) - 1 };
            self.queue_packed_nba(id, val_bits & mask, 0);
            return;
        }
        if id >= self.signal_table.len() {
            return;
        }
        let sig_w = self.signal_widths[id];
        let w = if width == 0 { sig_w } else { width };
        let mut val = Value::from_u64(val_bits, w);
        if w != sig_w {
            val = val.resize(sig_w);
        }
        val.is_signed = self.signal_signed[id];
        self.jit_queue_nba_whole(id, val);
    }

    /// JIT Stage 4 Tier A: leaner NBA scheduling.  Caller (JIT codegen)
    /// guarantees that `val_bits` is already masked to
    /// `signal_widths[id]` and that `id` is in range — so we skip the
    /// bounds check, width compare, and Value::resize.  The bulk of
    /// the per-call cost (HashMap insert + Vec push) remains.
    #[inline]
    pub(crate) fn jit_schedule_nba_fast(&mut self, id: usize, val_bits: u64) {
        if is_packed_id(id) {
            let sig_w = self.packed.width(id);
            let mask = if sig_w >= 64 { u64::MAX } else { (1u64 << sig_w) - 1 };
            self.queue_packed_nba(id, val_bits & mask, 0);
            return;
        }
        let sig_w = self.signal_widths[id];
        let mut val = Value::from_u64(val_bits, sig_w);
        val.is_signed = self.signal_signed[id];
        self.jit_queue_nba_whole(id, val);
    }

    /// Queue a whole-value nonblocking write as the VM's `NbaAssign` arm
    /// queues it (§10.4.2): an entry already queued for the signal is
    /// superseded in place (last write wins), otherwise a new entry is
    /// pushed. Nothing is elided against the current value: a blocking write
    /// later in the same region must not survive the NBA, and a no-op is
    /// dropped at commit (`apply_nba_entry`) anyway.
    #[inline]
    fn jit_queue_nba_whole(&mut self, id: usize, val: Value) {
        if let Some(i) = self.nba_slot(id) {
            self.nba_fast[i].value = val;
            self.nba_fast[i].mask = None;
        } else {
            self.nba_fast_index.insert(id, self.nba_fast.len());
            self.nba_fast.push(NbaFast {
                block_index: 0,
                signal_id: id,
                value: val,
                mask: None,
            });
        }
    }

    /// JIT bridge: mirror `Insn::NbaAssignRange` / `Insn::NbaAssignRangeDyn`
    /// — read-modify-write bits `[hi:lo]` of the target signal (or
    /// the latest in-flight NbaFast entry) with `val_bits` occupying
    /// the low `(hi-lo+1)` bits.
    #[inline]
    pub(crate) fn jit_schedule_nba_range(
        &mut self,
        id: usize,
        hi: u32,
        lo: u32,
        val_bits: u64,
        xz_bits: u64,
    ) {
        if is_packed_id(id) {
            let (low, high) = if hi >= lo { (lo, hi) } else { (hi, lo) };
            let cell_w = self.packed.width(id);
            if oob_write_discard(high as i64, low as i64, cell_w) {
                return;
            }
            let high_eff = high.min(cell_w.saturating_sub(1));
            let (mut cv, mut cx) = match self.packed_nba.iter().find(|(i, _, _)| *i == id) {
                Some(&(_, v, x)) => (v, x),
                None => {
                    let (v, x, _) = self.packed.raw(id);
                    (v, x)
                }
            };
            cv = splice_bits(cv, val_bits, low, high_eff);
            cx = splice_bits(cx, xz_bits, low, high_eff);
            self.queue_packed_nba(id, cv, cx);
            return;
        }
        if id >= self.signal_table.len() {
            return;
        }
        let (low, high) = if hi >= lo { (lo, hi) } else { (hi, lo) };
        let w = high - low + 1;
        // 4-state: the X/Z plane rides along — dropping it here silently
        // forced every JIT-stored unknown to 0 the moment the block ran
        // (the old 2-state pre-check masked this by never running on X).
        let val = Value::from_inline(val_bits, xz_bits, w);
        // Compose onto latest nba_fast entry if any, else onto
        // signal_table's current value — exactly matches the
        // interpreter's NbaAssignRange read-modify-write pattern.
        let sig_w = self.signal_widths[id];
        let high_eff = high.min(sig_w.saturating_sub(1));
        if oob_write_discard(high as i64, low as i64, sig_w) {
            return;
        }
        if let Some(i) = self.nba_slot(id) {
            let target = &mut self.nba_fast[i].value;
            for bit_pos in low..=high_eff {
                target.set_bit(bit_pos as usize, val.get_bit((bit_pos - low) as usize));
            }
            if let Some(existing_mask) = &mut self.nba_fast[i].mask {
                if existing_mask.width != sig_w {
                    *existing_mask = existing_mask.resize(sig_w);
                }
                for bit_pos in low..=high_eff {
                    existing_mask.set_bit_code(bit_pos as usize, 1);
                }
            }
            return;
        }
        let mut new_val = self.signal_table[id].clone();
        let mut nba_mask = Value::zero(sig_w);
        for bit_pos in low..=high_eff {
            new_val.set_bit(bit_pos as usize, val.get_bit((bit_pos - low) as usize));
            nba_mask.set_bit_code(bit_pos as usize, 1);
        }
        self.nba_fast_index.insert(id, self.nba_fast.len());
        self.nba_fast.push(NbaFast {
            block_index: 0,
            signal_id: id,
            value: new_val,
            mask: Some(nba_mask),
        });
    }

    /// JIT bridge: schedule non-blocking assignment to a dynamic bit-index.
    #[inline]
    pub(crate) fn jit_schedule_nba_bit(&mut self, id: usize, idx: usize, v: u64, x: u64) {
        if is_packed_id(id) {
            if let Ok(b) = u32::try_from(idx) {
                self.jit_schedule_nba_range(id, b, b, v & 1, x & 1);
            }
            return;
        }
        if id >= self.signal_table.len() {
            return;
        }
        let bit = match (v & 1, x & 1) {
            (0, 0) => LogicBit::Zero,
            (1, 0) => LogicBit::One,
            (0, _) => LogicBit::X,
            _ => LogicBit::Z,
        };
        if let Some(i) = self.nba_slot(id) {
            self.nba_fast[i].value.set_bit(idx, bit);
            if let Some(existing_mask) = &mut self.nba_fast[i].mask {
                if existing_mask.width != self.signal_widths[id] {
                    *existing_mask = existing_mask.resize(self.signal_widths[id]);
                }
                existing_mask.set_bit_code(idx, 1);
            }
            return;
        }
        let mut new_val = self.signal_table[id].clone();
        new_val.set_bit(idx, bit);
        let mut nba_mask = Value::zero(self.signal_widths[id]);
        nba_mask.set_bit_code(idx, 1);
        self.nba_fast_index.insert(id, self.nba_fast.len());
        self.nba_fast.push(NbaFast {
            block_index: 0,
            signal_id: id,
            value: new_val,
            mask: Some(nba_mask),
        });
    }

    /// JIT bridge: perform a blocking assign to a dynamic bit-range.
    #[inline]
    pub(crate) fn jit_blocking_assign_range(
        &mut self,
        id: usize,
        hi: u32,
        lo: u32,
        mut val_bits: u64,
        mut xz_bits: u64,
    ) {
        if is_packed_id(id) {
            let (low, high) = if hi >= lo { (lo, hi) } else { (hi, lo) };
            let cell_w = self.packed.width(id);
            if oob_write_discard(high as i64, low as i64, cell_w) {
                return;
            }
            let high_eff = high.min(cell_w.saturating_sub(1));
            let (mut cv, mut cx, _) = self.packed.raw(id);
            cv = splice_bits(cv, val_bits, low, high_eff);
            cx = splice_bits(cx, xz_bits, low, high_eff);
            self.packed_store(id, cv, cx);
            return;
        }
        if id >= self.signal_table.len() {
            return;
        }
        // §6.11.1/§6.11.2: 2-state signals drop X/Z -> 0 on partial writes too.
        if xz_bits != 0 && self.signal_two_state.get(id).copied().unwrap_or(false) {
            val_bits &= !xz_bits;
            xz_bits = 0;
        }
        let (low, high) = if hi >= lo { (lo, hi) } else { (hi, lo) };
        let w = high - low + 1;
        // §10.6.2: a forced signal keeps its forced value. The paths below
        // write the table directly, past `write_sig!`, so check here as the
        // VM's `BlockingAssignRange` does, and store into the other bits of
        // a variable forced only in part as it does.
        if !self.forced_signals.is_empty() && self.forced_signals.contains_key(&id) {
            if self.partly_forced_variable(id) {
                let pw = w.min(64);
                let m = if pw >= 64 { u64::MAX } else { (1u64 << pw) - 1 };
                let piece = Value::from_inline(val_bits & m, xz_bits & m, pw);
                self.store_partly_forced(id, low as usize, &piece);
            }
            return;
        }
        let sig_w = self.signal_widths[id];
        // Word path: masked insert on the raw planes when everything fits
        // one u64 — replaces the per-bit get_bit/set_bit loop (which was a
        // top-five profile entry on ibex: every RAM byte-lane write walks
        // this). Semantics identical: bits beyond the signal's width are
        // silently dropped.
        if sig_w <= 64 && low < 64 {
            if let Some((ov, ox)) = self.signal_table[id].inline_planes() {
                let span_mask = if w >= 64 { u64::MAX } else { (1u64 << w) - 1 };
                let sig_mask = if sig_w >= 64 {
                    u64::MAX
                } else {
                    (1u64 << sig_w) - 1
                };
                let m = (span_mask << low) & sig_mask;
                let nv = (ov & !m) | ((val_bits << low) & m);
                let nx = (ox & !m) | ((xz_bits << low) & m);
                if nv != ov || nx != ox {
                    self.signal_table[id].set_inline_planes(nv, nx);
                    self.sync_mirror(id);
                    self.signal_table[id].is_signed = self.signal_signed[id];
                    self.mark_dirty_id(id);
                    self.table_modified = true;
                    self.after_signal_write(id);
                }
                return;
            }
        }
        // Single-bit write to a WIDE signal (the BitDyn bridges): patch the
        // storage bit, the mirror's low word, and the has_xz hint
        // incrementally — the general path below costs two full raw_bits
        // repacks plus a whole-value has_xz walk per write, which dominated
        // the profile once wide-signal blocks went native. The hint is only
        // ever tightened via a scan when an xz bit was actually cleared
        // (reset transitions), so the steady state never scans.
        if w == 1 && sig_w > 64 {
            if low >= sig_w {
                return;
            }
            let src_bit = Value::from_inline(val_bits & 1, xz_bits & 1, 1).get_bit(0);
            let old_bit = self.signal_table[id].get_bit(low as usize);
            if old_bit == src_bit {
                return;
            }
            self.signal_table[id].set_bit(low as usize, src_bit);
            if let Some(slot) = self.signal_inline_bits.get_mut(id) {
                if low < 64 {
                    let m = 1u64 << low;
                    slot[0] = (slot[0] & !m) | ((val_bits & 1) << low);
                    slot[1] = (slot[1] & !m) | ((xz_bits & 1) << low);
                }
            }
            if let Some(hx) = self.signal_has_xz.get_mut(id) {
                if xz_bits & 1 != 0 {
                    *hx = 1;
                } else if *hx != 0 {
                    // The written bit went xz -> valid; other bits may still
                    // be xz. Scan only on this clearing transition — leaving
                    // the hint stuck at 1 would permanently demote every
                    // native block reading this signal.
                    *hx = if self.signal_table[id].has_xz() { 1 } else { 0 };
                }
            }
            self.signal_table[id].is_signed = self.signal_signed[id];
            self.mark_dirty_id(id);
            self.table_modified = true;
            self.after_signal_write_premirrored(id);
            return;
        }
        let changed = if w <= 64 {
            self.signal_table[id].splice_bits64(low as usize, val_bits, xz_bits, w as usize)
        } else {
            let val = Value::from_inline(val_bits, xz_bits, w);
            let high_eff = high.min(sig_w.saturating_sub(1));
            if oob_write_discard(high as i64, low as i64, sig_w) {
                return;
            }
            let mut changed = false;
            for bit_pos in low..=high_eff {
                let src_bit = val.get_bit((bit_pos - low) as usize);
                if self.signal_table[id].get_bit(bit_pos as usize) != src_bit {
                    self.signal_table[id].set_bit(bit_pos as usize, src_bit);
                    changed = true;
                }
            }
            changed
        };
        if changed {
            // ONE mirror sync for the whole span (raw_bits walks 64
            // LogicBits and has_xz the full value — never per changed bit),
            // and the premirrored hook skips the duplicate repack
            // `after_signal_write` would otherwise redo.
            self.sync_mirror(id);
            self.signal_table[id].is_signed = self.signal_signed[id];
            self.mark_dirty_id(id);
            self.table_modified = true;
            self.after_signal_write_premirrored(id);
        }
    }

    /// JIT bridge: load an array element as u64.
    ///
    /// **Width contract:** array element widths must be ≤ 64.
    /// `block_signals_fit_u64` does not currently scan array element
    /// widths (only direct signal references); if a JIT-compiled block
    /// reads a wide unpacked-array element, the read truncates silently.
    /// The current JIT lowering does not emit array-element loads for
    /// any block that would hit a wide element width, so this is a
    /// belt-and-suspenders assert.
    #[inline]
    pub(crate) fn jit_load_array_elem(&mut self, name: &str, idx: i64) -> u64 {
        if let Some(eid) = self.get_array_elem_id(name, idx) {
            if is_packed_id(eid) {
                return self.packed.read(eid).to_u64().unwrap_or(0);
            }
            debug_assert!(
                self.signal_widths[eid] <= 64,
                "jit_load_array_elem called on wide elem array={} idx={} width={}",
                name,
                idx,
                self.signal_widths[eid],
            );
            self.signal_table[eid].to_u64().unwrap_or(0)
        } else {
            0
        }
    }

    /// True when NO class object can exist: the heap holds only the index-0
    /// null sentinel (`heap: vec![None]`), so `heap.is_empty()` is NEVER true
    /// after construction — every guard spelled that way was dead code, and
    /// class-free designs paid the class-resolution probes on every indexed
    /// access.
    #[inline(always)]
    pub(super) fn no_class_objects(&self) -> bool {
        // §8.9: a static unpacked struct of a parameterized class gets its
        // per-specialization holder object on first use, so it counts too.
        // A static array has its cells with no object at all.
        self.heap.len() <= 1 && self.static_struct_names.is_empty() && !self.has_static_class_arrays
    }

    /// Id-keyed write with the same bookkeeping as `fast_signal_write`'s
    /// resolved branches: element-width resize, declared signedness, change
    /// compare, `write_sig!` (which respects `forced_signals`), dirty mark.
    #[inline]
    pub(super) fn fast_signal_write_id(&mut self, id: usize, val: &Value) -> bool {
        // Packed-arena cell: no per-signal table slots (the indexing below
        // panics on the arena id — found by the issue #147 write/read-race
        // test's plain `mem[5] = v` init). A whole-element blocking write
        // commits immediately, like assign_value's packed range splice.
        if is_packed_id(id) {
            return self.packed_store_value(id, val);
        }
        let resized = if self.signal_real.get(id).copied().unwrap_or(false) || val.is_real {
            self.fit_value_to_signal(id, val)
        } else {
            let width = self.signal_widths[id];
            // §6.16: a string cell keeps a text longer than its placeholder
            // width, as the interpreter's `store_named_cell` does.
            if val.width > width
                && width == super::string_members::STRING_CELL_WIDTH
                && self.signal_is_string.get(id).copied().unwrap_or(false)
            {
                let changed = self.signal_table[id] != *val;
                if changed {
                    write_sig!(self, id, val.clone());
                    self.table_modified = true;
                    self.mark_dirty_id(id);
                }
                return changed;
            }
            let mut resized = val.resize(width);
            // §6.11.1/§10.7: a 2-state destination drops X/Z on every write.
            if self.signal_two_state.get(id).copied().unwrap_or(false) && resized.has_xz() {
                resized = resized.to_two_state();
            }
            resized.is_signed = self.signal_signed[id];
            resized
        };
        // §23.3.3: before the compare (see `note_port_store`).
        if !self.forced_signals.is_empty() && self.forced_signals.contains_key(&id) {
            self.note_port_store(id, 0, &resized, None);
        }
        let changed = self.signal_table[id] != resized;
        if changed {
            write_sig!(self, id, resized);
            self.table_modified = true;
            self.mark_dirty_id(id);
        }
        changed
    }

    /// Fast signal write: update both signal_table and signals HashMap.
    #[inline]
    pub(super) fn fast_signal_write(&mut self, name: &str, val: Value) -> bool {
        if let Some(&id) = self.signal_name_to_id.get(name) {
            self.fast_signal_write_id(id, &val)
        } else if let Some(id) = resolve_array_elem_id(name, &self.array_first_id)
            .or_else(|| resolve_nd_array_elem_id(name, &self.array_nd_first_id))
        {
            // Array-element fast path. Required because per-element entries
            // are no longer materialised in signal_name_to_id; without this,
            // every $readmemh element falls into the slow path that runs
            // sync_table_to_hashmap (O(num_signals) per call), which on E902
            // ballooned simulation memory past 6 GB.
            self.fast_signal_write_id(id, &val)
        } else {
            // Fallback
            self.sync_table_to_hashmap();
            let width = self
                .width_get(name)
                .filter(|w| *w > 0)
                .unwrap_or(val.width);
            let mut resized = if self.name_is_shortreal(name) {
                Value::from_f64(val.to_f64() as f32 as f64)
            } else {
                val.resize(width)
            };
            resized.is_signed = self.signed_signals.contains(name);
            let changed = self.sig_get(name).is_none_or(|p| *p != resized);
            if changed {
                self.mark_dirty(name);
            }
            self.sig_insert(name.to_string(), resized);
            changed
        }
    }

    /// Look up a signal value by name. Consults the indexed signal_table
    /// first (zero-clone branch returns from a Vec read), falling back to
    /// the legacy `signals` HashMap for dynamically created entries
    /// (queue elems, foreach loop vars, in-process var decls, etc.).
    /// This is the single read path that lets us drop the dual-store of
    /// static signals without breaking the fallback callers.
    #[inline]
    pub(super) fn lookup_signal_value(&self, name: &str) -> Option<Value> {
        if let Some(&id) = self.signal_name_to_id.get(name) {
            return Some(self.signal_table[id].clone());
        }
        self.sig_get(name).cloned()
    }

    /// Look up declared width by signal name.
    #[inline]
    pub(super) fn lookup_signal_width(&self, name: &str) -> Option<u32> {
        if let Some(&id) = self.signal_name_to_id.get(name) {
            return Some(self.signal_widths[id]);
        }
        self.width_get(name)
    }

    /// Whether the named signal is signed.
    #[inline]
    pub(super) fn lookup_signal_signed(&self, name: &str) -> bool {
        if let Some(&id) = self.signal_name_to_id.get(name) {
            return self.signal_signed[id];
        }
        self.signed_signals.contains(name)
    }

    /// Whether the named signal is real (`real`/`shortreal`).
    #[inline]
    pub(super) fn lookup_signal_real(&self, name: &str) -> bool {
        if let Some(&id) = self.signal_name_to_id.get(name) {
            return self.signal_real[id];
        }
        self.real_signals.contains(name)
    }

    /// The LRM §11.6.1 SELF-determined width of an expression — the "max of
    /// operand widths" rule with NO carry headroom. `infer_width` deliberately
    /// over-reports (`a+a` -> 9) so temporaries never truncate, but the width
    /// that a shift/divide OPERAND takes from its context must be the LRM
    /// width: using the carry-aware one evaluated `(a<<4)>>2` at 12 bits and
    /// shifted the dropped carry back into range (0x8c for 0x0c).
    /// Returns None for any shape it cannot size WITHOUT evaluation —
    /// crucially it must NEVER fall back to `infer_width`, whose Call arm
    /// EXECUTES the call to learn its width: sizing the operands of
    /// `h.q.sz() == 2 && h.q.popf() == 10` that way ran every side-effectful
    /// method an extra time (the queue came out empty, $urandom sequences
    /// shifted, assoc-array cursors advanced twice). Callers fall back to
    /// their historical behavior on None.
    /// Leaf-only self-determined width (`None` when it cannot be sized without
    /// RUNNING the expression — never executes a call). The operator shapes
    /// (paren, number literal, unary, binary, `inside`, conditional) are owned
    /// by `elaborate::expression_self_width_opt`; [`lrm_self_width`] routes
    /// through that oracle and reaches this only via `TypeEnv::leaf_width_opt`.
    pub(super) fn leaf_lrm_self_width(&mut self, expr: &Expression) -> Option<u32> {
        match &expr.kind {
            ExprKind::SystemCall(bx_system_call)
                if super::bytecode::system_function_carries_arg(&bx_system_call.name) && !bx_system_call.args.is_empty() =>
            {let (_name, args) = (&bx_system_call.name, &bx_system_call.args);
                self.lrm_self_width(&args[0])
            }
            ExprKind::SystemCall(bx_system_call1)
                if super::bytecode::system_function_result(&bx_system_call1.name).is_some() =>
            {let name = &bx_system_call1.name;
                super::bytecode::system_function_result(name).map(|(w, _)| w)
            }
            // The oracle (`expression_self_width_opt`) owns number-literal
            // sizing, so there is no `ExprKind::Number` arm here.
            ExprKind::Ident(h) => {
                // §23.6: sized as the select chain it reads as.
                if h.path.len() >= 3 && h.path[0].name.name == "$root" {
                    if let Some(w) = expr.cached_width.get() {
                        return Some(w);
                    }
                    if let Some((by, holds)) = self.root_member_size(h, expr.span) {
                        let w = self.lrm_self_width(&by);
                        if holds && let Some(w) = w {
                            expr.cached_width.set(Some(w));
                        }
                        return w;
                    }
                }
                // §11.6.1 (#565): a subroutine formal or local is not a
                // module-scope signal, and hides one of its name (§6.21); its
                // frame value carries the declared width (`logic [8:0] s` as a
                // formal sizes `s === x + y`).
                if let Some(name) = self.frame_bound_bare_name(h)
                    && let Some(v) = self.local_stack.last().and_then(|f| f.get(name))
                    && !v.is_real
                    && v.width > 0
                {
                    return Some(v.width);
                }
                if let Some(v) = self.package_constant_value(h) {
                    return Some(v.width);
                }
                let n = self.resolve_hier_name(h);
                if let Some(w) = self
                    .lookup_signal_width(&n)
                    .or_else(|| self.packed_field_width(&n))
                {
                    return Some(w);
                }
                // §11.6.1 (#564): a dotted path rooted at a class VARIABLE
                // (`e.st.sa`, `e.arr[0]`) is sized by walking the declared
                // property types — no object is read.
                if h.path.len() > 1
                    && h.root.is_none()
                    && let Some(w) = self.class_var_path_width(h)
                {
                    return Some(w);
                }
                // A CLASS-FIELD operand (e.g. a `time` / `longint` member of
                // a `uvm_transaction`) isn't a module-scope signal, so the
                // width tables above miss it. Falling back to the live
                // receiver lets a comparison against a literal size the
                // operand correctly: `begin_time != -1` on a 64-bit `time`
                // field otherwise sized `-1` as 32-bit and compared
                // 64-bit-all-ones against 32'hFFFFFFFF as NOT equal.
                // `class_prop_receiver` resolves the receiver to a heap handle,
                // which for a call-rooted chain (`w.me().x`) would RUN the
                // callee. §13.4 lets a call be evaluated once per evaluation and
                // the owning statement owns that one, so only a call-free
                // operand may be probed here.
                if !Self::expr_contains_call(expr) {
                    if h.path.len() >= 2
                        && h.root.is_none()
                        && let Some(w) = self.struct_member_declared_width(expr)
                    {
                        return Some(w);
                    }
                    if let Some((handle, prop)) = self.class_prop_receiver(expr) {
                        if let Some(w) = self.class_prop_width_of(handle, &prop) {
                            return Some(w);
                        }
                    }
                }
                // §11.6.1: ELABORATION FLATTENS an owner-qualified name. `E::ta`
                // does not stay a `MemberAccess` node — it arrives as a single
                // `Ident` whose path is ["E","ta"]. Every probe above keys on a
                // signal name or a live receiver, so a class-STATIC property read
                // from module scope matches none of them: the operand fell back to
                // its self-determined width and `s === E::ta + E::tb` compared the
                // 9-bit 300 against an 8-bit 44.
                //
                // Ask the class declaration table directly. `class_prop_width_impl`
                // with `handle = None` is the static path — no object, no
                // evaluation — so the §13.4 rule that a sizing probe must never RUN
                // a method still holds, and it stays None for every shape it cannot
                // size, which is what the single-segment cases above rely on.
                if h.root.is_none()
                    && h.path.len() > 1
                    && h.path.iter().all(|s| s.selects.is_empty())
                {
                    // The owner is the first segment and the property the last --
                    // exactly what joining the path with '.' and re-splitting it
                    // would yield, without the Vec and String allocation on a path
                    // this hot (`lrm_self_width` runs per operand per evaluation).
                    let owner = h
                        .path
                        .first()
                        .map(|s| s.name.name.as_str())
                        .unwrap_or("");
                    let prop = h
                        .path
                        .last()
                        .map(|s| s.name.name.as_str())
                        .unwrap_or("");
                    if !owner.is_empty() && !prop.is_empty() && owner != prop {
                        if let Some(w) = self
                            .class_prop_width_impl(owner, None, prop)
                            .filter(|w| *w > 0)
                        {
                            return Some(w);
                        }
                    }
                }
                self.constant_width(expr)
            }
            // Unary, Binary, `inside`, and Conditional operator shapes are
            // owned by the oracle (`expression_self_width_opt`), so this leaf
            // function has no arms for them; the recursion those shapes need is
            // done upstream and leaves that recurse reach us through
            // `TypeEnv::leaf_width_opt`.
            // A signal read in a concurrent assertion (`sva_resolve_signals`):
            // the signal's width, kept on the node, or a local variable's
            // (§16.10).
            ExprKind::SystemCall(bx_system_call2) if bx_system_call2.name == SVA_SIG_MARKER => {let (_name, args) = (&bx_system_call2.name, &bx_system_call2.args);
                if let Some(w) = expr.cached_width.get() {
                    return Some(w);
                }
                let w = self.sva_sig_width(args)?;
                if args.len() == 1 {
                    expr.cached_width.set(Some(w));
                }
                Some(w)
            }
            // A select or a member of an aggregate: from the declaration when
            // that says. Else, in a concurrent assertion, the width of its
            // value: evaluating it for that runs once a tick, and is safe
            // when nothing in it has an effect (a call would run again).
            ExprKind::Index { .. } => {
                if let Some((width, _)) = self.frame_select_width(expr) {
                    return Some(width);
                }
                // §11.4.2: a read through a side-effect select is sized by a
                // copy that runs none (`member_read_width_probe`).
                if Self::is_effect_select_read(expr) {
                    let probe = self.member_read_width_probe(expr);
                    return self.lrm_self_width(&probe);
                }
                if let ExprKind::Index { expr: base, .. } = &expr.kind
                    && let Some((_, width, _)) = self.struct_member_packed_element(base)
                {
                    return Some(width);
                }
                if let Some(w) = self.select_width(expr) {
                    return Some(w);
                }
                // A CLASS-MEMBER operand (`c.a`, `this.x`, `arg.a`) is not a
                // module signal, so `select_width` misses it and the comparison
                // used to fall to None — i.e. never widen. Size it from the
                // property's DECLARATION through the live receiver, as the
                // Ident arm above does for a bare class field.
                // `class_prop_receiver` resolves the receiver to a heap handle,
                // which for a call-rooted chain (`w.me().x`) would RUN the
                // callee. §13.4 allows a call ONE evaluation per operand and the
                // owning statement holds that one, so only a call-free operand
                // may be probed here.
                if !Self::expr_contains_call(expr) {
                    if let Some(w) = self.struct_member_declared_width(expr) {
                        return Some(w);
                    }
                    if let Some((handle, prop)) = self.class_prop_receiver(expr) {
                        if let Some(w) = self.class_prop_width_of(handle, &prop) {
                            return Some(w);
                        }
                    }
                }
                // Still unresolved: a packed-struct field, an array element, a
                // class STATIC, a package variable or a virtual-interface
                // member. All of those size from a DECLARATION table.
                if let Some(w) = self.declared_select_width(expr) {
                    return Some(w);
                }
                // §11.6.1 (#564): an element of an array, queue or
                // associative property reached from a class VARIABLE
                // (`e.arr[0]`), sized from the declared property.
                if let ExprKind::Index { expr: base, .. } = &expr.kind
                    && let ExprKind::Ident(h) = &base.kind
                    && h.root.is_none()
                    && h.path.len() > 1
                    && let Some(w) = self.class_var_path_width_impl(h, true)
                {
                    return Some(w);
                }
                (self.active_sva_site.is_some() && Self::cond_expr_is_effect_free(expr, false))
                    .then(|| self.eval_expr(expr).width)
             },
            ExprKind::RangeSelect(_bx_range_select) => {
                // §11.6.1: a select of a formal or local has a declared
                // width even though its base has no entry in the signal table.
                if let Some((width, _)) = self.frame_select_width(expr) {
                    return Some(width);
                }
                // §11.4.2: a read through a side-effect select is sized by a
                // copy that runs none (`member_read_width_probe`).
                if Self::is_effect_select_read(expr) {
                    let probe = self.member_read_width_probe(expr);
                    return self.lrm_self_width(&probe);
                }
                if let Some(w) = self.select_width(expr) {
                    return Some(w);
                }
                // A CLASS-MEMBER operand (`c.a`, `this.x`, `arg.a`) is not a
                // module signal, so `select_width` misses it and the comparison
                // used to fall to None — i.e. never widen. Size it from the
                // property's DECLARATION through the live receiver, as the
                // Ident arm above does for a bare class field.
                // `class_prop_receiver` resolves the receiver to a heap handle,
                // which for a call-rooted chain (`w.me().x`) would RUN the
                // callee. §13.4 allows a call ONE evaluation per operand and the
                // owning statement holds that one, so only a call-free operand
                // may be probed here.
                if !Self::expr_contains_call(expr) {
                    if let Some(w) = self.struct_member_declared_width(expr) {
                        return Some(w);
                    }
                    if let Some((handle, prop)) = self.class_prop_receiver(expr) {
                        if let Some(w) = self.class_prop_width_of(handle, &prop) {
                            return Some(w);
                        }
                    }
                }
                // Still unresolved: a packed-struct field, an array element, a
                // class STATIC, a package variable or a virtual-interface
                // member. All of those size from a DECLARATION table.
                if let Some(w) = self.declared_select_width(expr) {
                    return Some(w);
                }
                // §11.6.1 (#564): an element of an array, queue or
                // associative property reached from a class VARIABLE
                // (`e.arr[0]`), sized from the declared property.
                if let ExprKind::Index { expr: base, .. } = &expr.kind
                    && let ExprKind::Ident(h) = &base.kind
                    && h.root.is_none()
                    && h.path.len() > 1
                    && let Some(w) = self.class_var_path_width_impl(h, true)
                {
                    return Some(w);
                }
                (self.active_sva_site.is_some() && Self::cond_expr_is_effect_free(expr, false))
                    .then(|| self.eval_expr(expr).width)
             },
            ExprKind::MemberAccess(_bx_member_access) => {
                // §26.3: `pkg::P` in a subroutine body, and `pkg::S.m`.
                if let Some(v) = self.package_constant(expr, None) {
                    return (!v.is_real && v.width > 0).then_some(v.width);
                }
                // §11.4.2: a read through a side-effect select is sized by a
                // copy that runs none (`member_read_width_probe`).
                if Self::is_effect_select_read(expr) {
                    let probe = self.member_read_width_probe(expr);
                    return self.lrm_self_width(&probe);
                }
                if let Some(w) = self.select_width(expr) {
                    return Some(w);
                }
                // A CLASS-MEMBER operand (`c.a`, `this.x`, `arg.a`) is not a
                // module signal, so `select_width` misses it and the comparison
                // used to fall to None — i.e. never widen. Size it from the
                // property's DECLARATION through the live receiver, as the
                // Ident arm above does for a bare class field.
                // `class_prop_receiver` resolves the receiver to a heap handle,
                // which for a call-rooted chain (`w.me().x`) would RUN the
                // callee. §13.4 allows a call ONE evaluation per operand and the
                // owning statement holds that one, so only a call-free operand
                // may be probed here.
                if !Self::expr_contains_call(expr) {
                    if let Some(w) = self.struct_member_declared_width(expr) {
                        return Some(w);
                    }
                    // §11.4.11: sizing a nested property must not dereference
                    // a receiver in the unselected arm of a conditional.
                    if matches!(_bx_member_access.expr.kind, ExprKind::MemberAccess(_))
                        && let Some((dt, dims)) = self.operand_path_decl(expr)
                        && dims.is_empty()
                    {
                        if let DataType::TypeReference { name, .. } = &dt
                            && self.module.classes.contains_key(&name.name.name)
                        {
                            return None;
                        }
                        let w = self.struct_or_type_bits(&dt);
                        if w > 0 { return u32::try_from(w).ok(); }
                    }
                    if let Some((handle, prop)) = self.class_prop_receiver(expr) {
                        if let Some(w) = self.class_prop_width_of(handle, &prop) {
                            return Some(w);
                        }
                    }
                }
                // Still unresolved: a packed-struct field, an array element, a
                // class STATIC, a package variable or a virtual-interface
                // member. All of those size from a DECLARATION table.
                if let Some(w) = self.declared_select_width(expr) {
                    return Some(w);
                }
                // §11.6.1 (#564): an element of an array, queue or
                // associative property reached from a class VARIABLE
                // (`e.arr[0]`), sized from the declared property.
                if let ExprKind::Index { expr: base, .. } = &expr.kind
                    && let ExprKind::Ident(h) = &base.kind
                    && h.root.is_none()
                    && h.path.len() > 1
                    && let Some(w) = self.class_var_path_width_impl(h, true)
                {
                    return Some(w);
                }
                (self.active_sva_site.is_some() && Self::cond_expr_is_effect_free(expr, false))
                    .then(|| self.eval_expr(expr).width)
             }
            // A function-call operand: the callee's DECLARED return width,
            // never by running the call (`call_return_width` is what
            // `infer_width` uses for exactly this reason). Without it
            // `f8a() + f8b()` sized as None and the comparison against a
            // 9-bit RHS stayed 8-bit, so 200+100 wrapped to 44.
            ExprKind::Call(bx_call) => { let func = &bx_call.func; self.call_return_width(func) },
            // §6.24.1: a cast is as wide as its size or its type.
            ExprKind::SystemCall(bx_system_call3)
                if matches!(
                    bx_system_call3.name.as_str(),
                    "$__xz_size_cast" | "$__xz_named_cast" | "$__xz_type_cast"
                ) =>
            {let (name, args) = (&bx_system_call3.name, &bx_system_call3.args);
                if name == "$__xz_type_cast" {
                    return self.type_cast_width(args.first()?);
                }
                self.size_cast_width(name, args)
                    .or_else(|| self.type_cast_width(args.first()?))
            }
            // §11.4.12: the operands of a concatenation side by side, `count`
            // times over for a replication.
            ExprKind::Concatenation(parts) => parts
                .iter()
                .try_fold(0, |w, p| Some(w + self.lrm_self_width(p)?)),
            ExprKind::Replication(bx_replication)
                if Self::cond_expr_is_effect_free(&bx_replication.count, false) =>
            {let (count, exprs) = (&bx_replication.count, &bx_replication.exprs);
                let n = u32::try_from(self.eval_expr(count).to_u64()?).ok()?;
                let w = exprs
                    .iter()
                    .try_fold(0u32, |w, p| Some(w + self.lrm_self_width(p)?))?;
                n.checked_mul(w)
            }
            _ => None,
        }
    }

    /// §11.8.2 SELF-DETERMINED operand width, with `None` for "cannot size
    /// without evaluating". The OPERATOR shapes (paren, number literal,
    /// unary, binary, `inside`, conditional) are owned by the single
    /// [`elaborate::expression_self_width_opt`] oracle (shared by the
    /// bytecode compiler); the engine-specific LEAF shapes (signals, locals,
    /// class members, calls, concatenations, replications, system-result
    /// widths) stay here and are reached back through
    /// [`TypeEnv::leaf_width_opt`].
    ///
    /// This function must NEVER run a called method (§13.4): the leaf hooks
    /// it depends on are all side-effect free by construction.
    pub(super) fn lrm_self_width(&mut self, expr: &Expression) -> Option<u32> {
        super::elaborate::expression_self_width_opt(expr, self)
    }

    /// §11.6.1, §26.3: the width of a constant. Without one,
    /// `(a + b) > pkg::P` added at the width of `a` and `b`.
    fn constant_width(&self, expr: &Expression) -> Option<u32> {
        let value = self.constant_value(expr)?;
        (!value.is_real && value.width > 0).then_some(value.width)
    }

    /// The constant that `expr` names: a parameter by its bare name, or
    /// `pkg::P`, a parameter or enum member of a package, with the members of
    /// a struct parameter after it (§26.3). `expr` is an identifier, or the
    /// member access that the same name is in a subroutine body.
    pub(super) fn constant_value(&self, expr: &Expression) -> Option<Value> {
        self.constant_member_value(expr, None)
    }

    /// The package constant that the member access `expr`, or `expr.member`,
    /// names in a subroutine body (§26.3). It comes before any lookup by the
    /// member's own name: a signal `s` gave `pkg::S.s` its width. None when a
    /// variable or a property of the running class has the package's name.
    pub(super) fn package_constant(
        &self,
        expr: &Expression,
        member: Option<&str>,
    ) -> Option<Value> {
        let mut base = expr;
        let mut first = member;
        while let ExprKind::MemberAccess(access) = &base.kind {
            first = Some(access.member.name.as_str());
            base = &access.expr;
        }
        let ExprKind::Ident(h) = &base.kind else {
            return None;
        };
        let root = h.path.first()?.name.name.as_str();
        if !self.module.packages.contains(root)
            || self.sig_contains_key(root)
            || self.frame_bound_bare_name(h).is_some()
        {
            return None;
        }
        let first = h.path.get(1).map(|s| s.name.name.as_str()).or(first)?;
        if self.property_has_member(root, first) {
            return None;
        }
        self.constant_member_value(expr, member)
    }

    /// Whether `prop.member` reads a property of the running method's class
    /// (§8.11): the property is not a handle, or its class declares `member`.
    pub(super) fn property_has_member(&self, prop: &str, member: &str) -> bool {
        let Some(class) = self.lexical_class() else {
            return false;
        };
        if !self.prop_owners(&class).contains_key(prop) {
            return false;
        }
        self.prop_class_type_from_class(&class, prop, None)
            .is_none_or(|c| self.prop_owners(&c).contains_key(member))
    }

    fn constant_member_value(&self, expr: &Expression, member: Option<&str>) -> Option<Value> {
        let mut names: Vec<&str> = member.into_iter().collect();
        let mut base = expr;
        while let ExprKind::MemberAccess(access) = &base.kind {
            names.push(access.member.name.as_str());
            base = &access.expr;
        }
        let ExprKind::Ident(h) = &base.kind else {
            return None;
        };
        if h.root.is_some() || h.path.iter().any(|s| !s.selects.is_empty()) {
            return None;
        }
        names.extend(h.path.iter().rev().map(|s| s.name.name.as_str()));
        names.reverse();
        match names.as_slice() {
            [name] => self.module.parameters.get(*name).cloned(),
            [pkg, name, members @ ..] if self.module.packages.contains(*pkg) => {
                let mut key = format!("{pkg}::{name}");
                for m in members {
                    key.push('.');
                    key.push_str(m);
                }
                let param = self.module.parameters.get(&key).cloned();
                match members {
                    [] => param.or_else(|| self.package_enum_member(pkg, name)),
                    _ => param,
                }
            }
            _ => None,
        }
    }

    /// Declaration-table width of a class-member / handle-member / select
    /// operand, without evaluating anything.
    ///
    /// `lrm_self_width` already resolves a live class member through
    /// `class_prop_receiver` + `class_prop_width_of`; what is left are the
    /// shapes that walk past that: a packed-struct FIELD of a class property
    /// (`c.st.sa`), an element of a class-owned array (`c.arr[i]`), a package
    /// variable (`pkg::pa`), a class static (`E::ta`) and a virtual-interface
    /// member (`vif.data`). All of them are answerable from the elaboration
    /// tables, so the width path stays side-effect free.
    /// The declared width of `v.p1.p2...` where `v` is a class-typed
    /// variable: each segment is a property of the class so far, the
    /// walk descends through class-typed properties and, for a packed
    /// struct property, ends at a field; an indexed last segment is an
    /// element of an array, queue or associative property (§11.6.1).
    fn class_var_path_width(&mut self, h: &HierarchicalIdentifier) -> Option<u32> {
        self.class_var_path_width_impl(h, false)
    }

    /// Borrow the declared `(DataType, unpacked_dims_count)` of a root name
    /// (local, `this` class property, or module variable) without cloning.
    fn root_dt_and_unpacked_dims<'a>(&'a self, name: &str) -> Option<(&'a DataType, usize)> {
        // Collection formals live under their per-call storage keys.
        if let Some(storage) = self.dyn_name_lookup(name)
            && let Some(dt) = self.p_elem_type_ref(&storage)
        {
            let dims = self.array_nd_opt(&storage).map_or_else(
                || if self.has_array_2d(&storage) { 2 } else { 1 },
                |(dims, _)| dims.len(),
            );
            return Some((dt, dims));
        }
        let storage_dims = || -> usize {
            if let Some((dims, _)) = self.array_nd_opt(name) {
                dims.len()
            } else if self.has_array_2d(name) {
                2
            } else if self.has_array_entry(name)
                || self.has_queue_var(name)
                || self.has_dynamic_array(name)
                || self.is_associative_array(name)
            {
                1
            } else {
                0
            }
        };
        if let Some(t) = self.local_typedef_type_of_ref(name) {
            let dt = self.module.typedef_types.get(t)?;
            return Some((dt, storage_dims()));
        }
        let frames = match self.method_local_base.last() {
            Some(&base) => self.local_stack.get(base..).unwrap_or(&[]),
            None => &self.local_stack[..],
        };
        let in_frame = frames.iter().rev().any(|m| m.contains_key(name))
            || self.local_class_type_of(name).is_some();
        if in_frame {
            return None;
        }
        if let Some(h) = self.this_stack.last().copied().flatten()
            && let Some(cn) = self
                .heap
                .get(h)
                .and_then(|o| o.as_ref())
                .map(|i| i.class_name.as_str())
        {
            let mut cur = Some(cn);
            let mut guard = 0;
            while let Some(c) = cur {
                guard += 1;
                if guard > 64 {
                    break;
                }
                let Some(cd) = self.module.classes.get(c) else {
                    break;
                };
                if let Some(dt) = cd.property_types.get(name) {
                    let dims = if let Some((d, _)) = cd.array_nd_properties.get(name) {
                        d.len()
                    } else if let Some((d, _, _)) = cd.array_of_coll_properties.get(name) {
                        d.len() + 1
                    } else if cd.array_properties.contains_key(name)
                        || cd.queue_properties.contains_key(name)
                        || cd.assoc_properties.contains_key(name)
                    {
                        1
                    } else {
                        0
                    };
                    return Some((dt, dims));
                }
                cur = cd.extends.as_deref();
            }
        }
        let dt = self.module.var_decl_types.get(name)?;
        Some((dt, storage_dims()))
    }

    /// Borrow the declared `(DataType, unpacked_dims_count)` of a variable,
    /// indexed collection element, or struct-member chain without evaluating
    /// or cloning any struct type.
    pub(super) fn expr_declared_dt_ref<'a>(
        &'a self,
        expr: &Expression,
    ) -> Option<(&'a DataType, usize)> {
        let mut cur = Self::peel_parens(expr);
        let mut indices = 0usize;
        while let ExprKind::Index { expr: base, .. } = &cur.kind {
            indices += 1;
            cur = Self::peel_parens(base);
        }
        let (dt, dims) = match &cur.kind {
            ExprKind::Ident(h) => {
                if h.root.is_some() || h.path.is_empty() {
                    return None;
                }
                let (mut dt, mut dims) = self.root_dt_and_unpacked_dims(&h.path[0].name.name)?;
                dims = dims.checked_sub(h.path[0].selects.len())?;
                for seg in &h.path[1..] {
                    if dims != 0 {
                        return None;
                    }
                    let DataType::Struct(su) = self.resolve_dt_ref(dt) else {
                        return None;
                    };
                    let (mdt, md_dims) = su.members.iter().find_map(|m| {
                        m.declarators
                            .iter()
                            .find(|md| md.name.name == seg.name.name)
                            .map(|md| (&m.data_type, md.dimensions.len()))
                    })?;
                    dt = mdt;
                    dims = md_dims.checked_sub(seg.selects.len())?;
                }
                (dt, dims)
            }
            ExprKind::MemberAccess(bx_member_access1) => {let (base, member) = (&bx_member_access1.expr, &bx_member_access1.member);
                let (bdt, bdims) = self.expr_declared_dt_ref(base)?;
                if bdims != 0 {
                    return None;
                }
                let DataType::Struct(su) = self.resolve_dt_ref(bdt) else {
                    return None;
                };
                su.members.iter().find_map(|m| {
                    m.declarators
                        .iter()
                        .find(|md| md.name.name == member.name)
                        .map(|md| (&m.data_type, md.dimensions.len()))
                })?
            }
            _ => return None,
        };
        if indices > 0 {
            if dims != indices {
                return None;
            }
            return Some((dt, 0));
        }
        Some((dt, dims))
    }

    /// Packed element geometry of a field reached through an unpacked
    /// struct. It comes from the field declaration, even when the
    /// collection's runtime element has no signal-table metadata (§7.4.1).
    pub(super) fn struct_member_packed_element(
        &self,
        base: &Expression,
    ) -> Option<((i64, i64), u32, bool)> {
        let base = Self::peel_parens(base);
        if !matches!(&base.kind, ExprKind::MemberAccess(_))
            && !matches!(&base.kind, ExprKind::Ident(h) if h.path.len() > 1)
        {
            return None;
        }
        let (dt, dimensions) = self.expr_declared_dt_ref(base)?;
        if dimensions != 0 {
            return None;
        }
        let dims = super::elaborate::packed_full_dims_chained(
            dt, &self.module.parameters, &self.module.typedef_types,
        )?;
        let [range, inner @ ..] = dims.as_slice() else { return None };
        if inner.is_empty() {
            return None;
        }
        let width = inner.iter().try_fold(1_u32, |w, &(left, right)| {
            let size = u32::try_from(left.abs_diff(right).checked_add(1)?).ok()?;
            w.checked_mul(size)
        })?;
        let two_state = super::elaborate::is_type_two_state_resolved(
            dt, &self.module.typedef_types,
        );
        Some((*range, width, two_state))
    }

    /// Declared bit width of a scalar struct-member expression (e.g.
    /// `garr[i].m0`, `gq[i].m0`, `p.m0`, `l.m0`) by borrow, without
    /// evaluating the receiver or cloning the struct type.
    fn struct_member_declared_width(&self, expr: &Expression) -> Option<u32> {
        let (dt, dims) = self.expr_declared_dt_ref(expr)?;
        if dims != 0 {
            return None;
        }
        match self.resolve_dt_ref(dt) {
            DataType::Struct(su) if su.packed => {}
            DataType::IntegerVector { .. }
            | DataType::IntegerAtom { .. }
            | DataType::Implicit { .. }
            | DataType::Enum(_) => {}
            _ => return None,
        }
        let w = super::elaborate::resolve_type_width_env(
            dt,
            Some(&self.module.parameters),
            Some(&self.module.typedefs),
        );
        (w > 0).then_some(w)
    }

    /// `class_var_path_width` for a path whose last segment is indexed by
    /// an enclosing `Index` node (`e.arr[0]` parses that way).
    fn class_var_path_width_impl(
        &mut self,
        h: &HierarchicalIdentifier,
        indexed_last: bool,
    ) -> Option<u32> {
        let decl = self.class_of_var(&h.path[0].name.name)?;
        let mut cls = decl.split('#').next().unwrap_or(&decl).to_string();
        let mut i = 1;
        while i < h.path.len() {
            let seg = &h.path[i];
            let name = seg.name.name.clone();
            let last = i + 1 == h.path.len();
            let owners = self.prop_owners(&cls);
            let (_, cd) = owners.get(&name)?;
            let elem_w = cd
                .array_properties
                .get(&name)
                .map(|&(_, _, w)| w)
                .or_else(|| cd.queue_properties.get(&name).map(|(w, _)| *w))
                .or_else(|| cd.assoc_index_props.get(&name).map(|(w, _)| *w));
            let type_name = cd.properties.get(&name).and_then(|s| s.type_name.clone());
            let whole_w = cd.properties.get(&name).map(|s| s.value.width());
            if last {
                if seg.selects.is_empty() && !indexed_last {
                    if let Some(&(lo, hi, w)) = cd.array_properties.get(&name)
                        && !cd.queue_properties.contains_key(&name)
                        && !cd.assoc_properties.contains_key(&name)
                    {
                        let count = (hi - lo).unsigned_abs() as u32 + 1;
                        return w.checked_mul(count).filter(|&tw| tw > 0);
                    }
                    return whole_w.filter(|w| *w > 0);
                }
                return elem_w.filter(|w| *w > 0);
            }
            if !seg.selects.is_empty() {
                return None;
            }
            let tn = type_name?;
            if self.module.classes.contains_key(tn.as_str()) {
                cls = tn.to_string();
                i += 1;
                continue;
            }
            // A packed struct property: the rest of the path names a field.
            let dt = self.p_type_by_name(&tn)?;
            let fields = xezim_core::elaborate::packed_struct_field_layout(
                &dt,
                &self.module.parameters,
                &self.module.typedefs,
                &self.module.typedef_types,
            )?;
            let rest: Vec<&str> = h.path[i + 1..].iter().map(|s| s.name.name.as_str()).collect();
            if h.path[i + 1..].iter().any(|s| !s.selects.is_empty()) {
                return None;
            }
            let leaf = *rest.last()?;
            let joined = rest.join(".");
            return fields
                .iter()
                .find(|(f, _, _)| f.trim_start_matches('.') == joined)
                .or_else(|| fields.iter().find(|(f, _, _)| f.rsplit('.').next() == Some(leaf)))
                .map(|(_, _, w)| *w)
                .filter(|w| *w > 0);
        }
        None
    }

    /// §10.4.2/§6.12.2: the DECLARED width of a class-property LVALUE whose
    /// path is rooted at a class object — a handle variable (`h.prop`) or a
    /// class name (`C::prop`, flattened by elaboration into a 2-segment
    /// path). Unlike `lrm_self_width`, the flat signal tables are NOT
    /// consulted first: `resolve_hier_name` falls back to the LEAF for
    /// names it cannot bind, so a module-scope signal of the same leaf
    /// name would otherwise win — `hdl2.vec` (a 64-bit property) was sized
    /// 60 from an unrelated module `logic [59:0] vec`. The walk reads only
    /// DECLARED types — no object is read, no method runs — and answers
    /// None for every shape it cannot size.
    pub(super) fn class_prop_lvalue_width(&mut self, h: &HierarchicalIdentifier) -> Option<u32> {
        if h.path.len() > 1 && h.root.is_none() {
            if let Some(w) = self.class_var_path_width(h) {
                return Some(w);
            }
            // Owner-qualified static (`C::prop`) whose class-name head did
            // not resolve through `class_of_var` (e.g. a specialization
            // key): the same tail `lrm_self_width` uses.
            let owner = h.path.first().map(|s| s.name.name.as_str()).unwrap_or("");
            let prop = h.path.last().map(|s| s.name.name.as_str()).unwrap_or("");
            if !owner.is_empty() && !prop.is_empty() && owner != prop {
                if let Some(w) = self
                    .class_prop_width_impl(owner, None, prop)
                    .filter(|w| *w > 0)
                {
                    return Some(w);
                }
            }
        }
        None
    }

    fn declared_select_width(&mut self, expr: &Expression) -> Option<u32> {
        use crate::ast::expr::ExprKind;
        // A chain rooted at a CALL (`w.me().x`, `q.pop_front().addr`) is owned
        // by the statement that memoized its receiver: probing it here would
        // run the callee again and break §13.4's "one call per evaluation".
        // Those shapes stay on the memoized path.
        if Self::expr_contains_call(expr) {
            return None;
        }
        // (a) `base.member`: the field width comes from the packed layout of
        //     the property that `base` names.
        if let ExprKind::MemberAccess(bx_member_access2) = &expr.kind {let (base, member) = (&bx_member_access2.expr, &bx_member_access2.member);
            // A packed array select consumes its outer dimension before
            // naming the struct field. Use the frame's declared layout so
            // a comparison obtains the field width without reading its value.
            if !self.local_stack.is_empty()
                && matches!(Self::peel_parens(base).kind, ExprKind::Index { .. })
                && let Some((_, _, _, hops, _)) = self.frame_packed_target(expr)
                && let Some(PackedHop::Field { w, .. }) = hops.last()
            {
                return Some(*w);
            }
            if let Some((_cls, _prop, _h, dt)) = self.declared_prop_chain_type(base) {
                if let Some(fields) = xezim_core::elaborate::packed_struct_field_layout(
                    &dt,
                    &self.module.parameters,
                    &self.module.typedefs,
                    &self.module.typedef_types,
                ) {
                    if let Some((_, _, w)) = fields.iter().find(|(f, _, _)| {
                        f.rsplit('.').next() == Some(member.name.as_str())
                    }) {
                        if *w > 0 {
                            return Some(*w);
                        }
                    }
                }
            }
        }
        // §11.6.1: every unpacked dimension must be consumed before
        // the expression has the width of one packed element.
        if matches!(expr.kind, ExprKind::Index { .. }) {
            let mut base = expr;
            let mut depth = 0;
            while let ExprKind::Index { expr, .. } = &base.kind {
                base = Self::peel_parens(expr);
                depth += 1;
            }
            if depth >= 2 {
                let local = match &base.kind {
                    ExprKind::Ident(h) if h.root.is_none() && h.path.len() == 1 => self
                        .local_stack
                        .last()
                        .is_some_and(|m| m.contains_key(&h.path[0].name.name)),
                    _ => false,
                };
                if !local {
                    let name = if let Some((handle, prop)) = self.class_prop_receiver(base) {
                        format!("{handle}#{prop}")
                    } else if let ExprKind::Ident(hier) = &base.kind {
                        self.resolve_hier_name(hier).into_owned()
                    } else {
                        String::new()
                    };
                    if !name.is_empty() {
                        if depth == 2 && let Some((_, _, width)) = self.array_2d_opt(&name) {
                            return Some(width);
                        }
                        if let Some((dims, width)) = self.array_nd_opt(&name)
                            .or_else(|| self.extra_fixed_dims_for(&name))
                            && dims.len() == depth
                        {
                            return Some(width);
                        }
                    }
                    if let Some((class, prop, _, _)) = self.declared_prop_chain_type(base)
                        && let Some(decl) = self.module.classes.get(&class)
                    {
                        if let Some((dims, width)) = decl.static_nd_arrays.get(&prop)
                            && dims.len() == depth
                        {
                            return Some(*width);
                        }
                        if let Some((dims, width)) = decl.array_nd_properties.get(&prop)
                            && dims.len() == depth
                            && *width > 0
                        {
                            return Some(*width);
                        }
                        if let Some(tail) = decl.dynamic_tail_properties.get(&prop)
                            && 1 + tail.len() == depth
                            && let Some(&(width, _)) = decl.queue_properties.get(&prop)
                            && width > 0
                        {
                            return Some(width);
                        }
                    }
                }
            }
        }
        // (b) `base[i]` / `base[a:b]`: the element width of the collection
        //     that `base` names.
        let base = match &expr.kind {
            ExprKind::Index { expr: b, .. } => Some(b),
            ExprKind::RangeSelect(__z) => Some(&__z.expr),
            _ => None,
        };
        if let Some(base) = base {
            if let Some((cls, prop, _h, dt)) = self.declared_prop_chain_type(base) {
                if let Some(cd) = self.module.classes.get(&cls) {
                    let hit = cd
                        .array_properties
                        .get(&prop)
                        .map(|&(_, _, w)| w)
                        .or_else(|| cd.queue_properties.get(&prop).map(|(w, _)| *w))
                        .or_else(|| cd.assoc_index_props.get(&prop).map(|(w, _)| *w))
                        .or_else(|| {
                            cd.static_fixed_arrays
                                .iter()
                                .find(|(n, _, _, _)| *n == prop)
                                .map(|&(_, _, _, w)| w)
                        })
                        .or_else(|| {
                            cd.static_collections
                                .iter()
                                .find(|(n, _, _)| *n == prop)
                                .map(|&(_, _, w)| w)
                        });
                    if let Some(w) = hit.filter(|w| *w > 0) {
                        return Some(w);
                    }
                }
                // A declared packed type narrower than the whole property is
                // the ELEMENT type of an array-like property. A plain vector
                // select is answered by `select_width` before reaching here.
                let whole = self.class_prop_width_impl(&cls, None, &prop).unwrap_or(0);
                let ew = xezim_core::elaborate::resolve_type_width(
                    &dt,
                    Some(&self.module.parameters),
                    Some(&self.module.typedefs),
                );
                if ew > 0 && ew < whole {
                    return Some(ew);
                }
            }
        }
        // (c) Owner-qualified names: `pkg::pa`, `E::ta`, `ifc.q1`.
        let cands: Vec<String> = match self.declared_dotted_name(expr) {
            Some(d) => vec![d.clone(), format!("{}.{}", d, d)],
            None => Vec::new(),
        };
        for cand in &cands {
            let owner = cand.split('.').next().unwrap_or("");
            let prop = cand.rsplit('.').next().unwrap_or("");
            if owner.is_empty() || prop.is_empty() || owner == prop {
                continue;
            }
            if let Some(w) = self.class_prop_width_impl(owner, None, prop).filter(|w| *w > 0) {
                return Some(w);
            }
            if let Some(Some(h)) = self.this_stack.last().copied() {
                if let Some(w) = self.class_prop_width_impl(owner, Some(h), prop).filter(|w| *w > 0) {
                    return Some(w);
                }
            }
            if self.module.packages.contains(owner) {
                if let Some(w) = self.lookup_signal_width(prop).filter(|w| *w > 0) {
                    return Some(w);
                }
            }
            if let Some(w) = self.lookup_signal_width(cand).filter(|w| *w > 0) {
                return Some(w);
            }
        }
        // (d) Virtual-interface member: `vif.data` sizes from the interface
        //     instance the handle's `vif` property is bound to.
        if let ExprKind::MemberAccess(bx_member_access3) = &expr.kind {let (base, member) = (&bx_member_access3.expr, &bx_member_access3.member);
            // The receiver of a virtual-interface member is the property that
            // HOLDS the vif (`vif` in `vif.data`); it is declared in
            // `virtual_iface_properties`, not `property_types`, so the class is
            // taken from the live receiver (or the enclosing class) instead of
            // from a property table lookup.
            let live_cls = self
                .heap
                .get(self.this_stack.last().copied().flatten().unwrap_or(0))
                .and_then(|o| o.as_ref().map(|i| i.class_name.to_string()))
                .or_else(|| self.class_context_stack.last().and_then(|c| c.clone()));
            // The vif property is the RECEIVER (`vif` in `vif.data`), not the
            // member being read.
            let recv_prop = match &base.kind {
                ExprKind::Ident(h) => h.path.last().map(|s| s.name.name.clone()),
                ExprKind::MemberAccess(bx_member_access4) => { let member = &bx_member_access4.member; Some(member.name.clone()) },
                _ => None,
            };
            if let Some(recv_prop) = recv_prop {
            if let Some(cls) = self
                .declared_prop_chain_class(base)
                .or_else(|| live_cls)
            {
                if self.class_vif_decl(&cls, &recv_prop).is_some() {
                    if let Some(h) = self.this_stack.last().copied().flatten() {
                        if let Some((bound, _mp)) = self
                            .virtual_iface_bindings
                            .get(&(h, recv_prop.clone()))
                            .cloned()
                        {
                            let sig = format!("{}.{}", bound, member.name);
                            if let Some(w) = self.lookup_signal_width(&sig).filter(|w| *w > 0) {
                                return Some(w);
                            }
                        }
                    }
                }
            }
            if let Some(bound) = self.iface_alias_for(&recv_prop) {
                let sig = format!("{}.{}", bound, member.name);
                if let Some(w) = self.lookup_signal_width(&sig).filter(|w| *w > 0) {
                    return Some(w);
                }
            }
            }
        }
        None
    }

    /// The class that owns the property named at the end of a plain property
    /// chain (`c.st`, `st`, `this.st`), the property name, the receiver handle
    /// when one is known, and the property's declared `DataType`.
    fn declared_prop_chain_type(
        &mut self,
        expr: &Expression,
    ) -> Option<(String, String, Option<usize>, crate::ast::types::DataType)> {
        use crate::ast::expr::ExprKind;
        let (base, prop) = match &expr.kind {
            ExprKind::MemberAccess(bx_member_access5) => { let (expr, member) = (&bx_member_access5.expr, &bx_member_access5.member); (Some(&**expr), member.name.as_str()) },
            ExprKind::Ident(name) => (None, name.path.last()?.name.name.as_str()),
            _ => return None,
        };
        fn this_cls(sim: &mut Simulator) -> Option<(usize, String)> {
            let h = sim.this_stack.last().copied().flatten()?;
            let cls = sim.heap.get(h)?.as_ref()?.class_name.to_string();
            Some((h, cls))
        }
        let (handle, cls) = match base {
            None => {
                let (h, cls) = this_cls(self)?;
                (Some(h), cls)
            }
            Some(b) => match &b.kind {
                ExprKind::This => {
                    let (h, cls) = this_cls(self)?;
                    (Some(h), cls)
                }
                ExprKind::Ident(name) => {
                    let n = name.path.last()?.name.name.as_str();
                    if n == "this" {
                        let (h, cls) = this_cls(self)?;
                        (Some(h), cls)
                    } else {
                        let v = if let Some(locals) = self.local_stack.last() {
                            locals.get(n).cloned()
                        } else {
                            None
                        }
                        .or_else(|| self.get_signal_value_by_name(n))?;
                        let h = v.to_u64()? as usize;
                        if h == 0 {
                            return None;
                        }
                        (Some(h), self.heap.get(h)?.as_ref()?.class_name.to_string())
                    }
                }
                _ => return None,
            },
        };
        let owners = self.prop_owners(&cls);
        let (ocn, cd) = owners.get(prop)?;
        let dt = cd.property_types.get(prop)?.clone();
        Some((ocn.clone(), prop.to_string(), handle, dt))
    }

    /// Just the owning class of [`Self::declared_prop_chain_type`], for the
    /// shapes that only need the class (virtual-interface declarations).
    fn declared_prop_chain_class(&mut self, expr: &Expression) -> Option<String> {
        use crate::ast::expr::ExprKind;
        let inner = match &expr.kind {
            ExprKind::MemberAccess(bx_member_access6) => {let base = &bx_member_access6.expr;
                base.clone()
             },
            ExprKind::Index { expr: base, .. } => {
                base.clone()
             }
            ExprKind::Ident(_) => Box::new(expr.clone()),
            _ => return None,
        };
        self.declared_prop_chain_type(&inner).map(|(c, _, _, _)| c)
    }

    /// Dotted name of a plain member-access chain (`c.st.sa` -> `"c.st.sa"`,
    /// `"e.st.sa"`, `arr` -> `"arr"`), built from the AST alone. None for any
    /// shape that is not a pure chain of bare identifiers — a select, a call,
    /// a scoped `::` name — so callers never mistake those for a struct field.
    fn declared_dotted_name(&self, expr: &Expression) -> Option<String> {
        match &expr.kind {
            ExprKind::Ident(h) => {
                if h.root.is_some()
                    || h.path.is_empty()
                    || h.path.iter().any(|s| !s.selects.is_empty())
                {
                    return None;
                }
                Some(
                    h.path
                        .iter()
                        .map(|s| s.name.name.as_str())
                        .collect::<Vec<_>>()
                        .join("."),
                )
            }
            ExprKind::MemberAccess(bx_member_access7) => {let (expr, member) = (&bx_member_access7.expr, &bx_member_access7.member);
                let base = self.declared_dotted_name(expr)?;
                Some(format!("{base}.{}", member.name))
            }
            _ => None,
        }
    }

    /// The width of a select of a signal or a one-dimensional array, from the
    /// declaration alone: a bit of a vector, an element of an array, `|l - r|
    /// + 1` bits for a part-select `[l:r]` and `w` for `[i +: w]`. None for
    /// any other base (a packed array of vectors, a local variable) and for
    /// bounds that are not unsized decimal literals. A select of a vector is
    /// as wide as its value always is, so the answer is kept on the node, as
    /// `infer_width` keeps its own.
    pub(super) fn select_width(&mut self, expr: &Expression) -> Option<u32> {
        if let Some(w) = expr.cached_width.get() {
            return Some(w);
        }
        // An unsized decimal literal is its digits. A sized one can be
        // truncated (`3'd15` is 7), so it is left to the caller.
        let lit = |e: &Expression| match &e.kind {
            ExprKind::Number(bx_number1) if matches!(
                &**bx_number1,
                NumberLiteral::Integer {
                    size: None,
                    base: NumberBase::Decimal,
                    ..
                }
            ) => { let NumberLiteral::Integer {
                size: None,
                base: NumberBase::Decimal,
                value,
                ..
             } = &**bx_number1 else { unreachable!() }; value.replace('_', "").parse::<i64>().ok() },
            _ => None,
        };
        let (base, bits) = match &expr.kind {
            ExprKind::Index { expr: base, .. } => (base, None),
            ExprKind::RangeSelect(bx_range_select1) => {let (base, kind, left, right) = (&bx_range_select1.expr, &bx_range_select1.kind, &bx_range_select1.left, &bx_range_select1.right);
                let w = match kind {
                    RangeKind::Constant => lit(left)?.abs_diff(lit(right)?) + 1,
                    RangeKind::IndexedUp | RangeKind::IndexedDown => lit(right)?.unsigned_abs(),
                };
                (base, Some(u32::try_from(w).ok()?))
            }
            _ => return None,
        };
        let ExprKind::Ident(h) = &base.kind else {
            return None;
        };
        if h.root.is_some() || h.path.iter().any(|s| !s.selects.is_empty()) {
            return None;
        }
        if let [seg] = h.path.as_slice()
            && self
                .local_stack
                .last()
                .is_some_and(|m| m.contains_key(&seg.name.name))
        {
            return None;
        }
        let n = self.resolve_hier_name(h);
        let n = n.as_ref();
        if let Some(t) = self.array_bounds_opt(n) {
            return bits.is_none().then_some(t.2);
        }
        let id = *self.signal_name_to_id.get(n)?;
        let vector = !self.signal_real[id]
            && !self.module.packed_signal_elem_widths.contains_key(n)
            && !self.module.packed_full_dims.contains_key(n)
            && !self.module.arrays_2d.contains_key(n)
            && !self.module.arrays_nd.contains_key(n)
            && !self.has_dynamic_array(n)
            && !self.has_assoc_entry(n)
            && !self.string_signals.contains(n);
        if !vector {
            return None;
        }
        let w = bits.unwrap_or(1);
        expr.cached_width.set(Some(w));
        Some(w)
    }

    /// §11.5.1: the width of a select of a vector the call frame holds
    /// (`frame_vector_range`), from the select alone: one bit for `d[i]`,
    /// `|l - r| + 1` for `d[l:r]` and `w` for `d[i +: w]`, with bounds that
    /// are unsized decimal literals. The flag says whether the answer may be
    /// kept on the node (`frame_var_width_static`).
    pub(super) fn frame_select_width(&self, expr: &Expression) -> Option<(u32, bool)> {
        // §5.7.1: an integer bound may be sized (`3'd15`) or unsized (`15`);
        // a sized bound is truncated to its width before indexing (§6.24.1,
        // `sized_bound`), and any other literal form falls back to dynamic
        // sizing rather than panicking.
        let lit = |e: &Expression| match &e.kind {
            ExprKind::Number(bx_number2) => {
                let NumberLiteral::Integer {
                    size,
                    base: NumberBase::Decimal,
                    value,
                    ..
                } = &**bx_number2
                else {
                    return None;
                };
                let parsed = value.replace('_', "").parse::<i128>().ok()?;
                match size {
                    Some(bits) if *bits < 128 => Some((parsed & ((1i128 << bits) - 1)) as i64),
                    _ => i64::try_from(parsed).ok(),
                }
            }
            _ => None,
        };
        let (base, w) = match &expr.kind {
            ExprKind::Index { expr: base, .. } => (base, 1),
            ExprKind::RangeSelect(bx_range_select2) => {let (base, kind, left, right) = (&bx_range_select2.expr, &bx_range_select2.kind, &bx_range_select2.left, &bx_range_select2.right);
                let w = match kind {
                    RangeKind::Constant => lit(left)?.abs_diff(lit(right)?) + 1,
                    RangeKind::IndexedUp | RangeKind::IndexedDown => {
                        u64::try_from(lit(right)?).ok().filter(|&w| w > 0)?
                    }
                };
                (base, u32::try_from(w).ok()?)
            }
            _ => return None,
        };
        let ExprKind::Ident(h) = &base.kind else {
            return None;
        };
        let name = self.frame_bound_bare_name(h)?;
        self.frame_vector_range(name)?;
        Some((w, self.frame_var_width_static(name)))
    }

    /// Whether the shape of frame variable `name`, a plain vector, is the
    /// same at every execution of the code that names it, so a width
    /// derived from it may be kept on the node: declared as a vector or an
    /// integer atom outright, not through a typedef, outside a class method
    /// (whose specializations share their code and bind its type
    /// parameters, §8.25).
    pub(super) fn frame_var_width_static(&self, name: &str) -> bool {
        self.frame_decl_is_plain(name)
            && !matches!(self.class_context_stack.last(), Some(Some(_)))
            && self.local_typedef_type_of(name).is_none()
    }

    /// Whether frame variable `name` is declared a vector with at most one
    /// packed dimension or an integer atom.
    fn frame_decl_is_plain(&self, name: &str) -> bool {
        use crate::ast::types::DataType;
        self.module
            .var_decl_types
            .get(name)
            .is_some_and(|dt| match dt {
                DataType::IntegerVector { dimensions, .. }
                | DataType::Implicit { dimensions, .. } => dimensions.len() <= 1,
                DataType::IntegerAtom { .. } => true,
                _ => false,
            })
    }

    /// The width of a size cast `N'(x)` (§6.24.1): N, a literal or a name
    /// that is a constant (a parameter), as the cast's evaluation reads it.
    /// None for a cast to a type.
    pub(super) fn size_cast_width(&mut self, name: &str, args: &[Expression]) -> Option<u32> {
        let n = args.first()?;
        if name == "$__xz_named_cast" {
            let key = self.named_cast_key(n)?;
            let constant = !self.module.typedef_types.contains_key(&key)
                && !self.module.typedefs.contains_key(&key)
                && (self.module.parameters.contains_key(&key)
                    || self.get_signal_value_by_name(&key).is_some()
                    || self.class_value_param_in_scope(&key));
            if !constant {
                return None;
            }
        }
        let v = self.eval_expr(n);
        if v.has_xz() {
            return None;
        }
        u32::try_from(v.to_u64()?).ok().filter(|&w| w > 0)
    }

    /// The width of a cast to the integral type `target` (§6.24.1), as the
    /// cast's evaluation sizes it. None for any other type, or no type.
    fn type_cast_width(&mut self, target: &Expression) -> Option<u32> {
        let named;
        let dt = if let ExprKind::TypeLiteral(dt) = &target.kind {
            &**dt
        } else if let Some(dt) = self
            .class_typedef_cast_type(target)
            .or_else(|| self.resolve_specialized_class_typedef_expr(target))
        {
            named = dt;
            &named
        } else {
            let key = self.named_cast_key(target)?;
            if let Some(w) = self.scoped_typedef_width(&key) {
                return Some(w);
            }
            if self.type_is_unpacked_collection_name(&key) {
                return None;
            }
            let Some(dt) = self.module.typedef_types.get(&key) else {
                // A typedef known by its width alone, or a type parameter.
                let known = self.module.typedefs.get(&key).map(|&w| w.max(1));
                return known.or_else(|| self.bound_type_name_width(&key));
            };
            named = dt.clone();
            &named
        };
        if self.type_is_unpacked_collection(dt) {
            return None;
        }
        self.bound_type_param_width(dt)
            .or_else(|| Some(self.cast_context_width(dt)).filter(|&w| w > 0))
    }

    /// The width of a packed struct or union member (`s.f`), which has no
    /// signal of its own: from its parent's field layout.
    pub(super) fn packed_field_width(&self, name: &str) -> Option<u32> {
        let (parent, field) = name.rsplit_once('.')?;
        let fields = self.module.packed_struct_fields.get(parent)?;
        fields.iter().find(|(m, _, _)| m == field).map(|f| f.2)
    }

    /// §11.4.13: `expr inside {items}` compares like `==`, so every operand
    /// is sized to the widest of them all. Returns that width when it exceeds
    /// the tested expression's own (None: evaluate as before — a string or
    /// real operand, an operand the LRM width rules cannot size without
    /// evaluating it, or nothing wider). An unpacked-array item contributes
    /// its element width; a `$` bound contributes nothing.
    pub(super) fn inside_joint_width(
        &mut self,
        expr: &Expression,
        items: &[Expression],
    ) -> Option<u32> {
        let mut bounds: Vec<(&Expression, bool)> = Vec::with_capacity(items.len());
        for it in items {
            match &it.kind {
                ExprKind::Range(lo, hi) => {
                    bounds.push((lo, false));
                    bounds.push((hi, false));
                }
                _ => bounds.push((it, true)),
            }
        }
        self.inside_joint_width_of(expr, &bounds)
    }

    /// `inside_joint_width` for a constraint's range list.
    pub(super) fn inside_joint_width_cr(
        &mut self,
        expr: &Expression,
        ranges: &[ConstraintRange],
    ) -> Option<u32> {
        if !matches!(
            Self::unparen(expr).kind,
            ExprKind::Binary { .. } | ExprKind::Unary { .. } | ExprKind::Conditional { .. }
        ) {
            return None;
        }
        let mut bounds: Vec<(&Expression, bool)> = Vec::with_capacity(ranges.len());
        for r in ranges {
            match r {
                ConstraintRange::Range { lo, hi } => {
                    bounds.push((lo, false));
                    bounds.push((hi, false));
                }
                ConstraintRange::Value(e) => bounds.push((e, true)),
            }
        }
        self.inside_joint_width_of(expr, &bounds)
    }

    /// The joint width of `expr` and `bounds` (each flagged when it is a
    /// whole set item, which may name an unpacked array).
    pub(super) fn inside_joint_width_of(
        &mut self,
        expr: &Expression,
        bounds: &[(&Expression, bool)],
    ) -> Option<u32> {
        // §11.4.13: EVERY operand is sized to the widest of them all, and the
        // widening matters for any operand whose RESULT depends on the width
        // it is computed at — an arithmetic/relational/conditional operation.
        // Either side can be that operation: `x inside {a+b}` and
        // `a+b inside {x}` both have to size `a+b` at the joint width, so the
        // tested expression being a plain variable is no reason to bail.
        let op_shaped = |e: &Expression| {
            matches!(
                Self::unparen(e).kind,
                ExprKind::Binary { .. } | ExprKind::Unary { .. } | ExprKind::Conditional { .. }
            )
        };
        if self.operand_is_string(expr) {
            return None;
        }
        let own = self.lrm_self_width(expr)?;
        // §11.4.13: 64-bit integers still supply context to narrower
        // range expressions. Width alone does not make an operand real.
        if self.expr_is_real_static(expr) || self.call_returns_real(expr) {
            return None;
        }
        let mut w = own;
        // The narrowest operand that would change value if computed at `w`.
        let mut narrowest = op_shaped(expr).then_some(own);
        for &(b, item) in bounds {
            if matches!(b.kind, ExprKind::Dollar) {
                continue;
            }
            if item && let Some(nm) = self.array_operand_name(b) {
                if self.get_queue_size(&nm) > 0 {
                    let ev = self.get_signal_value_by_name(&format!("{}[0]", nm))?;
                    if ev.is_real {
                        return None;
                    }
                    w = w.max(ev.width);
                }
                continue;
            }
            if self.operand_is_string(b)
                || self.expr_is_real_static(b)
                || self.call_returns_real(b)
            {
                return None;
            }
            let bw = self.lrm_self_width(b)?;
            w = w.max(bw);
            if op_shaped(b) {
                narrowest = Some(narrowest.map_or(bw, |n| n.min(bw)));
            }
        }
        (w > own || narrowest.is_some_and(|n| w > n)).then_some(w)
    }

    /// §12.5: a case expression and its item expressions are sized to the
    /// widest of them, so the selector is evaluated at that width: `case
    /// (a8 + 8'd1) 256: ...` adds at 32 bits. A `case inside` selector is
    /// sized by its value items only — the reference simulator does not
    /// widen it for a range item.
    pub(super) fn case_comparison(
        &mut self,
        kind: &CaseKind,
        expr: &Expression,
        items: &[crate::ast::stmt::CaseItem],
    ) -> CaseComparison {
        let inside = matches!(kind, CaseKind::CaseInside);
        let patterns = items.iter().flat_map(|item| &item.patterns);
        // §12.5: even an item after the first match sets the comparison
        // type. Inspect its type without evaluating the item.
        let unsigned = !inside
            && (self.expression_signed_hint(expr) == Some(false)
                || patterns
                    .clone()
                    .any(|p| self.expression_signed_hint(p) == Some(false)));
        // A fill has the width of the comparison too (§5.7.1); `'0` is the same
        // at every width.
        let op = |e: &Expression| match &Self::unparen(e).kind {
            ExprKind::Number(n) => {
                matches!(&**n, crate::ast::expr::NumberLiteral::UnbasedUnsized(c) if *c != '0')
            }
            ExprKind::Binary { .. } | ExprKind::Unary { .. } | ExprKind::Conditional { .. } => true,
            _ => false,
        };
        let fill_item = inside && patterns.clone().any(|p| {
            matches!(
                Self::unparen(p).kind,
                ExprKind::Number(ref __n) if matches!(&**__n, crate::ast::expr::NumberLiteral::UnbasedUnsized(_))
            )
        });
        let width = if fill_item || op(expr) || (!inside && patterns.clone().any(op)) {
            let bounds: Vec<_> = patterns
                .filter(|p| !matches!(p.kind, ExprKind::Range(..)))
                .map(|p| (p, inside))
                .collect();
            self.inside_joint_width_of(expr, &bounds).unwrap_or(0)
        } else {
            0
        };
        let mut selector = self.eval_expr_typed(expr, width, unsigned);
        if (fill_item || selector.is_fill) && width > 0 {
            selector = selector.resize_for_assign(width);
        }
        CaseComparison {
            selector,
            width,
            unsigned,
        }
    }

    pub(super) fn case_item_matches(
        &mut self,
        kind: &CaseKind,
        comparison: &CaseComparison,
        pat: &Expression,
    ) -> bool {
        let selector = &comparison.selector;
        if matches!(kind, CaseKind::CaseInside) {
            return self.case_inside_match(selector, pat);
        }
        let mut item = self.eval_expr_typed(pat, comparison.width, comparison.unsigned);
        // A comparison fits a fill to its other operand, not to the widest item.
        if item.is_fill && comparison.width > 0 {
            item = item.resize(comparison.width);
        }
        match kind {
            CaseKind::Casez => selector.casez_eq(&item).is_true(),
            CaseKind::Casex => selector.casex_eq(&item).is_true(),
            _ => Self::case_values_match(selector, &item),
        }
    }

    /// Self-determined width of `expr`. Cached on the node when the answer
    /// is a static property of it (signal and packed-layout widths, literals,
    /// declared system-function results, and compositions of those); a width
    /// that depends on runtime state — a local's current value, a user
    /// function's return type, or the evaluate-and-measure fallback — is
    /// recomputed every time. The binary arm of the evaluator asks for both
    /// operand widths on every arithmetic evaluation, each a full tree walk
    /// (7 % of an axi4 run before the cache).
    pub(super) fn infer_width(&mut self, expr: &Expression) -> u32 {
        if let Some(w) = expr.cached_width.get() {
            return w;
        }
        let (w, is_static) = self.infer_width_walk(expr);
        if is_static {
            expr.cached_width.set(Some(w));
        }
        w
    }

    /// `infer_width` for an operand that is about to be EVALUATED anyway.
    /// Shapes the walk can only size by evaluating (a property read, an
    /// element select, a method whose return type it cannot resolve) are
    /// evaluated here ONCE and the value handed back, so the caller does not
    /// evaluate them a second time. The binary arm probed both operands of
    /// every `+`/`&`/... and then evaluated them again: every `obj.prop + 1`
    /// read the property twice, and a method in an arithmetic expression ran
    /// twice (6 % of an axi4 run). Static shapes go through the cached walk
    /// and return no value.
    pub(super) fn width_probe(&mut self, expr: &Expression) -> (u32, Option<Value>) {
        if let Some(w) = expr.cached_width.get() {
            return (w, None);
        }
        let evaluates = match &expr.kind {
            // §23.6: a `$root` name that reads as a select chain is sized by
            // reading it, once, as the chain's member read is.
            ExprKind::Ident(h) if h.path.len() >= 3 && h.path[0].name.name == "$root" => {
                self.root_member_select_shape(h)
            }
            ExprKind::Number(__n) if matches!(&**__n, NumberLiteral::Integer { .. }) => false,
            ExprKind::Ident(_)
            | ExprKind::Concatenation(_)
            | ExprKind::Paren(_)
            | ExprKind::AssignExpr { .. }
            | ExprKind::Binary { .. }
            | ExprKind::Unary { .. }
            | ExprKind::Conditional { .. } => false,
            ExprKind::SystemCall(bx_system_call4) => {let (name, args) = (&bx_system_call4.name, &bx_system_call4.args);
                !(self.vpi_systf_is_func(name)
                    || (super::bytecode::system_function_carries_arg(name) && !args.is_empty())
                    || super::bytecode::system_function_result(name).is_some())
            }
            ExprKind::Call(bx_call1) => {let func = &bx_call1.func;
                if let Some(w) = self.call_return_width(func) {
                    return (w, None);
                }
                true
            }
            // A streaming concatenation pads to the CONTEXT width on the
            // right; a value taken here would be extended on the left.
            ExprKind::StreamOp(_bx_stream_op) => { false },
            // §11.4.2: a read through a side-effect select (`a[k++]`,
            // `objs[i++].v`) is sized without evaluating it, and then
            // evaluated in its operand order: taken here, `objs[i++].v * 10 +
            // objs[i++].v` read its right operand first.
            ExprKind::Index { .. } => !Self::is_effect_select_read(expr),
            ExprKind::RangeSelect(_bx_range_select3) => !Self::is_effect_select_read(expr),
            ExprKind::MemberAccess(_bx_member_access8) => !Self::is_effect_select_read(expr),
            _ => true,
        };
        if evaluates {
            let v = self.eval_expr(expr);
            return (v.width, Some(v));
        }
        (self.infer_width(expr), None)
    }

    /// §11.6.1 Table 11-21: the binary operators whose result is one bit.
    /// Delegates to the canonical predicate in the shared width oracle so this
    /// table lives in exactly one place.
    pub(super) fn binary_yields_one_bit(op: BinaryOp) -> bool {
        super::elaborate::binary_yields_one_bit(op)
    }

    /// §11.6.1 Table 11-21: the unary operators whose result is one bit
    /// (logical negation and the reductions). Delegates to the canonical
    /// predicate in the shared width oracle.
    pub(super) fn unary_yields_one_bit(op: UnaryOp) -> bool {
        super::elaborate::unary_yields_one_bit(op)
    }

    /// `infer_width` body; the flag says whether every branch taken was
    /// static, i.e. safe to pin on the node.
    pub(super) fn infer_width_walk(&mut self, expr: &Expression) -> (u32, bool) {
        match &expr.kind {
            ExprKind::Ident(h) => {
                // A variable the call frame holds hides a design signal of
                // its name; a plain vector's width is kept on the node.
                if !self.local_stack.is_empty()
                    && let Some(name) = self.frame_bound_bare_name(h)
                    && let Some(w) =
                        self.local_stack
                            .last()
                            .and_then(|f| f.get(name))
                            .and_then(|v| {
                                (v.width > 1 || (v.width == 1 && self.frame_decl_is_plain(name)))
                                    .then_some(v.width)
                            })
                {
                    let keep = self.frame_var_width_static(name)
                        && self.frame_vector_range(name).is_some();
                    return (w, keep);
                }
                // §23.6: sized as the select chain it reads as.
                if h.path.len() >= 3
                    && h.path[0].name.name == "$root"
                    && let Some((by, holds)) = self.root_member_size(h, expr.span)
                {
                    return (self.infer_width_walk(&by).0, holds);
                }
                if let Some(v) = self.package_constant_value(h) {
                    return (v.width, true);
                }
                let n = self.resolve_hier_name(h);
                // The resolution is node-stable only once the resolver has
                // pinned the name on the node.
                let stable = h.cached_resolved_name.get().is_some();
                if let Some(w) = self.lookup_signal_width(&n) {
                    return (w, stable);
                }
                // A method formal or local variable has no signal entry —
                // infer from the local's current Value width. Without this,
                // `infer_width` fell back to 1 for ref parameters of
                // class-handle type, truncating assoc-array `first(ref k)` /
                // `next(ref k)` key writeback to a single bit (handle 2 → 0).
                if h.path.len() == 1 {
                    let name = &h.path[0].name.name;
                    if let Some(w) = self
                        .local_stack
                        .last()
                        .and_then(|m| m.get(name))
                        .map(|v| v.width)
                        .filter(|w| *w > 1)
                    {
                        return (w, false);
                    }
                }
                // A packed struct/union member (`word3.high`) has no leaf
                // signal; its width comes from the parent's field layout. Needed
                // so a concatenation LHS (`{word3.high, word3.low} = ...`) splits
                // the rvalue at the right bit boundaries.
                if let Some(w) = self.packed_field_width(&n) {
                    return (w, stable);
                }
                // Class properties have no signal entry. In particular a
                // concatenation lvalue must split its RHS using each declared
                // property width, not the one-bit unknown-name fallback.
                // Receiver/parameter-dependent widths cannot be node-cached.
                if let Some(w) = self.lrm_self_width(expr) {
                    return (w, false);
                }
                (1, false)
            }
            ExprKind::Number(n) if matches!(&**n, NumberLiteral::Integer { .. }) => {
                (super::elaborate::number_literal_width(n), true)
            }
            ExprKind::Concatenation(p) => {
                let mut total = 0;
                let mut st = true;
                for x in p {
                    total += self.infer_width(x);
                    st &= x.cached_width.get().is_some();
                }
                (total, st)
            }
            ExprKind::Paren(inner) => (self.infer_width(inner), inner.cached_width.get().is_some()),
            ExprKind::AssignExpr { lvalue, .. } => (
                self.infer_width(lvalue),
                lvalue.cached_width.get().is_some(),
            ),
            // §11.6.1 Table 11-21: an equality, relational, logical,
            // reduction or `inside` operator yields one bit, whatever its
            // operands' widths, which are sized among themselves. Reporting
            // the operands' width sized the sibling of `|` in a
            // self-determined `if` condition at it: in
            // `(~a) | (m == 5'd12)` over a 1-bit `a` and a 5-bit `m`, `~a`
            // read 5'b11110 and the branch was taken.
            ExprKind::Binary { op, .. } if Self::binary_yields_one_bit(*op) => (1, true),
            ExprKind::Unary { op, .. } if Self::unary_yields_one_bit(*op) => (1, true),
            ExprKind::Inside(_bx_inside1) => { (1, true) },
            ExprKind::Binary { op, left, right, .. } => {
                // §11.6.1: the `**` result and a shift result are sized from
                // the LEFT operand only (the exponent / shift amount is
                // self-determined and does not widen the result). Without
                // this `**` sized `max(left, right)`, so `a ** e` with a 4-bit
                // base and 16-bit exponent probed 16 bits, widened the
                // computed power and leaked the exponent width into the
                // operation — issue #2028 #7.
                if matches!(
                    op,
                    BinaryOp::ShiftLeft
                        | BinaryOp::ShiftRight
                        | BinaryOp::ArithShiftLeft
                        | BinaryOp::ArithShiftRight
                        | BinaryOp::Power
                ) {
                    let w = self.infer_width(left);
                    (w, left.cached_width.get().is_some())
                } else {
                    let w = self.infer_width(left).max(self.infer_width(right));
                    (
                        w,
                        left.cached_width.get().is_some()
                            && right.cached_width.get().is_some(),
                    )
                }
            }
            ExprKind::Unary { operand, .. } => (
                self.infer_width(operand),
                operand.cached_width.get().is_some(),
            ),
            ExprKind::Conditional {
                then_expr,
                else_expr,
                ..
            } => {
                let w = self.infer_width(then_expr).max(self.infer_width(else_expr));
                (
                    w,
                    then_expr.cached_width.get().is_some()
                        && else_expr.cached_width.get().is_some(),
                )
            }
            // A VPI system function has a declared return width. The fallback
            // below infers a width by EVALUATING, which for a `$systf` means
            // running its calltf — twice, once here and once for the value.
            ExprKind::SystemCall(bx_system_call5) if self.vpi_systf_is_func(&bx_system_call5.name) => {let name = &bx_system_call5.name;
                (self.vpi_sysfunc_ret_width(name), true)
            }
            // A built-in system function's width comes from its LRM result
            // type. Sizing it by EVALUATING (the fallback below) ran the
            // call twice — `$urandom % n` advanced the generator twice and
            // `$fgetc(fd) & mask` consumed two bytes.
            ExprKind::SystemCall(bx_system_call6)
                if super::bytecode::system_function_carries_arg(&bx_system_call6.name) && !bx_system_call6.args.is_empty() =>
            {let (_name, args) = (&bx_system_call6.name, &bx_system_call6.args);
                (
                    self.infer_width(&args[0]),
                    args[0].cached_width.get().is_some(),
                )
            }
            ExprKind::SystemCall(bx_system_call7)
                if super::bytecode::system_function_result(&bx_system_call7.name).is_some() =>
            {let name = &bx_system_call7.name;
                (
                    super::bytecode::system_function_result(name)
                        .map(|(w, _)| w)
                        .unwrap_or(32),
                    true,
                )
            }
            // Same for a user function: its width comes from its declared
            // return type, never from calling it. `f() + 1` used to call `f`
            // once for the width and once for the value, so any function with
            // a side effect ran twice.
            ExprKind::Call(bx_call2) => {let func = &bx_call2.func;
                if let Some(w) = self.call_return_width(func) {
                    (w, false)
                } else {
                    (self.eval_expr(expr).width, false)
                }
            }
            // §11.4.2: a read through a side-effect select is sized by a copy
            // that runs none (`member_read_width_probe`): sized by evaluating
            // it, `-a[k++] + a[1]` and `(a[k++] + 1) * a[1]` ran `k++` twice.
            ExprKind::Index { .. }
            | ExprKind::RangeSelect(_)
            | ExprKind::MemberAccess(_)
                if Self::is_effect_select_read(expr) =>
            {
                let probe = self.member_read_width_probe(expr);
                (self.infer_width_walk(&probe).0, false)
            }
            // §11.5.1, §11.6.1: a select of a vector is as wide as the select
            // says, never as its value. Sized by evaluating it, a select kept
            // nothing on the node, nor did any operator above it, so every
            // level of a chain `d[3] ^ d[9] ^ ...` evaluated every select
            // under it again: n(n+1)/2 evaluations for n selects.
            ExprKind::Index { .. } => {
                if !self.local_stack.is_empty()
                    && let Some(sized) = self.frame_select_width(expr)
                {
                    return sized;
                }
                // A design signal's select keeps its width on the node.
                if self.select_width(expr).is_some()
                    && let Some(w) = expr.cached_width.get()
                {
                    return (w, true);
                }
                (self.eval_expr(expr).width, false)
             },
            ExprKind::RangeSelect(_bx_range_select4) => {
                if !self.local_stack.is_empty()
                    && let Some(sized) = self.frame_select_width(expr)
                {
                    return sized;
                }
                // A design signal's select keeps its width on the node.
                if self.select_width(expr).is_some()
                    && let Some(w) = expr.cached_width.get()
                {
                    return (w, true);
                }
                (self.eval_expr(expr).width, false)
             }
            _ => (self.eval_expr(expr).width, false),
        }
    }
    /// Cheaply test whether the method name of a call callee (`recv.m(...)`
    /// as `MemberAccess`, or a 2+-segment `Ident`) satisfies `pred`, WITHOUT
    /// running `flat_member_name` over the receiver. Used to gate the
    /// expensive `collection_method_of` so it only runs for names it could
    /// possibly answer (size/num/len/pop_*). See `call_return_width`.
    pub(super) fn callee_method_name_is<F: Fn(&str) -> bool>(
        &self,
        func: &Expression,
        pred: F,
    ) -> bool {
        match &func.kind {
            ExprKind::MemberAccess(bx_member_access9) => { let member = &bx_member_access9.member; pred(&member.name) },
            ExprKind::Ident(h) if h.path.len() >= 2 => {
                pred(&h.path.last().expect("len>=2").name.name)
            }
            _ => false,
        }
    }
}

impl Simulator {
    /// JIT bridge (`xezim_jit_store_real`): a blocking write of a real
    /// source, exactly the VM `BlockingAssign` arm's general path, which is
    /// the one it takes for a real source or a real target: a forced target
    /// keeps its value (§10.6.2), the source converts to the target's type
    /// (`fit_value_to_signal`, §6.12, §10.7), and only a changed value marks
    /// the signal dirty.
    pub(crate) fn jit_store_real(&mut self, id: usize, bits: u64) {
        if id >= self.signal_table.len() {
            return;
        }
        if !self.forced_signals.is_empty() && self.forced_signals.contains_key(&id) {
            return;
        }
        let val = self.fit_value_to_signal(id, &Value::from_f64(f64::from_bits(bits)));
        if self.signal_table[id] != val {
            if !self.dirty_signals[id] {
                self.dirty_signals[id] = true;
                self.dirty_list.push(id);
            }
            self.dirty_any = true;
            write_sig!(self, id, val);
            self.table_modified = true;
        }
    }

    /// JIT bridge (`xezim_jit_store_real_plain`): `jit_store_real` for a
    /// target the JIT knows at compile time is a `real` (binary64, not
    /// `shortreal`), specialized to the common case.
    ///
    /// For such a target `fit_value_to_signal` yields `Value::from_f64(bits)`
    /// with the declared signedness, so when the stored value already has
    /// that header (inline, real, 64 bits, no fill, the same signedness),
    /// the general path's `!=` reduces to a compare of the two planes:
    /// bit-exact, so `-0.0` differs from `0.0` and a NaN equals only the same
    /// payload. A changed value is then stored with exactly the bookkeeping
    /// `write_sig!` does for a real with no x/z bits (`--warn-x` cannot fire
    /// and `edge_input_delta` is all-ones). A forced target, an active value
    /// trace, or a stored value with any other header take the general path.
    pub(crate) fn jit_store_real_plain(&mut self, id: usize, bits: u64) {
        if id >= self.signal_table.len()
            || !self.forced_signals.is_empty()
            || self.value_trace_ids.is_some()
        {
            return self.jit_store_real(id, bits);
        }
        let signed = self.signal_signed[id];
        let cur = &self.signal_table[id];
        let planes = if cur.is_real && cur.width == 64 && !cur.is_fill && cur.is_signed == signed {
            cur.inline_planes()
        } else {
            None
        };
        match planes {
            Some((v, x)) if v == bits && x == 0 => return,
            Some(_) => {}
            None => return self.jit_store_real(id, bits),
        }
        if id < self.signal_inline_bits.len() {
            self.signal_inline_bits[id] = [bits, 0];
        }
        self.signal_table[id].set_inline_planes(bits, 0);
        self.note_plain_real_change(id);
    }

    /// The bookkeeping `write_sig!` does after a changed store of a real
    /// with no x/z bits to `signal_table[id]`, the value (and its mirror)
    /// already written: the dirty list, edge readers (`edge_input_delta`
    /// is all-ones, and `--warn-x` cannot fire), then `write_sig_done!`.
    /// None of it reads the stored value.
    #[inline]
    fn note_plain_real_change(&mut self, id: usize) {
        if !self.dirty_signals[id] {
            self.dirty_signals[id] = true;
            self.dirty_list.push(id);
        }
        self.dirty_any = true;
        if id < self.signal_has_xz.len() {
            self.signal_has_xz[id] = 0;
        }
        arm_edge_readers!(self, id, u64::MAX);
        write_sig_done!(self, id, true);
        self.table_modified = true;
    }

    /// JIT bridge (`xezim_jit_flush_plain_real`): the deferred bookkeeping
    /// of native plain-real stores that changed `ids`, in the order each
    /// first changed. Native code wrote the value and the mirror; within
    /// one native call the bookkeeping is idempotent per signal while
    /// `jit_plain_gate` holds, so one pass per changed signal leaves the
    /// state the per-store bridge leaves.
    pub(crate) fn jit_flush_plain_real(&mut self, ids: &[u32]) {
        for &id in ids {
            self.note_plain_real_change(id as usize);
        }
    }

    /// Whether native code may store a plain real without the general
    /// path and defer the bookkeeping (`jit::JitPlainCtx::gate`). Closed by
    /// what `jit_store_real_plain` sends to the general path (a force, a
    /// value trace) and by bookkeeping that reports or counts each change
    /// as it happens: value-change callbacks and the generations of
    /// expression-backed procedural assignments. The rest is sets or a
    /// stamp of a phase that cannot advance within the call (the VCD mark,
    /// the dirty-edge record, the event-measure stamp, edge readers and
    /// writers, waiters, the §9.2 re-scan record), so deferring it within
    /// the call changes nothing. Constant within a native call: the
    /// blocks that read it have no fallback statements.
    #[cfg(feature = "jit")]
    #[inline]
    fn jit_plain_gate(&self) -> u64 {
        (self.forced_signals.is_empty()
            && self.value_trace_ids.is_none()
            && self.dpi_value_change_cbs.is_empty()
            && self.active_force_exprs.is_empty()
            && self.proc_assign_exprs.is_empty()) as u64
    }

    /// Fill the `JitPlainCtx` before a native call, if any block reads it.
    #[cfg(feature = "jit")]
    #[inline]
    pub(super) fn jit_plain_refresh(&mut self) {
        if self.jit_plain_used {
            self.jit_plain_ctx.table = self.signal_table.as_mut_ptr() as u64;
            self.jit_plain_ctx.gate = self.jit_plain_gate();
        }
    }

    /// JIT bridge (`xezim_jit_nba_typed`): the VM's `Insn::NbaAssign` arm
    /// (§10.4.2) on a register value native code rebuilt from its static
    /// type: resized for assignment, then queued, superseding an entry
    /// already queued for the signal (last write wins).
    pub(crate) fn jit_nba_value(&mut self, sig_id: usize, value: Value, width: u32) {
        let val = value.resize_for_assign(width);
        self.jit_queue_nba_whole(sig_id, val);
    }

    /// JIT bridge (`xezim_jit_time_read`): the VM's `Insn::TimeRead` arm
    /// (§20.3), returning the value plane of the `Value` it would build.
    pub(crate) fn jit_time_read(&self, kind: u32) -> u64 {
        match kind {
            0 => self.rounded_time_in_current_unit(),
            1 => self.rounded_time_in_current_unit() & 0xffff_ffff,
            _ => self.time_in_current_unit().to_bits(),
        }
    }

    /// JIT bridge (`xezim_jit_nba_delayed`): the VM's
    /// `Insn::NbaAssignDelayedReg` arm (§9.4.5) on rebuilt register values.
    pub(crate) fn jit_nba_delayed(
        &mut self,
        d: &super::bytecode::NbaAssignDelayedRegData,
        delay: &Value,
        value: Value,
    ) {
        self.exec_compiled_delayed_nba(d, delay, value);
    }
}

/// One native body shared by edge blocks of one shape.
#[cfg(feature = "jit")]
pub(super) struct JitSharedBody {
    rep: super::jit::SharedShape,
    layout: super::jit::SharedLayout,
    f: super::aot::AotTplFn,
}

/// Native bodies shared by same-shaped edge blocks, by shape key, and the
/// shapes of blocks that compiled alone (a later block of the same shape
/// gets a body general enough for both).
#[cfg(feature = "jit")]
#[derive(Default)]
pub(crate) struct JitShared {
    bodies: std::collections::HashMap<u64, Vec<JitSharedBody>>,
    seen: std::collections::HashMap<u64, super::jit::SharedShape>,
    /// (bodies built, blocks running one), for `XEZIM_JIT_VERBOSE`.
    pub(super) stats: [u64; 2],
}

/// Code sharing is on unless `XEZIM_JIT_SHARE=0`.
#[cfg(feature = "jit")]
pub(super) fn jit_share_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("XEZIM_JIT_SHARE").as_deref() != Ok("0"))
}

/// Give the edge blocks `idxs` shared native bodies where they can have one:
/// a body already built for their shape whose baked operands match, or a new
/// body when two or more blocks (counting one compiled alone earlier) share
/// a shape. A body takes the operands that differ between its blocks (signal
/// ids, integral constants) from the block's map, so a design that repeats a
/// module N times runs one copy of the code instead of N. The bodies go into
/// `tpl_fns`, which the edge dispatch tries first; the blocks left over keep
/// the per-block path. Returns how many blocks got a shared body.
#[cfg(feature = "jit")]
pub(super) fn jit_share_edge_blocks(
    jm: &mut super::jit::JitModule,
    blocks: &[Option<super::bytecode::CompiledBlock>],
    idxs: &[usize],
    shared: &mut JitShared,
    tpl_fns: &mut Vec<Option<(super::aot::AotTplFn, u32, u32)>>,
    blob: &mut Vec<u64>,
) -> usize {
    use super::jit::{SharedLayout, SharedShape};
    if !jit_share_enabled() || idxs.is_empty() {
        return 0;
    }
    if tpl_fns.len() < blocks.len() {
        tpl_fns.resize(blocks.len(), None);
    }
    let mut install = |idx: usize, f: super::aot::AotTplFn, map: Vec<u64>| {
        let off = blob.len() as u32;
        blob.extend_from_slice(&map);
        tpl_fns[idx] = Some((f, off, map.len() as u32));
    };
    // Shapes, then the bodies already built.
    let mut groups: Vec<(u64, Vec<(usize, SharedShape)>)> = Vec::new();
    let mut group_of: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut installed = 0usize;
    for &idx in idxs {
        let Some(Some(cb)) = blocks.get(idx) else {
            continue;
        };
        let Some(sh) = jm.shared_shape(&cb.instructions) else {
            continue;
        };
        if let Some(b) = shared
            .bodies
            .get(&sh.key)
            .and_then(|v| v.iter().find(|b| b.layout.fits(&b.rep, &sh)))
        {
            install(idx, b.f, b.layout.map_for(&sh));
            installed += 1;
            continue;
        }
        let g = *group_of.entry(sh.canon.clone()).or_insert_with(|| {
            groups.push((sh.key, Vec::new()));
            groups.len() - 1
        });
        groups[g].1.push((idx, sh));
    }
    // New bodies, finalized together.
    let mut built: Vec<(Vec<(usize, SharedShape)>, SharedLayout)> = Vec::new();
    let mut pending: Vec<super::jit::JitPending> = Vec::new();
    for (key, members) in groups {
        let earlier = shared.seen.get(&key).filter(|e| e.canon == members[0].1.canon);
        if members.len() < 2 && earlier.is_none() {
            let (_, sh) = members.into_iter().next().expect("a group has a member");
            shared.seen.insert(key, sh);
            continue;
        }
        let mut refs: Vec<&SharedShape> = members.iter().map(|(_, s)| s).collect();
        refs.extend(earlier);
        let layout = SharedLayout::for_group(&refs);
        let Some(Some(cb)) = blocks.get(members[0].0) else {
            continue;
        };
        if let Some(p) = jm.try_define_shared(&cb.instructions, cb.num_regs, &members[0].1, &layout)
        {
            built.push((members, layout));
            pending.push(p);
        }
    }
    if built.is_empty() {
        return installed;
    }
    let fns = jm.finalize_defined(&pending);
    for ((members, layout), f) in built.into_iter().zip(fns) {
        let Some(f) = f else { continue };
        // SAFETY: a shared body is defined with the `(sim, map) -> u32`
        // signature (`try_define_shared`).
        let f: super::aot::AotTplFn = unsafe { std::mem::transmute(f) };
        for (idx, sh) in &members {
            install(*idx, f, layout.map_for(sh));
        }
        installed += members.len();
        shared.stats[0] += 1;
        let mut members = members;
        let rep = members.swap_remove(0).1;
        shared.seen.remove(&rep.key);
        shared
            .bodies
            .entry(rep.key)
            .or_default()
            .push(JitSharedBody { rep, layout, f });
    }
    shared.stats[1] += installed as u64;
    installed
}

/// Flag bit in a `jit_hot_queue` entry marking a comb-entry index (edge-block
/// indices stay below it).
#[cfg(feature = "jit")]
pub(super) const JIT_HOT_COMB: u32 = 1 << 31;

/// Wakes a block runs on the VM before on-demand compilation queues it, when
/// `XEZIM_JIT_HOT` does not say otherwise.
#[cfg(feature = "jit")]
pub(super) const JIT_HOT_DEFAULT: u32 = 64;

#[cfg(feature = "jit")]
impl Simulator {
    /// The wake budget of on-demand compilation: `XEZIM_JIT_HOT` (default
    /// 64). `None` compiles every eligible block at elaboration, as with
    /// `XEZIM_JIT_EAGER=1`, `XEZIM_JIT_HOT=0` or the AOT backend
    /// (`XEZIM_AOT=1`, which builds one crate for all blocks).
    pub(super) fn jit_hot_threshold() -> Option<u32> {
        if std::env::var("XEZIM_JIT_EAGER").is_ok_and(|v| !v.is_empty() && v != "0") {
            return None;
        }
        if std::env::var("XEZIM_AOT").as_deref() == Ok("1") {
            return None;
        }
        let hot = std::env::var("XEZIM_JIT_HOT")
            .ok()
            .and_then(|v| v.trim().parse::<u32>().ok())
            .unwrap_or(JIT_HOT_DEFAULT);
        (hot > 0).then_some(hot)
    }

    /// One evaluation of a comb entry off native code; queues the entry for
    /// compiling once its budget is spent.
    #[inline]
    pub(super) fn jit_hot_note_comb(&mut self, eidx: usize) {
        if let Some(n) = self.jit_hot_comb.get_mut(eidx)
            && *n > 0
        {
            *n -= 1;
            if *n == 0 {
                self.jit_hot_queue.push(eidx as u32 | JIT_HOT_COMB);
            }
        }
    }

    /// Compile the queued hot blocks: the gates the eager pass applies at
    /// elaboration (`compile_edge_blocks`, `jit_compile_comb_entries`), then
    /// one `finalize_definitions` for the batch, then the native slots. Runs
    /// at the end of a time slot, where no block is executing, so a block
    /// switches to native code between two wakes and no state moves. Each
    /// block is queued at most once (its budget stays 0), so a refused block
    /// is never tried again.
    #[cold]
    #[inline(never)]
    pub(super) fn jit_compile_hot(&mut self) {
        use super::bytecode::Insn;
        let queue = std::mem::take(&mut self.jit_hot_queue);
        let Some(mut jm) = self.jit_module.take() else {
            return;
        };
        let start = std::time::Instant::now();
        // The first batch brings up the plane mirror native code reads,
        // from the signals as they stand (`alloc_inline_mirror`).
        if std::mem::take(&mut self.jit_mirror_deferred) {
            self.alloc_inline_mirror();
            for (h, v) in self.signal_has_xz.iter_mut().zip(&self.signal_table) {
                *h = u8::from(v.has_xz());
            }
            if !self.signal_inline_bits.is_empty() {
                jm.set_inline_bits_storage(
                    self.signal_inline_bits.as_ptr() as u64,
                    self.signal_inline_bits.len() as u32,
                );
            }
        }
        let xz_ptr = self.signal_has_xz.as_ptr() as u64;
        let xz_len = self.signal_has_xz.len() as u32;
        let real = self.jit_hot_real;
        let trace_bails = std::env::var_os("XEZIM_JIT_BAIL_TRACE").is_some();
        let jit_only: Option<Vec<usize>> = std::env::var("XEZIM_JIT_ONLY")
            .ok()
            .map(|v| v.split(',').filter_map(|t| t.trim().parse().ok()).collect());
        let jit_skip: Vec<usize> = std::env::var("XEZIM_JIT_SKIP_IDX")
            .ok()
            .map(|v| v.split(',').filter_map(|t| t.trim().parse().ok()).collect())
            .unwrap_or_default();
        let comb_range: Option<(usize, usize)> =
            std::env::var("XEZIM_JIT_COMB_RANGE").ok().and_then(|v| {
                let (a, b) = v.split_once('-')?;
                Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
            });
        // A comb entry that reads the time or schedules a delayed write keeps
        // the strict gate: those bridges need an edge activation's scope.
        let edge_context_only = |cb: &super::bytecode::CompiledBlock| {
            cb.instructions
                .iter()
                .any(|i| matches!(i, Insn::TimeRead(..) | Insn::NbaAssignDelayedReg(..)))
        };
        let mut pending: Vec<(u32, super::jit::JitPending)> = Vec::new();
        let mut edge_ok: Vec<usize> = Vec::new();
        for &q in &queue {
            let idx = (q & !JIT_HOT_COMB) as usize;
            if q & JIT_HOT_COMB == 0 {
                if self.jit_fns.get(idx).is_none_or(|f| f.is_some())
                    || self.edge_tpl_fns.get(idx).is_some_and(|f| f.is_some())
                {
                    continue;
                }
                let Some(Some(cb)) = self.compiled_edge_blocks.get(idx) else {
                    continue;
                };
                if !(self.block_signals_fit_u64(cb)
                    || (real && self.block_signals_fit_u64_with(cb, true)))
                {
                    if trace_bails {
                        eprintln!(
                            "[EDGEGATE] idx={} insns={} reason={:?}",
                            idx,
                            cb.instructions.len(),
                            self.block_fit_u64_reason(cb)
                        );
                    }
                    continue;
                }
                if jit_only.as_ref().is_some_and(|only| !only.contains(&idx))
                    || jit_skip.contains(&idx)
                {
                    continue;
                }
                edge_ok.push(idx);
            } else {
                if self.comb_jit_fns.get(idx).is_none_or(|f| f.is_some()) {
                    continue;
                }
                let Some(entry) = self.comb_entries.get(idx) else {
                    continue;
                };
                let cb = match &entry.item {
                    CombItem::CompiledContAssign { compiled }
                    | CombItem::CompiledAlwaysBlock { compiled, .. } => compiled,
                    _ => continue,
                };
                if real && edge_context_only(cb) {
                    continue;
                }
                if !(self.block_signals_fit_u64(cb)
                    || (real && self.block_signals_fit_u64_with(cb, true)))
                {
                    if trace_bails {
                        eprintln!(
                            "[JITGATE] eidx={} insns={} reason={:?}",
                            idx,
                            cb.instructions.len(),
                            self.block_fit_u64_reason(cb)
                        );
                    }
                    continue;
                }
                if comb_range.is_some_and(|(lo, hi)| idx < lo || idx >= hi) {
                    continue;
                }
                jm.set_real_typing(real);
                match jm.try_define_with_xz_hint(
                    &cb.instructions,
                    cb.num_regs,
                    xz_ptr,
                    xz_len,
                    entry.cold.scope_hint.as_deref(),
                ) {
                    Some(p) => pending.push((q, p)),
                    None if trace_bails => eprintln!(
                        "[JITSKIP] eidx={} insns={} first_unsupported={:?}",
                        idx,
                        cb.instructions.len(),
                        super::jit::first_unsupported(&cb.instructions)
                    ),
                    None => {}
                }
            }
        }
        // Same-shaped edge blocks share one body; the rest compile alone.
        let shared_n = jit_share_edge_blocks(
            &mut jm,
            &self.compiled_edge_blocks,
            &edge_ok,
            &mut self.jit_shared,
            &mut self.edge_tpl_fns,
            &mut self.edge_tpl_map_blob,
        );
        for idx in edge_ok {
            if self.edge_tpl_fns.get(idx).is_some_and(|f| f.is_some()) {
                continue;
            }
            let Some(Some(cb)) = self.compiled_edge_blocks.get(idx) else {
                continue;
            };
            let scope = self.edge_block_scope_for(idx);
            jm.set_real_typing(real);
            match jm.try_define_with_xz_hint(
                &cb.instructions,
                cb.num_regs,
                xz_ptr,
                xz_len,
                scope.as_deref(),
            ) {
                Some(p) => pending.push((idx as u32, p)),
                None if trace_bails => eprintln!(
                    "[EDGESKIP] idx={} insns={} first_unsupported={:?}",
                    idx,
                    cb.instructions.len(),
                    super::jit::first_unsupported(&cb.instructions)
                ),
                None => {}
            }
        }
        jm.set_real_typing(false);
        let (tags, ids): (Vec<u32>, Vec<super::jit::JitPending>) = pending.into_iter().unzip();
        let fns = jm.finalize_defined(&ids);
        self.jit_plain_used |= jm.plain_native_used();
        self.jit_module = Some(jm);
        let mut compiled = shared_n as u64;
        for (q, f) in tags.into_iter().zip(fns) {
            let Some(f) = f else { continue };
            compiled += 1;
            let idx = (q & !JIT_HOT_COMB) as usize;
            if q & JIT_HOT_COMB == 0 {
                self.jit_fns[idx] = Some(f);
            } else {
                self.comb_jit_fns[idx] = Some(f);
                // A plan resolved without native code runs it from now on.
                // An entry whose two-state island was demoted stays on the
                // VM, as with eager compilation.
                if matches!(self.comb_plan.get(idx), Some(CombPlan::Interp))
                    && !matches!(self.ts_comb.get(idx), Some(TsSlot::Yes(_)))
                {
                    self.comb_plan[idx] = CombPlan::Jit;
                }
            }
        }
        let ns = start.elapsed().as_nanos() as u64;
        let st = &mut self.jit_hot_stats;
        st[0] += 1;
        st[1] += queue.len() as u64;
        st[2] += compiled;
        st[3] += ns;
        if std::env::var_os("XEZIM_JIT_VERBOSE").is_some() {
            eprintln!(
                "[JIT] time {}: compiled {}/{} hot blocks in {:.2} ms (total {} of {} in {} batches, {:.1} ms; {} blocks share {} bodies)",
                self.time,
                compiled,
                queue.len(),
                ns as f64 / 1e6,
                st[2],
                st[1],
                st[0],
                st[3] as f64 / 1e6,
                self.jit_shared.stats[1],
                self.jit_shared.stats[0]
            );
        }
    }
}
