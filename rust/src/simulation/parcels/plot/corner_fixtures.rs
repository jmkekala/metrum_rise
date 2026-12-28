// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `corner_tests` that other test modules use too.

use crate::assets::asset::PlotNeed;
use crate::simulation::parcels::geom::{cross, dot, sub};
use crate::simulation::parcels::place::{Plot, SavedSite};
use crate::simulation::parcels::plot::{STREET_END_REACH_MM, street_end_gap};
use crate::simulation::parcels::plot::recipe::AssetPlots;
use crate::simulation::parcels::rect::{FoundRect, RectScratch};
use crate::simulation::parcels::types::Point;
use rayon::prelude::*;

// The point `[a, b]` of R's layout frame (millimetres) in the block's frame, millimetres: `a`
// runs against the frame's direction from R's high end, `b` into the land (section 18.1).
pub(super) fn block_point(rect: &FoundRect, at: [f64; 2]) -> [f64; 2] {
    let (ux, uy) = (rect.dir[0] as f64, rect.dir[1] as f64);
    let l2 = ux * ux + uy * uy;
    let l = l2.sqrt();
    let t = (rect.along + rect.width) as f64 - at[0] * l;
    let h = rect.across as f64 + at[1] * l;
    [
        rect.anchor[0] as f64 + (t * ux - h * uy) / l2,
        rect.anchor[1] as f64 + (t * uy + h * ux) / l2,
    ]
}

// The distance from `p` to the segment `a b`, millimetres.
pub(super) fn to_segment(p: [f64; 2], a: Point, b: Point) -> f64 {
    let (a, b) = ([a[0] as f64, a[1] as f64], [b[0] as f64, b[1] as f64]);
    let d = [b[0] - a[0], b[1] - a[1]];
    let q = [p[0] - a[0], p[1] - a[1]];
    let l2 = d[0] * d[0] + d[1] * d[1];
    let s = if l2 > 0.0 {
        ((q[0] * d[0] + q[1] * d[1]) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (q[0] - d[0] * s).hypot(q[1] - d[1] * s)
}

// Whether the rectangle `saved` stands on a frame the round P13u rule gives on the plot
// `polygon` (world millimetres): the frame's anchor is a vertex of it, and its direction is
// either the edge from it or the chord from it to a later vertex over edges none of which turns
// against the chord (`rect_fit_room`'s test).
pub(super) fn frame_on_one_street(polygon: &[Point], saved: &SavedSite) -> bool {
    let n = polygon.len();
    let anchor = [
        saved.anchor[0] + saved.block_origin[0],
        saved.anchor[1] + saved.block_origin[1],
    ];
    let Some(k) = polygon.iter().position(|&p| p == anchor) else {
        return false;
    };
    let Some(len) = (1..n).find(|&len| sub(polygon[(k + len) % n], anchor) == saved.dir) else {
        return false;
    };
    len == 1 || !crate::simulation::parcels::rect::run_turns(polygon, k, len, saved.dir)
}

/// One list's counts of the sweep (round P13u, bars P13u-2): generated plots found, those on a
/// corner parcel (some frontage edge turns against the longest one by section 20.2's rule 1),
/// those whose frame is the chord of a run that turns (the tilted plot of the user's save:
/// `frame_on_one_street` false), those whose frame is not along a frontage edge of 5 m or more
/// within 26.57 degrees (`dot > 0`, `2 |cross| <= dot`), the frames on a run with no edge of
/// 5 m (a curved street sampled in short chords), and the
/// Driveways and setback street ends further than [`STREET_END_REACH_MM`] from the street edge,
/// with the farthest of each, millimetres.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Sweep {
    pub(crate) plots: u64,
    pub(crate) corner: u64,
    pub(crate) turning_chord: u64,
    pub(crate) not_along: u64,
    pub(crate) corner_not_along: u64,
    pub(crate) no_long_edge: u64,
    pub(crate) driveway_over: u64,
    pub(crate) street_end_over: u64,
    pub(crate) worst_driveway: i64,
    pub(crate) worst_street_end: i64,
}

impl Sweep {
    pub(crate) fn add(self, o: Sweep) -> Sweep {
        Sweep {
            plots: self.plots + o.plots,
            corner: self.corner + o.corner,
            turning_chord: self.turning_chord + o.turning_chord,
            not_along: self.not_along + o.not_along,
            corner_not_along: self.corner_not_along + o.corner_not_along,
            no_long_edge: self.no_long_edge + o.no_long_edge,
            driveway_over: self.driveway_over + o.driveway_over,
            street_end_over: self.street_end_over + o.street_end_over,
            worst_driveway: self.worst_driveway.max(o.worst_driveway),
            worst_street_end: self.worst_street_end.max(o.worst_street_end),
        }
    }
}

// The asset-local point `[x, z]` (metres) of `need`'s layout, in the block's frame, millimetres.
fn local_to_block(rect: &FoundRect, need: &PlotNeed, p: [f32; 2]) -> [f64; 2] {
    let [fx, fz] = need.front.map(f64::from);
    let [x, z] = p.map(|c| f64::from(c) * 1000.0);
    let a = x * fz - z * fx + need.origin[0] as f64;
    let b = -x * fx - z * fz + need.origin[1] as f64;
    block_point(rect, [a, b])
}

/// The sweep's measure of `plots` on `plot` (its first rung, as growth's legality test finds
/// it), added to `out`; nothing when the recipe does not take the plot.
pub(crate) fn sweep_plot(
    plot: &Plot<'_>,
    plots: &AssetPlots,
    streets: &crate::simulation::parcels::types::BlockInput,
    key: u64,
    scratch: &mut RectScratch,
    out: &mut Sweep,
) {
    use crate::assets::AnchorType;
    use crate::simulation::parcels::geom::len2;
    let Some(on) = plots.plot_on(plot, streets, key, 0, scratch) else {
        return;
    };
    let (Some(site), Some(need)) = (plots.site(on.choice), plots.layout_need(on.choice)) else {
        return;
    };
    let rect = on.placed.rect;
    let (n, u) = (plot.polygon.len(), rect.dir);
    let edge = |i: usize| sub(plot.polygon[(i + 1) % n], plot.polygon[i]);
    let front: Vec<usize> = (0..n).filter(|&i| plot.front[i]).collect();
    let longest = front.iter().copied().max_by_key(|&i| len2(edge(i)));
    let corner = longest.is_some_and(|l| {
        front.iter().any(|&i| {
            let (k, c) = (dot(edge(l), edge(i)), cross(edge(l), edge(i)));
            k <= 0 || c.abs() > k
        })
    });
    let long = |i: &&usize| len2(edge(**i)) >= 25_000_000;
    let along = front.iter().filter(long).any(|&i| {
        let (k, c) = (dot(u, edge(i)), cross(u, edge(i)));
        k > 0 && 2 * c.abs() <= k
    });
    let gap = |p: [f64; 2]| -> i64 {
        (front.iter())
            .map(|&i| to_segment(p, plot.polygon[i], plot.polygon[(i + 1) % n]).ceil() as i64)
            .min()
            .unwrap_or(i64::MAX)
    };
    let driveway = (site.anchors.iter())
        .filter(|anchor| anchor.anchor_type == AnchorType::Driveway)
        .map(|anchor| {
            gap(local_to_block(
                &rect,
                &need,
                [anchor.position[0], anchor.position[2]],
            ))
        })
        .max()
        .unwrap_or(0);
    let street_end = street_end_gap(plot, &rect, &need, site);
    out.plots += 1;
    out.corner += u64::from(corner);
    let frame = SavedSite {
        block_origin: [0, 0],
        anchor: rect.anchor,
        dir: u,
        along: 0,
        across: 0,
    };
    out.turning_chord += u64::from(!frame_on_one_street(plot.polygon, &frame));
    out.not_along += u64::from(!along);
    out.corner_not_along += u64::from(corner && !along);
    out.no_long_edge += u64::from(!front.iter().any(|i| long(&i)));
    out.driveway_over += u64::from(driveway > STREET_END_REACH_MM);
    out.street_end_over += u64::from(street_end > STREET_END_REACH_MM);
    out.worst_driveway = out.worst_driveway.max(driveway);
    out.worst_street_end = out.worst_street_end.max(street_end);
}
