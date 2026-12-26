// SPDX-License-Identifier: GPL-3.0-or-later

//! The zoning tool on the curb (`PARCEL-39` round U3, `docs/parcels.md` section 20.32, "As
//! built: round U3"): on open land the run, the hover and the Block click read the store's curb
//! sides, not its blocks of large land, so nothing of them ends or changes at a world cell line;
//! a Block click on open land zones the street side under the pointer from node to node; what
//! they read follows the pointer and the side, not the background; the same gestures give the
//! same lines and book on one worker and on eight, and after a save and its load.

use super::super::hover::Hover;
use super::open_tests::background_town;
use super::tests::{Dragged, assert_preview_is_commit, gesture};
use super::*;
use crate::nodes::sim::undo::UndoOutcome;
use crate::simulation::parcels::blocks::ZonedBlocks;
use crate::simulation::parcels::book::open_tests::open_town;
use crate::simulation::parcels::book::{FreeBlock, ParcelBook, SavedBuilt};
use crate::simulation::parcels::frontage::FrontageLine;
use crate::simulation::parcels::land_use::LandUse;

const HOUSES: LineValue = LineValue::Land(LandUse::ResidentialLow);
const SHOPS: LineValue = LineValue::Land(LandUse::CommercialLow);

// The open town's main street runs along z = 100 m from x = -800 to 800 m, a side street north
// from x = 100 m; world cell lines at x = -512, 0 and 512 m. Places 8 m north and south of the
// main street's centre.
const NORTH: f64 = 108.0;
const SOUTH: f64 = 92.0;

fn mm(x: f64, z: f64) -> Point {
    [(x * 1000.0).round() as i64, (z * 1000.0).round() as i64]
}

// The least and greatest x of the drawn lines, metres.
fn x_range(lines: &[(LineValue, Vec<Point>)]) -> (f64, f64) {
    let xs = lines.iter().flat_map(|(_, l)| l.iter().map(|p| p[0]));
    let (lo, hi) = xs.fold((i64::MAX, i64::MIN), |(lo, hi), x| (lo.min(x), hi.max(x)));
    (lo as f64 / 1000.0, hi as f64 / 1000.0)
}

/// U3-1, the drag and the hover: a drag along the north side of the main street across the cell
/// line x = 0 is one run, previewed as committed, one line; the hover moved along that street
/// across the line shows the same run at every point, the press's.
#[test]
fn a_drag_and_a_hover_across_a_cell_line_do_not_change_at_the_line() {
    let mut core = open_town();
    let book = &core.parcels;
    let first = Hover::at(book, DragControl::Street, HOUSES, mm(-60.0, NORTH)).run;
    let first = first.expect("the hover finds the north side");
    // the street sides between road ends, round both road ends to the side street's junction
    assert_eq!(first.pieces.len(), 3, "{:?}", first.pieces);
    assert!(
        first.pieces.iter().all(|p| p.block.is_none()),
        "the curb, no block"
    );
    for x in [-40.0, -20.0, -1.0, 0.0, 1.0, 20.0, 40.0] {
        let hover = Hover::at(book, DragControl::Street, HOUSES, mm(x, NORTH));
        assert_eq!(hover.run.as_ref(), Some(&first), "the hover at x = {x}");
        let press = ZoningDrag::press_on(book, DragControl::Street, HOUSES, mm(x, NORTH));
        assert_eq!(
            press.and_then(|p| p.run).as_ref(),
            Some(&first),
            "the press at x = {x}"
        );
    }
    // the run reaches round both road ends of the main street
    let (lo, hi) = first
        .edges
        .iter()
        .flat_map(|e| [e.a[0], e.b[0]])
        .fold((i64::MAX, i64::MIN), |(lo, hi), x| (lo.min(x), hi.max(x)));
    assert!(lo < -790_000 && hi > 790_000, "{lo} {hi}");

    let dragged = gesture(
        &mut core,
        DragControl::Street,
        HOUSES,
        &[(-60.0, NORTH), (-10.0, NORTH), (10.0, NORTH), (60.0, NORTH)],
    );
    assert_eq!(dragged.committed.written, 1, "{:?}", dragged.committed);
    assert_eq!(dragged.lines.len(), 1, "one line");
    let (lo, hi) = x_range(&dragged.lines);
    assert!(lo < -59.0 && hi > 59.0, "the line crosses x = 0: {lo} {hi}");
    assert_preview_is_commit(&mut core, &dragged, "a drag across x = 0");
    assert_eq!(stray_free_parcels(&core.parcels), 0);
}

// The book's lines (an undo gives the lines back, not the next line id).
fn lines_of(core: &SimCore) -> Vec<FrontageLine> {
    core.parcels.lines().iter().cloned().collect()
}

// The Block control's hover at `at`, its press's lines and the gesture released there.
fn block_click(core: &mut SimCore, value: LineValue, at: (f64, f64)) -> (Hover, Dragged) {
    core.adopt_book_and_seal_take();
    let hover = Hover::at(&core.parcels, DragControl::Block, value, mm(at.0, at.1));
    let dragged = gesture(core, DragControl::Block, value, &[at]);
    (hover, dragged)
}

/// U3-1, decision 6: a Block click on the unzoned north side of the main street (open land)
/// zones that street side from the west road end to the junction at x = 100 m, across the cell
/// lines x = -512 and 0 m: the hover's lines are the click's, the preview the commit, one undo
/// step. A second click there writes nothing (zoned); erase clears the side; a click on the
/// south side zones it alone, between its two road ends.
#[test]
fn a_block_click_on_open_land_zones_the_street_side_node_to_node() {
    let mut core = open_town();
    let before = lines_of(&core);
    let (hover, clicked) = block_click(&mut core, HOUSES, (-300.0, NORTH + 20.0));
    let hover_lines = hover.block.clone().expect("the hover takes the side");
    let lines: Vec<Vec<Point>> = clicked.lines.iter().map(|(_, l)| l.clone()).collect();
    assert_eq!(hover_lines, lines, "the hover shows what the click writes");
    assert_eq!(lines.len(), 1, "one stretch");
    let (lo, hi) = x_range(&clicked.lines);
    assert!(
        lo < -790.0 && (85.0..100.0).contains(&hi),
        "node to node: {lo} {hi}"
    );
    assert!(
        lines[0].iter().all(|p| p[1] > 100_000),
        "the north side alone"
    );
    assert_eq!(clicked.committed.written, 1, "{:?}", clicked.committed);
    assert_preview_is_commit(&mut core, &clicked, "the Block click on open land");
    assert_eq!(stray_free_parcels(&core.parcels), 0);
    let after = lines_of(&core);

    // zoned now: a second click writes nothing, and its hover says so
    let (hover, again) = block_click(&mut core, SHOPS, (-300.0, NORTH + 20.0));
    assert!(hover.refusal.is_some() && hover.block == Some(Vec::new()));
    assert_eq!(again.committed.written, 0);
    assert_eq!(lines_of(&core), after);

    // one undo step (the refused click put none on the stack), and redo
    assert_eq!(core.undo_with_outcome(), UndoOutcome::Done);
    assert_eq!(lines_of(&core), before);
    assert_eq!(core.redo_with_outcome(), UndoOutcome::Done);
    assert_eq!(lines_of(&core), after);

    // erase clears the side
    let (_, erased) = block_click(&mut core, LineValue::Erase, (-300.0, NORTH + 20.0));
    assert_eq!(erased.committed.written, 1);
    assert_preview_is_commit(&mut core, &erased, "the Block erase on open land");
    assert!(
        core.parcels.open_blocks().zoned().blocks.is_empty(),
        "nothing zoned"
    );

    // the south side: from road end to road end, three cell lines, over rule 7's bound
    let (_, south) = block_click(&mut core, SHOPS, (300.0, SOUTH - 20.0));
    let (lo, hi) = x_range(&south.lines);
    assert!(lo < -790.0 && hi > 790.0, "road end to road end: {lo} {hi}");
    assert!(
        south
            .lines
            .iter()
            .flat_map(|(_, l)| l)
            .all(|p| p[1] < 100_000)
    );
    assert_preview_is_commit(&mut core, &south, "the south side");
}

/// U3-5: what the press, a hover move and a drag move read of open land's curb follows the
/// pointer and the side it takes, not the background: the street edges round the pointer, the
/// side's edges and the cells read are the same beside 1, 4 and 16 zoned streets 3 km away.
#[test]
fn the_curb_read_follows_the_pointer_and_the_side_not_the_background() {
    let at = mm(-2790.0, NORTH);
    let mut seen = Vec::new();
    for n in [1, 4, 16] {
        let core = background_town(n);
        let store = core.parcels.store();
        let mut buffer = Vec::new();
        let r = super::super::run::PICK_REACH_MM;
        let cells =
            store.open_streets_in([at[0] - r, at[1] - r, at[0] + r, at[1] + r], &mut buffer);
        let near = buffer.len();
        let (street, _) = store
            .open_street_near(at, r, &mut buffer)
            .expect("a street edge");
        let side = store.open_side(street).expect("its side");
        let hover = Hover::at(&core.parcels, DragControl::Street, HOUSES, at);
        let run = hover.run.expect("the hover's run");
        let drag_move = run.place_of(mm(-2700.0, NORTH));
        seen.push((
            cells,
            near,
            side.cells_read,
            side.edges.len(),
            run.length,
            drag_move,
        ));
    }
    eprintln!("U3_CURB_READS (cells, edges near, side cells, side edges, run, move) {seen:?}");
    assert!(seen[0].0 <= 4 && seen[0].2 > 0, "{seen:?}");
    assert_eq!(seen[0], seen[1], "1x and 4x background");
    assert_eq!(seen[0], seen[2], "1x and 16x background");
}

// The book as a save keeps it and loads it again: the lines, the built parcels and their
// release counts, cut on load.
pub(super) fn loaded(core: &SimCore) -> (ZonedBlocks, std::collections::BTreeMap<u64, FreeBlock>) {
    let book = &core.parcels;
    let built = (book.built().iter())
        .map(|(id, record)| SavedBuilt {
            id,
            record: record.clone(),
            site: book.built().site(id).cloned(),
        })
        .collect();
    let releases = book.built().release_counts().collect();
    let mut again = ParcelBook::from_roads(
        *book.world(),
        &core.region_graph,
        &core.transit_network.roadbed,
    );
    let left_out = again.restore_saved(
        book.lines().clone(),
        built,
        book.built().next_id(),
        releases,
        &|_| None,
    );
    assert!(left_out.is_empty());
    again.cut_loaded();
    (again.open_blocks().zoned(), entries(&again))
}

// The book's entries, closed and open, by key.
pub(super) fn entries(book: &ParcelBook) -> std::collections::BTreeMap<u64, FreeBlock> {
    book.painted_blocks()
        .map(|(key, entry)| (key, entry.clone()))
        .collect()
}

/// U3-4, determinism: the same gestures (a drag across a cell line, a Block click on open land,
/// an erase drag) on one worker and on eight give the same lines and the same book bit for bit,
/// and the book saved and loaded is the book.
#[test]
fn the_tools_gestures_on_open_land_give_one_book_on_any_workers_and_after_a_load() {
    let play = || {
        let mut core = open_town();
        gesture(
            &mut core,
            DragControl::Street,
            HOUSES,
            &[(-60.0, NORTH), (60.0, NORTH)],
        );
        block_click(&mut core, SHOPS, (-300.0, NORTH + 20.0));
        gesture(
            &mut core,
            DragControl::Street,
            LineValue::Erase,
            &[(-20.0, NORTH), (20.0, NORTH)],
        );
        core.adopt_book_and_seal_take();
        let lines: Vec<_> = core.parcels.lines().iter().cloned().collect();
        let book = (core.parcels.open_blocks().zoned(), entries(&core.parcels));
        let again = loaded(&core);
        (lines, book, again)
    };
    let on = |workers: usize| {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(workers)
            .build()
            .expect("a worker pool");
        pool.install(play)
    };
    let (one, eight) = (on(1), on(8));
    assert!(!one.0.is_empty() && !one.1.0.blocks.is_empty());
    assert!(one.0 == eight.0, "the same lines on one worker and eight");
    assert!(one.1 == eight.1, "the same book on one worker and eight");
    assert!(one.1 == one.2, "saved and loaded");
}

/// PT-B1 test 1 (`PARCEL-72`, defect D2): on a street standing alone `OpenSide::piece_of(k)` is the
/// street side holding edge `k`, road end to road end and in that order, whichever edge `k` of the
/// side it is (the walk's seed, where the ring begins, parts nothing), and no piece is a ring.
#[test]
fn a_piece_of_a_lone_streets_ring_is_the_side_from_any_edge() {
    use super::road_end_tests::{Lone, side_at};
    let mut rings = 0;
    for street in Lone::ALL {
        let core = street.world();
        for off in [6.0, -6.0] {
            // the side found from each of its edges is the ring read from that edge
            let (first, _) = side_at(&core, street.pointer(street.len() / 2.0, off));
            for edge in &first.edges {
                let at = [(edge[0][0] + edge[1][0]) / 2, (edge[0][1] + edge[1][1]) / 2];
                let (side, _) = side_at(&core, at);
                rings += usize::from(side.ring);
                let whole = side.clone().canonical();
                let ranges = whole.pieces();
                for k in 0..side.edges.len() {
                    let at = whole.edges.iter().position(|e| *e == side.edges[k]).expect("edge");
                    let range = ranges.iter().find(|r| r.contains(&at)).expect("a piece").clone();
                    let piece = side.piece_of(k);
                    assert_eq!(piece.edges, whole.edges[range], "the piece from edge {k}");
                    assert!(!piece.ring && piece.breaks.is_empty(), "no piece is a ring");
                }
            }
        }
    }
    assert!(rings > 0, "the bent streets' sides are rings");
}
