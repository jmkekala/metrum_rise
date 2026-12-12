// SPDX-License-Identifier: GPL-3.0-or-later

//! Road edits over built parcels and painted land (`PARCEL-10` round R1, `docs/parcels.md`
//! section 19.25): a road edit takes the buildings on the built parcels its new pieces cover,
//! as it takes a lot's building, the preview's count equal to the commit's; their parcels are
//! released through the one release path; the edit's undo gives them back whole, and the same
//! edit committed again takes them again; no frontage line is written by a road edit or its
//! undo (round F2; the zoned-land raster follows the parcels);
//! the buildings left along an edited road take the road their rectangle projects onto.
//! Each edit goes through the game's own entry (the road tool's commit, the bulldoze, the
//! in-place edits, the undo), beside a cell lot's house that must stand as today.

use super::*;
use crate::nodes::sim::core::RoadLandTake;
use crate::nodes::sim::core::road_preview::{RoadPreviewRequest, road_tool_snapshot_from_core};
use crate::nodes::sim::core::road_tool_context::RoadPreviewContext;
use crate::simulation::agriculture::PolygonFootprint;
use crate::simulation::buildings::allocator::LandKind;
use crate::simulation::buildings::allocator::parcel_slot_tests::{
    HOUSE, HOUSE_LEFT, left_behind, painted_town, place_at,
};
use crate::simulation::core::handles::Handle;
use crate::simulation::core::scheduler::SLOTS_PER_DAY;
use crate::simulation::economy::demand::DemandSpawnAction;
use crate::simulation::network::graph::RoadParking;
use crate::simulation::network::road_edit::RoadProfile;
use crate::simulation::network::road_types::RoadAttributes;
use crate::simulation::parcels::book::tests::check_cuts;
use crate::simulation::zoning::ZoneDensity;
use std::collections::BTreeSet;
use std::hash::{DefaultHasher, Hash, Hasher};

// The house block of the grid town (x and z from -150 to -50) and its zoning lot's centre, as in
// round G3's town: the lot is placed first, so it is taken land and the parcel houses keep off it.
const LOT_AT: (f32, f32) = (-60.0, -120.0);
// A street through the house block from its south street to its north street, a T at each end.
const THROUGH: [(f32, f32); 2] = [(-100.0, -150.0), (-100.0, -50.0)];

fn run_days(core: &mut SimCore, days: u64) {
    core.run_slots_through_for_test(core.time.absolute_slot() + days * SLOTS_PER_DAY);
    core.adopt_pending_cell_lots();
}

// A house on a zoning lot made at `(x, z)`, as today's growth places one (round G1b's helper).
fn house_on_lot(core: &mut SimCore, (x, z): (f32, f32)) -> usize {
    let residential = (core.zoning.profiles)
        .runtime_id_for_zone_density(ZoneType::Residential, ZoneDensity::Low)
        .unwrap();
    let lot = (core.zoning)
        .place_or_rezone_default_parcel_at(x, z, residential, &core.region_graph)
        .expect("a lot");
    let placed = core.allocator.execute_demand_spawn_action(
        &DemandSpawnAction {
            parcel_id: lot.into(),
            asset_id: HOUSE_LEFT.into(),
        },
        &mut core.zoning,
        &core.region_graph,
        &core.transit_network.roadbed,
        &core.heightmap,
        core.demand.runtime_catalog(),
        core.demand.runtime_tuning(),
    );
    core.publish_pending_building_site_changes();
    core.rebuild_building_entrances_internal();
    placed.expect("a house on a zoning lot")
}

fn handle_bits(core: &SimCore, index: usize) -> u64 {
    core.allocator.building_handles.handle(index).to_bits()
}

fn index_of(core: &SimCore, bits: u64) -> Option<usize> {
    core.allocator
        .building_handles
        .resolve(Handle::from_bits(bits))
}

// The grid town with the cell lot's house and `houses` houses on parcels of the house block,
// settled two days so they are built and lived in. Returns the town, the lot house's handle
// bits and the parcel houses' built ids.
fn town(houses: u64) -> (SimCore, u64, Vec<u64>) {
    let mut core = painted_town();
    let lot = house_on_lot(&mut core, LOT_AT);
    let lot = handle_bits(&core, lot);
    let mut built = Vec::new();
    for key in 0..houses {
        let Ok(index) = place_at(&mut core, HOUSE, (-100.0, -100.0), key) else {
            break;
        };
        let LandKind::Built(id) = core.allocator.buildings[index].parcel_id.kind() else {
            panic!("a parcel house stands on a built parcel");
        };
        built.push(id);
    }
    core.adopt_pending_cell_lots();
    run_days(&mut core, 2);
    // a family of two in every house, so a taken house has residents to give back
    let homes: Vec<usize> = std::iter::once(lot)
        .chain(
            built
                .iter()
                .map(|id| core.allocator.parcel_buildings[id].to_bits()),
        )
        .filter_map(|bits| index_of(&core, bits))
        .collect();
    for home in homes {
        move_in(&mut core, home);
    }
    (core, lot, built)
}

// A family of two moves into `home` (the road-over-zoning tests' helper).
fn move_in(core: &mut SimCore, home: usize) {
    use crate::simulation::economy::agents::{
        household_age_composition, household_member_age_group,
    };
    use crate::simulation::economy::definitions::{
        load_runtime_economy_catalog, load_runtime_economy_tuning,
    };
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = load_runtime_economy_tuning().unwrap();
    let composition = household_age_composition(home, core.households.households.len(), 2);
    let household =
        (core.households).admit_immigrant_household(&catalog, &tuning, home, 2, composition);
    core.allocator.claim_vacancy(home);
    let building = &core.allocator.buildings[home];
    let (x, z) = (building.center_x, building.center_y);
    for member in 0..2 {
        let age = household_member_age_group(home, household, member, 2);
        let agent = (core.agents).spawn_housed_agent_with_age_group(home, x, z, age);
        core.agents.assign_household_id(agent, household);
    }
}

// The frontage lines' hash, ids included but not the counter, which an undo does not take back
// (round F2: what a road edit must never write; the zoned-land raster is derived from the
// parcels and moves with them).
fn raster_hash(core: &SimCore) -> u64 {
    let mut h = DefaultHasher::new();
    for line in core.parcels.lines().iter() {
        line.hash(&mut h);
    }
    h.finish()
}

// The zoned-land raster's hash: every held chunk's bytes, by chunk.
fn zoned_land_hash(core: &SimCore) -> u64 {
    let raster = core.parcels.raster();
    let mut h = DefaultHasher::new();
    for chunk in raster.chunks() {
        chunk.hash(&mut h);
        raster.chunk_bytes(chunk).unwrap().hash(&mut h);
    }
    h.finish()
}

// The book's built parcels as bar R1-2 compares them: ids, polygons, rectangles, generations,
// the release counts, the counter, and supply's owner slots of free land by key.
fn book_hash(core: &mut SimCore) -> String {
    core.adopt_pending_cell_lots();
    let built = core.parcels.built();
    let records: Vec<_> = (built.iter())
        .map(|(id, record)| (id, record.clone(), built.site(id).copied()))
        .collect();
    let releases: Vec<_> = built.release_counts().collect();
    let owners = core.demand.saved_parcel_owners();
    let mut held: Vec<(u64, u8)> = (owners.held.iter())
        .map(|&(_, key, land_use)| (key, land_use.id()))
        .collect();
    held.sort_unstable();
    format!(
        "{records:?} releases {releases:?} next {} owners {held:?}",
        built.next_id()
    )
}

// Everything bar R1-2 compares, each part as text: round G3's comparison (round G1b's
// `left_behind`: the semantic fingerprint but the clock, record and treasury, the building
// index, the entrances, the sites, the book's built parcels, taken land and free parcels), the
// yards laid, the book's hash and the raster's hash.
fn city(core: &mut SimCore) -> Vec<String> {
    core.adopt_pending_cell_lots();
    let base = format!("{:?}", left_behind(core));
    let edits = &core.vegetation_edits;
    let yards: Vec<(u64, u32)> = (edits.yard_hedges().chain(edits.yard_planting()))
        .map(|(key, _)| *key)
        .collect();
    vec![
        base,
        format!("yards {yards:?}"),
        book_hash(core),
        format!("lines {:016x}", raster_hash(core)),
        format!("zoned land {:016x}", zoned_land_hash(core)),
    ]
}

// Compares two lists of parts, naming the first difference within a part.
fn assert_same(a: &[String], b: &[String], what: &str) {
    for (i, (x, y)) in a.iter().zip(b).enumerate() {
        if x != y {
            let at = (x.bytes().zip(y.bytes()))
                .position(|(p, q)| p != q)
                .unwrap_or(0);
            let from = at.saturating_sub(200);
            panic!(
                "{what}: part {i} differs at {at}\n left: ...{}\nright: ...{}",
                &x[from..(at + 200).min(x.len())],
                &y[from..(at + 200).min(y.len())]
            );
        }
    }
    assert_eq!(a.len(), b.len());
}

fn stroke(core: &SimCore, points: &[(f32, f32)]) -> Vec<Vector3> {
    (points.iter())
        .map(|&(x, z)| Vector3::new(x, core.heightmap.sample_height_world(x, z), z))
        .collect()
}

// A 1 + 1 stroke as the road tool asks for it.
fn request(surface_generation: u64, points: &[Vector3]) -> RoadPreviewRequest {
    RoadPreviewRequest {
        surface_generation,
        points: points.to_vec(),
        fwd_lanes: 1,
        bkw_lanes: 1,
        snap_to_existing_roads: true,
        profile: RoadProfile::FollowGround,
        median: None,
        parking: RoadParking::NONE,
        attributes: RoadAttributes::DEFAULT,
    }
}

// The road tool's context as the simulation publishes it: the view and the land it takes.
fn tool_context(core: &mut SimCore) -> RoadPreviewContext {
    core.adopt_pending_cell_lots();
    core.precompute_road_mesh_data();
    core.refresh_road_terrain_inputs();
    core.allocator
        .prepare_building_site_query_index(core.config.zone_cell_m);
    let view = road_tool_snapshot_from_core(core).expect("current roadbed");
    let mut context = RoadPreviewContext::capture(view);
    context.land = core.current_road_tool_land();
    context
}

// The hover preview's take of `points`, off the core, as the road tool shows it.
fn preview_take(core: &mut SimCore, points: &[Vector3]) -> RoadLandTake<u64> {
    let mut context = tool_context(core);
    let request = request(context.view.surface_generation, points);
    let preview = context.preview_road(request);
    preview.pieces.expect("the stroke compiles").take
}

// Commits one stroke through the player's path and returns its rejection reason, empty when
// it was committed; the book and lots adopted and the edit published as a frame does.
fn commit(core: &mut SimCore, points: &[Vector3]) -> String {
    core.precompute_road_mesh_data();
    let outcome = core.commit_road(
        RoadCommitRequest {
            points: points.to_vec(),
            fwd_lanes: 1,
            bkw_lanes: 1,
            snap_to_existing_roads: true,
            profile: RoadProfile::FollowGround,
            median: None,
            parking: RoadParking::NONE,
            attributes: RoadAttributes::DEFAULT,
            preview: None,
        },
        std::time::Instant::now(),
        Default::default(),
    );
    core.adopt_pending_cell_lots();
    core.finalize_network_render_products();
    core.adopt_pending_cell_lots();
    outcome.rejection_reason
}

// Undoes the newest edit as Ctrl+Z does, then publishes as a frame does.
fn undo(core: &mut SimCore) -> bool {
    let undone = core.undo_action_internal();
    core.finalize_network_render_products();
    core.adopt_pending_cell_lots();
    undone
}

// The built parcels whose contact interior the published roadbed's ground pieces overlap, by a
// scan of every built parcel against every piece in its box (no index of the take): bar R1-1's
// check of the take by geometry.
fn built_under_roads(core: &SimCore) -> BTreeSet<u64> {
    let roadbed = &core.transit_network.roadbed;
    let mut under = BTreeSet::new();
    let mut pieces = Vec::new();
    for (id, record) in core.parcels.built().iter() {
        let interior =
            crate::nodes::sim::core::road_edit_plan::built_parcel_contact_interior(&record.polygon);
        let polygon = PolygonFootprint::from_precise_slice(&interior);
        let bounds = [polygon.min.x, polygon.min.y, polygon.max.x, polygon.max.y].map(f64::from);
        roadbed.grounded_pieces_in_bounds(bounds, &mut pieces);
        let covered = pieces.iter().any(|&piece| {
            roadbed.piece_mesh(piece).is_some_and(|mesh| {
                mesh.any_top_triangle_in_bounds(bounds, |triangle| {
                    let points = mesh.triangle_points(triangle).map(|p| [p.x, p.z]);
                    polygon.overlaps_precise_points(&points)
                })
            })
        });
        if covered {
            under.insert(id);
        }
    }
    under
}

// The built id of the building with handle bits `bits`.
fn built_of(core: &SimCore, bits: u64) -> u64 {
    let index = index_of(core, bits).expect("standing");
    match core.allocator.buildings[index].parcel_id.kind() {
        LandKind::Built(id) => id,
        other => panic!("land {other:?}"),
    }
}

// The parcel buildings standing, by built id, with their land id's raw bits.
fn parcel_buildings(core: &SimCore) -> BTreeSet<u64> {
    core.allocator.parcel_buildings.keys().copied().collect()
}

/// Bars R1-1, R1-2 and R1-5 for a new stroke: through the house block of the grid town, built
/// with houses on parcels beside a cell lot's house. The hover preview, off the core, takes
/// exactly the buildings and built parcels the commit takes, and those are exactly the built
/// parcels the new road's ground pieces cover (a scan of every built parcel against the
/// published roadbed); their parcels are released and the book's cache equals cuts from nothing
/// with both kernel checks clean; the lot's house stands; the paint is never written. Undo gives
/// back the city of before (round G3's comparison, the yards, the book's hash and the raster's),
/// residents and jobs included; the same stroke committed again takes the same built parcels.
#[test]
fn a_stroke_takes_the_built_parcels_it_covers_and_its_undo_gives_them_back() {
    let (mut core, lot, built) = town(10);
    // five houses on generated plots (`PARCEL-13` round P13c; six authored): the sixth parcel
    // of the cut in force takes its recipe rectangle on the block's corner chord, its drive
    // 4.75 m off the curb (`DrivewayOffStreet`)
    assert!(built.len() >= 5, "houses on parcels: {built:?}");
    let before = city(&mut core);
    let paint = raster_hash(&core);
    let residents: usize = (built.iter())
        .map(|id| {
            let index = core
                .allocator
                .building_handles
                .resolve(core.allocator.parcel_buildings[id]);
            core.allocator.buildings[index.unwrap()].occupancy as usize
        })
        .sum();
    assert!(residents > 0, "the parcel houses are lived in");
    let points = stroke(&core, &THROUGH);

    // The preview's take, off the core.
    let preview = preview_take(&mut core, &points);
    assert!(!preview.built.is_empty(), "the stroke covers built parcels");
    assert!(preview.built.len() < built.len(), "and not all of them");
    let previewed: BTreeSet<u64> = (preview.buildings.iter())
        .map(|&bits| built_of(&core, bits))
        .collect();
    assert_eq!(
        previewed,
        preview.built.iter().copied().collect(),
        "the preview counts one building a built parcel"
    );

    assert_eq!(commit(&mut core, &points), "");
    let standing = parcel_buildings(&core);
    let taken: BTreeSet<u64> = built
        .iter()
        .copied()
        .filter(|id| !standing.contains(id))
        .collect();
    assert_eq!(
        taken,
        preview.built.iter().copied().collect(),
        "the commit takes what the preview showed"
    );
    // By geometry: the taken are exactly the built parcels the new road covers.
    let mut after_roads = built_under_roads(&core);
    assert!(
        after_roads.is_empty(),
        "no built parcel is left under a road"
    );
    for id in &taken {
        assert!(
            core.parcels.built().get(*id).is_none(),
            "built parcel {id} released"
        );
    }
    // The released land, as it stood, lies under the road: undo shows it below.
    assert!(index_of(&core, lot).is_some(), "the lot's house stands");
    crate::simulation::parcels::book::tests::check(&mut core, "after the stroke");
    check_cuts(&core.parcels);
    assert_eq!(raster_hash(&core), paint, "the stroke wrote no line");
    assert_attached(&mut core, "after the stroke");

    // Undo: the city of before.
    assert!(undo(&mut core), "the stroke's undo");
    after_roads = built_under_roads(&core);
    assert!(after_roads.is_empty());
    crate::simulation::parcels::book::tests::check(&mut core, "after the undo");
    check_cuts(&core.parcels);
    assert_same(&city(&mut core), &before, "the stroke's undo");
    assert_eq!(parcel_buildings(&core), built.iter().copied().collect());

    // The same stroke again takes the same built parcels.
    assert_eq!(commit(&mut core, &points), "");
    let standing = parcel_buildings(&core);
    let again: BTreeSet<u64> = built
        .iter()
        .copied()
        .filter(|id| !standing.contains(id))
        .collect();
    assert_eq!(again, taken, "committed again, the stroke takes the same");
    assert_eq!(raster_hash(&core), paint);
    // The built parcels taken lay where the new road now stands.
    assert!(undo(&mut core));
    assert_same(&city(&mut core), &before, "the second undo");
    eprintln!(
        "PARCEL_ROAD stroke: {} built parcels, {} taken, {residents} residents in the town's parcel houses",
        built.len(),
        taken.len()
    );
}

// Sets `edge`'s lanes to `lanes` each way, keeping its attributes, through Road Properties'
// commit; the edit published as the bridge publishes it.
fn widen(core: &mut SimCore, edge: usize, lanes: u8) -> bool {
    let attributes = RoadAttributes::of_edge(core.region_graph.edge(edge));
    let applied = core.set_edge_cross_section_internal(
        edge as i32,
        lanes,
        lanes,
        None,
        RoadParking::NONE,
        attributes,
    );
    core.finalize_network_render_products();
    core.adopt_pending_cell_lots();
    applied
}

/// Bars R1-1, R1-2 and R1-5 for an in-place edit (`ZONE-10`): the house block's south street
/// widened from one lane each way to two. Road Properties' verdict, read on the core before the
/// commit, counts exactly the buildings the commit takes, and calls the demolition undoable when
/// only buildings on built parcels go; those are the built parcels the wider pieces cover;
/// nothing is left under a road, the cache equals cuts from nothing, no paint is written. Undo
/// gives back the city of before; the same widening again takes the same.
#[test]
fn a_widening_takes_the_built_parcels_it_covers_and_its_undo_gives_them_back() {
    let (mut core, lot, built) = town(10);
    let before = city(&mut core);
    let paint = raster_hash(&core);
    let south = crate::simulation::parcels::book::tests::edge_between(
        &core,
        (-150.0, -150.0),
        (-50.0, -150.0),
    );
    let attributes = RoadAttributes::of_edge(core.region_graph.edge(south));
    let verdict = core
        .preview_edge_cross_section_internal(
            south as i32,
            2,
            2,
            None,
            RoadParking::NONE,
            attributes,
        )
        .expect("the widening is allowed");
    assert!(
        !verdict.take.built.is_empty(),
        "the widening covers built parcels"
    );
    assert_eq!(verdict.buildings_removed, verdict.take.built.len());
    assert!(!verdict.demolition_permanent, "the undo gives them back");
    assert!(widen(&mut core, south, 2), "the widening");
    let standing = parcel_buildings(&core);
    let taken: BTreeSet<u64> = built
        .iter()
        .copied()
        .filter(|id| !standing.contains(id))
        .collect();
    assert_eq!(taken, verdict.take.built.iter().copied().collect());
    assert!(
        built_under_roads(&core).is_empty(),
        "no built parcel left under a road"
    );
    assert!(index_of(&core, lot).is_some(), "the lot's house stands");
    crate::simulation::parcels::book::tests::check(&mut core, "after the widening");
    check_cuts(&core.parcels);
    assert_eq!(raster_hash(&core), paint, "the widening wrote no line");
    assert_attached(&mut core, "after the widening");
    assert!(undo(&mut core), "the widening's undo");
    assert_same(&city(&mut core), &before, "the widening's undo");
    let south = crate::simulation::parcels::book::tests::edge_between(
        &core,
        (-150.0, -150.0),
        (-50.0, -150.0),
    );
    assert!(widen(&mut core, south, 2), "the widening again");
    let standing = parcel_buildings(&core);
    let again: BTreeSet<u64> = built
        .iter()
        .copied()
        .filter(|id| !standing.contains(id))
        .collect();
    assert_eq!(again, taken, "widened again, the same are taken");
    eprintln!(
        "PARCEL_ROAD widening: {} built parcels, {} taken",
        built.len(),
        taken.len()
    );
}

// Bar R1-4 for every building on a built parcel: its attachment names a live edge and a side
// that takes buildings; its entrance stands on that road and side with a foot lane; deriving
// every attachment again changes none (the attachment is the projection a placement on these
// roads from nothing makes); the entrance cache equals one rebuilt whole; a car route reaches
// both ends of its road from the town's far corner.
fn assert_attached(core: &mut SimCore, when: &str) {
    use crate::simulation::network::types::TransitFlags;
    core.adopt_pending_cell_lots();
    let again = core.allocator.rederive_parcel_attachments(
        &core.parcels,
        &core.region_graph,
        None,
        core.config.zone_cell_m,
    );
    assert!(
        again.is_empty(),
        "{when}: the attachments are the projection's: {again:?}"
    );
    let entrances = format!("{:?}", core.allocator.entrances);
    core.allocator
        .rebuild_entrance_cache(&core.region_graph, &core.transit_network.lane_system);
    assert_eq!(
        format!("{:?}", core.allocator.entrances),
        entrances,
        "{when}: the entrance cache equals one rebuilt whole"
    );
    core.transit_network
        .rebuild_cch_and_check(&core.region_graph);
    let graph = &core.region_graph;
    let far = (0..graph.node_count() as u32)
        .filter(|&n| {
            (n as usize) < graph.node_adjacency_count()
                && graph
                    .node_adjacency(n)
                    .iter()
                    .any(|&e| !graph.edge(e).deleted)
        })
        .min_by(|&p, &q| {
            let d = |n: u32| (graph.node(n).pos.x - 150.0).hypot(graph.node(n).pos.z - 150.0);
            d(p).total_cmp(&d(q))
        })
        .unwrap();
    for (&id, &handle) in &core.allocator.parcel_buildings {
        let index = core.allocator.building_handles.resolve(handle).unwrap();
        let b = &core.allocator.buildings[index];
        let edge = graph.get_edge(b.edge_idx).filter(|edge| !edge.deleted);
        assert!(
            edge.is_some(),
            "{when}: built parcel {id} names a live edge"
        );
        assert!(
            graph.takes_buildings(b.edge_idx, b.side),
            "{when}: {id} on a side with a sidewalk"
        );
        let entrance = &core.allocator.entrances[index];
        assert_eq!(
            (entrance.edge_idx, entrance.side),
            (b.edge_idx, b.side),
            "{when}: {id}'s door"
        );
        assert!(entrance.foot_lane_fwd != usize::MAX || entrance.foot_lane_bkw != usize::MAX);
        let road = graph.edge(b.edge_idx);
        for node in [road.start_node, road.end_node] {
            let node = graph.get_valid_node(node);
            let path = (core.transit_network.cch_graph).find_path(
                far,
                node,
                usize::MAX,
                usize::MAX,
                graph,
                TransitFlags::CAR,
            );
            assert!(path.is_some(), "{when}: a route to {id}'s road");
        }
    }
}

// The attachment of every building on a built parcel, by built id, as bits.
fn attachments(core: &SimCore) -> Vec<(u64, usize, i8, u32, u32)> {
    (core.allocator.parcel_buildings.iter())
        .map(|(&id, &handle)| {
            let b =
                &core.allocator.buildings[core.allocator.building_handles.resolve(handle).unwrap()];
            (
                id,
                b.edge_idx,
                b.side,
                b.frontage_t.to_bits(),
                b.side_offset.to_bits(),
            )
        })
        .collect()
}

/// Bar R1-4: the house block's houses on parcels through a split of their street (a side street
/// joined to its far side), a merge (that side street bulldozed, its junction dissolved), the
/// split's undo, and a reversal (the street bulldozed and drawn again the other way): every
/// building on a built parcel left standing is attached by the projection, its door on its road,
/// its entrance as a whole rebuild derives it, a route to its road; each undo puts every
/// attachment back as it was, bit for bit, and the town as it was. Paint is never written.
#[test]
fn buildings_on_parcels_follow_their_road_through_split_merge_and_reversal() {
    let (mut core, _, built) = town(10);
    let paint = raster_hash(&core);
    let before = city(&mut core);
    let attached = attachments(&core);
    assert_attached(&mut core, "built");
    // Split: a side street from the south joins the house block's south street.
    let side = stroke(&core, &[(-100.0, -200.0), (-100.0, -150.0)]);
    assert_eq!(commit(&mut core, &side), "");
    assert_eq!(
        parcel_buildings(&core),
        built.iter().copied().collect(),
        "the split takes none"
    );
    let split = attachments(&core);
    assert_ne!(split, attached, "the split renamed the street of some");
    assert_attached(&mut core, "after the split");
    assert_eq!(raster_hash(&core), paint);
    // Merge: the side street bulldozed; its junction dissolves into one street again.
    let stub = crate::simulation::parcels::book::tests::edge_between(
        &core,
        (-100.0, -200.0),
        (-100.0, -150.0),
    );
    assert!(
        core.bulldoze_road_edge_for_test(stub),
        "the side street bulldozed"
    );
    core.finalize_network_render_products();
    core.adopt_pending_cell_lots();
    assert_eq!(
        parcel_buildings(&core),
        built.iter().copied().collect(),
        "the merge takes none"
    );
    assert_attached(&mut core, "after the merge");
    assert_eq!(raster_hash(&core), paint);
    // Each undo gives the attachments of before it.
    assert!(undo(&mut core), "the merge's undo");
    assert_eq!(attachments(&core), split, "the merge's undo");
    assert_attached(&mut core, "after the merge's undo");
    assert!(undo(&mut core), "the split's undo");
    assert_eq!(attachments(&core), attached, "the split's undo");
    assert_same(&city(&mut core), &before, "the split's undo");
    // Reversal: the south street bulldozed and drawn again from east to west.
    let south = crate::simulation::parcels::book::tests::edge_between(
        &core,
        (-150.0, -150.0),
        (-50.0, -150.0),
    );
    assert!(
        core.bulldoze_road_edge_for_test(south),
        "the south street bulldozed"
    );
    core.finalize_network_render_products();
    core.adopt_pending_cell_lots();
    let kept = parcel_buildings(&core).len();
    assert_attached(&mut core, "after the street's removal");
    let reversed = stroke(&core, &[(-50.0, -150.0), (-150.0, -150.0)]);
    assert_eq!(commit(&mut core, &reversed), "");
    assert_eq!(
        parcel_buildings(&core).len(),
        kept,
        "the street drawn again takes none"
    );
    assert_attached(&mut core, "after the street drawn the other way");
    assert_eq!(raster_hash(&core), paint);
    assert!(undo(&mut core), "the reversed street's undo");
    assert!(undo(&mut core), "the removal's undo");
    assert_attached(&mut core, "after both undos");
    // A removal's undo builds the street's lanes again under new lane ids (today's road undo),
    // so the entrances name other lanes: the attachments are compared, not the whole city.
    assert_eq!(attachments(&core), attached, "both undos");
    eprintln!(
        "PARCEL_ROAD attachments: {} built, split renamed {} attachments, {kept} kept through the street's removal",
        built.len(),
        split.iter().zip(&attached).filter(|(a, b)| a != b).count()
    );
}

/// Bar R1-2 interleaved on the one undo stack: a line step (houses zoned on the industry block by
/// the block gesture's lines, round F2, its zoning erased first since round F7), the stroke through the house block, and a cell edit (the
/// lot's cells erased with the cell tool), undone newest first to the town of before, each undo
/// a step back; then the line step's redo and the stroke committed again, which takes the same
/// built parcels as the first time. The lines' hash moves only with the line step and its undo
/// and redo.
#[test]
fn road_undo_interleaves_with_paint_and_cell_edits_on_one_stack() {
    use crate::simulation::parcels::land_use::LandUse;
    use crate::simulation::parcels::frontage::LineValue;
    use crate::simulation::zoning::cells::CellSelectionShape;
    let (mut core, _, built) = town(10);
    // round F7: a Block click no longer rewrites zoned frontage, so the block's zoning is erased
    // first with the Block control (unchanged: every run not kept empty), part of the town; the
    // line step then zones the block whole, as it did over the zoning before
    crate::simulation::parcels::book::tests::fill(&mut core, LineValue::Erase, -100.0, 0.0);
    core.adopt_pending_cell_lots();
    let before = city(&mut core);
    let paint = raster_hash(&core);
    let points = stroke(&core, &THROUGH);
    crate::simulation::parcels::book::tests::fill(
        &mut core,
        LineValue::Land(LandUse::ResidentialLow),
        -100.0,
        0.0,
    );
    core.adopt_pending_cell_lots();
    let painted = city(&mut core);
    let repainted = raster_hash(&core);
    assert_ne!(repainted, paint, "the line step zoned");
    assert_eq!(commit(&mut core, &points), "");
    let standing = parcel_buildings(&core);
    let taken: BTreeSet<u64> = built
        .iter()
        .copied()
        .filter(|id| !standing.contains(id))
        .collect();
    assert!(!taken.is_empty());
    assert_eq!(raster_hash(&core), repainted, "the stroke wrote no line");
    let stroked = city(&mut core);
    // cells painted for houses with the cell tool on the far side of the town's north street
    let residential = (core.zoning.profiles)
        .runtime_id_for_zone_density(ZoneType::Residential, ZoneDensity::Low)
        .unwrap();
    let shape = CellSelectionShape::Brush { radius_m: 12.0 };
    let path = [DVec2::new(0.0, 160.0), DVec2::new(40.0, 160.0)];
    let selection = core.preview_cell_selection_internal(shape, &path);
    let cells = core.apply_cell_selection_internal(&selection, residential);
    core.adopt_pending_cell_lots();
    assert_eq!(raster_hash(&core), repainted, "a cell edit writes no line");
    if cells {
        assert!(undo(&mut core), "the cell edit's undo");
        assert_same(&city(&mut core), &stroked, "the cell edit's undo");
    }
    assert!(undo(&mut core), "the stroke's undo");
    assert_same(&city(&mut core), &painted, "the stroke's undo");
    assert!(undo(&mut core), "the line step's undo");
    assert_same(&city(&mut core), &before, "the line step's undo");
    assert_eq!(raster_hash(&core), paint);
    // redo the gesture, then the stroke again
    assert!(core.redo_terrain_action_internal(), "the line step's redo");
    core.adopt_pending_cell_lots();
    assert_eq!(raster_hash(&core), repainted);
    assert_eq!(commit(&mut core, &points), "");
    let standing = parcel_buildings(&core);
    let again: BTreeSet<u64> = built
        .iter()
        .copied()
        .filter(|id| !standing.contains(id))
        .collect();
    assert_eq!(again, taken, "the stroke committed again takes the same");
    assert_same(&city(&mut core), &stroked, "the stroke again");
    eprintln!(
        "PARCEL_ROAD interleaved: cell edit applied {cells}, {} taken",
        taken.len()
    );
}

/// Bar R1-5 and step 6, paint under a road: a road drawn from the grid into the painted large
/// land west of it, then removed. The raster's hash never moves, through the stroke, its
/// removal and both undos; after each, the book's blocks and free parcels equal cuts from
/// nothing (its paint counts follow the road land by the book's own paths: the land under the
/// road is in no block), and with the road gone the free parcels are those of before it.
#[test]
fn paint_under_a_road_stays_and_counts_again_when_the_road_goes() {
    let mut core = painted_town();
    let paint = raster_hash(&core);
    let free_before = city(&mut core);
    let points = stroke(&core, &[(-150.0, -100.0), (-260.0, -100.0)]);
    assert_eq!(commit(&mut core, &points), "");
    assert_eq!(raster_hash(&core), paint, "the stroke wrote no line");
    crate::simulation::parcels::book::tests::check(&mut core, "the road over paint");
    check_cuts(&core.parcels);
    assert_ne!(
        city(&mut core),
        free_before,
        "the road changed the free parcels"
    );
    let road = crate::simulation::parcels::book::tests::edge_between(
        &core,
        (-150.0, -100.0),
        (-260.0, -100.0),
    );
    assert!(core.bulldoze_road_edge_for_test(road), "the road removed");
    core.finalize_network_render_products();
    core.adopt_pending_cell_lots();
    assert_eq!(raster_hash(&core), paint, "the removal wrote no line");
    crate::simulation::parcels::book::tests::check(&mut core, "the road removed");
    check_cuts(&core.parcels);
    // With the road gone the paint under it counts again: the town's parcels as before. The
    // book's part names no release; the city's parts are compared whole.
    assert_same(&city(&mut core), &free_before, "the road removed");
    assert!(undo(&mut core), "the removal's undo");
    assert_eq!(raster_hash(&core), paint, "an undo writes no line");
    crate::simulation::parcels::book::tests::check(&mut core, "the removal undone");
    assert!(undo(&mut core), "the stroke's undo");
    assert_eq!(raster_hash(&core), paint, "an undo writes no line");
    crate::simulation::parcels::book::tests::check(&mut core, "the stroke undone");
    assert_same(&city(&mut core), &free_before, "the stroke undone");
}

/// Bar R1-6 by counters: the stroke's take on the live core reads, for each of its new pieces,
/// the built parcels the book's cell index holds in the world cells the piece's box touches, and
/// tests only those whose box meets the piece's; a scan of every built parcel against the pieces'
/// boxes gives the same two counts. With houses on parcels added on the painted large land west
/// of the grid (none, a few, twice as many) the take is the same, and the counts grow only by
/// the parcels the pieces' boxes and cells reach: the plan's cost follows the stroke.
#[test]
fn a_strokes_take_reads_the_built_parcels_near_its_pieces() {
    use crate::nodes::sim::core::RoadEditPlan;
    use crate::nodes::sim::core::road_edit_plan::{TAKE_READS, box_mm, polygon_box_meets};
    let mut rows = Vec::new();
    for extra in [0, 4, 8] {
        let (mut core, _, built) = town(10);
        assert!(built.len() >= 5);
        let mut placed = 0;
        for key in 0..extra {
            if place_at(&mut core, HOUSE, (-180.0, -100.0), 100 + key).is_ok() {
                placed += 1;
            }
        }
        core.adopt_pending_cell_lots();
        let points = stroke(&core, &THROUGH);
        let mut context = tool_context(&mut core);
        let plan = RoadEditPlan::compile_from(
            &context.view.terrain,
            &context.replica,
            &context.view.roadbed,
            &*context.land.clone(),
            request(context.view.surface_generation, &points),
        );
        TAKE_READS.with(|reads| reads.set([0; 2]));
        let (take, scan) = context
            .with_plan_pieces(&plan, |(installed, replaced)| {
                // the scan: every built parcel against each piece's box and world cells
                let book = &core.parcels;
                let world = book.world();
                let mut scan = [0u64; 2];
                for mesh in installed {
                    let [x0, z0, x1, z1] = mesh.bounds_xz();
                    let lo = Vector2::new(x0 as f32, z0 as f32);
                    let hi = Vector2::new(x1 as f32, z1 as f32);
                    let (min, max) = (
                        Vector2::new(lo.x.next_down(), lo.y.next_down()),
                        Vector2::new(hi.x.next_up(), hi.y.next_up()),
                    );
                    let b = box_mm(min, max);
                    let (c0, c1) = (world.cell_of([b[0], b[1]]), world.cell_of([b[2], b[3]]));
                    for (_, record) in book.built().iter() {
                        let mut p = [i64::MAX, i64::MAX, i64::MIN, i64::MIN];
                        for v in &record.polygon {
                            p = [
                                p[0].min(v[0]),
                                p[1].min(v[1]),
                                p[2].max(v[0]),
                                p[3].max(v[1]),
                            ];
                        }
                        let (p0, p1) = (world.cell_of([p[0], p[1]]), world.cell_of([p[2], p[3]]));
                        let cells = p0.0 <= c1.0 && c0.0 <= p1.0 && p0.1 <= c1.1 && c0.1 <= p1.1;
                        scan[0] += u64::from(cells);
                        scan[1] += u64::from(polygon_box_meets(&record.polygon, b));
                    }
                }
                (RoadLandTake::in_core(&core, installed, replaced), scan)
            })
            .expect("the stroke compiles");
        let counted = TAKE_READS.with(|reads| reads.get());
        assert_eq!(
            counted, scan,
            "the take reads what the pieces' cells and boxes reach"
        );
        rows.push((
            placed,
            core.parcels.built().len(),
            counted,
            take.built.clone(),
        ));
    }
    eprintln!(
        "PARCEL_ROAD locality (extra houses, built parcels, [read, tested], taken): {rows:?}"
    );
    for (placed, _, _, take) in &rows {
        assert_eq!(take, &rows[0].3, "the take is the same ({placed} more)");
    }
    assert!(rows[2].0 > 0, "houses were added beside the town");
}

/// Step 2's no-build flag (`PARCEL-06` round W1's tap): set on the house block's south street,
/// it takes no land, so no built parcel by cover; the houses on parcels that front it lose the
/// side they stood on and go as a lot's house on that side goes (the editing path's
/// maintenance, round G3), their parcels released; the others stand attached by projection.
/// No paint is written; the book's cache equals cuts from nothing.
#[test]
fn the_no_build_flag_takes_no_land_and_its_road_sides_buildings_go_as_a_lots() {
    let (mut core, _, built) = town(10);
    let paint = raster_hash(&core);
    let south = crate::simulation::parcels::book::tests::edge_between(
        &core,
        (-150.0, -150.0),
        (-50.0, -150.0),
    );
    let fronting: BTreeSet<u64> = (core.allocator.parcel_buildings.iter())
        .filter(|&(_, &handle)| {
            let index = core.allocator.building_handles.resolve(handle).unwrap();
            core.allocator.buildings[index].edge_idx == south
        })
        .map(|(&id, _)| id)
        .collect();
    core.set_no_building_spawn_internal(south as i32, true);
    core.finalize_network_render_products();
    core.adopt_pending_cell_lots();
    let standing = parcel_buildings(&core);
    let gone: BTreeSet<u64> = built
        .iter()
        .copied()
        .filter(|id| !standing.contains(id))
        .collect();
    assert!(!fronting.is_empty(), "a house fronts the street");
    assert_eq!(
        gone, fronting,
        "the houses on the flagged side go, and only they"
    );
    assert_eq!(raster_hash(&core), paint, "the flag wrote no line");
    crate::simulation::parcels::book::tests::check(&mut core, "the flag");
    check_cuts(&core.parcels);
    for id in &gone {
        assert!(
            core.parcels.built().get(*id).is_none(),
            "{id} released with its building"
        );
    }
    assert_attached(&mut core, "after the flag");
    eprintln!(
        "PARCEL_ROAD no-build: {} fronting the street, {} gone ({gone:?} of {fronting:?})",
        fronting.len(),
        gone.len()
    );
}

// Round R1b: the cost of a take (step 1), its record (step 5).
mod take_cost;
// Round R1b: a batch's undo (step 2), the edit kinds round R1 left untested (step 3).
mod edit_kinds;
// `PARCEL-31`: a street's removal and a stroke's undo over built parcels.
mod street_undo;
// Round PF3: the undo of a take with houses runs no window of the world's zoned land.
mod undo_windows;
