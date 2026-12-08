// SPDX-License-Identifier: GPL-3.0-or-later

//! The one conversion of a shop's layout to floats (`docs/parcels.md` section 21.4, "Floats"):
//! its anchors, surfaces and ways in the manifest's own types, asset-local metres, as a reader of
//! an authored site takes them (21.2). Boundary work: made at a placement, a load or a
//! publication, never in a tick.

use super::super::PLACE_LENGTH_MM;
use super::super::court::{
    local_dir, local_m, local_mm, site_anchor, site_lot, site_surface, site_way,
};
use super::{BAY_LENGTH_MM, BAY_WIDTH_MM, LANE_MM, ShopInputs, ShopLayout};
use crate::assets::asset::BayStand;
use crate::assets::{Anchor, AnchorType, SiteSurface};
use crate::simulation::buildings::walk_plan::AssetStopWays;

/// A shop's generated plot as a site's readers take it, asset-local `[x, z]` metres (21.2):
/// what an authored site gives from its manifest, made from the layout instead.
#[derive(Clone, Debug)]
pub struct ShopSite {
    /// The lot: the recipe rectangle `R` (its need `W x D`) as its `[min, max]` corners.
    pub lot: [[f32; 2]; 2],
    /// The anchors in a fixed order, so saved place and dock indices stay stable: the main
    /// entrance (the building's own, as authored), the car Driveways by aisle, the freight
    /// Driveway when docked, the places `0 .. m`, the loading bay when docked.
    pub anchors: Vec<Anchor>,
    /// The paving, in [`ShopLayout::surfaces`]' order, each wound positively in `[x, z]`.
    pub surfaces: Vec<SiteSurface>,
    /// The main entrance's way to the street, the door first (`AssetEntry::door_way`'s form).
    pub door_way: Option<Box<[[f32; 2]]>>,
    /// Each place's way to the door, by anchor index, the stop first and the door last
    /// (`AssetEntry::stop_ways`' form).
    pub stop_ways: AssetStopWays,
}

impl ShopLayout {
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

    /// The one conversion out (21.4, "Floats"): the layout's lot, anchors, surfaces and ways in
    /// the manifest's types, asset-local metres; the main entrance is the asset's own anchor,
    /// cloned. A way's point equal to the one before it is left out. Allocates the site's lists;
    /// O(places + columns).
    pub fn to_site(&self, shop: &ShopInputs) -> ShopSite {
        let need = self.need();
        let lot = site_lot(&need);
        let inward = local_dir(&need, [0, 1]);
        let docked = self.lane().is_some();
        let aisles = self.aisles();
        let mut anchors = Vec::with_capacity(
            1 + usize::from(aisles) + usize::from(self.places()) + 2 * usize::from(docked),
        );
        anchors.push(shop.entrance.clone());
        for g in 0..aisles {
            let (at, width) = self.driveway(g);
            let (p, d) = (self.local_m(at), (width, None));
            anchors.push(site_anchor(
                AnchorType::Driveway,
                "aisle",
                p,
                inward,
                d,
                "car",
            ));
        }
        if let Some(door) = self.loading_door() {
            let (p, d) = (self.local_m([door[0], 0]), (LANE_MM, None));
            anchors.push(site_anchor(
                AnchorType::Driveway,
                "gate",
                p,
                inward,
                d,
                "freight",
            ));
        }
        for i in 0..self.places() {
            let (at, sign) = self.place_anchor(i);
            let forward = local_dir(&need, [sign, 0]);
            let size = (super::super::PLACE_WIDTH_MM, Some(PLACE_LENGTH_MM));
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
        if let Some(at) = self.bay_anchor() {
            let size = (BAY_WIDTH_MM, Some(BAY_LENGTH_MM));
            let p = self.local_m(at);
            let mut bay = site_anchor(AnchorType::LoadingBay, "dock", p, inward, size, "freight");
            bay.stand = Some(BayStand::TailIn);
            anchors.push(bay);
        }
        let mut rects = Vec::new();
        self.surfaces(&mut rects);
        let surfaces = rects.iter().map(|s| site_surface(&need, s)).collect();
        let way = |points: &[[i64; 2]]| site_way(&need, points);
        let first_place = 1 + u32::from(aisles) + u32::from(docked);
        let stop_ways = (0..self.places())
            .map(|i| (first_place + u32::from(i), way(&self.stop_way(i))))
            .collect();
        ShopSite {
            lot,
            anchors,
            surfaces,
            door_way: Some(way(&self.door_way())),
            stop_ways,
        }
    }
}
