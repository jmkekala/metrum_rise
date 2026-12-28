// SPDX-License-Identifier: GPL-3.0-or-later

//! Asset registry: runtime catalogue of all loaded content-pack assets.
//!
//! The registry is the single source of truth for simulation-facing asset identity.
//! Godot owns mesh/texture/material loading; Rust owns manifest parsing, validation,
//! footprint dimensions, and stable qualified IDs.
//!
//! Primary key is `"pack_id:asset_id"`. Secondary indices cover:
//! - zone-type placement: all zoned-private building assets for a given zone
//! - family upgrade chains: `(asset_set, level + 1) → qualified_id` for in-place upgrades
//! - unfamilied tiers: zoned-private assets without an `asset_set`, grouped by zone, density,
//!   lot footprint and level, for level changes of buildings outside any family

use crate::assets::asset::{AssetManifest, BuildingData, PlacementMode, ZoneClass};
use rayon::prelude::*;
use std::collections::HashMap;

// What a registration works out from the manifest alone, once per asset and never per building.
struct Solved {
    // The walk plan (`PARK-40`).
    ways: crate::simulation::buildings::walk_plan::AssetWays,
    // The walls (`BUILD-06`).
    walls: Option<Box<crate::assets::asset::walls::AssetWalls>>,
}

impl Solved {
    fn of(manifest: &AssetManifest) -> Self {
        Self {
            ways: crate::simulation::buildings::walk_plan::asset_ways(manifest),
            walls: crate::assets::asset::walls::asset_walls(
                &manifest.mesh_parts,
                crate::simulation::parking::validation::ProofClass::ALL
                    .map(|class| class.proof().clear_height),
            )
            .map(Box::new),
        }
    }
}

/// A single registered asset, combining its manifest with its pack origin.
#[derive(Debug, Clone)]
pub struct AssetEntry {
    /// Fully parsed and validated asset manifest.
    pub manifest: AssetManifest,
    /// Pack that owns this asset (`pack_id` from `pack.toml`).
    pub pack_id: String,
    /// Native filesystem path to the directory containing `asset.toml`.
    /// Used to resolve relative LOD and texture paths at runtime.
    pub asset_dir: String,
    /// The paved way the game's walkers follow from the main entrance to the street
    /// (`PARK-40`), asset-local `[x, z]`, the door first and the street end last; `None` where
    /// they keep the straight line. Derived at registration, never saved.
    pub(crate) door_way: Option<Box<[[f32; 2]]>>,
    /// The main entrance's steps ([`crate::assets::Anchor::steps`]), empty without: what a drawn
    /// person at the door reads. Copied at registration, never saved.
    pub(crate) door_steps: Box<[[f32; 2]]>,
    /// The asset's walls (`BUILD-06`), asset-local: the parts' plan boxes and, when a part
    /// declares a passage or a footprint, each vehicle class's walls. `None` without imported
    /// bounds. Derived at registration, never saved; a placed site transforms them.
    pub(crate) walls: Option<Box<crate::assets::asset::walls::AssetWalls>>,
    /// Each parking anchor's way across the plot to the main entrance's door (`PARK-40` round
    /// W3), by anchor index, ascending, asset-local `[x, z]`, the stop first and the door last.
    /// Derived at registration with `door_way`, never saved.
    pub(crate) stop_ways: crate::simulation::buildings::walk_plan::AssetStopWays,
    /// The generated plots of an asset a recipe serves (`PARCEL-13` rounds P13c and P13e2,
    /// `docs/parcels.md` sections 21.12 and 21.16): a house's both drive sides' sites, a shop's
    /// one site, or why the recipe refuses it (it then grows on no parcel of its land use);
    /// `None` for an asset no recipe serves (`Recipe::serving`). Made at registration, never
    /// saved.
    pub(crate) plots: Option<
        Result<
            Box<crate::simulation::parcels::plot::AssetPlots>,
            crate::simulation::parcels::plot::PlotRefusal,
        >,
    >,
    /// Whether the manifest declares a `corner_side`, retired with the side street (`PARCEL-12`
    /// decision D1): such an asset grows on no parcel and no level change leads to it, as before
    /// the side road went. The one read of the key in the game; set at registration, never saved.
    pub(crate) retired_corner_side: bool,
}

impl AssetEntry {
    /// The plot this building asset needs of a parcel (`PARCEL-07` part 1, `docs/parcels.md`
    /// section 5): its cell lot as a rectangle in whole millimetres seen from its street, with the
    /// asset's origin and frontage in it. Read from the manifest on each call, never cached or
    /// saved; the same manifest gives the same need whatever else is registered.
    ///
    /// `None` for an asset that is not a building and for a frontage that is not cardinal.
    /// Nothing in the running game reads it yet. O(1).
    pub fn plot_need(&self) -> Option<crate::assets::asset::PlotNeed> {
        self.manifest.plot_need()
    }
}

/// Runtime catalogue of all loaded content-pack assets.
///
/// Build the registry at startup by scanning pack directories and calling [`AssetRegistry::register`]
/// for each successfully parsed [`AssetManifest`]. All simulation systems that need asset
/// dimensions or identity should read from a shared registry rather than maintaining their own maps.
#[derive(Debug, Default, Clone)]
pub struct AssetRegistry {
    revision: u64,
    /// Primary store: qualified_id → entry. Hourly censuses look up every building's asset,
    /// so the fixed fast hasher matters; iteration order was never stable and is not used.
    entries: HashMap<String, AssetEntry, foldhash::fast::FixedState>,
    /// Secondary index: `by_zone[ZoneClass as usize]` = sorted list of qualified_ids for
    /// zoned-private building assets of that zone type. Sorted for deterministic placement selection.
    by_zone: [Vec<String>; 5],
    /// Density buckets per zone, queried with borrowed density strings.
    by_zone_density: [HashMap<String, Vec<String>>; 5],
    /// Level → family → qualified_id. Direct tier indexing avoids a second hash lookup.
    /// At most 256 buckets, allocated only through the highest registered tier.
    upgrade_index: Vec<HashMap<String, String>>,
    /// Density → (zone, footprint, level) → sorted qualified_ids of zoned-private assets without
    /// an `asset_set`. Density is the outer key so lookups borrow the manifest's string.
    unfamilied_tiers: HashMap<String, HashMap<UnfamiliedTier, Vec<String>>>,
    /// The qualified ids of props laid along a line (`[prop.line]`, `PARCEL-13` round P13v),
    /// sorted: the fence families' pieces ([`Self::fence_family`]).
    line_props: std::collections::BTreeSet<String>,
    /// The qualified ids of yard props (`[prop.yard]`, `PARCEL-13` round P13x), sorted: a house's
    /// back-yard props are drawn from them by index ([`Self::yard_kinds`]).
    yard_props: std::collections::BTreeSet<String>,
    /// The qualified ids of lot props (`[[prop.yard.use]]`, `PARCEL-92`), sorted: never a
    /// house's, drawn after the yard props by index.
    lot_props: std::collections::BTreeSet<String>,
    /// The lot props' `use` rows by set, each set's sorted by slot, rank, asset id and row
    /// ([`Self::index_lot_uses`]).
    lot_uses: std::collections::BTreeMap<String, Vec<crate::assets::LotUse>>,
    /// The qualified ids of grave rows (`[prop.grave_row]`, `PARCEL-98`) and log stacks
    /// (`[prop.log_stack]`, `ECON-82`), sorted: the lot layer names one by its place here
    /// ([`Self::bed_plan`]).
    grave_rows: std::collections::BTreeSet<String>,
    /// The lamps of the buildings' yard prop parts (`MeshPart::lamp`, `PARCEL-101`), each once,
    /// sorted: the lot layer names one by its place here ([`Self::yard_lamps`]).
    yard_lamps: Vec<crate::assets::asset::YardLamp>,
    // Whether an asset with a pull-over was registered ([`Self::has_pull_over`]).
    has_pull_over: bool,
}

/// A placed building's grave rows or log stacks as planned on its lot
/// ([`AssetRegistry::bed_plan`]).
#[derive(Clone, Debug, Default)]
pub(crate) struct GravePlan {
    /// The rows, in the order they are shown.
    pub(crate) rows: Vec<crate::assets::asset::GraveRow>,
    /// What a row's `prop` indexes: the prop's place among the registered grave rows and its
    /// cell's width, metres; `None` for one that is not registered (no row names it).
    pub(crate) props: Vec<Option<(u32, f32)>>,
    /// The low stack of each cell of a log landing's pile (`ECON-82`), which takes the place of
    /// `rows`' full one while the last load is under half; empty for graves.
    pub(crate) low: Vec<crate::assets::asset::GraveRow>,
}

/// Level-change pool key for assets outside any upgrade family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct UnfamiliedTier {
    zone: ZoneClass,
    lot_width_cells: u16,
    lot_depth_cells: u16,
    level: u8,
    // A level change never leads to or from an asset declaring a retired corner side
    // (`AssetEntry::retired_corner_side`).
    retired_corner_side: bool,
}

impl UnfamiliedTier {
    fn of(building: &BuildingData, zone: ZoneClass, level: u8, retired_corner_side: bool) -> Self {
        Self {
            zone,
            lot_width_cells: building.lot_width_cells,
            lot_depth_cells: building.lot_depth_cells,
            level,
            retired_corner_side,
        }
    }
}

impl AssetRegistry {
    /// Creates an empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers one asset.
    ///
    /// Replaces any existing entry with the same qualified ID. Updates the zone placement
    /// index and, for buildings with an `asset_set`, the upgrade index. If a different
    /// asset is already registered at the same `(asset_set, level)` pair a warning is
    /// printed and the new registration wins.
    ///
    /// The manifest must already be validated through [`AssetManifest`] parsing.
    /// `asset_dir` is the native filesystem path to the directory containing `asset.toml`.
    pub fn register(&mut self, pack_id: &str, manifest: AssetManifest, asset_dir: String) {
        let solved = Solved::of(&manifest);
        self.insert(pack_id, manifest, asset_dir, solved);
    }

    /// Registers `(pack_id, manifest, asset_dir)` entries as [`Self::register`] does one by one, in
    /// their order. What each asset needs from its manifest alone is solved on every core first.
    pub fn register_all(&mut self, entries: Vec<(String, AssetManifest, String)>) {
        let solved: Vec<Solved> = crate::thread_pools::install(|| {
            entries.par_iter().map(|entry| Solved::of(&entry.1)).collect()
        });
        for ((pack_id, manifest, asset_dir), solved) in entries.into_iter().zip(solved) {
            self.insert(&pack_id, manifest, asset_dir, solved);
        }
    }

    fn insert(&mut self, pack_id: &str, manifest: AssetManifest, asset_dir: String, solved: Solved) {
        self.revision = self.revision.wrapping_add(1);
        let qid = manifest.qualified_id(pack_id);

        // Replacement must remove the old classification before indexing the new manifest.
        // Only the old zone/density buckets are visited, never the whole registry.
        if let Some(old) = self.entries.get(&qid)
            && let Some(building) = &old.manifest.building
        {
            if let Some(zone) = building.zone_type {
                self.by_zone[zone as usize].retain(|id| id != &qid);
                let densities = &mut self.by_zone_density[zone as usize];
                let density = building.density_key().unwrap_or("low");
                if let Some(ids) = densities.get_mut(density) {
                    ids.retain(|id| id != &qid);
                    if ids.is_empty() {
                        densities.remove(density);
                    }
                }
            }
            if old.manifest.asset_set.is_none()
                && building.placement_mode == PlacementMode::ZonedPrivate
                && let Some(zone) = building.zone_type
            {
                let density = building.density_key().unwrap_or("low");
                if let Some(tiers) = self.unfamilied_tiers.get_mut(density) {
                    let tier =
                        UnfamiliedTier::of(building, zone, building.level, old.retired_corner_side);
                    if let Some(ids) = tiers.get_mut(&tier) {
                        ids.retain(|id| id != &qid);
                        if ids.is_empty() {
                            tiers.remove(&tier);
                        }
                    }
                    if tiers.is_empty() {
                        self.unfamilied_tiers.remove(density);
                    }
                }
            }
            if let Some(set) = &old.manifest.asset_set
                && let Some(families) = self.upgrade_index.get_mut(usize::from(building.level))
            {
                if families.get(set) == Some(&qid) {
                    families.remove(set);
                }
                while self.upgrade_index.last().is_some_and(HashMap::is_empty) {
                    self.upgrade_index.pop();
                }
            }
        }

        let retired_corner_side =
            (manifest.building.as_ref()).is_some_and(|b| b.corner_side.is_some());
        if let Some(bd) = &manifest.building
            && bd.placement_mode == PlacementMode::ZonedPrivate
            && let Some(zone_type) = bd.zone_type
        {
            // Zone placement index.
            let list = &mut self.by_zone[zone_type as usize];
            if !list.contains(&qid) {
                list.push(qid.clone());
                list.sort_unstable();
            }
            let density_list = self.by_zone_density[zone_type as usize]
                .entry(bd.density_key().unwrap_or("low").to_owned())
                .or_default();
            if !density_list.contains(&qid) {
                density_list.push(qid.clone());
                density_list.sort_unstable();
            }

            // Upgrade index — only populated when the asset belongs to a named family.
            if let Some(set) = &manifest.asset_set {
                let level = usize::from(bd.level);
                if self.upgrade_index.len() <= level {
                    self.upgrade_index.resize_with(level + 1, HashMap::new);
                }
                let families = &mut self.upgrade_index[level];
                if let Some(prev) = families.get(set)
                    && prev != &qid
                {
                    // Two assets claim the same family slot — last registration wins.
                    eprintln!(
                        "asset registry: conflict in family '{}' at level {}: \
                             '{}' replaced by '{}'",
                        set, bd.level, prev, qid
                    );
                }
                families.insert(set.clone(), qid.clone());
            } else {
                let ids = self
                    .unfamilied_tiers
                    .entry(bd.density_key().unwrap_or("low").to_owned())
                    .or_default()
                    .entry(UnfamiliedTier::of(bd, zone_type, bd.level, retired_corner_side))
                    .or_default();
                if !ids.contains(&qid) {
                    ids.push(qid.clone());
                    ids.sort_unstable();
                }
            }
        }

        if manifest.prop_line().is_some() {
            self.line_props.insert(qid.clone());
        } else {
            self.line_props.remove(&qid);
        }
        self.has_pull_over |= (manifest.building.as_ref()).is_some_and(|b| b.pull_over.is_some());
        // Every registration comes before its world's lots are drawn, or marks them all again.
        for lamp in manifest.mesh_parts.iter().filter_map(|part| part.yard_lamp()) {
            if let Err(at) = self.yard_lamps.binary_search_by_key(&lamp.key(), |l| l.key()) {
                self.yard_lamps.insert(at, lamp);
            }
        }
        if manifest.bed_prop().is_some() {
            self.grave_rows.insert(qid.clone());
        } else {
            self.grave_rows.remove(&qid);
        }
        let was = (self.yard_props.remove(&qid), self.lot_props.remove(&qid));
        let now = manifest.prop_yard().map(|yard| yard.is_lot_prop());
        match now {
            Some(false) => self.yard_props.insert(qid.clone()),
            Some(true) => self.lot_props.insert(qid.clone()),
            None => false,
        };
        // a lot prop's index follows the houses' props
        let reindex = was.1 || now == Some(true) || was.0 != (now == Some(false));

        let Solved { ways, walls } = solved;
        let door_steps = crate::simulation::buildings::allocator::main_entrance_anchor(&manifest.anchors)
            .map_or_else(Box::default, |main| main.steps.as_slice().into());
        let mut entry = AssetEntry {
            manifest,
            pack_id: pack_id.to_owned(),
            asset_dir,
            door_way: ways.door,
            door_steps,
            stop_ways: ways.stops,
            walls,
            plots: None,
            retired_corner_side,
        };
        // And the generated plots of the recipe its kind takes (`PARCEL-13` rounds P13c and
        // P13e2), from the walls above.
        entry.plots = crate::simulation::parcels::plot::AssetPlots::read(&entry);
        self.entries.insert(qid, entry);
        if reindex {
            self.index_lot_uses();
        }
    }

    /// Returns the qualified ID of the next upgrade tier for the given asset, or `None`.
    ///
    /// An asset with an `asset_set` upgrades only to the family member at `level + 1`. A
    /// zoned-private asset without one upgrades to an unfamilied asset of the same zone, density
    /// and lot footprint at `level + 1`; `selection` (a stable per-site hash) picks among several.
    pub fn next_level(&self, qualified_id: &str, selection: u64) -> Option<&str> {
        let entry = self.entries.get(qualified_id)?;
        let level = entry.manifest.building.as_ref()?.level;
        self.level_target(entry, level.checked_add(1)?, selection)
    }

    /// Returns the qualified ID of the previous downgrade tier for the given asset, or `None`.
    ///
    /// Uses the same family or unfamilied-tier rules as [`Self::next_level`] at `level - 1`.
    pub fn prev_level(&self, qualified_id: &str, selection: u64) -> Option<&str> {
        let entry = self.entries.get(qualified_id)?;
        let level = entry.manifest.building.as_ref()?.level;
        if level <= 1 {
            return None;
        }
        self.level_target(entry, level - 1, selection)
    }

    // O(1) hash lookups; a family is explicit, so a member never falls back to unfamilied assets.
    // A family member changes level only to a member whose `retired_corner_side` is its own.
    fn level_target(&self, entry: &AssetEntry, level: u8, selection: u64) -> Option<&str> {
        let manifest = &entry.manifest;
        if let Some(asset_set) = manifest.asset_set.as_deref() {
            return self
                .upgrade_index
                .get(usize::from(level))?
                .get(asset_set)
                .map(String::as_str)
                .filter(|target| {
                    self.entries.get(*target).is_some_and(|target| {
                        target.manifest.building.is_some()
                            && target.retired_corner_side == entry.retired_corner_side
                    })
                });
        }
        let building = manifest.building.as_ref()?;
        if !building.is_zoned_private() {
            return None;
        }
        let tier =
            UnfamiliedTier::of(building, building.zone_type?, level, entry.retired_corner_side);
        let ids = self
            .unfamilied_tiers
            .get(building.density_key().unwrap_or("low"))?
            .get(&tier)?;
        ids.get((selection % ids.len() as u64) as usize)
            .map(String::as_str)
    }

    /// Returns one household slot for farms, otherwise the manifest's household capacity.
    ///
    /// Other buildings without declared housing, and unresolved assets, return zero.
    pub fn household_capacity(&self, qualified_id: &str) -> u32 {
        self.entries
            .get(qualified_id)
            .and_then(|entry| entry.manifest.building.as_ref())
            .map(|building| building.effective_household_capacity())
            .unwrap_or(0)
    }

    /// Returns the worker capacity declared by a building asset's manifest.
    ///
    /// Returns `0` if the asset is not a building or has no declared worker capacity.
    pub fn worker_capacity(&self, qualified_id: &str) -> u32 {
        self.entries
            .get(qualified_id)
            .and_then(|entry| entry.manifest.building.as_ref())
            .and_then(|building| building.worker_capacity)
            .unwrap_or(0)
    }

    /// Returns the authored economy-profile reference declared by a building asset.
    pub fn economy_profile(&self, qualified_id: &str) -> Option<&str> {
        self.entries
            .get(qualified_id)
            .and_then(|entry| entry.manifest.building.as_ref())
            .and_then(|building| building.economy_profile.as_deref())
    }

    /// Returns the authored service class for an explicit service building asset.
    pub fn service_class(&self, qualified_id: &str) -> Option<&str> {
        self.entries
            .get(qualified_id)
            .and_then(|entry| entry.manifest.building.as_ref())
            .and_then(declared_service_class)
    }

    /// Returns the authored extractor resource id for an explicit industry building asset.
    pub fn extractor_resource(&self, qualified_id: &str) -> Option<&str> {
        self.entries
            .get(qualified_id)
            .and_then(|entry| entry.manifest.building.as_ref())
            .and_then(|building| building.extractor.as_ref())
            .map(|extractor| extractor.resource.trim())
            .filter(|resource| !resource.is_empty())
    }

    /// Returns the authored field resource id for an explicit agricultural building asset.
    pub fn field_resource(&self, qualified_id: &str) -> Option<&str> {
        self.entries
            .get(qualified_id)
            .and_then(|entry| entry.manifest.building.as_ref())
            .and_then(|building| building.field.as_ref())
            .map(|field| field.resource.trim())
            .filter(|resource| !resource.is_empty())
    }

    /// Returns whether the asset is an explicitly placed resource extractor.
    pub fn is_resource_extractor_asset(&self, qualified_id: &str) -> bool {
        self.entries
            .get(qualified_id)
            .and_then(|entry| entry.manifest.building.as_ref())
            .is_some_and(|building| {
                building.placement_mode == PlacementMode::Explicit
                    && self.extractor_resource(qualified_id).is_some()
            })
    }

    /// Returns whether the asset is an explicitly placed field producer.
    pub fn is_field_producer_asset(&self, qualified_id: &str) -> bool {
        self.entries
            .get(qualified_id)
            .and_then(|entry| entry.manifest.building.as_ref())
            .is_some_and(|building| building.is_field_producer())
    }

    /// Returns whether the asset is an explicit industry building that owns a player area.
    pub fn is_industry_area_asset(&self, qualified_id: &str) -> bool {
        self.is_resource_extractor_asset(qualified_id) || self.is_field_producer_asset(qualified_id)
    }

    /// Returns whether the asset is a processor the player places and a private owner runs
    /// (`ECON-66`). It has no drawn area, so [`Self::is_industry_area_asset`] leaves it out.
    pub fn is_placed_business_asset(&self, qualified_id: &str) -> bool {
        self.entries
            .get(qualified_id)
            .and_then(|entry| entry.manifest.building.as_ref())
            .is_some_and(|building| building.private_business)
    }

    /// What the player draws for an asset of the Industry menu, and the resource it yields there:
    /// `("extractor", resource)` for a mine's area, `("field", resource)` for a farm's, and
    /// `("none", "")` for a placed business ([`Self::is_placed_business_asset`]); `None` for an
    /// asset the menu does not hold. O(1).
    pub fn industry_area_kind(&self, qualified_id: &str) -> Option<(&'static str, &str)> {
        if self.is_placed_business_asset(qualified_id) {
            return Some(("none", ""));
        }
        if !self.is_industry_area_asset(qualified_id) {
            return None;
        }
        (self.extractor_resource(qualified_id).map(|resource| ("extractor", resource)))
            .or_else(|| (self.field_resource(qualified_id)).map(|resource| ("field", resource)))
    }

    /// Returns whether the asset is an explicitly placed city-service building.
    pub fn is_city_service_asset(&self, qualified_id: &str) -> bool {
        self.entries
            .get(qualified_id)
            .and_then(|entry| entry.manifest.building.as_ref())
            .is_some_and(|building| {
                building.placement_mode == PlacementMode::Explicit
                    && declared_service_class(building).is_some()
            })
    }

    /// Returns floor area per household; farms default to a 120 m² farmhouse when unspecified.
    pub fn flat_size_m2(&self, qualified_id: &str) -> f32 {
        self.entries
            .get(qualified_id)
            .and_then(|entry| entry.manifest.building.as_ref())
            .map(|building| building.effective_flat_size_m2())
            .unwrap_or(0.0)
    }

    /// Returns the entry for a qualified ID, or `None` if not registered.
    pub fn get(&self, qualified_id: &str) -> Option<&AssetEntry> {
        self.entries.get(qualified_id)
    }

    /// The name the player reads for a qualified ID; empty if not registered.
    pub fn display_name(&self, qualified_id: &str) -> &str {
        self.get(qualified_id)
            .map_or("", |entry| entry.manifest.display_name.as_str())
    }

    /// Returns all qualified IDs for building assets of the given zone type.
    ///
    /// `zone_class` is the [`ZoneClass`] discriminant (0 = Residential … 4 = Mixed).
    /// Returns an empty slice if the zone has no registered building assets.
    pub fn buildings_for_zone(&self, zone_class: ZoneClass) -> &[String] {
        &self.by_zone[zone_class as usize]
    }

    /// Returns all qualified IDs for building assets of one `(zone_type, density)` pair.
    pub fn buildings_for_zone_density(&self, zone_class: ZoneClass, density: &str) -> &[String] {
        self.by_zone_density[zone_class as usize]
            .get(density)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// Returns the lot footprint in zoning cells `(width, depth)` for an asset.
    ///
    /// Falls back to `(1, 1)` if the asset is unknown or is not a building.
    pub fn lot_size(&self, qualified_id: &str) -> (usize, usize) {
        if let Some(entry) = self.entries.get(qualified_id)
            && let Some(bd) = &entry.manifest.building
        {
            return (bd.lot_width_cells as usize, bd.lot_depth_cells as usize);
        }
        (1, 1)
    }

    /// Returns `true` if no assets have been registered.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Total number of registered assets across all packs.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Iterates all qualified IDs currently in the registry.
    pub fn qualified_ids(&self) -> impl Iterator<Item = &str> {
        self.entries.keys().map(String::as_str)
    }

    /// Removes all entries and clears all secondary indices.
    pub fn clear(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.entries.clear();
        for list in &mut self.by_zone {
            list.clear();
        }
        for densities in &mut self.by_zone_density {
            densities.clear();
        }
        self.upgrade_index.clear();
        self.unfamilied_tiers.clear();
        self.line_props.clear();
        self.yard_props.clear();
        self.lot_props.clear();
        self.lot_uses.clear();
        self.grave_rows.clear();
        self.yard_lamps.clear();
        self.has_pull_over = false;
    }

    /// Whether any building may have a pull-over (`[building.pull_over]`, `ECON-82`): the one test
    /// a city without one pays. O(1).
    pub(crate) fn has_pull_over(&self) -> bool {
        self.has_pull_over
    }

    /// The fence family a generated industrial plot's border is laid from (`docs/parcels.md`
    /// section 21.3, step 8, round P13v): of the families the registered line props make
    /// (`family_of`: a bay, a half bay, a post, gates), the one holding the lowest qualified id;
    /// `None` when none is registered, and the plot keeps its hedge. O(line props log line props).
    pub(crate) fn fence_family(&self) -> Option<crate::assets::LineFamily> {
        let mut by_family: std::collections::BTreeMap<&str, Vec<(&str, &AssetManifest)>> =
            std::collections::BTreeMap::new();
        for id in &self.line_props {
            let Some(entry) = self.entries.get(id) else {
                continue;
            };
            if let Some(line) = entry.manifest.prop_line() {
                by_family
                    .entry(line.family.as_str())
                    .or_default()
                    .push((id.as_str(), &entry.manifest));
            }
        }
        // the ids are visited sorted, so each family's first member is its lowest id
        (by_family.values())
            .filter_map(|members| Some((members[0].0, crate::assets::family_of(members)?)))
            .min_by(|a, b| a.0.cmp(b.0))
            .map(|(_, family)| family)
    }

    /// The registered yard props (`docs/parcels.md` section 21.33, round P13x), by qualified id,
    /// sorted, the houses' first and the lot props (`PARCEL-92`) after them: a plot's props name
    /// one by its index here (the rows' piece code). Every one is valid: an invalid
    /// `[prop.yard]` refuses its manifest. O(1) to start.
    pub(crate) fn yard_prop_ids(&self) -> impl Iterator<Item = &str> {
        (self.yard_props.iter().chain(&self.lot_props)).map(String::as_str)
    }

    /// Whether a prop of a house's back yard is registered, and whether a lot prop is. O(1).
    pub(crate) fn holds_yard_props(&self) -> (bool, bool) {
        (!self.yard_props.is_empty(), !self.lot_props.is_empty())
    }

    /// The `use` rows of the lot props of the buildings' set `set`, sorted by slot, rank, asset
    /// id and row; empty for a set no prop names. O(log sets).
    pub(crate) fn lot_uses(&self, set: &str) -> &[crate::assets::LotUse] {
        self.lot_uses.get(set).map_or(&[], Vec::as_slice)
    }

    // Reads the lot props' `use` rows again: run where a yard prop came, went or changed, so the
    // indices past the houses' props hold. O(r log r) for the r rows of every lot prop.
    fn index_lot_uses(&mut self) {
        self.lot_uses.clear();
        for (index, id) in self.lot_props.iter().enumerate() {
            let Ok(prop) = u8::try_from(self.yard_props.len() + index) else {
                break;
            };
            let Some(yard) = self.entries.get(id).and_then(|e| e.manifest.prop_yard()) else {
                continue;
            };
            for row in &yard.uses {
                (self.lot_uses.entry(row.set.clone()).or_default())
                    .push(row.plan_row(prop, yard.kind()));
            }
        }
        // stable: a prop's rows of one slot and rank keep the manifest's order
        for rows in self.lot_uses.values_mut() {
            rows.sort_by_key(|u| (u.slot, u.rank, u.prop));
        }
    }

    /// The plan's numbers of the houses' yard props (no lot prop), in [`Self::yard_prop_ids`]'
    /// order, written into `out` (cleared): no allocation once `out` has grown. O(yard props).
    pub(crate) fn yard_kinds(&self, out: &mut Vec<crate::assets::YardKind>) {
        out.clear();
        for id in &self.yard_props {
            if let Some(yard) = self.entries.get(id).and_then(|e| e.manifest.prop_yard()) {
                out.push(yard.kind());
            }
        }
    }

    /// The lamps of the registered buildings' yard prop parts (`PARCEL-101`), each once, sorted by
    /// [`YardLamp::key`](crate::assets::asset::YardLamp). O(1).
    pub(crate) fn yard_lamps(&self) -> &[crate::assets::asset::YardLamp] {
        &self.yard_lamps
    }

    /// The registered grave rows (`PARCEL-98`) and log stacks (`ECON-82`), by qualified id,
    /// sorted. O(1) to start.
    pub(crate) fn grave_row_ids(&self) -> impl Iterator<Item = &str> {
        self.grave_rows.iter().map(String::as_str)
    }

    /// The grave rows of the placed building `entry`, planned on its lot (`PARCEL-98`,
    /// [`plan_grave_rows`](crate::assets::asset::plan_grave_rows)); `None` for a building without
    /// beds or whose beds lay no row. `O(R log R)` for the `R` rows, and one walk of the
    /// registered grave rows a prop.
    pub(crate) fn grave_plan(&self, entry: &AssetEntry) -> Option<GravePlan> {
        let beds = &entry.manifest.building.as_ref()?.grave_beds;
        if beds.is_empty() {
            return None;
        }
        let ids: Vec<String> = (crate::assets::asset::grave_props(beds).iter())
            .map(|id| format!("{}:{id}", entry.pack_id))
            .collect();
        let kinds: Vec<_> = (ids.iter())
            .map(|id| Some(self.entries.get(id)?.manifest.prop_grave_row()?.kind()))
            .collect();
        let props = (ids.iter().zip(&kinds)).map(|(id, kind)| self.bed_code(id, *kind)).collect();
        let entrance = entry.manifest.main_entrance_xz();
        let rows = crate::assets::asset::plan_grave_rows(beds, &kinds, entrance);
        (!rows.is_empty()).then_some(GravePlan { rows, props, low: Vec::new() })
    }

    // The bed prop `id`'s place among the registered ones and its cell's width, metres. O(bed
    // props registered).
    fn bed_code(&self, id: &str, kind: Option<crate::assets::asset::GraveKind>) -> Option<(u32, f32)> {
        let index = self.grave_rows.iter().position(|other| other == id)?;
        Some((index as u32, kind?.cell_mm[0] as f32 / 1000.0))
    }

    /// The log stacks of the placed building `entry`, planned on its pile bed (`ECON-82`,
    /// [`plan_pile`](crate::assets::asset::plan_pile)); `None` for a building without one or whose
    /// bed holds no stack. O(bed props registered).
    pub(crate) fn pile_plan(&self, entry: &AssetEntry) -> Option<GravePlan> {
        let bed = entry.manifest.building.as_ref()?.pile_bed.as_ref()?;
        let (front, _) = entry.manifest.front_edge()?;
        let ids = [&bed.stack, &bed.low].map(|id| format!("{}:{id}", entry.pack_id));
        let kinds = ids.each_ref().map(|id| {
            Some(self.entries.get(id)?.manifest.prop_log_stack()?.kind())
        });
        let [rows, low] =
            crate::assets::asset::plan_pile(bed, kinds, front, entry.manifest.driveway_xz())?;
        let props = (ids.iter().zip(kinds))
            .map(|(id, kind)| self.bed_code(id, kind.map(|(_, kind)| kind)))
            .collect();
        Some(GravePlan { rows, props, low })
    }

    /// What fills the beds of the placed building `entry`: a cemetery's grave rows or a log
    /// landing's stacks. The bounds of [`Self::grave_plan`] and [`Self::pile_plan`].
    pub(crate) fn bed_plan(&self, entry: &AssetEntry) -> Option<GravePlan> {
        self.grave_plan(entry).or_else(|| self.pile_plan(entry))
    }

    /// The graves the building `qualified_id` holds: the sum over its planned rows, 0 for a
    /// building without beds (`PARCEL-98`). `O(R log R)`: read it when an asset is resolved, not
    /// in a tick.
    pub fn graves(&self, qualified_id: &str) -> u32 {
        (self.get(qualified_id))
            .and_then(|entry| self.grave_plan(entry))
            .map_or(0, |plan| plan.rows.len() as u32 * crate::assets::asset::GRAVES_A_ROW)
    }

    /// Revision of asset registration/removal, including replacement of an existing manifest.
    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }

    /// Marks every product derived from the registry as stale without changing an asset, as a
    /// world load needs: another city's caches must not pass for this one's.
    pub(crate) fn touch(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }
}

// A blank or `none` service class declares an ordinary building.
fn declared_service_class(building: &BuildingData) -> Option<&str> {
    building.service_class.as_deref().filter(|service_class| {
        let service_class = service_class.trim();
        !service_class.is_empty() && service_class != "none"
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::AssetManifest;
    use crate::assets::asset::{
        Anchor, AnchorType, BuildingData, MeshPart, PlacementMode, ZoneClass,
    };

    fn make_building_manifest(asset_id: &str, zone: ZoneClass, w: u16, d: u16) -> AssetManifest {
        let (household_capacity, worker_capacity) = match zone {
            ZoneClass::Residential => (Some(6), None),
            ZoneClass::Commercial | ZoneClass::Industrial | ZoneClass::Office => (None, Some(4)),
            ZoneClass::Mixed => (Some(4), Some(2)),
        };
        AssetManifest {
            asset_id: asset_id.to_owned(),
            display_name: "Test Building".to_owned(),
            asset_set: None,
            tags: vec![],
            thumbnail: None,
            icon: None,
            lods: vec![],
            mesh_parts: vec![MeshPart::single_lod0("main", "lod0.glb")],
            anchors: vec![Anchor {
                anchor_type: AnchorType::Entrance,
                name: "main".to_owned(),
                position: [0.0; 3],
                forward: [0.0, 0.0, 1.0],
                width_m: None,
                length_m: None,
                vehicle_class: None,
                exit: None,
                route_in: Vec::new(),
                route_out: Vec::new(),
                stand: None,
                street: None,
                steps: Vec::new(),
            }],
            site_surfaces: vec![],
            building: Some(BuildingData {
                window_brightness: 3.0,
                appearance: None,
                flat_size_m2: None,
                placement_mode: PlacementMode::ZonedPrivate,
                zone_type: Some(zone),
                density: Some("low".to_owned()),
                lot_width_cells: w,
                lot_depth_cells: d,
                frontage_forward: None,
                min_zone_width_cells: None,
                min_zone_depth_cells: None,
                level: 1,
                household_capacity,
                worker_capacity,
                service_class: None,
                economy_profile: None,
                extractor: None,
                field: None,
                yard_hedge: None,
                yard_planting: Vec::new(),
                private_business: false,
                yard_set: None,
                grave_beds: Vec::new(),
                pile_bed: None,
                pull_over: None,
                corner_side: None,
            }),
            prop: None,
            vehicle: None,
            character: None,
        }
    }

    #[test]
    fn register_and_get() {
        let mut reg = AssetRegistry::new();
        let m = make_building_manifest("building.residential.house", ZoneClass::Residential, 3, 2);
        reg.register("base", m, String::new());

        let entry = reg
            .get("base:building.residential.house")
            .expect("should be registered");
        assert_eq!(entry.pack_id, "base");
        assert_eq!(entry.manifest.asset_id, "building.residential.house");
    }

    #[test]
    fn lot_size_returns_manifest_dimensions() {
        let mut reg = AssetRegistry::new();
        reg.register(
            "base",
            make_building_manifest("b.res.big", ZoneClass::Residential, 5, 4),
            String::new(),
        );
        assert_eq!(reg.lot_size("base:b.res.big"), (5, 4));
    }

    #[test]
    fn lot_size_falls_back_to_one_one_for_unknown() {
        let reg = AssetRegistry::new();
        assert_eq!(reg.lot_size("nonexistent:asset"), (1, 1));
    }

    #[test]
    fn buildings_for_zone_returns_sorted_ids() {
        let mut reg = AssetRegistry::new();
        reg.register(
            "base",
            make_building_manifest("b.res.c", ZoneClass::Residential, 1, 1),
            String::new(),
        );
        reg.register(
            "base",
            make_building_manifest("b.res.a", ZoneClass::Residential, 2, 1),
            String::new(),
        );
        reg.register(
            "base",
            make_building_manifest("b.res.b", ZoneClass::Residential, 1, 2),
            String::new(),
        );
        reg.register(
            "base",
            make_building_manifest("b.com.x", ZoneClass::Commercial, 1, 1),
            String::new(),
        );

        let res = reg.buildings_for_zone(ZoneClass::Residential);
        assert_eq!(res, ["base:b.res.a", "base:b.res.b", "base:b.res.c"]);

        let com = reg.buildings_for_zone(ZoneClass::Commercial);
        assert_eq!(com, ["base:b.com.x"]);

        // Zone with no assets returns empty.
        assert!(reg.buildings_for_zone(ZoneClass::Industrial).is_empty());
    }

    #[test]
    fn registering_all_is_registering_one_by_one() {
        let packs = concat!(env!("CARGO_MANIFEST_DIR"), "/../godot/bootstrap/mods");
        let mut entries: Vec<_> = (1..=4)
            .map(|level| {
                let mut house = make_building_manifest("b.res.house", ZoneClass::Residential, 2, 2);
                house.asset_set = (level % 2 == 0).then(|| "family".to_owned());
                ("base".to_owned(), house, format!("dir{level}"))
            })
            .collect();
        for pack in crate::assets::scanner::scan_pack_dir(std::path::Path::new(packs)).packs {
            let id = pack.pack.pack_id;
            entries.extend(pack.assets.into_iter().map(|(asset, dir)| (id.clone(), asset, dir)));
        }
        let (mut one, mut all) = (AssetRegistry::new(), AssetRegistry::new());
        for (pack, manifest, dir) in entries.clone() {
            one.register(&pack, manifest, dir);
        }
        all.register_all(entries);
        assert_eq!((one.len(), one.revision()), (all.len(), all.revision()));
        assert_eq!(one.by_zone, all.by_zone);
        for (id, entry) in &one.entries {
            assert_eq!(format!("{entry:?}"), format!("{:?}", all.entries[id]));
        }
    }

    #[test]
    fn register_replaces_existing_entry() {
        let mut reg = AssetRegistry::new();
        reg.register(
            "base",
            make_building_manifest("b.res.house", ZoneClass::Residential, 1, 1),
            String::new(),
        );
        reg.register(
            "base",
            make_building_manifest("b.res.house", ZoneClass::Residential, 4, 3),
            String::new(),
        );
        // Only one entry, no duplicates in zone list.
        assert_eq!(reg.len(), 1);
        assert_eq!(reg.buildings_for_zone(ZoneClass::Residential).len(), 1);
        assert_eq!(reg.lot_size("base:b.res.house"), (4, 3));
    }

    #[test]
    fn replacement_removes_old_zone_density_and_family_membership() {
        let mut reg = AssetRegistry::new();
        let mut house = make_building_manifest("building", ZoneClass::Residential, 2, 2);
        house.asset_set = Some("old".to_owned());
        reg.register("base", house.clone(), String::new());
        let revision = reg.revision();
        let mut replacement = house;
        replacement.asset_set = Some("new".to_owned());
        let building = replacement.building.as_mut().unwrap();
        building.zone_type = Some(ZoneClass::Commercial);
        building.density = Some("high".to_owned());
        building.level = 2;
        reg.register("base", replacement.clone(), String::new());
        assert_ne!(reg.revision(), revision);
        assert!(reg.buildings_for_zone(ZoneClass::Residential).is_empty());
        assert!(
            reg.buildings_for_zone_density(ZoneClass::Residential, "low")
                .is_empty()
        );
        assert!(
            reg.upgrade_index
                .iter()
                .all(|families| !families.contains_key("old"))
        );
        assert_eq!(
            reg.buildings_for_zone_density(ZoneClass::Commercial, "high"),
            ["base:building"]
        );
        assert_eq!(
            reg.upgrade_index
                .get(2)
                .and_then(|families| families.get("new"))
                .map(String::as_str),
            Some("base:building")
        );

        replacement.building = None;
        reg.register("base", replacement, String::new());
        assert!(reg.buildings_for_zone(ZoneClass::Commercial).is_empty());
        assert!(
            reg.buildings_for_zone_density(ZoneClass::Commercial, "high")
                .is_empty()
        );
        assert!(reg.upgrade_index.is_empty());
    }

    #[test]
    fn len_and_is_empty() {
        let mut reg = AssetRegistry::new();
        assert!(reg.is_empty());
        reg.register(
            "base",
            make_building_manifest("b.res.x", ZoneClass::Residential, 1, 1),
            String::new(),
        );
        assert!(!reg.is_empty());
        assert_eq!(reg.len(), 1);
    }

    #[test]
    fn upgrade_chain_handles_endpoints_and_replaced_family_slots() {
        let mut reg = AssetRegistry::new();
        for level in [1, 2, 254, 255] {
            let mut manifest =
                make_building_manifest(&format!("tier_{level}"), ZoneClass::Residential, 2, 2);
            manifest.asset_set = Some("family".to_owned());
            manifest.building.as_mut().unwrap().level = level;
            manifest.validate().unwrap();
            reg.register("base", manifest, String::new());
        }
        assert_eq!(reg.next_level("base:tier_1", 0), Some("base:tier_2"));
        assert_eq!(reg.prev_level("base:tier_2", 0), Some("base:tier_1"));
        assert_eq!(reg.prev_level("base:tier_1", 0), None);
        assert_eq!(reg.next_level("base:tier_2", 0), None);
        assert_eq!(reg.next_level("base:tier_254", 0), Some("base:tier_255"));
        assert_eq!(reg.prev_level("base:tier_255", 0), Some("base:tier_254"));
        assert_eq!(reg.next_level("base:tier_255", 0), None);

        let mut alternative = reg.get("base:tier_2").unwrap().manifest.clone();
        alternative.asset_id = "alternative".to_owned();
        reg.register("base", alternative, String::new());
        let mut replaced = reg.get("base:tier_2").unwrap().manifest.clone();
        replaced.asset_set = Some("other".to_owned());
        reg.register("base", replaced, String::new());
        assert_eq!(reg.next_level("base:tier_1", 0), Some("base:alternative"));
        assert_eq!(reg.prev_level("base:tier_2", 0), None);
    }

    #[test]
    fn unfamilied_assets_change_level_within_matching_tier_pools() {
        let mut reg = AssetRegistry::new();
        let mut register = |id: &str, zone, (w, d), density: &str, level, set: Option<&str>| {
            let mut manifest = make_building_manifest(id, zone, w, d);
            manifest.asset_set = set.map(str::to_owned);
            let building = manifest.building.as_mut().unwrap();
            building.level = level;
            building.density = Some(density.to_owned());
            manifest.validate().unwrap();
            reg.register("base", manifest, String::new());
        };
        let house = ZoneClass::Residential;
        register("house_a", house, (2, 2), "low", 1, None);
        register("house_b", house, (2, 2), "low", 1, None);
        register("villa_a", house, (2, 2), "low", 2, None);
        register("villa_b", house, (2, 2), "low", 2, None);
        // Family members, other footprints, densities and zones never join the pool.
        register("family_2", house, (2, 2), "low", 2, Some("family"));
        register("wide_2", house, (3, 2), "low", 2, None);
        register("dense_2", house, (2, 2), "high", 2, None);
        register("shop_2", ZoneClass::Commercial, (2, 2), "low", 2, None);
        register("family_1", house, (2, 2), "low", 1, Some("family"));
        register("lonely_1", house, (2, 2), "low", 1, Some("lonely"));

        let ups: Vec<_> = (0..4)
            .map(|key| reg.next_level("base:house_a", key))
            .collect();
        assert_eq!(
            ups,
            [
                Some("base:villa_a"),
                Some("base:villa_b"),
                Some("base:villa_a"),
                Some("base:villa_b")
            ]
        );
        assert_eq!(
            reg.next_level("base:house_a", 7),
            reg.next_level("base:house_a", 7)
        );
        assert_eq!(reg.prev_level("base:villa_b", 1), Some("base:house_b"));
        assert_eq!(reg.prev_level("base:house_a", 0), None);
        assert_eq!(reg.next_level("base:villa_a", 0), None);
        assert_eq!(reg.next_level("base:wide_2", 0), None);
        assert_eq!(reg.prev_level("base:wide_2", 0), None);
        assert_eq!(reg.next_level("base:family_1", 1), Some("base:family_2"));
        assert_eq!(reg.next_level("base:lonely_1", 0), None);

        // Joining a family leaves the pool; clearing the registry empties it.
        let mut moved = reg.get("base:villa_a").unwrap().manifest.clone();
        moved.asset_set = Some("villas".to_owned());
        reg.register("base", moved, String::new());
        assert_eq!(reg.next_level("base:house_a", 0), Some("base:villa_b"));
        reg.clear();
        assert!(reg.unfamilied_tiers.is_empty());
    }

    #[test]
    #[ignore = "isolated release benchmark for allocation-free registry lookups"]
    fn benchmark_asset_registry_lookups() {
        use std::hint::black_box;
        use std::time::Instant;

        for family_count in [128, 2048] {
            let mut registry = AssetRegistry::new();
            let mut queries = Vec::with_capacity(family_count);
            for family in 0..family_count {
                for level in [1, 2] {
                    let mut manifest = make_building_manifest(
                        &format!("family_{family}_tier_{level}"),
                        ZoneClass::Residential,
                        2,
                        2,
                    );
                    manifest.asset_set = Some(format!("family-{family}"));
                    manifest.building.as_mut().unwrap().level = level;
                    manifest.validate().unwrap();
                    registry.register("base", manifest, String::new());
                }
                queries.push((
                    format!("base:family_{family}_tier_1"),
                    format!("base:family_{family}_tier_2"),
                ));
            }
            for (low, high) in &queries {
                assert_eq!(registry.next_level(low, 0), Some(high.as_str()));
                assert_eq!(registry.prev_level(high, 0), Some(low.as_str()));
            }
            let ids = registry.buildings_for_zone_density(ZoneClass::Residential, "low");
            assert_eq!(ids.len(), family_count * 2);
            assert!(ids.windows(2).all(|pair| pair[0] < pair[1]));

            let mut samples = Vec::with_capacity(11);
            for sample in 0..14 {
                let start = Instant::now();
                for _ in 0..64 {
                    for (low, high) in &queries {
                        black_box(registry.next_level(black_box(low), 0));
                        black_box(registry.prev_level(black_box(high), 0));
                        black_box(registry.buildings_for_zone_density(
                            black_box(ZoneClass::Residential),
                            black_box("low"),
                        ));
                    }
                }
                let ns_per_triplet =
                    start.elapsed().as_secs_f64() * 1.0e9 / (queries.len() * 64) as f64;
                if sample >= 3 {
                    samples.push(ns_per_triplet);
                }
            }
            samples.sort_by(f64::total_cmp);
            eprintln!(
                "asset_registry_lookup families={family_count} assets={} median_ns_per_triplet={:.3}",
                registry.len(),
                samples[samples.len() / 2]
            );
        }
    }

    #[test]
    fn clear_empties_registry_and_indices() {
        let mut reg = AssetRegistry::new();
        reg.register(
            "base",
            make_building_manifest("b.res.x", ZoneClass::Residential, 1, 1),
            String::new(),
        );
        reg.clear();
        assert!(reg.is_empty());
        assert!(reg.buildings_for_zone(ZoneClass::Residential).is_empty());
    }

    // `BUILD-06` round F1: each building of the pack folder in `METRUM_WALLS_PACK` registered
    // with its `LOD0` bounds read as the tool reads them; the walls' and the door way's
    // derivation per asset, the median of 21 runs each. Skipped without the variable.
    #[test]
    #[ignore = "release timing: METRUM_WALLS_PACK=<pack> cargo test --release --lib benchmark_registry_walls_per_asset -- --ignored --nocapture"]
    fn benchmark_registry_walls_per_asset() {
        let Ok(pack) = std::env::var("METRUM_WALLS_PACK") else {
            return;
        };
        let mut folders: Vec<_> = std::fs::read_dir(std::path::Path::new(&pack).join("assets"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        folders.sort();
        let heights = crate::simulation::parking::validation::ProofClass::ALL
            .map(|class| class.proof().clear_height);
        let median = |run: &dyn Fn()| {
            let mut samples: Vec<f64> = (0..21)
                .map(|_| {
                    let start = std::time::Instant::now();
                    run();
                    start.elapsed().as_secs_f64() * 1e3
                })
                .collect();
            samples.sort_unstable_by(f64::total_cmp);
            samples[10]
        };
        for folder in folders {
            let Ok(text) = std::fs::read_to_string(folder.join("asset.toml")) else {
                continue;
            };
            let Ok(mut manifest) = text.parse::<AssetManifest>() else {
                continue;
            };
            if manifest.building.is_none() {
                continue;
            }
            for part in &mut manifest.mesh_parts {
                let lod = folder.join(&part.lods[0].file);
                part.imported_bounds =
                    crate::assets::authoring::glb_bounds::glb_bounds(&lod).ok();
            }
            let walls_ms = median(&|| {
                std::hint::black_box(crate::assets::asset::walls::asset_walls(
                    &manifest.mesh_parts,
                    heights,
                ));
            });
            let way_ms = median(&|| {
                std::hint::black_box(crate::simulation::buildings::walk_plan::door_way(&manifest));
            });
            let footprints = manifest.mesh_parts.iter().filter(|p| !p.footprint.is_empty()).count();
            println!(
                "REGISTRY_WALLS asset={} parts={} footprints={footprints} walls_ms={walls_ms:.4} door_way_ms={way_ms:.4}",
                manifest.asset_id,
                manifest.mesh_parts.len()
            );
        }
    }
}
