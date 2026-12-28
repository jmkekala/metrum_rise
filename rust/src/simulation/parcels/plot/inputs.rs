// SPDX-License-Identifier: GPL-3.0-or-later

//! The house recipe's inputs (`docs/parcels.md` section 21.3, inputs 1 to 3), read once per
//! asset: the building box, the main door and its face, the households, and step 6's walk test
//! against the walls, which depends on the asset alone. The three float reads of the recipe are
//! here; everything after them is integer.

use super::{
    BAND_CLEARANCE_MM, BAND_MARGIN_MM, DOOR_RECESS_MM, DoorFace, FRONT_GAP_MM, PLACE_WIDTH_MM,
    REAR_GAP_MM, Refusal, SIDE_GAP_MM, WALK_WIDTH_MM,
};
use crate::assets::asset::structure_footprint;
use crate::assets::{Anchor, AssetEntry};
use super::door_paths::DoorPaths;
use crate::simulation::buildings::allocator::main_entrance_anchor;

// No input of a house lies over a kilometre from its origin; the layout keeps `i32`.
const LIMIT_MM: i64 = 1_000_000;

/// What the house recipe reads of an asset, in the need's frame `(along, back)` from the asset's
/// origin, millimetres. Read once per asset ([`HouseInputs::read`]); a plot reads it for every
/// parcel it is tried on.
#[derive(Clone, Debug)]
pub struct HouseInputs {
    // the asset-local frontage axis (`PlotNeed::front`)
    pub(super) front: [i8; 2],
    // the building box [A0, A1] x [B0, B1]; B0 the front face
    pub(super) box_lo: [i64; 2],
    pub(super) box_hi: [i64; 2],
    // the main door's position and the face it opens on
    pub(super) door: [i64; 2],
    pub(super) face: DoorFace,
    // households, the places m = n (21.8, question 3)
    pub(super) places: u8,
    // the main entrance anchor as authored, the building's own (21.2)
    pub(super) entrance: Anchor,
    // the other walked doors and the walls their paths are tested against (round P13m)
    pub(super) paths: DoorPaths,
}

// The turn from asset-local `[x, z]` to the need's `(along, back)` for the frontage `f`: along
// the street's right-hand axis `[f.z, -f.x]`, back against the frontage (`PlotNeed::place`).
// Exact in any number type: a permutation with signs.
pub(super) fn turn<
    T: Copy + std::ops::Mul<Output = T> + std::ops::Sub<Output = T> + std::ops::Neg<Output = T>,
>(
    f: [T; 2],
    p: [T; 2],
) -> [T; 2] {
    [p[0] * f[1] - p[1] * f[0], -(p[0] * f[0]) - p[1] * f[1]]
}

impl HouseInputs {
    /// The recipe's inputs of a registered asset (21.3): the frontage axis of its plot need; the
    /// building box, the union of `structure_footprint` of its parts seen from the street, lower
    /// ends `floor(1000 x)` and upper ends `ceil(1000 x)`; the main door rounded to the
    /// millimetre (halves away from zero) and its face from its forward `(fa, fb)`: front when
    /// `-fb >= |fa|`, right when `fa > 0`, left when `fa < 0`, back otherwise (refused); the
    /// households `n` (`effective_household_capacity`), `1 ..= 255`, as the places.
    ///
    /// Step 6's walk test is made here, since it reads the asset alone: the strip from the door
    /// to the box's face, [`super::WALK_WIDTH_MM`] wide and starting [`DOOR_RECESS_MM`] out from
    /// the door, may not be crossed by an edge of the yard's walls (`AssetEntry::walls`, each
    /// point rounded to the millimetre), else [`Refusal::NoWalk`].
    ///
    /// O(parts + wall points), once per asset; allocates only the entrance's clone.
    pub fn read(entry: &AssetEntry) -> Result<HouseInputs, Refusal> {
        let manifest = &entry.manifest;
        let building = manifest.building.as_ref().ok_or(Refusal::NotAHouse)?;
        let front = entry.plot_need().ok_or(Refusal::NotAHouse)?.front;
        let ff = front.map(f64::from);
        // input 1: the box
        let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        // a yard prop of an authored lot (`PARCEL-92`) is no part of the building
        let parts = manifest.mesh_parts.iter().filter(|part| !part.yard);
        for [[x0, z0], [x1, z1]] in parts.filter_map(structure_footprint) {
            for p in [[x0, z0], [x0, z1], [x1, z1], [x1, z0]] {
                let q = turn(ff, p.map(f64::from));
                for c in 0..2 {
                    lo[c] = lo[c].min(q[c]);
                    hi[c] = hi[c].max(q[c]);
                }
            }
        }
        if lo[0] > hi[0] {
            return Err(Refusal::NoBox);
        }
        // an f32 times 1000 is exact in f64
        let box_lo = lo.map(|v| (v * 1000.0).floor() as i64);
        let box_hi = hi.map(|v| (v * 1000.0).ceil() as i64);
        // input 2: the door
        let anchor = main_entrance_anchor(&manifest.anchors).ok_or(Refusal::NoDoor)?;
        let mm = |v: f32| (f64::from(v) * 1000.0).round() as i64;
        let fi = front.map(i64::from);
        let door = turn(fi, [mm(anchor.position[0]), mm(anchor.position[2])]);
        let [fa, fb] = turn(ff, [anchor.forward[0], anchor.forward[2]].map(f64::from));
        let face = if -fb >= fa.abs() {
            DoorFace::Front
        } else if fa > 0.0 {
            DoorFace::Right
        } else if fa < 0.0 {
            DoorFace::Left
        } else {
            return Err(Refusal::BackDoor);
        };
        if box_lo
            .iter()
            .chain(&box_hi)
            .chain(&door)
            .any(|v| v.abs() > LIMIT_MM)
        {
            return Err(Refusal::NoBox);
        }
        // input 3: the households
        let places = u8::try_from(building.effective_household_capacity())
            .ok()
            .filter(|&n| n > 0)
            .ok_or(Refusal::Households)?;
        let house = HouseInputs {
            front,
            box_lo,
            box_hi,
            door,
            face,
            places,
            entrance: anchor.clone(),
            paths: DoorPaths::read(entry, front, |a| !std::ptr::eq(a, anchor)),
        };
        let walls = entry.walls.as_ref().ok_or(Refusal::NoBox)?;
        let strip = house.walk_test_strip();
        for ring in walls.yard() {
            let n = ring.len();
            for i in 0..n {
                let [p, q] = [ring[i], ring[(i + 1) % n]].map(|v| turn(fi, [mm(v[0]), mm(v[1])]));
                if crosses_open(p, q, strip) {
                    return Err(Refusal::NoWalk);
                }
            }
        }
        Ok(house)
    }

    /// The recipe rectangle `W x D` (21.3, step 1): `W = S + w + Bd + C`, `D = F + d + K`, the
    /// band `Bd = 2,500 m + 500`. O(1).
    pub fn recipe_size(&self) -> (i64, i64) {
        let (w, d) = (
            self.box_hi[0] - self.box_lo[0],
            self.box_hi[1] - self.box_lo[1],
        );
        (
            SIDE_GAP_MM + w + self.band_width() + BAND_CLEARANCE_MM,
            FRONT_GAP_MM + d + REAR_GAP_MM,
        )
    }

    /// The other walked doors the recipe paves to (round P13m) and the walls their paths are
    /// tested against.
    pub fn paths(&self) -> &DoorPaths {
        &self.paths
    }

    /// The face the main door opens on.
    pub fn face(&self) -> DoorFace {
        self.face
    }

    /// The households, which are the parking places (`m = n`).
    pub fn places(&self) -> u8 {
        self.places
    }

    // The band's width `Bd`.
    pub(super) fn band_width(&self) -> i64 {
        PLACE_WIDTH_MM * i64::from(self.places) + BAND_MARGIN_MM
    }

    // The porch strip of step 6, from the door along its face's direction to the box's face,
    // `[a0, b0, a1, b1]` from the asset's origin; empty along its length when the door stands on
    // or outside the face.
    pub(super) fn porch_strip(&self) -> [i64; 4] {
        let ([a, b], h) = (self.door, WALK_WIDTH_MM / 2);
        match self.face {
            DoorFace::Front => [a - h, self.box_lo[1].min(b), a + h, b],
            DoorFace::Right => [a, b - h, self.box_hi[0].max(a), b + h],
            DoorFace::Left => [self.box_lo[0].min(a), b - h, a, b + h],
        }
    }

    // The strip the walk test reads: the porch strip less `DOOR_RECESS_MM` at the door's end.
    fn walk_test_strip(&self) -> [i64; 4] {
        let [mut a0, b0, mut a1, mut b1] = self.porch_strip();
        match self.face {
            DoorFace::Front => b1 = (b1 - DOOR_RECESS_MM).max(b0),
            DoorFace::Right => a0 = (a0 + DOOR_RECESS_MM).min(a1),
            DoorFace::Left => a1 = (a1 - DOOR_RECESS_MM).max(a0),
        }
        [a0, b0, a1, b1]
    }
}

// A fraction (numerator, denominator).
type Fraction = (i128, i128);

// Whether the segment `p q` has a point strictly inside the open rectangle `[a0, b0, a1, b1]`:
// the parameters `s` in `[0, 1]` with every coordinate strictly between its bounds form an open
// interval `(lo, hi)` of fractions; it meets `[0, 1]` when `lo < hi`, `lo < 1` and `hi > 0`.
// Exact in `i128`; an empty rectangle has no inside. O(1).
pub(super) fn crosses_open(p: [i64; 2], q: [i64; 2], r: [i64; 4]) -> bool {
    if r[0] >= r[2] || r[1] >= r[3] {
        return false;
    }
    // bounds as fractions (num, den), den > 0; start with (-inf, +inf) as None
    let (mut lo, mut hi): (Option<Fraction>, Option<Fraction>) = (None, None);
    let less = |x: Fraction, y: Fraction| x.0 * y.1 < y.0 * x.1;
    for c in 0..2 {
        let (p0, dp) = (i128::from(p[c]), i128::from(q[c] - p[c]));
        let (min, max) = (i128::from(r[c]), i128::from(r[c + 2]));
        if dp == 0 {
            if p0 <= min || p0 >= max {
                return false;
            }
            continue;
        }
        // min < p0 + s dp < max: s between (min - p0) / dp and (max - p0) / dp
        let (e0, e1) = ((min - p0, dp), (max - p0, dp));
        let norm = |(n, d): Fraction| if d < 0 { (-n, -d) } else { (n, d) };
        let (e0, e1) = (norm(e0), norm(e1));
        let (l, h) = if less(e0, e1) { (e0, e1) } else { (e1, e0) };
        if lo.is_none_or(|x| less(x, l)) {
            lo = Some(l);
        }
        if hi.is_none_or(|x| less(h, x)) {
            hi = Some(h);
        }
    }
    let (lo, hi) = (lo.unwrap_or((-1, 1)), hi.unwrap_or((2, 1)));
    less(lo, hi) && less(lo, (1, 1)) && less((0, 1), hi)
}

#[cfg(any(test, feature = "test-support"))]
impl HouseInputs {
    // A house of the given inputs, for tests by coordinates; `places` households.
    pub(super) fn of(
        front: [i8; 2],
        box_lo: [i64; 2],
        box_hi: [i64; 2],
        door: [i64; 2],
        face: DoorFace,
        places: u8,
    ) -> HouseInputs {
        // the door back in asset-local metres: the turn is its own inverse up to signs
        let [fx, fz] = front.map(i64::from);
        let [a, b] = door;
        let local = [a * fz - b * fx, -a * fx - b * fz].map(|v| (v as f64 / 1000.0) as f32);
        HouseInputs {
            front,
            box_lo,
            box_hi,
            door,
            face,
            places,
            entrance: Anchor {
                anchor_type: crate::assets::AnchorType::Entrance,
                name: "main".into(),
                position: [local[0], 0.0, local[1]],
                forward: [0.0, 0.0, 1.0],
                width_m: None,
                length_m: None,
                vehicle_class: None,
                exit: None,
                route_in: Vec::new(),
                route_out: Vec::new(),
                stand: None,
                street: None,
                steps: Vec::new(),
            },
            paths: DoorPaths::default(),
        }
    }

    // The same test as `read`'s, on given rings (asset-local millimetres).
    #[cfg(test)]
    pub(super) fn walk_crosses(&self, rings: &[Vec<[i64; 2]>]) -> bool {
        let strip = self.walk_test_strip();
        let fi = self.front.map(i64::from);
        rings.iter().any(|ring| {
            (0..ring.len()).any(|i| {
                let (p, q) = (ring[i], ring[(i + 1) % ring.len()]);
                crosses_open(turn(fi, p), turn(fi, q), strip)
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_segment_crosses_an_open_rectangle_only_through_its_inside() {
        let r = [0, 0, 10, 10];
        assert!(crosses_open([-5, 5], [15, 5], r));
        assert!(crosses_open([5, 5], [5, 6], r));
        assert!(crosses_open([-1, -1], [11, 11], r));
        // on the outline, or outside
        assert!(!crosses_open([0, -5], [0, 15], r));
        assert!(!crosses_open([-5, 10], [15, 10], r));
        assert!(!crosses_open([-5, 0], [0, 5], r));
        assert!(!crosses_open([11, 0], [11, 10], r));
        // touching a corner only
        assert!(!crosses_open([-1, 1], [1, -1], r));
        assert!(!crosses_open([-5, 5], [15, 5], [0, 0, 10, 0]));
    }

    #[test]
    fn the_turn_follows_the_need_frame() {
        // +Z: along = x, back = -z; +X: along = -z, back = -x
        assert_eq!(turn([0, 1], [3, 4]), [3, -4]);
        assert_eq!(turn([1, 0], [3, 4]), [-4, -3]);
        assert_eq!(turn([0, -1], [3, 4]), [-3, 4]);
        assert_eq!(turn([-1, 0], [3, 4]), [4, 3]);
    }
}
