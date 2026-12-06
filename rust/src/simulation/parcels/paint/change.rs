// SPDX-License-Identifier: GPL-3.0-or-later

//! What a gesture gives: a list of texel changes, and the sparse set of texels a gesture has
//! already decided, so that each texel is decided once.

use super::raster::{CHUNK_TEXELS, ChunkKey, Texel, chunk_of};
use super::value::Paint;
use std::collections::BTreeMap;

/// One texel a gesture writes: its value before and after. A gesture lists a texel at most
/// once, and never one whose value it would not change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TexelChange {
    /// The texel.
    pub texel: Texel,
    /// Its value when the gesture was computed; undo writes it back.
    pub old: Paint,
    /// The value the gesture writes.
    pub new: Paint,
}

// 65,536 bits: one per texel of a chunk.
const WORDS: usize = (CHUNK_TEXELS as usize * CHUNK_TEXELS as usize) / 64;
type Bits = Box<[u64; WORDS]>;

/// A set of texels as a bit per texel in sparse chunks (8 KiB a chunk met). Cleared chunks are
/// kept for reuse, so a gesture after the first allocates only where it meets more chunks
/// than any before it.
#[derive(Clone, Debug, Default)]
pub struct TexelSet {
    chunks: BTreeMap<ChunkKey, Bits>,
    spare: Vec<Bits>,
}

// The texel's bit in its chunk: word and mask.
fn bit(t: Texel) -> (usize, u64) {
    let (x, y) = (t[0].rem_euclid(CHUNK_TEXELS), t[1].rem_euclid(CHUNK_TEXELS));
    let index = y as usize * CHUNK_TEXELS as usize + x as usize;
    (index / 64, 1 << (index % 64))
}

impl TexelSet {
    /// Adds `t`; whether it was new. `O(log C)` for `C` chunks met.
    pub fn insert(&mut self, t: Texel) -> bool {
        let (word, mask) = bit(t);
        let bits = match self.chunks.entry(chunk_of(t)) {
            std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::btree_map::Entry::Vacant(e) => {
                e.insert(self.spare.pop().unwrap_or_else(|| Box::new([0; WORDS])))
            }
        };
        let new = bits[word] & mask == 0;
        bits[word] |= mask;
        new
    }

    /// Whether `t` is in the set.
    pub fn contains(&self, t: Texel) -> bool {
        let (word, mask) = bit(t);
        self.chunks
            .get(&chunk_of(t))
            .is_some_and(|bits| bits[word] & mask != 0)
    }

    /// Empties the set and keeps its chunks' memory for the next use. `O(chunks x 8 KiB)`.
    pub fn clear(&mut self) {
        while let Some((_, mut bits)) = self.chunks.pop_first() {
            bits.fill(0);
            self.spare.push(bits);
        }
    }

    /// The chunks met so far, ascending.
    pub fn chunks(&self) -> impl Iterator<Item = ChunkKey> + '_ {
        self.chunks.keys().copied()
    }

    // (chunks held, chunks spare): for the tests of reuse
    #[cfg(test)]
    pub(super) fn held(&self) -> (usize, usize) {
        (self.chunks.len(), self.spare.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_set_holds_each_texel_once_and_keeps_its_memory() {
        let mut s = TexelSet::default();
        assert!(s.insert([0, 0]));
        assert!(!s.insert([0, 0]));
        assert!(s.insert([255, 255]));
        assert!(s.insert([256, 255]));
        assert!(s.insert([-1, 3]));
        assert!(s.contains([256, 255]) && !s.contains([257, 255]));
        assert_eq!(s.chunks().collect::<Vec<_>>(), [(-1, 0), (0, 0), (1, 0)]);
        s.clear();
        assert_eq!(s.held(), (0, 3));
        assert!(!s.contains([0, 0]));
        assert!(s.insert([0, 0]));
        assert_eq!(s.held(), (1, 2));
    }
}
