// SPDX-License-Identifier: GPL-3.0-or-later

//! The shop's layout in its recipe rectangle (`docs/parcels.md` section 21.4, steps 1 to 3 and 5
//! to 8): compact integers, made from the asset's inputs alone, so a load makes it again bit for
//! bit. Rectangles are `[a0, b0, a1, b1]` in `R`'s frame, millimetres: `a` along the street from
//! `R`'s left street corner seen from the street, `b` back from its street line.

use super::super::{
    BAND_CLEARANCE_MM, FRONT_GAP_MM, LANDING_MM, PLACE_WIDTH_MM, REAR_GAP_MM, Refusal, SIDE_GAP_MM,
    WALK_WIDTH_MM,
};
use super::{
    AISLE_MM, BAY_LENGTH_MM, COLUMN_MM, DOCK_REACH_MM, FRONT_ROOM_MM, LANE_GAP_MM, LANE_MM,
    ROWS_MAX, ShopInputs,
};
use crate::assets::SiteSurfaceMaterial;
use crate::assets::asset::PlotNeed;

/// The setback run: the paving on the street side of it is a ramp to the road (`BUILD-05`), the
/// rest stands on the pad. The house recipe's `F - E`, 3,750 millimetres.
pub const SETBACK_RUN_MM: i64 = FRONT_GAP_MM - LANDING_MM;

/// A shop's plot, laid out in its recipe rectangle `R`, in integers. Everything a reader takes
/// is made from it ([`ShopLayout::to_site`](Self::to_site)); the pose is the need's
/// ([`ShopLayout::need`]) on `R`, as section 18.1 places a site.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ShopLayout {
    // R's size W x D, and where the asset's origin stands in it, [p, q]
    width: i32,
    depth: i32,
    origin: [i32; 2],
    // the building box [a0, b0, a1, b1], placed; b0 is the front gap Fs
    building: [i32; 4],
    // the main door
    door: [i32; 2],
    // the court's left edge `a`
    court: i32,
    // the loading door [a, b], when `docked`
    dock: [i32; 2],
    front: [i8; 2],
    places: u8,
    columns: u8,
    rows: u8,
    docked: bool,
}

/// A paved surface of the layout: a rectangle in `R`'s frame, millimetres.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShopSurface {
    /// `[a0, b0, a1, b1]`, `a0 < a1`, `b0 < b1`.
    pub rect: [i64; 4],
    /// Asphalt for cars and trucks, concrete for feet.
    pub material: SiteSurfaceMaterial,
    /// A setback surface: on a ramp from the pad to the road (`BUILD-05`), not on the pad.
    pub setback: bool,
    /// The editor's label.
    pub name: &'static str,
}

// `ceil(x / y)` for positive integers.
fn ceil_div(x: i64, y: i64) -> i64 {
    (x + y - 1) / y
}

impl ShopLayout {
    /// The layout of `shop` (21.4 steps 1 to 3 and 5 to 8; step 4 places it):
    ///
    /// 1. `c = ceil(m / ROWS_MAX)` columns of places, `r = ceil(m / c)` rows, `ceil(c / 2)`
    ///    aisles; the court `5,000 c + 6,000 ceil(c / 2)` wide, `5,000 + 2,500 r` deep (the
    ///    setback run, the rows, the front room).
    /// 2. The front gap `Fs`: the court's depth; with a dock, at least `DOCK_REACH + B0 - b_l`
    ///    (`b_l` the loading door's `b`), so the lane is `DOCK_REACH` long to the door.
    /// 3. Across, from the box's left end `x = a - p0`: the lane centred on the loading door;
    ///    the court centred on the box (`floor((w - court) / 2)`), or with a dock beside the lane
    ///    on the main door's side, `LANE_GAP` from it. `R` runs from the least of these less 2 m
    ///    to the greatest plus 2 m; `D = Fs + d + 3,000`.
    ///
    /// Integers only; O(1).
    pub fn make(shop: &ShopInputs) -> ShopLayout {
        let (w, d) = shop.size();
        let m = i64::from(shop.places);
        let columns = ceil_div(m, ROWS_MAX);
        let rows = ceil_div(m, columns);
        let court_w = COLUMN_MM * columns + AISLE_MM * ceil_div(columns, 2);
        let court_d = SETBACK_RUN_MM + PLACE_WIDTH_MM * rows + FRONT_ROOM_MM;
        let [a0, b0] = shop.box_lo;
        // the lane's ends and the court's left edge from the box's left end
        let (lane, court) = match shop.dock {
            None => (None, (w - court_w).div_euclid(2)),
            Some([la, _]) => {
                let (xl, xd) = (la - a0, shop.door[0] - a0);
                let (l0, l1) = (xl - LANE_MM / 2, xl + LANE_MM / 2);
                let court = if xd >= xl {
                    l1 + LANE_GAP_MM
                } else {
                    l0 - LANE_GAP_MM - court_w
                };
                (Some((l0, l1)), court)
            }
        };
        let front_gap = match shop.dock {
            None => court_d,
            Some([_, lb]) => court_d.max(DOCK_REACH_MM + b0 - lb),
        };
        let (mut lo, mut hi) = (court.min(0), (court + court_w).max(w));
        if let Some((l0, l1)) = lane {
            (lo, hi) = (lo.min(l0), hi.max(l1));
        }
        // the box's left end in R: S from the side line, or C from paving, the larger reach
        let p0 = SIDE_GAP_MM.max(BAND_CLEARANCE_MM) - lo;
        let width = p0 + hi + SIDE_GAP_MM.max(BAND_CLEARANCE_MM);
        let depth = front_gap + d + REAR_GAP_MM;
        let (p, q) = (p0 - a0, front_gap - b0);
        // every input is under a kilometre (`ShopInputs::read`), so every value fits `i32`
        let n = |v: i64| v as i32;
        let dock = shop.dock.map_or([0, 0], |[la, lb]| [n(p + la), n(q + lb)]);
        ShopLayout {
            width: n(width),
            depth: n(depth),
            origin: [n(p), n(q)],
            building: [n(p0), n(front_gap), n(p0 + w), n(front_gap + d)],
            door: [n(p + shop.door[0]), n(q + shop.door[1])],
            court: n(p0 + court),
            dock,
            front: shop.front,
            places: shop.places,
            columns: columns as u8,
            rows: rows as u8,
            docked: shop.dock.is_some(),
        }
    }

    /// The layout again from what is saved of it: nothing beyond the built parcel's rectangle,
    /// since a shop's layout chooses nothing. Where the wiring keeps the house recipe's one byte
    /// for every generated plot, a shop's is 0 ([`ShopLayout::saved`]); any other byte is
    /// refused. Equal to the layout saved, bit for bit, while the asset is unchanged. O(1).
    pub fn from_saved(byte: u8, shop: &ShopInputs) -> Result<ShopLayout, Refusal> {
        (byte == 0)
            .then(|| ShopLayout::make(shop))
            .ok_or(Refusal::BadSaved)
    }

    /// The byte a shop's layout keeps where every generated plot keeps one: always 0.
    pub fn saved(&self) -> u8 {
        0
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

    /// The building box, placed: `[a0, Fs, a1, Fs + d]`.
    pub fn building(&self) -> [i64; 4] {
        self.building.map(i64::from)
    }

    /// The front gap `Fs`: from `R`'s street line to the box's front face.
    pub fn front_gap(&self) -> i64 {
        i64::from(self.building[1])
    }

    /// The main door's position in `R`.
    pub fn door(&self) -> [i64; 2] {
        self.door.map(i64::from)
    }

    /// The number of parking places `m`.
    pub fn places(&self) -> u8 {
        self.places
    }

    /// The court's columns of places `c` and rows `r`.
    pub fn court_size(&self) -> (u8, u8) {
        (self.columns, self.rows)
    }

    /// The number of aisles, `ceil(c / 2)`, each with its car Driveway.
    pub fn aisles(&self) -> u8 {
        self.columns.div_ceil(2)
    }

    /// The court's extent `[a0, Fs - b, a1, Fs]`: its columns and aisles, from the street side of
    /// its first row to the front face (the aisles run on to the street line). O(1).
    pub fn court(&self) -> [i64; 4] {
        let c = i64::from(self.columns);
        let w = COLUMN_MM * c + AISLE_MM * ceil_div(c, 2);
        let a0 = i64::from(self.court);
        [a0, self.first_row(), a0 + w, self.front_gap()]
    }

    // The street side of the court's first row: the rows end `FRONT_ROOM` before the face.
    fn first_row(&self) -> i64 {
        self.front_gap() - FRONT_ROOM_MM - PLACE_WIDTH_MM * i64::from(self.rows)
    }

    // Column `k`'s group start, and whether it is its group's right column: groups of
    // [column, aisle, column] from the court's left edge, the last of an odd count [column,
    // aisle].
    fn group_of(&self, k: u8) -> (i64, bool) {
        let width = 2 * COLUMN_MM + AISLE_MM;
        (i64::from(self.court) + width * i64::from(k / 2), k % 2 == 1)
    }

    /// Aisle `g` across the whole depth it is paved: `[a0, 0, a0 + 6,000, Fs]`. O(1).
    pub fn aisle(&self, g: u8) -> [i64; 4] {
        let (x, _) = self.group_of(2 * g);
        [x + COLUMN_MM, 0, x + COLUMN_MM + AISLE_MM, self.front_gap()]
    }

    /// Column `k` of places: `[a0, first row, a0 + 5,000, Fs - FRONT_ROOM]`. O(1).
    pub fn column(&self, k: u8) -> [i64; 4] {
        let (x, right) = self.group_of(k);
        let a0 = if right { x + COLUMN_MM + AISLE_MM } else { x };
        [
            a0,
            self.first_row(),
            a0 + COLUMN_MM,
            self.front_gap() - FRONT_ROOM_MM,
        ]
    }

    /// Place `i`: column `i / r`, row `i % r` counted from the building outward, 2,500 along `b`
    /// by 5,000 along `a`, square to its aisle; `(rect, aisle)`. Its anchor is the middle of its
    /// entry edge on the aisle's side, forward away from the aisle (`-a` in a left column, `+a`
    /// in a right one). O(1).
    pub fn place(&self, i: u8) -> ([i64; 4], u8) {
        let (k, row) = (i / self.rows, i64::from(i % self.rows));
        let [a0, _, a1, end] = self.column(k);
        let b1 = end - PLACE_WIDTH_MM * row;
        ([a0, b1 - PLACE_WIDTH_MM, a1, b1], k / 2)
    }

    /// Place `i`'s anchor: its entry edge's middle on its aisle's side and its forward along `a`
    /// (`-1` or `+1`). O(1).
    pub fn place_anchor(&self, i: u8) -> ([i64; 2], i64) {
        let ([a0, b0, a1, b1], aisle) = self.place(i);
        let [g0, ..] = self.aisle(aisle);
        let mid = (b0 + b1) / 2;
        if a1 <= g0 {
            ([a1, mid], -1)
        } else {
            ([a0, mid], 1)
        }
    }

    /// Aisle `g`'s car Driveway: on `b = 0` at the aisle's middle, pointing in, 6,000 wide;
    /// `([a, b], width)`. O(1).
    pub fn driveway(&self, g: u8) -> ([i64; 2], i64) {
        let [a0, _, a1, _] = self.aisle(g);
        ([(a0 + a1) / 2, 0], AISLE_MM)
    }

    /// The dock, when the shop has a loading door: the lane `[a - 2,250, 0, a + 2,250, b]` from
    /// the curb to the door `[a, b]`; its freight Driveway on `b = 0` at the lane's middle,
    /// 4,500 wide; the bay 3,500 by 8,000 against the door, its anchor on its entry edge
    /// `[a, b - 8,000]`, forward `+b`, the truck backing in (`tail_in`). O(1).
    pub fn lane(&self) -> Option<[i64; 4]> {
        let [a, b] = self.dock.map(i64::from);
        self.docked
            .then_some([a - LANE_MM / 2, 0, a + LANE_MM / 2, b])
    }

    /// The loading bay's anchor (its entry edge's middle; forward `+b`), when docked. O(1).
    pub fn bay_anchor(&self) -> Option<[i64; 2]> {
        let [a, b] = self.dock.map(i64::from);
        self.docked.then_some([a, b - BAY_LENGTH_MM])
    }

    /// The loading door `[a, b]`, when docked. O(1).
    pub fn loading_door(&self) -> Option<[i64; 2]> {
        self.docked.then_some(self.dock.map(i64::from))
    }

    // The middle of the aisle nearest the main door along `a`; the lower on a tie.
    fn door_aisle_middle(&self) -> i64 {
        let ad = self.door()[0];
        (0..self.aisles())
            .map(|g| self.driveway(g).0[0])
            .min_by_key(|&mid| ((mid - ad).abs(), mid))
            .unwrap_or(ad)
    }

    /// The paved surfaces (step 7) in a fixed order, those of zero area left out:
    ///
    /// - each aisle: asphalt, a setback surface over `b in [0, RUN]`, on the pad over `[RUN,
    ///   Fs - 1,200]`;
    /// - each column: asphalt on the pad from its first row to `Fs - 1,200`;
    /// - the front path: concrete on the pad, `b in [Fs - 1,200, Fs]`, over the court's width and
    ///   on to the door's walk;
    /// - the porch: concrete, 1,200 wide, from the face to a door standing behind it;
    /// - the dock lane: asphalt, a setback surface over `[0, RUN]`, on the pad over `[RUN, b]` to
    ///   the loading door.
    ///
    /// O(columns); writes into `out` (cleared).
    pub fn surfaces(&self, out: &mut Vec<ShopSurface>) {
        out.clear();
        let fs = self.front_gap();
        let path = fs - WALK_WIDTH_MM;
        let mut push = |rect: [i64; 4], material, setback, name| {
            if rect[0] < rect[2] && rect[1] < rect[3] {
                out.push(ShopSurface {
                    rect,
                    material,
                    setback,
                    name,
                });
            }
        };
        use SiteSurfaceMaterial::{Asphalt, Concrete};
        for g in 0..self.aisles() {
            let [a0, _, a1, _] = self.aisle(g);
            push([a0, 0, a1, SETBACK_RUN_MM], Asphalt, true, "aisle");
            push([a0, SETBACK_RUN_MM, a1, path], Asphalt, false, "aisle pad");
        }
        for k in 0..self.columns {
            let [a0, b0, a1, _] = self.column(k);
            push([a0, b0, a1, path], Asphalt, false, "places");
        }
        let [c0, _, c1, _] = self.court();
        let ([ad, bd], h) = (self.door(), WALK_WIDTH_MM / 2);
        push(
            [c0.min(ad - h), path, c1.max(ad + h), fs],
            Concrete,
            false,
            "front path",
        );
        push([ad - h, fs, ad + h, bd], Concrete, false, "porch");
        if let Some([l0, _, l1, lb]) = self.lane() {
            push([l0, 0, l1, SETBACK_RUN_MM], Asphalt, true, "lane");
            push([l0, SETBACK_RUN_MM, l1, lb], Asphalt, false, "lane pad");
        }
    }

    /// The door way (step 8), made, not searched: the door, the front path's middle line `Fs -
    /// 600` at the door's `a`, the same line at the middle of the aisle nearest the door, and
    /// that aisle's middle on `b = 0`. O(aisles).
    pub fn door_way(&self) -> [[i64; 2]; 4] {
        let (door, mid) = (self.door(), self.door_aisle_middle());
        let path = self.front_gap() - WALK_WIDTH_MM / 2;
        [door, [door[0], path], [mid, path], [mid, 0]]
    }

    /// The stop way of place `i` (step 8), the stop first and the door last: the place's
    /// middle, its aisle's middle at the place's middle `b`, that aisle's middle on the front
    /// path's line, the door's `a` on that line, the door. O(1).
    pub fn stop_way(&self, i: u8) -> [[i64; 2]; 5] {
        let ([a0, b0, a1, b1], g) = self.place(i);
        let (mid, bm) = (self.driveway(g).0[0], (b0 + b1) / 2);
        let path = self.front_gap() - WALK_WIDTH_MM / 2;
        let door = self.door();
        [
            [(a0 + a1) / 2, bm],
            [mid, bm],
            [mid, path],
            [door[0], path],
            door,
        ]
    }
}
