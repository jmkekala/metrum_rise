// SPDX-License-Identifier: GPL-3.0-or-later

//! The zoning tool's face at the core's level (`PARCEL-09` round F4, `docs/parcels.md` sections
//! 20.6, 20.8 and 20.17) on round W2's grid town: the hover is the press (F4-1), the zoned
//! frontage's curb lines equal a derivation from nothing after a mixed sequence of steps and a
//! previewed chunk's lines are the chunk's after the release (F4-2), and the words and marks a
//! player reads.

use super::super::hover::Hover;
use super::super::run::{Run, open_curbs, zoned_curbs};
use super::super::words;
use super::*;
use crate::nodes::sim::render::paint_mask::rest::RestCut;
use crate::nodes::sim::render::paint_mask::{ChunkParcels, OutlineLook, parcels_in_chunk};
use crate::simulation::parcels::book::block_lines;
use crate::nodes::sim::city_tests::parcel_book::fixtures::{
    block_at as key_at, commit as road, grid_city,
};
use crate::nodes::sim::render::paint_mask::open_side_key;
use crate::simulation::parcels::frontage::{MatchCounters, match_block, match_run};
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

// Curb lines with their values, world millimetres.
type ValuedLines = Vec<(LineValue, Vec<Point>)>;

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
    cached_in(&core.parcels, chunk)
}

fn cached_in(book: &ParcelBook, chunk: [i32; 2]) -> Curbs {
    let mut parcels = ChunkParcels::default();
    parcels_in_chunk(book, chunk, &mut parcels);
    curbs_of(&parcels)
}

// The curb lines of chunk `chunk` from nothing: every block that can hold parcels whose smallest
// outline vertex lies in it (the store's closed blocks, and the zoned blocks of open land made
// from nothing on the book's lines and built land, round U2b), matched to the lines afresh, each
// zoned piece a line in its value's look; and the keep-empty pieces of every street side of open
// land in the town, matched afresh, each drawn by the chunk of its start (round U4), which hold
// the curb no zoned block holds.
fn from_nothing(core: &SimCore, chunk: [i32; 2]) -> Curbs {
    from_nothing_in(&core.parcels, chunk)
}

// `from_nothing` on a book.
fn from_nothing_in(book: &ParcelBook, chunk: [i32; 2]) -> Curbs {
    let store = book.store();
    let land: Vec<Vec<Point>> = (book.built().iter().map(|(_, r)| r.polygon.clone()))
        .chain(book.built().taken_iter().flat_map(|(_, l)| l.iter().cloned()))
        .collect();
    let open = store.zoned_blocks(book.lines(), &land).blocks;
    let mut blocks: Vec<&crate::simulation::parcels::blocks::RoadBlock> = Vec::new();
    let stored = store.road_blocks().blocks;
    blocks.extend(stored.iter());
    blocks.extend(open.iter());
    let mut out: Curbs = Vec::new();
    for block in blocks {
        let key = block.input.key;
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
        push_lines(&mut out, key, lines);
    }
    for (key, lines) in open_kept_from_nothing(book, chunk) {
        push_lines(&mut out, key, lines);
    }
    out.sort_by_key(|(key, _)| *key);
    out
}

// The keep-empty curb lines of every street side of open land in the grid town's world whose
// start lies in `chunk`, by the side's key: every side of the curb, matched afresh.
fn open_kept_from_nothing(book: &ParcelBook, chunk: [i32; 2]) -> Vec<(u64, ValuedLines)> {
    let mut out = Vec::new();
    for edges in book.store().open_pieces_in([-600_000, -600_000, 600_000, 600_000]) {
        let zoning = match_run(&edges, book.lines(), &mut MatchCounters::default());
        let mut lines = Vec::new();
        open_curbs(&edges, &zoning, |v| v == LineValue::KeepEmpty, &mut lines);
        lines.retain(|(_, points)| {
            let p = points[0];
            [p[0].div_euclid(CHUNK_MM) as i32, p[1].div_euclid(CHUNK_MM) as i32] == chunk
        });
        if !lines.is_empty() {
            out.push((open_side_key(&edges), lines));
        }
    }
    out
}

// A block's or side's curb lines in metres and looks, appended when there are any.
fn push_lines(out: &mut Curbs, key: u64, lines: ValuedLines) {
    if lines.is_empty() {
        return;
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

// F4-2 at one state: every chunk's curb lines from the cache equal those from nothing.
fn assert_curbs(core: &mut SimCore, step: &str) -> usize {
    // a road commit's job is finished by its owner before the publication (which adopts on the
    // pool); a road undo tells the book only at the publication
    core.adopt_book_and_seal_take();
    core.finalize_network_render_products();
    core.adopt_book_and_seal_take();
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
        core.adopt_book_and_seal_take();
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

// A gesture of the mixed sequence: its control, value and pointer points (metres).
type Planned = (DragControl, LineValue, Vec<(f64, f64)>);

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
    let gestures: Vec<Planned> = vec![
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
        // round U4: open land kept empty along the east street's outer side, through the
        // chunks' line at z = 0, then parted by an erase and by houses
        (
            DragControl::Street,
            LineValue::KeepEmpty,
            vec![(153.0, -120.0), (153.0, 120.0)],
        ),
        (
            DragControl::Street,
            LineValue::Erase,
            vec![(153.0, -60.0), (153.0, -40.0)],
        ),
        (
            DragControl::Street,
            HOUSES,
            vec![(153.0, 60.0), (153.0, 100.0)],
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
    core.adopt_book_and_seal_take();
    let (mut runs, mut blocks, mut none) = (0, 0, 0);
    for i in 0..15 {
        for j in 0..15 {
            let at = mm(-235.0 + 33.0 * f64::from(i), -235.0 + 33.0 * f64::from(j));
            let hover = Hover::at(&core.parcels, DragControl::Street, HOUSES, at);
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
            let hover = Hover::at(&core.parcels, DragControl::Block, HOUSES, at);
            let press = ZoningDrag::press_on(&core.parcels, DragControl::Block, HOUSES, at);
            assert_eq!(
                hover.block.clone(),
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
    let hover = Hover::at(&core.parcels, DragControl::Street, HOUSES, far);
    assert!(hover.run.is_none() && hover.lines().is_empty());
    assert_eq!(hover.status(&core, DragControl::Street), words::NO_STREET);
    // over a house parcel: its outline and its land use, free
    let over = Hover::at(&core.parcels, DragControl::Street, HOUSES, mm(-130.0, -130.0));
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
    // a Block click on a block with nothing zoned says the whole block and its parcels (round
    // F7: a part is said in metres, `fill_tests.rs`)
    drag.begin(ZoningDrag::press(&mut core, DragControl::Block, ROWS, mm(100.0, 100.0)).unwrap());
    assert!(
        drag.status().contains(": the whole block, "),
        "{}",
        drag.status()
    );
    drag.commit(&mut core, mm(100.0, 100.0));
    assert!(
        drag.said().0.contains(": the whole block zoned, "),
        "{}",
        drag.said().0
    );
    let _ = Run::on_line;
}

fn median(values: &mut [f64]) -> (f64, f64) {
    values.sort_by(f64::total_cmp);
    (values[values.len() / 2], values[values.len() - 1])
}

/// Bar F4-3's record (release, the benchmark city's roads from `PARCEL_CITY_ROADS`, as round F3's
/// record reads them), on the city bare and zoned whole with houses: the hover's question (what a
/// try-lock holds the core for: the pick and the parcel's lookup) at 21 sampled presses and 20
/// points along each run; how many distinct hover answers a pointer moving along one run on the
/// street gives; the plan of every drawing chunk (the core's part of laying a chunk's outlines and
/// curb lines); the release's step with the count of the parcels it gave; and the chunks whose
/// revision a line step moves against the chunks that own its changed blocks.
#[test]
#[ignore = "release F4 record on the benchmark city: PARCEL_CITY_ROADS names the file of its roads"]
fn face_record_on_the_benchmark_city() {
    use crate::nodes::sim::render::paint_mask::{OutlinePlan, parcels_revision};
    use crate::simulation::network::roadbed::RoadbedSystem;
    use crate::simulation::parcels::blocks::RoadBlock;
    use crate::simulation::parcels::blocks::bench::{CityRoads, lay_out};
    use crate::simulation::parcels::book::fixtures::inside_point;
    use std::time::Instant;
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
    let path = std::env::var("PARCEL_CITY_ROADS").expect("PARCEL_CITY_ROADS");
    let city = CityRoads::read(std::path::Path::new(&path)).expect("the city's roads");
    let mut graph = city.graph;
    lay_out(&mut graph);
    let mut roadbed = RoadbedSystem::new(512.0);
    roadbed.compile_dirty(&graph);
    let _ = roadbed.take_rebuilt_owners();
    let base = ParcelBook::from_roads(city.world, &graph, &roadbed);
    let blocks: Vec<RoadBlock> = base.store().road_blocks().blocks;
    let mut zoned = base.clone_for_test();
    let whole: Vec<(LineValue, Vec<Point>)> = (blocks.iter())
        .flat_map(|b| block_lines(b, base.lines(), &mut MatchCounters::default()))
        .map(|points| (HOUSES, points))
        .collect();
    zoned.write_lines(whole).expect("valid lines");
    let presses: Vec<Point> = (blocks.iter().step_by(blocks.len().max(21) / 21))
        .filter_map(inside_point)
        .collect();
    let mut chunks: Vec<[i32; 2]> = (blocks.iter())
        .map(|b| {
            let p = b.input.outline[0];
            [
                (p[0] + b.origin[0]).div_euclid(CHUNK_MM) as i32,
                (p[1] + b.origin[1]).div_euclid(CHUNK_MM) as i32,
            ]
        })
        .collect();
    chunks.sort_unstable();
    chunks.dedup();
    let report = |values: &mut Vec<f64>| {
        let (m, w) = median(values);
        format!("{m:.3} median, {w:.3} worst")
    };
    for (name, mut book) in [("bare", base.clone_for_test()), ("zoned", zoned)] {
        let (mut hover_ms, mut plan_ms, mut step_ms, mut said_ms) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let (mut answers, mut curbs, mut gave) = (Vec::new(), 0, Vec::new());
        let (mut moved, mut owning) = (Vec::new(), Vec::new());
        for &at in &presses {
            let Some(run) = Run::pick(book.store(), book.world(), at) else {
                continue;
            };
            let from = run.place_of(at);
            let mut distinct = std::collections::BTreeSet::new();
            for k in 0..20 {
                // along the run, 2 m out on the street side of its curb
                let place = (from + 3_000 * k).min(run.length);
                let tick = run.tick(place, -2_000);
                let started = Instant::now();
                let hover = Hover::at(&book, DragControl::Street, HOUSES, tick[1]);
                let lines = hover.lines();
                hover_ms.push(ms(started));
                distinct.insert(format!("{lines:?}"));
            }
            answers.push(distinct.len());
            // the release of a 60 m stretch of shops from the press, with its words' count
            let mut drag = ZoningDrag::default();
            drag.begin(ZoningDrag::press_on(&book, DragControl::Street, SHOPS, at).unwrap());
            drag.move_to(run.point_at((from + 60_000).min(run.length)));
            let lines = drag.lines().to_vec();
            if lines.is_empty() {
                continue;
            }
            let mut scratch = ChunkParcels::default();
            let before: Vec<u64> = (chunks.iter())
                .map(|&c| parcels_revision(&book, c, &mut scratch))
                .collect();
            let cuts = book.free_counters().cuts;
            let started = Instant::now();
            let step = book.write_lines(lines.clone()).expect("a valid line");
            step_ms.push(ms(started));
            let started = Instant::now();
            gave.push(parcels_fronting(&book, &lines));
            said_ms.push(ms(started));
            let after: Vec<u64> = (chunks.iter())
                .map(|&c| parcels_revision(&book, c, &mut scratch))
                .collect();
            moved.push(before.iter().zip(&after).filter(|(a, b)| a != b).count());
            // the chunks owning the blocks the step cut
            let cut_blocks = book.cut_log();
            let mut owners: Vec<[i32; 2]> = (cut_blocks.iter().rev())
                .take((book.free_counters().cuts - cuts) as usize)
                .filter_map(|&key| book.store().block(key))
                .map(|b| {
                    let p = b.input.outline[0];
                    [
                        (p[0] + b.origin[0]).div_euclid(CHUNK_MM) as i32,
                        (p[1] + b.origin[1]).div_euclid(CHUNK_MM) as i32,
                    ]
                })
                .collect();
            owners.sort_unstable();
            owners.dedup();
            owning.push(owners.len());
            book.apply_lines(&step, false);
        }
        for &chunk in &chunks {
            let started = Instant::now();
            let plan = OutlinePlan::of(&book, chunk);
            plan_ms.push(ms(started));
            curbs += plan.parcels.curb_starts.len();
        }
        eprintln!(
            "F4 record {name}: hover question (core held under a try-lock) {} over {} points; distinct answers along a run on the street {:?}; chunk plan (core held) {} over {} chunks, {curbs} curb lines; release's step {}, its parcel count {}, parcels given {:?}; chunks whose revision a step moved {:?}, chunks owning its cut blocks {:?}",
            report(&mut hover_ms.clone()),
            hover_ms.len(),
            answers,
            report(&mut plan_ms),
            chunks.len(),
            report(&mut step_ms),
            report(&mut said_ms),
            gave,
            moved,
            owning
        );
    }
}

/// F4-1 on the benchmark city (`PARCEL_CITY_ROADS`, as the records read it), bare and zoned whole
/// with houses: at 21 sampled presses and 20 points along each run (on the curb and 2 m out on
/// the street), the run the hover draws is the run the press takes, and the Block hover's lines
/// are the Block press's.
#[test]
#[ignore = "F4-1 on the benchmark city: PARCEL_CITY_ROADS names the file of its roads"]
fn the_hover_is_the_press_on_the_benchmark_city() {
    use crate::simulation::network::roadbed::RoadbedSystem;
    use crate::simulation::parcels::blocks::RoadBlock;
    use crate::simulation::parcels::blocks::bench::{CityRoads, lay_out};
    use crate::simulation::parcels::book::fixtures::inside_point;
    let path = std::env::var("PARCEL_CITY_ROADS").expect("PARCEL_CITY_ROADS");
    let city = CityRoads::read(std::path::Path::new(&path)).expect("the city's roads");
    let mut graph = city.graph;
    lay_out(&mut graph);
    let mut roadbed = RoadbedSystem::new(512.0);
    roadbed.compile_dirty(&graph);
    let _ = roadbed.take_rebuilt_owners();
    let base = ParcelBook::from_roads(city.world, &graph, &roadbed);
    let blocks: Vec<RoadBlock> = base.store().road_blocks().blocks;
    let mut zoned = base.clone_for_test();
    let whole: Vec<(LineValue, Vec<Point>)> = (blocks.iter())
        .flat_map(|b| block_lines(b, base.lines(), &mut MatchCounters::default()))
        .map(|points| (HOUSES, points))
        .collect();
    zoned.write_lines(whole).expect("valid lines");
    let presses: Vec<Point> = (blocks.iter().step_by(blocks.len().max(21) / 21))
        .filter_map(inside_point)
        .collect();
    for (name, book) in [("bare", base), ("zoned", zoned)] {
        let (mut points, mut runs) = (0, 0);
        for &at in &presses {
            let mut probes = vec![at];
            if let Some(run) = Run::pick(book.store(), book.world(), at) {
                let from = run.place_of(at);
                for k in 0..20 {
                    let place = (from + 3_000 * k).min(run.length);
                    probes.push(run.point_at(place));
                    probes.push(run.tick(place, -2_000)[1]);
                }
            }
            for p in probes {
                points += 1;
                let hover = Hover::at(&book, DragControl::Street, HOUSES, p);
                let press = ZoningDrag::press_on(&book, DragControl::Street, HOUSES, p);
                assert_eq!(hover.run, press.as_ref().and_then(|p| p.run.clone()), "{name} {p:?}");
                runs += usize::from(hover.run.is_some());
                let hover = Hover::at(&book, DragControl::Block, HOUSES, p);
                let press = ZoningDrag::press_on(&book, DragControl::Block, HOUSES, p);
                assert_eq!(
                    hover.block.clone(),
                    press.as_ref().map(|p| p.block_lines.clone()),
                    "{name} {p:?}"
                );
            }
        }
        eprintln!("F4-1 city {name}: {points} points, {runs} with a run, hover equal to press at every one");
    }
}


/// The play-through's numbers on the benchmark city (`PARCEL_CITY_ROADS`, as the records read
/// it): a drag of each value from each of 21 sampled presses, 80 m along its run, released as the
/// line step; after each, the previewed entries are the cache's, every free parcel fronts a line of
/// its own land use (none stray) and the curb lines of the previewed chunks equal a derivation
/// from nothing; then every step taken back in turn leaves no line and no zoned block.
#[test]
#[ignore = "F4 step 5 on the benchmark city: PARCEL_CITY_ROADS names the file of its roads"]
fn a_session_on_the_benchmark_city() {
    use crate::simulation::network::roadbed::RoadbedSystem;
    use crate::simulation::parcels::blocks::RoadBlock;
    use crate::simulation::parcels::blocks::bench::{CityRoads, lay_out};
    use crate::simulation::parcels::book::fixtures::inside_point;
    let path = std::env::var("PARCEL_CITY_ROADS").expect("PARCEL_CITY_ROADS");
    let city = CityRoads::read(std::path::Path::new(&path)).expect("the city's roads");
    let mut graph = city.graph;
    lay_out(&mut graph);
    let mut roadbed = RoadbedSystem::new(512.0);
    roadbed.compile_dirty(&graph);
    let _ = roadbed.take_rebuilt_owners();
    let mut book = ParcelBook::from_roads(city.world, &graph, &roadbed);
    let blocks: Vec<RoadBlock> = book.store().road_blocks().blocks;
    let presses: Vec<Point> = (blocks.iter().step_by(blocks.len().max(21) / 21))
        .filter_map(inside_point)
        .collect();
    let values = [HOUSES, SHOPS, CITY, INDUSTRY, LineValue::KeepEmpty, ROWS, LineValue::Erase];
    let mut steps = Vec::new();
    let mut said = Vec::new();
    for (i, &at) in presses.iter().enumerate() {
        let value = values[i % values.len()];
        let Some(press) = ZoningDrag::press_on(&book, DragControl::Street, value, at) else {
            said.push("no street".to_owned());
            continue;
        };
        let mut drag = ZoningDrag::default();
        drag.begin(press);
        let (run, from) = {
            let g = drag.gesture.as_ref().unwrap();
            (g.run.clone().unwrap(), g.press_place)
        };
        drag.move_to(run.point_at((from + 80_000).min(run.length)));
        let lines = drag.lines().to_vec();
        if lines.is_empty() || !drag.long_enough() {
            said.push(drag.status());
            continue;
        }
        let preview = drag.plan().unwrap().cut(&lines);
        steps.push(book.write_lines(lines.clone()).expect("a valid line"));
        for (key, entry) in &preview.entries {
            assert_eq!(entry.as_ref(), book.free_block(*key), "press {i}: block {key:#x}");
        }
        assert_eq!(stray_free_parcels(&book), 0, "press {i}: only the marked stretches");
        for chunk in &preview.chunks {
            assert_eq!(cached_in(&book, chunk.chunk), from_nothing_in(&book, chunk.chunk));
            assert_eq!(curbs_of(&chunk.parcels), cached_in(&book, chunk.chunk));
        }
        said.push(format!("{} {}", drag.status(), parcels_fronting(&book, &lines)));
    }
    eprintln!("F4 city session: {} steps; {said:?}", steps.len());
    assert!(steps.len() >= 15, "{} steps", steps.len());
    for step in steps.iter().rev() {
        book.apply_lines(step, false);
        assert_eq!(stray_free_parcels(&book), 0);
    }
    assert_eq!((book.lines().len(), book.painted_block_count()), (0, 0));
}
