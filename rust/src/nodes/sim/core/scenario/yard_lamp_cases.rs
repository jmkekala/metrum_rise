// SPDX-License-Identifier: GPL-3.0-or-later

//! The lamps of the buildings' own yard prop parts (`PARCEL-101`, `docs/parcels.md` section 21.41):
//! the starter town with a lamp behind every house, one of another height once its house is of
//! level 2. The heads the street lamps' book reads stand in the lenses the building layer draws,
//! and follow the houses through a reload, a save and a load, a removal and its undo, a level
//! change, an edit of the ground and a desertion; the lamps change no city and no save.

use super::balance_fixtures::queue_fitting_level_change_skipping;
use super::border_fixtures::reload;
use super::generated_plot_fixtures::in_pool;
use super::parcel_fixtures::{hour_hash, run_hours};
use super::save_fixtures::{save, save_and_load};
use super::*;
use crate::assets::MeshPart;
use crate::assets::asset::YardLamp;
use crate::assets::lod_policy::LodQuality;
use crate::nodes::sim::editing::TerrainBrushMode;
use crate::nodes::sim::render::building_lod::{View, spatial::SpatialBatches};
use crate::nodes::sim::render::street_lights::census::census;
use glam::{Mat4, Vec2, Vec3, Vec4};

const LOW: YardLamp = YardLamp { height_m: 3.3, offset_m: 0.0, count: 1 };
const TALL: YardLamp = YardLamp { height_m: 6.0, offset_m: 0.75, count: 2 };

// The lamp part behind a house of manifest `m`: 1.2 m behind its back wall and turned, `lit` or
// the same post dark.
fn post(m: &crate::assets::AssetManifest, lit: bool) -> MeshPart {
    let forward = m.building_frontage_forward();
    let back = (m.mesh_parts.iter())
        .filter_map(|part| Some(part.plan_bounds(part.imported_bounds?)))
        .flat_map(|[lo, hi]| [lo, [lo[0], hi[1]], [hi[0], lo[1]], hi])
        .map(|p| -(p[0] * forward[0] + p[1] * forward[2]))
        .fold(0.0f32, f32::max);
    let lamp = if m.building.as_ref().unwrap().level == 2 { TALL } else { LOW };
    let mut part = MeshPart::single_lod0("lamp", "lamp.glb");
    part.position = [-forward[0] * (back + 1.2), 0.0, -forward[2] * (back + 1.2)];
    part.rotation_degrees = [0.0, 30.0, 0.0];
    part.imported_bounds = Some([[-1.0, 0.0, -1.0], [1.0, lamp.height_m + 0.1, 1.0]]);
    part.yard = true;
    part.lamp = lit.then_some(lamp);
    part.check_lamp().unwrap();
    part
}

// The starter town run `hours` hours with a post behind every house, lit or dark; each hour's city,
// and in every hour the heads that stand in the lenses drawn.
fn town(hours: u32, lit: bool) -> (GrowthScenario, Vec<u64>) {
    let mut town = GrowthScenario::starter_town();
    let mut entries = crate::assets::test_pack::town_entries_with_kiosk().unwrap();
    for (_, manifest, _) in &mut entries {
        if manifest.building.as_ref().is_some_and(|b| b.zone_type == Some(crate::assets::ZoneClass::Residential)) {
            let part = post(manifest, lit);
            manifest.mesh_parts.push(part);
        }
    }
    town.core.replace_asset_registry(entries);
    let mut hashes = Vec::new();
    run_hours(&mut town, hours, |_| {}, |core, _| hashes.push(hour_hash(core)));
    settle(&mut town.core);
    (town, hashes)
}

fn settle(core: &mut SimCore) {
    core.adopt_book_and_seal_take();
    core.publish_pending_building_site_changes();
}

type Head = [f32; 3];

fn sorted(mut heads: Vec<Head>) -> Vec<Head> {
    heads.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[2].total_cmp(&b[2])));
    heads
}

// The lots' heads as the renderer's book reads them; no lamp cell over its sixteen.
fn heads(core: &mut SimCore) -> Vec<Head> {
    let census = census(core).unwrap();
    assert!(census.streets > 0 && census.refused == 0, "{:?}", census.fullest);
    sorted(census.lots.iter().map(|(h, _)| h.map(f32::from_bits)).collect())
}

// The lenses the building layer draws lit: every lamp part's instance not of a deserted building
// and with a window schedule, its transform on the model's lens; and how many lamp parts it draws
// dark. It draws no building under construction.
fn lenses(core: &SimCore) -> (Vec<Head>, usize) {
    let registry = &core.allocator.registry;
    let mut layer = SpatialBatches::default();
    layer.load_catalog(registry);
    let half = core.config.width_m.max(core.config.height_m) * 0.5;
    let view = View {
        world_to_clip: Mat4::orthographic_rh_gl(-half, half, -half, half, 0.1, 9000.0)
            * Mat4::look_at_rh(Vec3::new(0.0, 4000.0, 0.0), Vec3::ZERO, Vec3::NEG_Z),
        render_size: Vec2::splat(65_536.0),
        quality: LodQuality::Balanced,
    };
    layer.update(&core.allocator, [-8, -8, 8, 8], view, None);
    let (mut lit, mut dark) = (Vec::new(), 0);
    for key in &layer.ordered_chunks {
        let chunk = &layer.chunks[key].batches;
        for batch in chunk.batches.iter().filter(|b| b.count != 0 && layer.catalog[b.key.part].lamp) {
            let part = &layer.catalog[batch.key.part];
            let part = &registry.get(&part.asset).unwrap().manifest.mesh_parts[part.index];
            for row in chunk.transforms(batch) {
                if batch.key.deserted || row[15] == 0.0 {
                    dark += 1;
                    continue;
                }
                lit.extend(part.lamp.unwrap().heads().map(|[x, y, z]| {
                    let at = Vec4::new(x, y, z, 1.0);
                    [0, 1, 2].map(|i| Vec4::from_slice(&row[i * 4..i * 4 + 4]).dot(at))
                }));
            }
        }
    }
    (sorted(lit), dark)
}

// The heads, which stand within 0.05 m of the drawn lenses along each axis.
fn lit(core: &mut SimCore, what: &str) -> Vec<Head> {
    let heads = heads(core);
    let (lenses, _) = lenses(core);
    assert_eq!(heads.len(), lenses.len(), "{what}");
    for (head, lens) in heads.iter().zip(&lenses) {
        let off = [0, 1, 2].map(|i| (head[i] - lens[i]).abs());
        assert!(off.iter().all(|&d| d <= 0.05), "{what}: {head:?} by {lens:?}");
    }
    heads
}

/// Every path a house takes gives its lamps' heads again, in the lenses drawn (the module's bars).
#[test]
fn a_yards_lamps_light_the_ground_under_their_lenses_on_every_path() {
    let (mut town, _) = town(24, true);
    let core = &mut town.core;
    let before = lit(core, "the grown town");
    assert!(before.len() > 4, "{}", before.len());
    // the lamps stand on their own ground, not on their houses' pads
    let off_pad = (core.allocator.yard_part_ground.iter())
        .filter_map(|(&id, ground)| {
            let handle = crate::simulation::core::handles::Handle::from_bits(id);
            let index = core.allocator.building_handles.resolve(handle)?;
            Some((ground[0] - core.allocator.buildings[index].support_height_m).abs())
        })
        .fold(0.0f32, f32::max);
    eprintln!("PARCEL-101 town: {} heads, the farthest lamp {off_pad:.3} m off its pad's level", before.len());

    reload(core);
    assert_eq!(lit(core, "the reload"), before);
    let path = std::env::temp_dir().join(format!("metrum-yard-lamps-{}.sqlite", std::process::id()));
    let mut loaded = save_and_load(core, &path);
    std::fs::remove_file(&path).unwrap();
    settle(&mut loaded);
    assert_eq!(lit(&mut loaded, "the load"), before);

    // a house removed takes its lamp and no other's; its undo gives it back
    let standing = |core: &SimCore| {
        (0..core.allocator.buildings.len()).find(|&i| {
            let b = &core.allocator.buildings[i];
            b.zone_type == ZoneType::Residential && !b.is_under_construction() && !b.is_deserted
        })
    };
    let index = standing(core).unwrap();
    assert!(core.bulldoze_building(index));
    settle(core);
    let left = lit(core, "the removal");
    assert!(left.len() == before.len() - 1 && left.iter().all(|head| before.contains(head)));
    assert!(core.undo_action_internal(), "the undo");
    settle(core);
    assert_eq!(lit(core, "the undo"), before);

    // a level change: the taller lamp's two heads for the low one's
    let changed = queue_fitting_level_change_skipping(core, Some(ZoneType::Residential), &[]).unwrap();
    assert_eq!(core.allocator.buildings[changed].level, 1);
    core.serve_level_change_queue(usize::MAX, &mut ());
    assert_eq!(core.allocator.buildings[changed].level, 2);
    settle(core);
    let upgraded = lit(core, "the level change");
    assert_eq!(upgraded.len(), before.len() + 1);
    assert_eq!(upgraded.iter().filter(|head| !before.contains(head)).count(), 2);

    // the ground raised under a lamp lifts its head with it
    let index = standing(core).unwrap();
    let part = |core: &SimCore| {
        let b = &core.allocator.buildings[index];
        let manifest = &core.allocator.registry.get(&b.asset_id).unwrap().manifest;
        let p = manifest.mesh_parts.last().unwrap().position;
        crate::simulation::buildings::allocator::building_local_xz_pos(b, p, manifest.building_frontage_forward())
    };
    let at = part(core);
    core.begin_game_terrain_stroke(TerrainBrushMode::Raise, at, 12.0, 2.0, Vector3::ZERO, Vector3::ZERO);
    core.game_terrain_stroke_step(at, 1.0);
    assert!(core.finish_game_terrain_stroke(), "the stroke changed the ground");
    settle(core);
    let raised = lit(core, "the ground edit");
    assert_eq!(raised.len(), upgraded.len());
    let lift = (raised.iter().zip(&upgraded)).map(|(a, b)| a[1] - b[1]).fold(0.0f32, f32::max);
    assert!(lift > 0.02, "a head rose by {lift} m");

    // a deserted house is dark
    core.allocator.mark_building_deserted(index);
    core.publish_pending_building_site_changes();
    let dark = lit(core, "the desertion");
    assert!(dark.len() < raised.len() && dark.iter().all(|head| raised.contains(head)));

    // no head is left once the houses are gone
    while let Some(index) = (0..core.allocator.buildings.len())
        .find(|&i| core.allocator.buildings[i].zone_type == ZoneType::Residential)
    {
        assert!(core.bulldoze_building(index));
        settle(core);
    }
    assert!(lit(core, "the houses gone").is_empty());
}

/// A house being built has no head, and the building layer leaves its lamp to the construction
/// site's draw, whose lens is dark (`SITE_WALL` in building_windows.gdshader); finished, both light.
#[test]
fn a_house_being_built_lights_nothing() {
    let (mut town, _) = town(1, true);
    let core = &mut town.core;
    // the lamp heads of the houses being built, or of the others
    let lamps = |core: &SimCore, being_built: bool| -> usize {
        (core.allocator.buildings.iter())
            .filter(|b| b.is_under_construction() == being_built && !b.is_deserted)
            .filter_map(|b| core.allocator.registry.get(&b.asset_id))
            .flat_map(|entry| entry.manifest.mesh_parts.iter().filter_map(MeshPart::yard_lamp))
            .map(|lamp| lamp.heads().count())
            .sum()
    };
    let mut dark_hours = 0;
    for _ in 0..12 {
        run_hours_on(core);
        settle(core);
        dark_hours += usize::from(lamps(core, true) > 0);
        let heads = lit(core, "an hour of growth");
        assert_eq!(heads.len(), lamps(core, false), "the finished houses' heads alone");
    }
    assert!(dark_hours > 0, "no house was seen being built");
    core.allocator.complete_all_construction();
    settle(core);
    assert!(!lit(core, "every house built").is_empty() && lenses(core).1 == 0);
}

// One game hour of the core.
fn run_hours_on(core: &mut SimCore) {
    let hour = core.time.minute_of_day / 60;
    while core.time.minute_of_day / 60 == hour {
        core.step_frame(FRAME_DT_S);
    }
}

/// The lamps add nothing to the town's growth or its save, and their rows are alike on one worker
/// and on eight: the same posts without the key grow the same city, byte for byte, and lay no row.
#[test]
fn the_yards_lamps_change_no_city_and_no_save() {
    let run = |on: bool| {
        let (mut town, hashes) = town(24, on);
        let path = std::env::temp_dir().join(format!(
            "metrum-yard-lamp-save-{on}-{:?}-{}.sqlite",
            std::thread::current().id(),
            std::process::id()
        ));
        save(&mut town.core, &path);
        let bytes = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        (hashes, bytes, heads(&mut town.core))
    };
    let one = in_pool(1, || run(true));
    let eight = in_pool(8, || run(true));
    let dark = in_pool(8, || run(false));
    assert!(!one.2.is_empty() && dark.2.is_empty());
    assert_eq!((&one.0, &one.2), (&eight.0, &eight.2), "1 and 8 workers");
    assert_eq!(eight.0, dark.0, "each hour's city with the lamps and without");
    assert!(eight.1 == dark.1, "the save with the lamps and without, byte for byte");
}
