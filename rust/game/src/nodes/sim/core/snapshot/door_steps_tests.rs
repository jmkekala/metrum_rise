// SPDX-License-Identifier: GPL-3.0-or-later

//! The height of someone the simulation does not move, at a door with steps and without.

use super::*;
use crate::assets::{AnchorType, AssetManifest};
use crate::nodes::sim::core::street_scene::{add_street, blank_world, place_kind_at};

const STEPS: [[f32; 2]; 3] = [[0.0, 0.6], [1.0, 0.6], [2.0, 0.0]];

// A house beside a street on flat ground with `steps` before its door, and the door.
fn house(steps: &[[f32; 2]]) -> (SimCore, usize, Vector2) {
    let mut manifest: AssetManifest = toml::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../benchmarks/fixtures/kuopio-terrain/building-site.toml"
    )))
    .unwrap();
    manifest.mesh_parts[0].imported_bounds = Some([[-0.75, 0.0, -0.75], [0.75, 1.0, 0.75]]);
    let door = manifest.anchors.iter_mut().find(|a| a.anchor_type == AnchorType::Entrance);
    door.unwrap().steps = steps.to_vec();
    let id = manifest.qualified_id("test");
    let mut core = blank_world(|_| {});
    core.allocator.registry.register("test", manifest, String::new());
    add_street(&mut core, &[Vector2::new(-200.0, 0.0), Vector2::new(200.0, 0.0)]).unwrap();
    core.precompute_road_mesh_data();
    let placed = place_kind_at(&mut core, &id, 0, 0.0, 1.0, None).unwrap();
    if core.allocator.buildings[placed].is_under_construction() {
        core.complete_construction_site(placed);
    }
    core.rebuild_building_entrances_internal();
    let door = core.allocator.entrances[placed].door_pos;
    (core, placed, door)
}

// The steps `d` metres out from the door, read as the bridge does.
fn steps_at(core: &mut SimCore, door: Vector2, d: f32) -> f32 {
    let at = door + Vector2::new(0.6, 0.8) * d;
    let ground = core.get_world_surface_height_internal(at);
    let mut doors = DoorsNear::default();
    assert!(doors.wants_look(at, core.doors_key()));
    doors.keep(core.look_for_doors(at).unwrap());
    assert!(!doors.wants_look(at, core.doors_key()));
    doors.steps_m(at, ground, ground + 1.0)
}

#[test]
fn someone_bound_to_no_building_stands_on_the_steps_of_the_nearest_door() {
    let (mut core, building, door) = house(&STEPS);
    for (d, high) in [(0.0, 0.6), (0.9, 0.6), (1.5, 0.3), (2.1, 0.0), (5.9, 0.0), (6.5, 0.0), (30.0, 0.0)] {
        let steps = steps_at(&mut core, door, d);
        assert!((steps - high).abs() < 1e-3, "{d} m from the door: {steps}");
        // The city's people get the same.
        let at = door + Vector2::new(0.6, 0.8) * d;
        assert_eq!(steps, core.door_steps_m(building, at), "{d}");
    }
    core.allocator.buildings[building].set_construction_hours_left(5);
    assert_eq!(steps_at(&mut core, door, 0.5), 0.0, "a building site has no steps yet");

    let (mut core, _, door) = house(&[]);
    assert_eq!(steps_at(&mut core, door, 0.5), 0.0, "a door without steps");
}

#[test]
fn doors_are_read_again_only_after_a_walk_or_a_change() {
    let (mut core, building, door) = house(&STEPS);
    core.refresh_frame_queries();
    let key = core.frame_queries().doors;
    assert_eq!(key, core.doors_key(), "the published key is the core's");
    let mut doors = DoorsNear::default();
    doors.keep(core.look_for_doors(door).unwrap());
    let along = |d: f32| door + Vector2::new(d, 0.0);
    assert!(!doors.wants_look(along(AGAIN_M - 1.0), key));
    assert!(doors.wants_look(along(AGAIN_M + 1.0), key));
    assert!(doors.look_at(along(LOOK_M - 1.0)).is_some(), "until the core is free it still answers");
    assert!(doors.look_at(along(LOOK_M + 1.0)).is_none());

    assert!(core.bulldoze_building(building));
    core.rebuild_building_entrances_internal();
    core.refresh_frame_queries();
    let gone = core.frame_queries().doors;
    assert!(doors.wants_look(door, gone), "a building removed");
    doors.keep(core.look_for_doors(door).unwrap());
    assert_eq!((doors.looks.len(), doors.steps_m(door, 0.0, 1.0)), (1, 0.0));
}

#[test]
fn the_nearest_door_decides_on_its_own_level() {
    let door = |building, x, steps: &[[f32; 2]]| Door {
        building,
        at: Vector2::new(x, 0.0),
        floor_m: 10.0,
        steps: steps.into(),
    };
    let mut doors = DoorsNear::default();
    doors.keep(DoorsLook {
        key: DoorsKey::default(),
        at: Vector2::ZERO,
        doors: vec![door(0, 0.0, &STEPS), door(1, 1.6, &[])],
    });
    assert_eq!(doors.steps_m(Vector2::new(0.7, 0.0), 10.0, 11.0), 0.6);
    assert_eq!(doors.steps_m(Vector2::new(0.9, 0.0), 10.0, 11.0), 0.0, "the neighbour has none");
    assert_eq!(doors.steps_m(Vector2::ZERO, 4.0, 5.0), 0.0, "in a tunnel under the yard");
    assert_eq!(doors.steps_m(Vector2::ZERO, 10.0, 16.0), 0.0, "on the roof over the door");
    for n in 1..=6u8 {
        let at = Vector2::new(f32::from(n) * 100.0, 0.0);
        doors.keep(DoorsLook { key: DoorsKey::default(), at, doors: Vec::new() });
    }
    assert_eq!(doors.looks.len(), KEPT_LOOKS);
}
