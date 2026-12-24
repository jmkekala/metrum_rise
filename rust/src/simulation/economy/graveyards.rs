// SPDX-License-Identifier: GPL-3.0-or-later

//! The graves of the city's cemeteries (`ECON-74`, `docs/economy.md#cemeteries-econ-74`): a death
//! takes a grave of the nearest yard with a free one and holds it for [`GRAVE_REST_DAYS`] days;
//! with no free grave it counts as buried outside the city. Burials move no money: the city pays
//! a cemetery's workers and electricity, as a utility's.

use crate::simulation::buildings::allocator::BuildingAllocator;
use std::collections::HashMap;

/// Days a grave is taken: one buried on day `d` is free again from the start of day `d` + 25.
pub(crate) const GRAVE_REST_DAYS: usize = 25;

/// The `service_class` of a building that has a yard.
pub(crate) const CEMETERY_SERVICE_CLASS: &str = "cemetery";

/// One cemetery's graves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Yard {
    /// The cemetery's building index.
    pub(crate) building: usize,
    /// Graves taken, by the day of the burial modulo [`GRAVE_REST_DAYS`]. Saved.
    pub(crate) ring: [u16; GRAVE_REST_DAYS],
    // The ring's sum.
    used: u32,
    // What the asset's beds hold (`AssetRegistry::graves`), at most `GRAVES_MAX`, so no ring entry
    // overflows; 0 while the asset is missing.
    graves: u32,
}

impl Yard {
    /// The saved row of `building`, its graves unknown until [`Graveyards::refresh`].
    pub(crate) fn restore(building: usize, ring: [u16; GRAVE_REST_DAYS]) -> Self {
        let used = ring.iter().map(|&taken| u32::from(taken)).sum();
        Self { building, ring, used, graves: 0 }
    }

    /// Graves taken now. O(1).
    #[cfg(test)]
    pub(crate) fn used(&self) -> u32 {
        self.used
    }

    /// Graves the yard holds. O(1).
    #[cfg(test)]
    pub(crate) fn graves(&self) -> u32 {
        self.graves
    }

    fn read_graves(&mut self, allocator: &BuildingAllocator) {
        let asset = &allocator.buildings[self.building].asset_id;
        self.graves = allocator.registry.graves(asset);
    }
}

/// Every cemetery's graves and the deaths that found none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Graveyards {
    // One a placed cemetery, in building index order.
    yards: Vec<Yard>,
    /// Deaths buried outside the city because no yard had a free grave, today and yesterday.
    /// Saved.
    pub(crate) outside_full: [u32; 2],
}

impl Graveyards {
    /// Saved rows, in building index order, and outside counts.
    pub(crate) fn restore(yards: Vec<Yard>, outside_full: [u32; 2]) -> Self {
        debug_assert!(yards.is_sorted_by(|a, b| a.building < b.building));
        Self { yards, outside_full }
    }

    /// The yards in building index order.
    pub(crate) fn yards(&self) -> &[Yard] {
        &self.yards
    }

    /// Gives `building`, just placed or put back by an undo, an empty yard if it is a cemetery.
    /// O(yards) plus the asset's grave plan.
    pub(crate) fn place(&mut self, building: usize, allocator: &BuildingAllocator) {
        if is_cemetery(allocator, building)
            && let Err(at) = self.yards.binary_search_by_key(&building, |yard| yard.building)
        {
            let mut yard = Yard::restore(building, [0; GRAVE_REST_DAYS]);
            yard.read_graves(allocator);
            self.yards.insert(at, yard);
        }
    }

    /// Reads every yard's graves again after a load or a change of the asset registry, and gives
    /// a yard to a building that became a cemetery with it. O(buildings) registry lookups.
    pub(crate) fn refresh(&mut self, allocator: &BuildingAllocator) {
        for yard in &mut self.yards {
            yard.read_graves(allocator);
        }
        for building in 0..allocator.buildings.len() {
            self.place(building, allocator);
        }
    }

    /// Drops the yard of `building`, which is being removed. O(yards).
    pub(crate) fn remove(&mut self, building: usize) {
        self.yards.retain(|yard| yard.building != building);
    }

    /// Follows the building indices of `mapping`, old to new. O(yards), sorted again only when
    /// one moved.
    pub(crate) fn remap(&mut self, mapping: &HashMap<usize, usize>) {
        let mut moved = false;
        for yard in &mut self.yards {
            if let Some(&new) = mapping.get(&yard.building) {
                yard.building = new;
                moved = true;
            }
        }
        if moved {
            self.yards.sort_unstable_by_key(|yard| yard.building);
        }
    }

    /// Buries a resident of the building `home` who died on `day`: in the yard with a free grave
    /// nearest the home in a straight line, ties to the lower building index; one without a home
    /// in the first yard with a free grave. Returns the yard's building, or none when every grave
    /// is taken and the death counts as buried outside. O(yards), no allocation.
    pub(crate) fn bury(
        &mut self,
        home: usize,
        day: u32,
        allocator: &BuildingAllocator,
    ) -> Option<usize> {
        let position = |building: usize| {
            let building = allocator.buildings.get(building)?;
            Some([building.center_x, building.center_y])
        };
        let home = position(home);
        let mut nearest: Option<(f32, usize)> = None;
        for (index, yard) in self.yards.iter().enumerate() {
            if yard.used >= yard.graves {
                continue;
            }
            let distance = match (home, position(yard.building)) {
                (Some([x, y]), Some([yard_x, yard_y])) => (yard_x - x).powi(2) + (yard_y - y).powi(2),
                _ => 0.0,
            };
            if nearest.is_none_or(|(best, _)| distance < best) {
                nearest = Some((distance, index));
            }
        }
        let Some((_, index)) = nearest else {
            self.outside_full[0] += 1;
            return None;
        };
        let yard = &mut self.yards[index];
        yard.ring[day as usize % GRAVE_REST_DAYS] += 1;
        yard.used += 1;
        Some(yard.building)
    }

    /// The city's day close as `day` starts, before its first burial: the graves taken 25 days
    /// ago are free and today's outside count becomes yesterday's. O(yards).
    pub(crate) fn close_day(&mut self, day: u32) {
        for yard in &mut self.yards {
            let freed = std::mem::take(&mut yard.ring[day as usize % GRAVE_REST_DAYS]);
            yard.used -= u32::from(freed);
        }
        self.outside_full = [0, self.outside_full[0]];
    }
}

// Whether `building`'s asset is a city service of the cemetery class. O(1).
fn is_cemetery(allocator: &BuildingAllocator, building: usize) -> bool {
    let asset = &allocator.buildings[building].asset_id;
    allocator.registry.is_city_service_asset(asset)
        && allocator.registry.service_class(asset).map(str::trim) == Some(CEMETERY_SERVICE_CLASS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::buildings::allocator::indexed_test_building;
    use crate::simulation::zoning::ZoneType;

    // A building at each `(x, y)` and a yard of `graves` at each of `yards`' buildings.
    fn world(at: &[(f32, f32)], yards: &[(usize, u32)]) -> (BuildingAllocator, Graveyards) {
        let mut allocator = BuildingAllocator::new();
        for &(x, y) in at {
            let mut building = indexed_test_building("test:any".into(), ZoneType::None, 0);
            (building.center_x, building.center_y) = (x, y);
            allocator.buildings.push(building);
        }
        let yards = (yards.iter())
            .map(|&(building, graves)| Yard {
                graves,
                ..Yard::restore(building, [0; GRAVE_REST_DAYS])
            })
            .collect();
        (allocator, Graveyards::restore(yards, [0; 2]))
    }

    fn used(graveyards: &Graveyards) -> Vec<(usize, u32)> {
        (graveyards.yards().iter()).map(|yard| (yard.building, yard.used())).collect()
    }

    // Two yards fill each from its own side, a tie goes to the lower building index, a full yard
    // sends its dead to the other, and only a death that finds both full counts as outside. A
    // resident without a home takes the first yard with room. No burial allocates: the rows stay
    // where they are.
    #[test]
    fn a_death_takes_the_nearest_free_grave() {
        // Homes at 0, 100, 200 and 90 m, yards at 0 and 200 m.
        let at = [(0.0, 0.0), (100.0, 0.0), (200.0, 0.0), (90.0, 0.0), (200.0, 9.0), (0.0, 9.0)];
        let (allocator, mut graveyards) = world(&at, &[(4, 3), (5, 3)]);
        let rows = graveyards.yards.as_ptr();
        let mut bury = |home: usize| graveyards.bury(home, 7, &allocator);
        assert_eq!([bury(0), bury(2), bury(3)], [Some(5), Some(4), Some(5)]);
        assert_eq!(bury(1), Some(4), "as near to both");
        assert_eq!(bury(usize::MAX), Some(4), "no home");
        assert_eq!(bury(2), Some(5), "its own is full");
        assert_eq!([bury(0), bury(usize::MAX)], [None, None]);
        assert_eq!((used(&graveyards), graveyards.outside_full), (vec![(4, 3), (5, 3)], [2, 0]));
        assert_eq!(rows, graveyards.yards.as_ptr());
        graveyards.close_day(8);
        assert_eq!(graveyards.outside_full, [0, 2]);
    }

    // One burial a day in a yard of 30: a grave taken on day `d` counts to the end of day `d` + 24
    // and is free as day `d` + 25 starts, so the yard never holds more than 25.
    #[test]
    fn a_grave_is_free_again_on_the_twenty_fifth_day() {
        let (allocator, mut graveyards) = world(&[(0.0, 0.0), (0.0, 9.0)], &[(1, 30)]);
        for day in 40..70_u32 {
            graveyards.close_day(day);
            graveyards.bury(0, day, &allocator);
            assert_eq!(used(&graveyards), [(1, (day - 39).min(25))], "day {day}");
        }
        for day in 70..=94 {
            graveyards.close_day(day);
            assert_eq!(used(&graveyards), [(1, 94 - day)], "day {day}");
        }
        assert_eq!(graveyards.outside_full, [0; 2]);
    }

    // Swap-removes and an undo's reverse move: each row goes with its building, in index order.
    #[test]
    fn the_rows_follow_their_buildings() {
        let (allocator, mut graveyards) = world(&[(0.0, 0.0); 9], &[(2, 5), (4, 5), (8, 5)]);
        for (yard, burials) in [(0, 1), (1, 2), (2, 3)] {
            graveyards.yards[yard].ring[3] = burials;
            graveyards.yards[yard].used = u32::from(burials);
        }
        graveyards.remove(2);
        graveyards.remap(&HashMap::from([(8, 2)]));
        assert_eq!(used(&graveyards), [(2, 3), (4, 2)]);
        // Buildings without a yard change nothing.
        graveyards.remove(0);
        graveyards.remap(&HashMap::from([(7, 0)]));
        assert_eq!(used(&graveyards), [(2, 3), (4, 2)]);
        graveyards.remap(&HashMap::from([(2, 8)]));
        graveyards.place(2, &allocator);
        assert_eq!(used(&graveyards), [(4, 2), (8, 3)], "not a cemetery");
    }
}
