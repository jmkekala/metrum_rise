// SPDX-License-Identifier: GPL-3.0-or-later

//! Instance rows laid along straight lines on building lots, shared by the bay markings
//! (`PARK-30`, `simulation/parking/paint.rs`) and the paving edges (`RENDER-83`,
//! `allocator/site/edging.rs`): the line key that merges collinear pieces, the halving of a line
//! where the ground bends under it, and the store that keeps each building's rows and publishes
//! them by 512 m chunk under a revision.
//!
//! The store is render data only: nothing in the simulation reads it and nothing is saved. A
//! building is marked when its rows may have changed; a snapshot rebuilds a budget of marked
//! buildings (all of them after [`LotRows::mark_all`]) and installs them; only the chunks whose
//! buildings' rows changed bit for bit are republished, each as its buildings' row lists in id
//! order, shared with the store, so an edit costs its own lot's rows and only the bridge joins a
//! chunk's rows.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

// Collinear lines closer than these (angle in radians, offset in metres) are one line.
const ANGLE_STEP_RAD: f32 = 1.0e-4;
const OFFSET_STEP_M: f32 = 0.01;

/// A segment on its line: the line's key (its direction's angle in `[0, pi)` and its offset,
/// rounded to 1e-4 rad and 1 cm), its interval along the line's direction, the direction and the
/// segment's own offset along the line's left normal.
#[derive(Clone, Copy, Debug)]
pub struct OnLine {
    /// The line: its angle and its offset, rounded.
    pub key: (i64, i64),
    /// Where the segment starts along the direction, metres.
    pub start: f32,
    /// Where it ends, metres.
    pub end: f32,
    /// Unit direction of the line.
    pub direction: [f32; 2],
    /// The segment's own offset along the left normal, metres.
    pub offset: f32,
}

fn add(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] + b[0], a[1] + b[1]]
}

fn scale(a: [f32; 2], s: f32) -> [f32; 2] {
    [a[0] * s, a[1] * s]
}

fn dot(a: [f32; 2], b: [f32; 2]) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}

impl OnLine {
    /// The segment `a`-`b` on its line; `None` for a degenerate one. O(1).
    pub(crate) fn of([a, b]: [[f32; 2]; 2]) -> Option<Self> {
        let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
        if (dx * dx + dz * dz).sqrt() <= f32::EPSILON {
            return None;
        }
        // A line's direction, either way along it: angle in [0, pi).
        let mut angle = dz.atan2(dx);
        if angle < 0.0 {
            angle += std::f32::consts::PI;
        }
        if angle >= std::f32::consts::PI - ANGLE_STEP_RAD * 0.5 {
            angle = 0.0;
        }
        let angle_key = (angle / ANGLE_STEP_RAD).round() as i64;
        let snapped = angle_key as f32 * ANGLE_STEP_RAD;
        let direction = [snapped.cos(), snapped.sin()];
        let offset = dot(Self::normal(direction), a);
        let (ta, tb) = (dot(direction, a), dot(direction, b));
        Some(Self {
            key: (angle_key, (offset / OFFSET_STEP_M).round() as i64),
            start: ta.min(tb),
            end: ta.max(tb),
            direction,
            offset,
        })
    }

    /// The line's left normal; its offset is measured along it.
    pub(crate) fn normal(direction: [f32; 2]) -> [f32; 2] {
        [-direction[1], direction[0]]
    }

    /// The segment back in world `[x, z]`, from `start` to `end` along the direction.
    pub(crate) fn segment(&self) -> [[f32; 2]; 2] {
        let base = scale(Self::normal(self.direction), self.offset);
        [
            add(base, scale(self.direction, self.start)),
            add(base, scale(self.direction, self.end)),
        ]
    }
}

/// Visits the pieces of the line `a`-`b` (surface heights `ha`, `hb` at its ends) that follow
/// the surface `height` gives: the whole line where the surface is straight along it to
/// `tolerance` (three inner samples), else its halves, each the same way, down to pieces no
/// shorter than `min_piece`. `emit` takes each piece's ends and their heights, in order along the
/// line. O(pieces) height queries; a level line is one piece and three queries.
#[allow(clippy::too_many_arguments)]
pub(crate) fn ground_pieces(
    a: [f32; 2],
    b: [f32; 2],
    ha: f32,
    hb: f32,
    tolerance: f32,
    min_piece: f32,
    height: &mut impl FnMut(f32, f32) -> f32,
    emit: &mut impl FnMut([f32; 2], [f32; 2], f32, f32),
) {
    let at = |t: f32| add(a, scale([b[0] - a[0], b[1] - a[1]], t));
    let length = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
    if length > min_piece * 2.0 {
        let mid = at(0.5);
        let hm = height(mid[0], mid[1]);
        let bent = (hm - (ha + hb) * 0.5).abs() > tolerance
            || [0.25, 0.75].into_iter().any(|t| {
                let p = at(t);
                (height(p[0], p[1]) - (ha + (hb - ha) * t)).abs() > tolerance
            });
        if bent {
            ground_pieces(a, mid, ha, hm, tolerance, min_piece, height, emit);
            ground_pieces(mid, b, hm, hb, tolerance, min_piece, height, emit);
            return;
        }
    }
    emit(a, b, ha, hb);
}

/// The square a graded gather covers for every height read at `points`: its centre and half
/// side, the points' bounds plus a centimetre; none without a point. O(points).
pub(crate) fn gather_square<'a>(
    points: impl IntoIterator<Item = &'a [f32; 2]>,
) -> Option<([f64; 2], f64)> {
    let mut points = points.into_iter();
    let first = *points.next()?;
    let [min_x, min_z, max_x, max_z] = points.fold(
        [first[0], first[1], first[0], first[1]],
        |[a, b, c, d], p| [a.min(p[0]), b.min(p[1]), c.max(p[0]), d.max(p[1])],
    );
    let centre = [(min_x + max_x) * 0.5, (min_z + max_z) * 0.5].map(f64::from);
    let half = ((max_x - min_x) * 0.5).max((max_z - min_z) * 0.5);
    Some((centre, f64::from(half) + 0.01))
}

/// One chunk's published rows: its buildings' instance rows, one after another in building id
/// order, each list shared with the store, and the store revision that last changed them.
#[derive(Clone, Debug, Default)]
pub struct RowsChunk {
    /// Store revision that last changed the chunk.
    pub version: u64,
    /// Instance rows of each building in the chunk, in building id order.
    pub buildings: Arc<[Arc<[f32]>]>,
}

impl RowsChunk {
    /// The floats of the chunk's rows. O(its buildings).
    pub fn len(&self) -> usize {
        self.buildings.iter().map(|rows| rows.len()).sum()
    }

    /// Whether the chunk holds no rows (it lost its last building). O(1).
    pub fn is_empty(&self) -> bool {
        self.buildings.is_empty()
    }

    /// Copies the chunk's rows into `out`, which is [`Self::len`] floats long. O(rows).
    pub fn copy_rows(&self, out: &mut [f32]) {
        let mut start = 0;
        for rows in self.buildings.iter() {
            out[start..start + rows.len()].copy_from_slice(rows);
            start += rows.len();
        }
    }

    /// The chunk's rows, joined (tests).
    #[cfg(any(test, feature = "test-support"))]
    pub fn rows(&self) -> Vec<f32> {
        let mut out = vec![0.0; self.len()];
        self.copy_rows(&mut out);
        out
    }
}

/// A store's half of a render snapshot: every chunk that ever held rows (an empty one was
/// cleared at `version`) and the newest revision. Cloning copies one `Arc`.
#[derive(Clone, Debug, Default)]
pub struct RowsPublication {
    /// The newest revision of any chunk.
    pub revision: u64,
    /// The chunks by their coordinate.
    pub chunks: Arc<BTreeMap<(i32, i32), RowsChunk>>,
}

/// One building's rebuilt rows: its id, its chunk (none without rows) and the rows.
pub type BuiltRows = (u64, Option<(i32, i32)>, Vec<f32>);

// A building's chunk and rows, shared with the chunks published since.
type BuildingRows = ((i32, i32), Arc<[f32]>);

/// The per-building row store: the buildings to rebuild, each building's chunk and rows, each
/// chunk's buildings, and the published rows.
#[derive(Debug, Default)]
pub struct LotRows {
    dirty: BTreeSet<u64>,
    // Every building was marked at once (a load, a ground reset): the next snapshot rebuilds all.
    full: bool,
    buildings: HashMap<u64, BuildingRows>,
    // Each chunk's buildings with rows, in publication order.
    chunk_buildings: HashMap<(i32, i32), BTreeSet<u64>>,
    published: RowsPublication,
}

impl LotRows {
    /// Notes that `building`'s rows must be rebuilt. O(log marked).
    pub fn mark(&mut self, building: u64) {
        self.dirty.insert(building);
    }

    /// Marks every building with rows and every one of `others`, rebuilt at the next snapshot
    /// at once: a load, a ground reset. O(buildings log buildings).
    pub fn mark_all(&mut self, others: impl IntoIterator<Item = u64>) {
        self.full = true;
        self.dirty.extend(self.buildings.keys().copied());
        self.dirty.extend(others);
    }

    /// Whether any building waits to be rebuilt. O(1).
    pub fn has_dirty(&self) -> bool {
        !self.dirty.is_empty()
    }

    /// The marked buildings, in id order (tests). O(marked).
    #[cfg(any(test, feature = "test-support"))]
    pub fn marked(&self) -> Vec<u64> {
        self.dirty.iter().copied().collect()
    }

    /// The rows `building` holds, none without any (tests). O(1).
    #[cfg(any(test, feature = "test-support"))]
    pub fn rows_of(&self, building: u64) -> &[f32] {
        self.buildings.get(&building).map_or(&[], |(_, rows)| rows)
    }

    /// The next marked buildings, in id order, while their `weight`s sum below `budget` (one
    /// building at least), or every one after [`Self::mark_all`]; the store forgets them.
    /// O(taken x (log marked + their weight)).
    pub fn take(&mut self, budget: usize, mut weight: impl FnMut(u64) -> usize) -> Vec<u64> {
        if std::mem::take(&mut self.full) {
            return std::mem::take(&mut self.dirty).into_iter().collect();
        }
        let mut taken = Vec::new();
        let mut used = 0;
        while used < budget
            && let Some(building) = self.dirty.pop_first()
        {
            used += weight(building).max(1);
            taken.push(building);
        }
        taken
    }

    /// Takes rebuilt buildings and republishes the chunks whose rows changed, each as its
    /// buildings' rows in id order, under one new revision; nothing changing moves nothing.
    /// O(rebuilt rows + the changed chunks' buildings), plus one copy of the chunk map while a
    /// snapshot holds it: a chunk's rows are shared, never copied.
    pub fn install(&mut self, built: Vec<BuiltRows>) {
        let mut changed = BTreeSet::new();
        for (building, chunk, rows) in built {
            let same = |(old, old_rows): &BuildingRows| {
                Some(*old) == chunk
                    && old_rows.len() == rows.len()
                    && old_rows
                        .iter()
                        .zip(&rows)
                        .all(|(a, b)| a.to_bits() == b.to_bits())
            };
            if self.buildings.get(&building).is_some_and(same)
                || (rows.is_empty() && !self.buildings.contains_key(&building))
            {
                continue;
            }
            if let Some((old, _)) = self.buildings.remove(&building) {
                changed.insert(old);
                if let Some(set) = self.chunk_buildings.get_mut(&old) {
                    set.remove(&building);
                }
            }
            if let (Some(chunk), false) = (chunk, rows.is_empty()) {
                changed.insert(chunk);
                self.chunk_buildings
                    .entry(chunk)
                    .or_default()
                    .insert(building);
                self.buildings.insert(building, (chunk, rows.into()));
            }
        }
        if changed.is_empty() {
            return;
        }
        let revision = self.published.revision + 1;
        self.published.revision = revision;
        let chunks = Arc::make_mut(&mut self.published.chunks);
        for key in changed {
            let buildings: Arc<[Arc<[f32]>]> = self
                .chunk_buildings
                .get(&key)
                .into_iter()
                .flatten()
                .map(|building| Arc::clone(&self.buildings[building].1))
                .collect();
            if self
                .chunk_buildings
                .get(&key)
                .is_some_and(BTreeSet::is_empty)
            {
                self.chunk_buildings.remove(&key);
            }
            chunks.insert(
                key,
                RowsChunk {
                    version: revision,
                    buildings,
                },
            );
        }
    }

    /// The store's half of a snapshot. O(1).
    pub fn publication(&self) -> RowsPublication {
        self.published.clone()
    }
}
