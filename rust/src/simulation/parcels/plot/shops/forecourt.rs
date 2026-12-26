// SPDX-License-Identifier: GPL-3.0-or-later

//! The forecourt of a gas station (`PARCEL-83`, `docs/parcels.md` section 21.4, "Forecourt
//! variant"): a shop whose box holds lanes along the street, under a canopy, with pump islands
//! beside them. The asset states no more than its passages and its footprint's rings (an island
//! is a further ring); the shop recipe lays a gate at each end of the box, paves the lanes and
//! stands a parking place at the pumps.
//!
//! What the recipe reads of it, once per asset ([`Forecourt::read`]), is in the need's frame
//! `(along, back)` from the asset's origin, millimetres; what a layout makes of it (the right
//! gate, the pump places' routes and walks) is `O(1)` each.

use super::super::inputs::turn;
use super::super::{PLACE_LENGTH_MM, PLACE_WIDTH_MM, WALK_WIDTH_MM};
use super::inputs::mm;
use super::{AISLE_MM, ShopLayout, ShopRefusal};
use crate::assets::AssetEntry;
use crate::assets::asset::passage::{is_street_lane, lot_axis_forward, passage_rectangle};

/// The most lanes a forecourt has.
pub const LANES_MAX: usize = 8;
/// The most places at the pumps a forecourt has.
pub const PUMPS_MAX: usize = 16;

// How far a lane's end may lie from the box's end, and an island's edge from the lane's, for the
// two to meet, millimetres: the asset's metres are written by hand and turned in `f32`.
const TOUCH_MM: i64 = 10;

/// A parking place at a pump island, in the need's frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::simulation::parcels::plot) struct PumpPlace {
    /// `[a0, b0, a1, b1]`: 5,000 along the lane, centred on the island, 2,500 across it, against
    /// the island's edge.
    pub(in crate::simulation::parcels::plot) rect: [i64; 4],
    /// Whether its car comes in by the right gate, driving `-a`; else by the left one, `+a`.
    pub(in crate::simulation::parcels::plot) right_gate: bool,
}

impl PumpPlace {
    /// The place's forward along `a`: away from its gate.
    pub(super) fn forward(&self) -> i64 {
        if self.right_gate { -1 } else { 1 }
    }
}

/// What the shop recipe reads of a forecourt, in the need's frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::simulation::parcels::plot) struct Forecourt {
    /// Whether the lanes' mouth is at the box's right end, so the right gate is the one named
    /// `in`. A name only: no rule reads it.
    pub(super) right_in: bool,
    /// The places at the pumps in their anchors' order: the lanes from the street back, each
    /// lane's street side first, the right gate's place first on a side.
    pub(in crate::simulation::parcels::plot) pumps: Box<[PumpPlace]>,
    /// Each passage's part behind the door's line, paved on to its end.
    pub(super) tails: Box<[[i64; 4]]>,
}

// The bounding box of points already in the need's frame. O(points).
fn bounds(points: impl Iterator<Item = [i64; 2]>) -> [i64; 4] {
    points.fold([i64::MAX, i64::MAX, i64::MIN, i64::MIN], |r, [a, b]| {
        [r[0].min(a), r[1].min(b), r[2].max(a), r[3].max(b)]
    })
}

impl Forecourt {
    /// The forecourt of `entry`, whose box is `[lo, hi]` and main door `door` for the frontage
    /// `front`; `None` for a shop without a lane ([`is_street_lane`]), which is read no further.
    ///
    /// Served when every lane runs the same way, spans the box along `a` and ends at least the
    /// front path's width before the door's line, none overlapping another, at most
    /// [`LANES_MAX`]; and at least one and at most [`PUMPS_MAX`] places stand at the pumps.
    /// Any other is [`ShopRefusal::Forecourt`].
    ///
    /// **The pumps.** An island is a solid of the walls (`Walls::solids`, a further footprint
    /// ring) whose box lies between the box's street edge and the front path, long enough or far
    /// enough in that a place centred on it stays within the box's ends. On each side of a lane
    /// an island stands on, the island nearest the right gate takes a place entered from it, and
    /// the one nearest the left gate a place entered from there, unless the two would overlap;
    /// islands between take none, as a route may not cross another place. A lane narrower than a
    /// place takes none; one narrower than two, with islands on both sides, takes its street
    /// side's only.
    ///
    /// O(parts + wall points + passages + lanes × islands), once per asset; allocates its lists.
    pub(super) fn read(
        entry: &AssetEntry,
        front: [i8; 2],
        [lo, hi]: [[i64; 2]; 2],
        door: [i64; 2],
    ) -> Result<Option<Forecourt>, ShopRefusal> {
        let parts = &entry.manifest.mesh_parts;
        let passages =
            || (parts.iter()).flat_map(|part| part.passages.iter().map(move |p| (part, p)));
        if !passages().any(|(part, p)| is_street_lane(part, p, front)) {
            return Ok(None);
        }
        let fi = front.map(i64::from);
        let path = door[1] - WALK_WIDTH_MM;
        let (mut lanes, mut tails, mut ways) = (Vec::new(), Vec::new(), [false; 2]);
        for (part, passage) in passages() {
            let Some(corners) = passage_rectangle(part, passage, false) else {
                continue;
            };
            let rect = bounds(corners.iter().map(|&p| turn(fi, p.map(mm))));
            if !is_street_lane(part, passage, front) {
                if rect[1] <= door[1] && rect[3] > door[1] {
                    tails.push([rect[0], door[1], rect[2], rect[3]]);
                }
                continue;
            }
            let spans = (rect[0] - lo[0]).abs() <= TOUCH_MM && (rect[2] - hi[0]).abs() <= TOUCH_MM;
            if !spans || rect[3] > path {
                return Err(ShopRefusal::Forecourt);
            }
            let forward = lot_axis_forward(part, passage).map(|f| turn(front.map(f32::from), f));
            ways[usize::from(forward.is_some_and(|[a, _]| a < 0.0))] = true;
            lanes.push(rect);
        }
        lanes.sort_unstable_by_key(|lane| lane[1]);
        let apart = lanes.windows(2).all(|pair| pair[0][3] <= pair[1][1]);
        if ways == [true; 2] || !apart || lanes.len() > LANES_MAX {
            return Err(ShopRefusal::Forecourt);
        }
        let walls = entry.walls.as_ref().ok_or(ShopRefusal::NoBox)?;
        let islands: Vec<[i64; 4]> = (walls.solids())
            .map(|ring| bounds(ring.iter().map(|p| turn(fi, p.map(mm)))))
            .filter(|i| i[1] >= lo[1] && i[3] <= path)
            .filter(|i| {
                let [a0, _, a1, _] = place_at(i, 0);
                a0 >= lo[0] && a1 <= hi[0]
            })
            .collect();
        let mut pumps = Vec::new();
        for &[_, near, _, far] in &lanes {
            pump_places(&islands, near, far, &mut pumps);
        }
        if pumps.is_empty() || pumps.len() > PUMPS_MAX {
            return Err(ShopRefusal::Forecourt);
        }
        Ok(Some(Forecourt {
            right_in: ways[1],
            pumps: pumps.into(),
            tails: tails.into(),
        }))
    }
}

// The place centred on `island` along `a`, its street side at `b0`.
fn place_at(island: &[i64; 4], b0: i64) -> [i64; 4] {
    let a0 = (island[0] + island[2]).div_euclid(2) - PLACE_LENGTH_MM / 2;
    [a0, b0, a0 + PLACE_LENGTH_MM, b0 + PLACE_WIDTH_MM]
}

// The places at the pumps of the lane `b in [near, far]` (the rule of [`Forecourt::read`]),
// appended to `out`. O(islands).
fn pump_places(islands: &[[i64; 4]], near: i64, far: i64, out: &mut Vec<PumpPlace>) {
    if far - near < PLACE_WIDTH_MM {
        return;
    }
    let street = |i: &&[i64; 4]| (i[3] - near).abs() <= TOUCH_MM;
    let building = |i: &&[i64; 4]| (i[1] - far).abs() <= TOUCH_MM;
    let mut side = |beside: &dyn Fn(&&[i64; 4]) -> bool, b0| {
        let nearest = |right_gate| {
            let on_side = islands.iter().filter(beside);
            let island = if right_gate {
                on_side.max_by_key(|i| i[2])
            } else {
                on_side.min_by_key(|i| i[0])
            };
            island.map(|i| PumpPlace {
                rect: place_at(i, b0),
                right_gate,
            })
        };
        let (Some(right), Some(left)) = (nearest(true), nearest(false)) else {
            return false;
        };
        out.push(right);
        if left.rect[2] <= right.rect[0] {
            out.push(left);
        }
        true
    };
    let both = far - near >= 2 * PLACE_WIDTH_MM;
    if !side(&street, near) || both {
        side(&building, far - PLACE_WIDTH_MM);
    }
}

/// What a layout makes of a forecourt, in `R`'s frame.
impl ShopLayout {
    /// The lane of the forecourt's right gate, beside the box's right end: `[a0, 0, a0 + 6,000,
    /// b_d]`, `b_d` the door's line; the court's aisle is the left gate's. `None` without a
    /// forecourt. O(1).
    pub fn right_lane(&self) -> Option<[i64; 4]> {
        let a0 = self.building()[2];
        (self.has_forecourt()).then(|| [a0, 0, a0 + AISLE_MM, self.door()[1]])
    }

    /// The right gate's car Driveway: on `b = 0` at its lane's middle, pointing in; `([a, b],
    /// width)`. O(1).
    pub fn right_driveway(&self) -> Option<([i64; 2], i64)> {
        self.right_lane()
            .map(|[a0, _, a1, _]| ([(a0 + a1) / 2, 0], AISLE_MM))
    }

    // `rect` of the need's frame, placed.
    pub(super) fn placed(&self, rect: [i64; 4]) -> [i64; 4] {
        let [p, q] = self.need().origin;
        [rect[0] + p, rect[1] + q, rect[2] + p, rect[3] + q]
    }

    // The pump place's anchor: the middle of its entry edge, on its gate's side. O(1).
    pub(super) fn pump_anchor(&self, pump: &PumpPlace) -> [i64; 2] {
        let [a0, b0, a1, b1] = self.placed(pump.rect);
        [if pump.right_gate { a1 } else { a0 }, (b0 + b1) / 2]
    }

    // The pump place's own route in (`PARK-26`): one waypoint, its gate's middle at the place's
    // middle line, where the car makes its one square bend on the gate's lane; straight in from
    // the street to it and straight along the lane from it. O(1).
    pub(super) fn pump_route_in(&self, pump: &PumpPlace) -> [i64; 2] {
        let gate = match self.right_driveway() {
            Some((at, _)) if pump.right_gate => at,
            _ => self.driveway(0).0,
        };
        [gate[0], self.pump_anchor(pump)[1]]
    }

    // The pump place's stop way, the stop first and the door last: its middle, along its lane to
    // the left gate's lane, up it to the front path's middle line, along the shop front to the
    // door. Never straight across the lanes, so the pumps stay further from the door than the
    // staff's places. O(1).
    pub(super) fn pump_stop_way(&self, pump: &PumpPlace) -> [[i64; 2]; 5] {
        let [a0, b0, a1, b1] = self.placed(pump.rect);
        let (line, door) = ((b0 + b1) / 2, self.door());
        let (left, path) = (self.driveway(0).0[0], door[1] - WALK_WIDTH_MM / 2);
        [
            [(a0 + a1) / 2, line],
            [left, line],
            [left, path],
            [door[0], path],
            door,
        ]
    }
}
