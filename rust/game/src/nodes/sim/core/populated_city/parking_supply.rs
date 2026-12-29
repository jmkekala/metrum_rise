// SPDX-License-Identifier: GPL-3.0-or-later

//! The populated fixture's parking supply (`PARK-02`, F8): kerbside lanes on the cross streets,
//! none on the rows or the trunk, small lots along the rows, and every door with bays to walk to.

use super::super::state::SimCore;
use super::{CROSS_SPACING_M, ROW_BLOCKS_PER_LOT, zoned_city};
use crate::simulation::economy::definitions::{TestEconomy, stand_on_test_economy};
use crate::simulation::network::graph::{RoadParking, SidewalkSides};
use crate::simulation::parking::PlaceSource;
use crate::simulation::buildings::allocator::LandId;

// The paving edges' census and locality (`RENDER-83`), which read the prepared city as the bay
// paint's census here does.
mod lot_edges;

#[test]
fn the_fixture_parks_on_its_cross_streets_and_in_lots_along_its_rows() {
    let side_m = 2.0 * CROSS_SPACING_M;
    let mut core = zoned_city(side_m);
    let graph = &core.region_graph;
    let (mut cross, mut rows) = (0, 0);
    for id in (0..graph.edge_count()).filter(|&id| !graph.edge(id).deleted) {
        let edge = graph.edge(id);
        let (start, end) = (graph.node(edge.start_node).pos, graph.node(edge.end_node).pos);
        if (start.x - end.x).abs() <= 1.0 {
            cross += 1;
            assert!(edge.parking.left && edge.parking.right, "cross street {id}");
            assert_eq!(edge.sidewalk_sides(), SidewalkSides::BOTH);
        } else {
            rows += 1;
            assert_eq!(edge.parking, RoadParking::NONE, "row {id}");
        }
    }
    assert!(cross > 0 && rows > 0);
    let kerb: usize = (0..graph.edge_count() as u32)
        .flat_map(|edge| [(edge, false), (edge, true)])
        .map(|(edge, right)| core.parking.source_bays(PlaceSource::Kerb { edge, right }).len())
        .sum();
    assert!(kerb > 0, "no kerbside bay");
    let is_lot = |index: &usize| core.allocator.buildings[*index].asset_id.ends_with("small_lot");
    let lots: Vec<_> = (0..core.allocator.buildings.len()).filter(is_lot).collect();
    for &lot in &lots {
        let handle = core.allocator.building_handles.handle(lot);
        let issues = core.parking.diagnostics.get(&handle.to_bits());
        assert!(issues.is_none(), "{issues:?}");
    }
    let small_lots = lots.len();
    let row_blocks = 2 * super::row_z_for(side_m).len();
    assert_eq!(small_lots, row_blocks.div_ceil(ROW_BLOCKS_PER_LOT));
    let bays = core.parking.counts().0;
    assert!(bays >= kerb + 12 * small_lots, "{bays} bays, {kerb} at the kerb, {small_lots} lots");
    for (index, building) in core.allocator.buildings.iter().enumerate() {
        let handle = core.allocator.building_handles.handle(index);
        assert!(
            !core.parking.candidate_products(handle.to_bits()).is_empty(),
            "{} at ({}, {}) has no bay within its walk",
            building.asset_id,
            building.center_x,
            building.center_y
        );
    }
    // The supply survives a save: the wider cross streets' curb frames among it. So do the
    // rejected lots' reasons, which the load keeps none of: the queries validate the lots whose
    // saved supply shows a rejection (`PARK-17`).
    let reasons = |core: &SimCore| {
        let lots = 0..core.allocator.buildings.len();
        let lots: Vec<_> = lots.map(|i| core.parking_rejections(i).into_owned()).collect();
        (lots, core.parking_rejection_lines())
    };
    let rejected = reasons(&core);
    let path = std::env::temp_dir().join(format!("metrum_supply_{}.sqlite", std::process::id()));
    let path_text = path.to_str().expect("a temporary path");
    core.save_game_settled_at(path_text, None, 0).expect("the fixture saves");
    core.load_game_internal(path_text).expect("the fixture loads");
    let _ = std::fs::remove_file(&path);
    assert_eq!(core.parking.counts().0, bays);
    assert!(core.parking.diagnostics.is_empty());
    // The reasons of the fixture's few rejected lots (`REFUSED_LOTS`) survive the load alike.
    assert_eq!(reasons(&core), rejected);
}

// A site edit publishes only the doors whose lists change, each door's searches bounded by the
// changed bays (`PERF-25`): a lot bulldozed, then built again, leaves every door's list what a
// rebuild from scratch gives, bit for bit, in a city wider than a door's walk.
#[test]
fn a_removed_and_a_new_lot_leave_every_list_a_rebuild_gives() {
    let mut core = zoned_city(2.0 * CROSS_SPACING_M);
    let lot = (0..core.allocator.buildings.len())
        .filter(|&i| core.allocator.buildings[i].asset_id.ends_with("small_lot"))
        .min_by(|&a, &b| {
            let from_centre = |i: usize| {
                let building = &core.allocator.buildings[i];
                building.center_x.hypot(building.center_y)
            };
            from_centre(a).total_cmp(&from_centre(b))
        })
        .expect("a lot");
    let building = &core.allocator.buildings[lot];
    let (asset, x, z) = (building.asset_id.clone(), building.center_x, building.center_y);
    let bays = core.parking.counts().0;
    assert!(core.transit_network.cch_current(), "a site edit's own publication");
    assert!(core.bulldoze_building(lot));
    let left = core.parking.counts().0;
    assert!(left < bays);
    core.audit_every_parking_catchment();
    core.place_service_building_internal(&asset, x, z)
        .unwrap_or_else(|error| panic!("lot at ({x}, {z}): {error:?}"));
    core.publish_pending_building_site_changes();
    assert!(core.parking.counts().0 > left, "the new lot has bays");
    core.audit_every_parking_catchment();
}

// A construction site's lot is no supply and its door holds no list until completion
// (`PERF-25`): a lot-bearing building bulldozed and spawned again leaves every door's list what a
// rebuild from scratch gives while it is a site, the site's none, and again once completion
// publishes its bays and its list.
#[test]
fn a_construction_site_and_its_completion_leave_every_list_a_rebuild_gives() {
    use crate::simulation::economy::demand::DemandSpawnAction;
    // It spawns again on the free parcel its bulldoze released: the parcels' city (`PARCEL-12`
    // round p12-P1-6).
    let mut core = zoned_city(2.0 * CROSS_SPACING_M);
    let lot_bearing = |core: &super::SimCore, i: usize| {
        let building = &core.allocator.buildings[i];
        building.zone_type != crate::simulation::zoning::ZoneType::None
            && core
                .parking
                .building_place_count(core.allocator.building_handles.handle(i).to_bits())
                > 0
    };
    let built = (0..core.allocator.buildings.len())
        .filter(|&i| lot_bearing(&core, i))
        .min_by(|&a, &b| {
            let from_centre = |i: usize| {
                let building = &core.allocator.buildings[i];
                building.center_x.hypot(building.center_y)
            };
            from_centre(a).total_cmp(&from_centre(b))
        })
        .expect("a zoned building with a lot");
    let building = &core.allocator.buildings[built];
    let zone = building.zone_type;
    let asset_id = building.asset_id.clone();
    let centre = godot::prelude::Vector2::new(building.center_x, building.center_y);
    assert!(core.bulldoze_building(built));
    // The bulldoze released its built parcel and the next adoption cut the block again: the
    // spawn takes the free parcel now under its centre.
    let key = crate::nodes::sim::core::street_scene::free_parcel_at(&mut core, centre)
        .expect("a free parcel where the building stood");
    let action = DemandSpawnAction {
        parcel_id: LandId::free(key),
        asset_id,
    };
    let sites = core.allocator.buildings.len();
    core.transit_network.roadbed.compile_dirty(&core.region_graph);
    core.allocator.execute_single_demand_spawn_action(
        zone,
        &action,
        None,
        Some(&mut core.parcels),
        core.config.zone_cell_m,
        &core.zone_profiles,
        &core.region_graph,
        &core.transit_network.lane_system,
        &core.transit_network.roadbed,
        &core.heightmap,
        core.demand.runtime_catalog(),
        core.demand.runtime_tuning(),
    );
    assert_eq!(core.allocator.buildings.len(), sites + 1, "{action:?} spawns again");
    core.publish_pending_building_site_changes();
    let site = sites;
    assert!(core.allocator.buildings[site].is_under_construction());
    let handle = core.allocator.building_handles.handle(site).to_bits();
    // Its driveways and bay entries keep the kerb clear from the start; its bays wait.
    assert_eq!(core.parking.building_place_count(handle), 0, "the site's bays are supply");
    assert!(core.parking.candidate_products(handle).is_empty(), "the site's door has a list");
    core.audit_every_parking_catchment();
    core.complete_construction_site(site);
    assert!(core.parking.building_place_count(handle) > 0, "completion publishes the lot");
    assert!(!core.parking.candidate_products(handle).is_empty());
    core.audit_every_parking_catchment();
}

// The buildings of the 800 m fixture whose car places are all refused (`TOOLS-74`): asset, origin in
// whole metres, places, each refused because `REFUSED_WAY`. The first three stand on authored sites
// across a T's mouth, their car Driveways 3.0, 5.0 and 10.7 m from the node (`ZONE-19`); the row
// house on the grid's outer corner, whose drive's paving ends 4 cm short of the kerb (`PARCEL-97`).
const REFUSED_LOTS: [(&str, [i32; 2], usize); 4] = [
    ("kuopio-test:building.commercial.restaurant_1", [-9, 370], 6),
    ("kuopio-test:building.commercial.office_1", [388, 377], 18),
    ("kuopio-test:building.commercial.clinic_1", [21, 375], 9),
    ("kuopio-test:building.residential.rowhouse_1", [-386, -376], 6),
];
const REFUSED_WAY: &str = "the way in from the Driveway leaves the paved yard";

// The car products a lot-proof change must keep (`PARK-19`): every place row of the 800 m
// fixture, every rejected lot's reasons as the inspector and the panel show them, and the asset
// editor's rejections of every fixture-pack asset. Recorded again on the frozen Kuopio stock
// (`TOOLS-57` TP3); a change that moves any bay or reason moves this digest.
#[test]
fn the_fixtures_car_bays_and_rejections_keep_their_recorded_digest() {
    use crate::simulation::core::stable_hash64;
    // The setup keeps the factories its homes can staff, so the jobs' levels (`ECON-35`) decide
    // which stand: the recorded city's jobs ask for no schooling.
    stand_on_test_economy(TestEconomy::PlainJobs);
    // The parcels' city (`PARCEL-47`): it publishes no rejected parking anchor but `REFUSED_LOTS`'.
    let core = zoned_city(2.0 * CROSS_SPACING_M);
    let text_hash = |hash: u64, text: &str| {
        text.bytes().fold(stable_hash64(hash ^ text.len() as u64), |h, b| stable_hash64(h ^ u64::from(b)))
    };
    let lots = core.parking.place_product_hash();
    let reasons = (0..core.allocator.buildings.len())
        .flat_map(|i| core.parking_rejections(i).into_owned())
        .chain(core.parking_rejection_lines())
        .fold(0, |hash, line| text_hash(hash, &line));
    let mut assets: Vec<_> = core.allocator.registry.qualified_ids().collect();
    assets.sort_unstable();
    let editor = assets.iter().fold(0, |hash, id| {
        let manifest = &core.allocator.registry.get(id).expect("a listed asset").manifest;
        let Some(params) = crate::simulation::parking::validation::editor_params(manifest) else {
            return hash;
        };
        let payload = crate::simulation::parking::validation::editor_payload(&params, &[]);
        text_hash(text_hash(hash, id), &payload.to_string())
    });
    // The frozen stock's lots: places, docks behind freight gates, and no rejected anchor
    // (`PARK-07` closed: the Kenney stock rejected one on 1,029 of 1,091 buildings) but those of
    // the four named buildings, for the one named reason.
    let refused: Vec<_> = (core.allocator.buildings.iter().enumerate())
        .filter_map(|(i, b)| {
            let issues = core.parking_rejections(i);
            assert!(issues.iter().all(|issue| issue.contains(REFUSED_WAY)), "{issues:?}");
            let at = [b.center_x, b.center_y].map(|v| v.round() as i32);
            (!issues.is_empty()).then(|| (b.asset_id.as_str(), at, issues.len()))
        })
        .collect();
    assert_eq!(refused, REFUSED_LOTS);
    let lines = REFUSED_LOTS.iter().map(|(.., places)| places).sum::<usize>();
    assert_eq!(core.parking_rejection_lines().len(), lines);
    assert!(core.parking.counts().0 > 0);
    assert!(!core.parking.dock_rows().is_empty() && !core.allocator.freight_gates.is_empty());
    let digest = [lots, reasons, editor];
    // `ZONE-16`: the grid's block corners gained their cells, and corner lots their buildings.
    // `ZONE-20`: 79 of the 1104 lots stand elsewhere (a run's leftover in its middle, runs whole
    // across chunk lines) and growth fills each road side from its buildings, so the asset mix
    // and the bays changed (1925 to 1852 places); every lot is still built.
    // `TERRAIN-77`: the streets lay their carriageways a kerb step below the ground, so the bays'
    // heights move; the reasons and the editor's digests held, and against the control (`dev`
    // c4befeac9) the city's every graph and roadbed height equal to the control's less the kerb step within 1e-5 m, every other coordinate equal.
    // `TOOLS-57` TP3: the frozen Kuopio stock on banded rows; every digest moved, and no lot
    // rejects an anchor (the reasons' digest is empty).
    // `ZONE-27`: each street of a band keeps its rows to the middle, so the city's lots, and their
    // bays, moved; the reasons and the editor's digests held. The stock's LOD0 bounds
    // (`SAVE-19`) moved nothing here (the same digest with and without them).
    // `PARCEL-47`: the test stands on the parcels' city; the three values of the cells' city
    // before it, for the record: [0x1865_a15b_a2f8_6b13, 0x0, 0xbbdb_c881_8bba_e73d].
    // `ECON-44`: a factory's places are one shift's crew (machinery 4 to 6, food 10 to 8) in a
    // court 2.5 m shallower; the first value was 0xa390_9daf_7e91_45d9, the others held.
    // The fill then keeps only the factories its homes can staff, so the refused ones' bays go;
    // the first value was 0x792d_4cc6_0cac_4758, the others held.
    // `TOOLS-57` L4b: the steel mill and the electronics plant in the stock take some industrial
    // lots and add two assets to the editor's; the values were 0xaff7_a4ca_c23a_13a9 and
    // 0xbbdb_c881_8bba_e73d. Still no rejected anchor.
    // `TOOLS-74`: nine assets join the stock and a city-centre band the grid, so lots, bays and
    // the editor's assets change, and the four named buildings' reasons are the second value; the
    // values were 0x9c43_cccc_0c30_b8b6, 0x0 and 0xeb6d_279f_c02b_96a0.
    let recorded = [0xdbde_0e2e_c34d_8d04, 0x1477_9dd2_c54d_815b, 0xfa19_8bba_4d16_1872];
    assert_eq!(digest, recorded, "{digest:016x?}");
}

/// Diagnostic, not acceptance timing (`PARK-30`): the bay paint of a prepared city
/// (`METRUM_PERF_RESIDENTS`, `METRUM_PERF_CACHE`), as a load builds it (every chunk), then one
/// lot's republication alone. Prints `LOT_PAINT` with the chunks (one draw call each in range),
/// merged lines and their instances (two triangles each), places and docks painted, and the
/// milliseconds of both builds.
#[test]
#[ignore = "PARK-30 bay paint cost on a prepared city; run alone, release"]
fn lot_paint_cost_on_a_prepared_city() {
    let residents = crate::nodes::sim::core::populated_city::contract_fixtures::residents();
    let mut city = crate::nodes::sim::core::populated_city::snapshot_fixtures::load_snapshot(residents, &crate::nodes::sim::core::populated_city::contract_fixtures::cache_dir());
    let core = &mut city.core;
    core.prepare_site_queries();
    // The merged lines before they are laid on the ground.
    let segments: usize = (0..core.allocator.buildings.len())
        .map(|b| core.allocator.building_handles.handle(b).to_bits())
        .map(|handle| core.parking.paint_lines(handle, |_| true).0.len())
        .sum();
    // The load marked every lot: what a loaded game builds at its first snapshot.
    let started = std::time::Instant::now();
    core.build_lot_paint();
    let load_ms = started.elapsed().as_secs_f64() * 1000.0;
    let paint = core.parking.paint_publication();
    let chunks = paint.chunks.values().filter(|c| !c.is_empty()).count();
    let lines: usize = paint.chunks.values().map(|c| c.len()).sum::<usize>()
        / crate::simulation::parking::paint::STRIDE;
    let biggest = paint.chunks.values().map(|c| c.len()).max().unwrap_or(0)
        / crate::simulation::parking::paint::STRIDE;
    let (places, docks) = (0..core.allocator.buildings.len())
        .map(|b| core.allocator.building_handles.handle(b).to_bits())
        .fold((0, 0), |(p, d), h| {
            let parking = &core.parking;
            (p + parking.building_place_count(h), d + parking.building_docks(h).count())
        });
    // One lot repainted, as an edit of its site does: its lines, then its chunk's rows copied.
    let lot = (0..core.allocator.buildings.len())
        .map(|b| core.allocator.building_handles.handle(b).to_bits())
        .max_by_key(|&handle| core.parking.building_place_count(handle))
        .expect("a lot");
    let lot_places = core.parking.building_place_count(lot);
    core.parking.repaint_building(lot);
    let started = std::time::Instant::now();
    core.build_lot_paint();
    let edit_ms = started.elapsed().as_secs_f64() * 1000.0;
    println!(
        "LOT_PAINT residents={residents} chunks={chunks} merged_lines={segments} \
         instances={lines} triangles={} \
         biggest_chunk_lines={biggest} places={places} docks={docks} load_ms={load_ms:.2} \
         one_lot_places={lot_places} one_lot_ms={edit_ms:.3}",
        lines * 2
    );
}

#[cfg(test)]
impl SimCore {
    /// `ZONE-19`'s count: every built Driveway, those whose kerb cut reaches into a junction
    /// (the placed proof's `kerb_cut_clear_of_junctions`, applied to every asset), and the
    /// buildings with at least one such Driveway. A diagnostic over the whole city.
    pub(crate) fn junction_kerb_cuts(&self) -> [usize; 3] {
        use crate::assets::AnchorType;
        use crate::simulation::buildings::allocator::{BuildingAllocator, building_local_xz_basis};
        use crate::simulation::parking::kerb_cut_clear_of_junctions;
        use godot::prelude::Vector2;
        let mut counts = [0; 3];
        for building in &self.allocator.buildings {
            let Some(asset) = self.allocator.registry.get(&building.asset_id) else {
                continue;
            };
            let (bx, bz) = building_local_xz_basis(
                building.facing_dir,
                asset.manifest.building_frontage_forward(),
            );
            let center = Vector2::new(building.center_x, building.center_y);
            let mut any = false;
            for anchor in asset.manifest.anchors.iter() {
                if anchor.anchor_type != AnchorType::Driveway {
                    continue;
                }
                let Some(edge) = self
                    .region_graph
                    .get_edge(building.edge_idx)
                    .filter(|edge| !edge.deleted)
                else {
                    continue;
                };
                let pos = center + bx * anchor.position[0] + bz * anchor.position[2];
                let station =
                    BuildingAllocator::project_point_to_polyline_s(&edge.physical_geometry, pos);
                let width = anchor.width_m.unwrap_or(3.0);
                let clear = kerb_cut_clear_of_junctions(edge, station, width);
                counts[0] += 1;
                counts[1] += usize::from(!clear);
                any |= !clear;
            }
            counts[2] += usize::from(any);
        }
        counts
    }
}

// `ZONE-19`'s count on the cached populated city of METRUM_PERF_RESIDENTS (METRUM_PERF_CACHE):
// a branch binary loads a control's city too, its saved lots and buildings as saved.
#[test]
#[ignore = "manual ZONE-19 count on a cached populated city"]
fn count_junction_kerb_cuts_on_the_cached_city() {
    let residents = crate::nodes::sim::core::populated_city::contract_fixtures::residents();
    let city = crate::nodes::sim::core::populated_city::snapshot_fixtures::load_snapshot(residents, &crate::nodes::sim::core::populated_city::contract_fixtures::cache_dir());
    let [driveways, in_junction, buildings] = city.core.junction_kerb_cuts();
    println!(
        "JUNCTION_KERB_CUTS buildings={} lots={} driveways={driveways} in_junction={in_junction} buildings_with_one={buildings}",
        city.core.allocator.buildings.len(),
        // The buildings' land: the built parcels.
        city.core.parcels.built().len()
    );
}
