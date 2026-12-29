// SPDX-License-Identifier: GPL-3.0-or-later

//! `query SAVE plants|edges` (`BUILD-06` F3): per building, what its yard laid and where its
//! paving's edges stand. `plants`: the yard hedge's modules and the planting areas' plants the
//! save records for the building, and how many of each stand inside its parts' plan boxes (the
//! ground the box called wall before the footprint), and its garden members (`VEG-41`: the
//! planted plants that are a garden member, each as its name and place, round V41c's stills),
//! and the generator's trees standing on its lot (`wild`, `VEG-44`).
//! `edges`: the kerb and flush stretches the
//! lot edge planner gives its paving as placed, their metres, and the metres whose middle lies
//! inside a part's box. Rows by building index; read from the vegetation edits' yard records,
//! the site's walls and `lot_edge_stretches`, never decided here.

use crate::assets::SiteSurfaceEdge;
use crate::nodes::sim::core::SimCore;
use crate::nodes::simulation_node::vegetation_api::wild_trees_on;
use crate::simulation::vegetation::edits::{AuthoredPlant, garden_member};
use godot::prelude::Vector2;
use serde_json::{Value, json};

// Whether `p` lies inside one of building `idx`'s part boxes.
fn in_box(core: &SimCore, idx: usize, p: Vector2) -> bool {
    core.allocator.building_sites[idx].in_structure_box(p)
}

/// One row per building with a yard record or a site: hedge modules and planted plants, each
/// with how many stand in the boxes, and the planted garden members as `[name, x, z]`.
pub(super) fn plants(core: &SimCore) -> (Vec<Value>, Value) {
    let allocator = &core.allocator;
    let edits = &core.vegetation_edits;
    let mut rows = Vec::new();
    let (mut hedge_total, mut planted_total, mut garden_total) = (0, 0, 0);
    for (idx, building) in allocator.buildings.iter().enumerate() {
        let count = |laid: Option<&Vec<(_, AuthoredPlant)>>| {
            laid.map_or((0, 0), |laid| {
                let boxed = laid
                    .iter()
                    .filter(|(_, plant)| in_box(core, idx, Vector2::new(plant.x, plant.z)))
                    .count();
                (laid.len(), boxed)
            })
        };
        let [hedges, planted] = allocator.yard_key(idx).map_or([None, None], |key| edits.yard_record(key));
        let garden: Vec<Value> = (planted.into_iter().flatten())
            .filter_map(|(_, p)| garden_member(p.species, p.variant).map(|m| json!([m.name, p.x, p.z])))
            .collect();
        garden_total += garden.len();
        let (hedge, hedge_boxed) = count(hedges);
        let (planted, planted_boxed) = count(planted);
        hedge_total += hedge;
        planted_total += planted;
        let wild = wild_trees_on(core, &allocator.building_sites[idx].lot_footprint_world);
        rows.push(json!({"building": idx, "asset": building.asset_id, "hedge": hedge,
            "hedge_in_box": hedge_boxed, "planted": planted, "planted_in_box": planted_boxed,
            "garden": garden, "wild": wild}));
    }
    let summary = json!({"buildings": rows.len(), "hedge": hedge_total, "planted": planted_total,
        "garden": garden_total});
    (rows, summary)
}

/// One row per building with paving: its kerb and flush stretches' counts and metres, and the
/// metres whose middle lies in a part's box.
pub(super) fn edges(core: &SimCore) -> (Vec<Value>, Value) {
    let allocator = &core.allocator;
    let mut rows = Vec::new();
    for idx in 0..allocator.buildings.len() {
        let id = allocator.building_handles.handle(idx).to_bits();
        let stretches = core.lot_edge_stretches(id);
        if stretches.is_empty() {
            continue;
        }
        let mut row = json!({"building": idx, "asset": allocator.buildings[idx].asset_id});
        for (name, kind) in [("kerb", SiteSurfaceEdge::Kerb), ("flush", SiteSurfaceEdge::Flush)] {
            let (mut count, mut metres, mut boxed) = (0, 0.0_f32, 0.0_f32);
            for stretch in stretches.iter().filter(|s| s.kind == kind) {
                let [a, b] = [stretch.from, stretch.to].map(|[x, z]| Vector2::new(x, z));
                let length = a.distance_to(b);
                count += 1;
                metres += length;
                if in_box(core, idx, (a + b) * 0.5) {
                    boxed += length;
                }
            }
            row[name] = json!(count);
            row[format!("{name}_m")] = json!((metres * 100.0).round() / 100.0);
            row[format!("{name}_in_box_m")] = json!((boxed * 100.0).round() / 100.0);
        }
        rows.push(row);
    }
    let summary = json!({"buildings": rows.len()});
    (rows, summary)
}
