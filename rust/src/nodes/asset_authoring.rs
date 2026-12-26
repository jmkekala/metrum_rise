// SPDX-License-Identifier: GPL-3.0-or-later

//! Thin cached-catalog bridge for task-oriented building authoring; no live city state.

use crate::assets::authoring;
use crate::simulation::economy::definitions::{
    RuntimeEconomyCatalog, load_runtime_economy_catalog,
};
use godot::builtin::vdict;
use godot::prelude::*;
use serde_json::{Value, json};
use std::sync::Arc;

/// Editor capability queries over a catalog loaded explicitly, not on every field edit.
#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct AssetAuthoringPolicy {
    catalog: Option<Arc<RuntimeEconomyCatalog>>,
    site_vertices: Vec<[f32; 2]>,
    inspection: Option<(String, GString)>,
}

#[godot_api]
impl AssetAuthoringPolicy {
    /// The placed lot proofs over the asset alone, on an assumed straight street (`PARK-18`):
    /// car rejections and, with a loading bay or a passage, dock routes, loading bay rejections
    /// and passages (`PARK-19`). `part_bounds` is six floats per mesh part in part order, its
    /// imported mesh-root AABB minimum then maximum (a box of no plan area for none); the
    /// walls each class meets are cut from them as the site derivation cuts them.
    #[func]
    pub fn parking_diagnostics_json(&self, params: GString, part_bounds: PackedFloat32Array) -> GString {
        let data = serde_json::from_str::<Value>(&params.to_string()).unwrap_or(Value::Null);
        crate::simulation::parking::validation::editor_lot_payload(&data, part_bounds.as_slice())
            .to_string().as_str().into()
    }

    /// The walk plan of the lot check's `params` (`PARK-40`): each main entrance's paved way to
    /// the street and each parking place's ways, as `walk_plan::document_payload` lists them for
    /// `metrum-asset check`; `part_bounds` as for [`Self::parking_diagnostics_json`]. The asset
    /// editor's Foot ways overlay draws it.
    #[func]
    pub fn foot_ways_json(&self, params: GString, part_bounds: PackedFloat32Array) -> GString {
        let data = serde_json::from_str::<Value>(&params.to_string()).unwrap_or(Value::Null);
        crate::simulation::buildings::walk_plan::document_payload(&data, part_bounds.as_slice())
            .to_string().as_str().into()
    }

    /// Resolve source-file paths when opening an exported asset or rebasing after publication.
    #[func]
    pub fn colour_sources_json(params: GString, directory: GString) -> GString {
        let result = serde_json::from_str::<Value>(&params.to_string())
            .map_err(|e| e.to_string())
            .and_then(|params| {
                authoring::colours::exported_sources(
                    &params,
                    std::path::Path::new(&directory.to_string()),
                )
            });
        match result {
            Ok(sources) => json!({"sources":sources}),
            Err(error) => json!({"error":error}),
        }
        .to_string()
        .as_str()
        .into()
    }

    /// Resolve an authored scheme into explicit preview bindings without changing geometry.
    #[func]
    pub fn colour_preview_json(document: GString, selected: GString) -> GString {
        let result = serde_json::from_str::<Value>(&document.to_string())
            .map_err(|e| e.to_string())
            .and_then(|state| authoring::colours::preview_plan(&state, &selected.to_string()));
        match result {
            Ok(plan) => json!({"plan":plan}),
            Err(error) => json!({"error":error}),
        }
        .to_string()
        .as_str()
        .into()
    }

    /// Inspect named source materials without loading or modifying preview geometry.
    #[func]
    pub fn colour_materials_json(path: GString) -> GString {
        let result = authoring::colours::materials(std::path::Path::new(&path.to_string()));
        let value = match result {
            Ok(materials) => json!({"materials": materials}),
            Err(error) => json!({"error": error}),
        };
        value.to_string().as_str().into()
    }

    /// List texture candidates for review only; this never edits the document.
    #[func]
    pub fn discover_colours_json(albedo: GString) -> GString {
        let result = authoring::colours::discover(std::path::Path::new(&albedo.to_string()));
        let value = match result {
            Ok(candidates) => json!({"candidates": candidates}),
            Err(error) => json!({"error": error}),
        };
        value.to_string().as_str().into()
    }

    /// List candidates for `albedo`'s base name inside another folder; review only.
    #[func]
    pub fn discover_colours_in_json(albedo: GString, folder: GString) -> GString {
        let albedo = std::path::PathBuf::from(albedo.to_string());
        let folder = folder.to_string();
        let value = match albedo.file_name() {
            // Publication keeps only the referenced albedo, so the alternatives still live
            // beside the original model rather than in the asset's own directory.
            Some(name) => {
                match authoring::colours::discover(&std::path::Path::new(&folder).join(name)) {
                    Ok(candidates) => json!({"candidates": candidates}),
                    Err(error) => json!({"error": error}),
                }
            }
            None => json!({"error": "Choose a source albedo texture first"}),
        };
        value.to_string().as_str().into()
    }

    /// Resolve an exact material name; missing and duplicate definitions are errors.
    #[func]
    pub fn colour_material_error(name: GString, inventory: GString) -> GString {
        let result =
            serde_json::from_str::<Vec<authoring::colours::MaterialSource>>(&inventory.to_string())
                .map_err(|error| error.to_string())
                .and_then(|materials| {
                    authoring::colours::resolve(&name.to_string(), &materials).map(|_| ())
                });
        result.err().unwrap_or_default().as_str().into()
    }

    /// Normalize interactive yaw using the shared deterministic cardinal snap rule.
    #[func]
    pub fn rotation_degrees(angle: f32) -> f32 {
        authoring::edits::rotation_degrees(angle)
    }
    /// Validate authored LOD metadata through the shared Rust manifest rules.
    #[func]
    pub fn lod_chain_error(lods: Array<VarDictionary>) -> GString {
        // Typed input retains NaN/infinity so invalid bounds cannot become JSON null/defaults.
        lods.iter_shared()
            .map(|entry| {
                let number = |value: Variant| {
                    value
                        .try_to::<f64>()
                        .map(|v| v as f32)
                        .map_err(|e| e.to_string())
                };
                Ok(crate::assets::LodEntry {
                    file: entry
                        .get("file")
                        .and_then(|v| v.try_to::<GString>().ok())
                        .unwrap_or_default()
                        .to_string(),
                    distance_min_m: number(entry.get("distance_min_m").unwrap_or_default())?,
                    distance_max_m: entry
                        .get("distance_max_m")
                        .filter(|v| !v.is_nil())
                        .map(number)
                        .transpose()?,
                })
            })
            .collect::<Result<Vec<_>, String>>()
            .and_then(|lods| authoring::lod_chain_error(&lods))
            .err()
            .unwrap_or_default()
            .as_str()
            .into()
    }

    /// Clamp a footprint's XZ translation into the lot; oversized axes remain centered.
    /// Constant work and no allocation, shared by mesh, anchor and yard manipulation.
    #[func]
    pub fn clamp_lot_translation(
        &self,
        bounds: Rect2,
        half_lot: Vector2,
        delta: Vector2,
    ) -> Vector2 {
        let end = bounds.end();
        let result = crate::assets::asset::geometry::clamp_translation(
            [bounds.position.x, bounds.position.y],
            [end.x, end.y],
            [half_lot.x, half_lot.y],
            [delta.x, delta.y],
        );
        Vector2::new(result[0], result[1])
    }

    /// A dragged Driveway kept on the lot edge of its street (`ZONE-15`): the front street's
    /// edge facing `outward`, `width_m` kept inside the edge. Returns `{position, forward}`: the
    /// clamped position and the inward heading of that edge. Constant work.
    #[func]
    pub fn place_driveway(
        &self,
        half_lot: Vector2,
        outward: Vector2,
        width_m: f32,
        position: Vector2,
    ) -> VarDictionary {
        use crate::assets::asset::geometry::clamp_driveway_to_street_edge;
        let street = [outward.x, outward.y];
        let [x, z] = clamp_driveway_to_street_edge(
            [half_lot.x, half_lot.y],
            street,
            width_m * 0.5,
            [position.x, position.y],
        );
        vdict! {
            "position": Vector2::new(x, z),
            "forward": Vector2::new(-street[0], -street[1]),
        }
    }

    /// Clamp an authored frontage coordinate, centering widths larger than the available edge.
    #[func]
    pub fn clamp_interval(&self, value: f32, min: f32, max: f32) -> f32 {
        crate::assets::asset::geometry::clamp_interval(value, min, max)
    }

    /// Check an editor-local polygon using the manifest validator's rules.
    /// O(V²) work and O(V) bridge conversion; scratch capacity is reused between edits.
    #[func]
    pub fn is_valid_site_polygon(&mut self, points: PackedVector2Array) -> bool {
        self.site_vertices.clear();
        self.site_vertices
            .extend(points.as_slice().iter().map(|p| [p.x, p.y]));
        crate::assets::asset::geometry::is_valid(&self.site_vertices)
    }

    /// Reload the runtime catalog; failures clear old data and return an actionable error.
    #[func]
    pub fn reload_catalog(&mut self) -> GString {
        self.inspection = None;
        match load_runtime_economy_catalog() {
            Ok(catalog) => {
                self.catalog = Some(catalog);
                GString::new()
            }
            Err(error) => {
                self.catalog = None;
                GString::from(error.as_str())
            }
        }
    }

    /// Return supported building presets and service subtypes as JSON.
    #[func]
    pub fn types_json(&self) -> GString {
        GString::from(authoring::types().to_string().as_str())
    }

    /// One read-only projection for applicability and diagnostics; reuse unchanged inspections.
    /// File availability remains an uncached boundary check and catalog reload invalidates this cache.
    #[func]
    pub fn inspect_json(&mut self, document: GString) -> GString {
        let source = document.to_string();
        if let Some((previous, result)) = &self.inspection
            && previous == &source
        {
            return result.clone();
        }
        let result = authoring::inspect(&source, self.catalog.as_deref());
        let result = GString::from(result.to_string().as_str());
        self.inspection = Some((source, result.clone()));
        result
    }

    /// Validate & export's entries for the editor document `document` (`params`, `sources`,
    /// `colour_sources`; `TOOLS-52`): `{issues, warnings}` in the editor's words and order, the
    /// inspection, colour textures, LOD files, parts' lot fit, rejected access points and
    /// passages ([`export_issues`]). `lot` is the lot check's params (`_parking_diagnostics`),
    /// `part_bounds` the parts' imported bounds, six floats each. The asset command-line tool's
    /// `check` lists the same entries.
    ///
    /// [`export_issues`]: authoring::export_issues::export_issues
    #[func]
    pub fn export_issues_json(
        &mut self,
        document: GString,
        lot: GString,
        part_bounds: PackedFloat32Array,
    ) -> GString {
        let state = serde_json::from_str::<Value>(&document.to_string()).unwrap_or(Value::Null);
        let lot = serde_json::from_str::<Value>(&lot.to_string()).unwrap_or(Value::Null);
        let inspection = serde_json::from_str::<Value>(
            &self.inspect_json(state["params"].to_string().as_str().into()).to_string(),
        )
        .ok()
        .and_then(|result| result.get("issues").cloned())
        .and_then(|issues| serde_json::from_value::<Vec<Value>>(issues).ok())
        .unwrap_or_default();
        let result = authoring::export_issues::export_issues(
            &state,
            inspection,
            &lot,
            part_bounds.as_slice(),
            &crate::nodes::asset_files::image_decodes,
        );
        json!({"issues": result.issues, "warnings": result.warnings})
            .to_string()
            .as_str()
            .into()
    }

    /// The yard hedge rows `document` would lay, as JSON `[{from, to, join_from, join_to}]` in
    /// asset-local metres. `part_bounds` is the loaded mesh parts' imported bounds, six floats
    /// per part in the document's part order: with the parts' footprints, the walls the rows
    /// keep off as a placed building's do (`BUILD-06` F3).
    #[func]
    pub fn yard_hedge_rows_json(
        &self,
        document: GString,
        part_bounds: PackedFloat32Array,
    ) -> GString {
        let Ok(data) = serde_json::from_str::<Value>(&document.to_string()) else {
            return GString::from("[]");
        };
        let (parts, _, _) = crate::simulation::parking::validation::document_mesh_parts(
            &data,
            part_bounds.as_slice(),
        );
        GString::from(
            authoring::yard_hedge_rows(&data, &parts)
                .to_string()
                .as_str(),
        )
    }

    /// Plan an isolated flat yard without changing the document or the editor sandbox.
    /// Returns the game's six-float placement records: x, y, z, yaw, scale, packed species/pin.
    #[func]
    pub fn yard_preview_plants(
        &self,
        document: GString,
        part_bounds: PackedFloat32Array,
        salt: i64,
    ) -> PackedFloat32Array {
        let Ok(data) = serde_json::from_str::<Value>(&document.to_string()) else {
            return PackedFloat32Array::new();
        };
        let (parts, _, _) = crate::simulation::parking::validation::document_mesh_parts(
            &data,
            part_bounds.as_slice(),
        );
        use crate::nodes::simulation_node::vegetation_api::yard_preview;
        let plants = yard_preview::plan(&data, &parts, salt as u64);
        PackedFloat32Array::from(yard_preview::records(&plants).as_slice())
    }

    /// The grave rows the beds of `document` hold, every one, or the full stacks of its pile bed
    /// (`ECON-82`), as the game lays them on level ground (`PARCEL-98`): a dictionary a row prop with `model` (the path of its nearest tier's
    /// model) and `rows` (16 floats a row, the lot layer's: a row-major 3 x 4 transform, then four
    /// custom floats). `assets` is the folder of the pack the row props are read from. Empty
    /// without beds or without rows. O(rows log rows + the row props' manifests), on a document
    /// change.
    #[func]
    pub fn grave_rows(document: GString, assets: GString) -> Array<VarDictionary> {
        use crate::nodes::sim::core::lot_fences::{FENCE_STRIDE, GRAVE_PIECE_BASE, grave_rows};
        let data = serde_json::from_str::<Value>(&document.to_string()).unwrap_or(Value::Null);
        let assets = assets.to_string();
        let assets = std::path::Path::new(&assets);
        let Some((plan, models)) = authoring::graves::document_graves(&data, assets)
            .map(|graves| (graves.plan, graves.models))
            .or_else(|| {
                authoring::graves::document_pile(&data, assets).map(|pile| (pile.plan, pile.models))
            })
        else {
            return Array::new();
        };
        let mut rows = Vec::with_capacity(plan.rows.len() * FENCE_STRIDE);
        let level = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];
        grave_rows(&plan, level, usize::MAX, |_| 0.0, &mut rows);
        let mut groups = Array::new();
        for (index, model) in models.iter().enumerate() {
            let code = GRAVE_PIECE_BASE + index as f32;
            let of_prop: Vec<f32> = (rows.as_chunks::<FENCE_STRIDE>().0.iter())
                .filter(|row| row[12] == code)
                .flatten()
                .copied()
                .collect();
            if let (Some(model), false) = (model, of_prop.is_empty()) {
                groups.push(&vdict! {
                    "model": GString::from(model.to_string_lossy().as_ref()),
                    "rows": PackedFloat32Array::from(of_prop.as_slice()),
                });
            }
        }
        groups
    }

    /// Preview a conversion with an exact change list. Applying it requires UI confirmation.
    #[func]
    pub fn conversion_json(&self, document: GString, target: GString, subtype: GString) -> GString {
        let result = serde_json::from_str::<Value>(&document.to_string())
            .map_err(|error| error.to_string())
            .and_then(|data| {
                authoring::conversion(&data, &target.to_string(), &subtype.to_string())
            })
            .unwrap_or_else(|error| json!({"error": error}));
        GString::from(result.to_string().as_str())
    }
}
