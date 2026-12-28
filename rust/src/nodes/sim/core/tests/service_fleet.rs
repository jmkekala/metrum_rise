// SPDX-License-Identifier: GPL-3.0-or-later

//! The service vehicles on the streets of a small town (`docs/traffic.md` "Service vehicles").

use std::collections::{HashMap, HashSet};

use godot::prelude::{Vector2, Vector3};

use super::super::service_fleet::{Doing, Duty};
use super::super::street_scene::{add_street, blank_world_of, place_explicit, plane};
use super::SimCore;
use crate::nodes::sim::render::lane_pose::sample_lane_pose;
use crate::simulation::economy::agents::{BodySource, RoadBody};

pub(super) const DEPOT: &str = "upkeep:building.government.katuvarikko";
pub(super) const STATION: &str = "upkeep:building.government.jateasema";

// Six streets in two blocks, with the depot and the waste station on the outer ones.
pub(super) fn town() -> SimCore {
    let mut core = blank_world_of(1024.0, |core| plane(core, Vector2::ZERO));
    let mods = concat!(env!("CARGO_MANIFEST_DIR"), "/../godot/bootstrap/mods");
    super::strand_dump::use_packs(&mut core, mods);
    let at = Vector2::new;
    for street in [
        [at(-240.0, -120.0), at(240.0, -120.0)],
        [at(-240.0, 120.0), at(240.0, 120.0)],
        [at(-200.0, -160.0), at(-200.0, 160.0)],
        [at(0.0, -160.0), at(0.0, 160.0)],
        [at(200.0, -160.0), at(200.0, 160.0)],
    ] {
        add_street(&mut core, &street).unwrap();
    }
    core.precompute_road_mesh_data();
    core
}

pub(super) fn put(core: &mut SimCore, asset: &str, z: f32) -> usize {
    let mut why = String::new();
    for k in 0..12 {
        match place_explicit(core, asset, Vector2::new(-150.0 + 25.0 * k as f32, z)) {
            Ok(i) => return i,
            Err(refused) => why = refused,
        }
    }
    panic!("no room for {asset}: {why}")
}

// Along a street with junctions the preview refuses exactly what the click refuses.
#[test]
fn a_preview_near_a_junction_says_what_the_click_does() {
    let mut core = town();
    let mut answers = std::collections::BTreeMap::new();
    for asset in [STATION, DEPOT] {
        for (k, z) in (0..100).flat_map(|k| [(k, -180.0), (k, -90.0)]) {
            let at = Vector2::new(-200.0 + 4.0 * k as f32, z);
            core.adopt_book_and_seal_take();
            let shown = core
                .get_service_building_placement_preview_internal(asset, at.x, at.y)
                .map(|hover| hover.preview.rejection.map(|r| format!("{r:?}")))
                .unwrap_or_else(|refused| Some(format!("{refused:?}")));
            let built = place_explicit(&mut core, asset, at);
            assert_eq!(shown, built.as_ref().err().cloned(), "{asset} at {at}");
            *answers.entry(shown).or_insert(0) += 1;
            if let Ok(index) = built {
                assert!(core.bulldoze_building(index));
            }
        }
    }
    assert!(answers.len() > 1 && answers.contains_key(&None), "some are refused, some not: {answers:?}");
}

#[test]
fn each_base_has_two_vehicles_out_and_they_keep_apart() {
    let mut core = town();
    put(&mut core, DEPOT, 165.0);
    put(&mut core, STATION, -180.0);
    core.time.speed_multiplier = 1.0;
    let mut streets: HashMap<u32, HashSet<(i32, i32)>> = HashMap::new();
    for frame in 0..12_000 {
        core.step_frame(0.05);
        let seen: Vec<_> = core.seen_services().filter(|v| v.on_lane).collect();
        for (n, a) in seen.iter().enumerate() {
            let square = ((a.at.x / 60.0).round() as i32, (a.at.z / 60.0).round() as i32);
            streets.entry(a.id).or_default().insert(square);
            for b in &seen[n + 1..] {
                let apart = Vector2::new(a.at.x - b.at.x, a.at.z - b.at.z).length();
                assert!(apart > 1.9, "frame {frame}: {} and {} are {apart} m apart", a.id, b.id);
            }
        }
    }
    // A click on one finds it, and its card says something of each.
    let seen: Vec<_> = core.seen_services().map(|v| (v.id, v.at, v.on_lane)).collect();
    for (id, at, on_lane) in seen {
        let near = core.service_near(Vector2::new(at.x, at.z), 3.0).unwrap();
        assert!(near.0 == id && near.1 < 0.01);
        let card = core.service_closer(id).unwrap();
        assert!((0.0..=1.0).contains(&card.load));
        assert_eq!(card.doing == Doing::AtBase, !on_lane, "{id} {:?}", card.doing);
    }
    assert!(core.service_near(Vector2::new(0.0, 480.0), 3.0).is_none());
    assert!(core.service_closer(9_999).is_none());
    let duties: Vec<Duty> = core.seen_services().map(|v| v.duty).collect();
    assert_eq!(duties.iter().filter(|&&d| d == Duty::Sweep).count(), 2);
    assert_eq!(duties.iter().filter(|&&d| d == Duty::Collect).count(), 2);
    // Ten minutes take a sweeper at walking pace round some blocks.
    for (id, squares) in &streets {
        assert!(squares.len() >= 12, "vehicle {id} saw only {} places", squares.len());
    }
    assert_eq!(streets.len(), 4);
}

#[test]
fn a_base_that_goes_takes_its_vehicles_along() {
    let mut core = town();
    let depot = put(&mut core, DEPOT, 165.0);
    core.time.speed_multiplier = 1.0;
    let first = (0..100).find(|_| {
        core.step_frame(0.05);
        core.seen_services().count() == 2
    });
    assert!(first.is_some_and(|frame| frame < 5));
    core.allocator.buildings[depot].asset_id = "gone".into();
    core.allocator.building_ref_revision += 1;
    core.step_frame(0.05);
    assert_eq!(core.seen_services().count(), 0);
}

// How far apart two rectangles on the ground are along the axis that parts them most.
fn apart(a: &RoadBody, b: &RoadBody) -> f32 {
    let off = Vector2::new(b.pos.x - a.pos.x, b.pos.z - a.pos.z);
    let reach = |r: &RoadBody, way: Vector2| {
        r.dir.dot(way).abs() * r.half_length + r.dir.cross(way).abs() * r.half_width
    };
    [a.dir, a.dir.orthogonal(), b.dir, b.dir.orthogonal()].into_iter()
        .map(|way| off.dot(way).abs() - reach(a, way) - reach(b, way))
        .fold(f32::MIN, f32::max)
}

// The player stops well ahead of a truck (0) or right before its bumper (1), or drives on as it
// comes out beside them (2).
#[test]
fn a_garbage_truck_gets_past_the_player_or_goes_back_behind() {
    for case in 0..3 {
        let mut core = town();
        put(&mut core, STATION, -180.0);
        core.time.speed_multiplier = 1.0;
        // The trucks have nothing to stop for.
        core.services.player_collects = true;
        let mut player: Option<RoadBody> = None;
        let (mut truck, mut waited, mut held) = (0, 0.0_f32, false);
        let (mut out, mut past, mut away) = (0.0_f32, false, false);
        for frame in 0..6_000 {
            core.step_frame(0.05);
            let Some(p) = &mut player else {
                let found = core.service_on_lane().into_iter()
                    .find(|&(_, _, d, left, speed)| d > 25.0 && left > 110.0 && speed > 8.0);
                let Some((id, lane, d, ..)) = found else { continue };
                let gap = if case == 1 { 0.0 } else { 26.0 };
                let lane = &core.transit_network.lane_system.lanes[lane];
                let (pos, way) = sample_lane_pose(lane, d + 4.0 + 2.3 + 1.2 + gap).unwrap();
                let body = RoadBody {
                    id: u32::MAX, pos, dir: Vector2::new(way.x, way.z).normalized(),
                    half_length: 2.3, half_width: 0.92, speed: 0.0, siren: false,
                };
                truck = id;
                core.agents.set_road_bodies(BodySource::Player, &[body]);
                player = Some(body);
                continue;
            };
            let v = core.seen_services().find(|v| v.id == truck).unwrap();
            let body = RoadBody {
                id: truck, pos: v.at, dir: v.dir, half_length: 4.0, half_width: 1.28, speed: v.speed, siren: false,
            };
            let off = Vector2::new(v.at.x - p.pos.x, v.at.z - p.pos.z);
            let (ahead, side) = (off.dot(p.dir), p.dir.cross(off).abs());
            if let Some((_, s, heavy)) = core.driver_held_up() {
                (held, waited) = (heavy, waited.max(s));
            }
            if ahead.abs() < 25.0 {
                out = out.max(side);
                assert!(apart(&body, p) > 0.1, "{case}: {} m apart at {frame}", apart(&body, p));
            }
            past |= ahead > 7.5;
            if case == 2 && (away || side > 1.5) {
                away = true;
                p.speed = (p.speed + 0.1).min(8.0);
                let step = p.dir * p.speed * 0.05;
                p.pos += Vector3::new(step.x, 0.0, step.y);
                core.agents.set_road_bodies(BodySource::Player, &[*p]);
                if side < 0.05 && ahead < -8.0 {
                    break;
                }
            } else if past && side < 0.05 {
                break;
            }
            assert!(frame < 5_990, "{case}: never done: {ahead} ahead, {side} aside");
        }
        assert!(held && (1.0..12.0).contains(&waited), "{case}: honks after {waited}");
        assert!(out > if case == 2 { 1.5 } else { 3.3 }, "{case}: {out} m aside");
        assert_eq!(past, case != 2, "{case}");
    }
}

// What the fleet and the bins do in a saved city: `METRUM_SERVICE_SAVE`, `METRUM_SERVICE_MODS`.
#[test]
#[ignore = "manual look at a save: METRUM_SERVICE_SAVE, METRUM_SERVICE_MODS; release build"]
fn the_fleet_in_a_saved_city() {
    let save = std::env::var("METRUM_SERVICE_SAVE").expect("save");
    let mods = std::env::var("METRUM_SERVICE_MODS").expect("mods");
    crate::debug::work::set_city_checks(false);
    let mut core = super::strand_dump::load(&save, &mods);
    core.prepare_site_queries();
    let mut slow = 0.0_f64;
    for i in 0..core.allocator.buildings.len() {
        let started = std::time::Instant::now();
        let bins: Vec<_> = core.garbage_of(i).2.iter().map(|bin| bin.kind).collect();
        let took = started.elapsed().as_secs_f64() * 1e3;
        slow = slow.max(took);
        let walls = core.allocator.building_sites[i].yard_walls().count();
        let b = &core.allocator.buildings[i];
        eprintln!("{took:.2} ms {} {:?} walls {walls} {bins:?}", b.asset_id, b.zone_type);
    }
    eprintln!("slowest plan {slow:.2} ms");
    for asset in [DEPOT, STATION] {
        let spots: Vec<Vector2> = (core.allocator.buildings.iter())
            .flat_map(|b| {
                (0..16).map(|k| {
                    let turn = Vector2::from_angle(k as f32 * std::f32::consts::TAU / 16.0);
                    Vector2::new(b.center_x, b.center_y) + turn * 60.0
                })
            })
            .collect();
        let placed = spots.into_iter().find_map(|p| place_explicit(&mut core, asset, p).ok());
        eprintln!("{asset}: {:?}", placed.map(|i| core.building_key(i)));
    }
    core.time.speed_multiplier = 1.0;
    // By vehicle: the frames it stood since it last moved, and its longest stand.
    let mut stood: HashMap<u32, (u32, u32)> = HashMap::new();
    let (mut overlaps, mut deepest) = (0_u32, 0.0_f32);
    for frame in 0..216_000 {
        core.step_frame(1.0 / 30.0);
        for v in core.seen_services() {
            let (now, longest) = stood.entry(v.id).or_default();
            *now = if v.speed > 0.05 { 0 } else { *now + 1 };
            if *now > *longest {
                *longest = *now;
                if *now % 3_000 == 0 {
                    eprintln!("{} stands for {} s at {} s", v.id, *now / 30, frame / 30);
                    for hold in core.service_holds() {
                        eprintln!("       {hold}");
                    }
                }
            }
        }
        let deep = core.service_overlap();
        overlaps += u32::from(deep > 0.3);
        if deep > deepest + 0.2 {
            deepest = deep;
            eprintln!("overlap of {deep:.1} m at {} s", frame / 30);
            for hold in core.service_holds() {
                eprintln!("       {hold}");
            }
        }
        if frame % 18_000 == 0 {
            let rows: Vec<String> = (core.seen_services())
                .map(|v| {
                    format!(
                        "{}{:?} ({:.0},{:.0}) {:.1} m/s{}{}",
                        v.id, v.duty, v.at.x, v.at.z, v.speed,
                        if v.on_lane { "" } else { " yard" },
                        if v.works { " bins" } else { "" },
                    )
                })
                .collect();
            eprintln!("{:>4} s loads {:?}: {}", frame / 30, core.service_loads(), rows.join("; "));
        }
    }
    eprintln!("frames with an overlap {overlaps}, deepest {deepest:.1} m");
    for (id, (_, longest)) in stood {
        eprintln!("{id} stood for {} s at most", longest / 30);
    }
}
