// SPDX-License-Identifier: GPL-3.0-or-later

//! The vegetation layer against the recording backend, without Godot (`docs/terrain.md`
//! "Streaming core" 5.5): one version drawn (invariant 1), the budget and the order (2), the
//! caps and pool exhaustion (6), no allocation on a steady frame (7), the command digest of a
//! scripted sequence, and the camera's choices inside a patch.

use super::*;
use crate::nodes::sim::render::stream::backend::recorder::Recorder;
use crate::nodes::sim::render::stream::backend::{Handle, Scenario};
use crate::nodes::sim::render::stream::schedule::STREAM_BUDGET_US;
use crate::nodes::sim::render::vegetation_product::{
    PLACEMENT_STRIDE, ProductCatalogue, ProductInputs, ProductSettings, build_product,
};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

const RULES: VegetationRules = VegetationRules {
    near_detail_m: 45.0,
    detail_fade_m: 10.0,
    shadow_handover_m: 60.0,
    landscape_first_variant: 6,
};

const SETTINGS: ProductSettings = ProductSettings {
    density: 1.0,
    near_m: 200.0,
    crossfade_begin_m: 150.0,
    far_m: 4500.0,
    bush_range_m: 420.0,
    rock_range_m: 420.0,
};

const SPAN: f32 = 128.0;

fn catalogue() -> ProductCatalogue {
    let mut lanes = Vec::new();
    for &variants in &VARIANT_COUNTS[..2] {
        lanes.push(0.0);
        for _ in 0..variants {
            lanes.extend_from_slice(&[-0.5, 0.0, -0.5, 1.0, 1.0, 1.0]);
        }
    }
    ProductCatalogue::from_lanes(&lanes).unwrap()
}

// `count` plants on a grid of the patch, every species, a few garden plants among the bushes.
fn placements(count: usize, seed: usize) -> Vec<f32> {
    let mut data = vec![0.0f32; count * PLACEMENT_STRIDE];
    for (i, record) in data
        .as_chunks_mut::<PLACEMENT_STRIDE>()
        .0
        .iter_mut()
        .enumerate()
    {
        let n = i + seed * 7;
        record[0] = (n % 16) as f32 * 7.5 + 1.0;
        record[1] = (n % 5) as f32 * 0.5;
        record[2] = (n / 16 % 16) as f32 * 7.5 + 1.0;
        record[3] = (n % 31) as f32 * 0.2;
        record[4] = 0.8 + (n % 17) as f32 * 0.025;
        record[5] = [0.0, 1.0, 2.0, 2.0, 3.0, 0.0, 1.0, 2.0][n % 8];
        if n.is_multiple_of(23) {
            // A garden plant pinned by the brush (variant 7, biased by one).
            record[5] = (8 << 2 | 2) as f32;
        }
    }
    data
}

fn product(count: usize, seed: usize, near_band: bool, caster: bool) -> VegetationProduct {
    let data = placements(count, seed);
    let inputs = ProductInputs {
        placements: &data,
        cover: None,
        runs: &[],
        origin: [0.0, 0.0],
        span: f32::INFINITY,
        near_band,
        caster,
        settings: SETTINGS,
    };
    let mut out = VegetationProduct::default();
    build_product(&inputs, &catalogue(), &mut out);
    out
}

fn delivery(key: PatchKey, serial: u64, product: VegetationProduct) -> Delivery {
    Delivery {
        key,
        serial,
        product,
        origin: [key[0] as f32 * SPAN, key[1] as f32 * SPAN],
        span: SPAN,
    }
}

// A clock that advances `step` microseconds on every read: every unit measures `step`.
struct StepClock {
    now: Cell<f64>,
    step: f64,
}

impl StepClock {
    fn new(step: f64) -> Self {
        Self {
            now: Cell::new(0.0),
            step,
        }
    }
}

impl Clock for StepClock {
    fn now_us(&self) -> f64 {
        let now = self.now.get();
        self.now.set(now + self.step);
        now
    }
}

fn layer(limit: usize, spares: usize) -> VegetationLayer {
    let mut layer = VegetationLayer::new(limit, spares);
    layer.set_rules(RULES);
    layer.set_camera(Some([0.0, 30.0, 0.0]));
    layer
}

fn nowhere(_: [f32; 3], _: [f32; 3]) -> bool {
    false
}

// Invariant 1: the main-scenario instances drawn are exactly those of the shown patches' installed
// versions (no old version, no stray instance), each at its patch's origin; the reflection draws
// exactly their impostors.
fn check_one_version(layer: &VegetationLayer, backend: &Recorder) {
    let mut expected = BTreeSet::new();
    let mut reflected = BTreeSet::new();
    for (key, patch) in &layer.installed {
        if !(layer.enabled && layer.is_drawn(*key)) {
            continue;
        }
        for batch in &patch.batches {
            let slot = layer.pool.slot(batch.slot);
            let main = slot.instance(Role::Main).unwrap();
            expected.insert(main);
            let origin = backend.instances[&main].origin;
            assert_eq!(
                origin,
                [patch.origin[0], 0.0, patch.origin[1]],
                "an instance at its patch"
            );
            if batch.caster && slot.drawn(Role::Caster).unwrap().visible {
                expected.insert(slot.instance(Role::Caster).unwrap());
            }
            if batch.lod == LOD_IMPOSTOR {
                reflected.insert(slot.instance(Role::Reflection).unwrap());
            }
        }
    }
    let visible: BTreeSet<Handle> = backend
        .visible(Scenario::Main)
        .map(|(&handle, _)| handle)
        .collect();
    assert_eq!(visible, expected, "exactly the installed versions draw");
    let mirrored: BTreeSet<Handle> = backend
        .visible(Scenario::Reflection)
        .map(|(&handle, _)| handle)
        .collect();
    assert_eq!(
        mirrored, reflected,
        "the reflection draws the shown impostors"
    );
}

// Invariant 2 for one frame: past its first unit the frame's predicted spend fits the budget.
fn check_budget(budget: &FrameBudget) {
    if budget.units > 1 {
        assert!(budget.predicted_us <= STREAM_BUDGET_US, "{budget:?}");
    }
}

// One frame: a pass with the budget, the invariants, and the installs' keys in order.
fn frame(
    layer: &mut VegetationLayer,
    backend: &mut Recorder,
    clock: &StepClock,
    in_view: &impl Fn([f32; 3], [f32; 3]) -> bool,
) -> Vec<PatchKey> {
    let mut budget = FrameBudget::new(STREAM_BUDGET_US);
    layer.refresh(backend);
    layer.install(backend, &mut budget, clock, in_view, false);
    check_budget(&budget);
    check_one_version(layer, backend);
    layer.take_spent().for_each(drop);
    let keys = layer
        .events()
        .as_chunks::<EVENT_LANES>()
        .0
        .iter()
        .map(|event| [event[0] as i32, event[1] as i32, event[2] as i32])
        .collect();
    layer.clear_events();
    keys
}

// A scripted sequence touching every operation; returns the recorder's digest.
fn scripted_sequence() -> (u64, usize) {
    let mut backend = Recorder::new();
    let mut layer = layer(256, 64);
    let clock = StepClock::new(500.0);
    let keys: Vec<PatchKey> = (0..6).map(|i| [i % 3, i / 3, 4]).collect();
    for (serial, &key) in keys.iter().enumerate() {
        layer.deliver(delivery(
            key,
            serial as u64 + 1,
            product(40 + 10 * serial, serial, true, true),
        ));
    }
    let mut drawn = BTreeSet::new();
    let mut frames = 0;
    while layer.pending() > 0 {
        for key in frame(&mut layer, &mut backend, &clock, &nowhere) {
            drawn.insert(key);
        }
        frames += 1;
        for &key in &drawn {
            assert!(layer.is_drawn(key), "a patch once drawn is never a hole");
        }
    }
    // Upgrades: the new version replaces the old in one unit, never both and never none.
    layer.deliver(delivery(keys[0], 10, product(30, 9, false, false)));
    layer.deliver(delivery(keys[1], 11, product(90, 3, true, false)));
    // A superseded product never installs.
    layer.deliver(delivery(keys[2], 12, product(20, 1, true, true)));
    assert_eq!(layer.forget(keys[2]).map(|delivery| delivery.serial), Some(12));
    while layer.pending() > 0 {
        frame(&mut layer, &mut backend, &clock, &nowhere);
        frames += 1;
        for &key in &drawn {
            assert!(layer.is_drawn(key));
        }
    }
    assert_eq!(layer.installed(keys[0]).unwrap().serial, 10);
    assert_eq!(layer.installed(keys[2]).unwrap().serial, 3);
    // Hidden, shown, the camera moved, the toggles, freed.
    layer.set_visible(&mut backend, keys[3], false);
    check_one_version(&layer, &backend);
    layer.set_camera(Some([200.0, 30.0, 40.0]));
    frame(&mut layer, &mut backend, &clock, &nowhere);
    layer.set_visible(&mut backend, keys[3], true);
    check_one_version(&layer, &backend);
    layer.set_cast_shadows(&mut backend, false);
    check_one_version(&layer, &backend);
    layer.set_cast_shadows(&mut backend, true);
    layer.set_enabled(&mut backend, false);
    check_one_version(&layer, &backend);
    assert_eq!(backend.visible(Scenario::Main).count(), 0);
    layer.set_enabled(&mut backend, true);
    check_one_version(&layer, &backend);
    layer.free(&mut backend, keys[4]);
    check_one_version(&layer, &backend);
    layer.drop_reflections(&mut backend);
    layer.redraw_reflections(&mut backend);
    check_one_version(&layer, &backend);
    layer.clear(&mut backend);
    assert!(backend.instances.is_empty() && backend.multimeshes.is_empty());
    (backend.digest(), frames)
}

#[test]
fn a_scripted_sequence_draws_one_version_and_its_command_digest_is_pinned() {
    let (digest, frames) = scripted_sequence();
    assert_eq!(
        scripted_sequence().0,
        digest,
        "the commands are a function of the inputs"
    );
    assert!(
        frames >= 3,
        "the budget spread the installs over frames: {frames}"
    );
    // The command stream of the sequence (a change to what the layer sends changes it).
    assert_eq!(digest, GOLDEN_DIGEST, "digest {digest:#018x}");
}

// `RENDER-32-F` re-pinned it: the camera refresh visits the patches due by travel instead of every
// shown patch in map order, which sends the same commands in another order (V2a's digest
// 0x3ca89537c16bddd5 is reproduced by refreshing every patch; the sorted commands and the final
// recorder state of both are identical). `RENDER-37` re-pinned it: the near canopy's detail swap
// writes its kept rows into fresh storage (reallocate, mesh, buffer, count) instead of changing
// the mesh on the written buffer, which the engine read back. Canopy height calibration
// changes the uploaded transforms and bounds of trees above their knees. Round V41c (`VEG-41`)
// re-pinned it: the garden members' bush buckets grew from 21 to 24, so the rocks' near meshes,
// the impostor and the hedge runs register 9 places later and the same commands name them so
// (with the bush count set back to 21 the sequence gives `0xd873186234cc4ec9` unedited). The
// round's last three members took them to 26 (with 24 the sequence gives `0x2a6f0d957099e9f8`).
// The merge with the biome map re-pinned it: among its changes, the hedge models follow the
// garden members as bush variants 26 to 31, so the bush buckets grew from 26 to 32 (it was
// `0x381253406b7dfc6f`). The near batches of the scattered junipers and saplings gained a crown
// cover lane, which re-pinned it (it was `0x1df905e86afc3f3d`). The grey alders (`VEG-59`) took the
// broadleaf buckets from 12 to 15, so every later mesh registers 9 places later (with 12 the
// sequence gives `0x685ec4f7c95c6f3b`), and the rowans (`VEG-60`) to 18, 9 more (it was
// `0x67291f5bdbff8dc7`). The one hedge (`VEG-50`) has three models and one distant run instead of
// nine and three, so the meshes after them register earlier (it was `0x15b78fbbb0da4f9c`). The
// canopy height table follows the rebuilt tree models, which moves the soft height cap (with the
// old table the sequence gives `0xb0383757405de99b`).
// `VEG-61` re-pinned it: a patch's impostors begin nearer, for its small trees.
// The dead trees (`VEG-63`) took the broadleaf buckets to 21 and the rocks to 12 with the stumps
// and fallen trunks, so the later meshes register later (it was `0x27961db512a462d7`).
// `RENDER-141` re-pinned it: the near canopy casts through stand-ins, which the last patches ask back
// when the slots run out (it was `0x09c3bb4b2852f2bb`).
const GOLDEN_DIGEST: u64 = 0x10bf41066e7de5a0;

#[test]
fn installs_take_class_then_distance_then_key_order_within_the_budget() {
    let mut backend = Recorder::new();
    let mut layer = layer(1024, 64);
    let clock = StepClock::new(700.0);
    // Holes at several distances; patch [5, 0] and [6, 0] are in the view; [0, 1] is drawn already
    // and gets an upgrade; [3, 3] is on the coarse grid.
    layer.deliver(delivery([0, 1, 4], 1, product(10, 0, true, true)));
    let mut budget = FrameBudget::new(STREAM_BUDGET_US);
    layer.install(&mut backend, &mut budget, &clock, &nowhere, true);
    layer.clear_events();
    let keys: [PatchKey; 7] = [
        [0, 1, 4],
        [2, 0, 4],
        [5, 0, 4],
        [1, 0, 4],
        [6, 0, 4],
        [3, 3, 1],
        [0, 2, 4],
    ];
    for (serial, &key) in keys.iter().enumerate() {
        layer.deliver(delivery(
            key,
            serial as u64 + 2,
            product(12, serial, true, true),
        ));
    }
    let in_view = |low: [f32; 3], _: [f32; 3]| low[0] >= 5.0 * SPAN && low[2] < SPAN;
    let mut order = Vec::new();
    let mut frames = 0;
    while layer.pending() > 0 {
        let installed = frame(&mut layer, &mut backend, &clock, &in_view);
        assert!(!installed.is_empty(), "every frame makes progress");
        assert!(
            installed.len() <= 3,
            "a 700 us unit leaves room for three: {installed:?}"
        );
        order.extend(installed);
        frames += 1;
    }
    assert!(frames >= 3);
    assert_eq!(
        order,
        // Holes in view nearest first, holes in the near ring nearest first (then by key), the
        // coarse hole, then the upgrade.
        vec![
            [5, 0, 4],
            [6, 0, 4],
            [1, 0, 4],
            [0, 2, 4],
            [2, 0, 4],
            [3, 3, 1],
            [0, 1, 4]
        ]
    );
}

#[test]
fn the_hole_cursor_takes_the_holes_in_the_install_order_and_leaves_the_rest_to_install() {
    // `VEG-35` R1: the order test's patches; the cursor gives the holes, then the replacement,
    // in the same order; a pass's later install takes what is left.
    let mut backend = Recorder::new();
    let mut layer = layer(1024, 64);
    let clock = StepClock::new(1.0);
    layer.deliver(delivery([0, 1, 4], 1, product(10, 0, true, true)));
    let mut budget = FrameBudget::new(STREAM_BUDGET_US);
    layer.install(&mut backend, &mut budget, &clock, &nowhere, true);
    layer.clear_events();
    let keys: [PatchKey; 7] = [[0, 1, 4], [2, 0, 4], [5, 0, 4], [1, 0, 4], [6, 0, 4], [3, 3, 1], [0, 2, 4]];
    for (serial, &key) in keys.iter().enumerate() {
        layer.deliver(delivery(key, serial as u64 + 2, product(12, serial, true, true)));
    }
    let in_view = |low: [f32; 3], _: [f32; 3]| low[0] >= 5.0 * SPAN && low[2] < SPAN;
    // A frame without room: the first hole is refused and closes the cursor.
    let mut full = FrameBudget::new(STREAM_BUDGET_US);
    full.record(STREAM_BUDGET_US, STREAM_BUDGET_US);
    assert!(layer.begin_units(&in_view, &|_| true));
    assert_eq!(layer.next_unit().map(|hole| hole.0), Some(Class::HoleInView));
    assert!(!layer.install_next(&mut backend, &mut full, &clock, Some(0.0)));
    assert_eq!(layer.next_unit(), None);
    assert_eq!((layer.end_units(), layer.pending()), (0, 7));
    // With room: every hole, nearest first in its class, then nothing.
    let mut budget = FrameBudget::new(STREAM_BUDGET_US);
    assert!(layer.begin_units(&in_view, &|_| true));
    let mut classes = Vec::new();
    while let Some((class, _)) = layer.next_unit().filter(|unit| unit.0 <= Class::Hole) {
        classes.push(class);
        assert!(layer.install_next(&mut backend, &mut budget, &clock, Some(0.0)));
    }
    assert_eq!(classes, [[Class::HoleInView; 2].as_slice(), &[Class::HoleNear; 3], &[Class::Hole]].concat());
    assert_eq!(layer.next_unit().map(|unit| unit.0), Some(Class::Upgrade), "the replacement last");
    assert_eq!((layer.end_units(), layer.pending()), (6, 1));
    let order: Vec<PatchKey> = layer
        .events()
        .as_chunks::<EVENT_LANES>()
        .0
        .iter()
        .map(|event| [event[0] as i32, event[1] as i32, event[2] as i32])
        .collect();
    assert_eq!(order, vec![[5, 0, 4], [6, 0, 4], [1, 0, 4], [0, 2, 4], [2, 0, 4], [3, 3, 1]]);
    layer.clear_events();
    assert_eq!(layer.install(&mut backend, &mut budget, &clock, &in_view, false), 1);
    assert_eq!(layer.installed([0, 1, 4]).unwrap().serial, 2, "the upgrade");
    check_one_version(&layer, &backend);
}

#[test]
fn the_cursor_passes_the_products_the_frames_residency_does_not_keep() {
    // `VEG-35` R1b: the order test's patches with two of them no longer kept (the camera left
    // them): the cursor gives the others in the same order and leaves those two waiting.
    let mut backend = Recorder::new();
    let mut layer = layer(1024, 64);
    let clock = StepClock::new(1.0);
    let keys: [PatchKey; 6] = [[2, 0, 4], [5, 0, 4], [1, 0, 4], [6, 0, 4], [3, 3, 1], [0, 2, 4]];
    for (serial, &key) in keys.iter().enumerate() {
        layer.deliver(delivery(key, serial as u64 + 2, product(12, serial, true, true)));
    }
    let in_view = |low: [f32; 3], _: [f32; 3]| low[0] >= 5.0 * SPAN && low[2] < SPAN;
    let left = [[5, 0, 4], [0, 2, 4]];
    let mut budget = FrameBudget::new(STREAM_BUDGET_US);
    assert!(layer.begin_units(&in_view, &|key| !left.contains(&key)));
    while layer.next_unit().is_some() {
        assert!(layer.install_next(&mut backend, &mut budget, &clock, Some(0.0)));
    }
    assert_eq!((layer.end_units(), layer.pending()), (4, 2));
    let order: Vec<PatchKey> = layer
        .events()
        .as_chunks::<EVENT_LANES>()
        .0
        .iter()
        .map(|event| [event[0] as i32, event[1] as i32, event[2] as i32])
        .collect();
    assert_eq!(order, vec![[6, 0, 4], [1, 0, 4], [2, 0, 4], [3, 3, 1]]);
    // Nothing kept: no unit at all.
    layer.clear_events();
    assert!(layer.begin_units(&in_view, &|_| false));
    assert_eq!(layer.next_unit(), None);
    assert_eq!(layer.end_units(), 0);
}

#[test]
fn the_install_counters_read_waits_classes_and_stalled_passes() {
    let mut backend = Recorder::new();
    let mut layer = layer(1024, 64);
    let clock = StepClock::new(2500.0);
    layer.begin_pass(10);
    layer.deliver(delivery([1, 0, 4], 1, product(12, 0, true, true)));
    layer.deliver(delivery([2, 0, 4], 2, product(12, 1, true, true)));
    // Frame 13: one 2,500 us unit fills the budget; the other hole waits: not a stalled pass.
    layer.begin_pass(13);
    let mut budget = FrameBudget::new(STREAM_BUDGET_US);
    assert_eq!(layer.install(&mut backend, &mut budget, &clock, &nowhere, false), 1);
    layer.end_pass();
    // The frame's second pass has no room: a hole waits and nothing installs.
    layer.begin_pass(13);
    assert_eq!(layer.install(&mut backend, &mut budget, &clock, &nowhere, false), 0);
    layer.end_pass();
    let [total, frame] = layer.install_waits();
    assert_eq!((total.installs, total.wait_frames_sum, total.stalled_passes), (1, 3, 1));
    assert_eq!(total, frame);
    assert_eq!(total.by_class[Class::HoleNear as usize], 1);
    // Frame 20: the second installs after ten frames, past the bar.
    layer.begin_pass(20);
    let mut budget = FrameBudget::new(STREAM_BUDGET_US);
    layer.install(&mut backend, &mut budget, &clock, &nowhere, false);
    layer.end_pass();
    let window = layer.take_install_waits();
    assert_eq!(
        (window.installs, window.wait_frames_max, window.waited_over_bar, window.stalled_passes),
        (2, 10, 1, 1)
    );
    assert_eq!(window.measured_us, 5000.0);
    assert_eq!(layer.install_waits()[1].installs, 1, "a new frame starts its counts");
    assert_eq!(layer.take_install_waits(), InstallWaits::default());
}

#[test]
fn the_pool_limit_blocks_the_farthest_and_frees_resume_it() {
    let mut backend = Recorder::new();
    let one = product(64, 0, true, true);
    let slots = one.batches.iter().filter(|batch| !batch.proxy).count();
    // Room for two patches and a half.
    let mut layer = layer(slots * 5 / 2, slots);
    let clock = StepClock::new(1.0);
    for (serial, x) in [3, 1, 2].into_iter().enumerate() {
        layer.deliver(delivery(
            [x, 0, 4],
            serial as u64 + 1,
            product(64, 0, true, true),
        ));
    }
    let installed = frame(&mut layer, &mut backend, &clock, &nowhere);
    assert_eq!(
        installed,
        vec![[1, 0, 4], [2, 0, 4]],
        "the nearest fit; the farthest waits"
    );
    assert_eq!(layer.status().blocked, 1);
    assert!(layer.pool.live() + layer.pool.spares() <= slots * 5 / 2);
    assert!(
        frame(&mut layer, &mut backend, &clock, &nowhere).is_empty(),
        "still no room"
    );
    // A replacement of an installed patch fits in its own slots, past the blocked hole.
    layer.deliver(delivery([1, 0, 4], 9, product(64, 1, true, true)));
    let installed = frame(&mut layer, &mut backend, &clock, &nowhere);
    assert_eq!(installed, vec![[1, 0, 4]]);
    assert_eq!(layer.status().blocked, 1);
    layer.free(&mut backend, [2, 0, 4]);
    let installed = frame(&mut layer, &mut backend, &clock, &nowhere);
    assert_eq!(installed, vec![[3, 0, 4]], "a free makes room");
    assert_eq!(layer.status().blocked, 0);
    assert!(layer.pool.live() <= slots * 5 / 2 && layer.pool.spares() <= slots);
}

#[test]
fn a_steady_frame_grows_no_storage() {
    // A backend that counts calls and keeps nothing, so only the layer's own storage is measured.
    #[derive(Default)]
    pub struct Tally {
        calls: u64,
        next: Handle,
    }
    impl RenderBackend for Tally {
        fn multimesh_create(&mut self, _: u32, _: bool, _: bool) -> Handle {
            self.next += 1;
            self.next
        }
        fn multimesh_reallocate(&mut self, _: Handle, _: u32, _: bool, _: bool) {
            self.calls += 1;
        }
        fn multimesh_set_mesh(&mut self, _: Handle, _: u32) {
            self.calls += 1;
        }
        fn multimesh_set_buffer(&mut self, _: Handle, _: &[f32], _: usize, _: u32) {
            self.calls += 1;
        }
        fn multimesh_set_visible_instances(&mut self, _: Handle, _: u32) {
            self.calls += 1;
        }
        fn multimesh_set_custom_aabb(&mut self, _: Handle, _: Aabb) {
            self.calls += 1;
        }
        fn instance_create(&mut self, _: Handle, _: Scenario) -> Option<Handle> {
            self.next += 1;
            Some(self.next)
        }
        fn instance_set_origin(&mut self, _: Handle, _: [f32; 3]) {
            self.calls += 1;
        }
        fn instance_set_visible(&mut self, _: Handle, _: bool) {
            self.calls += 1;
        }
        fn instance_set_shadow(&mut self, _: Handle, _: Shadow) {
            self.calls += 1;
        }
        fn instance_set_range(&mut self, _: Handle, _: [f32; 2]) {
            self.calls += 1;
        }
        fn instance_set_custom_aabb(&mut self, _: Handle, _: Aabb) {
            self.calls += 1;
        }
        fn instance_set_material(&mut self, _: Handle, _: Option<u32>) {
            self.calls += 1;
        }
        fn instance_set_parameter(&mut self, _: Handle, _: u32, _: f32) {
            self.calls += 1;
        }
        fn free(&mut self, _: Handle) {
            self.calls += 1;
        }
    }
    let mut backend = Tally::default();
    let mut layer = layer(512, 256);
    let clock = StepClock::new(1.0);
    let products: Vec<VegetationProduct> = (0..44)
        .map(|seed| product(80, seed % 2, true, true))
        .collect();
    let run =
        |layer: &mut VegetationLayer, backend: &mut Tally, product: Option<VegetationProduct>| {
            if let Some(product) = product {
                layer.deliver(delivery([0, 0, 4], 1, product));
            }
            let mut budget = FrameBudget::new(STREAM_BUDGET_US);
            layer.refresh(backend);
            layer.install(backend, &mut budget, &clock, &nowhere, false);
            layer.take_spent().for_each(drop);
            layer.clear_events();
        };
    let mut products = products.into_iter();
    // Warm up until the spares' bookkeeping has met its compaction bound: twenty installs of each
    // shape, and a camera move each way.
    for _ in 0..20 {
        run(&mut layer, &mut backend, products.next());
        run(&mut layer, &mut backend, products.next());
    }
    layer.set_camera(Some([10.0, 30.0, 10.0]));
    run(&mut layer, &mut backend, None);
    layer.set_camera(Some([0.0, 30.0, 0.0]));
    run(&mut layer, &mut backend, None);
    let footprint = layer.footprint();
    // An idle frame.
    let calls = backend.calls;
    run(&mut layer, &mut backend, None);
    assert_eq!(backend.calls, calls, "an idle frame sends nothing");
    assert_eq!(layer.footprint(), footprint);
    // A frame the camera moved, and a replacement of the same shape.
    layer.set_camera(Some([10.0, 30.0, 10.0]));
    run(&mut layer, &mut backend, None);
    run(&mut layer, &mut backend, products.next());
    assert_eq!(
        layer.footprint(),
        footprint,
        "steady frames reuse the layer's storage"
    );
}

#[test]
fn the_near_detail_rule_matches_the_renderers_boundaries() {
    let trees = Aabb::new([10.0, 0.0, 10.0], [40.0, 12.0, 30.0]);
    let band_end = RULES.near_detail_m + RULES.detail_fade_m;
    let tiny = Aabb::new(trees.center(), [1.0; 3]);
    let above = tiny.center();
    assert_eq!(
        near_detail(&RULES, tiny, Some([above[0], above[1] + 10.0, above[2]])),
        DETAIL_FULL
    );
    let end = [50.0f32, 12.0, 40.0];
    assert_eq!(
        near_detail(
            &RULES,
            trees,
            Some([end[0] + band_end as f32, end[1], end[2]])
        ),
        DETAIL_REDUCED
    );
    assert_eq!(
        near_detail(
            &RULES,
            trees,
            Some([end[0] + band_end as f32 - 1.0, end[1], end[2]])
        ),
        DETAIL_BLEND
    );
    assert_eq!(near_detail(&RULES, trees, None), DETAIL_FULL);
}

#[test]
fn the_camera_moves_the_near_level_and_the_branched_shadow() {
    let mut backend = Recorder::new();
    let mut layer = layer(256, 64);
    let clock = StepClock::new(1.0);
    layer.deliver(delivery([0, 0, 4], 1, product(64, 0, true, true)));
    frame(&mut layer, &mut backend, &clock, &nowhere);
    let near_canopy = |layer: &VegetationLayer| -> Vec<SlotId> {
        let patch = layer.installed([0, 0, 4]).unwrap();
        patch
            .batches
            .iter()
            .filter(|batch| batch.is_canopy())
            .map(|batch| batch.slot)
            .collect()
    };
    // The canopy's stand-ins: the drawn batches' rows on the reduced level.
    let check_casters = |layer: &VegetationLayer, backend: &Recorder, casts: bool| {
        let patch = layer.installed([0, 0, 4]).unwrap();
        let casters: Vec<SlotId> = (patch.batches.iter())
            .filter(|batch| batch.stand_in && batch.species < BUSH)
            .map(|batch| batch.slot)
            .collect();
        let drawn = near_canopy(layer);
        assert_eq!(casters.len(), if casts { drawn.len() } else { 0 });
        for (caster, drawn) in casters.iter().zip(&drawn) {
            let (caster, drawn) = (layer.pool.slot(*caster), layer.pool.slot(*drawn));
            assert_eq!(caster.kind().mesh % NEAR_LEVELS, u32::from(DETAIL_REDUCED));
            assert_eq!(caster.kind().mesh / NEAR_LEVELS, drawn.kind().mesh / NEAR_LEVELS);
            assert_eq!(
                backend.multimeshes[&caster.multimesh].rows,
                backend.multimeshes[&drawn.multimesh].rows
            );
            let shown = &backend.instances[&caster.instance(Role::Main).unwrap()];
            assert_eq!((shown.shadow, shown.visible), (Shadow::ShadowsOnly, true));
        }
        for slot in drawn {
            let main = layer.pool.slot(slot).instance(Role::Main).unwrap();
            assert_eq!(backend.instances[&main].shadow, Shadow::Off);
        }
    };
    let patch = layer.installed([0, 0, 4]).unwrap();
    assert!(patch.near_canopy && patch.has_caster);
    let trees = patch.canopy_box;
    // Far above: the reduced level, no branched shadow.
    let far = [trees.center()[0], 2000.0, trees.center()[2]];
    layer.set_camera(Some(far));
    frame(&mut layer, &mut backend, &clock, &nowhere);
    let patch = layer.installed([0, 0, 4]).unwrap();
    assert_eq!((patch.detail, patch.branched), (DETAIL_REDUCED, false));
    for slot in near_canopy(&layer) {
        let slot = layer.pool.slot(slot);
        assert_eq!(slot.kind().mesh % NEAR_LEVELS, u32::from(DETAIL_REDUCED));
        let main = slot.instance(Role::Main).unwrap();
        assert_eq!(backend.instances[&main].shadow, Shadow::Off);
        assert_eq!(
            backend.multimeshes[&slot.multimesh].mesh,
            Some(slot.kind().mesh)
        );
    }
    // Inside the box: both levels, and the branched canopy casts.
    layer.set_camera(Some(trees.center()));
    frame(&mut layer, &mut backend, &clock, &nowhere);
    let patch = layer.installed([0, 0, 4]).unwrap();
    assert_eq!((patch.detail, patch.branched), (DETAIL_BLEND, true));
    check_casters(&layer, &backend, true);
    // The toggle silences the branched canopy and the casters, which hide.
    layer.set_cast_shadows(&mut backend, false);
    assert!(
        backend
            .instances
            .values()
            .all(|instance| instance.shadow == Shadow::Off || !instance.visible)
    );
    check_one_version(&layer, &backend);
    check_casters(&layer, &backend, false);
    layer.set_cast_shadows(&mut backend, true);
    check_casters(&layer, &backend, true);
    // Leaving gives them back.
    let live = layer.pool.live();
    layer.set_camera(Some(far));
    frame(&mut layer, &mut backend, &clock, &nowhere);
    check_casters(&layer, &backend, false);
    assert_eq!(layer.pool.live() + near_canopy(&layer).len(), live);
    layer.set_camera(Some(trees.center()));
    frame(&mut layer, &mut backend, &clock, &nowhere);
    // A still camera visits nothing.
    assert_eq!(layer.refresh(&mut backend), 0);
}

#[test]
fn a_patch_draws_what_its_product_names() {
    let mut backend = Recorder::new();
    let mut layer = layer(256, 64);
    let clock = StepClock::new(1.0);
    let product = product(64, 0, true, true);
    let expected = product.clone();
    layer.deliver(delivery([2, 1, 4], 7, product));
    frame(&mut layer, &mut backend, &clock, &nowhere);
    let patch = layer.installed([2, 1, 4]).unwrap();
    let mut batches = patch.batches.iter().filter(|batch| !batch.stand_in);
    for batch in &expected.batches {
        if batch.proxy {
            continue;
        }
        let installed = batches.next().unwrap();
        let slot = layer.pool.slot(installed.slot);
        let multimesh = &backend.multimeshes[&slot.multimesh];
        assert_eq!(
            multimesh.rows,
            expected.buffer(batch.buffer),
            "the product's buffer, bit for bit"
        );
        assert_eq!(
            multimesh.visible_count.unwrap_or(multimesh.capacity),
            batch.count
        );
        assert_eq!(
            (multimesh.colors, multimesh.custom),
            (batch.colors, batch.custom)
        );
        let main = &backend.instances[&slot.instance(Role::Main).unwrap()];
        assert_eq!(main.range, batch.range);
        assert_eq!(main.aabb, batch.shared_bounds);
        let canopy_near = batch.lod == LOD_NEAR && batch.species < BUSH;
        assert_eq!(
            main.parameters,
            if canopy_near {
                vec![(HANDS_OVER, 1.0)]
            } else {
                vec![]
            }
        );
        if batch.lod == LOD_IMPOSTOR {
            assert_eq!(multimesh.aabb, batch.mesh_bounds);
            assert_eq!(main.material, Some(u32::from(batch.species)));
            assert_eq!(main.shadow, Shadow::Off);
            assert!(installed.caster);
            let caster = &backend.instances[&slot.instance(Role::Caster).unwrap()];
            assert_eq!(
                (caster.shadow, caster.material),
                (Shadow::ShadowsOnly, Some(2 + u32::from(batch.species)))
            );
            let reflection = &backend.instances[&slot.instance(Role::Reflection).unwrap()];
            assert_eq!(
                (reflection.material, reflection.range, reflection.aabb),
                (main.material, [0.0; 2], main.aabb)
            );
        } else {
            assert_eq!(main.material, None);
            let casts = batch.species == ROCK
                || (batch.species == BUSH && batch.variant >= RULES.landscape_first_variant);
            if !canopy_near {
                assert_eq!(main.shadow, if casts { Shadow::On } else { Shadow::Off });
            }
        }
    }
    assert!(batches.next().is_none());
}

// A frustum without near or far planes: a wedge of half angle 35 degrees about `yaw`, open above
// and below, normals out.
fn wedge(eye: [f32; 3], yaw: f32) -> Planes {
    let side = |angle: f32| {
        let normal = [angle.cos(), 0.0, angle.sin()];
        [normal[0], 0.0, normal[2], normal[0] * eye[0] + normal[2] * eye[2]]
    };
    let open = [0.0, 1.0, 0.0, 1.0e6];
    let half = 35.0f32.to_radians();
    let quarter = std::f32::consts::FRAC_PI_2;
    [side(yaw + half + quarter), side(yaw - half - quarter), open, open, open, open]
}

// What a scenario draws of the near plants or the `impostors`: each row in world space with its
// mesh, material and `hands_over`, and how often; of the instances that `colour` (their colour
// pass) or else cast.
fn drawn_rows(backend: &Recorder, scenario: Scenario, impostors: bool, colour: bool) -> BTreeMap<(u32, Vec<u32>), usize> {
    let mut rows = BTreeMap::new();
    for (_, instance) in backend.visible(scenario) {
        let wanted = if colour {
            instance.shadow != Shadow::ShadowsOnly
        } else {
            instance.shadow != Shadow::Off
        };
        let multimesh = &backend.multimeshes[&instance.base];
        if !wanted || instance.material.is_some() != impostors {
            continue;
        }
        let stride = 12 + 4 * usize::from(multimesh.colors) + 4 * usize::from(multimesh.custom);
        let count = multimesh.visible_count.unwrap_or(multimesh.capacity) as usize;
        for row in multimesh.rows.chunks_exact(stride).take(count) {
            let mut row = row.to_vec();
            for axis in 0..3 {
                row[axis * 4 + 3] += instance.origin[axis];
            }
            row.extend(instance.material.map(|material| material as f32));
            row.extend(instance.parameters.iter().map(|(_, value)| *value));
            *rows.entry((multimesh.mesh.unwrap(), row.iter().map(|lane| lane.to_bits()).collect())).or_default() += 1;
        }
    }
    rows
}

// The rows of `layer`'s shown near batches that `view` holds within `margin(distance)` metres,
// by the engine's own culling (bounds and range).
fn rows_in_view(
    layer: &VegetationLayer,
    backend: &Recorder,
    (planes, eye): (Planes, [f32; 3]),
    margin: impl Fn(f32) -> f32,
) -> BTreeSet<(u32, Vec<u32>)> {
    let mut seen = BTreeSet::new();
    for patch in layer.installed.iter().filter(|(key, patch)| layer.is_drawn(**key) && !patch.hidden).map(|(_, patch)| patch) {
        for batch in patch.batches.iter().filter(|batch| batch.lod != LOD_IMPOSTOR && !batch.stand_in) {
            let slot = layer.pool.slot(batch.slot);
            let instance = &backend.instances[&slot.instance(Role::Main).unwrap()];
            let centre: [f32; 3] = std::array::from_fn(|axis| {
                instance.origin[axis] + instance.aabb.position[axis] + instance.aabb.size[axis] * 0.5
            });
            let distance = distance(centre, eye);
            if instance.range[1] > 0.0 && !(instance.range[0]..=instance.range[1]).contains(&distance) {
                continue;
            }
            let outside = planes.iter().map(|plane| {
                let reach: f32 = (0..3).map(|axis| instance.aabb.size[axis] * 0.5 * plane[axis].abs()).sum();
                (0..3).map(|axis| plane[axis] * centre[axis]).sum::<f32>() - reach - plane[3]
            });
            if outside.fold(f32::NEG_INFINITY, f32::max) > margin(distance) {
                continue;
            }
            for row in slot.kept_rows().chunks_exact(slot.kind().stride()) {
                let mut row = row.to_vec();
                for axis in 0..3 {
                    row[axis * 4 + 3] += instance.origin[axis];
                }
                row.extend(instance.parameters.iter().map(|(_, value)| *value));
                seen.insert((slot.kind().mesh, row.iter().map(|lane| lane.to_bits()).collect()));
            }
        }
    }
    seen
}

// `RENDER-158`: over a turning and moving camera, with patches arriving, replaced, hidden and
// freed, the merged looks draw every plant the patches' own instances would have drawn in the
// view, each once, none from outside the wider view or its range, and the shadows stay the same.
#[test]
fn merged_plants_draw_what_the_patches_drew() {
    let (mut backend, mut plain_backend) = (Recorder::new(), Recorder::new());
    let (mut merged, mut plain) = (layer(1024, 64), layer(1024, 64));
    let clock = StepClock::new(1.0);
    for layer in [&mut merged, &mut plain] {
        layer.set_mesh_bounds(vec![Aabb::new([-0.5, 0.0, -0.5], [1.0; 3]); MESH_COUNT]);
    }
    merged.set_merging(&mut backend, true);
    let mut serial = 0;
    let (mut drew, mut far, mut wrote) = (0, 0, 0);
    for step in 0..120i32 {
        // Patches about the origin come, are replaced, and go.
        let key = [step % 6 - 3, step / 6 % 6 - 3, 4];
        for (layer, backend) in [(&mut merged, &mut backend), (&mut plain, &mut plain_backend)] {
            if step < 60 {
                serial += 1;
                layer.deliver(delivery(key, serial, product(64, (step * 7 % 11) as usize, true, true)));
            } else if step % 7 == 0 {
                layer.free(backend, key);
            } else if step % 7 == 1 {
                layer.set_visible(backend, key, step % 2 == 0);
            } else if step % 7 == 2 {
                let over = step as f32;
                layer.set_hidden(backend, |low, _, _| low[0] > over);
            }
        }
        let eye = [(step % 40) as f32 * 9.0 - 150.0, 30.0, (step % 25) as f32 * 11.0 - 120.0];
        let view = (wedge(eye, step as f32 * 0.11), eye);
        for (layer, backend) in [(&mut merged, &mut backend), (&mut plain, &mut plain_backend)] {
            layer.set_camera(Some(eye));
            layer.refresh(backend);
            layer.install(backend, &mut FrameBudget::new(1.0e9), &clock, &nowhere, true);
            layer.take_spent().for_each(drop);
        }
        merged.draw_merged(&mut backend, Some(view));
        let rows = drawn_rows(&backend, Scenario::Main, false, true);
        assert!(rows.values().all(|&times| times == 1), "step {step}: a plant drawn twice");
        let rows: BTreeSet<_> = rows.into_keys().collect();
        let needed = rows_in_view(&plain, &plain_backend, view, |_| 0.0);
        assert!(needed.is_subset(&rows), "step {step}: a plant in the view is missing");
        // The margin is taken when a look is written; the camera moves on and turns until the
        // next writing, so only range and residence bind what is drawn beside the view.
        let allowed = rows_in_view(&plain, &plain_backend, view, |_| f32::INFINITY);
        assert!(rows.is_subset(&allowed), "step {step}: a plant gone or out of range is drawn");
        for impostors in [false, true] {
            let shadows = [&backend, &plain_backend].map(|backend| drawn_rows(backend, Scenario::Main, impostors, false));
            assert_eq!(shadows[0], shadows[1], "step {step}: shadows");
        }
        // The far trees: every one the patches drew, once; beside them at most those of a patch
        // the terrain hides, in a square with one it does not. The mirrors draw the same trees.
        let cards = drawn_rows(&backend, Scenario::Main, true, true);
        assert!(cards.values().all(|&times| times == 1), "step {step}: a far tree drawn twice");
        let mirrored = drawn_rows(&backend, Scenario::Reflection, true, true);
        assert_eq!(mirrored, drawn_rows(&plain_backend, Scenario::Reflection, true, true), "step {step}: mirrors");
        assert!(cards.keys().all(|row| mirrored.contains_key(row)), "step {step}: a far tree gone is drawn");
        let plain_cards = drawn_rows(&plain_backend, Scenario::Main, true, true);
        assert!(plain_cards.keys().all(|row| cards.contains_key(row)), "step {step}: a far tree is missing");
        far += plain_cards.len();
        drew += needed.len();
        // The same frame again writes nothing.
        let commands = backend.commands.len();
        merged.draw_merged(&mut backend, Some(view));
        assert_eq!(backend.commands.len(), commands);
        wrote = merged.merged().written()[0];
    }
    assert!(drew > 1000 && far > 1000 && wrote > 100, "{drew} {far} {wrote}");
    // The mirrors' world goes and comes back.
    for (layer, backend) in [(&mut merged, &mut backend), (&mut plain, &mut plain_backend)] {
        layer.drop_reflections(backend);
        layer.redraw_reflections(backend);
        layer.draw_merged(backend, None);
    }
    let mirrors = |backend: &Recorder| drawn_rows(backend, Scenario::Reflection, true, true);
    assert_eq!(mirrors(&backend), mirrors(&plain_backend));
    // Apart again, each patch draws as it did.
    merged.set_merging(&mut backend, false);
    merged.draw_merged(&mut backend, None);
    assert_eq!(mirrors(&backend), mirrors(&plain_backend));
    for impostors in [false, true] {
        let drawn = [&backend, &plain_backend].map(|backend| drawn_rows(backend, Scenario::Main, impostors, true));
        assert_eq!(drawn[0], drawn[1]);
    }
}
