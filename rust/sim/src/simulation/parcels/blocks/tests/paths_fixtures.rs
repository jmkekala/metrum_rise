// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `paths` that other test modules use too.

use crate::simulation::network::graph::SidewalkSides;
use crate::simulation::network::roadbed::fixtures::{FOOTPATH_M, converted_ring, point};
use crate::simulation::network::types::{EdgeClass, NodeType, TransitFlags, TransitType};
use crate::simulation::parcels::blocks::tests::Layout;
use crate::simulation::parcels::blocks::tests::holes_fixtures::{
    FOUR_STREETS_NODES, FOUR_STREETS_ROADS, layout_of,
};

// A road east from [0] (50, 200) through the joints [1] (200, 200) and [2] (350, 200) to
// [3] (480, 200); its last edge is a tunnel.
pub(super) fn tunnel_approach() -> Layout {
    let mut l = layout_of(
        &[
            (0, 50.0, 200.0),
            (1, 200.0, 200.0),
            (2, 350.0, 200.0),
            (3, 480.0, 200.0),
        ],
        &[(0, 1), (1, 2)],
        false,
    );
    l.road_with(2, 3, |edge| edge.class = EdgeClass::Tunnel);
    l
}

// The four streets of section 3.9 with the south one split at [40] (60, 0) and a road from
// there to [41] (60, 40), which `end` adds to the layout.
fn dead_end_into_the_block(end: impl FnOnce(&mut Layout)) -> Layout {
    let mut nodes = FOUR_STREETS_NODES.to_vec();
    nodes.push((40, 60.0, 0.0));
    let mut roads = vec![(10, 40), (40, 11)];
    roads.extend(FOUR_STREETS_ROADS.iter().filter(|&&r| r != (10, 11)));
    let mut l = layout_of(&nodes, &roads, false);
    end(&mut l);
    l.road(40, 41);
    l
}

// The road into the block ends at a border connection: where the road goes on out of the map,
// not a dead end.
pub(super) fn border_cap() -> Layout {
    dead_end_into_the_block(|l| {
        let id = l.graph.add_node(point(60.0, 40.0, false), NodeType::Border);
        assert_eq!(id, 41);
    })
}

// A footpath goes on from the road's end [41] to [42] (60, 60).
pub(super) fn footpath_cap() -> Layout {
    dead_end_into_the_block(|l| {
        l.node(41, 60.0, 40.0);
        l.node(42, 60.0, 60.0);
        l.road_with(41, 42, |edge| {
            edge.primary_type = TransitType::Foot;
            edge.allowed_types = TransitFlags::FOOT;
            edge.sidewalks = SidewalkSides::NONE;
            edge.width = FOOTPATH_M;
            edge.fwd_lanes = 0;
            edge.bkw_lanes = 0;
        });
    })
}

// A ring of 40 m with four arms of 120 m; the ends of the east arm [1] (120, 0) and of the
// south arm [2] (0, 120) are joined through a new corner at (120, 120).
pub(super) fn roundabout_beside_a_block() -> Layout {
    let (mut graph, _) = converted_ring(40.0, &[0.0, 90.0, 180.0, 270.0], (1, 1), false).unwrap();
    let corner = graph.add_node(point(120.0, 120.0, false), NodeType::Junction);
    let mut l = Layout { graph };
    l.road(1, corner);
    l.road(corner, 2);
    l
}
