// SPDX-License-Identifier: GPL-3.0-or-later

//! The gridlock report (`TRAFFIC-14`): the junctions of the wait-for cycles the last gridlock
//! check confirmed and could not detour, for the player's notice and overlay; and the stranded
//! walkers report (`ROAD-74`): the places where walkers wait with no route home. Read-only and
//! read from the render snapshot, so they never wait for the core; both reports are built in the
//! simulation's `gridlock check` slot.

use super::*;

#[godot_api(secondary)]
impl SimulationNode {
    /// The last gridlock check's report, as of the latest render snapshot: `junctions` (node
    /// ids, ascending) and `positions` (their world positions, same order) of the saturated
    /// cycles nothing could leave, plus the counts `checks`, `waiting_lanes`, `cycles`,
    /// `confirmed`, `saturated`, `detours` and `saturation_reports`.
    #[func]
    pub fn get_gridlock_report(&self) -> VarDictionary {
        let snapshot = self.snapshot.read().unwrap();
        let report = &snapshot.gridlock;
        let junctions = &snapshot.gridlock_junctions;
        vdict! {
            "junctions": junctions.iter().map(|&(node, _)| node as i32).collect::<PackedInt32Array>(),
            "positions": junctions.iter().map(|&(_, pos)| pos).collect::<PackedVector3Array>(),
            "checks": report.checks as i64,
            "waiting_lanes": i64::from(report.waiting_lanes),
            "cycles": i64::from(report.cycles),
            "confirmed": i64::from(report.confirmed),
            "saturated": i64::from(report.saturated),
            "detours": report.detours as i64,
            "saturation_reports": report.saturation_reports as i64,
        }
    }

    /// The last stranded-walker report (`ROAD-74`), as of the latest render snapshot:
    /// `positions` (where walkers wait with no route home: one for all within 40 m, where one of
    /// them stands, `TRAFFIC-64`), `walkers` (how many wait at each, same order),
    /// `stranded` (walkers in all) and `waiting_for_home` (walkers whose household was evicted
    /// while they walked, waiting on the road for its next home or its departure, `TRAFFIC-19`).
    #[func]
    pub fn get_stranded_walkers_report(&self) -> VarDictionary {
        let snapshot = self.snapshot.read().unwrap();
        let places = &snapshot.stranded_places;
        vdict! {
            "positions": places.iter().map(|&(_, pos)| pos).collect::<PackedVector3Array>(),
            "walkers": places.iter().map(|&(walkers, _)| walkers as i32).collect::<PackedInt32Array>(),
            "stranded": places.iter().map(|&(walkers, _)| i64::from(walkers)).sum::<i64>(),
            "waiting_for_home": i64::from(snapshot.waiting_for_home),
        }
    }
}
