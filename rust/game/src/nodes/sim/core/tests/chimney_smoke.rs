// SPDX-License-Identifier: GPL-3.0-or-later

//! The chimneys' smoke through a save (`CIV-07`); its rules are tested beside
//! `render/chimney_smoke.rs`.

use super::SimCore;
use super::service_rounds_fixtures::{DEPOT, put, town};
use crate::assets::asset::{Chimney, ChimneyKind};
use crate::nodes::sim::render::chimney_smoke::{ChimneySmoke, STRIDE};

// Every instance of a renderer that starts now, bit for bit, by chunk.
fn smoke(core: &mut SimCore) -> Vec<((i32, i32), Vec<u32>)> {
    core.prepare_site_queries();
    let mut smoke = ChimneySmoke::default();
    smoke.update(&core.allocator, core.world_epoch, core.time.day_index);
    let bits = |rows: &[f32]| rows.iter().map(|value| value.to_bits()).collect();
    smoke.changed().filter_map(|(key, chunk)| Some((key, bits(&chunk?.rows)))).collect()
}

#[test]
fn a_loaded_city_smokes_as_the_saved_one() {
    let mut core = town();
    let entry = core.allocator.registry.get(DEPOT).unwrap();
    let (mut manifest, folder) = (entry.manifest.clone(), entry.asset_dir.clone());
    manifest.mesh_parts[0].chimneys = [("stack", ChimneyKind::Factory), ("boiler", ChimneyKind::House)]
        .map(|(name, kind)| Chimney { name: name.into(), kind, top: [1.0, 9.0, 2.0], width_m: 0.4 })
        .into();
    core.allocator.registry.register("upkeep", manifest, folder);
    let placed = [165.0, -180.0].map(|z| put(&mut core, DEPOT, z));
    assert_ne!(placed[0], placed[1]);
    for index in placed {
        core.allocator.buildings[index].recent_activity = 0.3;
    }
    core.allocator.complete_all_construction();
    let saved = smoke(&mut core);
    let instances: usize = saved.iter().map(|(_, rows)| rows.len() / STRIDE).sum();
    assert_eq!(instances, 4);
    let path = std::env::temp_dir().join(format!("metrum_smoke_{}.sqlite", std::process::id()));
    let name = path.to_str().unwrap();
    core.save_game_settled(name, None).unwrap();
    core.load_game_internal(name).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert_eq!(smoke(&mut core), saved);
}
