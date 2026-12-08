// SPDX-License-Identifier: GPL-3.0-or-later

//! The house's layout in its recipe rectangle (`docs/parcels.md` section 21.3, steps 3 to 7):
//! compact integers, made from the asset's inputs and the drive side alone, so a load makes it
//! again from the saved byte bit for bit. Rectangles are `[a0, b0, a1, b1]` in `R`'s frame,
//! millimetres: `a` along the street from `R`'s left street corner seen from the street, `b`
//! back from its street line.

use super::{
    BAND_CLEARANCE_MM, DoorFace, DriveSide, FRONT_GAP_MM, HouseInputs, LANDING_MM, PLACE_LENGTH_MM,
    PLACE_WIDTH_MM, Refusal, SIDE_GAP_MM, WALK_WIDTH_MM,
};
use crate::assets::SiteSurfaceMaterial;
use crate::assets::asset::PlotNeed;

/// A house's plot, laid out (21.3 steps 3 to 7) in its recipe rectangle `R`, in integers: 48
/// bytes. Everything a reader takes is made from it ([`PlotLayout::to_site`](Self::to_site));
/// the pose is the need's ([`PlotLayout::need`]) on `R`, as section 18.1 places a site.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PlotLayout {
    // R's size W x D, and where the asset's origin stands in it, [p, q]
    width: i32,
    depth: i32,
    origin: [i32; 2],
    // the building box [a0, b0, a1, b1], placed, never mirrored
    building: [i32; 4],
    // the main door
    door: [i32; 2],
    front: [i8; 2],
    side: DriveSide,
    face: DoorFace,
    places: u8,
}

/// A paved surface of the layout: a rectangle in `R`'s frame, millimetres.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlotSurface {
    /// `[a0, b0, a1, b1]`, `a0 < a1`, `b0 < b1`.
    pub rect: [i64; 4],
    /// Asphalt for the drive, concrete for the walk.
    pub material: SiteSurfaceMaterial,
    /// A setback surface: on a ramp from the pad to the road (`BUILD-05`), not on the pad.
    pub setback: bool,
    /// The editor's label.
    pub name: &'static str,
}

impl PlotLayout {
    /// Steps 3 to 7 for the drive on `side` (step 3: the building at `a in [S, S + w]`, the band
    /// at `[S + w, S + w + Bd]`, the origin `p = S - A0`, `q = F - B0`; on the left the band at
    /// `[C, C + Bd]`, the building at `[C + Bd, C + Bd + w]`, `p = W - S - w - A0`). Integers
    /// only; O(1).
    pub fn make(house: &HouseInputs, side: DriveSide) -> PlotLayout {
        let (width, depth) = house.recipe_size();
        let w = house.box_hi[0] - house.box_lo[0];
        let a0 = match side {
            DriveSide::Right => SIDE_GAP_MM,
            DriveSide::Left => BAND_CLEARANCE_MM + house.band_width(),
        };
        let p = a0 - house.box_lo[0];
        let q = FRONT_GAP_MM - house.box_lo[1];
        // every input is under a kilometre (`HouseInputs::read`), so every value fits `i32`
        let n = |v: i64| v as i32;
        PlotLayout {
            width: n(width),
            depth: n(depth),
            origin: [n(p), n(q)],
            building: [
                n(a0),
                n(FRONT_GAP_MM),
                n(a0 + w),
                n(FRONT_GAP_MM + house.box_hi[1] - house.box_lo[1]),
            ],
            door: [n(p + house.door[0]), n(q + house.door[1])],
            front: house.front,
            side,
            face: house.face,
            places: house.places,
        }
    }

    /// The layout again from its saved byte, the drive side (21.3, "Saved"): steps 3 to 7 on the
    /// asset's inputs. Equal to the layout saved, bit for bit, while the asset is unchanged.
    /// O(1).
    pub fn from_saved(byte: u8, house: &HouseInputs) -> Result<PlotLayout, Refusal> {
        DriveSide::from_byte(byte)
            .map(|side| PlotLayout::make(house, side))
            .ok_or(Refusal::BadSaved)
    }

    /// What is saved of the layout beyond its built parcel's rectangle: the drive side's byte.
    pub fn saved(&self) -> u8 {
        self.side.byte()
    }

    /// The drive side.
    pub fn side(&self) -> DriveSide {
        self.side
    }

    /// The plot need the layout stands by: `W x D`, the asset's origin `[p, q]` in it and its
    /// frontage axis. `SavedSite::pose` of `R` with this need is the asset's pose. O(1).
    pub fn need(&self) -> PlotNeed {
        PlotNeed {
            width: i64::from(self.width),
            depth: i64::from(self.depth),
            origin: self.origin.map(i64::from),
            front: self.front,
        }
    }

    /// The building box, placed: `[a0, b0, a1, b1]`.
    pub fn building(&self) -> [i64; 4] {
        self.building.map(i64::from)
    }

    /// The main door's position in `R`.
    pub fn door(&self) -> [i64; 2] {
        self.door.map(i64::from)
    }

    /// The number of parking places.
    pub fn places(&self) -> u8 {
        self.places
    }

    /// The drive's band across the whole depth `[g0, 0, g1, D]`: `Bd = 2,500 m + 500` wide beside
    /// the building on the drive's side. O(1).
    pub fn band(&self) -> [i64; 4] {
        let bd = PLACE_WIDTH_MM * i64::from(self.places) + super::BAND_MARGIN_MM;
        let [k0, _, k1, _] = self.building();
        let (g0, g1) = match self.side {
            DriveSide::Right => (k1, k1 + bd),
            DriveSide::Left => (k0 - bd, k0),
        };
        [g0, 0, g1, i64::from(self.depth)]
    }

    /// The car Driveway (step 3): on `b = 0` at the band's middle, pointing in (`+b`), `Bd` wide;
    /// `([a, b], width)`. O(1).
    pub fn driveway(&self) -> ([i64; 2], i64) {
        let [g0, _, g1, _] = self.band();
        // Bd is even, so the middle is whole
        ([(g0 + g1) / 2, 0], g1 - g0)
    }

    /// Place `k` (step 5): 2,500 by 5,000 across the band, from its low-`a` end on the right
    /// and mirrored on the left, so place 0 stands next to the building on either side; `b in
    /// [F, F + 5,000]`. Its anchor is the middle of its entry edge on `b = F`, forward `+b`. O(1).
    pub fn place(&self, k: u8) -> [i64; 4] {
        let [g0, _, g1, _] = self.band();
        let (f, k) = (FRONT_GAP_MM, i64::from(k));
        let (lo, hi) = (250 + PLACE_WIDTH_MM * k, 250 + PLACE_WIDTH_MM * (k + 1));
        match self.side {
            DriveSide::Right => [g0 + lo, f, g0 + hi, f + PLACE_LENGTH_MM],
            DriveSide::Left => [g1 - hi, f, g1 - lo, f + PLACE_LENGTH_MM],
        }
    }

    /// The door's foot (step 7): where the porch strip from the door meets the box's face; the
    /// door itself when it stands on or outside the face. O(1).
    pub fn foot(&self) -> [i64; 2] {
        let ([a, b], [k0, f, k1, _]) = (self.door(), self.building());
        match self.face {
            DoorFace::Front => [a, b.min(f)],
            DoorFace::Right => [a.max(k1), b],
            DoorFace::Left => [a.min(k0), b],
        }
    }

    /// The paved surfaces (steps 4 and 6), in a fixed order, those of zero area left out:
    ///
    /// - the drive: asphalt over the band, `b in [0, F - E]` a setback surface and `b in
    ///   [F - E, max(F + 5,000, f + 600)]` on the pad, `f` the foot of a side door;
    /// - the porch strip, 1,200 wide, from the door straight along its face's direction to the
    ///   box's face (pad, concrete);
    /// - with a front door, the walk on to `b = 0` (concrete, setback over `[0, F - E]`, pad over
    ///   `[F - E, F]`) and the front path `b in [F - 1,200, F]` from the walk to the band (pad).
    ///
    /// O(1); writes into `out` (cleared), at most six.
    pub fn surfaces(&self, out: &mut Vec<PlotSurface>) {
        out.clear();
        let f = FRONT_GAP_MM;
        let run = f - LANDING_MM;
        let [g0, _, g1, _] = self.band();
        let [ad, bd] = self.door();
        let h = WALK_WIDTH_MM / 2;
        let side_foot = match self.face {
            DoorFace::Front => i64::MIN,
            _ => bd + h,
        };
        let mut push = |rect: [i64; 4], material, setback, name| {
            if rect[0] < rect[2] && rect[1] < rect[3] {
                out.push(PlotSurface {
                    rect,
                    material,
                    setback,
                    name,
                });
            }
        };
        use SiteSurfaceMaterial::{Asphalt, Concrete};
        push([g0, 0, g1, run], Asphalt, true, "drive");
        let pad_end = (f + PLACE_LENGTH_MM).max(side_foot);
        push([g0, run, g1, pad_end], Asphalt, false, "drive pad");
        let [s0, s1, s2, s3] = self.porch();
        push([s0, s1, s2, s3], Concrete, false, "porch");
        if self.face == DoorFace::Front {
            push([ad - h, 0, ad + h, run], Concrete, true, "walk");
            push([ad - h, run, ad + h, f], Concrete, false, "walk pad");
            let path = match self.side {
                DriveSide::Right => [ad + h, f - WALK_WIDTH_MM, g0, f],
                DriveSide::Left => [g1, f - WALK_WIDTH_MM, ad - h, f],
            };
            push(path, Concrete, false, "front path");
        }
    }

    // The porch strip of step 6 in R's frame.
    fn porch(&self) -> [i64; 4] {
        let ([a, b], [k0, f, k1, _]) = (self.door(), self.building());
        let h = WALK_WIDTH_MM / 2;
        match self.face {
            DoorFace::Front => [a - h, b.min(f), a + h, b.max(f)],
            DoorFace::Right => [a.min(k1), b - h, a.max(k1), b + h],
            DoorFace::Left => [a.min(k0), b - h, a.max(k0), b + h],
        }
    }

    /// The door way (step 7), made, not searched: `None` for a front door, whose way is the
    /// straight line walkers keep today (`AssetEntry::door_way`'s `None`); for a side door the
    /// door, its foot, the band's middle at the foot's `b`, the band's middle on `b = 0`. O(1).
    pub fn door_way(&self) -> Option<[[i64; 2]; 4]> {
        if self.face == DoorFace::Front {
            return None;
        }
        let ([mid, _], _) = self.driveway();
        let foot = self.foot();
        Some([self.door(), foot, [mid, foot[1]], [mid, 0]])
    }

    /// The stop way of place `k` (step 7), the stop first and the door last: with a front door
    /// `(a_k, F + 2,500)`, `(a_k, F - 600)`, `(a_d, F - 600)`, the door; with a side door
    /// `(a_k, F + 2,500)`, `(a_k, f)`, the foot, the door. `a_k` is the place's middle. O(1).
    pub fn stop_way(&self, k: u8) -> [[i64; 2]; 4] {
        let [p0, _, p1, _] = self.place(k);
        let ak = (p0 + p1) / 2;
        let f = FRONT_GAP_MM;
        let stop = [ak, f + PLACE_LENGTH_MM / 2];
        let door = self.door();
        match self.face {
            DoorFace::Front => {
                let path = f - WALK_WIDTH_MM / 2;
                [stop, [ak, path], [door[0], path], door]
            }
            _ => {
                let foot = self.foot();
                [stop, [ak, foot[1]], foot, door]
            }
        }
    }

    // The mirror of a rectangle across R's middle, `a -> W - a`, its ends swapped.
    #[cfg(test)]
    pub(super) fn mirrored(&self, r: [i64; 4]) -> [i64; 4] {
        let w = i64::from(self.width);
        [w - r[2], r[1], w - r[0], r[3]]
    }
}
