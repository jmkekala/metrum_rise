// SPDX-License-Identifier: GPL-3.0-or-later

//! `query SAVE day`: the `SIM-02` day records (`populated_city::day_record`): a row per day the
//! last run entered (a scene's `run`, or `--at`), each with its fingerprint, named parts and the
//! city totals; the summary is the record of the clock now. The fingerprint is the envelope's
//! `SIM02_DAY` one for the same city and day.

use super::super::stage::{Clock, day_row};
use crate::nodes::sim::core::SimCore;
use serde_json::Value;

/// The day rows and the record now. O(agents + buildings + households + shipments).
pub(super) fn day(core: &SimCore, clock: &Clock) -> (Vec<Value>, Value) {
    (clock.days.clone(), day_row(core, clock.departures))
}
