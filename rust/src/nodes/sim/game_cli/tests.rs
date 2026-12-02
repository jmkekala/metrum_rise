// SPDX-License-Identifier: GPL-3.0-or-later

//! The game tool's parsing, scene, query, views and product paths on small street scenes of the
//! embedded hillside kinds.

use super::packs::{is_under, load_packs};
use super::place::{grades, summarise};
use super::scene::{SceneSpec, build};
use super::*;
use serde_json::json;
use std::path::{Path, PathBuf};

fn args(words: &[&str]) -> Args {
    Args::parse(&words.iter().map(|w| w.to_string()).collect::<Vec<_>>()).unwrap()
}

// A scratch folder for one test under the build's target folder.
fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/metrum-game-tests").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

const SPEC: &str = r#"{"v": 1, "world": {"climb": 0.04},
    "streets": [{"points": [[-120, 0], [120, 0]]}],
    "packs": ["test"],
    "lots": [{"asset": "building.residential.house_1", "side": 1, "along": -40},
             {"row": ["kuopio:building.commercial.kiosk_1", "building.commercial.kiosk_1"], "side": -1, "along": 20, "gap": 2},
             {"asset": "building.agricultural.grain_farm_1", "side": 1, "along": 60}]}"#;

#[test]
fn grade_ranges_and_lists_parse() {
    let range = grades("0:0.26:0.01").unwrap();
    assert_eq!(range.len(), 27);
    assert_eq!(range[11].to_bits(), (11.0f32 * 0.01).to_bits(), "the cap matrix's grades");
    assert_eq!(grades("0,0.1").unwrap(), vec![0.0, 0.1]);
    assert!(grades("0.2:0.1:0.01").is_err());
    assert!(grades("steep").is_err());
}

#[test]
fn specs_are_checked() {
    assert!(SceneSpec::parse(SPEC).is_ok());
    assert!(SceneSpec::parse(r#"{"v": 2}"#).is_err());
    assert!(SceneSpec::parse(r#"{"v": 1, "lots": [{"side": 1}]}"#).is_err());
    assert!(SceneSpec::parse(r#"{"v": 1, "lots": [{"asset": "a", "side": 2}]}"#).is_err());
    assert!(SceneSpec::parse(r#"{"v": 1, "colour": "red"}"#).is_err());
}

#[test]
fn the_guard_compares_canonical_folders() {
    let root = scratch("guard");
    std::fs::create_dir_all(root.join("profile/mods")).unwrap();
    assert!(is_under(&root.join("profile/mods/kuopio"), &root.join("profile")));
    assert!(is_under(&root.join("other/../profile/x"), &root.join("profile")));
    assert!(!is_under(&root.join("copy/mods"), &root.join("profile")));
}

#[test]
fn a_sweep_summary_names_the_steepest_street_and_the_first_refusal() {
    let rows = [
        json!({"climb": 0.0, "across": 0.0, "side": 1.0, "verdict": "built"}),
        json!({"climb": 0.0, "across": 0.1, "side": 1.0, "verdict": "built"}),
        json!({"climb": 0.04, "across": 0.0, "side": 1.0, "verdict": "built"}),
        json!({"climb": 0.04, "across": 0.1, "side": 1.0, "verdict": "refused", "reason": "R"}),
        json!({"climb": 0.08, "across": 0.0, "side": 1.0, "verdict": "built"}),
    ];
    let summary = summarise("a", &rows);
    assert_eq!(summary["steepest_built"], json!(0.0));
    assert_eq!(summary["first_refusal"]["reason"], "R");
    assert_eq!(summary["built"], 4);
}

// The scene builds on the real placement path, saves the same bytes on any worker count, and
// its save answers the queries and views with what the scene placed.
#[test]
fn a_street_scene_saves_the_same_bytes_and_answers_its_queries() {
    let dir = scratch("scene");
    let spec = SceneSpec::parse(SPEC).unwrap();
    let (entries, warnings) = load_packs(&spec.packs, &dir).unwrap();
    assert!(warnings.is_empty());
    let run = |threads: usize, name: &str| {
        let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap();
        pool.install(|| {
            let mut built = build(&spec, &dir, &entries).unwrap();
            let sha = scene::save(&mut built.core, &dir.join(name)).unwrap();
            (built.lots, sha)
        })
    };
    let (lots, one) = run(1, "one.sqlite");
    let (lots_eight, eight) = run(8, "eight.sqlite");
    assert_eq!(one, eight, "the same spec saves the same bytes on 1 and 8 workers");
    assert_eq!(lots, lots_eight);
    let verdicts: Vec<&str> = lots.iter().map(|l| l["verdict"].as_str().unwrap()).collect();
    // The farm fits only flat streets (`TERRAIN-82`).
    assert_eq!(verdicts, ["built", "built", "built", "refused"]);
    assert!(lots[2]["along"].as_f64().unwrap() > lots[1]["along"].as_f64().unwrap());

    let mut core = query::load_save(&dir.join("one.sqlite"), &entries).unwrap();
    let (rows, summary) = query::run(&mut core, "buildings", false, None).unwrap();
    assert_eq!(summary["buildings"], 3);
    for (row, lot) in rows.iter().zip(&lots) {
        assert_eq!(row["asset"], lot["asset"]);
        assert_eq!(row["pad"], lot["pad"], "the save keeps the scene's pads");
    }
    let (_, summary) = query::run(&mut core, "summary", false, None).unwrap();
    assert_eq!(summary["buildings"], 3);
    let (tiles, summary) = query::run(&mut core, "tiles", false, None).unwrap();
    assert!(!tiles.is_empty());
    let (again, _) = query::run(&mut core, "tiles", false, None).unwrap();
    assert_eq!(tiles, again);
    assert_eq!(summary["tiles"], tiles.len());
    // The same tiles at the coarser levels the walled pad sides are drawn at (`TERRAIN-84`).
    for kind in ["tiles_gl1", "tiles_gl2"] {
        let (coarse, _) = query::run(&mut core, kind, false, None).unwrap();
        assert_eq!(coarse.len(), tiles.len(), "{kind}");
        assert_ne!(coarse[0]["sha256"], tiles[0]["sha256"], "{kind}: another level");
    }
    let (ways, _) = query::run(&mut core, "ways", false, None).unwrap();
    assert_eq!(ways.len(), 3);
    // Each building place's yard way, by building and anchor, its length as priced.
    let (yards, summary) = query::run(&mut core, "yards", false, None).unwrap();
    assert_eq!(summary["places"], yards.len());
    assert!(summary["walked"].as_u64() > Some(0), "{summary}");
    for row in yards.iter().filter(|r| r["points"].as_u64() > Some(1)) {
        let way: Vec<[f32; 2]> = serde_json::from_value(row["way"].clone()).unwrap();
        let walked: f32 = way.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum();
        assert!((row["metres"].as_f64().unwrap() as f32 - walked).abs() < 1e-3, "{row}");
    }
    assert!(matches!(query::run(&mut core, "agents", false, None), Err(Failure { status: 3, .. })));

    query::apply_ops(&mut core, &["free_lots".into()]).unwrap();
    let (lots_free, summary) = query::run(&mut core, "lots", true, None).unwrap();
    assert!(summary["free_lots"].as_u64() >= Some(3), "{summary}");
    assert!(lots_free.iter().all(|r| r["support_bits"].is_u64()));
}

#[test]
fn the_scene_command_writes_its_files_and_views_read_them() {
    let dir = scratch("command");
    let spec = dir.join("street.json");
    std::fs::write(&spec, SPEC).unwrap();
    let out = dir.join("out");
    let (text, status) = execute(&args(&["scene", spec.to_str().unwrap(), "--out", out.to_str().unwrap()])).unwrap();
    assert_eq!(status, 0, "{text}");
    assert!(text.contains("verdict=refused"), "{text}");
    let side: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(out.join("street.side.json")).unwrap()).unwrap();
    assert_eq!(side["packs"], json!(["test"]));
    let save = out.join("street.sqlite");
    let (text, status) = execute(&args(&["views", save.to_str().unwrap(), "--preset", "street,oblique,overview,point:0:0@20", "--json"])).unwrap();
    assert_eq!(status, 0);
    let views: serde_json::Value = serde_json::from_str(&text).unwrap();
    // The scene's four lots' street and oblique views (the refused farm's too), two overviews
    // and the point.
    assert_eq!(views["rows"].as_array().unwrap().len(), 4 * 2 + 2 + 1, "{views}");
    // A lot-local view per built lot (`local:`), named after its lot, with the lot's frame: 10 m
    // along `right`, 5 m along `facing` from the lot's centre.
    let (text, _) = execute(&args(&["views", save.to_str().unwrap(), "--preset", "local:yard:10:5:2:0:0:0.5",
        "--where", "verdict=built", "--json"])).unwrap();
    let local: serde_json::Value = serde_json::from_str(&text).unwrap();
    let scene: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(out.join("street.scene.json")).unwrap()).unwrap();
    let rows = local["rows"].as_array().unwrap();
    assert_eq!(rows.len(), scene["lots"].as_array().unwrap().iter().filter(|l| l["verdict"] == "built").count());
    for row in rows {
        let lot = &scene["lots"][row["lot"].as_u64().unwrap() as usize];
        assert_eq!(row["kind"], "yard");
        assert!(row["name"].as_str().unwrap().ends_with("_yard"), "{row}");
        let (c, r, f) = (&lot["centre"], &lot["right"], &lot["facing"]);
        let x = c[0].as_f64().unwrap() + 10.0 * r[0].as_f64().unwrap() + 5.0 * f[0].as_f64().unwrap();
        assert!((row["eye"][0].as_f64().unwrap() - x).abs() < 1e-3, "{row} {lot}");
    }
    let failure = execute(&args(&["query", save.to_str().unwrap(), "agents"])).unwrap_err();
    assert_eq!(failure.status, 3);
}

#[test]
fn a_product_runs_its_steps_and_refuses_a_query_it_lacks() {
    let dir = scratch("product");
    std::fs::write(dir.join("street.json"), SPEC).unwrap();
    std::fs::write(
        dir.join("product.json"),
        r#"{"v": 1, "steps": [{"scene": "street.json", "sweep": {"climb": [0, 0.08]}, "queries": ["scene", "buildings", "save"]}]}"#,
    )
    .unwrap();
    let out = dir.join("out");
    let (text, status) = execute(&args(&["product", dir.join("product.json").to_str().unwrap(), "--out", out.to_str().unwrap()])).unwrap();
    assert_eq!(status, 0, "{text}");
    let product = std::fs::read_to_string(out.join("product.jsonl")).unwrap();
    // Per cell: four lot rows, the built buildings and their summary, the save's digest.
    let lines: Vec<serde_json::Value> = product.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert!(lines.iter().any(|l| l["cell"]["climb"] == json!(0.08) && l["query"] == "save"));
    assert_eq!(lines.iter().filter(|l| l["query"] == "scene").count(), 8);
    std::fs::write(
        dir.join("later.json"),
        r#"{"v": 1, "steps": [{"scene": "street.json", "queries": ["trips"]}]}"#,
    )
    .unwrap();
    let failure = execute(&args(&["product", dir.join("later.json").to_str().unwrap(), "--out", out.to_str().unwrap()])).unwrap_err();
    assert_eq!(failure.status, 3);
    assert!(failure.message.contains("trips"));
}

#[test]
fn floats_print_as_their_f32_text() {
    let mut value = json!({"a": 0.08f32, "b": [0.1f64, 2.5f32], "c": 1u32});
    output::tidy(&mut value);
    assert_eq!(value.to_string(), r#"{"a":0.08,"b":[0.1,2.5],"c":1}"#);
    assert_eq!(value["a"].as_f64().unwrap() as f32, 0.08f32);
}
