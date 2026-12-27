// SPDX-License-Identifier: GPL-3.0-or-later

//! The vehicle sidecar reader and the drafted `[vehicle]` asset, on a fixture shaped as the
//! pilot estate's sidecar (cut to its required lenses). Its `.glb` files are JSON-only GLB
//! containers referencing the maps, as the models build exports them.

use super::*;
use crate::assets::authoring::files::token;
use crate::assets::authoring::model_draft::tests::glb;
use std::fs;

pub(crate) const PACK: &str = "vehicle-test";
pub(crate) const ASSET: &str = "vehicle.civil.estate_compact";
const NAME: &str = "estate_compact";

/// A temporary vehicle export, its sidecar and a packs folder with one empty pack.
pub(crate) struct VehicleFixture {
    pub(crate) root: PathBuf,
    pub(crate) sidecar: Value,
}

fn lens(group: &str, id: u8, side: &str, x: f32, z: f32, facing_z: f32) -> Value {
    json!({"group": group, "lamp": id, "side": side, "position": if facing_z > 0.0 { "front" } else { "rear" },
           "colour": if facing_z > 0.0 { "white" } else { "red" }, "centre": [x, 0.8, z],
           "facing": [0.0, 0.6, 0.8 * facing_z.signum()], "width_m": 0.2, "height_m": 0.1})
}

impl VehicleFixture {
    pub(crate) fn new() -> Self {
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

    pub(crate) fn sidecar_path(&self) -> PathBuf {
        self.root.join(format!("models/export/{NAME}.model.json"))
    }

    pub(crate) fn mods(&self) -> PathBuf {
        self.root.join("mods")
    }

    pub(crate) fn write_sidecar(&self) {
        fs::write(self.sidecar_path(), serde_json::to_string_pretty(&self.sidecar).unwrap()).unwrap();
    }

    pub(crate) fn role(&self) -> Value {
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

    pub(crate) fn inputs(&self) -> VehicleInputs {
        read_inputs(&self.sidecar_path(), self.sidecar.clone(), self.role()).unwrap()
    }
}

impl Drop for VehicleFixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn facts_with(edit: impl FnOnce(&mut Value)) -> Result<VehicleFacts, String> {
    let fixture = VehicleFixture::new();
    let mut sidecar = fixture.sidecar.clone();
    edit(&mut sidecar);
    VehicleFacts::from_value(sidecar)
}

#[test]
fn the_reader_takes_the_pilot_shape_and_is_strict() {
    let facts = facts_with(|_| {}).unwrap();
    assert_eq!((facts.wheels.len(), facts.lamps.len()), (4, 15));
    assert!(is_vehicle(&VehicleFixture::new().sidecar));
    type Edit = fn(&mut Value);
    let refusals: [(&str, Edit); 8] = [
        ("unknown key", |s| s["extra"] = json!(1)),
        ("version 1", |s| s["version"] = json!(1)),
        ("another kind", |s| s["kind"] = json!("building")),
        ("a coupling", |s| s["coupling"] = json!({"hitch": [0, 0, 0]})),
        ("three tiers", |s| {
            s["lods"].as_array_mut().unwrap().pop();
        }),
        ("wheels out of order", |s| s["wheels"][0]["part"] = json!(2)),
        ("another id attribute", |s| s["attributes"]["set"] = json!("_METRUM_IDS")),
        ("a file outside the export", |s| s["textures"]["orm"]["file"] = json!("../orm.png")),
    ];
    for (what, edit) in refusals {
        assert!(facts_with(edit).is_err(), "{what} accepted");
    }
    // A truck without its cargo box, and a service truck, whose beacon says it needs none.
    assert!(facts_with(|s| s["body"]["class"] = json!("truck")).is_err());
    let service = facts_with(|s| {
        s["body"]["class"] = json!("truck");
        let mut beacon = s["lamps"][0].clone();
        beacon["group"] = json!("beacon");
        beacon["lamp"] = json!(13);
        s["lamps"].as_array_mut().unwrap().push(beacon);
    });
    assert!(service.is_ok(), "{:?}", service.err());
}

#[test]
fn inputs_refuse_a_dirty_source_a_changed_file_and_a_bad_role() {
    let fixture = VehicleFixture::new();
    let read = |sidecar: Value, role: Value| read_inputs(&fixture.sidecar_path(), sidecar, role);
    let mut dirty = fixture.sidecar.clone();
    dirty["source"]["dirty"] = json!(true);
    assert!(read(dirty, fixture.role()).unwrap_err().contains("dirty"));
    let mut role = fixture.role();
    role["vehicle_family"] = json!("spaceship");
    assert!(read(fixture.sidecar.clone(), role).unwrap_err().contains("vehicle_family"));
    fs::write(fixture.root.join("models/export/estate_compact_orm.png"), "changed").unwrap();
    assert!(read(fixture.sidecar.clone(), fixture.role()).unwrap_err().contains("SHA-256"));
}

#[test]
fn the_drafted_asset_carries_the_facts_and_passes_the_pack_load_checks() {
    let fixture = VehicleFixture::new();
    let mut inputs = fixture.inputs();
    inputs.role.paints = Some(vec![RolePaint {
        colour: [0.1, 0.2, 0.3],
        weight: 2.0,
    }]);
    let derived = derive(&inputs, &fixture.mods(), &fixture.root.join("work")).unwrap();
    let manifest = AssetManifest::from_str(&derived.asset_toml).unwrap();
    let vehicle = manifest.vehicle.as_ref().unwrap();
    assert_eq!(manifest.display_name, "Estate Compact");
    assert_eq!(vehicle.body_class, BodyClass::Car);
    assert_eq!(vehicle.seats, 5);
    assert_eq!(vehicle.wheels[1].centre, [-0.77, 0.32, 1.38]);
    assert_eq!(vehicle.lamps.len(), 15);
    assert_eq!(vehicle.paints[0].colour, [0.1, 0.2, 0.3]);
    assert_eq!(vehicle.normal.as_deref(), Some("estate_compact_normal.png"));
    // A 4.48 m car switches tiers at the contract's bands, rounded to whole metres.
    let starts: Vec<_> = manifest.lods.iter().map(|lod| lod.distance_min_m).collect();
    assert_eq!(starts, [0.0, 30.0, 100.0, 398.0]);
    assert_eq!(tier_starts(7.9), [0.0, 53.0, 176.0, 702.0]);
    // Tiers as models, every map and the thumbnail as extras.
    assert_eq!(derived.models.len(), 4);
    let extras: Vec<_> = derived.extras.iter().map(|(file, _)| file.as_str()).collect();
    assert_eq!(
        extras,
        [
            "estate_compact_orm.png",
            "estate_compact_emission.png",
            "estate_compact_normal.png",
            "estate_compact_albedo_plain.png",
            super::super::rules::THUMBNAIL_FILE,
        ]
    );
}

// The pilot estate's doors as models commit 0f4757e states them (docs/vehicles.md "Doors").
fn estate_doors() -> Value {
    json!([
        {"side": "left", "row": "front", "centre": [0.895, 0.0, 0.3675], "width_m": 1.135},
        {"side": "right", "row": "front", "centre": [-0.895, 0.0, 0.3675], "width_m": 1.135},
        {"side": "left", "row": "rear", "centre": [0.895, 0.0, -0.58], "width_m": 0.76},
        {"side": "right", "row": "rear", "centre": [-0.895, 0.0, -0.58], "width_m": 0.76},
        {"side": "rear", "row": "cargo", "centre": [0.0, 0.0, -2.24], "width_m": 1.15}
    ])
}

#[test]
fn version_3_carries_doors_into_the_asset_and_version_2_still_reads() {
    let fixture = VehicleFixture::new();
    // Version 2 has no doors, and its asset none.
    let derived = derive(&fixture.inputs(), &fixture.mods(), &fixture.root.join("work")).unwrap();
    let manifest = AssetManifest::from_str(&derived.asset_toml).unwrap();
    assert!(manifest.vehicle.unwrap().doors.is_empty());
    assert!(facts_with(|s| s["doors"] = estate_doors()).is_err(), "doors in version 2 accepted");
    assert!(facts_with(|s| s["version"] = json!(3)).is_err(), "version 3 without doors accepted");
    let v3 = |s: &mut Value| {
        s["version"] = json!(3);
        s["doors"] = estate_doors();
    };
    let facts = facts_with(v3).unwrap();
    let inputs = VehicleInputs { facts, ..fixture.inputs() };
    let derived = derive(&inputs, &fixture.mods(), &fixture.root.join("work")).unwrap();
    let manifest = AssetManifest::from_str(&derived.asset_toml).unwrap();
    let doors = manifest.vehicle.unwrap().doors;
    assert_eq!(doors.len(), 5);
    assert_eq!((doors[1].side, doors[1].row), (crate::assets::DoorSide::Right, crate::assets::DoorRow::Front));
    assert_eq!(doors[1].centre, [-0.895, 0.0, 0.3675]);
    assert_eq!((doors[4].side, doors[4].row, doors[4].width_m), (crate::assets::DoorSide::Rear, crate::assets::DoorRow::Cargo, 1.15));
    // The pack-load checks: unmirrored front doors, a missing front door, list order, a door
    // off its side, one above the ground.
    type Edit = fn(&mut Value);
    let refusals: [(&str, Edit); 5] = [
        ("unmirrored", |s| s["doors"][1]["centre"][2] = json!(0.4)),
        ("one front door", |s| {
            s["doors"].as_array_mut().unwrap().remove(1);
        }),
        ("out of order", |s| s["doors"].as_array_mut().unwrap().swap(0, 2)),
        ("off its side", |s| s["doors"][0]["centre"][0] = json!(-0.895)),
        ("above the ground", |s| s["doors"][2]["centre"][1] = json!(0.3)),
    ];
    for (what, edit) in refusals {
        let facts = facts_with(|s| {
            v3(s);
            edit(s);
        })
        .unwrap();
        let inputs = VehicleInputs { facts, ..fixture.inputs() };
        assert!(derive(&inputs, &fixture.mods(), &fixture.root.join("work")).is_err(), "{what} accepted");
    }
}

// The three timber units' sidecars as models commit 4d17862 has them, their role files, and the
// unit's place in the train. Their listed files are not in the fixture, so no hash is checked.
const TIMBER_UNITS: [(&str, &str); 3] = [
    (
        include_str!("fixtures/puutavara_auto.model.json"),
        include_str!("../../../../../../tools/vehicle_roles/puutavara_auto.json"),
    ),
    (
        include_str!("fixtures/puutavara_etuteli.model.json"),
        include_str!("../../../../../../tools/vehicle_roles/puutavara_etuteli.json"),
    ),
    (
        include_str!("fixtures/puutavara_peravaunu.model.json"),
        include_str!("../../../../../../tools/vehicle_roles/puutavara_peravaunu.json"),
    ),
];
const TRUCK: usize = 0;
const DOLLY: usize = 1;
const TRAILER: usize = 2;

/// The drafted `asset.toml` of a timber unit after `edit` of its sidecar and role, read back
/// through the pack-load checks.
fn timber_toml(unit: usize, edit: impl FnOnce(&mut Value, &mut Value)) -> Result<String, String> {
    let (sidecar, role) = TIMBER_UNITS[unit];
    let mut sidecar: Value = serde_json::from_str(sidecar).unwrap();
    let mut role: Value = serde_json::from_str(role).unwrap();
    edit(&mut sidecar, &mut role);
    drafted(sidecar, role)
}

fn drafted(sidecar: Value, role: Value) -> Result<String, String> {
    let toml = asset_toml(&VehicleFacts::from_value(sidecar)?, &VehicleRole::parse(role)?);
    AssetManifest::from_str(&toml).map_err(|e| e.to_string())?;
    Ok(toml)
}

/// The timber train's three drafted assets: truck, dolly, trailer.
pub(crate) fn timber_assets() -> [AssetManifest; 3] {
    [TRUCK, DOLLY, TRAILER].map(|unit| AssetManifest::from_str(&timber_toml(unit, |_, _| {}).unwrap()).unwrap())
}

#[test]
fn the_three_timber_units_read_and_draft() {
    let [truck, dolly, trailer] = timber_assets().map(|asset| (asset.asset_id.clone(), asset.vehicle.unwrap()));
    assert_eq!(
        [&truck.0, &dolly.0, &trailer.0],
        ["vehicle.utility.timber_truck", "vehicle.utility.timber_dolly", "vehicle.utility.timber_trailer"]
    );
    let (truck, dolly, trailer) = (truck.1, dolly.1, trailer.1);
    assert_eq!(
        [truck.body_class, dolly.body_class, trailer.body_class],
        [BodyClass::TimberTruck, BodyClass::TimberDolly, BodyClass::TimberTrailer]
    );
    assert_eq!([truck.seats, dolly.seats, trailer.seats], [2, 0, 0]);
    assert_eq!((truck.eye, truck.tow), (None, Some([0.0, 0.9, -4.6])));
    assert_eq!((dolly.eye, dolly.tow), (Some([0.0, 0.9, 3.6]), Some([0.0, 1.25, 0.0])));
    assert_eq!((trailer.eye, trailer.tow), (Some([0.0, 1.25, 8.7]), None));
    assert_eq!(truck.towed, ["vehicle.utility.timber_dolly", "vehicle.utility.timber_trailer"]);
    assert_eq!([truck.doors.len(), dolly.doors.len(), trailer.doors.len()], [2, 0, 0]);
    // A vehicle that tows nothing says nothing of it, in its asset or its ledger's role.
    let fixture = VehicleFixture::new();
    let inputs = fixture.inputs();
    let toml = asset_toml(&inputs.facts, &inputs.role);
    assert!(["tow", "eye", "towed"].iter().all(|key| !toml.contains(&format!("\n{key} = "))));
    assert!(ledger_role(&inputs.role).get("towed").is_none());
}

// The cost of a drawn train by tier (`RENDER-101`): the three units' triangles.
#[test]
fn a_timber_train_has_the_triangles_its_cost_was_set_by() {
    let mut train = [0; 4];
    for (sidecar, _) in TIMBER_UNITS {
        let sidecar: Value = serde_json::from_str(sidecar).unwrap();
        for (tier, sum) in sidecar["lods"].as_array().unwrap().iter().zip(&mut train) {
            *sum += tier["triangles"].as_u64().unwrap();
        }
    }
    assert_eq!(train, [10_608, 3_984, 948, 160]);
}

#[test]
fn the_timber_classes_refuse_what_their_rules_do() {
    type Edit = fn(&mut Value, &mut Value);
    let front_door = || json!([{"side": "left", "row": "front", "centre": [1.2, 0.0, 4.0], "width_m": 0.9}]);
    assert!(timber_toml(TRAILER, |s, _| s["doors"] = front_door()).unwrap_err().contains("doors of a TimberTrailer"));
    let refusals: [(&str, usize, Edit, &str); 14] = [
        ("a dolly with cargo", DOLLY, |s, _| {
            s["cargo"] = json!({"min": [-1, 1, -1], "max": [1, 2, 1], "door": null});
        }, "cargo must be null"),
        ("a trailer without cargo", TRAILER, |s, _| s["cargo"] = Value::Null, "cargo must be stated"),
        ("a timber load with a door", TRUCK, |s, _| s["cargo"]["door"] = json!("rear"), "cargo.door"),
        ("a truck without a door key", TRUCK, |s, _| {
            s["cargo"].as_object_mut().unwrap().remove("door");
        }, "door"),
        ("a peat trailer without its door", TRAILER, |s, _| s["body"]["class"] = json!("peat_trailer"), "cargo.door"),
        ("a truck without doors", TRUCK, |s, _| s["doors"] = json!([]), "doors of a TimberTruck"),
        ("a truck without coupling", TRUCK, |s, _| s["coupling"] = Value::Null, "coupling must be stated"),
        ("a dolly without its tow", DOLLY, |s, _| {
            s["coupling"].as_object_mut().unwrap().remove("tow");
        }, "tow is required"),
        ("a trailer with a tow", TRAILER, |s, _| s["coupling"]["tow"] = json!([0, 1, -2]), "tow is not allowed"),
        ("another coupling key", TRUCK, |s, _| s["coupling"]["kind"] = json!("hitch"), "unknown field"),
        ("a tow off the centre line", TRUCK, |s, _| s["coupling"]["tow"][0] = json!(0.1), "x 0"),
        ("a dolly without markers", DOLLY, |s, _| {
            for lamp in s["lamps"].as_array_mut().unwrap() {
                (lamp["group"], lamp["lamp"]) = (json!("plate"), json!(12));
            }
        }, "Marker"),
        ("a seat on a trailer", TRAILER, |_, r| r["seats"] = json!(1), "seats must be 0"),
        ("a towed list on a trailer", TRAILER, |_, r| {
            r["towed"] = json!(["vehicle.utility.timber_dolly"]);
        }, "only with a tow point"),
    ];
    for (what, unit, edit, words) in refusals {
        let error = timber_toml(unit, edit).expect_err(what);
        assert!(error.contains(words), "{what}: {error}");
    }
    // The old classes keep their refusal of a coupling.
    let error = facts_with(|s| s["coupling"] = json!({"tow": [0, 0.5, -2]})).unwrap_err();
    assert_eq!(error, "sidecar coupling is reserved for trailers and must be null");
}

// The pilot's sidecar as a wheel loader's: version 5, the left door alone, three joints.
fn loader(edit: impl FnOnce(&mut Value)) -> Result<String, String> {
    let fixture = VehicleFixture::new();
    let mut sidecar = fixture.sidecar.clone();
    let joint = |part: u8, parent: u8, carries: Value| {
        json!({"part": part, "parent": parent, "point": [0, 0.9, 0], "axis": [0, 1, 0],
               "min_deg": -40, "max_deg": 40, "carries": carries})
    };
    sidecar["version"] = json!(5);
    sidecar["body"]["class"] = json!("wheel_loader");
    sidecar["doors"] = json!([estate_doors()[0]]);
    sidecar["joints"] = json!([joint(10, 0, json!([1, 2])), joint(11, 10, json!([])), joint(12, 11, json!([]))]);
    let mut lamps = sidecar["lamps"].as_array().unwrap().clone();
    lamps.push(lens("work", 16, "left", 0.4, 0.5, 1.0));
    sidecar["lamps"] = json!(lamps);
    edit(&mut sidecar);
    drafted(sidecar, fixture.role())
}

#[test]
fn a_wheel_loader_reads_at_version_5_with_its_joints() {
    let toml = loader(|_| {}).unwrap();
    assert!(!toml.contains("joint") && toml.contains("body_class = \"wheel_loader\""));
    type Edit = fn(&mut Value);
    let refusals: [(&str, Edit, &str); 12] = [
        ("version 3 with joints", |s| s["version"] = json!(3), "joints are required in version 5"),
        ("version 5 without joints", |s| {
            s.as_object_mut().unwrap().remove("joints");
        }, "joints are required in version 5"),
        ("a car at version 5", |s| s["body"]["class"] = json!("car"), "wheel loader's"),
        ("a loader at version 3", |s| {
            s["version"] = json!(3);
            s.as_object_mut().unwrap().remove("joints");
        }, "wheel loader's"),
        ("a joint out of part order", |s| s["joints"].as_array_mut().unwrap().swap(1, 2), "in that order"),
        ("a later parent", |s| s["joints"][1]["parent"] = json!(12), "earlier part"),
        ("a long axis", |s| s["joints"][0]["axis"] = json!([0, 1.1, 0]), "unit axis"),
        ("limits past the pose", |s| s["joints"][0]["min_deg"] = json!(5), "min_deg"),
        ("a wheel carried twice", |s| s["joints"][1]["carries"] = json!([2]), "carried twice"),
        ("a wheel that is not there", |s| s["joints"][1]["carries"] = json!([5]), "not a wheel part"),
        ("two doors", |s| s["doors"] = json!([estate_doors()[0], estate_doors()[1]]), "doors of a WheelLoader"),
        ("cargo", |s| s["cargo"] = json!({"min": [0, 0, 0], "max": [1, 1, 1], "door": "rear"}), "cargo must be null"),
    ];
    for (what, edit, words) in refusals {
        let error = loader(edit).expect_err(what);
        assert!(error.contains(words), "{what}: {error}");
    }
    // Work lamps are the off-road machines' alone.
    let error = timber_toml(TRUCK, |s, _| {
        let work = lens("work", 16, "left", 0.4, 0.5, 1.0);
        s["lamps"].as_array_mut().unwrap().push(work);
    });
    assert!(error.unwrap_err().contains("work lamps"));
}

// The two forest machines' sidecars as models commit 79eea6b has them; their listed files are not
// in the fixture, so no hash is checked.
const HARVESTER: &str = include_str!("fixtures/hakkuukone.model.json");
const FORWARDER: &str = include_str!("fixtures/ajokone.model.json");

fn machine_toml(sidecar: &str, edit: impl FnOnce(&mut Value)) -> Result<String, String> {
    let mut sidecar: Value = serde_json::from_str(sidecar).unwrap();
    edit(&mut sidecar);
    let class = sidecar["body"]["class"].as_str().unwrap().to_owned();
    drafted(sidecar, json!({"pack_id": PACK, "asset_id": format!("vehicle.utility.{class}"),
        "vehicle_class": "utility", "vehicle_family": "truck", "seats": 1}))
}

/// The harvester's and the forwarder's drafted assets.
pub(crate) fn forest_assets() -> [AssetManifest; 2] {
    [HARVESTER, FORWARDER].map(|sidecar| AssetManifest::from_str(&machine_toml(sidecar, |_| {}).unwrap()).unwrap())
}

#[test]
fn the_forest_machines_read_and_draft() {
    let [harvester, forwarder] = forest_assets().map(|asset| asset.vehicle.unwrap());
    assert_eq!([harvester.body_class, forwarder.body_class], [BodyClass::Harvester, BodyClass::Forwarder]);
    assert_eq!([harvester.length_m, forwarder.length_m], [7.48, 9.98]);
    let axles = |v: &crate::assets::VehicleData| v.wheels.iter().step_by(2).map(|w| w.centre[2]).collect::<Vec<_>>();
    assert_eq!(axles(&harvester), [2.49, 1.05, -1.51, -2.95]);
    assert_eq!(axles(&forwarder), [3.97, 2.53, -1.63, -3.07]);
    for machine in [&harvester, &forwarder] {
        assert_eq!((machine.wheels.len(), machine.doors.len(), machine.seats), (8, 1, 1));
        assert!(machine.wheels.iter().all(|wheel| !wheel.steer));
        assert!(machine.tow.is_none() && machine.eye.is_none() && machine.towed.is_empty());
    }
}

#[test]
fn the_forest_machines_refuse_other_joints_and_loads() {
    type Edit = fn(&mut Value);
    let refusals: [(&str, &str, Edit, &str); 14] = [
        ("a harvester as a loader", HARVESTER, |s| s["body"]["class"] = json!("wheel_loader"), "parts [10, 11, 12]"),
        ("a harvester as a car", HARVESTER, |s| s["body"]["class"] = json!("car"), "only theirs"),
        ("a harvester at version 3", HARVESTER, |s| {
            s["version"] = json!(3);
            s.as_object_mut().unwrap().remove("joints");
        }, "only theirs"),
        ("a loader's part", HARVESTER, |s| s["joints"][0]["part"] = json!(10), "parts [15, 16, 17, 18, 19]"),
        ("no tool", FORWARDER, |s| {
            s["joints"].as_array_mut().unwrap().pop();
        }, "parts [15, 16, 17, 18, 19]"),
        ("a parent that is no part", HARVESTER, |s| s["joints"][2]["parent"] = json!(14), "earlier part"),
        ("its own parent", FORWARDER, |s| s["joints"][1]["parent"] = json!(16), "earlier part"),
        ("a load on a harvester", HARVESTER, |s| s["joints"][0]["carries"] = json!([5, 6, 7, 8, 9]), "carry just"),
        ("logs left behind", FORWARDER, |s| s["joints"][0]["carries"] = json!([5, 6, 7, 8]), "carry just"),
        ("a wheel on the crane", FORWARDER, |s| s["joints"][1]["carries"] = json!([1]), "carry just []"),
        ("harvester cargo", HARVESTER, |s| {
            s["cargo"] = json!({"min": [-1, 1, -1], "max": [1, 2, 1], "door": null});
        }, "cargo must be null"),
        ("a forwarder without cargo", FORWARDER, |s| s["cargo"] = Value::Null, "cargo must be stated"),
        ("a forwarder with a load door", FORWARDER, |s| s["cargo"]["door"] = json!("rear"), "cargo.door"),
        ("past the box", HARVESTER, |s| s["body"]["length_m"] = json!(7.49), "does not fit"),
    ];
    for (what, sidecar, edit, words) in refusals {
        let error = machine_toml(sidecar, edit).expect_err(what);
        assert!(error.contains(words), "{what}: {error}");
    }
    // The loader takes no forest part, and still any wheel on any of its joints.
    assert!(loader(|s| s["joints"][0]["part"] = json!(15)).unwrap_err().contains("parts [10, 11, 12]"));
    assert!(loader(|s| s["joints"][2]["carries"] = json!([4, 3])).is_ok());
}

#[test]
fn a_pack_load_checks_a_train_across_its_assets() {
    let fixture = VehicleFixture::new();
    // The pack's vehicles and warnings with `tomls` as its assets.
    let load = |tomls: &[String]| {
        let assets = fixture.mods().join(PACK).join("assets");
        let _ = fs::remove_dir_all(&assets);
        for (index, toml) in tomls.iter().enumerate() {
            let folder = assets.join(index.to_string());
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("asset.toml"), toml).unwrap();
        }
        let scan = crate::assets::scan_pack_dir(&fixture.mods());
        let ids: Vec<_> = scan.packs[0].assets.iter().map(|(asset, _)| asset.asset_id.clone()).collect();
        (ids, scan.warnings)
    };
    let unit = |unit: usize| timber_toml(unit, |_, _| {}).unwrap();
    let (ids, warnings) = load(&[unit(TRUCK), unit(DOLLY), unit(TRAILER)]);
    assert_eq!((ids.len(), warnings), (3, vec![]));
    // Eyes 0.05 m off the tow point ahead; 0.015 m passes.
    let raised = |unit: usize, y: f32| timber_toml(unit, |s, _| s["coupling"]["eye"][1] = json!(y)).unwrap();
    assert_eq!(load(&[unit(TRUCK), raised(DOLLY, 0.915), unit(TRAILER)]).1.len(), 0);
    let towing = |ids: Value| timber_toml(TRUCK, |_, r| r["towed"] = ids).unwrap();
    let (dolly, trailer) = ("vehicle.utility.timber_dolly", "vehicle.utility.timber_trailer");
    let refusals = [
        ("a missing follower", vec![unit(TRUCK), unit(DOLLY)], "is not a vehicle of this pack"),
        ("a dolly's eye off", vec![unit(TRUCK), raised(DOLLY, 0.95), unit(TRAILER)], "has its eye at"),
        ("a trailer's eye off", vec![unit(TRUCK), unit(DOLLY), raised(TRAILER, 1.30)], "has its eye at"),
        ("a follower without an eye", vec![towing(json!(["vehicle.utility.timber_truck"]))], "has no eye point"),
        (
            "a follower behind one without a tow",
            vec![
                timber_toml(TRUCK, |s, r| {
                    s["coupling"]["tow"][1] = json!(1.25);
                    r["towed"] = json!([trailer, dolly]);
                })
                .unwrap(),
                unit(DOLLY),
                unit(TRAILER),
            ],
            "without a tow point",
        ),
    ];
    for (what, tomls, words) in refusals {
        // Only the leader is left out; its followers still load.
        let (ids, warnings) = load(&tomls);
        assert_eq!((ids.len(), warnings.len()), (tomls.len() - 1, 1), "{what}: {warnings:?}");
        assert!(!ids.contains(&"vehicle.utility.timber_truck".to_owned()), "{what}");
        assert!(warnings[0].contains(words), "{what}: {}", warnings[0]);
    }
    assert!(timber_toml(TRUCK, |_, r| r["towed"] = json!([dolly, trailer, trailer])).is_err());
}
