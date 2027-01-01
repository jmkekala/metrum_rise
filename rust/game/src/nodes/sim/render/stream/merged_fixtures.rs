// SPDX-License-Identifier: GPL-3.0-or-later

//! What the tests of the layers that draw through [`super::merged`] share: a camera to draw for,
//! and what a recorder holds of it, by the engine's own culling.

use super::backend::recorder::Recorder;
use super::backend::{Scenario, Shadow};
use super::merged::Seen;
use std::collections::BTreeMap;

/// Instances drawn, each by its mesh, material and the bits of its row in world space, and how
/// often.
pub(crate) type Rows = BTreeMap<(u32, Option<u32>, Vec<u32>), usize>;

/// A camera at `eye` without near or far planes: a wedge of half angle 35 degrees about `yaw`, open
/// above and below, normals out.
pub(crate) fn wedge(eye: [f32; 3], yaw: f32) -> Seen {
    let side = |angle: f32| {
        let normal = [angle.cos(), 0.0, angle.sin()];
        [normal[0], 0.0, normal[2], normal[0] * eye[0] + normal[2] * eye[2]]
    };
    let open = [0.0, 1.0, 0.0, 1.0e6];
    let half = 35.0f32.to_radians();
    let quarter = std::f32::consts::FRAC_PI_2;
    ([side(yaw + half + quarter), side(yaw - half - quarter), open, open, open, open], eye)
}

/// What `scenario` draws, of the instances in their colour pass or else of those that cast.
pub(crate) fn drawn(backend: &Recorder, scenario: Scenario, colour: bool) -> Rows {
    rows(backend, scenario, colour, |_, _, _| true)
}

/// What the main scenario draws in colour for a camera, as the engine culls each instance: its
/// bounds with its extra margin, no farther outside the view than `beside_m`, its range from their
/// centre.
pub(crate) fn drawn_for(backend: &Recorder, (planes, eye): Seen, beside_m: f32) -> Rows {
    rows(backend, Scenario::Main, true, |low, high, range| {
        let centre: [f32; 3] = std::array::from_fn(|axis| (low[axis] + high[axis]) * 0.5);
        let distance = (0..3).map(|axis| (centre[axis] - eye[axis]).powi(2)).sum::<f32>().sqrt();
        let ranges = distance >= range[0] && (range[1] <= 0.0 || distance <= range[1]);
        ranges
            && planes.iter().all(|plane| {
                let reach: f32 = (0..3).map(|axis| (high[axis] - low[axis]) * 0.5 * plane[axis].abs()).sum();
                (0..3).map(|axis| plane[axis] * centre[axis]).sum::<f32>() - reach - plane[3] <= beside_m
            })
    })
}

fn rows(
    backend: &Recorder,
    scenario: Scenario,
    colour: bool,
    seen: impl Fn([f32; 3], [f32; 3], [f32; 2]) -> bool,
) -> Rows {
    let mut out = Rows::new();
    for (_, instance) in backend.visible(scenario) {
        let passes = if colour {
            instance.shadow != Shadow::ShadowsOnly
        } else {
            instance.shadow != Shadow::Off
        };
        let multimesh = &backend.multimeshes[&instance.base];
        let bounds = if instance.aabb.is_zero_size() { multimesh.aabb } else { instance.aabb };
        let low: [f32; 3] =
            std::array::from_fn(|axis| instance.origin[axis] + bounds.position[axis] - instance.extra_margin);
        let high = std::array::from_fn(|axis| low[axis] + bounds.size[axis] + 2.0 * instance.extra_margin);
        if !passes || !seen(low, high, instance.range) {
            continue;
        }
        let stride = 12 + 4 * usize::from(multimesh.colors) + 4 * usize::from(multimesh.custom);
        let count = multimesh.visible_count.unwrap_or(multimesh.capacity) as usize;
        for row in multimesh.rows.chunks_exact(stride).take(count) {
            let mut row = row.to_vec();
            for axis in 0..3 {
                row[axis * 4 + 3] += instance.origin[axis];
            }
            let row = row.iter().map(|lane| lane.to_bits()).collect();
            *out.entry((multimesh.mesh.unwrap(), instance.material, row)).or_default() += 1;
        }
    }
    out
}

/// Asserts that the `merged` recorder draws for `view` what the `plain` one's batches draw, each
/// once, beside the view nothing gone or out of its range, and the same shadows and mirrors.
pub(crate) fn assert_draws_alike(merged: &Recorder, plain: &Recorder, view: Seen, step: usize) -> usize {
    let colour = drawn(merged, Scenario::Main, true);
    assert!(colour.values().all(|&times| times == 1), "step {step}: an instance drawn twice");
    let needed = drawn_for(plain, view, 0.0);
    assert!(needed.keys().all(|row| colour.contains_key(row)), "step {step}: an instance in view is missing");
    let allowed = drawn_for(plain, view, f32::INFINITY);
    assert!(colour.keys().all(|row| allowed.contains_key(row)), "step {step}: one gone or out of range is drawn");
    for scenario in [Scenario::Main, Scenario::Reflection] {
        assert_eq!(drawn(merged, scenario, false), drawn(plain, scenario, false), "step {step}: shadows");
    }
    let mirrors = [merged, plain].map(|backend| drawn(backend, Scenario::Reflection, true));
    assert_eq!(mirrors[0], mirrors[1], "step {step}: mirrors");
    needed.len()
}
