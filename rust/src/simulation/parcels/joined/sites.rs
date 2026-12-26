// SPDX-License-Identifier: GPL-3.0-or-later

//! Joined plots of the strips (`docs/parcels.md` section 10.2): the groups of two or three
//! neighbouring parcels along one street that a wanted building rectangle fits in, with the
//! exact union of each, and the pick among them.
//!
//! A group must pass all of:
//!
//! 1. none of its parcels is at a dead end;
//! 2. same street side: every parcel's side is the same, and each parcel begins exactly where
//!    the one before ends;
//! 3. same leg: every frontage edge of each parcel on that side lies on one and the same leg
//!    of it, and each parcel has such an edge;
//! 4. it is least: the wanted rectangle fits in no smaller part of the group;
//! 5. its summed frontage is at most the wanted width plus the profile's greatest width;
//! 6. the union of its polygons is one simple polygon ([`union_of`]);
//! 7. the wanted rectangle fits in the union with only the union's edges on that side and leg
//!    as frontage.
//!
//! A parcel's side is the side that starts at its anchor, and its place on it is its frontage
//! interval, as the strips state them. So a piece of a re-cut parcel and a parcel made in a
//! region round built parcels, whose anchors are other points, join nothing unless that point
//! is the start of a street side.
//!
//! Integers only.

use super::union::{UnionScratch, union_of};
use super::{Candidate, PlotRequest, pick_plot};
use crate::simulation::parcels::check::{frontage_flags, rectangle_fits};
use crate::simulation::parcels::geom::{cross, dot, len2, sub, twice_area};
use crate::simulation::parcels::hash::{mix, point_key};
use crate::simulation::parcels::rect::{RectScratch, rect_any, rect_fit};
use crate::simulation::parcels::strips;
use crate::simulation::parcels::types::{
    Block, EdgeKind, NO_SIDE, Parcel, ParcelKind, Point, Profile,
};

/// One group of neighbouring strips parcels that may be joined into one plot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StripSite {
    /// The group's parcels as indices into the parcel list the sites were found in, in
    /// frontage order. Only the first [`StripSite::count`] are meant.
    pub parcels: [u32; 3],
    /// How many parcels the group joins: two or three.
    pub count: u32,
    /// The exact union of the parcels' polygons, counter-clockwise from its smallest vertex.
    /// This is the polygon the joined plot is built as.
    pub polygon: Vec<Point>,
    /// The street side the group fronts on, as an index into [`Block::sides`].
    pub side: u32,
    /// Where the group's frontage starts, as a length along its side: the first parcel's
    /// start.
    pub front_start: i64,
    /// Where the group's frontage ends: the last parcel's end.
    pub front_end: i64,
    /// The summed frontage of the parcels, in millimetres.
    pub frontage: i64,
}

impl StripSite {
    /// The group's parcels, in frontage order.
    pub fn members(&self) -> &[u32] {
        &self.parcels[..self.count as usize]
    }
}

/// What [`strip_sites`] found on one cut of a block for one wanted rectangle.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StripSites {
    /// Width of the wanted rectangle the groups were found for.
    pub rect_width: i64,
    /// Depth of the wanted rectangle.
    pub rect_depth: i64,
    /// Every valid group. Groups overlap each other: a parcel may be in several. Listed by
    /// side, leg and frontage, and within one run of neighbours by where the group ends, a
    /// pair before the triple that ends at the same parcel.
    pub groups: Vec<StripSite>,
    /// A greatest set of groups that share no parcel, as indices into `groups`: along each
    /// run of neighbours the group that ends first is taken, then the next that starts after
    /// it. These can all be built at once.
    pub chosen: Vec<u32>,
    /// Parcels in which the rectangle fits without joining, with only the parcel's edges on
    /// its own side and leg as frontage. No group holds one of these.
    pub single: Vec<u32>,
    /// Windows of two or three neighbours that pass every condition but the frontage cap.
    pub capped: u32,
}

// "No street side": the mark of a polygon edge that is no frontage.
const NO_LEG: (u32, i32) = (NO_SIDE, 0);

#[derive(Default)]
struct Scratch {
    edge_legs: Vec<(u32, i32)>,
    front: Vec<bool>,
    rect: RectScratch,
    union: UnionScratch,
    polygon: Vec<Point>,
}

// Per edge of `polygon`: the side and leg of the block's street edge it lies on, or `NO_LEG`.
// The frontage test of section 6: both ends within the extent of the street edge, on its line
// or left of it by at most the lattice rounding, running the same way. Where an edge passes
// that test for more than one street edge, the first in outline order counts.
//
// `O(m s)` for `m` polygon edges and `s` street edges; a street edge whose box is more than
// 2 mm from the polygon's is passed over after `O(1)`.
fn edge_legs(block: &Block, legs: &[i32], polygon: &[Point], out: &mut Vec<(u32, i32)>) {
    let m = polygon.len();
    out.clear();
    out.resize(m, NO_LEG);
    let (mut lo, mut hi) = ([i64::MAX; 2], [i64::MIN; 2]);
    for q in polygon {
        for c in 0..2 {
            lo[c] = lo[c].min(q[c]);
            hi[c] = hi[c].max(q[c]);
        }
    }
    let outline = block.outline();
    let n = outline.len();
    for e in 0..n {
        let side = block.edge_sides()[e];
        if block.edge_kinds()[e] != EdgeKind::Street || side == NO_SIDE {
            continue;
        }
        let (u, w) = (outline[e], outline[(e + 1) % n]);
        if u[0].min(w[0]) > hi[0] + 2
            || u[0].max(w[0]) < lo[0] - 2
            || u[1].min(w[1]) > hi[1] + 2
            || u[1].max(w[1]) < lo[1] - 2
        {
            continue;
        }
        let d = sub(w, u);
        let l2 = len2(d);
        let on = |p: Point| {
            let c = cross(d, sub(p, u));
            let t = dot(sub(p, u), d);
            c >= 0 && c * c <= 2 * l2 && t >= 0 && t <= l2
        };
        for i in 0..m {
            if out[i] != NO_LEG {
                continue;
            }
            let (a, b) = (polygon[i], polygon[(i + 1) % m]);
            if dot(sub(b, a), d) > 0 && on(a) && on(b) {
                out[i] = (side, legs[e]);
            }
        }
    }
}

// Whether the rectangle fits in `polygon` with only its edges on `leg` as frontage.
fn fits_on_leg(
    block: &Block,
    legs: &[i32],
    polygon: &[Point],
    leg: (u32, i32),
    rect: (i64, i64),
    s: &mut Scratch,
) -> bool {
    edge_legs(block, legs, polygon, &mut s.edge_legs);
    s.front.clear();
    s.front.extend(s.edge_legs.iter().map(|&x| x == leg));
    rect_fit(polygon, &s.front, rect.0, rect.1, &mut s.rect).is_some()
}

/// The joined plots of the strips for a wanted building rectangle of `rect_width` by
/// `rect_depth` millimetres: every group of two or three parcels of `parcels` that passes the
/// seven conditions of `docs/parcels.md` section 10.2 (listed in this file's header), with
/// the frontage cap of condition 5, the wanted width plus the profile's greatest width.
///
/// `parcels` is the strips' cut of `block` with `profile`, free parcels only or with the built
/// ones listed too (those are passed over).
///
/// The cost of finding the sites of a block: the legs of its sides (section 7.2) once; per
/// parcel of `v` vertices its edges against the `s` street edges near it and one rectangle
/// test, `O(v s + f v log v)`; per window (at most two end at each parcel) one union,
/// `O(V log V + V^2)` for its `V` vertices, and the same two tests on it. For `k` parcels
/// that is `O(k (V s + f V log V + V^2))` after an `O(k log k)` sort. The buffers are kept
/// for the call; each group found is one new polygon.
pub fn strip_sites(
    block: &Block,
    profile: &Profile,
    parcels: &[Parcel],
    rect_width: i64,
    rect_depth: i64,
) -> StripSites {
    let cap = rect_width + profile.greatest_width;
    sites_with_cap(block, profile, parcels, rect_width, rect_depth, cap)
}

// `strip_sites` with the frontage cap of condition 5 as a value of its own.
pub(super) fn sites_with_cap(
    block: &Block,
    profile: &Profile,
    parcels: &[Parcel],
    rect_width: i64,
    rect_depth: i64,
    cap: i64,
) -> StripSites {
    let rect = (rect_width, rect_depth);
    let mut res = StripSites {
        rect_width,
        rect_depth,
        ..StripSites::default()
    };
    let legs = strips::legs(block, profile);
    let outline = block.outline();
    let mut s = Scratch::default();
    let count = parcels.len();
    // per parcel: its side and its one leg on that side, or `None` when it cannot join
    let mut place: Vec<Option<(u32, i32)>> = vec![None; count];
    let mut alone = vec![false; count];
    for (i, p) in parcels.iter().enumerate() {
        // condition 1; a built parcel in the list is no free parcel, and a lot on a turning
        // circle's rim, a wedge, joins no neighbour (`ROAD-149`): a row house has no place there
        if matches!(p.kind, ParcelKind::Built | ParcelKind::DeadEnd | ParcelKind::Rim) {
            continue;
        }
        let side = block
            .sides()
            .iter()
            .position(|sd| outline[sd.first_edge as usize] == p.anchor);
        let Some(side) = side else { continue };
        // condition 3: one leg among the parcel's frontage edges on its side
        edge_legs(block, &legs, &p.polygon, &mut s.edge_legs);
        let mut on_side = s
            .edge_legs
            .iter()
            .filter(|x| x.0 == side as u32)
            .map(|x| x.1);
        let Some(leg) = on_side.next() else { continue };
        if on_side.any(|l| l != leg) {
            continue;
        }
        let leg = (side as u32, leg);
        place[i] = Some(leg);
        // condition 4, the smallest part: a parcel that carries the rectangle alone
        s.front.clear();
        s.front.extend(s.edge_legs.iter().map(|&x| x == leg));
        alone[i] = rect_fit(&p.polygon, &s.front, rect.0, rect.1, &mut s.rect).is_some();
        if alone[i] {
            res.single.push(i as u32);
        }
    }
    // runs of neighbours: one side and leg, each parcel beginning where the one before ends
    let mut order: Vec<u32> = (0..count as u32)
        .filter(|&i| place[i as usize].is_some())
        .collect();
    order.sort_by_key(|&i| {
        let p = &parcels[i as usize];
        (place[i as usize], p.front_start, p.front_end)
    });
    let mut pair_ok: Vec<bool> = Vec::new();
    let mut a = 0;
    while a < order.len() {
        let mut b = a + 1;
        while b < order.len()
            && place[order[b] as usize] == place[order[a] as usize]
            && parcels[order[b] as usize].front_start == parcels[order[b - 1] as usize].front_end
        {
            b += 1;
        }
        let run = &order[a..b];
        let Some(leg) = place[run[0] as usize] else {
            break;
        };
        // windows by the parcel they end at, the pair before the triple. `pair_ok[e]`: the
        // pair ending at `e` carries the rectangle (whatever its frontage), so no triple that
        // holds it is least. `next_free`: the first parcel no chosen group has used.
        pair_ok.clear();
        pair_ok.resize(run.len(), false);
        let mut next_free = 0;
        for e in 1..run.len() {
            for len in [2usize, 3] {
                if e + 1 < len {
                    continue;
                }
                let first = e + 1 - len;
                let window = &run[first..=e];
                if window.iter().any(|&i| alone[i as usize])
                    || (len == 3 && (pair_ok[e - 1] || pair_ok[e]))
                {
                    continue;
                }
                // conditions 6 and 7
                let mut parts: [&[Point]; 3] = [&[]; 3];
                for (k, &i) in window.iter().enumerate() {
                    parts[k] = &parcels[i as usize].polygon;
                }
                let mut polygon = std::mem::take(&mut s.polygon);
                let fits = union_of(&parts[..len], &mut s.union, &mut polygon)
                    && fits_on_leg(block, &legs, &polygon, leg, rect, &mut s);
                s.polygon = polygon;
                if !fits {
                    continue;
                }
                if len == 2 {
                    pair_ok[e] = true;
                }
                // condition 5
                let frontage: i64 = window
                    .iter()
                    .map(|&i| parcels[i as usize].front_end - parcels[i as usize].front_start)
                    .sum();
                if frontage > cap {
                    res.capped += 1;
                    continue;
                }
                let mut members = [0u32; 3];
                members[..len].copy_from_slice(window);
                if first >= next_free {
                    res.chosen.push(res.groups.len() as u32);
                    next_free = e + 1;
                }
                res.groups.push(StripSite {
                    parcels: members,
                    count: len as u32,
                    polygon: s.polygon.clone(),
                    side: leg.0,
                    front_start: parcels[window[0] as usize].front_start,
                    front_end: parcels[window[len - 1] as usize].front_end,
                    frontage,
                });
            }
        }
        a = b;
    }
    res
}

/// The free parcels of `parcels` in which a rectangle of `width` by `depth` fits by the rule
/// of `docs/parcels.md` section 6, as the checker applies it: at the parcel's street frontage
/// found by geometry, or anywhere in the parcel at a dead end. `out` is cleared first.
///
/// `O(v s + f v log v)` per parcel of `v` vertices near `s` street edges.
pub fn parcels_that_fit(
    block: &Block,
    parcels: &[Parcel],
    width: i64,
    depth: i64,
    out: &mut Vec<u32>,
) {
    out.clear();
    let mut front = Vec::new();
    let mut rect = RectScratch::default();
    for (i, p) in parcels.iter().enumerate() {
        let fits = match p.kind {
            ParcelKind::Built => false,
            // against a turning circle's rim alone (`ROAD-149`)
            ParcelKind::Rim => {
                rectangle_fits(block, p.kind, &p.polygon, (width, depth), &mut front, &mut rect)
            }
            ParcelKind::DeadEnd => rect_any(&p.polygon, width, depth, &mut rect).is_some(),
            ParcelKind::Strip | ParcelKind::Box => {
                frontage_flags(block, &p.polygon, &mut front);
                rect_fit(&p.polygon, &front, width, depth, &mut rect).is_some()
            }
        };
        if fits {
            out.push(i as u32);
        }
    }
}

/// The stable key of a strips parcel or group for the picking rule: made from the block's
/// key, the key of the street side that starts at `anchor` and the frontage interval. Where
/// no side starts at `anchor` (a piece of a re-cut parcel, a parcel made in a region round
/// built parcels) the point's own key stands in.
pub fn plot_key(block: &Block, anchor: Point, front_start: i64, front_end: i64) -> u64 {
    let outline = block.outline();
    let side_key = block
        .sides()
        .iter()
        .find(|sd| outline[sd.first_edge as usize] == anchor)
        .map_or(point_key(anchor), |sd| sd.start_key);
    mix(block.key() ^ mix(side_key ^ mix(front_start as u64 ^ mix(front_end as u64))))
}

/// What a request takes from a cut of the strips.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StripPlot {
    /// One free parcel, by its index in the parcel list.
    Parcel(u32),
    /// A joined plot, by its index in [`StripSites::groups`].
    Group(u32),
}

/// The plot a request takes from a cut of the strips, or `None` when nothing will do:
/// [`pick_plot`] over [`strip_candidates`].
///
/// `sites` must be [`strip_sites`] of the same block, parcels and rectangle. A pure function
/// of them and the request. The caller builds the picked polygon (a group's is its union) and
/// cuts the block again under section 9.1.
///
/// The cost is that of [`parcels_that_fit`] plus `O(g)` for `g` groups.
pub fn pick_strip_plot(
    block: &Block,
    parcels: &[Parcel],
    sites: &StripSites,
    request: &PlotRequest,
) -> Option<StripPlot> {
    let mut list = Vec::new();
    strip_candidates(block, parcels, sites, request, &mut list);
    pick_plot(request, list.iter().map(|c| c.0)).map(|at| list[at].1)
}

/// What the picking rule weighs on a cut of the strips, in its order: the free parcels in which
/// the wanted rectangle fits ([`parcels_that_fit`]), in list order, followed by every valid
/// group of `sites`, each with its area and its [`plot_key`]. `out` is cleared first. The one
/// list [`pick_strip_plot`] and a block's order of plots (round NP2) pick from.
///
/// `sites` must be [`strip_sites`] of the same block, parcels and rectangle. The cost of
/// [`parcels_that_fit`] plus `O(g)` for `g` groups.
pub fn strip_candidates(
    block: &Block,
    parcels: &[Parcel],
    sites: &StripSites,
    request: &PlotRequest,
    out: &mut Vec<(Candidate, StripPlot)>,
) {
    debug_assert_eq!(
        (sites.rect_width, sites.rect_depth),
        (request.rect_width, request.rect_depth)
    );
    out.clear();
    let mut fitting = Vec::new();
    parcels_that_fit(
        block,
        parcels,
        request.rect_width,
        request.rect_depth,
        &mut fitting,
    );
    out.extend(fitting.iter().map(|&i| {
        let p = &parcels[i as usize];
        let candidate = Candidate {
            twice_area: twice_area(&p.polygon),
            key: plot_key(block, p.anchor, p.front_start, p.front_end),
        };
        (candidate, StripPlot::Parcel(i))
    }));
    out.extend(sites.groups.iter().enumerate().map(|(g, group)| {
        let candidate = Candidate {
            twice_area: twice_area(&group.polygon),
            key: plot_key(
                block,
                parcels[group.parcels[0] as usize].anchor,
                group.front_start,
                group.front_end,
            ),
        };
        (candidate, StripPlot::Group(g as u32))
    }));
}
