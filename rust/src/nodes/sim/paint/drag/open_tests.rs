// SPDX-License-Identifier: GPL-3.0-or-later

//! The zoning drag on open land (`PARCEL-39` round U2b, `docs/parcels.md` section 20.32, "As
//! built: round U2b", bar U2b-3): the preview of the last move, cut from the press's copies by
//! the window rule the commit runs, is what the release commits, bit for bit, for five drags on
//! the open town: a new stretch, one joining two zonings, an erase splitting one, one across a
//! cell line beside built land, and (round U5) one ending at a street corner. The released open
//! land holds no free parcel the preview did not show. Round U2c: the press copies what the
//! stroke's window can read, not the background.

use super::tests::{Dragged, assert_preview_is_commit, gesture};
use super::*;
use crate::nodes::sim::core::CityTreasury;
use crate::simulation::core::config::WorldConfig;
use crate::simulation::parcels::book::BuiltRecord;
use crate::simulation::parcels::book::open_tests::open_town;
use crate::simulation::parcels::book::tests::{commit, zone};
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

/// U2b-3 and U5-5: five drags on open land, each previewed as committed.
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

    // round U5: one ending at a street corner beside an unzoned side street (the junction at
    // x = 100 m): the corner parcel, which follows the curb return, is previewed as committed
    let corner = gesture(
        &mut core,
        DragControl::Street,
        HOUSES,
        &[(20.0, NORTH), (60.0, NORTH), (96.0, NORTH)],
    );
    let east = (corner.lines.iter())
        .flat_map(|(_, points)| points.iter().map(|p| p[0]))
        .max();
    assert!(
        east.is_some_and(|x| x > 85_000),
        "the stretch runs to its side's end at the corner: {east:?}"
    );
    assert_open_preview_is_commit(&mut core, &corner, "a stretch ending at a corner");
}

// Round U2c's town on a flat world of 6,144 m (cell and chunk lines every 512 m from x = -3,072
// m): a street of 400 m along z = 100 m from x = -2,900 m, its north side zoned from x = -2,850
// to -2,780 m, and `n` streets of 200 m from x = 400 to 600 m, 350 m apart, each zoned on its
// north side: about 3 km east of the first, past what a stroke on it can read (its zoning's box
// grown by four cells, x up to 0) but within round U2b's fixed copy (the drag's region grown by
// rule 7's bound and five cells, x up to about 1,210 m).
pub(super) fn background_town(n: usize) -> SimCore {
    let mut core = SimCore {
        treasury: CityTreasury::new(1.0e9),
        ..SimCore::new(WorldConfig::new(6144.0, 6144.0, 40.0, 10.0))
    };
    core.benchmark_mode = false;
    core.precompute_road_mesh_data();
    commit(&mut core, (-2900.0, 100.0), (-2700.0, 100.0));
    commit(&mut core, (-2700.0, 100.0), (-2500.0, 100.0));
    for k in 0..n {
        let z = -2800.0 + 350.0 * k as f32;
        commit(&mut core, (400.0, z), (600.0, z));
        assert!(zone(&mut core, HOUSES, (420.0, z + 8.0), (580.0, z + 8.0)), "{k}");
    }
    assert!(zone(&mut core, HOUSES, (-2850.0, 108.0), (-2780.0, 108.0)));
    core.adopt_pending_cell_lots();
    core
}

/// U2c-1: the press's copy and a move's window follow the stroke and the zoning it touches, not
/// the background: the same counts beside 1, 4 and 16 zoned streets 3 km away, and the preview
/// is still what the release commits.
#[test]
fn the_press_copies_what_the_strokes_window_can_read_not_the_background() {
    let stroke = [(-2790.0, NORTH), (-2700.0, NORTH), (-2620.0, NORTH)];
    let (mut seen, mut fixed_entries) = (Vec::new(), Vec::new());
    for n in [1, 4, 16] {
        let mut core = background_town(n);
        assert!(core.parcels.open_blocks().len() > n, "{n}: the background is zoned");
        let (x, z) = stroke[0];
        let press = ZoningDrag::press(&mut core, DragControl::Street, HOUSES, [
            (x * 1000.0) as i64,
            (z * 1000.0) as i64,
        ])
        .expect("the press takes the run");
        let copied = press.copy.copied();
        assert!(copied.by_zonings, "{n}: bounded by the zoning, {copied:?}");
        // round U2b's fixed copy holds the background: the test tells the two apart
        let area = press.run.as_ref().and_then(|run| run.area(crate::simulation::parcels::frontage::LINE_TOLERANCE_MM));
        let fixed = RestCopy::of_fixed(&core.parcels, area.expect("the run's area"));
        fixed_entries.push(fixed.expect("a copy").copied().entries);
        let dragged = gesture(&mut core, DragControl::Street, HOUSES, &stroke);
        assert_open_preview_is_commit(&mut core, &dragged, &format!("{n}x background"));
        let window = dragged.preview.window.expect("the open land's window ran");
        seen.push((
            copied,
            window,
            dragged.preview.chunks.len(),
            dragged.preview.entries.len(),
        ));
    }
    assert_eq!(seen[0], seen[1], "1x and 4x background");
    assert_eq!(seen[0], seen[2], "1x and 16x background");
    assert!(
        fixed_entries[0] < fixed_entries[1] && fixed_entries[1] < fixed_entries[2],
        "the fixed copy grows with the background: {fixed_entries:?}"
    );
}

// Round U4b's towns on a flat world of 6,144 m (cell lines every 512 m from x = -3,072 m): a
// street of 5,800 m along z = 100 m, its north side zoned whole (over rule 7's bound, parted in
// every cell), and a street of 200 m by itself along z = `short_z` at the west end, unzoned.
// Debug builds only, as the tests that read it.
#[cfg(debug_assertions)]
fn long_street_town(short_z: f32) -> SimCore {
    let mut core = SimCore {
        treasury: CityTreasury::new(1.0e9),
        ..SimCore::new(WorldConfig::new(6144.0, 6144.0, 40.0, 10.0))
    };
    core.benchmark_mode = false;
    core.precompute_road_mesh_data();
    for x in (-2900..2900).step_by(200) {
        commit(&mut core, (x as f32, 100.0), (x as f32 + 200.0, 100.0));
    }
    commit(&mut core, (-2950.0, short_z), (-2750.0, short_z));
    assert!(zone(&mut core, HOUSES, (-2850.0, 108.0), (2850.0, 108.0)));
    core
}

/// Round U4b's counter-case (`docs/parcels.md` section 20.32, "As built: round U4b"), a defect
/// on record: the long street's south side zoned 100 m in every 300 m (each zoning under the
/// bound, in a cell that lists a parted block of the north side), and a new stretch on the
/// short street 200 m north of it. The window's fall-back scope runs on along the row to the
/// long street's east end, 5.5 km from the stroke (`blocks/tests/zoned_window.rs`,
/// `the_fall_backs_scope_runs_on_along_zonings_under_the_bound_beside_one_over_it`), past the
/// press's fixed copy (the drag's region grown by rule 7's bound and five cells: x up to about
/// 970 m), so the copy's debug assert fires on the previewed move. No fixed radius holds such
/// a window. When the scope is narrowed, this test becomes a preview that equals its commit.
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "the window read a world cell outside the copy")]
fn a_scope_that_runs_on_reads_past_the_presss_fixed_copy() {
    let mut core = long_street_town(300.0);
    for x in (-2800..2700).step_by(300) {
        assert!(zone(&mut core, HOUSES, (x as f32 + 100.0, 92.0), (x as f32, 92.0)), "{x}");
    }
    core.adopt_pending_cell_lots();
    let stroke = [(-2930.0, 308.0), (-2850.0, 308.0), (-2770.0, 308.0)];
    gesture(&mut core, DragControl::Street, HOUSES, &stroke);
}

/// Round U4b's second counter-case, a defect on record, with no row of zonings: the short
/// street 100 m north of the long one, so the stroke's region holds the long street's curb
/// edges to the cell line at x = -2,560 m and the fall-back's scope `Q` reaches x = -1,536 m;
/// and a zoning of 1,000 m (under the bound) from x = -1,040 m on a street along z = 600 m,
/// which lies round `Q` and is therefore walked to its end at x = -40 m. The window then holds
/// cells to x = 0, its ground reads the long street's lines two cells on and their curb one
/// more, to x = 1,536 m: past the press's fixed copy (x up to about 970 m, the cells to 1,024
/// m), which allows for the walk of the parts that meet the region only. The copy's debug
/// assert fires. With the walk of the parts round `Q` counted, the window lies within twice
/// the bound and four cells of the region and its reads three cells more.
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "the window read a world cell outside the copy")]
fn a_zoning_walked_from_the_fall_backs_scope_reads_past_the_presss_fixed_copy() {
    let mut core = long_street_town(200.0);
    for x in (-1100..100).step_by(200) {
        commit(&mut core, (x as f32, 600.0), (x as f32 + 200.0, 600.0));
    }
    assert!(zone(&mut core, HOUSES, (-1040.0, 608.0), (-40.0, 608.0)));
    core.adopt_pending_cell_lots();
    let stroke = [(-2930.0, 208.0), (-2850.0, 208.0), (-2770.0, 208.0)];
    gesture(&mut core, DragControl::Street, HOUSES, &stroke);
}
