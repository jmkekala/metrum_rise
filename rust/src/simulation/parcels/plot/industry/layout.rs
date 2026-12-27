// SPDX-License-Identifier: GPL-3.0-or-later

//! The factory's layout in its recipe rectangle (`docs/parcels.md` section 21.4, "Industry",
//! steps 1 to 3 and 5 to 8): compact integers, made from the asset's inputs alone, so a load makes
//! it again bit for bit. Rectangles are `[a0, b0, a1, b1]` in `R`'s frame, millimetres: `a` along
//! the street from `R`'s left street corner seen from the street, `b` back from its street line.

use super::super::court::{Court, across, court_depth, court_extent, court_size, form_run};
use super::super::shops::{
    AISLE_MM, BAY_LENGTH_MM, BAY_WIDTH_MM, DOCK_REACH_MM, LANE_MM, ShopSurface,
};
use super::super::{BAND_CLEARANCE_MM, DriveSide, PlotForm, Refusal, SIDE_GAP_MM, Walk};
use super::{
    APRON_MM, APRON_REACH_MM, GATE_OFFSET_MM, IndustryInputs, TRUCK_LEAD_MM, TURN_ENVELOPE_MM,
    back_yard,
};
use crate::assets::SiteSurfaceMaterial;
use crate::assets::asset::PlotNeed;

/// A factory's plot, laid out in its recipe rectangle `R`, in integers. Everything a reader
/// takes is made from it ([`IndustryLayout::to_site`](Self::to_site)); the pose is the need's
/// ([`IndustryLayout::need`]) on `R`, as section 18.1 places a site.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct IndustryLayout {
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
    // the loading doors [a, b] on the front, the left and the right face, each at its face
    doors: [Option<[i32; 2]>; 3],
    // how far behind its point on the face the front door's bay stands (`PARCEL-93`)
    recess: i32,
    front: [i8; 2],
    places: u8,
    columns: u8,
    rows: u8,
    // the form (round P13t): the setback run's step, and with one dock the cars joined to its gate
    form: PlotForm,
}

/// The face of the building box a loading door opens on, seen from the street.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DockFace {
    /// The front face: the shop recipe's dock lane, straight from the curb to the door.
    Front,
    /// The left face: an apron on the building's left.
    Left,
    /// The right face: an apron on the building's right.
    Right,
}

/// One loading door's dock in `R`, millimetres: what the truck drives on and what the lot proof
/// proves. The truck's way is stage A's: the gate's road connection, `approach` one truck lead
/// inside the gate, `aisle_point` one lead before the bay, the stop at the bay's middle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct IndustryDock {
    /// The face the loading door opens on.
    pub face: DockFace,
    /// The loading door as the bay meets it: the bay's far end, its middle. In a clear recess
    /// behind the front face (`PARCEL-93`) the point the wall clearance before the door, else the
    /// door's point on the face.
    pub door: [i64; 2],
    /// The freight Driveway's point on `b = 0`, pointing in, [`LANE_MM`] wide.
    pub gate: [i64; 2],
    /// The lane from the curb: [`LANE_MM`] wide centred on the gate, to the front face or to the
    /// yard's street side (a side face).
    pub lane: [i64; 4],
    /// A side face's yard: from the box's face to the envelope's far side along `a`, the
    /// envelope's depth along `b`. `None` on the front face.
    pub yard: Option<[i64; 4]>,
    /// The loading bay, 3,500 by 8,000, square to the face, against the door.
    pub bay: [i64; 4],
    /// The bay's anchor: the middle of its entry edge.
    pub entry: [i64; 2],
    /// The bay's direction, from its entry edge to the door: a unit axis.
    pub forward: [i64; 2],
    /// The truck's approach: one lead inside the gate.
    pub approach: [i64; 2],
    /// The point the lot proof derives one lead before the bay; on a side face the truck turns
    /// there, in the envelope centred on it.
    pub aisle_point: [i64; 2],
}

impl IndustryDock {
    // The dock of a loading door `[a, b]` on `face`, the box's face beside it at `face_a` (a
    // side face's yard reaches back to it). `recess` moves the front face's bay, its anchor and
    // the aisle point derived from it straight in, and nothing else; 0 on a side face. O(1).
    fn of(face: DockFace, [a, b]: [i64; 2], face_a: i64, recess: i64) -> IndustryDock {
        let (hl, hw, he) = (LANE_MM / 2, BAY_WIDTH_MM / 2, TURN_ENVELOPE_MM / 2);
        // the bay's direction toward the door, and the gate's `a`
        let (forward, ga) = match face {
            DockFace::Front => ([0, 1], a),
            DockFace::Left => ([1, 0], a - GATE_OFFSET_MM),
            DockFace::Right => ([-1, 0], a + GATE_OFFSET_MM),
        };
        let end = b + recess;
        let back = |d: i64| [a - forward[0] * d, end - forward[1] * d];
        let entry = back(BAY_LENGTH_MM);
        let bay = match face {
            DockFace::Front => [a - hw, end - BAY_LENGTH_MM, a + hw, end],
            DockFace::Left => [a - BAY_LENGTH_MM, b - hw, a, b + hw],
            DockFace::Right => [a, b - hw, a + BAY_LENGTH_MM, b + hw],
        };
        let (lane_end, yard) = match face {
            DockFace::Front => (b, None),
            DockFace::Left => (b - he, Some([a - APRON_REACH_MM, b - he, face_a, b + he])),
            DockFace::Right => (b - he, Some([face_a, b - he, a + APRON_REACH_MM, b + he])),
        };
        IndustryDock {
            face,
            door: [a, end],
            gate: [ga, 0],
            lane: [ga - hl, 0, ga + hl, lane_end],
            yard,
            bay,
            entry,
            forward,
            approach: [ga, TRUCK_LEAD_MM],
            aisle_point: back(BAY_LENGTH_MM + TRUCK_LEAD_MM),
        }
    }
}

impl IndustryLayout {
    /// The layout of `factory` (21.4 "Industry", steps 1 to 3 and 5 to 8; step 4 places it):
    ///
    /// 1. The court's size: the shop recipe's step 1.
    /// 2. The front gap `Fs`: the court's depth; with a front loading door at least
    ///    `DOCK_REACH + B0 - b_l` (the shop recipe's); with a side door at least `RUN + 4,225 + B0
    ///    - b_l`, so its yard starts at the setback run.
    /// 3. Across, from the box's left end: the shop recipe's rule (the court centred on the box,
    ///    or beside a front lane on the main door's side); then the court's right end kept at or
    ///    left of the box's right end when the right face has a door, and its left end at or
    ///    right of the box's left end when the left face has one. `R` runs 2 m beyond the least
    ///    and the greatest of the box with its [`APRON_MM`] apron on each side, the court, a front
    ///    lane and each side yard's far side ([`APRON_REACH_MM`] from its door); `D` is `Fs + d`,
    ///    the back yard (`back_yard`) and 2 m, or 2 m behind a side yard reaching further back
    ///    (round P13n).
    ///
    /// Integers only; O(1). The first rung of the ladder ([`Self::of_form`] at byte 0).
    pub fn make(factory: &IndustryInputs) -> IndustryLayout {
        Self::laid(factory, PlotForm::of_side(DriveSide::Right))
    }

    /// The layout of `factory` in `form` (round P13t, `plot::court_ladder`): the setback run
    /// `3,750 + 2,000 step` (the court's ramps and each lane's), and for [`Walk::Joined`] one
    /// gate, the dock's: no Driveway an aisle, a cross aisle 6,000 deep on the pad from the run
    /// to the court's rows (the court that much further back), its cars' own routes through the
    /// lane; a side door's yard then starts behind the cross aisle. Steps 1 to 3 as
    /// [`Self::make`] with the court's depth (`court_depth`) and the run, so `R` is as wide and
    /// deeper or as deep. `None` for a form a factory does not take: the left side's bytes, or
    /// one gate without exactly one dock. O(1).
    pub fn of_form(factory: &IndustryInputs, form: PlotForm) -> Option<IndustryLayout> {
        let sides = factory.sides.iter().flatten().count();
        let docks = usize::from(factory.main.dock.is_some()) + sides;
        let fits = form.side() == DriveSide::Right && (form.walk() == Walk::Own || docks == 1);
        fits.then(|| Self::laid(factory, form))
    }

    // Steps 1 to 3 in `form`, which the factory takes.
    fn laid(factory: &IndustryInputs, form: PlotForm) -> IndustryLayout {
        let shop = &factory.main;
        let (w, d) = shop.size();
        let (columns, rows) = court_size(shop.places);
        let (court_w, _) = court_extent(columns, rows);
        let joined = form.walk() == Walk::Joined;
        let court_d = court_depth(rows, form, joined);
        // a side yard's street side: at the run, or behind the cross aisle with one gate
        let yard_from = form_run(form) + if joined { AISLE_MM } else { 0 };
        let [a0, b0] = shop.box_lo;
        let [left, right] = factory.sides;
        let (lane, mut court) = across(
            w,
            court_w,
            shop.door[0] - a0,
            shop.dock.map(|[la, _]| la - a0),
        );
        // off the faces an apron stands beside (`IndustryInputs::read` refuses a court wider
        // than the box with both)
        if right.is_some() {
            court = court.min(w - court_w);
        }
        if left.is_some() {
            court = court.max(0);
        }
        // with one gate, the court at the end of the box nearest the side yard's lane (round
        // P13t): the cross aisle, the pad's paving nearest the street, then reaches least far
        // from the gate, so the pad stands within the climbing street's reach of both
        if joined {
            match (left, right) {
                (Some(_), None) => court = 0,
                (None, Some(_)) => court = w - court_w,
                _ => {}
            }
        }
        let half_envelope = TURN_ENVELOPE_MM / 2;
        let mut front_gap = court_d;
        if let Some([_, lb]) = shop.dock {
            front_gap = front_gap.max(DOCK_REACH_MM + b0 - lb);
        }
        for [_, lb] in factory.sides.iter().flatten() {
            front_gap = front_gap.max(yard_from + half_envelope + b0 - lb);
        }
        // the apron along each side face (a side yard reaches further)
        let (mut lo, mut hi) = (court.min(-APRON_MM), (court + court_w).max(w + APRON_MM));
        if let Some((l0, l1)) = lane {
            (lo, hi) = (lo.min(l0), hi.max(l1));
        }
        if let Some([la, _]) = left {
            lo = lo.min(la - a0 - APRON_REACH_MM);
        }
        if let Some([la, _]) = right {
            hi = hi.max(la - a0 + APRON_REACH_MM);
        }
        // 2 m of land beyond every paving and the walls: the pad's tie-in inset
        let margin = SIDE_GAP_MM.max(BAND_CLEARANCE_MM);
        let p0 = margin - lo;
        let width = p0 + hi + margin;
        // the back yard behind the box, and 2 m of land behind it
        let mut depth = front_gap + d + back_yard(form) + margin;
        for [_, lb] in factory.sides.iter().flatten() {
            depth = depth.max(front_gap + lb - b0 + half_envelope + margin);
        }
        let (p, q) = (p0 - a0, front_gap - b0);
        // every input is under a kilometre (`IndustryInputs::read`), so every value fits `i32`
        let n = |v: i64| v as i32;
        let at = |door: Option<[i64; 2]>| door.map(|[a, b]| [n(p + a), n(q + b)]);
        IndustryLayout {
            width: n(width),
            depth: n(depth),
            origin: [n(p), n(q)],
            building: [n(p0), n(front_gap), n(p0 + w), n(front_gap + d)],
            door: [n(p + shop.door[0]), n(q + shop.door[1])],
            court: n(p0 + court),
            doors: [at(shop.dock), at(left), at(right)],
            recess: n(shop.recess),
            front: shop.front,
            places: shop.places,
            columns: columns as u8,
            rows: rows as u8,
            form,
        }
    }

    /// The layout again from what is saved of it: the built parcel's rectangle and the form's
    /// byte ([`IndustryLayout::saved`]; round P13t: 0 is the first rung, round P13g2's layout);
    /// a byte of a form the factory does not take is refused. Equal to the layout saved, bit for
    /// bit, while the asset is unchanged. O(1).
    pub fn from_saved(byte: u8, factory: &IndustryInputs) -> Result<IndustryLayout, Refusal> {
        PlotForm::from_byte(byte)
            .and_then(|form| IndustryLayout::of_form(factory, form))
            .ok_or(Refusal::BadSaved)
    }

    /// The byte a factory's layout keeps where every generated plot keeps one: its form's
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

    // The court as placed: its left edge, columns, rows, the front gap, the run and its one gate
    // (the one dock's gate).
    pub(in crate::simulation::parcels::plot) fn court_plan(&self) -> Court {
        let joined = self.form.walk() == Walk::Joined && self.dock_count() == 1;
        Court {
            left: i64::from(self.court),
            columns: self.columns,
            rows: self.rows,
            front_gap: self.front_gap(),
            run: self.run(),
            lane: joined.then(|| self.docks().next().map_or(0, |dock| dock.gate[0])),
        }
    }

    /// Whether the court's cars come in by the dock's gate (one gate): no Driveway an aisle, the
    /// cross aisle ([`Self::cross_aisle`]) and each place's own route ([`Self::route_in`]).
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

    /// The number of aisles, `ceil(c / 2)`, each with its car Driveway.
    pub fn aisles(&self) -> u8 {
        self.court_plan().aisles()
    }

    /// The court's extent `[a0, Fs - b, a1, Fs]` (the shop recipe's). O(1).
    pub fn court(&self) -> [i64; 4] {
        self.court_plan().extent()
    }

    /// Aisle `g`: `[a0, 0, a0 + 6,000, Fs]` (the shop recipe's). O(1).
    pub fn aisle(&self, g: u8) -> [i64; 4] {
        self.court_plan().aisle(g)
    }

    /// Column `k` of places (the shop recipe's). O(1).
    pub fn column(&self, k: u8) -> [i64; 4] {
        self.court_plan().column(k)
    }

    /// Place `i` and its aisle (the shop recipe's): column `i / r`, row `i % r` from the
    /// building outward. O(1).
    pub fn place(&self, i: u8) -> ([i64; 4], u8) {
        self.court_plan().place(i)
    }

    /// Place `i`'s anchor: its entry edge's middle on its aisle's side and its forward along `a`
    /// (`-1` or `+1`). O(1).
    pub fn place_anchor(&self, i: u8) -> ([i64; 2], i64) {
        self.court_plan().place_anchor(i)
    }

    /// Aisle `g`'s car Driveway: on `b = 0` at the aisle's middle, pointing in, 6,000 wide. O(1).
    pub fn driveway(&self, g: u8) -> ([i64; 2], i64) {
        self.court_plan().driveway(g)
    }

    /// The docks in a fixed order, the order of their gates and bays among the anchors: the
    /// front face's, else the left face's, then the right face's. At most two; O(1) each, no
    /// allocation.
    pub fn docks(&self) -> impl Iterator<Item = IndustryDock> + '_ {
        let [a0, _, a1, _] = self.building();
        [
            (DockFace::Front, a0),
            (DockFace::Left, a0),
            (DockFace::Right, a1),
        ]
        .into_iter()
        .zip(self.doors)
        .filter_map(|((face, face_a), door)| {
            let recess = if face == DockFace::Front { i64::from(self.recess) } else { 0 };
            door.map(|d| IndustryDock::of(face, d.map(i64::from), face_a, recess))
        })
    }

    /// The number of docks.
    pub fn dock_count(&self) -> usize {
        self.doors.iter().flatten().count()
    }

    /// The yard (step 7, round P13n): one rectangle of asphalt on the pad, `[lo, f, hi, E]`,
    /// from the street side of the court's rows `f` to the back yard's far side `E` (the box's
    /// back face and `back_yard`), across from the least to the greatest end of every paving
    /// and of the box with its [`APRON_MM`] apron on each side face. It holds the box itself, so
    /// every face and every door, stated or not, stands on paving. O(columns).
    pub fn yard(&self) -> [i64; 4] {
        let [x0, _, x1, back] = self.building();
        let (mut lo, mut hi) = (x0 - APRON_MM, x1 + APRON_MM);
        let [c0, first_row, c1, _] = self.court();
        (lo, hi) = (lo.min(c0), hi.max(c1));
        for dock in self.docks() {
            let [l0, _, l1, _] = dock.lane;
            let [y0, _, y1, _] = dock.yard.unwrap_or(dock.lane);
            (lo, hi) = (lo.min(l0).min(y0), hi.max(l1).max(y1));
        }
        [lo, first_row, hi, back + back_yard(self.form)]
    }

    /// The paved surfaces (step 7) in a fixed order, none overlapping, those of zero area left
    /// out: the setback surfaces over `b in [0, RUN]` (the court's aisles, the shop recipe's,
    /// then each dock's lane, in [`IndustryLayout::docks`]' order); the asphalt on the pad, named
    /// `yard`: the union of the court's asphalt on the pad (each aisle, each column, a cross
    /// aisle), each dock's lane on the pad and side face's turning yard, and the yard
    /// ([`Self::yard`]), less the concrete, cut by `cover`; the concrete: the front path and the
    /// porch (the shop recipe's). One connected paved area reaching the street at every gate (the
    /// user's rule of 2026-12-09). O(columns^2 log columns); writes into `out` (cleared).
    pub fn surfaces(&self, out: &mut Vec<ShopSurface>) {
        use SiteSurfaceMaterial::Asphalt;
        out.clear();
        let (mut asphalt, mut concrete) = (vec![self.yard()], Vec::new());
        let mut push = |rect: [i64; 4], material, setback, name| {
            if rect[0] >= rect[2] || rect[1] >= rect[3] {
                return;
            }
            let surface = ShopSurface {
                rect,
                material,
                setback,
                name,
            };
            match (setback, material) {
                (true, _) => out.push(surface),
                (false, Asphalt) => asphalt.push(rect),
                (false, _) => concrete.push(surface),
            }
        };
        self.court_plan().paving(self.door(), &mut push);
        let run = self.run();
        for dock in self.docks() {
            let [l0, _, l1, end] = dock.lane;
            push([l0, 0, l1, run], Asphalt, true, "lane");
            push([l0, run, l1, end], Asphalt, false, "lane pad");
            if let Some(yard) = dock.yard {
                push(yard, Asphalt, false, "apron");
            }
        }
        let holes: Vec<[i64; 4]> = concrete.iter().map(|s| s.rect).collect();
        let mut pieces = Vec::new();
        cover(&asphalt, &holes, &mut pieces);
        out.extend(pieces.into_iter().map(|rect| ShopSurface {
            rect,
            material: Asphalt,
            setback: false,
            name: "yard",
        }));
        out.extend(concrete);
    }

    /// The door way (step 8, the shop recipe's): along the front path and down the aisle nearest
    /// the door. O(aisles).
    pub fn door_way(&self) -> [[i64; 2]; 4] {
        self.court_plan().door_way(self.door())
    }

    /// The stop way of place `i` (step 8, the shop recipe's), the stop first and the door last.
    /// O(1).
    pub fn stop_way(&self, i: u8) -> [[i64; 2]; 5] {
        self.court_plan().stop_way(i, self.door())
    }
}

// The union of the rectangles `paved` less those of `holes`, as rectangles none overlapping, into
// `out` (cleared), in a fixed order (by `b`, then `a`): cut into slabs at every `b` an edge of
// either lies on; in each slab the runs along `a` the paved rectangles spanning it cover, joined
// where they touch, less the holes spanning it; a run carried on from the slab before while its
// ends are the same. Exact, integers; O(n^2 log n) for `n` rectangles in all (boundary work: a
// placement, a load or a publication).
fn cover(paved: &[[i64; 4]], holes: &[[i64; 4]], out: &mut Vec<[i64; 4]>) {
    out.clear();
    let mut cuts: Vec<i64> = (paved.iter().chain(holes))
        .flat_map(|r| [r[1], r[3]])
        .collect();
    cuts.sort_unstable();
    cuts.dedup();
    let spanning = |rects: &[[i64; 4]], b0: i64, b1: i64| -> Vec<(i64, i64)> {
        let mut spans: Vec<(i64, i64)> = (rects.iter())
            .filter(|r| r[0] < r[2] && r[1] <= b0 && b1 <= r[3])
            .map(|r| (r[0], r[2]))
            .collect();
        spans.sort_unstable();
        spans
    };
    // the rectangles still growing: [a0, b0, a1, b1]
    let mut open: Vec<[i64; 4]> = Vec::new();
    for slab in cuts.windows(2) {
        let (b0, b1) = (slab[0], slab[1]);
        let mut runs: Vec<(i64, i64)> = Vec::new();
        for (a0, a1) in spanning(paved, b0, b1) {
            match runs.last_mut() {
                Some(last) if a0 <= last.1 => last.1 = last.1.max(a1),
                _ => runs.push((a0, a1)),
            }
        }
        for (h0, h1) in spanning(holes, b0, b1) {
            runs = (runs.into_iter())
                .flat_map(|(a0, a1)| [(a0, a1.min(h0)), (a0.max(h1), a1)])
                .filter(|&(a0, a1)| a0 < a1)
                .collect();
        }
        let mut next = Vec::with_capacity(runs.len());
        for rect in open.drain(..) {
            if runs.contains(&(rect[0], rect[2])) {
                next.push([rect[0], rect[1], rect[2], b1]);
            } else {
                out.push(rect);
            }
        }
        for &(a0, a1) in &runs {
            if !next.iter().any(|r| (r[0], r[2]) == (a0, a1)) {
                next.push([a0, b0, a1, b1]);
            }
        }
        open = next;
    }
    out.append(&mut open);
    out.sort_unstable_by_key(|r| (r[1], r[0]));
}
