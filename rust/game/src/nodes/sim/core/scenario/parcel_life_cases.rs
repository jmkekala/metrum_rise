// SPDX-License-Identifier: GPL-3.0-or-later

//! The life of a building on a parcel (`PARCEL-08` round G3, `docs/parcels.md` section 19.24):
//! removal by every cause leaves nothing behind, a repaint under a building starts today's
//! grace, a level change keeps the parcel, a parcel cleared and built again draws with the next
//! generation, and a pack changed under a saved city takes its buildings through the
//! missing-asset path. Each path is reached through the game's own entry (the bulldoze tool,
//! the hour's clearances, the day's cleanup, the level-change queue, a load).

use super::parcel_fixtures::{hour_hash, run_hours};
use super::*;
use crate::simulation::buildings::allocator::placement::parcel_slot::fixtures::HOUSE;
use crate::nodes::sim::city_tests::parcel_slot::fixtures::{
    left_behind, painted_town as grid_town, place_at,
};
use crate::simulation::buildings::allocator::LandKind;
use crate::simulation::core::scheduler::SLOTS_PER_DAY;
use crate::simulation::economy::demand::{
    DemandBuildingActionPlan, demand_building_action_key,
};
use crate::simulation::parcels::geom::polygons_overlap;
use crate::simulation::parcels::land_use::LandUse;
use crate::nodes::sim::city_tests::parcel_book::fixtures::{fill, rezone_land, zone};
use crate::simulation::parcels::frontage::LineValue;
use std::path::PathBuf;
use super::parcel_life_fixtures::{bits, built_id, changed_pack, index_of, landed};

fn temp(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "metrum-parcel-life-{name}-{}.sqlite",
        std::process::id()
    ))
}

// Whether a free parcel of a painted block lies over the world polygon `land` (millimetres).
fn free_over(core: &SimCore, land: &[crate::simulation::parcels::types::Point]) -> bool {
    let book = &core.parcels;
    book.painted_blocks().any(|(key, entry)| {
        (entry.free_parcels().iter())
            .filter_map(|p| book.to_world(key, &p.polygon))
            .any(|p| polygons_overlap(&p, land))
    })
}

// ---------------------------------------------------------------------------------------------
// Removal by every cause (bars G3-2 and G3-3).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cause {
    // the bulldoze tool
    Demolition,
    // growth's clearance of a deserted building: the hour's plan queued, the removal window
    Clearance,
    // a repaint under the building, the grace run out at its daily phase
    Expired,
    // the building's asset gone from the pack at a load, cleared by the day's cleanup
    MissingAsset,
}

// Time for construction to end and every building's daily phase to come round.
const SETTLE_DAYS: u64 = 2;
// Five daily phases: the first finds the land incompatible and starts three days of grace,
// the fourth finds the grace run out and queues the removal.
const GRACE_RUN_DAYS: u64 = 5;

fn run_days(core: &mut SimCore, days: u64) {
    core.run_slots_through_for_test(core.time.absolute_slot() + days * SLOTS_PER_DAY);
    core.adopt_book_and_seal_take();
}

// What a removed building could leave behind beyond round G1b's comparison: the yards laid
// (keys), supply's owner slots of free land, and the release counts' blocks.
// Each part as its debug text, so a difference names its part.
fn left_behind_g3(core: &mut SimCore) -> Vec<String> {
    let base = format!("{:?}", left_behind(core));
    let edits = &core.vegetation_edits;
    let yards: Vec<(u64, u32)> = (edits.yard_hedges().chain(edits.yard_planting()))
        .map(|(key, _)| *key)
        .collect();
    // supply's owner slots: the keys held and their land uses; which slot a key holds follows
    // the order keys came and went (round S1), so a town where a parcel was built and released
    // numbers them otherwise
    let owners = core.demand.saved_parcel_owners();
    let mut held: Vec<(u64, u8)> = (owners.held.iter())
        .map(|&(_, key, land_use)| (key, land_use.id()))
        .collect();
    held.sort_unstable();
    vec![
        base,
        format!("yards {yards:?}"),
        format!("owners {} {held:?}", owners.len),
    ]
}

// Compares two lists of parts, naming the first difference within a part.
fn assert_same_parts(a: &[String], b: &[String], what: &str) {
    for (x, y) in a.iter().zip(b) {
        if x != y {
            let at = (x.bytes().zip(y.bytes()))
                .position(|(p, q)| p != q)
                .unwrap_or(0);
            let from = at.saturating_sub(300);
            panic!(
                "{what}: differs at {at}\n left: ...{}\nright: ...{}",
                &x[from..(at + 300).min(x.len())],
                &y[from..(at + 300).min(y.len())]
            );
        }
    }
    assert_eq!(a.len(), b.len());
}

// The grid town of round G1b with its paint and the clock run on; with `build`, a house placed
// on a parcel of the house block. Returns the town and the building's handle bits.
fn town(build: bool) -> (SimCore, Option<u64>) {
    let mut core = grid_town();
    let mut handles = None;
    if build {
        let parcel = place_at(&mut core, HOUSE, (-100.0, -100.0), 0).expect("a parcel house");
        handles = Some(core.allocator.building_handles.handle(parcel).to_bits());
    }
    core.adopt_book_and_seal_take();
    run_days(&mut core, SETTLE_DAYS);
    (core, handles)
}

// Saves `core` and loads it into a fresh world of its size with `pack` registered.
fn reload_with(
    core: &mut SimCore,
    pack: Vec<(String, crate::assets::AssetManifest, String)>,
    name: &str,
) -> Result<SimCore, String> {
    let path = temp(name);
    crate::nodes::sim::core::scenario::save_fixtures::save(core, &path);
    let mut loaded = SimCore::new(WorldConfig::new(
        core.config.width_m,
        core.config.height_m,
        40.0,
        10.0,
    ));
    loaded.replace_asset_registry(pack);
    let result = loaded.load_game_internal(path.to_str().unwrap());
    std::fs::remove_file(path).unwrap();
    result.map(|_| {
        // the loaded game runs at the saved game's speed, as round S1's comparisons set it
        loaded.time.speed_multiplier = core.time.speed_multiplier;
        loaded.adopt_book_and_seal_take();
        loaded
    })
}

// Removes the house of a built town by `cause`, and does to the town without it what the cause
// does to the land: the same paint erased, the same load.
fn apply(
    mut core: SimCore,
    cause: Cause,
    handles: Option<u64>,
    land: &[crate::simulation::parcels::types::Point],
) -> SimCore {
    match cause {
        Cause::Demolition => {
            if let Some(bits) = handles {
                let index = index_of(&core, bits).unwrap();
                assert!(core.bulldoze_building(index));
            }
            core.adopt_book_and_seal_take();
        }
        Cause::Clearance => {
            if let Some(bits) = handles {
                // the hour's plan names it as a clearance; the removal window serves it
                let mut plan = DemandBuildingActionPlan::default();
                {
                    let index = index_of(&core, bits).unwrap();
                    assert!(!core.allocator.buildings[index].is_under_construction());
                    core.allocator.mark_building_deserted(index);
                    let key = demand_building_action_key(&core.allocator.buildings[index]);
                    plan.residential.despawns.push(key);
                }
                let slot = core.time.absolute_slot();
                core.queue_hour_clearances(&plan, slot);
                core.serve_building_removal_queue(usize::MAX, &mut (), core.time.day_index);
            }
            core.adopt_book_and_seal_take();
        }
        Cause::Expired => {
            // the parcel house's frontage zoned residential medium by a line step (round F2: one
            // cut, so the parcels stay; the low house is not legal there)
            assert!(rezone_land(&mut core, land, LineValue::Land(LandUse::ResidentialMedium)) > 0);
            if let Some(bits) = handles {
                // its daily phase starts the grace; the building and its parcel stand meanwhile
                run_days(&mut core, 1);
                {
                    let index = index_of(&core, bits).expect("standing in its grace");
                    let b = &core.allocator.buildings[index];
                    assert!(b.pending_redevelopment, "{}: in grace", b.parcel_id);
                    if let LandKind::Built(id) = b.parcel_id.kind() {
                        assert!(core.parcels.built().get(id).is_some(), "its parcel stays");
                    }
                }
                run_days(&mut core, GRACE_RUN_DAYS - 1);
            } else {
                run_days(&mut core, GRACE_RUN_DAYS);
            }
        }
        Cause::MissingAsset => {
            let pack = changed_pack(&core, HOUSE, false);
            let mut loaded = reload_with(&mut core, pack, "missing").expect("the load succeeds");
            if handles.is_some() {
                let broken = (loaded.allocator.buildings.iter())
                    .filter(|b| b.broken)
                    .count();
                assert_eq!(broken, 1, "the house loads broken");
            }
            run_days(&mut loaded, 1);
            return loaded;
        }
    }
    core
}

/// Bars G3-2 and G3-3: a house on a parcel, removed by
/// each cause through the game's entry (the bulldoze tool; the hour's clearances served in the
/// removal window; a repaint and the day's cleanup after the grace; a load with the asset gone
/// and the day's cleanup), leave the town as the same town where they never stood, with the same
/// edits to its land: round G1b's comparison (the semantic fingerprint but the clock, record and
/// treasury, the 512 m building index, the entrances, the sites, the built parcels, taken land,
/// every painted block's free parcels) and the yards and supply's owner slots of free land; no
/// parking place or dock names either building; the built parcel released and its block's free
/// parcels cut again, its release count one more.
#[test]
fn every_removal_leaves_nothing_behind_on_a_parcel() {
    for cause in [
        Cause::Demolition,
        Cause::Clearance,
        Cause::Expired,
        Cause::MissingAsset,
    ] {
        let (built, handles) = town(true);
        let parcel = index_of(&built, handles.unwrap()).unwrap();
        let id = built_id(&built, parcel);
        let polygon = built.parcels.built().get(id).unwrap().polygon.clone();
        let releases: u32 = built.parcels.built().release_counts().map(|(_, n)| n).sum();
        let (control, _) = town(false);
        // a day on, so supply's owner slots of free land are synced at a planning preparation
        let mut built = apply(built, cause, handles, &polygon);
        let mut control = apply(control, cause, None, &polygon);
        run_days(&mut built, 1);
        run_days(&mut control, 1);
        {
            let bits = handles.unwrap();
            assert_eq!(
                index_of(&built, bits),
                None,
                "{cause:?}: the building is gone"
            );
            assert_eq!(built.parking.building_place_count(bits), 0, "{cause:?}");
            assert!(!built.parking.dock_buildings().contains(&bits), "{cause:?}");
        }
        assert!(
            built.parcels.built().get(id).is_none(),
            "{cause:?}: released"
        );
        assert!(!built.allocator.parcel_buildings.contains_key(&id));
        let after: u32 = built.parcels.built().release_counts().map(|(_, n)| n).sum();
        assert_eq!(after, releases + 1, "{cause:?}: one release counted");
        // the land is free: a free parcel of the house block covers the parcel's land again
        assert!(free_over(&built, &polygon), "{cause:?}: its land is free");
        assert_same_parts(
            &left_behind_g3(&mut built),
            &left_behind_g3(&mut control),
            &format!("{cause:?}: nothing left behind"),
        );
        eprintln!("PARCEL_LIFE removal {cause:?}: nothing left behind");
    }
}

// `TRAFFIC-63`: the people inside a building that rezoning removes leave it as from a bulldozed
// one. Two workers of a grocery whose land is painted for homes: its grace runs out and the
// removal queue takes it with both inside; they walk home and then to work at another shop.
// Before, they were left in no building with no trip, where no departure is ever planned. A save
// made by that game frees them: each walks home from where it stands.
#[test]
fn a_rezoned_shops_workers_walk_home_and_go_to_work_again() {
    use crate::simulation::buildings::allocator::placement::parcel_slot::fixtures::{
        GROCERY, HOUSE_RIGHT,
    };
    use crate::simulation::buildings::allocator::{BuildingRemovalKind, BuildingRemovalRequest};
    use crate::simulation::economy::agents::{
        ACTIVITY_WORK, TRANSIT_IN_BUILDING, TRANSIT_NETWORK,
    };
    let mut core = grid_town();
    let homes = [(HOUSE, 0), (HOUSE_RIGHT, 1)]
        .map(|(asset, key)| place_at(&mut core, asset, (-100.0, -100.0), key).expect("a house"));
    let shops = [(100.0, -100.0), (100.0, 0.0)]
        .map(|at| place_at(&mut core, GROCERY, at, 0).expect("a grocery"));
    core.adopt_book_and_seal_take();
    core.transit_network.settle_cch();
    for building in 0..core.allocator.buildings.len() {
        core.complete_construction_site(building);
    }
    let handles = shops.map(|i| core.allocator.building_handles.handle(i));
    let workers =
        homes.map(|home| core.debug_add_parking_commuter(home, shops[0]).expect("a worker"));
    let sets_off = |core: &mut SimCore, agent: usize| {
        core.agents.release_departure(agent);
        core.agents.agents.planned_activity[agent] = ACTIVITY_WORK;
    };
    let inside = |core: &SimCore, agent: usize, building: usize| {
        core.agents.transit[agent] == TRANSIT_IN_BUILDING
            && core.agents.current_building[agent] == building
    };
    let arrive = |core: &mut SimCore, building: &dyn Fn(usize) -> usize| {
        // Each on its own: the first home may have left for work before the second is in.
        let mut came = [false; 2];
        for _ in 0..40_000 {
            for (k, came) in came.iter_mut().enumerate() {
                *came |= inside(core, workers[k], building(k));
            }
            if came == [true; 2] {
                return;
            }
            crate::thread_pools::install(|| {
                core.agents.tick_with_parking(
                    &core.allocator,
                    &mut core.transit_network,
                    &mut core.region_graph,
                    0.1,
                    &core.time,
                    &mut core.parking,
                )
            });
            core.schedule_parking_retries();
            // A retry waits for its slot; ticks alone do not move the wheel.
            if workers.iter().any(|&a| core.agents.parking_trip[a].retry_pending) {
                core.run_slots_through_for_test(core.time.absolute_slot() + 1);
            }
        }
        panic!("never arrived: {:?}", workers.map(|a| (
            core.agents.transit[a], core.agents.current_building[a], core.agents.target_building[a],
            core.agents.pos_x[a], core.agents.pos_y[a], core.agents.parking_trip[a],
        )));
    };
    for agent in workers {
        core.agents.assign_work_building(agent, shops[0], 0);
        sets_off(&mut core, agent);
    }
    arrive(&mut core, &|_| shops[0]);

    let land = built_id(&core, shops[0]);
    let polygon = core.parcels.built().get(land).unwrap().polygon.clone();
    assert!(rezone_land(&mut core, &polygon, LineValue::Land(LandUse::ResidentialMedium)) > 0);
    // Its daily phases: the first starts the grace, the last finds it run out.
    let days = (1..10)
        .find(|_| {
            core.allocator.compatibility_expired(
                shops[0],
                1,
                &core.zone_profiles,
                &core.region_graph,
                Some(&core.parcels),
            )
        })
        .expect("the grace runs out");
    assert_eq!(days, 4);
    core.allocator.removal_requests.push_back(BuildingRemovalRequest {
        slot: core.time.absolute_slot(),
        building: handles[0],
        kind: BuildingRemovalKind::Incompatible,
    });
    let door = workers.map(|a| (core.agents.pos_x[a], core.agents.pos_y[a]));
    core.serve_building_removal_queue(usize::MAX, &mut (), core.time.day_index);
    assert_eq!(core.allocator.building_handles.resolve(handles[0]), None);
    for (agent, home) in workers.into_iter().zip(homes) {
        let a = &core.agents;
        assert_eq!((a.transit[agent], a.target_building[agent]), (TRANSIT_NETWORK, home));
        assert_eq!(a.work_building[agent], usize::MAX);
    }
    arrive(&mut core, &|k| homes[k]);

    let other = core.allocator.building_handles.resolve(handles[1]).unwrap();
    for agent in workers {
        core.agents.assign_work_building(agent, other, 0);
        assert!(core.agents.request_parking_fixture_trip(agent, other));
        sets_off(&mut core, agent);
    }
    arrive(&mut core, &|_| other);

    // As the older game left them, where the first shop stood.
    for (agent, (x, z)) in workers.into_iter().zip(door) {
        let a = &mut core.agents.agents;
        a.current_building[agent] = usize::MAX;
        (a.pos_x[agent], a.pos_y[agent]) = (x, z);
    }
    let path = temp("left-behind");
    core.save_game_settled_at(path.to_str().unwrap(), None, 0).unwrap();
    core.load_game_internal(path.to_str().unwrap()).unwrap();
    std::fs::remove_file(path).unwrap();
    for (agent, at) in workers.into_iter().zip(door) {
        assert_eq!((core.agents.pos_x[agent], core.agents.pos_y[agent]), at);
        assert_eq!(core.agents.target_building[agent], core.agents.home_building[agent]);
    }
    arrive(&mut core, &|k| homes[k]);
}

// ---------------------------------------------------------------------------------------------
// A level change (rebuild path 4 of `docs/parcels.md` 21.2, `BUILD-09`).

/// A level change through the hour's queue at its slots keeps the parcel: houses on whole
/// parcels and on a lot cut of a wider parcel, `house_1` to a level 2 with its model. The land
/// id, generation and applicant seed, the pose's bits, the built parcel's record and rectangle
/// and the handle are as before, the generated plot passes its checks, and a day later no rezone
/// grace runs.
#[test]
fn a_level_change_keeps_the_parcel_as_a_lot() {
    use super::balance_fixtures::queue_fitting_level_change_skipping;
    use crate::nodes::sim::city_tests::parcel_slot::plot_fixtures::check_generated_plot;
    use crate::simulation::core::scheduler::SLOTS_PER_HOUR;
    let mut core = grid_town();
    // `house_1` alone with a twin one level up: the pack's own level 2 has another model, whose
    // pose differs by its origin
    let (pack, manifest, dir) = (changed_pack(&core, "", false).into_iter())
        .find(|(pack, manifest, _)| format!("{pack}:{}", manifest.asset_id) == HOUSE)
        .unwrap();
    let mut twin = manifest.clone();
    twin.asset_id += "_level_2";
    twin.building.as_mut().unwrap().level = 2;
    core.replace_asset_registry(vec![(pack.clone(), manifest, dir.clone()), (pack, twin, dir)]);
    let landed = landed(&mut core);
    assert!([false, true].iter().all(|&lot| landed.iter().any(|h| h.1 == lot)), "{landed:?}");
    let houses: Vec<u64> = landed.into_iter().map(|(house, _)| house).collect();
    run_days(&mut core, SETTLE_DAYS);
    let state = |core: &SimCore, bits: u64| {
        let index = index_of(core, bits).expect("standing");
        let b = &core.allocator.buildings[index];
        let id = built_id(core, index);
        let pose = [b.center_x, b.center_y, b.facing_dir.x, b.facing_dir.y].map(f32::to_bits);
        let land = (b.parcel_id.raw(), b.build_generation, b.applicant_seed, b.plot_choice);
        let built = core.parcels.built();
        (land, pose, built.get(id).cloned(), built.site(id).copied())
    };
    let level = |core: &SimCore, bits| core.allocator.buildings[index_of(core, bits).unwrap()].level;
    let before: Vec<_> = houses.iter().map(|&h| (state(&core, h), level(&core, h))).collect();
    let mut queued = Vec::new();
    for _ in &houses {
        queued.push(
            queue_fitting_level_change_skipping(&mut core, None, &queued).expect("one that fits"),
        );
    }
    let mut changed: Vec<u64> = queued.iter().map(|&i| bits(&core, i)).collect();
    changed.sort_unstable();
    let mut all = houses.clone();
    all.sort_unstable();
    assert_eq!(changed, all);
    let from = core.time.absolute_slot();
    core.run_slots_through_for_test(from + 2 * SLOTS_PER_HOUR);
    assert!(core.demand.level_change_requests.is_empty(), "served at its slots");
    core.adopt_book_and_seal_take();
    for (&house, (was, was_level)) in houses.iter().zip(before) {
        assert_ne!(level(&core, house), was_level, "changed");
        assert_eq!(state(&core, house), was);
        check_generated_plot(&core, index_of(&core, house).unwrap(), "after the level change");
    }
    run_days(&mut core, 1);
    for house in houses {
        let b = &core.allocator.buildings[index_of(&core, house).unwrap()];
        assert!(!b.pending_redevelopment && b.rezone_grace_days_remaining == 0, "no grace");
    }
}

// ---------------------------------------------------------------------------------------------
// The mixed town: cells and paint (round G2's), grown.

// ---------------------------------------------------------------------------------------------
// The painted town lives (bar G3-4).

const LIVING_DAYS: u32 = 21;

// Round G2's painted town with level-2 homes registered, run `LIVING_DAYS` days while demand
// rises and falls: day 5 the industry street is kept empty (its factories' grace runs out, the
// jobs go), day 7 every third house is bulldozed, day 10 the industry street is painted again.
// After every sixth hour the book's cache is compared with cuts from nothing and both kernel
// checks run; on day 11 the game is saved, loaded and run six hours beside the running game
// (round S1's comparison). Returns the hour hashes and what happened.
fn living_town() -> (Vec<u64>, String) {
    use super::balance_fixtures::register_home_upgrades;
    use super::parcel_save_fixtures::{continue_alike, saved_and_loaded};
    use crate::simulation::parcels::book::fixtures::check_cuts;
    use crate::nodes::sim::city_tests::parcel_book::fixtures::check;
    let mut town = GrowthScenario::starter_town();
    register_home_upgrades(&mut town.core);
    let mut hashes = Vec::new();
    let (mut placed, mut removed, mut levels) = (0usize, 0usize, 0usize);
    let mut seen: std::collections::BTreeMap<u64, (String, u8)> = Default::default();
    let industry = |core: &mut SimCore, value: LineValue| {
        for off in [-12.0, 12.0] {
            for (z0, z1) in [(-180.0, -30.0), (30.0, 180.0)] {
                assert!(zone(core, value, (200.0 + off, z0), (200.0 + off, z1)));
            }
        }
    };
    for day in 1..=LIVING_DAYS {
        match day {
            5 => industry(&mut town.core, LineValue::KeepEmpty),
            7 => {
                let core = &mut town.core;
                let houses: Vec<u64> = (0..core.allocator.buildings.len())
                    .filter(|&i| core.allocator.buildings[i].zone_type == ZoneType::Residential)
                    .step_by(3)
                    .map(|i| bits(core, i))
                    .collect();
                for h in houses {
                    let i = index_of(core, h).unwrap();
                    assert!(core.bulldoze_building(i));
                }
            }
            10 => industry(&mut town.core, LineValue::Land(LandUse::IndustrialLow)),
            11 => {
                let mut loaded = saved_and_loaded(&mut town.core, "living");
                continue_alike(&mut town.core, &mut loaded, 6, "living", false);
            }
            _ => {}
        }
        run_hours(
            &mut town,
            24,
            |_| {},
            |core, hour| {
                core.adopt_book_and_seal_take();
                if hour % 6 == 0 {
                    check(core, &format!("day {day} hour {hour}"));
                    check_cuts(&core.parcels);
                }
                // what came, went and changed level since the last hour
                let now: std::collections::BTreeMap<u64, (String, u8)> =
                    (0..core.allocator.buildings.len())
                        .map(|i| {
                            let b = &core.allocator.buildings[i];
                            (bits(core, i), (b.asset_id.clone(), b.level))
                        })
                        .collect();
                placed += now.keys().filter(|k| !seen.contains_key(k)).count();
                removed += seen.keys().filter(|k| !now.contains_key(k)).count();
                levels += (now.iter())
                    .filter(|(k, (_, level))| seen.get(k).is_some_and(|(_, was)| was != level))
                    .count();
                seen = now;
                hashes.push(hour_hash(core));
            },
        );
    }
    let core = &town.core;
    let on_parcels = (core.allocator.buildings.iter())
        .filter(|b| matches!(b.parcel_id.kind(), LandKind::Built(_)))
        .count();
    let summary = format!(
        "{LIVING_DAYS} days: {placed} buildings placed, {removed} removed, {levels} level changes; \
         {} buildings at the end, {on_parcels} on parcels; {:?}",
        core.allocator.buildings.len(),
        GrowthScenario::record_of_core(core)
    );
    (hashes, summary)
}

/// Bar G3-4: the painted town lives for three weeks with demand that rises and falls; with
/// `PARCEL_LIFE_RECORD` set the hour hashes are written there, so runs on one worker and on
/// eight (`RAYON_NUM_THREADS`), and two runs, can be compared. Debug assertions on (test
/// profile); tens of minutes.
#[test]
#[ignore = "three weeks of the painted town; run by hand"]
fn a_painted_town_lives_for_weeks() {
    let (hashes, summary) = living_town();
    eprintln!("PARCEL_LIFE living town: {summary}");
    if let Ok(path) = std::env::var("PARCEL_LIFE_RECORD") {
        let lines: Vec<String> = (hashes.iter().enumerate())
            .map(|(hour, hash)| format!("hour {:03} {hash:016x}", hour + 1))
            .collect();
        std::fs::write(path, lines.join("\n") + "\n").unwrap();
    }
}

// ---------------------------------------------------------------------------------------------
// Freight gates and walls that meet a road on parcels (the inventory's rows, step 6).

// A 2 x 2 shop with a freight gate 6 m wide on its front edge at local x `gate_x` and one
// loading bay in from it (the `ZONE-23` fixture's yard), its walls the part's box `walls`. Of
// medium density: commercial-medium land has no recipe, so the authored gate is proven there. It
// was a house of high density until residential-high land got its own rows (`PARCEL-86`), whose
// parcels, 30 m wide and more, hold a lot of 20 m clear of every junction.
fn gated_shop(name: &str, gate_x: f32) -> String {
    format!(
        r#"
asset_id = "building.commercial.{name}"
display_name = "Gated"

[building]
placement_mode = "zoned_private"
zone_type = "commercial"
density = "medium"
lot_width_cells = 2
lot_depth_cells = 2
frontage_forward = [0, 0, -1]
level = 1
economy_profile = "personal_service_small"

[[mesh_parts]]
name = "walls"
position = [0, 0, 0]
rotation_degrees = [0, 0, 0]
scale = 1

[[mesh_parts.lods]]
file = "building-type-b.glb"
distance_min_m = 0

[[anchors]]
type = "entrance"
name = "main"
position = [-6, 0, -10]
forward = [0, 0, -1]

[[anchors]]
type = "driveway"
name = "truck_gate"
position = [{gate_x}, 0, -10]
forward = [0, 0, 1]
width_m = 6
vehicle_class = "freight"

[[anchors]]
type = "loading_bay"
name = "bay"
position = [{gate_x}, 0, -1.5]
forward = [0, 0, 1]
width_m = 3.5
length_m = 8
vehicle_class = "freight"

[[site_surfaces]]
material = "asphalt"
vertices = [[-10, -10], [10, -10], [10, 10], [-10, 10]]
"#
    )
}

/// The inventory's freight gate and wall rows on parcels (`ZONE-19`, `ZONE-23`, step 6): placed
/// on every free parcel of round G1b's row-house block (round P13c: a house block's houses take
/// generated plots) through the tool's exact placement, a shop
/// whose freight gate's kerb cut would reach into a junction is refused for that parcel
/// (`DrivewayAtJunction`), and one whose walls reach over its street is refused
/// (`WallsOnRoad`), by the support solve lots and parcels share; the same shop with its gate
/// at the other end, or its walls inside the lot, builds there.
#[test]
fn freight_gates_and_walls_that_meet_a_road_refuse_an_asset_on_a_parcel() {
    use crate::nodes::sim::core::street_scene::{free_parcel_at, place_on_free_parcel};
    let mut core = grid_town();
    // walls in the yard's far corner, clear of the truck's way; and walls over the front edge
    let inside = [[-9.5, 0.0, 6.0], [-7.5, 6.0, 9.5]];
    let over_road = [[-9.5, 0.0, -14.0], [-7.5, 6.0, 9.5]];
    for (name, gate_x, walls) in [
        ("gate_west", -5.0, inside),
        ("gate_east", 5.0, inside),
        ("walls_over", 5.0, over_road),
    ] {
        let mut manifest: crate::assets::AssetManifest =
            toml::from_str(&gated_shop(name, gate_x)).unwrap();
        manifest.validate().unwrap();
        manifest.mesh_parts[0].imported_bounds = Some(walls);
        core.allocator
            .registry
            .register("fixture", manifest, String::new());
    }
    // a block north of the grid's middle painted commercial medium, whose land use keeps
    // authored sites (no recipe) and the city centre's cut
    fill(&mut core, LineValue::Land(LandUse::CommercialMedium), 0.0, 100.0);
    core.adopt_book_and_seal_take();
    let block = crate::nodes::sim::city_tests::parcel_book::fixtures::block_at(&core, 0.0, 100.0);
    let keys = core.parcels.free_block(block).unwrap().keys.clone();
    // the tool's point names the parcel it lies in: each parcel's vertex mean (they are convex)
    for (parcel, &key) in (core.parcels.free_parcels(block).to_vec().iter()).zip(&keys) {
        let world = core.parcels.to_world(block, &parcel.polygon).unwrap();
        let n = world.len() as i64;
        let mean = |c: usize| world.iter().map(|p| p[c]).sum::<i64>() / n;
        let at = Vector2::new(mean(0) as f32 / 1000.0, mean(1) as f32 / 1000.0);
        assert_eq!(free_parcel_at(&mut core, at), Some(key));
    }
    let mut outcomes: std::collections::BTreeMap<&str, Vec<String>> = Default::default();
    for &key in &keys {
        for name in ["gate_west", "gate_east", "walls_over"] {
            let asset = format!("fixture:building.commercial.{name}");
            let outcome = match place_on_free_parcel(&mut core, &asset, key) {
                Ok(index) => {
                    assert!(core.bulldoze_building(index));
                    core.adopt_book_and_seal_take();
                    "built".to_owned()
                }
                Err(reason) => reason,
            };
            outcomes.entry(name).or_default().push(outcome);
        }
    }
    eprintln!(
        "PARCEL_LIFE gates and walls on {} parcels: {outcomes:?}",
        keys.len()
    );
    let at_junction = |name: &str| {
        (outcomes[name].iter().enumerate())
            .filter(|(_, o)| o.contains("DrivewayAtJunction"))
            .map(|(i, _)| i)
            .collect::<Vec<_>>()
    };
    let (west, east) = (at_junction("gate_west"), at_junction("gate_east"));
    assert!(
        !west.is_empty() || !east.is_empty(),
        "a gate reaches a junction: {outcomes:?}"
    );
    // where one end's gate reaches the junction, the other end's builds
    for &i in &west {
        assert_eq!(outcomes["gate_east"][i], "built", "{outcomes:?}");
    }
    for &i in &east {
        assert_eq!(outcomes["gate_west"][i], "built", "{outcomes:?}");
    }
    assert!(
        outcomes["walls_over"].iter().all(|o| o != "built"),
        "walls over the street never build: {outcomes:?}"
    );
    assert!(
        outcomes["walls_over"]
            .iter()
            .any(|o| o.contains("WallsOnRoad")),
        "{outcomes:?}"
    );
}
