// SPDX-License-Identifier: GPL-3.0-or-later

//! Round U1's record (`PARCEL-39`, `docs/parcels.md` 20.32, "As built: round U1"): the zoned
//! blocks the maker of zoned blocks gives, cut by the game's own cut of 20.3, beside today's
//! blocks and parcels, on the user's two towns, the grid town, the Kuopio reference save and the
//! benchmark city. Writes the parcels query's rows of each set (`--all-blocks --zoned-blocks`)
//! for the record's script, and prints round U1's two probes: whether a run's parcels keep their
//! bits when its block's frame moves, and the cost of one stroke and one road edit by counts;
//! and round U2a's window: one stroke by the window rule, by counts and against from nothing,
//! and `G`'s sufficiency (which asserts); and round U2c's counts of a road edit, a building
//! placed, and a press and a preview move on round U2b's copy and this round's (whose cuts it
//! asserts equal). Asserts nothing else.

use super::super::packs::load_packs;
use super::super::query;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::roadbed::RoadbedSystem;
use crate::simulation::parcels::blocks::blocks_with_large_land;
use crate::simulation::parcels::blocks::bench::{CityRoads, lay_out};
use crate::simulation::parcels::blocks::{
    BlockLand, OpenBlocks, RoadBlock, WORLD_CELL_MM, ZonedBlocks, ZonedEdit,
};
use crate::simulation::parcels::book::free::with_built;
use crate::simulation::parcels::book::{ParcelBook, block_lines};
use crate::simulation::parcels::frontage::{
    FrontageLines, LineValue, MatchCounters, blocks_of_line, cut_block, match_block,
};
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::types::{Block, Point};
use serde_json::Value;
use std::io::Write;
use std::path::{Path, PathBuf};

// The set's rows and summary to `OUT/NAME.jsonl` and `OUT/NAME.summary.json`.
fn write_rows(out: &Path, name: &str, rows: &[Value], summary: &Value) {
    let mut f = std::fs::File::create(out.join(format!("{name}.jsonl"))).unwrap();
    for row in rows {
        writeln!(f, "{row}").unwrap();
    }
    std::fs::write(
        out.join(format!("{name}.summary.json")),
        summary.to_string(),
    )
    .unwrap();
    eprintln!("U1_RECORD {name}: {summary}");
}

// Every block of the roads zoned whole with houses by the block gesture's lines, as the parcel
// book's record zones the benchmark city (`free_parcels_record_on_the_benchmark_city`): the
// closed blocks and, as the store made them before round U4, the blocks of large land of every
// world cell (`blocks_with_large_land`), so the set's lines are those of rounds U1 to U3.
fn zone_whole(book: &mut ParcelBook, graph: &RegionGraph, roadbed: &RoadbedSystem) {
    let blocks = blocks_with_large_land(graph, roadbed, book.world()).blocks;
    let lines: Vec<(LineValue, Vec<Point>)> = (blocks.iter())
        .flat_map(|b| block_lines(b, book.lines(), &mut MatchCounters::default()))
        .map(|p| (LineValue::Land(LandUse::ResidentialLow), p))
        .collect();
    book.write_lines(lines).expect("valid lines");
}

// The built parcels and taken land of the book, world millimetres.
fn built_polygons(book: &ParcelBook) -> Vec<Vec<Point>> {
    let built = book.built();
    let mut polygons: Vec<Vec<Point>> = built.iter().map(|(_, r)| r.polygon.clone()).collect();
    polygons.extend(
        built
            .taken_iter()
            .flat_map(|(_, land)| land.iter().cloned()),
    );
    polygons
}

// A block's free parcels by its zoning, cut as the book cuts it, in world millimetres.
fn free_parcels(book: &ParcelBook, block: &RoadBlock) -> Vec<Vec<Point>> {
    free_parcels_by(book, book.lines(), block)
}

// A block's free parcels by its zoning from `lines`, in world millimetres.
fn free_parcels_by(book: &ParcelBook, lines: &FrontageLines, block: &RoadBlock) -> Vec<Vec<Point>> {
    let Ok(normal) = Block::new(&block.input) else {
        return Vec::new();
    };
    let zoning = match_block(block, &normal, lines, &mut MatchCounters::default());
    let Some(cut) = cut_block(&with_built(block, book.built(), book.world()), &zoning) else {
        return Vec::new();
    };
    let o = block.origin;
    (cut.parcels[..cut.free as usize].iter())
        .map(|p| {
            p.polygon
                .iter()
                .map(|q| [q[0] + o[0], q[1] + o[1]])
                .collect()
        })
        .collect()
}

// `block` in a frame one world cell west of its own: the same land, its coordinates counted from
// another origin.
fn moved_frame(block: &RoadBlock) -> RoadBlock {
    let mut moved = block.clone();
    moved.origin = [block.origin[0] - WORLD_CELL_MM, block.origin[1]];
    for p in &mut moved.input.outline {
        p[0] += WORLD_CELL_MM;
    }
    for b in &mut moved.input.built {
        for p in &mut b.polygon {
            p[0] += WORLD_CELL_MM;
        }
    }
    moved
}

// Probe 1 (risk 3): every zoned block cut in its own frame and in a frame one cell west; the
// blocks whose free parcels, in world millimetres, differ by a bit.
fn frame_probe(name: &str, book: &ParcelBook) {
    let made = book
        .store()
        .zoned_blocks(book.lines(), &built_polygons(book));
    let (mut same, mut differ, mut parcels) = (0, 0, 0);
    for block in &made.blocks {
        let here = free_parcels(book, block);
        let there = free_parcels(book, &moved_frame(block));
        parcels += here.len();
        if here == there {
            same += 1;
        } else {
            differ += 1;
            let moved = (here.iter()).filter(|p| !there.contains(p)).count();
            eprintln!(
                "U1_FRAME {name}: block {:016x}: {moved} of {} parcels differ ({} after)",
                block.input.key,
                here.len(),
                there.len()
            );
        }
    }
    eprintln!(
        "U1_FRAME {name}: {same} zoned blocks the same bits, {differ} not ({parcels} parcels)"
    );
}

// Probe 1 on the towns as the design asks it: each land-use line taken out in turn, the zoned
// blocks made and cut without it and with it; of the parcels cut without it, those beyond the
// line's reach (its box grown by two depths and `T`) that do not come back bit for bit, split by
// whether their block's frame (origin) moved when the line was painted.
fn neighbour_probe(name: &str, book: &ParcelBook) {
    let lines = book.lines();
    let built = built_polygons(book);
    let with = book.store().zoned_blocks(lines, &built);
    let with_parcels: Vec<(Point, [i64; 4], Vec<Vec<Point>>)> = (with.blocks.iter())
        .map(|b| (b.origin, world_box(b), free_parcels(book, b)))
        .collect();
    let (mut far, mut far_kept, mut moved_frames, mut moved_kept, mut near) = (0, 0, 0, 0, 0);
    // changed parcels whose block kept its land (the same world box) when the line was painted
    let mut changed_same_land = 0;
    for line in lines.iter().filter(|l| l.value.land_use().is_some()) {
        let mut without = FrontageLines::with_counter(*lines.world(), lines.next_id());
        for other in lines.iter().filter(|l| l.id != line.id) {
            without.restore(other.clone()).unwrap();
        }
        let reach = grown(box_of(&line.points), 2 * 60_500 + 4_000);
        for block in &book.store().zoned_blocks(&without, &built).blocks {
            for parcel in free_parcels_by(book, &without, block) {
                if meets(box_of(&parcel), reach) {
                    near += 1;
                    continue;
                }
                // the block that holds the parcel with the line painted
                let q = parcel[0];
                let home =
                    (with_parcels.iter()).find(|(_, b, _)| meets(*b, [q[0], q[1], q[0], q[1]]));
                let kept = with_parcels.iter().any(|(_, _, ps)| ps.contains(&parcel));
                far += 1;
                far_kept += kept as usize;
                changed_same_land +=
                    (!kept && home.is_some_and(|(_, b, _)| *b == world_box(block))) as usize;
                if home.is_some_and(|(o, _, _)| *o != block.origin) {
                    moved_frames += 1;
                    moved_kept += kept as usize;
                }
            }
        }
    }
    eprintln!(
        "U1_NEIGHBOUR {name}: {far} parcels beyond a painted line's reach, {far_kept} kept bit for bit; {moved_frames} of them in a block whose frame moved, {moved_kept} kept; {changed_same_land} changed in a block of unchanged box; {near} within reach not compared"
    );
}

fn box_of(points: &[Point]) -> [i64; 4] {
    points
        .iter()
        .fold([i64::MAX, i64::MAX, i64::MIN, i64::MIN], |b, p| {
            [
                b[0].min(p[0]),
                b[1].min(p[1]),
                b[2].max(p[0]),
                b[3].max(p[1]),
            ]
        })
}

fn grown(b: [i64; 4], by: i64) -> [i64; 4] {
    [b[0] - by, b[1] - by, b[2] + by, b[3] + by]
}

fn meets(a: [i64; 4], b: [i64; 4]) -> bool {
    a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3]
}

fn world_box(block: &RoadBlock) -> [i64; 4] {
    let o = block.origin;
    (block.input.outline.iter()).fold([i64::MAX, i64::MAX, i64::MIN, i64::MIN], |b, p| {
        let p = [p[0] + o[0], p[1] + o[1]];
        [
            b[0].min(p[0]),
            b[1].min(p[1]),
            b[2].max(p[0]),
            b[3].max(p[1]),
        ]
    })
}

// Probe 2, by counts: the latest land-use stroke of the set drawn again, and a road edit of the
// curb under it. Today: the store's blocks the line can zone (`blocks_of_line`) are cut again;
// a road edit makes again the store's cells within reach of the curb and cuts the painted
// blocks there again. The maker: the zoned blocks whose boxes the line's (grown by `T`) meets are
// made again from the lines and built land near them (the maker's counters) and cut again.
fn cost_probe(name: &str, book: &ParcelBook) {
    let lines = book.lines();
    let Some(line) = (lines.iter())
        .filter(|l| l.value.land_use().is_some())
        .last()
    else {
        return;
    };
    let line_box = box_of(&line.points);
    let t = 4_000;
    let painted: Vec<(u64, usize)> = book
        .painted_blocks()
        .map(|(k, e)| (k, e.cut.free as usize))
        .collect();
    let free_of = |key: u64| painted.iter().find(|p| p.0 == key).map_or(0, |p| p.1);
    let mut keys = Vec::new();
    blocks_of_line(
        lines,
        line,
        book.store(),
        &mut keys,
        &mut MatchCounters::default(),
    );
    keys.retain(|&k| painted.iter().any(|p| p.0 == k));
    let today_parcels: usize = keys.iter().map(|&k| free_of(k)).sum();
    // closed blocks are cut the same way by both: the maker's stroke cuts them again too
    let closed: Vec<u64> = (book.store().road_blocks().blocks.iter())
        .filter(|b| b.land == BlockLand::Closed)
        .map(|b| b.input.key)
        .collect();
    let closed_keys: Vec<u64> = keys
        .iter()
        .copied()
        .filter(|k| closed.contains(k))
        .collect();
    let closed_parcels: usize = closed_keys.iter().map(|&k| free_of(k)).sum();
    // a road edit: the store's cells within `LARGE_REACH_MM` (122 m) of the curb
    let reach = 2 * 60_500 + 1_002;
    let store = book.store();
    let edit_blocks: Vec<u64> = (store.road_blocks().blocks.iter())
        .filter(|b| meets(world_box(b), grown(line_box, reach)))
        .map(|b| b.input.key)
        .collect();
    let edit_parcels: usize = edit_blocks.iter().map(|&k| free_of(k)).sum();
    let edit_closed: Vec<u64> = edit_blocks
        .iter()
        .copied()
        .filter(|k| closed.contains(k))
        .collect();
    let edit_closed_parcels: usize = edit_closed.iter().map(|&k| free_of(k)).sum();

    let built = built_polygons(book);
    let all = store.zoned_blocks(lines, &built);
    let touched: Vec<&RoadBlock> = (all.blocks.iter())
        .filter(|b| meets(world_box(b), grown(line_box, t)))
        .collect();
    let area = (touched.iter()).fold(grown(line_box, t), |a, b| {
        let w = world_box(b);
        [
            a[0].min(w[0]),
            a[1].min(w[1]),
            a[2].max(w[2]),
            a[3].max(w[3]),
        ]
    });
    // the lines and built land of those blocks: the maker's work for them alone
    let mut near = FrontageLines::with_counter(*lines.world(), lines.next_id());
    let mut ids = Vec::new();
    lines.in_box(area, &mut ids);
    for id in ids {
        near.restore(lines.get(id).unwrap().clone()).unwrap();
    }
    let near_built: Vec<Vec<Point>> = (built.iter())
        .filter(|p| meets(box_of(p), area))
        .cloned()
        .collect();
    let again = store.zoned_blocks(&near, &near_built);
    let maker_parcels: usize = touched.iter().map(|b| free_parcels(book, b).len()).sum();
    let c = again.counters;
    // a road edit of the curb under the line: the zoned blocks within the same reach
    let edit_zoned: Vec<&RoadBlock> = (all.blocks.iter())
        .filter(|b| meets(world_box(b), grown(line_box, reach)))
        .collect();
    let edit_zoned_parcels: usize = edit_zoned.iter().map(|b| free_parcels(book, b).len()).sum();
    eprintln!(
        "U1_COST {name}: stroke (line {}): today {} blocks ({} closed) cut again, {today_parcels} parcels ({closed_parcels} closed); maker {} closed + {} zoned blocks made and cut again, {closed_parcels} + {maker_parcels} parcels, {} cells read, {} curb edges, {} shapes, {} overlays of {} vertices, largest outline {}",
        line.id,
        keys.len(),
        closed_keys.len(),
        closed_keys.len(),
        touched.len(),
        c.cells_read,
        c.curb_edges,
        c.shapes,
        c.overlays,
        c.overlay_vertices,
        c.largest_outline
    );
    eprintln!(
        "U1_COST {name}: road edit under it: today {} blocks ({} closed) within 122 m made again, {edit_parcels} parcels cut again; maker {} closed + {} zoned blocks, {edit_closed_parcels} + {edit_zoned_parcels} parcels, plus the store's curb",
        edit_blocks.len(),
        edit_closed.len(),
        edit_closed.len(),
        edit_zoned.len()
    );
    let w = all.counters;
    eprintln!(
        "U1_COST {name}: the whole set: {} zoned blocks ({} parted by the bound), largest outline {} vertices, {} shapes, {} overlays of {} vertices",
        all.blocks.len(),
        all.parted.len(),
        w.largest_outline,
        w.shapes,
        w.overlays,
        w.overlay_vertices
    );
}

// Round U2a's window on the set (`docs/parcels.md` 20.32, "As built: round U2a"): the latest
// land-use line painted again by the window rule on the book from nothing without it, its work
// by counters and whether the entries then equal the blocks from nothing; and `G`'s
// sufficiency on every `step`-th line.
fn window_probe(name: &str, book: &ParcelBook, step: usize) {
    let lines = book.lines();
    let built = built_polygons(book);
    let store = book.store();
    let built_in = |b: [i64; 4]| -> Vec<Vec<Point>> {
        (built.iter())
            .filter(|p| meets(box_of(p), b))
            .cloned()
            .collect()
    };
    let Some(line) = (lines.iter())
        .filter(|l| l.value.land_use().is_some())
        .max_by_key(|l| l.id)
    else {
        return;
    };
    let mut without = lines.clone();
    without.remove(line.id);
    let mut open = OpenBlocks::new(*book.world());
    open.apply(store.zoned_window(&without, &built_in, &open, &ZonedEdit::world()));
    let edit = ZonedEdit {
        boxes: vec![box_of(&line.points)],
        ..ZonedEdit::default()
    };
    // round TM2's timed row (release, alone): the window's call of the stroke apart, 7 runs
    let ms = |t: std::time::Instant| t.elapsed().as_secs_f64() * 1000.0;
    let mut maker: Vec<f64> = (0..7)
        .map(|_| {
            let t = std::time::Instant::now();
            std::hint::black_box(store.zoned_window(lines, &built_in, &open, &edit));
            ms(t)
        })
        .collect();
    let done = store.zoned_window(lines, &built_in, &open, &edit);
    let c = done.counters;
    let (dropped, new) = (done.drop.len(), done.make.len());
    open.apply(done);
    let from_nothing = store.zoned_blocks(lines, &built);
    // the whole stroke as the book takes it (the window, the matches and the cuts): the line
    // painted again as erase, then its own value, each undone; and the cut of the set's largest
    // zoned block from nothing (its skeleton included), 7 runs each
    let mut book2 = book.clone_for_test();
    let (mut erase, mut paint) = (Vec::new(), Vec::new());
    for _ in 0..7 {
        for (value, into) in [(LineValue::Erase, &mut erase), (line.value, &mut paint)] {
            let t = std::time::Instant::now();
            let step = book2.write_lines(vec![(value, line.points.clone())]).expect("a valid line");
            into.push(ms(t));
            book2.apply_lines(&step, false);
        }
    }
    let largest = (from_nothing.blocks.iter()).max_by_key(|b| b.input.outline.len());
    let mut cut: Vec<f64> = (largest.iter().cycle().take(7))
        .map(|b| {
            let t = std::time::Instant::now();
            std::hint::black_box(crate::simulation::parcels::book::free::entry_from_nothing(
                lines,
                b,
                book.built(),
                book.world(),
            ));
            ms(t)
        })
        .collect();
    let med = |v: &mut Vec<f64>| -> String {
        v.sort_by(f64::total_cmp);
        v.get(v.len() / 2).map_or("-".into(), |m| format!("{m:.3} median, {:.3}..{:.3}", v[0], v[v.len() - 1]))
    };
    eprintln!(
        "TM2_STROKE {name}: line {}: the window's call {} ms; the stroke erase {} ms; the stroke painted again {} ms; the largest zoned block's cut ({} vertices) {} ms",
        line.id,
        med(&mut maker),
        med(&mut erase),
        med(&mut paint),
        largest.map_or(0, |b| b.input.outline.len()),
        med(&mut cut)
    );
    let equal = open.zoned()
        == ZonedBlocks {
            counters: Default::default(),
            ..from_nothing
        };
    eprintln!(
        "U2A_WINDOW {name}: line {}: window {} cells (fall-back {}), {} cells read, {} curb edges, {} shapes, {} overlays of {} vertices, {} parts ({} over); {} entries in scope, {} blocks made ({} kept, {new} new), {dropped} dropped; equal to from nothing: {equal}",
        line.id,
        c.window_cells,
        c.fall_back_cells,
        c.cells_read,
        c.curb_edges,
        c.shapes,
        c.overlays,
        c.overlay_vertices,
        c.parts,
        c.parted,
        c.in_scope,
        c.made,
        c.kept
    );
    let (most, past_g) = store.zoned_reach_check(lines, &built, step);
    eprintln!(
        "U2A_REACH {name}: every {step}th line: a changed shape reaches {most} mm past its line's box at most, {past_g} past G; all within the edit's region"
    );
}

// Round U2c (`docs/parcels.md` 20.32, "As built: round U2c"), by counts on the book after the
// switch. A road edit beside the latest land-use line: the window on the cells the store marks
// for an edit of its curb (the line's box grown by the store's reach, 122 m), with the parcels of
// the entries in scope (those a changed curb cuts again, at most). A building placed on the first
// free parcel of an open entry near the line: the window on the parcel's box with the parcel
// built, and the parcels cut again (its entry's and the new blocks'); today's store blocks the parcel meets,
// and their parcels. The press of a stroke on the line (its box grown by `T`) with the copy by
// the window rule's reach (round U4c; before it round U2b's fixed bound) and with the press's
// own, and one preview move erasing the line on each: what each copied and cut, and how many of
// the copy's cells the move asked for; the two cuts must be equal (asserted).
fn u2c_probe(name: &str, book: &ParcelBook) {
    use crate::nodes::sim::render::paint_mask::rest::{RestCopy, line_box};
    use crate::simulation::parcels::book::free::entry_from_nothing;
    let lines = book.lines();
    let store = book.store();
    let Some(line) = (lines.iter())
        .filter(|l| l.value.land_use().is_some())
        .max_by_key(|l| l.id)
    else {
        return;
    };
    let built = built_polygons(book);
    fn built_in<'a>(
        built: &'a [Vec<Point>],
        extra: Option<&'a Vec<Point>>,
    ) -> impl Fn([i64; 4]) -> Vec<Vec<Point>> + 'a {
        move |b| {
            (built.iter().chain(extra))
                .filter(|p| meets(box_of(p), b))
                .cloned()
                .collect()
        }
    }
    let open = book.open_blocks();
    let parcels_of = |keys: &[u64]| -> usize {
        keys.iter().filter_map(|&k| book.free_block(k)).map(|e| e.cut.free as usize).sum()
    };
    let lb = box_of(&line.points);
    // a road edit of the curb under the line
    let reach = 2 * 60_500 + 1_002;
    let world = *book.world();
    let r = grown(lb, reach);
    let (lo, hi) = (world.cell_of([r[0], r[1]]), world.cell_of([r[2], r[3]]));
    let cells: Vec<(i32, i32)> =
        (lo.0..=hi.0).flat_map(|i| (lo.1..=hi.1).map(move |j| (i, j))).collect();
    let edit = ZonedEdit {
        cells,
        ..ZonedEdit::default()
    };
    let done = store.zoned_window(lines, &built_in(&built, None), open, &edit);
    let c = done.counters;
    let scope: Vec<u64> = done.drop.iter().chain(&done.keep).copied().collect();
    eprintln!(
        "U2C_ROAD {name}: line {}: {} cells marked; window {} cells (fall-back {}), {} cells read, {} entries in scope ({} parcels), {} blocks made ({} kept, {} new), {} dropped",
        line.id,
        edit.cells.len(),
        c.window_cells,
        c.fall_back_cells,
        c.cells_read,
        c.in_scope,
        parcels_of(&scope),
        c.made,
        c.kept,
        done.make.len(),
        done.drop.len()
    );
    // a building placed on the first free parcel of an open entry near the line
    let near = grown(lb, 200_000);
    let parcel = (book.entries_meeting(near).into_iter())
        .filter(|&k| open.get(k).is_some())
        .find_map(|k| {
            let entry = book.free_block(k)?;
            let polygon = entry.free_parcels().first()?.polygon.clone();
            Some((k, book.to_world(k, &polygon)?))
        });
    if let Some((home, polygon)) = parcel {
        let pb = box_of(&polygon);
        let edit = ZonedEdit {
            built: vec![pb],
            ..ZonedEdit::default()
        };
        let with = built_in(&built, Some(&polygon));
        let done = store.zoned_window(lines, &with, open, &edit);
        let c = done.counters;
        // cut again: the entry holding the parcel (its built land changed) and the blocks made
        // new, by their parcels before the building
        let cut: usize = parcels_of(&[home])
            + (done.make.iter())
                .filter(|m| m.block.input.key != home)
                .filter_map(|m| entry_from_nothing(lines, &m.block, book.built(), &world))
                .map(|e| e.cut.free as usize)
                .sum::<usize>();
        // today: the store's blocks the parcel meets, cut again with it
        let mut keys = Vec::new();
        let mut today: Vec<&RoadBlock> = Vec::new();
        let (lo, hi) = (world.cell_of([pb[0], pb[1]]), world.cell_of([pb[2], pb[3]]));
        for i in lo.0..=hi.0 {
            for j in lo.1..=hi.1 {
                store.blocks_in_chunk((i, j), &mut keys);
                for &k in &keys {
                    if let Some(b) = store.block(k)
                        && meets(world_box(b), pb)
                        && !today.iter().any(|t| t.input.key == k)
                    {
                        today.push(b);
                    }
                }
            }
        }
        let today_parcels: usize = today.iter().map(|b| free_parcels(book, b).len()).sum();
        eprintln!(
            "U2C_BUILT {name}: parcel at ({}, {}): window {} cells (fall-back {}), {} cells read, {} entries in scope, {} blocks made ({} kept, {} new), {} dropped; cut again: its entry and the new blocks, {cut} parcels; today {} store blocks, {today_parcels} parcels",
            polygon[0][0],
            polygon[0][1],
            c.window_cells,
            c.fall_back_cells,
            c.cells_read,
            c.in_scope,
            c.made,
            c.kept,
            done.make.len(),
            done.drop.len(),
            today.len()
        );
    }
    // the press and one preview move, on both copies
    let Some(area) = line_box(&line.points) else {
        return;
    };
    let erase = [(LineValue::Erase, line.points.clone())];
    let mut cuts = Vec::new();
    for (label, copy) in [
        ("fixed", RestCopy::of_fixed(book, area)),
        ("bounded", RestCopy::of(book, area)),
    ] {
        let Some(copy) = copy else {
            eprintln!("U2C_PRESS {name} {label}: no block meets the area");
            continue;
        };
        let k = copy.copied();
        let plan = copy.index();
        let cut = plan.cut(&erase);
        let w = cut.window.unwrap_or_default();
        // what the move asked of the copied store, in the copy's unit (round U4c)
        let [asked, asked_curb, asked_rings] = plan.asked(&erase);
        eprintln!(
            "U4C_ASKED {name} {label}: the move asked {asked} cells of the copy's {} ({asked_curb} with curb of {}, {asked_rings} with rings of {})",
            k.cells, k.curb_cells, k.ring_cells
        );
        eprintln!(
            "U2C_PRESS {name} {label}: copied {} cells ({} with curb, {} with rings), {} open entries, {} chunk lists ({} parcels), {} built; by zonings {}; the move: window {} cells (fall-back {}), {} cells read, {} blocks made, {} entries touched, {} chunks drawn",
            k.cells,
            k.curb_cells,
            k.ring_cells,
            k.entries,
            k.chunk_lists,
            k.chunk_parcels,
            k.built,
            k.by_zonings,
            w.window_cells,
            w.fall_back_cells,
            w.cells_read,
            w.made,
            cut.entries.len(),
            cut.chunks.len()
        );
        cuts.push((cut.entries, (cut.chunks.into_iter()).map(|c| (c.chunk, c.parcels.points)).collect::<Vec<_>>()));
    }
    if let [a, b] = &cuts[..] {
        assert!(a == b, "{name}: the two copies cut the move alike");
    }
}

// Round U4's products (`docs/parcels.md` 20.32, "As built: round U4"): every render chunk of the
// set's box (its lines, blocks and built land grown by 250 m) as the outlines and the mask draw
// it (`parcels_in_chunk`, `parcels_revision`, `outline_box`), one row a chunk that draws
// anything, to `OUT/NAME.drawn.jsonl`: the parcels' polygons hashed (points, looks, land uses,
// the painted blocks' keys and the built parcels) and the curb lines whole, in their order.
fn u4_drawn(out: &Path, name: &str, book: &ParcelBook) {
    use crate::nodes::sim::render::paint_mask::{
        ChunkParcels, outline_box, parcels_in_chunk, parcels_revision,
    };
    use std::hash::{Hash, Hasher};
    let mut all = [i64::MAX, i64::MAX, i64::MIN, i64::MIN];
    let mut take = |b: [i64; 4]| {
        all = [all[0].min(b[0]), all[1].min(b[1]), all[2].max(b[2]), all[3].max(b[3])];
    };
    for line in book.lines().iter() {
        take(box_of(&line.points));
    }
    for block in &book.store().road_blocks().blocks {
        take(world_box(block));
    }
    for (_, entry) in book.open_blocks().iter() {
        take(world_box(&entry.block));
    }
    for polygon in built_polygons(book) {
        take(box_of(&polygon));
    }
    if all[0] > all[2] {
        return;
    }
    let all = grown(all, 250_000);
    let chunk = |mm: i64| mm.div_euclid(512_000) as i32;
    let mut f = std::fs::File::create(out.join(format!("{name}.drawn.jsonl"))).unwrap();
    let (mut parcels, mut scratch) = (ChunkParcels::default(), ChunkParcels::default());
    let (mut chunks, mut polygons, mut curbs) = (0, 0, 0);
    for i in chunk(all[0])..=chunk(all[2]) {
        for j in chunk(all[1])..=chunk(all[3]) {
            parcels_in_chunk(book, [i, j], &mut parcels);
            let revision = parcels_revision(book, [i, j], &mut scratch);
            if parcels.starts.is_empty() && parcels.curb_starts.is_empty() && revision == 0 {
                continue;
            }
            let bounds = outline_box(book, &parcels);
            let mut h = std::collections::hash_map::DefaultHasher::new();
            for p in &parcels.points {
                p[0].to_bits().hash(&mut h);
                p[1].to_bits().hash(&mut h);
            }
            parcels.starts.hash(&mut h);
            for look in &parcels.looks {
                look.number().hash(&mut h);
            }
            parcels.land_uses.hash(&mut h);
            parcels.blocks.hash(&mut h);
            parcels.built_first.hash(&mut h);
            let curb_lines: Vec<Value> = (0..parcels.curb_starts.len())
                .map(|k| {
                    serde_json::json!({
                        "look": parcels.curb_looks[k].number(),
                        "points": parcels.curb(k),
                    })
                })
                .collect();
            let curb_keys: Vec<u64> = parcels.curb_blocks.iter().map(|b| b.0).collect();
            chunks += 1;
            polygons += parcels.starts.len();
            curbs += parcels.curb_starts.len();
            let row = serde_json::json!({
                "chunk": [i, j],
                "polygons": parcels.starts.len(),
                "hash": format!("{:016x}", h.finish()),
                "revision": format!("{revision:016x}"),
                "outline_box": bounds,
                "curb_keys": curb_keys,
                "curbs": curb_lines,
            });
            writeln!(f, "{row}").unwrap();
        }
    }
    eprintln!("U4_DRAWN {name}: {chunks} chunks drawn, {polygons} polygons, {curbs} curb lines");
}

// Round U4's keep-empty case: the latest land-use line of the set painted again as frontage
// kept empty (its curb loses its zoning and draws keep-empty curb lines), then drawn.
fn u4_kept(out: &Path, name: &str, book: &mut ParcelBook) {
    let Some(line) = (book.lines().iter())
        .filter(|l| l.value.land_use().is_some())
        .last()
    else {
        return;
    };
    let points = line.points.clone();
    // the press's preview of that keep-empty stroke, then its commit: each previewed chunk's
    // parcels and curb lines are the chunk's after the commit (round U4, bar U4-4)
    use crate::nodes::sim::render::paint_mask::rest::{RestCopy, line_box};
    use crate::nodes::sim::render::paint_mask::{ChunkParcels, parcels_in_chunk};
    let stroke = [(LineValue::KeepEmpty, points.clone())];
    let preview = line_box(&points).and_then(|area| RestCopy::of(book, area)).map(|copy| {
        let k = copy.copied();
        (k, copy.index().cut(&stroke))
    });
    book.write_lines(vec![(LineValue::KeepEmpty, points)])
        .expect("a valid line");
    if let Some((k, cut)) = preview {
        let mut drawn = ChunkParcels::default();
        for chunk in &cut.chunks {
            parcels_in_chunk(book, chunk.chunk, &mut drawn);
            let p = &chunk.parcels;
            assert!(
                p.points == drawn.points
                    && p.starts == drawn.starts
                    && p.looks == drawn.looks
                    && p.land_uses == drawn.land_uses
                    && p.curb_points == drawn.curb_points
                    && p.curb_starts == drawn.curb_starts
                    && p.curb_looks == drawn.curb_looks
                    && p.curb_blocks == drawn.curb_blocks,
                "{name}: the previewed chunk {:?} is the commit's",
                chunk.chunk
            );
        }
        eprintln!(
            "U4_PREVIEW {name}: keep empty over the latest land-use line: copied {} cells ({} with curb, {} with rings), {} open entries, {} chunk lists ({} parcels); by zonings {}; {} chunks drawn, each equal to the commit's",
            k.cells,
            k.curb_cells,
            k.ring_cells,
            k.entries,
            k.chunk_lists,
            k.chunk_parcels,
            k.by_zonings,
            cut.chunks.len()
        );
    }
    u4_drawn(out, &format!("{name}.kept"), book);
}

// Round U4's store: what the book's store did since it was made (a load from nothing) and the
// blocks it holds by kind.
fn u4_store(name: &str, book: &ParcelBook) {
    let store = book.store();
    let blocks = store.road_blocks();
    let closed = (blocks.blocks.iter()).filter(|b| b.land == BlockLand::Closed).count();
    eprintln!(
        "U4_STORE {name}: load: {:?}; blocks {} closed, {} of large land; defects {}; entries {:?}",
        store.counters(),
        closed,
        blocks.blocks.len() - closed,
        blocks.defects.len(),
        store.entries()
    );
}

// Round U4's road edit beside open land on the benchmark city: the store made from nothing,
// then the locality check's street of 80 m out of the city's west edge (`CityStreet::Out`).
fn u4_store_edit(graph: &crate::simulation::network::graph::RegionGraph, world: crate::simulation::parcels::blocks::WorldFrame) {
    use crate::simulation::parcels::blocks::BlockStore;
    use crate::simulation::parcels::blocks::bench::{CityStreet, commit_roads};
    let mut roadbed = RoadbedSystem::new(512.0);
    roadbed.compile_dirty(graph);
    let _ = roadbed.take_rebuilt_owners();
    let mut store = BlockStore::new(world);
    let load = store.update(graph, &roadbed);
    let mut edited = graph.clone();
    let Some(edge) = (CityStreet::Out.candidates(graph).into_iter())
        .find(|&e| CityStreet::Out.draw(&mut edited, e).is_some())
    else {
        return;
    };
    lay_out(&mut edited);
    commit_roads(graph, &edited, &mut roadbed);
    let rebuilt = roadbed.take_rebuilt_owners();
    store.note_rebuilt(&edited, &rebuilt);
    let edit = store.update(&edited, &roadbed);
    let made: usize = store.last_made().map(<[RoadBlock]>::len).sum();
    eprintln!(
        "U4_STORE_EDIT city: load {load:?}; the street out of the west edge at edge {edge}: {edit:?}, {made} blocks in the entries made, {} changed keys",
        store.changed_keys().len()
    );
}

fn record_book(out: &Path, name: &str, book: &mut ParcelBook, step: usize) {
    let (rows, summary) = query::parcels::book_rows(book, &|_| Value::Null, None, true);
    write_rows(out, name, &rows, &summary);
    u4_store(name, book);
    u4_drawn(out, name, book);
    frame_probe(name, book);
    cost_probe(name, book);
    window_probe(name, book, step);
    u2c_probe(name, book);
    u4_kept(out, name, book);
    // round P74-B1: the holes of the overlay's rounding dropped so far in this process
    eprintln!("P74_HOLES_DROPPED {name} {:?}", crate::simulation::parcels::blocks::holes_dropped());
}

#[test]
#[ignore = "round U1's record: U1_OUT names a folder, U1_TOWNS NAME=SAVE=MODS pairs (;), \
            PARCEL_CITY_ROADS the benchmark city's roads"]
fn zoned_blocks_record() {
    let out = PathBuf::from(std::env::var("U1_OUT").expect("U1_OUT"));
    // the user's towns, from copies
    for town in std::env::var("U1_TOWNS")
        .unwrap_or_default()
        .split(';')
        .filter(|t| !t.is_empty())
    {
        let [name, save, mods] =
            <[&str; 3]>::try_from(town.split('=').collect::<Vec<_>>()).expect("NAME=SAVE=MODS");
        let (entries, _) = load_packs(&[mods.to_string()], &out).unwrap();
        let mut core = query::load_save(Path::new(save), &entries).unwrap();
        let (rows, summary) = query::parcels::parcels(&mut core, None, true);
        write_rows(&out, name, &rows, &summary);
        u4_store(name, &core.parcels);
        u4_drawn(&out, name, &core.parcels);
        frame_probe(name, &core.parcels);
        neighbour_probe(name, &core.parcels);
        cost_probe(name, &core.parcels);
        window_probe(name, &core.parcels, 1);
        u2c_probe(name, &core.parcels);
        u4_kept(&out, name, &mut core.parcels);
        eprintln!("P74_HOLES_DROPPED {name} {:?}", crate::simulation::parcels::blocks::holes_dropped());
    }
    // the grid town of the book's tests, zoned whole with houses
    let mut core = crate::nodes::sim::city_tests::parcel_book::fixtures::grid_city();
    zone_whole(&mut core.parcels, &core.region_graph, &core.transit_network.roadbed);
    record_book(&out, "grid", &mut core.parcels, 1);
    // the Kuopio reference save, zoned whole with houses
    let mut core = crate::nodes::sim::core::street_scene::scene_core();
    core.load_game_internal(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../benchmarks/fixtures/kuopio-terrain/kuopio-terrain-map.sqlite"
    ))
    .expect("the reference save loads");
    zone_whole(&mut core.parcels, &core.region_graph, &core.transit_network.roadbed);
    record_book(&out, "kuopio", &mut core.parcels, 4);
    // the benchmark city, zoned whole with houses
    if let Ok(path) = std::env::var("PARCEL_CITY_ROADS") {
        let city = CityRoads::read(Path::new(&path)).expect("the city's roads");
        let mut graph = city.graph;
        lay_out(&mut graph);
        let mut roadbed = RoadbedSystem::new(512.0);
        roadbed.compile_dirty(&graph);
        let _ = roadbed.take_rebuilt_owners();
        u4_store_edit(&graph, city.world);
        let mut book = ParcelBook::from_roads(city.world, &graph, &roadbed);
        zone_whole(&mut book, &graph, &roadbed);
        record_book(&out, "city", &mut book, 40);
    }
}

// Round PF1's record (`docs/parcels.md` 20.32, "Analysis: round PF1"): on the set's book, by
// the game's own calls and timed (release, alone), what a building placed or released costs
// and whether the window rule changes anything for it; a road edit's window; a press, a
// preview move and a release.
//
// The census: every `step`-th free parcel of an open entry built (its world polygon as built
// land beside the set's), the window rule run on its box as `after_built` runs it. `changed`
// counts the parcels for which the window drops or makes a block (so the open blocks from
// nothing differ from those standing, and a recut of the entries under the parcel alone would
// not be the book from nothing); the rest keep every block. With each changed parcel: its home
// entry's class, how far its box lies from a world cell line, and what was dropped and made.
fn pf1_census(name: &str, book: &ParcelBook, step: usize) {
    use crate::simulation::parcels::blocks::ZonedClass;
    use std::time::Instant;
    let (lines, store, open, world) = (book.lines(), book.store(), book.open_blocks(), *book.world());
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
    let mut parcels: Vec<(u64, Vec<Point>)> = Vec::new();
    for (key, _) in open.iter() {
        let Some(entry) = book.free_block(key) else {
            continue;
        };
        for parcel in entry.free_parcels() {
            if let Some(polygon) = book.to_world(key, &parcel.polygon) {
                parcels.push((key, polygon));
            }
        }
    }
    let all = parcels.len();
    let (mut times, mut changed, mut near_line) = (Vec::new(), 0usize, 0usize);
    let mut counts: [Vec<u64>; 6] = Default::default();
    let mut by_class = [[0usize; 2]; 2];
    let (mut shown, mut covered, mut covered_changed) = (0, 0usize, 0usize);
    for (home, polygon) in parcels.into_iter().step_by(step.max(1)) {
        let pb = box_of(&polygon);
        let with = |b: [i64; 4]| -> Vec<Vec<Point>> {
            let mut land = book.built().land_meeting(&world, b);
            if meets(pb, b) {
                land.push(polygon.clone());
            }
            land
        };
        let edit = ZonedEdit {
            built: vec![pb],
            ..ZonedEdit::default()
        };
        let t = Instant::now();
        let done = store.zoned_window(lines, &with, open, &edit);
        times.push(ms(t));
        let c = done.counters;
        for (list, value) in counts.iter_mut().zip([
            c.window_cells,
            c.fall_back_cells,
            c.cells_read,
            c.shapes,
            c.overlay_vertices,
            c.in_scope,
        ]) {
            list.push(value);
        }
        // the distance of the parcel's box from a world cell line; 0 when it lies across one
        let off = |v: i64, axis: usize| (v - world.origin[axis]).rem_euclid(WORLD_CELL_MM);
        let line = (0..2)
            .map(|axis| {
                let (lo, hi) = (off(pb[axis], axis), off(pb[axis + 2], axis));
                if pb[axis + 2] - pb[axis] >= WORLD_CELL_MM || lo > hi {
                    0
                } else {
                    lo.min(WORLD_CELL_MM - hi)
                }
            })
            .min()
            .unwrap_or(0);
        let parted = matches!(open.get(home).map(|e| e.class), Some(ZonedClass::Parted { .. }));
        let differs = !done.drop.is_empty() || !done.make.is_empty();
        by_class[usize::from(parted)][usize::from(differs)] += 1;
        // round PF5 (rule PF1-b): a covered parcel lays no shape, so its window changes nothing
        if store.built_covered(lines, &polygon) {
            covered += 1;
            covered_changed += usize::from(differs);
        }
        if line < 6_000 {
            near_line += 1;
        }
        if differs {
            changed += 1;
            if shown < 6 {
                shown += 1;
                eprintln!(
                    "PF1_CENSUS_CHANGED {name}: parcel at ({}, {}), {} vertices, home {home:016x} ({}), {line} mm from a cell line: {} dropped, {} made new, {} kept; outlines dropped {:?}, made {:?}",
                    polygon[0][0],
                    polygon[0][1],
                    polygon.len(),
                    if parted { "parted" } else { "whole" },
                    done.drop.len(),
                    done.make.len(),
                    done.keep.len(),
                    (done.drop.iter().filter_map(|&k| open.get(k)).map(|e| e.block.input.outline.len())).collect::<Vec<_>>(),
                    (done.make.iter().map(|m| m.block.input.outline.len())).collect::<Vec<_>>()
                );
            }
        }
    }
    let mid = |v: &mut Vec<u64>| {
        v.sort_unstable();
        (v.get(v.len() / 2).copied().unwrap_or(0), v.last().copied().unwrap_or(0))
    };
    times.sort_by(f64::total_cmp);
    let [window, fall_back, read, shapes, vertices, scope] = counts.map(|mut v| mid(&mut v));
    eprintln!(
        "PF1_CENSUS {name}: {} of {all} free parcels of open entries built in turn (every {step}th): the window changed a block for {changed} (whole entries: {} of {}; parted: {} of {}); {covered} covered, of them {covered_changed} changed (rule PF1-b); {near_line} within 6 m of a cell line; the window's call {:.3} ms median, {:.3} worst; median and most: window cells {window:?}, fall-back {fall_back:?}, cells read {read:?}, shapes {shapes:?}, overlay vertices {vertices:?}, in scope {scope:?}",
        times.len(),
        by_class[0][1],
        by_class[0][0] + by_class[0][1],
        by_class[1][1],
        by_class[1][0] + by_class[1][1],
        times.get(times.len() / 2).copied().unwrap_or(0.0),
        times.last().copied().unwrap_or(0.0)
    );
}

// Round PF1's gestures on the set, timed through the book's own calls: up to twelve buildings
// placed on free parcels of open entries and released (`add_built`, `release_built`), beside
// the cut of the parcel's entry alone (the local remake: what the book did for a building
// before `PARCEL-39`, on its block of then); the window of a road edit under the latest
// land-use line (the cells the store marks) with the cut of the blocks it makes new; a press
// on the line (`RestCopy::of`), one preview move erasing it and its release (the line step).
fn pf1_gestures(name: &str, book: &ParcelBook) {
    use crate::nodes::sim::render::paint_mask::rest::{RestCopy, line_box};
    use crate::simulation::parcels::book::BuiltRecord;
    use crate::simulation::parcels::book::free::entry_from_nothing;
    use std::time::Instant;
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
    let med = |v: &mut Vec<f64>| -> String {
        v.sort_by(f64::total_cmp);
        v.get(v.len() / 2)
            .map_or("-".into(), |m| format!("{m:.3} median, {:.3}..{:.3}", v[0], v[v.len() - 1]))
    };
    let world = *book.world();
    let mut parcels: Vec<(u64, Vec<Point>, LandUse)> = Vec::new();
    for (key, _) in book.open_blocks().iter() {
        let Some(entry) = book.free_block(key) else {
            continue;
        };
        for i in 0..entry.cut.free as usize {
            if let (Some(land_use), Some(polygon)) =
                (entry.cut.land_use[i], book.to_world(key, &entry.cut.parcels[i].polygon))
            {
                parcels.push((key, polygon, land_use));
            }
        }
    }
    let every = (parcels.len() / 12).max(1);
    let mut book2 = book.clone_for_test();
    let (mut add, mut release, mut cut, mut window) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut zoned, mut freed, mut covered) = ([0u64; 6], [0u64; 3], 0);
    for (key, polygon, land_use) in parcels.into_iter().step_by(every).take(12) {
        let Some(block) = book2.open_blocks().get(key).map(|e| e.block.clone()) else {
            continue;
        };
        let pb = box_of(&polygon);
        // round PF5 (rule PF1-b): a covered building's placing and release run no window
        covered += usize::from(book2.store().built_covered(book2.lines(), &polygon));
        let before = book2.zoned_counters();
        let build_generation = book2.built().releases(key);
        let t = Instant::now();
        let id = book2.add_built(BuiltRecord {
            polygon,
            land_use,
            build_generation,
        });
        add.push(ms(t));
        let after = book2.zoned_counters();
        for (sum, value) in zoned.iter_mut().zip([
            after.window_cells - before.window_cells,
            after.cells_read - before.cells_read,
            after.made - before.made,
            after.kept - before.kept,
            after.shapes - before.shapes,
            after.overlays - before.overlays,
        ]) {
            *sum += value;
        }
        // the window alone on the book with the building, and the entry's cut alone
        let land = |b: [i64; 4]| book2.built().land_meeting(&world, b);
        let edit = ZonedEdit {
            built: vec![pb],
            ..ZonedEdit::default()
        };
        let t = Instant::now();
        std::hint::black_box(book2.store().zoned_window(book2.lines(), &land, book2.open_blocks(), &edit));
        window.push(ms(t));
        let t = Instant::now();
        std::hint::black_box(entry_from_nothing(book2.lines(), &block, book2.built(), &world));
        cut.push(ms(t));
        let t = Instant::now();
        std::hint::black_box(book2.release_built(id));
        release.push(ms(t));
        let released = book2.zoned_counters();
        for (sum, value) in freed.iter_mut().zip([
            released.window_cells - after.window_cells,
            released.shapes - after.shapes,
            released.overlays - after.overlays,
        ]) {
            *sum += value;
        }
    }
    let n = add.len().max(1) as u64;
    eprintln!(
        "PF1_BUILT {name}: {} buildings on free parcels of open entries: placed {} ms; released {} ms; of the placing, the window's call alone {} ms; the home entry's cut alone (the local remake) {} ms; a placing's window in the mean: {} cells, {} cells read, {} blocks made, {} kept; {covered} covered (rule PF1-b); the book's window counters summed (cells, shapes, overlays): placing ({}, {}, {}), release {freed:?}",
        add.len(),
        med(&mut add),
        med(&mut release),
        med(&mut window),
        med(&mut cut),
        zoned[0] / n,
        zoned[1] / n,
        zoned[2] / n,
        zoned[3] / n,
        zoned[0],
        zoned[4],
        zoned[5]
    );
    let lines = book.lines();
    let Some(line) = (lines.iter())
        .filter(|l| l.value.land_use().is_some())
        .max_by_key(|l| l.id)
    else {
        return;
    };
    // a road edit of the curb under the line: the window on the cells the store marks, and the
    // cut of the blocks it makes new
    let land = |b: [i64; 4]| book.built().land_meeting(&world, b);
    let lb = box_of(&line.points);
    let r = grown(lb, 2 * 60_500 + 1_002);
    let (lo, hi) = (world.cell_of([r[0], r[1]]), world.cell_of([r[2], r[3]]));
    let edit = ZonedEdit {
        cells: (lo.0..=hi.0).flat_map(|i| (lo.1..=hi.1).map(move |j| (i, j))).collect(),
        ..ZonedEdit::default()
    };
    let (mut road, mut road_cut) = (Vec::new(), Vec::new());
    let mut counters = Default::default();
    for _ in 0..7 {
        let t = Instant::now();
        let done = book.store().zoned_window(lines, &land, book.open_blocks(), &edit);
        road.push(ms(t));
        let t = Instant::now();
        for made in &done.make {
            std::hint::black_box(entry_from_nothing(lines, &made.block, book.built(), &world));
        }
        road_cut.push(ms(t));
        counters = (done.counters, done.make.len(), done.drop.len());
    }
    eprintln!(
        "PF1_ROAD {name}: line {}: {} cells marked: the window's call {} ms; the cut of its new blocks {} ms; window {} cells (fall-back {}), {} cells read, {} in scope, {} made ({} kept, {} new), {} dropped",
        line.id,
        edit.cells.len(),
        med(&mut road),
        med(&mut road_cut),
        counters.0.window_cells,
        counters.0.fall_back_cells,
        counters.0.cells_read,
        counters.0.in_scope,
        counters.0.made,
        counters.0.kept,
        counters.1,
        counters.2
    );
    // a press on the line, a preview move erasing it, its release
    let Some(area) = line_box(&line.points) else {
        return;
    };
    let erase = [(LineValue::Erase, line.points.clone())];
    let (mut press, mut moved, mut step_ms, mut copy_lines) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut shape = (0, 0, 0, 0, 0);
    for _ in 0..7 {
        let t = Instant::now();
        let Some(copy) = RestCopy::of(book, area) else {
            return;
        };
        press.push(ms(t));
        let k = copy.copied();
        let plan = copy.index();
        let t = Instant::now();
        let cut = plan.cut(&erase);
        moved.push(ms(t));
        let w = cut.window.unwrap_or_default();
        shape = (k.cells, k.chunk_lists, w.made, w.kept, cut.entries.len());
        // the copy of the lines a move makes before anything else
        let t = Instant::now();
        std::hint::black_box(lines.clone());
        copy_lines.push(ms(t));
        let t = Instant::now();
        let step = book2.write_lines(erase.to_vec()).expect("a valid line");
        step_ms.push(ms(t));
        book2.apply_lines(&step, false);
    }
    eprintln!(
        "PF1_DRAG {name}: line {}: press {} ms; a preview move {} ms (of it the copy of the {} lines {} ms); the release's step {} ms; copied {} cells, {} chunk lists; the move's window made {} blocks ({} kept) and cut {} entries from nothing",
        line.id,
        med(&mut press),
        med(&mut moved),
        lines.iter().count(),
        med(&mut copy_lines),
        med(&mut step_ms),
        shape.0,
        shape.1,
        shape.2,
        shape.3,
        shape.4
    );
}

// Round PF1's record: the census and the gestures on the two towns' copies (`U1_TOWNS`), the
// Kuopio reference save zoned whole and the benchmark city zoned whole (`PARCEL_CITY_ROADS`).
// Run alone, in release, under the locks, with eight workers and with one.
#[test]
#[ignore = "round PF1's record: U1_TOWNS NAME=SAVE=MODS pairs (;), PARCEL_CITY_ROADS the \
            benchmark city's roads, U1_OUT a folder for the packs' cache"]
fn pf1_record() {
    let out = PathBuf::from(std::env::var("U1_OUT").expect("U1_OUT"));
    for town in std::env::var("U1_TOWNS")
        .unwrap_or_default()
        .split(';')
        .filter(|t| !t.is_empty())
    {
        let [name, save, mods] =
            <[&str; 3]>::try_from(town.split('=').collect::<Vec<_>>()).expect("NAME=SAVE=MODS");
        let (entries, _) = load_packs(&[mods.to_string()], &out).unwrap();
        let core = query::load_save(Path::new(save), &entries).unwrap();
        pf1_census(name, &core.parcels, 1);
        pf1_gestures(name, &core.parcels);
    }
    let mut core = crate::nodes::sim::core::street_scene::scene_core();
    core.load_game_internal(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../benchmarks/fixtures/kuopio-terrain/kuopio-terrain-map.sqlite"
    ))
    .expect("the reference save loads");
    zone_whole(&mut core.parcels, &core.region_graph, &core.transit_network.roadbed);
    pf1_census("kuopio", &core.parcels, 1);
    pf1_gestures("kuopio", &core.parcels);
    if let Ok(path) = std::env::var("PARCEL_CITY_ROADS") {
        let city = CityRoads::read(Path::new(&path)).expect("the city's roads");
        let mut graph = city.graph;
        lay_out(&mut graph);
        let mut roadbed = RoadbedSystem::new(512.0);
        roadbed.compile_dirty(&graph);
        let _ = roadbed.take_rebuilt_owners();
        let mut book = ParcelBook::from_roads(city.world, &graph, &roadbed);
        zone_whole(&mut book, &graph, &roadbed);
        pf1_census("city", &book, 20);
        pf1_gestures("city", &book);
    }
}

// Round U4's timed row for the press's copy (`docs/parcels.md` 20.32, "As built: round U4"; owed
// to the coordinator, not run by the round): on the benchmark city zoned whole with houses
// (every zoning over rule 7's bound), the press over the latest land-use line's box, the copy
// by the window rule's reach with every chunk list of it against the press's own (round U4's
// chunk lists; the store's part by pointer since round U4c), and one keep-empty preview move on
// the latest; the copy's counts and what the move asked of it (round U4c), then median and
// worst milliseconds of 21 presses each. Run alone, in release, under the run lock:
// `PARCEL_CITY_ROADS=$ARTIFACTS/city30k.roads $TEST_BINARY --ignored --exact
// nodes::sim::game_cli::tests::zoned_record::press_copy_record --nocapture`.
#[test]
#[ignore = "release record: reads the 30k benchmark city's roads (PARCEL_CITY_ROADS)"]
fn press_copy_record() {
    use crate::nodes::sim::render::paint_mask::rest::{RestCopy, line_box};
    use std::time::Instant;
    let path = std::env::var("PARCEL_CITY_ROADS").expect("PARCEL_CITY_ROADS names the roads");
    let city = CityRoads::read(Path::new(&path)).expect("the city's roads");
    let mut graph = city.graph;
    lay_out(&mut graph);
    let mut roadbed = RoadbedSystem::new(512.0);
    roadbed.compile_dirty(&graph);
    let _ = roadbed.take_rebuilt_owners();
    let mut book = ParcelBook::from_roads(city.world, &graph, &roadbed);
    zone_whole(&mut book, &graph, &roadbed);
    let line = (book.lines().iter())
        .filter(|l| l.value.land_use().is_some())
        .last()
        .expect("a land-use line")
        .clone();
    let area = line_box(&line.points).expect("the line's box");
    let stroke = [(LineValue::KeepEmpty, line.points.clone())];
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
    for (label, fixed) in [("reach, every chunk list", true), ("the press", false)] {
        let (mut press, mut moved) = (Vec::new(), Vec::new());
        for i in 0..21 {
            let t = Instant::now();
            let copy = if fixed {
                RestCopy::of_fixed(&book, area)
            } else {
                RestCopy::of(&book, area)
            }
            .expect("a copy");
            press.push(ms(t));
            let k = copy.copied();
            let plan = copy.index();
            let t = Instant::now();
            std::hint::black_box(plan.cut(&stroke));
            moved.push(ms(t));
            if i == 0 {
                // the copy's size and what the move asked of it, in one unit (round U4c)
                let [asked, asked_curb, asked_rings] = plan.asked(&stroke);
                eprintln!(
                    "U4C_PRESS_COUNTS {label}: {} cells by pointer ({} with curb, {} with rings), {} open entries, {} chunk lists ({} parcels), {} built; the move asked {asked} cells ({asked_curb} with curb, {asked_rings} with rings)",
                    k.cells, k.curb_cells, k.ring_cells, k.entries, k.chunk_lists, k.chunk_parcels, k.built
                );
            }
        }
        for v in [&mut press, &mut moved] {
            v.sort_by(f64::total_cmp);
        }
        eprintln!(
            "U4_PRESS_TIMED {label}: press median {:.2} ms, worst {:.2} ms; move median {:.2} ms, worst {:.2} ms",
            press[10], press[20], moved[10], moved[20]
        );
    }
}

// Round UN2's record (`PARCEL-42`, `docs/parcels.md` 20.33, "As built: round UN2"), by counts,
// no timing: on each of the user's towns (`U1_TOWNS` NAME=SAVE=MODS pairs) with every building
// removed, growth's industrial scan hour after hour as the zone slot asks it, its candidates
// executed in order, until an hour places nothing: per hour the industry candidates offered,
// the free parcels scanned, the assets tried and poses placed, the lots asked and posed on a
// lot, the joined plots walked; and the factories placed and the lots cut. Run by hand:
// `U1_TOWNS=... $TEST_BINARY --ignored --exact
// nodes::sim::game_cli::tests::zoned_record::industry_hour_record --nocapture`.
#[test]
#[ignore = "round UN2's record: U1_TOWNS NAME=SAVE=MODS pairs (;)"]
fn industry_hour_record() {
    use crate::simulation::buildings::allocator::{BuildingSiteEnvironment, ScanCounts};
    use crate::simulation::zoning::ZoneType;
    let out = super::scratch("industry_hour");
    for town in std::env::var("U1_TOWNS")
        .unwrap_or_default()
        .split(';')
        .filter(|t| !t.is_empty())
    {
        let [name, save, mods] =
            <[&str; 3]>::try_from(town.split('=').collect::<Vec<_>>()).expect("NAME=SAVE=MODS");
        let (entries, _) = load_packs(&[mods.to_string()], &out).unwrap();
        let mut core = query::load_save(Path::new(save), &entries).unwrap();
        // the stage's `free_lots`
        while let Some(last) = core.allocator.buildings.len().checked_sub(1) {
            assert!(core.bulldoze_building(last), "building {last} bulldozes");
        }
        // the removals free their built parcels at the book's next adoption (`docs/parcels.md`
        // 19.2; the cell lots' plan before `PARCEL-12` round p12-P1-7)
        core.adopt_book_and_seal_take();
        core.build_snapshot();
        let mut hours = Vec::new();
        for _ in 0..16 {
            core.adopt_book_and_seal_take();
            let catalog = core.demand.shared_runtime_catalog();
            let assets =
                (core.allocator).collect_spawn_asset_candidates_by_profile(&core.zone_profiles, &catalog);
            ScanCounts::start();
            let found = core.allocator.collect_demand_spawn_candidates_from_assets(
                core.config.zone_cell_m,
                &core.zone_profiles,
                &core.region_graph,
                &catalog,
                &[],
                BuildingSiteEnvironment {
                    road_surface: &core.transit_network.roadbed,
                    terrain: &core.heightmap,
                    parcels: Some(&core.parcels),
                },
                &assets,
                Some(ZoneType::Industrial),
            );
            let counts = ScanCounts::stop();
            let lots = core.parcels.land_counters().lots;
            let mut placed = 0;
            for candidate in &found.industrial {
                core.adopt_book_and_seal_take();
                let result = core.allocator.execute_parcel_spawn(
                    &mut core.parcels,
                    &candidate.action,
                    Some(candidate.action.parcel_id.raw()),
                    core.config.zone_cell_m,
                    &core.zone_profiles,
                    &core.region_graph,
                    &core.transit_network.roadbed,
                    &core.heightmap,
                    core.demand.runtime_catalog(),
                    core.demand.runtime_tuning(),
                );
                if let Ok(idx) = result {
                    core.rebuild_building_entrances_internal();
                    core.prepare_site_queries();
                    core.publish_pending_building_site_changes();
                    core.complete_construction_site(idx);
                    placed += 1;
                }
            }
            let cut = core.parcels.land_counters().lots - lots;
            hours.push(format!(
                "[offered {}, parcels {}, assets {}, poses {}, lots asked {} (posed {}), joined {}; placed {placed}, lots cut {cut}]",
                found.industrial.len(),
                counts.parcels,
                counts.assets,
                counts.poses,
                counts.lots,
                counts.on_lots,
                counts.joined,
            ));
            if placed == 0 {
                break;
            }
        }
        core.adopt_book_and_seal_take();
        eprintln!("UN2_HOURS {name}: {} hours: {}", hours.len(), hours.join(" "));
    }
}
