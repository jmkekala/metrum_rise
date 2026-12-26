// SPDX-License-Identifier: GPL-3.0-or-later

//! The one conversion of a shop's layout to floats (`docs/parcels.md` section 21.4, "Floats"):
//! its anchors, surfaces and ways in the manifest's own types, asset-local metres, as a reader of
//! an authored site takes them (21.2). Boundary work: made at a placement, a load or a
//! publication, never in a tick.

use super::super::PLACE_LENGTH_MM;
use super::super::court::{
    local_dir, local_m, local_mm, site_anchor, site_lot, site_surface, site_way,
};
use super::super::door_paths::DoorPaths;
use super::{BAY_LENGTH_MM, BAY_WIDTH_MM, LANE_MM, ShopInputs, ShopLayout, ShopSurface};
use crate::assets::asset::BayStand;
use crate::assets::AnchorType;

/// A shop's generated plot as a site's readers take it: the house recipe's `PlotSite`, one
/// shape for every recipe, so the site source borrows one type (round P13e2). The anchors in a
/// fixed order, so saved place and dock indices stay stable: the main entrance (the building's
/// own, as authored), the car Driveways by aisle, the freight Driveway when docked, the places
/// `0 .. m`, the loading bay when docked. With a forecourt (`PARCEL-83`) the court's Driveway,
/// the right gate's, the places `0 .. m`, then the places at the pumps.
pub use super::super::PlotSite as ShopSite;

impl ShopLayout {
    /// The lane joint ([`ShopLayout::lane_joint`], round P13p) appended to `site`'s surfaces
    /// after the layout's own, before the paths to the other doors, which take it as paving. A
    /// shop without a dock keeps its site to the bit. O(columns).
    pub fn lane_joint_into(&self, site: &mut ShopSite) {
        let need = self.need();
        let mut rects = Vec::new();
        self.lane_joint(&mut rects);
        (site.surfaces).extend(rects.iter().map(|s| site_surface(&need, s)));
    }

    /// The paths to the shop's walked doors other than its main entrance (round P13m,
    /// `door_paths`' rule: a staff door's path from the front path, the court or the lane along
    /// the building's faces), appended to `site`'s surfaces as concrete pad paving named `path`,
    /// after the layout's own, so a shop that states one door keeps its site to the bit. The
    /// paths' rectangles are returned, in `R`. O(doors × (surfaces + wall edges)).
    pub fn door_paths(&self, paths: &DoorPaths, site: &mut ShopSite) -> Vec<[i64; 4]> {
        let mut laid = Vec::new();
        if paths.is_empty() {
            return laid;
        }
        let need = self.need();
        let mut rects = Vec::new();
        self.surfaces(&mut rects);
        self.lane_joint(&mut rects);
        let paving: Vec<[i64; 4]> = rects.iter().map(|s| s.rect).collect();
        let path = |rect| ShopSurface {
            rect,
            material: crate::assets::SiteSurfaceMaterial::Concrete,
            setback: false,
            name: "path",
        };
        let surfaces = &mut site.surfaces;
        paths.pave(
            need.origin,
            self.building(),
            &paving,
            |rect| {
                surfaces.push(site_surface(&need, &path(rect)));
                laid.push(rect);
            },
            |_, _| {},
        );
        laid
    }

    /// The recess's paving ([`ShopLayout::recess`], `PARCEL-87`) appended to `site`'s surfaces
    /// after the paths `paths` of [`Self::door_paths`], cut round them. A shop whose bay stands
    /// at the face keeps its site to the bit. O(paths × pieces).
    pub fn recess_into(&self, paths: &[[i64; 4]], site: &mut ShopSite) {
        let need = self.need();
        let mut rects = Vec::new();
        self.recess(paths, &mut rects);
        (site.surfaces).extend(rects.iter().map(|s| site_surface(&need, s)));
    }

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
    /// O(places + columns), the places at the pumps among them.
    pub fn to_site(&self, shop: &ShopInputs) -> ShopSite {
        let need = self.need();
        let lot = site_lot(&need);
        let inward = local_dir(&need, [0, 1]);
        let docked = self.lane().is_some();
        // with one gate (round P13t) the aisles have no Driveway: the cars come in by the lane's
        let aisles = if self.joined() { 0 } else { self.aisles() };
        let forecourt = shop.forecourt.as_ref();
        let pumps = forecourt.map_or(&[][..], |f| &f.pumps[..]);
        // a forecourt's gates by where its lanes' mouth is, the left (the court's) and the right
        let [left, right] = match forecourt {
            None => ["aisle"; 2],
            Some(f) if f.right_in => ["out", "in"],
            Some(_) => ["in", "out"],
        };
        let mut anchors = Vec::with_capacity(
            1 + usize::from(aisles)
                + usize::from(self.places())
                + 2 * usize::from(docked)
                + usize::from(forecourt.is_some())
                + pumps.len(),
        );
        anchors.push(shop.entrance.clone());
        let gates = (0..aisles).map(|g| (left, self.driveway(g)));
        for (name, (at, width)) in gates.chain(self.right_driveway().map(|gate| (right, gate))) {
            let (p, d) = (self.local_m(at), (width, None));
            anchors.push(site_anchor(AnchorType::Driveway, name, p, inward, d, "car"));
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
        let place = |(at, sign): ([i64; 2], i64), route: &[[i64; 2]]| {
            let forward = local_dir(&need, [sign, 0]);
            let size = (super::super::PLACE_WIDTH_MM, Some(PLACE_LENGTH_MM));
            let p = self.local_m(at);
            let mut place = site_anchor(AnchorType::Parking, "", p, forward, size, "car");
            place.route_in = route.iter().map(|&at| self.local_m(at)).collect();
            place
        };
        for i in 0..self.places() {
            let route = self.route_in(i);
            anchors.push(place(self.place_anchor(i), route.as_ref().map_or(&[][..], |r| &r[..])));
        }
        for pump in pumps {
            let at = (self.pump_anchor(pump), pump.forward());
            anchors.push(place(at, &[self.pump_route_in(pump)]));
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
        // a forecourt's bays run on behind the door's line, on the pad
        let tails = forecourt.map_or(&[][..], |f| &f.tails[..]);
        rects.extend(tails.iter().map(|&tail| ShopSurface {
            rect: self.placed(tail),
            material: crate::assets::SiteSurfaceMaterial::Asphalt,
            setback: false,
            name: "bay",
        }));
        let surfaces = rects.iter().map(|s| site_surface(&need, s)).collect();
        // A way's door end is the main entrance's own position, not its millimetre reading:
        // the walkers' way starts where the entrance cache puts the door, bit for bit
        // (`walk_ways.rs`), as round P13c fixed for the house recipe (round P13e2).
        let door = [shop.entrance.position[0], shop.entrance.position[2]];
        let way = |points: &[[i64; 2]]| site_way(&need, points);
        let gates = u32::from(aisles) + u32::from(docked) + u32::from(forecourt.is_some());
        let stop_ways = (0..self.places())
            .map(|i| self.stop_way(i))
            .chain(pumps.iter().map(|pump| self.pump_stop_way(pump)))
            .zip(1 + gates..)
            .map(|(points, anchor)| {
                let mut way = way(&points);
                if let Some(last) = way.last_mut() {
                    *last = door;
                }
                (anchor, way)
            })
            .collect();
        let mut door_way = match self.lane_way() {
            Some(rest) => way(&[self.door_way().as_slice(), &rest].concat()),
            None => way(&self.door_way()),
        };
        if let Some(first) = door_way.first_mut() {
            *first = door;
        }
        ShopSite {
            lot,
            anchors,
            surfaces,
            door_way: Some(door_way),
            stop_ways,
        }
    }
}
