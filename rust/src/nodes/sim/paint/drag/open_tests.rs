// SPDX-License-Identifier: GPL-3.0-or-later

//! The zoning drag on open land (`PARCEL-39` round U2b, `docs/parcels.md` section 20.32, "As
//! built: round U2b", bar U2b-3): the preview of the last move, cut from the press's copies by
//! the window rule the commit runs, is what the release commits, bit for bit, for four drags on
//! the open town: a new stretch, one joining two zonings, an erase splitting one, and one across
//! a cell line beside built land. The released open land holds no free parcel the preview did
//! not show.

use super::tests::{Dragged, assert_preview_is_commit, gesture};
use super::*;
use crate::simulation::parcels::book::BuiltRecord;
use crate::simulation::parcels::book::open_tests::open_town;
use crate::simulation::parcels::book::tests::zone;
use crate::simulation::parcels::land_use::LandUse;

const HOUSES: LineValue = LineValue::Land(LandUse::ResidentialLow);
const SHOPS: LineValue = LineValue::Land(LandUse::CommercialLow);

// The open town's main street runs along z = 100 m; places 8 m north and south of its centre.
const NORTH: f64 = 108.0;
const SOUTH: f64 = 92.0;

// The preview against the commit (`assert_preview_is_commit`), and every block the release left
// with free parcels about the drawn lines is one the preview showed.
fn assert_open_preview_is_commit(core: &mut SimCore, dragged: &Dragged, name: &str) {
    assert!(dragged.committed.written >= 1, "{name}: {:?}", dragged.committed);
    assert_preview_is_commit(core, dragged, name);
    let mut b = [i64::MAX, i64::MAX, i64::MIN, i64::MIN];
    for p in dragged.lines.iter().flat_map(|(_, points)| points) {
        b = [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])];
    }
    let book = &core.parcels;
    for key in book.entries_meeting(b) {
        if book.free_block(key).is_some() {
            assert!(
                dragged.preview.entries.contains_key(&key),
                "{name}: block {key:#x} committed but not previewed"
            );
        }
    }
    let open = book.open_blocks().zoned();
    assert!(!open.blocks.is_empty(), "{name}: open land zoned");
}

/// U2b-3: four drags on open land, each previewed as committed.
#[test]
fn the_preview_on_open_land_is_what_the_release_commits() {
    let mut core = open_town();
    // a new stretch on open land
    let new = gesture(
        &mut core,
        DragControl::Street,
        HOUSES,
        &[(-300.0, NORTH), (-250.0, NORTH), (-180.0, NORTH)],
    );
    assert_open_preview_is_commit(&mut core, &new, "a new stretch");

    // one joining two zonings: a second stretch past a gap, then a drag across the gap
    assert!(zone(&mut core, HOUSES, (-150.0, NORTH as f32), (-60.0, NORTH as f32)));
    core.adopt_pending_cell_lots();
    let zonings = core.parcels.open_blocks().zoned().blocks.len();
    let join = gesture(
        &mut core,
        DragControl::Street,
        HOUSES,
        &[(-190.0, NORTH), (-140.0, NORTH)],
    );
    assert_open_preview_is_commit(&mut core, &join, "a join");
    assert!(
        core.parcels.open_blocks().zoned().blocks.len() < zonings,
        "the two zonings joined"
    );

    // an erase splitting one zoning in two
    assert!(zone(&mut core, SHOPS, (200.0, SOUTH as f32), (460.0, SOUTH as f32)));
    core.adopt_pending_cell_lots();
    let before = core.parcels.open_blocks().zoned().blocks.len();
    let erase = gesture(
        &mut core,
        DragControl::Street,
        LineValue::Erase,
        &[(300.0, SOUTH), (340.0, SOUTH)],
    );
    assert_open_preview_is_commit(&mut core, &erase, "an erase");
    assert_eq!(
        core.parcels.open_blocks().zoned().blocks.len(),
        before + 1,
        "the erase split one zoning in two"
    );

    // one across the cell line x = 0 beside built land: a built parcel on a zoned stretch west
    // of the line, then a drag from it across the line
    assert!(zone(&mut core, HOUSES, (-60.0, SOUTH as f32), (-5.0, SOUTH as f32)));
    core.adopt_pending_cell_lots();
    let book = &mut core.parcels;
    let (key, _) = book.block_at([-40_000, 92_000]).expect("an open block");
    let entry = book.free_block(key).expect("zoned");
    let polygon = entry.free_parcels()[0].polygon.clone();
    let polygon = book.to_world(key, &polygon).expect("a polygon");
    let build_generation = book.built().releases(key);
    book.add_built(BuiltRecord {
        polygon,
        land_use: LandUse::ResidentialLow,
        build_generation,
    });
    let across = gesture(
        &mut core,
        DragControl::Street,
        HOUSES,
        &[(-10.0, SOUTH), (40.0, SOUTH), (80.0, SOUTH)],
    );
    let xs: Vec<i64> = (across.lines.iter())
        .flat_map(|(_, points)| points.iter().map(|p| p[0]))
        .collect();
    assert!(
        xs.iter().any(|&x| x < 0) && xs.iter().any(|&x| x > 0),
        "the drag crosses the cell line: {xs:?}"
    );
    assert_open_preview_is_commit(&mut core, &across, "across a cell line beside built land");
}
