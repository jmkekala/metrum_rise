// SPDX-License-Identifier: GPL-3.0-or-later

//! The city's service vehicles, the garbage trucks' rounds (save format 156) and the cars on their
//! way past a sweeper: one row of JSON texts. Cars brake for them, so a loaded city goes on with each where it was. Lanes and
//! edges are named by id, which a save keeps (`SAVE-11`). O(vehicles + the streets they served).

use rusqlite::{Connection, Transaction, params};

use super::{SaveLoadError, SaveLoadResult};
use crate::simulation::economy::agents::AgentSystem;

pub(super) fn save(tx: &Transaction, fleet: &str, agents: &AgentSystem) -> SaveLoadResult<()> {
    let passes = agents.saved_passes().map_err(|e| SaveLoadError::custom(e.to_string()))?;
    tx.execute("INSERT INTO service_fleet VALUES (1, ?1, ?2)", params![fleet, passes])?;
    Ok(())
}

/// Puts the passing cars back into `agents` and returns the vehicles' text for their owner.
pub(super) fn load(conn: &Connection, agents: &mut AgentSystem) -> SaveLoadResult<String> {
    let (fleet, passes): (String, String) = conn.query_row(
        "SELECT fleet, passes FROM service_fleet WHERE singleton = 1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    agents.restore_passes(&passes).map_err(|e| SaveLoadError::custom(e.to_string()))?;
    Ok(fleet)
}
