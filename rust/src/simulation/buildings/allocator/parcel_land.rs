// SPDX-License-Identifier: GPL-3.0-or-later

//! [`LandId`]: the one name of a building's land (`docs/parcels.md` section 19.5), held in
//! [`super::Building::parcel_id`] and in every value copied from it (the demand plan and
//! queue, the applicant seed, the yard tables, the selection hash).
//!
//! One `u64` with three ranges, decided by its two top bits: a zoning lot's `ParcelId` (a
//! counter from 1; 0 is no land: a building placed by the player), a built parcel of the
//! parcel book (`1 << 62` plus the book's counter), a free parcel's key (the top bit set, as
//! `parcels::book::free_parcel_key` makes it). The raw value is what the save's `parcel_id`
//! columns hold, so no column changes meaning. `PARCEL-12` drops the zoning range.
//!
//! The readers say what they mean (section 19's audit of `parcel_id`): a name, seed or sort key
//! takes [`LandId::raw`]; "placed by the player" asks [`LandId::is_none`]; a zoning lookup asks
//! [`LandId::zoning_lot`]. Until round G1b places a building on a parcel, no land of the parcel
//! system reaches a zoning lookup: `zoning_lot` asserts so in debug builds.

use crate::simulation::zoning::ParcelId;

/// A building's land: a zoning lot, a built parcel, a free parcel's key, or none (section
/// 19.5). Ordered and hashed by its raw value, so a sort or hash keyed on it is the one keyed
/// on today's `u64`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LandId(u64);

/// Which land a [`LandId`] names, read from its two top bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LandKind {
    /// No land of its own: a building placed by the player (an explicit site), or no building.
    None,
    /// A lot of today's zoning.
    Zoning(ParcelId),
    /// A built parcel of the parcel book, by the book's counter (`BuiltParcels` ids).
    Built(u64),
    /// A free parcel or joined plot, by its key as the book holds it, top bit included.
    Free(u64),
}

impl LandId {
    /// No land: a building placed by the player. Every zoning lookup finds no lot for it.
    pub const NONE: Self = Self(0);

    /// The bit of a built parcel's range (section 19.5); zoning ids stay below it.
    pub const BUILT_BIT: u64 = 1 << 62;

    /// The top bit, set in every free parcel key and in nothing else.
    pub const FREE_BIT: u64 = 1 << 63;

    /// The land as saved in a `parcel_id` column, or as a sort key, seed or hash input.
    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }

    /// The built parcel the book numbers `id` (its counter, below [`Self::BUILT_BIT`]).
    pub fn built(id: u64) -> Self {
        debug_assert!(
            id < Self::BUILT_BIT,
            "a built parcel's counter stays below bit 62"
        );
        Self(Self::BUILT_BIT | id)
    }

    /// The free parcel whose key the book gave as `key` (top bit set).
    pub fn free(key: u64) -> Self {
        debug_assert!(
            key & Self::FREE_BIT != 0,
            "a free parcel key has its top bit set"
        );
        Self(key)
    }

    /// The raw value: for a name, a seed, a hash input, a sort key or a saved column. The same
    /// number today's `parcel_id` held.
    pub const fn raw(self) -> u64 {
        self.0
    }

    /// True for no land: a building placed by the player (`parcel_id == 0` today).
    pub const fn is_none(self) -> bool {
        self.0 == 0
    }

    /// Which land this names. `O(1)`: two bit tests.
    pub fn kind(self) -> LandKind {
        if self.0 & Self::FREE_BIT != 0 {
            LandKind::Free(self.0)
        } else if self.0 & Self::BUILT_BIT != 0 {
            LandKind::Built(self.0 & !Self::BUILT_BIT)
        } else if self.0 == 0 {
            LandKind::None
        } else {
            LandKind::Zoning(ParcelId::from_raw(self.0))
        }
    }

    /// The zoning lot this names; `None` for no land and for land of the parcel system.
    pub fn zoning(self) -> Option<ParcelId> {
        (self.0 != 0 && self.0 < Self::BUILT_BIT).then_some(ParcelId::from_raw(self.0))
    }

    /// The zoning lot a zoning lookup reads for this land: its own for a zoning lot,
    /// [`ParcelId::NONE`] (which no lot holds) for no land.
    ///
    /// Land of the parcel system names no zoning lot. No building stands on it and no queued
    /// spawn names it before round G1b, so every caller is unreachable with it today: debug
    /// builds assert that. A release build answers [`ParcelId::NONE`], so the lookup finds no
    /// lot and the caller takes its own "no lot" branch, which section 19's audit lists for
    /// each caller and which round G1b replaces with the parcel's answer. `O(1)`, no branch in
    /// a release build: one compare made a mask.
    pub fn zoning_lot(self) -> ParcelId {
        debug_assert!(
            self.0 < Self::BUILT_BIT,
            "land {self:?} of the parcel system reached a zoning lookup"
        );
        // All ones for a zoning id or none, all zeros for land of the parcel system.
        let zoning = u64::from(self.0 < Self::BUILT_BIT).wrapping_neg();
        ParcelId::from_raw(self.0 & zoning)
    }
}

impl From<ParcelId> for LandId {
    fn from(id: ParcelId) -> Self {
        debug_assert!(id.raw() < Self::BUILT_BIT, "zoning ids stay below bit 62");
        Self(id.raw())
    }
}

impl From<LandId> for u64 {
    fn from(land: LandId) -> Self {
        land.raw()
    }
}

impl std::fmt::Display for LandId {
    // The raw number, as logs and the bridge printed `parcel_id` before it had a type.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_two_top_bits_decide_the_kind_and_the_raw_value_round_trips() {
        let zoning = LandId::from(ParcelId::from_raw(41));
        assert_eq!(zoning.kind(), LandKind::Zoning(ParcelId::from_raw(41)));
        assert_eq!(zoning.zoning(), Some(ParcelId::from_raw(41)));
        assert_eq!(zoning.zoning_lot(), ParcelId::from_raw(41));
        assert_eq!(LandId::NONE.kind(), LandKind::None);
        assert!(LandId::NONE.is_none() && LandId::default().is_none());
        assert_eq!(LandId::NONE.zoning(), None);
        assert_eq!(LandId::NONE.zoning_lot(), ParcelId::NONE);
        let built = LandId::built(7);
        assert_eq!(built.raw(), (1 << 62) + 7);
        assert_eq!(built.kind(), LandKind::Built(7));
        assert_eq!(built.zoning(), None);
        let key = crate::simulation::parcels::book::free_parcel_key(9, &[[0, 0], [5, 0], [5, 5]]);
        let free = LandId::free(key);
        assert_eq!(free.kind(), LandKind::Free(key));
        assert_eq!(free.zoning(), None);
        for land in [zoning, LandId::NONE, built, free] {
            assert_eq!(LandId::from_raw(land.raw()), land);
            assert_eq!(u64::from(land), land.raw());
            assert_eq!(land.to_string(), land.raw().to_string());
        }
        // Ordered by the raw value: zoning lots, then built parcels, then free parcels.
        assert!(zoning < built && built < free);
    }

    // The unreachable branch of every zoning lookup is asserted, not defaulted silently.
    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "reached a zoning lookup")]
    fn land_of_the_parcel_system_at_a_zoning_lookup_fails_a_debug_build() {
        let _ = LandId::built(3).zoning_lot();
    }
}
