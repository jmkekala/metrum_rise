// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `balance_cases` that other test modules use too.

use crate::nodes::sim::core::frame::FRAME_DT_S;
use crate::nodes::sim::core::scenario::GrowthScenario;
use crate::nodes::sim::core::scenario::diagnostics::GrowthReport;
use crate::nodes::sim::core::state::SimCore;
use crate::simulation::zoning::ZoneType;

// `fresh` makes the scenario the save loads into: its registry must hold the saved assets.
pub(super) fn assert_growth_continues_after_reload_into(
    mut source: GrowthScenario,
    fresh: fn() -> GrowthScenario,
) {
    // Tests run side by side in one process, so each save has its own number.
    static SAVES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let path = std::env::temp_dir().join(format!(
        "metrum-demand-continuation-{}-{}.sqlite",
        std::process::id(),
        SAVES.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    source
        .core
        .save_game_internal(path.to_str().unwrap(), None)
        .unwrap();
    let mut loaded = fresh();
    loaded
        .core
        .load_game_internal(path.to_str().unwrap())
        .unwrap();
    loaded.core.time.speed_multiplier = source.core.time.speed_multiplier;
    // The harness counts departures from its start, and the source has run already.
    loaded.departures = source.departures;
    assert_eq!(
        source.core.transit_network.frontage_delay_elapsed_s,
        loaded.core.transit_network.frontage_delay_elapsed_s,
    );
    assert_same_queued_spawns(&source, &loaded);
    let target_day = source.core.time.day_index + 30;
    while source.core.time.day_index < target_day {
        source.core.step_frame(FRAME_DT_S);
        loaded.core.step_frame(FRAME_DT_S);
        assert_eq!(
            source.core.transit_network.frontage_delay_elapsed_s,
            loaded.core.transit_network.frontage_delay_elapsed_s,
        );
        // Cash is checked to cent-level precision; discrete simulation outcomes remain exact.
        let mut source_record = source.record();
        let mut loaded_record = loaded.record();
        assert!(
            (source_record.treasury - loaded_record.treasury).abs() < 0.01,
            "treasury differs after reload at minute {}: {source_record:?} vs {loaded_record:?}",
            source.core.time.minute_of_day
        );
        source_record.treasury = 0.0;
        loaded_record.treasury = 0.0;
        assert_eq!(source_record, loaded_record);
        assert_same_queued_spawns(&source, &loaded);
        assert_eq!(
            source.core.households.households.len(),
            loaded.core.households.households.len()
        );
        // The residents' lives (`ECON-69`).
        let (a, b) = (&source.core, &loaded.core);
        assert_eq!(a.households.deaths, b.households.deaths);
        assert_eq!(a.households.move_outs, b.households.move_outs);
        assert_eq!(a.households.graveyards, b.households.graveyards);
        assert_eq!(a.agents.household_id, b.agents.household_id);
        assert_eq!(a.agents.home_building, b.agents.home_building);
        assert_eq!(a.agents.age_group, b.agents.age_group);
        assert_eq!(a.agents.birth_day, b.agents.birth_day);
        assert_eq!(a.agents.school_building, b.agents.school_building);
        assert_eq!(a.agents.school_asks, b.agents.school_asks);
        assert_eq!(a.agents.schooling, b.agents.schooling);
        assert_eq!(a.agents.education, b.agents.education);
        for (a, b) in [
            (&a.households.day_totals, &b.households.day_totals),
            (&a.households.last_day_totals, &b.households.last_day_totals),
        ] {
            assert_eq!(
                (a.came_of_age, a.retired, a.died),
                (b.came_of_age, b.retired, b.died)
            );
            assert_eq!(
                (a.born, a.arrived, a.departed),
                (b.born, b.arrived, b.departed)
            );
        }
        // The refused births' log figures are not saved: whole days after the load agree.
        if a.time.day_index > target_day - 29 {
            assert_eq!(a.households.last_births, b.households.last_births);
            assert_eq!(a.households.last_move_outs, b.households.last_move_outs);
        }
        for (a, b) in source
            .core
            .households
            .households
            .iter()
            .zip(&loaded.core.households.households)
        {
            assert!(
                (a.budget - b.budget).abs() < 0.01,
                "household cash differs: {} vs {}",
                a.budget,
                b.budget
            );
            assert_eq!(a.replenishment_state, b.replenishment_state);
        }
        let left = &source.core.allocator.buildings;
        let right = &loaded.core.allocator.buildings;
        assert_eq!(left.len(), right.len());
        for (a, b) in left.iter().zip(right) {
            assert_eq!(a.parcel_id, b.parcel_id);
            assert_eq!(a.asset_id, b.asset_id);
            assert_eq!(a.center_x, b.center_x);
            assert_eq!(a.center_y, b.center_y);
            assert_eq!(a.worker_count, b.worker_count);
            assert_eq!(a.enrolled, b.enrolled);
            assert!(
                (a.operating_budget - b.operating_budget).abs() < 0.01,
                "firm cash differs after reload at day {} minute {} ({}): {} vs {}",
                source.core.time.day_index,
                source.core.time.minute_of_day,
                a.asset_id,
                a.operating_budget,
                b.operating_budget
            );
            assert_eq!(a.resource_inventory, b.resource_inventory);
            assert_eq!(a.construction_complete_slot, b.construction_complete_slot);
        }
    }
    std::fs::remove_file(path).unwrap();
    // The unsaved counts the player reads of a day are the same from the first whole one on.
    let read = |town: &GrowthScenario| {
        let schooling = &town.core.households.schooling;
        (schooling.yesterday, schooling.warnings(), town.core.demand.labour_by_schooling)
    };
    assert_eq!(read(&source), read(&loaded));
}

// The queued spawns' compared keys, borrowed: the lockstep compares them every frame.
fn queued_spawns(
    scenario: &GrowthScenario,
) -> impl Iterator<Item = (u64, ZoneType, u64, &str, u32, u16)> {
    scenario.core.pending_demand_spawns.iter().map(|pending| {
        (
            pending.due_minute,
            pending.zone_type,
            pending.action.parcel_id.raw(),
            pending.action.asset_id.as_str(),
            pending.planned_day_index,
            pending.planned_minute_of_day,
        )
    })
}

// Compares without collecting; only a difference collects both lists for the message.
fn assert_same_queued_spawns(source: &GrowthScenario, loaded: &GrowthScenario) {
    if !queued_spawns(source).eq(queued_spawns(loaded)) {
        assert_eq!(
            queued_spawns(source).collect::<Vec<_>>(),
            queued_spawns(loaded).collect::<Vec<_>>()
        );
    }
}

pub(super) fn verify_accounting(report: &GrowthReport) {
    assert!(report.max_city_cash_residual() < 0.1, "{report}");
    assert!(report.max_business_cash_residual() < 0.1, "{report}");
    assert!(report.max_household_cash_residual() < 0.1, "{report}");
}

// Registers a level-2 twin of every residential asset of the starter town's packs, so its homes
// have an upgrade (`SIM-02-J` tests): the same lot, capacity and door one level up.
pub(super) fn register_home_upgrades(core: &mut SimCore) {
    let registry = &mut core.allocator.registry;
    let twins: Vec<_> = registry
        .qualified_ids()
        .filter_map(|id| {
            let entry = registry.get(id)?;
            let building = entry.manifest.building.as_ref()?;
            (building.zone_type == Some(crate::assets::ZoneClass::Residential)
                && building.level == 1
                && entry.manifest.asset_set.is_none())
            .then(|| {
                let mut manifest = entry.manifest.clone();
                manifest.asset_id = format!("{}_level_2", manifest.asset_id);
                manifest.building.as_mut().unwrap().level = 2;
                (entry.pack_id.clone(), manifest, entry.asset_dir.clone())
            })
        })
        .collect();
    assert!(!twins.is_empty(), "the starter town has homes to upgrade");
    for (pack, manifest, dir) in twins {
        registry.register(&pack, manifest, dir);
    }
}

// `queue_fitting_level_change` past the buildings in `skip`.
pub(super) fn queue_fitting_level_change_skipping(
    core: &mut SimCore,
    zone: Option<ZoneType>,
    skip: &[usize],
) -> Option<usize> {
    use crate::simulation::buildings::allocator::BuildingSiteEnvironment;
    use crate::simulation::economy::demand::{QueuedLevelChange, level_change_permit};
    let cell_m = core.config.zone_cell_m;
    core.allocator.prepare_building_site_query_index(cell_m);
    let catalog = core.demand.shared_runtime_catalog();
    let allocator = &core.allocator;
    let (building_idx, target) = (0..allocator.buildings.len()).find_map(|index| {
        let building = &allocator.buildings[index];
        if building.is_deserted
            || zone.is_some_and(|zone| building.zone_type != zone)
            || skip.contains(&index)
        {
            return None;
        }
        [
            allocator.upgrade_target(building),
            allocator.downgrade_target(building),
        ]
        .into_iter()
        .flatten()
        .find(|target| {
            allocator.level_change_fits(
                index,
                target,
                &catalog,
                cell_m,
                &core.region_graph,
                BuildingSiteEnvironment {
                    road_surface: &core.transit_network.roadbed,
                    terrain: &core.heightmap,
                    // a house on a generated plot reads its saved rectangle (round P13c)
                    parcels: (!core.parcels.in_job()).then_some(&core.parcels),
                },
            )
        })
        .map(|target| (index, target.to_owned()))
    })?;
    let permit = level_change_permit(
        &allocator.buildings[building_idx],
        Some(&allocator.derived_entrance(
            building_idx,
            &core.region_graph,
            &core.transit_network.lane_system,
        )),
        &core.region_graph,
        &core.transit_network.lane_system,
    );
    let building = allocator.building_handles.handle(building_idx);
    core.demand
        .level_change_requests
        .push_back(QueuedLevelChange {
            slot: core.time.absolute_slot(),
            building,
            target_asset_id: target,
            permit,
        });
    Some(building_idx)
}
