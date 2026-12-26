// SPDX-License-Identifier: GPL-3.0-or-later

//! Resource extraction sites owned by explicit industry buildings.
//!
//! Authored deposit grids describe where resources exist. Extraction sites are
//! live simulation state: a placed building owns one player-drawn polygon, a
//! reserve snapshot derived from the deposit grid, and a depletion counter.

use crate::simulation::agriculture::{PolygonFootprint, work_area_clearance};
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::economy::definitions::{
    EconomyProfileRuntimeKind, RuntimeEconomyCatalog, load_runtime_economy_catalog,
};
use crate::simulation::economy::households::{
    OPERATIONAL_HOURS_PER_DAY, building_operation_factors, consume_hourly_production_inputs,
    scaled_output_buffer_capacity_units_for_building,
};
use crate::simulation::network::roadbed::RoadbedSystem;
use crate::simulation::resources::{DepositKind, ResourceDepositSystem};
use crate::simulation::work_area::{
    WorkAreaKind, explicit_work_area_scale, remove_work_area_owner,
    top_up_explicit_work_area_startup_budget,
};
use crate::utils::point_in_polygon;
use godot::prelude::Vector2;

/// Maximum accepted gap from the mine footprint to its extraction polygon.
pub(crate) const EXTRACTOR_POLYGON_LINK_DISTANCE_M: f32 = 10.0;
/// Coal units contributed by one square metre of full-richness authored deposit.
pub(crate) const COAL_UNITS_PER_FULL_RICHNESS_M2: f32 = 480.0;
/// Peat units contributed by one square metre of full-richness authored deposit: a usable layer
/// of about 2 m, 10,000 full-production days of a field (`ECON-51`).
pub(crate) const PEAT_UNITS_PER_FULL_RICHNESS_M2: f32 = 400.0;

const MIN_EXTRACTOR_POLYGON_AREA_M2: f32 = 1.0;

/// One placed extraction area and its depletion state.
#[derive(Clone, Debug)]
pub(crate) struct ExtractorSite {
    /// Building index that owns this extraction polygon.
    pub(crate) building_idx: usize,
    /// Authored economy resource id, such as `"coal"`.
    pub(crate) resource_id: String,
    /// Player-authored world-space polygon in metres, using `(x, z)`.
    pub(crate) polygon_world: Vec<Vector2>,
    /// Cached unsigned extraction polygon area in square metres.
    pub(crate) area_m2: f32,
    /// Current-area reserve snapshot, floored at this mine's cumulative extracted amount.
    pub(crate) total_reserve_units: f32,
    /// Full-richness kg/m² fixed when the site is opened, including across tuning migrations.
    pub(crate) reserve_density_kg_per_m2: f32,
    /// Cumulative extraction by this mine, retained when its polygon changes.
    pub(crate) extracted_units: f32,
}

impl ExtractorSite {
    /// Remaining units that can still be extracted from this site.
    pub(crate) fn remaining_reserve_units(&self) -> f32 {
        (self.total_reserve_units - self.extracted_units).max(0.0)
    }

    fn productive_area_scale(&self) -> f32 {
        if self.remaining_reserve_units() > 0.0 {
            explicit_work_area_scale(self.area_m2)
        } else {
            0.0
        }
    }
}

/// Result returned after creating or replacing an extractor polygon.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ExtractorSiteSummary {
    /// Accepted extraction area in square metres.
    pub(crate) area_m2: f32,
    /// Updated total reserve, including units already extracted before an area change.
    pub(crate) total_reserve_units: f32,
    /// Reserve units remaining after any previous depletion.
    pub(crate) remaining_reserve_units: f32,
    /// The mine's index after the commit: the land an area takes may demolish buildings, whose
    /// swap-removes move it (`ZONE-11`).
    pub(crate) building_idx: usize,
}

/// Runtime extraction state for all explicit industry extractor buildings.
#[derive(Clone, Debug, Default)]
pub(crate) struct ResourceExtractionSystem {
    // Unique, ascending owner indices support lookup and shared swap-remove repair.
    sites: Vec<ExtractorSite>,
    visual_revision: u64,
}

impl ResourceExtractionSystem {
    /// Creates an empty extraction system.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Restores extraction sites from persistence after validation.
    pub(crate) fn from_sites(mut sites: Vec<ExtractorSite>) -> Self {
        sites.sort_unstable_by_key(|site| site.building_idx);
        let visual_revision = u64::from(!sites.is_empty());
        Self {
            sites,
            visual_revision,
        }
    }

    /// Returns all committed extraction sites.
    pub(crate) fn sites(&self) -> &[ExtractorSite] {
        &self.sites
    }

    /// Monotonic visual-state revision for terrain pit mask refreshes.
    pub(crate) fn visual_revision(&self) -> u64 {
        self.visual_revision
    }

    /// Clears all extraction sites.
    pub(crate) fn clear(&mut self) {
        if self.sites.is_empty() {
            return;
        }
        self.sites.clear();
        self.bump_visual_revision();
    }

    /// Returns the extraction site attached to one building, if present.
    pub(crate) fn site_for_building(&self, building_idx: usize) -> Option<&ExtractorSite> {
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

    /// Restores extractor sites affected by undoing one swap-remove building deletion, and their
    /// polygons in the allocator's extraction-area index.
    pub(crate) fn restore_sites_after_building_removal_undo(
        &mut self,
        restored_building_idx: usize,
        last_building_idx_before_remove: usize,
        restored_sites: Vec<ExtractorSite>,
        allocator: &mut BuildingAllocator,
    ) {
        let mut index = allocator.extraction_clearance_mut();
        index.set(restored_building_idx, &[]);
        index.set(last_building_idx_before_remove, &[]);
        for site in &restored_sites {
            index.set(site.building_idx, &site.polygon_world);
        }
        self.sites.retain(|site| {
            site.building_idx != restored_building_idx
                && site.building_idx != last_building_idx_before_remove
        });
        self.sites.extend(restored_sites);
        self.sites.sort_unstable_by_key(|site| site.building_idx);
        self.bump_visual_revision();
    }

    /// Validates an extraction polygon for one placed extractor building without changing
    /// anything, and returns the site it would commit: the resource, the geometry, the link to
    /// the building, then `land` on the polygon (`ZONE-11`: plotted land refuses; the answer is
    /// the buildings the area will demolish, descending), then the building sites and roads it
    /// may not cover ([`crate::simulation::agriculture::work_area_clearance`], decision
    /// D-extraction-rules), then the reserve, which an area with no deposit under it does not
    /// have (`ECON-51`).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn validate_site(
        &self,
        building_idx: usize,
        polygon_world: Vec<Vector2>,
        deposits: &ResourceDepositSystem,
        allocator: &BuildingAllocator,
        roads: &RoadbedSystem,
        land: impl FnOnce(&PolygonFootprint<'static>) -> Result<Vec<usize>, String>,
    ) -> Result<ExtractorSite, String> {
        let building = allocator
            .buildings
            .get(building_idx)
            .ok_or_else(|| "extractor building does not exist".to_owned())?;
        let resource_id = allocator
            .registry
            .extractor_resource(&building.asset_id)
            .ok_or_else(|| "selected building is not a resource extractor".to_owned())?
            .to_owned();
        let area_m2 = validate_extractor_polygon_world(&polygon_world)?;
        let site = allocator
            .building_sites
            .get(building_idx)
            .ok_or_else(|| "extractor building site does not exist".to_owned())?;
        validate_polygon_near_building(
            &site.lot_footprint_world,
            &polygon_world,
            "extractor",
            EXTRACTOR_POLYGON_LINK_DISTANCE_M,
        )?;
        let footprint = PolygonFootprint::new(&polygon_world);
        let taken = land(&footprint)?;
        let label = WorkAreaKind::Extraction.label();
        work_area_clearance(&footprint, label, allocator, Some(roads), &taken)?;

        let position = self
            .sites
            .binary_search_by_key(&building_idx, |site| site.building_idx);
        let kind = deposit_kind_for_resource(&resource_id)?;
        let reserve_density_kg_per_m2 = position.map_or_else(
            |_| new_site_density_kg_per_m2(kind),
            |idx| self.sites[idx].reserve_density_kg_per_m2,
        );
        let sampled_reserve_units =
            deposits.reserve_units_for_polygon(kind, &polygon_world, reserve_density_kg_per_m2);
        validate_extractor_reserve(sampled_reserve_units, 0.0)?;
        if sampled_reserve_units == 0.0 {
            return Err(format!("there is no {resource_id} deposit under this area"));
        }
        let extracted_units = position
            .ok()
            .map_or(0.0, |idx| self.sites[idx].extracted_units);
        // Shrinking can exhaust an area, but must not erase already produced coal or
        // let a later expansion grant that same reserve again.
        let total_reserve_units = sampled_reserve_units.max(extracted_units);
        validate_extractor_reserve(total_reserve_units, extracted_units)?;
        Ok(ExtractorSite {
            building_idx,
            resource_id,
            polygon_world,
            area_m2,
            total_reserve_units,
            reserve_density_kg_per_m2,
            extracted_units,
        })
    }

    /// Commits or replaces the extraction polygon for one placed extractor building, validated
    /// as [`Self::validate_site`] does with `land`; nothing is written on a refusal.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn commit_site(
        &mut self,
        building_idx: usize,
        polygon_world: Vec<Vector2>,
        deposits: &ResourceDepositSystem,
        allocator: &mut BuildingAllocator,
        roads: &RoadbedSystem,
        land: impl FnOnce(&PolygonFootprint<'static>) -> Result<Vec<usize>, String>,
    ) -> Result<ExtractorSiteSummary, String> {
        let site = self.validate_site(
            building_idx,
            polygon_world,
            deposits,
            allocator,
            roads,
            land,
        )?;
        let position = self
            .sites
            .binary_search_by_key(&building_idx, |site| site.building_idx);
        let had_site = position.is_ok();
        let summary = ExtractorSiteSummary {
            area_m2: site.area_m2,
            total_reserve_units: site.total_reserve_units,
            remaining_reserve_units: site.total_reserve_units - site.extracted_units,
            building_idx,
        };
        let area_scale = site.productive_area_scale();
        allocator
            .extraction_clearance_mut()
            .set(building_idx, &site.polygon_world);
        match position {
            Ok(idx) => self.sites[idx] = site,
            Err(idx) => self.sites.insert(idx, site),
        }
        self.bump_visual_revision();
        allocator.set_work_area_scale(building_idx, area_scale);
        if let Some(building) = allocator.buildings.get_mut(building_idx)
            && !had_site
            && let Ok(catalog) = load_runtime_economy_catalog()
        {
            top_up_explicit_work_area_startup_budget(building, catalog.as_ref(), area_scale);
        }

        Ok(summary)
    }

    /// Rebuilds cached productive area and the allocator's extraction-area index from committed
    /// sites; depleted deposits have no capacity.
    pub(crate) fn apply_work_area_scales(&self, allocator: &mut BuildingAllocator) {
        allocator.extraction_clearance_mut().clear();
        for site in &self.sites {
            allocator
                .extraction_clearance_mut()
                .set(site.building_idx, &site.polygon_world);
            allocator.set_work_area_scale(site.building_idx, site.productive_area_scale());
        }
    }

    /// Produces extractor output of every active site for one operational hour; test driver of
    /// [`Self::produce_for_building`].
    #[cfg(test)]
    pub(crate) fn produce_hourly(
        &mut self,
        allocator: &mut BuildingAllocator,
        catalog: &RuntimeEconomyCatalog,
    ) {
        for site in &mut self.sites {
            produce_site_hour(site, allocator, catalog);
        }
    }

    /// Produces the extractor output of `building_idx`'s site for one operational hour, at the
    /// building's hourly phase (`SIM-02-F`). O(log sites).
    pub(crate) fn produce_for_building(
        &mut self,
        building_idx: usize,
        allocator: &mut BuildingAllocator,
        catalog: &RuntimeEconomyCatalog,
    ) {
        if let Ok(index) = self
            .sites
            .binary_search_by_key(&building_idx, |site| site.building_idx)
        {
            produce_site_hour(&mut self.sites[index], allocator, catalog);
        }
    }

    fn bump_visual_revision(&mut self) {
        self.visual_revision = self.visual_revision.wrapping_add(1);
    }
}

// One operational hour of production at one site.
fn produce_site_hour(
    site: &mut ExtractorSite,
    allocator: &mut BuildingAllocator,
    catalog: &RuntimeEconomyCatalog,
) {
    let remaining_reserve = site.remaining_reserve_units();
    if remaining_reserve <= 0.0 {
        return;
    }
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
    if profile.kind != EconomyProfileRuntimeKind::Extractor {
        return;
    }
    let Some(output_port) = profile.output_port(resource_runtime_id) else {
        return;
    };
    let factors = building_operation_factors(catalog, building, profile);
    if factors.throughput_factor <= 0.0 {
        return;
    }
    let area_factor = explicit_work_area_scale(site.area_m2);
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
    let output_headroom = (capacity - current).max(0.0);
    let produced = hourly_units.min(remaining_reserve).min(output_headroom);
    if produced <= 0.0 {
        return;
    }
    consume_hourly_production_inputs(
        building,
        profile,
        area_factor * factors.throughput_factor * (produced / hourly_units),
    );
    building.hourly_economy_activity = factors.throughput_factor * (produced / hourly_units);
    building.add_inventory_units(output_port.resource_runtime_id, produced);
    site.extracted_units += produced;
    allocator.set_work_area_scale(site.building_idx, site.productive_area_scale());
}

/// Validates authoritative reserve/depletion values before area commit, persistence or restore.
pub(crate) fn validate_extractor_reserve(total: f32, extracted: f32) -> Result<(), String> {
    if total.is_finite()
        && extracted.is_finite()
        && total >= 0.0
        && (0.0..=total).contains(&extracted)
    {
        Ok(())
    } else {
        Err("extractor reserves must be finite and satisfy 0 <= extracted <= total".to_owned())
    }
}

// The deposit an extractor of `resource_id` stands on.
fn deposit_kind_for_resource(resource_id: &str) -> Result<DepositKind, String> {
    DepositKind::from_resource_id(resource_id).ok_or_else(|| {
        format!("resource extractor deposits for '{resource_id}' are not implemented yet")
    })
}

// Full-richness kg/m² of a site opened now; a standing site keeps its own.
fn new_site_density_kg_per_m2(kind: DepositKind) -> f32 {
    match kind {
        DepositKind::Coal => COAL_UNITS_PER_FULL_RICHNESS_M2,
        DepositKind::Peat => PEAT_UNITS_PER_FULL_RICHNESS_M2,
    }
}

/// Validates extractor geometry and returns its unsigned world-space area.
pub(crate) fn validate_extractor_polygon_world(polygon_world: &[Vector2]) -> Result<f32, String> {
    validate_player_polygon(polygon_world, "extractor", MIN_EXTRACTOR_POLYGON_AREA_M2)
}

/// Validates a player-authored polygon and returns its finite unsigned area in square metres.
pub(crate) fn validate_player_polygon(
    polygon_world: &[Vector2],
    label: &str,
    min_area_m2: f32,
) -> Result<f32, String> {
    if polygon_world.len() < 3 {
        return Err(format!("{label} polygon needs at least three points"));
    }
    for point in polygon_world {
        if !point.x.is_finite() || !point.y.is_finite() {
            return Err(format!("{label} polygon contains a non-finite point"));
        }
    }
    let area_m2 = polygon_area_abs(polygon_world);
    if !area_m2.is_finite() {
        return Err(format!("{label} polygon area is not finite"));
    }
    if area_m2 < min_area_m2 {
        return Err(format!("{label} polygon is too small"));
    }
    if polygon_has_crossing_edges(polygon_world) {
        return Err(format!("{label} polygon edges cannot cross"));
    }
    Ok(area_m2)
}

/// Validates that a player-authored polygon is linked to a building footprint.
pub(crate) fn validate_polygon_near_building(
    footprint: &[Vector2],
    polygon_world: &[Vector2],
    label: &str,
    max_distance_m: f32,
) -> Result<(), String> {
    let distance = polygon_distance_m(footprint, polygon_world);
    if distance > max_distance_m {
        return Err(format!(
            "{label} polygon must be within {:.0} m of the building",
            max_distance_m
        ));
    }
    Ok(())
}

fn polygon_area_abs(points: &[Vector2]) -> f32 {
    let mut area = 0.0f32;
    let mut prev = points[points.len() - 1];
    for &curr in points {
        area += prev.x * curr.y - curr.x * prev.y;
        prev = curr;
    }
    (area * 0.5).abs()
}

fn polygon_has_crossing_edges(points: &[Vector2]) -> bool {
    let count = points.len();
    for first_edge in 0..count {
        let a0 = points[first_edge];
        let a1 = points[(first_edge + 1) % count];
        for second_edge in (first_edge + 1)..count {
            if polygon_edges_are_adjacent(first_edge, second_edge, count) {
                continue;
            }
            let b0 = points[second_edge];
            let b1 = points[(second_edge + 1) % count];
            if segments_intersect(a0, a1, b0, b1) {
                return true;
            }
        }
    }
    false
}

fn polygon_edges_are_adjacent(left: usize, right: usize, edge_count: usize) -> bool {
    (left + 1) % edge_count == right || (right + 1) % edge_count == left
}

fn polygon_distance_m(left: &[Vector2], right: &[Vector2]) -> f32 {
    if left.iter().any(|point| point_in_polygon(*point, right))
        || right.iter().any(|point| point_in_polygon(*point, left))
    {
        return 0.0;
    }
    let mut best = f32::INFINITY;
    for_each_segment(left, |a0, a1| {
        for_each_segment(right, |b0, b1| {
            best = best.min(segment_segment_distance(a0, a1, b0, b1));
        });
    });
    best
}

fn for_each_segment(points: &[Vector2], mut callback: impl FnMut(Vector2, Vector2)) {
    let mut prev = points[points.len() - 1];
    for &curr in points {
        callback(prev, curr);
        prev = curr;
    }
}

fn segment_segment_distance(a0: Vector2, a1: Vector2, b0: Vector2, b1: Vector2) -> f32 {
    if segments_intersect(a0, a1, b0, b1) {
        return 0.0;
    }
    point_segment_distance(a0, b0, b1)
        .min(point_segment_distance(a1, b0, b1))
        .min(point_segment_distance(b0, a0, a1))
        .min(point_segment_distance(b1, a0, a1))
}

fn point_segment_distance(point: Vector2, start: Vector2, end: Vector2) -> f32 {
    let segment = end - start;
    let len_sq = segment.length_squared();
    if len_sq <= f32::EPSILON {
        return point.distance_to(start);
    }
    let t = ((point - start).dot(segment) / len_sq).clamp(0.0, 1.0);
    point.distance_to(start + segment * t)
}

fn segments_intersect(a0: Vector2, a1: Vector2, b0: Vector2, b1: Vector2) -> bool {
    let d1 = orientation(a0, a1, b0);
    let d2 = orientation(a0, a1, b1);
    let d3 = orientation(b0, b1, a0);
    let d4 = orientation(b0, b1, a1);
    if d1.abs() <= f32::EPSILON && point_on_segment(b0, a0, a1) {
        return true;
    }
    if d2.abs() <= f32::EPSILON && point_on_segment(b1, a0, a1) {
        return true;
    }
    if d3.abs() <= f32::EPSILON && point_on_segment(a0, b0, b1) {
        return true;
    }
    if d4.abs() <= f32::EPSILON && point_on_segment(a1, b0, b1) {
        return true;
    }
    ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0))
        && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))
}

fn orientation(a: Vector2, b: Vector2, c: Vector2) -> f32 {
    (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
}

fn point_on_segment(point: Vector2, start: Vector2, end: Vector2) -> bool {
    point.x >= start.x.min(end.x) - f32::EPSILON
        && point.x <= start.x.max(end.x) + f32::EPSILON
        && point.y >= start.y.min(end.y) - f32::EPSILON
        && point.y <= start.y.max(end.y) + f32::EPSILON
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::resources::{COAL_RESOURCE_ID, RESOURCE_RICHNESS_MAX};

    // One extractor building of `profile` on `resource`, its lot centred at (`x`, 0).
    fn extractor_fixture(profile: &str, resource: &str, x: f32) -> BuildingAllocator {
        extractor_fixture_at(profile, resource, x, 0.0)
    }

    fn extractor_fixture_at(profile: &str, resource: &str, x: f32, z: f32) -> BuildingAllocator {
        use crate::simulation::buildings::allocator::indexed_test_building;
        use crate::simulation::zoning::ZoneType;

        let manifest = serde_json::from_value(serde_json::json!({
            "asset_id": "extractor", "display_name": "Extractor fixture",
            "building": {
                "placement_mode": "explicit", "lot_width_cells": 3, "lot_depth_cells": 3,
                "economy_profile": profile,
                "extractor": {"resource": resource, "area_mode": "player_polygon"}
            }
        }))
        .unwrap();
        let mut allocator = BuildingAllocator::new();
        allocator.registry.register("test", manifest, String::new());
        let mut building = indexed_test_building("test:extractor".to_owned(), ZoneType::None, 0);
        building.economy_profile_runtime_id = load_runtime_economy_catalog()
            .unwrap()
            .profile_for_id(profile)
            .unwrap()
            .runtime_id;
        building.center_x = x;
        building.center_y = z;
        allocator.buildings.push(building);
        allocator.push_building_site_client(0, 10.0);
        allocator
    }

    fn rectangle(x0: f32, x1: f32, z0: f32, z1: f32) -> Vec<Vector2> {
        vec![
            Vector2::new(x0, z0),
            Vector2::new(x1, z0),
            Vector2::new(x1, z1),
            Vector2::new(x0, z1),
        ]
    }
    fn indexed_mine(building_idx: usize) -> ExtractorSite {
        ExtractorSite {
            building_idx,
            resource_id: COAL_RESOURCE_ID.to_owned(),
            polygon_world: vec![Vector2::ZERO, Vector2::RIGHT, Vector2::ONE],
            area_m2: 0.5,
            total_reserve_units: 100_000.0,
            reserve_density_kg_per_m2: COAL_UNITS_PER_FULL_RICHNESS_M2,
            extracted_units: building_idx as f32,
        }
    }

    #[test]
    fn work_area_removal_preserves_owner_state_and_restore_order() {
        use crate::simulation::agriculture::{AgricultureSystem, FieldSite};

        for mask in 0..64 {
            let original: Vec<_> = (0..6)
                .rev()
                .filter(|idx| mask & (1 << idx) != 0)
                .map(indexed_mine)
                .collect();
            for removed in 0..6 {
                let mut mines = ResourceExtractionSystem::from_sites(original.clone());
                let mut farms = AgricultureSystem::from_sites(
                    original
                        .iter()
                        .map(|site| FieldSite {
                            building_idx: site.building_idx,
                            resource_id: "grain".to_owned(),
                            polygon_world: site.polygon_world.clone(),
                            area_m2: site.extracted_units,
                            productive_m2: site.extracted_units,
                            opened_day: 0,
                        })
                        .collect(),
                );
                let revision = mines.visual_revision();
                let mut expected: Vec<_> = original
                    .iter()
                    .filter(|site| site.building_idx != removed)
                    .map(|site| {
                        let owner = if site.building_idx == 5 {
                            removed
                        } else {
                            site.building_idx
                        };
                        (owner, site.extracted_units)
                    })
                    .collect();
                expected.sort_unstable_by_key(|&(owner, _)| owner);
                let changed = original
                    .iter()
                    .any(|site| site.building_idx == removed || site.building_idx == 5);
                mines.remove_building_after_swap_remove(removed, 5);
                farms.remove_building_after_swap_remove(removed, 5);
                assert_eq!(mines.visual_revision(), revision + u64::from(changed));
                assert_eq!(farms.visual_revision(), mines.visual_revision());
                assert_eq!(
                    mines
                        .sites()
                        .iter()
                        .map(|site| (site.building_idx, site.extracted_units))
                        .collect::<Vec<_>>(),
                    expected
                );
                assert_eq!(
                    farms
                        .sites()
                        .iter()
                        .map(|site| (site.building_idx, site.area_m2))
                        .collect::<Vec<_>>(),
                    expected
                );
                for owner in 0..6 {
                    let value = expected
                        .iter()
                        .find(|&&(idx, _)| idx == owner)
                        .map(|&(_, value)| value);
                    assert_eq!(
                        mines
                            .site_for_building(owner)
                            .map(|site| site.extracted_units),
                        value
                    );
                    assert_eq!(
                        farms.site_for_building(owner).map(|site| site.area_m2),
                        value
                    );
                }
                let restored = original
                    .iter()
                    .filter(|site| site.building_idx == removed || site.building_idx == 5)
                    .cloned()
                    .collect();
                mines.restore_sites_after_building_removal_undo(
                    removed,
                    5,
                    restored,
                    &mut BuildingAllocator::new(),
                );
                let reloaded = ResourceExtractionSystem::from_sites(original.clone());
                assert_eq!(
                    mines
                        .sites()
                        .iter()
                        .map(|site| (site.building_idx, site.extracted_units))
                        .collect::<Vec<_>>(),
                    reloaded
                        .sites()
                        .iter()
                        .map(|site| (site.building_idx, site.extracted_units))
                        .collect::<Vec<_>>()
                );
            }
        }
    }

    #[test]
    #[ignore = "manual release timing: cargo test --release benchmark_extraction_site_lookup -- --ignored --nocapture"]
    fn benchmark_extraction_site_lookup() {
        use std::hint::black_box;
        use std::time::Instant;

        for count in [16, 1_024, 65_536] {
            let mut system = ResourceExtractionSystem::from_sites(
                (0..count).map(|idx| indexed_mine(idx * 2)).collect(),
            );
            let queries: Vec<_> = (0..128).map(|idx| idx * 12_289 % (2 * count)).collect();
            let expected: usize = queries
                .iter()
                .filter(|&&idx| idx % 2 == 0)
                .map(|idx| idx + 1)
                .sum();
            for mode in ["lookup", "unrelated_removal"] {
                let mut samples = Vec::with_capacity(21);
                for sample in 0..24 {
                    let start = Instant::now();
                    let mut checksum = 0;
                    for &query in &queries {
                        if mode == "lookup" {
                            checksum += system
                                .site_for_building(black_box(query))
                                .map_or(0, |site| site.building_idx + 1);
                        } else {
                            system.remove_building_after_swap_remove(
                                black_box(count * 2),
                                black_box(count * 2 + 1),
                            );
                        }
                    }
                    let elapsed = start.elapsed().as_secs_f64() * 1_000.0;
                    assert_eq!(checksum, if mode == "lookup" { expected } else { 0 });
                    assert_eq!(system.visual_revision(), 1);
                    black_box(&system);
                    if sample >= 3 {
                        samples.push(elapsed);
                    }
                }
                samples.sort_by(f64::total_cmp);
                eprintln!(
                    "extraction_sites sites={count} mode={mode} queries=128 median_ms={:.6} checksum={expected}",
                    samples[10]
                );
            }
        }
    }

    #[test]
    fn replacing_mine_area_preserves_cumulative_extraction() {
        // A bare 40 m deposit grid at 10 m: a unit fixture below the world rules.
        let mut deposits = ResourceDepositSystem::with_chunking(5, 5, 10.0, 52);
        deposits.set_richness_at(DepositKind::Coal, 2, 2, RESOURCE_RICHNESS_MAX);
        deposits.set_richness_at(DepositKind::Coal, 3, 2, RESOURCE_RICHNESS_MAX);
        // West of the deposit, within the link distance: an area may not cover its own mine
        // (`ZONE-11`, decision D-extraction-rules).
        let mut allocator = extractor_fixture("coal_mine_basic", COAL_RESOURCE_ID, -25.0);
        let polygon = |right| rectangle(-5.0, right, -5.0, 5.0);
        let roads = RoadbedSystem::new(512.0);
        let mut extraction = ResourceExtractionSystem::new();
        let first = extraction
            .commit_site(0, polygon(15.0), &deposits, &mut allocator, &roads, |_| Ok(Vec::new()))
            .unwrap();
        assert_eq!(
            first.total_reserve_units,
            200.0 * COAL_UNITS_PER_FULL_RICHNESS_M2
        );
        // Restore the old density and reserve, as loading a pre-kWh save does. Even a fresh
        // edit must retain that density instead of manufacturing coal at the new rate.
        extraction.sites[0].reserve_density_kg_per_m2 = 6.0;
        extraction.sites[0].total_reserve_units = 1_200.0;
        extraction.sites[0].extracted_units = 900.0;
        allocator.buildings[0].operating_budget = 1.0;
        for (right, expected_remaining) in [(15.0, 300.0), (5.0, 0.0), (15.0, 300.0)] {
            let summary = extraction
                .commit_site(0, polygon(right), &deposits, &mut allocator, &roads, |_| {
                    Ok(Vec::new())
                })
                .unwrap();
            let site = extraction.site_for_building(0).unwrap();
            assert_eq!(
                site.extracted_units, 900.0,
                "editing cannot restore extracted coal"
            );
            assert_eq!(site.remaining_reserve_units(), expected_remaining);
            assert_eq!(summary.remaining_reserve_units, expected_remaining);
            assert_eq!(summary.total_reserve_units, expected_remaining + 900.0);
            assert_eq!(
                allocator.buildings[0].work_area_scale > 0.0,
                expected_remaining > 0.0
            );
            assert_eq!(
                allocator.buildings[0].operating_budget, 1.0,
                "edits cannot regrant startup funds"
            );
        }
        // `ZONE-09`: the allocator indexes the committed area, a load rebuilds the index from
        // the sites, and the undo of the building's removal puts it back.
        let probe = [
            Vector2::new(10.0, -1.0),
            Vector2::new(12.0, -1.0),
            Vector2::new(12.0, 1.0),
            Vector2::new(10.0, 1.0),
        ];
        assert!(allocator.extraction_clearance.overlaps_polygon(&probe));
        allocator.extraction_clearance_mut().clear();
        extraction.apply_work_area_scales(&mut allocator);
        assert!(allocator.extraction_clearance.overlaps_polygon(&probe));
        let site = extraction.site_for_building(0).unwrap().clone();
        allocator.extraction_clearance_mut().remove_and_remap(0, 0);
        extraction.remove_building_after_swap_remove(0, 0);
        assert!(!allocator.extraction_clearance.overlaps_polygon(&probe));
        extraction.restore_sites_after_building_removal_undo(0, 0, vec![site], &mut allocator);
        assert!(allocator.extraction_clearance.overlaps_polygon(&probe));
    }

    /// `ECON-51` round PT-2: 60 ha of full peat ground keep six workers and 24,000 kg a day for
    /// 10,000 game days, thinner ground for proportionally fewer, and the reserve falls by what
    /// the field took.
    #[test]
    fn a_sixty_hectare_peat_field_lasts_ten_thousand_days() {
        use crate::simulation::economy::households::physical_worker_capacity_for_profile;

        let catalog = load_runtime_economy_catalog().unwrap();
        let profile = catalog.profile_for_id("peat_field_basic").unwrap();
        let peat = catalog.resource_runtime_id_for_id("peat").unwrap();
        let machinery = catalog.resource_runtime_id_for_id("machinery").unwrap();
        for (richness, reserve, days) in [
            (RESOURCE_RICHNESS_MAX, 240_000_000.0, 10_000.0),
            (RESOURCE_RICHNESS_MAX / 10, 24_000_000.0, 1_000.0),
        ] {
            let mut deposits = ResourceDepositSystem::with_chunking(121, 81, 10.0, 52);
            for z in 0..81 {
                for x in 0..121 {
                    deposits.set_richness_at(DepositKind::Peat, x, z, richness);
                }
            }
            let mut allocator = extractor_fixture("peat_field_basic", "peat", -515.0);
            let mut extraction = ResourceExtractionSystem::new();
            let summary = extraction
                .commit_site(
                    0,
                    rectangle(-495.0, 505.0, -295.0, 305.0),
                    &deposits,
                    &mut allocator,
                    &RoadbedSystem::new(512.0),
                    |_| Ok(Vec::new()),
                )
                .unwrap();
            assert_eq!(summary.area_m2, 600_000.0);
            assert!((summary.total_reserve_units / reserve - 1.0).abs() < 1.0e-5);
            let field = &mut allocator.buildings[0];
            assert_eq!(physical_worker_capacity_for_profile(field, profile), 6);
            field.worker_count = 6;
            field.commercial_activity_floor_scale = 1.0;
            field.set_inventory_units(machinery, 80.0);
            let mut taken = 0.0;
            for _ in 0..24 {
                extraction.produce_hourly(&mut allocator, &catalog);
                taken += allocator.buildings[0].inventory_units(peat);
                allocator.buildings[0].set_inventory_units(peat, 0.0);
            }
            assert_eq!(taken, 24_000.0);
            let machinery_left = allocator.buildings[0].inventory_units(machinery);
            assert!((machinery_left - 77.0).abs() < 0.001, "{machinery_left}");
            let site = extraction.site_for_building(0).unwrap();
            assert_eq!(site.extracted_units, taken);
            assert_eq!(
                site.remaining_reserve_units(),
                summary.total_reserve_units - taken
            );
            assert!((summary.total_reserve_units / taken / days - 1.0).abs() < 1.0e-5);
        }
    }

    /// `ECON-51` round PT-6: the shipped Kuopio holds 492.6 ha of full peat ground and no coal. A
    /// 60 ha peat field commits on the swamps of its south-west corner and is refused on dry ground
    /// 2 km east of them.
    #[test]
    fn the_shipped_kuopio_takes_a_peat_field_on_its_swamps() {
        let world = crate::simulation::world_definition::load_world_definition_from_sqlite(
            std::path::Path::new(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../godot/bootstrap/worlds/kuopio_18432m_8m.sqlite"
            )),
        )
        .unwrap();
        let deposits = &world.resource_deposits;
        assert!(!deposits.has_deposits(DepositKind::Coal));
        let richness = deposits.clone_richness_dense(DepositKind::Peat);
        let peat = richness.iter().filter(|&&r| r > 0).count();
        assert!(
            richness
                .iter()
                .all(|&r| r == 0 || r == RESOURCE_RICHNESS_MAX)
        );
        assert_eq!(peat, 76_973, "492.6 ha of 8 m samples");

        let commit = |x: f32, z: f32| {
            let mut allocator =
                extractor_fixture_at("peat_field_basic", "peat", x - 20.0, z + 500.0);
            ResourceExtractionSystem::new().commit_site(
                0,
                rectangle(x, x + 600.0, z, z + 1000.0),
                deposits,
                &mut allocator,
                &RoadbedSystem::new(512.0),
                |_| Ok(Vec::new()),
            )
        };
        let field = commit(-8792.0, 8200.0).unwrap();
        assert_eq!(field.area_m2, 600_000.0);
        let peat_ha =
            field.total_reserve_units / new_site_density_kg_per_m2(DepositKind::Peat) / 10_000.0;
        assert!((42.0..45.0).contains(&peat_ha), "{peat_ha} ha of peat");
        assert_eq!(
            commit(-6928.0, 7976.0).unwrap_err(),
            "there is no peat deposit under this area"
        );
    }

    /// `ECON-51` round PT-2: an area needs a deposit of its own resource somewhere under it.
    #[test]
    fn an_area_with_no_deposit_of_its_resource_is_refused() {
        for (profile, resource, own, other) in [
            ("coal_mine_basic", "coal", DepositKind::Coal, DepositKind::Peat),
            ("peat_field_basic", "peat", DepositKind::Peat, DepositKind::Coal),
        ] {
            let mut deposits = ResourceDepositSystem::with_chunking(5, 5, 10.0, 52);
            deposits.set_richness_at(other, 2, 2, RESOURCE_RICHNESS_MAX);
            deposits.set_richness_at(own, 3, 2, RESOURCE_RICHNESS_MAX);
            let mut allocator = extractor_fixture(profile, resource, -25.0);
            let mut extraction = ResourceExtractionSystem::new();
            let mut commit = |right| {
                extraction.commit_site(
                    0,
                    rectangle(-5.0, right, -5.0, 5.0),
                    &deposits,
                    &mut allocator,
                    &RoadbedSystem::new(512.0),
                    |_| Ok(Vec::new()),
                )
            };
            let refusal = format!("there is no {resource} deposit under this area");
            assert_eq!(commit(5.0).unwrap_err(), refusal);
            let density = new_site_density_kg_per_m2(own);
            // Half the area is on the deposit; then the standing site may not leave it.
            assert_eq!(commit(15.0).unwrap().total_reserve_units, 100.0 * density);
            assert_eq!(commit(5.0).unwrap_err(), refusal);
            assert_eq!(
                extraction.site_for_building(0).unwrap().total_reserve_units,
                100.0 * density
            );
        }
    }

    #[test]
    fn coal_reserve_uses_polygon_area_and_richness() {
        // A bare 40 m deposit grid at 10 m: a unit fixture below the world rules.
        let mut deposits = ResourceDepositSystem::with_chunking(5, 5, 10.0, 2);
        deposits.set_richness_at(DepositKind::Coal, 2, 2, RESOURCE_RICHNESS_MAX);
        deposits.set_richness_at(DepositKind::Coal, 3, 2, RESOURCE_RICHNESS_MAX / 2);
        let polygon = vec![
            Vector2::new(-5.0, -5.0),
            Vector2::new(15.0, -5.0),
            Vector2::new(15.0, 5.0),
            Vector2::new(-5.0, 5.0),
        ];

        let reserve = deposits.reserve_units_for_polygon(DepositKind::Coal, &polygon, 2.0);

        assert!((reserve - 300.0).abs() <= 0.001);
    }

    #[test]
    fn production_polygons_reject_non_finite_area() {
        let polygon = [
            Vector2::new(0.0, 0.0),
            Vector2::new(f32::MAX, 0.0),
            Vector2::new(f32::MAX, f32::MAX),
            Vector2::new(0.0, f32::MAX),
        ];
        assert!(validate_extractor_polygon_world(&polygon).is_err());
        assert!(crate::simulation::agriculture::validate_field_polygon_world(&polygon).is_err());
    }

    #[test]
    fn extractor_polygon_rejects_crossing_edges() {
        let polygon = vec![
            Vector2::new(0.0, 0.0),
            Vector2::new(10.0, 0.0),
            Vector2::new(10.0, 10.0),
            Vector2::new(5.0, -2.0),
            Vector2::new(0.0, 10.0),
        ];

        let err = validate_extractor_polygon_world(&polygon).expect_err("self-crossing polygon");

        assert!(err.contains("edges cannot cross"));
    }
}
