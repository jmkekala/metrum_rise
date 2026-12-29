// SPDX-License-Identifier: GPL-3.0-or-later

//! The strips (`docs/parcels.md` sections 7 and 9.1): the split method for house land.
//!
//! Every street gets the land nearest to it, up to the profile depth, and that land is sliced
//! into parcels by side lines square to the street. The land a street takes and its rear line
//! come from a straight skeleton of the block in which only street edges move.
//!
//! This file owns the entry point, the treatment of built parcels (9.1) and the re-cut of
//! large parcels (7.3, step 14). `prep` is the preparation in integers (7.2), `skeleton` the
//! wavefront (7.4), `mesh` the half-edge mesh every wall point lives in, with the only
//! floating-point operations the strips may use (section 12), and `rows` one cut of a block:
//! the order of work of 7.3.
//!
//! The split reads what the block says: a dead end is a street side flagged
//! [`BlockSide::dead_end`](super::types::BlockSide), given by the block maker. Nothing here
//! guesses a dead end from the outline's shape.
//!
//! **Cost.** One cut is the skeleton (`O(n^2)` for `n` outline edges, `O(n^2 log n)` at
//! worst) and the rows (`O(k (H + v n + v^2))` for `k` pieces, `H` half-edges and `v`
//! vertices per parcel); see `skeleton` and `rows`. With built parcels the block is cut once
//! as if nothing were built, and each region of free land that lost a parcel once more; on
//! top of that come the built parcels' curb intervals (`O(b e)` per side of `e` edges for
//! `b` built vertices, found once per side), their points on the walls (`O(b H)`) and the
//! region step over every built and kept parcel. Measured in `docs/parcels.md` section 13.5.

pub mod dead_ends;
mod mesh;
mod prep;
mod rim;
mod rows;
mod skeleton;
#[cfg(test)]
pub(super) mod fixtures;
#[cfg(test)]
pub(super) mod tests;

use super::box_split;
use super::box_split::cut::{Ring, TAG_BLOCKED};
use super::box_split::regions::{RegionInput, free_regions};
use super::check::{frontage_flags, frontage_length, rectangle_fits};
use super::geom::{
    Place, bounds, boxes_apart, cross, dot, inside_land, len2, point_in_polygon, polygons_overlap,
    round_len, sub as minus, twice_area,
};
use super::hash::{mix, point_key};
use super::rect::{RectScratch, rect_fit};
use super::types::{
    Block, BlockInput, BuiltParcel, EdgeKind, NO_SIDE, Parcel, ParcelKind, Point, Profile,
    StreetSide, UnzonedCurb,
};
use prep::Prep;

/// Counts of one block's strips, for tests and records.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StripsStats {
    /// Cuts in which the skeleton failed, and regions that were no valid block: no parcels
    /// there.
    pub skeleton_failed: u32,
    /// Cuts in which a shallow stretch gave up and the skeleton was grown once more.
    pub grown_twice: u32,
    /// Boundaries whose side line found no rear (section 7.5).
    pub no_rear: u32,
    /// Failing groups that joined a neighbour.
    pub joins: u32,
    /// Parcels cut back to a flat rear.
    pub flat_rears: u32,
    /// Groups the last resort made pass.
    pub last_resorts: u32,
    /// Groups left unbuilt.
    pub unbuilt: u32,
    /// Of the unbuilt groups, those whose face is no simple polygon that begins with its whole
    /// curb (section 7.5).
    pub not_polygon: u32,
    /// Passing parcels dropped at the output: they overlap an earlier parcel, or (with built
    /// parcels) fail the block's own final tests.
    pub dropped: u32,
    /// Large parcels replaced by the pieces of their re-cut.
    pub recut: u32,
    /// With built parcels: parcels of the free cut that were given up.
    pub lost: u32,
    /// With built parcels: regions of free land cut as blocks of their own.
    pub regions: u32,
    /// With built parcels: regions of free land that are one piece of one parcel of the free
    /// cut and pass the parcel test, each taken as one parcel with no cut of its own (the
    /// amendment of `docs/parcels.md` section 9.1, step 5, 2026-12-12).
    pub pieces: u32,
}

/// Cuts one block by the strips and returns its free parcels. The block's built parcels are
/// kept out of them; the caller passes those through unchanged.
///
/// Without built parcels the output is in side and frontage order. With built parcels
/// (section 9.1) the parcels of the free cut that share no area with a built parcel come
/// first, byte for byte as they were, then the new parcels of the regions that lost one.
pub fn strips(block: &Block, profile: &Profile) -> Vec<Parcel> {
    strips_with_stats(block, profile).0
}

/// As [`strips`], with the run's counts.
pub fn strips_with_stats(block: &Block, profile: &Profile) -> (Vec<Parcel>, StripsStats) {
    strips_beside_unzoned(block, profile, &[])
}

/// As [`strips_with_stats`] for a cut's copy of a block zoned by frontage (`docs/parcels.md`
/// section 20.3, step 2.1): `unzoned` flags each edge of the copy's outline that is unzoned
/// curb (`CutRecord::unzoned`; empty: none), and each run of curb returns between a street
/// edge and such an edge is a run's corner (section 7.3, step 2). With no flag set the cut is
/// [`strips_with_stats`]'s, byte for byte. The cost of the strips, and `O(n)` per region of
/// free land to carry the flags to it.
pub(in crate::simulation::parcels) fn strips_beside_unzoned(
    block: &Block,
    profile: &Profile,
    unzoned: &[UnzonedCurb],
) -> (Vec<Parcel>, StripsStats) {
    let mut st = StripsStats::default();
    let mut scratch = Scratch::default();
    // 9.1, step 1: the block cut with no built parcel
    let free = cut(block, profile, &[], unzoned, &mut st, &mut scratch);
    if block.built().is_empty() {
        return (free, st);
    }
    let out = keep_round_built(block, profile, free, unzoned, &mut st, &mut scratch);
    (out, st)
}

/// The leg of its street side each outline edge lies on (`docs/parcels.md` section 7.2): a
/// number that differs between two legs of one side, and -1 for a bend edge and for an edge
/// without a side. Read by the joined plots (section 10.2), which may not run round a bend or
/// a live outer street corner (`PARCEL-80`: a leg is parted at the corner point).
///
/// `O(n k)` for `n` edges with `k` edges inside the bend rule's reach, as the preparation.
pub(super) fn legs(block: &Block, profile: &Profile) -> Vec<i32> {
    Prep::new(block, profile, &[]).group_legs()
}

// The prototype's recorded results are of the strips before the amendment of section 9.1 step 5
// (2026-12-12): its tests compare against them with the amendment held off on their thread.
#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static WITHOUT_AMENDMENT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `f` with the amendment of section 9.1 step 5 held off on this thread, as the strips
/// were cut before it: what the prototype's recorded results compare with. Tests only.
#[cfg(test)]
pub(in crate::simulation::parcels) fn without_amendment<T>(f: impl FnOnce() -> T) -> T {
    WITHOUT_AMENDMENT.with(|c| c.set(true));
    let out = f();
    WITHOUT_AMENDMENT.with(|c| c.set(false));
    out
}

// Whether the amendment of section 9.1 step 5 applies (always, but in a test that holds it off).
#[cfg(any(test, feature = "test-support"))]
fn amended() -> bool {
    !WITHOUT_AMENDMENT.with(|c| c.get())
}

#[cfg(not(any(test, feature = "test-support")))]
fn amended() -> bool {
    true
}

#[derive(Default)]
struct Scratch {
    rect: RectScratch,
    front: Vec<bool>,
}

// One cut of a block working round `built`, large parcels cut again; `unzoned` as
// `strips_beside_unzoned` has it.
fn cut(
    block: &Block,
    profile: &Profile,
    built: &[BuiltParcel],
    unzoned: &[UnzonedCurb],
    st: &mut StripsStats,
    scratch: &mut Scratch,
) -> Vec<Parcel> {
    let prep = Prep::new(block, profile, built);
    let out = rows::cut_rows(&prep, unzoned, st);
    recut_large(block, profile, out, st, scratch)
}

// Step 14 of section 7.3, the re-cut of large parcels. A passing parcel neither at a dead end nor
// on a turning circle's rim with area over the re-cut limit is handed to the box split as a
// block of its own: its frontage edges (by geometry, against `block`'s street edges) are the
// street, one side per run; its key is `mix(block key ^ mix(mix(x) ^ y ^ 0xFA9))` from its
// smallest vertex. If two or more pieces come back and each has `W` of frontage and the building
// rectangle against the block's own street edges, they replace the parcel; otherwise it stays. The cost is one
// box split of the parcel and two frontage tests of each piece against the block; a block
// without a large parcel pays one pass over its parcels' areas.
fn recut_large(
    block: &Block,
    profile: &Profile,
    out: Vec<Parcel>,
    st: &mut StripsStats,
    scratch: &mut Scratch,
) -> Vec<Parcel> {
    let limit = 2 * profile.greatest_area as i128;
    let large = |p: &Parcel| p.kind == ParcelKind::Strip && twice_area(&p.polygon) > limit;
    if !out.iter().any(large) {
        return out;
    }
    let mut res: Vec<Parcel> = Vec::with_capacity(out.len() + 2);
    for p in out {
        if !large(&p) {
            res.push(p);
            continue;
        }
        let front = &mut scratch.front;
        frontage_flags(block, &p.polygon, front);
        let m = p.polygon.len();
        // one side per run of frontage edges, counted from the first edge that is no frontage
        let mut edge_side = vec![NO_SIDE; m];
        let s0 = (0..m).find(|&i| !front[i]).unwrap_or(0);
        let mut runs = 0u32;
        for q in 0..m {
            let i = (s0 + q) % m;
            if front[i] {
                if q == 0 || !front[(i + m - 1) % m] {
                    runs += 1;
                }
                edge_side[i] = runs - 1;
            }
        }
        let low = p.polygon.iter().min().copied().unwrap_or([0, 0]);
        let input = BlockInput {
            corners: Vec::new(),
            key: mix(block.key() ^ mix(mix(low[0] as u64) ^ low[1] as u64 ^ 0xFA9)),
            edge_kind: front
                .iter()
                .map(|&f| if f { EdgeKind::Street } else { EdgeKind::Land })
                .collect(),
            edge_side,
            sides: vec![
                StreetSide {
                    start_key: 0,
                    end_key: 0,
                    dead_end: false,
                    rim: None,
                };
                runs as usize
            ],
            outline: p.polygon.clone(),
            built: Vec::new(),
        };
        let parts =
            Block::new(&input).map_or_else(|_| Vec::new(), |b| box_split::recut(&b, profile));
        // the pieces once more against the block's own street edges (the checker's test)
        let ok = parts.len() >= 2
            && parts.iter().all(|q| {
                frontage_flags(block, &q.polygon, front);
                frontage_length(&q.polygon, front) >= profile.rect_width
                    && rect_fit(
                        &q.polygon,
                        front,
                        profile.rect_width,
                        profile.rect_depth,
                        &mut scratch.rect,
                    )
                    .is_some()
            });
        if ok {
            st.recut += 1;
            res.extend(parts);
        } else {
            res.push(p);
        }
    }
    res
}

// A region of free land as a block of its own (section 9.1, step 5): each edge keeps the kind
// of the outline edge it is a part of (a built parcel's edge and blocked frontage are land
// edges); a side is one unbroken run of one street side of the block, with that side's
// dead-end flag and with keys made from the coordinates of the run's two ends; the region's
// holes are its built parcels.
fn region_block(block: &Block, ring: &Ring, holes: &[Ring]) -> Option<Block> {
    let m = ring.points.len();
    let kinds = block.edge_kinds();
    let sides_of = block.edge_sides();
    let source = |i: usize| {
        let t = ring.tags[i];
        if t < TAG_BLOCKED {
            sides_of[t as usize]
        } else {
            NO_SIDE
        }
    };
    let edge_kind: Vec<EdgeKind> = ring
        .tags
        .iter()
        .map(|&t| {
            if t < TAG_BLOCKED {
                kinds[t as usize]
            } else {
                EdgeKind::Land
            }
        })
        .collect();
    let mut edge_side = vec![NO_SIDE; m];
    let mut sides: Vec<StreetSide> = Vec::new();
    // start at an edge that begins a run
    let start = (0..m)
        .find(|&i| source(i) != NO_SIDE && source((i + m - 1) % m) != source(i))
        .unwrap_or(0);
    for q in 0..m {
        let i = (start + q) % m;
        let src = source(i);
        if src == NO_SIDE {
            continue;
        }
        if q == 0 || source((i + m - 1) % m) != src {
            sides.push(StreetSide {
                start_key: 0,
                end_key: 0,
                dead_end: block.sides()[src as usize].dead_end,
                rim: block.sides()[src as usize].rim,
            });
        }
        edge_side[i] = sides.len() as u32 - 1;
    }
    let input = BlockInput {
        corners: Vec::new(),
        key: block.key(),
        outline: ring.points.clone(),
        edge_kind,
        edge_side,
        sides,
        built: holes
            .iter()
            .map(|h| BuiltParcel {
                polygon: h.points.iter().rev().copied().collect(),
            })
            .collect(),
    };
    let mut sub = Block::new(&input).ok()?;
    let count = sub.outline.len();
    for side in sub.sides.iter_mut() {
        let first = side.first_edge as usize;
        side.start_key = point_key(sub.outline[first]);
        side.end_key = point_key(sub.outline[(first + side.edge_count as usize) % count]);
    }
    Some(sub)
}

// The flags of `unzoned` (per edge of the block's outline) carried to the region `sub` made
// from `ring` (`region_block`): each edge of the region in its normal form takes the flag of the
// outline edge it is a part of. Empty when `unzoned` is. `O(m)` for the ring's `m` edges.
fn region_unzoned(unzoned: &[UnzonedCurb], ring: &Ring, sub: &Block) -> Vec<UnzonedCurb> {
    let m = ring.points.len();
    if unzoned.is_empty() || sub.outline().len() != m {
        return Vec::new();
    }
    let Some(i0) = ring.points.iter().position(|&p| p == sub.outline()[0]) else {
        return Vec::new();
    };
    let flag = |i: usize| {
        let t = ring.tags[i];
        let flag = unzoned.get(t as usize).filter(|_| t < TAG_BLOCKED);
        flag.copied().unwrap_or_default()
    };
    // the normal form starts at its smallest vertex and runs counter-clockwise: a clockwise
    // ring's edge `j` is the ring's edge before vertex `i0 - j`
    let clockwise = twice_area(&ring.points) < 0;
    (0..m)
        .map(|j| {
            flag(if clockwise {
                (i0 + 2 * m - 1 - j) % m
            } else {
                (i0 + j) % m
            })
        })
        .collect()
}

// The amendment of section 9.1, step 5 (2026-12-12, round UN3): the region `sub` (a region of
// free land with no hole, in normal form, its box `rb`) as one new parcel when it is one piece of
// one parcel of the free cut and passes the parcel test; `None` when it is to be cut as a block of
// its own. `cut` gives the free cut's parcels (polygon and kind). One piece of `P`: `P` is the only
// parcel the region shares area with, `P` is not at a dead end, and every vertex of the region
// lies inside `P`, on its outline or within the lattice rounding of an edge of `P`. The parcel's
// side is the region's longest side (ties to the lower start key), at least `W` long, and the
// building rectangle stands at the region's frontage against `block`'s street edges.
//
// Cost: the overlap test against each parcel of the free cut whose box meets `rb`, `O(v p)` to
// place the region's `v` vertices against the matched parcel's `p` edges, `O(v)` for the sides
// and one `rect_fit`; the polygon's one allocation is the new parcel itself.
fn one_piece_parcel<'a>(
    block: &Block,
    profile: &Profile,
    sub: &Block,
    rb: [i64; 4],
    cut: impl Iterator<Item = (&'a [Point], ParcelKind)>,
    scratch: &mut Scratch,
) -> Option<Parcel> {
    let region = sub.outline();
    let mut matched = None;
    for (poly, kind) in cut {
        if boxes_apart(&rb, &bounds(poly)) || !polygons_overlap(region, poly) {
            continue;
        }
        if matched.is_some() {
            return None;
        }
        matched = Some((poly, kind));
    }
    let (p, kind) = matched?;
    if matches!(kind, ParcelKind::DeadEnd | ParcelKind::Rim)
        || !region.iter().all(|&q| in_or_near(p, q))
    {
        return None;
    }
    // the side: the longest, the lower start key on a tie
    let n = region.len();
    let length = |sd: &super::types::BlockSide| -> i64 {
        (0..sd.edge_count as usize)
            .map(|k| {
                let i = (sd.first_edge as usize + k) % n;
                round_len(len2(minus(region[(i + 1) % n], region[i])))
            })
            .sum()
    };
    let side = (sub.sides().iter())
        .filter(|sd| !sd.closed && !sd.dead_end && sd.rim.is_none())
        .max_by(|a, b| (length(a), b.start_key).cmp(&(length(b), a.start_key)))?;
    let len = length(side);
    if len < profile.rect_width {
        return None;
    }
    let first = side.first_edge as usize;
    let mut polygon = Vec::with_capacity(n);
    polygon.extend_from_slice(&region[first..]);
    polygon.extend_from_slice(&region[..first]);
    frontage_flags(block, &polygon, &mut scratch.front);
    let (w, d) = (profile.rect_width, profile.rect_depth);
    rect_fit(&polygon, &scratch.front, w, d, &mut scratch.rect)?;
    Some(Parcel {
        anchor: polygon[0],
        polygon,
        kind: ParcelKind::Strip,
        front_start: 0,
        front_end: len,
        pieces: 1,
    })
}

// Whether `q` lies inside the polygon `p`, on its outline, or within the lattice rounding of an
// edge of it (within the edge's extent, `cross^2 <= 2 |e|^2`, the reach of `frontage_flags`).
// `O(p)`.
fn in_or_near(p: &[Point], q: Point) -> bool {
    if point_in_polygon(p, q) != Place::Outside {
        return true;
    }
    let m = p.len();
    (0..m).any(|i| {
        let (a, b) = (p[i], p[(i + 1) % m]);
        let (e, v) = (minus(b, a), minus(q, a));
        let (k, c, l) = (dot(e, v), cross(e, v), len2(e));
        (0..=l).contains(&k) && c * c <= 2 * l
    })
}

// Section 9.1, steps 2 to 6: `free` is the block's cut with no built parcel.
//
// Cost for `k` parcels, `b` built parcels and an outline of `n` edges: every pair of a parcel
// and a built parcel whose boxes meet is tested for shared area; the curb intervals of the
// built parcels are found once per side that lost a parcel (`O(built vertices x edges of the
// side)`); the region step runs once over every built and kept parcel; each region that lost
// a parcel is cut as a block of its own; and each new parcel passes the block's exact tests
// (`O(v n)` inside the land, the overlap with every parcel whose box meets its own).
fn keep_round_built(
    block: &Block,
    profile: &Profile,
    free: Vec<Parcel>,
    unzoned: &[UnzonedCurb],
    st: &mut StripsStats,
    scratch: &mut Scratch,
) -> Vec<Parcel> {
    let built = block.built();
    let built_box: Vec<[i64; 4]> = built.iter().map(|b| bounds(&b.polygon)).collect();
    let hits_built = |p: &[Point]| {
        let bb = bounds(p);
        (0..built.len())
            .any(|i| !boxes_apart(&bb, &built_box[i]) && polygons_overlap(p, &built[i].polygon))
    };
    // step 2: every parcel that shares no area with a built parcel is kept byte for byte
    let mut gone: Vec<bool> = free.iter().map(|p| hits_built(&p.polygon)).collect();
    if !gone.iter().any(|&g| g) {
        return free;
    }
    // step 3: a parcel that is not kept may leave more than 2 mm and less than `W` of free
    // frontage beside a built parcel's curb interval (2 mm is how far a built parcel's own curb
    // ends can lie from the boundary they were made at): its neighbour on that side of the
    // street is then given up too
    {
        let prep = Prep::new(block, profile, built);
        let mut more = Vec::new();
        // the built parcels' curb intervals of a side are found once, for its first parcel that
        // is not kept, and read by every later one
        let mut ranges: Vec<Option<Vec<prep::BuiltRange>>> = vec![None; prep.sides.len()];
        for (i, p) in free.iter().enumerate() {
            if !gone[i] {
                continue;
            }
            let Some(si) = prep.sides.iter().position(|sd| sd.start == p.anchor) else {
                continue;
            };
            let (mut lo, mut hi) = (i64::MAX, i64::MIN);
            for r in ranges[si].get_or_insert_with(|| prep.built_ranges(si)) {
                if r.1 > p.front_start && r.0 < p.front_end {
                    lo = lo.min(r.0);
                    hi = hi.max(r.1);
                }
            }
            if lo == i64::MAX {
                continue;
            }
            for (j, q) in free.iter().enumerate() {
                if gone[j] || q.anchor != p.anchor {
                    continue;
                }
                let before = q.front_end == p.front_start
                    && lo > p.front_start + 2
                    && lo - p.front_start < profile.rect_width;
                let after = q.front_start == p.front_end
                    && hi + 2 < p.front_end
                    && p.front_end - hi < profile.rect_width;
                if before || after {
                    more.push(j);
                }
            }
        }
        for j in more {
            gone[j] = true;
        }
    }
    // step 5: the free land is the block less the built and kept parcels
    let mut out: Vec<Parcel> = Vec::with_capacity(free.len());
    let mut lost: Vec<(Vec<Point>, [i64; 4], ParcelKind)> = Vec::new();
    for (p, gone) in free.into_iter().zip(gone) {
        if gone {
            let bb = bounds(&p.polygon);
            lost.push((p.polygon, bb, p.kind));
        } else {
            out.push(p);
        }
    }
    st.lost += lost.len() as u32;
    // the land that is taken: the built parcels, then the kept ones, read where they stand
    let taken: Vec<&[Point]> = built
        .iter()
        .map(|b| &b.polygon[..])
        .chain(out.iter().map(|p| &p.polygon[..]))
        .collect();
    let n = block.outline().len();
    let outline_edges: Vec<(Point, Point)> = (0..n).map(|e| block.edge(e)).collect();
    let street: Vec<bool> = block
        .edge_kinds()
        .iter()
        .map(|&k| k == EdgeKind::Street)
        .collect();
    let input = RegionInput {
        outline_edges: &outline_edges,
        street: &street,
        blocked_reach: profile.rect_width.min(profile.rect_depth),
        built: &taken,
    };
    let base = Ring {
        points: block.outline().to_vec(),
        tags: (0..n as u32).collect(),
    };
    let all: Vec<u32> = (0..taken.len() as u32).collect();
    let mut made: Vec<Parcel> = Vec::new();
    for region in free_regions(&input, &base, &all, 0) {
        // each region that shares area with a lost parcel is cut as a block of its own
        let ring = &region.rings[0];
        let rb = bounds(&ring.points);
        if !lost
            .iter()
            .any(|(poly, pb, _)| !boxes_apart(&rb, pb) && polygons_overlap(&ring.points, poly))
        {
            continue;
        }
        let Some(sub) = region_block(block, ring, &region.rings[1..]) else {
            st.skeleton_failed += 1;
            continue;
        };
        // the amendment of 2026-12-12: one piece of one parcel of the free cut is that parcel
        if region.rings.len() == 1 && amended() {
            let kept = out.iter().map(|p| (&p.polygon[..], p.kind));
            let cut = kept.chain(lost.iter().map(|(poly, _, kind)| (&poly[..], *kind)));
            if let Some(p) = one_piece_parcel(block, profile, &sub, rb, cut, scratch) {
                st.pieces += 1;
                made.push(p);
                continue;
            }
        }
        st.regions += 1;
        let sub_unzoned = region_unzoned(unzoned, ring, &sub);
        made.extend(cut(&sub, profile, sub.built(), &sub_unzoned, st, scratch));
    }
    // step 6: the new parcels, sorted, pass the block's own exact tests once more: inside the
    // block, no overlap with a built, kept or earlier new parcel, and the building rectangle
    // against the block's own street edges
    made.sort_by(|a, b| {
        (a.anchor, a.front_start, &a.polygon).cmp(&(b.anchor, b.front_start, &b.polygon))
    });
    let mut out_box: Vec<[i64; 4]> = out.iter().map(|p| bounds(&p.polygon)).collect();
    let (w, d) = (profile.rect_width, profile.rect_depth);
    for p in made {
        let bb = bounds(&p.polygon);
        let clash = hits_built(&p.polygon)
            || (0..out.len()).any(|j| {
                !boxes_apart(&bb, &out_box[j]) && polygons_overlap(&p.polygon, &out[j].polygon)
            });
        let (front, rect) = (&mut scratch.front, &mut scratch.rect);
        let fits = !clash && rectangle_fits(block, p.kind, &p.polygon, (w, d), front, rect);
        if !fits || !inside_land(block.outline(), &p.polygon) {
            st.dropped += 1;
            continue;
        }
        out_box.push(bb);
        out.push(p);
    }
    out
}
