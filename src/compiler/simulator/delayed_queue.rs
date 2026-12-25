//! Pending delayed signal updates (§10.3.3, §28.16, §30.4), in schedule order.
//!
//! The entries keep the order a plain `Vec` would hold them in under push,
//! swap-remove and order-preserving removal, because updates due together are
//! applied in that order. A removed entry stays in place as a dead one until
//! the queue is compacted, so cancelling does not move the entries behind it.
//!
//! Beside the entries: their due times in an array of their own with a minimum
//! per block, so the due-time scan skips blocks with nothing due; a pending
//! count per signal; and the index of a signal's only update.
//!
//! An update an explicit zero delay holds (`assign #0`) commits late in the
//! Active region of its time, after the Active work already queued there:
//! the due-time array marks it `LATE`, so the due-time scans never take it,
//! and a list of the marked entries' indices, with each entry's place in the
//! list, lets `take_late` and a cancellation find one without a scan.

use crate::compiler::value::Value;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::cell::Cell;
use std::ops::Deref;

/// (due time, signal id, value, mask of the bits the update owns).
pub(crate) type DelayedEntry = (u64, usize, Value, Option<Value>);

const BLOCK: usize = 64;
/// Signal id of a dead entry.
const DEAD: usize = usize::MAX;
/// `pos` of a signal whose only update has to be searched for.
const UNKNOWN: u32 = u32::MAX;
/// Due-time array mark of a late update (the entry keeps its real time).
/// Above every real time, below a dead entry's `u64::MAX`.
const LATE: u64 = u64::MAX - 1;

#[derive(Clone, Debug, Default)]
pub(crate) struct DelayedQueue {
    /// Live and dead entries; a dead one has id `DEAD`.
    entries: Vec<DelayedEntry>,
    /// Due time of each entry, `u64::MAX` for a dead one.
    times: Vec<u64>,
    /// Minimum of `times` over each block.
    block_min: Vec<u64>,
    per_sig: Vec<u32>,
    /// Index of signal `id`'s update while it has exactly one, or `UNKNOWN`.
    pos: Vec<u32>,
    live: usize,
    /// Indices of the late updates, and the time they belong to.
    late: Vec<u32>,
    late_time: u64,
    /// Place in `late` of each late entry, by entry index; read only where
    /// `times` is `LATE`.
    late_slot: Vec<u32>,
    /// No live entry is due before this time; exact outside `take_due`.
    min: u64,
    /// Entries and blocks examined by scans, for the profile
    /// (`[PROF] delayed_queue_visits`).
    visits: Cell<u64>,
}

impl Deref for DelayedQueue {
    type Target = [DelayedEntry];
    /// The entries, dead ones (which match no signal id) included.
    fn deref(&self) -> &[DelayedEntry] {
        &self.entries
    }
}

impl DelayedQueue {
    pub(crate) fn new() -> Self {
        Self {
            min: u64::MAX,
            ..Self::default()
        }
    }

    fn from_vec(entries: Vec<DelayedEntry>) -> Self {
        let mut q = Self::new();
        for e in entries {
            q.push(e);
        }
        q
    }

    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.live == 0
    }

    pub(crate) fn push(&mut self, e: DelayedEntry) {
        let t = e.0;
        self.push_marked(e, t);
    }

    /// Queue an update to commit late in the Active region of its time.
    pub(crate) fn push_late(&mut self, e: DelayedEntry) {
        self.late_time = if self.late.is_empty() {
            e.0
        } else {
            self.late_time.min(e.0)
        };
        let k = self.entries.len();
        if self.late_slot.len() <= k {
            self.late_slot.resize(k + 1, 0);
        }
        self.late_slot[k] = self.late.len() as u32;
        self.late.push(k as u32);
        self.push_marked(e, LATE);
    }

    /// Any late update pending?
    #[inline]
    pub(crate) fn has_late(&self) -> bool {
        !self.late.is_empty()
    }

    /// Forget late index `k`.
    fn unlist_late(&mut self, k: usize) {
        let i = self.late_slot[k] as usize;
        self.late.swap_remove(i);
        if let Some(&moved) = self.late.get(i) {
            self.late_slot[moved as usize] = i as u32;
        }
    }

    fn push_marked(&mut self, e: DelayedEntry, t: u64) {
        let id = e.1;
        if id >= self.per_sig.len() {
            self.per_sig.resize(id + 1, 0);
            self.pos.resize(id + 1, UNKNOWN);
        }
        self.per_sig[id] += 1;
        let k = self.entries.len();
        self.pos[id] = if self.per_sig[id] == 1 {
            k as u32
        } else {
            UNKNOWN
        };
        if k.is_multiple_of(BLOCK) {
            self.block_min.push(t);
        } else {
            let m = &mut self.block_min[k / BLOCK];
            *m = t.min(*m);
        }
        self.min = self.min.min(t);
        self.live += 1;
        self.times.push(t);
        self.entries.push(e);
    }

    fn refresh_block(&mut self, b: usize) {
        let end = self.times.len().min((b + 1) * BLOCK);
        self.block_min[b] = self.times[b * BLOCK..end]
            .iter()
            .fold(u64::MAX, |m, &t| m.min(t));
    }

    fn refresh_min(&mut self) {
        self.min = self.block_min.iter().fold(u64::MAX, |m, &t| m.min(t));
    }

    fn pop_back(&mut self) -> Option<(DelayedEntry, u64)> {
        let e = self.entries.pop()?;
        let t = self.times.pop()?;
        self.block_min.truncate(self.times.len().div_ceil(BLOCK));
        Some((e, t))
    }

    /// Account for signal `id` losing one live entry.
    #[inline]
    fn uncount(&mut self, id: usize) {
        self.per_sig[id] -= 1;
        self.pos[id] = UNKNOWN;
        self.live -= 1;
    }

    /// Leave entry `k` in place as a dead one.
    fn kill(&mut self, k: usize) {
        let t = self.times[k];
        if t == LATE {
            self.unlist_late(k);
        }
        self.uncount(self.entries[k].1);
        self.entries[k] = (u64::MAX, DEAD, Value::zero(1), None);
        self.times[k] = u64::MAX;
        if t == self.block_min[k / BLOCK] {
            self.refresh_block(k / BLOCK);
        }
        if self.live == 0 {
            self.clear();
        } else if t == self.min {
            self.refresh_min();
        }
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.times.clear();
        self.block_min.clear();
        self.late.clear();
        self.late_slot.clear();
        self.min = u64::MAX;
    }

    /// Drop the dead entries once they outnumber the live ones.
    fn compact(&mut self) {
        if self.entries.len() < 2 * self.live + BLOCK {
            return;
        }
        // The due times move with their entries: a late mark is not the
        // entry's own time.
        let mut kept = 0;
        for k in 0..self.entries.len() {
            if self.entries[k].1 != DEAD {
                self.entries.swap(kept, k);
                self.times.swap(kept, k);
                kept += 1;
            }
        }
        self.entries.truncate(kept);
        self.times.truncate(kept);
        if !self.late.is_empty() {
            self.late.clear();
            for (k, &t) in self.times.iter().enumerate() {
                if t == LATE {
                    self.late_slot[k] = self.late.len() as u32;
                    self.late.push(k as u32);
                }
            }
        }
        self.block_min.clear();
        self.block_min.extend(
            self.times
                .chunks(BLOCK)
                .map(|c| c.iter().fold(u64::MAX, |m, &t| m.min(t))),
        );
        for (k, e) in self.entries.iter().enumerate() {
            if self.per_sig[e.1] == 1 {
                self.pos[e.1] = k as u32;
            }
        }
    }

    /// Remove and return the first entry at or after `*from` due by `time`,
    /// the last entry taking its place, and leave `*from` there. Called until
    /// it returns None, starting from 0, it yields every due entry.
    pub(crate) fn take_due(&mut self, from: &mut usize, time: u64) -> Option<DelayedEntry> {
        while *from < self.times.len() {
            let b = *from / BLOCK;
            let end = self.times.len().min((b + 1) * BLOCK);
            self.note_visits(1);
            if self.block_min[b] > time {
                *from = end;
                continue;
            }
            self.note_visits(end - *from);
            let Some(d) = self.times[*from..end]
                .iter()
                .zip(&self.entries[*from..end])
                .position(|(&t, e)| t <= time && e.1 != DEAD)
            else {
                *from = end;
                continue;
            };
            let k = *from + d;
            *from = k;
            return self.take_at(k);
        }
        if self.live == 0 {
            self.clear();
        } else {
            self.refresh_min();
        }
        None
    }

    /// Remove and return a late update. Called until it returns None, it
    /// yields every late update, in no particular order.
    pub(crate) fn take_late(&mut self) -> Option<DelayedEntry> {
        let k = *self.late.last()? as usize;
        self.take_at(k)
    }

    /// Make every late update an ordinary one due at `time`, for a time slot
    /// the scheduler gives up on (a zero-delay livelock).
    pub(crate) fn defer_late(&mut self, time: u64) {
        if self.late.is_empty() {
            return;
        }
        for k in std::mem::take(&mut self.late) {
            let k = k as usize;
            self.times[k] = time;
            self.entries[k].0 = time;
            let b = k / BLOCK;
            self.block_min[b] = self.block_min[b].min(time);
        }
        self.min = self.min.min(time);
    }

    /// Remove live entry `k`, the last entry taking its place.
    fn take_at(&mut self, k: usize) -> Option<DelayedEntry> {
        let b = k / BLOCK;
        if self.times[k] == LATE {
            self.unlist_late(k);
        }
        while self.entries.last().is_some_and(|e| e.1 == DEAD) {
            self.pop_back();
        }
        let (last, last_t) = self.pop_back()?;
        let due = if k == self.entries.len() {
            last
        } else {
            if self.per_sig[last.1] == 1 {
                self.pos[last.1] = k as u32;
            }
            if last_t == LATE {
                let i = self.late_slot[self.entries.len()];
                self.late[i as usize] = k as u32;
                self.late_slot[k] = i;
            }
            self.times[k] = last_t;
            std::mem::replace(&mut self.entries[k], last)
        };
        self.uncount(due.1);
        // `k` and the old last entry changed: their blocks, if still there.
        if let Some(tail) = self.block_min.len().checked_sub(1) {
            self.refresh_block(tail);
            if b < tail {
                self.refresh_block(b);
            }
        }
        if self.live == 0 {
            self.clear();
        }
        Some(due)
    }

    /// Remove entries `ks`, then drop the dead entries once they outnumber
    /// the live ones, as a cancellation does. The other entries keep their
    /// order, not their indices.
    pub(crate) fn remove_all(&mut self, ks: &[usize]) {
        for &k in ks {
            self.kill(k);
        }
        self.compact();
    }

    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&DelayedEntry) -> bool) {
        self.note_visits(self.entries.len());
        for k in 0..self.entries.len() {
            if self.entries.get(k).is_some_and(|e| e.1 != DEAD && !keep(e)) {
                self.kill(k);
            }
        }
        self.compact();
    }

    /// Pending updates of signal `id`.
    #[inline]
    pub(crate) fn count_of(&self, id: usize) -> u32 {
        self.per_sig.get(id).copied().unwrap_or(0)
    }

    /// Drop every pending update of signal `id`.
    #[inline]
    pub(crate) fn cancel(&mut self, id: usize) {
        while let Some(k) = self.first_of(id) {
            self.kill(k);
        }
        self.compact();
    }

    /// Index of the first pending update of signal `id`.
    #[inline]
    pub(crate) fn first_of(&self, id: usize) -> Option<usize> {
        match self.count_of(id) {
            0 => None,
            1 if self.pos[id] != UNKNOWN => Some(self.pos[id] as usize),
            _ => {
                let k = self.entries.iter().position(|(_, sid, _, _)| *sid == id);
                self.note_visits(k.map_or(self.entries.len(), |k| k + 1));
                k
            }
        }
    }

    /// Is an update of `id` to exactly `val` pending?
    pub(crate) fn pending_is(&self, id: usize, val: &Value) -> bool {
        match self.count_of(id) {
            0 => false,
            1 => self.first_of(id).is_some_and(|k| self.entries[k].2 == *val),
            _ => {
                let k = self
                    .entries
                    .iter()
                    .position(|(_, sid, v, _)| *sid == id && v == val);
                self.note_visits(k.map_or(self.entries.len(), |k| k + 1));
                k.is_some()
            }
        }
    }

    pub(crate) fn value_mut(&mut self, k: usize) -> &mut Value {
        &mut self.entries[k].2
    }

    pub(crate) fn mask_mut(&mut self, k: usize) -> &mut Option<Value> {
        &mut self.entries[k].3
    }

    /// False only when no update can be due at `time`.
    #[inline]
    pub(crate) fn may_be_due(&self, time: u64) -> bool {
        self.live != 0 && self.min <= time
    }

    /// Earliest due time. A late update is due at its own time.
    pub(crate) fn next_time(&self) -> Option<u64> {
        if !self.late.is_empty() {
            return Some(self.late_time.min(self.min));
        }
        (self.live != 0).then_some(self.min)
    }

    /// Count `n` entries or blocks examined by a scan.
    #[inline]
    fn note_visits(&self, n: usize) {
        self.visits.set(self.visits.get() + n as u64);
    }

    pub(crate) fn visits(&self) -> u64 {
        self.visits.get()
    }
}

impl Serialize for DelayedQueue {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let live: Vec<&DelayedEntry> = self.entries.iter().filter(|e| e.1 != DEAD).collect();
        live.serialize(s)
    }
}

impl<'de> Deserialize<'de> for DelayedQueue {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Vec::<DelayedEntry>::deserialize(d).map(Self::from_vec)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Random operations give the order and content of a plain `Vec`.
    #[test]
    fn matches_a_plain_vec() {
        let mut seed = 1u64;
        let mut rnd = |n: u64| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        let (mut q, mut v) = (DelayedQueue::new(), Vec::<DelayedEntry>::new());
        let mut now = 0;
        for step in 0..60_000u64 {
            let id = rnd(700) as usize;
            match rnd(10) {
                0..=5 => {
                    let e = (now + rnd(40), id, Value::from_u64(step, 64), None);
                    v.push(e.clone());
                    q.push(e);
                }
                6..=7 => {
                    v.retain(|e| e.1 != id);
                    q.cancel(id);
                }
                8 => {
                    let t = now + rnd(40);
                    v.retain(|e| e.1 != id || e.0 != t);
                    q.retain(|e| e.1 != id || e.0 != t);
                }
                _ => {
                    now += rnd(6);
                    let (mut i, mut a) = (0, Vec::new());
                    while i < v.len() {
                        if v[i].0 <= now {
                            a.push(v.swap_remove(i))
                        } else {
                            i += 1
                        }
                    }
                    let (mut from, mut b) = (0, Vec::new());
                    if q.may_be_due(now) {
                        while let Some(e) = q.take_due(&mut from, now) {
                            b.push(e);
                        }
                    }
                    assert_eq!(a, b);
                }
            }
            assert_eq!(q.next_time(), v.iter().map(|e| e.0).min());
            assert_eq!(
                q.count_of(id) as usize,
                v.iter().filter(|e| e.1 == id).count()
            );
            assert_eq!(q.first_of(id).map(|k| &q[k]), v.iter().find(|e| e.1 == id));
            if step % 64 == 0 {
                assert!(q.iter().filter(|e| e.1 != DEAD).eq(v.iter()));
            }
        }
    }

    /// Late updates are never due to `take_due`, keep their mark and their
    /// index through cancellation, swap-removal and compaction, and
    /// `take_late` yields exactly them.
    #[test]
    fn late_updates_wait_for_take_late() {
        let mut q = DelayedQueue::new();
        for id in 0..300usize {
            let e = (5, id, Value::from_u64(id as u64, 16), None);
            if id % 3 == 0 {
                q.push_late(e);
            } else {
                q.push(e);
            }
        }
        assert!(q.has_late());
        assert_eq!(q.next_time(), Some(5));
        for id in (0..300).filter(|id| id % 5 == 0) {
            q.cancel(id);
        }
        let (mut from, mut due) = (0, Vec::new());
        while let Some(e) = q.take_due(&mut from, 5) {
            due.push(e.1);
        }
        due.sort_unstable();
        let want: Vec<usize> = (0..300).filter(|id| id % 3 != 0 && id % 5 != 0).collect();
        assert_eq!(due, want);
        assert!(!q.may_be_due(5));
        assert_eq!(q.next_time(), Some(5));
        let mut held = Vec::new();
        while let Some(e) = q.take_late() {
            assert_eq!(e.0, 5);
            held.push(e.1);
        }
        held.sort_unstable();
        let want: Vec<usize> = (0..300).filter(|id| id % 3 == 0 && id % 5 != 0).collect();
        assert_eq!(held, want);
        assert!(q.is_empty() && !q.has_late());
        assert_eq!(q.next_time(), None);
    }

    /// Random pushes, cancellations, removals and takes keep the late list
    /// and its places in step with the entries.
    #[test]
    fn late_list_follows_the_entries() {
        let mut seed = 7u64;
        let mut rnd = |n: u64| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        let mut q = DelayedQueue::new();
        // Live late updates, by signal id.
        let mut late = std::collections::BTreeSet::new();
        for step in 0..40_000u64 {
            let id = rnd(500) as usize;
            match rnd(8) {
                0..=2 => {
                    if late.insert(id) {
                        q.push_late((3, id, Value::from_u64(step, 32), None));
                    }
                }
                3 => q.push((3 + rnd(4), 1000 + id, Value::from_u64(step, 32), None)),
                4..=5 => {
                    late.remove(&id);
                    q.cancel(id);
                }
                6 => {
                    let mut from = 0;
                    while q.take_due(&mut from, 4).is_some() {}
                }
                _ => {
                    if let Some(e) = q.take_late() {
                        assert!(late.remove(&e.1));
                    }
                }
            }
            assert_eq!(q.has_late(), !late.is_empty());
        }
        let mut held = std::collections::BTreeSet::new();
        while let Some(e) = q.take_late() {
            assert!(held.insert(e.1));
        }
        assert_eq!(held, late);
    }

    /// An abandoned time slot's late updates become ordinary updates at the
    /// time the scheduler moves to.
    #[test]
    fn deferred_late_updates_fall_due_later() {
        let mut q = DelayedQueue::new();
        q.push((3, 1, Value::from_u64(1, 1), None));
        q.push_late((3, 2, Value::from_u64(1, 1), None));
        q.push((9, 3, Value::from_u64(1, 1), None));
        q.defer_late(7);
        assert!(!q.has_late());
        let (mut from, mut due) = (0, Vec::new());
        while let Some(e) = q.take_due(&mut from, 3) {
            due.push(e.1);
        }
        assert_eq!(due, [1]);
        assert_eq!(q.next_time(), Some(7));
        let mut from = 0;
        assert_eq!(q.take_due(&mut from, 7).map(|e| (e.0, e.1)), Some((7, 2)));
    }

    /// A net with two updates pending, one of them replaced by a later one
    /// again and again (two select drivers of the net whose pulses are
    /// shorter than their delays): the removed updates do not pile up.
    #[test]
    fn removed_entries_do_not_pile_up() {
        let mut q = DelayedQueue::new();
        q.push((10, 3, Value::from_u64(0, 2), None));
        q.push((20, 3, Value::from_u64(1, 2), None));
        for i in 0..10_000u64 {
            let k = q.first_of(3).unwrap();
            q.push((30 + i, 3, Value::from_u64(i & 3, 2), None));
            q.remove_all(&[k]);
            assert_eq!(q.count_of(3), 2);
            assert!(
                q.len() <= 2 * 2 + BLOCK,
                "{} entries for 2 updates",
                q.len()
            );
        }
        let before = q.visits();
        assert!(q.first_of(3).is_some());
        assert!(q.visits() - before <= (2 * 2 + BLOCK) as u64);
    }
}
