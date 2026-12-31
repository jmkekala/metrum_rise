// SPDX-License-Identifier: GPL-3.0-or-later

//! The facts sidecar (`<name>.model.json`) a `metrum_models` build writes beside its export,
//! and the role inputs of one wanted asset (docs/buildings.md "Facts sidecar", `TOOLS-33`).
//! Both readers are strict: unknown keys, another schema or version, and malformed values are
//! refusals. Reading is O(file size); hashing is O(listed file bytes), once per draft.

use crate::assets::asset::ChimneyKind;
use crate::assets::authoring::files::safe_relative;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

pub(crate) const SCHEMA: &str = "metrum-model-facts";
/// The building sidecar versions, in the schema's one sequence (2, 3 and 5 are vehicles'): 1; 4,
/// which adds `floor_y_m` and `storey` to every door; 7, which is 4 plus `balconies`; and 8, which
/// is 4 plus `chimneys` and, where marked, `balconies`.
pub(crate) const VERSIONS: [u64; 4] = [1, 4, 7, 8];
/// The first version whose doors state their floor and storey.
const DOOR_FLOOR_VERSION: u64 = 4;
/// The version that lists the balconies.
const BALCONY_VERSION: u64 = 7;
/// The version that lists the chimneys, and may list the balconies.
const CHIMNEY_VERSION: u64 = 8;
/// The most chimneys a model may list.
const CHIMNEYS_MAX: usize = 64;

/// A door's facing is a unit vector; the reader accepts this much rounding in the file.
const UNIT_TOLERANCE: f64 = 0.01;
/// `bounds.min.y` is the ground; the reader accepts this much rounding in the file.
const GROUND_TOLERANCE_M: f64 = 0.001;

/// What a building model's sidecar says, field by field as the models project writes it.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Facts {
    pub(crate) schema: String,
    pub(crate) version: u64,
    pub(crate) name: String,
    pub(crate) path: String,
    pub(crate) source: Source,
    pub(crate) license: String,
    pub(crate) bounds: Bounds,
    pub(crate) footprint: Vec<[f64; 2]>,
    /// Lowest first; empty for a model with no occupied storey (a residential draft refuses it).
    pub(crate) storeys: Vec<Storey>,
    pub(crate) dwellings: u32,
    /// Empty for a model without a door; at most one is `main`, an entrance (a zoned draft
    /// refuses a model without one).
    pub(crate) doors: Vec<Door>,
    pub(crate) lods: Vec<LodFile>,
    pub(crate) textures: Textures,
    pub(crate) variants: Vec<Variant>,
    pub(crate) default_variant: String,
    pub(crate) preview: FileRef,
    pub(crate) hero: bool,
    /// Every lane a vehicle drives into or through the model (`PARK-21`). Optional in schema
    /// version 1: absent (`None`), the model says nothing about lanes and a draft or report
    /// leaves the parts' passages as authored; present, empty included, it is the whole list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) passages: Option<Vec<SidecarPassage>>,
    /// Version 7, and 8 where marked: the balconies a person can stand on; `None` otherwise.
    /// Stored, not used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) balconies: Option<Vec<SidecarBalcony>>,
    /// Version 8: every opening that faces up and may smoke (`CIV-07`), empty for none; `None`
    /// in the versions before, which say nothing of chimneys.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) chimneys: Option<Vec<SidecarChimney>>,
    /// A piece of a line (`PARCEL-13` round P13v): a fence's bay, post or gate, which
    /// `metrum-asset line-draft` drafts as a prop (`model_draft/line.rs`). Absent on a building.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) line: Option<SidecarLine>,
    /// The cutout material's tile, carried into the prop's `[prop.line.cutout]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) cutout: Option<SidecarCutout>,
}

/// The facts' `line` block: the piece's role and its joints (round P13v).
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SidecarLine {
    /// `bay`, `post` or `gate`.
    pub(crate) role: String,
    pub(crate) pitch_m: f64,
    pub(crate) joints_x: Vec<f64>,
    pub(crate) joint_rule: String,
    pub(crate) post_diameter_m: f64,
    pub(crate) scale_x: [f64; 2],
    pub(crate) shear_max: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) gate: Option<SidecarGate>,
}

/// The facts' `gate` block of a gate piece. Every key is read so the reader stays strict.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SidecarGate {
    pub(crate) kind: String,
    pub(crate) opening_m: f64,
    pub(crate) edges_x: [f64; 2],
    /// `+x` (a right hand) or `-x` (a left hand).
    pub(crate) leaf_side: String,
    pub(crate) inner_side: String,
    pub(crate) state: String,
    pub(crate) leaf_m: f64,
    pub(crate) leaf_top_m: f64,
    pub(crate) park_x: [f64; 2],
}

/// The facts' `cutout` block. Every key is read so the reader stays strict.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SidecarCutout {
    pub(crate) file: String,
    pub(crate) alpha_cutoff: f64,
    pub(crate) coverage: f64,
    pub(crate) texels_per_m: [f64; 2],
    pub(crate) cell_px: [u32; 2],
    pub(crate) cell_m: [f64; 2],
}

/// A lane through the model, in the sidecar's frame: the fields of a mesh part's passage
/// (`[[mesh_parts.passages]]`), which the draft copies onto the drafted part unchanged, since a
/// part's local frame is the `.glb`'s.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SidecarPassage {
    /// Unique in the asset; the passage's `name`.
    pub(crate) id: String,
    /// Centre of the mouth on the outer wall plane at ground level, `[x, 0, z]`.
    pub(crate) position: [f64; 3],
    /// Unit direction into the model, `[x, 0, z]`: the opposite of the mouth's outward normal.
    pub(crate) forward: [f64; 3],
    pub(crate) width_m: f64,
    pub(crate) length_m: f64,
    pub(crate) clear_height_m: f64,
    pub(crate) through: bool,
}

/// One balcony a person can stand on, in the sidecar's frame.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SidecarBalcony {
    /// Unique in the model and stable across its rebuilds.
    pub(crate) name: String,
    /// Centre of the clear floor, `[x, z]`.
    pub(crate) centre: [f64; 2],
    pub(crate) floor_y_m: f64,
    /// The clear floor inside railing, wall and glazing: along the wall, and out from it.
    pub(crate) width_m: f64,
    pub(crate) depth_m: f64,
    /// Unit direction out of the building, `[x, z]`.
    pub(crate) facing: [f64; 2],
    /// As a door's: an index into `storeys`, or `None` (`null`) for no listed storey.
    #[serde(deserialize_with = "Option::deserialize")]
    pub(crate) storey: Option<usize>,
    /// The door's place from `centre`, positive to the right for a viewer outside; absent
    /// without a door.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) door_x_m: Option<f64>,
    pub(crate) glazed: bool,
}

/// One opening that faces up, in the sidecar's frame: the fields of a mesh part's chimney.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SidecarChimney {
    /// Unique in the model and stable across its rebuilds.
    pub(crate) name: String,
    pub(crate) kind: ChimneyKind,
    /// Centre of the opening on the plane of the rim's top.
    pub(crate) top: [f64; 3],
    /// Diameter of the largest circle that fits in the opening.
    pub(crate) width_m: f64,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Source {
    pub(crate) commit: String,
    pub(crate) dirty: bool,
    pub(crate) blender: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Bounds {
    pub(crate) min: [f64; 3],
    pub(crate) max: [f64; 3],
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Storey {
    pub(crate) floor_y_m: f64,
    pub(crate) area_m2: f64,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Door {
    pub(crate) id: String,
    pub(crate) kind: DoorKind,
    pub(crate) position: [f64; 3],
    pub(crate) facing: [f64; 3],
    pub(crate) width_m: f64,
    pub(crate) height_m: f64,
    /// Version 4: metres above grade of the walking surface at the threshold (0.02 on a floor
    /// slab, a raised door's landing or sill), 0 or more; `None` in version 1. Stored, not used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) floor_y_m: Option<f64>,
    /// Version 4: the index into `storeys` of the storey the door opens to, `Some(None)` for
    /// none (`null`); `None` in version 1, which has no such key. Stored, not used.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) storey: Option<Option<usize>>,
    pub(crate) main: bool,
}

// A key that is present, `null` included: `storey: null` is `Some(None)`, an absent key the
// field's default `None`.
fn present<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Option<usize>>, D::Error> {
    Option::<usize>::deserialize(deserializer).map(Some)
}

/// What a door leads to; the main door is an entrance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum DoorKind {
    /// A pedestrian door from the ground into the occupied space.
    Entrance,
    /// A staff or back pedestrian door at ground level.
    Service,
    /// A loading or goods door.
    Vehicle,
    /// A door not reachable from the ground (upper-floor doors included).
    Balcony,
    /// The door of a shed or an unheated store.
    Store,
}

impl DoorKind {
    /// Pedestrian doors at ground level, which the acceptance check sizes.
    pub(crate) fn pedestrian(self) -> bool {
        matches!(self, Self::Entrance | Self::Service)
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LodFile {
    pub(crate) file: String,
    pub(crate) triangles: u64,
    pub(crate) sha256: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FileRef {
    pub(crate) file: String,
    pub(crate) sha256: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Textures {
    pub(crate) orm: FileRef,
    pub(crate) normal: FileRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) emission: Option<FileRef>,
    /// A cutout material's ORM map (a fence's chain link, round P13v).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) cutout_orm: Option<FileRef>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Variant {
    pub(crate) id: String,
    pub(crate) albedo: String,
    pub(crate) sha256: String,
    /// The variant's cutout albedo (a fence's chain link, round P13v).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) cutout: Option<FileRef>,
}

/// The role inputs of one wanted asset: what the sidecar cannot say (`TOOLS-33` "Draft command").
/// `pack_id` is required here: the launcher fills it in when `--mods` holds exactly one pack.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Role {
    /// The pack the asset goes to.
    pub pack_id: String,
    /// The asset's id in that pack.
    pub asset_id: String,
    /// Absent or empty: `default_display_name` of the asset id.
    #[serde(default)]
    pub(crate) display_name: String,
    pub(crate) zone_type: String,
    pub(crate) density: String,
    #[serde(default = "first_level")]
    pub(crate) level: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) economy_profile: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) asset_set: Option<String>,
    /// The ordered lot `[width, depth]` in whole cells; derived by R1 when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) lot_cells: Option<[u16; 2]>,
}

impl Facts {
    /// Check a parsed sidecar. Schema and version are read before the fields, so a newer
    /// file is refused for its version, not for the keys it adds; the version decides which
    /// door keys a door must and may have.
    pub(crate) fn from_value(value: Value) -> Result<Self, String> {
        if value["schema"] != SCHEMA {
            return Err(format!("sidecar schema must be \"{SCHEMA}\""));
        }
        let Some(version) = value["version"].as_u64().filter(|v| VERSIONS.contains(v)) else {
            return Err(format!(
                "sidecar version {} is not supported; building sidecars are versions 1, 4, 7 and 8",
                value["version"]
            ));
        };
        check_door_floors(&value, version)?;
        let balconies = value.get("balconies").is_some();
        if version != CHIMNEY_VERSION && (version == BALCONY_VERSION) != balconies {
            return Err(format!(
                "sidecar balconies are required in version {BALCONY_VERSION}, optional in version \
                 {CHIMNEY_VERSION} and not allowed in another building version"
            ));
        }
        check_chimney_entries(&value, version)?;
        let facts: Self = serde_json::from_value(value).map_err(|e| format!("sidecar: {e}"))?;
        facts.check()?;
        Ok(facts)
    }

    /// The one door a visitor uses, when the builder tagged one: `check` allows at most one,
    /// of kind entrance. A model may have none (a chimney that is part of a placed asset).
    pub(crate) fn main_door(&self) -> Option<&Door> {
        self.doors.iter().find(|door| door.main)
    }

    /// The main door a zoned draft puts its entrance on (R4); a model without one is a refusal.
    pub(crate) fn main_entrance(&self) -> Result<&Door, String> {
        self.main_door().ok_or_else(|| {
            format!(
                "{} has no main entrance door: a zoned building needs one (a sidecar door with \
                 main true, of kind entrance)",
                self.name
            )
        })
    }

    /// Every hashed file as `(path relative to the sidecar's folder, sha256)`, in file order:
    /// tiers, shared maps, variant albedos, preview.
    pub(crate) fn hashed_files(&self) -> Vec<(&str, &str)> {
        let mut files: Vec<(&str, &str)> = self
            .lods
            .iter()
            .map(|lod| (lod.file.as_str(), lod.sha256.as_str()))
            .collect();
        let textures = [
            Some(&self.textures.orm),
            Some(&self.textures.normal),
            self.textures.emission.as_ref(),
            self.textures.cutout_orm.as_ref(),
        ];
        files.extend(
            textures
                .into_iter()
                .flatten()
                .map(|file| (file.file.as_str(), file.sha256.as_str())),
        );
        files.extend(
            self.variants
                .iter()
                .map(|variant| (variant.albedo.as_str(), variant.sha256.as_str())),
        );
        files.extend(
            (self.variants.iter())
                .filter_map(|variant| variant.cutout.as_ref())
                .map(|file| (file.file.as_str(), file.sha256.as_str())),
        );
        files.push((self.preview.file.as_str(), self.preview.sha256.as_str()));
        files
    }

    /// Refuse unless every listed file beside the sidecar hashes to its recorded digest.
    pub(crate) fn verify_files(&self, folder: &Path) -> Result<(), String> {
        for (file, digest) in self.hashed_files() {
            let path = folder.join(file);
            if path.is_symlink() || !path.is_file() {
                return Err(format!("sidecar file is missing: {}", path.display()));
            }
            let actual = crate::assets::archive::sha256(&path)?;
            if actual != digest {
                return Err(format!(
                    "{file}: SHA-256 {actual} differs from the sidecar's {digest}"
                ));
            }
        }
        Ok(())
    }

    fn check(&self) -> Result<(), String> {
        let text = |name: &str, value: &str| {
            if value.trim().is_empty() {
                Err(format!("sidecar {name} must not be empty"))
            } else {
                Ok(())
            }
        };
        text("name", &self.name)?;
        text("path", &self.path)?;
        text("license", &self.license)?;
        text("source.blender", &self.source.blender)?;
        if self.source.commit.len() != 40 || !self.source.commit.bytes().all(is_lower_hex) {
            return Err("sidecar source.commit must be a 40-hex commit".into());
        }
        let Bounds { min, max } = self.bounds;
        if !min.iter().chain(&max).all(|v| v.is_finite())
            || (0..3).any(|axis| max[axis] <= min[axis])
        {
            return Err("sidecar bounds must be finite with max above min on every axis".into());
        }
        if min[1].abs() > GROUND_TOLERANCE_M {
            return Err("sidecar bounds.min.y must be 0, the ground".into());
        }
        let footprint: Vec<[f32; 2]> = self
            .footprint
            .iter()
            .map(|&[x, z]| [x as f32, z as f32])
            .collect();
        if !crate::assets::asset::geometry::is_valid(&footprint) {
            return Err("sidecar footprint must be one simple polygon of 3 or more points".into());
        }
        if crate::assets::asset::geometry::signed_area(&footprint) <= 0.0 {
            return Err("sidecar footprint must wind with positive area in [x, z]".into());
        }
        for storey in &self.storeys {
            if !storey.floor_y_m.is_finite() || !storey.area_m2.is_finite() || storey.area_m2 < 0.0
            {
                return Err("sidecar storeys need finite heights and areas of 0 or more".into());
            }
        }
        if self
            .storeys
            .windows(2)
            .any(|pair| pair[1].floor_y_m <= pair[0].floor_y_m)
        {
            return Err("sidecar storeys must be listed lowest first".into());
        }
        self.check_doors()?;
        self.check_passages()?;
        self.check_balconies()?;
        self.check_chimneys()?;
        if self.lods.is_empty() {
            return Err("sidecar lists no LOD file".into());
        }
        for (file, digest) in self.hashed_files() {
            if digest.len() != 64 || !digest.bytes().all(is_lower_hex) {
                return Err(format!("{file}: sha256 must be 64 lowercase hex digits"));
            }
        }
        if self
            .lods
            .iter()
            .any(|lod| !lod.file.to_ascii_lowercase().ends_with(".glb"))
        {
            return Err("sidecar LOD files must be .glb files".into());
        }
        // Only the preview, listed last, lives outside the export folder (`../preview.png`).
        let files = self.hashed_files();
        let (preview, export) = files.split_last().expect("the preview is always listed");
        for (file, _) in export {
            if !safe_relative(file) {
                return Err(format!(
                    "sidecar file must be inside the export folder: {file}"
                ));
            }
        }
        if !preview_path(preview.0) {
            return Err(format!(
                "sidecar preview path must stay relative: {}",
                preview.0
            ));
        }
        let mut ids = BTreeSet::new();
        for variant in &self.variants {
            if !is_scheme_id(&variant.id) || !ids.insert(variant.id.as_str()) {
                return Err(format!(
                    "sidecar variant id '{}' is invalid or repeated",
                    variant.id
                ));
            }
        }
        if !ids.contains(self.default_variant.as_str()) {
            return Err("sidecar default_variant names no variant".into());
        }
        Ok(())
    }

    fn check_doors(&self) -> Result<(), String> {
        let mut ids = BTreeSet::new();
        for door in &self.doors {
            if door.id.trim().is_empty() || !ids.insert(door.id.as_str()) {
                return Err(format!(
                    "sidecar door id '{}' is empty or repeated",
                    door.id
                ));
            }
            let [fx, fy, fz] = door.facing;
            if !door
                .position
                .iter()
                .chain(&door.facing)
                .all(|v| v.is_finite())
                || fy != 0.0
                || ((fx * fx + fz * fz).sqrt() - 1.0).abs() > UNIT_TOLERANCE
            {
                return Err(format!(
                    "sidecar door '{}' needs a finite position and a horizontal unit facing",
                    door.id
                ));
            }
            if !(door.width_m > 0.0 && door.height_m > 0.0) {
                return Err(format!("sidecar door '{}' needs a positive size", door.id));
            }
        }
        // The builder tags the main door; the reader never picks one (Q7). A file may tag none,
        // `doors` empty included: a zoned draft refuses that, not the reader.
        let mut mains = self.doors.iter().filter(|door| door.main);
        match (mains.next(), mains.next()) {
            (Some(_), Some(_)) => Err("sidecar must mark at most one door as main".into()),
            (Some(door), None) if door.kind != DoorKind::Entrance => Err(format!(
                "sidecar main door '{}' must be of kind entrance",
                door.id
            )),
            _ => Ok(()),
        }
    }
}

// The door keys each version has, read on the raw document so that every refusal names its door
// and a wrong type is refused as such: versions 4 and 7 require `floor_y_m` (a finite number, 0 or
// more) and `storey` (`null` or an index into `storeys`) on every door; version 1 has neither.
// O(doors).
fn check_door_floors(value: &Value, version: u64) -> Result<(), String> {
    let storeys = value["storeys"].as_array().map_or(0, Vec::len);
    for door in value["doors"].as_array().into_iter().flatten() {
        let id = door["id"].as_str().unwrap_or_default();
        let (floor, storey) = (door.get("floor_y_m"), door.get("storey"));
        if version < DOOR_FLOOR_VERSION {
            if floor.is_some() || storey.is_some() {
                return Err(format!(
                    "sidecar door '{id}': floor_y_m and storey are version {DOOR_FLOOR_VERSION} \
                     keys, not version {version}'s"
                ));
            }
            continue;
        }
        match floor {
            None => {
                return Err(format!(
                    "sidecar door '{id}' needs floor_y_m in version {version}"
                ));
            }
            Some(y) if !y.as_f64().is_some_and(|y| y.is_finite() && y >= 0.0) => {
                return Err(format!(
                    "sidecar door '{id}': floor_y_m {y} is not a number of 0 or more"
                ));
            }
            Some(_) => {}
        }
        match storey {
            None => {
                return Err(format!(
                    "sidecar door '{id}' needs storey in version {version} (an index \
                     into storeys, or null)"
                ));
            }
            Some(Value::Null) => {}
            Some(index) if index.as_u64().is_some_and(|i| i < storeys as u64) => {}
            Some(index) => {
                return Err(format!(
                    "sidecar door '{id}': storey {index} is not null or an index into the \
                     {storeys} storeys"
                ));
            }
        }
    }
    Ok(())
}

// Version 8 requires `chimneys`, the versions before have none. Each entry is read alone first,
// so that an unknown key, kind or a wrong type names it. O(chimneys).
fn check_chimney_entries(value: &Value, version: u64) -> Result<(), String> {
    let chimneys = value.get("chimneys");
    if (version == CHIMNEY_VERSION) != chimneys.is_some() {
        return Err(format!(
            "sidecar chimneys are required in version {CHIMNEY_VERSION} and not allowed in another \
             building version"
        ));
    }
    let entries = match chimneys {
        None => return Ok(()),
        Some(Value::Array(entries)) => entries,
        Some(_) => return Err("sidecar chimneys must be a list".into()),
    };
    if entries.len() > CHIMNEYS_MAX {
        return Err(format!(
            "sidecar chimneys has {} entries, more than {CHIMNEYS_MAX}",
            entries.len()
        ));
    }
    for (index, entry) in entries.iter().enumerate() {
        SidecarChimney::deserialize(entry).map_err(|e| {
            let name = entry["name"].as_str().map_or_else(|| index.to_string(), str::to_owned);
            format!("sidecar chimney '{name}': {e}")
        })?;
    }
    Ok(())
}

impl Facts {
    // Chimneys: unique names, a top over the ground inside the plan bounds and no higher than the
    // model, and a positive width no wider than the model's smaller plan side. O(C log C).
    fn check_chimneys(&self) -> Result<(), String> {
        let Bounds { min, max } = self.bounds;
        let narrowest = (max[0] - min[0]).min(max[2] - min[2]);
        let mut names = BTreeSet::new();
        for chimney in self.chimneys.iter().flatten() {
            let name = &chimney.name;
            if name.trim().is_empty() || !names.insert(name.as_str()) {
                return Err(format!("sidecar chimney name '{name}' is empty or repeated"));
            }
            let [x, y, z] = chimney.top;
            // A non-finite coordinate fails its range: NaN compares false.
            if !(min[0]..=max[0]).contains(&x) || !(min[2]..=max[2]).contains(&z) {
                return Err(format!("sidecar chimney '{name}': top is outside the plan bounds"));
            }
            if !(y > 0.0 && y <= max[1] + GROUND_TOLERANCE_M) {
                return Err(format!(
                    "sidecar chimney '{name}': top must be over the ground and not over the model"
                ));
            }
            if !(chimney.width_m > 0.0 && chimney.width_m <= narrowest) {
                return Err(format!(
                    "sidecar chimney '{name}': width_m must be over 0 and no wider than the model"
                ));
            }
        }
        Ok(())
    }

    /// The chimneys as the drafted part's `chimneys`, in sidecar order. O(chimneys).
    pub(crate) fn part_chimneys(&self) -> Vec<serde_json::Value> {
        (self.chimneys.iter().flatten())
            .map(|chimney| serde_json::json!(chimney))
            .collect()
    }

    // Passages: unique ids, a finite mouth on the ground, a horizontal unit forward and a
    // positive size. Whether one lies inside the model and runs along a lot axis is the drafted
    // asset's validation (`check_passages_in_bounds`, `lot_axis_forward`). O(passages log passages).
    fn check_passages(&self) -> Result<(), String> {
        let mut ids = BTreeSet::new();
        for passage in self.passages.iter().flatten() {
            if passage.id.trim().is_empty() || !ids.insert(passage.id.as_str()) {
                return Err(format!(
                    "sidecar passage id '{}' is empty or repeated",
                    passage.id
                ));
            }
            let [fx, fy, fz] = passage.forward;
            if !passage
                .position
                .iter()
                .chain(&passage.forward)
                .all(|v| v.is_finite())
                || passage.position[1].abs() > GROUND_TOLERANCE_M
                || fy != 0.0
                || ((fx * fx + fz * fz).sqrt() - 1.0).abs() > UNIT_TOLERANCE
            {
                return Err(format!(
                    "sidecar passage '{}' needs a finite mouth on the ground and a horizontal unit forward",
                    passage.id
                ));
            }
            if ![passage.width_m, passage.length_m, passage.clear_height_m]
                .iter()
                .all(|v| v.is_finite() && *v > 0.0)
            {
                return Err(format!(
                    "sidecar passage '{}' needs a positive width, length and clear height",
                    passage.id
                ));
            }
        }
        Ok(())
    }

    fn check_balconies(&self) -> Result<(), String> {
        let mut names = BTreeSet::new();
        for balcony in self.balconies.iter().flatten() {
            let name = &balcony.name;
            if name.trim().is_empty() || !names.insert(name.as_str()) {
                return Err(format!(
                    "sidecar balcony name '{name}' is empty or repeated"
                ));
            }
            let [fx, fz] = balcony.facing;
            // A non-finite facing fails the length test: NaN compares false.
            let unit = (fx.hypot(fz) - 1.0).abs() <= UNIT_TOLERANCE;
            if !balcony.centre.iter().all(|v| v.is_finite()) || !unit {
                return Err(format!(
                    "sidecar balcony '{name}' needs a finite centre and a unit facing"
                ));
            }
            if !(balcony.floor_y_m.is_finite() && balcony.floor_y_m >= 0.0) {
                return Err(format!(
                    "sidecar balcony '{name}' needs a floor_y_m of 0 or more"
                ));
            }
            if ![balcony.width_m, balcony.depth_m]
                .iter()
                .all(|v| v.is_finite() && *v > 0.0)
            {
                return Err(format!("sidecar balcony '{name}' needs a positive size"));
            }
            if balcony.storey.is_some_and(|i| i >= self.storeys.len()) {
                return Err(format!(
                    "sidecar balcony '{name}': storey is not null or an index into the {} storeys",
                    self.storeys.len()
                ));
            }
            if balcony
                .door_x_m
                .is_some_and(|x| !x.is_finite() || x.abs() > balcony.width_m / 2.0)
            {
                return Err(format!(
                    "sidecar balcony '{name}': door_x_m is outside the balcony's width"
                ));
            }
        }
        Ok(())
    }

    /// The footprint as a part's `footprint` (`BUILD-06`): one ring, the outer wall, in the
    /// part's frame (a part's local frame is the `.glb`'s). O(points).
    pub(crate) fn part_footprint(&self) -> Vec<Vec<[f32; 2]>> {
        vec![
            self.footprint
                .iter()
                .map(|&[x, z]| [x as f32, z as f32])
                .collect(),
        ]
    }

    /// The passages as the drafted part's `passages`, in sidecar order. O(passages).
    pub(crate) fn part_passages(&self) -> Vec<serde_json::Value> {
        self.passages
            .iter()
            .flatten()
            .map(|p| {
                serde_json::json!({
                    "name": p.id,
                    "position": p.position,
                    "forward": p.forward,
                    "width_m": p.width_m,
                    "length_m": p.length_m,
                    "clear_height_m": p.clear_height_m,
                    "through": p.through,
                })
            })
            .collect()
    }
}

impl Role {
    /// Read and check role inputs, filling in the defaults: `level` 1 and the display name.
    pub(crate) fn parse(value: serde_json::Value) -> Result<Self, String> {
        let mut role: Self = serde_json::from_value(value).map_err(|e| format!("role: {e}"))?;
        if !crate::assets::is_valid_pack_id(&role.pack_id) {
            return Err(format!(
                "role pack_id '{}' is not a pack id: {PACK_ID_RULE}",
                role.pack_id
            ));
        }
        if !crate::assets::is_valid_asset_id(&role.asset_id) {
            return Err(format!(
                "role asset_id '{}' is not an asset id: dot-separated segments of lowercase \
                 letters, digits and underscores",
                role.asset_id
            ));
        }
        if role.display_name.trim().is_empty() {
            role.display_name = default_display_name(&role.asset_id);
        }
        // Zoned buildings only in this version (Q12); explicit buildings wait.
        if !matches!(
            role.zone_type.as_str(),
            "residential" | "commercial" | "industrial"
        ) {
            return Err(format!(
                "role zone_type '{}' is not a zoned building type (residential, commercial, industrial)",
                role.zone_type
            ));
        }
        if role.level == 0 {
            return Err("role level must be 1 or more".into());
        }
        if role.zone_type == "residential" && role.economy_profile.is_some() {
            return Err("a residential role takes no economy_profile".into());
        }
        if role.zone_type != "residential"
            && role
                .economy_profile
                .as_deref()
                .is_none_or(|p| p.trim().is_empty())
        {
            // "an industrial role", "a commercial role".
            let article = if role.zone_type.starts_with(['a', 'e', 'i', 'o', 'u']) {
                "an"
            } else {
                "a"
            };
            return Err(format!(
                "{article} {} role needs an economy_profile: a workplace without one never spawns",
                role.zone_type
            ));
        }
        if role.lot_cells.is_some_and(|lot| lot.contains(&0)) {
            return Err("role lot_cells must be whole cells, at least 1 each".into());
        }
        Ok(role)
    }
}

/// What `is_valid_pack_id` accepts, for refusals; `tools/model_draft.py` says the same.
const PACK_ID_RULE: &str = "a pack id is the name of the pack's folder in --mods, made of \
                            lowercase letters, digits and hyphens, not starting or ending with a hyphen";

fn first_level() -> u8 {
    1
}

/// A role's display name when it gives none: the asset id's last `.` segment without a trailing
/// `_level_<digits>` (both levels of a house share their name), then `_` read as spaces and each
/// word capitalised (R7's scheme name rule): `building.residential.house_3` and
/// `building.residential.house_3_level_2` both give "House 3".
pub(crate) fn default_display_name(asset_id: &str) -> String {
    let segment = asset_id.rsplit('.').next().unwrap_or(asset_id);
    let name = segment
        .rsplit_once("_level_")
        .filter(|(base, level)| {
            !base.is_empty() && !level.is_empty() && level.bytes().all(|b| b.is_ascii_digit())
        })
        .map_or(segment, |(base, _)| base);
    super::rules::scheme_name(name)
}

/// The ledger entry beside a published draft, `<pack>/model_sources/<asset_id>.json`.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Ledger {
    pub(crate) sidecar: serde_json::Value,
    pub(crate) role: serde_json::Value,
    /// The models commit the files were copied from (`--source-commit`), as given, when the
    /// author names one beside the sidecar's own `source.commit` (which built the scripts).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_commit: Option<String>,
}

/// `--source-commit` checked: a hex commit id of 7 to 40 digits, kept as given.
pub fn source_commit(value: Option<String>) -> Result<Option<String>, String> {
    match value {
        Some(commit)
            if !(7..=40).contains(&commit.len())
                || !commit.bytes().all(|b| b.is_ascii_hexdigit()) =>
        {
            Err(format!(
                "--source-commit '{commit}' is not a commit id: 7 to 40 hexadecimal digits"
            ))
        }
        value => Ok(value),
    }
}

/// Where a pack keeps the ledger entry of an asset made from a model export.
pub fn ledger_path(pack: &Path, asset_id: &str) -> PathBuf {
    pack.join("model_sources").join(format!("{asset_id}.json"))
}

/// The ledger's sidecar, read by the same strict reader; `None` when the asset has no entry.
pub(crate) fn read_ledger(pack: &Path, asset_id: &str) -> Result<Option<Facts>, String> {
    let Some(ledger) = read_ledger_entry(pack, asset_id)? else {
        return Ok(None);
    };
    let path = ledger_path(pack, asset_id);
    Facts::from_value(ledger.sidecar)
        .map(Some)
        .map_err(|e| format!("ledger {}: {e}", path.display()))
}

/// The ledger entry as written; `None` when the asset has none.
pub fn read_ledger_entry(pack: &Path, asset_id: &str) -> Result<Option<Ledger>, String> {
    let path = ledger_path(pack, asset_id);
    if !path.exists() && !path.is_symlink() {
        return Ok(None);
    }
    if path.is_symlink() || !path.is_file() {
        return Err(format!(
            "ledger entry is not a regular file: {}",
            path.display()
        ));
    }
    let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|e| format!("ledger {}: {e}", path.display()))
}

/// Copy the sidecar as read, the role with its defaults filled in and the optional source commit
/// beside the pack's assets. The scanner registers only `asset.toml` files, and an editor
/// republish replaces only `assets/<asset_id>/`.
pub fn write_ledger(
    pack: &Path,
    asset_id: &str,
    sidecar: &serde_json::Value,
    role: &serde_json::Value,
    source_commit: Option<&str>,
) -> Result<PathBuf, String> {
    let path = ledger_path(pack, asset_id);
    let folder = path.parent().ok_or("ledger has no folder")?;
    if folder.is_symlink() {
        return Err("model_sources cannot be a symbolic link".into());
    }
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let ledger = Ledger {
        sidecar: sidecar.clone(),
        role: role.clone(),
        source_commit: source_commit.map(str::to_owned),
    };
    let text = serde_json::to_string_pretty(&ledger).map_err(|e| e.to_string())? + "\n";
    crate::assets::authoring::files::write_atomic(&path, text.as_bytes())
        .map_err(|e| format!("ledger was not written: {e}"))?;
    Ok(path)
}

fn is_lower_hex(byte: u8) -> bool {
    byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)
}

/// A colour scheme id, as `BuildingAppearance::validate` accepts it.
fn is_scheme_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
}

// `../preview.png`: parent steps, then plain names; never absolute.
fn preview_path(file: &str) -> bool {
    let mut names = 0;
    for component in Path::new(file).components() {
        match component {
            Component::ParentDir if names == 0 => {}
            Component::Normal(_) => names += 1,
            _ => return false,
        }
    }
    names > 0 && !file.contains('\\')
}
