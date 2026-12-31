// SPDX-License-Identifier: GPL-3.0-or-later

//! The asset command-line tool, `metrum-asset` (`TOOLS-52`, docs/asset_editor.md "Asset
//! command-line tool"): the asset editor's checks, authoring operations and a plan image over a
//! pack's files, without Godot. It opens an asset folder as the editor opens it, checks it with
//! the editor's own Rust (`export_issues`), edits it with the editor's rules and writes the
//! manifest through the editor's export, so it cannot disagree with the editor. Authoring only:
//! nothing here runs in the game.

mod check;
mod chimneys;
pub mod document;
mod door_steps;
mod explain;
mod foot_ways;
mod footprint;
mod front;
mod line_check;
mod ops;
mod pack_version;
mod plan;
pub mod plot;
mod plot_needs;
pub mod raster;
#[cfg(any(test, feature = "test-support"))]
pub mod fixtures;
#[cfg(test)]
pub(crate) mod tests;

use document::Asset;
use ops::{AnchorFields, PassageOp, RouteOp};
use serde_json::json;
use std::path::PathBuf;

const USAGE: &str = "\
metrum-asset <command> <asset folder> [arguments] [--json] [--dry-run] [--check]
  (--dry-run writes nothing and prints the changed lines; with --check, the edited asset's check)
  (or --pack <pack folder> --id <asset id> in place of the folder)

  check                                   the editor's Validate & export entries; exit 1 if blocked
  plan [--out FILE] [--scale PX_PER_M] [--solids]
                                          a top-down PNG (default <asset folder>/../<id>.plan.png);
                                          --solids: each footprinted part's ground solids outside
                                          its outer ring, dashed (the footprint note's slice)
  plot [--out DIR] [--scale PX_PER_M]     its recipe's generated plot on five sample parcels (plain,
                                          corner, curved, just large enough, much larger) through
                                          the game's AssetPlots, as JSON with --json; --out writes
                                          a plan image a sample (<id>.<sample>.plot.png)
  round-trip                              compare asset.toml with the editor's export of it
  move-site DX DZ                         Move whole site
  set-lot WIDTH DEPTH                     lot size in 10 m cells
  copy-asset NEW_ID [--name DISPLAY]      copy the folder to a new asset id
  asset-set FAMILY                        the upgrade family (asset_set); '' for none
  set-type TYPE [--profile P] [--service S]
                                          the editor's type change: residential, commercial,
                                          industrial, extractor, farm, placed_industry, service
                                          (--service: its subtype) or explicit, its other fields
                                          cleared; --profile: the economy profile it then runs on
  setback SURFACE on|off                  mark or unmark a setback drive or walk
  material SURFACE MATERIAL               asphalt, concrete or a planting kind
  yard-hedge low|medium|tall|none [EDGE]...
                                          the Yard hedge field; EDGE front, back, left, right
                                          (all four when none is named)
  pile-bed X0 Z0 X1 Z1 STACK LOW | pile-bed none
                                          the bed a log landing's stock stands on and its full
                                          and low stack props
  pull-over X0 Z0 X1 Z1 | pull-over none  the strip in front of that bed a truck stands on, off
                                          its lane
  add-surface MATERIAL X0 Z0 X1 Z1 [--name N] [--setback]
  set-rect SURFACE X0 Z0 X1 Z1            Set rectangle
  set-vertex SURFACE I X Z | insert-vertex SURFACE AFTER X Z | delete-vertex SURFACE I
  move-surface SURFACE DX DZ
  add-anchor KIND X Z [--name N] [--yaw DEG] [--width W] [--length L] [--class C]
      KIND: entrance (a dwelling's with --name), driveway, parking, loading_bay, loading_door
  set-anchor ANCHOR [--at X Z] [--yaw DEG] [--width W] [--length L] [--class C]
  move-anchor ANCHOR X Z [--carry BAY]... [--carry-route BAY]...
  part PART [--at X Z] [--yaw DEG] [--carry ANCHOR]...
                                          the part panel's position and yaw; --carry turns and
                                          moves access points with the part (its entrance)
  remove part|anchor|surface NAME | rename part|anchor|surface NAME NEW
  remove-override PART [--scheme ID]      the Colour schemes panel's Remove override: PART's
                                          material override out of scheme ID (or every scheme)
  route BAY add [--way in|out] [--before I] X Z | move [--way W] I X Z | delete [--way W] I
            clear [--way W] | exit DRIVEWAY|'' | stand tail_in|nose_in | unpin | pin
            propose   (a spot the lot check rejects: its own route, every bend under 30°,
                       written and printed as route lines)
            arc [--way W] [--after I] --radius R --angle DEG --side left|right
  add-setback-strip --to ANCHOR --width W [--name N] [--material M]
  passage PART add | delete PASSAGE | set PASSAGE FIELD VALUE
      FIELD: name, x, z (the mouth, part-local), forward (+x|-x|+z|-z), width, length,
      height (clear), through (on|off)
  footprint PART model [--sidecar FILE] | mesh | solid X0 Z0 X1 Z1 | box
                                          the part's walls from its model's sidecar (the pack's
                                          ledger, or FILE), proposed from LOD0's ground band
                                          (mesh: for a model without a sidecar, check by eye), a
                                          free solid's rectangle (part-local) added as a further
                                          ring, or its box again
  doors-from-facts [--facts FILE|FOLDER]  the doors of the model's facts the asset does not state
                                          (the draft's rule: dwellings' entrances, service doors,
                                          a workplace's loading doors), turned by the part showing
                                          the model; the facts from FILE (a sidecar or ledger
                                          entry), from the <model>.model.json under FOLDER named
                                          by a part's LOD0 file, else the pack's ledger
  door-steps [--write]                    the steps before the main entrance, measured from the
                                          model along the way walkers take; every edit and export
                                          writes them; --write: write them alone
  chimneys --models DIR [--write]         each part's chimneys as its model's facts state them, the
                                          model found by the hash of the part's LOD0 file under DIR
                                          (a checkout of the models); --write: write them alone
  batch FILE|-                            edit commands one per line (' # ' comments), written once

metrum-asset door-steps <pack folder> [--write] [--json]
                                          the same for every building of the pack
metrum-asset chimneys <pack folder> --models DIR [--write] [--json]
                                          the same for every building of the pack, ending with the
                                          counts by kind and the works that smoke without a chimney
                                          or have one without smoke
metrum-asset pack-version <pack folder> [VERSION|major|minor|patch] [--dry-run] [--json]
                                          pack.toml's version shown, set, or one part bumped
metrum-asset pack-export <pack folder> <destination folder> [--json]
                                          the game's share archive of the pack
                                          (<pack id>-<version>.metrum.zip with its checksums and
                                          .sha256 sidecar), as the editor's export writes it
metrum-asset line-draft <pack folder> <model folder | folder of models>... [--family NAME]
                         [--dry-run] [--json]
                                          a prop asset (prop.boundary.<model>) with its
                                          [prop.line] drafted from each model's facts whose line
                                          block is a bay, post or gate: its tiers and textures
                                          copied, kept raw, the sidecar under model_sources/;
                                          the models are only read
metrum-asset yard-draft <pack folder> <model folder | folder of models>... [--front]
                         [--lamp HEIGHT:OFFSET:HEADS] [--use SET:SLOT]... [--dry-run] [--json]
                                          a prop asset (prop.yard.<model>) with its [prop.yard]
                                          drafted from each model's facts (footprint, variants,
                                          cutout), as line-draft writes a line piece; --front:
                                          the models have a front (+Z, turned to the house), a
                                          fact the sidecars do not state; --lamp: a lamp whose
                                          heads, that high and that far from the pivot's axis,
                                          light the ground at night; --use: a lot prop of
                                          the plots of those buildings instead of a house's back
                                          yard (sets shop, industry, row or a building's yard_set;
                                          slots island, dock_side, and a shop's drive_mouth,
                                          court_side, street_corner)
metrum-asset plot-needs <pack folder | folder of packs> [--json]
                                          read only: each zoned building's land use, cell lot and
                                          plot need, then each parcel profile's building
                                          rectangle and grain from the assets beside those in force

Names are matched exactly; #N picks the N-th entry (0-based). Vertex and waypoint indices are
0-based. Exit status: 0 done (check: ready to export), 1 check blocked or round-trip differs,
2 refused or failed.";

/// Runs the tool with `args` (without the program name), printing to standard output and
/// error, and returns the exit status: 0 done, 1 a check that blocks export (or a round trip
/// that differs), 2 a refused or failed command.
pub fn main(args: &[String]) -> i32 {
    match execute(args) {
        Ok((text, status)) => {
            print!("{text}");
            status
        }
        Err(error) => {
            eprintln!("metrum-asset: {error}");
            2
        }
    }
}

/// Parsed arguments: positionals, flags with their values in order, and switches.
#[derive(Debug, Default)]
pub(crate) struct Args {
    positional: Vec<String>,
    values: Vec<(String, String)>,
    switches: Vec<String>,
}

const SWITCHES: [&str; 8] = ["--json", "--write", "--dry-run", "--check", "--setback", "--help", "--solids", "--front"];

impl Args {
    fn parse(args: &[String]) -> Result<Self, String> {
        let mut out = Self::default();
        let mut iter = args.iter();
        while let Some(arg) = iter.next() {
            if SWITCHES.contains(&arg.as_str()) {
                out.switches.push(arg.clone());
            } else if arg == "--at" {
                let x = iter.next().ok_or("--at needs X and Z")?;
                let z = iter.next().ok_or("--at needs X and Z")?;
                out.values.push((arg.clone(), format!("{x} {z}")));
            } else if arg.starts_with("--") && arg.len() > 2 {
                let value = iter.next().ok_or_else(|| format!("{arg} needs a value"))?;
                out.values.push((arg.clone(), value.clone()));
            } else {
                out.positional.push(arg.clone());
            }
        }
        Ok(out)
    }

    fn switch(&self, name: &str) -> bool {
        self.switches.iter().any(|s| s == name)
    }

    fn value(&self, name: &str) -> Option<&str> {
        self.values.iter().rev().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }

    fn all(&self, name: &str) -> Vec<String> {
        self.values.iter().filter(|(k, _)| k == name).map(|(_, v)| v.clone()).collect()
    }

    fn number(&self, name: &str) -> Result<Option<f64>, String> {
        self.value(name).map(|v| parse_number(v, name)).transpose()
    }

    fn index(&self, name: &str) -> Result<Option<usize>, String> {
        self.value(name)
            .map(|v| v.parse::<usize>().map_err(|_| format!("{name} expects an index, not '{v}'")))
            .transpose()
    }

    fn known(&self, allowed: &[&str]) -> Result<(), String> {
        for (key, _) in &self.values {
            if !allowed.contains(&key.as_str()) && key != "--pack" && key != "--id" {
                return Err(format!("Unknown option {key} here"));
            }
        }
        Ok(())
    }
}

fn parse_number(text: &str, what: &str) -> Result<f64, String> {
    text.parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
        .ok_or_else(|| format!("{what} expects a number, not '{text}'"))
}

// The command's own positionals, after the command and the asset folder.
struct Rest<'a>(&'a [String], &'static str);

impl Rest<'_> {
    fn text(&self, at: usize) -> Result<&str, String> {
        self.0.get(at).map(String::as_str).ok_or_else(|| format!("Usage: {}", self.1))
    }
    fn number(&self, at: usize) -> Result<f64, String> {
        parse_number(self.text(at)?, "an argument")
    }
    fn index(&self, at: usize) -> Result<usize, String> {
        let text = self.text(at)?;
        text.parse().map_err(|_| format!("Expected an index, not '{text}'"))
    }
    fn point(&self, at: usize) -> Result<[f64; 2], String> {
        Ok([self.number(at)?, self.number(at + 1)?])
    }
    fn exactly(&self, count: usize) -> Result<(), String> {
        if self.0.len() == count {
            Ok(())
        } else {
            Err(format!("Usage: {}", self.1))
        }
    }
}

fn collection(word: &str) -> Result<&'static str, String> {
    match word {
        "part" => Ok("mesh_parts"),
        "anchor" => Ok("anchors"),
        "surface" => Ok("site_surfaces"),
        _ => Err(format!("Expected part, anchor or surface, not '{word}'")),
    }
}

fn execute(args: &[String]) -> Result<(String, i32), String> {
    let args = Args::parse(args)?;
    let Some(command) = args.positional.first().cloned() else {
        return Ok((format!("{USAGE}\n"), 2));
    };
    if args.switch("--help") || command == "help" {
        return Ok((format!("{USAGE}\n"), 0));
    }
    if command == "pack-version" {
        args.known(&[])?;
        let pack = args.positional.get(1).ok_or("Usage: pack-version <pack folder> [VERSION|major|minor|patch]")?;
        if args.positional.len() > 3 {
            return Err("Usage: pack-version <pack folder> [VERSION|major|minor|patch]".into());
        }
        let (id, before, after, written) =
            pack_version::pack_version(std::path::Path::new(pack), args.positional.get(2).map(String::as_str), args.switch("--dry-run"))?;
        let text = if args.switch("--json") {
            format!("{}\n", json!({"pack": id, "version": before, "new": after, "written": written}))
        } else if before == after {
            format!("{id}: version {before}\n")
        } else {
            format!("{id}: version {before} -> {after}{}\n", if written { "" } else { " (not written)" })
        };
        return Ok((text, 0));
    }
    if command == "pack-export" {
        args.known(&[])?;
        let [_, pack, destination] = args.positional.as_slice() else {
            return Err("Usage: pack-export <pack folder> <destination folder>".into());
        };
        let (pack, destination) = (std::path::Path::new(pack), std::path::Path::new(destination));
        let mods = pack.parent().ok_or("the pack folder has no parent folder")?;
        let id = pack.file_name().ok_or("name the pack folder")?.to_string_lossy();
        let exported = crate::assets::archive::export(mods, &id, destination, None)?;
        let text = if args.switch("--json") {
            format!("{}\n", json!({"archive": exported.path, "sha256": exported.sha256, "version": exported.version}))
        } else {
            format!("wrote {} (version {}, SHA-256 {})\n", exported.path.display(), exported.version, exported.sha256)
        };
        return Ok((text, 0));
    }
    if command == "line-draft" || command == "yard-draft" {
        use crate::assets::authoring::model_draft::line::DraftKind;
        let line = command == "line-draft";
        args.known(if line { &["--family"] } else { &["--lamp", "--use"] })?;
        let uses = args.all("--use");
        let uses: Vec<&str> = uses.iter().map(String::as_str).collect();
        let usage = format!("Usage: {command} <pack folder> <model folder>...");
        let [_, pack, models @ ..] = args.positional.as_slice() else {
            return Err(usage);
        };
        if models.is_empty() {
            return Err(usage);
        }
        let pack = std::path::Path::new(pack);
        if !pack.join("pack.toml").is_file() {
            return Err(format!("{}: no pack.toml", pack.display()));
        }
        let (mut drafted, mut skipped) = (Vec::new(), Vec::new());
        for folder in models {
            let sidecars = crate::assets::authoring::model_draft::line::sidecars(std::path::Path::new(folder))?;
            if sidecars.is_empty() {
                skipped.push(json!({"sidecar": folder, "why": "no <model>/export/<model>.model.json with the model's facts"}));
            }
            for sidecar in sidecars {
                let kind = if line {
                    DraftKind::Line(args.value("--family"))
                } else {
                    DraftKind::Yard(args.switch("--front"), args.value("--lamp"), &uses)
                };
                match crate::assets::authoring::model_draft::line::draft(&sidecar, pack, kind, args.switch("--dry-run")) {
                    Ok(line) => drafted.push(line),
                    Err(why) => skipped.push(json!({"sidecar": sidecar, "why": why})),
                }
            }
        }
        let status = if drafted.is_empty() { 2 } else { 0 };
        let report = json!({"drafted": drafted, "skipped": skipped});
        let text = if args.switch("--json") {
            format!("{}\n", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?)
        } else {
            let mut out = String::new();
            for line in &drafted {
                out.push_str(&format!("drafted {} ({})\n", line["asset"].as_str().unwrap_or_default(), line["role"].as_str().unwrap_or_default()));
            }
            for line in &skipped {
                out.push_str(&format!("skipped {}: {}\n", line["sidecar"].as_str().unwrap_or_default(), line["why"].as_str().unwrap_or_default()));
            }
            out
        };
        return Ok((text, status));
    }
    if command == "door-steps"
        && let Some(pack) = args.positional.get(1).filter(|p| std::path::Path::new(p).join("pack.toml").is_file())
    {
        args.known(&[])?;
        return door_steps::of_pack(std::path::Path::new(pack), args.switch("--write"), args.switch("--json"));
    }
    let models = if command == "chimneys" {
        args.known(&["--models"])?;
        let folder = args.value("--models").ok_or("Usage: chimneys <asset | pack folder> --models DIR [--write]")?;
        Some(chimneys::Models::read(std::path::Path::new(folder))?)
    } else {
        None
    };
    let write = args.switch("--write") && !args.switch("--dry-run");
    if let Some(models) = &models
        && let Some(pack) = args.positional.get(1).filter(|p| std::path::Path::new(p).join("pack.toml").is_file())
    {
        return chimneys::of_pack(std::path::Path::new(pack), models, write, args.switch("--json"));
    }
    if command == "plot-needs" {
        args.known(&[])?;
        let [_, path] = args.positional.as_slice() else {
            return Err("Usage: plot-needs <pack folder | folder of packs>".into());
        };
        let report = plot_needs::report(std::path::Path::new(path))?;
        let text = if args.switch("--json") {
            format!("{}\n", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?)
        } else {
            plot_needs::text(&report)
        };
        return Ok((text, 0));
    }
    let (folder, rest_from) = match (args.value("--pack"), args.value("--id")) {
        (Some(pack), Some(id)) => (PathBuf::from(pack).join("assets").join(id), 1),
        (None, None) => (
            PathBuf::from(args.positional.get(1).ok_or("Name the asset folder")?),
            2,
        ),
        _ => return Err("--pack and --id go together".into()),
    };
    let yard = command == "check" && line_check::is_lot_prop(&folder);
    if command == "check" && (yard || line_check::is_line_piece(&folder)) {
        args.known(&[])?;
        let report = if yard {
            line_check::yard_report(&folder)?
        } else {
            line_check::report(&folder)?
        };
        let status = i32::from(report["verdict"] != "ready");
        let text = if args.switch("--json") {
            format!("{}\n", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?)
        } else {
            line_check::text(&report)
        };
        return Ok((text, status));
    }
    let started = std::time::Instant::now();
    let mut asset = Asset::open(&folder)?;
    let rest = &args.positional[rest_from..];
    let json = args.switch("--json");
    let said = match command.as_str() {
        "check" => {
            args.known(&[])?;
            Rest(rest, "check <asset>").exactly(0)?;
            let report = check::report(&asset);
            let status = i32::from(report["verdict"] != "ready");
            let mut report = report;
            report["elapsed_ms"] = json!(started.elapsed().as_secs_f64() * 1000.0);
            report["foot_ways_ms"] = json!(foot_ways::derivation_ms(&asset));
            let text = if json {
                format!("{}\n", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?)
            } else {
                check::text(&report)
            };
            return Ok((text, status));
        }
        "plan" => {
            args.known(&["--out", "--scale"])?;
            Rest(rest, "plan <asset>").exactly(0)?;
            let scale = args.number("--scale")?.unwrap_or(16.0);
            if !(2.0..=64.0).contains(&scale) {
                return Err("--scale is 2 to 64 pixels a metre".into());
            }
            let report = check::report(&asset);
            let (canvas, notes) = plan::draw(&asset, &report, scale, args.switch("--solids"));
            let image = canvas.png()?;
            let out = args.value("--out").map(PathBuf::from).unwrap_or_else(|| {
                folder
                    .parent()
                    .unwrap_or(&folder)
                    .join(format!("{}.plan.png", folder.file_name().unwrap_or_default().to_string_lossy()))
            });
            std::fs::write(&out, image).map_err(|e| format!("{}: {e}", out.display()))?;
            let text = if json {
                format!("{}\n", json!({"plan": out, "verdict": report["verdict"], "notes": notes}))
            } else {
                let notes: String = notes.iter().map(|n| format!("note: {n}\n")).collect();
                format!("wrote {} ({})\n{notes}", out.display(), report["verdict"].as_str().unwrap_or_default())
            };
            return Ok((text, 0));
        }
        "plot" => {
            args.known(&["--out", "--scale"])?;
            Rest(rest, "plot <asset>").exactly(0)?;
            let scale = args.number("--scale")?.unwrap_or(8.0);
            if !(2.0..=64.0).contains(&scale) {
                return Err("--scale is 2 to 64 pixels a metre".into());
            }
            let mut report = plot::report(&asset)?;
            if let Some(out) = args.value("--out") {
                let entry = plot::registered(&asset)?;
                let out = PathBuf::from(out);
                std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
                let id = entry.manifest.asset_id.clone();
                let mut images = Vec::new();
                for sample in report["samples"].as_array().into_iter().flatten() {
                    let Some(canvas) = plot::draw(&entry, sample, scale) else { continue };
                    let file = out.join(format!("{id}.{}.plot.png", sample["name"].as_str().unwrap_or_default()));
                    std::fs::write(&file, canvas.png()?).map_err(|e| format!("{}: {e}", file.display()))?;
                    images.push(file.to_string_lossy().into_owned());
                }
                report["images"] = json!(images);
            }
            let text = if json {
                format!("{}\n", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?)
            } else {
                plot::text(&report)
            };
            return Ok((text, 0));
        }
        "round-trip" => {
            Rest(rest, "round-trip <asset>").exactly(0)?;
            let exported = asset.export_text()?;
            let same = exported == asset.text;
            let text = line_diff(&asset.text, &exported);
            let text = if json {
                format!("{}\n", json!({"asset": asset.qualified_id(), "identical": same, "diff": text}))
            } else if same {
                format!("{}: the editor's export is byte identical\n", asset.qualified_id())
            } else {
                format!("{}: the editor's export differs:\n{text}", asset.qualified_id())
            };
            return Ok((text, i32::from(!same)));
        }
        "door-steps" => {
            args.known(&[])?;
            Rest(rest, "door-steps <asset> [--write]").exactly(0)?;
            let found = door_steps::of_asset(&asset, args.switch("--write"))?;
            return Ok((door_steps::text(&[found], json)?, 0));
        }
        "chimneys" => {
            Rest(rest, "chimneys <asset> --models DIR [--write]").exactly(0)?;
            let models = models.as_ref().ok_or("chimneys needs --models DIR")?;
            let found = chimneys::of_asset(&mut asset, models, write)?;
            return chimneys::answer(&[found], write, json);
        }
        "copy-asset" => {
            args.known(&["--name"])?;
            let r = Rest(rest, "copy-asset <asset> NEW_ID [--name DISPLAY]");
            r.exactly(1)?;
            let copy = ops::copy_asset(&asset, r.text(0)?, args.value("--name"))?;
            let said = format!("copied to {}", copy.dir.display());
            return finish(&copy, said, &args, true);
        }
        "batch" => {
            let r = Rest(rest, "batch <asset> FILE|-");
            r.exactly(1)?;
            let script = match r.text(0)? {
                "-" => std::io::read_to_string(std::io::stdin()).map_err(|e| e.to_string())?,
                file => std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?,
            };
            batch(&mut asset, &script)?
        }
        _ => edit(&mut asset, &command, rest, &args)?,
    };
    if args.switch("--dry-run") {
        return dry_run(&asset, said, &args);
    }
    asset.write()?;
    finish(&asset, said, &args, true)
}

// Edit commands one per line (` # ` starts a comment), applied in order to the document in memory
// and written once: the editor's document may pass through states that do not export (a lot
// deepened before its Driveways are put back on the street edge), a file may not.
fn batch(asset: &mut Asset, script: &str) -> Result<String, String> {
    let mut said = Vec::new();
    for (number, line) in script.lines().enumerate() {
        // A comment is a line starting with `#` or ` # ` to the end; `#2` picks an entry.
        let line = line.split(" # ").next().unwrap_or_default().trim();
        if line.is_empty() || line.starts_with("# ") || line == "#" {
            continue;
        }
        let words = split_words(line).map_err(|e| format!("line {}: {e}", number + 1))?;
        let args = Args::parse(&words).map_err(|e| format!("line {}: {e}", number + 1))?;
        let command = args.positional.first().cloned().unwrap_or_default();
        if matches!(command.as_str(), "check" | "plan" | "round-trip" | "copy-asset" | "batch") {
            return Err(format!("line {}: {command} cannot run inside a batch", number + 1));
        }
        let message = edit(asset, &command, &args.positional[1..], &args)
            .map_err(|e| format!("line {} ({line}): {e}", number + 1))?;
        said.push(message);
    }
    Ok(said.join("\n"))
}

// A line split into words at whitespace, with '...' and "..." quoting.
fn split_words(line: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote: Option<char> = None;
    for ch in line.chars() {
        match (quote, ch) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => word.get_or_insert_with(String::new).push(c),
            (None, '\'' | '"') => {
                quote = Some(ch);
                word.get_or_insert_with(String::new);
            }
            (None, c) if c.is_whitespace() => words.extend(word.take()),
            (None, c) => word.get_or_insert_with(String::new).push(c),
        }
    }
    if quote.is_some() {
        return Err("unclosed quote".into());
    }
    words.extend(word);
    Ok(words)
}

// The edit commands, applied to the document in memory.
pub(crate) fn edit(asset: &mut Asset, command: &str, rest: &[String], args: &Args) -> Result<String, String> {
    let anchor_fields = |args: &Args| -> Result<AnchorFields, String> {
        Ok(AnchorFields {
            name: args.value("--name").map(str::to_owned),
            yaw: args.number("--yaw")?,
            width: args.number("--width")?,
            length: args.number("--length")?,
            class: args.value("--class").map(str::to_owned),
        })
    };
    let fields = ["--name", "--yaw", "--width", "--length", "--class"];
    match command {
        "move-site" => {
            let r = Rest(rest, "move-site <asset> DX DZ");
            r.exactly(2)?;
            ops::move_site(asset, r.number(0)?, r.number(1)?)
        }
        "set-lot" => {
            let r = Rest(rest, "set-lot <asset> WIDTH DEPTH");
            r.exactly(2)?;
            let cells = |at| {
                r.text(at)?
                    .parse::<u16>()
                    .map_err(|_| "A lot size is a whole number of cells".to_owned())
            };
            ops::set_lot(asset, cells(0)?, cells(1)?)
        }
        "asset-set" => {
            let r = Rest(rest, "asset-set <asset> FAMILY");
            r.exactly(1)?;
            ops::set_asset_set(asset, r.text(0)?)
        }
        "set-type" => {
            args.known(&["--profile", "--service"])?;
            let r = Rest(rest, "set-type <asset> TYPE [--profile P] [--service S]");
            r.exactly(1)?;
            let service = args.value("--service").unwrap_or_default();
            ops::set_type(asset, r.text(0)?, service, args.value("--profile"))
        }
        "setback" => {
            let r = Rest(rest, "setback <asset> SURFACE on|off");
            r.exactly(2)?;
            let on = match r.text(1)? {
                "on" => true,
                "off" => false,
                other => return Err(format!("Expected on or off, not '{other}'")),
            };
            ops::set_setback(asset, r.text(0)?, on)
        }
        "material" => {
            let r = Rest(rest, "material <asset> SURFACE MATERIAL");
            r.exactly(2)?;
            ops::set_material(asset, r.text(0)?, r.text(1)?)
        }
        "yard-hedge" => {
            let r = Rest(rest, "yard-hedge <asset> low|medium|tall|none [EDGE]...");
            if rest.is_empty() {
                r.exactly(1)?;
            }
            ops::set_yard_hedge(asset, r.text(0)?, &rest[1..])
        }
        "pile-bed" => {
            let r = Rest(rest, "pile-bed <asset> X0 Z0 X1 Z1 STACK LOW | pile-bed <asset> none");
            if rest.len() == 1 && rest[0] == "none" {
                return ops::set_pile_bed(asset, None);
            }
            r.exactly(6)?;
            let rect = [r.number(0)?, r.number(1)?, r.number(2)?, r.number(3)?];
            ops::set_pile_bed(asset, Some((rect, [r.text(4)?, r.text(5)?])))
        }
        "pull-over" => {
            let r = Rest(rest, "pull-over <asset> X0 Z0 X1 Z1 | pull-over <asset> none");
            if rest.len() == 1 && rest[0] == "none" {
                return ops::set_pull_over(asset, None);
            }
            r.exactly(4)?;
            ops::set_pull_over(asset, Some([r.number(0)?, r.number(1)?, r.number(2)?, r.number(3)?]))
        }
        "add-surface" => {
            args.known(&["--name"])?;
            let r = Rest(rest, "add-surface <asset> MATERIAL X0 Z0 X1 Z1 [--name N] [--setback]");
            r.exactly(5)?;
            let name = args.value("--name");
            ops::add_surface(asset, r.text(0)?, r.point(1)?, r.point(3)?, name, args.switch("--setback"))
        }
        "set-rect" => {
            let r = Rest(rest, "set-rect <asset> SURFACE X0 Z0 X1 Z1");
            r.exactly(5)?;
            ops::set_rectangle(asset, r.text(0)?, r.point(1)?, r.point(3)?)
        }
        "set-vertex" => {
            let r = Rest(rest, "set-vertex <asset> SURFACE I X Z");
            r.exactly(4)?;
            ops::set_vertex(asset, r.text(0)?, r.index(1)?, r.point(2)?)
        }
        "insert-vertex" => {
            let r = Rest(rest, "insert-vertex <asset> SURFACE AFTER X Z");
            r.exactly(4)?;
            ops::edit_vertex(asset, r.text(0)?, r.index(1)?, Some(r.point(2)?))
        }
        "delete-vertex" => {
            let r = Rest(rest, "delete-vertex <asset> SURFACE I");
            r.exactly(2)?;
            ops::edit_vertex(asset, r.text(0)?, r.index(1)?, None)
        }
        "move-surface" => {
            let r = Rest(rest, "move-surface <asset> SURFACE DX DZ");
            r.exactly(3)?;
            ops::move_surface(asset, r.text(0)?, r.number(1)?, r.number(2)?)
        }
        "doors-from-facts" => {
            args.known(&["--facts"])?;
            Rest(rest, "doors-from-facts <asset> [--facts FILE|FOLDER]").exactly(0)?;
            ops::doors_from_facts(asset, args.value("--facts"))
        }
        "add-anchor" => {
            args.known(&fields)?;
            let r = Rest(rest, "add-anchor <asset> KIND X Z [options]");
            r.exactly(3)?;
            ops::add_anchor(asset, r.text(0)?, r.point(1)?, &anchor_fields(args)?)
        }
        "set-anchor" => {
            args.known(&["--at", "--yaw", "--width", "--length", "--class"])?;
            let r = Rest(rest, "set-anchor <asset> ANCHOR [--at X Z] [options]");
            r.exactly(1)?;
            ops::set_anchor(asset, r.text(0)?, at_value(args)?, &anchor_fields(args)?)
        }
        "part" => {
            args.known(&["--at", "--yaw", "--carry"])?;
            let r = Rest(rest, "part <asset> PART [--at X Z] [--yaw DEG] [--carry ANCHOR]...");
            r.exactly(1)?;
            ops::set_part(asset, r.text(0)?, at_value(args)?, args.number("--yaw")?, &args.all("--carry"))
        }
        "move-anchor" => {
            args.known(&["--carry", "--carry-route"])?;
            let r = Rest(rest, "move-anchor <asset> ANCHOR X Z [--carry BAY]... [--carry-route BAY]...");
            r.exactly(3)?;
            ops::move_anchor(asset, r.text(0)?, r.point(1)?, &args.all("--carry"), &args.all("--carry-route"))
        }
        "remove" => {
            let r = Rest(rest, "remove <asset> part|anchor|surface NAME");
            r.exactly(2)?;
            ops::remove(asset, collection(r.text(0)?)?, r.text(1)?)
        }
        "remove-override" => {
            args.known(&["--scheme"])?;
            let r = Rest(rest, "remove-override <asset> PART [--scheme ID]");
            r.exactly(1)?;
            ops::remove_override(asset, r.text(0)?, args.value("--scheme"))
        }
        "rename" => {
            let r = Rest(rest, "rename <asset> part|anchor|surface NAME NEW");
            r.exactly(3)?;
            ops::rename(asset, collection(r.text(0)?)?, r.text(1)?, r.text(2)?)
        }
        "route" => {
            args.known(&["--way", "--before", "--after", "--radius", "--angle", "--side"])?;
            let r = Rest(rest, "route <asset> BAY OP [arguments]");
            let way_in = match args.value("--way").unwrap_or("in") {
                "in" => true,
                "out" => false,
                other => return Err(format!("--way is in or out, not '{other}'")),
            };
            let edit = |op: &str, waypoint: Option<usize>, point: Option<[f64; 2]>, value: &str| RouteOp::Edit {
                op: op.into(),
                way_in,
                waypoint,
                point,
                value: value.into(),
            };
            let op = match r.text(1)? {
                "add" => {
                    r.exactly(4)?;
                    edit("add", args.index("--before")?, Some(r.point(2)?), "")
                }
                "move" => {
                    r.exactly(5)?;
                    edit("move", Some(r.index(2)?), Some(r.point(3)?), "")
                }
                "delete" => {
                    r.exactly(3)?;
                    edit("delete", Some(r.index(2)?), None, "")
                }
                "exit" | "stand" => {
                    r.exactly(3)?;
                    edit(r.text(1)?, None, None, r.text(2)?)
                }
                "unpin" => {
                    r.exactly(2)?;
                    edit("unpin", None, None, "")
                }
                "clear" => {
                    r.exactly(2)?;
                    RouteOp::Clear { way_in }
                }
                "pin" => {
                    r.exactly(2)?;
                    RouteOp::Pin
                }
                "propose" => {
                    r.exactly(2)?;
                    RouteOp::Propose
                }
                "arc" => {
                    r.exactly(2)?;
                    let need = |name: &str| args.number(name)?.ok_or(format!("arc needs {name}"));
                    RouteOp::Arc {
                        way_in,
                        after: args.index("--after")?,
                        radius: need("--radius")?,
                        angle: need("--angle")?,
                        left: match args.value("--side") {
                            Some("left") => true,
                            Some("right") => false,
                            _ => return Err("An arc turns --side left or right".into()),
                        },
                    }
                }
                other => return Err(format!("Unknown route op '{other}'")),
            };
            ops::route(asset, r.text(0)?, &op)
        }
        "add-setback-strip" => {
            args.known(&["--to", "--width", "--name", "--material"])?;
            Rest(rest, "add-setback-strip <asset> --to ANCHOR --width W").exactly(0)?;
            ops::add_setback_strip(
                asset,
                args.value("--to").ok_or("add-setback-strip needs --to ANCHOR")?,
                args.number("--width")?.ok_or("add-setback-strip needs --width W")?,
                args.value("--name"),
                args.value("--material").unwrap_or("asphalt"),
            )
        }
        "footprint" => {
            args.known(&["--sidecar"])?;
            let r = Rest(rest, "footprint <asset> PART model [--sidecar FILE] | mesh | solid X0 Z0 X1 Z1 | box");
            let sidecar = args.value("--sidecar");
            let source = match r.text(1)? {
                "model" => footprint::Source::Model { sidecar },
                other if sidecar.is_some() => return Err(format!("{other} takes no --sidecar")),
                "solid" => {
                    r.exactly(6)?;
                    let [x0, z0] = r.point(2)?.map(|v| v as f32);
                    let [x1, z1] = r.point(4)?.map(|v| v as f32);
                    footprint::Source::Solid([[x0, z0], [x1, z1]])
                }
                "box" => footprint::Source::Box,
                "mesh" => footprint::Source::Mesh,
                other => return Err(format!("Expected model, mesh, solid or box, not '{other}'")),
            };
            if !matches!(source, footprint::Source::Solid(_)) {
                r.exactly(2)?;
            }
            footprint::footprint(asset, r.text(0)?, source)
        }
        "passage" => {
            let usage = "passage <asset> PART add | delete PASSAGE | set PASSAGE FIELD VALUE";
            let r = Rest(rest, usage);
            let op = match r.text(1)? {
                "add" => {
                    r.exactly(2)?;
                    PassageOp::Add
                }
                "delete" => {
                    r.exactly(3)?;
                    PassageOp::Delete { passage: r.text(2)?.into() }
                }
                "set" => {
                    r.exactly(5)?;
                    PassageOp::Set {
                        passage: r.text(2)?.into(),
                        field: r.text(3)?.into(),
                        value: r.text(4)?.into(),
                    }
                }
                other => return Err(format!("Unknown passage op '{other}'")),
            };
            ops::passage(asset, r.text(0)?, &op)
        }
        other => Err(format!("Unknown command '{other}'\n{USAGE}")),
    }
}

// The `--at X Z` point, when given.
fn at_value(args: &Args) -> Result<Option<[f64; 2]>, String> {
    args.value("--at")
        .map(|v| {
            let mut parts = v.split(' ');
            Ok([
                parse_number(parts.next().unwrap_or_default(), "--at")?,
                parse_number(parts.next().unwrap_or_default(), "--at")?,
            ])
        })
        .transpose()
}

// The lines only one of two manifests has: `- ` the first's, `+ ` the second's.
fn line_diff(old: &str, new: &str) -> String {
    let old: Vec<&str> = old.lines().collect();
    let new: Vec<&str> = new.lines().collect();
    let mut text = String::new();
    for line in old.iter().filter(|l| !new.contains(l)) {
        text.push_str(&format!("- {line}\n"));
    }
    for line in new.iter().filter(|l| !old.contains(l)) {
        text.push_str(&format!("+ {line}\n"));
    }
    text
}

// An edit not written: the manifest lines it would change and, with `--check`, the check of
// the edited document, so an agent can try an edit and see its verdict before keeping it.
fn dry_run(asset: &Asset, said: String, args: &Args) -> Result<(String, i32), String> {
    let diff = line_diff(&asset.text, &asset.export_text()?);
    let check = args.switch("--check").then(|| check::report(asset));
    let status = check.as_ref().map_or(0, |report| i32::from(report["verdict"] != "ready"));
    if args.switch("--json") {
        let out = json!({"ok": true, "message": said, "written": false, "diff": diff, "check": check});
        return Ok((format!("{}\n", serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?), status));
    }
    let mut text = format!("{said}\n--- asset.toml not written; the lines it would change:\n{diff}");
    if let Some(report) = &check {
        text.push_str(&check::text(report));
    }
    Ok((text, status))
}

// The message after a written edit, with the check's verdict when asked.
fn finish(asset: &Asset, said: String, args: &Args, wrote: bool) -> Result<(String, i32), String> {
    let file = asset.dir.join("asset.toml");
    let mut status = 0;
    let check = args.switch("--check").then(|| check::report(asset));
    if let Some(report) = &check {
        status = i32::from(report["verdict"] != "ready");
    }
    if args.switch("--json") {
        let out = json!({"ok": true, "message": said, "file": file, "written": wrote, "check": check});
        return Ok((format!("{}\n", serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?), status));
    }
    let mut text = format!("{said}\nwrote {}\n", file.display());
    if let Some(report) = &check {
        text.push_str(&check::text(report));
    }
    Ok((text, status))
}
