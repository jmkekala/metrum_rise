// SPDX-License-Identifier: GPL-3.0-or-later

//! The rounded outline's rules on hand-made sites and its properties on packs (`RENDER-108`).

use super::super::edging::crossing;
use super::super::paving_pack::{PackSite, TURNS, pack_sites};
use super::*;
use crate::assets::SiteSurfaceMaterial;
use std::collections::BTreeMap;
use std::path::Path;

fn v(x: f32, z: f32) -> Vector2 {
    Vector2::new(x, z)
}

fn rect(x0: f32, z0: f32, x1: f32, z1: f32) -> Vec<Vector2> {
    vec![v(x0, z0), v(x1, z0), v(x1, z1), v(x0, z1)]
}

fn quad(x0: f32, z0: f32, x1: f32, z1: f32) -> [Vector2; 4] {
    [v(x0, z0), v(x1, z0), v(x1, z1), v(x0, z1)]
}

fn close(a: Vector2, b: Vector2) -> bool {
    a.distance_to(b) < 1.0e-3
}

#[derive(Default)]
struct Case {
    paving: Vec<Vec<Vector2>>,
    kinds: Vec<SiteSurfaceEdge>,
    other: Vec<Vec<Vector2>>,
    walls: Vec<Vec<Vector2>>,
    road: Option<[Vector2; 4]>,
    places: Vec<[Vector2; 4]>,
}

impl Case {
    fn new(paving: Vec<Vec<Vector2>>) -> Self {
        let kinds = vec![SiteSurfaceEdge::Kerb; paving.len()];
        Self {
            paving,
            kinds,
            ..Default::default()
        }
    }

    fn with<T>(&self, f: impl FnOnce(&EdgeSite<'_>) -> T) -> T {
        let surfaces: Vec<BuildingSiteSurfaceClient> = (self.paving.iter())
            .map(|polygon| BuildingSiteSurfaceClient {
                material: SiteSurfaceMaterial::Asphalt,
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
            .collect();
        f(&EdgeSite {
            surfaces: &surfaces,
            kinds: &self.kinds,
            other_paving: &other,
            walls: &walls,
            driveways: &[],
            entrance_walk: None,
            road_seams: &seams,
            on_road: &move |p| road.is_some_and(|r| point_in_polygon_slice(p, &r)),
        })
    }

    // The rings, each checked as every ring must be.
    fn rings(&self) -> Option<Vec<OutlineRing>> {
        self.with(|site| {
            check(site, &self.places);
            rounded_outline(site, &self.places)
        })
    }

    // The radii of the corners at `points`, none for a sharp one.
    fn radii(&self, points: &[Vector2]) -> Vec<Option<f32>> {
        self.with(|site| {
            let corners = bare_corners(site, &self.places);
            let at = |p: &Vector2| corners.iter().find(|c| c.at.distance_to(*p) < 0.01);
            points
                .iter()
                .map(|p| at(p).and_then(|c| c.radius.ok()))
                .collect()
        })
    }
}

#[test]
fn a_probe_along_a_wall_keeps_the_runs_past_both_ends_at_every_heading() {
    for turn in 0..TURNS {
        let at = |p| PackSite::at(turn, p);
        let mut case = Case::new(vec![
            rect(17.05, -25.0, 32.0, 25.0).into_iter().map(at).collect()
        ]);
        case.walls = vec![rect(-41.0, -22.0, 17.0, 8.0).into_iter().map(at).collect()];
        assert_eq!(
            case.radii(&[at(v(17.05, -25.0)), at(v(17.05, 25.0))]),
            [Some(WIDE_RADIUS_M); 2],
            "heading {turn}",
        );
    }
}

#[test]
fn a_radius_at_its_lower_bound_survives_every_heading() {
    for turn in 0..TURNS {
        let at = |p| PackSite::at(turn, p);
        let corner = at(v(2.5, 5.0));
        let end = |point, arrives| {
            let run = at(point) - corner;
            RunEnd {
                surface: 0,
                vertex: None,
                point: corner,
                along: run.normalized(),
                length: run.length(),
                arrives,
            }
        };
        let runs = [end(v(1.62, 5.0), true), end(v(2.5, -4.0), false)];
        let (before, after) = (-runs[0].along, runs[1].along);
        let corner = Corner {
            at: corner,
            runs,
            outward: false,
            turn: before.angle_to(after).abs(),
            radius: Err(Sharp::ShortRun),
        };
        let radius = allowed_radius(&corner, &[], &[]).expect("a radius at every heading");
        assert!((radius - (LEAST_RADIUS_M - RADIUS_SLACK_M)).abs() < 0.0001);
    }
}

// The corners of the car park with a drive, a road along the drive's far end.
fn drive_and_car_park() -> Case {
    Case {
        road: Some(quad(-50.0, -20.0, 50.0, -6.0)),
        ..Case::new(vec![rect(0.0, 0.0, 20.0, 10.0), rect(8.0, -6.0, 11.0, 0.0)])
    }
}

// The rings as a set: each from its smallest point on, sorted.
fn as_set(rings: &[OutlineRing]) -> Vec<Vec<(u32, u32, u32)>> {
    let mut set: Vec<Vec<(u32, u32, u32)>> = (rings.iter())
        .map(|ring| {
            let mut sides: Vec<(u32, u32, u32)> = (ring.points.iter().zip(&ring.radii))
                .map(|(p, r)| (p.x.to_bits(), p.y.to_bits(), r.to_bits()))
                .collect();
            let first = (0..sides.len()).min_by_key(|&i| sides[i]).expect("a side");
            sides.rotate_left(first);
            sides
        })
        .collect();
    set.sort();
    set
}

// What holds of every site's outline: each ring simple and counter-clockwise, its radii one a
// side; an outward corner's points in its authored polygon and on the arc; a cut never past the
// kerb's outer face nor its paving side; what an arc changes within its radius of the corner (its
// tangent points' distance past a right angle); 0.3 m straight between two arcs of a run.
fn check(site: &EdgeSite<'_>, places: &[[Vector2; 4]]) {
    let Some(rings) = rounded_outline(site, places) else {
        return;
    };
    for ring in &rings {
        assert_eq!(ring.points.len(), ring.radii.len());
        assert!(twice_area(&ring.points) > 0.0, "{ring:?}");
        assert!(is_simple(&ring.points), "{ring:?}");
    }
    let wound = wound(site.surfaces);
    let site = EdgeSite {
        surfaces: wound.as_deref().unwrap_or(site.surfaces),
        ..*site
    };
    let corners = bare_corners(&site, places);
    let mut tangents: Vec<(RunEnd, f32)> = Vec::new();
    for corner in &corners {
        let Ok(radius) = corner.radius else { continue };
        let mut arc = OutlineRing {
            surface: 0,
            points: Vec::new(),
            radii: Vec::new(),
        };
        arc_points(corner, radius, &mut arc);
        let tangent = radius * (corner.turn * 0.5).tan();
        tangents.extend(corner.runs.map(|run| (run, tangent)));
        let [a, b] = corner.runs.map(|run| run.along);
        let centre = corner.at + (a + b).normalized() * (radius / (corner.turn * 0.5).cos());
        for pair in arc.points.windows(2) {
            for k in 0..=16 {
                let p = pair[0] + (pair[1] - pair[0]) * (k as f32 / 16.0);
                let from = p.distance_to(centre) - radius;
                let hidden = if corner.outward {
                    -KERB_WIDTH_M..=0.0
                } else {
                    0.0..=KERB_WIDTH_M
                };
                assert!(
                    (hidden.start() - 1.0e-3..=hidden.end() + 1.0e-3).contains(&from),
                    "a cut {from} m off an arc of {radius} m, outward {}",
                    corner.outward
                );
                assert!(p.distance_to(corner.at) <= radius.max(tangent) + 1.0e-3);
                if let Some((surface, _)) = corner.vertex().filter(|_| corner.outward) {
                    let polygon = &site.surfaces[surface].vertices_world;
                    assert!(
                        distance_to(p, polygon) < 1.0e-3,
                        "an outward arc leaves its polygon"
                    );
                }
            }
        }
    }
    for (i, (a, ta)) in tangents.iter().enumerate() {
        for (b, tb) in &tangents[i + 1..] {
            let between = b.point - a.point;
            let facing = a.surface == b.surface
                && a.along.dot(b.along) < -0.9999
                && between.cross(a.along).abs() < 1.0e-2
                && between.dot(a.along) > 0.0;
            assert!(!facing || between.length() - ta - tb > MIN_STRETCH_M - 0.02);
        }
    }
}

fn is_simple(points: &[Vector2]) -> bool {
    let n = points.len();
    let side = |i: usize| (points[i], points[(i + 1) % n]);
    (0..n).all(|i| {
        (i + 2..n).filter(|&j| (j + 1) % n != i).all(|j| {
            let ((a, b), (c, d)) = (side(i), side(j));
            crossing(a, b, c, d).is_none()
        })
    })
}

#[test]
fn a_rectangle_gets_two_cuts_a_corner_on_the_arc() {
    let rings = Case::new(vec![rect(0.0, 0.0, 10.0, 6.0)]).rings().unwrap();
    let [ring] = &rings[..] else {
        panic!("{rings:?}")
    };
    assert_eq!(ring.radii, [1.0, 1.0, 0.0].repeat(4));
    let middle = 1.0 - std::f32::consts::FRAC_1_SQRT_2;
    for (point, expected) in ring
        .points
        .iter()
        .zip([v(0.0, 1.0), v(middle, middle), v(1.0, 0.0)])
    {
        assert!(close(*point, expected), "{point:?}");
    }
    assert!(ring.points[0].distance_to(ring.points[1]) > 0.7);
}

#[test]
fn a_wall_bounds_the_radius_without_blocking_a_bare_run() {
    let mut lot = Case::new(vec![rect(0.0, 0.0, 10.0, 6.0)]);
    lot.walls.push(rect(0.4, 0.0, 0.6, 0.1));
    let corner = [v(0.0, 0.0)];
    assert_eq!(lot.radii(&corner), [Some(0.4)]);
    lot.walls.push(rect(0.2, 0.0, 0.3, 0.1));
    assert_eq!(lot.radii(&corner), [None]);
}

#[test]
fn a_parking_place_does_not_limit_an_inward_fill() {
    let mut lot = drive_and_car_park();
    lot.places.push(quad(7.95, 0.0, 8.5, 0.5));
    assert_eq!(lot.radii(&[v(8.0, 0.0), v(11.0, 0.0)]), [Some(1.0); 2]);
    assert_eq!(lot.rings().unwrap().len(), 4);
}

#[test]
fn the_inward_corner_of_an_l_takes_one_tangent() {
    let l = vec![
        v(0.0, 0.0),
        v(12.0, 0.0),
        v(12.0, 5.0),
        v(5.0, 5.0),
        v(5.0, 12.0),
        v(0.0, 12.0),
    ];
    let rings = Case::new(vec![l]).rings().unwrap();
    let [ring] = &rings[..] else {
        panic!("{rings:?}")
    };
    assert_eq!(ring.points.len(), 5 * 3 + 2);
    let cut = ring
        .radii
        .iter()
        .position(|&r| r < 0.0)
        .expect("the inward arc");
    assert_eq!(ring.radii[cut], -1.0);
    let leg = 1.0 - (22.5_f32).to_radians().tan();
    assert!(
        close(ring.points[cut], v(5.0 + leg, 5.0)),
        "{:?}",
        ring.points[cut]
    );
    assert!(close(ring.points[cut + 1], v(5.0, 5.0 + leg)));
    // It touches the arc about (6, 6) at its middle.
    let middle = (ring.points[cut] + ring.points[cut + 1]) * 0.5;
    assert!((middle.distance_to(v(6.0, 6.0)) - 1.0).abs() < 1.0e-3);
}

#[test]
fn a_drive_against_a_car_park_gets_two_fill_rings() {
    let rings = drive_and_car_park().rings().unwrap();
    assert_eq!(
        rings.iter().map(|r| r.surface).collect::<Vec<_>>(),
        [0, 1, 0, 0]
    );
    // The drive's own corners lie at the car park and at the road.
    assert_eq!(rings[1].radii, [0.0; 4]);
    for (fill, x) in rings[2..].iter().zip([8.0, 11.0]) {
        assert_eq!(fill.points.len(), 3);
        assert_eq!(fill.radii, [-1.0, 0.0, 0.0]);
        assert!(close(fill.points[2], v(x, 0.0)), "{fill:?}");
        assert!(
            fill.points
                .iter()
                .all(|p| p.y <= 1.0e-3 && !(8.01..10.99).contains(&p.x))
        );
    }
}

#[test]
fn a_corner_at_a_wall_a_neighbours_paving_or_a_road_stays_sharp() {
    let beside = quad(10.0, -5.0, 14.0, 11.0);
    let lot = || Case::new(vec![rect(0.0, 0.0, 10.0, 6.0)]);
    let cases = [
        Case {
            walls: vec![beside.to_vec()],
            ..lot()
        },
        Case {
            other: vec![beside.to_vec()],
            ..lot()
        },
        Case {
            road: Some(beside),
            ..lot()
        },
    ];
    for case in cases {
        case.rings();
        let radii = case.radii(&[v(0.0, 0.0), v(10.0, 0.0), v(10.0, 6.0), v(0.0, 6.0)]);
        assert_eq!(radii, [Some(1.0), None, None, Some(1.0)]);
    }
}

#[test]
fn a_short_side_and_a_parking_place_make_the_radius_small_or_none() {
    let ends = |width: f32| [v(0.0, 0.0), v(width, 0.0)];
    for (width, radius) in [(3.0, 1.0), (2.9, 0.5), (1.5, 0.5), (1.2, 0.4), (0.9, 0.3)] {
        let walk = Case::new(vec![rect(0.0, 0.0, width, 8.0)]);
        walk.rings();
        for found in walk.radii(&ends(width)) {
            assert!(
                (found.unwrap() - radius).abs() < 1.0e-3,
                "{width} m wide: {found:?}"
            );
        }
    }
    let narrow = Case::new(vec![rect(0.0, 0.0, 0.8, 8.0)]);
    assert_eq!(narrow.rings(), None);
    // A place 0.4 m off the corner, one in it, one well away.
    for (place, radius) in [
        (quad(0.4, 0.0, 3.0, 5.0), Some(0.4)),
        (quad(0.0, 0.0, 2.5, 5.0), None),
        (quad(0.2, 0.0, 2.5, 5.0), None),
        (quad(2.0, 0.0, 4.5, 5.0), Some(1.0)),
    ] {
        let lot = Case {
            places: vec![place],
            ..Case::new(vec![rect(0.0, 0.0, 10.0, 8.0)])
        };
        lot.rings();
        let found = lot.radii(&[v(0.0, 0.0)])[0];
        assert_eq!(found.is_some(), radius.is_some());
        assert!(
            (found.unwrap_or(0.0) - radius.unwrap_or(0.0)).abs() < 1.0e-3,
            "{found:?}"
        );
    }
}

#[test]
fn winding_and_surface_order_do_not_change_the_rings() {
    let mut case = drive_and_car_park();
    case.paving[0].extend([v(-4.0, 7.0), v(-4.0, 3.0), v(0.0, 3.0)]);
    let expected = as_set(&case.rings().unwrap());
    for order in [false, true] {
        for reversed in 0..4 {
            let mut turned = drive_and_car_park();
            turned.paving = case.paving.clone();
            for (i, polygon) in turned.paving.iter_mut().enumerate() {
                if reversed >> i & 1 == 1 {
                    polygon.reverse();
                }
            }
            if order {
                turned.paving.reverse();
            }
            assert_eq!(
                as_set(&turned.rings().unwrap()),
                expected,
                "{order} {reversed}"
            );
        }
    }
}

#[test]
fn slight_and_sharp_turns_and_paving_without_an_edge_stay_as_they_are() {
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
        let case = wedge(turn);
        let rings = case.rings().expect("the other corners");
        assert_eq!(
            rings[0].points.contains(&v(0.0, 0.0)),
            !rounded,
            "{turn} degrees"
        );
    }
    let spike = vec![v(-9.0, 0.0), v(0.0, 0.0), v(-9.0, 4.0)];
    assert_eq!(Case::new(vec![spike]).radii(&[v(0.0, 0.0)]), [None]);
    let mut bare = drive_and_car_park();
    bare.kinds = vec![SiteSurfaceEdge::None; 2];
    assert_eq!(bare.rings(), None);
    // A drive with a kerb against a car park without one: neither the fill nor the park's corners.
    bare.kinds[1] = SiteSurfaceEdge::Kerb;
    assert_eq!(bare.rings(), None);
}

// The triangle an arc changes, drawn in by 2 cm, meets `polygon`.
fn changes_under(corner: &Corner, tangent: f32, polygon: &[Vector2]) -> bool {
    let [a, b] = corner.runs.map(|run| corner.at + run.along * tangent);
    let middle = (corner.at + a + b) / 3.0;
    let inner = [corner.at, a, b].map(|p| p + (middle - p).normalized() * 0.02);
    inner.iter().any(|&p| point_in_polygon_slice(p, polygon))
        || polygon.iter().any(|&p| point_in_polygon_slice(p, &inner))
        || (0..3).any(|i| {
            (0..polygon.len()).any(|j| {
                let (c, d) = (polygon[j], polygon[(j + 1) % polygon.len()]);
                crossing(inner[i], inner[(i + 1) % 3], c, d).is_some()
            })
        })
}

// The corners of one kind of site by what became of them, and the edges its sites gained.
#[derive(Default)]
struct Census {
    sites: usize,
    corners: BTreeMap<String, usize>,
    sides: usize,
    edges: Vec<SiteEdges>,
    odd: Vec<String>,
}

struct SiteEdges {
    name: String,
    sides: usize,
    gained: usize,
    rounded: bool,
    wall_or_road: usize,
}

impl Census {
    fn count(&mut self, what: String) {
        *self.corners.entry(what).or_default() += 1;
    }

    fn add(&mut self, name: &str, site: &EdgeSite<'_>, places: &[[Vector2; 4]]) {
        let wound = wound(site.surfaces);
        let site = &EdgeSite {
            surfaces: wound.as_deref().unwrap_or(site.surfaces),
            ..*site
        };
        let corners = bare_corners(site, places);
        let way = |outward: bool| if outward { "outward" } else { "inward" };
        for corner in corners.iter().filter(|c| c.turn > 0.02) {
            let made = if corner.vertex().is_some() {
                ""
            } else {
                " of two surfaces"
            };
            let became = match corner.radius {
                Ok(WIDE_RADIUS_M) => "1.0 m".to_owned(),
                Ok(_) => "small".to_owned(),
                Err(reason) => format!("sharp, {reason:?}"),
            };
            self.count(format!("{}{made}: {became}", way(corner.outward)));
            if corner.radius == Err(Sharp::TwoSurfaces) {
                self.odd.push(format!(
                    "{name}: outward of two surfaces at {:?}",
                    corner.at
                ));
            }
            let Ok(radius) = corner.radius else { continue };
            if corner.turn > 1.6 {
                self.count(format!(
                    "({} over a right angle, rounded)",
                    way(corner.outward)
                ));
            }
            let tangent = radius * (corner.turn * 0.5).tan();
            for wall in site.walls {
                if changes_under(corner, tangent, wall) {
                    self.count(format!("({}, rounded at a wall)", way(corner.outward)));
                    self.odd.push(format!(
                        "{name}: a wall {:.2} m from the {} corner at {:?}, radius {radius}, tangent {tangent}",
                        distance_to(corner.at, wall), way(corner.outward), corner.at
                    ));
                }
            }
            for (i, surface) in site.surfaces.iter().enumerate() {
                let own = corner.runs.iter().any(|run| run.surface == i);
                if !own && changes_under(corner, tangent, &surface.vertices_world) {
                    self.odd.push(format!(
                        "{name}: other paving in the arc at {:?}",
                        corner.at
                    ));
                }
            }
        }
        // The polygons' corners no two bare runs reach, by what lies there.
        let without_walls = bare_corners(
            &EdgeSite {
                walls: &[],
                ..*site
            },
            places,
        );
        let no_road = |_: Vector2| false;
        let without_road = bare_corners(
            &EdgeSite {
                road_seams: &[],
                on_road: &no_road,
                ..*site
            },
            places,
        );
        let ends = run_ends(site);
        let kept = |e: &&RunEnd| e.length >= MIN_STRETCH_M;
        let mut wall_or_road = 0;
        for (i, polygon) in site.surfaces.iter().map(|s| &s.vertices_world).enumerate() {
            for (k, &at) in polygon.iter().enumerate() {
                let n = polygon.len();
                let turn = (at - polygon[(k + n - 1) % n]).angle_to(polygon[(k + 1) % n] - at);
                let reached = |found: &[Corner]| found.iter().any(|c| c.vertex() == Some((i, k)));
                if turn.abs() < 0.02 || reached(&corners) {
                    continue;
                }
                let here = |e: &&RunEnd| e.point.distance_to(at) <= CORNER_EPS_M;
                let several = ends.iter().filter(kept).filter(here).count();
                let own = |e: &&RunEnd| (e.surface, e.vertex) == (i, Some(k));
                let beside = if several > 2 {
                    self.odd
                        .push(format!("{name}: {several} bare runs end at {at:?}"));
                    "several runs"
                } else if ends.iter().filter(own).count() == 2 {
                    "a run under 0.3 m"
                } else if reached(&without_walls) {
                    "at a wall"
                } else if reached(&without_road) {
                    "at the road"
                } else {
                    "at other paving"
                };
                wall_or_road += usize::from(matches!(beside, "at a wall" | "at the road"));
                self.count(format!("{}: sharp, {beside}", way(turn > 0.0)));
            }
        }
        let sides: usize = site.surfaces.iter().map(|s| s.vertices_world.len()).sum();
        let drawn = rounded_outline(site, places).map_or(sides, |rings| {
            rings.iter().map(|ring| ring.points.len()).sum()
        });
        self.sites += 1;
        self.sides += sides;
        self.edges.push(SiteEdges {
            name: name.to_owned(),
            sides,
            gained: drawn - sides,
            rounded: corners.iter().any(|c| c.radius.is_ok()),
            wall_or_road,
        });
    }

    fn print(&self, title: &str) {
        let gained: usize = self.edges.iter().map(|site| site.gained).sum();
        let most = self.edges.iter().map(|site| (site.gained, &site.name)).max();
        println!(
            "{title}: {} sites, {} sides, {gained} edges gained, {:.1} a site, most {:?}",
            self.sites,
            self.sides,
            gained as f32 / self.sites.max(1) as f32,
            most
        );
        for (what, count) in &self.corners {
            println!("  {count:6} {what}");
        }
        println!("  {} odd", self.odd.len());
        for odd in self.odd.iter().take(400) {
            println!("    {odd}");
        }
    }
}

// Every property at every turn, and the same corners rounded alike at each.
fn check_packs(mods: &Path) -> [Census; 2] {
    let mut census = [Census::default(), Census::default()];
    for site in pack_sites(mods) {
        let rounded = |turn: usize| {
            site.placed(turn).with(|edges, places| {
                check(edges, places);
                let wound = wound(edges.surfaces);
                let surfaces = wound.as_deref().unwrap_or(edges.surfaces);
                bare_corners(&EdgeSite { surfaces, ..*edges }, places)
                    .iter()
                    .filter_map(|c| Some((c.at, c.outward, c.radius.ok()?)))
                    .collect::<Vec<(Vector2, bool, f32)>>()
            })
        };
        let first = rounded(0);
        for turn in 1..TURNS {
            let turned = rounded(turn);
            let missed: Vec<_> = (first.iter())
                .filter(|(at, outward, radius)| {
                    !turned.iter().any(|(p, o, r)| {
                        p.distance_to(PackSite::at(turn, *at)) < 0.01
                            && o == outward
                            && (r - radius).abs() < 0.01
                    })
                })
                .collect();
            if !missed.is_empty() || first.len() != turned.len() {
                census[usize::from(site.generated)].odd.push(format!(
                    "{}: turn {turn} rounds {} corners, not {}; missed {missed:?}",
                    site.name,
                    turned.len(),
                    first.len()
                ));
            }
        }
        site.placed(0).with(|edges, places| {
            census[usize::from(site.generated)].add(&site.name, edges, places)
        });
    }
    census
}

#[test]
fn every_property_holds_on_the_bundled_packs() {
    let bundled = concat!(env!("CARGO_MANIFEST_DIR"), "/../../godot/bootstrap/mods");
    let [authored, _] = check_packs(Path::new(bundled));
    for site in &authored.edges {
        assert_eq!(site.gained > 0, site.rounded, "{}", site.name);
    }
    assert!(authored.edges.iter().filter(|site| site.gained > 0).count() >= 2);
    let helipad = authored
        .edges
        .iter()
        .find(|site| site.name == "aviation:building.transit.helipad")
        .expect("bundled helipad");
    assert!(helipad.sides > 0);
    assert_eq!(helipad.wall_or_road, helipad.sides);
    assert!(authored.odd.is_empty(), "{:?}", authored.odd);
}

#[test]
#[ignore = "record: PAVING_MODS=<folder of packs> cargo test --lib record_the_packs_outlines -- --ignored --nocapture"]
fn record_the_packs_outlines() {
    let mods = std::env::var_os("PAVING_MODS").expect("PAVING_MODS names a folder of packs");
    let [authored, generated] = check_packs(Path::new(&mods));
    authored.print("authored");
    generated.print("generated");
}
