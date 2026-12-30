// SPDX-License-Identifier: GPL-3.0-or-later

//! The garbage trucks' rounds in a small town (`TRAFFIC-61`).

use godot::prelude::Vector2;

use super::SimCore;
use super::service_fleet_fixtures::{DEPOT, STATION, put, town};
use crate::simulation::buildings::bin_fill::FilledBin;
use crate::simulation::core::scheduler::SLOTS_PER_DAY;
use crate::simulation::economy::agents::{TRANSIT_NETWORK, VEHICLE_GARBAGE_TRUCK};
use crate::simulation::parking::ParkingTripPhase;
use crate::simulation::zoning::ZoneType;

fn trucks(core: &SimCore) -> Vec<usize> {
    (0..core.agents.len()).filter(|&i| core.agents.vehicle_type[i] == VEHICLE_GARBAGE_TRUCK).collect()
}

fn full_bins(core: &SimCore, i: usize) -> usize {
    core.stored_bins(core.building_key(i)).iter().filter(|bin| FilledBin::is_ready(bin)).count()
}

// Two workplaces with full bins, one of them with a truck's gate and docks of its own, and a
// station: the trucks leave their bays, stand off the lane at each kerb and never at the other's
// dock, empty the bins, tip in their own bays and stay there.
#[test]
fn trucks_empty_bins_from_the_kerb_and_stay_in_their_bays() {
    let mut core = town();
    let station = put(&mut core, STATION, -180.0);
    let depot = put(&mut core, DEPOT, 165.0);
    // The station's yard under another name: a workplace with docks and no trucks.
    let entry = core.allocator.registry.get(STATION).unwrap();
    let (mut manifest, dir) = (entry.manifest.clone(), entry.asset_dir.clone());
    manifest.asset_id = "docked".into();
    core.allocator.registry.register("test", manifest, dir);
    core.refresh_after_asset_registry();
    let docked = put(&mut core, "test:docked", -60.0);
    for i in [depot, docked] {
        let building = &mut core.allocator.buildings[i];
        (building.zone_type, building.worker_count) = (ZoneType::Commercial, 40);
    }
    for slot in 0..4 * SLOTS_PER_DAY {
        core.throw_garbage_away(slot);
    }
    for i in [depot, docked] {
        core.allocator.buildings[i].worker_count = 0;
        assert!(full_bins(&core, i) > 0);
    }
    core.time.day_index += 2;
    core.time.speed_multiplier = 1.0;
    let gates = |core: &SimCore, i: usize| {
        core.parking.building_docks(core.building_key(i) as u64).count()
    };
    assert_eq!((gates(&core, station), gates(&core, docked)), (4, 4), "both have docks");
    let (mut stood, mut on_road, mut tipped) = (Vec::new(), false, 0);
    for _ in 0..20_000 {
        core.step_frame(0.05);
        let out = trucks(&core);
        for &i in &out {
            let (trip, at) = (&core.agents.parking_trip[i], &core.agents);
            on_road |= at.transit[i] == TRANSIT_NETWORK;
            if core.empties_bins(i) {
                assert_ne!(at.transit[i], TRANSIT_NETWORK, "it stands out of the lane");
                if !stood.contains(&trip.target) {
                    stood.push(trip.target);
                }
            }
            if trip.phase == ParkingTripPhase::AtDock {
                assert_eq!(trip.target as i64, core.building_key(station), "only its own base's");
                tipped += 1;
            }
        }
        if out.is_empty() && !stood.is_empty() && [depot, docked].iter().all(|&i| full_bins(&core, i) == 0) {
            break;
        }
    }
    assert!(on_road && tipped > 0);
    let mut both = [depot, docked].map(|i| core.building_key(i) as u64);
    both.sort_unstable();
    stood.sort_unstable();
    assert_eq!(stood, both, "each kerb once");
    assert_eq!(core.truck_loads(), [(0, true); 2]);
    // At home both are drawn in their bays, and a click finds them.
    core.show_changed_yards();
    for v in core.seen_services().filter(|v| v.half_length == 4.0).collect::<Vec<_>>() {
        assert!(!v.on_lane && !v.works);
        assert_eq!(core.service_near(Vector2::new(v.at.x, v.at.z), 1.0).unwrap().0, v.id);
    }
}

// A truck whose next stop is pulled down goes home, and one whose station goes is gone with it.
#[test]
fn a_removed_building_takes_the_trucks_bound_for_it_off_the_road() {
    let mut core = town();
    let station = put(&mut core, STATION, -180.0);
    let depot = put(&mut core, DEPOT, 165.0);
    core.allocator.buildings[depot].zone_type = ZoneType::Commercial;
    core.allocator.buildings[depot].worker_count = 40;
    for slot in 0..4 * SLOTS_PER_DAY {
        core.throw_garbage_away(slot);
    }
    core.time.day_index += 2;
    core.time.speed_multiplier = 1.0;
    // The routes and the docks are ready after some frames.
    for _ in 0..40 {
        core.step_frame(0.05);
    }
    core.send_trucks();
    assert_eq!(trucks(&core).len(), 1, "one building, one truck");
    let key = core.building_key(station);
    assert!(core.bulldoze_building(depot));
    assert_eq!((trucks(&core).len(), core.truck_loads()), (0, vec![(0, true); 2]));
    let station = core.allocator.building_handles
        .resolve(crate::simulation::core::handles::Handle::from_bits(key as u64)).unwrap();
    assert!(core.bulldoze_building(station));
    core.send_trucks();
    assert!(core.truck_loads().is_empty());
}
