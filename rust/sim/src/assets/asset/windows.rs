// SPDX-License-Identifier: GPL-3.0-or-later

//! What a building's asset says about its windows (`RENDER-118`), in the manifest's optional
//! `[windows]` table. Only the renderer and the asset editor read it, so it is kept beside
//! [`AssetManifest`](super::AssetManifest), which checks it and does not hold it.

use crate::assets::ManifestError;
use serde::Deserialize;
use std::path::Path;

/// The words of `interior`.
pub const INTERIORS: [&str; 5] = ["home", "shop", "office", "hall", "none"];

/// The `[windows]` table.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetWindows {
    /// What is seen behind the glass, one of [`INTERIORS`]; `None`: the building's use decides.
    #[serde(default)]
    pub interior: Option<String>,
}

impl AssetWindows {
    /// Takes the table out of a parsed manifest and checks it. O(1).
    pub(super) fn take(manifest: &mut toml::Table) -> Result<Option<Self>, ManifestError> {
        let Some(table) = manifest.remove("windows") else {
            return Ok(None);
        };
        let windows: Self = table
            .try_into()
            .map_err(|error| ManifestError::Validation(format!("[windows]: {error}")))?;
        if let Some(word) = &windows.interior {
            check_interior(word).map_err(ManifestError::Validation)?;
        }
        Ok(Some(windows))
    }

    /// The table of a manifest's `text`; the default where it has none or does not parse.
    pub fn of_text(text: &str) -> Self {
        toml::from_str(text)
            .ok()
            .and_then(|mut table| Self::take(&mut table).ok().flatten())
            .unwrap_or_default()
    }

    /// The table of the registered asset in the folder `asset_dir`, whose manifest was checked
    /// when it was scanned; the default without a folder. One file read.
    pub fn of_asset(asset_dir: &str) -> Self {
        if asset_dir.is_empty() {
            return Self::default();
        }
        std::fs::read_to_string(Path::new(asset_dir).join("asset.toml"))
            .map(|text| Self::of_text(&text))
            .unwrap_or_default()
    }

    /// Adds the table to the editor document's `params`.
    pub(crate) fn write_params(&self, params: &mut serde_json::Value) {
        params["interior"] = serde_json::json!(self.interior);
    }
}

/// Refuses a word that is none of [`INTERIORS`], in the author's terms.
pub(crate) fn check_interior(word: &str) -> Result<(), String> {
    if INTERIORS.contains(&word) {
        return Ok(());
    }
    Err(format!(
        "Behind the windows: '{word}' is not known. Choose home, shop, office, hall or none, or leave it out."
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::AssetManifest;

    fn building(windows: &str) -> String {
        format!(
            "{}\n{windows}\n",
            crate::assets::asset::fixtures::BUILDING_TOML
        )
    }

    #[test]
    fn every_word_is_read_and_absence_is_automatic() {
        assert_eq!(AssetWindows::of_text(&building("")).interior, None);
        assert_eq!(AssetWindows::of_text(&building("[windows]")).interior, None);
        for word in INTERIORS {
            let text = building(&format!("[windows]\ninterior = \"{word}\""));
            AssetManifest::from_str(&text).unwrap();
            assert_eq!(AssetWindows::of_text(&text).interior.as_deref(), Some(word));
        }
    }

    #[test]
    fn an_unknown_word_key_or_class_is_refused_with_its_reason() {
        for (windows, reason) in [
            ("[windows]\ninterior = \"castle\"", "'castle' is not known"),
            ("[windows]\ninteriors = \"shop\"", "interiors"),
            ("[windows]\ninterior = 3", "[windows]"),
        ] {
            let error = AssetManifest::from_str(&building(windows))
                .unwrap_err()
                .to_string();
            assert!(error.contains(reason), "{error}");
        }
        let prop = format!("{}\n[windows]\n", crate::assets::asset::fixtures::PROP_TOML);
        let error = AssetManifest::from_str(&prop).unwrap_err().to_string();
        assert!(error.contains("only a building"), "{error}");
    }
}
