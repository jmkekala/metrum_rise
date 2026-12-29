// SPDX-License-Identifier: GPL-3.0-or-later

//! The shop's layout in its recipe rectangle (`docs/parcels.md` section 21.4, steps 1 to 3 and 5
//! to 8): compact integers, made from the asset's inputs alone, so a load makes it again bit for
//! bit. Rectangles are `[a0, b0, a1, b1]` in `R`'s frame, millimetres: `a` along the street from
//! `R`'s left street corner seen from the street, `b` back from its street line.

use super::super::court::{Court, across, court_depth, court_extent, court_size, form_run};
use super::super::{
    BAND_CLEARANCE_MM, DriveSide, FRONT_GAP_MM, LANDING_MM, PlotForm, REAR_GAP_MM, Refusal,
    SIDE_GAP_MM, Walk,
};
use super::{AISLE_MM, BAY_LENGTH_MM, BAY_WIDTH_MM, COLUMN_MM, DOCK_REACH_MM, LANE_MM, ShopInputs};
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
    // the loading door [a, b], when `docked`, a door in a recess at its point on the face
    dock: [i32; 2],
    // how far behind that point the bay stands (`PARCEL-87`)
    recess: i32,
    front: [i8; 2],
    places: u8,
    columns: u8,
    rows: u8,
    docked: bool,
    // a forecourt (`PARCEL-83`): the box's street edge on the run, a gate at each of its ends
    forecourt: bool,
    // the form (round P13t): the setback run's step, and with a dock the cars joined to its gate
    form: PlotForm,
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
    /// Integers only; O(1). The first rung of the ladder ([`Self::of_form`] at byte 0).
    pub fn make(shop: &ShopInputs) -> ShopLayout {
        Self::laid(shop, PlotForm::of_side(DriveSide::Right))
    }

    /// The layout of `shop` in `form` (round P13t, `plot::court_ladder`): the setback run
    /// `3,750 + 2,000 step` (the court's ramps and the lane's), and for [`Walk::Joined`] one gate,
    /// the dock lane's: no Driveway an aisle, a cross aisle 6,000 deep on the pad from the run to
    /// the court's rows (the court that much further back), its cars' own routes through the lane
    /// (`Court::route_in`). Steps 1 to 3 as [`Self::make`] with the court's depth
    /// (`court_depth`) for `Dc`, so `R` is as wide and deeper or as deep. `None` for a form a
    /// shop does not take: the left side's bytes, or one gate without a dock. O(1).
    pub fn of_form(shop: &ShopInputs, form: PlotForm) -> Option<ShopLayout> {
        let fits = form.side() == DriveSide::Right
            && (form.walk() == Walk::Own || shop.dock.is_some());
        fits.then(|| Self::laid(shop, form))
    }

    // Steps 1 to 3 in `form`, which the shop takes.
    fn laid(shop: &ShopInputs, form: PlotForm) -> ShopLayout {
        if shop.forecourt.is_some() {
            return Self::laid_forecourt(shop, form);
        }
        let (w, _) = shop.size();
        let (columns, rows) = court_size(shop.places);
        let (court_w, _) = court_extent(columns, rows);
        let court_d = court_depth(rows, form, form.walk() == Walk::Joined);
        let [a0, b0] = shop.box_lo;
        // the lane's ends and the court's left edge from the box's left end
        let (lane, court) = across(
            w,
            court_w,
            shop.door[0] - a0,
            shop.dock.map(|[la, _]| la - a0),
        );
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
        Self::stood(shop, form, (p0, front_gap, width), p0 + court, (columns, rows))
    }

    // Steps 1 to 3 of a forecourt (21.4, "Forecourt variant"): from the left side line the court,
    // one column of all the places and its aisle, then the box, its street edge on the setback
    // run, then the right gate's lane. O(1).
    fn laid_forecourt(shop: &ShopInputs, form: PlotForm) -> ShopLayout {
        let p0 = SIDE_GAP_MM + COLUMN_MM + AISLE_MM;
        let width = p0 + shop.size().0 + AISLE_MM + SIDE_GAP_MM;
        let court = (1, i64::from(shop.places));
        Self::stood(shop, form, (p0, form_run(form), width), SIDE_GAP_MM, court)
    }

    // The layout with the box's left end at `p0` and its front face at `front_gap` in an `R`
    // `width` wide, the court of `columns` by `rows` from `court`. O(1).
    fn stood(
        shop: &ShopInputs,
        form: PlotForm,
        (p0, front_gap, width): (i64, i64, i64),
        court: i64,
        (columns, rows): (i64, i64),
    ) -> ShopLayout {
        let (w, d) = shop.size();
        let [a0, b0] = shop.box_lo;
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
            court: n(court),
            dock,
            recess: n(shop.recess),
            front: shop.front,
            places: shop.places,
            columns: columns as u8,
            rows: rows as u8,
            docked: shop.dock.is_some(),
            forecourt: shop.forecourt.is_some(),
            form,
        }
    }

    /// The layout again from what is saved of it: the built parcel's rectangle and the form's
    /// byte ([`ShopLayout::saved`]; round P13t: 0 is the first rung, round P13e2's layout); a
    /// byte of a form the shop does not take is refused. Equal to the layout saved, bit for bit,
    /// while the asset is unchanged. O(1).
    pub fn from_saved(byte: u8, shop: &ShopInputs) -> Result<ShopLayout, Refusal> {
        PlotForm::from_byte(byte)
            .and_then(|form| ShopLayout::of_form(shop, form))
            .ok_or(Refusal::BadSaved)
    }

    /// The byte a shop's layout keeps where every generated plot keeps one: its form's
    /// ([`PlotForm::byte`]), 0 at the first rung.
    pub fn saved(&self) -> u8 {
        self.form.byte()
    }

    /// The form the layout is laid in.
    pub fn form(&self) -> PlotForm {
        self.form
    }

    /// The setback run: the ramps' length from the street line to the pad. O(1).
    pub fn run(&self) -> i64 {
        form_run(self.form)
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
        self.court_plan().aisles()
    }

    /// Whether the shop has a forecourt: its right gate's lane is [`Self::right_lane`].
    pub fn has_forecourt(&self) -> bool {
        self.forecourt
    }

    // The court as placed: its left edge, columns, rows, the front gap, the run and its one gate.
    // A forecourt's rows end before the door's line: the box's face is the canopy's street edge.
    pub(in crate::simulation::parcels::plot) fn court_plan(&self) -> Court {
        let joined = self.docked && self.form.walk() == Walk::Joined;
        Court {
            left: i64::from(self.court),
            columns: self.columns,
            rows: self.rows,
            front_gap: if self.forecourt { self.door()[1] } else { self.front_gap() },
            run: self.run(),
            lane: joined.then(|| i64::from(self.dock[0])),
        }
    }

    /// Whether the court's cars come in by the dock lane's gate (one gate): no Driveway an aisle,
    /// the cross aisle ([`Self::cross_aisle`]) and each place's own route ([`Self::route_in`]).
    pub fn joined(&self) -> bool {
        self.court_plan().lane.is_some()
    }

    /// With one gate, the cross aisle `[a0, run, a1, run + 6,000]` from the lane to the court's
    /// far end. O(1).
    pub fn cross_aisle(&self) -> Option<[i64; 4]> {
        self.court_plan().cross_aisle()
    }

    /// With one gate, place `i`'s own route in: the waypoints between its gate's road connection
    /// and its stop. O(1).
    pub fn route_in(&self, i: u8) -> Option<[[i64; 2]; 3]> {
        self.court_plan().route_in(i)
    }

    /// With one gate, the door way's rest after [`Self::door_way`]: along the cross aisle and
    /// down the lane to the street. O(1).
    pub fn lane_way(&self) -> Option<[[i64; 2]; 2]> {
        self.court_plan().lane_way()
    }

    /// The court's extent `[a0, Fs - b, a1, Fs]`: its columns and aisles, from the street side of
    /// its first row to the front face (the aisles run on to the street line). O(1).
    pub fn court(&self) -> [i64; 4] {
        self.court_plan().extent()
    }

    /// Aisle `g` across the whole depth it is paved: `[a0, 0, a0 + 6,000, Fs]`. O(1).
    pub fn aisle(&self, g: u8) -> [i64; 4] {
        self.court_plan().aisle(g)
    }

    /// Column `k` of places: `[a0, first row, a0 + 5,000, Fs - FRONT_ROOM]`. O(1).
    pub fn column(&self, k: u8) -> [i64; 4] {
        self.court_plan().column(k)
    }

    /// Place `i`: column `i / r`, row `i % r` counted from the building outward, 2,500 along `b`
    /// by 5,000 along `a`, square to its aisle; `(rect, aisle)`. Its anchor is the middle of its
    /// entry edge on the aisle's side, forward away from the aisle (`-a` in a left column, `+a`
    /// in a right one). O(1).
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

    /// The dock, when the shop has a loading door: the lane `[a - 2,250, 0, a + 2,250, b]` from
    /// the curb to the door `[a, b]`, a door in a recess at its point on the face; its freight
    /// Driveway on `b = 0` at the lane's middle, 4,500 wide; the bay 3,500 by 8,000 against
    /// [`Self::loading_door`], its anchor on its entry edge, forward `+b`, the truck backing in
    /// (`tail_in`). O(1).
    pub fn lane(&self) -> Option<[i64; 4]> {
        let [a, b] = self.dock.map(i64::from);
        self.docked
            .then_some([a - LANE_MM / 2, 0, a + LANE_MM / 2, b])
    }

    /// The loading bay's anchor (its entry edge's middle; forward `+b`), when docked. O(1).
    pub fn bay_anchor(&self) -> Option<[i64; 2]> {
        self.loading_door().map(|[a, b]| [a, b - BAY_LENGTH_MM])
    }

    /// The loading door `[a, b]` as the bay meets it, its far end's middle, when docked: in a
    /// clear recess behind the front face (`PARCEL-87`) the wall clearance before the door. O(1).
    pub fn loading_door(&self) -> Option<[i64; 2]> {
        let [a, b] = self.dock.map(i64::from);
        self.docked.then_some([a, b + i64::from(self.recess)])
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
    ///   the loading door, or to the face before a door in a recess;
    /// - with a forecourt, the right gate's ramp over `[0, RUN]`, the forecourt, one asphalt
    ///   rectangle on the pad from the box's left end to that gate's outer side over `[RUN, b_d -
    ///   1,200]`, `b_d` the door's line, and the front path's part right of the door's walk.
    ///
    /// O(columns); writes into `out` (cleared).
    pub fn surfaces(&self, out: &mut Vec<ShopSurface>) {
        out.clear();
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
        self.court_plan().paving(self.door(), &mut push);
        if let Some([l0, _, l1, lb]) = self.lane() {
            use SiteSurfaceMaterial::Asphalt;
            let run = self.run();
            push([l0, 0, l1, run], Asphalt, true, "lane");
            push([l0, run, l1, lb], Asphalt, false, "lane pad");
        }
        if let Some([g0, _, g1, bd]) = self.right_lane() {
            use SiteSurfaceMaterial::{Asphalt, Concrete};
            let (run, path) = (self.run(), bd - super::super::WALK_WIDTH_MM);
            let walk = self.door()[0] + super::super::WALK_WIDTH_MM / 2;
            push([g0, 0, g1, run], Asphalt, true, "gate");
            push([self.building()[0], run, g1, path], Asphalt, false, "forecourt");
            push([walk, path, g1, bd], Concrete, false, "front path");
        }
    }

    /// The lane joint (step 7a, round P13p, the user's rule of 2026-12-09: one paved area, no
    /// strip of ground between paved pieces): the strip of [`LANE_GAP_MM`](super::LANE_GAP_MM)
    /// between the dock lane and the court, asphalt where the two face each other, appended to
    /// `out` (not cleared) after [`Self::surfaces`]. From the lowest `b` of the court's piece
    /// beside the lane (a column from its first row; an aisle from the street line with a
    /// Driveway an aisle, from the cross aisle's back with one gate, the cross aisle itself
    /// spanning the strip) to the lane's end or the building's face, the nearer; where the
    /// front path reaches into the strip, its part left out. A setback surface on the street
    /// side of the run, on the pad beyond. Nothing else moves: `R`, the places, the bay, the
    /// Driveways and every way stay, and the pad's hull does not grow (the strip lies between
    /// two pad surfaces). Laid apart from step 7, which the industry recipe calls as it is. None
    /// without a dock. O(columns).
    pub fn lane_joint(&self, out: &mut Vec<ShopSurface>) {
        let Some([l0, _, l1, lb]) = self.lane() else {
            return;
        };
        let court = self.court_plan();
        let [c0, _, c1, fs] = court.extent();
        let path = fs - super::super::WALK_WIDTH_MM;
        let h = super::super::WALK_WIDTH_MM / 2;
        let ad = self.door()[0];
        // the strip's ends along a, and the front path's end on the lane's side
        let (x0, x1, right) = if c0 >= l1 { (l1, c0, true) } else { (c1, l0, false) };
        let pieces = (0..court.aisles())
            .map(|g| court.aisle(g))
            .chain((0..self.columns).map(|k| court.column(k)));
        let b_lo = pieces
            .filter(|r| if right { r[0] == x1 } else { r[2] == x0 })
            .map(|r| r[1])
            .min()
            .unwrap_or(path);
        let b_hi = lb.min(fs);
        let run = self.run();
        let top = path.min(b_hi);
        let tail = if right {
            [x0, path, c0.min(ad - h), b_hi]
        } else {
            [c1.max(ad + h), path, x1, b_hi]
        };
        let parts = [
            ([x0, b_lo, x1, run.min(top)], true),
            ([x0, b_lo.max(run), x1, top], false),
            (tail, false),
        ];
        for (rect, setback) in parts {
            if rect[0] < rect[2] && rect[1] < rect[3] {
                out.push(ShopSurface {
                    rect,
                    material: SiteSurfaceMaterial::Asphalt,
                    setback,
                    name: "lane joint",
                });
            }
        }
    }

    /// The recess's paving (step 11a, `PARCEL-87`): asphalt on the pad, the bay's width, from the
    /// front face to the end of a bay that stands behind it, less the paths `paths` to the other
    /// doors that cross it (a door in the recess's side wall), so paved surfaces stay apart and
    /// each path stays whole. Appended to `out` (not cleared), the pieces from the street back: a
    /// path across the whole recess leaves the piece before it and the one behind it, `n` such
    /// paths at most `n + 1` pieces; any other at most three more a path. No piece is dropped,
    /// however thin: the bay stands on paving throughout. Nothing for a bay at the face.
    /// O(paths × pieces); allocates the pieces.
    pub fn recess(&self, paths: &[[i64; 4]], out: &mut Vec<ShopSurface>) {
        let ([a, face], half) = (self.dock.map(i64::from), BAY_WIDTH_MM / 2);
        let end = face + i64::from(self.recess);
        if !self.docked || end <= face {
            return;
        }
        let mut pieces = vec![[a - half, face, a + half, end]];
        for path in paths {
            pieces = pieces.iter().flat_map(|&piece| less(piece, *path)).collect();
        }
        out.extend(pieces.into_iter().map(|rect| ShopSurface {
            rect,
            material: SiteSurfaceMaterial::Asphalt,
            setback: false,
            name: "recess",
        }));
    }

    /// The door way (step 8), made, not searched: the door, the front path's middle line `Fs -
    /// 600` at the door's `a`, the same line at the middle of the aisle nearest the door, and
    /// that aisle's middle on `b = 0`. O(aisles).
    pub fn door_way(&self) -> [[i64; 2]; 4] {
        self.court_plan().door_way(self.door())
    }

    /// The stop way of place `i` (step 8), the stop first and the door last: the place's
    /// middle, its aisle's middle at the place's middle `b`, that aisle's middle on the front
    /// path's line, the door's `a` on that line, the door. O(1).
    pub fn stop_way(&self, i: u8) -> [[i64; 2]; 5] {
        self.court_plan().stop_way(i, self.door())
    }
}

// `r` less `cut`: at most four rectangles, apart, covering the rest: the part before the cut along
// `b`, the parts beside it, the part behind it; `r` itself when the two do not overlap. O(1).
fn less(r: [i64; 4], cut: [i64; 4]) -> impl Iterator<Item = [i64; 4]> {
    let [a0, b0, a1, b1] =
        [r[0].max(cut[0]), r[1].max(cut[1]), r[2].min(cut[2]), r[3].min(cut[3])];
    let parts = if a0 < a1 && b0 < b1 {
        [[r[0], r[1], r[2], b0], [r[0], b0, a0, b1], [a1, b0, r[2], b1], [r[0], b1, r[2], r[3]]]
    } else {
        [r, [0; 4], [0; 4], [0; 4]]
    };
    parts.into_iter().filter(|p| p[0] < p[2] && p[1] < p[3])
}
