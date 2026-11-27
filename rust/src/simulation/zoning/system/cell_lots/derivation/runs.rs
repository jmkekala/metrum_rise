// SPDX-License-Identifier: GPL-3.0-or-later

//! Frontage runs (`ZONE-20`): the free front cells along one road boundary, followed whole
//! whichever region asks, and cut into lots covering the most front cells with the fewest lots,
//! the leftover in the middle or, beside a building, at the far end.
//!
//! A run is a row of consecutive cells of one grid that share a paint, hold no lot and each front
//! the same boundary with whole eligible road coverage. It ends where one of those fails: a
//! corner or junction mouth, a paint change, an existing lot (lots never move, `ZONE-20` rule
//! R4) or a blocked cell. Runs whose possible lots could share a cell (a block's corner, the two
//! sides of a thin block) are found together, so a region derives the same lots for them as any
//! other region would: the result no longer depends on which 512 m chunk is served first.

use super::{CellLotPlanner, Proposal};
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::zoning::ParcelId;
use crate::simulation::zoning::cells::{CellBounds, CellFrontage, CellKey, CellLotSize, CellMaps};
use glam::DVec2;
use rayon::prelude::*;
use std::cmp::{Reverse, min};
use std::collections::{HashMap, VecDeque};
use std::ops::Range;

// The most cells one run follows from the cell it was found at. It bounds the cells a region
// reads and generates beyond its own chunk (a run's reach is generated before it is read) to
// 640 m: a longer unbroken frontage is cut in windows of this length, which may keep one
// out-of-step joint per window (`ZONE-20`, decided in round P1).
const MAX_RUN_CELLS: i32 = 64;

// One row of front cells: a grid, the boundary its cells front, and the lattice coordinate
// fixed along it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct Row {
    grid: u64,
    boundary: CellFrontage,
    fixed: i32,
}

impl Row {
    fn of(key: CellKey, boundary: CellFrontage) -> Self {
        let fixed = match boundary {
            CellFrontage::MinY | CellFrontage::MaxY => key.y,
            CellFrontage::MinX | CellFrontage::MaxX => key.x,
        };
        Self {
            grid: key.grid,
            boundary,
            fixed,
        }
    }

    // The coordinate along the row, which increases as `CellLot::frontage_cells` does.
    fn along(self, key: CellKey) -> i32 {
        match self.boundary {
            CellFrontage::MinY | CellFrontage::MaxY => key.x,
            CellFrontage::MinX | CellFrontage::MaxX => key.y,
        }
    }

    // The cell at `along`, `inward` rows behind the front row, away from the road.
    fn key(self, along: i32, inward: i32) -> CellKey {
        let (grid, fixed) = (self.grid, self.fixed);
        match self.boundary {
            CellFrontage::MinY => CellKey {
                grid,
                x: along,
                y: fixed + inward,
            },
            CellFrontage::MaxY => CellKey {
                grid,
                x: along,
                y: fixed - inward,
            },
            CellFrontage::MinX => CellKey {
                grid,
                x: fixed + inward,
                y: along,
            },
            CellFrontage::MaxX => CellKey {
                grid,
                x: fixed - inward,
                y: along,
            },
        }
    }
}

/// One free frontage run, `lo..=hi` along its row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Run {
    row: Row,
    lo: i32,
    hi: i32,
    profile: u16,
}

impl Run {
    fn len(self) -> usize {
        (self.hi - self.lo + 1) as usize
    }
}

// The runs found so far, by row, as inclusive intervals; on the fixed hasher, as the cell maps.
type FoundRuns = HashMap<Row, Vec<(i32, i32)>, foldhash::fast::FixedState>;

fn covered(found: &FoundRuns, row: Row, along: i32) -> bool {
    found
        .get(&row)
        .is_some_and(|runs| runs.iter().any(|&(lo, hi)| (lo..=hi).contains(&along)))
}

// (front cells covered, minus the lots, the leftover's placement score): larger is better.
type CutScore = (usize, i64, i64);

impl<M: CellMaps> CellLotPlanner<'_, M> {
    /// The free painted front cells in `bounds`, with each boundary they front, sorted: where
    /// the region's runs are looked for. A lot reaches its own frontage from a changed rear
    /// cell, so the caller widens the region by the largest size. O(cells in `bounds`).
    pub(super) fn run_seeds(&self, bounds: CellBounds) -> Vec<(CellKey, CellFrontage)> {
        let mut seeds = Vec::new();
        self.cells.visit_reserved_in_bounds(bounds, |key| {
            if self.cells.profile(key).is_some_and(|p| p != 0) && self.cells.lot(key) == Some(0) {
                // Links are stored by boundary, so one boundary's links are adjacent.
                for link in self.cells.frontages(key) {
                    if seeds.last() != Some(&(key, link.boundary)) {
                        seeds.push((key, link.boundary));
                    }
                }
            }
        });
        seeds.sort_unstable();
        seeds.dedup();
        seeds
    }

    /// The runs through `seeds` and every run whose lots could share a cell with theirs, each
    /// generated before it is read, in cut order. `depth` is the deepest size in cells. Lots of
    /// two runs can share a cell only when one run's front cells lie within `2 * depth - 1`
    /// rows behind the other's and `depth` cells beyond its ends, so each found run scans that
    /// box. O(runs * (run cells + 2 depth)^2 / run cells) lookups plus the generation of cold or
    /// stale chunks in reach; a run reads at most [`MAX_RUN_CELLS`] front cells.
    pub(super) fn frontage_runs(
        &mut self,
        graph: &RegionGraph,
        seeds: Vec<(CellKey, CellFrontage)>,
        depth: i32,
        site_blocked: &(dyn Fn(&[DVec2; 4]) -> bool + Sync),
    ) -> Vec<Run> {
        let mut found = FoundRuns::default();
        let mut runs = Vec::new();
        let mut queue = VecDeque::from(seeds);
        while let Some((key, boundary)) = queue.pop_front() {
            let row = Row::of(key, boundary);
            let along = row.along(key);
            if covered(&found, row, along) {
                continue;
            }
            let Some(run) = self.follow_run(graph, row, along, depth, &found, site_blocked) else {
                continue;
            };
            found.entry(row).or_default().push((run.lo, run.hi));
            for along in run.lo - depth..=run.hi + depth {
                for inward in 0..2 * depth - 1 {
                    // Most of the box is rear cells with no road link: read those first.
                    let key = row.key(along, inward);
                    let links = self.cells.frontages(key);
                    if links.is_empty()
                        || self.cells.profile(key) != Some(run.profile)
                        || self.cells.lot(key) != Some(0)
                    {
                        continue;
                    }
                    for link in links {
                        let other = Row::of(key, link.boundary);
                        if other != row && !covered(&found, other, other.along(key)) {
                            queue.push_back((key, link.boundary));
                        }
                    }
                }
            }
            runs.push(run);
        }
        // Cut order: by each run's first cell, then its boundary, as lots were claimed by their
        // first front cell before (`ZONE-15`'s corner contention keeps its winner).
        runs.sort_unstable_by_key(|run| (run.row.key(run.lo, 0), run.row.boundary));
        runs
    }

    // The run through `along`, its reach generated: a walk over stale cells is repeated after
    // their chunks generate, until a walk generates nothing more. Each repeat generates at least
    // one chunk within the bounded reach, so it ends.
    fn follow_run(
        &mut self,
        graph: &RegionGraph,
        row: Row,
        along: i32,
        depth: i32,
        found: &FoundRuns,
        site_blocked: &(dyn Fn(&[DVec2; 4]) -> bool + Sync),
    ) -> Option<Run> {
        loop {
            let run = self.walk_run(graph, row, along, found)?;
            let frame = self.cells.frame(row.grid)?;
            // The box `frontage_runs` scans, which holds every cell the run's cut reads.
            let (lo, hi, back) = (run.lo - depth, run.hi + depth, 2 * depth - 2);
            let bounds = CellBounds::from_points(
                [
                    row.key(lo, 0),
                    row.key(hi, 0),
                    row.key(lo, back),
                    row.key(hi, back),
                ]
                .into_iter()
                .flat_map(|key| frame.corners(key.x, key.y)),
            );
            let epoch = self.cells.eligibility_epoch();
            self.prepare_generated_cells(graph, bounds, site_blocked);
            if self.cells.eligibility_epoch() == epoch {
                return Some(run);
            }
            // New cells over a road stroke's erased paint take it before they are read (`ZONE-09`).
            self.inherit_paint();
        }
    }

    // Follows the row both ways from `along` over cells a run may hold, outside the runs
    // already found, at most `MAX_RUN_CELLS` cells.
    fn walk_run(
        &self,
        graph: &RegionGraph,
        row: Row,
        along: i32,
        found: &FoundRuns,
    ) -> Option<Run> {
        let profile = self.cells.profile(row.key(along, 0)).filter(|&p| p != 0)?;
        let free = |along: Option<i32>| {
            along.is_some_and(|along| {
                let key = row.key(along, 0);
                !covered(found, row, along)
                    && self.cells.profile(key) == Some(profile)
                    && self.cells.lot(key) == Some(0)
                    && self.cells.fronts_whole(key, row.boundary, graph, false)
            })
        };
        if !free(Some(along)) {
            return None;
        }
        let mut lo = along;
        while along - lo + 1 < MAX_RUN_CELLS && free(lo.checked_sub(1)) {
            lo -= 1;
        }
        let mut hi = along;
        while hi - lo + 1 < MAX_RUN_CELLS && free(hi.checked_add(1)) {
            hi += 1;
        }
        Some(Run {
            row,
            lo,
            hi,
            profile,
        })
    }

    /// Cuts `runs` into lots: corner sizes claim their corner sites first (`ZONE-15`), then each
    /// run, in order, cuts what is still free of it ([`Self::cut_stretch`]). Proposals are
    /// tested in parallel; claims are sequential, so each run sees the claims before it. Returns
    /// the number of supported proposals and the new lots in claim order. O(run cells * sizes *
    /// lot cells) in parallel plus O(run cells * sizes) for the cuts.
    pub(super) fn cut_runs(
        &mut self,
        graph: &RegionGraph,
        runs: &[Run],
        sizes: &[CellLotSize],
        blocked: &(dyn Fn(&[DVec2; 4], u16) -> bool + Sync),
    ) -> (usize, Vec<ParcelId>) {
        // Every profile's ordinary sizes, by profile and then in the order a cut prefers on a tie:
        // larger area, then width, then depth. A run cuts with its profile's slice.
        let mut ordinary: Vec<_> = sizes
            .iter()
            .copied()
            .filter(|size| size.corner.is_none())
            .collect();
        ordinary.sort_unstable_by_key(|size| {
            (
                size.profile,
                Reverse(u32::from(size.width) * u32::from(size.depth)),
                Reverse(size.width),
                Reverse(size.depth),
            )
        });
        let preferred = |profile: u16| -> Range<usize> {
            ordinary.partition_point(|size| size.profile < profile)
                ..ordinary.partition_point(|size| size.profile <= profile)
        };
        // One table of every run's tested proposals, `run.len() * sizes` slots a run from its
        // `start`.
        let mut layout = Vec::with_capacity(runs.len());
        let mut slots = 0;
        for run in runs {
            let sizes = preferred(run.profile);
            layout.push((slots, sizes.clone()));
            slots += run.len() * sizes.len();
        }
        let cells: Vec<_> = runs
            .iter()
            .enumerate()
            .flat_map(|(index, run)| (0..run.len()).map(move |offset| (index, offset)))
            .collect();
        let planner = &*self;
        let (ordinary, layout) = (&ordinary, &layout);
        // Inside `derive`'s pool this runs inline (CODE-17).
        let tested: Vec<_> = crate::thread_pools::install(|| {
            cells
                .par_iter()
                .flat_map_iter(|&(index, offset)| {
                    let run = runs[index];
                    let seed = run.row.key(run.lo + offset as i32, 0);
                    let ordinary = ordinary[layout[index].1.clone()].iter().enumerate();
                    let corners = sizes
                        .iter()
                        .filter(move |size| size.profile == run.profile && size.corner.is_some())
                        .map(|size| (usize::MAX, size));
                    ordinary.chain(corners).filter_map(move |(slot, &size)| {
                        planner
                            .cell_lot_proposal(seed, run.row.boundary, size, graph, blocked)
                            .map(|proposal| (index, offset, slot, proposal))
                    })
                })
                .collect()
        });
        let candidates = tested.len();
        let mut table: Vec<Option<Proposal>> = (0..slots).map(|_| None).collect();
        let mut corners = Vec::new();
        for (index, offset, slot, proposal) in tested {
            if slot == usize::MAX {
                corners.push(proposal);
            } else {
                let (start, sizes) = &layout[index];
                table[start + offset * sizes.len() + slot] = Some(proposal);
            }
        }
        // Corner sizes claim corner sites first, in the orientation their asset needs.
        corners.sort_unstable_by_key(|p| {
            (
                p.frame,
                p.seed.x,
                p.seed.y,
                p.frontage.boundary,
                Reverse(u32::from(p.size.width) * u32::from(p.size.depth)),
                Reverse(p.size.width),
                Reverse(p.size.depth),
                p.frontage.edge,
                p.frontage.side,
            )
        });
        let mut created = Vec::new();
        for proposal in corners {
            created.extend(self.claim_proposal(proposal));
        }
        // Claims depend on earlier ones, so publication is deliberately ordered. It adds only
        // within the found runs; there is no removal or repacking cascade.
        let mut best = Vec::new();
        for (run, (start, sizes)) in runs.iter().zip(layout) {
            let sizes = &ordinary[sizes.clone()];
            let table = &mut table[*start..*start + run.len() * sizes.len()];
            let free = |planner: &Self, offset: usize| {
                planner.cells.lot(run.row.key(run.lo + offset as i32, 0)) == Some(0)
            };
            let mut start = 0;
            while start < run.len() {
                if !free(self, start) {
                    start += 1;
                    continue;
                }
                let mut end = start;
                while end + 1 < run.len() && free(self, end + 1) {
                    end += 1;
                }
                self.cut_stretch(*run, (start, end), table, sizes, &mut best, &mut created);
                start = end + 1;
            }
        }
        (candidates, created)
    }

    // Cuts the free stretch `start..=end` of a run (offsets from its start): the lots covering
    // the most front cells, then the fewest lots; the cells left over go to the middle, or, when
    // exactly one end of the stretch touches an occupied lot, to the far end, so the new lots
    // stand contiguously from that building (`ZONE-20` rules R2 and R3). Ties go to the larger
    // lot nearer the low end. One pass from the high end keeps each offset's best cut of the
    // rest; the lots are then claimed from the low end. O(stretch cells * sizes). `best` is the
    // pass's buffer, reused across stretches.
    fn cut_stretch(
        &mut self,
        run: Run,
        (start, end): (usize, usize),
        table: &mut [Option<Proposal>],
        sizes: &[CellLotSize],
        best: &mut Vec<(CutScore, Option<usize>)>,
        created: &mut Vec<ParcelId>,
    ) {
        let cells = end - start + 1;
        // The proposals were tested free before any claim: only a claim since can take a cell.
        let recheck = !created.is_empty();
        let low_built = self.occupied(run.row.key(run.lo + start as i32 - 1, 0));
        let high_built = self.occupied(run.row.key(run.lo + end as i32 + 1, 0));
        let leftover = |offset: usize| {
            (match (low_built, high_built) {
                (true, false) => offset,
                (false, true) => cells - 1 - offset,
                _ => min(offset, cells - 1 - offset),
            }) as i64
        };
        let slot = |offset: usize, size: usize| (start + offset) * sizes.len() + size;
        // best[offset]: the best cut of `offset..cells` and its first choice (a size or a skip).
        best.clear();
        best.resize(cells + 1, ((0, 0, 0), None));
        for offset in (0..cells).rev() {
            let mut top: Option<(CutScore, Option<usize>)> = None;
            for (index, size) in sizes.iter().enumerate() {
                let width = usize::from(size.width);
                if offset + width > cells {
                    continue;
                }
                let Some(proposal) = &table[slot(offset, index)] else {
                    continue;
                };
                if recheck && !self.cells.can_claim_lot(proposal.lot, run.profile) {
                    continue;
                }
                let rest = best[offset + width].0;
                let score = (rest.0 + width, rest.1 - 1, rest.2);
                if top.is_none_or(|(top, _)| score > top) {
                    top = Some((score, Some(index)));
                }
            }
            let rest = best[offset + 1].0;
            let skip = (rest.0, rest.1, rest.2 + leftover(offset));
            if top.is_none_or(|(top, _)| skip > top) {
                top = Some((skip, None));
            }
            best[offset] = top.expect("a skip is always scored");
        }
        let mut offset = 0;
        while offset < cells {
            let Some(index) = best[offset].1 else {
                offset += 1;
                continue;
            };
            if let Some(proposal) = table[slot(offset, index)].take() {
                created.extend(self.claim_proposal(proposal));
            }
            offset += usize::from(sizes[index].width);
        }
    }

    // Whether `key` belongs to a lot with a building on it.
    fn occupied(&self, key: CellKey) -> bool {
        self.cells
            .lot(key)
            .filter(|&id| id != 0)
            .and_then(|id| self.parcels.get(ParcelId::from_raw(id)))
            .is_some_and(|parcel| !parcel.is_available())
    }

    fn claim_proposal(&mut self, proposal: Proposal) -> Option<ParcelId> {
        self.claim_prevalidated_cell_lot(
            proposal.lot,
            proposal.frontage.edge,
            proposal.frontage.side,
            proposal.geometry.frontage_center_t,
            proposal.size.profile,
            proposal.geometry.corner_roads,
        )
    }
}
