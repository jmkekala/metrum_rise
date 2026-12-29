// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `site_tests` that other test modules use too.

use crate::assets::SiteSurfaceMaterial;
use crate::simulation::buildings::allocator::outline::OutlineRing;
use crate::simulation::buildings::allocator::{BuildingSiteSurfaceClient, SiteChange};
use crate::simulation::buildings::allocator::SiteRamp;
#[cfg(test)]
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::roadbed::RoadbedSystem;
#[cfg(test)]
use crate::simulation::network::roadbed::fixtures::road_edge;
#[cfg(test)]
use crate::simulation::network::types::NodeType;
use crate::simulation::terrain::TerrainSystem;
use crate::simulation::terrain::graded::fixtures::bake_with;
use crate::simulation::terrain::graded::grade::{CAP_M, TIE_IN_SLOPE};
use crate::simulation::terrain::graded::graded_sites::{SiteBuffer, SiteSource, polygon_holds};
use crate::simulation::terrain::graded::query::{GradedSurface, QueryScratch};
use crate::simulation::terrain::graded::seams::Seam;
use crate::simulation::terrain::graded::select::{SelectScratch, dirty_tiles_for_site_changes};
use crate::simulation::terrain::graded::tile::{
    BakeError, Evaluation, Level, TILE_M, TileKey, TilePayload, bake_tiles, lattice,
};
use godot::prelude::Vector2;
#[cfg(test)]
use godot::prelude::Vector3;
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

    #[cfg(test)]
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

#[cfg(test)]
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

#[cfg(test)]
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

pub(super) const LEVELS: [Level; 4] = [Level::Gl0, Level::Gl1, Level::Gl2, Level::Gl3 { step: 2 }];

/// Bakes one GL0 tile with a named row for each of the requested material sides.
pub fn bake_edge_capacity_fixture(edges: usize) -> Result<TilePayload, BakeError> {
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
pub fn material_word(texel: [f32; 4]) -> (u8, i32) {
    let word = texel[3] as i32 & 8191;
    if word & 7 == 7 {
        ((word / 16 - 1) as u8, 511)
    } else {
        ((word & 7) as u8, word / 16 - 1)
    }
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
pub fn assert_paving_partitions<'a>(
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
pub fn assert_classes_match_partition(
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

/// The walls of `payloads` (`GL0` over `terrain`, `roadbed`, `sites`) close the step at every
/// walled seam: along every road seam in the tiles, sampled every 5 cm, where the highest lower
/// bound of the other seams stands above the seam, a face of the tile holding the point covers
/// it from the seam's height (1 mm) to at least the rendered `GL0` surface there (1 mm) and the
/// graded ground (1 cm); and each face's end is the next face's start or a wall's end. Returns
/// the walled samples and the highest wall.
pub fn assert_walls_close_the_step(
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

#[cfg(test)]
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

/// The graded terrain stage of site changes (`TERRAIN-07-C`): dirty tile selection from the
/// changes, then the `GL0` bake of those tiles on the shared pool, median of 7 warm runs, as
/// JSON with the tiles and a digest of their texel bits.
pub fn site_stage(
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

/// `TERRAIN-07-C` on an allocator's placed sites (the Kuopio yard fixture, the hillside houses):
/// for every site, the tiles within the cap of its bounds bake without errors at every level;
/// at `GL0` every uncovered lattice point in its support footprint holds its support height
/// bitwise. Every lattice point of the tiles meeting its surfaces is checked against the
/// authored and drawn partitions. The allocator's site index must be ready. Returns the tiles
/// baked, the pad samples and the two partitions' paved samples and differences.
pub fn assert_allocator_sites_bake(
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
