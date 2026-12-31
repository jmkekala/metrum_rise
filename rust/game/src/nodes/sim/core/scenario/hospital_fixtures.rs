// SPDX-License-Identifier: GPL-3.0-or-later

//! A hospital with ambulances (`CIV-04`) for the towns whose tests want one.

use super::cemetery_fixtures::cemetery;
use crate::nodes::sim::core::state::SimCore;
use crate::simulation::economy::agents::VEHICLE_AMBULANCE;

pub(super) const WITH_BAYS: &str = "hospitals:bays";

// Registers the hospital of 60 beds on the paved lot of the cemetery with two stands, an
// ambulance's each, or without them.
pub(super) fn register(core: &mut SimCore, bays: bool) {
    let mut hospital = cemetery();
    hospital.asset_id = "bays".to_owned();
    let building = hospital.building.as_mut().unwrap();
    building.service_class = Some("healthcare".to_owned());
    building.economy_profile = Some("hospital_city".to_owned());
    building.worker_capacity = Some(60);
    building.grave_beds.clear();
    if !bays {
        hospital.anchors.retain(|anchor| anchor.anchor_type != crate::assets::asset::AnchorType::LoadingBay);
    }
    core.allocator.registry.register("hospitals", hospital, String::new());
    core.refresh_after_asset_registry();
}

// The ill resident `patient`, idle at home, gets a bed at `hospital`, and an ambulance is called for
// it as for one in three.
pub(super) fn call(core: &mut SimCore, patient: usize, hospital: usize) {
    core.agents.set_care(patient, hospital, &mut core.allocator);
    core.households.call_ambulance(
        patient,
        core.time.absolute_slot(),
        1,
        &mut core.agents,
        &mut core.parking,
        &core.allocator,
        &core.transit_network,
        &core.region_graph,
    );
}

// The ambulances on the road, by agent.
pub(super) fn ambulances(core: &SimCore) -> Vec<usize> {
    (0..core.agents.len()).filter(|&i| core.agents.vehicle_type[i] == VEHICLE_AMBULANCE).collect()
}
