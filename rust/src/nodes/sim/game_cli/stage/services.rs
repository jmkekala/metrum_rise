// SPDX-License-Identifier: GPL-3.0-or-later

//! Service buildings of a scene: `{"op":"place"}` puts an explicit building in a city or a save, as
//! its tool does, and `{"op":"bury"}` takes a cemetery's graves (`ECON-74`) as the burials of the
//! days before would have, through the game's own books. Nobody dies of it.

use super::Outcome;
use crate::nodes::sim::core::SimCore;
use godot::prelude::Vector2;
use serde_json::{Value, json};

/// Takes `graves` graves of the cemetery at building `cemetery`; the report row, or why not.
pub(super) fn bury(core: &mut SimCore, cemetery: usize, graves: u32) -> Outcome<Value> {
    let day = core.time.day_index;
    let taken = core.households.graveyards.fill(cemetery, graves, day);
    let Some(yard) = core.households.graveyards.yard(cemetery) else {
        return Err(format!("op bury: building {cemetery} is no cemetery").into());
    };
    let (used, holds) = (yard.used(), yard.graves());
    if !taken {
        return Err(format!("op bury: {used} of {holds} graves are in use, {graves} more do not fit").into());
    }
    core.build_snapshot();
    Ok(json!({"op": "bury", "building": cemetery, "used": used, "graves": holds}))
}

/// Puts the explicit `asset` (qualified id) at the ground point `at` through its tool, on the
/// nearest street, built at once; the row: its `building`, or `refused` with the reason.
pub(super) fn place(core: &mut SimCore, asset: &str, at: [f32; 2]) -> Value {
    let point = Vector2::new(at[0], at[1]);
    let row = match crate::nodes::sim::core::street_scene::place_explicit(core, asset, point) {
        Ok(idx) => json!({"op": "place", "asset": asset, "verdict": "built", "building": idx}),
        Err(why) => json!({"op": "place", "asset": asset, "verdict": "refused", "reason": why}),
    };
    core.build_snapshot();
    row
}
