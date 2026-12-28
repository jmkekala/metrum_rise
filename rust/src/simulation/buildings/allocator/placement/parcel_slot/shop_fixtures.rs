// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `shop_tests` that other test modules use too.

use crate::simulation::parcels::plot::Walk;

// The steepest whole per cent up to `most` that `verdict` passes, by bisection, with the next
// grade's verdict.
pub(crate) fn steepest<T>(most: u32, verdict: impl Fn(u32) -> Result<T, String>) -> (u32, Result<T, String>) {
    let (mut lo, mut hi) = (0u32, most + 1);
    while hi - lo > 1 {
        let mid = (lo + hi) / 2;
        if verdict(mid).is_ok() {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (lo, verdict(lo + 1))
}

// A court plot's limits on the slope fixture (round P13t): along the street, the steepest whole
// per cent, the form the ladder takes there (the gates' walk, the run's step) and the next
// grade's refusal; across it (rising and falling alike), the same.
pub(crate) type CourtLimits = (&'static str, (u32, Walk, u8, &'static str), (u32, &'static str));
