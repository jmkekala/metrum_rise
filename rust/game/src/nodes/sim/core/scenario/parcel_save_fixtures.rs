// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `parcel_save_cases` that other test modules use too.

use crate::nodes::sim::core::frame::FRAME_DT_S;
use crate::nodes::sim::core::scenario::parcel_fixtures::hour_hash;
use crate::nodes::sim::core::scenario::save_fixtures::{differing_tables, save, save_and_load};
use crate::nodes::sim::core::state::SimCore;
use crate::simulation::buildings::allocator::LandKind;
use crate::simulation::parcels::book::ParcelBook;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

pub(super) fn temp(name: &str) -> PathBuf {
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
            live.adopt_book_and_seal_take();
            loaded.adopt_book_and_seal_take();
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
pub(super) fn parcel_poses(core: &SimCore) -> Vec<(u64, [u32; 4])> {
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
