// SPDX-License-Identifier: GPL-3.0-or-later

//! Garden plants in the vegetation product and layer (`VEG-41`): each garden variant's own range,
//! the box of its plants, and the per-variant choice between the merged tiers and the far mesh as
//! the camera travels. The shipped catalogue has no garden member yet, so these name three bush
//! variants from 18 on garden plants through the rules and catalogue lanes, which is all the
//! product and the layer read.

use super::*;
use crate::nodes::sim::render::stream::backend::recorder::Recorder;
use crate::nodes::sim::render::stream::schedule::STREAM_BUDGET_US;
use crate::nodes::sim::render::vegetation_product::{
    PLACEMENT_STRIDE, ProductCatalogue, ProductInputs, ProductSettings, build_product,
};
use std::cell::Cell;

const RULES: VegetationRules = VegetationRules {
    near_detail_m: 45.0,
    detail_fade_m: 10.0,
    shadow_handover_m: 60.0,
    landscape_first_variant: 6,
};
const RULE_LANES: [f64; 4] = [45.0, 10.0, 60.0, 6.0];
const GARDEN_FIRST: u8 = 18;
// Detail distances and range ends of the three garden variants.
const REACH_M: [f64; 3] = [10.0, 30.0, 50.0];
const RANGE_M: [f32; 3] = [100.0, 200.0, 300.0];
const SETTINGS: ProductSettings = ProductSettings {
    density: 1.0,
    near_m: 200.0,
    crossfade_begin_m: 150.0,
    far_m: 4500.0,
    bush_range_m: 420.0,
    rock_range_m: 420.0,
};

fn catalogue(garden: bool) -> ProductCatalogue {
    let mut lanes = Vec::new();
    for &variants in &VARIANT_COUNTS[..2] {
        lanes.push(0.0);
        for _ in 0..variants {
            lanes.extend_from_slice(&[-0.5, 0.0, -0.5, 1.0, 1.0, 1.0]);
        }
    }
    if garden {
        lanes.extend_from_slice(&[f32::from(GARDEN_FIRST), 3.0]);
        lanes.extend_from_slice(&RANGE_M);
    }
    ProductCatalogue::from_lanes(&lanes).unwrap()
}

// The catalogue with the members' far lanes (round V41b): variant 19 a tree whose far tier takes
// over at 350 m and is last drawn at 1,500 m, the others without one; every member's merged mesh
// a 2 m box on its foot.
fn far_catalogue() -> ProductCatalogue {
    let mut lanes = Vec::new();
    for &variants in &VARIANT_COUNTS[..2] {
        lanes.push(0.0);
        for _ in 0..variants {
            lanes.extend_from_slice(&[-0.5, 0.0, -0.5, 1.0, 1.0, 1.0]);
        }
    }
    lanes.extend_from_slice(&[f32::from(GARDEN_FIRST), 3.0]);
    lanes.extend_from_slice(&RANGE_M);
    for far in [[0.0, 0.0], [350.0, 1500.0], [0.0, 0.0]] {
        lanes.extend_from_slice(&far);
        lanes.extend_from_slice(&[-1.0, 0.0, -1.0, 2.0, 2.0, 2.0]);
    }
    ProductCatalogue::from_lanes(&lanes).unwrap()
}

// A conifer, a ground plant and four plants of garden variant 19 at 20..23 m along x.
fn garden_product(catalogue: &ProductCatalogue) -> VegetationProduct {
    garden_product_in(catalogue, true)
}

// The same in a patch with or without the near band.
fn garden_product_in(catalogue: &ProductCatalogue, near_band: bool) -> VegetationProduct {
    let mut data = Vec::new();
    let mut push = |x: f32, species: u8, pin: u8| {
        let record: [f32; PLACEMENT_STRIDE] = [x, 1.0, 40.0, 0.3, 1.0, f32::from(pin << 2 | species)];
        data.extend_from_slice(&record);
    };
    push(5.0, 0, 0);
    push(8.0, 2, 1);
    for i in 0..4 {
        push(20.0 + i as f32, 2, GARDEN_FIRST + 2);
    }
    let inputs = ProductInputs {
        placements: &data,
        cover: None,
        runs: &[],
        origin: [0.0, 0.0],
        span: f32::INFINITY,
        near_band,
        caster: true,
        settings: SETTINGS,
    };
    let mut out = VegetationProduct::default();
    build_product(&inputs, catalogue, &mut out);
    out
}

struct StepClock(Cell<f64>);

impl Clock for StepClock {
    fn now_us(&self) -> f64 {
        let now = self.0.get();
        self.0.set(now + 1.0);
        now
    }
}

fn frame(layer: &mut VegetationLayer, backend: &mut Recorder) {
    let mut budget = FrameBudget::new(STREAM_BUDGET_US);
    layer.refresh(backend);
    layer.install(backend, &mut budget, &StepClock(Cell::new(0.0)), &|_, _| false, true);
    layer.take_spent().for_each(drop);
    layer.clear_events();
}

#[test]
fn garden_lanes_are_optional_and_checked() {
    let rules = GardenRules::from_lanes(&RULE_LANES).unwrap();
    assert_eq!(rules, GardenRules::default());
    assert_eq!(rules.reach(BUSH, 20), None);
    let mut lanes = RULE_LANES.to_vec();
    lanes.extend_from_slice(&[f64::from(GARDEN_FIRST), 10.0, 0.0, 30.0, 12.0, 50.0, 0.0]);
    let rules = GardenRules::from_lanes(&lanes).unwrap();
    assert_eq!(rules.reach(BUSH, 17), None);
    assert_eq!(rules.reach(BUSH, 19), Some((30.0, 12.0)));
    assert_eq!(rules.reach(ROCK, 19), None);
    // A reach without its middle distance is malformed, and so are more pairs than variants.
    assert_eq!(GardenRules::from_lanes(&lanes[..lanes.len() - 1]), None);
    lanes.extend_from_slice(&[0.0; 2 * GARDEN_VARIANTS_MAX]);
    assert_eq!(GardenRules::from_lanes(&lanes), None);
    // The product's catalogue: no garden lanes, or exactly first, count and ranges.
    let mut base = Vec::new();
    for &variants in &VARIANT_COUNTS[..2] {
        base.push(0.0f32);
        base.extend(std::iter::repeat_n(0.0, variants * 6));
    }
    assert!(ProductCatalogue::from_lanes(&base).is_some());
    base.extend_from_slice(&[18.0, 2.0, 100.0]);
    assert!(ProductCatalogue::from_lanes(&base).is_none());
    // Round V41b: the ranges alone, or followed by eight far lanes a member, nothing between.
    base.push(100.0);
    assert!(ProductCatalogue::from_lanes(&base).is_some());
    base.extend_from_slice(&[0.0; 8]);
    assert!(ProductCatalogue::from_lanes(&base).is_none());
    base.extend_from_slice(&[0.0; 8]);
    assert!(ProductCatalogue::from_lanes(&base).is_some());
}

/// Round V41b: a garden tree member's far tier is a batch of its own on its near batch's buffer
/// (the same records), in a patch with the near band and without it; it draws from where the
/// near batch's last tier hands over (less the plants' reach from the batch box's centre) to the
/// member's 2 px distance (plus that reach); the near batch measures from the same box and keeps
/// its range end past that reach; a patch beyond the near band draws its garden plants, after
/// everything it drew before, which is unchanged; a member without a far tier gets none.
#[test]
fn a_garden_tree_draws_its_far_tier_from_its_near_batchs_records() {
    let find = |product: &VegetationProduct, lod: u8| {
        product
            .batches
            .iter()
            .copied()
            .find(|batch| batch.species == BUSH && batch.lod == lod && batch.variant == GARDEN_FIRST + 1)
    };
    for near_band in [true, false] {
        let product = garden_product_in(&far_catalogue(), near_band);
        let near = find(&product, LOD_NEAR).expect("the near batch in either band");
        let far = find(&product, LOD_GARDEN_FAR).expect("the far tier");
        assert_eq!((far.buffer, far.count, far.colors, far.custom), (near.buffer, 4, true, false));
        assert_eq!(far.shared_bounds, near.shared_bounds);
        // The member's 2 m box through the four plants at 20..23 m: its centre 1.5 m from the
        // end plants, about 1 m below them and 2 m above.
        let reach = f64::from(near.range[1]) - f64::from(RANGE_M[1]);
        assert!((1.5..2.5).contains(&reach), "reach {reach}");
        assert_eq!(near.range[0], 0.0);
        let expected = [350.0 - reach, 1500.0 + reach];
        assert!((0..2).all(|i| (f64::from(far.range[i]) - expected[i]).abs() < 1e-3), "{:?}", far.range);
        // Nothing for the plants of the other members, the shrubs' kind.
        assert_eq!(product.batches.iter().filter(|b| b.lod == LOD_GARDEN_FAR).count(), 1);
        if !near_band {
            // The forest's lanes first, as before; the garden plants after them.
            let before = garden_product_in(&catalogue(false), false);
            assert_eq!(product.batches[..before.batches.len()], before.batches[..]);
            assert!(product.batches.iter().all(|b| !(b.species == BUSH && b.variant == 0)));
            assert_eq!(product.tree_count, before.tree_count + 4);
            assert_eq!(product.garden_box, garden_product(&far_catalogue()).garden_box);
        }
    }
    // Without the far lanes a garden plant has no far tier, and no shared bounds.
    let plain = garden_product_in(&catalogue(true), false);
    assert!(find(&plain, LOD_GARDEN_FAR).is_none());
    assert_eq!(find(&plain, LOD_NEAR).unwrap().range, [0.0, RANGE_M[1]]);
}

/// Round V41b: the far tier's slot draws its own mesh whatever the camera does, while the near
/// batch takes the merged tiers, the middle mesh and the far mesh in their bands.
#[test]
fn the_far_tier_has_no_detail_choice_and_the_middle_mesh_has_its_band() {
    let mut backend = Recorder::new();
    let mut layer = VegetationLayer::new(64, 16);
    layer.set_rules(RULES);
    let mut lanes = RULE_LANES.to_vec();
    lanes.push(f64::from(GARDEN_FIRST));
    // Variant 19: the middle mesh from 12 m, the far mesh from 30 m.
    lanes.extend_from_slice(&[10.0, 0.0, 30.0, 12.0, 50.0, 0.0]);
    layer.set_garden_rules(GardenRules::from_lanes(&lanes).unwrap());
    layer.set_camera(Some([20.0, 1.0, 9.0]));
    layer.deliver(Delivery {
        key: [0, 0, 4],
        serial: 1,
        product: garden_product(&far_catalogue()),
        origin: [0.0, 0.0],
        span: 128.0,
    });
    frame(&mut layer, &mut backend);
    let meshes = |layer: &VegetationLayer| {
        let patch = layer.installed([0, 0, 4]).unwrap();
        let mesh = |lod: u8| {
            let batch = patch
                .batches
                .iter()
                .find(|b| b.species == BUSH && b.lod == lod && b.variant == GARDEN_FIRST + 1)
                .unwrap();
            layer.pool.slot(batch.slot).kind().mesh
        };
        (mesh(LOD_NEAR), mesh(LOD_GARDEN_FAR))
    };
    let far_tier = GARDEN_FAR_MESH + 1;
    // 31 m from the nearest plant, 20 m, then 5 m.
    for (z, level) in [(9.0, DETAIL_REDUCED), (20.0, DETAIL_BLEND), (35.0, DETAIL_FULL), (9.0, DETAIL_REDUCED)] {
        layer.set_camera(Some([20.0, 1.0, z]));
        frame(&mut layer, &mut backend);
        assert_eq!(meshes(&layer), (near_mesh(BUSH, GARDEN_FIRST + 1, level), far_tier), "camera at z {z}");
    }
}

/// The hedge draws its own level and casts through a second batch on a coarser mesh.
#[test]
fn a_hedge_casts_through_a_coarser_stand_in() {
    let mut backend = Recorder::new();
    let mut layer = VegetationLayer::new(64, 16);
    layer.set_rules(RULES);
    layer.set_scatter_detail([(0.0, 0.0); 2], (30.0, 12.0));
    layer.set_camera(Some([20.0, 1.0, 9.0]));
    let mut product = garden_product(&catalogue(true));
    product.hedge_box = product.garden_box;
    for batch in &mut product.batches {
        if batch.species == BUSH && batch.lod == LOD_NEAR && batch.variant == GARDEN_FIRST + 1 {
            batch.variant = 12;
        }
    }
    layer.deliver(Delivery {
        key: [0, 0, 4],
        serial: 1,
        product,
        origin: [0.0, 0.0],
        span: 128.0,
    });
    frame(&mut layer, &mut backend);
    let pair = |layer: &VegetationLayer| {
        let patch = layer.installed([0, 0, 4]).unwrap();
        let hedge: Vec<_> = (patch.batches.iter())
            .filter(|b| b.species == BUSH && b.variant == 12)
            .map(|b| {
                let slot = layer.pool.slot(b.slot);
                (slot.kind().mesh, slot.drawn(Role::Main).unwrap().shadow, slot.drawn(Role::Main).unwrap().visible)
            })
            .collect();
        assert_eq!(hedge.len(), 2);
        (hedge[0], hedge[1])
    };
    // 31 m from the nearest plant, 20 m, 16 m, then 5 m.
    for (z, level, cast) in [
        (9.0, DETAIL_REDUCED, DETAIL_REDUCED),
        (20.0, DETAIL_BLEND, DETAIL_REDUCED),
        (24.0, DETAIL_BLEND, DETAIL_BLEND),
        (35.0, DETAIL_FULL, DETAIL_BLEND),
    ] {
        layer.set_camera(Some([20.0, 1.0, z]));
        frame(&mut layer, &mut backend);
        let (drawn, caster) = pair(&layer);
        assert_eq!(drawn, (near_mesh(BUSH, 12, level), Shadow::Off, true), "camera at z {z}");
        assert_eq!(caster, (near_mesh(BUSH, 12, cast), Shadow::ShadowsOnly, true), "camera at z {z}");
    }
    // Without shadows the stand-in is hidden, or it would be drawn in colour.
    layer.set_cast_shadows(&mut backend, false);
    let (drawn, caster) = pair(&layer);
    assert!(drawn.2 && !caster.2);
}

#[test]
fn a_garden_variant_takes_its_own_range_and_its_plants_box() {
    let plain = garden_product(&catalogue(false));
    let garden = garden_product(&catalogue(true));
    let range = |product: &VegetationProduct, variant: u8| {
        product
            .batches
            .iter()
            .find(|batch| batch.species == BUSH && batch.variant == variant)
            .map(|batch| batch.range)
            .unwrap()
    };
    // Without garden lanes variant 19 is a flower with the bushes' staggered range.
    assert!(range(&plain, GARDEN_FIRST + 1)[1] > 300.0);
    assert_eq!(range(&garden, GARDEN_FIRST + 1), [0.0, RANGE_M[1]]);
    // Everything else is the same product.
    assert_eq!(range(&plain, 0), range(&garden, 0));
    assert_eq!(plain.canopy_box, garden.canopy_box);
    assert!(plain.garden_box.is_zero_size() && plain.garden_box.position == [0.0; 3]);
    let box_ = garden.garden_box;
    assert_eq!((box_.position[0], box_.position[2]), (20.0, 40.0));
    assert_eq!((box_.size[0], box_.size[2]), (3.0, 0.0));
}

#[test]
fn a_garden_batch_draws_its_far_mesh_beyond_its_reach_and_its_tiers_within() {
    let mut backend = Recorder::new();
    let mut layer = VegetationLayer::new(64, 16);
    layer.set_rules(RULES);
    let mut lanes = RULE_LANES.to_vec();
    lanes.push(f64::from(GARDEN_FIRST));
    for reach in REACH_M {
        lanes.extend_from_slice(&[reach, 0.0]);
    }
    layer.set_garden_rules(GardenRules::from_lanes(&lanes).unwrap());
    // 31 m from the nearest plant (20, 1, 40): past variant 19's 30 m.
    layer.set_camera(Some([20.0, 1.0, 9.0]));
    layer.deliver(Delivery {
        key: [0, 0, 4],
        serial: 1,
        product: garden_product(&catalogue(true)),
        origin: [0.0, 0.0],
        span: 128.0,
    });
    frame(&mut layer, &mut backend);
    let garden_mesh = |layer: &VegetationLayer, backend: &Recorder| {
        let patch = layer.installed([0, 0, 4]).unwrap();
        assert!(patch.garden);
        let batch = patch
            .batches
            .iter()
            .find(|batch| batch.species == BUSH && batch.variant == GARDEN_FIRST + 1)
            .unwrap();
        let slot = layer.pool.slot(batch.slot);
        assert_eq!(backend.multimeshes[&slot.multimesh].mesh, Some(slot.kind().mesh));
        (batch.detail, slot.kind().mesh)
    };
    let far = near_mesh(BUSH, GARDEN_FIRST + 1, DETAIL_REDUCED);
    let near = near_mesh(BUSH, GARDEN_FIRST + 1, DETAIL_FULL);
    assert_eq!(garden_mesh(&layer, &backend), (DETAIL_REDUCED, far));
    // The ground plant keeps its one mesh whatever the camera does.
    let ground = |layer: &VegetationLayer| {
        let patch = layer.installed([0, 0, 4]).unwrap();
        let batch = patch.batches.iter().find(|b| b.species == BUSH && b.variant == 0).unwrap();
        layer.pool.slot(batch.slot).kind().mesh
    };
    assert_eq!(ground(&layer), near_mesh(BUSH, 0, DETAIL_FULL));
    // 2 m closer: within the reach, the merged tiers.
    layer.set_camera(Some([20.0, 1.0, 11.0]));
    frame(&mut layer, &mut backend);
    assert_eq!(garden_mesh(&layer, &backend), (DETAIL_FULL, near));
    assert_eq!(ground(&layer), near_mesh(BUSH, 0, DETAIL_FULL));
    // And back out once the camera has travelled past the boundary again.
    layer.set_camera(Some([20.0, 1.0, 5.0]));
    frame(&mut layer, &mut backend);
    assert_eq!(garden_mesh(&layer, &backend), (DETAIL_REDUCED, far));
    // A still camera visits nothing.
    assert_eq!(layer.refresh(&mut backend), 0);
}

#[test]
fn the_garden_choice_is_the_box_clamp_against_the_reach() {
    let plants = Aabb::new([0.0, 0.0, 0.0], [4.0, 0.0, 4.0]);
    assert_eq!(garden_detail(10.0, 0.0, plants, None), DETAIL_FULL);
    assert_eq!(garden_detail(10.0, 0.0, plants, Some([2.0, 0.0, 13.9])), DETAIL_FULL);
    assert_eq!(garden_detail(10.0, 0.0, plants, Some([2.0, 0.0, 14.0])), DETAIL_REDUCED);
    assert_eq!(garden_detail(10.0, 0.0, plants, Some([2.0, 50.0, 2.0])), DETAIL_REDUCED);
    // With a middle mesh from 6 m (round V41b): the merged tiers nearer, the middle mesh from 6 m
    // to the reach, the far mesh beyond.
    assert_eq!(garden_detail(10.0, 6.0, plants, None), DETAIL_FULL);
    assert_eq!(garden_detail(10.0, 6.0, plants, Some([2.0, 0.0, 9.9])), DETAIL_FULL);
    assert_eq!(garden_detail(10.0, 6.0, plants, Some([2.0, 0.0, 10.0])), DETAIL_BLEND);
    assert_eq!(garden_detail(10.0, 6.0, plants, Some([2.0, 0.0, 13.9])), DETAIL_BLEND);
    assert_eq!(garden_detail(10.0, 6.0, plants, Some([2.0, 0.0, 14.0])), DETAIL_REDUCED);
}

/// A pack's scattered models take their levels by the box of the patch's own scattered plants;
/// without their distances they keep one mesh, and the garden's choice never moves with them.
#[test]
fn a_scattered_variant_takes_its_levels_only_when_it_has_distances() {
    for distances in [[(0.0, 0.0); 2], [(144.0, 48.0); 2]] {
        let mut rules = GardenRules::default();
        rules.scatter_m = distances;
        let wanted = (distances[0].0 > 0.0).then_some(distances[0]);
        assert_eq!((rules.reach(BUSH, 4), rules.reach(BUSH, 5)), (wanted, wanted));
        assert_eq!((rules.reach(BUSH, 3), rules.reach(BUSH, 6), rules.reach(ROCK, 4)), (None, None, None));
    }
    let plants = Aabb::new([100.0, 0.0, 0.0], [20.0, 1.0, 20.0]);
    // The hedge's own pair reaches its models alone.
    let mut rules = GardenRules::default();
    rules.hedge_m = (108.0, 35.0);
    assert_eq!(
        (rules.reach(BUSH, 12), rules.reach(BUSH, 14)),
        (Some((108.0, 35.0)), Some((108.0, 35.0)))
    );
    assert_eq!(
        (
            rules.reach(BUSH, 11),
            rules.reach(BUSH, 15),
            rules.reach(BUSH, 4)
        ),
        (None, None, None)
    );
    for (x, detail) in [
        (60.0, DETAIL_FULL),
        (40.0, DETAIL_BLEND),
        (-50.0, DETAIL_REDUCED),
    ] {
        assert_eq!(
            garden_detail(144.0, 48.0, plants, Some([x, 0.0, 10.0])),
            detail
        );
    }
}
