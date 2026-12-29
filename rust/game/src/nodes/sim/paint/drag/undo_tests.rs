// SPDX-License-Identifier: GPL-3.0-or-later

//! The zoning tool's steps on the game's shared undo stack among road edits and built parcels
//! (`PARCEL-09` round F5, `docs/parcels.md` 20.18): the trap round F4's play-through met (undoing
//! past the zoning steps into a road edit leaves every later redo failing) and the matrix of
//! every gesture before and after a road commit, a road removal and a building placed, undone
//! and redone.
//!
//! **The trap's cause** (the shared stack's rule, `nodes/sim/undo.rs`, `undo_with_outcome`): the
//! redo history holds only terrain strokes and line steps; the undo of any other edit (a road
//! commit, a road removal) clears it, since that edit has no redo and a redo history must replay
//! in order. A line step's record and its order with road edits are not at fault: every undo and
//! redo of a line step restores the lines, the cache and the raster exactly.

use super::*;
use crate::nodes::sim::undo::UndoOutcome;
use crate::simulation::parcels::book::BuiltRecord;
use crate::nodes::sim::city_tests::parcel_book::fixtures::{
    block_at, check, commit as road, edge_between, grid_city,
};
use crate::simulation::parcels::frontage::FrontageLine;
use crate::simulation::parcels::land_use::LandUse;

fn mm(x: f64, z: f64) -> Point {
    [(x * 1000.0).round() as i64, (z * 1000.0).round() as i64]
}

const HOUSES: LineValue = LineValue::Land(LandUse::ResidentialLow);
const ROWS: LineValue = LineValue::Land(LandUse::ResidentialMedium);
const SHOPS: LineValue = LineValue::Land(LandUse::CommercialLow);

// A gesture as the bridge drives it, without its preview: the press at the first point, a move
// to each point after it, the release at the last. The lines it wrote.
fn gesture(
    core: &mut SimCore,
    control: DragControl,
    value: LineValue,
    points: &[(f64, f64)],
) -> usize {
    let mut drag = ZoningDrag::default();
    let press = ZoningDrag::press(core, control, value, mm(points[0].0, points[0].1))
        .expect("the press takes a run or a block");
    drag.begin(press);
    for &(x, z) in &points[1..] {
        drag.move_to(mm(x, z));
    }
    let last = points[points.len() - 1];
    drag.commit(core, mm(last.0, last.1)).written
}

// What an undo and a redo must give back: the lines (ids, values, points; not the counter, which
// never goes back), the raster's hash and every zoned block's entry. Adopted and published first:
// a road edit's undo tells the book at the next publication (20.15's trap).
type State = (
    Vec<FrontageLine>,
    u64,
    Vec<(u64, crate::simulation::parcels::book::FreeBlock)>,
);

fn state(core: &mut SimCore) -> State {
    // a commit's job adopted outside the pools first, as the frame adopts it
    core.adopt_book_and_seal_take();
    let _ = core.finalize_network_render_products();
    core.adopt_book_and_seal_take();
    let free = (core.parcels.painted_blocks())
        .map(|(k, e)| (k, e.clone()))
        .collect();
    (
        core.parcels.lines().iter().cloned().collect(),
        core.parcels.raster().hash(),
        free,
    )
}

// The parcel of the zoned block holding `(x, z)` in the middle of its free parcels: a point
// inside it, in metres (the vertex mean; the grid's parcels are convex).
fn middle_parcel(core: &mut SimCore, x: f32, z: f32) -> (f64, f64) {
    core.adopt_book_and_seal_take();
    let entry = core.parcels.free_block(block_at(core, x, z)).unwrap();
    let parcels = entry.free_parcels();
    let polygon = &parcels[parcels.len() / 2].polygon;
    let n = polygon.len() as i64;
    let s = (polygon.iter()).fold([0, 0], |s, p| [s[0] + p[0], s[1] + p[1]]);
    let at = [s[0] / n + entry.origin[0], s[1] / n + entry.origin[1]];
    (at[0] as f64 / 1000.0, at[1] as f64 / 1000.0)
}

// The five gestures on the grid block centred at `a` (its south curb 45 m south of the centre,
// its east curb 45 m east) and a Block click on the block centred at `b`, each one undo step: a
// stretch of houses, the Block step with shops, a recolouring click to residential medium, an
// erase of part of the stretch, a keep empty on the east side. Their names.
fn five(core: &mut SimCore, a: (f64, f64), b: (f64, f64)) -> Vec<&'static str> {
    let south = a.1 - 47.0;
    let east = a.0 + 47.0;
    let line = gesture(
        core,
        DragControl::Street,
        HOUSES,
        &[(a.0 - 42.0, south), (a.0 + 42.0, south)],
    );
    assert_eq!(line, 1, "the stretch at {a:?}");
    assert!(
        gesture(core, DragControl::Block, SHOPS, &[b]) >= 1,
        "the Block step at {b:?}"
    );
    let at = middle_parcel(core, a.0 as f32, a.1 as f32);
    assert!(
        gesture(core, DragControl::Street, ROWS, &[at, (at.0 + 0.5, at.1)]) >= 1,
        "the click"
    );
    let erase = [(a.0 - 42.0, south), (a.0 - 20.0, south)];
    assert_eq!(
        gesture(core, DragControl::Street, LineValue::Erase, &erase),
        1,
        "the erase"
    );
    let kept = [(east, a.1 - 30.0), (east, a.1 + 30.0)];
    assert_eq!(
        gesture(core, DragControl::Street, LineValue::KeepEmpty, &kept),
        1,
        "keep empty"
    );
    vec![
        "a stretch",
        "a Block step",
        "a recolouring click",
        "an erase",
        "a keep empty",
    ]
}

/// Round F4's trap: on the grid town (its streets committed through the game's road tool, each
/// one undo step), three zoning steps, then four undos: the fourth takes the town's last road
/// commit, and every redo after it does nothing, since the shared stack's undo of a road edit
/// ends the redo history (the module's documentation). The book stays exact at every step; the
/// zoning steps' own undo and redo, short of the road, restore them.
#[test]
fn undoing_past_the_zoning_into_a_road_edit_ends_the_redo_history() {
    let mut core = grid_city();
    let mut states = vec![state(&mut core)];
    for (value, z) in [(HOUSES, -147.0), (SHOPS, -53.0), (ROWS, 47.0)] {
        assert_eq!(
            gesture(
                &mut core,
                DragControl::Street,
                value,
                &[(-140.0, z), (-60.0, z)]
            ),
            1
        );
        states.push(state(&mut core));
    }
    // short of the road: undo and redo the three steps exactly
    for at in (0..3).rev() {
        assert_eq!(core.undo_with_outcome(), UndoOutcome::Done);
        assert!(state(&mut core) == states[at], "undo to state {at}");
    }
    for (at, expected) in states.iter().enumerate().skip(1) {
        assert_eq!(core.redo_with_outcome(), UndoOutcome::Done);
        assert!(state(&mut core) == *expected, "redo to state {at}");
    }
    // past the zoning: the fourth undo takes the town's last road commit
    for at in (0..3).rev() {
        assert_eq!(core.undo_with_outcome(), UndoOutcome::Done);
        assert!(state(&mut core) == states[at]);
    }
    let live = |core: &SimCore| {
        let graph = &core.region_graph;
        (0..graph.edge_count())
            .filter(|&e| !graph.edge(e).deleted)
            .count()
    };
    let roads = live(&core);
    assert_eq!(
        core.undo_with_outcome(),
        UndoOutcome::Done,
        "the road's undo"
    );
    assert!(live(&core) < roads, "a road went");
    assert_eq!(
        state(&mut core).0,
        states[0].0,
        "a road's undo writes no line"
    );
    check(&mut core, "the road undone");
    let after = state(&mut core);
    for _ in 0..4 {
        assert_eq!(
            core.redo_with_outcome(),
            UndoOutcome::RedoEnded,
            "the redo history ended, and the redo says so (`UI-18`)"
        );
        assert!(
            state(&mut core) == after,
            "a redo that does nothing changes nothing"
        );
    }
    // the player's line for it, and its end: a new edit starts a history with nothing to redo,
    // and a redo there is silent again
    assert_eq!(
        UndoOutcome::RedoEnded.refusal_text(true).as_deref(),
        Some(crate::nodes::sim::undo::REDO_ENDED)
    );
    assert_eq!(UndoOutcome::Nothing.refusal_text(true), None);
    assert_eq!(
        gesture(
            &mut core,
            DragControl::Street,
            HOUSES,
            &[(-140.0, -147.0), (-60.0, -147.0)]
        ),
        1
    );
    assert_eq!(core.redo_with_outcome(), UndoOutcome::Nothing, "a new edit");
    // an undo that can be redone keeps the history, and after its redo nothing is left, silently
    assert_eq!(core.undo_with_outcome(), UndoOutcome::Done);
    assert_eq!(core.redo_with_outcome(), UndoOutcome::Done);
    assert_eq!(core.redo_with_outcome(), UndoOutcome::Nothing);
}

// A step of the matrix: its name, the state before it and after it, and whether it is a zoning
// step (one with a redo).
type Step = (String, State, State, bool);

// Records a step and checks the book against cuts from nothing after it (published first: a
// road removal tells the book at the next publication, as its undo does).
fn record(core: &mut SimCore, steps: &mut Vec<Step>, name: String, before: State, zoning: bool) {
    let after = state(core);
    check(core, &name);
    steps.push((name, before, after, zoning));
}

/// Bar F5-3's matrix: the five gestures (a stretch, a Block step, a recolouring click, an erase,
/// a keep empty) on two blocks, then a road commit through a zoned block, the five again, a grid
/// street's removal (two zoned blocks joined), the five again, a building's parcel added on a
/// zoned block (as a placement records it), the five again. Then every step undone from the top:
/// after each undo the lines (ids, values, points) equal the step's before, and the cache and the raster equal
/// cuts and a raster from nothing; each zoning step undone is redone (its after) and undone
/// again; the last five are undone and redone together. Above the building (it is no undo step:
/// growth and the tools place buildings outside the stack) the whole state (lines, raster, every
/// entry) equals the recorded one both ways. A road edit's undo leaves nothing to redo.
#[test]
fn every_gesture_undoes_and_redoes_among_road_edits_and_buildings() {
    let mut core = grid_city();
    let mut steps: Vec<Step> = Vec::new();
    let rounds = [
        ((-100.0, -100.0), (100.0, -100.0)),
        ((-100.0, 0.0), (100.0, 0.0)),
        ((-100.0, 100.0), (0.0, 100.0)),
        ((0.0, -100.0), (100.0, 100.0)),
    ];
    // the building's place: the index of the first step after it
    let mut built_from = 0;
    for (r, &(a, b)) in rounds.iter().enumerate() {
        let mut before = state(&mut core);
        let names = five(&mut core, a, b);
        // `five` made its five steps; record each by undoing back and redoing forward
        let mut afters = Vec::new();
        for _ in 0..5 {
            afters.push(state(&mut core));
            assert_eq!(core.undo_with_outcome(), UndoOutcome::Done);
        }
        assert!(state(&mut core) == before, "round {r}: five undone");
        for (k, name) in names.iter().enumerate() {
            assert_eq!(core.redo_with_outcome(), UndoOutcome::Done);
            let after = afters[4 - k].clone();
            assert!(state(&mut core) == after, "round {r}: {name} redone");
            record(
                &mut core,
                &mut steps,
                format!("round {r}: {name}"),
                before,
                true,
            );
            before = after;
        }
        match r {
            // a street through the first round's zoned block, north to south
            0 => {
                road(&mut core, (-100.0, -150.0), (-100.0, -50.0));
                record(
                    &mut core,
                    &mut steps,
                    "a road through a zoned block".into(),
                    before,
                    false,
                );
            }
            // the grid street between the second round's blocks removed: (0, 0) and (100, 0) join
            1 => {
                let edge = edge_between(&core, (50.0, -50.0), (50.0, 50.0));
                assert!(core.bulldoze_road_edge_for_test(edge));
                record(
                    &mut core,
                    &mut steps,
                    "a grid street removed".into(),
                    before,
                    false,
                );
            }
            // a building's parcel on the third round's zoned block: its first zoned free parcel
            2 => {
                core.adopt_book_and_seal_take();
                let key = block_at(&core, -100.0, 100.0);
                let book = &mut core.parcels;
                let entry = book.free_block(key).unwrap();
                let i = (0..entry.cut.free as usize)
                    .find(|&i| entry.cut.land_use[i].is_some())
                    .expect("a zoned free parcel");
                let land_use = entry.cut.land_use[i].unwrap();
                let polygon = book.to_world(key, &entry.cut.parcels[i].polygon).unwrap();
                let build_generation = book.built().releases(key);
                book.add_built(BuiltRecord {
                    polygon,
                    land_use,
                    build_generation,
                });
                check(&mut core, "a building's parcel added");
                built_from = steps.len();
            }
            _ => {}
        }
    }
    let top = state(&mut core);
    // the last five undone together and redone together
    for (k, (name, before, _, _)) in steps.iter().enumerate().rev().take(5) {
        assert_eq!(core.undo_with_outcome(), UndoOutcome::Done, "{name}");
        assert!(state(&mut core) == *before, "{name} undone (step {k})");
    }
    for (name, _, after, _) in &steps[steps.len() - 5..] {
        assert_eq!(core.redo_with_outcome(), UndoOutcome::Done, "{name}");
        assert!(state(&mut core) == *after, "{name} redone");
        check(&mut core, name);
    }
    assert!(state(&mut core) == top);
    // every step undone from the top, each zoning step redone and undone again at its place
    for (k, (name, before, after, zoning)) in steps.iter().enumerate().rev() {
        let whole = k >= built_from;
        let same = |core: &mut SimCore, expected: &State| {
            let now = state(core);
            if whole {
                now == *expected
            } else {
                now.0 == expected.0
            }
        };
        assert_eq!(core.undo_with_outcome(), UndoOutcome::Done, "{name}");
        assert!(same(&mut core, before), "{name} undone");
        check(&mut core, &format!("{name} undone"));
        if *zoning {
            assert_eq!(core.redo_with_outcome(), UndoOutcome::Done, "{name}");
            assert!(same(&mut core, after), "{name} redone");
            check(&mut core, &format!("{name} redone"));
            assert_eq!(core.undo_with_outcome(), UndoOutcome::Done, "{name}");
            assert!(same(&mut core, before), "{name} undone again");
        } else {
            let now = state(&mut core);
            assert_eq!(
                core.redo_with_outcome(),
                UndoOutcome::RedoEnded,
                "{name}: no redo, said to the player"
            );
            assert!(state(&mut core) == now);
        }
    }
    assert_eq!(core.parcels.lines().len(), 0, "every line taken back");
}
