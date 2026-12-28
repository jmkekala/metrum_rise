// SPDX-License-Identifier: GPL-3.0-or-later

//! Where the gyms are, for the bodies of the walkers who live near one. Presentation only:
//! derived from the buildings, never saved and never read by the simulation.

use crate::simulation::buildings::allocator::BuildingAllocator;

/// The gym of the bundled Leisure pack.
const GYM_ASSET_ID: &str = "leisure:building.parks.leposyke";
/// Homes this near a gym feel it in full, metres.
const FULL_M: f32 = 200.0;
/// Homes this far from every gym do not feel it, metres.
const REACH_M: f32 = 700.0;

/// The finished gyms' centres, looked up again when the buildings change.
#[derive(Default)]
pub(crate) struct Gyms {
    seen: Option<(u64, usize)>,
    centres: Vec<[f32; 2]>,
    // Their rows, and scratch for the rows that changed.
    rows: Vec<usize>,
    changed: Vec<usize>,
}

impl Gyms {
    /// O(buildings) after a change that touched a gym or could not name its buildings, O(changed
    /// buildings) after any other, else one compare.
    pub(super) fn refresh(&mut self, allocator: &BuildingAllocator) {
        let now = (allocator.building_ref_revision(), allocator.buildings.len());
        if self.seen == Some(now) {
            return;
        }
        let is_gym = |i: usize| {
            (allocator.buildings.get(i)).is_some_and(|b| b.asset_id == GYM_ASSET_ID && !b.broken)
        };
        let before = self.seen.replace(now);
        if let Some((revision, count)) = before
            && count <= now.1
            && allocator.building_changes_since(revision, &mut self.changed)
            && !(self.changed.iter().copied())
                .chain(count..now.1)
                .any(|i| is_gym(i) || self.rows.contains(&i))
        {
            return;
        }
        self.rows.clear();
        self.rows.extend((0..allocator.buildings.len()).filter(|&i| is_gym(i)));
        self.centres.clear();
        self.centres.extend(self.rows.iter().map(|&i| {
            let building = &allocator.buildings[i];
            [building.center_x, building.center_y]
        }));
    }

    /// How much of a gym the residents of building `home` have, 0 to 1. O(gyms).
    pub(super) fn near(&self, allocator: &BuildingAllocator, home: usize) -> f32 {
        if self.centres.is_empty() {
            return 0.0;
        }
        let Some(home) = allocator.buildings.get(home) else {
            return 0.0;
        };
        self.share([home.center_x, home.center_y])
    }

    fn share(&self, [x, z]: [f32; 2]) -> f32 {
        let nearest = self
            .centres
            .iter()
            .map(|gym| (gym[0] - x).hypot(gym[1] - z))
            .fold(f32::INFINITY, f32::min);
        ((REACH_M - nearest) / (REACH_M - FULL_M)).clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nearest_gym_counts_and_fades_with_distance() {
        let mut gyms = Gyms::default();
        assert_eq!(gyms.share([0.0, 0.0]), 0.0);
        gyms.centres = vec![[0.0, 0.0], [2_000.0, 0.0]];
        assert_eq!(gyms.share([150.0, 0.0]), 1.0);
        assert_eq!(gyms.share([1_900.0, 0.0]), 1.0);
        assert!((gyms.share([450.0, 0.0]) - 0.5).abs() < 1e-4);
        assert_eq!(gyms.share([1_000.0, 0.0]), 0.0);
    }

    #[test]
    fn the_bundled_gym_is_the_one_looked_for() {
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../godot/bootstrap/mods/leisure/assets/building.parks.leposyke/asset.toml");
        let text = std::fs::read_to_string(manifest).unwrap();
        let id = GYM_ASSET_ID.strip_prefix("leisure:").unwrap();
        assert!(text.contains(&format!("asset_id = \"{id}\"")));
    }
}
