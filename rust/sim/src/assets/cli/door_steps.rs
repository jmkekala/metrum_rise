// SPDX-License-Identifier: GPL-3.0-or-later

//! `door-steps` (`RENDER-149`): what the export's measuring finds before a building's main
//! entrance, for one asset or every building of a pack, and with `--write` the export written.
//! The measurement is `authoring::door_steps`; this only asks and says. O(the models' triangles).

use super::document::Asset;
use crate::assets::authoring::door_steps::DoorSteps;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// One building's door as found.
pub(super) struct Door {
    id: String,
    found: DoorSteps,
    // The lines the export changes, those of the steps left out.
    other_lines: usize,
    written: bool,
    took_ms: f64,
}

/// Measures the building `asset` and, with `write`, writes its export where the steps in the
/// file are not those found.
pub(super) fn of_asset(asset: &Asset, write: bool) -> Result<Door, String> {
    let started = std::time::Instant::now();
    let (text, found) = asset.export()?;
    let took_ms = started.elapsed().as_secs_f64() * 1000.0;
    let split = |text: &str| -> (Vec<String>, Vec<String>) {
        text.lines().map(str::to_owned).partition(|line| line.starts_with("steps = "))
    };
    let ((old_steps, before), (new_steps, after)) = (split(&asset.text), split(&text));
    let same = before.iter().zip(&after).filter(|(a, b)| a == b).count();
    let written = write && old_steps != new_steps;
    if written {
        asset.write()?;
    }
    let id = asset.params()["asset_id"].as_str().unwrap_or_default().to_owned();
    Ok(Door { id, found, other_lines: before.len().max(after.len()) - same, written, took_ms })
}

/// [`of_asset`] for every building of the pack folder `pack`, in folder order. Exit status 1 when
/// one of them could not be read or exported.
pub(super) fn of_pack(pack: &Path, write: bool, as_json: bool) -> Result<(String, i32), String> {
    let mut doors = Vec::new();
    let mut failed = String::new();
    for folder in building_folders(pack)? {
        match Asset::open(&folder).and_then(|asset| of_asset(&asset, write)) {
            Ok(door) => doors.push(door),
            Err(error) => failed.push_str(&format!("{}: {error}\n", folder.display())),
        }
    }
    eprint!("{failed}");
    Ok((text(&doors, as_json)?, i32::from(!failed.is_empty())))
}

/// The folders of the pack folder `pack` that hold a building, in folder order.
pub(super) fn building_folders(pack: &Path) -> Result<Vec<PathBuf>, String> {
    let mut folders: Vec<_> = std::fs::read_dir(pack.join("assets"))
        .map_err(|e| format!("{}: {e}", pack.display()))?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|folder| {
            std::fs::read_to_string(folder.join("asset.toml"))
                .is_ok_and(|text| text.lines().any(|line| line.trim() == "[building]"))
        })
        .collect();
    folders.sort();
    Ok(folders)
}

/// The answer: a line a building, or a JSON array with the surface as read.
pub(super) fn text(doors: &[Door], as_json: bool) -> Result<String, String> {
    if as_json {
        let rows: Vec<Value> = doors
            .iter()
            .map(|door| {
                json!({"asset_id": door.id, "steps": door.found.steps, "note": door.found.note,
                       "surface": door.found.surface, "other_lines": door.other_lines,
                       "written": door.written, "took_ms": door.took_ms})
            })
            .collect();
        return serde_json::to_string_pretty(&rows).map(|text| text + "\n").map_err(|e| e.to_string());
    }
    let mut out = String::new();
    for door in doors {
        out.push_str(&format!("{}: {}", door.id, door.found.words()));
        if door.other_lines > 0 {
            out.push_str(&format!("; the export changes {} other lines", door.other_lines));
        }
        out.push_str(if door.written { "; written\n" } else { "\n" });
    }
    Ok(out)
}
