// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `frame_budget` that other test modules use too.

// A frame in which one of its threads gained this much run-queue wait counts as preempted by
// another task; the report's wait classes show where frames split
// (docs/simulation.md#frame-budget-perf-07). A K22 commit row uses the same threshold.
pub(super) const PREEMPTED_WAIT_MS: f64 = 0.5;
