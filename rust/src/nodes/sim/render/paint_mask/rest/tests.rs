// SPDX-License-Identifier: GPL-3.0-or-later

//! The rest preview (round X1, bar X1-1, Rust side): what is previewed at rest is what the commit
//! gives. For each gesture the preview's parcels, cut off the core from the copies the plan made,
//! equal the parcels the drawing reads from the book after the gesture's commit, polygon for
//! polygon with their looks and land uses, in every render chunk the preview draws; every other
//! chunk's parcels are unchanged by the commit, so drawing the preview's chunks alone loses
//! nothing.

use super::super::tests::{TOWN_CHUNKS, fill, grid_town};
use super::*;
use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::paint::PaintGesture;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::paint::{Paint, PaintTool};
use std::collections::BTreeMap;

// A chunk's parcels as comparable values: the blocks drawn, then each polygon's points in
// millimetres with its look and land use.
type Drawn = (Vec<(u64, u32)>, u32, Vec<(Vec<[i64; 2]>, u8, u8)>);

fn as_drawn(parcels: &ChunkParcels) -> Drawn {
    let polygons = (0..parcels.starts.len())
        .map(|i| {
            let mm = (parcels.polygon(i).iter()).map(|p| {
                [
                    (p[0] * 1000.0).round() as i64,
                    (p[1] * 1000.0).round() as i64,
                ]
            });
            (mm.collect(), parcels.looks[i] as u8, parcels.land_uses[i])
        })
        .collect();
    (parcels.blocks.clone(), parcels.built_first, polygons)
}

fn drawn(core: &SimCore, chunk: [i32; 2]) -> Drawn {
    let mut parcels = ChunkParcels::default();
    parcels_in_chunk(&core.parcels, chunk, &mut parcels);
    as_drawn(&parcels)
}

fn mm((x, z): (f32, f32)) -> Point {
    [(x * 1000.0).round() as i64, (z * 1000.0).round() as i64]
}

// What one gesture showed and gave: the rest preview's chunks, and every town chunk's parcels
// before and after the commit.
struct Outcome {
    previewed: Vec<([i32; 2], Drawn)>,
    touched: usize,
    before: Vec<Drawn>,
    after: Vec<Drawn>,
}

// Drives a gesture through the game's paint gesture to its last sample, previews it at rest as
// the bridge does (the plan from the adopted book, then the cut), commits it, and holds the
// preview against the book after the commit: each previewed chunk equals its parcels after the
// commit, and every other town chunk is unchanged.
fn rest_then_commit(
    core: &mut SimCore,
    tool: PaintTool,
    value: Paint,
    samples: &[(f32, f32)],
) -> Outcome {
    let mut gesture = PaintGesture::default();
    gesture.begin(core, tool, value, mm(samples[0]));
    for &at in &samples[1..] {
        gesture.move_to(core, mm(at));
    }
    let changes = gesture.preview().to_vec();
    assert!(!changes.is_empty(), "the gesture changes paint");
    let before: Vec<Drawn> = TOWN_CHUNKS.iter().map(|&c| drawn(core, c)).collect();
    let texels = texel_box(&changes).expect("changes");
    let mut plan = RestPlan::of(&core.parcels, changes, texels).expect("blocks near the changes");
    let cut = plan.cut();
    assert!(gesture.commit(core).is_some_and(|n| n > 0), "committed");
    let after: Vec<Drawn> = TOWN_CHUNKS.iter().map(|&c| drawn(core, c)).collect();
    let previewed: Vec<([i32; 2], Drawn)> = (cut.chunks.iter())
        .map(|rest| (rest.chunk, as_drawn(&rest.parcels)))
        .collect();
    for (i, &chunk) in TOWN_CHUNKS.iter().enumerate() {
        match previewed.iter().find(|(c, _)| *c == chunk) {
            Some((_, shown)) => assert_eq!(
                shown, &after[i],
                "chunk {chunk:?}: previewed at rest as the commit cuts it"
            ),
            None => assert_eq!(
                before[i], after[i],
                "chunk {chunk:?}: not previewed, unchanged by the commit"
            ),
        }
    }
    Outcome {
        previewed,
        touched: cut.touched,
        before,
        after,
    }
}

fn polygons(drawn: &Drawn) -> Vec<&Vec<[i64; 2]>> {
    drawn.2.iter().map(|p| &p.0).collect()
}

fn land_uses(drawn: &Drawn) -> Vec<u8> {
    drawn.2.iter().map(|p| p.2).collect()
}

// X1-1: a brush drag that changes a block's majority (houses to industry, the strips to the box
// split), a block fill of an unpainted block, a stroke along a road side, a brush in a block with a
// building's taken land, a spot that changes no majority (the same polygons, new land uses) and an
// erasing fill; each previewed at rest equals the book after its commit.
#[test]
fn the_parcels_previewed_at_rest_are_those_the_commit_gives() {
    let mut core = grid_town();
    fill(&mut core, LandUse::ResidentialLow, -100.0, -100.0);
    fill(&mut core, LandUse::ResidentialLow, 100.0, 100.0);
    let houses = TOWN_CHUNKS.iter().position(|&c| c == [-1, -1]).unwrap();
    let north_east = TOWN_CHUNKS.iter().position(|&c| c == [0, 0]).unwrap();

    // a 45 m brush of industry along the south-west block's middle: its majority turns
    let industry = Paint::Land(LandUse::IndustrialLow);
    let brush = PaintTool::Brush { radius: 45_000 };
    let turned = rest_then_commit(
        &mut core,
        brush,
        industry,
        &[(-130.0, -100.0), (-100.0, -100.0), (-70.0, -100.0)],
    );
    assert!(turned.touched >= 1);
    assert!(turned.previewed.iter().any(|(c, _)| *c == [-1, -1]));
    assert_ne!(
        polygons(&turned.before[houses]),
        polygons(&turned.after[houses]),
        "the majority turned: the block is cut again by the other profile"
    );
    assert!(land_uses(&turned.after[houses]).contains(&LandUse::IndustrialLow.id()));

    // a block fill of the unpainted middle block: new parcels where there were none
    let filled = rest_then_commit(
        &mut core,
        PaintTool::Fill,
        Paint::Land(LandUse::CommercialLow),
        &[(0.0, 0.0)],
    );
    assert_eq!(filled.touched, 1);
    let more = |o: &Outcome| -> usize {
        let count = |d: &Vec<Drawn>| d.iter().map(|d| d.2.len()).sum::<usize>();
        count(&o.after) - count(&o.before)
    };
    assert!(more(&filled) > 0, "the fill's parcels are previewed");

    // a stroke along the west block's south curb (the z = -50 street's north side)
    let stroked = rest_then_commit(
        &mut core,
        PaintTool::Stroke,
        Paint::Land(LandUse::ResidentialMedium),
        &[(-135.0, -40.0), (-110.0, -40.0), (-65.0, -40.0)],
    );
    assert!(stroked.touched >= 1);
    assert!(more(&stroked) > 0, "the stroke's band zones a block");

    // a building's land in the north-east houses (taken land, as a lot's building holds it), and
    // one in the same world cell outside every block the next gestures touch: the preview's copy
    // of the built land holds the first, not the second, and cuts as the cache does
    let square = |x: i64, z: i64| {
        vec![vec![
            [x, z],
            [x + 12_000, z],
            [x + 12_000, z + 12_000],
            [x, z + 12_000],
        ]]
    };
    core.parcels.set_taken_land(1, square(120_000, 120_000));
    core.parcels.set_taken_land(2, square(300_000, 300_000));
    let taken = rest_then_commit(
        &mut core,
        PaintTool::Brush { radius: 30_000 },
        Paint::Land(LandUse::ResidentialMedium),
        &[(110.0, 100.0)],
    );
    assert!(taken.previewed.iter().any(|(c, _)| *c == [0, 0]));

    // a spot of another land use on the building rectangle's centre of a north-east house parcel:
    // no majority changes, the same polygons with new land uses
    let centre = (core.parcels.painted_blocks())
        .flat_map(|(_, entry)| entry.cut.centres.iter().flatten().copied())
        .map(|t| core.parcels.raster().centre(t))
        .find(|p| p[0] > 50_000 && p[1] > 50_000)
        .expect("a north-east house parcel");
    let spot = rest_then_commit(
        &mut core,
        PaintTool::Brush { radius: 6_000 },
        Paint::Land(LandUse::ResidentialMedium),
        &[(centre[0] as f32 / 1000.0, centre[1] as f32 / 1000.0)],
    );
    assert_eq!(
        polygons(&spot.before[north_east]),
        polygons(&spot.after[north_east]),
        "no majority changed: the same polygons"
    );
    assert_ne!(
        land_uses(&spot.before[north_east]),
        land_uses(&spot.after[north_east]),
        "the spot's parcels take its land use"
    );

    // erasing the middle block: its parcels go in the preview as in the commit
    let erased = rest_then_commit(&mut core, PaintTool::Fill, Paint::None, &[(0.0, 0.0)]);
    let fewer = |o: &Outcome| -> usize {
        let count = |d: &Vec<Drawn>| d.iter().map(|d| d.2.len()).sum::<usize>();
        count(&o.before) - count(&o.after)
    };
    assert!(fewer(&erased) > 0);
}

// A change on road land alone touches no block: the plan may find the blocks near its box, but
// none is counted again, and no chunk is previewed.
#[test]
fn a_preview_that_touches_no_block_draws_nothing() {
    let mut core = grid_town();
    fill(&mut core, LandUse::ResidentialLow, -100.0, -100.0);
    // one texel on the middle of the junction at (-50, -50), road land
    let raster = core.parcels.raster();
    let texel = raster.texel_at(mm((-50.0, -50.0))).unwrap();
    let changes = vec![TexelChange {
        texel,
        old: raster.get(texel),
        new: Paint::Park,
    }];
    let texels = texel_box(&changes).unwrap();
    let cut = RestPlan::of(&core.parcels, changes, texels).map(|mut plan| plan.cut());
    assert!(cut.is_none_or(|cut| cut.touched == 0 && cut.chunks.is_empty()));
}

// Bar X1-2, the release record (`docs/parcels.md` 19.27): the benchmark city (`PopulatedCity`,
// 30,000 residents, its book made from its roads as a load makes it), every block filled with
// houses; then four rests through the game's paint gesture: a 20 m spot of industry in the closed
// block nearest the city's middle (one block), a 100 m press there (the most one stamp touches: the
// roads hold the brush to its block), round T1's 600 m drag of a 100 m brush through that block's
// middle row, 3 m a frame, and the same drag across the streets (every block it crossed, the most
// of the four). And the reason line's read on the central block's free parcels. For each, 21
// samples: the plan (what
// the core is held for), the cut off the core and the laying on the background pool (the job),
// with the chunks and vertices uploaded. Run alone, in release.
#[test]
#[ignore = "release record: builds the 30k benchmark city"]
fn rest_preview_record_on_the_benchmark_city() {
    use crate::nodes::sim::core::PopulatedCity;
    use crate::simulation::parcels::blocks::BlockLand;
    use crate::simulation::parcels::book::ParcelBook;
    use crate::simulation::parcels::paint::{ScanScratch, fill_changes};
    use std::time::Instant;
    let start = Instant::now();
    let (mut core, _) = PopulatedCity::build(30_000).into_core();
    core.adopt_pending_cell_lots();
    let world = *core.parcels.world();
    core.parcels = ParcelBook::from_roads(world, &core.region_graph, &core.transit_network.roadbed);
    core.prepare_site_queries();
    let blocks: Vec<RoadBlock> = core.parcels.store().road_blocks().blocks;
    let refs: Vec<&RoadBlock> = blocks.iter().collect();
    let (mut scan, mut out, mut all) = (ScanScratch::default(), Vec::new(), Vec::new());
    for block in &blocks {
        let Some(local) = super::super::tests::inside(&block.input.outline) else {
            continue;
        };
        let at = [local[0] + block.origin[0], local[1] + block.origin[1]];
        let value = Paint::Land(LandUse::ResidentialLow);
        fill_changes(core.parcels.raster(), &refs, at, value, &mut scan, &mut out);
        for c in &out {
            core.parcels.raster_mut().set(c.texel, c.new);
        }
        all.extend_from_slice(&out);
    }
    core.parcels.note_paint(&all);
    eprintln!(
        "X1 record: city built and painted in {:.1} s, {} blocks",
        start.elapsed().as_secs_f64(),
        blocks.len()
    );
    // the closed block nearest the city's middle, as round T1's record picks it
    let [lo, hi] = (blocks.iter())
        .filter(|b| b.land == BlockLand::Closed)
        .map(|b| {
            let b = block_box(b);
            [[b[0], b[1]], [b[2], b[3]]]
        })
        .min_by_key(|[lo, hi]| ((lo[0] + hi[0]) / 2).abs() + ((lo[1] + hi[1]) / 2).abs())
        .expect("a closed block");
    let middle = [(lo[0] + hi[0]) / 2, (lo[1] + hi[1]) / 2];
    let across: Vec<Point> = (0..=200)
        .map(|k| [-300_000 + 3_000 * k, middle[1]])
        .collect();
    let down: Vec<Point> = (0..=200)
        .map(|k| [middle[0], middle[1] - 300_000 + 3_000 * k])
        .collect();
    // the reason line's read (round X1, step 3): the zoned free parcels of the central block's
    // entry, at their rectangles' centres; what the core is held for once a rest. The adoption
    // first, as a frame makes it before a rest: it tells the book the buildings' land, which
    // cuts the painted blocks again round them.
    let start = Instant::now();
    core.adopt_pending_cell_lots();
    core.prepare_cell_lots_internal();
    eprintln!(
        "X1 record: the painted city adopted in {:.1} ms (setup)",
        start.elapsed().as_secs_f64() * 1000.0
    );
    let centres: Vec<Point> = (core.parcels.painted_blocks())
        .filter(|(_, entry)| entry.cut.free > 0)
        .flat_map(|(_, entry)| entry.cut.centres[..entry.cut.free as usize].to_vec())
        .flatten()
        .map(|t| core.parcels.raster().centre(t))
        .filter(|p| p[0] >= lo[0] && p[0] <= hi[0] && p[1] >= lo[1] && p[1] <= hi[1])
        .collect();
    assert!(!centres.is_empty(), "free parcels in the central block");
    let mut reasons: Vec<f64> = Vec::new();
    let (mut found, mut refused) = (0, 0);
    for &at in centres.iter().cycle().take(21.max(centres.len())) {
        let t = Instant::now();
        let empty = core.empty_parcel_at(at);
        reasons.push(t.elapsed().as_secs_f64() * 1000.0);
        found += usize::from(empty.is_some());
        refused += usize::from(empty.is_some_and(|e| e.refusal.is_some()));
    }
    reasons.sort_by(f64::total_cmp);
    eprintln!(
        "X1 record the reason line's read, under the core: {} parcels of the central block, \
         {found} found, {refused} refused, median {:.3} ms, worst {:.3} ms, {} samples",
        centres.len(),
        reasons[reasons.len() / 2],
        reasons[reasons.len() - 1],
        reasons.len()
    );
    let queries = super::super::tests::published(&mut core);
    let industry = Paint::Land(LandUse::IndustrialLow);
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
    for (name, radius, samples) in [
        ("a 20 m spot", 20_000, vec![middle]),
        ("a 100 m press", 100_000, vec![middle]),
        ("a 100 m drag of 600 m", 100_000, across),
        ("a 100 m drag of 600 m across the streets", 100_000, down),
    ] {
        let mut gesture = PaintGesture::default();
        gesture.begin(&mut core, PaintTool::Brush { radius }, industry, samples[0]);
        for &at in &samples[1..] {
            gesture.move_to(&mut core, at);
        }
        let changes = gesture.preview().to_vec();
        gesture.cancel();
        let mut times: BTreeMap<&str, Vec<f64>> = BTreeMap::new();
        let (mut touched, mut chunks, mut vertices) = (0, 0, 0);
        for _ in 0..21 {
            let t = Instant::now();
            let texels = texel_box(&changes).expect("changes");
            let copied = changes.clone();
            times
                .entry("box and copy, before the core")
                .or_default()
                .push(ms(t));
            let t = Instant::now();
            let mut plan = RestPlan::of(&core.parcels, copied, texels).expect("blocks");
            times.entry("plan, under the core").or_default().push(ms(t));
            for (part, at) in ["blocks", "raster", "built land", "standing parcels"]
                .into_iter()
                .zip(plan.parts_ms)
            {
                times.entry(part).or_default().push(at);
            }
            let t = Instant::now();
            let cut = crate::thread_pools::install_background(|| plan.cut());
            times.entry("cut, off the core").or_default().push(ms(t));
            touched = cut.touched;
            chunks = cut.chunks.len();
            let t = Instant::now();
            let meshes: Vec<OutlineMesh> = crate::thread_pools::install_background(|| {
                (cut.chunks.into_iter())
                    .map(|chunk| chunk.lay(&queries, 0.15))
                    .collect()
            });
            times.entry("lay, off the core").or_default().push(ms(t));
            vertices = meshes.iter().map(|m| m.vertices.len()).sum::<usize>();
        }
        eprintln!(
            "X1 record {name}: {} texels, {touched} blocks touched, {chunks} chunks uploaded, \
             {vertices} outline vertices ({:.0} kB)",
            changes.len(),
            vertices as f64 * 38.0 / 1000.0
        );
        for (row, mut values) in times {
            values.sort_by(f64::total_cmp);
            eprintln!(
                "X1 record {name} {row}: median {:.3} ms, worst {:.3} ms, {} samples",
                values[values.len() / 2],
                values[values.len() - 1],
                values.len()
            );
        }
    }
}
