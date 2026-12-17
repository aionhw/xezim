//! Bump allocator for per-tick and per-block allocations.
//!
//! This module provides a simple arena allocator that allocates memory in a
//! contiguous buffer and resets it efficiently without deallocating individual
//! objects. This is ideal for short-lived allocations that are all freed at once
//! (e.g., at the end of a simulation tick).
//!
//! # Usage
//!
//! ```
//! use xezim::compiler::arena::Arena;
//!
//! // Create arena at start of tick
//! let mut arena = Arena::with_capacity(1024 * 1024);  // 1MB
//!
//! // Allocate objects
//! let val = arena.alloc(42_u64);
//! let vec = arena.alloc_vec::<u32>(100);
//!
//! // At end of tick: reset (no deallocation)
//! drop(vec);
//! let _ = val;
//! arena.reset();
//! ```

use std::cell::Cell;
use std::marker::PhantomData;
use std::mem::{MaybeUninit, align_of, size_of};
use std::ops::Deref;
use std::ptr::NonNull;

/// Minimum alignment for all allocations (matches mimalloc's alignment)
const MIN_ALIGN: usize = 16;

/// Arena allocator for bump-allocated objects.
///
/// All allocations are aligned to `MIN_ALIGN` bytes. The arena can be
/// reset in O(1) time, making it ideal for per-tick allocations.
pub struct Arena {
    buffer: NonNull<u8>,
    capacity: usize,
    /// Current offset into buffer
    offset: Cell<usize>,
}

// SAFETY: the raw allocation is owned by the arena. All typed references
// borrow the arena, and freeing its storage never runs their destructors.
unsafe impl Send for Arena {}

impl Arena {
    /// Create a new arena with the given initial capacity.
    pub fn with_capacity(capacity: usize) -> Self {
        let storage = Box::<[u8]>::new_uninit_slice(capacity);
        // A boxed slice, including an empty slice, has a non-null data pointer.
        let buffer = NonNull::new(Box::into_raw(storage).cast::<u8>()).expect("arena allocation");
        Self {
            buffer,
            capacity,
            offset: Cell::new(0),
        }
    }

    /// Create a new arena with default capacity (64KB).
    pub fn new() -> Self {
        Self::with_capacity(64 * 1024)
    }

    /// Reset the arena, allowing reuse of the allocated buffer.
    /// This is O(1). Values in the arena are discarded without running destructors.
    #[inline]
    pub fn reset(&mut self) {
        self.offset.set(0);
    }

    /// Get the current allocation offset.
    #[inline]
    pub fn offset(&self) -> usize {
        self.offset.get()
    }

    /// Get the capacity of the arena.
    #[inline]
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Allocate raw bytes with the given alignment.
    /// Returns None if there's not enough space.
    #[inline]
    fn alloc_raw(&self, size: usize, align: usize) -> Option<NonNull<u8>> {
        let align = align.max(MIN_ALIGN);
        let offset = self.offset.get();

        // Align the actual address, since the byte buffer may start at a
        // different alignment from the object it will hold.
        let padding = self
            .buffer
            .as_ptr()
            .wrapping_add(offset)
            .align_offset(align);
        let aligned_offset = offset.checked_add(padding)?;
        let end = aligned_offset.checked_add(size)?;
        if end > self.capacity {
            return None;
        }
        self.offset.set(end);
        // SAFETY: the aligned range lies inside the live allocation and
        // starts at or after the end of all previous allocations.
        Some(unsafe { self.buffer.add(aligned_offset) })
    }

    fn alloc_for<T>(&self, len: usize) -> NonNull<T> {
        let size = size_of::<T>()
            .checked_mul(len)
            .expect("arena allocation size overflow");
        if size == 0 {
            return NonNull::dangling();
        }
        self.alloc_raw(size, align_of::<T>())
            .expect("Arena allocation failed: out of space")
            .cast()
    }

    /// Allocate an object of type T.
    /// Returns a mutable reference to the allocated object.
    ///
    /// # Panics
    /// Panics if there's not enough space in the arena.
    #[inline]
    pub fn alloc<T>(&self, value: T) -> &mut T {
        let ptr = self.alloc_for::<T>(1).as_ptr();
        // SAFETY: the slot is aligned, exclusive, and initialized before
        // forming a reference to the value.
        unsafe {
            ptr.write(value);
            &mut *ptr
        }
    }

    /// Allocate a default-initialized object of type T.
    #[inline]
    pub fn alloc_default<T: Default>(&self) -> &mut T {
        let value = T::default();
        self.alloc(value)
    }

    /// Reserve a slice whose elements can be initialized with
    /// [`MaybeUninit::write`].
    #[inline]
    pub fn alloc_slice<T>(&self, len: usize) -> &mut [MaybeUninit<T>] {
        let ptr = self.alloc_for::<MaybeUninit<T>>(len);
        // SAFETY: the slots are disjoint and MaybeUninit permits uninitialized bytes.
        unsafe { std::slice::from_raw_parts_mut(ptr.as_ptr(), len) }
    }

    /// Allocate a slice and initialize with a value.
    #[inline]
    pub fn alloc_slice_init<T: Clone>(&self, len: usize, value: T) -> &mut [T] {
        let slice = self.alloc_slice::<T>(len);
        for item in slice.iter_mut() {
            item.write(value.clone());
        }
        // SAFETY: every slot has been initialized, and MaybeUninit has T's layout.
        unsafe { std::slice::from_raw_parts_mut(slice.as_mut_ptr().cast(), slice.len()) }
    }

    /// Allocate a Vec and return it wrapped in an ArenaVec.
    /// This allows storing the Vec in the arena while providing a convenient API.
    #[inline]
    pub fn alloc_vec<T>(&self, _capacity: usize) -> ArenaVec<'_, T> {
        ArenaVec {
            arena: self,
            _marker: PhantomData,
        }
    }
}

impl Drop for Arena {
    fn drop(&mut self) {
        let storage = std::ptr::slice_from_raw_parts_mut(
            self.buffer.as_ptr().cast::<MaybeUninit<u8>>(),
            self.capacity,
        );
        // SAFETY: this is the original boxed slice. Its allocation is still
        // live and no references into it can outlive the arena.
        unsafe { drop(Box::from_raw(storage)) };
    }
}

impl Default for Arena {
    fn default() -> Self {
        Self::new()
    }
}

/// A vector-like type that allocates its elements from an arena.
///
/// This is useful for building up collections during a tick that will
/// be discarded at the end.
pub struct ArenaVec<'a, T> {
    arena: &'a Arena,
    _marker: PhantomData<T>,
}

impl<'a, T> ArenaVec<'a, T> {
    /// Push a value onto the vector.
    #[inline]
    pub fn push(&self, value: T) -> &mut T {
        self.arena.alloc(value)
    }

    /// Allocate a slice of values.
    #[inline]
    pub fn alloc_slice(&self, len: usize) -> &mut [MaybeUninit<T>] {
        self.arena.alloc_slice(len)
    }
}

/// Guard that resets an arena when dropped.
///
/// Use this with RAII pattern to ensure arena is reset even on panic.
pub struct ArenaGuard<'a> {
    arena: &'a mut Arena,
    original_offset: usize,
}

impl<'a> ArenaGuard<'a> {
    pub fn new(arena: &'a mut Arena) -> Self {
        let original_offset = arena.offset();
        Self {
            arena,
            original_offset,
        }
    }
}

impl Deref for ArenaGuard<'_> {
    type Target = Arena;

    fn deref(&self) -> &Arena {
        self.arena
    }
}

impl<'a> Drop for ArenaGuard<'a> {
    fn drop(&mut self) {
        self.arena.offset.set(self.original_offset);
    }
}

/// RAII-based arena scope.
///
/// Creates an arena guard that resets the arena when dropped.
/// This is the recommended way to use arenas to ensure they're always reset.
#[macro_export]
macro_rules! arena_scope {
    ($arena:expr_2021) => {
        $crate::compiler::arena::ArenaGuard::new(&mut $arena)
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_arena_basic() {
        let arena = Arena::with_capacity(1024);

        let v1 = arena.alloc(42u32);
        assert_eq!(*v1, 42);

        let v2 = arena.alloc(100u64);
        assert_eq!(*v2, 100);

        *v1 = 99;
        assert_eq!(*v1, 99);
    }

    #[test]
    fn test_arena_reset() {
        let mut arena = Arena::with_capacity(1024);

        let _v1 = arena.alloc(42u32);
        assert_eq!(arena.offset(), 4); // u32 is 4 bytes

        arena.reset();
        assert_eq!(arena.offset(), 0);

        let v2 = arena.alloc(99u32);
        assert_eq!(*v2, 99);
    }

    #[test]
    fn test_arena_slice() {
        let arena = Arena::with_capacity(1024);

        let slice = arena.alloc_slice::<u32>(10);
        assert_eq!(slice.len(), 10);

        for (i, v) in slice.iter_mut().enumerate() {
            assert_eq!(*v.write(i as u32), i as u32);
        }
        assert_eq!(arena.alloc_slice_init(4, String::new()).len(), 4);
    }

    #[test]
    fn test_arena_guard() {
        let mut arena = Arena::with_capacity(1024);

        {
            let guard = ArenaGuard::new(&mut arena);
            let v = guard.alloc(42u32);
            assert_eq!(*v, 42);
            assert!(guard.offset() > 0);
        }

        // Guard has been dropped, arena should be reset
        assert_eq!(arena.offset(), 0);
    }

    #[test]
    fn high_alignment_and_empty_allocations() {
        #[repr(align(64))]
        struct Aligned(u8);

        let arena = Arena::with_capacity(1024);
        let first = arena.alloc(1_u8);
        let aligned = arena.alloc(Aligned(2));
        assert_eq!((aligned as *const Aligned as usize) % 64, 0);
        assert_eq!((*first, aligned.0), (1, 2));
        assert!(Arena::with_capacity(0).alloc_slice::<Aligned>(0).is_empty());
    }
}
