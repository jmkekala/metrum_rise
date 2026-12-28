// SPDX-License-Identifier: GPL-3.0-or-later

//! A truck and trailer straight through a hall (`PARK-50`): the lot check's tests, and the lot the
//! drawn train is driven through (`train_follow`'s tests).

use serde_json::{Value, json};
use super::hall_fixtures::{Hall, dock, hall_lot, paved};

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
