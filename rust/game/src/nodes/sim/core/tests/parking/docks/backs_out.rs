// SPDX-License-Identifier: GPL-3.0-or-later

//! `PARK-61` on the shipped hospital's lot: its four ambulance bays are left in reverse and then
//! forward by "ambulance out". What the snapshot draws, how four trucks leave one after another,
//! and a save in the middle of either stretch.

use super::*;
use crate::simulation::parking::ParkingTripPhase::PullOut;

const HOSPITAL: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../godot/bootstrap/mods/healthcare/assets/building.healthcare.sairaala_ela/asset.toml"
));

// The hospital across the road from the drive-through yard (building 0), and its index.
fn placed_hospital() -> (SimCore, usize) {
    let (mut core, _, _) = place_drive_through();
    let manifest: AssetManifest = HOSPITAL.parse().unwrap();
    let id = manifest.qualified_id("healthcare");
    core.allocator.registry.register("healthcare", manifest, String::new());
    let hospital = core.place_service_building_internal(&id, 0.0, 40.0).unwrap();
    core.publish_pending_building_site_changes();
    (core, hospital)
}

fn at(core: &SimCore, i: usize) -> Vector2 {
    Vector2::new(core.agents.pos_x[i], core.agents.pos_y[i])
}

// A truck sent from each of the four bays at once: all get away by the exit gate, one after
// another and never within a body length of each other. Each is drawn where it is but for the
// rounding of its chords, tail first until it stops where reversing ends and nose first after
// that, and its nose turns by no more than 8° in a tick, at that stop too.
#[test]
fn the_hospitals_four_bays_are_left_in_reverse_then_forward() {
    let (mut core, hospital) = placed_hospital();
    let lines = core.dock_drive_lines(hospital);
    let line = |n: usize| format!("ambulance {n}: backs out, then leaves forward by 'ambulance out'");
    assert_eq!(lines, [line(1), line(2), line(3), line(4)]);
    let building = core.allocator.building_handles.handle(hospital).to_bits();
    let docks: Vec<_> = core.parking.building_docks(building).collect();
    let trucks: Vec<_> = (0..4).map(|id| dispatch_shipment(&mut core, id, hospital)).collect();
    let starts: Vec<_> = trucks.iter().map(|&i| at(&core, i)).collect();
    let exits: Vec<_> = docks.iter().map(|&dock| core.parking.dock_departure_kerb(dock).unwrap()).collect();
    assert!(exits.iter().all(|exit| exit == &exits[0]));
    let exit = Vector2::new(exits[0][0], exits[0][1]);
    let mut noses = [None::<Vector2>; 4];
    let mut turned_round = [false; 4];
    for tick in 0.. {
        assert!(tick < 3_000, "a truck stands for good: {:?}", trucks.iter().map(|&i| at(&core, i)).collect::<Vec<_>>());
        let before: Vec<_> = trucks.iter().map(|&i| at(&core, i)).collect();
        tick_agents(&mut core);
        let pulling: Vec<_> = trucks.iter().map(|&i| phase_of(&core, i) == PullOut).collect();
        if !pulling.contains(&true) {
            break;
        }
        for k in (0..4).filter(|&k| pulling[k]) {
            let i = trucks[k];
            assert_eq!(core.agents.parking_trip[i].source, docks[k]);
            let now = at(&core, i);
            for other in (0..k).filter(|&other| pulling[other]) {
                let there = at(&core, trucks[other]);
                if now != starts[k] && there != starts[other] {
                    assert!(now.distance_to(there) >= crate::config::TRUCK_BODY_LENGTH_M, "{now:?} {there:?}");
                }
            }
            // The gate turn onto the road is drawn by its own rule (`PARK-31`).
            if now.distance_to(exit) < 12.0 {
                continue;
            }
            let (x, z, facing) = crate::nodes::sim::core::snapshot::off_lane_car_pose(&core, i, now.x, now.y);
            let nose = facing.map(|f| Vector2::new(f.x, f.z)).expect("a nose");
            assert!(Vector2::new(x, z).distance_to(now) < 0.06, "drawn at ({x}, {z}), is at {now:?}");
            if let Some(last) = noses[k].replace(nose) {
                let turn = last.angle_to(nose).abs().to_degrees();
                assert!(turn < 8.0, "bay {}: its nose jumps {turn:.1}° at {now:?}", k + 1);
            }
            let backed_out = core.agents.parking_trip[i].backed_out;
            let travel = now - before[k];
            if travel.length() > 1e-3 {
                // The tick that ends in the stop still backed.
                let along = travel.normalized().dot(nose);
                let forward = backed_out && turned_round[k];
                assert!(if forward { along > 0.9 } else { along < -0.9 }, "bay {}: {along} at {now:?}", k + 1);
            }
            turned_round[k] = backed_out;
        }
    }
    assert_eq!(turned_round, [true; 4]);
    for (&truck, &dock) in trucks.iter().zip(&docks) {
        assert!(!core.agents.holds_freight_dock(core.agents.handles.handle(truck), dock));
    }
}

// Saved while the truck of bay 1 backs out, and again while it drives forward round the island:
// the loaded city goes on tick for tick as the live one, over the stop and out onto the road.
#[test]
fn a_truck_backing_out_of_the_hospital_round_trips_a_save_in_either_stretch() {
    let (mut core, hospital) = placed_hospital();
    let truck = dispatch_shipment(&mut core, 0, hospital);
    for _ in 0..20 {
        tick_agents(&mut core);
    }
    let backed_out = |core: &SimCore, i: usize| core.agents.parking_trip[i].backed_out;
    assert!(phase_of(&core, truck) == PullOut && !backed_out(&core, truck));
    let live = save_and_continue(&mut core, "hospital_in_reverse", 80, 0, |_| {});
    assert!(live[0].3.contains("backed_out: false") && live[79].3.contains("backed_out: true"), "{live:?}");
    let live = save_and_continue(&mut core, "hospital_forward", 400, 0, |_| {});
    assert!(live[0].3.contains("backed_out: true") && !live[399].3.contains("PullOut"), "{live:?}");
}
