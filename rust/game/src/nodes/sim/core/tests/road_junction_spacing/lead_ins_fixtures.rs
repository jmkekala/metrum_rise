// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `lead_ins` that other test modules use too.

use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::core::tests::road_preview_fixtures::context;
use crate::simulation::network::road_edit::{LeadIn, RoadProfile, prepare_road_input_for_tool};
use godot::prelude::Vector3;

// The stroke `points` as drawn on the core's published state (Roads snap off): the prepared
// points the plan starts from.
pub(super) fn drawn_of(core: &mut SimCore, points: &[Vector3]) -> Vec<Vector3> {
    let view = context(core);
    prepare_road_input_for_tool(
        points,
        &view.view.terrain,
        &view.replica,
        &view.view.roadbed,
        false,
        RoadProfile::FollowGround,
        false,
    )
    .points
}

// Where each kept drawn point lies in `built`: the drawn points with more than their end's trim
// of the stroke between them and that end (an end with no trim keeps its own point) must stand
// in `built` in order, bit for bit, as one run.
pub(super) fn assert_drawn_kept(drawn: &[Vector3], built: &[Vector3], lead_ins: [Option<LeadIn>; 2], label: &str) {
    let mut stations = Vec::with_capacity(drawn.len());
    let mut station = 0.0f32;
    for (index, point) in drawn.iter().enumerate() {
        if index > 0 {
            station += (point.x - drawn[index - 1].x).hypot(point.z - drawn[index - 1].z);
        }
        stations.push(station);
    }
    let total = station;
    let kept = |trim: Option<LeadIn>, from_end: f32| {
        trim.is_none_or(|lead_in| from_end > lead_in.trim_m + 1.0e-3 || lead_in.trim_m == 0.0)
    };
    let kept: Vec<Vector3> = drawn
        .iter()
        .zip(&stations)
        .filter(|&(_, &at)| kept(lead_ins[0], at) && kept(lead_ins[1], total - at))
        .map(|(point, _)| *point)
        .collect();
    assert!(!kept.is_empty(), "{label}: some of the stroke is kept");
    let first = built
        .iter()
        .position(|point| *point == kept[0])
        .unwrap_or_else(|| panic!("{label}: the first kept point moved"));
    assert_eq!(
        built[first..first + kept.len()],
        kept[..],
        "{label}: the drawn points stay bit for bit"
    );
    for (end, lead_in) in lead_ins.into_iter().enumerate() {
        if let Some(lead_in) = lead_in {
            let tip = if end == 0 { built[0] } else { built[built.len() - 1] };
            assert_eq!(tip, lead_in.target, "{label}: the lead-in ends on its target");
        }
    }
}
