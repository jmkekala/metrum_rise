// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `contract` that other test modules use too.

use std::sync::atomic::{AtomicU64, Ordering};

/// Actual loop work accumulated by traffic phases in serialized contract tests.
#[derive(Clone, Copy, Debug)]
pub(super) enum Phase {
    /// Agent rows inspected when rebuilding the occupancy snapshot.
    LaneBucketAgents,
    /// Occupancy entries processed across rebuilt dirty lane buckets.
    LaneBucketEntries,
    /// Agent rows visited by the active-speed or inactive-timer pass.
    SpeedAgents,
    /// Agent rows classified for lane handoff claims.
    ClaimAgents,
    /// Agent rows dispatched through movement or access states.
    MovementAgents,
    /// Agent rows contributing to the cadence-controlled frontage update.
    FrontageAgents,
    /// Lane rows updated when the frontage cadence fires.
    FrontageLanes,
    /// `has_car` rows rewritten after a custody change, and agents on the lost-reservation watch.
    ParkingEligibilityAgents,
    /// Candidates walked by the deterministic parking resource phase.
    ParkingTransitionAgents,
}

pub(super) const PHASE_COUNT: usize = Phase::ParkingTransitionAgents as usize + 1;

pub(super) static COUNTS: [AtomicU64; PHASE_COUNT] = [const { AtomicU64::new(0) }; PHASE_COUNT];

/// Adds an exact loop length after or at dispatch; absent from gameplay builds.
pub(super) fn add(phase: Phase, amount: usize) {
    COUNTS[phase as usize].fetch_add(amount as u64, Ordering::Relaxed);
}
