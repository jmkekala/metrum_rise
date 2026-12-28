// SPDX-License-Identifier: GPL-3.0-or-later

//! Portal rows in the graded terrain (`TERRAIN-07-C`, `ROAD-61` round R8): no cone reaches past
//! a tunnel's portal row, the approach's retained seams leave the hill beside it natural (round
//! R8e), pruned equals unpruned with it, the queries answer what the bake packs, and a tunnel
//! edit selects every tile it alters.

use super::site_fixtures::structure_mouth;
use super::fixtures::{assert_exact_pruning, bake_with};
use super::tile::Evaluation;
use super::*;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::roadbed::RoadbedSystem;
use crate::simulation::network::types::EdgeClass;

fn compiled(graph: &RegionGraph) -> RoadbedSystem {
    let mut roadbed = RoadbedSystem::new(64.0);
    roadbed.compile_dirty(graph);
    assert!(roadbed.failed_nodes().is_empty(), "fixture nodes compile");
    roadbed
}

fn tiles(half: i32) -> Vec<TileKey> {
    (-half..half)
        .flat_map(|x| (-half..half).map(move |z| TileKey { x, z }))
        .collect()
}

// test: the tunnel continuing a road level into a 1:2 hill, its portal row at x = 0. Past the row
// the graded ground is the hill itself out to the cap, over the bore and beside it; before the
// row the approach's seams are retained (round R8e), so beside the approach the ground is the
// hill too, and under the deck at the row the ground continues the hill. Pruned equals unpruned
// at every level, batch, order and worker count, and every `GL0` lattice point's packed value is
// the query's.
#[test]
fn no_cone_reaches_past_a_portal_row() {
    let (graph, terrain) = structure_mouth(EdgeClass::Tunnel, 0.5);
    let roadbed = compiled(&graph);
    let tiles = tiles(2);
    let gl0 = [TileKey { x: 0, z: 0 }, TileKey { x: 0, z: -1 }];
    assert_exact_pruning(&terrain, &roadbed, &NoSites, &tiles, &gl0, "tunnel portal");
    let surface = GradedSurface {
        terrain: &terrain,
        roadbed: &roadbed,
        sites: &NoSites,
        query_index: None,
    };
    let mut scratch = QueryScratch::default();
    let hill = |x: f64| 0.5 * (x + 20.0).max(0.0);
    // On `GL0` lattice points past the row, over the bore and beside it.
    for x in [0.5, 1.0, 5.0, 20.0, 40.0, 63.0] {
        for z in [-30.0, -6.0, -2.0, 0.0, 2.0, 6.0, 30.0] {
            let ground = surface.ground_height_at(x, z, &mut scratch);
            assert!(
                (ground - hill(x)).abs() < 1e-9,
                "({x}, {z}): ground {ground}, hill {}",
                hill(x)
            );
            assert_eq!(surface.surface_height_at(x, z, &mut scratch), ground);
        }
    }
    // Before the row the approach's seams are retained: 2 m before the row the hill stands
    // natural beside the approach, where the walls close it down to the road.
    for z in [-7.0, -4.0, 4.0, 7.0] {
        let beside = surface.ground_height_at(-2.0, z, &mut scratch);
        assert!((beside - hill(-2.0)).abs() < 1e-9, "beside the approach at z {z}: {beside}");
    }
    // Under the approach's deck at the row, where the mask discards the terrain, the ground
    // continued across the mouth is the far side's, the hill: the step down to the deck lies
    // over the approach, not in the lining's mouth.
    for x in [-1.0, -0.5] {
        let continued = surface.ground_height_at(x, 0.0, &mut scratch);
        // The rendered value: the base plus the packed `f32` delta.
        assert!(
            (continued - hill(x)).abs() < 1e-5,
            "under the deck at ({x}, 0): {continued}"
        );
    }
    let payloads = bake_with(
        &terrain,
        &roadbed,
        &NoSites,
        &tiles,
        Level::Gl0,
        Evaluation::Lanes,
    );
    for payload in &payloads {
        let origin = payload.tile.origin();
        for j in 0..payload.samples[1] {
            for i in 0..payload.samples[0] {
                let (x, z) = (
                    origin[0] + (i as f64 - 1.0) * 0.5,
                    origin[1] + (j as f64 - 1.0) * 0.5,
                );
                if !(-12.0..=12.0).contains(&x) || z.abs() > 12.0 {
                    continue;
                }
                let texel = payload.texels[j * payload.samples[0] + i];
                let base = surface.base_height_at(x, z, &mut scratch);
                let packed = base + f64::from(texel[0]);
                let ground = surface.ground_height_at(x, z, &mut scratch);
                assert_eq!(
                    packed,
                    base + f64::from((ground - base) as f32),
                    "({x}, {z})"
                );
                if x > 0.0 {
                    assert_eq!(texel[0], 0.0, "({x}, {z}) past the row");
                }
            }
        }
    }
}

// test: turning the continuation of the road into the hill from a bridge into a tunnel and
// back (its chains and wall run stay the same bits, so only the portal rows change), and from
// a road into a tunnel, selects every tile whose texels, seam row or walls change, and not all,
// at `GL0` and `GL2`.
#[test]
fn portal_edits_select_every_tile_they_alter() {
    let tiles = tiles(3);
    for (from, to) in [
        (EdgeClass::Bridge, EdgeClass::Tunnel),
        (EdgeClass::Tunnel, EdgeClass::Bridge),
        (EdgeClass::Standard, EdgeClass::Tunnel),
    ] {
        let (before_graph, terrain) = structure_mouth(from, 0.5);
        let (after_graph, _) = structure_mouth(to, 0.5);
        let before = compiled(&before_graph);
        let mut after = before.clone();
        drop(after.take_terrain_changes());
        after.mark_edge_dirty(1);
        for node in 0..3 {
            after.mark_node_dirty(node);
        }
        after.compile_dirty(&after_graph);
        assert!(after.failed_nodes().is_empty());
        let changes = after.take_terrain_changes();
        for level in [Level::Gl0, Level::Gl2] {
            let old = bake_with(
                &terrain,
                &before,
                &NoSites,
                &tiles,
                level,
                Evaluation::Lanes,
            );
            let new = bake_with(&terrain, &after, &NoSites, &tiles, level, Evaluation::Lanes);
            let mut dirty = Vec::new();
            dirty_tiles_for_road_changes(
                &terrain,
                &before,
                &after,
                &NoSites,
                &changes,
                level,
                &mut SelectScratch::default(),
                &mut dirty,
            );
            let mut changed = 0;
            for (old, new) in old.iter().zip(&new) {
                if old.texels != new.texels || old.seams != new.seams || old.walls != new.walls {
                    changed += 1;
                    assert!(
                        dirty.contains(&old.tile),
                        "{from:?} to {to:?} {level:?}: {:?}",
                        old.tile
                    );
                }
            }
            assert!(
                changed > 0 && dirty.len() < tiles.len(),
                "{from:?} to {to:?} {level:?}: {changed} changed, {} selected",
                dirty.len()
            );
        }
    }
}

// test (`ROAD-61` round R8e): a span turned into a tunnel's approach keeps its chains' bits,
// but its seams are retained, so a tile beyond the cap of the portal row whose window holds
// them gathers other inputs and is not adopted from a held bake of the bridge's.
#[test]
fn an_approach_changes_the_inputs_of_its_far_tiles() {
    let inputs = |class: EdgeClass| {
        let (graph, terrain) = structure_mouth(class, 0.5);
        let roadbed = compiled(&graph);
        let mut out = TileInputs::default();
        tile_inputs(&terrain, &roadbed, &NoSites, TileKey { x: -3, z: 0 }, Level::Gl0, &mut out)
            .expect("inputs");
        out
    };
    let (bridge, tunnel) = (inputs(EdgeClass::Bridge), inputs(EdgeClass::Tunnel));
    assert_eq!(bridge.triangles, tunnel.triangles);
    assert!(!bridge.seams.is_empty());
    assert_eq!(tunnel.seams[..bridge.seams.len()], bridge.seams[..]);
    assert!(tunnel.seams.len() > bridge.seams.len(), "the retained seams are inputs");
    assert_ne!(bridge, tunnel);
}

// The road seams of `roadbed`'s tunnel approaches (`ROAD-61` round R8e), as the bake reads them.
fn retained_seams(roadbed: &RoadbedSystem) -> Vec<super::seams::Seam> {
    let mut pieces = Vec::new();
    let mut out = Vec::new();
    let all = [-1.0e4, -1.0e4, 1.0e4, 1.0e4];
    roadbed.for_each_grounded_seam_in_bounds(all, &mut pieces, |[a, b], retained| {
        if retained {
            out.push(super::seams::Seam {
                retained,
                ..super::seams::road_seam(a, b)
            });
        }
    });
    out
}

// test (`ROAD-61` round R8e): along the approach's cut every `GL0` and `GL2` lattice point within
// the band of a retained seam names a road seam, its `sdf` that seam's exact signed distance,
// negative under the road: the exact mask discards on the seam line, which the trough's walls
// stand on. (The option T prototype hid the approach's seams there: every trough texel was
// unnamed, its `sdf` the band, and the mask cut a zigzag beside the walls.)
#[test]
fn trough_texels_name_their_seam() {
    let (graph, terrain) = structure_mouth(EdgeClass::Tunnel, 0.5);
    let roadbed = compiled(&graph);
    let retained = retained_seams(&roadbed);
    assert!(retained.len() >= 4, "the approach's chains are retained");
    let cell_m = f64::from(terrain.cell_size_m());
    for level in [Level::Gl0, Level::Gl2] {
        let (band, spacing) = (level.band_m(cell_m), level.spacing_m(cell_m));
        let payloads = bake_with(&terrain, &roadbed, &NoSites, &tiles(2), level, Evaluation::Lanes);
        let mut named = 0;
        for payload in &payloads {
            let origin = payload.tile.origin();
            for j in 0..payload.samples[1] {
                for i in 0..payload.samples[0] {
                    let (x, z) = (
                        origin[0] + (i as f64 - 1.0) * spacing,
                        origin[1] + (j as f64 - 1.0) * spacing,
                    );
                    // The cut, short of the portal row's band, where the row is named instead.
                    if !(-19.0..=-band - 0.5).contains(&x) {
                        continue;
                    }
                    let nearest = retained
                        .iter()
                        .map(|seam| seam.at(x, z).distance)
                        .fold(f64::INFINITY, f64::min);
                    if nearest >= band {
                        continue;
                    }
                    let texel = payload.texels[j * payload.samples[0] + i];
                    assert!(texel[2] >= 0.0, "{level:?} ({x}, {z}) {nearest} m from the seam");
                    assert_eq!(
                        texel[1].abs(),
                        nearest as f32,
                        "{level:?} ({x}, {z}): the sdf is the seam's distance"
                    );
                    named += 1;
                }
            }
        }
        assert!(named > 50, "{level:?}: {named} trough texels");
    }
}

// test (`ROAD-61` round R8e): the trough's walls along the approach of `structure_mouth`'s tunnel
// with a 2 m bump on the base 72 m before the row. Every face on a retained seam stands from the
// skirt's depth below the seam (round R8g) up to the ground, its top within 1 mm of the higher of
// the base and the road at both ends (the ground is natural on both sides of a retained seam, so
// no sawtooth), and faces stand exactly where the road runs below the ground: from where the
// hill's foot rises above the road up to the row, and again over the bump, on both sides of the
// road, none between and none on a fill.
#[test]
fn the_trough_is_walled_where_the_road_runs_below_the_ground() {
    let (graph, mut terrain) = structure_mouth(EdgeClass::Tunnel, 0.5);
    // Base lattice x index 23 is x = -72 (8 m cells from x = -256).
    for z in 0..65 {
        terrain.set_height(23, z, 2.0);
    }
    let roadbed = compiled(&graph);
    let retained = retained_seams(&roadbed);
    let surface = GradedSurface {
        terrain: &terrain,
        roadbed: &roadbed,
        sites: &NoSites,
        query_index: None,
    };
    let mut scratch = QueryScratch::default();
    let payloads = bake_with(&terrain, &roadbed, &NoSites, &tiles(2), Level::Gl0, Evaluation::Lanes);
    let (mut hill_from, mut sides, mut bump) = (f64::INFINITY, [0, 0], 0);
    for payload in &payloads {
        let origin = payload.tile.origin();
        for face in &payload.walls {
            let ends = [face.a, face.b]
                .map(|p| (f64::from(p[0]) + origin[0], f64::from(p[1]) + origin[1]));
            let Some(seam) = retained
                .iter()
                .find(|seam| ends.iter().all(|&(x, z)| seam.at(x, z).distance < 1e-3))
            else {
                continue;
            };
            for (k, &(x, z)) in ends.iter().enumerate() {
                let h = seam.at(x, z).height;
                let base = surface.base_height_at(x, z, &mut scratch);
                let case = format!("({x}, {z}): seam {h}, base {base}, face {face:?}");
                let foot = h - crate::simulation::network::roadbed::SKIRT_DEPTH_M;
                assert!((f64::from(face.bottom[k]) - foot).abs() < 1e-3, "{case}");
                assert!((f64::from(face.top[k]) - base.max(h)).abs() < 1e-3, "{case}: top");
            }
            assert!(
                (0..2).any(|k| face.top[k] > face.bottom[k]),
                "a face without height: {face:?}"
            );
            let (x, z) = (0.5 * (ends[0].0 + ends[1].0), 0.5 * (ends[0].1 + ends[1].1));
            if x > -40.0 {
                hill_from = hill_from.min(ends[0].0.min(ends[1].0));
                sides[usize::from(z > 0.0)] += 1;
            } else {
                assert!((-80.0..=-60.0).contains(&x), "a face at ({x}, {z}) between the cuts");
                bump += 1;
            }
        }
    }
    // The walls end where the ground meets the road. The hill's foot at x = -20 lies between the
    // 8 m base samples at -24 (height 0) and -16 (2 m, then 1:2 on), so the bilinear base rises
    // at 1:4 from x = -24 and reaches a road edge below 2 m at 4 h beyond.
    let edge = retained.iter().map(|seam| seam.a[1]).fold(f64::NEG_INFINITY, f64::max);
    assert!(edge < 2.0, "the road's edge {edge} m lies below the -16 m sample");
    let meets = -24.0 + edge / 0.25;
    assert!(
        (hill_from - meets).abs() <= 0.5,
        "the walls start at {hill_from}, the ground meets the road at {meets}"
    );
    assert!(sides[0] > 10 && sides[1] > 10 && bump > 4, "{sides:?} {bump}");
}

// test (`ROAD-61` round R8g): the road's edge lies inside every trough wall face, so a ray from
// the road grazing the corner where the face meets the deck strikes the face's interior. The
// faces stood on the edge before, meeting the deck in a T-junction between two meshes: on the
// user's dump B two such rays (1 mm above and 0.5 mm below the edge) passed between the face and
// the deck and its skirt into the void under the hill, two sky pixels. Each face stands from the
// skirt's bottom, `SKIRT_DEPTH_M` below the edge, and the ground at or above the edge at both
// ends, so the overlap stays behind the deck and under the hill.
#[test]
fn the_roads_edge_lies_inside_every_trough_wall() {
    use crate::simulation::network::roadbed::SKIRT_DEPTH_M;
    let (graph, terrain) = structure_mouth(EdgeClass::Tunnel, 0.5);
    let roadbed = compiled(&graph);
    let retained = retained_seams(&roadbed);
    let payloads = bake_with(
        &terrain,
        &roadbed,
        &NoSites,
        &tiles(2),
        Level::Gl0,
        Evaluation::Lanes,
    );
    let mut faces = 0;
    for payload in &payloads {
        let origin = payload.tile.origin();
        for face in &payload.walls {
            let ends = [face.a, face.b]
                .map(|p| (f64::from(p[0]) + origin[0], f64::from(p[1]) + origin[1]));
            let Some(seam) = retained
                .iter()
                .find(|seam| ends.iter().all(|&(x, z)| seam.at(x, z).distance < 1e-3))
            else {
                continue;
            };
            for (k, &(x, z)) in ends.iter().enumerate() {
                let h = seam.at(x, z).height;
                let (bottom, top) = (f64::from(face.bottom[k]), f64::from(face.top[k]));
                assert!(
                    bottom <= h - SKIRT_DEPTH_M + 1e-4 && top >= h - 1e-4,
                    "({x}, {z}): edge {h} outside the face {face:?}"
                );
            }
            faces += 1;
        }
    }
    assert!(faces > 20, "{faces} trough faces");
}

// test (`ROAD-61` rounds R8e, R8f): the row wall above the collar's flat top. On the 1:2 hill the
// hill at the portal row stands 10 m above the deck and the row wall closes it from the top
// (`COLLAR_HEIGHT_M` above the row) up to the ground along the whole row; on the 1:4 hill it
// stands 5 m above the deck, exactly the collar's top, and no face stands on the row.
#[test]
fn the_hill_meets_the_collar() {
    use crate::simulation::network::roadbed::COLLAR_HEIGHT_M;
    for (slope, walled) in [(0.5f32, true), (0.25, false)] {
        let (graph, terrain) = structure_mouth(EdgeClass::Tunnel, slope);
        let roadbed = compiled(&graph);
        let payloads = bake_with(&terrain, &roadbed, &NoSites, &tiles(2), Level::Gl0, Evaluation::Lanes);
        let hill = f64::from(slope) * 20.0;
        let mut length = 0.0;
        for payload in &payloads {
            let origin = payload.tile.origin();
            for face in &payload.walls {
                let ends = [face.a, face.b]
                    .map(|p| (f64::from(p[0]) + origin[0], f64::from(p[1]) + origin[1]));
                if ends.iter().any(|&(x, _)| x.abs() > 1e-4) {
                    continue;
                }
                for k in 0..2 {
                    let bottom = f64::from(face.bottom[k]);
                    assert!(bottom >= COLLAR_HEIGHT_M - 1e-3, "{face:?}: below the top");
                    assert!((f64::from(face.top[k]) - hill).abs() < 1e-3, "{face:?}: the hill");
                }
                length += (ends[1].0 - ends[0].0).hypot(ends[1].1 - ends[0].1);
            }
        }
        if walled {
            assert!(length > 6.9, "the row wall spans the row: {length} m");
        } else {
            assert_eq!(length, 0.0, "no row wall at the collar's top");
        }
    }
}
