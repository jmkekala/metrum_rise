// SPDX-License-Identifier: GPL-3.0-or-later

//! A log landing's forest area (`ECON-82`): its survey, what may lie on it and its yield. The
//! landing is the field tests' farm on the forestry profile, until a pack binds one.

use super::fields::farm_fixture;
use super::*;
use crate::assets::asset::pile_bed::tests::register_landing;
use crate::assets::asset::{BuildingExtractorData, BuildingFieldData, shown_stacks};
use crate::nodes::sim::core::lot_fences::{FENCE_STRIDE, GRAVE_PIECE_BASE};
use crate::nodes::simulation_node::vegetation_api::{CANOPY_SALT, publish_yards, scatter_layer};
use crate::simulation::agriculture::PolygonFootprint;
use crate::simulation::agriculture::felling::{Compartment, FellingCalendar};
use crate::simulation::economy::agents::{VEHICLE_FORWARDER, VEHICLE_HARVESTER};
use crate::simulation::parking::StandingVehicle;
use crate::simulation::buildings::allocator::ExplicitServicePlacementRejection;
use crate::simulation::vegetation::{VegetationConfig, VegetationGenerator};
use crate::simulation::vegetation::edits::pack_patch_key;
use godot::prelude::Vector2;
use std::collections::{BTreeMap, BTreeSet};

const HECTARE_M2: f32 = 10_000.0;

pub(super) fn rectangle(x: f32, z: f32, width: f32, depth: f32) -> Vec<Vector2> {
    let corner = Vector2::new(x, z);
    [(0.0, 0.0), (width, 0.0), (width, depth), (0.0, depth)]
        .map(|(x, z)| corner + Vector2::new(x, z))
        .to_vec()
}

pub(super) fn grow_forest(core: &mut SimCore, coverage: f32) {
    let config = VegetationConfig {
        coverage,
        ..VegetationConfig::default()
    };
    core.vegetation = VegetationGenerator::resolve(config, &core.config);
}

pub(super) fn lay_road(core: &mut SimCore, from: (f32, f32), to: (f32, f32), class: EdgeClass) {
    let points = [from, to].map(|(x, z)| Vector3::new(x, 0.0, z)).to_vec();
    let cell = core.config.zone_cell_m;
    core.transit_network.add_road(
        &mut core.region_graph,
        points,
        1,
        1,
        class,
        cell,
        &mut core.allocator,
    );
    core.transit_network.roadbed.compile_dirty(&core.region_graph);
}

// The farm's fixture under forest everywhere, its farm at x 0 and a landing at x -300 on the
// same street, which runs from x -500 to 500 at z 0; with the z just behind their lots.
pub(super) fn landing_fixture() -> (SimCore, usize, usize, f32) {
    let (mut core, farm, _) = farm_fixture();
    grow_forest(&mut core, 1.0);
    let farm_id = core.allocator.buildings[farm].asset_id.clone();
    let grain = core.allocator.registry.get(&farm_id).unwrap().manifest.clone();
    let mut landing = grain.clone();
    landing.asset_id = "landing_test".to_owned();
    let building = landing.building.as_mut().unwrap();
    building.economy_profile = Some("forestry_basic".into());
    building.field = Some(BuildingFieldData {
        resource: "logs".into(),
        area_mode: "player_polygon".into(),
    });
    let mut mine = grain;
    mine.asset_id = "mine_test".to_owned();
    let building = mine.building.as_mut().unwrap();
    building.economy_profile = Some("coal_mine_basic".into());
    building.field = None;
    building.extractor = Some(BuildingExtractorData {
        resource: "coal".into(),
        area_mode: "player_polygon".into(),
    });
    register_landing(&mut core.allocator.registry, "test", landing, 9);
    (core.allocator.registry).register("test", mine, String::new());
    let landing = core
        .place_industry_building_internal("test:landing_test", -300.0, 8.0)
        .unwrap();
    let lots = [farm, landing].map(|idx| core.allocator.building_sites[idx].lot_footprint_world);
    let back = lots.iter().flatten().map(|corner| corner.y).fold(f32::MIN, f32::max) + 1.0;
    (core, farm, landing, back)
}

fn bulldoze(core: &mut SimCore, building: usize) {
    assert!(core.allocator.remove_building_for_bulldoze(
        building,
        &mut core.agents,
        &mut core.households,
        &mut core.logistics,
        &mut core.treasury.balance,
        core.time.day_index,
    ));
    core.publish_pending_building_site_changes();
}

// The logs one day of its full crew gives, with machinery for its upkeep.
fn logs_of_a_full_day(core: &mut SimCore, landing: usize) -> f32 {
    let catalog = load_runtime_economy_catalog().unwrap();
    let crew = core.allocator.worker_capacity_with_catalog(landing, &catalog);
    let [logs, machinery] =
        ["logs", "machinery"].map(|id| catalog.resource_runtime_id_for_id(id).unwrap());
    let building = &mut core.allocator.buildings[landing];
    building.worker_count = crew;
    building.commercial_activity_floor_scale = 1.0;
    building.set_inventory_units(machinery, 100.0);
    building.set_inventory_units(logs, 0.0);
    for _ in 0..24 {
        (core.agriculture).produce_hourly(&mut core.allocator, &catalog);
    }
    core.allocator.buildings[landing].inventory_units(logs)
}

#[test]
fn a_hundred_hectares_of_forest_give_forty_tonnes_a_day_and_half_the_forest_half() {
    let (mut core, _, landing, back) = landing_fixture();
    lay_road(&mut core, (-300.0, 200.0), (-300.0, 900.0), EdgeClass::Standard);
    lay_road(&mut core, (200.0, 200.0), (200.0, 900.0), EdgeClass::Standard);
    let area = rectangle(-500.0, back, 1_000.0, 1_000.0);
    core.time.day_index = 5;
    core.commit_field_polygon_internal(landing, area.clone()).unwrap();
    let site = core.agriculture.site_for_building(landing).unwrap();
    assert_eq!((site.area_m2, site.productive_m2), (100.0 * HECTARE_M2, 100.0 * HECTARE_M2));
    assert_eq!(site.opened_day, 5);
    assert_eq!(core.allocator.buildings[landing].work_area_scale, 100.0);
    let whole = logs_of_a_full_day(&mut core, landing);
    assert!((whole - 40_000.0).abs() < 1.0, "{whole} kg");

    // A lake over the area's western half: its cells' centres are dry from x 0 on.
    let (west, north) = core.watermap.world_to_grid_cell_clamped(-600.0, 0.0);
    let (east, south) = core.watermap.world_to_grid_cell_clamped(-1.0, 1_100.0);
    let width = core.watermap.width;
    let lake: Vec<_> = (north..=south)
        .flat_map(|z| (west..east).map(move |x| (z * width + x, 2.0)))
        .collect();
    core.watermap.write_baseline_depth_samples(&lake);
    // The site keeps what it was surveyed with until its area is drawn again.
    core.allocator.buildings[landing].worker_count = 0;
    assert_eq!(
        core.agriculture.site_for_building(landing).unwrap().productive_m2,
        100.0 * HECTARE_M2
    );
    core.time.day_index = 9;
    let preview = core.preview_work_area_internal(landing, &area).unwrap();
    core.commit_field_polygon_internal(landing, area).unwrap();
    let site = core.agriculture.site_for_building(landing).unwrap();
    assert_eq!((preview.area_m2, preview.productive_m2), (site.area_m2, site.productive_m2));
    let share = site.productive_m2 / site.area_m2;
    assert!((share - 0.5).abs() < 0.02, "{share}");
    assert_eq!(site.opened_day, 5, "an edit keeps the opening day");
    let (area_m2, productive_m2) = (site.area_m2, site.productive_m2);
    let half = logs_of_a_full_day(&mut core, landing);
    assert!((half - 40_000.0 * share).abs() < 1.0, "{half} kg");
    let summary = core.forest_area_summary(landing, area_m2, productive_m2).unwrap();
    assert_eq!(
        summary,
        format!(
            "forest {:.1} of 100.0 ha, {:.0} kg a day",
            productive_m2 / HECTARE_M2,
            40_000.0 * share
        )
    );
}

// The reach asks for a road to forest alone (the user's decision of 2026-12-26): far ground under a
// lake neither refuses the area nor is offered a road. Forest that comes there later counts at the
// next edit, and the standing area keeps what it was drawn with.
#[test]
fn far_ground_without_forest_needs_no_road() {
    let (mut core, _, landing, back) = landing_fixture();
    let deep = rectangle(-480.0, back, 960.0, 600.0);
    assert!(core.commit_field_polygon_internal(landing, deep.clone()).is_err());
    let (west, north) = core.watermap.world_to_grid_cell_clamped(-600.0, 380.0);
    let (east, south) = core.watermap.world_to_grid_cell_clamped(600.0, 800.0);
    let width = core.watermap.width;
    let lake = |depth_m: f32| -> Vec<_> {
        (north..=south)
            .flat_map(|z| (west..=east).map(move |x| (z * width + x, depth_m)))
            .collect()
    };
    core.watermap.write_baseline_depth_samples(&lake(2.0));
    assert!(core.offer_forest_roads(landing, &deep).is_none(), "no road is asked for");
    let site = core.commit_field_polygon_internal(landing, deep.clone()).unwrap();
    let stored = |core: &SimCore| {
        let site = core.agriculture.site_for_building(landing).unwrap();
        (site.area_m2, site.productive_m2)
    };
    let drawn = stored(&core);
    assert_eq!(drawn.0, site.area_m2);
    assert!(drawn.1 < 0.7 * drawn.0, "the lake yields nothing: {drawn:?}");

    core.watermap.write_baseline_depth_samples(&lake(0.0));
    assert_eq!(stored(&core), drawn);
    let error = core.commit_field_polygon_internal(landing, deep.clone()).unwrap_err();
    assert!(error.contains("ha of this area's forest is more than 400 m from a road"), "{error}");
    assert_eq!(stored(&core), drawn, "a refused edit changes nothing");
    assert!(core.offer_forest_roads(landing, &deep).is_some());
}

#[test]
fn an_area_without_enough_forest_or_too_far_from_a_road_is_refused() {
    let (mut core, farm, landing, back) = landing_fixture();
    let near = rectangle(-480.0, back, 960.0, 360.0);
    assert!(core.validate_field_polygon_internal(landing, &near).is_ok());
    let cash = core.treasury.balance;
    let refusal = |core: &mut SimCore, area: &[Vector2]| {
        core.commit_field_polygon_internal(landing, area.to_vec()).unwrap_err()
    };
    // 960 m of compartment rows centred at z 416 to 608 lie past the street's 400 m.
    let deep = rectangle(-480.0, back, 960.0, 600.0);
    let error = refusal(&mut core, &deep);
    assert!(error.contains("ha of this area's forest is more than 400 m from a road"), "{error}");
    let far: f32 = error.split(' ').next().unwrap().parse().unwrap();
    assert!((far - 4.0 * 15.0 * 0.4096).abs() < 3.0, "{error}");
    // A second road brings the rows within reach.
    lay_road(&mut core, (-400.0, 700.0), (400.0, 700.0), EdgeClass::Standard);
    assert!(core.validate_field_polygon_internal(landing, &deep).is_ok());
    let small = rectangle(-480.0, back, 400.0, 500.0);
    let error = refusal(&mut core, &small);
    assert!(error.contains("at least 25.0 ha of forest; it holds 20.0"), "{error}");
    grow_forest(&mut core, 0.0);
    assert_eq!(refusal(&mut core, &near), "there is no forest under this area");
    assert_eq!(core.treasury.balance, cash);
    assert!(core.agriculture.site_for_building(landing).is_none());
    // A farm's field asks for no forest and no road, and it yields from all of its area.
    let field = rectangle(-8.0, back, 400.0, 600.0);
    core.commit_field_polygon_internal(farm, field).unwrap();
    let site = core.agriculture.site_for_building(farm).unwrap();
    assert_eq!(site.productive_m2, site.area_m2);
}

#[test]
fn roads_cross_a_forest_area_and_nothing_else_stands_on_it() {
    let (mut core, farm, landing, back) = landing_fixture();
    lay_road(&mut core, (-400.0, 200.0), (400.0, 200.0), EdgeClass::Standard);
    let area = rectangle(-480.0, back, 960.0, 360.0);
    assert!(
        core.validate_field_polygon_internal(farm, &area)
            .unwrap_err()
            .contains("road")
    );
    core.commit_field_polygon_internal(landing, area.clone()).unwrap();
    assert!(core.allocator.field_clearance.is_empty());

    // Houses and every other lot, in the hover and the commit.
    for asset in ["test:landing_test", "test:field_test"] {
        let preview = core
            .get_industry_building_placement_preview_internal(asset, 200.0, 208.0)
            .unwrap()
            .preview;
        assert_eq!(preview.rejection, Some(ExplicitServicePlacementRejection::ForestAreaOverlap));
        assert_eq!(
            core.place_industry_building_internal(asset, 200.0, 208.0),
            Err(ExplicitServicePlacementRejection::ForestAreaOverlap)
        );
    }
    // Zoning: the crossing road's sides give no parcel, the street outside the area does.
    core.adopt_book_and_seal_take();
    core.finalize_network_render_products();
    let crossing = (0..core.region_graph.edge_count())
        .find(|&edge| {
            let edge = core.region_graph.edge(edge);
            !edge.deleted && edge.geometry[0].z == 200.0
        })
        .expect("the crossing road");
    let land_use = crate::simulation::parcels::land_use::LandUse::ResidentialLow;
    use crate::nodes::sim::core::street_scene::{free_parcel_at, zone_side_at};
    let point = Vector2::new(100.0, 208.0);
    zone_side_at(&mut core, crossing, point, 60.0, land_use);
    assert_eq!(free_parcel_at(&mut core, point), None);

    // Fields, mines and another forest, each behind its own building.
    let behind = |x: f32| rectangle(x - 8.0, back, 100.0, 100.0);
    let error = core.validate_field_polygon_internal(farm, &behind(0.0)).unwrap_err();
    assert_eq!(error, "field overlaps a forest area");
    let mine = core
        .place_industry_building_internal("test:mine_test", 250.0, 8.0)
        .unwrap();
    let error = core.preview_work_area_internal(mine, &behind(250.0)).err();
    assert_eq!(error.as_deref(), Some("extraction area overlaps a forest area"));
    let second = core
        .place_industry_building_internal("test:landing_test", 380.0, 8.0)
        .unwrap();
    let error = core.preview_work_area_internal(second, &behind(380.0)).err();
    assert_eq!(error.as_deref(), Some("forest area overlaps another forest area"));
    // The area itself may be drawn again, over its own land.
    assert!(core.validate_field_polygon_internal(landing, &area).is_ok());

    // The grain mask draws no forest, and the plants under it stay.
    assert_eq!(
        core.get_agriculture_field_overlay_world_bounds_internal(),
        godot::prelude::Vector4::ZERO
    );
}

#[test]
fn a_forest_area_follows_its_landing_through_removals_undo_and_load() {
    let (mut core, farm, landing, back) = landing_fixture();
    let area = rectangle(-480.0, back, 960.0, 300.0);
    core.commit_field_polygon_internal(landing, area.clone()).unwrap();
    let probe = rectangle(0.0, 100.0, 10.0, 10.0);
    // The farm's removal moves the landing into its slot.
    bulldoze(&mut core, farm);
    let landing = farm;
    assert!(core.allocator.forest_clearance.has_field(landing));
    assert_eq!(core.agriculture.site_for_building(landing).unwrap().resource_id, "logs");
    let saved = core.agriculture.site_for_building(landing).unwrap().clone();

    assert!(core.push_building_removal_undo(landing));
    bulldoze(&mut core, landing);
    core.seal_building_removal_undo(0.0);
    assert!(core.agriculture.sites().is_empty());
    assert!(core.allocator.forest_clearance.is_empty());
    assert!(core.undo_action_internal());
    let site = core.agriculture.site_for_building(landing).unwrap();
    assert_eq!(
        (site.productive_m2, site.opened_day, &site.polygon_world),
        (saved.productive_m2, saved.opened_day, &saved.polygon_world)
    );
    assert!(core.allocator.forest_clearance.overlaps_polygon(&probe));

    // What a load does with the saved sites.
    let restored = AgricultureSystem::from_sites(core.agriculture.sites().to_vec());
    core.allocator.drawn_field_mut(true).clear();
    restored.apply_work_area_scales(&mut core.allocator);
    assert!(core.allocator.forest_clearance.overlaps_polygon(&probe));
    assert!(core.allocator.field_clearance.is_empty());
}

// The vegetation revisions, and the bare compartments round the landing.
type ForestState = (BTreeMap<i64, u64>, BTreeSet<Compartment>);

fn forest_state(core: &SimCore) -> ForestState {
    let calendar = core.felling_calendar();
    let bare = (-32..32)
        .flat_map(|z| (-32..32).map(move |x| Vector2::new(x as f32, z as f32)))
        .map(|at| (at + Vector2::splat(0.5)) * 64.0)
        .filter(|&at| core.felled_days_ago(at).is_some())
        .map(|at| calendar.compartment_at(at));
    (core.vegetation_edits.patch_generations().collect(), bare.collect())
}

// Asserts that since `before` the patches whose compartments changed advanced once, and no other.
// The number of them.
fn patches_restaled(core: &SimCore, before: &ForestState, step: &str) -> usize {
    let after = forest_state(core);
    let changed: BTreeSet<i64> = (before.1.symmetric_difference(&after.1))
        .map(|&compartment| FellingCalendar::patch_of(compartment))
        .map(|[x, z]| pack_patch_key(x, z))
        .collect();
    let mut expected = before.0.clone();
    for &key in &changed {
        *expected.entry(key).or_default() += 1;
    }
    assert_eq!(after.0, expected, "{step}");
    changed.len()
}

// The patches the renderer builds again are the ones whose bare compartments changed: at a day's
// close, and when the area is drawn, edited, removed and brought back.
#[test]
fn a_forest_areas_cuts_restale_their_own_patches_alone() {
    let (mut core, _, landing, back) = landing_fixture();
    lay_road(&mut core, (-400.0, 300.0), (400.0, 300.0), EdgeClass::Standard);
    let area = |depth: f32| rectangle(-480.0, back, 960.0, depth);
    let mut state = forest_state(&core);
    core.commit_field_polygon_internal(landing, area(500.0)).unwrap();
    patches_restaled(&core, &state, "drawn");
    let mut restaled = 0;
    for _ in 0..100 {
        state = forest_state(&core);
        core.time.day_index += 1;
        core.close_forest_day(core.time.day_index);
        restaled += patches_restaled(&core, &state, "a day's close");
    }
    assert!(restaled > 20, "{restaled} patches in 100 days");

    // Drawn again as it is, nothing changes; a moved edge changes the patches it swept.
    state = forest_state(&core);
    assert!(state.1.len() > 10);
    core.commit_field_polygon_internal(landing, area(500.0)).unwrap();
    assert_eq!(patches_restaled(&core, &state, "drawn again"), 0);
    core.commit_field_polygon_internal(landing, area(330.0)).unwrap();
    assert!(patches_restaled(&core, &state, "edited") > 0);

    state = forest_state(&core);
    let whole = |core: &mut SimCore| {
        let cell = core.vegetation.canopy_cell_m;
        scatter_layer(core, Vector2::new(-512.0, 0.0), 1024.0, cell, CANOPY_SALT, true)
    };
    let cut = whole(&mut core);
    assert!(core.bulldoze_building(landing));
    assert!(core.felled_days_ago(Vector2::new(0.0, 200.0)).is_none());
    assert!(whole(&mut core).len() > cut.len(), "the trees return at once");
    assert!(forest_state(&core).1.is_empty());
    assert!(core.undo_action_internal());
    assert_eq!(forest_state(&core).1, state.1);
    assert_eq!(whole(&mut core), cut);
    // Removed and restored: the bare patches alone advanced, twice, but for the two on which the
    // landing's own lot lies, whose yard comes and goes with it.
    let bare: BTreeSet<i64> = (state.1.iter())
        .map(|&compartment| FellingCalendar::patch_of(compartment))
        .map(|[x, z]| pack_patch_key(x, z))
        .collect();
    let lot = core.allocator.building_sites[landing].lot_footprint_world;
    let of_lot: BTreeSet<i64> = (lot.iter().flat_map(|&at| [-8.0, 8.0].map(|z| at + Vector2::new(0.0, z))))
        .map(|at| FellingCalendar::patch_of(core.felling_calendar().compartment_at(at)))
        .map(|[x, z]| pack_patch_key(x, z))
        .collect();
    assert!(of_lot.len() == 2 && bare.difference(&of_lot).count() > 0, "{of_lot:x?} {bare:x?}");
    let others = (core.vegetation_edits.patch_generations()).filter(|(key, _)| !of_lot.contains(key));
    for (key, generation) in others {
        let was = state.0.get(&key).copied().unwrap_or(0);
        assert_eq!(generation, was + 2 * u64::from(bare.contains(&key)), "patch {key:x}");
    }
}

// Asserts that the ground's mask says at every texel's centre what the vegetation is told there: the
// day of the cut where the forest stood and is bare, nothing elsewhere. Its painted texels.
fn painted_ground(core: &SimCore, along_z: bool) -> usize {
    let ground = &core.felled_ground;
    let ([columns, rows], bounds) = (ground.size(), ground.world_bounds());
    let texels = ground.bytes().as_chunks::<2>().0;
    assert_eq!(texels.len(), columns * rows);
    assert_eq!((bounds.z, bounds.w), (columns as f32 * 16.0, rows as f32 * 16.0));
    let mut painted = 0;
    for (index, &[cover, word]) in texels.iter().enumerate() {
        let texel = Vector2::new((index % columns) as f32 + 0.5, (index / columns) as f32 + 0.5);
        let at = Vector2::new(bounds.x, bounds.y) + texel * 16.0;
        let forest = core.vegetation.in_stand(at.x, at.y)
            && !core.watermap.visible_water_at(at.x, at.y)
            && !core.allocator.on_placed_lot(at);
        let ago = core.felled_days_ago(at).filter(|_| forest);
        assert_eq!(cover, if ago.is_some() { 255 } else { 0 }, "{at}");
        if let Some(ago) = ago {
            let day = u32::from(word) & 127;
            assert_eq!((core.time.day_index - day) % 128, ago, "{at}");
            assert_eq!(word >= 128, along_z, "{at}");
            painted += 1;
        }
    }
    painted
}

// The ground of the cut patches (round F3b) is the calendar's at every texel, day after day, over
// an area's edits, its removal and its undo; it moves on the days a compartment changes and rests
// on all others.
#[test]
fn the_bare_ground_is_the_calendars_and_rests_while_nothing_is_cut() {
    let (mut core, _, landing, back) = landing_fixture();
    lay_road(&mut core, (-400.0, 300.0), (400.0, 300.0), EdgeClass::Standard);
    grow_forest(&mut core, 0.9);
    assert_eq!(core.felled_ground.bytes().len(), 0);
    let area = |half: f32, depth: f32| rectangle(-half, back, half * 2.0, depth);
    core.commit_field_polygon_internal(landing, area(480.0, 500.0)).unwrap();
    let (mut days_moved, mut most) = (0, 0);
    for _ in 0..100 {
        let (before, revision) = (core.felled_ground.clone(), core.felled_ground.revision());
        core.time.day_index += 1;
        core.close_forest_day(core.time.day_index);
        most = most.max(painted_ground(&core, false));
        let moved = before.bytes() != core.felled_ground.bytes();
        assert_eq!(core.felled_ground.revision(), revision + u64::from(moved));
        days_moved += u32::from(moved);
    }
    assert!((20..100).contains(&days_moved), "{days_moved} days of 100 moved");
    assert!(most > 100, "{most} texels");

    let held = core.felled_ground.clone();
    core.commit_field_polygon_internal(landing, area(480.0, 500.0)).unwrap();
    assert_eq!(core.felled_ground.revision(), held.revision(), "drawn again as it was");
    // Narrower than deep: other bounds, and the strip roads turn.
    core.commit_field_polygon_internal(landing, area(290.0, 690.0)).unwrap();
    assert!(painted_ground(&core, true) > 0);
    // The longest side turns while the bounds stay in the same compartments.
    core.commit_field_polygon_internal(landing, area(330.0, 655.0)).unwrap();
    let bounds = core.felled_ground.world_bounds();
    assert!(painted_ground(&core, false) > 0);
    core.commit_field_polygon_internal(landing, area(330.0, 665.0)).unwrap();
    assert_eq!(core.felled_ground.world_bounds(), bounds);
    assert!(painted_ground(&core, true) > 0);
    let held = core.felled_ground.clone();
    core.rebuild_felled_ground();
    assert_eq!(core.felled_ground.bytes(), held.bytes());
    assert!(core.bulldoze_building(landing));
    assert_eq!(core.felled_ground.bytes().len(), 0);
    assert!(core.felled_ground.revision() > held.revision() + 1);
    assert!(core.undo_action_internal());
    assert_eq!(core.felled_ground.bytes(), held.bytes());
}

// The mask's bytes, told for the record: 16 m texels of two bytes over the areas' bounds.
#[test]
fn the_bare_grounds_mask_stays_small() {
    use crate::simulation::agriculture::PolygonFootprint;
    use crate::simulation::agriculture::felling::{FellingCalendar, ground::FelledGround};
    let calendar = FellingCalendar::new((18_000.0, 18_000.0), 1, 0);
    let bytes = |x: f32, width: f32| {
        let area = rectangle(x, x, width, width);
        let bounds = calendar.bounds_of(&PolygonFootprint::new(&area));
        FelledGround::over(&calendar, Some(bounds), 0).bytes().len()
    };
    let told = [bytes(-500.0, 1_000.0), bytes(-1_000.0, 2_000.0), bytes(-9_000.0, 17_999.0)];
    eprintln!("FELLED GROUND bytes: 100 ha {}, 400 ha {}, opposite corners {}", told[0], told[1], told[2]);
    assert!(told[0] <= 12_000 && told[1] <= 40_000 && told[2] <= 2_600_000, "{told:?}");
}

// The machines that stand, after a snapshot placed them.
fn machines(core: &mut SimCore) -> Vec<StandingVehicle> {
    core.show_forest_machines();
    core.parking.standing_vehicles()
}

// Both machines stand facing one way 15 m apart in one bare compartment, the area's newest with
// room, on dry ground inside the area and off every road; the forwarder is loaded in odd ones.
fn assert_in_the_newest_cut(core: &SimCore, landing: usize, stand: &[StandingVehicle]) {
    let [harvester, forwarder] = stand else { panic!("two machines: {stand:?}") };
    let at = |v: &StandingVehicle| Vector2::new(v.position[0], v.position[1]);
    assert_eq!([harvester.vehicle_type, forwarder.vehicle_type], [VEHICLE_HARVESTER, VEHICLE_FORWARDER]);
    assert_eq!(harvester.heading, forwarder.heading);
    let tail = Vector2::new(harvester.heading.sin(), harvester.heading.cos());
    assert!((at(harvester) - at(forwarder) + tail * 15.0).length() < 0.01, "{stand:?}");
    let calendar = core.felling_calendar();
    let cut = calendar.compartment_at(at(harvester));
    assert_eq!(calendar.compartment_at(at(forwarder)), cut);
    assert_eq!((harvester.empty, forwarder.empty), (false, !calendar.is_odd(cut)));
    let area = core.allocator.forest_clearance.footprint_of(landing).unwrap();
    for vehicle in stand {
        assert!(core.felled_days_ago(at(vehicle)).is_some(), "bare ground: {vehicle:?}");
        let (along, across) = (tail * 4.99, Vector2::new(-tail.y, tail.x) * 1.45);
        let corners = [along + across, along - across, -along - across, -along + across]
            .map(|corner| at(vehicle) + corner);
        for corner in corners {
            assert!(area.contains_point(corner));
            assert!(!core.watermap.visible_water_at(corner.x, corner.y));
            assert!(!core.allocator.any_site_hold_at(corner));
        }
        let ground = PolygonFootprint::new(&corners);
        assert!(!ground.overlaps_exposed_roads(&core.transit_network.roadbed), "{vehicle:?}");
        let lots = core.allocator.building_sites.iter().map(|site| &site.lot_footprint_world);
        assert!(lots.into_iter().all(|lot| !ground.overlaps(&PolygonFootprint::new(lot))));
    }
}

// The bar of the machines (`ECON-82` round F4b): none while a new area stands whole; then over 100
// days, with a road through the area and a lake in it, always in a bare compartment, off roads,
// water and lots, each moved at most once a day; a road laid over them moves them at once; they go
// with their area and come back with it, and a second run gives the same places.
#[test]
fn the_forest_machines_stand_in_the_newest_cut() {
    let run = || {
        let (mut core, _, landing, back) = landing_fixture();
        for asset in crate::assets::authoring::model_draft::vehicle::tests::forest_assets() {
            core.allocator.registry.register("vehicles", asset, String::new());
        }
        core.rebuild_vehicle_catalogue();
        lay_road(&mut core, (-400.0, 300.0), (400.0, 300.0), EdgeClass::Standard);
        let (west, north) = core.watermap.world_to_grid_cell_clamped(-200.0, 380.0);
        let (east, south) = core.watermap.world_to_grid_cell_clamped(-60.0, 460.0);
        let columns = core.watermap.width;
        let lake: Vec<_> = (north..=south)
            .flat_map(|z| (west..=east).map(move |x| (z * columns + x, 2.0)))
            .collect();
        core.watermap.write_baseline_depth_samples(&lake);
        assert!(machines(&mut core).is_empty(), "no area");
        core.commit_field_polygon_internal(landing, rectangle(-480.0, back, 960.0, 500.0)).unwrap();
        let area = |core: &SimCore| {
            let opened = core.forest_opened_day(landing).unwrap();
            let area = core.allocator.forest_clearance.footprint_of(landing).unwrap();
            core.felling_calendar().newest_felled(area, opened)
        };
        let mut days = Vec::new();
        let (mut whole, mut moves, mut later) = (0, 0, 0);
        for _ in 0..100 {
            let stand = machines(&mut core);
            if area(&core).is_empty() {
                assert!(stand.is_empty(), "a whole area shows none");
                whole += 1;
            } else if !stand.is_empty() {
                assert_in_the_newest_cut(&core, landing, &stand);
                let [x, z] = stand[0].position;
                let cut = core.felling_calendar().compartment_at(Vector2::new(x, z));
                later += u32::from(cut != area(&core)[0]);
            } else {
                assert!(days.len() < 15, "day {}: cuts and no machines", days.len());
            }
            // A second snapshot of the day changes nothing.
            core.build_parked_chunks();
            assert_eq!(machines(&mut core), stand);
            assert!(!core.parking.has_dirty_chunks());
            moves += u32::from(days.last().is_some_and(|last| *last != stand));
            days.push(stand);
            core.time.day_index += 1;
            core.close_forest_day(core.time.day_index);
        }
        (core, landing, days, [whole, moves, later])
    };
    let (mut core, landing, days, numbers) = run();
    eprintln!("MACHINES [days without a cut, days moved, days past the newest cut] {numbers:?}");
    assert!(numbers[1] > 15);
    assert_eq!(run().2, days, "a second run");

    // A road through where they stand moves them without a day's close.
    let stand = machines(&mut core);
    let [x, z] = stand[0].position;
    let over = [z - 40.0, z + 40.0].map(|z| Vector2::new(x, z));
    crate::nodes::sim::core::street_scene::add_street(&mut core, &over).unwrap();
    let moved = machines(&mut core);
    assert_ne!(moved, stand);
    assert_in_the_newest_cut(&core, landing, &moved);

    // Another shape of the area, none, and the area again.
    let depth = core.agriculture.site_for_building(landing).unwrap().polygon_world[0].y;
    core.commit_field_polygon_internal(landing, rectangle(-480.0, depth, 960.0, 330.0)).unwrap();
    let edited = machines(&mut core);
    assert_in_the_newest_cut(&core, landing, &edited);
    assert!(core.bulldoze_building(landing));
    assert!(machines(&mut core).is_empty() && !core.parking.has_standing());
    assert!(core.undo_action_internal());
    let places = |stand: &[StandingVehicle]| {
        stand.iter().map(|v| (v.vehicle_type, v.empty, v.position, v.heading)).collect::<Vec<_>>()
    };
    assert_eq!(places(&machines(&mut core)), places(&edited));

    // Without the models nothing stands there.
    core.vehicle_catalogue = Default::default();
    core.vehicle_catalogue.revision = 99;
    assert!(machines(&mut core).is_empty());
}

// The stacks the lot layer draws, full and low, after the marked piles and rows are built.
fn drawn(core: &mut SimCore) -> (usize, usize) {
    core.show_changed_yards();
    core.build_lot_fences();
    let ids: Vec<_> = core.allocator.registry.grave_row_ids().map(str::to_owned).collect();
    let code = |id: &str| GRAVE_PIECE_BASE + ids.iter().position(|other| other == id).unwrap() as f32;
    let [full, low] = ["test:prop.logs.full", "test:prop.logs.low"].map(code);
    let published = core.lot_fences.publication();
    let rows: Vec<f32> = published.chunks.values().flat_map(|chunk| chunk.rows()).collect();
    let count = |code: f32| rows.as_chunks::<FENCE_STRIDE>().0.iter().filter(|r| r[12] == code).count();
    assert_eq!(rows.len(), (count(full) + count(low)) * FENCE_STRIDE);
    (count(full), count(low))
}

// The bar of the pile: from 0 to 400 t and back the drawn stacks are the stock's loads begun, the
// last one low under half a load, nine at most; only a half load crossed notes the landing, and a
// farm's stock never does.
#[test]
fn a_landings_stacks_follow_its_stock() {
    let (mut core, farm, landing, _) = landing_fixture();
    core.publish_pending_building_site_changes();
    core.prepare_site_queries();
    publish_yards(&mut core);
    assert_eq!(drawn(&mut core), (0, 0));
    let catalog = core.demand.runtime_catalog();
    let [logs, grain] = ["logs", "grain"].map(|id| catalog.resource_runtime_id_for_id(id).unwrap());
    let step = 2_500.0;
    let mut noted = 0;
    for (change, steps) in [(step, 160), (-step, 160)] {
        for _ in 0..steps {
            let before = core.allocator.buildings[landing].inventory_units(logs);
            core.allocator.change_stock(landing, logs, change);
            core.allocator.change_stock(farm, grain, change.abs());
            let stock = core.allocator.buildings[landing].inventory_units(logs);
            assert_eq!(stock, before + change);
            let crossed = !core.allocator.changed_piles.is_empty();
            assert_eq!(crossed, shown_stacks(before, 99) != shown_stacks(stock, 99), "{stock} kg");
            noted += u32::from(crossed);
            // what stands, stated apart from the rule's own function
            let begun = (stock as u32).div_ceil(40_000);
            let last_low = stock > 0.0 && (stock as u32 - 1) % 40_000 + 1 < 20_000;
            let expected = match begun {
                10.. => (9, 0),
                begun => (begun as usize - usize::from(last_low), usize::from(last_low)),
            };
            assert_eq!(drawn(&mut core), expected, "{stock} kg");
        }
    }
    // 20 half loads each way: a stack begun and its half reached
    assert_eq!(noted, 40);
}

// `ECON-82`: a landing is no home, warns of no dock or yard it lacks, and needs its pile bed as no
// other building may have one.
#[test]
fn a_landing_has_a_pile_and_neither_home_nor_dock() {
    let (mut core, farm, landing, _) = landing_fixture();
    let ids = [farm, landing].map(|index| core.allocator.buildings[index].asset_id.clone());
    let capacity = |id: &str| {
        let manifest = &core.allocator.registry.get(id).unwrap().manifest;
        manifest.building.as_ref().unwrap().effective_household_capacity()
    };
    assert_eq!((capacity(&ids[0]), capacity(&ids[1])), (1, 0));
    assert!(core.dock_lines(landing).is_none() && core.dock_drive_lines(landing).is_empty());
    let hover = core.get_industry_building_placement_preview_internal(&ids[1], 200.0, 8.0).unwrap();
    assert!(hover.preview.valid, "{:?}", hover.preview.rejection);
    for warning in &hover.warnings {
        assert!(!["yard", "dock", "bay", "gate"].iter().any(|word| warning.contains(word)), "{warning}");
    }
    let bare = |core: &mut SimCore, id: &str, name: &str, pile: bool| {
        let mut manifest = core.allocator.registry.get(id).unwrap().manifest.clone();
        let bed = core.allocator.registry.get(&ids[1]).unwrap().manifest.building.clone().unwrap().pile_bed;
        manifest.asset_id = name.to_owned();
        let building = manifest.building.as_mut().unwrap();
        building.pile_bed = bed.filter(|_| pile);
        core.allocator.registry.register("test", manifest, String::new());
        core.place_industry_building_internal(&format!("test:{name}"), 200.0, 8.0).unwrap_err()
    };
    let refused = bare(&mut core, &ids[1], "no_pile", false);
    assert_eq!(refused, ExplicitServicePlacementRejection::LogLanding("a log landing needs a pile bed"));
    let refused = bare(&mut core, &ids[0], "farm_pile", true);
    assert!(matches!(refused, ExplicitServicePlacementRejection::LogLanding(_)));
}
