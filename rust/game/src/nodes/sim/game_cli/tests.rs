// SPDX-License-Identifier: GPL-3.0-or-later

//! The game tool's parsing, scene, query, views and product paths on small street scenes of the
//! embedded hillside kinds.

use super::packs::{is_under, load_packs};
use super::place::{grades, summarise};
use super::scene::{SceneSpec, build};
use super::stage::{RunTo, run_to};
use super::*;
use serde_json::json;
use std::path::{Path, PathBuf};

mod zoned_record;

fn args(words: &[&str]) -> Args {
    Args::parse(&words.iter().map(|w| w.to_string()).collect::<Vec<_>>()).unwrap()
}

// A scratch folder for one test under the build's target folder.
fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/metrum-game-tests").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

const SPEC: &str = r#"{"v": 1, "world": {"climb": 0.04},
    "streets": [{"points": [[-120, 0], [120, 0]]}],
    "packs": ["test"],
    "lots": [{"asset": "building.residential.house_1", "side": 1, "along": -40},
             {"row": ["kuopio-test:building.commercial.kiosk_1", "building.commercial.kiosk_1"], "side": -1, "along": 20, "gap": 2},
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
    let (rows, summary) = query::run(&mut core, &Default::default(), "buildings", false, None).unwrap();
    assert_eq!(summary["buildings"], 3);
    for (row, lot) in rows.iter().zip(&lots) {
        assert_eq!(row["asset"], lot["asset"]);
        assert_eq!(row["pad"], lot["pad"], "the save keeps the scene's pads");
        assert!(row["outline"].as_array().is_some_and(|o| o.len() >= 4), "the pad's outline");
        assert!(row["households"].as_u64() <= row["places"].as_u64(), "{row}");
    }
    let (_, summary) = query::run(&mut core, &Default::default(), "summary", false, None).unwrap();
    assert_eq!(summary["buildings"], 3);
    let (tiles, summary) = query::run(&mut core, &Default::default(), "tiles", false, None).unwrap();
    assert!(!tiles.is_empty());
    let (again, _) = query::run(&mut core, &Default::default(), "tiles", false, None).unwrap();
    assert_eq!(tiles, again);
    assert_eq!(summary["tiles"], tiles.len());
    // The same tiles at the coarser levels the walled pad sides are drawn at (`TERRAIN-84`).
    for kind in ["tiles_gl1", "tiles_gl2"] {
        let (coarse, _) = query::run(&mut core, &Default::default(), kind, false, None).unwrap();
        assert_eq!(coarse.len(), tiles.len(), "{kind}");
        assert_ne!(coarse[0]["sha256"], tiles[0]["sha256"], "{kind}: another level");
    }
    let (ways, _) = query::run(&mut core, &Default::default(), "ways", false, None).unwrap();
    assert_eq!(ways.len(), 3);
    // Each building place's yard way, by building and anchor, its length as priced.
    let (yards, summary) = query::run(&mut core, &Default::default(), "yards", false, None).unwrap();
    assert_eq!(summary["places"], yards.len());
    assert!(summary["walked"].as_u64() > Some(0), "{summary}");
    for row in yards.iter().filter(|r| r["points"].as_u64() > Some(1)) {
        let way: Vec<[f32; 2]> = serde_json::from_value(row["way"].clone()).unwrap();
        let walked: f32 = way.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum();
        assert!((row["metres"].as_f64().unwrap() as f32 - walked).abs() < 1e-3, "{row}");
    }
    // `BUILD-06` F3: a row per building of its yard's laid plants, and the paving's edges with
    // the metres inside the parts' boxes.
    let (plants, summary) = query::run(&mut core, &Default::default(), "plants", false, None).unwrap();
    assert_eq!(plants.len(), core.allocator.buildings.len());
    assert_eq!(summary["buildings"], plants.len());
    assert!(plants.iter().all(|r| r["hedge_in_box"].as_u64() <= r["hedge"].as_u64()), "{plants:?}");
    // `VEG-41` round V41c: the garden members among the planted plants, by name and place.
    let garden = |r: &serde_json::Value| r["garden"].as_array().map(|g| g.len() as u64);
    assert!(plants.iter().all(|r| garden(r) <= r["planted"].as_u64()), "{plants:?}");
    assert_eq!(summary["garden"].as_u64(), Some(plants.iter().filter_map(garden).sum()));
    let (edges, _) = query::run(&mut core, &Default::default(), "edges", false, None).unwrap();
    assert!(!edges.is_empty());
    assert!(edges.iter().all(|r| r["kerb_in_box_m"].as_f64() <= r["kerb_m"].as_f64()), "{edges:?}");
    // `TERRAIN-90`: the ground's lattice points over a stretch of the street, as baked and as
    // queried, none above the road over it; the box is required.
    let area = Some([-20.0, -12.0, -10.0, 12.0]);
    let (ground, summary) = query::run(&mut core, &Default::default(), "ground", false, area).unwrap();
    assert_eq!(summary["points"], 21 * 49, "{summary}");
    assert_eq!(ground.len(), 21 * 49);
    assert_eq!((summary["differ"].as_u64(), summary["above_road"].as_u64()), (Some(0), Some(0)), "{summary}");
    assert!(ground.iter().any(|r| r["mask"] == "Road") && ground.iter().any(|r| r["road"].is_null()));
    assert!(query::run(&mut core, &Default::default(), "ground", false, None).is_err());
    assert!(matches!(query::run(&mut core, &Default::default(), "nonesuch", false, None), Err(Failure { status: 3, .. })));

    let mut report = Vec::new();
    stage::Stage { core: &mut core, lots: &[], clock: &mut Default::default(), report: &mut report }
        .apply(&["free_lots".into()])
        .unwrap();
    let (lots_free, summary) = query::run(&mut core, &Default::default(), "lots", true, None).unwrap();
    assert!(summary["free_lots"].as_u64() >= Some(3), "{summary}");
    assert!(lots_free.iter().all(|r| r["support_bits"].is_u64()));
    // `PARCEL-12` round p12-F3: the scene's land is free parcels, and each one's lot verdict is
    // the one `free_parcel_refusal` gives it (round X1)
    let env = crate::simulation::buildings::allocator::BuildingSiteEnvironment {
        road_surface: &core.transit_network.roadbed,
        terrain: &core.heightmap,
        parcels: Some(&core.parcels),
    };
    for row in &lots_free {
        let key = row["lot"].as_u64().unwrap();
        let land_use = core.parcels.free_parcel(key).and_then(|p| p.land_use).expect("a zoned free parcel");
        let refusal = core.allocator.free_parcel_refusal(key, land_use, core.config.zone_cell_m, &core.zone_profiles, &core.region_graph,
            core.demand.runtime_catalog(), env);
        assert_eq!(row["lot_verdict"], refusal.unwrap_or_else(|| "ok".into()).as_str(), "{row}");
    }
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
    let failure = execute(&args(&["query", save.to_str().unwrap(), "nonesuch"])).unwrap_err();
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
        r#"{"v": 1, "steps": [{"scene": "street.json", "queries": ["nonesuch"]}]}"#,
    )
    .unwrap();
    let failure = execute(&args(&["product", dir.join("later.json").to_str().unwrap(), "--out", out.to_str().unwrap()])).unwrap_err();
    assert_eq!(failure.status, 3);
    assert!(failure.message.contains("nonesuch"));
}

#[test]
fn floats_print_as_their_f32_text() {
    let mut value = json!({"a": 0.08f32, "b": [0.1f64, 2.5f32], "c": 1u32});
    output::tidy(&mut value);
    assert_eq!(value.to_string(), r#"{"a":0.08,"b":[0.1,2.5],"c":1}"#);
    assert_eq!(value["a"].as_f64().unwrap() as f32, 0.08f32);
}

#[test]
fn staging_ops_and_clock_times_are_checked() {
    assert!(stage::RunTo::at("2:00:30", None).is_ok());
    assert!(stage::RunTo::at("0:00", None).is_err(), "days start at 1");
    assert!(stage::RunTo::at("+1.5", None).is_ok());
    assert_eq!(stage::clock_text(24 * 60 + 90), "2:01:30");
    let ok = r#"{"v": 1, "ops": ["free_lots", "fill_parking", "bulldoze:2", {"op": "run", "hours": 2},
        {"op": "walk"}, {"op": "door_walkers", "lot": 0, "at": [0.5]}, {"op": "yard_walkers", "building": 1, "from": 0.1, "step": 0.2},
        {"op": "truck", "from": {"lot": 0}, "to": {"building": 1}}, {"op": "commuter", "from": {"lot": 1}, "to": {"lot": 0}},
        {"op": "truck", "from": {"lot": 0}, "to": {"lot": 1}, "class": "combination"},
        {"op": "truck", "from": {"lot": 0}, "to": {"lot": 1}, "class": "bulk_combination"},
        {"op": "bury", "lot": 0, "graves": 260}, {"op": "place", "asset": "a:b", "at": [0, 8]},
        {"op": "drive", "seconds": 5, "trace": false}]}"#;
    assert!(SceneSpec::parse(ok).is_ok());
    for bad in [
        r#"{"v": 1, "ops": ["zone"]}"#,
        r#"{"v": 1, "ops": [{"op": "paint", "value": "residential_low", "at": [0, 0]}]}"#,
        r#"{"v": 1, "ops": [{"op": "zone", "value": "residential_low", "from": [0, 0]}]}"#,
        r#"{"v": 1, "ops": [{"op": "zone", "value": "park", "block": [0, 0]}]}"#,
        r#"{"v": 1, "ops": [{"op": "zone", "value": "erase", "block": [0, 0], "from": [0, 0], "to": [1, 0]}]}"#,
        r#"{"v": 1, "ops": [{"op": "run"}]}"#,
        r#"{"v": 1, "ops": [{"op": "run", "hours": 1, "until": "2:00:00"}]}"#,
        r#"{"v": 1, "ops": [{"op": "door_walkers", "at": [0.5]}]}"#,
        r#"{"v": 1, "ops": [{"op": "door_walkers", "lot": 0, "at": [1.5]}]}"#,
        r#"{"v": 1, "ops": [{"op": "walk", "minutes": 1}]}"#,
        r#"{"v": 1, "ops": [{"op": "truck", "from": 0, "to": {"lot": 1}}]}"#,
        r#"{"v": 1, "ops": [{"op": "truck", "from": {"lot": 0}, "to": {"lot": 1}, "class": "bus"}]}"#,
        r#"{"v": 1, "ops": [{"op": "commuter", "from": {"lot": 0}}]}"#,
        r#"{"v": 1, "ops": [{"op": "bury", "lot": 0}]}"#,
        r#"{"v": 1, "ops": [{"op": "place", "asset": "a:b"}]}"#,
        r#"{"v": 1, "ops": [{"op": "drive", "trace": 1}]}"#,
        r#"{"v": 1, "city": {"residents": 0}}"#,
        r#"{"v": 1, "city": {"residents": 100}, "save": "x.sqlite"}"#,
    ] {
        assert!(SceneSpec::parse(bad).is_err(), "{bad}");
    }
}

// The setback machinery factory's door leg (`PARK-40` round W2) on a level street.
const WALKERS: &str = r#"{"v": 1, "streets": [{"points": [[-80, -0.0], [80, 0]]}], "packs": ["test:setback"],
    "lots": [{"asset": "building.industrial.machinery_factory_1", "side": 1, "along": -35}],
    "ops": [{"op": "door_walkers", "lot": 0, "at": [0, 1], "leaving": "alternate"}, {"op": "walk"}]}"#;

// A walker leaving the door and one arriving at the kerb each walk the whole way, as quoted;
// the agents and trips queries read them on their legs.
#[test]
fn door_walkers_walk_the_way_they_are_quoted() {
    let dir = scratch("walkers");
    let mut spec = SceneSpec::parse(WALKERS).unwrap();
    let walk = spec.ops.pop().unwrap();
    let (entries, _) = load_packs(&spec.packs, &dir).unwrap();
    let mut built = build(&spec, &dir, &entries).unwrap();
    let placed = &built.stage[0];
    assert_eq!(placed["agents"], json!([0, 1]), "{placed}");
    let (rows, summary) = query::run(&mut built.core, &built.clock, "agents", false, None).unwrap();
    assert_eq!(summary["states"]["leaving a building"], 1, "{summary}");
    assert_eq!(rows[1]["state"], "arriving at a building");
    let (trips, _) = query::run(&mut built.core, &built.clock, "trips", false, None).unwrap();
    assert_eq!(trips.len(), 2);
    let quoted = trips[0]["quote"]["door_m"].as_f64().unwrap();
    // the quote is the whole way of its plot, down the court's aisle and not the straight line,
    // and on over the pavement (its street line to the curb point, under a pavement's width)
    let site = built.core.allocator.site_of(0).unwrap();
    let way = site.door_way.as_deref().expect("a door way");
    let length = |a: [f32; 2], b: [f32; 2]| f64::from((a[0] - b[0]).hypot(a[1] - b[1]));
    let whole: f64 = way.windows(2).map(|leg| length(leg[0], leg[1])).sum();
    let straight = length(way[0], way[way.len() - 1]);
    let pavement = quoted - whole;
    assert!((0.0..1.5).contains(&pavement) && whole > straight + 1.0, "{quoted} of {whole}, {straight}");
    let mut report = Vec::new();
    stage::Stage { core: &mut built.core, lots: &built.lots, clock: &mut built.clock, report: &mut report }
        .apply(std::slice::from_ref(&walk))
        .unwrap();
    assert_eq!(report.len(), 2);
    for leg in &report {
        assert_eq!(leg["ended"], true, "{leg}");
        let walked = leg["walked_m"].as_f64().unwrap();
        assert!((walked - leg["quoted_m"].as_f64().unwrap()).abs() <= 0.01, "{leg}");
        assert!((walked - quoted).abs() <= 0.01, "{leg}");
    }
    assert_eq!(report[0]["leg"], "door out");
    assert_eq!(report[1]["leg"], "door in");
}

// The W3 scene: a dropped-off walker on each of the factory's yard walks; the trips query
// quotes each walk, and the views name the walkers' and the yard's views.
#[test]
fn yard_walkers_stand_on_their_walks() {
    let dir = scratch("yard");
    let spec = SceneSpec::parse(
        r#"{"v": 1, "streets": [{"points": [[-80, -0.0], [80, 0]]}], "packs": ["test:setback"],
        "lots": [{"asset": "building.industrial.machinery_factory_1", "side": 1, "along": -35}],
        "ops": [{"op": "yard_walkers", "lot": 0, "from": 0.15, "step": 0.13}]}"#,
    )
    .unwrap();
    let (entries, _) = load_packs(&spec.packs, &dir).unwrap();
    let mut built = build(&spec, &dir, &entries).unwrap();
    let places = built.stage[0]["places"].as_u64().unwrap();
    assert!(places >= 2, "{}", built.stage[0]);
    let (rows, summary) = query::run(&mut built.core, &built.clock, "agents", false, None).unwrap();
    assert_eq!(summary["phases"]["WalkToDoor"], places, "{summary}");
    assert_eq!(rows.len() as u64, places);
    let (trips, _) = query::run(&mut built.core, &built.clock, "trips", false, None).unwrap();
    assert!(trips.iter().all(|t| t["quote"]["yard_m"].as_f64() > Some(0.0)), "{trips:?}");
    let path = dir.join("yard.sqlite");
    scene::save(&mut built.core, &path).unwrap();
    std::fs::write(dir.join("yard.side.json"), r#"{"v": 1, "packs": ["test:setback"]}"#).unwrap();
    let (text, status) = execute(&args(&["views", path.to_str().unwrap(), "--preset", "walkers,yard", "--json"])).unwrap();
    assert_eq!(status, 0);
    let views: serde_json::Value = serde_json::from_str(&text).unwrap();
    let names: Vec<&str> = views["rows"].as_array().unwrap().iter().map(|v| v["name"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        ["machinery_factory_1_walkers", "machinery_factory_1_slope",
         "machinery_factory_1_yard", "machinery_factory_1_yard_high"]
    );
}

// A run steps whole frames into the next day: the clock moves and the day's record is taken.
#[test]
fn a_run_records_each_day_it_enters() {
    let dir = scratch("run");
    let spec = SceneSpec::parse(
        r#"{"v": 1, "streets": [{"points": [[-80, 0], [80, 0]]}], "packs": ["test"],
        "lots": [{"asset": "building.residential.house_1", "side": 1}],
        "ops": [{"op": "run", "until": "2:00:10"}]}"#,
    )
    .unwrap();
    let (entries, _) = load_packs(&spec.packs, &dir).unwrap();
    let mut built = build(&spec, &dir, &entries).unwrap();
    assert_eq!(built.stage[0]["to"], "2:00:10", "{}", built.stage[0]);
    assert_eq!(built.clock.days.len(), 1);
    let (days, now) = query::run(&mut built.core, &built.clock, "day", false, None).unwrap();
    assert_eq!(days[0]["day"], 2);
    assert!(days[0]["fingerprint"].is_u64());
    assert_eq!(now["parts"].as_object().unwrap().len(), 7);
}

// `ECON-36` round B: a scene's world takes its size, `move_in` houses a family of two in every
// free household place, as a street scene's border-less world admits nobody, and `border`
// connects a road end at the world's edge.
#[test]
fn a_scene_world_takes_its_size_and_families_move_in() {
    let dir = scratch("move_in");
    let spec = SceneSpec::parse(
        r#"{"v": 1, "world": {"size": 1536}, "streets": [{"points": [[-80, 0], [767, 0]]}],
        "packs": ["test"], "lots": [{"asset": "building.residential.house_1", "side": 1, "along": 300}],
        "ops": ["move_in", "move_in", {"op": "border", "at": [767, 0]}]}"#,
    )
    .unwrap();
    let (entries, _) = load_packs(&spec.packs, &dir).unwrap();
    let built = build(&spec, &dir, &entries).unwrap();
    assert_eq!(built.lots[0]["verdict"], "built", "{}", built.lots[0]);
    let families = built.stage[0]["families"].as_u64().unwrap();
    assert!(families > 0, "{}", built.stage[0]);
    assert_eq!(built.stage[1]["families"], 0, "a full home takes nobody more");
    assert_eq!(built.core.households.households.len() as u64, families);
    assert_eq!(built.core.agents.len() as u64, 2 * families);
    // The road end at the world's edge becomes a border connection.
    assert!(built.stage[2]["node"].as_i64().unwrap() >= 0, "{}", built.stage[2]);
    assert!(SceneSpec::parse(r#"{"v": 1, "world": {"size": 100}}"#).is_err()
        || build(&SceneSpec::parse(r#"{"v": 1, "world": {"size": 100}}"#).unwrap(), &dir, &entries).is_err());
}

// `ECON-22`: the stores query has a row per commercial store with what the published census
// claimed for it, the shoppers query a row per housed household with its claims; the two
// agree on every claim.
#[test]
fn the_stores_and_shoppers_queries_agree_on_the_census_claims() {
    let dir = scratch("stores");
    let spec = SceneSpec::parse(
        r#"{"v": 1, "streets": [{"points": [[-120, 0], [120, 0]]}], "packs": ["test"],
        "lots": [{"asset": "building.residential.house_1", "side": 1, "along": -40},
                 {"asset": "building.residential.house_1", "side": 1, "along": -20},
                 {"asset": "building.commercial.kiosk_1", "side": -1, "along": 20}],
        "ops": [{"op": "run", "until": "2:00:10"}]}"#,
    )
    .unwrap();
    let (entries, _) = load_packs(&spec.packs, &dir).unwrap();
    let mut built = build(&spec, &dir, &entries).unwrap();
    let (stores, summary) = query::run(&mut built.core, &built.clock, "stores", false, None).unwrap();
    assert_eq!(summary["stores"].as_u64(), Some(stores.len() as u64), "{summary}");
    assert!(stores.iter().any(|row| row["kind"] == "store"), "{stores:?}");
    let (shoppers, summary) =
        query::run(&mut built.core, &built.clock, "shoppers", false, None).unwrap();
    assert_eq!(summary["households"].as_u64(), Some(shoppers.len() as u64), "{summary}");
    for store in &stores {
        let mut claimed = 0.0;
        for row in &shoppers {
            for claim in row["claims"].as_array().unwrap() {
                if claim[0] == store["building"] {
                    claimed += claim[2].as_f64().unwrap();
                }
            }
        }
        assert!((claimed - store["claimed"].as_f64().unwrap()).abs() < 1e-9, "{store}");
    }
}

// `CIV-03` round HAP-M0: a day watched household by household gives each its one sample, with the
// receipts and distances the shoppers query reads, and leaves the city as an unwatched day does.
#[test]
fn the_happiness_query_samples_each_household_once_a_day_and_changes_nothing() {
    let dir = scratch("happiness");
    let spec = SceneSpec::parse(
        r#"{"v": 1, "streets": [{"points": [[-120, 0], [120, 0]]}], "packs": ["test"],
        "lots": [{"asset": "building.residential.house_1", "side": 1, "along": -40},
                 {"asset": "building.residential.house_1", "side": 1, "along": -20},
                 {"asset": "building.commercial.kiosk_1", "side": -1, "along": 20}],
        "ops": ["move_in", {"op": "run", "until": "2:00:10"}]}"#,
    )
    .unwrap();
    let (entries, _) = load_packs(&spec.packs, &dir).unwrap();
    let mut built = build(&spec, &dir, &entries).unwrap();
    let mut plain = build(&spec, &dir, &entries).unwrap();
    let households = built.core.households.households.len();
    assert!(households > 0);
    let question = query::happiness::Question::parse(Some("2"), &["20:45:75".into(), "1:1:1".into()]).unwrap();
    let (rows, summary) =
        query::happiness::happiness(&mut built.core, &mut built.clock, question).unwrap();
    assert_eq!(rows.len(), 2);
    for row in &rows {
        assert_eq!(row["households"], households, "{row}");
        assert_eq!(row["sets"].as_array().unwrap().len(), 2);
    }
    assert_eq!(summary["all_days"]["samples"], 2 * households);
    assert_eq!(summary["last_day"]["housed"], 1.0, "{summary}");
    let (shoppers, _) = query::run(&mut built.core, &built.clock, "shoppers", false, None).unwrap();
    let nearest = shoppers.iter().filter(|row| !row["claimer"].is_null()).count();
    let none = summary["last_day"]["store"]["none"].as_f64().unwrap();
    assert!((none - (1.0 - nearest as f64 / households as f64)).abs() < 1e-9, "{summary}");
    let to = RunTo::at("+48", None).unwrap();
    run_to(&mut plain.core, &mut plain.clock, &to).unwrap();
    assert_eq!(plain.clock.days, built.clock.days, "the watched days are the unwatched ones");
}

// `PARK-41`: a truck each way between two machinery factories, followed through its joins: a row
// per tick near each lane point with the drawn pose, and per truck each join's largest turn in
// one tick, the largest of its rows'.
#[test]
fn drive_follows_each_truck_through_its_joins() {
    let dir = scratch("drive");
    let spec = SceneSpec::parse(
        r#"{"v": 1, "streets": [{"points": [[-160, 0], [160, 0]]}], "packs": ["test:setback"],
        "lots": [{"asset": "building.industrial.machinery_factory_1", "side": 1, "along": -80},
                 {"asset": "building.industrial.machinery_factory_1", "side": 1, "along": 80}],
        "ops": [{"op": "truck", "from": {"lot": 0}, "to": {"lot": 1}},
                {"op": "truck", "from": {"lot": 1}, "to": {"lot": 0}}, {"op": "drive", "seconds": 30}]}"#,
    )
    .unwrap();
    let (entries, _) = load_packs(&spec.packs, &dir).unwrap();
    let built = build(&spec, &dir, &entries).unwrap();
    assert_eq!(built.stage[0]["dock"], true, "{}", built.stage[0]);
    let trucks: Vec<&serde_json::Value> = built.stage.iter().filter(|r| r["vehicle"] == "truck").collect();
    assert_eq!(trucks.len(), 2);
    for truck in trucks {
        let agent = &truck["agent"];
        let rows: Vec<&serde_json::Value> =
            built.stage.iter().filter(|r| r["op"] == "drive" && r["tick"].is_u64() && r["agent"] == *agent).collect();
        let out = &truck["joins"][0];
        assert_eq!(out["join"], "out", "{truck}");
        assert_eq!(out["lane_switches"], 1, "it joined its lane: {truck}");
        let turns = rows.iter().filter(|r| r["join"] == "out").map(|r| r["turn"].as_f64().unwrap());
        assert_eq!(turns.fold(0.0, f64::max), out["max_turn"].as_f64().unwrap(), "{truck}");
        assert!(rows.iter().any(|r| r["on_lane"] == true) && rows.iter().any(|r| r["on_lane"] == false));
    }
}

// `ECON-52`: a street operation joins the scene's street, and land zones along it.
#[test]
fn a_street_operation_joins_the_scenes_roads_and_gives_land() {
    let dir = scratch("street_op");
    let spec = SceneSpec::parse(
        r#"{"v": 1, "streets": [{"points": [[-120, 0], [120, 0]]}], "packs": ["test"],
        "ops": [{"op": "street", "points": [[0, 0], [0, 150]]},
                {"op": "zone", "value": "residential_low", "from": [12, 40], "to": [12, 140]}]}"#,
    )
    .unwrap();
    let (entries, _) = load_packs(&spec.packs, &dir).unwrap();
    let built = build(&spec, &dir, &entries).unwrap();
    let graph = &built.core.region_graph;
    let roads = (0..graph.edge_count()).filter(|&edge| !graph.edge(edge).deleted).count();
    assert_eq!(roads, 3, "the street splits the one it meets");
    assert_eq!(built.stage[1]["lines"], 1, "{}", built.stage[1]);
    let one_point = r#"{"v": 1, "ops": [{"op": "street", "points": [[0, 0]]}]}"#;
    assert!(SceneSpec::parse(one_point).is_err());
    // `ROAD-148`: a built-in road type by its id, one lane each way.
    let typed = |id: &str| {
        SceneSpec::parse(&format!(
            r#"{{"v": 1, "streets": [{{"points": [[-120, 0], [120, 0]]}}], "packs": ["test"],
            "ops": [{{"op": "street", "points": [[0, 0], [0, 150]], "type": "{id}"}}]}}"#
        ))
    };
    let built = build(&typed("builtin:gravel").unwrap(), &dir, &entries).unwrap();
    let graph = &built.core.region_graph;
    let gravel = (0..graph.edge_count()).filter(|&edge| graph.edge(edge).gravel).count();
    assert_eq!(gravel, 1, "the street of the named type alone");
    // `RENDER-106`: the walkway, which has no lanes.
    let built = build(&typed("builtin:walkway").unwrap(), &dir, &entries).unwrap();
    let graph = &built.core.region_graph;
    let foot = crate::simulation::network::types::TransitType::Foot;
    let paths = (0..graph.edge_count()).filter(|&edge| graph.edge(edge).primary_type == foot);
    assert_eq!(paths.count(), 1);
    assert!(typed("builtin:road_4l").is_err() && typed("gravel").is_err());
}

// `ROAD-149`: the roundabout operation at a road's end gives a turning circle of the tool's own
// starting size or the named one, and a refusal ends the scene with its key.
#[test]
fn a_roundabout_operation_places_a_turning_circle_at_a_roads_end() {
    let dir = scratch("roundabout_op");
    let scene = |ops: &str| {
        SceneSpec::parse(&format!(
            r#"{{"v": 1, "streets": [{{"points": [[-120, 0], [120, 0]]}}], "packs": ["test"], "ops": [{ops}]}}"#
        ))
    };
    let spec = scene(r#"{"op": "roundabout", "at": [120, 0]}, {"op": "roundabout", "at": [-120, 0], "diameter": 30}"#).unwrap();
    let (entries, _) = load_packs(&spec.packs, &dir).unwrap();
    let built = build(&spec, &dir, &entries).unwrap();
    assert_eq!((&built.stage[0]["diameter"], &built.stage[1]["diameter"]), (&json!(18.0), &json!(30.0)));
    let nodes = built.core.region_graph.nodes();
    let mut radii: Vec<f32> = nodes.iter().filter_map(|node| node.turning_circle).collect();
    radii.sort_by(f32::total_cmp);
    assert_eq!(radii, [9.0, 15.0]);
    let refused = scene(r#"{"op": "roundabout", "at": [120, 0], "diameter": 50}"#).unwrap();
    let why = build(&refused, &dir, &entries).err().map(|error| error.message);
    assert!(why.is_some_and(|why| why.contains("turning_circle_size")));
    assert!(scene(r#"{"op": "roundabout"}"#).is_err());
}

// `ECON-74` round CH-V1: a scene puts an explicit building beside its street, or says why not; only
// a cemetery has graves to take.
#[test]
fn a_scene_places_an_explicit_building_and_refuses_graves_without_a_cemetery() {
    let dir = scratch("place_op");
    let spec = |ops: &str| {
        let text = format!(
            r#"{{"v": 1, "streets": [{{"points": [[-120, 0], [120, 0]]}}], "packs": ["test"], "ops": [{ops}]}}"#
        );
        SceneSpec::parse(&text).unwrap()
    };
    let plant = r#"{"op": "place", "asset": "kuopio-test:building.power.power_plant_1", "at": [0, 10]}"#;
    let placed = spec(&format!(r#"{plant}, {{"op": "place", "asset": "kuopio-test:none", "at": [0, 10]}}"#));
    let (entries, _) = load_packs(&placed.packs, &dir).unwrap();
    let built = build(&placed, &dir, &entries).unwrap();
    assert_eq!((&built.stage[0]["verdict"], &built.stage[0]["building"]), (&json!("built"), &json!(0)));
    assert_eq!(built.stage[1]["verdict"], "refused", "{}", built.stage[1]);
    let graves = spec(&format!(r#"{plant}, {{"op": "bury", "building": 0, "graves": 1}}"#));
    assert!(build(&graves, &dir, &entries).is_err(), "a power plant has no graves");
}

// `ECON-51` round PT-4b: a scene draws a farm's field and a mine's extraction area, whose deposit
// it paints; a building of neither kind and a polygon of two corners are refused.
#[test]
fn a_scene_draws_the_work_areas_of_a_farm_and_a_mine() {
    let dir = scratch("work_areas");
    // The area starts a metre behind the lot: a field lies within 10 m of its building.
    let scene = |asset: &str| {
        let spec = format!(
            r#"{{"v": 1, "world": {{"size": 1024}}, "streets": [{{"points": [[-300, 0], [300, 0]]}}],
            "packs": ["test"], "lots": [{{"asset": "{asset}", "side": 1, "along": 0}}]}}"#
        );
        let spec = SceneSpec::parse(&spec).unwrap();
        let (entries, _) = load_packs(&spec.packs, &dir).unwrap();
        let mut built = build(&spec, &dir, &entries).unwrap();
        let lot = &built.lots[0];
        let number = |value: &serde_json::Value| value.as_f64().unwrap();
        let (z, depth) = (number(&lot["centre"][1]), number(&lot["depth"]));
        let near = z + z.signum() * (0.5 * depth + 1.0);
        let far = near + z.signum() * 250.0;
        let op = json!({"op": "work_area", "lot": 0,
            "polygon": [[-100, near], [100, near], [100, far], [-100, far]]});
        let mut report = Vec::new();
        let drawn =
            stage::Stage { core: &mut built.core, lots: &built.lots, clock: &mut built.clock, report: &mut report }
                .apply(&[op]);
        drawn.map(|()| (built.core, report.remove(0)))
    };
    let (core, row) = scene("kuopio-test:building.agricultural.grain_farm_1").unwrap();
    assert!((row["area_m2"].as_f64().unwrap() - 50_000.0).abs() < 1.0, "{row}");
    assert_eq!(core.agriculture.sites().len(), 1);
    let (core, row) = scene("kuopio-test:building.industrial.coal_mine_1").unwrap();
    assert_eq!(row["resource"], "coal", "{row}");
    let site = &core.resource_extraction.sites()[0];
    assert!((site.area_m2 - 50_000.0).abs() < 1.0 && site.total_reserve_units > 0.0);
    assert!(scene("kuopio-test:building.commercial.kiosk_1").is_err());
    let line = r#"{"v": 1, "ops": [{"op": "work_area", "lot": 0, "polygon": [[0, 0], [9, 9]]}]}"#;
    assert!(SceneSpec::parse(line).is_err());
}

// `ECON-82` round F5: `roads` is true or false; a field, which needs no road, is drawn with it as
// without. The roads of a forest area are the core's tests' (`core/tests/forest_roads.rs`).
#[test]
fn a_scenes_work_area_takes_the_roads_offered() {
    let line = |roads: &str| {
        let line = format!(
            r#"{{"v": 1, "ops": [{{"op": "work_area", "lot": 0, "roads": {roads},
            "polygon": [[0, 0], [9, 0], [9, 9]]}}]}}"#
        );
        SceneSpec::parse(&line)
    };
    assert!(line("true").is_ok() && line("false").is_ok());
    assert!(line("1").is_err() && line(r#""yes""#).is_err());
}

// `PARCEL-08` round G3 (bar G3-7), `PARCEL-09` round F2 (bar F2-6): a scene zones the land beside
// its street by frontage lines through the game's line step (a stretch on each side of the world
// cell's line at x = 0), puts one building on a named free parcel (by a point in it, then another
// by its key), and reads the parcels back from its save: the built parcels with their buildings,
// the free parcels left with their keys and land uses, and the lines.
#[test]
fn a_scene_zones_a_street_and_builds_on_a_named_plot() {
    let dir = scratch("parcels");
    let spec = SceneSpec::parse(
        r#"{"v": 1, "streets": [{"points": [[-120, 0], [120, 0]]}], "packs": ["test"],
        "ops": [{"op": "zone", "value": "residential_low", "from": [-110, 12], "to": [-1, 12]},
                {"op": "zone", "value": "residential_low", "from": [1, 12], "to": [110, 12]},
                {"op": "place_parcel", "asset": "kuopio-test:building.residential.house_1", "at": [-75, 25]},
                {"op": "place_parcel", "asset": "kuopio-test:building.commercial.kiosk_1", "at": [60, 25]}]}"#,
    )
    .unwrap();
    let (entries, _) = load_packs(&spec.packs, &dir).unwrap();
    let mut built = build(&spec, &dir, &entries).unwrap();
    let stage = &built.stage;
    for row in &stage[..2] {
        assert_eq!(row["op"], "zone");
        assert_eq!(row["lines"], 1, "{row}");
    }
    assert_eq!(stage[1]["held"], 2, "{}", stage[1]);
    let stage = &stage[1..];
    assert_eq!(stage[1]["verdict"], "built", "{}", stage[1]);
    let house_key = stage[1]["parcel"].as_u64().unwrap();
    // a kiosk on land zoned for houses is not legal there
    assert_eq!(stage[2]["verdict"], "refused", "{}", stage[2]);
    assert_eq!(stage[2]["reason"], "NotLegal", "{}", stage[2]);

    // the free parcels left, read before the save: a second house on one named by its key
    let (rows, summary) = query::run(&mut built.core, &built.clock, "parcels", false, None).unwrap();
    assert_eq!(summary["built_parcels"], 1, "{summary}");
    assert!(summary["zoned"].as_u64() > Some(1), "{summary}");
    // the widest left (the stretch's parcels are as wide as its length allows)
    let free = rows
        .iter()
        .filter(|r| r["kind"] == "free" && r["land_use"] == "residential_low")
        .max_by(|a, b| a["area"].as_f64().unwrap().total_cmp(&b["area"].as_f64().unwrap()))
        .expect("a zoned free parcel");
    assert_eq!(free["cut"], "residential_low", "{free}");
    assert_ne!(free["parcel"].as_u64(), Some(house_key), "the built parcel is no longer free");
    let key = free["parcel"].as_u64().unwrap();
    let mut report = Vec::new();
    let op = json!({"op": "place_parcel", "asset": "kuopio-test:building.residential.house_1", "parcel": key});
    stage::Stage { core: &mut built.core, lots: &[], clock: &mut built.clock, report: &mut report }
        .apply(&[op])
        .unwrap();
    assert_eq!(report[0]["verdict"], "built", "{}", report[0]);
    assert_eq!(report[0]["parcel"].as_u64(), Some(key));

    // read back from the save: two built parcels, each with its building, on its land
    let save = dir.join("parcels.sqlite");
    scene::save(&mut built.core, &save).unwrap();
    let mut core = query::load_save(&save, &entries).unwrap();
    let (rows, summary) = query::run(&mut core, &Default::default(), "parcels", false, None).unwrap();
    assert_eq!(summary["built_parcels"], 2, "{summary}");
    assert_eq!(summary["lines"], 2, "{summary}");
    assert_eq!(rows.iter().filter(|r| r["kind"] == "line").count(), 2);
    let built_rows: Vec<&serde_json::Value> = rows.iter().filter(|r| r["kind"] == "built").collect();
    for (row, placed) in built_rows.iter().zip([&stage[1], &report[0]]) {
        assert_eq!(row["built"], placed["built"], "{row}");
        assert_eq!(row["building"], placed["building"], "{row}");
        assert_eq!(row["land_use"], "residential_low");
        let building = &core.allocator.buildings[row["building"].as_u64().unwrap() as usize];
        assert_eq!(building.asset_id, "kuopio-test:building.residential.house_1");
    }
    assert!(rows.iter().filter(|r| r["kind"] == "free").all(|r| r["parcel"].as_u64() != Some(key)));
    // `--box` keeps the parcels meeting it
    let area = Some([-70.0, 0.0, -50.0, 40.0]);
    let (boxed, _) = query::run(&mut core, &Default::default(), "parcels", false, area).unwrap();
    assert!(!boxed.is_empty() && boxed.len() < rows.len(), "{} of {}", boxed.len(), rows.len());
}

// `PARCEL-42` (`docs/parcels.md` 20.33): `grow_full` fills a street's zoned land through
// growth's own execution (houses on one stretch, shops on the other, a shop on the lot cut at
// its landing), and the land query measures each building's land against its need: what the
// land is of the free cut from nothing, its extent along its street at least its need's width
// and its frontage on that street, with the excess the difference; a building on a lot names
// its level targets and those its lot refuses (round UN3); a full town takes no more.
#[test]
fn the_land_query_measures_each_buildings_land_against_its_need() {
    let dir = scratch("land");
    let spec = SceneSpec::parse(
        r#"{"v": 1, "streets": [{"points": [[-120, 0], [120, 0]]}], "packs": ["test"],
        "ops": [{"op": "zone", "value": "residential_low", "from": [-110, 12], "to": [-1, 12]},
                {"op": "zone", "value": "commercial_low", "from": [1, 12], "to": [110, 12]},
                "grow_full"]}"#,
    )
    .unwrap();
    let (entries, _) = load_packs(&spec.packs, &dir).unwrap();
    let mut built = build(&spec, &dir, &entries).unwrap();
    let grown = built.stage.last().unwrap().clone();
    assert_eq!(grown["op"], "grow_full");
    let placed = grown["placed"].as_u64().unwrap();
    assert!(placed >= 2, "{grown}");
    let (rows, summary) = query::run(&mut built.core, &built.clock, "land", false, None).unwrap();
    let lands: Vec<&serde_json::Value> = rows.iter().filter(|r| r["kind"] == "built").collect();
    assert_eq!(lands.len() as u64, placed);
    assert_eq!(summary["buildings"].as_u64(), Some(placed), "{summary}");
    for row in &lands {
        assert_ne!(row["is"], "other", "{row}");
        let (width, need) = (row["width"].as_f64().unwrap(), row["need"][0].as_f64().unwrap());
        assert!(width >= need - 0.01, "{row}");
        assert!(row["front"].as_f64().unwrap() >= need - 0.01, "{row}");
        assert!((row["excess"]["width"].as_f64().unwrap() - (width - need)).abs() < 1e-9, "{row}");
        // round UN3: a building on a lot names its level targets and those its lot refuses
        let on_lot = row["is"] == "lot";
        assert_eq!(row["level_targets"].is_u64(), on_lot, "{row}");
        assert_eq!(row["level_refused_by_lot"].is_array(), on_lot, "{row}");
    }
    assert!(lands.iter().any(|r| r["is"] == "lot"), "a building on a lot");
    for land_use in ["residential_low", "commercial_low"] {
        let of = &summary["by_land_use"][land_use];
        assert!(of["buildings"].as_u64() >= Some(1), "{summary}");
        assert!(of["bound_same_mix"].as_u64() >= of["buildings"].as_u64(), "{summary}");
        assert!(of["land_width_m"].as_f64() >= of["need_width_m"].as_f64(), "{summary}");
        assert!(of["level_refused_by_lot"].as_u64() <= of["level_targets_on_lots"].as_u64());
    }
    let mut report = Vec::new();
    stage::Stage { core: &mut built.core, lots: &[], clock: &mut built.clock, report: &mut report }
        .apply(&[json!("grow_full")])
        .unwrap();
    assert_eq!(report[0]["placed"], 0, "{}", report[0]);
}

// `PARCEL-42` round YD2: a scene's `world.wave` lays its undulation over the plane, crest to
// trough the range, period the wavelength along both axes; a wave without a positive wavelength
// is refused.
#[test]
fn a_scene_world_lays_its_wave_over_the_plane() {
    let dir = scratch("wave");
    let spec = SceneSpec::parse(r#"{"v": 1, "world": {"climb": 0.0, "wave": [0.1, 32]}}"#).unwrap();
    let built = build(&spec, &dir, &[]).unwrap();
    let terrain = &built.core.heightmap;
    let height = |x: f32, z: f32| {
        let (gx, gz) = terrain.world_to_grid_coords(x, z);
        terrain.get_height_interpolated(gx, gz)
    };
    let base = height(8.0, 0.0);
    let heights = [height(0.0, 0.0), base, height(16.0, 0.0), height(16.0, 16.0), height(4.0, 0.0)];
    assert!((height(0.0, 0.0) - base - 0.05).abs() < 1.0e-4, "a crest: {heights:?}");
    assert!((height(16.0, 0.0) - base + 0.05).abs() < 1.0e-4, "a trough");
    assert!((height(16.0, 16.0) - base - 0.05).abs() < 1.0e-4, "a crest");
    let flat = SceneSpec::parse(r#"{"v": 1, "world": {"wave": [0.1, 0]}}"#).unwrap();
    assert!(build(&flat, &dir, &[]).is_err());
}

// `PARCEL-42` round YD1 (`docs/parcels.md` 21.36): the paving query splits the land of each
// building on a generated plot into the building, the paving and the rest, sampled on the
// drawn ground's lattice, and measures the ground by zone. On a street that climbs 5 % a shop's
// pad is level, its paving covers a part of its land only, the areas add up to the land's
// (within the lattice's rounding of its outline), and the road's top before the land does not
// stay level with the pad.
#[test]
fn the_paving_query_splits_a_shops_land_and_measures_its_ground() {
    let dir = scratch("paving");
    let spec = SceneSpec::parse(
        r#"{"v": 1, "world": {"climb": 0.05, "across": 0.0},
        "streets": [{"points": [[-120, 0], [120, 0]]}], "packs": ["test"],
        "ops": [{"op": "zone", "value": "commercial_low", "from": [-30, 12], "to": [30, 12]},
                "grow_full"]}"#,
    )
    .unwrap();
    let (entries, _) = load_packs(&spec.packs, &dir).unwrap();
    let mut built = build(&spec, &dir, &entries).unwrap();
    let placed = built.stage.last().unwrap()["placed"].as_u64().unwrap();
    assert!(placed >= 1, "{:?}", built.stage);
    let (rows, summary) = query::run(&mut built.core, &built.clock, "paving", false, None).unwrap();
    assert_eq!(rows.len() as u64, placed);
    assert_eq!(summary["shop"]["buildings"].as_u64(), Some(placed), "{summary}");
    let number = |v: &serde_json::Value| v.as_f64().unwrap();
    for row in &rows {
        let areas = &row["areas"];
        let land = number(&areas["land_m2"]);
        let parts = number(&areas["building_m2"]) + number(&areas["paved_m2"])
            + number(&areas["unpaved_m2"]);
        assert!((land - parts).abs() < 0.01 && land > 100.0, "{row}");
        let share = number(&areas["paved_share"]);
        assert!(share > 1.0 && share < 99.0, "{row}");
        // the pad is level; the land beside it is not
        assert_eq!(number(&row["pad"]["graded"]["over_5m"]), 0.0, "{row}");
        assert!(number(&row["pad"]["base"]["over_5m"]) > 0.2, "{row}");
        assert!(number(&row["around"]["graded"]["over_5m"]) > 0.0, "{row}");
        // the street climbs past the level pad
        let rise = &row["street"]["rise_whole_width"];
        assert!(number(&rise[1]) - number(&rise[0]) > 0.5, "{row}");
        assert!(number(&row["street"]["eased_ramp_holds_m"]) > 0.0, "{row}");
        // what the site grades: a pad inside the recipe rectangle, a bank beside it; the
        // level ground joined to the pad holds the pad's unpaved part and little more here
        let grading = &row["grading"];
        assert!(number(&grading["pad_m2"]) > 0.0, "{row}");
        assert!(number(&grading["pad_m2"]) < number(&grading["lot_m2"]), "{row}");
        assert!(number(&grading["tie_in_reach_m"]) > 0.0, "{row}");
        assert!(number(&grading["tie_in_fall_m"]) > 0.0, "{row}");
        assert!(number(&areas["level_joined_m2"]) >= number(&areas["unpaved_pad_m2"]), "{row}");
        assert!(number(&areas["rule_share"]) >= share, "{row}");
        assert!(number(&areas["rule_share"]) < 99.0, "{row}");
        assert!(row["neighbours"].is_array(), "{row}");
    }
}

// The review of 2026-12-09 (`docs/parcels.md` 20.24, round Q1): the parcels query gives a row
// per zoned block, with its outline, edge kinds, zoning and the input a test cuts again, and a
// row per piece of its land in no parcel, with its reason; here the large land north of the
// street zoned whole by the Block click: the land behind the houses' 40 m (within the reach,
// past the strips' depth), and no unzoned frontage.
#[test]
fn the_parcels_query_gives_the_blocks_and_the_land_in_no_parcel() {
    let dir = scratch("parcel_blocks");
    let spec = SceneSpec::parse(
        r#"{"v": 1, "streets": [{"points": [[-120, 0], [120, 0]]}], "packs": ["test"],
        "ops": [{"op": "zone", "value": "residential_low", "block": [-60, 12]}]}"#,
    )
    .unwrap();
    let (entries, _) = load_packs(&spec.packs, &dir).unwrap();
    let mut built = build(&spec, &dir, &entries).unwrap();
    let (rows, summary) = query::run(&mut built.core, &built.clock, "parcels", false, None).unwrap();
    let blocks: Vec<&serde_json::Value> = rows.iter().filter(|r| r["kind"] == "block").collect();
    assert_eq!(blocks.len() as u64, summary["blocks"].as_u64().unwrap(), "{summary}");
    assert_eq!(summary["blocks"], summary["painted_blocks"], "{summary}");
    for b in &blocks {
        let n = b["outline"].as_array().unwrap().len();
        assert_eq!(b["edges"].as_array().unwrap().len(), n, "{b}");
        assert_eq!(b["input"]["outline"].as_array().unwrap().len(), n, "{b}");
        assert!(b["cuts"][0]["zoned_m"].as_f64() >= Some(70.0), "{b}");
    }
    let why: Vec<&str> = (rows.iter().filter(|r| r["kind"] == "unparcelled"))
        .map(|r| r["why"].as_str().unwrap())
        .collect();
    assert!(why.contains(&"behind the zoned land"), "{why:?}");
    assert!(!why.contains(&"unzoned frontage"), "{why:?}");

    // `--all-blocks` (round CL2): a row for every block that can hold parcels, the zoned ones as
    // before with `zoned` true; since round U2b (20.32) the store's closed blocks and the book's
    // zoned blocks of open land, so the unzoned land south of the street, no block, has no row
    let (all, all_summary) = query::parcels::parcels(&mut built.core, None, true);
    let all_blocks: Vec<&serde_json::Value> = all.iter().filter(|r| r["kind"] == "block").collect();
    let book = &built.core.parcels;
    let closed = (book.store().road_blocks().blocks.iter())
        .filter(|b| b.land == crate::simulation::parcels::blocks::BlockLand::Closed)
        .count();
    let can_hold = closed + book.open_blocks().iter().count();
    assert_eq!(all_blocks.len(), can_hold, "{all_summary}");
    assert_eq!(all_summary["blocks"].as_u64(), Some(can_hold as u64), "{all_summary}");
    let zoned: Vec<&&serde_json::Value> = all_blocks.iter().filter(|r| r["zoned"] == true).collect();
    assert_eq!(zoned.len(), blocks.len());
    for (a, b) in zoned.iter().zip(&blocks) {
        assert_eq!(a["outline"], b["outline"]);
    }
    for b in all_blocks.iter().filter(|r| r["zoned"] == false) {
        assert_eq!(b["cuts"].as_array().map(Vec::len), Some(0), "{b}");
        assert_eq!(b["edges"].as_array().unwrap().len(), b["outline"].as_array().unwrap().len());
    }
    assert!(all_blocks.len() >= blocks.len(), "{all_summary}");
}

// Since round U2b (`PARCEL-39`, 20.32) the book holds the zoned blocks of open land, and
// `--zoned-blocks` (round U1) is a no-op alias: the land north of the street zoned whole is one
// block row of open land, not parted, with the outline of the maker of zoned blocks from nothing
// on the book's lines, and its free parcels are that block's cut.
#[test]
fn the_parcels_query_lists_the_books_zoned_block_of_open_land() {
    let dir = scratch("zoned_blocks");
    let spec = SceneSpec::parse(
        r#"{"v": 1, "streets": [{"points": [[-120, 0], [120, 0]]}], "packs": ["test"],
        "ops": [{"op": "zone", "value": "residential_low", "block": [-60, 12]}]}"#,
    )
    .unwrap();
    let (entries, _) = load_packs(&spec.packs, &dir).unwrap();
    let mut built = build(&spec, &dir, &entries).unwrap();
    let (rows, summary) = query::parcels::parcels(&mut built.core, None, false);
    let blocks: Vec<&serde_json::Value> = rows.iter().filter(|r| r["kind"] == "block").collect();
    assert_eq!(blocks.len(), 1, "{summary}");
    assert_eq!(blocks[0]["parted"], false);
    assert!(blocks[0]["land"].get("large").is_some(), "{}", blocks[0]["land"]);
    let book = &built.core.parcels;
    let land: Vec<_> = book.built().taken_iter().flat_map(|(_, l)| l.iter().cloned()).collect();
    let made = book.store().zoned_blocks(book.lines(), &land);
    assert_eq!(made.blocks.len(), 1);
    let key = blocks[0]["block"].as_u64().unwrap();
    assert_eq!(made.blocks[0].input.key, key);
    assert_eq!(book.block(key), Some(&made.blocks[0]), "the maker's block from nothing");
    let free = rows.iter().filter(|r| r["kind"] == "free" && r["block"] == key).count();
    assert!(free > 0 && summary["free_parcels"] == free, "{summary}");
}

// `PARCEL-09` round F4 (step 5): the zoning tool driven as a player drives it: a drag of houses
// along the street's north curb, its words and numbers; the hover there takes the same run; a
// press far from the street takes nothing and says so; undo and redo of the drag; only the marked
// stretch is parcelled and drawn.
#[test]
fn a_scene_drags_the_zoning_tool_as_a_player() {
    let dir = scratch("drag");
    let spec = SceneSpec::parse(
        r#"{"v": 1, "streets": [{"points": [[-120, 0], [120, 0]]}], "packs": ["test"],
        "ops": [{"op": "hover", "at": [60, 3]},
                {"op": "drag", "value": "residential_low", "points": [[-100, 3], [-40, 3], [40, 3], [100, 3]]},
                {"op": "drag", "value": "residential_low", "points": [[-100, 300], [100, 300]]},
                {"op": "undo"},
                {"op": "redo"}]}"#,
    )
    .unwrap();
    let (entries, _) = load_packs(&spec.packs, &dir).unwrap();
    let built = build(&spec, &dir, &entries).unwrap();
    let stage = &built.stage;
    let (hover, drag, far, undo, redo) = (&stage[0], &stage[1], &stage[2], &stage[3], &stage[4]);
    assert_eq!(hover["found"], true, "{hover}");
    assert!(hover["run_m"].as_f64() > Some(200.0), "the run is the street's whole side: {hover}");
    assert_eq!((drag["active"].clone(), drag["written"].clone()), (true.into(), 1.into()), "{drag}");
    assert!(drag["length_m"].as_f64() > Some(190.0), "{drag}");
    let parcels = drag["parcels"].as_u64().unwrap();
    assert!(parcels >= 4 && drag["line"].as_str().unwrap().contains(&format!("{parcels} parcels")), "{drag}");
    let book = &drag["book"];
    assert_eq!((book["lines"].clone(), book["stray"].clone()), (1.into(), 0.into()), "{book}");
    assert!(book["curb_lines"].as_u64() >= Some(1) && book["free"]["residential_low"].as_u64() >= Some(parcels), "{book}");
    assert_eq!(far["active"], false, "{far}");
    assert_eq!(far["reason"], crate::nodes::sim::paint::words::NO_STREET);
    assert_eq!(undo["done"], true);
    assert_eq!((undo["book"]["lines"].clone(), undo["book"]["curb_lines"].clone()), (0.into(), 0.into()), "{undo}");
    assert_eq!(redo["book"], drag["book"], "the redo gives the drag's book back");
}

// Round X2: `"joined": true` builds the row house (`test:setback` holds it) on the joined plot
// growth gives it, where a single parcel of the same land refuses it.
#[test]
fn a_scene_builds_a_row_house_on_a_joined_plot() {
    let dir = scratch("joined");
    let spec = SceneSpec::parse(
        r#"{"v": 1, "streets": [{"points": [[-120, 0], [120, 0]]}], "packs": ["test:setback"],
        "ops": [{"op": "zone", "value": "residential_medium", "block": [-60, 40]},
                {"op": "zone", "value": "residential_medium", "block": [60, 40]}]}"#,
    )
    .unwrap();
    let (entries, _) = load_packs(&spec.packs, &dir).unwrap();
    let mut built = build(&spec, &dir, &entries).unwrap();
    let (rows, _) = query::run(&mut built.core, &built.clock, "parcels", false, None).unwrap();
    let keys: Vec<u64> = rows
        .iter()
        .filter(|r| r["kind"] == "free" && r["land_use"] == "residential_medium")
        .filter_map(|r| r["parcel"].as_u64())
        .collect();
    assert!(!keys.is_empty(), "zoned parcels");
    let row_house = "kuopio-test:building.residential.rowhouse_1";
    let place = |built: &mut super::scene::Built, key: u64, joined: bool| {
        let mut report = Vec::new();
        let op = json!({"op": "place_parcel", "asset": row_house, "parcel": key, "joined": joined});
        stage::Stage { core: &mut built.core, lots: &[], clock: &mut built.clock, report: &mut report }
            .apply(&[op])
            .unwrap();
        report.remove(0)
    };
    // the first free parcel whose joined plot holds the row house
    let (key, joined) = keys
        .iter()
        .find_map(|&key| {
            let row = place(&mut built, key, true);
            (row["verdict"] == "built").then_some((key, row))
        })
        .expect("a joined plot holds the row house");
    assert!(joined["parcels"].as_u64() > Some(1), "{joined}");
    assert_eq!(joined["parcel"].as_u64(), Some(key));
    // alone, a parcel of the same land does not hold it
    let single = keys.iter().filter(|&&k| k != key).find_map(|&k| {
        let row = place(&mut built, k, false);
        (row["verdict"] == "refused").then_some(row)
    });
    assert!(single.is_some(), "a single parcel refuses the row house");
    assert!(stage::check(&[json!({"op": "place_parcel", "asset": row_house, "at": [0, 20], "joined": 1})]).is_err());
}


// Round NP1: the lot query says why a free parcel takes no building. On a street zoned for
// industry each free parcel's row names its plot's parcels; a factory that fits no parcel alone
// and whose parcel names no plot of the block's order (`noplot`) carries the refusing step with
// what the parcel offers below the want and the block's pick; and the summary lists every joined
// plot of the block with its verdict, the picked one among them. Since round NP2 each plot of
// the order is named by a parcel of its own, so the street is short. Since round UN2
// (`PARCEL-42`) the industry grain is sized for the largest factory, so every industry parcel
// of this street holds a factory alone; the street is zoned for row houses, which take joined
// plots of the houses' parcels: the row house's refused parcel and its block's pick.
#[test]
fn the_lot_query_says_why_a_free_parcel_is_refused() {
    let dir = scratch("causes");
    let spec = SceneSpec::parse(
        r#"{"v": 1, "streets": [{"points": [[-70, 0], [70, 0]]}], "packs": ["test:setback"],
        "ops": [{"op": "zone", "value": "residential_medium", "block": [-30, 40]}]}"#,
    )
    .unwrap();
    let (entries, _) = load_packs(&spec.packs, &dir).unwrap();
    let mut built = build(&spec, &dir, &entries).unwrap();
    let (rows, summary) = query::run(&mut built.core, &built.clock, "lots", false, None).unwrap();
    let row_house = "kuopio-test:building.residential.rowhouse_1";
    let rows: Vec<_> = rows.iter().filter(|r| r["asset"] == row_house).collect();
    assert!(!rows.is_empty(), "{summary}");
    for row in &rows {
        assert_eq!(row["parcels"][0], row["lot"], "{row}");
        assert_eq!(row["verdict"] == "ok", row.get("cause").is_none(), "{row}");
    }
    let refused = rows.iter().find(|r| r["verdict"] == "noplot").expect("a parcel too small alone");
    let (cause, fit) = (&refused["cause"], &refused["cause"]["fit"]);
    assert!(cause["step"].as_str().is_some_and(|s| s.starts_with("alone_")), "{refused}");
    // the row house's plot is generated: the parcel alone fails its fit along one street
    assert!(fit["street_widest_mm"].as_i64() < cause["want_mm"][0].as_i64(), "{refused}");
    assert!(fit["area_m2"].as_f64() > Some(0.0) && fit["runs"].is_array(), "{refused}");
    let joins = summary["joins"].as_array().unwrap();
    let picked = (joins.iter())
        .find(|j| j["asset"] == row_house && j["picked"] == true)
        .expect("the block's picked joined plot");
    assert!(picked["parcels"].as_array().is_some_and(|p| p.len() > 1), "{picked}");
    assert_eq!(picked["fits"], true, "{picked}");
    assert_eq!((picked["order"].as_u64(), &picked["name"]), (Some(0), &picked["parcels"][0]));
    // the row of the plot's first parcel is read on that plot, with its verdict
    let first = (rows.iter()).find(|r| r["parcels"] == picked["parcels"]).expect("its row");
    assert_eq!(first["verdict"], picked["verdict"], "{first}");
    assert_eq!(cause["pick"], picked["parcels"], "{refused}");
}

// The record of `PARCEL-35` round NP2 on a saved town, by counters, no timing: the save
// `$NP2_DUMP` loaded with the packs `$NP2_PACKS` as `scene` loads it, then the site solves of an
// hour's growth scan and of the next hour's on the same land, and the candidates each offers on
// free land. Run by hand on the branch point and the branch:
// `NP2_DUMP=$ARTIFACTS/dump.sqlite NP2_PACKS=$ARTIFACTS/mods $TEST_BINARY ...next_plot_save_record
// --exact --ignored --nocapture`.
#[test]
#[ignore = "record of PARCEL-35 round NP2"]
fn next_plot_save_record() {
    use crate::simulation::buildings::allocator::{BuildingSiteEnvironment, LandKind};
    use crate::simulation::economy::demand::DemandSpawnCandidate;
    let (Ok(dump), Ok(packs)) = (std::env::var("NP2_DUMP"), std::env::var("NP2_PACKS")) else {
        return;
    };
    let dir = scratch("np2-record");
    let spec = json!({"v": 1, "save": dump, "packs": [packs]}).to_string();
    let spec = SceneSpec::parse(&spec).unwrap();
    let (entries, _) = load_packs(&spec.packs, &dir).unwrap();
    let core = &mut build(&spec, &dir, &entries).unwrap().core;
    core.adopt_book_and_seal_take();
    core.transit_network.roadbed.compile_dirty(&core.region_graph);
    let catalog = core.demand.shared_runtime_catalog();
    let hour = || {
        let solves = core.allocator.site_feasibility_solve_count();
        let found = core.allocator.collect_demand_spawn_candidates_by_use(
            core.config.zone_cell_m,
            &core.zone_profiles,
            &core.region_graph,
            &catalog,
            &[],
            BuildingSiteEnvironment {
                road_surface: &core.transit_network.roadbed,
                terrain: &core.heightmap,
                parcels: Some(&core.parcels),
            },
        );
        let on_free = |c: &Vec<DemandSpawnCandidate>| {
            let free = |c: &&DemandSpawnCandidate| {
                matches!(c.action.parcel_id.kind(), LandKind::Free(_))
            };
            c.iter().filter(free).count()
        };
        let offered = [&found.residential, &found.commercial, &found.industrial].map(on_free);
        (core.allocator.site_feasibility_solve_count() - solves, offered)
    };
    let (first, next) = (hour(), hour());
    eprintln!(
        "NP2R user_town: site solves and candidates on free land (r, c, i), first scan \
         {first:?}, next scan {next:?}"
    );
}

// Round P77-A's measurement: the split tree of one painted block of a save with what the
// picking rule reads of each node for one asset, and the walk of the asset's plots
// (`BuildingAllocator::plot_tree_report`), printed. The save and the packs lie outside the
// repository: `PLOT_TREE_SAVE`, `PLOT_TREE_PACKS` (a folder), `PLOT_TREE_BLOCK` (a block key),
// `PLOT_TREE_ASSET` (a qualified id) and, optionally, `PLOT_TREE_BULLDOZE` (building indices,
// comma-separated) name them.
#[test]
#[ignore = "reads a save named by PLOT_TREE_SAVE"]
fn plot_tree_report_of_a_save() {
    let var = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"));
    let cwd = std::env::current_dir().unwrap();
    let save = PathBuf::from(var("PLOT_TREE_SAVE"));
    let (entries, _) = load_packs(&[var("PLOT_TREE_PACKS")], &cwd).unwrap();
    let mut core = query::load_save(&save, &entries).unwrap();
    let mut clock = query::save_clock(&save);
    let mut bulldoze: Vec<usize> = (std::env::var("PLOT_TREE_BULLDOZE").unwrap_or_default())
        .split(',')
        .filter_map(|i| i.trim().parse().ok())
        .collect();
    // highest first, so each index names the building it named in the save
    bulldoze.sort_unstable_by(|a, b| b.cmp(a));
    let ops: Vec<serde_json::Value> = bulldoze.iter().map(|i| format!("bulldoze:{i}").into()).collect();
    let mut report = Vec::new();
    stage::Stage { core: &mut core, lots: &[], clock: &mut clock, report: &mut report }.apply(&ops).unwrap();
    let block: u64 = var("PLOT_TREE_BLOCK").parse().unwrap();
    let asset = var("PLOT_TREE_ASSET");
    let mut lines = 0;
    for land_use in crate::simulation::parcels::land_use::LandUse::ALL {
        let rows = core.allocator.plot_tree_report(&core.parcels, &core.region_graph, (block, land_use, &asset));
        if rows.len() > 1 {
            eprintln!("P77 land_use={}", stage::land_use_name(land_use));
            rows.iter().for_each(|row| eprintln!("P77 {row}"));
            lines += rows.len();
        }
    }
    assert!(lines > 0, "no tree of block {block} for {asset}");
}

// Round P77-L4's acceptance (`PARCEL-77`, the least land): on the save of
// `plot_tree_report_of_a_save` (the same variables), the lot query's joined rows of the block
// for the asset (`join_verdicts`: the land each plot offers, the one offered), the growth scan's
// candidates of the asset on the block, and the first of them landed: its built parcel's area
// and the block's free parcels' areas after, then the building bulldozed and the free cut
// compared with the one before.
#[test]
#[ignore = "reads a save named by PLOT_TREE_SAVE"]
fn least_land_landing_of_a_save() {
    use crate::simulation::buildings::allocator::{BuildingSiteEnvironment, LandKind};
    use crate::simulation::parcels::geom::twice_area;
    let var = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"));
    let cwd = std::env::current_dir().unwrap();
    let save = PathBuf::from(var("PLOT_TREE_SAVE"));
    let (entries, _) = load_packs(&[var("PLOT_TREE_PACKS")], &cwd).unwrap();
    let mut core = query::load_save(&save, &entries).unwrap();
    let mut clock = query::save_clock(&save);
    let mut bulldoze: Vec<usize> = (std::env::var("PLOT_TREE_BULLDOZE").unwrap_or_default())
        .split(',')
        .filter_map(|i| i.trim().parse().ok())
        .collect();
    bulldoze.sort_unstable_by(|a, b| b.cmp(a));
    let ops: Vec<serde_json::Value> = bulldoze.iter().map(|i| format!("bulldoze:{i}").into()).collect();
    let mut report = Vec::new();
    stage::Stage { core: &mut core, lots: &[], clock: &mut clock, report: &mut report }.apply(&ops).unwrap();
    core.adopt_book_and_seal_take();
    core.transit_network.roadbed.compile_dirty(&core.region_graph);
    let block: u64 = var("PLOT_TREE_BLOCK").parse().unwrap();
    let asset = var("PLOT_TREE_ASSET");
    let m2 = |twice: i128| (twice as f64 / 2.0e5).round() / 10.0;
    let free = |core: &crate::nodes::sim::core::SimCore| -> Vec<(f64, Vec<[i64; 2]>)> {
        (core.parcels.free_block(block).map(|e| e.free_parcels().to_vec()).unwrap_or_default())
            .into_iter()
            .map(|p| (m2(twice_area(&p.polygon)), p.polygon))
            .collect()
    };
    let before = free(&core);
    eprintln!("P77L4 free before {:?}", before.iter().map(|p| p.0).collect::<Vec<_>>());
    let catalog = core.demand.shared_runtime_catalog();
    let env = BuildingSiteEnvironment {
        road_surface: &core.transit_network.roadbed,
        terrain: &core.heightmap,
        parcels: Some(&core.parcels),
    };
    let joins = core.allocator.join_verdicts(core.config.zone_cell_m, &core.zone_profiles, &core.region_graph, &catalog, env);
    for j in joins.iter().filter(|j| j.block == block && j.asset == asset) {
        eprintln!(
            "P77L4 join order={:?} parcels={} land_m2={:.1} lot={} offered={} verdict={:?}",
            j.order, j.parcels.len(), j.land_twice_mm2 as f64 / 2.0e6, j.lot, j.offered, j.refusal
        );
    }
    let found = core.allocator.collect_demand_spawn_candidates_by_use(
        core.config.zone_cell_m,
        &core.zone_profiles,
        &core.region_graph,
        &catalog,
        &[],
        env,
    );
    let mine: Vec<_> = [&found.residential, &found.commercial, &found.industrial]
        .into_iter()
        .flatten()
        .filter(|c| c.action.asset_id == asset)
        .filter(|c| match c.action.parcel_id.kind() {
            LandKind::Free(key) => core.parcels.free_parcel(key).is_some_and(|f| f.block == block),
            _ => false,
        })
        .map(|c| c.action.clone())
        .collect();
    eprintln!("P77L4 candidates on the block {}", mine.len());
    let action = mine.first().expect("a candidate of the asset on the block");
    let land = core.parcels.land_counters();
    let idx = core
        .allocator
        .execute_parcel_spawn(
            &mut core.parcels,
            action,
            Some(action.parcel_id.raw()),
            core.config.zone_cell_m,
            &core.zone_profiles,
            &core.region_graph,
            &core.transit_network.roadbed,
            &core.heightmap,
            core.demand.runtime_catalog(),
            core.demand.runtime_tuning(),
        )
        .expect("the landing");
    core.rebuild_building_entrances_internal();
    core.prepare_site_queries();
    core.publish_pending_building_site_changes();
    core.complete_construction_site(idx);
    core.adopt_book_and_seal_take();
    let now = core.parcels.land_counters();
    let LandKind::Built(id) = core.allocator.buildings[idx].parcel_id.kind() else {
        panic!("a building on a built parcel");
    };
    let built = m2(twice_area(&core.parcels.built().get(id).unwrap().polygon));
    let after: Vec<f64> = free(&core).iter().map(|p| p.0).collect();
    eprintln!(
        "P77L4 landed built_m2={built} lots={} joined_lots={} kept_lots={} lots_refused={} free after {after:?}",
        now.lots - land.lots,
        now.joined_lots - land.joined_lots,
        now.kept_lots - land.kept_lots,
        now.lots_refused - land.lots_refused,
    );
    assert!(core.bulldoze_building(idx));
    core.adopt_book_and_seal_take();
    eprintln!("P77L4 bulldozed: free cut back {}", free(&core) == before);
}

// Round P80-L1 (`PARCEL-80`, `docs/parcels.md` 3.9): the outer street corners the block maker
// marks on the painted blocks of a save (`CORNER_MARKS_SAVE`, packs `CORNER_MARKS_PACKS`). Per painted block
// its distinct marks, on the world lattice, as its cuts' copies carry them (a copy holds every
// vertex of its block, so each carries all of the block's marks); and per copy the marks on its
// street: the rounding's edges and the edge before and after it street edges of one side of the
// copy. The save is then written to `CORNER_MARKS_RESAVE` and loaded again: the marks are the same, as
// they are made with the blocks and not saved.
#[test]
#[ignore = "round P80-L1: reads a save named by CORNER_MARKS_SAVE"]
fn corner_marks_of_a_save() {
    use crate::nodes::sim::core::SimCore;
    use crate::simulation::parcels::types::{Block, EdgeKind, NO_SIDE, Point};
    let var = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"));
    let cwd = std::env::current_dir().unwrap();
    let (entries, _) = load_packs(&[var("CORNER_MARKS_PACKS")], &cwd).unwrap();
    // whether the mark `[f, l]` of `c` lies on its street
    let on_street = |c: &Block, [f, l]: [u32; 2]| {
        let n = c.outline().len();
        let side = c.edge_sides()[f as usize];
        let mut e = (f as usize + n - 1) % n;
        loop {
            if c.edge_kinds()[e] != EdgeKind::Street || c.edge_sides()[e] != side {
                return false;
            }
            if e == l as usize {
                return side != NO_SIDE;
            }
            e = (e + 1) % n;
        }
    };
    let marks = |core: &SimCore| {
        let (mut all, mut street): (Vec<(u64, [Point; 2])>, Vec<String>) = (Vec::new(), Vec::new());
        for (key, entry) in core.parcels.painted_blocks() {
            let o = entry.origin;
            let mut mine: Vec<[Point; 2]> = Vec::new();
            for rec in &entry.cut.cuts {
                let c = &rec.copy;
                for (&m, points) in c.corners().iter().zip(c.corner_points()) {
                    let w = points.map(|p| [p[0] + o[0], p[1] + o[1]]);
                    if !mine.contains(&w) {
                        mine.push(w);
                    }
                    if on_street(c, m) {
                        street.push(format!("block={key} cut={:?} at={w:?}", rec.cut.least()));
                    }
                }
            }
            all.extend(mine.into_iter().map(|w| (key, w)));
        }
        all.sort_unstable();
        (all, street)
    };
    let mut core = query::load_save(&PathBuf::from(var("CORNER_MARKS_SAVE")), &entries).unwrap();
    core.adopt_book_and_seal_take();
    let (all, street) = marks(&core);
    eprintln!(
        "MARKS painted_blocks={} marks={} on_street={}",
        core.parcels.painted_block_count(),
        all.len(),
        street.len()
    );
    all.iter().for_each(|(key, w)| eprintln!("MARKS mark block={key} at={w:?}"));
    street.iter().for_each(|line| eprintln!("MARKS street {line}"));
    let resave = PathBuf::from(var("CORNER_MARKS_RESAVE"));
    scene::save(&mut core, &resave).unwrap();
    let mut again = query::load_save(&resave, &entries).unwrap();
    again.adopt_book_and_seal_take();
    assert_eq!(marks(&again), (all, street), "the marks after a save and a load");
    eprintln!("MARKS the same after a save and a load");
}

// ECON-52: on a saved city, the sweep's counts of the families waiting for a better home and of
// the homes that meet them equal a walk over every household with the housing review's own test
// and over every building.
#[test]
#[ignore = "reads a save named by HOME_LEVEL_SAVE"]
fn home_level_counts_of_a_save() {
    use crate::simulation::economy::households::{
        HomeLevelTerms, household_is_housed, household_reserve_days,
    };
    let save = PathBuf::from(std::env::var("HOME_LEVEL_SAVE").expect("HOME_LEVEL_SAVE"));
    let packs = query::save_packs(&args(&[]), &save).unwrap();
    let (entries, _) = super::packs::load_packs(&packs, Path::new(".")).unwrap();
    let core = query::load_save(&save, &entries).unwrap();
    let policy = &core.fiscal_policy;
    let [last, now] =
        (core.demand).home_level_counts_for_test(&core.allocator, &core.households, policy);
    let catalog = core.demand.runtime_catalog();
    let tuning = core.demand.runtime_tuning();
    let terms = HomeLevelTerms::new(catalog, tuning, policy);
    let [mut waiting, mut passing_alone, mut free, mut building] = [[0_u32; 2]; 4];
    let mut housed = 0_u32;
    for family in &core.households.households {
        if family.member_count == 0 || !household_is_housed(family, &core.allocator) {
            continue;
        }
        housed += 1;
        let reserve_days = household_reserve_days(catalog, tuning, family);
        for level in [2, 3] {
            let home = &core.allocator.buildings[family.home_building_id];
            if home.level == level - 1 && terms.qualifies(family, reserve_days, level) {
                let shared = core.allocator.household_capacity(family.home_building_id) > 1;
                let counts = if shared { &mut waiting } else { &mut passing_alone };
                counts[usize::from(level) - 2] += 1;
            }
        }
    }
    for (index, home) in core.allocator.buildings.iter().enumerate() {
        if !(2..=3).contains(&home.level) || home.broken || home.economy_broken || home.is_deserted {
            continue;
        }
        let level = usize::from(home.level) - 2;
        if home.is_under_construction() {
            building[level] += core.allocator.registry.household_capacity(&home.asset_id);
        } else {
            let homes = core.allocator.household_capacity(index);
            free[level] += homes.saturating_sub(home.occupancy);
        }
    }
    eprintln!(
        "HOME_LEVELS housed={housed} recount waiting={waiting:?} free={free:?} \
         building={building:?} in homes of one={passing_alone:?}; last sweep {last:?}"
    );
    assert_eq!((now.waiting, now.free, now.building), (waiting, free, building));
}
