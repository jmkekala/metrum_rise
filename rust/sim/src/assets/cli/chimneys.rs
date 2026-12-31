// SPDX-License-Identifier: GPL-3.0-or-later

//! `chimneys` (`CIV-07`): the chimneys the models' facts state, brought into the assets that show
//! those models, for one asset or every building of a pack; with `--write` the export written.
//! A part is matched to a model by the SHA-256 of its `LOD0` file alone, which proves that the
//! facts describe the mesh the pack holds. O(sidecars) once, then O(parts) lookups, each model
//! file hashed once an asset.

use super::document::Asset;
use crate::assets::authoring::model_draft::sidecar::Facts;
use crate::simulation::economy::definitions::{RuntimeEconomyCatalog, load_runtime_economy_catalog};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const KINDS: [&str; 3] = ["factory", "house", "vent"];

// What one sidecar says of its model.
struct Model {
    // Under the models repository, from the sidecar.
    path: String,
    // As the part's own list; `None` in a version that says nothing of chimneys.
    chimneys: Option<Vec<Value>>,
}

/// Every sidecar under the models folder, by the hash and by the name of its `LOD0` file, and
/// the economy catalog that tells which works smoke.
pub(super) struct Models {
    by_hash: BTreeMap<String, Model>,
    names: BTreeMap<String, String>,
    catalog: Arc<RuntimeEconomyCatalog>,
}

impl Models {
    /// Reads every `*.model.json` under `folder`. Refused when there is none, when one cannot be
    /// read, or when two state other chimneys for the same `LOD0` file. O(the folder's walk).
    pub(super) fn read(folder: &Path) -> Result<Self, String> {
        let mut files = Vec::new();
        sidecar_files(folder, &mut files)?;
        if files.is_empty() {
            return Err(format!("{}: no <model>.model.json under it", folder.display()));
        }
        files.sort();
        let (mut by_hash, mut names) = (BTreeMap::<String, Model>::new(), BTreeMap::new());
        for file in files {
            let at = |e: String| format!("{}: {e}", file.display());
            let text = std::fs::read_to_string(&file).map_err(|e| at(e.to_string()))?;
            let value: Value = serde_json::from_str(&text).map_err(|e| at(e.to_string()))?;
            let lod0 = &value["lods"][0];
            let (Some(name), Some(hash)) = (lod0["file"].as_str(), lod0["sha256"].as_str()) else {
                return Err(at("it lists no LOD0 file with its hash".into()));
            };
            let (name, hash) = (name.to_owned(), hash.to_owned());
            let path = value["path"].as_str().unwrap_or_default().to_owned();
            // Vehicles, props and plants have readers of their own and state no chimneys.
            let chimneys = if value.get("chimneys").is_some() {
                Some(Facts::from_value(value).map_err(at)?.part_chimneys())
            } else {
                None
            };
            if let Some(other) = by_hash.get(&hash)
                && other.chimneys != chimneys
            {
                return Err(at(format!("{} states other chimneys for the same {name}", other.path)));
            }
            names.insert(name, path.clone());
            by_hash.insert(hash, Model { path, chimneys });
        }
        Ok(Self { by_hash, names, catalog: load_runtime_economy_catalog()? })
    }
}

// Every `*.model.json` under `folder`, hidden folders and links left out.
fn sidecar_files(folder: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let at = |e: std::io::Error| format!("{}: {e}", folder.display());
    for entry in std::fs::read_dir(folder).map_err(at)? {
        let entry = entry.map_err(at)?;
        let (kind, name) = (entry.file_type().map_err(at)?, entry.file_name());
        let name = name.to_string_lossy();
        if kind.is_dir() && !name.starts_with('.') {
            sidecar_files(&entry.path(), out)?;
        } else if kind.is_file() && name.ends_with(".model.json") {
            out.push(entry.path());
        }
    }
    Ok(())
}

// A part whose list was left as it stands, and why.
struct Left {
    part: String,
    file: String,
    why: String,
}

/// One building's chimneys as found.
pub(super) struct Found {
    id: String,
    // The chimneys of its parts after the command, by [`KINDS`].
    kinds: [usize; 3],
    matched: usize,
    // Matched parts whose model's facts say nothing of chimneys (props among them).
    unstated: usize,
    left: Vec<Left>,
    profile: String,
    smokes: bool,
    home: bool,
    changes: bool,
    // The lines the export changes, those of the chimneys left out.
    other_lines: usize,
    written: bool,
}

/// Sets the chimneys of each part of `asset` to its model's and, with `write`, writes the export
/// where they are not those in the file. An export that would change another line is not written.
/// Yard props are no part of the building and are left out.
pub(super) fn of_asset(asset: &mut Asset, models: &Models, write: bool) -> Result<Found, String> {
    let dir = asset.dir.clone();
    let mut hashes = BTreeMap::<String, String>::new();
    let (mut matched, mut unstated, mut left) = (0, 0, Vec::new());
    let mut kinds = [0; 3];
    for part in asset.params_mut()["mesh_parts"].as_array_mut().into_iter().flatten() {
        if part["yard"] == true {
            continue;
        }
        let file = part["lods"][0]["file"].as_str().unwrap_or_default().to_owned();
        if !hashes.contains_key(&file) {
            let hash = crate::assets::archive::sha256(&dir.join(&file)).map_err(|e| format!("{file}: {e}"))?;
            hashes.insert(file.clone(), hash);
        }
        match models.by_hash.get(&hashes[&file]) {
            Some(Model { chimneys: Some(chimneys), .. }) => {
                matched += 1;
                part["chimneys"] = json!(chimneys);
            }
            Some(_) => {
                matched += 1;
                unstated += 1;
            }
            None => {
                let base = Path::new(&file).file_name().unwrap_or_default().to_string_lossy();
                let why = match models.names.get(base.as_ref()) {
                    Some(path) => format!("its hash is not that of {path}'s export"),
                    None => "no model's facts list its hash".to_owned(),
                };
                left.push(Left { part: part["name"].as_str().unwrap_or_default().to_owned(), file, why });
            }
        }
        for chimney in part["chimneys"].as_array().into_iter().flatten() {
            for (count, kind) in kinds.iter_mut().zip(KINDS) {
                *count += usize::from(chimney["kind"] == kind);
            }
        }
    }
    let text = asset.export_text()?;
    let ((old, before), (new, after)) = (split(&asset.text), split(&text));
    let same = before.iter().zip(&after).filter(|(a, b)| a == b).count();
    let (changes, other_lines) = (old != new, before.len().max(after.len()) - same);
    let written = write && changes && other_lines == 0;
    if written {
        asset.write()?;
    }
    let of = |key: &str| asset.params()[key].as_str().unwrap_or_default().to_owned();
    let profile = of("economy_profile");
    Ok(Found {
        id: of("asset_id"),
        kinds,
        matched,
        unstated,
        left,
        smokes: models.catalog.profile_for_id(&profile).is_some_and(|p| p.smoke.is_some()),
        home: of("zone_type") == "residential",
        profile,
        changes,
        other_lines,
        written,
    })
}

// The lines of the chimneys' tables, each with the blank line before it, and all the others.
fn split(text: &str) -> (Vec<&str>, Vec<&str>) {
    let (mut chimneys, mut others) = (Vec::new(), Vec::new());
    let mut inside = false;
    for line in text.lines() {
        if line == "[[mesh_parts.chimneys]]" {
            inside = true;
            if others.last() == Some(&"") {
                chimneys.extend(others.pop());
            }
        } else if line.is_empty() || line.starts_with('[') {
            inside = false;
        }
        if inside { &mut chimneys } else { &mut others }.push(line);
    }
    (chimneys, others)
}

/// [`of_asset`] for every building of the pack folder `pack`, in folder order. Exit status 1 when
/// one of them could not be read or exported, or was refused.
pub(super) fn of_pack(pack: &Path, models: &Models, write: bool, as_json: bool) -> Result<(String, i32), String> {
    let mut found = Vec::new();
    let mut failed = String::new();
    for folder in super::door_steps::building_folders(pack)? {
        match Asset::open(&folder).and_then(|mut asset| of_asset(&mut asset, models, write)) {
            Ok(asset) => found.push(asset),
            Err(error) => failed.push_str(&format!("{}: {error}\n", folder.display())),
        }
    }
    eprint!("{failed}");
    let (text, status) = answer(&found, write, as_json)?;
    Ok((text, status.max(i32::from(!failed.is_empty()))))
}

/// The answer and its exit status, 1 when a wanted write was refused: a line a building with
/// chimneys or parts left, then the counts and the two lists of works; or the same as JSON.
pub(super) fn answer(found: &[Found], write: bool, as_json: bool) -> Result<(String, i32), String> {
    let refused = |f: &Found| write && f.changes && f.other_lines > 0;
    let status = i32::from(found.iter().any(refused));
    let by_kind: Vec<(usize, usize)> = (0..KINDS.len())
        .map(|k| {
            let counts = found.iter().map(|f| f.kinds[k]).filter(|n| *n > 0);
            (counts.clone().count(), counts.sum())
        })
        .collect();
    let works = |wanted: &dyn Fn(&Found) -> bool| -> Vec<&Found> {
        found.iter().filter(|f| !f.home && wanted(f)).collect()
    };
    let stackless = works(&|f| f.smokes && f.kinds[0] == 0);
    // A vent never smokes, so a works with vents alone is not listed.
    let smokeless = works(&|f| !f.smokes && f.kinds[0] + f.kinds[1] > 0);
    let sum = |of: &dyn Fn(&Found) -> usize| found.iter().map(of).sum::<usize>();
    let (matched, unstated, left) = (sum(&|f| f.matched), sum(&|f| f.unstated), sum(&|f| f.left.len()));
    let counts = |f: &Found| -> Value { KINDS.iter().zip(f.kinds).map(|(k, n)| (*k, n)).collect() };
    if as_json {
        let rows: Vec<Value> = (found.iter())
            .map(|f| {
                let left: Vec<Value> = (f.left.iter())
                    .map(|l| json!({"part": l.part, "file": l.file, "why": l.why}))
                    .collect();
                json!({"asset_id": f.id, "chimneys": counts(f), "matched": f.matched,
                       "facts_without_chimneys": f.unstated, "unmatched": left, "changes": f.changes,
                       "other_lines": f.other_lines, "written": f.written})
            })
            .collect();
        let kinds: serde_json::Map<String, Value> = (KINDS.iter().zip(&by_kind))
            .map(|(k, (buildings, chimneys))| ((*k).to_owned(), json!({"buildings": buildings, "chimneys": chimneys})))
            .collect();
        let list = |works: &[&Found]| -> Vec<Value> {
            works.iter().map(|f| json!({"asset_id": f.id, "economy_profile": f.profile, "chimneys": counts(f)})).collect()
        };
        let report = json!({"assets": rows, "kinds": kinds, "matched": matched,
            "facts_without_chimneys": unstated, "unmatched": left,
            "smoke_without_factory_chimney": list(&stackless), "chimney_without_smoke": list(&smokeless)});
        let text = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
        return Ok((text + "\n", status));
    }
    let said = |f: &Found| -> String {
        let kinds: Vec<String> = (KINDS.iter().zip(f.kinds))
            .filter(|(_, n)| *n > 0)
            .map(|(k, n)| format!("{n} {k}"))
            .collect();
        if kinds.is_empty() { "no chimney".to_owned() } else { kinds.join(", ") }
    };
    let mut out = String::new();
    for f in found {
        if f.kinds != [0; 3] || f.changes || f.other_lines > 0 || found.len() == 1 {
            out.push_str(&format!("{}: {}", f.id, said(f)));
            if f.other_lines > 0 {
                out.push_str(&format!("; the export changes {} other lines", f.other_lines));
            }
            out.push_str(match (f.written, refused(f), f.changes) {
                (true, ..) => "; written\n",
                (_, true, _) => "; not written for them\n",
                (_, _, true) => "; differs from the file\n",
                _ => "\n",
            });
        }
        for l in &f.left {
            out.push_str(&format!("{}: part '{}' ({}) left as it is: {}\n", f.id, l.part, l.file, l.why));
        }
    }
    for (kind, (buildings, chimneys)) in KINDS.iter().zip(by_kind) {
        out.push_str(&format!("{kind}: {chimneys} chimneys on {buildings} buildings\n"));
    }
    out.push_str(&format!(
        "parts: {matched} matched by hash ({unstated} of them a model whose facts say nothing of chimneys), {left} without a match\n"
    ));
    for (title, works) in [
        ("works whose profile smokes, without a factory chimney", stackless),
        ("works with a factory or house chimney, whose profile does not smoke", smokeless),
    ] {
        out.push_str(&format!("{title}: {}\n", works.len()));
        for f in works {
            out.push_str(&format!("  {} ({}): {}\n", f.id, f.profile, said(f)));
        }
    }
    Ok((out, status))
}

#[cfg(test)]
mod tests {
    use super::super::execute;
    use super::super::fixtures::{Fixture, MANIFEST, STEPPED, boxes_glb};
    use super::*;

    // The facts of a model whose LOD0 is `lod0`, as `models/<path>/export/<name>.model.json`.
    fn model(root: &Path, path: &str, lod0: &[u8], chimneys: Value) {
        let name = path.rsplit('/').next().unwrap();
        let export = root.join("models").join(path).join("export");
        std::fs::create_dir_all(&export).unwrap();
        let file = export.join("lod0.glb");
        std::fs::write(&file, lod0).unwrap();
        let hash = crate::assets::archive::sha256(&file).unwrap();
        std::fs::remove_file(file).unwrap();
        let map = json!({"file": "map.png", "sha256": hash});
        let facts = json!({
            "schema": "metrum-model-facts", "version": 8, "name": name, "path": path,
            "source": {"commit": "9c93f65ae0f3e78d40c9c86f3b65cc290965c35a", "dirty": false, "blender": "5.2.0"},
            "license": "CC-BY-4.0", "bounds": {"min": [-10.0, 0.0, -5.0], "max": [10.0, 9.0, 5.0]},
            "footprint": [[-10.0, -5.0], [10.0, -5.0], [10.0, 5.0], [-10.0, 5.0]],
            "storeys": [], "dwellings": 0, "doors": [],
            "lods": [{"file": format!("{name}.glb"), "triangles": 12, "sha256": hash}],
            "textures": {"orm": map, "normal": map},
            "variants": [{"id": "red", "albedo": "red.png", "sha256": hash}], "default_variant": "red",
            "preview": map, "hero": false, "chimneys": chimneys,
        });
        std::fs::write(export.join(format!("{name}.model.json")), facts.to_string()).unwrap();
    }

    fn part(name: &str, file: &str, yaw: u32, chimney: &str) -> String {
        format!(
            "[[mesh_parts]]\nname = \"{name}\"\nposition = [5, 0, -5]\nrotation_degrees = [0, {yaw}, 0]\n\
             scale = 1\npivot_offset = [0, 0, 0]\n\n[[mesh_parts.lods]]\nfile = \"{file}\"\n\
             distance_min_m = 0\n\n{chimney}"
        )
    }

    // A block, the same model turned, a part of a model's name with another hash, and one no
    // model knows: the first two get the model's chimneys as it states them, the others keep
    // what they have; nothing else changes and a second run writes nothing.
    #[test]
    fn parts_get_the_chimneys_of_the_model_with_their_hash_and_no_other() {
        let fixture = Fixture::new("chimneys");
        let write = |file: &str, height: f32| {
            let glb = boxes_glb(&[[-10.0, 0.0, -5.0, 10.0, height, 5.0]]);
            std::fs::write(fixture.dir().join(file), &glb).unwrap();
            glb
        };
        let block = write("block.glb", 9.0);
        write("shed.glb", 8.0);
        write("bin.glb", 7.0);
        let flue = json!([
            {"name": "flue", "kind": "factory", "top": [3.25, 8.9625, -4.1], "width_m": 0.26},
            {"name": "fan", "kind": "vent", "top": [-1.0, 7.0, 0.5], "width_m": 0.4},
        ]);
        model(&fixture.root, "buildings/block", &block, flue);
        let ridge = json!([{"name": "ridge", "kind": "house", "top": [0.0, 4.0, 0.0], "width_m": 0.3}]);
        model(&fixture.root, "buildings/shed", b"another build", ridge);
        let kept = "[[mesh_parts.chimneys]]\nname = \"old\"\nkind = \"house\"\ntop = [1, 2, 3]\nwidth_m = 0.5\n\n";
        let parts = part("turned", "block.glb", 180, "")
            + &part("shed", "shed.glb", 0, kept)
            + &part("bin", "bin.glb", 0, "");
        let before = MANIFEST.replacen("[[anchors]]", &(parts + "[[anchors]]"), 1);
        std::fs::write(fixture.dir().join("asset.toml"), &before).unwrap();
        assert_eq!(fixture.run(&["round-trip"]).unwrap().1, 0);
        let models = fixture.root.join("models").to_string_lossy().into_owned();
        let run = |more: &[&str]| fixture.run(&[&["chimneys", "--models", &models], more].concat()).unwrap();

        let (said, status) = run(&[]);
        assert_eq!((status, fixture.manifest()), (0, before.clone()), "asked, not written");
        assert!(said.contains("2 factory, 1 house, 2 vent; differs from the file"), "{said}");
        assert!(said.contains("part 'shed' (shed.glb) left as it is: its hash is not that of buildings/shed's"), "{said}");
        assert!(said.contains("part 'bin' (bin.glb) left as it is: no model's facts list its hash"), "{said}");
        assert_eq!(run(&["--write", "--dry-run"]).0, said);
        assert_eq!(fixture.manifest(), before);

        assert!(run(&["--write"]).0.contains("; written"));
        let own = "\n[[mesh_parts.chimneys]]\nname = \"flue\"\nkind = \"factory\"\ntop = [3.25, 8.9625, -4.1]\nwidth_m = 0.26\n\
                   \n[[mesh_parts.chimneys]]\nname = \"fan\"\nkind = \"vent\"\ntop = [-1, 7, 0.5]\nwidth_m = 0.4\n";
        let lod = "file = \"block.glb\"\ndistance_min_m = 0\n";
        assert_eq!(fixture.manifest(), before.replace(lod, &format!("{lod}{own}")));
        let (said, _) = run(&["--write", "--json"]);
        let report: Value = serde_json::from_str(&said).unwrap();
        let row = &report["assets"][0];
        assert_eq!(json!([row["changes"], row["written"], row["other_lines"], row["matched"]]), json!([false, false, 0, 2]), "{said}");
        // A model rebuilt without its chimneys takes them from the parts again.
        model(&fixture.root, "buildings/block", &block, json!([]));
        run(&["--write"]);
        assert_eq!(fixture.manifest(), before);
        // Two models with one mesh and other chimneys: no telling which.
        model(&fixture.root, "buildings/block_b", &block, json!([{"name": "a", "kind": "vent", "top": [0.0, 1.0, 0.0], "width_m": 0.3}]));
        assert!(fixture.run(&["chimneys", "--models", &models]).err().unwrap().contains("states other chimneys for the same"));
    }

    // An export that would change another line is refused, and the pack's report closes with the
    // works that smoke without a stack and those with a chimney and no smoke.
    #[test]
    fn a_packs_report_lists_the_works_and_an_export_with_other_lines_is_refused() {
        let fixture = Fixture::new("chimney-works");
        let pack = fixture.root.join("pack").to_string_lossy().into_owned();
        let models = fixture.root.join("models").to_string_lossy().into_owned();
        let block = boxes_glb(&STEPPED[..1]);
        std::fs::write(fixture.dir().join("block.glb"), &block).unwrap();
        for (id, profile) in [("sawmill", "sawmill_basic"), ("store", "electronics_plant_basic")] {
            let id = format!("building.industrial.{id}");
            fixture.run(&["copy-asset", &id]).unwrap();
            let file = fixture.dir().with_file_name(&id).join("asset.toml");
            let text = std::fs::read_to_string(&file).unwrap();
            let text = text
                .replace("zone_type = \"residential\"", "zone_type = \"industrial\"")
                .replace("household_capacity = 4\n", &format!("economy_profile = \"{profile}\"\n"));
            std::fs::write(&file, text).unwrap();
        }
        model(&fixture.root, "buildings/block", &block, json!([{"name": "a", "kind": "house", "top": [0.0, 5.0, 0.0], "width_m": 0.3}]));
        let run = |more: &[&str]| {
            let args = [&["chimneys", &pack, "--models", &models], more].concat();
            execute(&args.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>()).unwrap()
        };
        // A line the export would leave out.
        std::fs::write(fixture.dir().join("asset.toml"), format!("# by hand\n{MANIFEST}")).unwrap();
        let (said, status) = run(&["--write", "--json"]);
        let report: Value = serde_json::from_str(&said).unwrap();
        assert_eq!(status, 1, "{said}");
        let written = |row: &Value| row["written"].as_bool().unwrap();
        let rows = report["assets"].as_array().unwrap();
        assert_eq!(rows.iter().map(written).collect::<Vec<_>>(), [true, true, false], "{said}");
        assert!(rows[2]["other_lines"].as_u64().unwrap() > 0 && !fixture.manifest().contains("chimneys"));
        assert_eq!(report["kinds"]["house"], json!({"buildings": 3, "chimneys": 3}));
        let ids = |key: &str| report[key].as_array().unwrap().iter().map(|w| w["asset_id"].clone()).collect::<Vec<_>>();
        assert_eq!(ids("smoke_without_factory_chimney"), ["building.industrial.sawmill"]);
        assert_eq!(ids("chimney_without_smoke"), ["building.industrial.store"]);
        assert!(run(&[]).0.contains("house: 3 chimneys on 3 buildings\n"));
    }
}
