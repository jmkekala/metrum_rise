// SPDX-License-Identifier: GPL-3.0-or-later

//! The factory's layout in its recipe rectangle (`docs/parcels.md` section 21.4, "Industry",
//! steps 1 to 3 and 5 to 8): compact integers, made from the asset's inputs alone, so a load makes
//! it again bit for bit. Rectangles are `[a0, b0, a1, b1]` in `R`'s frame, millimetres: `a` along
//! the street from `R`'s left street corner seen from the street, `b` back from its street line.

use super::super::court::{Court, across, court_extent, court_size};
use super::super::shops::{
    BAY_LENGTH_MM, BAY_WIDTH_MM, DOCK_REACH_MM, LANE_MM, SETBACK_RUN_MM, ShopSurface,
};
use super::super::{BAND_CLEARANCE_MM, REAR_GAP_MM, Refusal, SIDE_GAP_MM};
use super::{APRON_REACH_MM, GATE_OFFSET_MM, IndustryInputs, TRUCK_LEAD_MM, TURN_ENVELOPE_MM};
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
    // the loading doors [a, b] on the front, the left and the right face
    doors: [Option<[i32; 2]>; 3],
    front: [i8; 2],
    places: u8,
    columns: u8,
    rows: u8,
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
    /// The loading door: the bay's far end, its middle.
    pub door: [i64; 2],
    /// The freight Driveway's point on `b = 0`, pointing in, [`LANE_MM`] wide.
    pub gate: [i64; 2],
    /// The lane from the curb: [`LANE_MM`] wide centred on the gate, to the door (front) or to
    /// the yard's street side (a side face).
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
    // side face's yard reaches back to it). O(1).
    fn of(face: DockFace, [a, b]: [i64; 2], face_a: i64) -> IndustryDock {
        let (hl, hw, he) = (LANE_MM / 2, BAY_WIDTH_MM / 2, TURN_ENVELOPE_MM / 2);
        // the bay's direction toward the door, and the gate's `a`
        let (forward, ga) = match face {
            DockFace::Front => ([0, 1], a),
            DockFace::Left => ([1, 0], a - GATE_OFFSET_MM),
            DockFace::Right => ([-1, 0], a + GATE_OFFSET_MM),
        };
        let back = |d: i64| [a - forward[0] * d, b - forward[1] * d];
        let entry = back(BAY_LENGTH_MM);
        let bay = match face {
            DockFace::Front => [a - hw, b - BAY_LENGTH_MM, a + hw, b],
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
            door: [a, b],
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
    ///    and the greatest of the box, the court, a front lane and each apron's far side
    ///    ([`APRON_REACH_MM`] from its door); `D` is `Fs + d + 3,000`, or 2 m behind a yard
    ///    reaching further back.
    ///
    /// Integers only; O(1).
    pub fn make(factory: &IndustryInputs) -> IndustryLayout {
        let shop = &factory.main;
        let (w, d) = shop.size();
        let (columns, rows) = court_size(shop.places);
        let (court_w, court_d) = court_extent(columns, rows);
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
        let half_envelope = TURN_ENVELOPE_MM / 2;
        let mut front_gap = court_d;
        if let Some([_, lb]) = shop.dock {
            front_gap = front_gap.max(DOCK_REACH_MM + b0 - lb);
        }
        for [_, lb] in factory.sides.iter().flatten() {
            front_gap = front_gap.max(SETBACK_RUN_MM + half_envelope + b0 - lb);
        }
        let (mut lo, mut hi) = (court.min(0), (court + court_w).max(w));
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
        let mut depth = front_gap + d + REAR_GAP_MM;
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
            front: shop.front,
            places: shop.places,
            columns: columns as u8,
            rows: rows as u8,
        }
    }

    /// The layout again from what is saved of it: nothing beyond the built parcel's rectangle,
    /// since a factory's layout chooses nothing. Where the wiring keeps the house recipe's one
    /// byte for every generated plot, a factory's is 0 ([`IndustryLayout::saved`]); any other
    /// byte is refused. Equal to the layout saved, bit for bit, while the asset is unchanged.
    /// O(1).
    pub fn from_saved(byte: u8, factory: &IndustryInputs) -> Result<IndustryLayout, Refusal> {
        (byte == 0)
            .then(|| IndustryLayout::make(factory))
            .ok_or(Refusal::BadSaved)
    }

    /// The byte a factory's layout keeps where every generated plot keeps one: always 0.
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

    // The court as placed: its left edge, columns, rows and the front gap.
    fn court_plan(&self) -> Court {
        Court {
            left: i64::from(self.court),
            columns: self.columns,
            rows: self.rows,
            front_gap: self.front_gap(),
        }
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
            door.map(|d| IndustryDock::of(face, d.map(i64::from), face_a))
        })
    }

    /// The number of docks.
    pub fn dock_count(&self) -> usize {
        self.doors.iter().flatten().count()
    }

    /// The paved surfaces (step 7) in a fixed order, those of zero area left out: the court's
    /// (the shop recipe's: each aisle, each column, the front path, the porch); then for each
    /// dock in [`IndustryLayout::docks`]' order its lane (asphalt, a setback surface over `b in
    /// [0, RUN]`, on the pad over `[RUN, end]`) and a side face's yard (asphalt on the pad, named
    /// `apron`). O(columns); writes into `out` (cleared).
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
        use SiteSurfaceMaterial::Asphalt;
        for dock in self.docks() {
            let [l0, _, l1, end] = dock.lane;
            push([l0, 0, l1, SETBACK_RUN_MM], Asphalt, true, "lane");
            push([l0, SETBACK_RUN_MM, l1, end], Asphalt, false, "lane pad");
            if let Some(yard) = dock.yard {
                push(yard, Asphalt, false, "apron");
            }
        }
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
