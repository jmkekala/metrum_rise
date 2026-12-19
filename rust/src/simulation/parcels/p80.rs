// SPDX-License-Identifier: GPL-3.0-or-later

//! PROTOTYPE of design round P80-D (`PARCEL-80`), test builds only: the cut at an outer street
//! corner. Nothing of the game reads it; it measures a design and is not the build.
//!
//! The switch is the environment variable `P80_MODE`, read once (0 or unset: off, every cut as
//! on the landed tip):
//!
//! - low two bits, the least turn: 1 a road's turn of more than 45 degrees, 2 of more than 90.
//!   With either, the block maker makes the samples on the outside of such a turn curb returns
//!   (the tight turn of section 3.9 widened to the outside), so the street side ends there and
//!   the kernel sees an inward corner (section 7.3, step 1);
//! - bit 4: the strips do NOT share the corner's fan (it goes to the outranking side as today);
//! - bit 8: the box split's land is NOT cut by the chord;
//! - bit 16: a chord may end on a street edge or a curb return (else such a corner is not cut);
//! - bit 64: design B: the block maker changes nothing (no curb returns, no side ends); the
//!   corner is a mark on the street side (here found from the outline: the middle of a run of
//!   two or more street edges of at most 1.5 m between two longer ones over which the side
//!   turns right by more than the least turn; the build takes the mark from the block maker).
//!   The strips take the mark as a boundary with its side line along the bisector (a built
//!   parcel's corner of no width); the box split's land is cut by the chord as in design A;
//! - bit 32: the piece at the chord is NOT cut in the frame of its longest frontage run.

use super::book::ParcelBook;
use super::box_split::box_split_tree;
use super::check::{frontage_flags, frontage_length};
use super::geom::{cross, dot, is_simple, isqrt, len2, polygons_overlap, round_inward, sub, twice_area};
use super::hash::mix;
use super::lot::{LotScratch, landing_lot};
use super::strips::strips_with_stats;
use super::types::{
    Block, BlockInput, BuiltParcel, EdgeKind, NO_SIDE, Point, Profile, SplitMethod, StreetSide,
};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

/// The prototype's switch (`P80_MODE`).
pub(crate) fn mode() -> u8 {
    static MODE: OnceLock<u8> = OnceLock::new();
    *MODE.get_or_init(|| {
        (std::env::var("P80_MODE").ok())
            .and_then(|v| v.parse().ok())
            .unwrap_or(0)
    })
}

/// The least turn in force: 0 none, 1 more than 45 degrees, 2 more than 90.
pub(crate) fn least() -> u8 {
    mode() & 3
}

/// Whether the block maker marks the outside of a turn with curb returns (design A of the
/// round): a least turn is in force and bit 64 is not set.
pub(crate) fn block_maker() -> bool {
    least() != 0 && mode() & 64 == 0
}

/// Whether travel direction `a` turns right into `b` by more than the least turn `least`
/// (integers: more than 45 degrees is "not together" by 20.2 rule 1, more than 90 a negative
/// dot product).
pub(crate) fn turns_right(a: Point, b: Point, least: u8) -> bool {
    let (c, d) = (cross(a, b), dot(a, b));
    match least {
        1 => c < 0 && !(d > 0 && -c <= d),
        2 => c < 0 && d < 0,
        _ => false,
    }
}

thread_local! {
    static TRACE: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
}

/// A line of the box split's trace, when one is being taken on this thread.
pub(crate) fn note(line: impl FnOnce() -> String) {
    TRACE.with(|t| {
        if let Some(lines) = t.borrow_mut().as_mut() {
            lines.push(line());
        }
    });
}

// What the chord did, by given block key: the last cut of each block wins.
static LOG: Mutex<BTreeMap<u64, Vec<String>>> = Mutex::new(BTreeMap::new());

// The chord of each corner part, by the part's key.
static CHORDS: Mutex<BTreeMap<u64, (Point, Point)>> = Mutex::new(BTreeMap::new());

/// The outline edge of corner part `block` that is its chord, when the corner piece's frame
/// rule is on (bit 32 of the mode turns it off).
pub(crate) fn chord_edge(block: &Block) -> Option<u32> {
    if least() == 0 || mode() & 32 != 0 {
        return None;
    }
    let (p, q) = *CHORDS.lock().unwrap().get(&block.key())?;
    let n = block.outline().len();
    (0..n)
        .find(|&e| {
            let (a, b) = block.edge(e);
            (a == p && b == q) || (a == q && b == p)
        })
        .map(|e| e as u32)
}

/// An inward corner of a block: street side `a` ends, `run` curb returns follow, street side
/// `b` starts, and the outline turns right by more than the least turn.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Corner {
    /// The corner point's vertex: the middle of the run of curb returns.
    pub at: usize,
    /// Direction of the last edge of the side before and the first edge of the side after.
    pub a: Point,
    pub b: Point,
    /// Curb returns between the two sides.
    pub run: usize,
    /// The first and last vertex of the rounding.
    pub first: usize,
    pub last: usize,
    /// Of marks made one (`merged`): from the first vertex of the whole rounding to its last.
    pub across: Option<Point>,
}

impl Corner {
    /// The turn in degrees (for the record only).
    pub fn degrees(&self) -> f64 {
        let (c, d) = (cross(self.a, self.b) as f64, dot(self.a, self.b) as f64);
        (-c).atan2(d).to_degrees()
    }

    // The bisector's direction into the land: the left normal of the sum of the two
    // directions, each taken as the lattice point 1 km along it.
    fn bisector(&self) -> Point {
        if let Some(d) = self.across {
            return [-d[1], d[0]];
        }
        let km = |d: Point| {
            let l = isqrt(len2(d) as u128) as i128;
            let r = |v: i64| ((v as i128 * 2_000_000 + l) / (2 * l)) as i64;
            [r(d[0]), r(d[1])]
        };
        let (a, b) = (km(self.a), km(self.b));
        [-(a[1] + b[1]), a[0] + b[0]]
    }
}

// Design B's marks, found from the outline (see the module's head).
fn marks(block: &Block, least: u8) -> Vec<Corner> {
    const SHORT: i128 = 1_500;
    let pts = block.outline();
    let n = pts.len();
    let dir = |e: usize| sub(pts[(e + 1) % n], pts[e]);
    let short = |e: usize| len2(dir(e)) <= SHORT * SHORT;
    let mut out = Vec::new();
    for s in block.sides() {
        if s.closed || s.dead_end {
            continue;
        }
        let (f, c) = (s.first_edge as usize, s.edge_count as usize);
        let mut k = 1;
        while k + 1 < c {
            if !short((f + k) % n) || short((f + k - 1) % n) {
                k += 1;
                continue;
            }
            let k0 = k;
            while k < c && short((f + k) % n) {
                k += 1;
            }
            let run = k - k0;
            if k < c && run >= 2 {
                let (a, b) = (dir((f + k0 - 1) % n), dir((f + k) % n));
                if turns_right(a, b, least) {
                    out.push(Corner {
                        at: (f + k0 + run / 2) % n,
                        a,
                        b,
                        run,
                        first: (f + k0) % n,
                        last: (f + k) % n,
                        across: None,
                    });
                }
            }
        }
    }
    out
}

// Marks of one side whose roundings lie nearer than `w` of frontage are one mark: the corner
// point is the vertex nearest the middle of the whole rounding (the earlier on a tie), the
// bisector the left normal of the chord from its first vertex to its last. Off with bit 128.
fn merged(block: &Block, marks: Vec<Corner>, w: i64) -> Vec<Corner> {
    if mode() & 128 != 0 {
        return marks;
    }
    let pts = block.outline();
    let n = pts.len();
    let sides = block.edge_sides();
    let edge = |e: usize| isqrt(len2(sub(pts[(e + 1) % n], pts[e])) as u128) as i64;
    let mut out: Vec<Corner> = Vec::new();
    for c in marks {
        if let Some(p) = out.last_mut() {
            let (mut e, mut gap) = (p.last, 0i64);
            while e != c.first && sides[e] == sides[p.last] {
                gap += edge(e);
                e = (e + 1) % n;
            }
            if e == c.first && gap < w {
                let mut whole = 0;
                let mut e = p.first;
                while e != c.last {
                    whole += edge(e);
                    e = (e + 1) % n;
                }
                let (mut e, mut l, mut best) = (p.first, 0i64, (i64::MAX, p.first));
                loop {
                    if (2 * l - whole).abs() < best.0 {
                        best = ((2 * l - whole).abs(), e);
                    }
                    if e == c.last {
                        break;
                    }
                    l += edge(e);
                    e = (e + 1) % n;
                }
                p.at = best.1;
                p.b = c.b;
                p.run += c.run;
                p.last = c.last;
                p.across = Some(sub(pts[c.last], pts[p.first]));
                continue;
            }
        }
        out.push(c);
    }
    out
}

/// Design B's marks for the strips: the corner point's vertex, the first and last vertex of
/// the rounding and the bisector's direction.
pub(crate) fn strip_marks(block: &Block, w: i64) -> Vec<(usize, usize, usize, Point)> {
    if least() == 0 || mode() & 64 == 0 {
        return Vec::new();
    }
    (merged(block, marks(block, least()), w).iter())
        .map(|c| (c.at, c.first, c.last, c.bisector()))
        .collect()
}

/// The inward corners of `block` between two live sides that are no dead ends, in side order
/// (design A), or its marks (design B).
pub(crate) fn corners(block: &Block, least: u8) -> Vec<Corner> {
    if mode() & 64 != 0 {
        return marks(block, least);
    }
    let pts = block.outline();
    let n = pts.len();
    let (kinds, sides) = (block.edge_kinds(), block.edge_sides());
    let dir = |e: usize| sub(pts[(e + 1) % n], pts[e]);
    let mut out = Vec::new();
    for (si, s) in block.sides().iter().enumerate() {
        if s.closed || s.dead_end {
            continue;
        }
        let last = (s.first_edge as usize + s.edge_count as usize - 1) % n;
        let (mut j, mut run) = ((last + 1) % n, 0);
        while kinds[j] == EdgeKind::CurbReturn && run < n {
            j = (j + 1) % n;
            run += 1;
        }
        if kinds[j] != EdgeKind::Street || sides[j] == NO_SIDE || sides[j] as usize == si {
            continue;
        }
        let t = &block.sides()[sides[j] as usize];
        if t.dead_end || t.first_edge as usize != j {
            continue;
        }
        let (a, b) = (dir(last), dir(j));
        if turns_right(a, b, least) {
            out.push(Corner {
                at: (last + 1 + run / 2) % n,
                a,
                b,
                run,
                first: (last + 1) % n,
                last: j,
                across: None,
            });
        }
    }
    out
}

// Where the ray from vertex `p` along `u` first meets the outline: the edge and the point (a
// vertex of that edge, or a new point rounded inward against it).
fn first_hit(pts: &[Point], p: usize, u: Point) -> Option<(usize, Point)> {
    let n = pts.len();
    let mut best: Option<(i128, i128, usize, i128)> = None;
    for k in 0..n {
        if k == p || (k + 1) % n == p {
            continue;
        }
        let (e0, e1) = (pts[k], pts[(k + 1) % n]);
        let e = sub(e1, e0);
        let mut den = cross(u, e);
        if den == 0 {
            continue;
        }
        let w = sub(e0, pts[p]);
        let (mut tn, mut sn) = (cross(w, e), cross(w, u));
        if den < 0 {
            (den, tn, sn) = (-den, -tn, -sn);
        }
        if tn <= 0 || sn < 0 || sn >= den {
            continue;
        }
        if best.is_none_or(|b| tn * b.1 < b.0 * den) {
            best = Some((tn, den, k, sn));
        }
    }
    let (_, den, k, sn) = best?;
    let (e0, e1) = (pts[k], pts[(k + 1) % n]);
    if sn == 0 {
        return Some((k, e0));
    }
    let e = sub(e1, e0);
    let num = [
        e0[0] as i128 * den + e[0] as i128 * sn,
        e0[1] as i128 * den + e[1] as i128 * sn,
    ];
    Some((k, round_inward(num, den, e0, e1)))
}

fn street_length(input: &BlockInput) -> i64 {
    let n = input.outline.len();
    (0..n)
        .filter(|&i| input.edge_kind[i] == EdgeKind::Street)
        .map(|i| super::geom::round_len(len2(sub(input.outline[(i + 1) % n], input.outline[i]))))
        .sum()
}

// One part of a chord split: the outline's vertices `from..=to` (cyclic), `q` put before the
// closing chord or after it when it is a new point on edge `k`.
fn part(block: &Block, idx: &[usize], lead: Option<Point>, tail: Option<Point>, k: usize, key: u64) -> BlockInput {
    let pts = block.outline();
    let n = pts.len();
    let mut outline = Vec::new();
    let mut kind = Vec::new();
    let mut side = Vec::new();
    if let Some(q) = lead {
        // q, then the rest of edge k
        outline.push(q);
        kind.push(block.edge_kinds()[k]);
        side.push(block.edge_sides()[k]);
    }
    for (i, &v) in idx.iter().enumerate() {
        outline.push(pts[v]);
        let last = i + 1 == idx.len();
        if !last {
            kind.push(block.edge_kinds()[v]);
            side.push(block.edge_sides()[v]);
        } else if tail.is_some() {
            // the start of edge k up to q
            debug_assert_eq!(v, k);
            kind.push(block.edge_kinds()[k]);
            side.push(block.edge_sides()[k]);
        } else {
            kind.push(EdgeKind::Land);
            side.push(NO_SIDE);
        }
    }
    if let Some(q) = tail {
        outline.push(q);
        kind.push(EdgeKind::Land);
        side.push(NO_SIDE);
    }
    let _ = n;
    // the sides that still hold a street edge, renumbered
    let mut map: Vec<u32> = Vec::new();
    let mut sides = Vec::new();
    for i in 0..outline.len() {
        if kind[i] != EdgeKind::Street || side[i] == NO_SIDE {
            side[i] = NO_SIDE;
            continue;
        }
        let at = map.iter().position(|&s| s == side[i]).unwrap_or_else(|| {
            let s = &block.sides()[side[i] as usize];
            map.push(side[i]);
            sides.push(StreetSide {
                start_key: s.start_key,
                end_key: s.end_key,
                dead_end: s.dead_end,
            });
            map.len() - 1
        });
        side[i] = at as u32;
    }
    BlockInput {
        corners: Vec::new(),
        key,
        outline,
        edge_kind: kind,
        edge_side: side,
        sides,
        built: Vec::new(),
    }
}

// The chord at corner `c` of `block`: its two parts, or why it is not made.
fn chord(block: &Block, c: &Corner, profile: &Profile, flags: u8) -> Result<[Block; 2], String> {
    let pts = block.outline();
    let n = pts.len();
    let p = c.at;
    let (k, q) = first_hit(pts, p, c.bisector()).ok_or("no hit")?;
    let on_street = block.edge_kinds()[k] != EdgeKind::Land;
    if on_street && flags & 16 == 0 {
        return Err(format!("ends on {:?}", block.edge_kinds()[k]));
    }
    let chord_mm = super::geom::round_len(len2(sub(q, pts[p])));
    // the hit as a vertex of the outline, or a new point on edge k
    let hit = if q == pts[k] {
        Some(k)
    } else if q == pts[(k + 1) % n] {
        Some((k + 1) % n)
    } else {
        None
    };
    let walk = |from: usize, to: usize| {
        let mut v = vec![from];
        let mut i = from;
        while i != to {
            i = (i + 1) % n;
            v.push(i);
        }
        v
    };
    let keys = [0u64, 1].map(|i| mix(block.key() ^ mix(0xC0E0 + i)));
    let mut inputs = match hit {
        Some(h) => [
            part(block, &walk(p, h), None, None, k, keys[0]),
            part(block, &walk(h, p), None, None, k, keys[1]),
        ],
        None => [
            part(block, &walk(p, k), None, Some(q), k, keys[0]),
            part(block, &walk((k + 1) % n, p), Some(q), None, k, keys[1]),
        ],
    };
    let least_area = 2 * profile.rect_width as i128 * profile.rect_depth as i128;
    for input in &inputs {
        if !is_simple(&input.outline) || twice_area(&input.outline) <= 0 {
            return Err("a part is no simple polygon".into());
        }
        if street_length(input) < profile.rect_width {
            return Err(format!("a part has {} mm of street", street_length(input)));
        }
        if twice_area(&input.outline) < least_area {
            return Err("a part is under the least area".into());
        }
        // the root's third test (8.5): the building rectangle at the part's own street edges
        let front: Vec<bool> = (input.edge_kind.iter()).map(|&k| k == EdgeKind::Street).collect();
        let mut scratch = super::rect::RectScratch::default();
        if super::rect::rect_fit(&input.outline, &front, profile.rect_width, profile.rect_depth, &mut scratch).is_none() {
            return Err("a part has no room for the building rectangle".into());
        }
    }
    for b in block.built() {
        let home: Vec<usize> = (0..2)
            .filter(|&i| polygons_overlap(&inputs[i].outline, &b.polygon))
            .collect();
        match home[..] {
            [i] => inputs[i].built.push(BuiltParcel {
                polygon: b.polygon.clone(),
            }),
            [] => {}
            _ => return Err("a built parcel lies on the chord".into()),
        }
    }
    let [x, y] = inputs;
    match (Block::new(&x), Block::new(&y)) {
        (Ok(x), Ok(y)) => {
            let _ = chord_mm;
            let mut chords = CHORDS.lock().unwrap();
            chords.insert(x.key(), (pts[p], q));
            chords.insert(y.key(), (pts[p], q));
            Ok([x, y])
        }
        (x, y) => Err(format!("block refused: {:?} {:?}", x.err(), y.err())),
    }
}

/// The parts of a given block of the box split: cut at each inward corner by the chord from
/// the corner point along the bisector to the first point of the outline.
pub(crate) fn corner_parts(block: Block, profile: &Profile) -> Vec<Block> {
    let flags = mode();
    let key = block.key();
    let mut lines = Vec::new();
    let (mut done, mut todo) = (Vec::new(), vec![block]);
    let mut guard = 0;
    while let Some(b) = todo.pop() {
        let mut cut = None;
        let found = corners(&b, least());
        let found = if flags & 64 != 0 { merged(&b, found, profile.rect_width) } else { found };
        for c in found {
            guard += 1;
            let at = b.outline()[c.at];
            match chord(&b, &c, profile, flags) {
                Ok(parts) if guard < 64 => {
                    lines.push(format!(
                        "chord key={key} at=[{},{}] turn={:.1} run={} taken areas_m2=[{:.1},{:.1}]",
                        at[0],
                        at[1],
                        c.degrees(),
                        c.run,
                        twice_area(parts[0].outline()) as f64 / 2.0e6,
                        twice_area(parts[1].outline()) as f64 / 2.0e6
                    ));
                    cut = Some(parts);
                    break;
                }
                Ok(_) => {}
                Err(why) => lines.push(format!(
                    "chord key={key} at=[{},{}] turn={:.1} run={} refused: {why}",
                    at[0],
                    at[1],
                    c.degrees(),
                    c.run
                )),
            }
        }
        match cut {
            Some([x, y]) => {
                todo.push(y);
                todo.push(x);
            }
            None => done.push(b),
        }
    }
    if !lines.is_empty() {
        LOG.lock().unwrap().insert(key, lines);
    }
    done
}

fn hash_of(polygon: &[Point], origin: Point) -> u64 {
    let mut h = 0u64;
    for p in polygon {
        h = mix(h ^ mix((p[0] + origin[0]) as u64) ^ (p[1] + origin[1]) as u64);
    }
    h
}

/// The record of every painted block of `book`: one line a free parcel, one a cut, one a
/// corner of a cut's copy, then what the chord did.
pub(crate) fn report(book: &ParcelBook) -> Vec<String> {
    let mut out = Vec::new();
    let mut flags = Vec::new();
    for (key, entry) in book.painted_blocks() {
        let o = entry.origin;
        for rec in &entry.cut.cuts {
            let profile = rec.cut.profile();
            out.push(format!(
                "P80C origin={},{} block={key} cut={:?} zoned_mm={} failed={} no_parcels={:?} built={}",
                o[0],
                o[1],
                rec.cut.least(),
                rec.zoned_mm,
                rec.failed,
                rec.no_parcels,
                rec.copy.built().len(),
            ));
            // every turn the block maker marked, whatever the least turn in force
            for c in corners(&rec.copy, 1) {
                let at = rec.copy.outline()[c.at];
                out.push(format!(
                    "P80K origin={},{} block={key} cut={:?} method={:?} at=[{},{}] turn={:.1} run={}",
                    o[0],
                    o[1],
                    rec.cut.least(),
                    profile.method,
                    at[0],
                    at[1],
                    c.degrees(),
                    c.run
                ));
            }
        }
        for (pi, part) in entry.cut.parts.iter().enumerate() {
            let profile = part.cut.profile();
            let end = (entry.cut.parts.get(pi + 1)).map_or(entry.cut.free, |p| p.first) as usize;
            let violations = super::check::check_parcels(
                &part.block,
                &profile,
                &entry.cut.parcels[part.first as usize..end],
            );
            if violations.total() != 0 {
                out.push(format!(
                    "P80V origin={},{} block={key} cut={:?} part={pi} violations={violations:?}",
                    o[0],
                    o[1],
                    part.cut.least()
                ));
            }
            for parcel in &entry.cut.parcels[part.first as usize..end] {
                frontage_flags(&part.block, &parcel.polygon, &mut flags);
                out.push(format!(
                    "P80P origin={},{} block={key} cut={:?} method={:?} part={pi} area_m2={:.3} front_mm={} nv={} hash={} grain_m2={} w={} d={} gw={} depth={}",
                    o[0],
                    o[1],
                    part.cut.least(),
                    profile.method,
                    twice_area(&parcel.polygon) as f64 / 2.0e6,
                    frontage_length(&parcel.polygon, &flags),
                    parcel.polygon.len(),
                    hash_of(&parcel.polygon, o),
                    profile.greatest_area / 1_000_000,
                    profile.rect_width,
                    profile.rect_depth,
                    profile.greatest_width,
                    profile.depth,
                ));
            }
        }
    }
    for lines in LOG.lock().unwrap().values() {
        out.extend(lines.iter().map(|l| format!("P80L {l}")));
    }
    out
}

/// The trace of block `key`: for each part the box split's candidates with the test that
/// refused each, or the strips' counts; and for `need` the landing lot's answer on each free
/// parcel.
pub(crate) fn trace(book: &ParcelBook, key: u64, need: Option<(i64, i64)>) -> Vec<String> {
    let mut out = Vec::new();
    let Some(entry) = book.free_block(key) else {
        return out;
    };
    let mut flags = Vec::new();
    for rec in &entry.cut.cuts {
        let b = &rec.copy;
        let mut runs: Vec<(String, f64, usize)> = Vec::new();
        for i in 0..b.outline().len() {
            let (x, y) = b.edge(i);
            let l = super::geom::round_len(len2(sub(y, x))) as f64 / 1000.0;
            let k = match b.edge_kinds()[i] {
                EdgeKind::Land => if rec.unzoned.get(i).copied().unwrap_or(false) { "U".to_string() } else { "L".to_string() },
                EdgeKind::Street => format!("S{}", b.edge_sides()[i]),
                EdgeKind::CurbReturn => "R".to_string(),
            };
            match runs.last_mut() {
                Some(r) if r.0 == k => { r.1 += l; r.2 += 1; }
                _ => runs.push((k, l, 1)),
            }
        }
        out.push(format!(
            "P80T copy cut={:?} sides={} built={} runs {}",
            rec.cut.least(),
            b.sides().len(),
            b.built().len(),
            runs.iter().map(|r| format!("{}:{:.1}m/{}", r.0, r.1, r.2)).collect::<Vec<_>>().join(" ")
        ));
    }
    for (pi, part) in entry.cut.parts.iter().enumerate() {
        let profile = part.cut.profile();
        let b = &part.block;
        out.push(format!(
            "P80T part={pi} cut={:?} method={:?} vertices={} area_m2={:.1} sides={} built={} street_mm={} w={} d={} grain_m2={} gw={} depth={}",
            part.cut.least(),
            profile.method,
            b.outline().len(),
            twice_area(b.outline()) as f64 / 2.0e6,
            b.sides().len(),
            b.built().len(),
            (0..b.outline().len())
                .filter(|&i| b.edge_kinds()[i] == EdgeKind::Street)
                .map(|i| {
                    let (x, y) = b.edge(i);
                    super::geom::round_len(len2(sub(y, x)))
                })
                .sum::<i64>(),
            profile.rect_width,
            profile.rect_depth,
            profile.greatest_area / 1_000_000,
            profile.greatest_width,
            profile.depth,
        ));
        out.push(format!(
            "P80T   outline {}",
            (0..b.outline().len())
                .map(|i| format!(
                    "{:.1},{:.1}{}",
                    b.outline()[i][0] as f64 / 1000.0,
                    b.outline()[i][1] as f64 / 1000.0,
                    match b.edge_kinds()[i] {
                        EdgeKind::Land => "L".to_string(),
                        EdgeKind::Street => format!("S{}", b.edge_sides()[i]),
                        EdgeKind::CurbReturn => "R".to_string(),
                    }
                ))
                .collect::<Vec<_>>()
                .join(" ")
        ));
        match profile.method {
            SplitMethod::BoxSplit => {
                TRACE.with(|t| *t.borrow_mut() = Some(Vec::new()));
                let split = box_split_tree(b, &profile);
                let lines = TRACE.with(|t| t.borrow_mut().take()).unwrap_or_default();
                out.extend(lines.into_iter().map(|l| format!("P80T   {l}")));
                out.push(format!("P80T   stats {:?} parcels={}", split.stats, split.parcels.len()));
            }
            SplitMethod::Strips => {
                let (parcels, stats) = strips_with_stats(b, &profile);
                out.push(format!("P80T   stats {stats:?} parcels={}", parcels.len()));
                for p in &parcels {
                    out.push(format!(
                        "P80T   strip parcel area_m2={:.1} front=[{},{}] pieces={} nv={} anchor={:?}",
                        twice_area(&p.polygon) as f64 / 2.0e6,
                        p.front_start,
                        p.front_end,
                        p.pieces,
                        p.polygon.len(),
                        p.anchor
                    ));
                }
            }
        }
        let Some(need) = need else { continue };
        let end = (entry.cut.parts.get(pi + 1)).map_or(entry.cut.free, |p| p.first) as usize;
        for parcel in &entry.cut.parcels[part.first as usize..end] {
            frontage_flags(b, &parcel.polygon, &mut flags);
            let mut s = LotScratch::default();
            let lot = landing_lot(b, &parcel.polygon, &flags, &profile, need, &mut s);
            let ends = super::lot::p80_lot_ends(b, &parcel.polygon, &flags, &profile, need, &mut s);
            out.push(format!(
                "P80T   lot of parcel area_m2={:.1}: {lot:?}; ends (corner or low first) {ends:?}",
                twice_area(&parcel.polygon) as f64 / 2.0e6
            ));
        }
    }
    out
}

// The hard cases of the design, by coordinates: printed, and meaningful only under
// `P80_MODE=65` (design B). Each land is a street chain of straight legs and roundings of 5 m
// with the land on its left, 70 m deep.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::parcels::land_use::LandUse;

    // A wrap of land: legs `(length in m, street)` joined by right turns in degrees (0: none).
    fn wrap(legs: &[(f64, bool)], turns: &[f64]) -> Block {
        let (r, deep) = (5.0f64, 70.0f64);
        let mut chain: Vec<([f64; 2], bool)> = Vec::new();
        let mut back: Vec<[f64; 2]> = Vec::new();
        let (mut p, mut h) = ([0.0f64, 0.0], 0.0f64);
        let dir = |h: f64| [h.to_radians().cos(), -h.to_radians().sin()];
        let left = |h: f64| [h.to_radians().sin(), h.to_radians().cos()];
        for (i, &(len, street)) in legs.iter().enumerate() {
            chain.push((p, street));
            back.push([p[0] + deep * left(h)[0], p[1] + deep * left(h)[1]]);
            p = [p[0] + len * dir(h)[0], p[1] + len * dir(h)[1]];
            let turn = turns.get(i).copied().unwrap_or(0.0);
            if turn > 0.0 {
                let c = [p[0] - r * left(h)[0], p[1] - r * left(h)[1]];
                let steps = (turn / 5.0).ceil() as usize;
                for k in 0..steps {
                    let a = h + turn * k as f64 / steps as f64;
                    chain.push(([c[0] + r * left(a)[0], c[1] + r * left(a)[1]], street));
                    back.push([c[0] + (r + deep) * left(a)[0], c[1] + (r + deep) * left(a)[1]]);
                }
                h += turn;
                p = [c[0] + r * left(h)[0], c[1] + r * left(h)[1]];
            }
        }
        chain.push((p, false));
        back.push([p[0] + deep * left(h)[0], p[1] + deep * left(h)[1]]);
        let mm = |q: [f64; 2]| [(q[0] * 1000.0).round() as i64, (q[1] * 1000.0).round() as i64];
        let mut outline: Vec<Point> = Vec::new();
        let mut edge_kind = Vec::new();
        let mut edge_side = Vec::new();
        for &(q, street) in &chain {
            outline.push(mm(q));
            edge_kind.push(if street { EdgeKind::Street } else { EdgeKind::Land });
            edge_side.push(if street { 0 } else { NO_SIDE });
        }
        for &q in back.iter().rev() {
            outline.push(mm(q));
            edge_kind.push(EdgeKind::Land);
            edge_side.push(NO_SIDE);
        }
        Block::new(&BlockInput {
            corners: Vec::new(),
            key: 0x80C0,
            outline,
            edge_kind,
            edge_side,
            sides: vec![StreetSide {
                start_key: 11,
                end_key: 12,
                dead_end: false,
            }],
            built: Vec::new(),
        })
        .unwrap()
    }

    fn show(name: &str, block: &Block) {
        let m2 = |p: &[Point]| twice_area(p) as f64 / 2.0e6;
        let found = corners(block, least());
        eprintln!(
            "P80H {name}: land {:.1} m2, marks {:?}",
            m2(block.outline()),
            found
                .iter()
                .map(|c| format!("{:?} turn {:.1}", block.outline()[c.at], c.degrees()))
                .collect::<Vec<_>>()
        );
        let industry = LandUse::IndustrialLow.profile_in_force();
        let parts = corner_parts(block.clone(), &industry);
        let mut flags = Vec::new();
        let mut total = 0.0;
        for part in &parts {
            let split = box_split_tree(part, &industry);
            let rows: Vec<String> = (split.parcels.iter())
                .map(|p| {
                    frontage_flags(part, &p.polygon, &mut flags);
                    total += m2(&p.polygon);
                    format!("{:.0}/{:.0}m", m2(&p.polygon), frontage_length(&p.polygon, &flags) as f64 / 1000.0)
                })
                .collect();
            eprintln!("P80H   box part {:.1} m2: parcels (m2/front) {rows:?} unbuilt_roots={}", m2(part.outline()), split.stats.unbuilt_roots);
        }
        eprintln!("P80H   box total in parcels {total:.1} m2; chord log {:?}", LOG.lock().unwrap().get(&block.key()));
        let houses = LandUse::ResidentialLow.profile_in_force();
        let (parcels, stats) = strips_with_stats(block, &houses);
        let rows: Vec<String> = (parcels.iter())
            .map(|p| format!("{:.0}/{:.1}m", m2(&p.polygon), (p.front_end - p.front_start) as f64 / 1000.0))
            .collect();
        eprintln!(
            "P80H   strips {} parcels, {:.1} m2, unbuilt={} no_rear={} violations={}: {rows:?}",
            parcels.len(),
            parcels.iter().map(|p| m2(&p.polygon)).sum::<f64>(),
            stats.unbuilt,
            stats.no_rear,
            super::super::check::check_parcels(block, &houses, &parcels).total()
        );
    }

    #[test]
    #[ignore = "prototype P80-D: the hard cases, printed (run with P80_MODE=65)"]
    fn p80_hard_cases() {
        let s = true;
        show("an acute corner, 130 degrees", &wrap(&[(140.0, s), (140.0, s)], &[130.0]));
        show("a right angle", &wrap(&[(140.0, s), (140.0, s)], &[90.0]));
        show("just over the least turn, 50 degrees", &wrap(&[(140.0, s), (140.0, s)], &[50.0]));
        show("just under it, 40 degrees", &wrap(&[(140.0, s), (140.0, s)], &[40.0]));
        show("two corners 10 m apart", &wrap(&[(140.0, s), (10.0, s), (140.0, s)], &[90.0, 90.0]));
        show("two corners 40 m apart", &wrap(&[(140.0, s), (40.0, s), (140.0, s)], &[90.0, 90.0]));
        show("a stub of 15 m round the corner", &wrap(&[(140.0, s), (15.0, s), (100.0, false)], &[90.0, 0.0]));
        show("one leg zoned", &wrap(&[(140.0, s), (140.0, false)], &[90.0]));
    }

    #[test]
    #[ignore = "prototype P80-D: the strips' parcels at a shallow corner, printed"]
    fn p80_shallow_corner() {
        let turn: f64 = std::env::var("P80_TURN").ok().and_then(|t| t.parse().ok()).unwrap_or(50.0);
        let block = wrap(&[(140.0, true), (140.0, true)], &[turn]);
        let houses = LandUse::ResidentialLow.profile_in_force();
        let (parcels, _) = strips_with_stats(&block, &houses);
        for p in parcels.iter().filter(|p| p.polygon.len() > 4) {
            eprintln!(
                "P80S {:.1} m2 front {}..{}: {:?}",
                twice_area(&p.polygon) as f64 / 2.0e6,
                p.front_start,
                p.front_end,
                p.polygon
            );
        }
    }
}
