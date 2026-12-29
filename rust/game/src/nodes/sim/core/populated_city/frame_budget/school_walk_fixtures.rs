// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `school_walk` that other test modules use too.

use crate::nodes::sim::core::frame::FRAME_DT_S;
use crate::nodes::sim::core::scenario::school;
use crate::nodes::sim::core::state::SimCore;
use crate::simulation::economy::agents::AGE_CHILD;
use crate::simulation::economy::agents::ages::age_on;

const SCHOOL_PLACES: usize = 150;

// One university per this many schools: four years of students to eleven of pupils.
const SCHOOLS_PER_UNIVERSITY: usize = 8;

// Days the city lives with its schools before the measured one: every child has a place after the
// first, and each later one brings a year of students.
const SETTLED_DAYS: u32 = 5;

/// Stages the scene `METRUM_PERF07_SCHOOLS` asks for, if any, and stops at a midnight.
pub(super) fn stage_from_env(core: &mut SimCore) {
    if let Ok(form) = std::env::var("METRUM_PERF07_SCHOOLS") {
        let walking = match form.as_str() {
            "walk" => true,
            "home" => false,
            other => panic!("METRUM_PERF07_SCHOOLS must be walk or home, not {other}"),
        };
        stage(core, walking);
    }
}

fn children_of_school_age(core: &SimCore) -> usize {
    let a = &core.agents;
    (0..a.len())
        .filter(|&i| {
            a.age_group[i] == AGE_CHILD
                && a.home_building[i] != usize::MAX
                && age_on(a.birth_day[i], core.time.day_index)
                    .is_some_and(|age| (7..=17).contains(&age))
        })
        .count()
}

pub(super) fn run_to(core: &mut SimCore, day: u32, minute: u16) {
    while (core.time.day_index, core.time.minute_of_day) < (day, minute) {
        core.step_frame(FRAME_DT_S);
    }
}

// Places `asset` near `at`: on free or zoned land, else where up to six of the nearest buildings
// stood. The city takes the same steps in both forms.
fn place_near(core: &mut SimCore, asset: &str, at: (f32, f32)) -> bool {
    for ring in 0..4 {
        for step in 0..(8 * ring).max(1) {
            let angle = step as f32 / (8 * ring).max(1) as f32 * std::f32::consts::TAU;
            let r = 30.0 * ring as f32;
            let (x, z) = (at.0 + r * angle.cos(), at.1 + r * angle.sin());
            if core.place_service_building_internal(asset, x, z).is_ok() {
                return true;
            }
        }
    }
    for _ in 0..6 {
        let nearest = (core.allocator.buildings.iter().enumerate())
            .filter(|&(index, _)| core.allocator.household_capacity(index) > 0)
            .min_by(|(_, a), (_, b)| {
                let away = |x: f32, z: f32| (x - at.0).hypot(z - at.1);
                away(a.center_x, a.center_y).total_cmp(&away(b.center_x, b.center_y))
            })
            .map(|(index, b)| (index, (b.center_x, b.center_y)));
        let Some((index, (x, z))) = nearest else {
            return false;
        };
        core.bulldoze_building(index);
        for (dx, dz) in [(0.0, 0.0), (10.0, 0.0), (-10.0, 0.0), (0.0, 10.0), (0.0, -10.0)] {
            if core.place_service_building_internal(asset, x + dx, z + dz).is_ok() {
                return true;
            }
        }
    }
    false
}

/// Opens schools for every child, spread evenly over the homes, and a university per eight, lets
/// the city live [`SETTLED_DAYS`] with its pupils at home, and stops at a midnight with them
/// `walking` or not from that evening on: both forms measure the same city.
fn stage(core: &mut SimCore, walking: bool) {
    core.allocator.registry.register(
        "schools",
        school("town", "education", Some(("school_town", 15))),
        String::new(),
    );
    core.allocator.registry.register(
        "schools",
        school("university", "education", Some(("university", 52))),
        String::new(),
    );
    core.refresh_after_asset_registry();
    let schools = children_of_school_age(core).div_ceil(SCHOOL_PLACES) * 5 / 4 + 1;
    let universities = schools.div_ceil(SCHOOLS_PER_UNIVERSITY);
    // The homes from west to east, cut into columns, each cut from north to south.
    let mut homes: Vec<(f32, f32)> = (core.allocator.buildings.iter().enumerate())
        .filter(|&(index, _)| core.allocator.household_capacity(index) > 0)
        .map(|(_, b)| (b.center_x, b.center_y))
        .collect();
    let total = schools + universities;
    let columns = (total as f32).sqrt().ceil() as usize;
    homes.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let mut spots = Vec::new();
    let width = homes.len().div_ceil(columns);
    for (c, column) in homes.chunks_mut(width).enumerate() {
        column.sort_unstable_by(|a, b| a.1.total_cmp(&b.1).then(a.0.total_cmp(&b.0)));
        let rows = total / columns + usize::from(c < total % columns);
        spots.extend((0..rows).map(|row| column[(2 * row + 1) * column.len() / (2 * rows)]));
    }
    let every = total / universities;
    core.agents.pupils_stay_home = true;
    let mut placed = [0; 2];
    for (n, spot) in spots.into_iter().enumerate() {
        let university = n % every == every / 2 && placed[1] < universities;
        let asset = if university { "schools:university" } else { "schools:town" };
        placed[usize::from(university)] += usize::from(place_near(core, asset, spot));
    }
    let day = core.time.day_index + SETTLED_DAYS;
    run_to(core, day, 20 * 60);
    core.agents.pupils_stay_home = !walking;
    run_to(core, day + 1, 0);
    let a = &core.agents;
    let with_place = (0..a.len()).filter(|&i| a.school_building[i] != usize::MAX);
    let students = with_place.clone().filter(|&i| a.education[i] != 0).count();
    eprintln!(
        "SCHOOL_SCENE walking {walking} residents {} schools {} universities {} of_school_age {} \
         pupils {} students {students}",
        a.len(),
        placed[0],
        placed[1],
        children_of_school_age(core),
        with_place.count() - students,
    );
}
