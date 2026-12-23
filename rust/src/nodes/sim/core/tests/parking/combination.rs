// SPDX-License-Identifier: GPL-3.0-or-later

//! A 25 m truck and trailer (`TRAFFIC-50`) dispatched by the logistics system, saved and loaded.

use super::*;
use crate::nodes::sim::core::frame::FRAME_DT_S;
use crate::nodes::sim::core::scenario::save_cases::save_and_load;
use crate::nodes::sim::core::street_scene::{
    add_street, blank_world, dispatch_truck, hillside_setback_entries, place_kind_at,
    register_entries,
};
use crate::simulation::economy::agents::{TRANSIT_INTERSECTION, VEHICLE_FREIGHT_COMBINATION};
use crate::simulation::economy::logistics::CarrierClass;
use godot::prelude::Vector2;

// Two factories on the north side of a street, west and east of its crossroads.
fn street_with_two_yards() -> (SimCore, [usize; 2]) {
    let mut core = blank_world(|_| {});
    add_street(&mut core, &[Vector2::new(-250.0, 0.0), Vector2::new(250.0, 0.0)]).unwrap();
    let ids = register_entries(&mut core, hillside_setback_entries());
    let factory = ids.iter().find(|id| id.ends_with("machinery_factory_1")).unwrap();
    let yards = [-110.0, 110.0]
        .map(|along| place_kind_at(&mut core, factory, 0, along, 1.0, None).unwrap());
    add_street(&mut core, &[Vector2::new(0.0, -200.0), Vector2::new(0.0, 200.0)]).unwrap();
    core.publish_road_tool_view();
    core.time.speed_multiplier = 1.0;
    (core, yards)
}

// Sent east, against the lane beside both yards, a combination still leaves and enters by that
// lane (`PARK-49`): it turns at both ends of the street, where a truck crosses and drives straight.
#[test]
fn a_combination_sent_against_its_lane_drives_round() {
    let (mut core, [west, east]) = street_with_two_yards();
    let long = dispatch_truck(&mut core, west, east, CarrierClass::Combination).unwrap();
    let truck = dispatch_truck(&mut core, west, east, CarrierClass::Truck).unwrap();
    let a = &core.agents;
    let (near, far) = (a.planned_attach_lane_id[long], a.planned_attach_lane_id[truck]);
    assert_ne!(near, far);
    assert_ne!(a.planned_detach_lane_id[long], a.planned_detach_lane_id[truck]);
}

// Saved while its trailer lies across a junction, the game loads with the same lane buckets and
// the tail rule on, and its vehicles, a truck behind the trailer among them, go on as in the
// running game: the same lane, distance, speed and buckets after every frame, bit for bit.
#[test]
fn a_combination_saved_mid_junction_goes_on_as_the_running_game() {
    let (mut core, yards) = street_with_two_yards();
    // West, on the lane beside both yards: a combination leaves and enters by no other (`PARK-49`).
    let lead = dispatch_truck(&mut core, yards[1], yards[0], CarrierClass::Combination).unwrap();
    dispatch_truck(&mut core, yards[1], yards[0], CarrierClass::Truck).unwrap();
    assert_eq!(core.agents.vehicle_type[lead], VEHICLE_FREIGHT_COMBINATION);
    let crossing = |core: &SimCore| core.agents.transit[lead] == TRANSIT_INTERSECTION;
    for _ in 0..3_000 {
        if crossing(&core) {
            break;
        }
        core.step_frame(FRAME_DT_S);
    }
    let a = &core.agents;
    assert!(
        crossing(&core),
        "the combination reached the junction: transit {}, lane {}, at {}, path {:?}",
        a.transit[lead], a.current_lane_id[lead], a.lane_distance[lead], a.current_path[lead],
    );
    let lane = a.current_lane_id[lead];
    let path = std::env::temp_dir().join(format!("metrum-traffic50-{}.sqlite", std::process::id()));
    let mut loaded = save_and_load(&mut core, &path);
    std::fs::remove_file(&path).unwrap();
    assert_eq!((core.agents.combinations, loaded.agents.combinations), (1, 1));
    assert_eq!(core.agents.lane_buckets[lane].len(), 1);
    let state = |core: &SimCore| -> Vec<_> {
        let a = &core.agents;
        (0..a.len())
            .map(|i| {
                (
                    a.transit[i],
                    a.current_lane_id[i],
                    a.lane_distance[i].to_bits(),
                    a.speed[i].to_bits(),
                )
            })
            .collect()
    };
    assert_eq!(state(&core), state(&loaded), "at the load");
    assert_eq!(core.agents.lane_buckets, loaded.agents.lane_buckets, "at the load");
    for frame in 0..300 {
        core.step_frame(FRAME_DT_S);
        loaded.step_frame(FRAME_DT_S);
        assert_eq!(state(&core), state(&loaded), "frame {frame}");
        assert_eq!(core.agents.lane_buckets, loaded.agents.lane_buckets, "frame {frame}");
    }
    assert!(!crossing(&core), "the combination drove on");
}
