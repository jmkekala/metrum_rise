// SPDX-License-Identifier: GPL-3.0-or-later

//! The steps before a building's main entrance, measured from its model (`RENDER-149`,
//! docs/asset_editor.md "Steps before a door"). The one measurement behind the asset editor's
//! export, the model draft (which publishes through that export) and `metrum-asset`: the same
//! parts and door give the same value from each, and nobody types it.
//!
//! The model's surface is read every [`SAMPLE_M`] from the door along the way the game's walkers
//! take ([`walked_way`]), from the nearest tier of every part. What is higher than
//! [`MAX_STEPS_HEIGHT_M`] (a canopy, a hand rail, a wall) or narrower than a foot's width (a post,
//! a rail beside the way) is no step. A flight then becomes one slope through the middles of its
//! treads, so a walker on it is never more than half a step off them, and a landing stays level.
//! A ramp has no risers and gets no value.
//!
//! Only the main entrance is measured: the game's walkers use no other door.
//!
//! Authoring only, once per export: O(model triangles + samples x triangles near the way), and one
//! registration of the asset for its way.

use super::glb_bounds::{glb_bounds, glb_triangles};
use crate::assets::asset::door_steps::{MAX_STEPS_HEIGHT_M, STEPS_REACH_M};
use crate::assets::registry::AssetEntry;
use crate::assets::{AssetManifest, AssetRegistry};
use crate::nodes::sim::asset_export::{ExportParams, validated_tomls};
use crate::simulation::buildings::allocator::main_entrance_anchor;
use crate::simulation::parcels::plot::PlotChoice;
use std::path::PathBuf;

/// How far apart the surface is read along the way, metres.
const SAMPLE_M: f32 = 0.02;
// The surface is read this far to either side of the way too; the middle one of the three counts.
const FOOT_M: f32 = 0.15;
// A surface lower than this is the ground, metres.
const GROUND_M: f32 = 0.05;
// Two readings further apart than this have a riser between them.
const RISER_M: f32 = 0.04;
// The highest rise walked in one step, metres.
const MAX_RISE_M: f32 = 0.25;
// A surface shorter than this along the way is no tread: an edge, a post, a gap before a wall.
const MIN_TREAD_M: f32 = 0.1;
// Risers nearer than this belong to one flight; more is a landing between two.
const LANDING_M: f32 = 0.6;
// A flight of one riser is sloped over this much.
const LONE_TREAD_M: f32 = 0.3;
// The door point may lie this far inside a wall or on its threshold: the height past it counts.
const IN_WALL_M: f32 = 0.6;

/// What was found before one main entrance.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct DoorSteps {
    /// The model's surface under the way as read, `[distance, height]` every [`SAMPLE_M`].
    pub(crate) surface: Vec<[f32; 2]>,
    /// The value: `[distance, height]` from the door out, the last at 0; empty without steps.
    pub(crate) steps: Vec<[f32; 2]>,
    /// Why a door with something before it has no value.
    pub(crate) note: Option<String>,
}

impl DoorSteps {
    /// What the tool says of the door: its value, or that it has none and why.
    pub(crate) fn words(&self) -> String {
        if let Some(note) = &self.note {
            return format!("no steps: {note}");
        }
        let (Some(first), Some(last)) = (self.steps.first(), self.steps.last()) else {
            return "no steps".into();
        };
        let points: Vec<String> =
            self.steps.iter().map(|[d, h]| format!("{d:.2} m: {h:.2}")).collect();
        format!("steps {:.2} m high at the door, {:.2} m out ({})", first[1], last[0], points.join(", "))
    }
}

/// The export's manifests of `params` with the steps before its main entrance measured from
/// `models`, the nearest tier's file of each mesh part, whatever value `params` held. A model that
/// cannot be read leaves the door without a value and never fails the export.
pub(crate) fn measured_tomls(
    params: &mut ExportParams,
    models: &[PathBuf],
) -> Result<((String, String), DoorSteps), String> {
    for anchor in &mut params.anchors {
        anchor.steps.clear();
    }
    let tomls = validated_tomls(params)?;
    let manifest: AssetManifest = tomls.0.parse().map_err(|e| format!("validation error: {e}"))?;
    let Some(main) = main_entrance_anchor(&manifest.anchors)
        .and_then(|main| manifest.anchors.iter().position(|a| std::ptr::eq(a, main)))
    else {
        return Ok((tomls, DoorSteps::default()));
    };
    let found = before_door(manifest, main, models).unwrap_or_else(|error| DoorSteps {
        note: Some(format!("they were not measured: {error}")),
        ..DoorSteps::default()
    });
    if found.steps.is_empty() {
        return Ok((tomls, found));
    }
    params.anchors[main].steps.clone_from(&found.steps);
    Ok((validated_tomls(params)?, found))
}

// The steps before anchor `main` of `manifest`.
fn before_door(
    mut manifest: AssetManifest,
    main: usize,
    models: &[PathBuf],
) -> Result<DoorSteps, String> {
    let mut near = Vec::new();
    let [door_x, _, door_z] = manifest.anchors[main].position;
    let door = [door_x, door_z];
    for (part, model) in manifest.mesh_parts.iter_mut().zip(models) {
        part.imported_bounds = Some(glb_bounds(model)?);
        // A yard prop is no part of the building: a generated plot leaves it out.
        if part.yard {
            continue;
        }
        let place = part.local_transform();
        near.extend(
            glb_triangles(model)?
                .into_iter()
                .map(|t| t.map(|p| place.transform_point3(p.into()).to_array()))
                .filter(|t| may_be_walked(t, door)),
        );
    }
    let id = manifest.qualified_id("measured");
    let mut registry = AssetRegistry::new();
    registry.register("measured", manifest, String::new());
    let entry = registry.get(&id).ok_or("the asset does not register")?;
    Ok(steps_along(&walked_way(entry, door), &near))
}

// Whether triangle `t` has a point below the highest step within the steps' reach of `door`.
fn may_be_walked(t: &[[f32; 3]; 3], door: [f32; 2]) -> bool {
    let reach = STEPS_REACH_M + FOOT_M;
    let low = |axis: usize| t.iter().map(|p| p[axis]).fold(f32::INFINITY, f32::min);
    let high = |axis: usize| t.iter().map(|p| p[axis]).fold(f32::NEG_INFINITY, f32::max);
    let beside = |axis: usize, d: f32| low(axis) <= d + reach && high(axis) >= d - reach;
    low(1) <= MAX_STEPS_HEIGHT_M && high(1) > 0.0 && beside(0, door[0]) && beside(2, door[1])
}

// The way walkers take from `door` out, asset-local: that of the generated plot the building grows
// on, else its own paved way, else the straight line to its street.
fn walked_way(entry: &AssetEntry, door: [f32; 2]) -> Vec<[f32; 2]> {
    let way = match &entry.plots {
        Some(Ok(plots)) => plots.site(PlotChoice::NONE).and_then(|site| site.door_way.as_deref()),
        _ => entry.door_way.as_deref(),
    };
    if let Some(way) = way.filter(|way| way.len() > 1) {
        return way.to_vec();
    }
    let [x, _, z] = entry.manifest.building_frontage_forward();
    vec![door, [door[0] + x, door[1] + z]]
}

// The steps under `way`, door first, by the triangles near it. O(samples x triangles).
fn steps_along(way: &[[f32; 2]], triangles: &[[[f32; 3]; 3]]) -> DoorSteps {
    let mut surface = Vec::new();
    for ([x, z], [ax, az]) in walked_points(way) {
        let mut three = [-FOOT_M, 0.0, FOOT_M]
            .map(|side| surface_at([x + az * side, z - ax * side], triangles));
        three.sort_unstable_by(f32::total_cmp);
        surface.push([surface.len() as f32 * SAMPLE_M, three[1]]);
    }
    let heights: Vec<f32> = surface.iter().map(|s| s[1]).collect();
    let (steps, note) = match profile(&heights) {
        Ok(steps) => (steps, None),
        Err(note) => (Vec::new(), Some(note)),
    };
    DoorSteps { surface, steps, note }
}

// The points of `way` whose straight distance from the door grows by [`SAMPLE_M`] each, up to
// [`STEPS_REACH_M`], each with the way's direction there. The last leg goes on straight, so a way
// that ends on the steps is read to their foot.
fn walked_points(way: &[[f32; 2]]) -> Vec<([f32; 2], [f32; 2])> {
    let door = way[0];
    let mut out = Vec::new();
    for (leg, w) in way.windows(2).enumerate() {
        let (dx, dz) = (w[1][0] - w[0][0], w[1][1] - w[0][1]);
        let long = dx.hypot(dz);
        if long < 1e-4 {
            continue;
        }
        let along = [dx / long, dz / long];
        let end = if leg + 2 == way.len() { long + 2.0 * STEPS_REACH_M } else { long };
        for k in 0..=(end / SAMPLE_M * 4.0) as usize {
            let s = k as f32 * SAMPLE_M * 0.25;
            let p = [w[0][0] + along[0] * s, w[0][1] + along[1] * s];
            let d = (p[0] - door[0]).hypot(p[1] - door[1]);
            if d > STEPS_REACH_M {
                return out;
            }
            if d + 1e-4 >= out.len() as f32 * SAMPLE_M {
                out.push((p, along));
            }
        }
    }
    out
}

// The highest surface at `[x, z]` no higher than a step may lie, or the ground.
fn surface_at([x, z]: [f32; 2], triangles: &[[[f32; 3]; 3]]) -> f32 {
    let mut top = 0.0_f32;
    for [a, b, c] in triangles {
        let area = (b[2] - c[2]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[2] - c[2]);
        if area.abs() < 1e-9 {
            continue;
        }
        let u = ((b[2] - c[2]) * (x - c[0]) + (c[0] - b[0]) * (z - c[2])) / area;
        let v = ((c[2] - a[2]) * (x - c[0]) + (a[0] - c[0]) * (z - c[2])) / area;
        if u < 0.0 || v < 0.0 || u + v > 1.0 {
            continue;
        }
        let y = u * a[1] + v * b[1] + (1.0 - u - v) * c[1];
        if y <= MAX_STEPS_HEIGHT_M {
            top = top.max(y);
        }
    }
    top
}

// The value for the surface `heights`, read every [`SAMPLE_M`] from the door out: empty without
// steps, the reason where they cannot be walked.
fn profile(heights: &[f32]) -> Result<Vec<[f32; 2]>, String> {
    let mut treads = treads(heights);
    // The door point inside a wall, or on a threshold too high for a step: the height past it.
    if let [first, second, ..] = treads[..]
        && first.end_m <= IN_WALL_M
        && second.height > GROUND_M
        && (second.height > first.height || first.height - second.height > MAX_RISE_M)
    {
        treads.remove(0);
    }
    let Some(ground) = treads.iter().position(|t| t.height < GROUND_M) else {
        let far = heights.len() as f32 * SAMPLE_M;
        return Err(format!("the way does not reach the ground within {far:.1} m of the door"));
    };
    for w in treads[..=ground].windows(2) {
        let rise = (w[0].height - w[1].height).abs();
        if rise > MAX_RISE_M {
            let at = w[0].end_m;
            return Err(format!("a rise of {rise:.2} m at once, {at:.1} m from the door, is not walkable"));
        }
    }
    if ground == 0 {
        return Ok(Vec::new());
    }
    // Each flight is one slope through the middles of its treads: from half a tread inside its
    // first riser to half a tread past its last. Riser `r` ends tread `r`.
    let round = |v: f32| (v * 100.0).round() / 100.0;
    let mut steps = vec![[0.0, round(treads[0].height)]];
    let mut first = 0;
    while first < ground {
        let down = |r: usize| treads[r].height > treads[r + 1].height;
        let mut last = first;
        while last + 1 < ground
            && treads[last + 1].end_m - treads[last].end_m < LANDING_M
            && down(last + 1) == down(first)
        {
            last += 1;
        }
        let (top, foot) = (treads[first].end_m, treads[last].end_m);
        let tread = if last > first { (foot - top) / (last - first) as f32 } else { LONE_TREAD_M };
        if top > tread * 0.5 {
            steps.push([round(top - tread * 0.5), round(treads[first].height)]);
        }
        let height = if last + 1 == ground { 0.0 } else { round(treads[last + 1].height) };
        steps.push([round(foot + tread * 0.5), height]);
        first = last + 1;
    }
    steps.dedup_by(|next, before| next[0] <= before[0]);
    Ok(steps)
}

// A level part of the surface: how high it lies and how far from the door it ends.
#[derive(Clone, Copy)]
struct Tread {
    height: f32,
    end_m: f32,
}

// The treads of `heights` from the door out, what is too short to be one left out.
fn treads(heights: &[f32]) -> Vec<Tread> {
    let shortest = (MIN_TREAD_M / SAMPLE_M).round() as usize;
    let mut out: Vec<Tread> = Vec::new();
    let mut from = 0;
    for to in 1..=heights.len() {
        if to < heights.len() && (heights[to] - heights[to - 1]).abs() <= RISER_M {
            continue;
        }
        // The riser lies between two readings.
        let end_m = (to as f32 - 0.5) * SAMPLE_M;
        let height = heights[(from + to) / 2];
        match out.last_mut() {
            // Still the last one, behind a rail or a post.
            Some(before) if (before.height - height).abs() <= RISER_M => before.end_m = end_m,
            _ if to - from >= shortest => out.push(Tread { height, end_m }),
            _ => {}
        }
        from = to;
    }
    out
}

#[cfg(test)]
#[path = "door_steps_tests.rs"]
mod tests;
