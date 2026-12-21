// SPDX-License-Identifier: GPL-3.0-or-later

//! Frontage lines (`docs/parcels.md` section 20.2): what a zoning gesture stores. A line is a
//! value and two or more world lattice points along a curb, the land on the left of each
//! segment; the set holds them in id order, the order they were drawn in, with an index of
//! their boxes by world cell.

use super::super::blocks::WorldFrame;
use super::super::hash::Fnv1a;
use super::super::land_use::LandUse;
use super::super::types::Point;
use std::collections::{BTreeMap, BTreeSet};

/// The tolerance `T` of section 20.2, in millimetres: how far from a line's segment a street
/// edge running with it is zoned by it, and the gap under which a line's pieces on one side
/// are joined. More than a curb moves when a lane is added to its side (3.5 m), less than the
/// 10 m between the two curbs of the narrowest street with sidewalks.
pub const LINE_TOLERANCE_MM: i64 = 4_000;

/// A world cell `(i, j)` of [`WorldFrame`].
type Cell = (i32, i32);

/// What a line zones its stretch with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LineValue {
    /// Unzones what it covers (code 0).
    Erase,
    /// A land use (codes 1 to 7, the land use's id; 8 and 9 retired, `PARCEL-82`).
    Land(LandUse),
    /// No parcel fronts on it and it takes no land from its neighbours (code 10, section 20.7).
    KeepEmpty,
}

impl LineValue {
    /// The value's code, 0 to 7 or 10: what a saved line will store.
    pub const fn code(self) -> u8 {
        match self {
            LineValue::Erase => 0,
            LineValue::Land(u) => u.id(),
            LineValue::KeepEmpty => 10,
        }
    }

    /// The value of code `code`, or `None` above 10 and for the retired 8 and 9 (`PARCEL-82`).
    pub fn from_code(code: u8) -> Option<LineValue> {
        match code {
            0 => Some(LineValue::Erase),
            10 => Some(LineValue::KeepEmpty),
            id => LandUse::from_id(id).map(LineValue::Land),
        }
    }

    /// The land use, or `None` for erase and keep empty.
    pub const fn land_use(self) -> Option<LandUse> {
        match self {
            LineValue::Land(u) => Some(u),
            _ => None,
        }
    }
}

/// One frontage line.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FrontageLine {
    /// From the set's counter, never reused: ascending ids are the order of drawing, and the
    /// line of the greater id wins where two zone one place.
    pub id: u64,
    /// What it zones with.
    pub value: LineValue,
    /// World lattice points in millimetres: the stretch's two ends on the curb and the curb's
    /// vertices between them, the land on the left of each segment. At least two, no segment
    /// of no length.
    pub points: Vec<Point>,
    /// The depth the player set (section 20.10), in millimetres, or `None`: the profile's.
    /// Stored and hashed; nothing reads it yet.
    pub depth: Option<i64>,
}

/// Why the set refused a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineError {
    /// Fewer than two points.
    TooFewPoints,
    /// Two points in a row are one point: a segment of no length.
    EmptySegment,
    /// A point lies outside the world.
    OffWorld,
    /// A depth of zero or less.
    BadDepth,
    /// A restored line's id is not below the counter, or a line holds it already.
    IdNotFree,
}

/// The frontage lines of a world, in id order, with the world cells their boxes grown by
/// [`LINE_TOLERANCE_MM`] touch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrontageLines {
    world: WorldFrame,
    lines: BTreeMap<u64, FrontageLine>,
    by_cell: BTreeSet<(Cell, u64)>,
    next_id: u64,
}

impl FrontageLines {
    /// An empty set for `world`; the first line drawn takes id 1.
    pub fn new(world: WorldFrame) -> FrontageLines {
        FrontageLines {
            world,
            lines: BTreeMap::new(),
            by_cell: BTreeSet::new(),
            next_id: 1,
        }
    }

    /// An empty set for `world` whose counter stands at `next_id` (at least 1): a load's set,
    /// before its saved lines are put back under their ids ([`Self::restore`]). `O(1)`.
    pub fn with_counter(world: WorldFrame, next_id: u64) -> FrontageLines {
        FrontageLines {
            next_id: next_id.max(1),
            ..FrontageLines::new(world)
        }
    }

    /// The world the lines are on.
    pub fn world(&self) -> &WorldFrame {
        &self.world
    }

    /// The id the next line drawn takes.
    pub fn next_id(&self) -> u64 {
        self.next_id
    }

    /// How many lines the set holds.
    pub fn len(&self) -> usize {
        self.lines.len()
    }

    /// Whether the set holds no line.
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// The line with id `id`.
    pub fn get(&self, id: u64) -> Option<&FrontageLine> {
        self.lines.get(&id)
    }

    /// Every line in ascending id.
    pub fn iter(&self) -> impl Iterator<Item = &FrontageLine> {
        self.lines.values()
    }

    /// Draws a line: it takes the next id. `O(p + c log L)` for `p` points and the `c` world
    /// cells of its box among `L` indexed entries.
    pub fn draw(
        &mut self,
        value: LineValue,
        points: Vec<Point>,
        depth: Option<i64>,
    ) -> Result<u64, LineError> {
        self.check(&points, depth)?;
        let id = self.next_id;
        self.next_id += 1;
        self.insert(FrontageLine {
            id,
            value,
            points,
            depth,
        });
        Ok(id)
    }

    /// Puts a line back under its own id (an undo of its removal): the id must be below the
    /// counter and free. The counter does not move. Cost as [`Self::draw`].
    pub fn restore(&mut self, line: FrontageLine) -> Result<(), LineError> {
        self.check(&line.points, line.depth)?;
        if line.id >= self.next_id || line.id == 0 || self.lines.contains_key(&line.id) {
            return Err(LineError::IdNotFree);
        }
        self.insert(line);
        Ok(())
    }

    /// Takes the line with id `id` out. `O(c log L)`.
    pub fn remove(&mut self, id: u64) -> Option<FrontageLine> {
        let line = self.lines.remove(&id)?;
        for cell in cells_of(&self.world, grown_box(&line.points)) {
            self.by_cell.remove(&(cell, id));
        }
        Some(line)
    }

    /// Puts into `out` (cleared first) the ids, ascending and each once, of the lines whose
    /// boxes grown by [`LINE_TOLERANCE_MM`] touch a world cell that the box `b` (world
    /// millimetres, `[least x, least y, greatest x, greatest y]`) touches: every line that can
    /// zone an edge inside `b`, and possibly more. `O(c (log L + k) + k log k)` for the `c`
    /// cells of `b` and the `k` entries found.
    pub fn in_box(&self, b: [i64; 4], out: &mut Vec<u64>) {
        out.clear();
        for cell in cells_of(&self.world, b) {
            let held = (self.by_cell.range((cell, 0)..)).take_while(|at| at.0 == cell);
            out.extend(held.map(|at| at.1));
        }
        out.sort_unstable();
        out.dedup();
    }

    /// The world cells that the box of line `line` grown by [`LINE_TOLERANCE_MM`] touches: the
    /// cells whose blocks the line can zone.
    pub fn cells_of_line(&self, line: &FrontageLine) -> impl Iterator<Item = Cell> + use<> {
        cells_of(&self.world, grown_box(&line.points))
    }

    /// The set's hash: FNV-1a over the counter and every line in id order (id, value code,
    /// depth, points), each number as eight little-endian bytes. Equal sets hash equal, whatever
    /// order they were built in. `O(total points)`.
    pub fn hash(&self) -> u64 {
        let mut h = Fnv1a::new();
        h.update(&self.next_id.to_le_bytes());
        for line in self.lines.values() {
            h.update(&line.id.to_le_bytes());
            h.update(&[line.value.code()]);
            h.update(&line.depth.unwrap_or(-1).to_le_bytes());
            h.update(&(line.points.len() as u64).to_le_bytes());
            for p in &line.points {
                h.update(&p[0].to_le_bytes());
                h.update(&p[1].to_le_bytes());
            }
        }
        h.finish()
    }

    // The checks a load will make (section 20.2): two or more points, no segment of no length,
    // every point in the world, a depth above zero.
    fn check(&self, points: &[Point], depth: Option<i64>) -> Result<(), LineError> {
        if points.len() < 2 {
            return Err(LineError::TooFewPoints);
        }
        if points.windows(2).any(|w| w[0] == w[1]) {
            return Err(LineError::EmptySegment);
        }
        let (lo, hi) = (self.world.origin, self.world.far);
        if (points.iter()).any(|p| p[0] < lo[0] || p[1] < lo[1] || p[0] > hi[0] || p[1] > hi[1]) {
            return Err(LineError::OffWorld);
        }
        if depth.is_some_and(|d| d <= 0) {
            return Err(LineError::BadDepth);
        }
        Ok(())
    }

    fn insert(&mut self, line: FrontageLine) {
        for cell in cells_of(&self.world, grown_box(&line.points)) {
            self.by_cell.insert((cell, line.id));
        }
        self.lines.insert(line.id, line);
    }
}

/// The box of `points` grown by [`LINE_TOLERANCE_MM`] on every side, world millimetres.
pub(super) fn grown_box(points: &[Point]) -> [i64; 4] {
    let mut b = [i64::MAX, i64::MAX, i64::MIN, i64::MIN];
    for p in points {
        b = [
            b[0].min(p[0]),
            b[1].min(p[1]),
            b[2].max(p[0]),
            b[3].max(p[1]),
        ];
    }
    let t = LINE_TOLERANCE_MM;
    [b[0] - t, b[1] - t, b[2] + t, b[3] + t]
}

// The world cells the box `b` touches, row by row. `O(cells)`.
fn cells_of(world: &WorldFrame, b: [i64; 4]) -> impl Iterator<Item = Cell> + use<> {
    let (lo, hi) = (world.cell_of([b[0], b[1]]), world.cell_of([b[2], b[3]]));
    (lo.0..=hi.0).flat_map(move |i| (lo.1..=hi.1).map(move |j| (i, j)))
}
