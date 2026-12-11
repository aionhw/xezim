//! Pending delayed signal updates (§10.3.3, §28.16, §30.4), in schedule order.
//!
//! A per-signal count answers "has `id` an update in flight?" without a scan,
//! and a lower bound on the earliest due time answers "is anything due?" the
//! same way. Both matter when many updates are pending at once: every
//! evaluation of a delayed driver asks the first, every delta the second.

use crate::compiler::value::Value;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::cell::Cell;
use std::ops::Deref;

/// (due time, signal id, value, mask of the bits the update owns).
pub(crate) type DelayedEntry = (u64, usize, Value, Option<Value>);

#[derive(Clone, Debug)]
pub(crate) struct DelayedQueue {
    entries: Vec<DelayedEntry>,
    per_sig: Vec<u32>,
    /// No entry is due before this time.
    min_lb: u64,
    /// `min_lb` is the due time of some entry.
    min_exact: bool,
    /// Entries examined by scans, for the profile (`[PROF] delayed_queue_visits`).
    visits: Cell<u64>,
}

impl Default for DelayedQueue {
    fn default() -> Self {
        Self::new()
    }
}

impl Deref for DelayedQueue {
    type Target = [DelayedEntry];
    fn deref(&self) -> &[DelayedEntry] {
        &self.entries
    }
}

impl DelayedQueue {
    pub(crate) fn new() -> Self {
        Self {
            entries: Vec::new(),
            per_sig: Vec::new(),
            min_lb: u64::MAX,
            min_exact: true,
            visits: Cell::new(0),
        }
    }

    fn from_vec(entries: Vec<DelayedEntry>) -> Self {
        let mut q = Self::new();
        for e in entries {
            q.push(e);
        }
        q
    }

    pub(crate) fn push(&mut self, e: DelayedEntry) {
        let id = e.1;
        if id >= self.per_sig.len() {
            self.per_sig.resize(id + 1, 0);
        }
        self.per_sig[id] += 1;
        if e.0 < self.min_lb {
            self.min_lb = e.0;
        }
        self.entries.push(e);
    }

    fn removed(&mut self, t: u64, id: usize) {
        self.per_sig[id] -= 1;
        if self.entries.is_empty() {
            self.min_lb = u64::MAX;
            self.min_exact = true;
        } else if t == self.min_lb {
            self.min_exact = false;
        }
    }

    pub(crate) fn swap_remove(&mut self, k: usize) -> DelayedEntry {
        let e = self.entries.swap_remove(k);
        self.removed(e.0, e.1);
        e
    }

    pub(crate) fn remove(&mut self, k: usize) -> DelayedEntry {
        let e = self.entries.remove(k);
        self.removed(e.0, e.1);
        e
    }

    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&DelayedEntry) -> bool) {
        self.note_visits(self.entries.len());
        let per_sig = &mut self.per_sig;
        let mut lost_min = false;
        let min_lb = self.min_lb;
        self.entries.retain(|e| {
            let k = keep(e);
            if !k {
                per_sig[e.1] -= 1;
                lost_min |= e.0 == min_lb;
            }
            k
        });
        if self.entries.is_empty() {
            self.min_lb = u64::MAX;
            self.min_exact = true;
        } else if lost_min {
            self.min_exact = false;
        }
    }

    /// Pending updates of signal `id`.
    #[inline]
    pub(crate) fn count_of(&self, id: usize) -> u32 {
        self.per_sig.get(id).copied().unwrap_or(0)
    }

    /// Drop every pending update of signal `id`.
    #[inline]
    pub(crate) fn cancel(&mut self, id: usize) {
        if self.count_of(id) != 0 {
            self.retain(|(_, sid, _, _)| *sid != id);
        }
    }

    /// Index of the first pending update of signal `id`.
    #[inline]
    pub(crate) fn first_of(&self, id: usize) -> Option<usize> {
        if self.count_of(id) == 0 {
            return None;
        }
        let k = self.entries.iter().position(|(_, sid, _, _)| *sid == id);
        self.note_visits(k.map_or(self.entries.len(), |k| k + 1));
        k
    }

    /// Is an update of `id` to exactly `val` pending?
    pub(crate) fn pending_is(&self, id: usize, val: &Value) -> bool {
        if self.count_of(id) == 0 {
            return false;
        }
        let k = self
            .entries
            .iter()
            .position(|(_, sid, v, _)| *sid == id && v == val);
        self.note_visits(k.map_or(self.entries.len(), |k| k + 1));
        k.is_some()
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
        !self.entries.is_empty() && self.min_lb <= time
    }

    /// Record the exact earliest due time, found by a full scan.
    pub(crate) fn set_min(&mut self, t: u64) {
        self.min_lb = t;
        self.min_exact = true;
    }

    /// Earliest due time.
    pub(crate) fn next_time(&self) -> Option<u64> {
        if self.entries.is_empty() {
            None
        } else if self.min_exact {
            Some(self.min_lb)
        } else {
            self.note_visits(self.entries.len());
            self.entries.iter().map(|e| e.0).min()
        }
    }

    /// Count `n` entries examined by a scan.
    #[inline]
    pub(crate) fn note_visits(&self, n: usize) {
        self.visits.set(self.visits.get() + n as u64);
    }

    pub(crate) fn visits(&self) -> u64 {
        self.visits.get()
    }
}

impl Serialize for DelayedQueue {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.entries.serialize(s)
    }
}

impl<'de> Deserialize<'de> for DelayedQueue {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Vec::<DelayedEntry>::deserialize(d).map(Self::from_vec)
    }
}
