// SPDX-License-Identifier: GPL-3.0-or-later

//! Garbage that builds up in a small town, and stays through a save (`docs/vehicles.md` "Garbage
//! collection"). How one building's bins fill is tested in `buildings/bin_fill.rs`.

use godot::prelude::Vector2;

use super::super::street_scene::{
    add_street, blank_world_of, place_explicit, place_kind_at, plane, station_width,
};
use crate::assets::test_pack::frozen_entries;
use super::SimCore;
use super::service_rounds_fixtures::{DEPOT, STATION, put, town};
use crate::assets::{AssetManifest, MeshPart};
use crate::simulation::buildings::allocator::building_local_xz_pos;
use crate::simulation::buildings::bins::{BinKind, corners, is_apart};
use crate::simulation::core::scheduler::SLOTS_PER_DAY;
use crate::simulation::zoning::ZoneType;

// Two workplaces of so many people, with bins as any other has them.
fn works(core: &mut SimCore) -> [usize; 2] {
    let placed = [(165.0, 6), (-180.0, 2)].map(|(z, workers)| {
        let i = put(core, DEPOT, z);
        let building = &mut core.allocator.buildings[i];
        (building.zone_type, building.worker_count) = (ZoneType::Commercial, workers);
        i
    });
    assert!(placed[0] != placed[1]);
    placed
}

fn days(core: &mut SimCore, count: u64) {
    for slot in 0..count * SLOTS_PER_DAY {
        if slot % SLOTS_PER_DAY == 0 {
            core.time.day_index += 1;
        }
        core.throw_garbage_away(slot);
    }
}

fn litres(core: &SimCore, i: usize) -> f32 {
    let garbage = core.saved_garbage();
    let store = garbage.stores.iter().find(|(k, _)| *k == i);
    store.map_or(0.0, |(_, store)| store.bins.iter().map(|bin| bin.litres).sum())
}

#[test]
fn a_street_nobody_looks_at_fills_the_same_way_every_time() {
    let run = || {
        let mut core = town();
        let works = works(&mut core);
        days(&mut core, 3);
        (works.map(|i| litres(&core, i)), core.saved_garbage())
    };
    let (filled, garbage) = run();
    assert!((filled[0] - 540.0).abs() < 0.1 && (filled[1] - 180.0).abs() < 0.1, "{filled:?}");
    assert_eq!(garbage, run().1);
}

#[test]
fn a_neighbour_that_goes_takes_only_its_own_garbage() {
    let mut core = town();
    let [first, second] = works(&mut core);
    days(&mut core, 1);
    let left = litres(&core, second);
    // Only the square of the building that goes is asked for again (`RENDER-162`).
    const SIDE_M: f32 = 64.0;
    let corner = Vector2::new(-256.0, -256.0);
    let stamps = |core: &mut SimCore| {
        core.prepare_site_queries();
        core.garbage_ground_stamps(corner, SIDE_M, 8)
    };
    let squares = [first, second].map(|i| {
        let b = &core.allocator.buildings[i];
        let at = ((Vector2::new(b.center_x, b.center_y) - corner) / SIDE_M).floor();
        at.y as usize * 8 + at.x as usize
    });
    let before = stamps(&mut core);
    assert_eq!(before, stamps(&mut core));
    for (k, stamp) in before.iter().enumerate() {
        let low = corner + Vector2::new((k % 8) as f32, (k / 8) as f32) * SIDE_M;
        assert_eq!(core.garbage_ground_stamps(low, SIDE_M, 1), [*stamp], "asked for alone");
    }
    assert!(core.bulldoze_building(first));
    let changed: Vec<usize> =
        before.iter().zip(stamps(&mut core)).enumerate().filter(|(_, (a, b))| *a != b).map(|(k, _)| k).collect();
    assert_eq!(changed, [squares[0]]);
    assert_ne!(squares[0], squares[1]);
    let garbage = core.saved_garbage();
    assert_eq!(garbage.stores.len(), 1);
    assert_eq!((garbage.stores[0].0, litres(&core, 0)), (0, left));
}

#[test]
fn a_save_keeps_the_garbage_and_one_without_gets_some() {
    let mut core = town();
    let [first, _] = works(&mut core);
    // Loading derives the zone of this stand-in workplace from its saved profile.
    core.allocator.buildings[first].zone_profile_runtime_id =
        crate::simulation::zoning::load_builtin_profile_registry().unwrap()
            .default_runtime_id_for_zone_type(ZoneType::Commercial).unwrap();
    days(&mut core, 4);
    let key = core.building_key(first);
    core.garbage_of(first);
    let fall = core.push_bin(key, 0, Vector2::RIGHT * 9.0).unwrap();
    let pieces = core.bin_litter(key, 0).to_vec();
    assert!(!pieces.is_empty());
    let bins = |core: &SimCore| -> Vec<_> {
        let stores = core.saved_garbage().stores;
        stores.into_iter().map(|(key, store)| (key, store.bins)).collect()
    };
    let saved = bins(&core);
    let path = std::env::temp_dir().join(format!("metrum_garbage_{}.sqlite", std::process::id()));
    let name = path.to_str().unwrap();
    core.save_game_settled(name, None).unwrap();
    core.load_game_internal(name).unwrap();
    assert_eq!(bins(&core), saved);
    core.prepare_site_queries();
    core.garbage_of(first);
    assert_eq!(core.filled_bin(key, 0).unwrap().fall, Some(fall));
    assert_eq!(core.bin_litter(key, 0), pieces);
    let file = rusqlite::Connection::open(&path).unwrap();
    file.execute_batch("ALTER TABLE garbage_bins DROP COLUMN falls").unwrap();
    drop(file);
    core.load_game_internal(name).unwrap();
    let mut upright = saved.clone();
    upright[0].1[0].fall = None;
    assert_eq!(bins(&core), upright);
    // A save from before the garbage was kept still loads.
    let file = rusqlite::Connection::open(&path).unwrap();
    file.execute_batch("DROP TABLE garbage_bins; DROP TABLE garbage_sweep;").unwrap();
    drop(file);
    core.load_game_internal(name).unwrap();
    let _ = std::fs::remove_file(&path);
    assert_ne!(bins(&core), saved);
}

// `CIV-03`: garbage costs the families of a building their points from the day its sign shows and
// until a truck has emptied its bins.
#[test]
fn garbage_is_left_with_the_sign_and_until_a_truck_has_been() {
    let mut core = town();
    let [i, _] = works(&mut core);
    let signed = |core: &SimCore| core.neglected_buildings(2).iter().any(|&(b, ..)| b == i);
    let mut since = None;
    for day in 1..30 {
        days(&mut core, 1);
        assert_eq!(core.garbage_is_left(i, 2), signed(&core), "day {day}");
        if signed(&core) {
            since = Some(day);
            break;
        }
    }
    assert!(since.is_some_and(|day| day > 2), "{since:?}");
    let key = core.building_key(i);
    for k in 0..core.stored_bins(key).len() {
        core.truck_empties(key, k);
    }
    assert!(!core.garbage_is_left(i, 2) && !signed(&core));
}

#[test]
fn empty_bin_waits_for_tomorrow_out_of_view() {
    let mut core = town();
    let [i, _] = works(&mut core);
    core.prepare_site_queries();
    let (key, _, _) = core.garbage_of(i);
    assert!(core.push_bin(key, 0, Vector2::RIGHT * 6.0).is_none());
    core.hold_bin(key, 0, true);
    assert!(core.push_bin(key, 0, Vector2::RIGHT * 8.0).is_none());
    core.hold_bin(key, 0, false);
    let f = core.push_bin(key, 0, Vector2::RIGHT * 8.0).unwrap();
    assert!(core.neglected_buildings(2).is_empty());
    assert!(!core.bins_are_due(key, 480));
    assert!(core.bin_litter(key, 0).is_empty());
    let near = godot::prelude::Vector3::from_array(f.at);
    let far = near * 10.0;
    assert!(!core.right_empty_bins(far));
    core.time.day_index += 1;
    assert!(!core.right_empty_bins(near));
    assert!(core.right_empty_bins(far));
    assert!(core.filled_bin(key, 0).unwrap().fall.is_none());
}

#[test]
fn truck_collects_partial_spill_after_an_hour() {
    let mut core = town();
    let i = put(&mut core, DEPOT, 165.0);
    put(&mut core, STATION, -180.0);
    core.allocator.buildings[i].zone_type = ZoneType::Commercial;
    core.allocator.buildings[i].worker_count = 6;
    days(&mut core, 1);
    core.allocator.buildings[i].worker_count = 0;
    core.prepare_site_queries();
    let (key, kerb, bins) = core.garbage_of(i);
    let home = bins[0].at;
    let push = Vector2::new(kerb.x - home.x, kerb.z - home.z).normalized() * 10.0;
    let before = litres(&core, i);
    core.rounds.sought.insert(key, core.minutes());
    for _ in 0..5 {
        let f = core.push_bin(key, 0, push).unwrap();
        let at = Vector2::new(f.at[0], f.at[2]);
        assert!(at.distance_to(Vector2::new(home.x, home.z)) <= 5.0);
        let dir = Vector2::new(f.yaw.sin(), f.yaw.cos());
        for p in crate::simulation::buildings::bins::corners(at, dir, Vector2::new(1.38, 1.18)) {
            assert!(core.transit_network.roadbed.carriageway_height_at(p.x, p.y).is_none());
        }
    }
    assert_eq!(litres(&core, i), before);
    assert!(!core.rounds.sought.contains_key(&key));
    assert!(core.garbage_card(i).unwrap().3);
    assert_eq!(core.neglected_buildings(2).len(), 1);
    assert!(!core.bin_litter(key, 0).is_empty());
    assert!(!core.bins_are_due(key, 480));
    core.time.minute_of_day += 60;
    assert!(core.bins_are_due(key, 480));
    core.time.speed_multiplier = 1.0;
    for _ in 0..12000 {
        core.step_frame(0.05);
        if !core.bin_is_full(key, 0) {
            break;
        }
    }
    let bin = core.filled_bin(key, 0).unwrap();
    assert!(bin.fall.is_none() && bin.litres == 0.0);
    assert!(core.bin_litter(key, 0).is_empty());
    assert!(core.neglected_buildings(2).is_empty());
}

type Entry = (String, AssetManifest, String);

// `kind` of `entries` along both sides of one long street, as many of it as fit, at most eight,
// after a day of its garbage.
fn row_of(entries: &[Entry], kind: &Entry) -> (SimCore, Vec<usize>) {
    let mut core = blank_world_of(2048.0, |core| plane(core, Vector2::ZERO));
    core.replace_asset_registry(entries.iter().cloned());
    add_street(&mut core, &[Vector2::new(-900.0, 0.0), Vector2::new(900.0, 0.0)]).unwrap();
    core.precompute_road_mesh_data();
    let id = kind.1.qualified_id(&kind.0);
    let apart = station_width(&core, &id) + 12.0;
    let placed: Vec<usize> = (0..8)
        .map(|k| ((k / 2) as f32 * apart - 1.5 * apart, if k % 2 == 0 { 1.0 } else { -1.0 }))
        .filter_map(|(along, side)| place_kind_at(&mut core, &id, 0, along, side, None).ok())
        .collect();
    days(&mut core, 1);
    core.prepare_site_queries();
    (core, placed)
}

// The ground each yard part of building `i` over 0.1 m high takes, by the part's name.
fn yard_props(core: &SimCore, i: usize) -> Vec<(String, [Vector2; 4])> {
    let building = &core.allocator.buildings[i];
    let manifest = &core.allocator.registry.get(&building.asset_id).unwrap().manifest;
    let front = manifest.building_frontage_forward();
    (manifest.mesh_parts.iter())
        .filter(|part| part.yard)
        .filter_map(|part| Some((part, part.imported_bounds?)))
        .filter(|(part, [lo, hi])| (hi[1] - lo[1]) * part.scale >= 0.1)
        .map(|(part, bounds)| {
            let [[x0, z0], [x1, z1]] = part.plan_bounds(bounds);
            let quad = [[x0, z0], [x1, z0], [x1, z1], [x0, z1]];
            (part.name.clone(), quad.map(|[x, z]| building_local_xz_pos(building, [x, 0.0, z], front)))
        })
        .collect()
}

// The bins and sheds of building `i`, a shed with the 1.6 m before its door, and the yard props
// they do not keep off.
fn bins_and_met(core: &mut SimCore, i: usize) -> (Vec<BinKind>, Vec<String>) {
    let props = yard_props(core, i);
    let bins = core.garbage_of(i).2.to_vec();
    let quads: Vec<_> = (bins.iter())
        .map(|bin| {
            let front = Vector2::new(bin.yaw.sin(), bin.yaw.cos());
            let (size, ahead) = match bin.kind {
                BinKind::SmallGreen | BinKind::SmallBrown => (Vector2::new(0.60, 0.78), 0.0),
                BinKind::BigGreen => (Vector2::new(1.38, 0.85), 0.0),
                BinKind::Shed => (Vector2::new(4.6, 7.7), 0.8),
            };
            // The planner keeps 0.12 m from the row; a bin stands up to 0.05 m askew in it.
            let size = size - Vector2::splat(0.12);
            corners(Vector2::new(bin.at.x, bin.at.z) + front * ahead, front, size)
        })
        .collect();
    let met = (props.into_iter())
        .filter(|(_, prop)| quads.iter().any(|quad| !is_apart(quad, prop)))
        .map(|(name, _)| name)
        .collect();
    (bins.iter().map(|bin| bin.kind).filter(|&kind| kind != BinKind::Shed).collect(), met)
}

/// A lamp whose post is thin and whose hood is wide, stood where a building of each kind has its
/// first bin, moves the bins off all the ground under the hood; a mat there does not. Only the
/// part changes, so the plan's stamp follows it.
#[test]
fn bins_keep_off_the_yard_props_of_their_building() {
    let entries = frozen_entries().unwrap();
    let mut tried = 0;
    for kind in entries.iter().filter(|(_, manifest, _)| manifest.building.is_some()) {
        let (mut core, placed) = row_of(&entries, kind);
        let Some(&i) = placed.first() else { continue };
        let Some(first) = core.garbage_of(i).2.first().copied() else { continue };
        let first = Vector2::new(first.at.x, first.at.z);
        let building = &core.allocator.buildings[i];
        let front = kind.1.building_frontage_forward();
        let origin = building_local_xz_pos(building, [0.0; 3], front);
        let axis = |x, z| building_local_xz_pos(building, [x, 0.0, z], front) - origin;
        let off = first - origin;
        let mut part = MeshPart::single_lod0("lamp", "lamp.glb");
        part.position = [off.dot(axis(1.0, 0.0)), 0.0, off.dot(axis(0.0, 1.0))];
        part.yard = true;
        let mut stand = |core: &mut SimCore, height: f32| {
            let mut manifest = kind.1.clone();
            part.imported_bounds = Some([[-0.7, 0.0, -0.7], [0.7, height, 0.7]]);
            part.footprint = vec![vec![[-0.05, -0.05], [0.05, -0.05], [0.05, 0.05], [-0.05, 0.05]]];
            manifest.mesh_parts.push(part.clone());
            core.allocator.registry.register(&kind.0, manifest, String::new());
            core.prepare_site_queries();
        };
        let id = kind.1.qualified_id(&kind.0);
        stand(&mut core, 0.08);
        let at = |core: &mut SimCore| core.garbage_of(i).2.first().map(|bin| Vector2::new(bin.at.x, bin.at.z));
        assert_eq!(at(&mut core), Some(first), "{id}: a mat");
        for height in [0.12, 3.5] {
            stand(&mut core, height);
            assert_ne!(at(&mut core), Some(first), "{id}: {height} m high");
            assert_eq!(bins_and_met(&mut core, i).1, Vec::<String>::new(), "{id}: {height} m high");
        }
        tried += 1;
    }
    assert!(tried >= 15, "{tried} kinds had bins");
}

// The bins of every building kind of the packs in `METRUM_SERVICE_MODS`: how many it should have
// and how many had room, and the yard props they do not keep off (none).
#[test]
#[ignore = "reads a pack with its models: METRUM_SERVICE_MODS"]
fn no_bin_of_a_pack_stands_in_a_yard_prop() {
    let mods = std::env::var("METRUM_SERVICE_MODS").expect("mods");
    let entries: Vec<Entry> = crate::nodes::sim::core::tests::strand_dump_fixtures::pack_entries(&mods).collect();
    let (mut wanted, mut stood, mut all_met) = (0, 0, 0);
    for kind in entries.iter().filter(|(_, manifest, _)| manifest.building.is_some()) {
        let (mut core, placed) = row_of(&entries, kind);
        let id = kind.1.qualified_id(&kind.0);
        eprintln!("{id}: {} placed", placed.len());
        for (k, i) in placed.into_iter().enumerate() {
            let should = core.stored_bins(core.building_key(i)).len();
            let props = yard_props(&core, i).len();
            let (bins, met) = bins_and_met(&mut core, i);
            let shed = core.garbage_of(i).2.first().is_some_and(|bin| bin.kind == BinKind::Shed);
            let stand = bins.len();
            eprintln!("BINS {id} {k} should {should} stand {stand} shed {shed} props {props} met {met:?}");
            (wanted, stood, all_met) = (wanted + should, stood + bins.len(), all_met + met.len());
        }
    }
    eprintln!("BINS all: {stood} of {wanted} stand, {all_met} yard props met");
    assert!(wanted > 0);
    assert_eq!(all_met, 0);
}

// How a saved city's garbage stands over two weeks: `METRUM_SERVICE_SAVE`, `METRUM_SERVICE_MODS`, and
// `METRUM_SERVICE_STATIONS`, how many waste stations are added; saved to `METRUM_SERVICE_OUT`.
#[test]
#[ignore = "manual look at a save: METRUM_SERVICE_SAVE, METRUM_SERVICE_MODS; release build"]
fn the_garbage_in_a_saved_city() {
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    crate::debug::work::set_city_checks(false);
    let mut core = crate::nodes::sim::core::tests::strand_dump_fixtures::load(&var("METRUM_SERVICE_SAVE"), &var("METRUM_SERVICE_MODS"));
    core.prepare_site_queries();
    let spots: Vec<Vector2> = (core.allocator.buildings.iter())
        .flat_map(|b| {
            (0..16).map(|k| {
                let turn = Vector2::from_angle(k as f32 * std::f32::consts::TAU / 16.0);
                Vector2::new(b.center_x, b.center_y) + turn * 60.0
            })
        })
        .collect();
    for _ in 0..var("METRUM_SERVICE_STATIONS").parse().unwrap_or(0) {
        let placed = spots.iter().find_map(|&p| place_explicit(&mut core, STATION, p).ok());
        eprintln!("station {placed:?}");
    }
    let residents: u32 = core.households.households.iter().map(|h| u32::from(h.member_count)).sum();
    eprintln!("{} buildings, {residents} residents", core.allocator.buildings.len());
    eprintln!("a day is {} s", core.time.seconds_per_day);
    core.time.speed_multiplier = 1.0;
    let first = core.time.day_index;
    let mut day = 0;
    while core.time.day_index < first + 15 {
        if core.time.day_index != day {
            day = core.time.day_index;
            let seen = core.garbage_overview();
            let worst = seen.streets.first().map_or(0, |street| street.days);
            eprintln!(
                "day {day}: {} bins, {} full, {} overfull on {} streets, the worst {worst} days",
                seen.bins, seen.full, seen.overfull, seen.streets.len()
            );
        }
        core.step_frame(1.0 / 30.0);
    }
    let out = var("METRUM_SERVICE_OUT");
    if !out.is_empty() {
        core.save_game_settled(&out, None).unwrap();
    }
}
