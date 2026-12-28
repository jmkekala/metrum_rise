// SPDX-License-Identifier: GPL-3.0-or-later

//! The one conversion of a house's layout to floats (`docs/parcels.md` section 21.3, "Floats"):
//! its anchors, surfaces and ways in the manifest's own types, asset-local metres, as a reader of
//! an authored site takes them (21.2). Boundary work: made at a placement, a load or a
//! publication, never in a tick.

use super::layout::PlotSurface;
use super::{HouseInputs, PLACE_LENGTH_MM, PLACE_WIDTH_MM, PlotLayout};
use crate::assets::{Anchor, AnchorType, SiteSurface};
use crate::simulation::buildings::walk_plan::AssetStopWays;

/// A generated plot as a site's readers take it, asset-local `[x, z]` metres (21.2): what an
/// authored site gives from its manifest, made from the layout instead. One shape for every
/// recipe (the shop recipe's `ShopSite` is this type), so the site source borrows one type.
#[derive(Clone, Debug)]
pub struct PlotSite {
    /// The lot: the recipe rectangle `R` (its need `W x D`) as its `[min, max]` corners.
    pub lot: [[f32; 2]; 2],
    /// The anchors in the recipe's fixed order, so saved place and dock indices stay stable. A
    /// house's: the main entrance (the building's own, as authored), the car Driveway, then the
    /// places `0 .. m`; a shop's in 21.4's order.
    pub anchors: Vec<Anchor>,
    /// The paving, in [`PlotLayout::surfaces`]' order, each wound positively in `[x, z]`.
    pub surfaces: Vec<SiteSurface>,
    /// The main entrance's way to the street, the door first (`AssetEntry::door_way`'s form):
    /// `None` for a house's front door with its own walk, which keeps the straight line.
    pub door_way: Option<Box<[[f32; 2]]>>,
    /// Each place's way to the door, by anchor index, the stop first and the door last
    /// (`AssetEntry::stop_ways`' form).
    pub stop_ways: AssetStopWays,
}

impl PlotLayout {
    /// The asset-local point, millimetres, of the point `[a, b]` of `R`: the inverse of
    /// `PlotNeed::place` on the layout's need. Exact. O(1).
    pub fn local_mm(&self, at: [i64; 2]) -> [i64; 2] {
        let need = self.need();
        let [fx, fz] = need.front.map(i64::from);
        let (a, b) = (at[0] - need.origin[0], at[1] - need.origin[1]);
        // a along the street's right-hand axis [fz, -fx], b against the frontage
        [a * fz - b * fx, -a * fx - b * fz]
    }

    /// The asset-local point of `[a, b]` in metres: millimetres to `f64` metres, then `f32`.
    /// O(1).
    pub fn local_m(&self, at: [i64; 2]) -> [f32; 2] {
        self.local_mm(at).map(|v| (v as f64 / 1000.0) as f32)
    }

    /// The asset-local direction of `R`'s `+b` (into the plot): minus the frontage axis.
    fn inward(&self) -> [f32; 3] {
        let [fx, fz] = self.need().front.map(f32::from);
        [-fx, 0.0, -fz]
    }

    /// The one conversion out (21.3, "Floats"): the layout's lot, anchors, surfaces and ways in
    /// the manifest's types, asset-local metres; the main entrance is the asset's own anchor,
    /// cloned. Allocates the site's lists; O(places).
    pub fn to_site(&self, house: &HouseInputs) -> PlotSite {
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
        let at3 = |p: [f32; 2]| [p[0], 0.0, p[1]];
        let car = || Some("car".to_owned());
        let mut anchors = Vec::with_capacity(2 + usize::from(self.places()));
        anchors.push(house.entrance.clone());
        let (drive, width) = self.driveway();
        anchors.push(Anchor {
            anchor_type: AnchorType::Driveway,
            name: "driveway".into(),
            position: at3(self.local_m(drive)),
            forward: self.inward(),
            width_m: Some(width as f32 / 1000.0),
            length_m: None,
            vehicle_class: car(),
            exit: None,
            route_in: Vec::new(),
            route_out: Vec::new(),
            stand: None,
            street: None,
            steps: Vec::new(),
        });
        for k in 0..self.places() {
            let [a0, b0, a1, _] = self.place(k);
            anchors.push(Anchor {
                anchor_type: AnchorType::Parking,
                name: String::new(),
                position: at3(self.local_m([(a0 + a1) / 2, b0])),
                forward: self.inward(),
                width_m: Some(PLACE_WIDTH_MM as f32 / 1000.0),
                length_m: Some(PLACE_LENGTH_MM as f32 / 1000.0),
                vehicle_class: car(),
                exit: None,
                route_in: Vec::new(),
                route_out: Vec::new(),
                stand: None,
                street: None,
                steps: Vec::new(),
            });
        }
        let mut rects = Vec::new();
        self.surfaces(&mut rects);
        self.door_paths(house, &mut rects);
        let surfaces = rects.iter().map(|s| self.surface(s)).collect();
        let way = |points: [[i64; 2]; 4]| -> Box<[[f32; 2]]> {
            points.iter().map(|&p| self.local_m(p)).collect()
        };
        // A way's door end is the main entrance's own position, not its millimetre reading:
        // the walkers' way starts where the entrance cache puts the door, bit for bit
        // (`walk_ways.rs`), as an authored way does (round P13c).
        let door = [house.entrance.position[0], house.entrance.position[2]];
        let door_way = self.door_way().map(way).map(|mut way| {
            way[0] = door;
            way
        });
        let stop_ways = (0..self.places())
            .map(|k| {
                let mut way = way(self.stop_way(k));
                way[3] = door;
                (2 + u32::from(k), way)
            })
            .collect();
        PlotSite {
            lot,
            anchors,
            surfaces,
            door_way,
            stop_ways,
        }
    }

    /// The paths to the house's other walked doors (round P13m, `door_paths`' rule), appended
    /// to the layout's surfaces `out` as concrete pad paving named `path`, after them, so a house
    /// that states one door keeps its surfaces to the bit. O(doors × (surfaces + wall edges)).
    pub fn door_paths(&self, house: &HouseInputs, out: &mut Vec<PlotSurface>) {
        if house.paths.is_empty() {
            return;
        }
        let paving: Vec<[i64; 4]> = out.iter().map(|s| s.rect).collect();
        let origin = self.need().origin;
        house.paths.pave(
            origin,
            self.building(),
            &paving,
            |rect| out.push(PlotSurface::path(rect)),
            |_, _| {},
        );
    }

    // A surface's rectangle in asset-local metres, wound positively in [x, z] (the need's turn
    // is a reflection for every frontage, so R's counter-clockwise corners are reversed).
    fn surface(&self, s: &PlotSurface) -> SiteSurface {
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
