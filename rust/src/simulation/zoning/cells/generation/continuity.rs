// SPDX-License-Identifier: GPL-3.0-or-later

//! Retained lattice constraints along geometrically continuous straight road frontages.

use super::*;
use crate::simulation::zoning::cells::CELL_FRONTAGE_UNITS;
use crate::simulation::zoning::cells::frontage_line::{kerb_offset_m, side_towards};
use crate::simulation::zoning::cells::geometry::road_contact_precision;
use std::collections::{BTreeMap, BTreeSet};

// A frame's curb line, (along axis, inward depth sign, integer curb boundary), with its roads'
// intervals sorted by start.
type Line = ((usize, i32, i32), Vec<Interval>);

struct Interval {
    min: f64,
    max: f64,
    edge: usize,
    side: i8,
    // The road offers its own cells on this frame on this side: it zones the side and its curb
    // frame there is this one (`ZONE-27`). A road without prepared curb frames (a straight surface
    // road has them from its edit's refresh on) counts as offering none.
    generates: bool,
}

/// Proves that a cell crossing an edge endpoint has continuous, eligible straight frontage.
/// `start` lies on `supplier`'s centreline (its carriageway axis for a pocket edge), whose
/// curb on the side `normal` points to lies `half_width` out. Between roads without a pocket
/// the frontage is a collinear centreline of the same width; where either has one, the same
/// curb line on that side (`ROAD-95` round R5d1), so the curb a pocket does not move runs on
/// through its transition. Endpoint columns query k intersecting roads and P points in
/// O(log R + P + k log k).
pub(super) fn column_is_covered(
    graph: &RegionGraph,
    supplier: &Edge,
    start: DVec2,
    tangent: DVec2,
    normal: DVec2,
    half_width: f64,
    length: f64,
) -> bool {
    let bounds = CellBounds::from_points([start, start + tangent * length]);
    // Current graph points are f32. This bound covers their collinear subdivision error;
    // final whole-cell road/cell predicates remain unchanged.
    let epsilon = super::super::geometry::road_source_precision(bounds);
    // A pocket edge's axis lies off the centrelines of the roads continuing it.
    let query = bounds.expanded(epsilon + f64::from(supplier.kerb_shift_m().abs()));
    let mut intervals = Vec::new();
    let supplier_width = supplier
        .sidewalk_widths
        .on_building_side(side_towards(supplier, normal));
    graph.visit_edges_near_aabb(
        Vector3::new(query.min.x as f32, 0.0, query.min.y as f32),
        Vector3::new(query.max.x as f32, 0.0, query.max.y as f32),
        |id| {
            let edge = graph.edge(id);
            if edge.physical_geometry.len() < 2 {
                return;
            }
            let side = side_towards(edge, normal);
            let plain = supplier.pocket.is_none()
                && edge.pocket.is_none()
                && edge.sidewalk_widths.on_building_side(side) == supplier_width;
            if edge.primary_type != TransitType::Road
                || !graph.fronts_ground(id)
                || (plain && edge.width != supplier.width)
                || !edge.zones_side(side)
            {
                return;
            }
            // Compare curb lines when a pocket or different sidewalk width shifts one.
            let offset = (!plain).then(|| normal * (kerb_offset_m(edge, normal) - half_width));
            let mut min = f64::INFINITY;
            let mut max = f64::NEG_INFINITY;
            for point in &edge.physical_geometry {
                let point = DVec2::new(f64::from(point.x), f64::from(point.z));
                let point = offset.map_or(point, |offset| point + offset) - start;
                if point.perp_dot(tangent).abs() > epsilon {
                    return;
                }
                min = min.min(point.dot(tangent));
                max = max.max(point.dot(tangent));
            }
            intervals.push((min, max));
        },
    );
    intervals.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let mut covered = 0.0;
    for (min, max) in intervals {
        if min > covered + epsilon {
            return false;
        }
        covered = covered.max(max);
        if covered >= length - epsilon {
            return true;
        }
    }
    false
}

/// Reuses nearby reserved frames when the current curb lies on their exact lattice boundary.
/// Full frontage coverage is the union of local collinear intervals, independent of edge splits.
/// Only paint or a claim no present road generates pins a strip (`ZONE-27`): a road's own
/// cells hold their paint without retained rank, so one street's paint never captures the
/// curb of a street facing it, and painting never changes unpainted cells.
pub(super) fn pinned_candidates<M: CellMaps>(
    store: &CellStore<M>,
    graph: &RegionGraph,
    config: &WorldConfig,
    roads: &[usize],
    bounds: CellBounds,
) -> Vec<Candidate> {
    if !store.has_reservations() {
        return Vec::new();
    }
    let mut frames = BTreeSet::new();
    // A retained four-column/six-row strip can be constrained by paint outside the requested
    // payload. Its influence is defined in lattice coordinates, never by camera/chunk bounds.
    let cell_m = f64::from(config.zone_cell_m);
    store.visit_reserved_in_bounds(
        bounds.expanded((CELL_DEPTH as f64 + GROUP_COLUMNS) * cell_m),
        |key| {
            if let Some(frame) = store.frame(key.grid) {
                frames.insert((frame, key.grid));
            }
        },
    );
    let world = DVec2::new(f64::from(config.width_m), f64::from(config.height_m)) * 0.5;
    let epsilon = road_contact_precision(CellBounds {
        min: -world,
        max: world,
    }) / cell_m;
    let frames: Vec<_> = frames.into_iter().collect();
    frames
        .par_iter()
        .flat_map_iter(|&(frame, grid)| {
            frame_candidates(store, frame, grid, graph, roads, bounds, epsilon)
        })
        .collect()
}

fn frame_candidates<M: CellMaps>(
    store: &CellStore<M>,
    frame: GridFrame,
    grid: u64,
    graph: &RegionGraph,
    roads: &[usize],
    bounds: CellBounds,
    epsilon: f64,
) -> Vec<Candidate> {
    // The line key is (along axis, inward depth sign, integer curb boundary).
    let mut lines: BTreeMap<(usize, i32, i32), Vec<Interval>> = BTreeMap::new();
    let (u, v) = frame.axes();
    let axes = [u, v];
    let cell_m = frame.cell_m();
    for &edge_id in roads {
        let edge = graph.edge(edge_id);
        if edge.primary_type != TransitType::Road
            || !graph.fronts_ground(edge_id)
            || edge.physical_geometry.len() < 2
        {
            continue;
        }
        let first = edge.physical_geometry[0];
        let last = edge.physical_geometry[edge.physical_geometry.len() - 1];
        let first = frame.local(DVec2::new(f64::from(first.x), f64::from(first.z)));
        let last = frame.local(DVec2::new(f64::from(last.x), f64::from(last.z)));
        let delta = last - first;
        let along = usize::from(delta.y.abs() > delta.x.abs());
        let depth = 1 - along;
        if delta[along].abs() <= epsilon {
            continue;
        }
        let mut min = first[along].min(last[along]);
        let mut max = first[along].max(last[along]);
        let straight = edge.physical_geometry.iter().all(|point| {
            let point = frame.local(DVec2::new(f64::from(point.x), f64::from(point.z)));
            min = min.min(point[along]);
            max = max.max(point[along]);
            (point[depth] - first[depth]).abs() <= epsilon
        });
        if !straight {
            continue;
        }
        let alignment = store.road_alignment(graph, edge_id);
        let tangent = axes[along] * delta[along].signum();
        let right = DVec2::new(tangent.y, -tangent.x);
        for sign in [-1, 1] {
            // A pocket edge's curb on this side lies off its centreline's half-width (D17).
            let offset = kerb_offset_m(edge, axes[depth] * f64::from(sign)) / cell_m;
            let boundary = first[depth] + f64::from(sign) * offset;
            if (boundary - boundary.round()).abs() > epsilon {
                continue;
            }
            let side = if right.dot(axes[depth]) * f64::from(sign) > 0.0 {
                1
            } else {
                -1
            };
            lines
                .entry((along, sign, boundary.round() as i32))
                .or_default()
                .push(Interval {
                    min,
                    max,
                    edge: edge_id,
                    side,
                    generates: edge.zones_side(side)
                        && alignment.is_some_and(|frames| frames[usize::from(side > 0)] == frame),
                });
        }
    }
    let corners = [
        bounds.min,
        DVec2::new(bounds.max.x, bounds.min.y),
        bounds.max,
        DVec2::new(bounds.min.x, bounds.max.y),
    ]
    .map(|point| frame.local(point));
    let local_bounds = CellBounds::from_points(corners);
    // Each line's candidates read only the store, the graph and the line table, so the lines are
    // visited on the pool and their candidates collected in line order, as the serial loop
    // pushed them. The table stays sorted by key for the generated-cell lookups.
    let mut lines: Vec<Line> = lines.into_iter().collect();
    for (_, intervals) in &mut lines {
        intervals.sort_unstable_by(|a, b| {
            a.min
                .total_cmp(&b.min)
                .then(a.max.total_cmp(&b.max))
                .then(a.edge.cmp(&b.edge))
        });
    }
    lines
        .par_iter()
        .flat_map_iter(|&((along, sign, boundary), ref intervals)| {
            let mut output = Vec::new();
            let mut begin = 0;
            while begin < intervals.len() {
                let mut end = begin + 1;
                let mut limit = intervals[begin].max;
                while end < intervals.len() && intervals[end].min <= limit + epsilon {
                    limit = limit.max(intervals[end].max);
                    end += 1;
                }
                let first_column = (intervals[begin].min - epsilon)
                    .ceil()
                    .max(local_bounds.min[along].floor() - 1.0)
                    as i32;
                let end_column = (limit + epsilon)
                    .floor()
                    .min(local_bounds.max[along].ceil() + 1.0)
                    as i32;
                for column in first_column..end_column {
                    let group_start =
                        column.div_euclid(GROUP_COLUMNS as i32) * GROUP_COLUMNS as i32;
                    let pinned = (group_start..group_start + GROUP_COLUMNS as i32).any(|column| {
                        (0..CELL_DEPTH).any(|row| {
                            let depth = boundary + sign * row as i32 - i32::from(sign < 0);
                            let (x, y) = if along == 0 {
                                (column, depth)
                            } else {
                                (depth, column)
                            };
                            store.reserves(CellKey { grid, x, y })
                                && !generated(graph, &lines, x, y, epsilon)
                        })
                    });
                    if !pinned {
                        continue;
                    }
                    let full_eligible_column =
                        covers_column(graph, &intervals[begin..end], column, epsilon);
                    let suppliers = intervals[begin..end].iter().filter(|interval| {
                        interval.min < f64::from(column) + 1.0 - epsilon
                            && interval.max > f64::from(column) + epsilon
                    });
                    for supplier in suppliers {
                        // Full-column acceptance already includes the road-contact precision bound.
                        // Use it at the cell endpoints as well, so a rounded road terminal does not
                        // leave an artificial fractional gap in an otherwise complete frontage.
                        let start = if supplier.min <= f64::from(column) + epsilon {
                            0
                        } else {
                            ((supplier.min - f64::from(column)).clamp(0.0, 1.0)
                                * f64::from(CELL_FRONTAGE_UNITS))
                            .round() as u32
                        };
                        let end = if supplier.max >= f64::from(column) + 1.0 - epsilon {
                            CELL_FRONTAGE_UNITS
                        } else {
                            ((supplier.max - f64::from(column)).clamp(0.0, 1.0)
                                * f64::from(CELL_FRONTAGE_UNITS))
                            .round() as u32
                        };
                        for row in 0..CELL_DEPTH {
                            let depth = boundary + sign * row as i32 - i32::from(sign < 0);
                            let (x, y) = if along == 0 {
                                (column, depth)
                            } else {
                                (depth, column)
                            };
                            let key = CellKey { grid, x, y };
                            // A no-build road can supply metadata for retained lot claims until
                            // allocator policy processes them. It grants no new paintable frontage.
                            let claimed = store.lot(key).is_some_and(|lot| lot != 0);
                            if !graph.edge(supplier.edge).zones_side(supplier.side) && !claimed {
                                continue;
                            }
                            if !full_eligible_column && !store.reserves(key) {
                                continue;
                            }
                            let candidate = Candidate {
                                source: None,
                                pinned: true,
                                frame,
                                x,
                                y,
                                row: row as u8,
                                frontage: CellRoadFrontage {
                                    start,
                                    end,
                                    edge: supplier.edge,
                                    side: supplier.side,
                                    boundary: match (along, sign) {
                                        (0, 1) => CellFrontage::MinY,
                                        (0, _) => CellFrontage::MaxY,
                                        (_, 1) => CellFrontage::MinX,
                                        _ => CellFrontage::MaxX,
                                    },
                                },
                            };
                            if CellBounds::from_points(candidate.corners()).intersects(bounds) {
                                output.push(candidate);
                            }
                        }
                    }
                }
                begin = end;
            }
            output
        })
        .collect()
}

// Whether `intervals` (one line's, sorted by start) that zone their side cover `column` whole,
// within `epsilon`: the frontage a column at a road's end needs. O(k) for the k intervals.
fn covers_column(graph: &RegionGraph, intervals: &[Interval], column: i32, epsilon: f64) -> bool {
    let mut eligible_end = f64::from(column);
    for interval in intervals {
        if !graph.edge(interval.edge).zones_side(interval.side) || interval.max <= eligible_end {
            continue;
        }
        if interval.min > eligible_end + epsilon {
            break;
        }
        eligible_end = interval.max;
        if eligible_end >= f64::from(column) + 1.0 - epsilon {
            break;
        }
    }
    eligible_end >= f64::from(column) + 1.0 - epsilon
}

// Whether a present road generates cell `(x, y)` of the frame whose line table `lines` is
// (`ZONE-27`): a road holding the frame on the side facing the cell, zoning it, whose curb line
// lies within `CELL_DEPTH` rows of the cell, and whose frontage covers the cell's column as
// `edge_candidates` offers it (a whole column, or one at the road's end that the line's
// continuing frontage covers). Either axis may hold the road. O(log L + k) for the L lines of the
// table and the k intervals of the lines within reach.
fn generated(
    graph: &RegionGraph,
    lines: &[Line],
    x: i32,
    y: i32,
    epsilon: f64,
) -> bool {
    let rows = CELL_DEPTH as i32;
    (0..2).any(|along| {
        let (column, depth) = if along == 0 { (x, y) } else { (y, x) };
        // A curb `boundary` offers depths `boundary + r` inwards on a +1 side and
        // `boundary - r - 1` on a -1 side, for rows `r` below `CELL_DEPTH`.
        [(1, depth - rows + 1, depth), (-1, depth + 1, depth + rows)]
            .into_iter()
            .any(|(sign, low, high)| {
                let first = lines.partition_point(|(key, _)| *key < (along, sign, low));
                lines[first..]
                    .iter()
                    .take_while(|(key, _)| *key <= (along, sign, high))
                    .any(|(_, intervals)| {
                        intervals.iter().any(|interval| {
                            interval.generates
                                && interval.min < f64::from(column) + 1.0 - epsilon
                                && interval.max > f64::from(column) + epsilon
                        }) && covers_column(graph, intervals, column, epsilon)
                    })
            })
    })
}
