// SPDX-License-Identifier: GPL-3.0-or-later

//! The form of a house's plot (`docs/parcels.md` sections 21.3 and 21.16, round P13s): its drive
//! side, its walk's form and its front gap, chosen at placement and kept, saved in one byte; the
//! street's line a street side's houses share; and the fixed ladder of forms a placement tries
//! on a slope.

use super::{DoorFace, DriveSide, FRONT_GAP_MM};
use crate::simulation::parcels::geom::{cross, dot, len2, sub, twice_area};
use crate::simulation::parcels::hash::mix;
use crate::simulation::parcels::place::Plot;
use crate::simulation::parcels::rect::FoundRect;
use crate::simulation::parcels::types::{BlockInput, EdgeKind};

/// The step between the front gaps a plot may take, millimetres: 6, 8, 10 and 12 m.
pub const GAP_STEP_MM: i64 = 2_000;
/// The most steps over [`FRONT_GAP_MM`]: a front gap of at most 12 m.
pub const MAX_GAP_STEP: u8 = 3;
/// The street's lines a street side may take (*for review*): front gaps in millimetres and
/// their weights, picked by the hash of the side's stable key ([`street_line`]).
pub const STREET_LINES: [(i64, u64); 3] = [(6_000, 1), (8_000, 1), (10_000, 1)];
/// The fixed constant of the street's line hash.
pub const STREET_LINE_SALT: u64 = 0x5354_5245_4554_4C4E;
/// The most rungs of the ladder ([`ladder`]): the street's line with the form's own walk and
/// joined, then three longer gaps.
pub const LADDER_RUNGS: usize = 5;

/// A front door's walk: its own to the street, or joined to the drive. A side door's way runs
/// down its drive in either form, so it takes [`Walk::Own`] alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Walk {
    /// The form's own walk: a front door's separate walk from the court to the street (two
    /// entries), a side door's way down the drive.
    Own = 0,
    /// A front door's walk joined to the drive: no walk to the street, the way runs from the
    /// court down the drive (one entry).
    Joined = 1,
}

/// What is chosen of a house's plot at placement and kept while it stands: the drive side, the
/// walk's form and the front gap in whole steps of [`GAP_STEP_MM`] over [`FRONT_GAP_MM`]. Saved
/// as one byte: the side in bit 0, the walk in bit 1, the step in bits 2 and 3, so the drive
/// side's bytes of a save before round P13s (0 right, 1 left) read as the own walk at 6 m.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PlotForm {
    side: DriveSide,
    walk: Walk,
    step: u8,
}

impl PlotForm {
    /// The number of forms; [`Self::index`] is below it.
    pub const COUNT: usize = 16;

    /// The form of the drive on `side`, the walk `walk` and the front gap of `step` steps,
    /// clamped to [`MAX_GAP_STEP`]. O(1).
    pub fn new(side: DriveSide, walk: Walk, step: u8) -> PlotForm {
        PlotForm {
            side,
            walk,
            step: step.min(MAX_GAP_STEP),
        }
    }

    /// The form a placement before round P13s had: the own walk at 6 m. O(1).
    pub fn of_side(side: DriveSide) -> PlotForm {
        PlotForm::new(side, Walk::Own, 0)
    }

    /// The saved byte, `0 ..= 15`.
    pub fn byte(self) -> u8 {
        self.side as u8 | (self.walk as u8) << 1 | self.step << 2
    }

    /// The form of a saved byte; `None` for a byte over 15.
    pub fn from_byte(byte: u8) -> Option<PlotForm> {
        (usize::from(byte) < Self::COUNT).then(|| PlotForm::of_index(usize::from(byte)))
    }

    /// The form's place among [`Self::COUNT`]: its byte.
    pub fn index(self) -> usize {
        usize::from(self.byte())
    }

    /// The form at `index` (taken modulo [`Self::COUNT`]): the inverse of [`Self::index`].
    pub fn of_index(index: usize) -> PlotForm {
        let bits = (index % Self::COUNT) as u8;
        let side = if bits & 1 == 0 {
            DriveSide::Right
        } else {
            DriveSide::Left
        };
        let walk = if bits & 2 == 0 {
            Walk::Own
        } else {
            Walk::Joined
        };
        PlotForm::new(side, walk, bits >> 2)
    }

    /// The drive side.
    pub fn side(self) -> DriveSide {
        self.side
    }

    /// The walk's form as chosen; a side door's layout reads it as [`Walk::Own`].
    pub fn walk(self) -> Walk {
        self.walk
    }

    /// The front gap's steps over [`FRONT_GAP_MM`].
    pub fn step(self) -> u8 {
        self.step
    }

    /// The front gap `F`, millimetres: `6,000 + 2,000 x step`.
    pub fn gap_mm(self) -> i64 {
        FRONT_GAP_MM + GAP_STEP_MM * i64::from(self.step)
    }

    /// The same form on another drive side.
    pub fn on_side(self, side: DriveSide) -> PlotForm {
        PlotForm { side, ..self }
    }
}

/// The street's line of the plot's street side (`docs/parcels.md` section 21.16): the step of
/// the front gap every house of one street side takes where its slope and depth allow, picked
/// from [`STREET_LINES`] by `mix(key ^ mix(STREET_LINE_SALT))` over the weights' sum, `key`
/// the side's stable start key (section 3.9, in the counter-clockwise direction the split
/// normalises the block to: `Block::new`'s rule).
///
/// The side is that of the plot's frontage edge under `rect`'s front: of the plot's frontage
/// edges, the one whose extent along `rect`'s frame overlaps `rect`'s `along .. along + width`
/// most, ties to the lowest index; then the street edge of `streets` (the block as its maker
/// wrote it) that edge lies on, by `check::frontage_flags`' test. So a corner plot takes the
/// side its rectangle stands along, and a plot whose frontage runs over two sides (a side and a
/// dead end's cap) the one under most of its front. Step 0 (the 6 m line) where no side is
/// found. `O(n + m)` for the plot's `n` vertices and the block's `m`; no allocation.
pub fn street_line(streets: &BlockInput, plot: &Plot<'_>, rect: &FoundRect) -> u8 {
    street_side_key(streets, plot, rect).map_or(0, line_of_key)
}

/// The street's line of the street side with the stable key `key` ([`street_line`]'s pick).
/// O(1).
pub fn line_of_key(key: u64) -> u8 {
    let total: u64 = STREET_LINES.iter().map(|&(_, weight)| weight).sum();
    let mut pick = mix(key ^ mix(STREET_LINE_SALT)) % total;
    for (gap, weight) in STREET_LINES {
        if pick < weight {
            return ((gap - FRONT_GAP_MM) / GAP_STEP_MM) as u8;
        }
        pick -= weight;
    }
    0
}

/// The stable start key of the street side under `rect`'s front ([`street_line`]'s rule);
/// `None` where no frontage edge of the plot lies under it or on a street edge of `streets`.
/// `O(n + m)`; no allocation.
pub fn street_side_key(streets: &BlockInput, plot: &Plot<'_>, rect: &FoundRect) -> Option<u64> {
    let (polygon, u) = (plot.polygon, rect.dir);
    let m = polygon.len();
    let (t0, t1) = (rect.along, rect.along + rect.width);
    let mut best: Option<(i128, usize)> = None;
    for i in (0..m).filter(|&i| plot.front.get(i) == Some(&true)) {
        let (a, b) = (polygon[i], polygon[(i + 1) % m]);
        let (ta, tb) = (dot(u, sub(a, rect.anchor)), dot(u, sub(b, rect.anchor)));
        let overlap = t1.min(ta.max(tb)) - t0.max(ta.min(tb));
        if overlap > 0 && best.is_none_or(|(o, _)| overlap > o) {
            best = Some((overlap, i));
        }
    }
    let (_, i) = best?;
    let (a, b) = (polygon[i], polygon[(i + 1) % m]);
    let outline = &streets.outline;
    let n = outline.len();
    let clockwise = twice_area(outline) < 0;
    for e in 0..n {
        if streets.edge_kind.get(e) != Some(&EdgeKind::Street) {
            continue;
        }
        let (mut s, mut w) = (outline[e], outline[(e + 1) % n]);
        if clockwise {
            (s, w) = (w, s);
        }
        let d = sub(w, s);
        let l2 = len2(d);
        // `check::frontage_flags`' test: within the lattice rounding of the street edge's line,
        // on its land side, within its extent, running the same way
        let on = |p| {
            let (c, t) = (cross(d, sub(p, s)), dot(sub(p, s), d));
            c >= 0 && c * c <= 2 * l2 && t >= 0 && t <= l2
        };
        if dot(sub(b, a), d) > 0 && on(a) && on(b) {
            let side = streets.sides.get(*streets.edge_side.get(e)? as usize)?;
            return Some(if clockwise {
                side.end_key
            } else {
                side.start_key
            });
        }
    }
    None
}

/// The ladder of forms a placement tries on a slope (`docs/parcels.md` section 21.16), in
/// order, the first that the site's ramp and support tests pass taken: the street's line
/// `line` with the form's own walk; for a front door the same gap with the walk joined; then
/// each longer gap up to `top` (the parcel's depth's room, at most 12 m), with the walk joined
/// for a front door. `line` is at most `top`. At most [`LADDER_RUNGS`] rungs; O(1).
pub fn ladder(
    face: DoorFace,
    side: DriveSide,
    line: u8,
    top: u8,
) -> impl Iterator<Item = PlotForm> {
    let line = line.min(top);
    let longer = if face == DoorFace::Front {
        Walk::Joined
    } else {
        Walk::Own
    };
    let joined = (face == DoorFace::Front).then(|| PlotForm::new(side, Walk::Joined, line));
    std::iter::once(PlotForm::new(side, Walk::Own, line))
        .chain(joined)
        .chain((line + 1..=top).map(move |step| PlotForm::new(side, longer, step)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_form_round_trips_its_byte_and_the_old_bytes_read_as_the_own_walk_at_six_metres() {
        for byte in 0..=u8::MAX {
            match PlotForm::from_byte(byte) {
                Some(form) => assert_eq!(form.byte(), byte),
                None => assert!(byte >= 16),
            }
        }
        for (byte, side) in [(0, DriveSide::Right), (1, DriveSide::Left)] {
            let form = PlotForm::from_byte(byte).unwrap();
            assert_eq!(form, PlotForm::of_side(side));
            assert_eq!((form.walk(), form.gap_mm()), (Walk::Own, 6_000));
        }
        assert!(
            PlotForm::from_byte(0xFF).is_none(),
            "the authored site's byte"
        );
    }

    #[test]
    fn the_ladder_is_fixed_and_bounded() {
        let rungs = |face, line, top| -> Vec<(Walk, i64)> {
            ladder(face, DriveSide::Right, line, top)
                .map(|f| (f.walk(), f.gap_mm()))
                .collect()
        };
        use Walk::{Joined as J, Own as O};
        assert_eq!(
            rungs(DoorFace::Front, 0, 3),
            [(O, 6_000), (J, 6_000), (J, 8_000), (J, 10_000), (J, 12_000)]
        );
        assert_eq!(
            rungs(DoorFace::Front, 2, 3),
            [(O, 10_000), (J, 10_000), (J, 12_000)]
        );
        // a shallow parcel: the line limited by the depth's room
        assert_eq!(rungs(DoorFace::Front, 2, 1), [(O, 8_000), (J, 8_000)]);
        assert_eq!(
            rungs(DoorFace::Left, 1, 3),
            [(O, 8_000), (O, 10_000), (O, 12_000)]
        );
        assert_eq!(rungs(DoorFace::Right, 0, 0), [(O, 6_000)]);
        assert_eq!(rungs(DoorFace::Front, 0, 3).len(), LADDER_RUNGS);
    }
}
