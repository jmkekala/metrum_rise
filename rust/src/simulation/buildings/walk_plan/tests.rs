// SPDX-License-Identifier: GPL-3.0-or-later

//! The walk plan's table (`PARK-40` round W1): a straight way, a corner, a sideways door, split
//! paving, paving short of the street, a wall in the way, a passage, the tie rules, the door
//! link's reach and the point cap; then the test pack's plans, the same bytes on any worker
//! count.

use super::geometry::Free;
use super::*;
use serde_json::{Value, json};

fn rect(x0: f64, z0: f64, x1: f64, z1: f64) -> Vec<[f64; 2]> {
    vec![[x0, z0], [x1, z0], [x1, z1], [x0, z1]]
}

fn area(x0: f64, z0: f64, x1: f64, z1: f64) -> WalkArea {
    WalkArea {
        points: rect(x0, z0, x1, z1),
        level: 0,
    }
}

fn wall(x0: f64, z0: f64, x1: f64, z1: f64) -> WalkWall {
    WalkWall {
        points: rect(x0, z0, x1, z1),
        level: 0,
    }
}

fn door(anchor: usize, pos: [f64; 2], forward: [f64; 2]) -> EntryPoint {
    EntryPoint {
        anchor,
        name: "main".into(),
        owner: 0,
        tenant: None,
        pos,
        forward,
        level: 0,
        kind: EntryKind::Door,
        street: AnchorStreet::Front,
    }
}

// A lot `2 hx` wide and `2 hz` deep, its street beyond +z.
fn lot(
    hx: f64,
    hz: f64,
    areas: Vec<WalkArea>,
    walls: Vec<WalkWall>,
    entries: Vec<EntryPoint>,
) -> WalkInputs {
    WalkInputs {
        areas,
        // The walls are the parts' boxes unless a test says otherwise.
        bounds: walls.clone(),
        walls,
        entry_points: entries,
        streets: vec![WalkStreet {
            street: AnchorStreet::Front,
            outward: [0.0, 1.0],
            edge: hz,
            half_along: hx,
        }],
        ..WalkInputs::default()
    }
}

// The 6 x 5.5 m box the door at the origin stands 0.5 m inside, as every surveyed door does.
fn house() -> WalkWall {
    wall(-3.0, -5.0, 3.0, 0.5)
}

fn way(plan: &WalkPlan) -> &Way {
    plan.entries[0].way.as_ref().expect("a way")
}

fn close(points: &[[f32; 2]], expected: &[[f64; 2]]) {
    assert_eq!(points.len(), expected.len(), "{points:?}");
    for (p, e) in points.iter().zip(expected) {
        assert!(
            (f64::from(p[0]) - e[0]).abs() < 1e-4 && (f64::from(p[1]) - e[1]).abs() < 1e-4,
            "{points:?}"
        );
    }
}

#[test]
fn a_door_facing_the_street_over_paving_walks_the_straight_line() {
    let plan = derive(&lot(
        10.0,
        10.0,
        vec![area(-10.0, -1.0, 10.0, 10.0)],
        vec![house()],
        vec![door(0, [0.0, 0.0], [0.0, 1.0])],
    ));
    let w = way(&plan);
    // The foot (0, 0.45) lies on the line, so the way is door and station.
    close(&w.points, &[[0.0, 0.0], [0.0, 10.0]]);
    assert!(w.straight && (w.length_m - 10.0).abs() < 1e-5);
    assert_eq!(plan.entries[0].station, [0.0, 10.0]);
    assert_eq!(plan.portals.len(), 1);
}

#[test]
fn a_yard_and_a_walk_turn_the_way_at_the_corner() {
    // A yard in front of the door and a walk at its east end to the street; lawn between.
    let inputs = lot(
        10.0,
        10.0,
        vec![area(-3.0, 0.0, 8.0, 3.0), area(6.0, 3.0, 8.0, 10.0)],
        vec![house()],
        vec![door(0, [0.0, 0.0], [0.0, 1.0])],
    );
    let plan = derive(&inputs);
    let w = way(&plan);
    close(
        &w.points,
        &[[0.0, 0.0], [0.0, 0.45], [6.0, 3.0], [6.0, 10.0]],
    );
    assert!(!w.straight);
    let expected = 0.45 + (36.0f64 + 2.55 * 2.55).sqrt() + 7.0;
    assert!(
        (f64::from(w.length_m) - expected).abs() < 1e-4,
        "{}",
        w.length_m
    );
}

#[test]
fn a_sideways_door_links_out_of_the_walls_along_its_forward() {
    // The door faces +x onto a side yard reaching the street; paving runs under the wall.
    let plan = derive(&lot(
        10.0,
        10.0,
        vec![area(2.0, -4.0, 8.0, 10.0)],
        vec![house()],
        vec![door(0, [2.5, -2.0], [1.0, 0.0])],
    ));
    let w = way(&plan);
    close(&w.points, &[[2.5, -2.0], [2.95, -2.0], [2.95, 10.0]]);
    assert!(!w.straight, "the street end is not the door's station");
    assert!((w.length_m - 12.45).abs() < 1e-4);
    assert_eq!(plan.entries[0].station, [2.5, 10.0]);
}

#[test]
fn paving_in_pieces_joins_within_two_centimetres_only() {
    let split = |gap: f64| {
        derive(&lot(
            10.0,
            10.0,
            vec![area(-2.0, -1.0, 2.0, 5.0), area(-2.0, 5.0 + gap, 2.0, 10.0)],
            vec![house()],
            vec![door(0, [0.0, 0.0], [0.0, 1.0])],
        ))
    };
    assert!(way(&split(0.01)).straight);
    assert!(way(&split(0.0)).straight);
    let apart = split(0.10);
    assert_eq!(apart.entries[0].way, Err(NoWay::ShortOfStreet));
    // The far piece still meets the street.
    assert_eq!(apart.portals.len(), 1);
}

#[test]
fn paving_short_of_the_street_has_no_portal_and_no_way() {
    let plan = derive(&lot(
        10.0,
        10.0,
        vec![area(-10.0, -1.0, 10.0, 9.5)],
        vec![house()],
        vec![door(0, [0.0, 0.0], [0.0, 1.0])],
    ));
    assert!(plan.portals.is_empty());
    assert_eq!(plan.entries[0].way, Err(NoWay::ShortOfStreet));
    assert!((plan.entries[0].straight_m - 10.0).abs() < 1e-6);
}

#[test]
fn a_wall_in_the_way_is_walked_around_its_nearer_corner() {
    let shed = wall(-1.0, 4.0, 3.0, 6.0);
    let plan = derive(&lot(
        10.0,
        10.0,
        vec![area(-10.0, -10.0, 10.0, 10.0)],
        vec![house(), shed],
        vec![door(0, [0.0, 0.0], [0.0, 1.0])],
    ));
    let w = way(&plan);
    close(
        &w.points,
        &[[0.0, 0.0], [0.0, 0.45], [-0.95, 4.05], [-0.95, 10.0]],
    );
    let expected = 0.45 + (0.95f64 * 0.95 + 3.6 * 3.6).sqrt() + 5.95;
    assert!((f64::from(w.length_m) - expected).abs() < 1e-4);
}

#[test]
fn a_passage_opens_its_part_for_walkers() {
    // A block across the lot at z 4..6, with or without a 2 m passage through it at x 0.
    let params = |passage: bool| {
        let mut part = json!({"name": "block", "position": [0, 0, 5], "rotation_degrees": [0, 0, 0], "scale": 1});
        if passage {
            part["passages"] = json!([{"name": "gate", "position": [0, 0, -1], "forward": [0, 0, 1],
                "width_m": 2, "length_m": 2, "clear_height_m": 2.5, "through": true}]);
        }
        json!({"frontage_forward": [0, 0, 1], "lot_half_extents": [10, 10], "mesh_parts": [part],
            "site_surfaces": [{"material": "asphalt", "vertices": rect(-10.0, -10.0, 10.0, 10.0)}],
            "anchors": [{"anchor_type": "entrance", "name": "main", "position": [0, 0, 0], "forward": [0, 0, 1]}]})
    };
    let bounds = [-12.0, 0.0, -1.0, 12.0, 3.0, 1.0];
    let through = derive(&document::document_inputs(&params(true), &bounds));
    close(&way(&through).points, &[[0.0, 0.0], [0.0, 10.0]]);
    assert!(way(&through).straight);
    let shut = derive(&document::document_inputs(&params(false), &bounds));
    assert_eq!(shut.entries[0].way, Err(NoWay::ShortOfStreet));
}

#[test]
fn equal_ways_go_by_the_lower_node_and_the_lower_entry_point() {
    // A shed square ahead of the door: the ways round either side are equally long.
    let inputs = lot(
        10.0,
        10.0,
        vec![area(-10.0, -10.0, 10.0, 10.0)],
        vec![house(), wall(-2.0, 4.0, 2.0, 6.0)],
        vec![door(0, [0.0, 0.0], [0.0, 1.0])],
    );
    let corners = Free::new(
        inputs.areas.iter().map(|a| a.points.as_slice()),
        inputs.walls.iter().map(|w| w.points.as_slice()),
        None::<std::iter::Empty<&[[f64; 2]]>>,
    )
    .reflex_corners();
    let index = |x: f64| {
        corners
            .iter()
            .position(|c| (c[0] - x).abs() < 1e-6 && (c[1] - 4.05).abs() < 1e-6)
            .unwrap()
    };
    let first = if index(-1.95) < index(1.95) {
        -1.95
    } else {
        1.95
    };
    let plan = derive(&inputs);
    close(
        &way(&plan).points,
        &[[0.0, 0.0], [0.0, 0.45], [first, 4.05], [first, 10.0]],
    );
    assert_eq!(derive(&inputs), plan);

    // Two entry points of one owner equally far from a place between them: the first wins,
    // whichever door it is.
    let mut doors = lot(
        10.0,
        10.0,
        vec![area(-10.0, -10.0, 10.0, 10.0)],
        vec![],
        vec![
            door(0, [-3.0, 0.0], [0.0, 1.0]),
            door(1, [3.0, 0.0], [0.0, 1.0]),
        ],
    );
    doors.stops.push(WalkStop {
        anchor: 2,
        pos: [0.0, 5.0],
        level: 0,
    });
    for order in [[0, 1], [1, 0]] {
        let mut inputs = doors.clone();
        inputs.entry_points = order
            .iter()
            .map(|&i| doors.entry_points[i].clone())
            .collect();
        let plan = derive(&inputs);
        let owner = &plan.stops[0].owners[0];
        assert_eq!(owner.entry, 0);
        let first = inputs.entry_points[0].pos;
        close(&owner.way.points, &[[0.0, 5.0], first]);
        let street = &plan.stops[0].street.as_ref().unwrap().1;
        close(&street.points, &[[0.0, 5.0], [0.0, 10.0]]);
    }
}

#[test]
fn the_door_link_reaches_half_a_metre_past_the_walls() {
    let paving_from = |z: f64| {
        derive(&lot(
            10.0,
            10.0,
            vec![area(-10.0, z, 10.0, 10.0)],
            vec![house()],
            vec![door(0, [0.0, 0.0], [0.0, 1.0])],
        ))
    };
    // The wall ends at 0.45 (0.5 less the inset): paving from 0.8 is in reach, from 1.5 not.
    assert!(way(&paving_from(0.8)).straight);
    assert_eq!(paving_from(1.5).entries[0].way, Err(NoWay::NoPavingAtDoor));
    // A door facing into its own building never leaves the walls onto paving.
    let inward = derive(&lot(
        10.0,
        10.0,
        vec![area(-10.0, 0.6, 10.0, 10.0)],
        vec![house()],
        vec![door(0, [0.0, 0.0], [0.0, -1.0])],
    ));
    assert_eq!(inward.entries[0].way, Err(NoWay::NoPavingAtDoor));
}

// `BUILD-06`: the walls a footprint states, the box only for the door link's reach.
fn walled(mut inputs: WalkInputs, footprint: Vec<[f64; 2]>, bounds: WalkWall) -> WalkInputs {
    inputs.walls = vec![WalkWall {
        points: footprint,
        level: 0,
    }];
    inputs.bounds = vec![bounds];
    inputs
}

#[test]
fn a_door_in_a_chamfer_reaches_the_paving_its_box_covered() {
    // A corner shop: the box x -3..3, z -5..0.5 (its eaves), the corner cut from (1, 0) to
    // (3, -2), the door in the cut facing out of it, the paving the cut corner (kept off the
    // box's side) out to the front line at z 1.
    let chamfer = vec![[-3.0, -5.0], [3.0, -5.0], [3.0, -2.0], [1.0, 0.0], [-3.0, 0.0]];
    let corner = WalkArea {
        points: vec![[1.0, 0.0], [2.9, -1.9], [2.9, 1.0], [1.0, 1.0]],
        level: 0,
    };
    let half = std::f64::consts::FRAC_1_SQRT_2;
    let shop = |walls: Vec<WalkWall>| {
        lot(10.0, 1.0, vec![corner.clone()], walls, vec![door(0, [2.0, -1.0], [half, half])])
    };
    // The box covers the cut: the ray leaves it at its side, past the paving.
    let boxed = derive(&shop(vec![wall(-3.0, -5.0, 3.0, 0.5)]));
    assert_eq!(boxed.entries[0].way, Err(NoWay::NoPavingAtDoor));
    let plan = derive(&walled(shop(Vec::new()), chamfer, wall(-3.0, -5.0, 3.0, 0.5)));
    let w = way(&plan);
    assert!(w.straight, "{w:?}");
    close(&w.points, &[[2.0, -1.0], [2.0, 1.0]]);
}

#[test]
fn a_door_in_a_porch_notch_crosses_its_steps_to_the_walk() {
    // The house x -3..3, z -5..0 with a notch x -1..1, z -1..0 open to the street; the door on
    // the notch's west wall facing +x over 1 m of steps to a walk in the notch's east half,
    // which joins the front paving.
    let notch = vec![
        [-3.0, -5.0],
        [3.0, -5.0],
        [3.0, 0.0],
        [1.0, 0.0],
        [1.0, -1.0],
        [-1.0, -1.0],
        [-1.0, 0.0],
        [-3.0, 0.0],
    ];
    let house = |walls: Vec<WalkWall>| {
        lot(
            10.0,
            10.0,
            vec![area(0.0, -1.0, 1.0, 0.5), area(-10.0, 0.0, 10.0, 10.0)],
            walls,
            vec![door(0, [-1.0, -0.5], [1.0, 0.0])],
        )
    };
    // The box covers the notch and its walk.
    let boxed = derive(&house(vec![wall(-3.0, -5.0, 3.0, 0.0)]));
    assert_eq!(boxed.entries[0].way, Err(NoWay::NoPavingAtDoor));
    // The footprint alone, under the old reach of 0.5 m past the walls: the steps are too long.
    let mut old_rule = walled(house(Vec::new()), notch.clone(), wall(0.0, 0.0, 0.0, 0.0));
    old_rule.bounds = old_rule.walls.clone();
    assert_eq!(derive(&old_rule).entries[0].way, Err(NoWay::NoPavingAtDoor));
    // Rule D2: the walk begins inside the box, so in reach.
    let plan = derive(&walled(house(Vec::new()), notch, wall(-3.0, -5.0, 3.0, 0.0)));
    let w = way(&plan);
    close(&w.points, &[[-1.0, -0.5], [0.0, -0.5], [0.0, 10.0]]);
    assert!(!w.straight && (w.length_m - 11.5).abs() < 1e-4, "{w:?}");
}

#[test]
fn the_door_rule_reaches_half_a_metre_past_the_box_edge() {
    // The wall at z 0 (the door on it); the box reaches 2 m further, over the steps.
    let paving_from = |z: f64| {
        derive(&walled(
            lot(
                10.0,
                10.0,
                vec![area(-10.0, z, 10.0, 10.0)],
                Vec::new(),
                vec![door(0, [0.0, 0.0], [0.0, 1.0])],
            ),
            rect(-3.0, -5.0, 3.0, 0.0),
            wall(-3.0, -5.0, 3.0, 2.0),
        ))
    };
    // The box ends at 1.95 (2.0 less the inset): paving from 2.4 is in reach, from 2.5 not.
    let plan = paving_from(2.4);
    let w = way(&plan);
    assert!(w.straight, "{w:?}");
    assert_eq!(paving_from(2.5).entries[0].way, Err(NoWay::NoPavingAtDoor));
    // Paving at the wall's foot is taken first, as before.
    assert!(way(&paving_from(0.3)).straight);
}

#[test]
fn a_way_of_more_than_twenty_four_points_is_no_way() {
    // A slalom between bars: only the lot's east end meets the street.
    let mut walls = vec![wall(-31.0, 9.0, 24.0, 11.0)];
    for k in 0..13 {
        let x = -26.0 + 4.0 * f64::from(k);
        walls.push(if k % 2 == 0 {
            wall(x, -11.0, x + 1.0, 7.0)
        } else {
            wall(x, -8.0, x + 1.0, 9.5)
        });
    }
    let plan = derive(&lot(
        30.0,
        10.0,
        vec![area(-30.0, -10.0, 30.0, 10.0)],
        walls,
        vec![door(0, [-28.0, -9.0], [0.0, 1.0])],
    ));
    match plan.entries[0].way {
        Err(NoWay::TooManyPoints(n)) => assert!(n > MAX_WAY_POINTS, "{n}"),
        ref other => panic!("{other:?}"),
    }
}

// The test pack's assets as the asset editor opens them: the document with its lot's half
// extents and the parts' imported bounds.
fn test_pack() -> Vec<(String, Value, Vec<f32>)> {
    let root =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../godot/tests/mods/kenney/assets");
    let mut dirs: Vec<_> = std::fs::read_dir(&root)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    dirs.sort();
    dirs.iter()
        .map(|dir| {
            let manifest: crate::assets::AssetManifest =
                std::fs::read_to_string(dir.join("asset.toml"))
                    .unwrap()
                    .parse()
                    .unwrap();
            let params = crate::nodes::sim::asset_export::manifest_document("kenney", &manifest);
            let (bounds, _) = crate::assets::authoring::glb_bounds::part_bounds(&params, dir);
            let params = crate::simulation::parking::validation::document_lot(&params);
            (manifest.asset_id, params, bounds)
        })
        .collect()
}

#[test]
fn the_test_packs_plans_are_the_same_bytes_on_any_worker_count() {
    use rayon::prelude::*;
    let assets = test_pack();
    assert_eq!(assets.len(), 10);
    let run = |threads: usize| -> Vec<String> {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
            .install(|| {
                assets
                    .par_iter()
                    .map(|(_, params, bounds)| document_payload(params, bounds).to_string())
                    .collect()
            })
    };
    let one = run(1);
    assert_eq!(run(8), one);
    assert_eq!(run(1), one);
    // Every asset has its main entrance listed.
    for ((id, ..), text) in assets.iter().zip(&one) {
        let payload: Value = serde_json::from_str(text).unwrap();
        assert_eq!(
            payload["entry_points"].as_array().map(Vec::len),
            Some(1),
            "{id}"
        );
    }
}

// Round W2: the registry's adapter reads the manifest as the game loaded it, its parts'
// imported bounds included; the way it gives the game's walkers is the editor's way, and a
// straight way or none gives them none, so those kinds keep today's entrance.
#[test]
fn the_games_door_way_is_the_editors_way() {
    let root =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../godot/tests/mods/kenney/assets");
    let mut dirs: Vec<_> = std::fs::read_dir(&root)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    dirs.sort();
    let mut changed = Vec::new();
    for dir in &dirs {
        let mut manifest: crate::assets::AssetManifest =
            std::fs::read_to_string(dir.join("asset.toml"))
                .unwrap()
                .parse()
                .unwrap();
        let params = crate::nodes::sim::asset_export::manifest_document("kenney", &manifest);
        let (bounds, _) = crate::assets::authoring::glb_bounds::part_bounds(&params, dir);
        let params = crate::simulation::parking::validation::document_lot(&params);
        for (part, b) in manifest.mesh_parts.iter_mut().zip(bounds.chunks(6)) {
            part.imported_bounds = Some([[b[0], b[1], b[2]], [b[3], b[4], b[5]]]);
        }
        let payload = document_payload(&params, &bounds);
        let editor = &payload["entry_points"][0]["way"];
        let game = door_way(&manifest);
        if editor.is_null() || editor["straight"] == true {
            assert_eq!(game, None, "{}", manifest.asset_id);
            continue;
        }
        let points: Vec<[f32; 2]> = serde_json::from_value(editor["points"].clone()).unwrap();
        assert_eq!(game.as_deref(), Some(&points[..]), "{}", manifest.asset_id);
        changed.push(manifest.asset_id.clone());
    }
    // W1's survey: the four test-pack kinds whose way is not the straight line.
    assert_eq!(
        changed,
        [
            "building.industrial.food_processing_plant",
            "building.industrial.small_farm",
            "building.power.coal_power_plant",
            "building.residential.small_single_family_house",
        ],
        "{changed:?}"
    );
}

// Without imported bounds (the Rust test cities: only Godot reads meshes) a part is no wall,
// as the site's structure footprints have none either.
#[test]
fn a_manifest_without_bounds_has_no_walls() {
    let manifest: crate::assets::AssetManifest = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../godot/tests/mods/kenney/assets/building.industrial.small_farm/asset.toml"),
    )
    .unwrap()
    .parse()
    .unwrap();
    let inputs = super::manifest::manifest_inputs(&manifest);
    assert!(inputs.walls.is_empty());
    assert_eq!(inputs.entry_points.len(), 1);
    assert!(!inputs.areas.is_empty());
}
