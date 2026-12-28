// SPDX-License-Identifier: GPL-3.0-or-later

//! Gravel roads (`ROAD-148`, round G1) on a city: a gravel stroke builds the 40 km/h street it is
//! but for its flag, cost, paint and level section (`road_gravel_level`), routes compare its speed
//! and nothing else, Road Properties turns a street to gravel and back beside a house, and what
//! the plain-only rule and the Zebra tool refuse.

use super::road_crosswalks::{
    arm_towards, fully_emitted_chunks, live_arms, products, published_chunks,
};
use super::road_in_place::{edit, house_fronting};
use super::*;
use crate::nodes::sim::core::road_commit::RoadCommitRequest;
use crate::nodes::sim::core::street_scene::{place_explicit, register_entries};
use crate::assets::test_pack::town_entries;
use crate::nodes::sim::road_tool::intent::type_spec;
use crate::simulation::buildings::allocator::edging::{self, mouths::MouthKind};
use crate::simulation::buildings::allocator::parcel_slot_tests::left_behind;
use crate::simulation::network::graph::{MedianStyle, RoadMedian, RoadParking, SidewalkSides};
use crate::simulation::network::pockets::PocketRequest;
use crate::simulation::network::road_edit::RoadProfile;
use crate::simulation::network::road_types::{BUILTIN_ROAD_TYPES, RoadAttributes, RoadType};
use crate::simulation::network::roadbed::{EdgeEnd, PieceId, ground_seat_m};
use crate::simulation::network::types::TransitFlags;
use crate::simulation::terrain::graded::GroundClass;
use godot::prelude::Vector2;

const MEDIAN: RoadMedian = RoadMedian {
    style: MedianStyle::Painted,
    width_m: 1.5,
};
const PARKED: RoadParking = RoadParking {
    left: false,
    right: true,
};

// What a stroke of the built-in type `id` sets.
pub(super) fn attributes_of(id: &str) -> RoadAttributes {
    let ty = (BUILTIN_ROAD_TYPES.iter())
        .find(|ty| ty.id == id)
        .expect("a built-in type");
    type_spec(&RoadType::from_builtin(ty))
        .expect("usable")
        .attributes
}

pub(super) fn gravel() -> RoadAttributes {
    attributes_of("builtin:gravel")
}

// One 1 + 1 stroke through `points` (x, z) as the road tool commits it: `""`, or the refusal.
pub(super) fn draw(
    core: &mut SimCore,
    points: &[(f32, f32)],
    (median, parking): (Option<RoadMedian>, RoadParking),
    attributes: RoadAttributes,
) -> String {
    core.precompute_road_mesh_data();
    let outcome = core.commit_road(
        RoadCommitRequest {
            points: (points.iter())
                .map(|&(x, z)| Vector3::new(x, core.heightmap.sample_height_world(x, z), z))
                .collect(),
            fwd_lanes: 1,
            bkw_lanes: 1,
            snap_to_existing_roads: true,
            profile: RoadProfile::FollowGround,
            median,
            parking,
            attributes,
            preview: None,
        },
        std::time::Instant::now(),
        Default::default(),
    );
    outcome.rejection_reason
}

pub(super) fn plain(core: &mut SimCore, points: &[(f32, f32)], attributes: RoadAttributes) {
    assert_eq!(
        draw(core, points, (None, RoadParking::NONE), attributes),
        ""
    );
}

// A T of `attributes` (a through road split by its side road) that runs on east as a 2-Lane Road.
// Returns the core, the T and its side and west arms.
fn t_of(attributes: RoadAttributes) -> (SimCore, u32, usize, usize) {
    let mut core = test_core();
    lay_t(&mut core, attributes);
    let paved = attributes_of("builtin:road_2l");
    plain(&mut core, &[(200.0, 0.0), (400.0, 0.0)], paved);
    arms_of_t(core)
}

// The T alone.
fn lay_t(core: &mut SimCore, attributes: RoadAttributes) {
    core.treasury.balance = 1.0e7;
    core.benchmark_mode = false;
    plain(core, &[(-200.0, 0.0), (200.0, 0.0)], attributes);
    plain(core, &[(0.0, 0.0), (0.0, 150.0)], attributes);
}

fn arms_of_t(mut core: SimCore) -> (SimCore, u32, usize, usize) {
    core.precompute_road_mesh_data();
    let node = (0..core.region_graph.node_count() as u32)
        .find(|&node| live_arms(&core, node).len() == 3)
        .expect("the T");
    let side = arm_towards(&core, node, Vector3::new(0.0, 0.0, 150.0));
    let west = arm_towards(&core, node, Vector3::new(-200.0, 0.0, 0.0));
    (core, node, side, west)
}

// Every field of every edge but `gravel`, as text.
fn edges_but_gravel(core: &SimCore) -> Vec<String> {
    (core.region_graph.edges().iter())
        .map(|e| {
            format!(
                "{:?} {:?} {:?}",
                (
                    e.start_node,
                    e.end_node,
                    e.deleted,
                    e.primary_type,
                    e.allowed_types,
                    e.class
                ),
                (
                    e.fwd_lanes,
                    e.bkw_lanes,
                    e.width,
                    e.speed_limit,
                    e.base_cost,
                    e.physical_length
                ),
                (
                    (e.start_clip, e.end_clip, &e.geometry, &e.physical_geometry),
                    (
                        e.no_building_spawn,
                        e.no_street_lights,
                        e.vehicle_frontage_access
                    ),
                    (
                        e.median,
                        e.parking,
                        e.pocket,
                        e.sidewalks,
                        e.sidewalk_widths,
                        e.roundabout
                    ),
                )
            )
        })
        .collect()
}

// The clips, profiles, lanes, walking lanes and crossings of `products`, without its first six
// lines (crossings, signs, lights and the vertex layers), for roads whose carriageway lies flat at
// 0: the places on a street's pavement, a kerb step up, are given at the carriageway's height.
fn lanes_of(products: &str) -> String {
    let text = products.lines().skip(6).collect::<Vec<_>>().join("\n");
    let text = to_the_millimetre(&text).replace("y: 0.120", "y: 0.000");
    let mut lines: Vec<_> = text.lines().collect();
    lines.sort_unstable();
    lines.join("\n")
}

// `text` with every decimal number at three places: the two roads' heights come from the ground
// less another seat, so they differ by rounding.
fn to_the_millimetre(text: &str) -> String {
    let number = |c: char| c.is_ascii_digit() || matches!(c, '.' | '-' | 'e');
    let mut out = String::new();
    let mut rest = text;
    while !rest.is_empty() {
        let other = rest.find(number).unwrap_or(rest.len());
        let (skipped, tail) = rest.split_at(other);
        let (token, tail) = tail.split_at(tail.find(|c| !number(c)).unwrap_or(tail.len()));
        out += skipped;
        match token.parse::<f64>() {
            Ok(value) if token.contains(['.', 'e']) => {
                out += &format!("{:.3}", (value * 1000.0).round() / 1000.0 + 0.0);
            }
            _ => out += token,
        }
        rest = tail;
    }
    out
}

/// The rule in one comparison: the same T drawn of gravel and of a 40 km/h unlit street with the
/// same sidewalks, with the same house and parking lot beside it. The street's ground lies a kerb
/// step higher, so both carriageways lie at the same height. Graph, lanes, walking lanes,
/// crossings, parcels, zoning, buildings and routing are equal but for the flag, which the split
/// of the through road keeps; only the gravel has no paint, no crossing or speed sign, and it
/// costs a fifth.
#[test]
fn a_gravel_road_is_its_street_but_for_flag_cost_and_paint() {
    let of = |attributes: RoadAttributes| {
        let ground_m = ground_seat_m(attributes.gravel);
        let mut core = test_core();
        core.create_blank_world_internal(1024.0, 1024.0, 8.0, ground_m)
            .expect("a flat world");
        lay_t(&mut core, attributes);
        let (mut core, node, side, west) = arms_of_t(core);
        let spent = core.treasury.lifetime_build_cost;
        for edge in live_arms(&core, node) {
            assert_eq!(
                core.region_graph.edge(edge).gravel,
                attributes.gravel,
                "both halves"
            );
        }
        let (house, _) = house_fronting(&mut core, side, (12.0, 60.0));
        register_entries(&mut core, town_entries());
        let lot = place_explicit(
            &mut core,
            "parking:building.parking.small_lot",
            Vector2::new(-100.0, 20.0),
        )
        .expect("a placed building takes the road");
        assert_eq!(core.allocator.buildings[lot].edge_idx, west);
        assert_eq!(core.allocator.buildings[house].edge_idx, side);
        core.transit_network.install_pending_cch();
        let far = |edge: usize| {
            let edge = core.region_graph.edge(edge);
            let ends =
                [edge.start_node, edge.end_node].map(|n| core.region_graph.get_valid_node(n));
            if ends[0] == node { ends[1] } else { ends[0] }
        };
        let route = core.transit_network.cch_graph.find_path(
            far(side),
            far(west),
            usize::MAX,
            usize::MAX,
            &core.region_graph,
            TransitFlags::CAR,
        );
        let same = (
            to_the_millimetre(&edges_but_gravel(&core).join("\n")),
            lanes_of(&products(&mut core)),
            format!("{:?}", route.expect("a route")),
            format!("{:?}", left_behind(&mut core)),
        );
        // Paint and signs, with a 50 km/h street on from its east end: the limit changes there.
        let (mut core, ..) = t_of(attributes);
        let mesh = (core.transit_network)
            .try_generate_mesh_data(&core.region_graph, &core.heightmap)
            .expect("current roadbed");
        let west_of_paved = |x: f32| x < 199.0;
        let paint = (mesh.marking_vertices.iter())
            .filter(|v| west_of_paved(v.x))
            .count();
        // A vertex under a zebra holds its crossing's frame, its age and one third; a gravel
        // surface's metres have a zero there.
        let zebra = (mesh.road_vertices.iter().zip(&mesh.road_crossings))
            .filter(|(v, frame)| west_of_paved(v.x) && frame.z > 0.0)
            .count();
        let kinds: Vec<String> = (mesh.road_signs.iter())
            .filter(|sign| west_of_paved(sign.position.x))
            .map(|sign| format!("{:?}", sign.kind))
            .collect();
        let signs = ["Crossing", "Speed"]
            .map(|name| kinds.iter().filter(|kind| kind.contains(name)).count());
        (same, paint, zebra, signs, spent)
    };
    // The type's own 40 km/h, at which a 1 + 1 street has no lines either, and 60, where it has.
    let faster = RoadAttributes {
        speed_ms: RoadAttributes::new(60, SidewalkSides::BOTH, true).speed_ms,
        ..gravel()
    };
    for (attributes, lined) in [(gravel(), false), (faster, true)] {
        let street = of(attributes.on_gravel(false));
        let gravel = of(attributes);
        assert!(street.0.0 == gravel.0.0, "the graph");
        assert!(
            street.0.1 == gravel.0.1,
            "lanes, walking lanes and crossings"
        );
        assert_eq!(street.0.2, gravel.0.2, "the route");
        assert!(street.0.3 == gravel.0.3, "buildings, parcels and zoning");
        // paint, zebras and signs on the T, west of the paved continuation
        assert_eq!(street.1 > 0, lined);
        assert!(
            street.2 > 0 && street.3[0] > 0 && street.3[1] > 0,
            "{:?}",
            street.3
        );
        assert_eq!((gravel.1, gravel.2, gravel.3), (0, 0, [0, 0]));
        let ratio = gravel.4 / street.4;
        assert!((ratio - 0.2).abs() < 1.0e-3, "{} of {}", gravel.4, street.4);
    }
}

/// Routes read the speed alone: 400 m of gravel at 40 km/h against a street at 50 km/h round
/// three sides of a rectangle. 17 % shorter it loses, 23 % shorter it wins.
#[test]
fn a_gravel_way_wins_only_when_a_fifth_shorter() {
    for (depth, wins) in [(40.0, false), (60.0, true)] {
        let mut core = test_core();
        core.treasury.balance = 1.0e7;
        plain(&mut core, &[(0.0, 0.0), (400.0, 0.0)], gravel());
        let paved = attributes_of("builtin:road_2l");
        plain(&mut core, &[(0.0, 0.0), (0.0, depth)], paved);
        plain(&mut core, &[(400.0, 0.0), (400.0, depth)], paved);
        plain(&mut core, &[(0.0, depth), (400.0, depth)], paved);
        core.precompute_road_mesh_data();
        core.transit_network.install_pending_cch();
        let at = |x: f32| {
            (0..core.region_graph.node_count() as u32)
                .find(|&n| {
                    let pos = core.region_graph.node(n).pos;
                    !live_arms(&core, n).is_empty() && pos.x == x && pos.z == 0.0
                })
                .expect("a corner")
        };
        let (_, metres, _) = (core.transit_network.cch_graph)
            .find_path(
                at(0.0),
                at(400.0),
                usize::MAX,
                usize::MAX,
                &core.region_graph,
                TransitFlags::CAR,
            )
            .expect("a route");
        let expected = if wins { 400.0 } else { 400.0 + 2.0 * depth };
        assert!((metres - expected).abs() < 1.0, "depth {depth}: {metres} m");
    }
}

/// Road Properties both ways beside a house: a 2-Lane Road to gravel (free, nothing refunded) and
/// back (the difference charged, 15 against 2.52 a metre). The house, its lot and the parcels stay
/// as they are, the publication is the full emission, each undo restores the road and the same
/// change made again gives the same road (road edits have no redo of their own).
#[test]
fn a_street_turns_to_gravel_and_back_beside_its_house() {
    let paved = attributes_of("builtin:road_2l");
    let (mut core, node, side, _) = t_of(paved);
    house_fronting(&mut core, side, (12.0, 60.0));
    core.finalize_network_render_products();
    let length = f64::from(core.region_graph.edge(side).physical_length);
    let land = |core: &mut SimCore| {
        core.adopt_book_and_seal_take();
        let buildings: Vec<String> = (core.allocator.buildings.iter())
            .map(|b| {
                format!(
                    "{:?}",
                    (b.edge_idx, b.side, b.parcel_id, b.center_x, b.center_y)
                )
            })
            .collect();
        let built: Vec<String> = (core.parcels.built().iter())
            .map(|(id, record)| format!("{id} {record:?}"))
            .collect();
        (buildings, built)
    };
    let change = |core: &mut SimCore, to: RoadAttributes, cost_per_m: f64| {
        let before = core.treasury.lifetime_build_cost;
        let verdict = core
            .preview_edge_cross_section_internal(side as i32, 1, 1, None, RoadParking::NONE, to)
            .expect("allowed");
        assert_eq!(verdict.buildings_removed, 0);
        assert!(verdict.take.built.is_empty());
        assert_eq!(edit(core, side, (1, 1, None), to), "");
        let after = core.treasury.lifetime_build_cost;
        assert_eq!(after, before + verdict.cost_delta, "the verdict's charge");
        let per_m = verdict.cost_delta / length;
        assert!((per_m - cost_per_m).abs() < 1.0e-3, "{per_m} a metre");
        core.finalize_network_render_products();
        let published = published_chunks(core);
        assert_eq!(fully_emitted_chunks(core), published);
        products(core)
    };
    let (street, homes) = (products(&mut core), land(&mut core));
    let crossing = core.has_crosswalk_internal(node, side as i32);

    let on_gravel = change(&mut core, gravel(), 0.0);
    assert!(core.region_graph.edge(side).gravel);
    assert_ne!(on_gravel, street, "its paint is gone");
    assert_eq!(land(&mut core), homes, "gravel moves no lot");
    assert_eq!(core.has_crosswalk_internal(node, side as i32), crossing);
    let back = change(&mut core, paved, 12.48);
    assert!(!core.region_graph.edge(side).gravel);
    assert!(back == street, "paved again it is the road it was");
    assert_eq!(land(&mut core), homes);

    assert!(core.undo_action_internal());
    assert!(products(&mut core) == on_gravel && core.region_graph.edge(side).gravel);
    assert!(core.undo_action_internal());
    assert!(products(&mut core) == street && !core.region_graph.edge(side).gravel);
    assert_eq!(land(&mut core), homes);
    assert!(
        change(&mut core, gravel(), 0.0) == on_gravel,
        "applied again"
    );
    assert_eq!(land(&mut core), homes);
}

// How full the gravel mouths of building `index` lie over the fringe of the road's edge at `p`:
// 0 where the road's own thinning is seen, 1 where the gravel is full to the edge.
fn mouth_at(core: &SimCore, index: usize, p: Vector2) -> f32 {
    let id = core.allocator.building_handles.handle(index).to_bits();
    (core.lot_mouths(id).iter())
        .filter_map(|piece| {
            let [a, b] = piece.line.map(|p| Vector2::new(p[0], p[2]));
            let t = (p - a).dot(b - a) / (b - a).length_squared();
            let on = (0.0..=1.0).contains(&t) && p.distance_to(a + (b - a) * t) < 0.01;
            let ends = piece.fades.map(|fades| if fades { 0.0 } else { 1.0 });
            on.then(|| ends[0] + (ends[1] - ends[0]) * t)
        })
        .fold(0.0, f32::max)
}

// Every published row of a mouth of `kind`, as bits.
fn mouth_rows(core: &mut SimCore, kind: MouthKind) -> Vec<Vec<u32>> {
    core.finalize_network_render_products();
    core.publish_pending_building_site_changes();
    core.prepare_site_queries();
    while core.lot_edges.has_dirty() {
        core.build_lot_edges();
    }
    (core.lot_edges.publication().chunks.values())
        .flat_map(|chunk| chunk.rows())
        .collect::<Vec<f32>>()
        .chunks(edging::STRIDE)
        .filter(|row| row[15] == kind.code())
        .map(|row| row.iter().map(|value| value.to_bits()).collect())
        .collect()
}

/// The grass fringe of a gravel road, and of a street's sidewalk (`RENDER-106`), stays off a
/// house's paving: where the drawn ground just outside the road's edge is paved the road's surface
/// is full, a metre beside it the fringe is the road's own. The mouths come with the house, are the
/// same after a load, turn into the other surface's when the road is paved or laid with gravel,
/// come back with the undo, and go with the house.
#[test]
fn the_fringe_stays_off_the_paving_a_house_draws() {
    let street = attributes_of("builtin:road_2l");
    the_fringe_stays_off([gravel(), street], [MouthKind::Gravel, MouthKind::Sidewalk]);
    the_fringe_stays_off([street, gravel()], [MouthKind::Sidewalk, MouthKind::Gravel]);
}

fn the_fringe_stays_off([laid, other]: [RoadAttributes; 2], [kind, other_kind]: [MouthKind; 2]) {
    let (mut core, _, side, _) = t_of(laid);
    assert!(mouth_rows(&mut core, kind).is_empty());
    let (house, _) = house_fronting(&mut core, side, (12.0, 60.0));
    let rows = mouth_rows(&mut core, kind);
    assert!(!rows.is_empty(), "a mouth on the {kind:?}");

    // Along the side road's edge towards the house, 5 cm outside it.
    let edge_x = core.region_graph.edge(side).width * 0.5 + 2.0;
    let paved: Vec<(f32, bool)> = core.with_graded_surface(|surface, scratch| {
        (0..400)
            .map(|step| 40.0 + step as f32 * 0.1)
            .map(|z| {
                let class = surface.mask_at(f64::from(edge_x + 0.05), f64::from(z), scratch);
                (z, matches!(class, GroundClass::Paved(_)))
            })
            .collect()
    });
    let (mut full, mut own) = (0, 0);
    for &(z, is_paved) in &paved {
        let at = mouth_at(&core, house, Vector2::new(edge_x, z));
        let near = |reach: f32| paved.iter().any(|&(other, p)| p && (other - z).abs() < reach);
        if is_paved {
            assert!(at > 0.99, "a fringe before the paving at {z}: {at}");
            full += 1;
        } else if !near(1.0) {
            assert_eq!(at, 0.0, "no fringe at {z}");
            own += 1;
        }
    }
    assert!(full >= 5 && own >= 100, "{full} paved, {own} not");

    let path = temp_save_path("gravel-mouths");
    core.save_game_settled_at(path.to_str().unwrap(), None, 0)
        .unwrap();
    core.load_game_internal(path.to_str().unwrap()).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(mouth_rows(&mut core, kind), rows, "a load plans the same mouths");

    assert_eq!(edit(&mut core, side, (1, 1, None), other), "");
    assert!(mouth_rows(&mut core, kind).is_empty(), "no {kind:?} is left");
    assert_eq!(mouth_rows(&mut core, other_kind).len(), rows.len());
    assert!(core.undo_action_internal());
    assert_eq!(mouth_rows(&mut core, kind), rows, "the undo plans the same mouths");
    assert!(mouth_rows(&mut core, other_kind).is_empty());

    assert!(core.bulldoze_building(house));
    assert!(mouth_rows(&mut core, kind).is_empty(), "the fringe is back");
}

/// `gravel_plain_only` at the stroke, the in-place change and the pocket edit; the ring keeps its
/// own rule; and the Zebra tool refuses a new crossing on gravel, on hover and click alike, but
/// takes an existing one off.
#[test]
fn a_gravel_road_stays_plain() {
    let one_side = RoadAttributes {
        sidewalks: SidewalkSides::RIGHT,
        ..gravel()
    };
    let refused = [
        ((Some(MEDIAN), RoadParking::NONE), gravel()),
        ((None, PARKED), gravel()),
        ((None, RoadParking::NONE), one_side),
    ];
    let (mut core, node, side, west) = t_of(gravel());
    for ((median, parking), attributes) in refused {
        let edges = core.region_graph.edge_count();
        let stroke = [(-200.0, -100.0), (200.0, -100.0)];
        assert_eq!(
            draw(&mut core, &stroke, (median, parking), attributes),
            "gravel_plain_only"
        );
        assert_eq!(core.region_graph.edge_count(), edges);
        // the same section on asphalt is allowed
        let paved = attributes.on_gravel(false);
        let verdict = |core: &mut SimCore, attributes| {
            core.preview_edge_cross_section_internal(side as i32, 1, 1, median, parking, attributes)
                .map(|_| ())
                .map_err(|refusal| refusal.reason)
        };
        assert_eq!(
            verdict(&mut core, attributes),
            Err("gravel_plain_only".to_string())
        );
        assert_eq!(verdict(&mut core, paved), Ok(()));
    }
    let edge = core.region_graph.edge(west);
    let end = if core.region_graph.get_valid_node(edge.end_node) == node {
        EdgeEnd::End
    } else {
        EdgeEnd::Start
    };
    let depth = core.undo_stack.len();
    for (left, right) in [(true, false), (false, true)] {
        let request = PocketRequest {
            edge: west,
            end,
            left,
            right,
            body_m: 30.0,
        };
        assert_eq!(
            core.preview_road_pocket_internal(request)
                .err()
                .map(|refusal| refusal.reason)
                .as_deref(),
            Some("gravel_plain_only")
        );
        assert!(!core.set_road_pocket_internal(request));
    }
    // A ring edge has one sidewalk: the rule leaves it to its own (`ROAD-149`).
    let mut ring = core.region_graph.edge(west).clone();
    ring.set_sidewalks(SidewalkSides::RIGHT);
    assert_eq!(ring.validate_gravel(), Err("gravel_plain_only"));
    ring.roundabout = Some(crate::simulation::network::graph::RoundaboutRing {
        centre: Vector2::ZERO,
        radius_m: 13.25,
    });
    assert_eq!(ring.validate_gravel(), Ok(()));

    let point = Vector3::new(-100.0, 0.0, 0.0);
    let preview = core.road_edit_site().preview_zebra(point);
    assert_eq!(preview.rejection.expect("refused").reason, "zebra_gravel");
    assert_eq!(core.edit_zebra(point).unwrap_err().reason, "zebra_gravel");
    assert_eq!(core.undo_stack.len(), depth);
    // The T's crossing over the side arm is walked, unpainted, and comes off.
    assert!(core.has_crosswalk_internal(node, side as i32));
    let mut middle = None;
    (core.transit_network.roadbed).for_each_crossing(&core.region_graph, node, |arm, kerbs| {
        if arm.edge == side {
            middle = Some((kerbs[0] + kerbs[1]) * 0.5);
        }
    });
    let middle = middle.expect("the side arm's crossing");
    let preview = core.road_edit_site().preview_zebra(middle);
    assert!(preview.removing && preview.rejection.is_none());
    core.edit_zebra(middle)
        .expect("an existing crossing comes off");
    assert!(!core.has_crosswalk_internal(node, side as i32));
}

#[test]
fn ditch_ground_survives_paving_undo_and_load() {
    let (mut core, _, _, west) = t_of(gravel());
    let section = |core: &SimCore| {
        core.with_graded_surface(|surface, scratch| {
            [-8., -7., -6., 6., 7., 8.].map(|z| {
                surface.ground_height_at(-100., z, scratch) - surface.base_height_at(-100., z, scratch)
            })
        })
    };
    let original = section(&core);
    assert!(original[1] < -0.5 && original[4] < -0.5, "{original:?}");
    let street = attributes_of("builtin:road_2l");
    assert_eq!(edit(&mut core, west, (1, 1, None), street), "");
    core.finalize_network_render_products();
    assert!(section(&core)[1] > -0.1);
    assert!(core.undo_action_internal());
    core.finalize_network_render_products();
    assert_eq!(section(&core), original);
    let path = temp_save_path("ditch-ground");
    core.save_game_settled_at(path.to_str().unwrap(), None, 0).unwrap();
    let mut loaded = test_core();
    loaded.load_game_internal(path.to_str().unwrap()).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(section(&loaded), original);
}

#[test]
fn ditch_stops_along_an_occupied_frontage() {
    let (mut core, _, side, _) = t_of(gravel());
    let drop_at = |core: &SimCore, x| {
        core.with_graded_surface(|surface, scratch| {
            surface.base_height_at(x, 60., scratch) - surface.ground_height_at(x, 60., scratch)
        })
    };
    assert!(drop_at(&core, 7.) > 0.5);
    house_fronting(&mut core, side, (12.0, 60.0));
    mouth_rows(&mut core, MouthKind::Gravel);
    assert!(drop_at(&core, 7.) < 0.1);
    assert!(drop_at(&core, -7.) > 0.5);
}

/// A step sounds of gravel on a gravel road and where only gravel meets, not on a street.
#[test]
fn the_roadbed_tells_gravel_from_paving() {
    for (attributes, expected) in [(gravel(), true), (attributes_of("builtin:road_2l"), false)] {
        let (core, node, side, west) = t_of(attributes);
        for piece in [PieceId::Span(side), PieceId::Span(west), PieceId::Node(node)] {
            assert_eq!(core.transit_network.roadbed.is_gravel(piece), expected, "{piece:?}");
        }
    }
}
