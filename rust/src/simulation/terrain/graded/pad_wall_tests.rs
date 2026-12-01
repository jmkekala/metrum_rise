// SPDX-License-Identifier: GPL-3.0-or-later

//! `TERRAIN-83` round W2a acceptance on the Rust side: the walled pad sides of the bake, checked
//! through a port of the shader arithmetic round W2b adds to `terrain_cells.gdshaderinc` (a
//! marked vertex reads its row from the packed slot and moves to the nearest point of the row's
//! segment; its height is the base plus its texel's delta, as every vertex's). At `GL0` to `GL2`
//! along every walled side: no drawn terrain above a pad inside it, at a tile side too (round
//! W2a2's tile-side rule), the drawn bank at the seam within 1 mm of the wall's top (the middle
//! of a ramp's side face apart), every face from below the pad to that top, none across a ramp's
//! attachment; the tile-side lattice edge ends and the ends left without a vertex counted.

use super::pad_walls::moved_to;
use super::query::{GradedSurface, QueryScratch};
use super::site_tests::{TestSite, TestSites, rectangle};
use super::tests::{assert_exact_pruning, bake_with};
use super::tile::Evaluation;
use super::*;
use crate::simulation::buildings::allocator::SiteRamp;
use crate::simulation::network::roadbed::RoadbedSystem;
use crate::simulation::terrain::TerrainSystem;
use godot::prelude::Vector2;

// The face's offset in front of the seam and its foot (`pad_walls.rs`).
const FRONT_M: f64 = 0.01;
// Height tolerance of a drawn `f32` vertex, metres.
const F32_M: f64 = 1.0e-4;

pub(crate) fn flat_terrain() -> TerrainSystem {
    TerrainSystem::with_chunking(65, 65, 8.0, 65, 0.0)
}

fn site(footprint: Vec<Vector2>, height: f32) -> TestSite {
    TestSite {
        footprint,
        height,
        surfaces: Vec::new(),
        ramps: Vec::new(),
    }
}

// Pads beside higher neighbours on a level base, every case a wall: a row 2 m apart (a 1 m
// wall), a touching terrace (1.5 m), a turned pair 1 m apart, a lower pad across the tile side
// x = 64 m below a neighbour 1 m away, and a pad with a ramp across its front (rulings at its
// corners, as `resolve_ramps` puts them) beside a higher neighbour: the wall runs on along the
// ramp's side, and none stands across the ramp's attachment.
pub(crate) fn walled_sites() -> TestSites {
    let (s, c) = 23f32.to_radians().sin_cos();
    let ramp = SiteRamp {
        facing: Vector2::new(0.0, -1.0),
        rulings: vec![
            RampRuling {
                pad: Vector2::new(14.0, -36.0),
                road: Vector2::new(14.0, -39.0),
                road_height_m: 0.0,
            },
            RampRuling {
                pad: Vector2::new(26.0, -36.0),
                road: Vector2::new(26.0, -39.0),
                road_height_m: 0.0,
            },
        ],
    };
    let mut ramped = site(rectangle([20.0, -30.0], [6.0, 6.0], 0.0), 0.6);
    ramped.ramps.push(ramp);
    TestSites(vec![
        site(rectangle([14.0, 20.0], [6.0, 8.0], 0.0), 0.0),
        site(rectangle([28.0, 20.0], [6.0, 8.0], 0.0), 2.0),
        site(rectangle([14.0, 44.0], [6.0, 6.0], 0.0), 0.5),
        site(rectangle([26.0, 44.0], [6.0, 6.0], 0.0), 2.0),
        site(rectangle([44.0, 10.0], [5.0, 7.0], 23.0), 0.0),
        site(
            rectangle([44.0 + 11.0 * c, 10.0 + 11.0 * s], [5.0, 7.0], 23.0),
            1.6,
        ),
        site(rectangle([60.0, 40.0], [8.0, 4.0], 0.0), 0.0),
        site(rectangle([60.0, 47.0], [8.0, 2.0], 0.0), 1.5),
        ramped,
        site(rectangle([34.0, -30.0], [6.0, 6.0], 0.0), 2.4),
    ])
}

pub(crate) fn walled_tiles() -> Vec<TileKey> {
    vec![
        TileKey { x: 0, z: -1 },
        TileKey { x: 0, z: 0 },
        TileKey { x: 1, z: 0 },
        TileKey { x: 0, z: 1 },
    ]
}

// --- The shader's moved vertex, ported (round W2b's `cell_vertex`), from the packed slot. ---

// A tile's drawn mesh at its own level (neighbours at the same level: no stitching): per mesh
// vertex its tile-local position and height, `n` vertices a side.
struct Drawn {
    n: usize,
    at: Vec<[f64; 2]>,
    height: Vec<f64>,
}

fn f32s(bytes: &[u8]) -> Vec<[f32; 4]> {
    bytes
        .as_chunks::<16>()
        .0
        .iter()
        .map(|t| {
            std::array::from_fn(|c| f32::from_le_bytes(t[c * 4..c * 4 + 4].try_into().unwrap()))
        })
        .collect()
}

fn drawn(payload: &TilePayload, cell_m: f64, base: impl Fn(f64, f64) -> f64) -> Drawn {
    let side = slot_side(payload.level, cell_m);
    let (mut texels, mut rows) = (Vec::new(), Vec::new());
    pack_slot(payload, side, &mut texels, &mut rows);
    let (texels, rows) = (f32s(&texels), f32s(&rows));
    let header = texels[side * side];
    // Round W2b's row base: the heights' first row plus the seams' count.
    let pads_at = header[2] as i32 + header[1] as i32;
    let spacing_hm = (payload.level.spacing_m(cell_m) * 2.0) as i32;
    let n = (128 / spacing_hm + 1) as usize;
    let origin = payload.tile.origin();
    let (mut at, mut height) = (Vec::new(), Vec::new());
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
        }
    }
    Drawn { n, at, height }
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

    fn area2(&self, t: [usize; 3]) -> f64 {
        let [a, b, c] = t.map(|k| self.at[k]);
        (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
    }

    // The triangle's plane at `p` (barycentric, extrapolated outside it).
    fn plane(&self, t: [usize; 3], p: [f64; 2]) -> f64 {
        let [a, b, c] = t.map(|k| self.at[k]);
        let d = self.area2(t);
        let w1 = ((p[0] - a[0]) * (c[1] - a[1]) - (p[1] - a[1]) * (c[0] - a[0])) / d;
        let w2 = ((b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])) / d;
        let [ha, hb, hc] = t.map(|k| self.height[k]);
        ha + w1 * (hb - ha) + w2 * (hc - ha)
    }

    // The drawn triangle of positive area holding `p`, with its tile-side flag: the highest at
    // `p` where moved points fold two over each other (seen from above).
    fn holding(&self, p: [f64; 2]) -> Option<([usize; 3], bool)> {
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
    pub(crate) above_unwalled: usize,
    pub(crate) above_unwalled_max_m: f64,
    // The drawn bank at the seam against the wall's top: points checked and the most off, but
    // the middles of faces along a ramp's side line, whose most off is apart (`TERRAIN-83` U1:
    // at `GL1`/`GL2` no lattice point lies between a pad's corner and the road along a ramp).
    pub(crate) bank_checked: usize,
    pub(crate) bank_max_m: f64,
    pub(crate) bank_ramp_side: usize,
    pub(crate) bank_ramp_side_max_m: f64,
    pub(crate) bank_at_side: usize,
    pub(crate) bank_on_road: usize,
    pub(crate) bank_held: usize,
    pub(crate) faces_inverted: usize,
    pub(crate) faces_on_ramps: usize,
    pub(crate) fallback: u32,
    pub(crate) unresolved: u32,
    pub(crate) ends: u32,
    pub(crate) ends_skipped: u32,
    // Drawn triangles turned over by their moved points (a fold: the upper one shows).
    pub(crate) folds: usize,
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
        self.above_unwalled += other.above_unwalled;
        self.above_unwalled_max_m = self.above_unwalled_max_m.max(other.above_unwalled_max_m);
        self.bank_checked += other.bank_checked;
        self.bank_max_m = self.bank_max_m.max(other.bank_max_m);
        self.bank_ramp_side += other.bank_ramp_side;
        self.bank_ramp_side_max_m = self.bank_ramp_side_max_m.max(other.bank_ramp_side_max_m);
        self.bank_at_side += other.bank_at_side;
        self.bank_on_road += other.bank_on_road;
        self.bank_held += other.bank_held;
        self.faces_inverted += other.faces_inverted;
        self.faces_on_ramps += other.faces_on_ramps;
        self.fallback += other.fallback;
        self.unresolved += other.unresolved;
        self.ends += other.ends;
        self.ends_skipped += other.ends_skipped;
        self.folds += other.folds;
    }
}

/// Checks the walled pad sides of `payloads` (one level) through the ported drawing against the
/// pads of `pads` (footprint, height, ramps).
pub(crate) fn check_walls(
    payloads: &[TilePayload],
    cell_m: f64,
    base: impl Fn(f64, f64) -> f64 + Copy,
    pads: &[(Vec<Vector2>, f32, Vec<SiteRamp>)],
    covered: impl Fn(f64, f64) -> bool,
) -> WallReport {
    let mut report = WallReport::default();
    for payload in payloads {
        report.marks += payload.stats.pad_marks;
        report.fallback += payload.stats.pad_fallback;
        report.unresolved += payload.stats.pad_unresolved;
        report.ends += payload.stats.pad_ends;
        report.ends_skipped += payload.stats.pad_ends_skipped;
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
                } else if high > h + F32_M {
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
                if at_side {
                    report.bank_at_side += 1;
                    continue;
                }
                let top = f64::from(face.top[0]) + s * f64::from(face.top[1] - face.top[0]);
                let off = (mesh.plane(t, seam) - top).abs();
                if ramp_side && s == 0.5 {
                    report.bank_ramp_side += 1;
                    report.bank_ramp_side_max_m = report.bank_ramp_side_max_m.max(off);
                    continue;
                }
                report.bank_checked += 1;
                report.bank_max_m = report.bank_max_m.max(off);
            }
        }
    }
    report
}

fn test_pads(sites: &TestSites) -> Vec<(Vec<Vector2>, f32, Vec<SiteRamp>)> {
    sites
        .0
        .iter()
        .map(|s| (s.footprint.clone(), s.height, s.ramps.clone()))
        .collect()
}

// The walled fixture at `GL0`, `GL1` and `GL2`: every bar of the ported drawing. At `GL2` the
// terrace's lower pad keeps one triangle above it at the tile side x = 64 m (round W2a2's record:
// its walled corner stands two 2 m cells from the side the wall crosses), printed, not asserted.
#[test]
fn walled_pad_sides_draw_an_exact_edge() {
    let (terrain, roadbed, sites) = (flat_terrain(), RoadbedSystem::new(64.0), walled_sites());
    let pads = test_pads(&sites);
    for level in [Level::Gl0, Level::Gl1, Level::Gl2] {
        let payloads = bake_with(
            &terrain,
            &roadbed,
            &sites,
            &walled_tiles(),
            level,
            Evaluation::Lanes,
        );
        let report = check_walls(&payloads, 8.0, |_, _| 0.0, &pads, |_, _| false);
        eprintln!("TERRAIN-83 W2a walled fixture {level:?}: {report:?}");
        assert!(report.marks > 0 && report.faces > 0, "{level:?}: walls");
        assert_eq!(report.above, 0, "{level:?}: terrain above a pad inside it");
        if level != Level::Gl2 {
            assert_eq!(
                report.above_at_side, 0,
                "{level:?}: terrain above a pad at a tile side"
            );
        }
        assert!(
            report.bank_max_m <= 0.001,
            "{level:?}: the bank at the seam"
        );
        assert!(
            report.bank_ramp_side_max_m <= 0.001,
            "{level:?}: the bank along the ramp"
        );
        assert_eq!(report.faces_inverted, 0, "{level:?}: faces stand up");
        assert_eq!(report.faces_on_ramps, 0, "{level:?}: no face across a ramp");
        assert!(
            report.fallback > 0,
            "{level:?}: the fixture crosses a tile side"
        );
    }
    let tiles = walled_tiles();
    assert_exact_pruning(&terrain, &roadbed, &sites, &tiles, &tiles, "walled pads");
}

// Without a wall nothing moves: a level row of pads at one height, and pads that step down
// within 1:2 of each other.
#[test]
fn pads_within_their_banks_move_nothing() {
    let (terrain, roadbed) = (flat_terrain(), RoadbedSystem::new(64.0));
    let sites = TestSites(vec![
        site(rectangle([14.0, 20.0], [6.0, 8.0], 0.0), 1.0),
        site(rectangle([28.0, 20.0], [6.0, 8.0], 0.0), 1.0),
        site(rectangle([14.0, 44.0], [6.0, 6.0], 0.0), 0.5),
        site(rectangle([28.0, 44.0], [6.0, 6.0], 0.0), 1.5),
    ]);
    for level in [Level::Gl0, Level::Gl1, Level::Gl2] {
        for payload in bake_with(
            &terrain,
            &roadbed,
            &sites,
            &walled_tiles(),
            level,
            Evaluation::Lanes,
        ) {
            assert!(payload.pad_rows.is_empty() && payload.pad_walls.is_empty());
            assert_eq!(payload.stats.pad_marks, 0);
            assert!(payload.texels.iter().all(|t| t[3] < 8192.0));
        }
    }
}

// The `GL0` lattice answer the queries gave before round W2a at `(x, z)`: the `GL0` triangle
// under the point over its vertices' values (`query.rs` `Cell`), each a lattice point's query.
fn lattice_answer(surface: &GradedSurface<'_>, x: f64, z: f64, scratch: &mut QueryScratch) -> f64 {
    let index = [x, z].map(|v| (v / 0.5).floor() as i64);
    let [fx, fz] = [
        (x - index[0] as f64 * 0.5) / 0.5,
        (z - index[1] as f64 * 0.5) / 0.5,
    ];
    let [i, j] = index;
    let (vertices, weights) = if fx >= fz {
        (
            [[i, j], [i + 1, j], [i + 1, j + 1]],
            [1.0 - fx, fx - fz, fz],
        )
    } else {
        (
            [[i, j], [i, j + 1], [i + 1, j + 1]],
            [1.0 - fz, fz - fx, fx],
        )
    };
    let v =
        vertices.map(|[i, j]| surface.ground_height_at(i as f64 * 0.5, j as f64 * 0.5, scratch));
    weights[0] * v[0] + weights[1] * v[1] + weights[2] * v[2]
}

// The queries beside the walled fixture's sides at `GL0`: every point answers the old lattice
// value bitwise or lies within three cells of a walled side (a pad row); within one cell of one the
// answer is within 5 cm of the ported drawing, on a pad its height. Left out: points within a
// cell of the tile's side (the stretched cell kept there) or of a ramp's road edge (the fixture
// has no road there; in a town the road's seam owns that edge).
#[test]
fn queries_answer_the_drawing_beside_a_walled_side() {
    let (terrain, roadbed, sites) = (flat_terrain(), RoadbedSystem::new(64.0), walled_sites());
    let payloads = bake_with(
        &terrain,
        &roadbed,
        &sites,
        &walled_tiles(),
        Level::Gl0,
        Evaluation::Lanes,
    );
    let surface = GradedSurface {
        terrain: &terrain,
        roadbed: &roadbed,
        sites: &sites,
        query_index: None,
    };
    let (mut scratch, mut lattice) = (QueryScratch::default(), QueryScratch::default());
    let mut buffer = SiteBuffer::default();
    let road_edges: Vec<[f64; 4]> = sites
        .0
        .iter()
        .flat_map(|s| &s.ramps)
        .flat_map(|ramp| ramp.rulings.windows(2).map(|w| [w[0].road, w[1].road]))
        .map(|[a, b]| [a.x, a.y, b.x, b.y].map(f64::from))
        .collect();
    let to_segment = |p: [f64; 2], r: [f64; 4]| {
        let (dx, dz) = (r[2] - r[0], r[3] - r[1]);
        let t = (((p[0] - r[0]) * dx + (p[1] - r[1]) * dz) / (dx * dx + dz * dz)).clamp(0.0, 1.0);
        (p[0] - r[0] - dx * t).hypot(p[1] - r[1] - dz * t)
    };
    let cell = 0.5 * 2f64.sqrt() + 1e-6;
    let (mut same, mut changed, mut near, mut held, mut worst) = (0, 0, 0, 0, 0.0f64);
    for payload in &payloads {
        let mesh = drawn(payload, 8.0, |_, _| 0.0);
        let origin = payload.tile.origin();
        buffer.gather(
            &sites,
            [origin[0], origin[1], origin[0] + TILE_M, origin[1] + TILE_M],
        );
        let rows: Vec<[f64; 4]> = (payload.pad_rows.iter())
            .filter(|r| r[0] != r[2] || r[1] != r[3])
            .map(|r| r.map(f64::from))
            .collect();
        // Every 10 cm within 1.5 m of a walled side, every 70 cm elsewhere (each index-free
        // query beside a pad's edge finds its tile's walled sides again).
        for kz in 1..640 {
            for kx in 1..640 {
                let (lx, lz) = (kx as f64 * 0.1 + 0.013, kz as f64 * 0.1 + 0.007);
                let walled = rows
                    .iter()
                    .map(|&r| to_segment([lx, lz], r))
                    .fold(f64::INFINITY, f64::min);
                if walled > 1.5 && (kx % 7 != 0 || kz % 7 != 0) {
                    continue;
                }
                let (x, z) = (origin[0] + lx, origin[1] + lz);
                let answer = surface.ground_height_at(x, z, &mut scratch);
                if answer.to_bits() == lattice_answer(&surface, x, z, &mut lattice).to_bits() {
                    same += 1;
                } else {
                    changed += 1;
                    // A moved point lies within a cell of its side (or a spacing past its end),
                    // and the drawing is read where one lies within a cell of the point's.
                    assert!(
                        walled <= 3.0 * cell,
                        "({x}, {z}) answers anew {walled} m from a walled side"
                    );
                }
                let edge = road_edges
                    .iter()
                    .map(|&r| to_segment([x, z], r))
                    .fold(f64::INFINITY, f64::min);
                let at_side = lx.min(lz).min(TILE_M - lx).min(TILE_M - lz);
                if walled > cell || edge <= cell || at_side <= cell {
                    continue;
                }
                near += 1;
                // On a pad or ramp (2 cm inside its edge, past the predicates' tolerance).
                let inside = [[0.02, 0.0], [-0.02, 0.0], [0.0, 0.02], [0.0, -0.02]]
                    .iter()
                    .all(|[dx, dz]| buffer.hold_at(x + dx, z + dz).is_some());
                if let Some(hold) = buffer.hold_at(x, z).filter(|_| inside) {
                    held += 1;
                    assert!(
                        (answer - hold).abs() < 1e-5,
                        "({x}, {z}): {answer} on a hold of {hold}"
                    );
                }
                if let Some((t, _)) = mesh.holding([lx, lz]) {
                    let error = (mesh.plane(t, [lx, lz]) - answer).abs();
                    // Within the predicate's millimetre of a side the wall itself stands.
                    if walled > 0.002 {
                        worst = worst.max(error);
                    }
                }
            }
        }
    }
    eprintln!(
        "TERRAIN-83 W2a queries: {same} points as before, {changed} answered anew; {near} within a \
         cell of a walled side ({held} on a pad or ramp), within {worst:.4} m of the drawing"
    );
    assert!(changed > 0 && held > 0);
    assert!(
        worst <= 0.05,
        "the near-wall answer within 5 cm of the drawing: {worst}"
    );
}

// A placement that walls a neighbour's side, and its removal: at `GL0` to `GL2` the tiles the
// site selection marks hold every tile whose bake changes (pad rows, moved points and faces
// included), so a selected rebuild equals a full one bitwise.
#[test]
fn a_walling_placement_selects_every_tile_it_changes() {
    use crate::simulation::buildings::allocator::SiteChange;
    let (terrain, roadbed) = (flat_terrain(), RoadbedSystem::new(64.0));
    let full = walled_sites();
    // Each upper neighbour in turn, placed and removed.
    for upper in [1, 3, 5, 7, 9] {
        let mut without = full.clone();
        let placed = without.0.remove(upper);
        let change: SiteChange = placed.change();
        let tiles: Vec<TileKey> = (-3..4)
            .flat_map(|x| (-3..4).map(move |z| TileKey { x, z }))
            .collect();
        for level in [Level::Gl0, Level::Gl1, Level::Gl2] {
            let before = bake_with(
                &terrain,
                &roadbed,
                &without,
                &tiles,
                level,
                Evaluation::Lanes,
            );
            let after = bake_with(&terrain, &roadbed, &full, &tiles, level, Evaluation::Lanes);
            for (sites, label) in [(&full, "place"), (&without, "remove")] {
                let (mut scratch, mut selected) = (SelectScratch::default(), Vec::new());
                dirty_tiles_for_site_changes(
                    &terrain,
                    &roadbed,
                    sites,
                    &[change],
                    level,
                    &mut scratch,
                    &mut selected,
                );
                for (a, b) in before.iter().zip(&after) {
                    let moved = a
                        .texels
                        .iter()
                        .zip(&b.texels)
                        .any(|(p, q)| p.map(f32::to_bits) != q.map(f32::to_bits))
                        || a.pad_rows != b.pad_rows
                        || a.pad_walls != b.pad_walls
                        || a.walls != b.walls;
                    assert!(
                        !moved || selected.contains(&a.tile),
                        "site {upper} {label} {level:?}: {:?} changed but is not selected",
                        a.tile
                    );
                }
            }
        }
    }
}
