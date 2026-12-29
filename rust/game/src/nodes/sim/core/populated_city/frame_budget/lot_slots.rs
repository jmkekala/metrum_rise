// SPDX-License-Identifier: GPL-3.0-or-later

//! `PARCEL-96`: the lot layer's slots on a saved city. The city at `METRUM_LOT_CITY` (a save of
//! this build's version, of the benchmark stock) is loaded with the fence, yard prop and lot
//! prop test packs, then with the yard lamps of factories and row houses too (`PARCEL-94`).
//! With `PLOT_PACK`, count its lamp manifests too, sharing the shops' single arm with factories.
//! Every plot's rows are built as a snapshot builds them, and each chunk is
//! installed into the layer against the recorder, once a split threshold: the slots the city
//! needs, the chunks the game's own layer refuses, and, over cameras at the factories' gates at
//! four heights and one over the town, the draw calls and the triangles the engine's ranges
//! admit. No frustum culling: every direction counts, so the numbers compare thresholds.

use super::super::super::state::SimCore;
use crate::assets::AssetManifest;
use crate::nodes::sim::core::lot_fences::{FENCE_STRIDE, YARD_PIECE_BASE};
use crate::nodes::sim::render::stream::backend::Scenario;
use crate::nodes::sim::render::stream::backend::recorder::Recorder;
use crate::nodes::sim::render::stream::layers::parked::fences::fixtures::{model_facts, register_catalogue};
use crate::nodes::sim::render::stream::layers::parked::fences::{
    FENCE_TIERS, FENCE_VARIANTS, FenceGroups, SLOT_LIMIT, SPLIT_ABOVE_LOT_ROWS, fence_catalogue,
};
use crate::nodes::sim::render::stream::layers::parked::ParkedLayer;
use crate::nodes::sim::render::vegetation_product::godot_math::{length3, sub3};
use crate::simulation::core::config::WorldConfig;

// Camera heights over a gate, metres, and the gates a camera stands by (every n-th).
const HEIGHTS: [f32; 4] = [2.0, 20.0, 60.0, 200.0];
const CAMERA_EVERY: usize = 29;

#[derive(Clone, Copy, Debug)]
enum Lamps<'a> {
    Stock,
    Test,
    Pack(&'a std::path::Path),
}

// Keep the city's stock and the same fence and prop fixtures for all three lamp sets.
fn load(path: &str, packs: &[&str], lamps: Lamps<'_>) -> SimCore {
    let mut core = SimCore {
        benchmark_mode: true,
        ..SimCore::new(WorldConfig::new(2048.0, 2048.0, 40.0, 10.0))
    };
    super::super::install_city_stock(&mut core);
    let registry = &mut core.allocator.registry;
    for pack in packs {
        let dir = format!("{}/../../godot/tests/mods/{pack}/assets", env!("CARGO_MANIFEST_DIR"));
        for folder in std::fs::read_dir(dir).unwrap() {
            let text = std::fs::read_to_string(folder.unwrap().path().join("asset.toml")).unwrap();
            registry.register(pack, text.parse::<AssetManifest>().unwrap(), String::new());
        }
    }
    let grocery = registry.get("kuopio-test:building.commercial.grocery_store_1").unwrap();
    let (mut manifest, dir) = (grocery.manifest.clone(), grocery.asset_dir.clone());
    manifest.building.as_mut().unwrap().yard_set = Some("grocery".into());
    registry.register("kuopio-test", manifest, dir);
    match lamps {
        Lamps::Stock => {}
        Lamps::Test => crate::simulation::parcels::plot::lot_props::fixtures::with_yard_lamps(registry),
        Lamps::Pack(dir) => {
            let mut warnings = Vec::new();
            let pack = crate::assets::scanner::scan_pack(dir, &mut warnings).expect("a pack");
            assert!(warnings.is_empty(), "{warnings:?}");
            for (manifest, dir) in pack.assets {
                if manifest.prop_yard().is_some_and(|yard| yard.lamp.is_some()) {
                    registry.register("lot-props", manifest, dir);
                }
            }
            for set in ["industry", "row"] {
                assert!(!registry.lot_uses(set).is_empty(), "{set}");
            }
        }
    }
    core.load_game_internal(path).unwrap_or_else(|error| panic!("{path}: {error}"));
    core.adopt_book_and_seal_take();
    core.publish_pending_building_site_changes();
    assert_eq!(core.allocator.building_sites.len(), core.allocator.buildings.len());
    while core.lot_fences.has_dirty() {
        core.build_lot_fences();
    }
    core
}

#[test]
#[ignore = "PARCEL-96 lot layer slots on the saved city at METRUM_LOT_CITY"]
fn lot_layer_slots_on_a_saved_city() {
    let path = std::env::var("METRUM_LOT_CITY").expect("METRUM_LOT_CITY names a saved city");
    let today = ["verkkoaita-fence", "yard-props"];
    let shops = ["verkkoaita-fence", "yard-props", "lot-props"];
    let pack = std::env::var_os("PLOT_PACK").map(std::path::PathBuf::from);
    let cases = [(&today[..], Lamps::Stock), (&shops[..], Lamps::Stock), (&shops[..], Lamps::Test)];
    for (packs, lamps) in cases.into_iter().chain(pack.as_deref().map(|dir| (&shops[..], Lamps::Pack(dir)))) {
        let core = load(&path, packs, lamps);
        let registry = &core.allocator.registry;
        let pieces = fence_catalogue(registry);
        let chunks: Vec<_> = (core.lot_fences.publication().chunks.iter())
            .map(|(&key, chunk)| (key, chunk.rows()))
            .collect();
        let rows = || chunks.iter().flat_map(|(_, rows)| rows.as_chunks::<FENCE_STRIDE>().0);
        let props = rows().filter(|r| r[12] >= YARD_PIECE_BASE).count();
        let mut cameras: Vec<[f32; 3]> = rows()
            .filter(|r| (3.0..YARD_PIECE_BASE).contains(&r[12]))
            .step_by(CAMERA_EVERY)
            .enumerate()
            .map(|(n, r)| [r[3] + 4.0, r[7] + HEIGHTS[n % HEIGHTS.len()], r[11] + 4.0])
            .collect();
        cameras.push([0.0, 700.0, 0.0]);
        eprintln!(
            "PARCEL-96 {packs:?}, yard lamps {lamps:?}: {} chunks, {} fence pieces, {props} props, {} cameras",
            chunks.len(),
            rows().count() - props,
            cameras.len()
        );
        let mut split = Vec::new();
        for above in [0u32, 8, 16, 32, SPLIT_ABOVE_LOT_ROWS, 128, u32::MAX] {
            // A chunk's slots do not depend on another's: each in a layer of its own, so the need is
            // counted past the limit too, and refusals counted in chunk order.
            let (mut need, mut installed, mut refused) = (0usize, 0usize, 0usize);
            let mut seen = vec![[0u64; 3]; cameras.len()];
            for (key, rows) in &chunks {
                let mut layer = ParkedLayer::lot_fences().splitting_above(above);
                register_catalogue(&mut layer, registry, &pieces);
                let (mut backend, mut groups) = (Recorder::new(), FenceGroups::default());
                groups.split(rows, |bucket| layer.has_mesh(bucket));
                assert!(layer.install(&mut backend, *key, groups.buckets()));
                let live = layer.pool().live();
                need += live;
                if installed + live <= SLOT_LIMIT {
                    installed += live;
                } else {
                    refused += 1;
                }
                for (_, instance) in backend.visible(Scenario::Main) {
                    let multimesh = &backend.multimeshes[&instance.base];
                    let bucket = multimesh.mesh.unwrap();
                    let code = bucket / FENCE_TIERS / FENCE_VARIANTS;
                    let piece = pieces.iter().find(|p| p.code == code).unwrap();
                    let (triangles, surfaces) = model_facts(&piece.asset);
                    let count = u64::from(multimesh.visible_count.unwrap_or(multimesh.capacity));
                    let centre = multimesh.aabb.center();
                    for (camera, sums) in cameras.iter().zip(&mut seen) {
                        let distance = length3(sub3(*camera, centre));
                        if distance >= instance.range[0] && distance < instance.range[1] {
                            let submitted = count * triangles[(bucket % FENCE_TIERS) as usize];
                            for (sum, v) in sums.iter_mut().zip([1, surfaces, submitted]) {
                                *sum += v;
                            }
                        }
                    }
                }
            }
            if above == 0 {
                split = seen.clone();
            }
            let gates = cameras.len() - 1;
            let mean = |of: usize| seen[..gates].iter().map(|s| s[of]).sum::<u64>() / gates as u64;
            let more_calls = seen.iter().zip(&split).filter(|(now, was)| now[1] > was[1]).count();
            let ratio = (seen[..gates].iter().zip(&split))
                .map(|(now, was)| now[2] as f64 / was[2].max(1) as f64)
                .fold(0.0, f64::max);
            eprintln!(
                "PARCEL-96 whole up to {above}: slots {need}; of {SLOT_LIMIT} slots, {refused} chunks refused; at the \
                 gates a mean of {} batches, {} draw calls, {} triangles submitted (worst camera x \
                 {ratio:.2}, {more_calls} cameras with more draw calls); 700 m over the town {:?}",
                mean(0), mean(1), mean(2), seen[gates]
            );
            if above == 0 || above == SPLIT_ABOVE_LOT_ROWS {
                for (h, height) in HEIGHTS.iter().enumerate() {
                    let of = |all: &[[u64; 3]]| {
                        let at: Vec<_> = all[..gates].iter().skip(h).step_by(HEIGHTS.len()).collect();
                        [1, 2].map(|k| at.iter().map(|s| s[k]).sum::<u64>() / at.len() as u64)
                    };
                    eprintln!("PARCEL-96   from {height} m: draw calls, triangles {:?}, split {:?}", of(&seen), of(&split));
                }
            }
        }
        // The game's own layer takes the whole city.
        let mut layer = ParkedLayer::lot_fences();
        register_catalogue(&mut layer, registry, &pieces);
        let (mut backend, mut groups, mut refused) = (Recorder::new(), FenceGroups::default(), 0);
        for (key, rows) in &chunks {
            groups.split(rows, |bucket| layer.has_mesh(bucket));
            refused += usize::from(!layer.install(&mut backend, *key, groups.buckets()));
        }
        eprintln!("PARCEL-96 the game's layer: {} slots live, {refused} chunks refused", layer.pool().live());
        assert_eq!(refused, 0);
        assert!(layer.pool().available() * 100 >= 15 * SLOT_LIMIT, "less than 15% free");
    }
}
