// SPDX-License-Identifier: GPL-3.0-or-later

//! The junction rule for freight gates (`ZONE-23`): on any asset, a freight Driveway's kerb cut
//! lies wholly between the junction mouths, so placement refuses an asset for a lot where its gate
//! would reach into a junction rather than build it without its dock; a cut touching the mouth is
//! clear; the lot proof names the junction when a mouth comes to lie over a placed gate.

use super::*;
use crate::simulation::buildings::allocator::{BuildingAllocator, DemandSpawnPlacementRejection};
use crate::simulation::economy::demand::DemandSpawnAction;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::parking::{KERB_CUT_IN_JUNCTION, lots::lot_proof};

// An ordinary 2 x 2 yard `name`, local -z its front: a freight gate 6 m wide on the front edge
// at local x `gate_x` (5 m from the lot's side at -5 or 5, as the Kuopio factories' gates), one
// loading bay straight in from it, the whole lot paved.
fn front_yard(name: &str, gate_x: f32) -> String {
    format!(
        r#"
asset_id = "building.residential.{name}"
display_name = "Front Yard"

[building]
placement_mode = "zoned_private"
zone_type = "residential"
density = "low"
lot_width_cells = 2
lot_depth_cells = 2
frontage_forward = [0, 0, -1]
level = 1
household_capacity = 1
flat_size_m2 = 100.0

[[mesh_parts]]
name = "walls"
position = [0, 0, 0]
rotation_degrees = [0, 0, 0]
scale = 1

[[mesh_parts.lods]]
file = "building-type-b.glb"
distance_min_m = 0

[[anchors]]
type = "entrance"
name = "main"
position = [-6, 0, -10]
forward = [0, 0, -1]

[[anchors]]
type = "driveway"
name = "truck_gate"
position = [{gate_x}, 0, -10]
forward = [0, 0, 1]
width_m = 6
vehicle_class = "freight"

[[anchors]]
type = "loading_bay"
name = "bay"
position = [{gate_x}, 0, -1.5]
forward = [0, 0, 1]
width_m = 3.5
length_m = 8
vehicle_class = "freight"

[[site_surfaces]]
material = "asphalt"
vertices = [[-10, -10], [10, -10], [10, 10], [-10, 10]]
"#
    )
}

// The yard's walls: a block in its far west corner, clear of the truck's way.
const YARD_WALLS: [[f32; 3]; 2] = [[-9.5, 0.0, 6.0], [-7.5, 6.0, 9.5]];

// The T with `yards` grown on the street's south rows, the buildings completed and published.
fn grown_yards(yards: &[String]) -> (SimCore, Vec<usize>) {
    let (mut core, grown) = grown_t(yards, YARD_WALLS, Some(&SIDE));
    core.publish_pending_building_site_changes();
    for &b in &grown {
        core.complete_construction_site(b);
    }
    (core, grown)
}

// The street's west edge, into the T's node at x = 0: its index and its mouth's distance from the
// node, the node end's clip.
fn west_mouth(graph: &RegionGraph) -> (usize, f32) {
    (0..graph.edge_count())
        .find_map(|index| {
            let edge = graph.edge(index);
            let points = &edge.physical_geometry;
            let along_street = points.iter().all(|p| p.z.abs() < 1e-3 && p.x < 1e-3);
            if edge.deleted || !along_street {
                return None;
            }
            let into_node = points[0].x < points[points.len() - 1].x;
            Some((
                index,
                if into_node {
                    edge.end_clip
                } else {
                    edge.start_clip
                },
            ))
        })
        .expect("the street's west edge")
}

// The buildings on the T's two corner lots (centres 15 m either side of the side street): the
// west one fronts the street, the east one the side street.
fn corner_buildings(core: &SimCore) -> Vec<usize> {
    (0..core.allocator.buildings.len())
        .filter(|&b| core.allocator.buildings[b].center_x.abs() < 20.0)
        .collect()
}

// The docks the lot proof gives building `b` on `graph`, and its dock reasons.
fn docks(core: &SimCore, b: usize, graph: &RegionGraph) -> (usize, Vec<String>) {
    let proof = lot_proof(&core.allocator, b, graph, &core.transit_network.roadbed);
    (proof.docks.len(), proof.dock_issues)
}

// Bar 1: a gate 5 m from the lot's side towards the junction reaches 3 m into it on both corner
// lots (the dump's `b22` and `b32`): placement refuses the yard there with `DrivewayAtJunction`,
// so no candidate offers it and the lots stay free. The mid-block lots take it, and with the
// mirrored yard registered too, its gate 5 m from the far side, the corner lots take that one.
// Each yard proves its dock.
#[test]
fn a_freight_gate_in_the_junction_refuses_the_asset_for_that_lot() {
    let (mut core, grown) = grown_yards(&[front_yard("near_gate", -5.0)]);
    assert_eq!(grown.len(), 4, "the mid-block lots take the yard");
    assert!(
        corner_buildings(&core).is_empty(),
        "the corner lots stay free"
    );
    for &b in &grown {
        let (count, reasons) = docks(&core, b, &core.region_graph);
        assert_eq!(count, 1, "building {b}: {reasons:?}");
    }
    let asset_id = core.allocator.buildings[grown[0]].asset_id.clone();
    let free: Vec<_> = core
        .zoning
        .parcels()
        .iter()
        .filter(|parcel| parcel.occupied_building().is_none())
        .map(|parcel| parcel.id().raw())
        .collect();
    assert_eq!(free.len(), 2, "the corner lots");
    for parcel_id in free {
        let action = DemandSpawnAction {
            parcel_id: LandId::from_raw(parcel_id),
            asset_id: asset_id.clone(),
        };
        let placed = core.allocator.execute_demand_spawn_action(
            &action,
            &mut core.zoning,
            &core.region_graph,
            &core.transit_network.roadbed,
            &core.heightmap,
            core.demand.runtime_catalog(),
            core.demand.runtime_tuning(),
        );
        assert_eq!(
            placed,
            Err(DemandSpawnPlacementRejection::DrivewayAtJunction)
        );
    }

    let (core, grown) = grown_yards(&[front_yard("near_gate", -5.0), front_yard("far_gate", 5.0)]);
    assert_eq!(grown.len(), 6, "every lot");
    let corners = corner_buildings(&core);
    assert_eq!(corners.len(), 2, "both corner lots");
    for &b in &corners {
        assert!(core.allocator.buildings[b].asset_id.ends_with("far_gate"));
    }
    for &b in &grown {
        let (count, reasons) = docks(&core, b, &core.region_graph);
        assert_eq!(count, 1, "building {b}: {reasons:?}");
    }
}

// Bars 1 and 2: a gate whose kerb cut ends exactly at the mouth (the dump's `b25` and `b28`) is
// clear: both corner lots take the yard and prove its dock. With the mouth moved 3 m over the
// placed gate, as a road edit may move it, the same building proves no dock and the lot proof
// names the junction; the building stays.
#[test]
fn a_freight_gate_touching_the_mouth_keeps_its_dock() {
    // The west corner lot's yard faces +z, so the asset's local +x points to world -x and its
    // gate stands at the lot's centre less `gate_x`: there, the cut's east end on the mouth.
    let (probe, _) = grown_yards(&[front_yard("far_gate", 5.0)]);
    let (_, mouth) = west_mouth(&probe.region_graph);
    let west = corner_buildings(&probe)
        .into_iter()
        .find(|&b| probe.allocator.buildings[b].center_x < 0.0)
        .expect("the west corner lot");
    let gate_x = probe.allocator.buildings[west].center_x + mouth + 3.0;
    drop(probe);
    let (core, grown) = grown_yards(&[front_yard("touching_gate", gate_x)]);
    assert_eq!(grown.len(), 6, "every lot");
    let corners = corner_buildings(&core);
    assert_eq!(corners.len(), 2, "both corner lots");
    for &b in &corners {
        let (count, reasons) = docks(&core, b, &core.region_graph);
        assert_eq!(count, 1, "building {b}: {reasons:?}");
    }
    let west = *corners
        .iter()
        .find(|&&b| core.allocator.buildings[b].center_x < 0.0)
        .unwrap();
    let (edge, mouth) = west_mouth(&core.region_graph);
    let road = core.region_graph.edge(edge);
    let gate = Vector2::new(core.allocator.buildings[west].center_x - gate_x, 0.0);
    let station = BuildingAllocator::project_point_to_polyline_s(&road.physical_geometry, gate);
    let to_mouth = road.physical_length - mouth - (station + 3.0);
    assert!(
        to_mouth.abs() < 1e-3,
        "the cut touches the mouth: {to_mouth}"
    );

    let mut moved = core.region_graph.clone();
    let road = moved.edge_mut(edge);
    if road.physical_geometry[0].x < road.physical_geometry[1].x {
        road.end_clip += 3.0;
    } else {
        road.start_clip += 3.0;
    }
    let (count, reasons) = docks(&core, west, &moved);
    assert_eq!(count, 0, "{reasons:?}");
    assert!(
        reasons.iter().any(|r| r.ends_with(KERB_CUT_IN_JUNCTION)),
        "{reasons:?}"
    );
}
