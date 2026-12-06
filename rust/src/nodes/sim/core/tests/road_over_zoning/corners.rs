// SPDX-License-Identifier: GPL-3.0-or-later

//! Block corners (`ZONE-16`): a cell's road test leaves out a triangle at each of its corners,
//! where a junction's sidewalk rounds the block corner, so every corner keeps its cell and a
//! side street drawn flush beside a lot takes only the lot under it (rule 1). A building's walls
//! never stand on a road: a design built into its lot's corner is refused on a corner lot, and a
//! road that meets such walls takes the lot (rule 2). A corner lot's hedge on its street side
//! stands inset as its front row does, clear of the sidewalk, every module laid.

use super::*;
use crate::nodes::sim::core::tests::road_crosswalks::{arm_towards, live_arms};
use crate::nodes::sim::zoning::footprint_blocked;
use crate::simulation::network::pockets::PocketRequest;
use crate::simulation::network::roadbed::EdgeEnd;
use crate::simulation::network::roundabouts::{RoundaboutRequest, RoundaboutSite};
use crate::simulation::zoning::cells::GridFrame;
use std::collections::BTreeSet;

type Cell = (GridFrame, i32, i32);

// The world's cells generated afresh on a copy of the zoning, with the game's road exclusion
// (`real`) and with none, the corridor test alone (`free`).
fn generated(core: &mut SimCore) -> (BTreeSet<Cell>, BTreeSet<Cell>) {
    core.precompute_road_mesh_data();
    core.prepare_cell_site_queries();
    let half = DVec2::new(
        f64::from(core.config.width_m),
        f64::from(core.config.height_m),
    ) * 0.5;
    let world = CellBounds {
        min: -half,
        max: half,
    };
    let cells = |zoning: &crate::simulation::zoning::ZoningSystem| {
        let mut set = BTreeSet::new();
        zoning.cells.visit_in_bounds(world, |key| {
            set.insert((zoning.cells.frame(key.grid).unwrap(), key.x, key.y));
        });
        set
    };
    let (mut real, mut free) = (core.zoning.clone(), core.zoning.clone());
    let (allocator, roads, cell_m) = (
        &core.allocator,
        &core.transit_network.roadbed,
        core.config.zone_cell_m,
    );
    real.generate_cells(&core.region_graph, world, |corners| {
        footprint_blocked(
            &allocator.field_clearance,
            &allocator.extraction_clearance,
            allocator,
            roads,
            cell_m,
            corners,
        )
    });
    free.generate_cells(&core.region_graph, world, |_| false);
    (cells(&real), cells(&free))
}

// Asserts that the road test removes no cell the corridors leave (no cell lost to a junction's
// rounding or a sliver of a ring or pocket) and returns the cells.
fn assert_no_cell_lost(core: &mut SimCore, label: &str) -> BTreeSet<Cell> {
    let (real, free) = generated(core);
    let lost: Vec<_> = free.difference(&real).collect();
    assert!(
        lost.is_empty(),
        "{label}: cells lost to the road test: {lost:?}"
    );
    assert_eq!(real, free, "{label}");
    real
}

// The cells standing in a block corner: in the quadrant between two roads of a junction or an L
// corner, each the first cell out from both roads' sidewalks along its lattice's axes. `offset`
// is a half road, a sidewalk and half a cell: the centre's distance from the node when both
// roads' lattices are in phase; out of phase, the cell's row along one road is shifted by less
// than a cell.
fn corner_cells(core: &SimCore, cells: &BTreeSet<Cell>, offset: f64) -> usize {
    let graph = &core.region_graph;
    let point = |node: u32| {
        let pos = graph.node(node).pos;
        DVec2::new(f64::from(pos.x), f64::from(pos.z))
    };
    // Each node with the directions its roads leave it in.
    let nodes: Vec<(DVec2, Vec<DVec2>)> = (0..graph.node_count() as u32)
        .map(|node| {
            let arms = live_arms(core, node)
                .into_iter()
                .map(|edge| {
                    let edge = graph.edge(edge);
                    let [a, b] = [edge.start_node, edge.end_node].map(|n| graph.get_valid_node(n));
                    let other = if a == node { b } else { a };
                    (point(other) - point(node)).normalize()
                })
                .collect();
            (point(node), arms)
        })
        .collect();
    cells
        .iter()
        .filter(|(frame, x, y)| {
            let centre = frame.world(f64::from(*x) + 0.5, f64::from(*y) + 0.5);
            let (u, v) = frame.axes();
            nodes.iter().any(|(node, arms)| {
                let d = centre - *node;
                let along = |axis: DVec2| {
                    let side = axis * d.dot(axis).signum();
                    (offset - 0.3..offset + 9.7).contains(&d.dot(axis).abs())
                        && arms.iter().any(|arm| arm.dot(side) > 0.99)
                };
                along(u) && along(v)
            })
        })
        .count()
}

fn roads(core: &mut SimCore, lanes: i32, segments: &[&[(f32, f32)]]) {
    for segment in segments {
        let points: Vec<_> = segment
            .iter()
            .map(|&(x, z)| Vector3::new(x, 0.0, z))
            .collect();
        assert!(
            core.add_road_internal(points, lanes, lanes).committed,
            "{segment:?}"
        );
    }
}

fn scenario_core() -> SimCore {
    let mut core = test_core();
    core.treasury.balance = 1.0e9;
    core
}

// The network of the user's dump (2026-11-26): blocks 70 and 130 m deep on a grid turned about
// 3.4 degrees, with six T junctions and four L corners. Every block corner keeps its cell: two
// at each T and the inner one at each L, each centred 10 m from its node along both axes.
#[test]
fn every_block_corner_of_the_dumped_grid_has_its_cell() {
    let nodes = [
        (57.241_44, 29.873_32),
        (53.137_405, -40.006_27),
        (-76.638_96, -32.384_495),
        (-72.534_935, 37.495_094),
        (-80.1567, -92.28128),
        (49.619_667, -99.903_05),
        (-142.414_53, 41.599_125),
        (-150.036_32, -88.177_26),
        (119.499_25, -104.007_09),
        (127.121_025, 25.769_295),
    ];
    let edges = [
        (1, 2),
        (2, 3),
        (3, 4),
        (4, 1),
        (3, 5),
        (5, 6),
        (6, 2),
        (4, 7),
        (7, 8),
        (8, 5),
        (6, 9),
        (9, 10),
        (10, 1),
    ];
    let mut core = scenario_core();
    for (a, b) in edges {
        roads(&mut core, 1, &[&[nodes[a - 1], nodes[b - 1]]]);
    }
    let cells = assert_no_cell_lost(&mut core, "dumped grid");
    assert_eq!(corner_cells(&core, &cells, 10.0), 16);
}

// Blocks of every road width, a T, a crossing, a T of a wider and a narrower road: each right
// angle of a block keeps its corner cell.
#[test]
fn every_right_angle_corner_keeps_its_cell_on_every_road_width() {
    for lanes in [1, 2, 3] {
        let mut core = scenario_core();
        roads(
            &mut core,
            lanes,
            &[
                &[(-120.0, 0.0), (120.0, 0.0)],
                &[(-120.0, 0.0), (-120.0, 140.0)],
                &[(120.0, 0.0), (120.0, 140.0)],
                &[(-120.0, 140.0), (120.0, 140.0)],
                &[(0.0, 0.0), (0.0, 140.0)],
                &[(0.0, 0.0), (0.0, -140.0)],
            ],
        );
        let cells = assert_no_cell_lost(&mut core, &format!("blocks of {lanes}+{lanes} lanes"));
        // The inner corner of each of the four Ls, two at the T, four at the crossing.
        let offset = f64::from(core.region_graph.edges()[0].width) * 0.5 + 1.5 + 5.0;
        assert_eq!(
            corner_cells(&core, &cells, offset),
            4 + 2 + 4,
            "blocks of {lanes}+{lanes} lanes"
        );
    }
    let mut core = scenario_core();
    roads(&mut core, 2, &[&[(-150.0, 0.0), (150.0, 0.0)]]);
    roads(&mut core, 1, &[&[(0.0, 0.0), (0.0, 150.0)]]);
    assert_no_cell_lost(&mut core, "T of a 2+2 and a 1+1 road");
}

// A ring's arm and a turn pocket take no cell beside them for a sliver of their surface: the
// rows beside them stand whole.
#[test]
fn a_ring_and_a_pocket_keep_the_rows_beside_them() {
    let crossing = || {
        let mut core = scenario_core();
        roads(
            &mut core,
            1,
            &[
                &[(-150.0, 0.0), (150.0, 0.0)],
                &[(0.0, -150.0), (0.0, 150.0)],
            ],
        );
        core.precompute_road_mesh_data();
        let node = (0..core.region_graph.node_count() as u32)
            .find(|&node| live_arms(&core, node).len() == 4)
            .expect("the crossing");
        (core, node)
    };
    let (mut core, node) = crossing();
    assert!(core.place_roundabout_internal(RoundaboutRequest {
        site: RoundaboutSite::Junction(node),
        diameter_m: 36.0,
    }));
    assert_no_cell_lost(&mut core, "a 36 m ring");

    let (mut core, node) = crossing();
    let arm = arm_towards(&core, node, Vector3::new(-150.0, 0.0, 0.0));
    let end = if core
        .region_graph
        .get_valid_node(core.region_graph.edge(arm).end_node)
        == node
    {
        EdgeEnd::End
    } else {
        EdgeEnd::Start
    };
    assert!(core.set_road_pocket_internal(PocketRequest {
        edge: arm,
        end,
        left: false,
        right: true,
        body_m: 30.0,
    }));
    assert_no_cell_lost(&mut core, "a right turn pocket");
}

// The lots of `houses`, each with its lot's west and east x, west to east.
fn lot_spans(core: &SimCore, houses: &[usize]) -> Vec<(u64, f32, f32)> {
    let mut spans: Vec<_> = houses
        .iter()
        .map(|&house| {
            let id = core.allocator.buildings[house].parcel_id;
            let corners = core.zoning.parcel_by_raw_id(id.raw()).unwrap().corners();
            let xs = corners.map(|p| p.x);
            (
                id.raw(),
                xs.into_iter().fold(f32::INFINITY, f32::min),
                xs.into_iter().fold(f32::NEG_INFINITY, f32::max),
            )
        })
        .collect();
    spans.sort_by(|a, b| a.1.total_cmp(&b.1));
    spans
}

// Draws a side street from the south into the street whose west sidewalk edge runs along the
// side line between the middle two of `houses`' lots, and returns the lots it took, west to
// east as `lot_spans` lists them, and the lots, by index into that list.
fn side_street_beside(core: &mut SimCore, houses: &[usize]) -> (Vec<(u64, f32, f32)>, Vec<usize>) {
    let spans = lot_spans(core, houses);
    let middle = spans.len() / 2;
    let line = spans[middle].1;
    assert!(
        (spans[middle - 1].2 - line).abs() < 1e-3,
        "neighbouring lots: {spans:?}"
    );
    // A 1+1 road's corridor is 10 m wide: its west edge on the side line.
    let x = line + 5.0;
    assert_eq!(
        commit(
            core,
            &[Vector3::new(x, 0.0, -70.0), Vector3::new(x, 0.0, 0.0)]
        ),
        ""
    );
    let taken = (0..spans.len())
        .filter(|&index| core.zoning.parcel_by_raw_id(spans[index].0).is_none())
        .collect();
    (spans, taken)
}

// Rule 1: a side street drawn flush beside a house takes the lot under it and not its
// neighbour, whose corner only the new junction's sidewalk rounding enters.
#[test]
fn a_side_street_beside_houses_takes_only_the_lot_under_it() {
    let (mut core, houses) = street_with_houses();
    let (spans, taken) = side_street_beside(&mut core, &houses);
    let middle = spans.len() / 2;
    assert_eq!(taken, vec![middle], "{spans:?}");
}

// A house built to its lot's front corners and side lines, the user's city block row of flush
// houses: walls over the whole front half of a 2 x 2 lot.
const FLUSH_HOUSE: &str = r#"
asset_id = "building.residential.flush_row_house"
display_name = "Flush Row House"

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
position = [0, 0, -10]
forward = [0, 0, -1]
"#;

// The imported bounds of the flush house's walls: the front half of its 20 m lot, local -z
// being its front.
const FLUSH_WALLS: [[f32; 3]; 2] = [[-10.0, 0.0, -10.0], [10.0, 6.0, 0.0]];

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

// Rule 2: walls built into a lot's corner stand on no road. The flush house grows mid-block,
// is refused on the corner lots beside a side street (whose sidewalk rounds into the lot's
// corner), and a side street drawn later beside one takes its lot as well as the lot under it.
#[test]
fn a_flush_house_grows_mid_block_and_is_refused_on_a_corner_lot() {
    // A street without a side street: flush houses side by side along it.
    let (mut core, houses) = street_grown_with(FLUSH_HOUSE, FLUSH_WALLS, false);
    assert!(houses.len() >= 4, "flush houses mid-block: {houses:?}");
    let (spans, taken) = side_street_beside(&mut core, &houses);
    let middle = spans.len() / 2;
    assert_eq!(
        taken,
        vec![middle - 1, middle],
        "the lot under the side street and the flush house beside it: {spans:?}"
    );

    // A T: the corner lots beside the side street stay empty, refused for the walls.
    let (core, houses) = street_grown_with(FLUSH_HOUSE, FLUSH_WALLS, true);
    let near_side = |x: f32| x.abs() < 30.0;
    let grown: Vec<_> = houses
        .iter()
        .map(|&house| core.allocator.buildings[house].center_x)
        .collect();
    assert!(
        grown.iter().any(|x| !near_side(*x)),
        "mid-block houses: {grown:?}"
    );
    assert!(
        grown.iter().all(|x| !near_side(*x)),
        "no house on a corner lot: {grown:?}"
    );
    // The corner lots stand, free: the flush design is refused there, and nothing else grows.
    let corner_lots: Vec<_> = core
        .zoning
        .parcels()
        .iter()
        .filter(|parcel| {
            let front = parcel.front_center();
            parcel.cell_lot().is_some() && front.y < 0.0 && near_side(front.x)
        })
        .collect();
    assert!(
        !corner_lots.is_empty(),
        "corner lots beside the side street"
    );
    assert!(corner_lots.iter().all(|parcel| parcel.is_available()));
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

// `street_grown_with` on a T whose street and side street both have `sidewalk_m` sidewalks.
fn t_grown_with_sidewalks(
    house: &str,
    bounds: [[f32; 3]; 2],
    sidewalk_m: f32,
) -> (SimCore, Vec<usize>) {
    let mut core = test_core();
    core.benchmark_mode = false;
    core.treasury.balance = 1.0e9;
    let mut manifest: crate::assets::AssetManifest = toml::from_str(house).unwrap();
    manifest.mesh_parts[0].imported_bounds = Some(bounds);
    core.allocator
        .registry
        .register("fixture", manifest, String::new());
    let street = [Vector3::new(-150.0, 0.0, 0.0), Vector3::new(150.0, 0.0, 0.0)];
    for points in [&street, &SIDE] {
        assert_eq!(commit_with_sidewalks(&mut core, points, sidewalk_m), "");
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

// D3 of the walkways merge (`ROAD-135`): the corner rules keep their fixed 2.0 m cut, the
// rounding of the narrowest sidewalk, and at 3 m and 4 m sidewalks it still holds the junction's
// (smaller) rounding. Every right angle of a block keeps its corner cell, and a corner lot's
// hedge on its street side (`yard_street_edges`) stands inset from the side street's sidewalk as
// at 1.5 m, every module laid, none on the sidewalk's edge.
#[test]
fn wide_sidewalks_keep_every_corner_cell_and_the_street_side_hedge() {
    use crate::assets::asset::FRONT_INSET_M;
    for sidewalk_m in [3.0_f32, 4.0] {
        let label = format!("{sidewalk_m} m sidewalks");
        let mut core = scenario_core();
        for points in [
            [(-120.0, 0.0), (120.0, 0.0)],
            [(-120.0, 0.0), (-120.0, 140.0)],
            [(120.0, 0.0), (120.0, 140.0)],
            [(-120.0, 140.0), (120.0, 140.0)],
            [(0.0, 0.0), (0.0, 140.0)],
            [(0.0, 0.0), (0.0, -140.0)],
        ] {
            let points = points.map(|(x, z)| Vector3::new(x, 0.0, z));
            assert_eq!(commit_with_sidewalks(&mut core, &points, sidewalk_m), "");
        }
        let cells = assert_no_cell_lost(&mut core, &label);
        // The inner corner of each of the four Ls, two at the T, four at the crossing.
        let offset =
            f64::from(core.region_graph.edges()[0].width) * 0.5 + f64::from(sidewalk_m) + 5.0;
        assert_eq!(corner_cells(&core, &cells, offset), 4 + 2 + 4, "{label}");

        let (mut core, houses) = t_grown_with_sidewalks(HEDGED_HOUSE, HOUSE_MODEL, sidewalk_m);
        crate::nodes::simulation_node::vegetation_api::publish_yards(&mut core);
        let modules: Vec<_> = core
            .vegetation_edits
            .yard_hedges()
            .flat_map(|(_, laid)| laid.iter().map(|(_, plant)| (plant.x, plant.z)))
            .collect();
        // The side street's sidewalk ends `kerb` from its centreline; the corner lot runs from
        // there 20 m west, and from the street's sidewalk 20 m south.
        let kerb = 3.5 + sidewalk_m;
        assert!(
            houses.iter().any(|&house| {
                let x = core.allocator.buildings[house].center_x;
                (-(kerb + 20.0)..-kerb).contains(&x)
            }),
            "{label}: a house on the corner lot"
        );
        let on_lot_depth = |z: f32| z < -kerb && z > -(kerb + 20.5);
        let line = -(kerb + FRONT_INSET_M);
        let row = modules
            .iter()
            .filter(|(x, z)| (x - line).abs() < 0.05 && on_lot_depth(*z))
            .count();
        assert_eq!(row, 20, "{label}: the corner lot's street-side row: {modules:?}");
        assert!(
            modules
                .iter()
                .all(|(x, z)| !(on_lot_depth(*z) && (x + kerb).abs() < 0.3)),
            "{label}: no module on the side street's sidewalk edge"
        );
    }
}

// A painted corner cell, whose square the junction's sidewalk rounding enters, saves and loads:
// the load check of the saved roads against the reserved cells tests the same footprint.
#[test]
fn a_painted_corner_cell_saves_and_loads() {
    let (mut core, _) = street_grown_with(HEDGED_HOUSE, HOUSE_MODEL, true);
    let corner = painted(&core)
        .into_iter()
        .find(|&(key, _)| {
            let frame = core.zoning.cells.frame(key.grid).unwrap();
            let centre = frame.world(f64::from(key.x) + 0.5, f64::from(key.y) + 0.5);
            (centre - DVec2::new(-10.0, -10.0)).length() < 0.5
        })
        .expect("a painted corner cell of the T");
    let save = temp_save_path("zone16_corner_cell");
    core.save_game_settled_at(save.to_str().unwrap(), None, 0)
        .unwrap();
    let mut loaded = test_core();
    let result = loaded.load_game_internal(save.to_str().unwrap());
    let _ = std::fs::remove_file(&save);
    result.unwrap();
    assert!(
        painted(&loaded).contains(&corner),
        "{corner:?} keeps its paint"
    );
}
