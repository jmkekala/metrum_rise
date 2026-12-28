// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `ramps` that other test modules use too.

use crate::nodes::sim::core::{SimCore, street_scene};
use crate::nodes::sim::core::tests::building_site_terrain::place_yard_at;
use crate::nodes::sim::core::tests::building_site_terrain::yards_fixtures::register_lawn_yard;
use crate::simulation::buildings::allocator::{RampView, SiteRamps};
use crate::simulation::network::road_types::RoadAttributes;
use crate::simulation::terrain::graded::RampRuling;
use godot::prelude::Vector2;

// The drawn ground's departure from the straight ramp, at least this far inside a lattice cell
// all of whose corners the pad or the ramp holds (bar 1).
const LINE_TOLERANCE_M: f64 = 0.01;

// The edge rule's bound where the ramp is level with or rises from the sidewalk (bar 1).
const EDGE_LEVEL_M: f64 = 0.005;

const STEP_M: f64 = 0.125;

const GL0_M: f64 = 0.5;

// A street through `points` (one stroke, followed ground) on a 512 m world shaped by `shape`.
pub(super) fn street_on(shape: impl Fn(&mut SimCore), points: &[Vector2]) -> SimCore {
    road_on(shape, points, RoadAttributes::DEFAULT)
}

// [`street_on`] of a road type's attributes.
pub(super) fn road_on(
    shape: impl Fn(&mut SimCore),
    points: &[Vector2],
    attributes: RoadAttributes,
) -> SimCore {
    let mut core = street_scene::blank_world(shape);
    if let Err(rejection) = street_scene::add_road(&mut core, points, attributes) {
        panic!("{rejection}");
    }
    core
}

// A plane rising `rise_m` over 256 m along `dir` through the centre.
pub(super) fn slope(core: &mut SimCore, dir: Vector2, rise_m: f32) {
    core.slope_terrain_internal(
        Vector2::ZERO,
        256.0,
        -dir * 128.0,
        0.0,
        dir * 128.0,
        rise_m,
        20.0,
    );
}

pub(super) fn straight(angle_deg: f32) -> Vec<Vector2> {
    let dir = Vector2::from_angle(angle_deg.to_radians());
    vec![-dir * 80.0, dir * 80.0]
}

// A ruling in a ramp's frame: across, the pad's and the road's depth, the road height.
pub(super) fn frame_rulings(ramp: RampView) -> ([f64; 4], [f64; 2], Vec<[f64; 4]>) {
    let (fx, fz) = (f64::from(ramp.facing.x), f64::from(ramp.facing.y));
    let frame = [fx, fz, -fz, fx];
    let o = ramp.rulings[0].pad;
    let origin = [f64::from(o.x), f64::from(o.y)];
    let local = |p: Vector2| {
        let (dx, dz) = (f64::from(p.x) - origin[0], f64::from(p.y) - origin[1]);
        [dx * frame[2] + dz * frame[3], dx * frame[0] + dz * frame[1]]
    };
    let rulings = ramp
        .rulings
        .iter()
        .map(|&RampRuling { pad, road, road_height_m }| {
            let (p, r) = (local(pad), local(road));
            [p[0], p[1], r[1], f64::from(road_height_m)]
        })
        .collect();
    (frame, origin, rulings)
}

// Between rulings at `s`: the pad's depth, the road's depth and the road height.
pub(super) fn at_s(rulings: &[[f64; 4]], s: f64) -> Option<[f64; 3]> {
    let i = rulings.windows(2).position(|w| s >= w[0][0] && s <= w[1][0])?;
    let (a, b) = (rulings[i], rulings[i + 1]);
    let u = if b[0] > a[0] { (s - a[0]) / (b[0] - a[0]) } else { 0.0 };
    let lerp = |p: f64, q: f64| p + u * (q - p);
    Some([lerp(a[1], b[1]), lerp(a[2], b[2]), lerp(a[3], b[3])])
}

#[derive(Default, Debug)]
pub(super) struct RampReport {
    pub(super) ramps: usize,
    samples: usize,
    // Worst departure from the line where the cell's corners are all held, and anywhere.
    worst_held: f64,
    worst_any: f64,
    // Worst sag below the road's edge where the ramp is level or rises, and where it falls
    // with its allowance, and the highest rise above the edge.
    worst_level_sag: f64,
    worst_fall_sag: f64,
    worst_fall_allowance: f64,
    worst_rise: f64,
    // Worst sag at edge points whose triangles reach the lawn beside the ramp.
    worst_side_sag: f64,
    // Worst excess beyond a side line's cone of a lattice point beside the ramp.
    worst_cone: f64,
    pub(super) widest_gap: f32,
}

// An eased ramp's side line as the terrain lays it (`visit_ramp_sides`): a polyline
// through the eased profile at four equal steps over each end's ease and one segment between.
fn eased_seam_fraction(x: f64, length: f64) -> f64 {
    use crate::simulation::terrain::graded::eased_fraction;
    if length <= 0.0 {
        return 1.0;
    }
    let ease = 2.0f64.min(0.25 * length);
    let step = ease / 4.0;
    let station = |k: usize| {
        if k <= 4 {
            k as f64 * step
        } else {
            length - ease + (k - 5) as f64 * step
        }
    };
    let x = x.clamp(0.0, length);
    for k in 0..9 {
        let (a, b) = (station(k), station(k + 1));
        if x <= b || k == 8 {
            let (fa, fb) = (eased_fraction(a, length), eased_fraction(b, length));
            let u = if b > a { (x - a) / (b - a) } else { 0.0 };
            return fa + u * (fb - fa);
        }
    }
    1.0
}

// Bar 1's measurements over every house's ramps, asserting its limits.
//
// A ramp's reference is its own profile (`BUILD-05`, `TERRAIN-95`): an eased setback ramp is held
// to `eased_fraction`, a straight one to the line between its pad and road ends.
pub(super) fn measure(core: &SimCore, houses: &[usize], label: &str) -> RampReport {
    use crate::simulation::terrain::graded::eased_fraction;
    let mut report = RampReport::default();
    for &house in houses {
        let site = &core.allocator.building_sites[house];
        let building = &core.allocator.buildings[house];
        report.widest_gap = report
            .widest_gap
            .max(building.front_gap_m.iter().copied().fold(0.0, f32::max));
        assert!(!site.ramps.is_empty(), "{label}: house {house} has a ramp");
        let pad = f64::from(site.support_height_m);
        // The pad holds its support height at every lattice point inside it (the base plus an
        // `f32` delta).
        let (min_x, min_z, max_x, max_z) = site.bounds();
        let mut x = (f64::from(min_x) / GL0_M).ceil() * GL0_M;
        while x <= f64::from(max_x) {
            let mut z = (f64::from(min_z) / GL0_M).ceil() * GL0_M;
            while z <= f64::from(max_z) {
                let p = Vector2::new(x as f32, z as f32);
                if site.contains_point(p) && core.transit_network.roadbed.exposed_height_at(p.x, p.y).is_none() {
                    let g = core.with_graded_surface(|s, scratch| s.ground_height_at(x, z, scratch));
                    assert!((g - pad).abs() < 1e-5, "{label}: house {house} pad point {x},{z}: {g}");
                }
                z += GL0_M;
            }
            x += GL0_M;
        }
        for ramp in site.ramps.iter() {
            report.ramps += 1;
            let eased = ramp.eased;
            let (frame, origin, rulings) = frame_rulings(ramp);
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
            // A lattice point the pad or the ramp holds, under no road.
            let held = |q: [f64; 2]| {
                let p = Vector2::new(q[0] as f32, q[1] as f32);
                if core.transit_network.roadbed.exposed_height_at(p.x, p.y).is_some() {
                    return false;
                }
                let [s, t] = local(q);
                // A point a touching neighbour's pad or ramp holds too is the shared line's.
                (site.contains_point(p) || line(s, t).is_some())
                    && !core.allocator.any_site_hold_at_where(p, |other| other != house)
            };
            let (s0, s1) = (rulings[0][0], rulings[rulings.len() - 1][0]);
            let mut s = s0;
            while s <= s1 + 1e-9 {
                let [p, r, h] = at_s(&rulings, s.min(s1)).unwrap();
                let mut t = p;
                while t < r {
                    let [x, z] = world(s.min(s1), t);
                    let g = core.with_graded_surface(|q, scratch| q.ground_height_at(x, z, scratch));
                    let d = g - line(s.min(s1), t).unwrap();
                    report.samples += 1;
                    report.worst_any = if d.abs() > report.worst_any.abs() { d } else { report.worst_any };
                    let (i, j) = ((x / GL0_M).floor(), (z / GL0_M).floor());
                    let corners = [[i, j], [i + 1.0, j], [i, j + 1.0], [i + 1.0, j + 1.0]]
                        .map(|[a, b]| [a * GL0_M, b * GL0_M]);
                    if corners.iter().all(|&c| held(c)) {
                        assert!(
                            d.abs() <= LINE_TOLERANCE_M,
                            "{label}: house {house} sample {x:.3},{z:.3}: {d:.4} m off the ramp"
                        );
                        if d.abs() > report.worst_held.abs() {
                            report.worst_held = d;
                        }
                    }
                    t += STEP_M;
                }
                // At the road's edge.
                let [x, z] = world(s.min(s1), r);
                let g = core.with_graded_surface(|q, scratch| q.ground_height_at(x, z, scratch));
                let sag = h - g;
                report.worst_rise = report.worst_rise.max(-sag);
                // The ramp's own triangles: every visible lattice point within two steps of the
                // edge point is the pad's or the ramp's, so no lawn beside it reaches the hidden
                // samples there (the edge rule reads their visible neighbours). Elsewhere
                // reported only.
                let (ci, cj) = ((x / GL0_M).round(), (z / GL0_M).round());
                let own = (-2..=2).all(|di| {
                    (-2..=2).all(|dj| {
                        let q = [(ci + f64::from(di)) * GL0_M, (cj + f64::from(dj)) * GL0_M];
                        held(q)
                            || core
                                .transit_network
                                .roadbed
                                .exposed_height_at(q[0] as f32, q[1] as f32)
                                .is_some()
                    })
                });
                if !own {
                    report.worst_side_sag = report.worst_side_sag.max(sag);
                } else if h > pad + 1e-4 && r > p {
                    let allowance = ((h - pad) / (r - p) + 0.02) * 0.18;
                    assert!(
                        sag <= allowance + 1e-6,
                        "{label}: house {house} edge {x:.3},{z:.3} sags {sag:.4} (allowance {allowance:.4})"
                    );
                    if sag > report.worst_fall_sag {
                        report.worst_fall_sag = sag;
                        report.worst_fall_allowance = allowance;
                    }
                } else {
                    assert!(
                        sag <= EDGE_LEVEL_M,
                        "{label}: house {house} edge {x:.3},{z:.3} sags {sag:.4}"
                    );
                    report.worst_level_sag = report.worst_level_sag.max(sag);
                }
                s += STEP_M;
            }
            // Beside the ramp: the lattice points within 1.5 m outside each side line, which
            // neither a road nor any site's pad or ramp holds (a touching neighbour's ramp abuts it), keep
            // within that line's cone.
            for (side, sign) in [(rulings[0], -1.0), (rulings[rulings.len() - 1], 1.0)] {
                let [ss, p, r, h] = side;
                let (a, b) = (world(ss, p), world(ss, r));
                let box_ = [
                    a[0].min(b[0]) - 1.5,
                    a[1].min(b[1]) - 1.5,
                    a[0].max(b[0]) + 1.5,
                    a[1].max(b[1]) + 1.5,
                ];
                let mut x = (box_[0] / GL0_M).ceil() * GL0_M;
                while x <= box_[2] {
                    let mut z = (box_[1] / GL0_M).ceil() * GL0_M;
                    while z <= box_[3] {
                        let [qs, qt] = local([x, z]);
                        let off = (qs - ss) * sign;
                        let q = Vector2::new(x as f32, z as f32);
                        if off > 1e-6
                            && off <= 1.5
                            && qt >= p
                            && qt <= r
                            && !held([x, z])
                            && core.transit_network.roadbed.exposed_height_at(q.x, q.y).is_none()
                            && !core.allocator.any_site_hold_at(q)
                        {
                            let v = if eased {
                                eased_seam_fraction(qt - p, r - p)
                            } else if r > p {
                                (qt - p) / (r - p)
                            } else {
                                1.0
                            };
                            let seam = pad + v * (h - pad);
                            let g = core.with_graded_surface(|s, scratch| s.ground_height_at(x, z, scratch));
                            let excess = (g - seam).abs() - 0.5 * off;
                            report.worst_cone = report.worst_cone.max(excess);
                        }
                        z += GL0_M;
                    }
                    x += GL0_M;
                }
            }
        }
    }
    assert!(
        report.worst_cone <= 1e-6,
        "{label}: beside a ramp the ground leaves its side line's cone by {:.4}",
        report.worst_cone
    );
    eprintln!("TERRAIN-78 {label}: {report:?}");
    report
}

// `count` points spread over the houses' lots, ramps and the street before them, and a cap's
// reach beyond, so points outside every site's first pass come too.
pub(super) fn points_about(core: &SimCore, houses: &[usize], count: usize) -> Vec<[f64; 2]> {
    let [min_x, min_z, max_x, max_z] = houses.iter().fold(
        [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ],
        |b, &house| {
            let site = &core.allocator.building_sites[house];
            let (lot, own) = (site.lot_bounds(), site.bounds());
            [
                b[0].min(f64::from(lot.0.min(own.0))),
                b[1].min(f64::from(lot.1.min(own.1))),
                b[2].max(f64::from(lot.2.max(own.2))),
                b[3].max(f64::from(lot.3.max(own.3))),
            ]
        },
    );
    let [min_x, min_z, max_x, max_z] = [min_x - 20.0, min_z - 20.0, max_x + 20.0, max_z + 20.0];
    (0..count)
        .map(|i| {
            let t = i as f64 * 0.618_033_988_75;
            [
                min_x + t.fract() * (max_x - min_x),
                min_z + (t * 7.3).fract() * (max_z - min_z),
            ]
        })
        .collect()
}

// Houses on both sides of the street at `ts` of its first edge, at their stations on parcels.
pub(super) fn houses(core: &mut SimCore, ts: &[f32]) -> Vec<usize> {
    let asset = register_lawn_yard(core);
    let mut placed = Vec::new();
    for &t in ts {
        for side in [1.0, -1.0] {
            match place_yard_at(core, 0, side, t, &asset) {
                Ok(b) => placed.push(b),
                Err(error) => panic!("house at t {t} side {side}: {error:?}"),
            }
        }
    }
    core.prepare_site_queries();
    placed
}

// The drawn ground's signed worst departure from the straight line of `ramps` (one set a house)
// on the 0.125 m grid of each ramp, whether or not the houses still hold those ramps.
pub(super) fn worst_departure(core: &SimCore, houses: &[usize], ramps: &[SiteRamps]) -> f64 {
    let mut worst = 0.0f64;
    for (&house, ramps) in houses.iter().zip(ramps) {
        let pad = f64::from(core.allocator.building_sites[house].support_height_m);
        for ramp in ramps.iter() {
            let (frame, origin, rulings) = frame_rulings(ramp);
            let (s0, s1) = (rulings[0][0], rulings[rulings.len() - 1][0]);
            let mut s = s0;
            while s <= s1 {
                let [p, r, h] = at_s(&rulings, s).unwrap();
                let mut t = p;
                while t < r {
                    let x = origin[0] + s * frame[2] + t * frame[0];
                    let z = origin[1] + s * frame[3] + t * frame[1];
                    let g = core.with_graded_surface(|q, scratch| q.ground_height_at(x, z, scratch));
                    let line = pad + (t - p) / (r - p).max(1e-9) * (h - pad);
                    if (g - line).abs() > worst.abs() {
                        worst = g - line;
                    }
                    t += STEP_M;
                }
                s += STEP_M;
            }
        }
    }
    worst
}

// Bar 5: every site's ramps equal a fresh resolve after each edit entry point, and the site
// index a fresh rebuild (round R1c bar 4).
pub(super) fn assert_fresh(core: &SimCore, stage: &str) {
    let stale = core
        .allocator
        .stale_site_ramps(&core.transit_network.roadbed);
    assert!(stale.is_empty(), "{stage}: stale ramps {stale:?}");
    if let Some(drift) = core.allocator.site_index_drift() {
        panic!("{stage}: the site index is not a fresh rebuild: {drift}");
    }
    let with_ramps = core
        .allocator
        .building_sites
        .iter()
        .filter(|site| !site.ramps.is_empty())
        .count();
    assert!(with_ramps > 0, "{stage}: a house has a ramp");
}

// Each site's ramps, bit for bit, sorted (a load may renumber the buildings).
pub(super) fn ramp_bits(core: &SimCore) -> Vec<Vec<u32>> {
    let mut bits: Vec<Vec<u32>> = core
        .allocator
        .building_sites
        .iter()
        .map(|site| {
            site.ramps
                .iter()
                .flat_map(|ramp| ramp.rulings)
                .flat_map(|r| [r.pad.x, r.pad.y, r.road.x, r.road.y, r.road_height_m])
                .map(f32::to_bits)
                .collect()
        })
        .collect();
    bits.sort();
    bits
}

// Publishes snapshots until no bay paint and no lot edge waits, then returns every parked car's
// pose, each checked against a fresh solve.
pub(super) fn settled_poses(core: &mut SimCore, stage: &str) -> Vec<[u32; 12]> {
    for _ in 0..16 {
        core.build_snapshot();
        if !core.parking.has_paint_dirty() && !core.lot_edges.has_dirty() {
            break;
        }
    }
    assert!(core.parking.paint_marked().is_empty() && core.lot_edges.marked().is_empty());
    core.parking
        .published_poses()
        .into_iter()
        .map(|(model, source, position, heading, pose)| {
            let fresh = core.parked_ground_pose(model, source, position, heading);
            assert_eq!(pose.map(f32::to_bits), fresh.map(f32::to_bits), "{stage}: stale pose");
            pose.map(f32::to_bits)
        })
        .collect()
}
