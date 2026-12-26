// SPDX-License-Identifier: GPL-3.0-or-later

//! A truck and trailer straight through a hall (`PARK-50`): the lot check's tests, and the lot the
//! drawn train is driven through (`train_follow`'s tests).

use super::editor_lot_payload;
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

fn paved(x: [f32; 2], z: [f32; 2]) -> Value {
    json!({"material":"asphalt", "vertices":[[x[0],z[0]],[x[1],z[0]],[x[1],z[1]],[x[0],z[1]]]})
}

/// The one dock of `lot`: its entry in the payload, or its rejection's.
pub(crate) fn dock(lot: &(Value, [f32; 6])) -> Result<Value, Value> {
    let payload = editor_lot_payload(&lot.0, &lot.1);
    let rejected = &payload["dock_rejected"][0];
    if rejected.is_null() { Ok(payload["docks"][0].clone()) } else { Err(rejected.clone()) }
}

// Gates at x 45 and -45, a quarter turn of 12 m in 7 chords from each on to the lane z = 6, which
// is so straight from x 33 to x -33; `middle` are waypoints on the way out before its turn.
fn straight_lot(mouths: [f32; 2], middle: &[[f32; 2]]) -> (Value, [f32; 6]) {
    let arc = [
        [45.0, 18.0], [44.6991, 15.3297], [43.8116, 12.7934], [42.382, 10.5181],
        [40.4819, 8.618], [38.2066, 7.1884], [35.6703, 6.3009], [33.0, 6.0],
    ];
    let mut out = middle.to_vec();
    out.extend(arc.iter().rev().map(|p| [-p[0], p[1]]));
    let hall = Hall { mouths, z: 6.0, width: 4.5 };
    hall_lot(hall, [45.0, -45.0], [0.0, 6.0], [&arc, &out])
}

fn refused(lot: &(Value, [f32; 6])) -> String {
    let rejected = dock(lot).expect_err("the lot proved");
    assert!(rejected["shape"].is_array(), "{rejected}");
    rejected["reason"].as_str().unwrap().to_owned()
}

// The last bend before the hall lies at x 33 and the first after it at x -33: a lane 4.5 m wide
// is taken from 28 m after the one until 16 m before the other.
#[test]
fn a_truck_and_trailer_drives_straight_through_a_hall() {
    let lot = straight_lot([4.9, -16.9], &[]);
    let dock = dock(&lot).unwrap_or_else(|r| panic!("{r}"));
    assert_eq!(dock["class"], "combination");
}

#[test]
fn a_bend_too_near_a_halls_mouth_is_refused_with_its_leg() {
    let reason = refused(&straight_lot([5.5, -16.9], &[]));
    assert!(reason.contains("the way into the spot from waypoint 8 hits the building"), "{reason}");
    assert!(
        reason.contains("between walls 3.5 m do where it has run straight for 28 m and runs straight on for 16 m"),
        "{reason}"
    );
    let reason = refused(&straight_lot([4.9, -17.5], &[]));
    assert!(reason.contains("the way out from the spot to waypoint 1 hits the building"), "{reason}");
}

// Bends in the hall count by their sum: 1.7° and back is 3.4°, 0.9° and back 1.8°.
#[test]
fn slight_bends_in_a_hall_count_by_their_sum() {
    let aside = |metres: f32| straight_lot([4.9, -16.9], &[[-8.0, 6.0], [-13.0, 6.0 - metres], [-18.0, 6.0]]);
    assert!(dock(&aside(0.04)).is_ok());
    let reason = refused(&aside(0.15));
    assert!(reason.contains("hits the building"), "{reason}");
}

// Outside the passage the paving is asked for 9 m wide, inside it 3.5 m.
#[test]
fn a_halls_floor_is_paved_as_the_narrow_strip_and_its_yard_as_the_wide_one() {
    // A floor `width` wide from the west mouth to x `end`, where the east yard begins; behind the
    // hall's side walls nothing is paved.
    let floor = |width: f32, end: f32| {
        let mut lot = straight_lot([4.9, -16.9], &[]);
        lot.0["site_surfaces"] = json!([
            paved([end, 120.0], [-30.0, 30.0]),
            paved([-120.0, -16.9], [-30.0, 30.0]),
            paved([-16.9, end], [6.0 - width * 0.5, 6.0 + width * 0.5]),
        ]);
        lot
    };
    assert!(dock(&floor(3.6, 4.9)).is_ok());
    assert!(refused(&floor(3.4, 4.9)).contains("leaves the paved yard"));
    assert!(refused(&floor(3.6, 5.9)).contains("leaves the paved yard"));
}
