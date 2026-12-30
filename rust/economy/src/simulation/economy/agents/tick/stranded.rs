// SPDX-License-Identifier: GPL-3.0-or-later

//! Stranded walkers (`ROAD-74`): the walkers waiting at the end of a lane with no route home
//! ([`ACCESS_WALK_STRANDED`]), and the report of where they wait for the player's notice. With
//! them, the walkers waiting for a home (`TRAFFIC-19`): residents whose household was evicted
//! while they walked, so their trip home was cancelled. The economy rehouses the household (they
//! then walk to the new home) or, after its days without a home, it leaves the city; until then
//! they wait on the road and are counted here, never silently.
//!
//! The set is incremental: a walker enters it with the trip-failure record that strands it,
//! read from the movement pass's records (O(new strandings) per tick), or with its household's
//! eviction, and leaves it when the report finds it neither stranded nor waiting for a home
//! (walking home again, rehoused, a plan clear by a road edit, gone).
//! The report is rebuilt from the set in the `gridlock check` slot, once a game minute:
//! O(stranded × log stranded). The set is derived: loading rebuilds it and the report from the
//! saved stranded bits (one O(agents) scan at load).

use super::super::data::AgentSystem;
use super::super::{
    ACCESS_WALK_STRANDED, AgentVec, MODE_WALK, TRANSIT_INTERSECTION, TRANSIT_NETWORK,
};
use super::trip_failures::FailureOutcome;
use crate::simulation::core::handles::Handle;
use std::collections::BTreeSet;

// Walkers this near each other are told of as one place.
const PLACE_RADIUS_M: f32 = 40.0;

/// Where stranded walkers wait, as of the last report.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StrandedReport {
    /// `([x, z], walkers)`: where one of them stands and how many wait within 40 m of there,
    /// ascending by x (`TRAFFIC-64`; before, the junctions they last came from).
    pub places: Vec<([f32; 2], u32)>,
    /// Stranded walkers in all.
    pub walkers: u32,
    /// Walkers waiting on the road for their household's next home (`TRAFFIC-19`).
    pub waiting_for_home: u32,
}

/// The stranded walkers by agent handle, and their last report.
#[derive(Default)]
pub(crate) struct StrandedWalkers {
    members: BTreeSet<u64>,
    report: StrandedReport,
    // Where the stranded members stand, reused by each report.
    at: Vec<[f32; 2]>,
}

impl AgentSystem {
    /// The last stranded-walker report.
    pub fn stranded_report(&self) -> &StrandedReport {
        &self.stranded.report
    }

    // Adds the walkers the last movement pass stranded, from its trip-failure records.
    pub(super) fn note_stranded_walkers(&mut self) {
        let buffer = &self.trip_failures.buffer;
        if !buffer
            .iter()
            .any(|failure| matches!(failure.outcome, FailureOutcome::Stranded { .. }))
        {
            return;
        }
        self.handles.register_appended(self.agents.len());
        for failure in buffer {
            if matches!(failure.outcome, FailureOutcome::Stranded { .. }) {
                let handle = self.handles.handle(failure.agent).to_bits();
                self.stranded.members.insert(handle);
            }
        }
    }

    /// Adds walker `i` to the set when it waits on the road for a home: its household lost the
    /// home while it walked (`evict_household_member_home`). O(log stranded).
    pub(crate) fn note_waiting_for_home(&mut self, i: usize) {
        if waiting_for_home(&self.agents, i) {
            self.handles.register_appended(self.agents.len());
            let handle = self.handles.handle(i).to_bits();
            self.stranded.members.insert(handle);
        }
    }

    /// Rebuilds the report from the set (the `gridlock check` slot), dropping the walkers that are
    /// neither stranded nor waiting for a home. O(stranded × log stranded).
    pub fn refresh_stranded_report(&mut self) {
        let agents = &self.agents;
        let handles = &self.handles;
        let stranded = &mut self.stranded;
        stranded.at.clear();
        let mut waiting_for_home_count = 0;
        stranded.members.retain(|&bits| {
            let Some(i) = handles.resolve(Handle::from_bits(bits)) else {
                return false;
            };
            if waiting_for_home(agents, i) {
                waiting_for_home_count += 1;
                return true;
            }
            let waiting = agents.transit_mode[i] == MODE_WALK
                && agents.access_flags[i] & ACCESS_WALK_STRANDED != 0
                && matches!(agents.transit[i], TRANSIT_NETWORK | TRANSIT_INTERSECTION);
            if waiting {
                stranded.at.push([agents.pos_x[i], agents.pos_y[i]]);
            }
            waiting
        });
        stranded.at.sort_unstable_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
        let report = &mut stranded.report;
        gather(&stranded.at, &mut report.places);
        report.walkers = stranded.at.len() as u32;
        report.waiting_for_home = waiting_for_home_count;
    }

    /// Rebuilds the set and the report from the agents' stranded bits and homeless walkers, after a
    /// load. O(agents).
    pub fn rebuild_stranded_walkers(&mut self) {
        self.handles.register_appended(self.agents.len());
        self.stranded.members.clear();
        for i in 0..self.agents.len() {
            if self.agents.access_flags[i] & ACCESS_WALK_STRANDED != 0
                || waiting_for_home(&self.agents, i)
            {
                self.stranded
                    .members
                    .insert(self.handles.handle(i).to_bits());
            }
        }
        self.refresh_stranded_report();
    }
}

// Whether walker `i` waits on the road for a home: no home, no trip and no next one, not
// stranded (a stranded walker has a trip home or to its destination).
fn waiting_for_home(agents: &AgentVec, i: usize) -> bool {
    agents.transit_mode[i] == MODE_WALK
        && matches!(agents.transit[i], TRANSIT_NETWORK | TRANSIT_INTERSECTION)
        && agents.home_building[i] == usize::MAX
        && agents.target_building[i] == usize::MAX
        && agents.planned_target_building[i] == usize::MAX
        && agents.access_flags[i] & ACCESS_WALK_STRANDED == 0
}

// Gathers `at`, sorted, into places: each opens one or joins the first place within
// [`PLACE_RADIUS_M`] of it, whose own first walker stands where the place is given.
// O(n log n), plus the places in the strip of that width beside each.
fn gather(at: &[[f32; 2]], places: &mut Vec<([f32; 2], u32)>) {
    places.clear();
    for &[x, z] in at {
        let near = places
            .iter()
            .rposition(|&([px, _], _)| x - px > PLACE_RADIUS_M)
            .map_or(0, |k| k + 1);
        let place = places[near..].iter_mut().find(|&&mut ([px, pz], _)| {
            (x - px).powi(2) + (z - pz).powi(2) <= PLACE_RADIUS_M * PLACE_RADIUS_M
        });
        match place {
            Some((_, walkers)) => *walkers += 1,
            None => places.push(([x, z], 1)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walkers_within_forty_metres_share_one_place() {
        let mut at: [[f32; 2]; 6] = [[0.0, 0.0], [500.0, 3.0], [39.0, 0.0], [10.0, 90.0], [41.0, 0.0], [20.0, 20.0]];
        at.sort_unstable_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
        let mut places = vec![([9.0; 2], 9)];
        gather(&at, &mut places);
        let expected = [([0.0, 0.0], 3), ([10.0, 90.0], 1), ([41.0, 0.0], 1), ([500.0, 3.0], 1)];
        assert_eq!(places, expected);
    }
}
