// SPDX-License-Identifier: GPL-3.0-or-later

//! The map kind a cell store keeps its entries in (`ROAD-68` open question 32): the live
//! store's plain hash maps. The persistent kind of the road tool view's copy went with the copy
//! (`PARCEL-12` round Z2b2); the store stays generic over [`CellMaps`] until it goes whole.

use super::GridFrame;
use std::fmt::Debug;
use std::hash::Hash;

type Hasher = foldhash::fast::FixedState;

/// One keyed map of a cell store.
pub(crate) trait StoreMap<K, V>: Clone + Debug + Default + Send + Sync {
    /// The entry at `key`.
    fn get(&self, key: &K) -> Option<&V>;
    /// The entry at `key` for a write when `changes` says the write changes it.
    fn get_mut_if(&mut self, key: &K, changes: impl FnOnce(&V) -> bool) -> Option<&mut V>;
    /// The entry at `key`, inserting the default first.
    fn entry_or_default(&mut self, key: K) -> &mut V
    where
        V: Default;
    /// Sets the entry at `key`.
    fn insert(&mut self, key: K, value: V);
    /// Whether an entry exists at `key`.
    fn contains_key(&self, key: &K) -> bool;
    /// Removes every entry.
    fn clear(&mut self);
    /// Every entry, in the map's own order (callers that publish sort).
    fn iter<'a>(&'a self) -> impl Iterator<Item = (&'a K, &'a V)>
    where
        K: 'a,
        V: 'a;
}

/// The grid frames of a cell store, in id order (id = index + 1); append-only between clears.
pub(crate) trait FrameList: Clone + Debug + Default + Send + Sync {
    /// The number of registered frames.
    fn len(&self) -> usize;
    /// The frame at `index`.
    fn get(&self, index: usize) -> Option<GridFrame>;
    /// Appends a frame.
    fn push(&mut self, frame: GridFrame);
    /// Removes every frame.
    fn clear(&mut self);
    /// Every frame in id order.
    fn iter(&self) -> impl Iterator<Item = GridFrame>;
}

/// A cell store's map kind.
pub(crate) trait CellMaps: Clone + Debug + Default + Send + Sync + 'static {
    /// The keyed map of this kind.
    type Map<K: Clone + Debug + Eq + Hash + Send + Sync, V: Clone + Debug + Send + Sync>: StoreMap<K, V>;
    /// The frame list of this kind.
    type Frames: FrameList;
}

/// The live store's kind: plain hash maps on the fixed hasher and a vector of frames.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct LiveMaps;

impl CellMaps for LiveMaps {
    type Map<K: Clone + Debug + Eq + Hash + Send + Sync, V: Clone + Debug + Send + Sync> =
        std::collections::HashMap<K, V, Hasher>;
    type Frames = Vec<GridFrame>;
}

impl<K, V> StoreMap<K, V> for std::collections::HashMap<K, V, Hasher>
where
    K: Clone + Debug + Eq + Hash + Send + Sync,
    V: Clone + Debug + Send + Sync,
{
    #[inline]
    fn get(&self, key: &K) -> Option<&V> {
        std::collections::HashMap::get(self, key)
    }

    #[inline]
    fn get_mut_if(&mut self, key: &K, changes: impl FnOnce(&V) -> bool) -> Option<&mut V> {
        std::collections::HashMap::get_mut(self, key).filter(|value| changes(value))
    }

    #[inline]
    fn entry_or_default(&mut self, key: K) -> &mut V
    where
        V: Default,
    {
        self.entry(key).or_default()
    }

    #[inline]
    fn insert(&mut self, key: K, value: V) {
        std::collections::HashMap::insert(self, key, value);
    }

    #[inline]
    fn contains_key(&self, key: &K) -> bool {
        std::collections::HashMap::contains_key(self, key)
    }

    #[inline]
    fn clear(&mut self) {
        std::collections::HashMap::clear(self);
    }

    #[inline]
    fn iter<'a>(&'a self) -> impl Iterator<Item = (&'a K, &'a V)>
    where
        K: 'a,
        V: 'a,
    {
        std::collections::HashMap::iter(self)
    }
}

impl FrameList for Vec<GridFrame> {
    #[inline]
    fn len(&self) -> usize {
        Vec::len(self)
    }

    #[inline]
    fn get(&self, index: usize) -> Option<GridFrame> {
        self.as_slice().get(index).copied()
    }

    #[inline]
    fn push(&mut self, frame: GridFrame) {
        Vec::push(self, frame);
    }

    #[inline]
    fn clear(&mut self) {
        Vec::clear(self);
    }

    #[inline]
    fn iter(&self) -> impl Iterator<Item = GridFrame> {
        self.as_slice().iter().copied()
    }
}
