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
//! `O(1)`. Nothing is saved: a load starts with no slots and the rows of that pass are made
//! whole, as after a load today.

use crate::simulation::core::change_log::IndexChangeLog;
use crate::simulation::parcels::book::ParcelBook;
use crate::simulation::parcels::land_use::LandUse;
use std::collections::{BTreeMap, BTreeSet};

/// The slots of the free parcel keys, with the log of the slots that changed.
#[derive(Default)]
pub(in crate::simulation::economy::demand) struct ParcelOwners {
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
}

impl ParcelOwners {
    /// Reads the book's free parcels again when they changed (module documentation): keys gone
    /// let their slots go, new keys take slots, ascending by key; every slot whose key or land
    /// use changed is logged under a new revision. Without a book the slots stay as they are.
    pub(in crate::simulation::economy::demand) fn sync(&mut self, book: Option<&ParcelBook>) {
        let Some(book) = book else {
            return;
        };
        let revision = book.free_revision();
        if self.read == Some(revision) {
            return;
        }
        self.read = Some(revision);
        if book.painted_block_count() == 0 && self.blocks.is_empty() {
            return;
        }
        let mut gone = Vec::new();
        let mut came = Vec::new();
        let mut now: BTreeMap<u64, Vec<(u64, Option<LandUse>)>> = BTreeMap::new();
        for (block, entry) in book.painted_blocks() {
            let free = entry.cut.free as usize;
            let held = (entry.keys.iter().zip(&entry.cut.zoned[..free]))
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
        let mut changed = Vec::new();
        for (key, _) in gone {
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
    pub(in crate::simulation::economy::demand) fn slot(&self, key: u64) -> Option<usize> {
        self.slots.get(&key).copied()
    }

    /// The key and land use of slot `slot`, `None` for a slot let go.
    pub(in crate::simulation::economy::demand) fn key(
        &self,
        slot: usize,
    ) -> Option<(u64, LandUse)> {
        self.keys.get(slot).copied().flatten()
    }

    /// How many slots there are, those let go included: the size of the owner block.
    pub(in crate::simulation::economy::demand) fn len(&self) -> usize {
        self.keys.len()
    }

    /// The revision of the slots: it advances whenever a slot's key or land use changed.
    pub(in crate::simulation::economy::demand) fn revision(&self) -> u64 {
        self.revision
    }

    /// The slots changed after revision `since`, ascending, into `out` (cleared first); false
    /// when the log no longer reaches back so far.
    pub(in crate::simulation::economy::demand) fn changes_since(
        &self,
        since: u64,
        out: &mut Vec<usize>,
    ) -> bool {
        self.changes.changes_since(since, self.revision, out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::parcels::book::tests::{fill, grid_city};
    use crate::simulation::parcels::paint::Paint;

    // Every held key's slot, by key.
    fn slots(owners: &ParcelOwners) -> BTreeMap<u64, usize> {
        owners.slots.clone()
    }

    /// Risk 2 of section 19.11: a free parcel's owner does not depend on any storage order, keeps
    /// its slot while its key stands, a slot let go is taken again least first, and the log
    /// names exactly the slots whose key or land use changed.
    #[test]
    fn free_parcels_keep_their_owners_and_the_log_names_the_changes() {
        let mut core = grid_city();
        let mut owners = ParcelOwners::default();
        let mut changed = Vec::new();
        owners.sync(None);
        owners.sync(Some(&core.parcels));
        assert_eq!((owners.len(), owners.revision()), (0, 0));
        // one block painted: its keys take slots 0.. in ascending key order
        fill(
            &mut core,
            Paint::Land(LandUse::ResidentialLow),
            -100.0,
            -100.0,
        );
        owners.sync(Some(&core.parcels));
        let first = slots(&owners);
        let n = first.len();
        assert!(n > 0);
        assert_eq!(owners.revision(), 1);
        assert!(owners.changes_since(0, &mut changed));
        assert_eq!(changed, (0..n).collect::<Vec<_>>());
        let mut by_key: Vec<_> = first.iter().map(|(&k, &s)| (k, s)).collect();
        by_key.sort_unstable();
        assert!(
            by_key.windows(2).all(|w| w[0].1 < w[1].1),
            "ascending keys, ascending slots"
        );
        // nothing changed: nothing logged
        owners.sync(Some(&core.parcels));
        assert_eq!(owners.revision(), 1);
        // a second block: the first's slots stand, the new keys follow them
        fill(&mut core, Paint::Land(LandUse::ResidentialLow), 0.0, 0.0);
        owners.sync(Some(&core.parcels));
        let second = slots(&owners);
        for (key, slot) in &first {
            assert_eq!(second.get(key), Some(slot));
        }
        assert!(owners.changes_since(1, &mut changed));
        assert_eq!(changed, (n..second.len()).collect::<Vec<_>>());
        // the first block unpainted: its slots are let go and logged, the second's stand
        fill(&mut core, Paint::None, -100.0, -100.0);
        owners.sync(Some(&core.parcels));
        assert!(owners.changes_since(2, &mut changed));
        assert_eq!(changed, (0..n).collect::<Vec<_>>());
        for (key, slot) in &second {
            if first.contains_key(key) {
                assert_eq!(owners.slot(*key), None);
                assert_eq!(owners.key(*slot), None);
            } else {
                assert_eq!(owners.slot(*key), Some(*slot));
            }
        }
        // painted again for shops: the new keys take the slots let go, least first
        fill(
            &mut core,
            Paint::Land(LandUse::CommercialLow),
            -100.0,
            -100.0,
        );
        owners.sync(Some(&core.parcels));
        let shops: Vec<usize> = (slots(&owners).into_iter())
            .filter(|(key, _)| !second.contains_key(key))
            .map(|(_, slot)| slot)
            .collect();
        let least = (0..shops.len().min(n)).collect::<Vec<_>>();
        let mut taken = shops.clone();
        taken.sort_unstable();
        assert_eq!(&taken[..least.len()], &least[..]);
        assert!(owners.len() >= second.len());
        assert!(shops.iter().all(|&s| {
            owners
                .key(s)
                .is_some_and(|(_, u)| u == LandUse::CommercialLow)
        }));
    }
}
