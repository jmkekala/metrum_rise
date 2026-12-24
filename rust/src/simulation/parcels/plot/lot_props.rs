// SPDX-License-Identifier: GPL-3.0-or-later

//! The lot props of generated plots other than a house's (`PARCEL-92`, `docs/parcels.md` section
//! 21.37): car park lamps, a recycling point, waste containers, as derived scenery like the
//! houses' yard props (`yard_props.rs`, whose frame, turns and tests these use). Drawn, never
//! simulated, never saved: made again from the building and its built parcel.
//!
//! **No search.** The recipe knows where things stand: a [`Room`] is an axis-aligned rectangle of
//! a slot ([`LotSlot`]) in the plot's frame `(a, b)`, millimetres, with a facing, each O(1) from
//! the layout ([`shop_rooms`]). Which prop stands where is data: the `use` rows of the
//! building's sets, its recipe's and its own `yard_set` ([`LotWants`]).
//!
//! **The rule**, for each slot in [`LotSlot`]'s order, for each row of the building's sets in the
//! registry's order (rank, asset id, row):
//!
//! 1. The building's level is one the row takes, and the plot's draw falls below its share; else
//!    the row is skipped.
//! 2. Each of its copies stands in the first room, from the first in order, whose rest holds the
//!    prop: one comparison of two extents, the footprint's box turned to the room's facing and,
//!    on bare ground, grown by [`GROWN_MM`]. It stands at the room's cursor, which moves past it.
//! 3. Its four grown corners lie inside the parcel ([`GROUND_STRIP_MM`] from the edges on bare
//!    ground, 0 on paving), off the plot's paving where the slot is bare ground, and the ground
//!    under them differs by at most [`LEVEL_MM`]. Else that room is passed over by the row, its
//!    cursor unmoved, so a smaller prop of a higher rank may still take it.
//! 4. A copy that found no room is left out and counted by the last cause met.
//!
//! At most [`LOT_PROPS_MAX`] a plot. `O(u + p (n + s))` for `u` use rows of the building's sets,
//! `p` props tried in at most [`ROOMS_MAX`] rooms a row, `n` parcel edges and `s` paved surfaces;
//! four height reads a room tried; no allocation. Never in a tick or a frame.

use super::super::geom::polygons_overlap;
use super::super::hash::mix;
use super::super::types::Point;
use super::shops::{ShopLayout, ShopPlot};
use super::yard_props::{
    GROWN_MM, LEVEL_MM, PlotFrame, YardProp, YardScratch, grown_corners, inside_by, plot_frame,
    rect, salted_key,
};
use super::{GROUND_STRIP_MM, PlotForm, WALK_WIDTH_MM};
use crate::assets::{LotSlot, LotUse, YardKind};

/// The fixed constant of the lot props' draws: apart from the houses' props' and the garden's.
pub const LOT_SALT: u64 = 0x4C4F_5450_524F_5053;
/// The most props a plot holds.
pub const LOT_PROPS_MAX: usize = 12;
/// The most rooms a slot has: a court of `u8` places has at most 51 columns, a shop of the packs
/// three; what is past it takes no prop.
pub const ROOMS_MAX: usize = 8;
/// A lamp's room on a head line, millimetres a side.
const ISLAND_MM: i64 = 400;
// Draws of the colours start here, past every row's share draw.
const COLOUR_DRAWS: u64 = 1 << 32;

// The turns of the four facings, indices of `TURNS`.
const TO_HIGH_A: u8 = 0;
const TO_BUILDING: u8 = 6;
const TO_LOW_A: u8 = 12;
const TO_STREET: u8 = 18;

/// Why a wanted copy does not stand.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum LotRefusal {
    /// The row does not take the building's level.
    Level = 0,
    /// The plot's draw is not below the row's share.
    Share = 1,
    /// No room of the slot holds it.
    Room = 2,
    /// Its grown corners are not inside the parcel's inset.
    Parcel = 3,
    /// On a paved surface, in a slot of bare ground.
    Paving = 4,
    /// The ground under it not level enough, or not read.
    Slope = 5,
    /// The plot holds [`LOT_PROPS_MAX`] already.
    Full = 6,
}

/// One rectangle of a slot: `[a0, b0, a1, b1]`, its facing and what is left of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Room {
    /// The rectangle, millimetres of the plot's frame.
    pub rect: [i64; 4],
    /// The turn a prop's front takes there: a quarter turn of `TURNS`.
    pub turn: u8,
    // where the next prop's low side stands along the room, across its facing
    cursor: i64,
}

impl Room {
    fn new(rect: [i64; 4], turn: u8) -> Room {
        let cursor = rect[usize::from(turn.is_multiple_of(12))];
        Room { rect, turn, cursor }
    }
}

/// A slot's rooms, in the order a row tries them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rooms {
    rooms: [Option<Room>; ROOMS_MAX],
    count: usize,
}

impl Rooms {
    // Adds a room of a positive area, up to the most a slot has.
    fn push(&mut self, r: [i64; 4], turn: u8) {
        if r[0] < r[2] && r[1] < r[3] && self.count < ROOMS_MAX {
            self.rooms[self.count] = Some(Room::new(r, turn));
            self.count += 1;
        }
    }

    /// The rooms.
    pub fn iter(&self) -> impl Iterator<Item = &Room> {
        self.rooms.iter().flatten()
    }
}

// Whether a slot's props stand on paving: their footprint alone must fit the room, and they may
// reach the parcel's edge.
fn paved(slot: LotSlot) -> bool {
    slot == LotSlot::Island
}

/// The rooms of `slot` on a shop's plot (`docs/parcels.md` section 21.37), O(columns):
///
/// - `Island`: a square of 400 at the middle of each head line, the line two columns share first
///   (facing the second of them), then the court's outer lines, facing in;
/// - `DriveMouth`: in front of each column, its width, from [`GROUND_STRIP_MM`] behind the street
///   line to the court's paving, facing the street;
/// - `CourtSide` and `StreetCorner`: beside everything paved along the street (the court, the dock
///   lane, a forecourt's right gate), to [`GROUND_STRIP_MM`] inside `R`'s side line; the half at
///   the building facing the front path, the half at the street facing the street.
pub fn shop_rooms(layout: &ShopLayout, slot: LotSlot) -> Rooms {
    let mut rooms = Rooms::default();
    let (columns, _) = layout.court_size();
    match slot {
        LotSlot::Island => {
            // a column's head line: its side away from its aisle, and the facing into it
            let head = |k: u8| {
                let ([a0, b0, a1, b1], aisle) = (layout.column(k), layout.aisle(k / 2));
                let (a, turn) = if a1 <= aisle[0] { (a0, TO_HIGH_A) } else { (a1, TO_LOW_A) };
                ([a, (b0 + b1) / 2], turn)
            };
            let square = |[a, b]: Point| {
                let h = ISLAND_MM / 2;
                [a - h, b - h, a + h, b + h]
            };
            let shared = |k: u8| {
                let at = head(k).0;
                (0..columns).any(|j| j != k && head(j).0 == at)
            };
            for k in (0..columns).filter(|&k| shared(k) && k % 2 == 0) {
                rooms.push(square(head(k).0), head(k).1);
            }
            for k in (0..columns).filter(|&k| !shared(k)) {
                rooms.push(square(head(k).0), head(k).1);
            }
        }
        LotSlot::DriveMouth => {
            for k in 0..columns {
                let [a0, b0, a1, _] = layout.column(k);
                let back = layout.cross_aisle().map_or(b0, |c| c[1].min(b0));
                rooms.push([a0, GROUND_STRIP_MM, a1, back], TO_STREET);
            }
        }
        LotSlot::CourtSide | LotSlot::StreetCorner => {
            let [mut lo, _, mut hi, back] = layout.court();
            for lane in [layout.lane(), layout.right_lane()].into_iter().flatten() {
                (lo, hi) = (lo.min(lane[0]), hi.max(lane[2]));
            }
            let (front, back) = (GROUND_STRIP_MM, back - WALK_WIDTH_MM);
            let middle = (front + back) / 2;
            let (b0, b1, turn) = if slot == LotSlot::CourtSide {
                (middle, back, TO_BUILDING)
            } else {
                (front, middle, TO_STREET)
            };
            let far = layout.need().width - GROUND_STRIP_MM;
            rooms.push([GROUND_STRIP_MM, b0, lo, b1], turn);
            rooms.push([hi, b0, far, b1], turn);
        }
    }
    rooms
}

/// The lot props a building takes: its sets' `use` rows (`AssetRegistry::lot_uses`), its recipe's
/// and its own `yard_set`'s, each sorted by slot, rank, asset id and row, and its level.
#[derive(Clone, Copy, Debug)]
pub struct LotWants<'a> {
    /// The rows of the two sets; the second empty for a building that names none.
    pub rows: [&'a [LotUse]; 2],
    /// The building's level, from 1.
    pub level: u8,
}

/// The props of one plot and what the plan did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LotPlan {
    /// The props that stand and their slots, in the order they were placed. A prop's `pose` is
    /// the room it stands in.
    pub props: [Option<(LotSlot, YardProp)>; LOT_PROPS_MAX],
    /// How many stand.
    pub count: usize,
    /// Copies left out by cause ([`LotRefusal`] as index).
    pub refused: [u16; 7],
}

/// What the plan reads of one plot, all in the plot's frame, millimetres.
#[derive(Clone, Copy, Debug)]
pub struct LotInputs<'a> {
    /// The built parcel's polygon, counter-clockwise in `(a, b)`.
    pub polygon: &'a [Point],
    /// The plot's paved surfaces' boxes `[a0, b0, a1, b1]`.
    pub paving: &'a [[i64; 4]],
    /// What the building takes.
    pub wants: LotWants<'a>,
    /// The plot's value (the saved rectangle and the form's byte, from [`LOT_SALT`]).
    pub value: u64,
}

// The `n`th draw of a plot's value.
fn draw(value: u64, n: u64) -> u64 {
    mix(value ^ mix(LOT_SALT.wrapping_add(n)))
}

// The footprint box of `kind` turned by the quarter turn `turn`, about the pivot in `(a, b)`:
// +Z along the turn, +X a quarter turn on (`yard_props::grown_corners`' frame). Exact. O(1).
fn turned(kind: &YardKind, turn: u8) -> [i64; 4] {
    let [x0, z0, x1, z1] = kind.box_mm;
    match turn {
        TO_HIGH_A => [z0, x0, z1, x1],
        TO_BUILDING => [-x1, z0, -x0, z1],
        TO_LOW_A => [-z1, -x1, -z0, -x0],
        _ => [x0, -z1, x1, -z0],
    }
}

// Where `kind` stands in the rest of `room`, and where the cursor stands past it; `None` when
// the rest does not hold it. On paving the box stands in the room's middle; on bare ground its
// box grown by `GROWN_MM` stands at the cursor, its front on the side the room faces. O(1).
fn place_in(room: &Room, kind: &YardKind, on_paving: bool) -> Option<(Point, i64)> {
    let g = if on_paving { 0 } else { GROWN_MM };
    let t = turned(kind, room.turn);
    let t = [t[0] - g, t[1] - g, t[2] + g, t[3] + g];
    let r = room.rect;
    // the axis the props stand side by side along, and the one across it
    let along = usize::from(room.turn.is_multiple_of(12));
    let across = 1 - along;
    let (width, depth) = (t[along + 2] - t[along], t[across + 2] - t[across]);
    if room.cursor + width > r[along + 2] || depth > r[across + 2] - r[across] {
        return None;
    }
    let mut low = [0; 2];
    if on_paving {
        low[along] = (r[along] + r[along + 2] - width) / 2;
        low[across] = (r[across] + r[across + 2] - depth) / 2;
    } else {
        low[along] = room.cursor;
        low[across] = match room.turn {
            TO_STREET | TO_LOW_A => r[across],
            _ => r[across + 2] - depth,
        };
    }
    Some(([low[0] - t[0], low[1] - t[1]], low[along] + width))
}

/// The lot props of one plot by the module's rule, written into `out`; `rooms` gives a slot's
/// rooms and `ground` the ground's height in millimetres at a point of the frame (`None`: not
/// read, nothing stands there). See the module header for the cost; no allocation.
pub fn plan_lot_props(
    inputs: &LotInputs<'_>,
    mut rooms: impl FnMut(LotSlot) -> Rooms,
    mut ground: impl FnMut(Point) -> Option<i64>,
    out: &mut LotPlan,
) {
    *out = LotPlan::default();
    let rows = inputs.wants.rows;
    // each set's next row, and the draw's number of its first
    let mut next = [0usize; 2];
    let base = [0u64, 1 << 16];
    for slot in LotSlot::ALL {
        let mut left: Option<Rooms> = None;
        loop {
            // the lower of the two sets' next rows, the recipe's first on a tie
            let of = |i: usize| rows[i].get(next[i]).filter(|u| u.slot == slot);
            let key = |u: &LotUse| (u.rank, u.prop);
            let set = match (of(0), of(1)) {
                (None, None) => break,
                (Some(a), Some(b)) => usize::from(key(b) < key(a)),
                (a, _) => usize::from(a.is_none()),
            };
            let (row, n) = (&rows[set][next[set]], base[set] + next[set] as u64);
            next[set] += 1;
            let level = inputs.wants.level.clamp(1, 8) - 1;
            if row.levels >> level & 1 == 0 {
                out.refused[LotRefusal::Level as usize] += u16::from(row.count);
                continue;
            }
            if draw(inputs.value, n) % 100 >= u64::from(row.share) {
                out.refused[LotRefusal::Share as usize] += u16::from(row.count);
                continue;
            }
            let left = left.get_or_insert_with(|| rooms(slot));
            stand_row(inputs, slot, row, left, &mut ground, out);
        }
    }
}

// Rule 2 to 4 for one row: its copies in the slot's rooms, each room tried from the one the last
// copy stands in on. O((count + rooms) (n + s)).
fn stand_row(
    inputs: &LotInputs<'_>,
    slot: LotSlot,
    row: &LotUse,
    left: &mut Rooms,
    ground: &mut impl FnMut(Point) -> Option<i64>,
    out: &mut LotPlan,
) {
    let on_paving = paved(slot);
    let variant = draw(inputs.value, COLOUR_DRAWS + u64::from(row.prop))
        % u64::from(row.kind.variants.max(1));
    let (mut copies, mut why, mut k) = (row.count, LotRefusal::Room, 0);
    while copies > 0 && k < left.count {
        if out.count == LOT_PROPS_MAX {
            why = LotRefusal::Full;
            break;
        }
        let room = left.rooms[k].as_mut().expect("a counted room");
        let Some((at, cursor)) = place_in(room, &row.kind, on_paving) else {
            k += 1;
            continue;
        };
        let grown = grown_corners(&row.kind, at, room.turn);
        if let Some(refusal) = refused(inputs, &grown, on_paving, ground) {
            why = refusal;
            k += 1;
            continue;
        }
        room.cursor = cursor;
        let prop = YardProp {
            kind: row.prop,
            variant: variant as u8,
            at,
            turn: room.turn,
            grown,
            pose: k as u8,
        };
        out.props[out.count] = Some((slot, prop));
        out.count += 1;
        copies -= 1;
    }
    out.refused[why as usize] += u16::from(copies);
}

// Why a grown box does not stand, or `None`. O(n + s) and four height reads.
fn refused(
    inputs: &LotInputs<'_>,
    grown: &[Point; 4],
    on_paving: bool,
    ground: &mut impl FnMut(Point) -> Option<i64>,
) -> Option<LotRefusal> {
    let strip = if on_paving { 0 } else { GROUND_STRIP_MM };
    if !inside_by(inputs.polygon, grown, strip) {
        return Some(LotRefusal::Parcel);
    }
    if !on_paving && (inputs.paving.iter()).any(|&r| polygons_overlap(grown, &rect(r, 0))) {
        return Some(LotRefusal::Paving);
    }
    let mut lo_hi = (i64::MAX, i64::MIN);
    for &c in grown {
        let Some(h) = ground(c) else {
            return Some(LotRefusal::Slope);
        };
        lo_hi = (lo_hi.0.min(h), lo_hi.1.max(h));
    }
    (lo_hi.1 - lo_hi.0 > LEVEL_MM).then_some(LotRefusal::Slope)
}

/// The plot's value: the saved rectangle's lattice integers and the form's byte folded from
/// [`LOT_SALT`], as a house's (`yard_props::yard_key`). O(1).
pub fn lot_key(saved: &super::super::place::SavedSite, form: u8) -> u64 {
    salted_key(saved, form, LOT_SALT)
}

/// The lot props of the shop of `plots` standing in `form` on the built parcel `polygon` (world
/// millimetres, counter-clockwise) by its saved rectangle `saved`, taking `wants`, with `ground`
/// the ground's height in millimetres at a world point (metres). The plot's frame is returned
/// for drawing; `None` for a form the shop does not take. `O(n + s)` more than the plan; no
/// allocation once `scratch` has grown.
#[allow(clippy::too_many_arguments)]
pub fn shop_yard(
    polygon: &[Point],
    saved: &super::super::place::SavedSite,
    plots: &ShopPlot,
    form: PlotForm,
    wants: LotWants<'_>,
    mut ground: impl FnMut([f64; 2]) -> Option<i64>,
    scratch: &mut YardScratch,
    out: &mut LotPlan,
) -> Option<PlotFrame> {
    let (layout, site) = (plots.layout_of(form)?, plots.site_of(form)?);
    let frame = plot_frame(polygon, saved, &layout.need(), &site.surfaces, scratch);
    let inputs = LotInputs {
        polygon: &scratch.polygon,
        paving: &scratch.paving,
        wants,
        value: lot_key(saved, form.byte()),
    };
    plan_lot_props(
        &inputs,
        |slot| shop_rooms(layout, slot),
        |p| ground(frame.to_world(p)),
        out,
    );
    Some(frame)
}

#[cfg(test)]
mod tests;
