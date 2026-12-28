// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `closed` that other test modules use too.

use crate::simulation::parcels::blocks::tests::Layout;

/// The block of four streets of section 3.9, example 1: corners at nodes [10] (0, 0),
/// [11] (120, 0), [13] (0, 80) and [14] (120, 80), every street running 60 m on past its two
/// corners to a road end (nodes 20 to 27).
pub(in super::super) fn four_streets() -> Layout {
    let mut l = Layout::new();
    l.node(10, 0.0, 0.0);
    l.node(11, 120.0, 0.0);
    l.node(13, 0.0, 80.0);
    l.node(14, 120.0, 80.0);
    for (id, x, z) in [
        (20, -60.0, 0.0),
        (21, 180.0, 0.0),
        (22, -60.0, 80.0),
        (23, 180.0, 80.0),
        (24, 0.0, -60.0),
        (25, 0.0, 140.0),
        (26, 120.0, -60.0),
        (27, 120.0, 140.0),
    ] {
        l.node(id, x, z);
    }
    for (a, b) in [
        (20, 10),
        (10, 11),
        (11, 21),
        (22, 13),
        (13, 14),
        (14, 23),
        (24, 10),
        (10, 13),
        (13, 25),
        (26, 11),
        (11, 14),
        (14, 27),
    ] {
        l.road(a, b);
    }
    l
}
