// SPDX-License-Identifier: GPL-3.0-or-later

//! Field-production sites owned by explicit agricultural buildings.
//!
//! Farms are renewable producers: a placed farm owns one player-drawn field
//! polygon, and the polygon area scales the authored profile yield. Unlike
//! extraction sites, fields do not snapshot or deplete a map-authored resource
//! deposit.
//!
//! A log landing (`ECON-82`) is a farm whose resource is harvested from standing forest: its
//! plants stay, roads may cross its area and only the forested share of it yields.

mod clearance;
pub(crate) mod felling;
pub(crate) mod forest;
mod spurs;
pub(crate) use clearance::{FieldClearanceIndex, PolygonFootprint};
pub(crate) use forest::ForestGround;
pub(crate) use spurs::Spur;

use crate::simulation::core::config::WorldConfig;
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::economy::definitions::{
    EconomyProfileRuntimeKind, RuntimeEconomyCatalog, load_runtime_economy_catalog,
};
use crate::simulation::economy::households::{
    OPERATIONAL_HOURS_PER_DAY, building_operation_factors, consume_hourly_production_inputs,
    scaled_output_buffer_capacity_units_for_building,
};
use crate::simulation::extraction::{validate_player_polygon, validate_polygon_near_building};
use crate::simulation::network::roadbed::RoadbedSystem;
use crate::simulation::work_area::{
    WorkAreaKind, explicit_work_area_scale, remove_work_area_owner,
    top_up_explicit_work_area_startup_budget,
};
use godot::prelude::Vector2;

/// Maximum accepted gap from the farm footprint to its field polygon.
pub(crate) const FIELD_POLYGON_LINK_DISTANCE_M: f32 = 10.0;

const MIN_FIELD_POLYGON_AREA_M2: f32 = 100.0;

/// One placed agricultural field and its owning farm building.
#[derive(Clone, Debug)]
pub(crate) struct FieldSite {
    /// Building index that owns this field polygon.
    pub(crate) building_idx: usize,
    /// Authored economy resource id grown by this field, such as `"grain"`.
    pub(crate) resource_id: String,
    /// Player-authored world-space polygon in metres, using `(x, z)`.
    pub(crate) polygon_world: Vec<Vector2>,
    /// Cached unsigned field polygon area in square metres.
    pub(crate) area_m2: f32,
    /// The part of the area that yields, in square metres: all of a sown field, the forested
    /// share of a forest area as it was when last drawn or edited. Output, jobs, upkeep and
    /// storage scale with it.
    pub(crate) productive_m2: f32,
    /// The day the area was first drawn; an edit keeps it.
    pub(crate) opened_day: u32,
}

/// The world a drawn field is validated against, beside the buildings and the land.
#[derive(Clone, Copy)]
pub(crate) struct FieldGround<'a> {
    /// The world's extent.
    pub(crate) config: &'a WorldConfig,
    /// The road surfaces a sown field may not cover.
    pub(crate) roads: &'a RoadbedSystem,
    /// What a forest area is surveyed on.
    pub(crate) forest: ForestGround<'a>,
}

/// The accepted size of a drawn field in square metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FieldArea {
    /// The polygon's area.
    pub(crate) area_m2: f32,
    /// The part of it that yields ([`FieldSite::productive_m2`]).
    pub(crate) productive_m2: f32,
}

/// Result returned after creating or replacing a field polygon.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FieldSiteSummary {
    /// Accepted field area in square metres.
    pub(crate) area_m2: f32,
    /// The farm's index after the commit: the land a field takes may demolish buildings, whose
    /// swap-removes move it (`ZONE-11`).
    pub(crate) building_idx: usize,
}

/// Runtime agricultural field state for explicit field-producing buildings.
#[derive(Clone, Debug, Default)]
pub(crate) struct AgricultureSystem {
    // Unique, ascending owner indices support lookup and shared swap-remove repair.
    sites: Vec<FieldSite>,
    visual_revision: u64,
}

impl AgricultureSystem {
    /// Creates an empty agriculture system.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Restores field sites from persistence after validation.
    pub(crate) fn from_sites(mut sites: Vec<FieldSite>) -> Self {
        sites.sort_unstable_by_key(|site| site.building_idx);
        let visual_revision = u64::from(!sites.is_empty());
        Self {
            sites,
            visual_revision,
        }
    }

    /// Returns all committed field sites.
    pub(crate) fn sites(&self) -> &[FieldSite] {
        &self.sites
    }

    /// Monotonic visual-state revision for committed field overlay refreshes.
    pub(crate) fn visual_revision(&self) -> u64 {
        self.visual_revision
    }

    /// Clears all field sites.
    pub(crate) fn clear(&mut self) {
        if self.sites.is_empty() {
            return;
        }
        self.sites.clear();
        self.bump_visual_revision();
    }

    /// Returns the field site attached to one building, if present.
    pub(crate) fn site_for_building(&self, building_idx: usize) -> Option<&FieldSite> {
        self.sites
            .binary_search_by_key(&building_idx, |site| site.building_idx)
            .ok()
            .map(|idx| &self.sites[idx])
    }

    /// Removes sites for a swap-removed building and remaps the moved last building.
    pub(crate) fn remove_building_after_swap_remove(
        &mut self,
        removed_building_idx: usize,
        last_building_idx_before_remove: usize,
    ) {
        if remove_work_area_owner(
            &mut self.sites,
            removed_building_idx,
            last_building_idx_before_remove,
            |site| site.building_idx,
            |site, owner| site.building_idx = owner,
        ) {
            self.bump_visual_revision();
        }
    }

    /// Restores field sites affected by undoing one swap-remove building deletion.
    pub(crate) fn restore_sites_after_building_removal_undo(
        &mut self,
        restored_building_idx: usize,
        last_building_idx_before_remove: usize,
        restored_sites: Vec<FieldSite>,
        allocator: &mut BuildingAllocator,
    ) {
        for idx in [restored_building_idx, last_building_idx_before_remove] {
            allocator.field_clearance_mut().set(idx, &[]);
            if allocator.forest_clearance.has_field(idx) {
                allocator.drawn_field_mut(true).set(idx, &[]);
            }
        }
        for site in &restored_sites {
            allocator
                .drawn_field_mut(is_forest(&site.resource_id))
                .set(site.building_idx, &site.polygon_world);
        }
        self.sites.retain(|site| {
            site.building_idx != restored_building_idx
                && site.building_idx != last_building_idx_before_remove
        });
        self.sites.extend(restored_sites);
        self.sites.sort_unstable_by_key(|site| site.building_idx);
        self.bump_visual_revision();
    }

    /// Commits or replaces the field polygon for one placed field-producing building, validated
    /// as [`Self::validate_site`] does with `land`; nothing is written on a refusal. `day` is
    /// today, the opening day of a first polygon.
    pub(crate) fn commit_site(
        &mut self,
        building_idx: usize,
        polygon_world: Vec<Vector2>,
        allocator: &mut BuildingAllocator,
        ground: FieldGround<'_>,
        day: u32,
        land: impl FnOnce(&PolygonFootprint<'static>) -> Result<Vec<usize>, String>,
    ) -> Result<FieldSiteSummary, String> {
        let FieldArea {
            area_m2,
            productive_m2,
        } = self.validate_site(building_idx, &polygon_world, allocator, ground, land)?;
        let building = allocator
            .buildings
            .get(building_idx)
            .ok_or_else(|| "field building does not exist".to_owned())?;
        let resource_id = allocator
            .registry
            .field_resource(&building.asset_id)
            .ok_or_else(|| "selected building is not a field producer".to_owned())?
            .to_owned();
        let position = self
            .sites
            .binary_search_by_key(&building_idx, |site| site.building_idx);
        let had_site = position.is_ok();
        allocator
            .drawn_field_mut(is_forest(&resource_id))
            .set(building_idx, &polygon_world);
        let site = FieldSite {
            building_idx,
            resource_id,
            polygon_world,
            area_m2,
            productive_m2,
            opened_day: position.map_or(day, |idx| self.sites[idx].opened_day),
        };
        match position {
            Ok(idx) => self.sites[idx] = site,
            Err(idx) => self.sites.insert(idx, site),
        }
        self.bump_visual_revision();
        let area_scale = explicit_work_area_scale(productive_m2);
        allocator.set_work_area_scale(building_idx, area_scale);
        if let Some(building) = allocator.buildings.get_mut(building_idx)
            && !had_site
            && let Ok(catalog) = load_runtime_economy_catalog()
        {
            top_up_explicit_work_area_startup_budget(building, catalog.as_ref(), area_scale);
        }

        Ok(FieldSiteSummary {
            area_m2,
            building_idx,
        })
    }

    /// Validates geometry, farm attachment and land-use clearance without changing the saved
    /// field: `land` judges the land under the polygon (`ZONE-11`: another field, an extraction
    /// area or a placed building's lot refuses, the farm's own field and lot excepted; the
    /// answer is the buildings the field will demolish, descending), then the building sites
    /// and roads it may not cover ([`work_area_clearance`]; a forest area may cover roads), then
    /// the profile's minimum on what yields. A forest area (`ECON-82`) is also refused with no
    /// forest under it and where a compartment lies too far from every road
    /// ([`forest`]); a road removed later refuses nothing.
    pub(crate) fn validate_site(
        &self,
        building_idx: usize,
        polygon_world: &[Vector2],
        allocator: &BuildingAllocator,
        ground: FieldGround<'_>,
        land: impl FnOnce(&PolygonFootprint<'static>) -> Result<Vec<usize>, String>,
    ) -> Result<FieldArea, String> {
        let building = allocator
            .buildings
            .get(building_idx)
            .ok_or_else(|| "field building does not exist".to_owned())?;
        if !allocator
            .registry
            .is_field_producer_asset(&building.asset_id)
        {
            return Err("selected building is not a field producer".to_owned());
        }
        let catalog = load_runtime_economy_catalog()?;
        let profile = catalog
            .profile_by_runtime_id(building.economy_profile_runtime_id)
            .ok_or_else(|| "field economy profile is unavailable".to_owned())?;
        let kind = if profile.harvests_forest {
            WorkAreaKind::Forest
        } else {
            WorkAreaKind::Field
        };
        let label = kind.label();
        let area_m2 = validate_player_polygon(polygon_world, label, MIN_FIELD_POLYGON_AREA_M2)?;
        let site = allocator
            .building_sites
            .get(building_idx)
            .ok_or_else(|| "farm building site does not exist".to_owned())?;
        validate_polygon_near_building(
            &site.lot_footprint_world,
            polygon_world,
            label,
            FIELD_POLYGON_LINK_DISTANCE_M,
        )?;
        let footprint = PolygonFootprint::new(polygon_world);
        let config = ground.config;
        if footprint.min.x < -config.width_m * 0.5
            || footprint.max.x > config.width_m * 0.5
            || footprint.min.y < -config.height_m * 0.5
            || footprint.max.y > config.height_m * 0.5
        {
            return Err(format!("{label} must remain inside the world"));
        }
        let taken = land(&footprint)?;
        let covers_no_road = (kind == WorkAreaKind::Field).then_some(ground.roads);
        work_area_clearance(&footprint, label, allocator, covers_no_road, &taken)?;
        let mut productive_m2 = area_m2;
        if kind == WorkAreaKind::Forest {
            productive_m2 = ground.forest.productive_m2(&footprint, area_m2);
            if productive_m2 <= 0.0 {
                return Err("there is no forest under this area".to_owned());
            }
            let far = ground.forest.hectares_out_of_reach(&footprint);
            if far > 0.0 {
                return Err(format!(
                    "{far:.1} ha of this area's forest is more than {:.0} m from a road",
                    forest::FORWARDING_REACH_M
                ));
            }
        }
        profile.validate_field_area(productive_m2)?;
        Ok(FieldArea {
            area_m2,
            productive_m2,
        })
    }

    /// Rebuilds cached building work-area scales from committed field sites.
    pub(crate) fn apply_work_area_scales(&self, allocator: &mut BuildingAllocator) {
        allocator.field_clearance_mut().clear();
        if !allocator.forest_clearance.is_empty() {
            allocator.drawn_field_mut(true).clear();
        }
        for site in &self.sites {
            allocator
                .drawn_field_mut(is_forest(&site.resource_id))
                .set(site.building_idx, &site.polygon_world);
            allocator.set_work_area_scale(
                site.building_idx,
                explicit_work_area_scale(site.productive_m2),
            );
        }
    }

    /// Produces field output of every active site for one operational hour; test driver of
    /// [`Self::produce_for_building`].
    #[cfg(test)]
    pub(crate) fn produce_hourly(
        &self,
        allocator: &mut BuildingAllocator,
        catalog: &RuntimeEconomyCatalog,
    ) {
        for site in &self.sites {
            produce_site_hour(site, allocator, catalog);
        }
    }

    /// Produces the field output of `building_idx`'s site for one operational hour, at the
    /// building's hourly phase (`SIM-02-F`). O(log sites).
    pub(crate) fn produce_for_building(
        &self,
        building_idx: usize,
        allocator: &mut BuildingAllocator,
        catalog: &RuntimeEconomyCatalog,
    ) {
        if let Ok(index) = self
            .sites
            .binary_search_by_key(&building_idx, |site| site.building_idx)
        {
            produce_site_hour(&self.sites[index], allocator, catalog);
        }
    }

    fn bump_visual_revision(&mut self) {
        self.visual_revision = self.visual_revision.wrapping_add(1);
    }
}

// One operational hour of production at one site.
fn produce_site_hour(
    site: &FieldSite,
    allocator: &mut BuildingAllocator,
    catalog: &RuntimeEconomyCatalog,
) {
    let Some(resource_runtime_id) = catalog.resource_runtime_id_for_id(&site.resource_id) else {
        return;
    };
    let Some(building) = allocator.buildings.get_mut(site.building_idx) else {
        return;
    };
    if building.broken
        || building.economy_broken
        || building.is_deserted
        || building.is_under_construction()
    {
        return;
    }
    let Some(profile) = catalog.profile_by_runtime_id(building.economy_profile_runtime_id) else {
        return;
    };
    if profile.kind != EconomyProfileRuntimeKind::FieldProducer {
        return;
    }
    let Some(output_port) = profile.output_port(resource_runtime_id) else {
        return;
    };
    let factors = building_operation_factors(catalog, building, profile);
    if factors.throughput_factor <= 0.0 {
        return;
    }
    let area_factor = explicit_work_area_scale(site.productive_m2);
    if area_factor <= 0.0 {
        return;
    }
    let hourly_units = output_port.units_per_day * area_factor / OPERATIONAL_HOURS_PER_DAY
        * factors.throughput_factor;
    if hourly_units <= 0.0 {
        return;
    }
    let current = building.inventory_units(output_port.resource_runtime_id);
    let capacity = scaled_output_buffer_capacity_units_for_building(building, profile, output_port);
    let produced = hourly_units.min((capacity - current).max(0.0));
    if produced <= 0.0 {
        return;
    }
    consume_hourly_production_inputs(
        building,
        profile,
        area_factor * factors.throughput_factor * (produced / hourly_units),
    );
    building.hourly_economy_activity = factors.throughput_factor * (produced / hourly_units);
    allocator.change_stock(site.building_idx, output_port.resource_runtime_id, produced);
}

/// Whether the area of a site that gives `resource_id` is standing forest (`ECON-82`). O(profiles).
pub(crate) fn is_forest(resource_id: &str) -> bool {
    load_runtime_economy_catalog()
        .is_ok_and(|catalog| catalog.harvested_from_forest(resource_id))
}

/// Validates field geometry and returns its unsigned world-space area.
pub(crate) fn validate_field_polygon_world(polygon_world: &[Vector2]) -> Result<f32, String> {
    validate_player_polygon(polygon_world, "field", MIN_FIELD_POLYGON_AREA_M2)
}

/// The building sites and roads a field or extraction area (`label`) may not cover: every
/// building footprint in its bounds but `taken` (descending), the buildings its land take
/// demolishes (`ZONE-11`), so its own building's footprint still refuses it; and every road of
/// `roads` on or above the ground (a tunnel's bore lies in the hill under it, `ROAD-61` round
/// R8h), `None` for a forest area, which roads may cross.
/// O(sites in its bounds' chunks * log taken + road pieces in its bounds).
pub(crate) fn work_area_clearance(
    footprint: &PolygonFootprint,
    label: &str,
    allocator: &BuildingAllocator,
    roads: Option<&RoadbedSystem>,
    taken: &[usize],
) -> Result<(), String> {
    for idx in allocator.site_candidate_indices_for_bounds(
        footprint.min.x,
        footprint.min.y,
        footprint.max.x,
        footprint.max.y,
    ) {
        if taken.binary_search_by(|probe| idx.cmp(probe)).is_err()
            && let Some(site) = allocator.building_sites.get(idx)
            && footprint.overlaps(&PolygonFootprint::new(&site.footprint_world))
        {
            return Err(format!("{label} overlaps a building site"));
        }
    }
    if roads.is_some_and(|roads| footprint.overlaps_exposed_roads(roads)) {
        return Err(format!("{label} overlaps a road"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn field_polygon_area_uses_world_square_metres() {
        let polygon = vec![
            Vector2::new(0.0, 0.0),
            Vector2::new(20.0, 0.0),
            Vector2::new(20.0, 10.0),
            Vector2::new(0.0, 10.0),
        ];

        assert!((validate_field_polygon_world(&polygon).unwrap() - 200.0).abs() <= f32::EPSILON);
    }
}
