// SPDX-License-Identifier: GPL-3.0-or-later

//! Reusable populated-city SQLite fixtures for short economy performance checks, and the
//! `ROAD-68-K22` commit breakdown's saved cities.

use super::install_city_stock;
use super::{CityLand, PopulatedCity};
use super::stock::{city_stock, stock_manifest_roots};
use crate::nodes::sim::core::state::SimCore;
use crate::simulation::core::config::WorldConfig;
use crate::simulation::core::time::SIMULATION_SPEED_STEPS;
use crate::simulation::save::schema::SAVE_VERSION;
use rusqlite::Connection;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

// Bump when the revision inputs or their hashing algorithm changes. The source and bootstrap
// manifests are hashed below, and so is the recorded `SIM-02` behaviour (`PERF-41`): a change
// that alters the benchmark cities moves the day fingerprints, and recording them again
// (`tools/game.py record sim02`) moves this key, so the change gets its own cities. A change
// timed before it records `SIM-02` reads the control's cities under a shared key (the timing
// runner prepares the control first and never lets a branch publish under it). The save format is
// a revision input too (`TOOLS-35`): builds on different formats name their files apart, and the
// metadata check still refuses a file whose saved format is not this build's. The city's land is
// a revision input too (`PARCEL-12` round F2, v16): the cells' city and the parcels' city are two
// fixtures, each keyed by its own recorded days, and their files are named apart.
const FIXTURE_ALGORITHM_REVISION: &[u8] = b"perf-fixture-revision-v16";
// Dev's recorded `SIM-02` day fingerprints of the parcels' city, as this binary was built.
const RECORDED_SIM02: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../tools/sim02_fingerprints.json"
));
// The same of the cells' city, kept while it is buildable (until round Z1).
const RECORDED_SIM02_CELLS: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../tools/sim02_fingerprints_cells.json"
));
// Day 7 had no execution census.
const SNAPSHOT_DAY: u32 = 12;
const SNAPSHOT_MINUTE: u16 = 0;

#[derive(Clone, Copy)]
enum Fixture {
    Baseline,
    FiscalStress,
    // The commit breakdown's city as `PopulatedCity::build` leaves it, at the build's own clock
    // (`ROAD-68-K22`): the breakdown on it equals the breakdown on a city built in the run.
    CommitCity,
}

impl Fixture {
    // The clock the fixture is saved at, when it is a fixed boundary.
    fn boundary(self) -> Option<(u32, u16)> {
        match self {
            Self::Baseline => Some((SNAPSHOT_DAY, SNAPSHOT_MINUTE)),
            Self::FiscalStress => Some((16, SNAPSHOT_MINUTE)),
            Self::CommitCity => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Baseline => "populated_city",
            Self::FiscalStress => "fiscal_stress",
            Self::CommitCity => "commit_city",
        }
    }

    // The economy fixtures are keyed by their sources, their data inputs and the recorded
    // `SIM-02` days, which move with a simulation change that alters them (`PERF-41`). The
    // commit city is built by the road, zoning and building code that the branches it times
    // change, so its key adds this binary's digest: two binaries share a commit city only when
    // they are the same build.
    fn revision(self) -> String {
        match self {
            Self::Baseline | Self::FiscalStress => fixture_revision(),
            Self::CommitCity => commit_city_revision(),
        }
    }
}

/// What a prepare left in the cache (`PERF-41`): the generation time when this call rebuilt the
/// file, and the SHA-256 of the binary that generated it, so a city another build left under a
/// shared key is visible in the prepare's report.
pub(super) struct Prepared {
    pub(super) generation: Option<Duration>,
    pub(super) generator: String,
}

/// Ensures a valid tier snapshot exists.
pub(super) fn ensure_snapshot(residents: u32, cache_dir: &Path) -> Prepared {
    ensure_fixture(residents, cache_dir, Fixture::Baseline)
}

/// Prepares a separately validated hourly-churn fixture without replacing the baseline workload.
pub(super) fn ensure_fiscal_snapshot(residents: u32, cache_dir: &Path) -> Prepared {
    ensure_fixture(residents, cache_dir, Fixture::FiscalStress)
}

/// Ensures a valid commit-breakdown city snapshot of this binary exists (`ROAD-68-K22`), with
/// the snapshot's key.
pub(super) fn ensure_commit_snapshot(residents: u32, cache_dir: &Path) -> (Prepared, String) {
    let prepared = ensure_fixture(residents, cache_dir, Fixture::CommitCity);
    (prepared, Fixture::CommitCity.revision())
}

/// Loads this binary's validated commit-breakdown city snapshot.
pub(super) fn load_commit_snapshot(residents: u32, cache_dir: &Path) -> PopulatedCity {
    load_fixture(residents, cache_dir, Fixture::CommitCity)
}

fn ensure_fixture(residents: u32, cache_dir: &Path, fixture: Fixture) -> Prepared {
    fs::create_dir_all(cache_dir)
        .unwrap_or_else(|error| panic!("could not create performance snapshot directory: {error}"));
    let path = snapshot_path(residents, cache_dir, fixture);
    let fixture_revision = fixture.revision();
    if snapshot_metadata_matches(&path, residents, &fixture_revision, fixture) {
        return Prepared {
            generation: None,
            generator: snapshot_generator(&path),
        };
    }

    let started = Instant::now();
    let mut city = match fixture {
        Fixture::Baseline | Fixture::CommitCity => PopulatedCity::build_timed(residents).0,
        Fixture::FiscalStress => fiscal_stress_city(residents, cache_dir),
    };
    warm_to_snapshot_boundary(&mut city, fixture);
    let temporary_path = temporary_snapshot_path(residents, cache_dir, fixture);
    city.core
        .save_game_internal(
            temporary_path
                .to_str()
                .expect("performance snapshot path must be UTF-8"),
            None,
        )
        .unwrap_or_else(|error| panic!("could not write populated-city snapshot: {error}"));
    annotate_snapshot(
        &temporary_path,
        residents,
        city.departures,
        &fixture_revision,
        (city.core.time.day_index, city.core.time.minute_of_day),
        binary_sha256(),
    );

    // A cache is accepted only after a fresh load produces the same next daily record as the
    // straight-through city. This catches omitted continuation state before the fixture is used.
    let mut loaded = load_snapshot_from_path(residents, &temporary_path, fixture);
    // The fiscal-stress fixture must churn buildings in every hour of that day (checked inside).
    // The baseline cities no longer fail businesses at all since their borders pass their freight
    // (`TRAFFIC-38`, a trunk per 5,000 residents), so their next day rebuilds nothing.
    assert_exact_continuation(&mut city, &mut loaded, fixture);
    fs::rename(&temporary_path, &path).unwrap_or_else(|error| {
        panic!(
            "could not publish populated-city snapshot {}: {error}",
            path.display()
        )
    });
    Prepared {
        generation: Some(started.elapsed()),
        generator: binary_sha256().to_owned(),
    }
}

/// Loads a previously validated populated-city snapshot.
pub(super) fn load_snapshot(residents: u32, cache_dir: &Path) -> PopulatedCity {
    load_fixture(residents, cache_dir, Fixture::Baseline)
}

/// Loads the separately revision-checked bankruptcy workload for hourly mutation coverage.
pub(super) fn load_fiscal_snapshot(residents: u32, cache_dir: &Path) -> PopulatedCity {
    load_fixture(residents, cache_dir, Fixture::FiscalStress)
}

/// Applies the ordinary policy change used to prepare the bankruptcy workload.
pub(super) fn fiscal_stress_city(residents: u32, cache_dir: &Path) -> PopulatedCity {
    let mut city = load_snapshot(residents, cache_dir);
    for policy in [
        crate::simulation::economy::fiscal::POLICY_COMMERCIAL_PROPERTY_TAX,
        crate::simulation::economy::fiscal::POLICY_INDUSTRIAL_PROPERTY_TAX,
    ] {
        assert!(city.core.set_fiscal_policy_value(policy, 500.0));
    }
    city
}

fn load_fixture(residents: u32, cache_dir: &Path, fixture: Fixture) -> PopulatedCity {
    let path = snapshot_path(residents, cache_dir, fixture);
    let fixture_revision = fixture.revision();
    assert!(
        snapshot_metadata_matches(&path, residents, &fixture_revision, fixture),
        "populated-city snapshot is missing or stale: {}",
        path.display()
    );
    load_snapshot_from_path(residents, &path, fixture)
}

// Every fixture's name carries its land and its revision, so binaries with different keys and
// the two cities share one cache directory without overwriting each other's cities; a control
// and a candidate timed in one session each keep their own (the commit city's revision includes
// the binary).
fn snapshot_path(residents: u32, cache_dir: &Path, fixture: Fixture) -> PathBuf {
    cache_dir.join(format!(
        "{}_{}_{residents}_{}.sqlite",
        fixture.name(),
        CityLand::of_run().name(),
        &fixture.revision()[..16]
    ))
}

fn temporary_snapshot_path(residents: u32, cache_dir: &Path, fixture: Fixture) -> PathBuf {
    cache_dir.join(format!(
        ".{}_{residents}.{}.tmp.sqlite",
        fixture.name(),
        std::process::id()
    ))
}

fn annotate_snapshot(
    path: &Path,
    residents: u32,
    departures: u32,
    fixture_revision: &str,
    (day, minute): (u32, u16),
    generator: &str,
) {
    let mut connection = Connection::open(path)
        .unwrap_or_else(|error| panic!("could not reopen populated-city snapshot: {error}"));
    let transaction = connection
        .transaction()
        .unwrap_or_else(|error| panic!("could not annotate populated-city snapshot: {error}"));
    transaction
        .execute_batch(
            "CREATE TABLE perf_fixture_meta(
                fixture_revision TEXT NOT NULL,
                residents INTEGER NOT NULL,
                day_index INTEGER NOT NULL,
                minute_of_day INTEGER NOT NULL,
                departures INTEGER NOT NULL,
                generator TEXT NOT NULL
            );",
        )
        .unwrap_or_else(|error| panic!("could not create populated-city metadata: {error}"));
    transaction
        .execute(
            "INSERT INTO perf_fixture_meta(fixture_revision, residents, day_index, minute_of_day, departures, generator) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            rusqlite::params![
                fixture_revision,
                i64::from(residents),
                i64::from(day),
                i64::from(minute),
                i64::from(departures),
                generator,
            ],
        )
        .unwrap_or_else(|error| panic!("could not write populated-city metadata: {error}"));
    transaction
        .commit()
        .unwrap_or_else(|error| panic!("could not commit populated-city metadata: {error}"));
}

// The SHA-256 of the binary that generated a snapshot whose metadata matched.
fn snapshot_generator(path: &Path) -> String {
    Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .and_then(|connection| {
            connection.query_row(
                "SELECT generator FROM perf_fixture_meta LIMIT 1",
                [],
                |row| row.get(0),
            )
        })
        .unwrap_or_else(|error| panic!("invalid populated-city metadata: {error}"))
}

fn snapshot_metadata_matches(
    path: &Path,
    residents: u32,
    fixture_revision: &str,
    fixture: Fixture,
) -> bool {
    let Ok(connection) =
        Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
    else {
        return false;
    };
    let save_version = connection
        .query_row("SELECT version FROM save_meta LIMIT 1", [], |row| {
            row.get::<_, i64>(0)
        })
        .ok();
    let metadata = connection
        .query_row(
            "SELECT fixture_revision, residents, day_index, minute_of_day FROM perf_fixture_meta LIMIT 1",
            [],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            },
        )
        .ok();
    save_version == Some(SAVE_VERSION)
        && metadata.is_some_and(|(revision, saved_residents, day, minute)| {
            revision == fixture_revision
                && saved_residents == i64::from(residents)
                && fixture
                    .boundary()
                    .is_none_or(|boundary| (day, minute) == clock_columns(boundary))
        })
}

fn clock_columns((day, minute): (u32, u16)) -> (i64, i64) {
    (i64::from(day), i64::from(minute))
}

fn warm_to_snapshot_boundary(city: &mut PopulatedCity, fixture: Fixture) {
    let Some((day, minute)) = fixture.boundary() else {
        return;
    };
    city.core.time.speed_multiplier = SIMULATION_SPEED_STEPS[SIMULATION_SPEED_STEPS.len() - 1];
    while city.core.time.day_index < day {
        city.advance_hour();
    }
    assert_eq!(
        (city.core.time.day_index, city.core.time.minute_of_day),
        (day, minute)
    );
}

fn load_snapshot_from_path(residents: u32, path: &Path, fixture: Fixture) -> PopulatedCity {
    let (departures, clock) = read_departures(path, residents, fixture);
    let mut core = SimCore {
        benchmark_mode: true,
        ..SimCore::new(WorldConfig::new(2048.0, 2048.0, 40.0, 10.0))
    };
    install_city_stock(&mut core);
    core.load_game_internal(
        path.to_str()
            .expect("performance snapshot path must be UTF-8"),
    )
    .unwrap_or_else(|error| panic!("could not load populated-city snapshot: {error}"));
    assert_eq!(
        clock_columns((core.time.day_index, core.time.minute_of_day)),
        clock,
        "saved clock does not match the fixture boundary",
    );
    core.time.speed_multiplier = SIMULATION_SPEED_STEPS[SIMULATION_SPEED_STEPS.len() - 1];
    PopulatedCity { core, departures }
}

// The saved departures and clock columns, after checking the metadata against the fixture.
fn read_departures(path: &Path, residents: u32, fixture: Fixture) -> (u32, (i64, i64)) {
    let connection = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .unwrap_or_else(|error| panic!("could not open populated-city snapshot: {error}"));
    let metadata: (String, i64, i64, i64, i64) = connection
        .query_row(
            "SELECT fixture_revision, residents, day_index, minute_of_day, departures FROM perf_fixture_meta LIMIT 1",
            [],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )
        .unwrap_or_else(|error| panic!("invalid populated-city metadata: {error}"));
    assert_eq!(metadata.0, fixture.revision());
    assert_eq!(metadata.1, i64::from(residents));
    if let Some(boundary) = fixture.boundary() {
        assert_eq!((metadata.2, metadata.3), clock_columns(boundary));
    }
    (
        u32::try_from(metadata.4).expect("snapshot departures must fit u32"),
        (metadata.2, metadata.3),
    )
}

/// The revision the baseline and fiscal fixtures of this run's land ([`CityLand::of_run`]) are
/// keyed and named by (prepare reports print it).
pub(super) fn fixture_revision() -> String {
    let land = CityLand::of_run();
    fixture_revision_at(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join(".."),
        SAVE_VERSION,
        recorded_sim02(land),
        land,
    )
}

// The recorded `SIM-02` days of the city on `land`.
fn recorded_sim02(land: CityLand) -> &'static [u8] {
    match land {
        CityLand::Parcels => RECORDED_SIM02,
        CityLand::Cells => RECORDED_SIM02_CELLS,
    }
}

// The economy fixtures' revision and the running binary's SHA-256, once per process.
fn commit_city_revision() -> String {
    static REVISION: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    REVISION
        .get_or_init(|| {
            let mut hasher = Sha256::new();
            hasher.update(b"commit-city-revision-v2");
            hasher.update(fixture_revision().as_bytes());
            hasher.update(binary_sha256().as_bytes());
            hex(&hasher.finalize())
        })
        .clone()
}

// The running binary's SHA-256, hashed once per process (a release test binary is about
// 0.8 GB, about half a second): the commit city's key and every snapshot's generator.
fn binary_sha256() -> &'static str {
    static DIGEST: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    DIGEST.get_or_init(|| {
        let binary = std::env::current_exe()
            .unwrap_or_else(|error| panic!("could not locate the test binary: {error}"));
        let mut file = fs::File::open(&binary).unwrap_or_else(|error| {
            panic!(
                "could not open the test binary {}: {error}",
                binary.display()
            )
        });
        let mut hasher = Sha256::new();
        let mut buffer = vec![0; 1 << 20];
        loop {
            let read = std::io::Read::read(&mut file, &mut buffer).unwrap_or_else(|error| {
                panic!(
                    "could not read the test binary {}: {error}",
                    binary.display()
                )
            });
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
        }
        hex(&hasher.finalize())
    })
}

fn hex(digest: &[u8]) -> String {
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

// The behaviour a recorded `SIM-02` file holds: its format and its runs' day records. The build
// identity and the recording time are left out, so recording equal days again from another build
// keeps the cities (`PERF-41`).
fn recorded_sim02_behaviour(recorded: &[u8]) -> Vec<u8> {
    let value: serde_json::Value = serde_json::from_slice(recorded)
        .unwrap_or_else(|error| panic!("invalid recorded SIM-02 fingerprints: {error}"));
    let runs = value
        .get("runs")
        .expect("recorded SIM-02 fingerprints hold no runs");
    serde_json::to_vec(&(value.get("v"), runs)).expect("SIM-02 runs serialize")
}

fn fixture_revision_at(
    repository: &Path,
    save_version: i64,
    recorded_sim02: &[u8],
    land: CityLand,
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(FIXTURE_ALGORITHM_REVISION);
    hasher.update(land.name().as_bytes());
    hasher.update(save_version.to_le_bytes());
    let behaviour = recorded_sim02_behaviour(recorded_sim02);
    hasher.update(behaviour.len().to_le_bytes());
    hasher.update(&behaviour);
    for source in [
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/nodes/sim/core/populated_city.rs"
        ))
        .as_slice(),
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/nodes/sim/core/populated_city/snapshot.rs"
        ))
        .as_slice(),
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/nodes/sim/core/scenario.rs"
        ))
        .as_slice(),
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/nodes/sim/core/populated_city/stock.rs"
        ))
        .as_slice(),
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../godot/tests/city_stock.txt"
        ))
        .as_slice(),
    ] {
        hasher.update(source.len().to_le_bytes());
        hasher.update(source);
    }

    // These definitions are loaded from disk independently of the bootstrap asset registry.
    // Their contents affect warm-up, so an asset-only revision can accept a stale city.
    let mut manifests = vec![
        repository.join("economy/profiles.toml"),
        repository.join("demand/growth_profiles.toml"),
        // The stock's parts' LOD0 bounds (`TOOLS-57` TP3).
        repository.join("godot/tests/lod0_bounds.txt"),
    ];
    // The stock's packs: each named asset's manifests and its pack's, or a whole unnamed pack
    // (`TOOLS-57`): an asset of a stock pack the stock does not name is no input.
    for root in stock_manifest_roots(repository) {
        if root.is_file() {
            manifests.push(root);
        } else {
            collect_bootstrap_manifests(&root, &mut manifests);
        }
    }
    manifests.sort();
    for path in manifests {
        let relative = path
            .strip_prefix(repository)
            .expect("fixture input must be below repository root");
        let name = relative.to_string_lossy();
        hasher.update(name.len().to_le_bytes());
        hasher.update(name.as_bytes());
        let bytes = fs::read(&path).unwrap_or_else(|error| {
            panic!("could not read fixture input {}: {error}", path.display())
        });
        hasher.update(bytes.len().to_le_bytes());
        hasher.update(bytes);
    }
    hex(&hasher.finalize())
}

fn collect_bootstrap_manifests(root: &Path, manifests: &mut Vec<PathBuf>) {
    let entries = fs::read_dir(root).unwrap_or_else(|error| {
        panic!(
            "could not read bootstrap directory {}: {error}",
            root.display()
        )
    });
    for entry in entries {
        let path = entry
            .unwrap_or_else(|error| panic!("could not inspect bootstrap directory: {error}"))
            .path();
        if path.is_dir() {
            collect_bootstrap_manifests(&path, manifests);
        } else if matches!(
            path.extension().and_then(|extension| extension.to_str()),
            Some("json" | "toml")
        ) {
            manifests.push(path);
        }
    }
}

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
    let revision = fixture_revision_at(&root, SAVE_VERSION, RECORDED_SIM02, CityLand::Parcels);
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
    let other_format = fixture_revision_at(&root, SAVE_VERSION + 1, RECORDED_SIM02, CityLand::Parcels);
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
        fixture_revision_at(&root, SAVE_VERSION, RECORDED_SIM02, CityLand::Parcels)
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
        fixture_revision_at(&root, SAVE_VERSION, RECORDED_SIM02, CityLand::Parcels)
    );
    let beside = root.join("godot/tests/mods/other/assets/a/asset.toml");
    fs::create_dir_all(beside.parent().unwrap()).unwrap();
    fs::write(&beside, "frozen").unwrap();
    assert_eq!(
        revision,
        fixture_revision_at(&root, SAVE_VERSION, RECORDED_SIM02, CityLand::Parcels)
    );
    for input in &inputs {
        fs::write(root.join(input), "changed").unwrap();
        let changed = fixture_revision_at(&root, SAVE_VERSION, RECORDED_SIM02, CityLand::Parcels);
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
            fixture_revision_at(&root, SAVE_VERSION, RECORDED_SIM02, CityLand::Parcels)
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
        fixture_revision_at(&root, SAVE_VERSION, RECORDED_SIM02, CityLand::Parcels)
    );
    fs::remove_dir_all(root).unwrap();
}

// `PERF-41`: the key moves with the recorded `SIM-02` days, so a round that records them again
// gets its own cities; recording equal days again from another build keeps them.
#[test]
fn snapshot_revision_follows_the_recorded_sim02_days() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let recorded: serde_json::Value =
        serde_json::from_slice(recorded_sim02(CityLand::of_run())).unwrap();
    let key = |value: &serde_json::Value| {
        fixture_revision_at(
            &repository,
            SAVE_VERSION,
            &serde_json::to_vec_pretty(value).unwrap(),
            CityLand::of_run(),
        )
    };
    let revision = key(&recorded);
    assert_eq!(revision, fixture_revision());
    let mut again = recorded.clone();
    for field in ["commit", "binary_sha256", "recorded"] {
        again[field] = "another build".into();
    }
    assert_eq!(key(&again), revision);
    // The two cities are two keys, whatever their recorded days (`PARCEL-12` round F2).
    let cells = fixture_revision_at(&repository, SAVE_VERSION, RECORDED_SIM02, CityLand::Cells);
    let parcels = fixture_revision_at(&repository, SAVE_VERSION, RECORDED_SIM02, CityLand::Parcels);
    assert_ne!(cells, parcels);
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
    let (mut core, _, _) = super::street_grid(400.0, CityLand::Parcels);
    let path = std::env::temp_dir().join(format!(
        "metrum-bulk-lane-geometry-{}.sqlite",
        std::process::id()
    ));
    crate::nodes::sim::core::scenario::save_cases::save_and_load(&mut core, &path);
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

fn assert_exact_continuation(
    straight: &mut PopulatedCity,
    loaded: &mut PopulatedCity,
    fixture: Fixture,
) {
    use crate::debug::work::{Work, snapshot as work_snapshot};
    assert_eq!(
        straight.record(),
        loaded.record(),
        "snapshot record changed during loading"
    );
    let target_day = straight.core.time.day_index + 1;
    for hour in 1..=24 {
        let mut churn = [[0; 2]; 2];
        for (city, row) in [&mut *straight, &mut *loaded].into_iter().zip(&mut churn) {
            let before = work_snapshot();
            // Each window holds one hour's building actions, at its actions slot (`SIM-02-I`).
            city.advance_hour_through_actions();
            let after = work_snapshot();
            for (slot, counter) in row
                .iter_mut()
                .zip([Work::BuildingsPlaced, Work::BuildingsRemoved])
            {
                *slot = after[counter as usize] - before[counter as usize];
            }
        }
        assert_eq!(
            churn[0], churn[1],
            "snapshot churn differs at continuation hour {hour}"
        );
        if matches!(fixture, Fixture::FiscalStress) {
            assert!(
                churn[0].iter().sum::<u64>() > 0,
                "no building churn at continuation hour {hour}"
            );
        }
        assert_eq!(
            straight.record(),
            loaded.record(),
            "snapshot record differs at continuation hour {hour}"
        );
        assert_eq!(
            (
                straight.core.time.day_index,
                straight.core.time.minute_of_day
            ),
            (loaded.core.time.day_index, loaded.core.time.minute_of_day),
            "snapshot clocks differ at continuation hour {hour}",
        );
        assert_eq!(
            first_movement_difference(straight, loaded),
            None,
            "snapshot agent state differs at continuation hour {hour}",
        );
    }
    assert_eq!(straight.core.time.day_index, target_day);
    assert_eq!(
        straight.record(),
        loaded.record(),
        "populated-city snapshot did not produce the same next-day record",
    );
}

fn first_movement_difference(
    straight: &PopulatedCity,
    loaded: &PopulatedCity,
) -> Option<(usize, String, String)> {
    let count = straight.core.agents.len().min(loaded.core.agents.len());
    for index in 0..count {
        let a = &straight.core.agents;
        let b = &loaded.core.agents;
        if a.home_building[index] != b.home_building[index]
            || a.transit[index] != b.transit[index]
            || a.transit_mode[index] != b.transit_mode[index]
            || a.current_node[index] != b.current_node[index]
            || a.current_edge[index] != b.current_edge[index]
            || a.current_lane_id[index] != b.current_lane_id[index]
            || a.lane_distance[index].to_bits() != b.lane_distance[index].to_bits()
            || a.pos_x[index].to_bits() != b.pos_x[index].to_bits()
            || a.pos_y[index].to_bits() != b.pos_y[index].to_bits()
            || a.speed[index].to_bits() != b.speed[index].to_bits()
            || a.current_path_index[index] != b.current_path_index[index]
            || a.current_path[index] != b.current_path[index]
            || a.activity[index] != b.activity[index]
            || a.work_building[index] != b.work_building[index]
            || a.current_building[index] != b.current_building[index]
            || a.target_building[index] != b.target_building[index]
            || a.planned_target_building[index] != b.planned_target_building[index]
            || a.planned_activity[index] != b.planned_activity[index]
            || a.cached_commute_minutes[index] != b.cached_commute_minutes[index]
            || a.next_commute_refresh_time[index].to_bits()
                != b.next_commute_refresh_time[index].to_bits()
            || a.next_departure_day[index] != b.next_departure_day[index]
            || a.next_departure_minute[index] != b.next_departure_minute[index]
            || a.next_departure_origin_building[index] != b.next_departure_origin_building[index]
            || a.next_departure_target_building[index] != b.next_departure_target_building[index]
            || a.next_departure_activity[index] != b.next_departure_activity[index]
        {
            return Some((
                index,
                agent_debug(straight, index),
                agent_debug(loaded, index),
            ));
        }
    }
    (straight.core.agents.len() != loaded.core.agents.len()).then_some((
        count,
        format!("agent_count={}", straight.core.agents.len()),
        format!("agent_count={}", loaded.core.agents.len()),
    ))
}

fn agent_debug(city: &PopulatedCity, index: usize) -> String {
    let agents = &city.core.agents;
    format!(
        "home={} work={} household={} age={} activity={} transit={} mode={} current_building={} target_building={} planned_target={} planned_activity={} current_node={} attach=({}, {}, {:?}) detach=({}, {}, {:?}) access={} next_replan={:?} edge={} lane={} lane_distance={:?} pos=({:?},{:?}) speed={:?} journey={:?} schedule={} commute={} next_commute={:?} departure=({}, {}, {}, {}, {}) work_cache=({}, {}) car={} vehicle={} path_index={} path={:?}",
        agents.home_building[index],
        agents.work_building[index],
        agents.household_id[index],
        agents.age_group[index],
        agents.activity[index],
        agents.transit[index],
        agents.transit_mode[index],
        agents.current_building[index],
        agents.target_building[index],
        agents.planned_target_building[index],
        agents.planned_activity[index],
        agents.current_node[index],
        agents.planned_attach_node[index],
        agents.planned_attach_lane_id[index],
        agents.planned_attach_lane_d[index].to_bits(),
        agents.planned_detach_node[index],
        agents.planned_detach_lane_id[index],
        agents.planned_detach_lane_d[index].to_bits(),
        agents.access_flags[index],
        agents.next_replan_time[index].to_bits(),
        agents.current_edge[index],
        agents.current_lane_id[index],
        agents.lane_distance[index].to_bits(),
        agents.pos_x[index].to_bits(),
        agents.pos_y[index].to_bits(),
        agents.speed[index].to_bits(),
        agents.journey_start_time[index].to_bits(),
        agents.schedule_seed[index],
        agents.cached_commute_minutes[index],
        agents.next_commute_refresh_time[index].to_bits(),
        agents.next_departure_day[index],
        agents.next_departure_minute[index],
        agents.next_departure_origin_building[index],
        agents.next_departure_target_building[index],
        agents.next_departure_activity[index],
        agents.cached_schedule_work_building[index],
        agents.cached_work_profile_index[index],
        agents.has_car[index],
        agents.vehicle_type[index],
        agents.current_path_index[index],
        agents.current_path[index],
    )
}
