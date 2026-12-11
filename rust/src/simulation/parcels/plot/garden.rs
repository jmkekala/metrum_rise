// SPDX-License-Identifier: GPL-3.0-or-later

//! The garden planting of a generated house plot's back yard (`PARCEL-13` round P13y,
//! `docs/parcels.md` sections 21.3 step 9 and 21.34): sometimes one large tree, apple trees and a
//! row of currant bushes, planned beside the yard props (`yard_props.rs`, whose frame, scratch
//! and pose grid it shares) and planted as ordinary yard vegetation by the vegetation system.
//!
//! **The rule, in integers** (millimetres, in the house recipe's frame `(a, b)`):
//!
//! 1. *The house's value*: the props' (the saved rectangle's lattice integers and the form's
//!    byte) folded from its own salt [`GARDEN_SALT`], so a house's props do not move with it;
//!    every draw `mix(value ^ mix(GARDEN_SALT + n))` for its own `n`.
//! 2. *The shares* (independent draws): a large tree 15 houses in 100 ([`TREE_SHARE`]); apple
//!    trees 30 one, 20 two ([`APPLE_ONE`], [`APPLE_TWO`]); a currant row 50 ([`ROW_SHARE`]) of
//!    two, three or four bushes (uniform).
//! 3. *The places*, in this order, each kept clear of what stands before it (the props first,
//!    planned as before): the large tree, the apple trees, the row. A tree is tried at a point of
//!    the yard's box on the props' grid ([`STEP_MM`]); a row along an edge of the parcel drawn
//!    uniformly, [`ROW_INSET_MM`] inside it ([`ROW_STREET_INSET_MM`] inside an edge that fronts a
//!    street, round V41c), from a start on the grid along the edge, its bushes [`ROW_PITCH_MM`]
//!    apart; a row that does not fit whole is tried shorter by one bush, down to two. At most
//!    [`POSES`] tries a plant or row.
//! 4. *A place stands* when it lies behind the building's front face, inside the parcel at least
//!    the kind's distance from every edge (its street distance from an edge that fronts a
//!    street), and at least the kind's distances from the paving's
//!    boxes, the building's box, the props' grown footprints and the garden's plants before it
//!    ([`TREE`], [`APPLE`], [`CURRANT`]); then the planting's own test (the `plant` callback:
//!    the vegetation's tests, where they are stricter, decide; its refusal is the next try's).
//!
//! Bound: `O(POSES (n + s))` a tree and `O(POSES 3 x 4 (n + s))` the row, for a parcel of `n`
//! edges and `s` paved surfaces; no allocation (the plan is fixed arrays).

use super::super::geom::{Place, isqrt, len2, point_in_polygon, sub};
use super::super::hash::mix;
use super::super::place::nearest_over_root;
use super::super::types::Point;
use super::yard_props::{POSES, STEP_MM, at_least};

/// The fixed constant of the garden's draws.
pub const GARDEN_SALT: u64 = 0x4741_5244_454E_504C;
/// Houses below this of 100 take a large tree (15 in 100).
pub const TREE_SHARE: u64 = 15;
/// Houses below this of 100 take one apple tree (30 in 100).
pub const APPLE_ONE: u64 = 30;
/// Houses below this of 100 (and not below [`APPLE_ONE`]) take two apple trees (20 in 100).
pub const APPLE_TWO: u64 = 50;
/// Houses below this of 100 take a row of currant bushes (50 in 100).
pub const ROW_SHARE: u64 = 50;
/// The fewest and the most bushes of a row; its length is uniform between them.
pub const ROW_BUSHES: [u8; 2] = [2, 4];
/// The bushes' centres apart along a row, millimetres.
pub const ROW_PITCH_MM: i64 = 1_600;
/// How far inside its edge's line a row stands, millimetres.
pub const ROW_INSET_MM: i64 = 1_500;
/// How far inside an edge that fronts a street a row stands, millimetres (round V41c): the
/// street's hedge row stands `border::STREET_INSET_MM` (750) inside that edge and its body
/// reaches 1,050, so a bush's disc of 800 keeps 150 clear of it.
pub const ROW_STREET_INSET_MM: i64 = 2_000;
/// The draw a row's member is picked from (`row_pick`; round V41c): one the plan reads for nothing
/// else, so the members' pick moves no place.
pub const ROW_MEMBER_DRAW: u64 = 7;

/// A garden plant's kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum GardenKind {
    /// One large tree of the canopy's yard forms.
    Tree = 0,
    /// An old garden apple tree.
    Apple = 1,
    /// A red currant bush, in a row.
    Currant = 2,
}

/// The least distances, millimetres, a garden plant's stem keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clearance {
    /// From every edge of the parcel.
    pub edge: i64,
    /// From an edge of the parcel that fronts a street (round V41c).
    pub street: i64,
    /// From the building's box.
    pub building: i64,
    /// From every paved box of the plot.
    pub paving: i64,
    /// From the props' grown footprints.
    pub prop: i64,
    /// From the large tree's stem.
    pub tree: i64,
    /// From another apple tree's stem.
    pub apple: i64,
}

/// The large tree: 6,000 from the building's box, 3,000 from the parcel's edges, 2,000 from the
/// paving, 1,500 from a prop.
pub const TREE: Clearance = Clearance {
    edge: 3_000,
    street: 3_000,
    building: 6_000,
    paving: 2_000,
    prop: 1_500,
    tree: 0,
    apple: 0,
};
/// An apple tree: 3,000 from the building's box, 2,500 from the parcel's edges, 1,500 from the
/// paving and a prop, 5,000 from the large tree, 4,000 from the other apple tree.
pub const APPLE: Clearance = Clearance {
    edge: 2_500,
    street: 2_500,
    building: 3_000,
    paving: 1_500,
    prop: 1_500,
    tree: 5_000,
    apple: 4_000,
};
/// A currant bush's centre: its disc of 800 off the paving, off the building's box by 1,000,
/// off the props' grown footprints and the trees' stems by 1,500; its row [`ROW_INSET_MM`]
/// inside the edge it runs along, and every bush as far from every edge, [`ROW_STREET_INSET_MM`]
/// from an edge that fronts a street (its hedge's body).
pub const CURRANT: Clearance = Clearance {
    edge: ROW_INSET_MM,
    street: ROW_STREET_INSET_MM,
    building: 800 + 1_000,
    paving: 800,
    prop: 800 + 1_500,
    tree: 800 + 1_500,
    apple: 800 + 1_500,
};

/// Why a place does not stand, in the order the tests run (the first that fails is counted).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum GardenRefusal {
    /// In front of the building's front face, or not inside the parcel the kind's distance from
    /// its edges (a row: also beyond its edge's ends).
    Parcel = 0,
    /// Too near a paved surface.
    Paving = 1,
    /// Too near the building's box.
    Building = 2,
    /// Too near a prop's grown footprint.
    Prop = 3,
    /// Too near a garden plant before it.
    Plant = 4,
    /// Refused by the planting's own test (its cause in [`GardenPlan::planting`]).
    Planting = 5,
}

/// A garden plant the plan places.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GardenPlant {
    /// Its kind.
    pub kind: GardenKind,
    /// The stem, `(a, b)` millimetres in the plot's frame.
    pub at: Point,
    /// The draw its form, size and turn are picked from (the planting's mapping reads it).
    pub pick: u32,
    /// The try that stood, from 0.
    pub try_index: u8,
}

/// The garden of one house and what the plan did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GardenPlan {
    /// The plants placed: slot 0 the large tree, 1 and 2 the apple trees, 3 to 6 the row.
    pub plants: [Option<GardenPlant>; 7],
    /// What the shares asked: the large tree (0 or 1), apple trees (0 to 2), bushes (0, 2 to 4).
    pub wanted: [u8; 3],
    /// Tries made: the large tree, the first and the second apple tree, the row.
    pub tried: [u8; 4],
    /// Refusals by cause ([`GardenRefusal`] as index).
    pub refused: [u16; 6],
    /// The planting's own refusals by the code its callback gave (0 to 7).
    pub planting: [u16; 8],
}

impl GardenPlan {
    /// The plants placed, in planting order. O(1).
    pub fn placed(&self) -> impl Iterator<Item = &GardenPlant> {
        self.plants.iter().flatten()
    }
}

/// What the plan reads of one house, all in the plot's frame, millimetres.
#[derive(Clone, Copy, Debug)]
pub struct GardenInputs<'a> {
    /// The built parcel's polygon, counter-clockwise in `(a, b)`.
    pub polygon: &'a [Point],
    /// The building's box `[a0, b0, a1, b1]`; `b0` is its front face.
    pub building: [i64; 4],
    /// The plot's paved surfaces' boxes `[a0, b0, a1, b1]`.
    pub paving: &'a [[i64; 4]],
    /// The props' grown footprints that stand, counter-clockwise.
    pub props: [Option<[Point; 4]>; 2],
    /// Whether each edge of `polygon` fronts a street (`YardScratch::front`; empty: none does).
    pub front: &'a [bool],
    /// The house's value ([`garden_key`]).
    pub value: u64,
}

impl<'a> GardenInputs<'a> {
    /// The garden's inputs of a house whose frame [`super::yard_props::yard_frame`] wrote into
    /// `scratch`, with its building's box, its props' `plan` and its saved rectangle and form
    /// for the value. O(1).
    pub fn of(
        scratch: &'a super::yard_props::YardScratch,
        building: [i64; 4],
        props: &super::yard_props::YardPlan,
        saved: &super::super::place::SavedSite,
        form: u8,
    ) -> Self {
        GardenInputs {
            polygon: &scratch.polygon,
            building,
            paving: &scratch.paving,
            props: props.props.map(|p| p.map(|p| p.grown)),
            front: &scratch.front,
            value: garden_key(saved, form),
        }
    }
}

/// The house's garden value: [`super::yard_props::yard_key`]'s words folded from
/// [`GARDEN_SALT`]. O(1).
pub fn garden_key(saved: &super::super::place::SavedSite, form: u8) -> u64 {
    super::yard_props::salted_key(saved, form, GARDEN_SALT)
}

// The `n`th draw of a house's garden value.
fn draw(value: u64, n: u64) -> u64 {
    mix(value ^ mix(GARDEN_SALT.wrapping_add(n)))
}

/// The draw a house's currant row picks its member from ([`ROW_MEMBER_DRAW`]), one for the whole
/// row; the planting's mapping reads it. O(1).
pub fn row_pick(value: u64) -> u32 {
    draw(value, ROW_MEMBER_DRAW) as u32
}

// The least distance of clearance `c` from edge `i` of the inputs' parcel.
fn edge_distance(inputs: &GardenInputs<'_>, c: &Clearance, i: usize) -> i64 {
    if inputs.front.get(i) == Some(&true) {
        c.street
    } else {
        c.edge
    }
}

/// The shares of a house's value: the large tree (0 or 1), apple trees (0 to 2) and the row's
/// bushes (0, or 2 to 4). O(1).
pub fn wanted(value: u64) -> [u8; 3] {
    let tree = u8::from(draw(value, 0) % 100 < TREE_SHARE);
    let apples = match draw(value, 1) % 100 {
        s if s < APPLE_ONE => 1,
        s if s < APPLE_TWO => 2,
        _ => 0,
    };
    let span = u64::from(ROW_BUSHES[1] - ROW_BUSHES[0]) + 1;
    let bushes = if draw(value, 2) % 100 < ROW_SHARE {
        ROW_BUSHES[0] + (draw(value, 3) % span) as u8
    } else {
        0
    };
    [tree, apples, bushes]
}

// Whether the distance from `p` to the box `r` is at least `d` (`d > 0`; 0 inside it). Exact.
fn box_clear(p: Point, r: [i64; 4], d: i64) -> bool {
    let da = i128::from((r[0] - p[0]).max(p[0] - r[2]).max(0));
    let db = i128::from((r[1] - p[1]).max(p[1] - r[3]).max(0));
    da * da + db * db >= i128::from(d) * i128::from(d)
}

// Whether the distance from `p` to the convex quad `q` is at least `d`: outside it and at least
// `d` from each of its edges. Exact.
fn quad_clear(p: Point, q: &[Point; 4], d: i64) -> bool {
    point_in_polygon(q, p) == Place::Outside
        && (0..4).all(|k| at_least(p, q[k], q[(k + 1) % 4], d))
}

// Whether two stems stand at least `d` apart. Exact.
fn apart(p: Point, q: Point, d: i64) -> bool {
    len2(sub(p, q)) >= i128::from(d) * i128::from(d)
}

// The first test `p` fails as a plant of clearance `c`, the garden's plants placed so far in
// `plan` included; `None` when it stands. O(n + s).
fn refusal(
    inputs: &GardenInputs<'_>,
    plan: &GardenPlan,
    p: Point,
    c: &Clearance,
) -> Option<GardenRefusal> {
    let polygon = inputs.polygon;
    let n = polygon.len();
    if p[1] < inputs.building[1]
        || point_in_polygon(polygon, p) != Place::Inside
        || !(0..n).all(|i| {
            at_least(p, polygon[i], polygon[(i + 1) % n], edge_distance(inputs, c, i))
        })
    {
        return Some(GardenRefusal::Parcel);
    }
    if !inputs.paving.iter().all(|&r| box_clear(p, r, c.paving)) {
        return Some(GardenRefusal::Paving);
    }
    if !box_clear(p, inputs.building, c.building) {
        return Some(GardenRefusal::Building);
    }
    if !(inputs.props.iter().flatten()).all(|q| quad_clear(p, q, c.prop)) {
        return Some(GardenRefusal::Prop);
    }
    let near = plan.placed().any(|g| match g.kind {
        GardenKind::Tree => !apart(p, g.at, c.tree),
        GardenKind::Apple => !apart(p, g.at, c.apple),
        GardenKind::Currant => false,
    });
    near.then_some(GardenRefusal::Plant)
}

/// The garden of one house by the module's rule, written into `out`. `plant` plants a place that
/// stood (its kind, its stem in the frame, its pick) by the planting's own tests and returns
/// `Err(code)` (0 to 7) when they refuse it: then the next try (a row's bush refused is left
/// out, the rest of the row stands). `O(POSES (n + s))` a plant; no allocation.
pub fn plan_garden(
    inputs: &GardenInputs<'_>,
    mut plant: impl FnMut(GardenKind, Point, u32) -> Result<(), u8>,
    out: &mut GardenPlan,
) {
    *out = GardenPlan::default();
    let polygon = inputs.polygon;
    if polygon.len() < 3 {
        return;
    }
    let value = inputs.value;
    out.wanted = wanted(value);
    // the yard's box: the parcel behind the building's front face, the props' grid
    let front = inputs.building[1];
    let (mut a0, mut a1, mut b1) = (i64::MAX, i64::MIN, i64::MIN);
    for p in polygon {
        a0 = a0.min(p[0]);
        a1 = a1.max(p[0]);
        b1 = b1.max(p[1]);
    }
    if b1 <= front {
        return;
    }
    let (na, nb) = ((a1 - a0) / STEP_MM + 1, (b1 - front) / STEP_MM + 1);
    // the trees: slot 0 the large tree, then the apple trees, each from its own draws
    let trees = [
        (0, GardenKind::Tree, TREE, out.wanted[0] > 0),
        (1, GardenKind::Apple, APPLE, out.wanted[1] > 0),
        (2, GardenKind::Apple, APPLE, out.wanted[1] > 1),
    ];
    for (slot, kind, clearance, wish) in trees {
        if !wish {
            continue;
        }
        let pick = draw(value, 4 + slot as u64) as u32;
        for t in 0..POSES {
            out.tried[slot] += 1;
            let h = draw(value, 16 + 8 * slot as u64 + t as u64);
            let at = [
                a0 + STEP_MM * (h % na as u64) as i64,
                front + STEP_MM * ((h >> 21) % nb as u64) as i64,
            ];
            let cause = refusal(inputs, out, at, &clearance).or_else(|| {
                plant(kind, at, pick).err().map(|code| {
                    out.planting[usize::from(code & 7)] += 1;
                    GardenRefusal::Planting
                })
            });
            match cause {
                Some(r) => out.refused[r as usize] += 1,
                None => {
                    out.plants[slot] = Some(GardenPlant {
                        kind,
                        at,
                        pick,
                        try_index: t as u8,
                    });
                    break;
                }
            }
        }
    }
    plan_row(inputs, &mut plant, out);
}

// The currant row of `plan_garden`: an edge drawn, a start along it on the grid, the row inset
// and shortened by one bush down to two until it stands whole; at most `POSES` tries.
fn plan_row(
    inputs: &GardenInputs<'_>,
    plant: &mut impl FnMut(GardenKind, Point, u32) -> Result<(), u8>,
    out: &mut GardenPlan,
) {
    let wish = out.wanted[2];
    if wish == 0 {
        return;
    }
    let (polygon, value) = (inputs.polygon, inputs.value);
    let n = polygon.len();
    let mut row = [[0i64; 2]; 4];
    for t in 0..POSES {
        out.tried[3] += 1;
        let h = draw(value, 48 + t as u64);
        let i = (h % n as u64) as usize;
        let (p, e) = (polygon[i], sub(polygon[(i + 1) % n], polygon[i]));
        let l2 = len2(e);
        let length = isqrt(l2 as u128) as i64;
        let inset = i128::from(edge_distance(inputs, &CURRANT, i));
        let start = STEP_MM * ((h >> 21) % (length / STEP_MM + 1) as u64) as i64;
        let mut stood = 0;
        for m in (ROW_BUSHES[0]..=wish).rev() {
            let bushes = usize::from(m);
            // the row within its edge's extent
            if l2 == 0 || start + ROW_PITCH_MM * (bushes as i64 - 1) > length {
                out.refused[GardenRefusal::Parcel as usize] += 1;
                continue;
            }
            let mut cause = None;
            for (k, bush) in row.iter_mut().enumerate().take(bushes) {
                // the point `along` the edge and `ROW_INSET_MM` to its left (inside), rounded to
                // the millimetre: `(along e + inset left(e)) / |e|`
                let along = i128::from(start + ROW_PITCH_MM * k as i64);
                let num = [
                    along * i128::from(e[0]) - inset * i128::from(e[1]),
                    along * i128::from(e[1]) + inset * i128::from(e[0]),
                ];
                *bush = [
                    p[0] + nearest_over_root(2 * num[0], l2) as i64,
                    p[1] + nearest_over_root(2 * num[1], l2) as i64,
                ];
                cause = refusal(inputs, out, *bush, &CURRANT);
                if cause.is_some() {
                    break;
                }
            }
            if let Some(r) = cause {
                out.refused[r as usize] += 1;
                continue;
            }
            stood = bushes;
            break;
        }
        if stood == 0 {
            continue;
        }
        for (k, &at) in row.iter().enumerate().take(stood) {
            let pick = draw(value, 8 + k as u64) as u32;
            match plant(GardenKind::Currant, at, pick) {
                Ok(()) => {
                    out.plants[3 + k] = Some(GardenPlant {
                        kind: GardenKind::Currant,
                        at,
                        pick,
                        try_index: t as u8,
                    })
                }
                Err(code) => {
                    out.planting[usize::from(code & 7)] += 1;
                    out.refused[GardenRefusal::Planting as usize] += 1;
                }
            }
        }
        return;
    }
}

#[cfg(test)]
mod tests;
