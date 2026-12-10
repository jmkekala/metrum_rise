// SPDX-License-Identifier: GPL-3.0-or-later

//! A prop of a house's back yard (`PARCEL-13` round P13x, `docs/parcels.md` sections 21.5 and
//! 21.33): a grill shelter, a playhouse, a garden swing, a trampoline, as the manifest states it
//! in `[prop.yard]`, mirroring the model's facts (`footprint`, `variants`, `cutout`) and whether
//! the model has a front (its +Z, the open side or the veranda, faces the house). The registry
//! lists the valid yard props by id ([`crate::assets::AssetRegistry`]); a generated house plot
//! takes its props from that list (`simulation/parcels/plot/yard_props.rs`). Read at
//! registration and by `metrum-asset`'s check; never in a tick.

use super::AssetManifest;
use super::line::LineCutout;
use crate::assets::ManifestError;
use serde::Deserialize;

/// The largest a yard prop may be along any axis, metres: the renderer's far cut is set by it
/// (a prop under 4 m covers under two pixels beyond 1,871 m on the game's default view).
pub const YARD_PROP_MAX_M: f32 = 4.0;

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
        let name_ok = |s: &str| {
            !s.is_empty()
                && s.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        };
        if bounds.iter().any(|&b| b.is_nan() || b >= YARD_PROP_MAX_M) {
            return fail("a yard prop's bounding_size_m must be under 4 m along every axis");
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
            return fail("footprint points must be finite and within 2 m of the pivot");
        }
        let mm = self.footprint_mm();
        if !crate::simulation::parcels::geom::is_simple(&mm)
            || crate::simulation::parcels::geom::twice_area(&mm) == 0
        {
            return fail("footprint must be a simple polygon with an area");
        }
        if self.variants.is_empty() || !self.variants.iter().all(|v| name_ok(v)) {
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
        Ok(())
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
        "/../godot/tests/mods/yard-props/assets"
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
            "/../godot/tests/mods/verkkoaita-fence/assets/prop.boundary.verkkoaita_post/asset.toml"
        );
        let post: AssetManifest = std::fs::read_to_string(fence).unwrap().parse().unwrap();
        assert!(post.prop_yard().is_none());
    }

    /// Bar P13x-1: an invalid `[prop.yard]` refuses its manifest with the block's message: a prop
    /// of 4 m or more, a footprint of two points or crossing itself, no variant, an unknown key.
    #[test]
    fn an_invalid_yard_block_refuses_its_manifest() {
        let (_, swing) = pack().remove(2);
        assert!(swing.parse::<AssetManifest>().is_ok());
        for (from, to, says) in [
            (
                "bounding_size_m = [2.6",
                "bounding_size_m = [4.2",
                "under 4 m",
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
        ] {
            assert!(swing.contains(from), "{from}");
            let text = swing.replacen(from, to, 1);
            let error = text.parse::<AssetManifest>().unwrap_err().to_string();
            assert!(error.contains(says), "{from}: {error}");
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
