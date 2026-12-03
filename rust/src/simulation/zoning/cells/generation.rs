// SPDX-License-Identifier: GPL-3.0-or-later

//! Bounded road-side candidate generation and direct, non-cascading conflict ownership.

mod continuity;
mod curves;
mod support;

use super::frontage_line::FrontageLine;
use super::geometry::interiors_overlap;
use super::sources::{CellCurveSource, CurveSourceKey};
use super::{
    CELL_DEPTH, CellBounds, CellFrontage, CellKey, CellMap, CellMaps, CellRoadFrontage, CellStore,
    GridFrame, LiveMaps,
};
use crate::simulation::core::config::WorldConfig;
use crate::simulation::network::graph::{Edge, RegionGraph};
use crate::simulation::network::types::{EdgeClass, TransitType};
use glam::DVec2;
use godot::prelude::Vector3;
use rayon::prelude::*;
use std::sync::Arc;

// Four frontage cells per rigid curved group. Extra polyline height samples do not change
// its XZ stations. The last group uses the remaining horizontal arc length.
const GROUP_COLUMNS: f64 = super::CELL_GROUP_COLUMNS as f64;
// Existing parcel/road-query contract bounds the maximum corridor half-width by 128 m.
const ROAD_QUERY_PAD_M: f64 = 128.0;

/// Work counters for local generation acceptance; setup and publication remain distinguishable.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CellGeneration {
    /// Roads returned by the spatial query, independent of distant city population.
    pub(crate) roads: usize,
    /// Unique geometrically legal candidates before competing-frame suppression.
    pub(crate) candidates: usize,
    /// Exact cell/cell conflict comparisons, including direct suppressed-candidate dependencies.
    pub(crate) comparisons: usize,
    /// Accepted candidates in the requested publication area.
    pub(crate) accepted: usize,
}

#[derive(Clone)]
struct Candidate {
    pinned: bool,
    frame: GridFrame,
    x: i32,
    y: i32,
    row: u8,
    frontage: CellRoadFrontage,
    source: Option<Arc<CellCurveSource>>,
}

impl Candidate {
    fn priority(&self) -> (bool, u8, GridFrame, i32, i32) {
        // Prefer frontage depth before the frame tie-breaker so one lattice cannot
        // suppress the other road's front rows throughout an overlap.
        (!self.pinned, self.row, self.frame, self.x, self.y)
    }

    fn corners(&self) -> [DVec2; 4] {
        self.frame.corners(self.x, self.y)
    }
}

impl<M: CellMaps> CellStore<M> {
    /// Recomputes cells intersecting a bounded edit/view envelope. The caller supplies exact
    /// compiled-road, manual-parcel, building-site and field exclusion without transferring
    /// ownership to this module. That predicate must be read-only and safe to query in parallel.
    pub(crate) fn generate_in_bounds(
        &mut self,
        graph: &RegionGraph,
        config: &WorldConfig,
        bounds: CellBounds,
        blocked: impl Fn(&[DVec2; 4]) -> bool + Sync,
    ) -> CellGeneration {
        self.generate(graph, config, bounds, &blocked, false)
            .expect("generation that may register frames publishes")
    }

    /// Generates as [`Self::generate_in_bounds`] does only if every accepted cell lies on a grid
    /// frame the store has already registered; otherwise leaves the store unchanged and returns
    /// `None`. Frame ids follow registration order, so loading warms its cells this way
    /// (`SIM-02-K`): it must not register a frame the saved game would register later.
    pub(crate) fn generate_on_known_frames(
        &mut self,
        graph: &RegionGraph,
        config: &WorldConfig,
        bounds: CellBounds,
        blocked: impl Fn(&[DVec2; 4]) -> bool + Sync,
    ) -> Option<CellGeneration> {
        self.generate(graph, config, bounds, &blocked, true)
    }

    // The one compiled copy of the pipeline behind both entry points (`CODE-28`): `blocked` is a
    // trait object, so a caller's closure costs one indirect call per candidate footprint
    // instead of its own instance of the whole parallel pipeline.
    fn generate(
        &mut self,
        graph: &RegionGraph,
        config: &WorldConfig,
        bounds: CellBounds,
        blocked: &(dyn Fn(&[DVec2; 4]) -> bool + Sync),
        known_frames_only: bool,
    ) -> Option<CellGeneration> {
        if !bounds.is_valid() {
            return Some(CellGeneration::default());
        }
        // Godot's main thread previews and paints cells outside any pool (CODE-17).
        crate::thread_pools::install(|| {
            self.generate_in_pool(graph, config, bounds, blocked, known_frames_only)
        })
    }

    fn generate_in_pool(
        &mut self,
        graph: &RegionGraph,
        config: &WorldConfig,
        bounds: CellBounds,
        blocked: &(dyn Fn(&[DVec2; 4]) -> bool + Sync),
        known_frames_only: bool,
    ) -> Option<CellGeneration> {
        let mut phase = crate::debug::Channel::EconomyPhases
            .enabled()
            .then(std::time::Instant::now);
        let mut times = [0.0; 6];
        let mut lap = |slot: usize| {
            if let Some(start) = phase {
                times[slot] = start.elapsed().as_secs_f64() * 1000.0;
                phase = Some(std::time::Instant::now());
            }
        };
        let cell_m = f64::from(config.zone_cell_m);
        // A rear cell needs up to five preceding rows, each with its own direct conflict
        // ring. This fixed halo is independent of viewport residency and city size.
        let support_bounds = bounds.expanded((CELL_DEPTH - 1) as f64 * cell_m);
        let candidates_bounds = support_bounds.expanded(2.0 * cell_m);
        let query = candidates_bounds
            .expanded((CELL_DEPTH as f64 + GROUP_COLUMNS + 1.0) * cell_m + ROAD_QUERY_PAD_M);
        let mut roads = graph.get_edges_near_aabb(
            Vector3::new(query.min.x as f32, 0.0, query.min.y as f32),
            Vector3::new(query.max.x as f32, 0.0, query.max.y as f32),
        );
        roads.sort_unstable();
        // This existing neighborhood query contains the corridor candidates for interior
        // cells. Its exact maximum width narrows their per-cell R-tree queries; cells whose
        // full original query escapes this envelope retain the original 128 m bound.
        let corridor_pad = roads
            .par_iter()
            .map(|&id| {
                let edge = graph.edge(id);
                if edge.deleted || edge.class != EdgeClass::Standard {
                    0.0
                } else {
                    // A pocket edge's corridor runs on its carriageway's axis (D17), up to its
                    // kerb shift off the indexed centreline.
                    f64::from(edge.width) * 0.5
                        + f64::from(edge.sidewalk_widths.widest_m())
                        + f64::from(edge.kerb_shift_m().abs())
                }
            })
            .reduce(|| 0.0, f64::max)
            .min(ROAD_QUERY_PAD_M);
        let corridor_neighborhood = CellBounds {
            min: DVec2::new(f64::from(query.min.x as f32), f64::from(query.min.y as f32)),
            max: DVec2::new(f64::from(query.max.x as f32), f64::from(query.max.y as f32)),
        };
        let pinned = continuity::pinned_candidates(self, graph, config, &roads, candidates_bounds);
        let curved = curves::pinned_candidates(self, graph, &roads, candidates_bounds);
        let mut candidates: Vec<_> = roads
            .par_iter()
            .flat_map_iter(|&edge_id| {
                edge_candidates(
                    graph,
                    edge_id,
                    cell_m,
                    candidates_bounds,
                    self.road_alignment(graph, edge_id),
                )
            })
            .chain(pinned.into_par_iter())
            .chain(curved.into_par_iter())
            .collect();
        lap(0);
        // Current roads and pinned history can describe the same square with different
        // frontage/priority metadata. Quote its immutable footprint once, retaining every
        // candidate and its original publication ordering below. This local sorted key list
        // costs O(C log C) time/O(C) scratch, within generation's existing sorting bound.
        // Each candidate's index rides along, so its footprint is found without a search.
        let mut keyed: Vec<_> = candidates
            .par_iter()
            .enumerate()
            .map(|(index, candidate)| (candidate.frame, candidate.x, candidate.y, index))
            .collect();
        keyed.par_sort_unstable();
        let mut footprints = Vec::with_capacity(keyed.len());
        let mut footprint_of = vec![0; keyed.len()];
        for &(frame, x, y, index) in &keyed {
            if footprints.last() != Some(&(frame, x, y)) {
                footprints.push((frame, x, y));
            }
            footprint_of[index] = footprints.len() - 1;
        }
        let legal: Vec<_> = footprints
            .par_iter()
            .map(|&(frame, x, y)| {
                let corners = frame.corners(x, y);
                corners.iter().all(|point| {
                    point.x.abs() <= f64::from(config.width_m) * 0.5
                        && point.y.abs() <= f64::from(config.height_m) * 0.5
                }) && !overlaps_road_corridors_bounded(
                    graph,
                    &corners,
                    Some((corridor_neighborhood, corridor_pad)),
                ) && !blocked(&corners)
            })
            .collect();
        let mut index = 0;
        candidates.retain(|_| {
            index += 1;
            legal[footprint_of[index - 1]]
        });
        lap(1);

        // Reuse the cell block spatial structure as a temporary candidate index. It is local
        // to this operation and does not clone or scan the city's persistent frame registry.
        // It keeps plain maps whatever the store's kind.
        let mut raw = CellStore::<LiveMaps>::default();
        let mut priorities =
            CellMap::with_capacity_and_hasher(candidates.len(), Default::default());
        let mut frontages: CellMap<CellKey, Vec<CellRoadFrontage>> = CellMap::default();
        let mut sources = CellMap::default();
        // Current road candidates establish ownership first. A retained copy of the same
        // square must not promote its whole strip just because a cell was painted. Only
        // historical geometry absent from the current roads needs retained priority.
        // The order of `(pinned, priority())` field by field, without building both keys per
        // comparison: the same outcomes give the same unstable-sort permutation.
        candidates.sort_unstable_by(|a, b| {
            a.pinned
                .cmp(&b.pinned)
                .then_with(|| a.row.cmp(&b.row))
                .then_with(|| a.frame.cmp(&b.frame))
                .then_with(|| a.x.cmp(&b.x))
                .then_with(|| a.y.cmp(&b.y))
        });
        // Sorted candidates come in runs of one frame: its id is reused instead of hashed again.
        let mut last_frame = None;
        for candidate in candidates {
            let grid = match last_frame {
                Some((frame, grid)) if frame == candidate.frame => grid,
                _ => {
                    let grid = raw.register_frame(candidate.frame);
                    last_frame = Some((candidate.frame, grid));
                    grid
                }
            };
            let key = CellKey {
                grid,
                x: candidate.x,
                y: candidate.y,
            };
            raw.insert_unstamped(key);
            // Per cell: its priority, its survival, each boundary's rows and the boundaries the
            // current roads front.
            let entry = priorities
                .entry(key)
                .or_insert((candidate.priority(), false, [0_u8; 4], 0_u8));
            entry.2[candidate.frontage.boundary as usize] |= 1 << candidate.row;
            if candidate.row == 0 {
                // A retained frame's link (continuity pinning) depends on the paint and claims
                // around it at the time, so it may only add to a boundary a current road fronts
                // (a split road's other half) or front a cell no current road fronts; on another
                // boundary of a fronted cell, the corner cell of two lattices out of phase
                // (`ZONE-16`), it would make a cell generated before that paint differ from one
                // generated after it. Candidates come current roads first (`pinned` sorts false
                // first).
                let boundary = 1 << candidate.frontage.boundary as u8;
                if !candidate.pinned {
                    entry.3 |= boundary;
                }
                if !candidate.pinned || entry.3 == 0 || entry.3 & boundary != 0 {
                    frontages.entry(key).or_default().push(candidate.frontage);
                }
            }
            if let Some(source) = candidate.source {
                sources.entry(source.key).or_insert(source);
            }
        }
        let mut requested = Vec::new();
        raw.visit_in_bounds(support_bounds, |key| requested.push(key));
        requested.sort_unstable();
        // Distinct addresses on one canonical lattice cannot overlap. The temporary
        // registry contains only this request's candidates, not historical city frames.
        let competing_frames = raw.saved_frames().nth(1).is_some();
        lap(2);
        let mut accepted: Vec<_> = requested
            .par_iter()
            .map(|&key| {
                let frame = raw.frame(key.grid).expect("indexed candidate frame");
                let corners = frame.corners(key.x, key.y);
                let candidate_bounds = CellBounds::from_points(corners);
                let mut valid = true;
                let mut comparisons = 0;
                // Painted land is pinned. Distinct addresses on the same canonical lattice
                // have disjoint interiors, just as in the raw-candidate check below. Only
                // another frame can displace a painted or retained square; a held cell
                // ([`CellStore::hold`]) displaces as an unpainted one. An unpainted cell a
                // pending generation will decide again, these bounds' own or another dirty
                // envelope's, stands for nothing yet, as land a load has not generated yet
                // (`ZONE-29`): read, it would hand its stale lattice on to this generation.
                let check_existing = |existing: CellKey, existing_corners: [DVec2; 4]| {
                    if valid
                        && (self.claims_land(existing) || {
                            let existing_bounds = CellBounds::from_points(existing_corners);
                            !existing_bounds.intersects(bounds)
                                && !self.generation_pending(existing_bounds)
                        })
                    {
                        comparisons += 1;
                        valid = !interiors_overlap(&corners, &existing_corners);
                    }
                };
                // An untouched empty cell lies outside publication bounds, so it cannot
                // overlap a candidate wholly inside them. Reuse the reservation mask.
                let reserved_only = candidate_bounds.min.cmpge(bounds.min).all()
                    && candidate_bounds.max.cmple(bounds.max).all();
                self.visit_other_frame_footprints_in_bounds(
                    candidate_bounds,
                    frame,
                    reserved_only,
                    check_existing,
                );
                if competing_frames && valid {
                    let priority = priorities[&key].0;
                    raw.visit_other_frame_footprints_in_bounds(
                        candidate_bounds,
                        frame,
                        false,
                        |other, other_corners| {
                            if valid && priorities[&other].0 < priority {
                                comparisons += 1;
                                valid = !interiors_overlap(&corners, &other_corners);
                            }
                        },
                    );
                }
                (key, valid, comparisons)
            })
            .collect();
        lap(3);

        // Reuse the priority table for immutable survivor membership. Support only removes
        // cells; it never lets previously defeated candidates reclaim the resulting gaps.
        for &(key, valid, _) in &accepted {
            priorities.get_mut(&key).unwrap().1 = valid;
        }
        for links in frontages.values_mut() {
            links.sort_unstable_by_key(|link| (link.boundary, link.start, link.end));
        }
        accepted.par_iter_mut().for_each(|(key, valid, _)| {
            let frame = raw.frame(key.grid).unwrap();
            *valid = *valid
                && CellBounds::from_points(frame.corners(key.x, key.y)).intersects(bounds)
                // Claimed footprints need current supplier metadata even during no-build
                // grace. Their lifecycle, not empty-grid support, owns their removal.
                && (self.has_claim_at(frame, key.x, key.y)
                    || support::has_road_column(
                        *key,
                        priorities[key].2,
                        |cell| priorities.get(&cell).is_some_and(|entry| entry.1),
                        &frontages,
                        graph,
                    ));
        });
        lap(4);
        // Everything above only read the store; publication below registers new frames.
        if known_frames_only
            && accepted.iter().any(|&(key, valid, _)| {
                valid && !self.has_frame(raw.frame(key.grid).expect("indexed candidate frame"))
            })
        {
            return None;
        }

        let mut old = Vec::new();
        self.visit_in_bounds(bounds, |key| old.push(key));
        // Keep unchanged cells in place, avoiding revision churn and invalidating only actual
        // geometry differences. Conversion allocates ids for new frames in stable order.
        let mut output = Vec::with_capacity(accepted.len());
        let mut output_frontages = CellMap::default();
        let mut comparisons = 0;
        for (key, valid, count) in accepted {
            comparisons += count;
            if valid {
                let frame = raw.frame(key.grid).expect("indexed candidate frame");
                let published = CellKey {
                    grid: self.register_frame(frame),
                    x: key.x,
                    y: key.y,
                };
                if let Some(links) = frontages.remove(&key) {
                    output_frontages.insert(published, links);
                }
                output.push(published);
            }
        }
        output.sort_unstable();
        for key in old {
            if output.binary_search(&key).is_err() {
                // Pinned paint may survive without current road support. It cannot create
                // new lots using a deleted or geometrically incompatible former frontage.
                self.set_frontages(key, Vec::new());
                self.remove_unreserved(key);
            }
        }
        for &key in &output {
            self.insert(key);
            self.set_frontages(key, output_frontages.remove(&key).unwrap_or_default());
        }
        self.prune_curve_sources(bounds);
        let mut sources: Vec<_> = sources.into_values().collect();
        sources.sort_unstable_by_key(|source| source.key);
        for source in sources {
            self.publish_curve_source(source);
        }
        lap(5);
        crate::debug_log!(
            "economy_phases",
            "cell_generation_detail roads={} footprints={} candidates={} comparisons={} accepted={} prepare_ms={:.3} clearance_ms={:.3} indexing_ms={:.3} conflicts_ms={:.3} support_ms={:.3} publish_ms={:.3}",
            roads.len(),
            footprints.len(),
            priorities.len(),
            comparisons,
            output.len(),
            times[0],
            times[1],
            times[2],
            times[3],
            times[4],
            times[5]
        );
        Some(CellGeneration {
            roads: roads.len(),
            candidates: priorities.len(),
            comparisons,
            accepted: output.len(),
        })
    }
}

fn edge_candidates(
    graph: &RegionGraph,
    edge_id: usize,
    cell_m: f64,
    bounds: CellBounds,
    alignment: Option<[GridFrame; 2]>,
) -> Vec<Candidate> {
    let edge = graph.edge(edge_id);
    if !edge.zones_any_side()
        || edge.primary_type != TransitType::Road
        || !graph.fronts_ground(edge_id)
        || edge.physical_geometry.len() < 2
    {
        return Vec::new();
    }
    // A turn pocket edge's carriageway is centred off its centreline (`ROAD-95`, D17): its
    // cells front the carriageway's own axis, so both sides take the exact half-width. Every
    // other road reads its centreline as before.
    let shifted;
    let source = if edge.kerb_shift_m() != 0.0 {
        shifted = edge.carriageway_axis(&edge.physical_geometry);
        &shifted
    } else {
        &edge.physical_geometry
    };
    let points: Vec<_> = source
        .iter()
        .map(|point| DVec2::new(f64::from(point.x), f64::from(point.z)))
        .collect();
    let mut stations = Vec::with_capacity(points.len());
    stations.push(0.0);
    for segment in points.windows(2) {
        stations.push(stations[stations.len() - 1] + segment[0].distance(segment[1]));
    }
    let length = stations[stations.len() - 1];
    let source_bounds = CellBounds::from_points(points.iter().copied());
    let station_precision = super::geometry::road_contact_precision(source_bounds);
    let straight_precision = super::geometry::road_source_precision(source_bounds).max(1e-4);
    let road_direction = (points[points.len() - 1] - points[0]).normalize_or_zero();
    let straight = road_direction.length_squared() > 0.0
        && points
            .iter()
            .all(|point| (point - points[0]).perp_dot(road_direction).abs() <= straight_precision);
    let half_width = f64::from(edge.width) * 0.5 + f64::from(edge.sidewalk_widths.widest_m());
    // A road without prepared frames takes its phase from its frontage line's junctions: its
    // base road's, for a pocket piece (`ROAD-95` round R5d1).
    let line = (straight && alignment.is_none())
        .then(|| FrontageLine::of(graph, edge_id))
        .flatten();
    let group_length = GROUP_COLUMNS * cell_m;
    let mut candidates = Vec::new();
    let mut station = 0.0;
    while station + cell_m <= length + station_precision || (straight && station < length) {
        let end_station = (station + group_length).min(length);
        let start = sample(&points, &stations, station);
        let end = sample(&points, &stations, end_station);
        let chord = end - start;
        if chord.length_squared() < 1e-12 {
            station = end_station;
            continue;
        }
        if !CellBounds::from_points([start, end])
            .expanded(CELL_DEPTH as f64 * cell_m + half_width + group_length)
            .intersects(bounds)
        {
            station = end_station;
            continue;
        }
        let direction = if straight {
            road_direction
        } else {
            chord.normalize()
        };
        let Some(basis) = alignment
            .filter(|_| straight)
            .map(|frames| frames[0])
            .or_else(|| GridFrame::new(DVec2::ZERO, direction, cell_m))
        else {
            break;
        };
        let (u, v) = basis.axes();
        let tangent = if direction.dot(u).abs() > direction.dot(v).abs() {
            u * direction.dot(u).signum()
        } else {
            v * direction.dot(v).signum()
        };
        let mut guide = vec![start];
        let first = stations.partition_point(|&s| s <= station);
        let last = stations.partition_point(|&s| s < end_station);
        guide.extend_from_slice(&points[first..last]);
        guide.push(end);
        guide.dedup();
        for side in [-1.0, 1.0] {
            // A side without a sidewalk makes no cells (`ROAD-109`).
            if !edge.zones_side(side as i8) {
                continue;
            }
            let mut group = Vec::with_capacity(super::CELL_GROUP_COLUMNS * CELL_DEPTH);
            let normal = DVec2::new(tangent.y, -tangent.x) * side;
            let half_width = f64::from(edge.width) * 0.5
                + f64::from(edge.sidewalk_widths.on_building_side(side as i8));
            let mut support = normal.dot(start).max(normal.dot(end)) + half_width;
            for &point in &guide {
                support = support.max(normal.dot(point) + half_width);
            }
            let mut origin = start + normal * (support - normal.dot(start));
            // A straight side inherits its endpoint junction's perpendicular curb phase.
            // The same corner construction on the neighboring road gives the same lattice.
            if straight {
                // All groups on a straight edge share the endpoint's exact frontage phase.
                // Recomputing it from each sampled chord accumulates independent rounding.
                origin = points[0] + normal * half_width;
                if let Some(line) = &line {
                    if let Some((anchor, _)) =
                        junction_anchor(graph, line, tangent, normal, half_width)
                    {
                        origin += tangent * tangent.dot(anchor - origin);
                    } else {
                        origin += tangent * tangent.dot(line.first - origin);
                    }
                }
            }
            let Some(frame) = alignment
                .filter(|_| straight)
                .map(|frames| frames[usize::from(side > 0.0)])
                .or_else(|| GridFrame::new(origin, tangent, cell_m))
            else {
                continue;
            };
            let local_start = frame.local(start);
            let along_axis = if tangent.dot(u).abs() > 0.5 { 0 } else { 1 };
            let along_sign = if tangent.dot(if along_axis == 0 { u } else { v }) > 0.0 {
                1
            } else {
                -1
            };
            let depth_axis = 1 - along_axis;
            let depth_sign = if normal.dot(if depth_axis == 0 { u } else { v }) > 0.0 {
                1
            } else {
                -1
            };
            let first_boundary = f64::from(along_sign) * local_start[along_axis];
            let mut boundary = if straight && station == 0.0 {
                (first_boundary + 1e-7).floor() as i32
            } else {
                (first_boundary - 1e-7).ceil() as i32
            };
            // Open curved groups are validated from the rounded lattice origin. Measuring
            // column fronts from `start` instead lets its sub-micrometre phase offset admit a
            // sliver column past the chord, so count them exactly as validation does.
            let open_curve = (!straight && end_station != length).then(|| {
                (
                    frame.local(origin).round()[along_axis],
                    CellCurveSource::open_columns(tangent.dot(end - start), cell_m),
                )
            });
            for _ in 0..=GROUP_COLUMNS as usize {
                let mut local = frame.local(origin).round();
                local[along_axis] = f64::from(along_sign * boundary);
                let front = frame.world(local.x, local.y);
                let along = tangent.dot(front - start);
                let past_end = match open_curve {
                    Some((first, columns)) => {
                        (local[along_axis] - first).abs() >= f64::from(columns)
                    }
                    None => along >= tangent.dot(end - start) - 1e-7,
                };
                if past_end {
                    break;
                }
                if along < -1e-6 && !(straight && station == 0.0) {
                    boundary += 1;
                    continue;
                }
                let partial_start = station == 0.0 && along < -station_precision;
                // A rounded road length can leave a tiny final group. The preceding
                // group must still prove coverage before offering its last full column.
                let partial_end = if straight {
                    station + along + cell_m > length + station_precision
                } else {
                    end_station == length
                        && along + cell_m > tangent.dot(end - start) + station_precision
                };
                let mut coverage = [0.0, 1.0];
                if partial_start || partial_end {
                    let a = start + tangent * along;
                    if !straight
                        || !continuity::column_is_covered(
                            graph, edge, a, tangent, normal, half_width, cell_m,
                        )
                    {
                        boundary += 1;
                        continue;
                    }
                    // Project the actual shared endpoints into the canonical frame. Arc
                    // length subtraction rounds independently on each split child and can
                    // leave a fractional hole in otherwise continuous frontage. They are the
                    // centreline's: a pocket edge's shifted axis (f32) ends a few micrometres
                    // along from the transition its base road shares (`ROAD-95` round R5d1).
                    let end_point =
                        |point: Vector3| DVec2::new(f64::from(point.x), f64::from(point.z));
                    let centreline = &edge.physical_geometry;
                    let first = frame.local(end_point(centreline[0]))[along_axis];
                    let last = frame.local(end_point(centreline[centreline.len() - 1]))[along_axis];
                    let cell_start = local[along_axis] - f64::from(along_sign < 0);
                    let endpoint_precision =
                        super::geometry::road_source_precision(source_bounds) / cell_m;
                    coverage = [first.min(last) - cell_start, first.max(last) - cell_start].map(
                        |fraction| {
                            // The coverage proof already allows source-coordinate uncertainty.
                            // Apply that same bound at the cell endpoints when storing its span.
                            if fraction <= endpoint_precision {
                                0.0
                            } else if fraction >= 1.0 - endpoint_precision {
                                1.0
                            } else {
                                fraction
                            }
                        },
                    );
                }
                for row in 0..CELL_DEPTH {
                    let mut cell = local;
                    if along_sign < 0 {
                        cell[along_axis] -= 1.0;
                    }
                    cell[depth_axis] += f64::from(depth_sign) * row as f64;
                    if depth_sign < 0 {
                        cell[depth_axis] -= 1.0;
                    }
                    let candidate = Candidate {
                        source: None,
                        pinned: false,
                        frame,
                        x: cell.x as i32,
                        y: cell.y as i32,
                        row: row as u8,
                        frontage: CellRoadFrontage {
                            start: (coverage[0] * f64::from(super::CELL_FRONTAGE_UNITS)).round()
                                as u32,
                            end: (coverage[1] * f64::from(super::CELL_FRONTAGE_UNITS)).round()
                                as u32,
                            edge: edge_id,
                            side: side as i8,
                            boundary: match (depth_axis, depth_sign) {
                                (0, 1) => CellFrontage::MinX,
                                (0, _) => CellFrontage::MaxX,
                                (_, 1) => CellFrontage::MinY,
                                _ => CellFrontage::MaxY,
                            },
                        },
                    };
                    group.push(candidate);
                }
                boundary += 1;
            }
            if !straight && !group.is_empty() {
                let source = Arc::new(CellCurveSource {
                    key: CurveSourceKey {
                        frame,
                        min: [
                            group.iter().map(|c| c.x).min().unwrap(),
                            group.iter().map(|c| c.y).min().unwrap(),
                        ],
                        max: [
                            group.iter().map(|c| c.x + 1).max().unwrap(),
                            group.iter().map(|c| c.y + 1).max().unwrap(),
                        ],
                        frontage: group[0].frontage.boundary,
                    },
                    points: guide.iter().map(|p| p.to_array()).collect(),
                    half_width,
                    side: side as i8,
                    terminal: end_station == length,
                });
                debug_assert!(
                    source.is_valid(),
                    "invalid generated curve source: {source:?}"
                );
                for candidate in &mut group {
                    candidate.source = Some(Arc::clone(&source));
                }
            }
            candidates.extend(group.into_iter().filter(|candidate| {
                CellBounds::from_points(candidate.corners()).intersects(bounds)
            }));
        }
        station = end_station;
    }
    candidates
}

fn sample(points: &[DVec2], stations: &[f64], station: f64) -> DVec2 {
    let index = stations
        .partition_point(|&s| s <= station)
        .saturating_sub(1)
        .min(points.len() - 2);
    let length = stations[index + 1] - stations[index];
    if length <= 0.0 {
        return points[index];
    }
    points[index].lerp(
        points[index + 1],
        ((station - stations[index]) / length).clamp(0.0, 1.0),
    )
}

// The first perpendicular road at the ends of `line`, start first: the curb phase it gives a
// side of `line` (the neighbour's curb across it) and whether it leaves on that side. The
// neighbour's curb is its base road's, and a pocketed base road is ordered among a node's arms
// by its lowest piece id, so a pocket edit moves no anchor (`ROAD-95` round R5d1).
fn junction_anchor(
    graph: &RegionGraph,
    line: &FrontageLine,
    tangent: DVec2,
    normal: DVec2,
    half_width: f64,
) -> Option<(DVec2, bool)> {
    for (node_id, inward) in [(line.ends[0], tangent), (line.ends[1], -tangent)] {
        let mut neighbors: Vec<_> = graph
            .node_adjacency(graph.get_valid_node(node_id))
            .iter()
            .copied()
            .filter(|&id| !line.contains(id))
            .map(|id| {
                (
                    FrontageLine::of(graph, id).map_or(id, |line| line.key()),
                    id,
                )
            })
            .collect();
        neighbors.sort_unstable();
        for (_, id) in neighbors {
            let neighbor = graph.edge(id);
            if neighbor.deleted
                || neighbor.physical_geometry.len() < 2
                || neighbor.primary_type != TransitType::Road
            {
                continue;
            }
            let other_node =
                if graph.get_valid_node(neighbor.start_node) == graph.get_valid_node(node_id) {
                    neighbor.end_node
                } else {
                    neighbor.start_node
                };
            let node = graph.node(graph.get_valid_node(node_id)).pos;
            let other = graph.node(graph.get_valid_node(other_node)).pos;
            let node = DVec2::new(f64::from(node.x), f64::from(node.z));
            let other = DVec2::new(f64::from(other.x), f64::from(other.z));
            let direction = other - node;
            let precision =
                super::geometry::road_source_precision(CellBounds::from_points([node, other]))
                    .max(1e-6 * direction.length());
            if direction.length_squared() == 0.0 || direction.dot(tangent).abs() > precision {
                continue;
            }
            let neighbor_width = f64::from(neighbor.base_width_m()) * 0.5
                + f64::from(
                    neighbor
                        .sidewalk_widths
                        .on_building_side(super::frontage_line::side_towards(neighbor, inward)),
                );
            return Some((
                node + normal * half_width + inward * neighbor_width,
                direction.dot(normal) > 0.0,
            ));
        }
    }
    None
}

/// Computes a straight curb's junction phase in an already selected common basis, on the
/// road's frontage line: a pocket piece's is its base road's (`ROAD-95` round R5d1), whose
/// frame its curbs read moved by their kerbs' moves. The boolean identifies a corner on this
/// curb's side, rather than across the road.
pub(super) fn straight_frame(
    graph: &RegionGraph,
    line: &FrontageLine,
    basis: GridFrame,
    side: f64,
) -> (GridFrame, bool) {
    let start = line.first;
    let direction = line.last - start;
    let (u, v) = basis.axes();
    let tangent = if direction.dot(u).abs() > direction.dot(v).abs() {
        u * direction.dot(u).signum()
    } else {
        v * direction.dot(v).signum()
    };
    let normal = DVec2::new(tangent.y, -tangent.x) * side;
    let half_width = line.half_width_m(side as i8);
    let mut origin = start + normal * half_width;
    let anchor = junction_anchor(graph, line, tangent, normal, half_width);
    if let Some((anchor, _)) = anchor {
        origin += tangent * tangent.dot(anchor - origin);
    }
    (
        basis.at_origin(origin),
        anchor.is_some_and(|(_, same_side)| same_side),
    )
}

/// Tests canonical rectangles against every local standard road, including the supplying edge.
pub(crate) fn overlaps_road_corridors(graph: &RegionGraph, corners: &[DVec2; 4]) -> bool {
    overlaps_road_corridors_bounded(graph, corners, None)
}

#[cfg(test)]
#[test]
fn neighborhood_width_bound_matches_full_corridor_query() {
    use crate::simulation::network::types::NodeType;
    for wide in [false, true] {
        let mut graph = RegionGraph::new();
        for (x, width) in [
            (-80.0, 7.0),
            (0.0, if wide { 120.0 } else { 7.0 }),
            (80.0, 16.0),
            (450.0, 240.0),
        ] {
            let points = vec![
                Vector3::new(x, 0.0, -700.0),
                Vector3::new(x + 20.0, 0.0, 700.0),
            ];
            let a = graph.add_node(points[0], NodeType::Junction);
            let b = graph.add_node(points[1], NodeType::Junction);
            graph.add_edge(Edge {
                start_node: a,
                end_node: b,
                width,
                physical_length: points[0].distance_to(points[1]),
                geometry: points.clone(),
                physical_geometry: points,
                ..Default::default()
            });
        }
        for radius in [32.0, 200.0, 600.0] {
            let known = CellBounds {
                min: DVec2::splat(-radius),
                max: DVec2::splat(radius),
            };
            let ids = graph.get_edges_near_aabb(
                Vector3::new(-radius as f32, 0.0, -radius as f32),
                Vector3::new(radius as f32, 0.0, radius as f32),
            );
            let pad = ids
                .iter()
                .map(|&id| {
                    f64::from(graph.edge(id).width) * 0.5
                        + f64::from(graph.edge(id).sidewalk_widths.widest_m())
                })
                .fold(0.0, f64::max)
                .min(ROAD_QUERY_PAD_M);
            for x in -15..=25 {
                for z in [-300.0, -20.0, 0.0, 200.0, 600.0] {
                    for offset in [-0.000001, 0.0, 0.000001] {
                        let a = DVec2::new(f64::from(x) * 20.0 + offset, z);
                        for (u, v) in [
                            (DVec2::new(10.0, 0.0), DVec2::new(0.0, 10.0)),
                            (DVec2::new(7.0, 7.0), DVec2::new(-7.0, 7.0)),
                        ] {
                            let corners = [a, a + u, a + u + v, a + v];
                            assert_eq!(
                                overlaps_road_corridors_bounded(
                                    &graph,
                                    &corners,
                                    Some((known, pad))
                                ),
                                overlaps_road_corridors(&graph, &corners),
                                "wide={wide} radius={radius} corners={corners:?}"
                            );
                        }
                    }
                }
            }
        }
    }
}

fn overlaps_road_corridors_bounded(
    graph: &RegionGraph,
    corners: &[DVec2; 4],
    neighborhood: Option<(CellBounds, f64)>,
) -> bool {
    let cell_bounds = CellBounds::from_points(*corners);
    let bounds = cell_bounds.expanded(ROAD_QUERY_PAD_M);
    let mut min = Vector3::new(bounds.min.x as f32, 0.0, bounds.min.y as f32);
    let mut max = Vector3::new(bounds.max.x as f32, 0.0, bounds.max.y as f32);
    if let Some((known, pad)) = neighborhood
        && DVec2::new(f64::from(min.x), f64::from(min.z))
            .cmpge(known.min)
            .all()
        && DVec2::new(f64::from(max.x), f64::from(max.z))
            .cmple(known.max)
            .all()
    {
        // Every old candidate is in `known`. An overlapping corridor's centerline must
        // intersect the cell bounds expanded by that set's maximum half-width. Round out
        // for the f32 index, then intersect with the old query so its membership only shrinks.
        min.x = min.x.max(((cell_bounds.min.x - pad) as f32).next_down());
        min.z = min.z.max(((cell_bounds.min.y - pad) as f32).next_down());
        max.x = max.x.min(((cell_bounds.max.x + pad) as f32).next_up());
        max.z = max.z.min(((cell_bounds.max.y + pad) as f32).next_up());
    }
    let mut overlaps = false;
    graph.visit_edges_near_aabb(min, max, |id| {
        let edge: &Edge = graph.edge(id);
        if overlaps || edge.deleted || edge.class != EdgeClass::Standard {
            return;
        }
        let asphalt_half_m = f64::from(edge.width) * 0.5;
        let left_m = asphalt_half_m + f64::from(edge.sidewalk_widths.on_lateral(false));
        let right_m = asphalt_half_m + f64::from(edge.sidewalk_widths.on_lateral(true));
        // A pocket edge's corridor is its carriageway's, about the axis shifted by its kerb
        // shift (`ROAD-95`, D17), segment by segment: exact on both sides, with no allocation.
        let shift = f64::from(edge.kerb_shift_m());
        for segment in edge.physical_geometry.windows(2) {
            let mut a = DVec2::new(f64::from(segment[0].x), f64::from(segment[0].z));
            let mut b = DVec2::new(f64::from(segment[1].x), f64::from(segment[1].z));
            if shift != 0.0 {
                let lateral = (b - a).normalize_or_zero().perp() * shift;
                (a, b) = (a + lateral, b + lateral);
            }
            // The contracted corridor lies inside this full-width envelope. Rounding
            // disjoint coordinate intervals cannot create positive-area intersection.
            if !CellBounds::from_points([a, b])
                .expanded(left_m.max(right_m))
                .intersects(cell_bounds)
            {
                continue;
            }
            let precision = super::geometry::road_source_precision(CellBounds::from_points(
                corners.iter().copied().chain([a, b]),
            ));
            let normal = (b - a).normalize_or_zero().perp();
            let left = normal * (left_m - precision).max(0.0);
            let right = normal * (right_m - precision).max(0.0);
            if (left.length_squared() > 0.0 || right.length_squared() > 0.0)
                && interiors_overlap(corners, &[a - left, b - left, b + right, a + right])
            {
                overlaps = true;
                break;
            }
        }
    });
    overlaps
}
