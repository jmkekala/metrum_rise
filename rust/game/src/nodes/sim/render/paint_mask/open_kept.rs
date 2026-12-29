// SPDX-License-Identifier: GPL-3.0-or-later

//! Open land's keep-empty frontage as the outlines draw it (`docs/parcels.md` section 20.32,
//! "As built: round U4"): the curb lines of the street sides of open land where a keep-empty line
//! wins, read off the store's curb and the book's lines. Land-use frontage on open land is drawn
//! by the open entries' own zoning; frontage kept empty makes no entry, so it is drawn from here.
//! Nothing is drawn along open land that no keep-empty line keeps.
//!
//! **The unit** is a street side of open land between road ends (`BlockStore::open_pieces_in`),
//! named by a hash of its edges ([`piece_key`]): its zoning is [`match_run`] on its edges, the
//! line step's own (`book/lines.rs`), and its keep-empty pieces become curb lines as the drag's
//! stretch puts them ([`open_curbs`]).
//!
//! **Which chunk draws a piece**: the render chunk holding its first point. The keep-empty line
//! that wins at that point lies within the tolerance `T` of it, so the chunk finds every piece it
//! draws from the keep-empty lines whose grown boxes meet its square: with none, it reads nothing
//! else (open land without frontage kept empty costs one lookup of the lines' cell index).

use super::{CHUNK_MM, chunk_box, in_chunk, revision_hasher};
use crate::nodes::sim::paint::open_curbs;
use crate::simulation::parcels::blocks::BlockStore;
use crate::simulation::parcels::frontage::{
    FrontageLines, LINE_TOLERANCE_MM, LineValue, MatchCounters, match_run,
};
use crate::simulation::parcels::types::Point;
use std::collections::BTreeMap;
use std::hash::Hasher;

/// The curb lines of one street side of open land kept empty (module documentation), in world
/// millimetres, each with its value.
pub(crate) type KeptLines = Vec<(LineValue, Vec<Point>)>;

/// The name of the street side of open land with edges `edges` (the run's order): a hash of
/// them, the same in every run. `O(e)`.
pub(crate) fn piece_key(edges: &[[Point; 2]]) -> u64 {
    let mut h = revision_hasher();
    for [a, b] in edges {
        for v in [a[0], a[1], b[0], b[1]] {
            h.write_i64(v);
        }
    }
    h.finish()
}

/// The keep-empty curb lines of the side `edges` under `lines`, in order along it. `O(m + q e)`
/// for the match and the `q` pieces kept over the side's `e` edges.
pub(super) fn piece_kept(edges: &[[Point; 2]], lines: &FrontageLines) -> KeptLines {
    let zoning = match_run(edges, lines, &mut MatchCounters::default());
    let mut out = Vec::new();
    open_curbs(edges, &zoning, |v| v == LineValue::KeepEmpty, &mut out);
    out
}

/// The render chunk holding `p`.
pub(super) fn chunk_of(p: Point) -> [i32; 2] {
    [
        p[0].div_euclid(CHUNK_MM) as i32,
        p[1].div_euclid(CHUNK_MM) as i32,
    ]
}

// The box of `points` grown by `T`: the box the lines' index holds a line by.
fn grown_box(points: &[Point]) -> [i64; 4] {
    let t = LINE_TOLERANCE_MM;
    (points.iter()).fold([i64::MAX, i64::MAX, i64::MIN, i64::MIN], |b, p| {
        [
            b[0].min(p[0] - t),
            b[1].min(p[1] - t),
            b[2].max(p[0] + t),
            b[3].max(p[1] + t),
        ]
    })
}

fn boxes_meet(a: [i64; 4], b: [i64; 4]) -> bool {
    a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3]
}

/// The street sides of open land a keep-empty line meeting `area` (world millimetres) can keep,
/// by key: the sides near each keep-empty line whose grown box meets `area`. Empty, with only
/// the lines' index read, when no keep-empty line meets it. `O(c + L)` for the index's cells and
/// lines under the area, then per keep-empty line `BlockStore::open_pieces_in`'s cost; `ids` is
/// scratch.
pub(super) fn kept_sides(
    store: &BlockStore,
    lines: &FrontageLines,
    area: [i64; 4],
    ids: &mut Vec<u64>,
) -> BTreeMap<u64, Vec<[Point; 2]>> {
    let mut sides = BTreeMap::new();
    lines.in_box(area, ids);
    for &id in ids.iter() {
        let Some(line) = lines.get(id) else {
            continue;
        };
        if line.value != LineValue::KeepEmpty {
            continue;
        }
        let b = grown_box(&line.points);
        if !boxes_meet(b, area) {
            continue;
        }
        for edges in store.open_pieces_in(b) {
            sides.entry(piece_key(&edges)).or_insert(edges);
        }
    }
    sides
}

/// The keep-empty curb lines of open land chunk `chunk` draws (module documentation), by
/// ascending side key, into `out` (cleared first); `ids` is scratch. `O(c + L)` with no
/// keep-empty line near the chunk, else a match a side found.
pub(super) fn open_kept_in_chunk(
    store: &BlockStore,
    lines: &FrontageLines,
    chunk: [i32; 2],
    ids: &mut Vec<u64>,
    out: &mut Vec<(u64, KeptLines)>,
) {
    out.clear();
    let (lo, hi) = chunk_box(chunk);
    let square = [lo[0], lo[1], hi[0], hi[1]];
    for (key, edges) in kept_sides(store, lines, square, ids) {
        let mut kept = piece_kept(&edges, lines);
        kept.retain(|(_, points)| points.first().is_some_and(|&p| in_chunk(p, chunk)));
        if !kept.is_empty() {
            out.push((key, kept));
        }
    }
}
