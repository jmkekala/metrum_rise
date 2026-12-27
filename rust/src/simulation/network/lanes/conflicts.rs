// SPDX-License-Identifier: GPL-3.0-or-later

//! Swept widths in the horizontal plane. Built and retired with vehicle turns.

use super::{Lane, LaneSystem};
use crate::simulation::network::graph::RegionGraph;
use godot::prelude::{Vector2, Vector3};
use std::cmp::Ordering;

/// Distances measured forward along each of two overlapping ribbons.
#[derive(Clone, Copy)]
pub(crate) struct Conflict {
    /// Other connector at this node.
    pub other: usize,
    /// First and last shared stations on this turn.
    pub here: [f32; 2],
    /// First and last shared stations on the other turn.
    pub there: [f32; 2],
    /// Greater gives this approach precedence.
    pub priority: Ordering,
}

/// A connector and the approaches that can cut across it.
pub(crate) struct Movement {
    /// Lane at the approach end of this connector.
    pub from: usize,
    /// Only movements with intersecting swept widths.
    pub conflicts: Vec<Conflict>,
    /// The other turns out of the same lane, each with the station on it up to which the two
    /// share their way: a body whose rear is short of it there stands on this turn too.
    pub partings: Vec<(usize, f32)>,
    /// Stations on pedestrian crossing lanes cut by this turn.
    pub zebras: Vec<(usize, [f32; 2])>,
}

impl Movement {
    pub(super) fn remap(&mut self, map: impl Fn(usize) -> usize) {
        self.from = map(self.from);
        for (walk, _) in &mut self.zebras {
            *walk = map(*walk);
        }
        for zone in &mut self.conflicts {
            zone.other = map(zone.other);
        }
        for (other, _) in &mut self.partings {
            *other = map(*other);
        }
    }
}

impl LaneSystem {
    /// The lane id indexes a side table so road lanes carry no turn metadata.
    pub(crate) fn movement(&self, id: usize) -> Option<&Movement> {
        self.movements.get(id)?.as_deref()
    }
}

fn flat(p: Vector3) -> Vector2 {
    Vector2::new(p.x, p.z)
}

// Clip the first centre segment to the second segment widened by both half widths.
// Along the second tangent include the first ribbon's projected half width too.
fn clip(a: Vector2, da: Vector2, b: Vector2, db: Vector2) -> Option<[f32; 2]> {
    const HALF: f32 = 1.05;
    let u = da.try_normalized()?;
    let v = db.try_normalized()?;
    let rel = a - b;
    let mut lo = 0_f32;
    let mut hi = 1_f32;
    let along = HALF * u.cross(v).abs();
    let across = HALF * (1. + u.dot(v).abs());
    for (p, step, min, max) in [
        (rel.dot(v), da.dot(v), -along, db.length() + along),
        (rel.cross(v), da.cross(v), -across, across),
    ] {
        if step.abs() < 1e-6 {
            if p < min || p > max {
                return None;
            }
        } else {
            let (s, t) = ((min - p) / step, (max - p) / step);
            lo = lo.max(s.min(t));
            hi = hi.min(s.max(t));
            if lo > hi {
                return None;
            }
        }
    }
    Some([lo, hi])
}

pub(super) fn shared(a: &Lane, b: &Lane) -> Option<([f32; 2], [f32; 2])> {
    let mut here = [f32::INFINITY, 0_f32];
    let mut there = here;
    let extend = |span: &mut [f32; 2], lane: &Lane, i: usize, t: [f32; 2]| {
        let start = lane.cum_dist[i];
        let len = lane.cum_dist[i + 1] - start;
        span[0] = span[0].min(start + len * t[0]);
        span[1] = span[1].max(start + len * t[1]);
    };
    for (i, p) in a.geometry.windows(2).enumerate() {
        let (x, dx) = (flat(p[0]), flat(p[1] - p[0]));
        for (j, q) in b.geometry.windows(2).enumerate() {
            let (y, dy) = (flat(q[0]), flat(q[1] - q[0]));
            if let Some(s) = clip(x, dx, y, dy)
                && let Some(t) = clip(y, dy, x, dx)
            {
                extend(&mut here, a, i, s);
                extend(&mut there, b, j, t);
            }
        }
    }
    here[0].is_finite().then_some((here, there))
}

fn priority(a: &Lane, b: &Lane, graph: &RegionGraph) -> Ordering {
    let class = |l: &Lane| {
        let e = graph.edge(l.edge_id);
        u16::from(e.fwd_lanes) + u16::from(e.bkw_lanes)
    };
    class(a).cmp(&class(b))
}

pub(super) fn build(
    lanes: &[Lane], graph: &RegionGraph, turns: &mut Vec<Option<Box<Movement>>>,
    pairs: &[(usize, usize)],
) {
    turns.resize_with(lanes.len(), || None);
    for &(id, from) in pairs {
        turns[id] = Some(Box::new(Movement {
            from, conflicts: Vec::new(), partings: Vec::new(), zebras: Vec::new(),
        }));
    }
    let heading = |l: &Lane, end: bool| {
        let i = if end { l.geometry.len() - 2 } else { 0 };
        flat(l.geometry[i + 1] - l.geometry[i]).try_normalized().unwrap_or_default()
    };
    for (i, &(a, left)) in pairs.iter().enumerate() {
        for &(b, right) in &pairs[..i] {
            let Some((here, there)) = shared(&lanes[a], &lanes[b]) else { continue };
            if left == right {
                turns[a].as_mut().unwrap().partings.push((b, there[1]));
                turns[b].as_mut().unwrap().partings.push((a, here[1]));
                continue;
            }
            let u = heading(&lanes[left], true);
            let v = heading(&lanes[right], true);
            let straight = |id: usize, dir: Vector2| {
                dir.dot(heading(&lanes[lanes[id].next_lanes[0]], false)) >= std::f32::consts::FRAC_1_SQRT_2
            };
            let priority = priority(&lanes[left], &lanes[right], graph).then_with(|| {
                if u.dot(v) <= -std::f32::consts::FRAC_1_SQRT_2 {
                    straight(a, u).cmp(&straight(b, v))
                } else {
                    u.cross(v).partial_cmp(&0.).unwrap_or(Ordering::Equal)
                }
            });
            turns[a].as_mut().unwrap().conflicts.push(Conflict { other: b, here, there, priority });
            turns[b].as_mut().unwrap().conflicts.push(Conflict {
                other: a, here: there, there: here, priority: priority.reverse(),
            });
        }
    }
}
