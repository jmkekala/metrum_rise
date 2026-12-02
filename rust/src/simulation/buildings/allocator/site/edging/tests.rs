// SPDX-License-Identifier: GPL-3.0-or-later

//! The paving-edge planner's rules on hand-made sites (`RENDER-83`).

use super::*;
use crate::assets::SiteSurfaceMaterial;

fn v(x: f32, z: f32) -> Vector2 {
    Vector2::new(x, z)
}

fn surface(points: &[(f32, f32)]) -> BuildingSiteSurfaceClient {
    BuildingSiteSurfaceClient {
        material: SiteSurfaceMaterial::Asphalt,
        setback: false,
        name: String::new(),
        vertices_world: points.iter().map(|&(x, z)| v(x, z)).collect(),
    }
}

fn rect(x0: f32, z0: f32, x1: f32, z1: f32) -> [Vector2; 4] {
    [v(x0, z0), v(x1, z0), v(x1, z1), v(x0, z1)]
}

fn no_road(_: Vector2) -> bool {
    false
}

struct Case {
    surfaces: Vec<BuildingSiteSurfaceClient>,
    kinds: Vec<SiteSurfaceEdge>,
    other: Vec<Vec<Vector2>>,
    walls: Vec<[Vector2; 4]>,
    driveways: Vec<[Vector2; 4]>,
    walk: Option<[Vector2; 2]>,
    seams: Vec<[Vector2; 2]>,
}

impl Case {
    fn new(surfaces: Vec<BuildingSiteSurfaceClient>) -> Self {
        let kinds = vec![SiteSurfaceEdge::Kerb; surfaces.len()];
        Self {
            surfaces,
            kinds,
            other: Vec::new(),
            walls: Vec::new(),
            driveways: Vec::new(),
            walk: None,
            seams: Vec::new(),
        }
    }

    fn plan_with(&self, on_road: &(dyn Fn(Vector2) -> bool + Sync)) -> Vec<EdgeStretch> {
        let other: Vec<&[Vector2]> = self.other.iter().map(|p| &p[..]).collect();
        let walls: Vec<&[Vector2]> = self.walls.iter().map(|w| &w[..]).collect();
        plan_edges(&EdgeSite {
            surfaces: &self.surfaces,
            kinds: &self.kinds,
            other_paving: &other,
            walls: &walls,
            driveways: &self.driveways,
            entrance_walk: self.walk,
            road_seams: &self.seams,
            on_road,
        })
    }

    fn plan(&self) -> Vec<EdgeStretch> {
        self.plan_with(&no_road)
    }
}

fn length(s: &EdgeStretch) -> f32 {
    vec2(s.to).distance_to(vec2(s.from))
}

fn total(stretches: &[EdgeStretch]) -> f32 {
    stretches.iter().map(length).sum()
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 2.0e-3
}

// Whether some stretch covers the point `p` on its outer line.
fn covered(stretches: &[EdgeStretch], p: Vector2) -> bool {
    stretches.iter().any(|s| {
        let (a, b) = (vec2(s.from), vec2(s.to));
        let d = b - a;
        let t = (p - a).dot(d) / d.length_squared();
        (0.0..=1.0).contains(&t) && (a + d * t).distance_to(p) < 1.0e-3
    })
}

#[test]
fn a_lone_lot_is_edged_all_round_with_mitred_corners() {
    let stretches = Case::new(vec![surface(&[
        (0.0, 0.0),
        (10.0, 0.0),
        (10.0, 6.0),
        (0.0, 6.0),
    ])])
    .plan();
    assert_eq!(stretches.len(), 4);
    assert!(close(total(&stretches), 32.0));
    for s in &stretches {
        assert_eq!(s.kind, SiteSurfaceEdge::Kerb);
        // Every corner is convex: the inner edge stops one width short of the outer corner.
        for end in s.ends {
            let EdgeEnd::Corner { mitre_m } = end else {
                panic!("a closed outline has no free end: {s:?}");
            };
            assert!(close(mitre_m, -KERB_WIDTH_M), "{s:?}");
        }
        // The kerb stands inside the paving.
        let mid = (vec2(s.from) + vec2(s.to)) * 0.5 + vec2(s.inward) * 0.1;
        assert!(
            (0.0..=10.0).contains(&mid.x) && (0.0..=6.0).contains(&mid.y),
            "{s:?}"
        );
    }
    // Clockwise winding plans the same edges.
    let reversed = Case::new(vec![surface(&[
        (0.0, 6.0),
        (10.0, 6.0),
        (10.0, 0.0),
        (0.0, 0.0),
    ])])
    .plan();
    assert_eq!(reversed, stretches);
}

#[test]
fn two_lots_paved_to_a_shared_line_have_no_edge_between_them() {
    let mut case = Case::new(vec![surface(&[
        (0.0, 0.0),
        (10.0, 0.0),
        (10.0, 6.0),
        (0.0, 6.0),
    ])]);
    // The neighbour's paving, a few millimetres off the line, as two placed lots are.
    case.other.push(rect(10.004, 0.0, 20.0, 6.0).to_vec());
    let stretches = case.plan();
    assert!(!covered(&stretches, v(10.0, 3.0)), "{stretches:#?}");
    assert!(close(total(&stretches), 26.0));
    // The two sides that ran into the shared line now end free there.
    let free = stretches
        .iter()
        .flat_map(|s| s.ends)
        .filter(|e| *e == EdgeEnd::Free)
        .count();
    assert_eq!(free, 2);
    // A neighbour reaching only part of the side leaves the rest edged.
    let mut case = Case::new(vec![surface(&[
        (0.0, 0.0),
        (10.0, 0.0),
        (10.0, 6.0),
        (0.0, 6.0),
    ])]);
    case.other.push(rect(10.0, 2.0, 20.0, 4.0).to_vec());
    let stretches = case.plan();
    assert!(covered(&stretches, v(10.0, 1.0)) && covered(&stretches, v(10.0, 5.0)));
    assert!(!covered(&stretches, v(10.0, 3.0)));
}

#[test]
fn a_reflex_corner_mitres_outward_and_an_l_is_one_outline() {
    // An L: the corner at (4, 4) is reflex.
    let l = [
        (0.0, 0.0),
        (10.0, 0.0),
        (10.0, 4.0),
        (4.0, 4.0),
        (4.0, 10.0),
        (0.0, 10.0),
    ];
    let stretches = Case::new(vec![surface(&l)]).plan();
    assert_eq!(stretches.len(), 6);
    let mitres: Vec<f32> = stretches
        .iter()
        .flat_map(|s| s.ends)
        .map(|end| match end {
            EdgeEnd::Corner { mitre_m } => mitre_m,
            EdgeEnd::Free => panic!("a closed outline has no free end"),
        })
        .collect();
    assert_eq!(
        mitres.iter().filter(|&&m| close(m, KERB_WIDTH_M)).count(),
        2
    );
    assert_eq!(
        mitres.iter().filter(|&&m| close(m, -KERB_WIDTH_M)).count(),
        10
    );
    // The same L as two rectangles of one asset: one outline, no edge inside it.
    let parts = Case::new(vec![
        surface(&[(0.0, 0.0), (10.0, 0.0), (10.0, 4.0), (0.0, 4.0)]),
        surface(&[(0.0, 4.0), (4.0, 4.0), (4.0, 10.0), (0.0, 10.0)]),
    ])
    .plan();
    assert!(close(total(&parts), total(&stretches)), "{parts:#?}");
    assert!(!covered(&parts, v(2.0, 4.0)));
    assert_eq!(
        parts
            .iter()
            .flat_map(|s| s.ends)
            .filter(|e| *e == EdgeEnd::Free)
            .count(),
        0
    );
}

#[test]
fn a_driveway_and_the_entrance_walk_leave_gaps_in_a_kerb_only() {
    let lot = [(0.0, 0.0), (10.0, 0.0), (10.0, 6.0), (0.0, 6.0)];
    let mut case = Case::new(vec![surface(&lot)]);
    // A 3 m Driveway through the side z = 6, its rectangle reaching into the lot.
    case.driveways.push(rect(2.0, 1.8, 5.0, 6.0));
    // A walk from a door at (8, -3) north to the lot's front line at z = 6.
    case.walk = Some([v(8.0, -3.0), v(8.0, 6.0)]);
    let stretches = case.plan();
    assert!(!covered(&stretches, v(3.5, 6.0)) && covered(&stretches, v(1.0, 6.0)));
    // The walk crosses both z = 0 and z = 6; 0.8 m either side is open.
    for z in [0.0, 6.0] {
        assert!(!covered(&stretches, v(7.3, z)) && !covered(&stretches, v(8.7, z)));
        assert!(covered(&stretches, v(7.1, z)) && covered(&stretches, v(8.9, z)));
    }
    let gap_ends = stretches
        .iter()
        .flat_map(|s| s.ends)
        .filter(|e| *e == EdgeEnd::Free)
        .count();
    assert_eq!(gap_ends, 6);
    // A flush row runs on across both.
    case.kinds = vec![SiteSurfaceEdge::Flush];
    let flush = case.plan();
    assert!(close(total(&flush), 32.0) && flush.iter().all(|s| s.kind == SiteSurfaceEdge::Flush));
    // And `none` plans nothing.
    case.kinds = vec![SiteSurfaceEdge::None];
    assert!(case.plan().is_empty());
}

#[test]
fn paving_against_a_wall_has_no_edge_there() {
    let mut case = Case::new(vec![surface(&[
        (0.0, 0.0),
        (10.0, 0.0),
        (10.0, 6.0),
        (0.0, 6.0),
    ])]);
    // A building north of the paving, its wall on the side z = 6 from x = 2 to 7.
    case.walls.push(rect(2.0, 6.0, 7.0, 14.0));
    // And a pillar standing in the paving, covering part of the side x = 10.
    case.walls.push(rect(9.5, 2.0, 10.5, 3.0));
    let stretches = case.plan();
    assert!(!covered(&stretches, v(4.0, 6.0)) && covered(&stretches, v(1.0, 6.0)));
    assert!(covered(&stretches, v(8.0, 6.0)));
    assert!(!covered(&stretches, v(10.0, 2.5)) && covered(&stretches, v(10.0, 4.0)));
}

#[test]
fn a_road_cuts_the_edge_at_its_outer_seam() {
    // A drive running north on to a road whose roadbed reaches from z = 6.0 north (its outer
    // seam along z = 6), the paving tucked 0.1 m under it.
    let mut case = Case::new(vec![surface(&[
        (0.0, 0.0),
        (4.0, 0.0),
        (4.0, 6.1),
        (0.0, 6.1),
    ])]);
    case.seams.push([v(-20.0, 6.0), v(20.0, 6.0)]);
    let road = |p: Vector2| p.y >= 6.0;
    let stretches = case.plan_with(&road);
    assert_eq!(stretches.len(), 3, "{stretches:#?}");
    for s in &stretches {
        for p in [s.from, s.to] {
            assert!(p[1] <= 6.0 + 1.0e-4, "{s:?}");
        }
    }
    // The two sides end free exactly at the seam, where they taper.
    let at_seam: Vec<_> = stretches
        .iter()
        .flat_map(|s| [(s.from, s.ends[0]), (s.to, s.ends[1])])
        .filter(|(p, _)| close(p[1], 6.0))
        .collect();
    assert_eq!(at_seam.len(), 2);
    assert!(at_seam.iter().all(|(_, end)| *end == EdgeEnd::Free));
}

#[test]
fn the_plan_does_not_depend_on_the_order_of_its_inputs() {
    let a = surface(&[(0.0, 0.0), (10.0, 0.0), (10.0, 6.0), (0.0, 6.0)]);
    let b = surface(&[(10.0, 0.0), (14.0, 0.0), (14.0, 3.0), (10.0, 3.0)]);
    let mut case = Case::new(vec![a.clone(), b.clone()]);
    case.other = vec![
        rect(-6.0, 0.0, 0.0, 2.0).to_vec(),
        rect(0.0, -3.0, 3.0, 0.0).to_vec(),
    ];
    case.walls = vec![rect(4.0, 6.0, 8.0, 9.0), rect(14.0, 0.0, 16.0, 1.0)];
    let first = case.plan();
    case.surfaces = vec![b, a];
    case.other.reverse();
    case.walls.reverse();
    // Rotated vertex lists describe the same polygons.
    for s in &mut case.surfaces {
        s.vertices_world.rotate_left(1);
    }
    let bits = |s: &[EdgeStretch]| format!("{s:?}");
    assert_eq!(bits(&case.plan()), bits(&first));
}

// Kuopio `house_1`: one asphalt polygon "drive and walk" whose walk ends 1.75 m before the
// door; the walk's end side gets no kerb (the entrance gap takes all but 0.25 m of it, which is
// under the shortest stretch), and the drive keeps its kerb.
#[test]
fn the_house_1_walk_end_stays_open_to_the_door() {
    let drive = [
        (-2.95, 9.0),
        (-1.3, 9.0),
        (-1.3, 10.0),
        (3.7, 10.0),
        (3.7, 15.0),
        (-2.95, 15.0),
    ];
    let mut case = Case::new(vec![surface(&drive)]);
    // The main entrance at (-2.35, 7.25), the walk to the lot's front at z = 15.
    case.walk = Some([v(-2.35, 7.25), v(-2.35, 15.0)]);
    // The Driveway at (1.2, 15), 3.5 m wide, facing into the lot.
    case.driveways.push(rect(-0.55, 15.0 - 4.9, 2.95, 15.0));
    // The house: its wall stops short of the walk.
    case.walls.push(rect(-6.0, -4.0, 4.0, 7.25));
    let stretches = case.plan();
    for x in [-2.9, -2.35, -1.5, -1.35] {
        assert!(
            !covered(&stretches, v(x, 9.0)),
            "the walk's end at x = {x}: {stretches:#?}"
        );
    }
    assert!(covered(&stretches, v(3.7, 12.0)) && covered(&stretches, v(-2.95, 12.0)));
    assert!(
        covered(&stretches, v(3.0, 10.0)),
        "the drive's back stays kerbed"
    );
}

#[test]
fn rows_halve_on_a_slope_and_taper_free_ends() {
    let mut case = Case::new(vec![surface(&[
        (0.0, 0.0),
        (8.0, 0.0),
        (8.0, 4.0),
        (0.0, 4.0),
    ])]);
    case.other.push(rect(-4.0, 0.0, 0.0, 4.0).to_vec());
    let stretches = case.plan();
    // Level ground: every stretch one piece, plus a taper at each of the two free ends.
    let mut rows = Vec::new();
    let off_pad = edge_rows(&stretches, |_, _, _| 0.0, |_| true, &mut rows);
    assert_eq!(rows.len() / STRIDE, stretches.len() + 2, "{stretches:#?}");
    assert!(off_pad.is_none());
    let flags: Vec<u32> = rows.chunks(STRIDE).map(|r| r[14] as u32).collect();
    // Both free ends lie at x = 0: the south stretch's piece starts there, and the north one's,
    // whose paving lies right of east, runs west and ends there.
    let low_x = |row: &[f32], end: f32| row[3] + row[0] * 0.5 * end;
    let lows: Vec<f32> = rows
        .chunks(STRIDE)
        .flat_map(|row| {
            let f = row[14] as u32;
            [
                (f & FLAG_START_LOW != 0).then(|| low_x(row, -1.0)),
                (f & FLAG_END_LOW != 0).then(|| low_x(row, 1.0)),
            ]
        })
        .flatten()
        .collect();
    assert_eq!(lows.len(), 2, "{rows:?}");
    assert!(lows.iter().all(|&x| close(x, 0.0)), "{lows:?}");
    assert!(flags.iter().all(|&f| f & FLAG_ON_PAD != 0));
    for row in rows.chunks(STRIDE) {
        let along = (row[0].powi(2) + row[4].powi(2) + row[8].powi(2)).sqrt();
        if row[14] as u32 & (FLAG_START_LOW | FLAG_END_LOW) != 0 {
            assert!(close(along, TAPER_M), "{row:?}");
        }
    }
    // A ground that bends along x splits the long sides, down to half-metre pieces.
    let mut sloped = Vec::new();
    let bounds = edge_rows(
        &stretches,
        |_, x, _| (x * 0.7).sin() * 0.3,
        |p| p[0] < 4.0,
        &mut sloped,
    );
    assert!(sloped.len() > rows.len());
    for row in sloped.chunks(STRIDE) {
        let flat = (row[0].powi(2) + row[8].powi(2)).sqrt();
        assert!(flat >= MIN_PIECE_M - 1.0e-3, "{row:?}");
    }
    let [min_x, _, max_x, _] = bounds.expect("pieces off the pad");
    assert!(min_x < 4.0 && max_x > 7.9);
}

#[test]
fn planar_halves_merge_and_only_deep_stretches_skip_the_ground() {
    let stretch = EdgeStretch {
        kind: SiteSurfaceEdge::Flush,
        from: [0.0, 0.0],
        to: [8.0, 0.0],
        inward: [0.0, 1.0],
        ends: [EdgeEnd::Corner { mitre_m: 0.0 }; 2],
    };
    // Level to x = 6, then bending up: the halving keeps [0, 4] and [4, 6] apart, which are one
    // plane, so they are one piece.
    let ground = |_: usize, x: f32, _: f32| (x - 6.0).max(0.0).powi(2) * 0.2;
    let mut rows = Vec::new();
    edge_rows(&[stretch], ground, |_| false, &mut rows);
    let lengths: Vec<f32> = rows
        .chunks(STRIDE)
        .map(|row| (row[0].powi(2) + row[8].powi(2)).sqrt())
        .collect();
    assert!(close(lengths[0], 6.0), "{lengths:?}");
    assert!(lengths[1..].iter().all(|&l| l < 2.0 + 1.0e-3), "{lengths:?}");
    assert!(close(lengths.iter().sum(), 8.0));
    // A centre line 0.75 m inside a pad stands on it; one nearer its outline does not.
    let pad = rect(-1.0, -1.0, 9.0, 4.0);
    assert!(deep_on_pad(&EdgeStretch { from: [0.0, 0.0], to: [8.0, 0.0], ..stretch }, &pad));
    assert!(!deep_on_pad(&EdgeStretch { from: [0.0, -0.5], to: [8.0, -0.5], ..stretch }, &pad));
    assert!(!deep_on_pad(&EdgeStretch { from: [0.0, 0.0], to: [8.5, 0.0], ..stretch }, &pad));
}

// Every row's basis is right-handed (`RENDER-83` fix): the unit piece's faces wind for it, and a
// mirrored instance draws its lit outer faces as back faces, dark. A lone lot of either winding,
// turned to the four quarters, with free ends and a slope: each piece still covers its own
// stretch of outer line, with its tapers at the stretch's free ends.
#[test]
fn every_row_is_right_handed_in_every_direction() {
    for clockwise in [false, true] {
        for quarter in 0..4 {
            let turn = |(x, z): (f32, f32)| match quarter {
                0 => (x, z),
                1 => (-z, x),
                2 => (-x, -z),
                _ => (z, -x),
            };
            let mut points: Vec<(f32, f32)> = [(0.0, 0.0), (8.0, 0.0), (8.0, 5.0), (0.0, 5.0)]
                .into_iter()
                .map(turn)
                .collect();
            if clockwise {
                points.reverse();
            }
            let mut case = Case::new(vec![surface(&points)]);
            // A neighbour's paving along one short side: two free, tapered ends.
            let n: Vec<Vector2> = [(-3.0, 0.0), (0.0, 0.0), (0.0, 5.0), (-3.0, 5.0)]
                .into_iter()
                .map(|p| {
                    let (x, z) = turn(p);
                    v(x, z)
                })
                .collect();
            case.other.push(n);
            let stretches = case.plan();
            let mut rows = Vec::new();
            edge_rows(&stretches, |_, x, z| (x + z) * 0.1, |_| true, &mut rows);
            let mut tapers = 0;
            for row in rows.chunks(STRIDE) {
                let x = glam::Vec3::new(row[0], row[4], row[8]);
                let y = glam::Vec3::new(row[1], row[5], row[9]);
                let z = glam::Vec3::new(row[2], row[6], row[10]);
                assert!(x.dot(y.cross(z)) > 0.0, "mirrored row {row:?}");
                // The taper flags name the ends at the free ends (x = 0 before the turn).
                let origin = glam::Vec2::new(row[3], row[11]);
                let half = glam::Vec2::new(row[0], row[8]) * 0.5;
                let free = |p: glam::Vec2| {
                    let (x, z) = turn((0.0, 0.0));
                    let (ex, ez) = turn((0.0, 1.0));
                    // On the free side's line: x = 0 before the turn.
                    (p - glam::Vec2::new(x, z)).dot(glam::Vec2::new(ez - z, -(ex - x))).abs()
                        < 1.0e-3
                };
                let flags = row[14] as u32;
                if flags & FLAG_START_LOW != 0 {
                    assert!(free(origin - half), "{row:?}");
                    tapers += 1;
                }
                if flags & FLAG_END_LOW != 0 {
                    assert!(free(origin + half), "{row:?}");
                    tapers += 1;
                }
            }
            assert_eq!(tapers, 2, "{rows:?}");
        }
    }
}
