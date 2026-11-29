// SPDX-License-Identifier: GPL-3.0-or-later

//! The roadbed product probe over the rendered reference junctions, committed stroke by stroke
//! through `SimCore::commit_road` as the reference harness does, flat and on its 2.5% slope: graph
//! profiles, node and span pieces, layouts, walkways and lanes hash exactly as recorded.

use super::road_edit_order::{ARM_M, Stroke, committed};
use crate::simulation::network::roadbed::fixtures::{ProductProbe, assert_probes};
use godot::prelude::Vector2;

// The reference harness's fixtures, by name: strokes and their commit order.
pub(super) fn reference_fixtures() -> Vec<(&'static str, Vec<Stroke>, Vec<usize>)> {
    let road = |a: Vector2, b: Vector2| ([a, b], 1);
    let west_east = road(Vector2::new(-ARM_M, 0.0), Vector2::new(ARM_M, 0.0));
    let side = road(Vector2::ZERO, Vector2::new(0.0, ARM_M));
    let stem = road(Vector2::new(-ARM_M, 0.0), Vector2::ZERO);
    let mut set = vec![
        ("t", vec![west_east, side], vec![0, 1]),
        (
            "four_way",
            vec![
                west_east,
                road(Vector2::new(0.0, -ARM_M), Vector2::new(0.0, ARM_M)),
            ],
            vec![0, 1],
        ),
    ];
    // The Y at `ROAD-54`'s arm limit (20 degrees since `ROAD-126`; its `f32` points read 19.999998
    // degrees, within the arm angle's rounding) and at the old one, each also drawn branches first:
    // at the limit in every orientation (`ROAD-68-K23`).
    for (name, angle_deg, branches_first) in [
        ("y_20", 20.0_f32, Some("y_20_branches_first")),
        ("y_25", 25.0, Some("y_25_branches_first")),
        ("y_40", 40.0, None),
        ("y_60", 60.0, None),
    ] {
        let half = (0.5 * angle_deg).to_radians();
        let strokes = vec![
            stem,
            road(Vector2::ZERO, Vector2::from_angle(half) * ARM_M),
            road(Vector2::ZERO, Vector2::from_angle(-half) * ARM_M),
        ];
        if let Some(branches_first) = branches_first {
            set.push((branches_first, strokes.clone(), vec![1, 2, 0]));
        }
        set.push((name, strokes, vec![0, 1, 2]));
    }
    let bend = road(
        Vector2::ZERO,
        Vector2::from_angle(45_f32.to_radians()) * ARM_M,
    );
    set.push(("bend_45", vec![stem, bend], vec![0, 1]));
    set.push(("terminal", vec![stem], vec![0]));
    let wide = ([west_east.0[0], west_east.0[1]], 2);
    set.push(("t_mixed_4lane_through", vec![wide, side], vec![0, 1]));
    let footpath = (
        [
            Vector2::ZERO,
            Vector2::from_angle(120_f32.to_radians()) * 60.0,
        ],
        0,
    );
    set.push((
        "t_footpath_beside_arm",
        vec![west_east, side, footpath],
        vec![0, 1, 2],
    ));
    set
}

#[test]
fn reference_junction_products_match_the_probe() {
    let mut actual = Vec::new();
    for sloped in [false, true] {
        for (name, strokes, order) in reference_fixtures() {
            let core = committed(&strokes, &order, sloped);
            let network = &core.transit_network;
            let probe =
                ProductProbe::of(&core.region_graph, &network.roadbed, &network.lane_system);
            actual.push((format!("{name}/{sloped}"), probe));
        }
    }
    assert_probes(&actual, EXPECTED);
}

// The crossing kerb ends (`ROAD-68-K20`): every crossing connector's kerb ends, the marking's
// kerb segment, stand on the carriageway (D8, the crossing contract), at its height a centimetre
// inside the crossing and below the curb's top a centimetre outside it. Every reference junction,
// flat and sloped, in each quarter turn and mirror of its strokes: rounding puts the ends a hair
// on either side of the curb line differently in each, and the surface must not follow it. Each
// orientation also plans and commits every stroke (`ROAD-68-K23`): the 25° Y, then exactly at the
// illegal arm angle, was refused in two of them when the angle was measured from each arm's own
// `atan2`.
#[test]
fn crossing_kerb_ends_stand_on_the_carriageway_in_every_orientation() {
    // Exact in f32; `+ 0.0` keeps a negated zero coordinate positive.
    let turns: [fn(Vector2) -> Vector2; 8] = [
        |p| p,
        |p| Vector2::new(-p.y + 0.0, p.x),
        |p| Vector2::new(-p.x + 0.0, -p.y + 0.0),
        |p| Vector2::new(p.y, -p.x + 0.0),
        |p| Vector2::new(-p.x + 0.0, p.y),
        |p| Vector2::new(p.y, p.x),
        |p| Vector2::new(p.x, -p.y + 0.0),
        |p| Vector2::new(-p.y + 0.0, -p.x + 0.0),
    ];
    let mut ends = 0;
    for sloped in [false, true] {
        for (name, strokes, order) in reference_fixtures() {
            for (t, turn) in turns.iter().enumerate() {
                let turned: Vec<Stroke> = strokes
                    .iter()
                    .map(|&(points, lanes)| (points.map(turn), lanes))
                    .collect();
                let case = format!("{name}/{sloped} turn {t}");
                let core = committed(&turned, &order, sloped);
                let network = &core.transit_network;
                let (lanes, roadbed) = (&network.lane_system, &network.roadbed);
                for &id in lanes.node_lanes.values().flatten() {
                    if lanes.crosswalk(id).is_none() {
                        continue;
                    }
                    let g = &lanes.lanes[id].geometry;
                    let across = Vector2::new(g[2].x - g[1].x, g[2].z - g[1].z).normalized() * 0.01;
                    for (end, inward) in [(g[1], across), (g[2], -across)] {
                        let road = roadbed.carriageway_height_at(end.x + inward.x, end.z + inward.y);
                        let curb = roadbed.height_at(end.x - inward.x, end.z - inward.y);
                        let (Some(road), Some(curb)) = (road, curb) else {
                            panic!("{case}: no surface beside the kerb end {end:?}");
                        };
                        assert!((end.y - road).abs() < 0.005, "{case}: {end:?} off the carriageway {road}");
                        assert!(curb - end.y > 0.1, "{case}: {end:?} not below the curb's top {curb}");
                        ends += 1;
                    }
                }
            }
        }
    }
    assert!(ends > 0, "no crossing");
}

// Recorded at `79e7a476` (probe v2: errors by variant and values, layouts field by field) and
// re-recorded by `ROAD-68-D`: every span hash changes with the span outer chains, which now keep the
// road on their left; nodes, layouts, walkways and queries change only where an arm's knot lateral
// differs now that it divides by the segment length instead of multiplying by its reciprocal.
// Re-recorded by `ROAD-68-D` part 3, each change attributed by a build without the other:
// the constructive span station rule changes the spans and queries of 18 junctions (and the lanes
// of the 9 sloped ones; the terminal stubs keep theirs); the exact terminal cap apex then changes
// the nodes, layouts, walkways, lanes and queries of all 20, never the spans. No change touches
// the graph. Re-recorded by `ROAD-68-E` part 2, each change attributed by a build without the
// next: open question 16 changes only `y_25/true` (graph and every piece product but the
// layouts), whose last branch no longer pins to the first branch's span beside the node; open
// question 30 (a) then changes the five sloped fixtures whose second stroke starts at a road end
// (`y_25_branches_first`, `y_25`, `y_40`, `y_60` and `bend_45`, the same products), because that
// stroke no longer re-solves the road it extends. Flat fixtures and the other sloped ones hash as
// before.
// Re-recorded by `ROAD-68-F` part 2: `y_25`'s lanes alone change, flat and sloped. Its second
// stroke leaves a 167.5 degree bend whose arm without the crossing ends its corner 0.77 m out,
// inside `s_min`; the minimum run beyond a corner moves that mouth to 1.77 m (was 1 m), and the
// lanes that commit builds keep their ids in the final Y. Its graph, pieces, layouts, walkways and
// queries are unchanged, as is every other entry.
// Re-recorded by `ROAD-68-E` part 2 round 3 and, rebased onto `ROAD-68-F` part 2, by round 4,
// attributed by a build of the combined tree with question 31's sample reverted, which gives
// `ROAD-68-F` part 2's table exactly: open question 31's plane sample at the mouth station
// where it lies beyond 12 m changes the four sloped Y fixtures (`y_25_branches_first`, `y_25`,
// `y_40`, `y_60`; graph, nodes, spans, walkways, lanes and queries, not the layouts), whose
// narrow-angle mouths lie beyond 12 m; the plan-excerpt fix of open question 8 changes none.
// `y_25/true`'s lanes differ from both parents' tables: `ROAD-68-F`'s minimum run moves the
// intermediate bend's mouth, question 31 the Y's plane, and the lanes follow both.
// Re-recorded by `ROAD-68-K19` (the exact, closed coverage predicate): the lanes of 14 fixtures
// change (not `four_way`, `terminal` or `t_mixed_4lane_through`), and `t_footpath_beside_arm`'s
// queries, flat and sloped; no graph, piece, layout or walkway hash. Of the 197,530 predicate
// calls the fixtures make, 37,953 differ because the old band held a point outside the closed
// triangle and 16 because a triangle under 0.0005 m^2 now holds one; none by arithmetic. No lane
// point's height turns `None` or `Some`. The lane points that move (968 of 79,527 evaluations
// over every lane sync) move by 0.12 m: junction foot-lane points at a crossing's kerb, a hair
// outside the sidewalk's triangles, which the band lifted to the curb's top and which stand on the
// carriageway (`roads.md` question 37, `ROAD-68-K19`). One query answer turns `None`.
// Re-recorded by `ROAD-68-K20` (crossing kerb ends on the carriageway): the lanes of the 16
// fixtures with a junction crossing change (not `bend_45`, whose crossing ends already stood on
// the carriageway, or `terminal`), flat and sloped; no graph, piece, layout, walkway or query
// hash. Against the lane sync before (every point by coverage), the only live-lane points that
// differ are crossing connectors' kerb ends, each 0.12 m lower: 4 to 16 of the 12 to 16 kerb
// ends of each fixture, those a hair inside the curb's top or on its line, which now take the
// published kerb's height on the carriageway.
// Re-recorded by `ROAD-94` (default junction lane use): `t_mixed_4lane_through`'s lanes alone
// change, flat and sloped. Its 2 + 2 through road's approaches now get one connector per lane
// pair the lane use allows instead of every pair, and the 1 + 1 side road's turns fan onto the
// through road's inner or outer lane. Its graph, pieces, layouts, walkways and queries are
// unchanged, as is every entry whose roads have one lane per direction.
// Re-recorded by `TRAFFIC-23` (user decision: permissive default lane use; a one-lane turn group
// fans onto every lane of its target): `t_mixed_4lane_through`'s lanes alone change again, flat
// and sloped (the side road's turns now reach both through lanes, and the through road's
// approaches serve straight from every lane). Every other product and entry is unchanged.
// Re-recorded by `PERF-28` (a local lane rebuild reuses the ids of the retired lanes with the
// rebuilt lanes' identities): the lanes of every fixture but `terminal` change, flat and sloped,
// as the commits leave fewer retired lanes and other ids; no other product. Every live lane is
// unchanged up to its id: an id-free hash of the live lanes (identity, geometry, lengths,
// successors by identity, crossings, ring entries and the owners' lists) is equal to `dev`'s in
// all 20 entries.
// Round JS5f (`ROAD-126`) adds `y_20` and `y_20_branches_first`, flat and sloped; every other entry
// is unchanged.
// Re-recorded when heights became metres (grid alignment A1): the sloped entries' products other
// than the layouts move in their last bits (the slope brush runs in metres); against the control
// every count and road-surface lattice is equal and every height within 2.4e-6 m. The flat
// entries are unchanged.
// Re-recorded by `TERRAIN-77` (a road on the ground lays its carriageway a kerb step below it):
// every entry but the layouts' (the third word) moves; against the control (`dev` c4befeac9) every
// node, control, physical and roadbed vertex height of all 24 entries, flat and sloped, is the
// control's less 0.12 m within 1e-5 m and every other coordinate equal, but the footpath of
// `t_footpath_beside_arm`, which now lies on the ground and meets the sidewalk level (it rose to
// the kerb line before).
const EXPECTED: &[(&str, [u64; 7])] = &[
    (
        "t/false",
        [
            0xb9be7e9957c5b4e4,
            0xeaa59332796cacaa,
            0x2556dcca71547b6f,
            0xea3327c570f27ab4,
            0x155cc1c816521a33,
            0x2313d147aab33cc6,
            0xfb1590386d33a565,
        ],
    ),
    (
        "four_way/false",
        [
            0x850f0b3fbe365c95,
            0x81fd1b8e62ad56bb,
            0x8ac53c6ba6dd075e,
            0xece044d7a88d611c,
            0x103ed96be67bbff1,
            0xb311f81520ab1af5,
            0xc8beb73411be13a5,
        ],
    ),
    (
        "y_20_branches_first/false",
        [
            0x1e68ff330a41c58b,
            0x74a79ba1d6fdedd8,
            0xfedf5f7663f2638d,
            0x96cc7b667e914f37,
            0xe494f4a5898e1f22,
            0x7ec69ee4eee3f48c,
            0x9725604cfab7adf6,
        ],
    ),
    (
        "y_20/false",
        [
            0x425f0d125f9b7dbb,
            0xc7933936143db0e0,
            0x0081d7361ff12349,
            0xd82266b4da9e5282,
            0x221480be674b64ea,
            0xc889bc0bc742adc2,
            0xa457990adc45ad15,
        ],
    ),
    (
        "y_25_branches_first/false",
        [
            0xbeeb05a742d4f8f8,
            0x282e103ed99a4f5b,
            0xe4c667d40f4b3c30,
            0x24a44ef9407877a5,
            0x4457e088c638cb0b,
            0xfa55fa98a3a6e567,
            0x78db169a50b708c3,
        ],
    ),
    (
        "y_25/false",
        [
            0x7586ef04e5c471b4,
            0x2ec884961b098bcf,
            0x2658fc21c04f8df4,
            0xba044029a045fd5d,
            0xae255e7362eecf3b,
            0x18c615ac70cb6648,
            0x64d35c494e6f6044,
        ],
    ),
    (
        "y_40/false",
        [
            0xc83128d5952df257,
            0x1d03762f1a671388,
            0x282bbc68e8e7ad2b,
            0xad63f7f1593603b5,
            0xf0388e0e3ce5f496,
            0xc85311b4b1aab0eb,
            0x3161711cb13362af,
        ],
    ),
    (
        "y_60/false",
        [
            0x01d509f68254e2b8,
            0x01427ffc4fa2c246,
            0x2108b450ccc98488,
            0x3fe50df3a6307e89,
            0x7ed3e0dca7d2a43b,
            0xab0261a3404bb9f7,
            0xe7896921ffe72b4d,
        ],
    ),
    (
        "bend_45/false",
        [
            0xb88d17b42c676003,
            0x3a577c404c347ce3,
            0xd79b65b1ddcd55c9,
            0xfddf8fc2f6ef4a62,
            0xf9267f3f02d4c4b3,
            0xd871d3bb94a3a3a6,
            0xdd8f05166b87ade5,
        ],
    ),
    (
        "terminal/false",
        [
            0x6b7bd88ed8a11be9,
            0x6e499489d98fa6de,
            0x59279120e0cdaf7d,
            0xb96e6cea75dbcffc,
            0xf2239cf5d62985d9,
            0x0b6d18ff2de9b42d,
            0x8292e983a4c7fb22,
        ],
    ),
    (
        "t_mixed_4lane_through/false",
        [
            0x69ec1d926e2fab81,
            0x310b648bbc0c9ec5,
            0x8e9b1f1be0bee144,
            0x20f976b81d10ea38,
            0xfe2190175fb72367,
            0x680bee0c2370a0ce,
            0x8af7b8a873ca4337,
        ],
    ),
    (
        "t_footpath_beside_arm/false",
        [
            0xe3e793a6fbf853ac,
            0x2a2622e3a42761bb,
            0x1f9eafee9c31ca22,
            0xe3991366a27ca971,
            0xb09bfa361cf50d50,
            0xbc9b98558f967e6b,
            0x0848084502c37798,
        ],
    ),
    (
        "t/true",
        [
            0x1d5236a85de519af,
            0x4d8afac48d4addcb,
            0x2556dcca71547b6f,
            0x68be2334fc2dcb85,
            0x7d17ebd2eb1d4290,
            0x50e5500d153ee991,
            0x8331bbcc5c55dc79,
        ],
    ),
    (
        "four_way/true",
        [
            0x698973a1a14ad504,
            0x36c174ab2e5dda55,
            0x8ac53c6ba6dd075e,
            0x5b2a846762312aec,
            0x1dbba6de5d86d52c,
            0x8c1991cd2ae0a772,
            0x907c3621104c46c0,
        ],
    ),
    (
        "y_20_branches_first/true",
        [
            0xa21dcfe833bc2732,
            0x9bb49aa7392cee87,
            0xfedf5f7663f2638d,
            0x4b299c0fe0bba22c,
            0x0476e18956c0e97e,
            0x085985ae74ee492e,
            0x6342ae094b139fa8,
        ],
    ),
    (
        "y_20/true",
        [
            0x62dfeeeafd279af6,
            0x18fedddd7d2efdcf,
            0x0081d7361ff12349,
            0x8be715e6f6d1ecb5,
            0x481b34ca2dc12b26,
            0x720796ec2628237c,
            0xe71ed57c8c2bd71c,
        ],
    ),
    (
        "y_25_branches_first/true",
        [
            0x5b2f83b7160fb005,
            0x84fa53ea9874f26c,
            0xe4c667d40f4b3c30,
            0x4beb5047005c06d3,
            0xe602d6fcb2697afb,
            0x0445831a87ae9bfc,
            0xd05715560825ff26,
        ],
    ),
    (
        "y_25/true",
        [
            0x6440065d42adc225,
            0x4089a2be5faed3f0,
            0x2658fc21c04f8df4,
            0xbc8070b044c62967,
            0x3c723debc83e2c43,
            0x91eec2527e22125b,
            0x7baae88208de649a,
        ],
    ),
    (
        "y_40/true",
        [
            0xfc8b967f3232544c,
            0xd39ec94d45f80e3c,
            0x282bbc68e8e7ad2b,
            0x080ec28656b99e1e,
            0x824f97979e946455,
            0x53d086b8174d3f6e,
            0xdf862fa6fe400439,
        ],
    ),
    (
        "y_60/true",
        [
            0x81d404eae29f900f,
            0xecb6a10cddcfc295,
            0x2108b450ccc98488,
            0x4143d766d4116cc7,
            0x20ca54eeb7b3178b,
            0xa508b33ca096df1d,
            0xb5f0f49085add5b0,
        ],
    ),
    (
        "bend_45/true",
        [
            0x41aecf338202d2c1,
            0x50793cad12ed9ee0,
            0xd79b65b1ddcd55c9,
            0x1359ebb2cc719572,
            0x8691a2bb843fef86,
            0xea69aa8745589465,
            0x1e39f5a4cd64d35b,
        ],
    ),
    (
        "terminal/true",
        [
            0xd3fcc22c55cd6213,
            0x486e3a56967b7242,
            0x59279120e0cdaf7d,
            0x0f27885ce74a324f,
            0xbf7c62528d903251,
            0xc58826f4521a77e5,
            0xd18d2f4616bb1393,
        ],
    ),
    (
        "t_mixed_4lane_through/true",
        [
            0x3b016bc99c423e1c,
            0xb1c30ff5102e843e,
            0x8e9b1f1be0bee144,
            0x4d102f11daa7c1b7,
            0x035f60fcc4889b6a,
            0xc21091934d200091,
            0x31a8d633c7855c02,
        ],
    ),
    (
        "t_footpath_beside_arm/true",
        [
            0x7ef4ad521e84ba2e,
            0xafdd049bd21bf7db,
            0x1f9eafee9c31ca22,
            0x28baf4625af94532,
            0x58916e6d803934cb,
            0xb658f5cdfede0540,
            0xcf2485cce16f5462,
        ],
    ),
];
