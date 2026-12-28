// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `hillside_kinds` that other test modules use too.

use crate::assets::test_pack::hillside_entries;
use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::core::street_scene::{place_kind_at, plane, register_entries};
use crate::nodes::sim::core::tests::building_site_terrain::ramps_fixtures::{straight, street_on};
use crate::simulation::buildings::allocator::resolve_ramps_unruled;
use crate::simulation::parking::PlaceSource;
use crate::simulation::terrain::graded::{Level, TileKey, WallFace, bake_tiles};
use godot::prelude::{Vector2, Vector3};
use std::collections::HashMap;

// A wall face at least this tall is reported.
const WALL_M: f32 = 0.01;

// The touch distance of the road rule, metres: a road point nearer the pad than this meets it
// within 1:2 of this distance, 5 cm, so a wall face from the pad's own seams there is no
// taller (bar: none taller) and a ruling that short falls at most that.
pub(super) const TOUCH_M: f32 = 0.1;

// The grades the streets climb.
pub(super) const CLIMBS: [f32; 5] = [0.0, 0.04, 0.08, 0.12, 0.25];

// Registers every kind of the fixture, in its order; returns their qualified ids.
pub(super) fn register_kinds(core: &mut SimCore) -> Vec<String> {
    register_entries(core, hillside_entries())
}

// Places `asset` on side `side` of edge 0 at its middle: a zoned kind on a lot of its size and
// profile, an explicit one through its tool. The building, or the refusal.
pub(super) fn place_kind(core: &mut SimCore, asset: &str, side: f32) -> Result<usize, String> {
    place_kind_at(core, asset, 0, 0.0, side, None)
}

// The GL0 tiles about the box `[min_x, min_z, max_x, max_z]` grown by 16 m.
pub(super) fn tiles_about(b: [f32; 4]) -> Vec<TileKey> {
    let (a, c) = (
        TileKey::at(f64::from(b[0]) - 16.0, f64::from(b[1]) - 16.0),
        TileKey::at(f64::from(b[2]) + 16.0, f64::from(b[3]) + 16.0),
    );
    (a.x..=c.x)
        .flat_map(|x| (a.z..=c.z).map(move |z| TileKey { x, z }))
        .collect()
}

// Each wall face of `tiles` at their finest level, by tile and ends, with its height.
pub(super) fn walls(core: &mut SimCore, tiles: &[TileKey]) -> HashMap<(i32, i32, [u32; 4]), f32> {
    core.allocator
        .prepare_building_site_query_index(core.config.zone_cell_m);
    let mut payload = Vec::new();
    bake_tiles(
        &core.heightmap,
        &core.transit_network.roadbed,
        &core.allocator,
        tiles,
        Level::Gl0,
        &mut payload,
    )
    .expect("bake");
    let mut out = HashMap::new();
    for (tile, payload) in tiles.iter().zip(&payload) {
        for &WallFace { a, b, bottom, top } in &payload.walls {
            let height = (top[0] - bottom[0]).max(top[1] - bottom[1]);
            out.insert(
                (tile.x, tile.z, [a[0], a[1], b[0], b[1]].map(f32::to_bits)),
                height,
            );
        }
    }
    out
}

// The walls `site` raised: faces at least `WALL_M` tall that `before` lacked or held lower.
pub(super) fn own_walls(
    before: &HashMap<(i32, i32, [u32; 4]), f32>,
    after: &HashMap<(i32, i32, [u32; 4]), f32>,
) -> (usize, f32) {
    after
        .iter()
        .filter(|&(key, &height)| {
            height >= WALL_M && before.get(key).is_none_or(|&old| height > old + WALL_M)
        })
        .fold((0, 0.0f32), |(n, worst), (_, &h)| (n + 1, worst.max(h)))
}

// One accepted site's measures: its ramps' steepest ruling (fall over run), whether the 1:2
// rule dropped a ruling, and its bays' steepest parked pose in degrees, with how many bays.
pub(super) fn measure_site(core: &mut SimCore, idx: usize) -> (f32, bool, f32, usize) {
    for _ in 0..16 {
        core.build_snapshot();
        if !core.parking.has_paint_dirty() && !core.lot_edges.has_dirty() {
            break;
        }
    }
    let site = &core.allocator.building_sites[idx];
    let roadbed = &core.transit_network.roadbed;
    let dropped = resolve_ramps_unruled(site.ramp_inputs(), roadbed) != site.ramps;
    let mut steepest = 0.0f32;
    for ruling in site.ramps.iter().flat_map(|ramp| ramp.rulings) {
        let run = ruling.pad.distance_to(ruling.road);
        let fall = (ruling.road_height_m - site.support_height_m).abs();
        assert!(fall <= 0.5 * run.max(TOUCH_M) + 0.002, "a ruling falls {fall} m over {run} m");
        if run > TOUCH_M {
            steepest = steepest.max(fall / run);
        }
    }
    let handle = core.allocator.building_handles.handle(idx).to_bits();
    let mut tilt = 0.0f32;
    let mut bays = 0;
    for (source, position, heading) in core.parking.every_place() {
        let owner = match source {
            PlaceSource::Building { building, .. } | PlaceSource::Dock { building, .. } => building,
            PlaceSource::Kerb { .. } => continue,
        };
        if owner != handle {
            continue;
        }
        let pose = core.parked_ground_pose(0, source, position, heading);
        let up = Vector3::new(pose[1], pose[5], pose[9]);
        tilt = tilt.max((up.y / up.length()).clamp(-1.0, 1.0).acos().to_degrees());
        bays += 1;
    }
    (steepest, dropped, tilt, bays)
}

// A street through the origin along x on a plane climbing `climb` along it and `across` across.
pub(super) fn hillside_street(climb: f32, across: f32) -> SimCore {
    street_on(|c| plane(c, Vector2::new(climb, across)), &straight(0.0))
}
