// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `open_tests` that other test modules use too.


// The main street of the open town: along z = 100 m from x = -800 to 800 m, across the world
// cell lines x = -512, 0 and 512 m.
pub(crate) const STREET_Z: f32 = 100.0;

pub(crate) const SOUTH_Z: f32 = STREET_Z - 8.0;
