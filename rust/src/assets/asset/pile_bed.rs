// SPDX-License-Identifier: GPL-3.0-or-later

//! A log landing's pile (`ECON-82`): the bed of its lot on which its stock stands
//! (`[building.pile_bed]`) and the two models of a stack, one truck load of logs
//! (`[prop.log_stack]`, full and low).
//!
//! The bed is one line of cells along the lot's front, laid by the grave rows' plan
//! ([`plan_grave_rows`]) as a bed of one line: log ends towards the road, cells filled from the
//! end nearest the Driveway. The stacks that stand follow the building's stock
//! ([`shown_stacks`]); nothing of them is saved.

use super::grave_row::{bed_rect_fault, cell_fault, rect_corners};
use super::{
    AnchorType, AssetManifest, BuildingData, GraveBed, GraveKind, GraveLines, GraveRow,
    PlacementMode, plan_grave_rows,
};
use crate::assets::ManifestError;
use serde::{Deserialize, Serialize};

/// The logs of one full stack, kilograms: the full load of a truck and trailer that logs travel in.
pub const LOG_STACK_KG: f32 = 40_000.0;
/// The most stacks a pile bed holds.
pub const LOG_STACKS_MAX: usize = 9;

/// How full a stack's model is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StackFill {
    /// Half a load or more.
    Full,
    /// Under half a load, in the same cell.
    Low,
}

/// A stack of logs as a prop (`[prop.log_stack]`), in the model's own axes: +Z the log ends
/// towards the road, +X along the road.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PropLogStack {
    /// Which of a bed's two models it is.
    pub fill: StackFill,
    /// The cell the model takes, metres: its width along the road (the pitch at which stacks
    /// stand) and its depth.
    pub cell_m: [f32; 2],
    /// Where the model's pivot stands from the cell's centre, `[x, z]` metres, +Z toward the road.
    #[serde(default)]
    pub pivot_m: [f32; 2],
    /// The colour variants' ids, the default first.
    pub variants: Vec<String>,
}

/// The rectangle of a log landing's lot its stock stands on (`[building.pile_bed]`).
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PileBed {
    /// The rectangle's least corner, asset-local `[x, z]` metres.
    pub min: [f32; 2],
    /// The rectangle's greatest corner.
    pub max: [f32; 2],
    /// The full stack's prop: an asset id of the building's own pack.
    pub stack: String,
    /// The low stack's prop, of the same cell.
    pub low: String,
}

impl PropLogStack {
    /// Checks the block, with the prop's bounds `bounds` (`[prop] bounding_size_m`).
    /// O(variants²).
    pub(crate) fn validate(&self, asset_id: &str, bounds: [f32; 3]) -> Result<(), ManifestError> {
        match cell_fault(self.cell_m, self.pivot_m, &self.variants, bounds) {
            None => Ok(()),
            Some(wrong) => Err(ManifestError::Validation(format!(
                "asset_id '{asset_id}': [prop.log_stack] {wrong}"
            ))),
        }
    }

    /// The model's fill and the layout's numbers of the prop (it holds no graves). O(1).
    pub(crate) fn kind(&self) -> (StackFill, GraveKind) {
        let mm = |v: f32| (f64::from(v) * 1000.0).round() as i64;
        let kind = GraveKind {
            graves: 0,
            cell_mm: self.cell_m.map(mm),
            pivot_mm: self.pivot_m.map(mm),
            variants: self.variants.len().min(usize::from(u8::MAX)) as u8,
        };
        (self.fill, kind)
    }
}

impl PileBed {
    /// The bed's four corners, asset-local `[x, z]`, in order round it.
    pub fn corners(&self) -> [[f32; 2]; 4] {
        rect_corners(self.min, self.max)
    }

    /// Whether the asset-local point lies in the bed. O(1).
    pub(crate) fn contains(&self, p: [f32; 2]) -> bool {
        (0..2).all(|i| self.min[i] <= p[i] && p[i] <= self.max[i])
    }

    // The bed as the grave rows' plan reads one: its lines along the lot's front, whose outward
    // axis is `front`, filled with the prop `id`.
    fn as_grave_bed(&self, front: [f32; 2], id: &str) -> GraveBed {
        GraveBed {
            min: self.min,
            max: self.max,
            lines: if front[0] == 0.0 { GraveLines::X } else { GraveLines::Z },
            rows: vec![id.to_owned()],
            service_way_m: 0.0,
        }
    }
}

/// What is wrong with `bed` on a lot whose front faces `front`, `kinds` what its full and its low
/// prop are (`None`: no such log stack in the pack): a prop missing, of the wrong fill or of
/// another cell, or a bed that is not one line of 1 to [`LOG_STACKS_MAX`] cells. O(1).
pub(crate) fn pile_fault(
    bed: &PileBed,
    kinds: [Option<(StackFill, GraveKind)>; 2],
    front: [f32; 2],
) -> Option<String> {
    let mut cells = [[0; 2]; 2];
    for (at, (id, fill, words)) in
        [(&bed.stack, StackFill::Full, "full"), (&bed.low, StackFill::Low, "low")].into_iter().enumerate()
    {
        match kinds[at] {
            None => return Some(format!("'{id}' is not a prop with [prop.log_stack] of this pack")),
            Some((other, _)) if other != fill => return Some(format!("'{id}' is not a {words} stack")),
            Some((_, kind)) => cells[at] = kind.cell_mm,
        }
    }
    if cells[0] != cells[1] {
        return Some(format!("'{}' takes another cell than the full stack", bed.low));
    }
    match bed.as_grave_bed(front, &bed.stack).shape(cells[0]) {
        (0, _) | (_, 0) => Some("is too small for one stack".into()),
        (1, stacks) if stacks <= LOG_STACKS_MAX as i64 => None,
        (1, stacks) => Some(format!("holds {stacks} stacks, more than the {LOG_STACKS_MAX} of a pile")),
        _ => Some("is deep enough for two lines of stacks, a pile is one".into()),
    }
}

/// The full and the low stack of each cell of `bed` ([`pile_fault`]'s inputs) for a Driveway at
/// `driveway` (asset-local `[x, z]`), the cell nearest it first; a row's `prop` is 0 for the full
/// and 1 for the low one. `None` for a bed with a fault. O(1): at most [`LOG_STACKS_MAX`] cells.
pub(crate) fn plan_pile(
    bed: &PileBed,
    kinds: [Option<(StackFill, GraveKind)>; 2],
    front: [f32; 2],
    driveway: [f32; 2],
) -> Option<[Vec<GraveRow>; 2]> {
    if pile_fault(bed, kinds, front).is_some() {
        return None;
    }
    // The plan fills from the end nearest a point and faces it: the bed's corner on the road side
    // at the Driveway's end.
    let from = std::array::from_fn(|i| {
        let at_max = if front[i] == 0.0 {
            (driveway[i] - bed.max[i]).abs() < (driveway[i] - bed.min[i]).abs()
        } else {
            front[i] > 0.0
        };
        if at_max { bed.max[i] } else { bed.min[i] }
    });
    let lay = |prop: u8, id: &str| {
        let kind = kinds[usize::from(prop)].map(|(_, kind)| kind);
        let mut rows = plan_grave_rows(&[bed.as_grave_bed(front, id)], &[kind], from);
        rows.iter_mut().for_each(|row| row.prop = prop);
        rows
    };
    Some([lay(0, &bed.stack), lay(1, &bed.low)])
}

/// The stacks a stock of `stock_kg` stands as on a bed of `cells`, and whether the last one is
/// low: a stack a load begun, the last one low while it holds under half a load; no more than the
/// bed's. The stock is read to the whole kilogram, so a sum's rounding begins no stack. O(1).
pub(crate) fn shown_stacks(stock_kg: f32, cells: usize) -> (usize, bool) {
    let kg = stock_kg.max(0.0).round();
    let stacks = (kg / LOG_STACK_KG).ceil();
    let last = kg - (stacks - 1.0) * LOG_STACK_KG;
    if stacks as usize > cells {
        return (cells, false);
    }
    (stacks as usize, stacks > 0.0 && last < LOG_STACK_KG * 0.5)
}

/// The one rule of a log landing (`ECON-82`), for the export, the asset check and placement: a
/// building whose profile harvests forest has a pile bed, and no other building has one. O(1).
pub(crate) fn landing_rule(harvests_forest: bool, has_bed: bool) -> Result<(), &'static str> {
    match (harvests_forest, has_bed) {
        (true, false) => Err("a log landing needs a pile bed"),
        (false, true) => Err("only a building whose economy profile harvests forest holds a pile bed"),
        _ => Ok(()),
    }
}

impl BuildingData {
    /// The corners of every bed of the lot, its grave beds' and its pile bed's: kept clear of
    /// plants. O(1) to start.
    pub(crate) fn beds(&self) -> impl Iterator<Item = [[f32; 2]; 4]> {
        (self.grave_beds.iter().map(GraveBed::corners)).chain(self.pile_bed.iter().map(PileBed::corners))
    }

    /// Checks the building's pile bed, of the manifest `manifest`: a placed building's, inside the
    /// lot and off its front strip, on a lot whose front lies along an axis. What the manifest
    /// does not hold (the stacks' props, the walls, the profile) the asset check reads. O(1).
    pub(crate) fn validate_pile_bed(&self, manifest: &AssetManifest) -> Result<(), ManifestError> {
        let Some(bed) = &self.pile_bed else {
            return Ok(());
        };
        let id_wrong = |id: &String| id.trim().is_empty() || id.contains([':', '/', '\\']);
        let wrong = if self.placement_mode != PlacementMode::Explicit {
            "is only for a building the player places".into()
        } else if manifest.front_edge().is_none() {
            "needs a frontage along x or z".into()
        } else if let Some(wrong) = bed_rect_fault(self, manifest, [bed.min, bed.max]) {
            wrong
        } else if [&bed.stack, &bed.low].into_iter().any(id_wrong) {
            "must name its stack and low props of this pack by asset id".into()
        } else {
            return Ok(());
        };
        Err(ManifestError::Validation(format!(
            "asset_id '{}': [building.pile_bed] {wrong}",
            manifest.asset_id
        )))
    }
}

impl AssetManifest {
    /// The prop's log stack block, if it is one.
    pub fn prop_log_stack(&self) -> Option<&PropLogStack> {
        self.prop.as_ref()?.log_stack.as_ref()
    }

    /// What fills a bed cell by cell, if the prop does: a grave row's or a log stack's layout
    /// numbers and its colour variants. O(1).
    pub(crate) fn bed_prop(&self) -> Option<(GraveKind, &[String])> {
        (self.prop_grave_row().map(|row| (row.kind(), &row.variants[..])))
            .or_else(|| self.prop_log_stack().map(|stack| (stack.kind().1, &stack.variants[..])))
    }

    /// The first Driveway on the plan, asset-local `[x, z]`, else the main entrance: the point a
    /// pile is filled from. O(anchors).
    pub(crate) fn driveway_xz(&self) -> [f32; 2] {
        (self.anchors.iter().find(|a| a.anchor_type == AnchorType::Driveway))
            .map_or_else(|| self.main_entrance_xz(), |a| [a.position[0], a.position[2]])
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The stacks' cell: 6.5 m of road, 5.5 m deep, the pivot in its middle.
    const CELL: GraveKind = GraveKind {
        graves: 0,
        cell_mm: [6_500, 5_500],
        pivot_mm: [0, 0],
        variants: 1,
    };
    const KINDS: [Option<(StackFill, GraveKind)>; 2] =
        [Some((StackFill::Full, CELL)), Some((StackFill::Low, CELL))];

    /// The manifest of the test stack of `fill` (`full`, `low`), as big as the models project's.
    pub(crate) fn stack_toml(fill: &str) -> String {
        let height = if fill == "full" { 2.95 } else { 1.13 };
        format!(
            "asset_id = \"prop.logs.{fill}\"\ndisplay_name = \"Stack\"\n
[prop]\ncategory = \"forestry\"\nbounding_size_m = [6.3, {height}, 5.1]\nsnap_mode = \"free\"\nterrain_behavior = \"conform_to_surface\"
[prop.log_stack]\nfill = \"{fill}\"\ncell_m = [6.5, 5.5]\nvariants = [\"spruce_pine\"]\n
[[lods]]\nfile = \"stack_lod0.glb\"\ndistance_min_m = 0\n"
        )
    }

    /// A pile bed of the test stacks.
    pub(crate) fn pile(min: [f32; 2], max: [f32; 2]) -> PileBed {
        PileBed { min, max, stack: "prop.logs.full".into(), low: "prop.logs.low".into() }
    }

    /// Registers `manifest` in `pack` with the two test stacks and a pile bed of `cells` cells
    /// along its front, a metre behind it, its lot widened to hold them.
    pub(crate) fn register_landing(
        registry: &mut crate::assets::AssetRegistry,
        pack: &str,
        mut manifest: AssetManifest,
        cells: usize,
    ) {
        for fill in ["full", "low"] {
            registry.register(pack, stack_toml(fill).parse().unwrap(), String::new());
        }
        let ([x, front], to_front) = manifest.front_edge().expect("a cardinal frontage");
        assert_eq!((x, front), (0.0, 1.0), "the fixtures front +Z");
        let half = cells as f32 * 6.5 / 2.0;
        let building = manifest.building.as_mut().unwrap();
        building.lot_width_cells = building.lot_width_cells.max((half / 5.0).ceil() as u16);
        building.pile_bed = Some(pile([-half, to_front - 6.5], [half, to_front - 1.0]));
        let building = manifest.building.as_ref().unwrap();
        building.validate_pile_bed(&manifest).expect("the bed");
        registry.register(pack, manifest, String::new());
    }

    /// Nine cells on 58.5 m, log ends towards the road, from the Driveway's end on; the low stacks
    /// stand in the same cells; a lot fronting -X lays them along Z.
    #[test]
    fn the_pile_is_one_line_filled_from_the_driveways_end() {
        let bed = pile([-30.0, -1.0], [28.5, 4.5]);
        for (driveway, first, step) in [([-33.0, 7.0], -26.75, 6.5), ([33.0, 7.0], 25.25, -6.5)] {
            let [full, low] = plan_pile(&bed, KINDS, [0.0, 1.0], driveway).unwrap();
            assert_eq!((full.len(), low.len()), (9, 9));
            for (i, (row, low)) in full.iter().zip(&low).enumerate() {
                assert_eq!((row.at, row.front), ([first + step * i as f32, 1.75], [0.0, 1.0]));
                assert_eq!((low.at, low.front, row.prop, low.prop), (row.at, row.front, 0, 1));
            }
        }
        let turned = pile([-9.0, 0.0], [-3.5, 13.0]);
        let [full, _] = plan_pile(&turned, KINDS, [-1.0, 0.0], [-10.0, 20.0]).unwrap();
        assert_eq!(full.iter().map(|r| r.at).collect::<Vec<_>>(), [[-6.25, 9.75], [-6.25, 3.25]]);
        assert_eq!(full[0].front, [-1.0, 0.0]);
    }

    /// A bed the asset check refuses lays nothing, and the refusal names why.
    #[test]
    fn a_bed_with_a_fault_lays_nothing() {
        let good = pile([0.0, 0.0], [6.5, 5.5]);
        let other = Some((StackFill::Low, GraveKind { cell_mm: [6_500, 5_000], ..CELL }));
        for (bed, kinds, says) in [
            (pile([0.0, 0.0], [6.4, 5.5]), KINDS, "too small for one stack"),
            (pile([0.0, 0.0], [6.5, 5.4]), KINDS, "too small for one stack"),
            (pile([0.0, 0.0], [65.0, 5.5]), KINDS, "holds 10 stacks"),
            (pile([0.0, 0.0], [6.5, 12.5]), KINDS, "two lines"),
            (good.clone(), [None, KINDS[1]], "'prop.logs.full' is not a prop with [prop.log_stack]"),
            (good.clone(), [KINDS[0], KINDS[0]], "'prop.logs.low' is not a low stack"),
            (good.clone(), [KINDS[0], other], "another cell"),
        ] {
            let fault = pile_fault(&bed, kinds, [0.0, 1.0]).unwrap();
            assert!(fault.contains(says), "{fault}");
            assert!(plan_pile(&bed, kinds, [0.0, 1.0], [0.0; 2]).is_none());
        }
        assert_eq!(pile_fault(&good, KINDS, [0.0, 1.0]), None);
    }

    /// The bar of the stacks: one a load begun, the last one low under half a load, at most the
    /// bed's, and a gram of rounding begins none.
    #[test]
    fn the_stacks_follow_the_stock() {
        for (kg, stacks) in [
            (0.0, (0, false)),
            (0.3, (0, false)),
            (1.0, (1, true)),
            (19_999.0, (1, true)),
            (20_000.0, (1, false)),
            (40_000.0, (1, false)),
            (40_000.1, (1, false)),
            (40_001.0, (2, true)),
            (160_000.0, (4, false)),
            (339_000.0, (9, true)),
            (360_000.0, (9, false)),
            (361_000.0, (9, false)),
            (400_000.0, (9, false)),
        ] {
            assert_eq!(shown_stacks(kg, 9), stacks, "{kg} kg");
        }
        assert_eq!(shown_stacks(-5.0, 9), (0, false));
        let catalog = crate::simulation::economy::definitions::load_runtime_economy_catalog().unwrap();
        let logs = catalog.resource_runtime_id_for_id("logs").unwrap();
        assert!(catalog.ships_by_combination(logs));
        assert_eq!(catalog.resource_measure(logs).unwrap().payload_kg, LOG_STACK_KG);
    }

    /// The block reads into the layout's millimetres; a wrong one refuses its manifest by name.
    #[test]
    fn an_invalid_log_stack_refuses_its_manifest() {
        let manifest: AssetManifest = stack_toml("low").parse().unwrap();
        assert_eq!(manifest.prop_log_stack().unwrap().kind(), (StackFill::Low, CELL));
        for (from, to, says) in [
            ("fill = \"low\"", "fill = \"half\"", "half"),
            ("cell_m = [6.5, 5.5]", "cell_m = [6.0, 5.5]", "fit the cell"),
            ("variants = [", "graves = 5\nvariants = [", "unknown field"),
            ("[\"spruce_pine\"]", "[]", "[prop.log_stack] variants"),
        ] {
            let error = stack_toml("low").replacen(from, to, 1).parse::<AssetManifest>().unwrap_err().to_string();
            assert!(error.contains(says), "{to}: {error}");
        }
    }
}
