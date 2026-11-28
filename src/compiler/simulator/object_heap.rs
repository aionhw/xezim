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
}

impl Default for ObjectHeap {
    fn default() -> Self {
        Self {
            pages: Vec::new(),
            len: 0,
            empty: None,
        }
    }
}

impl ObjectHeap {
    #[inline]
    pub(super) fn len(&self) -> usize {
        self.len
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

    pub(super) fn push(&mut self, slot: Slot) {
        if self.len % PAGE == 0 {
            self.pages.push(None);
        }
        // An empty slot needs no page.
        if slot.is_some() {
            Self::page_mut(&mut self.pages[self.len / PAGE])[self.len % PAGE] = slot;
        }
        self.len += 1;
    }

    /// Every slot in handle order, the empty ones included.
    pub(super) fn iter(&self) -> impl ExactSizeIterator<Item = &Slot> + Clone {
        (0..self.len).map(move |handle| match &self.pages[handle / PAGE] {
            Some(page) => &page[handle % PAGE],
            None => &self.empty,
        })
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
        Ok(heap)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object(name: &str) -> Slot {
        Some(Box::new(ClassInstance {
            class_name: name.into(),
            properties: Default::default(),
            type_bindings: Default::default(),
            spec: None,
            creation_scope: String::new(),
        }))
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
}
