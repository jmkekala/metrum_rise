// SPDX-License-Identifier: GPL-3.0-or-later

//! Round trips of the parcel tables by hand cases (bar S1-3, `docs/parcels.md` section 19.6):
//! paint at the world's edge and an emptied chunk, built parcels with their rectangles from id 0,
//! a block's release count, keys with every bit set below the top, and refusals of bad rows.

use super::*;
use crate::simulation::parcels::book::tests::{block_at, fill, grid_city};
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
    save(&tx, book, owners)?;
    tx.commit()?;
    load(&conn, world)
}

// A world of 1,100 m by 600 m from (-300 m, 100 m): the last chunk on each axis is a part chunk.
fn part_world() -> WorldFrame {
    WorldFrame::new((-300.0, 100.0), (1100.0, 600.0))
}

const HOUSES: Paint = Paint::Land(LandUse::ResidentialLow);

/// The paint: texels at the world's last corner, at chunk borders, every value, and a chunk
/// painted and emptied again, which is not held and not saved.
#[test]
fn paint_round_trips_at_the_worlds_edge_and_an_emptied_chunk_is_not_saved() {
    let world = part_world();
    let mut book = ParcelBook::new(world);
    let raster = book.raster_mut();
    for (k, t) in [
        [0, 0],
        [255, 0],
        [256, 256],
        [549, 299],
        [512, 256],
        [300, 10],
    ]
    .into_iter()
    .enumerate()
    {
        raster.set(t, Paint::from_code(1 + (k % 11) as u8).unwrap());
    }
    raster.set([549, 298], Paint::Park);
    raster.set([548, 299], Paint::KeepEmpty);
    // chunk (1, 0) holds one texel, then none
    raster.set([300, 10], Paint::None);
    assert_eq!(
        raster.chunks().collect::<Vec<_>>(),
        [(0, 0), (1, 1), (2, 1)]
    );
    let saved = round_trip(&book, &SavedParcelOwners::default(), &world).unwrap();
    assert!(saved.raster == *book.raster());
    assert_eq!(saved.raster.hash(), book.raster().hash());
    assert!(saved.raster.chunk_bytes((1, 0)).is_none());
    assert!(saved.raster.chunk_bytes((2, 1)).is_some());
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
    let left_out = again.restore_saved(saved.raster, saved.built, 2, releases.clone());
    assert!(left_out.is_empty());
    let saved = round_trip(&again, &owners, &world).unwrap();
    assert_eq!(saved.releases, releases);
    assert_eq!(again.built().get(0), Some(&first_record));
    assert_eq!(again.built().site(0), Some(&site(1)));
    assert_eq!(again.built().next_id(), 2);
}

/// Bad rows of the paint and the built parcels are refused with their reason (bar S1-4).
#[test]
fn bad_parcel_rows_are_refused() {
    let world = part_world();
    let mut conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    {
        let tx = conn.transaction().unwrap();
        save(&tx, &ParcelBook::new(world), &SavedParcelOwners::default()).unwrap();
        tx.commit().unwrap();
    }
    let refused = |sql: &str, why: &str| {
        let tx = conn.unchecked_transaction().unwrap();
        tx.execute_batch(sql).unwrap();
        let error = load(&tx, &world).err().unwrap().to_string();
        assert!(error.contains(why), "{sql}: {error}");
        tx.rollback().unwrap();
    };
    // a texel past the world's edge in the last part chunk: place (300 - 256) * 256 + 0 = row 44
    let mut bytes = vec![0u8; CHUNK_BYTES];
    bytes[(44 * 256) / 2] = 1;
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    refused(
        &format!("INSERT INTO parcel_paint_chunks VALUES (0, 1, x'{hex}')"),
        "outside the world",
    );
    refused(
        "INSERT INTO parcel_paint_chunks VALUES (0, 0, zeroblob(32769))",
        "not 32768",
    );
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
