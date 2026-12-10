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
    hedge_first_variant: 12,
};
const RULE_LANES: [f64; 5] = [45.0, 10.0, 60.0, 6.0, 12.0];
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

// A conifer, a ground plant and four plants of garden variant 19 at 20..23 m along x.
fn garden_product(catalogue: &ProductCatalogue) -> VegetationProduct {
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
        near_band: true,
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
    lanes.extend_from_slice(&[f64::from(GARDEN_FIRST), 10.0, 30.0, 50.0]);
    let rules = GardenRules::from_lanes(&lanes).unwrap();
    assert_eq!(rules.reach(BUSH, 17), None);
    assert_eq!(rules.reach(BUSH, 19), Some(30.0));
    assert_eq!(rules.reach(ROCK, 19), None);
    lanes.extend_from_slice(&[0.0; GARDEN_VARIANTS_MAX]);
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
    lanes.extend_from_slice(&REACH_M);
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
    assert_eq!(garden_detail(10.0, plants, None), DETAIL_FULL);
    assert_eq!(garden_detail(10.0, plants, Some([2.0, 0.0, 13.9])), DETAIL_FULL);
    assert_eq!(garden_detail(10.0, plants, Some([2.0, 0.0, 14.0])), DETAIL_REDUCED);
    assert_eq!(garden_detail(10.0, plants, Some([2.0, 50.0, 2.0])), DETAIL_REDUCED);
}
