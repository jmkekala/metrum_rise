// SPDX-License-Identifier: GPL-3.0-or-later

//! Garbage that builds up in a small town, and stays through a save (`docs/vehicles.md` "Garbage
//! collection"). How one building's bins fill is tested in `buildings/bin_fill.rs`.

use godot::prelude::Vector2;

use super::super::street_scene::place_explicit;
use super::SimCore;
use super::service_fleet::{DEPOT, STATION, put, town};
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
    assert!(core.bulldoze_building(first));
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
    assert!(core.pickup_order(key, 480).is_none());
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
    core.services.sought.insert(key, core.minutes());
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
    assert!(!core.services.sought.contains_key(&key));
    assert!(core.garbage_card(i).unwrap().3);
    assert_eq!(core.neglected_buildings(2).len(), 1);
    assert!(!core.bin_litter(key, 0).is_empty());
    assert!(core.pickup_order(key, 480).is_none());
    core.time.minute_of_day += 60;
    assert_eq!(core.pickup_order(key, 480), Some((false, core.minutes() - 60)));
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

// How a saved city's garbage stands over two weeks: `METRUM_SERVICE_SAVE`, `METRUM_SERVICE_MODS`, and
// `METRUM_SERVICE_STATIONS`, how many waste stations are added; saved to `METRUM_SERVICE_OUT`.
#[test]
#[ignore = "manual look at a save: METRUM_SERVICE_SAVE, METRUM_SERVICE_MODS; release build"]
fn the_garbage_in_a_saved_city() {
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    crate::debug::work::set_city_checks(false);
    let mut core = super::strand_dump::load(&var("METRUM_SERVICE_SAVE"), &var("METRUM_SERVICE_MODS"));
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
