// SPDX-License-Identifier: GPL-3.0-or-later

//! Round trips of the parcel tables by hand cases (bar S1-3, `docs/parcels.md` sections 19.6 and
//! 20.2): frontage lines at the world's edge with every value and their counter, built parcels
//! with their rectangles from id 0, a block's release count, keys with every bit set below the
//! top, and refusals of bad rows (format 136, round F2).

use super::*;
use crate::simulation::parcels::book::fixtures::{block_at, fill, grid_city};
use crate::simulation::save::schema::SCHEMA;

// The tables of `book` and `owners`, written and read again on the world `world`.
fn round_trip(
    book: &ParcelBook,
    owners: &SavedParcelOwners,
    world: &WorldFrame,
) -> SaveLoadResult<SavedParcels> {
    let mut conn = Connection::open_in_memory()?;
    conn.execute_batch(SCHEMA)?;
    let tx = conn.transaction()?;
    save(&tx, book, owners, &BuildingAllocator::new())?;
    tx.commit()?;
    load(&conn, world)
}

// A world of 1,100 m by 600 m from (-300 m, 100 m): the last chunk on each axis is a part chunk.
fn part_world() -> WorldFrame {
    WorldFrame::new((-300.0, 100.0), (1100.0, 600.0))
}

const HOUSES: LineValue = LineValue::Land(LandUse::ResidentialLow);

/// The lines: every value, points at the world's corners and edges, a line written and taken
/// out again (its id is not saved, the counter is), written and read again equal by the set's
/// hash, ids and counter included. No road holds them: a line on no curb is kept (section 20.2).
#[test]
fn lines_round_trip_with_their_counter_at_the_worlds_edge() {
    let world = part_world();
    let mut book = ParcelBook::new(world);
    let (lo, hi) = (world.origin, world.far);
    let mut lines = Vec::new();
    // every value; 8 and 9 are retired (`PARCEL-82`)
    for code in (0..=10u8).filter(|code| !matches!(code, 8 | 9)) {
        let x = lo[0] + i64::from(code) * 1_000;
        lines.push((
            LineValue::from_code(code).unwrap(),
            vec![[x, lo[1]], [x + 500, lo[1] + 7], [x + 900, hi[1]]],
        ));
    }
    lines.push((HOUSES, vec![[hi[0], hi[1]], [hi[0] - 1, hi[1]]]));
    let step = book.write_lines(lines).unwrap();
    assert_eq!(book.lines().len(), step.added.len());
    let gone = step.added[3].id;
    book.apply_lines(
        &crate::simulation::parcels::book::LineStep {
            added: vec![step.added[3].clone()],
            dropped: Vec::new(),
        },
        false,
    );
    let saved = round_trip(&book, &SavedParcelOwners::default(), &world).unwrap();
    assert!(saved.lines.get(gone).is_none());
    assert_eq!(saved.lines.next_id(), book.lines().next_id());
    assert_eq!(saved.lines.hash(), book.lines().hash());
    assert!(saved.lines == *book.lines());
}

/// The built parcels from id 0 with their rectangles, a released one's block count, the counter,
/// and keys with every bit set below the top (a block key, a free key that is `u64::MAX`):
/// written and read again equal, and put back into a book made from the same roads.
#[test]
fn built_parcels_releases_counter_and_slots_round_trip() {
    let mut core = grid_city();
    fill(&mut core, HOUSES, -100.0, -100.0);
    let key = block_at(&core, -100.0, -100.0);
    let book = &mut core.parcels;
    let parcels: Vec<Point> = book.free_parcels(key)[0].polygon.clone();
    let second: Vec<Point> = book.free_parcels(key)[1].polygon.clone();
    let site = |x: i64| SavedSite {
        block_origin: [-150_000, -150_000],
        anchor: [x, 7_000],
        dir: [3, -4],
        along: -12_345,
        across: 1 << 40,
    };
    let record = |polygon: &[Point]| BuiltRecord {
        polygon: book.to_world(key, polygon).unwrap(),
        land_use: LandUse::ResidentialLow,
        build_generation: 0,
    };
    let (first_record, second_record) = (record(&parcels), record(&second));
    let zero = book.add_built_site(first_record.clone(), site(1));
    assert_eq!(zero, 0, "the first built id is zero");
    let one = book.add_built_site(second_record, site(2));
    book.release_built_of_building(one).unwrap();
    assert_eq!(book.built().releases(key), 1);
    let owners = SavedParcelOwners {
        len: 4,
        held: vec![
            (0, u64::MAX, LandUse::CommercialLow),
            (3, LandId::FREE_BIT | 1, LandUse::IndustrialLow),
        ],
    };
    let world = *book.world();
    let saved = round_trip(book, &owners, &world).unwrap();
    assert_eq!(saved.owners, owners);
    assert_eq!(saved.next_built_id, 2);
    assert_eq!(saved.releases, BTreeMap::from([(key, 1)]));
    assert_eq!(
        saved.built,
        vec![SavedBuilt {
            id: 0,
            record: first_record.clone(),
            site: Some(site(1)),
        }]
    );
    // a block key with its top bit set, through the book's own release counts
    let mut again =
        ParcelBook::from_roads(world, &core.region_graph, &core.transit_network.roadbed);
    let releases = BTreeMap::from([(key, 1), (u64::MAX, 7)]);
    let left_out = again.restore_saved(saved.lines, saved.built, 2, releases.clone(), &|_| None);
    assert!(left_out.is_empty());
    let saved = round_trip(&again, &owners, &world).unwrap();
    assert_eq!(saved.releases, releases);
    assert_eq!(again.built().get(0), Some(&first_record));
    assert_eq!(again.built().site(0), Some(&site(1)));
    assert_eq!(again.built().next_id(), 2);
}

/// Bad rows of the lines and the built parcels are refused with their reason (bars S1-4 and
/// F2's load refusals of section 20.2).
/// Bar P13s-5: the drive side's byte of format 137 carries the plot form (round P13s) with no
/// format step: every form round-trips through a rectangle's bytes; the bytes round P13c wrote,
/// 0 and 1, read as that drive side with the own walk at 6 m; `0xFF` is an authored site; any
/// other byte is refused.
#[test]
fn a_rectangles_byte_carries_the_plot_form_and_reads_round_p13cs_bytes() {
    use crate::simulation::parcels::plot::{DriveSide, PlotForm, Walk};
    let world = part_world();
    let site = SavedSite {
        block_origin: [0, 128_000],
        anchor: [1_000, 2_000],
        dir: [25_000, -3],
        along: 77,
        across: 0,
    };
    for form in (0..PlotForm::COUNT).map(PlotForm::of_index) {
        let choice = PlotChoice::house(form);
        let bytes = pack_site(&site, Some(choice));
        assert_eq!(bytes.len(), SITE_BYTES);
        assert_eq!(unpack_site(&bytes, &world), Some((site, Some(choice))));
    }
    let mut bytes = pack_site(&site, None);
    assert_eq!(bytes[SITE_BYTES - 1], 0xFF);
    assert_eq!(unpack_site(&bytes, &world), Some((site, None)));
    for (byte, side) in [(0u8, DriveSide::Right), (1, DriveSide::Left)] {
        bytes[SITE_BYTES - 1] = byte;
        let (_, choice) = unpack_site(&bytes, &world).unwrap();
        let form = choice.and_then(PlotChoice::form).unwrap();
        assert_eq!((form.side(), form.walk(), form.gap_mm()), (side, Walk::Own, 6_000));
    }
    for byte in 16..0xFF {
        bytes[SITE_BYTES - 1] = byte;
        assert_eq!(unpack_site(&bytes, &world), None, "byte {byte}");
    }
}

#[test]
fn bad_parcel_rows_are_refused() {
    let world = part_world();
    let mut conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    {
        let tx = conn.transaction().unwrap();
        save(&tx, &ParcelBook::new(world), &SavedParcelOwners::default(), &BuildingAllocator::new()).unwrap();
        tx.commit().unwrap();
    }
    let refused = |sql: &str, why: &str| {
        let tx = conn.unchecked_transaction().unwrap();
        tx.execute_batch(sql).unwrap();
        let error = load(&tx, &world).err().unwrap().to_string();
        assert!(error.contains(why), "{sql}: {error}");
        tx.rollback().unwrap();
    };
    let polygon = |points: &[[i64; 2]]| -> String {
        points
            .iter()
            .flat_map(|p| p.iter().flat_map(|c| c.to_le_bytes()))
            .map(|b| format!("{b:02x}"))
            .collect()
    };
    let square = [
        [0, 200_000],
        [10_000, 200_000],
        [10_000, 210_000],
        [0, 210_000],
    ];
    let clockwise: Vec<[i64; 2]> = square.iter().rev().copied().collect();
    // the lines: too few points, a segment of no length, a value above 10 or retired (8 and 9,
    // `PARCEL-82`), an id at the counter
    // or zero, a point off the world, a counter of zero
    let line = |id: i64, value: i64, points: &[[i64; 2]]| {
        format!(
            "UPDATE parcel_state SET next_line_id = 5; INSERT INTO parcel_lines VALUES ({id}, {value}, x'{}')",
            polygon(points)
        )
    };
    let (a, b) = ([0, 200_000], [10_000, 200_000]);
    refused(&line(1, 1, &[a]), "fewer than two points");
    refused(&line(1, 1, &[a, a, b]), "segment of no length");
    for value in [8, 9, 11] {
        refused(&line(1, value, &[a, b]), "has no line value");
    }
    refused(&line(5, 1, &[a, b]), "not below the line counter");
    refused(&line(0, 1, &[a, b]), "not below the line counter");
    refused(&line(1, 1, &[a, [2_000_000, 200_000]]), "off the world");
    refused(
        "UPDATE parcel_state SET next_line_id = 5; INSERT INTO parcel_lines VALUES (1, 1, x'0102')",
        "has no points",
    );
    refused("UPDATE parcel_state SET next_line_id = 0", "line counter out of range");
    refused(
        &format!(
            "UPDATE parcel_state SET next_built_id = 1; INSERT INTO parcel_built VALUES (0, x'{}', 1, 0, NULL)",
            polygon(&clockwise)
        ),
        "no counter-clockwise polygon",
    );
    refused(
        &format!(
            "UPDATE parcel_state SET next_built_id = 1; INSERT INTO parcel_built VALUES (0, x'{}', 10, 0, NULL)",
            polygon(&square)
        ),
        "has no land use",
    );
    // the retired ids of industrial medium and high (`PARCEL-82`)
    for land_use in [8, 9] {
        refused(
            &format!(
                "UPDATE parcel_state SET next_built_id = 1; INSERT INTO parcel_built VALUES (0, x'{}', {land_use}, 0, NULL)",
                polygon(&square)
            ),
            "has no land use",
        );
    }
    refused(
        &format!(
            "UPDATE parcel_state SET next_built_id = 1; INSERT INTO parcel_built VALUES (0, x'{}', 1, 0, zeroblob(64))",
            polygon(&square)
        ),
        "rectangle out of range",
    );
    refused(
        "INSERT INTO parcel_blocks VALUES (5, 0)",
        "release count of zero",
    );
    refused(
        "UPDATE parcel_state SET owner_slots = 2; INSERT INTO parcel_supply_owners VALUES (0, 5, 1)",
        "no free parcel key",
    );
    refused(
        "UPDATE parcel_state SET owner_slots = 2; INSERT INTO parcel_supply_owners VALUES (0, -1, 1); INSERT INTO parcel_supply_owners VALUES (1, -1, 1)",
        "no free parcel key of its own",
    );
    refused(
        "UPDATE parcel_state SET owner_slots = -1",
        "slot count out of range",
    );
}

/// Bar S1-7, a record run by hand in release under the exclusive timing lock: the save and the
/// load of the benchmark city on parcels (`PopulatedCity::build(30_000)`,
/// its book as the build left it, round p12-P1-6) as it is, then with every block zoned with
/// houses by the block gesture's
/// lines (round F2): the whole save and load,
/// the parcel writer's part (into an in-memory database), the parcel tables' bytes, and the
/// load's parcel part step by step (the tables read and checked, the store from nothing, the
/// built parcels put back, the buildings' land told, the zoned blocks cut). Medians of
/// `PARCEL_SAVE_SAMPLES` (default 5) samples.
#[test]
#[ignore = "a record on the benchmark city; run by hand in release"]
fn parcel_save_record_on_the_benchmark_city() {
    use crate::nodes::sim::core::{PopulatedCity, SimCore};
    use crate::simulation::core::config::WorldConfig;
    use crate::simulation::parcels::book::fixtures::inside_point;
    use std::time::Instant;
    let samples: usize = std::env::var("PARCEL_SAVE_SAMPLES")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(5);
    let median = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
    // The city on parcels (`PARCEL-12` round p12-P1-6): its book holds the Street strokes'
    // lines and the built parcels the fill placed, as the running game holds them.
    let (mut core, _) = PopulatedCity::build(30_000).into_core();
    core.adopt_book_and_seal_take();
    let world = *core.parcels.world();
    let path = std::env::temp_dir().join(format!("metrum-parcel-record-{}.sqlite", std::process::id()));
    let fresh = |core: &SimCore| {
        let mut loaded = SimCore {
            benchmark_mode: true,
            ..SimCore::new(WorldConfig::new(2048.0, 2048.0, 40.0, 10.0))
        };
        let registry = &core.allocator.registry;
        loaded.replace_asset_registry(registry.qualified_ids().map(|id| {
            let entry = registry.get(id).unwrap();
            (entry.pack_id.clone(), entry.manifest.clone(), entry.asset_dir.clone())
        }));
        loaded
    };
    let record = |core: &mut SimCore, label: &str| {
        let mut save_ms = Vec::new();
        for _ in 0..samples {
            let t = Instant::now();
            core.save_game_settled_at(path.to_str().unwrap(), None, 1).unwrap();
            save_ms.push(ms(t));
        }
        let bytes = std::fs::metadata(&path).unwrap().len();
        let conn = Connection::open(&path).unwrap();
        let table_bytes: i64 = conn
            .query_row(
                "SELECT (SELECT coalesce(sum(length(points) + 16), 0) FROM parcel_lines) + (SELECT coalesce(sum(length(polygon) + coalesce(length(site), 0)), 0) FROM parcel_built) + 16 * (SELECT count(*) FROM parcel_blocks) + 24 * (SELECT count(*) FROM parcel_supply_owners)",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let chunks: i64 = conn
            .query_row("SELECT count(*) FROM parcel_lines", [], |r| r.get(0))
            .unwrap();
        drop(conn);
        let owners = core.demand.saved_parcel_owners();
        let mut writer_ms = Vec::new();
        for _ in 0..samples {
            let mut memory = Connection::open_in_memory().unwrap();
            memory.execute_batch(SCHEMA).unwrap();
            let tx = memory.transaction().unwrap();
            let t = Instant::now();
            save(&tx, &core.parcels, &owners, &core.allocator).unwrap();
            writer_ms.push(ms(t));
            tx.commit().unwrap();
        }
        let mut load_ms = Vec::new();
        let mut loaded = fresh(core);
        for _ in 0..samples.min(3) {
            loaded = fresh(core);
            let t = Instant::now();
            loaded.load_game_internal(path.to_str().unwrap()).unwrap();
            load_ms.push(ms(t));
        }
        // the load's parcel part, step by step, on the loaded game's roads and buildings
        let mut parts = [const { Vec::new() }; 5];
        for _ in 0..samples {
            let conn = Connection::open(&path).unwrap();
            let t = Instant::now();
            let saved = load(&conn, &world).unwrap();
            parts[0].push(ms(t));
            let t = Instant::now();
            let mut book = ParcelBook::from_roads(
                world,
                &loaded.region_graph,
                &loaded.transit_network.roadbed,
            );
            parts[1].push(ms(t));
            let t = Instant::now();
            let left_out = book.restore_saved(
                saved.lines,
                saved.built,
                saved.next_built_id,
                saved.releases,
                &|_| None,
            );
            parts[2].push(ms(t));
            assert!(left_out.is_empty());
            let mut allocator = loaded.allocator.clone();
            let t = Instant::now();
            allocator.tell_book(&mut book, loaded.config.zone_cell_m);
            parts[3].push(ms(t));
            let t = Instant::now();
            book.cut_loaded();
            parts[4].push(ms(t));
            assert_eq!(book.painted_block_count(), core.parcels.painted_block_count());
        }
        let [read, store, restore, told, cut] = parts.map(median);
        eprintln!(
            "RECORD {label}: zoned blocks {} lines {chunks} built {} buildings {}; save {:.1} ms (parcel writer {:.3} ms), file {bytes} bytes (parcel tables {table_bytes}); load {:.1} ms (parcel tables read and checked {read:.2} ms, store {store:.2}, built put back {restore:.3}, land told {told:.2}, cut {cut:.2})",
            core.parcels.painted_block_count(),
            core.parcels.built().len(),
            core.allocator.buildings.len(),
            median(save_ms),
            median(writer_ms),
            median(load_ms),
        );
    };
    record(&mut core, "bare");
    let points: Vec<(f32, f32)> = (core.parcels.store().road_blocks().blocks.iter())
        .filter_map(inside_point)
        .map(|p| (p[0] as f32 / 1000.0, p[1] as f32 / 1000.0))
        .collect();
    for &(x, z) in &points {
        fill(&mut core, HOUSES, x, z);
    }
    record(&mut core, "zoned with houses");
    let _ = std::fs::remove_file(&path);
}
