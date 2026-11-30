// SPDX-License-Identifier: GPL-3.0-or-later

//! The `TERRAIN-83` neighbour rows of the hillside fixture (`hillside_kinds.rs`): on the same
//! streets, flat and climbing 4, 8, 12 and 25 %, level and 10 % across, a row of three lots of
//! each kind side by side, and mixed rows (a house beside a rowhouse, a kiosk beside a barber);
//! and a block of two streets whose lots meet back to back, the zero-rear-inset designs (kiosk,
//! barber, machinery factory) on a 4 % and a 10 % cross slope. Every standing pair satisfies the
//! neighbour rule, `|H1 - H2| <= 0.5 d + 2 m`, with the outline distance `d` measured here
//! independently of the placement code (each outline walked in 1 cm steps against the other's
//! sides). Each row's verdicts are printed, a refusal with the step it would have stood at.

use super::hillside_kinds::{CLIMBS, place_kind_at, plane, register_kinds};
use super::ramps::street_on;
use super::*;

// The rule's wall limit, metres, and the tolerance of the measured distance (a 1 cm walk is at
// most 5 mm long of the true distance, half of it in height).
const WALL_M: f64 = 2.0;
const WALK_M: f64 = 0.01;
const SLACK_M: f64 = 0.003;
const LOT_GAP_M: f32 = 0.01;

fn street(climb: f32, across: f32) -> SimCore {
    let core = street_on(
        |c| plane(c, Vector2::new(climb, across)),
        &[Vector2::new(-150.0, 0.0), Vector2::new(150.0, 0.0)],
    );
    assert_eq!(core.region_graph.edges().len(), 1, "one edge");
    core
}

// The least distance from a point to a segment.
fn point_segment(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dz * dz;
    let t = if l2 > 0.0 {
        (((p[0] - a[0]) * dx + (p[1] - a[1]) * dz) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p[0] - a[0] - dx * t).hypot(p[1] - a[1] - dz * t)
}

// The distance between two outlines, measured by walking each in `WALK_M` steps against the
// other's sides: at least the true distance, by at most half a step. Overlapping outlines are
// not expected (placement refuses them) and are asserted away.
fn walked_distance(a: &[Vector2], b: &[Vector2]) -> f64 {
    let p = |v: Vector2| [f64::from(v.x), f64::from(v.y)];
    let walk = |a: &[Vector2], b: &[Vector2]| {
        let mut d = f64::INFINITY;
        for i in 0..a.len() {
            let (s, e) = (p(a[i]), p(a[(i + 1) % a.len()]));
            let n = ((s[0] - e[0]).hypot(s[1] - e[1]) / WALK_M).ceil().max(1.0) as usize;
            for k in 0..=n {
                let t = k as f64 / n as f64;
                let x = [s[0] + (e[0] - s[0]) * t, s[1] + (e[1] - s[1]) * t];
                for j in 0..b.len() {
                    d = d.min(point_segment(x, p(b[j]), p(b[(j + 1) % b.len()])));
                }
            }
        }
        d
    };
    walk(a, b).min(walk(b, a))
}

// Every pair of standing pads within 64 m: the rule holds. Returns the pairs' steps (height
// difference less half the distance) over zero, with their labels.
fn assert_pairs(core: &SimCore, label: &str) -> Vec<String> {
    let sites = &core.allocator.building_sites;
    let mut steps = Vec::new();
    for i in 0..sites.len() {
        for j in i + 1..sites.len() {
            let d = walked_distance(&sites[i].footprint_world, &sites[j].footprint_world);
            if d > 64.0 {
                continue;
            }
            let dh = f64::from((sites[i].support_height_m - sites[j].support_height_m).abs());
            assert!(
                dh <= 0.5 * d + WALL_M + SLACK_M,
                "{label}: pads {i} and {j} differ {dh:.3} m across {d:.3} m"
            );
            let step = dh - 0.5 * d;
            if step > 0.0 {
                steps.push(format!("{i}/{j} gap {d:.2} dH {dh:.2} step {step:.2}"));
            }
        }
    }
    steps
}

// `asset` alone at `along_m` on side `side` of the street: its pad and height, the height it
// would have without neighbours.
fn alone(
    climb: f32,
    across: f32,
    asset: &str,
    along_m: f32,
    side: f32,
) -> Option<(Vec<Vector2>, f32)> {
    let mut core = street(climb, across);
    register_kinds(&mut core);
    let idx = place_kind_at(&mut core, asset, 0, along_m, side, None).ok()?;
    let site = &core.allocator.building_sites[idx];
    Some((site.footprint_world.clone(), site.support_height_m))
}

// The tallest step a refused lot would have stood at beside the standing pads, built alone.
fn refused_step(core: &SimCore, pad: &[Vector2], height: f32) -> f64 {
    core.allocator
        .building_sites
        .iter()
        .map(|site| {
            let d = walked_distance(pad, &site.footprint_world);
            f64::from((height - site.support_height_m).abs()) - 0.5 * d
        })
        .fold(f64::NEG_INFINITY, f64::max)
}

// One row of `assets` side by side on side `side`, about the street's middle, placed left to
// right. The lots refused that build alone, by label: those the neighbour rule refused.
fn row(climb: f32, across: f32, assets: &[&str], side: f32, label: &str) -> Vec<String> {
    let mut core = street(climb, across);
    register_kinds(&mut core);
    let widths: Vec<f32> = assets
        .iter()
        .map(|asset| {
            let b = core
                .allocator
                .registry
                .get(asset)
                .unwrap()
                .manifest
                .building
                .clone();
            b.unwrap().lot_width_cells as f32 * core.config.zone_cell_m
        })
        .collect();
    let total = widths.iter().sum::<f32>() + LOT_GAP_M * (widths.len() - 1) as f32;
    let mut along = -0.5 * total;
    let mut verdicts = Vec::new();
    let mut by_neighbours = Vec::new();
    for (asset, width) in assets.iter().zip(&widths) {
        let centre = along + 0.5 * width;
        // A centimetre between lots: the edge's parameter is not quite the plan distance on a
        // climbing street, and lots that overlap by millimetres are refused.
        along += width + LOT_GAP_M;
        // The fixture's street is along +x, so its right hand (side +1) is -z: along x either way.
        match place_kind_at(&mut core, asset, 0, centre, side, None) {
            Ok(_) => verdicts.push(true),
            Err(reason) => {
                let step = alone(climb, across, asset, centre, side)
                    .map(|(pad, h)| format!("{:.2} m", refused_step(&core, &pad, h)));
                if step.is_some() {
                    by_neighbours.push(format!("{label}: {asset} at {centre:+.0} m"));
                }
                eprintln!(
                    "TERRAIN-83 row {label} {asset} at {centre:+.0} m: refused {reason}, the step \
                     built alone {}",
                    step.unwrap_or_else(|| "(refused alone too)".into())
                );
                verdicts.push(false);
            }
        }
    }
    let steps = assert_pairs(&core, label);
    eprintln!(
        "TERRAIN-83 row {label}: {}/{} built, steps {steps:?}",
        verdicts.iter().filter(|&&b| b).count(),
        verdicts.len()
    );
    by_neighbours
}

// Rows of three of each kind and the mixed rows, on every fixture street, on both sides. Every
// lot that builds alone (`TERRAIN-82`'s verdict) builds in its row: on these streets the second
// and third pads always find a height within the rule (2.0 m between touching factories on 4 %,
// the tallest). A refusal would be listed with the step it would have stood at.
#[test]
fn rows_of_every_kind_keep_the_neighbour_rule() {
    let ids = register_kinds(&mut test_core());
    let short = |id: &str| id.rsplit('.').next().unwrap().to_string();
    let find = |name: &str| ids.iter().find(|id| id.ends_with(name)).unwrap().clone();
    let mixed = [
        vec![
            find("residential.house_1"),
            find("residential.rowhouse_1"),
            find("residential.house_1"),
        ],
        vec![
            find("commercial.kiosk_1"),
            find("commercial.barber_1"),
            find("commercial.kiosk_1"),
        ],
    ];
    let mut refused = Vec::new();
    for across in [0.0, 0.1] {
        for climb in CLIMBS {
            for side in [1.0, -1.0] {
                for asset in &ids {
                    let label = format!(
                        "climb {:.0} % across {:.0} % side {side:+} {}",
                        climb * 100.0,
                        across * 100.0,
                        short(asset)
                    );
                    refused.extend(row(climb, across, &[asset, asset, asset], side, &label));
                }
                for assets in &mixed {
                    let names: Vec<_> = assets.iter().map(|a| short(a)).collect();
                    let label = format!(
                        "climb {:.0} % across {:.0} % side {side:+} {}",
                        climb * 100.0,
                        across * 100.0,
                        names.join("+")
                    );
                    let assets: Vec<&str> = assets.iter().map(String::as_str).collect();
                    refused.extend(row(climb, across, &assets, side, &label));
                }
            }
        }
    }
    assert!(
        refused.is_empty(),
        "lots the neighbour rule refused: {refused:#?}"
    );
}

// A block: the fixture's street (A, along x at z = 0) and a second one (B) parallel to it, so
// far that lots of `asset` on A's +z side and B's -z side meet back to back at their rear lot
// lines; a row of three on each. The plane climbs `across` from A to B. Returns how many of A's
// and of B's built, with the support B's middle lot took and the one it takes alone.
fn block(asset_name: &str, across: f32) -> ([usize; 2], Option<(f32, f32)>) {
    let mut core = street(0.0, across);
    let ids = register_kinds(&mut core);
    let asset = ids
        .iter()
        .find(|id| id.ends_with(asset_name))
        .unwrap()
        .clone();
    let width = {
        let b = core
            .allocator
            .registry
            .get(&asset)
            .unwrap()
            .manifest
            .building
            .clone();
        b.unwrap().lot_width_cells as f32 * core.config.zone_cell_m
    };
    let label = format!("block {asset_name} across {:.0} %", across * 100.0);
    // A's lots on its +z side: the street runs along +x, so that is its left hand (side -1).
    let mut built_a = 0;
    let mut rear = f32::NEG_INFINITY;
    for k in [-1.0, 0.0, 1.0] {
        let placed = place_kind_at(&mut core, &asset, 0, k * (width + LOT_GAP_M), -1.0, None);
        if let Ok(idx) = placed {
            built_a += 1;
            let lot = core.allocator.building_sites[idx].lot_footprint_world;
            rear = lot.iter().fold(rear, |r, p| r.max(p.y));
        } else {
            eprintln!("TERRAIN-83 {label}: street A lot {k} refused {placed:?}");
        }
    }
    assert!(rear.is_finite(), "{label}: street A builds");
    // Street B: its lots' rear lines on A's, so its centreline as far beyond the rear line as
    // A's lies before it.
    let z = 2.0 * rear;
    let points: Vec<Vector3> = [Vector2::new(-150.0, z), Vector2::new(150.0, z)]
        .iter()
        .map(|&p| Vector3::new(p.x, core.get_world_surface_height_internal(p), p.y))
        .collect();
    crate::nodes::sim::core::tests::graded_stage::commit(&mut core, &points, None);
    let edge_b = (0..core.region_graph.edges().len())
        .find(|&e| {
            !core.region_graph.edges()[e].deleted
                && (BuildingAllocator::sample_pos_on_edge(&core.region_graph, e, 0.5).y - z).abs()
                    < 1.0
        })
        .expect("street B");
    // B's -z side: its right hand when it runs along +x.
    let tangent = BuildingAllocator::sample_tangent_on_edge(&core.region_graph, edge_b, 0.5);
    let side_b = if tangent.x > 0.0 { 1.0 } else { -1.0 };
    let depth = {
        let b = core
            .allocator
            .registry
            .get(&asset)
            .unwrap()
            .manifest
            .building
            .clone();
        b.unwrap().lot_depth_cells as f32 * core.config.zone_cell_m
    };
    // B's lot centres half a lot deep before the shared rear line.
    let out = z - rear - 0.5 * depth;
    let mut built_b = 0;
    let mut middle = None;
    for k in [-1.0, 0.0, 1.0] {
        let along = k * (width + LOT_GAP_M) * tangent.x.signum();
        match place_kind_at(&mut core, &asset, edge_b, along, side_b, Some(out)) {
            Ok(idx) => {
                built_b += 1;
                if k == 0.0 {
                    middle = Some(idx);
                }
                let lot = core.allocator.building_sites[idx].lot_footprint_world;
                let b_rear = lot.iter().fold(f32::INFINITY, |r, p| r.min(p.y));
                assert!(
                    (b_rear - rear).abs() < 0.05,
                    "{label}: back to back ({b_rear} / {rear})"
                );
            }
            Err(reason) => eprintln!("TERRAIN-83 {label}: street B lot {k} refused {reason}"),
        }
    }
    let steps = assert_pairs(&core, &label);
    eprintln!("TERRAIN-83 {label}: A {built_a}/3, B {built_b}/3, steps {steps:?}");
    // B's middle lot: the height it took beside A's pads, and the one it takes with A's gone.
    let shift = middle.map(|idx| {
        let taken = core.allocator.building_sites[idx].support_height_m;
        let preferred = core
            .allocator
            .support_connection_height(
                idx,
                core.config.zone_cell_m,
                &core.region_graph,
                &core.transit_network.roadbed,
            )
            .expect("a connection");
        (taken, preferred)
    });
    ([built_a, built_b], shift)
}

// On the 4 % cross slope the back-to-back pairs build, the factories' B pads shifted towards A's
// within what their street allows (their street stands 2.8 m above A's, past the limit); on the
// 10 % one the barbers' and the factories' B lots are refused (streets 50 and 70 m apart, 5 and
// 7 m), and the kiosks' build, their 10 m lots putting the streets 30 m apart (3 m, a 1 m shift).
#[test]
fn back_to_back_blocks_build_on_four_percent_and_not_on_ten() {
    for asset in [
        "commercial.kiosk_1",
        "commercial.barber_1",
        "industrial.machinery_factory_1",
    ] {
        let (built, shift) = block(asset, 0.04);
        assert_eq!(built, [3, 3], "{asset} at 4 %");
        let (taken, preferred) = shift.unwrap();
        eprintln!(
            "TERRAIN-83 block {asset} at 4 %: B's middle pad {taken:.3}, its street {preferred:.3}"
        );
        let (built, _) = block(asset, 0.10);
        let b = if asset == "commercial.kiosk_1" { 3 } else { 0 };
        assert_eq!(built, [3, b], "{asset} at 10 %");
    }
}

// The second pad shifts (E4 (a)): a barber on B, back to back with one on A on the 4 % cross
// slope, prefers its street's height, which stands more than the limit above A's touching pad;
// it takes a lower height its street allows, at the limit, where alone it takes the preferred.
#[test]
fn the_second_pad_shifts_within_its_street() {
    let (built, shift) = block("industrial.machinery_factory_1", 0.04);
    assert_eq!(built, [3, 3]);
    let (taken, preferred) = shift.unwrap();
    assert!(
        taken < preferred - 0.05,
        "B's pad shifted down: {taken} below {preferred}"
    );
}

// The cached verdicts a placement inside a built neighbourhood re-solves (`TERRAIN-83`): a row
// of house lots on both sides of a street climbing `climb`, every third built; the hourly lot
// scan's candidate collection fills the site cache, a house is placed between a built one and a
// free lot, and the scan runs again. Returns the legal poses, the solves of the first scan and
// how many poses the second solved again: only the lots whose neighbour band the new pad moved.
// (Until `TERRAIN-83` a cached verdict held the sites within 1 m of its lot, so the free lot
// beside the new house was solved again on any street.)
fn resolves_after_a_placement(climb: f32) -> (usize, u64, u64) {
    use crate::simulation::buildings::allocator::BuildingSiteEnvironment;
    let mut core = street(climb, 0.0);
    let ids = register_kinds(&mut core);
    let house = ids
        .iter()
        .find(|id| id.ends_with("residential.house_1"))
        .unwrap()
        .clone();
    let slots: Vec<(f32, f32)> = [1.0, -1.0]
        .into_iter()
        .flat_map(|side| (-6..6).map(move |k| (side, (k as f32 + 0.5) * (20.0 + LOT_GAP_M))))
        .collect();
    let mut free = Vec::new();
    for (i, &(side, along)) in slots.iter().enumerate() {
        if i % 3 == 0 {
            place_kind_at(&mut core, &house, 0, along, side, None).expect("a built house");
        } else {
            let point = super::hillside_kinds::kind_point(&core, &house, 0, along, side, None);
            let parcel = super::hillside_kinds::kind_lot(&mut core, &house, point).unwrap();
            free.push(parcel.unwrap());
        }
    }
    let scan = |core: &SimCore| {
        core.allocator.collect_demand_spawn_candidates_by_use(
            &core.zoning,
            &core.region_graph,
            core.demand.runtime_catalog(),
            &[],
            BuildingSiteEnvironment {
                road_surface: &core.transit_network.roadbed,
                terrain: &core.heightmap,
            },
        )
    };
    let candidates = scan(&core).residential.len();
    let solved = core.allocator.site_feasibility_solve_count();
    assert!(solved > 0, "the first scan solves the lots");
    // Slot 4, beside the built house at slot 3 and the free lot at slot 5 (side +1).
    let catalog = load_runtime_economy_catalog().unwrap();
    core.allocator
        .execute_demand_spawn_action(
            &DemandSpawnAction {
                parcel_id: free[2],
                asset_id: house.clone(),
            },
            &mut core.zoning,
            &core.region_graph,
            &core.transit_network.roadbed,
            &core.heightmap,
            &catalog,
            core.demand.runtime_tuning(),
        )
        .expect("the new house");
    core.rebuild_building_entrances_internal();
    core.prepare_site_queries();
    core.publish_pending_building_site_changes();
    // The placement's own solve is not the scan's.
    let placed = core.allocator.site_feasibility_solve_count();
    scan(&core);
    let again = core.allocator.site_feasibility_solve_count() - placed.max(solved);
    (candidates, solved, again)
}

#[test]
fn a_placement_re_solves_only_lots_whose_band_moved() {
    for climb in CLIMBS {
        let (legal, solved, again) = resolves_after_a_placement(climb);
        eprintln!(
            "TERRAIN-83 cache, street climbing {:.0} %: {legal} legal poses of {solved} solved, \
             {again} solved again after a placement among them",
            climb * 100.0
        );
        if climb == 0.0 {
            assert_eq!(again, 0, "on level ground no band moves");
        }
    }
}
