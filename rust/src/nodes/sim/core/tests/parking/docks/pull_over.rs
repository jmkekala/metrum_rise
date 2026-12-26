// SPDX-License-Identifier: GPL-3.0-or-later

//! A truck at a building's pull-over (`ECON-82`, `PARK-36`): off the driving lane while it stands,
//! there and back by swings drawn as driven, the next one behind it at the kerb, and nothing of it
//! lost by a save or a road edit. The lot is a landing's front alone: a strip of 58.5 m on 70 m.

use super::*;
use crate::assets::asset::PullOver;
use crate::nodes::sim::core::RenderSnapshot;
use crate::nodes::sim::core::street_scene::{add_road, blank_world, dispatch_truck, plane};
use crate::nodes::sim::render::agent_frame::{AgentFrame, FrameView};
use crate::nodes::sim::render::vehicle_catalogue::VehicleCatalogue;
use crate::simulation::economy::agents::{TRANSIT_ACCESS_EGRESS, TRANSIT_IN_BUILDING};
use crate::simulation::economy::agents::tick::pull_over_stand;
use crate::simulation::economy::logistics::CarrierClass;
use crate::simulation::network::road_types::RoadAttributes;
use crate::simulation::parking::ParkingTripPhase::{self, AtKerb};

const STRIP: PullOver = PullOver { min: [-23.5, 6.5], max: [35.0, 10.0] };
const LANDING: &str = r#"
asset_id = "building.industrial.LOT"
display_name = "Landing"
[building]
placement_mode = "explicit"
service_class = "police"
lot_width_cells = 7
lot_depth_cells = 2
frontage_forward = [0, 0, 1]
[[mesh_parts]]
name = "hut"
position = [-28, 0, -3]
[[mesh_parts.lods]]
file = "hut.glb"
distance_min_m = 0
[[anchors]]
type = "entrance"
name = "main"
position = [-28, 0, 0]
forward = [0, 0, 1]
"#;
/// A truck's reach ahead of its point and behind it, and its trailer's of its own; half a width.
const TRUCK: [f32; 2] = [5.0, -4.0];
const TRAILER: [f32; 2] = [8.7, -3.1];
const HALF_WIDTH_M: f32 = 1.3;

// A landing with a strip on side `side` (1 or -1 along z) of a road along x that climbs `climb`,
// on gravel or not, and at its east end a second lot without one, on the same side.
pub(super) fn landing(gravel: bool, side: f32, climb: f32) -> SimCore {
    let mut core = blank_world(|c| plane(c, Vector2::new(climb, 0.0)));
    let ends = [Vector2::new(-250.0, 0.0), Vector2::new(250.0, 0.0)];
    add_road(&mut core, &ends, RoadAttributes::DEFAULT.on_gravel(gravel)).unwrap();
    for (name, strip, x) in [("landing", Some(STRIP), -20.0), ("mill", None, 170.0)] {
        let toml = LANDING.replace("LOT", name);
        let mut manifest = AssetManifest::from_str(&toml).unwrap_or_else(|e| panic!("{e}: {toml}"));
        // Set past the manifest's check, which wants a pile bed and with it a forestry business.
        manifest.building.as_mut().unwrap().pull_over = strip;
        manifest.mesh_parts[0].imported_bounds = Some([[-2.0, 0.0, -2.0], [2.0, 3.0, 2.0]]);
        let id = manifest.qualified_id("test");
        core.allocator.registry.register("test", manifest, String::new());
        core.place_service_building_internal(&id, x, side * 20.0)
            .unwrap_or_else(|e| panic!("{name}: {e:?}"));
    }
    core.publish_pending_building_site_changes();
    core.publish_road_tool_view();
    core.time.speed_multiplier = 1.0;
    let mut vehicles = crate::assets::AssetRegistry::new();
    for asset in crate::assets::authoring::model_draft::vehicle::tests::timber_assets() {
        vehicles.register("vehicles", asset, String::new());
    }
    core.vehicle_catalogue = VehicleCatalogue::from_registry(&vehicles);
    core
}

fn stand(core: &SimCore) -> Vector2 {
    let stand = pull_over_stand(0, &core.allocator, &core.transit_network);
    stand.expect("the strip is reached").stand
}

fn at(core: &SimCore, i: usize) -> Vector2 {
    Vector2::new(core.agents.pos_x[i], core.agents.pos_y[i])
}

// A drawn body: its model's origin and its nose, unit, on the ground plane.
type Body = (Vector2, Vector2);

// The one drawn truck as the snapshot poses it, and its trailer by the frame job, which follows
// the truck's smoothed nose.
fn drawn(core: &mut SimCore, frame: &mut AgentFrame) -> [Body; 2] {
    let i = core.agents.resolve_agent(core.logistics.shipments[0].carrier).unwrap();
    let (at, nose, ..) = core.posed_car_pose(i).expect("the truck is drawn");
    let snapshot: RenderSnapshot = core.build_snapshot();
    frame.take_snapshot(&snapshot);
    frame.view = FrameView { alpha: 1.0, watch: -1, ..FrameView::default() };
    frame.smooth_cars();
    frame.finish();
    // The looks by asset id: dolly, trailer, truck.
    let row = frame.smoother.drawn_bucket(4);
    assert!(row.len() >= 12, "the timber train is drawn");
    let trailer = Vector2::new(-row[2], -row[10]).normalized();
    [(at, nose), (Vector2::new(row[3], row[11]), trailer)]
}

fn corners((origin, nose): Body, reach: [f32; 2]) -> [Vector2; 4] {
    let across = Vector2::new(-nose.y, nose.x) * HALF_WIDTH_M;
    let [ahead, behind] = reach.map(|m| origin + nose * m);
    [ahead + across, ahead - across, behind - across, behind + across]
}

// How far over the lot's front line `at` lies, on side `side`; the front is 10 m out from the
// lot's centre.
fn inside(core: &SimCore, at: Vector2, side: f32) -> f32 {
    at.y * side - (core.allocator.buildings[0].center_y * side - 10.0)
}

// How far off the driving lane the whole of `bodies` is, metres: the road's centre line is z = 0
// and its lanes end at the kerb, so the side nearest the road, past the kerb.
fn off_the_lane(core: &SimCore, bodies: [Body; 2], side: f32) -> f32 {
    let kerb = core.region_graph.edge(core.allocator.entrances[0].edge_idx).width * 0.5;
    [corners(bodies[0], TRUCK), corners(bodies[1], TRAILER)]
        .iter()
        .flatten()
        .map(|c| c.y * side)
        .fold(f32::INFINITY, f32::min)
        - kerb
}

// Drives truck `i` until `done`, drawing it every tick: no step longer than its speed's, forwards
// always, and no turn sharper than the swing's; over the lot's front line only between the lot's
// ends. Returns the most the truck turned in a tick, degrees.
fn drive_smoothly(core: &mut SimCore, i: usize, side: f32, done: impl Fn(&SimCore, usize) -> bool) -> f32 {
    let mut frame = AgentFrame::default();
    let mut last = drawn(core, &mut frame);
    let mut most = 0.0_f32;
    for _ in 0..6_000 {
        if done(core, i) {
            return most;
        }
        let on_lane = core.agents.current_lane_id[i] != usize::MAX;
        let speed = core.agents.speed[i];
        tick_agents(core);
        let now = drawn(core, &mut frame);
        // The end of the road, where it turns round, is not the strip's.
        if now[0].0.x.abs() < 120.0 {
            let at_most = 0.1 * if on_lane { speed.max(core.agents.speed[i]).max(5.0) } else { 5.0 };
            for (body, (was, is)) in ["truck", "trailer"].iter().zip(last.iter().zip(&now)) {
                let step = is.0 - was.0;
                let turn = was.1.angle_to(is.1).abs();
                let place = format!("{body} {was:?} -> {is:?} on lane {on_lane} at {speed} m/s");
                assert!(step.length() <= at_most * 1.02 + 0.02, "a jump of {} m: {place}", step.length());
                assert!(step.dot(is.1) >= -0.005, "backwards: {place}");
                assert!(turn <= step.length() / 11.0 + 0.003, "a turn of {}°: {place}", turn.to_degrees());
                if *body == "truck" {
                    most = most.max(turn.to_degrees());
                }
            }
            let bodies = [corners(now[0], TRUCK), corners(now[1], TRAILER)];
            // Short of the mill's own front, whose kerb stop the trailer may still leave.
            for corner in bodies.iter().flatten().filter(|&&c| c.x < 120.0 && inside(core, c, side) > 0.02) {
                let along = (corner.x - core.allocator.buildings[0].center_x).abs();
                assert!(along <= 35.0, "{corner:?} is over the front line, {along} m along the lot");
            }
        }
        last = now;
    }
    panic!("not reached: {:?} at {:?}", core.agents.parking_trip[i], at(core, i));
}

fn stands(core: &SimCore, i: usize) -> bool {
    phase_of(core, i) == AtKerb
}

fn leaving(core: &SimCore, i: usize) -> bool {
    core.agents.transit[i] == TRANSIT_ACCESS_EGRESS
}

// On gravel and on a street, on both sides of the road, level and 6 % along: from the lane to the
// stand and back the drawn truck and its trailer move without a step, and while it stands the
// whole body is off the driving lane.
#[test]
fn a_truck_and_trailer_swings_onto_the_pull_over_and_back() {
    for (gravel, side, climb) in [true, false]
        .into_iter()
        .flat_map(|g| [1.0, -1.0].map(|s| (g, s)))
        .flat_map(|(g, s)| [0.0, 0.06].map(|c| (g, s, c)))
    {
        let mut core = landing(gravel, side, climb);
        let truck = dispatch_truck(&mut core, 1, 0, CarrierClass::Combination).unwrap();
        tick_agents(&mut core);
        let turn_in = drive_smoothly(&mut core, truck, side, stands);
        assert_eq!(at(&core, truck), stand(&core));
        let bodies = drawn(&mut core, &mut AgentFrame::default());
        let off = off_the_lane(&core, bodies, side);
        assert!(check_truck(&mut core));
        assert_eq!(at(&core, truck), stand(&core), "it leaves from where it stands");
        let turn_out = drive_smoothly(&mut core, truck, side, |core, i| {
            !leaving(core, i) && core.agents.current_lane_id[i] != usize::MAX && at(core, i).x.abs() > 100.0
        });
        assert!(core.agents.parking_trip[truck].joined_from_pull_over);
        eprintln!(
            "PULL-OVER gravel {gravel} side {side} climb {climb}: {off:.2} m off the lane, a tick turns {turn_in:.2} and {turn_out:.2} degrees"
        );
        assert!(off >= 0.5, "the body stands {off} m off the lane");
        tick_truck_until(&mut core, truck, stands);
        assert!(!core.agents.parking_trip[truck].joined_from_pull_over);
    }
}

// Two trucks sent from the strip at one moment: the second starts at the kerb behind the first's
// trailer, neither drawn over the other, and both arrive. A rigid truck that leaves by the far
// lane, across the road, does so from the kerb stop, one by the near lane from the strip.
#[test]
fn a_second_truck_waits_behind_at_the_kerb() {
    let mut core = landing(true, 1.0, 0.0);
    let pair = [0; 2].map(|_| dispatch_truck(&mut core, 0, 1, CarrierClass::Combination).unwrap());
    assert_eq!(at(&core, pair[0]), stand(&core));
    let (mut least, mut near) = (f32::INFINITY, true);
    for _ in 0..6_000 {
        if pair.iter().all(|&i| stands(&core, i)) {
            break;
        }
        // Their points, until the first is off to the road's end, where it turns round.
        near &= at(&core, pair[0]).x.abs() < 120.0;
        if near {
            least = least.min(at(&core, pair[0]).distance_to(at(&core, pair[1])));
        }
        tick_agents(&mut core);
    }
    assert!(pair.iter().all(|&i| stands(&core, i)), "both arrive");
    assert!(least >= crate::config::COMBINATION_BODY_LENGTH_M, "{least} m between them");

    let mut core = landing(true, 1.0, 0.0);
    let kerb = crate::simulation::economy::agents::tick::kerb_stop_entrance(
        &core.allocator.entrances[0],
        &core.region_graph,
        crate::simulation::economy::agents::tick::FREIGHT_KERB_INSET_M,
    );
    let near = pull_over_stand(0, &core.allocator, &core.transit_network).unwrap().lane;
    let truck = dispatch_truck(&mut core, 0, 1, CarrierClass::Truck).unwrap();
    let by_near = core.agents.planned_attach_lane_id[truck] as usize == near;
    let from = if by_near { stand(&core) } else { kerb.unwrap().door_pos };
    assert_eq!(at(&core, truck), from, "by the near lane: {by_near}");
}

// A save in the swing in, on the stand and in the swing out goes on as the running game, bit for
// bit.
#[test]
fn a_truck_at_the_pull_over_round_trips_a_save() {
    let mut core = landing(true, 1.0, 0.0);
    let truck = dispatch_truck(&mut core, 1, 0, CarrierClass::Combination).unwrap();
    let swinging = |core: &SimCore, i: usize| {
        let left = at(core, i).distance_to(stand(core));
        core.agents.current_lane_id[i] == usize::MAX
            && core.agents.parking_trip[i].phase == ParkingTripPhase::None
            && core.agents.current_building[i] != 1
            && left > 5.0
    };
    tick_truck_until(&mut core, truck, |core, i| swinging(core, i) && at(core, i).distance_to(stand(core)) < 30.0);
    let live = save_and_continue(&mut core, "swing_in", 300, 0, |_| {});
    assert!(live.last().unwrap().3.contains("AtKerb"), "it stands: {:?}", live.last());
    save_and_continue(&mut core, "on_the_strip", 50, 0, |_| {});
    let truck = core.agents.resolve_agent(core.logistics.shipments[0].carrier).unwrap();
    assert_eq!(at(&core, truck), stand(&core));
    assert!(check_truck(&mut core));
    tick_truck_until(&mut core, truck, swinging);
    let live = save_and_continue(&mut core, "swing_out", 100, 0, |_| {});
    assert!(live.last().unwrap().3.contains("joined_from_pull_over: true"), "{:?}", live.last());
}

// A side road joined to the landing's road while a truck swings in, stands or swings out splits
// the road and renumbers its lanes: the truck still delivers and gets back to where it came from.
#[test]
fn a_road_edit_leaves_no_truck_stuck_at_the_pull_over() {
    let mut stuck = Vec::new();
    for (moment, x) in [(0, 75.0), (1, 75.0), (2, 75.0), (0, -20.0), (1, -20.0), (2, -20.0)] {
        let mut core = landing(true, 1.0, 0.0);
        let truck = dispatch_truck(&mut core, 1, 0, CarrierClass::Combination).unwrap();
        let near = |core: &SimCore, i: usize| {
            core.agents.current_lane_id[i] == usize::MAX && at(core, i).distance_to(stand(core)) < 25.0
        };
        tick_truck_until(&mut core, truck, near);
        if moment > 0 {
            tick_truck_until(&mut core, truck, stands);
        }
        if moment > 1 {
            assert!(check_truck(&mut core));
            tick_truck_until(&mut core, truck, |core, i| at(core, i).distance_to(stand(core)) > 5.0);
        }
        // From the other side of the road, so the lot stands.
        let side_road = [Vector2::new(x, 0.0), Vector2::new(x, -120.0)];
        add_road(&mut core, &side_road, RoadAttributes::DEFAULT.on_gravel(true)).unwrap();
        core.publish_road_tool_view();
        let home = |core: &SimCore, i: usize| stands(core, i) && at(core, i).x > 100.0;
        let inside = |core: &SimCore, i: usize| core.agents.transit[i] == TRANSIT_IN_BUILDING;
        // Ticks on until `done` holds or the truck is in a lot's books, and says where it is then.
        let go_on = |core: &mut SimCore, what: &str, done: &dyn Fn(&SimCore, usize) -> bool| {
            let mut ticks = 0;
            while ticks < 6_000 && !done(core, truck) && !inside(core, truck) {
                tick_agents(core);
                ticks += 1;
            }
            let a = &core.agents;
            eprintln!(
                "EDIT {moment} at {x}, {what}: done {} after {ticks}, transit {} lane {} building {} at {:?}, {} m/s, {} shipments, {:?}",
                done(core, truck),
                a.transit[truck],
                a.current_lane_id[truck],
                a.current_building[truck],
                at(core, truck),
                a.speed[truck],
                core.logistics.shipments.len(),
                a.parking_trip[truck].phase
            );
            done(core, truck)
        };
        let mut arrived = moment == 2;
        if moment < 2 {
            arrived = go_on(&mut core, "to the landing", &stands);
            arrived &= check_truck(&mut core);
        }
        let mut back = arrived && go_on(&mut core, "home", &home);
        if !back && inside(&core, truck) {
            // Its way out dropped with the plan, it waits in the lot's books, as one leaving any
            // kerb stop does, and is sent again from the strip.
            back = moment == 2 && check_truck(&mut core) && go_on(&mut core, "sent again", &home);
        }
        if !back {
            stuck.push((moment, x));
        }
    }
    assert!(stuck.is_empty(), "stuck by the edit at {stuck:?}");
}

// The same edit at six places of the way in. A side road past the strip (75) leaves the swing as
// it was: the truck drives on tick for tick as one whose road nobody edited, and is drawn so. One
// beside the strip (-20) cuts the lane, and no swing is left: the truck drives on to the stand
// without a step back or a jump, the trailer too comes off the driving lane, also from a save on
// the way. A truck that stands there already keeps its heading through either edit.
#[test]
fn a_truck_whose_road_is_edited_in_its_swing_in_stands_on_the_pull_over() {
    // Ticks to where the truck is off its lane within `left` metres of its stand, or stands.
    let swinging_in = |left: f32| {
        let mut core = landing(true, 1.0, 0.0);
        let truck = dispatch_truck(&mut core, 1, 0, CarrierClass::Combination).unwrap();
        // On the near lane, east of the road's end where it turned round.
        tick_truck_until(&mut core, truck, |core, i| at(core, i).y > 1.0 && at(core, i).x.abs() < 100.0);
        let mut frame = AgentFrame::default();
        for _ in 0..6_000 {
            drawn(&mut core, &mut frame);
            let off = core.agents.current_lane_id[truck] == usize::MAX;
            if stands(&core, truck) || off && at(&core, truck).distance_to(stand(&core)) < left {
                return (core, truck, frame);
            }
            tick_agents(&mut core);
        }
        panic!("it never swings in");
    };
    for x in [75.0, -20.0] {
        let edit = |core: &mut SimCore| {
            let side_road = [Vector2::new(x, 0.0), Vector2::new(x, -120.0)];
            add_road(core, &side_road, RoadAttributes::DEFAULT.on_gravel(true)).unwrap();
            core.publish_road_tool_view();
        };
        for left in [99.0, 36.0, 28.0, 20.0, 8.0, 0.0] {
            let (mut core, truck, mut frame) = swinging_in(left);
            let (mut unedited, same, _) = swinging_in(left);
            let (from, stand) = (at(&core, truck), stand(&core));
            let nose = drawn(&mut core, &mut frame)[0].1;
            edit(&mut core);
            assert_eq!(pull_over_stand(0, &core.allocator, &core.transit_network).is_some(), x > 0.0);
            let turned = drawn(&mut core, &mut frame)[0].1.angle_to(nose).abs().to_degrees();
            let mut ticks = 0;
            while !stands(&core, truck) {
                let was = at(&core, truck);
                tick_agents(&mut core);
                tick_agents(&mut unedited);
                drawn(&mut core, &mut frame);
                let step = at(&core, truck) - was;
                assert!(step.length() <= 0.51 && step.x >= 0.0, "a step of {step:?} at {was:?}");
                if x > 0.0 {
                    assert_eq!(at(&core, truck), at(&unedited, same), "tick {ticks}");
                }
                ticks += 1;
                assert!(ticks < 200, "it stands off its lane at {:?}", at(&core, truck));
            }
            assert_eq!(at(&core, truck), stand);
            let bodies = drawn(&mut core, &mut frame);
            let off = off_the_lane(&core, bodies, 1.0);
            eprintln!(
                "EDIT in the swing at {x}, from {from:?}: stands after {ticks} ticks, {off:.2} m off the lane, turned {turned:.1} degrees by the edit"
            );
            assert!(off >= 0.5, "the body stands {off} m off the lane");
            assert!((left > 0.0 && x < 0.0) || turned < 0.1, "the edit turns the truck {turned} degrees");
        }
        let (mut core, ..) = swinging_in(28.0);
        edit(&mut core);
        let live = save_and_continue(&mut core, "swing_in_edited", 100, 0, |_| {});
        assert!(live.last().unwrap().3.contains("AtKerb"), "it stands: {:?}", live.last());
    }
}
