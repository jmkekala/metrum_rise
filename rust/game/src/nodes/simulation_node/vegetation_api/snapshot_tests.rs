// SPDX-License-Identifier: GPL-3.0-or-later

//! The vegetation query from a snapshot (`RENDER-32-D`): bitwise the live query on a fixture
//! with roads, sidewalks, street lights, a footpath, a field, a yard with walls, paving and a
//! planting area, yard hedges, brush stands and the generated scatter; stale requests never
//! delivered; completion order changes no product; edits invalidate the patches whose
//! placements they change and none far away.

use super::jobs::{PatchRequest, VegetationJobs, prepare_patch};
use super::land_cover::Coverage;
use super::fixtures::{
    commit_vegetation_test_road, core, live_floor_lattice, square_yard, vegetation_test_path,
};
use super::world::VegetationPatchInputs;
use super::*;
use crate::nodes::sim::render::vegetation_product::{
    ProductCatalogue, ProductSettings, VegetationProduct,
};
use crate::simulation::biome::Biome;
use std::collections::{BTreeMap, BTreeSet};

const SETTINGS: ProductSettings = ProductSettings {
    density: 1.0,
    near_m: 200.0,
    crossfade_begin_m: 150.0,
    far_m: 4500.0,
    bush_range_m: 420.0,
    rock_range_m: 420.0,
};

// The renderer's mesh catalogue as the bridge packs it, captured once from a rendered Godot.
fn catalogue() -> ProductCatalogue {
    let line = include_str!("product_catalogue.txt").lines().next().unwrap();
    let hex = line.strip_prefix("C ").unwrap();
    let lanes: Vec<f32> = (0..hex.len() / 8)
        .map(|i| {
            let word = &hex[i * 8..i * 8 + 8];
            f32::from_le_bytes(std::array::from_fn(|b| {
                u8::from_str_radix(&word[b * 2..b * 2 + 2], 16).unwrap()
            }))
        })
        .collect();
    ProductCatalogue::from_lanes(&lanes).unwrap()
}

// Every float of a product by its bits, and its batches and counts as text.
fn fingerprint(product: &VegetationProduct) -> (String, Vec<Vec<u32>>) {
    let text = format!(
        "{:?} {} {:?}",
        product.batches, product.tree_count, product.canopy_box
    );
    let buffers = (0..product.buffer_count())
        .map(|i| product.buffer(i).iter().map(|v| v.to_bits()).collect())
        .collect();
    (text, buffers)
}

fn bits(values: &[f32]) -> Vec<u32> {
    values.iter().map(|v| v.to_bits()).collect()
}

// The populated fixture: two crossing streets with their sidewalks and lamps, a footpath, a
// committed field, a yard building with walls, paving and a planting area, two yards' hedges,
// brush stands and a hedge row over the generated scatter.
fn populated() -> SimCore {
    use crate::simulation::buildings::allocator::{
        BuildingSiteClient, SiteWalls, indexed_test_building,
    };
    use crate::simulation::zoning::ZoneType;
    let mut core = core();
    let cell_m = core.config.zone_cell_m;
    core.allocator.prepare_building_site_query_index(cell_m);
    let y = 20.0;
    commit_vegetation_test_road(
        &mut core,
        [Vector3::new(-300.0, y, 10.0), Vector3::new(300.0, y, 10.0)],
    );
    commit_vegetation_test_road(
        &mut core,
        [Vector3::new(40.0, y, -250.0), Vector3::new(40.0, y, 260.0)],
    );
    vegetation_test_path(
        &mut core,
        Vector2::new(-200.0, -120.0),
        Vector2::new(150.0, -60.0),
        0,
    );
    core.transit_network
        .roadbed
        .compile_dirty(&core.region_graph);
    core.precompute_road_mesh_data();
    core.allocator.field_clearance_mut().set(
        0,
        &[
            Vector2::new(-260.0, 60.0),
            Vector2::new(-160.0, 60.0),
            Vector2::new(-160.0, 160.0),
            Vector2::new(-260.0, 160.0),
        ],
    );
    let square = |a: f32, b: f32| {
        vec![
            Vector2::new(a, a + 90.0),
            Vector2::new(a, b + 90.0),
            Vector2::new(b, b + 90.0),
            Vector2::new(b, a + 90.0),
        ]
    };
    let lot = square(80.0, 110.0);
    let mut building = indexed_test_building(String::new(), ZoneType::None, 0);
    (building.center_x, building.center_y) = (95.0, 185.0);
    core.allocator.buildings.push(building);
    let house = square(85.0, 95.0);
    core.allocator.push_site_client(BuildingSiteClient {
        walls: Some(Box::new(SiteWalls::from_boxes([&house[..4]]))),
        front_dir: Default::default(),
        ramps: Default::default(),
        yard: Default::default(),
        outline: None,
        placed: false,
        // A planting area reaching past the footprint, which the snapshot must still copy.
        planting_world: vec![square(98.0, 118.0)],
        footprint_world: lot.clone(),
        lot_footprint_world: [lot[0], lot[1], lot[2], lot[3]],
        support_height_m: y,
        surfaces: vec![
            crate::simulation::buildings::allocator::BuildingSiteSurfaceClient {
                material: crate::assets::SiteSurfaceMaterial::Asphalt,
                setback: false,
                name: String::new(),
                vertices_world: square(100.0, 104.0),
            },
        ],
    });
    core.allocator.recompute_max_site_radius_m();
    core.allocator.prepare_building_site_query_index(cell_m);
    core.terrain_query_index
        .rebuild_all(&core.transit_network.roadbed, &core.allocator);
    core.allocator.pending_yards.push(square_yard(
        (1, 0),
        Vector2::new(-60.0, 200.0),
        Vector2::new(-40.0, 220.0),
    ));
    core.allocator.pending_yards.push(square_yard(
        (2, 0),
        Vector2::new(-39.0, 200.0),
        Vector2::new(-19.0, 220.0),
    ));
    publish_yards(&mut core);
    for (spot, option) in [(0, 0i64), (1, 3), (2, 8), (3, 12), (4, 21), (5, 24)] {
        let at = Vector2::new(-250.0 + spot as f32 * 95.0, -200.0 + spot as f32 * 30.0);
        for _ in 0..3 {
            paint_at(&mut core, at, 35.0, option, 0, stamp_limit(option, 35.0));
        }
    }
    // Planted trees and shrubs on and beside the yard: its lawn, walls, paving and planting.
    for (x, z, option) in [(108.0, 200.0, 0i64), (90.0, 180.0, 21), (101.0, 192.0, 21)] {
        add_at(&mut core, Vector2::new(x, z), option);
    }
    line_at(
        &mut core,
        Vector2::new(-120.0, 30.0),
        Vector2::new(-20.0, 60.0),
        18,
        0,
    );
    core.prepare_site_queries();
    core
}

// Every patch of the vegetation grids over the fixture's built area: the fine grid and the
// coarse one, with the bands alternating so both product shapes are compared.
fn requests(core: &SimCore) -> Vec<PatchRequest> {
    let layout = PatchLayout::new(core);
    let mut out = Vec::new();
    for (divisor, extent) in [(4, 8), (1, 2)] {
        let span = layout.span / divisor as f32;
        let first = ((layout.half_w - 350.0) / span).floor() as i32;
        for x in first..first + extent {
            for z in first..first + extent {
                let near = (x + z) % 2 == 0;
                out.push(PatchRequest {
                    key: [x, z, divisor],
                    origin: Vector2::new(
                        x as f32 * span - layout.half_w,
                        z as f32 * span - layout.half_h,
                    ),
                    span,
                    understory: near,
                    near_band: near,
                    caster: x % 2 == 0,
                    settings: SETTINGS,
                });
            }
        }
    }
    out
}

fn snapshot(core: &mut SimCore, request: &PatchRequest) -> VegetationPatchInputs {
    VegetationPatchInputs::take(core, request.origin, request.span).expect("inputs ready")
}

#[test]
fn snapshot_queries_equal_live_queries_bitwise_on_a_populated_fixture() {
    let mut core = populated();
    let catalogue = catalogue();
    let (mut plants, mut runs_seen) = (0, 0);
    for request in requests(&core) {
        let inputs = snapshot(&mut core, &request);
        let (origin, span) = (request.origin, request.span);
        let live = decorative_tree_patch(&core, origin, span, request.understory);
        let copied = decorative_tree_patch(&inputs, origin, span, request.understory);
        assert_eq!(
            bits(&live),
            bits(&copied),
            "placements of {:?}",
            request.key
        );
        plants += live.len() / 6;
        let margin = STAND_RADIUS_TEXELS as f32 * land_cover::TEXEL_M;
        let cover = |world: &dyn Fn(Vector2, f32) -> Coverage| {
            world(origin - Vector2::splat(margin), span + 2.0 * margin)
                .stand_parts(STAND_RADIUS_TEXELS)
        };
        assert_eq!(
            cover(&|o, s| Coverage::build(&core, o, s)),
            cover(&|o, s| Coverage::build(&inputs, o, s)),
            "stand cover of {:?}",
            request.key
        );
        let live_runs = hedge_runs::hedge_runs(&core, origin, span);
        assert_eq!(
            bits(&live_runs),
            bits(&hedge_runs::hedge_runs(&inputs, origin, span)),
            "hedge runs of {:?}",
            request.key
        );
        runs_seen += live_runs.len() / 7;
        let (mut a, mut b) = (VegetationProduct::default(), VegetationProduct::default());
        prepare_patch(&core, &request, &catalogue, &mut a);
        prepare_patch(&inputs, &request, &catalogue, &mut b);
        assert_eq!(
            fingerprint(&a),
            fingerprint(&b),
            "product of {:?}",
            request.key
        );
    }
    // The fixture exercises what it claims to.
    assert!(
        plants > 2000 && runs_seen > 4,
        "{plants} plants, {runs_seen} hedge runs"
    );
}

// `RENDER-136`: the renderer draws an area from one 128 m patch or from four 64 m ones.
#[test]
fn a_patch_holds_the_plants_and_rocks_of_the_four_over_its_area() {
    let core = populated();
    let layout = PatchLayout::new(&core);
    let span = layout.span / 4.0;
    let first = ((layout.half_w - 350.0) / span).floor() as i32;
    let plants = |origin: Vector2, span: f32| -> Vec<[u32; 6]> {
        let placements = decorative_tree_patch(&core, origin, span, true);
        placements.as_chunks::<6>().0.iter().map(|plant| plant.map(f32::to_bits)).collect()
    };
    let mut seen = 0;
    for (x, z) in (first..first + 8).flat_map(|x| (first..first + 8).map(move |z| (x, z))) {
        let at = |x: i32, z: i32, span: f32| {
            Vector2::new(x as f32 * span - layout.half_w, z as f32 * span - layout.half_h)
        };
        let mut whole = plants(at(x, z, span), span);
        let half = span * 0.5;
        let mut parts: Vec<[u32; 6]> = (0..4)
            .flat_map(|i| plants(at(x * 2 + i / 2, z * 2 + i % 2, half), half))
            .collect();
        whole.sort_unstable();
        parts.sort_unstable();
        assert_eq!(whole, parts, "patch {x}, {z}");
        seen += whole.len();
    }
    assert!(seen > 2000, "{seen} plants");
}

// `ECON-51` round PT-4c: an extraction area over the generated scatter and across the patches'
// lines hides the same plants from the core and from a snapshot, and none outside it.
#[test]
fn an_extraction_area_hides_the_same_plants_live_and_in_a_snapshot() {
    let mut core = populated();
    let (low, high) = (Vector2::new(-190.0, -290.0), Vector2::new(20.0, -140.0));
    // World positions of the plants the live core draws, one list a patch.
    let placed = |core: &SimCore| -> Vec<Vec<f32>> {
        (requests(core).iter())
            .map(|r| decorative_tree_patch(core, r.origin, r.span, r.understory))
            .collect()
    };
    let inside = |plant: &[f32; 6], by: f32| {
        plant[0] > low.x - by
            && plant[0] < high.x + by
            && plant[2] > low.y - by
            && plant[2] < high.y + by
    };
    let before = placed(&core);
    core.allocator.extraction_clearance_mut().set(
        1,
        &[low, Vector2::new(high.x, low.y), high, Vector2::new(low.x, high.y)],
    );
    let after = placed(&core);
    let mut hidden = 0;
    for ((request, was), now) in requests(&core).iter().zip(&before).zip(&after) {
        let inputs = snapshot(&mut core, request);
        let copied = decorative_tree_patch(&inputs, request.origin, request.span, request.understory);
        assert_eq!(bits(now), bits(&copied), "placements of {:?}", request.key);
        let (was, now) = (was.as_chunks::<6>().0, now.as_chunks::<6>().0);
        assert!(now.iter().all(|plant| !inside(plant, 0.0)));
        // Beyond the largest clearance footprint every plant stays, bitwise.
        let outside = |plants: &[[f32; 6]]| -> Vec<u32> {
            (plants.iter())
                .filter(|plant| !inside(plant, CANOPY_CLEAR_RADIUS_M))
                .flat_map(|plant| bits(plant))
                .collect()
        };
        assert_eq!(outside(was), outside(now), "outside, {:?}", request.key);
        hidden += was.len() - now.len();
    }
    assert!(hidden > 100, "{hidden} plants hidden");
}

// Lands the products of `requests` in `order` and returns each key's delivered product.
fn delivered(
    products: &[VegetationProduct],
    requests: &[PatchRequest],
    order: &[usize],
) -> BTreeMap<[i32; 3], (String, Vec<Vec<u32>>)> {
    let mut jobs = VegetationJobs::default();
    jobs.set_catalogue(catalogue());
    let serials: Vec<u64> = requests
        .iter()
        .map(|request| jobs.start(request.key).unwrap().0)
        .collect();
    for &i in order {
        jobs.land(requests[i].key, serials[i], products[i].clone());
    }
    let mut out = BTreeMap::new();
    while let Some(result) = jobs.poll() {
        assert!(out.insert(result.key, fingerprint(&result.product)).is_none());
        drop(jobs.recycle(result.product));
    }
    assert_eq!(jobs.in_flight(), 0);
    out
}

#[test]
fn shuffled_completion_delivers_the_same_products() {
    let mut core = populated();
    let catalogue = catalogue();
    let requests: Vec<_> = requests(&core).into_iter().take(24).collect();
    let products: Vec<VegetationProduct> = requests
        .iter()
        .map(|request| {
            let inputs = snapshot(&mut core, request);
            let mut product = VegetationProduct::default();
            prepare_patch(&inputs, request, &catalogue, &mut product);
            product
        })
        .collect();
    let forward: Vec<usize> = (0..requests.len()).collect();
    let expected = delivered(&products, &requests, &forward);
    assert_eq!(expected.len(), requests.len());
    let mut order = forward.clone();
    // A fixed LCG permutation, three times: deterministic, and far from either end's order.
    let mut state = 0x2545_f491_u64;
    for _ in 0..3 {
        for i in (1..order.len()).rev() {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            order.swap(i, (state >> 33) as usize % (i + 1));
        }
        assert_eq!(delivered(&products, &requests, &order), expected);
    }
    order.reverse();
    assert_eq!(delivered(&products, &requests, &order), expected);
}

#[test]
fn a_stale_request_is_never_delivered() {
    let mut jobs = VegetationJobs::default();
    jobs.set_catalogue(catalogue());
    let marked = |count: i64| {
        let mut product = VegetationProduct::default();
        product.tree_count = count;
        product
    };
    let key = [3, 4, 4];
    let old = jobs.start(key).unwrap().0;
    let new = jobs.start(key).unwrap().0;
    // The newer request lands first and the older after it: only the newer is delivered.
    jobs.land(key, new, marked(2));
    jobs.land(key, old, marked(1));
    let result = jobs.poll().unwrap();
    assert_eq!(
        (result.serial, result.product.tree_count),
        (new, 2)
    );
    assert!(
        jobs.poll().is_none(),
        "the older request's product is dropped"
    );
    // A cancelled request and a cleared one are dropped too; a live one after them is delivered.
    let cancelled = jobs.start([1, 1, 1]).unwrap().0;
    jobs.cancel([1, 1, 1]);
    let cleared = jobs.start([2, 2, 1]).unwrap().0;
    jobs.clear();
    let live = jobs.start([5, 5, 1]).unwrap().0;
    jobs.land([1, 1, 1], cancelled, marked(3));
    jobs.land([2, 2, 1], cleared, marked(4));
    jobs.land([5, 5, 1], live, marked(5));
    let result = jobs.poll().unwrap();
    assert_eq!((result.key, result.serial, result.product.tree_count), ([5, 5, 1], live, 5));
    assert!(jobs.poll().is_none());
    assert_eq!(jobs.in_flight(), 0);
}

// Each fine patch's placements from a snapshot, and each terrain patch's two generations.
// Placements by fine patch, and the two generations by terrain patch.
type EditState = (
    BTreeMap<[i32; 3], Vec<u32>>,
    BTreeMap<(i32, i32), (u64, u64)>,
);

fn state(core: &mut SimCore) -> EditState {
    let mut placements = BTreeMap::new();
    let mut generations = BTreeMap::new();
    for request in requests(core).into_iter().filter(|r| r.key[2] == 4) {
        let inputs = snapshot(core, &request);
        let scatter = decorative_tree_patch(&inputs, request.origin, request.span, true);
        placements.insert(request.key, bits(&scatter));
        let owner = (request.key[0] / 4, request.key[1] / 4);
        generations.entry(owner).or_insert_with(|| {
            (
                core.terrain_payload_generation_for_patch(owner.0 as usize, owner.1 as usize),
                core.vegetation_edits
                    .patch_generation(pack_patch_key(owner.0, owner.1)),
            )
        });
    }
    (placements, generations)
}

// After `edit`: every fine patch whose placements changed has an owner whose generations moved
// (no stale patch). With `reach`, every owner whose generations moved also lies within it of
// `at` (no far patch is rebuilt). Returns how many patches changed.
fn check_edit(
    core: &mut SimCore,
    at: Vector2,
    reach: Option<f32>,
    edit: impl FnOnce(&mut SimCore),
) -> usize {
    let (before, generations) = state(core);
    edit(core);
    core.prepare_site_queries();
    let (after, moved_generations) = state(core);
    let moved: BTreeSet<(i32, i32)> = generations
        .iter()
        .filter(|(owner, pair)| moved_generations[*owner] != **pair)
        .map(|(owner, _)| *owner)
        .collect();
    let layout = PatchLayout::new(core);
    for owner in moved.iter().filter(|_| reach.is_some()) {
        let low = Vector2::new(
            owner.0 as f32 * layout.span - layout.half_w,
            owner.1 as f32 * layout.span - layout.half_h,
        );
        let nearest = at.clamp(low, low + Vector2::splat(layout.span));
        assert!(
            nearest.distance_to(at) <= reach.unwrap(),
            "owner {owner:?} invalidated {} m from the edit",
            nearest.distance_to(at)
        );
    }
    let mut changed = 0;
    for (key, placements) in &before {
        if after[key] != *placements {
            changed += 1;
            let owner = (key[0] / 4, key[1] / 4);
            assert!(
                moved.contains(&owner),
                "patch {key:?} changed without an invalidation"
            );
        }
    }
    changed
}

#[test]
fn brush_road_commit_and_undo_invalidate_exactly_the_touched_patches() {
    let mut core = populated();
    // A brush stroke moves the vegetation revision of exactly the patches it edits.
    let brush_at = Vector2::new(-150.0, -150.0);
    let painted = check_edit(&mut core, brush_at, Some(40.0), |core| {
        paint_at(core, brush_at, 30.0, 0, 7, stamp_limit(0, 30.0));
    });
    assert!(painted > 0, "the brush changed some patch");
    // A road edit moves terrain payload generations, which the terrain's own publication
    // decides and may move world-wide (`terrain_payload_global_generation`): only the
    // no-stale-patch half is the vegetation's to hold.
    let road_at = Vector2::new(-100.0, 230.0);
    let committed = check_edit(&mut core, road_at, None, |core| {
        commit_vegetation_test_road(
            core,
            [
                Vector3::new(-300.0, 20.0, 230.0),
                Vector3::new(100.0, 20.0, 230.0),
            ],
        );
    });
    assert!(committed > 0, "the road cleared some patch");
    let undone = check_edit(&mut core, road_at, None, |core| {
        assert!(core.undo_action_internal());
        core.precompute_road_mesh_data();
    });
    assert!(undone > 0, "the undo restored some patch");
}

// Every patch of both grids over the whole world, both band shapes alternating.
fn world_requests(core: &SimCore) -> Vec<PatchRequest> {
    let layout = PatchLayout::new(core);
    let mut out = Vec::new();
    for divisor in [4, 1] {
        let span = layout.span / divisor as f32;
        let count = ((layout.half_w * 2.0) / span).ceil() as i32;
        for x in 0..count {
            for z in 0..count {
                let near = (x + z) % 2 == 0;
                out.push(PatchRequest {
                    key: [x, z, divisor],
                    origin: Vector2::new(
                        x as f32 * span - layout.half_w,
                        z as f32 * span - layout.half_h,
                    ),
                    span,
                    understory: near,
                    near_band: near,
                    caster: true,
                    settings: SETTINGS,
                });
            }
        }
    }
    out
}

fn percentile(values: &mut [f64], q: f64) -> f64 {
    values.sort_by(f64::total_cmp);
    values[((values.len() - 1) as f64 * q).round() as usize]
}

// `RENDER-32-D` on a saved city (`METRUM_VEG_SAVE`, e.g. the timing cache's 30k city; without
// it the 2040 m generated forest of the product goldens): every patch of both grids from a
// snapshot equals the live query bitwise, and what a snapshot and a worker's query cost a patch.
// Release: `cargo test --release --lib vegetation_snapshot_on_a_saved_city -- --ignored --nocapture`.
#[test]
#[ignore = "manual: a saved city's every patch, live against snapshot, with per-patch costs"]
fn vegetation_snapshot_on_a_saved_city() {
    use std::time::Instant;
    let mut core = match std::env::var("METRUM_VEG_SAVE") {
        Ok(path) => {
            let mut core = SimCore::new(crate::simulation::core::config::WorldConfig::new(
                2048.0, 2048.0, 40.0, 10.0,
            ));
            crate::nodes::sim::core::install_bootstrap_assets(&mut core);
            core.load_game_internal(&path).unwrap();
            core.precompute_road_mesh_data();
            core
        }
        Err(_) => {
            let mut core = crate::nodes::simulation_node::fixtures::vegetation_test_core(Default::default());
            core.create_blank_world_internal(2048.0, 2048.0, 8.0, 400.0)
                .unwrap();
            core
        }
    };
    core.prepare_site_queries();
    let catalogue = catalogue();
    let (mut take_ms, mut query_ms, mut live_ms) = (Vec::new(), Vec::new(), Vec::new());
    let mut plants = 0;
    for request in world_requests(&core) {
        let start = Instant::now();
        let inputs = snapshot(&mut core, &request);
        take_ms.push(start.elapsed().as_secs_f64() * 1e3);
        let mut copied = VegetationProduct::default();
        let start = Instant::now();
        prepare_patch(&inputs, &request, &catalogue, &mut copied);
        query_ms.push(start.elapsed().as_secs_f64() * 1e3);
        let mut live = VegetationProduct::default();
        let start = Instant::now();
        prepare_patch(&core, &request, &catalogue, &mut live);
        live_ms.push(start.elapsed().as_secs_f64() * 1e3);
        assert_eq!(
            fingerprint(&live),
            fingerprint(&copied),
            "patch {:?}",
            request.key
        );
        plants += live.tree_count;
    }
    let patches = take_ms.len();
    let total = |v: &[f64]| v.iter().sum::<f64>();
    let (take_total, query_total, live_total) =
        (total(&take_ms), total(&query_ms), total(&live_ms));
    println!(
        "patches {patches} plants {plants}; snapshot take p50 {:.3} max {:.3} total {:.1} ms; \
         snapshot query+product p50 {:.3} max {:.3} total {:.1} ms; live p50 {:.3} max {:.3} \
         total {:.1} ms",
        percentile(&mut take_ms, 0.5),
        percentile(&mut take_ms, 1.0),
        take_total,
        percentile(&mut query_ms, 0.5),
        percentile(&mut query_ms, 1.0),
        query_total,
        percentile(&mut live_ms, 0.5),
        percentile(&mut live_ms, 1.0),
        live_total,
    );
}

// The forest floor channels (`VEG-52`) against references built here: R the crown cover; G the
// stand mean of a build four texels wider still, so a patch's border texels average real
// neighbours and not the clamped grid edge, from its exact sums; B the open-canopy share of the
// nine jittered taps; A the exposed bedrock at the texel centre (`VEG-48`).
// Returns how many texels lie on an open-canopy border (B strictly between 0 and 1).
fn assert_floor_channels(
    core: &SimCore,
    origin: Vector2,
    span: f32,
    crowns: &[u8],
    floor: &[u8],
) -> usize {
    assert_eq!(floor.len(), crowns.len() * land_cover::FLOOR_CHANNELS);
    let wide = land_cover::FLOOR_BORDER_TEXELS + 4;
    let coverage = Coverage::build_bordered(core, origin, span, wide);
    let (_, width, _, _) = coverage.stand_parts(STAND_RADIUS_TEXELS);
    let stand = coverage.stand_sums(STAND_RADIUS_TEXELS);
    let side = width - 2 * (wide - 1);
    let biomes = core.biome_map();
    let (texels, _) = floor.as_chunks::<{ land_cover::FLOOR_CHANNELS }>();
    for (i, texel) in texels.iter().enumerate() {
        let (x, z) = (i % side, i / side);
        assert_eq!(texel[0], crowns[i]);
        let (filled, capacity) = stand[(z + wide - 1) * width + x + wide - 1];
        assert_eq!(capacity, 25 * 64, "a full square at {x},{z}");
        assert_eq!(
            texel[1],
            ((filled as f32 / 1600.0).sqrt() * 255.0).round() as u8,
            "stand at {x},{z}"
        );
        let centre =
            origin + (Vector2::new(x as f32, z as f32) - Vector2::splat(0.5)) * land_cover::TEXEL_M;
        assert_eq!(
            texel[3],
            (biomes.exposure_at(centre.x, centre.y) * 255.0).round() as u8,
            "the exposed bedrock at {x},{z}"
        );
        let open = (0..9)
            .filter(|&tap| {
                let at =
                    centre + Vector2::new((tap % 3) as f32 - 1.0, (tap / 3) as f32 - 1.0) * 12.0;
                let jitter = Vector2::new(
                    (at.x * 0.31 + (at.y * 0.23).sin() * 2.0).sin(),
                    (at.y * 0.29 + (at.x * 0.19).sin() * 2.0).cos(),
                );
                // Round relative to the native sample origin, independently of class_at.
                let (ox, oz) = biomes.origin();
                let first = Vector2::new(ox, oz);
                let cell = biomes.cell_m();
                let sample = first + ((at + jitter * 3.5 - first) / cell).round() * cell;
                matches!(
                    biomes.biome_at(sample.x, sample.y).primary,
                    Biome::DryHeathForest | Biome::Lakeshore | Biome::Esker | Biome::Water
                )
            })
            .count() as u32;
        assert_eq!(
            u32::from(texel[2]),
            (open * 255 + 4) / 9,
            "open share at {x},{z}"
        );
    }
    texels
        .iter()
        .filter(|texel| texel[2] > 0 && texel[2] < 255)
        .count()
}

// What a forest floor chunk reads on the background pool (`RENDER-155`) is what the live core
// answers, bit for bit: every near and far chunk about the fixture's roads, yard, field and
// stands, with a pond, its bank and bare rock.
#[test]
fn a_floor_reading_from_the_snapshot_equals_the_live_core() {
    use super::floor_readings::{FloorInputs, FloorReading, FloorRequest};
    use crate::nodes::simulation_node::biome_api::floor::FloorBlend;
    let mut core = populated();
    let (gx, gz) = core.watermap.world_to_grid_cell_clamped(-70.0, -40.0);
    let (last_x, _) = core.watermap.world_to_grid_cell_clamped(1.0e6, 1.0e6);
    let mut depth = core.watermap.clone_baseline_depth_dense();
    for z in gz - 2..=gz + 2 {
        for x in gx - 2..=gx + 2 {
            depth[z * (last_x + 1) + x] = 0.6;
        }
        core.heightmap.set_height(gx + 3, z, core.heightmap.get_height(gx + 2, z) + 2.0);
    }
    core.watermap.replace_baseline_depth_from_dense(&depth).unwrap();
    let (w, h) = core.biome_map.grid_dimensions();
    let bare: Vec<u8> = (0..w * h).map(|i| if i % w > w / 2 { 255 } else { 0 }).collect();
    Arc::make_mut(&mut core.biome_map).replace_exposure_from_dense(&bare).unwrap();
    let lake: Vec<_> = (0..w * h)
        .map(|i| (i % w, i / w))
        .filter(|&(x, z)| {
            let (sx, sz) = core.biome_map.sample_position(x, z);
            (sx + 70.0).hypot(sz + 40.0) < 24.0
        })
        .map(|(x, z)| (x, z, Biome::Water as u8))
        .collect();
    Arc::make_mut(&mut core.biome_map).write_samples(&lake);
    drop(core.build_snapshot());
    core.prepare_site_queries();
    let (mut cache, queries) = (Default::default(), core.frame_queries().clone());
    let (mut closed, mut stones, mut wet, mut thinned, mut beds) = (0, 0, 0, 0, 0);
    for (span, step, extent) in [(24.0, 1.0, 13), (96.0, 1.5, 3)] {
        for at in 0..4 * extent * extent {
            let (x, z) = (at % (2 * extent) - extent, at / (2 * extent) - extent);
            let origin = Vector2::new(x as f32, z as f32) * span;
            let request = FloorRequest::new(origin, span, step, 11.5).unwrap();
            let inputs = FloorInputs::take(&mut core, &request).expect("inputs ready");
            let read = FloorReading::read(&inputs, &queries, &mut cache, &request);
            let live = live_floor_lattice(&core, origin, span, step);
            let lattice = &read.lattice;
            assert_eq!(lattice.n, live.n);
            assert_eq!(bits(&lattice.heights), bits(&live.heights), "{origin} {span}");
            assert_eq!(lattice.open, live.open, "{origin} {span}");
            assert_eq!(lattice.margin, live.margin, "{origin} {span}");
            assert_eq!(bits(&lattice.water_depth), bits(&live.water_depth), "{origin} {span}");
            assert_eq!(bits(&lattice.water_level), bits(&live.water_level), "{origin} {span}");
            let field =
                Coverage::build_bordered(&core, origin, span, land_cover::FLOOR_BORDER_TEXELS);
            assert_eq!(read.field_bytes, field.floor_bytes(core.biome_map()), "{origin} {span}");
            assert_eq!(read.base, FloorBase::read(&core.heightmap, origin, span), "{origin} {span}");
            let padded = |by: f32| {
                Rect2::new(origin - Vector2::splat(by), Vector2::splat(span + 2.0 * by))
            };
            let (bounds, ..) = rect_texel_grid(padded(11.5)).unwrap();
            let blend = FloorBlend::read(core.biome_map(), bounds);
            assert_eq!(read.blend, blend, "{origin} {span}");
            let plants = blend.as_ref().is_some_and(FloorBlend::wet).then(|| {
                let mut fresh = Default::default();
                WaterPlantGrid::read(&queries, core.biome_map(), &mut fresh, padded(land_cover::TEXEL_M))
            });
            assert_eq!(read.plants, plants.flatten(), "{origin} {span}");
            beds += usize::from(read.plants.is_some());
            closed += live.open.iter().filter(|&&o| o == 0).count();
            stones += live.open.iter().filter(|&&o| o == 2).count();
            wet += live.water_depth.iter().filter(|&&d| d > 0.0).count();
            thinned += live.margin.iter().filter(|&&m| m > 0 && m < 255).count();
        }
    }
    assert!(closed > 0 && stones > 0 && wet > 0 && thinned > 0, "{closed} {stones} {wet} {thinned}");
    assert!(beds > 0);
}

// The 3D floor's chunk field (`take_floor_reading`) holds the patch's land cover bytes at
// every texel the two share, so the floor's plants and the terrain's floor colour read one field:
// a 24 m chunk at the patch's corner and one straddling its far edge.
fn assert_chunk_field_matches(core: &SimCore, origin: Vector2, span: f32, patch: &[u8]) {
    let texel = land_cover::TEXEL_M;
    let side = (span / texel).round() as usize + 2;
    let biomes = core.biome_map();
    for chunk in [origin, origin + Vector2::splat(span - 16.0)] {
        let field = Coverage::build_bordered(core, chunk, 24.0, land_cover::FLOOR_BORDER_TEXELS)
            .floor_bytes(biomes);
        // Both grids start one texel before their square's world-aligned corner.
        let first = ((chunk - origin) / texel).round();
        let width = (24.0 / texel) as usize + 2;
        let channels = land_cover::FLOOR_CHANNELS;
        for (i, values) in field
            .as_chunks::<{ land_cover::FLOOR_CHANNELS }>()
            .0
            .iter()
            .enumerate()
        {
            let x = first.x as i64 + (i % width) as i64;
            let z = first.y as i64 + (i / width) as i64;
            if x < 0 || z < 0 || x as usize >= side || z as usize >= side {
                continue;
            }
            let at = (z as usize * side + x as usize) * channels;
            assert_eq!(
                values,
                &patch[at..at + channels],
                "chunk {chunk:?} texel {x},{z}"
            );
        }
    }
}

// A terrain patch's land cover built on the payload worker (`RENDER-32-M`) is the main-thread
// query's, texel for texel, on every patch of the populated fixture.
#[test]
fn terrain_land_cover_from_the_payload_snapshot_equals_the_live_query() {
    let mut core = populated();
    // A dry heath stand on the mesic fixture, so the open-canopy share has a border to measure.
    core.paint_biome_internal(
        Vector2::new(40.0, 40.0),
        60.0,
        Biome::DryHeathForest as u8,
        1,
    )
    .unwrap();
    core.end_biome_stroke_internal();
    let layout = super::PatchLayout::new(&core);
    let (cols, rows) = (
        (layout.half_w * 2.0 / layout.span).ceil() as i32,
        (layout.half_h * 2.0 / layout.span).ceil() as i32,
    );
    let (mut covered, mut borders) = (0, 0);
    for z in 0..rows {
        for x in 0..cols {
            let key = Vector2i::new(x, z);
            let mut prepared = super::PatchLandCover::take(&mut core, key).expect("inputs ready");
            prepared.bake();
            let origin = Vector2::new(
                x as f32 * layout.span - layout.half_w,
                z as f32 * layout.span - layout.half_h,
            );
            core.prepare_site_queries();
            let live = Coverage::build(&core, origin, layout.span).bytes();
            assert_eq!(prepared.coverage_bytes(), live, "land cover of {key:?}");
            covered += live.iter().filter(|&&byte| byte > 0).count();
            borders +=
                assert_floor_channels(&core, origin, layout.span, &live, prepared.floor_bytes());
            assert_chunk_field_matches(&core, origin, layout.span, prepared.floor_bytes());
        }
    }
    assert!(covered > 100, "{covered} covered texels");
    assert!(borders > 20, "{borders} texels on the heath stand's border");
    assert!(super::PatchLandCover::take(&mut core, Vector2i::new(cols, 0)).is_none());
}

// The land cover jobs' path (`RENDER-40`: request, the snapshot taker under `try_lock`, the bake
// off the core, the poll against the published revisions) hands over the main-thread query's land
// cover, texel for texel and revision for revision, on every patch of the populated fixture; a
// result made stale by an edit after its take goes back to wait, and one taken after an edit
// not yet published waits for the publication.
#[test]
fn terrain_land_cover_from_the_jobs_equals_the_live_query_and_follows_publications() {
    use super::land_cover_jobs::take_and_bake;
    use std::sync::{Arc, Mutex};
    let core = Arc::new(Mutex::new(populated()));
    let publish = |core: &Mutex<SimCore>| {
        let mut core = core.lock().unwrap();
        core.refresh_frame_queries();
        core.frame_queries().clone()
    };
    let layout = super::PatchLayout::new(&core.lock().unwrap());
    let (cols, rows) = (
        (layout.half_w * 2.0 / layout.span).ceil() as i32,
        (layout.half_h * 2.0 / layout.span).ceil() as i32,
    );
    let keys: Vec<_> = (0..rows)
        .flat_map(|z| (0..cols).map(move |x| Vector2i::new(x, z)))
        .collect();
    let mut jobs = LandCoverJobs::default();
    for &key in &keys {
        assert!(jobs.request(key));
    }
    // Outside the world: the request ends unanswered instead of waiting forever.
    assert!(jobs.request(Vector2i::new(cols, 0)));
    let published = publish(&core);
    let (world, batch) = jobs.start().unwrap();
    assert!(!jobs.land(take_and_bake(&core, world, batch)));
    let mut delivered = jobs.deliver(&published, usize::MAX);
    assert_eq!(delivered.len(), keys.len());
    delivered.sort_by_key(|(key, _)| (key.y, key.x));
    let mut covered = 0;
    {
        let mut core = core.lock().unwrap();
        core.prepare_site_queries();
        for (key, cover) in &delivered {
            let origin = layout.origin(*key).unwrap();
            let live = Coverage::build(&*core, origin, layout.span).bytes();
            assert_eq!(cover.coverage_bytes(), live, "land cover of {key:?}");
            assert_eq!(*cover.generations(), land_cover::generations(&core, *key));
            covered += live.iter().filter(|&&byte| byte > 0).count();
        }
    }
    assert!(covered > 100, "{covered} covered texels");
    assert_eq!(jobs.asked(), 1, "only the outside key is still asked");

    // Behind: taken, then an edit is published before the poll.
    // Open ground clear of the fixture's streets, path and yards.
    let centre = Vector2::new(-150.0, -30.0);
    let key = Vector2i::new(
        ((centre.x + layout.half_w) / layout.span).floor() as i32,
        ((centre.y + layout.half_h) / layout.span).floor() as i32,
    );
    let mut jobs = LandCoverJobs::default();
    jobs.request(key);
    let (world, batch) = jobs.start().unwrap();
    jobs.land(take_and_bake(&core, world, batch));
    assert!(remove_at(&mut core.lock().unwrap(), centre, 30.0, 0) > 0);
    let published = publish(&core);
    assert!(jobs.deliver(&published, usize::MAX).is_empty());
    let (world, batch) = jobs.start().expect("the stale key waits again");
    assert_eq!(batch, [key]);
    // Ahead: taken after an edit no publication carries yet; delivered once one does.
    assert!(add_at(&mut core.lock().unwrap(), centre, 0));
    jobs.land(take_and_bake(&core, world, batch));
    assert!(jobs.deliver(&published, usize::MAX).is_empty());
    assert!(jobs.start().is_none(), "an ahead result is held, not taken again");
    let published = publish(&core);
    let delivered = jobs.deliver(&published, usize::MAX);
    assert_eq!(delivered.len(), 1);
    let mut live_core = core.lock().unwrap();
    live_core.prepare_site_queries();
    let live = Coverage::build(&*live_core, layout.origin(key).unwrap(), layout.span).bytes();
    assert_eq!(delivered[0].1.coverage_bytes(), live);
    assert_eq!(jobs.asked(), 0);
}
