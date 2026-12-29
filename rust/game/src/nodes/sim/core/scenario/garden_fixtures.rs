// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `garden_cases` that other test modules use too.

use crate::nodes::sim::core::scenario::border_fixtures::ModuleKey;
use crate::nodes::sim::core::state::SimCore;
use crate::nodes::simulation_node::vegetation_api::is_hedge;
use crate::simulation::vegetation::edits::{AuthoredPlant, VegetationCell};

/// Every yard planting record (the gardens' and authored yards' areas) and every authored plant
/// standing that is not a hedge module, sorted.
pub(super) type Gardens = (Vec<((u64, u32), Vec<ModuleKey>)>, Vec<ModuleKey>);

fn plant_key(cell: VegetationCell, p: &AuthoredPlant) -> ModuleKey {
    (
        [cell.layer as i32, cell.x, cell.z],
        [p.x, p.z, p.yaw, p.scale].map(|v| (v + 0.0).to_bits()),
        p.species,
        p.variant,
    )
}

/// The town's gardens as a save keeps them: the records and the authored plants standing.
pub(super) fn gardens(core: &SimCore) -> Gardens {
    let records = (core.vegetation_edits.yard_planting())
        .map(|(&key, laid)| (key, laid.iter().map(|(c, p)| plant_key(*c, p)).collect()))
        .collect();
    let mut standing = Vec::new();
    for cell in core.vegetation_edits.sorted_cells() {
        for plant in core.vegetation_edits.cell(cell).1 {
            if !is_hedge(plant) {
                standing.push(plant_key(cell, plant));
            }
        }
    }
    standing.sort_unstable();
    (records, standing)
}
