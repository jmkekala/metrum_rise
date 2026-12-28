// SPDX-License-Identifier: GPL-3.0-or-later

//! Reusable populated-city SQLite fixtures for short economy performance checks, and the
//! `ROAD-68-K22` commit breakdown's saved cities.

use super::stock::city_stock;
use crate::simulation::save::schema::SAVE_VERSION;
use rusqlite::Connection;
use sha2::Digest;
use std::fs;
use std::path::Path;
use super::snapshot_fixtures::{
    Fixture, RECORDED_SIM02, SNAPSHOT_DAY, SNAPSHOT_MINUTE, annotate_snapshot, ensure_snapshot,
    fixture_revision, fixture_revision_at, load_snapshot, snapshot_generator,
    snapshot_metadata_matches,
};

#[test]
fn snapshot_revision_rejects_changed_economy_demand_and_assets() {
    let root = std::env::temp_dir().join(format!(
        "metrum_fixture_revision_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos(),
    ));
    // Each named asset's manifest and its pack's `pack.toml`, and a manifest of each unnamed
    // stock pack (`TOOLS-57`: only the stock's named assets, or a whole unnamed pack, are inputs).
    let stock = city_stock();
    let mut inputs = vec![
        "economy/profiles.toml".to_owned(),
        "demand/growth_profiles.toml".to_owned(),
        "godot/tests/lod0_bounds.txt".to_owned(),
    ];
    for pack in &stock {
        if pack.assets.is_empty() {
            inputs.push(format!("{}/assets/a/asset.toml", pack.folder));
        } else {
            inputs.push(format!("{}/pack.toml", pack.folder));
            let manifests = pack.assets.iter();
            inputs.extend(manifests.map(|id| format!("{}/assets/{id}/asset.toml", pack.folder)));
        }
    }
    let unnamed = stock.iter().find(|pack| pack.assets.is_empty()).unwrap();
    inputs.push(format!("{}/pack.json", unnamed.folder));
    for input in &inputs {
        let path = root.join(input);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "original").unwrap();
    }
    let revision = fixture_revision_at(&root, SAVE_VERSION, RECORDED_SIM02);
    let saved = root.join("snapshot.sqlite");
    {
        let connection = Connection::open(&saved).unwrap();
        connection
            .execute("CREATE TABLE save_meta(version INTEGER)", [])
            .unwrap();
        connection
            .execute("INSERT INTO save_meta VALUES (?1)", [SAVE_VERSION])
            .unwrap();
    }
    annotate_snapshot(
        &saved,
        10_000,
        0,
        &revision,
        Fixture::Baseline.boundary().unwrap(),
        "generator",
    );
    assert_eq!(snapshot_generator(&saved), "generator");
    assert!(snapshot_metadata_matches(
        &saved,
        10_000,
        &revision,
        Fixture::Baseline
    ));
    assert!(!snapshot_metadata_matches(
        &saved,
        10_000,
        &revision,
        Fixture::FiscalStress
    ));
    assert!(!snapshot_metadata_matches(
        &saved,
        30_000,
        &revision,
        Fixture::Baseline
    ));
    // Another save format is another revision and so another file name (`TOOLS-35`): a control
    // and a branch on different formats never share or overwrite one snapshot. A file of another
    // format under this build's name is still refused by its saved version.
    let other_format = fixture_revision_at(&root, SAVE_VERSION + 1, RECORDED_SIM02);
    assert_ne!(revision[..16], other_format[..16]);
    assert!(!snapshot_metadata_matches(
        &saved,
        10_000,
        &other_format,
        Fixture::Baseline
    ));
    let set_version = |version: i64| {
        Connection::open(&saved)
            .unwrap()
            .execute("UPDATE save_meta SET version = ?1", [version])
            .unwrap();
    };
    set_version(SAVE_VERSION + 1);
    assert!(!snapshot_metadata_matches(
        &saved,
        10_000,
        &revision,
        Fixture::Baseline
    ));
    set_version(SAVE_VERSION);
    assert_eq!(
        revision,
        fixture_revision_at(&root, SAVE_VERSION, RECORDED_SIM02)
    );
    assert!(snapshot_metadata_matches(
        &saved,
        10_000,
        &revision,
        Fixture::Baseline
    ));
    // An asset of a stock pack the stock does not name is no input: a frozen asset added for a
    // unit test never moves a city; nor is a pack beside the stock's.
    let named = stock.iter().find(|pack| !pack.assets.is_empty()).unwrap();
    let unlisted = root.join(format!(
        "{}/assets/building.unlisted/asset.toml",
        named.folder
    ));
    fs::create_dir_all(unlisted.parent().unwrap()).unwrap();
    fs::write(&unlisted, "frozen").unwrap();
    assert_eq!(
        revision,
        fixture_revision_at(&root, SAVE_VERSION, RECORDED_SIM02)
    );
    let beside = root.join("godot/tests/mods/other/assets/a/asset.toml");
    fs::create_dir_all(beside.parent().unwrap()).unwrap();
    fs::write(&beside, "frozen").unwrap();
    assert_eq!(
        revision,
        fixture_revision_at(&root, SAVE_VERSION, RECORDED_SIM02)
    );
    for input in &inputs {
        fs::write(root.join(input), "changed").unwrap();
        let changed = fixture_revision_at(&root, SAVE_VERSION, RECORDED_SIM02);
        assert_ne!(revision, changed, "untracked fixture input: {input}");
        assert!(!snapshot_metadata_matches(
            &saved,
            10_000,
            &changed,
            Fixture::Baseline
        ));
        fs::write(root.join(input), "original").unwrap();
        assert_eq!(
            revision,
            fixture_revision_at(&root, SAVE_VERSION, RECORDED_SIM02)
        );
    }
    // Identical bytes under another asset path still describe a different registry input.
    fs::rename(
        root.join(inputs.last().unwrap()),
        root.join(format!("{}/other.json", unnamed.folder)),
    )
    .unwrap();
    assert_ne!(
        revision,
        fixture_revision_at(&root, SAVE_VERSION, RECORDED_SIM02)
    );
    fs::remove_dir_all(root).unwrap();
}

// `PERF-41`: the key moves with the recorded `SIM-02` days, so a round that records them again
// gets its own cities; recording equal days again from another build keeps them.
#[test]
fn snapshot_revision_follows_the_recorded_sim02_days() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let recorded: serde_json::Value =
        serde_json::from_slice(RECORDED_SIM02).unwrap();
    let key = |value: &serde_json::Value| {
        fixture_revision_at(
            &repository,
            SAVE_VERSION,
            &serde_json::to_vec_pretty(value).unwrap(),
        )
    };
    let revision = key(&recorded);
    assert_eq!(revision, fixture_revision());
    let mut again = recorded.clone();
    for field in ["commit", "binary_sha256", "recorded"] {
        again[field] = "another build".into();
    }
    assert_eq!(key(&again), revision);
    let runs = recorded["runs"].as_object().unwrap();
    assert!(!runs.is_empty());
    for (run, days) in runs {
        for field in ["fingerprint", "employed"] {
            let mut moved = recorded.clone();
            let value = &mut moved["runs"][run][0][field];
            *value = (value.as_u64().unwrap() ^ 1).into();
            assert_ne!(key(&moved), revision, "{run} {field}");
        }
        let mut dropped = recorded.clone();
        dropped["runs"][run].as_array_mut().unwrap().pop();
        assert_ne!(key(&dropped), revision, "{run} last day");
        assert!(!days.as_array().unwrap().is_empty());
    }
}

// The street grid's lanes, built by the fixture's local rebuilds, equal a loaded game's lanes:
// the load's whole rebuild and height fit, placed at the saved lane ids (`SAVE-11`), give every
// lane the same geometry, length and distances bit for bit (`assert_same_network`).
#[test]
fn bulk_fixture_lane_geometry_matches_loaded_rebuild() {
    let (mut core, _, _) = super::street_grid(400.0);
    let path = std::env::temp_dir().join(format!(
        "metrum-bulk-lane-geometry-{}.sqlite",
        std::process::id()
    ));
    crate::nodes::sim::core::scenario::save_fixtures::save_and_load(&mut core, &path);
    fs::remove_file(path).unwrap();
}

#[test]
#[ignore = "small release-only snapshot continuation regression"]
// Runtime guard: the ignored check must still compile in a debug test build.
#[allow(clippy::assertions_on_constants)]
fn small_snapshot_continuation_round_trip() {
    assert!(
        !cfg!(debug_assertions),
        "run the representative snapshot check in a release test build"
    );
    let cache_dir = std::env::temp_dir().join(format!(
        "metrum_rise_perf_snapshot_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock must be after Unix epoch")
            .as_nanos()
    ));
    // Two cross-street columns are the smallest non-degenerate populated-city layout.
    let prepared = ensure_snapshot(500, &cache_dir);
    assert!(prepared.generation.is_some());
    let city = load_snapshot(500, &cache_dir);
    assert_eq!(
        (city.core.time.day_index, city.core.time.minute_of_day),
        (SNAPSHOT_DAY, SNAPSHOT_MINUTE)
    );
    fs::remove_dir_all(&cache_dir).expect("remove temporary performance snapshot directory");
}
