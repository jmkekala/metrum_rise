// SPDX-License-Identifier: GPL-3.0-or-later

//! Plotted placements over zoned land (`ZONE-11`, round RZ11a): an explicit building (a service
//! lot, a farm), a field (new or resized) and an extraction area (new or resized) take the zoned
//! land under their lot or polygon as a road does: the growable buildings on the lots it covers
//! are demolished, those lots removed and the covered cells' paint erased, with no undo record
//! (decision D-undo); the free paint around it is released and re-laid (`ZONE-14`, in `relay`);
//! plotted land (a field, an extraction area, a placed building's lot)
//! refuses each of them with nothing changed, a farm's or mine's own field, area and lot
//! excepted. An extraction area blocks cells and parcels as a field does (decision
//! D-extraction-blocks).

use super::*;
use crate::nodes::sim::core::tests::parking_fixtures::register_lot;
use crate::simulation::buildings::allocator::ExplicitServicePlacementRejection;

// The three explicit assets: the parking lot (a service building), a farm and a mine (industry
// buildings with a field and an extraction area), all on 2 x 2 cell lots.
struct Assets {
    lot: String,
    farm: String,
    mine: String,
}

// Coal under the whole street: a mine's area needs a deposit (`ECON-51`).
fn paint_coal(core: &mut SimCore) {
    assert!(core.paint_world_deposit_internal(
        crate::simulation::resources::DepositKind::Coal,
        Vector2::ZERO,
        600.0,
        100.0,
    ));
}

fn register_assets(core: &mut SimCore) -> Assets {
    use crate::assets::asset::{BuildingExtractorData, BuildingFieldData};
    let lot = register_lot(core);
    paint_coal(core);
    let farm = register_test_asset(&mut core.allocator, "zone11_farm", ZoneType::Industrial);
    let mut manifest = core.allocator.registry.get(&farm).unwrap().manifest.clone();
    let building = manifest.building.as_mut().unwrap();
    building.placement_mode = PlacementMode::Explicit;
    building.economy_profile = Some("grain_farm_basic".into());
    building.field = Some(BuildingFieldData {
        resource: "grain".into(),
        area_mode: "player_polygon".into(),
    });
    let mut mine = manifest.clone();
    mine.asset_id = "zone11_mine".to_owned();
    let building = mine.building.as_mut().unwrap();
    building.economy_profile = Some("coal_mine_basic".into());
    building.field = None;
    building.extractor = Some(BuildingExtractorData {
        resource: "coal".into(),
        area_mode: "player_polygon".into(),
    });
    core.allocator
        .registry
        .register("test", manifest, String::new());
    core.allocator
        .registry
        .register("test", mine, String::new());
    Assets {
        lot,
        farm,
        mine: "test:zone11_mine".to_owned(),
    }
}

// [`street`] on parcels (`street_with_parcel_houses`, `PARCEL-12` round p12-P1-7).
fn street_on_parcels() -> (SimCore, Vec<usize>, Assets) {
    let (mut core, houses) = street_with_parcel_houses();
    let assets = register_assets(&mut core);
    (core, houses, assets)
}

// An axis-aligned rectangle over x0..x1, z0..z1.
fn rectangle(x0: f32, x1: f32, z0: f32, z1: f32) -> Vec<Vector2> {
    vec![
        Vector2::new(x0, z0),
        Vector2::new(x1, z0),
        Vector2::new(x1, z1),
        Vector2::new(x0, z1),
    ]
}

// A polygon's bounds: (min x, max x, min z, max z).
fn bounds(points: &[Vector2]) -> (f32, f32, f32, f32) {
    points.iter().fold(
        (
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
        ),
        |(x0, x1, z0, z1), p| (x0.min(p.x), x1.max(p.x), z0.min(p.y), z1.max(p.y)),
    )
}

// The houses' lots' front line (world z, negative): the sidewalk's outer edge on their curb.
fn front(core: &SimCore, houses: &[usize]) -> f32 {
    houses
        .iter()
        .map(|&house| bounds(&core.allocator.building_sites[house].lot_footprint_world).3)
        .fold(f32::NEG_INFINITY, f32::max)
}

// [`refused_state`] on parcels: `parcel_land_state` in place of `land_state`, the fields and
// areas.
fn refused_state_on_parcels(core: &mut SimCore) -> (Vec<String>, String, String) {
    let (fields, areas) = work_areas(core);
    (parcel_land_state(core), fields, areas)
}

// The fields' and areas' polygons by owner, as text, beside `land_state`.
fn work_areas(core: &SimCore) -> (String, String) {
    let polygons = |sites: Vec<(usize, Vec<Vector2>)>| format!("{sites:?}");
    (
        polygons(
            core.agriculture
                .sites()
                .iter()
                .map(|site| (site.building_idx, site.polygon_world.clone()))
                .collect(),
        ),
        polygons(
            core.resource_extraction
                .sites()
                .iter()
                .map(|site| (site.building_idx, site.polygon_world.clone()))
                .collect(),
        ),
    )
}

// The plotted land the refusal test draws over, on the street's +z curb (no houses there): a
// placed building's lot, a farm field, a mine's extraction area.
#[derive(Clone, Copy, Debug)]
enum Plotted {
    Lot,
    Field,
    Area,
}

// Plotted land refuses every placement over it, each with its reason, and nothing is written:
// an explicit building over it (its preview too), a field and an extraction area of other
// owners over it.
#[test]
fn plotted_land_refuses_every_placement() {
    for plotted in [Plotted::Lot, Plotted::Field, Plotted::Area] {
        let (mut core, _, assets) = street_on_parcels();
        // The plotted owner at x 0, on the +z curb; its lot spans x -10 to 10.
        let owner = match plotted {
            Plotted::Lot => core.place_service_building_internal(&assets.lot, 0.0, 30.0),
            Plotted::Field => core.place_industry_building_internal(&assets.farm, 0.0, 8.0),
            Plotted::Area => core.place_industry_building_internal(&assets.mine, 0.0, 8.0),
        }
        .unwrap();
        let (_, _, lot_z0, lot_z1) =
            bounds(&core.allocator.building_sites[owner].lot_footprint_world);
        // A field or area along the frontage east of the lot, 4.2 ha.
        let polygon = rectangle(12.0, 40.0, lot_z0, lot_z0 + 1_500.0);
        match plotted {
            Plotted::Lot => {}
            Plotted::Field => {
                core.commit_field_polygon_internal(owner, polygon.clone())
                    .unwrap();
            }
            Plotted::Area => {
                core.commit_extractor_polygon_internal(owner, polygon.clone())
                    .unwrap();
            }
        }
        // The other farm and mine, east and west.
        let farm = core
            .place_industry_building_internal(&assets.farm, 70.0, 8.0)
            .unwrap();
        let mine = core
            .place_industry_building_internal(&assets.mine, -40.0, 8.0)
            .unwrap();
        let state = refused_state_on_parcels(&mut core);

        // An explicit building over the plotted land.
        let (x, expected) = match plotted {
            Plotted::Lot => (0.0, ExplicitServicePlacementRejection::SiteOverlap),
            Plotted::Field => (26.0, ExplicitServicePlacementRejection::FieldOverlap),
            Plotted::Area => (
                26.0,
                ExplicitServicePlacementRejection::ExtractionAreaOverlap,
            ),
        };
        assert_eq!(
            core.get_service_building_placement_preview_internal(&assets.lot, x, 30.0)
                .unwrap()
                .preview
                .rejection,
            Some(expected),
            "{plotted:?}"
        );
        assert_eq!(
            core.place_service_building_internal(&assets.lot, x, 30.0),
            Err(expected),
            "{plotted:?}"
        );
        assert_eq!(refused_state_on_parcels(&mut core), state, "{plotted:?}");

        // The other farm's field and the other mine's area over it, each from its own lot, in a
        // strip inside the lots' depth.
        let strip = |x0, x1| rectangle(x0, x1, lot_z0 + 1.0, lot_z1 - 1.0);
        let (field_reason, area_reason) = match plotted {
            Plotted::Lot => (
                "field overlaps a placed building's lot",
                "extraction area overlaps a placed building's lot",
            ),
            Plotted::Field => (
                "field overlaps another field",
                "extraction area overlaps a farm field",
            ),
            Plotted::Area => (
                "field overlaps a mine's extraction area",
                "extraction area overlaps another mine's extraction area",
            ),
        };
        let field = match plotted {
            Plotted::Lot => strip(5.0, 62.0),
            _ => strip(30.0, 62.0),
        };
        assert_eq!(
            core.validate_field_polygon_internal(farm, &field)
                .unwrap_err(),
            field_reason,
            "{plotted:?}"
        );
        assert_eq!(
            core.commit_field_polygon_internal(farm, field).unwrap_err(),
            field_reason,
            "{plotted:?}"
        );
        assert_eq!(
            core.commit_extractor_polygon_internal(mine, strip(-32.0, 20.0))
                .unwrap_err(),
            area_reason,
            "{plotted:?}"
        );
        assert_eq!(refused_state_on_parcels(&mut core), state, "{plotted:?}");
    }
}

// The owner rule: a field may cover its own farm's lot and its own old polygon, an area its own
// mine's lot and old area; the farm's and mine's own building footprints still refuse them.
#[test]
fn a_work_area_may_cover_its_owners_lot_and_old_polygon() {
    let (mut core, _, assets) = street_on_parcels();
    for (asset, x, field) in [(&assets.farm, -100.0, true), (&assets.mine, 100.0, false)] {
        // On the +z curb: the lot's back is its largest z.
        let owner = core
            .place_industry_building_internal(asset, x, 8.0)
            .unwrap();
        let site = &core.allocator.building_sites[owner];
        let lot = site.lot_footprint_world.to_vec();
        let (lot_x0, lot_x1, _, lot_back) = bounds(&lot);
        let (_, _, _, building_back) = bounds(&site.footprint_world);
        assert!(
            lot_back > building_back + 1.0,
            "the lot reaches behind the building: lot {lot_back}, building {building_back}"
        );
        // From inside the lot behind the building, 4.5 ha.
        let first = rectangle(lot_x0 - 40.0, lot_x1 + 40.0, building_back + 0.5, 450.0);
        assert!(PolygonFootprint::new(&first).overlaps(&PolygonFootprint::new(&lot)));
        let commit = |core: &mut SimCore, polygon| {
            if field {
                core.commit_field_polygon_internal(owner, polygon)
                    .map(|_| ())
            } else {
                core.commit_extractor_polygon_internal(owner, polygon)
                    .map(|_| ())
            }
        };
        commit(&mut core, first.clone()).expect("over its own lot");
        let wider = rectangle(lot_x0 - 45.0, lot_x1 + 45.0, building_back + 0.5, 500.0);
        commit(&mut core, wider).expect("over its own old polygon");
        let over_building = rectangle(lot_x0 - 40.0, lot_x1 + 40.0, building_back - 1.0, 450.0);
        let label = if field { "field" } else { "extraction area" };
        assert_eq!(
            commit(&mut core, over_building).unwrap_err(),
            format!("{label} overlaps a building site")
        );
    }
}

// `ECON-51` round PT-4c: a farm's field and a mine's extraction area hide the plants on them
// through the player's edits alike: gone at the commit, back where a redraw gives ground back
// and at the bulldoze, hidden again at its undo and after a save and load, with the patches'
// vegetation revision moved each time (what the renderer refreshes by). The painted plants
// themselves stay stored throughout.
#[test]
fn work_areas_hide_plants_and_give_them_back() {
    use crate::nodes::simulation_node::vegetation_api::{add_plant_at, plant_at, wild_trees_in};
    let (mut core, _, assets) = street_on_parcels();
    for (asset, x, field) in [(&assets.farm, -100.0, true), (&assets.mine, 100.0, false)] {
        let owner = core
            .place_industry_building_internal(asset, x, 8.0)
            .unwrap();
        let (_, _, _, back) = bounds(&core.allocator.building_sites[owner].lot_footprint_world);
        let area = |far: f32| rectangle(x - 65.0, x + 65.0, back + 1.0, far);
        let commit = |core: &mut SimCore, polygon| {
            if field {
                core.commit_field_polygon_internal(owner, polygon)
                    .map(|_| ())
            } else {
                core.commit_extractor_polygon_internal(owner, polygon)
                    .map(|_| ())
            }
        };
        // Near and far in the first area; the redraw leaves out the far one; the last never lies
        // in one.
        let plants = [back + 60.0, 430.0, 480.0].map(|z| Vector2::new(x, z));
        for plant in plants {
            assert!(add_plant_at(&mut core, plant, 0), "a plant at {plant}");
        }
        let edits = core.vegetation_edits.len();
        let drawn = |core: &SimCore| plants.map(|plant| plant_at(core, plant).is_some());
        let wild = |core: &SimCore| {
            wild_trees_in(core, Vector2::new(x - 65.0, back + 1.0), Vector2::new(x + 65.0, 390.0))
        };
        let revision = |core: &SimCore| -> u64 {
            (core.vegetation_edits.patch_generations())
                .map(|(_, generation)| generation)
                .sum()
        };
        let (wild_before, mut seen) = (wild(&core), revision(&core));
        let mut check = |core: &SimCore, want: [bool; 3], wild_trees: usize, step: &str| {
            assert_eq!(drawn(core), want, "{asset}: {step}");
            assert_eq!(wild(core), wild_trees, "{asset}: wild trees, {step}");
            assert_eq!(core.vegetation_edits.len(), edits, "{asset}: {step}");
            assert!(revision(core) > seen, "{asset}: no refresh, {step}");
            seen = revision(core);
        };
        assert_eq!(drawn(&core), [true; 3], "{asset}: before");
        assert!(wild_before > 0, "{asset}: no wild tree in the area");
        commit(&mut core, area(450.0)).unwrap();
        check(&core, [false, false, true], 0, "commit");
        commit(&mut core, area(400.0)).unwrap();
        check(&core, [false, true, true], 0, "redraw");
        assert!(core.bulldoze_building(owner));
        check(&core, [true; 3], wild_before, "bulldoze");
        assert!(core.undo_action_internal());
        check(&core, [false, true, true], 0, "undo");
        let path = temp_save_path(if field { "field_plants" } else { "area_plants" });
        core.save_game_internal(path.to_str().unwrap(), None)
            .unwrap();
        let mut loaded = test_core();
        loaded.allocator.registry = core.allocator.registry.clone();
        loaded.load_game_internal(path.to_str().unwrap()).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(drawn(&loaded), [false, true, true], "{asset}: load");
    }
}

// Decision D-extraction-blocks: no cell is generated and no parcel accepted inside an area; a
// painted cell standing under an area drawn before areas blocked zoning (an old save) keeps its
// paint, and the next edit of the area takes it. On parcels (`PARCEL-12` round p12-P1-7): the
// zoned free land under a new area is taken with it, so no free parcel stands inside it; a house
// on a built parcel under an old save's area keeps its parcel, and the next edit of the area
// takes them.
#[test]
fn an_extraction_area_blocks_cells_and_parcels() {
    use crate::nodes::sim::core::street_scene::{free_parcel_at, zone_side_at};
    use crate::simulation::buildings::allocator::LandKind;
    use crate::simulation::parcels::land_use::LandUse;
    let (mut core, houses, assets) = street_on_parcels();
    let mine = core
        .place_industry_building_internal(&assets.mine, 110.0, -8.0)
        .unwrap();
    let z = front(&core, &houses);
    let area = rectangle(70.0, 99.0, z - 40.0, z);
    let street = core.allocator.buildings[houses[0]].edge_idx;
    let inside = Vector2::new(85.0, z - 15.0);
    zone_side_at(&mut core, street, inside, 29.0, LandUse::ResidentialLow);
    assert!(
        free_parcel_at(&mut core, inside).is_some(),
        "zoned land before the area"
    );
    core.commit_extractor_polygon_internal(mine, area.clone())
        .unwrap();
    assert_eq!(
        free_parcel_at(&mut core, inside),
        None,
        "no free parcel inside the area"
    );

    // An old save's area over a house's built parcel, written straight into the index as a load
    // does.
    let house = houses
        .iter()
        .copied()
        .find(|&house| core.allocator.buildings[house].center_x > 30.0)
        .expect("a house east of x 30");
    let LandKind::Built(id) = core.allocator.buildings[house].parcel_id.kind() else {
        panic!("the house stands on a built parcel");
    };
    let (x0, x1, _, _) = bounds(&core.allocator.building_sites[house].lot_footprint_world);
    let legacy = rectangle(x0, x1, z - 40.0, z);
    let legacy_owner = core.allocator.buildings.len() + 7;
    core.allocator
        .extraction_clearance_mut()
        .set(legacy_owner, &legacy);
    core.adopt_book_and_seal_take();
    assert!(
        core.parcels.built().get(id).is_some(),
        "the house keeps its built parcel"
    );
    core.allocator
        .extraction_clearance_mut()
        .set(legacy_owner, &[]);
    // The mine's area resized over that parcel takes it, the house with it.
    let buildings = core.allocator.buildings.len();
    core.commit_extractor_polygon_internal(mine, rectangle(x0, 99.0, z - 40.0, z))
        .unwrap();
    core.adopt_book_and_seal_take();
    assert!(core.parcels.built().get(id).is_none(), "{id} is taken");
    assert!(
        core.allocator.buildings.len() < buildings,
        "the house is taken"
    );
    assert_references_consistent_on_parcels(&mut core, "the area's take");
}

// The Godot placement demolition test's fixture (`godot/tests/placement_demolition_test.gd`,
// PLAN-RZ 11.6 test 6): the street with the frozen test pack's houses (`TOOLS-57` TP2) on built
// parcels (`PARCEL-12` round DF), saved to `METRUM_PLACEMENT_DEMOLITION_FIXTURE`, and beside it,
// in `<save>.json`, the houses' front line, the bundled parking lot's pointer over houses with
// what its hover here takes (`lot_demolishes` buildings on `lot_parcels` built parcels), and the
// farm's and mine's pointers west and east of the houses (the game's farm and mine are posed
// there by the test itself).
#[test]
#[ignore = "writes the Godot placement demolition test's fixture"]
fn record_placement_demolition_fixture() {
    let path = std::env::var("METRUM_PLACEMENT_DEMOLITION_FIXTURE")
        .expect("METRUM_PLACEMENT_DEMOLITION_FIXTURE: path of the fixture save to write");
    let (mut core, houses) = street_with_frozen_parcel_houses();
    let lot = register_lot(&mut core);
    paint_coal(&mut core);
    let hover = core
        .get_service_building_placement_preview_internal(&lot, 0.0, -30.0)
        .unwrap();
    assert!(hover.preview.valid && !hover.take.built.is_empty());
    let front_z = front(&core, &houses);
    let house_x: Vec<f32> = houses
        .iter()
        .map(|&house| core.allocator.buildings[house].center_x)
        .collect();
    core.save_game_settled_at(&path, None, 0).unwrap();
    let spec = serde_json::json!({
        "lot_asset": lot,
        "lot_pointer": [0.0, -30.0],
        "lot_demolishes": hover.take.buildings.len(),
        "lot_parcels": hover.take.built.len(),
        "front_z": front_z,
        "house_x": house_x,
        "farm_pointer": [-110.0, -8.0],
        "mine_pointer": [110.0, -8.0],
    });
    std::fs::write(format!("{path}.json"), spec.to_string()).unwrap();
    eprintln!("PLACEMENT_DEMOLITION_FIXTURE {spec}");
}
