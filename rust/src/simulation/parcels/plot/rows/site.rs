// SPDX-License-Identifier: GPL-3.0-or-later

//! The one conversion of a row house's layout to floats (`docs/parcels.md` section 21.4a,
//! "Floats"): its anchors, surfaces and ways in the manifest's own types, asset-local metres, as
//! a reader of an authored site takes them (21.2), and each dwelling's way to the street, which
//! no authored site has. Boundary work: made at a placement, a load or a publication, never in a
//! tick.

use super::super::court::site_way;
use super::super::court::{local_dir, local_m, local_mm, site_anchor, site_lot, site_surface};
use super::super::{PLACE_LENGTH_MM, PLACE_WIDTH_MM, PlotSite};
use super::super::shops::ShopSurface;
use super::{RowInputs, RowLayout};
use crate::assets::AnchorType;
use crate::simulation::buildings::walk_plan::AssetStopWays;

/// A row house's generated plot as a site's readers take it: the house recipe's `PlotSite`, one
/// shape for every recipe, and each dwelling's way to the street.
#[derive(Clone, Debug)]
pub struct RowSite {
    /// The site. Its anchors in a fixed order, so saved place indices stay stable: the main
    /// entrance, the dwellings' entrances in the manifest's order (each the building's own, as
    /// authored), the car Driveways by aisle (`aisle`), the places `0 .. m`. Its door way is the
    /// main entrance's; each place's stop way ends at the main entrance too (one door a building,
    /// round P13r2: [`RowLayout::stop_way`]).
    pub site: PlotSite,
    /// Each dwelling entrance's way to the street, by anchor index (`1 .. e`), the door first
    /// (`AssetEntry::door_way`'s form). No reader: the site source carries one door way, the main
    /// entrance's, until a household has its own door (round P13r2's follow-up).
    pub entrance_ways: AssetStopWays,
}

impl RowLayout {
    /// The asset-local point, millimetres, of the point `[a, b]` of `R`: the inverse of
    /// `PlotNeed::place` on the layout's need (the need's turn is its own inverse). Exact. O(1).
    pub fn local_mm(&self, at: [i64; 2]) -> [i64; 2] {
        local_mm(&self.need(), at)
    }

    /// The asset-local point of `[a, b]` in metres: millimetres to `f64` metres, then `f32`.
    /// O(1).
    pub fn local_m(&self, at: [i64; 2]) -> [f32; 2] {
        local_m(&self.need(), at)
    }

    /// The one conversion out (21.4a, "Floats"): the layout's lot, anchors, surfaces and ways in
    /// the manifest's types, asset-local metres; the entrances are the asset's own anchors,
    /// cloned. A way's point equal to the one before it is left out; a way's door end is its
    /// entrance anchor's own position. Allocates the site's lists; O(places + columns +
    /// entrances).
    pub fn to_site(&self, row: &RowInputs) -> RowSite {
        let need = self.need();
        let lot = site_lot(&need);
        let inward = local_dir(&need, [0, 1]);
        let (e, aisles) = (row.entrances.len(), self.aisles());
        let mut anchors = Vec::with_capacity(e + usize::from(aisles) + usize::from(self.places()));
        anchors.extend(row.entrances.iter().cloned());
        for g in 0..aisles {
            let (at, width) = self.driveway(g);
            let p = self.local_m(at);
            anchors.push(site_anchor(
                AnchorType::Driveway,
                "aisle",
                p,
                inward,
                (width, None),
                "car",
            ));
        }
        for i in 0..self.places() {
            let (at, sign) = self.place_anchor(i);
            let forward = local_dir(&need, [sign, 0]);
            let size = (PLACE_WIDTH_MM, Some(PLACE_LENGTH_MM));
            let p = self.local_m(at);
            anchors.push(site_anchor(
                AnchorType::Parking,
                "",
                p,
                forward,
                size,
                "car",
            ));
        }
        let mut rects = Vec::new();
        self.surfaces(row, &mut rects);
        // the paths to its service doors (round P13m), after the layout's own paving: none
        // where a door's way crosses a wall or a garden's fence (`door_paths`' step 5)
        if !row.paths.is_empty() {
            let paving: Vec<[i64; 4]> = rects.iter().map(|s| s.rect).collect();
            let path = |rect| ShopSurface {
                rect,
                material: crate::assets::SiteSurfaceMaterial::Concrete,
                setback: false,
                name: "path",
            };
            let mut paths = Vec::new();
            (row.paths).pave(need.origin, self.building(), &paving, |r| paths.push(path(r)), |_, _| {});
            rects.extend(paths);
        }
        let surfaces = rects.iter().map(|s| site_surface(&need, s)).collect();
        // A way's door end is its entrance's own position, not its millimetre reading: the
        // walkers' way starts where the entrance cache puts a door, bit for bit (round P13c).
        let door = |j: usize| {
            let p = row.entrances[j].position;
            [p[0], p[2]]
        };
        let way = |points: &[[i64; 2]]| site_way(&need, points);
        let to_street = |j: usize| {
            let mut way = way(&self.door_way(j, row));
            if let Some(first) = way.first_mut() {
                *first = door(j);
            }
            way
        };
        let first_place = (e + usize::from(aisles)) as u32;
        let stop_ways = (0..self.places())
            .map(|i| {
                let mut way = way(&self.stop_way(i, row));
                if let Some(last) = way.last_mut() {
                    *last = door(0);
                }
                (first_place + u32::from(i), way)
            })
            .collect();
        let entrance_ways = (1..e).map(|j| (j as u32, to_street(j))).collect();
        RowSite {
            site: PlotSite {
                lot,
                anchors,
                surfaces,
                door_way: Some(to_street(0)),
                stop_ways,
            },
            entrance_ways,
        }
    }
}
