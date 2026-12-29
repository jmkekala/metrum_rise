// SPDX-License-Identifier: GPL-3.0-or-later

//! Owners of supply's rows for free land of the parcel system (`PARCEL-08` round G2,
//! `docs/parcels.md` section 19.11, risk 2).
//!
//! A zoning lot's owner is the live building count plus its storage index. A free parcel has no
//! storage index: it is a preview, cut again whenever its block changes. So each free parcel key
//! the book holds once gets a slot of its own, kept while the key stands; a key that goes lets
//! its slot go, and a new key takes the least slot let go, or the next one. Its owner is the
//! building count, plus the zoning lots, plus its slot. A slot whose key or land use changed is
//! logged (`IndexChangeLog`), so the prepared site rows regenerate those owners alone, as they
//! regenerate a lot whose occupancy changed; the slots of unchanged parcels keep their rows.
//!
//! **Bound.** A sync with the book unchanged (its free revision) is `O(1)`. Otherwise one walk of
//! the painted blocks against the keys last read, `O(B + P)` compares of `u64`s for `B` painted
//! blocks and `P` free parcels, and `O(log P)` a key that came or went. With nothing painted:
//! `O(1)`.
//!
//! **Saved** (round S1, `docs/parcels.md` section 19.6). A slot depends on the order in which
//! keys came and went, which a load cannot read from the book, and the prepared rows are sorted
//! by owner: so the save keeps every held slot with its key and land use, and the slot count
//! ([`SavedParcelOwners`]). A load puts them back with no block read
//! ([`ParcelOwners::restore`]); its first sync then lets go every slot whose key and land use
//! the book no longer holds, as the running game's next sync does from its blocks. The warm
//! preparation at a load does not sync ([`ParcelOwners::hold`]): the running game syncs at its
//! next planning preparation, and a sync at the load's moment as well could give a key that came
//! and went between the two a slot the running game never gave. The rows, the revision and its
//! log are derived and made whole at the load's first preparation, as after a load today.

use crate::simulation::core::change_log::IndexChangeLog;
use crate::simulation::parcels::book::ParcelBook;
use crate::simulation::parcels::land_use::LandUse;
use std::collections::{BTreeMap, BTreeSet};

/// The slots of the free parcel keys as a save keeps them (module documentation).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SavedParcelOwners {
    /// How many slots there are, those let go included: the size of the owner block.
    pub len: usize,
    /// Every held slot with its free parcel key and land use, by ascending slot.
    pub held: Vec<(usize, u64, LandUse)>,
}

/// The slots of the free parcel keys, with the log of the slots that changed.
#[derive(Default)]
pub struct ParcelOwners {
    // each held key's slot
    slots: BTreeMap<u64, usize>,
    // each slot's key and land use; `None` for a slot let go
    keys: Vec<Option<(u64, LandUse)>>,
    // the slots let go, taken again least first
    spare: BTreeSet<usize>,
    // per painted block, its free keys and their land uses as last read
    blocks: BTreeMap<u64, Vec<(u64, Option<LandUse>)>>,
    // the book's free revision last read
    read: Option<u64>,
    revision: u64,
    changes: IndexChangeLog,
    // Set by a load that put slots back (`restore`): no block was read, so the next sync lets go
    // the slots whose key and land use the book does not hold, which `blocks` would have named.
    restored: bool,
    // Set while a load's warm preparation runs: no sync (module documentation).
    held: bool,
}

impl ParcelOwners {
    /// The held slots and the slot count, for the save. `O(S)` for the `S` slots.
    pub fn saved(&self) -> SavedParcelOwners {
        SavedParcelOwners {
            len: self.keys.len(),
            held: (self.keys.iter().enumerate())
                .filter_map(|(slot, key)| key.map(|(key, land_use)| (slot, key, land_use)))
                .collect(),
        }
    }

    /// The slots a save kept, put back in a fresh table: each held slot its key and land use,
    /// the others let go. The caller checked that every slot lies below `len` and every key is
    /// held once. No block is read until the next sync. `O(S log S)`.
    pub fn restore(saved: &SavedParcelOwners) -> Self {
        let mut owners = ParcelOwners {
            keys: vec![None; saved.len],
            ..ParcelOwners::default()
        };
        for &(slot, key, land_use) in &saved.held {
            owners.keys[slot] = Some((key, land_use));
            owners.slots.insert(key, slot);
        }
        owners.spare = (0..saved.len)
            .filter(|&slot| owners.keys[slot].is_none())
            .collect();
        owners.restored = !saved.held.is_empty();
        owners
    }

    /// Holds or lets go of the syncs: held during a load's warm preparation (module
    /// documentation). `O(1)`.
    pub fn hold(&mut self, held: bool) {
        self.held = held;
    }

    /// Reads the book's free parcels again when they changed (module documentation): keys gone
    /// let their slots go, new keys take slots, ascending by key; every slot whose key or land
    /// use changed is logged under a new revision. Without a book, or while held, the slots stay
    /// as they are.
    pub fn sync(&mut self, book: Option<&ParcelBook>) {
        let Some(book) = book.filter(|_| !self.held) else {
            return;
        };
        let revision = book.free_revision();
        if self.read == Some(revision) {
            return;
        }
        self.read = Some(revision);
        if book.painted_block_count() == 0 && self.blocks.is_empty() && !self.restored {
            return;
        }
        let mut gone = Vec::new();
        let mut came = Vec::new();
        let mut now: BTreeMap<u64, Vec<(u64, Option<LandUse>)>> = BTreeMap::new();
        for (block, entry) in book.painted_blocks() {
            let free = entry.cut.free as usize;
            let held = (entry.keys.iter().zip(&entry.cut.land_use[..free]))
                .filter(|(key, _)| book.free_parcel(**key).is_some())
                .map(|(&key, &zoned)| (key, zoned));
            let old = self.blocks.remove(&block);
            match old {
                Some(old) if old.iter().copied().eq(held.clone()) => {
                    now.insert(block, old);
                }
                old => {
                    let held: Vec<_> = held.collect();
                    if let Some(old) = old {
                        gone.extend(old.into_iter().filter(|o| !held.contains(o)));
                    }
                    came.extend(held.iter().copied());
                    now.insert(block, held);
                }
            }
        }
        // blocks no longer painted
        for (_, old) in std::mem::take(&mut self.blocks) {
            gone.extend(old);
        }
        self.blocks = now;
        if std::mem::take(&mut self.restored) {
            // A load's first sync read every block as new, so `came` holds every key and land
            // use the book holds: every slot whose own is not among them goes, as the running
            // game's blocks would have named it. `O(P log P)`, once.
            let mut held: Vec<(u64, LandUse)> = (came.iter())
                .filter_map(|&(key, zoned)| zoned.map(|u| (key, u)))
                .collect();
            held.sort_unstable();
            for &(key, land_use) in self.keys.iter().flatten() {
                if held.binary_search(&(key, land_use)).is_err() {
                    gone.push((key, Some(land_use)));
                }
            }
        }
        let mut changed = Vec::new();
        // a key that went from one block and came in another with a land use keeps its slot
        // (round U2b, `docs/parcels.md` 20.32: a zoned block of open land takes a new key when
        // an edit makes it again, its parcels keep theirs), as a load's first sync keeps it
        let mut moved: Vec<u64> = (came.iter())
            .filter(|(_, zoned)| zoned.is_some())
            .map(|&(key, _)| key)
            .collect();
        moved.sort_unstable();
        for (key, _) in gone {
            if moved.binary_search(&key).is_ok() {
                continue;
            }
            if let Some(slot) = self.slots.remove(&key) {
                self.keys[slot] = None;
                self.spare.insert(slot);
                changed.push(slot);
            }
        }
        came.sort_unstable_by_key(|&(key, _)| key);
        for (key, zoned) in came {
            let Some(land_use) = zoned else {
                continue;
            };
            if let Some(&slot) = self.slots.get(&key) {
                // the same key read again (its block cut again): its land use may have changed
                if self.keys[slot] != Some((key, land_use)) {
                    self.keys[slot] = Some((key, land_use));
                    changed.push(slot);
                }
                continue;
            }
            let slot = match self.spare.pop_first() {
                Some(slot) => slot,
                None => {
                    self.keys.push(None);
                    self.keys.len() - 1
                }
            };
            self.keys[slot] = Some((key, land_use));
            self.slots.insert(key, slot);
            changed.push(slot);
        }
        if !changed.is_empty() {
            changed.sort_unstable();
            changed.dedup();
            self.revision += 1;
            self.changes.record(self.revision, changed);
        }
    }

    /// The slot of the free parcel key `key`, if it holds one. `O(log P)`.
    pub fn slot(&self, key: u64) -> Option<usize> {
        self.slots.get(&key).copied()
    }

    /// The key and land use of slot `slot`, `None` for a slot let go.
    pub fn key(
        &self,
        slot: usize,
    ) -> Option<(u64, LandUse)> {
        self.keys.get(slot).copied().flatten()
    }

    /// How many slots there are, those let go included: the size of the owner block.
    #[allow(clippy::len_without_is_empty)] // a count for reports and tests; nothing asks whether it is zero
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    /// The revision of the slots: it advances whenever a slot's key or land use changed.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The slots changed after revision `since`, ascending, into `out` (cleared first); false
    /// when the log no longer reaches back so far.
    pub fn changes_since(
        &self,
        since: u64,
        out: &mut Vec<usize>,
    ) -> bool {
        self.changes.changes_since(since, self.revision, out)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub mod fixtures {
    use super::*;

    // Every held key's slot, by key.
    pub fn slots(owners: &ParcelOwners) -> BTreeMap<u64, usize> {
        owners.slots.clone()
    }
}
