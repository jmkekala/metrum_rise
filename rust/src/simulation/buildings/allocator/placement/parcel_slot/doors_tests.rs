// SPDX-License-Identifier: GPL-3.0-or-later

//! The building's manifest contract on parcels (`PARCEL-13` round P13f, `docs/parcels.md`
//! section 21.5): the test pack `kuopio-doors` (the frozen models drafted from their facts: doors,
//! loading doors, no site) grown on flat parcels of their land use, through the allocator's slot
//! and placement. A land use with a recipe takes the generated plot, proven as rounds P13c and
//! P13e2 and P13g2 prove theirs (`check_generated_plot`); since round P13r2 every grown asset's
//! land use has one (the row house's: the row-house recipe).

use super::plot_tests::{check_generated_plot, place_generated};
use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::core::street_scene::{DOORS_PACK, doors_entries, town_entries_with_kiosk};
use crate::simulation::parcels::book::tests::fill;
use crate::simulation::parcels::frontage::LineValue;
use crate::simulation::parcels::land_use::LandUse;
use godot::prelude::Vector2;

// The doors pack's assets that grow, with the land use each grows on.
const GROWN: [(&str, LandUse); 8] = [
    ("building.residential.house_1", LandUse::ResidentialLow),
    (
        "building.residential.rowhouse_1",
        LandUse::ResidentialMedium,
    ),
    ("building.commercial.kiosk_1", LandUse::CommercialLow),
    ("building.commercial.barber_1", LandUse::CommercialLow),
    ("building.commercial.pharmacy_1", LandUse::CommercialLow),
    (
        "building.commercial.grocery_store_1",
        LandUse::CommercialLow,
    ),
    (
        "building.industrial.machinery_factory_1",
        LandUse::IndustrialLow,
    ),
    (
        "building.industrial.food_processing_factory_1",
        LandUse::IndustrialLow,
    ),
];

// The hillside fixture's flat street (`tests.rs` `slope_street`) with the frozen stock and the
// doors pack registered, the land north of it painted `land_use`.
fn doors_street(land_use: LandUse) -> SimCore {
    use crate::nodes::sim::core::street_scene::{add_street, blank_world, plane};
    let mut core = blank_world(|core| plane(core, Vector2::ZERO));
    let mut entries = town_entries_with_kiosk().unwrap();
    entries.extend(doors_entries().unwrap());
    core.replace_asset_registry(entries);
    add_street(
        &mut core,
        &[Vector2::new(-80.0, 0.0), Vector2::new(80.0, 0.0)],
    )
    .unwrap();
    core.adopt_pending_cell_lots();
    fill(&mut core, LineValue::Land(land_use), 40.0, 30.0);
    core
}

/// Bars P13f-2 and P13f-3: every grown asset of the doors pack stands on a flat parcel of its
/// land use. With a recipe (houses, shops, factories) on its generated plot: every place and dock
/// proven, the entrance valid, the ways in the lot; the pharmacy (no vehicle door in its facts)
/// without a dock, so its deliveries take the kerb stop, the grocery with the dock at its
/// recessed loading door and each factory with the dock at its side loading door; the row house
/// (round P13r2) with a place a dwelling in its court. Without one, on no site of its own, its
/// entrance on the street (no grown asset since round P13r2).
#[test]
fn the_doors_pack_grows_on_parcels() {
    let mut found = Vec::new();
    for (asset, land_use) in GROWN {
        let id = format!("{DOORS_PACK}:{asset}");
        let mut core = doors_street(land_use);
        let index = place_generated(&mut core, &id, land_use, Default::default())
            .unwrap_or_else(|why| panic!("{id}: {why}"));
        let site = core.allocator.site_of(index).unwrap();
        let docks = crate::simulation::parking::lots::dock_anchor_count(&site.anchors);
        if site.is_generated() {
            let places = check_generated_plot(&core, index, &id);
            found.push((asset, places, docks));
            continue;
        }
        assert!(
            !super::has_recipe(land_use),
            "{id}: a land use with a recipe takes the generated plot"
        );
        assert!(
            site.anchors
                .iter()
                .all(|a| a.anchor_type == crate::assets::AnchorType::Entrance
                    || a.anchor_type == crate::assets::AnchorType::LoadingDoor
                    || a.anchor_type == crate::assets::AnchorType::ServiceDoor),
            "{id}: no site"
        );
        let entrance = &core.allocator.entrances[index];
        let b = &core.allocator.buildings[index];
        assert_eq!(
            (entrance.edge_idx, entrance.side),
            (b.edge_idx, b.side),
            "{id}"
        );
        found.push((asset, 0, docks));
    }
    eprintln!("P13F doors pack on parcels: {found:?}");
    let want = [
        ("building.residential.house_1", 1, 0),
        ("building.residential.rowhouse_1", 6, 0),
        ("building.commercial.kiosk_1", 2, 0),
        ("building.commercial.barber_1", 4, 0),
        ("building.commercial.pharmacy_1", 6, 0),
        ("building.commercial.grocery_store_1", 15, 1),
        ("building.industrial.machinery_factory_1", 4, 1),
        ("building.industrial.food_processing_factory_1", 10, 1),
    ];
    assert_eq!(found, want);
}

/// What a cell lot does with an asset of the new form (bar P13f-3's question): it stands on its
/// zoning lot as an asset without an authored site stands today (the kiosk's places, the row
/// house's), its door on the street, no Driveway, place or dock: its cars at the kerb and its
/// deliveries at the kerb stop. So no asset of the new form is offered on parcels only.
#[test]
fn the_doors_pack_stands_on_cell_lots_without_a_site() {
    use crate::nodes::sim::core::street_scene::{add_street, blank_world, place_kind_on_cell_lot, plane};
    for (asset, _) in GROWN {
        let id = format!("{DOORS_PACK}:{asset}");
        let mut core = blank_world(|core| plane(core, Vector2::ZERO));
        let mut entries = town_entries_with_kiosk().unwrap();
        entries.extend(doors_entries().unwrap());
        core.replace_asset_registry(entries);
        add_street(
            &mut core,
            &[Vector2::new(-80.0, 0.0), Vector2::new(80.0, 0.0)],
        )
        .unwrap();
        core.adopt_pending_cell_lots();
        let tangent = super::super::super::BuildingAllocator::sample_tangent_on_edge(
            &core.region_graph,
            0,
            0.5,
        );
        let side = if tangent.x > 0.0 { -1.0 } else { 1.0 };
        let index = place_kind_on_cell_lot(&mut core, &id, 0, 0.0, side, None)
            .unwrap_or_else(|why| panic!("{id}: {why}"));
        let site = core.allocator.site_of(index).unwrap();
        assert!(
            !site.is_generated(),
            "{id}: a cell lot's site is the authored one"
        );
        assert!(
            site.anchors.iter().all(|a| matches!(
                a.anchor_type,
                crate::assets::AnchorType::Entrance
                    | crate::assets::AnchorType::LoadingDoor
                    | crate::assets::AnchorType::ServiceDoor
            )),
            "{id}"
        );
        let entrance = &core.allocator.entrances[index];
        let b = &core.allocator.buildings[index];
        assert_eq!(
            (entrance.edge_idx, entrance.side),
            (b.edge_idx, b.side),
            "{id}"
        );
    }
}

// The `.model.json` facts of a manifest's model under `models` (the model repository's
// `buildings/`), by its first part's LOD0 file `<model>_lod0.glb`, three folders deep.
#[cfg(test)]
fn model_facts(models: &std::path::Path, manifest: &crate::assets::AssetManifest) -> serde_json::Value {
    let file = &manifest.mesh_parts[0].lods[0].file;
    let model = file.strip_suffix("_lod0.glb").expect("a LOD0 file");
    for kind in std::fs::read_dir(models).unwrap().flatten() {
        let path = kind.path().join(model).join("export").join(format!("{model}.model.json"));
        if let Ok(text) = std::fs::read_to_string(&path) {
            return serde_json::from_str(&text).unwrap();
        }
    }
    panic!("no facts for {model}")
}

/// Bar P13m-3 and P13m-1 on the pack copy (round P13m): the installed Kuopio pack copied, every
/// spawning asset given the doors of its model's facts by `metrum-asset doors-from-facts`. For
/// every spawning asset: every other field as installed (the copy's manifest less the anchors it
/// gained equals the installed one), every gained door the facts' (its kind's anchor of its
/// name, the facts' point and facing through the part's transform, at 0.1 mm), and grown on a
/// flat parcel of its land use on its generated plot, proven as round P13c proves it, with a
/// path laid to every service door the rule paves (the rest named with the wall ring that stops
/// them). Reads the copy, the installed pack (read only) and the model repository from
/// `P13M_PACK`, `P13M_INSTALLED` and `P13M_MODELS`; writes nothing.
#[test]
#[ignore = "PARCEL-13 P13m: reads the pack copy, the installed pack and the model repository"]
fn the_pack_copy_grows_with_a_path_to_every_door() {
    use crate::assets::AnchorType;
    use crate::assets::cli::plot::pack_entries;
    use crate::simulation::parcels::plot::AssetPlots;
    let var = |k: &str| std::path::PathBuf::from(std::env::var(k).unwrap_or_else(|_| panic!("{k}")));
    let (copy, installed, models) = (var("P13M_PACK"), var("P13M_INSTALLED"), var("P13M_MODELS"));
    let entries = pack_entries(&copy).unwrap();
    let mut grown = Vec::new();
    for (pack, manifest, _) in &entries {
        let id = &manifest.asset_id;
        let Some(land_use) = (manifest.building.as_ref())
            .filter(|b| b.is_zoned_private())
            .and_then(|b| LandUse::of(b.zone_type?, b.density_key().unwrap_or("low")))
        else {
            continue;
        };
        // every other field as installed
        let text = std::fs::read_to_string(installed.join("assets").join(id).join("asset.toml")).unwrap();
        let before = crate::assets::AssetManifest::from_str(&text).unwrap();
        let mut trimmed = manifest.clone();
        trimmed.anchors.truncate(before.anchors.len());
        for part in &mut trimmed.mesh_parts {
            part.imported_bounds = None;
        }
        assert_eq!(format!("{trimmed:?}"), format!("{before:?}"), "{id}");
        // every gained door the facts'
        let facts = model_facts(&models, manifest);
        let part = &manifest.mesh_parts[0];
        let turn = part.local_transform();
        let dwellings = facts["dwellings"].as_u64().unwrap_or(1);
        let workplace = !id.starts_with("building.residential");
        let mut want = 0;
        for door in facts["doors"].as_array().unwrap() {
            let kind = door["kind"].as_str().unwrap();
            let ground = door["storey"].as_u64().is_none_or(|s| s == 0);
            let anchor_type = match kind {
                "service" if ground => AnchorType::ServiceDoor,
                "entrance" if dwellings > 1 && door["main"] != true => AnchorType::Entrance,
                "vehicle" if workplace && door["width_m"].as_f64().unwrap() >= 2.6 => AnchorType::LoadingDoor,
                _ => continue,
            };
            let name = door["id"].as_str().unwrap();
            let anchor = (manifest.anchors.iter())
                .find(|a| a.anchor_type == anchor_type && a.name == name)
                .unwrap_or_else(|| panic!("{id}: no {anchor_type:?} {name}"));
            let v = |k: &str, i: usize| door[k][i].as_f64().unwrap() as f32;
            let p = turn.transform_point3(glam::Vec3::new(v("position", 0), 0.0, v("position", 2)));
            let f = turn.transform_vector3(glam::Vec3::new(v("facing", 0), 0.0, v("facing", 2)));
            assert!((anchor.position[0] - p.x).abs() <= 6e-5 && (anchor.position[2] - p.z).abs() <= 6e-5, "{id} {name}");
            assert!((anchor.forward[0] - f.x).abs() <= 1e-5 && (anchor.forward[2] - f.z).abs() <= 1e-5, "{id} {name}");
            want += 1;
        }
        assert_eq!(manifest.anchors.len() - before.anchors.len(), want, "{id}");
        // grown on a flat parcel, its paths laid
        let qualified = manifest.qualified_id(pack);
        let mut core = {
            use crate::nodes::sim::core::street_scene::{add_street, blank_world, plane};
            let mut core = blank_world(|core| plane(core, Vector2::ZERO));
            let mut all = town_entries_with_kiosk().unwrap();
            all.extend(entries.iter().cloned());
            core.replace_asset_registry(all);
            add_street(&mut core, &[Vector2::new(-80.0, 0.0), Vector2::new(80.0, 0.0)]).unwrap();
            core.adopt_pending_cell_lots();
            fill(&mut core, LineValue::Land(land_use), 40.0, 30.0);
            core
        };
        let index = place_generated(&mut core, &qualified, land_use, Default::default())
            .unwrap_or_else(|why| panic!("{qualified}: {why}"));
        let places = check_generated_plot(&core, index, &qualified);
        let site = core.allocator.site_of(index).unwrap();
        let laid = site.surfaces.iter().filter(|s| s.name == "path").count();
        let entry = core.allocator.registry.get(&qualified).unwrap();
        let paths = match entry.plots.as_ref().map(|p| p.as_ref().map(|p| &**p)) {
            Some(Ok(AssetPlots::House(h))) => Some(h.inputs.paths().clone()),
            Some(Ok(AssetPlots::Shop(s))) => Some(s.paths.clone()),
            Some(Ok(AssetPlots::Row(r))) => Some(r.inputs.paths().clone()),
            _ => None,
        };
        let doors = paths.as_ref().map_or(0, |p| p.doors().len());
        grown.push((id.clone(), places, doors, laid));
        // the doors the rule leaves without a path on the first rung, with the ring that stops
        // each (the row houses' back doors, behind their garden fences)
        if let Some(Ok(AssetPlots::Row(r))) = entry.plots.as_ref().map(|p| p.as_ref().map(|p| &**p)) {
            let layout = r.layout_of(crate::simulation::parcels::plot::PlotForm::of_index(0)).unwrap();
            let mut own = Vec::new();
            layout.surfaces(&r.inputs, &mut own);
            let own: Vec<[i64; 4]> = own.iter().map(|s| s.rect).collect();
            let mut stopped = Vec::new();
            r.inputs.paths().pave(layout.need().origin, layout.building(), &own, |_| {}, |d, a| {
                if let Err(b) = a {
                    stopped.push((d.name.clone(), b.ring));
                }
            });
            eprintln!("P13M {id}: no path (door, wall ring): {stopped:?}");
        }
        if doors > 0 && !id.contains("rowhouse") {
            assert!(laid > 0, "{id}: no path laid on its plot");
        }
    }
    eprintln!("P13M pack copy grown (asset, places, service doors, path rectangles): {grown:?}");
    assert_eq!(grown.len(), 29);
}

// The pack named by `P13M_PACK` (a folder), read once: its entries for a test registry.
#[cfg(test)]
fn record_pack() -> &'static Vec<(String, crate::assets::AssetManifest, String)> {
    static PACK: std::sync::OnceLock<Vec<(String, crate::assets::AssetManifest, String)>> =
        std::sync::OnceLock::new();
    PACK.get_or_init(|| {
        let pack = std::env::var("P13M_PACK").expect("P13M_PACK");
        crate::assets::cli::plot::pack_entries(std::path::Path::new(&pack)).unwrap()
    })
}

// Places `asset` of `record_pack` on the fixture street's land of `land_use` on a plane of
// `gradient`, with `force`, and checks it as round P13c does; the refusal's name else.
#[cfg(test)]
fn record_on_slope(
    asset: &str,
    land_use: LandUse,
    gradient: Vector2,
    force: super::Forced,
) -> Result<usize, String> {
    use crate::nodes::sim::core::street_scene::{add_street, blank_world, plane};
    std::panic::catch_unwind(|| {
        let mut core = blank_world(|core| plane(core, gradient));
        let mut entries = town_entries_with_kiosk().unwrap();
        entries.extend(record_pack().iter().cloned());
        core.replace_asset_registry(entries);
        add_street(&mut core, &[Vector2::new(-80.0, 0.0), Vector2::new(80.0, 0.0)]).unwrap();
        core.adopt_pending_cell_lots();
        fill(&mut core, LineValue::Land(land_use), 40.0, 30.0);
        let index = place_generated(&mut core, asset, land_use, force)?;
        Ok(check_generated_plot(&core, index, asset))
    })
    .unwrap_or_else(|_| Err("street".to_owned()))
}

/// Bar P13m-2's slope record (round P13s's fixture street): for every house and shop of the pack
/// named by `P13M_PACK` (the installed pack copied, and the pack copy with every door), on each
/// drive side a house's door allows, the steepest whole per cent along the street and rising and
/// falling across it that its ladder (at the 6 m street's line for a house) still places, with
/// the next grade's refusal. Run once on each pack; the two prints are the before and after.
///
/// `P13M_PACK=<pack> $TEST_BINARY simulation::buildings::allocator::placement::parcel_slot::doors_tests::door_path_slope_record --exact --ignored --nocapture`
#[test]
#[ignore = "PARCEL-13 P13m record of the slope limits with the paths to every door"]
fn door_path_slope_record() {
    use crate::simulation::parcels::plot::{AssetPlots, DoorFace, DriveSide};
    let only = std::env::var("P13M_ONLY").ok();
    for (pack, manifest, _) in record_pack() {
        let id = manifest.qualified_id(pack);
        if only.as_deref().is_some_and(|o| !id.contains(o)) {
            continue;
        }
        let land_use = if id.contains("residential.house") {
            LandUse::ResidentialLow
        } else if id.contains("commercial") {
            LandUse::CommercialLow
        } else {
            continue;
        };
        let mut registry = crate::assets::AssetRegistry::new();
        registry.register(pack, manifest.clone(), String::new());
        let entry = registry.get(&id).unwrap();
        let sides: Vec<Option<DriveSide>> = match entry.plots.as_ref().map(|p| p.as_ref().map(|p| &**p)) {
            Some(Ok(AssetPlots::House(h))) => match h.inputs.face() {
                DoorFace::Front => vec![Some(DriveSide::Right), Some(DriveSide::Left)],
                DoorFace::Right => vec![Some(DriveSide::Right)],
                DoorFace::Left => vec![Some(DriveSide::Left)],
            },
            _ => vec![None],
        };
        for side in sides {
            let force = super::Forced {
                side,
                line: side.map(|_| 0),
                only: None,
            };
            let mut line = format!("P13M slope {id} {side:?}:");
            for (name, direction) in [
                ("along", Vector2::new(1.0, 0.0)),
                ("rising", Vector2::new(0.0, 1.0)),
                ("falling", Vector2::new(0.0, -1.0)),
            ] {
                let at = |p: u32| record_on_slope(&id, land_use, direction * (p as f32 / 100.0), force);
                let (mut lo, mut hi) = (0u32, 51u32);
                while hi - lo > 1 {
                    let mid = (lo + hi) / 2;
                    if at(mid).is_ok() {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                let next = at(lo + 1).err().unwrap_or_default();
                line += &format!(" {name} {lo} % (next: {next});");
            }
            eprintln!("{line}");
        }
    }
}
