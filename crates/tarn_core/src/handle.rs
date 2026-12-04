//! Typed generational handles.
//!
//! Tarn refers to long-lived objects (textures, meshes, materials, pipelines) by
//! small `Copy` handles instead of references or reference-counted pointers. A
//! [`Handle<T>`] is two numbers: a slot index and a generation. The [`Pool<T>`]
//! that issued it owns the object.
//!
//! # Why generations
//!
//! When an object is removed its slot is reused for the next insertion, but the
//! slot's generation is bumped first. A handle to the removed object still points
//! at the slot, but its generation no longer matches, so looking it up returns
//! `None` instead of silently returning the wrong object.
//!
//! ```
//! use tarn_core::handle::Pool;
//!
//! let mut pool = Pool::new();
//! let first = pool.insert("first");
//! assert_eq!(pool.get(first), Some(&"first"));
//!
//! pool.remove(first);
//! let second = pool.insert("second"); // reuses the slot
//!
//! assert_eq!(pool.get(first), None);  // the stale handle is detected
//! assert_eq!(pool.get(second), Some(&"second"));
//! ```

use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;

/// A reference to an object stored in a [`Pool<T>`].
///
/// Handles are `Copy`, 8 bytes, and typed: a `Handle<Texture>` cannot be passed
/// where a `Handle<Mesh>` is expected. A handle does not keep its object alive.
pub struct Handle<T> {
    index: u32,
    generation: u32,
    marker: PhantomData<fn() -> T>,
}

impl<T> Handle<T> {
    /// The slot index. Stable for the life of the object and dense enough to use
    /// as an index into side tables (for example a GPU-side array).
    pub fn index(self) -> u32 {
        self.index
    }

    /// The generation of the slot when this handle was issued.
    pub fn generation(self) -> u32 {
        self.generation
    }
}

// Implemented by hand so that `T` itself needs no bounds.
impl<T> Clone for Handle<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Handle<T> {}
impl<T> PartialEq for Handle<T> {
    fn eq(&self, other: &Self) -> bool {
        self.index == other.index && self.generation == other.generation
    }
}
impl<T> Eq for Handle<T> {}
impl<T> Hash for Handle<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.index.hash(state);
        self.generation.hash(state);
    }
}
impl<T> fmt::Debug for Handle<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Handle({}v{})", self.index, self.generation)
    }
}

struct Slot<T> {
    generation: u32,
    value: Option<T>,
}

/// Owns objects of type `T` and hands out [`Handle<T>`]s to them.
///
/// Insertion, lookup and removal are all constant time. See the
/// [module documentation](self) for how stale handles are detected.
pub struct Pool<T> {
    slots: Vec<Slot<T>>,
    free: Vec<u32>,
    len: usize,
}

impl<T> Default for Pool<T> {
    fn default() -> Self {
        Self {
            slots: Vec::new(),
            free: Vec::new(),
            len: 0,
        }
    }
}

impl<T> Pool<T> {
    /// Creates an empty pool.
    pub fn new() -> Self {
        Self::default()
    }

    /// Stores `value` and returns a handle to it.
    pub fn insert(&mut self, value: T) -> Handle<T> {
        self.len += 1;
        if let Some(index) = self.free.pop() {
            let slot = &mut self.slots[index as usize];
            slot.value = Some(value);
            Handle {
                index,
                generation: slot.generation,
                marker: PhantomData,
            }
        } else {
            let index = u32::try_from(self.slots.len()).expect("pool exceeded u32::MAX slots");
            self.slots.push(Slot {
                generation: 0,
                value: Some(value),
            });
            Handle {
                index,
                generation: 0,
                marker: PhantomData,
            }
        }
    }

    /// Returns the object, or `None` if the handle is stale or from another pool.
    pub fn get(&self, handle: Handle<T>) -> Option<&T> {
        self.slots
            .get(handle.index as usize)
            .filter(|slot| slot.generation == handle.generation)
            .and_then(|slot| slot.value.as_ref())
    }

    /// Returns the object mutably, or `None` if the handle is stale.
    pub fn get_mut(&mut self, handle: Handle<T>) -> Option<&mut T> {
        self.slots
            .get_mut(handle.index as usize)
            .filter(|slot| slot.generation == handle.generation)
            .and_then(|slot| slot.value.as_mut())
    }

    /// Whether the handle still refers to a live object.
    pub fn contains(&self, handle: Handle<T>) -> bool {
        self.get(handle).is_some()
    }

    /// Removes the object and returns it. All handles to it become stale.
    /// Returns `None` if the handle was already stale.
    pub fn remove(&mut self, handle: Handle<T>) -> Option<T> {
        let slot = self.slots.get_mut(handle.index as usize)?;
        if slot.generation != handle.generation {
            return None;
        }
        let value = slot.value.take()?;
        slot.generation = slot.generation.wrapping_add(1);
        self.free.push(handle.index);
        self.len -= 1;
        Some(value)
    }

    /// The number of live objects.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether the pool holds no objects.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Iterates over all live objects with their handles, in slot order.
    pub fn iter(&self) -> impl Iterator<Item = (Handle<T>, &T)> {
        self.slots.iter().enumerate().filter_map(|(index, slot)| {
            let value = slot.value.as_ref()?;
            let handle = Handle {
                index: index as u32,
                generation: slot.generation,
                marker: PhantomData,
            };
            Some((handle, value))
        })
    }
}

impl<T> fmt::Debug for Pool<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pool")
            .field("len", &self.len)
            .field("slots", &self.slots.len())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_get_remove() {
        let mut pool = Pool::new();
        let a = pool.insert(10);
        let b = pool.insert(20);
        assert_eq!(pool.len(), 2);
        assert_eq!(pool.get(a), Some(&10));
        assert_eq!(pool.get(b), Some(&20));

        *pool.get_mut(a).unwrap() += 1;
        assert_eq!(pool.remove(a), Some(11));
        assert_eq!(pool.remove(a), None, "double remove is a no-op");
        assert_eq!(pool.len(), 1);
        assert!(!pool.contains(a));
        assert!(pool.contains(b));
    }

    #[test]
    fn stale_handles_are_detected_after_slot_reuse() {
        let mut pool = Pool::new();
        let old = pool.insert("old");
        pool.remove(old);
        let new = pool.insert("new");

        assert_eq!(old.index(), new.index(), "the slot is reused");
        assert_ne!(old, new);
        assert_eq!(pool.get(old), None);
        assert_eq!(pool.get(new), Some(&"new"));
    }

    #[test]
    fn iter_visits_only_live_objects() {
        let mut pool = Pool::new();
        let a = pool.insert('a');
        let b = pool.insert('b');
        let c = pool.insert('c');
        pool.remove(b);

        let seen: Vec<_> = pool.iter().collect();
        assert_eq!(seen, [(a, &'a'), (c, &'c')]);
        assert!(!pool.is_empty());
    }

    #[test]
    fn handles_are_small_and_bound_free() {
        struct NotCloneOrDebug;
        let mut pool = Pool::new();
        let handle = pool.insert(NotCloneOrDebug);
        let copy = handle;
        assert_eq!(handle, copy);
        assert_eq!(format!("{handle:?}"), "Handle(0v0)");
        assert_eq!(size_of::<Handle<NotCloneOrDebug>>(), 8);
    }
}
