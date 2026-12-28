// SPDX-License-Identifier: GPL-3.0-or-later

//! `TERRAIN-07-C` acceptance: pads at their support height bitwise, material classes against the
//! legacy paving partition, exact pruning with sites and walls, site change selection, and the
//! conflict walls closing the step at the lower road.

use super::grade::{CAP_M, TIE_IN_SLOPE};
use super::seams::Seam;
use super::graded_sites::polygon_holds;
use super::tests::{assert_exact_pruning, bake_with};
use super::tile::{Evaluation, lattice};
use super::*;
use crate::assets::SiteSurfaceMaterial;
use crate::simulation::buildings::allocator::{
    BuildingSiteSurfaceClient, SiteChange, SiteRamp, TestSiteClient, resolve_ramps,
    site_footprint_contains,
};
use crate::simulation::buildings::allocator::outline::OutlineRing;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::roadbed::RoadbedSystem;
use crate::simulation::network::roadbed::fixtures::{SLOPE, road_edge, t_junction};
use crate::simulation::network::types::NodeType;
use crate::simulation::terrain::TerrainSystem;
use godot::prelude::{Vector2, Vector3};
use std::time::Instant;

/// One test site: support footprint, support height, surfaces in authored order and ramps
/// (`TERRAIN-78`).
#[derive(Clone, Debug)]
pub(crate) struct TestSite {
    pub(crate) footprint: Vec<Vector2>,
    pub(crate) height: f32,
    pub(crate) surfaces: Vec<(SiteSurfaceMaterial, Vec<Vector2>)>,
    pub(crate) ramps: Vec<SiteRamp>,
}

impl TestSite {
    fn bounds(&self) -> [f32; 4] {
        let ramps = self
            .ramps
            .iter()
            .flat_map(|ramp| &ramp.rulings)
            .flat_map(|ruling| [ruling.pad, ruling.road]);
        self.footprint
            .iter()
            .copied()
            .chain(self.surfaces.iter().flat_map(|(_, polygon)| polygon).copied())
            .chain(ramps)
            .fold(
                [
                    f32::INFINITY,
                    f32::INFINITY,
                    f32::NEG_INFINITY,
                    f32::NEG_INFINITY,
                ],
                |[a, b, c, d], p| [a.min(p.x), b.min(p.y), c.max(p.x), d.max(p.y)],
            )
    }

    /// The site's side of a change.
    pub(crate) fn change(&self) -> SiteChange {
        SiteChange {
            bounds: self.bounds(),
            support_height_m: self.height,
            ramp_heights_m: self
                .ramps
                .iter()
                .flat_map(|ramp| &ramp.rulings)
                .fold([self.height; 2], |[lo, hi], r| {
                    [lo.min(r.road_height_m), hi.max(r.road_height_m)]
                }),
        }
    }
}

/// Test sites, answered by a scan of the list (test-only; the allocator uses its chunk index).
#[derive(Clone, Debug, Default)]
pub(crate) struct TestSites(pub(crate) Vec<TestSite>);

impl SiteSource for TestSites {
    fn ready(&self) -> bool {
        true
    }

    fn sites_in_bounds(&self, rect: [f64; 4], out: &mut SiteBuffer) {
        for site in &self.0 {
            let b = site.bounds().map(f64::from);
            if b[0] <= rect[2] && rect[0] <= b[2] && b[1] <= rect[3] && rect[1] <= b[3] {
                out.push_site(&site.footprint, site.height);
                for (material, polygon) in &site.surfaces {
                    out.push_surface(*material, polygon);
                }
                for ramp in &site.ramps {
                    out.push_ramp(ramp.facing, &ramp.rulings, ramp.eased);
                }
            }
        }
    }
}

/// A rectangle of half sizes `half` centred at `centre`, turned by `degrees`, as corners.
pub(crate) fn rectangle(centre: [f32; 2], half: [f32; 2], degrees: f32) -> Vec<Vector2> {
    let (s, c) = degrees.to_radians().sin_cos();
    [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]]
        .iter()
        .map(|[u, v]| {
            let (x, z) = (u * half[0], v * half[1]);
            Vector2::new(centre[0] + c * x - s * z, centre[1] + s * x + c * z)
        })
        .collect()
}

// A 65 x 65 heightmap of 8 m cells (a legal 512 m world) on the sloped road plane.
fn sloped_terrain() -> TerrainSystem {
    let mut terrain = TerrainSystem::with_chunking(65, 65, 8.0, 65, 0.0);
    for z in 0..65 {
        for x in 0..65 {
            let wx = x as f32 * 8.0 - 256.0;
            terrain.set_height(x, z, SLOPE * wx);
        }
    }
    terrain
}

fn compiled(graph: &RegionGraph) -> RoadbedSystem {
    let mut roadbed = RoadbedSystem::new(64.0);
    roadbed.compile_dirty(graph);
    assert!(roadbed.failed_nodes().is_empty(), "fixture nodes compile");
    roadbed
}

// Three sites north of the sloped T's trunk: a turned house with an asphalt frontage apron that
// leaves its pad for the road and an overlapping concrete walk (authored order decides), a
// level pad with a non-convex concrete yard, and a pad 6 m above the road 5 m from its
// sidewalk, whose lower bound walls the road.
pub(crate) fn fixture_sites() -> TestSites {
    let turned = rectangle([14.0, -21.0], [7.0, 5.0], 12.0);
    let apron = vec![
        Vector2::new(6.5, -15.0),
        Vector2::new(13.0, -15.0),
        Vector2::new(13.0, -9.1),
        Vector2::new(6.5, -9.3),
    ];
    let walk = rectangle([12.0, -14.0], [1.0, 3.0], 0.0);
    let ell = vec![
        Vector2::new(-30.0, -28.0),
        Vector2::new(-20.0, -28.0),
        Vector2::new(-20.0, -24.0),
        Vector2::new(-26.0, -24.0),
        Vector2::new(-26.0, -14.0),
        Vector2::new(-30.0, -14.0),
    ];
    TestSites(vec![
        TestSite {
            footprint: turned,
            height: 0.65,
            surfaces: vec![
                (SiteSurfaceMaterial::Asphalt, apron),
                (SiteSurfaceMaterial::Concrete, walk),
            ],
            ramps: Vec::new(),
        },
        TestSite {
            footprint: rectangle([-25.0, -22.0], [6.0, 7.0], 0.0),
            height: -0.4,
            surfaces: vec![(SiteSurfaceMaterial::Concrete, ell)],
            ramps: Vec::new(),
        },
        TestSite {
            footprint: rectangle([34.0, -14.5], [4.0, 3.0], 0.0),
            height: 6.0,
            surfaces: Vec::new(),
            ramps: Vec::new(),
        },
    ])
}

// A house north of the sloped T's trunk at x = -6, its pad 6 x 8 m at `height` with its front
// edge 2 m behind its lot's front line at z = -5.5, the trunk's outer edge, facing the trunk: its ramp, resolved by the
// allocator against `roadbed` (`TERRAIN-78`).
fn ramp_site(roadbed: &RoadbedSystem, height: f32) -> TestSite {
    let footprint = rectangle([-6.0, -11.5], [3.0, 4.0], 0.0);
    let lot = rectangle([-6.0, -13.5], [5.0, 8.0], 0.0);
    let client = TestSiteClient {
        footprint_world: footprint.clone(),
        lot_footprint_world: [lot[0], lot[1], lot[2], lot[3]],
        support_height_m: height,
        surfaces: Vec::new(),
        walls: None,
        planting_world: Vec::new(),
        front_dir: Vector2::new(0.0, 1.0),
        ramps: Default::default(),
        yard: Default::default(),
        outline: None,
        placed: false,
    };
    TestSite {
        footprint,
        height,
        surfaces: vec![(
            SiteSurfaceMaterial::Concrete,
            rectangle([-6.0, -6.5], [1.5, 1.0], 0.0),
        )],
        ramps: resolve_ramps(&client, roadbed)
            .iter()
            .map(|ramp| SiteRamp {
                facing: ramp.facing,
                rulings: ramp.rulings.to_vec(),
                eased: ramp.eased,
            })
            .collect(),
    }
}

// `TERRAIN-78` bars 3 and 4 at the bake: with a ramp among the sites the pruned bake equals the
// unpruned and scalar ones at any batch, order and worker count; the ramp's samples carry the
// pad bit and its height; the queries answer from the baked lattice bitwise; the gathered
// inputs are the bake's and change with the ramp; and a placement, a removal and a ramp that
// changed with its street select every tile they alter.
#[test]
fn ramps_bake_exactly_read_back_and_select_their_tiles() {
    let (graph, terrain) = (t_junction(true), sloped_terrain());
    let roadbed = compiled(&graph);
    let edge = roadbed.exposed_height_at(-6.0, -5.0).expect("the trunk's sidewalk");
    let ramp = ramp_site(&roadbed, edge + 0.45);
    assert_eq!(ramp.ramps.len(), 1, "{ramp:?}");
    let mut sites = fixture_sites();
    sites.0.push(ramp.clone());
    let tiles = window_tiles();
    let (conflicts, _) =
        assert_exact_pruning(&terrain, &roadbed, &sites, &tiles, &[TileKey { x: -1, z: -1 }], "ramps");
    assert!(conflicts > 0);
    let payloads = bake_with(&terrain, &roadbed, &sites, &tiles, Level::Gl0, Evaluation::Lanes);
    let surface = GradedSurface {
        terrain: &terrain,
        roadbed: &roadbed,
        sites: &sites,
        query_index: None,
    };
    let mut scratch = QueryScratch::default();
    let mut buffer = SiteBuffer::default();
    buffer.gather(&sites, [-12.0, -16.0, 0.0, -4.0]);
    let (mut held, mut moved) = (0, 0);
    for payload in &payloads {
        let origin = payload.tile.origin();
        let width = payload.samples[0];
        for (k, texel) in payload.texels.iter().enumerate() {
            let (i, j) = (k % width, k / width);
            let (x, z) = (
                origin[0] + (i as f64 - 1.0) * 0.5,
                origin[1] + (j as f64 - 1.0) * 0.5,
            );
            if !(-12.0..=0.0).contains(&x) || !(-16.0..=-4.0).contains(&z) {
                continue;
            }
            let base = surface.base_height_at(x, z, &mut scratch);
            // A point moved onto a walled pad side (`TERRAIN-83`) holds the height where it
            // moves to: the query answers the function at the point itself.
            if texel[3] >= 8192.0 {
                moved += 1;
                continue;
            }
            assert_eq!(
                surface.ground_height_at(x, z, &mut scratch).to_bits(),
                (base + f64::from(texel[0])).to_bits(),
                "the query reads the baked lattice at ({x}, {z})"
            );
            if roadbed.exposed_height_at(x as f32, z as f32).is_some() {
                continue;
            }
            let hold = buffer.hold_at(x, z);
            assert_eq!(pad_bit(*texel), hold.is_some(), "pad bit at ({x}, {z})");
            if let Some(height) = hold
                && buffer.pad_at(x, z) == super::graded_sites::NO_SITE
            {
                held += 1;
                assert_eq!(
                    texel[0].to_bits(),
                    ((height - base) as f32).to_bits(),
                    "ramp height at ({x}, {z})"
                );
                // The trunk is straight: the road edge's height is linear across the rulings.
                let rulings = &ramp.ramps[0].rulings;
                let (a, b) = (rulings[0], rulings[rulings.len() - 1]);
                let u = (x - f64::from(a.road.x)) / f64::from(b.road.x - a.road.x);
                let road = f64::from(a.road_height_m)
                    + u * f64::from(b.road_height_m - a.road_height_m);
                let pad = f64::from(ramp.height);
                let line = pad + (z + 7.5) / (f64::from(a.road.y) + 7.5) * (road - pad);
                assert!((height - line).abs() < 0.02, "({x}, {z}): {height} against {line}");
            }
        }
    }
    assert!(held > 20, "ramp samples {held}");
    eprintln!("TERRAIN-83 ramps fixture: {moved} lattice points moved onto walled pad sides");
    // The inputs are the bake's, and a ramp that changed changes them.
    let mut lowered = sites.clone();
    let last = lowered.0.len() - 1;
    for ruling in &mut lowered.0[last].ramps[0].rulings {
        ruling.road_height_m -= 0.3;
    }
    let lowered_bake = bake_with(&terrain, &roadbed, &lowered, &tiles, Level::Gl0, Evaluation::Lanes);
    let mut differ = 0;
    for (payload, low) in payloads.iter().zip(&lowered_bake) {
        let mut inputs = TileInputs::default();
        tile_inputs(&terrain, &roadbed, &sites, payload.tile, Level::Gl0, &mut inputs).unwrap();
        assert_eq!(inputs, payload.inputs, "{:?}", payload.tile);
        assert_eq!(low.inputs.sites != inputs.sites, low.inputs != inputs);
        if low.texels != payload.texels {
            assert_ne!(low.inputs, inputs, "a changed ramp is never adopted: {:?}", payload.tile);
        }
        differ += usize::from(low.inputs != inputs);
    }
    assert!(differ > 0);
    // Selection: the ramp site placed, removed, and its ramp lowered with its street.
    let mut without = sites.clone();
    without.0.pop();
    let edits = [
        ("ramp placement", without.clone(), sites.clone(), vec![ramp.change()]),
        ("ramp removal", sites.clone(), without, vec![ramp.change()]),
        (
            "ramp change",
            sites.clone(),
            lowered.clone(),
            vec![ramp.change(), lowered.0[last].change()],
        ),
    ];
    let tiles: Vec<TileKey> = (-3..3)
        .flat_map(|x| (-3..3).map(move |z| TileKey { x, z }))
        .collect();
    for (name, before, after, changes) in edits {
        for level in [Level::Gl0, Level::Gl2] {
            let old = bake_with(&terrain, &roadbed, &before, &tiles, level, Evaluation::Lanes);
            let new = bake_with(&terrain, &roadbed, &after, &tiles, level, Evaluation::Lanes);
            let mut dirty = Vec::new();
            dirty_tiles_for_site_changes(
                &terrain,
                &roadbed,
                &after,
                &changes,
                level,
                &mut SelectScratch::default(),
                &mut dirty,
            );
            let mut changed = 0;
            for (old, new) in old.iter().zip(&new) {
                if old.texels != new.texels || old.edges != new.edges || old.walls != new.walls {
                    changed += 1;
                    assert!(dirty.contains(&old.tile), "{name} {level:?}: {:?}", old.tile);
                }
            }
            assert!(changed > 0, "{name} {level:?} changes tiles");
        }
    }
}

fn window_tiles() -> Vec<TileKey> {
    (-2..2)
        .flat_map(|x| (-2..2).map(move |z| TileKey { x, z }))
        .collect()
}

const LEVELS: [Level; 4] = [Level::Gl0, Level::Gl1, Level::Gl2, Level::Gl3 { step: 2 }];

/// Bakes one GL0 tile with a named row for each of the requested material sides.
pub(crate) fn bake_edge_capacity_fixture(edges: usize) -> Result<TilePayload, BakeError> {
    let terrain = TerrainSystem::with_chunking(65, 65, 8.0, 65, 0.0);
    let roadbed = RoadbedSystem::new(64.0);
    let surfaces = (0..edges / 4)
        .map(|index| {
            let x = 1.0 + (index % 12) as f32 * 5.0;
            let z = 1.0 + (index / 12) as f32 * 5.0;
            let mut ring = vec![
                Vector2::new(x, z),
                Vector2::new(x + 3.0, z),
                Vector2::new(x + 3.0, z + 3.0),
                Vector2::new(x, z + 3.0),
            ];
            // A single chamfer puts one more named side on the same half-metre lattice.
            if index == 0 && edges % 4 == 1 {
                ring[2].y -= 1.0;
                ring.insert(3, Vector2::new(x + 2.0, z + 3.0));
            }
            (SiteSurfaceMaterial::LotAsphalt, ring)
        })
        .collect();
    let sites = TestSites(vec![TestSite {
        footprint: Vec::new(),
        height: 0.0,
        surfaces,
        ramps: Vec::new(),
    }]);
    let mut payloads = Vec::new();
    bake_tiles(
        &terrain,
        &roadbed,
        &sites,
        &[TileKey::default()],
        Level::Gl0,
        &mut payloads,
    )?;
    Ok(payloads.pop().expect("tile with material edges"))
}

/// The class and edge row index of a texel's material word under its pad mark, as the shader
/// reads it. Class code 7 carries the actual class in the edge field for the 512th edge.
pub(crate) fn material_word(texel: [f32; 4]) -> (u8, i32) {
    let word = texel[3] as i32 & 8191;
    if word & 7 == 7 {
        ((word / 16 - 1) as u8, 511)
    } else {
        ((word & 7) as u8, word / 16 - 1)
    }
}

/// Whether a texel's material word carries the pad bit (`TERRAIN-74`).
pub(crate) fn pad_bit(texel: [f32; 4]) -> bool {
    texel[3] as i32 & 8 != 0
}

fn class_of(material: Option<SiteSurfaceMaterial>) -> u8 {
    match material {
        None => 0,
        Some(SiteSurfaceMaterial::Asphalt) => 1,
        Some(SiteSurfaceMaterial::Concrete) => 2,
        Some(SiteSurfaceMaterial::Gravel) => 3,
        Some(SiteSurfaceMaterial::LotAsphalt) => 4,
    }
}

// A partition ring in the coordinates the lattice tests use.
type MaterialRing = (SiteSurfaceMaterial, Vec<[f64; 2]>);

fn world_ring(points: &[Vector2]) -> Vec<[f64; 2]> {
    points.iter().map(|p| [f64::from(p.x), f64::from(p.y)]).collect()
}

fn partition_at(rings: &[MaterialRing], x: f64, z: f64) -> Option<SiteSurfaceMaterial> {
    rings
        .iter()
        .find(|(_, ring)| polygon_holds(ring, x, z))
        .map(|(material, _)| *material)
}

// Each primary ring replaces one authored vertex with the points of an arc. Close the arc
// through that vertex to bound the actual cut or fill. An extra ring is itself a corner fill.
fn corner_patches(authored: &[Vector2], ring: &OutlineRing, out: &mut Vec<Vec<[f64; 2]>>) {
    let mut authored = world_ring(authored);
    let first = authored[0];
    let area: f64 = authored
        .windows(2)
        .map(|p| {
            (p[0][0] - first[0]) * (p[1][1] - first[1])
                - (p[0][1] - first[1]) * (p[1][0] - first[0])
        })
        .sum();
    if area < 0.0 {
        authored.reverse();
    }
    let drawn = world_ring(&ring.points);
    let mut i = 0;
    for corner in authored {
        if drawn[i] != corner {
            let first = i;
            while ring.radii[i] != 0.0 {
                i += 1;
            }
            assert!(i > first, "replacement of {corner:?} has an arc");
            let mut patch = vec![corner];
            patch.extend_from_slice(&drawn[first..=i]);
            out.push(patch);
        }
        i += 1;
    }
    assert_eq!(i, drawn.len(), "every drawn point belongs to an authored vertex");
}

/// Checks the authored point reader and the drawn raster against their respective polygons at
/// every sample, and proves every class change lies in a corner's cut or fill.
pub(crate) fn assert_paving_partitions<'a>(
    terrain: &TerrainSystem,
    payloads: &[TilePayload],
    level: Level,
    source: &impl SiteSource,
    sites: impl IntoIterator<Item = (&'a [BuildingSiteSurfaceClient], Option<&'a [OutlineRing]>)>,
) -> (usize, usize, usize) {
    let (mut authored, mut drawn, mut patches) = (Vec::new(), Vec::new(), Vec::new());
    for (surfaces, outline) in sites {
        let surfaces_as_rings = || {
            surfaces.iter().map(|s| (s.material, world_ring(&s.vertices_world)))
        };
        authored.extend(surfaces_as_rings());
        if let Some(rings) = outline {
            for (i, ring) in rings.iter().enumerate() {
                let surface = &surfaces[ring.surface];
                let polygon = world_ring(&ring.points);
                if i < surfaces.len() {
                    assert_eq!(ring.surface, i);
                    corner_patches(&surface.vertices_world, ring, &mut patches);
                } else {
                    patches.push(polygon.clone());
                }
                drawn.push((surface.material, polygon));
            }
        } else {
            drawn.extend(surfaces_as_rings());
        }
    }
    let (mut xs, mut zs) = (Vec::new(), Vec::new());
    let mut reader = SiteBuffer::default();
    let (mut authored_paved, mut drawn_paved, mut changed) = (0, 0, 0);
    for payload in payloads {
        lattice(terrain, payload.tile, level, &mut xs, &mut zs);
        reader.gather_unordered(source, [xs[0], zs[0], xs[xs.len() - 1], zs[zs.len() - 1]]);
        for (j, &z) in zs.iter().enumerate() {
            for (i, &x) in xs.iter().enumerate() {
                let want_authored = partition_at(&authored, x, z);
                let want_drawn = partition_at(&drawn, x, z);
                assert_eq!(reader.material_at(x, z), want_authored, "authored class at ({x}, {z})");
                let (class, _) = material_word(payload.texels[j * xs.len() + i]);
                assert_eq!(class, class_of(want_drawn), "drawn class at ({x}, {z})");
                authored_paved += usize::from(want_authored.is_some());
                drawn_paved += usize::from(class != 0);
                if want_authored != want_drawn {
                    assert!(
                        patches.iter().any(|patch| polygon_holds(patch, x, z)),
                        "class at ({x}, {z}) changed from {want_authored:?} to {want_drawn:?} outside every corner",
                    );
                    changed += 1;
                }
            }
        }
    }
    (authored_paved, drawn_paved, changed)
}

/// Asserts that every lattice point of `payloads` (at `level` over `terrain`) inside `area`
/// takes the first authored surface's material class and that the class is 0 outside `area`.
/// Returns the points checked and how many were paved.
pub(crate) fn assert_classes_match_partition(
    terrain: &TerrainSystem,
    payloads: &[TilePayload],
    level: Level,
    surfaces: &[BuildingSiteSurfaceClient],
    area: [f32; 4],
) -> (usize, usize) {
    let (mut xs, mut zs) = (Vec::new(), Vec::new());
    let (mut checked, mut paved) = (0, 0);
    for payload in payloads {
        lattice(terrain, payload.tile, level, &mut xs, &mut zs);
        for (j, &z) in zs.iter().enumerate() {
            for (i, &x) in xs.iter().enumerate() {
                let (class, _) = material_word(payload.texels[j * xs.len() + i]);
                let inside = x >= f64::from(area[0])
                    && x <= f64::from(area[2])
                    && z >= f64::from(area[1])
                    && z <= f64::from(area[3]);
                if !inside {
                    assert_eq!(class, 0, "paved outside the surfaces at ({x}, {z})");
                    continue;
                }
                let expected = surfaces
                    .iter()
                    .find(|surface| {
                        let polygon: Vec<_> = surface
                            .vertices_world
                            .iter()
                            .map(|point| [f64::from(point.x), f64::from(point.y)])
                            .collect();
                        polygon_holds(&polygon, x, z)
                    })
                    .map_or(0, |surface| class_of(Some(surface.material)));
                assert_eq!(
                    class, expected,
                    "class at ({x}, {z}) of {:?}", payload.tile
                );
                checked += 1;
                paved += usize::from(class != 0);
            }
        }
    }
    (checked, paved)
}

fn surface_clients(sites: &TestSites, order: &[usize]) -> Vec<BuildingSiteSurfaceClient> {
    order
        .iter()
        .flat_map(|&i| sites.0[i].surfaces.iter())
        .map(|(material, polygon)| BuildingSiteSurfaceClient {
            material: *material,
            setback: false,
            name: String::new(),
            vertices_world: polygon.clone(),
        })
        .collect()
}

#[test]
fn polygon_holds_is_closed_and_exact_on_lattice_points() {
    let square = [[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]];
    let ell = [
        [0.0, 0.0],
        [2.0, 0.0],
        [2.0, 1.0],
        [1.0, 1.0],
        [1.0, 2.0],
        [0.0, 2.0],
    ];
    for (x, z, inside_square, inside_ell) in [
        (1.0, 1.0, true, true),
        (0.0, 0.0, true, true),
        (2.0, 1.0, true, true),
        (1.5, 1.5, true, false),
        (1.0, 1.5, true, true),
        (2.5, 1.0, false, false),
        (-0.5, 0.5, false, false),
    ] {
        assert_eq!(
            polygon_holds(&square, x, z),
            inside_square,
            "square ({x}, {z})"
        );
        assert_eq!(polygon_holds(&ell, x, z), inside_ell, "ell ({x}, {z})");
    }
}

// Samples inside a pad equal its support height bitwise at every level; every lattice point's
// material class is the partition's; the queries report pads and paving.
#[test]
fn pads_hold_their_support_height_and_surfaces_their_partition_class() {
    let (graph, terrain, sites) = (t_junction(true), sloped_terrain(), fixture_sites());
    let roadbed = compiled(&graph);
    let tiles = window_tiles();
    let surface = GradedSurface {
        terrain: &terrain,
        roadbed: &roadbed,
        sites: &sites,
        query_index: None,
    };
    let mut scratch = QueryScratch::default();
    let (mut xs, mut zs) = (Vec::new(), Vec::new());
    for level in LEVELS {
        let payloads = bake_with(&terrain, &roadbed, &sites, &tiles, level, Evaluation::Lanes);
        let mut pad_samples = 0;
        for payload in &payloads {
            lattice(&terrain, payload.tile, level, &mut xs, &mut zs);
            for (j, &z) in zs.iter().enumerate() {
                for (i, &x) in xs.iter().enumerate() {
                    let texel = payload.texels[j * xs.len() + i];
                    let point = Vector2::new(x as f32, z as f32);
                    let Some(site) = sites
                        .0
                        .iter()
                        .find(|site| site_footprint_contains(&site.footprint, point))
                    else {
                        // The pad bit marks pad points only (`TERRAIN-74`).
                        assert!(!pad_bit(texel), "{level:?} off the pads ({x}, {z})");
                        continue;
                    };
                    if texel[1] < 0.0 {
                        assert!(!pad_bit(texel), "{level:?} under a road ({x}, {z})");
                        continue; // a road covers it: the road class comes first
                    }
                    assert!(pad_bit(texel), "{level:?} pad bit ({x}, {z})");
                    let base = surface.base_height_at(x, z, &mut scratch);
                    let want = (f64::from(site.height) - base) as f32;
                    assert_eq!(
                        texel[0].to_bits(),
                        want.to_bits(),
                        "{level:?} pad sample ({x}, {z})"
                    );
                    pad_samples += 1;
                }
            }
        }
        assert!(pad_samples > 0, "{level:?} has pad samples");
        // The partition takes the surfaces in site order; the order between sites only matters
        // where their surfaces overlap, and these do not.
        let surfaces = surface_clients(&sites, &[0, 1, 2]);
        let area = sites
            .0
            .iter()
            .flat_map(|site| site.surfaces.iter().flat_map(|(_, p)| p))
            .fold(
                [
                    f32::INFINITY,
                    f32::INFINITY,
                    f32::NEG_INFINITY,
                    f32::NEG_INFINITY,
                ],
                |[a, b, c, d], p| [a.min(p.x), b.min(p.y), c.max(p.x), d.max(p.y)],
            );
        let (checked, paved) =
            assert_classes_match_partition(&terrain, &payloads, level, &surfaces, area);
        // `GL3`'s 20 m lattice may miss the small surfaces altogether.
        let gl3 = matches!(level, Level::Gl3 { .. });
        assert!(
            checked > 0 && (gl3 || paved > 0),
            "{level:?}: {checked} checked, {paved} paved"
        );
        if level == Level::Gl0 {
            assert!(paved > 400, "GL0 paves the surfaces: {paved}");
        }
    }
    // The queries: a pad inside a footprint, paving on the apron outside it, the walk's overlap
    // with the apron asphalt (authored first).
    assert_eq!(surface.mask_at(14.0, -21.0, &mut scratch), GroundClass::Pad);
    assert_eq!(
        surface.mask_at(-28.0, -16.0, &mut scratch),
        GroundClass::Pad
    );
    assert_eq!(
        surface.mask_at(9.0, -10.0, &mut scratch),
        GroundClass::Paved(SiteSurfaceMaterial::Asphalt)
    );
    assert_eq!(
        surface.mask_at(12.0, -12.0, &mut scratch),
        GroundClass::Paved(SiteSurfaceMaterial::Asphalt)
    );
    let ground = surface.ground_height_at(14.0, -21.0, &mut scratch);
    assert!(
        (ground - 0.65).abs() < 1e-5,
        "the pad renders at its height: {ground}"
    );
}

// Every bake with sites stays exact: pruned equals unpruned bitwise, texels, rows, edges, walls
// and inputs, in any batch, order and worker count.
#[test]
fn site_bakes_prune_exactly() {
    let (graph, terrain, sites) = (t_junction(true), sloped_terrain(), fixture_sites());
    let roadbed = compiled(&graph);
    let gl0 = [TileKey { x: 0, z: -1 }, TileKey { x: -1, z: -1 }];
    let (conflicts, _) =
        assert_exact_pruning(&terrain, &roadbed, &sites, &window_tiles(), &gl0, "sites");
    assert!(conflicts > 0, "the high pad conflicts with the road");
}

// A placement, a removal and a height change select every tile whose bits change, and not all.
#[test]
fn site_changes_select_every_tile_they_alter() {
    let (graph, terrain, sites) = (t_junction(true), sloped_terrain(), fixture_sites());
    let roadbed = compiled(&graph);
    let tiles: Vec<TileKey> = (-3..3)
        .flat_map(|x| (-3..3).map(move |z| TileKey { x, z }))
        .collect();
    let placed = TestSite {
        footprint: rectangle([-18.0, 24.0], [5.0, 6.0], -20.0),
        height: -0.2,
        surfaces: vec![(
            SiteSurfaceMaterial::Asphalt,
            rectangle([-16.0, 15.0], [2.0, 3.0], 0.0),
        )],
        ramps: Vec::new(),
    };
    let mut raised = sites.clone();
    raised.0[0].height = 1.6;
    let mut with_placed = sites.clone();
    with_placed.0.push(placed.clone());
    let mut without_high = sites.clone();
    let high = without_high.0.remove(2);
    let edits = [
        (
            "placement",
            sites.clone(),
            with_placed,
            vec![placed.change()],
        ),
        ("removal", sites.clone(), without_high, vec![high.change()]),
        (
            "height",
            sites.clone(),
            raised.clone(),
            vec![sites.0[0].change(), raised.0[0].change()],
        ),
    ];
    for (name, before, after, changes) in edits {
        for level in [Level::Gl0, Level::Gl2] {
            let old = bake_with(
                &terrain,
                &roadbed,
                &before,
                &tiles,
                level,
                Evaluation::Lanes,
            );
            let new = bake_with(&terrain, &roadbed, &after, &tiles, level, Evaluation::Lanes);
            let mut dirty = Vec::new();
            dirty_tiles_for_site_changes(
                &terrain,
                &roadbed,
                &after,
                &changes,
                level,
                &mut SelectScratch::default(),
                &mut dirty,
            );
            let mut changed = 0;
            for (old, new) in old.iter().zip(&new) {
                if old.texels != new.texels || old.edges != new.edges || old.walls != new.walls {
                    changed += 1;
                    assert!(
                        dirty.contains(&old.tile),
                        "{name} {level:?}: {:?}",
                        old.tile
                    );
                }
            }
            assert!(changed > 0, "{name} {level:?} changes tiles");
            assert!(
                dirty.len() < tiles.len(),
                "{name} {level:?} selects {}",
                dirty.len()
            );
        }
    }
}

/// The walls of `payloads` (`GL0` over `terrain`, `roadbed`, `sites`) close the step at every
/// walled seam: along every road seam in the tiles, sampled every 5 cm, where the highest lower
/// bound of the other seams stands above the seam, a face of the tile holding the point covers
/// it from the seam's height (1 mm) to at least the rendered `GL0` surface there (1 mm) and the
/// graded ground (1 cm); and each face's end is the next face's start or a wall's end. Returns
/// the walled samples and the highest wall.
pub(crate) fn assert_walls_close_the_step(
    terrain: &TerrainSystem,
    roadbed: &RoadbedSystem,
    sites: &impl SiteSource,
    payloads: &[TilePayload],
) -> (usize, f64) {
    let surface = GradedSurface {
        terrain,
        roadbed,
        sites,
        query_index: None,
    };
    let mut scratch = QueryScratch::default();
    let (mut walled, mut highest) = (0, 0.0f64);
    for payload in payloads {
        let origin = payload.tile.origin();
        let rect = [origin[0], origin[1], origin[0] + TILE_M, origin[1] + TILE_M];
        let (mut pieces, mut segments) = (Vec::new(), Vec::new());
        roadbed.grounded_seams_in_bounds(rect, &mut pieces, &mut segments);
        let window = [
            rect[0] - CAP_M - 2.0,
            rect[1] - CAP_M - 2.0,
            rect[2] + CAP_M + 2.0,
            rect[3] + CAP_M + 2.0,
        ];
        let mut all = Vec::new();
        roadbed.grounded_seams_in_bounds(window, &mut pieces, &mut all);
        let mut setters: Vec<Seam> = all
            .iter()
            .map(|[a, b]| super::seams::road_seam(*a, *b))
            .collect();
        let mut buffer = SiteBuffer::default();
        buffer.gather(sites, window);
        buffer.push_pad_seams(&mut setters);
        for [a, b] in &segments {
            let seam = super::seams::road_seam(*a, *b);
            let length = (seam.b[0] - seam.a[0]).hypot(seam.b[2] - seam.a[2]);
            let steps = (length / 0.05).ceil().max(1.0) as usize;
            for step in 0..=steps {
                let t = step as f64 / steps as f64;
                let (x, z) = (
                    seam.a[0] + (seam.b[0] - seam.a[0]) * t,
                    seam.a[2] + (seam.b[2] - seam.a[2]) * t,
                );
                if TileKey::at(x, z) != payload.tile {
                    continue;
                }
                let h = seam.at(x, z).height;
                let lower = setters
                    .iter()
                    .filter(|other| other.key() != seam.key())
                    // Only a seam whose cone can rise above this one at all can set `L` over
                    // it (exact: the others' lower bounds stay below the seam).
                    .filter(|other| {
                        other.height_range().1
                            - TIE_IN_SLOPE
                                * super::prune::box_distance(other.box_xz(), seam.box_xz())
                            > seam.height_range().0 - 1e-6
                    })
                    .map(|other| other.at(x, z))
                    .filter(|at| at.distance <= CAP_M)
                    .map(|at| at.height - TIE_IN_SLOPE * at.distance)
                    .fold(f64::NEG_INFINITY, f64::max);
                if lower <= h + 1e-6 {
                    continue;
                }
                let (lx, lz) = ((x - origin[0]) as f32, (z - origin[1]) as f32);
                let face = payload.walls.iter().find_map(|face| {
                    let (dx, dz) = (face.b[0] - face.a[0], face.b[1] - face.a[1]);
                    let len2 = dx * dx + dz * dz;
                    let s = if len2 > 0.0 {
                        ((lx - face.a[0]) * dx + (lz - face.a[1]) * dz) / len2
                    } else {
                        0.0
                    };
                    let off = (face.a[0] + dx * s - lx).hypot(face.a[1] + dz * s - lz);
                    ((-1e-4..=1.0 + 1e-4).contains(&s) && off < 2e-3)
                        .then_some((face, s.clamp(0.0, 1.0)))
                });
                let Some((face, s)) = face else {
                    panic!(
                        "no wall face at ({x}, {z}) of {:?}: wall {}",
                        payload.tile,
                        lower - h
                    );
                };
                let along = |pair: [f32; 2]| {
                    f64::from(pair[0]) + f64::from(pair[1] - pair[0]) * f64::from(s)
                };
                let (bottom, top) = (along(face.bottom), along(face.top));
                let rendered = surface.ground_height_at(x, z, &mut scratch);
                assert!((bottom - h).abs() < 1e-3, "bottom {bottom} at seam {h}");
                assert!(
                    top >= rendered - 1e-3,
                    "top {top} under the rendered ground {rendered} at ({x}, {z})"
                );
                assert!(
                    top >= lower - 1e-2,
                    "top {top} under the graded ground {lower} at ({x}, {z})"
                );
                walled += 1;
                highest = highest.max(lower - h);
            }
        }
        // Faces chain: each face's end starts the next face of its run.
        for pair in payload.walls.windows(2) {
            let (first, next) = (pair[0], pair[1]);
            if first.b == next.a {
                assert_eq!(first.bottom[1].to_bits(), next.bottom[0].to_bits());
                assert_eq!(first.top[1].to_bits(), next.top[0].to_bits());
            }
        }
    }
    (walled, highest)
}

// T2's decision case: two grounded roads 10 m apart (between their outer chains) with 9 m
// between their heights; the lower road's wall stands 9 - 0.5 x 10 = 4 m and closes the step.
#[test]
fn walls_close_the_step_at_the_lower_road() {
    let road = |graph: &mut RegionGraph, z: f32, y: f32| {
        let a = graph.add_node(Vector3::new(-90.0, y, z), NodeType::Junction);
        let b = graph.add_node(Vector3::new(90.0, y, z), NodeType::Junction);
        let points = (0..=9)
            .map(|i| Vector3::new(-90.0 + 20.0 * i as f32, y, z))
            .collect();
        graph.add_edge(road_edge(a, b, points, 7.0));
    };
    // The outer chain's half width, from one road alone.
    let mut single = RegionGraph::new();
    road(&mut single, 0.0, 0.0);
    single.rebuild_intersection_clips();
    let (mut pieces, mut segments) = (Vec::new(), Vec::new());
    compiled(&single).grounded_seams_in_bounds([-1e4, -1e4, 1e4, 1e4], &mut pieces, &mut segments);
    let half = segments
        .iter()
        .flat_map(|[a, b]| [a.z.abs(), b.z.abs()])
        .fold(0.0f64, f64::max) as f32;
    let mut graph = RegionGraph::new();
    road(&mut graph, 0.0, 0.0);
    road(&mut graph, 2.0 * half + 10.0, 9.0);
    graph.rebuild_intersection_clips();
    let roadbed = compiled(&graph);
    let mut terrain = TerrainSystem::with_chunking(65, 65, 8.0, 65, 0.0);
    for z in 0..65 {
        for x in 0..65 {
            terrain.set_height(x, z, 3.0);
        }
    }
    let tiles = window_tiles();
    let payloads = bake_with(
        &terrain,
        &roadbed,
        &NoSites,
        &tiles,
        Level::Gl0,
        Evaluation::Lanes,
    );
    let (walled, highest) = assert_walls_close_the_step(&terrain, &roadbed, &NoSites, &payloads);
    assert!(
        walled > 1000,
        "the lower road is walled along its length: {walled}"
    );
    assert!(
        (highest - 4.0).abs() < 1e-3,
        "the wall stands 4 m: {highest}"
    );
    // Pruned walls equal the walls over every seam.
    let full = bake_with(
        &terrain,
        &roadbed,
        &NoSites,
        &tiles,
        Level::Gl0,
        Evaluation::Unpruned,
    );
    for (pruned, full) in payloads.iter().zip(&full) {
        assert_eq!(pruned.walls, full.walls, "{:?}", pruned.tile);
    }
}

// `TERRAIN-07-C` T22 4 (a), the graded wall test that replaces the exact cut's tunnel portal CDT
/// A road level along `x` from -90 m to a mouth at the origin, continued straight on to 90 m by
/// an edge of `class` (a pass-through's shared mouth row), over a base level to 20 m before the
/// mouth and then rising at `slope` (a 1:2 hill at 0.5, a valley at -0.5).
pub(crate) fn structure_mouth(
    class: crate::simulation::network::types::EdgeClass,
    slope: f32,
) -> (RegionGraph, TerrainSystem) {
    let mut graph = RegionGraph::new();
    let nodes = [-90.0f32, 0.0, 90.0]
        .map(|x| graph.add_node(Vector3::new(x, 0.0, 0.0), NodeType::Junction));
    let polyline = |from: f32| {
        (0..=9)
            .map(|i| Vector3::new(from + 10.0 * i as f32, 0.0, 0.0))
            .collect()
    };
    graph.add_edge(road_edge(nodes[0], nodes[1], polyline(-90.0), 7.0));
    let mut structure = road_edge(nodes[1], nodes[2], polyline(0.0), 7.0);
    structure.class = class;
    graph.add_edge(structure);
    graph.rebuild_intersection_clips();
    let mut terrain = TerrainSystem::with_chunking(65, 65, 8.0, 65, 0.0);
    for z in 0..65 {
        for x in 0..65 {
            let wx = x as f32 * 8.0 - 256.0;
            terrain.set_height(x, z, slope * (wx + 20.0).max(0.0));
        }
    }
    (graph, terrain)
}

// test: a road running into a hill continued by a tunnel, and into a valley by a bridge, both
// level at the mouth. Along every wall seam of the structure's mouth row, every point sampled
// each 5 cm where the rendered `GL0` ground differs from the seam is covered by a face of its
// tile between the seam's height and that ground (1 mm), its lower side on the face's left: at
// the bridge (`TERRAIN-07-D`, the abutment band) an abutment against the seam from the ground
// up to the abutment face's bottom edge where the ground stands below that edge, and no face
// where it stands between the edge and the deck (the roadbed's face closes it); at the tunnel's
// portal row no face below the collar's top (`ROAD-61` rounds R8, R8f: the roadbed's collar
// closes the row, with the lining's mouth open in it) and the row wall above it, from the top up
// to the ground (round R8e). Pruned walls equal the walls over every seam.
#[test]
fn structure_mouths_wall_the_graded_ground() {
    use crate::simulation::network::types::EdgeClass;
    for (class, slope) in [(EdgeClass::Tunnel, 0.5f32), (EdgeClass::Bridge, -0.5)] {
        let (graph, terrain) = structure_mouth(class, slope);
        let roadbed = compiled(&graph);
        let tiles = window_tiles();
        let bake =
            |evaluation| bake_with(&terrain, &roadbed, &NoSites, &tiles, Level::Gl0, evaluation);
        let payloads = bake(Evaluation::Lanes);
        let surface = GradedSurface {
            terrain: &terrain,
            roadbed: &roadbed,
            sites: &NoSites,
            query_index: None,
        };
        let mut scratch = QueryScratch::default();
        let (mut walled, mut highest, mut opened, mut banded) = (0, 0.0f64, 0, 0);
        for payload in &payloads {
            let origin = payload.tile.origin();
            let rect = [origin[0], origin[1], origin[0] + TILE_M, origin[1] + TILE_M];
            let (mut pieces, mut segments, mut walls) = (Vec::new(), Vec::new(), Vec::new());
            roadbed.grounded_seams_in_bounds(rect, &mut pieces, &mut segments);
            roadbed.wall_seams_in_bounds(rect, &pieces, &mut walls);
            for wall in &walls {
                let [a, b] = wall.points;
                assert_eq!(
                    wall.abutment_bottom.is_some(),
                    class == EdgeClass::Bridge,
                    "{class:?}: an abutment bottom exactly at the bridge's mouth"
                );
                let steps = ((b.x - a.x).hypot(b.z - a.z) / 0.05).ceil().max(1.0) as usize;
                for step in 0..=steps {
                    let t = step as f64 / steps as f64;
                    let along = |p: f64, q: f64| p + (q - p) * t;
                    let (x, z, h) = (along(a.x, b.x), along(a.z, b.z), along(a.y, b.y));
                    // Where the terrain's abutment wall starts: the abutment face's bottom edge
                    // at a bridge, the seam elsewhere.
                    let start = wall.abutment_bottom.map_or(h, |[ua, ub]| along(ua, ub));
                    if TileKey::at(x, z) != payload.tile {
                        continue;
                    }
                    let ground = surface.ground_height_at(x, z, &mut scratch);
                    if (ground - h).abs() <= 1e-3 {
                        continue;
                    }
                    let (lx, lz) = ((x - origin[0]) as f32, (z - origin[1]) as f32);
                    // A face on this wall seam: both its ends on the seam's line.
                    let on_seam = |face: &&WallFace| {
                        [face.a, face.b].iter().all(|p| {
                            let (px, pz) =
                                (f64::from(p[0]) + origin[0], f64::from(p[1]) + origin[1]);
                            let (dx, dz) = (b.x - a.x, b.z - a.z);
                            ((px - a.x) * dz - (pz - a.z) * dx).abs() / dx.hypot(dz) < 2e-3
                        })
                    };
                    let covering = |face: &&WallFace| {
                        let (dx, dz) = (face.b[0] - face.a[0], face.b[1] - face.a[1]);
                        let s =
                            ((lx - face.a[0]) * dx + (lz - face.a[1]) * dz) / (dx * dx + dz * dz);
                        let off = (face.a[0] + dx * s - lx).hypot(face.a[1] + dz * s - lz);
                        (-1e-4..=1.0 + 1e-4).contains(&s) && off < 2e-3
                    };
                    if class == EdgeClass::Tunnel {
                        let top = h + crate::simulation::network::roadbed::COLLAR_HEIGHT_M;
                        // Along the row: a trough wall's face ending at the row's corner lies
                        // across it.
                        let along = |face: &&WallFace| {
                            let (fx, fz) = (face.b[0] - face.a[0], face.b[1] - face.a[1]);
                            let (rx, rz) = ((b.x - a.x) as f32, (b.z - a.z) as f32);
                            (fx * rz - fz * rx).abs() <= 1e-3 * fx.hypot(fz) * rx.hypot(rz)
                        };
                        let faces: Vec<_> = (payload.walls.iter())
                            .filter(on_seam)
                            .filter(covering)
                            .filter(along)
                            .collect();
                        // Two faces meet where the row's wall seams join.
                        if (ground - top).abs() > 1e-3 {
                            assert_eq!(
                                !faces.is_empty(),
                                ground > top,
                                "{class:?} at ({x}, {z}): the row wall where the ground \
                                 {ground} stands above the collar's top {top}"
                            );
                        }
                        for face in faces {
                            // The face's bottom at the point: the collar's top.
                            let (dx, dz) = (face.b[0] - face.a[0], face.b[1] - face.a[1]);
                            let s = (((lx - face.a[0]) * dx + (lz - face.a[1]) * dz)
                                / (dx * dx + dz * dz))
                                .clamp(0.0, 1.0);
                            let bottom = face.bottom[0] + (face.bottom[1] - face.bottom[0]) * s;
                            assert!(
                                (f64::from(bottom) - top).abs() < 1e-3,
                                "{class:?}: a terrain face at ({x}, {z}) over the collar: \
                                 {face:?}"
                            );
                        }
                        opened += 1;
                        continue;
                    }
                    if start <= ground && ground <= h {
                        // Within 1 mm of the band's ends a face may end at the point.
                        let inside = start + 1e-3 < ground && ground < h - 1e-3;
                        assert!(
                            !inside
                                || !payload
                                    .walls
                                    .iter()
                                    .filter(on_seam)
                                    .any(|face| covering(&face)),
                            "{class:?}: a terrain face at ({x}, {z}) over the abutment face"
                        );
                        banded += 1;
                        continue;
                    }
                    let h = if ground < start { start } else { h };
                    let (face, s) = payload
                        .walls
                        .iter()
                        .find_map(|face| {
                            let (dx, dz) = (face.b[0] - face.a[0], face.b[1] - face.a[1]);
                            let s = ((lx - face.a[0]) * dx + (lz - face.a[1]) * dz)
                                / (dx * dx + dz * dz);
                            let off = (face.a[0] + dx * s - lx).hypot(face.a[1] + dz * s - lz);
                            ((-1e-4..=1.0 + 1e-4).contains(&s) && off < 2e-3)
                                .then_some((face, s.clamp(0.0, 1.0)))
                        })
                        .unwrap_or_else(|| {
                            panic!("{class:?}: no wall face at ({x}, {z}), wall {}", ground - h)
                        });
                    let lerp = |pair: [f32; 2]| f64::from(pair[0] + (pair[1] - pair[0]) * s);
                    let (bottom, top) = (lerp(face.bottom), lerp(face.top));
                    assert!(
                        (bottom - h.min(ground)).abs() < 1e-3 && (top - h.max(ground)).abs() < 1e-3,
                        "{class:?} at ({x}, {z}): face {bottom}..{top}, seam {h}, ground {ground}"
                    );
                    let forward = f64::from(face.b[0] - face.a[0]) * (b.x - a.x)
                        + f64::from(face.b[1] - face.a[1]) * (b.z - a.z)
                        > 0.0;
                    assert_eq!(forward, ground > h, "{class:?}: the lower side on the left");
                    walled += 1;
                    highest = highest.max((ground - h).abs());
                }
            }
        }
        // The rendered surface on the row interpolates the samples beside it: the hidden inside
        // rule's on the road's side, the hill past the tunnel's row (no cone reaches past it),
        // the cones of the chains' end corners beyond the bridge's (0.47 m below it).
        match class {
            EdgeClass::Tunnel => assert!(opened > 50 && walled == 0, "{opened} opened, {walled}"),
            _ => assert!(
                walled + banded > 50 && highest > 0.0,
                "{class:?}: {walled} walled points, {banded} in the band, highest {highest}"
            ),
        }
        for (pruned, full) in payloads.iter().zip(&bake(Evaluation::Unpruned)) {
            assert_eq!(pruned.walls, full.walls, "{class:?} {:?}", pruned.tile);
        }
    }
}

// test (`TERRAIN-07-D` round 5, the `bridge_t` mouth): a road on a fill continued by a bridge
// over a valley. The hidden inside rule stands up to the capped fill arm above the road, and
// before the fix the rendered cut edge along the mouth row and the terrain beyond it rose to it
// (0.354 m over the carriageway, a dark face above the deck). Along every wall seam, sampled
// each 5 cm at every level, the rendered surface and the terrain 0.25 m beyond the row stand
// below the deck, and every face along the row is an abutment, its top the abutment face's
// bottom edge (`TERRAIN-07-D`, the abutment band), which at the row's corners is the roadbed's
// abutment face's bottom vertex, bitwise.
#[test]
fn a_bridge_mouth_over_a_valley_keeps_the_terrain_below_the_deck() {
    use crate::simulation::network::types::EdgeClass;
    let (graph, terrain) = structure_mouth(EdgeClass::Bridge, -0.5);
    let roadbed = compiled(&graph);
    let mut bottoms = Vec::new();
    for (id, _) in roadbed.pieces_in_bounds([-1.0e4, -1.0e4, 1.0e4, 1.0e4]) {
        if let Some(mesh) = roadbed.piece_mesh(id) {
            mesh.for_each_abutment_triangle(|points, bottom| {
                bottoms.extend((0..3).filter(|&k| bottom[k]).map(|k| points[k]));
            });
        }
    }
    assert!(!bottoms.is_empty(), "the bridge hangs its abutment face");
    let mut corners = 0;
    let surface = GradedSurface {
        terrain: &terrain,
        roadbed: &roadbed,
        sites: &NoSites,
        query_index: None,
    };
    let mut scratch = QueryScratch::default();
    let (mut sampled, mut faces) = (0, 0);
    for level in LEVELS {
        let payloads = bake_with(
            &terrain,
            &roadbed,
            &NoSites,
            &window_tiles(),
            level,
            Evaluation::Lanes,
        );
        for payload in &payloads {
            let origin = payload.tile.origin();
            let rect = [origin[0], origin[1], origin[0] + TILE_M, origin[1] + TILE_M];
            let (mut pieces, mut segments, mut walls) = (Vec::new(), Vec::new(), Vec::new());
            roadbed.grounded_seams_in_bounds(rect, &mut pieces, &mut segments);
            roadbed.wall_seams_in_bounds(rect, &pieces, &mut walls);
            for wall in &walls {
                let [a, b] = wall.points;
                let [ua, ub] = wall
                    .abutment_bottom
                    .unwrap_or_else(|| panic!("a bridge mouth's wall seam has its band"));
                for (end, u) in [(a, ua), (b, ub)] {
                    for bottom in bottoms.iter().filter(|p| (p.x, p.z) == (end.x, end.z)) {
                        assert_eq!(u.to_bits(), bottom.y.to_bits(), "at the corner {end:?}");
                        corners += 1;
                    }
                }
                let (dx, dz) = (b.x - a.x, b.z - a.z);
                let length = dx.hypot(dz);
                // Beyond the row: the seam's right, the road being on its left.
                let (rx, rz) = (dz / length, -dx / length);
                let steps = (length / 0.05).ceil().max(1.0) as usize;
                for step in 0..=steps {
                    let t = step as f64 / steps as f64;
                    let (x, z, h) = (a.x + dx * t, a.z + dz * t, a.y + (b.y - a.y) * t);
                    if level == Level::Gl0 && TileKey::at(x, z) == payload.tile {
                        let edge = surface.ground_height_at(x, z, &mut scratch);
                        let beyond = surface.ground_height_at(x + 0.25 * rx, z + 0.25 * rz, &mut scratch);
                        assert!(
                            edge <= h && beyond < h,
                            "at ({x}, {z}): cut edge {edge}, beyond {beyond}, deck {h}"
                        );
                        sampled += 1;
                    }
                }
                // Where a face's end lies along this wall seam, if on it.
                let along = |p: [f32; 2]| {
                    let (px, pz) = (f64::from(p[0]) + origin[0], f64::from(p[1]) + origin[1]);
                    let s = ((px - a.x) * dx + (pz - a.z) * dz) / (length * length);
                    let off = ((px - a.x) * dz - (pz - a.z) * dx).abs() / length;
                    (off < 2e-3 && (-1e-4..=1.0 + 1e-4).contains(&s)).then_some(s)
                };
                for face in payload.walls.iter() {
                    let (Some(sa), Some(sb)) = (along(face.a), along(face.b)) else {
                        continue;
                    };
                    for (s, top) in [(sa, face.top[0]), (sb, face.top[1])] {
                        let (px, pz) = (a.x + dx * s, a.z + dz * s);
                        let u = ua + (ub - ua) * s.clamp(0.0, 1.0);
                        assert!(
                            (f64::from(top) - u).abs() < 1e-4,
                            "{level:?}: a face at ({px}, {pz}) tops at {top}, not the abutment face's bottom {u}"
                        );
                    }
                    faces += 1;
                }
            }
        }
    }
    assert!(
        sampled > 100 && faces > 0 && corners > 0,
        "{sampled} sampled, {faces} faces, {corners} corners"
    );
}

// The site fixture's high pad walls the road beside it, closed like a road's.
#[test]
fn a_pad_above_a_road_walls_it() {
    let (graph, terrain, sites) = (t_junction(true), sloped_terrain(), fixture_sites());
    let roadbed = compiled(&graph);
    let payloads = bake_with(
        &terrain,
        &roadbed,
        &sites,
        &window_tiles(),
        Level::Gl0,
        Evaluation::Lanes,
    );
    let (walled, highest) = assert_walls_close_the_step(&terrain, &roadbed, &sites, &payloads);
    assert!(
        walled > 50 && highest > 1.0,
        "{walled} walled, highest {highest}"
    );
}

/// The graded terrain stage of site changes (`TERRAIN-07-C`): dirty tile selection from the
/// changes, then the `GL0` bake of those tiles on the shared pool, median of 7 warm runs, as
/// JSON with the tiles and a digest of their texel bits.
pub(crate) fn site_stage(
    terrain: &TerrainSystem,
    roadbed: &RoadbedSystem,
    sites: &impl SiteSource,
    changes: &[SiteChange],
) -> serde_json::Value {
    let (mut tiles, mut payloads, mut scratch) = (Vec::new(), Vec::new(), SelectScratch::default());
    let mut runs = Vec::new();
    for _ in 0..7 {
        let begin = Instant::now();
        dirty_tiles_for_site_changes(
            terrain,
            roadbed,
            sites,
            changes,
            Level::Gl0,
            &mut scratch,
            &mut tiles,
        );
        let selected = begin.elapsed().as_secs_f64() * 1e3;
        bake_tiles(terrain, roadbed, sites, &tiles, Level::Gl0, &mut payloads)
            .expect("the change's tiles bake");
        runs.push((begin.elapsed().as_secs_f64() * 1e3, selected));
    }
    runs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (stage_ms, select_ms) = runs[3];
    let bits: Vec<Vec<[u32; 4]>> = payloads
        .iter()
        .map(|p| p.texels.iter().map(|t| t.map(f32::to_bits)).collect())
        .collect();
    serde_json::json!({
        "workers": crate::thread_pools::install(rayon::current_num_threads),
        "stage_ms": stage_ms, "select_ms": select_ms, "bake_ms": stage_ms - select_ms,
        "changes": changes.len(), "tiles": tiles.len(),
        "tile_keys": tiles.iter().map(|t| (t.x, t.z)).collect::<Vec<_>>(),
        "row_edges_max": payloads.iter().map(|p| p.edges.len()).max(),
        "wall_faces": payloads.iter().map(|p| p.walls.len()).sum::<usize>(),
        "digest": format!("{:016x}", crate::debug::work::debug_hash(&bits)),
    })
}

// Sites on a 25 m grid filling the square `[-half, half]^2` outside `clear` metres of the
// origin, answered by their grid cells (no scan), as a background city of up to 100k sites.
struct GridSites {
    near: TestSites,
    half: f32,
    clear: f32,
}

const GRID_M: f32 = 25.0;

impl SiteSource for GridSites {
    fn ready(&self) -> bool {
        true
    }

    fn sites_in_bounds(&self, rect: [f64; 4], out: &mut SiteBuffer) {
        self.near.sites_in_bounds(rect, out);
        let cell = |v: f64| (v as f32 / GRID_M).floor() as i32;
        let n = (self.half / GRID_M) as i32;
        for i in cell(rect[0] - 12.0).max(-n)..=cell(rect[2] + 12.0).min(n - 1) {
            for j in cell(rect[1] - 12.0).max(-n)..=cell(rect[3] + 12.0).min(n - 1) {
                let centre = [(i as f32 + 0.5) * GRID_M, (j as f32 + 0.5) * GRID_M];
                if centre[0].abs().max(centre[1].abs()) < self.clear {
                    continue;
                }
                let footprint = rectangle(centre, [8.0, 7.0], 0.0);
                out.push_site(&footprint, 2.0 + 0.01 * i as f32);
                out.push_surface(
                    SiteSurfaceMaterial::Asphalt,
                    &rectangle([centre[0], centre[1] - 9.0], [3.0, 2.0], 0.0),
                );
            }
        }
    }
}

// `TERRAIN-07-C`: a site placement beside the sloped T, the edited neighbourhood fixed, with a
// background grid of 0 to 100k sites beyond 400 m: the same tiles with bitwise equal texels at
// every size, and the stage's cost. Set the workers with RAYON_NUM_THREADS.
#[test]
#[ignore = "controlled release timing: cargo test --release --lib benchmark_graded_site_placement -- --ignored --nocapture"]
fn benchmark_graded_site_placement() {
    let (graph, terrain) = (t_junction(true), sloped_terrain());
    let roadbed = compiled(&graph);
    let placed = TestSite {
        footprint: rectangle([-18.0, 24.0], [5.0, 6.0], -20.0),
        height: -0.2,
        surfaces: vec![(
            SiteSurfaceMaterial::Asphalt,
            rectangle([-16.0, 15.0], [2.0, 3.0], 0.0),
        )],
        ramps: Vec::new(),
    };
    let mut near = fixture_sites();
    near.0.push(placed.clone());
    let mut reference: Option<serde_json::Value> = None;
    for background in [0usize, 1_000, 10_000, 100_000] {
        // Sites per side of the grid square holding `background` sites outside the clearing.
        let half = if background == 0 {
            0.0
        } else {
            (((background as f32) * GRID_M * GRID_M + 800.0 * 800.0).sqrt() * 0.5 / GRID_M).ceil()
                * GRID_M
        };
        let sites = GridSites {
            near: near.clone(),
            half,
            clear: 400.0,
        };
        let mut record = site_stage(&terrain, &roadbed, &sites, &[placed.change()]);
        if let Some(reference) = &reference {
            assert_eq!(
                record["tile_keys"], reference["tile_keys"],
                "the same tiles"
            );
            assert_eq!(record["digest"], reference["digest"], "the same texel bits");
        } else {
            reference = Some(record.clone());
        }
        let n = (half / GRID_M) as i32;
        let count = (-n..n)
            .flat_map(|i| (-n..n).map(move |j| (i, j)))
            .filter(|&(i, j)| {
                let centre = [(i as f32 + 0.5) * GRID_M, (j as f32 + 0.5) * GRID_M];
                centre[0].abs().max(centre[1].abs()) >= 400.0
            })
            .count();
        record["background_sites"] = count.into();
        eprintln!("GRADED_SITE_PLACEMENT {record}");
    }
}

/// `TERRAIN-07-C` on an allocator's placed sites (the Kuopio yard fixture, the hillside houses):
/// for every site, the tiles within the cap of its bounds bake without errors at every level;
/// at `GL0` every uncovered lattice point in its support footprint holds its support height
/// bitwise. Every lattice point of the tiles meeting its surfaces is checked against the
/// authored and drawn partitions. The allocator's site index must be ready. Returns the tiles
/// baked, the pad samples and the two partitions' paved samples and differences.
pub(crate) fn assert_allocator_sites_bake(
    terrain: &TerrainSystem,
    roadbed: &RoadbedSystem,
    allocator: &crate::simulation::buildings::allocator::BuildingAllocator,
) -> (usize, usize, [usize; 3]) {
    assert!(allocator.ready(), "the site index is ready");
    let surface = GradedSurface {
        terrain,
        roadbed,
        sites: allocator,
        query_index: None,
    };
    let mut scratch = QueryScratch::default();
    let (mut baked, mut pad_samples, mut paving) = (0, 0, [0; 3]);
    let (mut xs, mut zs) = (Vec::new(), Vec::new());
    let tiles_of = |b: [f64; 4], grow: f64| {
        let (first, last) = (
            TileKey::at(b[0] - grow, b[1] - grow),
            TileKey::at(b[2] + grow, b[3] + grow),
        );
        (first.x..=last.x)
            .flat_map(|x| (first.z..=last.z).map(move |z| TileKey { x, z }))
            .collect::<Vec<_>>()
    };
    for site in &allocator.building_sites {
        let b = site.bounds();
        let bounds = [b.0, b.1, b.2, b.3].map(f64::from);
        let tiles = tiles_of(bounds, CAP_M);
        for level in LEVELS {
            let mut out = Vec::new();
            bake_tiles(terrain, roadbed, allocator, &tiles, level, &mut out).expect("sites bake");
            baked += out.len();
        }
        // Pads at GL0.
        let own = tiles_of(bounds, 1.0);
        let payloads = bake_with(
            terrain,
            roadbed,
            allocator,
            &own,
            Level::Gl0,
            Evaluation::Lanes,
        );
        for payload in &payloads {
            lattice(terrain, payload.tile, Level::Gl0, &mut xs, &mut zs);
            for (j, &z) in zs.iter().enumerate() {
                for (i, &x) in xs.iter().enumerate() {
                    let texel = payload.texels[j * xs.len() + i];
                    let point = Vector2::new(x as f32, z as f32);
                    if texel[1] < 0.0 || !site.contains_point(point) {
                        continue;
                    }
                    // The first site in canonical order holds it; sites do not overlap.
                    let base = surface.base_height_at(x, z, &mut scratch);
                    let want = (f64::from(site.support_height_m) - base) as f32;
                    assert_eq!(texel[0].to_bits(), want.to_bits(), "pad sample ({x}, {z})");
                    pad_samples += 1;
                }
            }
        }
        // Materials against the partition over the lattice of the tiles meeting the surfaces.
        let [x0, z0, x1, z1] = [
            bounds[0] - 1.0,
            bounds[1] - 1.0,
            bounds[2] + 1.0,
            bounds[3] + 1.0,
        ];
        let lattice_rect = |payload: &TilePayload| {
            let o = payload.tile.origin();
            [
                o[0] - 1.0,
                o[1] - 1.0,
                o[0] + TILE_M + 1.0,
                o[1] + TILE_M + 1.0,
            ]
            .map(|v| v as f32)
        };
        let rect = payloads.iter().map(lattice_rect).fold(
            [x0, z0, x1, z1].map(|v| v as f32),
            |[a, b, c, d], [e, f, g, h]| [a.min(e), b.min(f), c.max(g), d.max(h)],
        );
        let snapshot =
            allocator.terrain_site_snapshot_for_world_bounds(rect[0], rect[1], rect[2], rect[3]);
        if snapshot.paving_sites().all(|(surfaces, _)| surfaces.is_empty()) {
            continue;
        }
        let (authored, drawn, changed) = assert_paving_partitions(
            terrain,
            &payloads,
            Level::Gl0,
            allocator,
            snapshot.paving_sites(),
        );
        for (total, count) in paving.iter_mut().zip([authored, drawn, changed]) {
            *total += count;
        }
    }
    (baked, pad_samples, paving)
}

// `BUILD-05`: an eased ramp's profile rises from level at both ends, is symmetric, no steeper
// than its held middle grade and changes its grade by at most that grade over the ease; its
// outer rulings' seams run through the profile, and the ground it holds is the eased height.
#[test]
fn an_eased_ramp_rises_from_level_at_both_ends() {
    use super::graded_sites::{eased_fraction, eased_steepest_grade, ramp_ease_m};
    for length in [1.0, 3.0, 5.0, 8.0, 10.2] {
        let ease = ramp_ease_m(length);
        let steepest = eased_steepest_grade(1.0, length);
        assert_eq!(eased_fraction(0.0, length), 0.0);
        assert!((eased_fraction(length, length) - 1.0).abs() < 1e-12);
        let n = 400;
        let h = length / f64::from(n);
        let mut last = 0.0;
        for k in 0..n {
            let x = f64::from(k) * h;
            let mirrored = eased_fraction(x, length) + eased_fraction(length - x, length);
            assert!((mirrored - 1.0).abs() < 1e-12, "{length} {x}");
            let grade = (eased_fraction(x + h, length) - eased_fraction(x, length)) / h;
            assert!((0.0..=steepest + 1e-9).contains(&grade), "{length} {x}: {grade}");
            assert!((grade - last).abs() <= steepest * h / ease + 1e-9, "{length} {x}");
            last = grade;
        }
    }
    // A pad at 1 m, its eased ramp 4 m wide falling 10 m to a road edge at 0 and 0.4 m.
    let road = |x: f32, height: f32| crate::simulation::terrain::graded::RampRuling {
        pad: Vector2::new(x, 4.0),
        road: Vector2::new(x, 14.0),
        road_height_m: height,
    };
    let sites = TestSites(vec![TestSite {
        footprint: rectangle([0.0, 0.0], [6.0, 4.0], 0.0),
        height: 1.0,
        surfaces: Vec::new(),
        ramps: vec![SiteRamp {
            facing: Vector2::new(0.0, 1.0),
            // By ascending position across, `(-fz, fx)`: from +x to -x.
            rulings: vec![road(2.0, 0.4), road(-2.0, 0.0)],
            eased: true,
        }],
    }]);
    let mut buffer = SiteBuffer::default();
    buffer.gather(&sites, [-20.0, -20.0, 20.0, 20.0]);
    let eased = |x: f64, z: f64| {
        let road_height = 0.0 + (x + 2.0) / 4.0 * 0.4;
        1.0 + eased_fraction(z - 4.0, 10.0) * (road_height - 1.0)
    };
    let mut ramp_seams = 0;
    buffer.for_each_pad_seam(|seam| {
        for [x, y, z] in [seam.a, seam.b] {
            if z > 4.0 + 1e-6 {
                ramp_seams += 1;
                assert!((y - eased(x, z)).abs() < 1e-5, "{seam:?}");
            }
        }
    });
    assert_eq!(ramp_seams, 2 * (2 * 9 - 1), "nine segments a side");
    for (x, z) in [(-1.5, 4.5), (0.0, 6.0), (1.0, 9.0), (1.9, 13.5)] {
        let held = buffer.hold_at(x, z).expect("the ramp holds it");
        assert!((held - eased(x, z)).abs() < 1e-5, "{x} {z}: {held}");
    }
}
