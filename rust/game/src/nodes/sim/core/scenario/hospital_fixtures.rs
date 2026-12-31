// SPDX-License-Identifier: GPL-3.0-or-later

//! A hospital with ambulances (`CIV-04`) for the towns whose tests want one.

use super::cemetery_fixtures::cemetery;
use crate::assets::scan_pack_dir;
use crate::nodes::sim::core::state::SimCore;
use crate::nodes::sim::render::vehicle_catalogue::{CatalogueLooks, LAMP_BEACON, TIERS};
use crate::nodes::sim::render::vehicle_signals::CarPath;
use crate::simulation::economy::agents::{VEHICLE_AMBULANCE, hearse_identity};
use crate::simulation::parking::{ParkedLooks, ParkingTripPhase};
use std::path::Path;

pub(super) const WITH_BAYS: &str = "hospitals:bays";

// Registers the hospital of 60 beds on the paved lot of the cemetery with two stands, an
// ambulance's each, or without them; and the bundled packs' vehicles, to be drawn.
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
    let mods = concat!(env!("CARGO_MANIFEST_DIR"), "/../../godot/bootstrap/mods");
    for pack in scan_pack_dir(Path::new(mods)).packs {
        for (manifest, dir) in pack.assets.into_iter().filter(|(asset, _)| asset.vehicle.is_some()) {
            core.allocator.registry.register(&pack.pack.pack_id, manifest, dir);
        }
    }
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

// The parked ambulances the city draws, by the identity of their bays.
pub(super) fn parked(core: &mut SimCore) -> Vec<u64> {
    core.show_changed_yards();
    core.build_parked_chunks();
    let ambulance = core.vehicle_catalogue.model_type(VEHICLE_AMBULANCE, 0);
    assert!(ambulance.is_some());
    let mut ids: Vec<_> = (core.parking.published_hearses().into_iter())
        .filter(|row| Some(core.vehicle_bucket_model(row.0 * TIERS as u8)) == ambulance)
        .map(|row| row.1)
        .collect();
    ids.sort_unstable();
    ids
}

// Every bay of every hospital shows its ambulance exactly while that is not out; one that is out
// looks as it does parked, and has its blue lights on but where it stands in its bay. Returns how many
// stand parked.
pub(super) fn assert_drawn(core: &mut SimCore) -> usize {
    let drawn = parked(core);
    let mut expected = Vec::new();
    for row in core.households.hospitals.rows() {
        let base = core.allocator.building_handles.handle(row.building).to_bits();
        let out: Vec<_> = row.fetches().iter().filter(|fetch| !fetch.vehicle.is_none()).collect();
        let bays = core.parking.building_docks(base).filter_map(|dock| core.parking.dock_anchor(dock));
        let home = bays.filter(|&bay| out.iter().all(|fetch| fetch.bay != bay));
        expected.extend(home.map(|bay| hearse_identity(base, bay)));
        for fetch in out {
            let i = core.agents.resolve_agent(fetch.vehicle).unwrap();
            let path = CarPath::OffLane { facing: None, curvature: 0.0 };
            let (bucket, custom) = core.drawn_car(i, None, path);
            let looks = CatalogueLooks(&core.vehicle_catalogue);
            let (look, model, rest) =
                looks.look(VEHICLE_AMBULANCE, 0, hearse_identity(base, fetch.bay), false);
            let id = &core.vehicle_catalogue.models[usize::from(model)].id;
            assert_eq!(id, "healthcare:vehicle.ambulance.ambulanssi_ela");
            assert_eq!((bucket, custom[3]), (look * TIERS as u8, rest[3]), "look, paint and blink");
            let flashes = |lamps: f32| lamps as u32 & LAMP_BEACON != 0;
            let in_bay = core.agents.parking_trip[i].phase == ParkingTripPhase::AtDock;
            assert_eq!((flashes(custom[2]), rest[2]), (!in_bay, 0.0));
        }
    }
    expected.sort_unstable();
    assert_eq!(drawn, expected);
    drawn.len()
}
