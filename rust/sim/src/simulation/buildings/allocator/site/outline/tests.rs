// SPDX-License-Identifier: GPL-3.0-or-later

//! The drawn outline's rules on hand-made sites and its properties on packs (`RENDER-108`).

use super::super::edging::line_fixtures::check_edges;
use super::super::geometry::point_in_polygon_slice;
use super::super::pack_fixtures::{PackSite, TURNS, pack_sites};
use super::*;
use std::collections::BTreeMap;
use std::f64::consts::FRAC_PI_2;
use std::path::Path;

fn v(x: f32, z: f32) -> Vector2 {
    Vector2::new(x, z)
}

fn quad(x0: f32, z0: f32, x1: f32, z1: f32) -> [Vector2; 4] {
    [v(x0, z0), v(x1, z0), v(x1, z1), v(x0, z1)]
}

fn rect(x0: f32, z0: f32, x1: f32, z1: f32) -> Vec<Vector2> {
    quad(x0, z0, x1, z1).to_vec()
}

fn close(a: Vector2, b: Vector2) -> bool {
    a.distance_to(b) < 1.0e-3
}

struct Case {
    paving: Vec<Vec<Vector2>>,
    material: SiteSurfaceMaterial,
    kinds: Vec<SiteSurfaceEdge>,
    other: Vec<Vec<Vector2>>,
    walls: Vec<Vec<Vector2>>,
    driveways: Vec<[Vector2; 4]>,
    walk: Option<[Vector2; 2]>,
    road: Option<[Vector2; 4]>,
    // the road's edge, where it is no quad's
    seams: Option<Vec<[Vector2; 2]>>,
    places: Vec<[Vector2; 4]>,
    lot: Option<[Vector2; 4]>,
}

impl Case {
    // Paving without a kerb, as on a home's lot.
    fn new(paving: Vec<Vec<Vector2>>) -> Self {
        Self {
            kinds: vec![SiteSurfaceEdge::None; paving.len()],
            paving,
            material: SiteSurfaceMaterial::Concrete,
            other: Vec::new(),
            walls: Vec::new(),
            driveways: Vec::new(),
            walk: None,
            road: None,
            seams: None,
            places: Vec::new(),
            lot: None,
        }
    }

    fn with<T>(&self, f: impl FnOnce(&EdgeSite<'_>, Standing<'_>) -> T) -> T {
        let surfaces: Vec<BuildingSiteSurfaceClient> = (self.paving.iter())
            .map(|polygon| BuildingSiteSurfaceClient {
                material: self.material,
                setback: false,
                name: String::new(),
                vertices_world: polygon.clone(),
            })
            .collect();
        let other: Vec<&[Vector2]> = self.other.iter().map(|p| &p[..]).collect();
        let walls: Vec<&[Vector2]> = self.walls.iter().map(|w| &w[..]).collect();
        let road = self.road;
        let seams: Vec<[Vector2; 2]> = (road.iter())
            .flat_map(|r| (0..4).map(|i| [r[i], r[(i + 1) % 4]]))
            .chain(self.seams.iter().flatten().copied())
            .collect();
        f(
            &EdgeSite {
                surfaces: &surfaces,
                kinds: &self.kinds,
                other_paving: &other,
                walls: &walls,
                driveways: &self.driveways,
                entrance_walk: self.walk,
                road_seams: &seams,
                on_road: &|p| {
                    let beyond = |[a, b]: &[Vector2; 2]| {
                        (a.x..b.x).contains(&p.x) && (b.x - a.x) * (p.y - a.y) > (b.y - a.y) * (p.x - a.x)
                    };
                    road.is_some_and(|r| point_in_polygon_slice(p, &r))
                        || self.seams.iter().flatten().any(beyond)
                },
            },
            Standing { on_paving: &self.places, lot: self.lot },
        )
    }

    // The rings, each checked as every ring must be.
    fn rings(&self) -> Vec<OutlineRing> {
        self.with(|site, standing| {
            let checked = check(site, standing, &[]);
            assert!(checked.wrong.is_empty(), "{:?}", checked.wrong);
            rounded_outline(site, standing).expect("bare ground")
        })
    }

    // The radii of the corners at `points`, none for a sharp one.
    fn radii(&self, points: &[Vector2]) -> Vec<Option<f64>> {
        self.rings();
        let corners = self.with(corners_of);
        let at = |p: &Vector2| corners.iter().find(|c| c.at.distance(to_f64(*p)) < 0.01);
        let round = |r: f64| (r * 1000.0).round() / 1000.0;
        let radius = |c: &Corner| c.bend.ok().map(|bend| round(bend.radius));
        points.iter().map(|p| at(p).and_then(radius)).collect()
    }
}

fn corners_of(site: &EdgeSite<'_>, standing: Standing<'_>) -> Vec<Corner> {
    let wound = wound(site.surfaces);
    let surfaces = wound.as_deref().unwrap_or(site.surfaces);
    runs_and_corners(&EdgeSite { surfaces, ..*site }, standing).corners
}

impl Corner {
    fn radius(&self) -> f64 {
        self.bend.map_or(0.0, |bend| bend.radius)
    }
}

// The ground an arc changes, between it and the corner it replaces: its corner and tangent points,
// and the circle whose inside stays as it was. Of a leaning pair, the outward corner's whole cut,
// and from the inward corner to where the leaning arc crosses the jog.
struct Changed {
    triangle: [DVec2; 3],
    centre: DVec2,
    radius: f64,
}

impl Changed {
    // Of curved side `i`, from the ring alone.
    fn of(ring: &OutlineRing, i: usize) -> Self {
        let centre = DVec2::from_array(ring.centre(i).expect("a curved side"));
        let ends = [i, (i + 1) % ring.points.len()].map(|k| to_f64(ring.points[k]));
        let radius = f64::from(ring.radii[i]).abs();
        let middle = ((ends[0] + ends[1]) * 0.5 - centre).normalize();
        let half = ring.side_length(i) / radius * 0.5;
        let corner = centre + middle * (radius / half.cos());
        Self { triangle: [corner, ends[0], ends[1]], centre, radius }
    }

    // Of the arc of `corner`, one of a leaning pair.
    fn leaning(corner: &Corner, bend: &Bend) -> Self {
        let mut ends = [-corner.before * bend.cuts[0], corner.after * bend.cuts[1]].map(|d| corner.at + d);
        let centre = if let Some((jog, _)) = corner.leans {
            let bare = -[corner.before, corner.after][1 - jog].perp();
            let centre = ends[1 - jog] + bare * bend.radius;
            // Along the jog, away from the corner, to the circle's nearer crossing.
            let along = [-corner.before, corner.after][jog];
            let half = along.dot(centre - corner.at);
            let root = half * half - centre.distance_squared(corner.at) + bend.radius * bend.radius;
            ends[jog] = corner.at + along * (half - root.max(0.0).sqrt());
            centre
        } else {
            ends[0] + corner.before.perp() * bend.radius
        };
        Self { triangle: [corner.at, ends[0], ends[1]], centre, radius: bend.radius }
    }

    // The triangle less the circle's part of it, which is no more than its chord cuts off.
    fn area(&self) -> f64 {
        let [corner, a, b] = self.triangle;
        let half = (a - self.centre).angle_to(b - self.centre).abs() * 0.5;
        let segment = self.radius * self.radius * (half - half.sin() * half.cos());
        ((a - corner).perp_dot(b - corner)).abs() * 0.5 - segment
    }

    // How far `polygon` reaches into it past the arc, metres; exact, since the distance from the
    // centre is greatest where a side of the polygon enters, leaves or bends in the triangle, or
    // at the corner itself.
    fn reached_by(&self, polygon: &[Vector2]) -> f64 {
        let [corner, a, b] = self.triangle;
        let side = (a - corner).perp_dot(b - corner).signum();
        let lines = [[corner, a], [a, b], [b, corner]].map(|[p, q]| (p, (q - p).normalize() * side));
        let mut reach: f64 = 0.0;
        for i in 0..polygon.len() {
            let ends = [polygon[i], polygon[(i + 1) % polygon.len()]].map(to_f64);
            let part = lines.iter().try_fold(ends, |part, (p, along)| {
                clip(part, |x| along.perp_dot(x - *p) - 1.0e-3)
            });
            for p in part.into_iter().flatten() {
                reach = reach.max(p.distance(self.centre) - self.radius);
            }
        }
        let middle = (a - corner).normalize() + (b - corner).normalize();
        let inner = corner + middle.normalize() * 5.0e-3;
        if holds(polygon, inner) {
            reach = reach.max(inner.distance(self.centre) - self.radius);
        }
        reach
    }
}

#[derive(Default)]
struct Checked {
    // what does not hold, in words
    wrong: Vec<String>,
    // square metres cut off outward corners and filled into inward ones
    lost: f64,
    gained: f64,
    arcs: usize,
    // inward ones that lean on the outward one beside them
    leaning: usize,
    // the largest angle between a stored arc and its neighbour, radians
    kink: f64,
}

// Every arc as `pieces` chords.
fn drawn(ring: &OutlineRing, pieces: usize) -> Vec<DVec2> {
    let mut out = Vec::new();
    for i in 0..ring.points.len() {
        let start = to_f64(ring.points[i]);
        out.push(start);
        if let Some(centre) = ring.centre(i).map(DVec2::from_array) {
            let turn = ring.side_length(i) / f64::from(ring.radii[i]);
            out.extend((1..pieces).map(|k| {
                let step = DVec2::from_angle(turn * k as f64 / pieces as f64);
                centre + step.rotate(start - centre)
            }));
        }
    }
    out
}

// What holds of every site's outline. T2: nothing that stands on the paving, `lanes` among it,
// reaches past an arc. T3: each ring is simple, counter-clockwise and tangent at both ends of
// every arc; no fill reaches a wall, other paving or the lot line. And the bare stretches lie in
// order inside their sides, an arc is bare all along, and the fringe has one width at a joint.
fn check(site: &EdgeSite<'_>, standing: Standing<'_>, lanes: &[[Vector2; 4]]) -> Checked {
    let mut checked = Checked::default();
    let Some(rings) = rounded_outline(site, standing) else {
        return checked;
    };
    let corners = corners_of(site, standing);
    let mut shortened = Vec::new();
    for corner in &corners {
        let Ok(bend) = corner.bend else { continue };
        let inward = if corner.outward { bend.radius } else { -bend.radius };
        // The centre as either of the lines it is tangent to gives it.
        let centre = [
            corner.at - corner.before * bend.cuts[0] + corner.before.perp() * inward,
            corner.at + corner.after * bend.cuts[1] + corner.after.perp() * inward,
        ];
        let Some((jog, vertex)) = corner.leans else {
            if centre[0].distance(centre[1]) > 1.0e-6 {
                checked.wrong.push(format!("an arc's centres lie {centre:?}"));
            }
            continue;
        };
        // A leaning one touches the other arc from outside, at the joint both end at.
        shortened.push(vertex);
        checked.leaning += 1;
        let outer = corners.iter().find(|c| c.vertex == Some(vertex)).expect("its corner");
        let other = outer.bend.expect("its arc");
        let beside = outer.at - outer.before * other.cuts[0] + outer.before.perp() * other.radius;
        let gap = centre[1 - jog].distance(beside) - bend.radius - other.radius;
        let joint = beside + (centre[1 - jog] - beside).normalize() * other.radius;
        let ends = [bend.ends[jog], other.ends[1 - jog]].map(|p| p.distance(joint));
        let longer = bend.sweep > corner.turn || other.sweep > outer.turn;
        if gap.abs() > 1.0e-6 || ends[0].max(ends[1]) > 1.0e-6 || longer {
            checked.wrong.push(format!("a leaning arc: gap {gap} m, joint off {ends:?}, {bend:?} {other:?}"));
        }
    }
    let strip = site.entrance_walk.and_then(walk_strip);
    for ring in &rings {
        let n = ring.points.len();
        let line = drawn(ring, 12);
        if n != ring.radii.len() || !is_simple(&line) || area(&line) <= 0.0 {
            checked.wrong.push(format!("not a simple ring: {ring:?}"));
        }
        for i in 0..n {
            let (length, runs) = (ring.side_length(i), ring.runs(i));
            let mut last = 0.0;
            for &[from, to, a, b] in runs {
                let widths = [a, b].iter().all(|w| (0.0..=GRAVEL_SOFT_M).contains(w));
                if from < last || to <= from || to > length || !widths {
                    checked.wrong.push(format!("side {i} of {length} m: {runs:?}"));
                }
                last = to;
            }
            let next = (i + 1) % n;
            if let (Some(a), Some(b)) = (runs.last(), ring.runs(next).first())
                && a[1] == length
                && b[0] == 0.0
                && (a[3] - b[2]).abs() > 0.005
            {
                checked.wrong.push(format!("the fringe jumps from {a:?} to {b:?}"));
            }
            if ring.radii[i] == 0.0 {
                continue;
            }
            checked.arcs += 1;
            if runs.len() != 1 || runs[0][0] != 0.0 || runs[0][1] != length {
                checked.wrong.push(format!("an arc of {length} m: {runs:?}"));
            }
            // Where two arcs meet the ring holds the start of the second alone.
            let ends = [ring.points[i], ring.points[next]];
            let whose = (corners.iter())
                .find(|c| (0..2).all(|k| f64::from(c.end(k).distance_to(ends[k])) < 2.0 * MEET_M));
            let Some((corner, bend)) = whose.and_then(|c| Some((c, c.bend.ok()?))) else {
                checked.wrong.push(format!("an arc of no corner at {:?}", ring.points[i]));
                continue;
            };
            let leans = corner.leans.is_some() || corner.vertex.is_some_and(|v| shortened.contains(&v));
            let changed =
                if leans { Changed::leaning(corner, &bend) } else { Changed::of(ring, i) };
            for (at, other) in [(i, (i + n - 1) % n), (next, next)] {
                // An arc that takes a whole side ends at the square corner beyond it.
                let end = to_f64(ring.points[at]);
                let square = |p: &Vector2| to_f64(*p).distance(end) < 2.0 * MEET_M;
                if site.surfaces.iter().flat_map(|s| &s.vertices_world).any(square) {
                    continue;
                }
                let far = if at == i { other } else { (next + 1) % n };
                let straight = ring.radii[other] == 0.0 && ring.side_length(other) > 0.1;
                if ring.radii[other] != 0.0 && ring.side_length(i).min(ring.side_length(other)) > 0.1 {
                    // Two arcs meet with both centres on one line through their joint.
                    let centre = DVec2::from_array(ring.centre(other).expect("a curved side"));
                    let p = to_f64(ring.points[at]);
                    let (a, b) = ((p - changed.centre).normalize(), (p - centre).normalize());
                    checked.kink = checked.kink.max(a.perp_dot(b).abs());
                }
                if straight {
                    let p = to_f64(ring.points[at]);
                    let spoke = (p - changed.centre).normalize();
                    let along = (to_f64(ring.points[far]) - p).normalize();
                    checked.kink = checked.kink.max(spoke.dot(along).abs());
                }
            }
            if ring.radii[i] > 0.0 {
                checked.lost += changed.area();
                let kept = [
                    ("a thing", standing.on_paving),
                    ("a Driveway", site.driveways),
                    ("the walk", strip.as_slice()),
                    ("a lane", lanes),
                ];
                let quads = kept.iter().flat_map(|(name, all)| all.iter().map(move |q| (*name, &q[..])));
                for (name, thing) in quads.chain(site.walls.iter().map(|&w| ("a wall", w))) {
                    let past = changed.reached_by(thing);
                    if past > 1.0e-3 {
                        checked.wrong.push(format!(
                            "{name} loses {past:.3} m of ground at {:?}, radius {}",
                            changed.triangle[0], changed.radius
                        ));
                    }
                }
            } else {
                checked.gained += changed.area();
                let mut met = |name: &str, thing: &[Vector2]| {
                    if changed.reached_by(thing) > 1.0e-3 {
                        checked.wrong.push(format!("a fill at {:?} meets {name}", changed.triangle[0]));
                    }
                };
                site.walls.iter().for_each(|wall| met("a wall", wall));
                site.other_paving.iter().for_each(|paving| met("a neighbour's paving", paving));
                for (j, surface) in site.surfaces.iter().enumerate() {
                    // The fill's own two surfaces touch it along its legs.
                    let own = corner.vertex.is_none() && touches(&surface.vertices_world, &changed);
                    if !own {
                        met(&format!("surface {j}"), &surface.vertices_world);
                    }
                }
                if let Some(u) = corner.seam_way() {
                    // On the lot between its side lines, and not on the road.
                    let ends = [corner.at, corner.at + u * bend.cuts[corner.seam.expect("a mouth")]];
                    if standing.lot.is_some_and(|lot| ends.iter().any(|p| past_side_lines(&lot, *p, u) > 1.0e-3)) {
                        checked.wrong.push(format!("a flare at {ends:?} leaves the lot"));
                    }
                    let into = corner.towards_lot(u) * 0.021;
                    let on = |k: i32| to_f32(ends[0].lerp(ends[1], f64::from(k) / 20.0) + into);
                    if (0..=20).any(|k| (site.on_road)(on(k))) {
                        checked.wrong.push(format!("a flare at {ends:?} lies on the road"));
                    }
                } else if let Some(lot) = standing.lot
                    && changed.triangle.iter().any(|p| {
                        let line = (0..4).map(|i| [lot[i], lot[(i + 1) % 4]].map(to_f64));
                        !holds(&lot, *p)
                            && line.map(|side| segment_distance(*p, side)).fold(1.0, f64::min) > 1.0e-3
                    })
                {
                    checked.wrong.push(format!("a fill at {:?} leaves the lot", changed.triangle[0]));
                }
            }
        }
    }
    checked
}

impl Corner {
    // The road's seam from a mouth on, away from the paving; none for another corner.
    fn seam_way(&self) -> Option<DVec2> {
        self.seam.map(|k| [-self.before, self.after][k])
    }

    // From a mouth's seam `u` to the lot.
    fn towards_lot(&self, u: DVec2) -> DVec2 {
        let back = [self.after, -self.before][self.seam.expect("a mouth")];
        u.perp() * u.perp_dot(back).signum()
    }
}

// How far `p` lies outside the lot's two lines that run across `u`, metres.
fn past_side_lines(lot: &[Vector2; 4], p: DVec2, u: DVec2) -> f64 {
    let centre = lot.iter().map(|p| to_f64(*p)).sum::<DVec2>() * 0.25;
    let past = (0..4).map(|i| {
        let [a, b] = [lot[i], lot[(i + 1) % 4]].map(to_f64);
        let normal = (b - a).normalize().perp();
        let outward = normal * -normal.dot(centre - a).signum();
        if outward.dot(u).abs() < 0.7 { 0.0 } else { outward.dot(p - a) }
    });
    past.fold(0.0, f64::max)
}

// Whether an inward corner stays sharp for paving alone although none reaches over the ground the
// least arc would fill, by points of it. A wall may stand flush with a leg and bound it.
fn only_touched(corner: &Corner, site: &EdgeSite<'_>, standing: Standing<'_>) -> bool {
    if corner.outward || corner.bend.err() != Some(Sharp::Standing) {
        return false;
    }
    let least = corner.least_tangent();
    if site.walls.iter().any(|wall| corner.distance_in_wedge(wall, least, Flush::Stands) < least) {
        return false;
    }
    let paving = site.surfaces.iter().map(|s| &s.vertices_world[..]);
    let all: Vec<&[Vector2]> = paving.chain(site.other_paving.iter().copied()).collect();
    let reach = least * 1.1;
    let points = (1..12).flat_map(|i| (1..12 - i).map(move |j| (f64::from(i), f64::from(j))));
    let mut wedge = points.map(|(i, j)| corner.at + (corner.after * i - corner.before * j) * (reach / 12.0));
    wedge.all(|p| {
        standing.lot.is_none_or(|lot| holds(&lot, p)) && !all.iter().any(|polygon| holds(polygon, p))
    })
}

// Whether `polygon` has a side along one of the triangle's two legs.
fn touches(polygon: &[Vector2], changed: &Changed) -> bool {
    let [corner, a, b] = changed.triangle;
    [a, b].iter().any(|end| {
        (0..polygon.len()).any(|i| {
            let side = [polygon[i], polygon[(i + 1) % polygon.len()]].map(to_f64);
            [corner, *end].iter().all(|p| segment_distance(*p, side) < 0.02)
        })
    })
}

fn area(points: &[DVec2]) -> f64 {
    let sides = (0..points.len()).map(|i| (points[i], points[(i + 1) % points.len()]));
    sides.map(|(a, b)| (a - points[0]).perp_dot(b - points[0])).sum()
}

fn is_simple(points: &[DVec2]) -> bool {
    let n = points.len();
    let side = |i: usize| [points[i], points[(i + 1) % n]];
    let beside = |p: DVec2, [a, b]: [DVec2; 2]| (b - a).perp_dot(p - a);
    (0..n).all(|i| {
        (i + 2..n).filter(|&j| (j + 1) % n != i).all(|j| {
            let (s, t) = (side(i), side(j));
            // Two sides on one line have no such side of each other, but lie apart along it.
            let apart = s[0].max(s[1]).cmplt(t[0].min(t[1])) | t[0].max(t[1]).cmplt(s[0].min(s[1]));
            apart.any()
                || beside(s[0], t) * beside(s[1], t) > 0.0
                || beside(t[0], s) * beside(t[1], s) > 0.0
        })
    })
}

// The car park with a drive, a road along the drive's far end.
fn drive_and_car_park() -> Case {
    Case {
        road: Some(quad(-50.0, -20.0, 50.0, -6.0)),
        ..Case::new(vec![rect(0.0, 0.0, 20.0, 10.0), rect(8.0, -6.0, 11.0, 0.0)])
    }
}

// What the rings draw, whichever of them draws a fill: every bare arc and stretch, its ends to a
// millimetre and the fringe's widths there, and the paving's area.
fn as_drawn(rings: &[OutlineRing]) -> (Vec<String>, String) {
    let mm = |p: DVec2| (p * 1000.0).round() / 1000.0 + 0.0;
    let mut sides = Vec::new();
    for ring in rings {
        for i in 0..ring.points.len() {
            let ends = [i, (i + 1) % ring.points.len()].map(|k| to_f64(ring.points[k]));
            let at = |s: f64| mm(ends[0].lerp(ends[1], s / ring.side_length(i)));
            let run = |&[from, to, a, b]: &[f64; 4]| {
                format!("{} to {}, radius {:.3}, {a:.3} {b:.3}", at(from), at(to), ring.radii[i])
            };
            sides.extend(ring.runs(i).iter().map(run));
        }
    }
    sides.sort();
    let paved: f64 = rings.iter().map(|ring| area(&drawn(ring, 64))).sum();
    (sides, format!("{paved:.3}"))
}

#[test]
fn a_rectangle_gets_one_arc_a_corner() {
    let rings = Case::new(vec![rect(0.0, 0.0, 10.0, 6.0)]).rings();
    let [ring] = &rings[..] else { panic!("{rings:?}") };
    assert_eq!(ring.radii, [0.6, 0.0].repeat(4));
    assert!(close(ring.points[0], v(0.0, 0.6)) && close(ring.points[1], v(0.6, 0.0)));
    let centre = ring.centre(0).unwrap();
    assert!((centre[0] - 0.6).abs() < 1.0e-6 && (centre[1] - 0.6).abs() < 1.0e-6, "{centre:?}");
    let quarter = 0.6 * std::f64::consts::FRAC_PI_2;
    assert!((ring.side_length(0) - quarter).abs() < 1.0e-6);
    for i in 0..8 {
        assert_eq!(ring.runs(i), [[0.0, ring.side_length(i), PAVED_SOFT_M, PAVED_SOFT_M]]);
    }
    // What draws polygons alone takes one chord for a right angle.
    assert_eq!(ring.chords(FRAC_PI_2).collect::<Vec<_>>(), ring.points);
}

#[test]
fn a_walk_ends_in_a_half_circle_and_a_jog_is_two_arcs() {
    let walk = Case::new(vec![rect(0.0, 0.0, 1.2, 8.0)]).rings();
    let [walk] = &walk[..] else { panic!("{walk:?}") };
    assert_eq!(walk.radii, [0.6, 0.6, 0.0, 0.6, 0.6, 0.0]);
    let ends = |width: f32| [v(0.0, 0.0), v(width, 0.0)];
    for (width, radius) in [(3.0, 0.6), (1.2, 0.6), (0.9, 0.45), (0.3, 0.15)] {
        let walk = Case::new(vec![rect(0.0, 0.0, width, 8.0)]);
        assert_eq!(walk.radii(&ends(width)), [Some(radius); 2], "{width} m wide");
    }
    let narrow = Case::new(vec![rect(0.0, 0.0, 0.28, 8.0)]).rings();
    assert_eq!(narrow[0].radii, [0.0; 4]);
    // A step of 0.6 m in a side: an outward arc runs into an inward one.
    let step = [(0.0, 0.0), (9.0, 0.0), (9.0, 5.0), (5.0, 5.0), (5.0, 5.6), (0.0, 5.6)];
    let step = Case::new(vec![step.map(|(x, z)| v(x, z)).to_vec()]);
    assert_eq!(step.radii(&[v(5.0, 5.0), v(5.0, 5.6)]), [Some(1.0), Some(0.6)]);
    let ring = &step.rings()[0];
    assert!(ring.radii.windows(2).any(|r| r[0] < 0.0 && r[1] > 0.0), "{ring:?}");
}

// A paving with a jog of `height` in its upper side, where the outline turns by `turn` degrees at
// both corners, out at the first and in at the second, which is the origin.
fn jog(height: f64, turn: f64) -> (Case, [Vector2; 2]) {
    let (sin, cos) = turn.to_radians().sin_cos();
    let (out, inner) = (DVec2::new(cos, sin) * (height / sin), DVec2::ZERO);
    let right = out.x.max(0.0) + 9.0;
    let d = DVec2::new;
    let ring = [d(-20.0, 0.0), d(-20.0, -6.0), d(right, -6.0), d(right, height), out, inner];
    (Case::new(vec![ring.map(to_f32).to_vec()]), [out, inner].map(to_f32))
}

// The arcs at `points`, none for a sharp corner.
fn bends(case: &Case, points: [Vector2; 2]) -> [Option<Bend>; 2] {
    let corners = case.with(corners_of);
    points.map(|p| {
        let near = |c: &&Corner| c.at.distance(to_f64(p)) < 0.01;
        corners.iter().find(near).and_then(|c| c.bend.ok())
    })
}

#[test]
fn an_inward_arc_leans_on_the_outward_one_beside_it() {
    for (height, outer, reach) in [(0.3, 0.3, 0.531), (0.6, 0.6, 0.649), (0.75, 0.6, 0.756), (1.6, 0.6, 1.0)] {
        let (case, points) = jog(height, 90.0);
        assert_eq!(case.radii(&points), [Some(outer), Some(1.0)], "a jog of {height} m");
        let [_, Some(bend)] = bends(&case, points) else { panic!() };
        assert!((bend.cuts[1] - reach).abs() < 1.0e-3, "a jog of {height} m: {bend:?}");
    }
    // What stands in its reach makes it smaller, a wall or paving, and it stays clear of it.
    let near = rect(-0.9, 0.1, -0.5, 0.4);
    let (free, points) = jog(0.6, 90.0);
    let free = || Case::new(free.paving.clone());
    let walled = Case { walls: vec![near.clone()], ..free() };
    let beside = Case { other: vec![near], ..free() };
    for case in [walled, beside] {
        assert_eq!(case.radii(&points), [Some(0.6), Some(0.727)]);
        let [_, Some(bend)] = bends(&case, points) else { panic!() };
        assert!((bend.cuts[1] - 0.26_f64.sqrt()).abs() < 1.0e-6, "{bend:?}");
    }
    // Two steps of 0.6 m: a corner with a jog on either side shares both.
    let ground = [v(-9.0, 0.0), v(-9.0, -5.0), v(9.0, -5.0), v(9.0, 1.2)];
    let stairs = [v(0.0, 1.2), v(0.0, 0.6), v(-0.6, 0.6), v(-0.6, 0.0)];
    assert_eq!(Case::new(vec![[ground, stairs].concat()]).radii(&stairs), [Some(0.3); 4]);
}

#[test]
fn no_corner_of_a_jog_is_smaller_than_half_the_jog_allows() {
    let mut leaning = 0;
    for turn in (25..=145).step_by(5).map(f64::from) {
        let half_tan = (turn.to_radians() * 0.5).tan();
        for step in 0..90 {
            let height = 0.05 + 0.03 * f64::from(step);
            let length = height / turn.to_radians().sin();
            if length < 0.31 {
                continue;
            }
            let (case, points) = jog(height, turn);
            // Its rings are checked as every ring is.
            case.rings();
            let found = bends(&case, points);
            for (bend, aim) in found.iter().zip([OUTWARD_RADIUS_M, INWARD_RADIUS_M]) {
                let halves = aim.min(length * 0.5 / half_tan);
                let radius = bend.map_or(0.0, |b| b.radius);
                assert!(
                    halves < LEAST_RADIUS_M || (halves - 1.0e-6..=aim + 1.0e-6).contains(&radius),
                    "{length} m at {turn} degrees: {radius}, half of the jog gives {halves}"
                );
            }
            leaning += usize::from(found[1].is_some_and(|b| b.sweep < turn.to_radians() - 1.0e-6));
        }
    }
    assert!(leaning > 500, "{leaning} leaned");
}

#[test]
fn a_jog_beside_another_paving_is_drawn_by_the_ring_that_owns_it() {
    // A stub 0.6 m past a walk.
    let stub = || Case::new(vec![rect(0.0, -5.0, 1.2, 8.0), rect(1.2, 0.0, 1.8, 3.0)]);
    let corners = [v(1.8, 0.0), v(1.8, 3.0), v(1.2, 0.0), v(1.2, 3.0)];
    assert_eq!(stub().radii(&corners), [Some(0.6), Some(0.6), Some(1.0), Some(1.0)]);
    let rings = stub().rings();
    assert_eq!(rings.len(), 2, "no fill of its own: {rings:?}");
    let mut radii: Vec<f32> = rings[1].radii.iter().map(|r| (r * 100.0).round() / 100.0).collect();
    let first = (0..radii.len()).position(|i| radii[i] == 0.6 && radii[(i + 1) % radii.len()] == 0.0);
    radii.rotate_left(first.expect("the first outward arc"));
    assert_eq!(radii, [0.6, 0.0, 0.6, -1.0, 0.0, 0.0, 0.0, -1.0]);
    let bare = |ring: &OutlineRing| (0..ring.points.len()).filter(|&i| !ring.runs(i).is_empty()).count();
    assert_eq!(bare(&rings[1]), 5, "the legs and the walk's side are no edge: {rings:?}");
    // A drive 0.6 m from a car park's corner, in the middle of the car park's side.
    let park = || Case {
        road: Some(quad(-50.0, -20.0, 50.0, -6.0)),
        ..Case::new(vec![rect(0.0, 0.0, 20.0, 10.0), rect(0.6, -6.0, 3.6, 0.0)])
    };
    assert_eq!(park().radii(&[v(0.0, 0.0), v(0.6, 0.0), v(3.6, 0.0)]), [Some(0.6), Some(1.0), Some(1.0)]);
    assert_eq!(park().rings().len(), 2, "the drive draws the fill at its other corner");
    for case in [stub, park] as [fn() -> Case; 2] {
        same_in_any_order(case);
    }
}

#[test]
fn a_corner_takes_what_its_neighbour_does_not_need() {
    // The end of a walk 0.8 m wide: halves, then all but what a place leaves the other corner.
    let walk = || Case::new(vec![rect(0.0, 0.0, 0.8, 8.0)]);
    let ends = [v(0.0, 0.0), v(0.8, 0.0)];
    assert_eq!(walk().radii(&ends), [Some(0.4); 2]);
    let place = Case { places: vec![quad(0.0, 0.2, 0.15, 5.0)], ..walk() };
    assert_eq!(place.radii(&ends), [Some(0.2), Some(0.6)]);
    // Two fills between two paths 1.5 m apart: halves, then all but what a wall leaves the other.
    let paths = || {
        Case::new(vec![rect(0.0, -4.0, 9.0, 0.0), rect(0.0, 0.0, 2.0, 7.0), rect(3.5, 0.0, 6.0, 7.0)])
    };
    let feet = [v(2.0, 0.0), v(3.5, 0.0)];
    assert_eq!(paths().radii(&feet), [Some(0.75); 2]);
    let walled = Case { walls: vec![rect(2.1, 0.3, 2.2, 0.8)], ..paths() };
    assert_eq!(walled.radii(&feet), [Some(0.316), Some(1.0)]);
    // A side that ends at a corner square for the entrance walk is all the other corner's.
    let step = [(0.0, 0.0), (5.0, 0.0), (5.0, 0.5), (9.0, 0.5), (9.0, 6.0), (0.0, 6.0)];
    let mut step = Case::new(vec![step.map(|(x, z)| v(x, z)).to_vec()]);
    step.walk = Some([v(4.6, 3.0), v(4.6, -4.0)]);
    assert_eq!(step.radii(&[v(5.0, 0.0), v(5.0, 0.5)]), [None, Some(0.5)]);
    // A run that ends at a wall, 0.7 m on, is all the corner's.
    let porch = Case {
        walls: vec![rect(-3.0, 4.7, 9.0, 9.0)],
        ..Case::new(vec![rect(-3.0, 0.0, 9.0, 4.0), rect(1.0, 4.0, 3.0, 4.7)])
    };
    assert_eq!(porch.radii(&[v(1.0, 4.0), v(3.0, 4.0)]), [Some(0.7); 2]);
}

#[test]
fn a_radius_at_a_tie_is_the_same_at_every_heading() {
    for turn in 0..TURNS {
        let at = |points: Vec<Vector2>| points.into_iter().map(|p| PackSite::at(turn, p)).collect();
        let radii = |case: &Case, points: [Vector2; 2]| case.radii(&points.map(|p| PackSite::at(turn, p)));
        let walk = Case::new(vec![at(rect(0.0, 0.0, 0.3, 8.0))]);
        assert_eq!(radii(&walk, [v(0.0, 0.0), v(0.3, 0.0)]), [Some(0.15); 2], "heading {turn}");
        // A probe that runs along a wall's face keeps the runs past both its ends.
        let mut beside = Case::new(vec![at(rect(17.05, -25.0, 32.0, 25.0))]);
        beside.walls = vec![at(rect(-41.0, -22.0, 17.0, 8.0))];
        assert_eq!(radii(&beside, [v(17.05, -25.0), v(17.05, 25.0)]), [Some(0.6); 2], "heading {turn}");
        // A place flush with the paving's side, a hair to either side of it by rounding.
        let mut lot = Case::new(vec![at(rect(0.0, 0.0, 9.0, 9.0))]);
        lot.places = vec![quad(0.0, 0.4, 2.5, 5.4).map(|p| PackSite::at(turn, p))];
        assert_eq!(radii(&lot, [v(0.0, 0.0), v(9.0, 9.0)]), [Some(0.4), Some(0.6)], "heading {turn}");
    }
}

#[test]
fn what_stands_on_the_paving_bounds_an_outward_corner() {
    let corner = [v(0.0, 0.0)];
    let things = [
        (quad(0.4, 0.0, 3.0, 5.0), Some(0.4)),
        (quad(0.0, 0.0, 2.5, 5.0), None),
        (quad(0.1, 0.0, 2.5, 5.0), None),
        (quad(2.0, 0.0, 4.5, 5.0), Some(0.6)),
        // On the lawn beside the paving.
        (quad(-0.5, -0.5, -0.1, -0.1), Some(0.6)),
    ];
    for (thing, radius) in things {
        let lot = || Case::new(vec![rect(0.0, 0.0, 10.0, 8.0)]);
        let place = Case { places: vec![thing], ..lot() };
        let gate = Case { driveways: vec![thing], ..lot() };
        for case in [place, gate] {
            assert_eq!(case.radii(&corner), [radius], "{thing:?}");
        }
    }
    let mut lot = Case::new(vec![rect(0.0, 0.0, 10.0, 6.0)]);
    lot.walls.push(rect(0.4, 0.0, 0.6, 0.1));
    assert_eq!(lot.radii(&corner), [Some(0.4)]);
}

#[test]
fn the_entrance_walk_leaves_over_a_square_hard_edge() {
    // It leaves the paving at x = 1: within 0.8 m of no corner, then of one.
    let mut lot = Case::new(vec![rect(0.0, 0.0, 6.0, 5.0)]);
    lot.walk = Some([v(1.0, 3.0), v(1.0, -4.0)]);
    // Its strip keeps the paving from 0.7 m on.
    assert_eq!(lot.radii(&[v(0.0, 0.0)]), [Some(0.6)]);
    let ring = &lot.rings()[0];
    let [from, to]: [f64; 2] = [0.2 - 0.6, 1.8 - 0.6];
    let front = ring.runs(1);
    let hard = |s: f64| front.iter().any(|r| r[0] <= s && s <= r[1] && r[2] == 0.0 && r[3] == 0.0);
    assert!(hard(0.5 * (from.max(0.0) + to)), "{front:?}");
    assert_eq!(front.last().unwrap()[3], PAVED_SOFT_M);
    lot.walk = Some([v(0.7, 3.0), v(0.7, -4.0)]);
    assert_eq!(lot.radii(&[v(0.0, 0.0), v(6.0, 0.0)]), [None, Some(0.6)]);
}

#[test]
fn an_inward_corner_is_filled_up_to_what_stands_beyond() {
    let l = [(0.0, 0.0), (12.0, 0.0), (12.0, 5.0), (5.0, 5.0), (5.0, 12.0), (0.0, 12.0)];
    let l = || Case::new(vec![l.map(|(x, z)| v(x, z)).to_vec()]);
    let inner = [v(5.0, 5.0)];
    assert_eq!(l().radii(&inner), [Some(1.0)]);
    let ring = &l().rings()[0];
    let cut = ring.radii.iter().position(|&r| r < 0.0).expect("the inward arc");
    let centre = ring.centre(cut).unwrap();
    assert!((centre[0] - 6.0).abs() < 1.0e-5 && (centre[1] - 6.0).abs() < 1.0e-5, "{centre:?}");
    // A place on the paving does not limit it.
    let place = Case { places: vec![quad(2.4, 0.0, 4.9, 4.9)], ..l() };
    assert_eq!(place.radii(&inner), [Some(1.0)]);
    let near = rect(5.3, 5.4, 6.0, 6.0);
    let walled = Case { walls: vec![near.clone()], ..l() };
    let beside = Case { other: vec![near.clone()], ..l() };
    let mut paved = l();
    paved.paving.push(near);
    paved.kinds.push(SiteSurfaceEdge::None);
    for case in [walled, beside, paved] {
        assert_eq!(case.radii(&inner), [Some(0.5)]);
    }
    let lot = Case { lot: Some(quad(-1.0, -1.0, 13.0, 5.7)), ..l() };
    assert_eq!(lot.with(corners_of).iter().find(|c| !c.outward).map(|c| (c.radius() * 10.0).round()), Some(7.0));
}

#[test]
fn paving_that_only_touches_a_fill_does_not_bound_it() {
    // A drive against a court with a pad on in the drive's line: the pad's corner lies on the
    // fill's, and its sides run on from both legs.
    let court = || vec![rect(0.0, 0.0, 6.0, 4.0), rect(-3.0, 4.0, 0.0, 12.0), rect(-3.0, 0.0, 0.0, 4.0)];
    // Paving that reaches 0.4 m along a leg, 1 cm into the wedge or flush with it.
    let sill = |into: f32| rect(0.4, 3.0, 3.0, 4.0 + into);
    for turn in 0..TURNS {
        let at = |p: &Vector2| PackSite::at(turn, *p);
        let radius = |paving: Vec<Vec<Vector2>>| {
            let case = Case::new(paving.iter().map(|p| p.iter().map(at).collect()).collect());
            case.radii(&[at(&v(0.0, 4.0))])
        };
        assert_eq!(radius(court()), [Some(1.0)], "heading {turn}");
        for (into, expected) in [(0.0, 1.0), (0.01, 0.4)] {
            let mut paving = court();
            paving.push(sill(into));
            let [Some(found)] = radius(paving)[..] else { panic!("sharp at heading {turn}") };
            assert!((found - expected).abs() < 2.0e-3, "{into} m at heading {turn}: {found}");
        }
    }
}

#[test]
fn a_drive_against_a_car_park_gets_two_fill_rings() {
    // The drive, of another edge kind, cannot draw the car park's paving.
    let mut case = drive_and_car_park();
    case.kinds[1] = SiteSurfaceEdge::Flush;
    let rings = case.rings();
    assert_eq!(rings.iter().map(|r| r.surface).collect::<Vec<_>>(), [0, 1, 0, 0]);
    // The drive's own corners lie at the car park and at the road, which it meets with a flare on
    // either side, each with its foot 2 cm under the road and 1 mm back.
    let radius = |i: usize| if [3, 7].contains(&i) { -1.0 } else { 0.0 };
    assert_eq!(rings[1].radii, (0..10).map(radius).collect::<Vec<f32>>());
    let right = [v(11.0, -6.0), v(11.999, -6.02), v(12.0, -6.0), v(11.0, -5.0), v(11.0, 0.0)];
    let left = [v(8.0, 0.0), v(8.0, -5.0), v(7.0, -6.0), v(7.001, -6.02)];
    let at = [&[v(8.0, -6.0)], &right[..], &left[..]].concat();
    assert!((0..10).all(|i| close(rings[1].points[i], at[i])), "{rings:?}");
    for (fill, x) in rings[2..].iter().zip([8.0, 11.0]) {
        assert_eq!(fill.radii, [-1.0, 0.0, 0.0]);
        assert!(close(fill.points[2], v(x, 0.0)), "{fill:?}");
        assert!(fill.points.iter().all(|p| p.y <= 1.0e-3 && !(8.01..10.99).contains(&p.x)));
        assert!(fill.runs(1).is_empty() && fill.runs(2).is_empty(), "the legs lie on paving");
    }
    // The paving under a fill is no edge: the drive's sides are bare from one fill to the other.
    let [run] = rings[1].runs(4) else { panic!("{rings:?}") };
    assert!(run[0].abs() < 1.0e-6 && (run[1] - 4.0).abs() < 1.0e-6, "{run:?}");
    assert!(rings[1].runs(0).is_empty() && rings[1].runs(5).is_empty());
}

#[test]
fn a_fill_at_a_surfaces_own_corner_is_part_of_its_ring() {
    // Both fills stand at the drive's corners, one side ends there and one starts. It draws them
    // as the earlier of the two, whatever it looks like, and as the later of two that look alike.
    for (first, kind) in [(true, SiteSurfaceEdge::Flush), (true, SiteSurfaceEdge::None), (false, SiteSurfaceEdge::None)] {
        let mut case = Case { road: None, ..drive_and_car_park() };
        case.kinds[1] = kind;
        if first {
            case.paving.reverse();
            case.kinds.reverse();
        }
        the_drive_draws_both_fills(case, usize::from(!first));
    }
}

fn the_drive_draws_both_fills(case: Case, drive: usize) {
    let rings = case.rings();
    assert_eq!(rings.iter().map(|r| r.surface).collect::<Vec<_>>(), [0, 1]);
    let mut radii = rings[drive].radii.clone();
    let first = (0..radii.len()).position(|i| radii[i] != 0.0).expect("an arc");
    radii.rotate_left(first);
    // The drive's inner end and the legs on either side of it are one side.
    assert_eq!(radii, [0.6, 0.0, 0.6, 0.0, -1.0, 0.0, -1.0, 0.0], "one side a fill");
    let bare = |ring: &OutlineRing| (0..ring.points.len()).filter(|&i| !ring.runs(i).is_empty()).count();
    assert_eq!(bare(&rings[drive]), 7, "the legs lie on paving: {rings:?}");
    for turn in 0..TURNS {
        let at = |p: &Vector2| PackSite::at(turn, *p);
        let placed = Case {
            paving: case.paving.iter().map(|p| p.iter().map(at).collect()).collect(),
            kinds: case.kinds.clone(),
            ..Case::new(Vec::new())
        };
        assert_eq!(placed.rings().len(), 2, "heading {turn}");
    }
}

// A drive and a walk 3.5 m apart on a street along z = 0, each 8 m long.
fn drive_and_walk() -> Case {
    Case {
        road: Some(quad(-50.0, 0.0, 50.0, 9.0)),
        lot: Some(quad(-6.0, -20.0, 9.0, 0.0)),
        ..Case::new(vec![rect(-3.0, -8.0, 0.0, 0.0), rect(3.5, -8.0, 4.7, 0.0)])
    }
}

#[test]
fn a_mouth_is_as_wide_as_the_street_leaves_it_room() {
    let feet = [v(-3.0, 0.0), v(0.0, 0.0), v(3.5, 0.0), v(4.7, 0.0)];
    let case = drive_and_walk;
    assert_eq!(case().radii(&feet), [Some(1.0); 4]);
    // The lot's side lines, carried on to the street, bound it; its front line does not.
    let close_by = Case { lot: Some(quad(-3.4, -20.0, 4.7, -2.0)), ..case() };
    assert_eq!(close_by.radii(&feet), [Some(0.4), Some(1.0), Some(1.0), None]);
    // The two that face each other share the street between them, by need.
    let mut near = case();
    near.paving[1] = rect(1.2, -8.0, 2.4, 0.0);
    let facing = [v(0.0, 0.0), v(1.2, 0.0)];
    assert_eq!(near.radii(&facing), [Some(0.6); 2]);
    near.walls = vec![rect(0.8, -0.9, 0.9, -0.1)];
    let [Some(drive), Some(walk)] = near.radii(&facing)[..] else { panic!() };
    assert!((walk - 0.316).abs() < 0.01 && (drive - 0.806).abs() < 0.01, "{drive} {walk}");
    // A neighbour's drive on the street takes no share: a flare goes up to it.
    let beside = Case { other: vec![rect(5.4, -8.0, 8.0, 0.0)], ..case() };
    assert_eq!(beside.radii(&feet), [Some(1.0), Some(1.0), Some(1.0), Some(0.7)]);
    // What stands beside the paving bounds it as it does any fill.
    let walled = Case { walls: vec![rect(-3.6, -0.5, -3.5, 0.0)], ..case() };
    assert_eq!(walled.radii(&feet)[0], Some(0.5));
    same_in_any_order(case);
    for turn in 0..TURNS {
        let at = |p: Vector2| PackSite::at(turn, p);
        let mut placed = case();
        placed.paving.iter_mut().flatten().for_each(|p| *p = at(*p));
        placed.road = placed.road.map(|road| road.map(at));
        placed.lot = placed.lot.map(|lot| lot.map(at));
        assert_eq!(placed.radii(&feet.map(at)), [Some(1.0); 4], "heading {turn}");
    }
}

#[test]
fn a_mouth_ends_where_the_streets_edge_bends_away() {
    // The street's edge as a chain of 0.4 m chords of a circle, the drive over its lowest point.
    let along = |radius: f64, bulge: f64| {
        let mut case = Case::new(vec![rect(-1.5, -8.0, 1.5, 0.6)]);
        let point = |k: i32| {
            let angle = 0.4 / radius * f64::from(k);
            v((radius * angle.sin()) as f32, (bulge * radius * (1.0 - angle.cos())) as f32)
        };
        case.seams = Some((-20..20).map(|k| [point(k), point(k + 1)]).collect());
        let corners = case.with(corners_of);
        let mouths: Vec<f64> = corners.iter().filter(|c| c.seam.is_some()).map(|c| c.cut(0)).collect();
        assert_eq!(mouths.len(), 2, "radius {radius}");
        assert!((mouths[0] - mouths[1]).abs() < 0.02, "{mouths:?}");
        mouths[0]
    };
    for bulge in [-1.0, 1.0] {
        assert!(along(1000.0, bulge) > 0.98);
        let tight = along(20.0, bulge);
        assert!((0.5..0.95).contains(&tight), "{tight} m along a street 20 m round");
        assert!(along(3.0, bulge) < 0.45, "a curb return");
    }
    // Slanted, the flare keeps its radius: longer on the blunt side and shorter on the other.
    for slant in [-0.4_f32, 0.4] {
        let mut case = Case::new(vec![vec![v(-1.5, -8.0), v(1.5, -8.0), v(1.5, 1.5 * slant), v(-1.5, -1.5 * slant)]]);
        case.road = Some([v(-50.0, -50.0 * slant), v(50.0, 50.0 * slant), v(50.0, 60.0), v(-50.0, 60.0)]);
        assert_eq!(case.radii(&[v(1.5, 1.5 * slant), v(-1.5, -1.5 * slant)]), [Some(1.0); 2]);
    }
}

#[test]
fn a_drive_that_runs_under_the_road_opens_at_its_edge() {
    let mut case = drive_and_walk();
    for p in case.paving.iter_mut().flatten().filter(|p| p.y == 0.0) {
        p.y = 0.1;
    }
    let feet = [v(-3.0, 0.0), v(0.0, 0.0), v(3.5, 0.0), v(4.7, 0.0)];
    assert_eq!(case.radii(&feet), [Some(1.0); 4]);
    assert_eq!(case.rings().len(), 6, "each flare a ring of its own");
}

#[test]
fn a_corner_at_a_wall_or_a_neighbours_paving_stays_sharp_and_opens_to_a_road() {
    let beside = quad(10.0, -5.0, 14.0, 11.0);
    let lot = || Case::new(vec![rect(0.0, 0.0, 10.0, 6.0)]);
    let corners = [v(0.0, 0.0), v(10.0, 0.0), v(10.0, 6.0), v(0.0, 6.0)];
    let walled = Case { walls: vec![beside.to_vec()], ..lot() };
    let paved = Case { other: vec![beside.to_vec()], ..lot() };
    for case in [walled, paved] {
        assert_eq!(case.radii(&corners), [Some(0.6), None, None, Some(0.6)]);
    }
    // To a road it opens in a flare, as far as the seam goes.
    let road = Case { road: Some(beside), ..lot() };
    assert_eq!(road.radii(&corners), [Some(0.6), Some(1.0), Some(1.0), Some(0.6)]);
    let short = Case { road: Some(quad(10.0, -0.5, 14.0, 6.4)), ..lot() };
    assert_eq!(short.radii(&corners), [Some(0.6), Some(0.5), Some(0.4), Some(0.6)]);
}

#[test]
fn a_side_with_no_bare_ground_beyond_has_no_fringe() {
    let beside = quad(10.0, -5.0, 14.0, 11.0);
    let lot = || Case::new(vec![rect(0.0, 0.0, 10.0, 6.0)]);
    let walled = Case { walls: vec![beside.to_vec()], ..lot() };
    let paved = Case { other: vec![beside.to_vec()], ..lot() };
    let at_a_road = Case { road: Some(beside), ..lot() };
    for case in [walled, paved, at_a_road] {
        let ring = &case.rings()[0];
        let n = ring.points.len();
        let on_line = |i: usize| (ring.points[i % n].x - 10.0).abs() < 1.0e-3;
        let sides: Vec<usize> = (0..n).filter(|&i| on_line(i) && on_line(i + 1)).collect();
        assert!(!sides.is_empty(), "{ring:?}");
        assert!(sides.iter().all(|&i| ring.runs(i).is_empty()), "{ring:?}");
    }
}

#[test]
fn a_kerb_is_a_hard_edge_and_its_corners_are_as_round() {
    let soft = drive_and_car_park().rings();
    let mut lot = drive_and_car_park();
    lot.kinds[0] = SiteSurfaceEdge::Kerb;
    let rings = lot.rings();
    let arcs = |rings: &[OutlineRing]| -> Vec<u32> {
        let mut arcs: Vec<u32> = (rings.iter().flat_map(|r| &r.radii)).map(|r| r.to_bits()).collect();
        arcs.retain(|&r| r != 0);
        arcs.sort_unstable();
        arcs
    };
    assert_eq!(arcs(&rings), arcs(&soft), "the kerb changes no radius");
    for ring in rings.iter().filter(|ring| ring.surface == 0) {
        let mut runs = (0..ring.points.len()).flat_map(|i| ring.runs(i));
        assert!(runs.all(|run| run[2] < 1.0e-6 && run[3] < 1.0e-6), "{rings:?}");
    }
    // The kerb goes round the fill of the corner between the two, a metre down the drive; from its
    // end the drive's fringe grows along half a metre.
    let side = (0..rings[1].points.len()).find(|&i| close(rings[1].points[i], v(11.0, -5.0))).unwrap();
    let runs = rings[1].runs(side);
    let end = runs.last().unwrap();
    assert!(end[3] < 0.01, "{runs:?}");
    assert!(runs.iter().any(|r| (r[1] - 3.5).abs() < 0.01 && r[3] == PAVED_SOFT_M), "{runs:?}");
    // The car park's own end at a road opens as a drive does, its kerb round the flares.
    let mut end = Case::new(vec![rect(0.0, 0.0, 10.0, 6.0)]);
    end.kinds[0] = SiteSurfaceEdge::Kerb;
    end.road = Some(quad(-9.0, -9.0, 19.0, 0.0));
    assert_eq!(end.radii(&[v(0.0, 0.0), v(10.0, 0.0)]), [Some(1.0); 2]);
    // A gap at a Driveway is soft, but for the kerb's two tapers.
    lot.driveways = vec![quad(14.0, 9.0, 18.0, 12.0)];
    let ring = &lot.rings()[0];
    let soft = |r: &&[f64; 4]| r[2] == PAVED_SOFT_M && r[3] == PAVED_SOFT_M;
    let gap: f64 = (0..ring.points.len()).flat_map(|i| ring.runs(i)).filter(soft).map(|r| r[1] - r[0]).sum();
    assert!((gap - 3.0).abs() < 0.05, "{gap} m of {ring:?}");
}

#[test]
fn the_fringe_thins_out_towards_a_wall() {
    // A walk from a house's wall, on paving and on gravel.
    for (material, full) in
        [(SiteSurfaceMaterial::Asphalt, PAVED_SOFT_M), (SiteSurfaceMaterial::Gravel, GRAVEL_SOFT_M)]
    {
        let mut walk = Case::new(vec![rect(0.0, 0.0, 1.5, 5.0)]);
        walk.material = material;
        walk.walls = vec![rect(-4.0, 5.0, 6.0, 9.0)];
        let ring = &walk.rings()[0];
        let side = (0..ring.points.len()).find(|&i| ring.runs(i).len() == 3).expect("three stretches");
        let runs = ring.runs(side);
        let length = ring.side_length(side);
        // It arrives at the wall or leaves it.
        let widths: Vec<f64> = runs.iter().flat_map(|r| [r[2], r[3]]).collect();
        let from_wall: Vec<f64> = (runs.iter().map(|r| length - r[0])).collect();
        if widths[0] > 0.0 {
            assert_eq!(widths, [full, full, full, 0.0, 0.0, 0.0]);
            assert!((from_wall[1] - 0.35).abs() < 1.0e-5 && (from_wall[2] - 0.1).abs() < 1.0e-5);
        } else {
            assert_eq!(widths, [0.0, 0.0, 0.0, full, full, full]);
        }
    }
}

#[test]
fn winding_and_surface_order_do_not_change_the_rings() {
    let paving = || {
        let mut paving = drive_and_car_park().paving;
        paving[0].extend([v(-4.0, 7.0), v(-4.0, 3.0), v(0.0, 3.0)]);
        paving
    };
    same_in_any_order(|| Case { paving: paving(), ..drive_and_car_park() });
}

// Whether the rings are the same for either winding and any order of a case's two surfaces.
fn same_in_any_order(case: impl Fn() -> Case) {
    let expected = as_drawn(&case().rings());
    for order in [false, true] {
        for reversed in 0..4 {
            let mut turned = case();
            for (i, polygon) in turned.paving.iter_mut().enumerate() {
                if reversed >> i & 1 == 1 {
                    polygon.reverse();
                }
            }
            if order {
                turned.paving.reverse();
            }
            assert_eq!(as_drawn(&turned.rings()), expected, "{order} {reversed}");
        }
    }
}

#[test]
fn slight_and_sharp_turns_stay_as_they_are() {
    // At the origin the outline turns by `turn` degrees.
    let wedge = |turn: f32| {
        let (sin, cos) = turn.to_radians().sin_cos();
        Case::new(vec![vec![
            v(-9.0, 0.0),
            v(0.0, 0.0),
            v(cos * 9.0, sin * 9.0),
            v(-9.0, 12.0),
        ]])
    };
    for (turn, rounded) in [(18.0, false), (22.0, true), (90.0, true), (145.0, true)] {
        let rings = wedge(turn).rings();
        assert_eq!(rings[0].points.contains(&v(0.0, 0.0)), !rounded, "{turn} degrees");
    }
    // An arc of 145 degrees is two chords, their joint on it.
    let ring = &wedge(145.0).rings()[0];
    let bent = (0..ring.points.len()).filter(|&i| ring.side_length(i) > 1.58 * f64::from(ring.radii[i]).abs());
    let joints = bent.filter(|&i| ring.radii[i] != 0.0).count();
    assert!(joints > 0);
    let chords: Vec<_> = ring.chords(FRAC_PI_2).collect();
    assert_eq!(chords.len(), ring.points.len() + joints);
    let on_an_arc = |p: &Vector2| {
        (0..ring.points.len()).filter_map(|i| Some((ring.centre(i)?, ring.radii[i]))).any(|(c, r)| {
            (to_f64(*p).distance(DVec2::from_array(c)) - f64::from(r)).abs() < 1.0e-5
        })
    };
    assert_eq!(chords.iter().filter(|p| !ring.points.contains(p) && on_an_arc(p)).count(), joints);
    let spike = vec![v(-9.0, 0.0), v(0.0, 0.0), v(-9.0, 4.0)];
    assert_eq!(Case::new(vec![spike]).radii(&[v(0.0, 0.0)]), [None]);
    // Paving with none but paving, walls and roads round it has no outline of its own.
    let mut enclosed = Case::new(vec![rect(0.0, 0.0, 4.0, 4.0)]);
    enclosed.road = Some(quad(-9.0, -9.0, 9.0, 9.0));
    assert_eq!(enclosed.with(rounded_outline), None);
}

// A lot, and each of its corners with the radius of the round it shows, 0 for a sharp one.
type Chosen = (&'static str, Case, Vec<([f32; 2], f64)>);

// Four lots of the installed packs as [`PackSite`] reads them (house_1 plot 5, house_4 plot 0,
// house_3_level_2 plot 1, restaurant_1), and the corners of theirs that were sharper than the
// pictures the look was chosen by: each with the radius of the round it shows, which for one of an
// S is what its distance to the drawn outline makes.
fn chosen_lots() -> [Chosen; 4] {
    let rects = |all: &[[f32; 4]]| all.iter().map(|&[a, b, c, d]| rect(a, b, c, d)).collect::<Vec<_>>();
    let ring = |points: &[[f32; 2]]| points.iter().map(|&[x, z]| v(x, z)).collect::<Vec<_>>();
    let lot = |[x0, z0, x1, z1]: [f32; 4]| (quad(x0, z0, x1, z1), quad(x0 - 20.0, z1, x1 + 20.0, z1 + 20.0));
    // Its paving and wall, then the Driveway, the place, the entrance walk and the lot's bounds.
    let home = |paving: &[[f32; 4]], wall: &[[f32; 2]], [driveway, place, walk, bounds]: [[f32; 4]; 4]| {
        let [a, b, c, d] = driveway;
        let [e, f, g, h] = place;
        Case {
            walls: vec![ring(wall)],
            driveways: vec![quad(a, b, c, d)],
            places: vec![quad(e, f, g, h)],
            walk: Some([v(walk[0], walk[1]), v(walk[2], walk[3])]),
            lot: Some(lot(bounds).0),
            road: Some(lot(bounds).1),
            ..Case::new(rects(paving))
        }
    };
    let house_1 = home(
        &[
            [-9.445, 5.33, -6.445, 10.08],
            [-9.445, -2.92, -6.445, 5.33],
            [-6.445, 2.08, -1.15, 5.33],
            [-2.95, 0.25, -1.75, 2.08],
            [-2.95, 5.33, -1.75, 10.08],
            [-0.495, -12.0, 0.705, -10.26],
            [-7.645, -13.2, 0.705, -12.0],
            [-7.645, -12.0, -6.445, -2.92],
        ],
        &[
            [3.9054, -10.26],
            [-6.0946, -10.26],
            [-6.0946, -2.26],
            [-3.2946, -2.26],
            [-3.2946, 0.34],
            [1.1054, 0.34],
            [1.1054, -2.26],
            [3.9054, -2.26],
        ],
        [
            [-9.445, 5.88, -6.445, 10.08],
            [-9.195, -2.92, -6.695, 2.08],
            [-2.35, 0.25, -2.35, 10.08],
            [-11.445, -15.0, 6.256, 10.08],
        ],
    );
    let house_4 = home(
        &[
            [5.091, 1.69, 8.091, 5.44],
            [5.091, -5.56, 8.091, 1.69],
            [2.091, -0.56, 5.091, 1.69],
            [-2.86, -2.66, 5.091, -1.46],
            [3.041, -13.0, 4.241, -11.26],
            [5.091, -14.2, 6.291, -5.56],
            [3.041, -14.2, 5.091, -13.0],
        ],
        &[
            [4.7408, -11.26],
            [-5.2592, -11.26],
            [-5.2592, -0.86],
            [-2.8592, -0.86],
            [-2.8592, -3.26],
            [4.7408, -3.26],
        ],
        [
            [5.091, 1.24, 8.091, 5.44],
            [5.341, -5.56, 7.841, -0.56],
            [-2.86, -2.06, -2.86, 5.44],
            [-7.61, -16.0, 10.091, 5.44],
        ],
    );
    let house_3 = home(
        &[
            [-7.72, 3.43, -4.72, 7.18],
            [-7.72, -3.82, -4.72, 3.43],
            [-4.72, 1.18, 0.06, 3.43],
            [-1.74, -0.42, -0.54, 1.18],
            [-1.74, 3.43, -0.54, 7.18],
            [0.51, -12.22, 1.71, -10.72],
            [-5.92, -13.42, 1.71, -12.22],
            [-5.92, -12.22, -4.72, -3.82],
        ],
        &[
            [-4.04, -10.72],
            [-4.04, -1.82],
            [-2.49, -1.82],
            [-2.49, -0.42],
            [0.21, -0.42],
            [0.21, -1.82],
            [3.76, -1.82],
            [3.76, -3.32],
            [4.56, -3.32],
            [4.56, -5.92],
            [3.76, -5.92],
            [3.76, -10.72],
        ],
        [
            [-7.72, 2.98, -4.72, 7.18],
            [-7.47, -3.82, -4.97, 1.18],
            [-1.14, -0.42, -1.14, 7.18],
            [-9.72, -15.22, 6.84, 7.18],
        ],
    );
    let mut paving = rects(&[
        [-8.45, 5.8, -3.95, 15.0],
        [-9.2, -12.1, -3.2, 5.8],
        [-14.2, -10.7, -9.2, 4.3],
        [-3.2, 4.2, 9.35, 5.8],
        [5.7, 3.8, 7.7, 4.2],
        [8.1, 3.8, 9.35, 4.2],
        [-3.2, -12.1, -1.9, 4.2],
        [-1.9, -12.1, 8.5, -11.1],
        [6.7, -11.1, 8.3, -10.2],
    ]);
    paving.push(ring(&[[0.3, 5.8], [7.7, 5.8], [7.7, 15.0], [5.7, 15.0], [5.7, 7.8], [0.3, 7.8]]));
    let mut walls = rects(&[[0.6, 6.59, 4.6, 7.11], [10.77, -10.9, 13.03, -10.46], [8.19, 0.85, 14.1, 3.8]]);
    walls.push(ring(&[[-1.9, -10.2], [-1.9, 3.8], [8.1, 3.8], [8.1, 0.8], [14.1, 0.8], [14.1, -10.2]]));
    let mut restaurant = Case {
        walls,
        driveways: vec![quad(-8.45, 8.7, -3.95, 15.0)],
        places: (0..6).map(|k| -10.7 + 2.5 * k as f32).map(|z| quad(-14.2, z, -9.2, z + 2.5)).collect(),
        walk: Some([v(6.7, 3.8), v(6.7, 15.0)]),
        lot: Some(lot([-15.0, -15.0, 15.0, 15.0]).0),
        road: Some(lot([-15.0, -15.0, 15.0, 15.0]).1),
        ..Case::new(paving)
    };
    restaurant.kinds[..3].fill(SiteSurfaceEdge::Kerb);
    [
        ("house_1", house_1, vec![
            ([-0.495, -12.0], 1.0),
            ([-7.645, -2.92], 1.0),
            ([-2.95, 2.08], 1.0),
            ([-1.75, 2.08], 0.464),
            ([-1.15, 2.08], 0.6),
            ([-6.445, 5.33], 1.0),
            ([-1.75, 5.33], 0.464),
            ([-1.15, 5.33], 0.6),
        ]),
        ("house_4", house_4, vec![([6.291, -5.56], 1.0), ([5.091, 1.69], 1.0)]),
        ("house_3_level_2", house_3, vec![
            ([0.51, -12.22], 1.0),
            ([-5.92, -3.82], 1.0),
            ([-1.74, 1.18], 1.0),
            ([-0.54, 1.18], 0.464),
            ([0.06, 1.18], 0.6),
            ([-4.72, 3.43], 1.0),
            ([-0.54, 3.43], 0.464),
            ([0.06, 3.43], 0.6),
        ]),
        ("restaurant_1", restaurant, vec![([6.7, -11.1], 0.9), ([7.7, 5.8], 1.0)]),
    ]
}

#[test]
fn the_chosen_lots_are_as_round_as_their_pictures() {
    let mut met = 0;
    for (name, case, expected) in chosen_lots() {
        let rings = case.rings();
        let corners = case.with(corners_of);
        for ([x, z], radius) in expected {
            let near = |c: &&Corner| c.at.distance(to_f64(v(x, z))) < 0.02;
            let corner = corners.iter().find(near).unwrap_or_else(|| panic!("{name}: no corner at {x}, {z}"));
            // From the rings alone: the corner's distance to the nearest arc whose sector faces it.
            let arcs = rings.iter().flat_map(|ring| {
                (0..ring.points.len()).filter(|&i| ring.radii[i] != 0.0).map(|i| Changed::of(ring, i))
            });
            let off = arcs.filter_map(|arc| {
                let [_, a, b] = arc.triangle.map(|p| p - arc.centre);
                let to_corner = corner.at - arc.centre;
                let turn = a.perp_dot(b);
                let within = a.perp_dot(to_corner) * turn >= 0.0 && to_corner.perp_dot(b) * turn >= 0.0;
                (within && to_corner.dot(a + b) > 0.0).then(|| (to_corner.length() - arc.radius).abs())
            });
            let shown = off.fold(f64::INFINITY, f64::min) / (1.0 / (corner.turn * 0.5).cos() - 1.0);
            println!("{name} ({x}, {z}): {shown:.3}, wanted {radius}");
            assert!((shown - radius).abs() < 0.01, "{name} ({x}, {z}): {shown} instead of {radius}");
            met += 1;
        }
    }
    assert_eq!(met, 20);
}

// The corners beside a kerb that stay sharp, each by its reason.
fn sharp_with_a_kerb(site: &EdgeSite<'_>, standing: Standing<'_>) -> Vec<String> {
    let wound = wound(site.surfaces);
    let surfaces = wound.as_deref().unwrap_or(site.surfaces);
    let Plan { runs, corners, .. } = runs_and_corners(&EdgeSite { surfaces, ..*site }, standing);
    let kerbed = |run: &usize| site.kinds[runs[*run].surface] == SiteSurfaceEdge::Kerb;
    let sharp = corners.iter().filter(|c| c.turn > 0.02 && c.runs.iter().any(kerbed));
    let named = sharp.filter_map(|corner| {
        let way = if corner.outward { "outward" } else { "inward" };
        let what = match corner.bend.err()? {
            Sharp::Standing => bounds(corner, site, standing),
            Sharp::Turn => format!("a turn of {:.0} degrees", corner.turn.to_degrees()),
            reason => format!("{reason:?}"),
        };
        Some(format!("KERBED, {way}, sharp: {what}"))
    });
    named.collect()
}

// What names the bound of a sharp corner: the kinds of thing that leave it less than the least arc.
fn bounds(corner: &Corner, site: &EdgeSite<'_>, standing: Standing<'_>) -> String {
    let least = corner.least_tangent();
    let near = |polygon: &[Vector2], flush: Flush| corner.distance_in_wedge(polygon, least, flush) < least;
    let mut names = Vec::new();
    if site.walls.iter().any(|wall| near(wall, Flush::Stands)) {
        names.push("a wall");
    }
    if corner.outward {
        if standing.on_paving.iter().any(|quad| near(quad, Flush::Stands)) {
            names.push("a place");
        }
        if site.driveways.iter().any(|quad| near(quad, Flush::Stands)) {
            names.push("a Driveway");
        }
        if site.entrance_walk.and_then(walk_strip).is_some_and(|strip| near(&strip, Flush::Stands)) {
            names.push("the walk");
        }
    } else {
        let paving = site.surfaces.iter().map(|s| &s.vertices_world[..]);
        if paving.chain(site.other_paving.iter().copied()).any(|p| near(p, Flush::Touches)) {
            names.push("paving");
        }
        let line = |lot: [Vector2; 4]| {
            let sides = (0..4).map(|i| segment_distance(corner.at, [lot[i], lot[(i + 1) % 4]].map(to_f64)));
            sides.fold(f64::INFINITY, f64::min)
        };
        if standing.lot.is_some_and(|lot| line(lot) < least) {
            names.push("the lot line");
        }
    }
    names.join(", ")
}

// The bare runs that end at the road's seam without a corner there.
fn unopened(site: &EdgeSite<'_>, standing: Standing<'_>) -> Vec<String> {
    let wound = wound(site.surfaces);
    let surfaces = wound.as_deref().unwrap_or(site.surfaces);
    let Plan { runs, corners, .. } = runs_and_corners(&EdgeSite { surfaces, ..*site }, standing);
    let mut out = Vec::new();
    for run in runs.iter().filter(|run| run.side != SEAM && run.to - run.from >= 0.3) {
        for end in [run.from, run.to].map(|s| run.start + run.along * s) {
            let on = |[a, b]: &[Vector2; 2]| {
                let across = (to_f64(*b) - to_f64(*a)).normalize().perp_dot(run.along).abs() > 0.35;
                across && segment_distance(end, [*a, *b].map(to_f64)) < 0.02
            };
            if site.road_seams.iter().any(on) && !corners.iter().any(|c| c.at.distance(end) < 0.02) {
                out.push(format!("no corner where a side meets the road at {end:?}"));
            }
        }
    }
    out
}

// What became of the corners of one kind of site, and its assets' ground.
#[derive(Default)]
struct Census {
    sites: usize,
    // what stood on the paving, and the quads of the lanes over it
    things: usize,
    lanes: usize,
    corners: BTreeMap<String, usize>,
    // the inward corners sharp for what does not reach into them
    touched: usize,
    kink: f64,
    stretches: usize,
    sides: usize,
    ground: Vec<String>,
    wrong: Vec<String>,
    // the kerbs at the first turn: stretches, pieces of curves, ends at a road, metres left out
    kerbs: (usize, usize, usize, f64),
    // the most a curve's piece lies off its arc, a joint turns and opens, at every turn
    worst: [f64; 3],
}

impl Census {
    fn add(&mut self, site: &PackSite) {
        // T2, T3 at every heading, and the same corners rounded alike at each.
        let mut first = Vec::new();
        for turn in 0..TURNS {
            let placed = site.placed(turn);
            placed.with(|edges, standing| {
                let checked = check(edges, standing, &placed.lanes);
                let here = |what: String| format!("{} at turn {turn}: {what}", site.name);
                self.wrong.extend(checked.wrong.into_iter().map(here));
                let corners = corners_of(edges, standing);
                self.wrong.extend(unopened(edges, standing).into_iter().map(here));
                let kerbs = check_edges(edges, standing);
                self.wrong.extend(kerbs.wrong.into_iter().map(here));
                if site.home && kerbs.stretches != 0 {
                    self.wrong.push(here("a kerb on a home".to_owned()));
                }
                let worst = [kerbs.sag_m, kerbs.turn_deg, kerbs.gap_m];
                self.worst = std::array::from_fn(|i| self.worst[i].max(worst[i]));
                let rounded: Vec<(DVec2, bool, f64)> = (corners.iter())
                    .filter(|c| c.bend.is_ok())
                    .map(|c| (c.at, c.outward, c.radius()))
                    .collect();
                if turn == 0 {
                    self.kink = self.kink.max(checked.kink);
                    self.kerbs.0 += kerbs.stretches;
                    self.kerbs.1 += kerbs.curved;
                    self.kerbs.2 += kerbs.at_road;
                    self.kerbs.3 += kerbs.left_out_m;
                    self.ground.push(format!(
                        "{} {}: {} arcs, {} leaning, {:.2} m2 lost, {:.2} m2 gained",
                        site.name,
                        if site.home { "(home)" } else { "" },
                        checked.arcs,
                        checked.leaning,
                        checked.lost,
                        checked.gained
                    ));
                    self.touched += corners.iter().filter(|c| only_touched(c, edges, standing)).count();
                    for corner in corners.iter().filter(|c| c.turn > 0.02) {
                        let way = if corner.outward { "outward" } else { "inward" };
                        let made = match (corner.vertex, corner.seam) {
                            (Some(_), _) => "",
                            (None, Some(_)) => " at a road",
                            (None, None) => " of two surfaces",
                        };
                        let became = match corner.bend {
                            Ok(_) if corner.radius() > 0.599 => "full or 0.6 m and more".to_owned(),
                            Ok(_) => "smaller".to_owned(),
                            Err(reason) => format!("sharp, {reason:?}"),
                        };
                        *self.corners.entry(format!("{way}{made}: {became}")).or_default() += 1;
                    }
                    for why in sharp_with_a_kerb(edges, standing) {
                        *self.corners.entry(why).or_default() += 1;
                    }
                    for ring in rounded_outline(edges, standing).into_iter().flatten() {
                        self.sides += ring.points.len();
                        self.stretches += ring.runs.len();
                    }
                    self.sites += 1;
                    self.things += standing.on_paving.len() + edges.driveways.len();
                    self.lanes += placed.lanes.len();
                    first = rounded;
                    return;
                }
                let same = |(at, outward, radius): &(DVec2, bool, f64)| {
                    let at = to_f64(PackSite::at(turn, to_f32(*at)));
                    (rounded.iter()).any(|(p, o, r)| {
                        p.distance(at) < 0.01 && o == outward && (r - radius).abs() < 0.01
                    })
                };
                let other: Vec<_> = first.iter().filter(|corner| !same(corner)).collect();
                if first.len() != rounded.len() || !other.is_empty() {
                    let counts = [rounded.len(), first.len()];
                    self.wrong.push(here(format!("rounds {counts:?} corners, not alike {other:?}")));
                }
            });
        }
    }

    fn print(&self, title: &str) {
        println!(
            "{title}: {} sites, {} things, {} lane quads, {} sides, {} bare stretches, \
             largest kink {:.1e} rad, {} wrong",
            self.sites,
            self.things,
            self.lanes,
            self.sides,
            self.stretches,
            self.kink,
            self.wrong.len()
        );
        for (what, count) in &self.corners {
            println!("  {count:6} {what}");
        }
        println!("  {:6} sharp by paving that only touches", self.touched);
        println!(
            "  kerbs: {} stretches, {} of them on arcs, {} ends at a road, {:.2} m left out; at most {:.2} mm \
             off an arc, {:.2} degrees and {:.2} mm at a joint",
            self.kerbs.0,
            self.kerbs.1,
            self.kerbs.2,
            self.kerbs.3,
            self.worst[0] * 1000.0,
            self.worst[1],
            self.worst[2] * 1000.0
        );
        self.ground.iter().for_each(|line| println!("  {line}"));
        self.wrong.iter().take(400).for_each(|line| println!("  WRONG {line}"));
    }
}

// The authored sites of the packs in `mods`, and the generated ones.
fn census(mods: &Path) -> [Census; 2] {
    let mut census = [Census::default(), Census::default()];
    for site in pack_sites(mods) {
        census[usize::from(site.generated)].add(&site);
    }
    census
}

#[test]
fn no_ground_is_lost_on_the_bundled_packs() {
    let bundled = concat!(env!("CARGO_MANIFEST_DIR"), "/../../godot/bootstrap/mods");
    let [authored, _] = census(Path::new(bundled));
    authored.print("bundled");
    assert!(authored.sites >= 8 && authored.things > 0 && authored.lanes > 0, "nothing was read");
    assert!(authored.wrong.is_empty(), "{:?}", authored.wrong);
    assert_eq!(authored.touched, 0);
    assert!(authored.kink < 1.0e-3, "{} rad", authored.kink);
}

#[test]
#[ignore = "record: PAVING_MODS=<folder of packs> cargo test --lib no_ground_is_lost_on_given_packs -- --ignored --nocapture"]
fn no_ground_is_lost_on_given_packs() {
    let mods = std::env::var_os("PAVING_MODS").expect("PAVING_MODS names a folder of packs");
    let [authored, generated] = census(Path::new(&mods));
    authored.print("authored");
    generated.print("generated");
    assert!(authored.wrong.is_empty() && generated.wrong.is_empty());
    assert_eq!(authored.touched + generated.touched, 0);
    assert!(authored.kink.max(generated.kink) < 1.0e-3, "{} and {} rad", authored.kink, generated.kink);
}

// The kerb rows of every pack site at every turn, on level and on tilted ground, as one hash a
// kind of site: a change of the planner that must not move a kerb gives the same two.
#[test]
#[ignore = "record: PAVING_MODS=<folder of packs> cargo test --lib record_the_packs_kerb_rows -- --ignored --nocapture"]
fn record_the_packs_kerb_rows() {
    use super::super::edging::{STRIDE, edge_rows, plan_edges};
    use crate::simulation::parcels::hash::fnv1a;
    let mods = std::env::var_os("PAVING_MODS").expect("PAVING_MODS names a folder of packs");
    let packs = pack_sites(Path::new(&mods));
    for generated in [false, true] {
        let (mut bytes, mut stretches, mut sites) = (Vec::new(), 0, 0);
        for site in packs.iter().filter(|s| s.generated == generated) {
            sites += 1;
            for turn in 0..TURNS {
                let planned = site.placed(turn).with(plan_edges);
                stretches += planned.len();
                for tilt in [0.0, 0.07] {
                    let mut rows = Vec::new();
                    let height = |_, x: f32, z: f32| (x * 0.6).sin() * tilt + z * tilt;
                    edge_rows(&planned, height, |_| false, &mut rows);
                    bytes.extend(rows.iter().flat_map(|f| f.to_bits().to_le_bytes()));
                }
            }
        }
        println!(
            "generated {generated}: {sites} sites, {stretches} stretches, {} rows, hash {:016x}",
            bytes.len() / 4 / STRIDE,
            fnv1a(&bytes)
        );
    }
}
