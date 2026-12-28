// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `model_draft::tests` that other test modules use too.

use crate::assets::authoring::files::token;
#[cfg(test)]
use crate::assets::authoring::model_draft::{Inputs, read_inputs};
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;

/// A temporary models export, its sidecar, and a packs folder with one empty pack.
pub struct Fixture {
    pub root: PathBuf,
    pub sidecar: Value,
}

pub const PACK: &str = "draft-test";

pub const ASSET: &str = "building.residential.house_3";

pub(super) const NAME: &str = "rintamamiestalo_porch";

pub(super) const VARIANTS: [&str; 5] = ["red", "yellow", "white", "blue", "green"];

impl Fixture {
    #[allow(clippy::new_without_default)] // a fixture: it writes files, which a default should not
    pub fn new() -> Self {
        let root = std::env::temp_dir().join(format!("metrum-model-draft-{}", token()));
        let export = root.join("models/export");
        fs::create_dir_all(&export).unwrap();
        fs::create_dir_all(root.join("mods").join(PACK)).unwrap();
        fs::write(
            root.join("mods").join(PACK).join("pack.toml"),
            crate::assets::pack::manifest_toml(PACK, "Draft Test", "0.1.0", "Tester", "CC-BY-4.0"),
        )
        .unwrap();
        for (file, content) in [
            (format!("{NAME}_orm.png"), "orm"),
            (format!("{NAME}_normal.png"), "normal"),
            (format!("{NAME}_emission.png"), "emission"),
        ] {
            fs::write(export.join(file), content).unwrap();
        }
        for variant in VARIANTS {
            fs::write(export.join(format!("{NAME}_albedo_{variant}.png")), variant).unwrap();
        }
        fs::write(root.join("models/preview.png"), "preview").unwrap();
        // Triangle counts of the worked example's tiers.
        for (tier, triangles) in [2642u64, 2054, 682, 342].into_iter().enumerate() {
            fs::write(
                export.join(format!("{NAME}_lod{tier}.glb")),
                glb(&model_json(NAME, triangles)),
            )
            .unwrap();
        }
        let mut fixture = Self {
            root,
            sidecar: Value::Null,
        };
        fixture.sidecar = fixture.worked_example();
        fixture.write_sidecar();
        fixture
    }

    pub(crate) fn export(&self) -> PathBuf {
        self.root.join("models/export")
    }
    pub fn sidecar_path(&self) -> PathBuf {
        self.export().join(format!("{NAME}.model.json"))
    }
    pub fn mods(&self) -> PathBuf {
        self.root.join("mods")
    }
    pub fn pack(&self) -> PathBuf {
        self.mods().join(PACK)
    }
    pub fn write_sidecar(&self) {
        fs::write(self.sidecar_path(), self.sidecar.to_string()).unwrap();
    }

    pub fn role(&self) -> Value {
        json!({"pack_id": PACK, "asset_id": ASSET, "display_name": "House 3",
               "zone_type": "residential", "density": "low", "level": 1})
    }

    #[cfg(test)]
    pub(crate) fn inputs(&self) -> Inputs {
        read_inputs(&self.sidecar_path(), self.role()).unwrap()
    }

    pub(super) fn digest(&self, relative: &str) -> String {
        crate::assets::archive::sha256(&self.export().join(relative)).unwrap()
    }

    // The spec's worked example, with the fixture files' real digests.
    pub(super) fn worked_example(&self) -> Value {
        let file = |relative: String| json!({"file": relative, "sha256": self.digest(&relative)});
        let lods: Vec<Value> = [2642, 2054, 682, 342]
            .iter()
            .enumerate()
            .map(|(tier, triangles)| {
                let relative = format!("{NAME}_lod{tier}.glb");
                json!({"file": relative, "triangles": triangles, "sha256": self.digest(&relative)})
            })
            .collect();
        let variants: Vec<Value> = VARIANTS
            .iter()
            .map(|id| {
                let albedo = format!("{NAME}_albedo_{id}.png");
                json!({"id": id, "albedo": albedo, "sha256": self.digest(&albedo)})
            })
            .collect();
        let preview =
            crate::assets::archive::sha256(&self.root.join("models/preview.png")).unwrap();
        json!({
            "schema": "metrum-model-facts",
            "version": 1,
            "name": NAME,
            "path": "buildings/residential/rintamamiestalo_porch",
            "source": {"commit": "9c93f65ae0f3e78d40c9c86f3b65cc290965c35a", "dirty": false, "blender": "5.2.0"},
            "license": "CC-BY-4.0",
            "bounds": {"min": [-5.35, 0.0, -6.84], "max": [5.35, 9.562, 6.84]},
            "footprint": [[-5.0, -5.1], [5.0, -5.1], [5.0, 2.9], [0.3, 2.9], [0.3, 5.1], [-2.7, 5.1], [-2.7, 2.9], [-5.0, 2.9]],
            "storeys": [{"floor_y_m": 0.70, "area_m2": 86.6}, {"floor_y_m": 3.80, "area_m2": 58.0}],
            "dwellings": 1,
            "doors": [
                {"id": "front", "kind": "entrance", "position": [-1.2, 0.70, 5.1], "facing": [0, 0, 1], "width_m": 0.90, "height_m": 2.10, "main": true},
                {"id": "back", "kind": "service", "position": [1.5, 0.70, -5.1], "facing": [0, 0, -1], "width_m": 0.90, "height_m": 2.10, "main": false}
            ],
            "lods": lods,
            "textures": {
                "orm": file(format!("{NAME}_orm.png")),
                "normal": file(format!("{NAME}_normal.png")),
                "emission": file(format!("{NAME}_emission.png")),
            },
            "variants": variants,
            "default_variant": "red",
            "preview": {"file": "../preview.png", "sha256": preview},
            "hero": false
        })
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// One mesh of `triangles` triangles in one material, its maps beside it as the models
/// export names them.
pub(crate) fn model_json(name: &str, triangles: u64) -> Value {
    let images = ["albedo_red", "orm", "normal", "emission"]
        .map(|map| json!({"uri": format!("{name}_{map}.png")}));
    json!({
        "asset": {"version": "2.0"},
        "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1, "material": 0}]}],
        "accessors": [{"count": 24}, {"count": triangles * 3}],
        "materials": [{"name": name, "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}}],
        "textures": [{"source": 0}, {"source": 1}, {"source": 2}, {"source": 3}],
        "images": images,
    })
}

/// A GLB container holding only its JSON chunk.
pub(crate) fn glb(json: &Value) -> Vec<u8> {
    let mut chunk = json.to_string().into_bytes();
    while !chunk.len().is_multiple_of(4) {
        chunk.push(b' ');
    }
    let total = 20 + chunk.len() as u32;
    let mut bytes = Vec::new();
    for word in [0x46546c67u32, 2, total, chunk.len() as u32, 0x4e4f534a] {
        bytes.extend(word.to_le_bytes());
    }
    bytes.extend(chunk);
    bytes
}
