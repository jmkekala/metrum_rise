// SPDX-License-Identifier: GPL-3.0-or-later

//! The paint tool in the running game (`PARCEL-09` part 2, round T1, `docs/parcels.md` section
//! 19.14): preview equals commit at the core (T1-1), undo and redo on the shared stack among
//! road and cell edits (T1-2), the book told exactly the changed texels (T1-3), a cancelled or
//! stale gesture, a load; and the release record of the pointer's cost on the benchmark city
//! (T1-5).

use super::PaintGesture;
use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::core::street_scene::{add_street, blank_world};
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::paint::{CHUNK_TEXELS, Paint, PaintRaster, PaintTool, TexelChange};
use crate::simulation::parcels::types::Point;
use crate::simulation::zoning::cells::CellSelectionShape;
use crate::simulation::zoning::{ZoneDensity, ZoneType};
use glam::DVec2;
use godot::prelude::Vector2;
use std::collections::BTreeMap;
use std::sync::Mutex;

// Every list of changes the game told the book, in order, by the core told
// (`SimCore::tell_book_of_paint`): an undo tells it from a pool worker, so not a thread's own.
pub(super) static TOLD: Mutex<BTreeMap<usize, Vec<Vec<TexelChange>>>> = Mutex::new(BTreeMap::new());

// The core's key in `TOLD`: its address, which a test's core keeps.
pub(super) fn key(core: &SimCore) -> usize {
    core as *const SimCore as usize
}

fn told(core: &SimCore) -> Vec<Vec<TexelChange>> {
    let mut told = TOLD.lock().unwrap();
    told.remove(&key(core)).unwrap_or_default()
}

fn mm(x: f64, z: f64) -> Point {
    [(x * 1000.0).round() as i64, (z * 1000.0).round() as i64]
}

// A town of four closed blocks in a blank 512 m world: streets at x = -120, 0, 120 and
// z = -100, 0, 100, drawn through the game's commit; the player's edits record undo.
fn town() -> SimCore {
    let mut core = blank_world(|_| {});
    for z in [-100.0, 0.0, 100.0] {
        add_street(
            &mut core,
            &[Vector2::new(-120.0, z), Vector2::new(120.0, z)],
        )
        .unwrap();
    }
    for x in [-120.0, 0.0, 120.0] {
        add_street(
            &mut core,
            &[Vector2::new(x, -100.0), Vector2::new(x, 100.0)],
        )
        .unwrap();
    }
    core.benchmark_mode = false;
    // the last commit's job: adopted outside the pools, as the frame adopts it
    core.adopt_pending_cell_lots();
    core
}

fn raster(core: &mut SimCore) -> &PaintRaster {
    core.adopt_pending_cell_lots();
    core.parcels.raster()
}

// The texels whose values differ between two rasters, ascending by row then column, as changes
// from `a` to `b`. `O(chunks x 65,536 log chunks)`: for the small test town.
fn diff(a: &PaintRaster, b: &PaintRaster) -> Vec<TexelChange> {
    let mut chunks: Vec<_> = a.chunks().chain(b.chunks()).collect();
    chunks.sort_unstable();
    chunks.dedup();
    let mut out = Vec::new();
    for (x, z) in chunks {
        let lo = [x * CHUNK_TEXELS, z * CHUNK_TEXELS];
        let hi = [lo[0] + CHUNK_TEXELS - 1, lo[1] + CHUNK_TEXELS - 1];
        a.scan(lo, hi, |texel, old| {
            let new = b.get(texel);
            if new != old {
                out.push(TexelChange { texel, old, new });
            }
        });
    }
    out.sort_unstable_by_key(|c| (c.texel[1], c.texel[0]));
    out
}

fn sorted(changes: &[TexelChange]) -> Vec<TexelChange> {
    let mut out = changes.to_vec();
    out.sort_unstable_by_key(|c| (c.texel[1], c.texel[0]));
    out
}

fn reversed(changes: &[TexelChange]) -> Vec<TexelChange> {
    (changes.iter().rev())
        .map(|c| TexelChange {
            texel: c.texel,
            old: c.new,
            new: c.old,
        })
        .collect()
}

const fn land(u: LandUse) -> Paint {
    Paint::Land(u)
}

// One gesture: the tool, the value and the pointer's samples (the first is the press).
struct Gesture {
    tool: PaintTool,
    value: Paint,
    samples: Vec<(f64, f64)>,
}

fn brush(radius_m: i64, value: Paint, samples: &[(f64, f64)]) -> Gesture {
    Gesture {
        tool: PaintTool::Brush {
            radius: radius_m * 1000,
        },
        value,
        samples: samples.to_vec(),
    }
}

fn fill(value: Paint, at: (f64, f64)) -> Gesture {
    Gesture {
        tool: PaintTool::Fill,
        value,
        samples: vec![at],
    }
}

fn stroke(value: Paint, samples: &[(f64, f64)]) -> Gesture {
    Gesture {
        tool: PaintTool::Stroke,
        value,
        samples: samples.to_vec(),
    }
}

// Twenty gestures over the town (blocks centred at x = +-60, z = +-50): brushes of several
// radii across streets and blocks, fills, strokes along curbs, erasing and the two values that
// zone nothing; a fill and a stroke pressed on the middle junction and an erasing brush whose
// cursor stays on it change nothing.
fn twenty() -> Vec<Gesture> {
    use LandUse::*;
    vec![
        fill(land(ResidentialLow), (-60.3, -50.3)),
        brush(
            20,
            land(CommercialLow),
            &[(-80.3, -60.3), (-20.7, -40.1), (40.2, -30.9)],
        ),
        stroke(
            land(ResidentialMedium),
            &[(60.3, -88.3), (80.1, -88.0), (100.6, -87.2)],
        ),
        brush(5, Paint::KeepEmpty, &[(-55.1, -45.1), (-45.1, -45.1)]),
        fill(land(IndustrialLow), (60.3, 50.3)),
        brush(100, land(ResidentialHigh), &[(-60.3, 50.3), (-50.3, 60.3)]),
        fill(land(CommercialMedium), (-60.3, -50.3)),
        brush(
            12,
            Paint::None,
            &[(-100.3, 40.3), (-20.3, 70.3), (80.3, 30.3)],
        ),
        stroke(Paint::Park, &[(-112.0, -50.3), (-112.0, -20.3)]),
        fill(Paint::None, (60.3, -50.3)),
        brush(
            30,
            land(IndustrialHigh),
            &[(-140.3, -120.3), (140.3, 120.3)],
        ),
        fill(land(ResidentialLow), (0.0, 0.0)),
        stroke(
            land(CommercialHigh),
            &[(100.3, 88.3), (60.3, 90.3), (20.3, 92.3)],
        ),
        brush(8, land(IndustrialMedium), &[(-55.3, -45.3)]),
        fill(land(CommercialLow), (-60.3, 50.3)),
        brush(
            40,
            Paint::Park,
            &[(-100.3, 20.3), (-99.0, 21.0), (-98.0, 22.0)],
        ),
        stroke(Paint::KeepEmpty, &[(0.0, 0.0), (50.0, 0.0)]),
        brush(64, Paint::None, &[(0.3, 0.3)]),
        fill(land(ResidentialMedium), (60.3, 50.3)),
        stroke(
            land(IndustrialLow),
            &[(112.0, 50.0), (112.0, 20.0), (112.0, 80.0)],
        ),
    ]
}

// Runs a gesture to its last sample and returns the preview the last call gave.
fn drive(gesture: &mut PaintGesture, core: &mut SimCore, g: &Gesture) -> Vec<TexelChange> {
    let (x, z) = g.samples[0];
    let mut preview = gesture.begin(core, g.tool, g.value, mm(x, z)).to_vec();
    for &(x, z) in &g.samples[1..] {
        preview = gesture.move_to(core, mm(x, z)).to_vec();
    }
    preview
}

// The road and cell edits put between the gestures on the shared stack, by the gesture they
// follow: a street through the south-west block at x = -90, a cell brush along the north street, a street
// out of the town to the east, a cell erase.
fn edit_after(core: &mut SimCore, index: usize) -> bool {
    let cell_brush = |core: &mut SimCore, profile: u16, z: f64| {
        let preview = core.preview_cell_selection_internal(
            CellSelectionShape::Brush { radius_m: 6.0 },
            &[DVec2::new(-100.0, z), DVec2::new(100.0, z)],
        );
        assert!(
            core.apply_cell_selection_internal(&preview, profile),
            "the cell brush along z = {z} paints"
        );
    };
    match index {
        2 => add_street(
            core,
            &[Vector2::new(-90.0, -100.0), Vector2::new(-90.0, 0.0)],
        )
        .unwrap(),
        6 => {
            let profile = (core.zoning.profiles)
                .runtime_id_for_zone_density(ZoneType::Residential, ZoneDensity::Low)
                .expect("a residential profile");
            cell_brush(core, profile, 110.0);
        }
        11 => add_street(core, &[Vector2::new(120.0, 0.0), Vector2::new(200.0, 0.0)]).unwrap(),
        15 => cell_brush(core, 0, 110.0),
        _ => return false,
    }
    core.adopt_pending_cell_lots();
    true
}

// T1-1, T1-2, T1-3: each gesture's last preview is what the commit writes, the raster's only
// change, and what the book is told; undo and redo of it through the game's own calls restore
// the raster's hash and tell the book the changes the other way round, then the same again; the
// steps keep their place among road and cell edits on the one stack, and undoing all of it
// passes back through every hash in order.
#[test]
fn the_paint_commits_its_preview_and_undoes_on_the_shared_stack() {
    let mut core = town();
    let mut gesture = PaintGesture::default();
    told(&core);
    // the raster's hash before each record pushed on the stack, oldest first
    let mut before_records = Vec::new();
    let mut steps = 0;
    for (index, g) in twenty().iter().enumerate() {
        let before = raster(&mut core).clone();
        let notes = core.parcels.counters().paint_notes;
        let records = core.undo_stack.len();
        let preview = drive(&mut gesture, &mut core, g);
        assert_eq!(
            gesture.commit(&mut core),
            Some(preview.len()),
            "gesture {index}"
        );
        assert!(!gesture.is_active());
        let after = raster(&mut core).clone();
        // the commit wrote exactly the preview: every texel that changed, and nothing else
        assert_eq!(diff(&before, &after), sorted(&preview), "gesture {index}");
        if preview.is_empty() {
            assert_eq!(core.undo_stack.len(), records, "gesture {index}: no step");
            assert!(told(&core).is_empty(), "gesture {index}: nothing told");
            assert_eq!(core.parcels.counters().paint_notes, notes);
            continue;
        }
        steps += 1;
        assert_eq!(
            told(&core),
            std::slice::from_ref(&preview),
            "gesture {index}: the commit told"
        );
        assert_eq!(core.parcels.counters().paint_notes, notes + 1);
        assert_eq!(core.undo_stack.len(), records + 1);
        // undo and redo through the simulation thread's own calls
        assert!(core.undo_action_internal(), "undo of gesture {index}");
        assert_eq!(raster(&mut core).hash(), before.hash(), "undo of {index}");
        assert_eq!(
            told(&core),
            [reversed(&preview)],
            "undo of gesture {index}: told"
        );
        assert_eq!(core.undo_stack.len(), records);
        assert!(core.redo_terrain_action_internal(), "redo of {index}");
        assert_eq!(raster(&mut core).hash(), after.hash(), "redo of {index}");
        assert_eq!(
            told(&core),
            std::slice::from_ref(&preview),
            "redo of gesture {index}: told"
        );
        assert_eq!(core.parcels.counters().paint_notes, notes + 3);
        assert!(!core.redo_terrain_action_internal(), "nothing more to redo");
        before_records.push(before.hash());
        if edit_after(&mut core, index) {
            before_records.push(after.hash());
            assert!(
                told(&core).is_empty(),
                "a road or cell edit tells the paint nothing"
            );
        }
    }
    assert_eq!(
        steps, 17,
        "three gestures on the middle junction change nothing"
    );
    // Every record back, newest first, through the same hashes: the paint's steps kept their
    // place among the road and cell edits.
    let records = core.undo_stack.len();
    assert_eq!(records, before_records.len(), "nothing fell off the stack");
    for (back, want) in before_records.iter().rev().enumerate() {
        assert!(core.undo_action_internal(), "undo {back}");
        core.finalize_network_render_products();
        assert_eq!(raster(&mut core).hash(), *want, "undo {back}");
    }
    assert!(!core.undo_action_internal());
    assert_eq!(raster(&mut core).chunks().count(), 0, "the town unpainted");
}

// T1-3: a cancelled gesture writes nothing, tells the book nothing and leaves no step.
#[test]
fn a_cancelled_gesture_changes_nothing() {
    let mut core = town();
    let mut gesture = PaintGesture::default();
    told(&core);
    let (counters, records, hash) = (
        core.parcels.counters(),
        core.undo_stack.len(),
        raster(&mut core).hash(),
    );
    for g in twenty() {
        let preview = drive(&mut gesture, &mut core, &g);
        assert_eq!(gesture.preview(), &preview[..]);
        gesture.cancel();
        assert!(gesture.preview().is_empty() && !gesture.is_active());
        assert_eq!(gesture.commit(&mut core), Some(0), "nothing left to commit");
    }
    assert_eq!(core.parcels.counters(), counters);
    assert_eq!(core.undo_stack.len(), records);
    assert_eq!(raster(&mut core).hash(), hash);
    assert!(told(&core).is_empty());
}

// A gesture whose raster changed under it (an undo while the pointer was down) commits nothing;
// a load keeps the saved paint (round S1, `docs/parcels.md` section 19.6) and drops the history,
// as it drops every edit's.
#[test]
fn a_stale_gesture_is_refused_and_a_load_keeps_the_paint() {
    let mut core = town();
    let mut gesture = PaintGesture::default();
    let first = fill(land(LandUse::ResidentialLow), (-60.3, -50.3));
    drive(&mut gesture, &mut core, &first);
    assert!(gesture.commit(&mut core).is_some_and(|n| n > 0));
    let painted = raster(&mut core).hash();
    let over = brush(20, Paint::Park, &[(-70.3, -50.3), (-50.3, -50.3)]);
    assert!(!drive(&mut gesture, &mut core, &over).is_empty());
    assert!(
        core.undo_action_internal(),
        "the fill undone under the brush"
    );
    let undone = raster(&mut core).hash();
    assert_ne!(undone, painted);
    told(&core);
    assert_eq!(
        gesture.commit(&mut core),
        None,
        "the stale brush is refused"
    );
    assert_eq!(raster(&mut core).hash(), undone, "and wrote nothing");
    assert!(told(&core).is_empty());
    assert!(core.redo_terrain_action_internal());
    assert_eq!(raster(&mut core).hash(), painted);

    let path =
        std::env::temp_dir().join(format!("metrum_parcel_paint_{}.sqlite", std::process::id()));
    let path_text = path.to_str().expect("a path").to_owned();
    core.save_game_settled_at(&path_text, None, 0)
        .expect("saved");
    core.load_game_internal(&path_text).expect("loaded");
    let _ = std::fs::remove_file(&path);
    assert_eq!(raster(&mut core).hash(), painted, "the paint is saved");
    assert!(core.undo_stack.is_empty() && core.terrain_redo.is_empty());
    assert!(!core.undo_action_internal());
}

// T1-5, the release record: the time one pointer move holds the core lock on the benchmark city
// (`PopulatedCity::build(30_000)`), for the brush at 20 m and 100 m, block fill and the stroke,
// over a drag of a move per frame; beside it today's cell brush at 20 m on the same drag (its
// preview of the whole path so far, as `zoning_cells_tool.gd` asks for it each frame).
//
// `$TEST_BINARY nodes::sim::paint::tests::paint_pointer_record_on_the_benchmark_city --exact
// --ignored --nocapture`, release, eight workers on the performance cores.
#[test]
#[ignore = "release record of PARCEL-09 round T1 on the 30k benchmark city"]
fn paint_pointer_record_on_the_benchmark_city() {
    use crate::nodes::sim::core::PopulatedCity;
    use crate::simulation::parcels::blocks::BlockLand;
    use std::time::Instant;
    let start = Instant::now();
    let (mut core, _) = PopulatedCity::build(30_000).into_core();
    core.adopt_pending_cell_lots();
    eprintln!("city built in {:.1} s", start.elapsed().as_secs_f64());
    // The built city's book is empty until an edit or a load fills it: made as a load makes it.
    let world = *core.parcels.world();
    core.parcels = crate::simulation::parcels::book::ParcelBook::from_roads(
        world,
        &core.region_graph,
        &core.transit_network.roadbed,
    );
    // The closed block nearest the city's middle: its bounding box, in world millimetres.
    let held = core.parcels.store().road_blocks();
    let bounds = (held.blocks.iter())
        .filter(|b| b.land == BlockLand::Closed)
        .map(|b| {
            let (mut lo, mut hi) = ([i64::MAX; 2], [i64::MIN; 2]);
            for p in &b.input.outline {
                for axis in 0..2 {
                    lo[axis] = lo[axis].min(p[axis] + b.origin[axis]);
                    hi[axis] = hi[axis].max(p[axis] + b.origin[axis]);
                }
            }
            [lo, hi]
        })
        .min_by_key(|[lo, hi]| ((lo[0] + hi[0]) / 2).abs() + ((lo[1] + hi[1]) / 2).abs())
        .expect("a closed block in the city");
    eprintln!("{} blocks", held.blocks.len());
    let [lo, hi] = bounds;
    let mid_z = (lo[1] + hi[1]) / 2;
    eprintln!(
        "block {} m by {} m at x {} to {}, z {} to {}",
        (hi[0] - lo[0]) / 1000,
        (hi[1] - lo[1]) / 1000,
        lo[0] / 1000,
        hi[0] / 1000,
        lo[1] / 1000,
        hi[1] / 1000
    );
    // A drag of 3 m a frame: the brush across 600 m of the city through the block's middle row;
    // the stroke along the block's south curb, 8 m in; the fill clicked at the block's middle.
    let across: Vec<Point> = (0..=200).map(|k| [-300_000 + 3_000 * k, mid_z]).collect();
    let along: Vec<Point> = (0..)
        .map(|k| [lo[0] + 10_000 + 3_000 * k, lo[1] + 8_000])
        .take_while(|p| p[0] <= hi[0] - 10_000)
        .collect();
    let middle = [(lo[0] + hi[0]) / 2, mid_z];
    let value = Paint::Land(LandUse::ResidentialLow);
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
    let report = |name: &str, press: f64, moves: &mut Vec<f64>, changes: usize, commit: f64| {
        moves.sort_by(f64::total_cmp);
        let (median, worst) = if moves.is_empty() {
            (0.0, 0.0)
        } else {
            (moves[moves.len() / 2], moves[moves.len() - 1])
        };
        eprintln!(
            "{name}: press {press:.3} ms; {} moves, median {median:.3} ms, worst {worst:.3} ms; \
             {changes} texels; commit {commit:.3} ms",
            moves.len()
        );
    };
    let mut gesture = PaintGesture::default();
    for (name, tool, samples, value) in [
        (
            "brush 20 m",
            PaintTool::Brush { radius: 20_000 },
            &across,
            value,
        ),
        (
            "brush 100 m",
            PaintTool::Brush { radius: 100_000 },
            &across,
            Paint::None,
        ),
        (
            "block fill",
            PaintTool::Fill,
            &vec![middle; 40],
            Paint::Park,
        ),
        ("stroke", PaintTool::Stroke, &along, Paint::None),
    ] {
        let t = Instant::now();
        gesture.begin(&mut core, tool, value, samples[0]);
        let press = ms(t);
        let mut moves = Vec::with_capacity(samples.len());
        for &at in &samples[1..] {
            let t = Instant::now();
            gesture.move_to(&mut core, at);
            moves.push(ms(t));
        }
        let changes = gesture.preview().len();
        let t = Instant::now();
        let written = gesture.commit(&mut core);
        let commit = ms(t);
        assert_eq!(written, Some(changes), "{name}");
        report(name, press, &mut moves, changes, commit);
    }
    // Today's cell brush at 20 m on the same drag: the preview of the path so far, a frame each.
    let path: Vec<DVec2> = (across.iter())
        .map(|p| DVec2::new(p[0] as f64 / 1000.0, p[1] as f64 / 1000.0))
        .collect();
    let shape = CellSelectionShape::Brush { radius_m: 20.0 };
    let t = Instant::now();
    let first = core.preview_cell_selection_internal(shape, &path[..1]);
    let press = ms(t);
    drop(first);
    let mut moves = Vec::with_capacity(path.len());
    let mut cells = 0;
    for end in 2..=path.len() {
        let t = Instant::now();
        let preview = core.preview_cell_selection_internal(shape, &path[..end]);
        moves.push(ms(t));
        cells = preview.selection.cells.len();
    }
    report("cell brush 20 m (cells)", press, &mut moves, cells, 0.0);
}

// Round T3's free house parcels north of a street (`lot_verdicts/tests.rs`): a blank world on
// ground rising `across` behind the street, the frozen pack with its kiosk, the large land north
// of the street filled with houses; then `sidewalks` the street's sidewalk sides (`None`: as
// drawn).
fn verdict_town(
    across: f32,
    sidewalks: Option<crate::simulation::network::graph::SidewalkSides>,
) -> SimCore {
    use crate::nodes::sim::core::street_scene::{plane, town_entries_with_kiosk};
    let mut core: SimCore = blank_world(|core| plane(core, Vector2::new(0.0, across)));
    core.replace_asset_registry(town_entries_with_kiosk().unwrap_or_else(|e| panic!("{e}")));
    add_street(&mut core, &[Vector2::new(-80.0, 0.0), Vector2::new(80.0, 0.0)]).unwrap();
    core.adopt_pending_cell_lots();
    crate::simulation::parcels::book::tests::fill(
        &mut core,
        Paint::Land(LandUse::ResidentialLow),
        40.0,
        30.0,
    );
    let _ = sidewalks;
    core.adopt_pending_cell_lots();
    core
}

// The town of four closed blocks with the frozen pack, the south-west block filled with houses,
// then its south street's sidewalks set to `sides`: one side loses its sidewalk.
fn sidewalk_town(sides: crate::simulation::network::graph::SidewalkSides) -> SimCore {
    use crate::nodes::sim::core::street_scene::town_entries_with_kiosk;
    use crate::simulation::network::road_types::RoadAttributes;
    let mut core = town();
    core.replace_asset_registry(town_entries_with_kiosk().unwrap_or_else(|e| panic!("{e}")));
    crate::simulation::parcels::book::tests::fill(
        &mut core,
        Paint::Land(LandUse::ResidentialLow),
        -60.0,
        -50.0,
    );
    let edge = crate::simulation::parcels::book::tests::edge_between(
        &core,
        (-120.0, -100.0),
        (0.0, -100.0),
    );
    let attributes = RoadAttributes::new(50, sides, true);
    let parking = Default::default();
    assert!(core.set_edge_cross_section_internal(edge as i32, 1, 1, None, parking, attributes));
    core.finalize_network_render_products();
    core.adopt_pending_cell_lots();
    core
}

// X1-5, Rust side: a pointer resting on each zoned free parcel reads the lot verdict `query lots`
// gives the same parcel, found by the parcel under the point: buildable parcels (none), parcels
// too small for any house (`noplot`) and, on ground rising 45 % behind the street, too steep
// (`Site(SiteSupportTieInInvalid)`); a point on a road finds no parcel. A street side whose
// sidewalk is removed after the paint keeps no free parcel (the store makes its block again and
// the cut offers none there), so no parcel of these towns refuses `NoSidewalk`: the reason's words
// are tested alone (`refusal_line`).
#[test]
fn a_resting_pointer_reads_why_a_free_parcel_stays_empty() {
    use crate::simulation::buildings::allocator::{BuildingSiteEnvironment, LandId, LandKind};
    use crate::simulation::network::graph::SidewalkSides;
    use std::collections::BTreeSet;
    let mut seen = BTreeSet::new();
    for (across, sidewalks) in [
        (0.0, None),
        (0.45, None),
        (0.0, Some(SidewalkSides::LEFT)),
        (0.0, Some(SidewalkSides::RIGHT)),
    ] {
        let mut core = match sidewalks {
            None => verdict_town(across, sidewalks),
            Some(sides) => sidewalk_town(sides),
        };
        let catalog = core.demand.shared_runtime_catalog();
        let env = BuildingSiteEnvironment {
            road_surface: &core.transit_network.roadbed,
            terrain: &core.heightmap,
            parcels: Some(&core.parcels),
        };
        let rows = (core.allocator)
            .lot_verdicts(&core.zoning, &core.region_graph, &catalog, env);
        let queried: BTreeMap<u64, Option<String>> = (rows.into_iter())
            .filter(|r| matches!(LandId::from_raw(r.parcel).kind(), LandKind::Free(_)))
            .map(|r| (r.parcel, r.lot_refusal))
            .collect();
        let points: Vec<(u64, Point)> = (core.parcels.painted_blocks())
            .flat_map(|(_, entry)| {
                let free = entry.cut.free as usize;
                (0..free)
                    .filter(|&i| entry.cut.zoned[i].is_some())
                    .filter_map(|i| Some((entry.keys[i], entry.cut.centres[i]?)))
                    .collect::<Vec<_>>()
            })
            .map(|(key, texel)| (key, core.parcels.raster().centre(texel)))
            .collect();
        assert!(!points.is_empty(), "zoned free parcels: {across} {sidewalks:?}");
        for (key, at) in points {
            let found = core.empty_parcel_at(at).expect("the parcel under its rectangle's centre");
            assert_eq!(found.key, key);
            assert_eq!(Some(&found.refusal), queried.get(&key), "parcel {key:#x}: as query lots");
            seen.insert(((across * 100.0) as i32, sidewalks.is_some(), found.refusal));
        }
        assert_eq!(core.empty_parcel_at(mm(-60.0, -100.0)), None, "a road holds no parcel");
    }
    eprintln!("X1 reasons seen: {seen:?}");
    let reasons: BTreeSet<Option<&str>> = seen.iter().map(|s| s.2.as_deref()).collect();
    assert!(reasons.contains(&None), "a buildable parcel: {seen:?}");
    assert!(reasons.contains(&Some("noplot")), "too small: {seen:?}");
    assert!(
        reasons.iter().flatten().any(|r| r.contains("Steep") || r.contains("TieIn")),
        "too steep: {seen:?}"
    );
}

// The player's words for each refusal a free parcel can give, decided in one place.
#[test]
fn each_refusal_has_the_players_words() {
    use super::refusal_line;
    for (refusal, words) in [
        ("noplot", "Too small for any building of this land use"),
        ("Site(SiteSupportTieInInvalid)", "Too steep for any building of this land use"),
        ("Site(SetbackRampTooSteep)", "Too steep for any building of this land use"),
        ("NoSidewalk", "No sidewalk on this side of the street"),
        ("DrivewayOffStreet", "A driveway here would miss the street"),
    ] {
        assert_eq!(refusal_line(refusal), words);
    }
    assert!(refusal_line("Site(Unknown)").contains("(Site(Unknown))"));
}
