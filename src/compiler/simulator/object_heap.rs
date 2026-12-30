//! The class-object table (§8.7). A handle is an index that is never reused,
//! so a long run allocates far more indexes than it has live objects. Slots
//! are kept in fixed pages and a page whose objects were all reclaimed is
//! dropped, so the table costs memory for the pages that hold live objects,
//! not for every object ever allocated.
use super::class_state::ClassInstance;

type Slot = Option<Box<ClassInstance>>;

/// Slots per page: 8 KiB of slots, dropped as a unit.
const PAGE: usize = 1024;

pub(super) struct ObjectHeap {
    /// `None`: every slot of the page is empty.
    pages: Vec<Option<Box<[Slot; PAGE]>>>,
    len: usize,
    /// What a read of a dropped page's slot refers to. Never written.
    empty: Slot,
    /// Recycled handle indexes (LIFO). A handle is pushed here when its
    /// object is released by the class-heap sweep; the next allocation
    /// reuses it, so `len` stays bounded by the peak live-object count
    /// instead of growing with every object ever allocated.
    free: Vec<usize>,
    /// Monotonic count of objects allocated since the heap was created. Unlike
    /// `len`, this advances even when a recycled `free`-list handle is reused,
    /// so GC-trigger accounting can see allocations that leave `len` unchanged.
    allocs: u64,
}

impl Default for ObjectHeap {
    fn default() -> Self {
        Self {
            pages: Vec::new(),
            len: 0,
            empty: None,
            free: Vec::new(),
            allocs: 0,
        }
    }
}

impl ObjectHeap {
    #[inline]
    pub(super) fn len(&self) -> usize {
        self.len
    }

    /// Total number of objects allocated (including ones since recycled).
    /// A monotonic counter, so it is independent of the free-list reuse that
    /// leaves `len` unchanged.
    #[inline]
    pub(super) fn allocs(&self) -> u64 {
        self.allocs
    }

    #[inline]
    pub(super) fn get(&self, handle: usize) -> Option<&Slot> {
        if handle >= self.len {
            return None;
        }
        Some(match &self.pages[handle / PAGE] {
            Some(page) => &page[handle % PAGE],
            None => &self.empty,
        })
    }

    #[inline]
    pub(super) fn get_mut(&mut self, handle: usize) -> Option<&mut Slot> {
        if handle >= self.len {
            return None;
        }
        Some(&mut Self::page_mut(&mut self.pages[handle / PAGE])[handle % PAGE])
    }

    fn page_mut(page: &mut Option<Box<[Slot; PAGE]>>) -> &mut [Slot; PAGE] {
        page.get_or_insert_with(|| Box::new(std::array::from_fn(|_| None)))
    }

    /// Reserve the next handle without placing an object yet. Reuses a
    /// recycled handle from the free-list when one is available, else grows
    /// `len`. Callers that register handle-keyed state before the object
    /// streams in use this up front, then `place` the object at the end.
    pub(super) fn reserve(&mut self) -> usize {
        match self.free.pop() {
            Some(handle) => handle,
            None => {
                let handle = self.len;
                if self.len % PAGE == 0 {
                    self.pages.push(None);
                }
                self.len += 1;
                handle
            }
        }
    }

    /// Write `slot` into a handle previously returned by `reserve()` (or any
    /// in-range empty handle). Materializes the containing page on demand.
    pub(super) fn place(&mut self, handle: usize, slot: Slot) {
        debug_assert!(handle < self.len || handle == self.len);
        if handle >= self.len {
            self.len = handle + 1;
        }
        while self.pages.len() <= handle / PAGE {
            self.pages.push(None);
        }
        if slot.is_some() {
            self.allocs += 1;
            Self::page_mut(&mut self.pages[handle / PAGE])[handle % PAGE] = slot;
        }
    }

    /// Append `slot` and return its handle. Equivalent to `reserve` + `place`;
    /// prefer this when nothing is registered between the two.
    pub(super) fn push(&mut self, slot: Slot) -> usize {
        let handle = self.reserve();
        self.place(handle, slot);
        handle
    }

    /// Every slot in handle order, the empty ones included.
    pub(super) fn iter(&self) -> impl ExactSizeIterator<Item = &Slot> + Clone {
        (0..self.len).map(move |handle| match &self.pages[handle / PAGE] {
            Some(page) => &page[handle % PAGE],
            None => &self.empty,
        })
    }

    /// Handles dropped by the sweep are returned here so the next allocation
    /// reuses them instead of growing `len`. A pushed handle is always empty.
    pub(super) fn reclaim(&mut self, handle: usize) {
        debug_assert!(handle < self.len);
        debug_assert!(self.get(handle).is_some_and(Option::is_none));
        self.free.push(handle);
    }

    /// How many handles were recycled into the free-list.
    #[cfg(test)]
    pub(super) fn free_len(&self) -> usize {
        self.free.len()
    }

    /// Drop the pages of `handles` that hold no object any more. Call after
    /// emptying those slots.
    pub(super) fn release_empty_pages(&mut self, handles: &[usize]) {
        let mut last = usize::MAX;
        for &handle in handles {
            let index = handle / PAGE;
            if index == last || index >= self.pages.len() {
                continue;
            }
            last = index;
            // The page still being filled stays: the next allocation is there.
            if index == self.len / PAGE {
                continue;
            }
            if self.pages[index]
                .as_ref()
                .is_some_and(|page| page.iter().all(Option::is_none))
            {
                self.pages[index] = None;
            }
        }
    }

    #[cfg(test)]
    pub(super) fn resident_pages(&self) -> usize {
        self.pages.iter().flatten().count()
    }
}

impl std::ops::Index<usize> for ObjectHeap {
    type Output = Slot;

    #[inline]
    fn index(&self, handle: usize) -> &Slot {
        self.get(handle).expect("class handle in range")
    }
}

impl std::ops::IndexMut<usize> for ObjectHeap {
    #[inline]
    fn index_mut(&mut self, handle: usize) -> &mut Slot {
        self.get_mut(handle).expect("class handle in range")
    }
}

// The checkpoint layout stays that of the `Vec` of slots this replaced.
impl serde::Serialize for ObjectHeap {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.iter())
    }
}

impl<'de> serde::Deserialize<'de> for ObjectHeap {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let slots = Vec::<Slot>::deserialize(deserializer)?;
        let mut heap = Self::default();
        for slot in slots {
            heap.push(slot);
        }
        // Rebuild the free-list from the empty slots. The wire format is the
        // unchanged sequence of slots, so this stays backward compatible.
        // Skip handle 0: it is the null sentinel and never recycled.
        for handle in 1..heap.len {
            if heap[handle].is_none() {
                heap.free.push(handle);
            }
        }
        Ok(heap)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object(name: &str) -> Slot {
        Some(Box::new(ClassInstance::shell(name, String::new())))
    }

    #[test]
    fn pages_of_reclaimed_objects_are_dropped_and_handles_stay_unique() {
        let mut heap = ObjectHeap::default();
        heap.push(None);
        for i in 1..PAGE * 3 + 5 {
            heap.push(object(&format!("c{i}")));
        }
        assert_eq!(heap.len(), PAGE * 3 + 5);
        assert_eq!(heap.resident_pages(), 4);
        // Empty all of page 1 and part of page 2.
        let dead: Vec<usize> = (PAGE..PAGE * 2 + 10).collect();
        for &handle in &dead {
            heap[handle] = None;
        }
        heap.release_empty_pages(&dead);
        assert_eq!(heap.resident_pages(), 3);
        assert!(heap.get(PAGE + 3).is_some_and(Option::is_none));
        assert!(heap[PAGE * 2 + 10].as_ref().is_some_and(|o| o.class_name == format!("c{}", PAGE * 2 + 10)));
        assert!(heap.get(heap.len()).is_none());
        assert_eq!(heap.iter().len(), heap.len());
        assert_eq!(heap.iter().filter(|slot| slot.is_some()).count(), PAGE * 2 - 10 + 5 - 1);
        // The page being filled is kept even when empty, and a new object
        // takes the next handle.
        let tail: Vec<usize> = (PAGE * 3..heap.len()).collect();
        for &handle in &tail {
            heap[handle] = None;
        }
        heap.release_empty_pages(&tail);
        assert_eq!(heap.resident_pages(), 3);
        heap.push(object("next"));
        assert_eq!(heap.len(), PAGE * 3 + 6);
        // A write to a dropped page brings it back.
        *heap.get_mut(PAGE + 1).unwrap() = object("again");
        assert_eq!(heap.resident_pages(), 4);
    }

    #[test]
    fn serialized_form_is_the_sequence_of_slots() {
        let mut heap = ObjectHeap::default();
        let mut plain: Vec<Slot> = Vec::new();
        for i in 0..PAGE + 7 {
            let slot = if i % 3 == 0 { None } else { object(&format!("c{i}")) };
            plain.push(slot.clone());
            heap.push(slot);
        }
        let dead: Vec<usize> = (0..PAGE).collect();
        for &handle in &dead {
            heap[handle] = None;
            plain[handle] = None;
        }
        heap.release_empty_pages(&dead);
        let config = xezim_core::xez_bincode_config();
        let bytes = bincode::serde::encode_to_vec(&heap, config).unwrap();
        assert_eq!(bytes, bincode::serde::encode_to_vec(&plain, config).unwrap());
        let (back, _): (ObjectHeap, usize) =
            bincode::serde::decode_from_slice(&bytes, config).unwrap();
        assert_eq!(back.len(), heap.len());
        assert_eq!(back.resident_pages(), 1);
        assert_eq!(
            bincode::serde::encode_to_vec(&back, config).unwrap(),
            bytes
        );
    }

    #[test]
    fn handle_low_watermark_recycles_handles_and_bounds_len() {
        let mut heap = ObjectHeap::default();
        heap.push(None); // handle 0 = null sentinel, never recycled.
        // Allocate a handful of objects.
        let first: Vec<usize> = (0..8).map(|_| heap.push(object("a"))).collect();
        assert_eq!(first, (1..=8).collect::<Vec<_>>());
        assert_eq!(heap.len(), 9);
        // Sweep some (simulate a dead_list pass), recycling the handles.
        for &h in &[first[1], first[3], first[6]] {
            assert!(heap.get_mut(h).and_then(Option::take).is_some());
            heap.reclaim(h);
        }
        assert_eq!(heap.free_len(), 3);
        assert_eq!(heap.len(), 9); // len does not retreat; free-list holds the gap.
        // Reuse respects the sentinel: handle 0 is never handed out.
        let recycled: Vec<usize> = (0..3).map(|_| heap.push(object("b"))).collect();
        assert_eq!(recycled, vec![first[6], first[3], first[1]]); // LIFO pop.
        assert_eq!(heap.len(), 9);
        // The recycled slots hold the new objects at their old index.
        assert!(heap[first[6]].as_ref().is_some_and(|o| o.class_name == "b"));
        assert_eq!(heap.iter().filter(|s| s.is_some()).count(), 8 + 3 - 3);
        // Exhausting the free-list grows len again from the watermark.
        heap.push(object("c"));
        assert_eq!(heap.len(), 10);
    }

    #[test]
    fn reserve_place_streams_state_between_reservation_and_placement() {
        let mut heap = ObjectHeap::default();
        heap.push(None);
        let h = heap.reserve();
        assert_eq!(h, 1);
        assert_eq!(heap.len(), 2);
        // The reserved slot is empty until placed.
        assert!(heap.get(h).is_some_and(Option::is_none));
        heap.place(h, object("streamed"));
        assert!(heap[h].as_ref().is_some_and(|o| o.class_name == "streamed"));
        // reclaim + reserve reuse keeps place/read consistent.
        assert!(heap.get_mut(h).and_then(Option::take).is_some());
        heap.reclaim(h);
        let h2 = heap.reserve();
        assert_eq!(h2, h);
        heap.place(h2, object("again"));
        assert!(heap[h2].as_ref().is_some_and(|o| o.class_name == "again"));
    }
}
