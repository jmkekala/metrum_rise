// SPDX-License-Identifier: GPL-3.0-or-later

//! Houses round a turning circle (`ROAD-149`, round CL3a): growth fills every lot on a rim, by
//! hand every lot takes a house, each attached at the road's end and facing the disc with its
//! parking places, its drive carried on to the rim and its border open there; a resident's car, a
//! walker and a delivery truck come and go without driving the loop, drawn on the disc and the
//! lot's own drive; on a slope the drive meets the rim as an ordinary house's meets its street; and
//! an edit elsewhere, a save and a day at 32x leave it so.

use super::placing_fixtures::{block_with_a_side_street_of, place, publish};
use super::*;
use crate::nodes::sim::core::frame::FRAME_DT_S;
use crate::nodes::sim::core::scenario::save_fixtures::save_and_load;
use crate::nodes::sim::core::street_scene::{grow_full, place_on_free_parcel, register_entries};
use crate::assets::test_pack::test_pack_entries;
use crate::nodes::sim::core::tests::building_site_terrain::setback_ramps_fixtures::polygon_distance;
use crate::nodes::sim::core::tests::road_over_zoning_fixtures::assert_references_consistent_on_parcels;
use crate::nodes::simulation_node::vegetation_api::border_rows;
use crate::simulation::buildings::allocator::{BuildingSiteEnvironment, RimEnd};
use crate::simulation::core::handles::Handle;
use crate::simulation::core::scheduler::SLOTS_PER_MINUTE;
use crate::simulation::economy::agents::{MODE_CAR, TRANSIT_IN_BUILDING};
use crate::simulation::network::turning_circles::rim_touch_angle;
use crate::simulation::parcels::frontage::LineValue;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::types::ParcelKind;
use crate::simulation::parking::ParkingTripPhase;
use std::collections::BTreeMap;

mod ending;
mod flares;

const STREET_2L: &str = "builtin:road_2l";
const GRAVEL: &str = "builtin:gravel";
// The frozen pack's houses, and its row house, which has no place on a rim.
const HOUSES: [&str; 7] = [
    "kuopio-test:building.residential.house_1",
    "kuopio-test:building.residential.house_1_level_2",
    "kuopio-test:building.residential.house_1_left",
    "kuopio-test:building.residential.house_1_left_level_2",
    "kuopio-test:building.residential.house_1_right",
    "kuopio-test:building.residential.house_1_right_level_2",
    "kuopio-test:building.residential.rowhouse_1",
];

// The block with a circle of `diameter_m` at its side street's end, on a plane of `gradient`, and
// all its lines zoned `land_use`.
fn zoned_circle(road: &str, diameter_m: f32, land_use: LandUse, gradient: Vector2) -> (SimCore, u32) {
    let (mut core, node) = block_with_a_side_street_of(road, gradient);
    register_entries(&mut core, test_pack_entries(&HOUSES, true));
    assert_eq!(place(&mut core, node, diameter_m), "");
    publish(&mut core);
    let zoned = core.zone_block_at([30_000, 40_000], LineValue::Land(land_use));
    assert!(matches!(zoned, Some(Ok(lines)) if lines > 0), "{zoned:?}");
    publish(&mut core);
    (core, node)
}

// The same, every lot grown.
fn grown_circle(road: &str, diameter_m: f32, gradient: Vector2) -> (SimCore, u32) {
    let (mut core, node) = zoned_circle(road, diameter_m, LandUse::ResidentialLow, gradient);
    grow_full(&mut core);
    settle(&mut core);
    (core, node)
}

// Publishes the last edit and its routes, which the game adopts over its next frames.
fn settle(core: &mut SimCore) {
    publish(core);
    core.transit_network.settle_cch();
    core.transit_network.rebuild_pathing_if_dirty(&mut core.region_graph);
}

// The keys of the free lots on a rim.
fn rim_lots(core: &SimCore) -> Vec<u64> {
    (core.parcels.painted_blocks())
        .flat_map(|(_, held)| held.keys.iter().zip(&held.cut.parcels))
        .filter(|(_, parcel)| parcel.kind == ParcelKind::Rim)
        .map(|(&key, _)| key)
        .collect()
}

// Per free lot of a rim the assets whose placement stands on it, and the refusals of the others.
fn verdicts(core: &SimCore) -> BTreeMap<u64, (Vec<String>, Vec<String>)> {
    let env = BuildingSiteEnvironment {
        road_surface: &core.transit_network.roadbed,
        terrain: &core.heightmap,
        parcels: Some(&core.parcels),
    };
    let (rows, _) = core.allocator.lot_causes(
        core.config.zone_cell_m,
        &core.zone_profiles,
        &core.region_graph,
        core.demand.runtime_catalog(),
        env,
    );
    let mut out: BTreeMap<u64, (Vec<String>, Vec<String>)> =
        rim_lots(core).into_iter().map(|key| (key, Default::default())).collect();
    for row in rows {
        let Some((stand, refused)) = out.get_mut(&row.parcel) else {
            continue;
        };
        match row.refusal {
            None => stand.push(row.asset),
            Some(refusal) => refused.push(format!("{} {refusal:?}", row.asset)),
        }
    }
    out
}

// The circle building `b` stands round.
fn rim_of(core: &SimCore, b: usize) -> Option<RimEnd> {
    let building = &core.allocator.buildings[b];
    RimEnd::at(&core.region_graph, building.edge_idx, building.frontage_t)
}

fn round_the_rim(core: &SimCore) -> Vec<usize> {
    (0..core.allocator.buildings.len()).filter(|&b| rim_of(core, b).is_some()).collect()
}

// Building `b`'s drawn paving that crosses its setback: its drive and its walk, in the world.
fn setback_paving(core: &SimCore, b: usize) -> Vec<Vec<Vector2>> {
    (core.allocator.building_sites[b].surfaces.iter())
        .filter(|surface| surface.setback)
        .map(|surface| surface.vertices_world.clone())
        .collect()
}

// Every house round the rim: its front across the disc's middle, its lot proof's places all its
// bays, its kerb cut on the rim between the fillets, its paving drawn on to the walk, and no row of
// its border across it.
fn assert_houses_stand(core: &SimCore, node: u32, what: &str) {
    let centre = core.region_graph.node(node).pos;
    let centre = Vector2::new(centre.x, centre.z);
    let road = sole_edge_of(core, node);
    let edge = core.region_graph.edge(road);
    let radius_m = core.region_graph.node(node).turning_circle.unwrap();
    let next = {
        let points = &edge.physical_geometry;
        let k = if edge.end_node == node { points.len() - 2 } else { 1 };
        Vector2::new(points[k].x, points[k].z)
    };
    for b in round_the_rim(core) {
        let building = &core.allocator.buildings[b];
        let rim = rim_of(core, b).unwrap();
        let what = format!("{what}: {} {b}", building.asset_id);
        assert_eq!(building.edge_idx, road, "{what}");
        let front = core.allocator.site_of(b).unwrap().world_front(
            core.config.zone_cell_m,
            Vector2::new(building.center_x, building.center_y),
            building.facing_dir,
        );
        let across = (centre - front.front).cross(building.facing_dir).abs();
        assert!(across < front.half_width, "{what}: {across} m aside of the disc's middle");
        assert!((centre - front.front).dot(building.facing_dir) > radius_m, "{what}: faces away");
        let handle = core.allocator.building_handles.handle(b).to_bits();
        let bays = (core.allocator.site_of(b).unwrap().anchors.iter())
            .filter(|anchor| anchor.anchor_type == crate::assets::AnchorType::Parking)
            .count();
        assert!(bays > 0, "{what}");
        assert_eq!(core.parking.source_points(handle).len(), bays, "{what}: {:?}", core.parking_rejections(b));
        let entrance = &core.allocator.entrances[b];
        let lanes = [entrance.car_lane_fwd, entrance.car_lane_bkw];
        assert!(entrance.on_rim() && !lanes.contains(&usize::MAX), "{what}: {entrance:?}");

        let site = core.allocator.site_of(b).unwrap();
        let (bx, bz) = crate::simulation::buildings::allocator::building_local_xz_basis(
            building.facing_dir,
            site.asset.manifest.building_frontage_forward(),
        );
        let drives: Vec<_> = (site.anchors.iter())
            .filter(|anchor| anchor.anchor_type == crate::assets::AnchorType::Driveway)
            .collect();
        assert_eq!(drives.len(), 1, "{what}");
        let at = Vector2::new(building.center_x, building.center_y)
            + bx * drives[0].position[0]
            + bz * drives[0].position[2];
        let width_m = drives[0].width_m.unwrap();
        let cut = rim.connection(at, building.facing_dir);
        assert!((rim.gap_m(cut) + 0.05).abs() < 1e-3, "{what}: {} m off", rim.gap_m(cut));
        let off_stem = (next - centre).angle_to(cut - centre).abs();
        let half = (0.5 * width_m / centre.distance_to(cut)).asin();
        assert!(off_stem - half >= rim_touch_angle(edge, radius_m) - 1e-3, "{what}: in a fillet");

        // the paving's end over the verge: under the walk, never short of it
        let paving = setback_paving(core, b);
        assert!(!paving.is_empty(), "{what}");
        for &point in paving.iter().flatten() {
            let past = (point - front.front).dot(building.facing_dir);
            if past > -0.25 {
                let gap = rim.gap_m(point);
                // where the line touches the walk there is no verge to pave
                assert!((-0.6..0.01).contains(&gap), "{what}: paving ends {gap} m off the walk");
            }
        }
        let rows = border_rows(core, core.allocator.yard_key(b).unwrap()).unwrap();
        assert!(!rows.is_empty(), "{what}: no border");
        for row in rows {
            for k in 0..=20 {
                let point = row.from.lerp(row.to, k as f32 / 20.0);
                let off = paving.iter().map(|p| polygon_distance(point, p)).fold(f32::MAX, f32::min);
                assert!(off > 0.3, "{what}: a border row {off} m off the paving at {point:?}");
            }
        }
    }
}

// The one road of the circle at `node`.
fn sole_edge_of(core: &SimCore, node: u32) -> usize {
    crate::simulation::network::roadbed::sole_edge(&core.region_graph, node, None).unwrap()
}

// Growth: a house on every lot of the rim, on paved streets and on gravel, at every size.
#[test]
fn growth_builds_a_house_on_every_lot_of_a_rim() {
    for (road, diameter_m, lots) in [
        (STREET_2L, 18.0, 3),
        (STREET_2L, 24.0, 4),
        (STREET_2L, 30.0, 4),
        (GRAVEL, 30.0, 4),
        (STREET_2L, 36.0, 5),
    ] {
        let what = format!("{road} {diameter_m} m");
        let (mut core, node) = zoned_circle(road, diameter_m, LandUse::ResidentialLow, Vector2::ZERO);
        assert_eq!(rim_lots(&core).len(), lots, "{what}");
        assert!(grow_full(&mut core).0 >= 10, "{what}");
        publish(&mut core);
        assert_eq!(round_the_rim(&core).len(), lots, "{what}");
        assert!(rim_lots(&core).is_empty(), "{what}");
        assert_houses_stand(&core, node, &what);
        assert_references_consistent_on_parcels(&mut core, &what);
    }
}

// By hand: which houses stand on each lot, and one placed on every one of them. No row house
// stands on a rim, and no lot of it is part of a row's plot.
#[test]
fn every_lot_of_a_rim_takes_a_house_by_hand() {
    for (road, diameter_m, lots) in [
        (STREET_2L, 18.0, 3),
        (STREET_2L, 24.0, 4),
        (STREET_2L, 30.0, 4),
        (GRAVEL, 30.0, 4),
        (STREET_2L, 36.0, 5),
    ] {
        let what = format!("{road} {diameter_m} m");
        let (mut core, node) = zoned_circle(road, diameter_m, LandUse::ResidentialLow, Vector2::ZERO);
        let found = verdicts(&core);
        assert_eq!(found.len(), lots, "{what}");
        for (key, (stand, refused)) in &found {
            println!("{what}: {key:x} stand {stand:?}, refused {refused:?}");
            assert!(!stand.is_empty(), "{what}: {key:x} takes none: {refused:?}");
            place_on_free_parcel(&mut core, &stand[0], *key).unwrap_or_else(|why| panic!("{what}: {why}"));
        }
        publish(&mut core);
        assert_eq!(round_the_rim(&core).len(), lots, "{what}");
        assert_houses_stand(&core, node, &what);
    }
    let (mut core, _) = zoned_circle(STREET_2L, 36.0, LandUse::ResidentialMedium, Vector2::ZERO);
    assert_eq!(rim_lots(&core).len(), 5);
    assert!(verdicts(&core).values().all(|(stand, _)| stand.is_empty()));
    assert!(grow_full(&mut core).0 > 0, "rows on the streets");
    assert!(round_the_rim(&core).is_empty());
}

// One tick of the city's agents.
fn tick(core: &mut SimCore) {
    crate::thread_pools::install(|| {
        core.agents.tick_with_parking(
            &core.allocator,
            &mut core.transit_network,
            &mut core.region_graph,
            0.1,
            &core.time,
            &mut core.parking,
        )
    });
    core.schedule_parking_retries();
    core.schedule_stored_parking_arrivals();
    // a retry's event, which the slots of a frame would fire
    for i in 0..core.agents.len() {
        if core.agents.parking_trip[i].retry_pending {
            core.agents.agents.parking_trip[i].retry_pending = false;
            core.agents.agents.next_replan_time[i] = 0.0;
            let agent = core.agents.agent_handle(i);
            core.agents.wake_parking_agent(agent);
        }
    }
}

// What one trip did, tick by tick: the lanes it drove or walked, the points it was drawn at off
// its lane as a vehicle, each with its nose and phase, and where it ended.
#[derive(Default)]
struct Trip {
    lanes: Vec<usize>,
    drawn: Vec<(Vector2, Vector2, bool)>,
    phases: Vec<ParkingTripPhase>,
}

fn follow(core: &mut SimCore, agent: usize, limit: usize, done: impl Fn(&SimCore) -> bool) -> Trip {
    let mut trip = Trip::default();
    for _ in 0..limit {
        tick(core);
        let agents = &core.agents;
        let phase = agents.parking_trip[agent].phase;
        if trip.phases.last() != Some(&phase) {
            trip.phases.push(phase);
        }
        let lane = agents.current_lane_id[agent];
        if lane < core.transit_network.lane_system.lanes.len() && trip.lanes.last() != Some(&lane) {
            trip.lanes.push(lane);
        }
        if let Some((point, nose, on_lane, _)) = core.posed_car_pose(agent) {
            trip.drawn.push((point, nose, on_lane));
        }
        if done(core) {
            return trip;
        }
    }
    panic!(
        "not done in {limit} ticks: {:?} {:?} mode {} transit {} at ({}, {}), {:?}",
        trip.phases,
        core.agents.parking_trip[agent],
        core.agents.transit_mode[agent],
        core.agents.transit[agent],
        core.agents.pos_x[agent],
        core.agents.pos_y[agent],
        core.agents.trip_failures.lines,
    );
}

// No lane of the circle's loop was driven, and the drawn vehicle, near the disc and off its lane,
// kept to the disc, its road's end and the paving of building `b`: the point on it, and of the body
// (`half_width_m`, `half_length_m` round it) nothing over the kerb but at the drive.
fn assert_over_the_disc(core: &SimCore, node: u32, b: usize, trip: &Trip, body: (f32, f32), what: &str) {
    let lanes = &core.transit_network.lane_system.lanes;
    let looped: Vec<_> = (trip.lanes.iter())
        .filter(|&&lane| lanes[lane].edge_id == usize::MAX && lanes[lane].node_id == node as usize)
        .collect();
    assert!(looped.is_empty(), "{what}: drove the loop {looped:?}");
    let pos = core.region_graph.node(node).pos;
    let centre = Vector2::new(pos.x, pos.z);
    let radius_m = core.region_graph.node(node).turning_circle.unwrap();
    let rim = rim_of(core, b).unwrap();
    let half_road_m = 0.5 * core.region_graph.edge(sole_edge_of(core, node)).width;
    // The stem runs along z towards smaller z.
    let on_road = |p: Vector2| (p.x - centre.x).abs() <= half_road_m && p.y <= centre.y;
    let paving = setback_paving(core, b);
    let yard = &core.allocator.building_sites[b].lot_footprint_world;
    let facing = core.allocator.buildings[b].facing_dir;
    // The rim's walk between the paving and the kerb is the drive's kerb cut.
    let on_drive = |p: Vector2, slack_m: f32| {
        let off = |p: Vector2| paving.iter().map(|q| polygon_distance(p, q)).fold(f32::MAX, f32::min);
        polygon_distance(p, yard) <= slack_m
            || off(p) <= slack_m
            || (rim.gap_m(p) <= 0.05 && (0..=20).any(|k| off(p - facing * (0.1 * k as f32)) <= slack_m))
    };
    let (mut near, mut worst_m) = (0, 0.0f32);
    for &(point, nose, on_lane) in &trip.drawn {
        if point.distance_to(centre) > radius_m + 40.0 || on_lane {
            continue;
        }
        near += 1;
        let clear = |p: Vector2, slack| p.distance_to(centre) <= radius_m || on_road(p) || on_drive(p, slack);
        assert!(clear(point, 0.05), "{what}: drawn at {point:?}, off the disc and the drive");
        for (along, side) in [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)] {
            let corner = point + nose * (along * body.1) + nose.orthogonal() * (side * body.0);
            let over = (0..40).map(|k| 0.05 * k as f32).find(|&slack| clear(corner, slack));
            worst_m = worst_m.max(over.unwrap_or(2.0));
        }
    }
    assert!(near > 5, "{what}: {near} frames off its lane");
    println!("{what}: {near} frames, a corner {worst_m} m off the disc and the drive at most");
}

// The residents of the ordinary houses, the nearest to the circle first.
fn neighbours(core: &SimCore, node: u32) -> Vec<usize> {
    let pos = core.region_graph.node(node).pos;
    let away = |i: usize| {
        let building = &core.allocator.buildings[core.agents.home_building[i]];
        (building.center_x - pos.x).hypot(building.center_y - pos.z)
    };
    let mut of: Vec<usize> = (0..core.agents.len())
        .filter(|&i| rim_of(core, core.agents.home_building[i]).is_none())
        .collect();
    of.sort_by(|&a, &b| away(a).total_cmp(&away(b)));
    of
}

// A parking lot outside the block, across its far street, half a kilometre by road from the
// circle: where residents drive to.
fn parking_lot(core: &mut SimCore) -> usize {
    let id = crate::nodes::sim::core::tests::parking_fixtures::register_lot(core);
    let lot = core.place_service_building_internal(&id, 0.0, 230.0).unwrap();
    settle(core);
    lot
}

// Whether `agent` is in building `at`.
fn arrived(core: &SimCore, agent: usize, at: usize) -> bool {
    core.agents.current_building[agent] == at && core.agents.transit[agent] == TRANSIT_IN_BUILDING
}

// `agent` of rim house `b` drives to building `target` and home again, over the disc both ways.
fn out_and_home(core: &mut SimCore, node: u32, agent: usize, (b, target): (usize, usize), what: &str) -> [Trip; 2] {
    core.agents.request_parking_fixture_trip(agent, target);
    core.agents.release_departure(agent);
    let out = follow(core, agent, 20_000, |core| arrived(core, agent, target));
    assert!(out.phases.contains(&ParkingTripPhase::PullOut), "{what}: {:?}", out.phases);
    assert_over_the_disc(core, node, b, &out, (0.85, 2.0), &format!("{what} out"));
    assert!(core.agents.request_parking_fixture_trip(agent, b), "{what}");
    core.agents.release_departure(agent);
    let home = follow(core, agent, 20_000, |core| arrived(core, agent, b));
    assert!(home.phases.contains(&ParkingTripPhase::PullIn), "{what}: {:?}", home.phases);
    assert_over_the_disc(core, node, b, &home, (0.85, 2.0), &format!("{what} home"));
    assert!(core.agents.trip_failures.lines.is_empty(), "{what}");
    [out, home]
}

// A resident of every rim house drives off and home again: out of its bay, over the disc, onto the
// leaving lane, and off the arriving lane back into the bay. The trip record holds no lane of the
// loop, and the car is drawn on the disc and the lot's own drive.
#[test]
fn a_residents_car_comes_and_goes_over_the_disc() {
    for (road, diameter_m) in [(STREET_2L, 18.0), (STREET_2L, 30.0), (GRAVEL, 30.0)] {
        let (mut core, node) = grown_circle(road, diameter_m, Vector2::ZERO);
        let target = parking_lot(&mut core);
        for b in round_the_rim(&core) {
            let agent = core.debug_add_parking_commuter(b, target).expect("a home");
            let what = format!("{road} {diameter_m} m, house {b}");
            out_and_home(&mut core, node, agent, (b, target), &what);
        }
    }
}

// A neighbour walks to the door of every rim house and goes in.
#[test]
fn a_walker_reaches_every_door_of_a_rim() {
    for diameter_m in [18.0, 30.0] {
        let (mut core, node) = grown_circle(STREET_2L, diameter_m, Vector2::ZERO);
        // the families that move in have no stored car
        crate::nodes::sim::core::street_scene::move_in(&mut core);
        let walkers = neighbours(&core, node);
        for (b, agent) in round_the_rim(&core).into_iter().zip(walkers) {
            let what = format!("{diameter_m} m, house {b}");
            let home = core.agents.home_building[agent];
            assert!(core.agents.request_parking_fixture_trip(agent, b), "{what}");
            core.agents.release_departure(agent);
            let door = core.allocator.entrances[b].door_pos;
            let mut nearest_m = f32::MAX;
            for _ in 0..20_000 {
                tick(&mut core);
                let agents = &core.agents;
                assert_ne!(agents.transit_mode[agent], MODE_CAR, "{what}");
                if agents.transit[agent] != TRANSIT_IN_BUILDING {
                    let at = Vector2::new(agents.pos_x[agent], agents.pos_y[agent]);
                    nearest_m = nearest_m.min(at.distance_to(door));
                } else if agents.current_building[agent] == b {
                    break;
                }
            }
            assert_eq!(
                core.agents.current_building[agent],
                b,
                "{what}: transit {} at ({}, {}), {nearest_m} m from the door at best, {:?}, home {home}",
                core.agents.transit[agent],
                core.agents.pos_x[agent],
                core.agents.pos_y[agent],
                core.agents.parking_trip[agent],
            );
            assert!(nearest_m < 1.0, "{what}: {nearest_m} m from the door");
            assert!(core.agents.trip_failures.lines.is_empty(), "{what}");
        }
    }
}

// The largest height difference between points 5 cm apart along the drive of building `b`, from
// 0.3 m inside the walk before it to 3 m into the lot, on its middle and near both edges, metres:
// a ramp's fall, or a step.
fn drive_step_m(core: &SimCore, b: usize) -> f32 {
    let building = &core.allocator.buildings[b];
    let site = core.allocator.site_of(b).unwrap();
    let (bx, bz) = crate::simulation::buildings::allocator::building_local_xz_basis(
        building.facing_dir,
        site.asset.manifest.building_frontage_forward(),
    );
    let centre = Vector2::new(building.center_x, building.center_y);
    let front = site.world_front(core.config.zone_cell_m, centre, building.facing_dir);
    let drive = (site.anchors.iter())
        .find(|anchor| anchor.anchor_type == crate::assets::AnchorType::Driveway)
        .expect("a drive");
    let at = centre + bx * drive.position[0] + bz * drive.position[2];
    let across = building.facing_dir.orthogonal();
    let at = front.front + across * (at - front.front).dot(across);
    let half_m = 0.5 * drive.width_m.unwrap() - 0.1;
    let mut worst_m = 0.0f32;
    for side in [-half_m, 0.0, half_m] {
        // how far ahead the walk's outer edge lies on this line
        let from = at + across * side;
        let ends = rim_of(core, b).map_or(0.0, |rim| {
            (rim.connection(from, building.facing_dir) - from).dot(building.facing_dir)
        });
        let steps = ((ends + 0.3 + 3.0) / 0.05).ceil() as usize;
        let heights: Vec<f32> = (0..=steps)
            .map(|k| at + across * side + building.facing_dir * (ends + 0.3 - 0.05 * k as f32))
            .map(|point| core.get_world_surface_height_internal(point))
            .collect();
        worst_m = heights.windows(2).map(|h| (h[1] - h[0]).abs()).fold(worst_m, f32::max);
    }
    worst_m
}

// On a 6 % slope along the street and across it every rim lot takes its house as on flat ground,
// and its drive meets the rim with no step over 2 cm more than an ordinary house's on that slope.
#[test]
fn houses_round_a_rim_stand_on_slopes() {
    for gradient in [Vector2::new(0.0, 0.06), Vector2::new(0.06, 0.0)] {
        for (diameter_m, lots) in [(18.0, 3), (30.0, 4)] {
            let what = format!("{diameter_m} m on {gradient:?}");
            let (core, node) = grown_circle(STREET_2L, diameter_m, gradient);
            let rim = round_the_rim(&core);
            let ordinary = (0..core.allocator.buildings.len())
                .filter(|b| !rim.contains(b))
                .map(|b| drive_step_m(&core, b))
                .fold(0.0, f32::max);
            let round: Vec<f32> = rim.iter().map(|&b| drive_step_m(&core, b)).collect();
            println!("{what}: steps {round:?} m, an ordinary house's at most {ordinary}");
            assert_eq!(rim.len(), lots, "{what}");
            assert_houses_stand(&core, node, &what);
            assert!(round.iter().all(|&step| step <= ordinary + 0.02), "{what}");
        }
    }
}

// How each rim house is attached: its circle's end, its side and place, its entrance and its bays'
// ways, whatever the number of its road.
fn attachments(core: &SimCore) -> Vec<String> {
    (round_the_rim(core).into_iter())
        .map(|b| {
            let building = &core.allocator.buildings[b];
            let entrance = &core.allocator.entrances[b];
            let handle = core.allocator.building_handles.handle(b).to_bits();
            let node = sole_edge_of(core, {
                let edge = core.region_graph.edge(building.edge_idx);
                if building.frontage_t <= 0.0 { edge.start_node } else { edge.end_node }
            });
            assert_eq!(node, building.edge_idx, "the circle's road");
            format!(
                "{:?} {} {:?} {:?} {:?} {:?} {:?} {:?}",
                building.asset_id,
                building.side,
                (building.center_x, building.center_y),
                building.front_gap_m,
                entrance.on_rim(),
                entrance.door_pos,
                entrance.curb_pos,
                core.parking.source_points(handle),
            )
        })
        .collect()
}

// The trip of the resident of rim house `b` off to the parking lot `target` and home, in a copy of
// the city: the vehicle's drawn points from its bay to its lane, and its phases both ways.
type Trips = (Vec<(Vector2, Vector2, bool)>, [Vec<ParkingTripPhase>; 2]);

fn trips_of(core: &mut SimCore, node: u32, (b, target): (usize, usize), what: &str) -> Trips {
    let path = temp_save_path("rim_houses");
    let mut probe = save_and_load(core, &path);
    let _ = std::fs::remove_file(&path);
    settle(&mut probe);
    // the first to have moved in, who has the stored car
    let agent = (0..probe.agents.len())
        .find(|&i| probe.agents.home_building[i] == b)
        .unwrap_or_else(|| panic!("{what}: nobody lives there"));
    for _ in 0..20_000 {
        if arrived(&probe, agent, b) {
            break;
        }
        if probe.agents.request_parking_fixture_trip(agent, b) {
            probe.agents.release_departure(agent);
        }
        tick(&mut probe);
    }
    let [out, home] = out_and_home(&mut probe, node, agent, (b, target), what);
    let off_lane = out.drawn.iter().take_while(|(.., on_lane)| !on_lane).copied().collect();
    (off_lane, [out.phases, home.phases])
}

// A road joined to another street of the block, a save and its load, and a day at 32x with every
// house lived in: each house round the rim keeps its attachment, and its residents their way.
#[test]
fn an_edit_elsewhere_a_save_and_a_day_leave_a_rims_houses_as_they_were() {
    for diameter_m in [18.0, 30.0] {
        let (mut core, node) = grown_circle(STREET_2L, diameter_m, Vector2::ZERO);
        let target = parking_lot(&mut core);
        let of = (round_the_rim(&core)[0], target);
        core.debug_add_parking_commuter(of.0, target).expect("a home");
        crate::nodes::sim::core::street_scene::move_in(&mut core);
        let before = attachments(&core);
        let trips = trips_of(&mut core, node, of, "before");
        assert!(trips.0.len() > 5);

        plain(&mut core, &[(60.0, 0.0), (60.0, -80.0)], attributes_of(STREET_2L));
        settle(&mut core);
        assert_eq!(attachments(&core), before, "{diameter_m} m: after an edit elsewhere");
        let after = trips_of(&mut core, node, of, "after an edit elsewhere");
        assert_eq!(after, trips, "{diameter_m} m: after an edit elsewhere");

        let path = temp_save_path("rim_houses_live");
        let mut core = save_and_load(&mut core, &path);
        let _ = std::fs::remove_file(&path);
        assert_eq!(attachments(&core), before, "{diameter_m} m: after a load");

        core.time.speed_multiplier = 32.0;
        let end = core.time.absolute_slot() + 1440 * SLOTS_PER_MINUTE;
        while core.time.absolute_slot() < end {
            core.step_frame(FRAME_DT_S);
        }
        settle(&mut core);
        assert_eq!(attachments(&core), before, "{diameter_m} m: after a day");
        let after = trips_of(&mut core, node, of, "after a day");
        assert_eq!(after, trips, "{diameter_m} m: after a day");
        assert_references_consistent_on_parcels(&mut core, "after a day");
    }
}

// A minute of the game: its first frame publishes an edit's parking, and its first slots bring back
// a car whose house was gone and is given back (by tow here, where no border is).
fn play_a_minute(core: &mut SimCore) {
    core.time.speed_multiplier = 1.0;
    let end = core.time.absolute_slot() + SLOTS_PER_MINUTE;
    while core.time.absolute_slot() < end {
        core.step_frame(FRAME_DT_S);
    }
    settle(core);
}

// A resident with a car in every house round the rim, and the lot they drive to, by its handle.
fn residents(core: &mut SimCore) -> (Vec<usize>, u64) {
    let target = parking_lot(core);
    let homes = round_the_rim(core).into_iter();
    let agents = homes.map(|b| core.debug_add_parking_commuter(b, target).expect("a home")).collect();
    (agents, core.allocator.building_handles.handle(target).to_bits())
}

// Each of [`residents`] drives off to the lot and home again.
fn all_drive(core: &mut SimCore, node: u32, (agents, target): &(Vec<usize>, u64), what: &str) {
    let target = core.allocator.building_handles.resolve(Handle::from_bits(*target)).expect("the lot stands");
    for &agent in agents {
        let b = core.agents.home_building[agent];
        out_and_home(core, node, agent, (b, target), &format!("{what}, house {b}"));
    }
}

// A street drawn into the circle's own road, which renumbers the piece the houses stand on: each
// keeps its place, its verge to the rim, its bays and its residents' way, and so again after the
// undo and with the street drawn again.
#[test]
fn a_street_joined_to_a_circles_own_road_leaves_its_houses_as_they_were() {
    for (road, diameter_m) in [(STREET_2L, 18.0), (STREET_2L, 30.0), (GRAVEL, 30.0)] {
        let (mut core, node) = grown_circle(road, diameter_m, Vector2::ZERO);
        let people = residents(&mut core);
        let before = attachments(&core);
        all_drive(&mut core, node, &people, &format!("{road} {diameter_m} m"));
        for step in ["joined", "undone", "joined again", "undone again"] {
            let what = format!("{road} {diameter_m} m: {step}");
            let old = sole_edge_of(&core, node);
            if step.starts_with("joined") {
                plain(&mut core, &[(0.0, 30.0), (60.0, 30.0)], attributes_of(road));
                assert_ne!(sole_edge_of(&core, node), old, "{what}: the road is split");
            } else {
                assert!(core.undo_action_internal(), "{what}");
            }
            play_a_minute(&mut core);
            assert_eq!(attachments(&core), before, "{what}");
            assert_houses_stand(&core, node, &what);
            all_drive(&mut core, node, &people, &what);
        }
    }
}

// A truck for every rim house: it stands inside the rim's kerb before the house, having crossed
// the disc and not driven the loop, and leaves as it came.
#[test]
fn a_delivery_stops_at_the_kerb_by_the_lot() {
    use crate::simulation::economy::definitions::load_runtime_economy_catalog;
    use crate::simulation::economy::logistics::{CarrierClass, Shipment, ShipmentEndpoint, ShipmentStatus};
    for diameter_m in [18.0, 30.0] {
        let (mut core, node) = grown_circle(STREET_2L, diameter_m, Vector2::ZERO);
        let source = parking_lot(&mut core);
        let resource = load_runtime_economy_catalog().unwrap();
        let resource = resource.resource_runtime_id_for_id("packaged_food").unwrap();
        for (id, b) in round_the_rim(&core).into_iter().enumerate() {
            let id = id as u64;
            let what = format!("{diameter_m} m, house {b}");
            core.logistics.shipments.push(Shipment {
                id,
                resource_runtime_id: resource,
                amount: 40.0,
                source: ShipmentEndpoint::Building(source),
                destination: ShipmentEndpoint::Building(b),
                carrier_class: CarrierClass::Truck,
                status: ShipmentStatus::InTransit,
                carrier: crate::simulation::economy::agents::AgentHandle::NONE,
                total_cost: 600.0,
                freight_cost: 50.0,
                eta_hours: 1,
                leg_started_hour: 0,
                trip_event_slot: 0,
                cargo_loaded: true,
            });
            core.logistics.next_shipment_id = id + 1;
            let mut treasury = 0.0;
            assert!(core.logistics.dispatch_shipment(
                id,
                &mut core.allocator,
                &mut core.agents,
                &mut core.parking,
                &core.transit_network,
                &core.region_graph,
                &mut treasury,
            ));
            let index = core.logistics.shipment_index(id).unwrap();
            let truck = core.agents.resolve_agent(core.logistics.shipments[index].carrier).unwrap();
            let in_ = follow(&mut core, truck, 20_000, |core| {
                core.agents.parking_trip[truck].phase == ParkingTripPhase::AtKerb
            });
            let at = Vector2::new(core.agents.pos_x[truck], core.agents.pos_y[truck]);
            let centre = core.region_graph.node(node).pos;
            let inside_kerb = 0.5 * diameter_m - at.distance_to(Vector2::new(centre.x, centre.z));
            assert!((inside_kerb - 1.4).abs() < 0.05, "{what}: {inside_kerb} m inside the kerb");
            let lot = &core.allocator.building_sites[b].lot_footprint_world;
            let to_lot = polygon_distance(at, lot);
            assert!(to_lot < 6.0, "{what}: {to_lot} m from its lot");
            for other in round_the_rim(&core).into_iter().filter(|&other| other != b) {
                let lot = &core.allocator.building_sites[other].lot_footprint_world;
                assert!(polygon_distance(at, lot) > to_lot, "{what}: nearer to house {other}");
            }
            assert_over_the_disc(&core, node, b, &in_, (1.1, 0.5), &format!("{what} truck"));
        }
    }
}
