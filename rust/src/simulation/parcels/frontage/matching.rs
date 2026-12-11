// SPDX-License-Identifier: GPL-3.0-or-later

//! What the lines zone (`docs/parcels.md` section 20.2): for each street side of a block, the
//! zoned pieces along it with their values, from the lines whose boxes touch the block's world
//! cells. Integers only; a function of the block and the lines, not of the order they are read
//! in beyond "the greater id wins".

use super::super::blocks::{BlockStore, RoadBlock};
use super::super::geom::{cross, dot, isqrt, len2, round_len, sub};
use super::super::land_use::LandUse;
use super::super::types::{Block, EdgeKind, Point};
use super::lines::{FrontageLine, FrontageLines, LINE_TOLERANCE_MM, LineValue, grown_box};
use std::collections::BTreeSet;

/// A zoned piece of a street side: from `start` to `end` along the side, in millimetres from
/// the side's start by section 7.2's lengths (each edge's length rounded to the millimetre).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Zoned {
    /// Where the piece starts along the side.
    pub start: i64,
    /// Where it ends; above `start`.
    pub end: i64,
    /// The value of the line that wins there: a land use or keep empty, never erase.
    pub value: LineValue,
}

/// The zoning of one block: for each street side of the block in normal form ([`Block::sides`]
/// order), its zoned pieces in order along it, apart from each other or of different values.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct BlockZoning {
    /// Per side, its pieces.
    pub sides: Vec<Vec<Zoned>>,
}

impl BlockZoning {
    /// No side zoned: `sides` sides with no piece.
    pub fn unzoned(sides: usize) -> BlockZoning {
        BlockZoning {
            sides: vec![Vec::new(); sides],
        }
    }

    /// Whether any piece is zoned with a land use.
    pub fn has_land_use(&self) -> bool {
        (self.sides.iter().flatten()).any(|z| z.value.land_use().is_some())
    }

    /// Every side zoned whole with `land_use`: what a click of the block gesture on a block
    /// without keep-empty frontage gives. `lengths` are the sides' lengths ([`side_lengths`]).
    pub fn whole(lengths: &[i64], land_use: LandUse) -> BlockZoning {
        BlockZoning {
            sides: (lengths.iter())
                .map(|&l| {
                    vec![Zoned {
                        start: 0,
                        end: l,
                        value: LineValue::Land(land_use),
                    }]
                })
                .collect(),
        }
    }
}

/// What matching did, counted: the proof that its cost follows the lines and blocks it is
/// given.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MatchCounters {
    /// Blocks matched.
    pub blocks: u64,
    /// Lines read for those blocks (a line read for two blocks counts twice).
    pub lines: u64,
    /// Pairs of a line's segment and a street edge whose boxes met and were tested exactly.
    pub pairs: u64,
    /// World cells whose blocks were read by [`blocks_of_line`].
    pub cells: u64,
    /// Block keys those cells gave.
    pub block_keys: u64,
}

/// The lengths of a block's street sides in [`Block::sides`] order: the sum of each side's
/// edges' lengths rounded to the millimetre (section 7.2). `O(n)`.
pub fn side_lengths(block: &Block) -> Vec<i64> {
    let n = block.outline().len();
    (block.sides().iter())
        .map(|s| {
            (0..s.edge_count as usize)
                .map(|k| edge_length(block, (s.first_edge as usize + k) % n))
                .sum()
        })
        .collect()
}

/// For each edge of the block's outline, where it starts along its street side (0 for an edge
/// that is no street edge). `O(n)`.
pub fn edge_starts(block: &Block) -> Vec<i64> {
    let n = block.outline().len();
    let mut at = vec![0; n];
    for s in block.sides() {
        let mut along = 0;
        for k in 0..s.edge_count as usize {
            let e = (s.first_edge as usize + k) % n;
            at[e] = along;
            along += edge_length(block, e);
        }
    }
    at
}

/// The length of outline edge `e`, rounded to the millimetre.
pub(super) fn edge_length(block: &Block, e: usize) -> i64 {
    let (a, b) = block.edge(e);
    round_len(len2(sub(b, a)))
}

/// Puts into `out` (cleared first) the keys, ascending and each once, of the blocks a line can
/// zone: those of the world cells its box grown by [`LINE_TOLERANCE_MM`] touches, as the store
/// indexes them by cell. No other block is read. `O(c log B + k log k)` for the `c` cells and
/// the `k` keys they hold.
pub fn blocks_of_line(
    lines: &FrontageLines,
    line: &FrontageLine,
    store: &BlockStore,
    out: &mut Vec<u64>,
    counters: &mut MatchCounters,
) {
    out.clear();
    let mut cell_keys = Vec::new();
    for cell in lines.cells_of_line(line) {
        store.blocks_in_chunk(cell, &mut cell_keys);
        counters.cells += 1;
        counters.block_keys += cell_keys.len() as u64;
        out.extend_from_slice(&cell_keys);
    }
    out.sort_unstable();
    out.dedup();
}

// One line's piece of a side: the side, where it starts and ends.
type Piece = (u32, i64, i64);

/// The zoning of `block` (`normal` its input in normal form) by the lines of `lines` whose
/// boxes touch its world cells (section 20.2):
///
/// 1. a segment `p -> q` and a street edge `a -> b` run together when their directions differ
///    by at most 45 degrees (`dot > 0`, `|cross| <= dot`);
/// 2. where they do, the points of the edge within the segment's extent and within `T` of its
///    line are zoned by the line: each end of that interval is put on the side at the edge's
///    start plus the interval's fraction of the edge's rounded length, rounded to the nearest
///    millimetre (whole millimetres tested exactly, see `edge_interval`);
/// 3. a line's pieces on one side are joined across gaps shorter than `T`;
/// 4. at each place of a side the line of the greatest id that zones it gives the value; erase
///    or no line: unzoned. Neighbouring pieces of one value are one piece;
/// 5. a side's first piece that starts within the lattice rounding of the side's start (1 mm)
///    starts there, and its last piece that ends within it of the side's end ends there (round
///    U5, rule 5: a corner zoned on both its sides by one cut is never cut as a run's corner
///    for a millimetre of unzoned curb, section 20.32).
///
/// `O(e l log L)` for the `e` street edges and the `l` segments of the lines found, `L` the
/// edges' rounded lengths (each pair's ends are found by halving), then `O(k log k)` for the
/// `k` pieces.
pub fn match_block(
    block: &RoadBlock,
    normal: &Block,
    lines: &FrontageLines,
    counters: &mut MatchCounters,
) -> BlockZoning {
    counters.blocks += 1;
    let origin = block.origin;
    let outline = normal.outline();
    let n = outline.len();
    let world = |p: Point| [p[0] + origin[0], p[1] + origin[1]];
    let starts = edge_starts(normal);
    let kinds = normal.edge_kinds();
    let sides = normal.edge_sides();
    let edges: Vec<StreetEdge> = (0..n)
        .filter(|&e| kinds[e] == EdgeKind::Street)
        .map(|e| {
            let (a, b) = (world(outline[e]), world(outline[(e + 1) % n]));
            (sides[e], a, b, starts[e], edge_length(normal, e))
        })
        .collect();
    let bounds = (outline.iter().map(|&p| world(p))).fold(
        [i64::MAX, i64::MAX, i64::MIN, i64::MIN],
        |b, p| [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])],
    );
    let mut zoning = resolve(&line_pieces(lines, bounds, &edges, counters), normal.sides().len());
    to_side_ends(&mut zoning, &side_lengths(normal));
    zoning
}

/// The zoning of one run of street edges (`edges`, world millimetres, in order along the run, the
/// land on the left) by the lines of `lines` whose boxes meet the run's, by the rule of
/// [`match_block`] with the run as one street side: places from the run's start by each edge's
/// rounded length. What a street side of open land is zoned by (`docs/parcels.md` 20.32, round
/// U3: the Block click on open land and the line step's question whether a line wins there).
/// `O(e l log L + k log k)` as [`match_block`].
pub fn match_run(
    edges: &[[Point; 2]],
    lines: &FrontageLines,
    counters: &mut MatchCounters,
) -> Vec<Zoned> {
    counters.blocks += 1;
    let mut at = 0;
    let mut bounds = [i64::MAX, i64::MAX, i64::MIN, i64::MIN];
    let street: Vec<StreetEdge> = (edges.iter())
        .map(|&[a, b]| {
            for p in [a, b] {
                bounds = [
                    bounds[0].min(p[0]),
                    bounds[1].min(p[1]),
                    bounds[2].max(p[0]),
                    bounds[3].max(p[1]),
                ];
            }
            let length = round_len(len2(sub(b, a)));
            at += length;
            (0, a, b, at - length, length)
        })
        .collect();
    if street.is_empty() {
        return Vec::new();
    }
    let mut zoning = resolve(&line_pieces(lines, bounds, &street, counters), 1);
    zoning.sides.pop().unwrap_or_default()
}

// A street edge as the matching reads it: its side, its ends in world millimetres, where it
// starts along its side and its rounded length.
type StreetEdge = (u32, Point, Point, i64, i64);

// Every line's pieces on the street edges `edges` (rules 1 to 3 of `match_block`), each line's
// joined across gaps shorter than `T` side by side, with its id and value: the lines of `lines`
// whose boxes meet `bounds`.
fn line_pieces(
    lines: &FrontageLines,
    bounds: [i64; 4],
    edges: &[StreetEdge],
    counters: &mut MatchCounters,
) -> Vec<(u32, i64, i64, u64, LineValue)> {
    let mut ids = Vec::new();
    lines.in_box(bounds, &mut ids);
    // every line's joined pieces, with its id and value
    let mut zoned: Vec<(u32, i64, i64, u64, LineValue)> = Vec::new();
    let mut pieces: Vec<Piece> = Vec::new();
    for id in ids {
        let Some(line) = lines.get(id) else {
            continue;
        };
        let lb = grown_box(&line.points);
        if lb[0] > bounds[2] || lb[2] < bounds[0] || lb[1] > bounds[3] || lb[3] < bounds[1] {
            continue;
        }
        counters.lines += 1;
        pieces.clear();
        for &(side, a, b, start, length) in edges {
            for w in line.points.windows(2) {
                let (p, q) = (w[0], w[1]);
                let t = LINE_TOLERANCE_MM;
                if p[0].min(q[0]) - t > a[0].max(b[0])
                    || p[0].max(q[0]) + t < a[0].min(b[0])
                    || p[1].min(q[1]) - t > a[1].max(b[1])
                    || p[1].max(q[1]) + t < a[1].min(b[1])
                {
                    continue;
                }
                counters.pairs += 1;
                if let Some((m0, m1)) = edge_interval(p, q, a, b, length) {
                    pieces.push((side, start + m0, start + m1));
                }
            }
        }
        pieces.sort_unstable();
        // joined across gaps shorter than `T`, side by side
        let mut k = 0;
        while k < pieces.len() {
            let (side, start, mut end) = pieces[k];
            k += 1;
            while k < pieces.len() && pieces[k].0 == side && pieces[k].1 - end < LINE_TOLERANCE_MM {
                end = end.max(pieces[k].2);
                k += 1;
            }
            zoned.push((side, start, end, id, line.value));
        }
    }
    zoned
}

// Step 5 of `match_block`: the pieces within the lattice rounding (1 mm) of their side's ends
// taken to them. `O(s)` for the `s` sides.
fn to_side_ends(zoning: &mut BlockZoning, lengths: &[i64]) {
    for (list, &length) in zoning.sides.iter_mut().zip(lengths) {
        if let Some(first) = list.first_mut()
            && first.start <= 1
        {
            first.start = 0;
        }
        if let Some(last) = list.last_mut()
            && last.end >= length - 1
        {
            last.end = length;
        }
    }
}

// The latest line wins: per side, the pieces between every two neighbouring ends take the value
// of the greatest id that covers them; erase and nothing are unzoned; neighbours of one value
// are joined. `O(k log k)`.
pub(in crate::simulation::parcels) fn resolve(
    zoned: &[(u32, i64, i64, u64, LineValue)],
    sides: usize,
) -> BlockZoning {
    let mut out = BlockZoning::unzoned(sides);
    // events per side: (side, place, opens, id, value), closings before openings at one place
    let mut events: Vec<(u32, i64, bool, u64, LineValue)> = Vec::with_capacity(2 * zoned.len());
    for &(side, start, end, id, value) in zoned {
        events.push((side, start, true, id, value));
        events.push((side, end, false, id, value));
    }
    events.sort_unstable();
    let mut open: BTreeSet<(u64, LineValue)> = BTreeSet::new();
    let mut k = 0;
    while k < events.len() {
        let (side, at) = (events[k].0, events[k].1);
        while k < events.len() && events[k].0 == side && events[k].1 == at {
            let (_, _, opens, id, value) = events[k];
            if opens {
                open.insert((id, value));
            } else {
                open.remove(&(id, value));
            }
            k += 1;
        }
        let next = events.get(k).filter(|e| e.0 == side).map(|e| e.1);
        let now = open.last().map(|&(_, v)| v);
        if let (Some(value), Some(to)) = (now, next)
            && value != LineValue::Erase
            && to > at
        {
            let list = &mut out.sides[side as usize];
            match list.last_mut() {
                Some(last) if last.end == at && last.value == value => last.end = to,
                _ => list.push(Zoned {
                    start: at,
                    end: to,
                    value,
                }),
            }
        }
        if next.is_none() {
            open.clear();
        }
    }
    out
}

/// The whole millimetres along the street edge `a -> b` (rounded length `length`) that the
/// segment `p -> q` zones, as `(first, last)` with `first < last`, or `None` (section 20.2,
/// steps 1 and 2).
///
/// The zoned part of the edge is the interval `[t0, t1]` of its points `a + t (b - a)` within
/// the segment's extent and within `T` of its line; `first` is `t0 * length` rounded to the
/// nearest whole number and `last` likewise for `t1`. Both are found by halving on exact tests
/// at half millimetres: `first` is the least `m` whose next half-millimetre `(m + 1/2) / length`
/// lies at or past `t0`, `last` the greatest whose last lies at or before `t1`. The band's ends
/// are irrational, so no fraction is formed; every test is a comparison of integers. `O(log
/// length)`.
pub(in crate::simulation::parcels) fn edge_interval(
    p: Point,
    q: Point,
    a: Point,
    b: Point,
    length: i64,
) -> Option<(i64, i64)> {
    let d = sub(q, p);
    let e = sub(b, a);
    let (along, across) = (dot(d, e), cross(d, e));
    if along <= 0 || across.abs() > along || length <= 0 {
        return None;
    }
    let dd = len2(d);
    let rel = sub(a, p);
    // the extent: g(t) = g0 + t g1 with g1 > 0, wanted within [0, dd]
    let (g0, g1) = (dot(rel, d), along);
    // the band: h(t) = h0 + t h1, wanted |h| <= T |d|
    let (h0, h1) = (cross(d, rel), cross(d, e));
    let t = i128::from(LINE_TOLERANCE_MM);
    let twice = 2 * i128::from(length);
    // |H| beyond T |d| at the place u / (2 length), by its sign: -1 below, 1 above, 0 within
    let root = isqrt(dd as u128) as i128 + 1;
    let band = |u: i128| -> i8 {
        let h = twice * h0 + u * h1;
        let bound = twice * t;
        let beyond = h.abs() > bound * root || h * h > bound * bound * dd;
        if !beyond {
            0
        } else if h < 0 {
            -1
        } else {
            1
        }
    };
    if h1 == 0 && band(0) != 0 {
        return None;
    }
    let before = |u: i128| {
        let g = twice * g0 + u * g1;
        g < 0 || (h1 > 0 && band(u) < 0) || (h1 < 0 && band(u) > 0)
    };
    let after = |u: i128| {
        let g = twice * g0 + u * g1;
        g > twice * dd || (h1 > 0 && band(u) > 0) || (h1 < 0 && band(u) < 0)
    };
    // the least m in [0, length] with m == length or not before (2m + 1)
    let (mut lo, mut hi) = (0i64, length);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if before(2 * i128::from(mid) + 1) {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    let first = lo;
    // the greatest m in [0, length] with m == 0 or not after (2m - 1)
    let (mut lo, mut hi) = (0i64, length);
    while lo < hi {
        let mid = hi - (hi - lo) / 2;
        if after(2 * i128::from(mid) - 1) {
            hi = mid - 1;
        } else {
            lo = mid;
        }
    }
    let last = lo;
    (first < last).then_some((first, last))
}
