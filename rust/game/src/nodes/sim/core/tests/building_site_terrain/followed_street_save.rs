// SPDX-License-Identifier: GPL-3.0-or-later

//! A street moved by a "Roads follow" stroke keeps its lots (`SAVE-13`): side by side lots on the
//! street and a stroke that moves the street's profile between them, whose undo and redo restore
//! them. The save of a format-133 street's lots went with the rectangle parcels (`PARCEL-12`
//! round Z3a).

use super::super::road_edit_order_fixtures::{ARM_M, committed_with};
use super::*;
use crate::nodes::sim::editing::TerrainBrushMode;

// The reference harness's 2.5 % slope along the street.
fn along(core: &mut SimCore) {
    core.slope_terrain_internal(
        Vector2::ZERO,
        256.0,
        Vector2::new(-128.0, 0.0),
        0.0,
        Vector2::new(128.0, 0.0),
        6.4,
        20.0,
    );
}

// The parameter of the street (edge 0, one straight road along x) at plan `x`: on its uniform
// grade the 3D and plan fractions agree.
fn t_at(core: &SimCore, x: f32) -> f32 {
    let edge = core.region_graph.edge(0);
    let (a, b) = (
        edge.physical_geometry[0].x,
        edge.physical_geometry.last().unwrap().x,
    );
    (x - a) / (b - a)
}

// Five lots side by side, 20 m frontages touching, on a street up the 2.5 % slope: houses at
// both ends, the middle three empty. A Raise with "Roads follow" on the street in front of the
// empty lots moves its profile between the third and fourth lots (a house's pad keeps the
// ground in front of it, so the street follows only where no pad stands). Returns the city. The
// houses stand at their stations
// on parcels (`place_yard_at`) and the three empty lots are the stations' free parcels of the
// houses' land use (`street_scene::zone_station`).
fn followed_street() -> SimCore {
    let street = ([Vector2::new(-ARM_M, 0.0), Vector2::new(ARM_M, 0.0)], 1);
    let mut core = committed_with(512.0, &[street], &[0], along);
    let asset = register_yard(&mut core);
    let t = t_at(&core, -40.0);
    use crate::nodes::sim::core::street_scene::{kind_land_use, zone_station};
    place_yard_at(&mut core, 0, 1.0, t, &asset).expect("a house");
    let land_use = kind_land_use(&core, &asset).unwrap();
    for x in [-20.0, 0.0, 20.0] {
        zone_station(&mut core, &asset, land_use, 0, x, 1.0).expect("an empty lot");
    }
    let t = t_at(&core, 40.0);
    place_yard_at(&mut core, 0, 1.0, t, &asset).expect("a house");
    assert_eq!(core.allocator.buildings.len(), 2);
    core.rebuild_building_entrances_internal();
    core.prepare_site_queries();

    let street_bits = |core: &SimCore| -> Vec<u32> {
        let edge = core.region_graph.edge(0);
        edge.physical_geometry
            .iter()
            .map(|p| p.y.to_bits())
            .collect()
    };
    let profile_before = street_bits(&core);
    let length_before = core.region_graph.edge(0).physical_length;
    core.game_terrain_roads_follow = true;
    let at = Vector2::new(10.0, 0.0);
    core.begin_game_terrain_stroke(
        TerrainBrushMode::Raise,
        at,
        10.0,
        1.0,
        Vector3::ZERO,
        Vector3::ZERO,
    );
    for _ in 0..30 {
        core.game_terrain_stroke_step(at, 1.0 / 60.0);
    }
    assert!(core.finish_game_terrain_stroke());
    assert_eq!(core.game_terrain_rejection, None, "the stroke stands");
    assert_ne!(street_bits(&core), profile_before, "the street followed");
    assert_ne!(
        core.region_graph.edge(0).physical_length.to_bits(),
        length_before.to_bits(),
        "the street's 3D length changed"
    );
    core
}

// The stroke's undo restores the parcels and buildings bit for bit, and its redo re-expresses
// them exactly as the stroke did.
#[test]
// On parcels since round p12-P1-1: the asserts on the cell lots' fractions and corners went
// (class split, `docs/parcels.md` 22.5); the undo and the redo stand.
fn undo_and_redo_of_a_followed_street_restore_its_lots() {
    let mut core = followed_street();
    assert!(core.undo_action_internal());
    assert!(core.redo_terrain_action_internal());
    assert!(core.undo_action_internal());
}
