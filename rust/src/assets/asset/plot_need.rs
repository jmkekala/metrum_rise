// SPDX-License-Identifier: GPL-3.0-or-later

//! A building asset's plot need (`PARCEL-07` part 1, `docs/parcels.md` section 5): the room a
//! building asset asks of a parcel, as a rectangle in whole millimetres seen from its street,
//! with the asset's placement inside it.
//!
//! Part 1 uses the asset's cell lot as it is today (`lot_width_cells` x `lot_depth_cells` cells of
//! [`ZONE_CELL_MM`], centred on the asset's origin, its frontage edge on the street). Tight needs
//! and the re-trim of the shipped assets are `PARCEL-12`'s (the user, 2026-12-06). Nothing in the
//! running game reads this yet.

use super::{AnchorStreet, AssetManifest};

/// The zoning cell in whole millimetres: the validator's `ZONE_CELL_M` (10 m), the cell every lot
/// is counted in.
pub const ZONE_CELL_MM: i64 = 10_000;

/// The plot a building asset needs, seen from its street: a rectangle `width` along the street by
/// `depth` back from it, in whole millimetres, and where the asset stands in it.
///
/// The rectangle's frame: `along` runs along the street from the rectangle's left street corner
/// (seen from the street, facing the building) to its right one; `back` runs from the street line
/// into the plot. A parcel's building rectangle (`docs/parcels.md` section 6) is found in the same
/// frame, `W` along its frontage and `D` deep, so a need fits a parcel when the kernel's test finds
/// a rectangle of `width` x `depth` in it, and [`PlotNeed::place`] stands the asset's site there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PlotNeed {
    /// Width along the street, millimetres.
    pub width: i64,
    /// Depth back from the street line, millimetres.
    pub depth: i64,
    /// The asset's origin in the rectangle, `[along, back]`, millimetres.
    pub origin: [i64; 2],
    /// The asset-local frontage axis `[x, z]`: one of the four unit axes, pointing from the
    /// asset's origin out to its street.
    pub front: [i8; 2],
}

impl PlotNeed {
    /// Where the asset-local point `[x, z]` (millimetres) stands in the rectangle, `[along, back]`.
    ///
    /// The street's right-hand axis, seen from the street facing the building, is the frontage
    /// turned a quarter right, `[f.z, -f.x]` (the corner rule's, `CornerSide::side_axis`); a point
    /// on the lot's frontage edge has `back = 0`. Exact integer arithmetic. O(1).
    pub fn place(&self, point: [i64; 2]) -> [i64; 2] {
        let [fx, fz] = self.front.map(i64::from);
        let right = [fz, -fx];
        [
            self.origin[0] + point[0] * right[0] + point[1] * right[1],
            self.origin[1] - (point[0] * fx + point[1] * fz),
        ]
    }

    /// The area of the rectangle in square millimetres. O(1).
    pub fn area(&self) -> i64 {
        self.width * self.depth
    }
}

impl AssetManifest {
    /// The building's plot need (`PARCEL-07` part 1): its cell lot seen from its street.
    ///
    /// The lot is the game's (`street_edge`, the validator's lot bounds): centred on the asset's
    /// origin, `lot_width_cells` cells along asset X and `lot_depth_cells` along asset Z. Its
    /// street is the frontage edge, found by the rule the game's street edge uses
    /// (`building_frontage_forward` read as a cardinal axis within the anchor tolerance); that
    /// reading is the only float in the result. A frontage along Z, every shipped asset's, gives
    /// `lot_width_cells` along the street; a frontage along X gives the lot's Z side along it.
    ///
    /// `None` for an asset that is not a building and for a frontage that is not cardinal (the
    /// game has no lot edge facing such a street). Integers only after the frontage. O(1).
    pub(crate) fn plot_need(&self) -> Option<PlotNeed> {
        let building = self.building.as_ref()?;
        let (outward, _) = self.street_edge(AnchorStreet::Front)?;
        // `street_edge` gives each component as exactly -1, 0 or 1.
        let front = outward.map(|v| v as i8);
        let [fx, fz] = front.map(i64::from);
        let half = [
            i64::from(building.lot_width_cells) * ZONE_CELL_MM / 2,
            i64::from(building.lot_depth_cells) * ZONE_CELL_MM / 2,
        ];
        // The lot's half extents along the street (the right-hand axis `[fz, -fx]`) and back from
        // it (the frontage axis); a whole cell is an even number of millimetres.
        let along = fz.abs() * half[0] + fx.abs() * half[1];
        let back = fx.abs() * half[0] + fz.abs() * half[1];
        Some(PlotNeed {
            width: 2 * along,
            depth: 2 * back,
            origin: [along, back],
            front,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::AssetRegistry;

    // A valid zoned building with a lot of `w` x `d` cells facing `front`, and a car driveway at
    // `driveway` (asset-local metres) on the frontage edge, pointing in.
    fn manifest(w: u16, d: u16, front: [i32; 2], driveway: [f32; 2]) -> AssetManifest {
        let into = [-front[0], -front[1]];
        format!(
            r#"
asset_id = "building.residential.test_{w}x{d}"
display_name = "Test"

[[anchors]]
type = "entrance"
name = "main"
position = [0.0, 0.0, 0.0]
forward = [{fx}, 0.0, {fz}]

[[anchors]]
type = "driveway"
name = "drive"
position = [{dx:?}, 0.0, {dz:?}]
forward = [{ix}, 0.0, {iz}]
width_m = 3.0

[building]
placement_mode = "zoned_private"
zone_type = "residential"
density = "low"
lot_width_cells = {w}
lot_depth_cells = {d}
frontage_forward = [{fx}, 0.0, {fz}]
household_capacity = 2

[[mesh_parts]]
name = "main"

[[mesh_parts.lods]]
file = "lod0.glb"
distance_min_m = 0.0
"#,
            fx = front[0],
            fz = front[1],
            dx = driveway[0],
            dz = driveway[1],
            ix = into[0],
            iz = into[1],
        )
        .parse()
        .expect("a valid test manifest")
    }

    #[test]
    fn each_lot_size_gives_its_cells_in_millimetres_centred_on_the_origin() {
        for (w, d) in [(1, 1), (2, 2), (2, 3), (3, 4), (4, 3), (4, 5), (6, 4), (9, 6)] {
            let front_z = f32::from(d) * 5.0;
            let need = manifest(w, d, [0, 1], [0.0, front_z]).plot_need().unwrap();
            let (wmm, dmm) = (i64::from(w) * 10_000, i64::from(d) * 10_000);
            assert_eq!(
                need,
                PlotNeed {
                    width: wmm,
                    depth: dmm,
                    origin: [wmm / 2, dmm / 2],
                    front: [0, 1],
                },
                "{w} x {d}"
            );
            assert_eq!(need.area(), wmm * dmm);
        }
    }

    #[test]
    fn the_street_edge_side_turns_the_frame_with_the_frontage() {
        // A 2 x 3 lot: 20 m along X, 30 m along Z. Facing +Z or -Z the street runs along X; facing
        // +X or -X it runs along Z and the lot's Z side is its width.
        let cases = [
            ([0, 1], [0.0, 15.0], (20_000, 30_000)),
            ([0, -1], [0.0, -15.0], (20_000, 30_000)),
            ([1, 0], [10.0, 0.0], (30_000, 20_000)),
            ([-1, 0], [-10.0, 0.0], (30_000, 20_000)),
        ];
        for (front, driveway, (width, depth)) in cases {
            let need = manifest(2, 3, front, driveway).plot_need().unwrap();
            assert_eq!((need.width, need.depth), (width, depth), "{front:?}");
            assert_eq!(need.front, [front[0] as i8, front[1] as i8]);
            // the driveway on the frontage edge stands on the street line, mid-lot
            let at = driveway.map(|v| (v * 1000.0) as i64);
            assert_eq!(need.place(at), [width / 2, 0], "{front:?}");
            // the lot's far corners: the back line, at both ends of the width
            let rear = [-front[0] as i64 * depth / 2, -front[1] as i64 * depth / 2];
            let side = [front[1] as i64 * width / 2, -front[0] as i64 * width / 2];
            assert_eq!(need.place([rear[0] + side[0], rear[1] + side[1]]), [width, depth]);
            assert_eq!(need.place([rear[0] - side[0], rear[1] - side[1]]), [0, depth]);
        }
    }

    #[test]
    fn the_site_is_placed_by_its_asset_coordinates() {
        // Facing +Z on a 4 x 3 lot (40 x 30 m): seen from the street facing the building, asset +X
        // is to the right, so the left street corner is asset (-20, 15) m.
        let need = manifest(4, 3, [0, 1], [12.0, 15.0]).plot_need().unwrap();
        assert_eq!(need.place([-20_000, 15_000]), [0, 0]);
        assert_eq!(need.place([20_000, -15_000]), [40_000, 30_000]);
        assert_eq!(need.place([0, 0]), need.origin);
        // the driveway 12 m right of the centre, on the street line
        assert_eq!(need.place([12_000, 15_000]), [32_000, 0]);
        // a building 5 m from the back line, 3 m left of the centre
        assert_eq!(need.place([-3_000, -10_000]), [17_000, 25_000]);
        // Facing -Z the same asset point is mirrored in the frame: asset +X is to the left.
        let need = manifest(4, 3, [0, -1], [12.0, -15.0]).plot_need().unwrap();
        assert_eq!(need.place([12_000, -15_000]), [8_000, 0]);
        assert_eq!(need.place([-3_000, 10_000]), [23_000, 25_000]);
    }

    #[test]
    fn the_registry_entry_gives_the_need_and_only_a_building_has_one() {
        let mut registry = AssetRegistry::new();
        registry.register("p", manifest(2, 3, [0, 1], [0.0, 15.0]), String::new());
        let entry = registry.get("p:building.residential.test_2x3").unwrap();
        assert_eq!(entry.plot_need().map(|n| (n.width, n.depth)), Some((20_000, 30_000)));
        // the same need on every read and in a registry filled in the other order
        let mut other = AssetRegistry::new();
        other.register("p", manifest(1, 1, [0, 1], [0.0, 5.0]), String::new());
        other.register("p", manifest(2, 3, [0, 1], [0.0, 15.0]), String::new());
        let again = other.get("p:building.residential.test_2x3").unwrap();
        assert_eq!(entry.plot_need(), again.plot_need());
        assert_eq!(entry.plot_need(), entry.plot_need());
        let prop: AssetManifest = r#"
asset_id = "prop.bench"
display_name = "Bench"

[[lods]]
file = "lod0.glb"
distance_min_m = 0.0

[prop]
category = "street_furniture"
bounding_size_m = [2.0, 1.0, 0.5]
snap_mode = "free"
terrain_behavior = "flat_ground"
"#
        .parse()
        .unwrap();
        assert_eq!(prop.plot_need(), None);
    }

    #[test]
    fn the_cell_in_millimetres_is_the_validators_cell() {
        assert_eq!(f64::from(super::super::validation::ZONE_CELL_M) * 1000.0, ZONE_CELL_MM as f64);
    }
}
