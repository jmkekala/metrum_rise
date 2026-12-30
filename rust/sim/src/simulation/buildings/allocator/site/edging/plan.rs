// SPDX-License-Identifier: GPL-3.0-or-later

//! Where a site's edges run (`RENDER-83`, `RENDER-108`): the bare sides of its drawn paving, with
//! the gaps of its Driveways and its entrance walk, joined into lines that go on round every arc
//! and cut into the straight stretches the rows are laid by.

use super::super::outline::{ALONG_SINE, OutlineRing};
use super::{
    CORNER_EPS_M, DRIVEWAY_EPS_M, ENTRANCE_GAP_HALF_M, EdgeEnd, EdgeSite, EdgeStretch,
    MAX_MITRE_WIDTHS, MERGE_GAP_M, MIN_STRETCH_M, TAPER_M, edge_width,
};
use crate::assets::{SiteSurfaceEdge, SiteSurfaceMaterial};
use crate::simulation::network::roadbed::CURB_STEP_HEIGHT_M;
use crate::simulation::terrain::graded::bare_sides;
use glam::DVec2;
use godot::prelude::Vector2;
use std::cmp::Ordering;

// A stretch of a curve turns by at most this, radians, and its middle lies at most this far from
// the arc its ends lie on, metres: 2 mm less what `f32` ends round it by.
const CURVE_STEP_RAD: f64 = 12.0 * std::f64::consts::PI / 180.0;
const CURVE_SAG_M: f64 = 0.0019;
// Two sides whose directions differ by less than this where they meet are one line, radians: an
// arc is tangent to its neighbours to float rounding.
const SMOOTH_RAD: f64 = 0.035;
// Parts of a side shorter than this are none, metres.
const LEAST_PART_M: f64 = 1.0e-3;

// A side that takes an edge, the paving on its left: a straight one or an arc of a signed radius,
// as [`OutlineRing::radii`] has it.
#[derive(Clone, Copy)]
struct Side {
    kind: SiteSurfaceEdge,
    a: DVec2,
    b: DVec2,
    radius: f64,
}

impl Side {
    fn chord(&self) -> DVec2 {
        self.b - self.a
    }

    fn length(&self) -> f64 {
        let (chord, r) = (self.chord().length(), self.radius.abs());
        if r == 0.0 { chord } else { 2.0 * r * (chord / (2.0 * r)).min(1.0).asin() }
    }

    fn centre(&self) -> DVec2 {
        let half = self.chord().length() * 0.5;
        let rise = (self.radius * self.radius - half * half).max(0.0).sqrt();
        let left = self.chord().normalize_or_zero().perp();
        (self.a + self.b) * 0.5 + left * rise * self.radius.signum()
    }

    // The point `s` metres along it and the unit direction there.
    fn at(&self, s: f64) -> (DVec2, DVec2) {
        if self.radius == 0.0 {
            let along = self.chord().normalize_or_zero();
            return (self.a + along * s, along);
        }
        let centre = self.centre();
        let spoke = DVec2::from_angle(s / self.radius).rotate(self.a - centre);
        (centre + spoke, spoke.perp() / self.radius)
    }

    // Pushes the metres along it where it crosses the line of the points `p` with
    // `normal.dot(p) == offset`, a straight one's up to a corner's tolerance past its ends. O(1).
    fn crossings(&self, normal: DVec2, offset: f64, out: &mut Vec<f64>) {
        let length = self.length();
        if self.radius == 0.0 {
            let rate = normal.dot(self.chord()) / length;
            let s = (offset - normal.dot(self.a)) / rate;
            let slack = f64::from(CORNER_EPS_M);
            if rate.abs() > 1.0e-9 && (-slack..=length + slack).contains(&s) {
                out.push(s);
            }
            return;
        }
        // The spoke at the angle t from the first one: u cos t + w sin t along the normal.
        let centre = self.centre();
        let spoke = self.a - centre;
        let (u, w) = (normal.dot(spoke), normal.dot(spoke.perp()));
        let share = (offset - normal.dot(centre)) / u.hypot(w);
        if share.abs() > 1.0 {
            return;
        }
        for t in [1.0, -1.0].map(|way| w.atan2(u) + way * share.acos()) {
            let s = (t * self.radius.signum()).rem_euclid(std::f64::consts::TAU) * self.radius.abs();
            if s <= length {
                out.push(s);
            }
        }
    }
}

fn dvec2(p: Vector2) -> DVec2 {
    DVec2::new(f64::from(p.x), f64::from(p.y))
}

/// Lays the edges of `site` along the bare sides of its drawn `rings`, whose fringe is not read:
/// first the sides, the gaps, the ends and the corners, then the stretches. The same, in the same order, for
/// any order of the site's surfaces and neighbours. O(E^2 + E x D + P) for E bare sides, D
/// Driveways and P stretches.
pub(in super::super) fn lay(site: &EdgeSite<'_>, rings: &[OutlineRing]) -> Vec<EdgeStretch> {
    let kind = |surface: usize| site.kinds.get(surface).copied().unwrap_or(SiteSurfaceEdge::None);
    let material = |surface: usize| -> SiteSurfaceMaterial { site.surfaces[surface].material };
    let sides = bare_sides(rings, material).into_iter().map(|side| Side {
        kind: kind(side.surface),
        a: side.a.into(),
        b: side.b.into(),
        radius: side.radius,
    });
    let mut line = Line::of(merged(sides.filter(|side| side.kind != SiteSurfaceEdge::None)));
    for i in 0..line.sides.len() {
        if line.sides[i].kind == SiteSurfaceEdge::Kerb {
            line.open_driveways(i, site.driveways);
            if let Some(walk) = site.entrance_walk {
                line.open_entrance(i, walk);
            }
        }
    }
    let mut chains = line.chains();
    let corners = corners(&mut chains);
    let mut out = Vec::new();
    let tips: Vec<[Tip; 2]> = chains.iter().map(|chain| chain.stretches(&mut out)).collect();
    for [i, j] in corners {
        let (a, b) = (tips[i][1], tips[j][0]);
        let [mitre_a, mitre_b] = mitre(&a, &b, f64::from(edge_width(out[a.stretch].kind)));
        out[a.stretch].ends[1] = EdgeEnd::Corner { mitre_m: mitre_a as f32 };
        out[b.stretch].ends[0] = EdgeEnd::Corner { mitre_m: mitre_b as f32 };
    }
    out.sort_by(|a, b| {
        let place = |s: &EdgeStretch| [s.from[0], s.from[1], s.to[0], s.to[1]];
        (a.kind as u8).cmp(&(b.kind as u8)).then_with(|| in_order(place(a), place(b)))
    });
    out
}

// Two places by their numbers in turn.
fn in_order<T: PartialOrd>(p: [T; 4], q: [T; 4]) -> Ordering {
    p.partial_cmp(&q).unwrap_or(Ordering::Equal)
}

// The sides in order of place, straight ones of one kind that lie on one line with the paving on
// one side and overlap or touch (two surfaces') made one. O(E^2).
fn merged(sides: impl Iterator<Item = Side>) -> Vec<Side> {
    let mut sides: Vec<Side> = sides.collect();
    let place = |s: &Side| [s.a.x, s.a.y, s.b.x, s.b.y];
    sides.sort_by(|p, q| in_order(place(p), place(q)));
    let gap = f64::from(MERGE_GAP_M);
    let mut i = 0;
    while i < sides.len() {
        let Side { kind, a, b, radius } = sides[i];
        let along = (b - a).normalize_or_zero();
        let length = a.distance(b);
        let station = |p: DVec2| (p - a).dot(along);
        let joins = |other: &Side| {
            radius == 0.0
                && other.radius == 0.0
                && other.kind == kind
                && other.chord().dot(along) > 0.0
                && along.perp_dot(other.chord()).abs() <= SMOOTH_RAD * other.length()
                && [other.a, other.b].iter().all(|p| along.perp_dot(*p - a).abs() <= gap)
                && station(other.a) <= length + gap
                && station(other.b) >= -gap
        };
        let Some(j) = (i + 1..sides.len()).find(|&j| joins(&sides[j])) else {
            i += 1;
            continue;
        };
        let other = sides.remove(j);
        if station(other.a) < 0.0 {
            sides[i].a = other.a;
        }
        if station(other.b) > length {
            sides[i].b = other.b;
        }
    }
    sides
}

// The sides with what goes on into what: over an arc's end the edge runs on, at a sharp corner it
// does not.
struct Line {
    sides: Vec<Side>,
    lengths: Vec<f64>,
    // what goes on from each side's end, and what ends at its start
    next: Vec<Option<usize>>,
    before: Vec<Option<usize>>,
    // the parts of each side that keep their edge, metres along it, sorted and disjoint
    kept: Vec<Vec<(f64, f64)>>,
}

impl Line {
    fn of(mut sides: Vec<Side>) -> Self {
        let n = sides.len();
        let (mut next, mut before) = (vec![None; n], vec![None; n]);
        let directions: Vec<[DVec2; 2]> =
            sides.iter().map(|side| [side.at(0.0).1, side.at(side.length()).1]).collect();
        for i in 0..n {
            let on = |&j: &usize| {
                let (p, q) = (&sides[i], &sides[j]);
                p.kind == q.kind
                    && (p.radius != 0.0 || q.radius != 0.0)
                    && p.b.distance(q.a) <= f64::from(CORNER_EPS_M)
                    && directions[i][1].angle_to(directions[j][0]).abs() < SMOOTH_RAD
            };
            next[i] = (0..n).filter(|&j| j != i && before[j].is_none()).find(on);
            let Some(j) = next[i] else { continue };
            before[j] = Some(i);
            // An arc's own end is the joint, the bits of both.
            if sides[i].radius != 0.0 {
                sides[j].a = sides[i].b;
            } else {
                sides[i].b = sides[j].a;
            }
        }
        let lengths: Vec<f64> = sides.iter().map(Side::length).collect();
        let kept = lengths.iter().map(|&length| vec![(0.0, length)]).collect();
        Self { sides, lengths, next, before, kept }
    }

    // Leaves out what of side `i` lies in a Driveway's rectangle: a car never drives through a
    // kerb. An arc whose end lies in one goes whole, so a drive that is all Driveway opens to the
    // street without a kerb on its flares. O(Driveways).
    fn open_driveways(&mut self, i: usize, driveways: &[[Vector2; 4]]) {
        let (side, length) = (self.sides[i], self.lengths[i]);
        let mut cuts = Vec::new();
        for driveway in driveways {
            let corners = driveway.map(dvec2);
            let centre = corners.iter().sum::<DVec2>() * 0.25;
            // Each side's line moved out by a centimetre: its outward normal and offset.
            let lines = [0, 1, 2, 3].map(|k| {
                let along = (corners[(k + 1) % 4] - corners[k]).normalize_or_zero();
                let out = along.perp() * -along.perp_dot(centre - corners[k]).signum();
                (out, out.dot(corners[k]) + f64::from(DRIVEWAY_EPS_M))
            });
            let inside = |s: f64| {
                let p = side.at(s).0;
                lines.iter().all(|(normal, offset)| normal.dot(p) <= *offset)
            };
            if side.radius != 0.0 && (inside(0.0) || inside(length)) {
                self.kept[i].clear();
                return;
            }
            cuts.clear();
            cuts.extend([0.0, length]);
            for (normal, offset) in lines {
                side.crossings(normal, offset, &mut cuts);
            }
            cuts.sort_unstable_by(f64::total_cmp);
            for part in cuts.windows(2) {
                if inside((part[0] + part[1]) * 0.5) {
                    subtract(&mut self.kept[i], (part[0], part[1]));
                }
            }
        }
    }

    // Leaves `ENTRANCE_GAP_HALF_M` open to either side of where the entrance walk crosses side
    // `i`, round the arcs beside it too. The walk and a straight side count as a corner's tolerance
    // longer, as the outline takes them. O(sides within the gap).
    fn open_entrance(&mut self, i: usize, walk: [Vector2; 2]) {
        let [door, front] = walk.map(dvec2);
        let along = (front - door).normalize_or_zero();
        let side = self.sides[i];
        if side.radius == 0.0
            && side.chord().normalize_or_zero().perp_dot(along).abs() <= ALONG_SINE
        {
            return;
        }
        let mut crossed = Vec::new();
        self.sides[i].crossings(along.perp(), along.perp().dot(door), &mut crossed);
        let (half, slack) = (f64::from(ENTRANCE_GAP_HALF_M), f64::from(CORNER_EPS_M));
        for s in crossed {
            let on_walk = along.dot(self.sides[i].at(s).0 - door);
            if !(-slack..=door.distance(front) + slack).contains(&on_walk) {
                continue;
            }
            subtract(&mut self.kept[i], (s - half, s + half));
            let (mut left, mut at) = (half - (self.lengths[i] - s), self.next[i]);
            while let Some(j) = at.filter(|_| left > 0.0) {
                subtract(&mut self.kept[j], (0.0, left));
                (left, at) = (left - self.lengths[j], self.next[j]);
            }
            let (mut left, mut at) = (half - s, self.before[i]);
            while let Some(j) = at.filter(|_| left > 0.0) {
                subtract(&mut self.kept[j], (self.lengths[j] - left, self.lengths[j]));
                (left, at) = (left - self.lengths[j], self.before[j]);
            }
        }
    }

    // The kept parts in runs that go on over the arcs' ends, those under `MIN_STRETCH_M` left out.
    // O(parts).
    fn chains(&self) -> Vec<Chain> {
        let mut parts: Vec<(Side, f64, f64)> = Vec::new();
        let mut spans = Vec::with_capacity(self.sides.len());
        for (side, kept) in self.sides.iter().zip(&self.kept) {
            let first = parts.len();
            let long = kept.iter().filter(|(from, to)| to - from > LEAST_PART_M);
            parts.extend(long.map(|&(from, to)| (*side, from, to)));
            spans.push(first..parts.len());
        }
        let mut next: Vec<Option<usize>> = vec![None; parts.len()];
        let mut follows = vec![false; parts.len()];
        for (i, span) in spans.iter().enumerate() {
            if let Some(j) = self.next[i]
                && !span.is_empty()
                && !spans[j].is_empty()
                && parts[span.end - 1].2 == self.lengths[i]
                && parts[spans[j].start].1 == 0.0
            {
                next[span.end - 1] = Some(spans[j].start);
                follows[spans[j].start] = true;
            }
        }
        // The runs with a start, then what is left: the closed ones.
        let mut taken = vec![false; parts.len()];
        let mut chains = Vec::new();
        let starts = (0..parts.len()).filter(|&i| !follows[i]).chain(0..parts.len());
        for start in starts {
            if taken[start] {
                continue;
            }
            let closed = follows[start];
            let mut chain = Chain { parts: Vec::new(), closed, free: [!closed; 2] };
            let mut at = Some(start);
            while let Some(i) = at.filter(|&i| !taken[i]) {
                taken[i] = true;
                chain.parts.push(parts[i]);
                at = next[i];
            }
            if chain.length() >= f64::from(MIN_STRETCH_M) {
                chains.push(chain);
            }
        }
        chains
    }
}

// An edge that goes on without a corner: parts of sides, each from and to metres along it.
struct Chain {
    parts: Vec<(Side, f64, f64)>,
    // whether its end runs on into its start
    closed: bool,
    // which of its two ends is free: it meets no other edge there
    free: [bool; 2],
}

// Where two stretches of a chain meet, or it ends: on the outer line, with the unit direction
// into the paving, and how far along the chain.
#[derive(Clone, Copy)]
struct Node {
    at: DVec2,
    inward: DVec2,
    station: f64,
}

// The last stretch at an end of a chain, as [`mitre`] takes it: which it is, and its unit
// directions out of the chain and into the paving.
#[derive(Clone, Copy)]
struct Tip {
    stretch: usize,
    out: DVec2,
    inward: DVec2,
}

impl Chain {
    fn length(&self) -> f64 {
        self.parts.iter().map(|(_, from, to)| to - from).sum()
    }

    // The side and place at its start or end.
    fn tip(&self, end: usize) -> (SiteSurfaceEdge, DVec2) {
        let (side, from, to) = self.parts[if end == 0 { 0 } else { self.parts.len() - 1 }];
        (side.kind, side.at([from, to][end]).0)
    }

    // How far a kerb's free end `end` tapers, metres, where that runs over a joint; none where its
    // last side alone is long enough, whose stretch then tapers by itself ([`EdgeEnd::Free`]).
    fn long_taper(&self, end: usize) -> Option<f64> {
        let (side, from, to) = self.parts[if end == 0 { 0 } else { self.parts.len() - 1 }];
        let taper = f64::from(TAPER_M).min(self.length() * 0.5);
        let own = side.radius == 0.0 && to - from >= taper * 2.0 - 1.0e-6;
        (self.free[end] && side.kind == SiteSurfaceEdge::Kerb && !own).then_some(taper)
    }

    // Appends its stretches, in order, and gives its two tips. An arc's stretches have their ends
    // on it, and the two at a joint are both cut along the arc's spoke. O(stretches).
    fn stretches(&self, out: &mut Vec<EdgeStretch>) -> [Tip; 2] {
        let kind = self.parts[0].0.kind;
        let width = f64::from(edge_width(kind));
        let total = self.length();
        let tapers = [0, 1].map(|end| self.long_taper(end));
        let bends = [tapers[0], tapers[1].map(|taper| total - taper)];
        let mut nodes: Vec<Node> = Vec::new();
        // Of each stretch, how far its inner edge runs past either end, and whether it is an arc's.
        let mut legs: Vec<(f64, bool)> = Vec::new();
        let mut station = 0.0;
        for &(side, from, to) in &self.parts {
            let node = |s: f64| {
                let (at, along) = side.at(s);
                Node { at, inward: along.perp(), station: station + s - from }
            };
            // The joint with the side before is the arc's.
            if nodes.is_empty() {
                nodes.push(node(from));
            } else if side.radius != 0.0 {
                *nodes.last_mut().expect("a start") = node(from);
            }
            if side.radius != 0.0 {
                let radius = side.radius.abs();
                let sag = 2.0 * (1.0 - CURVE_SAG_M / radius).clamp(0.0, 1.0).acos();
                let sweep = (to - from) / radius;
                let count = (sweep / sag.min(CURVE_STEP_RAD) - 1.0e-6).ceil().max(1.0);
                let half = sweep / count * 0.5;
                let past = (width * half.tan()).min(radius * half.sin());
                for k in 1..=count as usize {
                    nodes.push(node(from + (to - from) * k as f64 / count));
                    legs.push((-past * side.radius.signum(), true));
                }
            } else {
                for bend in bends.into_iter().flatten() {
                    let last = nodes.last().expect("a start").station;
                    if bend - last > LEAST_PART_M && station + to - from - bend > LEAST_PART_M {
                        nodes.push(node(from + bend - station));
                        legs.push((0.0, false));
                    }
                }
                nodes.push(node(to));
                legs.push((0.0, false));
            }
            station += to - from;
        }
        if self.closed {
            // One joint, the arc's, for the chain's end and start.
            let last = nodes.len() - 1;
            if self.parts[0].0.radius != 0.0 {
                nodes[last] = Node { station: total, ..nodes[0] };
            } else {
                nodes[0] = Node { station: 0.0, ..nodes[last] };
            }
        }
        // What a taper over a joint has taken of the stone at `station`.
        let sunk = |station: f64| {
            let share = |taper: Option<f64>, off: f64| taper.map_or(0.0, |taper| 1.0 - off / taper);
            let most = share(tapers[0], station).max(share(tapers[1], total - station)).max(0.0);
            (most * f64::from(CURB_STEP_HEIGHT_M)) as f32
        };
        let f32s = |p: DVec2| [p.x as f32, p.y as f32];
        let first = out.len();
        let mut tips = [Tip { stretch: first, out: DVec2::ZERO, inward: DVec2::ZERO }; 2];
        for (k, (pair, &(past, curve))) in nodes.windows(2).zip(&legs).enumerate() {
            let along = (pair[1].at - pair[0].at).normalize_or_zero();
            let inward = along.perp();
            let tip = |out: DVec2| Tip { stretch: first + k, out, inward };
            if k == 0 {
                tips[0] = tip(-along);
            }
            tips[1] = tip(along);
            let outer = [k == 0 && !self.closed, k + 1 == legs.len() && !self.closed];
            let ends = [0, 1].map(|end| {
                if outer[end] && tapers[end].is_none() {
                    return EdgeEnd::Free;
                }
                EdgeEnd::Joint {
                    mitre_m: past as f32,
                    height_at: f32s(pair[end].at + pair[end].inward * (width * 0.5)),
                    sunk_m: sunk(pair[end].station),
                }
            });
            let [from, to] = [0, 1].map(|end| f32s(pair[end].at));
            out.push(EdgeStretch { kind, from, to, inward: f32s(inward), ends, curve });
        }
        tips
    }
}

// The chains of one kind whose end and start lie within `CORNER_EPS_M` of each other, each end
// once, which are then not free. O(chains^2).
fn corners(chains: &mut [Chain]) -> Vec<[usize; 2]> {
    let mut pairs = Vec::new();
    let tips = |end: usize| -> Vec<_> { chains.iter().map(|chain| chain.tip(end)).collect() };
    let (starts, ends) = (tips(0), tips(1));
    for (i, end) in ends.iter().enumerate() {
        let meets = |&j: &usize| {
            chains[i].free[1]
                && chains[j].free[0]
                && starts[j].0 == end.0
                && starts[j].1.distance(end.1) <= f64::from(CORNER_EPS_M)
        };
        if let Some(j) = (0..chains.len()).find(meets) {
            (chains[i].free[1], chains[j].free[0]) = (false, false);
            pairs.push([i, j]);
        }
    }
    pairs
}

// The mitre of two chains meeting at the tips `a` and `b`: how far each one's inner edge (its outer
// line moved `width` inward) runs past its end to where the two inner edges cross. Square (0, 0)
// for parallel lines and for a corner sharper than the cap.
fn mitre(a: &Tip, b: &Tip, width: f64) -> [f64; 2] {
    // E + na w + t da = E + nb w + u db, so t da - u db = (nb - na) w.
    let rhs = (b.inward - a.inward) * width;
    let det = a.out.perp_dot(-b.out);
    if det.abs() <= 1.0e-3 {
        return [0.0; 2];
    }
    let mitre = [rhs.perp_dot(-b.out) / det, a.out.perp_dot(rhs) / det];
    let cap = f64::from(MAX_MITRE_WIDTHS) * width;
    if mitre.iter().any(|run| run.abs() > cap) { [0.0; 2] } else { mitre }
}

// Takes `gap` out of the sorted, disjoint intervals `kept`.
fn subtract(kept: &mut Vec<(f64, f64)>, (g0, g1): (f64, f64)) {
    let mut out = Vec::with_capacity(kept.len() + 1);
    for &(a, b) in kept.iter() {
        if b <= g0 || a >= g1 {
            out.push((a, b));
            continue;
        }
        if a < g0 {
            out.push((a, g0));
        }
        if b > g1 {
            out.push((g1, b));
        }
    }
    *kept = out;
}
