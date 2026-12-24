// SPDX-License-Identifier: GPL-3.0-or-later

//! Geometry inspection for the parking bridge and local source-product checks.

use super::*;

impl ParkingSystem {
    /// Ordered source products and stable identities for topology/locality acceptance only.
    pub(crate) fn source_bays(&self, source: PlaceSource) -> Vec<(u64, Bay)> {
        let mut result: Vec<_> = self
            .sources
            .get(&source)
            .into_iter()
            .flatten()
            .map(|&h| {
                let p = self.place_handles.resolve(h).expect("source bay");
                (
                    h.to_bits(),
                    Bay {
                        identity: self.places.identity[p],
                        position: self.places.position[p],
                        path: self.places.path[p],
                        heading: self.places.heading[p],
                        width: self.places.width[p],
                        length: self.places.length[p],
                    },
                )
            })
            .collect();
        result.sort_unstable_by_key(|(_, bay)| bay.identity);
        result
    }

    /// Who hosts each place of `building`'s door's list, in the list's order.
    pub(crate) fn listed_sources(&self, building: u64) -> Vec<PlaceSource> {
        self.candidates
            .get(&building)
            .into_iter()
            .flat_map(|list| &list.entries)
            .filter_map(|entry| self.source_of(entry.place))
            .collect()
    }

    /// Who hosts `place`.
    pub(crate) fn source_of(&self, place: Handle<Place>) -> Option<PlaceSource> {
        self.place_handles.resolve(place).map(|p| self.places.source[p])
    }

    /// Stands a car of no household on the free `place` and returns it.
    pub(crate) fn occupy_for_test(&mut self, place: Handle<Place>) -> Handle<Vehicle> {
        self.vehicles.push(Vehicle {
            home: [0.0; 2],
            home_building: u64::MAX,
            owner: u64::MAX,
            borrower: Handle::NONE,
            moving: false,
            retired_places: [Handle::NONE; 3],
            place: Handle::NONE,
            reserved: Handle::NONE,
            model: 0,
            colour: 0,
        });
        self.vehicle_handles.register_appended(self.vehicles.len());
        let car = self.vehicle_handles.handle(self.vehicles.len() - 1);
        assert!(self.occupy(car, place));
        car
    }

    /// Bitwise digest of every place row's source, activity and geometry, in source and
    /// identity order, independent of dense row order: the product a lot-proof refactor must
    /// keep (`PARK-19`). O(places log places), test builds only.
    pub(crate) fn place_product_hash(&self) -> u64 {
        let mut rows: Vec<_> = (0..self.places.len())
            .map(|p| {
                let mut words = vec![
                    u64::from(self.places.active[p]),
                    self.places.identity[p][0],
                    self.places.identity[p][1],
                    u64::from(self.places.heading[p].to_bits()),
                    u64::from(self.places.width[p].to_bits()),
                    u64::from(self.places.length[p].to_bits()),
                ];
                words.extend(self.places.position[p].map(|v| u64::from(v.to_bits())));
                words.extend(self.places.path[p].iter().flatten().map(|v| u64::from(v.to_bits())));
                // A long way (`PARK-25`) adds its points; a row without one hashes as before.
                words.extend(self.place_way(p).iter().flatten().map(|v| u64::from(v.to_bits())));
                (self.places.source[p], self.places.identity[p], words)
            })
            .collect();
        rows.sort_unstable_by_key(|row| (row.0, row.1));
        let source_words = |source: PlaceSource| match source {
            PlaceSource::Building { building, anchor } => [0, building, u64::from(anchor)],
            PlaceSource::Kerb { edge, right } => [1, u64::from(edge), u64::from(right)],
            PlaceSource::Dock { building, anchor } => [2, building, u64::from(anchor)],
        };
        rows.iter()
            .flat_map(|(source, _, words)| source_words(*source).into_iter().chain(words.iter().copied()))
            .fold(rows.len() as u64, |hash, word| {
                crate::simulation::core::stable_hash64(hash ^ word)
            })
    }
}
