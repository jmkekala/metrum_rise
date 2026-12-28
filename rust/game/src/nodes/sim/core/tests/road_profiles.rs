// SPDX-License-Identifier: GPL-3.0-or-later

//! `ROAD-112` round H: the stroke profile field and the automatic bridge/tunnel segmentation of a
//! draft through the existing preparation, validation and batch commit. Today's strokes keep
//! their products through the field (digests recorded from the branch point's binary), raised
//! ends give the inferred bridge, and a draft with a bridge and a tunnel commits as one undo
//! group.

use super::road_tunnels_fixtures::{THROUGH_HILL, cone_hill_core, hill_core};
use super::*;
use crate::nodes::sim::core::RoadEditPlan;
use crate::nodes::sim::core::road_commit::RoadCommitRequest;
use crate::nodes::sim::road_tool::height::{DraftSection, draft_batch, segment_draft};
use crate::simulation::network::road_edit::RoadProfile;
use crate::simulation::network::types::EdgeClass;

const SECTION: DraftSection = DraftSection {
    fwd_lanes: 1,
    bkw_lanes: 1,
    snap_to_existing_roads: true,
    median: None,
    parking: crate::simulation::network::graph::RoadParking::NONE,
    attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
};

// A 256 m world, flat at height 0, with no roads.
fn flat_core() -> SimCore {
    let mut core = test_core();
    core.treasury.balance = 1.0e9;
    core.benchmark_mode = false;
    core.heightmap = TerrainSystem::with_chunking(257, 257, 1.0, 129, 0.0);
    core.transit_network = TransitNetwork::new_with_surface_chunk_span(64.0);
    core.precompute_road_mesh_data();
    core
}

fn request(core: &SimCore, points: &[Vector3], profile: RoadProfile) -> RoadPreviewRequest {
    RoadPreviewRequest {
        surface_generation: core.road_tool_surface_generation,
        points: points.to_vec(),
        fwd_lanes: SECTION.fwd_lanes,
        bkw_lanes: SECTION.bkw_lanes,
        snap_to_existing_roads: SECTION.snap_to_existing_roads,
        profile,
        median: None,
        parking: SECTION.parking,
        attributes: SECTION.attributes,
    }
}

fn request_to_commit(points: &[Vector3], profile: RoadProfile) -> RoadCommitRequest {
    RoadCommitRequest {
        points: points.to_vec(),
        fwd_lanes: SECTION.fwd_lanes,
        bkw_lanes: SECTION.bkw_lanes,
        snap_to_existing_roads: SECTION.snap_to_existing_roads,
        profile,
        median: None,
        parking: SECTION.parking,
        attributes: SECTION.attributes,
        preview: None,
    }
}

fn commit(core: &mut SimCore, points: &[Vector3], profile: RoadProfile) -> bool {
    core.commit_road(
        request_to_commit(points, profile),
        std::time::Instant::now(),
        Default::default(),
    )
    .committed
}

// FNV-1a over 32-bit words: a digest both binaries compute alike.
#[derive(Default)]
struct Digest(u64);

impl Digest {
    fn word(&mut self, word: u32) {
        for byte in word.to_le_bytes() {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }

    fn points(&mut self, points: &[Vector3]) {
        self.word(points.len() as u32);
        for point in points {
            for value in [point.x, point.y, point.z] {
                self.word(value.to_bits());
            }
        }
    }

    fn plan(&mut self, plan: &RoadEditPlan) {
        let prepared = plan.prepared();
        self.points(&prepared.points);
        self.word(prepared.class as u32);
        self.word(u32::from(prepared.elevated_ends[0]) | u32::from(prepared.elevated_ends[1]) << 1);
        self.word(u32::from(plan.validation().is_valid));
        for byte in plan.validation().invalid_reason.bytes() {
            self.word(u32::from(byte));
        }
    }

    // Every live edge of the graph in id order: class and both profiles.
    fn graph(&mut self, core: &SimCore) {
        for (id, edge) in core.region_graph.edges().iter().enumerate() {
            if edge.deleted {
                continue;
            }
            self.word(id as u32);
            self.word(edge.class as u32);
            self.points(&edge.geometry);
            self.points(&edge.physical_geometry);
        }
    }
}

// The plan of a stroke drawn as `points` with both ends raised the same height above flat
// ground: in the branch, the draft's grade line segmented into strokes (one bridge) and planned
// with their profile; the branch point inferred the bridge from the follow-ground solve.
fn raised_plans(core: &SimCore, points: &[Vector3]) -> Vec<RoadEditPlan> {
    let path: Vec<_> = points.iter().map(|p| Vector3::new(p.x, 0.0, p.z)).collect();
    let heights = [points[0].y, points[points.len() - 1].y];
    let strokes = segment_draft(
        &path,
        heights,
        SECTION,
        &core.heightmap,
        &core.region_graph,
        &core.transit_network.roadbed,
        &core.watermap,
    )
    .unwrap();
    strokes
        .iter()
        .map(|stroke| {
            RoadEditPlan::compile(
                core,
                request(core, &stroke.points, stroke.profile),
            )
        })
        .collect()
}

const RAISED: [f32; 2] = [2.5, 5.0];

fn raised_stroke(raise: f32) -> [Vector3; 2] {
    [
        Vector3::new(-50.0, raise, 0.0),
        Vector3::new(50.0, raise, 0.0),
    ]
}

// The follow-ground strokes, including a curve over the hill's flank and one ending on it.
fn follow_ground_strokes() -> Vec<Vec<Vector3>> {
    vec![
        THROUGH_HILL.to_vec(),
        (0..=12)
            .map(|step| {
                let angle = step as f32 * 0.25;
                Vector3::new(60.0 * angle.cos(), 0.0, 60.0 * angle.sin())
            })
            .collect(),
        vec![
            Vector3::new(-110.0, 0.0, 70.0),
            Vector3::new(10.0, 0.0, 20.0),
        ],
    ]
}

// Products of today's strokes through the profile field: follow-ground plans and commits (or
// refusals) on a 1:4 hill, raised ends on flat ground, and the tunnel fixtures. The digests were recorded by
// running this test's twin on the branch point (`dev` cd49a275), which drew the same strokes
// with the tunnel flag and inferred the bridges from the follow-ground solve.
#[test]
fn todays_strokes_keep_the_branch_points_products() {
    let mut follow = Digest::default();
    let mut core = cone_hill_core(100.0, 0.25);
    for (index, stroke) in follow_ground_strokes().into_iter().enumerate() {
        follow.plan(&RoadEditPlan::compile(
            &core,
            request(&core, &stroke, RoadProfile::FollowGround),
        ));
        let committed = commit(&mut core, &stroke, RoadProfile::FollowGround);
        follow.word(u32::from(committed));
        if index == 1 {
            assert!(committed, "the arc joins both points on the through road");
            let straight_run: f32 = core
                .region_graph
                .edges()
                .iter()
                .filter(|edge| !edge.deleted && edge.geometry.iter().all(|p| p.z.abs() < 0.1))
                .map(|edge| (edge.geometry[0].x - edge.geometry.last().unwrap().x).abs())
                .sum();
            assert!(
                (straight_run - 200.0).abs() < 0.1,
                "the full through road survives"
            );
        }
    }
    follow.graph(&core);

    let mut raised = Digest::default();
    for raise in RAISED {
        let mut core = flat_core();
        let stroke = raised_stroke(raise);
        let plans = raised_plans(&core, &stroke);
        assert_eq!(plans.len(), 1, "one bridge");
        assert_eq!(plans[0].profile(), RoadProfile::Bridge);
        assert_eq!(plans[0].request().points, stroke, "the draft's own points");
        raised.plan(&plans[0]);
        let batch = draft_batch(
            vec![crate::nodes::sim::road_tool::height::DraftStroke {
                points: stroke.to_vec(),
                profile: RoadProfile::Bridge,
            }],
            SECTION,
        );
        assert!(
            core.commit_road_batch(batch, std::time::Instant::now(), Default::default())
                .outcome
                .committed
        );
        raised.graph(&core);
    }

    let mut tunnels = Digest::default();
    for mut core in [hill_core(80.0), cone_hill_core(100.0, 0.25)] {
        tunnels.plan(&RoadEditPlan::compile(
            &core,
            request(&core, &THROUGH_HILL, RoadProfile::Tunnel),
        ));
        assert!(commit(&mut core, &THROUGH_HILL, RoadProfile::Tunnel));
        tunnels.graph(&core);
    }
    assert_eq!(
        [follow.0, raised.0, tunnels.0],
        BRANCH_POINT_DIGESTS,
        "follow-ground, raised, tunnel"
    );
}

// Recorded on `dev` cd49a275 (see the test above). The follow-ground digest re-recorded by
// `ROAD-118` round JS4a: the arc's end stands 8.5 m beside the through-hill road, its cap on that
// road's side, and now runs on to it as a T. Re-recorded by round JS5a: the drawn end stays and
// the lead-in runs on from it to the road (JS4a moved the end there). Re-recorded when heights
// became metres (grid alignment A1): the hill's samples and the brush arithmetic are metres, so
// the bits move; against the control the plans, commits and counts are equal and every height is
// within 1.4e-5 m. The follow-ground digest re-recorded by `TERRAIN-77` (a road on the ground lays
// its carriageway a kerb step below it): against the control (`dev` c4befeac9) every node, control
// and physical height is the control's less 0.12 m within 1e-5 m and every roadbed vertex the
// same, but 89 vertex coordinates on the hill's flank within 2e-6 m; the raised and tunnel digests
// held. ROAD-147 keeps the through road and the arc where the arc joins it twice.
const BRANCH_POINT_DIGESTS: [u64; 3] = [
    0x0026_79df_c1c2_86af,
    0x6d30_1655_d3ee_62e0,
    0x32c0_e185_fa25_f9d8,
];

// Raised ends: the bridge the follow-ground solve infers, the same points, class, ends and
// validation through the segmented draft's explicit bridge, its required clearance apart.
#[test]
fn raised_ends_give_the_inferred_bridge() {
    let core = flat_core();
    for raise in RAISED {
        let stroke = raised_stroke(raise);
        let inferred =
            RoadEditPlan::compile(&core, request(&core, &stroke, RoadProfile::FollowGround));
        let plans = raised_plans(&core, &stroke);
        assert_eq!(plans.len(), 1);
        let (a, b) = (inferred.prepared(), plans[0].prepared());
        assert_eq!(a.class, EdgeClass::Bridge);
        assert_eq!(
            (&a.points, a.class, a.elevated_ends),
            (&b.points, b.class, b.elevated_ends)
        );
        // The explicit bridge takes the ground-transition rule (`ROAD-143`), which records its
        // least clearance and the seat under the ground as required; the inferred bridge of two
        // points records neither.
        let mut explicit = plans[0].validation().clone();
        assert_eq!(explicit.clearance_m, raise);
        assert!(explicit.required_clearance_m < 0.0);
        explicit.clearance_m = inferred.validation().clearance_m;
        explicit.required_clearance_m = inferred.validation().required_clearance_m;
        assert_eq!(
            format!("{:?}", inferred.validation()),
            format!("{explicit:?}")
        );
    }
}

// The ground of `cone_hill_core(40, 0.5)` (a hill 20 m high at the origin) with a valley 6 m deep
// across the draft between x = -100 and -60.
fn valley_and_hill_core() -> SimCore {
    let mut core = cone_hill_core(40.0, 0.5);
    for z in 0..257 {
        for x in 0..257 {
            let wx = x as f32 - 128.0;
            if (-100.0..=-60.0).contains(&wx) && (z as f32 - 128.0).abs() < 40.0 {
                let depth = 6.0 * ((wx + 100.0) * std::f32::consts::PI / 40.0).sin();
                core.heightmap
                    .set_height(x, z, -depth);
            }
        }
    }
    core.precompute_road_mesh_data();
    core
}

// `ROAD-143`: the graded ground over `x0..x1` by `z0..z1` on the 0.5 m lattice: the most any
// point outside a grounded road's footprint rises above the road over it (a deck the ground
// reaches; `metrum-game query ground`'s `above_road`, read through the queries), and the most the
// ground stands above the source terrain (fill).
fn graded_rise(core: &SimCore, [x0, z0, x1, z1]: [f32; 4]) -> (f64, f64) {
    use crate::simulation::terrain::graded::GroundClass;
    let (mut above_road, mut fill) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
    let steps = |from: f32, to: f32| {
        (0..=((to - from) * 2.0) as i32).map(move |i| f64::from(from) + f64::from(i) * 0.5)
    };
    for z in steps(z0, z1) {
        for x in steps(x0, x1) {
            let (ground, base, mask) = core.with_graded_surface(|surface, scratch| {
                (
                    surface.ground_height_at(x, z, scratch),
                    surface.base_height_at(x, z, scratch),
                    surface.mask_at(x, z, scratch),
                )
            });
            fill = fill.max(ground - base);
            let road = core
                .transit_network
                .roadbed
                .exposed_height_at(x as f32, z as f32);
            if let Some(road) = road.filter(|_| mask != GroundClass::Road) {
                above_road = above_road.max(ground - f64::from(road));
            }
        }
    }
    (above_road, fill)
}

// `ROAD-143` (plan bar 2): the joints of a committed draft along x, each one node met by its two
// strokes' edges.
fn assert_one_node_per_joint(
    core: &SimCore,
    strokes: &[crate::nodes::sim::road_tool::height::DraftStroke],
) {
    for pair in strokes.windows(2) {
        let joint = pair[0].points[pair[0].points.len() - 1];
        let nodes: Vec<_> = (0..core.region_graph.node_count() as u32)
            .filter(|&node| {
                let pos = core.region_graph.node(node).pos;
                (pos.x - joint.x).hypot(pos.z - joint.z) < 0.01
                    && core
                        .region_graph
                        .node_adjacency(node)
                        .iter()
                        .any(|&edge| !core.region_graph.edge(edge).deleted)
            })
            .collect();
        assert_eq!(nodes.len(), 1, "joint {joint:?}: {nodes:?}");
        let live = core
            .region_graph
            .node_adjacency(nodes[0])
            .iter()
            .filter(|&&edge| !core.region_graph.edge(edge).deleted)
            .count();
        assert_eq!(live, 2, "joint {joint:?}");
    }
}

// A level draft at the ground's height over the valley and through the hill: held ground, a
// bridge between its 1.0 m points (`ROAD-143`), held ground on fill up to it, a tunnel and held
// ground, committed as one batch; no graded ground reaches the deck, the bridge's held approaches
// stand on fill, each joint is one node, and one undo takes back all of it. (With snapping off
// the held stroke after the bridge is refused `bridge_too_low` at their shared joint, by reading
// also on dev: `ROAD-144`.)
#[test]
fn a_draft_with_a_bridge_then_a_tunnel_commits_as_one_undo_group() {
    let mut core = valley_and_hill_core();
    let path = [
        Vector3::new(-120.0, 0.0, 0.0),
        Vector3::new(110.0, 0.0, 0.0),
    ];
    let strokes = segment_draft(
        &path,
        [0.0, 0.0],
        SECTION,
        &core.heightmap,
        &core.region_graph,
        &core.transit_network.roadbed,
        &core.watermap,
    )
    .unwrap();
    let profiles: Vec<_> = strokes.iter().map(|stroke| stroke.profile).collect();
    assert_eq!(
        profiles,
        [
            RoadProfile::HeldGround,
            RoadProfile::Bridge,
            RoadProfile::HeldGround,
            RoadProfile::Tunnel,
            RoadProfile::HeldGround,
        ]
    );
    for pair in strokes.windows(2) {
        assert_eq!(pair[0].points.last(), pair[1].points.first());
    }
    // The bridge ends where the valley's side is 1.0 m under the grade line (6 sin = 1).
    let one_metre = -100.0 + 40.0 / std::f32::consts::PI * (1.0_f32 / 6.0).asin();
    assert!(
        (strokes[1].points[0].x - one_metre).abs() < 1.0,
        "{:?}",
        strokes[1].points[0]
    );
    let outcome = core.commit_road_batch(
        draft_batch(strokes.clone(), SECTION),
        std::time::Instant::now(),
        Default::default(),
    );
    assert!(
        outcome.outcome.committed,
        "{} ({}) at stroke {:?}",
        outcome.outcome.rejection, outcome.outcome.rejection_reason, outcome.refused_stroke
    );
    let live = |class: EdgeClass| {
        core.region_graph
            .edges()
            .iter()
            .filter(|edge| !edge.deleted && edge.class == class)
            .count()
    };
    assert_eq!(live(EdgeClass::Bridge), 1);
    assert_eq!(live(EdgeClass::Tunnel), 1);
    // The joints stand at the grade line's height: the ground under them.
    for edge in core
        .region_graph
        .edges()
        .iter()
        .filter(|edge| !edge.deleted)
    {
        for end in [edge.geometry[0], edge.geometry[edge.geometry.len() - 1]] {
            assert!(end.y.abs() < 1.0e-3, "{end:?}");
        }
    }
    assert_one_node_per_joint(&core, &strokes);
    core.precompute_road_mesh_data();
    // No graded point stands above the deck or road over it; the ground under the bridge's held
    // approaches is raised to them (fill up to about 1 m).
    let (above_road, _) = graded_rise(&core, [-120.0, -15.0, -30.0, 15.0]);
    assert!(above_road <= 0.0, "ground {above_road} m above a road");
    let (_, fill) = graded_rise(&core, [-63.0, -15.0, -60.0, 15.0]);
    assert!(fill > 0.5, "fill {fill} m under the approach");
    assert!(core.undo_action_internal());
    assert!(core.region_graph.edges().iter().all(|edge| edge.deleted));
}

// `ROAD-143` (plan bar 2, D4, D7): a level draft 0.5 m above a pond 0.3 m deep between x = -18
// and 18 m, its bed 0.8 m under the deck: the wet knots span, so the bridge runs between the last
// dry knots (-20 and 20 m), holding every wet knot, and commits; the explicit bridge's middle
// clears its bed by less than the inferred bridge's 1.0 m, which the ground-transition rule
// accepts. Its held approaches, 0.5 m up on the shore, are fill.
#[test]
fn a_low_deck_over_water_spans_it_and_commits() {
    let mut core = flat_core();
    let mut water = crate::simulation::water::WaterSystem::with_chunking(257, 257, 1.0, 129);
    let mut depth = vec![0.0; 257 * 257];
    for z in 98..=158 {
        for x in 110..=146 {
            core.heightmap.set_height(x, z, -0.3);
            depth[x + z * 257] = 0.3;
        }
    }
    water.replace_baseline_depth_from_dense(&depth).unwrap();
    core.watermap = water;
    core.precompute_road_mesh_data();
    let path = [Vector3::new(-60.0, 0.0, 0.0), Vector3::new(60.0, 0.0, 0.0)];
    let strokes = segment_draft(
        &path,
        [0.5, 0.5],
        SECTION,
        &core.heightmap,
        &core.region_graph,
        &core.transit_network.roadbed,
        &core.watermap,
    )
    .unwrap();
    let profiles: Vec<_> = strokes.iter().map(|stroke| stroke.profile).collect();
    assert_eq!(
        profiles,
        [
            RoadProfile::HeldGround,
            RoadProfile::Bridge,
            RoadProfile::HeldGround
        ]
    );
    let bridge = &strokes[1].points;
    assert!((bridge[0].x + 20.0).abs() < 1e-3, "{bridge:?}");
    assert!(
        (bridge[bridge.len() - 1].x - 20.0).abs() < 1e-3,
        "{bridge:?}"
    );
    assert_eq!(
        commit_draft(&mut core, &path, [0.5, 0.5]),
        [
            RoadProfile::HeldGround,
            RoadProfile::Bridge,
            RoadProfile::HeldGround
        ]
    );
    assert_eq!(live_edges(&core, EdgeClass::Bridge), 1);
    assert_one_node_per_joint(&core, &strokes);
}

// `ROAD-145` (`ROAD-143` plan bar 4 as reworded: the bridge ends at the larger of its 1 m point and
// the junction's landing): drafts ramping down onto the middle of a road on flat ground, the
// ramp two lanes with sidewalks. Each segments into a bridge and held ground and commits as one
// batch; the held ground joins the road at a junction; the bridge ends at the larger of its
// 1.0 m point and the landing the committed junction's mouth gives (`d = m / (1 - g / 0.33)` on
// level ground, no nearer than the mouth and the joint's 3 m reserve), to within a knot; and the
// fill's profile stays within the 1:3 maximum past the mouth. At 10 % onto two lanes each way
// with parking (the 19 m road) the bridge ends about 23 m out, 2.3 m up; at 2.5 % (a ramp the
// branch committed before) it ends at its 1.0 m point, 44.8 m out.
#[test]
fn ramps_onto_roads_land_where_the_junction_fits() {
    use crate::simulation::network::grade::ROAD_GRADE_MAX;
    use crate::simulation::network::graph::RoadParking;
    use crate::simulation::network::road_edit::DraftGround;
    use crate::simulation::network::roadbed::joint_reserve_m;
    let cases: [(i32, bool, f32); 8] = [
        (1, false, 0.06),
        (1, false, 0.10),
        (2, true, 0.10),
        (2, true, 0.025),
        (3, true, 0.06),
        (3, true, 0.10),
        (4, false, 0.06),
        (4, false, 0.10),
    ];
    for (lanes, parked, grade) in cases {
        let name = format!(
            "{lanes}+{lanes}{} at {grade}",
            if parked { "p" } else { "" }
        );
        let mut core = flat_core();
        let road = RoadCommitRequest {
            points: vec![
                Vector3::new(0.0, 0.0, -100.0),
                Vector3::new(0.0, 0.0, 100.0),
            ],
            fwd_lanes: lanes,
            bkw_lanes: lanes,
            parking: RoadParking {
                left: parked,
                right: parked,
            },
            ..request_to_commit(&[], RoadProfile::FollowGround)
        };
        let committed = core.commit_road(road, std::time::Instant::now(), Default::default());
        assert!(
            committed.committed,
            "{name}: {}",
            committed.rejection_reason
        );
        core.precompute_road_mesh_data();
        let road_m =
            DraftGround::new(&core.heightmap, &core.transit_network.roadbed).height_at(0.0, 0.0);
        let path = [Vector3::new(-120.0, 0.0, 0.0), Vector3::new(0.0, 0.0, 0.0)];
        let heights = [road_m + 120.0 * grade, road_m];
        let strokes = segment_draft(
            &path,
            heights,
            SECTION,
            &core.heightmap,
            &core.region_graph,
            &core.transit_network.roadbed,
            &core.watermap,
        )
        .unwrap();
        let joint = strokes[0].points[strokes[0].points.len() - 1];
        assert_eq!(
            commit_draft(&mut core, &path, heights),
            [RoadProfile::Bridge, RoadProfile::HeldGround],
            "{name}"
        );
        // The fill's junction on the road: the road's two halves and the fill.
        let graph = &core.region_graph;
        let node = graph
            .find_node_within(Vector3::new(0.0, road_m, 0.0), 0.5)
            .expect("a node at the ramp's end");
        let live: Vec<usize> = graph
            .node_adjacency(node)
            .iter()
            .copied()
            .filter(|&edge| !graph.edge(edge).deleted)
            .collect();
        assert_eq!(live.len(), 3, "{name}");
        let fill = live
            .iter()
            .copied()
            .find(|&edge| graph.edge(edge).geometry.iter().any(|point| point.x < -1.0))
            .expect("the fill");
        let fill = graph.edge(fill);
        assert_eq!(fill.class, EdgeClass::Standard, "{name}");
        let mouth_m = if graph.get_valid_node(fill.end_node) == node {
            fill.end_clip
        } else {
            fill.start_clip
        };
        // On level ground the mouth stands at the road's height.
        let landing_m =
            (mouth_m / (1.0 - grade / 0.33)).max(mouth_m + joint_reserve_m(fill) as f32);
        let one_metre_m = (1.0 - road_m) / grade;
        let d_m = -joint.x;
        assert!(d_m >= landing_m - 1e-3, "{name}: {d_m} under {landing_m}");
        if landing_m > one_metre_m {
            assert!(d_m - landing_m <= 4.0, "{name}: {d_m} against {landing_m}");
        } else {
            assert!(
                d_m - one_metre_m <= 4.0,
                "{name}: {d_m} against {one_metre_m}"
            );
        }
        // No step over the 1:3 maximum on the fill, past its mouth and everywhere.
        for pair in fill.physical_geometry.windows(2) {
            let run_m = (pair[1].x - pair[0].x).hypot(pair[1].z - pair[0].z);
            if run_m > 1e-3 {
                let step = (pair[1].y - pair[0].y).abs() / run_m;
                assert!(step <= ROAD_GRADE_MAX + 1e-4, "{name}: {step} at {pair:?}");
            }
        }
        assert_eq!(live_edges(&core, EdgeClass::Bridge), 1, "{name}");
    }
}

// `ROAD-145`: the probe round's case for the debug assertion "an asphalt triangle meets two
// crossings" (`render/road/crosswalks.rs`): a bridge drawn as its own stroke down to 30 m from
// the centre of a road two lanes each way with parking, then held ground on to the road at 4 %,
// committed as one batch and its pieces meshed. Before the structure joint's reserve the T kept
// half the fill (15 m, its corner below the full radius) and a fan triangle of its core spanned
// the road arms' two crossings (as on dev; the same T beside a plain occupied joint still does,
// `ROAD-146`); now the T has its full corner and the meshing passes.
#[test]
fn a_drawn_bridge_then_fill_onto_a_wide_road_meshes() {
    use crate::nodes::sim::road_tool::height::DraftStroke;
    use crate::simulation::network::graph::RoadParking;
    use crate::simulation::network::road_edit::DraftGround;
    let mut core = flat_core();
    let road = RoadCommitRequest {
        points: vec![
            Vector3::new(0.0, 0.0, -100.0),
            Vector3::new(0.0, 0.0, 100.0),
        ],
        fwd_lanes: 2,
        bkw_lanes: 2,
        parking: RoadParking {
            left: true,
            right: true,
        },
        ..request_to_commit(&[], RoadProfile::FollowGround)
    };
    assert!(
        core.commit_road(road, std::time::Instant::now(), Default::default())
            .committed
    );
    core.precompute_road_mesh_data();
    let road_m =
        DraftGround::new(&core.heightmap, &core.transit_network.roadbed).height_at(0.0, 0.0);
    let y = |x: f32| road_m - 0.04 * x;
    let strokes = vec![
        DraftStroke {
            points: vec![
                Vector3::new(-120.0, y(-120.0), 0.0),
                Vector3::new(-30.0, y(-30.0), 0.0),
            ],
            profile: RoadProfile::Bridge,
        },
        DraftStroke {
            points: vec![
                Vector3::new(-30.0, y(-30.0), 0.0),
                Vector3::new(0.0, road_m, 0.0),
            ],
            profile: RoadProfile::HeldGround,
        },
    ];
    let outcome = core.commit_road_batch(
        draft_batch(strokes, SECTION),
        std::time::Instant::now(),
        Default::default(),
    );
    assert!(
        outcome.outcome.committed,
        "{}",
        outcome.outcome.rejection_reason
    );
    core.precompute_road_mesh_data();
}

// `ROAD-145` (a), the affected set: a junction whose arm runs to a structure joint reserves only
// the joint's 3 m, so every edit that makes, unmakes or changes such a joint lays the junction
// one hop beyond it out again. A T on a two-lane road (its corner's full radius needs a 10 m
// mouth) with a stub west to a road end. With a 12 m stub, a level bridge drawn on straight from
// the stub's end makes a joint: the budget falls from 11 to 9 m and the corner shrinks. With an
// 18 m stub (budget 15 m, the full radius), the bridge made a standard road (a plain joint takes
// half the stub, 9 m) and a bridge again, then widened to two lanes each way (a bend at the
// joint, half again). After each edit the stub's stored clip at the T is the T's layout of the
// graph as it stands (without the widening's second hop the T kept its 10 m clip).
#[test]
fn edits_at_a_structure_joint_lay_the_junction_beyond_out_again() {
    use crate::simulation::network::road_types::RoadAttributes;
    use crate::simulation::network::roadbed::{FarEnd, NodeArms, far_end_kind};
    // The core with the T and its stub of `stub_m`, the T's node and the stub's end's.
    let t_with_stub = |stub_m: f32| {
        let mut core = flat_core();
        let road = [
            Vector3::new(0.0, 0.0, -100.0),
            Vector3::new(0.0, 0.0, 100.0),
        ];
        assert!(commit(&mut core, &road, RoadProfile::FollowGround));
        let stub = [Vector3::new(-stub_m, 0.0, 0.0), Vector3::new(0.0, 0.0, 0.0)];
        assert!(commit(&mut core, &stub, RoadProfile::FollowGround));
        core.precompute_road_mesh_data();
        let node_at = |x: f32| {
            let graph = &core.region_graph;
            (0..graph.node_count() as u32)
                .find(|&node| {
                    let pos = graph.node(node).pos;
                    graph.get_valid_node(node) == node
                        && (pos.x - x).abs() < 0.01
                        && pos.z.abs() < 0.01
                        && graph
                            .node_adjacency(node)
                            .iter()
                            .any(|&edge| !graph.edge(edge).deleted)
                })
                .expect("a node")
        };
        let (t, joint) = (node_at(0.0), node_at(-stub_m));
        (core, t, joint)
    };
    // The stub's stored clip at the T and the T's layout's mouth for it as the graph stands.
    let clips = |core: &SimCore, t: u32, joint: u32| {
        let graph = &core.region_graph;
        let edge_idx = graph
            .node_adjacency(t)
            .iter()
            .copied()
            .find(|&edge| {
                let edge = graph.edge(edge);
                !edge.deleted
                    && [edge.start_node, edge.end_node]
                        .iter()
                        .any(|&end| graph.get_valid_node(end) == joint)
            })
            .expect("the stub");
        let edge = graph.edge(edge_idx);
        let stored = if graph.get_valid_node(edge.end_node) == t {
            edge.end_clip
        } else {
            edge.start_clip
        };
        let layout = NodeArms::collect(graph, t).unwrap().layout().unwrap();
        let fresh = layout
            .arms
            .iter()
            .find(|arm| arm.key.edge == edge_idx)
            .map(|arm| arm.mouth_station_m as f32)
            .unwrap();
        (edge_idx, stored, fresh)
    };
    // A level bridge on straight west from the stub's end, at the end's height.
    let draw_bridge = |core: &mut SimCore, joint: u32| {
        let end = core.region_graph.node(joint).pos;
        let bridge = [end, Vector3::new(end.x - 72.0, end.y, end.z)];
        assert!(commit(core, &bridge, RoadProfile::Bridge));
        core.precompute_road_mesh_data();
    };

    let (mut core, t, joint) = t_with_stub(12.0);
    let (_, alone, fresh) = clips(&core, t, joint);
    assert_eq!(
        (alone, fresh),
        (10.0, 10.0),
        "the full radius beside a road end"
    );
    draw_bridge(&mut core, joint);
    let (stub, at_joint, fresh) = clips(&core, t, joint);
    assert_eq!(
        far_end_kind(&core.region_graph, joint, stub, None),
        Some(FarEnd::StructureJoint)
    );
    assert_eq!(at_joint, fresh, "the bridge drawn");
    assert!(at_joint < alone, "{at_joint} against {alone}");

    let (mut core, t, joint) = t_with_stub(18.0);
    draw_bridge(&mut core, joint);
    let (_, at_joint, fresh) = clips(&core, t, joint);
    assert_eq!(
        (at_joint, fresh),
        (10.0, 10.0),
        "the full radius beside a joint"
    );
    let bridge = core
        .region_graph
        .edges()
        .iter()
        .position(|edge| !edge.deleted && edge.class == EdgeClass::Bridge)
        .expect("the bridge");
    for (class, what, mouth_m) in [(0, "made standard", 9.0), (1, "a bridge again", 10.0)] {
        assert!(core.set_edge_class_internal(bridge as i32, class), "{what}");
        core.precompute_road_mesh_data();
        let (_, stored, fresh) = clips(&core, t, joint);
        assert_eq!((stored, fresh), (mouth_m, mouth_m), "{what}");
    }
    let attributes = RoadAttributes::of_edge(core.region_graph.edge(bridge));
    assert!(core.set_edge_cross_section_internal(
        bridge as i32,
        2,
        2,
        None,
        Default::default(),
        attributes,
    ));
    core.precompute_road_mesh_data();
    let (_, stored, fresh) = clips(&core, t, joint);
    assert_eq!((stored, fresh), (9.0, 9.0), "widened");
}

// `ROAD-143` S3 (plan test 6, D8): a ramp from a bridge's elevated terminal 5 m up down to flat
// ground. Today's follow-ground stroke infers one bridge on the straight line between its ends;
// the road tool now grades the draft, which segments into a bridge down to its 1.0 m point and
// held ground on fill below it, every point on the same line. The batch commits, the ramp's first
// stroke joining the terminal.
#[test]
fn a_ramp_from_an_elevated_terminal_is_a_bridge_then_fill_on_todays_line() {
    let mut core = flat_core();
    let deck = [
        Vector3::new(-100.0, 5.0, 0.0),
        Vector3::new(-20.0, 5.0, 0.0),
    ];
    assert!(commit(&mut core, &deck, RoadProfile::FollowGround));
    assert_eq!(live_edges(&core, EdgeClass::Bridge), 1);
    core.precompute_road_mesh_data();
    let ramp = [Vector3::new(-20.0, 5.0, 0.0), Vector3::new(60.0, 0.0, 0.0)];
    let today = RoadEditPlan::compile(&core, request(&core, &ramp, RoadProfile::FollowGround));
    assert_eq!(
        today.prepared().class,
        EdgeClass::Bridge,
        "today's inferred ramp"
    );
    let line = |x: f32| 5.0 - 5.0 * (x + 20.0) / 80.0;
    for point in &today.prepared().points {
        assert!((point.y - line(point.x)).abs() < 1e-5, "{point:?}");
    }
    let path = ramp.map(|point| Vector3::new(point.x, 0.0, point.z));
    let strokes = segment_draft(
        &path,
        [5.0, 0.0],
        SECTION,
        &core.heightmap,
        &core.region_graph,
        &core.transit_network.roadbed,
        &core.watermap,
    )
    .unwrap();
    let profiles: Vec<_> = strokes.iter().map(|stroke| stroke.profile).collect();
    assert_eq!(profiles, [RoadProfile::Bridge, RoadProfile::HeldGround]);
    // The 1.0 m point: 4 / 5 of the way down.
    let joint = strokes[0].points[strokes[0].points.len() - 1];
    assert!((joint.x - 44.0).abs() < 1e-3, "{joint:?}");
    for point in strokes.iter().flat_map(|stroke| &stroke.points) {
        assert!((point.y - line(point.x)).abs() < 1e-5, "{point:?}");
    }
    assert_eq!(
        commit_draft(&mut core, &path, [5.0, 0.0]),
        [RoadProfile::Bridge, RoadProfile::HeldGround]
    );
    assert_eq!(live_edges(&core, EdgeClass::Bridge), 2);
    assert_one_node_per_joint(&core, &strokes);
}

// `ROAD-143` (the reported entrance road): a level draft over a bank falling 20 % across it,
// 1.12 m under the centreline at its middle, its high edge on the ground: no part of the section
// clears 1 m, so it is one held ground stroke on fill, committed as one standard edge, and no
// graded ground stands above the road.
#[test]
fn the_entrance_road_commits_as_one_ground_road() {
    let mut core = flat_core();
    for z in 0..257 {
        for x in 0..257 {
            let (wx, wz) = (x as f32 - 128.0, z as f32 - 128.0);
            let dip = 1.12 * (1.0 - wx.abs() / 100.0).max(0.0);
            core.heightmap.set_height(x, z, -dip + 0.2 * wz);
        }
    }
    core.precompute_road_mesh_data();
    let path = [Vector3::new(-100.0, 0.0, 0.0), Vector3::new(100.0, 0.0, 0.0)];
    assert_eq!(
        commit_draft(&mut core, &path, [0.0, 0.0]),
        [RoadProfile::HeldGround]
    );
    assert_eq!(live_edges(&core, EdgeClass::Standard), 1);
    assert_eq!(live_edges(&core, EdgeClass::Bridge), 0);
    let (above_road, _) = graded_rise(&core, [-100.0, -15.0, 100.0, 15.0]);
    assert!(above_road <= 0.0, "ground {above_road} m above the road");
}

// A draft 6 m under a ridge only 2 m wide across its section: no knot has bore cover (the
// shell's corners stand under open ground), and 6 m is deeper than a cut may go.
#[test]
fn a_deep_cut_without_bore_cover_is_refused() {
    let mut core = flat_core();
    // A ridge 6 m high along the draft from x = -10 to 10, 2 m wide across it.
    for z in 0..257 {
        for x in 0..257 {
            let (wx, wz) = (x as f32 - 128.0, z as f32 - 128.0);
            if wx.abs() <= 10.0 && wz.abs() <= 1.0 {
                core.heightmap
                    .set_height(x, z, 6.0);
            }
        }
    }
    core.precompute_road_mesh_data();
    let path = [Vector3::new(-40.0, 0.0, 0.0), Vector3::new(40.0, 0.0, 0.0)];
    let segmented = segment_draft(
        &path,
        [0.0, 0.0],
        SECTION,
        &core.heightmap,
        &core.region_graph,
        &core.transit_network.roadbed,
        &core.watermap,
    );
    assert_eq!(
        segmented,
        Err(crate::nodes::sim::road_tool::height::CUT_TOO_DEEP_REASON)
    );
}

// The portal rows' x of every published span piece of `core` (round I's flat-ground tunnels run
// along x), each checked to carry its collar (the headwall) and a lined bore beside it.
fn portal_rows_x(core: &SimCore) -> Vec<f64> {
    use crate::simulation::network::roadbed::PieceId;
    let roadbed = &core.transit_network.roadbed;
    let mut rows = Vec::new();
    for mesh in (0..core.region_graph.edge_count())
        .filter_map(|edge| roadbed.piece_mesh(PieceId::Span(edge)))
    {
        let before = rows.len();
        rows.extend(mesh.portal_rows().map(|row| row[0].x));
        if rows.len() > before {
            assert!(!mesh.collar_triangles().is_empty(), "a portal row without its collar");
            assert!(!mesh.lining_triangles().is_empty(), "a portal row without a lining");
        }
    }
    rows.sort_by(f64::total_cmp);
    rows
}

fn live_edges(core: &SimCore, class: EdgeClass) -> usize {
    core.region_graph
        .edges()
        .iter()
        .filter(|edge| !edge.deleted && edge.class == class)
        .count()
}

fn commit_draft(core: &mut SimCore, path: &[Vector3], heights: [f32; 2]) -> Vec<RoadProfile> {
    let strokes = segment_draft(
        path,
        heights,
        SECTION,
        &core.heightmap,
        &core.region_graph,
        &core.transit_network.roadbed,
        &core.watermap,
    )
    .unwrap();
    let profiles = strokes.iter().map(|stroke| stroke.profile).collect();
    let outcome = core.commit_road_batch(
        draft_batch(strokes, SECTION),
        std::time::Instant::now(),
        Default::default(),
    );
    assert!(
        outcome.outcome.committed,
        "{} ({}) at stroke {:?}: {:?}",
        outcome.outcome.rejection,
        outcome.outcome.rejection_reason,
        outcome.refused_stroke,
        core.last_road_rejection
            .as_ref()
            .map(|rejection| &rejection.detail)
    );
    core.precompute_road_mesh_data();
    profiles
}

// Round I, on flat ground (the user's question): a draft from the ground whose far end is
// lowered 10 m is one tunnel stroke, its approach a cut ramp from the start and its bore from
// the first lattice knot with the 5 m cover (x = -48, 52 m along at 10 %), the end buried.
// Committed as one batch it builds the approach, the bore and one portal row there. A second
// draft back up from the buried end to the ground mirrors it: a second bore and portal, and one
// undo takes back only that draft.
#[test]
fn a_lowered_draft_on_flat_ground_ramps_through_a_portal() {
    let mut core = flat_core();
    let down = [Vector3::new(-100.0, 0.0, 0.0), Vector3::new(0.0, 0.0, 0.0)];
    assert_eq!(
        commit_draft(&mut core, &down, [0.0, -10.0]),
        [RoadProfile::Tunnel]
    );
    assert_eq!(live_edges(&core, EdgeClass::Tunnel), 1);
    assert!(live_edges(&core, EdgeClass::Standard) >= 1, "the approach");
    let rows = portal_rows_x(&core);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert!((rows[0] + 48.0).abs() <= 4.0, "portal at {rows:?}");

    let up = [Vector3::new(0.0, -10.0, 0.0), Vector3::new(100.0, 0.0, 0.0)];
    assert_eq!(
        commit_draft(&mut core, &up, [-10.0, 0.0]),
        [RoadProfile::Tunnel]
    );
    assert_eq!(live_edges(&core, EdgeClass::Tunnel), 2);
    let rows = portal_rows_x(&core);
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert!((rows[1] - 48.0).abs() <= 4.0, "portal at {rows:?}");
    assert!(core.undo_action_internal());
    assert_eq!(live_edges(&core, EdgeClass::Tunnel), 1);
}

// `ROAD-143` cost (plan bar 7): `segment_draft` on a 200 m draft with a 19 m section and a 2 km
// draft with a 30 m one, over rolling ground 2.2 km square, its grade line raised 1.2 m at the
// ends (fill and bridges both); a kerbed grass median widens two- and three-lane roads to the
// section. `SEGMENT_DRAFT` prints each case's section width, knots, strokes and the median and
// max of 51 runs, milliseconds. `ROAD-145`: then the 200 m draft with the 19 m section as a ramp
// at 10 % onto the middle of a road of two lanes each way with parking, its landing read from
// the fill's junction, and the same ramp ending 40 m short of the road (no landing): their
// difference is the landing probe's cost.
#[test]
#[ignore = "release ROAD-143 segmentation cost; builds a 2.2 km world outside timing"]
fn benchmark_segment_draft() {
    use crate::simulation::network::graph::{MedianStyle, RoadMedian};
    use crate::simulation::network::roadbed::preview_candidate_roadbed_half_width_m;
    let mut core = test_core();
    let side = 2177;
    core.heightmap = TerrainSystem::with_chunking(side, side, 1.0, 129, 0.0);
    for z in 0..side {
        for x in 0..side {
            let (wx, wz) = (x as f32, z as f32);
            let height =
                2.0 * (wx * 0.031).sin() + 1.5 * (wz * 0.017).cos() + 0.8 * (wx * 0.11).sin();
            core.heightmap.set_height(x, z, height);
        }
    }
    for (length_m, width_m, lanes) in [(200.0_f32, 19.0_f32, 2), (2000.0, 30.0, 3)] {
        let path = [
            Vector3::new(-length_m * 0.5, 0.0, 3.0),
            Vector3::new(length_m * 0.5, 0.0, -3.0),
        ];
        // As `segment_draft` reads it: the wider of the ground and bridge roadbeds.
        let half_width = |median| {
            [EdgeClass::Standard, EdgeClass::Bridge]
                .map(|class| {
                    preview_candidate_roadbed_half_width_m(
                        &path,
                        class,
                        lanes,
                        lanes,
                        median,
                        SECTION.parking,
                        SECTION.attributes,
                    )
                })
                .into_iter()
                .fold(0.0, f32::max)
        };
        let median = RoadMedian {
            style: MedianStyle::KerbedGrass,
            width_m: (width_m - 2.0 * half_width(None)).clamp(2.0, 12.0),
        };
        let section = DraftSection {
            fwd_lanes: i32::from(lanes),
            bkw_lanes: i32::from(lanes),
            median: Some(median),
            ..SECTION
        };
        let ground = |point: Vector3| core.heightmap.sample_height_world(point.x, point.z);
        let heights = [ground(path[0]) + 1.2, ground(path[1]) + 1.2];
        let segment = || {
            segment_draft(
                &path,
                heights,
                section,
                &core.heightmap,
                &core.region_graph,
                &core.transit_network.roadbed,
                &core.watermap,
            )
            .unwrap()
        };
        let strokes = segment();
        let mut samples: Vec<f64> = (0..51)
            .map(|_| {
                let start = std::time::Instant::now();
                std::hint::black_box(segment());
                start.elapsed().as_secs_f64() * 1e3
            })
            .collect();
        samples.sort_by(f64::total_cmp);
        eprintln!(
            "SEGMENT_DRAFT {}",
            serde_json::json!({"length_m": length_m,
                "section_m": 2.0 * half_width(Some(median)),
                "knots": (length_m / 4.0).ceil() + 1.0,
                "strokes": strokes.iter().map(|stroke| stroke.profile.code()).collect::<Vec<_>>(),
                "median_ms": samples[samples.len() / 2], "max_ms": samples[samples.len() - 1]})
        );
    }
    // As `flat_core` sets a world up for commits.
    core.treasury.balance = 1.0e9;
    core.benchmark_mode = false;
    core.transit_network = TransitNetwork::new_with_surface_chunk_span(64.0);
    core.precompute_road_mesh_data();
    let parking = crate::simulation::network::graph::RoadParking {
        left: true,
        right: true,
    };
    let road = RoadCommitRequest {
        points: vec![
            Vector3::new(0.0, 0.0, -150.0),
            Vector3::new(0.0, 0.0, 150.0),
        ],
        fwd_lanes: 2,
        bkw_lanes: 2,
        parking,
        ..request_to_commit(&[], RoadProfile::FollowGround)
    };
    let committed = core.commit_road(road, std::time::Instant::now(), Default::default());
    assert!(committed.committed, "{}", committed.rejection_reason);
    core.precompute_road_mesh_data();
    let path = [Vector3::new(-200.0, 0.0, 0.0), Vector3::new(0.0, 0.0, 0.0)];
    let section = DraftSection {
        fwd_lanes: 2,
        bkw_lanes: 2,
        parking,
        ..SECTION
    };
    let width_m = 2.0
        * [EdgeClass::Standard, EdgeClass::Bridge]
            .map(|class| {
                preview_candidate_roadbed_half_width_m(
                    &path,
                    class,
                    2,
                    2,
                    None,
                    parking,
                    SECTION.attributes,
                )
            })
            .into_iter()
            .fold(0.0, f32::max);
    let ground = crate::simulation::network::road_edit::DraftGround::new(
        &core.heightmap,
        &core.transit_network.roadbed,
    );
    for (case, short_m) in [("ramp_onto_road", 0.0_f32), ("ramp_short_of_road", 40.0)] {
        let path = [path[0], Vector3::new(-short_m, 0.0, 0.0)];
        let end_m = ground.height_at(path[1].x, path[1].z);
        let heights = [end_m + 0.1 * (200.0 - short_m), end_m];
        let segment = || {
            segment_draft(
                &path,
                heights,
                section,
                &core.heightmap,
                &core.region_graph,
                &core.transit_network.roadbed,
                &core.watermap,
            )
            .unwrap()
        };
        let strokes = segment();
        let mut samples: Vec<f64> = (0..51)
            .map(|_| {
                let start = std::time::Instant::now();
                std::hint::black_box(segment());
                start.elapsed().as_secs_f64() * 1e3
            })
            .collect();
        samples.sort_by(f64::total_cmp);
        let joint = strokes[0].points[strokes[0].points.len() - 1];
        eprintln!(
            "SEGMENT_DRAFT {}",
            serde_json::json!({"case": case, "length_m": 200.0 - short_m, "section_m": width_m,
                "strokes": strokes.iter().map(|stroke| stroke.profile.code()).collect::<Vec<_>>(),
                "bridge_end_from_end_m": path[1].x - joint.x,
                "median_ms": samples[samples.len() / 2], "max_ms": samples[samples.len() - 1]})
        );
    }
}
