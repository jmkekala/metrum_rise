// SPDX-License-Identifier: GPL-3.0-or-later

//! The lines and what they zone (`docs/parcels.md` section 20.2), by coordinates on the block of
//! the worked examples.

use super::*;
use crate::simulation::parcels::blocks::WorldFrame;

const HOUSES: LineValue = LineValue::Land(LandUse::ResidentialLow);
const ROWS: LineValue = LineValue::Land(LandUse::ResidentialMedium);
const SHOPS: LineValue = LineValue::Land(LandUse::CommercialLow);
const SOUTH: usize = 1;
const EAST: usize = 3;

fn world() -> WorldFrame {
    WorldFrame::new((-2048.0, -2048.0), (4096.0, 4096.0))
}

// The example block (sides west, south, north, east), placed with its origin at `origin`.
fn block_at(origin: Point) -> RoadBlock {
    closed_at(&rounded_block(160_000, 120_000), origin)
}

fn zoned(block: &RoadBlock, lines: &FrontageLines) -> BlockZoning {
    let normal = Block::new(&block.input).unwrap();
    match_block(block, &normal, lines, &mut MatchCounters::default())
}

fn piece(start: i64, end: i64, value: LineValue) -> Zoned {
    Zoned { start, end, value }
}

#[test]
fn the_set_refuses_bad_lines_and_keeps_ids() {
    let mut lines = FrontageLines::new(world());
    assert_eq!(
        lines.draw(HOUSES, vec![[0, 0]], None),
        Err(LineError::TooFewPoints)
    );
    assert_eq!(
        lines.draw(HOUSES, vec![[0, 0], [0, 0]], None),
        Err(LineError::EmptySegment)
    );
    assert_eq!(
        lines.draw(HOUSES, vec![[0, 0], [3_000_000, 0]], None),
        Err(LineError::OffWorld)
    );
    assert_eq!(
        lines.draw(HOUSES, vec![[0, 0], [1, 0]], Some(0)),
        Err(LineError::BadDepth)
    );
    let a = lines.draw(HOUSES, vec![[0, 0], [10_000, 0]], None).unwrap();
    let b = lines
        .draw(SHOPS, vec![[0, 600_000], [10_000, 600_000]], Some(25_000))
        .unwrap();
    assert_eq!((a, b, lines.next_id()), (1, 2, 3));
    let hash = lines.hash();
    // a line taken out and put back under its id: the same set
    let line = lines.remove(a).unwrap();
    assert_ne!(lines.hash(), hash);
    assert_eq!(lines.restore(line.clone()), Ok(()));
    assert_eq!(lines.hash(), hash);
    assert_eq!(lines.restore(line), Err(LineError::IdNotFree));
    // the index: a box near the first line finds it, one near neither finds none
    let mut ids = Vec::new();
    lines.in_box([5_000, 1_000, 6_000, 2_000], &mut ids);
    assert_eq!(ids, vec![a]);
    lines.in_box([1_000_000, 1_000_000, 1_000_001, 1_000_001], &mut ids);
    assert!(ids.is_empty());
    for code in (0..=10).filter(|code| !matches!(code, 8 | 9)) {
        assert_eq!(LineValue::from_code(code).unwrap().code(), code);
    }
    // 8 and 9, industrial medium and high until `PARCEL-82`, are retired
    for code in [8, 9, 11] {
        assert_eq!(LineValue::from_code(code), None);
    }
}

// A line along the south curb from 30 m to 100 m zones exactly that; within 4 m of the curb on
// the land side or the road side it still does, beyond it not; drawn the other way, or turned
// by more than 45 degrees, it zones nothing.
#[test]
fn a_line_zones_the_curb_it_runs_along() {
    let block = block_at([100_000, -300_000]);
    let o = block.origin;
    let at = |x: i64, y: i64| [o[0] + x, o[1] + y];
    let one = |points: Vec<Point>| {
        let mut lines = FrontageLines::new(world());
        lines.draw(HOUSES, points, None).unwrap();
        zoned(&block, &lines).sides[SOUTH].clone()
    };
    let want = vec![piece(30_000, 100_000, HOUSES)];
    assert_eq!(one(vec![at(37_000, 5_000), at(107_000, 5_000)]), want);
    assert_eq!(one(vec![at(37_000, 8_999), at(107_000, 8_999)]), want);
    assert_eq!(one(vec![at(37_000, 1_001), at(107_000, 1_001)]), want);
    assert_eq!(one(vec![at(37_000, 9_001), at(107_000, 9_001)]), vec![]);
    assert_eq!(one(vec![at(107_000, 5_000), at(37_000, 5_000)]), vec![]);
    // 44.7 degrees: the curb within 4 m of the line, near its start, is zoned
    let near = one(vec![at(37_000, 5_000), at(137_000, 104_000)]);
    assert_eq!(near.len(), 1);
    assert_eq!(near[0].start, 30_000);
    assert!(near[0].end > 33_000 && near[0].end < 37_000, "{near:?}");
    assert_eq!(one(vec![at(37_000, 5_000), at(137_000, 106_000)]), vec![]);
    // a line round the south-east corner zones both sides it runs along, not the return
    let mut lines = FrontageLines::new(world());
    let corner = vec![at(100_000, 5_000), at(155_000, 5_000), at(155_000, 60_000)];
    lines.draw(SHOPS, corner, None).unwrap();
    let z = zoned(&block, &lines);
    assert_eq!(z.sides[SOUTH], vec![piece(93_000, 146_000, SHOPS)]);
    assert_eq!(z.sides[EAST], vec![piece(0, 53_000, SHOPS)]);
}

// The line of the greater id wins; erase unzones; neighbours of one value are one piece; a
// line's parts on a side are joined across gaps shorter than 4 m and not across longer ones.
#[test]
fn the_latest_line_wins_and_gaps_under_t_are_joined() {
    let block = block_at([0, 0]);
    let mut lines = FrontageLines::new(world());
    let south = |a: i64, b: i64| vec![[a + 7_000, 5_000], [b + 7_000, 5_000]];
    lines.draw(HOUSES, south(10_000, 100_000), None).unwrap();
    lines.draw(SHOPS, south(50_000, 70_000), None).unwrap();
    lines
        .draw(LineValue::Erase, south(60_000, 65_000), None)
        .unwrap();
    lines.draw(HOUSES, south(100_000, 120_000), None).unwrap();
    lines
        .draw(LineValue::KeepEmpty, south(130_000, 140_000), None)
        .unwrap();
    assert_eq!(
        zoned(&block, &lines).sides[SOUTH],
        vec![
            piece(10_000, 50_000, HOUSES),
            piece(50_000, 60_000, SHOPS),
            piece(65_000, 70_000, SHOPS),
            piece(70_000, 120_000, HOUSES),
            piece(130_000, 140_000, LineValue::KeepEmpty),
        ]
    );
    // two lines of one cut side by side stay two pieces of their own land uses
    let mut lines = FrontageLines::new(world());
    lines.draw(HOUSES, south(0, 60_000), None).unwrap();
    lines.draw(ROWS, south(60_000, 146_000), None).unwrap();
    assert_eq!(
        zoned(&block, &lines).sides[SOUTH],
        vec![piece(0, 60_000, HOUSES), piece(60_000, 146_000, ROWS)]
    );
    // a line that leaves the curb for a stretch: joined across 3.5 m, not across 4.5 m
    for (gap, want) in [(3_500, 1), (4_500, 2)] {
        let mut lines = FrontageLines::new(world());
        let points = vec![
            [17_000, 5_000],
            [50_000, 5_000],
            [50_000 + gap / 2, 30_000],
            [50_000 + gap, 5_000],
            [100_000, 5_000],
        ];
        lines.draw(HOUSES, points, None).unwrap();
        let got = zoned(&block, &lines).sides[SOUTH].clone();
        assert_eq!(got.len(), want, "{gap}: {got:?}");
        assert_eq!((got[0].start, got[want - 1].end), (10_000, 93_000));
    }
}

// Lines drawn along every side's whole curb zone the block whole; the same lines drawn in
// another order (no two overlap) zone it the same.
#[test]
fn lines_along_the_whole_curb_zone_the_block_whole_in_any_order() {
    let block = block_at([-512_000, 512_000]);
    let normal = Block::new(&block.input).unwrap();
    let lengths = side_lengths(&normal);
    let values = [
        HOUSES,
        SHOPS,
        ROWS,
        LineValue::Land(LandUse::IndustrialLow),
    ];
    let mut first = FrontageLines::new(world());
    let mut second = FrontageLines::new(world());
    for side in 0..4 {
        first
            .draw(
                values[side],
                curb_points(&block, side, 0, lengths[side]),
                None,
            )
            .unwrap();
    }
    for side in (0..4).rev() {
        second
            .draw(
                values[side],
                curb_points(&block, side, 0, lengths[side]),
                None,
            )
            .unwrap();
    }
    let z = zoned(&block, &first);
    for side in 0..4 {
        assert_eq!(z.sides[side], vec![piece(0, lengths[side], values[side])]);
    }
    assert_eq!(zoned(&block, &second), z);
}
