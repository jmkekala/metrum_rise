// SPDX-License-Identifier: GPL-3.0-or-later

//! The ramp between a building site's pad and its street (`TERRAIN-78`, `docs/terrain.md`
//! "Sites, pads and paving"): in the lot's front tie-in strip, directly in front of the pad, the
//! ground runs on every line along the lot's facing direction straight from the pad's edge to the
//! road's outer edge. Lawn and paving alike.
//!
//! A site's ramps are a pure function of its footprint, its lot and the roadbed's grounded outer
//! chains in front of it, resolved by the node layer's two publication hooks and once at load,
//! never saved. Each ramp is a list of parallel rulings, broken at the pad's corners in the strip
//! and at the road chain's vertices (less those on a straight, evenly graded stretch, within
//! 0.5 mm), so between two rulings the pad's edge, the road's edge and its height are linear and
//! the terrain evaluates it in closed form.

use super::derive::lot_support_inset_m;
use super::geometry::site_lot_center;
use super::model::{BuildingSiteClient, SiteRamp, SiteRamps};
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::buildings::allocator::geometry::MAX_FRONT_GAP_M;
use crate::simulation::network::roadbed::{PieceId, RoadbedSystem};
use crate::simulation::terrain::graded::RampRuling;
use godot::prelude::Vector2;
use rayon::prelude::*;

// How far behind the strip's inner line the pad may stop and still reach it: the pad's front
// edge lies on the line in the lot's frame, and its world corners are `f32`.
const PAD_REACH_M: f64 = 0.05;
// How far past the lot's front line a ruling looks for the road's edge: the widest front gap a
// curve leaves (`MAX_FRONT_GAP_M`) and slack for the corners' rounding.
const ROAD_REACH_M: f64 = MAX_FRONT_GAP_M as f64 + 0.5;
// A road edge this far behind the pad's edge still ends a ruling, which then has no length.
const BACK_SLACK_M: f64 = 0.01;
// Breakpoints closer than this merge: far above the `f32` rounding of the rulings' corners, so
// the terrain's rulings keep their order across.
const BREAK_MERGE_M: f64 = 0.01;
// How far a ruling's pad depth, road depth and road height may lie from the straight line
// between the rulings kept around it and still be dropped (round R1c, the user's 0.5 mm of
// `docs/terrain.md`): far below the 1 cm line bar.
const LINEAR_M: f64 = 0.0005;

// A ruling in the lot's frame: its position across, the pad's and the road's depth along the
// facing direction and the road edge's height.
type FrameRuling = (f64, f64, f64, f64);

/// How far a site's ramps can reach past its footprint's bounds: the front strip
/// (`BUILDING_SITE_LOT_TIE_IN_WIDTH_M`), the pad's reach and a ruling's search past the lot line.
/// A road change outside this distance of a footprint's bounds cannot change its ramps.
pub(crate) const RAMP_SEARCH_REACH_M: f64 = 2.0 + PAD_REACH_M + ROAD_REACH_M + 0.5;

/// Reused buffers of a ramp resolve.
#[derive(Default)]
pub(crate) struct RampScratch {
    pieces: Vec<PieceId>,
    // Road seams in the lot's frame: `[s, t, h]` at each end.
    seams: Vec<[[f64; 3]; 2]>,
    hull: Vec<[f64; 2]>,
    breaks: Vec<f64>,
    rulings: Vec<Option<FrameRuling>>,
    // One run of consecutive rulings that meet a road edge, and the ones thinning keeps of it.
    run: Vec<FrameRuling>,
    kept: Vec<FrameRuling>,
}

// A lot's frame: the origin (the lot centre), the facing direction `f` and the tangent `(-fz,
// fx)` across, all in `f64`.
#[derive(Clone, Copy)]
struct Frame {
    origin: [f64; 2],
    f: [f64; 2],
}

impl Frame {
    fn local(self, p: [f64; 2]) -> [f64; 2] {
        let (dx, dz) = (p[0] - self.origin[0], p[1] - self.origin[1]);
        [-dx * self.f[1] + dz * self.f[0], dx * self.f[0] + dz * self.f[1]]
    }

    fn world(self, [s, t]: [f64; 2]) -> Vector2 {
        let [fx, fz] = self.f;
        Vector2::new(
            (self.origin[0] - s * fz + t * fx) as f32,
            (self.origin[1] + s * fx + t * fz) as f32,
        )
    }
}

fn f64v(p: Vector2) -> [f64; 2] {
    [f64::from(p.x), f64::from(p.y)]
}

/// The ramps of `site` against the grounded outer chains of `roadbed` (`TERRAIN-78`): across the
/// extent of the pad's part within [`PAD_REACH_M`] of the front strip's inner line, one ruling at
/// each breakpoint (the ends, the pad's corners in the strip and the road seams' ends between),
/// from the pad's front edge along the facing direction to the first road seam it meets within
/// [`ROAD_REACH_M`] of the lot's front line, at that seam's height. A run of consecutive rulings
/// that meet a road edge is one ramp, thinned to the rulings that are not linear within
/// [`LINEAR_M`] of their neighbours; a ruling that meets none breaks it. A tunnel approach's
/// seams (retained) end no ruling. Empty without a facing direction or a pad reaching the strip.
/// `O(hull corners + seams in the strip's box x breakpoints + breakpoints^2)` plus the roadbed's
/// piece lookup.
pub(crate) fn resolve_ramps(
    site: &BuildingSiteClient,
    roadbed: &RoadbedSystem,
    scratch: &mut RampScratch,
) -> Vec<SiteRamp> {
    let facing = site.front_dir;
    if facing.length_squared() <= 1.0e-12 || site.footprint_world.len() < 3 {
        return Vec::new();
    }
    let facing = facing.normalized();
    let frame = Frame {
        origin: f64v(site_lot_center(site)),
        f: f64v(facing),
    };
    let lot = site.lot_footprint_world.map(|p| frame.local(f64v(p)));
    let half_width = lot.iter().map(|p| p[0].abs()).fold(0.0, f64::max);
    let front = lot.iter().map(|p| p[1]).fold(f64::NEG_INFINITY, f64::max);
    let inset = f64::from(lot_support_inset_m(half_width as f32, front as f32));
    let cut = front - inset - PAD_REACH_M;
    let reach = front + ROAD_REACH_M;
    let RampScratch {
        pieces,
        seams,
        hull,
        breaks,
        rulings,
        run,
        kept,
    } = scratch;
    hull.clear();
    hull.extend(site.footprint_world.iter().map(|&p| frame.local(f64v(p))));
    // The pad's extent across within the strip's reach: its corners there and its sides'
    // crossings of the cut line.
    let (mut s0, mut s1) = (f64::INFINITY, f64::NEG_INFINITY);
    let n = hull.len();
    for i in 0..n {
        let (a, b) = (hull[i], hull[(i + 1) % n]);
        if a[1] >= cut {
            (s0, s1) = (s0.min(a[0]), s1.max(a[0]));
        }
        if (a[1] >= cut) != (b[1] >= cut) {
            let s = a[0] + (b[0] - a[0]) * ((cut - a[1]) / (b[1] - a[1]));
            (s0, s1) = (s0.min(s), s1.max(s));
        }
    }
    if s1 - s0 < BREAK_MERGE_M {
        return Vec::new();
    }
    // The road seams in front of that part of the pad, in the lot's frame.
    let corners = [[s0, cut], [s1, cut], [s0, reach], [s1, reach]].map(|p| f64v(frame.world(p)));
    let rect = corners.iter().fold(
        [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ],
        |b, p| [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])],
    );
    let rect = [rect[0] - 0.01, rect[1] - 0.01, rect[2] + 0.01, rect[3] + 0.01];
    seams.clear();
    roadbed.for_each_grounded_seam_in_bounds(rect, pieces, |[a, b], retained| {
        if retained {
            return;
        }
        let [a, b] = [a, b].map(|p| {
            let [s, t] = frame.local([p.x, p.z]);
            [s, t, p.y]
        });
        if a[0].max(b[0]) >= s0 && a[0].min(b[0]) <= s1 {
            seams.push([a, b]);
        }
    });
    if seams.is_empty() {
        return Vec::new();
    }
    // Breakpoints: the ends, the pad's corners in the strip and the seams' ends between them.
    breaks.clear();
    breaks.extend(hull.iter().filter(|p| p[1] >= cut).map(|p| p[0]));
    breaks.extend(seams.iter().flat_map(|[a, b]| [a[0], b[0]]));
    breaks.retain(|&s| s > s0 && s < s1);
    breaks.sort_unstable_by(f64::total_cmp);
    let mut merged = vec![s0];
    for &s in breaks.iter() {
        if s - merged[merged.len() - 1] >= BREAK_MERGE_M && s1 - s >= BREAK_MERGE_M {
            merged.push(s);
        }
    }
    merged.push(s1);
    rulings.clear();
    rulings.extend(merged.iter().map(|&s| {
        let pad = pad_edge(hull, s)?;
        let (road, height) = road_edge(seams, s, pad, reach)?;
        Some((s, pad, road.max(pad), height))
    }));
    let mut ramps = Vec::new();
    run.clear();
    for ruling in rulings.iter().copied().chain(std::iter::once(None)) {
        match ruling {
            Some(ruling) => run.push(ruling),
            None => {
                if run.len() >= 2 {
                    thin_linear(run, kept);
                    let rulings = kept.iter().map(|&(s, pad, road, height)| RampRuling {
                        pad: frame.world([s, pad]),
                        road: frame.world([s, road]),
                        road_height_m: height as f32,
                    });
                    ramps.push(SiteRamp {
                        facing,
                        rulings: rulings.collect(),
                    });
                }
                run.clear();
            }
        }
    }
    ramps
}

// The rulings of `run` (at least two, by ascending position across) that its ramp needs, into
// `kept`: the ends, and each ruling that the straight line between the kept rulings around it
// does not reproduce within [`LINEAR_M`] in pad depth, road depth and height (a road chain's
// vertex on a straight, evenly graded edge adds nothing). Between two rulings the terrain
// evaluates the ramp linearly in all three, so a dropped ruling moves the surface by at most
// that much. Greedy from the first ruling, each dropped one checked against the line it ends
// on. `O(run^2)` at resolve, off the frame path; a run is a handful of rulings.
fn thin_linear(run: &[FrameRuling], kept: &mut Vec<FrameRuling>) {
    let fits = |a: FrameRuling, c: FrameRuling, b: FrameRuling| {
        let u = (b.0 - a.0) / (c.0 - a.0);
        let off = |p: f64, q: f64, at: f64| (p + u * (q - p) - at).abs();
        off(a.1, c.1, b.1) <= LINEAR_M
            && off(a.2, c.2, b.2) <= LINEAR_M
            && off(a.3, c.3, b.3) <= LINEAR_M
    };
    kept.clear();
    kept.push(run[0]);
    let mut anchor = 0;
    for next in 2..run.len() {
        if !(anchor + 1..next).all(|between| fits(run[anchor], run[next], run[between])) {
            anchor = next - 1;
            kept.push(run[anchor]);
        }
    }
    kept.push(run[run.len() - 1]);
}

// The pad's front edge on the line `s` across: the largest depth of the hull's sides there.
fn pad_edge(hull: &[[f64; 2]], s: f64) -> Option<f64> {
    let n = hull.len();
    let mut best: Option<f64> = None;
    for i in 0..n {
        let (a, b) = (hull[i], hull[(i + 1) % n]);
        if s < a[0].min(b[0]) || s > a[0].max(b[0]) {
            continue;
        }
        let t = if a[0] == b[0] {
            a[1].max(b[1])
        } else {
            a[1] + (b[1] - a[1]) * ((s - a[0]) / (b[0] - a[0]))
        };
        best = Some(best.map_or(t, |best| best.max(t)));
    }
    best
}

// The first road seam the line `s` meets from the pad's edge `pad` towards the street, within
// `reach`: its depth and height there. A seam along the line meets it nowhere but at its ends,
// which the neighbouring rulings take.
fn road_edge(seams: &[[[f64; 3]; 2]], s: f64, pad: f64, reach: f64) -> Option<(f64, f64)> {
    let mut best: Option<(f64, f64)> = None;
    for &[a, b] in seams {
        if a[0] == b[0] || s < a[0].min(b[0]) || s > a[0].max(b[0]) {
            continue;
        }
        let u = (s - a[0]) / (b[0] - a[0]);
        let t = a[1] + (b[1] - a[1]) * u;
        if t < pad - BACK_SLACK_M || t > reach || best.is_some_and(|(best, _)| best <= t) {
            continue;
        }
        best = Some((t, a[2] + (b[2] - a[2]) * u));
    }
    best
}

/// [`resolve_ramps`] with its own buffers, for tests that build sites by hand.
#[cfg(test)]
pub(crate) fn resolve_ramps_of(site: &BuildingSiteClient, roadbed: &RoadbedSystem) -> Vec<SiteRamp> {
    resolve_ramps(site, roadbed, &mut RampScratch::default())
}

impl BuildingAllocator {
    /// Resolves the ramps of the sites at `indices` (`TERRAIN-78`) in parallel and installs each
    /// that changed, recording the change for the graded terrain and the lot rows as old and new
    /// sides ([`Self::record_site_ramp_change`]). Returns how many changed. `O(sites x
    /// resolve)` over the pool, then `O(changed x cells each meets)`.
    pub(crate) fn resolve_site_ramps(
        &mut self,
        indices: &mut Vec<usize>,
        roadbed: &RoadbedSystem,
    ) -> usize {
        indices.retain(|&idx| idx < self.building_sites.len());
        indices.sort_unstable();
        indices.dedup();
        if indices.is_empty() || self.building_sites.len() != self.buildings.len() {
            return 0;
        }
        let sites = &self.building_sites;
        let fresh: Vec<(usize, SiteRamps)> = crate::thread_pools::install(|| {
            indices
                .par_iter()
                .map_init(RampScratch::default, |scratch, &idx| {
                    (idx, resolve_ramps(&sites[idx], roadbed, scratch).into())
                })
                .filter(|(idx, ramps)| *ramps != sites[*idx].ramps)
                .collect()
        });
        let changed = fresh.len();
        for (idx, ramps) in fresh {
            let old = self.site_change(idx);
            self.set_site_ramps(idx, ramps);
            let new = self.site_change(idx);
            self.record_site_ramp_change(old);
            self.record_site_ramp_change(new);
        }
        changed
    }

    /// Resolves the ramps of the sites whose changes were recorded since the last call
    /// ([`Self::record_building_site_change`]), installing and recording those that changed.
    /// After a road change met while the site clients were being rebuilt, every site.
    pub(crate) fn resolve_pending_site_ramps(&mut self, roadbed: &RoadbedSystem) -> usize {
        if self.building_sites.len() != self.buildings.len() {
            return 0;
        }
        if std::mem::take(&mut self.ramps_all_pending) {
            self.ramp_pending.clear();
            let mut indices = (0..self.building_sites.len()).collect();
            return self.resolve_site_ramps(&mut indices, roadbed);
        }
        let mut handles = std::mem::take(&mut self.ramp_pending);
        let mut indices: Vec<usize> = handles
            .iter()
            .filter_map(|&handle| self.building_handles.resolve(handle))
            .collect();
        handles.clear();
        self.ramp_pending = handles;
        self.resolve_site_ramps(&mut indices, roadbed)
    }

    /// Resolves the ramps of every site whose footprint bounds lie within
    /// [`RAMP_SEARCH_REACH_M`] of one of `rects` (a road change's pieces), through the 64 m site
    /// cells. `O(sites met x resolve)`, flat in city size. While the site clients are being
    /// rebuilt every site resolves at the next publication instead.
    pub(crate) fn resolve_site_ramps_near(
        &mut self,
        rects: impl Iterator<Item = [f64; 4]>,
        roadbed: &RoadbedSystem,
    ) -> usize {
        if self.building_sites.len() != self.buildings.len() {
            self.ramps_all_pending |= !self.buildings.is_empty();
            return 0;
        }
        let mut indices = Vec::new();
        for rect in rects {
            let grown = [
                rect[0] - RAMP_SEARCH_REACH_M,
                rect[1] - RAMP_SEARCH_REACH_M,
                rect[2] + RAMP_SEARCH_REACH_M,
                rect[3] + RAMP_SEARCH_REACH_M,
            ];
            let query = grown.map(|v| v as f32);
            self.site_cells.visit(query, |idx| indices.push(idx));
        }
        self.resolve_site_ramps(&mut indices, roadbed)
    }

    /// Resolves every site's ramps in parallel and installs them without recording changes:
    /// after a load, whose graded reset rebuilds every tile and the query index from the live
    /// sites. `O(sites x resolve / workers + sites x cells)`.
    pub(crate) fn resolve_all_site_ramps(&mut self, roadbed: &RoadbedSystem) {
        if self.building_sites.len() != self.buildings.len() {
            return;
        }
        let mut sites = std::mem::take(&mut self.building_sites);
        crate::thread_pools::install(|| {
            sites
                .par_iter_mut()
                .for_each_init(RampScratch::default, |scratch, site| {
                    site.ramps = resolve_ramps(site, roadbed, scratch).into();
                })
        });
        self.building_sites = sites;
        self.ramp_pending.clear();
        self.ramps_all_pending = false;
        self.site_cells.rebuild(&self.building_sites);
        self.recompute_max_site_radius_m();
    }

    // Installs `ramps` on the site at `idx`, keeping the site cells and the radius maximum.
    fn set_site_ramps(&mut self, idx: usize, ramps: SiteRamps) {
        let previous = super::geometry::site_radius_m(&self.building_sites[idx]);
        self.site_cells.remove(idx, &self.building_sites[idx]);
        self.building_sites[idx].ramps = ramps;
        self.site_cells.insert(idx, &self.building_sites[idx]);
        let radius = super::geometry::site_radius_m(&self.building_sites[idx]);
        self.update_site_radius(Some(previous), Some(radius));
    }

    /// How the live site index (the 64 m site cells, the radius maximum and its owner count)
    /// differs from a fresh rebuild from the site clients, or `None` when it is equal
    /// (`TERRAIN-78` round R1c, the test build's check beside [`Self::stale_site_ramps`]): a
    /// mutator that indexes a client other than as it holds it leaves duplicate or stale cell
    /// entries and a wrong owner count. `O(sites x cells each meets)`.
    #[cfg(test)]
    pub(crate) fn site_index_drift(&self) -> Option<String> {
        let mut fresh = super::cells::SiteCells::default();
        fresh.rebuild(&self.building_sites);
        let (live, fresh) = (self.site_cells.entries(), fresh.entries());
        let radius = self
            .building_sites
            .iter()
            .map(super::geometry::site_radius_m)
            .fold((0.0_f32, 0_usize), |(max, count), radius| {
                if radius > max {
                    (radius, 1)
                } else if radius == max {
                    (max, count + 1)
                } else {
                    (max, count)
                }
            });
        let live_radius = (self.max_site_radius_m, self.max_site_radius_count);
        (live != fresh || live_radius != radius).then(|| {
            let stale = live.iter().filter(|e| fresh.binary_search(e).is_err()).count();
            let missing = fresh.iter().filter(|e| live.binary_search(e).is_err()).count();
            format!(
                "cell entries live {} fresh {} (stale {stale}, missing {missing}); radius \
                 maximum and owners live {live_radius:?} fresh {radius:?}",
                live.len(),
                fresh.len()
            )
        })
    }

    /// The sites whose ramps differ from a fresh resolve against `roadbed`, by index: empty
    /// whenever every edit has been published (`TERRAIN-78`, the test build's check after each
    /// edit entry point). `O(sites x resolve / workers)`.
    #[cfg(test)]
    pub(crate) fn stale_site_ramps(&self, roadbed: &RoadbedSystem) -> Vec<usize> {
        if self.building_sites.len() != self.buildings.len() {
            return Vec::new();
        }
        crate::thread_pools::install(|| {
            (0..self.building_sites.len())
                .into_par_iter()
                .map_init(RampScratch::default, |scratch, idx| {
                    let site = &self.building_sites[idx];
                    (SiteRamps::from(resolve_ramps(site, roadbed, scratch)) != site.ramps)
                        .then_some(idx)
                })
                .flatten()
                .collect()
        })
    }
}
