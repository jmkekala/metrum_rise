// SPDX-License-Identifier: GPL-3.0-or-later

//! File-service bridge for asset authoring. Rust owns dependency planning, staging and drafts.
//! Godot supplies Variant serialization, user:// resolution and texture decoding validation.

use crate::assets::PackManifest;
use crate::assets::archive;
use crate::assets::authoring::{colours, files};
use crate::assets::bundled::{self, Action, Operation};
use crate::assets::pack::{PackSettings, bump_version, compare_versions};
use crate::assets::pack_downloads;
use crate::assets::vegetation_pack::{self, VegetationPack};
use crate::assets::authoring::door_steps::measured_tomls;
use crate::assets::asset_export::ExportParams;
use godot::builtin::vdict;
use godot::classes::{Image, Json, ProjectSettings};
use godot::prelude::*;
use serde_json::Value;
use std::path::{Path, PathBuf};

mod model_draft;

/// Stateless authoring file services; no widgets, meshes or live simulation state.
#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct AssetAuthoringFiles;

#[godot_api]
impl AssetAuthoringFiles {
    /// Validate source material mappings and decode all distinct scheme textures without writes.
    #[func]
    pub fn colour_document_error(document: GString) -> GString {
        let result = serde_json::from_str::<Value>(&document.to_string())
            .map_err(|error| error.to_string())
            .and_then(|state| colours::checked_dependencies(&state, &image_decodes).map(|_| ()));
        result.err().unwrap_or_default().as_str().into()
    }
    /// Resolve a user asset directory without permitting links or escaping the asset root.
    #[func]
    pub fn asset_location(mods: GString, pack: GString, asset: GString) -> VarDictionary {
        match files::asset_directory(&native_path(mods), &pack.to_string(), &asset.to_string()) {
            Ok(path) => vdict! { "path": path.to_string_lossy().as_ref() },
            Err(error) => vdict! { "error": error },
        }
    }

    /// Check trash eligibility without changing the filesystem; repeat immediately before trash.
    #[func]
    pub fn inspect_trash(
        mods: GString,
        pack: GString,
        asset: GString,
        protected: PackedStringArray,
    ) -> VarDictionary {
        let protected = protected
            .as_slice()
            .iter()
            .map(|p| native_path(p.clone()))
            .collect::<Vec<_>>();
        match files::trash_target(
            &native_path(mods),
            &pack.to_string(),
            &asset.to_string(),
            &protected,
        ) {
            Ok(path) => vdict! { "path": path.to_string_lossy().as_ref() },
            Err(error) => vdict! { "error": error },
        }
    }

    /// Prepare independent source files and an unpublished copy, preserving unknown metadata.
    #[func]
    pub fn copy_for_editing(
        mods: GString,
        manifest: VarDictionary,
        destination: VarDictionary,
        id: GString,
        name: GString,
        workspace: GString,
    ) -> VarDictionary {
        let result = (|| -> Result<VarDictionary, String> {
            let text = |data: &VarDictionary, key: &str| {
                data.get(key)
                    .and_then(|v| v.try_to::<GString>().ok())
                    .unwrap_or_default()
                    .to_string()
            };
            if name.to_string().trim().is_empty() {
                return Err("Enter a name for the copy".into());
            }
            let source = files::asset_directory(
                &native_path(mods.clone()),
                &text(&manifest, "pack_id"),
                &text(&manifest, "asset_id"),
            )?;
            let parts: VarArray = manifest
                .get("mesh_parts")
                .and_then(|v| v.try_to().ok())
                .unwrap_or_default();
            let mut relative_sources = Vec::new();
            let mut models = Vec::new();
            for part in parts.iter_shared() {
                let part: VarDictionary = part.try_to().map_err(|e| e.to_string())?;
                let lods: VarArray = part
                    .get("lods")
                    .and_then(|v| v.try_to().ok())
                    .unwrap_or_default();
                let mut paths = Vec::new();
                for lod in lods.iter_shared() {
                    let lod: VarDictionary = lod.try_to().map_err(|e| e.to_string())?;
                    let file = text(&lod, "file");
                    models.push((file.clone(), source.join(&file)));
                    paths.push(file);
                }
                relative_sources.push(paths);
            }
            let thumbnail = text(&manifest, "thumbnail");
            let extras = if thumbnail.is_empty() {
                vec![]
            } else {
                vec![(thumbnail.clone(), source.join(&thumbnail))]
            };
            files::plan(&models, &extras)?;
            let root = files::working_copy(
                &native_path(mods),
                &text(&manifest, "pack_id"),
                &text(&manifest, "asset_id"),
                &text(&destination, "pack_id"),
                &id.to_string(),
                &native_path(workspace),
            )?;
            let mut params = manifest.duplicate_deep();
            let mut supporting_sources = VarDictionary::new();
            for (relative, path) in files::attribution_files(&root)? {
                supporting_sources.set(relative, path.to_string_lossy().as_ref());
            }
            params.set("pack_id", text(&destination, "pack_id"));
            params.set("pack_name", text(&destination, "display_name"));
            params.set("pack_author", text(&destination, "author"));
            params.set("asset_id", id);
            params.set("display_name", name);
            let colour_params: Value =
                serde_json::from_str(&Json::stringify(&params.to_variant()).to_string())
                    .map_err(|error| error.to_string())?;
            let colour_sources = colours::exported_sources(&colour_params, &root)?;
            let colour_sources =
                Json::parse_string(&GString::from(colour_sources.to_string().as_str()));
            let sources = relative_sources
                .into_iter()
                .map(|paths| {
                    paths
                        .into_iter()
                        .map(|p| root.join(p).to_string_lossy().as_ref().to_variant())
                        .collect::<VarArray>()
                        .to_variant()
                })
                .collect::<VarArray>();
            Ok(
                vdict! { "params": params, "sources": sources, "colour_sources": colour_sources, "origin": VarDictionary::new(), "supporting_sources": supporting_sources, "thumbnail_source": if thumbnail.is_empty() { String::new() } else { root.join(thumbnail).to_string_lossy().into_owned() } },
            )
        })();
        match result {
            Ok(document) => vdict! { "document": document },
            Err(error) => vdict! { "error": error },
        }
    }

    /// Create a validated pack without overwriting an existing manifest.
    #[func]
    pub fn create_pack(mods: GString, id: GString, name: GString, author: GString) -> GString {
        files::create_pack(
            &native_path(mods),
            &id.to_string(),
            &name.to_string(),
            &author.to_string(),
        )
        .err()
        .unwrap_or_default()
        .as_str()
        .into()
    }

    /// Current editable `pack.toml` metadata of an installed pack.
    #[func]
    pub fn pack_settings(mods: GString, pack: GString) -> VarDictionary {
        let result = files::pack_directory(&native_path(mods), &pack.to_string())
            .and_then(|root| {
                std::fs::read_to_string(root.join("pack.toml")).map_err(|e| e.to_string())
            })
            .and_then(|text| PackManifest::from_str(&text).map_err(|e| e.to_string()));
        match result {
            Ok(manifest) => pack_dictionary(&manifest),
            Err(error) => vdict! { "error": error },
        }
    }

    /// Validate and atomically rewrite pack metadata; `pack_id` cannot change.
    #[func]
    pub fn update_pack(mods: GString, pack: GString, settings: VarDictionary) -> GString {
        let text = |key: &str| {
            settings
                .get(key)
                .and_then(|v| v.try_to::<GString>().ok())
                .unwrap_or_default()
                .to_string()
        };
        let values = [
            "display_name",
            "version",
            "author",
            "license",
            "description",
        ]
        .map(text);
        let [display_name, version, author, license, description] = &values;
        let settings = PackSettings {
            display_name,
            version,
            author,
            license,
            description,
        };
        files::update_pack(&native_path(mods), &pack.to_string(), &settings)
            .err()
            .unwrap_or_default()
            .as_str()
            .into()
    }

    /// Next semantic version for `patch`, `minor` or `major`; empty when it has none.
    #[func]
    pub fn bumped_version(version: GString, part: GString) -> GString {
        bump_version(&version.to_string(), &part.to_string())
            .unwrap_or_default()
            .as_str()
            .into()
    }

    /// Validate a pack and summarise its share archive without writing. Takes native paths
    /// and touches no engine singleton, so it may run on a worker thread.
    #[func]
    pub fn inspect_pack(mods: GString, pack: GString) -> VarDictionary {
        let result = files::pack_directory(Path::new(&mods.to_string()), &pack.to_string())
            .and_then(|root| archive::inventory(&root));
        match result {
            Ok(contents) => {
                let mut summary = pack_dictionary(&contents.pack);
                summary.set("assets", contents.assets as i64);
                // checksums.sha256 is generated into the archive as one more file.
                summary.set("files", contents.files.len() as i64 + 1);
                summary.set("bytes", contents.bytes as i64);
                let excluded: PackedStringArray =
                    contents.excluded.iter().map(GString::from).collect();
                summary.set("excluded", excluded);
                summary
            }
            Err(error) => vdict! { "error": error },
        }
    }

    /// Write `<pack_id>-<version>.metrum.zip` and its `.sha256` sidecar into `destination`,
    /// after an optional `patch`/`minor`/`major` bump (empty for none). Native paths only;
    /// safe on a worker thread.
    #[func]
    pub fn export_pack(
        mods: GString,
        pack: GString,
        destination: GString,
        bump: GString,
    ) -> VarDictionary {
        let bump = bump.to_string();
        match archive::export(
            Path::new(&mods.to_string()),
            &pack.to_string(),
            Path::new(&destination.to_string()),
            Some(bump.as_str()).filter(|part| !part.is_empty()),
        ) {
            Ok(exported) => vdict! {
                "path": exported.path.to_string_lossy().as_ref(),
                "sha256": exported.sha256,
                "version": exported.version,
            },
            Err(error) => vdict! { "error": error },
        }
    }

    /// SHA-256 of a file as lowercase hex. Native path; safe on a worker thread.
    #[func]
    pub fn file_sha256(path: GString) -> VarDictionary {
        match archive::sha256(Path::new(&path.to_string())) {
            Ok(sha256) => vdict! { "sha256": sha256 },
            Err(error) => vdict! { "error": error },
        }
    }

    /// Normalised expected SHA-256 from 64 hex digits or a `sha256sum` line; empty if invalid.
    #[func]
    pub fn expected_sha256(text: GString) -> GString {
        archive::expected_sha256(&text.to_string())
            .unwrap_or_default()
            .as_str()
            .into()
    }

    /// Verify a share archive against `expected` and stage it inside `mods` (`TOOLS-10`).
    /// `installed` is `absent`, `identical` (nothing staged) or `different`, with `change`
    /// relating the versions; a staged pack must be passed to `commit_import` or
    /// `discard_import`. Native paths; worker-safe.
    #[func]
    pub fn stage_import(
        mods: GString,
        archive: GString,
        expected: GString,
        bundled: PackedStringArray,
    ) -> VarDictionary {
        let bundled: Vec<String> = bundled.as_slice().iter().map(GString::to_string).collect();
        let result = archive::stage(
            Path::new(&archive.to_string()),
            &expected.to_string(),
            Path::new(&mods.to_string()),
            &bundled,
        );
        let staged = match result {
            Ok(staged) => staged,
            Err(error) => return vdict! { "error": error },
        };
        let mut summary = pack_dictionary(&staged.pack);
        summary.set("assets", staged.assets as i64);
        summary.set("files", staged.files as i64);
        summary.set("bytes", staged.bytes as i64);
        let staging = staged.staging.unwrap_or_default();
        summary.set("staging", staging.to_string_lossy().as_ref());
        let (installed, version) = match staged.installed {
            archive::Installed::Absent => ("absent", None),
            archive::Installed::Identical => ("identical", None),
            archive::Installed::Different { version } => ("different", version),
        };
        // `update`, `same` or `downgrade` against the installed version; empty if unreadable.
        let change = version
            .as_deref()
            .and_then(|current| compare_versions(&staged.pack.version, current))
            .map_or("", |order| match order {
                std::cmp::Ordering::Greater => "update",
                std::cmp::Ordering::Equal => "same",
                std::cmp::Ordering::Less => "downgrade",
            });
        summary.set("installed", installed);
        summary.set("installed_version", version.unwrap_or_default());
        summary.set("change", change);
        summary
    }

    /// Rename a staged import into place; any installed copy must already be in Trash.
    #[func]
    pub fn commit_import(mods: GString, staging: GString) -> VarDictionary {
        match archive::commit(
            Path::new(&mods.to_string()),
            Path::new(&staging.to_string()),
        ) {
            Ok(pack_id) => vdict! { "pack_id": pack_id },
            Err(error) => vdict! { "error": error },
        }
    }

    /// What the game offers to download for the packs in `mods` (`TOOLS-85`), by the list
    /// compiled in and the versions the player declined (pack id to version). Returns `offers`,
    /// dictionaries with `id`, `version`, `url`, `sha256`, `bytes`, `title` and `installed` (the
    /// older version it would replace, empty for a pack that is not installed), or `error` for a
    /// malformed list. Reads one `pack.toml` a listed pack.
    #[func]
    pub fn pack_offers(mods: GString, declined: VarDictionary) -> VarDictionary {
        pack_offers_dictionary(pack_downloads::LIST, mods, &declined)
    }

    /// As `pack_offers`, of `list` instead of the game's. For the download test's fake packs
    /// only; the game never calls it.
    #[func]
    pub fn pack_offers_for_test(
        list: GString,
        mods: GString,
        declined: VarDictionary,
    ) -> VarDictionary {
        pack_offers_dictionary(&list.to_string(), mods, &declined)
    }

    /// Folder of an installed pack that may be moved to Trash; bundled ids are refused.
    #[func]
    pub fn inspect_pack_removal(
        mods: GString,
        pack: GString,
        bundled: PackedStringArray,
    ) -> VarDictionary {
        let bundled: Vec<String> = bundled.as_slice().iter().map(GString::to_string).collect();
        match files::removal_target(&native_path(mods), &pack.to_string(), &bundled) {
            Ok(path) => vdict! { "path": path.to_string_lossy().as_ref() },
            Err(error) => vdict! { "error": error },
        }
    }

    /// Compare an installed pack with the `checksums.sha256` its import kept (`TOOLS-11`).
    /// Native paths; safe on a worker thread.
    #[func]
    pub fn verify_installed_pack(mods: GString, pack: GString) -> VarDictionary {
        let list = |paths: Vec<String>| {
            paths
                .iter()
                .map(GString::from)
                .collect::<PackedStringArray>()
        };
        match archive::verify(Path::new(&mods.to_string()), &pack.to_string()) {
            Ok(report) => vdict! {
                "files": report.files as i64,
                "changed": list(report.changed),
                "missing": list(report.missing),
                "extra": list(report.extra),
                "invalid": report.invalid.unwrap_or_default(),
            },
            Err(error) => vdict! { "error": error },
        }
    }

    /// Remove import staging folders an earlier process left behind (e.g. after a crash).
    #[func]
    pub fn sweep_imports(mods: GString) {
        archive::sweep(&native_path(mods));
    }

    /// The start-up plan for the game's bundled packs and worlds (`TOOLS-17`) in the profile at
    /// `profile` (a `user://` path), against the manifest compiled into the library. Returns
    /// `actions` (dictionaries with `path`, `operation`, `revision`, `staging` and `pack`, in
    /// execution order) and `problems` (lines to log), or `error` for a malformed manifest.
    /// Writes nothing; a start with nothing to do hashes nothing. Main thread at start-up.
    #[func]
    pub fn bundled_plan(profile: GString) -> VarDictionary {
        bundled_plan_dictionary(bundled::MANIFEST, profile)
    }

    /// As `bundled_plan`, against `manifest` text instead of the game's. For the bootstrap
    /// test's fake bundle only; the game never calls it.
    #[func]
    pub fn bundled_plan_for_test(manifest: GString, profile: GString) -> VarDictionary {
        bundled_plan_dictionary(&manifest.to_string(), profile)
    }

    /// Every vegetation pack under the mods folder `mods` (`VEG-54`), in name order: `path`,
    /// then either the pack's fields (`pack.toml`'s and `quality`) or `error` with the reason it
    /// cannot be read. Reads the manifests and stats the metadata files only.
    #[func]
    pub fn vegetation_packs(mods: GString) -> Array<VarDictionary> {
        vegetation_pack::vegetation_packs(&native_path(mods))
            .into_iter()
            .map(|(dir, pack)| vegetation_dictionary(&dir, pack.map(Some)))
            .collect()
    }

    /// The vegetation pack in the folder `dir`, as one entry of `vegetation_packs`; `error`
    /// also when the folder holds no `vegetation.toml`. For a pack named outside the mods
    /// folder (`METRUM_VEGETATION_PACK`).
    #[func]
    pub fn vegetation_pack_at(dir: GString) -> VarDictionary {
        let dir = native_path(dir);
        let pack = vegetation_pack::read_vegetation_pack(&dir)
            .and_then(|pack| pack.ok_or_else(|| "no vegetation.toml".to_owned()).map(Some));
        vegetation_dictionary(&dir, pack)
    }

    /// The bundled packs in the profile at `profile` whose installed copy the receipt holds as
    /// the player's (`TOOLS-17`), which Options > Mods offers to restore. Reads the receipt and
    /// stats each bundled pack; hashes nothing.
    #[func]
    pub fn bundled_restorable(profile: GString) -> PackedStringArray {
        bundled::restorable(bundled::MANIFEST, &native_path(profile))
            .iter()
            .map(GString::from)
            .collect()
    }

    /// The step that restores the game's version of the bundled pack `pack` over the player's
    /// copy in the profile at `profile`: one action dictionary as `bundled_plan` gives
    /// (`trash_and_replace`), to carry out as the start-up does and then pass to
    /// `bundled_record`; or `error` when the pack is not the player's bundled copy.
    #[func]
    pub fn bundled_restore(profile: GString, pack: GString) -> VarDictionary {
        match bundled::restore(bundled::MANIFEST, &native_path(profile), &pack.to_string()) {
            Ok(action) => action_dictionary(&action),
            Err(error) => vdict! { "error": error },
        }
    }

    /// The profile side of one planned step, after the caller staged the bundled copy (and, for
    /// `trash_and_replace`, moved the installed entry to the Trash): renames and removals
    /// inside `profile`. Returns an error message, empty on success.
    #[func]
    pub fn bundled_commit(profile: GString, action: VarDictionary) -> GString {
        bundled_action(&action)
            .and_then(|action| bundled::commit(&native_path(profile), &action))
            .err()
            .unwrap_or_default()
            .as_str()
            .into()
    }

    /// Record the steps of this start that succeeded in the profile's receipt, in one atomic
    /// write; writes a receipt that is missing even when `done` is empty. Returns an error
    /// message, empty on success.
    #[func]
    pub fn bundled_record(profile: GString, done: Array<VarDictionary>) -> GString {
        done.iter_shared()
            .map(|action| bundled_action(&action))
            .collect::<Result<Vec<_>, _>>()
            .and_then(|done| bundled::record(&native_path(profile), &done))
            .err()
            .unwrap_or_default()
            .as_str()
            .into()
    }

    /// Remove a staged import without installing it.
    #[func]
    pub fn discard_import(mods: GString, staging: GString) -> GString {
        archive::discard(
            Path::new(&mods.to_string()),
            Path::new(&staging.to_string()),
        )
        .err()
        .unwrap_or_default()
        .as_str()
        .into()
    }

    /// Validate and publish a document's complete model/dependency set transactionally.
    #[func]
    pub fn publish_document(document: GString, output: GString) -> GString {
        serde_json::from_str(&document.to_string())
            .map_err(|e| e.to_string())
            .and_then(|state| publish_state(state, &native_path(output), &image_decodes))
            .err()
            .unwrap_or_default()
            .as_str()
            .into()
    }

    /// The note an export of `document` leaves on the steps before its main entrance
    /// (`RENDER-149`): why they were not measured or cannot be walked, empty when there is nothing
    /// to say. Measures as the export does.
    #[func]
    pub fn door_steps_note(document: GString) -> GString {
        serde_json::from_str(&document.to_string())
            .ok()
            .and_then(|state| steps_note(&state))
            .unwrap_or_default()
            .as_str()
            .into()
    }

    /// Draft a building from a `metrum_models` facts sidecar (`TOOLS-33`): derive the editor
    /// document, publish it through `publish_document`'s path unless the asset exists (then
    /// report stale geometry instead), write the ledger and run the acceptance check. Native
    /// paths only. Returns `{exit, report}`, `report` being JSON (docs/asset_editor.md
    /// "Draft command").
    #[func]
    pub fn draft_from_model(request: GString) -> VarDictionary {
        let engine = model_draft::Engine {
            thumbnail: &write_thumbnail,
            bounds: &|manifest, directory| {
                crate::nodes::sim::bridge::assets::import_asset_bounds(manifest, directory)
            },
            decodes: &image_decodes,
        };
        let (exit, report) = model_draft::run(&request.to_string(), &engine);
        vdict! { "exit": exit, "report": report.to_string() }
    }

    /// The `vehicle` doors of an asset's model draft ledger (`<pack>/model_sources/<asset_id>.json`,
    /// `TOOLS-40`), for the editor's "Loading bay at vehicle door": `{part, doors}` as JSON, or
    /// `{}` when the asset has no ledger entry, `{error}` when it cannot be read. Read-only.
    #[func]
    pub fn model_vehicle_doors(pack_directory: GString, asset_id: GString) -> GString {
        let result = crate::assets::authoring::door_bay::vehicle_doors(
            &native_path(pack_directory),
            &asset_id.to_string(),
        );
        match result {
            Ok(Some(doors)) => doors,
            Ok(None) => serde_json::json!({}),
            Err(error) => serde_json::json!({"error": error}),
        }
        .to_string()
        .as_str()
        .into()
    }

    /// Read only the JSON chunk of a GLB/glTF for authoring inspection.
    #[func]
    pub fn read_gltf_json(path: GString) -> GString {
        files::read_gltf(&native_path(path))
            .unwrap_or_default()
            .to_string()
            .as_str()
            .into()
    }

    /// Save incomplete metadata losslessly; native object encoding remains disabled.
    #[func]
    pub fn save_draft(path: GString, document: VarDictionary) -> GString {
        let native = Json::from_native_ex(&document.to_variant())
            .full_objects(false)
            .done();
        let envelope = vdict! { "format": "metrum-asset-draft", "version": 1, "document": native };
        let payload = Json::stringify(&envelope.to_variant()).to_string();
        files::save_draft(&native_path(path), &payload)
            .err()
            .unwrap_or_default()
            .as_str()
            .into()
    }

    /// Load a versioned, structurally safe draft without repairing its authored values.
    #[func]
    pub fn load_draft(path: GString) -> VarDictionary {
        match load_document(&native_path(path)) {
            Ok(document) => vdict! { "document": document },
            Err(error) => vdict! { "error": error },
        }
    }

    /// Delete only an explicitly selected asset directory after a successful move publication.
    #[func]
    pub fn remove_asset(mods: GString, pack: GString, asset: GString) -> GString {
        let pack = pack.to_string();
        let asset = asset.to_string();
        if !crate::assets::is_valid_pack_id(&pack) || !crate::assets::is_valid_asset_id(&asset) {
            return "Invalid source asset identity".into();
        }
        let pack_dir = native_path(mods).join(pack);
        let assets = pack_dir.join("assets");
        let target = assets.join(asset);
        if pack_dir.is_symlink() || assets.is_symlink() || target.is_symlink() {
            return "Cannot remove an asset through a symbolic link".into();
        }
        std::fs::remove_dir_all(target)
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default()
            .as_str()
            .into()
    }
}

/// Whether Godot decodes the image file at `path`: the colour schemes' texture check.
pub(crate) fn image_decodes(path: &Path) -> bool {
    Image::load_from_file(&GString::from(path.to_string_lossy().as_ref()))
        .is_some_and(|image| !image.is_empty())
}

// R8: the models preview, cropped about its centre to 4:3 and resized once with Lanczos to
// the editor's capture size, saved as lossy WebP at the editor's quality.
fn write_thumbnail(preview: &Path, output: &Path) -> Result<(), String> {
    use crate::assets::authoring::model_draft::rules;
    let image = Image::load_from_file(&GString::from(preview.to_string_lossy().as_ref()))
        .filter(|image| !image.is_empty())
        .ok_or_else(|| format!("Unreadable preview: {}", preview.display()))?;
    let [x, y, width, height] = rules::thumbnail_crop([image.get_width(), image.get_height()]);
    let mut region = image
        .get_region(Rect2i::from_components(x, y, width, height))
        .ok_or("Preview crop failed")?;
    let [width, height] = rules::THUMBNAIL_SIZE;
    region
        .resize_ex(width, height)
        .interpolation(godot::classes::image::Interpolation::LANCZOS)
        .done();
    if let Some(folder) = output.parent() {
        std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    }
    let error = region
        .save_webp_ex(&GString::from(output.to_string_lossy().as_ref()))
        .lossy(true)
        .quality(rules::THUMBNAIL_QUALITY)
        .done();
    if error != godot::global::Error::OK {
        return Err(format!(
            "Thumbnail not written ({error:?}): {}",
            output.display()
        ));
    }
    Ok(())
}

// The editor's publication: validate the document, plan its complete dependency set and
// stage-swap `assets/<asset_id>/` in `output`. `decodes` checks colour scheme textures.
pub(crate) fn publish_state(
    mut state: Value,
    output: &Path,
    decodes: &dyn Fn(&Path) -> bool,
) -> Result<(), String> {
    colours::canonical_names(&mut state)?;
    let mut params: ExportParams =
        serde_json::from_value(state["params"].clone()).map_err(|e| e.to_string())?;
    let sources: Vec<Vec<String>> =
        serde_json::from_value(state["sources"].clone()).map_err(|e| e.to_string())?;
    let ((asset, pack), _) = measured_tomls(&mut params, &nearest_tiers(&sources))?;
    if sources.len() != params.mesh_parts.len() {
        return Err("Mesh source count does not match the document".into());
    }
    let mut models = Vec::new();
    for (part, paths) in params.mesh_parts.iter().zip(sources) {
        if part.lods.len() != paths.len() {
            return Err(format!(
                "Source count does not match LODs for {}",
                part.name
            ));
        }
        for (lod, path) in part.lods.iter().zip(paths) {
            models.push((lod.file.clone(), PathBuf::from(path)));
        }
    }
    let mut extras: Vec<_> = params
        .thumbnail
        .iter()
        .map(|file| {
            (
                file.clone(),
                PathBuf::from(state["thumbnail_source"].as_str().unwrap_or("")),
            )
        })
        .collect();
    if let Some(sources) = state.get("supporting_sources") {
        let sources: std::collections::BTreeMap<String, String> =
            serde_json::from_value(sources.clone()).map_err(|e| e.to_string())?;
        for (relative, path) in sources {
            if !relative.starts_with("attribution/") || !files::safe_relative(&relative) {
                return Err("Supporting credits must stay within attribution/".into());
            }
            extras.push((relative, PathBuf::from(path)));
        }
    }
    extras.extend(colours::checked_dependencies(&state, decodes)?);
    let plan = files::plan(&models, &extras)?;
    files::publish(output, &params.asset_id, &plan, &asset, &pack)
}

// The nearest tier's file of each mesh part, what the steps before a door are measured from.
fn nearest_tiers(sources: &[Vec<String>]) -> Vec<PathBuf> {
    sources.iter().map(|tiers| tiers.first().map(PathBuf::from).unwrap_or_default()).collect()
}

// What an export of `state` says of the steps before its main entrance: why they have no value.
fn steps_note(state: &Value) -> Option<String> {
    let mut params: ExportParams = serde_json::from_value(state["params"].clone()).ok()?;
    let sources: Vec<Vec<String>> = serde_json::from_value(state["sources"].clone()).ok()?;
    let (_, found) = measured_tomls(&mut params, &nearest_tiers(&sources)).ok()?;
    found.note.map(|note| format!("Note: the steps before the main entrance have no height, so people are drawn in them: {note}."))
}

fn pack_dictionary(manifest: &PackManifest) -> VarDictionary {
    vdict! {
        "pack_id": manifest.pack_id.as_str(),
        "display_name": manifest.display_name.as_str(),
        "version": manifest.version.as_str(),
        "author": manifest.author.as_str(),
        "license": manifest.license.as_str(),
        "description": manifest.description.as_deref().unwrap_or_default(),
    }
}

fn vegetation_dictionary(dir: &Path, pack: Result<Option<VegetationPack>, String>) -> VarDictionary {
    let mut entry = match pack {
        Ok(Some(pack)) => {
            let mut entry = pack_dictionary(&pack.pack);
            entry.set("quality", pack.manifest.quality.as_str());
            entry
        }
        Ok(None) => vdict! { "error": "no vegetation.toml" },
        Err(error) => vdict! { "error": error },
    };
    entry.set("path", dir.to_string_lossy().as_ref());
    entry
}

fn pack_offers_dictionary(list: &str, mods: GString, declined: &VarDictionary) -> VarDictionary {
    let list = match pack_downloads::parse(list) {
        Ok(list) => list,
        Err(error) => return vdict! { "error": error },
    };
    let declined = declined
        .iter_shared()
        .map(|(id, version)| (id.to_string(), version.to_string()))
        .collect();
    let offers: Array<VarDictionary> =
        pack_downloads::offers(&list, &native_path(mods), &declined)
            .into_iter()
            .map(|offer| {
                vdict! {
                    "id": offer.pack.id,
                    "version": offer.pack.version,
                    "url": offer.pack.url,
                    "sha256": offer.pack.sha256,
                    "bytes": offer.pack.bytes as i64,
                    "title": offer.pack.title,
                    "installed": offer.installed.unwrap_or_default(),
                }
            })
            .collect();
    vdict! { "offers": offers }
}

fn bundled_plan_dictionary(manifest: &str, profile: GString) -> VarDictionary {
    let plan = match bundled::plan(manifest, &native_path(profile)) {
        Ok(plan) => plan,
        Err(error) => return vdict! { "error": error },
    };
    let mut actions = Array::<VarDictionary>::new();
    for action in &plan.actions {
        actions.push(&action_dictionary(action));
    }
    let problems = plan
        .problems
        .iter()
        .map(GString::from)
        .collect::<PackedStringArray>();
    vdict! { "actions": actions, "problems": problems }
}

// One planned step as GDScript carries it out and hands it back.
fn action_dictionary(action: &Action) -> VarDictionary {
    vdict! {
        "path": action.path.as_str(),
        "operation": action.operation.name(),
        "revision": action.revision.as_str(),
        "staging": action.staging(),
        "pack": action.is_pack(),
    }
}

// A planned step handed back by the bootstrap.
fn bundled_action(action: &VarDictionary) -> Result<Action, String> {
    let text = |key: &str| {
        action
            .get(key)
            .and_then(|v| v.try_to::<GString>().ok())
            .unwrap_or_default()
            .to_string()
    };
    let name = text("operation");
    Ok(Action {
        path: text("path"),
        operation: Operation::from_name(&name).ok_or(format!("unknown step '{name}'"))?,
        revision: text("revision"),
    })
}

fn native_path(path: GString) -> PathBuf {
    PathBuf::from(
        ProjectSettings::singleton()
            .globalize_path(&path)
            .to_string(),
    )
}

fn load_document(path: &Path) -> Result<VarDictionary, String> {
    let payload = files::load_draft(path)?;
    let mut parser = Json::new_gd();
    if parser.parse(&GString::from(payload.as_str())) != godot::global::Error::OK {
        return Err(format!(
            "Invalid draft JSON: {}",
            parser.get_error_message()
        ));
    }
    let envelope = parser
        .get_data()
        .try_to::<VarDictionary>()
        .map_err(|_| "Draft must be an object")?;
    if envelope.get("format") != Some("metrum-asset-draft".to_variant())
        || envelope.get("version").and_then(|v| v.try_to::<f64>().ok()) != Some(1.0)
    {
        return Err("Unsupported draft format or version; no document was changed".into());
    }
    let encoded = envelope
        .get("document")
        .ok_or("Draft is missing its document")?;
    let document = Json::to_native_ex(&encoded)
        .allow_objects(false)
        .done()
        .try_to::<VarDictionary>()
        .map_err(|_| "Draft is missing its asset document")?;
    let state: Value = serde_json::from_str(&Json::stringify(&document.to_variant()).to_string())
        .map_err(|e| e.to_string())?;
    if !state["params"].is_object() {
        return Err("Draft is missing asset metadata".into());
    }
    if let Some(sources) = state.get("sources") {
        serde_json::from_value::<Vec<Vec<String>>>(sources.clone())
            .map_err(|_| "Draft sources must contain arrays of file paths")?;
    }
    for key in ["mesh_parts", "anchors", "site_surfaces"] {
        if let Some(entries) = state["params"].get(key)
            && !entries
                .as_array()
                .is_some_and(|values| values.iter().all(Value::is_object))
        {
            return Err(format!("Draft {key} must be an array of objects"));
        }
    }
    if let Some(parts) = state["params"]["mesh_parts"].as_array() {
        for part in parts {
            for (key, what) in [("lods", "LODs"), ("passages", "passages"), ("chimneys", "chimneys")] {
                if let Some(entries) = part.get(key)
                    && !entries
                        .as_array()
                        .is_some_and(|values| values.iter().all(Value::is_object))
                {
                    return Err(format!("Draft mesh {what} must be an array of objects"));
                }
            }
        }
    }
    Ok(document)
}
