// SPDX-License-Identifier: GPL-3.0-or-later

//! The ramp between a house pad and its street (`TERRAIN-78`), on the real placement path:
//! houses on generated plots (`PARCEL-12` round FR7) on both sides of a street, flat, across a
//! 10 % slope, climbing 2.5 and 7 %, skewed 5.2 degrees off the lattice and curved with a front
//! gap. In front of each pad the drawn ground keeps its ramp's own profile from the pad's edge to
//! the road's edge (a plot's drive and walk are eased setback ramps, `BUILD-05`); at the road's
//! edge it meets the edge within the edge rule's bounds; beside the ramp the ground keeps within
//! its side line's cone; the pad holds its support height.

use super::yards::register_lawn_yard;
use super::*;
use crate::simulation::buildings::allocator::{RampView, SiteRamps};
use crate::nodes::sim::core::road_commit::RoadCommitRequest;
use crate::nodes::sim::core::street_scene;
use crate::simulation::network::road_types::RoadAttributes;
use crate::simulation::terrain::graded::RampRuling;
use crate::simulation::terrain::graded::full_compare::{FullComparison, compare_every_query};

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

// The curved street's radius, metres: the tightest whole 10 m on which the test's house (a
// recipe rectangle 30.0 m wide and 19.5 m deep) builds on both sides at both stations
// (`PARCEL-12` round FR7; 60 m on the cell lots). On 120 m the inner side's station at 0.8 is
// refused `DrivewayOffStreet` (`docs/parcels.md` 21.3 "Curved frontage": a setback surface's
// street end more than 1,250 mm from the street edge), on 80 to 110 m both inner stations, and
// on 60 and 70 m they are refused `NoFit` (section 6: the rectangle between the parcel's
// converging sides).
const CURVE_RADIUS_M: f32 = 130.0;
// The stroke that zones a station of the curved street, metres. A station's own stroke is 1 m
// longer than the house's rectangle is wide and straight (`street_scene::zone_station`): on a
// curve its parcel is narrower than the rectangle (on the outer side the curb is shorter than
// the stroke, on the inner side the parcel's sides converge), on every radius tried, 60 to
// 150 m. 40 m is the shortest whole 10 m that holds the rectangle.
const CURVE_STROKE_M: f32 = 40.0;

// An arc of `CURVE_RADIUS_M` about (0, -radius) through the origin, from -40 to 40 degrees.
fn curve() -> Vec<Vector2> {
    (-4..=4)
        .map(|i| {
            let a = (i as f32 * 10.0).to_radians();
            Vector2::new(CURVE_RADIUS_M * a.sin(), CURVE_RADIUS_M * (a.cos() - 1.0))
        })
        .collect()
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
    ramps: usize,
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
    widest_gap: f32,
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

// The full comparison (`TERRAIN-78` round R4): every indexed point query at `count` points about
// the houses ([`points_about`]) against the index-free reference.
pub(super) fn compare_about(
    core: &SimCore,
    houses: &[usize],
    count: usize,
    label: &str,
) -> FullComparison {
    let compared = compare_every_query(
        &core.graded_surface(),
        points_about(core, houses, count),
        label,
    );
    eprintln!("TERRAIN-78 R4 full comparison {label}: {compared:?}");
    compared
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

// `houses` on parcels with each station's side zoned first by a Street stroke `stroke_m` long
// about the station (`street_scene::zone_side_at`), for a street whose curve leaves a station's
// own stroke too little land for the house.
fn houses_on_strokes(core: &mut SimCore, ts: &[f32], stroke_m: f32) -> Vec<usize> {
    use street_scene::{kind_land_use, kind_point, zone_side_at};
    let asset = register_lawn_yard(core);
    let land_use = kind_land_use(core, &asset).expect("a zoned asset");
    let mut placed = Vec::new();
    for &t in ts {
        for side in [1.0, -1.0] {
            // `place_yard_at`'s station
            let at = |t| BuildingAllocator::sample_pos_on_edge(&core.region_graph, 0, t);
            let along_m = (at(t) - at(0.5)).dot((at(1.0) - at(0.0)).normalized());
            let point = kind_point(core, &asset, 0, along_m, side, None);
            zone_side_at(core, 0, point, stroke_m, land_use);
            match place_yard_at(core, 0, side, t, &asset) {
                Ok(b) => placed.push(b),
                Err(error) => panic!("house at t {t} side {side}: {error:?}"),
            }
        }
    }
    core.prepare_site_queries();
    placed
}

fn case(label: &str, shape: impl Fn(&mut SimCore), points: &[Vector2]) -> RampReport {
    case_at(label, shape, points, &[0.35, 0.65], None)
}

// The houses of a case on parcels at `ts`, their stations zoned by their own strokes or, with
// `stroke_m`, by strokes that long (`houses_on_strokes`).
fn case_at(
    label: &str,
    shape: impl Fn(&mut SimCore),
    points: &[Vector2],
    ts: &[f32],
    stroke_m: Option<f32>,
) -> RampReport {
    let mut core = street_on(shape, points);
    let houses = match stroke_m {
        Some(stroke_m) => houses_on_strokes(&mut core, ts, stroke_m),
        None => houses(&mut core, ts),
    };
    assert!(
        core.allocator
            .stale_site_ramps(&core.transit_network.roadbed)
            .is_empty(),
        "{label}: published ramps are fresh"
    );
    let report = measure(&core, &houses, label);
    compare_about(&core, &houses, 400, label);
    // The same strips without ramps, as before `TERRAIN-78`: reported.
    let ramps: Vec<SiteRamps> = houses
        .iter()
        .map(|&h| std::mem::take(&mut core.allocator.building_sites[h].ramps))
        .collect();
    core.allocator.reindex_site_clients();
    core.record_graded_reset();
    let worst = worst_departure(&core, &houses, &ramps);
    eprintln!("TERRAIN-78 {label} without ramps: worst departure {worst:.4} m");
    report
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

// On parcels (`PARCEL-12` round FR7): a plot's drive and walk are eased setback ramps, each
// measured against its own profile (`measure`). The street climbs 7 % at the most: on 8 and
// 10 % the house is refused `SetbackRampTooSteep` (a setback ramp's 12 % cap).
#[test]
fn ramps_keep_their_profile_from_the_pad_to_the_road_edge() {
    let along = Vector2::new(1.0, 0.0);
    let across = Vector2::new(0.0, 1.0);
    case("flat", |_| {}, &straight(0.0));
    case("across 10 %", |c| slope(c, across, 25.6), &straight(0.0));
    case("along 2.5 %", |c| slope(c, along, 6.4), &straight(0.0));
    case("along 7 %", |c| slope(c, along, 17.92), &straight(0.0));
    case("skewed 5.2 degrees", |_| {}, &straight(5.2));
    case(
        "skewed 5.2 degrees across 10 %",
        |c| slope(c, Vector2::from_angle(95.2_f32.to_radians()), 25.6),
        &straight(5.2),
    );
    let curved = case_at("curved", |_| {}, &curve(), &[0.2, 0.8], Some(CURVE_STROKE_M));
    assert!(curved.widest_gap > 0.1, "a lot on the curve has a front gap: {curved:?}");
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

// `TERRAIN-78` bars 5 and 6: the ramps stay a fresh resolve through a placement, a removal and
// its undo, a side street that splits the street and re-lays it (taking a house's land), a
// "Roads follow" raise
// that moves the street and re-seats the houses, the stroke's undo and redo, an asset reload and
// a load; and a save loads its ramps and saves the same bytes twice (format unchanged).
#[test]
fn ramps_stay_fresh_through_edits_and_loads() {
    let mut core = street_on(|c| slope(c, Vector2::new(1.0, 0.0), 6.4), &straight(0.0));
    let placed = houses(&mut core, &[0.3, 0.5, 0.7]);
    assert_fresh(&core, "placement");
    let placed_bits = ramp_bits(&core);
    assert!(core.bulldoze_building(placed[1]), "removal");
    core.prepare_site_queries();
    assert_fresh(&core, "removal");
    assert!(core.undo_action_internal(), "undo the removal");
    core.prepare_site_queries();
    assert_fresh(&core, "removal undo");
    assert_eq!(ramp_bits(&core), placed_bits, "the removal's undo restores the ramps");
    // Saves: nothing stored, the load resolves the same ramps, and a loaded save saves and
    // loads to the same bytes again.
    let (first, second, third) = (
        temp_save_path("ramps_a"),
        temp_save_path("ramps_b"),
        temp_save_path("ramps_c"),
    );
    core.save_game_settled_at(first.to_str().unwrap(), None, 0)
        .unwrap();
    assert_fresh(&core, "save");
    let saved = ramp_bits(&core);
    let seams = |core: &SimCore| {
        let mut out = Vec::new();
        core.transit_network.roadbed.for_each_grounded_seam_in_bounds(
            [-200.0, -200.0, 200.0, 200.0],
            &mut Vec::new(),
            |[a, b], _| out.push([a.x, a.y, a.z, b.x, b.y, b.z].map(f64::to_bits)),
        );
        out.sort();
        out
    };
    let live_seams = seams(&core);
    core.load_game_internal(first.to_str().unwrap()).unwrap();
    assert_fresh(&core, "load");
    assert!(seams(&core) == live_seams, "the load compiles the same road edges");
    assert_eq!(ramp_bits(&core), saved, "the load resolves the same ramps");
    core.save_game_settled_at(second.to_str().unwrap(), None, 0)
        .unwrap();
    core.load_game_internal(second.to_str().unwrap()).unwrap();
    assert_fresh(&core, "second load");
    assert_eq!(ramp_bits(&core), saved, "the second load resolves the same ramps");
    core.save_game_settled_at(third.to_str().unwrap(), None, 0)
        .unwrap();
    let bytes = |p: &std::path::Path| std::fs::read(p).unwrap();
    assert!(bytes(&second) == bytes(&third), "a loaded save saves the same bytes");
    for path in [first, second, third] {
        let _ = std::fs::remove_file(path);
    }
    // A side street from the street's middle south: the street splits there.
    let side = [Vector2::new(0.0, 0.0), Vector2::new(0.0, -60.0)]
        .map(|p| Vector3::new(p.x, core.get_world_surface_height_internal(p), p.y))
        .to_vec();
    let outcome = core.commit_road(
        RoadCommitRequest {
            points: side,
            fwd_lanes: 1,
            bkw_lanes: 1,
            snap_to_existing_roads: true,
            profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
            median: None,
            parking: crate::simulation::network::graph::RoadParking::NONE,
            attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
            preview: None,
        },
        std::time::Instant::now(),
        Default::default(),
    );
    assert!(outcome.committed, "{}", outcome.rejection);
    core.prepare_site_queries();
    assert_fresh(&core, "split");
    let before = ramp_bits(&core);
    // A held Raise with Roads follow over the street between the houses.
    core.game_terrain_roads_follow = true;
    let at = Vector2::new(0.0, 0.0);
    assert!(super::street_follow::hold(
        &mut core,
        crate::nodes::sim::editing::TerrainBrushMode::Raise,
        at,
        30.0,
        1.0,
        0.5,
    ));
    core.prepare_site_queries();
    assert_fresh(&core, "Roads follow release");
    let released = ramp_bits(&core);
    assert_ne!(released, before, "the ramps followed the street");
    assert!(core.undo_action_internal(), "undo the stroke");
    core.prepare_site_queries();
    assert_fresh(&core, "stroke undo");
    assert_eq!(ramp_bits(&core), before, "the stroke's undo restores the ramps");
    assert!(core.redo_terrain_action_internal(), "redo the stroke");
    core.prepare_site_queries();
    assert_fresh(&core, "stroke redo");
    assert_eq!(ramp_bits(&core), released, "redo repeats the ramps");
    // An asset reload re-derives every site.
    core.allocator
        .refresh_building_sites_after_asset_reload(core.config.zone_cell_m);
    core.rebuild_building_entrances_internal();
    core.publish_reloaded_building_site_changes();
    assert_fresh(&core, "asset reload");
    assert_eq!(ramp_bits(&core), released, "a reload keeps the ramps");
}

// The parking products of each of `houses`: its lot proof, its kerb blockers and its door's
// catchment, as text (round R1c bar 3).
fn parking_products(core: &SimCore, houses: &[usize]) -> Vec<String> {
    use crate::simulation::parking::kerb::kerb_blockers;
    use crate::simulation::parking::lots::lot_proof;
    houses
        .iter()
        .map(|&h| {
            let graph = &core.region_graph;
            let lot = lot_proof(&core.allocator, h, graph, &core.transit_network.roadbed);
            let blockers = kerb_blockers(&core.allocator, h, graph, &lot.bays);
            let handle = core.allocator.building_handles.handle(h).to_bits();
            format!(
                "{:?} {:?} {:?} {:?} {:?} {:?} {:?} {blockers:?} {:?}",
                lot.bays,
                lot.issues,
                lot.docks,
                lot.dock_issues,
                lot.dock_ways,
                lot.tail_in,
                lot.car_ways,
                core.parking.candidate_products(handle),
            )
        })
        .collect()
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

// Round R1c bar 3: a ramp-only change (every house's ramps resolved again over ground that had
// none) stays out of parking's journal. Each house's lot proof, kerb blockers and catchment are
// bitwise those of the house with its ramps and without; the poses of the cars on the ramps,
// the houses' bay paint and their lot edges still follow the ground.
#[test]
fn a_ramp_only_change_keeps_parking_and_marks_the_ground() {
    use crate::simulation::parking::{Bay, PlaceSource};
    let mut core = street_on(|c| slope(c, Vector2::new(0.0, 1.0), 25.6), &straight(0.0));
    let houses = houses(&mut core, &[0.35, 0.65]);
    core.publish_pending_building_site_changes();
    // A bay of each house on its ramp, between its first two rulings, with a car on it.
    let mut bays = Vec::new();
    for (n, &h) in houses.iter().enumerate() {
        let ramp = core.allocator.building_sites[h].ramps.iter().next().unwrap();
        let [a, b] = [ramp.rulings[0], ramp.rulings[1]];
        let at = (a.pad + a.road + b.pad + b.road) * 0.25;
        let y = core.get_world_surface_height_internal(at);
        bays.push([at.x, at.y]);
        let building = core.allocator.building_handles.handle(h).to_bits();
        core.parking.add_place(
            PlaceSource::Building { building, anchor: 1_000 + n as u32 },
            Bay {
                identity: [building, 1_000 + n as u64],
                position: [at.x, y, at.y],
                path: [[at.x, at.y]; 4],
                heading: ramp.facing.y.atan2(ramp.facing.x),
                width: 2.5,
                length: 5.0,
            },
        );
    }
    core.parking.fill_test_fleet();
    let with_ramps = parking_products(&core, &houses);
    // The ground without ramps, rebuilt everywhere.
    for &h in &houses {
        core.allocator.building_sites[h].ramps = Default::default();
    }
    core.allocator.reindex_site_clients();
    core.record_graded_reset();
    assert_eq!(parking_products(&core, &houses), with_ramps, "parking reads no ramp");
    // The poses of the cars on the test's bays, in the bays' order (`PARCEL-12` round p12-P1-1b:
    // a house on a parcel has its recipe's places too, whose cars stand on its pad); every
    // published pose is checked against a fresh solve (`settled_poses`).
    let on_ramps = |core: &mut SimCore, stage: &str| -> Vec<[u32; 12]> {
        settled_poses(core, stage);
        let mut poses: Vec<([u32; 2], [u32; 12])> = (core.parking.published_poses().into_iter())
            .filter(|(_, _, position, _, _)| bays.contains(&[position[0], position[2]]))
            .map(|(_, _, position, _, pose)| {
                ([position[0], position[2]].map(f32::to_bits), pose.map(f32::to_bits))
            })
            .collect();
        poses.sort();
        poses.into_iter().map(|(_, pose)| pose).collect()
    };
    let flat = on_ramps(&mut core, "without ramps");
    assert_eq!(flat.len(), houses.len(), "a car on each ramp");
    // The ramp-only change.
    core.allocator.ramps_all_pending = true;
    core.publish_pending_building_site_changes();
    assert_fresh(&core, "ramp-only change");
    assert!(core.allocator.parking_site_changes.is_empty());
    assert_eq!(parking_products(&core, &houses), with_ramps, "parking published nothing");
    let handles: Vec<u64> = houses
        .iter()
        .map(|&h| core.allocator.building_handles.handle(h).to_bits())
        .collect();
    let (paint, edges) = (core.parking.paint_marked(), core.lot_edges.marked());
    for handle in &handles {
        assert!(paint.contains(handle), "the bay paint of {handle} is marked: {paint:?}");
        assert!(edges.contains(handle), "the lot edges of {handle} are marked: {edges:?}");
    }
    let sloped = on_ramps(&mut core, "with ramps");
    assert_eq!(sloped.len(), flat.len(), "no car left its bay");
    assert!(
        sloped.iter().zip(&flat).all(|(a, b)| a != b),
        "every car on a ramp stands on the ramp's ground"
    );
}

// Round R4's full comparison at a cut (part 4 of analysis F5's prototype): two streets along
// a 15 % slope 56 m apart (25 % until `TERRAIN-82`, where an upper house's pad stands farther
// above the lower street than 1:2 from its back edge allows; 20 % until `TERRAIN-83`, where the
// pads of neighbouring houses on the two streets differ by more than the neighbour rule
// allows), the houses between them facing either street in turn and more on their outer sides.
// A lower house's pad stands in a cut below the base; beside it, the ground the pad's cut holds
// below the base is lifted in the second pass by the fill of the next upper house's pad, a site
// the first pass leaves out (its cone does not bind the base there) and the lift's gather adds.
// Every indexed query over the band between the streets equals the index-free reference.
#[test]
fn a_cut_beside_houses_answers_every_query_as_the_reference() {
    let grade = 0.15f32;
    // A plane through the lower street's line, so the brush's height step holds it.
    let shape = |c: &mut SimCore| {
        c.slope_terrain_internal(
            Vector2::ZERO,
            256.0,
            Vector2::new(0.0, -128.0),
            -128.0 * grade,
            Vector2::new(0.0, 128.0),
            128.0 * grade,
            200.0,
        )
    };
    let mut core = street_on(shape, &straight(0.0));
    let asset = register_lawn_yard(&mut core);
    let place = |core: &mut SimCore, edge, side, ts: &[f32]| {
        for &t in ts {
            place_yard_at(core, edge, side, t, &asset).expect("a house");
        }
    };
    // Stations 32 m apart (`PARCEL-12` round p12-P1-1b): a station's stroke is 31 m wide, where
    // the cell lots stood 24 m apart at 0.3, 0.45, 0.6 and 0.75.
    place(&mut core, 0, 1.0, &[0.2, 0.4, 0.6, 0.8]);
    place(&mut core, 0, -1.0, &[0.2, 0.6]);
    let upper: Vec<Vector3> = [Vector2::new(-80.0, 56.0), Vector2::new(80.0, 56.0)]
        .iter()
        .map(|&p| Vector3::new(p.x, core.get_world_surface_height_internal(p), p.y))
        .collect();
    crate::nodes::sim::core::tests::graded_stage::commit(&mut core, &upper, None);
    let upper_edge = (0..core.region_graph.edges().len())
        .find(|&e| {
            !core.region_graph.edges()[e].deleted
                && BuildingAllocator::sample_pos_on_edge(&core.region_graph, e, 0.5).y > 40.0
        })
        .expect("the upper street");
    place(&mut core, upper_edge, 1.0, &[0.4, 0.8]);
    place(&mut core, upper_edge, -1.0, &[0.2, 0.4, 0.6, 0.8]);
    core.prepare_site_queries();
    core.publish_pending_building_site_changes();
    assert_fresh(&core, "the cut");
    let points = (0..81).flat_map(|i| {
        (0..37).map(move |j| [-40.0 + 0.5 * f64::from(i), 18.0 + 0.5 * f64::from(j)])
    });
    let compared = compare_every_query(&core.graded_surface(), points, "the cut");
    eprintln!("TERRAIN-78 R4 full comparison at the cut: {compared:?}");
    assert!(
        compared.lifts > 0 && compared.lift_gathers > 0 && compared.lift_sites > 0,
        "the second pass lifts values from the lift's gather, which adds sites: {compared:?}"
    );
}
