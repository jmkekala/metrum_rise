// SPDX-License-Identifier: GPL-3.0-or-later

//! Agent simulation: data layout, activity states, and lifecycle management.

mod building_refs;
pub mod cycling;
mod daily;
pub mod data;
mod household_members;
pub(crate) mod inspection;
pub mod junction_stalls;
pub(crate) mod lane_state;
mod lifecycle;
mod remap;
#[cfg(test)]
mod tests;
pub mod tick;
pub mod walker_crowd;
pub mod walker_gait;

pub use data::{Agent, AgentHandle, AgentSystem, AgentVec, LaneEntry};
pub use tick::{BodySource, RoadBody};
pub(crate) use household_members::NO_MEMBER;

pub use crate::simulation::parking::ParkingTrip;
pub use metrum_rise_sim::simulation::economy::agents::*;
