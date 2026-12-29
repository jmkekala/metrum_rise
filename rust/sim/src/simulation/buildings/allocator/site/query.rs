// SPDX-License-Identifier: GPL-3.0-or-later

//! Spatial lookup and ray-query operations for derived building sites.

use super::geometry::{
    point_in_polygon_slice, point_near_polygon_slice, site_lot_center, site_radius_m,
};
use crate::assets::asset::walls::PLANT_WALL_CLEARANCE_M;
#[cfg(test)]
use super::geometry::update_site_plane_ray_hit;
use super::model::{
    BuildingSiteClient, BuildingSiteSurfaceClient, BuildingSiteTerrainClient,
    BuildingSiteTerrainSnapshot, SiteChange, SiteRamps, site_surface_bounds, with_lot,
};
use super::outline::{OutlineRing, PreviousOutline};
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::terrain::graded::{FirstPass, SiteBuffer, SiteSource};
use crate::simulation::terrain::TerrainSystem;
use godot::prelude::Vector2;
use std::collections::HashMap;
#[cfg(test)]
use godot::prelude::Vector3;

// Covers the polygon test's `SITE_POINT_EPS_M` edge tolerance and the f32 rounding of lot
// centers, radii and distances, with a wide margin; a larger value only tests more sites.
const SITE_REACH_SLACK_M: f32 = 0.5;
// Growth of a graded terrain rectangle before its f32 site query, metres.
const SITE_RECT_SLACK_M: f64 = 0.01;

// Whether a closed polygon and an axis-aligned rectangle share any point: an edge clipped to the
// rectangle (Liang-Barsky) is non-empty, or the rectangle lies wholly inside the polygon.
fn polygon_meets_rect(polygon: &[Vector2], [min_x, min_z, max_x, max_z]: [f32; 4]) -> bool {
    if polygon.is_empty() {
        return false;
    }
    let mut prev = polygon[polygon.len() - 1];
    for &next in polygon {
        let delta = next - prev;
        let (mut t0, mut t1) = (0.0_f32, 1.0_f32);
        let clips = [
            (-delta.x, prev.x - min_x),
            (delta.x, max_x - prev.x),
            (-delta.y, prev.y - min_z),
            (delta.y, max_z - prev.y),
        ];
        let inside = clips.iter().all(|&(p, q)| {
            if p == 0.0 {
                return q >= 0.0;
            }
            let t = q / p;
            if p < 0.0 {
                t0 = t0.max(t);
            } else {
                t1 = t1.min(t);
            }
            t0 <= t1
        });
        if inside {
            return true;
        }
        prev = next;
    }
    point_in_polygon_slice(Vector2::new(min_x, min_z), polygon)
}

// The 512 m chunks whose indexed sites a query within `margin_m` of `pos` visits.
fn site_chunk_range(pos: Vector2, margin_m: f32) -> [i32; 4] {
    let chunk_size = RegionGraph::CHUNK_SIZE;
    [
        ((pos.x - margin_m) / chunk_size).floor() as i32,
        ((pos.x + margin_m) / chunk_size).floor() as i32,
        ((pos.y - margin_m) / chunk_size).floor() as i32,
        ((pos.y + margin_m) / chunk_size).floor() as i32,
    ]
}

/// The allocator's point-in-footprint predicate ([`BuildingSiteClient::contains_point`]) on a
/// footprint's corners: inside, or within `SITE_POINT_EPS_M` of a side. The graded terrain's
/// `Pad` class reads it (`TERRAIN-07-C`), so the pad is the allocator's footprint exactly.
pub fn site_footprint_contains(footprint: &[Vector2], pos: Vector2) -> bool {
    point_in_polygon_slice(pos, footprint)
}

// The graded terrain's sites (`TERRAIN-07-C`): the sites whose bounds meet a rectangle, through
// the 64 m site cells (`TERRAIN-07-F`, `docs/terrain.md` T40), with their footprints, support
// heights and surfaces in authored order. No answer while the index is being rebuilt: the bake
// never scans every site. `SiteCells` changes atomically with the derived clients, independently
// of the allocator's coarser zone index.
impl SiteSource for BuildingAllocator {
    fn ready(&self) -> bool {
        self.building_sites.len() == self.buildings.len()
    }

    fn changes_pending(&self) -> bool {
        !self.graded_site_changes.is_empty()
    }

    fn sites_in_bounds(&self, rect: [f64; 4], out: &mut SiteBuffer) {
        self.visit_graded_sites(rect, |site| push_graded_site(site, out));
    }

    // The first pass's sites, tested on the 64 m cells' entries (bounds and heights as indexed,
    // equal to the clients': the test build's `site_index_drift`), so a site the pass does not
    // read is never copied or touched (`TERRAIN-78` round R4). `O(cells + entries)` like
    // `sites_in_bounds`, plus `O(corners)` for each site kept.
    fn sites_in_bounds_first(&self, rect: [f64; 4], first: &FirstPass, out: &mut SiteBuffer) {
        let query = SiteRectQuery::new(rect, self.max_site_radius_m);
        self.site_cells.visit_where(
            query.rect,
            |bounds, [lo, hi]| first.keeps(bounds.map(f64::from), (f64::from(lo), f64::from(hi))),
            |idx| {
                if let Some(site) = self.building_sites.get(idx)
                    && query.holds_visited(site)
                {
                    push_graded_site(site, out);
                }
            },
        );
    }
}

impl BuildingAllocator {
    /// Bounds of every derived site input, for rebuilding the unsaved graded-query index.
    pub(crate) fn graded_query_input_bounds(&self) -> impl Iterator<Item = [f64; 4]> + '_ {
        self.building_sites.iter().map(|site| {
            let (min_x, min_z, max_x, max_z) = site.grading_bounds();
            [min_x, min_z, max_x, max_z].map(f64::from)
        })
    }

    /// Whether a graded terrain query of `rect` reads at least one site. This walks the same
    /// bounded `SiteCells` candidates as [`SiteSource::sites_in_bounds`] without copying a site.
    pub(crate) fn any_graded_site_in_bounds(&self, rect: [f64; 4]) -> bool {
        let query = SiteRectQuery::new(rect, self.max_site_radius_m);
        let mut found = false;
        self.site_cells.visit(query.rect, |idx| {
            found |= self
                .building_sites
                .get(idx)
                .is_some_and(|site| query.holds_visited(site));
        });
        found
    }

    /// Whether any site's flat support pad meets `rect`. The pad is the graded terrain's `Pad`
    /// class, the part held at the support height; paving outside it follows the ground.
    /// O(candidate sites in the 64 m cells × footprint corners).
    #[cfg(any(test, feature = "test-support"))]
    pub fn any_site_pad_in_bounds(&self, rect: [f64; 4]) -> bool {
        let query = SiteRectQuery::new(rect, self.max_site_radius_m);
        let mut found = false;
        self.site_cells.visit(query.rect, |idx| {
            found |= self.building_sites.get(idx).is_some_and(|site| {
                query.holds_visited(site) && polygon_meets_rect(&site.footprint_world, query.rect)
            });
        });
        found
    }

    /// Whether any site's flat support pad holds `pos` (the graded terrain's `Pad` class at that
    /// point, [`site_footprint_contains`]). O(candidate sites in the 64 m cell × footprint
    /// corners).
    #[cfg(any(test, feature = "test-support"))]
    pub fn any_site_pad_at(&self, pos: Vector2) -> bool {
        self.any_site_pad_at_where(pos, |_| true)
    }

    /// [`Self::any_site_pad_at`] among the buildings `keep` accepts (by index), which it asks only
    /// of sites whose pad holds `pos`. Same cost.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn any_site_pad_at_where(&self, pos: Vector2, keep: impl Fn(usize) -> bool) -> bool {
        let rect = [pos.x, pos.y, pos.x, pos.y].map(f64::from);
        let query = SiteRectQuery::new(rect, self.max_site_radius_m);
        let mut found = false;
        self.site_cells.visit(query.rect, |idx| {
            found |= self.building_sites.get(idx).is_some_and(|site| {
                query.holds_visited(site) && site_footprint_contains(&site.footprint_world, pos)
            }) && keep(idx);
        });
        found
    }

    /// Whether any site's held ground holds `pos`: its flat support pad
    /// (`Self::any_site_pad_at`) or one of its ramps (`TERRAIN-78`, the graded terrain's own
    /// ramp predicate), the ground the graded terrain draws from the site rather than the base
    /// and a terrain stroke keeps (`TERRAIN-74`). O(candidate sites in the 64 m cell x
    /// (footprint corners + rulings)).
    pub fn any_site_hold_at(&self, pos: Vector2) -> bool {
        self.any_site_hold_at_where(pos, |_| true)
    }

    /// [`Self::any_site_hold_at`] among the buildings `keep` accepts (by index), which it asks
    /// only of sites holding `pos`. Same cost.
    pub fn any_site_hold_at_where(
        &self,
        pos: Vector2,
        keep: impl Fn(usize) -> bool,
    ) -> bool {
        let rect = [pos.x, pos.y, pos.x, pos.y].map(f64::from);
        let query = SiteRectQuery::new(rect, self.max_site_radius_m);
        let mut found = false;
        self.site_cells.visit(query.rect, |idx| {
            found |= self.building_sites.get(idx).is_some_and(|site| {
                query.holds_visited(site)
                    && (site_footprint_contains(&site.footprint_world, pos) || site.ramp_holds(pos))
            }) && keep(idx);
        });
        found
    }

    /// Whether any site's held ground (its pad or a ramp, [`Self::any_site_hold_at`]) meets
    /// `rect`. O(candidate sites in the 64 m cells x (footprint corners + rulings)).
    pub fn any_site_hold_in_bounds(&self, rect: [f64; 4]) -> bool {
        let query = SiteRectQuery::new(rect, self.max_site_radius_m);
        let mut found = false;
        self.site_cells.visit(query.rect, |idx| {
            found |= self.building_sites.get(idx).is_some_and(|site| {
                query.holds_visited(site)
                    && (polygon_meets_rect(&site.footprint_world, query.rect)
                        || site.ramps.iter().any(|ramp| {
                            // A ramp is the union of the quadrilaterals between its rulings.
                            ramp.rulings.windows(2).any(|pair| {
                                let quad = [pair[0].pad, pair[1].pad, pair[1].road, pair[0].road];
                                polygon_meets_rect(&quad, query.rect)
                            })
                        }))
            });
        });
        found
    }

    /// The support height of the site whose pad or paved surfaces hold `pos`, if any. When
    /// sites overlap, the lowest index wins so the answer does not depend on cell order.
    pub fn site_support_height_at(&self, pos: Vector2) -> Option<f32> {
        let rect = [pos.x, pos.y, pos.x, pos.y].map(f64::from);
        let query = SiteRectQuery::new(rect, self.max_site_radius_m);
        let mut best: Option<(usize, f32)> = None;
        self.site_cells.visit(query.rect, |idx| {
            let Some(site) = self.building_sites.get(idx) else {
                return;
            };
            if best.is_some_and(|(best_idx, _)| best_idx <= idx) || !query.holds_visited(site) {
                return;
            }
            let on_site = site_footprint_contains(&site.footprint_world, pos)
                || site
                    .surfaces
                    .iter()
                    .any(|surface| point_in_polygon_slice(pos, &surface.vertices_world));
            if on_site {
                best = Some((idx, site.support_height_m));
            }
        });
        best.map(|(_, height)| height)
    }

    // Visits the sites a graded terrain query of `rect` reads, through the 64 m site cells.
    fn visit_graded_sites(&self, rect: [f64; 4], mut visit: impl FnMut(&BuildingSiteClient)) {
        let query = SiteRectQuery::new(rect, self.max_site_radius_m);
        self.site_cells.visit(query.rect, |idx| {
            if let Some(site) = self.building_sites.get(idx)
                && query.holds_visited(site)
            {
                visit(site);
            }
        });
    }

    /// Copies the sites the graded terrain bakes and tile lists of rectangles inside `rects`
    /// read, so they can run off the simulation lock (`TERRAIN-07-D`, `TERRAIN-07-E`'s undo
    /// record); `None` while the site index is being rebuilt. `O(sites meeting each rectangle)`,
    /// each site copied once.
    pub fn graded_site_snapshot(&self, rects: Vec<[f64; 4]>) -> Option<SiteSnapshot> {
        self.graded_site_snapshot_with_previous_outlines(rects, &[])
    }

    /// Copies the graded sites with earlier drawn outlines for the given handles, sorted by
    /// handle bits. A road commit uses it for the tiles its undo keeps.
    pub fn graded_site_snapshot_with_previous_outlines(
        &self,
        rects: Vec<[f64; 4]>,
        previous: &[PreviousOutline],
    ) -> Option<SiteSnapshot> {
        if !self.building_site_query_index_ready() {
            return None;
        }
        let mut indices = Vec::new();
        for &rect in &rects {
            let query = SiteRectQuery::new(rect, self.max_site_radius_m);
            let [min_x, min_z, max_x, max_z] = query.rect;
            self.visit_indexed_site_candidates_for_bounds(min_x, min_z, max_x, max_z, |idx| {
                if self
                    .building_sites
                    .get(idx)
                    .is_some_and(|site| query.holds(site))
                {
                    indices.push(idx);
                }
            });
        }
        indices.sort_unstable();
        indices.dedup();
        Some(SiteSnapshot {
            rects,
            max_site_radius_m: self.max_site_radius_m,
            sites: indices
                .into_iter()
                .map(|idx| {
                    let mut site = self.building_sites[idx].clone();
                    if !previous.is_empty() {
                        let handle = self.building_handles.handle(idx).to_bits();
                        if let Ok(i) = previous.binary_search_by_key(&handle, |(h, _)| h.to_bits()) {
                            site.outline = previous[i].1.clone();
                        }
                    }
                    site
                })
                .collect(),
            buckets: Default::default(),
            pending: self.changes_pending(),
        })
    }

    /// Copies every site whose lot centre lies within the largest site radius of `rect`: the
    /// sites a graded terrain query inside it reads, and every site that can answer
    /// [`Self::building_site_blocks_yard_plant`] or [`Self::in_yard_planting`] at a point inside
    /// it (a planting area may reach past the site's footprint and surface bounds, which
    /// [`Self::graded_site_snapshot`] filters by). For the vegetation queries run off the
    /// simulation lock (`RENDER-32-D`); `None` while the site index is being rebuilt.
    /// `O(sites in the rectangle's chunks)`, each copied site once.
    pub fn site_snapshot_by_reach(&self, rect: [f64; 4]) -> Option<SiteSnapshot> {
        if !self.building_site_query_index_ready() {
            return None;
        }
        let query = SiteRectQuery::new(rect, self.max_site_radius_m);
        let [min_x, min_z, max_x, max_z] = query.rect;
        let mut indices = Vec::new();
        self.visit_indexed_site_candidates_for_bounds(min_x, min_z, max_x, max_z, |idx| {
            if self
                .building_sites
                .get(idx)
                .is_some_and(|site| query.reaches(site_lot_center(site)))
            {
                indices.push(idx);
            }
        });
        indices.sort_unstable();
        indices.dedup();
        Some(SiteSnapshot {
            rects: vec![rect],
            max_site_radius_m: self.max_site_radius_m,
            sites: indices
                .into_iter()
                .map(|idx| self.building_sites[idx].clone())
                .collect(),
            buckets: Default::default(),
            pending: self.changes_pending(),
        })
    }
}

// What a graded terrain site query keeps: the rectangle grown past its f32 rounding, and the
// test the allocator and its snapshots share.
struct SiteRectQuery {
    rect: [f32; 4],
    reach: f32,
}

impl SiteRectQuery {
    // Whether a lot centre lies within the reach of the rectangle.
    fn reaches(&self, centre: Vector2) -> bool {
        let [min_x, min_z, max_x, max_z] = self.rect;
        let dx = (min_x - centre.x).max(centre.x - max_x).max(0.0);
        let dz = (min_z - centre.y).max(centre.y - max_z).max(0.0);
        dx * dx + dz * dz <= self.reach * self.reach
    }

    fn new(rect: [f64; 4], max_site_radius_m: f32) -> Self {
        // Grown past the f32 rounding of the rectangle: a site more only adds inputs.
        let rect = [
            rect[0] - SITE_RECT_SLACK_M,
            rect[1] - SITE_RECT_SLACK_M,
            rect[2] + SITE_RECT_SLACK_M,
            rect[3] + SITE_RECT_SLACK_M,
        ]
        .map(|value| value as f32);
        Self {
            rect,
            reach: max_site_radius_m.max(0.0) + SITE_REACH_SLACK_M,
        }
    }

    fn holds(&self, site: &BuildingSiteClient) -> bool {
        self.holds_parts(site_lot_center(site), || site.grading_bounds())
    }

    // Whether a site's bounds meet the rectangle, without the reach prefilter.
    fn meets(&self, (site_min_x, site_min_z, site_max_x, site_max_z): (f32, f32, f32, f32)) -> bool {
        let [min_x, min_z, max_x, max_z] = self.rect;
        site_min_x <= max_x
            && site_max_x >= min_x
            && site_min_z <= max_z
            && site_max_z >= min_z
    }

    // [`Self::holds`] for a site that `SiteCells::visit` of this query's rectangle
    // yielded. The cell entry holds the site's bounds as it was indexed, which the site cells
    // keep equal to `BuildingSiteClient::grading_bounds` (every mutator unindexes a client as it holds
    // it, the test build's `site_index_drift`), and the visit already tested them against the
    // rectangle with the same closed comparisons. Only the reach is left: the graded queries'
    // per-frame site gather walks no polygon or ruling per candidate (round R1c). O(1).
    fn holds_visited(&self, site: &BuildingSiteClient) -> bool {
        debug_assert!(
            {
                let [min_x, min_z, max_x, max_z] = self.rect;
                let (a, b, c, d) = site.grading_bounds();
                a <= max_x && c >= min_x && b <= max_z && d >= min_z
            },
            "a visited site's indexed bounds are not its own"
        );
        self.reaches(site_lot_center(site))
    }

    // Every footprint, surface and planting corner lies within the maximum site radius of its
    // lot centre, so a lot centre farther from the rectangle (plus the polygon test's slack)
    // rules the site out before its polygons are read, as `site_at` does; the rest are the
    // sites whose footprint and surface bounds meet it. `bounds` walks the polygons, so it runs
    // only for a site within reach (`RENDER-46` R46b: the per-frame surface queries walked every
    // captured site's polygons first).
    fn holds_parts(
        &self,
        centre: Vector2,
        bounds: impl FnOnce() -> (f32, f32, f32, f32),
    ) -> bool {
        self.reaches(centre) && self.meets(bounds())
    }
}

/// Ramps that stand in for some captured sites' own in a graded site query of the road tool's
/// snapshots (`TERRAIN-78` round R2: a pose's ramps, [`super::ramp::PoseRamps`]), by lot centre.
pub trait RampOverrides {
    /// The ramps standing in for those of the captured site whose lot centre is `centre`.
    fn ramps_at(&self, centre: Vector2) -> Option<&SiteRamps>;
}

/// No captured site's ramps replaced: the published sites as captured.
pub struct CapturedRamps;

impl RampOverrides for CapturedRamps {
    #[inline]
    fn ramps_at(&self, _: Vector2) -> Option<&SiteRamps> {
        None
    }
}

impl BuildingSiteTerrainSnapshot {
    /// The footprint and pad height of every captured site.
    pub fn for_each_pad(&self, pad: &mut impl FnMut(&[Vector2], f32)) {
        for site in &self.sites {
            pad(&site.footprint_world, site.support_height_m);
        }
    }

    /// Pushes to `out` the captured sites of `snapshots` that a graded terrain site query of
    /// `rect` reads (`TERRAIN-07-E`, the road tool's preview): the allocator's own test
    /// ([`SiteRectQuery`]) at each snapshot's captured radius, a site captured by several
    /// snapshots once (by content: snapshots taken at different times may number it
    /// differently). For a rectangle inside the union of the snapshots' bounds whose sites have
    /// not changed since, these are the allocator's sites, so the bake's inputs are the
    /// allocator's. A site `overrides` names takes those ramps in place of its captured ones, its
    /// bounds tested with them and no reach (the reach only prefilters, and a pose's ramp may
    /// reach past the captured radius). `O(captured sites of the snapshots + n log n)` for the
    /// `n` sites kept, `x log overrides` with overrides.
    pub fn push_graded_sites(
        snapshots: &[std::sync::Arc<BuildingSiteTerrainSnapshot>],
        rect: [f64; 4],
        overrides: &impl RampOverrides,
        out: &mut SiteBuffer,
    ) {
        thread_local! {
            static CANDIDATES: std::cell::RefCell<Vec<(u32, u32)>> =
                const { std::cell::RefCell::new(Vec::new()) };
        }
        let client =
            |&(snapshot, site): &(u32, u32)| &snapshots[snapshot as usize].sites[site as usize];
        fn ramps<'a>(
            overrides: &'a impl RampOverrides,
            site: &'a BuildingSiteTerrainClient,
        ) -> &'a SiteRamps {
            overrides.ramps_at(site.lot_center).unwrap_or(&site.ramps)
        }
        CANDIDATES.with_borrow_mut(|candidates| {
            candidates.clear();
            for (index, snapshot) in snapshots.iter().enumerate() {
                let query = SiteRectQuery::new(rect, snapshot.max_site_radius_m);
                candidates.extend(
                    snapshot
                        .sites
                        .iter()
                        .enumerate()
                        .filter(|(_, site)| {
                            let bounds = |ramps| {
                                with_lot(
                                    site_surface_bounds(&site.footprint_world, &site.surfaces, ramps),
                                    &site.lot_footprint_world,
                                )
                            };
                            match overrides.ramps_at(site.lot_center) {
                                None => query.holds_parts(site.lot_center, || bounds(&site.ramps)),
                                Some(ramps) => query.meets(bounds(ramps)),
                            }
                        })
                        .map(|(site, _)| (index as u32, site as u32)),
                );
            }
            let draw_outline = out.draws_outline();
            let order = |a: &(u32, u32), b: &(u32, u32)| {
                let (a, b) = (client(a), client(b));
                a.graded_content_cmp(ramps(overrides, a), b, ramps(overrides, b), draw_outline)
            };
            candidates.sort_unstable_by(order);
            candidates.dedup_by(|a, b| order(a, b).is_eq());
            for candidate in candidates.iter() {
                let site = client(candidate);
                out.push_built_lot(site.lot_footprint_world);
                push_site_parts(
                    (&site.footprint_world, site.support_height_m),
                    &site.surfaces,
                    site.outline.as_deref(),
                    ramps(overrides, site),
                    out,
                );
            }
        });
    }
}

impl BuildingSiteTerrainClient {
    // A total order on what the graded terrain reads of a site (support height, footprint,
    // surfaces and ramps, by bits; the ramps given, its own or a pose's), so equal content sorts
    // together whatever the building index.
    fn graded_content_cmp(
        &self,
        ramps: &SiteRamps,
        other: &Self,
        other_ramps: &SiteRamps,
        draw_outline: bool,
    ) -> std::cmp::Ordering {
        fn bits(points: &[Vector2]) -> impl Iterator<Item = [u32; 2]> + '_ {
            points.iter().map(|p| [p.x.to_bits(), p.y.to_bits()])
        }
        self.support_height_m
            .to_bits()
            .cmp(&other.support_height_m.to_bits())
            .then_with(|| bits(&self.footprint_world).cmp(bits(&other.footprint_world)))
            .then_with(|| self.surfaces.len().cmp(&other.surfaces.len()))
            .then_with(|| {
                self.surfaces
                    .iter()
                    .zip(&other.surfaces)
                    .map(|(a, b)| {
                        (a.material as u8)
                            .cmp(&(b.material as u8))
                            .then_with(|| bits(&a.vertices_world).cmp(bits(&b.vertices_world)))
                    })
                    .find(|order| order.is_ne())
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .then_with(|| ramp_bits(ramps).cmp(ramp_bits(other_ramps)))
            .then_with(|| {
                if draw_outline {
                    // This order is only used to collapse identical sites across patch snapshots.
                    fn words(rings: &[OutlineRing]) -> impl Iterator<Item = u32> + '_ {
                        rings.iter().flat_map(|ring| {
                            [ring.surface as u32, ring.points.len() as u32]
                                .into_iter()
                                .chain(ring.points.iter().zip(&ring.radii).flat_map(|(p, r)| {
                                    [p.x.to_bits(), p.y.to_bits(), r.to_bits()]
                                }))
                                .chain(ring.side_runs().flat_map(|(side, run)| {
                                    let halves =
                                        |v: f64| [v.to_bits() as u32, (v.to_bits() >> 32) as u32];
                                    std::iter::once(side).chain(run.into_iter().flat_map(halves))
                                }))
                        })
                    }
                    words(self.outline.as_deref().unwrap_or_default())
                        .cmp(words(other.outline.as_deref().unwrap_or_default()))
                } else {
                    std::cmp::Ordering::Equal
                }
            })
            .then_with(|| bits(&self.lot_footprint_world).cmp(bits(&other.lot_footprint_world)))
    }
}

// A site's ramps as the graded terrain's words: an eased ramp (`BUILD-05`) marks its ruling
// count's high bit.
fn ramp_bits(ramps: &SiteRamps) -> impl Iterator<Item = u32> + '_ {
    ramps.iter().flat_map(|ramp| {
        [
            ramp.facing.x.to_bits(),
            ramp.facing.y.to_bits(),
            ramp.rulings.len() as u32 | if ramp.eased { 1 << 31 } else { 0 },
        ]
        .into_iter()
        .chain(ramp.rulings.iter().flat_map(|ruling| {
            [
                ruling.pad.x,
                ruling.pad.y,
                ruling.road.x,
                ruling.road.y,
                ruling.road_height_m,
            ]
            .map(f32::to_bits)
        }))
    })
}

#[inline]
fn push_graded_site(site: &BuildingSiteClient, out: &mut SiteBuffer) {
    out.push_built_lot(site.lot_footprint_world);
    push_site_parts(
        (&site.footprint_world, site.support_height_m),
        &site.surfaces,
        site.outline.as_deref(),
        &site.ramps,
        out,
    );
}

// One site as the graded terrain reads it: its pad, its surfaces in authored order (or the rings
// drawn for them) and its ramps.
// Inlined into `sites_in_bounds`, the graded queries' per-frame site gather (round R1c).
#[inline]
pub(super) fn push_site_parts(
    (footprint, support_height_m): (&[Vector2], f32),
    surfaces: &[BuildingSiteSurfaceClient],
    outline: Option<&[OutlineRing]>,
    ramps: &SiteRamps,
    out: &mut SiteBuffer,
) {
    out.push_site(footprint, support_height_m);
    if let Some(rings) = outline.filter(|_| out.draws_outline()) {
        for ring in rings {
            let material = surfaces[ring.surface].material;
            out.push_ring(material, &ring.points, &ring.radii, ring.side_runs());
        }
        for surface in surfaces {
            out.push_authored_box(&surface.vertices_world);
        }
    } else {
        for surface in surfaces {
            out.push_surface(surface.material, &surface.vertices_world);
        }
    }
    ramps.push_to(out);
}

impl BuildingAllocator {
    /// The sites a terrain build over these bounds needs, copied so that the build can run beside
    /// the simulation. O(sites near the bounds).
    pub fn terrain_site_snapshot_for_world_bounds(
        &self,
        min_x: f32,
        min_z: f32,
        max_x: f32,
        max_z: f32,
    ) -> BuildingSiteTerrainSnapshot {
        let sites = self
            .site_candidate_indices_for_bounds(min_x, min_z, max_x, max_z)
            .into_iter()
            .filter_map(|building_idx| {
                let site = self.building_sites.get(building_idx)?;
                site.overlaps_bounds(min_x, min_z, max_x, max_z).then(|| {
                    BuildingSiteTerrainClient {
                        building_idx,
                        lot_center: site_lot_center(site),
                        footprint_world: site.footprint_world.clone(),
                        support_height_m: site.support_height_m,
                        surfaces: site.surfaces.clone(),
                        outline: site.outline.clone(),
                        ramps: site.ramps.clone(),
                        lot_footprint_world: site.lot_footprint_world,
                        front_dir: site.front_dir,
                    }
                })
            })
            .collect();
        BuildingSiteTerrainSnapshot {
            sites,
            max_site_radius_m: self.max_site_radius_m,
        }
    }

    /// Adds the bounds of every site that meets the rectangle to `out`, each as `[min x, min z, max
    /// x, max z]`.
    pub fn append_building_site_bounds_for_world_bounds(
        &self,
        min_x: f32,
        min_z: f32,
        max_x: f32,
        max_z: f32,
        out: &mut Vec<[f32; 4]>,
    ) {
        out.extend(
            self.site_candidate_indices_for_bounds(min_x, min_z, max_x, max_z)
                .into_iter()
                .filter_map(|building_idx| {
                    let bounds = self.building_sites.get(building_idx)?.bounds();
                    overlaps(bounds, (min_x, min_z, max_x, max_z))
                        .then_some(<[f32; 4]>::from(bounds))
                }),
        );
    }

    /// Marks the terrain within `margin_m` of `bounds` to be drawn again.
    pub fn mark_building_site_terrain_bounds_dirty(
        &self,
        terrain: &mut TerrainSystem,
        bounds: (f32, f32, f32, f32),
        margin_m: f32,
    ) {
        let (min_x, min_z, max_x, max_z) = bounds;
        let margin_m = margin_m.max(0.0);
        terrain.mark_render_patches_for_world_bounds(
            min_x - margin_m,
            min_z - margin_m,
            max_x + margin_m,
            max_z + margin_m,
        );
    }
}

impl BuildingSiteTerrainSnapshot {
    /// Returns each captured site's authored paving and optional resolved rings in building order.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn paving_sites(
        &self,
    ) -> impl Iterator<Item = (&[BuildingSiteSurfaceClient], Option<&[OutlineRing]>)> {
        self.sites
            .iter()
            .map(|site| (site.surfaces.as_slice(), site.outline.as_deref()))
    }
}

fn overlaps(site: (f32, f32, f32, f32), query: (f32, f32, f32, f32)) -> bool {
    site.0 <= query.2 && site.2 >= query.0 && site.1 <= query.3 && site.3 >= query.1
}

/// The building sites meeting some rectangles, copied from the allocator
/// ([`BuildingAllocator::graded_site_snapshot`]): within any of them it answers every graded
/// terrain query with the sites the allocator would give, so a bake from it equals the bake from
/// the allocator bitwise, inputs included. A query inside none of the rectangles is a caller
/// error (debug-asserted).
pub struct SiteSnapshot {
    rects: Vec<[f64; 4]>,
    max_site_radius_m: f32,
    sites: Vec<BuildingSiteClient>,
    // The sites by the `SNAPSHOT_BUCKET_M` square holding their lot centre, in index order,
    // built on the first point query.
    buckets: std::sync::OnceLock<HashMap<(i32, i32), Vec<u32>>>,
    // Whether the allocator held unpublished site changes when copied
    // ([`SiteSource::changes_pending`]).
    pending: bool,
}

// Side of a point query bucket of a site snapshot, metres.
const SNAPSHOT_BUCKET_M: f32 = 64.0;

fn snapshot_bucket(pos: Vector2) -> (i32, i32) {
    (
        (pos.x / SNAPSHOT_BUCKET_M).floor() as i32,
        (pos.y / SNAPSHOT_BUCKET_M).floor() as i32,
    )
}

impl SiteSnapshot {
    /// Built lots in this local snapshot, including the yard outside each pad.
    pub fn grass_lots(&self) -> impl Iterator<Item = [Vector2; 4]> + '_ {
        self.sites.iter().map(|site| site.lot_footprint_world)
    }

    /// Resolves again the ramps of the copied sites whose bounds lie within
    /// [`super::ramp::RAMP_SEARCH_REACH_M`] of one of `pieces` against `roadbed` (`TERRAIN-78`
    /// round R2): a road commit's undo record bakes the tiles it replaced from the pre-commit
    /// roadbed, whose ramps its publication replaced. The site reach grows to cover the resolved
    /// ramps. `O(sites x pieces + near sites x resolve)`, off the simulation lock.
    pub fn resolve_ramps_near(
        &mut self,
        pieces: &[[f64; 4]],
        roadbed: &crate::simulation::network::roadbed::RoadbedSystem,
    ) {
        let reach = super::ramp::RAMP_SEARCH_REACH_M;
        let mut scratch = super::ramp::RampScratch::default();
        for site in &mut self.sites {
            let (a, b, c, d) = site.bounds();
            let near = pieces.iter().any(|piece| {
                f64::from(a) <= piece[2] + reach
                    && f64::from(c) >= piece[0] - reach
                    && f64::from(b) <= piece[3] + reach
                    && f64::from(d) >= piece[1] - reach
            });
            if near {
                site.ramps = super::ramp::resolve_ramps(site.ramp_inputs(), roadbed, &mut scratch);
                self.max_site_radius_m = self.max_site_radius_m.max(site_radius_m(site));
            }
        }
    }

    /// [`BuildingAllocator::building_site_blocks_yard_plant`] at a point inside the snapshot's
    /// rectangles, from a snapshot taken by [`BuildingAllocator::site_snapshot_by_reach`].
    pub fn blocks_yard_plant(&self, pos: Vector2) -> bool {
        self.site_at(pos, |site| {
            site.contains_point(pos)
                .then(|| site.blocks_yard_plant(pos))
        })
        .unwrap_or(false)
    }

    /// [`BuildingAllocator::in_yard_planting`] at a point inside the snapshot's rectangles,
    /// from a snapshot taken by [`BuildingAllocator::site_snapshot_by_reach`].
    pub fn in_yard_planting(&self, pos: Vector2) -> bool {
        self.site_at(pos, |site| site.contains_yard_planting(pos).then_some(()))
            .is_some()
    }

    /// [`BuildingAllocator::on_placed_lot`] at a point inside the snapshot's rectangles, from a
    /// snapshot taken by [`BuildingAllocator::site_snapshot_by_reach`].
    pub fn on_placed_lot(&self, pos: Vector2) -> bool {
        self.site_at(pos, |site| site.holds_placed_lot(pos).then_some(()))
            .is_some()
    }

    // The allocator's `site_at` over the copied sites, which keep the allocator's index order:
    // the lowest-index site that answers, among those whose lot centre is within reach.
    // `O(buckets within reach + their sites)`; the buckets are built once, `O(sites)`.
    fn site_at<T>(
        &self,
        pos: Vector2,
        probe: impl Fn(&BuildingSiteClient) -> Option<T>,
    ) -> Option<T> {
        let reach = self.max_site_radius_m.max(0.0) + SITE_REACH_SLACK_M;
        let mut best: Option<(u32, T)> = None;
        self.visit_buckets(pos - Vector2::splat(reach), pos + Vector2::splat(reach), |index| {
            if best.as_ref().is_some_and(|(found, _)| index >= *found) {
                return;
            }
            let site = &self.sites[index as usize];
            if site_lot_center(site).distance_squared_to(pos) > reach * reach {
                return;
            }
            if let Some(answer) = probe(site) {
                best = Some((index, answer));
            }
        });
        best.map(|(_, answer)| answer)
    }

    // Visits the copied sites whose lot centre lies in a bucket meeting `[low, high]`, bucket by
    // bucket. The buckets are built on the first visit, `O(sites)`.
    fn visit_buckets(&self, low: Vector2, high: Vector2, mut visit: impl FnMut(u32)) {
        let buckets = self.buckets.get_or_init(|| {
            let mut buckets: HashMap<(i32, i32), Vec<u32>> = HashMap::new();
            for (index, site) in self.sites.iter().enumerate() {
                buckets
                    .entry(snapshot_bucket(site_lot_center(site)))
                    .or_default()
                    .push(index as u32);
            }
            buckets
        });
        let (low, high) = (snapshot_bucket(low), snapshot_bucket(high));
        for bx in low.0..=high.0 {
            for bz in low.1..=high.1 {
                for &index in buckets.get(&(bx, bz)).map_or(&[][..], Vec::as_slice) {
                    visit(index);
                }
            }
        }
    }
}

impl SiteSource for SiteSnapshot {
    fn ready(&self) -> bool {
        true
    }

    fn changes_pending(&self) -> bool {
        self.pending
    }

    fn sites_in_bounds(&self, rect: [f64; 4], out: &mut SiteBuffer) {
        debug_assert!(
            self.rects.iter().any(|outer| {
                rect[0] >= outer[0]
                    && rect[1] >= outer[1]
                    && rect[2] <= outer[2]
                    && rect[3] <= outer[3]
            }),
            "graded site snapshot queried outside its rectangles"
        );
        let query = SiteRectQuery::new(rect, self.max_site_radius_m);
        // The graded queries put the sites in their canonical order themselves
        // (`SiteBuffer::gather`), so the buckets' order serves: `O(buckets + their sites)`
        // where every copied site was tested before.
        let [min_x, min_z, max_x, max_z] = query.rect;
        let reach = Vector2::splat(query.reach);
        self.visit_buckets(
            Vector2::new(min_x, min_z) - reach,
            Vector2::new(max_x, max_z) + reach,
            |index| {
                let site = &self.sites[index as usize];
                if query.holds(site) {
                    push_graded_site(site, out);
                }
            },
        );
    }
}

impl BuildingSiteClient {
    /// The walls `class` meets on this site (`BUILD-06`): its footprints or boxes less the
    /// passages high enough for it, or the boxes when no part declares either. O(1) each.
    pub(crate) fn vehicle_structures(
        &self,
        class: crate::simulation::parking::validation::ProofClass,
    ) -> impl Iterator<Item = &[Vector2]> + Clone {
        self.walls
            .iter()
            .flat_map(move |walls| walls.class(class as usize))
    }

    /// Whether `pos` lies inside one of the parts' plan boxes. O(boxes).
    pub fn in_structure_box(&self, pos: Vector2) -> bool {
        self.walls
            .iter()
            .flat_map(|walls| walls.boxes())
            .any(|quad| point_in_polygon_slice(pos, quad))
    }

    /// The yard's walls placed in the world, where the paving's kerbs stop (`BUILD-06` F3): the
    /// parts' footprints uncut by passages, or their boxes where no part has one. O(1) each.
    pub fn yard_walls(&self) -> impl Iterator<Item = &[Vector2]> + Clone {
        self.walls.iter().flat_map(|walls| walls.yard())
    }

    /// Whether the graded pad holds `pos`.
    pub fn contains_point(&self, pos: Vector2) -> bool {
        point_in_polygon_slice(pos, &self.footprint_world)
    }

    /// Whether one of the site's ramps holds `pos` (`TERRAIN-78`, the graded terrain's
    /// predicate). O(rulings).
    pub fn ramp_holds(&self, pos: Vector2) -> bool {
        let (x, z) = (f64::from(pos.x), f64::from(pos.y));
        self.ramps
            .iter()
            .any(|ramp| crate::simulation::terrain::graded::ramp_holds(ramp.facing, ramp.rulings, x, z))
    }

    /// Walls and paving, where even a yard plant cannot stand. A site without imported mesh
    /// bounds knows no walls, so its whole support stays closed as before. The walls are the
    /// parts' boxes, or, where a part has a footprint (`BUILD-06` F3), its solids and, inside the
    /// boxes, the strip [`PLANT_WALL_CLEARANCE_M`] round its outer wall, where its canopies,
    /// eaves, porches and steps stand. O(wall and paving points).
    pub fn blocks_yard_plant(&self, pos: Vector2) -> bool {
        let Some(walls) = self.walls.as_deref().filter(|walls| walls.boxes().next().is_some())
        else {
            return true;
        };
        let walled = if walls.has_footprint() {
            walls
                .solids()
                .any(|solid| point_in_polygon_slice(pos, solid))
                || (walls.outer_rings().any(|ring| {
                    point_near_polygon_slice(pos, ring, PLANT_WALL_CLEARANCE_M)
                }) && walls.boxes().any(|quad| point_in_polygon_slice(pos, quad)))
        } else {
            walls.boxes().any(|quad| point_in_polygon_slice(pos, quad))
        };
        walled
            || self
                .surfaces
                .iter()
                .any(|surface| point_in_polygon_slice(pos, &surface.vertices_world))
    }

    /// Whether the point lies in an authored planting polygon, using the site's edge tolerance.
    pub fn contains_yard_planting(&self, pos: Vector2) -> bool {
        self.planting_world
            .iter()
            .any(|area| point_in_polygon_slice(pos, area))
    }

    /// Whether the point lies on the lot of a building the player placed (`VEG-44`).
    pub(crate) fn holds_placed_lot(&self, pos: Vector2) -> bool {
        self.placed && point_in_polygon_slice(pos, &self.lot_footprint_world)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn height_at(&self, pos: Vector2) -> Option<f32> {
        // Aprons are owned by the graded terrain, not an independent flat plane.
        self.contains_point(pos).then_some(self.support_height_m)
    }

    #[cfg(test)]
    pub(crate) fn raycast(&self, ray_origin: Vector3, ray_dir: Vector3) -> Option<Vector3> {
        if ray_dir.length_squared() <= f32::EPSILON {
            return None;
        }

        let mut best: Option<(f32, Vector3)> = None;
        update_site_plane_ray_hit(
            &mut best,
            ray_origin,
            ray_dir,
            self.support_height_m,
            &self.footprint_world,
        );
        best.map(|(_, hit)| hit)
    }
}

impl BuildingAllocator {
    /// Conservative O(1) exclusion check; stale indices retain the ordinary exact query.
    pub(crate) fn has_explicit_cell_sites(&self) -> bool {
        !self.building_sites.is_empty()
            && (!self.building_site_query_index_ready() || !self.explicit_cell_sites.is_empty())
    }

    /// Whether the site queries can read the chunk lists, the chunk bounds and the largest lot:
    /// the zone index is current, or its site part was readied for a hover since it was last
    /// marked stale ([`Self::prepare_site_query_chunks`]). Else they scan every site, with the
    /// same answers. O(1).
    pub(crate) fn site_chunks_ready(&self) -> bool {
        self.building_sites.len() == self.buildings.len()
            && (!self.dirty_index || self.site_chunks_current)
            && !self.building_chunks.is_empty()
    }

    /// Whether bounded site queries can run without rebuilding or scanning the building store:
    /// the site clients are current and so is the index's site part, with the whole index or
    /// readied alone ([`Self::prepare_site_query_chunks`], `ALLOC-05`), which is all a site
    /// query reads. Preview workers must defer unprepared inputs to normal allocator/terrain
    /// maintenance. O(1).
    pub fn building_site_query_index_ready(&self) -> bool {
        self.building_sites.len() == self.buildings.len()
            && (self.buildings.is_empty() || self.site_chunks_ready())
    }

    /// Rebuilds the derived site clients and the whole zone index when stale, for the
    /// simulation's own readers: its steps, the player's edits and loading. The rebuild resets
    /// the vacancy lists to building order, so a reader outside the simulation's order (a
    /// renderer, hover, pointer, overlay or inspector) readies only the site part instead
    /// ([`Self::prepare_site_query_chunks`], `ALLOC-05`).
    pub fn prepare_building_site_query_index(&mut self, zone_cell_m: f32) {
        if self.building_sites.len() != self.buildings.len() {
            self.rebuild_building_site_clients(zone_cell_m);
        }
        if self.zone_index_needs_rebuild() {
            // Inside a road edit's removal span a kept index is repaired (`PARCEL-67`).
            self.repair_stale_zone_index();
        }
    }

    /// Whether [`Self::prepare_building_site_query_index`] would rebuild the zone index. The
    /// rebuild also resets the vacancy lists to building order, which admission reads, so work
    /// that may run before the index's next reader (the census book's preparation for planning,
    /// `SIM-02-K`) waits until that reader has rebuilt it. O(1).
    pub fn zone_index_needs_rebuild(&self) -> bool {
        self.dirty_index || (self.building_chunks.is_empty() && !self.buildings.is_empty())
    }

    /// Ground a site draws on: its lot and any paving run on past the lot line to the road.
    pub fn site_dirty_bounds(&self, building_idx: usize) -> Option<(f32, f32, f32, f32)> {
        self.building_sites.get(building_idx).map(BuildingSiteClient::grading_bounds)
    }

    /// The site's side of a change for the graded terrain ([`SiteChange`]): its
    /// [`Self::site_dirty_bounds`] and support height now. Read before a change for the old
    /// site and after it for the new one.
    pub fn site_change(&self, building_idx: usize) -> Option<SiteChange> {
        let bounds = self.site_dirty_bounds(building_idx)?;
        let site = &self.building_sites[building_idx];
        Some(SiteChange {
            bounds: bounds.into(),
            support_height_m: site.support_height_m,
            ramp_heights_m: site.ramp_heights_m(),
        })
    }

    /// Queues one site change's bounds in the terrain outbox. Boxes stay separate: a box
    /// merged over changes far apart would refresh every terrain patch between them
    /// (`SIM-02-K`). O(1) amortized.
    pub fn accumulate_pending_site_dirty_bounds(
        &mut self,
        bounds: Option<(f32, f32, f32, f32)>,
    ) {
        if let Some(bounds) = bounds {
            self.building_site_dirty_bounds.push(bounds);
        }
    }

    /// Publishes a site again as it stands, for the tests of the packages above.
    #[cfg(any(test, feature = "test-support"))]
    pub fn republish_site(&mut self, building_idx: usize) {
        let unchanged = self.site_change(building_idx);
        self.record_building_site_change(building_idx, unchanged);
    }

    /// Records terrain changes for every site and cell exclusions only for explicit sites:
    /// the change's bounds in the legacy outbox and the whole [`SiteChange`] in the graded
    /// terrain's (`TERRAIN-07-C`). Ordinary parcels own their cell claims; clearing occupancy
    /// already queues their local frontage revalidation. Geometry work is bounded by edited
    /// sites, not their union's area.
    /// The site's ramps resolve at the next publication (`TERRAIN-78`).
    pub(crate) fn record_building_site_change(
        &mut self,
        building_idx: usize,
        change: Option<SiteChange>,
    ) {
        self.record_site_ground_change(building_idx, change);
        let handle = self.building_handles.handle(building_idx);
        if !handle.is_none() {
            self.ramp_pending.push(handle);
            // the parcel book's tap (round G1b): its land is told at the book's next adoption
            self.land_noted.push(handle);
        }
    }

    /// The ground part of [`Self::record_building_site_change`]: parking's journal and
    /// [`Self::record_site_ramp_change`]'s outboxes. Returns the change's bounds.
    pub(super) fn record_site_ground_change(
        &mut self,
        building_idx: usize,
        change: Option<SiteChange>,
    ) -> Option<(f32, f32, f32, f32)> {
        let handle = self.building_handles.handle(building_idx);
        if !handle.is_none() {
            self.parking_site_changes.push(handle);
        }
        self.record_site_ramp_change(change)
    }

    /// One side of a resolved ramp's change (`TERRAIN-78`): the graded terrain's outbox and the
    /// legacy one only; no cell reads a ramp. A ramp is ground: the lot proof, the kerb
    /// blockers and the door catchments read the lot, the walls, the paving and the roads,
    /// none of which a ramp changes, so the site stays out of parking's journal (whose
    /// publication rebuilt the catchments of every door within 512 m mid-commit, 15 ms of a
    /// road commit on the 30k city, round R1c). The parked poses and bay paint follow through
    /// the graded site edit's ground invalidation, the lot edges through the marks of the
    /// change's bounds. Returns the change's bounds. O(1) amortized.
    pub(super) fn record_site_ramp_change(
        &mut self,
        change: Option<SiteChange>,
    ) -> Option<(f32, f32, f32, f32)> {
        let bounds = change.map(|change| {
            let [min_x, min_z, max_x, max_z] = change.bounds;
            (min_x, min_z, max_x, max_z)
        });
        self.graded_site_changes.extend(change);
        self.accumulate_pending_site_dirty_bounds(bounds);
        bounds
    }

    /// Takes the queued per-change site boxes, leaving the outbox empty; hand the storage back
    /// with [`Self::return_site_dirty_bounds_storage`] to keep its capacity.
    pub fn take_pending_site_dirty_bounds(&mut self) -> Vec<(f32, f32, f32, f32)> {
        std::mem::take(&mut self.building_site_dirty_bounds)
    }

    /// Returns a drained outbox's storage when nothing was queued meanwhile. O(1).
    pub fn return_site_dirty_bounds_storage(
        &mut self,
        mut storage: Vec<(f32, f32, f32, f32)>,
    ) {
        if self.building_site_dirty_bounds.is_empty() {
            storage.clear();
            self.building_site_dirty_bounds = storage;
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn sample_building_site_height(&self, pos: Vector2) -> Option<f32> {
        self.site_at(pos, |site| site.height_at(pos))
    }

    /// Whether a site stops an authored plant at `pos`: inside its flat support, only on the
    /// building's own walls or on authored paving, so a yard's lawn takes hedges, shrubs and
    /// trees. Wild vegetation keeps the whole support clear through
    /// `Self::sample_building_site_height`. Same bounded chunk lookup.
    pub fn building_site_blocks_yard_plant(&self, pos: Vector2) -> bool {
        self.site_at(pos, |site| {
            site.contains_point(pos)
                .then(|| site.blocks_yard_plant(pos))
        })
        .unwrap_or(false)
    }

    /// Whether `pos` lies in a building's yard planting area. Same bounded chunk lookup.
    pub fn in_yard_planting(&self, pos: Vector2) -> bool {
        self.site_at(pos, |site| site.contains_yard_planting(pos).then_some(()))
            .is_some()
    }

    /// Whether `pos` lies on the lot of a building the player placed (`VEG-44`). Same bounded
    /// chunk lookup.
    pub fn on_placed_lot(&self, pos: Vector2) -> bool {
        self.site_at(pos, |site| site.holds_placed_lot(pos).then_some(()))
            .is_some()
    }

    // The lowest-index site for which `probe` answers at `pos`, through the 512 m chunk index;
    // a linear scan only while the index is being rebuilt. Every probe needs `pos` in one of the
    // site's footprint, surface or planting polygons or its placed lot, whose vertices lie within the exact
    // `max_site_radius_m` of the lot center; the polygon test accepts points up to
    // `SITE_POINT_EPS_M` outside an edge. Sites whose lot center is farther away than that,
    // plus `SITE_REACH_SLACK_M` for the tolerance and f32 rounding, cannot answer and are
    // skipped before their polygons are read (`SIM-02-K`).
    fn site_at<T>(
        &self,
        pos: Vector2,
        probe: impl Fn(&BuildingSiteClient) -> Option<T>,
    ) -> Option<T> {
        if !self.site_chunks_ready() {
            return self.building_sites.iter().find_map(probe);
        }

        let margin_m = self.max_site_radius_m.max(0.0);
        let reach_sq = (margin_m + SITE_REACH_SLACK_M) * (margin_m + SITE_REACH_SLACK_M);
        let [min_chunk_x, max_chunk_x, min_chunk_z, max_chunk_z] = site_chunk_range(pos, margin_m);

        let mut best_idx = usize::MAX;
        let mut best = None;
        for chunk_x in min_chunk_x..=max_chunk_x {
            for chunk_z in min_chunk_z..=max_chunk_z {
                let Some(indices) = self.building_chunks.get(&(chunk_x, chunk_z)) else {
                    continue;
                };
                for &idx in indices {
                    if idx >= best_idx || idx >= self.building_sites.len() {
                        continue;
                    }
                    let site = &self.building_sites[idx];
                    if site_lot_center(site).distance_squared_to(pos) > reach_sq {
                        continue;
                    }
                    let Some(answer) = probe(site) else {
                        continue;
                    };
                    best_idx = idx;
                    best = Some(answer);
                }
            }
        }

        best
    }

    /// The support height, yard-plant block and planting answers at `pos`, by `site_at` and by
    /// the unfiltered scan it replaced, for regressions that compare the two.
    #[cfg(any(test, feature = "test-support"))]
    pub fn site_answers_both_ways(&self, pos: Vector2) -> [(Option<f32>, bool, bool); 2] {
        let blocks = |site: &BuildingSiteClient| {
            site.contains_point(pos)
                .then(|| site.blocks_yard_plant(pos))
        };
        let planting = |site: &BuildingSiteClient| {
            site.planting_world
                .iter()
                .any(|area| point_in_polygon_slice(pos, area))
                .then_some(())
        };
        [
            (
                self.site_at(pos, |site| site.height_at(pos)),
                self.site_at(pos, blocks).unwrap_or(false),
                self.site_at(pos, planting).is_some(),
            ),
            (
                self.site_at_unfiltered(pos, |site| site.height_at(pos)),
                self.site_at_unfiltered(pos, blocks).unwrap_or(false),
                self.site_at_unfiltered(pos, planting).is_some(),
            ),
        ]
    }

    // `site_at` before the lot-centre skip (`SIM-02-K`), unchanged.
    #[cfg(any(test, feature = "test-support"))]
    fn site_at_unfiltered<T>(
        &self,
        pos: Vector2,
        probe: impl Fn(&BuildingSiteClient) -> Option<T>,
    ) -> Option<T> {
        if self.dirty_index
            || self.building_sites.len() != self.buildings.len()
            || self.building_chunks.is_empty()
        {
            return self.building_sites.iter().find_map(probe);
        }

        let margin_m = self.max_site_radius_m.max(0.0);
        let chunk_size = RegionGraph::CHUNK_SIZE;
        let min_chunk_x = ((pos.x - margin_m) / chunk_size).floor() as i32;
        let max_chunk_x = ((pos.x + margin_m) / chunk_size).floor() as i32;
        let min_chunk_z = ((pos.y - margin_m) / chunk_size).floor() as i32;
        let max_chunk_z = ((pos.y + margin_m) / chunk_size).floor() as i32;

        let mut best_idx = usize::MAX;
        let mut best = None;
        for chunk_x in min_chunk_x..=max_chunk_x {
            for chunk_z in min_chunk_z..=max_chunk_z {
                let Some(indices) = self.building_chunks.get(&(chunk_x, chunk_z)) else {
                    continue;
                };
                for &idx in indices {
                    if idx >= best_idx || idx >= self.building_sites.len() {
                        continue;
                    }
                    let Some(answer) = probe(&self.building_sites[idx]) else {
                        continue;
                    };
                    best_idx = idx;
                    best = Some(answer);
                }
            }
        }

        best
    }

    #[cfg(test)]
    pub(crate) fn raycast_building_site_surface(
        &self,
        ray_origin: Vector3,
        ray_dir: Vector3,
        world_bounds: (f32, f32, f32, f32),
    ) -> Option<Vector3> {
        let ray_denom = ray_dir.length_squared();
        if !ray_origin.y.is_finite()
            || !ray_dir.y.is_finite()
            || !ray_denom.is_finite()
            || ray_denom <= f32::EPSILON
            || self.dirty_index
            || self.building_sites.len() != self.buildings.len()
            || self.building_chunks.is_empty()
        {
            return None;
        }

        let (min_x, min_z, max_x, max_z) = projected_ray_bounds_in_world(
            ray_origin,
            ray_dir,
            world_bounds.0,
            world_bounds.1,
            world_bounds.2,
            world_bounds.3,
        )?;
        let mut best: Option<(f32, usize, Vector3)> = None;
        self.visit_indexed_site_candidates_for_bounds(min_x, min_z, max_x, max_z, |building_idx| {
            let Some(site) = self.building_sites.get(building_idx) else {
                return;
            };
            let Some(hit) = site.raycast(ray_origin, ray_dir) else {
                return;
            };
            let t = (hit - ray_origin).dot(ray_dir) / ray_denom;
            if t < 0.0 {
                return;
            }
            if best.as_ref().is_none_or(|(best_t, best_idx, _)| {
                t < *best_t || (t == *best_t && building_idx < *best_idx)
            }) {
                best = Some((t, building_idx, hit));
            }
        });
        best.map(|(_, _, hit)| hit)
    }

    fn visit_indexed_site_candidates_for_bounds(
        &self,
        min_x: f32,
        min_z: f32,
        max_x: f32,
        max_z: f32,
        mut visit: impl FnMut(usize),
    ) {
        let margin_m = self.max_site_radius_m.max(0.0);
        let chunk_size = RegionGraph::CHUNK_SIZE;
        let min_chunk_x = ((min_x.min(max_x) - margin_m) / chunk_size).floor() as i32;
        let max_chunk_x = ((min_x.max(max_x) + margin_m) / chunk_size).floor() as i32;
        let min_chunk_z = ((min_z.min(max_z) - margin_m) / chunk_size).floor() as i32;
        let max_chunk_z = ((min_z.max(max_z) + margin_m) / chunk_size).floor() as i32;

        for chunk_x in min_chunk_x..=max_chunk_x {
            for chunk_z in min_chunk_z..=max_chunk_z {
                let Some(indices) = self.building_chunks.get(&(chunk_x, chunk_z)) else {
                    continue;
                };
                for &building_idx in indices {
                    if building_idx < self.building_sites.len() {
                        visit(building_idx);
                    }
                }
            }
        }
    }

    /// Returns site indices whose chunk coverage may overlap the world bounds.
    pub fn site_candidate_indices_for_bounds(
        &self,
        min_x: f32,
        min_z: f32,
        max_x: f32,
        max_z: f32,
    ) -> Vec<usize> {
        if !self.site_chunks_ready() {
            return (0..self.building_sites.len()).collect();
        }

        let mut candidates = Vec::new();
        self.visit_indexed_site_candidates_for_bounds(min_x, min_z, max_x, max_z, |building_idx| {
            candidates.push(building_idx)
        });
        candidates.sort_unstable();
        candidates.dedup();
        candidates
    }
}

#[cfg(test)]
fn projected_ray_bounds_in_world(
    ray_origin: Vector3,
    ray_dir: Vector3,
    min_x: f32,
    min_z: f32,
    max_x: f32,
    max_z: f32,
) -> Option<(f32, f32, f32, f32)> {
    if !ray_origin.x.is_finite()
        || !ray_origin.z.is_finite()
        || !ray_dir.x.is_finite()
        || !ray_dir.z.is_finite()
    {
        return None;
    }

    let mut entry_t = f32::NEG_INFINITY;
    let mut exit_t = f32::INFINITY;
    clip_projected_ray_axis(
        ray_origin.x,
        ray_dir.x,
        min_x.min(max_x),
        min_x.max(max_x),
        &mut entry_t,
        &mut exit_t,
    )?;
    clip_projected_ray_axis(
        ray_origin.z,
        ray_dir.z,
        min_z.min(max_z),
        min_z.max(max_z),
        &mut entry_t,
        &mut exit_t,
    )?;
    if exit_t < entry_t || exit_t < 0.0 {
        return None;
    }
    if !entry_t.is_finite() || !exit_t.is_finite() {
        return Some((ray_origin.x, ray_origin.z, ray_origin.x, ray_origin.z));
    }

    let start_t = entry_t.max(0.0);
    let end_t = exit_t.max(start_t);
    let start = ray_origin + ray_dir * start_t;
    let end = ray_origin + ray_dir * end_t;
    Some((
        start.x.min(end.x),
        start.z.min(end.z),
        start.x.max(end.x),
        start.z.max(end.z),
    ))
}

#[cfg(test)]
fn clip_projected_ray_axis(
    origin: f32,
    direction: f32,
    min: f32,
    max: f32,
    entry_t: &mut f32,
    exit_t: &mut f32,
) -> Option<()> {
    if direction.abs() <= f32::EPSILON {
        return (origin >= min && origin <= max).then_some(());
    }

    let t0 = (min - origin) / direction;
    let t1 = (max - origin) / direction;
    *entry_t = entry_t.max(t0.min(t1));
    *exit_t = exit_t.min(t0.max(t1));
    Some(())
}

#[cfg(test)]
mod reach_tests {
    use super::SiteRectQuery;
    use godot::prelude::Vector2;
    use std::cell::Cell;

    // `RENDER-46` R46b: a site out of reach is refused before its polygons are walked; within
    // reach the bounds decide, as before.
    #[test]
    fn a_site_out_of_reach_is_refused_before_its_bounds_are_read() {
        let query = SiteRectQuery::new([0.0, 0.0, 10.0, 10.0], 20.0);
        let walked = &Cell::new(0);
        let bounds = |value| {
            move || {
                walked.set(walked.get() + 1);
                value
            }
        };
        let far = Vector2::new(100.0, 5.0);
        assert!(!query.holds_parts(far, bounds((95.0, 0.0, 105.0, 10.0))));
        assert_eq!(walked.get(), 0);
        let near = Vector2::new(15.0, 5.0);
        assert!(query.holds_parts(near, bounds((9.0, 0.0, 21.0, 10.0))));
        assert!(!query.holds_parts(near, bounds((11.0, 0.0, 21.0, 10.0))));
        assert_eq!(walked.get(), 2);
    }
}
