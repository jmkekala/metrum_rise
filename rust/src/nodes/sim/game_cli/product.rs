// SPDX-License-Identifier: GPL-3.0-or-later

//! `product FILE --out DIR`: a product file's steps run by this build, written as canonical JSON
//! lines to `DIR/product.jsonl` (no times or paths: those go to `DIR/product.side.json`), so two
//! builds' products compare line by line. A step is a scene spec (optionally swept over
//! `climb` and `across`), a save with packs and ops, or a `place` sweep; each scene or save step
//! runs its `queries`: `scene` (the lot rows), `stage` (its operations' reports), `save` (the
//! save's SHA-256), or any `query`.
//! A query this build lacks stops the run with status 3, naming it.

use super::output::sha256;
use super::packs::{guard_path, load_packs, resolve};
use super::query::{QUERIES, load_save, save_clock};
use super::scene::{Built, SceneSpec, build};
use super::stage::Stage;
use super::{Args, Failure, Outcome};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProductFile {
    v: u32,
    steps: Vec<Step>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Step {
    #[serde(default)]
    scene: Option<String>,
    #[serde(default)]
    sweep: Option<Sweep>,
    #[serde(default)]
    save: Option<String>,
    #[serde(default)]
    packs: Vec<String>,
    #[serde(default)]
    ops: Vec<Value>,
    #[serde(default)]
    place: Option<String>,
    #[serde(default)]
    climb: Option<String>,
    #[serde(default)]
    across: Option<String>,
    #[serde(default)]
    queries: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Sweep {
    #[serde(default)]
    climb: Vec<f32>,
    #[serde(default)]
    across: Vec<f32>,
}

// Checks every query a step names before any runs.
fn check_queries(step: &Step) -> Outcome<()> {
    for query in &step.queries {
        if !["scene", "stage", "save"].contains(&query.as_str()) && !QUERIES.contains(&query.as_str()) {
            return Err(Failure::missing_query(query));
        }
    }
    Ok(())
}

// Runs `step`'s queries on a built scene, appending a line per row and summary.
fn run_queries(built: &mut Built, step: &Step, head: &Value, save_to: &Path, lines: &mut Vec<Value>) -> Outcome<()> {
    let mut line = |query: &str, key: Value, row: Value| {
        let mut l = head.clone();
        l["query"] = query.into();
        l["key"] = key;
        l["row"] = row;
        lines.push(l);
    };
    for query in &step.queries {
        match query.as_str() {
            "scene" | "stage" => {
                let rows = if query == "scene" { &built.lots } else { &built.stage };
                for (k, row) in rows.iter().enumerate() {
                    line(query, k.into(), row.clone());
                }
            }
            "save" => {
                let sha = super::scene::save(&mut built.core, save_to)?;
                line(query, "sha256".into(), sha.into());
            }
            kind => {
                let (rows, summary) = super::query::run(&mut built.core, &built.clock, kind, true, None)?;
                for (k, row) in rows.into_iter().enumerate() {
                    line(query, k.into(), row);
                }
                line(query, "summary".into(), summary);
            }
        }
    }
    Ok(())
}

/// `product FILE --out DIR`.
pub(super) fn command(args: &Args) -> Outcome<(String, i32)> {
    args.known(&[])?;
    let file = Path::new(args.positional(1, "product file")?);
    let dir = Path::new(args.value("--out").ok_or("product needs --out DIR")?);
    guard_path(file)?;
    guard_path(dir)?;
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let product: ProductFile = serde_json::from_str(&text).map_err(|e| format!("product file: {e}"))?;
    if product.v != 1 {
        return Err(format!("product file version {} (this build reads 1)", product.v).into());
    }
    for step in &product.steps {
        check_queries(step)?;
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let base = file.parent().map(Path::to_path_buf).unwrap_or_default();
    let mut lines = Vec::new();
    let mut report = String::new();
    let mut seconds = Vec::new();
    for (index, step) in product.steps.iter().enumerate() {
        let started = std::time::Instant::now();
        let before = lines.len();
        let save_to = dir.join(format!("step{index}.sqlite"));
        if let Some(scene) = &step.scene {
            let path = resolve(&base, scene);
            let spec = SceneSpec::read(&path)?;
            let spec_base = path.parent().map(Path::to_path_buf).unwrap_or_default();
            let (entries, _) = load_packs(&spec.packs, &spec_base)?;
            let (climbs, acrosses) = match &step.sweep {
                Some(sweep) => (sweep.climb.clone(), sweep.across.clone()),
                None => (Vec::new(), Vec::new()),
            };
            let climbs = if climbs.is_empty() { vec![spec.world.climb] } else { climbs };
            let acrosses = if acrosses.is_empty() { vec![spec.world.across] } else { acrosses };
            for &across in &acrosses {
                for &climb in &climbs {
                    let mut cell = spec.clone();
                    cell.world.climb = climb;
                    cell.world.across = across;
                    let mut built = build(&cell, &spec_base, &entries)?;
                    let head = json!({"step": index, "cell": {"climb": climb, "across": across}});
                    run_queries(&mut built, step, &head, &save_to, &mut lines)?;
                }
            }
        } else if let Some(save) = &step.save {
            let (entries, _) = load_packs(&step.packs, &base)?;
            let path = resolve(&base, save);
            let mut built = Built { core: load_save(&path, &entries)?, lots: Vec::new(), clock: save_clock(&path), stage: Vec::new() };
            Stage { core: &mut built.core, lots: &[], clock: &mut built.clock, report: &mut built.stage }.apply(&step.ops)?;
            let head = json!({"step": index, "cell": null});
            run_queries(&mut built, step, &head, &save_to, &mut lines)?;
        } else if let Some(asset) = &step.place {
            let packs = if step.packs.is_empty() { vec!["test".into(), "test:setback".into()] } else { step.packs.clone() };
            let (entries, _) = load_packs(&packs, &base)?;
            let asset = super::packs::find_asset(&entries, asset)?;
            let climbs = super::place::grades(step.climb.as_deref().unwrap_or("0:0.26:0.01"))?;
            let acrosses = super::place::grades(step.across.as_deref().unwrap_or("0,0.1"))?;
            let cells: Vec<super::place::Cell> = acrosses
                .iter()
                .flat_map(|&across| climbs.iter().flat_map(move |&climb| {
                    [1.0, -1.0].map(|side| super::place::Cell { climb, across, side })
                }))
                .collect();
            let rows = super::place::sweep(&entries, &asset, &cells, 0.0);
            let summary = super::place::summarise(&asset, &rows);
            for (k, row) in rows.into_iter().enumerate() {
                lines.push(json!({"step": index, "cell": null, "query": "place", "key": k, "row": row}));
            }
            lines.push(json!({"step": index, "cell": null, "query": "place", "key": "summary", "row": summary}));
        } else {
            return Err(format!("step {index} names no scene, save or place").into());
        }
        seconds.push(started.elapsed().as_secs_f64());
        report.push_str(&format!("step {index}: {} lines\n", lines.len() - before));
    }
    let mut text = String::new();
    for line in &mut lines {
        super::output::tidy(line);
        text.push_str(&line.to_string());
        text.push('\n');
    }
    std::fs::write(dir.join("product.jsonl"), &text).map_err(|e| format!("{}: {e}", dir.display()))?;
    std::fs::write(
        dir.join("product.side.json"),
        format!("{}\n", json!({"v": 1, "file": file.to_string_lossy(), "seconds": seconds})),
    )
    .map_err(|e| format!("{}: {e}", dir.display()))?;
    report.push_str(&format!("{} lines  sha256={}\n", lines.len(), sha256(text.as_bytes())));
    Ok((report, 0))
}
