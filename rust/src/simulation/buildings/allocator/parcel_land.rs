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
//! [`LandId::zoning_lot`]. A zoning lookup that can meet land of the parcel system (round G1b
//! places buildings on parcels) asks [`LandId::zoning`] or [`LandId::kind`] and gives the
//! parcel's answer; `zoning_lot` stays for the lookups that cannot (it asserts so in debug
//! builds).
//!
//! **The parcel book told** ([`BuildingAllocator::tell_book`], round G1b). The allocator owns
//! no part of the book; it keeps two outboxes, as the roadbed keeps its record of rebuilt
//! owners for the book (round W1): the buildings whose land may have changed (every recorded
//! site change: a placement, a move, a removal; every field or extraction-area polygon written,
//! through [`AreaWrites`], round G1c) and the built parcels whose buildings were removed. The
//! core empties them into the book at each adoption of the book.

use super::{Building, BuildingAllocator};
use crate::assets::asset::PlotNeed;
use crate::simulation::agriculture::FieldClearanceIndex;
use crate::simulation::core::handles::{Handle, HandleTable};
use crate::simulation::parcels::book::ParcelBook;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::place::SavedSite;
use crate::simulation::parcels::types::Point;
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

/// A writer of the field or the extraction-area index (`BuildingAllocator::field_clearance_mut`,
/// `extraction_clearance_mut`): the index's own writes, each noting for the parcel book's tap
/// the building of every owner whose polygon it adds, replaces or drops (`docs/parcels.md`
/// section 19.20). Those buildings' land is told again at the book's next adoption, and no
/// other's: the write's own list of touched owners, so an area written costs the tap what it
/// touched, not every building. An owner's index is read as a handle at the write, which a
/// later swap removal does not move.
pub(crate) struct AreaWrites<'a> {
    index: &'a mut FieldClearanceIndex,
    handles: &'a HandleTable<Building>,
    noted: &'a mut Vec<Handle<Building>>,
}

impl<'a> AreaWrites<'a> {
    pub(super) fn new(
        index: &'a mut FieldClearanceIndex,
        handles: &'a HandleTable<Building>,
        noted: &'a mut Vec<Handle<Building>>,
    ) -> Self {
        Self {
            index,
            handles,
            noted,
        }
    }

    // Notes the building at `building_idx`; an index no building holds (a test's bare index, a
    // cleared store) notes nothing: a building placed there later is noted by its placement.
    fn note(&mut self, building_idx: usize) {
        let handle = self.handles.handle(building_idx);
        if !handle.is_none() {
            self.noted.push(handle);
        }
    }

    /// Replaces building `building_idx`'s polygon ([`FieldClearanceIndex::set`]), noting the
    /// building when it held one or is given one; a write of nothing over nothing notes none.
    /// `O(1)` beyond the index's write.
    pub(crate) fn set(&mut self, building_idx: usize, points: &[godot::prelude::Vector2]) {
        if self.index.has_field(building_idx) || points.len() >= 3 {
            self.note(building_idx);
        }
        self.index.set(building_idx, points);
    }

    /// Drops every polygon ([`FieldClearanceIndex::clear`]), noting each owner it held: `O(n)`
    /// for its `n` owners (the load's rebuild, which tells every building anyway).
    pub(crate) fn clear(&mut self) {
        for building_idx in self.index.owners() {
            let handle = self.handles.handle(building_idx);
            if !handle.is_none() {
                self.noted.push(handle);
            }
        }
        self.index.clear();
    }

    /// A swap removal's update ([`FieldClearanceIndex::remove_and_remap`]), noting nothing: the
    /// removed building is noted by its own site change, and the moved one keeps its polygon.
    pub(crate) fn remove_and_remap(&mut self, removed: usize, last: usize) {
        self.index.remove_and_remap(removed, last);
    }
}

impl BuildingAllocator {
    /// Indexes the building `handle` on the built parcel `id` of the book, whose land is
    /// `polygon` (the book's, world millimetres): [`Self::parcel_buildings`] and
    /// [`Self::parcel_lands`] together, at a placement, a load and an undo's restore, and notes
    /// the land for the yards beside it ([`Self::note_land_for_yards`]). The removal's release
    /// drops both, noting it too (`vacate_land`). `O(log n + v)` for the polygon's `v`
    /// vertices.
    pub(crate) fn index_built_land(&mut self, id: u64, handle: Handle<Building>, polygon: &[Point]) {
        self.parcel_buildings.insert(id, handle);
        self.parcel_lands.insert(id, polygon.into());
        self.note_land_for_yards(id);
    }

    /// Where [`Self::parcel_buildings`] and [`Self::parcel_lands`] differ from `book`: an id in
    /// one and not the other, or a polygon not the book's (test builds' check, round YD2).
    /// `O(n v)`.
    #[cfg(test)]
    pub(crate) fn built_land_drift(&self, book: &ParcelBook) -> Option<String> {
        if !self.parcel_buildings.keys().eq(self.parcel_lands.keys()) {
            return Some(format!(
                "parcel_buildings {} ids, parcel_lands {} ids",
                self.parcel_buildings.len(),
                self.parcel_lands.len()
            ));
        }
        self.parcel_lands.iter().find_map(|(&id, polygon)| {
            let record = book.built().get(id);
            (record.map(|r| &r.polygon[..]) != Some(&polygon[..]))
                .then(|| format!("built parcel {id}: land not the book's"))
        })
    }

    /// Tells `book` what changed of the buildings' land since the last telling (`docs/parcels.md`
    /// section 19.5): the built parcels whose buildings were removed are released, and each
    /// noted building's land is set as taken land (`ParcelBook::set_taken_land`): a building on
    /// no built parcel takes its site's lot and its field or extraction area, one on a built
    /// parcel or one removed takes none. After a load or a new world (a fresh book, a cleared
    /// store) every building is told again and an owner no building holds is cleared; an undo's
    /// restore and a field or area written note only the buildings they touch (round G1c).
    /// The core calls it at each adoption of the book, which every reader of the book makes
    /// first. `zone_cell_m` sizes the lots.
    ///
    /// `O(1)` with nothing noted; `O(r + k log k)` and each `set_taken_land` for `r` releases
    /// and `k` noted buildings; `O(B)` tellings when everything is told again.
    pub(crate) fn tell_book(&mut self, book: &mut ParcelBook, zone_cell_m: f32) {
        for id in self.released_parcels.drain(..) {
            book.release_built_of_building(id);
        }
        if book.wants_all_land() || self.land_reset {
            let held: Vec<u64> = book.built().taken_iter().map(|(owner, _)| owner).collect();
            let mut told = Vec::with_capacity(self.buildings.len());
            for idx in 0..self.buildings.len() {
                let owner = self.building_handles.handle(idx).to_bits();
                book.set_taken_land(owner, self.land_of(idx, zone_cell_m));
                told.push(owner);
            }
            told.sort_unstable();
            for owner in held {
                if told.binary_search(&owner).is_err() {
                    book.set_taken_land(owner, Vec::new());
                }
            }
            self.land_noted.clear();
            self.land_reset = false;
            book.told_all_land();
            return;
        }
        if self.land_noted.is_empty() {
            return;
        }
        let mut noted = std::mem::take(&mut self.land_noted);
        noted.sort_unstable();
        noted.dedup();
        for &handle in &noted {
            let land = (self.building_handles.resolve(handle))
                .map_or_else(Vec::new, |idx| self.land_of(idx, zone_cell_m));
            book.set_taken_land(handle.to_bits(), land);
        }
        noted.clear();
        self.land_noted = noted;
    }

    // The taken land of building `idx`, world millimetres, each polygon counter-clockwise: none
    // for a building on a built parcel (its land is the built parcel), else its lot's rectangle
    // (the site's lot, `placement_site_corners`' reading of the pose) and the polygon of its
    // field or extraction area. `O(v)` for the areas' `v` vertices.
    fn land_of(&self, idx: usize, zone_cell_m: f32) -> Vec<Vec<Point>> {
        let building = &self.buildings[idx];
        if matches!(building.parcel_id.kind(), LandKind::Built(_) | LandKind::Free(_)) {
            return Vec::new();
        }
        let mm = |x: f64| (x * 1000.0).round() as i64;
        let frontage_forward = (self.registry.get(&building.asset_id))
            .map(|entry| entry.manifest.building_frontage_forward())
            .unwrap_or([0.0, 0.0, 1.0]);
        let (basis_x, basis_z) =
            super::entrance::building_local_xz_basis(building.facing_dir, frontage_forward);
        let centre = godot::prelude::Vector2::new(building.center_x, building.center_y);
        // The lot rectangle its site states (`PARCEL-13` round P13b).
        let lot: Vec<Point> = (self.sites().lot_of(building, zone_cell_m).corners())
            .into_iter()
            .map(|[x, z]| {
                let p = centre + basis_x * x + basis_z * z;
                [mm(f64::from(p.x)), mm(f64::from(p.y))]
            })
            .collect();
        let mut land = vec![lot];
        for index in [&self.field_clearance, &self.extraction_clearance] {
            if let Some(points) = index.polygon_of(idx) {
                land.push(points.iter().map(|p| [mm(p[0]), mm(p[1])]).collect());
            }
        }
        for polygon in &mut land {
            polygon.dedup();
            if crate::simulation::parcels::geom::twice_area(polygon) < 0 {
                polygon.reverse();
            }
        }
        land.retain(|polygon| {
            polygon.len() >= 3 && crate::simulation::parcels::geom::twice_area(polygon) != 0
        });
        land
    }
}

/// The need a building on a parcel was placed with: its asset's, when the asset still gives the
/// lot the building was placed with. Otherwise (`BUILD-08`: the asset is gone or its lot
/// changed, so the building loaded broken and the day's cleanup clears it) the building's own
/// saved lot, `width_cells` along the street and `depth_cells` back, centred: the frame a cell
/// building stands on its lot in (`recompute_derived_transforms`), and the rectangle its yard is
/// laid on. So a load, and the attachment a road edit derives again (`PARCEL-10`), need nothing
/// of the asset to find the building where it stands. O(1).
///
/// A building on a generated plot (`PARCEL-13` rounds P13c and P13e2) was placed with its
/// layout's need for its plot choice, while its asset's recipe serves it.
pub(crate) fn placed_need(
    building: &Building,
    registry: &crate::assets::AssetRegistry,
) -> PlotNeed {
    let generated = building.plot_choice.and_then(|choice| {
        let plots = registry.get(&building.asset_id)?.plots.as_ref()?.as_ref().ok()?;
        plots.layout_need(choice)
    });
    if let Some(need) = generated {
        return need;
    }
    super::placed_building_asset(
        registry,
        &building.asset_id,
        building.width_cells,
        building.depth_cells,
    )
    .and_then(|entry| entry.plot_need())
    .unwrap_or_else(|| {
        let [width, depth] = [building.width_cells, building.depth_cells]
            .map(|cells| i64::from(cells) * crate::assets::asset::ZONE_CELL_MM);
        PlotNeed {
            width,
            depth,
            origin: [width / 2, depth / 2],
            front: [0, 1],
        }
    })
}

impl std::fmt::Display for LandId {
    // The raw number, as logs and the bridge printed `parcel_id` before it had a type.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

// Test builds count [`painted_land_use`]'s reads on the calling thread (the simulation's), for
// the bound of the day's cleanup (`docs/parcels.md` section 19.24, bar G3-8).
#[cfg(test)]
thread_local! {
    pub(crate) static PAINT_READS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// The zoned land use at the centre of the building rectangle `site` makes for `need`: the
/// zoned-land raster's texel there, which holds its parcel's land use (`docs/parcels.md` 20.5
/// and 20.8), so a built parcel's building is judged by the zoning of its parcel. `None` for
/// land in no zoned parcel and a centre off the world. The rectangle's centre is an exact
/// fraction; one raster read, `O(log C)` for `C` zoned chunks. Adopt the book first.
pub(crate) fn painted_land_use(
    book: &ParcelBook,
    site: &SavedSite,
    need: &PlotNeed,
) -> Option<LandUse> {
    #[cfg(test)]
    PAINT_READS.with(|reads| reads.set(reads.get() + 1));
    let raster = book.raster();
    let (num, den) = site.rect(need).centre();
    raster.get(raster.texel_at_fraction(num, den, site.block_origin)?)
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
