// SPDX-License-Identifier: GPL-3.0-or-later

//! The row house's layout in its recipe rectangle (`docs/parcels.md` section 21.4a, steps 1 to 3
//! and 5 to 8): compact integers, made from the asset's inputs and the court's end alone, so a
//! load makes it again from the saved byte bit for bit. Rectangles are `[a0, b0, a1, b1]` in
//! `R`'s frame, millimetres: `a` along the street from `R`'s left street corner seen from the
//! street, `b` back from its street line.

use super::super::court::{Court, form_run};
use super::super::shops::ShopSurface;
use super::super::{BAND_CLEARANCE_MM, DriveSide, GAP_STEP_MM, PlotForm, SIDE_GAP_MM};
use super::super::{WALK_WIDTH_MM, Walk};
use super::{RowInputs, RowRefusal};
use crate::assets::SiteSurfaceMaterial;
use crate::assets::asset::PlotNeed;

/// A row house's plot, laid out in its recipe rectangle `R`, in integers: 52 bytes. Everything a
/// reader takes is made from it and the asset's inputs (the doors are the asset's,
/// [`RowLayout::door`]); the pose is the need's ([`RowLayout::need`]) on `R`, as section 18.1
/// places a site.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RowLayout {
    // R's size W x D, and where the asset's origin stands in it, [p, q]
    width: i32,
    depth: i32,
    origin: [i32; 2],
    // the building box [a0, Fs, a1, Fs + d], placed
    building: [i32; 4],
    // the court's left edge `a`
    court: i32,
    // the front path's ends along `a`
    path: [i32; 2],
    front: [i8; 2],
    places: u8,
    columns: u8,
    rows: u8,
    entrances: u8,
    end: DriveSide,
    // the setback run's step over the least (round P13r2's ladder): 0 to `MAX_GAP_STEP`
    step: u8,
}

impl RowLayout {
    /// The layout of `row` with its court at `end` of the row (21.4a steps 1 to 3; step 4
    /// places it):
    ///
    /// 1. the shop recipe's court for `m` places, one aisle: `c = min(m, 2)` columns, `r =
    ///    ceil(m / c)` rows, `Wc = 5,000 c + 6,000` wide and `Dc = 3,750 + 2,500 r + 1,250` deep;
    /// 2. the front gap `Fs = Dc`;
    /// 3. across, from the box's left end `x = a - A0`: the box at `[0, w]`; the court flush with
    ///    the row's right end, `x_c = w - Wc`, or its left end, `x_c = 0`; the front path from
    ///    `min(x_c, the first door's a - 600)` to `max(x_c + Wc, the last door's a + 600)`. `R`
    ///    runs from `lo - 2,000` to `hi + 2,000`, `lo` and `hi` the least and greatest of `0`,
    ///    `w`, the court's ends at either end of the row and the doors' walks, so `R`'s size is
    ///    the same for both ends; `D = Fs + d + 2,000`; the asset's origin `p = p0 - A0`, `q = Fs
    ///    - B0`, `p0 = 2,000 - lo`.
    ///
    /// Integers only; O(1). The first rung of the row's ladder ([`Self::of_form`] at the step
    /// 0).
    pub fn make(row: &RowInputs, end: DriveSide) -> RowLayout {
        Self::laid(row, PlotForm::of_side(end))
    }

    /// The layout of `row` in `form` (round P13r2, the row's ladder on a slope): the court at
    /// the form's side's end, its setback run `3,750 + 2,000 step` (`court::form_run`), so the
    /// court, the front gap `Fs` and `R` are `2,000 step` deeper and nothing else moves (`R` as
    /// wide, the box and every door `2,000 step` further from the street line). `None` for a
    /// form a row does not take: [`Walk::Joined`] (a row's court has one gate already). O(1).
    pub fn of_form(row: &RowInputs, form: PlotForm) -> Option<RowLayout> {
        (form.walk() == Walk::Own).then(|| Self::laid(row, form))
    }

    // Steps 1 to 3 in `form`, which the row takes.
    fn laid(row: &RowInputs, form: PlotForm) -> RowLayout {
        let (w, d) = (row.box_hi[0] - row.box_lo[0], row.box_hi[1] - row.box_lo[1]);
        let (columns, rows, court_w, _) = row.court();
        let deeper = GAP_STEP_MM * i64::from(form.step());
        let front_gap = row.front_gap() + deeper;
        let (width, depth) = row.recipe_size();
        let (end, depth) = (form.side(), depth + deeper);
        let [lo, _] = row.across();
        let p0 = SIDE_GAP_MM.max(BAND_CLEARANCE_MM) - lo;
        let court = p0
            + match end {
                DriveSide::Right => w - court_w,
                DriveSide::Left => 0,
            };
        let (first, last) = row.path_ends();
        let (p, q) = (p0 - row.box_lo[0], front_gap - row.box_lo[1]);
        // every input is under a kilometre (`RowInputs::read`), so every value fits `i32`
        let n = |v: i64| v as i32;
        RowLayout {
            width: n(width),
            depth: n(depth),
            origin: [n(p), n(q)],
            building: [n(p0), n(front_gap), n(p0 + w), n(front_gap + d)],
            court: n(court),
            path: [
                n(court.min(p0 + first)),
                n((court + court_w).max(p0 + last)),
            ],
            front: row.front,
            places: row.places,
            columns: columns as u8,
            rows: rows as u8,
            entrances: row.entrances() as u8,
            end,
            step: form.step(),
        }
    }

    /// The layout again from its saved byte: a house's plot form with the own walk
    /// ([`PlotForm::byte`]: the court's end in bit 0, 0 right and 1 left, as the house recipe's
    /// drive side; the setback run's step in bits 2 and 3, round P13r2); a byte with the walk's
    /// bit set or over 15 is refused. Equal to the layout saved, bit for bit, while the asset is
    /// unchanged. O(1).
    pub fn from_saved(byte: u8, row: &RowInputs) -> Result<RowLayout, RowRefusal> {
        (PlotForm::from_byte(byte))
            .and_then(|form| RowLayout::of_form(row, form))
            .ok_or(RowRefusal::BadSaved)
    }

    /// What is saved of the layout beyond its built parcel's rectangle: its form's byte, the
    /// court's end in bit 0 (0 right, 1 left) and the setback run's step in bits 2 and 3; the
    /// first rung's bytes are 0 and 1.
    pub fn saved(&self) -> u8 {
        self.form().byte()
    }

    /// The layout's form: the court's end as the drive side, the own walk, the run's step.
    pub fn form(&self) -> PlotForm {
        PlotForm::new(self.end, Walk::Own, self.step)
    }

    /// The end of the row the court stands at, seen from the street.
    pub fn end(&self) -> DriveSide {
        self.end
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

    /// The front gap `Fs`: from `R`'s street line to the box's front face, the court's depth.
    pub fn front_gap(&self) -> i64 {
        i64::from(self.building[1])
    }

    /// The number of parking places `m`, the households.
    pub fn places(&self) -> u8 {
        self.places
    }

    /// The number of entrances `e`: the main one and the dwellings' the asset states.
    pub fn entrances(&self) -> u8 {
        self.entrances
    }

    /// The court's columns of places `c` and rows `r`.
    pub fn court_size(&self) -> (u8, u8) {
        (self.columns, self.rows)
    }

    // The court as placed: its left edge, columns, rows and the front gap.
    pub(in crate::simulation::parcels::plot) fn court_plan(&self) -> Court {
        Court {
            left: i64::from(self.court),
            columns: self.columns,
            rows: self.rows,
            front_gap: self.front_gap(),
            // the court's own Driveway on the street (a row's court has one aisle, so one gate)
            // at its form's setback run (the least on the first rung, round P13t's first form)
            run: form_run(self.form()),
            lane: None,
        }
    }

    /// The court's extent `[a0, Fs - b, a1, Fs]`: its columns and aisles, from the street side of
    /// its first row to the front face (the aisles run on to the street line). O(1).
    pub fn court(&self) -> [i64; 4] {
        self.court_plan().extent()
    }

    /// The number of aisles, `ceil(c / 2)`, each with its car Driveway.
    pub fn aisles(&self) -> u8 {
        self.court_plan().aisles()
    }

    /// Aisle `g` across the whole depth it is paved: `[a0, 0, a0 + 6,000, Fs]`. O(1).
    pub fn aisle(&self, g: u8) -> [i64; 4] {
        self.court_plan().aisle(g)
    }

    /// Place `i`: the shop recipe's, column `i / r`, row `i % r` counted from the building
    /// outward; `(rect, aisle)`. O(1).
    pub fn place(&self, i: u8) -> ([i64; 4], u8) {
        self.court_plan().place(i)
    }

    /// Place `i`'s anchor: its entry edge's middle on its aisle's side and its forward along `a`
    /// (`-1` or `+1`). O(1).
    pub fn place_anchor(&self, i: u8) -> ([i64; 2], i64) {
        self.court_plan().place_anchor(i)
    }

    /// Aisle `g`'s car Driveway: on `b = 0` at the aisle's middle, pointing in, 6,000 wide;
    /// `([a, b], width)`. O(1).
    pub fn driveway(&self, g: u8) -> ([i64; 2], i64) {
        self.court_plan().driveway(g)
    }

    /// The front path along the row's face, `[a0, Fs - 1,200, a1, Fs]`: over the court's width
    /// and every door's walk. O(1).
    pub fn front_path(&self) -> [i64; 4] {
        let fs = self.front_gap();
        let [a0, a1] = self.path.map(i64::from);
        [a0, fs - WALK_WIDTH_MM, a1, fs]
    }

    /// Door `j` in `R` (`j < e`, the main one 0, the dwellings' in the manifest's order). O(1).
    pub fn door(&self, j: usize, row: &RowInputs) -> [i64; 2] {
        let [p, q] = self.origin.map(i64::from);
        let [a, b] = row.doors[j];
        [p + a, q + b]
    }

    /// The door place `i` is dealt to (step 7, *for review*): the doors in order of their `a`
    /// from the court's end of the row (descending with the court on the right, ascending on the
    /// left; no two doors share an `a`, `RowInputs::read`), place `i` the `(i mod e)`-th of them.
    /// With one entrance every place is the main door's. Not read by the site while the game has
    /// one door a building (round P13r2, [`Self::stop_way`]): the dealing a household's own door
    /// will take. O(1).
    pub fn dwelling_of(&self, i: u8, row: &RowInputs) -> usize {
        let e = row.by_a.len();
        let k = usize::from(i) % e;
        let k = match self.end {
            DriveSide::Right => e - 1 - k,
            DriveSide::Left => k,
        };
        usize::from(row.by_a[k])
    }

    /// The paved surfaces (step 6) in a fixed order, those of zero area left out: the court's
    /// paving, called as the shop recipe lays it (each aisle, a setback surface over `b in [0,
    /// RUN]` and on the pad over `[RUN, Fs - 1,200]`; each column on the pad from its first row
    /// to `Fs - 1,200`; the front path, concrete on the pad, here over [`Self::front_path`]; the
    /// main door's porch), then each dwelling's porch in the manifest's order: concrete, 1,200
    /// wide, from the face to a door standing behind it. O(columns + entrances); writes into
    /// `out` (cleared).
    pub fn surfaces(&self, row: &RowInputs, out: &mut Vec<ShopSurface>) {
        out.clear();
        let path = self.front_path();
        let mut push = |rect: [i64; 4], material, setback, name: &'static str| {
            // the court's front path reaches the main door; the row's reaches every door
            let rect = if name == "front path" { path } else { rect };
            if rect[0] < rect[2] && rect[1] < rect[3] {
                out.push(ShopSurface {
                    rect,
                    material,
                    setback,
                    name,
                });
            }
        };
        self.court_plan().paving(self.door(0, row), &mut push);
        let (fs, h) = (self.front_gap(), WALK_WIDTH_MM / 2);
        for j in 1..row.doors.len() {
            let [a, b] = self.door(j, row);
            push(
                [a - h, fs, a + h, b],
                SiteSurfaceMaterial::Concrete,
                false,
                "porch",
            );
        }
    }

    /// The way of door `j` to the street (step 8), made, not searched: the door, the front
    /// path's middle line `Fs - 600` at the door's `a`, the same line at the middle of the aisle
    /// nearest the door, and that aisle's middle on `b = 0`. Door 0's is the door way. O(aisles).
    pub fn door_way(&self, j: usize, row: &RowInputs) -> [[i64; 2]; 4] {
        self.court_plan().door_way(self.door(j, row))
    }

    /// The stop way of place `i` (step 8), the stop first and the main door last: the place's
    /// middle, its aisle's middle at the place's middle `b`, that aisle's middle on the front
    /// path's line, the door's `a` on that line, the door. **One door a building** (round
    /// P13r2): the game's entrance cache, walk plan and yard ways know one door a building, the
    /// main entrance, so every place's way ends there; the other doors are paved to (the front
    /// path and their porches) but not walked to until a household has its own door
    /// ([`Self::dwelling_of`] then deals the places). O(1).
    pub fn stop_way(&self, i: u8, row: &RowInputs) -> [[i64; 2]; 5] {
        self.court_plan().stop_way(i, self.door(0, row))
    }
}
