// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `school_cases` that other test modules use too.

use super::school;
use crate::nodes::sim::core::frame::FRAME_DT_S;
use crate::nodes::sim::core::state::SimCore;

pub(super) const SMALL: &str = "schools:small";
pub(super) const TOWN: &str = "schools:town";
pub(super) const UNIVERSITY: &str = "schools:university";
pub(super) const PROFESSORS: &str = "schools:professors";
pub(super) const COLLEGE: &str = "schools:college";
pub(super) const HOSPITAL: &str = "hospitals:city";
// On the trunk west of the homes, and on a street of its own north-east of them.
pub(super) const AT: [(f32, f32); 2] = [(-450.0, 8.0), (208.0, 550.0)];

// Registers the school assets the tests place.
pub(super) fn register_schools(core: &mut SimCore) {
    for (name, class, profile) in [
        ("small", "education", Some(("school_test", 3))),
        ("town", "education", Some(("school_town", 15))),
        ("university", "education", Some(("university", 52))),
        ("professors", "education", Some(("school_professors", 15))),
        ("college", "education", Some(("university_test", 1))),
        ("bare", "education", None),
        ("utility", "education", Some(("water_plant_basic", 9))),
        ("parks", "parks", Some(("school_town", 15))),
    ] {
        core.allocator.registry.register(
            "schools",
            school(name, class, profile),
            String::new(),
        );
    }
    core.refresh_after_asset_registry();
}

// Registers hospitals on the lot of a school: a whole one and three the rule refuses (`CIV-04`).
pub(super) fn register_hospitals(core: &mut SimCore) {
    for (name, class, profile) in [
        ("city", "healthcare", Some(("hospital_city", 60))),
        ("bare", "healthcare", None),
        ("utility", "healthcare", Some(("water_plant_basic", 9))),
        ("parks", "parks", Some(("hospital_city", 60))),
    ] {
        let registry = &mut core.allocator.registry;
        registry.register("hospitals", school(name, class, profile), String::new());
    }
    core.refresh_after_asset_registry();
}

pub(super) fn place(core: &mut SimCore, asset: &str, (x, z): (f32, f32)) -> usize {
    core.place_service_building_internal(asset, x, z).unwrap()
}

pub(super) fn patients_of(core: &SimCore, hospital: usize) -> Vec<usize> {
    (0..core.agents.len())
        .filter(|&i| core.agents.care_building[i] == hospital)
        .collect()
}

pub(super) fn pupils_of(core: &SimCore, school: usize) -> Vec<usize> {
    (0..core.agents.len())
        .filter(|&i| core.agents.school_building[i] == school)
        .collect()
}

pub(super) fn run_to_hour(core: &mut SimCore, day: u32, hour: u16) {
    while (core.time.day_index, core.time.minute_of_day) < (day, hour * 60) {
        core.step_frame(FRAME_DT_S);
    }
}
