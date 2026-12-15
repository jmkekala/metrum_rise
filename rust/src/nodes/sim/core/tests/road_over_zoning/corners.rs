// SPDX-License-Identifier: GPL-3.0-or-later

//! Block corners (`ZONE-16`): a cell's road test leaves out a triangle at each of its corners,
//! where a junction's sidewalk rounds the block corner, so every corner keeps its cell and a
//! side street drawn flush beside a lot takes only the lot under it (rule 1). A building's walls
//! never stand on a road: a design built into its lot's corner is refused on a corner lot, and a
//! road that meets such walls takes the lot (rule 2). A corner lot's hedge on its street side
//! stands inset as its front row does, clear of the sidewalk, every module laid.

use super::*;

// The fixture house's model bounds (`register_houses`), clear of its lot lines.
const HOUSE_MODEL: [[f32; 3]; 2] = [[-0.75, 0.0, -0.75], [0.75, 1.0, 0.75]];

// The street of `street_on`, with the side street `SIDE` when `side`, and houses of the one
// asset `house` (a manifest, its one mesh part imported with `bounds`) grown on its south curb
// from x -60 to 60.
fn street_grown_with(house: &str, bounds: [[f32; 3]; 2], side: bool) -> (SimCore, Vec<usize>) {
    let mut core = test_core();
    core.benchmark_mode = false;
    core.treasury.balance = 1.0e9;
    let mut manifest: crate::assets::AssetManifest = toml::from_str(house).unwrap();
    manifest.mesh_parts[0].imported_bounds = Some(bounds);
    core.allocator
        .registry
        .register("fixture", manifest, String::new());
    commit_ready(
        &mut core,
        vec![
            Vector3::new(-150.0, 0.0, 0.0),
            Vector3::new(150.0, 0.0, 0.0),
        ],
    );
    if side {
        assert_eq!(commit(&mut core, &SIDE), "");
        core.adopt_pending_cell_lots();
    }
    let street = (0..core.region_graph.edge_count())
        .filter(|&edge| !core.region_graph.edge(edge).deleted)
        .find(|&edge| {
            let points = &core.region_graph.edge(edge).physical_geometry;
            points.iter().all(|p| p.z.abs() < 1e-3) && points.iter().any(|p| p.x < -1.0)
        })
        .expect("the street west of the side street");
    let houses = grow(&mut core, street, -1.0, [-60.0, 60.0]);
    (core, houses)
}

// A house with a medium hedge round its yard and walls clear of its lot lines (the fixture
// house's), without paving, so every hedge row runs whole.
const HEDGED_HOUSE: &str = r#"
asset_id = "building.residential.hedged_house"
display_name = "Hedged House"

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

[building.yard_hedge]
hedge = "medium"

[[mesh_parts]]
name = "part_1"
position = [2.07, 0, 0.14]
rotation_degrees = [0, 0, 0]
scale = 7

[[mesh_parts.lods]]
file = "building-type-b.glb"
distance_min_m = 0

[[anchors]]
type = "entrance"
name = "main"
position = [4.03, 0, -2.71]
forward = [0, 0, -1]
"#;

// Rule 3 of the user's decisions: on a corner lot the hedge row beside the side street stands
// `FRONT_INSET_M` inside the lot line, as the front row does, and every module of it is laid:
// none stands on the side street's sidewalk. The rows two neighbouring lots share still stand
// once, on their common lot line.
#[test]
fn a_corner_lots_hedge_runs_whole_inside_its_street_side() {
    use crate::assets::asset::FRONT_INSET_M;
    let (mut core, houses) = street_grown_with(HEDGED_HOUSE, HOUSE_MODEL, true);
    crate::nodes::simulation_node::vegetation_api::publish_yards(&mut core);
    let modules: Vec<_> = core
        .vegetation_edits
        .yard_hedges()
        .flat_map(|(_, laid)| laid.iter().map(|(_, plant)| (plant.x, plant.z)))
        .collect();
    // The houses grow west of the side street (`street_grown_with`): the corner lot there runs
    // from the side street's sidewalk at x -5 to x -25.
    assert!(
        houses.iter().any(|&house| {
            let x = core.allocator.buildings[house].center_x;
            (-25.0..-5.0).contains(&x)
        }),
        "a house on the corner lot"
    );
    let on_lot_depth = |z: f32| z < -5.0 && z > -25.5;
    // Its street-side row stands inset from the sidewalk, from its back line (25 m from the
    // street's centreline) to its front row's line: 19.25 m and the half width it runs on into
    // the back row, 20 modules, none skipped; no module stands on the sidewalk's edge.
    let line = -(5.0 + FRONT_INSET_M);
    let row = modules
        .iter()
        .filter(|(x, z)| (x - line).abs() < 0.05 && on_lot_depth(*z))
        .count();
    assert_eq!(row, 20, "the corner lot's street-side row: {modules:?}");
    assert!(
        modules
            .iter()
            .all(|(x, z)| !(on_lot_depth(*z) && (x + 5.0).abs() < 0.3)),
        "no module on the side street's sidewalk edge"
    );
    // The lot line between the corner lot and its neighbour carries one row, shared: along
    // its 18 m between the front and back rows' ends, one module a metre, not two.
    let shared = modules
        .iter()
        .filter(|(x, z)| (x + 25.0).abs() < 0.3 && *z < -6.5 && *z > -24.5)
        .count();
    assert!((16..=20).contains(&shared), "one shared row: {shared}");
}
