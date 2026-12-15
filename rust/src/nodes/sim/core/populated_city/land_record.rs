// SPDX-License-Identifier: GPL-3.0-or-later

//! The land record of `PARCEL-08` (`docs/parcels.md` section 19, the audit of `parcel_id`): the
//! products a change to how buildings name their land could move, hashed hour by hour over a
//! populated day with demolitions, an undo and regrowth (each hour sampled after its actions
//! slot, so the plan and the queue hold the hour's spawns), and a save loaded and continued. Run
//! once before and once after such a change; the two records must be equal line for line.
//! Not a test of its own: it asserts only that the city ran.

use super::PopulatedCity;
use crate::nodes::sim::core::state::SimCore;
use crate::simulation::core::config::WorldConfig;
use std::fmt::Write as _;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

// Frames the loaded save and the running game continue for before their second save.
const CONTINUE_FRAMES: u32 = 600;

fn hash_of(fill: impl FnOnce(&mut DefaultHasher)) -> u64 {
    let mut hasher = DefaultHasher::new();
    fill(&mut hasher);
    hasher.finish()
}

// Every building's land, asset, generation, seed and frontage, in storage order.
fn buildings_hash(core: &SimCore) -> u64 {
    hash_of(|h| {
        for b in &core.allocator.buildings {
            (
                u64::from(b.parcel_id),
                &b.asset_id,
                b.build_generation,
                b.applicant_seed,
                b.appearance_key(),
                b.zone_profile_runtime_id,
                b.edge_idx,
                b.side,
                b.cell_x,
                b.cell_y,
            )
                .hash(h);
        }
    })
}

// The demand queue: each queued spawn's land, asset and timing.
fn queue_hash(core: &SimCore) -> u64 {
    hash_of(|h| {
        for spawn in &core.pending_demand_spawns {
            (
                spawn.id,
                spawn.due_minute,
                u64::from(spawn.action.parcel_id),
                &spawn.action.asset_id,
                spawn.planned_day_index,
                spawn.planned_minute_of_day,
                spawn.counted,
            )
                .hash(h);
        }
    })
}

// The hour's planned spawns of every use: land and asset.
fn plan_hash(core: &SimCore) -> u64 {
    hash_of(|h| {
        let actions = &core.demand.building_actions;
        for plan in [
            &actions.residential,
            &actions.commercial,
            &actions.industrial,
        ] {
            for spawn in &plan.spawns {
                (u64::from(spawn.parcel_id), &spawn.asset_id).hash(h);
            }
            let changes = plan.upgrades.iter().chain(&plan.downgrades);
            let keys = plan
                .despawns
                .iter()
                .chain(changes.map(|change| &change.building));
            for key in keys {
                (u64::from(key.parcel_id), key.edge_idx, key.side, key.cell_x).hash(h);
            }
            (
                plan.despawns.len(),
                plan.upgrades.len(),
                plan.downgrades.len(),
            )
                .hash(h);
        }
    })
}

// The live customer, business and input books' fingerprints.
fn books_hash(core: &SimCore) -> u64 {
    let funding = &core.households.job_funding;
    hash_of(|h| {
        funding.customers.live_fingerprint_for_test().hash(h);
        funding.business.live_fingerprint_for_test().hash(h);
        funding.input_supply.live_fingerprint_for_test().hash(h);
    })
}

fn save_hash(core: &mut SimCore, path: &Path) -> u64 {
    core.save_game_settled_at(path.to_str().unwrap(), None, 1_761_436_800)
        .unwrap();
    hash_of(|h| std::fs::read(path).unwrap().hash(h))
}

fn record_line(out: &mut String, label: &str, core: &mut SimCore, save: &Path) {
    let parts = super::day_record::semantic_fingerprint(core, &PopulatedCity::record_of(core, 0));
    let semantic = super::day_record::day_fingerprint(&parts);
    let (buildings, queue, plan, books) = (
        buildings_hash(core),
        queue_hash(core),
        plan_hash(core),
        books_hash(core),
    );
    let bytes = save_hash(core, save);
    writeln!(
        out,
        "{label} n={} queue={} semantic={semantic:016x} buildings={buildings:016x} \
         queue={queue:016x} plan={plan:016x} books={books:016x} save={bytes:016x}",
        core.allocator.buildings.len(),
        core.pending_demand_spawns.len(),
    )
    .unwrap();
}

fn continued(core: &mut SimCore, save: &Path) -> u64 {
    for _ in 0..CONTINUE_FRAMES {
        core.step_frame(super::FRAME_DT_S);
    }
    save_hash(core, save)
}

// `LAND_RECORD_DIR` names the folder for the record (`record.txt`) and the saves; a save
// `LAND_RECORD_LOAD` names (one an earlier build wrote) is loaded and continued too, else this
// run's own. Run in release, alone: `cargo test --release --lib land_record -- --ignored`.
#[test]
#[ignore = "a populated day; run by hand before and after a change to land ids"]
fn land_record() {
    let dir = PathBuf::from(std::env::var("LAND_RECORD_DIR").expect("LAND_RECORD_DIR"));
    let mut city = PopulatedCity::build(2_000);
    let core = &mut city.core;
    let mut out = String::new();
    let scratch = dir.join("hour.sqlite");
    record_line(&mut out, "built", core, &scratch);
    // Every ninth building demolished with an undo entry, the last demolition taken back.
    let count = core.allocator.buildings.len();
    for index in (0..count).rev().step_by(9) {
        assert!(core.bulldoze_building(index));
    }
    assert!(core.undo_action_internal());
    record_line(&mut out, "demolished", core, &scratch);
    for hour in 1..=24 {
        city.advance_hour_through_actions();
        record_line(
            &mut out,
            &format!("hour {hour:02}"),
            &mut city.core,
            &scratch,
        );
    }
    let core = &mut city.core;
    let first = dir.join("first.sqlite");
    let first_hash = save_hash(core, &first);
    let running = continued(core, &dir.join("running.sqlite"));
    let load = std::env::var("LAND_RECORD_LOAD").map_or(first.clone(), PathBuf::from);
    let mut loaded = SimCore {
        benchmark_mode: true,
        ..SimCore::new(WorldConfig::new(2048.0, 2048.0, 40.0, 10.0))
    };
    super::install_city_stock(&mut loaded);
    loaded.load_game_internal(load.to_str().unwrap()).unwrap();
    loaded.time.speed_multiplier = core.time.speed_multiplier;
    let resumed = continued(&mut loaded, &dir.join("resumed.sqlite"));
    writeln!(
        out,
        "first save={first_hash:016x} running={running:016x} loaded {} resumed={resumed:016x}",
        load.file_name().unwrap().to_string_lossy()
    )
    .unwrap();
    std::fs::remove_file(scratch).unwrap();
    std::fs::write(dir.join("record.txt"), &out).unwrap();
    assert!(count > 0);
}

// The city's shape for the tables of `docs/parcels.md` section 22 (`PARCEL-12` round F2): the
// city of `METRUM_PERF_LAND` with `METRUM_SIM02_RESIDENTS` residents (default 10,000) as
// `PopulatedCity::build` leaves it, on one `CITY_CENSUS` line: buildings by class, built and
// free parcels (free by land use), the cells' lots, households, residents, jobs, agents, cars
// and their parked share, the map's side and the build's phases. Asserts only that it built.
#[test]
#[ignore = "builds a benchmark city; run in release, a 30k city under the run lock"]
fn city_census() {
    use std::collections::BTreeMap;
    let residents = std::env::var("METRUM_SIM02_RESIDENTS")
        .map_or(10_000, |value| value.parse().expect("METRUM_SIM02_RESIDENTS"));
    let land = super::CityLand::of_run();
    let started = std::time::Instant::now();
    let (city, times) = PopulatedCity::build_timed_on(residents, land);
    let build_s = started.elapsed().as_secs_f64();
    let core = &city.core;
    let mut buildings: BTreeMap<String, u32> = BTreeMap::new();
    for b in &core.allocator.buildings {
        let class = if b.asset_id.ends_with("small_lot") {
            "parking_lot".to_owned()
        } else {
            let density = core.zoning.profiles.density_for_runtime_id(b.zone_profile_runtime_id);
            format!("{:?}_{}", b.zone_type, density.map_or("none", |d| d.as_str()))
        };
        *buildings.entry(class).or_default() += 1;
    }
    let mut free: BTreeMap<String, u32> = BTreeMap::new();
    for (_, block) in core.parcels.painted_blocks() {
        for land_use in block.cut.land_use.iter().take(block.free_parcels().len()) {
            let land_use = land_use.map_or("none".to_owned(), |u| format!("{u:?}"));
            *free.entry(land_use).or_default() += 1;
        }
    }
    let (mut cars, mut parked) = (0, 0);
    for id in 0..core.households.households.len() {
        let car = (core.parking).household_car(core.households.handles.handle(id).to_bits());
        if !car.is_none() {
            cars += 1;
            parked += u32::from(core.parking.vehicle_place(car).is_some());
        }
    }
    let rejections = core.parking_rejection_lines();
    let record = city.record();
    let secs = |d: std::time::Duration| (d.as_secs_f64() * 10.0).round() / 10.0;
    eprintln!(
        "CITY_CENSUS {}",
        serde_json::json!({
            "land": land.name(), "residents_asked": residents, "side_m": core.config.width_m,
            "buildings": core.allocator.buildings.len(), "by_class": buildings,
            "built_parcels": core.parcels.built().len(),
            "free_parcels": free.values().sum::<u32>(), "free_by_use": free,
            "households": record.households, "residents": record.residents,
            "employed": record.employed, "jobs": record.jobs,
            "vacant_homes": record.vacant_homes, "agents": core.agents.len(),
            "cars": cars, "parked_cars": parked, "parking_rejections": rejections.len(),
            "first_rejections": rejections.iter().take(3).collect::<Vec<_>>(), "build_s": (build_s * 10.0).round() / 10.0,
            "phases_s": {"street_grid": secs(times.street_grid), "zoning": secs(times.zoning),
                "lots": secs(times.lots), "admission": secs(times.admission),
                "warm_up": secs(times.warm_up)},
        })
    );
    assert!(record.residents >= residents);
}
