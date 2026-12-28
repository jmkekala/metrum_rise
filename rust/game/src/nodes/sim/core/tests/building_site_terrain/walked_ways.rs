// SPDX-License-Identifier: GPL-3.0-or-later

//! Walkers follow the paved way between door and kerb (`PARK-40` round W2), on round L2's
//! setback factory (`machinery_factory_1`, its way 40 m down the truck drive) and round
//! L3's setback food factory (`food_processing_factory_1`) on the
//! `TERRAIN-82` hillside street, level and climbing, both sides: a walker leaving and one
//! arriving stays within 5 cm of the site's paving for the whole leg (but the door's own link
//! out of its part and the step from the lot line to the kerb point, which leave the paving by
//! design), walks the way's length as quoted, continues tick for tick from a save made in the
//! middle of the leg, and is never stuck when the asset is reloaded under it.

use super::hillside_kinds_fixtures::{hillside_street, place_kind};
use super::setback_ramps_fixtures::{
    polygon_distance, register_explicit_setback_kinds, register_setback_kinds,
};
use super::*;
use crate::nodes::sim::core::street_scene::{along_line, door_walker};
use crate::simulation::economy::agents::{
    TRANSIT_ACCESS_EGRESS, TRANSIT_ACCESS_INGRESS, TRANSIT_IN_BUILDING, TRANSIT_NETWORK,
};
use crate::simulation::network::lanes::LaneSystem;

const FACTORY: &str = "machinery_factory_1";
const DELTA_S: f32 = 0.1;
// The paving bar.
const OFF_PAVING_M: f32 = 0.05;

// The hillside street climbing `climb` with setback kind `kind` on side `side`; the core and
// the building.
fn kind_on(kind: &str, climb: f32, side: f32) -> (SimCore, usize) {
    let mut core = hillside_street(climb, 0.0);
    let ids = register_setback_kinds(&mut core);
    let asset = ids.iter().find(|id| id.ends_with(kind)).unwrap().clone();
    let idx = place_kind(&mut core, &asset, side).expect("the kind builds");
    (core, idx)
}

// [`kind_on`] with the setback versions made explicit assets: the setback factory's authored
// yard, which a generated plot does not keep (`PARCEL-12` round EX).
fn kind_explicit(kind: &str, climb: f32, side: f32) -> (SimCore, usize) {
    let mut core = hillside_street(climb, 0.0);
    let ids = register_explicit_setback_kinds(&mut core);
    let asset = ids.iter().find(|id| id.ends_with(kind)).unwrap().clone();
    let idx = place_kind(&mut core, &asset, side).expect("the kind builds");
    (core, idx)
}

fn factory_on(climb: f32, side: f32) -> (SimCore, usize) {
    kind_on(FACTORY, climb, side)
}

// A point's distance from a polyline. O(points).
fn polyline_distance(p: Vector2, line: &[Vector2]) -> f32 {
    line.windows(2)
        .map(|w| {
            let ab = w[1] - w[0];
            let t = ((p - w[0]).dot(ab) / ab.length_squared().max(1e-12)).clamp(0.0, 1.0);
            p.distance_to(w[0] + ab * t)
        })
        .fold(f32::INFINITY, f32::min)
}

fn tick(core: &mut SimCore) {
    core.agents.tick(
        &core.allocator,
        &mut core.transit_network,
        &mut core.region_graph,
        DELTA_S,
        &core.time,
    );
}

// Walks walker `id` until its leg ends (on the sidewalk or in the building); its positions,
// the start first.
fn walk_leg(core: &mut SimCore, id: usize) -> Vec<Vector2> {
    let mut at = vec![Vector2::new(core.agents.pos_x[id], core.agents.pos_y[id])];
    for _ in 0..5_000 {
        tick(core);
        at.push(Vector2::new(core.agents.pos_x[id], core.agents.pos_y[id]));
        if matches!(core.agents.transit[id], TRANSIT_NETWORK | TRANSIT_IN_BUILDING) {
            return at;
        }
    }
    panic!("walker {id} is stuck on its leg at {:?}", at.last());
}

#[test]
fn walkers_keep_to_the_setback_factorys_paving_both_ways_on_a_slope() {
    for (kind, climb) in [
        (FACTORY, 0.0),
        (FACTORY, 0.12),
        ("food_processing_factory_1", 0.0),
        ("food_processing_factory_1", 0.11),
    ] {
        for side in [1.0, -1.0] {
            let label = format!("{kind} climb {:.0} % side {side:+}", climb * 100.0);
            let (mut core, idx) = kind_on(kind, climb, side);
            let entrance = core.allocator.entrances[idx].clone();
            let way = core.allocator.walk_ways.way(idx).to_vec();
            // Both kinds have a way: the food factory's door leads along the concrete walk under
            // its forecourt canopy to the yard and down the truck drive (`PARK-40` follow-up).
            assert!(way.len() >= 3 && entrance.walk_m > 0.0, "{label}: {way:?} {entrance:?}");
            assert_eq!(way[0], entrance.door_pos, "{label}");
            assert_eq!(way[way.len() - 1], entrance.curb_pos, "{label}");
            // The paved part: from the door link's end (the foot) to the street end.
            let paved = &way[1..way.len() - 1];
            let paving: Vec<Vec<Vector2>> = core.allocator.building_sites[idx]
                .surfaces
                .iter()
                .map(|s| s.vertices_world.clone())
                .collect();
            let off = |p: Vector2| {
                paving
                    .iter()
                    .map(|polygon| polygon_distance(p, polygon))
                    .fold(f32::INFINITY, f32::min)
            };
            for egress in [true, false] {
                let id = door_walker(&mut core, idx, egress);
                let at = walk_leg(&mut core, id);
                let mut worst: f32 = 0.0;
                // The leg's length as walked, along the way: from where the walker set out to
                // where it left the way (tick ends cut a corner's chord, so not their sum).
                let mut reversed = way.clone();
                reversed.reverse();
                let line = if egress { &way } else { &reversed };
                let walked = along_line(at[at.len() - 1], line) - along_line(at[0], line);
                for &p in &at {
                    // Every position lies on the way, but within the 5 cm a step may cut a
                    // corner by (`local_access_target_segment`'s snap to a vertex).
                    assert!(polyline_distance(p, &way) <= 0.05, "{label} {egress}: {p:?}");
                    if polyline_distance(p, paved) <= 0.05 {
                        worst = worst.max(off(p));
                    }
                }
                eprintln!(
                    "PARK-40 {label} {}: {} ticks, walked {walked:.3} m, quoted {:.3} m, worst \
                     off the paving {worst:.4} m",
                    if egress { "leaving" } else { "arriving" },
                    at.len() - 1,
                    entrance.walked_m()
                );
                // Tick ends move on along the way, never back.
                let mut last = 0.0;
                for &p in &at {
                    let s = along_line(p, line);
                    assert!(s + 0.05 >= last, "{label} {egress}: back at {p:?}");
                    last = s;
                }
                assert!(worst <= OFF_PAVING_M, "{label} {egress}: {worst} m off the paving");
                // The quote is the leg as walked.
                assert!((walked - entrance.walked_m()).abs() <= 0.01, "{label} {egress}: {walked}");
                assert_eq!(
                    core.agents.transit[id],
                    if egress { TRANSIT_NETWORK } else { TRANSIT_IN_BUILDING },
                    "{label}"
                );
            }
        }
    }
}

#[test]
fn a_save_in_the_middle_of_a_walk_continues_tick_for_tick() {
    let (mut core, idx) = factory_on(0.07, 1.0);
    for egress in [true, false] {
        let id = door_walker(&mut core, idx, egress);
        for _ in 0..60 {
            tick(&mut core);
        }
        let transit = if egress {
            TRANSIT_ACCESS_EGRESS
        } else {
            TRANSIT_ACCESS_INGRESS
        };
        assert_eq!(core.agents.transit[id], transit, "{egress}: still on the leg");
        let path = super::super::temp_save_path("park40_mid_walk");
        core.save_game_settled_at(path.to_str().unwrap(), None, 0)
            .expect("save");
        let mut loaded = test_core();
        register_setback_kinds(&mut loaded);
        loaded.load_game_internal(path.to_str().unwrap()).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(loaded.allocator.walk_ways.way(idx), core.allocator.walk_ways.way(idx));
        let mut steps = 0;
        while core.agents.transit[id] == transit {
            tick(&mut core);
            tick(&mut loaded);
            for (a, b) in [
                (core.agents.pos_x[id], loaded.agents.pos_x[id]),
                (core.agents.pos_y[id], loaded.agents.pos_y[id]),
            ] {
                assert_eq!(a.to_bits(), b.to_bits(), "{egress}: step {steps}");
            }
            assert_eq!(core.agents.transit[id], loaded.agents.transit[id]);
            steps += 1;
            assert!(steps < 5_000, "{egress}: stuck");
        }
        assert!(steps > 10, "{egress}: the save was made mid-leg");
        core = loaded;
    }
}

#[test]
fn an_asset_reload_under_a_walker_leaves_none_stuck() {
    for egress in [true, false] {
        let (mut core, idx) = kind_explicit(FACTORY, 0.0, 1.0);
        let id = door_walker(&mut core, idx, egress);
        for _ in 0..80 {
            tick(&mut core);
        }
        // The asset reloaded without its truck drive: the way, the station and the kerb point
        // move under the walker.
        let asset = core.allocator.buildings[idx].asset_id.clone();
        let entry = core.allocator.registry.get(&asset).unwrap().clone();
        let mut manifest = entry.manifest.clone();
        manifest.site_surfaces.retain(|s| !s.setback);
        core.allocator
            .registry
            .register(&entry.pack_id, manifest, String::new());
        core.allocator.rebuild_entrance_cache(
            &core.region_graph,
            &core.transit_network.lane_system as &LaneSystem,
        );
        // Its paving no longer reaches the street: the straight line again.
        assert_eq!(core.allocator.entrances[idx].walk_m, 0.0);
        assert!(core.allocator.walk_ways.way(idx).is_empty());
        let at = walk_leg(&mut core, id);
        eprintln!("PARK-40 reload {egress}: ended in {} ticks", at.len() - 1);
    }
}

// The test and benchmark cities' packs as they register them (no imported bounds: their parts are
// no walls): which kinds' walkers walk a door way (`D3`, the 30k fixture's digests).
#[test]
fn the_fixture_packs_door_ways() {
    let mut core = test_core();
    crate::nodes::sim::core::scenario::install_bootstrap_assets(&mut core);
    let registry = &core.allocator.registry;
    let mut ids: Vec<&str> = registry.qualified_ids().collect();
    ids.sort_unstable();
    let mut with = Vec::new();
    for id in ids {
        if let Some(way) = registry.get(id).unwrap().door_way.as_deref() {
            let length: f32 = way
                .windows(2)
                .map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]))
                .sum();
            eprintln!("PARK-40 fixture door way {id}: {} points, {length:.2} m", way.len());
            with.push(id.to_owned());
        }
    }
    eprintln!("PARK-40 fixture kinds with a door way: {with:?}");
}
