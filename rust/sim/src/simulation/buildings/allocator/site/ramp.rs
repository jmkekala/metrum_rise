// SPDX-License-Identifier: GPL-3.0-or-later

//! The ramp between a building site's pad and its street (`TERRAIN-78`, `docs/terrain.md`
//! "Sites, pads and paving"): in the lot's front tie-in strip, directly in front of the pad, the
//! ground runs on every line along the lot's facing direction straight from the pad's edge to the
//! road's outer edge. Lawn and paving alike.
//!
//! A site's ramps are a pure function of its footprint, its lot, its support height (a ruling
//! steeper than 1:2 ends none, `TERRAIN-82`) and the roadbed's grounded outer chains in front of
//! it, resolved by the node layer's two publication hooks and once at load, never saved. Each
//! ramp is a list of parallel rulings, broken at the pad's corners in the strip
//! and at the road chain's vertices (less those on a straight, evenly graded stretch, within
//! 0.5 mm), so between two rulings the pad's edge, the road's edge and its height are linear and
//! the terrain evaluates it in closed form.
//!
//! A drive or walk across a lawn setback (`BUILD-05`, a site surface marked `setback`) gets a ramp
//! of its own across the surface's extent, from the pad's front edge to the road, eased at both
//! ends ([`crate::simulation::terrain::graded::eased_fraction`]). Placement holds its steepest
//! grade within [`setback_ramp_cap`] ([`setback_support_band`]); a building whose street moved away
//! under a terrain stroke may take one up to 1:2 rather than hang over its street
//! ([`site_hangs`], `TERRAIN-94`).

use super::derive::lot_support_inset_m;
use super::model::{
    BuildingSiteSurfaceClient, BuildingSiteTerrainSnapshot, RampPart, SiteChange, SiteRamps,
    ramp_heights_m, site_surface_bounds,
};
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::buildings::allocator::geometry::MAX_FRONT_GAP_M;
use crate::simulation::network::roadbed::{PieceId, RoadbedSystem};
use crate::simulation::terrain::graded::{RampRuling, TIE_IN_SLOPE, eased_steepest_grade};
use godot::prelude::Vector2;
use rayon::prelude::*;

// How far behind the strip's inner line the pad may stop and still reach it: the pad's front
// edge lies on the line in the lot's frame, and its world corners are `f32`.
const PAD_REACH_M: f64 = 0.05;
// How far past the lot's front line a ruling looks for the road's edge: the widest front gap a
// curve leaves (`MAX_FRONT_GAP_M`) and slack for the corners' rounding.
const ROAD_REACH_M: f64 = MAX_FRONT_GAP_M as f64 + 0.5;
// A road edge this far behind the pad's edge still ends a ruling, which then has no length.
const BACK_SLACK_M: f64 = 0.01;
// Breakpoints closer than this merge: far above the `f32` rounding of the rulings' corners, so
// the terrain's rulings keep their order across.
const BREAK_MERGE_M: f64 = 0.01;
// How far a ruling's pad depth, road depth and road height may lie from the straight line
// between the rulings kept around it and still be dropped (round R1c, for review): far below
// the 1 cm line bar.
const LINEAR_M: f64 = 0.0005;

// How far a ruling's fall from the pad to the road may exceed 1:2 of its length (of at least
// the touch distance placement allows, `ROAD_TOUCH_M`) and still end a ramp (`TERRAIN-82`):
// above the `f32` rounding of the height placement solved, so every ruling of an accepted site
// stays.
const SLOPE_SLACK_M: f64 = 0.001;

// A ruling in the lot's frame: its position across, the pad's and the road's depth along the
// facing direction and the road edge's height.
type FrameRuling = (f64, f64, f64, f64);

/// How far a site's ramps can reach past the bounds of its footprint and surfaces: the front
/// strip (`BUILDING_SITE_LOT_TIE_IN_WIDTH_M`), the pad's reach and a ruling's search past the lot
/// line; a setback surface (`BUILD-05`) reaches within 0.25 m of the lot line, and its ramp no
/// farther past it. A road change outside this distance of those bounds cannot change its ramps.
pub const RAMP_SEARCH_REACH_M: f64 = 2.0 + PAD_REACH_M + ROAD_REACH_M + 0.5;

/// The steepest grade placement allows on a setback ramp (`BUILD-05`; round L1's recommendation
/// for freight, the user's choice pending): its eased profile's held middle grade
/// ([`eased_steepest_grade`]), so the ends' easing fits within it. 12 % and 15 % built the same
/// streets on the hillside fixture and the hill dump.
const SETBACK_RAMP_CAP: f64 = 0.12;

/// The steepest grade a setback ramp takes when the alternative is a building left hanging over
/// or under its street (`TERRAIN-94`): the 1:2 every other join of a site keeps.
pub(crate) const HANGING_RAMP_CAP: f64 = TIE_IN_SLOPE;

// How far a setback ramp reaches past its paving on either side (`BUILD-05`), metres, within
// the pad's extent: past the diagonal of a `GL0` lattice cell (0.5 m), so every cell under the
// paving has its corners on the ramp and the drawn paving keeps the ramp's shape; the lawn
// grades away from the shoulders' outer lines.
pub(crate) const SETBACK_SHOULDER_M: f64 = 0.75;

// A test's setback cap in place of `SETBACK_RAMP_CAP` (`f64` bits; 0 for none), for the
// measurements of the caps the user chooses from; infinity lifts it.
#[cfg(any(test, feature = "test-support"))]
pub static SETBACK_RAMP_CAP_OVERRIDE: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

/// The setback ramp cap in force ([`SETBACK_RAMP_CAP`]).
pub fn setback_ramp_cap() -> f64 {
    #[cfg(any(test, feature = "test-support"))]
    {
        let bits = SETBACK_RAMP_CAP_OVERRIDE.load(std::sync::atomic::Ordering::Relaxed);
        if bits != 0 {
            return f64::from_bits(bits);
        }
    }
    SETBACK_RAMP_CAP
}

/// Reused buffers of a ramp resolve.
#[derive(Default)]
pub(crate) struct RampScratch {
    pieces: Vec<PieceId>,
    // Road seams in the lot's frame: `[s, t, h]` at each end.
    seams: Vec<[[f64; 3]; 2]>,
    hull: Vec<[f64; 2]>,
    breaks: Vec<f64>,
    merged: Vec<f64>,
    rulings: Vec<Option<FrameRuling>>,
    // One run of consecutive rulings that meet a road edge, and the ones thinning keeps of it.
    run: Vec<FrameRuling>,
    kept: Vec<FrameRuling>,
    // The resolved ramps: each one's facing, range into `out_rulings` and easing.
    out: Vec<RampPart>,
    out_rulings: Vec<RampRuling>,
    // Keeps rulings steeper than 1:2, for the tests' bar that the rule dropped none.
    #[cfg(any(test, feature = "test-support"))]
    unruled: bool,
}

/// What a site's ramps are resolved from (`TERRAIN-78`): its support footprint, its lot, the
/// direction towards its street and, for a corner asset (`ZONE-15`), towards its side street,
/// and its surfaces, of which the setback ones (`BUILD-05`) have ramps of their own.
/// The allocator's clients and the road tool's site snapshots both carry them.
#[derive(Clone, Copy)]
pub struct RampInputs<'a> {
    /// World-space support footprint corners.
    pub(crate) footprint: &'a [Vector2],
    /// World-space lot corners.
    pub(crate) lot: &'a [Vector2; 4],
    /// Unit direction towards the street, zero for none.
    pub(crate) front_dir: Vector2,
    /// The pad's height: a ruling steeper than 1:2 ends no ramp (`TERRAIN-82`).
    pub(crate) support_height_m: f32,
    /// World-space site surfaces: each marked `setback` gets an eased ramp (`BUILD-05`).
    pub(crate) surfaces: &'a [BuildingSiteSurfaceClient],
}

// A lot's frame: the origin (the lot centre), the facing direction `f` and the tangent `(-fz,
// fx)` across, all in `f64`.
#[derive(Clone, Copy)]
struct Frame {
    origin: [f64; 2],
    f: [f64; 2],
}

impl Frame {
    fn local(self, p: [f64; 2]) -> [f64; 2] {
        let (dx, dz) = (p[0] - self.origin[0], p[1] - self.origin[1]);
        [-dx * self.f[1] + dz * self.f[0], dx * self.f[0] + dz * self.f[1]]
    }

    // The facing direction as the `f32` it was made from.
    fn facing(self) -> Vector2 {
        Vector2::new(self.f[0] as f32, self.f[1] as f32)
    }

    fn world(self, [s, t]: [f64; 2]) -> Vector2 {
        let [fx, fz] = self.f;
        Vector2::new(
            (self.origin[0] - s * fz + t * fx) as f32,
            (self.origin[1] + s * fx + t * fz) as f32,
        )
    }
}

fn f64v(p: Vector2) -> [f64; 2] {
    [f64::from(p.x), f64::from(p.y)]
}

/// The ramps of a site (`inputs`) against the grounded outer chains of `roadbed`
/// (`TERRAIN-78`): the front strip's ramps ([`resolve_strip`]), then each setback surface's
/// eased ramp (`BUILD-05`, `setback_rulings`). Allocation-free once `scratch` is warm unless the
/// set is not the usual single short ramp ([`SiteRamps::from_parts`]).
pub(crate) fn resolve_ramps(
    inputs: RampInputs,
    roadbed: &RoadbedSystem,
    scratch: &mut RampScratch,
) -> SiteRamps {
    scratch.out.clear();
    scratch.out_rulings.clear();
    resolve_strip(inputs, inputs.front_dir, roadbed, scratch);
    for surface in inputs.surfaces.iter().filter(|surface| surface.setback) {
        if let Some((frame, _)) = setback_rulings(inputs, &surface.vertices_world, roadbed, scratch)
        {
            emit_ruled_runs(frame, inputs.support_height_m, true, scratch);
        }
    }
    SiteRamps::from_parts(&scratch.out, &scratch.out_rulings)
}

/// The support heights a site's setback ramps allow (`BUILD-05`): on every ruling of each
/// setback surface's ramp across the paving itself (the rulings [`resolve_ramps`] would lay,
/// before thinning, less the shoulders, [`SETBACK_SHOULDER_M`]), the eased
/// profile's steepest grade ([`eased_steepest_grade`]) within `cap`, so
/// `|H - h| <= cap (L - e)` for its road edge height `h`, length `L` and ease `e`. Between two
/// rulings the fall and the length are linear, so the steepest grade over the ramp lies on a
/// ruling. A ruling that meets no road bounds nothing. `(low, high)`, unbounded without a
/// setback surface; empty (`low > high`) when no pad height keeps every ruling within the cap.
/// `inputs.support_height_m` is not read. `O(setback surfaces x resolve)`.
pub(crate) fn setback_support_band(
    inputs: RampInputs,
    roadbed: &RoadbedSystem,
    cap: f64,
    scratch: &mut RampScratch,
) -> (f64, f64) {
    let (mut low, mut high) = (f64::NEG_INFINITY, f64::INFINITY);
    for surface in inputs.surfaces.iter().filter(|surface| surface.setback) {
        let Some((_, [p0, p1])) =
            setback_rulings(inputs, &surface.vertices_world, roadbed, scratch)
        else {
            continue;
        };
        // The paving's rulings: its shoulders are lawn.
        let paving = scratch.rulings.iter().flatten();
        let on_paving = |r: &&FrameRuling| r.0 >= p0 - BREAK_MERGE_M && r.0 <= p1 + BREAK_MERGE_M;
        for &(_, pad, road, height) in paving.filter(on_paving) {
            let length = road.max(pad) - pad;
            // The fall a ruling of this length may take at the cap: `cap (L - e)`, by the
            // steepest-grade function's own arithmetic (its grade for a unit fall, inverted).
            let budget = if cap.is_finite() {
                cap / eased_steepest_grade(1.0, length)
            } else {
                f64::INFINITY
            };
            (low, high) = (low.max(height - budget), high.min(height + budget));
        }
    }
    (low, high)
}

/// [`setback_support_band`] of `site`'s setback surfaces at a placement pose (`BUILD-05`):
/// its lot centred at `center` facing `facing_dir`, its `lot` corners and support `footprint`,
/// its ramps' grade within `cap`.
/// Unbounded, with no allocation, for an asset without a setback surface; otherwise
/// `O(setback surfaces x resolve)` with one small allocation, at placement only.
pub(crate) fn placement_setback_band(
    site: &crate::simulation::buildings::allocator::site_source::Site<'_>,
    center: Vector2,
    facing_dir: Vector2,
    lot: &[Vector2; 4],
    footprint: &[Vector2],
    roadbed: &RoadbedSystem,
    cap: f64,
) -> (f32, f32) {
    if !site.surfaces.iter().any(|surface| surface.setback) {
        return (f32::NEG_INFINITY, f32::INFINITY);
    }
    use crate::simulation::buildings::allocator::entrance::building_local_xz_basis;
    let (basis_x, basis_z) =
        building_local_xz_basis(facing_dir, site.asset.manifest.building_frontage_forward());
    let surfaces: Vec<BuildingSiteSurfaceClient> = site
        .surfaces
        .iter()
        .filter(|surface| surface.setback)
        .map(|surface| BuildingSiteSurfaceClient {
            material: surface.material,
            setback: true,
            name: String::new(),
            vertices_world: surface
                .vertices
                .iter()
                .map(|&[x, z]| center + basis_x * x + basis_z * z)
                .collect(),
        })
        .collect();
    let inputs = RampInputs {
        footprint,
        lot,
        front_dir: facing_dir,
        support_height_m: 0.0,
        surfaces: &surfaces,
    };
    let (low, high) = setback_support_band(inputs, roadbed, cap, &mut RampScratch::default());
    (low as f32, high as f32)
}

/// The ramps of one strip of a site, the one towards `facing`, into `scratch.out`: across the
/// extent of the pad's part within [`PAD_REACH_M`] of the strip's inner line, the rulings
/// [`span_rulings`] lays, run into ramps by [`emit_ruled_runs`]. None without a direction or a
/// pad reaching the strip. A tunnel approach's seams (retained) end no ruling. `O(hull corners +
/// seams in the strip's box x breakpoints + breakpoints^2)` plus the roadbed's piece lookup.
fn resolve_strip(
    inputs: RampInputs,
    facing: Vector2,
    roadbed: &RoadbedSystem,
    scratch: &mut RampScratch,
) {
    if let Some(frame) = strip_rulings(inputs, facing, roadbed, scratch) {
        emit_ruled_runs(frame, inputs.support_height_m, false, scratch);
    }
}

// The rulings of [`resolve_strip`]'s ramps, into `scratch.rulings`, and their frame.
fn strip_rulings(
    inputs: RampInputs,
    facing: Vector2,
    roadbed: &RoadbedSystem,
    scratch: &mut RampScratch,
) -> Option<Frame> {
    if facing.length_squared() <= 1.0e-12 || inputs.footprint.len() < 3 {
        return None;
    }
    let frame = lot_frame(inputs, facing);
    let lot = inputs.lot.map(|p| frame.local(f64v(p)));
    let half_width = lot.iter().map(|p| p[0].abs()).fold(0.0, f64::max);
    let front = lot.iter().map(|p| p[1]).fold(f64::NEG_INFINITY, f64::max);
    let inset = f64::from(lot_support_inset_m(half_width as f32, front as f32));
    let cut = front - inset - PAD_REACH_M;
    let hull = &mut scratch.hull;
    hull.clear();
    hull.extend(inputs.footprint.iter().map(|&p| frame.local(f64v(p))));
    // The pad's extent across within the strip's reach: its corners there and its sides'
    // crossings of the cut line.
    let (mut s0, mut s1) = (f64::INFINITY, f64::NEG_INFINITY);
    let n = hull.len();
    for i in 0..n {
        let (a, b) = (hull[i], hull[(i + 1) % n]);
        if a[1] >= cut {
            (s0, s1) = (s0.min(a[0]), s1.max(a[0]));
        }
        if (a[1] >= cut) != (b[1] >= cut) {
            let s = a[0] + (b[0] - a[0]) * ((cut - a[1]) / (b[1] - a[1]));
            (s0, s1) = (s0.min(s), s1.max(s));
        }
    }
    let span = Span {
        frame,
        across: [s0, s1],
        depth: [cut, front + ROAD_REACH_M],
        inner: [f64::NAN; 2],
    };
    span_rulings(span, |p, _| p[1] >= cut, roadbed, scratch).then_some(frame)
}

// The lot's frame towards `facing` (unit length or not): origin at the lot's centre.
fn lot_frame(inputs: RampInputs, facing: Vector2) -> Frame {
    Frame {
        origin: f64v(inputs.lot.iter().copied().sum::<Vector2>() / inputs.lot.len() as f32),
        f: f64v(facing.normalized()),
    }
}

// The rulings of a setback surface's ramp (`BUILD-05`), into `scratch.rulings` with the pad's
// hull in `scratch.hull`: in the lot's frame towards its street, across the surface's extent
// grown by [`SETBACK_SHOULDER_M`] on each side, within the pad's, from the pad's front edge to
// the first road seam within [`ROAD_REACH_M`] of the lot's front line ([`span_rulings`]), with a
// ruling at each side of the paving. The frame and the paving's extent across, or `None`
// without a direction, a pad, an overlap across or a road seam in front, or where the pad
// reaches the front strip in front of the paving. `O(hull corners +
// surface corners + seams in its box x breakpoints)`.
fn setback_rulings(
    inputs: RampInputs,
    surface: &[Vector2],
    roadbed: &RoadbedSystem,
    scratch: &mut RampScratch,
) -> Option<(Frame, [f64; 2])> {
    if inputs.front_dir.length_squared() <= 1.0e-12 || inputs.footprint.len() < 3 {
        return None;
    }
    let frame = lot_frame(inputs, inputs.front_dir);
    let front = inputs
        .lot
        .iter()
        .map(|&p| frame.local(f64v(p))[1])
        .fold(f64::NEG_INFINITY, f64::max);
    let hull = &mut scratch.hull;
    hull.clear();
    hull.extend(inputs.footprint.iter().map(|&p| frame.local(f64v(p))));
    let extent = |points: &mut dyn Iterator<Item = [f64; 2]>| {
        points.fold([f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY], |e, p| {
            [e[0].min(p[0]), e[1].max(p[0]), e[2].min(p[1])]
        })
    };
    let pad = extent(&mut hull.iter().copied());
    let paving = extent(&mut surface.iter().map(|&p| frame.local(f64v(p))));
    // Where the pad reaches the front strip in front of the paving (a setback of 2 m or less) the
    // strip's straight ramp lays it, like any paving in front of a pad: no eased ramp, no cap.
    let half_width = inputs
        .lot
        .iter()
        .map(|&p| frame.local(f64v(p))[0].abs())
        .fold(0.0, f64::max);
    let cut = front - f64::from(lot_support_inset_m(half_width as f32, front as f32)) - PAD_REACH_M;
    let (a, b) = (paving[0].max(pad[0]), paving[1].min(pad[1]));
    let reaches = |s: f64| pad_edge(hull, s).is_some_and(|edge| edge >= cut);
    if reaches(a) || reaches(b) || hull.iter().any(|p| p[0] > a && p[0] < b && p[1] >= cut) {
        return None;
    }
    let span = Span {
        frame,
        across: [
            (paving[0] - SETBACK_SHOULDER_M).max(pad[0]),
            (paving[1] + SETBACK_SHOULDER_M).min(pad[1]),
        ],
        depth: [pad[2], front + ROAD_REACH_M],
        inner: [paving[0], paving[1]],
    };
    // The pad's corners on its front edge, where the edge bends under the ramp.
    let front_corner = |p: [f64; 2], hull: &[[f64; 2]]| {
        pad_edge(hull, p[0]).is_some_and(|edge| p[1] >= edge - BREAK_MERGE_M)
    };
    span_rulings(span, front_corner, roadbed, scratch).then_some((frame, [paving[0], paving[1]]))
}

/// A setback surface's ramp as `setback_rulings` lays it out before it reads the road
/// (`BUILD-05`), for the asset command-line tool's report and plan (`TOOLS-52`), in the lot's
/// frame: `s` across (the frontage turned a quarter, `(-f.z, f.x)`), `t` towards the street.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SetbackLayout {
    /// The paving's extent across.
    pub(crate) paving: [f64; 2],
    /// The ramp's extent across: the paving grown by the shoulders, within the pad's.
    pub(crate) ramp: [f64; 2],
    /// The pad's front edge under the paving, nearest and farthest from the street.
    pub(crate) pad_edge: [f64; 2],
    /// The lot's front line.
    pub(crate) front: f64,
    /// Where the pad reaches the front strip in front of the paving: the strip's straight ramp
    /// lays it, no eased ramp and no cap.
    pub(crate) strip: bool,
}

/// [`SetbackLayout`] of setback surface `surface` on a pad `footprint` of a lot of half extents
/// `lot_half` facing `front_dir`, all asset-local; `None` without a direction, a pad or an
/// overlap across, as `setback_rulings` has none. `O(hull corners + surface corners)`.
pub(crate) fn setback_layout(
    footprint: &[Vector2],
    lot_half: [f32; 2],
    front_dir: Vector2,
    surface: &[[f32; 2]],
) -> Option<SetbackLayout> {
    if front_dir.length_squared() <= 1.0e-12 || footprint.len() < 3 {
        return None;
    }
    let frame = Frame {
        origin: [0.0; 2],
        f: f64v(front_dir.normalized()),
    };
    let [hx, hz] = lot_half.map(f64::from);
    let lot = [[-hx, -hz], [hx, -hz], [hx, hz], [-hx, hz]].map(|p| frame.local(p));
    let front = lot.iter().map(|p| p[1]).fold(f64::NEG_INFINITY, f64::max);
    let half_width = lot.iter().map(|p| p[0].abs()).fold(0.0, f64::max);
    let hull: Vec<[f64; 2]> = footprint.iter().map(|&p| frame.local(f64v(p))).collect();
    let extent = |points: &mut dyn Iterator<Item = [f64; 2]>| {
        points.fold([f64::INFINITY, f64::NEG_INFINITY], |e, p| [e[0].min(p[0]), e[1].max(p[0])])
    };
    let pad = extent(&mut hull.iter().copied());
    let paving = extent(&mut surface.iter().map(|&[x, z]| frame.local([f64::from(x), f64::from(z)])));
    let (a, b) = (paving[0].max(pad[0]), paving[1].min(pad[1]));
    if a >= b {
        return None;
    }
    let cut = front - f64::from(lot_support_inset_m(half_width as f32, front as f32)) - PAD_REACH_M;
    let reaches = |s: f64| pad_edge(&hull, s).is_some_and(|edge| edge >= cut);
    let strip = reaches(a) || reaches(b) || hull.iter().any(|p| p[0] > a && p[0] < b && p[1] >= cut);
    let edges = [a, b]
        .into_iter()
        .chain(hull.iter().map(|p| p[0]).filter(|&s| s > a && s < b))
        .filter_map(|s| pad_edge(&hull, s));
    let pad_edge = edges.fold([f64::INFINITY, f64::NEG_INFINITY], |e, t| [e[0].min(t), e[1].max(t)]);
    Some(SetbackLayout {
        paving,
        ramp: [
            (paving[0] - SETBACK_SHOULDER_M).max(pad[0]),
            (paving[1] + SETBACK_SHOULDER_M).min(pad[1]),
        ],
        pad_edge,
        front,
        strip,
    })
}

// A part of a lot's frame to lay rulings across: the frame, the extent across `[s0, s1]`, the
// depths `[t0, reach]` the road seams are looked for between, and two more positions across to
// lay a ruling at where they lie within it (NaN for none).
#[derive(Clone, Copy)]
struct Span {
    frame: Frame,
    across: [f64; 2],
    depth: [f64; 2],
    inner: [f64; 2],
}

// The rulings of `span`, by ascending position across, into `scratch.rulings` (the pad's hull in
// the frame already in `scratch.hull`): one at each breakpoint (the ends, the hull's corners
// `corner` keeps and the road seams' ends between), from the pad's edge along the frame's facing
// to the first road seam it meets within the span's reach, at that seam's height; `None` where
// it meets no pad edge or road. Whether the span is wide enough and has road seams in front.
// `O(hull corners + seams in the span's box x breakpoints)` plus the roadbed's piece lookup.
fn span_rulings(
    span: Span,
    corner: impl Fn([f64; 2], &[[f64; 2]]) -> bool,
    roadbed: &RoadbedSystem,
    scratch: &mut RampScratch,
) -> bool {
    let Span {
        frame,
        across: [s0, s1],
        depth: [t0, reach],
        inner,
    } = span;
    if s1 - s0 < BREAK_MERGE_M {
        return false;
    }
    let RampScratch {
        pieces,
        seams,
        hull,
        breaks,
        merged,
        rulings,
        ..
    } = scratch;
    // The road seams in front of that part of the pad, in the lot's frame.
    let corners = [[s0, t0], [s1, t0], [s0, reach], [s1, reach]].map(|p| f64v(frame.world(p)));
    let rect = corners.iter().fold(
        [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ],
        |b, p| [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])],
    );
    let rect = [rect[0] - 0.01, rect[1] - 0.01, rect[2] + 0.01, rect[3] + 0.01];
    seams.clear();
    roadbed.for_each_grounded_seam_in_bounds(rect, pieces, |[a, b], retained| {
        if retained {
            return;
        }
        let [a, b] = [a, b].map(|p| {
            let [s, t] = frame.local([p.x, p.z]);
            [s, t, p.y]
        });
        if a[0].max(b[0]) >= s0 && a[0].min(b[0]) <= s1 {
            seams.push([a, b]);
        }
    });
    if seams.is_empty() {
        return false;
    }
    // Breakpoints: the ends, the pad's corners `corner` keeps and the seams' ends between them.
    breaks.clear();
    breaks.extend(hull.iter().filter(|&&p| corner(p, hull)).map(|p| p[0]));
    breaks.extend(seams.iter().flat_map(|[a, b]| [a[0], b[0]]));
    breaks.extend(inner);
    breaks.retain(|&s| s > s0 && s < s1);
    breaks.sort_unstable_by(f64::total_cmp);
    merged.clear();
    merged.push(s0);
    for &s in breaks.iter() {
        if s - merged[merged.len() - 1] >= BREAK_MERGE_M && s1 - s >= BREAK_MERGE_M {
            merged.push(s);
        }
    }
    merged.push(s1);
    rulings.clear();
    rulings.extend(merged.iter().map(|&s| {
        let pad = pad_edge(hull, s)?;
        let (road, height) = road_edge(seams, s, pad, reach)?;
        Some((s, pad, road.max(pad), height))
    }));
    true
}

// The ramps of `scratch.rulings` (in `frame`) into `scratch.out`: each run of consecutive
// rulings that meet a road edge within 1:2 of the pad's height `support` (`TERRAIN-82`: a
// steeper one breaks the run, its part of the strip falling back to the bank and the wall) is
// one ramp, thinned to the rulings that are not linear within [`LINEAR_M`] of their
// neighbours, `eased` for a setback ramp (`BUILD-05`). `O(rulings^2)`.
fn emit_ruled_runs(frame: Frame, support: f32, eased: bool, scratch: &mut RampScratch) {
    #[cfg(any(test, feature = "test-support"))]
    let unruled = scratch.unruled;
    #[cfg(not(any(test, feature = "test-support")))]
    let unruled = false;
    let RampScratch {
        rulings,
        run,
        kept,
        out,
        out_rulings,
        ..
    } = scratch;
    let within = |ruling: &FrameRuling| unruled || ruling_joins(ruling, support);
    run.clear();
    for ruling in rulings
        .iter()
        .map(|ruling| ruling.filter(within))
        .chain(std::iter::once(None))
    {
        match ruling {
            Some(ruling) => run.push(ruling),
            None => {
                if run.len() >= 2 {
                    thin_linear(run, kept);
                    let start = out_rulings.len();
                    out_rulings.extend(kept.iter().map(|&(s, pad, road, height)| RampRuling {
                        pad: frame.world([s, pad]),
                        road: frame.world([s, road]),
                        road_height_m: height as f32,
                    }));
                    out.push((frame.facing(), start, out_rulings.len(), eased));
                }
                run.clear();
            }
        }
    }
}

// Whether `ruling` joins a pad at height `support` to its road edge within 1:2 of its length
// (`TERRAIN-82`).
fn ruling_joins(&(_, pad, road, height): &FrameRuling, support: f32) -> bool {
    let budget = TIE_IN_SLOPE * (road - pad).max(super::grading::ROAD_TOUCH_M);
    (height - f64::from(support)).abs() <= budget + SLOPE_SLACK_M
}

/// Whether a site at its height hangs over or under its street (`TERRAIN-94`): somewhere across
/// its ramps, the front strip's or a setback drive's or walk's with its shoulders, nothing joins
/// the pad to `roadbed`'s road edge within 1:2 (`ruling_joins`). `None` when it does not hang,
/// `Some(true)` when it hung before the road moved as well. That the ramps it still holds from
/// then (`laid`) say: a road that follows the ground moves in height only, so a part with no
/// laid ramp was too steep already. No more work than one [`resolve_ramps`].
pub(crate) fn site_hangs(
    inputs: RampInputs,
    laid: &SiteRamps,
    roadbed: &RoadbedSystem,
    scratch: &mut RampScratch,
) -> Option<bool> {
    let (mut hangs, mut hung) = (false, false);
    let mut read = |frame: Frame, eased: bool, scratch: &RampScratch| {
        let across = |p: Vector2| frame.local(f64v(p))[0];
        // Each part of the pad's edge between two neighbouring rulings that meet a road.
        for part in scratch.rulings.windows(2) {
            let [Some(a), Some(b)] = part else { continue };
            hangs |= [a, b].into_iter().any(|r| !ruling_joins(r, inputs.support_height_m));
            let middle = 0.5 * (a.0 + b.0);
            hung |= !laid.iter().filter(|ramp| ramp.eased == eased).any(|ramp| {
                let ends = [ramp.rulings[0], ramp.rulings[ramp.rulings.len() - 1]];
                let [from, to] = ends.map(|ruling| across(ruling.pad));
                from.min(to) <= middle && middle <= from.max(to)
            });
        }
    };
    if let Some(frame) = strip_rulings(inputs, inputs.front_dir, roadbed, scratch) {
        read(frame, false, scratch);
    }
    for surface in inputs.surfaces.iter().filter(|surface| surface.setback) {
        if let Some((frame, _)) = setback_rulings(inputs, &surface.vertices_world, roadbed, scratch)
        {
            read(frame, true, scratch);
        }
    }
    hangs.then_some(hung)
}

// The rulings of `run` (at least two, by ascending position across) that its ramp needs, into
// `kept`: the ends, and each ruling that the straight line between the kept rulings around it
// does not reproduce within [`LINEAR_M`] in pad depth, road depth and height (a road chain's
// vertex on a straight, evenly graded edge adds nothing). Between two rulings the terrain
// evaluates the ramp linearly in all three, so a dropped ruling moves the surface by at most
// that much. Greedy from the first ruling, each dropped one checked against the line it ends
// on. `O(run^2)` at resolve, off the frame path; a run is a handful of rulings.
fn thin_linear(run: &[FrameRuling], kept: &mut Vec<FrameRuling>) {
    let fits = |a: FrameRuling, c: FrameRuling, b: FrameRuling| {
        let u = (b.0 - a.0) / (c.0 - a.0);
        let off = |p: f64, q: f64, at: f64| (p + u * (q - p) - at).abs();
        off(a.1, c.1, b.1) <= LINEAR_M
            && off(a.2, c.2, b.2) <= LINEAR_M
            && off(a.3, c.3, b.3) <= LINEAR_M
    };
    kept.clear();
    kept.push(run[0]);
    let mut anchor = 0;
    for next in 2..run.len() {
        if !(anchor + 1..next).all(|between| fits(run[anchor], run[next], run[between])) {
            anchor = next - 1;
            kept.push(run[anchor]);
        }
    }
    kept.push(run[run.len() - 1]);
}

// The pad's front edge on the line `s` across: the largest depth of the hull's sides there. A
// side along the facing direction is no front edge: it counts by its end nearer the street,
// where the front edge ends. Such a side is one whose ends are one position across, and the
// hull's corners are the frame's coordinates of `f32` world points, so two corners of a side the
// asset draws along its facing differ across by their rounding on any street off the axes
// (`TERRAIN-93`: the pad's extreme across was then the side's far corner, and a setback ramp's
// shoulder ruling, clamped to that extent, left from it, across the pad). One position across
// is what the breakpoints already hold it to be: within [`BREAK_MERGE_M`], under which
// `span_rulings` lays one ruling for both corners. Equal coordinates, as on the axes, read as
// before. `O(hull sides)`, unchanged.
fn pad_edge(hull: &[[f64; 2]], s: f64) -> Option<f64> {
    let n = hull.len();
    let mut best: Option<f64> = None;
    for i in 0..n {
        let (a, b) = (hull[i], hull[(i + 1) % n]);
        if s < a[0].min(b[0]) || s > a[0].max(b[0]) {
            continue;
        }
        let t = if (a[0] - b[0]).abs() < BREAK_MERGE_M {
            a[1].max(b[1])
        } else {
            a[1] + (b[1] - a[1]) * ((s - a[0]) / (b[0] - a[0]))
        };
        best = Some(best.map_or(t, |best| best.max(t)));
    }
    best
}

// The first road seam the line `s` meets from the pad's edge `pad` towards the street, within
// `reach`: its depth and height there. A seam along the line meets it nowhere but at its ends,
// which the neighbouring rulings take.
fn road_edge(seams: &[[[f64; 3]; 2]], s: f64, pad: f64, reach: f64) -> Option<(f64, f64)> {
    let mut best: Option<(f64, f64)> = None;
    for &[a, b] in seams {
        if a[0] == b[0] || s < a[0].min(b[0]) || s > a[0].max(b[0]) {
            continue;
        }
        let u = (s - a[0]) / (b[0] - a[0]);
        let t = a[1] + (b[1] - a[1]) * u;
        if t < pad - BACK_SLACK_M || t > reach || best.is_some_and(|(best, _)| best <= t) {
            continue;
        }
        best = Some((t, a[2] + (b[2] - a[2]) * u));
    }
    best
}

/// [`resolve_ramps`] of a client with its own buffers, for tests that build sites by hand.
#[cfg(test)]
pub(crate) fn resolve_ramps_of(
    site: &super::model::BuildingSiteClient,
    roadbed: &RoadbedSystem,
) -> SiteRamps {
    resolve_ramps(site.ramp_inputs(), roadbed, &mut RampScratch::default())
}

/// [`resolve_ramps`] keeping the rulings steeper than 1:2 (`TERRAIN-82`): equal to a site's
/// ramps when the rule dropped none of them.
#[cfg(any(test, feature = "test-support"))]
pub fn resolve_ramps_unruled(inputs: RampInputs, roadbed: &RoadbedSystem) -> SiteRamps {
    let mut scratch = RampScratch {
        unruled: true,
        ..Default::default()
    };
    resolve_ramps(inputs, roadbed, &mut scratch)
}

/// The ramps of the road tool's captured sites near a pose's changed pieces, resolved against
/// the pose's roadbed (`TERRAIN-78` round R2), where they differ from the captured ones: what
/// the allocator's road publication would install were the pose committed, so the preview's
/// tiles are the commit's ([`super::query::RampOverrides`]). With them, each such site's old and
/// new [`SiteChange`], for the pose's selection. Reused from pose to pose: no allocation once
/// warm but for a set that is not one short ramp.
#[derive(Default)]
pub struct PoseRamps {
    // By lot centre bits, sorted.
    ramps: Vec<([u32; 2], SiteRamps)>,
    changes: Vec<SiteChange>,
    // The captured sites near the pieces: lot centre bits, snapshot and site index.
    near: Vec<([u32; 2], u32, u32)>,
    scratch: RampScratch,
}

fn centre_key(centre: Vector2) -> [u32; 2] {
    [centre.x.to_bits(), centre.y.to_bits()]
}

impl PoseRamps {
    /// Resolves the ramps of every site of `snapshots` whose bounds lie within
    /// [`RAMP_SEARCH_REACH_M`] of one of `pieces` (a pose's changed pieces' bounds) against
    /// `roadbed`, the pose's, keeping those that differ from the captured ramps; a site captured
    /// by several snapshots once (by lot centre). The same sites' ramps the allocator's road
    /// publication resolves, by the same pure function, so a site it would change is among
    /// them. `O(captured sites x pieces + near sites x resolve)`.
    pub fn resolve(
        &mut self,
        snapshots: &[std::sync::Arc<BuildingSiteTerrainSnapshot>],
        pieces: &[[f64; 4]],
        roadbed: &RoadbedSystem,
    ) {
        self.ramps.clear();
        self.changes.clear();
        self.near.clear();
        if pieces.is_empty() {
            return;
        }
        for (index, snapshot) in snapshots.iter().enumerate() {
            for (site_index, site) in snapshot.sites.iter().enumerate() {
                let (a, b, c, d) =
                    site_surface_bounds(&site.footprint_world, &site.surfaces, &site.ramps);
                let near = pieces.iter().any(|piece| {
                    f64::from(a) <= piece[2] + RAMP_SEARCH_REACH_M
                        && f64::from(c) >= piece[0] - RAMP_SEARCH_REACH_M
                        && f64::from(b) <= piece[3] + RAMP_SEARCH_REACH_M
                        && f64::from(d) >= piece[1] - RAMP_SEARCH_REACH_M
                });
                if near {
                    self.near
                        .push((centre_key(site.lot_center), index as u32, site_index as u32));
                }
            }
        }
        self.near.sort_unstable();
        self.near.dedup_by_key(|(key, _, _)| *key);
        for &(key, index, site_index) in &self.near {
            let site = &snapshots[index as usize].sites[site_index as usize];
            let fresh = resolve_ramps(site.ramp_inputs(), roadbed, &mut self.scratch);
            if fresh == site.ramps {
                continue;
            }
            self.changes
                .extend(ramp_change(&site.ramps, site.support_height_m));
            self.changes
                .extend(ramp_change(&fresh, site.support_height_m));
            self.ramps.push((key, fresh));
        }
    }

    /// The old and new sides of each site whose ramps the pose changes, for its selection: the
    /// ramps' bounds alone, as the allocator's road publication records them.
    pub fn changes(&self) -> &[SiteChange] {
        &self.changes
    }
}

impl super::query::RampOverrides for PoseRamps {
    fn ramps_at(&self, centre: Vector2) -> Option<&SiteRamps> {
        if self.ramps.is_empty() {
            return None;
        }
        let key = centre_key(centre);
        self.ramps
            .binary_search_by(|(other, _)| other.cmp(&key))
            .ok()
            .map(|at| &self.ramps[at].1)
    }
}

// How far a ramp-only change's bounds lie outside its rulings' ends: above the `f32` rounding
// of the corners.
const RAMP_CHANGE_PAD_M: f32 = 0.01;

// One side of a change that moves only a site's ramps (`TERRAIN-78`, analysis F4): the bounds of
// the ramps alone, the support height and the ramps' road heights. The site's pad, lot and
// surfaces stand, so every seam and every sample such a change moves lies in a ramp, between the
// pad's height and the road's; the selection needs no more (the site's whole lot as the bounds
// selected a tile behind the house on the 30k commit city that the change cannot alter). `None`
// without a ramp. `O(rulings)`.
fn ramp_change(ramps: &SiteRamps, support_height_m: f32) -> Option<SiteChange> {
    let mut bounds = [
        f32::INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NEG_INFINITY,
    ];
    for ruling in ramps.iter().flat_map(|ramp| ramp.rulings) {
        for p in [ruling.pad, ruling.road] {
            bounds = [
                bounds[0].min(p.x),
                bounds[1].min(p.y),
                bounds[2].max(p.x),
                bounds[3].max(p.y),
            ];
        }
    }
    (bounds[0] <= bounds[2]).then(|| SiteChange {
        bounds: [
            bounds[0] - RAMP_CHANGE_PAD_M,
            bounds[1] - RAMP_CHANGE_PAD_M,
            bounds[2] + RAMP_CHANGE_PAD_M,
            bounds[3] + RAMP_CHANGE_PAD_M,
        ],
        support_height_m,
        ramp_heights_m: ramp_heights_m(ramps, support_height_m),
    })
}

impl BuildingAllocator {
    /// Resolves the ramps of the sites at `indices` (`TERRAIN-78`) in parallel and installs each
    /// that changed, recording the change for the graded terrain and the lot rows as old and new
    /// sides of the ramps alone ([`Self::record_site_ramp_change`], `ramp_change`). Returns how
    /// many changed. `O(sites x resolve)` over the pool, then `O(changed x (rulings + cells
    /// each meets))`.
    pub(crate) fn resolve_site_ramps(
        &mut self,
        indices: &mut Vec<usize>,
        roadbed: &RoadbedSystem,
    ) -> usize {
        indices.retain(|&idx| idx < self.building_sites.len());
        indices.sort_unstable();
        indices.dedup();
        if indices.is_empty() || self.building_sites.len() != self.buildings.len() {
            return 0;
        }
        let sites = &self.building_sites;
        let fresh: Vec<(usize, SiteRamps)> = crate::thread_pools::install(|| {
            indices
                .par_iter()
                .map_init(RampScratch::default, |scratch, &idx| {
                    (idx, resolve_ramps(sites[idx].ramp_inputs(), roadbed, scratch))
                })
                .filter(|(idx, ramps)| *ramps != sites[*idx].ramps)
                .collect()
        });
        let changed = fresh.len();
        for (idx, ramps) in fresh {
            let side = |allocator: &Self| {
                let site = &allocator.building_sites[idx];
                ramp_change(&site.ramps, site.support_height_m)
            };
            let old = side(self);
            self.set_site_ramps(idx, ramps);
            let new = side(self);
            self.record_site_ramp_change(old);
            self.record_site_ramp_change(new);
        }
        changed
    }

    /// Resolves the ramps of the sites whose changes were recorded since the last call
    /// ([`Self::record_building_site_change`]), installing and recording those that changed.
    /// After a road change met while the site clients were being rebuilt, every site.
    pub fn resolve_pending_site_ramps(&mut self, roadbed: &RoadbedSystem) -> usize {
        if self.building_sites.len() != self.buildings.len() {
            return 0;
        }
        if std::mem::take(&mut self.ramps_all_pending) {
            self.ramp_pending.clear();
            let mut indices = (0..self.building_sites.len()).collect();
            return self.resolve_site_ramps(&mut indices, roadbed);
        }
        let mut handles = std::mem::take(&mut self.ramp_pending);
        let mut indices: Vec<usize> = handles
            .iter()
            .filter_map(|&handle| self.building_handles.resolve(handle))
            .collect();
        handles.clear();
        self.ramp_pending = handles;
        self.resolve_site_ramps(&mut indices, roadbed)
    }

    /// Resolves the ramps of every site whose footprint bounds lie within
    /// [`RAMP_SEARCH_REACH_M`] of one of `rects` (a road change's pieces), through the 64 m site
    /// cells. `O(sites met x resolve)`, flat in city size. While the site clients are being
    /// rebuilt every site resolves at the next publication instead.
    pub fn resolve_site_ramps_near(
        &mut self,
        rects: impl Iterator<Item = [f64; 4]>,
        roadbed: &RoadbedSystem,
    ) -> usize {
        if self.building_sites.len() != self.buildings.len() {
            self.ramps_all_pending |= !self.buildings.is_empty();
            return 0;
        }
        let mut indices = Vec::new();
        for rect in rects {
            let grown = [
                rect[0] - RAMP_SEARCH_REACH_M,
                rect[1] - RAMP_SEARCH_REACH_M,
                rect[2] + RAMP_SEARCH_REACH_M,
                rect[3] + RAMP_SEARCH_REACH_M,
            ];
            let query = grown.map(|v| v as f32);
            self.site_cells.visit(query, |idx| indices.push(idx));
        }
        self.resolve_site_ramps(&mut indices, roadbed)
    }

    /// Resolves every site's ramps in parallel and installs them without recording changes:
    /// after a load, whose graded reset rebuilds every tile and the query index from the live
    /// sites. `O(sites x resolve / workers + sites x cells)`.
    pub fn resolve_all_site_ramps(&mut self, roadbed: &RoadbedSystem) {
        if self.building_sites.len() != self.buildings.len() {
            return;
        }
        let mut sites = std::mem::take(&mut self.building_sites);
        crate::thread_pools::install(|| {
            sites
                .par_iter_mut()
                .for_each_init(RampScratch::default, |scratch, site| {
                    site.ramps = resolve_ramps(site.ramp_inputs(), roadbed, scratch);
                })
        });
        self.building_sites = sites;
        self.ramp_pending.clear();
        self.ramps_all_pending = false;
        self.site_cells.rebuild(&self.building_sites);
        self.recompute_max_site_radius_m();
    }

    // Installs `ramps` on the site at `idx`, keeping the site cells and the radius maximum.
    fn set_site_ramps(&mut self, idx: usize, ramps: SiteRamps) {
        let previous = super::geometry::site_radius_m(&self.building_sites[idx]);
        self.site_cells.remove(idx, &self.building_sites[idx]);
        self.building_sites[idx].ramps = ramps;
        self.site_cells.insert(idx, &self.building_sites[idx]);
        let radius = super::geometry::site_radius_m(&self.building_sites[idx]);
        self.update_site_radius(Some(previous), Some(radius));
    }

    /// How the live site index (the 64 m site cells with each entry's bounds and heights, the
    /// radius maximum and its owner count) differs from a fresh rebuild from the site clients,
    /// or `None` when it is equal (`TERRAIN-78` rounds R1c and R4, the test build's check
    /// beside [`Self::stale_site_ramps`]): a mutator that indexes a client other than as it
    /// holds it leaves duplicate or stale cell entries and a wrong owner count, and stale
    /// heights would leave a site out of a graded query's first pass. `O(sites x cells each
    /// meets)`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn site_index_drift(&self) -> Option<String> {
        let mut fresh = super::cells::SiteCells::default();
        fresh.rebuild(&self.building_sites);
        let (live, fresh) = (self.site_cells.entries(), fresh.entries());
        let radius = self
            .building_sites
            .iter()
            .map(super::geometry::site_radius_m)
            .fold((0.0_f32, 0_usize), |(max, count), radius| {
                if radius > max {
                    (radius, 1)
                } else if radius == max {
                    (max, count + 1)
                } else {
                    (max, count)
                }
            });
        let live_radius = (self.max_site_radius_m, self.max_site_radius_count);
        (live != fresh || live_radius != radius).then(|| {
            let stale = live.iter().filter(|e| fresh.binary_search(e).is_err()).count();
            let missing = fresh.iter().filter(|e| live.binary_search(e).is_err()).count();
            format!(
                "cell entries live {} fresh {} (stale {stale}, missing {missing}); radius \
                 maximum and owners live {live_radius:?} fresh {radius:?}",
                live.len(),
                fresh.len()
            )
        })
    }

    /// The sites whose ramps differ from a fresh resolve against `roadbed`, by index: empty
    /// whenever every edit has been published (`TERRAIN-78`, the test build's check after each
    /// edit entry point). `O(sites x resolve / workers)`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn stale_site_ramps(&self, roadbed: &RoadbedSystem) -> Vec<usize> {
        if self.building_sites.len() != self.buildings.len() {
            return Vec::new();
        }
        crate::thread_pools::install(|| {
            (0..self.building_sites.len())
                .into_par_iter()
                .map_init(RampScratch::default, |scratch, idx| {
                    let site = &self.building_sites[idx];
                    (resolve_ramps(site.ramp_inputs(), roadbed, scratch) != site.ramps)
                        .then_some(idx)
                })
                .flatten()
                .collect()
        })
    }
}
