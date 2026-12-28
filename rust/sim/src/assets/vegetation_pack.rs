// SPDX-License-Identifier: GPL-3.0-or-later

//! Vegetation packs (`VEG-54`): a pack folder whose `vegetation.toml` says it carries the art
//! of the trees, yard plants, rocks and forest floor, in place of an `assets/` folder.
//!
//! Only the look moves into a pack. Species, biome mixes and placement stay in the game, so the
//! plants grown are the same with any vegetation pack or none. Rust reads and checks the two
//! manifests and the layout's metadata files; Godot loads the meshes and textures.

use super::{ManifestError, PackManifest};
use serde::Deserialize;
use std::path::{Path, PathBuf};

/// Layout version of the pack's `vegetation/` folder this build reads. A pack of another
/// format is refused, never read in part.
pub const VEGETATION_FORMAT: u32 = 1;

/// The converters' metadata files a pack of [`VEGETATION_FORMAT`] holds, relative to the pack
/// folder. The renderers read each one before any model of its folder.
pub const VEGETATION_METADATA: [&str; 4] = [
    "vegetation/trees/trees.json",
    "vegetation/landscape/landscape.json",
    "vegetation/understory/understory.json",
    "vegetation/impostors/tree_impostors.json",
];

/// The art budget a vegetation pack was built to. Two packs of one release share their
/// sources and differ only in this budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VegetationQuality {
    /// Fewer triangles, smaller textures and fewer look-alike forest-floor models.
    Standard,
    /// The full art.
    High,
}

impl VegetationQuality {
    /// The manifest's spelling, which the graphics setting stores too.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::High => "high",
        }
    }
}

/// `vegetation.toml`, deserialized and checked.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VegetationManifest {
    /// Layout version; must equal [`VEGETATION_FORMAT`].
    pub format: u32,
    /// The art budget the pack was built to.
    pub quality: VegetationQuality,
}

impl std::str::FromStr for VegetationManifest {
    type Err = ManifestError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let manifest: Self = toml::from_str(s)?;
        if manifest.format != VEGETATION_FORMAT {
            return Err(ManifestError::Validation(format!(
                "vegetation format {} is not this game's ({VEGETATION_FORMAT})",
                manifest.format
            )));
        }
        Ok(manifest)
    }
}

/// One readable vegetation pack folder.
#[derive(Debug, Clone)]
pub struct VegetationPack {
    /// The pack's `pack.toml`.
    pub pack: PackManifest,
    /// The pack's `vegetation.toml`.
    pub manifest: VegetationManifest,
    /// The pack folder; the renderers resolve every file against it.
    pub dir: PathBuf,
}

/// Reads the pack folder `dir`. `Ok(None)` when it holds no `vegetation.toml` (another kind of
/// pack); `Err` with the reason when it does but cannot be read as a vegetation pack.
pub fn read_vegetation_pack(dir: &Path) -> Result<Option<VegetationPack>, String> {
    let vegetation_toml = dir.join("vegetation.toml");
    if !vegetation_toml.is_file() {
        return Ok(None);
    }
    let read = |name: &str| {
        std::fs::read_to_string(dir.join(name))
            .map_err(|error| format!("cannot read {name}: {error}"))
    };
    let pack: PackManifest = read("pack.toml")?
        .parse()
        .map_err(|error| format!("pack.toml: {error}"))?;
    let manifest: VegetationManifest = read("vegetation.toml")?
        .parse()
        .map_err(|error| format!("vegetation.toml: {error}"))?;
    if let Some(missing) = VEGETATION_METADATA
        .iter()
        .find(|file| !dir.join(file).is_file())
    {
        return Err(format!("{missing} is missing"));
    }
    Ok(Some(VegetationPack {
        pack,
        manifest,
        dir: dir.to_path_buf(),
    }))
}

/// Every vegetation pack folder directly under `mods`, in name order, each read or refused
/// with its reason. O(packs) directory reads; no file past the manifests is opened.
pub fn vegetation_packs(mods: &Path) -> Vec<(PathBuf, Result<VegetationPack, String>)> {
    let Ok(entries) = std::fs::read_dir(mods) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok())
        .filter(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    dirs.sort();
    dirs.into_iter()
        .filter_map(|dir| match read_vegetation_pack(&dir) {
            Ok(None) => None,
            Ok(Some(pack)) => Some((dir, Ok(pack))),
            Err(reason) => Some((dir, Err(reason))),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PACK_TOML: &str = "pack_id = \"vegetation-high\"\nschema_version = 1\n\
        display_name = \"Vegetation (high)\"\nversion = \"0.1.0\"\nauthor = \"Metrum Rise\"\n\
        license = \"CC-BY-4.0\"\n";

    fn pack_dir(name: &str, vegetation: Option<&str>, metadata: usize) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "metrum_vegetation_pack_{}_{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("pack.toml"), PACK_TOML).unwrap();
        if let Some(text) = vegetation {
            std::fs::write(dir.join("vegetation.toml"), text).unwrap();
        }
        for file in &VEGETATION_METADATA[..metadata] {
            let path = dir.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "{}").unwrap();
        }
        dir
    }

    #[test]
    fn reads_a_complete_pack_and_skips_other_packs() {
        let dir = pack_dir("complete", Some("format = 1\nquality = \"high\"\n"), 4);
        let pack = read_vegetation_pack(&dir).unwrap().unwrap();
        assert_eq!(pack.pack.pack_id, "vegetation-high");
        assert_eq!(pack.manifest.quality, VegetationQuality::High);
        let other = pack_dir("buildings", None, 0);
        assert!(read_vegetation_pack(&other).unwrap().is_none());
        for dir in [dir, other] {
            std::fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn a_share_archive_carries_the_whole_vegetation_folder() {
        let dir = pack_dir("archive", Some("format = 1\nquality = \"high\"\n"), 4);
        std::fs::write(dir.join("vegetation/trees/birch_0.glb"), "glb").unwrap();
        std::fs::write(dir.join("notes.txt"), "not part of the pack").unwrap();
        let inventory = super::super::archive::inventory(&dir).unwrap();
        let files: Vec<&str> = inventory.files.keys().map(String::as_str).collect();
        assert_eq!(
            files,
            [
                "pack.toml",
                "vegetation.toml",
                "vegetation/impostors/tree_impostors.json",
                "vegetation/landscape/landscape.json",
                "vegetation/trees/birch_0.glb",
                "vegetation/trees/trees.json",
                "vegetation/understory/understory.json",
            ]
        );
        assert_eq!(inventory.excluded, ["notes.txt"]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn refuses_another_format_an_unknown_key_and_a_missing_metadata_file() {
        let cases = [
            ("format", "format = 2\nquality = \"high\"\n", 4, "format 2"),
            (
                "key",
                "format = 1\nquality = \"high\"\nextra = 1\n",
                4,
                "unknown field",
            ),
            (
                "quality",
                "format = 1\nquality = \"ultra\"\n",
                4,
                "unknown variant",
            ),
            (
                "missing",
                "format = 1\nquality = \"standard\"\n",
                3,
                "tree_impostors.json is missing",
            ),
        ];
        for (name, text, metadata, reason) in cases {
            let dir = pack_dir(name, Some(text), metadata);
            let error = read_vegetation_pack(&dir).unwrap_err();
            assert!(error.contains(reason), "{name}: {error}");
            std::fs::remove_dir_all(dir).unwrap();
        }
    }
}
