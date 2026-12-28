// SPDX-License-Identifier: GPL-3.0-or-later

//! Pipe mouths where a branch crosses a continuing roadside drain.

use super::*;

struct Arm {
    edge: usize,
    end: usize,
    away: RoadVec2,
    lateral: RoadVec2,
}

fn arm(graph: &RegionGraph, roads: &RoadbedSystem, edge: usize, node: u32) -> Option<Arm> {
    let road = graph.edge(edge);
    if road.deleted || road.class != EdgeClass::Standard {
        return None;
    }
    let sections = roads.sections(edge)?;
    let end = usize::from(graph.get_valid_node(road.start_node) != node);
    let section = sections.get(end * sections.len().checked_sub(1)?)?;
    Some(Arm {
        edge,
        end,
        away: section.tangent_xz * if end == 0 { 1.0 } else { -1.0 },
        lateral: section.lateral_xz,
    })
}

// Walk the outer chain from the junction to the foot of the four metre taper.
fn mouth(roads: &RoadbedSystem, ground: &mut VergeGround<'_>, arm: &Arm, side: usize) -> Option<RoadSign> {
    let span = roads.span_piece(arm.edge)?;
    if !span.ditches[side] {
        return None;
    }
    let mesh = span.mesh();
    let chain = mesh.outer_chains()[side].vertices();
    let point = |i: usize| {
        let j = if side == arm.end { i } else { chain.len() - 1 - i };
        mesh.positions()[chain[j] as usize]
    };
    // The first place, from the end of the road's surface out, where the ditch is deep enough for
    // the pipe: how far out depends on the roads that meet there.
    let (mut start, mut s) = (0.0, 1.5);
    for i in 1..chain.len() {
        let (a, b) = (point(i - 1), point(i));
        let axis = RoadVec2::new(b.x - a.x, b.z - a.z);
        let length = axis.length();
        while length > 0.0 && s <= start + length && s <= 5.0 {
            let along = s - start;
            s += 0.25;
            let face = axis / length;
            let outside = RoadVec2::new(face.y, -face.x) * if side == arm.end { 1.0 } else { -1.0 };
            let p = RoadVec2::new(a.x, a.z) + face * along + outside * 1.7;
            let y = ground.height_at(p.x, p.y);
            let rim = a.y + (b.y - a.y) * along / length;
            if (0.46..=0.66).contains(&(rim - f64::from(y))) {
                return Some(RoadSign {
                    position: Vector3::new(p.x as f32, y, p.y as f32),
                    yaw: face.x.atan2(face.y) as f32,
                    kind: RoadSignKind::Culvert,
                });
            }
        }
        start += length;
    }
    None
}

// Each covered span publishes only its own end. Check both ends even at a chunk border.
pub(super) fn place(
    graph: &RegionGraph,
    roads: &RoadbedSystem,
    ground: &mut VergeGround<'_>,
    covered: &[usize],
    out: &mut Vec<RoadSign>,
) {
    for &edge in covered {
        let Some(span) = roads.span_piece(edge).filter(|s| s.ditches.contains(&true)) else {
            continue;
        };
        let road = graph.edge(edge);
        for id in [road.start_node, road.end_node] {
            let node = graph.get_valid_node(id);
            let adjacent = graph.node_adjacency(node);
            if adjacent.len() < 3 {
                continue;
            }
            let Some(here) = arm(graph, roads, edge, node) else { continue };
            let others = || adjacent.iter().filter(|&&i| i != edge)
                .filter_map(|&i| arm(graph, roads, i, node));
            // Only a unique through pair within 45 degrees of straight.
            let mut across = others().filter(|a| a.away.dot(here.away) < -std::f64::consts::FRAC_1_SQRT_2);
            let Some(far) = across.next() else { continue };
            if across.next().is_some() {
                continue;
            }
            for side in 0..2 {
                let outward = here.lateral * if side == 0 { -1.0 } else { 1.0 };
                if !span.ditches[side] || !others().any(|a| a.edge != far.edge && a.away.dot(outward) > 0.0) {
                    continue;
                }
                let opposite = usize::from(outward.dot(far.lateral) > 0.0);
                if let Some(sign) = mouth(roads, ground, &here, side)
                    && mouth(roads, ground, &far, opposite).is_some()
                {
                    out.push(sign);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::fixtures::{generate, junction};

    #[test]
    fn culvert_pair_faces_out_along_the_interrupted_side_of_a_gravel_t() {
        let mut f = junction();
        for edge in f.0.edges_iter_mut() {
            edge.gravel = true;
        }
        f.2.clear();
        f.2.compile_dirty(&f.0);
        let mesh = generate(&f);
        let ends: Vec<_> = mesh.road_signs.iter().filter(|s| s.kind == RoadSignKind::Culvert).collect();
        assert_eq!(ends.len(), 2, "{ends:?}");
        for end in ends {
            assert!(end.position.z > 6.0 && end.position.y < -0.35);
            assert!(end.yaw.sin() * end.position.x > 0.0);
        }
    }
}
