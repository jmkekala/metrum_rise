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
// split), a block fill of an unpainted block, a stroke along a road side, a spot that changes no
// majority (the same polygons, new land uses) and an erasing fill; each previewed at rest equals
// the book after its commit.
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
