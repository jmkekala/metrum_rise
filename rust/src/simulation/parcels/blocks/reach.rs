// SPDX-License-Identifier: GPL-3.0-or-later

//! The reach rule (`docs/parcels.md` section 3.10): the land of a deep closed block that the
//! box split is given.
//!
//! When a closed block is cut by the box split, the split is given the block's land within the
//! reach of its street edges: the union of the shapes of section 3.5, step 2 (aprons, the
//! triangles of turns, quarter circles where a frontage stops, curb returns cut to their
//! streets) that every street edge and curb return of the block lays, its dead-end sides
//! included, cut to the block. Where that is the whole block, the block is given as it is, with
//! its own vertices. Otherwise each connected part with a street edge is a **root**: its edges
//! on the block's outline keep their kinds and sides, and every other edge is a land edge (the
//! rear, where the reach ends), on which no parcel fronts. A root that goes round land out of
//! reach is cut as section 3.6 cuts a hole. The strips are always given the whole block, and so
//! is large land, whose parts are made by reach already.
//!
//! A closed block's ring is one loop, so the walks of section 3.5 past curb returns wrap round
//! it. The block does not say which of its land edges is a road end's cap: here every land
//! edge stops a frontage.
//!
//! **Built parcels** (section 9). A root's land is the reach or the built parcels' land: a built
//! parcel that lies partly or wholly outside the reach joins the union, widened by the seam of
//! section 3.5 so that the overlay's rounding cannot cut into it, and the root's edges along it
//! are not thinned. Each built parcel is given to the root it shares area with. One whose land
//! touches no street's reach is in no root and is kept as saved by the caller. Since round F1b a
//! root holds each of its built parcels whole: the rounding at the curb is mended by putting the
//! parcel's vertices on the root's ring, and the hole cut keeps its line off built parcels
//! (`holes::cut_holes_keeping`).
//!
//! **Inside the block** (round F1, section 20.12, 2). The overlay rounds a crossing to the
//! nearest lattice point, and its snapping can drop an outline vertex that lies a fraction of a
//! millimetre off a long run: a root could stand up to a millimetre outside the block. A root's
//! vertex at the end of an edge on the outline that lies outside that edge is moved to the
//! inward rounding of its projection, and an outline vertex left strictly inside a root's outer
//! ring is put back on the ring.
//!
//! **Zoning by frontage** (section 20.3) gives the box split a cut's copy of a block through
//! [`frontage_land`]: the same rule with square ends at unzoned curb, less what the earlier
//! cuts took; [`claim_shapes`] lays a strips cut's claim with the same shapes at its depth.

use super::super::geom::{
    Place, bounds, boxes_apart, cross, cross_properly, dot, inside_land, len2, midpoint_in_polygon,
    orient, point_in_polygon, polygons_overlap, round_inward, sub, twice_area,
};
use super::super::split_block;
use super::super::types::{
    Block, BlockInput, BuiltParcel, EdgeKind, NO_SIDE, Parcel, Point, Profile, SplitMethod,
    UnzonedCurb,
};
use super::super::lot::near_outline as within_of_ring;
use super::super::geom::is_simple;
use super::super::hash::point_key;
use super::super::types::StreetSide;
use super::closed::{Draft, finish_at};
use super::holes::{Land, LandRing, crossing, cut_holes_keeping, round_off};
use super::keys::root_key;
use super::large::{
    Along, Lookup, PartRing, Piece, apron_reach, cut_return_to_streets, seam_hull, seam_hull_by,
    street_shapes,
};
use super::overlay::{Shape, difference, intersection};
use crate::simulation::parcels::box_split::shape::{ShapeScratch, oriented_box};
use super::{APRON_DEPTH_MM, BlockLand, DefectCause, RoadBlock};
use std::borrow::Cow;

/// How narrow a block must be on one of its axes for the early exit: every point of such a
/// block lies within 50 m of its outline.
const NARROW_MM: i64 = 100_000;

// tan^2 of 36 degrees (5 - 2 sqrt 5 = 0.527864045...) in millionths, rounded down: a turn away
// from the land passes the early exit's test when the square of its tangent is at most this.
const TAN2_36_MILLIONTHS: i128 = 527_864;

/// How far the overlay is taken to move a vertex of its result from its exact place, in
/// micrometres (`docs/parcels.md` section 20.14, round F1b). The overlay (`overlay.rs`, the
/// crate's list solver at absolute precision) rounds a crossing to the nearest lattice point,
/// at most `sqrt 2 / 2` mm off, and may snap it onto an end of one of its two edges within 1 mm
/// of that point: 1.71 mm in one pass. It repeats its pass on the split edges while a crossing
/// was rounded, so a crossing of edges already moved can move again; the library sets no bound
/// on that. Two passes, `2 x 1.7071 = 3.415` mm, is the bound taken: it holds over every sweep
/// of 20.14, and the sweeps' tests fail past it.
pub(in crate::simulation::parcels) const OVERLAY_SHIFT_BOUND_UM: i64 = 3_415;

/// The seam the earlier cuts' parcels are taken out of a later cut's land with, on each axis
/// (`docs/parcels.md` section 20.3, step 2.3; round F1b): wider than the overlay can move a
/// crossing ([`OVERLAY_SHIFT_BOUND_UM`]), so that no vertex of a later cut's land can reach the
/// polygon it was kept off. The seam of section 3.5 (2 mm, large land and built parcels beyond
/// the reach) is not this one.
pub(in crate::simulation::parcels) const TAKE_OUT_SEAM_MM: i64 = 5;

const _: () = assert!(TAKE_OUT_SEAM_MM * 1_000 > OVERLAY_SHIFT_BOUND_UM);

// A rectangle no outline point lies on: a root has no cell lines to label.
const NO_LINES: [i64; 4] = [i64::MIN, i64::MIN, i64::MAX, i64::MAX];

/// What the reach rule did, counted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ReachCounters {
    /// Closed blocks the early exit gave whole, without an overlay.
    pub(super) early_exits: u64,
    /// Closed blocks that the overlay found wholly within the reach, given whole.
    pub(super) whole: u64,
    /// Closed blocks given as their roots.
    pub(super) trimmed: u64,
    /// The roots given out, every piece of a root's hole cut counted.
    pub(super) roots: u64,
    /// Closed blocks whose roots could not be made (an outline that fails the exact test, a
    /// hole no line cuts), given whole.
    pub(super) failed: u64,
    /// Calls of the overlay: the union cut to the block, made again where built parcels join
    /// it, and the cut of each curb return beside a land edge.
    pub(super) overlays: u64,
}

/// The blocks the split is given for `block` cut by `profile` (`docs/parcels.md` section 3.10):
/// the block itself, or, for a closed block under the box split whose land reaches past its
/// streets' reach, its roots, each in the block's own frame (the same `origin`), with its key,
/// edge kinds, sides and the built parcels it holds.
///
/// The block itself for the strips, for large land, for a block the early exit passes and for
/// one the overlay finds wholly within the reach. Land beyond the reach that a root goes round
/// and that is narrower than the profile's building depth `D` is land of the root (round S1,
/// fix E). The cost is stated at `reach::roots_of`: nothing for the strips and large land,
/// `O(n)` for the early exit.
pub fn split_input<'a>(block: &'a RoadBlock, profile: &Profile) -> Cow<'a, [RoadBlock]> {
    if profile.method == SplitMethod::Strips || block.land != BlockLand::Closed {
        return Cow::Borrowed(std::slice::from_ref(block));
    }
    match roots_of(block, profile.rect_depth, &mut ReachCounters::default()) {
        Some(roots) => Cow::Owned(roots),
        None => Cow::Borrowed(std::slice::from_ref(block)),
    }
}

/// Cuts `block` by the method of `profile` through [`split_input`]: the free parcels of the
/// block, or of each of its roots in their order, in the block's own frame. The block's built
/// parcels are kept out of them and the caller passes those through unchanged, as
/// [`split_block`] has it.
///
/// The cost of [`split_input`] and the split's on each block it gives.
pub fn split_road_block(block: &RoadBlock, profile: &Profile) -> Vec<Parcel> {
    let mut parcels = Vec::new();
    for given in split_blocks(block, profile) {
        parcels.extend(split_block(&given, profile));
    }
    parcels
}

/// The blocks of [`split_input`] in the split's normal form ([`Block::new`]), in their order:
/// what [`split_road_block`] cuts, for a caller that keeps them beside the cut (the paint's
/// cut keeps each with its box split's tree, `paint::cut_painted`). One the split's check
/// refuses is left out, as [`split_road_block`] leaves it.
///
/// The cost of [`split_input`] and `O(n + s log s)` for each block it gives.
pub fn split_blocks(block: &RoadBlock, profile: &Profile) -> Vec<Block> {
    (split_input(block, profile).iter())
        .filter_map(|input| Block::new(&input.input).ok())
        .collect()
}

/// The roots of the closed block `block`, or `None` when the block is given whole.
///
/// **Early exit**, with no overlay: a block whose bounding box is at most 100 m on one axis,
/// that has a street edge, whose every edge is a street edge or a curb return, and none of
/// whose vertices turns away from its land by more than 36 degrees, is given whole. Every point
/// of such a block lies within 50 m of its outline. Where the nearest point of the outline is
/// inside an edge, that edge's apron covers it; where it is a vertex, the vertex turns away
/// from the land (no point's nearest point is a vertex that turns towards it), and the triangle
/// of that turn covers the land within `60.5 m x cos 18 deg = 57.5 m` of it. No curb return is
/// cut (none lies beside a land edge) and no frontage stops.
///
/// Otherwise one overlay (the union of the shapes cut to the block), one more for each curb
/// return beside a land edge, and one more where built parcels lie beyond the reach:
/// `O((A + n) log (A + n))` each for the `A` shapes of the `n` outline edges, `O(m)` to label
/// the `m` edges of the result against the outline edges in their 8 m lookup cell, the rear
/// thinning, `O(r^2)` for the exact test of each root of `r` vertices and the hole cut's cost
/// ([`cut_holes`]) for a root with a hole; `O(b (m + v))` for `b` built parcels of `v`
/// vertices; `O(r)` to round a root's crossings inward and `O(n r)` to put back the outline's
/// vertices its outer ring left inside (section 20.12, 2); `O(h log h + k^2)` for each hole of
/// `h` vertices and `k` hull points, to tell whether it is thinner than `thin` (round S1, fix E:
/// such land beyond the reach is land of the root that goes round it, not cut out).
pub(super) fn roots_of(
    block: &RoadBlock,
    thin: i64,
    counters: &mut ReachCounters,
) -> Option<Vec<RoadBlock>> {
    if surely_covered(&block.input) {
        counters.early_exits += 1;
        return None;
    }
    match reach_land(block, Lay::reach(thin), &Taken::NOTHING, counters).given {
        Given::Roots(roots) => Some(roots),
        Given::Whole | Given::Failed(_) => None,
    }
}

/// What the reach rule gives the box split for a block (section 3.10), or for a cut's copy of a
/// block zoned by frontage (section 20.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::simulation::parcels) enum Given {
    /// The block itself.
    Whole,
    /// Its roots, in their order (possibly none: no land was left).
    Roots(Vec<RoadBlock>),
    /// Land that was taken from could not be made: the cut gives no parcels there. The cause:
    /// an outline that fails the exact test ([`DefectCause::OutlineNotSimple`]), a root the
    /// split's check refuses ([`DefectCause::Refused`], a street side not one run), a hole no
    /// line cuts ([`DefectCause::RoadInsideClosedBlock`]) or an overlay out of range
    /// ([`DefectCause::LandOutOfRange`]).
    Failed(DefectCause),
}

/// What a later cut of a block zoned by frontage takes out of its land (`docs/parcels.md`
/// section 20.3, step 2.3), in the block's frame.
#[derive(Clone, Copy, Debug)]
pub(in crate::simulation::parcels) struct Taken<'a> {
    /// Shapes taken out as they are: the earlier cuts' claims. Counter-clockwise outer rings,
    /// clockwise holes.
    pub(in crate::simulation::parcels) claims: &'a [Vec<Point>],
    /// Polygons taken out widened by the take-out seam (the polygon and the seam's hull of each
    /// of its edges, `TAKE_OUT_SEAM_MM` on each axis): the earlier cuts' free parcels and the
    /// built parcels that share area with an earlier claim. Either way round.
    pub(in crate::simulation::parcels) parcels: &'a [Vec<Point>],
}

impl Taken<'_> {
    /// Nothing taken out: the reach rule as section 3.10 has it.
    pub(in crate::simulation::parcels) const NOTHING: Taken<'static> = Taken {
        claims: &[],
        parcels: &[],
    };

    fn is_empty(&self) -> bool {
        self.claims.is_empty() && self.parcels.is_empty()
    }
}

/// The land a cut's copy gives the box split, and its claim (`docs/parcels.md` section 20.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::simulation::parcels) struct FrontageLand {
    /// What the split is given.
    pub(in crate::simulation::parcels) given: Given,
    /// The copy's land within the reach before anything was taken out (step 2), as contours read
    /// by the non-zero rule; empty when that is the whole copy.
    pub(in crate::simulation::parcels) reach: Vec<Vec<Point>>,
}

/// The land of a cut's copy of a block under the box split (`docs/parcels.md` section 20.3,
/// steps 2.2 and 2.3): the copy's land within the reach of its street edges as section 3.10
/// has it, with square ends where a frontage stops at unzoned curb (`unzoned`, one flag per
/// edge of the copy's outline: a land edge that is a street edge of the block not zoned with
/// this cut), less what `taken` names, the earlier cuts'. Land beyond the reach that a root goes
/// round and that is narrower than `thin` (the cut's building depth `D`) is land of the root
/// (round S1, fix E). A copy of large land is worked so only
/// when it has unzoned curb or something is taken; a copy with neither is given as section 3.10
/// gives the block, byte for byte.
///
/// Where the roots cannot be made and nothing was taken from a copy without unzoned curb, the
/// copy is given whole, as section 3.10 has it; once something was taken, or where the copy has
/// unzoned curb (round F1c: its whole land would front on curb its cut does not zone),
/// [`Given::Failed`].
///
/// The cost of [`roots_of`]'s overlay, then one overlay for the clip less the block's own built
/// parcels (when it has some) and one for the land less the clip: `O((A + T) log (A + T))` for
/// the `A` edges of the land and the `T` edges taken out, and the labels of every result edge
/// against the outline's and the taken shapes' edges in their 8 m lookup cells.
pub(in crate::simulation::parcels) fn frontage_land(
    block: &RoadBlock,
    unzoned: &[UnzonedCurb],
    taken: &Taken,
    thin: i64,
) -> FrontageLand {
    let counters = &mut ReachCounters::default();
    let lay = Lay {
        depth: APRON_DEPTH_MM,
        unzoned,
        thin,
        corners: true,
    };
    if !lay.any_unzoned() && taken.is_empty() {
        if block.land != BlockLand::Closed || surely_covered(&block.input) {
            return FrontageLand {
                given: Given::Whole,
                reach: Vec::new(),
            };
        }
        return reach_land(block, Lay::reach(thin), taken, counters);
    }
    reach_land(block, lay, taken, counters)
}

/// The shapes of the claim of a strips cut's copy (`docs/parcels.md` section 20.3, step 2.3),
/// appended to `out`: the shapes of section 3.5, step 2, of the copy's street edges and curb
/// returns laid `depth` deep, square where a frontage stops at unzoned curb (`unzoned`, as
/// [`frontage_land`] has it), and where a run of street edges reaches its side's end at a curb
/// return, the strip of its last edge produced through the corner by `depth`. In the copy's
/// frame. `O(n)` shapes, besides one overlay per curb return beside a land edge.
pub(in crate::simulation::parcels) fn claim_shapes(
    input: &BlockInput,
    unzoned: &[UnzonedCurb],
    depth: i64,
    out: &mut Vec<Vec<Point>>,
) {
    let lay = Lay {
        depth,
        unzoned,
        thin: 0,
        corners: false,
    };
    ring_shapes(input, lay, out, &mut ReachCounters::default());
    let p = &input.outline;
    let n = p.len();
    let kind = |i: usize| input.edge_kind[i];
    for i in 0..n {
        if kind(i) != EdgeKind::Street {
            continue;
        }
        // outline edge `i` runs from `u` to `w` with the land on its left; `r` is the land-side
        // normal and `f` the edge's direction, each `depth` long
        let (u, w) = (p[i], p[(i + 1) % n]);
        let r = apron_reach(w, u, depth);
        let f = [r[1], -r[0]];
        let add = |x: Point, y: Point| [x[0] + y[0], x[1] + y[1]];
        let back = |x: Point, y: Point| [x[0] - y[0], x[1] - y[1]];
        if kind((i + 1) % n) == EdgeKind::CurbReturn {
            out.push(vec![w, add(w, f), add(add(w, f), r), add(w, r)]);
        }
        if kind((i + n - 1) % n) == EdgeKind::CurbReturn {
            out.push(vec![back(u, f), u, add(u, r), add(back(u, f), r)]);
        }
    }
}

// How the shapes of a block's ring are laid: how deep, and which land edges are unzoned curb,
// at which a frontage stops square (no quarter circle). Empty `unzoned`: none. And how narrow a
// hole of the land within the reach (land beyond it that a root goes round) must be to be land
// of the root (`thin`: its smallest rectangle narrower than this; 0, none; round S1, fix E).
// `corners`: a run's corner is laid by rule 3 of round U5 (section 20.3, step 2.2: the box
// split's land); the claim of a strips cut (step 2.3) lays it as before.
#[derive(Clone, Copy)]
struct Lay<'a> {
    depth: i64,
    unzoned: &'a [UnzonedCurb],
    thin: i64,
    corners: bool,
}

impl Lay<'_> {
    // The reach rule of section 3.10, holes narrower than `thin` given to the root.
    fn reach(thin: i64) -> Lay<'static> {
        Lay {
            depth: APRON_DEPTH_MM,
            unzoned: &[],
            thin,
            corners: false,
        }
    }

    fn unzoned(&self, edge: usize) -> UnzonedCurb {
        self.unzoned.get(edge).copied().unwrap_or_default()
    }

    fn any_unzoned(&self) -> bool {
        self.unzoned.iter().any(|&u| u != UnzonedCurb::No)
    }
}

// The reach rule after its early exit (see `roots_of`), with the shapes laid as `lay` says and
// `taken` taken out of the land (section 20.3). Nothing taken: today's rule, a failure given
// whole.
fn reach_land(
    block: &RoadBlock,
    lay: Lay,
    taken: &Taken,
    counters: &mut ReachCounters,
) -> FrontageLand {
    let taking = !taken.is_empty();
    // a copy with unzoned curb is never given whole for a failure (round F1c): its whole land
    // would put parcels along curb no line of its cut zones
    let strict = taking || lay.any_unzoned();
    let fail = |counters: &mut ReachCounters, cause: DefectCause| {
        counters.failed += 1;
        FrontageLand {
            given: if strict { Given::Failed(cause) } else { Given::Whole },
            reach: Vec::new(),
        }
    };
    let whole = |counters: &mut ReachCounters| {
        counters.whole += 1;
        FrontageLand {
            given: Given::Whole,
            reach: Vec::new(),
        }
    };
    let input = &block.input;
    let outline = &input.outline;
    let n = outline.len();
    let mut shapes: Vec<Vec<Point>> = Vec::new();
    ring_shapes(input, lay, &mut shapes, counters);
    // the outline's edges as the chain runs, with the road on the left: a root runs against them
    let mut pieces: Vec<Piece> = (0..n)
        .map(|i| Piece {
            a: outline[(i + 1) % n],
            b: outline[i],
            s: 0,
            edge: i as u32,
        })
        .collect();
    let origin = outline[0];
    counters.overlays += 1;
    let Some(mut region) = intersection(origin, std::slice::from_ref(outline), &shapes) else {
        return fail(counters, DefectCause::LandOutOfRange);
    };
    let mut scratch = ShapeScratch::default();
    fill_thin_holes(&mut region, lay.thin, &mut scratch);
    let mut parts = read_parts(&region, &pieces);
    if is_whole(&parts, n) && !taking {
        return whole(counters);
    }

    // Built parcels beyond the reach join the land, widened by the seam: the parcel and the
    // seam's hull of each of its edges (the parcel's Minkowski sum with the seam's square). A
    // built parcel that the roots then hold only in part (its vertices and edge middles in the
    // reach and its land not, or shared by two parts) joins too, by the exact inside test, and
    // the roots are made once more (round F1).
    let built: Vec<Vec<Point>> = (input.built.iter())
        .map(|b| counter_clockwise(&b.polygon))
        .collect();
    let mut joined = vec![false; built.len()];
    // each joined parcel's seam pieces: the parcel, the first piece and the end of its range
    let mut seams: Vec<(usize, u32, u32)> = Vec::new();
    let mut join: Vec<usize> = (0..built.len())
        .filter(|&i| beyond_reach(&built[i], outline, &region))
        .collect();
    for pass in 0..2 {
        if !join.is_empty() {
            for &i in &join {
                joined[i] = true;
                let polygon = &built[i];
                let v = polygon.len();
                for j in 0..v {
                    // an edge along the block's own outline needs no seam: the outline bounds
                    // the land there, and a hull's edges a seam off a long curb run can be
                    // snapped onto it by the overlay, cutting the land along the curb (round F1)
                    if on_the_outline(polygon[j], polygon[(j + 1) % v], outline) {
                        continue;
                    }
                    // an edge with an end on the outline lays no seam either (round F1c): its
                    // hull would reach the curb beside the parcel and leave a 2 mm strip of land
                    // along it, fronting on the curb outside the parcel; the parcel is held whole
                    // there by the put-back (`built_put_back`)
                    let (p, q) = (polygon[j], polygon[(j + 1) % v]);
                    let (near_p, near_q) = (near_outline(p, outline), near_outline(q, outline));
                    if near_p && near_q {
                        // a frontage edge across an outline vertex: the outline's own
                        continue;
                    }
                    if near_p || near_q {
                        pieces.push(Piece {
                            a: q,
                            b: p,
                            s: 1,
                            edge: 0,
                        });
                        continue;
                    }
                    let hull = seam_hull(&[p, q]);
                    let h = hull.len();
                    // a root runs along the hull's outer edges with the hull on its left
                    let first = pieces.len() as u32;
                    pieces.extend((0..h).map(|k| Piece {
                        a: hull[(k + 1) % h],
                        b: hull[k],
                        s: 1,
                        edge: 0,
                    }));
                    seams.push((i, first, pieces.len() as u32));
                    shapes.push(hull);
                }
                shapes.push(polygon.clone());
            }
            counters.overlays += 1;
            let Some(again) = intersection(origin, std::slice::from_ref(outline), &shapes) else {
                return fail(counters, DefectCause::LandOutOfRange);
            };
            region = again;
            fill_thin_holes(&mut region, lay.thin, &mut scratch);
            parts = read_parts(&region, &pieces);
            if is_whole(&parts, n) && !taking {
                return whole(counters);
            }
        }
        let reach: Vec<Vec<Point>> = if is_whole(&parts, n) {
            Vec::new()
        } else {
            contours(&region)
        };
        let made = if taking {
            let mut labels = pieces.clone();
            let Some(less) = take_out(origin, &region, taken, &input.built, &mut labels, counters)
            else {
                return fail(counters, DefectCause::LandOutOfRange);
            };
            make_roots(block, &read_parts(&less, &labels), taken.parcels, &seams, strict)
        } else {
            make_roots(block, &parts, &[], &seams, strict)
        };
        let roots = match made {
            Ok(roots) => roots,
            Err(cause) => {
                let mut failed = fail(counters, cause);
                failed.reach = reach;
                return failed;
            }
        };
        join = (0..built.len())
            .filter(|&i| {
                !joined[i]
                    && (roots.iter()).any(|r| {
                        polygons_overlap(&r.input.outline, &built[i])
                            && !inside_land(&r.input.outline, &built[i])
                    })
            })
            .collect();
        if join.is_empty() || pass == 1 {
            // in land a later cut took from or with unzoned curb, roots that after the last
            // pass still hold a built parcel only in part are land that could not be made
            // (round F1d): the cut gives no parcels there, not a part the kernel's check refuses
            if strict && holds_in_part(&roots, &built) {
                return fail(counters, DefectCause::OutlineNotSimple);
            }
            counters.trimmed += 1;
            counters.roots += roots.len() as u64;
            return FrontageLand {
                given: Given::Roots(roots),
                reach,
            };
        }
    }
    unreachable!("the second pass returns")
}

// Round S1, fix E (`docs/parcels.md` section 3.10): a hole of the land within the reach is land
// beyond the reach that a part goes round; one whose smallest rectangle (section 8.2) is
// narrower than `thin` on its narrow axis (`extent^2 < thin^2 |u|^2`, exact) is land of the
// part: the hole is dropped, so the band goes to the root's parcels. A hole of `thin` or more
// stays out of reach, in no parcel. `O(h log h + k^2)` for a hole of `h` vertices and `k` hull
// points.
fn fill_thin_holes(region: &mut [Shape], thin: i64, scratch: &mut ShapeScratch) {
    if thin <= 0 {
        return;
    }
    for shape in region {
        shape.holes.retain(|hole| {
            let Some(b) = oriented_box(hole, scratch) else {
                return true;
            };
            let narrow = (b.hi[0] - b.lo[0]).min(b.hi[1] - b.lo[1]);
            let thin = i128::from(thin);
            narrow * narrow >= thin * thin * len2(b.u)
        });
    }
}

// Every ring of an overlay's result, outer rings and holes.
fn contours(region: &[Shape]) -> Vec<Vec<Point>> {
    (region.iter())
        .flat_map(|shape| std::iter::once(&shape.outer).chain(&shape.holes))
        .cloned()
        .collect()
}

// The polygon `polygon` (counter-clockwise) widened by the take-out seam: the seam's hull of
// each of its edges, then the polygon itself.
fn widened_by_seam(polygon: &[Point], out: &mut Vec<Vec<Point>>) {
    let v = polygon.len();
    for j in 0..v {
        out.push(seam_hull_by(&[polygon[j], polygon[(j + 1) % v]], TAKE_OUT_SEAM_MM));
    }
    out.push(polygon.to_vec());
}

// The land `region` less what `taken` names (section 20.3, step 2.3). The block's own built
// parcels (`built`, those an earlier claim does not hold) are never taken out: the clip is made
// less each of them exactly, not widened (round F1b: the earlier free parcels take precedence,
// so neither seam reaches the other polygon), and the roots are then made to hold each of them
// whole (`built_put_back`). Every edge taken out, and every edge of a kept built parcel, is
// labelled in `pieces` (a root runs along it against its direction, the taken land on its
// right, the built parcel on its left), so that it is not thinned. `None` when the overlay's
// coordinates are out of range.
fn take_out(
    origin: Point,
    region: &[Shape],
    taken: &Taken,
    built: &[BuiltParcel],
    pieces: &mut Vec<Piece>,
    counters: &mut ReachCounters,
) -> Option<Vec<Shape>> {
    let mut clip: Vec<Vec<Point>> = taken.claims.to_vec();
    for polygon in taken.parcels {
        widened_by_seam(&counter_clockwise(polygon), &mut clip);
    }
    for q in &clip {
        let v = q.len();
        pieces.extend((0..v).map(|k| Piece {
            a: q[k],
            b: q[(k + 1) % v],
            s: 1,
            edge: 0,
        }));
    }
    if !built.is_empty() {
        let own: Vec<Vec<Point>> = (built.iter())
            .map(|b| counter_clockwise(&b.polygon))
            .collect();
        for q in &own {
            let v = q.len();
            pieces.extend((0..v).map(|k| Piece {
                a: q[(k + 1) % v],
                b: q[k],
                s: 1,
                edge: 0,
            }));
        }
        counters.overlays += 1;
        clip = contours(&difference(origin, &clip, &own)?);
    }
    counters.overlays += 1;
    difference(origin, &contours(region), &clip)
}

// Whether the early exit holds (see `roots_of`). Integers only. `O(n)`.
fn surely_covered(input: &BlockInput) -> bool {
    let p = &input.outline;
    let n = p.len();
    let b = bounds(p);
    if (b[2] - b[0] > NARROW_MM && b[3] - b[1] > NARROW_MM)
        || !input.edge_kind.contains(&EdgeKind::Street)
        || input.edge_kind.contains(&EdgeKind::Land)
    {
        return false;
    }
    (0..n).all(|i| {
        let (d1, d2) = (sub(p[i], p[(i + n - 1) % n]), sub(p[(i + 1) % n], p[i]));
        let (c, d) = (cross(d1, d2), dot(d1, d2));
        // the outline runs counter-clockwise: a turn to the right turns away from the land
        c >= 0 || (d > 0 && c * c * 1_000_000 <= TAN2_36_MILLIONTHS * d * d)
    })
}

fn has_apron(kind: EdgeKind) -> bool {
    matches!(kind, EdgeKind::Street | EdgeKind::CurbReturn)
}

// The shapes every street edge and curb return of the block's ring lays (section 3.5, step 2),
// appended to `out`. Outline edge `i` runs from `p[i]` to `p[i + 1]` with the land on its left;
// as the chain runs it is the edge from `p[i + 1]` to `p[i]`, and the chain's next edge is the
// outline's edge before it. `O(n)` shapes, besides the walks past curb returns (`O(n)` at worst
// each) and one overlay per curb return beside a land edge.
//
// `lay` says how deep the shapes reach and which land edges are unzoned curb: a frontage that
// stops at one ends square, with no quarter circle (section 20.3, step 2.2).
//
// A run's corner under `lay.corners` (section 20.3, step 2.2; round U5, rule 3): a run of curb
// returns with a street edge on one side and unzoned curb on the other lays no shapes of its
// own. Where the outline turns left from the street edge to the unzoned curb's first edge past
// the returns by more than 45 degrees (the streets meet at under 135 degrees; integers), the
// street edge's apron is produced through the corner and cut at that edge's line
// (`produced_to_line`); otherwise, and always beside a turning circle's wide rim (`ROAD-149`),
// the land ends square at the street edge's end. One more
// shape per open corner, one overlay fewer per such return.
fn ring_shapes(
    input: &BlockInput,
    lay: Lay,
    out: &mut Vec<Vec<Point>>,
    counters: &mut ReachCounters,
) {
    let p = &input.outline;
    let n = p.len();
    let kind = |i: usize| input.edge_kind[i];
    // The first edge from edge `i` on, along the outline (`forward`) or against it, that is no
    // curb return; `i` itself not counted.
    let past = |i: usize, forward: bool| {
        (1..n)
            .map(|step| {
                if forward {
                    (i + step) % n
                } else {
                    (i + n - step) % n
                }
            })
            .find(|&j| kind(j) != EdgeKind::CurbReturn)
    };
    // unzoned curb of a run's corner, under rule 3 only
    let corner_curb = |j: Option<usize>| {
        let curb = |j| kind(j) == EdgeKind::Land && lay.unzoned(j) != UnzonedCurb::No;
        lay.corners && j.is_some_and(curb)
    };
    for i in 0..n {
        let k = kind(i);
        if !has_apron(k) {
            continue;
        }
        let (a, b) = (p[(i + 1) % n], p[i]);
        let before = (i + n - 1) % n;
        let next = has_apron(kind(before)).then_some(p[before]);
        if k == EdgeKind::Street {
            // The frontage stops where the curb goes on in a land edge, directly or after a
            // curb return: at the chain's start `a` when the outline after the edge does, at
            // its end `b` when the outline before it does.
            let land = |j: Option<usize>| {
                j.is_some_and(|j| {
                    kind(j) == EdgeKind::Land && lay.unzoned(j) == UnzonedCurb::No
                })
            };
            let (starts, ends) = (land(past(i, true)), land(past(i, false)));
            street_shapes(a, b, next, starts, ends, lay.depth, out);
            // rule 3: the apron produced through a run's open corner, after the edge along the
            // outline and before it
            for forward in [true, false] {
                let ret = if forward { (i + 1) % n } else { before };
                if kind(ret) != EdgeKind::CurbReturn {
                    continue;
                }
                let j = past(i, forward);
                let Some(j) = j.filter(|_| corner_curb(j)) else {
                    continue;
                };
                let (d_i, d_j) = (sub(p[(i + 1) % n], p[i]), sub(p[(j + 1) % n], p[j]));
                let (c, d) = if forward {
                    (cross(d_i, d_j), dot(d_i, d_j))
                } else {
                    (cross(d_j, d_i), dot(d_j, d_i))
                };
                let closed = lay.unzoned(j) == UnzonedCurb::WideRim;
                if !closed && c > 0 && (d <= 0 || c > d) {
                    let shape = produced_to_line(
                        p[i],
                        p[(i + 1) % n],
                        forward,
                        (p[j], p[(j + 1) % n]),
                        lay.depth,
                    );
                    if shape.len() >= 3 && twice_area(&shape) > 0 {
                        out.push(shape);
                    }
                }
            }
            continue;
        }
        // the street edges past the return: before it as the chain runs is after it along the
        // outline
        let street = |j: Option<usize>| {
            j.filter(|&j| kind(j) == EdgeKind::Street)
                .map(|j| (p[(j + 1) % n], p[j]))
        };
        let (before, after) = (street(past(i, true)), street(past(i, false)));
        // rule 3: a return of a run's corner lays no shapes of its own
        if (before.is_some() && corner_curb(past(i, false)))
            || (after.is_some() && corner_curb(past(i, true)))
        {
            continue;
        }
        let from = out.len();
        street_shapes(a, b, next, false, false, lay.depth, out);
        if before.is_some() != after.is_some() {
            counters.overlays += 1;
        }
        cut_return_to_streets(before, after, false, a, from, lay.depth, out);
    }
}

// Rule 3 of a run's open corner (section 20.3, step 2.2; round U5): the apron of the outline's
// street edge from `u` to `w` (land on its left) produced through the corner by `depth`, past
// `w` (`forward`) or before `u`, cut at the line of the unzoned curb's first edge past the
// returns (`line`, from `x` to `y`, land on its left). A crossing of that line is rounded to the
// road's side of it, so the land still reaches the curb there once the block cuts it. The shape
// is the whole apron lengthened, not only the part past the edge's end: the apron's own side at
// that end lies inside it, so no rounded crossing on that side can open a seam between the two
// (a corner of the town of 2026-12-11 left 46 m2 that way: the side and the curb's line meet at
// one degree). Its front keeps `u` and `w` as vertices, so it runs on the street edge itself and
// moves no corner of the block (the rounded direction `f` passes beside them by a fraction of a
// millimetre). Counter-clockwise; at most six vertices. `O(1)`.
fn produced_to_line(
    u: Point,
    w: Point,
    forward: bool,
    line: (Point, Point),
    depth: i64,
) -> Vec<Point> {
    // `r` the land-side normal and `f` the edge's direction, each `depth` long
    let r = apron_reach(w, u, depth);
    let f = [r[1], -r[0]];
    let add = |x: Point, y: Point| [x[0] + y[0], x[1] + y[1]];
    let shape = if forward {
        [u, w, add(w, f), add(add(w, f), r), add(u, r)]
    } else {
        let back = [u[0] - f[0], u[1] - f[1]];
        [back, u, w, add(w, r), add(back, r)]
    };
    let (x, y) = line;
    let mut out = Vec::with_capacity(6);
    for k in 0..5 {
        let (a, b) = (shape[k], shape[(k + 1) % 5]);
        let (sa, sb) = (orient(x, y, a), orient(x, y, b));
        if sa >= 0 {
            out.push(a);
        }
        if (sa > 0 && sb < 0) || (sa < 0 && sb > 0) {
            // `a + (b - a) sa / (sa - sb)`, exact as a fraction
            let den = sa - sb;
            let num = [
                i128::from(a[0]) * den + i128::from(b[0] - a[0]) * sa,
                i128::from(a[1]) * den + i128::from(b[1] - a[1]) * sa,
            ];
            let (num, den) = if den < 0 {
                ([-num[0], -num[1]], -den)
            } else {
                (num, den)
            };
            out.push(round_inward(num, den, y, x));
        }
    }
    out.dedup();
    if out.len() > 1 && out[0] == out[out.len() - 1] {
        out.pop();
    }
    out
}

// The parts of the overlay's result with their rings read: each edge labelled with the outline
// edge (or the edge of a built parcel's seam) it lies on, those runs joined, the rear thinned
// by the rear sag, as large land's parts are read (section 3.5, steps 5 and 6).
fn read_parts(region: &[Shape], pieces: &[Piece]) -> Vec<Vec<PartRing>> {
    let lookup = Lookup::new([0, 0], pieces);
    region
        .iter()
        .map(|shape| {
            std::iter::once(&shape.outer)
                .chain(&shape.holes)
                .map(|ring| PartRing::read(ring, pieces, &lookup, NO_LINES))
                .collect()
        })
        .collect()
}

// The outline edge an edge of a part's ring lies on, or `None` (rear, or a built parcel's seam).
fn on_outline(along: Along, n: usize) -> Option<usize> {
    match along {
        Along::Chain(index) if (index as usize) < n => Some(index as usize),
        _ => None,
    }
}

// Whether the result is the whole block: one part without a hole, every edge on the outline.
fn is_whole(parts: &[Vec<PartRing>], n: usize) -> bool {
    match parts {
        [part] => part.len() == 1 && part[0].along.iter().all(|&a| on_outline(a, n).is_some()),
        _ => false,
    }
}

fn counter_clockwise(polygon: &[Point]) -> Vec<Point> {
    let mut polygon = polygon.to_vec();
    if twice_area(&polygon) < 0 {
        polygon.reverse();
    }
    polygon
}

// Whether a built parcel reaches past the reach: one of its vertices, or the middle of one of
// its edges, lies strictly inside the block and outside every part of `region` (or in one of a
// part's holes). Points on or outside the block's outline within the overlay's rounding of the
// region say nothing: a parcel made by the split may stand a rounding past a street edge. One on
// the outline (within the lattice rounding) and `TAKE_OUT_SEAM_MM` or more from every part is
// land beyond the reach too (`PARCEL-102`: land taken by a placed building whose rear is the
// block's own outline, 40 m behind the reach; not joined, it was held whole by the put-back
// alone, whose straight edges to its far corners passed the outline's corners and ran up to 36 m
// outside the block). `O(v (n + m))`.
fn beyond_reach(polygon: &[Point], outline: &[Point], region: &[Shape]) -> bool {
    let v = polygon.len();
    let doubled = |i: usize| {
        let (a, b) = (polygon[i], polygon[(i + 1) % v]);
        [a, b]
    };
    let in_region = |place: &dyn Fn(&[Point]) -> Place| {
        region.iter().any(|shape| {
            place(&shape.outer) != Place::Outside
                && !shape.holes.iter().any(|hole| place(hole) == Place::Inside)
        })
    };
    let on_outline_beyond = |at: Point| {
        near_outline(at, outline)
            && !in_region(&|ring: &[Point]| point_in_polygon(ring, at))
            && !region.iter().any(|shape| {
                std::iter::once(&shape.outer)
                    .chain(&shape.holes)
                    .any(|ring| within_of_ring(ring, at, TAKE_OUT_SEAM_MM))
            })
    };
    (0..v).any(|i| {
        let at = polygon[i];
        let [a, b] = doubled(i);
        // the edge's middle on the lattice: within the rounding `near_outline` allows
        let middle = [(a[0] + b[0]).div_euclid(2), (a[1] + b[1]).div_euclid(2)];
        on_outline_beyond(at)
            || on_outline_beyond(middle)
            || (point_in_polygon(outline, at) == Place::Inside
                && !in_region(&|ring: &[Point]| point_in_polygon(ring, at)))
            || (midpoint_in_polygon(outline, a, b) == Place::Inside
                && !in_region(&|ring: &[Point]| midpoint_in_polygon(ring, a, b)))
    })
}

// The roots of the parts that have a street edge, in their order, each cut as section 3.6 cuts
// a hole when it goes round land out of reach, written in the block's frame, with the built
// parcels each shares area with. The cause when one cannot be made (`finish_at`'s, or
// `RoadInsideClosedBlock` for a hole no line cuts). `kept_off` are the polygons a
// later cut's land was kept off (section 20.3, step 2.3; empty otherwise): their vertices that a
// root's outer ring holds are put on it (`kept_off_put_back`). `seams` name the seam pieces of
// the built parcels joined beyond the reach, taken off the ring (`off_the_seams`). `mend` (land
// a later cut took from, or a copy with unzoned curb; round F1d) closes thin holes (`thin`),
// replaces every run of the ring inside a built parcel by the parcel's boundary, and mends a
// root `finish_at` would refuse (`mended`).
fn make_roots(
    block: &RoadBlock,
    parts: &[Vec<PartRing>],
    kept_off: &[Vec<Point>],
    seams: &[(usize, u32, u32)],
    mend: bool,
) -> Result<Vec<RoadBlock>, DefectCause> {
    let input = &block.input;
    let n = input.outline.len();
    let world = |p: Point| [p[0] + block.origin[0], p[1] + block.origin[1]];
    let built: Vec<Vec<Point>> = (input.built.iter())
        .map(|b| counter_clockwise(&b.polygon))
        .collect();
    // each with its smallest side key and its smallest vertex, the order of the roots
    let mut lands: Vec<(u64, Point, Land)> = Vec::new();
    for part in parts {
        let street = part.iter().any(|ring| {
            (ring.along.iter())
                .any(|&a| on_outline(a, n).is_some_and(|i| input.edge_kind[i] == EdgeKind::Street))
        });
        if !street {
            continue;
        }
        // the block's sides in the order the root's rings meet them: a street edge lies wholly
        // in its own apron, so each side is one run of one root
        let mut number = vec![NO_SIDE; input.sides.len()];
        let mut sides = Vec::new();
        let mut rings = Vec::with_capacity(part.len());
        for (r, ring) in part.iter().enumerate() {
            let (mut points, mut along) = crossings_inward(ring, &input.outline);
            // a hole no thicker than the lattice rounding, in land a later cut took from or a
            // copy with unzoned curb, is closed (round F1d): a needle the overlays' rounding
            // left along a kept built parcel's edge, or a hole of no area, which no line of the
            // hole cut could keep off the parcel
            if r > 0 && mend && thin(&points) {
                continue;
            }
            if r == 0 && !built.is_empty() {
                onto_outline(&mut points, &mut along, &input.outline);
            }
            // in land a later cut took from, or a copy with unzoned curb, a run of the ring inside
            // a built parcel is always replaced by the parcel's boundary (`mend`, round F1d): a
            // dropped run's chord could leave the land of step 2 and give a free parcel a sliver
            // past its stretch's end
            if r == 0 {
                vertices_put_back(&mut points, &mut along, &input.outline);
                // each step tried, and taken back where its ring is not simple or no longer
                // holds a built parcel whole it held: the seams kept, the drop of F1b and F1c
                // on the ring as F1c had it
                let before = (points.clone(), along.clone());
                off_the_seams(&mut points, &mut along, &built, seams, &input.outline);
                if !seams.is_empty() && !holds(&before.0, &points, &built) {
                    (points, along) = before.clone();
                }
                let put_back = |points: &mut Vec<Point>, along: &mut Vec<Along>, around: bool| {
                    built_put_back(points, along, &built, kept_off, &input.outline, around);
                    if !kept_off.is_empty() {
                        kept_off_put_back(points, along, kept_off, &input.outline);
                        built_put_back(points, along, &built, kept_off, &input.outline, around);
                    }
                };
                put_back(&mut points, &mut along, mend);
                if mend && !is_simple(&points) {
                    (points, along) = before;
                    put_back(&mut points, &mut along, false);
                }
            }
            let m = points.len();
            let mut kinds = Vec::with_capacity(m);
            let mut edge_side = Vec::with_capacity(m);
            for &along in &along {
                let (kind, side) = match on_outline(along, n) {
                    Some(i) if input.edge_kind[i] == EdgeKind::Street => {
                        (EdgeKind::Street, input.edge_side[i] as usize)
                    }
                    Some(i) => (input.edge_kind[i], usize::MAX),
                    None => (EdgeKind::Land, usize::MAX),
                };
                kinds.push(kind);
                edge_side.push(match side {
                    usize::MAX => NO_SIDE,
                    side => {
                        if number[side] == NO_SIDE {
                            number[side] = sides.len() as u32;
                            sides.push(input.sides[side].moved(block.origin));
                        }
                        number[side]
                    }
                });
            }
            rings.push(LandRing {
                points: points.iter().map(|&p| world(p)).collect(),
                kinds,
                edge_side,
            });
        }
        let least_key = sides.iter().map(|s| s.start_key).min().unwrap_or(u64::MAX);
        let smallest = rings[0].points.iter().copied().min().unwrap_or([0, 0]);
        // the block's marks go with it; a root keeps those whose two vertices it holds
        let land = Land {
            land: BlockLand::Closed,
            key: 0,
            rings,
            sides,
            corners: (input.corners.iter()).map(|c| c.map(world)).collect(),
        };
        lands.push((least_key, smallest, land));
    }
    lands.sort_by_key(|&(key, smallest, _)| (key, smallest));

    let mut roots = Vec::new();
    for (k, (_, _, mut land)) in lands.into_iter().enumerate() {
        land.key = root_key(input.key, k as u32);
        if land.rings.len() == 1 {
            let draft = land.into_draft();
            for draft in mended_parts(draft, input, block.origin, mend) {
                roots.push(finish_at(draft, block.origin)?);
            }
            continue;
        }
        let built_world: Vec<Vec<Point>> = (built.iter())
            .map(|b| b.iter().map(|&p| world(p)).collect())
            .collect();
        let cut = cut_holes_keeping(land, &built_world);
        if !cut.uncut.is_empty() {
            return Err(DefectCause::RoadInsideClosedBlock);
        }
        for mut draft in cut.drafts {
            draft_put_back(&mut draft, &built_world);
            for draft in mended_parts(draft, input, block.origin, mend) {
                roots.push(finish_at(draft, block.origin)?);
            }
        }
    }
    if !input.built.is_empty() {
        for root in &mut roots {
            root.input.built = (input.built.iter().zip(&built))
                .filter(|(_, b)| polygons_overlap(&root.input.outline, b))
                .map(|(b, _)| b.clone())
                .collect();
        }
    }
    Ok(roots)
}

// The seam strips of the built parcels joined beyond the reach taken off a root's outer ring
// (round F1d, `docs/parcels.md` section 3.10). A joined parcel's edges off the outline lay the
// seam's hull (2 mm) so that the overlay's rounding cannot cut into the parcel; where the hull
// lies beyond the reach the ring runs along its outer edges, and the strip between the hull's
// edge and the parcel's was land the box split gave to a free parcel: an arm 2 mm wide along
// the parcel's edges, up to 32 m past its stretch's end on the benchmark city. Each run of the
// ring's edges on one parcel's seam pieces (`seams`: the parcel and its pieces' index range)
// from `p` to `q` is replaced by the parcel's own boundary: from the crossing of the ring's
// edge before the run, produced past `p` by at most `SEAM_REACH_MM`, with the parcel's
// boundary nearest `p` (or, where it meets none, the edge's own crossing nearest `p`: an edge
// of land taken out ending on the parcel), along the parcel's vertices counter-clockwise (the
// parcel on the ring's land side), to the crossing of the edge after the run so found nearest
// `q`; each crossing rounded off the parcel (`round_off`). A run whose edges produced meet no
// edge of the parcel within that length is left as it was. The new edges along the parcel
// take `new_edge_label`. `O(r (v + m))` for the `r` runs, the parcel's `v` vertices and the
// ring's `m`; nothing without joined parcels.
fn off_the_seams(
    points: &mut Vec<Point>,
    along: &mut Vec<Along>,
    built: &[Vec<Point>],
    seams: &[(usize, u32, u32)],
    outline: &[Point],
) {
    if seams.is_empty() {
        return;
    }
    let on_seam = |a: Along| match a {
        Along::Chain(k) => seams.iter().find(|s| s.1 <= k && k < s.2).map(|s| s.0),
        _ => None,
    };
    // past `p` along `from -> p`, `SEAM_REACH_MM` long
    let produced = |from: Point, p: Point| {
        let d = sub(p, from);
        let l = isqrt_i128(len2(d)).max(1);
        [
            p[0] + (i128::from(d[0]) * i128::from(SEAM_REACH_MM) / l) as i64,
            p[1] + (i128::from(d[1]) * i128::from(SEAM_REACH_MM) / l) as i64,
        ]
    };
    for _ in 0..points.len() {
        let m = points.len();
        if m < 4 {
            return;
        }
        // a run's first edge: on a seam, the edge before it not on the same seam
        let Some((s, parcel)) = (0..m).find_map(|j| {
            let here = on_seam(along[j])?;
            (on_seam(along[(j + m - 1) % m]) != Some(here)).then_some((j, here))
        }) else {
            return;
        };
        let mut count = 1;
        while count < m - 2 && on_seam(along[(s + count) % m]) == Some(parcel) {
            count += 1;
        }
        let b = &built[parcel];
        let v = b.len();
        // the run's edges are `s .. s + count`; its vertices `p` (at `s`) to `q` (at `s + count`)
        let (a, p) = (points[(s + m - 1) % m], points[s]);
        let (q, w) = (points[(s + count) % m], points[(s + count + 1) % m]);
        // the edge before the run where it runs along an edge of the parcel (round F6: the ring
        // follows the parcel's own boundary up to the run, which is a nub of the seam at its
        // corner), or produced past `p`, or else the edge itself where it meets the parcel (it
        // ends on the parcel's edge, beside land taken out); likewise after
        let entry = on_parcel_edge(b, a, p)
            .or_else(|| crossing(p, produced(a, p), b, false))
            .or_else(|| crossing(a, p, b, true));
        let exit = on_parcel_edge(b, w, q)
            .or_else(|| crossing(q, produced(w, q), b, false))
            .or_else(|| crossing(w, q, b, true));
        let (Some((i, ti, p_in)), Some((j, tj, p_out))) = (entry, exit) else {
            // left as it was: its labels moved off the seam so that the search goes on
            for k in 0..count {
                along[(s + k) % m] = Along::Rear;
            }
            continue;
        };
        let mut chain = vec![round_off(p_in, b)];
        if i != j || tj.0 * ti.1 < ti.0 * tj.1 {
            let mut k = (i + 1) % v;
            loop {
                chain.push(b[k]);
                if k == j {
                    break;
                }
                k = (k + 1) % v;
            }
        }
        chain.push(round_off(p_out, b));
        // the ring turned so that the run's first vertex `p` is vertex 1; the run's vertices
        // `p ..= q` replaced by the chain
        let first = points[0];
        let turn = (s + m - 1) % m;
        points.rotate_left(turn);
        along.rotate_left(turn);
        let (into, out_of) = (along[0], along[count + 1]);
        let mut labels = Vec::with_capacity(chain.len() + 1);
        labels.push(into);
        for pair in chain.windows(2) {
            labels.push(new_edge_label(outline, [into, out_of], pair[0], pair[1]));
        }
        points.splice(1..=count + 1, chain);
        along.splice(0..=count + 1, labels.into_iter().chain([out_of]));
        let mut k = 0;
        while k < points.len() && points.len() > 3 {
            if points[k] == points[(k + 1) % points.len()] {
                points.remove(k);
                along.remove(k);
            } else {
                k += 1;
            }
        }
        if let Some(back) = points.iter().position(|&x| x == first) {
            points.rotate_left(back);
            along.rotate_left(back);
        }
    }
}

// Where the ring's edge from `u` to `x` runs along an edge of the parcel `b` (`u` on it within the
// lattice rounding, `lies_on`; `x` within the rounding of it and between its ends; the first such
// edge): that edge, `x`'s place along it as a fraction, and `x` itself, as `crossing` gives a
// crossing. The ring reaches the run at `x` on the parcel's own boundary, so the run is replaced
// from `x` (round F6: on the benchmark city rezoned at every tenth, block `c10c1ef8ca02c403`, a
// 2 mm nub of the seam at a parcel's corner where the ring came up the parcel's east edge to
// (296077, 238998) took the corner on the next edge as its entry, and its chain went round the
// whole parcel). A vertex past the edge's end is not on the parcel (block `bf0a56c84d0ebfce`:
// (143500, 101895), 2 mm below a parcel's corner): F1d's rule holds there. `O(v)`.
#[allow(clippy::type_complexity)]
fn on_parcel_edge(
    b: &[Point],
    u: Point,
    x: Point,
) -> Option<(usize, (i128, i128), ([i128; 2], i128))> {
    let v = b.len();
    let between = |k: usize| {
        let (c0, c1) = (b[k], b[(k + 1) % v]);
        let e = sub(c1, c0);
        let (c, t, l2) = (cross(e, sub(x, c0)), dot(sub(x, c0), e), len2(e));
        (c * c <= 2 * l2 && (0..=l2).contains(&t)).then_some((t, l2))
    };
    let (k, along) = (0..v).find_map(|k| {
        (lies_on(b, k, u).then(|| between(k)))
            .flatten()
            .map(|t| (k, t))
    })?;
    Some((k, along, ([i128::from(x[0]), i128::from(x[1])], 1)))
}

// Whether a root holds one of `built` (counter-clockwise, the block's frame) only in part: shares
// area with it without holding it whole. `O(k b v r)` at worst for the exact tests.
fn holds_in_part(roots: &[RoadBlock], built: &[Vec<Point>]) -> bool {
    roots.iter().any(|r| {
        let ring = &r.input.outline;
        (built.iter()).any(|b| polygons_overlap(ring, b) && !inside_land(ring, b))
    })
}

// Whether the ring `after` is simple and holds whole every built parcel the ring `before` held
// whole (`off_the_seams` taken back otherwise: a needle-shaped parcel whose tip the seam alone
// kept in the land). `O(b (v + m)^2)` at worst for the exact tests.
fn holds(before: &[Point], after: &[Point], built: &[Vec<Point>]) -> bool {
    is_simple(after)
        && built.iter().all(|b| {
            !polygons_overlap(before, b) || !inside_land(before, b) || inside_land(after, b)
        })
}

// How far the ring's edge next to a run on a joined parcel's seam is produced to meet the
// parcel (`off_the_seams`): the hull lies 2 mm off the parcel on each axis, so an edge that
// meets it at an angle of more than 0.2 degrees reaches the parcel within this.
const SEAM_REACH_MM: i64 = 1_000;

// The integer square root of `x >= 0`, rounded down. `O(log x)`.
fn isqrt_i128(x: i128) -> i128 {
    if x < 2 {
        return x;
    }
    let mut r = (x as f64).sqrt() as i128;
    while r * r > x {
        r -= 1;
    }
    while (r + 1) * (r + 1) <= x {
        r += 1;
    }
    r
}

// Whether the ring `points` is no thicker than the lattice rounding: fewer than three vertices,
// or twice its area at most 2 mm times its perimeter (its mean width, twice the area over the
// perimeter, at most 2 mm). `O(m)`.
fn thin(points: &[Point]) -> bool {
    let m = points.len();
    if m < 3 {
        return true;
    }
    let perimeter: f64 = (0..m)
        .map(|k| (len2(sub(points[(k + 1) % m], points[k])) as f64).sqrt())
        .sum();
    (twice_area(points).unsigned_abs() as f64) <= 2.0 * perimeter
}

// Whether `draft` passes `finish_at`'s tests: at least three vertices, a simple outline, and
// each of its sides one unbroken run of its edges. `O(m^2)` for the exact test.
fn finishes(draft: &Draft) -> bool {
    draft.outline.len() >= 3
        && is_simple(&draft.outline)
        && (0..draft.sides.len() as u32).all(|s| runs_of(&draft.edge_side, s).len() == 1)
}

// The runs of the edges labelled `side` in the ring `edge_side`, each as its first edge and its
// edge count, in ring order; a run across the ring's end is one. `O(m)`.
fn runs_of(edge_side: &[u32], side: u32) -> Vec<(usize, usize)> {
    let m = edge_side.len();
    let mut runs = Vec::new();
    for j in 0..m {
        if edge_side[j] == side && edge_side[(j + m - 1) % m] != side {
            let count = (0..m).take_while(|&k| edge_side[(j + k) % m] == side).count();
            runs.push((j, count));
        }
    }
    if runs.is_empty() && edge_side.first() == Some(&side) {
        runs.push((0, m));
    }
    runs
}

// The roots `draft` gives (`mend`: land a later cut took from, or a copy with unzoned curb):
// itself when it finishes or `mend` is off; else, as `mended` leaves it, itself when it then
// finishes, none when it has no area or street edge left, else its parts (`parted`) when they
// can be made, else itself, which `finish_at` refuses as before. So every root made before round
// F6 is made as it was. `O(m (n + m))` as `mended`, and `parted`'s cost only for a root that
// would fail.
fn mended_parts(mut draft: Draft, input: &BlockInput, origin: Point, mend: bool) -> Vec<Draft> {
    if !mend || finishes(&draft) {
        return vec![draft];
    }
    if !mended(&mut draft, input, origin) {
        return Vec::new();
    }
    if finishes(&draft) {
        return vec![draft];
    }
    parted(draft, input, origin).unwrap_or_else(|draft| vec![draft])
}

// The width of the take-out's seam: a taken polygon is widened by `TAKE_OUT_SEAM_MM` on each side
// of each edge (`widened_by_seam`), so land between two taken polygons, or between one and the
// curb, can be left as a sliver no wider than this.
const SEAM_WIDTH_MM: i64 = 2 * TAKE_OUT_SEAM_MM;

// A root that `mended` left not simple, parted where the take-out and the rounding left it
// touching itself (round F6, `docs/parcels.md` section 3.10, (4)): (1) needles no wider than the
// seam's width are taken out (`needles` at `SEAM_WIDTH_MM`: a spike of land between two taken
// polygons' seams, up to 50 m long on Kuopio); (2) when the ring is still not simple, the
// overlay reads it by the non-zero rule (`difference` with nothing taken): where the ring runs
// back along its own edge (a land edge laid on the curb the other way, the land on both sides of
// it taken), that edge and the run of the other under it cancel, and the land comes out as the
// simple parts that touched there, each edge labelled by the ring's edge it lies on (`lies_on`,
// running its way), else a land edge; each part is mended as a root is (`mended`) and kept when it
// finishes. The root as it was when a part has a hole, the overlay is out of range, or a part
// does not finish: it fails as before. The first part keeps the root's key; part `j` after it takes
// `root_key(key, j)`. `O(m^2)` for the needles, `O(m log m)` for the overlay and `O(q m)` for the
// labels of its `q` vertices, then `mended` per part.
// The draft goes back whole by value where it cannot be parted, as the caller keeps it (round
// P80-L1's marks made `Draft` larger than the lint's bound; the path is a failing root's).
#[allow(clippy::result_large_err)]
fn parted(draft: Draft, input: &BlockInput, origin: Point) -> Result<Vec<Draft>, Draft> {
    let mut whole = Draft {
        land: draft.land,
        key: draft.key,
        outline: draft.outline.clone(),
        kinds: draft.kinds.clone(),
        edge_side: draft.edge_side.clone(),
        sides: draft.sides.clone(),
        corners: draft.corners.clone(),
    };
    needles(&mut whole, i128::from(SEAM_WIDTH_MM) * i128::from(SEAM_WIDTH_MM));
    if whole.outline.len() < 3 || twice_area(&whole.outline) <= 0 {
        return Err(draft);
    }
    if finishes(&whole) {
        return Ok(vec![whole]);
    }
    let Some(shapes) = difference(origin, std::slice::from_ref(&whole.outline), &[]) else {
        return Err(draft);
    };
    let mut parts = Vec::with_capacity(shapes.len());
    for shape in shapes {
        if !shape.holes.is_empty() {
            return Err(draft);
        }
        let m = whole.outline.len();
        let q = shape.outer.len();
        let (mut kinds, mut edge_side) = (Vec::with_capacity(q), Vec::with_capacity(q));
        for k in 0..q {
            let (p, r) = (shape.outer[k], shape.outer[(k + 1) % q]);
            let on = (0..m).find(|&j| {
                let (a, b) = (whole.outline[j], whole.outline[(j + 1) % m]);
                dot(sub(r, p), sub(b, a)) > 0
                    && lies_on(&whole.outline, j, p)
                    && lies_on(&whole.outline, j, r)
            });
            kinds.push(on.map_or(EdgeKind::Land, |j| whole.kinds[j]));
            edge_side.push(on.map_or(NO_SIDE, |j| whole.edge_side[j]));
        }
        let mut part = Draft {
            land: whole.land,
            key: whole.key,
            outline: shape.outer,
            kinds,
            edge_side,
            sides: whole.sides.clone(),
            corners: whole.corners.clone(),
        };
        if !mended(&mut part, input, origin) {
            continue;
        }
        if !finishes(&part) {
            return Err(draft);
        }
        if !parts.is_empty() {
            part.key = root_key(whole.key, parts.len() as u32);
        }
        parts.push(part);
    }
    Ok(parts)
}

// Step (2) of `mended`: needles and repeated points taken out, a needle a vertex where the ring
// turns back along its own line (the next edge's far end within `width` of the longer edge's
// line, the two running opposite ways), the two edges made one of the longer one's kind and
// side. `w2` is that width squared: the lattice rounding's 2 mm^2 (`mended`, as round F1d built
// it) or the seam's width (`parted`, round F6). `O(m^2)` for the ring's `m` vertices at worst.
fn needles(draft: &mut Draft, w2: i128) {
    let mut j = 0;
    let mut quiet = 0;
    while draft.outline.len() >= 3 && quiet < draft.outline.len() {
        let m = draft.outline.len();
        let (i, k) = ((j + m - 1) % m, (j + 1) % m);
        let (u, v, w) = (draft.outline[i], draft.outline[j], draft.outline[k]);
        let (d1, d2) = (sub(v, u), sub(w, v));
        let back = |a: Point, b: Point, x: Point| {
            let d = sub(b, a);
            let c = cross(d, sub(x, a));
            c * c <= w2 * len2(d)
        };
        let needle = v == w
            || u == v
            || (dot(d1, d2) < 0
                && if len2(d1) >= len2(d2) {
                    back(u, v, w)
                } else {
                    back(v, w, u)
                });
        if !needle {
            j = k;
            quiet += 1;
            continue;
        }
        // edge `i` (u -> v) and edge `j` (v -> w) become one edge from `u` to `w`
        let keep = if len2(d1) >= len2(d2) { i } else { j };
        let (kind, side) = (draft.kinds[keep], draft.edge_side[keep]);
        draft.kinds[i] = kind;
        draft.edge_side[i] = side;
        draft.outline.remove(j);
        draft.kinds.remove(j);
        draft.edge_side.remove(j);
        j = i.min(draft.outline.len().saturating_sub(1));
        quiet = 0;
    }
}

// A root of a cut's land that `finish_at` would refuse, mended where the rounding of the
// overlays and the take-out left it so (round F1d, `docs/parcels.md` section 3.10); only for
// land a later cut took from or a copy with unzoned curb, and only for a root that would fail,
// so every root made before is made as it was. In order: (1) a land edge that lies on a street
// edge of the block (within the lattice rounding, running its way, `lies_on`) takes its kind and
// side: the take-out's clip met the curb there and labelled the land's edge as its own; (2) a
// needle is taken out: a vertex where the ring turns back along its own line (the next edge's
// far end within the lattice rounding of the edge's line, the two running opposite ways), the
// two edges made one of the longer one's kind and side; (3) a part left without three vertices
// or without area is land too thin for any parcel: `false`, the part is dropped; (4) a side the
// ring meets in more than one run (the take-out cut its frontage, the land behind joins it) is
// that many sides, the first keeping the side's keys and each other run the keys of its end
// points in the block's frame, as a run of a cut's copy has them (section 20.3, step 2.1).
// `O(m (n + m))` for the ring's `m` vertices and the outline's `n`.
fn mended(draft: &mut Draft, input: &BlockInput, origin: Point) -> bool {
    let outline = &input.outline;
    let n = outline.len();
    let local = |p: Point| [p[0] - origin[0], p[1] - origin[1]];
    // (1) land edges on the curb
    let m = draft.outline.len();
    for j in 0..m {
        if draft.kinds[j] != EdgeKind::Land {
            continue;
        }
        let (p, q) = (local(draft.outline[j]), local(draft.outline[(j + 1) % m]));
        let way = |e: usize| dot(sub(q, p), sub(outline[(e + 1) % n], outline[e])) > 0;
        let Some(e) = (0..n).find(|&e| {
            input.edge_kind[e] == EdgeKind::Street
                && way(e)
                && lies_on(outline, e, p)
                && lies_on(outline, e, q)
        }) else {
            continue;
        };
        let side = input.sides[input.edge_side[e] as usize].moved(origin);
        let number = match draft.sides.iter().position(|s| *s == side) {
            Some(k) => k,
            None => {
                draft.sides.push(side);
                draft.sides.len() - 1
            }
        };
        draft.kinds[j] = EdgeKind::Street;
        draft.edge_side[j] = number as u32;
    }
    // (2) needles, and repeated points
    needles(draft, 2);
    // (3) no area left
    if draft.outline.len() < 3 || twice_area(&draft.outline) <= 0 {
        return false;
    }
    // (4) a side in several runs: one side per run
    for side in 0..draft.sides.len() as u32 {
        let runs = runs_of(&draft.edge_side, side);
        let m = draft.outline.len();
        for &(first, count) in runs.iter().skip(1) {
            let start = local(draft.outline[first]);
            let end = local(draft.outline[(first + count) % m]);
            draft.sides.push(StreetSide {
                start_key: point_key(start),
                end_key: point_key(end),
                dead_end: draft.sides[side as usize].dead_end,
                rim: draft.sides[side as usize].rim,
            });
            let number = (draft.sides.len() - 1) as u32;
            for k in 0..count {
                draft.edge_side[(first + k) % m] = number;
            }
        }
    }
    // a side left without an edge by (2) is dropped, the others renumbered
    let used: Vec<bool> = (0..draft.sides.len() as u32)
        .map(|s| draft.edge_side.contains(&s))
        .collect();
    if used.contains(&false) {
        let mut number = vec![NO_SIDE; used.len()];
        let mut next = 0;
        for (s, &u) in used.iter().enumerate() {
            if u {
                number[s] = next;
                next += 1;
            }
        }
        let mut s = 0;
        draft.sides.retain(|_| {
            s += 1;
            used[s - 1]
        });
        for e in &mut draft.edge_side {
            if *e != NO_SIDE {
                *e = number[*e as usize];
            }
        }
    }
    draft.kinds.contains(&EdgeKind::Street)
}

// The ring of a part with its crossings on the outline rounded inward (`docs/parcels.md`
// section 20.12, 2): the overlay rounds a crossing to the nearest lattice point, which can lie
// up to 0.71 mm outside the land. Every vertex at an end of an edge on outline edge `i` that
// lies strictly right of that edge (outside) is moved to the inward rounding of its projection
// onto the edge's line, the projection held to the edge's extent, as a cut of section 8.4
// rounds its crossing; a vertex then still outside the block is moved so onto its nearest
// outline edge. A vertex that then repeats the next one is dropped with its edge. An outline
// vertex lies on its edges and never moves. `O(m n)` for `m` vertices and `n` outline edges.
fn crossings_inward(ring: &PartRing, outline: &[Point]) -> (Vec<Point>, Vec<Along>) {
    let (n, m) = (outline.len(), ring.points.len());
    let mut points = ring.points.clone();
    for (j, point) in points.iter_mut().enumerate() {
        for edge in [ring.along[(j + m - 1) % m], ring.along[j]] {
            let Some(i) = on_outline(edge, n) else {
                continue;
            };
            let (a, b) = (outline[i], outline[(i + 1) % n]);
            if orient(a, b, *point) < 0 {
                *point = inward_onto(*point, a, b);
            }
        }
        // a vertex still outside the block (near a corner of the outline, or a crossing of
        // land taken out with the outline, whose edges are on no outline edge): moved the same
        // way onto its nearest outline edge, at most three times
        for _ in 0..3 {
            if point_in_polygon(outline, *point) != Place::Outside {
                break;
            }
            let i = nearest_edge(outline, *point);
            *point = inward_onto(*point, outline[i], outline[(i + 1) % n]);
        }
    }
    let mut kept_points = Vec::with_capacity(m);
    let mut kept_along = Vec::with_capacity(m);
    for j in 0..m {
        if points[j] != points[(j + 1) % m] {
            kept_points.push(points[j]);
            kept_along.push(ring.along[j]);
        }
    }
    (kept_points, kept_along)
}

/// The edge of the closed ring `ring` nearest to `v`: the least squared distance, compared
/// exactly as a fraction; the first such edge on a tie. `O(r)`.
pub(in crate::simulation::parcels) fn nearest_edge(ring: &[Point], v: Point) -> usize {
    let m = ring.len();
    let distance = |j: usize| -> (i128, i128) {
        let (a, c) = (ring[j], ring[(j + 1) % m]);
        let d = sub(c, a);
        let l2 = len2(d);
        let t = dot(sub(v, a), d);
        if t <= 0 || l2 == 0 {
            (len2(sub(v, a)), 1)
        } else if t >= l2 {
            (len2(sub(v, c)), 1)
        } else {
            let x = cross(d, sub(v, a));
            (x * x, l2)
        }
    };
    let mut best = 0;
    for j in 1..m {
        let (x, y) = (distance(j), distance(best));
        if x.0 * y.1 < y.0 * x.1 {
            best = j;
        }
    }
    best
}

// The inward rounding (against the edge from `a` to `b`, the land on its left) of the projection
// of `p` onto the edge, held to the edge's extent. `O(1)`.
fn inward_onto(p: Point, a: Point, b: Point) -> Point {
    let d = sub(b, a);
    let l2 = len2(d);
    let t = dot(sub(p, a), d).clamp(0, l2);
    let num = [
        i128::from(a[0]) * l2 + i128::from(d[0]) * t,
        i128::from(a[1]) * l2 + i128::from(d[1]) * t,
    ];
    round_inward(num, l2, a, b)
}

// The edges of a part's outer ring that lie on an outline edge, within the lattice rounding and
// running its way, labelled with it, and neighbouring edges on one outline edge made one again
// (round F1c, `docs/parcels.md` section 3.10); after `crossings_inward`, for land that holds
// built parcels. Where a built parcel joined beyond the reach stands on the curb, the 2 mm hull
// of its side edge ends within a millimetre or two of the curb, and the overlay can keep a few
// millimetres of the hull's end, or a short rear from it, as the land's edge there; read as a
// seam or a rear it was a land edge that broke the street side in two, and the root could not be
// made. Land without built parcels is not touched. `O(h n)` for the ring's `h` edges on no
// outline edge and the outline's `n`, `O(m)` to join.
fn onto_outline(points: &mut Vec<Point>, along: &mut Vec<Along>, outline: &[Point]) {
    let n = outline.len();
    let m = points.len();
    let mut moved = false;
    for k in 0..m {
        if on_outline(along[k], n).is_some() {
            continue;
        }
        let (p, q) = (points[k], points[(k + 1) % m]);
        let way = |e: usize| dot(sub(q, p), sub(outline[(e + 1) % n], outline[e])) > 0;
        if let Some(e) =
            (0..n).find(|&e| way(e) && lies_on(outline, e, p) && lies_on(outline, e, q))
        {
            along[k] = Along::Chain(e as u32);
            moved = true;
        }
    }
    if !moved {
        return;
    }
    let mut k = 0;
    while k < points.len() && points.len() > 3 {
        let m = points.len();
        let prev = (k + m - 1) % m;
        if along[prev] == along[k] && on_outline(along[k], n).is_some() {
            points.remove(k);
            along.remove(k);
        } else {
            k += 1;
        }
    }
}

// The outline's vertices that the overlay's snapping left strictly inside a part's outer ring,
// put back (`docs/parcels.md` section 20.12, 2): where the outline turns away from the land by
// a fraction of a millimetre over a long run, the overlay can drop the vertex, and the part's
// edge then cuts across the land's edge. Each such vertex is put between the two ends of the
// part's edge nearest to it (the least squared distance, exact; the first such edge on a tie);
// each of the two new edges lies on the outline edge that ends or starts at the vertex when
// its other end does too, and otherwise keeps the old edge's label. `O(n m)` for the `n`
// outline vertices and the ring's `m`, the vertices outside the ring's box passed over at
// `O(1)`.
fn vertices_put_back(points: &mut Vec<Point>, along: &mut Vec<Along>, outline: &[Point]) {
    let n = outline.len();
    for k in 0..n {
        let v = outline[k];
        let b = bounds(points);
        if v[0] <= b[0] || v[0] >= b[2] || v[1] <= b[1] || v[1] >= b[3] {
            continue;
        }
        if point_in_polygon(points, v) != Place::Inside {
            continue;
        }
        let m = points.len();
        let best = nearest_edge(points, v);
        let (a, c) = (points[best], points[(best + 1) % m]);
        let old = along[best];
        let on = |e: usize, p: Point| lies_on(outline, e, p);
        let before = (k + n - 1) % n;
        let first = if on(before, a) {
            Along::Chain(before as u32)
        } else {
            old
        };
        let second = if on(k, c) {
            Along::Chain(k as u32)
        } else {
            old
        };
        along[best] = first;
        points.insert(best + 1, v);
        along.insert(best + 1, second);
    }
}

// Whether `p` lies on outline edge `e`: within 1.41 mm of its line (the lattice rounding), and
// within its extent and a thousandth of its length past either end. `O(1)`.
fn lies_on(outline: &[Point], e: usize, p: Point) -> bool {
    let n = outline.len();
    let (u, w) = (outline[e], outline[(e + 1) % n]);
    let d = sub(w, u);
    let (x, t, l2) = (cross(d, sub(p, u)), dot(sub(p, u), d), len2(d));
    x * x <= 2 * l2 && t >= -l2 / 1_000 && t <= l2 + l2 / 1_000
}

// The built parcels (`built`, counter-clockwise) that a part's outer ring holds only in part,
// made whole in it (round F1b, `docs/parcels.md` section 3.10). Where a built parcel lies along
// the block's curb its vertices sit on the curb within the lattice rounding, and the ring's edge
// there runs from a crossing rounded inward (`crossings_inward`) or snapped by the overlay: a
// fraction of a millimetre of the parcel can lie outside the ring, or a crossing inside the
// parcel; so too beside land taken out of a later cut (section 20.3, step 2.3), where the
// overlay rounds the crossings of the clip with the parcel's edges. For each such parcel, in
// order: every run of the ring's vertices strictly inside it is replaced by the parcel's own
// boundary (`around_built`; round F1c: until then such vertices were dropped, and the chord
// between their neighbours could cut across an earlier cut's parcel), then every vertex of it
// strictly outside the ring is put between the two ends of the ring's edge nearest to it (the
// least squared distance, exact; the first such edge on a tie). A new edge lies on outline edge
// `i` when both its ends do (`lies_on`; the old edge's own first), else it is a rear.
// `O(b v (m + n))` for `b` such parcels of `v` vertices, the ring's `m` and the outline's `n`,
// and `O(r v (m + v))` for the `r` runs of the ring inside a parcel; nothing for a parcel the
// ring holds whole or not at all. With `around` (round F1d: land a later cut took from, or a
// copy with unzoned curb) every run inside a parcel takes the parcel's boundary, none dropped.
fn built_put_back(
    points: &mut Vec<Point>,
    along: &mut Vec<Along>,
    built: &[Vec<Point>],
    kept_off: &[Vec<Point>],
    outline: &[Point],
    around: bool,
) {
    let label = |prefer: [Along; 2], p: Point, q: Point| new_edge_label(outline, prefer, p, q);
    for b in built {
        if !polygons_overlap(points, b) || inside_land(points, b) {
            continue;
        }
        if around {
            around_built(points, along, b, &label);
        } else {
            drop_or_around(points, along, b, kept_off, outline, &label);
        }
        for &w in b {
            if point_in_polygon(points, w) != Place::Outside {
                continue;
            }
            let m = points.len();
            let best = nearest_edge(points, w);
            let (a, c) = (points[best], points[(best + 1) % m]);
            let old = along[best];
            along[best] = label([old, old], a, w);
            points.insert(best + 1, w);
            along.insert(best + 1, label([old, old], w, c));
        }
    }
}

// The label of a new edge of a root's ring from `p` to `q`: the first outline edge both ends lie
// on (`lies_on`), those of `prefer` (the labels of the edges it takes the place of) first, else a
// rear. `O(n)`.
fn new_edge_label(outline: &[Point], prefer: [Along; 2], p: Point, q: Point) -> Along {
    let n = outline.len();
    let both = |e: usize| lies_on(outline, e, p) && lies_on(outline, e, q);
    (prefer.into_iter())
        .filter_map(|a| on_outline(a, n))
        .chain(0..n)
        .find(|&e| both(e))
        .map_or(Along::Rear, |e| Along::Chain(e as u32))
}

// The vertices of the polygons a later cut's land was kept off (`kept_off`: the earlier cuts'
// free parcels and the built parcels in an earlier claim, section 20.3, step 2.3) that a root's
// outer ring holds strictly inside, each put between the two ends of the ring's edge nearest to
// it (exact; the first on a tie), round F1c. The take-out seam keeps the land off those polygons
// by more than the overlay moves a crossing, except along a kept built parcel's edge: that is
// taken out of the clip exactly, and where it runs within a millimetre of an earlier parcel's
// edge (a strip's side line or rear on the built parcel's edge, 7.3 step 7) the overlay's
// rounding of a crossing on it can take the ring's edge a fraction of a millimetre into the
// earlier parcel, by the parcel's vertex. Put on the ring, the vertex leaves the parcel's edges
// on the ring's far side. `O(t v (m + n))` for `t` polygons of `v` vertices whose box meets the
// ring's, the ring's `m` and the outline's `n`.
fn kept_off_put_back(
    points: &mut Vec<Point>,
    along: &mut Vec<Along>,
    kept_off: &[Vec<Point>],
    outline: &[Point],
) {
    for polygon in kept_off {
        if boxes_apart(&bounds(points), &bounds(polygon)) {
            continue;
        }
        for &w in polygon {
            if point_in_polygon(points, w) != Place::Inside {
                continue;
            }
            let m = points.len();
            let best = nearest_edge(points, w);
            let (a, c) = (points[best], points[(best + 1) % m]);
            let old = along[best];
            along[best] = new_edge_label(outline, [old, old], a, w);
            points.insert(best + 1, w);
            along.insert(best + 1, new_edge_label(outline, [old, old], w, c));
        }
    }
}

// The ring's vertices strictly inside the built parcel `b` (counter-clockwise) taken out: each is
// dropped, its neighbours joined (round F1b), unless the chord between them would cross into a
// polygon of `kept_off` (an earlier cut's free parcel, a built parcel in an earlier claim) or out
// of the block's `outline`: then
// every run inside `b` is replaced by `b`'s own boundary (`around_built`, round F1c). Dropping
// is kept where it is safe: the surgery's new edges along the parcel are rears where they leave
// the curb's rounding, and on the game's blocks it split street sides that dropping kept whole.
// `O(m (v + k w))` for the ring's `m` vertices, `b`'s `v` and the `k` kept-off polygons' `w`.
fn drop_or_around(
    points: &mut Vec<Point>,
    along: &mut Vec<Along>,
    b: &[Point],
    kept_off: &[Vec<Point>],
    outline: &[Point],
    label: &dyn Fn([Along; 2], Point, Point) -> Along,
) {
    let n = outline.len();
    let cuts_kept_off = |p: Point, q: Point| {
        kept_off.iter().any(|k| {
            let n = k.len();
            (0..n).any(|i| cross_properly(p, q, k[i], k[(i + 1) % n]))
                || midpoint_in_polygon(k, p, q) == Place::Inside
        }) || (0..n).any(|i| cross_properly(p, q, outline[i], outline[(i + 1) % n]))
            || midpoint_in_polygon(outline, p, q) == Place::Outside
    };
    // the chord each run inside `b` would leave, between the run's two neighbours outside it
    let m = points.len();
    let inside: Vec<bool> = (0..m)
        .map(|j| point_in_polygon(b, points[j]) == Place::Inside)
        .collect();
    if inside.iter().all(|&x| x) {
        return;
    }
    let chord_cuts = (0..m)
        .filter(|&j| inside[j] && !inside[(j + m - 1) % m])
        .any(|j| {
            let mut k = j;
            while inside[k % m] {
                k += 1;
            }
            cuts_kept_off(points[(j + m - 1) % m], points[k % m])
        });
    if chord_cuts {
        around_built(points, along, b, label);
        return;
    }
    let mut j = 0;
    while j < points.len() && points.len() > 3 {
        if point_in_polygon(b, points[j]) != Place::Inside {
            j += 1;
            continue;
        }
        let m = points.len();
        let prev = (j + m - 1) % m;
        along[prev] = label([along[prev], along[j]], points[prev], points[(j + 1) % m]);
        points.remove(j);
        along.remove(j);
    }
}

// The ring's vertices strictly inside the built parcel `b` (counter-clockwise), run by run,
// replaced by `b`'s own boundary (round F1c, `docs/parcels.md` section 3.10): for a run from
// `x1` to `xk` between the ring's vertices `u` and `w` outside `b`, the exact crossing of the
// edge `u -> x1` with `b`'s boundary nearest `x1` and that of `xk -> w` nearest `xk`, each
// rounded off the parcel (`round_off`), and between them `b`'s vertices counter-clockwise, so
// that the parcel lies on the ring's land side. The two edges to `u` and `w` keep their labels;
// the edges along `b` take `label`. Nothing is dropped without its place being taken by the
// parcel's boundary, so the ring moves only across the parcel and by the rounding off it.
// `O(v (m + v))` per run for the ring's `m` vertices and `b`'s `v`; at most `m` runs.
fn around_built(
    points: &mut Vec<Point>,
    along: &mut Vec<Along>,
    b: &[Point],
    label: &dyn Fn([Along; 2], Point, Point) -> Along,
) {
    let v = b.len();
    for _ in 0..points.len() {
        let m = points.len();
        let inside = |j: usize| point_in_polygon(b, points[j % m]) == Place::Inside;
        let Some(s) = (0..m).find(|&j| inside(j) && !inside(j + m - 1)) else {
            return;
        };
        let mut count = 1;
        while count < m && inside(s + count) {
            count += 1;
        }
        let (u, x1) = (points[(s + m - 1) % m], points[s]);
        let (xk, w) = (points[(s + count - 1) % m], points[(s + count) % m]);
        let (Some((i, ti, p_in)), Some((j, tj, p_out))) =
            (crossing(u, x1, b, true), crossing(xk, w, b, false))
        else {
            return;
        };
        let mut chain = vec![round_off(p_in, b)];
        // `b`'s vertices from the entry's edge `i` to the exit's edge `j`, counter-clockwise;
        // none when both lie on one edge with the exit no nearer its start than the entry
        if i != j || tj.0 * ti.1 < ti.0 * tj.1 {
            let mut k = (i + 1) % v;
            loop {
                chain.push(b[k]);
                if k == j {
                    break;
                }
                k = (k + 1) % v;
            }
        }
        chain.push(round_off(p_out, b));
        // the ring turned so that `u` is vertex 0 and the run follows it; turned back after to
        // start at its old first vertex when that is left
        let first = points[0];
        let turn = (s + m - 1) % m;
        points.rotate_left(turn);
        along.rotate_left(turn);
        let (into, out_of) = (along[0], along[count]);
        let mut labels = Vec::with_capacity(chain.len());
        labels.push(into);
        for pair in chain.windows(2) {
            labels.push(label([into, out_of], pair[0], pair[1]));
        }
        // the edge from the last new vertex to `w` keeps the run's last edge's label
        labels.push(out_of);
        points.splice(1..=count, chain);
        along.splice(0..=count, labels);
        // a point repeating the next one goes with its edge of no length
        let mut k = 0;
        while k < points.len() && points.len() > 3 {
            if points[k] == points[(k + 1) % points.len()] {
                points.remove(k);
                along.remove(k);
            } else {
                k += 1;
            }
        }
        if let Some(back) = points.iter().position(|&p| p == first) {
            points.rotate_left(back);
            along.rotate_left(back);
        }
    }
}

// The built parcels (`built`, counter-clockwise, in the draft's coordinates) that a piece of the
// hole cut holds only in part, made whole in it (round F1b, `docs/parcels.md` section 3.10): the
// cut's crossing on the curb is rounded inward, and the piece's curb edge from it runs a
// fraction of a millimetre inside a built parcel's vertex on the curb beyond. Each vertex of
// such a parcel strictly outside the piece is put between the two ends of the piece's edge
// nearest to it (exact; the first on a tie), both halves keeping the edge's kind and side.
// `O(b v m)` for `b` such parcels of `v` vertices and the piece's `m`; nothing for a parcel the
// piece holds whole or not at all.
fn draft_put_back(draft: &mut Draft, built: &[Vec<Point>]) {
    for b in built {
        if !polygons_overlap(&draft.outline, b) || inside_land(&draft.outline, b) {
            continue;
        }
        // the piece's vertices inside the parcel replaced by its boundary (round F1c): each edge
        // labelled by the piece's edge it came from, the new ones land edges
        let mut along: Vec<Along> = (0..draft.outline.len() as u32).map(Along::Chain).collect();
        around_built(&mut draft.outline, &mut along, b, &|_, _, _| Along::Rear);
        let (kinds, sides) = (draft.kinds.clone(), draft.edge_side.clone());
        draft.kinds = (along.iter())
            .map(|a| match a {
                Along::Chain(k) => kinds[*k as usize],
                _ => EdgeKind::Land,
            })
            .collect();
        draft.edge_side = (along.iter())
            .map(|a| match a {
                Along::Chain(k) => sides[*k as usize],
                _ => NO_SIDE,
            })
            .collect();
        for &w in b {
            if point_in_polygon(&draft.outline, w) != Place::Outside {
                continue;
            }
            let best = nearest_edge(&draft.outline, w);
            draft.outline.insert(best + 1, w);
            draft.kinds.insert(best + 1, draft.kinds[best]);
            draft.edge_side.insert(best + 1, draft.edge_side[best]);
        }
    }
}

// Whether `p` lies within the lattice rounding of the outline: its squared distance from the
// nearest outline edge at most 2 mm2. `O(n)`.
fn near_outline(p: Point, outline: &[Point]) -> bool {
    let n = outline.len();
    let e = nearest_edge(outline, p);
    let (a, c) = (outline[e], outline[(e + 1) % n]);
    let (d, w) = (sub(c, a), sub(p, a));
    let (l2, t) = (len2(d), dot(w, d));
    if t <= 0 {
        len2(w) <= 2
    } else if t >= l2 {
        len2(sub(p, c)) <= 2
    } else {
        let x = cross(d, w);
        x * x <= 2 * l2
    }
}

// Whether the edge from `p` to `q` lies along an edge of `outline` (land on the left of both):
// both ends within the lattice rounding of the outline edge's line, on its land side, inside
// its extent, running the same way, as a frontage edge does (`check::frontage_flags`). `O(n)`.
fn on_the_outline(p: Point, q: Point, outline: &[Point]) -> bool {
    let n = outline.len();
    (0..n).any(|i| {
        let (a, b) = (outline[i], outline[(i + 1) % n]);
        let d = sub(b, a);
        let l2 = len2(d);
        let on = |x: Point| {
            let c = cross(d, sub(x, a));
            let t = dot(sub(x, a), d);
            c >= 0 && c * c <= 2 * l2 && t >= 0 && t <= l2
        };
        dot(sub(q, p), d) > 0 && on(p) && on(q)
    })
}
