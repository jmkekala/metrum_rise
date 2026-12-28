// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `hall` that other test modules use too.

use crate::simulation::parking::validation::editor::editor_lot_payload;
use serde_json::{Value, json};

/// A hall along the x axis with one lane straight through it, a passage from end to end.
#[derive(Clone, Copy)]
pub(crate) struct Hall {
    /// The mouths' x: the train enters at the first, the greater, and leaves at the second.
    pub mouths: [f32; 2],
    /// The lane's middle.
    pub z: f32,
    /// The lane's width.
    pub width: f32,
}

/// The hall's plan is this deep on either side of its lane's middle.
pub(crate) const HALL_HALF_DEPTH_M: f32 = 8.0;

/// A lot of 240 m by 60 m facing +z, all paved, and its hall's bounds: 16 m gates at `gates`, and from one to the other the way in, a 10 m bay heading
/// -x whose stop is at `stop`, and the way out.
pub(crate) fn hall_lot(
    hall: Hall,
    gates: [f32; 2],
    stop: [f32; 2],
    ways: [&[[f32; 2]]; 2],
) -> (Value, [f32; 6]) {
    let gate = |name: &str, x: f32| {
        json!({"anchor_type":"driveway", "name":name, "position":[x,0,30], "forward":[0,0,-1],
            "width_m":16.0, "vehicle_class":"freight"})
    };
    let Hall { mouths: [east, west], z, width } = hall;
    let half = (east - west) * 0.5;
    let depth = HALL_HALF_DEPTH_M;
    let params = json!({"frontage_forward":[0,0,1], "lot_half_extents":[120,30],
        "mesh_parts":[{"name":"hall", "position":[(east + west) * 0.5, 0, z],
            "rotation_degrees":[0,0,0], "scale":1.0,
            "passages":[{"name":"lane", "position":[half,0,0], "forward":[-1,0,0], "width_m":width,
                "length_m":2.0 * half, "clear_height_m":5.0, "through":true}]}],
        "anchors":[
        gate("gate_in", gates[0]),
        gate("gate_out", gates[1]),
        {"anchor_type":"loading_bay", "name":"lane", "position":[stop[0] + 5.0,0,stop[1]],
            "forward":[-1,0,0], "width_m":3.0, "length_m":10.0, "vehicle_class":"combination",
            "exit":"gate_out", "route_in":ways[0], "route_out":ways[1]}],
        "site_surfaces":[
        paved([-120.0, 120.0], [-30.0, 30.0])]});
    (params, [-half, 0.0, -depth, half, 8.0, depth])
}

pub(super) fn paved(x: [f32; 2], z: [f32; 2]) -> Value {
    json!({"material":"asphalt", "vertices":[[x[0],z[0]],[x[1],z[0]],[x[1],z[1]],[x[0],z[1]]]})
}

/// The one dock of `lot`: its entry in the payload, or its rejection's.
pub(crate) fn dock(lot: &(Value, [f32; 6])) -> Result<Value, Value> {
    let payload = editor_lot_payload(&lot.0, &lot.1);
    let rejected = &payload["dock_rejected"][0];
    if rejected.is_null() { Ok(payload["docks"][0].clone()) } else { Err(rejected.clone()) }
}
