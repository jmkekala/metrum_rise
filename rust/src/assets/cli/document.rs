// SPDX-License-Identifier: GPL-3.0-or-later

//! An asset folder opened as the editor opens it (`load_manifest`): the document's `params`
//! from the manifest (`manifest_document`), with the pack's name and author, its LOD source
//! paths and colour sources, and the parts' imported bounds read from their models; written back
//! through the editor's export (`measured_tomls`), so the file is the one Validate & export
//! would write.

use crate::assets::authoring::door_steps::{DoorSteps, measured_tomls};
use crate::assets::authoring::{colours, glb_bounds};
use crate::assets::{AssetManifest, PackManifest};
use crate::nodes::sim::asset_export::{ExportParams, manifest_document};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// One asset folder and its editor document.
pub(super) struct Asset {
    /// The asset folder (`<pack>/assets/<asset_id>`).
    pub(super) dir: PathBuf,
    /// The editor document: `params`, `sources`, `colour_sources`.
    pub(super) state: Value,
    /// Six floats per mesh part: its first LOD's imported bounds (zeros when unreadable).
    pub(super) part_bounds: Vec<f32>,
    /// Models whose bounds could not be read.
    pub(super) bounds_errors: Vec<String>,
    /// The manifest file as read.
    pub(super) text: String,
}

impl Asset {
    /// Opens the asset folder `dir` (holding `asset.toml`, two levels under its pack).
    pub(super) fn open(dir: &Path) -> Result<Self, String> {
        let file = dir.join("asset.toml");
        let text = std::fs::read_to_string(&file)
            .map_err(|e| format!("{}: {e}", file.display()))?;
        let manifest: AssetManifest = text
            .parse()
            .map_err(|e| format!("{}: {e}", file.display()))?;
        let pack_dir = dir
            .parent()
            .and_then(Path::parent)
            .ok_or_else(|| format!("{}: not inside a pack's assets folder", dir.display()))?;
        let pack = std::fs::read_to_string(pack_dir.join("pack.toml"))
            .ok()
            .and_then(|text| PackManifest::from_str(&text).ok());
        let pack_id = pack.as_ref().map_or_else(
            || pack_dir.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            |pack| pack.pack_id.clone(),
        );
        let mut params = manifest_document(&pack_id, &manifest);
        crate::assets::asset::AssetWindows::of_text(&text).write_params(&mut params);
        params["pack_name"] = json!(pack.as_ref().map_or(pack_id.as_str(), |p| &p.display_name));
        params["pack_author"] = json!(pack.as_ref().map_or("", |p| &p.author));
        let sources: Vec<Vec<String>> = manifest
            .mesh_parts
            .iter()
            .map(|part| {
                part.lods
                    .iter()
                    .map(|lod| dir.join(&lod.file).to_string_lossy().into_owned())
                    .collect()
            })
            .collect();
        let colour_sources = colours::exported_sources(&params, dir).unwrap_or(json!({}));
        let (part_bounds, bounds_errors) = glb_bounds::part_bounds(&params, dir);
        Ok(Self {
            dir: dir.to_owned(),
            state: json!({"params": params, "sources": sources, "colour_sources": colour_sources}),
            part_bounds,
            bounds_errors,
            text,
        })
    }

    /// The document's `params`.
    pub(super) fn params(&self) -> &Value {
        &self.state["params"]
    }

    /// The document's `params`, to edit.
    pub(super) fn params_mut(&mut self) -> &mut Value {
        &mut self.state["params"]
    }

    /// `pack_id:asset_id`.
    pub(super) fn qualified_id(&self) -> String {
        format!(
            "{}:{}",
            self.params()["pack_id"].as_str().unwrap_or_default(),
            self.params()["asset_id"].as_str().unwrap_or_default()
        )
    }

    /// Lot half extents `[x, z]` in metres.
    pub(super) fn lot_half(&self) -> [f64; 2] {
        ["lot_width_cells", "lot_depth_cells"]
            .map(|key| self.params()[key].as_f64().unwrap_or(1.0) * 5.0)
    }

    /// The lot check's params: the document with its lot's half extents, as the editor sends
    /// its projection of the same document.
    pub(super) fn lot_params(&self) -> Value {
        crate::simulation::parking::validation::document_lot(self.params())
    }

    /// The manifest text the editor's export writes for the document: its colour texture names
    /// made canonical (refused if that would rename a texture, which only publication copies),
    /// then `measured_tomls`.
    ///
    /// The steps before the main entrance are measured from the models as they stand
    /// (`door_steps`), as the editor's export does.
    pub(super) fn export_text(&self) -> Result<String, String> {
        Ok(self.export()?.0)
    }

    /// The export and what its measuring found before the main entrance.
    pub(super) fn export(&self) -> Result<(String, DoorSteps), String> {
        let mut state = self.state.clone();
        colours::canonical_names(&mut state)?;
        if state["params"]["appearance"] != self.state["params"]["appearance"] {
            return Err("Its colour textures would be renamed: publish it from the editor".into());
        }
        let mut params: ExportParams =
            serde_json::from_value(state["params"].clone()).map_err(|e| e.to_string())?;
        let models: Vec<PathBuf> = (params.mesh_parts.iter())
            .map(|part| part.lods.first().map(|lod| self.dir.join(&lod.file)).unwrap_or_default())
            .collect();
        measured_tomls(&mut params, &models).map(|((asset, _), found)| (asset, found))
    }

    /// Writes the export over `asset.toml` (through a temporary file in the same folder).
    pub(super) fn write(&self) -> Result<String, String> {
        let text = self.export_text()?;
        let file = self.dir.join("asset.toml");
        let temporary = self.dir.join(".asset.toml.metrum-asset");
        std::fs::write(&temporary, &text).map_err(|e| format!("{}: {e}", temporary.display()))?;
        std::fs::rename(&temporary, &file).map_err(|e| format!("{}: {e}", file.display()))?;
        Ok(text)
    }
}

/// Whether a colour scheme texture looks decodable without the engine: a PNG, JPEG or WebP
/// file signature (the editor decodes it with Godot's image loader).
pub(super) fn image_signature(path: &Path) -> bool {
    use std::io::Read;
    let mut head = [0u8; 12];
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    if file.read_exact(&mut head).is_err() {
        return false;
    }
    head.starts_with(b"\x89PNG\r\n\x1a\n")
        || head.starts_with(&[0xff, 0xd8, 0xff])
        || (head.starts_with(b"RIFF") && &head[8..12] == b"WEBP")
}
