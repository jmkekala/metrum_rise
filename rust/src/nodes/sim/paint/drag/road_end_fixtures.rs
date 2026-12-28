// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `road_end_tests` that other test modules use too.

use crate::nodes::sim::core::SimCore;
use crate::simulation::parcels::types::Point;

pub(super) fn mm(x: f64, z: f64) -> Point {
    [(x * 1000.0).round() as i64, (z * 1000.0).round() as i64]
}

/// A lone street's centreline: straight, an arc of radius `r` (the middle at the origin), or two
/// legs of 90 m with a 45 degree bend. Places along it are metres from its start.
#[derive(Clone, Copy)]
pub(super) enum Lone {
    /// A straight street of the length.
    Straight(f64),
    /// An arc of the radius and length, curving toward the negative z.
    Arc(f64, f64),
    /// Two legs of 90 m, the second turned 45 degrees.
    Bend,
}

impl Lone {
    /// The streets the tests run: both sides of each, in both drag directions.
    pub(super) const ALL: [Lone; 7] = [
        Lone::Straight(180.0),
        Lone::Straight(400.0),
        Lone::Arc(60.0, 180.0),
        Lone::Arc(80.0, 180.0),
        Lone::Arc(200.0, 180.0),
        Lone::Arc(30.0, 30.0 * std::f64::consts::FRAC_PI_2),
        Lone::Bend,
    ];

    /// The street's length, metres.
    pub(super) fn len(self) -> f64 {
        match self {
            Lone::Straight(len) | Lone::Arc(_, len) => len,
            Lone::Bend => 180.0,
        }
    }

    // The centreline point at place `s` and its left normal.
    pub(super) fn at(self, s: f64) -> ([f64; 2], [f64; 2]) {
        match self {
            Lone::Straight(len) => ([s - len / 2.0, 0.0], [0.0, 1.0]),
            Lone::Arc(r, len) => {
                let a = (s - len / 2.0) / r;
                ([r * a.sin(), r * (a.cos() - 1.0)], [a.sin(), a.cos()])
            }
            Lone::Bend if s <= 90.0 => ([s - 90.0, 0.0], [0.0, 1.0]),
            Lone::Bend => {
                let d = std::f64::consts::FRAC_1_SQRT_2;
                ([(s - 90.0) * d, (s - 90.0) * d], [-d, d])
            }
        }
    }

    /// The pointer at place `s`, `off` metres off the centreline (positive on the left, the
    /// outer side of an arc), world millimetres.
    pub(super) fn pointer(self, s: f64, off: f64) -> Point {
        let (p, n) = self.at(s);
        mm(p[0] + n[0] * off, p[1] + n[1] * off)
    }

    // The signed offset of `p` from the centreline (positive on the left), by the nearest of
    // the centreline's points a quarter metre apart.
    pub(super) fn offset(self, p: Point) -> f64 {
        let (x, z) = (p[0] as f64 / 1000.0, p[1] as f64 / 1000.0);
        let steps = (self.len() * 4.0) as usize;
        (0..=steps)
            .map(|i| {
                let (c, n) = self.at(self.len() * i as f64 / steps as f64);
                let d = [x - c[0], z - c[1]];
                (d[0].hypot(d[1]), d[0] * n[0] + d[1] * n[1])
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map_or(0.0, |(_, off)| off)
    }

    /// A core with the street alone on a blank world, its curb read.
    pub(super) fn world(self) -> SimCore {
        use crate::nodes::sim::core::street_scene::{add_street, blank_world};
        let mut core = blank_world(|_| {});
        crate::simulation::buildings::allocator::placement::parcel_slot::fixtures::install_stock(&mut core);
        let n = (self.len() / 15.0).ceil() as usize;
        let points: Vec<godot::prelude::Vector2> = (0..=n)
            .map(|i| {
                let (p, _) = self.at(self.len() * i as f64 / n as f64);
                godot::prelude::Vector2::new(p[0] as f32, p[1] as f32)
            })
            .collect();
        add_street(&mut core, &points).expect("the street");
        core.adopt_book_and_seal_take();
        core.finalize_network_render_products();
        core
    }
}

// The open side of the street's curb read from the edge nearest `at`, and that edge's index.
pub(super) fn side_at(core: &SimCore, at: Point) -> (crate::simulation::parcels::blocks::OpenSide, usize) {
    let reach = crate::simulation::parcels::blocks::APRON_DEPTH_MM;
    let store = core.parcels.store();
    let (street, _) = store
        .open_street_near(at, reach, &mut Vec::new())
        .expect("the curb");
    let side = store.open_side(street).expect("its side");
    let k = side.streets.iter().position(|&s| s == street).expect("edge");
    (side, k)
}
