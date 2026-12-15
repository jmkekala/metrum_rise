// SPDX-License-Identifier: GPL-3.0-or-later

//! Field land reservations, atomic vertex edits and production-site lifecycle regressions.

use super::*;
use crate::assets::asset::BuildingFieldData;
use crate::simulation::buildings::allocator::ExplicitServicePlacementRejection;
use godot::prelude::Vector2;

mod undo_scaling;

fn rectangle(x: f32, z: f32, width: f32, depth: f32) -> Vec<Vector2> {
    vec![
        Vector2::new(x, z),
        Vector2::new(x + width, z),
        Vector2::new(x + width, z + depth),
        Vector2::new(x, z + depth),
    ]
}

// The parcel side of what a refused field undo must leave as it was (`PARCEL-12` round p12-P1-7,
// the twin of the cell tool's dependencies): round G1b's whole-building comparison (buildings,
// sites, entrances and the book's built parcels, taken land and free parcels), after the
// publication that brings the book up to the fixture's road.
fn parcel_land(core: &mut SimCore) -> String {
    use crate::simulation::buildings::allocator::parcel_slot_tests::left_behind;
    core.adopt_pending_cell_lots();
    core.finalize_network_render_products();
    format!("{:?}", left_behind(core))
}

// Zones the fixture's street (its one road) on the farm's side (+z) over `width` metres centred
// at `x` with `land_use` (a Street stroke, `street_scene::zone_side_at`) and returns the key of
// the free parcel holding `(x, 8)`: the parcel form of an authored parcel at `(x, 8)`
// (`PARCEL-12` round p12-P1-7).
fn zoned_at(
    core: &mut SimCore,
    x: f32,
    width: f32,
    land_use: crate::simulation::parcels::land_use::LandUse,
) -> u64 {
    use crate::nodes::sim::core::street_scene::{free_parcel_at, zone_side_at};
    let street = (0..core.region_graph.edge_count())
        .find(|&edge| !core.region_graph.edge(edge).deleted)
        .expect("the fixture's street");
    let point = Vector2::new(x, 8.0);
    zone_side_at(core, street, point, width, land_use);
    free_parcel_at(core, point).expect("a free parcel at the stroke")
}

/// Shared occupied-world fixture for field lifecycle and city accounting regressions.
pub(in crate::nodes::sim::core) fn farm_fixture() -> (SimCore, usize, Vec<Vector2>) {
    farm_fixture_with(|_| {})
}

/// [`farm_fixture`] with `prepare` run on the world before the farm is placed.
pub(in crate::nodes::sim::core) fn farm_fixture_with(
    prepare: impl FnOnce(&mut SimCore),
) -> (SimCore, usize, Vec<Vector2>) {
    let mut core = test_core();
    core.transit_network.add_road(
        &mut core.region_graph,
        vec![
            Vector3::new(-500.0, 0.0, 0.0),
            Vector3::new(500.0, 0.0, 0.0),
        ],
        1,
        1,
        EdgeClass::Standard,
        &mut core.zoning,
        &mut core.allocator,
    );
    core.transit_network
        .roadbed
        .compile_dirty(&core.region_graph);
    let id = register_test_asset(&mut core.allocator, "field_test", ZoneType::Industrial);
    let mut manifest = core.allocator.registry.get(&id).unwrap().manifest.clone();
    let building = manifest.building.as_mut().unwrap();
    building.placement_mode = PlacementMode::Explicit;
    building.economy_profile = Some("grain_farm_basic".into());
    building.field = Some(BuildingFieldData {
        resource: "grain".into(),
        area_mode: "player_polygon".into(),
    });
    core.allocator
        .registry
        .register("test", manifest, String::new());
    prepare(&mut core);
    let farm = core
        .place_industry_building_internal(&id, 0.0, 8.0)
        .unwrap();
    let site = &core.allocator.building_sites[farm];
    let back = site
        .footprint_world
        .iter()
        .map(|p| p.y)
        .fold(f32::NEG_INFINITY, f32::max);
    (core, farm, rectangle(-8.0, back + 1.0, 400.0, 500.0))
}

// `ROAD-109`: a farm and a mine stand on a side with a sidewalk, in the industry tool's preview and
// its commit, as a service building does (`explicit_placement_needs_a_sidewalk_on_its_side`).
#[test]
fn farms_and_mines_need_a_sidewalk_on_their_side() {
    use crate::assets::asset::BuildingExtractorData;
    use crate::simulation::buildings::allocator::ExplicitServicePlacementRejection;
    use crate::simulation::network::graph::SidewalkSides;
    use crate::simulation::network::road_types::RoadAttributes;
    let (mut core, farm, _) = farm_fixture();
    let road = core.allocator.buildings[farm].edge_idx;
    let farm_id = core.allocator.buildings[farm].asset_id.clone();
    let mut manifest = core.allocator.registry.get(&farm_id).unwrap().manifest.clone();
    manifest.asset_id = "mine_test".to_owned();
    let building = manifest.building.as_mut().unwrap();
    building.economy_profile = Some("coal_mine_basic".into());
    building.field = None;
    building.extractor = Some(BuildingExtractorData {
        resource: "coal".into(),
        area_mode: "player_polygon".into(),
    });
    core.allocator
        .registry
        .register("test", manifest, String::new());
    // The farm's side keeps its sidewalk; the left, -z on a road running +x, goes.
    let right = RoadAttributes::new(50, SidewalkSides::RIGHT, true);
    assert!(core.set_edge_cross_section_internal(road as i32, 1, 1, None, Default::default(), right));
    core.transit_network
        .roadbed
        .compile_dirty(&core.region_graph);
    for (asset, x) in [(farm_id.as_str(), 150.0), ("test:mine_test", -150.0)] {
        let preview = core.get_industry_building_placement_preview_internal(asset, x, -8.0);
        assert_eq!(
            preview.map_or_else(Some, |hover| hover.preview.rejection),
            Some(ExplicitServicePlacementRejection::NoSidewalk)
        );
        assert_eq!(
            core.place_industry_building_internal(asset, x, -8.0),
            Err(ExplicitServicePlacementRejection::NoSidewalk)
        );
        core.place_industry_building_internal(asset, x, 8.0)
            .expect("the sidewalk side builds");
    }
}

/// Adds one mixed-age family and assigns its adults to the farm.
pub(in crate::nodes::sim::core) fn add_farm_household(core: &mut SimCore, farm: usize) -> usize {
    use crate::simulation::economy::agents::{age_group_can_work, household_member_age_group};
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = crate::simulation::economy::definitions::load_runtime_economy_tuning().unwrap();
    let household = core.households.admit_immigrant_household(
        &catalog,
        &tuning,
        farm,
        4,
        crate::simulation::economy::agents::household_age_composition(
            farm,
            core.households.households.len(),
            4,
        ),
    );
    core.allocator.claim_vacancy(farm);
    for member in 0..4 {
        let age = household_member_age_group(farm, household, member, 4);
        let agent = core
            .agents
            .spawn_housed_agent_with_age_group(farm, 0.0, 8.0, age);
        core.agents.assign_household_id(agent, household);
        if age_group_can_work(age) {
            core.agents.assign_work_building(agent, farm, 0);
            core.allocator.buildings[farm].worker_count += 1;
        }
    }
    household
}

#[test]
fn field_resize_is_atomic_and_recalculates_capacity_without_new_startup_money() {
    let (mut core, farm, polygon) = farm_fixture();
    let center = Vector2::new(
        core.allocator.buildings[farm].center_x,
        core.allocator.buildings[farm].center_y,
    );
    core.commit_field_polygon_internal(farm, polygon.clone())
        .unwrap();
    let catalog = load_runtime_economy_catalog().unwrap();
    assert_eq!(
        core.allocator.worker_capacity_with_catalog(farm, &catalog),
        2
    );
    let budget = core.allocator.buildings[farm].operating_budget;
    let mut resized = polygon.clone();
    resized[2].x += 400.0;
    let result = core
        .resize_field_polygon_internal(farm, center, &polygon, resized.clone())
        .unwrap();
    assert_eq!(result.area_m2, 300_000.0);
    assert_eq!(
        core.allocator.worker_capacity_with_catalog(farm, &catalog),
        3
    );
    assert_eq!(core.allocator.buildings[farm].work_area_scale, 30.0);
    assert_eq!(core.allocator.buildings[farm].operating_budget, budget);
    let revision = core.agriculture.visual_revision();
    let mut crossed = resized.clone();
    crossed[1] = resized[3];
    assert!(
        core.resize_field_polygon_internal(farm, center, &resized, crossed)
            .is_err()
    );
    assert!(
        core.resize_field_polygon_internal(farm, center, &polygon, polygon.clone())
            .is_err()
    );
    assert!(
        core.resize_field_polygon_internal(farm, center + Vector2::ONE, &resized, polygon.clone())
            .is_err()
    );
    assert_eq!(core.agriculture.visual_revision(), revision);
    assert_eq!(
        core.agriculture
            .site_for_building(farm)
            .unwrap()
            .polygon_world,
        resized
    );
    assert_eq!(core.allocator.buildings[farm].work_area_scale, 30.0);
    let result = core
        .resize_field_polygon_internal(farm, center, &resized, polygon)
        .unwrap();
    assert_eq!(result.area_m2, 200_000.0);
    assert_eq!(
        core.allocator.worker_capacity_with_catalog(farm, &catalog),
        2
    );
}

#[test]
fn grain_field_minimum_rejects_preview_commit_and_shrink_without_spending() {
    let (mut core, farm, reference) = farm_fixture();
    let minimum = rectangle(reference[0].x, reference[0].y, 200.0, 200.0);
    let undersized = rectangle(reference[0].x, reference[0].y, 200.0, 199.5);
    let initial_cash = core.treasury.balance;
    let initial_budget = core.allocator.buildings[farm].operating_budget;
    let revision = core.agriculture.visual_revision();
    let error = core
        .validate_field_polygon_internal(farm, &undersized)
        .unwrap_err();
    assert!(error.contains("4.0 ha"), "{error}");
    assert!(core.industry_area_quote_internal(farm, 39_900.0).is_err());
    assert!(
        core.commit_field_polygon_internal(farm, undersized.clone())
            .is_err()
    );
    assert_eq!(core.treasury.balance, initial_cash);
    assert_eq!(
        core.allocator.buildings[farm].operating_budget,
        initial_budget
    );
    assert_eq!(core.agriculture.visual_revision(), revision);
    assert!(core.agriculture.site_for_building(farm).is_none());
    assert_eq!(
        core.validate_field_polygon_internal(farm, &minimum)
            .unwrap(),
        40_000.0
    );
    assert_eq!(
        core.industry_area_quote_internal(farm, 40_000.0).unwrap().0,
        80_000.0
    );
    core.commit_field_polygon_internal(farm, minimum.clone())
        .unwrap();
    let cash = core.treasury.balance;
    let budget = core.allocator.buildings[farm].operating_budget;
    let revision = core.agriculture.visual_revision();
    let center = Vector2::new(
        core.allocator.buildings[farm].center_x,
        core.allocator.buildings[farm].center_y,
    );
    assert!(
        core.resize_field_polygon_internal(farm, center, &minimum, undersized)
            .is_err()
    );
    assert_eq!(core.treasury.balance, cash);
    assert_eq!(core.allocator.buildings[farm].operating_budget, budget);
    assert_eq!(core.agriculture.visual_revision(), revision);
    assert_eq!(
        core.agriculture
            .site_for_building(farm)
            .unwrap()
            .polygon_world,
        minimum
    );
    assert_eq!(core.allocator.buildings[farm].work_area_scale, 4.0);
}

#[test]
fn field_attachment_uses_the_authored_rotated_farm_lot() {
    let (mut core, farm, _) = farm_fixture();
    let asset = core.allocator.buildings[farm].asset_id.clone();
    let mut manifest = core
        .allocator
        .registry
        .get(&asset)
        .unwrap()
        .manifest
        .clone();
    manifest.building.as_mut().unwrap().frontage_forward = Some([1.0, 0.0, 0.0]);
    core.allocator
        .registry
        .register("test", manifest, String::new());
    core.allocator.buildings[farm].width_cells = 2;
    core.allocator.buildings[farm].depth_cells = 12;
    core.allocator
        .rebuild_building_site_clients(core.zoning.config.zone_cell_m);
    core.allocator.rebuild_zone_index();
    let site = &core.allocator.building_sites[farm];
    let max_x = site
        .lot_footprint_world
        .iter()
        .map(|p| p.x)
        .fold(f32::NEG_INFINITY, f32::max);
    let max_z = site
        .lot_footprint_world
        .iter()
        .map(|p| p.y)
        .fold(f32::NEG_INFINITY, f32::max);
    // The displayed lot extends along X; the former road-aligned reconstruction extended along Z.
    let polygon = rectangle(max_x - 9.0, max_z + 1.0, 200.0, 200.0);
    core.commit_field_polygon_internal(farm, polygon).unwrap();
}

#[test]
fn fields_reject_roads_building_sites_and_other_fields() {
    let (mut core, farm, polygon) = farm_fixture();
    // A connected, concave field can extend alongside the farm, but cannot cross the street.
    let road_overlap = vec![
        polygon[0],
        Vector2::new(30.0, polygon[0].y),
        Vector2::new(30.0, -20.0),
        Vector2::new(100.0, -20.0),
        Vector2::new(100.0, 80.0),
        Vector2::new(-8.0, 80.0),
    ];
    assert!(
        core.validate_field_polygon_internal(farm, &road_overlap)
            .unwrap_err()
            .contains("road")
    );
    let building_overlap = rectangle(-20.0, 8.0, 60.0, 60.0);
    assert!(
        core.validate_field_polygon_internal(farm, &building_overlap)
            .unwrap_err()
            .contains("building site")
    );
    // On parcels (`PARCEL-12` round p12-P1-7): a Street stroke's free parcel in place of the
    // authored parcel.
    let parcel = zoned_at(
        &mut core,
        120.0,
        20.0,
        crate::simulation::parcels::land_use::LandUse::ResidentialLow,
    );
    // Zoned land: the field's commit takes it (`ZONE-11`).
    assert!(core.validate_field_polygon_internal(farm, &polygon).is_ok());
    erase_test_free_parcel(&mut core, LandId::free(parcel));
    core.allocator
        .field_clearance_mut()
        .set(100, &rectangle(100.0, 100.0, 20.0, 20.0));
    assert!(
        core.validate_field_polygon_internal(farm, &polygon)
            .unwrap_err()
            .contains("another field")
    );
    core.allocator.field_clearance_mut().clear();
    core.commit_field_polygon_internal(farm, polygon.clone())
        .unwrap();
    // Save/load reconstruction restores the same placement reservation from authoritative sites.
    let restored = AgricultureSystem::from_sites(core.agriculture.sites().to_vec());
    core.allocator.field_clearance_mut().clear();
    restored.apply_work_area_scales(&mut core.allocator);
    assert!(
        core.allocator
            .field_clearance
            .overlaps_polygon(&rectangle(100.0, 100.0, 10.0, 10.0))
    );
    assert!(core.validate_field_polygon_internal(farm, &polygon).is_ok());
}

#[test]
fn buildings_and_zoning_reject_a_reserved_field_even_after_cached_preview() {
    let (mut core, _, _) = farm_fixture();
    let asset = "test:field_test";
    assert!(
        core.get_industry_building_placement_preview_internal(asset, 120.0, 8.0)
            .unwrap()
            .preview
            .valid
    );
    core.allocator
        .field_clearance_mut()
        .set(100, &rectangle(100.0, 7.0, 60.0, 80.0));
    let preview = core
        .get_industry_building_placement_preview_internal(asset, 120.0, 8.0)
        .unwrap()
        .preview;
    assert!(!preview.valid);
    assert_eq!(
        preview.rejection,
        Some(ExplicitServicePlacementRejection::FieldOverlap)
    );
    assert_eq!(
        core.place_industry_building_internal(asset, 120.0, 8.0),
        Err(ExplicitServicePlacementRejection::FieldOverlap)
    );
    // Zoning's half (an authored parcel's feasibility refused by the field) went with the old
    // parcel store (`PARCEL-12` round p12-P1-7); on parcels a field is taken land, no free
    // parcel inside it (`explicit_sites_fields_and_extraction_areas_are_taken_land`).
}

// Painted cells with no derived lot are zoned land: an explicit building over them and a field
// over them take their paint instead of refusing (`ZONE-11`), and release the free paint of the
// land they regenerate, which re-lays around them (`ZONE-14`, D-placements (a)): the cells behind
// the lot lose their road column and their paint, the cells beside it keep theirs, and the field
// takes the paint of the cells beside the lot that it covers.
#[test]
fn field_and_explicit_site_take_cell_paint_without_a_derived_lot() {
    use crate::simulation::agriculture::PolygonFootprint;
    use crate::simulation::zoning::cells::{CellBounds, CellSelectionShape};
    use glam::DVec2;
    let (mut core, farm, polygon) = farm_fixture();
    let asset = "test:field_test";
    assert!(core.validate_field_polygon_internal(farm, &polygon).is_ok());
    assert!(
        core.get_industry_building_placement_preview_internal(asset, 120.0, 8.0)
            .unwrap()
            .preview
            .valid
    );
    core.zoning.generate_cells(
        &core.region_graph,
        CellBounds {
            min: DVec2::splat(-600.0),
            max: DVec2::splat(600.0),
        },
        |_| false,
    );
    // Four rows of the north curb from x 60 to 180, around the new farm's lot at x 120.
    let path = [DVec2::new(60.0, 12.0), DVec2::new(180.0, 42.0)];
    let selection = core.zoning.cells.select(CellSelectionShape::Marquee, &path);
    assert!(!selection.cells.is_empty());
    core.zoning.paint_cells(&selection, 1, |_| false).unwrap();
    assert!(core.zoning.parcels().is_empty());
    assert!(core.validate_field_polygon_internal(farm, &polygon).is_ok());
    assert!(
        core.get_industry_building_placement_preview_internal(asset, 120.0, 8.0)
            .unwrap()
            .preview
            .valid
    );
    let painted = |core: &SimCore| {
        selection
            .cells
            .iter()
            .copied()
            .filter(|&key| core.zoning.cells.profile(key).is_some_and(|p| p != 0))
            .collect::<Vec<_>>()
    };
    let count = core.allocator.buildings.len();
    let placed = core
        .place_industry_building_internal(asset, 120.0, 8.0)
        .unwrap();
    assert_eq!(core.allocator.buildings.len(), count + 1);
    let lot = PolygonFootprint::new(&core.allocator.building_sites[placed].lot_footprint_world);
    let under = |core: &SimCore, key, footprint: &PolygonFootprint| {
        footprint.overlaps(&PolygonFootprint::new(&cell_corners(core, key)))
    };
    let left = painted(&core);
    assert!(left.len() < selection.cells.len(), "the lot took paint");
    assert!(left.iter().all(|&key| !under(&core, key, &lot)));
    // Every other cell of the selection either stands with its paint, re-laid in place, or lost
    // its road column behind the lot and stands no more; some did.
    let gone: Vec<_> = selection
        .cells
        .iter()
        .copied()
        .filter(|&key| !under(&core, key, &lot) && !left.contains(&key))
        .collect();
    assert!(!gone.is_empty(), "the cells behind the lot lose their column");
    assert!(
        gone.iter()
            .all(|&key| core.zoning.cells.profile(key).is_none()),
        "no cell over the released land stands unpainted: {gone:?}"
    );
    // The field behind the farms' lots (the new farm's lot refuses it as plotted land) takes
    // the paint of the cells beside the lot it covers; the cells in front of it keep theirs.
    let back = core.allocator.building_sites[placed]
        .lot_footprint_world
        .iter()
        .map(|p| p.y)
        .fold(f32::NEG_INFINITY, f32::max);
    let polygon = rectangle(polygon[0].x, back, 400.0, 500.0);
    let field = PolygonFootprint::new(&polygon);
    let (taken, kept): (Vec<_>, Vec<_>) = left.iter().partition(|&&key| under(&core, key, &field));
    assert!(!taken.is_empty() && !kept.is_empty(), "{taken:?} {kept:?}");
    core.commit_field_polygon_internal(farm, polygon).unwrap();
    let after = painted(&core);
    assert!(
        after.iter().all(|&key| !under(&core, key, &field)),
        "the field took the paint under it"
    );
    assert_eq!(after, kept, "the cells in front of the field keep their paint");
}

// `ZONE-14`, D-placements (a): a field's release reaches the region its polygon's marks
// regenerate, not only the covered cells' halos. A field reaching from behind its farm to the
// road takes two painted cells at x 150-170 and covers the unpainted front rows at x 300-392,
// cutting the painted rear rows there off the road, beyond those cells' halos: the rear cells are
// released and, with no road column left, gone. Without the two cells the field takes no zoned
// land and releases nothing: the rear cells keep their paint.
#[test]
fn a_fields_release_follows_its_marks() {
    use crate::simulation::agriculture::PolygonFootprint;
    use crate::simulation::zoning::cells::{CellBounds, CellSelectionShape};
    use glam::DVec2;
    for takes_paint in [true, false] {
        let (mut core, farm, behind) = farm_fixture();
        core.zoning.generate_cells(
            &core.region_graph,
            CellBounds {
                min: DVec2::splat(-600.0),
                max: DVec2::splat(600.0),
            },
            |_| false,
        );
        let mut paint = |corners: [DVec2; 2]| {
            let selection = core.zoning.cells.select(CellSelectionShape::Marquee, &corners);
            assert!(!selection.cells.is_empty());
            core.zoning.paint_cells(&selection, 1, |_| false).unwrap();
            selection.cells
        };
        let front = if takes_paint {
            paint([DVec2::new(155.0, 11.0), DVec2::new(165.0, 21.0)])
        } else {
            Vec::new()
        };
        let rear = paint([DVec2::new(305.0, 41.0), DVec2::new(390.0, 61.0)]);
        // From behind the farm (a field lies within 10 m of its farm) east, then down to the
        // road.
        let polygon = vec![
            behind[0],
            Vector2::new(150.0, behind[0].y),
            Vector2::new(150.0, 6.0),
            Vector2::new(392.0, 6.0),
            Vector2::new(392.0, 36.0),
            Vector2::new(300.0, 36.0),
            Vector2::new(300.0, 300.0),
            Vector2::new(behind[0].x, 300.0),
        ];
        let field = PolygonFootprint::new(&polygon);
        let under =
            |key| field.overlaps(&PolygonFootprint::new(&cell_corners(&core, key)));
        assert!(front.iter().any(|&key| under(key)) == takes_paint, "the field takes paint");
        assert!(rear.iter().all(|&key| !under(key)), "the rear rows lie beside the field");
        core.commit_field_polygon_internal(farm, polygon.clone())
            .unwrap();
        let standing: Vec<_> = rear
            .iter()
            .copied()
            .filter(|&key| core.zoning.cells.profile(key).is_some_and(|p| p != 0))
            .collect();
        if takes_paint {
            assert_eq!(standing, Vec::new(), "the cut-off rear cells are gone");
        } else {
            assert_eq!(standing, rear, "a field over unpainted land releases nothing");
        }
    }
}

// A cell's corners in world XZ, narrowed to f32 for the field footprint tests.
fn cell_corners(
    core: &SimCore,
    key: crate::simulation::zoning::cells::CellKey,
) -> [Vector2; 4] {
    let frame = core.zoning.cells.frame(key.grid).unwrap();
    frame
        .corners(key.x, key.y)
        .map(|p| Vector2::new(p.x as f32, p.y as f32))
}

#[test]
fn demolition_undo_preserves_a_newer_resize_of_the_swap_moved_field() {
    let (mut core, first, polygon) = farm_fixture();
    let moved_farm = core
        .place_industry_building_internal("test:field_test", 120.0, 8.0)
        .unwrap();
    let polygon: Vec<_> = polygon
        .into_iter()
        .map(|p| p + Vector2::new(120.0, 0.0))
        .collect();
    core.commit_field_polygon_internal(moved_farm, polygon.clone())
        .unwrap();
    assert!(core.push_building_removal_undo(first));
    assert!(core.allocator.remove_building_for_bulldoze(
        first,
        &mut core.zoning,
        &mut core.agents,
        &mut core.households,
        &mut core.logistics,
        &mut core.treasury.balance,
    ));
    core.publish_pending_building_site_changes();
    core.seal_building_removal_undo(0.0);
    let smaller = rectangle(polygon[0].x, polygon[0].y, 80.0, 500.0);
    let center = Vector2::new(
        core.allocator.buildings[first].center_x,
        core.allocator.buildings[first].center_y,
    );
    core.resize_field_polygon_internal(first, center, &polygon, smaller.clone())
        .unwrap();
    let land = parcel_land(&mut core);
    assert!(!core.undo_action_internal());
    assert_eq!(core.allocator.buildings.len(), 1);
    assert_eq!(
        core.agriculture
            .site_for_building(first)
            .unwrap()
            .polygon_world,
        smaller
    );
    assert_eq!(parcel_land(&mut core), land);
}

#[test]
fn demolition_undo_rechecks_another_fields_later_expansion() {
    let (mut core, farm, polygon) = farm_fixture();
    let neighbor = core
        .place_industry_building_internal("test:field_test", 480.0, 8.0)
        .unwrap();
    let moved = core
        .place_industry_building_internal("test:field_test", -400.0, 8.0)
        .unwrap();
    assert_ne!(neighbor, moved);
    core.commit_field_polygon_internal(farm, polygon.clone())
        .unwrap();
    let original_neighbor = rectangle(432.0, polygon[0].y, 80.0, 500.0);
    core.commit_field_polygon_internal(neighbor, original_neighbor.clone())
        .unwrap();
    assert!(core.push_building_removal_undo(farm));
    assert!(core.allocator.remove_building_for_bulldoze(
        farm,
        &mut core.zoning,
        &mut core.agents,
        &mut core.households,
        &mut core.logistics,
        &mut core.treasury.balance,
    ));
    core.publish_pending_building_site_changes();
    core.seal_building_removal_undo(0.0);
    let expanded = rectangle(380.0, polygon[0].y, 132.0, 500.0);
    let center = Vector2::new(
        core.allocator.buildings[neighbor].center_x,
        core.allocator.buildings[neighbor].center_y,
    );
    core.resize_field_polygon_internal(neighbor, center, &original_neighbor, expanded.clone())
        .unwrap();
    let land = parcel_land(&mut core);
    assert!(
        !core.undo_action_internal(),
        "field restoration must recheck changed owners outside the undo's swap pair"
    );
    assert_eq!(core.allocator.buildings.len(), 2);
    assert_eq!(parcel_land(&mut core), land);
    assert!(core.agriculture.site_for_building(farm).is_none());
    assert_eq!(
        core.agriculture
            .site_for_building(neighbor)
            .unwrap()
            .polygon_world,
        expanded
    );
    core.resize_field_polygon_internal(neighbor, center, &expanded, original_neighbor)
        .unwrap();
    assert!(core.undo_action_internal());
    assert_eq!(
        core.agriculture
            .site_for_building(farm)
            .unwrap()
            .polygon_world,
        polygon
    );
}

// A removal keeps a clean entrance cache in step with its swap-remove, as a rebuild leaves it
// (`SIM-02-K`), so the removal queue no longer derives every entrance again.
#[test]
fn building_removal_keeps_a_clean_entrance_cache_equal_to_a_rebuild() {
    let (mut core, first, _) = farm_fixture();
    for x in [120.0, 240.0] {
        core.place_industry_building_internal("test:field_test", x, 8.0)
            .unwrap();
    }
    let graph = &core.region_graph;
    core.allocator
        .rebuild_entrance_cache(graph, &core.transit_network.lane_system);
    let revision = core.allocator.entrance_ref_revision();
    assert!(core.allocator.remove_building_for_bulldoze(
        first,
        &mut core.zoning,
        &mut core.agents,
        &mut core.households,
        &mut core.logistics,
        &mut core.treasury.balance
    ));
    assert!(!core.allocator.entrances_dirty);
    assert_ne!(core.allocator.entrance_ref_revision(), revision);
    let kept = core.allocator.entrances.clone();
    assert_eq!(kept.len(), core.allocator.buildings.len());
    core.allocator
        .rebuild_entrance_cache(&core.region_graph, &core.transit_network.lane_system);
    assert_eq!(kept, core.allocator.entrances);
}

#[test]
fn ordinary_building_removal_remaps_saved_field_owner_and_reservation() {
    let (mut core, first, polygon) = farm_fixture();
    let farm = core
        .place_industry_building_internal("test:field_test", 120.0, 8.0)
        .unwrap();
    let polygon: Vec<_> = polygon
        .into_iter()
        .map(|p| p + Vector2::new(120.0, 0.0))
        .collect();
    core.commit_field_polygon_internal(farm, polygon.clone())
        .unwrap();
    let household = add_farm_household(&mut core, farm);
    assert!(core.allocator.remove_building_for_bulldoze(
        first,
        &mut core.zoning,
        &mut core.agents,
        &mut core.households,
        &mut core.logistics,
        &mut core.treasury.balance
    ));
    core.publish_pending_building_site_changes();
    assert_eq!(
        core.households.households[household].home_building_id,
        first
    );
    assert!(core.agents.home_building.iter().all(|&home| home == first));
    assert_eq!(core.agents.work_building[0], first);
    assert!(core.agriculture.site_for_building(farm).is_none());
    assert_eq!(
        core.agriculture
            .site_for_building(first)
            .unwrap()
            .polygon_world,
        polygon
    );
    assert!(
        core.validate_field_polygon_internal(first, &polygon)
            .is_ok()
    );
    assert!(core.allocator.remove_building_for_bulldoze(
        first,
        &mut core.zoning,
        &mut core.agents,
        &mut core.households,
        &mut core.logistics,
        &mut core.treasury.balance
    ));
    core.publish_pending_building_site_changes();
    assert!(core.agriculture.sites().is_empty());
    assert!(core.allocator.field_clearance.is_empty());
    assert_eq!(
        core.households.households[household].home_building_id,
        usize::MAX
    );
    assert!(core.agents.household_id.iter().all(|&id| id == household));
    assert_eq!(core.households.households[household].member_count, 4);
    assert!(
        core.agents
            .home_building
            .iter()
            .all(|&home| home == usize::MAX)
    );
}

#[test]
fn saved_fields_rebuild_clearance_after_sqlite_load() {
    let (mut core, farm, polygon) = farm_fixture();
    core.commit_field_polygon_internal(farm, polygon.clone())
        .unwrap();
    let household = add_farm_household(&mut core, farm);
    let path = temp_save_path("field_clearance");
    core.save_game_internal(path.to_str().unwrap(), None)
        .unwrap();
    let mut loaded = test_core();
    loaded.allocator.registry = core.allocator.registry.clone();
    loaded.load_game_internal(path.to_str().unwrap()).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(
        loaded.households.households[household].home_building_id,
        farm
    );
    assert_eq!(loaded.households.households[household].member_count, 4);
    assert_eq!(loaded.allocator.household_capacity(farm), 1);
    assert_eq!(loaded.allocator.buildings[farm].occupancy, 1);
    assert!(loaded.agents.home_building.iter().all(|&home| home == farm));
    assert_eq!(loaded.agents.work_building[0], farm);
    assert_eq!(
        loaded
            .agriculture
            .site_for_building(farm)
            .unwrap()
            .polygon_world,
        polygon
    );
    assert!(
        loaded
            .allocator
            .field_clearance
            .overlaps_polygon(&rectangle(100.0, 100.0, 10.0, 10.0))
    );
    assert_eq!(
        loaded
            .allocator
            .worker_capacity_with_catalog(farm, loaded.demand.runtime_catalog()),
        2
    );
}

#[test]
fn demolition_undo_restores_field_land_and_area() {
    let (mut core, farm, polygon) = farm_fixture();
    core.commit_field_polygon_internal(farm, polygon.clone())
        .unwrap();
    let household = add_farm_household(&mut core, farm);
    assert!(core.push_building_removal_undo(farm));
    assert!(core.allocator.remove_building_for_bulldoze(
        farm,
        &mut core.zoning,
        &mut core.agents,
        &mut core.households,
        &mut core.logistics,
        &mut core.treasury.balance
    ));
    core.publish_pending_building_site_changes();
    core.seal_building_removal_undo(0.0);
    assert!(core.agriculture.sites().is_empty());
    assert!(core.allocator.field_clearance.is_empty());
    assert!(core.undo_action_internal());
    assert_eq!(core.households.households[household].home_building_id, farm);
    assert_eq!(core.allocator.buildings[farm].occupancy, 1);
    assert!(core.agents.home_building.iter().all(|&home| home == farm));
    assert_eq!(core.agents.work_building[0], farm);
    assert_eq!(
        core.agriculture
            .site_for_building(farm)
            .unwrap()
            .polygon_world,
        polygon
    );
    assert!(
        core.allocator
            .field_clearance
            .overlaps_polygon(&rectangle(100.0, 100.0, 10.0, 10.0))
    );
    assert_eq!(core.allocator.buildings[farm].work_area_scale, 20.0);
}
