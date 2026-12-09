// SPDX-License-Identifier: GPL-3.0-or-later

//! The one conversion of a factory's layout to floats (`docs/parcels.md` section 21.4,
//! "Industry", floats): its anchors, surfaces and ways in the manifest's own types, asset-local
//! metres, in the shop recipe's form ([`ShopSite`]): a factory's site is a shop's with an apron
//! more. Boundary work: made at a placement, a load or a publication, never in a tick.

use super::super::court::{
    local_dir, local_m, local_mm, site_anchor, site_lot, site_surface, site_way,
};
use super::super::shops::{BAY_LENGTH_MM, BAY_WIDTH_MM, LANE_MM, ShopSite};
use super::super::{PLACE_LENGTH_MM, PLACE_WIDTH_MM};
use super::{IndustryInputs, IndustryLayout};
use crate::assets::AnchorType;
use crate::assets::asset::BayStand;

impl IndustryLayout {
    /// The asset-local point, millimetres, of the point `[a, b]` of `R`: the inverse of
    /// `PlotNeed::place` on the layout's need. Exact. O(1).
    pub fn local_mm(&self, at: [i64; 2]) -> [i64; 2] {
        local_mm(&self.need(), at)
    }

    /// The asset-local point of `[a, b]` in metres: millimetres to `f64` metres, then `f32`.
    /// O(1).
    pub fn local_m(&self, at: [i64; 2]) -> [f32; 2] {
        local_m(&self.need(), at)
    }

    /// The one conversion out: the layout's lot, anchors, surfaces and ways in the manifest's
    /// types, asset-local metres, as [`ShopSite`] holds a shop's. The anchors in a fixed order, so
    /// saved place and dock indices stay stable: the main entrance (the asset's own, cloned),
    /// the car Driveways `aisle` by aisle, the freight Driveways `gate` ([`LANE_MM`] wide) in
    /// [`IndustryLayout::docks`]' order, the places `0 .. m`, the bays `dock` in the same order
    /// (3,500 by 8,000, `stand = tail_in`, no route, no exit: the lot proof's stage A). A way's
    /// point equal to the one before it is left out; a way's door end is the main entrance's own
    /// position. Allocates the site's lists; O(places +
    /// columns).
    pub fn to_site(&self, factory: &IndustryInputs) -> ShopSite {
        let need = self.need();
        let inward = local_dir(&need, [0, 1]);
        // with one gate (round P13t) the aisles have no Driveway: the cars come in by the dock's
        let aisles = if self.joined() { 0 } else { self.aisles() };
        let docks = self.dock_count();
        let mut anchors =
            Vec::with_capacity(1 + usize::from(aisles) + usize::from(self.places()) + 2 * docks);
        anchors.push(factory.main.entrance.clone());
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
        for dock in self.docks() {
            let (p, d) = (self.local_m(dock.gate), (LANE_MM, None));
            let gate = site_anchor(AnchorType::Driveway, "gate", p, inward, d, "freight");
            anchors.push(gate);
        }
        for i in 0..self.places() {
            let (at, sign) = self.place_anchor(i);
            let forward = local_dir(&need, [sign, 0]);
            let size = (PLACE_WIDTH_MM, Some(PLACE_LENGTH_MM));
            let p = self.local_m(at);
            let mut place = site_anchor(AnchorType::Parking, "", p, forward, size, "car");
            if let Some(route) = self.route_in(i) {
                place.route_in = route.iter().map(|&at| self.local_m(at)).collect();
            }
            anchors.push(place);
        }
        for dock in self.docks() {
            let size = (BAY_WIDTH_MM, Some(BAY_LENGTH_MM));
            let (p, forward) = (self.local_m(dock.entry), local_dir(&need, dock.forward));
            let mut bay = site_anchor(AnchorType::LoadingBay, "dock", p, forward, size, "freight");
            bay.stand = Some(BayStand::TailIn);
            anchors.push(bay);
        }
        let mut rects = Vec::new();
        self.surfaces(&mut rects);
        let surfaces = rects.iter().map(|s| site_surface(&need, s)).collect();
        // A way's door end is the main entrance's own position, not its millimetre reading:
        // the walkers' way starts where the entrance cache puts the door, bit for bit
        // (`walk_ways.rs`), as the house and shop recipes do (round P13g2).
        let entrance = &factory.main.entrance;
        let door = [entrance.position[0], entrance.position[2]];
        let first_place = 1 + u32::from(aisles) + docks as u32;
        let stop_ways = (0..self.places())
            .map(|i| {
                let mut way = site_way(&need, &self.stop_way(i));
                if let Some(last) = way.last_mut() {
                    *last = door;
                }
                (first_place + u32::from(i), way)
            })
            .collect();
        let mut door_way = match self.lane_way() {
            Some(rest) => site_way(&need, &[self.door_way().as_slice(), &rest].concat()),
            None => site_way(&need, &self.door_way()),
        };
        if let Some(first) = door_way.first_mut() {
            *first = door;
        }
        ShopSite {
            lot: site_lot(&need),
            anchors,
            surfaces,
            door_way: Some(door_way),
            stop_ways,
        }
    }
}
