// SPDX-License-Identifier: GPL-3.0-or-later

//! `query SAVE agents`: every agent as the agent inspector reads it (`DEBUG-05`): its state,
//! mode, activity, car trip phase, position (on its lane, at the door of the building it is in,
//! or where it stands off the road), buildings and speed; the summary counts them by state,
//! activity and phase.

use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::render::agent_inspection::{activity_label, agent_position, mode_label, transit_label};
use serde_json::{Map, Value, json};

// A building index, or null for none.
fn building(idx: usize) -> Value {
    if idx == usize::MAX { Value::Null } else { idx.into() }
}

fn count(map: &mut Map<String, Value>, key: &str) {
    let entry = map.entry(key.to_owned()).or_insert(0.into());
    *entry = (entry.as_u64().unwrap_or(0) + 1).into();
}

/// A row per agent and the counts. O(agents).
pub(super) fn agents(core: &SimCore) -> (Vec<Value>, Value) {
    let a = &core.agents;
    let mut states = Map::new();
    let mut activities = Map::new();
    let mut phases = Map::new();
    let rows: Vec<Value> = (0..a.len())
        .map(|i| {
            let (state, activity) = (transit_label(a.transit[i]), activity_label(a.activity[i]));
            let phase = format!("{:?}", a.parking_trip[i].phase);
            count(&mut states, state);
            count(&mut activities, activity);
            count(&mut phases, &phase);
            let at = agent_position(core, i);
            json!({"agent": i, "state": state, "mode": mode_label(a.transit_mode[i]), "activity": activity,
                "phase": phase, "at": [at.x, at.y, at.z], "home": building(a.home_building[i]),
                "work": building(a.work_building[i]), "inside": building(a.current_building[i]),
                "target": building(a.target_building[i]), "speed": a.speed[i],
                "freight": a.freight_shipment_id[i] != u64::MAX})
        })
        .collect();
    let summary = json!({"agents": rows.len(), "states": states, "activities": activities, "phases": phases});
    (rows, summary)
}
