// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `corner_cut::tests` that other test modules use too.

use crate::simulation::parcels::geom::{cross, dot, sub};
use crate::simulation::parcels::types::{BlockInput, EdgeKind, NO_SIDE, Point, StreetSide};

pub(in crate::simulation::parcels) const S: bool = true;

// A wrap of land as the design's fixture: the street starts at (0, 0) m
// heading +x, legs `(length in m, street)` joined by right turns in degrees (0: none), each
// rounded at 5 m radius in samples of at most 5 degrees; the land lies on the left, 70 m deep.
// With `back_street` the back edges are a street side of their own. Returns the block maker's
// writing and the roundings the block maker marks (first and last vertex of each rounding of a
// turn of more than 45 degrees by the integer test of rule 1: `cross(a, b) < 0` and not
// `dot > 0` with `-cross <= dot`).
pub(in crate::simulation::parcels) fn wrap(
    legs: &[(f64, bool)],
    turns: &[f64],
    back_street: bool,
) -> (BlockInput, Vec<[Point; 2]>) {
    let (r, deep) = (5.0f64, 70.0f64);
    let mut chain: Vec<([f64; 2], bool)> = Vec::new();
    let mut back: Vec<[f64; 2]> = Vec::new();
    let mut arcs: Vec<(usize, usize)> = Vec::new();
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
            arcs.push((chain.len(), chain.len() + steps));
            for k in 0..steps {
                let a = h + turn * k as f64 / steps as f64;
                chain.push(([c[0] + r * left(a)[0], c[1] + r * left(a)[1]], street));
                back.push([
                    c[0] + (r + deep) * left(a)[0],
                    c[1] + (r + deep) * left(a)[1],
                ]);
            }
            h += turn;
            p = [c[0] + r * left(h)[0], c[1] + r * left(h)[1]];
        }
    }
    chain.push((p, false));
    back.push([p[0] + deep * left(h)[0], p[1] + deep * left(h)[1]]);
    let mm = |q: [f64; 2]| {
        [
            (q[0] * 1000.0).round() as i64,
            (q[1] * 1000.0).round() as i64,
        ]
    };
    let mut input = BlockInput {
        key: 0x80C0,
        sides: vec![StreetSide {
            start_key: 11,
            end_key: 12,
            dead_end: false,
            rim: None,
        }],
        ..BlockInput::default()
    };
    for &(q, street) in &chain {
        input.outline.push(mm(q));
        input.edge_kind.push(if street {
            EdgeKind::Street
        } else {
            EdgeKind::Land
        });
        input.edge_side.push(if street { 0 } else { NO_SIDE });
    }
    let b = back.len();
    for (i, &q) in back.iter().rev().enumerate() {
        let street = back_street && i + 1 < b;
        input.outline.push(mm(q));
        input.edge_kind.push(if street {
            EdgeKind::Street
        } else {
            EdgeKind::Land
        });
        input.edge_side.push(if street { 1 } else { NO_SIDE });
    }
    if back_street {
        input.sides.push(StreetSide {
            start_key: 21,
            end_key: 22,
            dead_end: false,
            rim: None,
        });
    }
    let o = &input.outline;
    let marked = (arcs.iter())
        .filter(|&&(f, l)| {
            let (a, c) = (sub(o[f], o[f - 1]), sub(o[l + 1], o[l]));
            let (x, d) = (cross(a, c), dot(a, c));
            x < 0 && !(d > 0 && -x <= d)
        })
        .map(|&(f, l)| [o[f], o[l]])
        .collect();
    (input, marked)
}

// Quarter turns (exact) of a point, counter-clockwise.
pub(super) fn turn(q: Point, quarters: u32) -> Point {
    (0..quarters % 4).fold(q, |p, _| [-p[1], p[0]])
}
