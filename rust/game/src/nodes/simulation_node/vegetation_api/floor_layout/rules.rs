// SPDX-License-Identifier: GPL-3.0-or-later

//! What grows at a point of the forest floor: the rules a chunk's layout asks of its reading
//! (`RENDER-151`). Every answer comes from the point's world place, so neighbouring chunks, and
//! the same chunk at another level, agree. The shaders hold some of the same rules
//! (`understory_share.gdshaderinc`, `water.gdshader`): change both.
//!
//! Places are single precision and the arithmetic between them double. Each rule is `O(1)` unless
//! it says otherwise.

use super::{Drawn, FloorSite, GROUND_STEP_M, Set};
use crate::nodes::simulation_node::vegetation_api::water_plant_window::WaterPlantGrid;
use godot::prelude::{Basis, Vector2, Vector2i, Vector3};

pub(super) const TILE_M: f32 = 12.0;
/// How far the ground's classes are warped, so that no border runs along its 8 m texels.
const BORDER_JITTER_M: f32 = 3.5;
/// The side of the tiles the terrain's graded levels draw.
const GRADED_TILE_M: f32 = 64.0;

/// The bank's share of the ground from the shore weight: its ragged edge, broad and fine, and the
/// weights where it begins and where it is whole.
const SHORE_STRETCH: f32 = 5.0;
const SHORE_WANDER: [f32; 2] = [0.24, 0.09];
const SHORE_RAMP: [f32; 2] = [0.20, 0.56];
/// Against a stone within this reach of the shore the bank's plants close up.
const SHORE_STONE_WEIGHT: f64 = 0.06;
const SHORE_STONE_REACH_M: f32 = 5.0;
const SHORE_STONE_SHARE: f64 = 0.85;
/// The lakeshore's tiles come in runs of equal length, one kind for a stretch of shore this long.
const SHORE_KINDS: usize = 3;
const SHORE_KIND_M: f32 = 42.0;
const SHORE_KIND_CUTS: [f32; 2] = [0.45, 0.66];

/// The stand's share over which the floor comes in, and how far its edge wanders.
const STAND_RAMP: [f32; 2] = [0.015, 0.07];
const WANDER_M: f32 = 4.5;
const WANDER: f64 = 0.018;
const ROCK_WANDER: f64 = 0.16;
const TILT_REACH_M: f32 = 1.5;

pub(super) const BED_STEP_M: f32 = 1.2;
const BED_JITTER: f32 = 0.4;
/// About how far a clump reaches from its middle.
const BED_CLUMP_M: f32 = 0.6;
/// The stand noise, metres a cell and weight: the broad one leaves channels between stands, the
/// fine one ragged edges; `BED_GRAIN` is each plant's own share. A bed holds a plant where its
/// density times its kind's `BED_FILL` passes them, so lilies keep to loose patches with open
/// water between while a full reed bed closes up.
const BED_NOISE_M: [f32; 2] = [9.0, 3.2];
const BED_NOISE_WEIGHTS: [f32; 2] = [0.62, 0.38];
const BED_CONTRAST: f64 = 1.5;
const BED_GRAIN: f64 = 0.3;
const BED_FILL: [f32; 2] = [0.98, 0.56];
/// Where the noise of these cells passes `BED_RUSH`, a lily patch is a club-rush stand instead,
/// and where it is under `BED_SEDGE` the reed belt is a sedge fringe.
const BED_RUSH_M: f32 = 26.0;
const BED_RUSH: f64 = 0.66;
const BED_SEDGE: f64 = 0.42;

const WATER_MIN_DEPTH_M: f64 = 0.05;
/// A rooted plant stands this far under the surface where the bed lies deeper.
const WATER_ROOT_M: f64 = 0.5;
/// How far above its level the game draws the water (`water.gdshader`'s constant of the name).
const WATER_SURFACE_LIFT_M: f64 = 0.05;
/// A pad floats this far over the drawn surface, except `SUNK_SHARE` of them, which lie `SUNK_M`
/// under it, as some leaves of a real lake do.
const FLOAT_M: f64 = 0.025;
const SUNK_SHARE: f64 = 0.06;
const SUNK_M: f64 = 0.04;

pub(super) fn lerp(from: f64, to: f64, share: f64) -> f64 {
    from + (to - from) * share
}

fn smoothstep(from: f64, to: f64, x: f64) -> f64 {
    let s = ((x - from) / (to - from)).clamp(0.0, 1.0);
    s * s * (3.0 - 2.0 * s)
}

fn ramp(ends: [f32; 2], x: f64) -> f64 {
    smoothstep(ends[0].into(), ends[1].into(), x)
}

// The four values at a cell's corners (00, 10, 01, 11), mixed at `f`.
fn mix(corners: [f64; 4], f: Vector2) -> f64 {
    let [a, b, c, d] = corners;
    lerp(lerp(a, b, f.x.into()), lerp(c, d, f.x.into()), f.y.into())
}

fn smooth(f: Vector2) -> Vector2 {
    f * f * (Vector2::new(3.0, 3.0) - f * 2.0)
}

/// A whole number of its own for each pair, zero or above.
pub(super) fn hash(x: i64, z: i64) -> i64 {
    let h = x.wrapping_mul(73_856_093) ^ z.wrapping_mul(19_349_663);
    let h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    (h ^ (h >> 16)).wrapping_abs()
}

/// A hash's share, 0 to 1.
pub(super) fn unit(h: i64) -> f64 {
    (h % 10_007) as f64 / 10_007.0
}

// A point to the centimetre.
fn centimetres(p: Vector2) -> (i64, i64) {
    ((f64::from(p.x) * 100.0) as i64, (f64::from(p.y) * 100.0) as i64)
}

/// A point's own share, 0 to 1: a plant stands where it is under the cover there.
pub(super) fn random(p: Vector2) -> f64 {
    let (x, z) = centimetres(p);
    unit(hash(x, z))
}

/// `understory_wander` bit for bit: value noise on a [`WANDER_M`] lattice, -1 to 1.
pub(super) fn wander(p: Vector2) -> f64 {
    let hash = |x: i32, z: i32| {
        let mut h = (x as u32).wrapping_mul(0x27d4_eb2d) ^ (z as u32).wrapping_mul(0x1656_67b1);
        h ^= h >> 15;
        h = h.wrapping_mul(0x2c1b_3c6d);
        h ^= h >> 12;
        f64::from(h & 0xffff) / 65_535.0
    };
    let p = p / WANDER_M;
    let (x, z) = (p.x.floor() as i32, p.y.floor() as i32);
    let f = p - Vector2::new(x as f32, z as f32);
    let corners = [hash(x, z), hash(x + 1, z), hash(x, z + 1), hash(x + 1, z + 1)];
    mix(corners, smooth(f)) * 2.0 - 1.0
}

/// `understory_rock_share`: the exposed bedrock's share from the exposure and the wander.
pub(super) fn rock_share(exposure: f64, wander: f64) -> f64 {
    (exposure + ROCK_WANDER * 4.0 * exposure * (1.0 - exposure) * wander).clamp(0.0, 1.0)
}

// `understory_shore_share`: the bank's share of the ground from the shore weight at a point.
fn shore_share(p: Vector2, shore: f64) -> f64 {
    let edge = (f64::from(SHORE_WANDER[0]) * wander(p / SHORE_STRETCH)
        + f64::from(SHORE_WANDER[1]) * wander(p))
        * smoothstep(0.0, 0.15, shore)
        * (1.0 - smoothstep(0.8, 1.0, shore));
    ramp(SHORE_RAMP, shore + edge)
}

/// `water_plant_hash` bit for bit, 0 to 1.
pub(super) fn bed_hash(x: i32, z: i32) -> f64 {
    let mut h = (x as u32).wrapping_mul(1_664_525)
        ^ (z as u32).wrapping_mul(1_013_904_223).wrapping_add(0x9e37_79b9);
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb_352d);
    h ^= h >> 15;
    f64::from(h & 0xffff) / 65_535.0
}

fn bed_noise(p: Vector2) -> f64 {
    let (x, z) = (p.x.floor() as i32, p.y.floor() as i32);
    let f = p - p.floor();
    let at = |i, j| bed_hash(x + i, z + j);
    mix([at(0, 0), at(1, 0), at(0, 1), at(1, 1)], smooth(f))
}

/// The place of the bed lattice's `point`, moved by its hash.
pub(super) fn bed_place(point: Vector2i) -> Vector2 {
    let shift = Vector2::new(
        bed_hash(point.x, point.y) as f32,
        bed_hash(point.x + 7919, point.y) as f32,
    ) - Vector2::new(0.5, 0.5);
    (Vector2::new(point.x as f32, point.y as f32) + shift * 2.0 * BED_JITTER) * BED_STEP_M
}

/// What stands at a point of the beds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Bed {
    Reed = 1,
    Lily = 2,
    ClubRush = 3,
    Sedge = 4,
}

impl Bed {
    /// `water_plant_bed`: what the densities at the bed lattice's `point`, whose plant stands at
    /// `p`, let stand there; `None` for open water.
    pub(super) fn at(reed: f64, lily: f64, p: Vector2, point: Vector2i) -> Option<Self> {
        if reed + lily <= 0.0 {
            return None;
        }
        let grain = bed_hash(point.x, point.y + 7919);
        let stand = bed_noise(p / BED_NOISE_M[0]) * f64::from(BED_NOISE_WEIGHTS[0])
            + bed_noise(p / BED_NOISE_M[1] + Vector2::new(37.0, 37.0))
                * f64::from(BED_NOISE_WEIGHTS[1]);
        let bar = 0.5 + (stand - 0.5) * BED_CONTRAST + (grain - 0.5) * BED_GRAIN;
        let stock = bed_noise(p / BED_RUSH_M + Vector2::new(11.0, 11.0));
        if reed * f64::from(BED_FILL[0]) > bar {
            return Some(if stock < BED_SEDGE { Self::Sedge } else { Self::Reed });
        }
        if lily * f64::from(BED_FILL[1]) > bar {
            return Some(if stock > BED_RUSH { Self::ClubRush } else { Self::Lily });
        }
        None
    }
}

/// The shares of a hull's ground at `at`, pointing `along`, `half` its half sizes, that stand in
/// stems (x) and in floating pads (y), 0 to 1. `O(lattice points under it)`.
pub(crate) fn beds_under(
    grid: &WaterPlantGrid,
    at: Vector2,
    along: Vector2,
    half: Vector2,
) -> Vector2 {
    let across = Vector2::new(-along.y, along.x);
    let wide = half + Vector2::splat(BED_CLUMP_M);
    let reach = (wide.length() / BED_STEP_M).ceil() as i32;
    let middle = (at / BED_STEP_M).round();
    let (mut all, mut stems, mut pads) = (0, 0, 0);
    for j in -reach..=reach {
        for i in -reach..=reach {
            let point = Vector2i::new(middle.x as i32 + i, middle.y as i32 + j);
            let p = bed_place(point);
            let from = p - at;
            if from.dot(across).abs() > wide.x || from.dot(along).abs() > wide.y {
                continue;
            }
            all += 1;
            let [reed, lily] = grid.densities_at(p);
            match Bed::at(reed, lily, p, point) {
                Some(Bed::Lily) => pads += 1,
                Some(_) => stems += 1,
                None => {}
            }
        }
    }
    Vector2::new(stems as f32, pads as f32) / (all.max(1) as f32)
}

/// The set of tiles of `count` that stands at a 12 m tile's centre, from its hash `h`. The
/// lakeshore's come in runs: open sedge, willow and bog myrtle, stones.
pub(super) fn tile_index(set: Set, count: usize, h: i64, tile_centre: Vector2) -> usize {
    if set != Set::Lakeshore || !count.is_multiple_of(SHORE_KINDS) {
        return h as usize % count;
    }
    let noise = bed_noise(tile_centre / SHORE_KIND_M);
    let kind = SHORE_KIND_CUTS.iter().filter(|&&cut| noise >= f64::from(cut)).count();
    let run = count / SHORE_KINDS;
    kind * run + h as usize % run
}

/// The turn that brings up onto `normal`, as Godot's quaternion between two directions makes it.
pub(super) fn onto(normal: Vector3) -> Basis {
    let s = ((1.0 + normal.y) * 2.0).sqrt();
    let (x, z, w) = (normal.z / s, -normal.x / s, s * 0.5);
    Basis::from_rows(
        Vector3::new(1.0 - 2.0 * z * z, -2.0 * w * z, 2.0 * x * z),
        Vector3::new(2.0 * w * z, 1.0 - 2.0 * (x * x + z * z), -2.0 * w * x),
        Vector3::new(2.0 * x * z, 2.0 * w * x, 1.0 - 2.0 * x * x),
    )
}

/// A turn about the vertical.
pub(super) fn turned(angle: f64) -> Basis {
    let (sin, cos) = (angle as f32).sin_cos();
    Basis::from_rows(
        Vector3::new(cos, 0.0, sin),
        Vector3::new(0.0, 1.0, 0.0),
        Vector3::new(-sin, 0.0, cos),
    )
}

/// The ground's weights at a point: how much floor it holds, which share of that is dry heath,
/// and whether it is the lake's bank.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Weights {
    pub(super) floor: f32,
    pub(super) dry: f32,
    pub(super) bank: bool,
}

impl FloorSite<'_> {
    // The ground's classes about the warped `p`: the texel it lies in, its place there.
    fn classes_at(&self, p: Vector2) -> Option<impl Fn(usize) -> f64> {
        let blend = self.reading.blend.as_ref()?;
        let (x, z) = (f64::from(p.x), f64::from(p.y));
        let jitter = Vector2::new(
            (x * 0.31 + (z * 0.23).sin() * 2.0).sin() as f32,
            (z * 0.29 + (x * 0.19).sin() * 2.0).cos() as f32,
        );
        let (bounds, width, height) = blend.extent();
        let g = (p + jitter * BORDER_JITTER_M - Vector2::new(bounds.x, bounds.y))
            * (width as f32 / bounds.z)
            - Vector2::splat(0.5);
        let (i, j) = (g.x.floor(), g.y.floor());
        let f = g - Vector2::new(i, j);
        let texel = move |di: f32, dj: f32| {
            let i = ((i + di).max(0.0) as usize).min(width - 1);
            let j = ((j + dj).max(0.0) as usize).min(height - 1);
            blend.pixels()[j * width + i]
        };
        let corners = [texel(0.0, 0.0), texel(1.0, 0.0), texel(0.0, 1.0), texel(1.0, 1.0)];
        Some(move |channel: usize| mix(corners.map(|t| f64::from(t[channel])), f))
    }

    /// The weights at `p`, as the terrain's own floor colour reads them.
    pub(super) fn weights_at(&self, p: Vector2) -> Weights {
        let Some(class) = self.classes_at(p) else {
            return Weights::default();
        };
        let (forest, shore) = (class(0), class(2));
        let floor = || smoothstep(0.12, 0.88, forest / 255.0) as f32;
        if shore > 0.0 {
            let bank = shore_share(p, shore / 255.0);
            if bank > 0.0 {
                return Weights { floor: (bank as f32).max(floor()), dry: 0.0, bank: true };
            }
        }
        if forest <= 30.6 {
            return Weights::default();
        }
        Weights { floor: floor(), dry: (class(1) / forest) as f32, bank: false }
    }

    // Whether the shore lies within reach of a point.
    pub(super) fn near_shore(&self, p: Vector2) -> bool {
        let ways = [Vector2::ZERO, Vector2::RIGHT, Vector2::LEFT, Vector2::UP, Vector2::DOWN];
        ways.iter().any(|&way| {
            self.classes_at(p + way * SHORE_STONE_REACH_M)
                .is_some_and(|class| class(2) / 255.0 >= SHORE_STONE_WEIGHT)
        })
    }

    /// The set that grows at a point. Chosen apart from the density, so scattered plants survive
    /// on both sides of a border.
    pub(super) fn set_at(&self, p: Vector2) -> Option<Set> {
        let weights = self.weights_at(p);
        if weights.bank {
            return Some(Set::Lakeshore);
        }
        if weights.floor == 0.0 {
            return None;
        }
        let dry = weights.dry > 0.0
            && (weights.dry >= 1.0
                || random(p + Vector2::new(7919.0, 17.0)) < f64::from(weights.dry));
        Some(if dry { Set::DryHeath } else { Set::Mesic })
    }

    /// The floor's share of the soil at a point from the crowns over it. The lattice already
    /// closes the stone itself, so the soil in its joints keeps its full share and only the loose
    /// stones (`stone`) give way to the exposed rock about them.
    pub(super) fn floor_share(&self, p: Vector2, stone: bool) -> f64 {
        let (bounds, width, height) = self.reading.field.floor_extent();
        let (w, h) = (width as f64, height as f64);
        let g = Vector2::new(
            (f64::from(p.x - bounds.x) / f64::from(bounds.z) * w - 0.5) as f32,
            (f64::from(p.y - bounds.y) / f64::from(bounds.w) * h - 0.5) as f32,
        )
        .coord_max(Vector2::ZERO)
        .coord_min(Vector2::new((width - 1) as f32, (height - 1) as f32));
        let (i, j) = (g.x as usize, g.y as usize);
        let f = g - Vector2::new(i as f32, j as f32);
        let (i1, j1) = ((i + 1).min(width - 1), (j + 1).min(height - 1));
        let texels = self.reading.field_bytes.as_chunks::<4>().0;
        let corners = [(i, j), (i1, j), (i, j1), (i1, j1)].map(|(i, j)| texels[j * width + i]);
        let channel = |c: usize| mix(corners.map(|t| f64::from(t[c])), f) / 255.0;
        let (root, open, exposure) = (channel(1), channel(2), channel(3));
        let wander = wander(p);
        let soil = lerp(ramp(STAND_RAMP, root * root - WANDER * wander), 1.0, open);
        if stone {
            (1.0 - rock_share(exposure, wander)) * soil
        } else {
            // Heath stays in the sparse shade around exposed rock.
            soil.max(0.88 * smoothstep(0.035, 0.23, exposure))
        }
    }

    // The lattice cell a point lies in and its place there; the last cell holds the far edge.
    fn cell_at(&self, p: Vector2) -> (usize, usize, Vector2) {
        let last = (self.n() as f64 - 1.001) as f32;
        let g = ((p - self.origin) / self.step)
            .coord_max(Vector2::ZERO)
            .coord_min(Vector2::splat(last));
        let (i, j) = (g.x as usize, g.y as usize);
        (i, j, g - Vector2::new(i as f32, j as f32))
    }

    // The indices of a cell's corners (00, 10, 01, 11).
    fn corners(&self, i: usize, j: usize) -> [usize; 4] {
        let (k, n) = (j * self.n() + i, self.n());
        [k, k + 1, k + n, k + n + 1]
    }

    fn nearest(&self, i: usize, j: usize, f: Vector2) -> usize {
        let near = |cell: usize, f: f32| (cell as f32 + f).round() as usize;
        near(j, f.y) * self.n() + near(i, f.x)
    }

    /// Whether a corner of cell `i`, `j` is slab. A clump spans its cell: a root kept on the soil
    /// side still pushed leaves up through the lip beside it. The grass uses the same cells.
    pub(super) fn touches_slab(&self, i: usize, j: usize) -> bool {
        self.corners(i, j).iter().any(|&k| self.reading.lattice.open[k] == 2)
    }

    /// The ground's height at a point.
    pub(super) fn height_at(&self, p: Vector2) -> f64 {
        let (i, j, f) = self.cell_at(p);
        mix(self.corners(i, j).map(|k| f64::from(self.heights[k])), f)
    }

    // The ground from a cell's soil corners alone; `None` in a cell clear of stone.
    fn soil_height(&self, p: Vector2) -> Option<f64> {
        let (i, j, f) = self.cell_at(p);
        if !self.touches_slab(i, j) {
            return None;
        }
        let (fx, fz) = (f64::from(f.x), f64::from(f.y));
        let shares = [(1.0 - fx) * (1.0 - fz), fx * (1.0 - fz), (1.0 - fx) * fz, fx * fz];
        let (mut sum, mut total) = (0.0, 0.0);
        for (k, share) in self.corners(i, j).into_iter().zip(shares) {
            if self.reading.lattice.open[k] == 1 {
                sum += f64::from(self.heights[k]) * share;
                total += share;
            }
        }
        (total > 0.0).then(|| sum / total)
    }

    /// The height a bank plant roots at: against a stone the lattice slopes up its side, so there
    /// it stands on the soil's own points.
    pub(super) fn bank_height(&self, p: Vector2) -> f64 {
        let y = self.height_at(p);
        self.soil_height(p).map_or(y, |soil| y.min(soil))
    }

    /// The turn that brings up onto the ground's normal at a point.
    pub(super) fn tilt_at(&self, p: Vector2) -> Basis {
        let [x, z] = [Vector2::new(TILT_REACH_M, 0.0), Vector2::new(0.0, TILT_REACH_M)]
            .map(|way| (self.height_at(p + way) - self.height_at(p - way)) as f32);
        onto(Vector3::new(-x, 2.0 * TILT_REACH_M, -z).normalized())
    }

    /// The near cover at a point, 0 to 1. The nearest lattice point must be open ground, so
    /// plants keep off a road's edge; a loose stone may lie on slab.
    pub(super) fn cover_at(&self, p: Vector2, stone: bool) -> f64 {
        let (i, j, f) = self.cell_at(p);
        match self.reading.lattice.open[self.nearest(i, j, f)] {
            1 if !stone && self.touches_slab(i, j) => 0.0,
            1 => mix(self.corners(i, j).map(|k| f64::from(self.cover[k])), f) / 255.0,
            2 if stone => self.floor_share(p, true),
            _ => 0.0,
        }
    }

    /// The chance that a bank plant stands at a point: over the bank's cover it thins later than
    /// the soil under it, so single plants stand out among the grass, and it closes up against a
    /// stone, where the grass leaves the cell bare.
    pub(super) fn bank_share(&self, p: Vector2) -> f64 {
        let (i, j, f) = self.cell_at(p);
        if self.reading.lattice.open[self.nearest(i, j, f)] != 1 {
            return 0.0;
        }
        if self.touches_slab(i, j) {
            return if self.near_shore(p) { SHORE_STONE_SHARE } else { 0.0 };
        }
        if self.set_at(p) == Some(Set::Lakeshore) { self.cover_at(p, false).sqrt() } else { 0.0 }
    }

    /// The most open ground under a 12 m tile: 0 none, 1 soil, 2 only slab. `O(points)`.
    pub(super) fn tile_ground(&self, low: Vector2) -> u8 {
        let n = self.n();
        let first = ((low - self.origin) / GROUND_STEP_M).round();
        let span = (TILE_M / GROUND_STEP_M) as usize;
        let (i0, j0) = (first.x.max(0.0) as usize, first.y.max(0.0) as usize);
        let mut kind = 0;
        for j in j0..(j0 + span + 1).min(n) {
            for i in i0..(i0 + span + 1).min(n) {
                match self.reading.lattice.open[j * n + i] {
                    1 => return 1,
                    other => kind = kind.max(other),
                }
            }
        }
        kind
    }

    /// The height a water plant stands at: a floating one on the drawn surface, or a little under
    /// it, a rooted one on the bed or [`WATER_ROOT_M`] under the surface. `None` on land and in
    /// water too shallow.
    pub(super) fn water_height(&self, p: Vector2, floating: bool) -> Option<f64> {
        let last = (self.n() - 1) as f32;
        let g = ((p - self.origin) / self.step)
            .round()
            .coord_max(Vector2::ZERO)
            .coord_min(Vector2::splat(last));
        let k = g.y as usize * self.n() + g.x as usize;
        let lattice = &self.reading.lattice;
        if f64::from(lattice.water_depth[k]) < WATER_MIN_DEPTH_M {
            return None;
        }
        let level = f64::from(lattice.water_level[k]);
        Some(if floating {
            let (x, z) = centimetres(p);
            let sunk = unit(hash(x + 7919, z)) < SUNK_SHARE;
            level + WATER_SURFACE_LIFT_M + if sunk { -SUNK_M } else { FLOAT_M }
        } else {
            f64::from(self.heights[k]).max(level - WATER_ROOT_M)
        })
    }

    /// Puts the lattice on the ground as the terrain draws it. On ungraded ground the graded
    /// query answers the bilinear source over its cells, but the terrain draws triangles over
    /// cells of its patch's step, split on the diagonal its patch uses; in a twisted cell the two
    /// part by up to a quarter of the twist, enough to bury a hand-high carpet in one triangle
    /// and float it over the other. A tile its graded levels draw keeps the query's ground.
    /// `finest` takes the patches at single source cells instead of as drawn. `O(n^2)`.
    pub(super) fn drape(&mut self, drawn: &Drawn, finest: bool) {
        let base = &{ self.reading }.base;
        let whole_tile = ((GRADED_TILE_M / base.cell_m).round() as i32).max(1);
        let n = self.n();
        for j in 0..n {
            for i in 0..n {
                let at = self.origin + Vector2::new(i as f32, j as f32) * self.step;
                let from_edge = at + drawn.half;
                let key = (from_edge / drawn.span).floor();
                let Some(patch) = drawn.patch(Vector2i::new(key.x as i32, key.y as i32)) else {
                    continue;
                };
                let tile = (from_edge / GRADED_TILE_M).floor();
                let tile = Vector2i::new(tile.x as i32, tile.y as i32);
                if patch.cells && patch.graded.contains(&tile) {
                    continue;
                }
                let step = if finest { 1 } else { patch.step.clamp(1, whole_tile) };
                let g = from_edge / base.cell_m;
                if let (Some(fine), Some(drawn)) =
                    (base.bilinear(g), base.triangle(g, step, patch.cells))
                {
                    let height = &mut self.heights[j * n + i];
                    *height = (f64::from(*height) + drawn - fine) as f32;
                }
            }
        }
    }
}

impl super::super::FloorBase {
    // The corners (00, 10, 01, 11) of the `step`-sample cell around grid point `g` and its place
    // there; `None` where the cell leaves the samples. Cells of a step start on the world's grid,
    // whose index 0 is the world's edge, as a patch's drawn cells do.
    fn cell(&self, g: Vector2, step: i32) -> Option<([f64; 4], Vector2)> {
        let low = (g / step as f32).floor();
        let cell = Vector2i::new(low.x as i32 * step, low.y as i32 * step);
        let at = cell - self.first;
        if at.x < 0 || at.y < 0 || at.x + step >= self.size.x || at.y + step >= self.size.y {
            return None;
        }
        let height = |x: i32, z: i32| f64::from(self.heights[(z * self.size.x + x) as usize]);
        let corners = [
            height(at.x, at.y),
            height(at.x + step, at.y),
            height(at.x, at.y + step),
            height(at.x + step, at.y + step),
        ];
        Some((corners, (g - Vector2::new(cell.x as f32, cell.y as f32)) / step as f32))
    }

    // The source at `g`, bilinear over its samples.
    fn bilinear(&self, g: Vector2) -> Option<f64> {
        self.cell(g, 1).map(|(corners, f)| mix(corners, f))
    }

    // The source at `g` on the triangles over cells of `step` samples: split on the
    // (0, 0)-(1, 1) diagonal for graded cells, on (1, 0)-(0, 1) for a plane mesh.
    fn triangle(&self, g: Vector2, step: i32, cells: bool) -> Option<f64> {
        let ([a, b, c, d], f) = self.cell(g, step)?;
        let (x, z) = (f64::from(f.x), f64::from(f.y));
        Some(match cells {
            true if x >= z => a + x * (b - a) + z * (d - b),
            true => a + z * (c - a) + x * (d - c),
            false if x + z <= 1.0 => a + x * (b - a) + z * (c - a),
            false => d - (1.0 - x) * (d - c) - (1.0 - z) * (d - b),
        })
    }
}

#[cfg(test)]
mod tests;
