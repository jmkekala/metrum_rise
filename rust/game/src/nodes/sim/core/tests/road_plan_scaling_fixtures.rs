// SPDX-License-Identifier: GPL-3.0-or-later

//! The populated sites the locality checks of road edits and of yard outlines stand far around an
//! edit.

use super::*;
use crate::simulation::buildings::allocator::LandId;
use godot::prelude::Vector2;

// A populated site: `building` on a hand-made built parcel of the parcel book, the square one
// zoning cell wide centred on the building (`PARCEL-12` round Z3a: the rectangle store this
// seeded is gone), and its residents. The building goes in where it is given and is bound to
// its parcel as the allocator's placement binds one (`index_built_land`).
pub(super) fn insert_populated_site(core: &mut SimCore, mut building: Building) {
    use crate::simulation::parcels::book::BuiltRecord;
    use crate::simulation::parcels::land_use::LandUse;
    let p = Vector2::new(building.center_x, building.center_y);
    let half = core.config.zone_cell_m * 0.5;
    let mm = |m: f32| (f64::from(m) * 1000.0).round() as i64;
    let ([x0, z0], [x1, z1]) = ([p.x - half, p.y - half].map(mm), [p.x + half, p.y + half].map(mm));
    // counter-clockwise from the smallest vertex
    let polygon = vec![[x0, z0], [x1, z0], [x1, z1], [x0, z1]];
    core.adopt_parcel_book();
    let id = core.parcels.add_built(BuiltRecord {
        polygon: polygon.clone(),
        land_use: LandUse::ResidentialLow,
        build_generation: 0,
    });
    building.parcel_id = LandId::built(id);
    let index = core.allocator.buildings.len();
    for _ in 0..building.occupancy {
        core.agents.spawn_housed_agent(index, p.x, p.y);
    }
    core.allocator.buildings.push(building);
    core.allocator.building_handles.register_appended(index + 1);
    let handle = core.allocator.building_handles.handle(index);
    core.allocator.index_built_land(id, handle, &polygon);
}
