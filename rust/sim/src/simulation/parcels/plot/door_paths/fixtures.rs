// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `door_paths::tests` that other test modules use too.

use crate::simulation::parcels::plot::door_paths::Face;

/// The service door of each Kuopio house (`PACK`'s order), as the pack copy of round P13m states
/// it from the model's facts: the door's point in the need's frame from the asset's origin,
/// millimetres, and its face.
pub(in crate::simulation::parcels::plot) const DOORS: [(&str, [i64; 2], Face); 20] = {
    use Face::{Back as B, Front as F, Left as L, Right as R};
    [
        ("house_1", [105, 10260], B),
        ("house_1_left", [7010, 150], R),
        ("house_1_left_level_2", [7010, 150], R),
        ("house_1_level_2", [589, 9483], B),
        ("house_1_right", [-7010, 2550], L),
        ("house_1_right_level_2", [-7010, 2550], L),
        ("house_2", [1562, 10260], B),
        ("house_2_level_2", [1508, 10260], B),
        ("house_3", [1464, 10260], B),
        ("house_3_left", [7010, -150], R),
        ("house_3_left_level_2", [7010, -150], R),
        ("house_3_level_2", [1372, 9598], B),
        ("house_3_right", [-7010, 2850], L),
        ("house_3_right_level_2", [-7010, 2850], L),
        ("house_4", [3641, 11260], B),
        ("house_4_left", [-500, -2260], F),
        ("house_4_left_level_2", [-500, -2260], F),
        ("house_4_level_2", [4129, 10553], B),
        ("house_4_right", [500, 6700], B),
        ("house_4_right_level_2", [500, 6700], B),
    ]
};
