// SPDX-License-Identifier: GPL-3.0-or-later

//! The test pack `kuopio-doors` (`PARCEL-13` round P13f, `docs/parcels.md` section 21.5): the
//! frozen test pack's nine models with facts (`godot/tests/mods/kuopio-test/model_sources/`),
//! each drafted in the building's manifest contract of generated plots: its manifest the draft's
//! rules on the model's facts and its role (`rules::params`), written through the editor's
//! export as a published draft is, and its model files the frozen asset's. The frozen pack stays
//! as frozen: its folder is pinned by its digests and replaced whole by a refresh, and the test
//! and benchmark cities name the packs they register, so this pack enters none of them.
//!
//! `the_doors_pack_is_the_draft_of_the_frozen_facts` proves every manifest is the draft's;
//! `write_the_doors_pack` (ignored) writes the pack again after a rule changes.

use super::rules::{PackIdentity, colour_path, params};
use super::sidecar::{Facts, Role};
use crate::assets::PackManifest;
use crate::assets::authoring::colours;
use crate::nodes::sim::asset_export::{ExportParams, validated_tomls};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// The pack's id.
pub(crate) const DOORS_PACK: &str = "kuopio-doors";

fn tests_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../godot/tests/mods")
}

// The frozen ledgers' asset ids, sorted.
fn ledgers() -> Vec<String> {
    let mut ids: Vec<String> = std::fs::read_dir(tests_dir().join("kuopio-test/model_sources"))
        .unwrap()
        .filter_map(|e| {
            e.ok()?
                .file_name()
                .to_str()?
                .strip_suffix(".json")
                .map(str::to_owned)
        })
        .collect();
    ids.sort();
    ids
}

// Whether `path` is a Git LFS pointer stub rather than the file (a checkout without LFS).
fn lfs_stub(path: &Path) -> bool {
    std::fs::read(path).is_ok_and(|b| b.starts_with(b"version https://git-lfs.github.com/spec/v1"))
}

/// The drafted `asset.toml` of the frozen ledger `asset_id` for this pack: the draft's params
/// (`rules::params`) from the ledger's facts and role, its pack id this pack's, the tiers'
/// material names read from the frozen asset's models, the colour paths made canonical and the
/// manifest written by the editor's export (`validated_tomls`), as `files::publish` writes a
/// draft. `None` without the LFS models.
pub(crate) fn drafted_toml(asset_id: &str) -> Option<String> {
    let mods = tests_dir();
    let frozen = mods.join("kuopio-test/assets").join(asset_id);
    let ledger: Value = serde_json::from_str(
        &std::fs::read_to_string(mods.join(format!("kuopio-test/model_sources/{asset_id}.json")))
            .unwrap(),
    )
    .unwrap();
    let facts = Facts::from_value(ledger["sidecar"].clone()).unwrap();
    if facts
        .lods
        .iter()
        .any(|lod| lfs_stub(&frozen.join(&lod.file)))
    {
        return None;
    }
    let mut role = ledger["role"].clone();
    role["pack_id"] = json!(DOORS_PACK);
    let role = Role::parse(role).unwrap();
    let pack = PackManifest::from_str(
        &std::fs::read_to_string(mods.join(DOORS_PACK).join("pack.toml")).unwrap(),
    )
    .unwrap();
    let identity = PackIdentity {
        name: &pack.display_name,
        author: &pack.author,
        version: &pack.version,
        license: &pack.license,
    };
    let materials: Vec<String> = (facts.lods.iter())
        .map(|lod| {
            colours::materials(&frozen.join(&lod.file)).unwrap()[0]
                .name
                .clone()
        })
        .collect();
    let params = params(&facts, &role, &identity, &materials).unwrap();
    let colour_sources: serde_json::Map<String, Value> = (facts.variants.iter())
        .map(|v| {
            let path = colour_path(&v.albedo);
            (path.clone(), json!(frozen.join(&path).to_string_lossy()))
        })
        .collect();
    let mut state = json!({"params": params, "colour_sources": colour_sources});
    colours::canonical_names(&mut state).unwrap();
    let export: ExportParams = serde_json::from_value(state["params"].clone()).unwrap();
    Some(validated_tomls(&export).unwrap().0)
}

// Every file of `from` but its manifest, copied into `to` (nested folders kept).
fn copy_models(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let (source, target) = (entry.path(), to.join(entry.file_name()));
        if entry.file_type().unwrap().is_dir() {
            copy_models(&source, &target);
        } else if entry.file_name() != "asset.toml" {
            std::fs::copy(&source, &target).unwrap();
        }
    }
}

/// Every asset of the pack is the draft of its frozen ledger, byte for byte, and the pack holds
/// exactly the frozen ledgers' assets.
#[test]
fn the_doors_pack_is_the_draft_of_the_frozen_facts() {
    let assets = tests_dir().join(DOORS_PACK).join("assets");
    let mut folders: Vec<String> = std::fs::read_dir(&assets)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    folders.sort();
    assert_eq!(folders, ledgers());
    for id in ledgers() {
        let Some(drafted) = drafted_toml(&id) else {
            eprintln!("{id}: no LFS models in this checkout; the draft is not compared");
            continue;
        };
        let committed = std::fs::read_to_string(assets.join(&id).join("asset.toml")).unwrap();
        assert_eq!(committed, drafted, "{id}: run write_the_doors_pack");
    }
}

/// Writes the pack again: each frozen ledger's draft ([`drafted_toml`]) and the frozen asset's
/// model files.
///
/// `$TEST_BINARY assets::authoring::model_draft::doors_pack::write_the_doors_pack --exact --ignored`
#[test]
#[ignore = "PARCEL-13 P13f: writes godot/tests/mods/kuopio-doors"]
fn write_the_doors_pack() {
    let mods = tests_dir();
    for id in ledgers() {
        let toml = drafted_toml(&id).expect("the LFS models");
        let target = mods.join(DOORS_PACK).join("assets").join(&id);
        copy_models(&mods.join("kuopio-test/assets").join(&id), &target);
        std::fs::write(target.join("asset.toml"), toml).unwrap();
    }
}
