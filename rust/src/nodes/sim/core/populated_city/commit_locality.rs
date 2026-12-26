// SPDX-License-Identifier: GPL-3.0-or-later

//! Commit locality on a populated map (`ROAD-68-G` part 8, `docs/roads.md` "Targets",
//! Locality): the edited neighbourhood is held fixed while remote roads, buildings, parcels and
//! agents grow from 0 to 30k, and the commit's local products must stay bitwise identical while
//! its stages stay flat.
//!
//! The neighbourhood is the populated city's 800 m street grid on parcels (`PARCEL-12` round
//! D-LOC-1: eight row streets, its bands stroked and every free parcel built) with its trunk
//! running west to the border, in a world of fixed size; the commits are the breakdown's three
//! 120 m branches off that trunk (`routing_benchmark::profile_commits`, which prints each
//! sample's stages and frames). The background lies east of the grid, beyond every block and
//! terrain patch the edits touch: streets of houses placed on their free parcels, every tier
//! laying the largest tier's streets so node ids are equal (`add_background`, round D-LOC-2).
//! Each tier builds the neighbourhood and its background afresh, outside timing
//! (`LOCALITY_SETUP`, with the background's split). Every place of an edit is named by a
//! row street's index (`rows`) and a cross street's x, never by a bare z.
//!
//! Ids of everything the commits create follow the background's in every store, so the local
//! products are compared without them: built parcels, free parcels, frontage lines, buildings
//! and their attachments by geometry, each attached road by its end points. What the parcel
//! book did for each edit is counted (`book_work`): its counts are products too, so a remote
//! background that adds one cut or one piece read changes them.
//!
//! After the branches, three strokes take built land of the neighbourhood (`ZONE-09`, round RZ2),
//! one for each kind of cut (row houses, industry, shops): each a new diagonal street between
//! two row streets, demolishing the buildings on the built parcels it covers, whose land is
//! released and whose blocks are cut again around the new street. Every home is housed first:
//! each background resident gets a household and each of the neighbourhood's homes, which the
//! grid builds empty, a resident with one, so the removal evacuates its homes and its agent and
//! household scans meet a background that grows with the tier (`LOCALITY_DEMOLITION`).
//!
//! Then the three in-place edits take built land of the neighbourhood (`ZONE-10`, round RZ10a):
//! a row street widened from 1+1 to 2+2 (its front rows), a 40 m right pocket at a cross-street
//! junction and a one-lane ring replacing a crossing (its island's parcels too), each with its
//! publication, as the Road Properties window, the Junction window and the roundabout tool commit
//! them (`LOCALITY_IN_PLACE`). The narrowing back and the pocket's removal follow, the same
//! transactions covering no land: the reference for what the take adds at each tier.
//!
//! Last, the plotted placements take built land of the grid's south edge (`ZONE-11`, round
//! RZ11a): a parking lot over the houses of the south row's south curb, a farm and a mine over
//! others, the farm's 4 ha field behind the rows (an L under its lot, taking nothing) then
//! resized over their rear, and the mine's area over the rear, after a parking lot on unzoned
//! land beside the trunk, the same placement taking nothing (`LOCALITY_PLACEMENTS`): each one's
//! wall time, the take of its footprint timed alone on the city as the placement finds it, the
//! explicit sites that take's query visits, what it demolished and what the book did.

use std::time::Instant;

use godot::prelude::{Vector2, Vector3};

use crate::nodes::sim::core::state::SimCore;
use crate::simulation::parcels::blocks::StoreCounters;
use crate::simulation::parcels::book::LandCounters;
use crate::simulation::parcels::book::free::FreeCounters;
use crate::simulation::zoning::ZoneType;

// The world every tier shares, and the neighbourhood: the zoned grid around the origin.
pub(super) const WORLD_M: f32 = 12_288.0;
pub(super) const NEIGHBOURHOOD_SIDE_M: f32 = 800.0;
// Everything west of this x is the neighbourhood (the grid, its trunk and the branches).
const LOCAL_MAX_X: f32 = 700.0;
// The background lies east of this x; homes west of it are the neighbourhood's. Past the 512 m
// cell line at x 1,024: an edit of a street with zoned open land (the widening of the last row)
// marks the store's cells out to that line, and the zoned window then matches every whole entry
// whose land meets them (`docs/parcels.md` 20.32), so a background west of the line is not
// remote: at x 800 the 30,000 tier's rows beside the neighbourhood gave the widening 28 more
// matched blocks (`kept` 29 against 1; `PARCEL-12` round D-LOC, the release record).
const STREET_WEST_X: f32 = 1_100.0;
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
// The demolishing strokes: from x on the row street `row` to x + `DEMOLITION_RUN_M` on the next,
// clear of the cross streets (x = -400, 0, 400) and of the parking lots at the row blocks'
// middles; one for each kind of cut: row houses (band 2), industry's box split (band 1) and
// shops (band 4, north of the trunk).
const DEMOLITIONS: [(f32, usize); 3] = [(-100.0, 2), (-340.0, 1), (100.0, 4)];
const DEMOLITION_RUN_M: f32 = 30.0;
// How far south of the first row street the rear of its outer row houses lies: the curb and
// their 40 m parcels. The farm's field and the mine's area are placed from it.
const OUTER_REAR_M: f32 = 45.0;

// The locality benchmarks' mode: the performance contracts' timing mode in a release build; a
// test build runs the same steps with its audits on, which proves the products and counts at
// tier 0 (`PARCEL-12` round D-LOC-1) and times nothing.
pub(super) fn locality_mode() {
    if !cfg!(debug_assertions) {
        super::contract::timing_mode();
    }
}

// The neighbourhood's row streets' z, south to north (`row_z_for` on parcels, as the adoption
// tests read the grid); the trunk is the middle one. The one source of every edit's z.
fn rows() -> Vec<f32> {
    super::row_z_for(NEIGHBOURHOOD_SIDE_M)
}

// The trunk's z: the middle row street, which runs west to the border.
fn trunk_z() -> f32 {
    let rows = rows();
    rows[rows.len() / 2]
}

// The parcel book's counters before an edit, for `book_work`.
struct BookBefore {
    free: FreeCounters,
    store: StoreCounters,
    land: LandCounters,
}

fn book_before(core: &SimCore) -> BookBefore {
    BookBefore {
        free: core.parcels.free_counters(),
        store: core.parcels.store().counters(),
        land: core.parcels.land_counters(),
    }
}

// What the parcel book did for one edit since `before`, read once its job (where the edit
// spawned one) is finished and adopted, the wait read first on `parcel_book_completion` as
// round W1's `W1_ADOPT` does: the block job's counts, products every tier must equal, and the
// adoption's times in ms (`adoption_ms` the whole adoption call; the job's own, its taking back
// and its in-place update where a job was adopted).
fn book_work(core: &mut SimCore, before: &BookBefore) -> (serde_json::Value, serde_json::Value) {
    let start = Instant::now();
    if let Some(completion) = core.parcel_book_completion() {
        completion.wait();
    }
    let wait_ms = start.elapsed().as_secs_f64() * 1e3;
    let start = Instant::now();
    let book = core.adopt_book_and_seal_take();
    let adoption_ms = start.elapsed().as_secs_f64() * 1e3;
    let after = book_before(core);
    let counts = serde_json::json!({
        "cuts": after.free.cuts - before.free.cuts,
        "kept": after.free.kept - before.free.kept,
        "dropped": after.free.dropped - before.free.dropped,
        "pieces_read": after.store.pieces_read - before.store.pieces_read,
        "closed_made": after.store.closed_made - before.store.closed_made,
        "cells_marked": after.store.cells_marked - before.store.cells_marked,
        "built_released": after.land.built_released - before.land.built_released,
        "blocks_cut": after.land.blocks_cut - before.land.blocks_cut,
    });
    let times = serde_json::json!({"adoption_ms": adoption_ms, "wait_ms": wait_ms,
        "book_adopted": book.adopted,
        "job_ms": book.adopted.then_some(book.job_ms),
        "adopt_ms": book.adopted.then_some(book.adopt_ms),
        "in_place_ms": book.adopted.then_some(book.in_place_ms)});
    (counts, times)
}

// The neighbourhood's land on the book, for the setup row: built parcels, free parcels, painted
// blocks and frontage lines.
fn book_census(core: &mut SimCore) -> serde_json::Value {
    core.adopt_book_and_seal_take();
    let book = &core.parcels;
    let free: usize = book
        .painted_blocks()
        .map(|(_, block)| block.free_parcels().len())
        .sum();
    serde_json::json!({"built_parcels": book.built().len(), "free_parcels": free,
        "painted_blocks": book.painted_block_count(), "lines": book.lines().iter().count()})
}

// `object` with the fields of `more` added.
fn merged(mut object: serde_json::Value, more: &serde_json::Value) -> serde_json::Value {
    if let (Some(object), Some(more)) = (object.as_object_mut(), more.as_object()) {
        object.extend(more.iter().map(|(key, value)| (key.clone(), value.clone())));
    }
    object
}

#[test]
#[ignore = "release ROAD-68-G commit locality; builds each tier's neighbourhood and background outside timing"]
fn benchmark_commit_locality() {
    locality_mode();
    let tiers: Vec<usize> = std::env::var("METRUM_LOCALITY_TIERS")
        .map(|value| {
            value
                .split(',')
                .map(|t| t.trim().parse().unwrap())
                .collect()
        })
        .unwrap_or_else(|_| vec![0, 1_000, 10_000, 30_000]);
    let mut reference = None;
    for &background in &tiers {
        let started = Instant::now();
        let mut core = super::zoned_city_in_world(NEIGHBOURHOOD_SIDE_M, WORLD_M);
        let neighbourhood_s = started.elapsed().as_secs_f64();
        let started = Instant::now();
        let split = add_background(&mut core, background, &tiers);
        let background_s = started.elapsed().as_secs_f64();
        let setup = serde_json::json!({"background": background,
            "neighbourhood_s": neighbourhood_s, "background_s": background_s,
            "buildings": core.allocator.buildings.len(), "agents": core.agents.len(),
            "edges": core.region_graph.edge_count()});
        let setup = merged(merged(setup, &split), &book_census(&mut core));
        eprintln!("LOCALITY_SETUP {setup}");
        // The breakdown turns the `economy_phases` channel off after its commits; the edits below
        // log on it when it was asked for.
        let phases = crate::debug::Channel::EconomyPhases.enabled();
        let samples =
            super::routing_benchmark::profile_commits(background as u32, &mut core, false);
        crate::debug::Channel::EconomyPhases.set_enabled(phases);
        let demolitions = profile_demolitions(&mut core, background);
        let in_place = profile_in_place_edits(&mut core, background);
        let placements = profile_placements(&mut core, background);
        let mut products = local_products(&mut core, &samples);
        products["demolitions"] = demolitions;
        products["in_place_edits"] = in_place;
        products["placements"] = placements;
        eprintln!(
            "LOCALITY_PRODUCTS {}",
            serde_json::json!({"background": background, "products": products})
        );
        match &reference {
            None => reference = Some(products),
            Some(reference) => assert_eq!(
                &products, reference,
                "a remote background of {background} changed the commits' local products"
            ),
        }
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

// `PARK-46` (`PARCEL-12` round D-LOC-2): the stroke that splits the industry band's row street
// (`DEMOLITIONS`' second) commits with the parking audit paused; once its book job is adopted
// and the frame has published the frontages it deferred, every door's list equals a rebuild
// from scratch.
#[test]
fn every_door_matches_a_rebuild_after_a_stroke_and_its_frame() {
    use crate::nodes::sim::core::RoadCommitRequest;
    let mut core = super::zoned_city_in_world(NEIGHBOURHOOD_SIDE_M, WORLD_M);
    core.benchmark_mode = false;
    core.precompute_road_mesh_data();
    assert!(core.acknowledge_network_render_generation(core.cached_road_mesh_generation));
    assert!(core.publish_road_tool_view().is_some());
    core.adopt_book_and_seal_take();
    house_residents(&mut core);
    let row_z = rows();
    let (x, row) = DEMOLITIONS[1];
    let points = [(x, row_z[row]), (x + DEMOLITION_RUN_M, row_z[row + 1])]
        .map(|(x, z)| Vector3::new(x, core.heightmap.sample_height_world(x, z), z));
    let buildings = core.allocator.buildings.len();
    let book = book_before(&core);
    let outcome = core.commit_road(
        RoadCommitRequest {
            points: points.to_vec(),
            fwd_lanes: 1,
            bkw_lanes: 1,
            snap_to_existing_roads: true,
            profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
            median: None,
            parking: crate::simulation::network::graph::RoadParking::NONE,
            attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
            preview: None,
        },
        Instant::now(),
        Default::default(),
    );
    assert!(outcome.committed, "{}", outcome.rejection_reason);
    assert!(core.acknowledge_network_render_generation(core.cached_road_mesh_generation));
    book_work(&mut core, &book);
    assert!(
        core.allocator.buildings.len() < buildings,
        "the stroke takes built parcels"
    );
    core.publish_deferred_parking_frontages();
    core.audit_every_parking_catchment();
}

// The demolishing strokes (`DEMOLITIONS`), committed and adopted without a frame between, so the
// background's households never act: per stroke its stages, the removal's scans timed alone on
// the same city, what it demolished and what the parcel book did (`book_work`). Returns the
// takes, the products every tier must equal.
fn profile_demolitions(core: &mut SimCore, background: usize) -> serde_json::Value {
    use crate::nodes::sim::benchmark::road_edit::RoadEditMetrics;
    use crate::nodes::sim::core::RoadCommitRequest;
    house_residents(core);
    let row_z = rows();
    let median_ms = |run: &mut dyn FnMut()| {
        let mut samples: Vec<f64> = (0..9)
            .map(|_| {
                let start = Instant::now();
                run();
                start.elapsed().as_secs_f64() * 1e3
            })
            .collect();
        samples.sort_by(f64::total_cmp);
        samples[4]
    };
    let mut takes = Vec::new();
    for (stroke, &(x, row)) in DEMOLITIONS.iter().enumerate() {
        let points = [(x, row_z[row]), (x + DEMOLITION_RUN_M, row_z[row + 1])]
            .map(|(x, z)| Vector3::new(x, core.heightmap.sample_height_world(x, z), z));
        // The removal's scans alone, on the city as the commit finds it.
        let last = core.allocator.buildings.len() - 1;
        let agent_scan_ms = median_ms(&mut || {
            std::hint::black_box(core.agents.agents_referencing_any_building(&[0, last]));
        });
        let household_scan_ms = median_ms(&mut || {
            std::hint::black_box(core.households.households_referencing_buildings(0, last));
        });
        let mut allocator = core.allocator.clone();
        let zone_index_ms = median_ms(&mut || allocator.rebuild_zone_index());
        drop(allocator);
        let (buildings, households, agents) = (
            core.allocator.buildings.len(),
            core.households.households.len(),
            core.agents.len(),
        );
        let terrain = core.terrain_dirty_patch_states();
        core.acknowledge_terrain_render_patches(&terrain);
        let book = book_before(core);
        let start = Instant::now();
        let outcome = core.commit_road(
            RoadCommitRequest {
                points: points.to_vec(),
                fwd_lanes: 1,
                bkw_lanes: 1,
                snap_to_existing_roads: true,
                profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
                median: None,
                parking: crate::simulation::network::graph::RoadParking::NONE,
                attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
                preview: None,
            },
            start,
            RoadEditMetrics::default(),
        );
        let commit_ms = start.elapsed().as_secs_f64() * 1e3;
        assert!(
            outcome.committed,
            "demolition {stroke} rejected: {}",
            outcome.rejection_reason
        );
        assert!(core.acknowledge_network_render_generation(core.cached_road_mesh_generation));
        // The book's job adopted as the next frame adopts it (no frame runs between).
        let (counts, times) = book_work(core, &book);
        audit_after_commit(core);
        let demolished = buildings - core.allocator.buildings.len();
        let m = &core.last_road_edit_metrics;
        let row = serde_json::json!({"background": background, "stroke": stroke,
            "buildings": buildings, "households": households, "agents": agents,
            "demolished": demolished, "commit_ms": commit_ms, "core_work_ms": m.core_work_ms,
            "surface_ms": m.surface_ms, "surface_overlap_ms": m.surface_overlap_ms,
            "surface_land_ms": m.surface_land_ms, "buildings_ms": m.buildings_ms,
            "agent_scan_ms": agent_scan_ms, "household_scan_ms": household_scan_ms,
            "zone_index_rebuild_ms": zone_index_ms});
        eprintln!(
            "LOCALITY_DEMOLITION {}",
            merged(merged(row, &counts), &times)
        );
        // Each demolished building's built parcel is released, and the stroke's blocks are cut
        // again around the new street.
        assert!(
            demolished >= 2,
            "demolition {stroke} takes built parcels: {demolished}"
        );
        assert_eq!(
            counts["built_released"], demolished,
            "demolition {stroke} releases its buildings' land"
        );
        assert!(
            counts["cuts"].as_u64() > Some(0),
            "demolition {stroke} cuts its blocks again: {counts}"
        );
        takes.push(merged(
            serde_json::json!({"demolished": demolished}),
            &counts,
        ));
    }
    serde_json::Value::Array(takes)
}

// The in-place edits of `ZONE-10` on the neighbourhood, after the demolitions: each committed
// through its own transaction and published, with the edit's and the publication's wall time,
// the buildings it demolished and what the parcel book did (`book_work`'s counts: the store
// updates in place inside the publication). Clear of the demolitions' strokes, the trunk and the
// row blocks' parking lots. Returns the takes,
// the products every tier must equal.
fn profile_in_place_edits(core: &mut SimCore, background: usize) -> serde_json::Value {
    use crate::simulation::network::graph::RoadParking;
    use crate::simulation::network::pockets::PocketRequest;
    use crate::simulation::network::road_types::RoadAttributes;
    use crate::simulation::network::roadbed::EdgeEnd;
    use crate::simulation::network::roundabouts::{
        RoundaboutRequest, RoundaboutSite, default_diameter_m,
    };
    let node_at = |core: &SimCore, x: f32, z: f32| {
        let y = core.heightmap.sample_height_world(x, z);
        core.region_graph
            .find_node_within(Vector3::new(x, y, z), 1.0)
            .unwrap_or_else(|| panic!("a junction at ({x}, {z})"))
    };
    // The live edge between two nodes and its end at `to`.
    let edge_between = |core: &SimCore, from: u32, to: u32| {
        let graph = &core.region_graph;
        graph
            .node_adjacency(to)
            .iter()
            .copied()
            .filter(|&edge| !graph.edge(edge).deleted)
            .find_map(|edge| {
                let record = graph.edge(edge);
                let (start, end) = (
                    graph.get_valid_node(record.start_node),
                    graph.get_valid_node(record.end_node),
                );
                (start == from && end == to)
                    .then_some((edge, EdgeEnd::End))
                    .or((start == to && end == from).then_some((edge, EdgeEnd::Start)))
            })
            .expect("a street between the nodes")
    };
    // On the banded grid: the last row street's east block, which holds no parking lot; the row
    // before it, its west block into the crossing at x = 0, whose right pocket takes a built
    // corner parcel; the ring at row 1's crossing at x = 0. Clear of the demolitions' strokes.
    let row_z = rows();
    let block = |core: &SimCore, from: f32, z: f32| {
        edge_between(core, node_at(core, from, z), node_at(core, from + 400.0, z))
    };
    let (row, _) = block(core, 0.0, row_z[row_z.len() - 1]);
    let (arm, end) = block(core, -400.0, row_z[row_z.len() - 2]);
    let mut takes = Vec::new();
    // Each taking edit, and the narrowing and the pocket's removal, the same transactions taking
    // no land: the reference for what the take adds.
    for name in ["widening", "narrowing", "pocket", "pocket_off", "ring"] {
        let (buildings, households, agents) = (
            core.allocator.buildings.len(),
            core.households.households.len(),
            core.agents.len(),
        );
        // The undo history may be at its cap (the zoning strokes of the grid are undo records),
        // so the edit's own record is told by its group.
        let group = core.undo_group_counter;
        let terrain = core.terrain_dirty_patch_states();
        core.acknowledge_terrain_render_patches(&terrain);
        let book = book_before(core);
        let lanes = |core: &SimCore, lanes| {
            let attributes = RoadAttributes::of_edge(core.region_graph.edge(row));
            (row as i32, lanes, lanes, None, RoadParking::NONE, attributes)
        };
        let pocket = |on: bool| PocketRequest {
            edge: arm,
            end,
            left: false,
            right: on,
            body_m: 40.0,
        };
        let start = Instant::now();
        let applied = match name {
            "widening" | "narrowing" => {
                let (edge, fwd, bkw, median, parking, attributes) =
                    lanes(core, if name == "widening" { 2 } else { 1 });
                core.set_edge_cross_section_internal(edge, fwd, bkw, median, parking, attributes)
            }
            "pocket" | "pocket_off" => core.set_road_pocket_internal(pocket(name == "pocket")),
            _ => {
                let site = RoundaboutSite::Junction(node_at(core, 0.0, row_z[1]));
                core.place_roundabout_internal(RoundaboutRequest {
                    site,
                    diameter_m: default_diameter_m(site.lanes(&core.region_graph)),
                })
            }
        };
        let edit_ms = start.elapsed().as_secs_f64() * 1e3;
        assert!(
            applied,
            "the {name} is refused: {:?}",
            core.last_road_rejection.take()
        );
        let start = Instant::now();
        core.finalize_network_render_products();
        let publish_ms = start.elapsed().as_secs_f64() * 1e3;
        assert!(core.acknowledge_network_render_generation(core.cached_road_mesh_generation));
        let records = core
            .undo_stack
            .iter()
            .filter(|record| record.group > group)
            .count();
        assert_eq!(records, 1, "the {name} has one undo record");
        let (counts, _) = book_work(core, &book);
        let demolished = buildings - core.allocator.buildings.len();
        let row = serde_json::json!({"background": background, "edit": name,
            "buildings": buildings, "households": households, "agents": agents,
            "demolished": demolished, "edit_ms": edit_ms, "publish_ms": publish_ms});
        eprintln!("LOCALITY_IN_PLACE {}", merged(row, &counts));
        if ["narrowing", "pocket_off"].contains(&name) {
            // It covers no new land; the blocks of the frontage it moves are cut again.
            assert_eq!(demolished, 0, "the {name} takes nothing");
        } else {
            assert!(
                demolished >= 1,
                "the {name} takes built parcels: {demolished}"
            );
        }
        takes.push(merged(
            serde_json::json!({"edit": name, "demolished": demolished}),
            &counts,
        ));
    }
    serde_json::Value::Array(takes)
}

// The plotted placements of `ZONE-11` on the grid's first row street, south curb, which no
// earlier edit touches and no parking lot fronts: a parking lot at x -100, a farm at x -300 and a
// mine at x 300, each over built parcels; the farm's field behind the rows, an L from just under
// the farm's 30 m lot east to x -130 just behind the 40 m parcels' rear (a rectangle there would
// come within 10 m of the farm), then resized 5 m over their rear; the mine's area over the rear
// west of it. First a parking lot on unzoned land beside the trunk west of the grid: the
// reference taking nothing. Each one is committed as its tool commits it, then the book adopted
// (`book_work`); the take of its footprint is timed alone before (median of 9, on the city as
// the placement finds it, its site index prepared and that rebuild timed apart), with the
// explicit sites its query visits. Returns the takes and the field and area polygons, the
// products every tier must equal.
fn profile_placements(core: &mut SimCore, background: usize) -> serde_json::Value {
    use crate::nodes::sim::core::{CoreLand, RoadLandTake};
    use crate::simulation::agriculture::PolygonFootprint;
    // South of the neighbourhood's first row street, on its outer side, and the rear of the
    // outer row houses there.
    let request_z = rows()[0] - super::LOT_REQUEST_OFFSET_M;
    let rear_z = rows()[0] - OUTER_REAR_M;
    // Beside the trunk west of the grid, on unzoned land: the placement taking nothing, the
    // reference for what the take adds at each tier.
    let free_z = trunk_z() + 7.0;
    const FARM: &str = "kuopio-test:building.agricultural.grain_farm_1";
    const MINE: &str = "kuopio-test:building.industrial.coal_mine_1";
    // The grid's parking lot (`add_parking_lots`).
    let lot_asset = "parking:building.parking.small_lot";
    let rect = |x0: f32, x1: f32, z0: f32, z1: f32| {
        vec![
            Vector2::new(x0, z0),
            Vector2::new(x1, z0),
            Vector2::new(x1, z1),
            Vector2::new(x0, z1),
        ]
    };
    let mut takes = Vec::new();
    // The farm and mine by handle: a later placement's demolition may move their indices.
    let mut farm = None;
    let mut mine = None;
    let resolve = |core: &SimCore, handle: Option<_>| {
        core.allocator
            .building_handles
            .resolve(handle.expect("the owner stands"))
            .expect("an owner is never taken")
    };
    for name in [
        "service_free", "service", "farm", "field", "field_resize", "mine", "area",
    ] {
        let (buildings, households, agents) = (
            core.allocator.buildings.len(),
            core.households.households.len(),
            core.agents.len(),
        );
        // The footprint the placement covers: a building's lot as its preview poses it, a
        // field's or area's polygon.
        let preview_lot = |core: &mut SimCore, asset: &str, x: f32| {
            let preview = if asset == lot_asset {
                core.get_service_building_placement_preview_internal(asset, x, request_z)
            } else {
                core.get_industry_building_placement_preview_internal(asset, x, request_z)
            };
            preview
                .unwrap_or_else(|error| panic!("{asset} at x {x}: {error:?}"))
                .preview
                .corners
                .to_vec()
        };
        let preview_lot_at = |core: &mut SimCore, x: f32, z: f32| {
            core.get_service_building_placement_preview_internal(lot_asset, x, z)
                .unwrap_or_else(|error| panic!("the lot at ({x}, {z}): {error:?}"))
                .preview
                .corners
                .to_vec()
        };
        let lot_bounds = |core: &SimCore, owner: usize| {
            let lot = core.allocator.building_sites[owner].lot_footprint_world;
            lot.iter().fold(
                (f32::INFINITY, f32::NEG_INFINITY, f32::INFINITY),
                |(x0, x1, z0), p| (x0.min(p.x), x1.max(p.x), z0.min(p.y)),
            )
        };
        // The field's L: under the farm's lot from 1 m behind it, east of it up to `top`.
        let field_l = |(x0, x1, z0): (f32, f32, f32), top: f32| {
            let bottom = rear_z - 300.0;
            vec![
                Vector2::new(x0, bottom),
                Vector2::new(-130.0, bottom),
                Vector2::new(-130.0, top),
                Vector2::new(x1 + 1.0, top),
                Vector2::new(x1 + 1.0, z0 - 1.0),
                Vector2::new(x0, z0 - 1.0),
            ]
        };
        let (footprint, owner) = match name {
            "service_free" => (preview_lot_at(core, -600.0, free_z), None),
            "service" => (preview_lot(core, lot_asset, -100.0), None),
            "farm" => (preview_lot(core, FARM, -300.0), None),
            "mine" => (preview_lot(core, MINE, 300.0), None),
            "field" | "field_resize" => {
                let owner = resolve(core, farm);
                let top = if name == "field" {
                    rear_z - 1.0
                } else {
                    rear_z + 5.0
                };
                (field_l(lot_bounds(core, owner), top), Some(owner))
            }
            _ => {
                let owner = resolve(core, mine);
                let (x0, _, _) = lot_bounds(core, owner);
                // An area needs a deposit under it (`ECON-51`).
                core.paint_world_deposit_internal(
                    crate::simulation::resources::DepositKind::Coal,
                    Vector2::new((119.0 + x0) * 0.5, rear_z - 57.5),
                    100.0,
                    100.0,
                );
                (
                    rect(120.0, x0 - 1.0, rear_z - 120.0, rear_z + 5.0),
                    Some(owner),
                )
            }
        };
        // The site index as the placement's first step prepares it (stale after the last
        // placement's new site), timed apart: an O(buildings) rebuild, `PERF-21`'s kind.
        let index_stale = !core.allocator.building_site_query_index_ready();
        let start = Instant::now();
        core.allocator
            .prepare_building_site_query_index(core.config.zone_cell_m);
        let index_rebuild_ms = start.elapsed().as_secs_f64() * 1e3;
        let polygon = PolygonFootprint::new(&footprint);
        let mut take = RoadLandTake::default();
        let take_ms = median_of_9(&mut || {
            take = RoadLandTake::of_footprint(&CoreLand::of(core), &polygon, owner);
        });
        let site_candidates = core.allocator.explicit_site_candidate_count(
            polygon.min,
            polygon.max,
            core.config.zone_cell_m,
        );
        let terrain = core.terrain_dirty_patch_states();
        core.acknowledge_terrain_render_patches(&terrain);
        let book = book_before(core);
        let start = Instant::now();
        match name {
            "service_free" => core
                .place_service_building_internal(lot_asset, -600.0, free_z)
                .map(|_| ())
                .map_err(|error| format!("{error:?}")),
            "service" => {
                core.place_service_building_internal(lot_asset, -100.0, request_z)
                    .map(|_| ())
                    .map_err(|error| format!("{error:?}"))
            }
            "farm" | "mine" => {
                let asset = if name == "farm" { FARM } else { MINE };
                let x = if name == "farm" { -300.0 } else { 300.0 };
                core.place_industry_building_internal(asset, x, request_z)
                    .map(|index| {
                        let handle = Some(core.allocator.building_handles.handle(index));
                        if name == "farm" {
                            farm = handle;
                        } else {
                            mine = handle;
                        }
                    })
                    .map_err(|error| format!("{error:?}"))
            }
            "field" | "field_resize" => core
                .commit_field_polygon_internal(owner.unwrap(), footprint.clone())
                .map(|_| ()),
            _ => core
                .commit_extractor_polygon_internal(owner.unwrap(), footprint.clone())
                .map(|_| ()),
        }
        .unwrap_or_else(|error| panic!("the {name} is refused: {error}"));
        let placement_ms = start.elapsed().as_secs_f64() * 1e3;
        let (counts, _) = book_work(core, &book);
        let placed = usize::from(matches!(name, "service_free" | "service" | "farm" | "mine"));
        let demolished = buildings + placed - core.allocator.buildings.len();
        let row = serde_json::json!({"background": background, "placement": name,
            "buildings": buildings, "households": households, "agents": agents,
            "demolished": demolished, "take_buildings": take.buildings.len(),
            "take_built": take.built.len(), "site_candidates": site_candidates,
            "index_stale": index_stale, "index_rebuild_ms": index_rebuild_ms,
            "take_ms": take_ms, "placement_ms": placement_ms});
        eprintln!("LOCALITY_PLACEMENTS {}", merged(row, &counts));
        assert!(take.plotted.is_none(), "the {name} meets no plotted land");
        assert_eq!(demolished, take.buildings.len(), "the {name} demolishes its take");
        if ["service_free", "field"].contains(&name) {
            assert_eq!(
                (demolished, take.built.len()),
                (0, 0),
                "the {name} takes nothing"
            );
        } else {
            assert!(
                demolished >= 1,
                "the {name} takes built parcels: {demolished}"
            );
        }
        takes.push(merged(
            serde_json::json!({"placement": name, "demolished": demolished,
                "take_built": take.built.len()}),
            &counts,
        ));
    }
    // The building placements' tail alone, again on the city as they left it: the lot plan,
    // attachment repair and entrance rebuild, then the site publication (`dev`'s path, no take).
    let start = Instant::now();
    core.rebuild_building_entrances_internal();
    let entrances_ms = start.elapsed().as_secs_f64() * 1e3;
    let start = Instant::now();
    core.publish_pending_building_site_changes();
    let publication_ms = start.elapsed().as_secs_f64() * 1e3;
    eprintln!(
        "LOCALITY_PLACEMENT_TAIL {}",
        serde_json::json!({"background": background, "entrances_ms": entrances_ms,
            "publication_ms": publication_ms})
    );
    // The field and area as committed, by their owners' lots (indices differ by tier).
    let bits = |points: &[Vector2]| {
        points
            .iter()
            .map(|p| [p.x.to_bits(), p.y.to_bits()])
            .collect::<Vec<_>>()
    };
    let owner_lot =
        |core: &SimCore, owner: usize| bits(&core.allocator.building_sites[owner].lot_footprint_world);
    let mut work_areas: Vec<_> = core
        .agriculture
        .sites()
        .iter()
        .map(|site| (owner_lot(core, site.building_idx), bits(&site.polygon_world)))
        .chain(
            core.resource_extraction
                .sites()
                .iter()
                .map(|site| (owner_lot(core, site.building_idx), bits(&site.polygon_world))),
        )
        .collect();
    work_areas.sort();
    serde_json::json!({"takes": takes,
        "work_areas": format!("{:016x}", crate::debug::work::debug_hash(&work_areas))})
}

// The median wall time of nine runs, in ms.
fn median_of_9(run: &mut dyn FnMut()) -> f64 {
    let mut samples: Vec<f64> = (0..9)
        .map(|_| {
            let start = Instant::now();
            run();
            start.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    samples.sort_by(f64::total_cmp);
    samples[4]
}

// A household of one in every home, admitted as an immigrant household, outside timing: each
// background resident gets one, and each empty home of the neighbourhood a resident with one.
fn house_residents(core: &mut SimCore) {
    use crate::simulation::economy::agents::household_age_composition;
    let catalog = crate::simulation::economy::definitions::load_runtime_economy_catalog().unwrap();
    let tuning = crate::simulation::economy::definitions::load_runtime_economy_tuning().unwrap();
    for home in 0..core.allocator.buildings.len() {
        let building = &core.allocator.buildings[home];
        if building.center_x >= STREET_WEST_X
            || building.zone_type != ZoneType::Residential
            || building.occupancy != 0
            || core.allocator.household_capacity(home) == 0
        {
            continue;
        }
        let (x, z) = (building.center_x, building.center_y);
        let composition = household_age_composition(home, core.households.households.len(), 1);
        let household =
            core.households
                .admit_immigrant_household(&catalog, &tuning, home, 1, composition);
        core.allocator.claim_vacancy(home);
        let agent = core.agents.spawn_housed_agent(home, x, z);
        core.agents.assign_household_id(agent, household);
    }
    for agent in 0..core.agents.len() {
        let home = core.agents.agents.home_building[agent];
        if core.agents.agents.household_id[agent] != usize::MAX
            || core
                .allocator
                .buildings
                .get(home)
                .is_none_or(|building| building.center_x < STREET_WEST_X)
        {
            continue;
        }
        let composition = household_age_composition(home, core.households.households.len(), 1);
        let household =
            core.households
                .admit_immigrant_household(&catalog, &tuning, home, 1, composition);
        core.agents.assign_household_id(agent, household);
    }
}

// The commits' products in the neighbourhood, without ids: each sample's published chunks and
// graded tiles (`profile_commits`), then the neighbourhood's built parcels (polygon, land use,
// generation and saved site), free parcels (world polygons), frontage lines (value, points and
// depth) and buildings by geometry, each sorted.
fn local_products(core: &mut SimCore, samples: &serde_json::Value) -> serde_json::Value {
    let hash =
        |value: &dyn std::fmt::Debug| format!("{:016x}", crate::debug::work::debug_hash(value));
    core.adopt_book_and_seal_take();
    // West of `LOCAL_MAX_X` by a polygon's first point, in world millimetres.
    let local = |points: &[[i64; 2]]| points[0][0] < (f64::from(LOCAL_MAX_X) * 1000.0) as i64;
    let book = &core.parcels;
    let built_parcels = book.built();
    let mut built: Vec<_> = built_parcels
        .iter()
        .filter(|(_, record)| local(&record.polygon))
        .map(|(id, record)| format!("{record:?} {:?}", built_parcels.site(id)))
        .collect();
    built.sort();
    let mut free: Vec<_> = book
        .painted_blocks()
        .flat_map(|(key, block)| {
            block
                .free_parcels()
                .iter()
                .filter_map(move |parcel| book.to_world(key, &parcel.polygon))
        })
        .filter(|polygon| local(polygon))
        .collect();
    free.sort();
    let mut lines: Vec<_> = book
        .lines()
        .iter()
        .filter(|line| local(&line.points))
        .map(|line| (format!("{:?}", line.value), &line.points, line.depth))
        .collect();
    lines.sort();
    let graph = &core.region_graph;
    // An attached road by the bits of its two end points.
    let road = |edge: usize| {
        let geometry = &graph.edge(edge).geometry;
        [geometry[0], geometry[geometry.len() - 1]].map(|p| [p.x, p.y, p.z].map(f32::to_bits))
    };
    let bits = |v: Vector2| [v.x.to_bits(), v.y.to_bits()];
    let mut buildings: Vec<_> = core
        .allocator
        .buildings
        .iter()
        .filter(|building| building.center_x < LOCAL_MAX_X)
        .map(|building| {
            (
                [building.center_x, building.center_y].map(f32::to_bits),
                bits(building.facing_dir),
                building.frontage_t.to_bits(),
                building.side,
                building.width_cells,
                building.depth_cells,
                building.zone_profile_runtime_id,
                building.asset_id.clone(),
                road(building.edge_idx),
            )
        })
        .collect();
    buildings.sort();
    let per_sample: Vec<_> = samples["samples"]
        .as_array()
        .map(|samples| {
            samples
                .iter()
                .map(|sample| {
                    serde_json::json!({
                        "published_chunks": sample["published_chunks"],
                        "graded_digest": sample["graded_digest"],
                        "graded_tile_keys": sample["graded_tile_keys"],
                        "graded_changed_pieces": sample["graded_changed_pieces"],
                        "graded_changed_segments": sample["graded_changed_segments"],
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    serde_json::json!({
        "samples": per_sample,
        "built_parcels": built.len(), "built_digest": hash(&built),
        "free_parcels": free.len(), "free_digest": hash(&free),
        "lines": lines.len(), "lines_digest": hash(&lines),
        "buildings": buildings.len(), "buildings_digest": hash(&buildings),
    })
}

#[test]
#[ignore = "PARK-01 matched release locality; setup excluded, run alone with eight workers"]
fn benchmark_parking_locality() {
    use crate::simulation::parking::{PlaceSource, lots::lot_bays};
    use crate::nodes::sim::benchmark::road_edit::RoadEditMetrics;
    use crate::nodes::sim::core::RoadCommitRequest;
    use std::collections::BTreeSet;
    locality_mode();
    let tiers: Vec<usize> = std::env::var("METRUM_LOCALITY_TIERS")
        .unwrap_or_else(|_| "0,1000,10000".to_owned())
        .split(',')
        .map(|s| s.parse().unwrap())
        .collect();
    let mut reference = None;
    let mut candidate_reference = None;
    for &background in &tiers {
        let start = Instant::now();
        let mut core = super::zoned_city_in_world(NEIGHBOURHOOD_SIDE_M, WORLD_M);
        add_background(&mut core, background, &tiers);
        let id = super::SMALL_LOT.to_owned();
        let edge = core.region_graph.edge_count();
        assert!(
            core.commit_road(
                RoadCommitRequest {
                    points: vec![
                        Vector3::new(-300.0, 0.0, -700.0),
                        Vector3::new(300.0, 0.0, -700.0),
                    ],
                    fwd_lanes: 1,
                    bkw_lanes: 1,
                    snap_to_existing_roads: true,
                    preview: None,
                    profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
                    median: None,
                    parking: crate::simulation::network::graph::RoadParking::NONE,
                    attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
                },
                Instant::now(),
                RoadEditMetrics::default(),
            ).committed
        );
        audit_after_commit(&mut core);
        // Explicit placement validates the newly committed frontage's compiled surface.
        core.precompute_road_mesh_data();
        core.publish_road_tool_view();
        let mut owners = Vec::new();
        for n in 0..12 {
            let index = core.allocator.buildings.len();
            core.place_service_building_internal(&id, -240.0 + n as f32 * 40.0, -730.0)
                .unwrap();
            owners.push(core.allocator.building_handles.handle(index));
        }
        core.precompute_road_mesh_data();
        core.publish_road_tool_view();
        core.publish_pending_building_site_changes();
        for owner in &owners {
            assert!(
                !core.parking.diagnostics.contains_key(&owner.to_bits()),
                "lot diagnostics: {:?}",
                core.parking.diagnostics.get(&owner.to_bits())
            );
        }
        core.transit_network.settle_cch();
        // The fixture publishes compiled road geometry without running a simulation frame.
        // Publish its final entrance/catchment inputs before taking the timed local control.
        core.rebuild_building_entrances_internal();
        let indices: Vec<_> = owners.iter().map(|&owner| core.allocator.building_handles.resolve(owner).unwrap()).collect();
        core.publish_parking_catchments(&indices);
        core.complete_parking_economy_publication();
        let setup_s = start.elapsed().as_secs_f64();
        let products = |core: &SimCore| {
            owners
                .iter()
                .map(|owner| {
                    (2..8)
                        .flat_map(|anchor| {
                            core.parking.source_bays(PlaceSource::Building {
                                building: owner.to_bits(),
                                anchor,
                            })
                        })
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>()
        };
        let expected = products(&core);
        let geometry: Vec<_> = expected
            .iter()
            .map(|bays| bays.iter().map(|(_, bay)| *bay).collect::<Vec<_>>())
            .collect();
        assert!(geometry.iter().all(|bays| bays.len() == 6));
        // The products by hash, to compare runs: the bays' geometry and the candidates.
        let digest =
            |value: &dyn std::fmt::Debug| format!("{:016x}", crate::debug::work::debug_hash(value));
        let bays_digest = digest(&geometry);
        if let Some(reference) = &reference {
            assert_eq!(reference, &geometry);
        } else {
            reference = Some(geometry);
        }
        let candidate_products = |core: &SimCore| owners.iter().map(|owner|
            core.parking.candidate_products(owner.to_bits())
        ).collect::<Vec<_>>();
        let expected_candidates = candidate_products(&core);
        let candidates_digest = digest(&expected_candidates);
        assert!(expected_candidates.iter().all(|c| !c.is_empty()),
            "local destination entrances: {:?}", indices.iter().map(|&i| &core.allocator.entrances[i]).collect::<Vec<_>>());
        if let Some(reference) = &candidate_reference {
            assert_eq!(reference, &expected_candidates);
        } else {
            candidate_reference = Some(expected_candidates.clone());
        }
        let mut candidate_samples = Vec::new();
        let mut road_samples = Vec::new();
        let mut site_samples = Vec::new();
        let mut lot_samples = Vec::new();
        for _ in 0..9 {
            let start = Instant::now();
            core.publish_parking_catchments(&indices);
            candidate_samples.push(start.elapsed().as_secs_f64() * 1000.0);
            assert_eq!(candidate_products(&core), expected_candidates);
            let start = Instant::now();
            core.reconcile_parking_frontages(&BTreeSet::from([edge]));
            road_samples.push(start.elapsed().as_secs_f64() * 1000.0);
            assert_eq!(products(&core), expected);
            core.allocator
                .parking_site_changes
                .extend_from_slice(&owners);
            let start = Instant::now();
            core.publish_parking_sites();
            site_samples.push(start.elapsed().as_secs_f64() * 1000.0);
            assert_eq!(products(&core), expected);
            for &owner in &owners {
                let index = core.allocator.building_handles.resolve(owner).unwrap();
                let start = Instant::now();
                let result = lot_bays(
                    &core.allocator,
                    index,
                    &core.region_graph,
                    &core.transit_network.roadbed,
                );
                lot_samples.push(start.elapsed().as_secs_f64() * 1000.0);
                assert_eq!(result.0.len(), 12);
                assert!(result.1.is_empty());
            }
        }
        candidate_samples.sort_by(f64::total_cmp);
        road_samples.sort_by(f64::total_cmp);
        site_samples.sort_by(f64::total_cmp);
        lot_samples.sort_by(f64::total_cmp);
        eprintln!(
            "PARKING_LOCALITY {}",
            serde_json::json!({
                "background":background, "buildings":core.allocator.buildings.len(),
                "built_parcels":core.parcels.built().len(), "agents":core.agents.len(),
                "roads":core.region_graph.edge_count(), "lots":owners.len(), "places":72,
                "candidate_rebuild_ms":candidate_samples[4], "candidate_entries":expected_candidates.iter().map(Vec::len).sum::<usize>(),
                "setup_s":setup_s, "road_rebuild_ms":road_samples[4], "site_publication_ms":site_samples[4],
                "per_lot_ms":lot_samples[lot_samples.len()/2], "max_lot_ms":lot_samples.last(), "products":"identical",
                "bays_digest":bays_digest, "candidates_digest":candidates_digest
            })
        );
    }
}

// The road tool's hover on the same neighbourhood (`ZONE-09`, round RZ3): each demolishing
// stroke and one stroke along the rears of a block's parcels, previewed `HOVERS` times on the
// road tool's context, its end moved a quarter metre each time as a pointer moves. A hover is
// `preview_road` alone (no core). Then the roundabout tool's hover (`ZONE-10`, round RZ10b): a
// ring of the default diameter in place of row 1's crossing at x = 0 (the commit benchmark's
// ring), tried `HOVERS` times on the context's edit site as the pointer moves a tenth of a
// metre at a time within the junction's reach, as `preview_roundabout` does. Last, the service
// tool's hover of a parking lot over houses (`ZONE-11`, round RZ11b) on a prepared and on a
// stale site index. Their products (validity, reason and what they take) must not depend on the
// tier, their cost must stay flat (`PREVIEW_LOCALITY`).
const HOVERS: usize = 40;

#[test]
#[ignore = "release ZONE-09 hover preview locality; builds each tier outside timing"]
fn benchmark_preview_locality() {
    use crate::nodes::sim::core::road_preview::RoadPreviewRequest;
    use crate::nodes::sim::core::road_tool_context::RoadPreviewContext;
    locality_mode();
    let tiers: Vec<usize> = std::env::var("METRUM_LOCALITY_TIERS")
        .map(|value| {
            value
                .split(',')
                .map(|t| t.trim().parse().unwrap())
                .collect()
        })
        .unwrap_or_else(|_| vec![0, 10_000, 30_000]);
    let mut reference = None;
    for &background in &tiers {
        let mut core = super::zoned_city_in_world(NEIGHBOURHOOD_SIDE_M, WORLD_M);
        add_background(&mut core, background, &tiers);
        core.precompute_road_mesh_data();
        core.refresh_road_terrain_inputs();
        core.allocator
            .prepare_building_site_query_index(core.config.zone_cell_m);
        let view = crate::nodes::sim::core::road_tool_snapshot_from_core(&core)
            .expect("the fixture roadbed is current");
        let mut context = RoadPreviewContext::capture(view);
        preview_land(&mut core, &mut context);
        let row_z = rows();
        let ground = |x: f32, z: f32| Vector3::new(x, core.heightmap.sample_height_world(x, z), z);
        let mut strokes: Vec<(String, [Vector3; 2])> = DEMOLITIONS
            .iter()
            .enumerate()
            .map(|(stroke, &(x, row))| {
                (
                    format!("demolition{stroke}"),
                    [ground(x, row_z[row]), ground(x + DEMOLITION_RUN_M, row_z[row + 1])],
                )
            })
            .collect();
        // Along the rears of the row houses between row streets 2 and 3, back to back, west of
        // the block's parking lot and clear of the cross street at x = -400.
        let rear_z = 0.5 * (row_z[2] + row_z[3]);
        strokes.push(("rears".into(), [ground(-380.0, rear_z), ground(-230.0, rear_z)]));
        let mut products = Vec::new();
        for (name, stroke) in &strokes {
            let mut total = Vec::with_capacity(HOVERS);
            let mut roadbed = Vec::with_capacity(HOVERS);
            let mut product = serde_json::Value::Null;
            for hover in 0..HOVERS {
                let mut points = stroke.to_vec();
                points[1].x += hover as f32 * 0.25;
                let request = RoadPreviewRequest {
                    surface_generation: context.view.surface_generation,
                    points,
                    fwd_lanes: 1,
                    bkw_lanes: 1,
                    snap_to_existing_roads: true,
                    profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
                    median: None,
                    parking: crate::simulation::network::graph::RoadParking::NONE,
                    attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
                };
                let start = Instant::now();
                let preview = context.preview_road(request);
                total.push(start.elapsed().as_secs_f64() * 1e3);
                roadbed.push(preview.times.roadbed_ms);
                if hover == 0 {
                    product = preview_product(&preview);
                }
            }
            let stats = |samples: &mut Vec<f64>| {
                samples.sort_by(f64::total_cmp);
                let at = |q: f64| samples[((samples.len() - 1) as f64 * q).round() as usize];
                serde_json::json!({"p50": at(0.5), "p95": at(0.95), "max": at(1.0)})
            };
            eprintln!(
                "PREVIEW_LOCALITY {}",
                serde_json::json!({"background": background, "stroke": name,
                    "buildings": core.allocator.buildings.len(),
                    "built_parcels": core.parcels.built().len(),
                    "hovers": HOVERS, "preview_ms": stats(&mut total),
                    "roadbed_ms": stats(&mut roadbed), "product": product})
            );
            products.push(product);
        }
        products.push(ring_hover_product(&mut context, &core, background));
        products.push(placement_hover_product(&mut core, background));
        match &reference {
            None => reference = Some(products),
            Some(reference) => assert_eq!(
                &products, reference,
                "a remote background of {background} changed the previews' products"
            ),
        }
    }
}

// The roundabout tool's hover at row 1's crossing at x = 0, `HOVERS` times on the context with the
// pointer a tenth of a metre further each time, timed as `preview_roundabout` runs it (the site
// lookup and the edit site's try, no core). Returns what it shows: validity, reason and take.
fn ring_hover_product(
    context: &mut crate::nodes::sim::core::road_tool_context::RoadPreviewContext,
    core: &SimCore,
    background: usize,
) -> serde_json::Value {
    use crate::nodes::sim::roundabouts::roundabout_site_at;
    use crate::simulation::network::roundabouts::RoundaboutRequest;
    let z = rows()[1];
    let centre = Vector3::new(0.0, core.heightmap.sample_height_world(0.0, z), z);
    let mut total = Vec::with_capacity(HOVERS);
    let mut product = serde_json::Value::Null;
    for hover in 0..HOVERS {
        let point = centre + Vector3::new(hover as f32 * 0.1, 0.0, 0.0);
        let start = Instant::now();
        let view = roundabout_site_at(&context.replica, point, 1);
        let request = RoundaboutRequest {
            site: view.site,
            diameter_m: view.default_diameter_m,
        };
        let verdict = context
            .road_edit_site()
            .try_roundabout_edit(request)
            .map(|tried| tried.verdict());
        total.push(start.elapsed().as_secs_f64() * 1e3);
        if hover == 0 {
            product = match &verdict {
                Ok(verdict) => serde_json::json!({"valid": true, "reason": null,
                    "built": built_take(&verdict.take.built_points),
                    "buildings": verdict.take.buildings.len()}),
                Err(rejection) => serde_json::json!({"valid": false,
                    "reason": rejection.reason, "built": null, "buildings": 0}),
            };
        }
    }
    total.sort_by(f64::total_cmp);
    let at = |q: f64| total[((total.len() - 1) as f64 * q).round() as usize];
    eprintln!(
        "PREVIEW_LOCALITY {}",
        serde_json::json!({"background": background, "stroke": "ring",
            "buildings": core.allocator.buildings.len(),
            "built_parcels": core.parcels.built().len(), "hovers": HOVERS,
            "preview_ms": {"p50": at(0.5), "p95": at(0.95), "max": at(1.0)},
            "product": product})
    );
    assert_eq!(product["valid"], true, "the ring hover is valid: {product}");
    product
}

// The service tool's hover (`ZONE-11`, round RZ11b): the grid's parking lot over the houses of
// the first row's south curb (`profile_placements`' `service`), `HOVERS` times with the pointer
// a tenth of a metre further each time, timed as `get_service_building_placement_preview` runs
// it on the core (the lot outlines aside), first with the site index prepared ("lot_fresh"),
// then with it marked stale before each hover ("lot_stale": each hover readies the index's site
// part again, the worst case; the index's order-carrying lists are left to their next reader).
// Returns what it shows: validity, reason and take, the same either way.
fn placement_hover_product(core: &mut SimCore, background: usize) -> serde_json::Value {
    const LOT: &str = "parking:building.parking.small_lot";
    let z = rows()[0] - super::LOT_REQUEST_OFFSET_M;
    let mut product = serde_json::Value::Null;
    for stale in [false, true] {
        let mut total = Vec::with_capacity(HOVERS);
        for hover in 0..HOVERS {
            if stale {
                core.allocator.mark_index_stale();
            } else {
                core.allocator
                    .prepare_building_site_query_index(core.config.zone_cell_m);
            }
            let start = Instant::now();
            let shown = core.get_service_building_placement_preview_internal(
                LOT,
                -100.0 + hover as f32 * 0.1,
                z,
            );
            total.push(start.elapsed().as_secs_f64() * 1e3);
            if hover == 0 {
                let shown = match shown {
                    Ok(shown) => serde_json::json!({"valid": shown.preview.valid,
                        "reason": shown.preview.rejection.map(|reason| format!("{reason:?}")),
                        "built": built_take(&shown.take.built_points),
                        "buildings": shown.take.buildings.len()}),
                    Err(reason) => serde_json::json!({"valid": false,
                        "reason": format!("{reason:?}")}),
                };
                if stale {
                    assert_eq!(
                        shown, product,
                        "a stale index shows what a prepared one shows"
                    );
                } else {
                    product = shown;
                }
            }
        }
        total.sort_by(f64::total_cmp);
        let at = |q: f64| total[((total.len() - 1) as f64 * q).round() as usize];
        eprintln!(
            "PREVIEW_LOCALITY {}",
            serde_json::json!({"background": background,
                "stroke": if stale { "lot_stale" } else { "lot_fresh" },
                "buildings": core.allocator.buildings.len(),
                "built_parcels": core.parcels.built().len(), "hovers": HOVERS,
                "preview_ms": {"p50": at(0.5), "p95": at(0.95), "max": at(1.0)},
                "product": product})
        );
    }
    assert_eq!(product["valid"], true, "the lot hover is valid: {product}");
    product
}

// The land the road tool's preview takes, as the simulation publishes it.
fn preview_land(
    core: &mut SimCore,
    context: &mut crate::nodes::sim::core::road_tool_context::RoadPreviewContext,
) {
    context.land = core.current_road_tool_land();
}

// What a hover shows: its verdict and what it takes (built parcels by a point of each, as
// their ids follow the background's).
fn preview_product(
    preview: &crate::nodes::sim::core::road_preview::RoadPreview,
) -> serde_json::Value {
    let take = preview.pieces.as_ref().map(|pieces| &pieces.take);
    serde_json::json!({"valid": preview.validation.is_valid,
        "reason": preview.validation.invalid_reason,
        "built": take.map(|take| built_take(&take.built_points)),
        "buildings": take.map_or(0, |take| take.buildings.len())})
}

// A take's built parcels: their count and a hash of the point of each (`built_points`).
fn built_take(points: &[glam::DVec2]) -> serde_json::Value {
    serde_json::json!({"count": points.len(),
        "points": format!("{:016x}", crate::debug::work::debug_hash(points))})
}

// The last row street's east block, which holds no parking lot.
fn last_row_east_block(core: &SimCore) -> usize {
    let z = rows()[rows().len() - 1];
    let node_at = |x: f32| {
        let y = core.heightmap.sample_height_world(x, z);
        (core.region_graph)
            .find_node_within(Vector3::new(x, y, z), 1.0)
            .unwrap_or_else(|| panic!("a junction at ({x}, {z})"))
    };
    let (west, east) = (node_at(0.0), node_at(400.0));
    let graph = &core.region_graph;
    (graph.node_adjacency(east).iter().copied())
        .find(|&edge| {
            let record = graph.edge(edge);
            let ends = [record.start_node, record.end_node].map(|n| graph.get_valid_node(n));
            !record.deleted && ends.contains(&west) && ends.contains(&east)
        })
        .expect("the row street's east block")
}

// `PARCEL-65` round P65-B1, by counters in the test build (no clock): the same in-place edit
// (the last row street's east block, which holds no parking lot, widened from 1+1 to 2+2 through
// Road Properties, with its publication) at 0 and 2,000 background houses runs no whole attachment pass, rebuilds the
// entrance cache whole and derives entrances by a list as often, and finds as many buildings
// on built parcels near its edge (`parcel_attachment_candidates`, the attachments the repair
// derives): the repair follows the edit's neighbourhood, not the city.
#[test]
fn an_in_place_edit_derives_as_many_attachments_and_entrances_at_each_tier() {
    use crate::simulation::network::graph::RoadParking;
    use crate::simulation::network::road_types::RoadAttributes;
    let tiers = [0, 2_000];
    let mut reference = None;
    for background in tiers {
        let mut core = super::zoned_city_in_world(NEIGHBOURHOOD_SIDE_M, WORLD_M);
        add_background(&mut core, background, &tiers);
        // the road tool's view taken, as the game's first frame takes it
        core.finalize_network_render_products();
        core.adopt_book_and_seal_take();
        let row = last_row_east_block(&core);
        let before = core.allocator.work_for_test;
        let attributes = RoadAttributes::of_edge(core.region_graph.edge(row));
        assert!(
            core.set_edge_cross_section_internal(
                row as i32,
                2,
                2,
                None,
                RoadParking::NONE,
                attributes
            ),
            "the widening: {:?}",
            core.last_road_rejection
        );
        core.finalize_network_render_products();
        core.adopt_book_and_seal_take();
        let after = core.allocator.work_for_test;
        let work: Vec<u64> = (0..4).map(|i| after[i] - before[i]).collect();
        let closure =
            crate::simulation::network::lanes::LaneSystem::incremental_rebuild_edge_closure(
                &core.region_graph,
                &std::collections::HashSet::from([row]),
            );
        let candidates = (core.allocator)
            .parcel_attachment_candidates(&core.parcels, &core.region_graph, &closure)
            .len();
        let counts = serde_json::json!({"whole_entrance_rebuilds": work[0],
            "entrances_listed": work[1], "whole_attachment_passes": work[3],
            "attachment_candidates": candidates});
        eprintln!(
            "PARCEL_65 tier {background}: {counts} buildings {}",
            core.allocator.buildings.len()
        );
        assert_eq!(work[3], 0, "no whole attachment pass at {background}");
        match &reference {
            None => reference = Some(counts),
            Some(reference) => assert_eq!(
                &counts, reference,
                "a remote background of {background} changed the edit's repair"
            ),
        }
    }
}

// `ROAD-148`: the same block of houses turned to gravel and back at 0 and 1,000 background houses,
// by counters (no clock): the roadbed rebuilds as many pieces, no whole attachment pass runs, the
// entrances derived by a list and the buildings found near the edge are as many, and the block's
// products (its pieces' meshes, its lanes with their walkways' level, the sites along it) are
// equal bit for bit.
#[test]
fn a_block_turned_to_gravel_costs_its_neighbourhood_at_each_tier() {
    use crate::simulation::network::graph::RoadParking;
    use crate::simulation::network::lanes::LaneSystem;
    use crate::simulation::network::road_types::RoadAttributes;
    use std::collections::HashSet;
    let tiers = [0, 1_000];
    let world = [-1.0e6, -1.0e6, 1.0e6, 1.0e6];
    let mut reference: Vec<(serde_json::Value, Vec<String>)> = Vec::new();
    for background in tiers {
        let mut core = super::zoned_city_in_world(NEIGHBOURHOOD_SIDE_M, WORLD_M);
        add_background(&mut core, background, &tiers);
        core.finalize_network_render_products();
        core.adopt_book_and_seal_take();
        let row = last_row_east_block(&core);
        let street = RoadAttributes::of_edge(core.region_graph.edge(row));
        for (step, gravel) in [true, false].into_iter().enumerate() {
            let newest = |core: &SimCore| {
                let roadbed = &core.transit_network.roadbed;
                roadbed.pieces_in_bounds(world).map(|(_, generation)| generation).max()
            };
            let (before, last) = (core.allocator.work_for_test, newest(&core));
            let changed = core.set_edge_cross_section_internal(
                row as i32,
                1,
                1,
                None,
                RoadParking::NONE,
                street.on_gravel(gravel),
            );
            assert!(changed, "{:?}", core.last_road_rejection);
            core.finalize_network_render_products();
            core.adopt_book_and_seal_take();
            assert_eq!(core.region_graph.edge(row).gravel, gravel);
            let after = core.allocator.work_for_test;
            let graph = &core.region_graph;
            let closure = LaneSystem::incremental_rebuild_edge_closure(graph, &HashSet::from([row]));
            let near = (core.allocator).parcel_attachment_candidates(&core.parcels, graph, &closure);
            let roadbed = &core.transit_network.roadbed;
            let rebuilt: Vec<_> = (roadbed.pieces_in_bounds(world))
                .filter(|&(_, generation)| Some(generation) > last)
                .map(|(id, _)| id)
                .collect();
            let counts = serde_json::json!({
                "pieces": rebuilt.len(), "whole_entrance_rebuilds": after[0] - before[0],
                "entrances_listed": after[1] - before[1],
                "whole_attachment_passes": after[3] - before[3], "sites_near": near.len()});
            let mut products: Vec<String> = rebuilt
                .iter()
                .filter_map(|&id| roadbed.piece_mesh(id))
                .map(|mesh| format!("{:?} {:?}", mesh.positions(), mesh.triangles()))
                .collect();
            let lanes = &core.transit_network.lane_system;
            products.extend(lanes.edge_lanes[&row].iter().map(|&id| {
                let lane = &lanes.lanes[id];
                format!("{:?} {:?} {:?}", lane.lane_type, lane.walk_level, lane.geometry)
            }));
            products.extend(near.iter().map(|&index| {
                let site = &core.allocator.building_sites[index];
                format!("{:?} {} {:?}", site.lot_footprint_world, site.support_height_m, site.ramps)
            }));
            products.sort();
            eprintln!(
                "ROAD_148 tier {background} gravel {gravel}: {counts}, {} products, {} buildings",
                products.len(),
                core.allocator.buildings.len()
            );
            assert_eq!(after[3], before[3], "no whole attachment pass at {background}");
            match reference.get(step) {
                None => reference.push((counts, products)),
                Some((least, local)) => {
                    assert_eq!(&counts, least, "the work grew with the background {background}");
                    assert!(&products == local, "a remote background changed the block's products");
                }
            }
        }
    }
}
