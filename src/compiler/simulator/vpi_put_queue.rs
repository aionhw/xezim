//! The delayed VPI write queue. The owner alone applies writes to HDL state.
//! Workers may inspect or cancel writes under the same lock used to claim
//! them for application.
use super::vpi_value::PendingPut;
use super::*;
use std::sync::MutexGuard;

pub(super) type VpiPutKey = (u64, u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct VpiScheduledEvent {
    pub(super) owner: u64,
    pub(super) key: VpiPutKey,
}

impl VpiScheduledEvent {
    pub(super) fn is_pending(self, owner: u64, queue: &VpiPutQueue) -> bool {
        self.owner == owner && queue.contains(self.key)
    }

    pub(super) fn time_or(self, owner: u64, queue: &VpiPutQueue, now: impl FnOnce() -> u64) -> u64 {
        if self.owner != owner {
            return now();
        }
        let state = queue.lock();
        if state.entries.contains_key(&self.key) {
            self.key.0
        } else {
            now()
        }
    }

    /// An expired event still belongs to its simulation, which can release
    /// its handle through the cancellation API.
    pub(super) fn cancel(self, owner: u64, queue: &VpiPutQueue) -> bool {
        if self.owner != owner {
            return false;
        }
        queue.cancel(self.key);
        true
    }
}

#[derive(Default)]
struct VpiPutState {
    entries: BTreeMap<VpiPutKey, PendingPut>,
    targets: BTreeSet<(vpi_value::PutTarget, VpiPutKey)>,
}

#[derive(Default)]
struct SharedVpiPuts {
    // Avoid taking the queue lock in the common scheduler path with no
    // delayed VPI puts. All updates to the flag happen under the state lock.
    has_entries: AtomicBool,
    state: Mutex<VpiPutState>,
}

#[derive(Clone, Default)]
pub(super) struct VpiPutQueue(Arc<SharedVpiPuts>);

impl VpiPutQueue {
    fn lock(&self) -> MutexGuard<'_, VpiPutState> {
        self.0.state.lock().unwrap_or_else(|err| err.into_inner())
    }

    #[inline]
    pub(super) fn is_empty(&self) -> bool {
        !self.0.has_entries.load(Ordering::Relaxed)
    }

    #[inline]
    pub(super) fn next_time(&self) -> Option<u64> {
        if self.is_empty() {
            return None;
        }
        self.lock().entries.first_key_value().map(|(key, _)| key.0)
    }

    pub(super) fn contains(&self, key: VpiPutKey) -> bool {
        self.lock().entries.contains_key(&key)
    }

    pub(super) fn insert(&self, key: VpiPutKey, put: PendingPut, replace_from: Option<u64>) {
        let mut state = self.lock();
        let VpiPutState { entries, targets } = &mut *state;
        if let Some(tick) = replace_from {
            let range = (put.target, (tick, 0))..=(put.target, (u64::MAX, u64::MAX));
            for (_, replaced) in targets.extract_if(range, |_| true) {
                entries.remove(&replaced);
            }
        }
        targets.insert((put.target, key));
        entries.insert(key, put);
        self.0.has_entries.store(true, Ordering::Relaxed);
    }

    pub(super) fn cancel(&self, key: VpiPutKey) -> bool {
        let mut state = self.lock();
        let Some(put) = state.entries.remove(&key) else {
            return false;
        };
        state.targets.remove(&(put.target, key));
        self.0
            .has_entries
            .store(!state.entries.is_empty(), Ordering::Relaxed);
        true
    }

    /// Claim a due write and remove it from both indexes before running any
    /// effects. A cancellation can win before this point.
    pub(super) fn pop_due(
        &self,
        now: u64,
        batch_tick: Option<u64>,
    ) -> Option<(VpiPutKey, PendingPut)> {
        if self.is_empty() {
            return None;
        }
        let mut state = self.lock();
        let (key, put) = state.entries.first_key_value()?;
        if key.0 > now
            || batch_tick.is_some_and(|tick| key.0 != tick || !put.batch_with_zero_delay_puts)
        {
            return None;
        }
        let (key, put) = state.entries.pop_first()?;
        state.targets.remove(&(put.target, key));
        self.0
            .has_entries
            .store(!state.entries.is_empty(), Ordering::Relaxed);
        Some((key, put))
    }

    /// Keep the queue shared with existing callbacks across a checkpoint
    /// restore. The decoded queue has its indexes rebuilt.
    pub(super) fn restore_from(&self, decoded: &Self, publish_time: impl FnOnce()) {
        if Arc::ptr_eq(&self.0, &decoded.0) {
            publish_time();
            return;
        }
        let replacement = {
            let mut state = decoded.lock();
            decoded.0.has_entries.store(false, Ordering::Relaxed);
            std::mem::take(&mut *state)
        };
        let mut state = self.lock();
        *state = replacement;
        publish_time();
        self.0
            .has_entries
            .store(!state.entries.is_empty(), Ordering::Relaxed);
    }
}

// Preserve the checkpoint representation of the pending-write map. The
// target index and the empty flag are derived state.
impl serde::Serialize for VpiPutQueue {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serde::Serialize::serialize(&self.lock().entries, serializer)
    }
}

impl<'de> serde::Deserialize<'de> for VpiPutQueue {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let entries: BTreeMap<VpiPutKey, PendingPut> =
            serde::Deserialize::deserialize(deserializer)?;
        let targets = entries
            .iter()
            .map(|(&key, put)| (put.target, key))
            .collect();
        Ok(Self(Arc::new(SharedVpiPuts {
            has_entries: AtomicBool::new(!entries.is_empty()),
            state: Mutex::new(VpiPutState { entries, targets }),
        })))
    }
}
