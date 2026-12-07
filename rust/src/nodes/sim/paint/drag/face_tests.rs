// SPDX-License-Identifier: GPL-3.0-or-later

//! The zoning tool's face at the core's level (`PARCEL-09` round F4, `docs/parcels.md` sections
//! 20.6, 20.8 and 20.17) on round W2's grid town: the hover is the press (F4-1), the zoned
//! frontage's curb lines equal a derivation from nothing after a mixed sequence of steps and a
//! previewed chunk's lines are the chunk's after the release (F4-2), and the words and marks a
//! player reads.

use super::super::hover::Hover;
use super::super::run::{Run, zoned_curbs};
use super::super::words;
use super::*;
use crate::nodes::sim::render::paint_mask::rest::RestCut;
use crate::nodes::sim::render::paint_mask::{ChunkParcels, OutlineLook, parcels_in_chunk};
use crate::simulation::parcels::book::tests::{block_at as key_at, commit as road, grid_city};
use crate::simulation::parcels::frontage::match_block;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::types::Block;

fn mm(x: f64, z: f64) -> Point {
    [(x * 1000.0).round() as i64, (z * 1000.0).round() as i64]
}

const HOUSES: LineValue = LineValue::Land(LandUse::ResidentialLow);
const ROWS: LineValue = LineValue::Land(LandUse::ResidentialMedium);
const SHOPS: LineValue = LineValue::Land(LandUse::CommercialLow);
const CITY: LineValue = LineValue::Land(LandUse::CommercialMedium);
const INDUSTRY: LineValue = LineValue::Land(LandUse::IndustrialLow);
const CHUNK_MM: i64 = 512_000;

// The render chunks of the grid town's world.
const CHUNKS: [[i32; 2]; 4] = [[-1, -1], [-1, 0], [0, -1], [0, 0]];

// A chunk's curb lines grouped by block: (key, [(look, points in metres)]).
type Curbs = Vec<(u64, Vec<(u8, Vec<[f64; 2]>)>)>;

fn curbs_of(parcels: &ChunkParcels) -> Curbs {
    let mut out: Curbs = Vec::new();
    for (at, &(key, first)) in parcels.curb_blocks.iter().enumerate() {
        let end = (parcels.curb_blocks.get(at + 1))
            .map_or(parcels.curb_starts.len(), |&(_, f)| f as usize);
        let lines = (first as usize..end)
            .map(|i| (parcels.curb_looks[i].number(), parcels.curb(i).to_vec()))
            .collect();
        out.push((key, lines));
    }
    out
}

// The curb lines chunk `chunk` draws from the cache (`parcels_in_chunk`).
fn cached(core: &SimCore, chunk: [i32; 2]) -> Curbs {
    let mut parcels = ChunkParcels::default();
    parcels_in_chunk(&core.parcels, chunk, &mut parcels);
    curbs_of(&parcels)
}

// The curb lines of chunk `chunk` from nothing: every block of the store whose smallest outline
// vertex lies in it, matched to the lines afresh, each zoned piece a line in its value's look.
fn from_nothing(core: &SimCore, chunk: [i32; 2]) -> Curbs {
    let book = &core.parcels;
    let (store, world) = (book.store(), *book.world());
    let mut keys = Vec::new();
    let (lo, hi) = (
        world.cell_of([-600_000, -600_000]),
        world.cell_of([600_000, 600_000]),
    );
    let mut all = Vec::new();
    for i in lo.0..=hi.0 {
        for j in lo.1..=hi.1 {
            store.blocks_in_chunk((i, j), &mut keys);
            all.extend_from_slice(&keys);
        }
    }
    all.sort_unstable();
    all.dedup();
    let mut out: Curbs = Vec::new();
    for key in all {
        let block = store.block(key).unwrap();
        let p = block.input.outline[0];
        let owner = [
            ((p[0] + block.origin[0]).div_euclid(CHUNK_MM)) as i32,
            ((p[1] + block.origin[1]).div_euclid(CHUNK_MM)) as i32,
        ];
        if owner != chunk {
            continue;
        }
        let normal = Block::new(&block.input).unwrap();
        let zoning = match_block(block, &normal, book.lines(), &mut MatchCounters::default());
        let mut lines = Vec::new();
        zoned_curbs(block, key, &zoning, &mut lines);
        if lines.is_empty() {
            continue;
        }
        for (value, _) in &lines {
            assert_ne!(
                *value,
                LineValue::Erase,
                "erase zones nothing and draws nothing"
            );
        }
        let lines = (lines.into_iter())
            .map(|(value, points)| {
                let metres = points
                    .iter()
                    .map(|p| [p[0] as f64 / 1000.0, p[1] as f64 / 1000.0])
                    .collect();
                (OutlineLook::Curb(value).number(), metres)
            })
            .collect();
        out.push((key, lines));
    }
    out
}

// F4-2 at one state: every chunk's curb lines from the cache equal those from nothing.
fn assert_curbs(core: &mut SimCore, step: &str) -> usize {
    // a road commit's job is finished by its owner before the publication (which adopts on the
    // pool); a road undo tells the book only at the publication
    core.adopt_pending_cell_lots();
    core.finalize_network_render_products();
    core.adopt_pending_cell_lots();
    let mut drawn = 0;
    for chunk in CHUNKS {
        let (have, want) = (cached(core, chunk), from_nothing(core, chunk));
        assert_eq!(have, want, "{step}: chunk {chunk:?}'s curb lines");
        drawn += have.iter().map(|(_, l)| l.len()).sum::<usize>();
    }
    drawn
}

// A gesture as the bridge drives it, its preview's chunks' curb lines checked against the same
// chunks after the release (F4-2's last clause).
fn gesture(
    core: &mut SimCore,
    control: DragControl,
    value: LineValue,
    points: &[(f64, f64)],
) -> Committed {
    let mut drag = ZoningDrag::default();
    let press = ZoningDrag::press(core, control, value, mm(points[0].0, points[0].1))
        .expect("the press takes a run or a block");
    drag.begin(press);
    for &(x, z) in &points[1..] {
        drag.move_to(mm(x, z));
    }
    let preview: RestCut = drag.plan().expect("a plan").cut(drag.lines());
    let last = points[points.len() - 1];
    let committed = drag.commit(core, mm(last.0, last.1));
    if committed.written > 0 && !committed.click {
        core.adopt_pending_cell_lots();
        for chunk in &preview.chunks {
            assert_eq!(
                curbs_of(&chunk.parcels),
                cached(core, chunk.chunk),
                "the previewed chunk {:?}'s curb lines are the release's",
                chunk.chunk
            );
        }
    }
    committed
}

// The block (-100, -100) of the grid town spans x and z -145 to -55 between its curbs.
const SOUTH_Z: f64 = -147.0;
const EAST_X: f64 = -53.0;

/// F4-2: after each of more than 60 steps (lines of each value, rezonings, erases, keep empty,
/// Block clicks, a recolouring click, road commits and their undo, and the undo and redo of line
/// steps) every chunk's curb lines equal the matching's from nothing, each in its value's
/// look; a block zoned only with keep empty draws its line; a previewed chunk's lines are the
/// chunk's after the release.
#[test]
fn the_curb_lines_equal_a_derivation_from_nothing() {
    let mut core = grid_city();
    let mut steps = 0;
    assert_eq!(
        assert_curbs(&mut core, "bare"),
        0,
        "nothing zoned draws nothing"
    );
    let gestures: Vec<(DragControl, LineValue, Vec<(f64, f64)>)> = vec![
        (
            DragControl::Street,
            HOUSES,
            vec![(-140.0, SOUTH_Z), (-75.0, SOUTH_Z)],
        ),
        (
            DragControl::Street,
            SHOPS,
            vec![(EAST_X, -120.0), (EAST_X, -62.0)],
        ),
        (
            DragControl::Street,
            CITY,
            vec![(-43.0, -140.0), (-47.0, -60.0)],
        ),
        (
            DragControl::Street,
            INDUSTRY,
            vec![(53.0, -60.0), (53.0, -140.0)],
        ),
        // keep empty on a block with nothing else: no entry, its line all the same
        (
            DragControl::Street,
            LineValue::KeepEmpty,
            vec![(-30.0, -47.0), (30.0, -47.0)],
        ),
        (
            DragControl::Street,
            SHOPS,
            vec![(-130.0, SOUTH_Z), (-100.0, SOUTH_Z)],
        ),
        (
            DragControl::Street,
            LineValue::Erase,
            vec![(-120.0, SOUTH_Z), (-110.0, SOUTH_Z)],
        ),
        (
            DragControl::Street,
            LineValue::KeepEmpty,
            vec![(EAST_X, -110.0), (EAST_X, -100.0)],
        ),
        (DragControl::Block, ROWS, vec![(100.0, 100.0)]),
        (DragControl::Block, INDUSTRY, vec![(-100.0, 100.0)]),
        // a stretch too short for a parcel of shops, zoned with houses (it gives one)
        (
            DragControl::Street,
            HOUSES,
            vec![(60.0, 47.0), (75.0, 47.0)],
        ),
        (
            DragControl::Street,
            LineValue::Erase,
            vec![(-30.0, -47.0), (0.0, -47.0)],
        ),
        (
            DragControl::Street,
            ROWS,
            vec![(-130.0, SOUTH_Z), (-130.0, SOUTH_Z)],
        ),
        (
            DragControl::Street,
            LineValue::KeepEmpty,
            vec![(95.0, 53.0), (140.0, 53.0)],
        ),
        (
            DragControl::Street,
            CITY,
            vec![(-140.0, 153.0), (140.0, 153.0)],
        ),
        (DragControl::Block, SHOPS, vec![(0.0, 0.0)]),
        (
            DragControl::Street,
            LineValue::Erase,
            vec![(60.0, 47.0), (140.0, 47.0)],
        ),
        (
            DragControl::Street,
            INDUSTRY,
            vec![(-153.0, -140.0), (-153.0, 140.0)],
        ),
        (
            DragControl::Street,
            LineValue::KeepEmpty,
            vec![(-30.0, 53.0), (30.0, 53.0)],
        ),
        (
            DragControl::Street,
            HOUSES,
            vec![(147.0, -140.0), (147.0, -60.0)],
        ),
    ];
    let mut written = 0;
    for (n, (control, value, points)) in gestures.iter().enumerate() {
        written += usize::from(gesture(&mut core, *control, *value, points).written > 0);
        steps += 1;
        assert_curbs(&mut core, &format!("gesture {n}"));
    }
    let drawn = assert_curbs(&mut core, "all gestures");
    assert!(drawn >= 20, "every gesture's stretch draws: {drawn} lines");
    // undo every line step, one at a time, then redo ten
    assert!(written >= 18, "the gestures wrote: {written}");
    for undone in 0..written {
        assert!(core.undo_action_internal(), "undo {undone}");
        steps += 1;
        assert_curbs(&mut core, &format!("undo {undone}"));
    }
    for n in 0..10 {
        assert!(core.redo_terrain_action_internal(), "redo {n}");
        steps += 1;
        assert_curbs(&mut core, &format!("redo {n}"));
    }
    // a street through the zoned block, its undo, the street again and its undo (a road's redo is
    // the road tool's, not the shared stack's)
    for n in 0..2 {
        road(&mut core, (-100.0, -150.0), (-100.0, -50.0));
        steps += 1;
        assert_curbs(&mut core, &format!("a road through the block {n}"));
        assert!(core.undo_action_internal(), "the road's undo {n}");
        steps += 1;
        assert_curbs(&mut core, &format!("the road's undo {n}"));
    }
    // and the rest of the gestures again on top
    for (n, (control, value, points)) in gestures.iter().enumerate().skip(10) {
        gesture(&mut core, *control, *value, points);
        steps += 1;
        assert_curbs(&mut core, &format!("again {n}"));
    }
    eprintln!("F4_CURBS steps {steps}");
    assert!(steps >= 60, "{steps} steps");
}

/// F4-1: over 225 points of the grid town the run the hover draws is the run a press there
/// takes, and the Block hover's block and lines are the Block press's; a hover with no street
/// within reach draws nothing and says so.
#[test]
fn the_hover_is_the_press() {
    let mut core = grid_city();
    gesture(
        &mut core,
        DragControl::Street,
        HOUSES,
        &[(-140.0, SOUTH_Z), (-75.0, SOUTH_Z)],
    );
    gesture(
        &mut core,
        DragControl::Street,
        LineValue::KeepEmpty,
        &[(EAST_X, -110.0), (EAST_X, -100.0)],
    );
    core.adopt_pending_cell_lots();
    let (mut runs, mut blocks, mut none) = (0, 0, 0);
    for i in 0..15 {
        for j in 0..15 {
            let at = mm(-235.0 + 33.0 * f64::from(i), -235.0 + 33.0 * f64::from(j));
            let hover = Hover::at(&core.parcels, DragControl::Street, at);
            let press = ZoningDrag::press_on(&core.parcels, DragControl::Street, HOUSES, at);
            assert_eq!(
                hover.run,
                press.as_ref().and_then(|p| p.run.clone()),
                "{at:?}"
            );
            if hover.run.is_some() {
                runs += 1;
            } else {
                none += 1;
                assert!(
                    !hover.found()
                        && hover
                            .lines()
                            .iter()
                            .all(|(_, look)| *look != OutlineLook::Hover || hover.parcel.is_some())
                );
            }
            let hover = Hover::at(&core.parcels, DragControl::Block, at);
            let press = ZoningDrag::press_on(&core.parcels, DragControl::Block, HOUSES, at);
            assert_eq!(
                hover.block.as_ref().map(|(_, l)| l.clone()),
                press.as_ref().map(|p| p.block_lines.clone()),
                "{at:?}"
            );
            blocks += usize::from(hover.block.is_some());
        }
    }
    eprintln!("F4_HOVER runs {runs} none {none} blocks {blocks}");
    assert!(
        runs > 100 && none > 0 && blocks > 20,
        "{runs} {none} {blocks}"
    );
    // far from every street: nothing drawn, and the words say why
    let far = mm(-480.0, 480.0);
    let hover = Hover::at(&core.parcels, DragControl::Street, far);
    assert!(hover.run.is_none() && hover.lines().is_empty());
    assert_eq!(hover.status(&core, DragControl::Street), words::NO_STREET);
    // over a house parcel: its outline and its land use, free
    let over = Hover::at(&core.parcels, DragControl::Street, mm(-130.0, -130.0));
    let parcel = over
        .parcel
        .as_ref()
        .expect("a house parcel under the pointer");
    assert_eq!(
        (parcel.land_use, parcel.built),
        (Some(LandUse::ResidentialLow), false)
    );
    assert!(over.status(&core, DragControl::Street).ends_with("free"));
    assert_eq!(
        over.lines().len(),
        2,
        "the run's curb and the parcel's outline"
    );
}

/// The words and marks a player reads: a short stretch's length and least, its release's line; a
/// snap's mark across the curb into the land; a stretch's release names its parcels.
#[test]
fn the_tool_says_what_it_does() {
    let mut core = grid_city();
    // 20 m of shops: too short, said with its numbers
    let mut drag = ZoningDrag::default();
    drag.begin(
        ZoningDrag::press(&mut core, DragControl::Street, SHOPS, mm(-120.0, SOUTH_Z)).unwrap(),
    );
    drag.move_to(mm(-100.0, SOUTH_Z));
    let status = drag.status();
    assert!(status.ends_with("20 m of at least 23 m"), "{status}");
    let committed = drag.commit(&mut core, mm(-100.0, SOUTH_Z));
    assert_eq!(committed.reason, Some(TOO_SHORT));
    assert!(
        drag.said().0.starts_with("20 m is too short"),
        "{}",
        drag.said().0
    );
    // dragged to 1.5 m short of the curb return at x = -57: the end snaps to the run's end and is
    // marked
    drag.begin(
        ZoningDrag::press(&mut core, DragControl::Street, HOUSES, mm(-110.0, SOUTH_Z)).unwrap(),
    );
    drag.move_to(mm(-58.5, SOUTH_Z));
    let marks = drag.marks();
    assert_eq!(marks.len(), 1, "the snapped end is marked");
    let key = key_at(&core, -100.0, -100.0);
    let block = core.parcels.store().block(key).unwrap();
    let inside = marks[0][1];
    assert!(
        crate::simulation::parcels::paint::holds(
            &block.input.outline,
            [inside[0] - block.origin[0], inside[1] - block.origin[1]]
        ),
        "the mark reaches into the land: {marks:?}"
    );
    let committed = drag.commit(&mut core, mm(-58.5, SOUTH_Z));
    assert_eq!(committed.written, 1);
    let (line, parcels) = drag.said();
    assert!(
        parcels >= 2 && line.contains(&format!("{parcels} parcels")),
        "{line}"
    );
    // a press far from every street takes nothing; a click on no parcel says how to zone
    assert!(ZoningDrag::press(&mut core, DragControl::Street, HOUSES, mm(-480.0, 480.0)).is_none());
    drag.begin(ZoningDrag::press(&mut core, DragControl::Street, HOUSES, mm(0.0, -47.0)).unwrap());
    let committed = drag.commit(&mut core, mm(0.0, -47.0));
    assert!(committed.click && committed.written == 0);
    assert_eq!(drag.said().0, words::CLICK_NOTHING);
    // a Block click names its sides and parcels
    drag.begin(ZoningDrag::press(&mut core, DragControl::Block, ROWS, mm(100.0, 100.0)).unwrap());
    let sides = drag.lines().len();
    assert!(
        drag.status()
            .ends_with(&format!("{sides} sides of this block")),
        "{}",
        drag.status()
    );
    drag.commit(&mut core, mm(100.0, 100.0));
    assert!(
        drag.said().0.contains(&format!("{sides} sides zoned")),
        "{}",
        drag.said().0
    );
    let _ = Run::on_line;
}
