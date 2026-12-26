// SPDX-License-Identifier: GPL-3.0-or-later

//! Which log landings' piles look different (`ECON-82`): the change notice the drawn stacks hang on.
//!
//! What a site makes, a truck loads and a failed trip brings back goes through
//! [`BuildingAllocator::change_stock`], which notes a building with a pile bed when its stock
//! crosses into another number of stacks or another last one, every half load. The snapshot takes
//! the notes (`SimCore::show_changed_yards`), so nothing walks the buildings to find them.
//! Derived, never saved: a load, a placement and an asset reload note the landing when its bed is
//! planned.

use super::{Building, BuildingAllocator};
use crate::assets::asset::shown_stacks;
use crate::simulation::core::handles::Handle;
use crate::simulation::economy::definitions::ResourceRuntimeId;

impl BuildingAllocator {
    /// Adds `change` units of `resource` to the stock of the building at `index`, or takes
    /// `-change` out, never below zero, and notes a log landing whose pile looks different after
    /// it. O(1): the asset is looked up only when a half load is crossed, and a note is
    /// O(landings noted since the last snapshot).
    pub(crate) fn change_stock(&mut self, index: usize, resource: ResourceRuntimeId, change: f32) {
        let building = &mut self.buildings[index];
        let before = building.inventory_units(resource);
        if change < 0.0 {
            building.remove_inventory_units(resource, -change);
        } else {
            building.add_inventory_units(resource, change);
        }
        let after = building.inventory_units(resource);
        if shown_stacks(before, usize::MAX) == shown_stacks(after, usize::MAX) {
            return;
        }
        let piled = (self.registry.get(&building.asset_id))
            .and_then(|entry| entry.manifest.building.as_ref())
            .is_some_and(|asset| asset.pile_bed.is_some());
        if piled {
            self.mark_pile(self.building_handles.handle(index));
        }
    }

    /// Notes the pile of `building` as changed, once: its bed was planned anew or its stock
    /// crossed a half load. O(noted).
    pub(crate) fn mark_pile(&mut self, building: Handle<Building>) {
        if !self.changed_piles.contains(&building) {
            self.changed_piles.push(building);
        }
    }
}
