// SPDX-License-Identifier: GPL-3.0-or-later

//! What `pupils_lose_a_demolished_school_and_the_undo_returns_them` asks of a hospital's ambulances
//! (`CIV-04`) in its town: each leaves its own bay and comes back to it with its patient, and
//! whatever else ends a fetch ends the patient's wait with it. Each stands drawn in its bay while it is
//! at home.

use super::super::hospital_fixtures::{self, WITH_BAYS, ambulances, assert_drawn, parked, register};
use super::*;
use crate::nodes::sim::core::street_scene::place_explicit;
use crate::simulation::economy::agents::ACTIVITY_CARE;
use crate::simulation::economy::hospitals::PatientFetch;
use crate::simulation::parking::ParkingTripPhase;
use godot::prelude::Vector2;

pub(super) fn whatever_ends_a_fetch_ends_the_wait(core: &mut SimCore) {
    register(core, true);
    let mut spots = (0..40).flat_map(|k| [-30.0, 30.0].map(|z| Vector2::new(-300.0 - 10.0 * k as f32, z)));
    let base = spots.find_map(|at| place_explicit(core, WITH_BAYS, at).ok()).expect("room for it");
    let base = core.allocator.building_handles.handle(base).to_bits();
    assert_eq!(core.parking.building_docks(base).count(), 2, "{:?}", core.parking.dock_diagnostics);
    assert_eq!(assert_drawn(core), 2);
    it_comes_back_to_its_bay_with_its_patient(core);
    nobody_waits_without_a_road(core);
    the_illness_ends_first(core);
    the_home_goes(core);
    the_hospital_goes(core);
    the_bays_go(core);
}

fn hospital(core: &SimCore) -> usize {
    (core.allocator.buildings.iter()).position(|b| b.asset_id == WITH_BAYS).expect("it stands")
}

fn fetches(core: &SimCore) -> Vec<PatientFetch> {
    let row = (core.households.hospitals.rows().iter()).find(|row| row.building == hospital(core));
    row.expect("a hospital has a row").fetches().to_vec()
}

fn find(core: &SimCore, patient: AgentHandle) -> Option<PatientFetch> {
    fetches(core).into_iter().find(|fetch| fetch.who.agent == patient)
}

fn at(core: &SimCore, who: AgentHandle) -> usize {
    core.agents.resolve_agent(who).expect("it is here")
}

fn waits(core: &SimCore, patient: AgentHandle) -> bool {
    core.agents.ambulance_called(at(core, patient))
}

// Marks and fetches agree, with every other count.
fn recount(core: &SimCore) {
    assert_worker_counts_match_assignments(&core.agents, &core.allocator, &core.households);
    let out = core.households.hospitals.rows().iter().flat_map(|row| row.fetches());
    let mut out: Vec<_> =
        out.filter_map(|fetch| core.agents.resolve_agent(fetch.vehicle)).collect();
    out.sort_unstable();
    assert_eq!(out, ambulances(core), "each ambulance has its fetch");
}

// `count` residents fall ill at home, get beds at `hospital` and an ambulance is called for each.
fn call(core: &mut SimCore, hospital: usize, count: usize) -> Vec<AgentHandle> {
    let ill = fall_ill_at_home(core, count);
    assert_eq!(ill.len(), count);
    let ill: Vec<_> = ill.into_iter().map(|i| core.agents.agent_handle(i)).collect();
    for &patient in &ill {
        hospital_fixtures::call(core, at(core, patient), hospital);
    }
    recount(core);
    ill
}

fn until(core: &mut SimCore, what: &str, mut done: impl FnMut(&mut SimCore) -> bool) {
    for _ in 0..60_000 {
        if done(core) {
            return;
        }
        core.step_frame(FRAME_DT_S);
    }
    panic!("never: {what}");
}

fn until_on_the_road(core: &mut SimCore, patient: AgentHandle) {
    let ambulance = find(core, patient).unwrap().vehicle;
    until(core, "on the road", |core| core.agents.current_lane_id[at(core, ambulance)] != usize::MAX);
}

// Two ambulances for three patients: each stands in its bay, drives and holds that bay again at the
// end; the first patient lies in its bed then and the third is sent for. The second is not at home
// as its ambulance comes back, and goes to its bed itself.
fn it_comes_back_to_its_bay_with_its_patient(core: &mut SimCore) {
    let base = hospital(core);
    let patients = call(core, base, 3);
    let sent: Vec<_> = patients.iter().map(|&p| find(core, p).expect("called")).collect();
    assert!(patients.iter().all(|&p| waits(core, p)));
    assert!(!sent[0].vehicle.is_none() && !sent[1].vehicle.is_none() && sent[2].vehicle.is_none());
    assert_ne!(sent[0].bay, sent[1].bay);
    let card = hospital_card(core, base).unwrap();
    assert_eq!((card.ambulances, card.ambulances_out, card.waiting), (2, 2, 1));
    let care = |core: &SimCore, patient| CareState::of(at(core, patient), &core.agents);
    assert!(patients.iter().all(|&p| care(core, p) == Some(CareState::AwaitsAmbulance)));
    let base_bits = core.allocator.building_handles.handle(base).to_bits();
    // The bay `ambulance` holds.
    let bay_of = |core: &SimCore, ambulance: AgentHandle| {
        let mut docks = core.parking.building_docks(base_bits);
        // A dock names its last holder until the next one takes it.
        let held = docks.find(|&dock| {
            core.parking.dock_holder(dock) == ambulance && core.agents.holds_freight_dock(ambulance, dock)
        })?;
        core.parking.dock_anchor(held)
    };
    for fetch in &sent[..2] {
        assert_eq!(bay_of(core, fetch.vehicle), Some(fetch.bay));
    }
    let mut left = [false; 2];
    let mut held = [None; 2];
    let mut home = [true; 2];
    let mut at_home = [false; 3];
    until(core, "both are back", |core| {
        at_home[assert_drawn(core)] = true;
        let mut open = 2;
        for k in 0..2 {
            let Some(ambulance) = core.agents.resolve_agent(sent[k].vehicle) else {
                open -= 1;
                if home[k] {
                    home[k] = false;
                    let patient = at(core, patients[k]);
                    assert!(left[k] && held[k] == Some(sent[k].bay), "ambulance {k}: {left:?} {held:?}");
                    assert!(!waits(core, patients[k]) && find(core, patients[k]).is_none());
                    assert_eq!(core.agents.is_in_bed(patient), k == 0, "patient {k}");
                    assert_eq!(core.agents.care_building[patient], hospital(core));
                    if k == 0 {
                        assert_eq!(core.agents.activity[patient], ACTIVITY_CARE);
                        assert_eq!(care(core, patients[k]), Some(CareState::InBed));
                        assert!(find(core, patients[2]).is_none_or(|f| !f.vehicle.is_none()));
                    }
                    recount(core);
                }
                continue;
            };
            held[k] = bay_of(core, sent[k].vehicle);
            left[k] |= held[k].is_none();
            let trip = &core.agents.parking_trip[ambulance];
            if k == 1 && left[1] && trip.phase == ParkingTripPhase::PullIn {
                let patient = at(core, patients[1]);
                let elsewhere = (0..core.allocator.buildings.len())
                    .find(|&b| b != hospital(core) && b != core.agents.home_building[patient]);
                core.agents.agents.current_building[patient] = elsewhere.unwrap();
            }
        }
        open == 0
    });
    assert!(at_home[0] && at_home[1], "{at_home:?}");
    until(core, "the second is in its bed", |core| {
        // Its daily phase may have healed it there since.
        let i = at(core, patients[1]);
        core.agents.is_in_bed(i) || core.agents.ill[i] == 0
    });
    until(core, "the third is in its bed", |core| find(core, patients[2]).is_none());
    assert!(!waits(core, patients[2]));
    assert_eq!(assert_drawn(core), 2);
}

// A hospital on an island is called and nobody comes: the patient travels itself.
fn nobody_waits_without_a_road(core: &mut SimCore) {
    commit_road(core, (-450.0, 900.0), (-250.0, 900.0));
    let island = place_explicit(core, WITH_BAYS, Vector2::new(-350.0, 920.0)).unwrap();
    let handle = core.allocator.building_handles.handle(island);
    assert_eq!(core.parking.building_docks(handle.to_bits()).count(), 2);
    let patient = call(core, island, 1)[0];
    assert!(!waits(core, patient) && find(core, patient).is_none());
    assert_eq!(core.agents.care_building[at(core, patient)], island);
    assert_eq!(assert_drawn(core), 4);
    let island = core.allocator.building_handles.resolve(handle).unwrap();
    assert!(core.bulldoze_building(island));
    assert_eq!(assert_drawn(core), 2);
    recount(core);
}

// The illness of one waiting and of one fetched is over: neither waits, and the ambulance on the
// road comes home for nobody.
fn the_illness_ends_first(core: &mut SimCore) {
    let base = hospital(core);
    until(core, "every ambulance is at home", |core| fetches(core).is_empty());
    let patients = call(core, base, 3);
    until_on_the_road(core, patients[0]);
    let ambulance = find(core, patients[0]).unwrap().vehicle;
    let (catalog, tuning) =
        (load_runtime_economy_catalog().unwrap(), load_runtime_economy_tuning().unwrap());
    assert!(find(core, patients[2]).unwrap().vehicle.is_none());
    for patient in [patients[0], patients[2]] {
        let (i, day) = (at(core, patient), core.time.day_index);
        core.agents.agents.ill[i] += tuning.illness.days - core.agents.ill_day(i);
        let air = CityAir { config: &core.config, smoke: &core.pollution, noise: &core.noise };
        core.households.live_illness(
            i, day, &mut core.agents, &mut core.allocator, air, &catalog, &tuning,
            core.fiscal_policy.hospital_fee, &mut core.treasury.balance,
        );
        assert_eq!((core.agents.ill[i], core.agents.care_building[i]), (0, usize::MAX));
        assert!(find(core, patient).is_none());
        recount(core);
    }
    let out = fetches(core).into_iter().find(|fetch| fetch.vehicle == ambulance).unwrap();
    assert!(out.who.agent.is_none());
    until(core, "it comes home", |core| core.agents.resolve_agent(ambulance).is_none());
    recount(core);
    assert_drawn(core);
}

// The home goes with the ambulance under way: both are gone, and the undo gives the home back.
fn the_home_goes(core: &mut SimCore) {
    let base = hospital(core);
    until(core, "every ambulance is at home", |core| fetches(core).is_empty());
    let patient = call(core, base, 1)[0];
    until_on_the_road(core, patient);
    assert_eq!(assert_drawn(core), 1);
    let fetch = find(core, patient).unwrap();
    let home = core.agents.home_building[at(core, patient)];
    assert!(core.bulldoze_building(home));
    let quiet = |core: &SimCore| {
        assert!(core.agents.resolve_agent(fetch.vehicle).is_none());
        assert!(fetches(core).iter().all(|open| open.home != fetch.home && open.who.agent != patient));
        assert!(!waits(core, patient));
        recount(core);
    };
    quiet(core);
    assert_eq!(assert_drawn(core), 2);
    assert!(core.undo_action_internal());
    quiet(core);
    assert_ne!(core.agents.home_building[at(core, patient)], usize::MAX);
}

// The hospital goes with its ambulances under way and one patient waiting; the undo gives the beds
// back, without the ambulances' trips.
fn the_hospital_goes(core: &mut SimCore) {
    let base = hospital(core);
    until(core, "every ambulance is at home", |core| fetches(core).is_empty());
    let patients = call(core, base, 3);
    until_on_the_road(core, patients[0]);
    let rows = core.households.hospitals.rows().len();
    assert!(core.bulldoze_building(base));
    for undone in [false, true] {
        if undone {
            assert!(core.undo_action_internal());
            assert!(fetches(core).is_empty());
            core.publish_pending_building_site_changes();
        }
        assert_eq!(assert_drawn(core), if undone { 2 } else { 0 });
        assert_eq!(core.households.hospitals.rows().len(), rows - usize::from(!undone));
        assert!(ambulances(core).is_empty());
        for &patient in &patients {
            let bed = core.agents.care_building[at(core, patient)];
            assert_eq!((waits(core, patient), bed != usize::MAX), (false, undone));
        }
        recount(core);
    }
}

// The bays go with an ambulance under way and a patient waiting: that one travels itself, the other
// is brought to the door, and nobody waits from then on.
fn the_bays_go(core: &mut SimCore) {
    let base = hospital(core);
    let patients = call(core, base, 3);
    until_on_the_road(core, patients[0]);
    let ambulance = find(core, patients[0]).unwrap().vehicle;
    register(core, false);
    until(core, "its lot is laid without them", |core| {
        let base = core.allocator.building_handles.handle(hospital(core)).to_bits();
        core.parking.building_docks(base).next().is_none()
    });
    assert!(!waits(core, patients[2]) && waits(core, patients[0]));
    assert!(parked(core).is_empty());
    recount(core);
    let base = hospital(core);
    let next = call(core, base, 1)[0];
    assert!(!waits(core, next));
    until(core, "it comes back", |core| core.agents.resolve_agent(ambulance).is_none());
    assert!(!waits(core, patients[0]));
    recount(core);
}
