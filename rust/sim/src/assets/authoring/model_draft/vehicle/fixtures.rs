// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `vehicle::tests` that other test modules use too.

use crate::assets::AssetManifest;
use crate::assets::authoring::files::token;
use crate::assets::authoring::model_draft::fixtures::glb;
use crate::assets::authoring::model_draft::vehicle::{VehicleFacts, VehicleRole, asset_toml};
#[cfg(test)]
use crate::assets::authoring::model_draft::vehicle::{VehicleInputs, read_inputs};
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;

pub const PACK: &str = "vehicle-test";

pub const ASSET: &str = "vehicle.civil.estate_compact";

const NAME: &str = "estate_compact";

/// A temporary vehicle export, its sidecar and a packs folder with one empty pack.
pub struct VehicleFixture {
    pub root: PathBuf,
    pub(crate) sidecar: Value,
}

pub(super) fn lens(group: &str, id: u8, side: &str, x: f32, z: f32, facing_z: f32) -> Value {
    json!({"group": group, "lamp": id, "side": side, "position": if facing_z > 0.0 { "front" } else { "rear" },
           "colour": if facing_z > 0.0 { "white" } else { "red" }, "centre": [x, 0.8, z],
           "facing": [0.0, 0.6, 0.8 * facing_z.signum()], "width_m": 0.2, "height_m": 0.1})
}

impl VehicleFixture {
    #[allow(clippy::new_without_default)] // a fixture: it writes files, which a default should not
    pub fn new() -> Self {
        let root = std::env::temp_dir().join(format!("metrum-vehicle-draft-{}", token()));
        let export = root.join("models/export");
        fs::create_dir_all(&export).unwrap();
        fs::create_dir_all(root.join("mods").join(PACK)).unwrap();
        fs::write(
            root.join("mods").join(PACK).join("pack.toml"),
            crate::assets::pack::manifest_toml(PACK, "Vehicle Test", "0.1.0", "Tester", "CC-BY-4.0"),
        )
        .unwrap();
        let maps = ["emission", "normal", "orm", "albedo_plain"];
        for map in maps {
            fs::write(export.join(format!("{NAME}_{map}.png")), map).unwrap();
        }
        fs::write(root.join("models/preview.png"), "preview").unwrap();
        let images: Vec<_> = maps.iter().map(|m| json!({"uri": format!("{NAME}_{m}.png")})).collect();
        for (tier, triangles) in [2944u64, 892, 208, 40].into_iter().enumerate() {
            let model = json!({
                "asset": {"version": "2.0"}, "nodes": [{"mesh": 0}],
                "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "COLOR_0": 1}, "material": 0}]}],
                "accessors": [{"count": triangles * 3}, {"count": triangles * 3}],
                "materials": [{"name": NAME}], "images": images,
            });
            fs::write(export.join(format!("{NAME}_lod{tier}.glb")), glb(&model)).unwrap();
        }
        let mut fixture = Self {
            root,
            sidecar: Value::Null,
        };
        fixture.sidecar = fixture.example();
        fixture.write_sidecar();
        fixture
    }

    pub fn sidecar_path(&self) -> PathBuf {
        self.root.join(format!("models/export/{NAME}.model.json"))
    }

    pub fn mods(&self) -> PathBuf {
        self.root.join("mods")
    }

    pub(crate) fn write_sidecar(&self) {
        fs::write(self.sidecar_path(), serde_json::to_string_pretty(&self.sidecar).unwrap()).unwrap();
    }

    pub fn role(&self) -> Value {
        json!({"pack_id": PACK, "asset_id": ASSET, "vehicle_class": "civil",
               "vehicle_family": "estate", "seats": 5})
    }

    fn digest(&self, relative: &str) -> String {
        crate::assets::archive::sha256(&self.root.join("models/export").join(relative)).unwrap()
    }

    fn example(&self) -> Value {
        let file = |relative: String| json!({"file": relative, "sha256": self.digest(&relative)});
        let wheel = |id: &str, part: u8, axle: usize, x: f32, z: f32| {
            json!({"id": id, "part": part, "axle": axle, "side": if x > 0.0 { "left" } else { "right" },
                   "centre": [x, 0.32, z], "radius_m": 0.32, "width_m": 0.207, "steer": axle == 0})
        };
        let mut lamps = Vec::new();
        for (group, id, z, facing) in [
            ("tail_brake", 3, -2.0, -1.0),
            ("indicator_left", 4, 2.0, 1.0),
            ("indicator_right", 5, 2.0, 1.0),
            ("reverse", 6, -2.0, -1.0),
            ("low_beam", 7, 2.0, 1.0),
            ("high_beam", 8, 2.05, 1.0),
            ("daytime", 9, 2.1, 1.0),
        ] {
            lamps.push(lens(group, id, "left", 0.7, z, facing));
            lamps.push(lens(group, id, "right", -0.7, z, facing));
        }
        lamps.push(lens("brake", 2, "centre", 0.0, -1.8, -1.0));
        json!({
            "schema": "metrum-model-facts", "version": 2, "kind": "vehicle",
            "name": NAME, "path": "vehicles/car/estate_compact",
            "source": {"commit": "25b701da0eeab899ae1f705d2eabd761998faf4e", "dirty": false, "blender": "5.3.0"},
            "license": "CC-BY-4.0",
            "bounds": {"min": [-1.01, 0.0, -2.24], "max": [1.01, 1.468, 2.24]},
            "body": {"class": "car", "length_m": 4.48, "width_m": 1.79, "width_mirrors_m": 2.02,
                     "height_m": 1.468, "wheelbase_m": 2.65, "front_overhang_m": 0.86,
                     "rear_overhang_m": 0.97, "ground_clearance_m": 0.19},
            "axles": [{"z": 1.38, "track_m": 1.54, "steer": true, "twin": false},
                      {"z": -1.27, "track_m": 1.54, "steer": false, "twin": false}],
            "wheels": [wheel("front_left", 1, 0, 0.77, 1.38), wheel("front_right", 2, 0, -0.77, 1.38),
                       wheel("rear_left", 3, 1, 0.77, -1.27), wheel("rear_right", 4, 1, -0.77, -1.27)],
            "attributes": {"set": "COLOR_0", "r": "part", "g": "surface", "b": "paint", "version": 1},
            "lamps": lamps,
            "glass": [{"group": "glass_windscreen", "id": 32, "area_m2": 1.199}],
            "cargo": null, "coupling": null, "interior": null,
            "lods": (0..4).map(|tier| {
                let relative = format!("{NAME}_lod{tier}.glb");
                let triangles = [2944, 892, 208, 40][tier];
                json!({"file": relative, "triangles": triangles, "sha256": self.digest(&relative),
                       "wheel_parts": tier < 2, "lamp_ids": tier < 3, "glass_ids": tier < 3})
            }).collect::<Vec<_>>(),
            "textures": {"orm": file(format!("{NAME}_orm.png")), "emission": file(format!("{NAME}_emission.png")),
                         "normal": file(format!("{NAME}_normal.png"))},
            "variants": [{"name": "plain", "albedo": file(format!("{NAME}_albedo_plain.png")), "paint": true}],
            "default_variant": "plain",
            "preview": {"file": "preview.png", "sha256": crate::assets::archive::sha256(&self.root.join("models/preview.png")).unwrap()},
        })
    }

    #[cfg(test)]
    pub(crate) fn inputs(&self) -> VehicleInputs {
        read_inputs(&self.sidecar_path(), self.sidecar.clone(), self.role()).unwrap()
    }
}

impl Drop for VehicleFixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

// The three timber units' sidecars as models commit 4d17862 has them, their role files, and the
// unit's place in the train. Their listed files are not in the fixture, so no hash is checked.
pub(super) const TIMBER_UNITS: [(&str, &str); 3] = [
    (
        include_str!("fixtures/puutavara_auto.model.json"),
        include_str!("../../../../../../../tools/vehicle_roles/puutavara_auto.json"),
    ),
    (
        include_str!("fixtures/puutavara_etuteli.model.json"),
        include_str!("../../../../../../../tools/vehicle_roles/puutavara_etuteli.json"),
    ),
    (
        include_str!("fixtures/puutavara_peravaunu.model.json"),
        include_str!("../../../../../../../tools/vehicle_roles/puutavara_peravaunu.json"),
    ),
];

pub(super) const TRUCK: usize = 0;

pub(super) const DOLLY: usize = 1;

pub(super) const TRAILER: usize = 2;

/// The drafted `asset.toml` of a timber unit after `edit` of its sidecar and role, read back
/// through the pack-load checks.
pub(super) fn timber_toml(unit: usize, edit: impl FnOnce(&mut Value, &mut Value)) -> Result<String, String> {
    let (sidecar, role) = TIMBER_UNITS[unit];
    let mut sidecar: Value = serde_json::from_str(sidecar).unwrap();
    let mut role: Value = serde_json::from_str(role).unwrap();
    edit(&mut sidecar, &mut role);
    drafted(sidecar, role)
}

pub(super) fn drafted(sidecar: Value, role: Value) -> Result<String, String> {
    let toml = asset_toml(&VehicleFacts::from_value(sidecar)?, &VehicleRole::parse(role)?);
    AssetManifest::from_str(&toml).map_err(|e| e.to_string())?;
    Ok(toml)
}

/// The timber train's three drafted assets: truck, dolly, trailer.
pub fn timber_assets() -> [AssetManifest; 3] {
    [TRUCK, DOLLY, TRAILER].map(|unit| AssetManifest::from_str(&timber_toml(unit, |_, _| {}).unwrap()).unwrap())
}

// The two forest machines' sidecars as models commit 79eea6b has them; their listed files are not
// in the fixture, so no hash is checked.
pub(super) const HARVESTER: &str = include_str!("fixtures/hakkuukone.model.json");

pub(super) const FORWARDER: &str = include_str!("fixtures/ajokone.model.json");

pub(super) fn machine_toml(sidecar: &str, edit: impl FnOnce(&mut Value)) -> Result<String, String> {
    let mut sidecar: Value = serde_json::from_str(sidecar).unwrap();
    edit(&mut sidecar);
    let class = sidecar["body"]["class"].as_str().unwrap().to_owned();
    drafted(sidecar, json!({"pack_id": PACK, "asset_id": format!("vehicle.utility.{class}"),
        "vehicle_class": "utility", "vehicle_family": "truck", "seats": 1}))
}

/// The harvester's and the forwarder's drafted assets.
pub fn forest_assets() -> [AssetManifest; 2] {
    [HARVESTER, FORWARDER].map(|sidecar| AssetManifest::from_str(&machine_toml(sidecar, |_| {}).unwrap()).unwrap())
}
