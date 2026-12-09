// SPDX-License-Identifier: GPL-3.0-or-later

//! `footprint PART model|mesh|solid|box` (`BUILD-06`): a mesh part's `footprint` copied from its
//! model's facts sidecar, proposed from its model's ground band where it has none (`mesh`, round
//! F3, [`mesh`]), a free solid's rectangle added to it as a further ring, or the key removed so
//! the part's box is its wall again. The sidecar is the pack's ledger
//! (`model_sources/<asset_id>.json`) unless `--sidecar` names a ledger or sidecar file (a setback
//! copy shares its model but has no ledger of its own); one whose bounds differ from the part's
//! model is refused. The copy notes any solid the model's `LOD0` has at ground level outside the
//! ring but inside the box (a slice of its triangles between [`SLICE_M`]), so the author can add
//! a ring for one that touches paving, a route or a bay. Authoring only: O(model triangles +
//! samples), once per command.

use super::document::Asset;
use super::ops::find;
use crate::assets::authoring::model_draft::sidecar::Facts;
use std::collections::BTreeSet;
use std::path::Path;

mod mesh;

/// The ground slice the note reads, metres above the model's ground: above a floor slab or
/// paving, below a window sill.
const SLICE_M: [f32; 2] = [0.05, 0.3];
// A sidecar's bounds and the model's may differ by this, metres (the sidecar rounds to 0.1 mm).
const BOUNDS_TOLERANCE_M: f64 = 0.001;
// Samples this close to the ring are its own wall faces.
const WALL_FACE_M: f32 = 0.05;
// How far apart samples lie along a sliced edge, and the cell size that joins them into solids.
const SAMPLE_M: f32 = 0.1;
const CELL_M: f32 = 0.25;
// The note lists at most this many solids.
const MAX_LISTED: usize = 12;

/// The footprint command's source: the model's sidecar, or the box.
pub(super) enum Source<'a> {
    /// The model's outer wall ring, from the ledger or the named sidecar file.
    Model { sidecar: Option<&'a str> },
    /// A ring proposed from the model's `LOD0` ground band, for a model without a sidecar.
    Mesh,
    /// A free solid the outer ring leaves out (a pillar, a column, a bin): its plan rectangle,
    /// part-local `[min, max]`, appended as a further ring.
    Solid([[f32; 2]; 2]),
    /// No footprint: the part's plan box is its wall.
    Box,
}

/// Sets or removes mesh part `part`'s footprint; returns what it did, with the ground-solid
/// note.
pub(super) fn footprint(asset: &mut Asset, part: &str, source: Source) -> Result<String, String> {
    let index = find(asset.params(), "mesh_parts", part)?;
    let sidecar = match source {
        Source::Box => {
            let entry = &mut asset.params_mut()["mesh_parts"][index];
            let had = entry.as_object_mut().and_then(|e| e.remove("footprint")).is_some();
            return Ok(if had {
                format!("mesh part #{index}: footprint removed, its box is its wall")
            } else {
                format!("mesh part #{index} has no footprint: its box is its wall")
            });
        }
        Source::Solid(rect) => return add_solid(asset, index, rect),
        Source::Mesh => return from_mesh(asset, index),
        Source::Model { sidecar } => sidecar,
    };
    let facts = read_facts(asset, sidecar)?;
    let bounds = asset
        .part_bounds
        .get(index * 6..index * 6 + 6)
        .filter(|b| b[3] - b[0] >= 0.001)
        .ok_or("The part has no bounds read from its model")?
        .to_vec();
    let stated = facts.bounds.min.into_iter().chain(facts.bounds.max);
    let off = stated
        .zip(&bounds)
        .map(|(s, &b)| (s - f64::from(b)).abs())
        .fold(0.0, f64::max);
    if off > BOUNDS_TOLERANCE_M {
        return Err(format!(
            "the sidecar of {} states bounds {:?}..{:?}, the part's model has {:?}..{:?} ({off:.3} m apart): it describes another export of the model",
            facts.name, facts.bounds.min, facts.bounds.max, &bounds[..3], &bounds[3..]
        ));
    }
    let rings = facts.part_footprint();
    let mut said = format!(
        "mesh part #{index}: footprint from {}'s sidecar, {} points",
        facts.name,
        rings[0].len()
    );
    let file = asset.params()["mesh_parts"][index]["lods"][0]["file"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    match ground_solids(&asset.dir.join(&file), &rings[0], &bounds) {
        Ok(solids) if solids.is_empty() => {}
        Ok(solids) => {
            let listed: Vec<String> = solids
                .iter()
                .take(MAX_LISTED)
                .map(|[a, b]| format!("x {:.2}..{:.2}, z {:.2}..{:.2}", a[0], b[0], a[1], b[1]))
                .collect();
            let more = solids.len().saturating_sub(MAX_LISTED);
            said.push_str(&format!(
                "\nnote: {file} has solids {}-{} m above ground outside the footprint but inside the box (part-local): {}{}. A car, a truck or a walker may now pass there: add a ring to the footprint for each that touches paving, a route or a bay.",
                SLICE_M[0],
                SLICE_M[1],
                listed.join("; "),
                if more > 0 { format!("; and {more} more") } else { String::new() }
            ));
        }
        Err(error) => said.push_str(&format!("\nnote: the ground slice of {file} was not read: {error}")),
    }
    asset.params_mut()["mesh_parts"][index]["footprint"] = serde_json::json!(rings);
    Ok(said)
}

// Part `index`'s footprint as the ring proposed from its `LOD0`'s ground band (its only ring),
// written through the tool's edit like every edit: `--dry-run` shows it, `--check` checks it.
fn from_mesh(asset: &mut Asset, index: usize) -> Result<String, String> {
    let bounds = asset
        .part_bounds
        .get(index * 6..index * 6 + 6)
        .filter(|b| b[3] - b[0] >= 0.001)
        .ok_or("The part has no bounds read from its model")?
        .to_vec();
    let file = asset.params()["mesh_parts"][index]["lods"][0]["file"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let ring = mesh::mesh_ring(&asset.dir.join(&file), &bounds)?;
    let area = crate::assets::asset::geometry::signed_area(&ring);
    let box_area = (bounds[3] - bounds[0]) * (bounds[5] - bounds[2]);
    let said = format!(
        "mesh part #{index}: footprint proposed from {file}'s ground band, {} points, {area:.1} m² of the box's {box_area:.1} m²: check it by eye (steps, plinths and low yard walls count as wall; notches under 2.5 m close)",
        ring.len()
    );
    asset.params_mut()["mesh_parts"][index]["footprint"] = serde_json::json!([ring]);
    Ok(said)
}

// Appends the rectangle `[min, max]` (part-local) to part `index`'s footprint as a ring wound
// positively, refused unless the part has its model's ring and the rectangle lies inside the
// part's bounds within the manifest's tolerance.
fn add_solid(asset: &mut Asset, index: usize, [a, b]: [[f32; 2]; 2]) -> Result<String, String> {
    use crate::assets::asset::walls::{FOOTPRINT_BOUNDS_TOLERANCE_M, FOOTPRINT_MAX_RINGS};
    if !(b[0] > a[0] && b[1] > a[1]) {
        return Err("A solid needs X0 < X1 and Z0 < Z1".into());
    }
    let bounds = asset
        .part_bounds
        .get(index * 6..index * 6 + 6)
        .filter(|b| b[3] - b[0] >= 0.001)
        .ok_or("The part has no bounds read from its model")?
        .to_vec();
    let tolerance = FOOTPRINT_BOUNDS_TOLERANCE_M;
    if a[0] < bounds[0] - tolerance
        || a[1] < bounds[2] - tolerance
        || b[0] > bounds[3] + tolerance
        || b[1] > bounds[5] + tolerance
    {
        return Err(format!(
            "the solid x {}..{}, z {}..{} leaves the part's bounds x {}..{}, z {}..{}",
            a[0], b[0], a[1], b[1], bounds[0], bounds[3], bounds[2], bounds[5]
        ));
    }
    let footprint = &mut asset.params_mut()["mesh_parts"][index]["footprint"];
    let rings = footprint.as_array_mut().filter(|rings| !rings.is_empty()).ok_or(
        "The part has no footprint: copy its model's ring first (footprint PART model)",
    )?;
    if rings.len() >= FOOTPRINT_MAX_RINGS {
        return Err(format!("The footprint holds {FOOTPRINT_MAX_RINGS} rings already"));
    }
    rings.push(serde_json::json!([[a[0], a[1]], [b[0], a[1]], [b[0], b[1]], [a[0], b[1]]]));
    Ok(format!(
        "mesh part #{index}: footprint ring {} added, a solid x {}..{}, z {}..{}",
        rings.len() - 1,
        a[0],
        b[0],
        a[1],
        b[1]
    ))
}

// The sidecar: the named file (a ledger entry or a sidecar), else the pack's ledger of the asset.
pub(super) fn read_facts(asset: &Asset, sidecar: Option<&str>) -> Result<Facts, String> {
    use crate::assets::authoring::model_draft::sidecar;
    if let Some(file) = sidecar {
        let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
        let value: serde_json::Value =
            serde_json::from_str(&text).map_err(|e| format!("{file}: {e}"))?;
        // A ledger entry holds the sidecar under `sidecar`.
        let value = value.get("sidecar").cloned().unwrap_or(value);
        return Facts::from_value(value).map_err(|e| format!("{file}: {e}"));
    }
    let pack = asset
        .dir
        .parent()
        .and_then(Path::parent)
        .ok_or("the asset is not inside a pack's assets folder")?;
    let asset_id = asset.params()["asset_id"].as_str().unwrap_or_default();
    sidecar::read_ledger(pack, asset_id)?.ok_or_else(|| {
        format!(
            "{} has no model ledger: name the model's sidecar with --sidecar FILE",
            sidecar::ledger_path(pack, asset_id).display()
        )
    })
}

/// The solids the model at `path` has between [`SLICE_M`] above its ground outside `ring` (by
/// more than a wall face) but inside its part-local `bounds` (six floats), as plan boxes
/// `[min, max]`, part-local, largest first: each sliced triangle sampled along its edges every
/// [`SAMPLE_M`], the samples joined through touching [`CELL_M`] cells. O(triangles + samples).
pub(super) fn ground_solids(
    path: &Path,
    ring: &[[f32; 2]],
    bounds: &[f32],
) -> Result<Vec<[[f32; 2]; 2]>, String> {
    let ground = bounds[1];
    let band = [ground + SLICE_M[0], ground + SLICE_M[1]];
    let triangles = crate::assets::authoring::glb_bounds::glb_triangles(path)?;
    let mut cells: BTreeSet<(i32, i32)> = BTreeSet::new();
    let mut extents: std::collections::BTreeMap<(i32, i32), [[f32; 2]; 2]> = Default::default();
    let mut slice = Vec::new();
    for triangle in &triangles {
        clip_to_band(triangle, band, &mut slice);
        for i in 0..slice.len() {
            let (a, b) = (slice[i], slice[(i + 1) % slice.len()]);
            let steps = ((b[0] - a[0]).hypot(b[1] - a[1]) / SAMPLE_M).ceil().max(1.0) as usize;
            for k in 0..steps {
                let t = k as f32 / steps as f32;
                let p = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
                let in_box = p[0] >= bounds[0] && p[0] <= bounds[3] && p[1] >= bounds[2] && p[1] <= bounds[5];
                if !in_box || inside(ring, p) || near_outline(ring, p) {
                    continue;
                }
                let cell = ((p[0] / CELL_M).floor() as i32, (p[1] / CELL_M).floor() as i32);
                cells.insert(cell);
                let extent = extents.entry(cell).or_insert([p, p]);
                *extent = [
                    [extent[0][0].min(p[0]), extent[0][1].min(p[1])],
                    [extent[1][0].max(p[0]), extent[1][1].max(p[1])],
                ];
            }
        }
    }
    // Touching cells (eight neighbours) are one solid; cells in order, so the list is the same
    // on every run.
    let mut solids = Vec::new();
    while let Some(&start) = cells.iter().next() {
        cells.remove(&start);
        let mut stack = vec![start];
        let mut extent = extents[&start];
        while let Some((x, z)) = stack.pop() {
            for dx in -1..=1 {
                for dz in -1..=1 {
                    if cells.remove(&(x + dx, z + dz)) {
                        let e = extents[&(x + dx, z + dz)];
                        extent = [
                            [extent[0][0].min(e[0][0]), extent[0][1].min(e[0][1])],
                            [extent[1][0].max(e[1][0]), extent[1][1].max(e[1][1])],
                        ];
                        stack.push((x + dx, z + dz));
                    }
                }
            }
        }
        solids.push(extent);
    }
    let area = |[a, b]: &[[f32; 2]; 2]| (b[0] - a[0]).max(SAMPLE_M) * (b[1] - a[1]).max(SAMPLE_M);
    solids.sort_by(|a, b| area(b).total_cmp(&area(a)));
    Ok(solids)
}

// The plan points of the triangle's part between heights `band`: the triangle clipped by both
// planes (Sutherland-Hodgman), dropped to `[x, z]`.
fn clip_to_band(triangle: &[[f32; 3]; 3], band: [f32; 2], out: &mut Vec<[f32; 2]>) {
    let mut polygon: Vec<[f32; 3]> = triangle.to_vec();
    for (height, keep_above) in [(band[0], true), (band[1], false)] {
        let keep = |p: &[f32; 3]| if keep_above { p[1] >= height } else { p[1] <= height };
        let mut next = Vec::with_capacity(polygon.len() + 1);
        for i in 0..polygon.len() {
            let (a, b) = (polygon[i], polygon[(i + 1) % polygon.len()]);
            if keep(&a) {
                next.push(a);
            }
            if keep(&a) != keep(&b) {
                let t = (height - a[1]) / (b[1] - a[1]);
                next.push(std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t));
            }
        }
        polygon = next;
        if polygon.is_empty() {
            break;
        }
    }
    out.clear();
    out.extend(polygon.iter().map(|p| [p[0], p[2]]));
}

fn inside(ring: &[[f32; 2]], p: [f32; 2]) -> bool {
    let mut odd = false;
    for i in 0..ring.len() {
        let (a, b) = (ring[i], ring[(i + ring.len() - 1) % ring.len()]);
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < a[0] + (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1])
        {
            odd = !odd;
        }
    }
    odd
}

fn near_outline(ring: &[[f32; 2]], p: [f32; 2]) -> bool {
    (0..ring.len()).any(|i| {
        let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
        let d = [b[0] - a[0], b[1] - a[1]];
        let len2 = d[0] * d[0] + d[1] * d[1];
        let t = if len2 > 0.0 {
            (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (a[0] + d[0] * t - p[0]).hypot(a[1] + d[1] * t - p[1]) <= WALL_FACE_M
    })
}
