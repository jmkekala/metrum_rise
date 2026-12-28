// SPDX-License-Identifier: GPL-3.0-or-later

//! The lines of a Block click (`docs/parcels.md` section 20.6, the block gesture; round F7,
//! 20.22): the unzoned run of curb at the pointer, never zoned frontage.
//!
//! **The block's curb in normal form** (sections 3.9 and 7.2). The outline runs
//! counter-clockwise from its smallest vertex; each street side is one unbroken run of street
//! edges, measured in millimetres from its start (each edge's rounded length). Between one side's
//! last edge and the next side's first, going round the outline, lie curb returns (a corner),
//! land edges (a block's edge with no frontage: a world cell's line cutting large land, the land
//! round a road end, a road that stops being a street), or nothing at all (a dead end's cap: two
//! street edges of different sides meet only there). Ordering the sides by their first edge puts
//! them in that order, since each side's edges are its own. A side on every edge is closed (a
//! ring): it is its own next side, its end and its start meeting at vertex 0, which is no corner.
//!
//! **The rule** (the user's choice of 2026-12-08, "the run at the pointer"). The place nearest
//! the pointer is on the block's street edge nearest it (exact squared distances, the first edge
//! in outline order on a tie), at the nearest point of that edge, in millimetres along its side
//! rounded down: the measure of the book's stretch line and of the drag's run. If zoned frontage
//! (a land use or keep empty) holds that place strictly inside it, or on both sides of it, the
//! click writes nothing. Else the run is the unzoned interval of the side holding the place,
//! followed both ways: where it reaches the side's end (or start) and the next (or previous)
//! side round the outline begins (or ends) unzoned, it goes on into that side, through a corner,
//! a cap or land edges ([`passes`]). It stops at zoned frontage and never leaves the block. A
//! block with nothing zoned is one run: every side whole, the lines of [`super::block_lines`],
//! point for point.
//!
//! **Erase** keeps the gesture of round F2: every run of each side not kept empty
//! ([`super::block_lines`]); it clears the block's land uses and leaves keep empty.

use super::{Measured, nearest};
use crate::simulation::parcels::blocks::RoadBlock;
use crate::simulation::parcels::frontage::{
    BlockZoning, FrontageLines, LineValue, MatchCounters, Zoned, match_block,
};
use crate::simulation::parcels::geom::{dot, len2, sub};
use crate::simulation::parcels::types::{Block, EdgeKind, Point};

/// Whether a Block click's run goes on from one street side into the next round the block's
/// outline (through a curb return, a dead end's cap or land edges) once the block has zoned
/// frontage. `true` is the rule built, "the run at the pointer" (the user, 2026-12-08). `false`
/// is the other rule the user keeps as an option, "pointed side only": only the street side
/// nearest the pointer, between zoned frontage or that side's ends, never round a corner once the
/// block has any zoning; a block with nothing zoned is still zoned whole. Switching rules is this
/// one line and the expectations of the tests that pin the run round a corner.
const ROUND_CORNERS: bool = true;

/// What a Block click writes (`docs/parcels.md` 20.6, round F7): its lines and what they zone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BlockFill {
    /// The lines, world millimetres: one per piece of a street side, in side order
    /// ([`Block::sides`]) and along each side.
    pub lines: Vec<Vec<Point>>,
    /// The curb they zone, millimetres along the sides (section 7.2's lengths).
    pub length: i64,
    /// Whether they cover every street side of the block whole.
    pub whole: bool,
    /// The curb nearest the pointer is zoned already: nothing is written.
    pub zoned: bool,
}

/// The lines of a Block click with `value` at `at` (world millimetres) in `block` (module
/// documentation): with a land use or keep empty, the unzoned run of curb at the place nearest
/// `at`, or nothing with `zoned` set when that place is zoned; with erase, every run of each side
/// not kept empty. Nothing for a block the split's normal form refuses or one with no street
/// side. One match of the block, then `O(n + k + s log s)` for its `n` outline vertices, the `k`
/// zoned pieces and the `s` sides.
pub fn block_fill(
    block: &RoadBlock,
    lines: &FrontageLines,
    value: LineValue,
    at: Point,
    counters: &mut MatchCounters,
) -> BlockFill {
    fill_with(block, lines, value, at, counters, ROUND_CORNERS)
}

// `block_fill` with the rule's one decision given (`ROUND_CORNERS`).
fn fill_with(
    block: &RoadBlock,
    lines: &FrontageLines,
    value: LineValue,
    at: Point,
    counters: &mut MatchCounters,
    round_corners: bool,
) -> BlockFill {
    let Ok(normal) = Block::new(&block.input) else {
        return BlockFill::default();
    };
    let zoning = match_block(block, &normal, lines, counters);
    let measured = Measured::of(&normal);
    let pieces = if value == LineValue::Erase {
        super::not_kept_empty(&zoning, &measured.lengths)
    } else {
        let local = [at[0] - block.origin[0], at[1] - block.origin[1]];
        let Some((side, place)) = nearest_place(&measured, local) else {
            return BlockFill::default();
        };
        match unzoned_run(&measured, &zoning, side, place, round_corners) {
            Some(pieces) => pieces,
            None => {
                return BlockFill {
                    zoned: true,
                    ..BlockFill::default()
                };
            }
        }
    };
    let length = pieces.iter().map(|&(_, lo, hi)| hi - lo).sum();
    BlockFill {
        lines: (pieces.iter())
            .map(|&(side, lo, hi)| measured.side_points(block.origin, side, lo, hi))
            .collect(),
        whole: !pieces.is_empty() && length == measured.lengths.iter().sum::<i64>(),
        length,
        zoned: false,
    }
}

// Whether a run goes on past the end of a street side that is not a ring (module documentation,
// `ROUND_CORNERS`): always under the rule built; under the other only while the block has no
// zoned frontage. `O(1)`.
fn passes(block_zoned: bool, round_corners: bool) -> bool {
    round_corners || !block_zoned
}

// The place nearest `q` (the block's frame): the street edge nearest it (exact squared
// distances, the first in outline order on a tie), its side, and the nearest point of the edge
// in millimetres along the side (the edge's start plus its share of the edge's rounded length,
// rounded down). `None` for a block with no street edge. `O(n)`.
fn nearest_place(measured: &Measured, q: Point) -> Option<(usize, i64)> {
    let block = measured.block;
    let n = block.outline().len();
    let streets: Vec<usize> = (0..n)
        .filter(|&e| block.edge_kinds()[e] == EdgeKind::Street)
        .collect();
    let e = streets[nearest(block, &streets, q)?];
    let side = block.edge_sides()[e] as usize;
    let s = block.sides()[side];
    let k = (e + n - s.first_edge as usize) % n;
    let end = if k + 1 < s.edge_count as usize {
        measured.starts[(e + 1) % n]
    } else {
        measured.lengths[side]
    };
    let (a, b) = block.edge(e);
    let d = sub(b, a);
    let l2 = len2(d);
    let t = dot(sub(q, a), d).clamp(0, l2);
    let start = measured.starts[e];
    Some((
        side,
        start + (t * i128::from(end - start) / l2.max(1)) as i64,
    ))
}

// The unzoned run holding `place` on side `side` (module documentation): its pieces `(side,
// from, to)` in side order and along each side, `None` when zoned frontage holds the place.
// `round_corners` is the rule's one decision (`passes`). `O(k + s log s)` for the `k` zoned
// pieces and the `s` sides.
fn unzoned_run(
    measured: &Measured,
    zoning: &BlockZoning,
    side: usize,
    place: i64,
    round_corners: bool,
) -> Option<Vec<(usize, i64, i64)>> {
    let sides = measured.block.sides();
    let lengths = &measured.lengths;
    // the sides round the outline: each side's edges are its own, so its first edge orders it
    let mut ring: Vec<usize> = (0..sides.len()).collect();
    ring.sort_unstable_by_key(|&s| sides[s].first_edge);
    let mut next = vec![0; sides.len()];
    for (k, &s) in ring.iter().enumerate() {
        next[s] = ring[(k + 1) % ring.len()];
    }
    // the unzoned gaps of every side round the outline, each side's in order along it
    let mut gaps = Vec::new();
    for &s in &ring {
        let mut at = 0;
        for z in zoning.sides.get(s).into_iter().flatten() {
            if z.start > at {
                gaps.push((s, at, z.start));
            }
            at = at.max(z.end);
        }
        if at < lengths[s] {
            gaps.push((s, at, lengths[s]));
        }
    }
    let here = (gaps.iter()).position(|&(s, lo, hi)| s == side && lo <= place && place <= hi)?;
    let block_zoned = zoning.sides.iter().any(|z| !z.is_empty());
    let m = gaps.len();
    // gap `i` goes on into the next: it ends its side, the next begins the side after it
    let joined = |i: usize| {
        let (s, _, hi) = gaps[i];
        let (t, lo, _) = gaps[(i + 1) % m];
        hi == lengths[s]
            && lo == 0
            && t == next[s]
            && (sides[s].closed || passes(block_zoned, round_corners))
    };
    let mut taken = vec![false; m];
    taken[here] = true;
    let mut i = here;
    while joined(i) && !taken[(i + 1) % m] {
        i = (i + 1) % m;
        taken[i] = true;
    }
    let mut i = here;
    while joined((i + m - 1) % m) && !taken[(i + m - 1) % m] {
        i = (i + m - 1) % m;
        taken[i] = true;
    }
    let mut run: Vec<(usize, i64, i64)> = (gaps.iter().zip(&taken))
        .filter(|&(_, &t)| t)
        .map(|(&g, _)| g)
        .collect();
    run.sort_unstable();
    Some(run)
}

/// What a Block click writes on a street side of open land (`docs/parcels.md` 20.32, decision 6,
/// round U3): its pieces as places along the side's run, and what they zone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunFill {
    /// The pieces `(from, to)`, millimetres along the run, ascending.
    pub pieces: Vec<(i64, i64)>,
    /// The curb they zone, millimetres.
    pub length: i64,
    /// Whether they cover the side whole.
    pub whole: bool,
    /// The curb at the place is zoned already: nothing is written.
    pub zoned: bool,
}

/// The Block click's rule (module documentation, round F7) on one street side of open land of
/// length `length` whose zoning is `zoning` (`match_run`), with the place nearest the pointer
/// `place`: with a land use or keep empty, the unzoned interval of the side holding the place
/// (from node to node where nothing is zoned), or nothing with `zoned` set when zoned frontage
/// holds it; on a ring the interval goes on round the ring's start. With erase, every run of the
/// side not kept empty. `O(k)` for the `k` zoned pieces.
pub fn run_fill(zoning: &[Zoned], length: i64, ring: bool, value: LineValue, place: i64) -> RunFill {
    let side = BlockZoning {
        sides: vec![zoning.to_vec()],
    };
    let pieces: Vec<(i64, i64)> = if value == LineValue::Erase {
        (super::not_kept_empty(&side, &[length]).into_iter())
            .map(|(_, lo, hi)| (lo, hi))
            .collect()
    } else {
        // the unzoned gaps of the side, in order along it
        let mut gaps = Vec::new();
        let mut at = 0;
        for z in zoning {
            if z.start > at {
                gaps.push((at, z.start));
            }
            at = at.max(z.end);
        }
        if at < length {
            gaps.push((at, length));
        }
        let Some(here) = gaps.iter().position(|&(lo, hi)| lo <= place && place <= hi) else {
            return RunFill {
                zoned: true,
                ..RunFill::default()
            };
        };
        let (first, last) = (0, gaps.len() - 1);
        // a ring's gap at its end goes on into its gap at its start
        let round = ring && first != last && gaps[first].0 == 0 && gaps[last].1 == length;
        match here {
            h if round && (h == first || h == last) => vec![gaps[first], gaps[last]],
            h => vec![gaps[h]],
        }
    };
    let zoned_length = pieces.iter().map(|&(lo, hi)| hi - lo).sum();
    RunFill {
        whole: !pieces.is_empty() && zoned_length == length,
        length: zoned_length,
        zoned: false,
        pieces,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nodes::sim::core::SimCore;
    use crate::simulation::parcels::book::fixtures::{block_at, grid_city, zone};
    use crate::simulation::parcels::land_use::LandUse;

    const HOUSES: LineValue = LineValue::Land(LandUse::ResidentialLow);
    const SHOPS: LineValue = LineValue::Land(LandUse::CommercialLow);

    /// The other rule ("pointed side only", `ROUND_CORNERS` false) pinned on round F7's case (c):
    /// with one zoned stretch on the middle block's south side, a click by its north curb takes
    /// the north side alone, where the rule built takes the rest of the block's curb; on a block
    /// with nothing zoned both rules take every side whole.
    #[test]
    fn the_other_rule_takes_the_pointed_side_alone() {
        let mut core = grid_city();
        let key = block_at(&core, 0.0, 0.0);
        let block = core.parcels.store().block(key).unwrap().clone();
        let at = [0, 40_000];
        let fill = |core: &SimCore, round| {
            let lines = core.parcels.lines();
            fill_with(
                &block,
                lines,
                HOUSES,
                at,
                &mut MatchCounters::default(),
                round,
            )
        };
        let (built, other) = (fill(&core, true), fill(&core, false));
        assert!(built.whole && built == other, "{built:?} {other:?}");
        assert!(zone(&mut core, SHOPS, (-30.0, -40.0), (30.0, -40.0)));
        core.adopt_book_and_seal_take();
        let (built, other) = (fill(&core, true), fill(&core, false));
        assert!(!built.whole && !other.whole && !built.zoned && !other.zoned);
        assert_eq!(other.lines.len(), 1, "{other:?}");
        assert!(
            (other.lines[0].iter()).all(|p| (p[1] - 45_000).abs() <= 20),
            "the north curb alone: {other:?}"
        );
        // the rule built: the north, east and west sides whole and the south side's two ends
        assert_eq!(built.lines.len(), 5, "{built:?}");
        assert!(
            built.length > other.length + 2 * 90_000,
            "{built:?} {other:?}"
        );
    }
}
