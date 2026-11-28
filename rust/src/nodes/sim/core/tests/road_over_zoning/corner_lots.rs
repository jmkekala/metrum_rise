// SPDX-License-Identifier: GPL-3.0-or-later

//! Corner lots and corner assets (`ZONE-15` round C1): a lot fronts a side street when every
//! cell of that side column holds whole frontage to it (rule C1, one shared cell grid); a corner
//! asset declares the side (`corner_side`) and grows only on a corner lot of exactly its size
//! with a road there, in the orientation its hand needs; lot and building record the side street,
//! saved; a removed side street removes the corner building as a removed front road does.

use super::*;
use crate::assets::CornerSide;
use crate::simulation::zoning::SideRoad;
use crate::simulation::zoning::cells::CellSelectionShape;

// A 2 x 2 house declaring its side street on `hand`, local -z its front.
fn corner_house(hand: &str) -> String {
    format!(
        r#"
asset_id = "building.residential.corner_house_{hand}"
display_name = "Corner House"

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
corner_side = "{hand}"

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
"#
    )
}

// The ordinary 2 x 2 house: `corner_house` without `corner_side`.
fn ordinary_house() -> String {
    corner_house("right")
        .replace("corner_house_right", "ordinary_house")
        .replace("corner_side = \"right\"\n", "")
}

// Walls clear of the lot lines.
const CLEAR_WALLS: [[f32; 3]; 2] = [[-6.0, 0.0, -6.0], [6.0, 6.0, 6.0]];

// Walls over the whole front half of the 20 m lot, built to both front corners and side lines.
const FLUSH_WALLS: [[f32; 3]; 2] = [[-10.0, 0.0, -10.0], [10.0, 6.0, 0.0]];

// A street along x and, unless `side` is `None`, a side street into it from the south (`SIDE`,
// or the 45-degree `DIAGONAL`); `houses` registered (manifests, their one mesh part imported
// with `walls`); the street's south rows painted from x -60 to 60 and grown, every lot that
// takes a house. Returns the buildings grown.
fn grown_t(
    houses: &[String],
    walls: [[f32; 3]; 2],
    side: Option<&[Vector3]>,
) -> (SimCore, Vec<usize>) {
    let street = [Vector3::new(-150.0, 0.0, 0.0), Vector3::new(150.0, 0.0, 0.0)];
    grown_on(houses, walls, &street, side, |_| {})
}

// `grown_t` with its street `street` (two points) in place of the T's, `prepare` run on the
// roads before the paint.
fn grown_on(
    houses: &[String],
    walls: [[f32; 3]; 2],
    street: &[Vector3; 2],
    side: Option<&[Vector3]>,
    prepare: impl FnOnce(&mut SimCore),
) -> (SimCore, Vec<usize>) {
    let mut core = with_houses(houses, walls);
    commit_ready(&mut core, street.to_vec());
    if let Some(side) = side {
        assert_eq!(commit(&mut core, side), "");
        core.adopt_pending_cell_lots();
    }
    prepare(&mut core);
    let cell_m = f64::from(core.config.zone_cell_m);
    let path = [DVec2::new(-60.0, -(5.0 + cell_m)), DVec2::new(60.0, -(5.0 + cell_m))];
    let grown = paint_and_grow(&mut core, &path, 0.6 * cell_m);
    (core, grown)
}

// A test core with `houses` registered, their one mesh part imported with `walls`.
pub(super) fn with_houses(houses: &[String], walls: [[f32; 3]; 2]) -> SimCore {
    let mut core = test_core();
    core.benchmark_mode = false;
    core.treasury.balance = 1.0e9;
    for house in houses {
        let mut manifest: crate::assets::AssetManifest = toml::from_str(house).unwrap();
        manifest.validate().unwrap();
        manifest.mesh_parts[0].imported_bounds = Some(walls);
        core.allocator
            .registry
            .register("kenney", manifest, String::new());
    }
    core
}

// Paints residential along `path` with a brush of `radius_m` and grows every lot that takes a
// house. Returns the buildings grown.
fn paint_and_grow(core: &mut SimCore, path: &[DVec2], radius_m: f64) -> Vec<usize> {
    let brush = CellSelectionShape::Brush { radius_m };
    let preview = core.preview_cell_selection_internal(brush, path);
    assert!(core.apply_cell_selection_internal(&preview, 1));
    core.prepare_cell_lots_internal();
    let candidates = core.allocator.collect_demand_spawn_candidates_by_use(
        &core.zoning,
        &core.region_graph,
        core.demand.runtime_catalog(),
        &[],
        BuildingSiteEnvironment {
            road_surface: &core.transit_network.roadbed,
            terrain: &core.heightmap,
        },
    );
    let mut grown = Vec::new();
    for candidate in &candidates.residential {
        if let Ok(index) = core.allocator.execute_demand_spawn_action(
            &candidate.action,
            &mut core.zoning,
            &core.region_graph,
            &core.transit_network.roadbed,
            &core.heightmap,
            core.demand.runtime_catalog(),
            core.demand.runtime_tuning(),
        ) {
            grown.push(index);
        }
    }
    core.rebuild_building_entrances_internal();
    grown
}

// The live edge whose every point lies on x = 0: the T's side street.
fn side_street(core: &SimCore) -> usize {
    (0..core.region_graph.edge_count())
        .find(|&edge| {
            let edge = core.region_graph.edge(edge);
            !edge.deleted && edge.physical_geometry.iter().all(|p| p.x.abs() < 1e-3)
        })
        .expect("the side street")
}

// Where building `index`'s road `edge` (the street along z = 0 or the side street along x = 0)
// lies from its centre: the nearest point of the road's centreline.
fn road_offset(core: &SimCore, index: usize, edge: usize) -> Vector2 {
    let b = &core.allocator.buildings[index];
    let points = &core.region_graph.edge(edge).physical_geometry;
    if points.iter().all(|p| p.x.abs() < 1e-3) {
        Vector2::new(-b.center_x, 0.0)
    } else {
        Vector2::new(0.0, -b.center_y)
    }
}

// Rule C1 and the hand: on a T, a corner asset grows on both corner lots, each claimed in the
// orientation its hand needs (the side street on the asset's right, +X for a +Z frontage, or
// its left), and nowhere mid-block. Lot and building record the side street.
#[test]
fn a_corner_asset_grows_on_both_corner_lots_of_a_t_in_its_hand() {
    for (hand, name) in [(CornerSide::Right, "right"), (CornerSide::Left, "left")] {
        let (core, grown) = grown_t(&[corner_house(name)], CLEAR_WALLS, Some(&SIDE));
        let side = side_street(&core);
        assert_eq!(grown.len(), 2, "{name}: one house on each corner lot");
        let mut xs = Vec::new();
        for &index in &grown {
            let b = &core.allocator.buildings[index];
            let parcel = core.zoning.parcel_by_raw_id(b.parcel_id).unwrap();
            let road = parcel
                .corner_roads()
                .on(hand)
                .expect("the lot's side street");
            assert_eq!(b.side_road, Some(road), "{name}");
            // The two roads of the T: the front one and the side street, either way round.
            assert_ne!(road.edge_idx(), b.edge_idx, "{name}");
            assert!(road.edge_idx() == side || b.edge_idx == side, "{name}");
            // The side street lies on the asset's hand, the front road ahead of it.
            let right = Vector2::new(b.facing_dir.y, -b.facing_dir.x);
            let hand_dir = if hand == CornerSide::Right {
                right
            } else {
                -right
            };
            let to_side = road_offset(&core, index, road.edge_idx());
            let to_front = road_offset(&core, index, b.edge_idx);
            assert!(
                to_side.normalized().dot(hand_dir) > 0.99,
                "{name}: {to_side:?}"
            );
            assert!(to_front.normalized().dot(b.facing_dir) > 0.99, "{name}");
            // The lot's two street lines: the half lot, a sidewalk and a half road away.
            assert!(
                (to_side.length() - 15.0).abs() < 0.01,
                "{name}: {to_side:?}"
            );
            xs.push(b.center_x);
        }
        xs.sort_by(f32::total_cmp);
        assert!(xs[0] < -14.0 && xs[1] > 14.0, "{name}: {xs:?}");
        // Only the corner size exists, so no lot is claimed mid-block.
        assert!(core.zoning.parcels().iter().all(|parcel| {
            parcel.cell_lot().is_some() && parcel.corner_roads().on(hand).is_some()
        }));
    }
}

// Rule C1 needs one shared cell grid: a side street at 45 degrees gives its corner lots no side
// street, and the corner asset grows nowhere. Ordinary assets grow there as before.
#[test]
fn a_diagonal_side_street_makes_no_corner_lot() {
    let (core, grown) = grown_t(&[corner_house("right")], CLEAR_WALLS, Some(&DIAGONAL));
    assert!(grown.is_empty(), "{grown:?}");
    assert!(core.zoning.parcels().is_empty());
    let (core, grown) = grown_t(&[ordinary_house()], CLEAR_WALLS, Some(&DIAGONAL));
    assert!(!grown.is_empty());
    assert!(
        grown
            .iter()
            .all(|&b| core.allocator.buildings[b].side_road.is_none())
    );
}

// On a corner lot a corner asset comes before an ordinary one of equal need; mid-block lots take
// the ordinary asset, which records no side street on a corner lot.
#[test]
fn corner_lots_prefer_the_corner_asset_and_the_block_grows_ordinary_houses() {
    let (core, grown) = grown_t(
        &[corner_house("right"), ordinary_house()],
        CLEAR_WALLS,
        Some(&SIDE),
    );
    let corner: Vec<_> = grown
        .iter()
        .filter(|&&b| {
            core.allocator.buildings[b]
                .asset_id
                .contains("corner_house")
        })
        .collect();
    assert_eq!(corner.len(), 2, "both corner lots");
    assert!(grown.len() > 2, "ordinary houses mid-block");
    for &b in &grown {
        let building = &core.allocator.buildings[b];
        assert_eq!(
            building.side_road.is_some(),
            building.asset_id.contains("corner_house"),
            "{}",
            building.asset_id
        );
    }
}

// The wall cut (`ZONE-15`): a corner asset built flush to both front corners and side lines
// stands on its corner lot, its walls tested less the corner where the junction's sidewalk
// rounds; the same walls on an ordinary asset stay refused there (`ZONE-16`, rule 2).
#[test]
fn a_flush_corner_asset_stands_on_a_corner_lot() {
    let (_, grown) = grown_t(&[corner_house("right")], FLUSH_WALLS, Some(&SIDE));
    assert_eq!(grown.len(), 2, "both corner lots");
    let (core, grown) = grown_t(&[ordinary_house()], FLUSH_WALLS, Some(&SIDE));
    assert!(
        grown
            .iter()
            .all(|&b| core.allocator.buildings[b].center_x.abs() > 20.0),
        "no flush ordinary house on a corner lot"
    );
}

// `grown_t` on a T whose street and side street both have `sidewalk_m` sidewalks.
fn grown_t_with_sidewalks(
    houses: &[String],
    walls: [[f32; 3]; 2],
    sidewalk_m: f32,
) -> (SimCore, Vec<usize>) {
    let mut core = with_houses(houses, walls);
    let street = [Vector3::new(-150.0, 0.0, 0.0), Vector3::new(150.0, 0.0, 0.0)];
    for points in [&street, &SIDE] {
        assert_eq!(commit_with_sidewalks(&mut core, points, sidewalk_m), "");
        core.adopt_pending_cell_lots();
    }
    let cell_m = f64::from(core.config.zone_cell_m);
    let row = -(3.5 + f64::from(sidewalk_m) + cell_m);
    let path = [DVec2::new(-60.0, row), DVec2::new(60.0, row)];
    let grown = paint_and_grow(&mut core, &path, 0.6 * cell_m);
    (core, grown)
}

// D3 of the walkways merge (`ROAD-135`): at 3 m and 4 m sidewalks the fixed 2.0 m wall cut
// (`StreetCornerCut`) still holds the junction's smaller rounding. A corner asset built flush to
// both front corners stands on both corner lots of the T, its lot lines a half lot, the sidewalk
// and a half road from both streets; the same walls on an ordinary house stay off them.
#[test]
fn a_flush_corner_asset_stands_on_its_corner_lots_beside_wide_sidewalks() {
    for sidewalk_m in [3.0_f32, 4.0] {
        let (core, grown) =
            grown_t_with_sidewalks(&[corner_house("right")], FLUSH_WALLS, sidewalk_m);
        assert_eq!(grown.len(), 2, "{sidewalk_m} m: both corner lots");
        for &index in &grown {
            let b = &core.allocator.buildings[index];
            let side = b.side_road.expect("the lot's side street");
            for edge in [side.edge_idx(), b.edge_idx] {
                let to_road = road_offset(&core, index, edge);
                assert!(
                    (to_road.length() - (13.5 + sidewalk_m)).abs() < 0.01,
                    "{sidewalk_m} m: {to_road:?}"
                );
            }
        }
        let (core, grown) = grown_t_with_sidewalks(&[ordinary_house()], FLUSH_WALLS, sidewalk_m);
        assert!(!grown.is_empty(), "{sidewalk_m} m: flush houses mid-block");
        assert!(
            grown
                .iter()
                .all(|&b| core.allocator.buildings[b].center_x.abs() > 23.5 + sidewalk_m),
            "{sidewalk_m} m: no flush ordinary house on a corner lot"
        );
    }
}

// The user's rule (2026-11-26): a removed side street removes its corner buildings at the edit,
// as a removed front road does; an ordinary building on a corner lot records no side street and
// stays.
#[test]
fn a_removed_side_street_removes_its_corner_buildings_only() {
    let (mut core, grown) = grown_t(&[corner_house("right")], CLEAR_WALLS, Some(&SIDE));
    assert_eq!(grown.len(), 2);
    let side = side_street(&core);
    assert!(core.bulldoze_road_edge_for_test(side));
    assert!(
        core.allocator.buildings.is_empty(),
        "both corner buildings went"
    );

    // The ordinary houses: one on the east corner lot fronts the side street and goes with it;
    // the one on the west corner lot sides it and stays, as every other does.
    let (mut core, grown) = grown_t(&[ordinary_house()], CLEAR_WALLS, Some(&SIDE));
    let side = side_street(&core);
    let staying = |core: &SimCore| -> Vec<(i32, i32)> {
        let mut at: Vec<_> = core
            .allocator
            .buildings
            .iter()
            .filter(|b| b.edge_idx != side)
            .map(|b| (b.center_x.round() as i32, b.center_y.round() as i32))
            .collect();
        at.sort_unstable();
        at
    };
    let before = staying(&core);
    assert!(before.contains(&(-15, -15)), "{before:?}");
    assert!(
        grown.len() > before.len(),
        "one house fronts the side street"
    );
    assert!(core.bulldoze_road_edge_for_test(side));
    assert_eq!(core.allocator.buildings.len(), before.len());
    assert_eq!(
        staying(&core),
        before,
        "ordinary houses beside the side street stay"
    );
}

// A side street split by a road joining it keeps its corner buildings: their side street moves
// to the half beside them, a live edge (the shared remap of every road-renumbering edit), and
// undo restores every record.
#[test]
fn a_split_side_street_keeps_its_corner_buildings() {
    let (mut core, grown) = grown_t(&[corner_house("right")], CLEAR_WALLS, Some(&SIDE));
    assert_eq!(grown.len(), 2);
    let before: Vec<_> = core
        .allocator
        .buildings
        .iter()
        .map(|b| (b.asset_id.clone(), b.center_x, b.center_y))
        .collect();
    let records: Vec<_> = core
        .allocator
        .buildings
        .iter()
        .map(|b| (b.edge_idx, b.side_road))
        .collect();
    assert_eq!(
        commit(
            &mut core,
            &[
                Vector3::new(-60.0, 0.0, -45.0),
                Vector3::new(0.0, 0.0, -45.0)
            ]
        ),
        ""
    );
    core.adopt_pending_cell_lots();
    let after: Vec<_> = core
        .allocator
        .buildings
        .iter()
        .map(|b| (b.asset_id.clone(), b.center_x, b.center_y))
        .collect();
    assert_eq!(before, after, "the corner buildings stand");
    // The side street's half beside the corner lots: the live edge on x = 0 reaching z = 0.
    let half = (0..core.region_graph.edge_count())
        .find(|&edge| {
            let edge = core.region_graph.edge(edge);
            !edge.deleted
                && edge.physical_geometry.iter().all(|p| p.x.abs() < 1e-3)
                && edge.physical_geometry.iter().any(|p| p.z.abs() < 1e-3)
        })
        .unwrap();
    for b in &core.allocator.buildings {
        let road = b.side_road.expect("a side street");
        assert!(!core.region_graph.edge(road.edge_idx()).deleted);
        // The building on the west corner sides the side street, the east one fronts it.
        assert!(road.edge_idx() == half || b.edge_idx == half, "{road:?}");
    }
    assert!(
        core.allocator
            .buildings_on_removed_roads(&core.region_graph, None)
            .is_empty()
    );
    // Undo puts the side street back whole and every record with it.
    assert!(core.undo_action_internal());
    let undone: Vec<_> = core
        .allocator
        .buildings
        .iter()
        .map(|b| (b.edge_idx, b.side_road))
        .collect();
    assert_eq!(undone, records);
}

// Save format 132 keeps the lots' and buildings' side streets; a format-131 save (no side-street
// tables) loads with none.
#[test]
fn corner_side_streets_save_and_load() {
    let (mut core, grown) = grown_t(&[corner_house("right")], CLEAR_WALLS, Some(&SIDE));
    assert_eq!(grown.len(), 2);
    let records = |core: &SimCore| -> Vec<(Option<SideRoad>, Option<SideRoad>, Option<SideRoad>)> {
        core.allocator
            .buildings
            .iter()
            .map(|b| {
                let roads = core
                    .zoning
                    .parcel_by_raw_id(b.parcel_id)
                    .unwrap()
                    .corner_roads();
                (b.side_road, roads.right, roads.left)
            })
            .collect()
    };
    let saved = records(&core);
    assert!(saved.iter().all(|(b, right, _)| b.is_some() && b == right));
    let save = temp_save_path("zone15_corner_lots");
    core.save_game_settled_at(save.to_str().unwrap(), None, 0)
        .unwrap();
    let mut loaded = test_core();
    loaded.allocator.registry = core.allocator.registry.clone();
    let result = loaded.load_game_internal(save.to_str().unwrap());
    result.unwrap();
    assert_eq!(records(&loaded), saved);

    let conn = rusqlite::Connection::open(&save).unwrap();
    conn.execute_batch(
        "DROP TABLE cell_lot_side_roads; DROP TABLE building_side_roads; UPDATE save_meta SET version = 131;",
    )
    .unwrap();
    drop(conn);
    let mut old = test_core();
    old.allocator.registry = core.allocator.registry.clone();
    let result = old.load_game_internal(save.to_str().unwrap());
    let _ = std::fs::remove_file(&save);
    result.unwrap();
    assert_eq!(old.allocator.buildings.len(), 2);
    assert!(
        old.allocator
            .buildings
            .iter()
            .all(|b| b.side_road.is_none())
    );
}

// Formats 132 and 131 hold no sidewalk widths (`ROAD-135`): a city saved by this build, its two
// width columns dropped, loads through the game's load with 1.5 m sidewalks on every edge, its
// heights and base elevation in metres as saved, and in format 132 its corner lots' and
// buildings' side streets. Format 131 has no side-street tables (`ZONE-15`) and loads with none.
#[test]
fn formats_before_sidewalk_widths_load_with_heights_and_side_streets() {
    use crate::simulation::network::graph::SidewalkWidths;
    use crate::simulation::save::schema::{
        PRE_CORNER_SAVE_VERSION, PRE_SIDEWALK_WIDTH_SAVE_VERSION,
    };
    let (mut core, grown) = grown_t(&[corner_house("right")], CLEAR_WALLS, Some(&SIDE));
    assert_eq!(grown.len(), 2);
    let side_streets = |core: &SimCore| -> Vec<(Option<SideRoad>, Option<SideRoad>)> {
        core.allocator
            .buildings
            .iter()
            .map(|b| {
                let roads = core.zoning.parcel_by_raw_id(b.parcel_id).unwrap().corner_roads();
                (b.side_road, roads.right)
            })
            .collect()
    };
    let saved = side_streets(&core);
    assert!(saved.iter().all(|(b, right)| b.is_some() && b == right));
    let heights = core.heightmap.clone_source_dense();
    let save = temp_save_path("road135_pre_width_formats");
    core.save_game_settled_at(save.to_str().unwrap(), None, 0)
        .unwrap();
    // A base elevation the 20 m unit of formats before 131 would change.
    const BASE_M: f32 = 37.5;
    let conn = rusqlite::Connection::open(&save).unwrap();
    conn.execute_batch(&format!(
        "UPDATE world_config SET terrain_base_elevation_m = {BASE_M};
         ALTER TABLE network_edges DROP COLUMN sidewalk_left_m;
         ALTER TABLE network_edges DROP COLUMN sidewalk_right_m;"
    ))
    .unwrap();
    drop(conn);
    let load = |version: i64, drop_side_streets: bool| {
        let conn = rusqlite::Connection::open(&save).unwrap();
        if drop_side_streets {
            conn.execute_batch("DROP TABLE cell_lot_side_roads; DROP TABLE building_side_roads;")
                .unwrap();
        }
        conn.execute("UPDATE save_meta SET version = ?1", [version])
            .unwrap();
        drop(conn);
        let mut loaded = test_core();
        loaded.allocator.registry = core.allocator.registry.clone();
        let result = loaded.load_game_internal(save.to_str().unwrap());
        result.map(|_| loaded)
    };
    let cases = [
        (PRE_SIDEWALK_WIDTH_SAVE_VERSION, false),
        (PRE_CORNER_SAVE_VERSION, true),
    ];
    for (version, drop_side_streets) in cases {
        let loaded = load(version, drop_side_streets);
        let loaded = match loaded {
            Ok(loaded) => loaded,
            Err(error) => {
                let _ = std::fs::remove_file(&save);
                panic!("a format-{version} save loads: {error}");
            }
        };
        let edges = loaded.region_graph.edges().iter().filter(|e| !e.deleted);
        assert!(edges.clone().count() > 0);
        for edge in edges {
            assert_eq!(edge.sidewalk_widths, SidewalkWidths::DEFAULT, "format {version}");
        }
        assert_eq!(loaded.config.terrain_base_elevation_m, BASE_M, "format {version}");
        assert_eq!(loaded.heightmap.clone_source_dense(), heights, "format {version}");
        assert_eq!(loaded.allocator.buildings.len(), 2, "format {version}");
        if drop_side_streets {
            assert!(side_streets(&loaded).iter().all(|&streets| streets == (None, None)));
        } else {
            assert_eq!(side_streets(&loaded), saved, "format {version}");
        }
    }
    let _ = std::fs::remove_file(&save);
}

// The buildings grown, as (asset, centre, facing, front road, side street), in index order.
fn grown_records(core: &SimCore) -> Vec<(String, [u32; 4], usize, Option<SideRoad>)> {
    core.allocator
        .buildings
        .iter()
        .map(|b| {
            let at = [b.center_x, b.center_y, b.facing_dir.x, b.facing_dir.y].map(f32::to_bits);
            (b.asset_id.clone(), at, b.edge_idx, b.side_road)
        })
        .collect()
}

// Determinism: registering the assets in the other order grows the same buildings.
#[test]
fn corner_growth_does_not_follow_asset_registration_order() {
    let houses = [corner_house("right"), corner_house("left"), ordinary_house()];
    let (core, _) = grown_t(&houses, CLEAR_WALLS, Some(&SIDE));
    let reversed: Vec<_> = houses.iter().rev().cloned().collect();
    let (other, _) = grown_t(&reversed, CLEAR_WALLS, Some(&SIDE));
    assert_eq!(grown_records(&core), grown_records(&other));
    assert!(grown_records(&core).iter().filter(|r| r.3.is_some()).count() == 2);
}

// Determinism: one worker or four grow the same buildings on the same corner lots.
#[test]
fn corner_growth_does_not_follow_the_worker_count() {
    let houses = [corner_house("right"), corner_house("left"), ordinary_house()];
    let grow = |workers: usize| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(workers)
            .build()
            .unwrap()
            .install(|| {
                let (core, _) = grown_t(&houses, CLEAR_WALLS, Some(&SIDE));
                let mut lots: Vec<_> = core
                    .zoning
                    .parcels()
                    .iter()
                    .map(|parcel| (parcel.id(), parcel.corner_roads()))
                    .collect();
                lots.sort_unstable_by_key(|(id, _)| *id);
                (grown_records(&core), lots)
            })
    };
    assert_eq!(grow(1), grow(4));
}

// Rule C1 on an L: only the inner corner lot holds both streets. Either hand grows there alone,
// each fronting the street from which the corner lies on its hand: a right-hand asset the street,
// a left-hand one the side street.
#[test]
fn an_l_has_one_corner_lot() {
    let street = [Vector3::new(-150.0, 0.0, 0.0), Vector3::new(0.0, 0.0, 0.0)];
    for (hand, fronts_side_street) in [("right", false), ("left", true)] {
        let (core, grown) =
            grown_on(&[corner_house(hand)], CLEAR_WALLS, &street, Some(&SIDE), |_| {});
        assert_eq!(grown.len(), 1, "{hand}: {:?}", grown_records(&core));
        let b = &core.allocator.buildings[grown[0]];
        assert!((b.center_x + 15.0).abs() < 0.01 && (b.center_y + 15.0).abs() < 0.01, "{hand}");
        assert!(b.side_road.is_some(), "{hand}");
        assert_eq!(b.edge_idx == side_street(&core), fronts_side_street, "{hand}");
    }
}

// A crossing's south corner lots are corner lots as a T's are.
#[test]
fn a_crossing_has_corner_lots_on_both_sides_of_the_side_street() {
    let crossing = [Vector3::new(0.0, 0.0, -70.0), Vector3::new(0.0, 0.0, 70.0)];
    let (core, grown) = grown_t(&[corner_house("right")], CLEAR_WALLS, Some(&crossing));
    assert_eq!(grown.len(), 2, "{:?}", grown_records(&core));
    assert!(grown.iter().all(|&b| core.allocator.buildings[b].side_road.is_some()));
}

// A side street whose sides take no buildings gives no lot a side street: the corner asset grows
// nowhere, and ordinary houses beside it record none.
#[test]
fn a_no_build_side_street_makes_no_corner_lot() {
    let street = [Vector3::new(-150.0, 0.0, 0.0), Vector3::new(150.0, 0.0, 0.0)];
    let no_build = |core: &mut SimCore| {
        let side = side_street(core);
        core.region_graph.edge_mut(side).no_building_spawn = true;
    };
    let (core, grown) =
        grown_on(&[corner_house("right")], CLEAR_WALLS, &street, Some(&SIDE), no_build);
    assert!(grown.is_empty(), "{:?}", grown_records(&core));
    let (core, grown) =
        grown_on(&[ordinary_house()], CLEAR_WALLS, &street, Some(&SIDE), no_build);
    assert!(!grown.is_empty());
    assert!(grown.iter().all(|&b| core.allocator.buildings[b].side_road.is_none()));
}

// A whole city block painted with only a corner asset registered grows it on the block's four
// corner lots alone, each in the orientation its hand needs: never mid-block, and not on the
// outer side of the block's corners, which hold one street each.
#[test]
fn a_painted_block_grows_its_corner_asset_at_its_four_corners() {
    let mut core = with_houses(&[corner_house("right")], CLEAR_WALLS);
    let corner = |x: f32, z: f32| Vector3::new(x, 0.0, z);
    commit_ready(&mut core, vec![corner(-40.0, -40.0), corner(40.0, -40.0)]);
    for road in [
        [corner(40.0, -40.0), corner(40.0, 40.0)],
        [corner(40.0, 40.0), corner(-40.0, 40.0)],
        [corner(-40.0, 40.0), corner(-40.0, -40.0)],
    ] {
        assert_eq!(commit(&mut core, &road), "");
        core.adopt_pending_cell_lots();
    }
    let grown = paint_and_grow(&mut core, &[DVec2::new(0.0, 0.0), DVec2::new(0.0, 0.1)], 43.0);
    let mut at: Vec<_> = grown
        .iter()
        .map(|&b| {
            let b = &core.allocator.buildings[b];
            assert!(b.side_road.is_some());
            (b.center_x.round() as i32, b.center_y.round() as i32)
        })
        .collect();
    at.sort_unstable();
    assert_eq!(at, vec![(-25, -25), (-25, 25), (25, -25), (25, 25)], "{:?}", grown_records(&core));
}

// Out of phase (`ZONE-15` bar): a block between two side streets whose span is no whole number
// of cells. The main street's cells run in from the first side street's back-of-sidewalk line,
// so at the second side street the last column stops short of its line: that corner lot holds no
// whole frontage to it and is no corner lot, while a block of whole cells has corner lots at
// both its side streets. Corner lots are only where both streets share one cell grid.
#[test]
fn a_side_street_out_of_phase_with_the_block_makes_no_corner_lot() {
    let houses = [corner_house("right"), corner_house("left")];
    let street = [Vector3::new(-150.0, 0.0, 0.0), Vector3::new(150.0, 0.0, 0.0)];
    let on_x = |core: &SimCore, x: f32| {
        (0..core.region_graph.edge_count())
            .find(|&edge| {
                let edge = core.region_graph.edge(edge);
                !edge.deleted && edge.physical_geometry.iter().all(|p| (p.x - x).abs() < 1e-3)
            })
            .expect("the second side street")
    };
    let corner_lots_at = |x2: f32| {
        let second = [Vector3::new(x2, 0.0, -70.0), Vector3::new(x2, 0.0, 0.0)];
        let (core, grown) = grown_on(&houses, CLEAR_WALLS, &street, Some(&SIDE), |core| {
            assert_eq!(commit(core, &second), "");
            core.adopt_pending_cell_lots();
        });
        let edge = on_x(&core, x2);
        let fronting = grown
            .iter()
            .filter(|&&b| {
                let b = &core.allocator.buildings[b];
                b.edge_idx == edge || b.side_road.is_some_and(|side| side.edge_idx() == edge)
            })
            .count();
        (fronting, grown_records(&core))
    };
    let (whole, records) = corner_lots_at(60.0);
    assert_eq!(whole, 1, "a block of whole cells has a corner lot at its second side street: {records:?}");
    let (shifted, records) = corner_lots_at(63.0);
    assert_eq!(shifted, 0, "a side street out of phase with the block takes no corner lot: {records:?}");
}

mod freight_gates;
mod streets;
