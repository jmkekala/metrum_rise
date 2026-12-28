// SPDX-License-Identifier: GPL-3.0-or-later

//! The court of parking places in front of a building, shared by the shop and the industry
//! recipes (`docs/parcels.md` section 21.4, the shop recipe's steps 1, 3, 5, 7 and 8): columns of
//! at most five rows beside 6 m aisles straight in from the curb, the front path along the face,
//! the walk down the aisle nearest the door; and the one conversion of a court plot's parts to
//! the manifest's types. Moved here unchanged from the shop recipe (round P13e1) in round P13g1,
//! so the industry recipe calls it; the shop recipe's outputs are the same to the bit.
//!
//! Rectangles are `[a0, b0, a1, b1]` in `R`'s frame, millimetres: `a` along the street from
//! `R`'s left street corner seen from the street, `b` back from its street line.

use super::inputs::turn;
use super::shops::{AISLE_MM, COLUMN_MM, FRONT_ROOM_MM, LANE_GAP_MM, LANE_MM, ROWS_MAX};
use super::shops::{SETBACK_RUN_MM, ShopSurface};
use super::{GAP_STEP_MM, PLACE_WIDTH_MM, PlotForm, WALK_WIDTH_MM};
use crate::assets::asset::PlotNeed;
use crate::assets::{Anchor, AnchorType, SiteSurface, SiteSurfaceMaterial};

// How far off the lane's middle a car of a court with one gate turns into the cross aisle,
// toward the court: its turning square's half (2,425) less the lane's half (2,250) is 175, so
// the square stays on the lane and the cross aisle, never on the land beyond the lane.
const TURN_OFFSET_MM: i64 = 250;

// `ceil(x / y)` for positive integers.
pub(super) fn ceil_div(x: i64, y: i64) -> i64 {
    (x + y - 1) / y
}

/// A court placed in `R`: its left edge, its columns and rows, the front gap `Fs` (from `R`'s
/// street line to the building's front face) its rows end before, the setback run of its form,
/// and, for a form with one gate (round P13t), the dock lane's middle `a` its cars come in by.
#[derive(Clone, Copy, Debug)]
pub(super) struct Court {
    pub(super) left: i64,
    pub(super) columns: u8,
    pub(super) rows: u8,
    pub(super) front_gap: i64,
    /// The setback run: the ramps' length from the street line to the pad ([`SETBACK_RUN_MM`]
    /// at a form's least step).
    pub(super) run: i64,
    /// One gate: the lane's middle `a`; the cross aisle joins it to the court's aisles, which
    /// have no Driveway of their own. `None`: each aisle has its car Driveway on the street.
    pub(super) lane: Option<i64>,
}

/// The setback run of a court plot's form (round P13t): [`SETBACK_RUN_MM`] and
/// `GAP_STEP_MM` more a step. O(1).
pub(super) fn form_run(form: PlotForm) -> i64 {
    SETBACK_RUN_MM + GAP_STEP_MM * i64::from(form.step())
}

/// Step 1: `c = ceil(m / ROWS_MAX)` columns, `r = ceil(m / c)` rows, for `m >= 1` places. O(1).
pub(super) fn court_size(places: u8) -> (i64, i64) {
    let m = i64::from(places);
    let columns = ceil_div(m, ROWS_MAX);
    (columns, ceil_div(m, columns))
}

/// A court's width, `5,000 c + 6,000 ceil(c / 2)`, and depth, the setback run, the rows and the
/// front room, at the least run of the first rung ([`court_depth`] at any form). O(1).
pub(super) fn court_extent(columns: i64, rows: i64) -> (i64, i64) {
    (
        COLUMN_MM * columns + AISLE_MM * ceil_div(columns, 2),
        SETBACK_RUN_MM + PLACE_WIDTH_MM * rows + FRONT_ROOM_MM,
    )
}

/// A court's depth in a form (round P13t): the form's setback run, the cross aisle (6,000)
/// with one gate, the rows and the front room; [`court_extent`]'s at the first rung. O(1).
pub(super) fn court_depth(rows: i64, form: PlotForm, joined: bool) -> i64 {
    let cross = if joined { AISLE_MM } else { 0 };
    form_run(form) + cross + PLACE_WIDTH_MM * rows + FRONT_ROOM_MM
}

/// Step 3's rule across, from the box's left end (`x = a - p0`): with a loading door on the
/// front face at `dock_x`, the lane `LANE_MM` wide centred on it and the court beside it on the
/// main door's side (`door_x`), `LANE_GAP_MM` from it; without, no lane and the court centred on
/// the box, `floor((w - court) / 2)`. Returns the lane's ends and the court's left edge. O(1).
pub(super) fn across(
    w: i64,
    court_w: i64,
    door_x: i64,
    dock_x: Option<i64>,
) -> (Option<(i64, i64)>, i64) {
    match dock_x {
        None => (None, (w - court_w).div_euclid(2)),
        Some(xl) => {
            let (l0, l1) = (xl - LANE_MM / 2, xl + LANE_MM / 2);
            let court = if door_x >= xl {
                l1 + LANE_GAP_MM
            } else {
                l0 - LANE_GAP_MM - court_w
            };
            (Some((l0, l1)), court)
        }
    }
}

impl Court {
    /// The court's extent `[a0, Fs - b, a1, Fs]`: its columns and aisles, from the street side of
    /// its first row to the front face (the aisles run on to the street line). O(1).
    pub(super) fn extent(&self) -> [i64; 4] {
        let c = i64::from(self.columns);
        let w = COLUMN_MM * c + AISLE_MM * ceil_div(c, 2);
        [self.left, self.first_row(), self.left + w, self.front_gap]
    }

    // The street side of the court's first row: the rows end `FRONT_ROOM` before the face.
    fn first_row(&self) -> i64 {
        self.front_gap - FRONT_ROOM_MM - PLACE_WIDTH_MM * i64::from(self.rows)
    }

    // Column `k`'s group start, and whether it is its group's right column: groups of
    // [column, aisle, column] from the court's left edge, the last of an odd count [column,
    // aisle].
    fn group_of(&self, k: u8) -> (i64, bool) {
        let width = 2 * COLUMN_MM + AISLE_MM;
        (self.left + width * i64::from(k / 2), k % 2 == 1)
    }

    /// The number of aisles, `ceil(c / 2)`.
    pub(super) fn aisles(&self) -> u8 {
        self.columns.div_ceil(2)
    }

    /// Aisle `g` across the whole depth it is paved: `[a0, 0, a0 + 6,000, Fs]`; with one gate
    /// from the cross aisle's back, `run + 6,000`. O(1).
    pub(super) fn aisle(&self, g: u8) -> [i64; 4] {
        let (x, _) = self.group_of(2 * g);
        let b0 = if self.lane.is_some() { self.run + AISLE_MM } else { 0 };
        self.flip([x + COLUMN_MM, b0, x + COLUMN_MM + AISLE_MM, self.front_gap])
    }

    // With one gate and the lane on the court's left, the court is laid mirrored (round P13t):
    // its groups then run from the lane outward on either side, a last odd group's aisle next to
    // the lane, so the aisle farthest from the gate, and the cross aisle to it, stand as near
    // the gate as the court allows. `r` reflected about the court's middle when so. O(1).
    fn flip(&self, r: [i64; 4]) -> [i64; 4] {
        if self.lane.is_some_and(|lane| lane < self.left) {
            let [c0, _, c1, _] = self.extent();
            [c0 + c1 - r[2], r[1], c0 + c1 - r[0], r[3]]
        } else {
            r
        }
    }

    /// With one gate, the cross aisle: `[a0, run, a1, run + 6,000]` on the pad, from the lane's
    /// side nearest the court (`LANE_MM` wide, centred on its middle) to the far side of the
    /// aisle farthest from it; `None` with a Driveway an aisle. O(aisles).
    pub(super) fn cross_aisle(&self) -> Option<[i64; 4]> {
        let lane = self.lane?;
        let aisles = (0..self.aisles()).map(|g| self.aisle(g));
        let (a0, a1) = if lane < self.left {
            (lane + LANE_MM / 2, aisles.map(|a| a[2]).max()?)
        } else {
            (aisles.map(|a| a[0]).min()?, lane - LANE_MM / 2)
        };
        Some([a0, self.run, a1, self.run + AISLE_MM])
    }

    // With one gate, the cross aisle's middle line `b` and the point a car turns at in the lane:
    // `TURN_OFFSET_MM` off the lane's middle toward the court, so the car's turning square
    // (4,850) stays on the lane and the cross aisle (the lane is 4,500 wide).
    fn lane_turn(&self) -> Option<[i64; 2]> {
        let lane = self.lane?;
        let toward = if lane < self.left { 1 } else { -1 };
        Some([lane + toward * TURN_OFFSET_MM, self.run + AISLE_MM / 2])
    }

    /// Column `k` of places: `[a0, first row, a0 + 5,000, Fs - FRONT_ROOM]`. O(1).
    pub(super) fn column(&self, k: u8) -> [i64; 4] {
        let (x, right) = self.group_of(k);
        let a0 = if right { x + COLUMN_MM + AISLE_MM } else { x };
        self.flip([
            a0,
            self.first_row(),
            a0 + COLUMN_MM,
            self.front_gap - FRONT_ROOM_MM,
        ])
    }

    /// Place `i`: column `i / r`, row `i % r` counted from the building outward; `(rect,
    /// aisle)`. O(1).
    pub(super) fn place(&self, i: u8) -> ([i64; 4], u8) {
        let (k, row) = (i / self.rows, i64::from(i % self.rows));
        let [a0, _, a1, end] = self.column(k);
        let b1 = end - PLACE_WIDTH_MM * row;
        ([a0, b1 - PLACE_WIDTH_MM, a1, b1], k / 2)
    }

    /// Place `i`'s anchor: its entry edge's middle on its aisle's side and its forward along `a`
    /// (`-1` or `+1`). O(1).
    pub(super) fn place_anchor(&self, i: u8) -> ([i64; 2], i64) {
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
    /// `([a, b], width)`. A form with one gate lays none (its caller's choice). O(1).
    pub(super) fn driveway(&self, g: u8) -> ([i64; 2], i64) {
        let [a0, _, a1, _] = self.aisle(g);
        ([(a0 + a1) / 2, 0], AISLE_MM)
    }

    // The middle of the aisle nearest the main door along `a`; the lower on a tie. O(aisles).
    fn door_aisle_middle(&self, door_a: i64) -> i64 {
        (0..self.aisles())
            .map(|g| self.driveway(g).0[0])
            .min_by_key(|&mid| ((mid - door_a).abs(), mid))
            .unwrap_or(door_a)
    }

    /// The court's paving (step 7) in a fixed order, passed to `push(rect, material, setback,
    /// name)`: each aisle (asphalt, a setback surface over `b in [0, run]`, on the pad over
    /// `[run, Fs - 1,200]`; with one gate the cross aisle first, asphalt on the pad, and each
    /// aisle on the pad from its back); each column (asphalt on the pad from its first row to
    /// `Fs - 1,200`); the front path (concrete on the pad, `b in [Fs - 1,200, Fs]`, over the
    /// court's width and on to the door's walk); the porch (concrete, 1,200 wide, from the face
    /// to a door standing behind it). O(columns).
    pub(super) fn paving(
        &self,
        door: [i64; 2],
        push: &mut impl FnMut([i64; 4], SiteSurfaceMaterial, bool, &'static str),
    ) {
        use SiteSurfaceMaterial::{Asphalt, Concrete};
        let fs = self.front_gap;
        let path = fs - WALK_WIDTH_MM;
        if let Some(cross) = self.cross_aisle() {
            push(cross, Asphalt, false, "cross aisle");
        }
        for g in 0..self.aisles() {
            let [a0, b0, a1, _] = self.aisle(g);
            if self.lane.is_none() {
                push([a0, 0, a1, self.run], Asphalt, true, "aisle");
            }
            push([a0, b0.max(self.run), a1, path], Asphalt, false, "aisle pad");
        }
        for k in 0..self.columns {
            let [a0, b0, a1, _] = self.column(k);
            push([a0, b0, a1, path], Asphalt, false, "places");
        }
        let [c0, _, c1, _] = self.extent();
        let ([ad, bd], h) = (door, WALK_WIDTH_MM / 2);
        push(
            [c0.min(ad - h), path, c1.max(ad + h), fs],
            Concrete,
            false,
            "front path",
        );
        push([ad - h, fs, ad + h, bd], Concrete, false, "porch");
    }

    /// The door way (step 8), made, not searched: the door, the front path's middle line `Fs -
    /// 600` at the door's `a`, the same line at the middle of the aisle nearest the door, and
    /// that aisle's middle on `b = 0`; with one gate, on the cross aisle's middle line, the way
    /// going on by [`Court::lane_way`]. O(aisles).
    pub(super) fn door_way(&self, door: [i64; 2]) -> [[i64; 2]; 4] {
        let mid = self.door_aisle_middle(door[0]);
        let path = self.front_gap - WALK_WIDTH_MM / 2;
        let end = self.lane_turn().map_or(0, |[_, b]| b);
        [door, [door[0], path], [mid, path], [mid, end]]
    }

    /// With one gate, the rest of the door way: along the cross aisle to the lane's turning
    /// point and down the lane to `b = 0`. O(1).
    pub(super) fn lane_way(&self) -> Option<[[i64; 2]; 2]> {
        let [a, b] = self.lane_turn()?;
        Some([[a, b], [a, 0]])
    }

    /// With one gate, place `i`'s own route in (`PARK-26`), the waypoints between its gate's road
    /// connection and its stop: the lane's turning point, the cross aisle's middle line at its
    /// aisle's middle, the aisle point at the place's middle `b` (the place's entry edge 3,000
    /// beside it). Every bend is square, its car's turning square (4,850) on paving: the lane
    /// and the cross aisle, the cross aisle and the aisle, the aisle (and the front path for
    /// the row at the face). `None` with a Driveway an aisle. O(1).
    pub(super) fn route_in(&self, i: u8) -> Option<[[i64; 2]; 3]> {
        let turn = self.lane_turn()?;
        let ([_, b0, _, b1], g) = self.place(i);
        let mid = self.driveway(g).0[0];
        Some([turn, [mid, turn[1]], [mid, (b0 + b1) / 2]])
    }

    /// The stop way of place `i` (step 8), the stop first and the door last: the place's
    /// middle, its aisle's middle at the place's middle `b`, that aisle's middle on the front
    /// path's line, the door's `a` on that line, the door. O(1).
    pub(super) fn stop_way(&self, i: u8, door: [i64; 2]) -> [[i64; 2]; 5] {
        let ([a0, b0, a1, b1], g) = self.place(i);
        let (mid, bm) = (self.driveway(g).0[0], (b0 + b1) / 2);
        let path = self.front_gap - WALK_WIDTH_MM / 2;
        [
            [(a0 + a1) / 2, bm],
            [mid, bm],
            [mid, path],
            [door[0], path],
            door,
        ]
    }
}

/// The asset-local point, millimetres, of the point `[a, b]` of `R` under `need`: the inverse of
/// `PlotNeed::place` (the need's turn is its own inverse). Exact. O(1).
pub(super) fn local_mm(need: &PlotNeed, at: [i64; 2]) -> [i64; 2] {
    turn(
        need.front.map(i64::from),
        [at[0] - need.origin[0], at[1] - need.origin[1]],
    )
}

/// The asset-local point of `[a, b]` in metres: millimetres to `f64` metres, then `f32`. O(1).
pub(super) fn local_m(need: &PlotNeed, at: [i64; 2]) -> [f32; 2] {
    local_mm(need, at).map(|v| (v as f64 / 1000.0) as f32)
}

/// The asset-local direction of `R`'s `[da, db]`, a unit axis. O(1).
pub(super) fn local_dir(need: &PlotNeed, d: [i64; 2]) -> [f32; 3] {
    let [x, z] = turn(need.front.map(i64::from), d).map(|v| v as f32);
    [x, 0.0, z]
}

/// The lot of `need`: `R`'s two corners as `[min, max]` in asset-local metres. O(1).
pub(super) fn site_lot(need: &PlotNeed) -> [[f32; 2]; 2] {
    let corners = [
        local_m(need, [0, 0]),
        local_m(need, [need.width, need.depth]),
    ];
    [
        [
            corners[0][0].min(corners[1][0]),
            corners[0][1].min(corners[1][1]),
        ],
        [
            corners[0][0].max(corners[1][0]),
            corners[0][1].max(corners[1][1]),
        ],
    ]
}

/// An anchor of a generated site: no route, no exit, no street; `size` is the width and the
/// length in millimetres. O(1).
pub(super) fn site_anchor(
    anchor_type: AnchorType,
    name: &str,
    position: [f32; 2],
    forward: [f32; 3],
    size: (i64, Option<i64>),
    class: &str,
) -> Anchor {
    let m = |v: i64| v as f32 / 1000.0;
    Anchor {
        anchor_type,
        name: name.into(),
        position: [position[0], 0.0, position[1]],
        forward,
        width_m: Some(m(size.0)),
        length_m: size.1.map(m),
        vehicle_class: Some(class.to_owned()),
        exit: None,
        route_in: Vec::new(),
        route_out: Vec::new(),
        stand: None,
        street: None,
        steps: Vec::new(),
    }
}

/// A surface's rectangle in asset-local metres, wound positively in `[x, z]` (the need's turn is
/// a reflection for every frontage, so `R`'s counter-clockwise corners are reversed). O(1).
pub(super) fn site_surface(need: &PlotNeed, s: &ShopSurface) -> SiteSurface {
    let [a0, b0, a1, b1] = s.rect;
    let mut vertices: Vec<[f32; 2]> = [[a0, b0], [a1, b0], [a1, b1], [a0, b1]]
        .iter()
        .map(|&p| local_m(need, p))
        .collect();
    let twice_area: f64 = (0..4)
        .map(|i| {
            let (p, q) = (vertices[i], vertices[(i + 1) % 4]);
            f64::from(p[0]) * f64::from(q[1]) - f64::from(q[0]) * f64::from(p[1])
        })
        .sum();
    if twice_area < 0.0 {
        vertices.reverse();
    }
    SiteSurface::generated(s.material, s.name, vertices, s.setback)
}

/// A way's points in asset-local metres, a point equal to the one before it left out. O(points).
pub(super) fn site_way(need: &PlotNeed, points: &[[i64; 2]]) -> Box<[[f32; 2]]> {
    let mut out: Vec<[f32; 2]> = Vec::with_capacity(points.len());
    for (k, &p) in points.iter().enumerate() {
        if k == 0 || p != points[k - 1] {
            out.push(local_m(need, p));
        }
    }
    out.into_boxed_slice()
}
