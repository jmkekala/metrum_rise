// SPDX-License-Identifier: GPL-3.0-or-later

//! The command-line tool's argument and JSON layer, and its operations against the editor's
//! shared functions, on a small pack written to a temporary folder.

use super::*;
use crate::assets::authoring::model_draft::fixtures::glb;
use serde_json::{Value, json};
use std::path::Path;

// A one-part asset on a 4 x 3 lot: a 20 x 10 x 6 m block at z -5, the entrance, a 6 m car
// Driveway at x 10 with a yard to it, two spots by the gate, a loading bay with no freight gate.
const MANIFEST: &str = r#"asset_id = "building.residential.cli_fixture"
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
struct Fixture {
    root: std::path::PathBuf,
}

impl Fixture {
    fn new(tag: &str) -> Self {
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

    fn dir(&self) -> std::path::PathBuf {
        self.root.join("pack/assets/building.residential.cli_fixture")
    }

    fn run(&self, args: &[&str]) -> Result<(String, i32), String> {
        let mut all: Vec<String> = vec![args[0].to_owned(), self.dir().to_string_lossy().into_owned()];
        all.extend(args[1..].iter().map(|a| (*a).to_owned()));
        execute(&all)
    }

    fn manifest(&self) -> String {
        std::fs::read_to_string(self.dir().join("asset.toml")).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|a| (*a).to_owned()).collect()
}

#[test]
fn arguments_split_into_positionals_values_and_switches() {
    assert_eq!(split_words("move-anchor 'truck gate' 1 \"a b\" ''").unwrap(), ["move-anchor", "truck gate", "1", "a b", ""]);
    assert!(split_words("x 'open").is_err());
    let parsed = Args::parse(&args(&["move-anchor", "dir", "gate", "-2.5", "15", "--carry", "dock", "--carry", "p1", "--json", "--at", "1", "-2"])).unwrap();
    assert_eq!(parsed.positional, ["move-anchor", "dir", "gate", "-2.5", "15"]);
    assert_eq!(parsed.all("--carry"), ["dock", "p1"]);
    assert_eq!(parsed.value("--at"), Some("1 -2"));
    assert!(parsed.switch("--json") && !parsed.switch("--check"));
    assert!(Args::parse(&args(&["plan", "dir", "--out"])).unwrap_err().contains("needs a value"));
    assert!(parsed.known(&["--carry"]).unwrap_err().contains("--at"));
    assert!(parse_number("nan", "x").is_err() && parse_number("1e400", "x").is_err());
}

#[test]
fn check_reports_the_editors_entries_as_json_with_its_exit_status() {
    let fixture = Fixture::new("check");
    let (text, status) = fixture.run(&["check", "--json"]).unwrap();
    let report: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(report["asset"], "clitest:building.residential.cli_fixture");
    // The loading bay has no freight gate: the access list's note, never an issue.
    assert_eq!(report["notes"][0]["message"], "Note: unused: no freight Driveway");
    assert_eq!(report["bounds"][0], json!([-10.0, 0.0, -5.0, 10.0, 6.0, 5.0]));
    assert_eq!(report["verdict"], if report["issues"].as_array().unwrap().is_empty() { "ready" } else { "blocked" });
    assert_eq!(status, i32::from(report["verdict"] == "blocked"));
    assert!(report["elapsed_ms"].as_f64().is_some());
    // The same entries as the editor's shared function over the same document.
    let asset = Asset::open(&fixture.dir()).unwrap();
    let shared = crate::assets::authoring::export_issues::export_issues(
        &asset.state,
        serde_json::from_value(
            crate::assets::authoring::inspect(&asset.params().to_string(), None)["issues"].clone(),
        )
        .unwrap(),
        &asset.lot_params(),
        &asset.part_bounds,
        &document::image_signature,
    );
    assert_eq!(report["warnings"], json!(shared.warnings));
    assert_eq!(report["notes"], json!(shared.notes));
    // Moved onto the block, the spot is rejected: the check blocks export and names the wall.
    fixture.run(&["set-anchor", "p1", "--at", "4", "2"]).unwrap();
    let (text, status) = fixture.run(&["check", "--json"]).unwrap();
    let report: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(status, 1, "{text}");
    let message = report["issues"].as_array().unwrap().iter().find_map(|i| i["message"].as_str().filter(|m| m.starts_with("Parking - p1 is rejected: "))).unwrap_or_else(|| panic!("{text}"));
    assert!(!message.is_empty());
    let (text, _) = fixture.run(&["check"]).unwrap();
    assert!(text.contains("Blocks export") && text.contains("issue: Parking - p1 is rejected"), "{text}");
}

#[test]
fn unchanged_assets_round_trip_and_edits_write_the_editors_export() {
    let fixture = Fixture::new("round");
    let (text, status) = fixture.run(&["round-trip"]).unwrap();
    assert_eq!(status, 0, "{text}");
    // Move whole site: the shared rule's values, the gate along its edge only.
    let asset = Asset::open(&fixture.dir()).unwrap();
    let expected = crate::assets::authoring::site_move::move_site(asset.params(), &asset.part_bounds, -1.0, 0.0).unwrap();
    fixture.run(&["move-site", "-1", "0"]).unwrap();
    let moved = Asset::open(&fixture.dir()).unwrap();
    assert_eq!(moved.params()["anchors"][1]["position"], json!(expected.anchors[1].position.map(|v| v as f32)));
    assert_eq!(moved.params()["site_surfaces"][0]["vertices"][0], json!([5.0, -10.0]));
    // A refused move leaves the file alone.
    let before = fixture.manifest();
    let error = fixture.run(&["move-site", "0", "-6"]).unwrap_err();
    assert!(error.contains("outside the lot"), "{error}");
    assert_eq!(fixture.manifest(), before);
    // A dry run writes nothing.
    let (text, _) = fixture.run(&["set-lot", "5", "3", "--dry-run"]).unwrap();
    assert!(text.contains("+ lot_width_cells = 5") && fixture.manifest() == before);
    // ... and with --check it checks the edited document, not the file.
    let (text, status) = fixture.run(&["set-lot", "5", "3", "--dry-run", "--check"]).unwrap();
    assert!(text.contains("Ready to export") || text.contains("Blocks export"), "{text}");
    assert_eq!(fixture.manifest(), before);
    assert!(status <= 1);
    let (_, status) = fixture.run(&["round-trip"]).unwrap();
    assert_eq!(status, 0);
}

#[test]
fn the_yard_hedge_is_set_on_named_edges_and_removed() {
    let fixture = Fixture::new("hedge");
    fixture.run(&["yard-hedge", "medium", "back", "left"]).unwrap();
    let text = fixture.manifest();
    assert!(
        text.contains("[building.yard_hedge]\nhedge = \"clipped\"\nedges = [\"back\", \"left\"]"),
        "{text}"
    );
    fixture.run(&["yard-hedge", "clipped"]).unwrap();
    let text = fixture.manifest();
    assert!(
        text.contains("[building.yard_hedge]\nhedge = \"clipped\"\n") && !text.contains("edges ="),
        "{text}"
    );
    assert!(
        fixture
            .run(&["yard-hedge", "thick"])
            .unwrap_err()
            .contains("Unknown yard hedge")
    );
    assert!(
        fixture
            .run(&["yard-hedge", "clipped", "side"])
            .unwrap_err()
            .contains("Unknown lot edge")
    );
    fixture.run(&["yard-hedge", "none"]).unwrap();
    assert!(!fixture.manifest().contains("yard_hedge"));
    let (_, status) = fixture.run(&["round-trip"]).unwrap();
    assert_eq!(status, 0);
}

// The Colour schemes panel's Remove override (`BUILD-07` A3): a part deleted while a scheme's
// override names it no longer exports, so `remove-override` takes the override out of every
// scheme (or the one named) in the same batch.
#[test]
fn a_removed_part_takes_its_colour_overrides_with_it() {
    let fixture = Fixture::new("override");
    let dir = fixture.dir();
    std::fs::write(
        dir.join("block.glb"),
        glb(&json!({
            "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0}],
            "materials": [{"name": "brick"}],
            "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "material": 0}]}],
            "accessors": [{"count": 8, "min": [-10, 0, -5], "max": [10, 6, 5]}],
        })),
    )
    .unwrap();
    std::fs::create_dir_all(dir.join("colours")).unwrap();
    // A 1 x 1 PNG.
    std::fs::write(
        dir.join("colours/red.png"),
        b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x02\0\0\0\x90wS\xde\0\0\0\x0cIDATx\x9cc\xf8\xcf\xc0\0\0\x03\x01\x01\0\xc9\xfe\x92\xef\0\0\0\0IEND\xaeB`\x82",
    )
    .unwrap();
    let wall = "[[mesh_parts]]\nname = \"wall\"\nposition = [5, 0, -5]\nrotation_degrees = [0, 0, 0]\nscale = 1\npivot_offset = [0, 0, 0]\n\n[[mesh_parts.lods]]\nfile = \"block.glb\"\ndistance_min_m = 0\n\n[[anchors]]";
    let scheme = |id: &str| {
        format!(
            "\n[[building.appearance.schemes]]\nid = \"{id}\"\nname = \"{id}\"\n\n[[building.appearance.schemes.overrides]]\npart = \"block\"\nmaterials = [\"brick\"]\nalbedo = \"colours/red.png\"\n\n[[building.appearance.schemes.overrides]]\npart = \"wall\"\nmaterials = [\"brick\"]\nalbedo = \"colours/red.png\"\n"
        )
    };
    let manifest = fixture.manifest().replacen("[[anchors]]", wall, 1)
        + "\n[building.appearance]\ndefault_scheme = \"a\"\n"
        + &scheme("a")
        + &scheme("b");
    std::fs::write(dir.join("asset.toml"), manifest).unwrap();
    let overrides = |fixture: &Fixture, scheme: usize| -> Vec<Value> {
        let asset = Asset::open(&fixture.dir()).unwrap();
        let entries = asset.params()["appearance"]["schemes"][scheme]["overrides"].as_array().unwrap().clone();
        entries.iter().map(|o| o["part"].clone()).collect()
    };
    // Deleting the part alone leaves the overrides naming it: the edit would not export.
    assert!(fixture.run(&["remove", "part", "wall"]).unwrap_err().contains("targets missing part wall"));
    assert!(fixture.run(&["remove-override", "tower"]).unwrap_err().contains("No material override"));
    assert!(fixture.run(&["remove-override", "wall", "--scheme", "c"]).unwrap_err().contains("No colour scheme"));
    fixture.run(&["remove-override", "wall", "--scheme", "b", "--dry-run"]).unwrap();
    assert_eq!(overrides(&fixture, 1), [json!("block"), json!("wall")]);
    let batch = fixture.root.join("edits.txt");
    std::fs::write(&batch, "remove-override wall\nremove part wall\n").unwrap();
    let (text, status) = fixture.run(&["batch", batch.to_str().unwrap()]).unwrap();
    assert_eq!(status, 0, "{text}");
    assert_eq!(overrides(&fixture, 0), [json!("block")]);
    assert_eq!(overrides(&fixture, 1), [json!("block")]);
    assert!(!fixture.manifest().contains("name = \"wall\""));
}

#[test]
fn surfaces_setbacks_and_routes_follow_the_editors_commands() {
    let fixture = Fixture::new("ops");
    fixture.run(&["add-surface", "concrete", "-6", "5", "-4", "15", "--name", "walk", "--setback"]).unwrap();
    let text = fixture.manifest();
    assert!(text.contains("name = \"walk\"\nsetback = true\nvertices = [[-6, 5], [-4, 5], [-4, 15], [-6, 15]]"), "{text}");
    assert!(fixture.run(&["add-surface", "concrete", "-6", "5", "-4", "15", "--name", "walk"]).unwrap_err().contains("already in use"));
    fixture.run(&["setback", "walk", "off"]).unwrap();
    assert!(!fixture.manifest().contains("setback = true"));
    fixture.run(&["set-vertex", "yard", "1", "20", "-9"]).unwrap();
    assert!(fixture.manifest().contains("[[6, -10], [20, -9], [20, 15], [6, 15]]"));
    assert!(fixture.run(&["set-vertex", "yard", "1", "-30", "-9"]).unwrap_err().contains("inside the lot"));
    // Waypoints and the stand, as the route panel writes them; an arc through `route_arc` from
    // a freight gate.
    fixture.run(&["set-anchor", "gate", "--class", "freight"]).unwrap();
    fixture.run(&["route", "dock", "add", "10", "5"]).unwrap();
    fixture.run(&["route", "dock", "stand", "tail_in"]).unwrap();
    let asset = Asset::open(&fixture.dir()).unwrap();
    let index = ops::find(asset.params(), "anchors", "dock").unwrap();
    let (at, arc) = crate::simulation::parking::validation::route_arc(&asset.params().clone(), index, true, None, 6.0, 90.0, true).unwrap();
    fixture.run(&["route", "dock", "arc", "--radius", "6", "--angle", "90", "--side", "left"]).unwrap();
    let after = Asset::open(&fixture.dir()).unwrap();
    let route = after.params()["anchors"][index]["route_in"].as_array().unwrap().clone();
    assert_eq!(route.len(), 1 + arc.len());
    let mm = |v: f32| (f64::from(v) * 10_000.0).round() / 10_000.0;
    assert_eq!(route[at], json!([mm(arc[0][0]) as f32, mm(arc[0][1]) as f32]));
    assert!(fixture.manifest().contains("stand = \"tail_in\""));
    fixture.run(&["route", "dock", "clear"]).unwrap();
    assert!(!fixture.manifest().contains("route_in"));
    assert!(fixture.run(&["route", "dock", "add", "--way", "out", "1", "2"]).unwrap_err().contains("exit Driveway"));
    assert!(fixture.run(&["route", "p1", "stand", "tail_in"]).unwrap_err().contains("only a way in"));
}

// `TOOLS-53`: a spot in the yard's corner is rejected along the automatic route; `route
// propose` gives it its own, prints it as route lines and the check accepts it.
#[test]
fn a_rejected_spot_gets_a_proposed_route_as_route_lines() {
    let fixture = Fixture::new("propose");
    let error = fixture.run(&["route", "p1", "propose"]).unwrap_err();
    assert!(error.contains("accepted along the automatic route (straight)"), "{error}");
    fixture.run(&["set-anchor", "p1", "--at", "18.5", "-2"]).unwrap();
    assert_eq!(fixture.run(&["check"]).unwrap().1, 1);
    let before = fixture.manifest();
    let (text, status) = fixture.run(&["route", "p1", "propose", "--dry-run", "--check"]).unwrap();
    assert_eq!((status, fixture.manifest() == before), (0, true), "{text}");
    let lines: Vec<&str> = text.lines().filter(|l| l.starts_with("route p1 ")).collect();
    assert!(lines.len() >= 2 && lines[0] == "route p1 clear", "{text}");
    assert!(text.contains("proposed a route for p1 from Driveway 'gate'"), "{text}");
    // The printed lines, as a batch, write what the command writes.
    let copy = Fixture::new("propose-lines");
    copy.run(&["set-anchor", "p1", "--at", "18.5", "-2"]).unwrap();
    let file = copy.root.join("lines.txt");
    std::fs::write(&file, lines.join("\n")).unwrap();
    copy.run(&["batch", &file.to_string_lossy()]).unwrap();
    fixture.run(&["route", "p1", "propose"]).unwrap();
    assert_eq!(fixture.manifest(), copy.manifest());
    assert!(fixture.manifest().contains("route_in"));
    assert_eq!(fixture.run(&["check"]).unwrap().1, 0);
}

#[test]
fn a_gate_slides_along_the_frontage_and_carries_a_route() {
    let fixture = Fixture::new("gate");
    fixture.run(&["route", "dock", "add", "10", "5"]).unwrap();
    // Asked off the edge, the Driveway lands on it; its offset carries the dock's waypoint.
    let (text, _) = fixture.run(&["move-anchor", "gate", "12", "9", "--carry-route", "dock"]).unwrap();
    assert!(text.contains("moved by 2 m, 0 m"), "{text}");
    let asset = Asset::open(&fixture.dir()).unwrap();
    assert_eq!(asset.params()["anchors"][1]["position"], json!([12.0, 0.0, 15.0]));
    assert_eq!(asset.params()["anchors"][3]["route_in"], json!([[12.0, 5.0]]));
    assert_eq!(asset.params()["anchors"][3]["position"], json!([15.0, 0.0, -4.0]));
    // A spot that would leave the lot is refused by name.
    assert!(fixture.run(&["move-anchor", "p1", "19", "2"]).unwrap_err().contains("parking 'p1' would leave the lot"));
}

// A part turned a quarter (`BUILD-07`'s 2 x 2 houses): the entrance carried with it stays on the
// same wall and faces the turned way; a turn whose box would leave the lot, or a carried
// Driveway, is refused and changes nothing.
#[test]
fn a_part_turns_and_carries_its_entrance() {
    let fixture = Fixture::new("part");
    let (said, _) = fixture.run(&["part", "block", "--yaw", "88", "--carry", "main"]).unwrap();
    assert!(said.contains("yaw 90"), "{said}");
    let asset = Asset::open(&fixture.dir()).unwrap();
    assert_eq!(asset.params()["mesh_parts"][0]["rotation_degrees"], json!([0.0, 90.0, 0.0]));
    // (0, 5.5) from the part's position turns to (5.5, 0); +z turns to +x.
    assert_eq!(asset.params()["anchors"][0]["position"], json!([0.5, 0.0, -5.0]));
    assert_eq!(asset.params()["anchors"][0]["forward"], json!([1.0, 0.0, 0.0]));
    assert_eq!(fixture.run(&["round-trip"]).unwrap().1, 0);
    let before = fixture.manifest();
    let refusal = fixture.run(&["part", "block", "--at", "-5", "-10"]).unwrap_err();
    assert!(refusal.contains("mesh part 'block' would leave the lot"), "{refusal}");
    let refusal = fixture.run(&["part", "#0", "--yaw", "0", "--carry", "gate"]).unwrap_err();
    assert!(refusal.contains("stays on its street edge"), "{refusal}");
    assert_eq!(fixture.manifest(), before);
    // The yaw field's forward is the editor's, to 0.001: a half turn is exactly -z.
    fixture.run(&["set-anchor", "p1", "--yaw", "180"]).unwrap();
    assert_eq!(Asset::open(&fixture.dir()).unwrap().params()["anchors"][2]["forward"], json!([0.0, 0.0, -1.0]));
    fixture.run(&["asset-set", "cli_family"]).unwrap();
    assert!(fixture.manifest().contains("asset_set = \"cli_family\"\n"));
    fixture.run(&["asset-set", ""]).unwrap();
    assert!(!fixture.manifest().contains("asset_set"));
    // Turned back, the entrance returns to where it stood.
    fixture.run(&["part", "block", "--yaw", "0", "--carry", "main"]).unwrap();
    let asset = Asset::open(&fixture.dir()).unwrap();
    assert_eq!(asset.params()["anchors"][0]["position"], json!([-5.0, 0.0, 0.5]));
    assert_eq!(asset.params()["anchors"][0]["forward"], json!([0.0, 0.0, 1.0]));
}

#[test]
fn a_setback_strip_runs_from_the_pad_to_the_front_line_and_copies_keep_their_models() {
    let fixture = Fixture::new("strip");
    // Deepen the lot and move the site back, as a setback version is made: one batch, since the
    // Driveway leaves the street edge until it is put back.
    let script = fixture.root.join("setback.txt");
    std::fs::write(&script, "# a setback version\nset-lot 4 4  # one cell deeper\nmove-site 0 -5\nset-rect #0 6 -15 20 10\nmove-anchor 'gate' 10 20\n").unwrap();
    assert!(fixture.run(&["set-lot", "4", "4"]).unwrap_err().contains("frontage edge"));
    fixture.run(&["batch", script.to_str().unwrap()]).unwrap();
    let (text, _) = fixture.run(&["add-setback-strip", "--to", "gate", "--width", "6", "--json"]).unwrap();
    let out: Value = serde_json::from_str(&text).unwrap();
    assert!(out["message"].as_str().unwrap().contains("to the front line (20)"), "{text}");
    let (text, _) = fixture.run(&["check", "--json"]).unwrap();
    let report: Value = serde_json::from_str(&text).unwrap();
    let setback = &report["setback"][0];
    assert_eq!(setback["name"], "setback");
    assert!((setback["run_m"][0].as_f64().unwrap() - 10.0).abs() < 1e-3, "{setback}");
    // The drive is 6 m wide inside a pad from x 6 to 20 less the 2 m inset: shoulders fit.
    assert!(setback["warnings"].as_array().unwrap().is_empty(), "{setback}");
    // A second marked strip across from the drive: both hold the one level pad near the road,
    // each ruling within `c (L - e)` of it, so the street may fall along the frontage at most
    // the two bands over the distance between their farthest rulings.
    fixture.run(&["add-setback-strip", "--to", "main", "--width", "1.5", "--name", "walk"]).unwrap();
    let (text, _) = fixture.run(&["check", "--json"]).unwrap();
    let report: Value = serde_json::from_str(&text).unwrap();
    let [drive, walk] = [&report["setback"][0], &report["setback"][1]];
    let band = |s: &Value| {
        let run = s["run_m"][0].as_f64().unwrap();
        0.12 * (run - (0.25 * run).min(2.0))
    };
    let across = |s: &Value, i: usize| s["paving_across"][i].as_f64().unwrap();
    let apart = (across(drive, 1) - across(walk, 0)).abs().max((across(walk, 1) - across(drive, 0)).abs());
    let limit = &drive["street_fall_limit"];
    assert_eq!(limit["with"], "walk", "{report}");
    assert!((limit["grade"].as_f64().unwrap() - (band(drive) + band(walk)) / apart).abs() < 1e-9, "{report}");
    assert!(drive["warnings"][0].as_str().unwrap().contains("may fall at most"), "{report}");
    fixture.run(&["remove", "surface", "walk"]).unwrap();
    let (text, status) = fixture.run(&["copy-asset", "building.residential.cli_fixture_copy", "--name", "Cli Copy"]).unwrap();
    assert_eq!(status, 0, "{text}");
    let copy = fixture.root.join("pack/assets/building.residential.cli_fixture_copy");
    assert!(copy.join("block.glb").is_file());
    let text = std::fs::read_to_string(copy.join("asset.toml")).unwrap();
    assert!(text.starts_with("asset_id = \"building.residential.cli_fixture_copy\"\ndisplay_name = \"Cli Copy\"\n"), "{text}");
    assert!(fixture.run(&["copy-asset", "building.residential.cli_fixture_copy"]).unwrap_err().contains("already exists"));
    assert!(fixture.run(&["copy-asset", "../escape"]).is_err());
    let plan = fixture.root.join("plan.png");
    fixture.run(&["plan", "--out", plan.to_str().unwrap()]).unwrap();
    assert!(std::fs::read(&plan).unwrap().starts_with(b"\x89PNG"));
    assert!(Path::new(&plan).is_file());
}

// The Passages panel through the document's `passage` command: Add at the part's +Z face and
// bounds' centre with the command's defaults, the fields with its refusals, Delete; a passage
// tall enough opens the part's walls for the lot check (`PARK-19`).
#[test]
fn passages_follow_the_panels_command_and_open_the_walls() {
    let fixture = Fixture::new("passage");
    fixture.run(&["passage", "block", "add"]).unwrap();
    let passage = |fixture: &Fixture| {
        Asset::open(&fixture.dir()).unwrap().params()["mesh_parts"][0]["passages"][0].clone()
    };
    let added = passage(&fixture);
    assert_eq!(added["name"], "passage");
    assert_eq!(added["position"], json!([0.0, 0.0, 5.0]), "{added}");
    assert_eq!(added["forward"], json!([0.0, 0.0, -1.0]));
    assert_eq!((added["width_m"].clone(), added["length_m"].clone()), (json!(5.0), json!(8.0)));
    assert_eq!((added["clear_height_m"].clone(), added["through"].clone()), (json!(4.5), json!(false)));
    let script = fixture.root.join("passage.txt");
    std::fs::write(
        &script,
        "passage block set passage name lane\npassage #0 set lane x -2.5\npassage block set lane z -5\n\
         passage block set lane forward +z\npassage block set lane width 15\n\
         passage block set lane length 10\npassage block set lane height 7\npassage block set #0 through on\n",
    )
    .unwrap();
    fixture.run(&["batch", script.to_str().unwrap()]).unwrap();
    let text = fixture.manifest();
    assert!(
        text.contains("[[mesh_parts.passages]]\nname = \"lane\"\nposition = [-2.5, 0, -5]\nforward = [0, 0, 1]\nwidth_m = 15\nlength_m = 10\nclear_height_m = 7\nthrough = true\n"),
        "{text}"
    );
    // The 15 m lane through the block (x -15..5 on the lot) leaves cars its east 5 m.
    let asset = Asset::open(&fixture.dir()).unwrap();
    let part = check::bounded_part(&asset.params()["mesh_parts"][0], &asset.part_bounds);
    let mut walls = Vec::new();
    crate::assets::asset::passage::class_structure_footprints(&part, 2.0, &mut walls);
    assert_eq!(walls, vec![[[0.0, -10.0], [5.0, 0.0]]], "{walls:?}");
    for (args, refusal) in [
        (["passage", "block", "set", "lane", "width", "0"], "greater than zero"),
        (["passage", "block", "set", "lane", "name", " "], "cannot be empty"),
        (["passage", "block", "set", "lane", "forward", "up"], "+x, -x, +z or -z"),
        (["passage", "block", "set", "lane", "colour", "red"], "Unsupported passage field"),
        (["passage", "block", "set", "gone", "width", "3"], "No passage named 'gone'"),
    ] {
        assert!(fixture.run(&args).unwrap_err().contains(refusal), "{args:?}");
    }
    fixture.run(&["passage", "block", "add"]).unwrap();
    assert!(fixture.run(&["passage", "block", "set", "passage", "name", "lane"]).unwrap_err().contains("already in use"));
    fixture.run(&["passage", "block", "delete", "lane"]).unwrap();
    assert_eq!(passage(&fixture)["name"], "passage");
    // A setback strip on a document that does not export says why.
    std::fs::write(&script, "set-lot 4 4\nadd-setback-strip --to gate --width 6\n").unwrap();
    let refusal = fixture.run(&["batch", script.to_str().unwrap()]).unwrap_err();
    assert!(refusal.contains("does not export yet (") && refusal.contains("frontage edge"), "{refusal}");
}

// `BUILD-06`: `footprint PART model` copies the model's wall ring from its sidecar (here named
// with --sidecar; without one the pack's ledger, which the fixture lacks), refusing a sidecar of
// another export; the key round-trips through the editor's export; `box` removes it.
#[test]
fn the_footprint_command_copies_the_models_ring_and_box_removes_it() {
    let fixture = Fixture::new("footprint");
    let draft = crate::assets::authoring::model_draft::fixtures::Fixture::new();
    let mut sidecar = draft.sidecar.clone();
    sidecar["footprint"] = json!([[-10, -5], [10, -5], [10, 0], [0, 0], [0, 5], [-10, 5]]);
    let file = fixture.root.join("model.json");
    std::fs::write(&file, sidecar.to_string()).unwrap();
    let refusal = fixture.run(&["footprint", "block", "model", "--sidecar", file.to_str().unwrap()]).unwrap_err();
    assert!(refusal.contains("describes another export"), "{refusal}");
    assert!(fixture.run(&["footprint", "block", "model"]).unwrap_err().contains("has no model ledger"));
    sidecar["bounds"] = json!({"min": [-10, 0, -5], "max": [10, 6, 5]});
    std::fs::write(&file, sidecar.to_string()).unwrap();
    let (said, _) = fixture.run(&["footprint", "block", "model", "--sidecar", file.to_str().unwrap()]).unwrap();
    assert!(said.contains("footprint from rintamamiestalo_porch's sidecar, 6 points"), "{said}");
    let text = fixture.manifest();
    assert!(
        text.contains("pivot_offset = [0, 0, 0]\nfootprint = [\n    [[-10, -5], [10, -5], [10, 0], [0, 0], [0, 5], [-10, 5]],\n]\n"),
        "{text}"
    );
    assert_eq!(fixture.run(&["round-trip"]).unwrap().1, 0);
    // The part at (-5, 0, -5): its walls are the ring there, the box's north-east quarter open.
    let asset = Asset::open(&fixture.dir()).unwrap();
    let part = check::bounded_part(&asset.params()["mesh_parts"][0], &asset.part_bounds);
    let mut walls = crate::assets::asset::walls::WallPool::default();
    crate::assets::asset::walls::part_walls(&part, 2.0, &mut walls);
    assert_eq!(walls.polygon(0)[3], [-5.0, -5.0]);
    // A free solid in the open quarter (`F2`): refused outside the bounds, else a further ring.
    let refusal = fixture.run(&["footprint", "block", "solid", "2", "1", "11", "3"]).unwrap_err();
    assert!(refusal.contains("leaves the part's bounds"), "{refusal}");
    let (said, _) = fixture.run(&["footprint", "block", "solid", "2", "1", "3.5", "2.25"]).unwrap();
    assert!(said.contains("footprint ring 1 added"), "{said}");
    assert!(fixture.manifest().contains("    [[2, 1], [3.5, 1], [3.5, 2.25], [2, 2.25]],\n]\n"));
    assert_eq!(fixture.run(&["round-trip"]).unwrap().1, 0);
    fixture.run(&["footprint", "block", "box"]).unwrap();
    assert!(!fixture.manifest().contains("footprint"));
    let refusal = fixture.run(&["footprint", "block", "solid", "2", "1", "3", "2"]).unwrap_err();
    assert!(refusal.contains("copy its model's ring first"), "{refusal}");
}

// A `.glb` of axis boxes `[x0, y0, z0, x1, y1, z1]`, twelve triangles each, its positions and
// indices in the binary chunk.
fn boxes_glb(boxes: &[[f32; 6]]) -> Vec<u8> {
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

// `BUILD-06` F3 (item 4): `footprint PART mesh` proposes the outer ring from the model's ground
// band: an L of 0.3 m walls, 20 x 10 m less its north-east quarter, with a 1.2 m door gap and a
// roof over the whole box. The ring is the L within a cell, closed across the door, the same on
// every run; `--dry-run` writes nothing.
#[test]
fn the_footprint_command_proposes_a_ring_from_the_models_ground_band() {
    let fixture = Fixture::new("mesh");
    let walls = [
        [-10.0, 0.0, -5.0, -1.0, 3.0, -4.7],
        [0.2, 0.0, -5.0, 10.0, 3.0, -4.7],
        [-10.0, 0.0, -5.0, -9.7, 3.0, 5.0],
        [-10.0, 0.0, 4.7, 0.0, 3.0, 5.0],
        [-0.3, 0.0, 0.0, 0.0, 3.0, 5.0],
        [0.0, 0.0, -0.3, 10.0, 3.0, 0.0],
        [9.7, 0.0, -5.0, 10.0, 3.0, 0.0],
        [-10.0, 5.7, -5.0, 10.0, 6.0, 5.0],
    ];
    std::fs::write(fixture.dir().join("block.glb"), boxes_glb(&walls)).unwrap();
    let before = fixture.manifest();
    let (dry, _) = fixture.run(&["footprint", "block", "mesh", "--dry-run"]).unwrap();
    assert_eq!(fixture.manifest(), before, "{dry}");
    let (said, _) = fixture.run(&["footprint", "block", "mesh"]).unwrap();
    assert!(said.contains("footprint proposed from block.glb's ground band"), "{said}");
    let asset = Asset::open(&fixture.dir()).unwrap();
    let rings: Vec<Vec<[f32; 2]>> = serde_json::from_value(asset.params()["mesh_parts"][0]["footprint"].clone()).unwrap();
    assert_eq!(rings.len(), 1);
    let ring = &rings[0];
    let area = crate::assets::asset::geometry::signed_area(ring);
    assert!((area - 150.0).abs() < 6.0, "{area} {ring:?}");
    assert!(ring.len() <= 10, "{ring:?}");
    // The outer corners within a cell and a half; the inside corner cut on the closing's arc.
    for corner in [[-10.0, -5.0], [10.0, -5.0], [10.0, 0.0], [0.0, 5.0], [-10.0, 5.0]] {
        assert!(ring.iter().any(|p| (p[0] - corner[0]).abs() < 0.4 && (p[1] - corner[1]).abs() < 0.4), "{corner:?} {ring:?}");
    }
    assert!(ring.iter().any(|p| p[0].hypot(p[1]) < 2.0), "{ring:?}");
    assert!(ring.iter().all(|p| p[0].abs() <= 10.0 && p[1].abs() <= 5.0));
    assert_eq!(fixture.run(&["round-trip"]).unwrap().1, 0);
    // The same model, the same ring.
    fixture.run(&["footprint", "block", "box"]).unwrap();
    fixture.run(&["footprint", "block", "mesh"]).unwrap();
    let again = Asset::open(&fixture.dir()).unwrap();
    assert_eq!(again.params()["mesh_parts"][0]["footprint"], asset.params()["mesh_parts"][0]["footprint"]);
}

// The front report (`BUILD-07`): the yard reaches the street along 14 m beside the gate; a spot
// moved onto the street edge is at the street; the setback version's only paving there is its
// marked drive, and nothing else meets the front line.
#[test]
fn the_front_report_names_what_meets_the_street_edge() {
    let fixture = Fixture::new("front");
    let report = |fixture: &Fixture| -> Value {
        serde_json::from_str(&fixture.run(&["check", "--json"]).unwrap().0).unwrap()
    };
    let front = report(&fixture)["front"].clone();
    assert_eq!(front["line"], json!(15.0), "{front}");
    assert_eq!(front["lot_width_m"], json!(40.0), "{front}");
    assert!((front["paved_m"].as_f64().unwrap() - 14.0).abs() < 1e-9, "{front}");
    assert_eq!(front["surfaces"][0]["name"], "yard");
    assert_eq!(front["surfaces"][0]["setback"], false);
    assert_eq!(front["gates"][0]["width_m"], json!(6.0), "{front}");
    assert_eq!(front["gates"][0]["from"], json!([7.0, 15.0]), "{front}");
    assert!(front["bays"].as_array().unwrap().is_empty(), "{front}");
    assert_eq!(front["clear"], false);
    fixture.run(&["set-anchor", "p1", "--at", "15", "15"]).unwrap();
    let front = report(&fixture)["front"].clone();
    let bay = &front["bays"][0];
    assert_eq!((bay["name"].as_str(), bay["kind"].as_str()), (Some("Parking - p1"), Some("parking")), "{front}");
    assert_eq!(bay["gap_m"], json!(0.0), "{front}");
    assert_eq!(bay["spot"], "street", "{front}");
    let (text, _) = fixture.run(&["check"]).unwrap();
    assert!(text.contains("front: at the street (unmarked paving 14.00 of 40.00 m"), "{text}");
    fixture.run(&["set-anchor", "p1", "--at", "15", "2"]).unwrap();
    let script = fixture.root.join("setback.txt");
    std::fs::write(&script, "set-lot 4 4\nmove-site 0 -5\nset-rect yard 6 -15 20 10\nmove-anchor gate 10 20\nadd-setback-strip --to gate --width 6\n").unwrap();
    fixture.run(&["batch", script.to_str().unwrap()]).unwrap();
    let front = report(&fixture)["front"].clone();
    assert_eq!(front["clear"], true, "{front}");
    assert_eq!(front["paved_m"], json!(0.0), "{front}");
    assert_eq!(front["surfaces"][0]["setback"], true, "{front}");
    assert!(front["pad_gap_m"].as_f64().unwrap() >= 3.0, "{front}");
}

/// Bar P13x-1: `check` of a yard prop (round P13x) is the yard contract's: the test pack's swing
/// is ready, and an invalid `[prop.yard]` blocks with the block's own message (never the
/// building site check).
#[test]
fn check_of_a_yard_prop_blocks_an_invalid_block() {
    let root = std::env::temp_dir().join(format!("metrum-asset-cli-yard-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../godot/tests/mods/yard-props");
    let dir = root.join("assets/prop.yard.pihakeinu");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(source.join("pack.toml"), root.join("pack.toml")).unwrap();
    for entry in std::fs::read_dir(source.join("assets/prop.yard.pihakeinu")).unwrap() {
        let path = entry.unwrap().path();
        std::fs::copy(&path, dir.join(path.file_name().unwrap())).unwrap();
    }
    let check = || execute(&["check".to_owned(), dir.to_string_lossy().into_owned()]).unwrap();
    let (text, status) = check();
    assert_eq!((status, text.contains("Ready to export")), (0, true), "{text}");
    let manifest = std::fs::read_to_string(dir.join("asset.toml")).unwrap();
    std::fs::write(dir.join("asset.toml"), manifest.replace("variants = [\"red\", \"green\"]", "variants = []")).unwrap();
    let (text, status) = check();
    assert_eq!(status, 1, "{text}");
    assert!(text.contains("[prop.yard] variants"), "{text}");
    let _ = std::fs::remove_dir_all(&root);
}

/// `PARCEL-101`: `check` counts the lamps of an asset's lot and the heads they light, and refuses a
/// lamp on a part that is no yard prop and a head outside the model.
#[test]
fn check_counts_and_refuses_lamps_of_the_lot() {
    let fixture = Fixture::new("lamps");
    let file = fixture.dir().join("asset.toml");
    std::fs::write(fixture.dir().join("lamp.glb"), boxes_glb(&[[-0.2, 0.0, -0.2, 0.2, 3.4, 0.2]])).unwrap();
    let write = |keys: &str| {
        let part = format!("[[mesh_parts]]\nname = \"lamp\"\nposition = [-12, 0, 8]\n{keys}\n[[mesh_parts.lods]]\nfile = \"lamp.glb\"\ndistance_min_m = 0\n\n[[anchors]]");
        std::fs::write(&file, MANIFEST.replacen("[[anchors]]", &part, 1)).unwrap();
    };
    let check = |keys: &str| {
        write(keys);
        let report: Value = serde_json::from_str(&fixture.run(&["check", "--json"]).unwrap().0).unwrap();
        let said: Vec<String> = (report["issues"].as_array().unwrap().iter())
            .filter_map(|i| i["message"].as_str().filter(|m| m.contains("lamp")).map(str::to_owned))
            .collect();
        (report["lamps"].clone(), said)
    };
    assert_eq!(check("yard = true\n"), (Value::Null, Vec::new()));
    let lit = "lamp = { height_m = 3.3, offset_m = 0, count = 1 }\n";
    assert_eq!(check(&format!("yard = true\n{lit}")), (json!({"parts": 1, "heads": 1}), Vec::new()));
    let text = fixture.run(&["check"]).unwrap().0;
    assert!(text.contains("lamps: 1 on the lot, 1 head(s) light the ground"), "{text}");
    write(lit);
    let refused = fixture.run(&["check", "--json"]).unwrap_err();
    assert!(refused.contains("lamp needs yard = true"), "{refused}");
    let (_, said) = check("yard = true\nlamp = { height_m = 4.0, offset_m = 0, count = 1 }\n");
    assert_eq!(said.len(), 1, "a head over the model: {said:?}");
}

/// `PARCEL-98`: `check` counts a cemetery's rows and graves and refuses a bed over the building, a
/// row prop the pack lacks, a bed no row fits and more graves than sixteen bits; `move-site`
/// takes the beds along; `check` of the row prop itself reads its block and its model.
#[test]
fn check_counts_and_refuses_grave_beds() {
    use crate::assets::asset::grave_row::fixtures::row_toml;
    let fixture = Fixture::new("graves");
    let file = fixture.dir().join("asset.toml");
    let assets = fixture.dir().parent().unwrap().to_path_buf();
    for n in 1..=3 {
        let dir = assets.join(format!("prop.grave.hautarivi_{n}"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("asset.toml"), row_toml(n)).unwrap();
        std::fs::write(dir.join("row_lod0.glb"), boxes_glb(&[[-2.915, 0.0, -0.37, 2.915, 1.26, 0.37]])).unwrap();
    }
    let placed = MANIFEST
        .replace("placement_mode = \"zoned_private\"\nzone_type = \"residential\"\ndensity = \"low\"", "placement_mode = \"explicit\"")
        .replace("household_capacity = 4\n", "")
        .replace("lot_width_cells = 4\nlot_depth_cells = 3", "lot_width_cells = 30\nlot_depth_cells = 30")
        .replace("position = [10, 0, 15]", "position = [10, 0, 150]");
    let write = |beds: &[([f32; 4], &str)]| {
        let mut toml = placed.clone();
        for ([x0, z0, x1, z1], rows) in beds {
            toml.push_str(&format!(
                "\n[[building.grave_beds]]\nmin = [{x0}, {z0}]\nmax = [{x1}, {z1}]\nlines = \"x\"\nrows = [{rows}]\nservice_way_m = 3\n"
            ));
        }
        std::fs::write(&file, toml).unwrap();
    };
    let check = || -> Value {
        serde_json::from_str(&fixture.run(&["check", "--json"]).unwrap().0).unwrap()
    };
    let all = "\"prop.grave.hautarivi_1\", \"prop.grave.hautarivi_2\", \"prop.grave.hautarivi_3\"";
    let said = |report: &Value, words: &str| {
        (report["issues"].as_array().unwrap().iter())
            .any(|i| i["field"] == "grave_beds" && i["message"].as_str().unwrap().contains(words))
    };
    write(&[]);
    assert!(check()["graves"].is_null());
    write(&[([-19.5, -60.0, 19.5, -18.5], all)]);
    let report = check();
    assert_eq!(report["graves"], json!({"rows": 78, "graves": 390}), "{report}");
    assert!(!said(&report, ""), "{report}");
    assert!(fixture.run(&["check"]).unwrap().0.contains("graves: 390 in 78 row(s)"));
    fixture.run(&["move-site", "-1", "0"]).unwrap();
    assert!(fixture.manifest().contains("min = [-20.5, -60"), "{}", fixture.manifest());
    // the block stands at x -15 to 5, z -10 to 0
    write(&[([-19.5, -41.5, 19.5, -9.5], all)]);
    assert!(said(&check(), "bed 1 lies over the building"));
    write(&[([-19.5, -60.0, 19.5, -18.5], "\"prop.grave.missing\"")]);
    assert!(said(&check(), "'prop.grave.missing' is not a prop with [prop.grave_row]"));
    write(&[([-19.5, -60.0, 19.5, -58.0], all)]);
    assert!(said(&check(), "bed 1 is too small for one row"));
    // the largest lots hold fewer than sixteen bits' graves of this row: a small cell exceeds it
    let small = row_toml(1).replace("[6.0, 2.5]", "[0.5, 0.5]").replace("[0.0, -0.78]", "[0.0, 0.0]").replace("[5.83, 1.26, 0.74]", "[0.5, 1.26, 0.5]");
    std::fs::write(assets.join("prop.grave.hautarivi_1/asset.toml"), small).unwrap();
    write(&[([-149.0, -149.0, 149.0, -20.0], "\"prop.grave.hautarivi_1\"")]);
    let report = check();
    assert!(said(&report, "more than the 65535 a building can"), "{report}");
    // the row prop's own check: ready, its model past the cell, an invalid block
    let row = |n: usize, toml: Option<String>| {
        let dir = assets.join(format!("prop.grave.hautarivi_{n}"));
        if let Some(toml) = toml {
            std::fs::write(dir.join("asset.toml"), toml).unwrap();
        }
        execute(&["check".to_owned(), dir.to_string_lossy().into_owned()]).unwrap()
    };
    let (text, status) = row(2, None);
    assert_eq!((status, text.contains("Ready to export")), (0, true), "{text}");
    let (text, _) = row(2, Some(row_toml(2).replace("-0.78", "-1.0")));
    assert!(text.contains("past its cell_m"), "{text}");
    let (text, status) = row(3, Some(row_toml(3).replace("graves = 5", "graves = 4")));
    assert!(status == 1 && text.contains("graves must be 5"), "{text}");
}

// `ECON-66`: the editor's type change, with the profile the type needs bound in the same edit.
#[test]
fn a_building_becomes_placed_industry_and_back() {
    let fixture = Fixture::new("set-type");
    let before = fixture.manifest();
    let refusal = fixture.run(&["set-type", "placed_industry"]).unwrap_err();
    assert!(refusal.contains("requires economy_profile"), "{refusal}");
    let refusal = fixture.run(&["set-type", "mill"]).unwrap_err();
    assert!(refusal.contains("Unsupported building authoring type"), "{refusal}");
    assert_eq!(fixture.manifest(), before);
    let mill = ["set-type", "placed_industry", "--profile", "food_processor_basic"];
    fixture.run(&mill).unwrap();
    let manifest = fixture.manifest();
    for line in [
        "placement_mode = \"explicit\"\n",
        "economy_profile = \"food_processor_basic\"\n",
        "private_business = true\n",
    ] {
        assert!(manifest.contains(line), "{manifest}");
    }
    assert!(!manifest.contains("zone_type") && !manifest.contains("household_capacity"));
    assert_eq!(fixture.run(&["round-trip"]).unwrap().1, 0);
    // the kind again changes nothing but the profile it names
    fixture.run(&mill).unwrap();
    assert_eq!(fixture.manifest(), manifest);
    fixture.run(&["set-type", "service", "--service", "parks"]).unwrap();
    assert!(fixture.manifest().contains("service_class = \"parks\"\n"));
    assert!(!fixture.manifest().contains("private_business"));
}

/// `ECON-82`: `pile-bed` sets a log landing's bed, `check` counts its stacks, and refuses a bed too
/// small for one, over the building or a bay, with a stack prop missing or of another size, and on
/// another profile; `move-site` takes it along and the export writes it back.
#[test]
fn check_counts_and_refuses_a_pile_bed() {
    use crate::assets::asset::pile_bed::fixtures::stack_toml;
    let fixture = Fixture::new("pile");
    let file = fixture.dir().join("asset.toml");
    let assets = fixture.dir().parent().unwrap().to_path_buf();
    let stack = |fill: &str, toml: String| {
        let dir = assets.join(format!("prop.logs.{fill}"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("asset.toml"), toml).unwrap();
        let top = if fill == "full" { 2.95 } else { 1.13 };
        std::fs::write(dir.join("stack_lod0.glb"), boxes_glb(&[[-3.15, 0.0, -2.55, 3.15, top, 2.55]])).unwrap();
        execute(&["check".to_owned(), dir.to_string_lossy().into_owned()]).unwrap()
    };
    for fill in ["full", "low"] {
        let (text, status) = stack(fill, stack_toml(fill));
        assert_eq!((status, text.contains("Ready to export")), (0, true), "{text}");
    }
    let (text, _) = stack("low", stack_toml("low").replace("variants", "pivot_m = [1.0, 0.0]\nvariants"));
    assert!(text.contains("past its cell_m"), "{text}");
    stack("low", stack_toml("low"));
    // a landing of 70 by 30 m: the block at x -10 to 0, the parking bay at x 25 to 30, no dock
    let dock = MANIFEST.find("[[anchors]]\ntype = \"loading_bay\"").unwrap();
    let surface = MANIFEST.find("[[site_surfaces]]").unwrap();
    let landing = format!("{}{}", &MANIFEST[..dock], &MANIFEST[surface..])
        .replace("placement_mode = \"zoned_private\"\nzone_type = \"residential\"\ndensity = \"low\"", "placement_mode = \"explicit\"")
        .replace("household_capacity = 4\n", "economy_profile = \"forestry_basic\"\n\n[building.field]\nresource = \"logs\"\narea_mode = \"player_polygon\"\n")
        .replace("lot_width_cells = 4", "lot_width_cells = 7");
    let bed = "\n[building.pile_bed]\nmin = [-34.5, 8]\nmax = [4.5, 13.5]\nstack = \"prop.logs.full\"\nlow = \"prop.logs.low\"\n";
    std::fs::write(&file, format!("{landing}{bed}")).unwrap();
    let check = || -> Value {
        serde_json::from_str(&fixture.run(&["check", "--json"]).unwrap().0).unwrap()
    };
    let said = |report: &Value, words: &str| {
        (report["issues"].as_array().unwrap().iter())
            .any(|i| i["field"] == "pile_bed" && i["message"].as_str().unwrap().contains(words))
    };
    let report = check();
    assert_eq!((&report["pile"], &report["graves"]), (&json!({"stacks": 6}), &Value::Null), "{report}");
    assert_eq!(report["verdict"], "ready", "{report}");
    let words = report["warnings"].to_string().to_lowercase();
    assert!(!words.contains("loading bay") && !words.contains("yard"), "{words}");
    assert!(fixture.run(&["check"]).unwrap().0.contains("pile: 6 stack(s) of logs"));
    let set = |rect: [&str; 4], full: &str, low: &str| {
        fixture.run(&["pile-bed", rect[0], rect[1], rect[2], rect[3], full, low]).unwrap();
    };
    let props = ["prop.logs.full", "prop.logs.low"];
    set(["-30", "8", "4.5", "13.5"], props[0], props[1]);
    assert_eq!(check()["pile"], json!({"stacks": 5}));
    let (text, status) = fixture.run(&["round-trip"]).unwrap();
    assert_eq!(status, 0, "{text}");
    fixture.run(&["move-site", "-1", "0"]).unwrap();
    let manifest = fixture.manifest();
    assert!(manifest.contains("min = [-31, 8]") && manifest.contains("max = [3.5, 13.5]"), "{manifest}");
    for (rect, full, low, words) in [
        (["-30", "8", "-24", "13.5"], props[0], props[1], "too small for one stack"),
        (["-30", "-4", "4.5", "1.5"], props[0], props[1], "lies over the building"),
        (["10", "-3", "17", "2.5"], props[0], props[1], "lies over the bay 'p1'"),
        (["-30", "8", "4.5", "13.5"], "prop.logs.none", props[1], "'prop.logs.none' is not a prop"),
        (["-30", "8", "4.5", "13.5"], props[1], props[1], "'prop.logs.low' is not a full stack"),
    ] {
        set(rect, full, low);
        let report = check();
        assert!(said(&report, words) && report["verdict"] == "blocked", "{words}: {report}");
    }
    set(["-30", "8", "4.5", "13.5"], props[0], props[1]);
    stack("low", stack_toml("low").replace("[6.5, 5.5]", "[6.5, 5.2]"));
    assert!(said(&check(), "takes another cell"));
    stack("low", stack_toml("low"));
    // the pull-over in front of the bed: set, written back, moved along, and refused over the
    // walls, a bay, a Driveway's mouth or a walked way, or where it is none
    set(["-30", "5.4", "4.5", "10.9"], props[0], props[1]);
    let strip = |rect: [&str; 4]| fixture.run(&["pull-over", rect[0], rect[1], rect[2], rect[3]]);
    let laid = |report: &Value, words: &str| {
        (report["issues"].as_array().unwrap().iter())
            .any(|i| i["field"] == "pull_over" && i["message"].as_str().unwrap().contains(words))
    };
    strip(["-30", "11", "-1", "14.5"]).unwrap();
    let report = check();
    assert_eq!(report["verdict"], "ready", "{report}");
    assert_eq!(fixture.run(&["round-trip"]).unwrap().1, 0);
    fixture.run(&["move-site", "1", "0"]).unwrap();
    let manifest = fixture.manifest();
    assert!(manifest.contains("[building.pull_over]\nmin = [-29, 11]\nmax = [0, 14.5]"), "{manifest}");
    fixture.run(&["move-site", "-1", "0"]).unwrap();
    for (rect, words) in [
        (["-30", "11", "-6", "14.5"], "too short for a truck and trailer's 25 m"),
        (["-30", "11", "-1", "14"], "a truck needs 3.2 m"),
        (["-30", "10", "-1", "14.5"], "in front of the pile bed"),
        (["-30", "12", "-1", "15.5"], "inside the lot"),
    ] {
        let refused = strip(rect).unwrap_err();
        assert!(refused.contains(words), "{words}: {refused}");
    }
    strip(["-34", "11", "34", "15"]).unwrap();
    let report = check();
    assert!(laid(&report, "a Driveway opens onto") || laid(&report, "a walked way crosses"), "{report}");
    assert_eq!(report["verdict"], "blocked");
    fixture.run(&["pull-over", "none"]).unwrap();
    assert!(!fixture.manifest().contains("pull_over"));
    // the rule of the profile, both ways
    let refused = fixture.run(&["pile-bed", "none"]).unwrap_err();
    assert!(refused.contains("a log landing needs a pile bed"), "{refused}");
    let farm = format!("{landing}{bed}").replace("forestry_basic", "grain_farm_basic").replace("\"logs\"", "\"grain\"");
    std::fs::write(&file, farm).unwrap();
    let report = check().to_string();
    assert!(report.contains("only a building whose economy profile harvests forest"), "{report}");
}

// `RENDER-149`: a 20 x 10 x 6 m block with a landing 0.3 m high and one step 0.15 m high before a
// door in the middle of its front, asset-local z 0 at the wall.
const STEPPED: [[f32; 6]; 3] = [
    [-10.0, 0.0, -5.0, 10.0, 6.0, 5.0],
    [-1.0, 0.0, 5.0, 1.0, 0.3, 6.0],
    [-1.0, 0.0, 6.0, 1.0, 0.15, 6.3],
];

fn main_steps(manifest: &str) -> Vec<[f32; 2]> {
    let manifest: crate::assets::AssetManifest = manifest.parse().unwrap();
    crate::simulation::buildings::allocator::main_entrance_anchor(&manifest.anchors).unwrap().steps.clone()
}

// Every export measures the steps before the door from the parts and the door as they stand: the
// command and the editor's publication write the same value, a moved door or part the new one, and
// a building without steps none, whatever value the file held.
#[test]
fn every_export_writes_the_steps_before_the_door_as_measured() {
    let fixture = Fixture::new("steps");
    let write_model = |boxes: &[[f32; 6]]| {
        std::fs::write(fixture.dir().join("block.glb"), boxes_glb(boxes)).unwrap();
    };
    // Published as the editor does, from the document as it opens and edits it.
    let published = |edit: &dyn Fn(&mut Value)| -> Vec<[f32; 2]> {
        let mut state = Asset::open(&fixture.dir()).unwrap().state;
        edit(&mut state["params"]);
        let pack = fixture.root.join("published");
        crate::nodes::asset_files::publish_state(state, &pack, &|_| true).unwrap();
        let file = pack.join("assets/building.residential.cli_fixture/asset.toml");
        main_steps(&std::fs::read_to_string(file).unwrap())
    };
    write_model(&STEPPED);
    let before = fixture.manifest();
    let (said, _) = fixture.run(&["door-steps"]).unwrap();
    assert!(said.contains("steps 0.30 m high at the door"), "{said}");
    assert_eq!(fixture.manifest(), before, "asked, not written");
    fixture.run(&["door-steps", "--write"]).unwrap();
    // The wall is at z 0, the door 0.5 m out: risers 0.5 and 0.8 m from it.
    let at_door = main_steps(&fixture.manifest());
    // Within the reading's own two centimetres.
    let near = |steps: &[[f32; 2]], top: f32, foot: f32| {
        assert!(matches!(steps, [[0.0, 0.3], [a, 0.3], [b, 0.0]] if (a - top).abs() < 0.021 && (b - foot).abs() < 0.021), "{steps:?}");
    };
    near(&at_door, 0.35, 0.95);
    assert_eq!(published(&|_| {}), at_door);
    assert_eq!(fixture.run(&["round-trip"]).unwrap().1, 0);

    // The door moved 0.4 m towards the wall, then the part 0.2 m further out.
    let nearer = published(&|params| params["anchors"][0]["position"] = json!([-5.0, 0.0, 0.1]));
    near(&nearer, 0.75, 1.35);
    let further = published(&|params| params["mesh_parts"][0]["position"] = json!([-5.0, 0.0, -4.8]));
    near(&further, 0.55, 1.15);
    // A door beside the steps, or a model without them: the value in the file is not kept.
    assert!(published(&|params| params["anchors"][0]["position"] = json!([2.0, 0.0, 0.5])).is_empty());
    fixture.run(&["set-anchor", "main", "--at", "-5", "0.1"]).unwrap();
    assert_eq!(main_steps(&fixture.manifest()), nearer, "every edit of the tool measures");
    write_model(&STEPPED[..1]);
    assert!(published(&|_| {}).is_empty());
    fixture.run(&["door-steps", "--write"]).unwrap();
    assert!(!fixture.manifest().contains("steps"));
}

// A door that cannot be walked, and a model that cannot be read, get no value; the export stands.
#[test]
fn an_export_never_fails_for_the_steps() {
    let fixture = Fixture::new("steps-note");
    let high = [STEPPED[0], [-1.0, 0.0, 5.0, 1.0, 0.6, 7.0]];
    std::fs::write(fixture.dir().join("block.glb"), boxes_glb(&high)).unwrap();
    let (said, status) = fixture.run(&["door-steps", "--write"]).unwrap();
    assert!(status == 0 && said.contains("a rise of 0.60 m at once, 1.5 m from the door"), "{said}");
    assert!(!fixture.manifest().contains("steps"));
    std::fs::write(fixture.dir().join("block.glb"), b"no model").unwrap();
    let (said, status) = fixture.run(&["door-steps", "--write"]).unwrap();
    assert!(status == 0 && said.contains("they were not measured"), "{said}");
}
