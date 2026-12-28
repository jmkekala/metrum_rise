// SPDX-License-Identifier: GPL-3.0-or-later

//! Where a scene's assets come from: the hillside fixture's kinds from the embedded frozen test
//! pack (`test`, `test:setback`, `TOOLS-57`), a checkout's city packs (`fixture:REPO`) or city
//! stock (`stock:REPO`, a populated city's), a manifest mirror file (`mirrored_entries`' form),
//! or pack folders read directly, each part's
//! imported bounds from its LOD0 model through `glb_bounds` (the reader the asset tool uses,
//! written to match the game's import). The guard refuses any path inside the player's Godot
//! profile (exit status 4): the tool reads copies only and never writes to a pack.

use super::output::answer;
use super::{Args, Failure, Outcome};
use crate::assets::AssetManifest;
use crate::assets::authoring::glb_bounds::glb_bounds;
use crate::assets::test_pack::mirrored_entries;
use crate::assets::test_pack::{hillside_entries, hillside_setback_entries};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// One registry entry: pack id, manifest (its parts' bounds set), asset folder.
pub(super) type Entry = (String, AssetManifest, String);

/// The entries of `packs` in order, and the warnings (unreadable models, skipped assets).
/// Relative paths resolve against `base`.
pub(super) fn load_packs(packs: &[String], base: &Path) -> Outcome<(Vec<Entry>, Vec<String>)> {
    let mut entries = Vec::new();
    let mut warnings = Vec::new();
    for pack in packs {
        match pack.as_str() {
            "test" => entries.extend(hillside_entries()?),
            "test:setback" => entries.extend(hillside_setback_entries()?),
            fixture if fixture.starts_with("fixture:") => {
                let repository = resolve(base, &fixture["fixture:".len()..]);
                guard_path(&repository)?;
                entries.extend(crate::nodes::sim::core::fixture_entries(&repository)?);
            }
            stock if stock.starts_with("stock:") => {
                let repository = resolve(base, &stock["stock:".len()..]);
                guard_path(&repository)?;
                entries.extend(crate::nodes::sim::core::stock_entries(&repository)?);
            }
            path => {
                let path = resolve(base, path);
                guard_path(&path)?;
                if path.is_file() {
                    let text = std::fs::read_to_string(&path)
                        .map_err(|e| format!("{}: {e}", path.display()))?;
                    entries.extend(mirrored_entries(&text, false)?);
                } else {
                    entries.extend(pack_folder_entries(&path, &mut warnings)?);
                }
            }
        }
    }
    Ok((entries, warnings))
}

/// `path` against `base` unless absolute; a leading `$NAME` is the environment variable.
pub(super) fn resolve(base: &Path, path: &str) -> PathBuf {
    let expanded = match path.strip_prefix('$') {
        Some(rest) => {
            let (name, tail) = rest.split_once('/').unwrap_or((rest, ""));
            match std::env::var(name) {
                Ok(value) if tail.is_empty() => value,
                Ok(value) => format!("{value}/{tail}"),
                Err(_) => path.to_owned(),
            }
        }
        None => path.to_owned(),
    };
    let expanded = PathBuf::from(expanded);
    if expanded.is_absolute() {
        expanded
    } else {
        base.join(expanded)
    }
}

// A pack folder (with `pack.toml`) or a mods folder of packs, each asset's parts given their
// LOD0 model's bounds.
fn pack_folder_entries(path: &Path, warnings: &mut Vec<String>) -> Outcome<Vec<Entry>> {
    let packs = if path.join("pack.toml").is_file() {
        crate::assets::scanner::scan_pack(path, warnings).into_iter().collect()
    } else {
        let scan = crate::assets::scan_pack_dir(path);
        warnings.extend(scan.warnings);
        scan.packs
    };
    if packs.is_empty() {
        return Err(format!("no pack in '{}'", path.display()).into());
    }
    let mut entries = Vec::new();
    for pack in packs {
        for (mut manifest, dir) in pack.assets {
            set_model_bounds(&mut manifest, Path::new(&dir), warnings);
            entries.push((pack.pack.pack_id.clone(), manifest, dir));
        }
    }
    Ok(entries)
}

// Each part's imported bounds from its first LOD's model, as the game's import sets them.
fn set_model_bounds(manifest: &mut AssetManifest, dir: &Path, warnings: &mut Vec<String>) {
    for part in &mut manifest.mesh_parts {
        let Some(lod) = part.lods.first() else {
            continue;
        };
        match glb_bounds(&dir.join(&lod.file)) {
            Ok(bounds) => part.imported_bounds = Some(bounds),
            Err(error) => warnings.push(error),
        }
    }
}

/// The asset folder `dir` (holding `asset.toml`, inside a pack's folder) as one entry.
pub(super) fn asset_folder_entry(dir: &Path) -> Outcome<(Entry, Vec<String>)> {
    guard_path(dir)?;
    let manifest_path = dir.join("asset.toml");
    let text = std::fs::read_to_string(&manifest_path)
        .map_err(|e| format!("{}: {e}", manifest_path.display()))?;
    let mut manifest: AssetManifest = text
        .parse()
        .map_err(|e| format!("{}: {e}", manifest_path.display()))?;
    let pack_dir = dir
        .ancestors()
        .skip(1)
        .find(|p| p.join("pack.toml").is_file())
        .ok_or_else(|| format!("no pack.toml above '{}'", dir.display()))?;
    let pack_text = std::fs::read_to_string(pack_dir.join("pack.toml"))
        .map_err(|e| format!("{}: {e}", pack_dir.display()))?;
    let pack = crate::assets::PackManifest::from_str(&pack_text)
        .map_err(|e| format!("{}/pack.toml: {e}", pack_dir.display()))?;
    let mut warnings = Vec::new();
    set_model_bounds(&mut manifest, dir, &mut warnings);
    let dir = dir.to_string_lossy().into_owned();
    Ok(((pack.pack_id, manifest, dir), warnings))
}

/// The registered asset `wanted` names: a qualified id, or an asset id without its pack when
/// one entry has it.
pub(super) fn find_asset(entries: &[Entry], wanted: &str) -> Outcome<String> {
    let ids: Vec<String> = entries.iter().map(|(p, m, _)| m.qualified_id(p)).collect();
    if ids.iter().any(|id| id == wanted) {
        return Ok(wanted.to_owned());
    }
    let mut matches = ids.iter().filter(|id| id.split_once(':').is_some_and(|(_, a)| a == wanted));
    match (matches.next(), matches.next()) {
        (Some(id), None) => Ok(id.clone()),
        (Some(_), Some(_)) => Err(format!("'{wanted}' is in several packs; give its pack").into()),
        _ => Err(format!("no asset '{wanted}' in the packs").into()),
    }
}

// The player's Godot data folder and the real editor settings, which the tool never reads or
// writes: `None` without a home directory.
fn protected_roots() -> Vec<PathBuf> {
    let os = match std::env::consts::OS {
        "windows" => "Windows",
        "macos" => "macOS",
        _ => "Linux",
    };
    let env = |name: &str| std::env::var(name).ok();
    let mut roots = Vec::new();
    if let Some(data) = crate::debug::profile_guard::default_data_dir(os, env) {
        roots.push(data.join("godot/app_userdata").join(crate::debug::profile_guard::PLAYER_PROJECT_NAME));
    }
    if let Some(home) = env("HOME").filter(|h| !h.is_empty()) {
        roots.push(PathBuf::from(home).join(".config/godot"));
    }
    roots
}

// `path` made absolute and canonical as far as it exists: each `..` steps out of the real
// folder reached so far, the part that does not exist yet is taken as written.
fn canonical(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut walked = PathBuf::new();
    for part in absolute.components() {
        match part {
            std::path::Component::ParentDir => {
                if let Ok(real) = walked.canonicalize() {
                    walked = real;
                }
                walked.pop();
            }
            std::path::Component::CurDir => {}
            other => walked.push(other),
        }
    }
    let mut existing = walked.as_path();
    let mut rest = Vec::new();
    while existing.canonicalize().is_err() {
        match (existing.parent(), existing.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_owned());
                existing = parent;
            }
            _ => return walked,
        }
    }
    let found = existing.canonicalize().unwrap_or_else(|_| existing.to_path_buf());
    rest.iter().rev().fold(found, |acc, part| acc.join(part))
}

/// Whether `path` lies under `root`, both compared canonical as far as they exist.
pub(super) fn is_under(path: &Path, root: &Path) -> bool {
    canonical(path).starts_with(canonical(root))
}

/// Refuses (status 4) a path inside the player's Godot profile or editor settings.
pub(super) fn guard_path(path: &Path) -> Outcome<()> {
    for root in protected_roots() {
        if is_under(path, &root) {
            return Err(Failure::refused(format!(
                "'{}' is inside the player's profile ({}): use a copy",
                path.display(),
                root.display()
            )));
        }
    }
    Ok(())
}

// The bounds a dump or a fixture mirror gives, by `pack:asset|part`.
fn reference_bounds(text: &str) -> Outcome<BTreeMap<String, [[f32; 3]; 2]>> {
    let value: Value = serde_json::from_str(text).map_err(|e| format!("bounds file: {e}"))?;
    if value.get("assets").is_some() {
        let mut out = BTreeMap::new();
        for (pack, manifest, _) in mirrored_entries(text, false)? {
            for part in &manifest.mesh_parts {
                if let Some(bounds) = part.imported_bounds {
                    out.insert(format!("{}|{}", manifest.qualified_id(&pack), part.name), bounds);
                }
            }
        }
        return Ok(out);
    }
    serde_json::from_value(value).map_err(|e| format!("bounds file: {e}").into())
}

/// `bounds --packs LIST [--against FILE]`: each part's model bounds through `glb_bounds`;
/// against a bounds dump (`{"pack:asset|part": [min, max]}`, the game's imported bounds) or a
/// fixture mirror, the parts that differ, and how many are bitwise equal.
pub(super) fn bounds_command(args: &Args) -> Outcome<(String, i32)> {
    args.known(&["--packs", "--against", "--rows", "--where"])?;
    let packs = args.list("--packs");
    if packs.is_empty() {
        return Err("bounds needs --packs".into());
    }
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let (entries, warnings) = load_packs(&packs, &cwd)?;
    let ours: BTreeMap<String, [[f32; 3]; 2]> = entries
        .iter()
        .flat_map(|(pack, manifest, _)| {
            manifest.mesh_parts.iter().filter_map(move |part| {
                let key = format!("{}|{}", manifest.qualified_id(pack), part.name);
                part.imported_bounds.map(|b| (key, b))
            })
        })
        .collect();
    let mut rows = Vec::new();
    let mut summary = json!({"parts": ours.len(), "model_warnings": warnings.len()});
    match args.value("--against") {
        None => {
            for (key, b) in &ours {
                rows.push(json!({"part": key, "min": b[0], "max": b[1]}));
            }
        }
        Some(file) => {
            let path = resolve(&cwd, file);
            guard_path(&path)?;
            let text = std::fs::read_to_string(&path).map_err(|e| format!("{file}: {e}"))?;
            let theirs = reference_bounds(&text)?;
            let (mut compared, mut equal, mut worst) = (0, 0, 0.0f32);
            for (key, b) in &ours {
                let Some(t) = theirs.get(key) else {
                    continue;
                };
                compared += 1;
                let diff = (0..2)
                    .flat_map(|i| (0..3).map(move |j| (i, j)))
                    .map(|(i, j)| (b[i][j] - t[i][j]).abs())
                    .fold(0.0f32, f32::max);
                let bitwise = (0..2).all(|i| (0..3).all(|j| b[i][j].to_bits() == t[i][j].to_bits()));
                if bitwise {
                    equal += 1;
                } else {
                    worst = worst.max(diff);
                    rows.push(json!({"part": key, "ours": b, "theirs": t, "diff": diff}));
                }
            }
            summary["compared"] = compared.into();
            summary["bitwise_equal"] = equal.into();
            summary["largest_diff"] = worst.into();
            summary["only_ours"] = ours.keys().filter(|k| !theirs.contains_key(*k)).count().into();
            summary["only_theirs"] = theirs.keys().filter(|k| !ours.contains_key(*k)).count().into();
        }
    }
    let status = i32::from(summary.get("compared").is_some() && !rows.is_empty());
    Ok((answer(args, &rows, &summary, &["part"])?, status))
}
