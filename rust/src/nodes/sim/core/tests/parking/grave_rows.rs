// SPDX-License-Identifier: GPL-3.0-or-later

//! The grave rows of a placed cemetery (`PARCEL-98`) in the lot layer's store: planned as the
//! asset editor plans them, published only as many as are shown; and what may be placed as one.

use super::*;
use crate::assets::asset::grave_row::tests::row_toml;
use crate::assets::asset::shown_rows;
use crate::assets::authoring::graves::document_graves;
use crate::nodes::sim::asset_export::manifest_document;
use crate::nodes::sim::core::lot_fences::{FENCE_STRIDE, grave_rows};
use crate::nodes::simulation_node::vegetation_api::{publish_yards, yard_preview};
use crate::simulation::buildings::allocator::yard::YardKey;

// A chapel at the street end of a 60 x 50 m lot, the churchyard's bed of 78 rows behind it and
// trees planted across the bed's edge.
const CHURCHYARD: &str = r#"asset_id = "building.civic.churchyard"
display_name = "Churchyard"

[building]
placement_mode = "explicit"
service_class = "parking"
lot_width_cells = 6
lot_depth_cells = 5
frontage_forward = [0, 0, 1]
worker_capacity = 0
household_capacity = 0
window_brightness = 0

[[building.grave_beds]]
min = [-19.5, -24.9]
max = [19.5, 16.6]
lines = "x"
rows = ["prop.grave.hautarivi_1", "prop.grave.hautarivi_2", "prop.grave.hautarivi_3"]
service_way_m = 3

[[building.yard_planting]]
plants = "trees"
vertices = [[5, -24], [29, -24], [29, 16], [5, 16]]

[[mesh_parts]]
name = "chapel"
position = [0, 0, 20]
scale = 1
[[mesh_parts.lods]]
file = "chapel.glb"
distance_min_m = 0

[[anchors]]
type = "entrance"
name = "main"
position = [0, 0, 22.1]
forward = [0, 0, 1]
"#;

fn manifest() -> AssetManifest {
    let mut manifest: AssetManifest = CHURCHYARD.parse().unwrap();
    manifest.mesh_parts[0].imported_bounds = Some([[-4.0, 0.0, -2.0], [4.0, 5.0, 2.0]]);
    manifest
}

// The churchyard placed at the road, its yard published: the core, its index and its yard's key.
fn placed() -> (SimCore, usize, YardKey) {
    let mut core = core();
    let registry = &mut core.allocator.registry;
    for n in 1..=3 {
        registry.register("graves", row_toml(n).parse().unwrap(), String::new());
    }
    registry.register("graves", manifest(), String::new());
    let index = core
        .place_service_building_internal("graves:building.civic.churchyard", 0.0, -35.0)
        .unwrap();
    publish(&mut core);
    let key = core.allocator.yard_key(index).unwrap();
    (core, index, key)
}

fn publish(core: &mut SimCore) {
    core.publish_pending_building_site_changes();
    core.prepare_site_queries();
    publish_yards(core);
    core.build_lot_fences();
}

// The published rows, every chunk's, and the store's revision.
fn rows(core: &SimCore) -> (Vec<f32>, u64) {
    let published = core.lot_fences.publication();
    (published.chunks.values().flat_map(|chunk| chunk.rows()).collect(), published.revision)
}

fn bits(rows: &[f32]) -> Vec<u32> {
    rows.iter().map(|v| v.to_bits()).collect()
}

/// The bars of the layout: the churchyard holds 390 graves; none of its 78 rows is published
/// until some are shown; shown whole, they are the editor's rows of the same asset, bit for bit.
#[test]
fn the_game_lays_the_editors_rows() {
    let (mut core, _, key) = placed();
    let id = "graves:building.civic.churchyard";
    assert_eq!(core.allocator.registry.graves(id), 390);
    assert_eq!(core.allocator.registry.graves("graves:prop.grave.hautarivi_1"), 0);
    let plot = core.lot_fences.graves[&key.0].clone();
    assert_eq!((plot.plan.rows.len(), plot.shown), (78, 0));
    assert_eq!(rows(&core), (Vec::new(), 0));

    let assets = std::env::temp_dir().join(format!("metrum-grave-rows-{}", std::process::id()));
    for n in 1..=3 {
        let dir = assets.join(format!("prop.grave.hautarivi_{n}"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("asset.toml"), row_toml(n)).unwrap();
    }
    let document = manifest_document("graves", &manifest());
    let editor = document_graves(&document, &assets).unwrap();
    std::fs::remove_dir_all(&assets).unwrap();
    assert_eq!((editor.graves, editor.issues.len()), (390, 0));
    assert_eq!(editor.plan.rows, plot.plan.rows);

    assert!(core.lot_fences.set_graves_shown(key, shown_rows(390, 0, 78)));
    core.build_lot_fences();
    let ground = core.allocator.buildings[0].support_height_m;
    let mut expected = Vec::new();
    grave_rows(&editor.plan, plot.pose, 78, |_| ground, &mut expected);
    assert_eq!(expected.len(), 78 * FENCE_STRIDE);
    assert_eq!(bits(&rows(&core).0), bits(&expected));
}

/// The bar of a change: it replaces that building's rows only and moves one chunk by one
/// revision; the same count again, and a count past the plan twice, publish nothing.
#[test]
fn a_change_of_shown_replaces_that_buildings_rows_only() {
    let (mut core, _, key) = placed();
    let other = core
        .place_service_building_internal("graves:building.civic.churchyard", 80.0, -35.0)
        .unwrap();
    publish(&mut core);
    let other = core.allocator.yard_key(other).unwrap();
    for (key, shown) in [(key, 2), (other, 5)] {
        assert!(core.lot_fences.set_graves_shown(key, shown));
    }
    core.build_lot_fences();
    let (before, revision) = rows(&core);
    assert_eq!(before.len(), 7 * FENCE_STRIDE);
    assert!(!core.lot_fences.set_graves_shown(key, 2));
    assert!(!core.lot_fences.has_dirty(), "a day without a change marks nothing");
    core.build_lot_fences();
    assert_eq!(rows(&core).1, revision);

    let held = core.lot_fences.publication();
    assert!(core.lot_fences.set_graves_shown(key, 3));
    core.build_lot_fences();
    let now = core.lot_fences.publication();
    assert_eq!(now.revision, revision + 1);
    let moved: Vec<_> = (now.chunks.iter())
        .filter(|(at, chunk)| held.chunks.get(at).is_none_or(|was| was.version != chunk.version))
        .collect();
    assert_eq!(moved.len(), 1);
    // the other churchyard's list is the very one published before
    let lists = |p: &crate::simulation::buildings::lot_rows::RowsPublication| {
        (p.chunks.values().flat_map(|c| c.buildings.iter().cloned())).collect::<Vec<_>>()
    };
    let same = (lists(&now).iter())
        .filter(|list| lists(&held).iter().any(|was| std::sync::Arc::ptr_eq(was, list)))
        .count();
    assert_eq!((lists(&now).len(), same), (2, 1));
    // the rows shown before stay as they were, one more after them
    let of = |rows: &[f32], n: usize| {
        lists(&now).iter().any(|list| list.len() == n * FENCE_STRIDE && list.starts_with(rows))
    };
    let first = lists(&held).iter().find(|l| l.len() == 2 * FENCE_STRIDE).unwrap().to_vec();
    assert!(of(&first, 3));
    assert!(core.lot_fences.set_graves_shown(key, 400));
    assert!(!core.lot_fences.set_graves_shown(key, 78), "clipped to the plan");
    // ground changed under one's beds marks that one alone, and none when no row is shown
    core.build_lot_fences();
    core.mark_lot_fence_ground([-200.0, 100.0, -190.0, 110.0]);
    assert!(!core.lot_fences.has_dirty());
    let b = core.lot_fences.graves[&key.0].bounds;
    core.mark_lot_fence_ground([b[0], b[1], b[0] + 1.0, b[1] + 1.0]);
    assert!(core.lot_fences.has_dirty());
    core.build_lot_fences();
    assert!(core.lot_fences.set_graves_shown(key, 0));
    core.build_lot_fences();
    core.mark_lot_fence_ground([b[0], b[1], b[0] + 1.0, b[1] + 1.0]);
    assert!(!core.lot_fences.has_dirty());
}

/// The rows live with their building: a removal takes them and its undo plans them again, a load
/// plans them again, an asset reload keeps the count shown, and an asset that lost its beds
/// drops them.
#[test]
fn the_rows_go_and_come_with_their_building() {
    let (mut core, index, key) = placed();
    core.lot_fences.set_graves_shown(key, 4);
    core.build_lot_fences();
    let plan = core.lot_fences.graves[&key.0].plan.rows.clone();
    let reload = |core: &mut SimCore, beds: bool| {
        let registry = &core.allocator.registry;
        let entries: Vec<_> = (registry.qualified_ids())
            .map(|id| {
                let entry = registry.get(id).unwrap();
                let mut manifest = entry.manifest.clone();
                if let Some(building) = manifest.building.as_mut().filter(|_| !beds) {
                    building.grave_beds.clear();
                }
                (entry.pack_id.clone(), manifest, entry.asset_dir.clone())
            })
            .collect();
        core.replace_asset_registry(entries);
        publish(core);
    };
    reload(&mut core, true);
    assert_eq!(core.lot_fences.graves[&key.0].shown, 4);
    assert_eq!(rows(&core).0.len(), 4 * FENCE_STRIDE);

    assert!(core.bulldoze_building(index));
    publish(&mut core);
    assert!(core.lot_fences.graves.is_empty() && core.lot_fences.clearance.is_empty());
    assert!(rows(&core).0.is_empty());
    assert!(core.undo_action_internal());
    publish(&mut core);
    assert_eq!(core.lot_fences.graves.len(), 1);

    let path = temp_save_path("graves");
    core.save_game_settled_at(path.to_str().unwrap(), None, 0).unwrap();
    core.load_game_internal(path.to_str().unwrap()).unwrap();
    std::fs::remove_file(path).unwrap();
    publish(&mut core);
    let loaded = core.lot_fences.graves.values().next().unwrap();
    assert_eq!((&loaded.plan.rows, loaded.shown), (&plan, 0));

    reload(&mut core, false);
    assert!(core.lot_fences.graves.is_empty() && core.lot_fences.clearance.is_empty());
}

/// No plant of the yard stands on a bed, shown or not, in the game and in the editor's yard
/// preview; the same planting beside the bed is full.
#[test]
fn the_yards_plants_keep_off_the_beds() {
    let (core, _, key) = placed();
    let on_bed = |x: f32, z: f32| (-19.5..=19.5).contains(&x) && (-24.9..=16.6).contains(&z);
    let planted = &core.vegetation_edits.yard_planting().find(|(k, _)| **k == key).unwrap().1;
    let [origin, x, z] = core.lot_fences.graves[&key.0].pose;
    let local = |px: f32, pz: f32| {
        let d = [px - origin[0], pz - origin[1]];
        [d[0] * x[0] + d[1] * x[1], d[0] * z[0] + d[1] * z[1]]
    };
    assert!(planted.len() >= 3, "{}", planted.len());
    for (_, plant) in planted.iter() {
        let [x, z] = local(plant.x, plant.z);
        assert!(!on_bed(x, z), "a tree at {x}, {z}");
    }
    let manifest = manifest();
    let previewed = yard_preview::plan(&manifest_document("graves", &manifest), &manifest.mesh_parts, 1);
    assert!(previewed.len() >= 3 && previewed.iter().all(|p| !on_bed(p.x, p.z)));
}

/// Every bed of a building with more than sixteen keeps its plants off, each under its own
/// clearance id, and the building's removal frees them all.
#[test]
fn every_one_of_many_beds_keeps_its_plants_off() {
    // Twenty beds of one line: two columns of ten, the planting over all of them.
    let rects: Vec<[f32; 4]> = (0..20_u8)
        .map(|i| {
            let x = if i < 10 { -19.5 } else { 1.5 };
            let z = -24.9 + 4.0 * f32::from(i % 10);
            [x, z, x + 18.0, z + 2.5]
        })
        .collect();
    let beds: String = (rects.iter())
        .map(|[x0, z0, x1, z1]| {
            format!(
                "[[building.grave_beds]]\nmin = [{x0}, {z0}]\nmax = [{x1}, {z1}]\nlines = \"x\"\n\
                 rows = [\"prop.grave.hautarivi_1\"]\n\n"
            )
        })
        .collect();
    let (from, to) = (CHURCHYARD.find("[[building.grave_beds]]"), CHURCHYARD.find("[[building.yard_planting]]"));
    let source = format!("{}{beds}{}", &CHURCHYARD[..from.unwrap()], &CHURCHYARD[to.unwrap()..])
        .replace("[[5, -24], [29, -24], [29, 16], [5, 16]]", "[[-25, -24], [25, -24], [25, 16], [-25, 16]]");
    let mut manifest: AssetManifest = source.parse().unwrap();
    manifest.mesh_parts[0].imported_bounds = Some([[-4.0, 0.0, -2.0], [4.0, 5.0, 2.0]]);
    let mut core = core();
    let registry = &mut core.allocator.registry;
    registry.register("graves", row_toml(1).parse().unwrap(), String::new());
    registry.register("graves", manifest, String::new());
    let index = core
        .place_service_building_internal("graves:building.civic.churchyard", 0.0, -35.0)
        .unwrap();
    publish(&mut core);
    let key = core.allocator.yard_key(index).unwrap();
    let [origin, x, z] = core.lot_fences.graves[&key.0].pose;
    let planted = &core.vegetation_edits.yard_planting().find(|(k, _)| **k == key).unwrap().1;
    assert!(planted.len() >= 3, "{}", planted.len());
    for (_, plant) in planted.iter() {
        let d = [plant.x - origin[0], plant.z - origin[1]];
        let at = [d[0] * x[0] + d[1] * x[1], d[0] * z[0] + d[1] * z[1]];
        let on = |r: &&[f32; 4]| (r[0]..=r[2]).contains(&at[0]) && (r[1]..=r[3]).contains(&at[1]);
        assert_eq!(rects.iter().find(on), None, "a tree at {at:?}");
    }
    assert!(core.bulldoze_building(index));
    publish(&mut core);
    assert!(core.lot_fences.graves.is_empty() && core.lot_fences.clearance.is_empty());
}

// `ECON-74`: a cemetery is placed only with a cemetery's profile, a grave bed and a freight bay,
// and only the cemetery class takes that profile. The preview gives the refusal placement does.
#[test]
fn a_cemetery_is_placed_only_whole() {
    use crate::assets::asset::CemeteryFault::{Bed, FreightBay, ProfileKind, ServiceClass};
    use crate::simulation::buildings::allocator::ExplicitServicePlacementRejection;
    let whole = CHURCHYARD.replace(
        "service_class = \"parking\"",
        "service_class = \"cemetery\"\neconomy_profile = \"churchyard_basic\"",
    ) + "\n[[anchors]]\ntype = \"loading_bay\"\nposition = [20, 0, 20]\nforward = [-1, 0, 0]\n\
         width_m = 3\nlength_m = 8\nvehicle_class = \"freight\"\n";
    let (bed, rest) = (whole.find("[[building.grave_beds]]"), whole.find("[[building.yard_planting]]"));
    let no_bed = format!("{}{}", &whole[..bed.unwrap()], &whole[rest.unwrap()..]);
    let cases = [
        (whole.replace("churchyard_basic", "water_plant_basic"), Some(ProfileKind)),
        (whole.replace("\"cemetery\"", "\"parks\""), Some(ServiceClass)),
        (no_bed, Some(Bed)),
        (whole.replace("\"loading_bay\"", "\"loading_door\"").replace("length_m = 8\n", ""), Some(FreightBay)),
        (whole.clone(), None),
    ];
    for (source, fault) in cases {
        let mut core = core();
        let mut manifest: AssetManifest = source.parse().unwrap();
        manifest.mesh_parts[0].imported_bounds = Some([[-4.0, 0.0, -2.0], [4.0, 5.0, 2.0]]);
        core.allocator.registry.register("graves", manifest, String::new());
        let id = "graves:building.civic.churchyard";
        let refusal = fault.map(ExplicitServicePlacementRejection::Cemetery);
        let preview = core.get_service_building_placement_preview_internal(id, 0.0, -35.0);
        let said = preview.map_or_else(Some, |hover| hover.preview.rejection);
        assert_eq!(said, refusal, "{fault:?}");
        let placed = core.place_service_building_internal(id, 0.0, -35.0);
        assert_eq!(placed.err(), refusal, "{fault:?}");
    }
}

/// 420 rows appear one by one as a cemetery fills, five graves a row, and go again as their days
/// end: each change publishes that many rows.
#[test]
fn every_row_of_a_large_cemetery_appears_and_goes() {
    let source = CHURCHYARD
        .replace("service_class = \"parking\"", "service_class = \"cemetery\"\neconomy_profile = \"churchyard_basic\"")
        .replace("lot_width_cells = 6", "lot_width_cells = 10")
        .replace("lot_depth_cells = 5", "lot_depth_cells = 11")
        .replace("min = [-19.5, -24.9]", "min = [-43.5, -54]")
        .replace("max = [19.5, 16.6]", "max = [43.5, 42]")
        .replace("service_way_m = 3\n", "")
        .replace("position = [0, 0, 20]", "position = [0, 0, 50]")
        .replace("position = [0, 0, 22.1]", "position = [0, 0, 52.1]")
        + "\n[[anchors]]\ntype = \"loading_bay\"\nposition = [40, 0, 48]\nforward = [-1, 0, 0]\n\
           width_m = 3\nlength_m = 8\nvehicle_class = \"freight\"\n";
    let mut manifest: AssetManifest = source.parse().unwrap();
    manifest.mesh_parts[0].imported_bounds = Some([[-4.0, 0.0, -2.0], [4.0, 5.0, 2.0]]);
    let mut core = core();
    let registry = &mut core.allocator.registry;
    for n in 1..=3 {
        registry.register("graves", row_toml(n).parse().unwrap(), String::new());
    }
    registry.register("graves", manifest, String::new());
    let index = core
        .place_service_building_internal("graves:building.civic.churchyard", 0.0, -65.0)
        .unwrap();
    publish(&mut core);
    core.show_changed_yards();
    core.build_lot_fences();
    assert_eq!(core.allocator.registry.graves("graves:building.civic.churchyard"), 2100);
    let mut agents = crate::simulation::economy::agents::AgentSystem::new();
    let mut last = 0;
    let mut show = |core: &mut SimCore, expected: usize| {
        core.show_changed_yards();
        core.build_lot_fences();
        if expected != last {
            assert_eq!(rows(core).0.len(), expected * FENCE_STRIDE);
        }
        assert!(expected.abs_diff(last) <= 1, "row by row");
        last = expected;
    };
    // Five a grave row: 84 graves a day for 25 days, a body a time, without a home to fetch from.
    for grave in 0..2100_u32 {
        let buried = core.households.graveyards.bury(usize::MAX, grave / 84, &core.allocator, &core.parking);
        assert_eq!(buried, Some(index));
        show(&mut core, (grave as usize + 1).div_ceil(5));
    }
    assert_eq!(core.households.graveyards.bury(usize::MAX, 24, &core.allocator, &core.parking), None);
    for day in 25..50 {
        core.households.graveyards.close_day(day, &mut agents);
        core.show_changed_yards();
        core.build_lot_fences();
        let left = (2100 - 84 * (day as usize - 24)).div_ceil(5);
        assert_eq!(rows(&core).0.len(), left * FENCE_STRIDE, "day {day}");
    }
}
