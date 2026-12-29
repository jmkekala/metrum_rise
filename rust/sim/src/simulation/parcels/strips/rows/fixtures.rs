// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `rows::tests` that other test modules use too.

use crate::simulation::parcels::strips::prep::Prep;
use crate::simulation::parcels::strips::rows::tidy;

// The bend and narrow-piece rules on the boundaries of a whole side, for the tests of the
// preparation.
pub(in crate::simulation::parcels::strips) fn tidy_for_tests(v: &Prep, c: &mut Vec<i64>) {
    let (x, y) = (c[0], c[c.len() - 1]);
    tidy(v, 0, c, x, y);
}
