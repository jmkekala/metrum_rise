// SPDX-License-Identifier: GPL-3.0-or-later

//! Where a truck and trailer runs straight enough for a narrow strip (`PARK-50`).
//!
//! The way in and the way out are one drive. A point of it is **straight** when the bends within
//! `StraightRun::run_in` before it and `StraightRun::run_out` after it add up to at most
//! `StraightRun::max_bend_deg`; a leg is proven piece by piece, with the narrow strip against
//! walls on its straight pieces and the row's own width elsewhere. The turn between the street and
//! either gate is drawn over the lot's first and last `StraightRun::gate_turn` metres, so it counts
//! as a bend at both ends of each.

use super::super::super::geometry::rectangle;
use super::super::{StraightRun, VehicleProof};
use godot::prelude::Vector2;

// A cut nearer than this to another, or to a leg's end, makes no piece of its own.
const MIN_PIECE_M: f32 = 1e-2;
// Waypoints are authored to 0.1 mm and proven as `f32`: what a bend may measure over its sum.
const BEND_TOLERANCE_RAD: f32 = 1e-3;

/// The whole drive through a dock and what its strips are judged by.
pub(in crate::simulation::parking::validation) struct Drive<'a> {
    run: &'a StraightRun,
    // The bends as (metres from the drive's start, radians), ascending.
    bends: Vec<(f32, f32)>,
    // The passages a train fits through, convex.
    passages: &'a [[Vector2; 4]],
    // Where the way out starts: the way in's length.
    stop: f32,
}

/// One piece of a leg's strip: what must be paved, what must be clear of walls and what must be
/// clear of the other bays.
pub(super) type Strips = [[Vector2; 4]; 3];

impl<'a> Drive<'a> {
    /// The drive in along `route_in` and out along `route_out`, which starts where the way in
    /// ends. O(points).
    pub(super) fn new(
        run: &'a StraightRun,
        route_in: &[Vector2],
        route_out: &[Vector2],
        passages: &'a [[Vector2; 4]],
    ) -> Self {
        let points: Vec<_> = route_in.iter().chain(route_out.iter().skip(1)).copied().collect();
        let gate = std::f32::consts::TAU;
        let mut bends = vec![(0.0, gate), (run.gate_turn, gate)];
        let mut at = 0.0;
        let mut stop = 0.0;
        for (j, leg) in points.windows(2).enumerate() {
            at += leg[0].distance_to(leg[1]);
            if j + 2 == route_in.len() {
                stop = at;
            }
            if let Some(&next) = points.get(j + 2) {
                let (a, b) = (leg[1] - leg[0], next - leg[1]);
                bends.push((at, a.cross(b).atan2(a.dot(b)).abs()));
            }
        }
        bends.extend([(at - run.gate_turn, gate), (at, gate)]);
        Self { run, bends, passages, stop }
    }

    /// The metres from the drive's start at which its way out starts. O(1).
    pub(super) fn stop(&self) -> f32 {
        self.stop
    }

    // Whether the point `at` metres along the drive is straight. O(points).
    fn straight(&self, at: f32) -> bool {
        self.slight(at - self.run.run_in, at + self.run.run_out)
    }

    // Whether the bends between `from` and `to` metres along the drive add up to at most the
    // straight run's. O(points).
    fn slight(&self, from: f32, to: f32) -> bool {
        let sum: f32 = self
            .bends
            .iter()
            .filter(|&&(bend, _)| bend > from && bend < to)
            .map(|&(_, angle)| angle)
            .sum();
        sum <= self.run.max_bend_deg.to_radians() + BEND_TOLERANCE_RAD
    }

    /// The strips of the leg from `a` to `b`, which starts `start` metres along the drive: one a
    /// piece, cut where the leg becomes or stops being straight and where a straight piece enters or
    /// leaves a passage. Walls meet the narrow strip on a straight piece and paving does on one
    /// inside a passage; everything else is the row's width. A strip reaches half the row's length
    /// past the leg's ends, a wide one only where it bends there by more than a straight run may. O(points² +
    /// points × passages).
    pub(super) fn strips(
        &self,
        row: &VehicleProof,
        a: Vector2,
        b: Vector2,
        start: f32,
    ) -> Vec<Strips> {
        let delta = b - a;
        let length = delta.length();
        let along = delta.normalized();
        let inside: Vec<_> = self.passages.iter().filter_map(|p| clip(a, along, length, p)).collect();
        let mut cuts = vec![0.0, length];
        cuts.extend(self.bends.iter().flat_map(|&(at, _)| {
            [at + self.run.run_in - start, at - self.run.run_out - start]
        }));
        cuts.extend(inside.iter().flatten());
        cuts.retain(|cut| (0.0..=length).contains(cut));
        cuts.sort_by(f32::total_cmp);
        // Pieces as (from, to, straight, in a passage), equal neighbours joined.
        let mut pieces: Vec<(f32, f32, bool, bool)> = Vec::new();
        let mut from = 0.0;
        for to in cuts {
            let last = to == length;
            if to - from < MIN_PIECE_M && !(last && pieces.is_empty()) {
                continue;
            }
            let middle = (from + to) * 0.5;
            let straight = self.straight(start + middle);
            let inside = straight && inside.iter().any(|&[p, q]| p <= middle && middle <= q);
            match pieces.last_mut() {
                Some(piece) if (piece.2, piece.3) == (straight, inside) => piece.1 = to,
                _ => pieces.push((from, to, straight, inside)),
            }
            from = to;
        }
        // The last cut may have been too near the end for a piece of its own.
        if let Some(piece) = pieces.last_mut() {
            piece.1 = length;
        }
        let half = row.body_length * 0.5;
        pieces
            .into_iter()
            .map(|(from, to, straight, inside)| {
                let strip = |width: f32, wide: bool| {
                    let reach = |end: f32| {
                        let at = start + end;
                        if wide && self.slight(at - MIN_PIECE_M, at + MIN_PIECE_M) { 0.0 } else { half }
                    };
                    let behind = if from == 0.0 { reach(0.0) } else { 0.0 };
                    let ahead = if to == length { reach(length) } else { 0.0 };
                    let middle = a + along * ((from + to + ahead - behind) * 0.5);
                    rectangle(middle, along, width, to - from + behind + ahead)
                };
                let wide = strip(row.body_width, true);
                let narrow = strip(self.run.strip_width, false);
                [
                    if inside { narrow } else { wide },
                    if straight { narrow } else { wide },
                    wide,
                ]
            })
            .collect()
    }
}

// The part of the segment from `a` along unit `along` for `length` metres that lies in the convex
// `shape`, as metres from `a`. O(1).
fn clip(a: Vector2, along: Vector2, length: f32, shape: &[Vector2; 4]) -> Option<[f32; 2]> {
    let centre = shape.iter().fold(Vector2::ZERO, |sum, &p| sum + p) * 0.25;
    let (mut from, mut to) = (0.0_f32, length);
    for (k, &p) in shape.iter().enumerate() {
        let side = shape[(k + 1) % 4] - p;
        // The side's normal, inward.
        let normal = Vector2::new(-side.y, side.x);
        let normal = normal * (centre - p).dot(normal).signum();
        let (gap, rate) = ((a - p).dot(normal), along.dot(normal));
        if rate.abs() <= 1e-6 * side.length() {
            if gap < 0.0 {
                return None;
            }
        } else if rate > 0.0 {
            from = from.max(-gap / rate);
        } else {
            to = to.min(-gap / rate);
        }
    }
    (to > from).then_some([from, to])
}
