// SPDX-License-Identifier: GPL-3.0-or-later

//! The yards read the ground through a query index that stands at the live roadbed
//! (`TERRAIN-101`): an edit that publishes building sites after its roadbed compiled and before
//! that change's own publication (a removed street's buildings going one by one, a re-seat on
//! roads that followed the ground), and a building given back where no road reaches. After each
//! edit and each undo the yards, the ramps, the index and the graded ground equal those built
//! from nothing.

use super::*;
use crate::nodes::sim::editing::TerrainBrushMode;
use crate::simulation::terrain::graded::{QueryScratch, TerrainQueryIndex};

// Every derived product of the ground against one built from nothing: the yards and the ramps
// against a fresh resolve, the index against a rebuild, and the town's ground on a 5 m by 4 m
// grid read through the index against the gather reference, bit for bit.
fn assert_from_nothing(core: &mut SimCore, name: &str) {
    assert_current(core, name);
    let ramps = core.allocator.stale_site_ramps(&core.transit_network.roadbed);
    assert!(ramps.is_empty(), "{name}: stale ramps {ramps:?}");
    let mut fresh = TerrainQueryIndex::default();
    fresh.rebuild_all(&core.transit_network.roadbed, &core.allocator);
    assert!(
        core.terrain_query_index.same_inputs(&fresh),
        "{name}: the index: {}",
        core.terrain_query_index.difference(&fresh)
    );
    let indexed = core.graded_surface();
    let gathered = GradedSurface { query_index: None, ..core.graded_surface() };
    let (mut a, mut b) = (QueryScratch::default(), QueryScratch::default());
    for z in (-70..=70).step_by(4) {
        for x in (-100..=100).step_by(5) {
            let (x, z) = (f64::from(x), f64::from(z));
            assert_eq!(
                indexed.ground_height_at(x, z, &mut a).to_bits(),
                gathered.ground_height_at(x, z, &mut b).to_bits(),
                "{name}: the ground at ({x}, {z})"
            );
        }
    }
}

// A yard without its building: the land, the sides paved and the surfaces, world millimetres.
type LandYard = (Vec<[i64; 2]>, u8, Vec<Vec<[i64; 2]>>);

// The yards by land: a removal's undo may give the buildings back in another order.
fn by_land(core: &SimCore) -> Vec<LandYard> {
    let mut found: Vec<LandYard> = (yards(core).into_iter()).map(|y| (y.land, y.sides, y.surfaces)).collect();
    found.sort();
    found
}

// The street of [`grown_street`], parted at x = 40 m by a crossing street when `crossed`: a long
// arm west of it and a short one east of it, each with yards.
fn town(gradient: Vector2, crossed: bool) -> SimCore {
    let mut core = grown_street(gradient);
    if crossed {
        add_street(&mut core, &[Vector2::new(40.0, -60.0), Vector2::new(40.0, 60.0)]).expect("the crossing");
    }
    core.adopt_book_and_seal_take();
    core.finalize_network_render_products();
    core
}

// The street with the most buildings bulldozed as the player does it, then taken back: the products
// after each step, and the yards of before given back.
fn remove_and_undo(gradient: Vector2, crossed: bool) {
    let mut core = town(gradient, crossed);
    assert_from_nothing(&mut core, "before");
    let before = by_land(&core);
    let mut on_street = std::collections::BTreeMap::<usize, usize>::new();
    for building in &core.allocator.buildings {
        *on_street.entry(building.edge_idx).or_default() += 1;
    }
    let (&street, &count) = on_street.iter().max_by_key(|(_, count)| **count).unwrap();
    assert!(count >= 3, "buildings by street: {on_street:?}");
    assert!(core.bulldoze_road_edge_for_test(street), "removed");
    core.finalize_network_render_products();
    assert_from_nothing(&mut core, "removed");
    let left = by_land(&core);
    assert_eq!(left.is_empty(), !crossed, "{} yards left", left.len());
    assert!(core.undo_action_internal(), "undone");
    core.finalize_network_render_products();
    assert_from_nothing(&mut core, "undone");
    assert_eq!(by_land(&core), before, "the yards given back");
}

/// The player bulldozes one arm of a crossing with several shops and factories on it, then takes
/// it back, on level ground and on a slope. The edit used to compile the roadbed and publish each
/// building's going against an index naming the arm's pieces, which panicked in the next yard.
/// (A street that meets no other leaves no lane to lift, so its removal compiled nothing yet.)
#[test]
fn a_streets_removal_and_its_undo_read_the_ground_of_the_roads_that_stand() {
    remove_and_undo(Vector2::ZERO, true);
    remove_and_undo(Vector2::new(0.0, 0.08), true);
}

/// The town's one street with every building on it, level and sloped: the undo gives the
/// buildings back before the street, where no road reaches, and the index holds their pads.
#[test]
fn a_building_given_back_where_no_road_reaches_is_in_the_index() {
    remove_and_undo(Vector2::ZERO, false);
    remove_and_undo(Vector2::new(0.0, 0.08), false);
}

/// "Roads follow" on: the release compiles the followed roads, then re-seats their buildings and
/// publishes the sites before the roads' own publication. The yards beside them read the
/// followed roads, through the undo and the redo too.
#[test]
fn a_followed_streets_yards_read_the_ground_of_the_moved_road() {
    let mut core = town(Vector2::new(0.0, 0.02), true);
    let before = by_land(&core);
    core.game_terrain_roads_follow = true;
    let at = Vector2::new(-40.0, 0.0);
    core.begin_game_terrain_stroke(TerrainBrushMode::Raise, at, 30.0, 1.0, Vector3::ZERO, Vector3::ZERO);
    core.game_terrain_stroke_step(at, 1.0);
    let generation = core.transit_network.roadbed.generation();
    assert!(core.finish_game_terrain_stroke(), "the stroke changed the ground");
    assert_ne!(core.transit_network.roadbed.generation(), generation, "the road followed");
    core.finalize_network_render_products();
    assert_from_nothing(&mut core, "followed");
    let followed = by_land(&core);
    assert!(core.undo_action_internal(), "undone");
    core.finalize_network_render_products();
    assert_from_nothing(&mut core, "undone");
    assert_eq!(by_land(&core), before, "the yards before the stroke");
    assert!(core.redo_terrain_action_internal(), "redone");
    core.finalize_network_render_products();
    assert_from_nothing(&mut core, "redone");
    assert_eq!(by_land(&core), followed, "the yards of the stroke");
}
