// SPDX-License-Identifier: GPL-3.0-or-later

//! The yard props of a generated house plot (`PARCEL-13` round P13x, `docs/parcels.md` sections
//! 21.3 step 9 and 21.33): a grill shelter, a playhouse, a swing or a trampoline on the back
//! yard, as derived scenery. Drawn, never simulated, never saved: made again from the building
//! and its built parcel at every rebuild path of the yard (placement, load, asset reload, level
//! change, removal and its undo).
//!
//! **The rule, in integers** (millimetres, in the house recipe's frame `(a, b)`: `a` along the
//! street, `b` back from `R`'s street line):
//!
//! 1. *The house's value*: one 64-bit value from the plot's saved rectangle (its lattice
//!    integers) and its form's byte ([`yard_key`]); every draw below is `mix(value ^
//!    mix(YARD_SALT + n))` for its own `n`, so no draw depends on another's order, the
//!    building's index, the order of work or the time.
//! 2. *The share* ([`SHARE_NONE`], [`SHARE_ONE`]; the user's numbers, 2026-12-10): 20 in 100
//!    houses no prop, 55 one, 25 two. The kind uniform over the registry's yard props, the
//!    second a different kind (none when one kind is registered); the colour variant uniform
//!    over the prop's variants.
//! 3. *The place*: the yard is the parcel behind the building's front face. A pose is drawn on
//!    the yard's box in [`STEP_MM`] steps along and back, and a turn: a prop with a front faces
//!    the house (its +Z the one of 24 turns of 15 degrees nearest the direction to the building
//!    box's centre, ties to the lower turn) turned by -30, -15, 0, 15 or 30 degrees; one without
//!    takes one of twelve turns of 30 degrees. Each turn's cosine and sine are the fixed table
//!    [`TURNS`], millionths, so the prop's corners are integers rounded to the millimetre and
//!    no float decides.
//! 4. *A pose stands* when its footprint's box grown by [`GROWN_MM`] (four corners) lies behind
//!    the building's front face, inside the parcel's polygon at least [`GROUND_STRIP_MM`] from
//!    its every edge (the hedge's land), shares no area with a paved surface of the plot, with
//!    the building's box grown by 2,000, or with the first prop's grown footprint, and the
//!    ground's height at its four corners differs by at most [`LEVEL_MM`]. Else the next of at
//!    most [`POSES`] poses is tried; none standing, no prop.
//!
//! Bound: `O(POSES (n + s))` a prop for a parcel of `n` edges and `s` paved surfaces, four height
//! reads a pose that reaches the slope test; no allocation (the plan is fixed arrays).

use super::super::geom::{cross, dot, inside_land, len2, polygons_overlap, sub, twice_area};
use super::super::hash::mix;
use super::super::place::nearest_over;
use super::super::types::Point;
use super::GROUND_STRIP_MM;
use crate::assets::YardKind;

/// The fixed constant of the yard props' draws.
pub const YARD_SALT: u64 = 0x5941_5244_5052_4F50;
/// Houses below this of 100 take no prop (the user, 2026-12-10: 20 in 100).
pub const SHARE_NONE: u64 = 20;
/// Houses below this of 100 (and not below [`SHARE_NONE`]) take one prop; the rest two (55 and
/// 25 in 100).
pub const SHARE_ONE: u64 = 75;
/// The poses tried a prop, at most.
pub const POSES: usize = 8;
/// The poses' grid along and back, millimetres.
pub const STEP_MM: i64 = 500;
/// How far a prop's footprint is grown for every test, millimetres.
pub const GROWN_MM: i64 = 500;
/// How far a prop keeps from the building's box, millimetres.
pub const BUILDING_CLEAR_MM: i64 = 2_000;
/// The most the ground may differ under a prop's grown footprint's corners, millimetres.
pub const LEVEL_MM: i64 = 250;

/// The 24 turns of 15 degrees from `+a` toward `+b`: cosine and sine in millionths, rounded.
pub const TURNS: [[i64; 2]; 24] = [
    [1_000_000, 0],
    [965_926, 258_819],
    [866_025, 500_000],
    [707_107, 707_107],
    [500_000, 866_025],
    [258_819, 965_926],
    [0, 1_000_000],
    [-258_819, 965_926],
    [-500_000, 866_025],
    [-707_107, 707_107],
    [-866_025, 500_000],
    [-965_926, 258_819],
    [-1_000_000, 0],
    [-965_926, -258_819],
    [-866_025, -500_000],
    [-707_107, -707_107],
    [-500_000, -866_025],
    [-258_819, -965_926],
    [0, -1_000_000],
    [258_819, -965_926],
    [500_000, -866_025],
    [707_107, -707_107],
    [866_025, -500_000],
    [965_926, -258_819],
];
const UNIT: i128 = 1_000_000;

/// Why a pose does not stand, in the order the tests run (the first that fails is counted).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum YardRefusal {
    /// Not inside the parcel 2,000 from its edges, or (a corner) in front of the building's
    /// front face.
    Parcel = 0,
    /// On a paved surface of the plot.
    Paving = 1,
    /// Within 2,000 of the building's box.
    Building = 2,
    /// On the first prop's grown footprint.
    OtherProp = 3,
    /// The ground under it not level enough, or not read.
    Slope = 4,
}

/// A prop that stands: which, in which colour, where and turned how.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct YardProp {
    /// The prop's index in the registry's yard props: a house's own come first, a lot prop's
    /// ([`super::lot_props`]) after them.
    pub kind: u8,
    /// The colour variant's index.
    pub variant: u8,
    /// The pivot, `(a, b)` millimetres in the plot's frame.
    pub at: Point,
    /// The turn of its +Z, an index into [`TURNS`].
    pub turn: u8,
    /// The grown footprint's corners, counter-clockwise in `(a, b)`.
    pub grown: [Point; 4],
    /// The pose that stood, from 0.
    pub pose: u8,
}

/// The props of one house and what the plan did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct YardPlan {
    /// The props that stand, the first first.
    pub props: [Option<YardProp>; 2],
    /// How many the share asked for.
    pub wanted: u8,
    /// Poses tried, by prop.
    pub tried: [u8; 2],
    /// Refusals by cause ([`YardRefusal`] as index).
    pub refused: [u16; 5],
}

/// What the plan reads of one house, all in the plot's frame, millimetres.
#[derive(Clone, Copy, Debug)]
pub struct YardInputs<'a> {
    /// The built parcel's polygon, counter-clockwise in `(a, b)`.
    pub polygon: &'a [Point],
    /// The building's box `[a0, b0, a1, b1]`; `b0` is its front face.
    pub building: [i64; 4],
    /// The plot's paved surfaces' boxes `[a0, b0, a1, b1]`.
    pub paving: &'a [[i64; 4]],
    /// The registry's yard props, by index.
    pub kinds: &'a [YardKind],
    /// The house's value ([`yard_key`]).
    pub value: u64,
}

/// The house's value: the plot's saved rectangle's lattice integers (block origin, anchor,
/// direction, start and street side) and its form's byte, folded through `mix`. O(1).
pub fn yard_key(saved: &super::super::place::SavedSite, form: u8) -> u64 {
    salted_key(saved, form, YARD_SALT)
}

// The saved rectangle's lattice integers and the form's byte folded through `mix` from `salt`:
// the props' value ([`YARD_SALT`]) or the garden's (`garden::GARDEN_SALT`), so the two plans
// draw apart. O(1).
pub(super) fn salted_key(saved: &super::super::place::SavedSite, form: u8, salt: u64) -> u64 {
    let words = [
        saved.block_origin[0],
        saved.block_origin[1],
        saved.anchor[0],
        saved.anchor[1],
        saved.dir[0],
        saved.dir[1],
        saved.along,
        saved.across,
        i64::from(form),
    ];
    words.iter().fold(mix(salt), |h, &w| mix(h ^ w as u64))
}

// The `n`th draw of a house's value.
fn draw(value: u64, n: u64) -> u64 {
    mix(value ^ mix(YARD_SALT.wrapping_add(n)))
}

// `v` scaled by `c / UNIT`, to the nearest millimetre (halves up).
fn scaled(v: i64, c: i64) -> i64 {
    nearest_over(i128::from(v) * i128::from(c), UNIT) as i64
}

/// The corners of `kind`'s footprint box grown by [`GROWN_MM`], about `at` turned `turn`,
/// counter-clockwise in `(a, b)`. The frame is a mirror of the world's plan, so the prop's +X
/// in `(a, b)` is `(-sin, cos)` of its +Z's `(cos, sin)`: a proper turn in the world. O(1).
pub fn grown_corners(kind: &YardKind, at: Point, turn: u8) -> [Point; 4] {
    let [c, s] = TURNS[usize::from(turn) % 24];
    let [x0, z0, x1, z1] = kind.box_mm;
    let g = GROWN_MM;
    let local = [
        [x0 - g, z0 - g],
        [x1 + g, z0 - g],
        [x1 + g, z1 + g],
        [x0 - g, z1 + g],
    ];
    let mut out = local.map(|[x, z]| {
        // x along (-s, c), z along (c, s)
        [
            at[0] + scaled(-x, s) + scaled(z, c),
            at[1] + scaled(x, c) + scaled(z, s),
        ]
    });
    if twice_area(&out) < 0 {
        out.reverse();
    }
    out
}

// Whether the distance from `p` to the segment `a b` is at least `d`. Exact in `i128`.
pub(super) fn at_least(p: Point, a: Point, b: Point, d: i64) -> bool {
    let (e, q) = (sub(b, a), sub(p, a));
    let (l2, t, d2) = (len2(e), dot(e, q), i128::from(d) * i128::from(d));
    if t <= 0 || l2 == 0 {
        len2(q) >= d2
    } else if t >= l2 {
        len2(sub(p, b)) >= d2
    } else {
        let c = cross(e, q);
        c * c >= d2 * l2
    }
}

// Whether `quad` lies inside `land` at least `d` from its boundary: inside by the exact test,
// and every vertex of either at least `d` from every edge of the other (the least distance
// between two boundaries that do not cross is a vertex's to an edge). O(4 n).
pub(super) fn inside_by(land: &[Point], quad: &[Point; 4], d: i64) -> bool {
    if !inside_land(land, quad) {
        return false;
    }
    let n = land.len();
    (0..n).all(|i| {
        let (a, b) = (land[i], land[(i + 1) % n]);
        quad.iter().all(|&q| at_least(q, a, b, d))
            && (0..4).all(|k| at_least(a, quad[k], quad[(k + 1) % 4], d))
    })
}

// A box `[a0, b0, a1, b1]` grown by `g`, counter-clockwise.
pub(super) fn rect(r: [i64; 4], g: i64) -> [Point; 4] {
    [
        [r[0] - g, r[1] - g],
        [r[2] + g, r[1] - g],
        [r[2] + g, r[3] + g],
        [r[0] - g, r[3] + g],
    ]
}

// The turn of 24 nearest the direction from `at` to the building's box centre: the greatest dot
// product with the table, the lower turn on a tie. O(24).
fn facing(at: Point, building: [i64; 4]) -> u8 {
    let v = [
        building[0] + building[2] - 2 * at[0],
        building[1] + building[3] - 2 * at[1],
    ];
    let mut best = (i128::MIN, 0u8);
    for (k, t) in TURNS.iter().enumerate() {
        let d = i128::from(t[0]) * i128::from(v[0]) + i128::from(t[1]) * i128::from(v[1]);
        if d > best.0 {
            best = (d, k as u8);
        }
    }
    best.1
}

/// The props of one house by the module's rule, written into `out`; `ground` gives the ground's
/// height in millimetres at a point of the frame (`None`: not read, the pose does not stand).
/// `O(POSES (n + s))` a prop and at most four height reads a pose; no allocation.
pub fn plan_yard_props(
    inputs: &YardInputs<'_>,
    mut ground: impl FnMut(Point) -> Option<i64>,
    out: &mut YardPlan,
) {
    *out = YardPlan::default();
    let k = inputs.kinds.len() as u64;
    if k == 0 || inputs.polygon.len() < 3 {
        return;
    }
    let share = draw(inputs.value, 0) % 100;
    let wanted = if share < SHARE_NONE {
        0
    } else if share < SHARE_ONE {
        1
    } else {
        2
    }
    .min(k);
    out.wanted = wanted as u8;
    let first = draw(inputs.value, 1) % k;
    let kinds = [
        first,
        (first + 1 + draw(inputs.value, 2) % k.max(2).saturating_sub(1)) % k,
    ];
    // the yard's box: the parcel behind the building's front face
    let front = inputs.building[1];
    let (mut a0, mut a1, mut b1) = (i64::MAX, i64::MIN, i64::MIN);
    for p in inputs.polygon {
        a0 = a0.min(p[0]);
        a1 = a1.max(p[0]);
        b1 = b1.max(p[1]);
    }
    if b1 <= front {
        return;
    }
    let (na, nb) = ((a1 - a0) / STEP_MM + 1, (b1 - front) / STEP_MM + 1);
    let building = rect(inputs.building, BUILDING_CLEAR_MM);
    for p in 0..wanted as usize {
        let kind_index = kinds[p] as usize;
        let kind = &inputs.kinds[kind_index];
        let variant = (draw(inputs.value, 3 + p as u64) % u64::from(kind.variants.max(1))) as u8;
        for t in 0..POSES {
            out.tried[p] += 1;
            let h = draw(inputs.value, 8 + 8 * p as u64 + t as u64);
            let at = [
                a0 + STEP_MM * (h % na as u64) as i64,
                front + STEP_MM * ((h >> 21) % nb as u64) as i64,
            ];
            let pick = (h >> 42) as u8;
            let turn = if kind.front {
                ((facing(at, inputs.building) as i32 + i32::from(pick % 5) - 2).rem_euclid(24))
                    as u8
            } else {
                2 * (pick % 12)
            };
            let grown = grown_corners(kind, at, turn);
            let other = out.props[0].filter(|_| p == 1).map(|q| q.grown);
            let refusal = if grown.iter().any(|c| c[1] < front)
                || !inside_by(inputs.polygon, &grown, GROUND_STRIP_MM)
            {
                Some(YardRefusal::Parcel)
            } else if (inputs.paving.iter()).any(|&r| polygons_overlap(&grown, &rect(r, 0))) {
                Some(YardRefusal::Paving)
            } else if polygons_overlap(&grown, &building) {
                Some(YardRefusal::Building)
            } else if other.is_some_and(|o| polygons_overlap(&grown, &o)) {
                Some(YardRefusal::OtherProp)
            } else {
                let mut lo_hi = (i64::MAX, i64::MIN);
                let mut read = true;
                for &c in &grown {
                    match ground(c) {
                        Some(h) => lo_hi = (lo_hi.0.min(h), lo_hi.1.max(h)),
                        None => read = false,
                    }
                }
                (!read || lo_hi.1 - lo_hi.0 > LEVEL_MM).then_some(YardRefusal::Slope)
            };
            match refusal {
                Some(r) => out.refused[r as usize] += 1,
                None => {
                    out.props[p] = Some(YardProp {
                        kind: kind_index as u8,
                        variant,
                        at,
                        turn,
                        grown,
                        pose: t as u8,
                    });
                    break;
                }
            }
        }
    }
}

/// The plot's frame `(a, b)` on the world: the saved rectangle `R` of the layout's need, as
/// [`super::street_end_gap`] places a point of it. A world point's frame coordinates are exact
/// fractions over `|dir|`, rounded to the millimetre by an integer square root; a frame point's
/// world place is for drawing only (`f64`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlotFrame {
    // the frame's anchor in world millimetres, its direction and its square length
    origin: Point,
    u: Point,
    l2: i128,
    // where `a = 0` and `b = 0` stand, frame units: R's high end along, its street side
    t0: i128,
    h0: i128,
}

impl PlotFrame {
    /// The frame of the saved rectangle `saved` for `need`. O(1).
    pub fn new(
        saved: &super::super::place::SavedSite,
        need: &crate::assets::asset::PlotNeed,
    ) -> Self {
        let rect = saved.rect(need);
        PlotFrame {
            origin: [
                saved.block_origin[0] + saved.anchor[0],
                saved.block_origin[1] + saved.anchor[1],
            ],
            u: saved.dir,
            l2: len2(saved.dir),
            t0: rect.along + rect.width,
            h0: rect.across,
        }
    }

    /// The frame point of the world point `x` (millimetres), each coordinate rounded to the
    /// nearest millimetre, halves away from zero. O(1).
    pub fn to_frame(&self, x: Point) -> Point {
        let d = sub(x, self.origin);
        let (t, h) = (dot(self.u, d), cross(self.u, d));
        let round = |num: i128| super::super::place::nearest_over_root(2 * num, self.l2) as i64;
        [round(self.t0 - t), round(h - self.h0)]
    }

    /// The world place, metres, of the frame point `p`. O(1).
    pub fn to_world(&self, p: Point) -> [f64; 2] {
        let l = (self.l2 as f64).sqrt();
        let t = self.t0 as f64 - p[0] as f64 * l;
        let h = self.h0 as f64 + p[1] as f64 * l;
        let (u0, u1, l2) = (self.u[0] as f64, self.u[1] as f64, self.l2 as f64);
        [
            (self.origin[0] as f64 + (t * u0 - h * u1) / l2) / 1000.0,
            (self.origin[1] as f64 + (t * u1 + h * u0) / l2) / 1000.0,
        ]
    }

    /// A turn's +X and +Z in the world's plan `[x, z]` (unit vectors): the frame is a mirror of
    /// the world's plan, so the pair is a proper turn there. O(1).
    pub fn turn_axes(&self, turn: u8) -> ([f64; 2], [f64; 2]) {
        let [c, s] = TURNS[usize::from(turn) % 24].map(|v| v as f64 / UNIT as f64);
        let l = (self.l2 as f64).sqrt();
        let (u0, u1) = (self.u[0] as f64 / l, self.u[1] as f64 / l);
        // +a is -u, +b is left(u) = (-u1, u0); +Z = c (+a) + s (+b), +X = -s (+a) + c (+b)
        let along = |ca: f64, cb: f64| [-ca * u0 - cb * u1, -ca * u1 + cb * u0];
        (along(-s, c), along(c, s))
    }
}

/// The buffers of [`house_yard`], kept between houses.
#[derive(Clone, Debug, Default)]
pub struct YardScratch {
    /// The parcel's polygon in the plot's frame.
    pub polygon: Vec<Point>,
    /// The plot's paved surfaces' boxes in the plot's frame.
    pub paving: Vec<[i64; 4]>,
    /// Whether each edge of `polygon` (edge `j` from its vertex `j`) fronts a street: the built
    /// parcel's frontage turned into the frame ([`Self::set_front`]); empty, no edge does (what
    /// [`yard_frame`] leaves). The garden's plan reads it (round V41c); the props' does not.
    pub front: Vec<bool>,
    // whether `yard_frame` reversed the polygon's order (the frame is a mirror of the world)
    reversed: bool,
}

impl YardScratch {
    /// Sets [`Self::front`] from the built parcel's frontage `world` (`border::frontage_of`, edge
    /// `i` from the world polygon's vertex `i`) after [`yard_frame`]: frame edge `j` is world edge
    /// `j`, or `n - 2 - j` (mod `n`) where the frame reversed the order. Left empty when the
    /// lengths differ. O(n); no allocation once grown.
    pub fn set_front(&mut self, world: &[bool]) {
        self.front.clear();
        let n = world.len();
        if n != self.polygon.len() {
            return;
        }
        if self.reversed {
            self.front.extend((0..n).map(|j| world[(2 * n - 2 - j) % n]));
        } else {
            self.front.extend_from_slice(world);
        }
    }
}

impl YardScratch {
    /// Each buffer's place and capacity: unchanged across a call, nothing was allocated (the
    /// tests' check).
    pub fn buffer_marks(&self) -> [(usize, usize); 2] {
        [
            (self.polygon.as_ptr() as usize, self.polygon.capacity()),
            (self.paving.as_ptr() as usize, self.paving.capacity()),
        ]
    }
}

/// The yard props of the house of `plots` standing in `form` on the built parcel `polygon`
/// (world millimetres, counter-clockwise) by its saved rectangle `saved`, with the registry's
/// `kinds` and `ground` the ground's height in millimetres at a world point (metres): the
/// parcel and the paving in the plot's frame ([`yard_frame`]), then [`plan_yard_props`] with
/// the house's value. The frame is returned for drawing.
/// `O(n + s)` more than the plan; no allocation once `scratch` has grown.
#[allow(clippy::too_many_arguments)]
pub fn house_yard(
    polygon: &[Point],
    saved: &super::super::place::SavedSite,
    plots: &super::HousePlot,
    form: super::PlotForm,
    kinds: &[YardKind],
    mut ground: impl FnMut([f64; 2]) -> Option<i64>,
    scratch: &mut YardScratch,
    out: &mut YardPlan,
) -> PlotFrame {
    let frame = yard_frame(polygon, saved, plots, form, scratch);
    let inputs = YardInputs {
        polygon: &scratch.polygon,
        building: plots.layout(form).building(),
        paving: &scratch.paving,
        kinds,
        value: yard_key(saved, form.byte()),
    };
    plan_yard_props(&inputs, |p| ground(frame.to_world(p)), out);
    frame
}

/// The plot's frame of the house of `plots` standing in `form` on the built parcel `polygon`
/// by its saved rectangle `saved`, with `scratch` holding the parcel turned into the frame
/// (counter-clockwise, rounded to the millimetre) and the form's paved surfaces' boxes read back
/// from its expanded site (every piece, the paths to other doors included): what the props' plan
/// and the garden's (`garden.rs`) read. `O(n + s)`; no allocation once `scratch` has grown.
pub fn yard_frame(
    polygon: &[Point],
    saved: &super::super::place::SavedSite,
    plots: &super::HousePlot,
    form: super::PlotForm,
    scratch: &mut YardScratch,
) -> PlotFrame {
    let need = plots.layout(form).need();
    plot_frame(polygon, saved, &need, &plots.site(form).surfaces, scratch)
}

/// [`yard_frame`] of any generated plot: by its layout's need and its expanded site's surfaces.
/// `O(n + s)`; no allocation once `scratch` has grown.
pub fn plot_frame(
    polygon: &[Point],
    saved: &super::super::place::SavedSite,
    need: &crate::assets::asset::PlotNeed,
    surfaces: &[crate::assets::SiteSurface],
    scratch: &mut YardScratch,
) -> PlotFrame {
    let frame = PlotFrame::new(saved, need);
    scratch.polygon.clear();
    scratch
        .polygon
        .extend(polygon.iter().map(|&x| frame.to_frame(x)));
    // the frame is a mirror of the world's plan: a counter-clockwise polygon turns clockwise
    scratch.reversed = twice_area(&scratch.polygon) < 0;
    if scratch.reversed {
        scratch.polygon.reverse();
    }
    scratch.front.clear();
    let [fx, fz] = need.front.map(i64::from);
    scratch.paving.clear();
    for surface in surfaces {
        let mut b = [i64::MAX, i64::MAX, i64::MIN, i64::MIN];
        for v in &surface.vertices {
            // the asset-local point back in the frame, `PlotLayout::local_mm` inverted
            let [x, z] = v.map(|c| (f64::from(c) * 1000.0).round() as i64);
            let (a, b0) = (
                x * fz - z * fx + need.origin[0],
                -x * fx - z * fz + need.origin[1],
            );
            b = [b[0].min(a), b[1].min(b0), b[2].max(a), b[3].max(b0)];
        }
        if b[0] < b[2] && b[1] < b[3] {
            scratch.paving.push(b);
        }
    }
    frame
}

/// FNV-1a over a value's `Debug` text (tests): a fingerprint of plans or rows, equal only when
/// every field is.
#[cfg(any(test, feature = "test-support"))]
pub fn fingerprint(value: &impl std::fmt::Debug) -> u64 {
    (format!("{value:?}").bytes()).fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

#[cfg(test)]
pub(super) mod fixtures;
#[cfg(test)]
pub(super) mod tests;
