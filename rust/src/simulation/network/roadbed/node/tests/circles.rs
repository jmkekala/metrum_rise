// SPDX-License-Identifier: GPL-3.0-or-later

//! Turning circles (`ROAD-149`): the open disc at a road's end on two and four lanes, with a
//! median, one walk, no walk, a parking lane and gravel, at its sizes, flat and on a 5 % road,
//! from either end of the edge. The piece is watertight and lies on the road's own plane, the rim
//! is tangent to the road and concentric with its bands, and the walk runs round it.

use super::*;
use crate::simulation::network::graph::{RoadParking, SidewalkSides};
use crate::simulation::network::roadbed::fixtures::{
    ProductProbe, STREET, Stem, assert_probes, cul_de_sac, finalize, grass,
};
use crate::simulation::network::roadbed::{
    LayoutError, NodeWalkways, RoadProfile, SectorKind, far_end_reserve_m,
};
use crate::simulation::network::turning_circles::{
    DIAMETER_RANGE_M, diameter_range_m, mouth_reserve_m, validate_turning_circle,
};
use crate::simulation::network::types::{EdgeClass, TransitType};

const GRADE: f32 = 0.05;
const STEM_M: f32 = 120.0;

fn stems() -> Vec<Stem> {
    vec![
        STREET,
        Stem { name: "2+2", lanes: [2, 2], ..STREET },
        Stem { name: "2+2 median", lanes: [2, 2], median: grass(5.0), ..STREET },
        Stem { name: "left walk", sidewalks: SidewalkSides::LEFT, ..STREET },
        Stem { name: "right walk", sidewalks: SidewalkSides::RIGHT, ..STREET },
        Stem { name: "shoulders", sidewalks: SidewalkSides::NONE, ..STREET },
        Stem {
            name: "parking right",
            parking: RoadParking { left: false, right: true },
            ..STREET
        },
        Stem { name: "gravel", gravel: true, ..STREET },
    ]
}

// Every stem at its floor, at 30 m and at the largest size, at three headings, level and on the
// grade, from both ends of the edge.
fn for_each_circle(mut visit: impl FnMut(&str, Stem, f32, &RegionGraph)) {
    for stem in stems() {
        let plain = cul_de_sac(stem, None, (0.0, 0.0, STEM_M), true);
        let floor_m = diameter_range_m(plain.edge(0))[0];
        for diameter_m in [floor_m, 30.0, DIAMETER_RANGE_M[1]] {
            for angle in [0.0, 63.0, 180.0] {
                for (grade, from_circle) in [(0.0, true), (GRADE, true), (GRADE, false)] {
                    let graph = cul_de_sac(stem, Some(diameter_m), (angle, grade, STEM_M), from_circle);
                    let name = format!(
                        "{} {diameter_m} m at {angle} deg, grade {grade}, from circle {from_circle}",
                        stem.name
                    );
                    assert_eq!(validate_turning_circle(&graph, 0, 0.5 * diameter_m), Ok(()), "{name}");
                    visit(&name, stem, diameter_m, &graph);
                }
            }
        }
    }
}

#[test]
fn a_turning_circles_piece_is_watertight_on_its_roads_plane() {
    let mut vertices = 0;
    for_each_circle(|name, stem, diameter_m, graph| {
        let roadbed = compiled(graph);
        assert!(roadbed.failed_nodes().is_empty(), "{name}: {:?}", roadbed.node_error(0));
        for node in [0, 1] {
            let piece = roadbed.node_piece(node).expect("a piece");
            assert_eq!(piece.kind(), NodeKind::Terminal, "{name}");
            check_strips(name, piece);
            check_on_plane(name, piece);
            check_watertight(name, &roadbed, piece);
        }
        let piece = roadbed.node_piece(0).unwrap();
        if stem.gravel {
            // One level surface to the rim, without a face.
            assert!(piece.mesh().curb_face_triangles().is_empty(), "{name}");
        }
        // The surface carries the road's grade on to the far rim, on the axis behind the node;
        // on the road itself beside a median.
        let edge = graph.edge(0);
        let node = graph.node(0).pos;
        let far = graph.node(1).pos;
        let back = Vector3::new(node.x - far.x, 0.0, node.z - far.z).normalized();
        let run = Vector3::new(node.x - far.x, 0.0, node.z - far.z).length();
        let grade = (node.y - far.y) / run;
        for along_m in [-20.0, 0.0, 0.49 * diameter_m] {
            let side_m = if along_m < 0.0 { 0.5 * edge.width - 1.0 } else { 0.0 };
            let at = node + back * along_m + Vector3::new(-back.z, 0.0, back.x) * side_m;
            let height = roadbed.height_at(at.x, at.z).unwrap_or_else(|| panic!("{name}: no surface"));
            let wanted = node.y + grade * along_m;
            assert!((height - wanted).abs() < 2.0e-3, "{name} at {along_m}: {height} {wanted}");
        }
        assert!(far_end_reserve_m(graph, ArmKey {
            edge: 0,
            end: if edge.start_node == 0 { EdgeEnd::End } else { EdgeEnd::Start },
        }) == Some(mouth_reserve_m(edge, f64::from(0.5 * diameter_m))));
        vertices = vertices.max(piece.mesh().positions().len());
    });
    eprintln!("ROAD-149: the largest circle's piece has {vertices} vertices");
}

// The rim: fillets of the path radius, and of 30 m from 30 m across on, tangent to the road and to the disc, every band boundary
// concentric with them, no turn sharper than a sample's, and the mouth where the design puts it.
#[test]
fn the_rim_is_tangent_to_the_road_and_its_bands_are_concentric() {
    for_each_circle(|name, _, diameter_m, graph| {
        let mut arms = NodeArms::collect(graph, 0).unwrap();
        let layout = arms.layout().unwrap();
        let input = arms.input(0);
        let (radius_m, path_m) = (f64::from(0.5 * diameter_m), f64::from(0.5 * diameter_m - 3.0));
        let fillet_m = if diameter_m < 30.0 { path_m } else { 30.0 };
        let sector = &layout.sectors[0];
        assert_eq!(sector.kind, SectorKind::Convex);
        let rim = sector.circle.expect("a circle");
        let halves = [input.left, input.right].map(|side| side.bands[side.core_bands - 1].outer_m);
        let foot = |half_m: f64| {
            ((radius_m + fillet_m).powi(2) - (half_m + fillet_m).powi(2)).sqrt()
        };
        for (station_m, half_m) in rim.stations_m.into_iter().zip(halves) {
            assert!((station_m - foot(half_m)).abs() < 1e-3, "{name}: {station_m}");
        }
        let mouth_m = layout.arms[0].mouth_station_m;
        let wanted = (path_m * 3.0_f64.sqrt()).max(foot(halves[0].min(halves[1])));
        assert!((wanted - 1e-3..wanted + 1.001).contains(&mouth_m), "{name}: mouth {mouth_m}");
        assert!(mouth_m < mouth_reserve_m(graph.edge(0), radius_m), "{name}: mouth {mouth_m}");
        for boundary in &layout.boundaries[sector.boundaries.clone()] {
            let beyond = [
                boundary.from_offset_m - halves[0],
                -boundary.to_offset_m - halves[1],
            ];
            let samples = &layout.samples[boundary.samples.clone()];
            for &sample in samples {
                // On a fillet, or on the disc's side of both.
                let on_fillet = (0..2).any(|side| {
                    let gap = sample.distance(rim.fillets[side]) - (fillet_m - beyond[side]);
                    gap.abs() < 1e-3
                });
                let out_m = sample.distance(layout.node) - radius_m;
                let on_disc = (beyond[0].min(beyond[1]) - 1e-3..=beyond[0].max(beyond[1]) + 1e-3)
                    .contains(&out_m);
                assert!(on_fillet || on_disc, "{name}: {sample} {out_m} m beyond the rim");
            }
            // Leaving along the road, round, and back along it, without a corner. The unequal
            // bands of a one-sided road narrow round the circle, a little off its tangent.
            let out = -input.section_line(boundary.from_station_m).direction();
            let back = input.section_line(boundary.to_station_m).direction();
            let mut along = out;
            let steps = samples.windows(2).map(|pair| (pair[1] - pair[0]).normalize());
            for next in steps.chain([back]) {
                let turn = along.perp_dot(next).atan2(along.dot(next)).to_degrees();
                assert!(turn.abs() < 12.0, "{name}: a corner of {turn} degrees");
                along = next;
            }
        }
    });
}

// Circles of less than 30 m, whose mouth the wider fillet of the larger ones left alone: layout,
// piece, lanes, loops and walks bit for bit as recorded before it (round CW).
#[test]
fn circles_under_30_m_are_as_recorded() {
    let mut actual = Vec::new();
    for stem in stems() {
        let plain = cul_de_sac(stem, None, (0.0, 0.0, STEM_M), true);
        for diameter_m in [diameter_range_m(plain.edge(0))[0], 29.0] {
            let graph = cul_de_sac(stem, Some(diameter_m), (63.0, GRADE, STEM_M), true);
            let name = format!("{} {diameter_m}", stem.name);
            actual.push((name, ProductProbe::of_graph(&graph)));
        }
    }
    assert_probes(&actual, &SMALL_CIRCLES);
}

#[rustfmt::skip]
const SMALL_CIRCLES: [(&str, [u64; 7]); 16] = [
    ("1+1 18", [0x49908e024ecd0773, 0x4cd4688620de77c0, 0xddcf91708d943db2, 0xa4297bfa21d3b005, 0xc37d39c2b08dc928, 0x4737be21c537dee8, 0x3dc8fdd01cf0a5a6]),
    ("1+1 29", [0x68f62fb8e744a673, 0xe83daa76e984241f, 0x20aecf88baa6c5c3, 0xf82ebc5a4a85f0cb, 0x7abcf222dd21e6f2, 0xf5ad919b5ff4c40c, 0xd8ec4deb203f918e]),
    ("2+2 20", [0xf468c77214d2c85f, 0xc64c1eafd253897f, 0xe7bd207d90d7b7d5, 0x49509cb3c36911da, 0xd9dae2823b416d3c, 0xc04df2c8ef4efe6b, 0x3751c02adc1c2fd5]),
    ("2+2 29", [0xac5830015faaf326, 0x37eed855d0d60035, 0x1af53c76e8714951, 0xb1fcf1d798bea527, 0x8475635e6eaa4a5a, 0x7c264afb1c89b582, 0xed29497f5bb91027]),
    ("2+2 median 25", [0x90001d2a5f970f18, 0xfe86dc482ec56086, 0xda04b30193f6bb81, 0xbd4039d6a937362f, 0x8a96f1fb6628dffb, 0xfd05773bc5b23593, 0x8b6d896546c87fb8]),
    ("2+2 median 29", [0xac5830015faaf326, 0xdd5bb5d3dbb7e326, 0xea9ad8c568545f38, 0xad1a6968fe334b13, 0xae51bc323b589513, 0xea5d2f5990e5e0de, 0xef4614dd7e3ac432]),
    ("left walk 18", [0x49908e024ecd0773, 0xb0e182bd0ab42fe1, 0x42f28772663e8956, 0x47f5f84fbd2db563, 0xb7161d28c8b60925, 0xe60679e93242138d, 0x11d0c3dc4ff03060]),
    ("left walk 29", [0x68f62fb8e744a673, 0x17d25f5a477990c9, 0x873f7594f89f215d, 0xe899976328fc0cab, 0xba4513052c8a059e, 0x545fc27949054df3, 0x584358fbb8ea3a02]),
    ("right walk 18", [0x49908e024ecd0773, 0x0cdcde89adb0dc52, 0x706b5d45396bc9a0, 0x1f171e4c9d46fc0f, 0x6acb5bd91fb9049c, 0xbc58d131183f9f44, 0x66f604c1e59532d2]),
    ("right walk 29", [0x68f62fb8e744a673, 0x1286675745df26f7, 0x8b67d71ae49ab8fe, 0xd04727dd2e6b2308, 0x407cee9168a0415c, 0x4cefde011d2e173c, 0x1ee10c725c4c407f]),
    ("shoulders 18", [0x49908e024ecd0773, 0xd0733761f8c54d7a, 0x0a294933fb2296a4, 0x45bd08ba8bc224cb, 0x83d3c5f12eb269e4, 0x94dc927aebab9485, 0xc3ec9ed6c0897727]),
    ("shoulders 29", [0x68f62fb8e744a673, 0x4ea91ded206253ac, 0xae480e5ea335a220, 0x47146dbb32051e38, 0x83d3c5f12eb269e4, 0x003f572cc3b3b724, 0x6d95a750f531947d]),
    ("parking right 18", [0xa99321849f367cde, 0xe66d7a62827e9834, 0xe9ce05783bbb7ab8, 0x4050b338937f5409, 0x0c53a8fae2a92e5f, 0xcdcd0647a61338ea, 0xf5ddad36a1eb2499]),
    ("parking right 29", [0x540ee2ccd6430434, 0xc88be7c693f78f8e, 0x571f93e04b0eb6bb, 0x23fa5450d9ec4afe, 0x80d5a7d0a56ac1d2, 0x76165b2e87a8185c, 0xce248990586e9a59]),
    ("gravel 18", [0x49908e024ecd0773, 0x4ed46cce8deb2e9d, 0x5f5117d14e474f12, 0x96a93d79e3f012b2, 0xc37d39c2b08dc928, 0x4737be21c537dee8, 0x6bd50d89db1e72bb]),
    ("gravel 29", [0x68f62fb8e744a673, 0x7cd1e1783f9e123a, 0x13486c91d174b263, 0x6423ec6e5bc58332, 0x7abcf222dd21e6f2, 0xf5ad919b5ff4c40c, 0x4f6fb84e6da029e0]),
];

// The walk runs round the rim from one sidewalk's end to the other's, in the middle of the
// walkway, on a road with both sidewalks; with one it ends at the mouth, as at a cap.
#[test]
fn the_walk_runs_round_the_rim() {
    for_each_circle(|name, stem, diameter_m, graph| {
        let walkways = NodeWalkways::collect(graph, 0).expect("walkways");
        let corners: Vec<_> = walkways.corners().collect();
        if !stem.sidewalks.both() {
            assert!(corners.is_empty(), "{name}");
            return;
        }
        let [corner] = &corners[..] else {
            panic!("{name}: {} walks", corners.len())
        };
        let key = corner.from;
        let ends = [false, true].map(|positive| walkways.sidewalk_end(key, positive).unwrap().point);
        let points = corner.points;
        assert!(ends.contains(&points[0]) && ends.contains(&points[points.len() - 1]), "{name}");
        let profile = RoadProfile::for_edge(graph.edge(0));
        let (core_m, outer_m) = profile.side_half_widths_m(true);
        let middle_m = f64::from(0.5 * diameter_m) + 0.5 * f64::from(outer_m - core_m);
        let node = NodeArms::collect(graph, 0).unwrap().position;
        let flat = |point: RoadVec3| RoadVec2::new(point.x, point.z);
        let farthest = points.iter().map(|&p| flat(p).distance(node)).fold(0.0, f64::max);
        let mouth_m = flat(points[0]).distance(node);
        assert!((farthest - middle_m.max(mouth_m)).abs() < 1e-2, "{name}: {farthest} {middle_m}");
        let round_m: f64 = points.windows(2).map(|p| flat(p[0]).distance(flat(p[1]))).sum();
        assert!(round_m > 1.4 * std::f64::consts::PI * middle_m, "{name}: a walk of {round_m} m");
        // No gap round the disc; between it and the mouth the walk may run straight.
        let longest = points
            .windows(2)
            .filter(|p| p.iter().any(|&p| flat(p).distance(node) <= middle_m + 1e-2))
            .map(|p| flat(p[0]).distance(flat(p[1])))
            .fold(0.0, f64::max);
        assert!(longest <= 0.6, "{name}: a step of {longest} m");
    });
}

// Without a circle nothing changes; beside a second arm a node draws none; and a road too short
// for its circle has no layout, whatever its other end is.
#[test]
fn a_circle_needs_its_room_and_a_road_end() {
    let layout = |graph: &RegionGraph, node: u32| NodeArms::collect(graph, node).unwrap().layout();
    // Each mouth (11.6, 21.2 and 30.05 m) and 2.1 m: the plain cap's metre at the far end and as
    // much to spare.
    for (diameter_m, needed_m) in [(18.0_f32, 13.7_f32), (29.0, 23.4), (30.0, 32.15)] {
        let fits = |length_m: f32| {
            let graph = cul_de_sac(STREET, Some(diameter_m), (0.0, 0.0, length_m), true);
            (layout(&graph, 0).is_ok(), layout(&graph, 1).is_ok())
        };
        assert_eq!(fits(needed_m), (true, true));
        assert!(matches!(fits(0.8 * needed_m), (false, _)));
        // Two circles share a road that holds both mouths.
        let mut graph = cul_de_sac(STREET, Some(diameter_m), (0.0, 0.0, 2.0 * needed_m), true);
        graph.set_turning_circle(1, Some(0.5 * diameter_m));
        finalize(&mut graph);
        let mouths = [0, 1].map(|node| layout(&graph, node).unwrap().arms[0].mouth_station_m);
        assert!(mouths[0] + mouths[1] < f64::from(2.0 * needed_m));
        assert!(compiled(&graph).failed_nodes().is_empty());
    }
    let short = cul_de_sac(STREET, Some(30.0), (0.0, 0.0, 20.0), true);
    let arm = ArmKey { edge: 0, end: EdgeEnd::Start };
    assert_eq!(layout(&short, 0), Err(LayoutError::ArmTooShort { arm }));

    // A second arm at the node: a bend like any other.
    let mut graph = star((0.0, 0.0), &equal(&[0.0, 90.0]), false);
    let bend = layout(&graph, 0).unwrap();
    graph.set_turning_circle(0, Some(9.0));
    assert_eq!(layout(&graph, 0).unwrap(), bend);
}

#[test]
fn a_circle_stands_only_at_the_end_of_a_two_way_road_on_the_ground() {
    let refused = |edit: &dyn Fn(&mut RegionGraph), radius_m: f32| {
        let mut graph = cul_de_sac(STREET, None, (0.0, 0.0, STEM_M), true);
        edit(&mut graph);
        validate_turning_circle(&graph, 0, radius_m)
    };
    assert_eq!(refused(&|_| {}, 9.0), Ok(()));
    let size = Err("turning_circle_size");
    for radius_m in [8.9, 18.1, f32::NAN, f32::INFINITY, -9.0] {
        assert_eq!(refused(&|_| {}, radius_m), size, "{radius_m}");
    }
    // Four lanes: 14 m and 6 m.
    let four = |graph: &mut RegionGraph| graph.edge_mut(0).width = 14.0;
    assert_eq!((refused(&four, 9.9), refused(&four, 10.0)), (size, Ok(())));
    let wide = |edit: fn(&mut RegionGraph)| refused(&edit, 15.0);
    assert_eq!(wide(|graph| graph.edge_mut(0).width = 31.0), Err("turning_circle_road_too_wide"));
    assert_eq!(wide(|graph| graph.edge_mut(0).bkw_lanes = 0), Err("turning_circle_one_way"));
    assert_eq!(
        wide(|graph| graph.edge_mut(0).class = EdgeClass::Bridge),
        Err("turning_circle_needs_ground")
    );
    assert_eq!(
        wide(|graph| graph.edge_mut(0).primary_type = TransitType::Foot),
        Err("turning_circle_footpath")
    );
    let no_end = Err("turning_circle_needs_road_end");
    assert_eq!(wide(|graph| graph.nodes[0].node_type = NodeType::Border), no_end);
    let joined = |graph: &mut RegionGraph| {
        let far = graph.add_node(point(37.5, 90.0, false), NodeType::Junction);
        connect(graph, 0, far, 7.0, false);
    };
    assert_eq!(wide(joined), no_end);
}
