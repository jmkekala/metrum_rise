// SPDX-License-Identifier: GPL-3.0-or-later

//! Growth's block scans kept between hours (`PERF-46`): which blocks an hour scans again after
//! each kind of edit. That a kept block equals its scan made now is asserted by every scan of a
//! test build (`city_checks`), so each step here is also that comparison.

use crate::nodes::sim::city_tests::parcel_book::fixtures::{block_at, commit, fill};
use crate::nodes::sim::city_tests::parcel_slot::fixtures::{install_stock, painted_town, place_at};
use crate::nodes::sim::city_tests::parcel_slot::growth_fixtures::{execute, scan};
use crate::nodes::sim::core::SimCore;
use crate::simulation::buildings::allocator::BuildingSiteEnvironment;
use crate::simulation::buildings::allocator::placement::parcel_slot::fixtures::HOUSE;
use crate::simulation::economy::definitions::ResourceRuntimeId;
use crate::simulation::parcels::frontage::LineValue;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::zoning::ZoneType;
use godot::prelude::Vector2;
use std::collections::BTreeMap;

// The blocks the next scan reads again.
fn scanned(core: &mut SimCore) -> u64 {
    let before = core.allocator.kept_scans.scanned();
    scan(core);
    core.allocator.kept_scans.scanned() - before
}

// The blocks the scan of a zone slot reads again.
fn zone_scanned(core: &SimCore, zone: ZoneType, priorities: &[(ResourceRuntimeId, f32)]) -> u64 {
    let catalog = core.demand.shared_runtime_catalog();
    let assets = (core.allocator)
        .collect_spawn_asset_candidates_by_profile(&core.zone_profiles, &catalog);
    let before = core.allocator.kept_scans.scanned();
    core.allocator.collect_demand_spawn_candidates_from_assets(
        core.config.zone_cell_m,
        &core.zone_profiles,
        &core.region_graph,
        &catalog,
        priorities,
        BuildingSiteEnvironment {
            road_surface: &core.transit_network.roadbed,
            terrain: &core.heightmap,
            parcels: Some(&core.parcels),
        },
        &assets,
        Some(zone),
    );
    core.allocator.kept_scans.scanned() - before
}

fn stamps(core: &mut SimCore) -> BTreeMap<u64, u64> {
    core.adopt_book_and_seal_take();
    (core.parcels.painted_blocks_stamped()).map(|(key, _, stamp)| (key, stamp)).collect()
}

// The painted blocks whose entry was made again since `before`.
fn restamped(core: &mut SimCore, before: &BTreeMap<u64, u64>) -> u64 {
    let now = stamps(core);
    now.iter().filter(|(key, stamp)| before.get(key) != Some(stamp)).count() as u64
}

/// The work bar: after a first scan an hour scans no block; a landing, a removal and a repaint
/// scan the blocks whose entries they made again and, on flat ground, no other; a road, the
/// ground and the registry scan every block once.
#[test]
fn an_hour_scans_the_blocks_whose_inputs_moved() {
    let mut core = painted_town();
    let blocks = core.parcels.painted_block_count() as u64;
    assert!(blocks >= 7);
    assert_eq!(scanned(&mut core), blocks, "the first scan reads every block");
    assert_eq!(scanned(&mut core), 0, "nothing moved");
    // a landing in each zone
    let found = scan(&mut core);
    for candidate in [&found.residential[0], &found.commercial[0], &found.industrial[0]] {
        let before = stamps(&mut core);
        execute(&mut core, &candidate.action).expect("a landing");
        let moved = restamped(&mut core, &before);
        assert!((1..blocks).contains(&moved), "{moved} of {blocks}");
        assert_eq!(scanned(&mut core), moved, "a landing");
        assert_eq!(scanned(&mut core), 0);
    }
    // the first building removed: the last one moves into its row and drops nothing
    let before = stamps(&mut core);
    assert!(core.bulldoze_building(0));
    let moved = restamped(&mut core, &before);
    assert!((1..blocks).contains(&moved), "{moved} of {blocks}");
    assert_eq!(scanned(&mut core), moved, "a removal");
    // its undo writes the fields of the rows it restores: every block
    assert!(core.undo_action_internal());
    assert_eq!(scanned(&mut core), blocks, "the removal undone");
    // a repaint of one block
    let before = stamps(&mut core);
    fill(&mut core, LineValue::Erase, -180.0, -100.0);
    fill(&mut core, LineValue::Land(LandUse::CommercialLow), -180.0, -100.0);
    let moved = restamped(&mut core, &before);
    assert!((1..blocks).contains(&moved), "{moved} of {blocks}");
    assert_eq!(scanned(&mut core), moved, "a repaint");
    // the whole drops
    commit(&mut core, (-150.0, -100.0), (-50.0, -100.0));
    let blocks = stamps(&mut core).len() as u64;
    assert_eq!(scanned(&mut core), blocks, "a road");
    assert_eq!(scanned(&mut core), 0);
    // the no-build flag alone compiles no roadbed piece
    let roads = core.transit_network.roadbed.generation();
    for enabled in [true, false] {
        core.set_no_building_spawn_internal(0, enabled);
        assert_eq!(core.transit_network.roadbed.generation(), roads);
        let blocks = stamps(&mut core).len() as u64;
        assert_eq!(scanned(&mut core), blocks, "the no-build flag {enabled}");
        assert_eq!(scanned(&mut core), 0);
    }
    let blocks = stamps(&mut core).len() as u64;
    let ground = core.heightmap.source_generation();
    core.heightmap.set_height(1, 1, 1.0);
    assert_ne!(core.heightmap.source_generation(), ground);
    assert_eq!(scanned(&mut core), blocks, "the ground");
    install_stock(&mut core);
    assert_eq!(scanned(&mut core), blocks, "the registry");
    assert_eq!(scanned(&mut core), 0);
}

/// An upgrade in place moves neither the book's free revision nor a stamp; one onto the same pad
/// scans nothing.
#[test]
fn an_upgrade_leaves_the_books_free_parcels() {
    let mut core = painted_town();
    let mut manifest = core.allocator.registry.get(HOUSE).unwrap().manifest.clone();
    manifest.asset_id = format!("{}_level_2", manifest.asset_id);
    manifest.building.as_mut().unwrap().level = 2;
    let dir = core.allocator.registry.get(HOUSE).unwrap().asset_dir.clone();
    core.allocator.registry.register("kuopio-test", manifest, dir);
    let house = place_at(&mut core, HOUSE, (-100.0, -100.0), 1).expect("a house");
    scan(&mut core);
    let (stamps_before, revision) = (stamps(&mut core), core.parcels.free_revision());
    let changes = core.allocator.building_ref_revision();
    let catalog = core.demand.shared_runtime_catalog();
    core.allocator
        .apply_level_change_action(
            house,
            &format!("{HOUSE}_level_2"),
            &catalog,
            core.config.zone_cell_m,
            &core.region_graph,
            BuildingSiteEnvironment {
                road_surface: &core.transit_network.roadbed,
                terrain: &core.heightmap,
                parcels: Some(&core.parcels),
            },
        )
        .expect("the upgrade fits");
    core.publish_pending_building_site_changes();
    assert_ne!(core.allocator.building_ref_revision(), changes, "the upgrade is logged");
    assert_eq!(stamps(&mut core), stamps_before);
    assert_eq!(core.parcels.free_revision(), revision);
    assert_eq!(scanned(&mut core), 0, "the same pad at the same height");
    // a change that names no rows compares the sites: none moved
    core.allocator.bump_building_ref_revision();
    assert_eq!(scanned(&mut core), 0);
}

/// The change log names a removed building's row, not its site: the block whose lots its pad
/// barred by height alone is scanned again when it goes, and when its height comes back into
/// reach, though the block's own entry stands.
#[test]
fn a_standing_pads_height_reaches_the_next_block() {
    let mut core = painted_town();
    let house = place_at(&mut core, HOUSE, (-100.0, -100.0), 1).expect("a house");
    scan(&mut core);
    let height = core.allocator.buildings[house].support_height_m;
    let cell_m = core.config.zone_cell_m;
    let free = |core: &mut SimCore| {
        let found = scan(core);
        found.availability.map(|a| a.unusable_lots).iter().sum::<usize>()
    };
    let level = free(&mut core);
    let own = block_at(&core, -100.0, -100.0);
    let before = stamps(&mut core);
    core.allocator.set_support_heights(&[(house, height + 60.0)], cell_m);
    core.publish_pending_building_site_changes();
    assert_eq!(stamps(&mut core), before, "a height is not the book's");
    let raised = scanned(&mut core);
    assert!(raised > 1, "the house's own block {own:#x} and one across a street, not {raised}");
    assert!(raised < before.len() as u64, "not the blocks out of reach");
    assert!(free(&mut core) > level, "lots beside the raised pad stand no more");
    let before = stamps(&mut core);
    assert!(core.bulldoze_building(house));
    let entries = restamped(&mut core, &before);
    assert!(scanned(&mut core) > entries, "the old site's neighbours too");
    assert!(free(&mut core) <= level);
}

/// A farm's field is the allocator's own input (a farm on a parcel tells the book nothing): any
/// write of the field index scans every block again. An explicit building is taken land: its
/// blocks' entries are made again.
#[test]
fn a_field_written_scans_every_block() {
    let mut core = painted_town();
    let blocks = core.parcels.painted_block_count() as u64;
    scan(&mut core);
    let field = [
        Vector2::new(-120.0, -120.0),
        Vector2::new(-80.0, -120.0),
        Vector2::new(-80.0, -80.0),
        Vector2::new(-120.0, -80.0),
    ];
    let before = stamps(&mut core);
    core.allocator.field_clearance_mut().set(0, &field);
    assert_eq!(restamped(&mut core, &before), 0, "no building owns it: the book is not told");
    assert_eq!(scanned(&mut core), blocks);
    assert_eq!(scanned(&mut core), 0);
    core.allocator.field_clearance_mut().set(0, &[]);
    assert_eq!(scanned(&mut core), blocks);
}

/// Shops are scanned again when the order of their priorities moves, not when their unmet demand
/// does; the other zones never for it; and scans of other zones keep their own blocks.
#[test]
fn shops_are_scanned_again_when_their_priorities_change_order() {
    let mut core = painted_town();
    scan(&mut core);
    let catalog = core.demand.shared_runtime_catalog();
    let resources = catalog.resource_count() as ResourceRuntimeId;
    let of = |order: &mut dyn Iterator<Item = ResourceRuntimeId>, unmet: f32| {
        order.map(|r| (r, unmet)).collect::<Vec<_>>()
    };
    let hour = |zone, priorities: &[_]| zone_scanned(&core, zone, priorities);
    let up = of(&mut (0..resources), 1.0);
    let more = of(&mut (0..resources), 7.0);
    let down = of(&mut (0..resources).rev(), 1.0);
    let shops = hour(ZoneType::Commercial, &up);
    assert!(shops >= 2);
    let houses = hour(ZoneType::Residential, &up);
    assert!(houses >= 2);
    assert_eq!(hour(ZoneType::Commercial, &more), 0, "the same order");
    assert_eq!(hour(ZoneType::Residential, &down), 0, "homes have no priority");
    assert_eq!(hour(ZoneType::Commercial, &down), shops, "another order");
    assert_eq!(hour(ZoneType::Commercial, &down), 0);
}

/// A load runs the three zones' scans, so its first hour scans no block.
#[test]
fn a_load_leaves_the_zone_slots_scans_kept() {
    let mut core = painted_town();
    place_at(&mut core, HOUSE, (-100.0, -100.0), 1).expect("a house");
    let path = std::env::temp_dir().join(format!("kept_scans_{}.sav", std::process::id()));
    core.save_game_settled(path.to_str().unwrap(), None).unwrap();
    let mut loaded = crate::nodes::sim::city_tests::parcel_book::fixtures::grid_city();
    loaded.allocator.registry = core.allocator.registry.clone();
    loaded.load_game_internal(path.to_str().unwrap()).unwrap();
    std::fs::remove_file(path).unwrap();
    loaded.adopt_book_and_seal_take();
    assert!(loaded.allocator.kept_scans.scanned() >= 7);
    for zone in [ZoneType::Residential, ZoneType::Commercial, ZoneType::Industrial] {
        assert_eq!(zone_scanned(&loaded, zone, &[]), 0, "{zone:?}");
    }
}
