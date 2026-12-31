// SPDX-License-Identifier: GPL-3.0-or-later

//! The day's traffic of a road (`CIV-02`): each vehicle counts once a road it drives onto, by the
//! weight of its kind, whatever the length of a tick.

use super::support::*;
use super::*;
use crate::simulation::economy::agents::{VEHICLE_AMBULANCE, VEHICLE_GARBAGE_TRUCK, VEHICLE_HEARSE, VEHICLE_SWEEPER, traffic_weight};

#[test]
fn a_vehicle_counts_once_a_road_at_every_speed_of_the_game() {
    let kinds = [
        (0, 1),
        (3, 1),
        (VEHICLE_FREIGHT_VAN, 3),
        (VEHICLE_HEARSE, 3),
        (VEHICLE_AMBULANCE, 3),
        (VEHICLE_SWEEPER, 3),
        (VEHICLE_GARBAGE_TRUCK, 6),
        (VEHICLE_FREIGHT_DELIVERY, 6),
        (VEHICLE_FREIGHT_COMBINATION, 10),
        (VEHICLE_FREIGHT_BULK_COMBINATION, 10),
    ];
    // Ticks of 1x and of 32x at 20 frames a second.
    for delta in [0.05, 1.6] {
        let (mut network, mut graph, lanes) = build_two_edge_road(2, 1);
        let mut agents = AgentSystem::new();
        for (row, &(kind, weight)) in kinds.iter().enumerate() {
            assert_eq!(traffic_weight(kind), weight);
            // Two rows close behind one another, so that some change their lane.
            let i = place_on_lane(&mut agents, 0, lanes[row % 2], 90.0 - 12.0 * row as f32, 5.0);
            agents.vehicle_type[i] = kind;
            agents.current_path[i] = vec![0, 1, 2];
        }
        agents.recount_combinations();
        let walk = fwd_foot_lanes(&network, 0)[0];
        let walker = place_on_lane(&mut agents, 0, walk, 95.0, 1.0);
        agents.transit_mode[walker] = MODE_WALK;
        agents.current_path[walker] = vec![0, 1, 2];
        for _ in 0..(60.0 / delta) as u32 {
            agents.tick(
                &BuildingAllocator::new(),
                &mut network,
                &mut graph,
                delta,
                &test_clock(0, 0),
            );
        }
        // Nothing for the road they stood on, one entry each for the next.
        let counts: Vec<u32> = graph.traffic_counts().collect();
        assert_eq!(counts, [0, 46], "ticks of {delta} s");
    }
}

#[test]
fn a_car_put_back_on_its_road_by_an_edit_is_not_counted() {
    let (mut network, mut graph, lanes) = build_two_edge_road(1, 1);
    let mut agents = AgentSystem::new();
    let i = place_on_lane(&mut agents, 0, lanes[0], 20.0, 5.0);
    agents.agents.hold_for_lane_attach(i, &network.lane_system, lanes[0], 30.0, 0);
    agents.tick(&BuildingAllocator::new(), &mut network, &mut graph, 0.05, &test_clock(0, 0));
    assert_eq!(agents.current_lane_id[i], lanes[0], "back on its lane");
    assert_eq!(graph.traffic_counts().sum::<u32>(), 0);
}
