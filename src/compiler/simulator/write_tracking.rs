//! Store-write and event-trigger filters that condition waiters consult.

#[cfg(test)]
mod store_write_mask_tests {
    use super::{FILTER_WORDS, WriteFilter, name_key, note_store_write, take_store_writes};

    const NONE: WriteFilter = WriteFilter([0; FILTER_WORDS]);

    fn only(name: &str) -> WriteFilter {
        let mut f = NONE;
        for (w, bit) in WriteFilter::positions(name_key(name)) {
            f.0[w] |= bit;
        }
        f
    }

    /// Two simulations in one process each run on their own thread. A drain
    /// on one thread must not clear the writes the other noted: with one
    /// process-wide mask it did, and the other's parked `wait(cond)` never
    /// re-checked (UVM runs hung under `cargo test`, which runs tests
    /// concurrently).
    #[test]
    fn a_drain_on_one_thread_keeps_another_threads_writes() {
        let _ = take_store_writes();
        note_store_write(name_key("pending"));
        std::thread::spawn(|| {
            let _ = take_store_writes();
            note_store_write(name_key("other"));
            let _ = take_store_writes();
        })
        .join()
        .unwrap();
        assert!(take_store_writes().may_have(name_key("pending")));
        assert_eq!(take_store_writes(), NONE);
    }

    /// A thread's first drain sees every bit: writes made before it existed
    /// cannot be known, so its first look must re-check everything.
    #[test]
    fn a_new_threads_first_drain_sees_every_bit() {
        let first = std::thread::spawn(take_store_writes).join().unwrap();
        assert_eq!(first, WriteFilter([u64::MAX; FILTER_WORDS]));
    }

    #[test]
    fn simultaneous_drains_preserve_each_threads_mask() {
        let barrier = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            for name in ["worker_left", "worker_right"] {
                let barrier = &barrier;
                scope.spawn(move || {
                    let _ = take_store_writes();
                    let mut mismatches = 0;
                    for _ in 0..64 {
                        note_store_write(name_key(name));
                        barrier.wait();
                        let observed = take_store_writes();
                        barrier.wait();
                        mismatches += usize::from(observed != only(name));
                        mismatches += usize::from(take_store_writes() != NONE);
                    }
                    assert_eq!(mismatches, 0);
                });
            }
        });
    }
}

/// A property or variable name as the condition-waiter gate knows it: a hash
/// of the name, kept where the name is known ahead of time
/// (`ClassLayout::write_keys`) so noting a write hashes nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct NameKey(u64);

impl NameKey {
    /// A write that does not name its target: it may be to any name.
    pub(super) const ANY: NameKey = NameKey(u64::MAX);
}

const FILTER_WORDS: usize = 16;

/// A filter over the names written: two of its 1024 bits per name. A UVM
/// test bench writes 15 to 60 names between two looks at the parked waiters.
/// In 64 bits those left a third to two thirds of the filter set, so waits on
/// names nothing had written were re-checked on every clock edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct WriteFilter([u64; FILTER_WORDS]);

impl WriteFilter {
    /// The two (word, bit) positions of `key`: bits 0-9 and 10-19 of the hash.
    #[inline]
    fn positions(key: NameKey) -> [(usize, u64); 2] {
        let at = |h: u64| ((h >> 6) as usize & (FILTER_WORDS - 1), 1u64 << (h & 63));
        [at(key.0), at(key.0 >> 10)]
    }

    /// `false` means the name was certainly not written.
    #[inline]
    pub(super) fn may_have(&self, key: NameKey) -> bool {
        Self::positions(key).iter().all(|&(w, bit)| self.0[w] & bit != 0)
    }
}

thread_local! {
    /// Names written since the condition-waiter drain last looked
    /// (`WriteFilter`). Set by every mutation of the
    /// STRING-KEYED stores a parked `wait(cond)` can depend on: class
    /// properties (`PropMap`), class statics (`StaticMap`), the runtime signal
    /// map (`SignalMap`), and every procedural / name-based NBA assignment. A
    /// write that does not name its target sets every bit. The id-based RTL
    /// signal table is deliberately NOT counted: a clock toggle must not
    /// re-arm the UVM housekeeping waits (see `drain_condition_waiters`).
    ///
    /// Per THREAD, not per process: a simulation runs on one thread
    /// (`simulate_multi` gives it its own), and two simulations in one
    /// process — the test harness runs them concurrently — shared the old
    /// process-wide mask, so one's drain cleared the bits the other had just
    /// set; that one's parked `wait(cond)` then never re-checked and its run
    /// hung. Starts full, so a thread's first drain re-checks everything.
    static STORE_WRITES: [std::cell::Cell<u64>; FILTER_WORDS] =
        const { [const { std::cell::Cell::new(u64::MAX) }; FILTER_WORDS] };
}

/// FNV-1a.
#[inline]
fn name_hash(n: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in n.as_bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// The condition-waiter gate's key of a property / variable name.
#[inline]
pub(super) fn name_key(n: &str) -> NameKey {
    NameKey(name_hash(n))
}

/// Two bits of a 64-bit filter for a name, from its length and its first
/// and last bytes: constant time, as the filter is asked on every
/// resolution of a bare name (hashing every byte of the name there cost 7 %
/// of an interpreted statement). See [`shape_bit_may_be_set`].
#[inline]
pub(super) fn shape_bits(n: &str) -> u64 {
    let b = n.as_bytes();
    let first = u64::from(b.first().copied().unwrap_or(0));
    let last = u64::from(b.last().copied().unwrap_or(0));
    let h = ((b.len() as u64) << 16 | first << 8 | last).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    (1u64 << (h >> 58)) | (1u64 << ((h >> 52) & 63))
}

/// Whether `filter` — an OR of [`shape_bits`] over a name set — can hold
/// `name`. `false` means the set certainly does NOT contain it, so the
/// caller may skip its exact (hashing) lookup. A saturated filter answers
/// `true` for every name, which is the conservative direction: it can only
/// cost a redundant lookup, never hide a member.
#[inline]
pub(super) fn shape_bit_may_be_set(filter: u64, name: &str) -> bool {
    let bits = shape_bits(name);
    filter & bits == bits
}

/// Two filter bits of a formal-metadata key's base name (the text before the
/// first `.`), from its first two bytes: constant time on every write (see
/// `Simulator::meta_note`).
#[inline]
pub(super) fn meta_key_bits(key: &str) -> u64 {
    let b = key.as_bytes();
    let b0 = b.first().copied().unwrap_or(0);
    let b1 = match b.get(1) {
        Some(&c) if c != b'.' => c,
        _ => 0,
    };
    (1u64 << (b0 & 63)) | (1u64 << (b1 & 63))
}

#[inline]
pub(super) fn note_store_write(key: NameKey) {
    STORE_WRITES.with(|m| {
        if key == NameKey::ANY {
            m.iter().for_each(|w| w.set(u64::MAX));
            return;
        }
        for (w, bit) in WriteFilter::positions(key) {
            m[w].set(m[w].get() | bit);
        }
    });
}

/// An event was triggered or re-bound, so every `<event>.triggered` read may
/// have changed. A stamp is not a property write, so without this a gated
/// `wait(ev.triggered)` would never re-check; the waiters read the name
/// `triggered`, which every trigger notes whatever the event's spelling or
/// alias.
#[inline]
pub(super) fn note_event_trigger() {
    note_store_write(name_key("triggered"));
}

/// Note a write to a runtime signal-map key: to each name it is spelled from
/// outside its index brackets (`top.blk.acc`, `12#m_q[3]`, `Cls::count`), so
/// a write to a module variable does not re-check every gated waiter. A key
/// with another compiler-generated part or an escaped identifier names no
/// source spelling the waiters could share, so it notes every name.
pub(super) fn note_signal_key_write(k: &str) {
    if k.contains('\\') {
        return note_store_write(NameKey::ANY);
    }
    let b = k.as_bytes();
    let mut named = false;
    let mut depth = 0u32;
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'[' {
            depth += 1;
            i += 1;
        } else if c == b']' {
            depth = depth.saturating_sub(1);
            i += 1;
        } else if depth == 0 && (c.is_ascii_alphanumeric() || c == b'_' || c == b'$') {
            let start = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'$') {
                i += 1;
            }
            let run = &k[start..i];
            if run.starts_with("__") {
                return note_store_write(NameKey::ANY);
            }
            note_store_write(name_key(run));
            named = true;
        } else {
            i += 1;
        }
    }
    if !named {
        note_store_write(NameKey::ANY);
    }
}

/// The names written since the last `take_store_writes`.
pub(super) fn store_writes() -> WriteFilter {
    STORE_WRITES.with(|m| WriteFilter(std::array::from_fn(|i| m[i].get())))
}

/// The names written since the last call.
pub(super) fn take_store_writes() -> WriteFilter {
    STORE_WRITES.with(|m| WriteFilter(std::array::from_fn(|i| m[i].replace(0))))
}
