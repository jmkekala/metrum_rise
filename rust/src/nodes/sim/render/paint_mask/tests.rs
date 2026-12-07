// SPDX-License-Identifier: GPL-3.0-or-later

//! The drawing of the paint and the parcels (round T2, `docs/parcels.md` 19.15): what is drawn
//! is what the book holds (bar T2-2), revisions move with the chunks that changed and nothing is
//! read when nothing changed (T2-1, Rust side), the preview, the outline quads, and the release
//! record on the benchmark city (T2-3). Round T2b: the outlines laid off the core equal the old
//! path's heights under it (T2b-2), a terrain edit lays again only the chunks it touches (T2b-3),
//! and the record's rows of the lock and the work.

use super::*;
use crate::nodes::sim::core::{CityTreasury, FrameQueries, RoadCommitRequest, SimCore};
use crate::simulation::core::config::WorldConfig;
use crate::simulation::network::graph::RoadParking;
use crate::simulation::network::road_edit::RoadProfile;
use crate::simulation::network::road_types::RoadAttributes;
use crate::simulation::parcels::blocks::RoadBlock;
use crate::simulation::parcels::book::BuiltRecord;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::paint::{Paint, PaintSession, PaintTool, RoadbedLand, holds};
use godot::prelude::{Vector2, Vector3};
use std::collections::BTreeMap;
use std::time::Instant;

// ---------------------------------------------------------------------------------------------
// A town through the game's own paths, as round W2's tests build it.

// The game's core on a flat world of 1,024 m (its corner at -512 m, so render chunks are world
// cells) with a grid of 3 by 3 blocks of 100 m about the centre, across the four chunks that
// meet there, committed through the road tool's commit.
pub(super) fn grid_town() -> SimCore {
    town(&[])
}

// The grid town on ground first raised and lowered by the game's sculpt brush (`(x, z, radius,
// strength)` each, metres), so its streets follow a slope and cut and fill it.
fn town(hills: &[(f32, f32, f32, f32)]) -> SimCore {
    let mut core = SimCore {
        treasury: CityTreasury::new(1.0e9),
        ..SimCore::new(WorldConfig::new(1024.0, 1024.0, 40.0, 10.0))
    };
    core.benchmark_mode = false;
    core.precompute_road_mesh_data();
    for &(x, z, radius, strength) in hills {
        core.sculpt_terrain_internal(Vector2::new(x, z), radius, strength);
    }
    let lines = [-150.0, -50.0, 50.0, 150.0];
    for &z in &lines {
        for pair in lines.windows(2) {
            commit(&mut core, (pair[0], z), (pair[1], z));
        }
    }
    for &x in &lines {
        for pair in lines.windows(2) {
            commit(&mut core, (x, pair[0]), (x, pair[1]));
        }
    }
    core.adopt_pending_cell_lots();
    core
}

fn commit(core: &mut SimCore, from: (f32, f32), to: (f32, f32)) {
    let at = |core: &SimCore, (x, z): (f32, f32)| {
        Vector3::new(x, core.heightmap.sample_height_world(x, z), z)
    };
    let points = vec![at(core, from), at(core, to)];
    let outcome = core.commit_road(
        RoadCommitRequest {
            points,
            fwd_lanes: 1,
            bkw_lanes: 1,
            snap_to_existing_roads: true,
            profile: RoadProfile::FollowGround,
            median: None,
            parking: RoadParking::NONE,
            attributes: RoadAttributes::DEFAULT,
            preview: None,
        },
        Instant::now(),
        Default::default(),
    );
    assert!(outcome.committed, "{}", outcome.rejection);
    core.adopt_pending_cell_lots();
}

// One paint gesture through the paint session on the book's raster, committed and noted, as
// the paint tool makes it.
fn gesture(core: &mut SimCore, tool: PaintTool, value: Paint, at: (f32, f32), to: &[(f32, f32)]) {
    core.adopt_pending_cell_lots();
    let mm = |(x, z): (f32, f32)| [(x * 1000.0) as i64, (z * 1000.0) as i64];
    let press = mm(at);
    let book = &mut core.parcels;
    let mut session = PaintSession::new();
    let changes = {
        let store = book.store();
        let mut keys = Vec::new();
        store.blocks_in_chunk(book.world().cell_of(press), &mut keys);
        let near: Vec<&RoadBlock> = keys.iter().filter_map(|&k| store.block(k)).collect();
        let mut land = RoadbedLand::new(&core.transit_network.roadbed);
        session.begin(book.raster(), &mut land, &near, tool, value, press);
        for &p in to {
            session.move_to(book.raster(), &mut land, mm(p));
        }
        session.preview().to_vec()
    };
    session.commit(book.raster_mut());
    book.note_paint(&changes);
}

pub(super) fn fill(core: &mut SimCore, value: LandUse, x: f32, z: f32) {
    gesture(core, PaintTool::Fill, Paint::Land(value), (x, z), &[]);
}

// The four render chunks of the town.
pub(super) const TOWN_CHUNKS: [[i32; 2]; 4] = [[-1, -1], [0, -1], [-1, 0], [0, 0]];

fn paint_revisions(core: &SimCore) -> Vec<u64> {
    let mut scratch = Box::new([0u8; MASK_BYTES]);
    (TOWN_CHUNKS.iter())
        .map(|&c| paint_revision(core.parcels.raster(), c, &mut scratch))
        .collect()
}

fn parcel_revisions(core: &SimCore) -> Vec<u64> {
    let mut scratch = ChunkParcels::default();
    (TOWN_CHUNKS.iter())
        .map(|&c| parcels_revision(&core.parcels, c, &mut scratch))
        .collect()
}

// A chunk's parcels as comparable values: points in millimetres, look and land use.
type Drawn = Vec<(Vec<[i64; 2]>, u8, u8)>;

fn drawn(core: &SimCore, chunk: [i32; 2]) -> Drawn {
    let mut parcels = ChunkParcels::default();
    parcels_in_chunk(&core.parcels, chunk, &mut parcels);
    (0..parcels.starts.len())
        .map(|i| {
            let points = parcels.polygon(i).iter();
            let mm = points.map(|p| {
                [
                    (p[0] * 1000.0).round() as i64,
                    (p[1] * 1000.0).round() as i64,
                ]
            });
            (mm.collect(), parcels.looks[i] as u8, parcels.land_uses[i])
        })
        .collect()
}

fn epochs(core: &SimCore) -> [u64; 5] {
    draw_epochs(&core.parcels, core.terrain_payload_global_generation)
}

// ---------------------------------------------------------------------------------------------
// T2-2: what is drawn is what the book holds.

// Every chunk's mask is its raster chunk's values byte for byte; the parcels the chunks draw are,
// together, every painted block's free parcels with their land uses and every built parcel,
// each once.
#[test]
fn what_is_drawn_is_what_the_book_holds() {
    let mut core = grid_town();
    fill(&mut core, LandUse::ResidentialLow, -100.0, -100.0);
    fill(&mut core, LandUse::IndustrialLow, 0.0, 0.0);
    fill(&mut core, LandUse::CommercialLow, 100.0, 100.0);
    // keep empty over part of the shops: some parcels there are not zoned
    let brush = PaintTool::Brush { radius: 12_000 };
    gesture(
        &mut core,
        brush,
        Paint::KeepEmpty,
        (110.0, 70.0),
        &[(110.0, 130.0)],
    );
    gesture(&mut core, brush, Paint::Park, (-100.0, 100.0), &[]);
    // a built parcel: the first free parcel of the south-west block
    let key = {
        let book = &core.parcels;
        let mut keys = Vec::new();
        book.painted_blocks_in_chunk(book.world().cell_of([-100_000, -100_000]), &mut keys);
        (keys.into_iter())
            .find(|&k| {
                let b = book.store().block(k).unwrap();
                holds(
                    &b.input.outline,
                    [-100_000 - b.origin[0], -100_000 - b.origin[1]],
                )
            })
            .unwrap()
    };
    let polygon = {
        let entry = core.parcels.free_block(key).unwrap();
        core.parcels
            .to_world(key, &entry.free_parcels()[0].polygon)
            .unwrap()
    };
    let built_id = core.parcels.add_built(BuiltRecord {
        polygon: polygon.clone(),
        land_use: LandUse::ResidentialLow,
        build_generation: 0,
    });

    // the masks against the raster, texel by texel
    let book = &core.parcels;
    let raster = book.raster();
    let held: Vec<_> = raster.chunks().collect();
    assert!(
        held.len() >= 3,
        "the town's paint lies in several chunks: {held:?}"
    );
    let mut mask = Box::new([0u8; MASK_BYTES]);
    let world = book.world();
    for &chunk in &TOWN_CHUNKS {
        let painted = paint_mask(raster, chunk, &mut mask);
        // the world cell under the chunk: the world's corner is on the 512 m lattice
        let cell = world.cell_of([i64::from(chunk[0]) * 512_000, i64::from(chunk[1]) * 512_000]);
        assert_eq!(painted, raster.painted_in(cell), "{chunk:?}");
        if painted == 0 {
            continue;
        }
        for v in 0..MASK_SIDE as i32 {
            for u in 0..MASK_SIDE as i32 {
                let t = [cell.0 * CHUNK_TEXELS + u, cell.1 * CHUNK_TEXELS + v];
                let at = v as usize * MASK_SIDE + u as usize;
                assert_eq!(mask[at], raster.get(t).code(), "{chunk:?} ({u}, {v})");
            }
        }
    }

    // the parcels the chunks draw against the cache and the built parcels
    let mut want: Drawn = Vec::new();
    let mut keys: Vec<u64> = Vec::new();
    for cell in raster.chunks() {
        let mut found = Vec::new();
        book.painted_blocks_in_chunk(cell, &mut found);
        keys.extend(found);
    }
    keys.sort_unstable();
    keys.dedup();
    let mm = |p: &[i64; 2]| *p;
    for &key in &keys {
        let entry = book.free_block(key).unwrap();
        for (parcel, zoned) in entry.free_parcels().iter().zip(&entry.cut.zoned) {
            let world_polygon = book.to_world(key, &parcel.polygon).unwrap();
            let look = zoned.map_or(OutlineLook::FreeUnzoned, |_| OutlineLook::Free) as u8;
            want.push((
                world_polygon.iter().map(mm).collect(),
                look,
                zoned.map_or(0, |u| u.id()),
            ));
        }
    }
    for (_, record) in book.built().iter() {
        let polygon = record.polygon.iter().map(mm).collect();
        want.push((polygon, OutlineLook::Built as u8, record.land_use.id()));
    }
    let mut got: Drawn = TOWN_CHUNKS.iter().flat_map(|&c| drawn(&core, c)).collect();
    // nothing outside the town's chunks draws a parcel
    for chunk in [[-2, -1], [1, 0], [0, 1], [-1, -2]] {
        assert!(drawn(&core, chunk).is_empty(), "{chunk:?}");
    }
    want.sort();
    got.sort();
    assert_eq!(got, want);
    let unzoned = got
        .iter()
        .filter(|d| d.1 == OutlineLook::FreeUnzoned as u8)
        .count();
    let built = got
        .iter()
        .filter(|d| d.1 == OutlineLook::Built as u8)
        .count();
    assert!(
        unzoned > 0 && built == 1,
        "unzoned {unzoned}, built {built}"
    );
    assert!(
        got.iter()
            .any(|d| d.0 == polygon && d.1 == OutlineLook::Built as u8)
    );
    assert_eq!(core.parcels.built().get(built_id).unwrap().polygon, polygon);
}

// A world whose corner is off the 512 m lattice (the editor sandbox's, -256 m): a chunk's mask
// reads the raster texel under each of its texels' centres, across four raster chunks.
#[test]
fn a_mask_off_the_lattice_reads_the_texels_under_its_centres() {
    let world = WorldFrame::new((-256.0, -256.0), (1024.0, 1024.0));
    let mut raster = PaintRaster::new(world);
    let mut value = 0u8;
    for j in (0..512).step_by(7) {
        for i in (0..512).step_by(5) {
            value = value % 11 + 1;
            raster.set([i, j], Paint::from_code(value).unwrap());
        }
    }
    let mut mask = Box::new([0u8; MASK_BYTES]);
    let chunk = [0, 0];
    assert!(paint_mask(&raster, chunk, &mut mask) > 0);
    for v in 0..MASK_SIDE {
        for u in 0..MASK_SIDE {
            let centre = [2_000 * u as i64 + 1_000, 2_000 * v as i64 + 1_000];
            let t = raster.texel_at(centre).unwrap();
            assert_eq!(mask[v * MASK_SIDE + u], raster.get(t).code(), "({u}, {v})");
        }
    }
    // chunk (1, 1) lies half in the world (its far side is at 768 m); chunk (2, 2) wholly past it
    assert!(paint_mask(&raster, [1, 1], &mut mask) > 0);
    assert_eq!(paint_mask(&raster, [2, 2], &mut mask), 0);
}

// ---------------------------------------------------------------------------------------------
// T2-1, the Rust side: revisions follow the edit; nothing changed, nothing read.

#[test]
fn revisions_move_only_for_the_chunks_that_changed() {
    let mut core = grid_town();
    let idle = epochs(&core);
    assert_eq!(paint_revisions(&core), [0, 0, 0, 0], "an unpainted town");
    assert_eq!(parcel_revisions(&core), [0, 0, 0, 0]);
    fill(&mut core, LandUse::ResidentialLow, -100.0, -100.0);
    fill(&mut core, LandUse::CommercialLow, 100.0, 100.0);
    fill(&mut core, LandUse::IndustrialLow, -100.0, 100.0);
    let after_fills = epochs(&core);
    assert_ne!(
        after_fills[..2],
        idle[..2],
        "a gesture moves the paint's gate"
    );
    assert_ne!(after_fills[2..], idle[2..], "and the parcels' gate");
    let (paint, parcels) = (paint_revisions(&core), parcel_revisions(&core));
    // chunks (-1, -1), (-1, 0) and (0, 0) hold paint and parcels; (0, -1) neither
    for (i, chunk) in TOWN_CHUNKS.iter().enumerate() {
        let painted = *chunk != [0, -1];
        assert_eq!(paint[i] != 0, painted, "{chunk:?} paint");
        assert_eq!(parcels[i] != 0, painted, "{chunk:?} parcels");
    }

    // with nothing changed the gates stand (the bridge then reads nothing), and so would every
    // revision
    core.adopt_pending_cell_lots();
    assert_eq!(epochs(&core), after_fills);
    assert_eq!(
        (paint_revisions(&core), parcel_revisions(&core)),
        (paint.clone(), parcels.clone())
    );

    // a brush inside one block of one chunk: that chunk's paint revision alone moves
    let brush = PaintTool::Brush { radius: 6_000 };
    let shops = Paint::Land(LandUse::CommercialMedium);
    gesture(&mut core, brush, shops, (110.0, 110.0), &[(115.0, 112.0)]);
    let paint2 = paint_revisions(&core);
    let moved: Vec<_> = (0..4)
        .filter(|&i| paint2[i] != paint[i])
        .map(|i| TOWN_CHUNKS[i])
        .collect();
    assert_eq!(moved, [[0, 0]]);

    // a street through the middle block, unpainted: no paint revision moves; a parcels' revision
    // moves exactly where the chunk's parcels changed
    let before: Vec<Drawn> = TOWN_CHUNKS.iter().map(|&c| drawn(&core, c)).collect();
    let parcels2 = parcel_revisions(&core);
    fill(&mut core, LandUse::ResidentialMedium, 0.0, 0.0);
    let before_street: Vec<Drawn> = TOWN_CHUNKS.iter().map(|&c| drawn(&core, c)).collect();
    let parcels3 = parcel_revisions(&core);
    assert_ne!(before_street, before);
    for i in 0..4 {
        assert_eq!(
            parcels3[i] != parcels2[i],
            before_street[i] != before[i],
            "{:?}",
            TOWN_CHUNKS[i]
        );
    }
    let paint3 = paint_revisions(&core);
    commit(&mut core, (0.0, -50.0), (0.0, 50.0));
    assert_eq!(
        paint_revisions(&core),
        paint3,
        "a road edit writes no paint"
    );
    let after: Vec<Drawn> = TOWN_CHUNKS.iter().map(|&c| drawn(&core, c)).collect();
    let parcels4 = parcel_revisions(&core);
    let mut changed = 0;
    for i in 0..4 {
        let moved = parcels4[i] != parcels3[i];
        assert_eq!(moved, after[i] != before_street[i], "{:?}", TOWN_CHUNKS[i]);
        changed += usize::from(moved);
    }
    assert!(
        (1..4).contains(&changed),
        "the street changes some chunks' parcels, not all: {changed}"
    );
}

// ---------------------------------------------------------------------------------------------
// The preview, the palette and the outlines.

#[test]
fn a_preview_marks_its_texels_over_the_committed_paint() {
    let world = WorldFrame::new((-512.0, -512.0), (1024.0, 1024.0));
    let mut raster = PaintRaster::new(world);
    let houses = Paint::Land(LandUse::ResidentialLow);
    for i in 250..260 {
        raster.set([i, 300], houses);
    }
    // world cells (0, 1) and (1, 1): render chunks (-1, 0) and (0, 0); texels by index
    let cells = [0, 1, 0, 2, 1, 1, 2, 1, 9, 9, 99, 5];
    let texels = [44 * 256 + 255, 44 * 256 + 250, 44 * 256 + 3];
    let values = [3, 0, 10];
    let mut out = Vec::new();
    preview_masks(&raster, &cells, &texels, &values, &mut out);
    let chunks: Vec<_> = out.iter().map(|(c, _)| *c).collect();
    assert_eq!(chunks, [[-1, 0], [0, 0]]);
    let mut committed = Box::new([0u8; MASK_BYTES]);
    paint_mask(&raster, [-1, 0], &mut committed);
    let mut want = committed.clone();
    want[44 * 256 + 255] = 3 | PREVIEW_BIT;
    want[44 * 256 + 250] = PREVIEW_BIT;
    assert!(
        out[0].1[..] == want[..],
        "the west chunk: committed codes, the two changes marked"
    );
    let mut east = [0u8; MASK_BYTES];
    paint_mask(&raster, [0, 0], &mut east);
    east[44 * 256 + 3] = 10 | PREVIEW_BIT;
    assert!(out[1].1[..] == east[..], "the east chunk");
    // a malformed run (past the arrays) and a code above 15 are skipped
    preview_masks(&raster, &[0, 1, 0, 9], &texels, &values, &mut out);
    assert!(out.is_empty());
    preview_masks(&raster, &[0, 1, 0, 1], &texels[..1], &[200], &mut out);
    assert!(out.is_empty());
}

#[test]
fn the_palette_draws_none_clear_and_previews_stronger() {
    let mut colours = [[0.5; 3]; PAINT_VALUES];
    colours[1] = [1.0, 0.0, 0.0];
    let p = palette(&colours);
    assert_eq!(p[3], 0, "none is clear");
    assert_eq!(&p[4..8], &[255, 0, 0, (PAINT_ALPHA * 255.0).round() as u8]);
    assert_eq!(
        &p[17 * 4..18 * 4],
        &[255, 0, 0, (PREVIEW_ALPHA * 255.0).round() as u8]
    );
    assert!(p[16 * 4 + 3] > 0, "an erasing preview shows");
    assert_eq!(p[12 * 4 + 3], 0, "codes past the values are clear");
}

// A 20 m by 10 m square as strips and quads: edges cut at 8 m, closed, four vertices and six
// indices a piece, the stations running along the outline.
#[test]
fn outlines_are_strips_on_the_ground_and_line_quads() {
    let mut parcels = ChunkParcels::default();
    let square = [[0, 0], [20_000, 0], [20_000, 10_000], [0, 10_000]];
    parcels.push(square.into_iter(), OutlineLook::Free, 1);
    parcels.push(
        [[0, 0], [1_000, 0], [0, 1_000]].into_iter(),
        OutlineLook::Built,
        7,
    );
    let mut strips = OutlineStrips::default();
    strips.fill(&parcels);
    // 20 m: 3 pieces, 10 m: 2, twice; the closing point
    assert_eq!(strips.strip(0).len(), 3 + 2 + 3 + 2 + 1);
    assert_eq!(strips.strip(0)[0], strips.strip(0)[10]);
    assert_eq!(strips.strip(1).len(), 4);
    assert_eq!(strips.looks, [OutlineLook::Free, OutlineLook::Built]);
    for p in strips.strip_mut(0) {
        p[1] = 2.0;
    }
    let mut mesh = OutlineMesh::default();
    mesh.fill(&strips, 0.5);
    let pieces = 10 + 3;
    assert_eq!(mesh.vertices.len(), pieces * 4);
    assert_eq!(mesh.indices.len(), pieces * 6);
    assert_eq!(mesh.vertices[0], [0.0, 2.5, 0.0]);
    assert!((mesh.uv[0][0] - 20.0 / 3.0).abs() < 1e-5 && mesh.uv[0][1] == 2.5);
    assert_eq!(mesh.uv2[0], [0.0, 1.0]);
    assert_eq!(mesh.uv2[1], [0.0, -1.0]);
    // the far end of the first piece: its station, the side flipped
    assert!((mesh.uv2[2][1] + (20.0 / 3.0 + 1.0)).abs() < 1e-5);
    assert_eq!(mesh.custom0[0], 0.0);
    assert_eq!(
        *mesh.custom0.last().unwrap(),
        OutlineLook::Built as u8 as f32
    );
    // the last piece of the square ends where its outline is 60 m long
    let last = 10 * 4 - 1;
    assert!(
        (mesh.uv2[last][1] - 61.0).abs() < 1e-4,
        "{}",
        mesh.uv2[last][1]
    );
}

// ---------------------------------------------------------------------------------------------
// T2b: the outlines laid off the core.

// The town on a slope: a broad rise to the south-west and a hollow to the north-east.
fn sloped_town() -> SimCore {
    town(&[(-220.0, -160.0, 360.0, 16.0), (170.0, 140.0, 240.0, -10.0)])
}

// The heights of `strips`' points as round T2 laid them: each strip on the core's own graded
// surface (its site index readied, through the query index), one gather a strip.
fn heights_under_the_core(core: &mut SimCore, strips: &OutlineStrips) -> Vec<f64> {
    core.prepare_site_queries();
    let mut reference = OutlineStrips {
        points: strips.points.clone(),
        starts: strips.starts.clone(),
        looks: strips.looks.clone(),
    };
    for index in 0..reference.starts.len() {
        let strip = reference.strip_mut(index);
        core.with_graded_surface(|surface, scratch| drape_strip(strip, surface, scratch));
    }
    reference.points.iter().map(|p| p[1]).collect()
}

// The latest publication, brought up to the core's state as a core guard's release brings it.
pub(super) fn published(core: &mut SimCore) -> FrameQueries {
    core.refresh_frame_queries();
    core.frame_queries().clone()
}

// Chunk `chunk`'s outline heights laid off the core on the publication `queries`, as the
// renderer's job lays them (in parallel on a pool).
fn laid_heights(
    core: &SimCore,
    chunk: [i32; 2],
    queries: &FrameQueries,
) -> (OutlinePlan, Vec<f64>) {
    let mut plan = OutlinePlan::of(&core.parcels, chunk);
    crate::thread_pools::install_background(|| plan.lay(queries, 0.0));
    let heights = plan.strips.points.iter().map(|p| p[1]).collect();
    (plan, heights)
}

// T2b-2: the heights laid off the core on the published surface are those the old path read
// under the core, bit for bit, on the flat test town and on a sloped one whose streets cut and
// fill the ground.
#[test]
fn outlines_laid_off_the_core_stand_where_the_old_path_laid_them() {
    for sloped in [false, true] {
        let mut core = if sloped { sloped_town() } else { grid_town() };
        fill(&mut core, LandUse::ResidentialLow, -100.0, -100.0);
        fill(&mut core, LandUse::IndustrialLow, 0.0, 0.0);
        fill(&mut core, LandUse::CommercialLow, 100.0, 100.0);
        fill(&mut core, LandUse::ResidentialMedium, -100.0, 100.0);
        let queries = published(&mut core);
        let (mut points, mut differing, mut worst) = (0, 0, 0.0f64);
        let (mut low, mut high) = (f64::MAX, f64::MIN);
        for chunk in TOWN_CHUNKS {
            let (plan, laid) = laid_heights(&core, chunk, &queries);
            let reference = heights_under_the_core(&mut core, &plan.strips);
            for (&h, &r) in laid.iter().zip(&reference) {
                points += 1;
                differing += usize::from(h.to_bits() != r.to_bits());
                worst = worst.max((h - r).abs());
                (low, high) = (low.min(h), high.max(h));
            }
        }
        assert!(points > 400, "sloped {sloped}: {points} points");
        assert_eq!(differing, 0, "sloped {sloped}: worst {worst} m");
        if sloped {
            assert!(
                high - low > 3.0,
                "the town lies on a slope: {low} to {high} m"
            );
        }
    }
}

// T2b-3: a terrain edit moves the ground revision of the chunks whose outlines meet the 512 m
// regions it marks, and no other; with nothing changed nothing moves; and a chunk laid again
// after an edit under its outlines stands on the new ground.
#[test]
fn a_terrain_edit_lays_again_only_the_chunks_it_touches() {
    let mut core = grid_town();
    fill(&mut core, LandUse::ResidentialLow, -100.0, -100.0);
    fill(&mut core, LandUse::CommercialLow, 100.0, 100.0);
    fill(&mut core, LandUse::IndustrialLow, -100.0, 100.0);
    let grounds = |core: &mut SimCore| -> Vec<u64> {
        let queries = published(core);
        let mut scratch = ChunkParcels::default();
        (TOWN_CHUNKS.iter())
            .map(|&chunk| {
                parcels_revision(&core.parcels, chunk, &mut scratch);
                published_ground_revision(&queries, outline_box(&core.parcels, &scratch))
            })
            .collect()
    };
    let before = grounds(&mut core);
    assert_eq!(grounds(&mut core), before, "nothing changed, nothing moves");
    // far inside region (-1, -1), more than the regions' 96 m margin from its sides: chunk
    // (-1, -1)'s outlines (the south-west block) lie in that region; (-1, 0)'s and (0, 0)'s do not;
    // (0, -1) draws none
    core.sculpt_terrain_internal(Vector2::new(-330.0, -330.0), 20.0, 3.0);
    let after = grounds(&mut core);
    let moved: Vec<_> = (0..4)
        .filter(|&i| after[i] != before[i])
        .map(|i| TOWN_CHUNKS[i])
        .collect();
    assert_eq!(moved, [[-1, -1]]);
    assert_eq!(after[1], 0, "chunk (0, -1) draws no outline");

    // an edit under the south-west block: laid again, its outlines stand on the new ground
    let queries = published(&mut core);
    let (_, old) = laid_heights(&core, [-1, -1], &queries);
    core.sculpt_terrain_internal(Vector2::new(-100.0, -100.0), 45.0, 4.0);
    let edited = grounds(&mut core);
    assert_ne!(edited[0], after[0]);
    let queries = published(&mut core);
    let (plan, new) = laid_heights(&core, [-1, -1], &queries);
    assert_eq!(new, heights_under_the_core(&mut core, &plan.strips));
    assert_eq!(new.len(), old.len());
    let raised = new.iter().zip(&old).filter(|(n, o)| *n > *o).count();
    assert!(
        raised > 10,
        "the outlines over the raised ground rose: {raised}"
    );
}

// ---------------------------------------------------------------------------------------------
// T2-3: the record on the benchmark city.

// The release record (`docs/parcels.md` 19.15, 19.17): the benchmark city (`PopulatedCity`,
// 30,000 residents, its own terrain), every block filled with each of two land uses through the
// fill gesture's changes and noted, then per chunk the paint mask's build, its revision's hash,
// the parcels' revision, the parcels with their strips, the outline plan (what the core is held
// for since round T2b), the ground revision, the strips laid on the published surface on the
// background pool (the renderer's job) and the outline quads, median and worst of 21 passes, and
// the bytes; in the first pass also the work of the laying on one thread, and the old path's
// heights under the core with the count of points whose height differs from them. Run alone, in
// release.
#[test]
#[ignore = "release record: builds the 30k benchmark city"]
fn drawing_record_on_the_benchmark_city() {
    use crate::nodes::sim::core::PopulatedCity;
    use crate::simulation::parcels::book::ParcelBook;
    use crate::simulation::parcels::paint::{ScanScratch, fill_changes};
    let (mut core, _) = PopulatedCity::build(30_000).into_core();
    core.adopt_pending_cell_lots();
    // the city's builder lays its roads without a publication: its book is made as a load makes
    // it, as round W1's record does
    let world = *core.parcels.world();
    core.parcels = ParcelBook::from_roads(world, &core.region_graph, &core.transit_network.roadbed);
    assert!(
        !core.parcels.store().road_blocks().blocks.is_empty(),
        "the city's blocks"
    );
    core.prepare_site_queries();
    let blocks: Vec<RoadBlock> = core.parcels.store().road_blocks().blocks;
    let base = core.parcels.raster().clone();
    for land_use in [LandUse::ResidentialLow, LandUse::IndustrialLow] {
        // every block filled; the changes written, then noted at once
        *core.parcels.raster_mut() = base.clone();
        let refs: Vec<&RoadBlock> = blocks.iter().collect();
        let (mut scan, mut out, mut all) = (ScanScratch::default(), Vec::new(), Vec::new());
        for block in &blocks {
            let outline = &block.input.outline;
            let Some(local) = inside(outline) else {
                continue;
            };
            let at = [local[0] + block.origin[0], local[1] + block.origin[1]];
            let raster = core.parcels.raster();
            fill_changes(
                raster,
                &refs,
                at,
                Paint::Land(land_use),
                &mut scan,
                &mut out,
            );
            for c in &out {
                core.parcels.raster_mut().set(c.texel, c.new);
            }
            all.extend_from_slice(&out);
        }
        core.parcels.note_paint(&all);
        // the render chunks the paint lies in
        let world = *core.parcels.world();
        let chunks: Vec<[i32; 2]> = (core.parcels.raster().chunks())
            .map(|cell| {
                let corner = world.cell_corner(cell);
                [
                    corner[0].div_euclid(512_000) as i32,
                    corner[1].div_euclid(512_000) as i32,
                ]
            })
            .collect();
        let queries = published(&mut core);
        let one_thread =
            crate::thread_pools::JoinedPool::build(rayon::ThreadPoolBuilder::new().num_threads(1))
                .expect("a one-thread pool");
        let mut times: BTreeMap<&str, Vec<f64>> = BTreeMap::new();
        let mut mask = Box::new([0u8; MASK_BYTES]);
        let (mut parcels, mut strips, mut mesh) = (
            ChunkParcels::default(),
            OutlineStrips::default(),
            OutlineMesh::default(),
        );
        let (mut polygons, mut points, mut vertices, mut painted) = (0, 0, 0, 0u64);
        let (mut differing, mut worst) = (0usize, 0.0f64);
        let mut timed = |name: &'static str, start: Instant| {
            times
                .entry(name)
                .or_default()
                .push(start.elapsed().as_secs_f64() * 1000.0);
        };
        for pass in 0..21 {
            for &chunk in &chunks {
                let book = &core.parcels;
                let start = Instant::now();
                let count = paint_mask(book.raster(), chunk, &mut mask);
                timed("paint mask", start);
                let start = Instant::now();
                std::hint::black_box(mask_revision(&mask));
                timed("paint revision's hash", start);
                let start = Instant::now();
                std::hint::black_box(parcels_revision(book, chunk, &mut parcels));
                timed("parcels revision", start);
                let start = Instant::now();
                parcels_in_chunk(book, chunk, &mut parcels);
                strips.fill(&parcels);
                timed("parcels and strips", start);
                let start = Instant::now();
                let mut plan = OutlinePlan::of(book, chunk);
                timed("the plan, under the core", start);
                let start = Instant::now();
                std::hint::black_box(published_ground_revision(&queries, plan.bounds));
                timed("its ground revision, off the core", start);
                if pass == 0 {
                    let start = Instant::now();
                    one_thread.install(|| plan.lay(&queries, 0.15));
                    timed("heights off the core, one thread (first pass)", start);
                    let laid: Vec<f64> = plan.strips.points.iter().map(|p| p[1]).collect();
                    let start = Instant::now();
                    let reference = heights_under_the_core(&mut core, &plan.strips);
                    timed("heights under the core, the old path (first pass)", start);
                    for (&h, &r) in laid.iter().zip(&reference) {
                        differing += usize::from(h.to_bits() != r.to_bits());
                        worst = worst.max((h - r).abs());
                    }
                }
                let start = Instant::now();
                std::hint::black_box(crate::thread_pools::install_background(|| {
                    plan.lay(&queries, 0.15)
                }));
                timed("heights and quads off the core, the pool", start);
                let start = Instant::now();
                mesh.fill(&plan.strips, 0.15);
                timed("outline quads", start);
                if pass == 0 {
                    painted += u64::from(count);
                    polygons += plan.parcels.starts.len();
                    points += plan.strips.points.len();
                    vertices += mesh.vertices.len();
                }
            }
        }
        eprintln!(
            "T2b record {land_use:?}: {points} points laid off the core, {differing} differ from \
             the old path's heights under the core, worst {worst} m; {} pool threads",
            crate::thread_pools::install_background(rayon::current_num_threads)
        );
        // a vertex: 12 bytes of position, 8 of UV, 8 of UV2, 4 of CUSTOM0; 6 indices of 4 bytes
        // a quad of 4 vertices
        let bytes = vertices as f64 * (32.0 + 6.0);
        eprintln!(
            "T2 record {land_use:?}: {} blocks, {} chunks, {painted} texels painted, {polygons} \
             parcels, {points} outline points, {vertices} quad vertices, {:.0} kB of outlines a \
             chunk, 65.5 kB of paint a chunk",
            blocks.len(),
            chunks.len(),
            bytes / chunks.len() as f64 / 1000.0
        );
        for (name, mut ms) in times {
            ms.sort_by(f64::total_cmp);
            eprintln!(
                "T2 record {land_use:?} {name}: median {:.3} ms, worst {:.3} ms, {} samples",
                ms[ms.len() / 2],
                ms[ms.len() - 1],
                ms.len()
            );
        }
    }
}

// A texel centre inside `outline` (block frame): the middle of the first span of its middle row.
pub(super) fn inside(outline: &[Point]) -> Option<Point> {
    let (lo, hi) = (outline.iter()).fold((i64::MAX, i64::MIN), |(lo, hi), p| {
        (lo.min(p[1]), hi.max(p[1]))
    });
    let y = (lo + hi) / 2;
    let mut xs: Vec<i128> = Vec::new();
    for i in 0..outline.len() {
        let (a, b) = (outline[i], outline[(i + 1) % outline.len()]);
        if (a[1] <= y) != (b[1] <= y) {
            let t = i128::from(y - a[1]) * i128::from(b[0] - a[0]) / i128::from(b[1] - a[1]);
            xs.push(i128::from(a[0]) + t);
        }
    }
    xs.sort_unstable();
    let x = ((xs.first()? + xs.get(1)?) / 2) as i64;
    holds(outline, [x, y]).then_some([x, y])
}
