// SPDX-License-Identifier: GPL-3.0-or-later

//! Derivation rules, the sidecar reader, the no-overwrite rule and the stale report, on a
//! fixture that follows the spec's worked example (`rintamamiestalo_porch`). The fixture's
//! `.glb` files are JSON-only GLB containers: every Rust consumer reads the JSON chunk only.

use super::report::{Line, role_mismatches, same_outline, stale_report};
use super::rules;
use super::sidecar::{Facts, Role, read_ledger, write_ledger};
use super::*;
use crate::assets::asset::geometry::{fits_lot, intersection_area};
use crate::assets::authoring::files::token;
use serde_json::json;
use std::fs;

/// A temporary models export, its sidecar, and a packs folder with one empty pack.
pub(crate) struct Fixture {
    pub(crate) root: PathBuf,
    pub(crate) sidecar: Value,
}

pub(crate) const PACK: &str = "draft-test";
pub(crate) const ASSET: &str = "building.residential.house_3";
const NAME: &str = "rintamamiestalo_porch";
const VARIANTS: [&str; 5] = ["red", "yellow", "white", "blue", "green"];

impl Fixture {
    pub(crate) fn new() -> Self {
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
    pub(crate) fn sidecar_path(&self) -> PathBuf {
        self.export().join(format!("{NAME}.model.json"))
    }
    pub(crate) fn mods(&self) -> PathBuf {
        self.root.join("mods")
    }
    pub(crate) fn pack(&self) -> PathBuf {
        self.mods().join(PACK)
    }
    pub(crate) fn write_sidecar(&self) {
        fs::write(self.sidecar_path(), self.sidecar.to_string()).unwrap();
    }

    pub(crate) fn role(&self) -> Value {
        json!({"pack_id": PACK, "asset_id": ASSET, "display_name": "House 3",
               "zone_type": "residential", "density": "low", "level": 1})
    }

    pub(crate) fn inputs(&self) -> Inputs {
        read_inputs(&self.sidecar_path(), self.role()).unwrap()
    }

    fn digest(&self, relative: &str) -> String {
        crate::assets::archive::sha256(&self.export().join(relative)).unwrap()
    }

    // The spec's worked example, with the fixture files' real digests.
    fn worked_example(&self) -> Value {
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

fn facts_with(edit: impl FnOnce(&mut Value)) -> Result<Facts, String> {
    let fixture = Fixture::new();
    let mut sidecar = fixture.sidecar.clone();
    edit(&mut sidecar);
    Facts::from_value(sidecar)
}

fn close(a: [f64; 3], b: [f64; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-9)
}

#[test]
fn the_reader_takes_the_worked_example() {
    let fixture = Fixture::new();
    let inputs = fixture.inputs();
    assert_eq!(inputs.facts.main_door().unwrap().id, "front");
    assert_eq!(inputs.facts.lods.len(), 4);
    assert_eq!(inputs.role.asset_id, ASSET);
    assert_eq!(inputs.export, fixture.export());
}

#[test]
fn the_reader_is_strict() {
    let refused = |edit: fn(&mut Value), expected: &str| {
        let error = facts_with(edit).unwrap_err();
        assert!(error.contains(expected), "{expected}: {error}");
    };
    // A newer file is refused for its version, not for the keys it adds.
    refused(
        |s| {
            s["version"] = json!(2);
            s["future"] = json!(true);
        },
        "version 2",
    );
    refused(|s| s["schema"] = json!("other"), "schema");
    refused(|s| s["extra"] = json!(1), "unknown field");
    refused(|s| s["doors"][1]["main"] = json!(true), "at most one door");
    refused(|s| s["doors"][1]["id"] = json!("front"), "repeated");
    refused(
        |s| s["doors"][0]["facing"] = json!([0, 0, 2]),
        "unit facing",
    );
    refused(
        |s| s["lods"][0]["sha256"] = json!("ABC"),
        "64 lowercase hex",
    );
    refused(
        |s| s["lods"][0]["file"] = json!("../x.glb"),
        "inside the export folder",
    );
    refused(
        |s| s["preview"]["file"] = json!("/abs/preview.png"),
        "preview path",
    );
    refused(
        |s| s["footprint"] = json!([[0, 0], [1, 1]]),
        "simple polygon",
    );
    refused(|s| s["bounds"]["min"][1] = json!(0.5), "ground");
    refused(
        |s| s["default_variant"] = json!("purple"),
        "default_variant",
    );
    refused(|s| s["source"]["commit"] = json!("9c93f65"), "40-hex");
    refused(
        |s| s["storeys"][1]["floor_y_m"] = json!(0.1),
        "lowest first",
    );
    // Door kinds: required, from the closed list, and the main door is an entrance.
    refused(
        |s| {
            s["doors"][1].as_object_mut().unwrap().remove("kind");
        },
        "kind",
    );
    refused(
        |s| s["doors"][1]["kind"] = json!("garage"),
        "unknown variant",
    );
    refused(
        |s| s["doors"][0]["kind"] = json!("service"),
        "kind entrance",
    );
    // No fallback picks a main door the builder did not tag (Q7).
    let untagged = facts_with(|s| s["doors"][0]["main"] = json!(false)).unwrap();
    assert_eq!(untagged.main_door(), None);
    // Positive shoelace area in [x, z], any start point.
    refused(
        |s| {
            s["footprint"].as_array_mut().unwrap().reverse();
        },
        "positive area",
    );
    assert!(
        facts_with(|s| {
            s["footprint"].as_array_mut().unwrap().rotate_left(3);
            // Real-data shapes: a balcony door at its upper floor's height, shed and goods
            // doors beside the unit doors, an upper storey larger than the footprint.
            let door = |id: &str, kind: &str, y: f64| {
                json!({"id": id, "kind": kind, "position": [0.0, y, -5.1],
                       "facing": [0, 0, -1], "width_m": 0.8, "height_m": 1.2, "main": false})
            };
            let doors = s["doors"].as_array_mut().unwrap();
            doors.push(door("balcony", "balcony", 3.8));
            doors.push(door("shed", "store", 0.0));
            doors.push(door("goods", "vehicle", 0.0));
            s["storeys"][1]["area_m2"] = json!(120.0);
        })
        .is_ok()
    );
}

#[test]
fn inputs_refuse_dirty_sources_changed_files_and_bad_roles() {
    let mut fixture = Fixture::new();
    let role = fixture.role();
    fs::write(fixture.export().join(format!("{NAME}_orm.png")), "changed").unwrap();
    let error = read_inputs(&fixture.sidecar_path(), role.clone())
        .err()
        .unwrap();
    assert!(error.contains("differs"), "{error}");
    fixture.sidecar = fixture.worked_example();
    fixture.sidecar["source"]["dirty"] = json!(true);
    fixture.write_sidecar();
    let error = read_inputs(&fixture.sidecar_path(), role.clone())
        .err()
        .unwrap();
    assert!(error.contains("dirty"), "{error}");
    fixture.sidecar["source"]["dirty"] = json!(false);
    fixture.write_sidecar();
    for (key, value, expected) in [
        ("zone_type", json!("service"), "zoned building"),
        ("level", json!(0), "level"),
        ("asset_id", json!("Bad Id"), "asset id"),
        ("economy_profile", json!("grocery_basic"), "economy_profile"),
        ("colour", json!("red"), "unknown field"),
        ("lot_cells", json!([2, 0]), "at least 1"),
        // A workplace without a profile never spawns: refused up front.
        ("zone_type", json!("commercial"), "a commercial role needs an economy_profile"),
        ("zone_type", json!("industrial"), "an industrial role needs an economy_profile"),
    ] {
        let mut role = role.clone();
        role[key] = value;
        let error = read_inputs(&fixture.sidecar_path(), role).err().unwrap();
        assert!(error.contains(expected), "{key}: {error}");
    }
}

#[test]
fn r1_lot_cells_cover_the_bounds_with_the_editor_tolerance() {
    assert_eq!(rules::lot_cells(10.70), 2);
    assert_eq!(rules::lot_cells(13.68), 2);
    assert_eq!(rules::lot_cells(20.0), 2);
    assert_eq!(rules::lot_cells(20.009), 2);
    assert_eq!(rules::lot_cells(20.02), 3);
    assert_eq!(rules::lot_cells(0.5), 1);
    // The evidence table: rowhouse_1, the grocery and the factory (one cell less deep than
    // its hand value, which added a yard cell).
    assert_eq!(rules::lot_cells(36.78), 4);
    assert_eq!([rules::lot_cells(35.0), rules::lot_cells(21.0)], [4, 3]);
    assert_eq!([rules::lot_cells(42.60), rules::lot_cells(28.25)], [5, 3]);
    let fixture = Fixture::new();
    assert_eq!(rules::tight_lot(&fixture.inputs().facts), [2, 2]);
}

// The worked example resized to `width` × `depth` metres with `dwellings`.
fn sized(width: f64, depth: f64, dwellings: u32) -> Facts {
    let fixture = Fixture::new();
    let mut facts = fixture.inputs().facts;
    facts.bounds.min = [-width / 2.0, 0.0, -depth / 2.0];
    facts.bounds.max = [width / 2.0, 9.0, depth / 2.0];
    facts.dwellings = dwellings;
    facts
}

#[test]
fn r1_gives_a_detached_house_its_yard_and_anything_else_the_tight_lot() {
    // `rintamamiestalo_gable_entry`: 9.08 m wide needs 3 m each side, so 2 cells across.
    assert_eq!(rules::lot(&sized(9.08, 14.98, 1), None).unwrap(), [2, 2]);
    // The other three houses stay 2 × 2.
    for (width, depth) in [(10.70, 14.08), (10.70, 13.68), (10.70, 12.44)] {
        assert_eq!(rules::lot(&sized(width, depth, 1), None).unwrap(), [2, 2]);
    }
    // The yard margins with the 0.01 m slack: 14.01 + 6 m fits 2 cells, 14.03 does not.
    assert_eq!(rules::lot(&sized(14.01, 10.0, 1), None).unwrap(), [2, 2]);
    assert_eq!(rules::lot(&sized(14.03, 16.02, 1), None).unwrap(), [3, 3]);
    // A terrace and a shop keep the tight fit.
    assert_eq!(rules::lot(&sized(9.08, 14.98, 4), None).unwrap(), [1, 2]);
    assert_eq!(rules::lot(&sized(35.0, 21.0, 0), None).unwrap(), [4, 3]);
}

#[test]
fn r1_uses_an_ordered_lot_as_is_and_refuses_one_the_model_does_not_fit() {
    let shop = sized(35.0, 21.0, 0);
    assert_eq!(rules::lot(&shop, Some([5, 4])).unwrap(), [5, 4]);
    assert_eq!(rules::lot(&shop, Some([4, 3])).unwrap(), [4, 3]);
    let error = rules::lot(&shop, Some([4, 2])).unwrap_err();
    assert!(error.contains("[4, 3]"), "{error}");
    // An ordered lot wins over the house yard, too.
    assert_eq!(
        rules::lot(&sized(9.08, 14.98, 1), Some([1, 2])).unwrap(),
        [1, 2]
    );
    let fixture = Fixture::new();
    let mut role = fixture.role();
    role["lot_cells"] = json!([3, 4]);
    let inputs = read_inputs(&fixture.sidecar_path(), role.clone()).unwrap();
    let derived = derive(&inputs, &fixture.mods(), &fixture.root).unwrap();
    let params = &derived.document["params"];
    assert_eq!(
        [&params["lot_width_cells"], &params["lot_depth_cells"]],
        [3, 4]
    );
    // R2 stays back-flush in the ordered lot: z = −20 + 6.84.
    let z = params["mesh_parts"][0]["position"][2].as_f64().unwrap();
    assert!((z + 13.16).abs() < 1e-9, "{z}");
    role["lot_cells"] = json!([1, 1]);
    let inputs = read_inputs(&fixture.sidecar_path(), role).unwrap();
    let error = derive(&inputs, &fixture.mods(), &fixture.root)
        .err()
        .unwrap();
    assert!(error.contains("too small"), "{error}");
}

#[test]
fn r2_places_the_part_centred_across_and_on_the_back_edge() {
    let fixture = Fixture::new();
    let facts = fixture.inputs().facts;
    // `house_3` by hand: z −3.16, the same.
    assert!(close(rules::part_position(&facts, 2), [0.0, 0.0, -3.16]));
    let mut offset = facts.clone();
    offset.bounds.min[0] = -4.0;
    assert!(close(
        rules::part_position(&offset, 3),
        [-0.675, 0.0, -8.16]
    ));
    assert_eq!(
        rules::free_space(&facts, [2, 2], rules::part_position(&facts, 2)),
        json!({"front_m": 6.32, "back_m": 0.0, "left_m": 4.65, "right_m": 4.65})
    );
}

#[test]
fn r4_puts_the_entrance_on_the_main_door_wall_plane_at_ground_level() {
    let fixture = Fixture::new();
    let facts = fixture.inputs().facts;
    let part = rules::part_position(&facts, 2);
    let entrance = rules::entrance(part, facts.main_door().unwrap());
    let position: [f64; 3] = serde_json::from_value(entrance["position"].clone()).unwrap();
    assert!(close(position, [-1.2, 0.0, 1.94]));
    assert_eq!(entrance["forward"], json!([0.0, 0.0, 1.0]));
    assert_eq!(entrance["anchor_type"], "entrance");
    assert_eq!(entrance["name"], "main");
}

#[test]
fn r5_flat_size_rounds_to_ten_and_caps_one_dwelling_at_80() {
    let fixture = Fixture::new();
    let mut facts = fixture.inputs().facts;
    // 0.8 × 144.6 = 115.7 → 120, capped at 80 for one dwelling.
    assert_eq!(rules::flat_size_m2(&facts), Some(80.0));
    let plate = |facts: &mut Facts, per_dwelling: f64, dwellings: u32| {
        facts.dwellings = dwellings;
        facts.storeys = vec![super::sidecar::Storey {
            floor_y_m: 0.0,
            area_m2: per_dwelling * f64::from(dwellings),
        }];
        rules::flat_size_m2(facts)
    };
    // The terraces: 102 and 120 m² wall plates per dwelling.
    assert_eq!(plate(&mut facts, 102.0, 6), Some(80.0));
    assert_eq!(plate(&mut facts, 120.0, 4), Some(100.0));
    // Halves round away from zero: 0.8 × 106.25 = 85 → 90.
    assert_eq!(plate(&mut facts, 106.25, 2), Some(90.0));
    assert_eq!(plate(&mut facts, 60.0, 1), Some(50.0));
    assert_eq!(plate(&mut facts, 2.0, 1), None);
    assert_eq!(plate(&mut facts, 100.0, 0), None);
}

#[test]
fn r6_bands_follow_the_tier_count() {
    assert_eq!(
        rules::lod_bands(4).unwrap(),
        [
            (0.0, Some(35.0)),
            (35.0, Some(70.0)),
            (70.0, Some(120.0)),
            (120.0, None)
        ]
    );
    assert_eq!(rules::lod_bands(1).unwrap(), [(0.0, None)]);
    assert!(rules::lod_bands(5).is_err());
    assert!(rules::lod_bands(0).is_err());
}

#[test]
fn r7_one_scheme_per_variant_sorted_by_id() {
    assert_eq!(rules::scheme_name("dark_red"), "Dark Red");
    assert_eq!(rules::scheme_name("red"), "Red");
    let fixture = Fixture::new();
    let facts = fixture.inputs().facts;
    let materials = vec![NAME.to_owned(); 4];
    let appearance = rules::appearance(&facts, "part.glb", &materials);
    let ids: Vec<_> = appearance["schemes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["blue", "green", "red", "white", "yellow"]);
    assert_eq!(appearance["default_scheme"], "red");
    assert_eq!(appearance["spawn"], "random_scheme");
    assert_eq!(
        appearance["schemes"][2]["overrides"][0],
        json!({"part": "part.glb", "materials": materials,
               "albedo": format!("colours/{NAME}_albedo_red.png")})
    );
    let parsed: crate::assets::asset::BuildingAppearance =
        serde_json::from_value(appearance).unwrap();
    assert_eq!(parsed.schemes[0].name, "Blue");
}

#[test]
fn r7_stops_a_tier_with_other_than_one_material() {
    let fixture = Fixture::new();
    let mut model = model_json(NAME, 342);
    model["materials"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name": "glass"}));
    let path = fixture.export().join(format!("{NAME}_lod3.glb"));
    fs::write(&path, glb(&model)).unwrap();
    let mut fixture = fixture;
    fixture.sidecar["lods"][3]["sha256"] = json!(crate::assets::archive::sha256(&path).unwrap());
    fixture.write_sidecar();
    let error = derive(&fixture.inputs(), &fixture.mods(), &fixture.root)
        .err()
        .unwrap();
    assert!(error.contains("exactly one named material"), "{error}");
}

#[test]
fn r8_crops_the_preview_about_its_centre_to_four_by_three() {
    assert_eq!(rules::thumbnail_crop([1600, 1000]), [133, 0, 1333, 1000]);
    assert_eq!(rules::thumbnail_crop([1024, 768]), [0, 0, 1024, 768]);
    assert_eq!(rules::thumbnail_crop([800, 800]), [0, 100, 800, 600]);
}

#[test]
fn r9_and_the_document_carry_the_presets_and_role_inputs_only() {
    let fixture = Fixture::new();
    let derived = derive(&fixture.inputs(), &fixture.mods(), &fixture.root).unwrap();
    let params = &derived.document["params"];
    assert_eq!(params["window_brightness"], 3.0);
    assert_eq!(params["placement_mode"], "zoned_private");
    assert_eq!(params["frontage_forward"], json!([0.0, 0.0, 1.0]));
    assert_eq!(params["thumbnail"], "thumbnail.webp");
    assert_eq!(params["household_capacity"], 1);
    assert_eq!(params["flat_size_m2"], 80.0);
    assert_eq!(params["pack_name"], "Draft Test");
    for absent in [
        "asset_set",
        "economy_profile",
        "min_zone_width_cells",
        "yard_hedge",
    ] {
        assert!(params[absent].is_null(), "{absent}");
    }
    assert_eq!(params["site_surfaces"], json!([]));
    let part = &params["mesh_parts"][0];
    assert_eq!(part["name"], format!("{NAME}_lod0.glb"));
    assert_eq!(part["pivot_offset"], json!([0.0, 0.0, 0.0]));
    assert_eq!(
        part["lods"][3],
        json!({"file": format!("{NAME}_lod3.glb"), "distance_min_m": 120.0})
    );
    assert_eq!(derived.document["sources"][0].as_array().unwrap().len(), 4);
    assert_eq!(
        derived.document["colour_sources"][format!("colours/{NAME}_albedo_blue.png")],
        json!(fixture.export().join(format!("{NAME}_albedo_blue.png")))
    );
    assert_eq!(derived.preview, fixture.export().join("../preview.png"));
    let mut role = fixture.role();
    role["asset_set"] = json!("veterans");
    let inputs = read_inputs(&fixture.sidecar_path(), role).unwrap();
    let derived = derive(&inputs, &fixture.mods(), &fixture.root).unwrap();
    assert_eq!(derived.document["params"]["asset_set"], "veterans");
    // The same inputs derive the same document.
    let again = derive(&inputs, &fixture.mods(), &fixture.root).unwrap();
    assert_eq!(derived.document, again.document);
}

#[test]
fn a_missing_pack_is_a_refusal() {
    let fixture = Fixture::new();
    let mut role = fixture.role();
    role["pack_id"] = json!("absent");
    let inputs = read_inputs(&fixture.sidecar_path(), role).unwrap();
    assert!(derive(&inputs, &fixture.mods(), &fixture.root).is_err());
}

#[test]
fn anything_at_the_asset_path_blocks_the_draft() {
    let fixture = Fixture::new();
    let inputs = fixture.inputs();
    let target = fixture.pack().join("assets").join(ASSET);
    assert!(existing(&fixture.pack(), &inputs).is_none());
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    fs::write(&target, "a file").unwrap();
    assert!(existing(&fixture.pack(), &inputs).is_some());
    fs::remove_file(&target).unwrap();
    fs::create_dir(&target).unwrap();
    let report = existing(&fixture.pack(), &inputs).unwrap();
    assert_eq!(report.lines[0].field, "asset_id");
    assert!(report.doors.is_empty());
    fs::remove_dir(&target).unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(fixture.root.join("nowhere"), &target).unwrap();
        assert!(existing(&fixture.pack(), &inputs).is_some());
    }
}

#[test]
fn the_ledger_round_trips_through_the_strict_reader() {
    let fixture = Fixture::new();
    assert_eq!(read_ledger(&fixture.pack(), ASSET).unwrap(), None);
    let path = write_ledger(&fixture.pack(), ASSET, &fixture.sidecar, &fixture.role(), None).unwrap();
    assert_eq!(
        path,
        fixture
            .pack()
            .join("model_sources")
            .join(format!("{ASSET}.json"))
    );
    assert_eq!(
        read_ledger(&fixture.pack(), ASSET).unwrap(),
        Some(Facts::from_value(fixture.sidecar.clone()).unwrap())
    );
    fs::write(&path, "{\"sidecar\": {}, \"role\": {}}").unwrap();
    assert!(read_ledger(&fixture.pack(), ASSET).is_err());
    assert!(Role::parse(fixture.role()).is_ok());
}

// `house_3` as the owner's pack holds it, with a level-1 hand entrance and asphalt walk.
fn hand_manifest(entrance: [f32; 3], surface: &str) -> crate::assets::AssetManifest {
    let schemes: String = VARIANTS
        .iter()
        .map(|id| {
            format!(
                "\n[[building.appearance.schemes]]\nid = \"{id}\"\nname = \"{id}\"\n\
                 [[building.appearance.schemes.overrides]]\npart = \"{NAME}_lod0.glb\"\n\
                 materials = [\"{NAME}\"]\nalbedo = \"colours/{NAME}_albedo_{id}.png\"\n"
            )
        })
        .collect();
    let [x, y, z] = entrance;
    crate::assets::AssetManifest::from_str(&format!(
        "asset_id = \"{ASSET}\"\ndisplay_name = \"House 3\"\n[building]\n\
         placement_mode = \"zoned_private\"\nzone_type = \"residential\"\ndensity = \"low\"\n\
         lot_width_cells = 2\nlot_depth_cells = 2\nlevel = 1\nhousehold_capacity = 1\n\
         flat_size_m2 = 80\n[[mesh_parts]]\nname = \"{NAME}_lod0.glb\"\n\
         position = [-0.036335707, 0, -3.1599998]\n[[mesh_parts.lods]]\n\
         file = \"{NAME}_lod0.glb\"\ndistance_min_m = 0\n[[anchors]]\ntype = \"entrance\"\n\
         name = \"main\"\nposition = [{x}, {y}, {z}]\nforward = [0, 0, 1]\n\
         [[site_surfaces]]\nmaterial = \"asphalt\"\nname = \"walk\"\nvertices = {surface}\n\
         [building.appearance]\ndefault_scheme = \"red\"\n{schemes}"
    ))
    .unwrap()
}

fn published(fixture: &Fixture, facts: &Facts) -> BTreeMap<String, String> {
    let mut files: BTreeMap<String, String> = facts
        .hashed_files()
        .into_iter()
        .filter(|(file, _)| !file.starts_with(".."))
        .map(|(file, digest)| (file.to_owned(), digest.to_owned()))
        .collect();
    for variant in &facts.variants {
        files.insert(rules::colour_path(&variant.albedo), variant.sha256.clone());
    }
    // The hand asset publishes LOD0 only.
    files.retain(|file, _| !file.contains("_lod") || file.ends_with("_lod0.glb"));
    let _ = fixture;
    files
}

fn checks(lines: &[Line]) -> Vec<&str> {
    lines.iter().map(|line| line.check).collect()
}

#[test]
fn the_stale_report_names_each_difference_and_its_editor_field() {
    let fixture = Fixture::new();
    let facts = fixture.inputs().facts;
    let walk = "[[-3.57, 3], [1.43, 3], [1.43, 10], [-3.57, 10]]";
    // The hand house: anchor 0.37 m from the door, walk in front of the porch.
    let manifest = hand_manifest([-1.14, 0.0, 1.58], walk);
    let mut files = published(&fixture, &facts);
    let lines = stale_report(&facts, None, &manifest, &files);
    // Tiers 1-3 exist in the model only.
    assert_eq!(checks(&lines), ["files", "files", "files"], "{lines:?}");
    assert!(lines.iter().all(|line| line.field == "mesh_parts"));

    // A changed texture, an entrance off the door, a walk under the porch, a missing scheme
    // and one more dwelling.
    files.insert(format!("{NAME}_orm.png"), "0".repeat(64));
    let mut moved = facts.clone();
    moved.dwellings = 2;
    moved.variants.push(super::sidecar::Variant {
        id: "grey".into(),
        albedo: format!("{NAME}_albedo_grey.png"),
        sha256: "1".repeat(64),
        cutout: None,
    });
    let manifest = hand_manifest(
        [-3.0, 0.0, 1.58],
        "[[-3.57, 0], [1.43, 0], [1.43, 10], [-3.57, 10]]",
    );
    let lines = stale_report(&moved, Some(&facts), &manifest, &files);
    let found = checks(&lines);
    for expected in [
        "files",
        "facts",
        "entrance",
        "site_layout",
        "schemes",
        "capacity",
    ] {
        assert!(found.contains(&expected), "{expected}: {lines:?}");
    }
    assert!(
        lines
            .iter()
            .any(|l| l.check == "files" && l.field == "appearance")
    );
    assert!(
        lines
            .iter()
            .any(|l| l.check == "capacity" && l.field == "household_capacity")
    );

    // With a ledger, the door's own move is reported from 0.05 m.
    let mut door_moved = facts.clone();
    door_moved.doors[0].position[0] += 0.06;
    let manifest = hand_manifest([-1.14, 0.0, 1.58], walk);
    let lines = stale_report(&door_moved, Some(&facts), &manifest, &files);
    assert!(
        lines
            .iter()
            .any(|l| l.check == "entrance" && l.message.contains("moved"))
    );
    assert!(
        lines
            .iter()
            .any(|l| l.check == "facts" && l.message.contains("door 'front'"))
    );

    // Bounds that no longer fit the lot through the present part.
    let mut grown = facts.clone();
    grown.bounds.max[0] = 12.0;
    let lines = stale_report(&grown, None, &manifest, &files);
    assert!(lines.iter().any(|l| l.check == "lot_fit"));
}

#[test]
fn triangles_come_from_the_index_counts() {
    let fixture = Fixture::new();
    let path = fixture.export().join(format!("{NAME}_lod0.glb"));
    assert_eq!(acceptance::glb_triangles(&path).unwrap(), 2642);
}

#[test]
fn lot_fit_and_overlap_geometry() {
    assert!(fits_lot(
        [[-10.0, -10.0], [10.005, 10.0]],
        [10.0, 10.0],
        0.01
    ));
    assert!(!fits_lot(
        [[-10.0, -10.0], [10.02, 10.0]],
        [10.0, 10.0],
        0.01
    ));
    let square = [[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]];
    let inner = [[0.5, 0.5], [1.0, 0.5], [1.0, 1.0]];
    let apart = [[3.0, 3.0], [4.0, 3.0], [4.0, 4.0]];
    let beside = [[2.0, 0.5], [3.0, 0.5], [3.0, 1.5], [2.0, 1.5]];
    let across = [[1.5, -1.0], [3.0, -1.0], [3.0, 3.0], [1.5, 3.0]];
    for (a, b, area) in [
        (&square[..], &inner[..], 0.125),
        (&inner, &square, 0.125),
        (&square, &apart, 0.0),
        // Touching along an edge or at a corner shares no area.
        (&square, &beside, 0.0),
        (&square, &[[2.0, 2.0], [3.0, 2.0], [3.0, 3.0]], 0.0),
        (&square, &across, 1.0),
    ] {
        assert!((intersection_area(a, b) - area).abs() < 1e-6, "{b:?}");
    }
    let mut part = crate::assets::MeshPart::single_lod0("p", "p.glb");
    part.rotation_degrees = [0.0, 90.0, 0.0];
    part.position = [1.0, 0.0, 0.0];
    let plan = part.plan_bounds([[-2.0, 0.0, -1.0], [2.0, 3.0, 1.0]]);
    for (actual, expected) in plan.iter().flatten().zip([0.0, -2.0, 2.0, 2.0]) {
        assert!((actual - expected).abs() < 1e-5, "{plan:?}");
    }
}

// The worked example's footprint through `hand_manifest`'s part reaches z 1.94 at the porch front.
fn site_lines(facts: &Facts, ledger: Option<&Facts>, surface: &str) -> Vec<Line> {
    let fixture = Fixture::new();
    let manifest = hand_manifest([-1.14, 0.0, 1.58], surface);
    stale_report(facts, ledger, &manifest, &published(&fixture, facts))
        .into_iter()
        .filter(|line| line.check == "site_layout")
        .collect()
}

#[test]
fn a_site_surface_touching_the_footprint_or_holding_all_of_it_is_not_reported() {
    let facts = Fixture::new().inputs().facts;
    // Its back edge lies on the porch's front wall.
    let touching = "[[-3.57, 1.94], [1.43, 1.94], [1.43, 10], [-3.57, 10]]";
    assert_eq!(site_lines(&facts, Some(&facts), touching), []);
    // A lot-wide pad under the whole building.
    let pad = "[[-10, -10], [10, -10], [10, 10], [-10, 10]]";
    assert_eq!(site_lines(&facts, None, pad), []);
    let mut changed = facts.clone();
    changed.footprint[0][0] -= 0.5;
    assert_eq!(site_lines(&facts, Some(&changed), pad), []);
}

#[test]
fn a_partial_overlap_is_information_unless_the_ledger_footprint_changed() {
    let facts = Fixture::new().inputs().facts;
    // Under the porch: x −2.74..0.26 of the walk, z 0..1.94.
    let walk = "[[-3.57, 0], [1.43, 0], [1.43, 10], [-3.57, 10]]";
    for ledger in [None, Some(&facts)] {
        let lines = site_lines(&facts, ledger, walk);
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(!lines[0].stale, "{lines:?}");
        assert!(!lines[0].message.contains("new"), "{lines:?}");
        assert!(lines[0].message.contains("5.82 m²"), "{lines:?}");
    }
    // The same outline listed from another start point is no change.
    let mut rotated = facts.clone();
    rotated.footprint.rotate_left(3);
    let lines = site_lines(&facts, Some(&rotated), walk);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(!lines[0].stale, "{lines:?}");
    let mut drafted = facts.clone();
    drafted.footprint[4][1] = 4.0;
    let lines = site_lines(&facts, Some(&drafted), walk);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].stale, "{lines:?}");
    assert!(lines[0].message.contains("footprint changed"), "{lines:?}");
}

#[test]
fn an_outline_from_another_start_point_is_the_same_outline() {
    let facts = Fixture::new().inputs().facts;
    let outline = &facts.footprint;
    for start in 0..outline.len() {
        let mut rotated = outline.clone();
        rotated.rotate_left(start);
        assert!(same_outline(outline, &rotated), "{start}");
    }
    let mut moved = outline.clone();
    moved.rotate_left(2);
    moved[5][0] += 0.0001;
    assert!(!same_outline(outline, &moved));
    // The reverse winding and a dropped point are other outlines.
    let mut reversed = outline.clone();
    reversed.reverse();
    assert!(!same_outline(outline, &reversed));
    assert!(!same_outline(outline, &outline[1..]));
    // The facts line follows the same rule.
    let mut rotated = facts.clone();
    rotated.footprint.rotate_left(1);
    let fixture = Fixture::new();
    let manifest = hand_manifest([-1.14, 0.0, 1.58], "[[0, 0], [1, 0], [1, 1]]");
    let files = published(&fixture, &facts);
    let footprint_line = |lines: Vec<Line>| {
        lines
            .iter()
            .any(|l| l.message.starts_with("footprint changed"))
    };
    assert!(!footprint_line(stale_report(
        &facts,
        Some(&rotated),
        &manifest,
        &files
    )));
    let mut moved = facts.clone();
    moved.footprint[0][0] -= 0.5;
    assert!(footprint_line(stale_report(
        &facts,
        Some(&moved),
        &manifest,
        &files
    )));
}

#[test]
fn a_hero_model_is_refused_for_a_zoned_role() {
    let mut fixture = Fixture::new();
    fixture.sidecar["hero"] = json!(true);
    fixture.write_sidecar();
    let error = read_inputs(&fixture.sidecar_path(), fixture.role())
        .err()
        .unwrap();
    assert!(error.contains("hero model"), "{error}");
}

#[test]
fn role_inputs_that_differ_from_the_existing_asset_are_information_lines() {
    let fixture = Fixture::new();
    let manifest = hand_manifest([-1.14, 0.0, 1.58], "[[0, 0], [1, 0], [1, 1]]");
    let role = |edit: fn(&mut Value)| {
        let mut role = fixture.role();
        edit(&mut role);
        Role::parse(role).unwrap()
    };
    assert_eq!(role_mismatches(&role(|_| {}), &manifest), []);
    // A lot the role does not give is not compared.
    assert_eq!(
        role_mismatches(&role(|r| r["lot_cells"] = json!([2, 2])), &manifest),
        []
    );
    let lines = role_mismatches(
        &role(|r| {
            r["level"] = json!(2);
            r["density"] = json!("medium");
            r["lot_cells"] = json!([3, 2]);
            r["asset_set"] = json!("veterans");
            r["zone_type"] = json!("commercial");
            r["economy_profile"] = json!("grocery_basic");
        }),
        &manifest,
    );
    let fields: Vec<_> = lines.iter().map(|line| line.field).collect();
    assert_eq!(
        fields,
        [
            "level",
            "zone_type",
            "density",
            "lot_cells",
            "asset_set",
            "economy_profile"
        ]
    );
    assert!(lines.iter().all(|line| !line.stale && line.check == "role"));
    assert_eq!(
        lines[0].message,
        "the role gives level 2, the existing asset has 1"
    );
    assert_eq!(
        lines[4].message,
        "the role gives asset_set 'veterans', the existing asset has none"
    );
}

#[test]
fn a_role_defaults_its_level_and_display_name() {
    let fixture = Fixture::new();
    let mut role = fixture.role();
    let object = role.as_object_mut().unwrap();
    object.remove("level");
    object.remove("display_name");
    let parsed = Role::parse(role.clone()).unwrap();
    assert_eq!((parsed.level, parsed.display_name.as_str()), (1, "House 3"));
    role["asset_id"] = json!("building.residential.house_1_level_2");
    role["display_name"] = json!(" ");
    assert_eq!(Role::parse(role).unwrap().display_name, "House 1");
    // Only a trailing `_level_<digits>` of the last segment is dropped.
    for (id, name) in [
        ("rowhouse", "Rowhouse"),
        ("building.residential.rowhouse_2_level_12", "Rowhouse 2"),
        ("building.residential.level_2", "Level 2"),
        ("building.residential.house_level_two", "House Level Two"),
        ("building.residential.house_level_2_b", "House Level 2 B"),
        ("building.residential.house_level_", "House Level"),
    ] {
        assert_eq!(super::sidecar::default_display_name(id), name, "{id}");
    }
    let mut role = fixture.role();
    role["pack_id"] = json!("Kuopio");
    let error = Role::parse(role).unwrap_err();
    assert!(
        error.contains("lowercase letters, digits and hyphens"),
        "{error}"
    );
}

// `PARK-21`: the optional `passages` of schema version 1, in the sidecar's frame.
fn with_passage(sidecar: &mut Value) {
    sidecar["passages"] = json!([{
        "id": "carport", "position": [-4.0, 0.0, 2.9], "forward": [0, 0, -1],
        "width_m": 1.5, "length_m": 4.0, "clear_height_m": 2.2, "through": false
    }]);
}

#[test]
fn the_reader_takes_passages_or_their_absence_and_refuses_bad_ones() {
    let absent = facts_with(|_| {}).unwrap();
    assert_eq!(absent.passages, None, "today's sidecars carry none");
    assert!(facts_with(|s| s["passages"] = json!([])).unwrap().passages == Some(Vec::new()));
    let facts = facts_with(with_passage).unwrap();
    let passage = &facts.passages.as_ref().unwrap()[0];
    assert_eq!((passage.id.as_str(), passage.width_m, passage.through), ("carport", 1.5, false));
    let refused = |edit: fn(&mut Value), expected: &str| {
        let error = facts_with(|s| {
            with_passage(s);
            edit(&mut s["passages"][0]);
        })
        .unwrap_err();
        assert!(error.contains(expected), "{expected}: {error}");
    };
    refused(|p| p["facing"] = json!([0, 0, 1]), "unknown field");
    refused(|p| p["id"] = json!(" "), "empty or repeated");
    refused(|p| p["forward"] = json!([0, 0.5, -1]), "horizontal unit forward");
    refused(|p| p["forward"] = json!([0, 0, -2]), "horizontal unit forward");
    refused(|p| p["position"] = json!([-4.0, 0.3, 2.9]), "on the ground");
    refused(|p| p["clear_height_m"] = json!(0.0), "positive width");
    refused(
        |p| {
            p.as_object_mut().unwrap().remove("through");
        },
        "missing field",
    );
    let error = facts_with(|s| {
        with_passage(s);
        let copy = s["passages"][0].clone();
        s["passages"].as_array_mut().unwrap().push(copy);
    })
    .unwrap_err();
    assert!(error.contains("empty or repeated"), "{error}");
}

// The draft puts the model's passages on the part that shows it, in its own (the `.glb`'s)
// frame, so the R2 position places them with the model; it drafts no loading bay, exit or way.
#[test]
fn the_draft_declares_the_models_passages_on_its_part() {
    let mut fixture = Fixture::new();
    with_passage(&mut fixture.sidecar);
    fixture.write_sidecar();
    let derived = derive(&fixture.inputs(), &fixture.mods(), &fixture.root).unwrap();
    let params = &derived.document["params"];
    assert_eq!(
        params["mesh_parts"][0]["passages"],
        json!([{"name": "carport", "position": [-4.0, 0.0, 2.9], "forward": [0.0, 0.0, -1.0],
                "width_m": 1.5, "length_m": 4.0, "clear_height_m": 2.2, "through": false}])
    );
    let anchors = params["anchors"].as_array().unwrap();
    // the entrances and, since round P13m, the facts' service doors
    assert!(
        (anchors.iter()).all(|a| a["anchor_type"] == "entrance" || a["anchor_type"] == "service_door"),
        "{anchors:?}"
    );
    // Without the field the part has no passages, as before.
    let plain = Fixture::new();
    let plain = derive(&plain.inputs(), &plain.mods(), &plain.root).unwrap();
    assert!(plain.document["params"]["mesh_parts"][0].get("passages").is_none());
}

// `PARCEL-83`: a shop with a lane along the street is served at the kerb, so its wide vehicle
// door is drafted as no loading door and the report names it; the same shop without the lane, and
// a factory with it, keep theirs.
#[test]
fn a_forecourt_shop_drafts_no_loading_door() {
    let drafted = |lane: bool, zone: &str| {
        let facts = facts_with(|s| {
            let wash = json!({"id": "wash", "kind": "vehicle", "position": [-3.0, 0.0, -5.1],
                "facing": [0, 0, 1], "width_m": 3.0, "height_m": 3.0, "main": false});
            s["doors"].as_array_mut().unwrap().push(wash);
            if lane {
                s["passages"] = json!([{"id": "lane", "position": [5.35, 0.0, 4.0],
                    "forward": [-1.0, 0.0, 0.0], "width_m": 3.0, "length_m": 10.7,
                    "clear_height_m": 4.0, "through": true}]);
            }
        })
        .unwrap();
        let role = Role::parse(json!({"pack_id": "test-pack", "asset_id": "building.shop",
            "zone_type": zone, "density": "low", "economy_profile": "grocery_kiosk"}))
        .unwrap();
        let doors = rules::other_doors(&facts, &role, [0.0; 3]);
        let loading = doors.anchors.iter().filter(|a| a["anchor_type"] == "loading_door").count();
        (loading, doors.at_kerb)
    };
    let words = "wash: not a loading door: a forecourt shop is served at the kerb".to_owned();
    assert_eq!(drafted(true, "commercial"), (0, vec![words]));
    assert_eq!(drafted(false, "commercial"), (1, Vec::new()));
    assert_eq!(drafted(true, "industrial"), (1, Vec::new()));
}

// The stale report compares the model's passages with the part's by name; an absent field
// leaves the part's as authored with an information line.
#[test]
fn the_stale_report_compares_passages_when_the_model_declares_them() {
    let fixture = Fixture::new();
    let files = published(&fixture, &fixture.inputs().facts);
    let walk = "[[-3.57, 3], [1.43, 3], [1.43, 10], [-3.57, 10]]";
    let facts = facts_with(with_passage).unwrap();
    let passages = |lines: &[Line]| -> Vec<(bool, String)> {
        lines
            .iter()
            .filter(|l| l.check == "passages")
            .map(|l| (l.stale, l.message.clone()))
            .collect()
    };
    let manifest = hand_manifest([-1.14, 0.0, 1.58], walk);
    let lines = stale_report(&facts, None, &manifest, &files);
    assert_eq!(
        passages(&lines),
        [(true, format!("the model has passage 'carport', part '{NAME}_lod0.glb' does not"))]
    );
    let mut manifest = hand_manifest([-1.14, 0.0, 1.58], walk);
    let part: crate::assets::asset::Passage = serde_json::from_value(
        json!({"name": "carport", "position": [-4.0, 0.0, 2.9], "forward": [0, 0, -1],
               "width_m": 1.5, "length_m": 4.0, "clear_height_m": 2.2}),
    )
    .unwrap();
    manifest.mesh_parts[0].passages.push(part);
    assert!(passages(&stale_report(&facts, None, &manifest, &files)).is_empty());
    let mut taller = facts.clone();
    taller.passages.as_mut().unwrap()[0].clear_height_m = 2.4;
    assert_eq!(
        passages(&stale_report(&taller, Some(&facts), &manifest, &files)),
        [(true, format!("passage 'carport' of part '{NAME}_lod0.glb' differs from the model's"))]
    );
    assert!(
        stale_report(&taller, Some(&facts), &manifest, &files)
            .iter()
            .any(|l| l.check == "facts" && l.message.contains("passages"))
    );
    let absent = facts_with(|_| {}).unwrap();
    assert_eq!(
        passages(&stale_report(&absent, None, &manifest, &files)),
        [(false, format!("the model's sidecar declares no passages; part '{NAME}_lod0.glb' keeps its 1 as authored"))]
    );
}

// A part of a multi-building asset, such as a chimney with only a cleanout hatch: no door and no
// occupied storey.
fn doorless(sidecar: &mut Value) {
    sidecar["doors"] = json!([]);
    sidecar["storeys"] = json!([]);
}

#[test]
fn the_reader_takes_a_model_without_a_main_door_and_refuses_two_or_one_not_an_entrance() {
    let facts = facts_with(doorless).unwrap();
    assert_eq!((facts.doors.len(), facts.storeys.len()), (0, 0));
    assert_eq!(facts.main_door(), None);
    let error = facts.main_entrance().unwrap_err();
    assert!(error.contains("a zoned building needs one"), "{error}");
    let error = facts_with(|s| {
        s["doors"][1]["kind"] = json!("entrance");
        s["doors"][1]["main"] = json!(true);
    })
    .unwrap_err();
    assert!(error.contains("at most one door as main"), "{error}");
    let error = facts_with(|s| s["doors"][0]["kind"] = json!("vehicle")).unwrap_err();
    assert!(error.contains("'front' must be of kind entrance"), "{error}");
}

#[test]
fn a_draft_without_a_main_entrance_or_a_home_without_storeys_is_refused_up_front() {
    let mut fixture = Fixture::new();
    let commercial = || {
        let mut role = fixture.role();
        role["zone_type"] = json!("commercial");
        role["economy_profile"] = json!("grocery_basic");
        role
    };
    let (residential, commercial) = (fixture.role(), commercial());
    fixture.sidecar["doors"][0]["main"] = json!(false);
    fixture.write_sidecar();
    // Up front: refused before the files are hashed, so a changed file does not hide it.
    fs::write(fixture.export().join(format!("{NAME}_orm.png")), "changed").unwrap();
    for role in [&residential, &commercial] {
        let error = read_inputs(&fixture.sidecar_path(), role.clone())
            .err()
            .unwrap();
        assert_eq!(
            error,
            format!(
                "{NAME} has no main entrance door: a zoned building needs one (a sidecar door \
                 with main true, of kind entrance)"
            )
        );
    }
    let mut fixture = Fixture::new();
    fixture.sidecar["storeys"] = json!([]);
    fixture.write_sidecar();
    let error = read_inputs(&fixture.sidecar_path(), residential)
        .err()
        .unwrap();
    assert_eq!(
        error,
        format!("{NAME} lists no storeys: a residential building needs them for its flat size (R5)")
    );
    // A workplace sizes nothing from storeys.
    let inputs = read_inputs(&fixture.sidecar_path(), commercial).unwrap();
    let derived = derive(&inputs, &fixture.mods(), &fixture.root).unwrap();
    assert!(derived.document["params"]["flat_size_m2"].is_null());
    // R5: nor its workers, which its profile supplies (`TOOLS-38`).
    assert!(derived.document["params"]["worker_capacity"].is_null());
    assert_eq!(derived.document["params"]["economy_profile"], "grocery_basic");
    assert!(derived.summary.get("worker_capacity").is_none());
}

#[test]
fn the_stale_report_says_a_model_without_a_main_door_gives_no_entrance_to_compare() {
    let fixture = Fixture::new();
    let facts = fixture.inputs().facts;
    let files = published(&fixture, &facts);
    let walk = "[[-3.57, 3], [1.43, 3], [1.43, 10], [-3.57, 10]]";
    let manifest = hand_manifest([-1.14, 0.0, 1.58], walk);
    let model = facts_with(doorless).unwrap();
    let entrance = |lines: Vec<Line>| -> Vec<(bool, String)> {
        lines
            .into_iter()
            .filter(|l| l.check == "entrance")
            .map(|l| (l.stale, l.message))
            .collect()
    };
    let expected = [(
        false,
        "the model's sidecar marks no main door; entrance/main is not compared".to_owned(),
    )];
    assert_eq!(entrance(stale_report(&model, None, &manifest, &files)), expected);
    // Against the ledger the doors and storeys that went are facts lines, still compared.
    let lines = stale_report(&model, Some(&facts), &manifest, &files);
    for name in ["door 'front'", "storeys"] {
        let message = format!("{name} changed since the asset was drafted");
        assert!(lines.iter().any(|l| l.stale && l.message == message), "{lines:?}");
    }
    assert_eq!(entrance(lines), expected);
    // A ledger without a main door leaves the present door compared with the anchor only.
    let lines = stale_report(&facts, Some(&model), &manifest, &files);
    assert_eq!(entrance(lines), []);
}

#[test]
fn doors_are_listed_in_the_lot_frame_through_the_part() {
    let facts = Facts::from_value(Fixture::new().worked_example()).unwrap();
    // The drafted part: R2 on its 2 x 2 lot, no rotation.
    let mut part = crate::assets::MeshPart::single_lod0("p", "p");
    part.position = [0.0, 0.0, -3.16];
    let doors = super::report::doors_in_lot(&facts, &part);
    assert_eq!(doors.len(), 2);
    assert_eq!(
        doors[0],
        json!({"id": "front", "kind": "entrance", "main": true, "position": [-1.2, 0.7, 1.94],
               "facing": [0.0, 0.0, 1.0], "width_m": 0.9, "height_m": 2.1})
    );
    assert_eq!(doors[1]["position"], json!([1.5, 0.7, -8.26]));
    assert_eq!(doors[1]["kind"], "service");
    // A part turned a quarter turn (+90° about Y: local +Z faces lot +X) and moved: positions and
    // facings turn with it.
    part.rotation_degrees = [0.0, 90.0, 0.0];
    part.position = [2.0, 0.0, 1.0];
    let doors = super::report::doors_in_lot(&facts, &part);
    assert_eq!(doors[0]["position"], json!([7.1, 0.7, 2.2]));
    assert_eq!(doors[0]["facing"], json!([1.0, 0.0, 0.0]));
    assert_eq!(doors[1]["position"], json!([-3.1, 0.7, -0.5]));
    assert_eq!(doors[1]["facing"], json!([-1.0, 0.0, 0.0]));
}

#[test]
fn a_source_commit_is_a_hex_id_kept_as_given_and_recorded_in_the_ledger() {
    use super::sidecar::{read_ledger_entry, source_commit};
    assert_eq!(source_commit(None), Ok(None));
    for good in ["034dc4c", "034DC4C", "6e3973f9979a5b41e6289f64a0061325cd1f3621"] {
        assert_eq!(source_commit(Some(good.into())), Ok(Some(good.into())));
    }
    for bad in ["034dc4", "034dc4g", "main", "6e3973f9979a5b41e6289f64a0061325cd1f36210"] {
        let error = source_commit(Some(bad.into())).unwrap_err();
        assert!(error.contains("7 to 40 hexadecimal digits"), "{error}");
    }
    let fixture = Fixture::new();
    write_ledger(&fixture.pack(), ASSET, &fixture.sidecar, &fixture.role(), Some("034dc4c")).unwrap();
    let entry = read_ledger_entry(&fixture.pack(), ASSET).unwrap().unwrap();
    assert_eq!(entry.source_commit.as_deref(), Some("034dc4c"));
    // The sidecar still reads through the strict reader beside it.
    assert!(read_ledger(&fixture.pack(), ASSET).unwrap().is_some());
    // An entry written without one has no key at all.
    write_ledger(&fixture.pack(), ASSET, &fixture.sidecar, &fixture.role(), None).unwrap();
    let text = fs::read_to_string(super::sidecar::ledger_path(&fixture.pack(), ASSET)).unwrap();
    assert!(!text.contains("source_commit"), "{text}");
    // The stale report's line: only when the given commit differs from the recorded one.
    let line = super::report::source_commit("034dc4c", None, "6e39").unwrap();
    assert_eq!((line.check, line.field, line.stale), ("source", "source_commit", false));
    assert!(line.message.contains("the ledger records none"), "{}", line.message);
    assert!(super::report::source_commit("034dc4c", Some("034dc4c"), "6e39").is_none());
    assert!(super::report::source_commit("034dc4c", Some("b5660bb"), "6e39").is_some());
}

// Version 4 (docs/buildings.md "Doors"): the worked example with each door's floor and storey.
fn version_4(sidecar: &mut Value) {
    sidecar["version"] = json!(4);
    for door in sidecar["doors"].as_array_mut().unwrap() {
        door["floor_y_m"] = json!(0.70);
        door["storey"] = json!(0);
    }
}

#[test]
fn the_reader_takes_door_floors_and_storeys_in_version_4_only() {
    // Version 1 as before: neither key.
    let v1 = facts_with(|_| {}).unwrap();
    assert_eq!(v1.version, 1);
    assert!(v1.doors.iter().all(|d| d.floor_y_m.is_none() && d.storey.is_none()));
    let v4 = facts_with(version_4).unwrap();
    assert_eq!(v4.version, 4);
    assert_eq!((v4.doors[0].floor_y_m, v4.doors[0].storey), (Some(0.7), Some(Some(0))));
    // A balcony on its deck above the threshold, a loft hatch to no listed storey, a whole-number
    // floor at bare grade.
    let v4 = facts_with(|s| {
        version_4(s);
        let doors = s["doors"].as_array_mut().unwrap();
        doors.push(json!({"id": "balcony", "kind": "balcony", "position": [0.0, 3.8, -5.1],
                          "facing": [0, 0, -1], "width_m": 0.8, "height_m": 2.0,
                          "floor_y_m": 3.8625, "storey": 1, "main": false}));
        doors.push(json!({"id": "hatch", "kind": "store", "position": [-5.0, 6.2, 0.0],
                          "facing": [-1, 0, 0], "width_m": 0.6, "height_m": 0.8,
                          "floor_y_m": 6.2, "storey": null, "main": false}));
        doors[1]["floor_y_m"] = json!(0);
    })
    .unwrap();
    assert_eq!(v4.doors[1].floor_y_m, Some(0.0));
    assert_eq!(v4.doors[2].storey, Some(Some(1)));
    assert_eq!(v4.doors[3].storey, Some(None));
}

#[test]
fn bad_door_floors_and_unknown_versions_are_refused_by_name() {
    let refused = |edit: &dyn Fn(&mut Value), expected: &[&str]| {
        let error = facts_with(edit).unwrap_err();
        for part in expected {
            assert!(error.contains(part), "{part}: {error}");
        }
    };
    // Version 4 with one door key edited, or removed with `None`.
    let door = |index: usize, key: &'static str, value: Option<Value>, expected: &[&str]| {
        refused(
            &|s| {
                version_4(s);
                let door = s["doors"][index].as_object_mut().unwrap();
                match &value {
                    Some(value) => door.insert(key.into(), value.clone()),
                    None => door.remove(key),
                };
            },
            expected,
        );
    };
    door(0, "floor_y_m", None, &["door 'front'", "needs floor_y_m"]);
    door(1, "storey", None, &["door 'back'", "needs storey"]);
    door(0, "floor_y_m", Some(json!(-0.02)), &["door 'front'", "floor_y_m -0.02"]);
    door(0, "floor_y_m", Some(json!("0.7")), &["door 'front'", "not a number"]);
    door(0, "floor_y_m", Some(json!(null)), &["door 'front'", "not a number"]);
    door(1, "storey", Some(json!(2)), &["door 'back'", "storey 2", "2 storeys"]);
    door(1, "storey", Some(json!(-1)), &["door 'back'", "storey -1"]);
    door(1, "storey", Some(json!(1.0)), &["door 'back'", "storey 1.0"]);
    door(1, "storey", Some(json!("0")), &["door 'back'", "storey \"0\""]);
    door(1, "storey", Some(json!(true)), &["door 'back'", "storey true"]);
    refused(
        &|s| {
            version_4(s);
            s["storeys"] = json!([]);
        },
        &["door 'front'", "0 storeys"],
    );
    // Version 1 has neither key.
    refused(&|s| s["doors"][0]["floor_y_m"] = json!(0.7), &["door 'front'", "version 4 keys"]);
    refused(&|s| s["doors"][1]["storey"] = json!(null), &["door 'back'", "version 4 keys"]);
    // Other versions, vehicle versions without a kind included, are refused by number.
    for version in [json!(0), json!(2), json!(3), json!(5), json!(6), json!(8), json!("4"), json!(4.5)] {
        refused(
            &|s| {
                version_4(s);
                s["version"] = version.clone();
            },
            &["is not supported", "versions 1, 4 and 7"],
        );
    }
}

#[test]
fn a_version_4_sidecar_drafts_as_version_1_did_and_its_ledger_keeps_the_floors() {
    let mut fixture = Fixture::new();
    let v1 = derive(&fixture.inputs(), &fixture.mods(), &fixture.root).unwrap();
    version_4(&mut fixture.sidecar);
    fixture.write_sidecar();
    let inputs = fixture.inputs();
    let v4 = derive(&inputs, &fixture.mods(), &fixture.root).unwrap();
    // The asset document does not change: no asset field holds a door.
    assert_eq!(v4.document, v1.document);
    assert_eq!(v4.summary["doors"][0]["floor_y_m"], 0.7);
    assert_eq!(v4.summary["doors"][0]["storey"], 0);
    assert!(v1.summary["doors"][0].get("floor_y_m").is_none());
    // The ledger copies the sidecar as read, the floors with it, and reads back strictly.
    let path = write_ledger(&fixture.pack(), ASSET, &inputs.sidecar, &fixture.role(), None).unwrap();
    assert_eq!(read_ledger(&fixture.pack(), ASSET).unwrap(), Some(inputs.facts.clone()));
    let text = fs::read_to_string(path).unwrap();
    assert!(text.contains("\"floor_y_m\": 0.7") && text.contains("\"storey\": 0"), "{text}");
}

#[test]
fn version_4_door_floors_against_a_version_1_ledger_are_information_not_stale() {
    let fixture = Fixture::new();
    let v1 = fixture.inputs().facts;
    let v4 = facts_with(version_4).unwrap();
    let manifest = hand_manifest([-1.14, 0.0, 1.58], "[[-3.57, 3], [1.43, 3], [1.43, 10], [-3.57, 10]]");
    let files = published(&fixture, &v1);
    let stale = |lines: Vec<Line>| lines.into_iter().filter(|l| l.stale).collect::<Vec<_>>();
    let before = stale_report(&v1, Some(&v1), &manifest, &files);
    // The swap: the same model rebuilt to version 4, its ledger still version 1. The stale lines
    // are the same; one information line says why the floors are not compared.
    let swapped = stale_report(&v4, Some(&v1), &manifest, &files);
    assert_eq!(stale(swapped.clone()), stale(before.clone()));
    let notes: Vec<_> = swapped.iter().filter(|l| l.field == "ledger").collect();
    assert_eq!(notes.len(), 1, "{swapped:?}");
    assert!(!notes[0].stale && notes[0].message.contains("version 4, the ledger's copy version 1"));
    // The ledger rewritten from the version 4 sidecar: exactly the version 1 report.
    assert_eq!(stale_report(&v4, Some(&v4), &manifest, &files), before);
    // Between two version 4 sidecars a door's floor or storey is a fact like its position.
    let edits: [fn(&mut super::sidecar::Door); 2] =
        [|d| d.floor_y_m = Some(0.86), |d| d.storey = Some(None)];
    for edit in edits {
        let mut changed = v4.clone();
        edit(&mut changed.doors[0]);
        let lines = stale_report(&changed, Some(&v4), &manifest, &files);
        assert!(
            lines.iter().any(|l| l.stale && l.check == "facts" && l.message.contains("door 'front'")),
            "{lines:?}"
        );
    }
    // A door that moved is still found across the versions.
    let mut moved = v4.clone();
    moved.doors[1].position[0] += 0.1;
    let lines = stale_report(&moved, Some(&v1), &manifest, &files);
    assert!(lines.iter().any(|l| l.stale && l.message.contains("door 'back'")), "{lines:?}");
}

// The fixture as a version 7 sidecar: version 4 plus two balconies, one without a door.
fn version_7(sidecar: &mut Value) {
    version_4(sidecar);
    sidecar["version"] = json!(7);
    sidecar["balconies"] = json!([
        {"name": "s1_left", "centre": [-2.0, 5.8], "floor_y_m": 3.8, "width_m": 3.2,
         "depth_m": 1.5, "facing": [0, 1], "storey": 1, "door_x_m": -0.9, "glazed": true},
        {"name": "roof", "centre": [0.0, -5.8], "floor_y_m": 6.2, "width_m": 2.0,
         "depth_m": 1.2, "facing": [0, -1], "storey": null, "glazed": false}
    ]);
}

#[test]
fn the_reader_takes_balconies_in_version_7_only_and_refuses_bad_ones() {
    let facts = facts_with(version_7).unwrap();
    let balconies = facts.balconies.as_ref().unwrap();
    assert_eq!((balconies[0].storey, balconies[0].door_x_m), (Some(1), Some(-0.9)));
    assert_eq!((balconies[1].storey, balconies[1].door_x_m), (None, None));
    assert_eq!(facts.doors[0].floor_y_m, Some(0.7), "version 7 keeps version 4's door keys");
    assert_eq!(facts_with(version_4).unwrap().balconies, None);

    let refused = |edit: &dyn Fn(&mut Value), expected: &str| {
        let error = facts_with(|s| {
            version_7(s);
            edit(s);
        })
        .unwrap_err();
        assert!(error.contains(expected), "{expected}: {error}");
    };
    refused(&|s| s["version"] = json!(4), "not allowed in another building version");
    refused(&|s| drop(s.as_object_mut().unwrap().remove("balconies")), "required in version 7");
    refused(&|s| drop(s["doors"][0].as_object_mut().unwrap().remove("storey")), "in version 7");
    let edited = |key: &'static str, value: Option<Value>, expected: &str| {
        refused(
            &|s| {
                let balcony = s["balconies"][0].as_object_mut().unwrap();
                match &value {
                    Some(value) => balcony.insert(key.into(), value.clone()),
                    None => balcony.remove(key),
                };
            },
            expected,
        );
    };
    edited("name", Some(json!("roof")), "empty or repeated");
    edited("facing", Some(json!([1, 1])), "unit facing");
    edited("floor_y_m", Some(json!(-0.1)), "0 or more");
    edited("depth_m", Some(json!(0)), "positive size");
    edited("storey", Some(json!(2)), "2 storeys");
    edited("storey", None, "missing field `storey`");
    edited("door_x_m", Some(json!(1.7)), "outside the balcony's width");
    edited("rail", Some(json!(true)), "unknown field");
}

#[test]
fn balconies_are_kept_in_the_ledger_and_compared_only_when_both_list_them() {
    let mut fixture = Fixture::new();
    version_4(&mut fixture.sidecar);
    fixture.write_sidecar();
    let v4 = fixture.inputs().facts;
    let before = derive(&fixture.inputs(), &fixture.mods(), &fixture.root).unwrap();
    version_7(&mut fixture.sidecar);
    fixture.write_sidecar();
    let inputs = fixture.inputs();
    let after = derive(&inputs, &fixture.mods(), &fixture.root).unwrap();
    assert_eq!(after.document, before.document, "no asset field holds a balcony");
    write_ledger(&fixture.pack(), ASSET, &inputs.sidecar, &fixture.role(), None).unwrap();
    assert_eq!(read_ledger(&fixture.pack(), ASSET).unwrap(), Some(inputs.facts.clone()));

    let manifest = hand_manifest([-1.14, 0.0, 1.58], "[[-3.57, 3], [1.43, 3], [1.43, 10], [-3.57, 10]]");
    let files = published(&fixture, &v4);
    let changed = |new: &super::sidecar::Facts, old: &super::sidecar::Facts| {
        stale_report(new, Some(old), &manifest, &files)
            .iter()
            .any(|l| l.stale && l.message.starts_with("balconies changed"))
    };
    let mut moved = inputs.facts.clone();
    moved.balconies.as_mut().unwrap()[0].centre[0] += 0.1;
    assert!(changed(&moved, &inputs.facts));
    assert!(!changed(&inputs.facts, &inputs.facts));
    assert!(!changed(&inputs.facts, &v4), "new facts, not a change to the asset");
}

#[test]
fn version_4_doors_list_their_floor_through_the_part() {
    let facts = facts_with(|s| {
        version_4(s);
        s["doors"][1]["floor_y_m"] = json!(0.02);
        s["doors"][1]["storey"] = json!(null);
    })
    .unwrap();
    let mut part = crate::assets::MeshPart::single_lod0("p", "p");
    part.position = [0.0, 0.5, -3.16];
    let doors = super::report::doors_in_lot(&facts, &part);
    assert_eq!(
        doors[0],
        json!({"id": "front", "kind": "entrance", "main": true, "position": [-1.2, 1.2, 1.94],
               "facing": [0.0, 0.0, 1.0], "width_m": 0.9, "height_m": 2.1,
               "floor_y_m": 1.2, "storey": 0})
    );
    assert_eq!(doors[1]["floor_y_m"], 0.52);
    assert_eq!(doors[1]["storey"], Value::Null);
}

// `BUILD-06`: a part's footprint is compared with the model's ring, up to the start point and
// 1 mm; a part without one says nothing.
#[test]
fn a_parts_footprint_unlike_the_models_marks_the_asset_stale() {
    let fixture = Fixture::new();
    let facts = fixture.inputs().facts;
    let files = published(&fixture, &facts);
    let stale = |footprint: Vec<Vec<[f32; 2]>>| {
        let mut manifest = hand_manifest([-1.14, 0.0, 1.58], "[[0, 0], [1, 0], [1, 1]]");
        manifest.mesh_parts[0].footprint = footprint;
        stale_report(&facts, None, &manifest, &files)
            .iter()
            .any(|l| l.message.starts_with("the footprint of part"))
    };
    assert!(!stale(Vec::new()));
    let mut ring = facts.part_footprint();
    ring[0].rotate_left(3);
    ring[0][1][0] += 0.0004;
    assert!(!stale(ring.clone()));
    ring[0][1][0] += 0.002;
    assert!(stale(ring));
}
