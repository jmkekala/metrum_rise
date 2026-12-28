// SPDX-License-Identifier: GPL-3.0-or-later

//! Road edits in place over zoned land (`ZONE-10`, round RZ10a): a widening, a turn pocket and a
//! roundabout (its island included) take the zoned land their pieces newly cover as a road
//! stroke does, demolishing the buildings on the lots and erasing the covered cells' paint, and
//! re-lay the free paint of the region they regenerate (`ZONE-14`); the reverse edit covers
//! nothing; plotted land (a field, an extraction area, a placed building's
//! lot) refuses each of them with nothing changed. Their undo gives the road and the paint back,
//! not the buildings, and is refused whole while the paint's land is held. Each verdict (the
//! roundabout hover on the road tool's context, the windows') shows what its commit takes (round
//! RZ10b), and the other graph edits take land by the same rule (a bridge brought to the ground).

use super::*;
use crate::nodes::sim::core::tests::road_crosswalks_fixtures::arm_towards;
use crate::simulation::network::graph::RoadParking;
use crate::simulation::network::pockets::PocketRequest;
use crate::simulation::network::road_types::RoadAttributes;
use crate::simulation::network::roadbed::EdgeEnd;
use crate::simulation::network::roundabouts::{RoundaboutRequest, RoundaboutSite};

// [`t_with_houses`] on parcels (`street_with_parcel_houses`, `PARCEL-12` round p12-P1-7).
fn t_with_parcel_houses() -> (SimCore, u32) {
    t_on(street_with_parcel_houses())
}

// The T on a street with houses, `street_with_houses`'s or another of its form.
fn t_on((mut core, _): (SimCore, Vec<usize>)) -> (SimCore, u32) {
    assert_eq!(commit(&mut core, &SIDE), "");
    core.adopt_book_and_seal_take();
    let node = core
        .region_graph
        .find_node_within(Vector3::ZERO, 1.0)
        .expect("the T's junction");
    (core, node)
}

// The street's arm of the T towards -x.
fn west_arm(core: &SimCore, node: u32) -> usize {
    arm_towards(core, node, Vector3::new(-150.0, 0.0, 0.0))
}

// One of the three edits under test, applied to the T: whether it was applied.
#[derive(Clone, Copy, Debug)]
enum Edit {
    // The west arm from 1+1 to 2+2 lanes.
    Widen,
    // A 40 m left pocket on the west arm at the junction, for the left turn into the side
    // street: it widens towards -z, the houses' side.
    Pocket,
    // A one-lane ring of 60 m in place of the junction.
    Ring,
}

const EDITS: [Edit; 3] = [Edit::Widen, Edit::Pocket, Edit::Ring];

impl Edit {
    fn apply(self, core: &mut SimCore, node: u32) -> bool {
        match self {
            Self::Widen => widen(core, west_arm(core, node), 2),
            Self::Pocket => core.set_road_pocket_internal(pocket(core, node, true)),
            Self::Ring => core.place_roundabout_internal(ring(node)),
        }
    }

}

// Sets `edge`'s lanes to `lanes` each way, keeping its attributes.
fn widen(core: &mut SimCore, edge: usize, lanes: u8) -> bool {
    let attributes = RoadAttributes::of_edge(core.region_graph.edge(edge));
    core.set_edge_cross_section_internal(edge as i32, lanes, lanes, None, RoadParking::NONE, attributes)
}

// The west arm's 40 m left pocket at the junction (`on`), or none.
fn pocket(core: &SimCore, node: u32, on: bool) -> PocketRequest {
    let edge = west_arm(core, node);
    let end = if core.region_graph.get_valid_node(core.region_graph.edge(edge).end_node) == node {
        EdgeEnd::End
    } else {
        EdgeEnd::Start
    };
    PocketRequest {
        edge,
        end,
        left: on,
        right: false,
        body_m: 40.0,
    }
}

fn ring(node: u32) -> RoundaboutRequest {
    RoundaboutRequest {
        site: RoundaboutSite::Junction(node),
        diameter_m: 60.0,
    }
}

// The graph's live records, for the determinism digest.
fn graph_digest(core: &SimCore) -> u64 {
    let edges: Vec<_> = core
        .region_graph
        .edges()
        .iter()
        .filter(|edge| !edge.deleted)
        .map(|edge| {
            let points: Vec<_> = edge
                .physical_geometry
                .iter()
                .map(|p| [p.x.to_bits(), p.z.to_bits()])
                .collect();
            (edge.start_node, edge.end_node, edge.width.to_bits(), points)
        })
        .collect();
    crate::debug::work::debug_hash(&edges)
}

// Test 1, plotted land: a field or an extraction area where each edit's pieces (or the ring's
// island) would newly reach refuses it with the stroke's reason, and the edit changes nothing.
#[test]
fn plotted_land_refuses_each_in_place_edit() {
    // Each edit's polygon on land it newly covers: beside the widened west arm far from the
    // houses, beside the pocket, on the ring's island across the street from the side street.
    let polygon = |edit: Edit| {
        let [x0, z0, x1, z1] = match edit {
            Edit::Widen => [-120.0, -8.0, -100.0, -6.0],
            Edit::Pocket => [-30.0, -8.0, -20.0, -6.0],
            Edit::Ring => [10.0, 10.0, 14.0, 14.0],
        };
        [
            Vector2::new(x0, z0),
            Vector2::new(x1, z0),
            Vector2::new(x1, z1),
            Vector2::new(x0, z1),
        ]
    };
    for edit in EDITS {
        for (kind, reason) in [("field", "field_overlap"), ("extraction", "extraction_area_overlap")] {
            let (mut core, node) = t_with_parcel_houses();
            let owner = core.allocator.buildings.len();
            match kind {
                "field" => core.allocator.field_clearance_mut().set(owner, &polygon(edit)),
                _ => core.allocator.extraction_clearance_mut().set(owner, &polygon(edit)),
            }
            let state = (parcel_land_state(&mut core), graph_digest(&core));
            assert!(!edit.apply(&mut core, node), "{edit:?} over a {kind}");
            let rejection = core.last_road_rejection.take();
            if !matches!(edit, Edit::Widen) {
                assert_eq!(rejection.map(|r| r.reason).as_deref(), Some(reason), "{edit:?}");
            }
            assert_eq!(
                (parcel_land_state(&mut core), graph_digest(&core)),
                state,
                "{edit:?} over a {kind}"
            );
        }
    }
}


// The bridge edge of a free bridge drawn over the houses' lots at `x` (`bridge_at`).
fn bridge_over_houses(core: &mut SimCore, x: f32) -> usize {
    use crate::simulation::network::types::EdgeClass;
    assert_eq!(commit(core, &super::bridge_at(x)), "");
    core.adopt_book_and_seal_take();
    (0..core.region_graph.edge_count())
        .find(|&edge| {
            let edge = core.region_graph.edge(edge);
            !edge.deleted && edge.class == EdgeClass::Bridge
        })
        .expect("the stroke is a bridge")
}

// A plotted reservation refuses the other edits as it refuses the four (`ZONE-10`): a field
// under the bridge refuses the class change that would bring the deck down on it, with nothing
// changed.
#[test]
fn a_field_refuses_a_bridge_brought_to_the_ground() {
    use crate::simulation::network::types::EdgeClass;
    let (mut core, houses) = street_with_parcel_houses();
    let x = core.allocator.buildings[houses[houses.len() / 2]].center_x;
    let bridge = bridge_over_houses(&mut core, x);
    let owner = core.allocator.buildings.len();
    let field = [
        Vector2::new(x - 1.0, -40.0),
        Vector2::new(x + 1.0, -40.0),
        Vector2::new(x + 1.0, -38.0),
        Vector2::new(x - 1.0, -38.0),
    ];
    core.allocator.field_clearance_mut().set(owner, &field);
    let state = (parcel_land_state(&mut core), graph_digest(&core));
    core.set_edge_class_internal(bridge as i32, 0);
    assert_eq!(core.region_graph.edge(bridge).class, EdgeClass::Bridge);
    let reason = core.last_road_rejection.take().map(|r| r.reason);
    assert_eq!(reason.as_deref(), Some("field_overlap"));
    assert_eq!((parcel_land_state(&mut core), graph_digest(&core)), state);
}

// The T with the frozen test pack's houses (`TOOLS-57` TP2) grown on built parcels after it, on
// the south curb of both arms of the street from the side street's corners to x -60 and 60, a
// family of two in each: houses stand at the junction, in a ring's reach (grown before the side
// street, as `t_with_parcel_houses`'s are, those nearest it go with it and the ring takes none).
fn t_with_frozen_parcel_houses() -> (SimCore, u32) {
    let (core, _) = street_registered(|_| {}, |core| {
        register_frozen_houses(core);
    });
    let (mut core, node) = t_on((core, Vec::new()));
    let west = west_arm(&core, node);
    let east = arm_towards(&core, node, Vector3::new(150.0, 0.0, 0.0));
    // each stretch from its far end: a point by the corner lies nearer the side street's curb
    for (arm, xs) in [(west, [-60.0, -8.0]), (east, [60.0, 8.0])] {
        for house in grow_on_parcels(&mut core, arm, -1.0, xs) {
            move_in(&mut core, house);
        }
    }
    (core, node)
}

// The Godot road edit demolition test's fixture (`godot/tests/road_edit_demolition_test.gd`,
// PLAN-RZ 10.5 test 9): the T with houses on built parcels (`t_with_frozen_parcel_houses`,
// `PARCEL-12` round DF), saved to `METRUM_ROAD_EDIT_DEMOLITION_FIXTURE`, and beside it,
// in `<save>.json`, the junction and a point on its west arm, by position (a save compacts the
// ids). The ring and the widening each take houses on built parcels here, the widening's undone
// with the road.
#[test]
#[ignore = "writes the Godot road edit demolition test's fixture"]
fn record_road_edit_demolition_fixture() {
    let path = std::env::var("METRUM_ROAD_EDIT_DEMOLITION_FIXTURE")
        .expect("METRUM_ROAD_EDIT_DEMOLITION_FIXTURE: path of the fixture save to write");
    let (mut core, node) = t_with_frozen_parcel_houses();
    let ring_take = core.preview_roundabout_internal(ring(node)).expect("the ring").take;
    let west = west_arm(&core, node);
    let attributes = RoadAttributes::of_edge(core.region_graph.edge(west));
    let widening = core
        .preview_edge_cross_section_internal(west as i32, 2, 2, None, RoadParking::NONE, attributes)
        .expect("the widening");
    assert!(
        !ring_take.built.is_empty() && !widening.take.built.is_empty(),
        "each edit takes houses on built parcels: ring {:?}, widening {:?}",
        ring_take.built,
        widening.take.built
    );
    assert!(!widening.demolition_permanent, "the widening's demolition is undone with the road");
    let junction = core.region_graph.node(node).pos;
    core.save_game_settled_at(&path, None, 0).unwrap();
    let spec = serde_json::json!({
        "junction": [junction.x, junction.y, junction.z],
        "west_point": [-60.0, 0.0, 0.0],
        "ring_diameter_m": ring(node).diameter_m,
    });
    std::fs::write(format!("{path}.json"), spec.to_string()).unwrap();
    eprintln!(
        "ROAD_EDIT_DEMOLITION_FIXTURE {}",
        serde_json::json!({"path": path, "ring": ring_take.buildings.len(),
            "widening": widening.buildings_removed})
    );
}
