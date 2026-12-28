// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `cli::tests` that other test modules use too.

use crate::assets::authoring::model_draft::fixtures::glb;
use crate::assets::cli::execute;
use serde_json::json;

// A one-part asset on a 4 x 3 lot: a 20 x 10 x 6 m block at z -5, the entrance, a 6 m car
// Driveway at x 10 with a yard to it, two spots by the gate, a loading bay with no freight gate.
pub(super) const MANIFEST: &str = r#"asset_id = "building.residential.cli_fixture"
display_name = "Cli Fixture"

[building]
window_brightness = 1
placement_mode = "zoned_private"
zone_type = "residential"
density = "low"
lot_width_cells = 4
lot_depth_cells = 3
frontage_forward = [0, 0, 1]
level = 1
household_capacity = 4

[[mesh_parts]]
name = "block"
position = [-5, 0, -5]
rotation_degrees = [0, 0, 0]
scale = 1
pivot_offset = [0, 0, 0]

[[mesh_parts.lods]]
file = "block.glb"
distance_min_m = 0

[[anchors]]
type = "entrance"
name = "main"
position = [-5, 0, 0.5]
forward = [0, 0, 1]

[[anchors]]
type = "driveway"
name = "gate"
position = [10, 0, 15]
forward = [0, 0, -1]
width_m = 6
vehicle_class = "car"

[[anchors]]
type = "parking"
name = "p1"
position = [15, 0, 2]
forward = [0, 0, -1]
width_m = 2.5
length_m = 5
vehicle_class = "car"

[[anchors]]
type = "loading_bay"
name = "dock"
position = [15, 0, -4]
forward = [-1, 0, 0]
width_m = 3.5
length_m = 8
vehicle_class = "freight"

[[site_surfaces]]
material = "asphalt"
name = "yard"
vertices = [[6, -10], [20, -10], [20, 15], [6, 15]]
"#;

// A pack holding the fixture, in a folder of its own under the system's temporary directory.
pub(crate) struct Fixture {
    pub(crate) root: std::path::PathBuf,
}

impl Fixture {
    pub(crate) fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!("metrum-asset-cli-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join("pack/assets/building.residential.cli_fixture");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            root.join("pack/pack.toml"),
            "pack_id = \"clitest\"\nschema_version = 1\ndisplay_name = \"Cli Test\"\nversion = \"0.1.0\"\nauthor = \"\"\nlicense = \"\"\ndescription = \"\"\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("block.glb"),
            glb(&json!({
                "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}],
                "nodes": [{"mesh": 0}],
                "meshes": [{"primitives": [{"attributes": {"POSITION": 0}}]}],
                "accessors": [{"count": 8, "min": [-10, 0, -5], "max": [10, 6, 5]}],
            })),
        )
        .unwrap();
        std::fs::write(dir.join("asset.toml"), MANIFEST).unwrap();
        Self { root }
    }

    pub(crate) fn dir(&self) -> std::path::PathBuf {
        self.root.join("pack/assets/building.residential.cli_fixture")
    }

    pub(crate) fn run(&self, args: &[&str]) -> Result<(String, i32), String> {
        let mut all: Vec<String> = vec![args[0].to_owned(), self.dir().to_string_lossy().into_owned()];
        all.extend(args[1..].iter().map(|a| (*a).to_owned()));
        execute(&all)
    }

    pub(crate) fn manifest(&self) -> String {
        std::fs::read_to_string(self.dir().join("asset.toml")).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

pub(super) fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|a| (*a).to_owned()).collect()
}

// A `.glb` of axis boxes `[x0, y0, z0, x1, y1, z1]`, twelve triangles each, its positions and
// indices in the binary chunk.
pub(crate) fn boxes_glb(boxes: &[[f32; 6]]) -> Vec<u8> {
    let mut positions: Vec<f32> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();
    for b in boxes {
        let base = (positions.len() / 3) as u32;
        for k in 0..8 {
            positions.extend([b[if k & 1 == 0 { 0 } else { 3 }], b[if k & 2 == 0 { 1 } else { 4 }], b[if k & 4 == 0 { 2 } else { 5 }]]);
        }
        for [a, c, d] in [[0, 1, 3], [0, 3, 2], [4, 6, 7], [4, 7, 5], [0, 4, 5], [0, 5, 1], [2, 3, 7], [2, 7, 6], [0, 2, 6], [0, 6, 4], [1, 5, 7], [1, 7, 3]] {
            indices.extend([base + a, base + c, base + d]);
        }
    }
    let min = (0..3).map(|k| positions.iter().skip(k).step_by(3).copied().fold(f32::INFINITY, f32::min)).collect::<Vec<_>>();
    let max = (0..3).map(|k| positions.iter().skip(k).step_by(3).copied().fold(f32::NEG_INFINITY, f32::max)).collect::<Vec<_>>();
    let mut bin: Vec<u8> = positions.iter().flat_map(|v| v.to_le_bytes()).collect();
    let index_at = bin.len();
    bin.extend(indices.iter().flat_map(|v| v.to_le_bytes()));
    let mut chunk = json!({
        "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]}],
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": [{"buffer": 0, "byteOffset": 0, "byteLength": index_at},
                        {"buffer": 0, "byteOffset": index_at, "byteLength": bin.len() - index_at}],
        "accessors": [{"bufferView": 0, "componentType": 5126, "count": positions.len() / 3, "type": "VEC3", "min": min, "max": max},
                      {"bufferView": 1, "componentType": 5125, "count": indices.len(), "type": "SCALAR"}],
    })
    .to_string()
    .into_bytes();
    while !chunk.len().is_multiple_of(4) {
        chunk.push(b' ');
    }
    let total = 12 + 8 + chunk.len() + 8 + bin.len();
    let mut bytes = Vec::new();
    for word in [0x46546c67u32, 2, total as u32, chunk.len() as u32, 0x4e4f534a] {
        bytes.extend(word.to_le_bytes());
    }
    bytes.extend(chunk);
    bytes.extend((bin.len() as u32).to_le_bytes());
    bytes.extend(0x004e_4942u32.to_le_bytes());
    bytes.extend(bin);
    bytes
}

// `RENDER-149`: a 20 x 10 x 6 m block with a landing 0.3 m high and one step 0.15 m high before a
// door in the middle of its front, asset-local z 0 at the wall.
pub(crate) const STEPPED: [[f32; 6]; 3] = [
    [-10.0, 0.0, -5.0, 10.0, 6.0, 5.0],
    [-1.0, 0.0, 5.0, 1.0, 0.3, 6.0],
    [-1.0, 0.0, 6.0, 1.0, 0.15, 6.3],
];

pub(crate) fn main_steps(manifest: &str) -> Vec<[f32; 2]> {
    let manifest: crate::assets::AssetManifest = manifest.parse().unwrap();
    crate::simulation::buildings::allocator::main_entrance_anchor(&manifest.anchors).unwrap().steps.clone()
}
