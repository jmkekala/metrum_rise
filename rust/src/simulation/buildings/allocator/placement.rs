// SPDX-License-Identifier: GPL-3.0-or-later

//! Placement-mode discovery and shared roadside building-site preparation and installation.

mod feasibility;
mod lot_verdicts;
mod parcel_slot;
pub(crate) use parcel_slot::{
    ParcelSlot, ParcelSlotRejection, free_land_available, free_land_plot, generated_plot_stands,
    parcel_need,
};
// Round G1b's painted grid town and placement, for the lifecycle tests of the core (round G3).
#[cfg(test)]
pub(crate) use parcel_slot::tests as parcel_slot_tests;
// The checks of a building on a generated plot (rounds P13c and P13e2) and the docked shops'
// junction tally (round P13e2), for the core's scenarios.
#[cfg(test)]
pub(crate) use parcel_slot::plot_tests::{
    T_STEM, check_generated_plot, driveways_of, junction_scene, street_line_of,
};
#[cfg(test)]
pub(crate) use parcel_slot::shop_tests::junction_tally;
#[cfg(test)]
pub(crate) use parcel_slot::ScanCounts;
// The row houses' registry and checks (round P13r2), for the core's scenarios.
#[cfg(test)]
pub(crate) use parcel_slot::row_tests::{DOORS_ROW, ROW_2, ROWS, check_row, row_entries};
pub(crate) use feasibility::{BuildingSiteEnvironment, SiteFeasibilityCache};
// What a plot offers a wanted rectangle, for the game tool's lot query (round NP1).
pub(crate) use lot_verdicts::FitNumbers;

use crate::assets::AnchorType;
use crate::simulation::buildings::allocator::site_source::{LotRect, Site};
use crate::debug_log;
use crate::simulation::agriculture::PolygonFootprint;
use crate::simulation::buildings::allocator::{
    Building, BuildingAllocator, DemandSpawnPlacementRejection, ExplicitServicePlacementRejection,
    LandId, LandKind, baseline_private_zone_slot, resolve_building_economy_profile_binding_with_catalog,
    zone_class_to_zone_type, zone_type_to_zone_class,
};
use crate::simulation::economy::definitions::{
    EconomyProfileRuntimeKind, ResourceRuntimeId, RuntimeEconomyCatalog, RuntimeEconomyTuning,
};
use crate::simulation::economy::demand::{
    DemandSpawnAction, DemandSpawnCandidate, DemandSpawnCandidatesByUse, SpawnSiteAvailability,
    StoreSizes, private_zone_index,
};
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::roadbed::{
    RoadbedSystem, side_band_width_m, widest_side_band_width_m,
};
use crate::simulation::network::types::{EdgeClass, TransitFlags};
use crate::simulation::terrain::TerrainSystem;
use crate::simulation::work_area::{
    explicit_work_area_startup_budget, initial_work_area_scale, minimum_work_area_workers,
};
use crate::simulation::zoning::{
    ParcelGeometry, ZoneType, ZoningParcel, ZoningProfileRegistry, ZoningSystem,
};
use godot::prelude::{Vector2, Vector3};
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap};

use super::geometry::frontage_side_offset_m;
use super::site::building_site_support_tie_in_is_valid;

const EXPLICIT_SERVICE_FRONTAGE_MIN_SEARCH_M: f32 = 50.0;
const EXPLICIT_SERVICE_FRONTAGE_SEARCH_MARGIN_M: f32 = 20.0;
const EXPLICIT_SERVICE_SITE_OVERLAP_EPS_M: f32 = 0.05;
const EXPLICIT_SERVICE_ROAD_OVERLAP_QUERY_PAD_M: f32 = 128.0;

impl BuildingAllocator {
    /// Returns unique initial asset footprints for event-driven cell lot derivation.
    /// Reuses the same content/profile/economy eligibility as the demand spawn selector.
    pub(crate) fn cell_lot_sizes(
        &self,
        zoning: &ZoningSystem,
        catalog: &RuntimeEconomyCatalog,
    ) -> Vec<crate::simulation::zoning::cells::CellLotSize> {
        use crate::simulation::zoning::cells::{CELL_DEPTH, CellLotSize};
        let mut sizes = Vec::new();
        for (profile, assets) in self.collect_spawn_asset_candidates_by_profile(zoning, catalog) {
            for asset in assets.candidates {
                let params = asset.params;
                if params.width_cells == 0
                    || params.depth_cells == 0
                    || params.depth_cells > CELL_DEPTH
                    || params.width_cells as f32 * zoning.config.zone_cell_m
                        > crate::simulation::zoning::MAX_PARCEL_FRONTAGE_M
                {
                    continue;
                }
                let (Ok(width), Ok(depth)) = (
                    u16::try_from(params.width_cells),
                    u8::try_from(params.depth_cells),
                ) else {
                    continue;
                };
                sizes.push(CellLotSize {
                    profile,
                    width,
                    depth,
                    corner: params.corner_side,
                });
            }
        }
        sizes.sort_unstable();
        sizes.dedup();
        sizes
    }

    /// Collects one preferred legal asset per lot, before economic reservations.
    pub(crate) fn collect_demand_spawn_candidates_by_use(
        &self,
        zoning: &ZoningSystem,
        graph: &RegionGraph,
        catalog: &RuntimeEconomyCatalog,
        commercial_spawn_resource_priorities: &[(ResourceRuntimeId, f32)],
        environment: BuildingSiteEnvironment<'_>,
    ) -> DemandSpawnCandidatesByUse {
        let asset_candidates_by_profile =
            self.collect_spawn_asset_candidates_by_profile(zoning, catalog);
        self.collect_demand_spawn_candidates_from_assets(
            zoning,
            graph,
            catalog,
            commercial_spawn_resource_priorities,
            environment,
            &asset_candidates_by_profile,
            None,
        )
    }

    /// Reuses prepared profile assets for initial selection and later viable alternatives.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn collect_demand_spawn_candidates_from_assets(
        &self,
        zoning: &ZoningSystem,
        graph: &RegionGraph,
        catalog: &RuntimeEconomyCatalog,
        commercial_spawn_resource_priorities: &[(ResourceRuntimeId, f32)],
        environment: BuildingSiteEnvironment<'_>,
        asset_candidates_by_profile: &BTreeMap<u16, SpawnProfileAssetCandidates>,
        only: Option<ZoneType>,
    ) -> DemandSpawnCandidatesByUse {
        crate::debug::work::add(
            crate::debug::work::Work::SpawnParcelsScanned,
            zoning.parcels().len() as u64,
        );
        self.prune_site_feasibility(zoning, graph);
        let candidates = crate::thread_pools::install(|| {
            zoning
                .parcels()
                .par_iter()
                .fold(
                    DemandSpawnCandidateSortBuckets::default,
                    |mut candidates, parcel| {
                        if !parcel.is_available() {
                            return candidates;
                        }
                        let profile_runtime_id = parcel.zone_profile_runtime_id();
                        let Some(profile) =
                            zoning.profiles.profile_by_runtime_id(profile_runtime_id)
                        else {
                            return candidates;
                        };
                        let zone_type = profile.zone_type;
                        // A zone's planning slot resolves only its own zone's lots (`SIM-02-I`).
                        if only.is_some_and(|only| only != zone_type) {
                            return candidates;
                        }
                        let Some(index) = private_zone_index(zone_type) else {
                            return candidates;
                        };
                        let availability = &mut candidates.availability[index];
                        availability.free_lots += 1;
                        let Some(profile_candidates) = asset_candidates_by_profile
                            .get(&profile_runtime_id)
                            .filter(|assets| !assets.candidates.is_empty())
                        else {
                            availability.missing_asset_lots += 1;
                            return candidates;
                        };
                        let edge_idx = parcel.edge_idx();
                        let Some(edge) = graph.get_edge(edge_idx) else {
                            availability.unusable_lots += 1;
                            return candidates;
                        };
                        if !graph.takes_buildings(edge_idx, parcel.side())
                            || edge.physical_length < 0.1
                            || edge.physical_geometry.len() < 2
                        {
                            availability.unusable_lots += 1;
                            return candidates;
                        }

                        let resolved = if zone_type == ZoneType::Commercial {
                            self.select_deterministic_fresh_commercial_spawn_asset(
                                profile_candidates,
                                parcel,
                                zoning,
                                graph,
                                catalog,
                                commercial_spawn_resource_priorities,
                                environment,
                                |_| true,
                            )
                        } else {
                            self.select_deterministic_fresh_spawn_asset(
                                profile_candidates,
                                parcel,
                                zoning,
                                graph,
                                environment,
                                |_| Some(0),
                            )
                        };
                        let Some(resolved) = resolved else {
                            candidates.availability[index].unusable_lots += 1;
                            return candidates;
                        };

                        let sort_key = DemandSpawnCandidateSortKey::from_resolved(
                            &resolved,
                            zoning.lot_beside_building(parcel),
                        );
                        candidates.push_zone_type(
                            zone_type,
                            sort_key,
                            DemandSpawnCandidate {
                                action: DemandSpawnAction {
                                    parcel_id: parcel.id().into(),
                                    asset_id: resolved.asset_id,
                                },
                            },
                        );
                        candidates
                    },
                )
                .reduce(
                    DemandSpawnCandidateSortBuckets::default,
                    |mut left, right| {
                        left.extend(right);
                        left
                    },
                )
        });

        // Growth on painted land beside the lots (`PARCEL-08` round G2), sorted with them.
        let mut candidates = match environment.parcels {
            Some(book) => {
                let mut candidates = candidates;
                let parcels = self.collect_parcel_spawn_candidates(
                    book,
                    zoning,
                    graph,
                    catalog,
                    commercial_spawn_resource_priorities,
                    environment,
                    asset_candidates_by_profile,
                    only,
                );
                self.prune_parcel_site_feasibility(&parcels.parcel_lands, only, zoning);
                candidates.extend(parcels);
                candidates
            }
            None => candidates,
        }
        .finish();
        for (profile_id, assets) in asset_candidates_by_profile {
            if let Some(index) = zoning
                .profiles
                .profile_by_runtime_id(*profile_id)
                .and_then(|profile| private_zone_index(profile.zone_type))
            {
                candidates.availability[index].has_assets |= !assets.candidates.is_empty();
            }
        }
        debug_log!(
            "spawn",
            "collect_candidates_by_use: residential={} commercial={} industrial={}",
            candidates.residential.len(),
            candidates.commercial.len(),
            candidates.industrial.len(),
        );
        candidates
    }

    /// Prepares legal authored assets once per planning pass, shared by all lots.
    pub(crate) fn collect_spawn_asset_candidates_by_profile(
        &self,
        zoning: &ZoningSystem,
        catalog: &RuntimeEconomyCatalog,
    ) -> BTreeMap<u16, SpawnProfileAssetCandidates> {
        self.spawn_asset_candidates_by_profile(&zoning.profiles, catalog)
    }

    /// The runtime ids, ascending, of the zoning profiles with at least one spawn candidate in
    /// the registry: the planning pass's own filter, so a profile left out here never spawns.
    ///
    /// `O(P + Σ_p A_p log A_p)` for P profiles, A_p being the registered assets of profile p's
    /// zone and density; each asset sits in one such bucket. Run when the registry is replaced,
    /// never per tick or per query.
    pub(crate) fn stocked_zone_profiles(
        &self,
        profiles: &ZoningProfileRegistry,
        catalog: &RuntimeEconomyCatalog,
    ) -> Vec<u16> {
        self.spawn_asset_candidates_by_profile(profiles, catalog)
            .into_iter()
            .filter(|(_, assets)| !assets.candidates.is_empty())
            .map(|(runtime_id, _)| runtime_id)
            .collect()
    }

    // The filter needs only the profiles, so the stocked-profile check runs it without a world.
    fn spawn_asset_candidates_by_profile(
        &self,
        profiles: &ZoningProfileRegistry,
        catalog: &RuntimeEconomyCatalog,
    ) -> BTreeMap<u16, SpawnProfileAssetCandidates> {
        let mut by_profile = BTreeMap::new();
        for profile in profiles.profiles() {
            let Some(zone_class) = zone_type_to_zone_class(profile.zone_type) else {
                continue;
            };
            let mut candidates = Vec::new();
            for qualified_id in self
                .registry
                .buildings_for_zone_density(zone_class, profile.density.as_str())
            {
                let Some(entry) = self.registry.get(qualified_id) else {
                    continue;
                };
                let Some(building) = entry.manifest.building.as_ref() else {
                    continue;
                };
                if !building.is_zoned_private() || building.level != 1 {
                    continue;
                }
                let Some(params) = self.asset_placement_params(qualified_id, catalog) else {
                    continue;
                };
                if !profiles.asset_is_legal(
                    profile.runtime_id,
                    params.zone_type,
                    &params.density,
                    &params.tags,
                ) {
                    continue;
                }
                let family_key = entry
                    .manifest
                    .asset_set
                    .clone()
                    .unwrap_or_else(|| qualified_id.clone());
                let economy_profile = self
                    .registry
                    .economy_profile(qualified_id)
                    .and_then(|id| catalog.profile_for_id(id))
                    .map_or(0, |profile| profile.runtime_id);
                candidates.push(SpawnAssetCandidate {
                    family_key,
                    qualified_id: qualified_id.clone(),
                    params,
                    economy_profile,
                    store_rank: 0,
                });
            }
            candidates.sort_by(|left, right| {
                left.family_key
                    .cmp(&right.family_key)
                    .then(left.qualified_id.cmp(&right.qualified_id))
            });
            by_profile.insert(
                profile.runtime_id,
                SpawnProfileAssetCandidates { candidates },
            );
        }
        let sizes = Self::spawn_store_sizes(&by_profile, catalog);
        for candidate in by_profile.values_mut().flat_map(|assets| &mut assets.candidates) {
            candidate.store_rank = sizes.rank(candidate.economy_profile);
        }
        by_profile
    }

    /// The store sizes the prepared spawn assets can build (`ECON-32`). O(assets × sizes).
    pub(crate) fn spawn_store_sizes(
        assets: &BTreeMap<u16, SpawnProfileAssetCandidates>,
        catalog: &RuntimeEconomyCatalog,
    ) -> StoreSizes {
        let mut sizes = StoreSizes::default();
        for candidate in assets.values().flat_map(|assets| &assets.candidates) {
            if let Some(profile) = catalog.profile_by_runtime_id(candidate.economy_profile) {
                sizes.add(profile);
            }
        }
        sizes
    }

    /// Finds a legal alternative on the same lot after the preferred project is rejected.
    /// The caller checks current customers and workforce without reserving either here.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn select_demand_spawn_alternative(
        &self,
        preferred: &DemandSpawnAction,
        assets: &BTreeMap<u16, SpawnProfileAssetCandidates>,
        zoning: &ZoningSystem,
        graph: &RegionGraph,
        catalog: &RuntimeEconomyCatalog,
        resource_priorities: &[(ResourceRuntimeId, f32)],
        environment: BuildingSiteEnvironment<'_>,
        mut accepts: impl FnMut(&str) -> bool,
    ) -> Option<DemandSpawnAction> {
        // Free land of the parcel system: its other assets on the plots their needs take now
        // (round G2); without the book none.
        if let LandKind::Free(key) = preferred.parcel_id.kind() {
            return self.parcel_spawn_alternative(
                preferred,
                key,
                environment.parcels?,
                assets,
                zoning,
                graph,
                catalog,
                resource_priorities,
                environment,
                accepts,
            );
        }
        // A zoning lot; a built parcel or no land finds none and offers no alternative.
        let parcel = zoning.parcels.get(preferred.parcel_id.zoning()?)?;
        let profile = zoning
            .profiles
            .profile_by_runtime_id(parcel.zone_profile_runtime_id())?;
        let candidates = assets.get(&profile.runtime_id)?;
        let mut accepts = |asset: &str| asset != preferred.asset_id && accepts(asset);
        let resolved = if profile.zone_type == ZoneType::Commercial {
            self.select_deterministic_fresh_commercial_spawn_asset(
                candidates,
                parcel,
                zoning,
                graph,
                catalog,
                resource_priorities,
                environment,
                accepts,
            )
        } else {
            self.select_deterministic_fresh_spawn_asset(
                candidates,
                parcel,
                zoning,
                graph,
                environment,
                |asset| accepts(asset).then_some(0),
            )
        }?;
        Some(DemandSpawnAction {
            parcel_id: preferred.parcel_id,
            asset_id: resolved.asset_id,
        })
    }

    fn select_deterministic_fresh_spawn_asset(
        &self,
        profile_candidates: &SpawnProfileAssetCandidates,
        parcel: &ZoningParcel,
        zoning: &ZoningSystem,
        graph: &RegionGraph,
        environment: BuildingSiteEnvironment<'_>,
        mut priority: impl FnMut(&str) -> Option<usize>,
    ) -> Option<ResolvedPlacement> {
        let profile_runtime_id = parcel.zone_profile_runtime_id();
        let build_generation = parcel.build_generation();

        let mut best = None;
        for candidate in &profile_candidates.candidates {
            let Some(priority) = priority(&candidate.qualified_id) else {
                continue;
            };
            if let Some(mut resolved) = self.resolve_slot(
                &candidate.qualified_id,
                &candidate.params,
                parcel,
                zoning,
                graph,
            ) {
                if self
                    .prepare_site_support_cached(&mut resolved, graph, environment)
                    .is_err()
                {
                    continue;
                }
                let selection_key = spawn_selection_key(
                    priority,
                    candidate,
                    profile_runtime_id,
                    parcel.id().raw(),
                    build_generation,
                );
                if best
                    .as_ref()
                    .is_none_or(|(best_key, _)| selection_key < *best_key)
                {
                    best = Some((selection_key, resolved));
                }
            }
        }

        best.map(|(_, resolved)| resolved)
    }

    #[allow(clippy::too_many_arguments)]
    fn select_deterministic_fresh_commercial_spawn_asset(
        &self,
        profile_candidates: &SpawnProfileAssetCandidates,
        parcel: &ZoningParcel,
        zoning: &ZoningSystem,
        graph: &RegionGraph,
        catalog: &RuntimeEconomyCatalog,
        resource_priorities: &[(ResourceRuntimeId, f32)],
        environment: BuildingSiteEnvironment<'_>,
        mut accepts: impl FnMut(&str) -> bool,
    ) -> Option<ResolvedPlacement> {
        // Rank categories in one asset pass. Rejected variants are evaluated once,
        // even when they output several resources or no category can open here.
        self.select_deterministic_fresh_spawn_asset(
            profile_candidates,
            parcel,
            zoning,
            graph,
            environment,
            |asset| {
                accepts(asset).then(|| {
                    resource_priorities
                        .iter()
                        .position(|&(resource, unmet)| {
                            unmet > 0.0 && self.asset_outputs_resource(catalog, asset, resource)
                        })
                        .unwrap_or(resource_priorities.len())
                })
            },
        )
    }

    fn asset_outputs_resource(
        &self,
        catalog: &RuntimeEconomyCatalog,
        asset_id: &str,
        resource_runtime_id: ResourceRuntimeId,
    ) -> bool {
        let Some(profile_id) = self.registry.economy_profile(asset_id) else {
            return false;
        };
        let Some(profile) = catalog.profile_for_id(profile_id) else {
            return false;
        };
        profile.outputs.iter().any(|output| {
            output.resource_runtime_id == resource_runtime_id && output.units_per_day > 0.0
        })
    }

    fn asset_placement_params(
        &self,
        asset_id: &str,
        catalog: &RuntimeEconomyCatalog,
    ) -> Option<AssetPlacementParams> {
        let entry = self.registry.get(asset_id)?;
        let building = entry.manifest.building.as_ref()?;
        if !building.is_zoned_private() {
            return None;
        }
        let zone_type = zone_class_to_zone_type(building.zone_type?);
        let economy_binding = resolve_building_economy_profile_binding_with_catalog(
            &self.registry,
            catalog,
            asset_id,
        );
        if matches!(zone_type, ZoneType::Commercial | ZoneType::Industrial)
            && (economy_binding.economy_broken || economy_binding.runtime_id == 0)
        {
            debug_log!(
                "spawn",
                "asset_params: {} rejected — economy_broken={} runtime_id={}",
                asset_id,
                economy_binding.economy_broken,
                economy_binding.runtime_id,
            );
            return None;
        }
        Some(AssetPlacementParams {
            zone_type,
            density: building.density_key()?.to_owned(),
            tags: entry.manifest.tags.clone(),
            width_cells: building.lot_width_cells as usize,
            depth_cells: building.lot_depth_cells as usize,
            initial_level: building.level,
            corner_side: building.corner_side,
        })
    }

    fn resolve_slot(
        &self,
        asset_id: &str,
        params: &AssetPlacementParams,
        parcel: &ZoningParcel,
        zoning: &ZoningSystem,
        graph: &RegionGraph,
    ) -> Option<ResolvedPlacement> {
        self.resolve_slot_replacing(asset_id, params, parcel, zoning, graph, None)
    }

    fn resolve_slot_replacing(
        &self,
        asset_id: &str,
        params: &AssetPlacementParams,
        parcel: &ZoningParcel,
        zoning: &ZoningSystem,
        graph: &RegionGraph,
        replaced_building: Option<usize>,
    ) -> Option<ResolvedPlacement> {
        let zone_cell_m = zoning.config.zone_cell_m;
        if parcel.occupied_building().is_some()
            || !graph.takes_buildings(parcel.edge_idx(), parcel.side())
        {
            return None;
        }

        let frontage_profile_runtime_id = parcel.zone_profile_runtime_id();
        if !params.fits_zoned_parcel(parcel, zoning) {
            return None;
        }
        // A building keeps exactly its asset's plot (`ZONE-21`): on a larger cell lot it stands
        // on the trimmed plot, which the commit makes the lot.
        let plot = zoning.building_plot(parcel, params.width_cells, params.depth_cells, graph)?;
        let geometry = plot.geometry;
        let edge_idx = geometry.edge_idx;
        if plot.trim.is_some() && !graph.takes_buildings(edge_idx, geometry.side) {
            return None;
        }
        let side_offset_m = frontage_side_offset_m(graph.edge(edge_idx), geometry.side);

        let depth_m = params.depth_cells as f32 * zone_cell_m;
        let center_2d = geometry.front_center + geometry.normal * (depth_m * 0.5);

        let placement = ResolvedPlacement {
            replaced_building,
            asset_id: asset_id.to_owned(),
            build_generation: parcel.build_generation(),
            zone_profile_runtime_id: frontage_profile_runtime_id,
            zone_type: params.zone_type,
            initial_level: params.initial_level,
            parcel_id: parcel.id().into(),
            edge_idx,
            side: geometry.side,
            cell_x: 0,
            width_cells: params.width_cells,
            depth_cells: params.depth_cells,
            zone_cell_m,
            center_2d,
            support_height_m: 0.0,
            facing_dir: geometry.normal * -1.0,
            frontage_t: geometry.frontage_center_t,
            side_offset_m,
            front_gap_m: [0.0; 3],
            side_road: params.side_road(parcel),
            plot_choice: None,
            plot: plot.trim.map(|lot| (lot, geometry)),
        };
        if self.placement_overlaps_existing_flat_support(&placement) {
            return None;
        }
        Some(placement)
    }

    fn commit_resolved_slot(
        &mut self,
        placement: ResolvedPlacement,
        applicant_seed: Option<u64>,
        zoning: &mut ZoningSystem,
        catalog: &RuntimeEconomyCatalog,
        tuning: &RuntimeEconomyTuning,
    ) -> usize {
        // Zoning lookup: a resolved placement stands on a zoning lot or on none before round
        // G1b (`zoning_lot` asserts it); in release land of the parcel system trims and claims
        // no lot, as an explicit site's placement claims none.
        let parcel_id = placement.parcel_id.zoning_lot().raw();
        if let Some((plot, geometry)) = placement.plot {
            let trimmed = zoning.trim_cell_lot(parcel_id, plot, geometry);
            debug_assert!(trimmed, "a resolved plot trims its free lot");
        }
        let building_idx = self.place_building_instance(placement, applicant_seed, catalog, tuning);
        zoning.occupy_parcel(parcel_id, building_idx);
        debug_log!(
            "economy",
            "demand placed building idx={} asset_id={} zone={:?} edge={} cell=({}, {}) center=({:.1}, {:.1}) support_height_m={:.2} site_surfaces={}",
            building_idx,
            self.buildings[building_idx].asset_id,
            self.buildings[building_idx].zone_type,
            self.buildings[building_idx].edge_idx,
            self.buildings[building_idx].cell_x,
            self.buildings[building_idx].cell_y,
            self.buildings[building_idx].center_x,
            self.buildings[building_idx].center_y,
            self.buildings[building_idx].support_height_m,
            self.building_sites[building_idx].surface_debug_summary(),
        );
        building_idx
    }

    // Test only since round Z1g-cut (`PARCEL-12`): the game spawns through the parcel book, and
    // two tests still seed a building on a rectangle lot through this path (`house_on_lot`, the
    // seeded-spawn refusal of `growth_tests.rs`); it goes with their port.
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn execute_demand_spawn_action(
        &mut self,
        action: &DemandSpawnAction,
        zoning: &mut ZoningSystem,
        graph: &RegionGraph,
        road_surface: &RoadbedSystem,
        terrain: &TerrainSystem,
        catalog: &RuntimeEconomyCatalog,
        tuning: &RuntimeEconomyTuning,
    ) -> Result<usize, DemandSpawnPlacementRejection> {
        self.execute_seeded_demand_spawn_action(
            action,
            None,
            None,
            zoning,
            graph,
            road_surface,
            terrain,
            catalog,
            tuning,
        )
    }

    /// [`Self::execute_demand_spawn_action`] seeding the building's applicant stream with
    /// `applicant_seed` (a queued spawn's parcel id), or the city counter's next value without
    /// one. A spawn on free land of the parcel system is placed through `parcels`, the book,
    /// adopted ([`Self::execute_parcel_spawn`], round G2); without it, it is refused as
    /// `ParcelUnavailable`, as a retired lot's is.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn execute_seeded_demand_spawn_action(
        &mut self,
        action: &DemandSpawnAction,
        applicant_seed: Option<u64>,
        parcels: Option<&mut crate::simulation::parcels::book::ParcelBook>,
        zoning: &mut ZoningSystem,
        graph: &RegionGraph,
        road_surface: &RoadbedSystem,
        terrain: &TerrainSystem,
        catalog: &RuntimeEconomyCatalog,
        tuning: &RuntimeEconomyTuning,
    ) -> Result<usize, DemandSpawnPlacementRejection> {
        let Some(params) = self.asset_placement_params(&action.asset_id, catalog) else {
            return Err(DemandSpawnPlacementRejection::AssetUnavailable);
        };
        if let LandKind::Free(_) = action.parcel_id.kind() {
            let Some(book) = parcels else {
                return Err(DemandSpawnPlacementRejection::ParcelUnavailable);
            };
            return self.execute_parcel_spawn(
                book,
                action,
                applicant_seed,
                zoning,
                graph,
                road_surface,
                terrain,
                catalog,
                tuning,
            );
        }
        // A zoning lot; a built parcel or no land finds none and is refused as a retired lot.
        let Some(parcel) = action.parcel_id.zoning().and_then(|lot| zoning.parcels.get(lot))
        else {
            return Err(DemandSpawnPlacementRejection::ParcelUnavailable);
        };
        let Some(mut resolved) =
            self.resolve_slot(&action.asset_id, &params, parcel, zoning, graph)
        else {
            return Err(DemandSpawnPlacementRejection::SlotUnavailable);
        };
        self.prepare_site_support(&mut resolved, &[], graph, road_surface, terrain, &mut None)?;
        Ok(self.commit_resolved_slot(resolved, applicant_seed, zoning, catalog, tuning))
    }

    /// Previews an explicit building of `kind` at the road frontage nearest `point`, validated
    /// as its commit validates it ([`Self::prepare_explicit_placement`]) in the same order:
    /// frontage, `land`, roads, support. `land` judges the land under the lot's corners and
    /// answers the buildings it would demolish, descending (`ZONE-11`: plotted land refuses,
    /// zoned land is taken); the support solve ignores those. The pose is kept and the first
    /// refusal named.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn preview_explicit_placement(
        &self,
        kind: ExplicitPlacementKind,
        asset_id: &str,
        point: Vector2,
        zone_cell_m: f32,
        graph: &RegionGraph,
        road_surface: &RoadbedSystem,
        terrain: &TerrainSystem,
        catalog: &RuntimeEconomyCatalog,
        land: impl FnOnce(&[Vector2; 4]) -> Result<Vec<usize>, ExplicitServicePlacementRejection>,
    ) -> Result<ExplicitServicePlacementPreview, ExplicitServicePlacementRejection> {
        let mut placement =
            self.resolve_explicit_placement(kind, asset_id, point, zone_cell_m, graph, catalog)?;
        // The sidewalk's refusal comes first: a shoulder's own site problems would only hide it.
        let sidewalk = self.validate_explicit_frontage(&placement, graph);
        // Keep a resolved invalid pose, but avoid apron work when cheap overlap checks reject it.
        let (preferred_height, connections) = self
            .resolve_site_support_connections(&placement, graph, road_surface)
            .map_err(|rejection| {
                sidewalk
                    .err()
                    .unwrap_or_else(|| explicit_rejection_from_site_rejection(rejection))
            })?;
        placement.support_height_m = preferred_height;
        let taken = sidewalk.and_then(|()| land(&self.placement_site_corners(&placement)));
        let rejection = match taken {
            Err(rejection) => Some(rejection),
            Ok(taken) => self
                .validate_explicit_site_road_overlap(&placement, graph)
                .err()
                .or_else(|| {
                    self.finalize_site_support(
                        &mut placement,
                        &connections,
                        &taken,
                        graph,
                        road_surface,
                        terrain,
                        &mut None,
                    )
                    .err()
                    .map(explicit_rejection_from_site_rejection)
                }),
        };
        Ok(ExplicitServicePlacementPreview {
            corners: self.placement_site_corners(&placement),
            center_2d: placement.center_2d,
            support_height_m: placement.support_height_m,
            facing_dir: placement.facing_dir,
            valid: rejection.is_none(),
            rejection,
        })
    }

    /// Validates an explicit building of `kind` at the road frontage nearest `point` without
    /// writing anything: its frontage (a sidewalk; a parking lot's car access), then `land` on the lot's corners (`ZONE-11`: plotted land
    /// refuses; the answer is the buildings the placement will demolish, descending), then
    /// the road overlap and the support solve, which ignores those buildings (they are gone
    /// when the site is placed, and a removed neighbour only lifts a constraint). Every refusal
    /// comes before the caller takes the land; [`Self::place_explicit_site`] then cannot refuse.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare_explicit_placement(
        &self,
        kind: ExplicitPlacementKind,
        asset_id: &str,
        point: Vector2,
        zone_cell_m: f32,
        graph: &RegionGraph,
        road_surface: &RoadbedSystem,
        terrain: &TerrainSystem,
        catalog: &RuntimeEconomyCatalog,
        land: impl FnOnce(&[Vector2; 4]) -> Result<Vec<usize>, ExplicitServicePlacementRejection>,
    ) -> Result<PreparedExplicitPlacement, ExplicitServicePlacementRejection> {
        let mut placement =
            self.resolve_explicit_placement(kind, asset_id, point, zone_cell_m, graph, catalog)?;
        self.validate_explicit_frontage(&placement, graph)?;
        let taken = land(&self.placement_site_corners(&placement))?;
        self.validate_explicit_site_road_overlap(&placement, graph)?;
        self.prepare_site_support(&mut placement, &taken, graph, road_surface, terrain, &mut None)
            .map_err(explicit_rejection_from_site_rejection)?;
        Ok(PreparedExplicitPlacement(placement))
    }

    /// Places a prepared explicit building (after the caller took its land) and returns its
    /// index. Never refuses.
    pub(crate) fn place_explicit_site(
        &mut self,
        prepared: PreparedExplicitPlacement,
        catalog: &RuntimeEconomyCatalog,
        tuning: &RuntimeEconomyTuning,
    ) -> usize {
        let building_idx = self.place_building_instance(prepared.0, None, catalog, tuning);
        debug_log!(
            "economy",
            "explicit site placed building idx={} asset_id={} edge={} center=({:.1}, {:.1}) support_height_m={:.2}",
            building_idx,
            self.buildings[building_idx].asset_id,
            self.buildings[building_idx].edge_idx,
            self.buildings[building_idx].center_x,
            self.buildings[building_idx].center_y,
            self.buildings[building_idx].support_height_m,
        );
        building_idx
    }

    /// [`Self::preview_explicit_placement`] of a service building with no land under it: the
    /// allocator's own checks, for tests without a core.
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn preview_explicit_service_placement(
        &self,
        asset_id: &str,
        point: Vector2,
        zoning: &ZoningSystem,
        graph: &RegionGraph,
        road_surface: &RoadbedSystem,
        terrain: &TerrainSystem,
        catalog: &RuntimeEconomyCatalog,
    ) -> Result<ExplicitServicePlacementPreview, ExplicitServicePlacementRejection> {
        self.preview_explicit_placement(
            ExplicitPlacementKind::Service,
            asset_id,
            point,
            zoning.config.zone_cell_m,
            graph,
            road_surface,
            terrain,
            catalog,
            |_| Ok(Vec::new()),
        )
    }

    /// [`Self::prepare_explicit_placement`] and [`Self::place_explicit_site`] of a service
    /// building with no land under it: the allocator's own checks, for tests without a core.
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn execute_explicit_service_placement(
        &mut self,
        asset_id: &str,
        point: Vector2,
        zoning: &ZoningSystem,
        graph: &RegionGraph,
        road_surface: &RoadbedSystem,
        terrain: &TerrainSystem,
        catalog: &RuntimeEconomyCatalog,
        tuning: &RuntimeEconomyTuning,
    ) -> Result<usize, ExplicitServicePlacementRejection> {
        let prepared = self.prepare_explicit_placement(
            ExplicitPlacementKind::Service,
            asset_id,
            point,
            zoning.config.zone_cell_m,
            graph,
            road_surface,
            terrain,
            catalog,
            |_| Ok(Vec::new()),
        )?;
        Ok(self.place_explicit_site(prepared, catalog, tuning))
    }

    // The frontage's own refusals, through preview and commit alike: a side without a sidewalk,
    // then a parking lot on a frontage cars cannot use. O(1).
    fn validate_explicit_frontage(
        &self,
        placement: &ResolvedPlacement,
        graph: &RegionGraph,
    ) -> Result<(), ExplicitServicePlacementRejection> {
        Self::validate_explicit_frontage_side(placement, graph)?;
        self.validate_explicit_car_frontage(placement, graph)
    }

    // A parking lot fronts a street cars use: its cars enter and leave the bays from that edge
    // (`parking::lots::lot_bays`), and a walkway carries none. Only a lot is refused: another
    // building with a few bays stands on a walkway with them unused, as `lot_bays` reports.
    fn validate_explicit_car_frontage(
        &self,
        placement: &ResolvedPlacement,
        graph: &RegionGraph,
    ) -> Result<(), ExplicitServicePlacementRejection> {
        let lot = self.registry.service_class(&placement.asset_id) == Some("parking");
        if lot && graph.edge(placement.edge_idx).allowed_types & TransitFlags::CAR == 0 {
            Err(ExplicitServicePlacementRejection::NoCarAccess)
        } else {
            Ok(())
        }
    }

    // Every placed building stands on a side with a sidewalk (`ROAD-109`), through preview and
    // commit alike. O(1).
    fn validate_explicit_frontage_side(
        placement: &ResolvedPlacement,
        graph: &RegionGraph,
    ) -> Result<(), ExplicitServicePlacementRejection> {
        if graph.edge(placement.edge_idx).walked_on_side(placement.side) {
            Ok(())
        } else {
            Err(ExplicitServicePlacementRejection::NoSidewalk)
        }
    }

    // The asset checked as `kind` and posed at the road frontage nearest `point`: graph and
    // registry only.
    fn resolve_explicit_placement(
        &self,
        kind: ExplicitPlacementKind,
        asset_id: &str,
        point: Vector2,
        zone_cell_m: f32,
        graph: &RegionGraph,
        catalog: &RuntimeEconomyCatalog,
    ) -> Result<ResolvedPlacement, ExplicitServicePlacementRejection> {
        let params = match kind {
            ExplicitPlacementKind::Service => {
                self.explicit_service_placement_params(asset_id, catalog)
            }
            ExplicitPlacementKind::Industry => {
                self.explicit_industry_placement_params(asset_id, catalog)
            }
        }?;
        self.resolve_explicit_service_placement(asset_id, &params, point, zone_cell_m, graph)
    }

    fn explicit_service_placement_params(
        &self,
        asset_id: &str,
        catalog: &RuntimeEconomyCatalog,
    ) -> Result<AssetPlacementParams, ExplicitServicePlacementRejection> {
        let entry = self
            .registry
            .get(asset_id)
            .ok_or(ExplicitServicePlacementRejection::AssetUnavailable)?;
        let building = entry
            .manifest
            .building
            .as_ref()
            .ok_or(ExplicitServicePlacementRejection::NotServiceBuilding)?;
        if !self.registry.is_city_service_asset(asset_id) {
            return Err(ExplicitServicePlacementRejection::NotServiceBuilding);
        }

        let service_class = self
            .registry
            .service_class(asset_id)
            .ok_or(ExplicitServicePlacementRejection::NotServiceBuilding)?;
        if let Some(expected_service) = expected_utility_service_for_class(service_class) {
            let economy_binding = resolve_building_economy_profile_binding_with_catalog(
                &self.registry,
                catalog,
                asset_id,
            );
            let profile = catalog
                .profile_by_runtime_id(economy_binding.runtime_id)
                .filter(|profile| {
                    !economy_binding.economy_broken
                        && profile.utility_service.as_deref() == Some(expected_service)
                        && matches!(
                            profile.kind,
                            EconomyProfileRuntimeKind::UtilityProducer
                                | EconomyProfileRuntimeKind::UtilityProcessor
                        )
                })
                .ok_or(ExplicitServicePlacementRejection::UtilityProfileUnavailable)?;
            if profile.worker_capacity == 0 {
                return Err(ExplicitServicePlacementRejection::UtilityProfileUnavailable);
            }
        }

        Ok(AssetPlacementParams {
            zone_type: ZoneType::None,
            density: String::new(),
            tags: entry.manifest.tags.clone(),
            width_cells: building.lot_width_cells as usize,
            depth_cells: building.lot_depth_cells as usize,
            initial_level: building.level,
            corner_side: None,
        })
    }

    fn explicit_industry_placement_params(
        &self,
        asset_id: &str,
        catalog: &RuntimeEconomyCatalog,
    ) -> Result<AssetPlacementParams, ExplicitServicePlacementRejection> {
        let entry = self
            .registry
            .get(asset_id)
            .ok_or(ExplicitServicePlacementRejection::AssetUnavailable)?;
        let building = entry
            .manifest
            .building
            .as_ref()
            .ok_or(ExplicitServicePlacementRejection::NotIndustryBuilding)?;
        if !self.registry.is_industry_area_asset(asset_id) {
            return Err(ExplicitServicePlacementRejection::NotIndustryBuilding);
        }
        let economy_binding = resolve_building_economy_profile_binding_with_catalog(
            &self.registry,
            catalog,
            asset_id,
        );
        let profile = catalog
            .profile_by_runtime_id(economy_binding.runtime_id)
            .filter(|_| !economy_binding.economy_broken)
            .ok_or_else(|| {
                if self.registry.is_field_producer_asset(asset_id) {
                    ExplicitServicePlacementRejection::FieldProfileUnavailable
                } else {
                    ExplicitServicePlacementRejection::ExtractorProfileUnavailable
                }
            })?;
        if let Some(resource_id) = self.registry.extractor_resource(asset_id) {
            let Some(resource_runtime_id) = catalog.resource_runtime_id_for_id(resource_id) else {
                return Err(ExplicitServicePlacementRejection::ExtractorProfileUnavailable);
            };
            if profile.kind != EconomyProfileRuntimeKind::Extractor
                || profile.worker_capacity == 0
                || profile.output_port(resource_runtime_id).is_none()
            {
                return Err(ExplicitServicePlacementRejection::ExtractorProfileUnavailable);
            }
        } else if let Some(resource_id) = self.registry.field_resource(asset_id) {
            let Some(resource_runtime_id) = catalog.resource_runtime_id_for_id(resource_id) else {
                return Err(ExplicitServicePlacementRejection::FieldProfileUnavailable);
            };
            if profile.kind != EconomyProfileRuntimeKind::FieldProducer
                || profile.worker_capacity == 0
                || profile.output_port(resource_runtime_id).is_none()
            {
                return Err(ExplicitServicePlacementRejection::FieldProfileUnavailable);
            }
        } else {
            return Err(ExplicitServicePlacementRejection::NotIndustryBuilding);
        }
        if profile.outputs.is_empty() {
            return Err(if self.registry.is_field_producer_asset(asset_id) {
                ExplicitServicePlacementRejection::FieldProfileUnavailable
            } else {
                ExplicitServicePlacementRejection::ExtractorProfileUnavailable
            });
        }

        Ok(AssetPlacementParams {
            zone_type: ZoneType::None,
            density: String::new(),
            tags: entry.manifest.tags.clone(),
            width_cells: building.lot_width_cells as usize,
            depth_cells: building.lot_depth_cells as usize,
            initial_level: building.level,
            corner_side: None,
        })
    }

    fn resolve_explicit_service_placement(
        &self,
        asset_id: &str,
        params: &AssetPlacementParams,
        point: Vector2,
        zone_cell_m: f32,
        graph: &RegionGraph,
    ) -> Result<ResolvedPlacement, ExplicitServicePlacementRejection> {
        let width_m = params.width_cells as f32 * zone_cell_m;
        let depth_m = params.depth_cells as f32 * zone_cell_m;
        if width_m <= 0.0 || depth_m <= 0.0 {
            return Err(ExplicitServicePlacementRejection::RoadFrontageUnavailable);
        }

        let projection = self
            .closest_explicit_service_frontage(point, width_m, depth_m, graph)
            .ok_or(ExplicitServicePlacementRejection::RoadFrontageUnavailable)?;
        let edge = graph
            .get_edge(projection.edge_idx)
            .ok_or(ExplicitServicePlacementRejection::RoadFrontageUnavailable)?;
        let (center_2d, outward, _) = Self::explicit_frontage_transform(
            graph,
            projection.edge_idx,
            projection.t,
            projection.side,
            depth_m,
        )
        .ok_or(ExplicitServicePlacementRejection::RoadFrontageUnavailable)?;

        Ok(ResolvedPlacement {
            replaced_building: None,
            asset_id: asset_id.to_owned(),
            build_generation: 0,
            zone_profile_runtime_id: 0,
            zone_type: params.zone_type,
            initial_level: params.initial_level,
            parcel_id: LandId::NONE,
            edge_idx: projection.edge_idx,
            side: projection.side,
            cell_x: 0,
            width_cells: params.width_cells,
            depth_cells: params.depth_cells,
            zone_cell_m,
            center_2d,
            support_height_m: 0.0,
            facing_dir: -outward,
            frontage_t: projection.t,
            side_offset_m: frontage_side_offset_m(edge, projection.side),
            front_gap_m: [0.0; 3],
            side_road: None,
            plot_choice: None,
            plot: None,
        })
    }

    fn closest_explicit_service_frontage(
        &self,
        point: Vector2,
        width_m: f32,
        depth_m: f32,
        graph: &RegionGraph,
    ) -> Option<super::geometry::RoadFrontageProjection> {
        let search_radius = (width_m * 0.5 + depth_m + EXPLICIT_SERVICE_FRONTAGE_SEARCH_MARGIN_M)
            .max(EXPLICIT_SERVICE_FRONTAGE_MIN_SEARCH_M);
        let mut candidates =
            graph.get_edges_near_point(Vector3::new(point.x, 0.0, point.y), search_radius);
        candidates.sort_unstable();
        candidates.dedup();

        let mut best: Option<super::geometry::RoadFrontageProjection> = None;
        for edge_idx in candidates {
            let Some(edge) = graph.get_edge(edge_idx) else {
                continue;
            };
            if edge.no_building_spawn
                || !graph.fronts_ground(edge_idx)
                || edge.physical_length < width_m.max(1.0)
                || edge.physical_geometry.len() < 2
            {
                continue;
            }
            let Some(projection) = Self::project_point_to_edge_centerline(edge_idx, edge, point)
            else {
                continue;
            };
            let half_width_t = (width_m * 0.5 / edge.physical_length).clamp(0.0, 0.49);
            let t = projection.t.clamp(half_width_t, 1.0 - half_width_t);
            let centerline = Self::sample_pos_on_edge(graph, edge_idx, t);
            let dist_sq = centerline.distance_squared_to(point);
            if dist_sq > search_radius * search_radius {
                continue;
            }
            let candidate = super::geometry::RoadFrontageProjection {
                edge_idx,
                t,
                side: projection.side,
                dist_sq,
            };
            if best.as_ref().is_none_or(|best| {
                candidate
                    .dist_sq
                    .total_cmp(&best.dist_sq)
                    .then(candidate.edge_idx.cmp(&best.edge_idx))
                    .is_lt()
            }) {
                best = Some(candidate);
            }
        }
        best
    }

    fn validate_explicit_site_road_overlap(
        &self,
        placement: &ResolvedPlacement,
        graph: &RegionGraph,
    ) -> Result<(), ExplicitServicePlacementRejection> {
        let site_corners = self.placement_site_corners(placement);
        let (min_x, min_z, max_x, max_z) = polygon_bounds(&site_corners);
        let nearby_edges = graph.get_edges_near_aabb(
            Vector3::new(
                min_x - EXPLICIT_SERVICE_ROAD_OVERLAP_QUERY_PAD_M,
                0.0,
                min_z - EXPLICIT_SERVICE_ROAD_OVERLAP_QUERY_PAD_M,
            ),
            Vector3::new(
                max_x + EXPLICIT_SERVICE_ROAD_OVERLAP_QUERY_PAD_M,
                0.0,
                max_z + EXPLICIT_SERVICE_ROAD_OVERLAP_QUERY_PAD_M,
            ),
        );
        for edge_idx in nearby_edges {
            let Some(edge) = graph.get_edge(edge_idx) else {
                continue;
            };
            // A tunnel's bore lies in the hill under the site (`ROAD-61` round R8h).
            if edge.deleted || edge.class == EdgeClass::Tunnel || edge.physical_geometry.len() < 2 {
                continue;
            }
            let road_half_width = road_collision_half_width_m(edge);
            for segment in edge.physical_geometry.windows(2) {
                // A pocket edge's road spans the half-width about its carriageway's axis
                // (`ROAD-95`, D17).
                let (start, end) = edge.carriageway_segment(
                    Vector2::new(segment[0].x, segment[0].z),
                    Vector2::new(segment[1].x, segment[1].z),
                );
                let delta = end - start;
                if delta.length_squared()
                    <= EXPLICIT_SERVICE_SITE_OVERLAP_EPS_M * EXPLICIT_SERVICE_SITE_OVERLAP_EPS_M
                {
                    continue;
                }
                let tangent = delta.normalized();
                let normal = Vector2::new(tangent.y, -tangent.x);
                let road_corners = [
                    start - normal * road_half_width,
                    end - normal * road_half_width,
                    end + normal * road_half_width,
                    start + normal * road_half_width,
                ];
                if flat_support_footprints_overlap(
                    &site_corners,
                    &road_corners,
                    EXPLICIT_SERVICE_SITE_OVERLAP_EPS_M,
                ) {
                    debug_log!(
                        "economy",
                        "explicit service placement rejected: asset={} site overlaps road edge={} bounds=({:.1},{:.1})-({:.1},{:.1})",
                        placement.asset_id,
                        edge_idx,
                        min_x,
                        min_z,
                        max_x,
                        max_z,
                    );
                    return Err(ExplicitServicePlacementRejection::RoadOverlap);
                }
            }
        }
        Ok(())
    }

    /// Checks reserved explicit-building lots, including land outside their flat support surfaces.
    // Tests' entry since `PARCEL-12` round Z1a: goes with its tests.
    #[cfg(test)]
    pub(crate) fn parcel_geometry_overlaps_explicit_site(
        &self,
        geometry: &ParcelGeometry,
        zone_cell_m: f32,
    ) -> bool {
        self.zoning_footprint_overlaps_explicit_site(
            geometry.aabb_min,
            geometry.aabb_max,
            zone_cell_m,
            |lot| {
                flat_support_footprints_overlap(
                    &geometry.corners,
                    lot,
                    EXPLICIT_SERVICE_SITE_OVERLAP_EPS_M,
                )
            },
        )
    }

    /// Checks cell/derived-lot reservations through the same explicit-site index with strict edges.
    pub(crate) fn cell_footprint_overlaps_explicit_site(
        &self,
        footprint: &PolygonFootprint,
        zone_cell_m: f32,
    ) -> bool {
        self.zoning_footprint_overlaps_explicit_site(
            footprint.min,
            footprint.max,
            zone_cell_m,
            |lot| footprint.overlaps(&PolygonFootprint::new(lot)),
        )
    }

    /// The explicit cell sites' lots for a pending cell-lot plan (`ROAD-68-G` part 7), which
    /// answers [`Self::cell_footprint_overlaps_explicit_site`] as this allocator does now.
    /// Call it with the site query index prepared. O(explicit sites).
    pub(crate) fn explicit_site_snapshot(&self) -> ExplicitSiteSnapshot {
        debug_assert!(self.building_site_query_index_ready());
        let sites = if self.has_explicit_cell_sites() {
            self.explicit_cell_sites
                .iter()
                .filter_map(|&building_idx| {
                    let building = self.buildings.get(building_idx)?;
                    let site = self.building_sites.get(building_idx)?;
                    let center = Vector3::new(building.center_x, 0.0, building.center_y);
                    Some(ExplicitSite {
                        building: building_idx,
                        chunk: RegionGraph::get_chunk_coords(center),
                        lot_bounds: site.lot_bounds(),
                        lot: site.lot_footprint_world,
                    })
                })
                .collect()
        } else {
            Vec::new()
        };
        let mut by_chunk: HashMap<(i32, i32), Vec<u32>> = HashMap::new();
        for (position, site) in (0_u32..).zip(&sites) {
            by_chunk.entry(site.chunk).or_default().push(position);
        }
        ExplicitSiteSnapshot {
            sites,
            by_chunk,
            max_lot_radius_cells: self.max_lot_radius_cells,
        }
    }

    /// Whether `snapshot` still holds this allocator's explicit cell sites: the same buildings,
    /// lots and largest lot radius. Call it with the site query index prepared. O(explicit
    /// sites), allocation-free.
    pub(crate) fn explicit_site_snapshot_is_current(
        &self,
        snapshot: &ExplicitSiteSnapshot,
    ) -> bool {
        debug_assert!(self.building_site_query_index_ready());
        let sites: &[usize] = if self.has_explicit_cell_sites() {
            &self.explicit_cell_sites
        } else {
            &[]
        };
        sites.len() == snapshot.sites.len()
            && (sites.is_empty() || snapshot.max_lot_radius_cells == self.max_lot_radius_cells)
            && sites.iter().zip(&snapshot.sites).all(|(&building_idx, site)| {
                site.building == building_idx
                    && self
                        .building_sites
                        .get(building_idx)
                        .is_some_and(|live| live.lot_footprint_world == site.lot)
            })
    }

    fn zoning_footprint_overlaps_explicit_site(
        &self,
        min: Vector2,
        max: Vector2,
        zone_cell_m: f32,
        overlaps: impl Fn(&[Vector2; 4]) -> bool,
    ) -> bool {
        self.first_explicit_site_lot(min, max, zone_cell_m, None, overlaps)
            .is_some()
    }

    /// How many buildings an explicit-site query of `min`..`max` visits: the locality
    /// benchmark's witness that a placement's site test follows its neighbourhood.
    #[cfg(test)]
    pub(crate) fn explicit_site_candidate_count(
        &self,
        min: Vector2,
        max: Vector2,
        zone_cell_m: f32,
    ) -> usize {
        self.lot_candidate_indices_for_bounds((min.x, min.y, max.x, max.y), zone_cell_m, None)
            .len()
    }

    /// The lowest-index explicit cell site (a plotted building: no parcel, no zone) other than
    /// `ignore` whose lot bounds meet `min`..`max` and whose lot passes `test` (`ZONE-09`: a
    /// road piece over it; `ZONE-11`: a placement's lot or polygon, its owner ignored). Read
    /// with the site query index prepared, else every site is a candidate. `test` must not
    /// depend on the order it is called in. O(sites in the chunks the bounds touch, widened by
    /// the largest lot), allocation-free with the index prepared.
    pub(crate) fn first_explicit_site_lot(
        &self,
        min: Vector2,
        max: Vector2,
        zone_cell_m: f32,
        ignore: Option<usize>,
        mut test: impl FnMut(&[Vector2; 4]) -> bool,
    ) -> Option<usize> {
        if !self.has_explicit_cell_sites() {
            return None;
        }
        let mut passes = |building_idx: usize| {
            let (Some(building), Some(site)) = (
                self.buildings.get(building_idx),
                self.building_sites.get(building_idx),
            ) else {
                return false;
            };
            if !building.parcel_id.is_none() || building.zone_type != ZoneType::None {
                return false;
            }
            let (site_min_x, site_min_z, site_max_x, site_max_z) = site.lot_bounds();
            !(site_min_x > max.x || site_max_x < min.x || site_min_z > max.y || site_max_z < min.y)
                && test(&site.lot_footprint_world)
        };
        if !self.site_chunks_ready() {
            return self
                .lot_candidate_indices_for_bounds((min.x, min.y, max.x, max.y), zone_cell_m, ignore)
                .into_iter()
                .find(|&building_idx| passes(building_idx));
        }
        // The chunk lists read in place, as `ExplicitSiteSnapshot::first_lot` reads its own: the
        // lowest passing index of their union, which the ascending scan of the merged, sorted
        // lists finds first, without copying and sorting every building of those chunks per
        // query (a cell's site test, `ZONE-16` round Z16P). An index at or above the lowest
        // found is skipped, so repeats across lists need no merge.
        let [min_chunk_x, min_chunk_z, max_chunk_x, max_chunk_z] = lot_candidate_chunks(
            (min.x, min.y, max.x, max.y),
            self.max_lot_radius_cells,
            zone_cell_m,
        );
        let mut first = None;
        for chunk_x in min_chunk_x..=max_chunk_x {
            for chunk_z in min_chunk_z..=max_chunk_z {
                let indices = self.building_chunks.get(&(chunk_x, chunk_z));
                for &building_idx in indices.into_iter().flatten() {
                    if first.is_none_or(|first| building_idx < first)
                        && building_idx < self.building_sites.len()
                        && Some(building_idx) != ignore
                        && passes(building_idx)
                    {
                        first = Some(building_idx);
                    }
                }
            }
        }
        first
    }

    fn placement_overlaps_existing_flat_support(&self, placement: &ResolvedPlacement) -> bool {
        if self
            .field_clearance
            .overlaps_polygon(&self.placement_site_corners(placement))
        {
            return true;
        }
        if self.building_sites.is_empty() {
            return false;
        }
        let (min_x, min_z, max_x, max_z) = self.placement_site_bounds(placement);
        let candidate_indices = self.lot_candidate_indices_for_bounds(
            (min_x, min_z, max_x, max_z),
            placement.zone_cell_m,
            placement.replaced_building,
        );
        if candidate_indices.is_empty() {
            return false;
        }

        let footprint_world = self.placement_required_flat_support_footprint(placement);
        let (flat_min_x, flat_min_z, flat_max_x, flat_max_z) = polygon_bounds(&footprint_world);
        for building_idx in candidate_indices {
            let Some(site) = self.building_sites.get(building_idx) else {
                continue;
            };
            let (site_min_x, site_min_z, site_max_x, site_max_z) = site.bounds();
            if site_min_x > flat_max_x + BUILDING_SITE_NEIGHBOR_EPS_M
                || site_max_x < flat_min_x - BUILDING_SITE_NEIGHBOR_EPS_M
                || site_min_z > flat_max_z + BUILDING_SITE_NEIGHBOR_EPS_M
                || site_max_z < flat_min_z - BUILDING_SITE_NEIGHBOR_EPS_M
            {
                continue;
            }
            if flat_support_footprints_overlap(
                &footprint_world,
                &site.footprint_world,
                BUILDING_SITE_NEIGHBOR_EPS_M,
            ) {
                return true;
            }
        }
        false
    }

    fn validate_site_support_tie_in(
        &self,
        placement: &ResolvedPlacement,
        graph: &RegionGraph,
        road_surface: &RoadbedSystem,
        terrain: &TerrainSystem,
    ) -> Result<(), DemandSpawnPlacementRejection> {
        let footprint_world = self.placement_required_flat_support_footprint(placement);
        if building_site_support_tie_in_is_valid(
            &footprint_world,
            placement.support_height_m,
            terrain,
            graph,
            road_surface,
        ) {
            return Ok(());
        }

        let (min_x, min_z, max_x, max_z) = self.placement_site_bounds(placement);
        debug_log!(
            "economy",
            "building placement rejected: asset={} parcel={} flat support footprint cannot tie into surrounding terrain/road within slope budget bounds=({:.1},{:.1})-({:.1},{:.1}) support_height_m={:.2}",
            placement.asset_id,
            placement.parcel_id,
            min_x,
            min_z,
            max_x,
            max_z,
            placement.support_height_m,
        );
        Err(DemandSpawnPlacementRejection::SiteSupportTieInInvalid)
    }

    /// Validates new asset support at the committed pose/height, excluding only its own old site.
    pub(super) fn replacement_site_is_valid(
        &self,
        building_idx: usize,
        asset_id: &str,
        zone_cell_m: f32,
        graph: &RegionGraph,
        environment: BuildingSiteEnvironment<'_>,
        pose: Option<(Vector2, Vector2)>,
    ) -> bool {
        let Some(mut placement) = self.standing_placement(building_idx, asset_id, zone_cell_m, graph)
        else {
            return false;
        };
        // a house's new layout on its generated plot stands at its own pose (round P13c)
        if let Some((center, facing)) = pose {
            placement.center_2d = center;
            placement.facing_dir = facing;
        }
        if self.placement_overlaps_existing_flat_support(&placement) {
            return false;
        }
        let Ok((_, connections)) =
            self.resolve_site_support_connections(&placement, graph, environment.road_surface)
        else {
            return false;
        };
        self.finalize_site_support(
            &mut placement,
            &connections,
            &[],
            graph,
            environment.road_surface,
            environment.terrain,
            &mut None,
        )
        .is_ok()
            && placement.support_height_m == self.buildings[building_idx].support_height_m
    }

    // Building `building_idx`'s placement as it stands, with `asset_id`, at its support height;
    // `None` when its road is gone. O(1) beyond the asset id's copy.
    fn standing_placement(
        &self,
        building_idx: usize,
        asset_id: &str,
        zone_cell_m: f32,
        graph: &RegionGraph,
    ) -> Option<ResolvedPlacement> {
        let building = &self.buildings[building_idx];
        let edge = graph
            .get_edge(building.edge_idx)
            .filter(|edge| !edge.deleted)?;
        Some(ResolvedPlacement {
            replaced_building: Some(building_idx),
            asset_id: asset_id.to_owned(),
            build_generation: building.build_generation,
            zone_profile_runtime_id: building.zone_profile_runtime_id,
            zone_type: building.zone_type,
            initial_level: building.level,
            parcel_id: building.parcel_id,
            edge_idx: building.edge_idx,
            side: building.side,
            cell_x: building.cell_x,
            width_cells: building.width_cells as usize,
            depth_cells: building.depth_cells as usize,
            zone_cell_m,
            center_2d: Vector2::new(building.center_x, building.center_y),
            support_height_m: building.support_height_m,
            facing_dir: building.facing_dir,
            frontage_t: building.frontage_t,
            side_offset_m: frontage_side_offset_m(edge, building.side),
            front_gap_m: [0.0; 3],
            side_road: building.side_road,
            plot_choice: building.plot_choice,
            plot: None,
        })
    }

    /// The support height placement would choose for building `building_idx` on the roads and
    /// ground as they stand now (`TERRAIN-75`, "Roads follow"): the height closest to its street
    /// connection that the tie-ins and the driveway grade allow, as placement solves it
    /// (`prepare_site_support`), with its support footprint; `None` when no height is allowed.
    /// The plan-view checks are not repeated: a re-seat moves nothing in plan. Neighbours are
    /// not checked here ([`Self::support_height_fits_neighbours`]). O(one support solve).
    pub(crate) fn reseated_support_height(
        &self,
        building_idx: usize,
        zone_cell_m: f32,
        graph: &RegionGraph,
        environment: BuildingSiteEnvironment<'_>,
    ) -> Option<(f32, Vec<Vector2>)> {
        let asset_id = &self.buildings[building_idx].asset_id;
        let mut placement = self.standing_placement(building_idx, asset_id, zone_cell_m, graph)?;
        let (preferred, connections) = self
            .resolve_site_support_connections(&placement, graph, environment.road_surface)
            .ok()?;
        let footprint = self.placement_required_flat_support_footprint(&placement);
        let setback = self.placement_setback_band(&placement, &footprint, environment.road_surface);
        // The neighbours are checked after, against the buildings that keep their height.
        placement.support_height_m = super::site::solve_building_site_support_height(
            &footprint,
            preferred,
            &connections,
            true,
            setback,
            |low, high| (low, high),
            environment.terrain,
            graph,
            environment.road_surface,
        )
        .ok()?;
        self.validate_site_support_tie_in(
            &placement,
            graph,
            environment.road_surface,
            environment.terrain,
        )
        .ok()?;
        Some((placement.support_height_m, footprint))
    }

    /// The street connection height placement prefers for building `building_idx` now: its
    /// primary driveway's road height, else its frontage's.
    #[cfg(test)]
    pub(crate) fn support_connection_height(
        &self,
        building_idx: usize,
        zone_cell_m: f32,
        graph: &RegionGraph,
        road_surface: &RoadbedSystem,
    ) -> Option<f32> {
        let asset_id = &self.buildings[building_idx].asset_id;
        let placement = self.standing_placement(building_idx, asset_id, zone_cell_m, graph)?;
        self.resolve_site_support_connections(&placement, graph, road_surface)
            .ok()
            .map(|(height, _)| height)
    }

    /// Whether building `building_idx`'s support `footprint` at `height_m` keeps the placement
    /// neighbour rule (`TERRAIN-83`: within `0.5 d + 2 m` of every pad `d` away) against every
    /// site but its own and those of `moving` (descending), the buildings re-seated with it,
    /// which are no fixed neighbours. `O(neighbour_support_band)`.
    pub(crate) fn support_height_fits_neighbours(
        &self,
        building_idx: usize,
        footprint: &[Vector2],
        height_m: f32,
        moving: &[usize],
    ) -> bool {
        let skip = |idx: usize| idx == building_idx || descending_holds(moving, idx);
        let (low, high) = self.neighbour_support_band(
            footprint,
            (height_m, height_m),
            super::site::NEIGHBOUR_REACH_M,
            skip,
        );
        low <= high
    }

    // All placement modes resolve and validate the same road-attached support plane. `taken`
    // (descending) are the buildings the placement demolishes (`ZONE-11`), no neighbours.
    // `read` receives what the solve read of its neighbours, when it came that far.
    fn prepare_site_support(
        &self,
        placement: &mut ResolvedPlacement,
        taken: &[usize],
        graph: &RegionGraph,
        road_surface: &RoadbedSystem,
        terrain: &TerrainSystem,
        read: &mut Option<NeighbourRead>,
    ) -> Result<(), DemandSpawnPlacementRejection> {
        #[cfg(test)]
        if self.site_refused_at(placement.center_2d) {
            return Err(DemandSpawnPlacementRejection::WallsOnRoad);
        }
        if self.placement_walls_meet_roads(placement, road_surface) {
            return Err(DemandSpawnPlacementRejection::WallsOnRoad);
        }
        if self.placement_driveway_at_junction(placement, graph) {
            return Err(DemandSpawnPlacementRejection::DrivewayAtJunction);
        }
        let (preferred_height, connections) =
            self.resolve_site_support_connections(placement, graph, road_surface)?;
        placement.support_height_m = preferred_height;
        // The verges along the site's lot front (a generated plot's recipe rectangle, round
        // P13c), or the placement's whole cells without an asset.
        placement.front_gap_m = match self.placement_site(placement) {
            Some(site) => site
                .world_front(placement.zone_cell_m, placement.center_2d, placement.facing_dir)
                .gaps(graph, placement.facing_dir),
            None => {
                let [half_width, half_depth] = placement_lot(None, placement).half_size();
                super::geometry::lot_front_gaps(
                    graph,
                    placement.center_2d,
                    placement.facing_dir,
                    half_width,
                    half_depth,
                )
            }
        };
        self.finalize_site_support(
            placement,
            &connections,
            taken,
            graph,
            road_surface,
            terrain,
            read,
        )
    }

    // The support solve with the neighbour rule (`TERRAIN-83`) as one more interval: every
    // standing pad within the graded terrain's cap but the replaced building's and `taken`'s.
    #[allow(clippy::too_many_arguments)]
    fn finalize_site_support(
        &self,
        placement: &mut ResolvedPlacement,
        connections: &[(Vector2, f32)],
        taken: &[usize],
        graph: &RegionGraph,
        road_surface: &RoadbedSystem,
        terrain: &TerrainSystem,
        read: &mut Option<NeighbourRead>,
    ) -> Result<(), DemandSpawnPlacementRejection> {
        let footprint = self.placement_required_flat_support_footprint(placement);
        let setback = self.placement_setback_band(placement, &footprint, road_surface);
        let replaced = placement.replaced_building;
        let skip = |idx: usize| Some(idx) == replaced || descending_holds(taken, idx);
        placement.support_height_m = super::site::solve_building_site_support_height(
            &footprint,
            placement.support_height_m,
            connections,
            true,
            setback,
            |low, high| {
                let band = self.neighbour_support_band(
                    &footprint,
                    (low, high),
                    super::site::NEIGHBOUR_REACH_M,
                    skip,
                );
                *read = Some(NeighbourRead {
                    start: (low, high),
                    band,
                });
                band
            },
            terrain,
            graph,
            road_surface,
        )?;
        self.validate_site_support_tie_in(placement, graph, road_surface, terrain)
    }

    fn resolve_site_support_connections(
        &self,
        placement: &ResolvedPlacement,
        graph: &RegionGraph,
        road_surface: &RoadbedSystem,
    ) -> Result<(f32, Vec<(Vector2, f32)>), DemandSpawnPlacementRejection> {
        if !road_surface.is_current() {
            return Err(DemandSpawnPlacementRejection::FrontageRoadSurfaceMissing);
        }
        let driveway_candidates =
            self.driveway_connection_candidates(placement, graph, road_surface);
        if !driveway_candidates.is_empty() {
            if let Some(missing) = driveway_candidates
                .iter()
                .find(|candidate| candidate.height_m.is_none())
            {
                debug_log!(
                    "economy",
                    "building placement rejected: asset={} parcel={} driveway '{}' connection on claimed edge {} could not resolve a road surface",
                    placement.asset_id,
                    placement.parcel_id,
                    missing.name,
                    placement.edge_idx,
                );
                return Err(DemandSpawnPlacementRejection::DrivewayRoadSurfaceMissing);
            }

            // Every driveway's own 1:2 interval enters the support solve, which refuses a site
            // whose driveways no single height meets (`TERRAIN-82`).
            let Some(primary_height) = driveway_candidates[0].height_m else {
                return Err(DemandSpawnPlacementRejection::DrivewayRoadSurfaceMissing);
            };
            return Ok((
                primary_height,
                driveway_candidates
                    .into_iter()
                    .filter_map(|c| c.height_m.map(|h| (c.connection_pos, h)))
                    .collect(),
            ));
        }

        if self.driveway_anchor_count(placement) > 0 {
            debug_log!(
                "economy",
                "building placement rejected: asset={} parcel={} has driveway anchors but no valid claimed-edge driveway connection",
                placement.asset_id,
                placement.parcel_id,
            );
            return Err(DemandSpawnPlacementRejection::DrivewayConnectionMissing);
        }

        if let Some(frontage_height) =
            self.frontage_connection_height(placement, graph, road_surface)
        {
            let point = Self::claimed_road_side_connection_pos(
                graph,
                placement.edge_idx,
                placement.side,
                placement.frontage_t,
            )
            .ok_or(DemandSpawnPlacementRejection::FrontageRoadSurfaceMissing)?;
            return Ok((frontage_height, vec![(point, frontage_height)]));
        }

        debug_log!(
            "economy",
            "building placement rejected: asset={} parcel={} frontage connection on claimed edge {} could not resolve a road surface",
            placement.asset_id,
            placement.parcel_id,
            placement.edge_idx,
        );
        Err(DemandSpawnPlacementRejection::FrontageRoadSurfaceMissing)
    }

    // Whether a Driveway under the junction rule (a generated plot's, `PARCEL-47`, a corner
    // asset's, `ZONE-15`, or a freight one, `ZONE-23`) cuts its kerb into a junction on the street
    // it serves: the lot proof's rule, so the asset is refused for this lot rather than built
    // with bays or docks it cannot reach. An asset with no such Driveway projects nothing.
    // O(anchors).
    fn placement_driveway_at_junction(
        &self,
        placement: &ResolvedPlacement,
        graph: &RegionGraph,
    ) -> bool {
        use crate::simulation::parking::obeys_junction_rule;
        let Some(site) = self.placement_site(placement) else {
            return false;
        };
        let ruled = |anchor: &crate::assets::Anchor| {
            anchor.anchor_type == AnchorType::Driveway && obeys_junction_rule(&site, anchor)
        };
        site.anchors.iter().any(ruled)
            && self
                .placement_driveways(&site, placement, graph)
                .any(|driveway| ruled(driveway.anchor) && !driveway.clear_of_junctions)
    }

    // The site the placement's asset would stand on, on the placement's lot (`PARCEL-13` round
    // P13b): its asset's own, borrowed; a house on a generated plot's (round P13c), borrowed
    // too. O(1), no allocation.
    fn placement_site(&self, placement: &ResolvedPlacement) -> Option<Site<'_>> {
        let entry = self.registry.get(&placement.asset_id)?;
        let cells = [placement.width_cells, placement.depth_cells].map(|c| c as u16);
        Some(Site::of_placed(entry, placement.plot_choice, cells))
    }

    // Each Driveway of the placement's asset on the road of the street it serves (`ZONE-15`):
    // its world position, road and station. A side-street Driveway without a recorded side
    // street, or on a dead or degenerate road, is left out. O(anchors).
    fn placement_driveways<'a>(
        &'a self,
        site: &'a Site<'_>,
        placement: &'a ResolvedPlacement,
        graph: &'a RegionGraph,
    ) -> impl Iterator<Item = PlacedDriveway<'a>> + 'a {
        let (basis_x, basis_z) =
            crate::simulation::buildings::allocator::entrance::building_local_xz_basis(
                placement.facing_dir,
                site.asset.manifest.building_frontage_forward(),
            );
        site.anchors
            .iter()
            .enumerate()
            .filter(|(_, anchor)| anchor.anchor_type == AnchorType::Driveway)
            .filter_map(move |(authored_order, anchor)| {
                let street = site.driveway_street(anchor);
                let (edge_idx, side) = match street {
                    crate::assets::AnchorStreet::Front => (placement.edge_idx, placement.side),
                    crate::assets::AnchorStreet::Side => {
                        let road = placement.side_road?;
                        (road.edge_idx(), road.side())
                    }
                };
                let edge = graph.get_edge(edge_idx).filter(|edge| {
                    !edge.deleted && edge.physical_length > 1e-6 && edge.physical_geometry.len() >= 2
                })?;
                let pos =
                    placement.center_2d + basis_x * anchor.position[0] + basis_z * anchor.position[2];
                let station_m = Self::project_point_to_polyline_s(&edge.physical_geometry, pos);
                Some(PlacedDriveway {
                    anchor,
                    authored_order,
                    pos,
                    edge_idx,
                    side,
                    edge_t: station_m / edge.physical_length,
                    clear_of_junctions: crate::simulation::parking::kerb_cut_clear_of_junctions(
                        edge,
                        station_m,
                        anchor.width_m.unwrap_or(3.0),
                    ),
                })
            })
    }

    fn driveway_anchor_count(&self, placement: &ResolvedPlacement) -> usize {
        self.placement_site(placement).map_or(0, |site| {
            (site.anchors.iter())
                .filter(|anchor| anchor.anchor_type == AnchorType::Driveway)
                .count()
        })
    }

    fn driveway_connection_candidates(
        &self,
        placement: &ResolvedPlacement,
        graph: &RegionGraph,
        road_surface: &RoadbedSystem,
    ) -> Vec<DrivewayConnectionCandidate> {
        let Some(edge) = graph.get_edge(placement.edge_idx) else {
            return Vec::new();
        };
        if edge.deleted || edge.physical_length <= 1e-6 || edge.physical_geometry.len() < 2 {
            return Vec::new();
        };
        let Some(site) = self.placement_site(placement) else {
            return Vec::new();
        };
        // The lot's front centre (`docs/parcels.md` section 21.12): an authored site's centred
        // lot fronting +Z by its z half, as before; a generated site's recipe rectangle.
        let frontage_center = (site.world_front(
            placement.zone_cell_m,
            placement.center_2d,
            placement.facing_dir,
        ))
        .front;
        let inward_dir = if placement.facing_dir.length_squared() > 1e-12 {
            -placement.facing_dir.normalized()
        } else {
            Vector2::new(0.0, 1.0)
        };
        // Each Driveway connects to the road of the street it serves (`ZONE-15`).
        let mut driveways = self
            .placement_driveways(&site, placement, graph)
            .filter_map(|driveway| {
                let connection_pos = Self::claimed_road_side_connection_pos(
                    graph,
                    driveway.edge_idx,
                    driveway.side,
                    driveway.edge_t,
                )?;
                let height_m = road_surface.height_at(connection_pos.x, connection_pos.y);
                Some(DrivewayConnectionCandidate {
                    connection_pos,
                    name: driveway.anchor.name.clone(),
                    authored_order: driveway.authored_order,
                    distance_to_frontage_m: (driveway.pos - frontage_center).dot(inward_dir).abs(),
                    height_m,
                })
            })
            .collect::<Vec<_>>();
        sort_driveway_connection_candidates(&mut driveways);
        driveways
    }

    fn frontage_connection_height(
        &self,
        placement: &ResolvedPlacement,
        graph: &RegionGraph,
        road_surface: &RoadbedSystem,
    ) -> Option<f32> {
        let pos = Self::claimed_road_side_connection_pos(
            graph,
            placement.edge_idx,
            placement.side,
            placement.frontage_t,
        )?;
        road_surface.height_at(pos.x, pos.y)
    }

    /// Frontage's claimed road-side point, shared by placement and parking sweep validation.
    /// O(edge polyline knots); missing, deleted or degenerate frontage returns no connection.
    pub(crate) fn claimed_road_side_connection_pos(
        graph: &RegionGraph,
        edge_idx: usize,
        side: i8,
        edge_t: f32,
    ) -> Option<Vector2> {
        let edge = graph.get_edge(edge_idx)?;
        if edge.deleted || edge.physical_length <= 1e-6 || edge.physical_geometry.len() < 2 {
            return None;
        }
        let center = Self::sample_pos_on_edge(graph, edge_idx, edge_t);
        let tangent = Self::sample_tangent_on_edge(graph, edge_idx, edge_t);
        if tangent.length_squared() <= 1e-12 {
            return None;
        }
        let normal = Vector2::new(tangent.y, -tangent.x) * side as f32;
        Some(center + normal * road_connection_lateral_offset_m(edge, side))
    }

    fn lot_candidate_indices_for_bounds(
        &self,
        bounds: (f32, f32, f32, f32),
        zone_cell_m: f32,
        excluded_building: Option<usize>,
    ) -> Vec<usize> {
        if !self.site_chunks_ready() {
            return (0..self.building_sites.len())
                .filter(|i| Some(*i) != excluded_building)
                .collect();
        }

        let [min_chunk_x, min_chunk_z, max_chunk_x, max_chunk_z] =
            lot_candidate_chunks(bounds, self.max_lot_radius_cells, zone_cell_m);

        let mut candidates = Vec::new();
        for chunk_x in min_chunk_x..=max_chunk_x {
            for chunk_z in min_chunk_z..=max_chunk_z {
                let Some(indices) = self.building_chunks.get(&(chunk_x, chunk_z)) else {
                    continue;
                };
                candidates.extend(indices.iter().copied());
            }
        }
        candidates.sort_unstable();
        candidates.dedup();
        candidates.retain(|&idx| idx < self.building_sites.len() && Some(idx) != excluded_building);
        candidates
    }

    fn placement_site_corners(&self, placement: &ResolvedPlacement) -> [Vector2; 4] {
        let site = self.placement_site(placement);
        let frontage_forward = (site.as_ref())
            .map(|site| site.asset.manifest.building_frontage_forward())
            .unwrap_or([0.0, 0.0, 1.0]);
        let (basis_x, basis_z) =
            crate::simulation::buildings::allocator::entrance::building_local_xz_basis(
                placement.facing_dir,
                frontage_forward,
            );
        placement_lot(site.as_ref(), placement)
            .corners()
            .map(|[x, z]| placement.center_2d + basis_x * x + basis_z * z)
    }

    fn placement_site_bounds(&self, placement: &ResolvedPlacement) -> (f32, f32, f32, f32) {
        let points = self.placement_site_corners(placement);
        let mut min_x = f32::INFINITY;
        let mut min_z = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_z = f32::NEG_INFINITY;
        for point in points {
            min_x = min_x.min(point.x);
            min_z = min_z.min(point.y);
            max_x = max_x.max(point.x);
            max_z = max_z.max(point.y);
        }
        (min_x, min_z, max_x, max_z)
    }

    // Whether the placement's walls meet an exposed road surface with positive area (`ZONE-16`,
    // rule 2): a design built into its lot's corner, on a corner lot whose sidewalk rounds into
    // that corner. A wall flush with a side line along a neighbouring lot, or with the street
    // line, only touches. O(walls * road triangles in each wall's bounds), once per verdict (the
    // site feasibility cache keeps it with the road pieces in the lot's reach).
    fn placement_walls_meet_roads(
        &self,
        placement: &ResolvedPlacement,
        road_surface: &RoadbedSystem,
    ) -> bool {
        let site = self.placement_site(placement);
        let [width, depth] = placement_lot(site.as_ref(), placement).size();
        let lot_m = Vector2::new(width, depth);
        self.any_wall_world(
            &placement.asset_id,
            placement.center_2d,
            placement.facing_dir,
            lot_m,
            |wall| PolygonFootprint::from_precise_slice(wall).overlaps_exposed_roads(road_surface),
        )
    }

    fn placement_required_flat_support_footprint(
        &self,
        placement: &ResolvedPlacement,
    ) -> Vec<Vector2> {
        let site = self.placement_site(placement);
        let lot = placement_lot(site.as_ref(), placement);
        Self::support_footprint_world(site.as_ref(), lot, placement.center_2d, placement.facing_dir)
    }

    // The pad heights the placement's setback ramps allow (`BUILD-05`): unbounded for an asset
    // without a setback surface. `site::placement_setback_band`.
    fn placement_setback_band(
        &self,
        placement: &ResolvedPlacement,
        footprint: &[Vector2],
        road_surface: &RoadbedSystem,
    ) -> (f32, f32) {
        let Some(site) = self.placement_site(placement) else {
            return (f32::NEG_INFINITY, f32::INFINITY);
        };
        super::site::placement_setback_band(
            &site,
            placement.center_2d,
            placement.facing_dir,
            &self.placement_site_corners(placement),
            footprint,
            road_surface,
        )
    }

    fn place_building_instance(
        &mut self,
        placement: ResolvedPlacement,
        applicant_seed: Option<u64>,
        catalog: &RuntimeEconomyCatalog,
        tuning: &RuntimeEconomyTuning,
    ) -> usize {
        let applicant_seed = applicant_seed.unwrap_or_else(|| self.next_city_applicant_seed());
        let economy_binding = resolve_building_economy_profile_binding_with_catalog(
            &self.registry,
            catalog,
            &placement.asset_id,
        );
        let resource_count = catalog.resource_count();

        // Seed starting inventory for output ports when the profile specifies it.
        // This lets stores open with stock already on shelves before the first freight
        // delivery arrives, which is critical during the startup phase.
        let mut resource_inventory = vec![0.0f32; resource_count];
        if let Some(profile) = catalog.profile_by_runtime_id(economy_binding.runtime_id)
            && profile.starting_inventory_days > 0.0
        {
            for output in &profile.outputs {
                let cap = profile.output_buffer_capacity_units_for(output);
                let seed = (output.units_per_day * profile.starting_inventory_days).min(cap);
                // resource_inventory is 0-indexed; runtime_id is 1-based.
                let slot = output.resource_runtime_id as usize;
                if slot > 0 && slot <= resource_count {
                    resource_inventory[slot - 1] = seed;
                }
            }
        }

        // Seed startup operating capital so commercial and industrial buildings can pay
        // workers for STARTUP_RUNWAY_DAYS before first revenue arrives, AND cover the cost
        // of the first OWA input import (which fires immediately when local supply is absent).
        // Computed from profile data so it scales with the building.
        let profile_kind = catalog
            .profile_by_runtime_id(economy_binding.runtime_id)
            .map(|profile| profile.kind);
        let work_area_scale = initial_work_area_scale(placement.zone_type, profile_kind);
        let startup_budget = match placement.zone_type {
            ZoneType::None
                if !economy_binding.economy_broken
                    && catalog
                        .profile_by_runtime_id(economy_binding.runtime_id)
                        .is_some_and(|profile| {
                            matches!(
                                profile.kind,
                                EconomyProfileRuntimeKind::Extractor
                                    | EconomyProfileRuntimeKind::FieldProducer
                            )
                        }) =>
            {
                let profile = catalog
                    .profile_by_runtime_id(economy_binding.runtime_id)
                    .expect("explicit industry area profile checked above");
                explicit_work_area_startup_budget(
                    profile.workers_per_hectare,
                    profile.average_daily_wage(),
                    work_area_scale,
                    minimum_work_area_workers(profile.kind),
                    profile.area_worker_capacity_max,
                )
            }
            ZoneType::Commercial | ZoneType::Industrial => {
                if economy_binding.economy_broken {
                    0.0
                } else {
                    let profile = catalog
                        .profile_by_runtime_id(economy_binding.runtime_id)
                        .unwrap_or_else(|| {
                            panic!(
                                "asset '{}' references missing runtime economy profile id {}",
                                placement.asset_id, economy_binding.runtime_id
                            )
                        });
                    profile.zoned_startup_budget(catalog, tuning.owa_import_price_multiplier)
                }
            }
            _ => 0.0,
        };

        let construction_duration_hours =
            construction_duration_hours(placement.zone_type, placement.initial_level, tuning);
        let construction_complete_slot =
            self.construction_complete_slot_after(construction_duration_hours);
        let zone_cell_m = placement.zone_cell_m;

        crate::debug::work::add(crate::debug::work::Work::BuildingsPlaced, 1);
        crate::debug::money::record_change(
            crate::debug::money::MoneyFlow::OwnerCapital,
            0.0,
            startup_budget,
        );
        self.buildings.push(Building {
            zone_profile_runtime_id: placement.zone_profile_runtime_id,
            parcel_id: placement.parcel_id,
            applicant_seed,
            build_generation: placement.build_generation,
            zone_type: placement.zone_type,
            facing_dir: placement.facing_dir,
            frontage_t: placement.frontage_t,
            side_offset: placement.side_offset_m,
            front_gap_m: placement.front_gap_m,
            center_x: placement.center_2d.x,
            center_y: placement.center_2d.y,
            support_height_m: placement.support_height_m,
            edge_idx: placement.edge_idx,
            side: placement.side,
            cell_x: placement.cell_x,
            cell_y: 0,
            width_cells: placement.width_cells as u16,
            depth_cells: placement.depth_cells as u16,
            occupancy: 0,
            worker_count: 0,
            service_funding_override: -1.0,
            asset_id: placement.asset_id,
            level: placement.initial_level,
            construction_total_hours: construction_duration_hours,
            construction_complete_slot,
            broken: false,
            economy_profile_runtime_id: economy_binding.runtime_id,
            economy_broken: economy_binding.economy_broken,
            resource_inventory,
            revenue: 0.0,
            operating_budget: startup_budget,
            profit_tax_budget_baseline: startup_budget,
            last_day_profit: 0.0,
            shipment_cooldown_until_slot: 0,
            daily_owa_input_value: 0.0,
            daily_local_input_value: 0.0,
            daily_city_funded_input_cost: 0.0,
            daily_household_sales_value: 0.0,
            daily_power_service_units: 0.0,
            daily_electricity: Default::default(),
            recent_electricity: Default::default(),
            hourly_economy_activity: 0.0,
            daily_power_served_units: 0.0,
            recent_power_service_units: 0.0,
            recent_power_served_units: 0.0,
            paid_workers_in_window: 0,
            funded_job_capacity: 0,
            unpaid_cash_wages_in_window: 0,
            recent_household_sales_value: 0.0,
            commercial_activity_floor_scale: 0.0,
            service_sales_capacity: 0.0,
            service_sales_profile_runtime_id: 0,
            funded_activity: 0.0,
            work_area_scale,
            pending_redevelopment: false,
            rezone_grace_days_remaining: 0,
            is_deserted: false,
            budget_distress: false,
            side_road: placement.side_road,
            plot_choice: placement.plot_choice,
        });
        self.building_handles
            .register_appended(self.buildings.len());
        let building_idx = self.buildings.len() - 1;
        if construction_complete_slot != 0 {
            self.pending_construction.push((
                self.building_handles.handle(building_idx),
                construction_complete_slot,
            ));
        }
        self.push_building_site_client(building_idx, zone_cell_m);
        self.queue_yard(building_idx, zone_cell_m);
        // Site publication belongs to placement, not to demand/service/industry callers.
        self.record_building_site_change(building_idx, self.site_change(building_idx));
        self.record_building_changes([building_idx]);
        self.dirty = true;
        self.mark_index_stale();
        self.entrances_dirty = true;
        // A site under construction is no flow-field source (`SIM-02-I`): its zone's fields
        // change when it completes. One placed complete is a source at once.
        let building = &self.buildings[building_idx];
        if !building.is_under_construction()
            && let Some(zone_idx) = baseline_private_zone_slot(building.zone_type)
        {
            self.dirty_zones[zone_idx] = true;
        }
        building_idx
    }
}

fn flat_support_footprints_overlap(left: &[Vector2], right: &[Vector2], eps_m: f32) -> bool {
    if left.len() < 3 || right.len() < 3 {
        return false;
    }
    !has_separating_axis(left, left, right, eps_m)
        && !has_separating_axis(right, left, right, eps_m)
}

fn has_separating_axis(
    axis_source: &[Vector2],
    left: &[Vector2],
    right: &[Vector2],
    eps_m: f32,
) -> bool {
    for idx in 0..axis_source.len() {
        let start = axis_source[idx];
        let end = axis_source[(idx + 1) % axis_source.len()];
        let edge = end - start;
        let length = edge.length();
        if length <= f32::EPSILON {
            continue;
        }
        let axis = Vector2::new(-edge.y, edge.x) / length;
        let (left_min, left_max) = project_polygon(left, axis);
        let (right_min, right_max) = project_polygon(right, axis);
        if left_max <= right_min + eps_m || right_max <= left_min + eps_m {
            return true;
        }
    }
    false
}

fn project_polygon(points: &[Vector2], axis: Vector2) -> (f32, f32) {
    let mut min = f32::INFINITY;
    let mut max = f32::NEG_INFINITY;
    for point in points {
        let projected = point.dot(axis);
        min = min.min(projected);
        max = max.max(projected);
    }
    (min, max)
}

// Whether `list` (descending) holds `idx`. O(log list).
fn descending_holds(list: &[usize], idx: usize) -> bool {
    list.binary_search_by(|probe| idx.cmp(probe)).is_ok()
}

// What a support solve read of its neighbours (`TERRAIN-83`): the driveway and road interval it
// started the band from and the band the standing pads left
// ([`BuildingAllocator::neighbour_support_band`]). The feasibility cache keeps it in place of
// the sites themselves: a placement nearby re-solves a lot only when its band moved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct NeighbourRead {
    pub(super) start: (f32, f32),
    pub(super) band: (f32, f32),
}

fn polygon_bounds(points: &[Vector2]) -> (f32, f32, f32, f32) {
    let mut min_x = f32::INFINITY;
    let mut min_z = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_z = f32::NEG_INFINITY;
    for point in points {
        min_x = min_x.min(point.x);
        min_z = min_z.min(point.y);
        max_x = max_x.max(point.x);
        max_z = max_z.max(point.y);
    }
    (min_x, min_z, max_x, max_z)
}

/// Authored operational hours shared by placement and completion-time demand reservations.
pub(crate) fn construction_duration_hours(
    zone_type: ZoneType,
    level: u8,
    tuning: &RuntimeEconomyTuning,
) -> u16 {
    let levels = match zone_type {
        ZoneType::Residential => &tuning.construction.residential_hours_by_level,
        ZoneType::Commercial => &tuning.construction.commercial_hours_by_level,
        ZoneType::Industrial => &tuning.construction.industrial_hours_by_level,
        ZoneType::None | ZoneType::Office | ZoneType::Mixed => return 0,
    };
    let idx = usize::from(level.saturating_sub(1)).min(levels.len().saturating_sub(1));
    levels.get(idx).copied().unwrap_or(0)
}

const BUILDING_SITE_NEIGHBOR_EPS_M: f32 = 0.05;
// How far inside the sidewalk's outer edge a Driveway's road connection lies; the asset editor
// assumes the same connection on its street (`PARK-18`).
pub(crate) const BUILDING_SITE_ROAD_SAMPLE_INSET_M: f32 = 0.05;

// The lot rectangle of a placement: its site's, or its whole cells when its asset is missing.
fn placement_lot(site: Option<&Site<'_>>, placement: &ResolvedPlacement) -> LotRect {
    site.map_or_else(
        || {
            let cells = [placement.width_cells, placement.depth_cells].map(|c| c as u16);
            LotRect::centred(cells, placement.zone_cell_m)
        },
        |site| site.lot(placement.zone_cell_m),
    )
}

// One Driveway of a placement on its street's road (`ZONE-15`).
struct PlacedDriveway<'a> {
    anchor: &'a crate::assets::Anchor,
    authored_order: usize,
    pos: Vector2,
    edge_idx: usize,
    side: i8,
    edge_t: f32,
    clear_of_junctions: bool,
}

struct DrivewayConnectionCandidate {
    connection_pos: Vector2,
    name: String,
    authored_order: usize,
    distance_to_frontage_m: f32,
    height_m: Option<f32>,
}

/// The two kinds of explicit placement (`ZONE-11`): which tool's asset checks apply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExplicitPlacementKind {
    /// A city service building (the Services tool).
    Service,
    /// A farm or mine (the Industry tool).
    Industry,
}

/// An explicit building validated by
/// [`BuildingAllocator::prepare_explicit_placement`], waiting for its land to be taken.
pub(crate) struct PreparedExplicitPlacement(ResolvedPlacement);

/// World-space preview of one explicit service building footprint.
pub(crate) struct ExplicitServicePlacementPreview {
    /// Ground-plane footprint corners in metres, ordered around the lot perimeter.
    pub(crate) corners: [Vector2; 4],
    /// World-space centre of the snapped candidate footprint.
    pub(crate) center_2d: Vector2,
    /// Flat support height selected for the building site in rendered metres.
    pub(crate) support_height_m: f32,
    /// Unit vector pointing from the candidate frontage toward the road.
    pub(crate) facing_dir: Vector2,
    /// True when the preview can be committed without changing its current placement.
    pub(crate) valid: bool,
    /// Rejection reason for snapable previews that cannot be committed.
    pub(crate) rejection: Option<ExplicitServicePlacementRejection>,
}

fn expected_utility_service_for_class(service_class: &str) -> Option<&'static str> {
    match service_class.trim() {
        "power" => Some("power"),
        "water" => Some("water"),
        "waste" => Some("sewage"),
        _ => None,
    }
}

fn explicit_rejection_from_site_rejection(
    rejection: DemandSpawnPlacementRejection,
) -> ExplicitServicePlacementRejection {
    match rejection {
        DemandSpawnPlacementRejection::DrivewayRoadSurfaceMissing => {
            ExplicitServicePlacementRejection::DrivewayRoadSurfaceMissing
        }
        DemandSpawnPlacementRejection::DrivewayConnectionMissing => {
            ExplicitServicePlacementRejection::DrivewayConnectionMissing
        }
        DemandSpawnPlacementRejection::FrontageRoadSurfaceMissing => {
            ExplicitServicePlacementRejection::FrontageRoadSurfaceMissing
        }
        DemandSpawnPlacementRejection::NeighborSiteHeightConflict => {
            ExplicitServicePlacementRejection::NeighborSiteHeightConflict
        }
        DemandSpawnPlacementRejection::SiteSupportTieInInvalid => {
            ExplicitServicePlacementRejection::SiteSupportTieInInvalid
        }
        DemandSpawnPlacementRejection::SetbackRampTooSteep => {
            ExplicitServicePlacementRejection::SetbackRampTooSteep
        }
        DemandSpawnPlacementRejection::WallsOnRoad => {
            ExplicitServicePlacementRejection::RoadOverlap
        }
        DemandSpawnPlacementRejection::DrivewayAtJunction => {
            ExplicitServicePlacementRejection::DrivewayAtJunction
        }
        DemandSpawnPlacementRejection::AssetUnavailable
        | DemandSpawnPlacementRejection::ParcelUnavailable
        | DemandSpawnPlacementRejection::SlotUnavailable => {
            ExplicitServicePlacementRejection::RoadFrontageUnavailable
        }
    }
}

fn sort_driveway_connection_candidates(candidates: &mut [DrivewayConnectionCandidate]) {
    candidates.sort_by(|left, right| {
        left.distance_to_frontage_m
            .total_cmp(&right.distance_to_frontage_m)
            .then(left.authored_order.cmp(&right.authored_order))
    });
}

// The road's outer edge on `side` (sidewalk, or shoulder on a road without sidewalks), just
// inside it; a pocket edge's kerbs lie off its centreline (`ROAD-95`, D17).
fn road_connection_lateral_offset_m(
    edge: &crate::simulation::network::graph::Edge,
    side: i8,
) -> f32 {
    (edge.frontage_half_width_m(side) + side_band_width_m(edge, side)
        - BUILDING_SITE_ROAD_SAMPLE_INSET_M)
        .max(0.0)
}

fn road_collision_half_width_m(edge: &crate::simulation::network::graph::Edge) -> f32 {
    (edge.width * 0.5 + widest_side_band_width_m(edge)).max(0.0)
}

/// Hashes a parcel's profile, stable ID, redevelopment generation and family/variant key
/// with fixed field delimiters.
///
/// Including the generation is what lets a demolished plot draw a different valid asset and
/// colour rather than deterministically repeating the one the player just removed.
pub(super) fn stable_parcel_selection_hash(
    profile_runtime_id: u16,
    parcel_id: u64,
    build_generation: u32,
    key: &str,
) -> u64 {
    let mut hasher = StableHasher::new();
    hasher.write_u16(profile_runtime_id);
    hasher.write_u64(parcel_id);
    hasher.write_u32(build_generation);
    hasher.write_str(key);
    hasher.finish()
}

struct StableHasher {
    state: u64,
}

impl StableHasher {
    fn new() -> Self {
        Self {
            state: 0xcbf29ce484222325,
        }
    }

    fn write_bytes(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.state ^= byte as u64;
            self.state = self.state.wrapping_mul(0x100000001b3);
        }
        self.state ^= 0xff;
        self.state = self.state.wrapping_mul(0x100000001b3);
    }

    fn write_u16(&mut self, value: u16) {
        self.write_bytes(&value.to_le_bytes());
    }

    fn write_u32(&mut self, value: u32) {
        self.write_bytes(&value.to_le_bytes());
    }

    fn write_u64(&mut self, value: u64) {
        self.write_bytes(&value.to_le_bytes());
    }

    fn write_str(&mut self, value: &str) {
        self.write_bytes(value.as_bytes());
    }

    fn finish(self) -> u64 {
        self.state
    }
}

struct AssetPlacementParams {
    zone_type: ZoneType,
    density: String,
    tags: Vec<String>,
    width_cells: usize,
    depth_cells: usize,
    initial_level: u8,
    // The side a corner asset needs a road on (`ZONE-15`); `None` for an ordinary asset.
    corner_side: Option<crate::assets::CornerSide>,
}

impl AssetPlacementParams {
    // Keep missing content distinct from a compatible building whose physical site is blocked.
    fn fits_zoned_parcel(&self, parcel: &ZoningParcel, zoning: &ZoningSystem) -> bool {
        zoning.profiles.asset_is_legal(
            parcel.zone_profile_runtime_id(),
            self.zone_type,
            &self.density,
            &self.tags,
        ) && self.width_cells as f32 * zoning.config.zone_cell_m
            <= parcel.frontage_m() + f32::EPSILON
            && self.depth_cells as f32 * zoning.config.zone_cell_m
                <= parcel.depth_m() + f32::EPSILON
            && self.fits_corner(parcel)
    }

    // Never mid-block (`ZONE-15`): a corner asset stands only on a cell lot of exactly its
    // size whose lot records a road on its hand; authored parcels never take one. Ordinary
    // assets fit corner lots as any other.
    fn fits_corner(&self, parcel: &ZoningParcel) -> bool {
        let Some(hand) = self.corner_side else {
            return true;
        };
        parcel.cell_lot().is_some_and(|lot| {
            usize::from(lot.width()) == self.width_cells
                && usize::from(lot.depth()) == self.depth_cells
        }) && parcel.corner_roads().on(hand).is_some()
    }

    // The side road a building of this asset records on `parcel` (`ZONE-15`).
    fn side_road(&self, parcel: &ZoningParcel) -> Option<crate::simulation::zoning::SideRoad> {
        parcel.corner_roads().on(self.corner_side?)
    }
}

struct SpawnAssetCandidate {
    family_key: String,
    qualified_id: String,
    params: AssetPlacementParams,
    // Economy profile runtime id; 0 without one.
    economy_profile: u16,
    // Larger buildable stores of the same good ([`StoreSizes::rank`]); a lot prefers the
    // largest store that fits it (`ECON-32`). 0 for every asset that is not a smaller store.
    store_rank: u32,
}

/// Prepared placement parameters shared by all candidate lots of one zoning profile.
pub(crate) struct SpawnProfileAssetCandidates {
    candidates: Vec<SpawnAssetCandidate>,
}

impl SpawnProfileAssetCandidates {
    /// Every legal authored asset of the profile, in the prepared selection order.
    pub(crate) fn assets(&self) -> impl Iterator<Item = &str> {
        self.candidates
            .iter()
            .map(|candidate| candidate.qualified_id.as_str())
    }

    /// Legal authored alternatives fitting this parcel, in the prepared selection order.
    /// Site preparation may index their doors; physical placement still checks obstructions.
    pub(crate) fn fitting_assets<'a>(
        &'a self,
        parcel: &'a ZoningParcel,
        zoning: &'a ZoningSystem,
    ) -> impl Iterator<Item = &'a str> {
        self.candidates
            .iter()
            .filter(|candidate| candidate.params.fits_zoned_parcel(parcel, zoning))
            .map(|candidate| candidate.qualified_id.as_str())
    }
}

struct ResolvedPlacement {
    replaced_building: Option<usize>,
    // Redevelopment generation of the claimed parcel, carried so the placed building and the
    // asset selection that chose it agree on one value.
    build_generation: u32,
    asset_id: String,
    zone_profile_runtime_id: u16,
    zone_type: ZoneType,
    initial_level: u8,
    parcel_id: LandId,
    edge_idx: usize,
    side: i8,
    cell_x: usize,
    width_cells: usize,
    depth_cells: usize,
    zone_cell_m: f32,
    center_2d: Vector2,
    support_height_m: f32,
    facing_dir: Vector2,
    frontage_t: f32,
    // See `Building::side_offset`.
    side_offset_m: f32,
    // See `Building::front_gap_m`; measured with the site support, before commit.
    front_gap_m: [f32; 3],
    // See `Building::side_road`.
    side_road: Option<crate::simulation::zoning::SideRoad>,
    // See `Building::plot_choice`: a building on a generated plot.
    plot_choice: Option<crate::simulation::parcels::plot::PlotChoice>,
    // The plot a free cell lot is trimmed to when this placement commits, and its geometry
    // (`ZONE-21`); `None` when the building keeps its whole lot or site.
    plot: Option<(
        crate::simulation::zoning::cells::CellLot,
        crate::simulation::zoning::ParcelGeometry,
    )>,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct DemandSpawnCandidateSortKey {
    edge_idx: usize,
    side_order: u8,
    // 0 for a free lot touching a building on its front row, else 1: within a road side, growth
    // continues beside the buildings already there (`ZONE-20` rule G).
    beside_order: u8,
    // A parcel's place along its edge (its attachment's `frontage_t`, non-negative, as bits);
    // 0 for every cell lot, whose order along a side is its id's (round G2).
    place: u32,
    cell_x: usize,
    width_cells: usize,
    depth_cells: usize,
    zone_profile_runtime_id: u16,
    parcel_id: LandId,
}

impl DemandSpawnCandidateSortKey {
    fn from_resolved(placement: &ResolvedPlacement, beside_building: bool) -> Self {
        Self {
            edge_idx: placement.edge_idx,
            side_order: spawn_side_order(placement.side),
            beside_order: u8::from(!beside_building),
            place: 0,
            cell_x: placement.cell_x,
            width_cells: placement.width_cells,
            depth_cells: placement.depth_cells,
            zone_profile_runtime_id: placement.zone_profile_runtime_id,
            parcel_id: placement.parcel_id,
        }
    }

    // A candidate on a parcel (round G2): its attachment's edge and side, its place along the
    // edge, and no rule of growth beside buildings (`beside_order` 1).
    fn of_parcel(placement: &ResolvedPlacement) -> Self {
        Self {
            place: placement.frontage_t.max(0.0).to_bits(),
            ..Self::from_resolved(placement, false)
        }
    }
}

#[derive(Default)]
struct DemandSpawnCandidateSortBuckets {
    availability: [SpawnSiteAvailability; 3],
    // The free land the parcel scan read (round G2): the keys its site solves may be cached
    // under, for the prune.
    parcel_lands: Vec<u64>,
    residential: Vec<(DemandSpawnCandidateSortKey, DemandSpawnCandidate)>,
    commercial: Vec<(DemandSpawnCandidateSortKey, DemandSpawnCandidate)>,
    industrial: Vec<(DemandSpawnCandidateSortKey, DemandSpawnCandidate)>,
}

impl DemandSpawnCandidateSortBuckets {
    fn push_zone_type(
        &mut self,
        zone_type: ZoneType,
        sort_key: DemandSpawnCandidateSortKey,
        candidate: DemandSpawnCandidate,
    ) {
        match zone_type {
            ZoneType::Residential => self.residential.push((sort_key, candidate)),
            ZoneType::Commercial => self.commercial.push((sort_key, candidate)),
            ZoneType::Industrial => self.industrial.push((sort_key, candidate)),
            _ => {}
        }
    }

    fn extend(&mut self, other: Self) {
        for (left, right) in self.availability.iter_mut().zip(other.availability) {
            left.merge(right);
        }
        self.residential.extend(other.residential);
        self.commercial.extend(other.commercial);
        self.industrial.extend(other.industrial);
        self.parcel_lands.extend(other.parcel_lands);
    }

    fn finish(mut self) -> DemandSpawnCandidatesByUse {
        sort_demand_spawn_candidates(&mut self.residential);
        sort_demand_spawn_candidates(&mut self.commercial);
        sort_demand_spawn_candidates(&mut self.industrial);

        let mut candidates = DemandSpawnCandidatesByUse {
            availability: self.availability,
            ..Default::default()
        };
        for (_, candidate) in self.residential {
            candidates.push_zone_type(ZoneType::Residential, candidate);
        }
        for (_, candidate) in self.commercial {
            candidates.push_zone_type(ZoneType::Commercial, candidate);
        }
        for (_, candidate) in self.industrial {
            candidates.push_zone_type(ZoneType::Industrial, candidate);
        }
        candidates
    }
}

fn sort_demand_spawn_candidates(
    candidates: &mut [(DemandSpawnCandidateSortKey, DemandSpawnCandidate)],
) {
    candidates.sort_unstable_by_key(|left| left.0);
}

// The tuple an asset is preferred by on a lot or a parcel, least first (round G2 shares it): the
// commercial priority, the store rank, an ordinary asset after a corner asset of equal need (a
// corner asset resolves only on a lot with its side street, `ZONE-15`), then the stable hashes of
// the land, its generation and the asset's family and id. `O(1)`, no allocation.
fn spawn_selection_key(
    priority: usize,
    candidate: &SpawnAssetCandidate,
    profile: u16,
    land: u64,
    generation: u32,
) -> (usize, u32, bool, u64, &str, u64, &str) {
    (
        priority,
        candidate.store_rank,
        candidate.params.corner_side.is_none(),
        stable_parcel_selection_hash(profile, land, generation, &candidate.family_key),
        candidate.family_key.as_str(),
        stable_parcel_selection_hash(profile, land, generation, &candidate.qualified_id),
        candidate.qualified_id.as_str(),
    )
}

fn spawn_side_order(side: i8) -> u8 {
    if side > 0 { 0 } else { 1 }
}

// The chunks, `[min x, min z, max x, max z]`, whose buildings' lots can meet `bounds`: lots
// reach at most `max_lot_radius_cells` cells from their building's chunk-keyed centre.
fn lot_candidate_chunks(
    (min_x, min_z, max_x, max_z): (f32, f32, f32, f32),
    max_lot_radius_cells: f32,
    zone_cell_m: f32,
) -> [i32; 4] {
    let margin_m = max_lot_radius_cells * zone_cell_m + BUILDING_SITE_NEIGHBOR_EPS_M;
    let chunk_size = RegionGraph::CHUNK_SIZE;
    [
        ((min_x - margin_m) / chunk_size).floor() as i32,
        ((min_z - margin_m) / chunk_size).floor() as i32,
        ((max_x + margin_m) / chunk_size).floor() as i32,
        ((max_z + margin_m) / chunk_size).floor() as i32,
    ]
}

// One explicit cell site's lot, keyed by its building's index chunk.
#[derive(Clone, Debug)]
struct ExplicitSite {
    building: usize,
    chunk: (i32, i32),
    lot_bounds: (f32, f32, f32, f32),
    lot: [Vector2; 4],
}

/// The explicit cell sites' lots as the allocator held them when a commit deferred its cell
/// lots (`ROAD-68-G` part 7), so the lot plan's job tests footprints without the allocator.
/// It visits the sites of the chunks the allocator's own candidate query visits, with the same
/// bounds and overlap tests, so its answers are the allocator's.
#[derive(Clone, Debug, Default)]
pub(crate) struct ExplicitSiteSnapshot {
    // Empty when the allocator held no explicit site; in building order.
    sites: Vec<ExplicitSite>,
    // Each building chunk's sites, as positions in `sites`, ascending.
    by_chunk: HashMap<(i32, i32), Vec<u32>>,
    max_lot_radius_cells: f32,
}

impl ExplicitSiteSnapshot {
    /// [`BuildingAllocator::has_explicit_cell_sites`] at the snapshot.
    pub(crate) fn any(&self) -> bool {
        !self.sites.is_empty()
    }

    /// [`BuildingAllocator::first_explicit_site_lot`] at the snapshot (prepared index): the
    /// lowest-index site other than `ignore` of the candidate chunks whose lot bounds meet
    /// `min`..`max` and whose lot passes `test`. O(sites in the chunks the bounds touch, widened
    /// by the largest lot).
    pub(crate) fn first_lot(
        &self,
        min: Vector2,
        max: Vector2,
        zone_cell_m: f32,
        ignore: Option<usize>,
        mut test: impl FnMut(&[Vector2; 4]) -> bool,
    ) -> Option<usize> {
        if self.sites.is_empty() {
            return None;
        }
        let [min_x, min_z, max_x, max_z] = lot_candidate_chunks(
            (min.x, min.y, max.x, max.y),
            self.max_lot_radius_cells,
            zone_cell_m,
        );
        let mut first = None;
        for x in min_x..=max_x {
            for z in min_z..=max_z {
                for &position in self.by_chunk.get(&(x, z)).into_iter().flatten() {
                    let site = &self.sites[position as usize];
                    let (site_min_x, site_min_z, site_max_x, site_max_z) = site.lot_bounds;
                    if first.is_some_and(|first| first < site.building)
                        || Some(site.building) == ignore
                        || site_min_x > max.x
                        || site_max_x < min.x
                        || site_min_z > max.y
                        || site_max_z < min.y
                    {
                        continue;
                    }
                    if test(&site.lot) {
                        first = Some(site.building);
                    }
                }
            }
        }
        first
    }

    /// [`BuildingAllocator::cell_footprint_overlaps_explicit_site`] at the snapshot.
    /// O(explicit sites).
    pub(crate) fn cell_footprint_overlaps(
        &self,
        footprint: &PolygonFootprint,
        zone_cell_m: f32,
    ) -> bool {
        let (min, max) = (footprint.min, footprint.max);
        let [min_x, min_z, max_x, max_z] = lot_candidate_chunks(
            (min.x, min.y, max.x, max.y),
            self.max_lot_radius_cells,
            zone_cell_m,
        );
        self.sites.iter().any(|site| {
            let (x, z) = site.chunk;
            let (site_min_x, site_min_z, site_max_x, site_max_z) = site.lot_bounds;
            (min_x..=max_x).contains(&x)
                && (min_z..=max_z).contains(&z)
                && !(site_min_x > max.x
                    || site_max_x < min.x
                    || site_min_z > max.y
                    || site_max_z < min.y)
                && footprint.overlaps(&PolygonFootprint::new(&site.lot))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parcel_selection_hash_preserves_field_encoding() {
        // The generation participates in the encoding, so a redeveloped parcel cannot
        // collide with the same parcel's previous build.
        let cases = [
            (0, 0, 0u32, "", 0xdf419e61fd2a7009u64),
            (1, 1, 0, "family_a", 0x861268443d587967),
            (
                0x1234,
                0x0102030405060708,
                0,
                "base:b.res.house",
                0x1caaaaada4904852,
            ),
            (
                u16::MAX,
                u64::MAX,
                0,
                "factory.machinery",
                0xb5dfc694a3ce7827,
            ),
            (7, 42, 0, "métal\0", 0x798f96733a5bf452),
            (1, 1, 1, "family_a", 0x8bc9a332a2025d56),
            (1, 1, u32::MAX, "family_a", 0xda82409414adfd03),
        ];
        for (profile, parcel, generation, key, expected) in cases {
            assert_eq!(
                stable_parcel_selection_hash(profile, parcel, generation, key),
                expected,
                "profile={profile} parcel={parcel} generation={generation} key={key:?}"
            );
        }
    }

    fn square_footprint(min_x: f32, min_z: f32, max_x: f32, max_z: f32) -> Vec<Vector2> {
        vec![
            Vector2::new(min_x, min_z),
            Vector2::new(min_x, max_z),
            Vector2::new(max_x, max_z),
            Vector2::new(max_x, min_z),
        ]
    }

    fn spawn_candidate(parcel_id: u64) -> DemandSpawnCandidate {
        DemandSpawnCandidate {
            action: DemandSpawnAction {
                parcel_id: LandId::from_raw(parcel_id),
                asset_id: "test:asset".to_owned(),
            },
        }
    }

    #[test]
    fn flat_support_footprints_do_not_overlap_when_edges_touch() {
        let left = square_footprint(0.0, 0.0, 10.0, 10.0);
        let right = square_footprint(10.0, 0.0, 20.0, 10.0);

        assert!(!flat_support_footprints_overlap(
            &left,
            &right,
            BUILDING_SITE_NEIGHBOR_EPS_M
        ));
    }

    #[test]
    fn flat_support_footprints_overlap_with_positive_area() {
        let left = square_footprint(0.0, 0.0, 10.0, 10.0);
        let right = square_footprint(9.0, 0.0, 19.0, 10.0);

        assert!(flat_support_footprints_overlap(
            &left,
            &right,
            BUILDING_SITE_NEIGHBOR_EPS_M
        ));
    }

    #[test]
    fn zoned_spawn_prefilter_allows_touching_flat_supports_that_terrace() {
        let mut allocator = BuildingAllocator::new();
        allocator
            .building_sites
            .push(super::super::site::BuildingSiteClient {
                walls: None,
                front_dir: Default::default(),
                corner_side: None,
                ramps: Default::default(),
                yard: Default::default(),
                planting_world: Vec::new(),
                footprint_world: square_footprint(0.0, 0.0, 10.0, 10.0),
                lot_footprint_world: [
                    Vector2::new(0.0, 0.0),
                    Vector2::new(0.0, 10.0),
                    Vector2::new(10.0, 10.0),
                    Vector2::new(10.0, 0.0),
                ],
                support_height_m: 12.0,
                surfaces: Vec::new(),
            });
        let touching = ResolvedPlacement {
            build_generation: 0,
            replaced_building: None,
            asset_id: "test:asset".to_owned(),
            zone_profile_runtime_id: 1,
            zone_type: ZoneType::Residential,
            initial_level: 1,
            parcel_id: LandId::from_raw(2),
            edge_idx: 0,
            side: 1,
            cell_x: 0,
            width_cells: 1,
            depth_cells: 1,
            zone_cell_m: 10.0,
            center_2d: Vector2::new(15.0, 5.0),
            support_height_m: 14.0,
            facing_dir: Vector2::new(0.0, 1.0),
            frontage_t: 0.5,
            side_offset_m: 5.5,
            front_gap_m: [0.0; 3],
            side_road: None,
            plot_choice: None,
            plot: None,
        };
        let overlapping = ResolvedPlacement {
            build_generation: 0,
            replaced_building: None,
            asset_id: "test:asset".to_owned(),
            zone_profile_runtime_id: 1,
            zone_type: ZoneType::Residential,
            initial_level: 1,
            parcel_id: LandId::from_raw(3),
            edge_idx: 0,
            side: 1,
            cell_x: 0,
            width_cells: 1,
            depth_cells: 1,
            zone_cell_m: 10.0,
            center_2d: Vector2::new(14.0, 5.0),
            support_height_m: 14.0,
            facing_dir: Vector2::new(0.0, 1.0),
            frontage_t: 0.5,
            side_offset_m: 5.5,
            front_gap_m: [0.0; 3],
            side_road: None,
            plot_choice: None,
            plot: None,
        };

        assert!(!allocator.placement_overlaps_existing_flat_support(&touching));
        assert!(allocator.placement_overlaps_existing_flat_support(&overlapping));
        // Touching pads may terrace by the wall limit (`TERRAIN-83`), and no more.
        allocator.reindex_site_clients();
        let pad = allocator.placement_required_flat_support_footprint(&touching);
        let all = (f32::NEG_INFINITY, f32::INFINITY);
        let (low, high) = allocator.neighbour_support_band(
            &pad,
            all,
            super::super::site::NEIGHBOUR_REACH_M,
            |_| false,
        );
        let site = &allocator.building_sites[0];
        let d = super::super::site::outline_distance(&pad, &site.footprint_world);
        assert!(d < 0.05, "{d}");
        let c = (0.5 * d + super::super::site::PAD_WALL_LIMIT_M) as f32;
        assert_eq!((low, high), (12.0 - c, 12.0 + c));
    }

    #[test]
    fn demand_spawn_candidates_sort_by_build_site_order() {
        let mut candidates = vec![
            (
                DemandSpawnCandidateSortKey {
                    edge_idx: 3,
                    side_order: 0,
                    beside_order: 1,
                    place: 0,
                    cell_x: 0,
                    width_cells: 2,
                    depth_cells: 2,
                    zone_profile_runtime_id: 1,
                    parcel_id: LandId::from_raw(10),
                },
                spawn_candidate(10),
            ),
            (
                DemandSpawnCandidateSortKey {
                    edge_idx: 2,
                    side_order: 1,
                    beside_order: 1,
                    place: 0,
                    cell_x: 0,
                    width_cells: 2,
                    depth_cells: 2,
                    zone_profile_runtime_id: 1,
                    parcel_id: LandId::from_raw(20),
                },
                spawn_candidate(20),
            ),
            (
                DemandSpawnCandidateSortKey {
                    edge_idx: 2,
                    side_order: 0,
                    beside_order: 1,
                    place: 0,
                    cell_x: 1,
                    width_cells: 2,
                    depth_cells: 2,
                    zone_profile_runtime_id: 1,
                    parcel_id: LandId::from_raw(30),
                },
                spawn_candidate(30),
            ),
            (
                DemandSpawnCandidateSortKey {
                    edge_idx: 2,
                    side_order: 0,
                    beside_order: 1,
                    place: 0,
                    cell_x: 0,
                    width_cells: 2,
                    depth_cells: 2,
                    zone_profile_runtime_id: 1,
                    parcel_id: LandId::from_raw(40),
                },
                spawn_candidate(40),
            ),
        ];

        sort_demand_spawn_candidates(&mut candidates);
        let parcel_ids: Vec<_> = candidates
            .iter()
            .map(|(_, candidate)| candidate.action.parcel_id.raw())
            .collect();

        assert_eq!(parcel_ids, vec![40, 30, 20, 10]);
    }

    // `ZONE-20` rule G: within a road side the free lot beside a building comes first, whatever
    // its id; the order between roads and sides is unchanged.
    #[test]
    fn a_lot_beside_a_building_leads_its_road_side_only() {
        let key = |edge_idx, side_order, beside_order, parcel_id| {
            (
                DemandSpawnCandidateSortKey {
                    edge_idx,
                    side_order,
                    beside_order,
                    place: 0,
                    cell_x: 0,
                    width_cells: 2,
                    depth_cells: 2,
                    zone_profile_runtime_id: 1,
                    parcel_id: LandId::from_raw(parcel_id),
                },
                spawn_candidate(parcel_id),
            )
        };
        let mut candidates = vec![
            key(1, 0, 1, 1),
            key(1, 0, 0, 9),
            key(1, 1, 0, 2),
            key(2, 0, 0, 3),
            key(1, 0, 1, 4),
        ];
        sort_demand_spawn_candidates(&mut candidates);
        let parcel_ids: Vec<_> = candidates
            .iter()
            .map(|(_, candidate)| candidate.action.parcel_id.raw())
            .collect();
        assert_eq!(parcel_ids, vec![9, 1, 4, 2, 3]);
    }

    #[test]
    fn driveway_candidates_sort_by_frontage_distance_then_authored_order() {
        let mut candidates = vec![
            DrivewayConnectionCandidate {
                name: "z_far".to_owned(),
                connection_pos: Vector2::ZERO,
                authored_order: 1,
                distance_to_frontage_m: 4.0,
                height_m: Some(0.0),
            },
            DrivewayConnectionCandidate {
                name: "b_near_second".to_owned(),
                connection_pos: Vector2::ZERO,
                authored_order: 3,
                distance_to_frontage_m: 1.0,
                height_m: Some(0.0),
            },
            DrivewayConnectionCandidate {
                name: "a_near_first".to_owned(),
                connection_pos: Vector2::ZERO,
                authored_order: 2,
                distance_to_frontage_m: 1.0,
                height_m: Some(0.0),
            },
        ];

        sort_driveway_connection_candidates(&mut candidates);

        let names = candidates
            .iter()
            .map(|candidate| candidate.name.as_str())
            .collect::<Vec<_>>();
        assert_eq!(names, ["a_near_first", "b_near_second", "z_far"]);
    }
}
