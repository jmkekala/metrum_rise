// SPDX-License-Identifier: GPL-3.0-or-later

//! Round trips of the parcel tables by hand cases (bar S1-3, `docs/parcels.md` sections 19.6 and
//! 20.2): frontage lines at the world's edge with every value and their counter, built parcels
//! with their rectangles from id 0, a block's release count, keys with every bit set below the
//! top, and refusals of bad rows (format 136, round F2).

use super::*;
use crate::simulation::save::schema::SCHEMA;
use super::fixtures::{HOUSES, round_trip};

// A world of 1,100 m by 600 m from (-300 m, 100 m): the last chunk on each axis is a part chunk.
fn part_world() -> WorldFrame {
    WorldFrame::new((-300.0, 100.0), (1100.0, 600.0))
}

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
