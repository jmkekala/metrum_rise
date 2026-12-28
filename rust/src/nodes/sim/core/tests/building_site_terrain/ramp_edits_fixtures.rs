// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `ramp_edits` that other test modules use too.

use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::core::tests::building_site_terrain::ramps_fixtures::{
    at_s, frame_rulings,
};
use godot::prelude::Vector2;

const GL0_M: f64 = 0.5;

// The drawn ground's worst departure from the ramp's own profile (an eased setback ramp's
// `eased_fraction`, a straight ramp's line; `BUILD-05`, `TERRAIN-95`) on the 0.125 m grid of
// each ramp, by lattice cell: `inner` where every corner of the sample's `GL0` cell lies in the
// ramp (`inner_eased` the eased ramps' part of it), `edge` where every corner is held and one
// lies on the pad only (the cell holds the crease along the pad's edge), with the ramp's grade
// at that worst sample; the ramps' steepest grade; and `slant`, the steepest slant of a pad's
// edge under a ramp against the street's line, as a tangent (the pad's depth against the
// position across between two rulings at least 5 cm apart).
#[derive(Debug, Default)]
pub(super) struct PadEdge {
    pub(super) inner: f64,
    pub(super) inner_eased: f64,
    pub(super) slant: f64,
    pub(super) inner_samples: usize,
    pub(super) edge: f64,
    pub(super) edge_grade: f64,
    pub(super) edge_samples: usize,
    pub(super) steepest: f64,
}

pub(super) fn pad_edge(core: &SimCore, houses: &[usize]) -> PadEdge {
    use crate::simulation::terrain::graded::eased_fraction;
    const STEP_M: f64 = 0.125;
    let mut out = PadEdge::default();
    for &house in houses {
        let site = &core.allocator.building_sites[house];
        let pad = f64::from(site.support_height_m);
        for ramp in site.ramps.iter() {
            let eased = ramp.eased;
            let (frame, origin, rulings) = frame_rulings(ramp);
            for pair in rulings.windows(2) {
                let across = pair[1][0] - pair[0][0];
                if across >= 0.05 {
                    out.slant = out.slant.max(((pair[1][1] - pair[0][1]) / across).abs());
                }
            }
            let world = |s: f64, t: f64| {
                [
                    origin[0] + s * frame[2] + t * frame[0],
                    origin[1] + s * frame[3] + t * frame[1],
                ]
            };
            let local = |p: [f64; 2]| {
                let (dx, dz) = (p[0] - origin[0], p[1] - origin[1]);
                [dx * frame[2] + dz * frame[3], dx * frame[0] + dz * frame[1]]
            };
            // The ramp's own profile at `(s, t)` in its frame, where the ramp holds it.
            let line = |s: f64, t: f64| {
                let [p, r, h] = at_s(&rulings, s)?;
                (t >= p && t <= r).then(|| {
                    let v = if eased {
                        eased_fraction(t - p, r - p)
                    } else if r > p {
                        (t - p) / (r - p)
                    } else {
                        1.0
                    };
                    pad + v * (h - pad)
                })
            };
            // Ground no road and no other site holds.
            let free = |q: [f64; 2]| {
                let p = Vector2::new(q[0] as f32, q[1] as f32);
                core.transit_network.roadbed.exposed_height_at(p.x, p.y).is_none()
                    && !core.allocator.any_site_hold_at_where(p, |other| other != house)
            };
            let in_ramp = |q: [f64; 2]| {
                let [qs, qt] = local(q);
                free(q) && line(qs, qt).is_some()
            };
            let on_pad =
                |q: [f64; 2]| free(q) && site.contains_point(Vector2::new(q[0] as f32, q[1] as f32));
            let (first, last) = (rulings[0][0], rulings[rulings.len() - 1][0]);
            let mut s = first;
            while s <= last + 1e-9 {
                let s_at = s.min(last);
                let [p, r, h] = at_s(&rulings, s_at).expect("between the rulings");
                let grade = if r > p { ((h - pad) / (r - p)).abs() } else { 0.0 };
                out.steepest = out.steepest.max(grade);
                let mut t = p;
                while t < r {
                    let [x, z] = world(s_at, t);
                    let drawn = core
                        .with_graded_surface(|q, scratch| q.ground_height_at(x, z, scratch));
                    let departure = (drawn - line(s_at, t).expect("in the ramp")).abs();
                    let (i, j) = ((x / GL0_M).floor(), (z / GL0_M).floor());
                    let corners = [[i, j], [i + 1.0, j], [i, j + 1.0], [i + 1.0, j + 1.0]]
                        .map(|[a, b]| [a * GL0_M, b * GL0_M]);
                    if corners.iter().all(|&c| in_ramp(c)) {
                        out.inner = out.inner.max(departure);
                        if eased {
                            out.inner_eased = out.inner_eased.max(departure);
                        }
                        out.inner_samples += 1;
                    } else if corners.iter().all(|&c| in_ramp(c) || on_pad(c)) {
                        if departure > out.edge {
                            (out.edge, out.edge_grade) = (departure, grade);
                        }
                        out.edge_samples += 1;
                    }
                    t += STEP_M;
                }
                s += STEP_M;
            }
        }
    }
    out
}
