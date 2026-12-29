// SPDX-License-Identifier: GPL-3.0-or-later

//! A 25 m truck and trailer (`TRAFFIC-50`) dispatched by the logistics system, saved and loaded, and
//! drawn with its dolly and trailer (`RENDER-101`).

use super::*;
use crate::nodes::sim::core::frame::FRAME_DT_S;
use crate::nodes::sim::core::scenario::save_fixtures::save_and_load;
use crate::nodes::sim::core::street_scene::{
    add_street, blank_world, dispatch_load, dispatch_truck, place_kind_at, register_entries,
};
use crate::assets::test_pack::hillside_setback_entries;
use crate::simulation::economy::agents::{
    TRANSIT_INTERSECTION, VEHICLE_FREIGHT_BULK_COMBINATION, VEHICLE_FREIGHT_COMBINATION,
};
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

// A peat load's truck and trailer keeps its own vehicle type in a save (`ECON-51`) and still
// counts as a combination.
#[test]
fn a_saved_peat_load_keeps_its_vehicle_type() {
    let (mut core, yards) = street_with_two_yards();
    let class = CarrierClass::Combination;
    let lead = dispatch_load(&mut core, yards[1], yards[0], class, "peat").unwrap();
    assert_eq!(core.agents.vehicle_type[lead], VEHICLE_FREIGHT_BULK_COMBINATION);
    let path = std::env::temp_dir().join(format!("metrum-econ51-{}.sqlite", std::process::id()));
    let loaded = save_and_load(&mut core, &path);
    std::fs::remove_file(&path).unwrap();
    assert_eq!(loaded.agents.vehicle_type[lead], VEHICLE_FREIGHT_BULK_COMBINATION);
    assert_eq!((core.agents.combinations, loaded.agents.combinations), (1, 1));
    let shipments = |core: &SimCore| -> Vec<_> {
        (core.logistics.shipments.iter()).map(|s| (s.resource_runtime_id, s.carrier_class)).collect()
    };
    assert_eq!(shipments(&core), shipments(&loaded));
}

// Drawn through the snapshot and the frame job, a combination on the road is the timber truck with
// its dolly and trailer pinned behind it, all three carrying their load until the shipment is
// delivered and empty on the way back. Without the timber models it is the rigid truck, alone.
#[test]
fn a_combination_is_drawn_with_its_trailer_loaded_out_and_empty_back() {
    use crate::nodes::sim::core::RenderSnapshot;
    use crate::nodes::sim::render::agent_frame::{AgentFrame, CAR_ROW, FrameView};
    use crate::nodes::sim::render::vehicle_catalogue::{LOAD_HIDDEN, VehicleCatalogue};
    use crate::simulation::economy::logistics::ShipmentStatus;
    let mut core = blank_world(|_| {});
    add_street(&mut core, &[Vector2::new(-250.0, 0.0), Vector2::new(250.0, 0.0)]).unwrap();
    let ids = register_entries(&mut core, hillside_setback_entries());
    let factory = ids.iter().find(|id| id.ends_with("machinery_factory_1")).unwrap();
    let yards = [-110.0, 110.0]
        .map(|along| place_kind_at(&mut core, factory, 0, along, 1.0, None).unwrap());
    core.publish_road_tool_view();
    core.time.speed_multiplier = 1.0;
    let lead = dispatch_truck(&mut core, yards[0], yards[1], CarrierClass::Combination).unwrap();
    for _ in 0..3_000 {
        if core.agents.transit[lead] == crate::simulation::economy::agents::TRANSIT_NETWORK {
            break;
        }
        core.step_frame(FRAME_DT_S);
    }
    let mut frame = AgentFrame::default();
    let mut draw = |core: &mut SimCore| -> Vec<(u8, Vec<f32>)> {
        let snapshot: RenderSnapshot = core.build_snapshot();
        frame.take_snapshot(&snapshot);
        frame.view = FrameView { alpha: 1.0, watch: -1, ..FrameView::default() };
        frame.smooth_cars();
        frame.finish();
        (0..frame.smoother.bucket_count() as u8)
            .map(|key| (key, frame.smoother.drawn_bucket(key).to_vec()))
            .filter(|(_, rows)| !rows.is_empty())
            .collect()
    };
    let mut registry = crate::assets::AssetRegistry::new();
    let [truck, dolly, trailer] =
        crate::assets::authoring::model_draft::vehicle::fixtures::timber_assets();
    // The same truck as a pack without its followers has it.
    let mut alone = truck.clone();
    alone.vehicle.as_mut().unwrap().towed.clear();
    registry.register("vehicles", alone, String::new());
    core.vehicle_catalogue = VehicleCatalogue::from_registry(&registry);
    assert_eq!(draw(&mut core).len(), 1);
    for asset in [truck, dolly, trailer] {
        registry.register("vehicles", asset, String::new());
    }
    core.vehicle_catalogue = VehicleCatalogue::from_registry(&registry);
    core.vehicle_catalogue.revision = 2;
    let id = core.agents.freight_shipment_id[lead];
    let shipment = core.logistics.shipment_index(id).unwrap();
    for (status, hidden) in [
        (ShipmentStatus::InTransit, 0),
        (ShipmentStatus::Returning, LOAD_HIDDEN),
        (ShipmentStatus::InTransit, 0),
    ] {
        core.logistics.shipments[shipment].status = status;
        let drawn = draw(&mut core);
        // The looks by asset id: dolly, trailer, truck.
        assert_eq!(drawn.iter().map(|(key, _)| *key).collect::<Vec<_>>(), [0, 4, 8]);
        let origin = |k: usize| glam::Vec3::new(drawn[k].1[3], drawn[k].1[7], drawn[k].1[11]);
        assert!((origin(2).distance(origin(0)) - 8.2).abs() < 0.01);
        assert!((origin(2).distance(origin(1)) - 16.9).abs() < 0.02);
        for (_, rows) in &drawn {
            assert_eq!(rows.len(), CAR_ROW);
            assert_eq!(rows[14] as u32 & LOAD_HIDDEN, hidden, "{status:?}");
            assert_eq!(rows[14..], drawn[2].1[14..]);
        }
    }
    // A rigid truck never carries the bit.
    core.agents.vehicle_type[lead] = crate::simulation::economy::agents::VEHICLE_FREIGHT_DELIVERY;
    core.logistics.shipments[shipment].status = ShipmentStatus::Returning;
    assert!(draw(&mut core).iter().all(|(_, rows)| rows[14] as u32 & LOAD_HIDDEN == 0));
}
