// SPDX-License-Identifier: GPL-3.0-or-later

//! The rounds of the city's service vehicles (`TRAFFIC-61`, save format 156) and the cars on their
//! way past the player's: one row of JSON texts. The vehicles themselves are agents, saved with the
//! others. Lanes and edges are named by id, which a save keeps (`SAVE-11`). O(vehicles + the
//! streets they served).

use rusqlite::{Connection, Transaction, params};

use super::{SaveLoadError, SaveLoadResult};
use crate::simulation::economy::agents::AgentSystem;

pub(super) fn save(tx: &Transaction, rounds: &str, agents: &AgentSystem) -> SaveLoadResult<()> {
    let passes = agents.saved_passes().map_err(|e| SaveLoadError::custom(e.to_string()))?;
    tx.execute("INSERT INTO service_rounds VALUES (1, ?1, ?2)", params![rounds, passes])?;
    Ok(())
}

/// Puts the passing cars back into `agents` and returns the rounds' text for their owner.
pub(super) fn load(conn: &Connection, agents: &mut AgentSystem) -> SaveLoadResult<String> {
    let (rounds, passes): (String, String) = conn.query_row(
        "SELECT rounds, passes FROM service_rounds WHERE singleton = 1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    agents.restore_passes(&passes).map_err(|e| SaveLoadError::custom(e.to_string()))?;
    Ok(rounds)
}
