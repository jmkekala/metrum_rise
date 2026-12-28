// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `commit_locality` that other test modules use too.

use crate::nodes::sim::core::state::SimCore;
use crate::simulation::zoning::ZoneType;
use godot::prelude::{Vector2, Vector3};
use std::time::Instant;

// The world every tier shares, and the neighbourhood: the zoned grid around the origin.
pub(super) const WORLD_M: f32 = 12_288.0;

pub(super) const NEIGHBOURHOOD_SIDE_M: f32 = 800.0;

// The background lies east of this x; homes west of it are the neighbourhood's. Past the 512 m
// cell line at x 1,024: an edit of a street with zoned open land (the widening of the last row)
// marks the store's cells out to that line, and the zoned window then matches every whole entry
// whose land meets them (`docs/parcels.md` 20.32), so a background west of the line is not
// remote: at x 800 the 30,000 tier's rows beside the neighbourhood gave the widening 28 more
// matched blocks (`kept` 29 against 1; `PARCEL-12` round D-LOC, the release record).
pub(super) const STREET_WEST_X: f32 = 1_100.0;

// The background's streets (`add_background`): 480 m blocks, nine a row, rows 96 m apart (two
// 40 m strips back to back) from z -4,000.
const STREET_FIRST_Z: f32 = -4_000.0;

const STREET_ROW_M: f32 = 96.0;

const BLOCK_M: f32 = 480.0;

const BLOCK_GAP_M: f32 = 24.0;

const BLOCKS_PER_ROW: usize = 9;

const HOUSES_PER_STREET: usize = 40;

// Each side's zoned stretch 12 m off the centre line and 2 m inside the street's ends; a house
// tried at a station every 6 m, 20 m off the centre line, on the band of houses.
const ZONED_OFFSET_M: f32 = 12.0;

const ZONED_INSET_M: f32 = 2.0;

const STATION_M: f32 = 6.0;

const STATION_OFFSET_M: f32 = 20.0;

const BACKGROUND_BAND: usize = 9;

const BACKGROUND_HOUSE: &str = "kuopio-test:building.residential.house_1";

// The locality benchmarks' mode: the performance contracts' timing mode in a release build; a
// test build runs the same steps with its audits on, which proves the products and counts at
// tier 0 (`PARCEL-12` round D-LOC-1) and times nothing.
pub(super) fn locality_mode() {
    if !cfg!(debug_assertions) {
        crate::nodes::sim::core::populated_city::contract_fixtures::timing_mode();
    }
}

// The remote background of `count` houses east of the neighbourhood (`STREET_WEST_X`), with the
// indices and the road and terrain state a loaded city has before its first commit (`PARCEL-12`
// round D-LOC-2, `docs/parcels.md` section 22): 480 m streets in rows 96 m apart, both sides of
// each zoned with houses on open land, the houses placed on its free parcels as growth places
// them, one housed agent a home. Every tier lays the streets of the run's largest tier
// (`tiers`) and bulldozes those it does not use before the book is zoned: the cut of free land
// follows node ids (`docs/parcels.md` 3.9), so every tier starts the edits with the same ids.
// Returns the setup's split in seconds and what the book did. `O(count)` placements, each within
// its street side's block; no pass over the city.
pub(super) fn add_background(
    core: &mut SimCore,
    count: usize,
    tiers: &[usize],
) -> serde_json::Value {
    use crate::simulation::buildings::allocator::LandId;
    use crate::simulation::economy::demand::DemandSpawnAction;
    use crate::simulation::parcels::frontage::LineValue;
    let largest = tiers.iter().copied().max().unwrap_or(0).max(count);
    let (used, laid) = (background_streets(count), background_streets(largest));
    let mut split = serde_json::json!({"streets": used, "streets_laid": laid});
    if laid == 0 {
        return split;
    }
    let mut clock = Instant::now();
    core.transit_network.bulk_load = true;
    let mut streets = Vec::with_capacity(laid);
    for street in 0..laid {
        let z = STREET_FIRST_Z + (street / BLOCKS_PER_ROW) as f32 * STREET_ROW_M;
        let west = STREET_WEST_X + (street % BLOCKS_PER_ROW) as f32 * (BLOCK_M + BLOCK_GAP_M);
        let edge = core.region_graph.edge_count();
        let outcome = core.add_road_internal(
            vec![
                Vector3::new(west, 0.0, z),
                Vector3::new(west + BLOCK_M, 0.0, z),
            ],
            1,
            1,
        );
        assert!(
            outcome.committed,
            "background street {street}: {}",
            core.last_road_timing
        );
        assert_eq!(core.region_graph.edge_count(), edge + 1);
        // The next street's plan needs a current roadbed.
        core.transit_network
            .roadbed
            .compile_dirty(&core.region_graph);
        streets.push((edge, west, z));
    }
    {
        let core = &mut *core;
        core.transit_network
            .finalize_bulk_load(&mut core.region_graph, &mut core.allocator);
    }
    settle_background_roads(core);
    split["roads_s"] = lap(&mut clock).into();
    // The book told by the path of an edit that is no commit (one store update in place).
    core.transit_network
        .roadbed
        .compile_dirty(&core.region_graph);
    core.precompute_road_mesh_data();
    assert!(core.publish_road_tool_view().is_some());
    core.adopt_book_and_seal_take();
    split["book_s"] = lap(&mut clock).into();
    // The larger tiers' streets go, as the bulldoze tool removes them: only their ids stay used.
    for &(edge, _, _) in &streets[used..] {
        assert!(
            core.bulldoze_road_edge_for_test(edge),
            "bulldoze background edge {edge}"
        );
    }
    core.adopt_book_and_seal_take();
    core.finalize_network_render_products();
    core.adopt_book_and_seal_take();
    split["bulldoze_s"] = lap(&mut clock).into();
    let land = core.parcels.land_counters();
    let cuts = core.parcels.free_counters().cuts;
    let value = LineValue::Land(super::band_district(BACKGROUND_BAND).land_use());
    let mm = |x: f32, z: f32| [x, z].map(|v| (f64::from(v) * 1000.0) as i64);
    core.allocator
        .prepare_building_site_query_index(core.config.zone_cell_m);
    let (mut zoning_s, mut placement_s, mut publication_s) = (0.0, 0.0, 0.0);
    let mut placed = 0;
    'streets: for &(_, west, z) in &streets[..used] {
        for side in [1.0, -1.0] {
            let at = z + side * ZONED_OFFSET_M;
            let zoned = core.zone_stretch(
                mm(west + ZONED_INSET_M, at),
                mm(west + BLOCK_M - ZONED_INSET_M, at),
                value,
            );
            assert_eq!(
                zoned,
                Some(Ok(1)),
                "background street at ({west}, {z}) zoned"
            );
        }
        core.adopt_book_and_seal_take();
        zoning_s += lap(&mut clock);
        // A house at each free station, as growth's placement places one on a free parcel.
        for side in [1.0, -1.0] {
            let stations = (0..).map(|n| west + (n as f32 + 0.5) * STATION_M);
            for x in stations.take_while(|&x| x < west + BLOCK_M) {
                let at = Vector2::new(x, z + side * STATION_OFFSET_M);
                let Some(key) = super::super::street_scene::free_parcel_at(core, at) else {
                    continue;
                };
                let house = DemandSpawnAction {
                    parcel_id: LandId::free(key),
                    asset_id: BACKGROUND_HOUSE.to_owned(),
                };
                assert_eq!(
                    super::place_on_parcels(core, ZoneType::Residential, &[house]),
                    1,
                    "background house at {at:?} refused"
                );
                let home = core.allocator.buildings.len() - 1;
                let building = &core.allocator.buildings[home];
                let (x, z) = (building.center_x, building.center_y);
                core.allocator.claim_vacancy(home);
                core.agents.spawn_housed_agent(home, x, z);
                placed += 1;
                if placed == count {
                    placement_s += lap(&mut clock);
                    core.publish_pending_building_site_changes();
                    publication_s += lap(&mut clock);
                    break 'streets;
                }
            }
        }
        placement_s += lap(&mut clock);
        // Each street's sites published before the next: one publication at the end rises a
        // house with the city (design F3).
        core.publish_pending_building_site_changes();
        publication_s += lap(&mut clock);
    }
    assert_eq!(
        placed, count,
        "the background placed {placed} of {count} houses"
    );
    core.allocator.complete_all_construction();
    core.publish_parking_sites();
    settle_background_roads(core);
    // The settle's graded reset leaves every yard pending. Resolved here, as a load resolves
    // them: otherwise the first publication a test times pays the all-sites yard resolve (133 of
    // the lot edge demolition's 136 ms at 10,000 houses; `PARCEL-12` round DLT, `TOOLS-64`).
    core.publish_pending_building_site_changes();
    publication_s += lap(&mut clock);
    let after = core.parcels.land_counters();
    split["zoning_s"] = zoning_s.into();
    split["placement_s"] = placement_s.into();
    split["publication_s"] = publication_s.into();
    split["houses"] = placed.into();
    split["lots"] = (after.lots - land.lots).into();
    split["lots_refused"] = (after.lots_refused - land.lots_refused).into();
    split["cuts"] = (core.parcels.free_counters().cuts - cuts).into();
    split
}

// The background's streets for `count` houses: about 40 stand on a street's two sides, and two
// more streets spare; none without houses.
fn background_streets(count: usize) -> usize {
    if count == 0 {
        0
    } else {
        count.div_ceil(HOUSES_PER_STREET) + 2
    }
}

// As the street grid leaves a bulk build: routing installed, lanes on the surface and the graded
// terrain reset once, a world-scale road change (`ROAD-68-D` part 6).
fn settle_background_roads(core: &mut SimCore) {
    core.transit_network.settle_cch();
    core.fit_lanes_to_road_surface();
    core.subsume_world_scale_road_changes();
    core.bump_global_terrain_payload_generation();
}

// Seconds since `clock`, which restarts.
fn lap(clock: &mut Instant) -> f64 {
    let seconds = clock.elapsed().as_secs_f64();
    *clock = Instant::now();
    seconds
}

// Test builds: a road commit pauses the parking audit (`PARK-46`); after it, as the next frame,
// the book's adoption and the publication of the frontages the commit deferred, then every door
// against a rebuild from scratch, so the audit loses nothing. Nothing in a release build, whose
// timing it would change.
pub(super) fn audit_after_commit(core: &mut SimCore) {
    if cfg!(debug_assertions) {
        core.adopt_book_and_seal_take();
        core.publish_deferred_parking_frontages();
        core.audit_every_parking_catchment();
    }
}
