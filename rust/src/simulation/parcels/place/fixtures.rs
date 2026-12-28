// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `place::tests` that other test modules use too.

use crate::assets::asset::PlotNeed;
use crate::simulation::buildings::allocator::building_local_xz_basis;
use crate::simulation::parcels::geom::{Place, cross, dot, inside_land, len2, point_in_polygon, sub};
use crate::simulation::parcels::place::{EnginePose, PlacedSite, Plot, SavedSite, place_site};
use crate::simulation::parcels::rect::{FoundRect, RectScratch};
use crate::simulation::parcels::types::Point;
use godot::prelude::Vector2;

/// What [`check_site`] measured on one placed site.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct SiteCheck {
    /// The greatest distance, in millimetres, between a point read through the game's basis and
    /// the same point read through `PlotNeed::place`, each counted from its own reading of the
    /// asset's origin.
    pub(crate) reading_mm: f64,
    /// The greatest distance, in millimetres, from the integer origin to the exact one.
    pub(crate) origin_mm: f64,
    /// The greatest distance, in millimetres, by which a lot corner or point read through the
    /// engine's `f32` pose, rounded to the millimetre, lies outside the plot.
    pub(crate) outside_mm: f64,
}

/// A need of `w` by `d` millimetres centred on its origin, fronting `+Z`: the shape of every
/// need an asset gives.
pub(crate) fn centred(w: i64, d: i64) -> PlotNeed {
    PlotNeed {
        width: w,
        depth: d,
        origin: [w / 2, d / 2],
        front: [0, 1],
    }
}

// The asset-local point (millimetres) of the need-frame point `[along, back]`: the inverse of
// `PlotNeed::place`.
fn local_of(need: &PlotNeed, at: [i64; 2]) -> [i64; 2] {
    let [fx, fz] = need.front.map(i64::from);
    let (a, b) = (at[0] - need.origin[0], at[1] - need.origin[1]);
    // a along the right-hand axis [fz, -fx], b back from the street, against the frontage
    [a * fz - b * fx, -a * fx - b * fz]
}

// A world point (millimetres) read through the engine's pose and the game's basis, as
// `building_local_xz_pos` reads an anchor, in metres.
pub(super) fn game_reading(pose: &EnginePose, need: &PlotNeed, local: [i64; 2]) -> Vector2 {
    let facing = Vector2::new(pose.facing_dir[0], pose.facing_dir[1]);
    let forward = [f32::from(need.front[0]), 0.0, f32::from(need.front[1])];
    let (bx, bz) = building_local_xz_basis(facing, forward);
    Vector2::new(pose.center_x, pose.center_y)
        + bx * (local[0] as f32 / 1000.0)
        + bz * (local[1] as f32 / 1000.0)
}

// The same point through `PlotNeed::place` and the rectangle's frame, in `f64` millimetres:
// `O + C + (W / 2 - along) û + (back - D / 2) n`.
fn need_reading(saved: &SavedSite, rect: &FoundRect, need: &PlotNeed, local: [i64; 2]) -> [f64; 2] {
    let [along, back] = need.place(local);
    let (num, den) = rect.centre();
    let (ux, uz) = (rect.dir[0] as f64, rect.dir[1] as f64);
    let l = (ux * ux + uz * uz).sqrt();
    let (ux, uz) = (ux / l, uz / l);
    let a = need.width as f64 / 2.0 - along as f64;
    let b = back as f64 - need.depth as f64 / 2.0;
    [
        saved.block_origin[0] as f64 + num[0] as f64 / den as f64 + a * ux - b * uz,
        saved.block_origin[1] as f64 + num[1] as f64 / den as f64 + a * uz + b * ux,
    ]
}

// How far, in millimetres, the point `q` lies outside `polygon`; 0 inside or on it.
fn outside_by(polygon: &[Point], q: Point) -> f64 {
    if point_in_polygon(polygon, q) != Place::Outside {
        return 0.0;
    }
    let m = polygon.len();
    (0..m)
        .map(|i| {
            let (a, b) = (polygon[i], polygon[(i + 1) % m]);
            let (dx, dz) = ((b[0] - a[0]) as f64, (b[1] - a[1]) as f64);
            let (px, pz) = ((q[0] - a[0]) as f64, (q[1] - a[1]) as f64);
            let t = ((px * dx + pz * dz) / (dx * dx + dz * dz)).clamp(0.0, 1.0);
            ((px - t * dx).powi(2) + (pz - t * dz).powi(2)).sqrt()
        })
        .fold(f64::INFINITY, f64::min)
}

/// What holds for a site placed in `plot` (`docs/parcels.md` section 18.1), checked without the
/// pose function's own steps:
///
/// - the saved form gives the rectangle and the pose again, equal;
/// - the rectangle lies inside the plot by the exact test (`inside_land`, in the frame's
///   integer coordinates), and the need inside the rectangle (`width^2 >= W^2 |dir|^2`);
/// - the integer origin lies within 1 mm of the exact one on each axis;
/// - every lot corner and every point of `points` (asset-local millimetres), read through the
///   engine's pose and the game's basis, is where `PlotNeed::place` puts it within 1 mm, and
///   lies in the plot within 2 mm.
///
/// Returns the measured distances, or what failed.
pub(crate) fn check_site(
    plot: &Plot<'_>,
    need: &PlotNeed,
    placed: &PlacedSite,
    points: &[[i64; 2]],
) -> Result<SiteCheck, String> {
    let (rect, saved, pose) = (placed.rect, placed.saved, placed.pose);
    if SavedSite::of(plot.origin, &rect) != saved || saved.rect(need) != rect {
        return Err(format!(
            "the saved form does not give the rectangle {rect:?}"
        ));
    }
    if saved.pose(need) != pose {
        return Err(format!("the saved form does not give the pose {pose:?}"));
    }
    // the rectangle and the plot in the frame's integer coordinates: a turn and a scaling
    let frame = |x: Point| {
        let d = sub(x, rect.anchor);
        [dot(rect.dir, d) as i64, cross(rect.dir, d) as i64]
    };
    let land: Vec<Point> = plot.polygon.iter().map(|&x| frame(x)).collect();
    let (t0, h0) = (rect.along as i64, rect.across as i64);
    let (t1, h1) = (t0 + rect.width as i64, h0 + rect.depth as i64);
    if !inside_land(&land, &[[t0, h0], [t1, h0], [t1, h1], [t0, h1]]) {
        return Err(format!("the rectangle {rect:?} leaves the plot"));
    }
    let l2 = len2(rect.dir);
    let (w2, d2) = (i128::from(need.width).pow(2), i128::from(need.depth).pow(2));
    if rect.width * rect.width < w2 * l2 || rect.depth * rect.depth < d2 * l2 {
        return Err(format!("the need is larger than the rectangle {rect:?}"));
    }
    let mut check = SiteCheck::default();
    let exact_origin = need_reading(&saved, &rect, need, [0, 0]);
    let origin_error = [0, 1].map(|c| (pose.origin[c] as f64 - exact_origin[c]).abs());
    // The pose rounds the centre and the offset to the millimetre each, so 1 mm is reached
    // exactly when both stand at a half (an odd need width on an axis-aligned frame); the
    // reading in `f64` at world scale adds about 1e-10 mm to it.
    if origin_error.iter().any(|&e| e > 1.0 + 1e-6) {
        return Err(format!("the origin {pose:?} is off {origin_error:?} mm"));
    }
    check.origin_mm = origin_error[0].hypot(origin_error[1]);
    let engine = pose.to_engine();
    let game_origin = game_reading(&engine, need, [0, 0]);
    let corners = [
        [0, 0],
        [need.width, 0],
        [need.width, need.depth],
        [0, need.depth],
    ];
    let lot = corners.map(|c| local_of(need, c));
    for &local in lot.iter().chain(points) {
        let game = game_reading(&engine, need, local);
        let exact = need_reading(&saved, &rect, need, local);
        let read = [
            f64::from(game.x - game_origin.x) * 1000.0 - (exact[0] - exact_origin[0]),
            f64::from(game.y - game_origin.y) * 1000.0 - (exact[1] - exact_origin[1]),
        ];
        let reading = read[0].hypot(read[1]);
        if reading > 1.0 {
            return Err(format!("the point {local:?} is read {reading} mm apart"));
        }
        check.reading_mm = check.reading_mm.max(reading);
        let world = [
            (f64::from(game.x) * 1000.0).round() as i64 - plot.origin[0],
            (f64::from(game.y) * 1000.0).round() as i64 - plot.origin[1],
        ];
        let outside = outside_by(plot.polygon, world);
        if outside > 2.0 {
            return Err(format!(
                "the point {local:?} lies {outside} mm outside the plot"
            ));
        }
        check.outside_mm = check.outside_mm.max(outside);
    }
    Ok(check)
}

// Places `need` in `plot`, checks it and returns it.
pub(super) fn placed(plot: &Plot<'_>, need: &PlotNeed, points: &[[i64; 2]]) -> PlacedSite {
    let site = place_site(plot, need, &mut RectScratch::default()).expect("the need fits");
    if let Err(why) = check_site(plot, need, &site, points) {
        panic!("{why}");
    }
    site
}
