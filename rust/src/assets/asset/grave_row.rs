// SPDX-License-Identifier: GPL-3.0-or-later

//! Grave rows (`PARCEL-98`): a model of five graves side by side (`[prop.grave_row]`) and the
//! beds of a placed building's lot that are filled with them (`[[building.grave_beds]]`).
//!
//! [`plan_grave_rows`] is pure lot geometry in asset-local metres, as the yard hedge's plan, so
//! the asset editor previews exactly the rows a placed cemetery holds; the lot layer's store
//! (`nodes/sim/core/lot_fences.rs`) only turns them onto the world. A building's graves are the
//! sum over its planned rows, never typed ([`crate::assets::AssetRegistry::graves`]).
//!
//! **A bed** is filled with lines from its end nearest the main entrance, in pairs back to back:
//! the first line faces the entrance's end, the second away from it, then a walk of
//! [`GRAVE_WALK_M`], and so on. In a line the cells of the row model stand side by side, centred
//! on the bed, or from both sides of a service way that crosses every line at the bed's middle.

use super::{AnchorType, AssetManifest, BuildingData, FRONT_INSET_M, PlacementMode};
use super::yard_prop::{YARD_PROP_MAX_M, id_ok};
use crate::assets::ManifestError;
use crate::simulation::economy::definitions::EconomyProfileRuntimeKind;
use crate::simulation::economy::graveyards::CEMETERY_SERVICE_CLASS;
use crate::simulation::parking::validation::is_dock_class;
use serde::{Deserialize, Serialize};

/// The graves of one row model: what [`shown_rows`] counts by, so the only number a
/// `[prop.grave_row]` may state.
pub const GRAVES_A_ROW: u32 = 5;
/// The walk between two pairs of lines, metres.
pub const GRAVE_WALK_M: f32 = 1.5;
/// The most graves a building may hold: its yard counts them in sixteen bits.
pub const GRAVES_MAX: u32 = 65_535;
/// The most beds a building may state. It bounds the manifest's overlap check (`O(beds²)`, 496
/// pairs at most), the editor's preview and the clearance ids a placed cemetery takes.
pub const GRAVE_BEDS_MAX: usize = 32;
/// The most row props a bed may alternate.
pub const GRAVE_BED_PROPS_MAX: usize = 8;

// The smallest cell a side, metres.
const CELL_MIN_M: f32 = 0.5;
// How far a bed may pass its lot's lines, metres (rounding).
const LOT_EPS_M: f32 = 0.001;

/// A row of graves as a prop (`[prop.grave_row]`), in the model's own axes: +Z the graves'
/// front, +X along the row.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PropGraveRow {
    /// The graves of the model, [`GRAVES_A_ROW`].
    pub graves: u32,
    /// The cell the model takes, metres: its width along the row (the pitch at which rows
    /// continue each other) and its depth.
    pub cell_m: [f32; 2],
    /// Where the model's pivot stands from the cell's centre, `[x, z]` metres, +Z toward the
    /// front.
    #[serde(default)]
    pub pivot_m: [f32; 2],
    /// The colour variants' ids, the default first.
    pub variants: Vec<String>,
}

/// What the layout reads of a row prop: whole millimetres.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GraveKind {
    /// The graves of a row.
    pub graves: u32,
    /// The cell's width and depth.
    pub cell_mm: [i64; 2],
    /// The pivot from the cell's centre, +Z toward the front.
    pub pivot_mm: [i64; 2],
    /// The colour variants' count, at least one.
    pub variants: u8,
}

/// The lot axis a bed's lines run along.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GraveLines {
    /// Lines along the asset's X, one behind another in Z.
    X,
    /// Lines along the asset's Z, one behind another in X.
    Z,
}

/// A rectangle of a placed building's lot filled with rows of graves
/// (`[[building.grave_beds]]`).
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct GraveBed {
    /// The rectangle's least corner, asset-local `[x, z]` metres.
    pub min: [f32; 2],
    /// The rectangle's greatest corner.
    pub max: [f32; 2],
    /// The axis the lines run along.
    pub lines: GraveLines,
    /// The row props to alternate along a line and from line to line: asset ids of the
    /// building's own pack, all of one cell.
    pub rows: Vec<String>,
    /// The width of a way across every line at the bed's middle, metres; none when 0.
    #[serde(default)]
    pub service_way_m: f32,
}

/// One planned row, asset-local. Its transform: upright, the model's +Z along `front` and its
/// pivot at `at`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GraveRow {
    /// The pivot, `[x, z]` metres.
    pub at: [f32; 2],
    /// The unit axis the graves face, `[x, z]`.
    pub front: [f32; 2],
    /// The row's prop, by its place in [`grave_props`].
    pub prop: u8,
    /// The prop's colour variant.
    pub variant: u8,
}

fn mm(v: f32) -> i64 {
    (f64::from(v) * 1000.0).round() as i64
}

/// What is wrong with the cell, the pivot, the variants or the bounds of a model that fills a bed
/// cell by cell: a grave row's or a log stack's. O(variants²).
pub(super) fn cell_fault(
    cell_m: [f32; 2],
    pivot_m: [f32; 2],
    variants: &[String],
    bounds: [f32; 3],
) -> Option<&'static str> {
    if !cell_m.iter().all(|c| (CELL_MIN_M..=YARD_PROP_MAX_M).contains(c)) {
        Some("cell_m must be 0.5 to 13 m a side")
    } else if !(0..2).all(|i| pivot_m[i].abs() <= cell_m[i] / 2.0) {
        Some("pivot_m must lie in the cell")
    } else if !(bounds[1] < YARD_PROP_MAX_M && bounds[0] <= cell_m[0] && bounds[2] <= cell_m[1]) {
        Some("bounding_size_m must fit the cell in plan and stay under 13 m high")
    } else if variants.is_empty()
        || !variants.iter().all(|v| id_ok(v))
        || (1..variants.len()).any(|i| variants[..i].contains(&variants[i]))
    {
        Some("variants must list at least one id of lowercase letters, digits and underscores, each once")
    } else {
        None
    }
}

/// What is wrong with the rectangle `min` to `max` as a bed of the building of `manifest`: it is
/// finite, inside the lot and off its front strip (`FRONT_INSET_M`). O(1).
pub(super) fn bed_rect_fault(
    building: &BuildingData,
    manifest: &AssetManifest,
    [min, max]: [[f32; 2]; 2],
) -> Option<String> {
    let half = [building.lot_width_cells, building.lot_depth_cells]
        .map(|cells| f32::from(cells) * super::validation::ZONE_CELL_M * 0.5);
    let corners = rect_corners(min, max);
    if !corners.iter().flatten().all(|v| v.is_finite()) || !(0..2).all(|k| min[k] < max[k]) {
        Some("needs a finite min below its max".into())
    } else if (corners.iter()).any(|c| (0..2).any(|k| c[k].abs() > half[k] + LOT_EPS_M)) {
        Some(format!("must lie inside the lot (x ±{}, z ±{} m)", half[0], half[1]))
    } else if manifest.front_edge().is_some_and(|(n, d)| {
        (corners.iter()).any(|c| n[0] * c[0] + n[1] * c[1] > d - FRONT_INSET_M + LOT_EPS_M)
    }) {
        Some(format!("must keep {FRONT_INSET_M} m behind the lot's front line"))
    } else {
        None
    }
}

/// The four corners of the rectangle `a` to `b`, in order round it.
pub(super) fn rect_corners(a: [f32; 2], b: [f32; 2]) -> [[f32; 2]; 4] {
    [a, [b[0], a[1]], b, [a[0], b[1]]]
}

impl PropGraveRow {
    /// Checks the block, with the prop's bounds `bounds` (`[prop] bounding_size_m`).
    /// O(variants²).
    pub(crate) fn validate(&self, asset_id: &str, bounds: [f32; 3]) -> Result<(), ManifestError> {
        let wrong = if self.graves != GRAVES_A_ROW {
            "graves must be 5: the rows shown are counted by fives"
        } else if let Some(wrong) = cell_fault(self.cell_m, self.pivot_m, &self.variants, bounds) {
            wrong
        } else {
            return Ok(());
        };
        Err(ManifestError::Validation(format!(
            "asset_id '{asset_id}': [prop.grave_row] {wrong}"
        )))
    }

    /// The layout's numbers of the prop. O(1).
    pub fn kind(&self) -> GraveKind {
        GraveKind {
            graves: self.graves,
            cell_mm: self.cell_m.map(mm),
            pivot_mm: self.pivot_m.map(mm),
            variants: self.variants.len().min(usize::from(u8::MAX)) as u8,
        }
    }
}

impl GraveBed {
    /// The bed's four corners, asset-local `[x, z]`, in order round it.
    pub fn corners(&self) -> [[f32; 2]; 4] {
        rect_corners(self.min, self.max)
    }

    /// Whether the asset-local point lies in the bed. O(1).
    pub(crate) fn contains(&self, p: [f32; 2]) -> bool {
        (0..2).all(|i| self.min[i] <= p[i] && p[i] <= self.max[i])
    }

    // The coordinates along and across the lines: indices into `[x, z]`.
    fn axes(&self) -> (usize, usize) {
        match self.lines {
            GraveLines::X => (0, 1),
            GraveLines::Z => (1, 0),
        }
    }

    // The lines the bed holds and the cells of a line, of rows with the cell `cell` (width,
    // depth): `n` lines are `n` cells and a walk between two pairs deep. O(1).
    pub(super) fn shape(&self, cell: [i64; 2]) -> (i64, i64) {
        let (along, across) = self.axes();
        let size = |i: usize| mm(self.max[i]) - mm(self.min[i]);
        let (walk, way) = (mm(GRAVE_WALK_M), mm(self.service_way_m));
        let (pair, depth) = (2 * cell[1] + walk, size(across));
        let lines = 2 * (depth.max(0) / pair) + ((depth.max(0) % pair) / cell[1]).min(2);
        let cells = if way > 0 {
            2 * ((size(along) - way).max(0) / 2 / cell[0])
        } else {
            size(along).max(0) / cell[0]
        };
        (lines, cells)
    }
}

/// The distinct row props `beds` name, in the order first named: what a [`GraveRow`]'s `prop`
/// indexes. O(beds x their props).
pub fn grave_props(beds: &[GraveBed]) -> Vec<&str> {
    let mut props: Vec<&str> = Vec::new();
    for id in beds.iter().flat_map(|bed| &bed.rows) {
        if !props.contains(&id.as_str()) {
            props.push(id);
        }
    }
    props
}

/// The cell every row prop of `bed` takes, `kinds` those of `props` ([`grave_props`]); what is
/// wrong when one is not a grave row or two differ. O(the bed's props).
pub(crate) fn bed_cell(
    bed: &GraveBed,
    props: &[&str],
    kinds: &[Option<GraveKind>],
) -> Result<[i64; 2], String> {
    let mut cell = None;
    for id in &bed.rows {
        let kind = (props.iter().position(|p| p == id))
            .and_then(|at| kinds[at])
            .ok_or_else(|| format!("'{id}' is not a prop with [prop.grave_row] of this pack"))?;
        if *cell.get_or_insert(kind.cell_mm) != kind.cell_mm {
            return Err(format!("'{id}' takes another cell than the bed's first row prop"));
        }
    }
    cell.ok_or_else(|| "names no row prop".into())
}

/// Lays the rows of `beds` of a building whose main entrance stands at `entrance` (asset-local
/// `[x, z]`), `kinds` the numbers of [`grave_props`] in that order (`None`: no such grave row).
/// The rows come in the order they are shown: whole lines, the nearest to the entrance first, and
/// in a line the nearest place first. A bed whose props are missing or of unlike cells lays
/// nothing, and beds of more than [`GRAVES_MAX`] graves together lay none at all
/// (`metrum-asset check` refuses both). Exact in whole millimetres. `O(R log R)` for the `R` rows.
pub fn plan_grave_rows(
    beds: &[GraveBed],
    kinds: &[Option<GraveKind>],
    entrance: [f32; 2],
) -> Vec<GraveRow> {
    let props = grave_props(beds);
    let laid: Vec<(usize, &GraveBed, [i64; 2])> = (beds.iter().enumerate())
        .filter_map(|(index, bed)| Some((index, bed, bed_cell(bed, &props, kinds).ok()?)))
        .collect();
    if grave_count(beds, kinds) > u64::from(GRAVES_MAX) {
        return Vec::new();
    }
    let door = entrance.map(|v| mm(v) as f64);
    let mut rows = Vec::new();
    for (index, bed, cell) in laid {
        let (along, across) = bed.axes();
        let (lines, cells) = bed.shape(cell);
        if lines == 0 || cells == 0 {
            continue;
        }
        let [lo, hi] = [bed.min, bed.max].map(|p| p.map(|v| mm(v) as f64));
        let [width, depth] = cell.map(|v| v as f64);
        let (walk, way) = (f64::from(GRAVE_WALK_M) * 1000.0, mm(bed.service_way_m).max(0) as f64);
        // the lines fill from the end nearest the entrance: `inward` away from it
        let near_lo = (door[across] - lo[across]).abs() <= (door[across] - hi[across]).abs();
        let (near, inward) = if near_lo { (lo[across], 1.0) } else { (hi[across], -1.0) };
        let middle = (lo[along] + hi[along]) * 0.5;
        let place = |k: i64| {
            let side = if 2 * k < cells { -0.5 } else { 0.5 };
            middle + (k as f64 + 0.5 - cells as f64 * 0.5) * width + side * way
        };
        let ends = [place(0), place(cells - 1)];
        let reach = door[along].clamp(ends[0], ends[1]) - door[along];
        for line in 0..lines {
            let offset = (line as f64 + 0.5) * depth + (line / 2) as f64 * walk;
            let centre = near + inward * offset;
            // back to back: the first of a pair faces the near end, the second the far one
            let ahead = if line % 2 == 0 { -inward } else { inward };
            let front = if along == 0 { [0.0, ahead] } else { [ahead, 0.0] };
            let right = [front[1], -front[0]];
            let distance = (reach.powi(2) + (centre - door[across]).powi(2)).round() as i64;
            for k in 0..cells {
                let turn = (line + k) as usize;
                let id = bed.rows[turn % bed.rows.len()].as_str();
                let prop = props.iter().position(|p| *p == id).unwrap_or(0);
                let Some(kind) = kinds[prop] else { continue };
                let pivot = kind.pivot_mm.map(|v| v as f64);
                let mut at = [0.0; 2];
                at[along] = place(k);
                at[across] = centre;
                let at: [f32; 2] = std::array::from_fn(|i| {
                    ((at[i] + right[i] * pivot[0] + front[i] * pivot[1]) / 1000.0) as f32
                });
                let beside = (place(k) - door[along]).abs().round() as i64;
                rows.push((
                    (distance, index, line, beside, k),
                    GraveRow {
                        at,
                        front: front.map(|v| (v + 0.0) as f32),
                        prop: prop as u8,
                        variant: (turn / bed.rows.len() % usize::from(kind.variants.max(1))) as u8,
                    },
                ));
            }
        }
    }
    rows.sort_unstable_by_key(|(key, _)| *key);
    rows.into_iter().map(|(_, row)| row).collect()
}

/// The graves `beds` hold with the row props `kinds` ([`plan_grave_rows`]' inputs), counted
/// without laying a row, so a bed past any limit costs nothing. O(beds x their props).
pub fn grave_count(beds: &[GraveBed], kinds: &[Option<GraveKind>]) -> u64 {
    let props = grave_props(beds);
    (beds.iter())
        .filter_map(|bed| Some(bed.shape(bed_cell(bed, &props, kinds).ok()?)))
        .map(|(lines, cells)| (lines * cells) as u64 * u64::from(GRAVES_A_ROW))
        .sum()
}

/// How many of a building's `rows` grave rows stand: `ceil((used - open_fetches) / 5)`, at most
/// `rows`. A grave reserved for a body still to be fetched (`open_fetches`) holds no stone. O(1).
pub fn shown_rows(used: u32, open_fetches: u32, rows: usize) -> usize {
    (used.saturating_sub(open_fetches).div_ceil(GRAVES_A_ROW) as usize).min(rows)
}

impl BuildingData {
    /// Checks the building's grave beds, of the manifest `manifest`: a placed building's, inside
    /// the lot and off its front strip (`FRONT_INSET_M`), apart from each other. The building's
    /// walls need the models' bounds and the row props their manifests: the asset check reads
    /// both. O(beds²).
    pub(crate) fn validate_grave_beds(&self, manifest: &AssetManifest) -> Result<(), ManifestError> {
        let fail = |message: String| {
            Err(ManifestError::Validation(format!(
                "asset_id '{}': {message}",
                manifest.asset_id
            )))
        };
        let beds = &self.grave_beds;
        if beds.is_empty() {
            return Ok(());
        }
        if self.placement_mode != PlacementMode::Explicit {
            return fail("only a building the player places holds [[building.grave_beds]]".into());
        }
        if beds.len() > GRAVE_BEDS_MAX {
            return fail(format!("at most {GRAVE_BEDS_MAX} [[building.grave_beds]]"));
        }
        for (i, bed) in beds.iter().enumerate() {
            let (along, _) = bed.axes();
            let wrong = if let Some(wrong) = bed_rect_fault(self, manifest, [bed.min, bed.max]) {
                wrong
            } else if !(bed.service_way_m >= 0.0 && bed.service_way_m < bed.max[along] - bed.min[along]) {
                "service_way_m must be 0 or more and narrower than the bed".into()
            } else if !(1..=GRAVE_BED_PROPS_MAX).contains(&bed.rows.len())
                || bed.rows.iter().any(|id| id.trim().is_empty() || id.contains([':', '/', '\\']))
            {
                format!("rows must name 1 to {GRAVE_BED_PROPS_MAX} props of this pack by asset id")
            } else if beds[..i].iter().any(|other| {
                (0..2).all(|k| other.min[k] < bed.max[k] && bed.min[k] < other.max[k])
            }) {
                "overlaps another bed".into()
            } else {
                continue;
            };
            return fail(format!("grave bed {} {wrong}", i + 1));
        }
        Ok(())
    }
}

impl AssetManifest {
    /// The main entrance on the plan, asset-local `[x, z]`: the building's point the nearest
    /// grave lines are counted from. The origin without one. O(anchors).
    pub(crate) fn main_entrance_xz(&self) -> [f32; 2] {
        crate::simulation::buildings::allocator::main_entrance_anchor(&self.anchors)
            .map_or([0.0; 2], |a| [a.position[0], a.position[2]])
    }

    /// The prop's grave row block, if it is one.
    pub fn prop_grave_row(&self) -> Option<&PropGraveRow> {
        self.prop.as_ref()?.grave_row.as_ref()
    }
}

/// Why a building cannot be exported or placed as a cemetery (`ECON-74`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CemeteryFault {
    /// The class `cemetery` without a profile of the kind `cemetery` that has workers.
    ProfileKind,
    /// A profile of the kind `cemetery` on another class.
    ServiceClass,
    /// No grave bed.
    Bed,
    /// No freight loading bay for the hearses.
    FreightBay,
}

impl CemeteryFault {
    /// The refusal in words, for the export, the asset check and placement.
    pub(crate) fn message(self) -> &'static str {
        match self {
            Self::ProfileKind => "a cemetery needs an economy profile of the kind cemetery",
            Self::ServiceClass => "a cemetery profile needs service_class cemetery",
            Self::Bed => "a cemetery needs at least one grave bed",
            Self::FreightBay => "a cemetery needs a freight loading bay for its hearses",
        }
    }
}

/// Whether an anchor of `anchor_type` and `vehicle_class` is a bay a hearse stands in. O(1).
pub(crate) fn is_hearse_bay(anchor_type: AnchorType, vehicle_class: Option<&str>) -> bool {
    anchor_type == AnchorType::LoadingBay && is_dock_class(vehicle_class)
}

/// The one rule of a cemetery (`ECON-74`), for the export, the asset check and placement: the
/// class and a profile of the kind `cemetery` go together, and the building has a grave bed and a
/// freight loading bay. `profile` is the bound profile's kind and workers. A building that is
/// neither passes. O(1); the caller reads the anchors for the bay.
pub(crate) fn cemetery_rule(
    service_class: Option<&str>,
    profile: Option<(EconomyProfileRuntimeKind, u32)>,
    has_bed: bool,
    has_freight_bay: bool,
) -> Result<(), CemeteryFault> {
    let class = service_class.is_some_and(|class| class.trim() == CEMETERY_SERVICE_CLASS);
    let kind = profile.filter(|p| p.0 == EconomyProfileRuntimeKind::Cemetery);
    match (class, kind) {
        (false, None) => Ok(()),
        (false, Some(_)) => Err(CemeteryFault::ServiceClass),
        (true, None | Some((_, 0))) => Err(CemeteryFault::ProfileKind),
        (true, Some(_)) if !has_bed => Err(CemeteryFault::Bed),
        (true, Some(_)) if !has_freight_bay => Err(CemeteryFault::FreightBay),
        (true, Some(_)) => Ok(()),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The coffin graves' row of the models: a 6.0 x 2.5 m cell, the pivot 0.78 m behind its
    /// centre.
    pub(crate) const ROW: GraveKind = GraveKind {
        graves: 5,
        cell_mm: [6_000, 2_500],
        pivot_mm: [0, -780],
        variants: 1,
    };

    /// A bed of the churchyard's three rows, lines along X.
    pub(crate) fn bed(min: [f32; 2], max: [f32; 2], service_way_m: f32) -> GraveBed {
        let rows = (1..=3).map(|n| format!("prop.grave.hautarivi_{n}")).collect();
        GraveBed { min, max, lines: GraveLines::X, rows, service_way_m }
    }

    // A row's lines across Z, nearest first, with each line's rows.
    fn lines(rows: &[GraveRow]) -> Vec<(f32, f32, usize)> {
        let mut out: Vec<(f32, f32, usize)> = Vec::new();
        for row in rows {
            match out.last_mut() {
                Some(last) if last.0 == row.at[1] => last.2 += 1,
                _ => out.push((row.at[1], row.front[1], 1)),
            }
        }
        out
    }

    /// The design's two figures: 13 lines of six cells give 78 rows and 390 graves on 39.0 by
    /// 41.5 m, 30 lines of fourteen 420 and 2,100 on 87.0 by 96.0 m; a millimetre less loses a line.
    #[test]
    fn the_designs_beds_hold_their_rows_and_graves() {
        let kinds = [Some(ROW); 3];
        for (size, rows, graves) in [([39.0, 41.5], 78, 390), ([87.0, 96.0], 420, 2_100)] {
            let bed = bed([-size[0] / 2.0, 0.0], [size[0] / 2.0, size[1]], 3.0);
            let laid = plan_grave_rows(std::slice::from_ref(&bed), &kinds, [0.0, -10.0]);
            assert_eq!((laid.len(), grave_count(std::slice::from_ref(&bed), &kinds)), (rows, graves));
            let mut short = bed;
            short.max[1] -= 0.001;
            let less = grave_count(&[short], &kinds);
            assert!(less < graves, "{less}");
        }
    }

    /// The churchyard's bed: lines in pairs back to back from the entrance's end, the odd one at
    /// the back wall facing it, a walk between pairs, the way free, neighbours of different
    /// models along a line and across a pair, the nearest line and place first.
    #[test]
    fn the_lines_stand_back_to_back_from_the_entrance() {
        let kinds = [Some(ROW); 3];
        let beds = [bed([-19.5, 42.9], [19.5, 84.4], 3.0)];
        let rows = plan_grave_rows(&beds, &kinds, [0.0, 0.0]);
        let lines = lines(&rows);
        assert_eq!(lines.len(), 13);
        assert!(lines.iter().all(|l| l.2 == 6));
        // the pivots stand behind their cells' centres: 42.9 + 1.25 + 0.78 facing -Z, the pair's
        // second 42.9 + 3.75 - 0.78 facing +Z, the next pair 6.5 m on
        for (line, z, front) in [(0, 44.93, -1.0), (1, 45.87, 1.0), (2, 51.43, -1.0), (12, 83.93, -1.0)] {
            assert!((lines[line].0 - z).abs() < 1e-4 && lines[line].1 == front, "{line}: {lines:?}");
        }
        let xs: Vec<f32> = rows[..6].iter().map(|r| r.at[0]).collect();
        assert_eq!(xs, [-4.5, 4.5, -10.5, 10.5, -16.5, 16.5]);
        let at = |x: f32, z: f32| {
            rows.iter().find(|r| r.at[0] == x && (r.at[1] - z).abs() < 1e-3).unwrap().prop
        };
        assert_ne!(at(-16.5, 44.93), at(-10.5, 44.93));
        assert_ne!(at(-16.5, 44.93), at(-16.5, 45.87));
        // an entrance behind the bed fills it from that side
        let from_back = plan_grave_rows(&beds, &kinds, [0.0, 100.0]);
        assert!(from_back[0].at[1] > 80.0 && from_back[0].front == [0.0, 1.0]);
    }

    /// Lines along Z are the same bed turned a quarter; a bed without a way packs its cells on
    /// its middle; the urn rows' narrower cell and their variants go round.
    #[test]
    fn a_turned_bed_and_a_bed_without_a_way() {
        let urn = GraveKind { cell_mm: [4_500, 2_500], variants: 2, ..ROW };
        let mut turned = bed([10.0, -7.0], [16.5, 7.0], 0.0);
        turned.lines = GraveLines::Z;
        turned.rows.truncate(1);
        let rows = plan_grave_rows(&[turned], &[Some(urn)], [0.0, 0.0]);
        assert_eq!(rows.len(), 6);
        assert_eq!(rows[0].front, [-1.0, 0.0]);
        let mut zs: Vec<f32> = rows[..3].iter().map(|r| r.at[1]).collect();
        zs.sort_by(f32::total_cmp);
        assert_eq!(zs, [-4.5, 0.0, 4.5]);
        assert!(rows.iter().any(|r| r.variant == 1) && rows.iter().all(|r| r.variant < 2));
    }

    /// A bed with a prop that is no grave row, or with unlike cells, lays nothing; so do beds
    /// past the sixteen-bit count, whatever their size, without laying a row.
    #[test]
    fn a_bed_that_cannot_be_laid_lays_nothing() {
        let beds = [bed([-19.5, 0.0], [19.5, 41.5], 3.0)];
        let urn = GraveKind { cell_mm: [4_500, 2_500], ..ROW };
        for kinds in [[Some(ROW), None, Some(ROW)], [Some(ROW), Some(urn), Some(ROW)]] {
            assert!(plan_grave_rows(&beds, &kinds, [0.0; 2]).is_empty());
            assert_eq!(grave_count(&beds, &kinds), 0);
        }
        let vast = [bed([-300_000.0, 0.0], [300_000.0, 300_000.0], 0.0)];
        assert!(grave_count(&vast, &[Some(ROW); 3]) > u64::from(GRAVES_MAX));
        assert!(plan_grave_rows(&vast, &[Some(ROW); 3], [0.0; 2]).is_empty());
    }

    /// The bar of the rows shown: none for none, one for one to five, two for six, every row when
    /// all are used and never more; graves whose body is still to be fetched come off first.
    #[test]
    fn the_rows_shown_follow_the_graves_in_use() {
        assert_eq!(shown_rows(0, 0, 78), 0);
        for used in 1..=5 {
            assert_eq!(shown_rows(used, 0, 78), 1);
        }
        assert_eq!(shown_rows(6, 0, 78), 2);
        assert_eq!((shown_rows(390, 0, 78), shown_rows(400, 0, 78)), (78, 78));
        assert_eq!((shown_rows(6, 1, 78), shown_rows(6, 6, 78), shown_rows(2, 5, 78)), (1, 0, 0));
        // beyond the clip only what is left counts
        assert_eq!(shown_rows(395, 6, 78), 78);
    }

    /// The manifest of the coffin graves' row `n` of three, four tiers.
    pub(crate) fn row_toml(n: usize) -> String {
        let mut toml = format!(
            "asset_id = \"prop.grave.hautarivi_{n}\"\ndisplay_name = \"Row\"\n
[prop]\ncategory = \"cemetery\"\nbounding_size_m = [5.83, 1.26, 0.74]\nsnap_mode = \"free\"\nterrain_behavior = \"conform_to_surface\"
[prop.grave_row]\ngraves = 5\ncell_m = [6.0, 2.5]\npivot_m = [0.0, -0.78]\nvariants = [\"mixed_granite\"]\n"
        );
        for tier in 0..4 {
            let from = tier * 20;
            toml.push_str(&format!("\n[[lods]]\nfile = \"row_lod{tier}.glb\"\ndistance_min_m = {from}\n"));
            if tier < 3 {
                toml.push_str(&format!("distance_max_m = {}\n", from + 20));
            }
        }
        toml
    }

    /// The block reads into the layout's millimetres; a wrong one refuses its manifest by name.
    #[test]
    fn an_invalid_grave_row_refuses_its_manifest() {
        let manifest: AssetManifest = row_toml(1).parse().unwrap();
        assert_eq!(manifest.prop_grave_row().unwrap().kind(), ROW);
        for (from, to, says) in [
            ("graves = 5", "graves = 4", "graves must be 5"),
            ("cell_m = [6.0, 2.5]", "cell_m = [6.0, 0.1]", "cell_m"),
            ("cell_m = [6.0, 2.5]", "cell_m = [5.0, 2.5]", "fit the cell"),
            ("-0.78", "-1.3", "pivot_m"),
            ("[\"mixed_granite\"]", "[]", "variants"),
            ("graves = 5", "graves = 5\nextra = 1", "unknown field"),
        ] {
            let error = row_toml(1).replacen(from, to, 1).parse::<AssetManifest>().unwrap_err().to_string();
            assert!(error.contains(says), "{to}: {error}");
        }
    }
}
