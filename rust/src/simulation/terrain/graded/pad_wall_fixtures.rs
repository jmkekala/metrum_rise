// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `pad_wall_tests` that other test modules use too.

use crate::simulation::buildings::allocator::SiteRamp;
use crate::simulation::network::roadbed::RoadbedSystem;
use crate::simulation::terrain::TerrainSystem;
use crate::simulation::terrain::graded::graded_sites::{SiteSource, ramp_holds};
use crate::simulation::terrain::graded::pad_walls::moved_to;
use crate::simulation::terrain::graded::residency::{pack_slot, slot_side};
use crate::simulation::terrain::graded::site_fixtures::{TestSite, TestSites};
use crate::simulation::terrain::graded::tile::{
    Level, TILE_M, TileKey, TilePayload, pad_wall_true_top,
};
use godot::prelude::Vector2;

// The face's offset in front of the seam and its foot (`pad_walls.rs`).
const FRONT_M: f64 = 0.01;

// Height tolerance of a drawn `f32` vertex, metres.
const F32_M: f64 = 1.0e-4;

pub(crate) fn flat_terrain() -> TerrainSystem {
    TerrainSystem::with_chunking(65, 65, 8.0, 65, 0.0)
}

pub(super) fn site(footprint: Vec<Vector2>, height: f32) -> TestSite {
    TestSite {
        footprint,
        height,
        surfaces: Vec::new(),
        ramps: Vec::new(),
    }
}

// A tile's drawn mesh at its own level (neighbours at the same level: no stitching): per mesh
// vertex its tile-local position and height, `n` vertices a side.
pub(crate) struct Drawn {
    pub(super) n: usize,
    at: Vec<[f64; 2]>,
    pub(super) height: Vec<f64>,
    // Whether the vertex moved (its texel carries a pad mark).
    pub(super) moved: Vec<bool>,
}

pub(super) fn f32s(bytes: &[u8]) -> Vec<[f32; 4]> {
    bytes
        .as_chunks::<16>()
        .0
        .iter()
        .map(|t| {
            std::array::from_fn(|c| f32::from_le_bytes(t[c * 4..c * 4 + 4].try_into().unwrap()))
        })
        .collect()
}

pub(super) fn drawn(payload: &TilePayload, cell_m: f64, base: impl Fn(f64, f64) -> f64) -> Drawn {
    let side = slot_side(payload.level, cell_m);
    let (mut texels, mut rows) = (Vec::new(), Vec::new());
    pack_slot(payload, side, &mut texels, &mut rows);
    let (texels, rows) = (f32s(&texels), f32s(&rows));
    let header = texels[side * side];
    // The shader's row base: the heights' first row plus the seams' count.
    let pads_at = header[2] as i32 + header[1] as i32;
    let spacing_hm = (payload.level.spacing_m(cell_m) * 2.0) as i32;
    let n = (128 / spacing_hm + 1) as usize;
    let origin = payload.tile.origin();
    let (mut at, mut height, mut moved) = (Vec::new(), Vec::new(), Vec::new());
    for kz in 0..n {
        for kx in 0..n {
            let p_hm = [kx as i32 * spacing_hm, kz as i32 * spacing_hm];
            let texel = texels[(kz + 1) * side + kx + 1];
            let mut p = p_hm.map(|v| v as f32 * 0.5);
            let mark = (texel[3] as i32 >> 13) - 1;
            if mark >= 0 {
                p = moved_to(rows[(pads_at + mark) as usize], p);
            }
            let world = [p_hm[0], p_hm[1]].map(|v| f64::from(v) * 0.5);
            let b = base(origin[0] + world[0], origin[1] + world[1]) as f32;
            at.push(p.map(f64::from));
            height.push(f64::from(b + texel[0]));
            moved.push(mark >= 0);
        }
    }
    Drawn {
        n,
        at,
        height,
        moved,
    }
}

impl Drawn {
    // Every triangle, as the mesh splits a cell along its `(i, j)`-`(i + 1, j + 1)` diagonal,
    // with whether a vertex lies on the tile's side.
    fn triangles(&self) -> impl Iterator<Item = ([usize; 3], bool)> + '_ {
        let n = self.n;
        (0..n - 1).flat_map(move |j| {
            (0..n - 1).flat_map(move |i| {
                let v = j * n + i;
                let edge = i == 0 || j == 0 || i + 1 == n - 1 || j + 1 == n - 1;
                [([v, v + 1, v + n + 1], edge), ([v, v + n, v + n + 1], edge)]
            })
        })
    }

    // Whether the triangle `t` lies in a cell with one of the tile's corners.
    fn in_corner_cell(&self, t: [usize; 3]) -> bool {
        let n = self.n;
        let i = t.iter().map(|&k| k % n).min().unwrap_or(0);
        let j = t.iter().map(|&k| k / n).min().unwrap_or(0);
        (i == 0 || i + 2 == n) && (j == 0 || j + 2 == n)
    }

    fn area2(&self, t: [usize; 3]) -> f64 {
        let [a, b, c] = t.map(|k| self.at[k]);
        (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
    }

    // The triangle's plane at `p` (barycentric, extrapolated outside it).
    pub(super) fn plane(&self, t: [usize; 3], p: [f64; 2]) -> f64 {
        let [a, b, c] = t.map(|k| self.at[k]);
        let d = self.area2(t);
        let w1 = ((p[0] - a[0]) * (c[1] - a[1]) - (p[1] - a[1]) * (c[0] - a[0])) / d;
        let w2 = ((b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])) / d;
        let [ha, hb, hc] = t.map(|k| self.height[k]);
        ha + w1 * (hb - ha) + w2 * (hc - ha)
    }

    // The drawn triangle of positive area holding `p`, with its tile-side flag: the highest at
    // `p` where moved points fold two over each other (seen from above).
    pub(super) fn holding(&self, p: [f64; 2]) -> Option<([usize; 3], bool)> {
        self.triangles()
            .filter(|&(t, _)| {
                let d = self.area2(t);
                if d.abs() < 1e-12 {
                    return false;
                }
                let [a, b, c] = t.map(|k| self.at[k]);
                let side = |u: [f64; 2], v: [f64; 2]| {
                    ((v[0] - u[0]) * (p[1] - u[1]) - (v[1] - u[1]) * (p[0] - u[0])) * d.signum()
                };
                side(a, b) >= 0.0 && side(b, c) >= 0.0 && side(c, a) >= 0.0
            })
            .max_by(|a, b| self.plane(a.0, p).total_cmp(&self.plane(b.0, p)))
    }
}

// The convex polygon `ring` (counter-clockwise) clipped by the half-plane left of `a -> b` moved
// `by` inwards.
fn clip_left(ring: &[[f64; 2]], a: [f64; 2], b: [f64; 2], by: f64) -> Vec<[f64; 2]> {
    let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
    let len = dx.hypot(dz);
    let f = |p: [f64; 2]| (dx * (p[1] - a[1]) - dz * (p[0] - a[0])) / len - by;
    let mut out = Vec::new();
    for k in 0..ring.len() {
        let (p, q) = (ring[k], ring[(k + 1) % ring.len()]);
        let (fp, fq) = (f(p), f(q));
        if fp >= 0.0 {
            out.push(p);
        }
        if (fp >= 0.0) != (fq >= 0.0) {
            let t = fp / (fp - fq);
            out.push([p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t]);
        }
    }
    out
}

fn ccw(points: &[Vector2]) -> Vec<[f64; 2]> {
    let mut ring: Vec<[f64; 2]> = points
        .iter()
        .map(|p| [f64::from(p.x), f64::from(p.y)])
        .collect();
    let area: f64 = (0..ring.len())
        .map(|i| {
            let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum();
    if area < 0.0 {
        ring.reverse();
    }
    ring
}

/// What the ported drawing shows along the walled sides of some tiles at one level.
#[derive(Debug, Default)]
pub(crate) struct WallReport {
    pub(crate) marks: u32,
    pub(crate) pad_rows: usize,
    pub(crate) faces: usize,
    // Drawn triangles standing above a pad inside it (1 mm in from its sides) nearer a walled
    // side than an unwalled one: not at a tile side, and at one; nearer an unwalled side
    // (today's stretched cell where the ground rises within 1:2); and the most each stands above.
    pub(crate) above: usize,
    pub(crate) above_max_m: f64,
    pub(crate) above_at_side: usize,
    pub(crate) above_at_side_max_m: f64,
    // Of those at a tile side, the triangles of a tile's corner cell (`TERRAIN-84`): one has all
    // three vertices on the tile's sides and the other shares its diagonal, so neither can change
    // while tile-side points stay; counted apart.
    pub(crate) above_fixed: usize,
    pub(crate) above_fixed_max_m: f64,
    pub(crate) above_unwalled: usize,
    pub(crate) above_unwalled_max_m: f64,
    // Of the walled ones (`above`, `above_at_side`, `above_fixed`), the area of the pad they stand
    // over (square metres, 1 mm in from its sides) and that area times the mean height of the
    // piece's corners over the pad (a rough volume, cubic metres; `TERRAIN-87`).
    pub(crate) above_m2: f64,
    pub(crate) above_m3: f64,
    // The drawn bank at the seam against the wall's top: points checked and the most off, but
    // the middles of faces along a ramp's side line, whose most off is apart (`TERRAIN-83` U1:
    // at `GL1`/`GL2` no lattice point lies between a pad's corner and the road along a ramp).
    pub(crate) bank_checked: usize,
    pub(crate) bank_max_m: f64,
    pub(crate) bank_ramp_side: usize,
    pub(crate) bank_ramp_side_max_m: f64,
    pub(crate) bank_at_side: usize,
    // The same in a cell beside a tile side (`TERRAIN-87`: a groove there was unseen), but in a
    // tile's corner cell (`TERRAIN-86`), apart: the most off each.
    pub(crate) bank_side_max_m: f64,
    pub(crate) bank_corner_max_m: f64,
    pub(crate) bank_on_road: usize,
    pub(crate) bank_held: usize,
    pub(crate) faces_inverted: usize,
    pub(crate) faces_on_ramps: usize,
    pub(crate) fallback: u32,
    pub(crate) unresolved: u32,
    pub(crate) ends: u32,
    pub(crate) ends_skipped: u32,
    pub(crate) ends_at_side: u32,
    pub(crate) strips: u32,
    // Drawn triangles turned over by their moved points (a fold: the upper one shows).
    pub(crate) folds: usize,
    // Drawn triangles standing in a tile side's plane (every vertex on one of its lines) with
    // area: the tile-side rule's vertical triangle beside a wall crossing the side, a thin grass
    // line across the wall from near (`TERRAIN-85`): a wall's step (two vertices at one place
    // more than 5 cm apart) above a pad holding its middle; how many, the largest (square
    // metres), and those of a tile's corner cell apart.
    pub(crate) slivers: usize,
    pub(crate) sliver_max_m2: f64,
    pub(crate) slivers_at_corner: usize,
    // The area of every sliver above a pad, those of a corner cell included (square metres).
    pub(crate) fins_m2: f64,
    // Those standing above no pad (beside the wall on the bank's side, under the bank).
    pub(crate) slivers_hidden: usize,
    // The grass mask's wall clearance ported (`grass_graded_mask.gdshader`, `TERRAIN-87`): the
    // area it clears farther than 0.35 m from every walled side's line (a pad row or a face),
    // where its distance estimate (one minus the moved-vertex weight over its gradient) reads a
    // triangle whose moved vertices do not all lie on one wall line as near a wall: square metres,
    // sampled on a 5 cm grid.
    pub(crate) bare_m2: f64,
    // Tile-side points moved to a crossing (`TERRAIN-85`).
    pub(crate) sides: u32,
    // At face middles (the ramp side faces' apart): the drawn bank and the face's top against the
    // true wall's top there, which may bend between the face's vertices; middles checked, the
    // most off, and the middles whose bank is off by more than 1 mm.
    pub(crate) true_checked: usize,
    pub(crate) true_bank_max_m: f64,
    pub(crate) true_face_max_m: f64,
    pub(crate) true_bank_over_mm: usize,
    pub(crate) true_ramp_side_max_m: f64,
    // Where the drawn bank stands furthest from the true wall's top at a face middle: world
    // `[x, z]` and how far, metres.
    pub(crate) true_bank_worst_at: [f64; 3],
    // Where each miss of a bar lies: the bar (`above`, `at_side`, `bank`), world `[x, z]` and how
    // far off, metres.
    pub(crate) misses: Vec<(&'static str, [f64; 3])>,
}

impl WallReport {
    /// Adds another set of tiles' report: counts summed, maxima kept.
    pub(crate) fn add(&mut self, other: &Self) {
        self.marks += other.marks;
        self.pad_rows += other.pad_rows;
        self.faces += other.faces;
        self.above += other.above;
        self.above_max_m = self.above_max_m.max(other.above_max_m);
        self.above_at_side += other.above_at_side;
        self.above_at_side_max_m = self.above_at_side_max_m.max(other.above_at_side_max_m);
        self.above_fixed += other.above_fixed;
        self.above_fixed_max_m = self.above_fixed_max_m.max(other.above_fixed_max_m);
        self.above_unwalled += other.above_unwalled;
        self.above_unwalled_max_m = self.above_unwalled_max_m.max(other.above_unwalled_max_m);
        self.above_m2 += other.above_m2;
        self.above_m3 += other.above_m3;
        self.bank_checked += other.bank_checked;
        self.bank_max_m = self.bank_max_m.max(other.bank_max_m);
        self.bank_ramp_side += other.bank_ramp_side;
        self.bank_ramp_side_max_m = self.bank_ramp_side_max_m.max(other.bank_ramp_side_max_m);
        self.bank_at_side += other.bank_at_side;
        self.bank_side_max_m = self.bank_side_max_m.max(other.bank_side_max_m);
        self.bank_corner_max_m = self.bank_corner_max_m.max(other.bank_corner_max_m);
        self.bank_on_road += other.bank_on_road;
        self.bank_held += other.bank_held;
        self.faces_inverted += other.faces_inverted;
        self.faces_on_ramps += other.faces_on_ramps;
        self.fallback += other.fallback;
        self.unresolved += other.unresolved;
        self.ends += other.ends;
        self.ends_skipped += other.ends_skipped;
        self.ends_at_side += other.ends_at_side;
        self.strips += other.strips;
        self.folds += other.folds;
        self.slivers += other.slivers;
        self.sliver_max_m2 = self.sliver_max_m2.max(other.sliver_max_m2);
        self.slivers_at_corner += other.slivers_at_corner;
        self.fins_m2 += other.fins_m2;
        self.slivers_hidden += other.slivers_hidden;
        self.bare_m2 += other.bare_m2;
        self.sides += other.sides;
        self.true_checked += other.true_checked;
        self.true_bank_max_m = self.true_bank_max_m.max(other.true_bank_max_m);
        self.true_face_max_m = self.true_face_max_m.max(other.true_face_max_m);
        self.true_bank_over_mm += other.true_bank_over_mm;
        self.true_ramp_side_max_m = self.true_ramp_side_max_m.max(other.true_ramp_side_max_m);
        if other.true_bank_worst_at[2] > self.true_bank_worst_at[2] {
            self.true_bank_worst_at = other.true_bank_worst_at;
        }
        self.misses.extend_from_slice(&other.misses);
    }
}

/// The limit on the drawn bank off the wall's top at the middle of a ramp's side face
/// (`TERRAIN-83` U1 (a), the user, 2026-12-01): at `GL1` and `GL2` no lattice point lies between
/// a pad's corner and the road along a ramp; 1 mm at `GL0` as everywhere else.
pub(crate) fn ramp_side_limit_m(level: Level) -> f64 {
    match level {
        Level::Gl1 => 0.3,
        Level::Gl2 => 0.6,
        _ => 0.001,
    }
}

/// The true wall's top of a bake of these inputs at a world point on a walled side (tile, level,
/// `x`, `z`): [`check_walls`]' reference at face middles.
pub(crate) fn true_tops<'a>(
    terrain: &'a TerrainSystem,
    roadbed: &'a RoadbedSystem,
    sites: &'a (impl SiteSource + ?Sized),
) -> impl Fn(TileKey, Level, f64, f64) -> Option<f64> + 'a {
    move |tile, level, x, z| pad_wall_true_top(terrain, roadbed, sites, (tile, level), (x, z))
}

/// Checks the walled pad sides of `payloads` (one level) through the ported drawing against the
/// pads of `pads` (footprint, height, ramps), and at face middles against the true wall's top
/// `true_top` gives.
pub(crate) fn check_walls(
    payloads: &[TilePayload],
    cell_m: f64,
    base: impl Fn(f64, f64) -> f64 + Copy,
    pads: &[(Vec<Vector2>, f32, Vec<SiteRamp>)],
    covered: impl Fn(f64, f64) -> bool,
    true_top: impl Fn(TileKey, Level, f64, f64) -> Option<f64>,
) -> WallReport {
    let mut report = WallReport::default();
    for payload in payloads {
        report.marks += payload.stats.pad_marks;
        report.fallback += payload.stats.pad_fallback;
        report.unresolved += payload.stats.pad_unresolved;
        report.ends += payload.stats.pad_ends;
        report.ends_skipped += payload.stats.pad_ends_skipped;
        report.ends_at_side += payload.stats.pad_ends_at_side;
        report.strips += payload.stats.pad_strips;
        report.sides += payload.stats.pad_sides;
        report.pad_rows += payload.pad_rows.len();
        if payload.pad_rows.is_empty() && payload.pad_walls.is_empty() {
            continue;
        }
        let mesh = drawn(payload, cell_m, base);
        // A lattice triangle below its cell's diagonal turns counter-clockwise (positive
        // `area2`), one above it clockwise.
        report.folds += mesh
            .triangles()
            .filter(|&(t, _)| {
                let below = t[1] == t[0] + 1;
                let area = mesh.area2(t);
                if below { area < -1e-9 } else { area > 1e-9 }
            })
            .count();
        // Triangles in a tile side's plane.
        for (t, _) in mesh.triangles() {
            let points = t.map(|k| mesh.at[k]);
            let on = |axis: usize, v: f64| points.iter().all(|p| (p[axis] - v).abs() < 1e-6);
            if !(on(0, 0.0) || on(0, TILE_M) || on(1, 0.0) || on(1, TILE_M)) {
                continue;
            }
            let [a, b, c] = [0, 1, 2].map(|k| [points[k][0], points[k][1], mesh.height[t[k]]]);
            let (u, v) = ([0, 1, 2].map(|i| b[i] - a[i]), [0, 1, 2].map(|i| c[i] - a[i]));
            let cross = [
                u[1] * v[2] - u[2] * v[1],
                u[2] * v[0] - u[0] * v[2],
                u[0] * v[1] - u[1] * v[0],
            ];
            let area = 0.5 * cross.iter().map(|x| x * x).sum::<f64>().sqrt();
            // A wall's step in the side's plane: two vertices at one place, more than a drawn
            // wall apart in height (`TERRAIN-82`'s 5 cm touch allowance draws none below). Other
            // triangles in the plane are the soft slope where a side steps less, as before.
            let step = [(a, b), (b, c), (c, a)].iter().any(|(p, q)| {
                (p[0] - q[0]).abs() < 1e-6 && (p[1] - q[1]).abs() < 1e-6 && (p[2] - q[2]).abs() > 0.05
            });
            if area <= 1e-4 || !step {
                continue;
            }
            // Standing above a pad holding its middle (a sliver beside the wall on the bank's side
            // lies under the bank, hidden).
            let o = payload.tile.origin();
            let mid = [0, 1].map(|i| o[i] + (a[i] + b[i] + c[i]) / 3.0);
            let top = a[2].max(b[2]).max(c[2]);
            let above = pads.iter().any(|(footprint, height, _)| {
                let ring = ccw(footprint);
                let inside = (0..ring.len()).fold(false, |inside, k| {
                    let (p, q) = (ring[k], ring[(k + 1) % ring.len()]);
                    let crosses = (p[1] > mid[1]) != (q[1] > mid[1])
                        && mid[0] < p[0] + (q[0] - p[0]) * (mid[1] - p[1]) / (q[1] - p[1]);
                    inside != crosses
                });
                inside && top > f64::from(*height) + 0.05
            });
            if above {
                report.fins_m2 += area;
            }
            if !above {
                report.slivers_hidden += 1;
            } else if mesh.in_corner_cell(t) {
                report.slivers_at_corner += 1;
            } else {
                report.slivers += 1;
                report.sliver_max_m2 = report.sliver_max_m2.max(area);
                report.misses.push(("sliver", [mid[0], mid[1], area]));
                if std::env::var_os("T85_DBG").is_some() {
                    let ij = t.map(|k| (k % mesh.n, k / mesh.n));
                    eprintln!("T85 sliver {:?} {:?} {ij:?} {a:?} {b:?} {c:?}", payload.tile, payload.level);
                }
            }
        }
        let origin = payload.tile.origin();
        let local = |p: [f64; 2]| [p[0] - origin[0], p[1] - origin[1]];
        // No drawn terrain above a pad inside it along its walled sides (those a pad row
        // holds): a point standing above it nearer an unwalled side is today's stretched cell
        // where the ground rises within 1:2, counted apart.
        let rows: Vec<[f64; 4]> = (payload.pad_rows.iter())
            .filter(|r| r[0] != r[2] || r[1] != r[3])
            .map(|r| r.map(f64::from))
            .collect();
        let to_segment = |p: [f64; 2], a: [f64; 2], b: [f64; 2]| {
            let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
            let t =
                (((p[0] - a[0]) * dx + (p[1] - a[1]) * dz) / (dx * dx + dz * dz)).clamp(0.0, 1.0);
            (p[0] - a[0] - dx * t).hypot(p[1] - a[1] - dz * t)
        };
        // Each face's seam ends (tile-local): the face stands `FRONT_M` in front of the seam, on
        // its left.
        let face_seams: Vec<[[f64; 2]; 2]> = (payload.pad_walls.iter())
            .map(|face| {
                let (a, b) = (face.a.map(f64::from), face.b.map(f64::from));
                let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
                let len = dx.hypot(dz);
                let back = |p: [f64; 2]| [p[0] + FRONT_M * dz / len, p[1] - FRONT_M * dx / len];
                [back(a), back(b)]
            })
            .collect();
        report.bare_m2 += bare_beyond_walls(&mesh, &rows, &face_seams);
        for (footprint, height, _) in pads {
            let ring: Vec<[f64; 2]> = ccw(footprint).into_iter().map(local).collect();
            // Each side's distance from a point, and whether it is walled in the tile: a pad row
            // holds it, or a face stands along it (a side whose moved points all went to
            // corners names no row).
            let sides: Vec<([f64; 2], [f64; 2], bool)> = (0..ring.len())
                .map(|k| {
                    let (a, b) = (ring[k], ring[(k + 1) % ring.len()]);
                    let walled = rows.iter().any(|r| {
                        let same =
                            |p: [f64; 2], q: [f64; 2]| (p[0] - q[0]).hypot(p[1] - q[1]) < 1e-3;
                        (same(a, [r[0], r[1]]) && same(b, [r[2], r[3]]))
                            || (same(b, [r[0], r[1]]) && same(a, [r[2], r[3]]))
                    }) || (face_seams.iter())
                        .any(|ends| ends.iter().all(|&p| to_segment(p, a, b) < 1e-3));
                    (a, b, walled)
                })
                .collect();
            if !sides.iter().any(|side| side.2) {
                continue;
            }
            let mut inset = ring.clone();
            for k in 0..ring.len() {
                inset = clip_left(&inset, ring[k], ring[(k + 1) % ring.len()], 0.001);
            }
            let h = f64::from(*height);
            for (t, at_side) in mesh.triangles() {
                if mesh.area2(t).abs() < 1e-9 {
                    continue;
                }
                let mut piece = inset.clone();
                let [a, b, c] = t.map(|k| mesh.at[k]);
                let turn = if mesh.area2(t) > 0.0 {
                    [a, b, c]
                } else {
                    [a, c, b]
                };
                for k in 0..3 {
                    if piece.is_empty() {
                        break;
                    }
                    piece = clip_left(&piece, turn[k], turn[(k + 1) % 3], 0.0);
                }
                let Some((high, at)) = piece
                    .iter()
                    .map(|&p| (mesh.plane(t, p), p))
                    .max_by(|a, b| a.0.total_cmp(&b.0))
                else {
                    continue;
                };
                let nearest = |walled: bool| {
                    (sides.iter().filter(|side| side.2 == walled))
                        .map(|&(a, b, _)| to_segment(at, a, b))
                        .fold(f64::INFINITY, f64::min)
                };
                if high > h + F32_M && nearest(false) < nearest(true) {
                    report.above_unwalled += 1;
                    report.above_unwalled_max_m = report.above_unwalled_max_m.max(high - h);
                    continue;
                }
                if high > h + F32_M {
                    let area = 0.5
                        * (0..piece.len())
                            .map(|k| {
                                let (p, q) = (piece[k], piece[(k + 1) % piece.len()]);
                                p[0] * q[1] - q[0] * p[1]
                            })
                            .sum::<f64>()
                            .abs();
                    let mean = (piece.iter()).map(|&p| mesh.plane(t, p) - h).sum::<f64>()
                        / piece.len() as f64;
                    report.above_m2 += area;
                    report.above_m3 += area * mean;
                }
                if high > h + F32_M && mesh.in_corner_cell(t) {
                    report.above_fixed += 1;
                    report.above_fixed_max_m = report.above_fixed_max_m.max(high - h);
                    let place = [origin[0] + at[0], origin[1] + at[1], high - h];
                    report.misses.push(("fixed", place));
                } else if high > h + F32_M {
                    let bar = if at_side { "at_side" } else { "above" };
                    let place = [origin[0] + at[0], origin[1] + at[1], high - h];
                    report.misses.push((bar, place));
                    if at_side {
                        report.above_at_side += 1;
                        report.above_at_side_max_m = report.above_at_side_max_m.max(high - h);
                    } else {
                        report.above += 1;
                        report.above_max_m = report.above_max_m.max(high - h);
                    }
                }
            }
        }
        for face in &payload.pad_walls {
            report.faces += 1;
            let (a, b) = (face.a.map(f64::from), face.b.map(f64::from));
            let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
            let len = dx.hypot(dz);
            if face.bottom[0] >= face.top[0] || face.bottom[1] >= face.top[1] {
                report.faces_inverted += 1;
            }
            let (left, right) = ([-dz / len, dx / len], [dz / len, -dx / len]);
            let mid = [0.5 * (a[0] + b[0]), 0.5 * (a[1] + b[1])];
            let probe = [
                origin[0] + mid[0] + (FRONT_M + 0.01) * right[0],
                origin[1] + mid[1] + (FRONT_M + 0.01) * right[1],
            ];
            let ramped = pads.iter().any(|(footprint, _, ramps)| {
                let ring = ccw(footprint);
                let near = ring
                    .iter()
                    .any(|p| (p[0] - probe[0]).hypot(p[1] - probe[1]) < 30.0);
                near && ramps
                    .iter()
                    .any(|ramp| ramp_holds(ramp.facing, &ramp.rulings, probe[0], probe[1]))
                    && face.top[0].max(face.top[1]) > face.bottom[0].max(face.bottom[1]) + 0.1
            });
            report.faces_on_ramps += usize::from(ramped);
            // A face along a ramp's side line: both its seam ends within 1 mm of one (world).
            let on_seam = |f: [f64; 2]| {
                [
                    origin[0] + f[0] - FRONT_M * left[0],
                    origin[1] + f[1] - FRONT_M * left[1],
                ]
            };
            let ramp_side = (pads.iter().flat_map(|pad| &pad.2)).any(|ramp| {
                let ends = [ramp.rulings[0], ramp.rulings[ramp.rulings.len() - 1]];
                ends.iter().any(|ruling| {
                    let line = [ruling.pad, ruling.road].map(|p| [f64::from(p.x), f64::from(p.y)]);
                    [a, b]
                        .into_iter()
                        .all(|f| to_segment(on_seam(f), line[0], line[1]) < 0.001)
                })
            });
            for s in [0.0, 0.5, 1.0] {
                let f = [a[0] + dx * s, a[1] + dz * s];
                let seam = [f[0] - FRONT_M * left[0], f[1] - FRONT_M * left[1]];
                let outside = [seam[0] + 0.002 * right[0], seam[1] + 0.002 * right[1]];
                // Where a road covers the ground beside the wall, the road is drawn there; where a
                // ramp holds it (a ramp's side line a few millimetres off its pad's side), the
                // ramp.
                let (ox, oz) = (origin[0] + outside[0], origin[1] + outside[1]);
                if covered(ox, oz) {
                    report.bank_on_road += 1;
                    continue;
                }
                let held = (pads.iter().flat_map(|pad| &pad.2))
                    .any(|r| ramp_holds(r.facing, &r.rulings, ox, oz));
                if held {
                    report.bank_held += 1;
                    continue;
                }
                let Some((t, at_side)) = mesh.holding(outside) else {
                    continue;
                };
                let top = f64::from(face.top[0]) + s * f64::from(face.top[1] - face.top[0]);
                let bank = mesh.plane(t, seam);
                let off = (bank - top).abs();
                // Beside a tile side (`TERRAIN-87`): measured apart, a tile's corner cell
                // (`TERRAIN-86`) apart again.
                if at_side {
                    report.bank_at_side += 1;
                    if mesh.in_corner_cell(t) {
                        report.bank_corner_max_m = report.bank_corner_max_m.max(off);
                    } else {
                        report.bank_side_max_m = report.bank_side_max_m.max(off);
                        if off > 0.001 {
                            let place = [origin[0] + seam[0], origin[1] + seam[1], off];
                            report.misses.push(("bank_side", place));
                        }
                    }
                    continue;
                }
                let truth = (s == 0.5)
                    .then(|| {
                        true_top(
                            payload.tile,
                            payload.level,
                            origin[0] + seam[0],
                            origin[1] + seam[1],
                        )
                    })
                    .flatten();
                if let Some(truth) = truth {
                    if ramp_side {
                        report.true_ramp_side_max_m =
                            report.true_ramp_side_max_m.max((bank - truth).abs());
                    } else {
                        report.true_checked += 1;
                        if (bank - truth).abs() > report.true_bank_max_m {
                            let place = [origin[0] + seam[0], origin[1] + seam[1]];
                            report.true_bank_worst_at = [place[0], place[1], (bank - truth).abs()];
                        }
                        report.true_bank_max_m = report.true_bank_max_m.max((bank - truth).abs());
                        report.true_face_max_m = report.true_face_max_m.max((top - truth).abs());
                        report.true_bank_over_mm += usize::from((bank - truth).abs() > 0.001);
                    }
                }
                if ramp_side && s == 0.5 {
                    report.bank_ramp_side += 1;
                    report.bank_ramp_side_max_m = report.bank_ramp_side_max_m.max(off);
                    continue;
                }
                report.bank_checked += 1;
                report.bank_max_m = report.bank_max_m.max(off);
                if off > 0.001 {
                    let place = [origin[0] + seam[0], origin[1] + seam[1], off];
                    report.misses.push(("bank", place));
                }
            }
        }
    }
    report
}

// The grass mask's wall clearance on `mesh` (`grass_graded_mask.gdshader`): in a triangle with a
// moved vertex the weight `w` is 1 at moved vertices and 0 at the others, linear, and the mask
// clears where `w > 0` and `(1 - w) / |grad w| < 0.3 m`. The area so cleared farther than 0.35 m
// from every segment of `rows` and `faces` (tile-local), sampled every 5 cm.
fn bare_beyond_walls(mesh: &Drawn, rows: &[[f64; 4]], faces: &[[[f64; 2]; 2]]) -> f64 {
    const STEP: f64 = 0.05;
    let to_segment = |p: [f64; 2], a: [f64; 2], b: [f64; 2]| {
        let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
        let len2 = dx * dx + dz * dz;
        let t = if len2 > 0.0 {
            (((p[0] - a[0]) * dx + (p[1] - a[1]) * dz) / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (p[0] - a[0] - dx * t).hypot(p[1] - a[1] - dz * t)
    };
    let mut bare = 0.0;
    for (t, _) in mesh.triangles() {
        let d = mesh.area2(t);
        if !t.iter().any(|&k| mesh.moved[k]) || d.abs() < 1e-9 {
            continue;
        }
        let [a, b, c] = t.map(|k| mesh.at[k]);
        let [wa, wb, wc] = t.map(|k| f64::from(u8::from(mesh.moved[k])));
        // The weight's gradient in the plane.
        let grad = [
            ((wb - wa) * (c[1] - a[1]) - (wc - wa) * (b[1] - a[1])) / d,
            ((wc - wa) * (b[0] - a[0]) - (wb - wa) * (c[0] - a[0])) / d,
        ];
        let slope = grad[0].hypot(grad[1]).max(1e-6);
        let (lo, hi) = (
            [a[0].min(b[0]).min(c[0]), a[1].min(b[1]).min(c[1])],
            [a[0].max(b[0]).max(c[0]), a[1].max(b[1]).max(c[1])],
        );
        let mut z = (lo[1] / STEP).floor() * STEP + 0.5 * STEP;
        while z < hi[1] {
            let mut x = (lo[0] / STEP).floor() * STEP + 0.5 * STEP;
            while x < hi[0] {
                let p = [x, z];
                let w1 = ((p[0] - a[0]) * (c[1] - a[1]) - (p[1] - a[1]) * (c[0] - a[0])) / d;
                let w2 = ((b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])) / d;
                if w1 >= 0.0 && w2 >= 0.0 && w1 + w2 <= 1.0 {
                    let w = wa + w1 * (wb - wa) + w2 * (wc - wa);
                    let near = (rows.iter())
                        .map(|r| to_segment(p, [r[0], r[1]], [r[2], r[3]]))
                        .chain(faces.iter().map(|f| to_segment(p, f[0], f[1])))
                        .fold(f64::INFINITY, f64::min);
                    if w > 0.0 && (1.0 - w) < 0.3 * slope && near > 0.35 {
                        bare += STEP * STEP;
                    }
                }
                x += STEP;
            }
            z += STEP;
        }
    }
    bare
}

pub(super) fn test_pads(sites: &TestSites) -> Vec<(Vec<Vector2>, f32, Vec<SiteRamp>)> {
    sites
        .0
        .iter()
        .map(|s| (s.footprint.clone(), s.height, s.ramps.clone()))
        .collect()
}
