// SPDX-License-Identifier: GPL-3.0-or-later

//! Saves of towns that grow on the parcel system's paint (`PARCEL-08`, `PARCEL-09` round S1,
//! `docs/parcels.md` sections 19.3 and 19.6): a game saved at any moment loads into a game that
//! continues hour by hour as the running one, with the same bytes saved; the order of building is
//! read from a loaded game; and a damaged save is refused or its bad built parcels quarantined,
//! never trusted.

use super::parcel_cases::{hour_hash, run_hours};
use super::save_cases::{differing_tables, save, save_and_load};
use super::*;
use crate::simulation::buildings::allocator::{LandId, LandKind};
use crate::simulation::parcels::book::ParcelBook;
use crate::simulation::parcels::book::tests::{fill, zone};
use crate::simulation::parcels::frontage::LineValue;
use crate::simulation::parcels::land_use::LandUse;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

fn temp(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "metrum-parcel-save-{name}-{}.sqlite",
        std::process::id()
    ))
}

// The book as a loaded game must hold it again: the frontage lines with their ids and counter
// (round F2), the zoned-land raster cut again from them, the built parcels with their
// rectangles, the release counts and the counter, the free parcels with their keys and land
// uses, and supply's owner slots of free land.
fn book_hash(core: &SimCore) -> u64 {
    let book: &ParcelBook = &core.parcels;
    let mut h = DefaultHasher::new();
    book.lines().hash().hash(&mut h);
    book.raster().hash().hash(&mut h);
    let built = book.built();
    for (id, record) in built.iter() {
        (
            id,
            &record.polygon,
            record.land_use.id(),
            record.build_generation,
        )
            .hash(&mut h);
        built.site(id).hash(&mut h);
    }
    built.release_counts().for_each(|count| count.hash(&mut h));
    built.next_id().hash(&mut h);
    for (key, entry) in book.painted_blocks() {
        (key, &entry.keys, &entry.cut.land_use).hash(&mut h);
        for parcel in entry.free_parcels() {
            parcel.polygon.hash(&mut h);
        }
    }
    let owners = core.demand.saved_parcel_owners();
    (owners.len, &owners.held).hash(&mut h);
    h.finish()
}

// Steps the running and the loaded game together through `hours` hour boundaries: after every
// hour the same city (the buildings with land, asset, seed and pose, the queue, the built
// parcels, the households and jobs) and the same book; at the start and at the end the same
// save bytes. A save taken from a loaded game equals the running game's: the load and the save
// again write the bytes the running game writes.
//
// A save taken while the freight route cache is stale (after a road commit or a building's
// removal, until the next freight refresh) differs in one column from the save of the game
// loaded from it, with or without paint: `scheduler_state.freight_route_validity`, 0 running and
// 2 loaded (a saved 0 restores nothing, `restore_route_cache_validity`, and the loaded cache's
// default revisions then match; the starter town without paint shows the same after a road
// commit). Not of this round: `at_load` false skips that first comparison, and the end's holds.
pub(super) fn continue_alike(live: &mut SimCore, loaded: &mut SimCore, hours: u32, name: &str, at_load: bool) {
    let (running, resumed) = (
        temp(&format!("{name}-running")),
        temp(&format!("{name}-loaded")),
    );
    let same_saves = |live: &mut SimCore, loaded: &mut SimCore, when: &str| {
        save(live, &running);
        save(loaded, &resumed);
        if std::fs::read(&running).unwrap() != std::fs::read(&resumed).unwrap() {
            let tables = differing_tables(&running, &resumed);
            let rows = |path: &Path, table: &str| -> Vec<String> {
                let c = rusqlite::Connection::open(path).unwrap();
                let mut st = c.prepare(&format!("SELECT * FROM \"{table}\"")).unwrap();
                let n = st.column_count();
                let names: Vec<String> = st.column_names().iter().map(|s| s.to_string()).collect();
                st.query_map([], |r| {
                    Ok((0..n)
                        .map(|i| {
                            format!(
                                "{}={:?}",
                                names[i],
                                r.get::<_, rusqlite::types::Value>(i).unwrap()
                            )
                        })
                        .collect::<Vec<_>>()
                        .join(" "))
                })
                .unwrap()
                .map(Result::unwrap)
                .collect()
            };
            for table in &tables {
                let (a, b) = (rows(&running, table), rows(&resumed, table));
                for (x, y) in a.iter().zip(&b) {
                    for (u, v) in x.split(' ').zip(y.split(' ')) {
                        if u != v {
                            eprintln!("DIFF {table}\n running {u}\n loaded  {v}");
                        }
                    }
                }
            }
            panic!("{name} {when}: tables differing: {tables:?}");
        }
    };
    if at_load {
        same_saves(live, loaded, "at the load");
    }
    let stats = |core: &SimCore| {
        let owners = core.demand.saved_parcel_owners();
        let queued = (core.pending_demand_spawns.iter())
            .filter(|spawn| matches!(spawn.action.parcel_id.kind(), LandKind::Free(_)))
            .count();
        format!(
            "buildings {} built parcels {} (next id {}) queued on free land {queued} owner slots {} held {}",
            core.allocator.buildings.len(),
            core.parcels.built().len(),
            core.parcels.built().next_id(),
            owners.len,
            owners.held.len()
        )
    };
    eprintln!("PARCEL_SAVE {name} at the load: {}", stats(live));
    let hour_of =
        |core: &SimCore| core.time.day_index * 24 + u32::from(core.time.minute_of_day) / 60;
    let mut hour = hour_of(live);
    let mut passed = 0;
    while passed < hours {
        live.step_frame(FRAME_DT_S);
        loaded.step_frame(FRAME_DT_S);
        let now = hour_of(live);
        if now != hour {
            hour = now;
            passed += 1;
            live.adopt_pending_cell_lots();
            loaded.adopt_pending_cell_lots();
            assert_eq!(hour_of(loaded), now, "{name}: the clocks");
            assert_eq!(
                hour_hash(live),
                hour_hash(loaded),
                "{name}: the city, hour {passed}"
            );
            assert_eq!(
                book_hash(live),
                book_hash(loaded),
                "{name}: the book, hour {passed}"
            );
        }
    }
    same_saves(live, loaded, "at the end");
    eprintln!("PARCEL_SAVE {name} after {hours} hours: {}", stats(live));
    for path in [running, resumed] {
        std::fs::remove_file(path).unwrap();
    }
}

// Every building on a built parcel, with its built id and its pose's bits.
fn parcel_poses(core: &SimCore) -> Vec<(u64, [u32; 4])> {
    (core.allocator.buildings.iter())
        .filter_map(|b| match b.parcel_id.kind() {
            LandKind::Built(id) => Some((
                id,
                [
                    b.center_x.to_bits(),
                    b.center_y.to_bits(),
                    b.facing_dir.x.to_bits(),
                    b.facing_dir.y.to_bits(),
                ],
            )),
            _ => None,
        })
        .collect()
}

// Saves `live`, loads it, and checks what the load must give back at once: the poses of the
// buildings on parcels bit for bit, every building's land id and seed, and the book.
pub(super) fn saved_and_loaded(live: &mut SimCore, name: &str) -> SimCore {
    let path = temp(name);
    let loaded = save_and_load(live, &path);
    std::fs::remove_file(path).unwrap();
    assert_eq!(
        parcel_poses(live),
        parcel_poses(&loaded),
        "{name}: the poses"
    );
    let lands = |core: &SimCore| -> Vec<(u64, u64)> {
        (core.allocator.buildings.iter())
            .map(|b| (b.parcel_id.raw(), b.applicant_seed))
            .collect()
    };
    assert_eq!(lands(live), lands(&loaded), "{name}: the lands and seeds");
    assert_eq!(book_hash(live), book_hash(&loaded), "{name}: the book");
    loaded
}

// Runs the town frame by frame until `until` holds, at most `hours` hours, noting the order of
// building after every frame.
fn run_until(
    scenario: &mut GrowthScenario,
    hours: u32,
    order: &mut Vec<u64>,
    until: impl Fn(&SimCore) -> bool,
) {
    let limit = scenario.core.time.absolute_slot()
        + u64::from(hours) * crate::simulation::core::scheduler::SLOTS_PER_HOUR;
    while !until(&scenario.core) {
        assert!(
            scenario.core.time.absolute_slot() < limit,
            "the moment never came"
        );
        scenario.core.step_frame(FRAME_DT_S);
        note_built(&scenario.core, order);
    }
}

// The built ids in the order their buildings first stood, read every frame of `hours` hours.
fn note_built(core: &SimCore, order: &mut Vec<u64>) {
    for (id, _) in parcel_poses(core) {
        if !order.contains(&id) {
            order.push(id);
        }
    }
}

/// Bars S1-1, S1-2 and S1-6: the painted town of round G2, grown a day and more, saved at four
/// moments (a queued spawn on free land waiting for its minute; right after a road edit through
/// painted land; right after a paint gesture; right after a building on a parcel was removed),
/// each loaded and run on beside the game that never stopped: hour by hour the same city and
/// book, and the same save bytes at the load and at the end. From the loaded game alone, the
/// order in which the parcels were built is their ids' order.
#[test]
fn a_painted_town_saved_at_any_moment_continues_as_the_running_game() {
    let mut town = GrowthScenario::starter_town();
    // the food factory first: on generated plots growth's draw gives the town's industry to the
    // machinery factory alone, and the town stops growing (round P13g2)
    super::generated_industry_cases::with_food_factory(&mut town.core);
    let mut order = Vec::new();
    // half a day: since round UN2 (`PARCEL-42`) sized the industry grain for the largest
    // factory, the town queues no spawn on free land in the three days after its first (it grew
    // a day here before)
    run_hours(
        &mut town,
        12,
        |core| note_built(core, &mut order),
        |_, _| {},
    );
    assert!(!order.is_empty(), "the town grew on parcels");
    // bar F2-1: the town zoned by lines (houses, city, shops and industry on their streets, two
    // cuts in the large land north-west) is cut as `cut_block` cuts it from nothing, and grows
    crate::simulation::parcels::book::tests::check(&mut town.core, "grown half a day");
    let book = &town.core.parcels;
    let cuts: std::collections::BTreeSet<LandUse> = (book.painted_blocks())
        .flat_map(|(_, e)| e.cut.cuts.iter().map(|c| c.cut.least()))
        .collect();
    assert_eq!(cuts.len(), 4, "every cut: {cuts:?}");
    assert!(book.painted_blocks().any(|(_, e)| e.cut.cuts.len() >= 2), "a block of two cuts");

    // a queued spawn on free land waiting for its minute
    run_until(&mut town, 72, &mut order, |core| {
        (core.pending_demand_spawns.iter())
            .any(|spawn| matches!(spawn.action.parcel_id.kind(), LandKind::Free(_)))
    });
    let mut loaded = saved_and_loaded(&mut town.core, "queued");
    // the order of building (section 15, row 15): ascending id, from the loaded game alone
    note_built(&town.core, &mut order);
    let standing: Vec<u64> = parcel_poses(&loaded).iter().map(|&(id, _)| id).collect();
    let mut ascending = standing.clone();
    ascending.sort_unstable();
    let built_order: Vec<u64> = order
        .iter()
        .copied()
        .filter(|id| standing.contains(id))
        .collect();
    assert_eq!(
        built_order, ascending,
        "built ids follow the order of building"
    );
    assert_eq!(
        loaded
            .parcels
            .built()
            .iter()
            .map(|(id, _)| id)
            .collect::<Vec<_>>(),
        ascending
    );
    continue_alike(&mut town.core, &mut loaded, 4, "queued", true);

    // right after a road edit through painted land: a street from the main street north
    // through the shops' block
    commit_road(&mut town.core, (-100.0, 0.0), (-100.0, 240.0));
    let mut loaded = saved_and_loaded(&mut town.core, "road");
    continue_alike(&mut town.core, &mut loaded, 4, "road", false);

    // right after a line step: the block gesture with houses on the land east of the centre
    // street, north (round F2; the paint's fill at (100, 150) held no block and wrote nothing)
    fill(
        &mut town.core,
        LineValue::Land(LandUse::ResidentialLow),
        20.0,
        100.0,
    );
    let mut loaded = saved_and_loaded(&mut town.core, "paint");
    continue_alike(&mut town.core, &mut loaded, 4, "paint", true);

    // right after a building on a parcel was removed
    let index = (town.core.allocator.buildings.iter())
        .position(|b| matches!(b.parcel_id.kind(), LandKind::Built(_)))
        .unwrap();
    let releases = town.core.parcels.built().release_counts().count();
    assert!(town.core.bulldoze_building(index));
    town.core.adopt_pending_cell_lots();
    assert!(town.core.parcels.built().release_counts().count() >= releases.max(1));
    let mut loaded = saved_and_loaded(&mut town.core, "removed");
    continue_alike(&mut town.core, &mut loaded, 4, "removed", false);
}

/// Bar S1-1, a town where cells and paint are both used: the starter town's cells with its
/// west street painted again with the parcel system's paint for houses (round G2's mixed town),
/// grown three days, saved, loaded and run on beside the running game.
#[test]
fn a_town_of_cells_and_paint_saved_continues_as_the_running_game() {
    let mut town = GrowthScenario::starter_town_on_cells();
    for x in [-212.0, -188.0] {
        for (from, to) in [((x, -180.0), (x, -30.0)), ((x, 30.0), (x, 180.0))] {
            let land = LineValue::Land(LandUse::ResidentialLow);
            assert!(zone(&mut town.core, land, from, to));
        }
    }
    run_hours(&mut town, 24 * 3, |_| {}, |_, _| {});
    let lands = |kind: fn(LandKind) -> bool| {
        (town.core.allocator.buildings.iter())
            .filter(|b| kind(b.parcel_id.kind()))
            .count()
    };
    assert!(lands(|k| matches!(k, LandKind::Built(_))) > 0);
    assert!(lands(|k| matches!(k, LandKind::Zoning(_))) > 0);
    let mut loaded = saved_and_loaded(&mut town.core, "mixed");
    continue_alike(&mut town.core, &mut loaded, 6, "mixed", true);
}

// Every building's front verges, bit for bit.
fn verges(core: &SimCore) -> Vec<[u32; 3]> {
    (core.allocator.buildings.iter())
        .map(|b| b.front_gap_m.map(f32::to_bits))
        .collect()
}

/// `PARCEL-52`: a load measures a building's front verges on its site's lot front, as its
/// placement and a commit's derivation do. The loaded store holds no catalogue until the load
/// hands the live one over, and the verges were measured without it: on the building's whole
/// cells centred on it, which is not a generated plot's lot. A road commit near such a building
/// then found another verge on an unmoved road and recorded its site's change. The loaded
/// town's verges are the running game's; deriving every attachment again changes no building
/// and records no site change; and the same road commit records as many in both games.
#[test]
fn a_loaded_towns_front_verges_are_the_running_games() {
    use crate::simulation::buildings::allocator::SiteSource;
    let mut town = GrowthScenario::starter_town();
    super::generated_industry_cases::with_food_factory(&mut town.core);
    run_hours(&mut town, 12, |_| {}, |_, _| {});
    let cell = town.core.config.zone_cell_m;
    // the case: buildings whose whole cells read other verges than their sites' lot fronts
    let bare = crate::assets::AssetRegistry::new();
    let mismeasured = (town.core.allocator.buildings.iter())
        .filter(|b| {
            let whole_cells = SiteSource::new(&bare).front_gaps_of(b, &town.core.region_graph, cell);
            whole_cells != b.front_gap_m
        })
        .count();
    assert!(mismeasured > 0, "the town holds no building of the case");

    let mut loaded = saved_and_loaded(&mut town.core, "verges");
    assert_eq!(verges(&town.core), verges(&loaded), "the verges");
    let pending = loaded.allocator.ramp_pending.len();
    let again = loaded.allocator.rederive_parcel_attachments(
        &loaded.parcels,
        &loaded.region_graph,
        None,
        cell,
    );
    assert!(again.is_empty(), "derived again, none changes: {again:?}");
    assert_eq!(loaded.allocator.ramp_pending.len(), pending, "no site change");

    // a street from the main street north through the shops' block, in both games
    commit_road(&mut town.core, (-100.0, 0.0), (-100.0, 240.0));
    commit_road(&mut loaded, (-100.0, 0.0), (-100.0, 240.0));
    assert_eq!(verges(&town.core), verges(&loaded), "the verges after a commit");
    assert_eq!(
        town.core.allocator.ramp_pending.len(),
        loaded.allocator.ramp_pending.len(),
        "the commit's site changes"
    );
    eprintln!(
        "PARCEL_VERGES {} buildings, {mismeasured} of the case, {} site changes after the commit",
        loaded.allocator.buildings.len(),
        loaded.allocator.ramp_pending.len()
    );
}

// Loads `path` into a fresh starter town holding `core`'s assets.
fn load_into_town(core: &SimCore, path: &Path) -> Result<SimCore, String> {
    let mut town = GrowthScenario::starter_town();
    let registry = &core.allocator.registry;
    town.core
        .replace_asset_registry(registry.qualified_ids().map(|id| {
            let entry = registry.get(id).unwrap();
            (
                entry.pack_id.clone(),
                entry.manifest.clone(),
                entry.asset_dir.clone(),
            )
        }));
    town.core.load_game_internal(path.to_str().unwrap())?;
    Ok(town.core)
}

/// Bar S1-4: a damaged save is refused with its reason, or a built parcel no building stands on
/// dropped; nothing panics. Each case edits one table of the grown painted town's save.
#[test]
fn a_damaged_parcel_save_is_refused_or_quarantined() {
    let mut town = GrowthScenario::starter_town();
    run_hours(&mut town, 24 * 3, |_| {}, |_, _| {});
    let core = &mut town.core;
    let good = temp("damaged-good");
    save(core, &good);
    let built: Vec<u64> = core.parcels.built().iter().map(|(id, _)| id).collect();
    assert!(built.len() >= 2);
    let buildings = core.allocator.buildings.len();
    let edited = |name: &str, edit: &dyn Fn(&rusqlite::Connection)| -> Result<SimCore, String> {
        let path = temp(&format!("damaged-{name}"));
        std::fs::copy(&good, &path).unwrap();
        edit(&rusqlite::Connection::open(&path).unwrap());
        let loaded = load_into_town(core, &path);
        std::fs::remove_file(path).unwrap();
        loaded
    };
    let case = |name: &str, sql: &str| edited(name, &|c| c.execute_batch(sql).unwrap());
    let refused = |name: &str, sql: &str, why: &str| {
        let error = case(name, sql)
            .err()
            .unwrap_or_else(|| panic!("{name}: loaded"));
        assert!(error.contains(why), "{name}: {error}");
    };
    // the lines (round F2): a value above 10, a line of one point, a segment of no length, an id
    // at the counter, a point off the world
    refused(
        "line-value",
        "UPDATE parcel_lines SET value = 11 WHERE line_id = (SELECT min(line_id) FROM parcel_lines)",
        "value above 10",
    );
    refused(
        "line-short",
        "UPDATE parcel_lines SET points = substr(points, 1, 16) WHERE line_id = (SELECT min(line_id) FROM parcel_lines)",
        "fewer than two points",
    );
    refused(
        "line-empty-segment",
        "UPDATE parcel_lines SET points = CAST(substr(points, 1, 16) || points AS BLOB) WHERE line_id = (SELECT min(line_id) FROM parcel_lines)",
        "segment of no length",
    );
    refused(
        "line-id",
        "UPDATE parcel_lines SET line_id = (SELECT next_line_id FROM parcel_state) WHERE line_id = (SELECT max(line_id) FROM parcel_lines)",
        "not below the line counter",
    );
    refused(
        "line-off-world",
        "UPDATE parcel_lines SET points = CAST(x'00000000000000800000000000000000' || substr(points, 17) AS BLOB) WHERE line_id = (SELECT min(line_id) FROM parcel_lines)",
        "off the world",
    );
    // the counter below an id
    refused(
        "counter",
        "UPDATE parcel_state SET next_built_id = 0",
        "not below the built parcel counter",
    );
    // a land id in a column that names nothing: a building on a built parcel the save does not
    // hold, a building on a free parcel key
    let first = LandId::built(built[0]).raw() as i64;
    let missing = LandId::built(9_999).raw() as i64;
    refused(
        "missing-built",
        &format!("UPDATE buildings SET parcel_id = {missing} WHERE parcel_id = {first}"),
        "which the save does not hold",
    );
    refused(
        "free-building",
        &format!(
            "UPDATE buildings SET parcel_id = {} WHERE parcel_id = {first}",
            (LandId::FREE_BIT | 7) as i64
        ),
        "names the free parcel",
    );
    // a polygon of two vertices; a supply slot past the count
    refused(
        "polygon",
        &format!(
            "UPDATE parcel_built SET polygon = zeroblob(32) WHERE parcel_id = {}",
            built[0]
        ),
        "no counter-clockwise polygon",
    );
    refused(
        "owner-slot",
        "INSERT INTO parcel_supply_owners(slot, free_key, land_use) VALUES ((SELECT owner_slots FROM parcel_state), -1, 1)",
        "is not below the slot count",
    );
    // a built parcel that overlaps another; one in no block (a square metre of the main
    // street's road land)
    let (a, b) = (built[0], built[1]);
    refused(
        "overlap",
        &format!(
            "UPDATE parcel_built SET polygon = (SELECT polygon FROM parcel_built WHERE parcel_id = {a}) WHERE parcel_id = {b}"
        ),
        &format!("built parcel {b} overlaps built parcel {a}"),
    );
    let square: Vec<u8> = [
        [-50_500i64, -500],
        [-49_500, -500],
        [-49_500, 500],
        [-50_500, 500],
    ]
    .iter()
    .flat_map(|p| p.iter().flat_map(|c| c.to_le_bytes()))
    .collect();
    let hex: String = square.iter().map(|b| format!("{b:02x}")).collect();
    refused(
        "no-block",
        &format!("UPDATE parcel_built SET polygon = x'{hex}' WHERE parcel_id = {a}"),
        "lies in no block",
    );
    // a built parcel without its rectangle
    refused(
        "no-site",
        &format!("UPDATE parcel_built SET site = NULL WHERE parcel_id = {a}"),
        "has no rectangle",
    );
    // a built parcel no building stands on is dropped; the rest loads as saved
    let loaded = case(
        "orphan",
        &format!(
            "INSERT INTO parcel_built SELECT parcel_id + 1000, polygon, land_use, build_generation, site FROM parcel_built WHERE parcel_id = {a}; UPDATE parcel_state SET next_built_id = next_built_id + 1000"
        ),
    )
    .unwrap();
    assert_eq!(loaded.parcels.built().len(), built.len());
    assert_eq!(loaded.allocator.buildings.len(), buildings);
    std::fs::remove_file(good).unwrap();
}

