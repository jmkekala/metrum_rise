// SPDX-License-Identifier: GPL-3.0-or-later

//! `{"op":"door_walkers"}` and `{"op":"yard_walkers"}`: walkers set along a building's door leg
//! (`PARK-40` round W2: leaving its door or arriving at its kerb, standing at fractions of the
//! leg) or on its places' yard walks to the door (round W3: a dropped-off household member per
//! place, at a fraction of its walk), through the walker tests' own setup
//! (`core::street_scene`). The positions are where the walkers stand in the save; their legs
//! go on from there.

use super::super::Outcome;
use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::core::street_scene::{door_line, door_walker, drop_off_walker, point_along, yard_places};
use godot::prelude::Vector2;
use serde_json::{Value, json};

/// Which way door walkers go: all leaving, all arriving, or in turn (the first leaving).
#[derive(Clone, Copy, Debug)]
pub(super) enum Leaving {
    All,
    None,
    Alternate,
}

impl Leaving {
    pub(super) fn parse(value: Option<&Value>) -> Outcome<Self> {
        match value {
            None => Ok(Self::Alternate),
            Some(Value::Bool(true)) => Ok(Self::All),
            Some(Value::Bool(false)) => Ok(Self::None),
            Some(Value::String(s)) if s == "alternate" => Ok(Self::Alternate),
            Some(other) => Err(format!("op door_walkers: leaving is true, false or \"alternate\", not {other}").into()),
        }
    }

    fn leaving(self, k: usize) -> bool {
        match self {
            Self::All => true,
            Self::None => false,
            Self::Alternate => k.is_multiple_of(2),
        }
    }
}

/// The fractions of yard walkers: one per place, or `from` plus `step` per place in order.
#[derive(Clone, Debug)]
pub(super) enum Fractions {
    List(Vec<f32>),
    Steps(f32, f32),
}

// Sets agent `id` at `p`.
fn stand(core: &mut SimCore, id: usize, p: Vector2) {
    core.agents.pos_x[id] = p.x;
    core.agents.pos_y[id] = p.y;
}

/// A walker per fraction of `at` on building `idx`'s door leg; the report row.
pub(super) fn door_walkers(core: &mut SimCore, idx: usize, at: &[f32], leaving: Leaving) -> Value {
    let line = door_line(core, idx);
    let mut agents = Vec::with_capacity(at.len());
    for (k, &t) in at.iter().enumerate() {
        let id = door_walker(core, idx, leaving.leaving(k));
        stand(core, id, point_along(&line, t));
        agents.push(id);
    }
    json!({"op": "door_walkers", "building": idx, "points": line.len(),
        "walked_m": core.allocator.entrances[idx].walked_m(), "agents": agents})
}

/// A dropped-off walker on each of building `idx`'s yard walks (in place order, as many as
/// fractions), standing at its fraction of the walk; the report row.
pub(super) fn yard_walkers(core: &mut SimCore, idx: usize, at: &Fractions) -> Outcome<Value> {
    let places = yard_places(core, idx);
    let fractions: Vec<f32> = match at {
        Fractions::List(list) if list.len() > places.len() => {
            return Err(format!("op yard_walkers: {} fractions, building {idx} has {} yard walks", list.len(), places.len()).into());
        }
        Fractions::List(list) => list.clone(),
        &Fractions::Steps(from, step) => (0..places.len()).map(|k| from + step * k as f32).collect(),
    };
    if let Some(&beyond) = fractions.iter().find(|t| !(0.0..=1.0).contains(*t)) {
        return Err(format!("op yard_walkers: building {idx}'s {} walks reach fraction {beyond}, past the walk", places.len()).into());
    }
    let mut agents = Vec::with_capacity(fractions.len());
    for (&place, &t) in places.iter().zip(&fractions) {
        let way = core.parking.yard_path(place, true).ok_or("a yard place without its walk")?.as_slice().to_vec();
        let id = drop_off_walker(core, idx, place, way[0])
            .ok_or_else(|| format!("building {idx}: a yard walk to the door could not be planned"))?;
        stand(core, id, point_along(&way, t));
        agents.push(id);
    }
    Ok(json!({"op": "yard_walkers", "building": idx, "places": places.len(), "agents": agents}))
}
