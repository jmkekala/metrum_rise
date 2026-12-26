// SPDX-License-Identifier: GPL-3.0-or-later

//! White marker posts (reunapaalut) beside country roads (`ROAD-148`).
//!
//! The rule follows Väylävirasto's guideline 27/2023: posts stand in pairs every 50 m, every 25 m
//! where the road's radius is under 300 m, just outside the shoulder. Stations are multiples along
//! the signs' canonical street chain, so every chunk rebuild agrees and an edge split keeps the
//! rhythm. Work is O(stations * (log sections + local pole and sign buckets)) per covered edge.

use super::*;
use crate::simulation::network::graph::SidewalkSides;
use crate::simulation::network::types::TransitFlags;

// The guideline posts unlit roads of 100 km/h and up and busy or chosen ones of 80 km/h: country
// road speeds, above any street's.
const MIN_SPEED_KMH: f32 = 80.0;
const CURVE_SPACING_M: f32 = 25.0;
const CURVE_RADIUS_M: f32 = 300.0;
// Half the length the curve's radius is measured over.
const CURVE_HALF_WINDOW_M: f32 = 12.5;
// A stub between two junctions gets none.
const MIN_STREET_M: f32 = 100.0;
// Post axis beyond the shoulder: the guideline's 0.1-0.2 m clear, plus half the post.
const SHOULDER_OFFSET_M: f32 = 0.25;
// Clear of a junction's mouth, where turning traffic and sight lines need the verge.
const JUNCTION_MARGIN_M: f32 = 12.0;
const ROAD_END_MARGIN_M: f32 = 6.0;
const CROSSING_CLEARANCE_M: f32 = 8.0;

fn takes_posts(edge: &Edge) -> bool {
    !edge.deleted
        && edge.primary_type == TransitType::Road
        && (edge.allowed_types & TransitFlags::CAR) != 0
        && edge.class == EdgeClass::Standard
        && edge.roundabout.is_none()
        && edge.sidewalk_sides() == SidewalkSides::NONE
        && edge.speed_limit * 3.6 >= MIN_SPEED_KMH - 0.5
}

// The sections around station `s`, and how far `s` lies between them.
fn sections_at(sections: &[RoadSection], s: f32) -> (&RoadSection, &RoadSection, f64) {
    let index = sections
        .partition_point(|section| section.s_m < s)
        .clamp(1, sections.len() - 1);
    let (a, b) = (&sections[index - 1], &sections[index]);
    let t = f64::from(((s - a.s_m) / (b.s_m - a.s_m).max(f32::EPSILON)).clamp(0.0, 1.0));
    (a, b, t)
}

fn in_tight_curve(sections: &[RoadSection], s: f32) -> bool {
    let from = (s - CURVE_HALF_WINDOW_M).max(sections[0].s_m);
    let to = (s + CURVE_HALF_WINDOW_M).min(sections[sections.len() - 1].s_m);
    let lateral = |s| {
        let (a, b, t) = sections_at(sections, s);
        a.lateral_xz.lerp(b.lateral_xz, t)
    };
    let (a, b) = (lateral(from), lateral(to));
    let turn = (a.x * b.y - a.y * b.x).atan2(a.dot(b)).abs();
    turn * f64::from(CURVE_RADIUS_M) > f64::from((to - from).max(CURVE_HALF_WINDOW_M))
}

// The post on `side` at station `s`, or `None` where it would stand on another road or path.
fn post_at(
    sections: &[RoadSection],
    roadbed: &RoadbedSystem,
    ground: &mut VergeGround<'_>,
    s: f32,
    side: f32,
) -> Option<RoadSign> {
    let (a, b, t) = sections_at(sections, s);
    let at = |section: &RoadSection| {
        let edge_m = offset(section, side)?.0 - SIGN_VERGE_OFFSET_M;
        Some(
            section.center_xz + section.lateral_xz * f64::from(side * (edge_m + SHOULDER_OFFSET_M)),
        )
    };
    let point = at(a)?.lerp(at(b)?, t);
    if roadbed
        .grounded_height_at(point.x as f32, point.y as f32)
        .is_some()
    {
        return None;
    }
    let height = ground.height_at(point.x, point.y);
    let lateral = a.lateral_xz.lerp(b.lateral_xz, t).try_normalize()?;
    // The front (+Z, one tall reflector) meets the traffic that has the post on its right; the
    // back, with two round ones, the traffic that has it on its left.
    let face = RoadVec2::new(-lateral.y, lateral.x) * f64::from(side);
    height.is_finite().then(|| RoadSign {
        position: Vector3::new(point.x as f32, height, point.y as f32),
        yaw: face.x.atan2(face.y) as f32,
        kind: RoadSignKind::MarkerPost,
    })
}

/// Appends the marker posts of every `covered` edge to `signs`, clear of the lights in `poles`
/// and of the signs in `spacing`: a post there is left out, as its twin across the road still
/// marks the station.
#[allow(clippy::too_many_arguments)]
pub(super) fn place_marker_posts(
    graph: &RegionGraph,
    roadbed: &RoadbedSystem,
    ground: &mut VergeGround<'_>,
    covered: &[usize],
    lengths: &HashMap<usize, f32>,
    stations: &HashMap<usize, ChainSpan>,
    poles: &PoleGrid,
    spacing: &SignSpacing,
    degrees: &mut HashMap<u32, usize>,
    signs: &mut Vec<RoadSign>,
) {
    let mut crossings = Vec::new();
    for &edge_id in covered {
        let edge = graph.edge(edge_id);
        if !takes_posts(edge) || lengths[&edge_id] < MIN_STREET_M {
            continue;
        }
        let Some(sections) = roadbed.sections(edge_id).filter(|s| s.len() >= 2) else {
            continue;
        };
        let mut margin = |node| match degree(graph, node, degrees) {
            0 | 1 => ROAD_END_MARGIN_M,
            2 => 0.0,
            _ => JUNCTION_MARGIN_M,
        };
        let first = sections[0].s_m + margin(edge.start_node);
        let last = sections[sections.len() - 1].s_m - margin(edge.end_node);
        crossings.clear();
        let run = crossing_sections(graph, roadbed, edge_id, sections);
        for node in [edge.start_node, edge.end_node] {
            super::super::crosswalks::for_each_marking(graph, roadbed, node, |marking| {
                if marking.edge_id == edge_id {
                    crossings.extend(crossing_s(run, marking));
                }
            });
        }
        let span = &stations[&edge_id];
        let mut step = (span.start / CURVE_SPACING_M).ceil() as u32;
        loop {
            let station = step as f32 * CURVE_SPACING_M;
            if station >= span.end {
                break;
            }
            // Odd steps are the 50 m rhythm, even ones the posts a tight curve adds between.
            let regular = step % 2 == 1;
            step += 1;
            let s = if span.forward {
                station - span.start
            } else {
                span.end - station
            };
            if s < first
                || s > last
                || crossings
                    .iter()
                    .any(|&crossing: &f32| (crossing - s).abs() < CROSSING_CLEARANCE_M)
                || !(regular || in_tight_curve(sections, s))
            {
                continue;
            }
            for side in [1.0, -1.0] {
                if spacing.is_clear(span, s, side, CLEARANCE_M)
                    && let Some(post) = post_at(sections, roadbed, ground, s, side)
                    && poles.advance(post.position, RoadVec2::ZERO) == 0.0
                {
                    signs.push(post);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
