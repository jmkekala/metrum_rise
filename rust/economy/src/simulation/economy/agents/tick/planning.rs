// SPDX-License-Identifier: GPL-3.0-or-later

//! Trip planning and network replanning helpers for agent movement.

mod candidate;
mod immigration;
mod network;
mod parking;
pub use parking::{ResidentMobility, quote_bay_walk, quote_parking_leg};
pub(crate) use parking::{
    ParkingLegQuote, ParkingQuote, ParkingTripBays, estimate_parking_trip_seconds_within,
    parking_trip_bays, quote_parking_between_places, quote_parking_leg_from_lane,
};
#[cfg(test)]
pub(crate) use parking::{estimate_parking_trip_seconds, quote_parking_trip};
mod reachability;
mod trip;
mod types;

pub use candidate::{SharedNetworkQuotes, TripQueryScratch};
pub(crate) use immigration::{plan_immigration_trip, plan_border_arrival};
pub(super) use network::{
    ReplanCandidateDiagnostic, ReplanFailure, plan_border_network_replan, plan_network_replan,
};
pub(crate) use reachability::{BuildingWalkingAccess, PedestrianReachability};
#[cfg(any(test, feature = "test-support"))]
pub use trip::estimate_trip_seconds_between;
pub use trip::{BuildingTripEnds, TripEstimate, estimate_building_origin_trip_seconds};
pub(crate) use trip::{
    building_origin_trip_is_feasible, estimate_building_origin_trip_seconds_with_scratch,
    estimate_commute_seconds, estimate_trip_seconds_with_scratch,
};
pub(crate) use trip::{
    plan_building_origin_trip, plan_building_to_border_trip, plan_car_trip_between_entrances,
    plan_entrance_to_border_trip,
};
pub(super) use types::BuiltNetworkReplan;
pub(crate) use types::BuiltTripPlan;
