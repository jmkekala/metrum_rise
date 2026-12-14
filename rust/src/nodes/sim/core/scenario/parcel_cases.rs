// SPDX-License-Identifier: GPL-3.0-or-later

//! Growth on painted land (`PARCEL-08` round G2, `docs/parcels.md` section 19.21): the starter
//! town painted with the parcel system's paint grows through simulated demand alone, the same
//! way twice; round S1's saves of such towns continue as the running game
//! (`parcel_save_cases.rs`).

use super::*;
use crate::simulation::buildings::allocator::{LandId, LandKind};
use crate::simulation::parcels::book::tests::{check, check_cuts};
use crate::simulation::parcels::geom::polygons_overlap;
use crate::simulation::parcels::land_use::LandUse;
use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};

const ROW: &str = "kuopio-test:building.residential.rowhouse_1";
const ROW_2: &str = "kuopio-test:building.residential.rowhouse_2";

// Steps the town frame by frame through `hours` hour boundaries, calling `frame` after every
// frame and `each` after every hour boundary.
pub(super) fn run_hours(
    scenario: &mut GrowthScenario,
    hours: u32,
    mut frame: impl FnMut(&mut SimCore),
    mut each: impl FnMut(&mut SimCore, u32),
) {
    let hour_of =
        |core: &SimCore| core.time.day_index * 24 + u32::from(core.time.minute_of_day) / 60;
    let mut hour = hour_of(&scenario.core);
    let mut passed = 0;
    while passed < hours {
        scenario.core.step_frame(FRAME_DT_S);
        frame(&mut scenario.core);
        let now = hour_of(&scenario.core);
        if now != hour {
            hour = now;
            passed += 1;
            each(&mut scenario.core, passed);
        }
    }
}

// The city as an hour leaves it: every building's land, asset, pose and seed, the queue, the
// built parcels, the yards, and the households and jobs.
pub(super) fn hour_hash(core: &SimCore) -> u64 {
    let mut h = DefaultHasher::new();
    for b in &core.allocator.buildings {
        (
            b.parcel_id.raw(),
            &b.asset_id,
            b.build_generation,
            b.applicant_seed,
            b.center_x.to_bits(),
            b.center_y.to_bits(),
            b.edge_idx,
            b.side,
            b.occupancy,
            b.worker_count,
        )
            .hash(&mut h);
    }
    for spawn in &core.pending_demand_spawns {
        (
            spawn.action.parcel_id.raw(),
            &spawn.action.asset_id,
            spawn.due_minute,
        )
            .hash(&mut h);
    }
    for (id, record) in core.parcels.built().iter() {
        (
            id,
            &record.polygon,
            record.land_use.id(),
            record.build_generation,
        )
            .hash(&mut h);
    }
    // the yards laid and planted, by key, each plant by its value (round T3; a save keeps a
    // hedge's zero yaw without its sign)
    let edits = &core.vegetation_edits;
    for (key, laid) in edits.yard_hedges().chain(edits.yard_planting()) {
        key.hash(&mut h);
        for (cell, p) in laid {
            let bits = [p.x, p.z, p.yaw, p.scale].map(|v| (v + 0.0).to_bits());
            (cell.x, cell.z, bits, p.species, p.variant).hash(&mut h);
        }
    }
    let record = GrowthScenario::record_of_core(core);
    (
        record.households,
        record.residents,
        record.employed,
        record.jobs,
    )
        .hash(&mut h);
    h.finish()
}

impl GrowthScenario {
    pub(super) fn record_of_core(core: &SimCore) -> GrowthDayRecord {
        let city = core.daily_city_flow_diagnostics();
        GrowthDayRecord {
            day: core.time.day_index,
            households: city.active_households,
            residents: city.resident_agents,
            employed: city.employed_agents,
            jobs: city
                .commercial_job_capacity
                .saturating_add(city.industrial_job_capacity),
            buildings: core.allocator.buildings.len() as u32,
            treasury: core.treasury.balance,
            vacant_homes: city.vacant_household_slots,
            vacancy_reserve: 0,
            unhoused_households: city.unhoused_households,
            net_open_jobs: 0,
            departures: 0,
        }
    }
}

// What a run of the painted town found: the hour hashes, and per queued spawn's land whether
// its plot was joined when it was queued.
struct Run {
    hashes: Vec<u64>,
    joined: BTreeMap<u64, bool>,
    // per queued land: the parcels its plot took and the plot's area over the need's
    plots: BTreeMap<u64, (usize, f64)>,
    // the applicant seed of the food factory set before the town grows (round P13g2)
    set: u64,
    scenario: GrowthScenario,
}

const HOURS: u32 = 24 * 8;

fn run_painted_town(checks: bool) -> Run {
    let mut scenario = GrowthScenario::starter_town();
    // the food factory first: on generated plots growth's draw gives the town's industry to the
    // machinery factory alone (round P13g2)
    let set = super::generated_industry_cases::with_food_factory(&mut scenario.core);
    let set = scenario.core.allocator.buildings[set].applicant_seed;
    let mut hashes = Vec::new();
    let mut joined = BTreeMap::new();
    let mut plots = BTreeMap::new();
    let mut joined_of = |core: &mut SimCore| {
        // each queued spawn on free land: whether its plot is joined, read while it waits
        for spawn in &core.pending_demand_spawns {
            let LandKind::Free(key) = spawn.action.parcel_id.kind() else {
                continue;
            };
            // a house on residential-low land asks its recipe rectangle (round P13c)
            let land_use = core.parcels.free_parcel(key).and_then(|f| f.land_use);
            let need = (core.allocator.registry.get(&spawn.action.asset_id))
                .zip(land_use)
                .and_then(|(entry, land_use)| {
                    crate::simulation::buildings::allocator::parcel_need(entry, land_use)
                });
            let Some(placed) = need else {
                continue;
            };
            let need = placed.rect();
            let plot = crate::simulation::buildings::allocator::free_land_plot(
                &core.parcels,
                key,
                &placed,
                &mut crate::simulation::parcels::rect::RectScratch::default(),
            );
            if let Some(plot) = plot {
                joined.insert(key, plot.parcels.len() > 1);
                let area = crate::simulation::parcels::geom::twice_area(&plot.polygon) as f64 / 2.0;
                let wanted = need.width as f64 * need.depth as f64;
                plots.insert(key, (plot.parcels.len(), area / wanted));
            }
        }
    };
    run_hours(&mut scenario, HOURS, &mut joined_of, |core, hour| {
        core.adopt_pending_cell_lots();
        if checks && hour % 6 == 0 {
            // the book's cache against cutting from nothing, and both kernel checks
            check(core, &format!("hour {hour}"));
            check_cuts(&core.parcels);
        }
        hashes.push(hour_hash(core));
    });
    Run {
        hashes,
        joined,
        plots,
        set,
        scenario,
    }
}

/// Bar G2-1: a painted town grows on parcels of every land use, the row houses and factories on
/// joined plots, nothing overlapping, with residents and jobs; the book's cache equals cutting
/// from nothing after the hours checked, and both kernel checks are clean.
#[test]
fn a_painted_town_grows_on_parcels_of_every_land_use() {
    let run = run_painted_town(true);
    let core = &run.scenario.core;
    let built = core.parcels.built();
    let mut by_use: BTreeMap<u8, usize> = BTreeMap::new();
    for (_, record) in built.iter() {
        *by_use.entry(record.land_use.id()).or_default() += 1;
    }
    let record = GrowthScenario::record_of_core(core);
    let on_parcels: Vec<&crate::simulation::buildings::allocator::Building> =
        (core.allocator.buildings.iter())
            .filter(|b| matches!(b.parcel_id.kind(), LandKind::Built(_)))
            .collect();
    let summary = format!(
        "{record:?}; built parcels by land use {by_use:?}; buildings {} of which on parcels {}; \
         joined {:?}",
        core.allocator.buildings.len(),
        on_parcels.len(),
        run.joined.values().filter(|&&j| j).count()
    );
    eprintln!("PAINTED_TOWN {summary}");
    for use_ in [
        LandUse::ResidentialLow,
        LandUse::ResidentialMedium,
        LandUse::CommercialLow,
        LandUse::IndustrialLow,
    ] {
        assert!(
            by_use.get(&use_.id()).is_some_and(|&n| n > 0),
            "{use_:?}: {summary}"
        );
    }
    // every building of the town stands on a parcel: nothing is painted with cells
    assert_eq!(
        on_parcels.len(),
        core.allocator.buildings.len(),
        "{summary}"
    );
    // the row houses stand on joined plots where no parcel of their land holds them alone: a row
    // house's need fits no parcel of the houses' cut; a block cut by another land use's majority
    // may hold one alone. Round UN2 (`PARCEL-42`): the industry grain is sized for the largest
    // factory, so the factories stand on one parcel or a lot of it (they stood on joined plots,
    // one industry parcel in nine holding a factory alone)
    let mut kinds: BTreeMap<(bool, bool), usize> = BTreeMap::new();
    for b in &on_parcels {
        let row = b.asset_id == ROW || b.asset_id == ROW_2;
        if (row || b.zone_type == ZoneType::Industrial) && b.applicant_seed != run.set {
            let joined = run.joined.get(&b.applicant_seed);
            let joined =
                *joined.unwrap_or_else(|| panic!("{}: its queued land was read", b.asset_id));
            *kinds.entry((row, joined)).or_default() += 1;
        }
    }
    eprintln!("PAINTED_TOWN (row house, joined) -> buildings {kinds:?}");
    // the order of requests (section 15, row 6): the plots the standing buildings took, and the
    // queued lands that were never built
    let mut sizes: BTreeMap<(String, usize), Vec<f64>> = BTreeMap::new();
    for b in &on_parcels {
        if let Some(&(parcels, ratio)) = run.plots.get(&b.applicant_seed) {
            let kind = b.asset_id.rsplit('.').next().unwrap_or("").to_owned();
            sizes.entry((kind, parcels)).or_default().push(ratio);
        }
    }
    for ((kind, parcels), ratios) in &mut sizes {
        ratios.sort_by(f64::total_cmp);
        eprintln!(
            "PAINTED_TOWN plots {kind} of {parcels} parcels: {} built, area over need {:.2} to {:.2}, median {:.2}",
            ratios.len(),
            ratios[0],
            ratios[ratios.len() - 1],
            ratios[ratios.len() / 2]
        );
    }
    let seeds: std::collections::BTreeSet<u64> =
        on_parcels.iter().map(|b| b.applicant_seed).collect();
    let unbuilt = run.plots.keys().filter(|k| !seeds.contains(k)).count();
    eprintln!(
        "PAINTED_TOWN queued lands {}, never built {unbuilt}",
        run.plots.len()
    );
    assert!(
        kinds.get(&(true, true)).is_some_and(|&n| n > 0),
        "{summary}"
    );
    assert!(
        kinds.get(&(false, false)).is_some_and(|&n| n > 0),
        "{summary}"
    );
    // no two built parcels share area; each building's land is its built parcel
    let polygons: Vec<_> = built.iter().map(|(_, r)| r.polygon.clone()).collect();
    for (i, a) in polygons.iter().enumerate() {
        for b in &polygons[i + 1..] {
            assert!(!polygons_overlap(a, b), "two built parcels overlap");
        }
    }
    assert_eq!(polygons.len(), on_parcels.len());
    // every building's entrance is on its own road and side, a side with a sidewalk, with
    // walking lanes
    let entrances = &core.allocator.entrances;
    for (index, b) in core.allocator.buildings.iter().enumerate() {
        let entrance = &entrances[index];
        assert_eq!((entrance.edge_idx, entrance.side), (b.edge_idx, b.side));
        assert!(core.region_graph.takes_buildings(b.edge_idx, b.side));
        assert!(entrance.foot_lane_fwd != usize::MAX || entrance.foot_lane_bkw != usize::MAX);
    }
    // residents and jobs fill them
    assert!(
        record.residents > 0 && record.employed > 0 && record.jobs > 0,
        "{summary}"
    );
    let homes = on_parcels
        .iter()
        .filter(|b| b.zone_type == ZoneType::Residential);
    assert!(homes.clone().any(|b| b.occupancy > 0), "{summary}");
    let workplaces = on_parcels
        .iter()
        .filter(|b| b.zone_type != ZoneType::Residential);
    assert!(workplaces.clone().any(|b| b.worker_count > 0), "{summary}");
    // no land of a building names a free key: placed buildings hold built parcels
    assert!(
        core.allocator
            .buildings
            .iter()
            .all(|b| !matches!(b.parcel_id.kind(), LandKind::Free(_)))
    );
    let _ = LandId::NONE;
}

/// Bar G2-2: the same painted town run twice gives the same city hour by hour. With
/// `PARCEL_GROWTH_RECORD` set, the hour hashes are written there, so runs on one worker and on
/// eight (`RAYON_NUM_THREADS`) can be compared.
#[test]
fn a_painted_town_grows_the_same_way_twice() {
    let a = run_painted_town(false);
    let b = run_painted_town(false);
    assert_eq!(a.hashes, b.hashes);
    if let Ok(path) = std::env::var("PARCEL_GROWTH_RECORD") {
        let lines: Vec<String> = (a.hashes.iter().enumerate())
            .map(|(hour, hash)| format!("hour {:03} {hash:016x}", hour + 1))
            .collect();
        std::fs::write(path, lines.join("\n") + "\n").unwrap();
    }
}

// A building's flat support (its pad) in world metres.
fn pad(core: &SimCore, b: &crate::simulation::buildings::allocator::Building) -> Vec<Vector2> {
    let sites = core.allocator.sites();
    crate::simulation::buildings::allocator::BuildingAllocator::support_footprint_world(
        sites.site_of(b).as_ref(),
        sites.lot_of(b, core.zoning.config.zone_cell_m),
        Vector2::new(b.center_x, b.center_y),
        b.facing_dir,
    )
}

// Whether two convex polygons share area beyond `eps` (separating axes of both).
fn pads_overlap(a: &[Vector2], b: &[Vector2], eps: f32) -> bool {
    for poly in [a, b] {
        for i in 0..poly.len() {
            let e = poly[(i + 1) % poly.len()] - poly[i];
            let axis = Vector2::new(-e.y, e.x).normalized();
            let span = |p: &[Vector2]| {
                p.iter()
                    .map(|q| q.dot(axis))
                    .fold((f32::MAX, f32::MIN), |(lo, hi), d| (lo.min(d), hi.max(d)))
            };
            let ((a0, a1), (b0, b1)) = (span(a), span(b));
            if a1 <= b0 + eps || b1 <= a0 + eps {
                return false;
            }
        }
    }
    true
}

/// Bar G2-3, a town where cells and paint are both used: the starter town's cell paint with the
/// west cross street painted again with the parcel system's paint for houses, grown; buildings
/// of both systems stand there, and no pad of one overlaps a pad of the other (each system sees
/// the other's buildings as taken land; section 19.19's risk 6: a cell lot may still be cut over
/// a parcel building's yard).
#[test]
fn cells_and_paint_on_the_same_land_keep_their_buildings_apart() {
    use crate::simulation::parcels::book::tests::zone;
    use crate::simulation::parcels::frontage::LineValue;
    let mut scenario = GrowthScenario::starter_town_on_cells();
    for x in [-212.0, -188.0] {
        for (from, to) in [((x, -180.0), (x, -30.0)), ((x, 30.0), (x, 180.0))] {
            let land = LineValue::Land(LandUse::ResidentialLow);
            assert!(zone(&mut scenario.core, land, from, to));
        }
    }
    run_hours(&mut scenario, 24 * 6, |_| {}, |_, _| {});
    let core = &scenario.core;
    let of = |parcel: bool| -> Vec<&crate::simulation::buildings::allocator::Building> {
        (core.allocator.buildings.iter())
            .filter(|b| matches!(b.parcel_id.kind(), LandKind::Built(_)) == parcel)
            .filter(|b| !b.parcel_id.is_none())
            .collect()
    };
    let (cells, parcels) = (of(false), of(true));
    eprintln!(
        "MIXED_TOWN cell buildings {}, parcel buildings {}",
        cells.len(),
        parcels.len()
    );
    assert!(!cells.is_empty() && !parcels.is_empty());
    for p in &parcels {
        let a = pad(core, p);
        for c in &cells {
            assert!(
                !pads_overlap(&a, &pad(core, c), 0.05),
                "{} and {}",
                p.asset_id,
                c.asset_id
            );
        }
    }
}
