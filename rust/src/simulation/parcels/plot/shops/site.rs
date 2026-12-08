// SPDX-License-Identifier: GPL-3.0-or-later

//! The one conversion of a shop's layout to floats (`docs/parcels.md` section 21.4, "Floats"):
//! its anchors, surfaces and ways in the manifest's own types, asset-local metres, as a reader of
//! an authored site takes them (21.2). Boundary work: made at a placement, a load or a
//! publication, never in a tick.

use super::super::PLACE_LENGTH_MM;
use super::super::inputs::turn;
use super::layout::ShopSurface;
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

// An anchor of the generated site: no route, no exit, no street.
fn anchor(
    anchor_type: AnchorType,
    name: &str,
    position: [f32; 2],
    forward: [f32; 3],
    size: (i64, Option<i64>),
    class: &str,
) -> Anchor {
    let m = |v: i64| v as f32 / 1000.0;
    Anchor {
        anchor_type,
        name: name.into(),
        position: [position[0], 0.0, position[1]],
        forward,
        width_m: Some(m(size.0)),
        length_m: size.1.map(m),
        vehicle_class: Some(class.to_owned()),
        exit: None,
        route_in: Vec::new(),
        route_out: Vec::new(),
        stand: None,
        street: None,
    }
}

impl ShopLayout {
    /// The asset-local point, millimetres, of the point `[a, b]` of `R`: the inverse of
    /// `PlotNeed::place` on the layout's need (the need's turn is its own inverse). Exact. O(1).
    pub fn local_mm(&self, at: [i64; 2]) -> [i64; 2] {
        let need = self.need();
        turn(
            need.front.map(i64::from),
            [at[0] - need.origin[0], at[1] - need.origin[1]],
        )
    }

    /// The asset-local point of `[a, b]` in metres: millimetres to `f64` metres, then `f32`.
    /// O(1).
    pub fn local_m(&self, at: [i64; 2]) -> [f32; 2] {
        self.local_mm(at).map(|v| (v as f64 / 1000.0) as f32)
    }

    // The asset-local direction of `R`'s `[da, db]`, a unit axis.
    fn local_dir(&self, d: [i64; 2]) -> [f32; 3] {
        let [x, z] = turn(self.need().front.map(i64::from), d).map(|v| v as f32);
        [x, 0.0, z]
    }

    /// The one conversion out (21.4, "Floats"): the layout's lot, anchors, surfaces and ways in
    /// the manifest's types, asset-local metres; the main entrance is the asset's own anchor,
    /// cloned. A way's point equal to the one before it is left out. Allocates the site's lists;
    /// O(places + columns).
    pub fn to_site(&self, shop: &ShopInputs) -> ShopSite {
        let need = self.need();
        let corners = [self.local_m([0, 0]), self.local_m([need.width, need.depth])];
        let lot = [
            [
                corners[0][0].min(corners[1][0]),
                corners[0][1].min(corners[1][1]),
            ],
            [
                corners[0][0].max(corners[1][0]),
                corners[0][1].max(corners[1][1]),
            ],
        ];
        let inward = self.local_dir([0, 1]);
        let docked = self.lane().is_some();
        let aisles = self.aisles();
        let mut anchors = Vec::with_capacity(
            1 + usize::from(aisles) + usize::from(self.places()) + 2 * usize::from(docked),
        );
        anchors.push(shop.entrance.clone());
        for g in 0..aisles {
            let (at, width) = self.driveway(g);
            let (p, d) = (self.local_m(at), (width, None));
            anchors.push(anchor(AnchorType::Driveway, "aisle", p, inward, d, "car"));
        }
        if let Some(door) = self.loading_door() {
            let (p, d) = (self.local_m([door[0], 0]), (LANE_MM, None));
            anchors.push(anchor(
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
            let forward = self.local_dir([sign, 0]);
            let size = (super::super::PLACE_WIDTH_MM, Some(PLACE_LENGTH_MM));
            let p = self.local_m(at);
            anchors.push(anchor(AnchorType::Parking, "", p, forward, size, "car"));
        }
        if let Some(at) = self.bay_anchor() {
            let size = (BAY_WIDTH_MM, Some(BAY_LENGTH_MM));
            let p = self.local_m(at);
            let mut bay = anchor(AnchorType::LoadingBay, "dock", p, inward, size, "freight");
            bay.stand = Some(BayStand::TailIn);
            anchors.push(bay);
        }
        let mut rects = Vec::new();
        self.surfaces(&mut rects);
        let surfaces = rects.iter().map(|s| self.surface(s)).collect();
        let way = |points: &[[i64; 2]]| -> Box<[[f32; 2]]> {
            let mut out: Vec<[f32; 2]> = Vec::with_capacity(points.len());
            for (k, &p) in points.iter().enumerate() {
                if k == 0 || p != points[k - 1] {
                    out.push(self.local_m(p));
                }
            }
            out.into_boxed_slice()
        };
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

    // A surface's rectangle in asset-local metres, wound positively in [x, z] (the need's turn
    // is a reflection for every frontage, so R's counter-clockwise corners are reversed).
    fn surface(&self, s: &ShopSurface) -> SiteSurface {
        let [a0, b0, a1, b1] = s.rect;
        let mut vertices: Vec<[f32; 2]> = [[a0, b0], [a1, b0], [a1, b1], [a0, b1]]
            .iter()
            .map(|&p| self.local_m(p))
            .collect();
        let twice_area: f64 = (0..4)
            .map(|i| {
                let (p, q) = (vertices[i], vertices[(i + 1) % 4]);
                f64::from(p[0]) * f64::from(q[1]) - f64::from(q[0]) * f64::from(p[1])
            })
            .sum();
        if twice_area < 0.0 {
            vertices.reverse();
        }
        SiteSurface::generated(s.material, s.name, vertices, s.setback)
    }
}
