// SPDX-License-Identifier: GPL-3.0-or-later

//! Inspection-only parking counters for the debug console. Nothing here feeds a decision.

use super::ParkingSystem;
use crate::simulation::core::handles::Handle;

/// Why a resident departure from a building drove or walked. Counted in the ordered parking
/// phase since the last load; not saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DepartureOutcome {
    /// The trip was made by car.
    Drove,
    /// The agent's household has no car.
    NoCar,
    /// The agent is too young to drive.
    Child,
    /// The car is kept off the map, with no place to stand.
    CarStored,
    /// The car is moving, borrowed or kept for another trip.
    CarInUse,
    /// No place lies within walking distance of the destination.
    NoParkingNearDestination,
    /// Every place near the destination is taken.
    DestinationParkingFull,
    /// No road leads the car from its place to the destination's.
    NoDriveRoute,
    /// Walking takes no longer than the trip by car.
    WalkingFaster,
    /// Another trip took the car or the place first.
    ReservationLost,
}

impl DepartureOutcome {
    /// Every outcome, in console print order.
    pub const ALL: [Self; 10] = [
        Self::Drove,
        Self::NoCar,
        Self::Child,
        Self::CarStored,
        Self::CarInUse,
        Self::NoParkingNearDestination,
        Self::DestinationParkingFull,
        Self::NoDriveRoute,
        Self::WalkingFaster,
        Self::ReservationLost,
    ];

    /// Plain-language label shown in the debug console.
    pub fn label(self) -> &'static str {
        match self {
            Self::Drove => "drove",
            Self::NoCar => "walked: household has no car",
            Self::Child => "walked: child",
            Self::CarStored => "walked: car stored off-map (no free spot near home)",
            Self::CarInUse => "walked: car away with another household member",
            Self::NoParkingNearDestination => "walked: no parking within 400 m walk of destination",
            Self::DestinationParkingFull => "walked: all parking near destination full",
            Self::NoDriveRoute => "walked: no drive route between the two spots",
            Self::WalkingFaster => "walked: walking was quicker",
            Self::ReservationLost => "walked: destination spot taken at departure",
        }
    }
}

/// Departure outcome counts since load.
#[derive(Clone, Copy, Debug, Default)]
pub struct DepartureStats {
    counts: [u64; DepartureOutcome::ALL.len()],
}

impl DepartureStats {
    /// O(1).
    pub(crate) fn record(&mut self, outcome: DepartureOutcome) {
        self.counts[outcome as usize] += 1;
    }

    /// O(1).
    pub fn count(&self, outcome: DepartureOutcome) -> u64 {
        self.counts[outcome as usize]
    }
}

/// Car custody breakdown for inspection.
#[derive(Clone, Copy, Debug, Default)]
pub struct VehicleBreakdown {
    /// Cars that stand on a place.
    pub parked: usize,
    /// Cars on their way.
    pub moving: usize,
    /// Cars an agent has out.
    pub borrowed: usize,
    /// Cars with a place kept for their arrival.
    pub reserved: usize,
}

impl ParkingSystem {
    /// Classifies why a car trip was not offered. O(destination candidate list), called only
    /// for departures that already failed their quote.
    pub(crate) fn walk_reason(
        &self,
        car: Handle<super::Vehicle>,
        adult: bool,
        destination: u64,
    ) -> DepartureOutcome {
        if car.is_none() {
            return DepartureOutcome::NoCar;
        }
        if !adult {
            return DepartureOutcome::Child;
        }
        let Some(v) = self.vehicle_handles.resolve(car) else {
            return DepartureOutcome::NoCar;
        };
        if self.vehicles.place[v].is_none() && !self.vehicles.moving[v] {
            return DepartureOutcome::CarStored;
        }
        if self.vehicles.moving[v]
            || !self.vehicles.borrower[v].is_none()
            || !self.vehicles.reserved[v].is_none()
        {
            return DepartureOutcome::CarInUse;
        }
        if self.economy_ends(destination).is_none() {
            return DepartureOutcome::NoParkingNearDestination;
        }
        if self.first_free_candidate(destination).is_none() {
            return DepartureOutcome::DestinationParkingFull;
        }
        DepartureOutcome::NoDriveRoute
    }

    /// O(vehicles), console inspection only.
    pub fn vehicle_breakdown(&self) -> VehicleBreakdown {
        let mut breakdown = VehicleBreakdown::default();
        for v in 0..self.vehicles.len() {
            breakdown.parked +=
                usize::from(!self.vehicles.place[v].is_none() && !self.vehicles.moving[v]);
            breakdown.moving += usize::from(self.vehicles.moving[v]);
            breakdown.borrowed += usize::from(!self.vehicles.borrower[v].is_none());
            breakdown.reserved += usize::from(!self.vehicles.reserved[v].is_none());
        }
        breakdown
    }
}
