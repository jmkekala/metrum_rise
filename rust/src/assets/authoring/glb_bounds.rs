// SPDX-License-Identifier: GPL-3.0-or-later

//! A model's imported bounds without Godot (`TOOLS-52`): the mesh-root box the game's import
//! (`nodes/sim/bridge/assets/mesh_bounds.rs`) and the asset editor's preview take from a `.glb`,
//! read from its JSON chunk. The import measures from the generated scene's root and skips the
//! root's own transform: a scene of one root node becomes that root, so its transform is dropped
//! and its children's apply (`TOOLS-54` round G1 found the parking pack's heater posts and sign,
//! whose single root node is moved, read 1.34 m and 2.61 m off the game's bounds before); a
//! scene of several roots is generated under a new root, so every glTF node's transform applies.
//! Each mesh contributes its primitives' `POSITION` bounds (the accessors' `min`/`max`, which
//! glTF requires) through its node's transform, in `f32` as Godot's `Transform3D * AABB` lays
//! them. Authoring only: once per model per command, O(nodes + primitives).

use super::files::read_gltf;
use serde_json::Value;
use std::path::Path;

/// The imported bounds `[min, max]` of the model at `path`, as the game's import reads them.
pub(crate) fn glb_bounds(path: &Path) -> Result<[[f32; 3]; 2], String> {
    let gltf = read_gltf(path)?;
    let scene = gltf["scene"].as_u64().unwrap_or(0) as usize;
    let roots = gltf["scenes"][scene]["nodes"]
        .as_array()
        .ok_or_else(|| format!("no scene nodes in '{}'", path.display()))?;
    let mut bounds: Option<[[f32; 3]; 2]> = None;
    // A single root is the generated scene's root, whose own transform the import skips.
    let single_root = roots.len() == 1;
    let mut stack: Vec<(usize, Affine, bool)> = roots
        .iter()
        .filter_map(Value::as_u64)
        .map(|node| (node as usize, Affine::IDENTITY, single_root))
        .collect();
    let mut visited = 0;
    while let Some((index, parent, is_root)) = stack.pop() {
        visited += 1;
        if visited > 1_000_000 {
            return Err(format!("node cycle in '{}'", path.display()));
        }
        let node = &gltf["nodes"][index];
        if !node.is_object() {
            return Err(format!("missing node {index} in '{}'", path.display()));
        }
        let transform = if is_root { parent } else { parent.then(&node_transform(node)) };
        if let Some(mesh) = node["mesh"].as_u64() {
            for primitive in gltf["meshes"][mesh as usize]["primitives"]
                .as_array()
                .into_iter()
                .flatten()
            {
                let Some(accessor) = primitive["attributes"]["POSITION"].as_u64() else {
                    continue;
                };
                let accessor = &gltf["accessors"][accessor as usize];
                let corner = |key: &str| -> Option<[f32; 3]> {
                    let values = accessor[key].as_array()?;
                    Some([0, 1, 2].map(|i| values.get(i).and_then(Value::as_f64).unwrap_or(f64::NAN) as f32))
                };
                let (Some(min), Some(max)) = (corner("min"), corner("max")) else {
                    return Err(format!(
                        "a POSITION accessor without min/max in '{}'",
                        path.display()
                    ));
                };
                let placed = transform.aabb([min, max]);
                bounds = Some(match bounds {
                    None => placed,
                    Some([a, b]) => [
                        [0, 1, 2].map(|i| a[i].min(placed[0][i])),
                        [0, 1, 2].map(|i| b[i].max(placed[1][i])),
                    ],
                });
            }
        }
        for child in node["children"].as_array().into_iter().flatten() {
            if let Some(child) = child.as_u64() {
                stack.push((child as usize, transform, false));
            }
        }
    }
    let [min, max] =
        bounds.ok_or_else(|| format!("no building mesh bounds in '{}'", path.display()))?;
    if !min.iter().chain(&max).all(|v| v.is_finite()) || max[0] <= min[0] || max[2] <= min[2] {
        return Err(format!("invalid building mesh bounds in '{}'", path.display()));
    }
    Ok([min, max])
}

/// Six floats per mesh part of the editor document `params` (minimum, then maximum), each its
/// first LOD's bounds read from `asset_dir`, in part order: the `part_bounds` the editor's lot
/// check, fit check and Move whole site take. A part whose model cannot be read gets a box of no
/// plan area (zeros), as the editor gives a part it could not load; its error is returned
/// beside.
pub(crate) fn part_bounds(params: &Value, asset_dir: &Path) -> (Vec<f32>, Vec<String>) {
    let mut bounds = Vec::new();
    let mut errors = Vec::new();
    for part in params["mesh_parts"].as_array().into_iter().flatten() {
        let file = part["lods"][0]["file"].as_str().unwrap_or_default();
        match glb_bounds(&asset_dir.join(file)) {
            Ok([min, max]) => bounds.extend(min.into_iter().chain(max)),
            Err(error) => {
                bounds.extend([0.0; 6]);
                errors.push(error);
            }
        }
    }
    (bounds, errors)
}

// An affine transform in `f32`: the basis by rows and the origin, as Godot's `Transform3D`.
#[derive(Clone, Copy)]
struct Affine {
    basis: [[f32; 3]; 3],
    origin: [f32; 3],
}

impl Affine {
    const IDENTITY: Self = Self {
        basis: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        origin: [0.0; 3],
    };

    // `self * child`, as Godot composes a parent's transform with its child's.
    fn then(&self, child: &Self) -> Self {
        let mut basis = [[0.0; 3]; 3];
        let mut origin = self.origin;
        for (i, row) in basis.iter_mut().enumerate() {
            for (j, value) in row.iter_mut().enumerate() {
                *value = (0..3).map(|k| self.basis[i][k] * child.basis[k][j]).sum();
            }
            origin[i] += (0..3).map(|k| self.basis[i][k] * child.origin[k]).sum::<f32>();
        }
        Self { basis, origin }
    }

    // Godot's `Transform3D::xform(AABB)`: per axis, the origin plus each basis term's smaller
    // and larger product over the box's two ends.
    fn aabb(&self, [min, max]: [[f32; 3]; 2]) -> [[f32; 3]; 2] {
        let mut out = [self.origin, self.origin];
        for i in 0..3 {
            for j in 0..3 {
                let (e, f) = (self.basis[i][j] * min[j], self.basis[i][j] * max[j]);
                out[0][i] += e.min(f);
                out[1][i] += e.max(f);
            }
        }
        out
    }
}

// A glTF node's local transform: its column-major `matrix`, or translation, rotation (a unit
// quaternion `[x, y, z, w]`) and scale, the basis the quaternion's times the scale's diagonal.
fn node_transform(node: &Value) -> Affine {
    let numbers = |key: &str, fallback: &[f32]| -> Vec<f32> {
        node[key].as_array().map_or_else(
            || fallback.to_vec(),
            |values| values.iter().map(|v| v.as_f64().unwrap_or(0.0) as f32).collect(),
        )
    };
    if node.get("matrix").is_some() {
        let m = numbers("matrix", &[]);
        if m.len() == 16 {
            return Affine {
                basis: [0, 1, 2].map(|i| [m[i], m[4 + i], m[8 + i]]),
                origin: [m[12], m[13], m[14]],
            };
        }
    }
    let t = numbers("translation", &[0.0; 3]);
    let r = numbers("rotation", &[0.0, 0.0, 0.0, 1.0]);
    let s = numbers("scale", &[1.0; 3]);
    let (x, y, z, w) = (r[0], r[1], r[2], r[3]);
    let d = x * x + y * y + z * z + w * w;
    let k = 2.0 / d;
    let (xs, ys, zs) = (x * k, y * k, z * k);
    let (wx, wy, wz) = (w * xs, w * ys, w * zs);
    let (xx, xy, xz) = (x * xs, x * ys, x * zs);
    let (yy, yz, zz) = (y * ys, y * zs, z * zs);
    let rotation = [
        [1.0 - (yy + zz), xy - wz, xz + wy],
        [xy + wz, 1.0 - (xx + zz), yz - wx],
        [xz - wy, yz + wx, 1.0 - (xx + yy)],
    ];
    Affine {
        basis: rotation.map(|row| [row[0] * s[0], row[1] * s[1], row[2] * s[2]]),
        origin: [t[0], t[1], t[2]],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::authoring::model_draft::tests::glb;
    use serde_json::json;

    #[test]
    fn nested_nodes_turn_scale_and_move_the_mesh_box() {
        let dir = std::env::temp_dir().join(format!("metrum-glb-bounds-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("part.glb");
        // A 2 x 1 x 4 box under a root moved 10 m along x, its child turned a quarter about y
        // (x goes to -z) and scaled twice; `roots` names the scene's roots.
        let half = std::f64::consts::FRAC_1_SQRT_2;
        let bounds = |roots: serde_json::Value| {
            std::fs::write(
                &path,
                glb(&json!({
                    "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": roots}],
                    "nodes": [
                        {"translation": [10, 0, 0], "children": [1]},
                        {"rotation": [0, half, 0, half], "scale": [2, 2, 2], "mesh": 0},
                        {"name": "empty"},
                    ],
                    "meshes": [{"primitives": [{"attributes": {"POSITION": 0}}]}],
                    "accessors": [{"count": 8, "min": [-1, 0, -2], "max": [1, 1, 2]}],
                })),
            )
            .unwrap();
            glb_bounds(&path).unwrap()
        };
        let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5);
        // Two roots: generated under a new root, the moved root's transform applies.
        let [min, max] = bounds(json!([0, 2]));
        assert!(near(min, [6.0, 0.0, -2.0]) && near(max, [14.0, 2.0, 2.0]), "{min:?} {max:?}");
        // One root: it is the scene's root, and its own move is skipped (the game's import).
        let [min, max] = bounds(json!([0]));
        assert!(near(min, [-4.0, 0.0, -2.0]) && near(max, [4.0, 2.0, 2.0]), "{min:?} {max:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
