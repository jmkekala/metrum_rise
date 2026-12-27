// SPDX-License-Identifier: GPL-3.0-or-later

//! The service vehicles in a save: everything their next step reads. Left out are the player's
//! doings (who collects, a vehicle's way round the player's), as the player's vehicle is not saved.

use super::*;

/// The fleet as a save holds it; `V` is the vehicles, lent or owned.
#[derive(Serialize, Deserialize)]
struct Saved<V> {
    vehicles: V,
    // In order, so that a city saves the same bytes twice.
    served: Vec<(u8, u64, u64)>,
    sought: Vec<(i64, u32)>,
    choices: u64,
    next_id: u32,
    // Whether the fleet had read the city's buildings and lanes as they are saved; otherwise the
    // next frame does.
    knows_buildings: bool,
    knows_lanes: bool,
}

/// The fleet read from a save.
pub(crate) struct SavedFleet(Saved<Vec<ServiceVehicle>>);

impl SavedFleet {
    /// Reads `text` for a city of so many lanes and edges.
    pub(crate) fn read(text: &str, lanes: usize, edges: usize) -> Result<Self, String> {
        let fleet: Saved<Vec<ServiceVehicle>> =
            serde_json::from_str(text).map_err(|e| format!("service vehicles: {e}"))?;
        let fits = |v: &ServiceVehicle| {
            let on_way = match &v.place {
                Place::Lane { lane, .. } => *lane < lanes,
                Place::Yard { legs, .. } => {
                    !legs.is_empty() && legs.iter().all(|leg| !leg.line.is_empty())
                }
            };
            on_way
                && (v.next < lanes || v.next == usize::MAX)
                && v.route.iter().all(|&edge| edge < edges)
        };
        if !fleet.vehicles.iter().all(fits) {
            return Err("a saved service vehicle is on no road of the city".into());
        }
        Ok(Self(fleet))
    }
}

impl SimCore {
    /// The service vehicles as a save keeps them. O(vehicles + the streets they served).
    pub(crate) fn saved_services(&self) -> Result<String, String> {
        let fleet = &self.services;
        let mut served: Vec<_> =
            fleet.served.iter().map(|(&(duty, street), &at)| (duty, street, at)).collect();
        served.sort_unstable();
        let mut sought: Vec<_> = fleet.sought.iter().map(|(&key, &since)| (key, since)).collect();
        sought.sort_unstable();
        serde_json::to_string(&Saved {
            vehicles: &fleet.vehicles,
            served,
            sought,
            choices: fleet.choices,
            next_id: fleet.next_id,
            knows_buildings: fleet.buildings == Some(self.buildings_revision()),
            knows_lanes: fleet.lanes == self.transit_network.lane_system.revision(),
        })
        .map_err(|e| e.to_string())
    }

    /// Puts the vehicles of a loaded city back where they were, once its buildings, lanes and
    /// agents are in place.
    pub(crate) fn adopt_loaded_services(&mut self, SavedFleet(saved): SavedFleet) {
        let lanes = self.transit_network.lane_system.revision();
        let mut fleet = ServiceFleet {
            vehicles: saved.vehicles,
            served: saved.served.into_iter().map(|(duty, street, at)| ((duty, street), at)).collect(),
            sought: saved.sought.into_iter().collect(),
            choices: saved.choices,
            next_id: saved.next_id,
            buildings: saved.knows_buildings.then(|| self.buildings_revision()),
            lanes: if saved.knows_lanes { lanes } else { u64::MAX },
            player_collects: self.services.player_collects,
            ..Default::default()
        };
        self.publish_services(&mut fleet);
        self.services = fleet;
    }
}

/// A point on the ground as two numbers.
pub(super) mod flat {
    use super::*;
    use serde::{Deserializer, Serializer};

    pub(crate) fn serialize<S: Serializer>(p: &Vector2, to: S) -> Result<S::Ok, S::Error> {
        [p.x, p.y].serialize(to)
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Vector2, D::Error> {
        <[f32; 2]>::deserialize(from).map(|[x, y]| Vector2::new(x, y))
    }
}

/// A point as three numbers.
pub(super) mod point {
    use super::*;
    use serde::{Deserializer, Serializer};

    pub(crate) fn serialize<S: Serializer>(p: &Vector3, to: S) -> Result<S::Ok, S::Error> {
        [p.x, p.y, p.z].serialize(to)
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Vector3, D::Error> {
        <[f32; 3]>::deserialize(from).map(|[x, y, z]| Vector3::new(x, y, z))
    }
}

/// Points on the ground, two numbers each.
pub(super) mod line {
    use super::*;
    use serde::{Deserializer, Serializer};

    pub(crate) fn serialize<S: Serializer>(line: &[Vector2], to: S) -> Result<S::Ok, S::Error> {
        to.collect_seq(line.iter().map(|p| [p.x, p.y]))
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<Vector2>, D::Error> {
        let line = Vec::<[f32; 2]>::deserialize(from)?;
        Ok(line.into_iter().map(|[x, y]| Vector2::new(x, y)).collect())
    }
}
