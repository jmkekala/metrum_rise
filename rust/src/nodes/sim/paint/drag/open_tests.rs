// SPDX-License-Identifier: GPL-3.0-or-later

//! The zoning drag on open land (`PARCEL-39` round U2b, `docs/parcels.md` section 20.32, "As
//! built: round U2b", bar U2b-3): the preview of the last move, cut from the press's copies by
//! the window rule the commit runs, is what the release commits, bit for bit, for five drags on
//! the open town: a new stretch, one joining two zonings, an erase splitting one, one across a
//! cell line beside built land, and (round U5) one ending at a street corner. The released open
//! land holds no free parcel the preview did not show. Round U2c: the press copies what the
//! stroke's window can read, not the background. Round U4c: beside a zoning over rule 7's bound
//! the press copies the window rule's reach and follows neither the zoning's length, a row of
//! zonings beside it, nor the background.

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
// grown by four cells, x up to 0) but within the copy by the window rule's reach (ten cells
// about the region's; before round U4c the drag's region grown by rule 7's bound and five cells).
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
    let (mut seen, mut fixed_curbs) = (Vec::new(), Vec::new());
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
        // the copy by the rule's reach (round U4c: ten cells about the region) holds a pointer
        // to the curb of each background cell in its box: the test tells the two apart
        let area = press.run.as_ref().and_then(|run| run.area(crate::simulation::parcels::frontage::LINE_TOLERANCE_MM));
        let fixed = RestCopy::of_fixed(&core.parcels, area.expect("the run's area"));
        fixed_curbs.push(fixed.expect("a copy").copied().curb_cells);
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
        fixed_curbs[0] < fixed_curbs[1] && fixed_curbs[1] < fixed_curbs[2],
        "the reach's copy holds the background's curb by pointer: {fixed_curbs:?}"
    );
}

// Round U4b's and U4c's towns on a flat world of twice `half` metres (cell lines every 512 m):
// from x = `west` (172 m from the world's west edge) a street of `length` metres along z = 100
// m, its north side zoned whole when `over` (over rule 7's bound, parted in every cell), else
// on its first 300 m only (under the bound), and, when `row`, its south side zoned 100 m in
// every 300 m (each zoning under the bound, in a cell that lists a parted block of the north
// side); a street of 200 m by itself along z = `short_z` at the
// west end, unzoned; and `n` zoned streets of 200 m of background 1,900 m from the east edge,
// in an 8,192 m world more than ten cells east of the short street.
fn long_street_town(
    half: f32,
    length: i32,
    (over, row): (bool, bool),
    short_z: f32,
    n: usize,
) -> SimCore {
    let mut core = SimCore {
        treasury: CityTreasury::new(1.0e9),
        ..SimCore::new(WorldConfig::new(2.0 * half, 2.0 * half, 40.0, 10.0))
    };
    core.benchmark_mode = false;
    core.precompute_road_mesh_data();
    let west = 172.0 - half;
    for x in (0..length).step_by(200) {
        commit(&mut core, (west + x as f32, 100.0), (west + x as f32 + 200.0, 100.0));
    }
    commit(&mut core, (west - 50.0, short_z), (west + 150.0, short_z));
    for k in 0..n {
        let (x, z) = (half - 1900.0, 600.0 + 200.0 * k as f32);
        commit(&mut core, (x, z), (x + 200.0, z));
        assert!(zone(&mut core, HOUSES, (x + 20.0, z + 8.0), (x + 180.0, z + 8.0)), "{k}");
    }
    let end = if over { west + length as f32 } else { west + 400.0 };
    assert!(zone(&mut core, HOUSES, (west + 50.0, 108.0), (end - 50.0, 108.0)));
    for x in (100..length - 200).step_by(300) {
        let x = west + x as f32;
        assert!(!row || zone(&mut core, HOUSES, (x + 100.0, 92.0), (x, 92.0)), "{x}");
    }
    core.adopt_pending_cell_lots();
    core
}

// A new stretch along the short street's north side.
fn short_street_stroke(half: f32, short_z: f32) -> [(f64, f64); 3] {
    let (west, z) = (f64::from(172.0 - half), f64::from(short_z) + 8.0);
    [(west - 30.0, z), (west + 50.0, z), (west + 130.0, z)]
}

/// Round U4b's counter-case (a), mended in round U4c (`docs/parcels.md` section 20.32, "As
/// built: round U4c"): a new stretch on the short street, 200 m from a zoning over the bound
/// of 5,800 m with a row of zonings under it beside it. The fall-back's scope stays with the
/// stroke (it ran on along the row to the street's far end, past the press's copy, and the
/// copy's debug assert fired): the preview is what the release commits.
#[test]
fn the_preview_beside_a_row_of_zonings_under_the_bound_is_what_the_release_commits() {
    let mut core = long_street_town(3072.0, 5800, (true, true), 300.0, 0);
    let stroke = short_street_stroke(3072.0, 300.0);
    let dragged = gesture(&mut core, DragControl::Street, HOUSES, &stroke);
    assert_open_preview_is_commit(&mut core, &dragged, "beside the row");
}

/// Round U4b's counter-case (b), mended in round U4c: the short street 100 m north of the
/// long one, so the stroke's region holds the long street's curb edges to the cell line at
/// x = -2,560 m and the fall-back's scope `Q` reaches x = -1,536 m; and a zoning of 1,000 m
/// (under the bound) from x = -1,040 m on a street along z = 600 m, which lies round `Q` and
/// is therefore walked to its end at x = -40 m. The window holds cells to x = 0 and its ground
/// reads the long street's curb to x = 1,536 m: past round U2b's fixed copy (the cells to
/// 1,024 m; the debug assert fired), inside the copy by the rule's reach (ten cells about the
/// region's). The preview is what the release commits.
#[test]
fn the_preview_beside_a_zoning_walked_from_the_fall_backs_scope_is_what_the_release_commits() {
    let mut core = long_street_town(3072.0, 5800, (true, false), 200.0, 0);
    for x in (-1100..100).step_by(200) {
        commit(&mut core, (x as f32, 600.0), (x as f32 + 200.0, 600.0));
    }
    assert!(zone(&mut core, HOUSES, (-1040.0, 608.0), (-40.0, 608.0)));
    core.adopt_pending_cell_lots();
    let stroke = short_street_stroke(3072.0, 200.0);
    let dragged = gesture(&mut core, DragControl::Street, HOUSES, &stroke);
    assert_open_preview_is_commit(&mut core, &dragged, "beside the walked zoning");
    let window = dragged.preview.window.expect("the open land's window ran");
    assert!(window.fall_back_cells > 0 && window.window_cells > 40, "{window:?}");
}

/// Round U4c's cost bar by counts (section 20.32, "As built: round U4c"): beside a zoning
/// under the bound, beside one over it, and beside one over it with a row of zonings under the
/// bound beside it, the press's copy and the previewed move's window are the same on a long
/// street of 4 km and of 7 km and beside 1, 4 and 16 zoned streets of background. Over the
/// bound the copy holds a fixed count of cells (the region's cells and ten about them), a
/// pointer for each that has curb or rings; what it copies by value (the open entries listed
/// within four cells, the chunk lists, the built land) is the same in every town.
#[test]
fn the_press_beside_a_zoning_over_the_bound_follows_neither_its_length_nor_the_background() {
    let stroke = short_street_stroke(4096.0, 300.0);
    for (over, row) in [(false, false), (true, false), (true, true)] {
        let mut seen = Vec::new();
        for (length, n) in [(4000, 1), (7000, 1), (7000, 4), (7000, 16)] {
            let mut core = long_street_town(4096.0, length, (over, row), 300.0, n);
            let (x, z) = stroke[0];
            let at = [(x * 1000.0) as i64, (z * 1000.0) as i64];
            let press = ZoningDrag::press(&mut core, DragControl::Street, HOUSES, at)
                .expect("the press takes the run");
            let copied = press.copy.copied();
            // by the zonings under the bound, by the rule's reach over it
            assert_eq!(copied.by_zonings, !over, "{length} {n}: {copied:?}");
            assert!(copied.curb_cells + copied.ring_cells <= copied.cells, "{copied:?}");
            let dragged = gesture(&mut core, DragControl::Street, HOUSES, &stroke);
            assert_open_preview_is_commit(&mut core, &dragged, &format!("{length} m, {n}x"));
            let window = dragged.preview.window.expect("the open land's window ran");
            seen.push((
                (copied.cells, copied.entries, copied.chunk_lists),
                (copied.chunk_parcels, copied.built),
                window,
                (dragged.preview.chunks.len(), dragged.preview.entries.len()),
            ));
        }
        for other in &seen[1..] {
            assert_eq!(
                seen[0], *other,
                "over {over}, row {row}: 4 km at 1x against 7 km at 1x, 4x and 16x"
            );
        }
        if over {
            assert_eq!(seen[0].0.0, 22 * 21, "the cells of the copy: {:?}", seen[0]);
        }
    }
}
