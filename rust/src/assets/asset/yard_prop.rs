// SPDX-License-Identifier: GPL-3.0-or-later

//! A prop of a house's back yard (`PARCEL-13` round P13x, `docs/parcels.md` sections 21.5 and
//! 21.33): a grill shelter, a playhouse, a garden swing, a trampoline, as the manifest states it
//! in `[prop.yard]`, mirroring the model's facts (`footprint`, `variants`, `cutout`) and whether
//! the model has a front (its +Z, the open side or the veranda, faces the house). The registry
//! lists the valid yard props by id ([`crate::assets::AssetRegistry`]); a generated house plot
//! takes its props from that list (`simulation/parcels/plot/yard_props.rs`). Read at
//! registration and by `metrum-asset`'s check; never in a tick.
//!
//! **Lot props** (`PARCEL-92`): a yard prop with `[[prop.yard.use]]` rows is never a house's. Each
//! row names a set of buildings and a slot, a place the plot's recipe knows ([`LotSlot`]); a plot
//! takes the rows of its building's sets (`simulation/parcels/plot/lot_props.rs`), which the
//! registry keeps sorted ([`LotUse`]).
//!
//! **Lamps** (`PARCEL-94`): a yard prop with `[prop.yard.lamp]` lights the ground at night: its
//! heads ([`YardLamp`]) join the street lamps' book (`nodes/sim/render/street_lights/lots.rs`),
//! and its model's emission mask is the lens. A building's own yard prop part states the same lamp
//! (`MeshPart::lamp`, `PARCEL-101`). Render data only.

use super::AssetManifest;
use super::line::LineCutout;
use crate::assets::ManifestError;
use serde::{Deserialize, Serialize};

/// The largest a yard prop may be along any axis, metres (`PARCEL-92`: a light mast is 12.15 m).
/// The renderer's far cut does not follow it (`fences.rs` `LOT_LAYER_DRAW_DISTANCE_M`).
pub const YARD_PROP_MAX_M: f32 = 13.0;
/// The highest a lamp's head may be, metres: its light reaches 20 m past its height, and a
/// reach of 32 m touches at most 25 of the 16 m lamp cells, the stated bound of a head's pack.
pub const YARD_LAMP_MAX_M: f32 = 12.0;
/// The most heads a lamp may have.
pub const YARD_LAMP_HEADS_MAX: u8 = 4;
/// The most camera distances `tiers_m` may state: the starts of the tiers after the first.
const TIERS_M_MAX: usize = 3;

/// A prop's place in a back yard (`[prop.yard]`).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PropYard {
    /// The ground-contact outline in the model's plan, `[x, z]` metres about the pivot (the
    /// facts' `footprint`, glTF axes, +Z the front): a simple polygon of three points or more.
    pub footprint: Vec<[f32; 2]>,
    /// Whether the model has a front: the plan turns its +Z toward the house.
    pub front: bool,
    /// The colour variants' ids, the default first; a row's variant code indexes it.
    pub variants: Vec<String>,
    /// The cutout tile, when the model has one (the trampoline's net), as `[prop.line.cutout]`.
    #[serde(default)]
    pub cutout: Option<LineCutout>,
    /// Where the prop is drawn no more, metres of camera distance, when that is nearer than
    /// where it covers two pixels (a model whose last tier is still heavy).
    #[serde(default)]
    pub end_m: Option<f32>,
    /// Where the tiers after the first start, metres of camera distance, rising; a tier not
    /// stated starts by the building props' pixel rule.
    #[serde(default)]
    pub tiers_m: Vec<f32>,
    /// The prop's lamp, when it is one (`[prop.yard.lamp]`, `PARCEL-94`).
    #[serde(default)]
    pub lamp: Option<YardLamp>,
    /// Where the prop stands on generated plots other than a house's (`[[prop.yard.use]]`,
    /// `PARCEL-92`). Empty: a prop of a house's back yard.
    #[serde(default, rename = "use")]
    pub uses: Vec<YardUse>,
}

/// A yard prop's lamp (`[prop.yard.lamp]`, `PARCEL-94`): where its heads shine down from. A mast's
/// lights side by side are one head: each head takes a place in every lamp cell it reaches.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct YardLamp {
    /// The lens' height over the pivot, metres, at most [`YARD_LAMP_MAX_M`].
    pub height_m: f32,
    /// How far the lens stands from the pivot's axis, metres.
    #[serde(default)]
    pub offset_m: f32,
    /// The heads, turned evenly about the axis, the first toward the model's front (+Z). The
    /// editor's document holds every number as a float, so `2.0` reads as 2.
    #[serde(default = "default_count", deserialize_with = "whole_count")]
    pub count: u8,
}

impl YardLamp {
    /// The heads about the pivot, metres, glTF axes. O(heads).
    pub fn heads(self) -> impl Iterator<Item = [f32; 3]> {
        (0..self.count).map(move |k| {
            // the quarter and half turns exact
            let (x, z) = match (self.count, k) {
                (_, 0) => (0.0, 1.0),
                (2, _) | (4, 2) => (0.0, -1.0),
                (4, 1) => (1.0, 0.0),
                (4, _) => (-1.0, 0.0),
                _ => {
                    let turn = f32::from(k) / f32::from(self.count) * std::f32::consts::TAU;
                    (turn.sin(), turn.cos())
                }
            };
            [x * self.offset_m, self.height_m, z * self.offset_m]
        })
    }

    /// Whether every head stands in the model's bounds `lo`..`hi`, to `tolerance` metres. O(heads).
    pub(crate) fn within(self, lo: [f32; 3], hi: [f32; 3], tolerance: f32) -> bool {
        self.heads().all(|head| {
            (0..3).all(|i| head[i] >= lo[i] - tolerance && head[i] <= hi[i] + tolerance)
        })
    }

    /// The lamp as a sort key: by height, then offset, then heads (all positive, so their bits'
    /// order is theirs).
    pub fn key(self) -> [u32; 3] {
        [self.height_m.to_bits(), self.offset_m.to_bits(), u32::from(self.count)]
    }

    // What is wrong with the lamp of a prop of bounds `bounds`, if anything. O(1).
    pub(super) fn wrong(&self, bounds: [f32; 3]) -> Option<&'static str> {
        let top = YARD_LAMP_MAX_M.min(bounds[1]);
        if !(self.height_m > 0.0 && self.height_m <= top) {
            Some("lamp height_m must be above 0, at most 12 m and within the prop's height")
        } else if !(self.offset_m >= 0.0 && self.offset_m <= bounds[0].max(bounds[2])) {
            Some("lamp offset_m must be 0 or more and within the prop's plan")
        } else if !(1..=YARD_LAMP_HEADS_MAX).contains(&self.count) {
            Some("lamp count must be 1 to 4")
        } else if self.count > 1 && self.offset_m == 0.0 {
            Some("a lamp of several heads needs their offset_m")
        } else {
            None
        }
    }
}

/// One use of a lot prop (`[[prop.yard.use]]`, `PARCEL-92`): which buildings take it, where on
/// their plot and how many of them.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct YardUse {
    /// The set of buildings: a recipe's (`shop`, `row`, `industry`) or one a building names
    /// (`[building] yard_set`).
    pub set: String,
    /// The slot the prop stands in.
    pub slot: LotSlot,
    /// The building levels that take it; all when omitted.
    #[serde(default)]
    pub levels: Vec<u8>,
    /// Plots in 100 that take it.
    #[serde(default = "default_share")]
    pub share: u8,
    /// The most copies on a plot.
    #[serde(default = "default_count")]
    pub count: u8,
    /// The order within the slot, the lowest first: a smaller prop of a higher rank takes the
    /// room a larger one did not fit.
    #[serde(default)]
    pub rank: u8,
}

fn default_share() -> u8 {
    100
}

fn default_count() -> u8 {
    1
}

fn whole_count<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<u8, D::Error> {
    crate::simulation::economy::definitions::deserialize_unsigned_from_number(deserializer, "u8")
}

/// A slot of a generated plot, in the order a plot fills them: a place its recipe knows without
/// a search (`simulation/parcels/plot/lot_props.rs` gives each one's rooms).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LotSlot {
    /// The middle of a head line of the court's parking places, facing them, on the paving.
    Island,
    /// The unpaved ground between the street and a column of places, facing the street.
    DriveMouth,
    /// The unpaved ground beside the court, at its building end, facing the building.
    CourtSide,
    /// The same ground at its street end, facing the street.
    StreetCorner,
    /// Beside a loading dock's lane, on its side away from the court: before a side dock's turning
    /// yard, else before the bay's street end; on paving or not, facing the building.
    DockSide,
}

impl LotSlot {
    /// Every slot, in the order a plot fills them.
    pub const ALL: [LotSlot; 5] = [
        LotSlot::Island,
        LotSlot::DriveMouth,
        LotSlot::CourtSide,
        LotSlot::StreetCorner,
        LotSlot::DockSide,
    ];

    /// The slot's name in a manifest.
    pub fn name(self) -> &'static str {
        match self {
            LotSlot::Island => "island",
            LotSlot::DriveMouth => "drive_mouth",
            LotSlot::CourtSide => "court_side",
            LotSlot::StreetCorner => "street_corner",
            LotSlot::DockSide => "dock_side",
        }
    }
}

// An id of lowercase letters, digits and underscores.
pub(crate) fn id_ok(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

impl PropYard {
    /// Checks the block, with the prop's plan bounds `bounds` (`[prop] bounding_size_m`).
    /// O(footprint² + variants²).
    pub(crate) fn validate(&self, asset_id: &str, bounds: [f32; 3]) -> Result<(), ManifestError> {
        let fail = |message: &str| {
            Err(ManifestError::Validation(format!(
                "asset_id '{asset_id}': [prop.yard] {message}"
            )))
        };
        if bounds.iter().any(|&b| b.is_nan() || b >= YARD_PROP_MAX_M) {
            return fail("a yard prop's bounding_size_m must be under 13 m along every axis");
        }
        if self.footprint.len() < 3 {
            return fail("footprint must hold three points or more");
        }
        let half = YARD_PROP_MAX_M / 2.0;
        if self
            .footprint
            .iter()
            .any(|p| !(p[0].abs() <= half && p[1].abs() <= half))
        {
            return fail("footprint points must be finite and within 6.5 m of the pivot");
        }
        let mm = self.footprint_mm();
        if !crate::simulation::parcels::geom::is_simple(&mm)
            || crate::simulation::parcels::geom::twice_area(&mm) == 0
        {
            return fail("footprint must be a simple polygon with an area");
        }
        if self.variants.is_empty() || !self.variants.iter().all(|v| id_ok(v)) {
            return fail(
                "variants must list at least one id of lowercase letters, digits and underscores",
            );
        }
        if (1..self.variants.len()).any(|i| self.variants[..i].contains(&self.variants[i])) {
            return fail("variants must be unique");
        }
        if let Some(cut) = &self.cutout {
            let positive = |v: f32| v.is_finite() && v > 0.0;
            if cut.file.is_empty()
                || !(positive(cut.alpha_cutoff) && cut.alpha_cutoff < 1.0)
                || !(positive(cut.coverage) && cut.coverage <= 1.0)
                || !cut.texels_per_m.iter().all(|&v| positive(v))
                || !cut.cell_m.iter().all(|&v| positive(v))
            {
                return fail(
                    "cutout needs a file, alpha_cutoff and coverage in (0, 1], texels_per_m and \
                     cell_m above 0",
                );
            }
        }
        if let Some(wrong) = self.lamp.and_then(|lamp| lamp.wrong(bounds)) {
            return fail(wrong);
        }
        let rising = self.tiers_m.iter().chain(&self.end_m);
        if self.tiers_m.len() > TIERS_M_MAX
            || !rising
                .scan(0.0f32, |last, &v| {
                    let ok = v.is_finite() && v > *last;
                    *last = v;
                    Some(ok)
                })
                .all(|ok| ok)
        {
            return fail("tiers_m must hold at most three rising distances above 0, end_m past them");
        }
        for (i, u) in self.uses.iter().enumerate() {
            let wrong = if !id_ok(&u.set) {
                "set must be an id of lowercase letters, digits and underscores"
            } else if u.levels.iter().any(|l| !(1..=8).contains(l)) {
                "levels must be 1 to 8"
            } else if !(1..=100).contains(&u.share) {
                "share must be 1 to 100"
            } else if u.count == 0 {
                "count must be at least 1"
            } else {
                continue;
            };
            return fail(&format!("use row {}: {wrong}", i + 1));
        }
        Ok(())
    }

    /// Whether the prop is a lot prop: placed by its `use` rows, never in a house's back yard.
    pub fn is_lot_prop(&self) -> bool {
        !self.uses.is_empty()
    }

    /// The footprint in whole millimetres, each coordinate rounded to the nearest. O(points).
    pub fn footprint_mm(&self) -> Vec<[i64; 2]> {
        (self.footprint.iter())
            .map(|p| p.map(|v| (f64::from(v) * 1000.0).round() as i64))
            .collect()
    }

    /// The plan's numbers of the prop: its footprint's box in millimetres, its front and its
    /// variants' count. O(footprint).
    pub fn kind(&self) -> YardKind {
        let mut b = [i64::MAX, i64::MAX, i64::MIN, i64::MIN];
        for p in &self.footprint {
            let [x, z] = p.map(|v| (f64::from(v) * 1000.0).round() as i64);
            b = [b[0].min(x), b[1].min(z), b[2].max(x), b[3].max(z)];
        }
        YardKind {
            box_mm: b,
            front: self.front,
            variants: self.variants.len().min(usize::from(u8::MAX)) as u8,
        }
    }
}

/// What the yard props' plan reads of a prop (`plot/yard_props.rs`): integers only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct YardKind {
    /// The footprint's box about the pivot, `[x0, z0, x1, z1]` millimetres, glTF axes.
    pub box_mm: [i64; 4],
    /// Whether the prop has a front (+Z) that faces the house.
    pub front: bool,
    /// The colour variants' count, at least one.
    pub variants: u8,
}

/// One `use` row as a plot reads it (`plot/lot_props.rs`, `PARCEL-92`), kept sorted by slot, rank,
/// asset id and row in the registry ([`crate::assets::AssetRegistry`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LotUse {
    /// Where it stands.
    pub slot: LotSlot,
    /// The order within the slot.
    pub rank: u8,
    /// The prop's index in the registry's yard props, the houses' first (a row's piece code).
    pub prop: u8,
    /// The building levels that take it, level `l` in bit `l - 1`.
    pub levels: u8,
    /// Plots in 100 that take it.
    pub share: u8,
    /// The most copies on a plot.
    pub count: u8,
    /// The prop's numbers.
    pub kind: YardKind,
}

impl YardUse {
    /// The row as a plot reads it, of the prop at `prop` with the numbers `kind`. O(levels).
    pub(crate) fn plan_row(&self, prop: u8, kind: YardKind) -> LotUse {
        let levels = (self.levels.iter()).fold(0u8, |bits, l| bits | 1 << (l - 1));
        LotUse {
            slot: self.slot,
            rank: self.rank,
            prop,
            levels: if self.levels.is_empty() { u8::MAX } else { levels },
            share: self.share,
            count: self.count,
            kind,
        }
    }
}

impl AssetManifest {
    /// The prop's yard block, if it is a yard prop.
    pub fn prop_yard(&self) -> Option<&PropYard> {
        self.prop.as_ref()?.yard.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use crate::assets::{AssetManifest, AssetRegistry};

    const PACK: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../godot/tests/mods/yard-props/assets"
    );

    // The yard props' test pack's manifests, by folder name.
    fn pack() -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = (std::fs::read_dir(PACK).unwrap())
            .map(|e| e.unwrap().path())
            .map(|p| {
                let text = std::fs::read_to_string(p.join("asset.toml")).unwrap();
                (p.file_name().unwrap().to_string_lossy().into_owned(), text)
            })
            .collect();
        out.sort();
        out
    }

    /// Bar P13x-1, the contract: the registry lists the valid yard props sorted by id, their
    /// plan numbers in that order (the grill shelter's and the playhouse's front, every kind's
    /// two colours, the box of its footprint); a registry without yard props lists none, with no
    /// error; a line piece is not a yard prop.
    #[test]
    fn the_registry_lists_the_valid_yard_props_by_id() {
        let mut registry = AssetRegistry::default();
        let mut kinds = Vec::new();
        registry.yard_kinds(&mut kinds);
        assert_eq!((registry.yard_prop_ids().count(), kinds.len()), (0, 0));
        for (_, text) in pack().into_iter().rev() {
            registry.register("yard-props", text.parse().unwrap(), String::new());
        }
        let ids: Vec<&str> = registry.yard_prop_ids().collect();
        assert_eq!(
            ids,
            [
                "yard-props:prop.yard.grillikatos",
                "yard-props:prop.yard.leikkimokki",
                "yard-props:prop.yard.pihakeinu",
                "yard-props:prop.yard.trampoliini",
            ]
        );
        registry.yard_kinds(&mut kinds);
        let fronts: Vec<(bool, u8)> = kinds.iter().map(|k| (k.front, k.variants)).collect();
        assert_eq!(fronts, [(true, 2), (true, 2), (false, 2), (false, 2)]);
        assert_eq!(kinds[0].box_mm, [-1_345, -1_145, 1_345, 945]);
        assert_eq!(kinds[3].box_mm, [-1_741, -1_741, 1_741, 1_741]);
        let fence = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../godot/tests/mods/verkkoaita-fence/assets/prop.boundary.verkkoaita_post/asset.toml"
        );
        let post: AssetManifest = std::fs::read_to_string(fence).unwrap().parse().unwrap();
        assert!(post.prop_yard().is_none());
    }

    /// `PARCEL-94`: a lamp's heads turned evenly about its axis, the first toward +Z.
    #[test]
    fn a_lamps_heads_turn_evenly_about_its_axis() {
        let heads = |count| -> Vec<[f32; 3]> {
            super::YardLamp { height_m: 6.0, offset_m: 0.75, count }.heads().collect()
        };
        assert_eq!(heads(1), [[0.0, 6.0, 0.75]]);
        assert_eq!(heads(2), [[0.0, 6.0, 0.75], [0.0, 6.0, -0.75]]);
        assert_eq!(heads(4)[1..], [[0.75, 6.0, 0.0], [0.0, 6.0, -0.75], [-0.75, 6.0, 0.0]]);
        let three = heads(3);
        let sum = three.iter().fold([0.0f32; 2], |s, h| [s[0] + h[0], s[1] + h[2]]);
        assert!(three.len() == 3 && sum.iter().all(|v| v.abs() < 1e-6), "{three:?}");
    }

    /// Bar P13x-1: an invalid `[prop.yard]` refuses its manifest with the block's message: a prop
    /// of 13 m or more, a footprint of two points or crossing itself, no variant, an unknown key.
    #[test]
    fn an_invalid_yard_block_refuses_its_manifest() {
        let (_, swing) = pack().remove(2);
        assert!(swing.parse::<AssetManifest>().is_ok());
        for (from, to, says) in [
            (
                "bounding_size_m = [2.6",
                "bounding_size_m = [13.2",
                "under 13 m",
            ),
            (
                "footprint = [[",
                "footprint = [[0.0, 0.0], [1.0, 1.0]]\nunused = [[",
                "unknown field",
            ),
            (
                "variants = [\"red\", \"green\"]",
                "variants = []",
                "variants",
            ),
            ("front = false", "front = false\nextra = 1", "unknown field"),
            ("front = false", "front = false\nend_m = 4.0\ntiers_m = [5.0]", "tiers_m"),
            ("front = false", "front = false\ntiers_m = [1.0, 2.0, 3.0, 4.0]", "tiers_m"),
        ] {
            assert!(swing.contains(from), "{from}");
            let text = swing.replacen(from, to, 1);
            let error = text.parse::<AssetManifest>().unwrap_err().to_string();
            assert!(error.contains(says), "{from}: {error}");
        }
        // the `use` rows (`PARCEL-92`)
        for (row, says) in [
            ("set = \"shop\", slot = \"island\"", None),
            ("set = \"shop\", slot = \"roof\"", Some("roof")),
            ("set = \"Shop A\", slot = \"island\"", Some("use row 1: set")),
            ("set = \"shop\", slot = \"island\", share = 0", Some("share")),
            ("set = \"shop\", slot = \"island\", count = 0", Some("count")),
            ("set = \"shop\", slot = \"island\", levels = [9]", Some("levels")),
        ] {
            let to = format!("front = false
end_m = 40.0
tiers_m = [5.0, 12.0]
use = [{{ {row} }}]");
            let read = swing.replacen("front = false", &to, 1).parse::<AssetManifest>();
            match (read, says) {
                (Ok(_), None) => {}
                (Err(e), Some(says)) => assert!(e.to_string().contains(says), "{row}: {e}"),
                (read, _) => panic!("{row}: {:?}", read.err()),
            }
        }
        // the lamp (`PARCEL-94`): the swing is 2.05 m high
        for (lamp, says) in [
            ("height_m = 1.5", None),
            ("height_m = 1.5, offset_m = 0.4, count = 2", None),
            ("offset_m = 0.4", Some("height_m")),
            ("height_m = 0.0", Some("height_m")),
            ("height_m = 5.0", Some("height_m")),
            ("height_m = 1.5, offset_m = -0.1", Some("offset_m")),
            ("height_m = 1.5, offset_m = 9.0", Some("offset_m")),
            ("height_m = 1.5, offset_m = 0.4, count = 5", Some("count")),
            ("height_m = 1.5, count = 2", Some("offset_m")),
            ("height_m = 1.5, colour = 1", Some("unknown field")),
        ] {
            let to = format!("front = false\nlamp = {{ {lamp} }}");
            let read = swing.replacen("front = false", &to, 1).parse::<AssetManifest>();
            match (read, says) {
                (Ok(m), None) => assert!(m.prop_yard().unwrap().lamp.is_some()),
                (Err(e), Some(says)) => assert!(e.to_string().contains(says), "{lamp}: {e}"),
                (read, _) => panic!("{lamp}: {:?}", read.err()),
            }
        }
        let start = swing.find("footprint = ").unwrap();
        let end = start + swing[start..].find('\n').unwrap();
        for (points, says) in [
            ("[[0.0, 0.0], [1.0, 0.0]]", "three points"),
            ("[[0.0, 0.0], [1.0, 1.0], [1.0, 0.0], [0.0, 1.0]]", "simple"),
        ] {
            let text = format!("{}footprint = {points}{}", &swing[..start], &swing[end..]);
            let error = text.parse::<AssetManifest>().unwrap_err().to_string();
            assert!(error.contains(says), "{points}: {error}");
        }
    }
}
