// SPDX-License-Identifier: GPL-3.0-or-later

//! A new game lays its world's starting roads (`TERRAIN-106`): the road is there, joined to the
//! outside, free, with nothing to undo, and it is an ordinary road in the save. After it the world's
//! starting plants stand, in place of the lone trees the generator dots over a meadow.

use super::*;
use godot::prelude::Vector2;
use crate::nodes::simulation_node::vegetation_api::{
    CANOPY_SALT, lay_starting_plants, scatter_layer,
};
use crate::simulation::biome::Biome;
use crate::simulation::network::types::NodeType;
use crate::simulation::vegetation::VegetationConfig;
use crate::simulation::vegetation::edits::AuthoredPlant;

fn bundled_world(name: &str) -> String {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../godot/bootstrap/worlds")
        .join(name)
        .to_str()
        .unwrap()
        .to_owned()
}

fn border_nodes(core: &SimCore) -> Vec<u32> {
    (0..core.region_graph.node_count() as u32)
        .filter(|&node| core.region_graph.node(node).node_type == NodeType::Border)
        .collect()
}

fn live_edges(core: &SimCore) -> usize {
    (0..core.region_graph.edge_count())
        .filter(|&edge| !core.region_graph.edge(edge).deleted)
        .count()
}

#[test]
fn a_new_game_on_the_lakeside_world_starts_with_a_connected_main_road() {
    let mut core = test_core();
    core.benchmark_mode = false;
    core.load_world_definition_internal(
        &bundled_world("lakeside.sqlite"),
        VegetationConfig::default(),
    )
    .expect("bundled world loads");
    // The world editor and the benchmarks load the land alone.
    assert_eq!(core.region_graph.edge_count(), 0);
    let balance = core.treasury.balance;

    assert_eq!(core.lay_starting_roads_internal(), 0, "no road is left out");
    core.finalize_network_render_products();

    let borders = border_nodes(&core);
    assert_eq!(borders.len(), 1, "one way in");
    let border = core.region_graph.node(borders[0]).pos;
    assert!(
        border.x < -1024.0,
        "the west road leaves the map: {border:?}"
    );
    // The border and the town end are in one connected road.
    let mut reached = HashSet::from([borders[0]]);
    let mut open = vec![borders[0]];
    while let Some(node) = open.pop() {
        for &edge in core.region_graph.node_adjacency(node) {
            let edge = core.region_graph.edge(edge);
            for next in [edge.start_node, edge.end_node] {
                if !edge.deleted && reached.insert(next) {
                    open.push(next);
                }
            }
        }
    }
    assert!(reached.iter().any(|&node| {
        let at = core.region_graph.node(node).pos;
        (at.x + 70.0).abs() < 1.0 && (at.z - 60.0).abs() < 1.0
    }));
    assert_eq!(
        core.treasury.balance, balance,
        "the road is part of the map"
    );
    assert!(core.undo_stack.is_empty());
    let entry = (0..core.region_graph.edge_count())
        .map(|edge| core.region_graph.edge(edge))
        .find(|edge| !edge.deleted)
        .unwrap();
    assert_eq!(entry.speed_limit, 80.0 * crate::config::KMH_TO_MPS, "a country road");

    // The game's own save keeps it as any road and its format is unchanged by worlds.
    let path = std::env::temp_dir().join(format!("starting_roads_{}.sqlite", std::process::id()));
    core.save_game_settled(path.to_str().unwrap(), None)
        .expect("game saves");
    let mut loaded = test_core();
    loaded
        .load_game_internal(path.to_str().unwrap())
        .expect("game loads");
    std::fs::remove_file(&path).ok();
    assert_eq!(live_edges(&loaded), live_edges(&core));
    assert_eq!(border_nodes(&loaded).len(), 1);
}

#[test]
fn the_world_editor_writes_the_starting_roads_back() {
    let mut core = test_core();
    core.load_world_definition_internal(
        &bundled_world("lakeside.sqlite"),
        VegetationConfig::default(),
    )
    .expect("bundled world loads");
    let roads = core.world_starting_roads.clone();
    let plants = core.world_starting_plants.clone();
    assert_eq!(roads.len(), 1);
    let path = std::env::temp_dir().join(format!("roads_editor_{}.sqlite", std::process::id()));
    core.save_world_definition_internal(path.to_str().unwrap(), "copy")
        .expect("world saves");
    core.load_world_definition_internal(&bundled_world("test.sqlite"), VegetationConfig::default())
        .expect("older world loads");
    assert!(core.world_starting_roads.is_empty() && core.world_starting_plants.is_empty());
    assert_eq!(core.lay_starting_roads_internal(), 0);
    assert_eq!(core.region_graph.edge_count(), 0);
    core.load_world_definition_internal(path.to_str().unwrap(), VegetationConfig::default())
        .expect("copy loads");
    std::fs::remove_file(&path).ok();
    assert_eq!(core.world_starting_roads, roads);
    assert_eq!(core.world_starting_plants, plants);
}

#[test]
fn a_new_game_on_the_ridge_world_has_a_road_from_edge_to_edge_and_all_its_plants() {
    let mut core = test_core();
    core.benchmark_mode = false;
    core.load_world_definition_internal(&bundled_world("ridge.sqlite"), VegetationConfig::default())
        .expect("bundled world loads");
    assert_eq!(core.lay_starting_roads_internal(), 0, "no road is left out");
    core.finalize_network_render_products();
    let mut borders: Vec<_> = border_nodes(&core)
        .into_iter()
        .map(|node| core.region_graph.node(node).pos)
        .collect();
    borders.sort_by(|a, b| a.x.total_cmp(&b.x));
    let edge = (0..core.region_graph.edge_count())
        .map(|edge| core.region_graph.edge(edge))
        .find(|edge| !edge.deleted)
        .unwrap();
    assert_eq!(edge.speed_limit, 80.0 * crate::config::KMH_TO_MPS, "a country road");
    assert!(edge.no_building_spawn && edge.no_street_lights);
    assert_eq!(borders.len(), 2, "in from the west and out to the north: {borders:?}");
    assert!(borders[0].x < -2048.0 + 8.0 && borders[1].y.min(borders[1].z) < -2048.0 + 8.0, "{borders:?}");
    assert!(!core.world_starting_plants.is_empty());
    assert_eq!(lay_starting_plants(&mut core), 0, "no plant is left out");
}

// Canopy placements (x, z) over the whole world, as the renderer asks for them.
fn canopy(core: &SimCore) -> Vec<(f32, f32)> {
    let side = core.heightmap.world_size().0;
    scatter_layer(
        core,
        Vector2::new(-side * 0.5, -side * 0.5),
        side,
        core.vegetation.canopy_cell_m,
        CANOPY_SALT,
        true,
    )
    .chunks_exact(6)
    .map(|plant| (plant[0], plant[2]))
    .collect()
}

fn on_meadow(core: &SimCore, plants: &[(f32, f32)]) -> usize {
    plants
        .iter()
        .filter(|&&(x, z)| core.biome_map.class_at(x, z) == Biome::Meadow)
        .count()
}

#[test]
fn a_new_game_on_the_lakeside_world_stands_its_plants_and_no_strewn_meadow_trees() {
    for stems in [
        VegetationConfig::LESS_FOREST_CANOPY_STEMS_PER_HA,
        VegetationConfig::MORE_FOREST_CANOPY_STEMS_PER_HA,
    ] {
        let mut core = test_core();
        let vegetation = VegetationConfig {
            canopy_stems_per_ha: stems,
            ..VegetationConfig::default()
        };
        core.load_world_definition_internal(&bundled_world("lakeside.sqlite"), vegetation)
            .expect("bundled world loads");
        let plants = core.world_starting_plants.clone();
        assert!(!plants.is_empty());
        let land = canopy(&core);
        assert_eq!(core.lay_starting_roads_internal(), 0);
        core.finalize_network_render_products();
        let left_out = lay_starting_plants(&mut core);
        let game = canopy(&core);
        let missing: Vec<_> = plants
            .iter()
            .filter(|plant| !game.contains(&(plant.x, plant.z)))
            .map(|plant| (plant.species, plant.variant & 0x7f, plant.x, plant.z))
            .collect();
        assert!(missing.is_empty(), "plants without a site: {missing:?}");
        assert_eq!(left_out, 0);
        // What the generator still grows on a meadow is the young fringe of the forest's edge.
        let strewn = on_meadow(&core, &land);
        let kept = on_meadow(&core, &game) - on_meadow(&core, &plants_at(&plants));
        assert!(kept * 2 < strewn, "{kept} of {strewn} strewn trees are left");
        // The forests are the generator's, as they were but for the road.
        let forest = |all: &[(f32, f32)]| all.len() - on_meadow(&core, all);
        let grown = forest(&game) - forest(&plants_at(&plants));
        assert!(grown <= forest(&land) && grown * 100 > forest(&land) * 97);
        assert!(core.undo_stack.is_empty());

        // The save keeps both.
        let path = std::env::temp_dir().join(format!(
            "starting_plants_{}_{stems:.0}.sqlite",
            std::process::id()
        ));
        core.save_game_settled(path.to_str().unwrap(), None)
            .expect("game saves");
        let mut loaded = test_core();
        loaded
            .load_game_internal(path.to_str().unwrap())
            .expect("game loads");
        std::fs::remove_file(&path).ok();
        assert_eq!(canopy(&loaded), game);
    }

    // A new game without vegetation has none of them.
    let mut bare = test_core();
    let off = VegetationConfig {
        enabled: false,
        ..VegetationConfig::default()
    };
    bare.load_world_definition_internal(&bundled_world("lakeside.sqlite"), off)
        .expect("bundled world loads");
    assert_eq!(lay_starting_plants(&mut bare), 0);
    assert!(canopy(&bare).is_empty());
}

fn plants_at(plants: &[AuthoredPlant]) -> Vec<(f32, f32)> {
    plants.iter().map(|plant| (plant.x, plant.z)).collect()
}

// The ridge road's gravel edge is drawn as a slope up from the asphalt; what drives or walks over it
// feels that slope and not the raised band's 0.12 m step, which threw a scooter at the white line.
#[test]
fn a_wheel_rolls_up_a_shoulder_as_it_is_drawn() {
    let mut core = test_core();
    core.benchmark_mode = false;
    core.load_world_definition_internal(&bundled_world("ridge.sqlite"), VegetationConfig::default())
        .expect("bundled world loads");
    core.lay_starting_roads_internal();
    core.finalize_network_render_products();
    core.refresh_frame_queries();
    let queries = core.frame_queries();
    let surface = queries.surface.as_ref().expect("a published surface");
    let edge = core
        .region_graph
        .edges()
        .iter()
        .filter(|edge| !edge.deleted)
        .max_by_key(|edge| edge.geometry.len())
        .expect("the road");
    let half_m = edge.width * 0.5;
    let mut met = 0;
    for ends in edge.geometry.windows(2).skip(20).step_by(40) {
        let (a, b) = (Vector2::new(ends[0].x, ends[0].z), Vector2::new(ends[1].x, ends[1].z));
        let along = (b - a).normalized();
        for side in [along.orthogonal(), -along.orthogonal()] {
            let at = |lateral: f32| {
                let p = (a + b) * 0.5 + side * lateral;
                surface.surface_below(p, 10_000.0).expect("ground")
            };
            let raised = surface.surface_height_at((a + b) * 0.5 + side * (half_m + 0.1)) - at(half_m - 0.05);
            met += usize::from(raised > 0.1);
            // From the asphalt to just inside the shoulder's outer edge, 5 cm at a time.
            for step in 0..15 {
                let lateral = half_m - 0.03 + step as f32 * 0.05;
                let rise = at(lateral + 0.05) - at(lateral);
                assert!(rise.abs() < 0.03, "{lateral}: {rise}");
            }
        }
    }
    assert!(met > 10, "{met} raised shoulders met");
}
