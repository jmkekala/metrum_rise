// SPDX-License-Identifier: GPL-3.0-or-later

//! Vehicle drafts (`TOOLS-41`, docs/vehicles.md "Facts sidecar" and docs/asset_editor.md "Draft
//! command"): the version 2, 3 or 5 `kind: "vehicle"` facts sidecar (3 adds `doors`, `TOOLS-43`; 5
//! the `joints` of a machine with moving parts, `TOOLS-72`), read as strictly as version 1, the vehicle role, and
//! the `[vehicle]` asset a draft publishes. No lot, door or parking rule applies. Runs once per
//! draft command: O(file size) to read, O(listed file bytes) to hash.

use super::report::{self, Line};
use super::sidecar::{Bounds, FileRef, SCHEMA, Source};
use crate::assets::authoring::files::safe_relative;
use crate::assets::asset::{CargoRule, check_coupling_point};
use crate::assets::{AssetManifest, BodyClass, VehicleLamp};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The sidecar versions a vehicle export may carry: 2, 3 with its `doors` (`TOOLS-43`), and 5, with
/// its `joints` too, of a class that has them (`TOOLS-72`, `ECON-82`).
pub(crate) const VERSIONS: [u64; 3] = [2, 3, 5];
/// The tier bands of a 4.5 m car (docs/vehicles.md "Tiers"); a model's are these scaled by its
/// length over [`REFERENCE_LENGTH_M`], so a tier switches at the same size on screen.
const TIER_STARTS_M: [f32; 4] = [0.0, 30.0, 100.0, 400.0];
const REFERENCE_LENGTH_M: f32 = 4.5;

/// A version 2, 3 or 5 vehicle sidecar. `lamps` and `doors` reuse the pack schema's lens and door
/// tables, whose keys are the sidecar's. Every key is read so that the reader stays strict; the
/// draft copies only some.
#[allow(dead_code)]
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct VehicleFacts {
    pub(crate) schema: String,
    pub(crate) version: u64,
    pub(crate) kind: String,
    pub(crate) name: String,
    pub(crate) path: String,
    pub(crate) source: Source,
    pub(crate) license: String,
    pub(crate) bounds: Bounds,
    pub(crate) body: Body,
    pub(crate) axles: Vec<Axle>,
    pub(crate) wheels: Vec<Wheel>,
    pub(crate) attributes: Attributes,
    pub(crate) lamps: Vec<VehicleLamp>,
    pub(crate) glass: Vec<Glass>,
    pub(crate) cargo: Option<Cargo>,
    /// Required from version 3 on; version 2 has no such key.
    #[serde(default)]
    pub(crate) doors: Option<Vec<crate::assets::VehicleDoor>>,
    /// Read by [`VehicleFacts::coupling_points`]; `null` on a class that neither tows nor is towed.
    pub(crate) coupling: Option<Value>,
    /// Version 5 only, and there required.
    #[serde(default)]
    pub(crate) joints: Option<Vec<Joint>>,
    pub(crate) interior: Option<Interior>,
    pub(crate) lods: Vec<Tier>,
    pub(crate) textures: Textures,
    pub(crate) variants: Vec<Variant>,
    pub(crate) default_variant: String,
    pub(crate) preview: FileRef,
}

// Every key is read so that the reader stays strict; the draft copies only some.
#[allow(dead_code)]
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Body {
    pub(crate) class: BodyClass,
    pub(crate) length_m: f32,
    pub(crate) width_m: f32,
    pub(crate) width_mirrors_m: f32,
    pub(crate) height_m: f32,
    pub(crate) wheelbase_m: f32,
    pub(crate) front_overhang_m: f32,
    pub(crate) rear_overhang_m: f32,
    pub(crate) ground_clearance_m: f32,
}

// Every key is read so that the reader stays strict; the draft copies only some.
#[allow(dead_code)]
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Axle {
    pub(crate) z: f32,
    pub(crate) track_m: f32,
    pub(crate) steer: bool,
    pub(crate) twin: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Wheel {
    pub(crate) id: String,
    pub(crate) part: u8,
    pub(crate) axle: usize,
    pub(crate) side: crate::assets::Side,
    pub(crate) centre: [f32; 3],
    pub(crate) radius_m: f32,
    pub(crate) width_m: f32,
    pub(crate) steer: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Attributes {
    pub(crate) set: String,
    pub(crate) r: String,
    pub(crate) g: String,
    pub(crate) b: String,
    pub(crate) version: u64,
}

// Every key is read so that the reader stays strict; the draft copies only some.
#[allow(dead_code)]
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Glass {
    pub(crate) group: String,
    pub(crate) id: u8,
    pub(crate) area_m2: f32,
}

// Every key is read so that the reader stays strict; the draft copies only some.
#[allow(dead_code)]
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Cargo {
    pub(crate) min: [f32; 3],
    pub(crate) max: [f32; 3],
    /// The key is required; `null` only where the class's rule says so.
    #[serde(deserialize_with = "Option::deserialize")]
    pub(crate) door: Option<String>,
}

/// The points a train is pinned by, model frame, metres.
#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Coupling {
    pub(crate) eye: Option<[f32; 3]>,
    pub(crate) tow: Option<[f32; 3]>,
}

/// One bending joint of an off-road machine. Checked only: nothing bends it yet.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Joint {
    pub(crate) part: u8,
    /// 0 for the body, else an earlier joint's part.
    pub(crate) parent: u8,
    pub(crate) point: [f32; 3],
    pub(crate) axis: [f32; 3],
    pub(crate) min_deg: f32,
    pub(crate) max_deg: f32,
    /// The wheel parts, and a forwarder's load, that move with it.
    pub(crate) carries: Vec<u8>,
}

// Every key is read so that the reader stays strict; the draft copies only some.
#[allow(dead_code)]
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Interior {
    pub(crate) file: String,
    pub(crate) triangles: u64,
    pub(crate) sha256: String,
}

// Every key is read so that the reader stays strict; the draft copies only some.
#[allow(dead_code)]
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Tier {
    pub(crate) file: String,
    pub(crate) triangles: u64,
    pub(crate) sha256: String,
    pub(crate) wheel_parts: bool,
    pub(crate) lamp_ids: bool,
    pub(crate) glass_ids: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Textures {
    pub(crate) orm: FileRef,
    pub(crate) emission: FileRef,
    pub(crate) normal: Option<FileRef>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Variant {
    pub(crate) name: String,
    pub(crate) albedo: FileRef,
    pub(crate) paint: bool,
}

/// What a vehicle draft needs that the sidecar cannot say.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct VehicleRole {
    /// The pack the vehicle goes to.
    pub pack_id: String,
    /// The vehicle's asset id in that pack.
    pub asset_id: String,
    /// Absent or empty: `default_display_name` of the asset id.
    #[serde(default)]
    pub(crate) display_name: String,
    /// `[vehicle] vehicle_class` (`civil`, `utility`, ...).
    pub(crate) vehicle_class: String,
    /// `[vehicle] vehicle_family` (`estate`, `truck`, ...).
    pub(crate) vehicle_family: String,
    pub(crate) seats: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) spawn_weight: Option<f32>,
    /// sRGB colour and weight; absent takes the body class's default palette.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) paints: Option<Vec<RolePaint>>,
    /// The asset ids of what it tows, nearest first, in the same pack.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) towed: Vec<String>,
}

/// One palette entry of a role, as `[[vehicle.paints]]` takes it.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RolePaint {
    pub(crate) colour: [f32; 3],
    pub(crate) weight: f32,
}

/// Whether a parsed sidecar is a vehicle's (`kind: "vehicle"`); a building's has no kind.
pub fn is_vehicle(sidecar: &Value) -> bool {
    sidecar.get("kind").is_some()
}

impl VehicleFacts {
    /// Check a parsed sidecar: schema, version and kind before the fields.
    pub(crate) fn from_value(value: Value) -> Result<Self, String> {
        if value["schema"] != SCHEMA {
            return Err(format!("sidecar schema must be \"{SCHEMA}\""));
        }
        let version = value["version"].as_u64().filter(|v| VERSIONS.contains(v));
        if version.is_none() || value["kind"] != "vehicle" {
            return Err(format!(
                "sidecar version {} kind {} is not supported; this reader reads versions {VERSIONS:?} \
                 kind \"vehicle\"",
                value["version"], value["kind"]
            ));
        }
        // Version 3 is version 2 plus `doors`, and version 5 is version 3 plus `joints`, so the
        // keys decide between them.
        if (version != Some(2)) != value.get("doors").is_some() {
            return Err("sidecar doors are required in version 3 and not allowed in version 2".into());
        }
        if (version == Some(5)) != value.get("joints").is_some() {
            return Err("sidecar joints are required in version 5 and not allowed in another".into());
        }
        let facts: Self = serde_json::from_value(value).map_err(|e| format!("sidecar: {e}"))?;
        facts.check()?;
        Ok(facts)
    }

    /// Every hashed file as `(path relative to the export folder, sha256)`: tiers, maps, variant
    /// albedos, interior, then the preview (which lives beside the export folder).
    pub(crate) fn hashed_files(&self) -> Vec<(&str, &str)> {
        let mut files: Vec<_> = self
            .lods
            .iter()
            .map(|lod| (lod.file.as_str(), lod.sha256.as_str()))
            .collect();
        let maps = [Some(&self.textures.orm), Some(&self.textures.emission), self.textures.normal.as_ref()];
        files.extend(maps.into_iter().flatten().map(|f| (f.file.as_str(), f.sha256.as_str())));
        files.extend(
            self.variants
                .iter()
                .map(|v| (v.albedo.file.as_str(), v.albedo.sha256.as_str())),
        );
        files.extend(self.interior.iter().map(|i| (i.file.as_str(), i.sha256.as_str())));
        files.push((self.preview.file.as_str(), self.preview.sha256.as_str()));
        files
    }

    /// Refuse unless every listed file hashes to its digest (the preview relative to the asset
    /// folder, the export's parent).
    pub(crate) fn verify_files(&self, export: &Path) -> Result<(), String> {
        let (preview, export_files) = self.hashed_files().split_last().map(|(p, e)| (*p, e.to_vec())).expect("preview");
        let folder = export.parent().unwrap_or(export);
        for (path, digest) in export_files
            .iter()
            .map(|&(file, digest)| (export.join(file), digest))
            .chain([(folder.join(preview.0), preview.1)])
        {
            if path.is_symlink() || !path.is_file() {
                return Err(format!("sidecar file is missing: {}", path.display()));
            }
            let actual = crate::assets::archive::sha256(&path)?;
            if actual != digest {
                return Err(format!(
                    "{}: SHA-256 {actual} differs from the sidecar's {digest}",
                    path.display()
                ));
            }
        }
        Ok(())
    }

    fn check(&self) -> Result<(), String> {
        for (name, value) in [
            ("name", &self.name),
            ("path", &self.path),
            ("license", &self.license),
            ("source.blender", &self.source.blender),
        ] {
            if value.trim().is_empty() {
                return Err(format!("sidecar {name} must not be empty"));
            }
        }
        if self.source.commit.len() != 40 || !self.source.commit.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("sidecar source.commit must be a 40-hex commit".into());
        }
        let a = &self.attributes;
        if (a.set.as_str(), a.r.as_str(), a.g.as_str(), a.b.as_str(), a.version)
            != ("COLOR_0", "part", "surface", "paint", 1)
        {
            return Err("sidecar attributes must be COLOR_0 with r part, g surface, b paint, version 1".into());
        }
        self.coupling_points()?;
        if self.lods.len() != crate::assets::VEHICLE_TIERS
            || self.lods.iter().any(|lod| !lod.file.to_ascii_lowercase().ends_with(".glb"))
        {
            return Err("sidecar must list four .glb tiers, LOD0 to LOD3".into());
        }
        for (file, digest) in self.hashed_files() {
            if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
                return Err(format!("{file}: sha256 must be 64 lowercase hex digits"));
            }
        }
        let files = self.hashed_files();
        let (preview, export) = files.split_last().expect("the preview is always listed");
        if let Some((file, _)) = export.iter().find(|(file, _)| !safe_relative(file)) {
            return Err(format!("sidecar file must be inside the export folder: {file}"));
        }
        if !safe_relative(preview.0) {
            return Err(format!("sidecar preview must be inside the asset folder: {}", preview.0));
        }
        for (index, wheel) in self.wheels.iter().enumerate() {
            let axle = self.axles.get(wheel.axle).ok_or_else(|| {
                format!("sidecar wheel '{}' names axle {}, which is not listed", wheel.id, wheel.axle)
            })?;
            if usize::from(wheel.part) != index + 1 || wheel.steer != axle.steer {
                return Err(format!(
                    "sidecar wheel '{}' must be part {} and steer as its axle",
                    wheel.id,
                    index + 1
                ));
            }
        }
        self.check_cargo()?;
        self.check_joints()?;
        if !self.variants.iter().any(|v| v.name == self.default_variant) {
            return Err("sidecar default_variant names no variant".into());
        }
        Ok(())
    }

    /// The sidecar's `coupling`, checked against the class's rule: the points it has, each on the
    /// centre line, and no other.
    pub(crate) fn coupling_points(&self) -> Result<Coupling, String> {
        let rules = self.body.class.rules();
        let Some(value) = &self.coupling else {
            return if rules.eye || rules.tow {
                Err(format!("sidecar coupling must be stated for a {:?}", self.body.class))
            } else {
                Ok(Coupling::default())
            };
        };
        if !rules.eye && !rules.tow {
            return Err("sidecar coupling is reserved for trailers and must be null".into());
        }
        let coupling = Coupling::deserialize(value).map_err(|e| format!("sidecar coupling: {e}"))?;
        check_coupling_point("eye", coupling.eye, rules.eye)
            .and_then(|()| check_coupling_point("tow", coupling.tow, rules.tow))
            .map_err(|e| format!("sidecar {e} for a {:?}", self.body.class))?;
        Ok(coupling)
    }

    // The mark of a service vehicle: a beacon among its lamps.
    fn has_beacon(&self) -> bool {
        self.lamps.iter().any(|lamp| lamp.group == crate::assets::LampGroup::Beacon)
    }

    fn check_cargo(&self) -> Result<(), String> {
        let door = self.cargo.as_ref().map(|cargo| cargo.door.as_deref());
        match (self.body.class.rules().cargo, door) {
            (CargoRule::Optional | CargoRule::Null, None) | (CargoRule::Optional | CargoRule::Stated, Some(Some(_))) => {
                Ok(())
            }
            (CargoRule::Door(wanted), Some(door)) if door == wanted => Ok(()),
            // A service vehicle's body is its working gear, no load box.
            (CargoRule::Stated, None) if self.has_beacon() => Ok(()),
            (CargoRule::Stated, None) => Err("sidecar cargo must be stated for a van, truck or bus".into()),
            (CargoRule::Null, Some(_)) => Err(format!("sidecar cargo must be null for a {:?}", self.body.class)),
            (CargoRule::Door(_), None) => Err(format!("sidecar cargo must be stated for a {:?}", self.body.class)),
            (CargoRule::Door(wanted), Some(door)) => Err(format!(
                "sidecar cargo.door of a {:?} must be {wanted:?}, not {door:?}",
                self.body.class
            )),
            (CargoRule::Optional | CargoRule::Stated, Some(None)) => Err("sidecar cargo.door must not be null".into()),
        }
    }

    // The class's joints ([`JointRule`]), and none for a class without: one a part in part order, each
    // hung on the body or an earlier part, its exported pose within its limits, carrying what its rule
    // says, no wheel twice.
    fn check_joints(&self) -> Result<(), String> {
        let rules = self.body.class.rules().joints;
        if rules.is_empty() == self.joints.is_some() {
            return Err("sidecar version 5 with joints is a wheel loader's, harvester's or forwarder's, \
                        and only theirs"
                .into());
        }
        let Some(joints) = &self.joints else {
            return Ok(());
        };
        if !joints.iter().map(|joint| joint.part).eq(rules.iter().map(|rule| rule.part)) {
            let parts: Vec<_> = rules.iter().map(|rule| rule.part).collect();
            return Err(format!("sidecar joints of a {:?} must be parts {parts:?} in that order", self.body.class));
        }
        let mut carried = Vec::new();
        for (index, (joint, rule)) in joints.iter().zip(rules).enumerate() {
            let part = joint.part;
            if joint.parent != 0 && !rules[..index].iter().any(|earlier| earlier.part == joint.parent) {
                return Err(format!("sidecar joint {part} must have parent 0 or an earlier part"));
            }
            let length = joint.axis.iter().map(|v| v * v).sum::<f32>().sqrt();
            if joint.point.iter().any(|v| !v.is_finite()) || (length - 1.0).abs() > 0.01 {
                return Err(format!("sidecar joint {part} needs a finite point and a unit axis"));
            }
            if !(joint.min_deg <= 0.0 && joint.max_deg >= 0.0) {
                return Err(format!("sidecar joint {part} must have min_deg <= 0 <= max_deg"));
            }
            if let Some(wanted) = rule.carries {
                if joint.carries != wanted {
                    return Err(format!("sidecar joint {part} must carry just {wanted:?}, not {:?}", joint.carries));
                }
                continue;
            }
            for &wheel in &joint.carries {
                if carried.contains(&wheel) || !self.wheels.iter().any(|w| w.part == wheel) {
                    return Err(format!("sidecar joint {part} carries {wheel}, not a wheel part or carried twice"));
                }
                carried.push(wheel);
            }
        }
        Ok(())
    }
}

impl VehicleRole {
    /// Read and check a vehicle role, filling in the display name.
    pub(crate) fn parse(value: Value) -> Result<Self, String> {
        let mut role: Self = serde_json::from_value(value).map_err(|e| format!("role: {e}"))?;
        if !crate::assets::is_valid_pack_id(&role.pack_id) {
            return Err(format!("role pack_id '{}' is not a pack id", role.pack_id));
        }
        if !crate::assets::is_valid_asset_id(&role.asset_id) {
            return Err(format!("role asset_id '{}' is not an asset id", role.asset_id));
        }
        serde_json::from_value::<crate::assets::VehicleClass>(json!(role.vehicle_class))
            .map_err(|_| format!("role vehicle_class '{}' is not a vehicle class", role.vehicle_class))?;
        serde_json::from_value::<crate::assets::VehicleFamily>(json!(role.vehicle_family))
            .map_err(|_| format!("role vehicle_family '{}' is not a vehicle family", role.vehicle_family))?;
        if let Some(id) = role.towed.iter().find(|id| !crate::assets::is_valid_asset_id(id)) {
            return Err(format!("role towed '{id}' is not an asset id"));
        }
        if role.display_name.trim().is_empty() {
            role.display_name = super::sidecar::default_display_name(&role.asset_id);
        }
        Ok(role)
    }
}

/// A read and checked vehicle sidecar with its role.
#[derive(Debug)]
pub struct VehicleInputs {
    pub(crate) facts: VehicleFacts,
    /// The sidecar as read, copied verbatim into the ledger.
    pub sidecar: Value,
    /// The role given with the sidecar.
    pub role: VehicleRole,
    /// The sidecar's folder.
    pub(crate) export: PathBuf,
    /// Commit of the models project the export was built from, when known.
    pub source_commit: Option<String>,
}

/// Read a vehicle sidecar already parsed as `sidecar` and its role: a clean source, a well-formed
/// role and every listed hash. Each failure is a refusal.
pub fn read_inputs(sidecar_path: &Path, sidecar: Value, role: Value) -> Result<VehicleInputs, String> {
    let facts = VehicleFacts::from_value(sidecar.clone())?;
    if facts.source.dirty {
        return Err(format!(
            "the export of {} was built from a dirty models tree; commit and rebuild it",
            facts.name
        ));
    }
    let role = VehicleRole::parse(role)?;
    let export = sidecar_path.parent().ok_or("the sidecar has no folder")?.to_owned();
    facts.verify_files(&export)?;
    Ok(VehicleInputs {
        facts,
        sidecar,
        role,
        export,
        source_commit: None,
    })
}

/// A vehicle draft derived for one pack, not yet published.
pub struct Derived {
    /// The pack's folder, which publishing writes to.
    pub pack: PathBuf,
    /// The asset's manifest text.
    pub asset_toml: String,
    /// The tiers, as `files::plan` takes models (their textures come with them).
    pub models: Vec<(String, PathBuf)>,
    /// Maps and albedos (one the tiers do not reference included), and the thumbnail.
    pub extras: Vec<(String, PathBuf)>,
    /// The derived values, for the report.
    pub summary: Value,
    /// The models project's preview, which the thumbnail is made from.
    pub preview: PathBuf,
    /// The thumbnail to write.
    pub thumbnail: PathBuf,
}

/// Derive the `[vehicle]` asset for the role's pack in `mods`, the thumbnail going to `work`.
pub fn derive(inputs: &VehicleInputs, mods: &Path, work: &Path) -> Result<Derived, String> {
    let (facts, role) = (&inputs.facts, &inputs.role);
    let pack = crate::assets::authoring::files::pack_directory(mods, &role.pack_id)?;
    let thumbnail = work.join(super::rules::THUMBNAIL_FILE);
    let asset_toml = asset_toml(facts, role);
    AssetManifest::from_str(&asset_toml)
        .map_err(|e| format!("the drafted asset fails the pack-load checks: {e}"))?;
    let models = facts
        .lods
        .iter()
        .map(|lod| (lod.file.clone(), inputs.export.join(&lod.file)))
        .collect();
    let mut extras: Vec<_> = facts
        .hashed_files()
        .split_last()
        .map(|(_, files)| files.to_vec())
        .unwrap_or_default()
        .into_iter()
        .filter(|(file, _)| !file.to_ascii_lowercase().ends_with(".glb"))
        .map(|(file, _)| (file.to_owned(), inputs.export.join(file)))
        .collect();
    extras.push((super::rules::THUMBNAIL_FILE.to_owned(), thumbnail.clone()));
    let size_m = [facts.body.length_m, facts.body.width_m, facts.body.height_m]
        .map(|v| super::tenth_mm(f64::from(v)));
    let summary = json!({
        "vehicle": {
            "body_class": snake(&facts.body.class),
            "size_m": size_m,
            "tiers": facts.lods.iter().map(|lod| lod.triangles).collect::<Vec<_>>(),
            "tier_starts_m": tier_starts(facts.body.length_m),
            "wheels": facts.wheels.len(),
            "lenses": facts.lamps.len(),
            "variants": facts.variants.iter().map(|v| (v.name.clone(), v.paint)).collect::<Vec<_>>(),
        },
        "sidecar_commit": facts.source.commit,
        "source_commit": inputs.source_commit,
    });
    Ok(Derived {
        pack,
        asset_toml,
        models,
        extras,
        summary,
        preview: inputs.export.parent().unwrap_or(&inputs.export).join(&facts.preview.file),
        thumbnail,
    })
}

/// The tier switch distances of a model `length_m` long, whole metres.
pub(crate) fn tier_starts(length_m: f32) -> [f32; 4] {
    TIER_STARTS_M.map(|start| (start * length_m / REFERENCE_LENGTH_M).round())
}

// `asset.toml` of the draft: the role's values, then the sidecar's facts in its own order.
fn asset_toml(facts: &VehicleFacts, role: &VehicleRole) -> String {
    let text = |value: &str| toml::Value::String(value.to_owned()).to_string();
    let vec = |v: [f32; 3]| format!("[{}, {}, {}]", v[0], v[1], v[2]);
    let mut out = format!(
        "asset_id = {}\ndisplay_name = {}\nthumbnail = {}\ntags = [\"vehicle\", {}]\n",
        text(&role.asset_id),
        text(&role.display_name),
        text(super::rules::THUMBNAIL_FILE),
        text(&snake(&facts.body.class)),
    );
    let starts = tier_starts(facts.body.length_m);
    for (index, lod) in facts.lods.iter().enumerate() {
        out += &format!("\n[[lods]]\nfile = {}\ndistance_min_m = {:.1}\n", text(&lod.file), starts[index]);
        if let Some(end) = starts.get(index + 1) {
            out += &format!("distance_max_m = {end:.1}\n");
        }
    }
    let body = &facts.body;
    out += &format!(
        "\n[vehicle]\nvehicle_class = {}\nvehicle_family = {}\nbody_class = {}\nlength_m = {}\n\
         width_m = {}\nheight_m = {}\nseats = {}\norm = {}\nemission = {}\n",
        text(&role.vehicle_class),
        text(&role.vehicle_family),
        text(&snake(&body.class)),
        body.length_m,
        body.width_m,
        body.height_m,
        role.seats,
        text(&facts.textures.orm.file),
        text(&facts.textures.emission.file),
    );
    if let Some(weight) = role.spawn_weight {
        out += &format!("spawn_weight = {weight}\n");
    }
    if let Some(normal) = &facts.textures.normal {
        out += &format!("normal = {}\n", text(&normal.file));
    }
    let coupling = facts.coupling_points().expect("checked when the sidecar was read");
    for (key, point) in [("tow", coupling.tow), ("eye", coupling.eye)] {
        if let Some(point) = point {
            out += &format!("{key} = {}\n", vec(point));
        }
    }
    if !role.towed.is_empty() {
        let ids: Vec<_> = role.towed.iter().map(|id| text(id)).collect();
        out += &format!("towed = [{}]\n", ids.join(", "));
    }
    // The default variant first: it is the one a car without a variant pick shows.
    let mut variants: Vec<_> = facts.variants.iter().collect();
    variants.sort_by_key(|v| v.name != facts.default_variant);
    for variant in variants {
        out += &format!(
            "\n[[vehicle.variants]]\nname = {}\nalbedo = {}\npaint = {}\n",
            text(&variant.name),
            text(&variant.albedo.file),
            variant.paint
        );
    }
    for paint in role.paints.iter().flatten() {
        out += &format!("\n[[vehicle.paints]]\ncolour = {}\nweight = {}\n", vec(paint.colour), paint.weight);
    }
    for wheel in &facts.wheels {
        out += &format!(
            "\n[[vehicle.wheels]]\npart = {}\nside = {}\ncentre = {}\nradius_m = {}\nwidth_m = {}\n\
             steer = {}\ntwin = {}\n",
            wheel.part,
            text(&snake(&wheel.side)),
            vec(wheel.centre),
            wheel.radius_m,
            wheel.width_m,
            wheel.steer,
            facts.axles[wheel.axle].twin
        );
    }
    for lamp in &facts.lamps {
        out += &format!(
            "\n[[vehicle.lamps]]\ngroup = {}\nlamp = {}\nside = {}\nposition = {}\ncolour = {}\n\
             centre = {}\nfacing = {}\nwidth_m = {}\nheight_m = {}\n",
            text(&snake(&lamp.group)),
            lamp.lamp,
            text(&snake(&lamp.side)),
            text(&snake(&lamp.position)),
            text(&snake(&lamp.colour)),
            vec(lamp.centre),
            vec(lamp.facing),
            lamp.width_m,
            lamp.height_m
        );
    }
    for door in facts.doors.iter().flatten() {
        out += &format!(
            "\n[[vehicle.doors]]\nside = {}\nrow = {}\ncentre = {}\nwidth_m = {}\n",
            text(&snake(&door.side)),
            text(&snake(&door.row)),
            vec(door.centre),
            door.width_m
        );
    }
    out
}

// An enum's TOML word: its Debug name in snake case (`TailBrake` → `tail_brake`).
fn snake(value: &impl std::fmt::Debug) -> String {
    let mut out = String::new();
    for (index, c) in format!("{value:?}").chars().enumerate() {
        if c.is_ascii_uppercase() {
            if index > 0 {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// The no-overwrite rule for a vehicle: `None` when `assets/<asset_id>` is free, else the stale
/// report: role values the manifest no longer carries, and every published tier or map whose
/// digest differs from the new sidecar's.
pub fn existing(pack: &Path, inputs: &VehicleInputs) -> Option<Vec<Line>> {
    let directory = pack.join("assets").join(&inputs.role.asset_id);
    if !directory.exists() && !directory.is_symlink() {
        return None;
    }
    let manifest = match std::fs::read_to_string(directory.join("asset.toml"))
        .map_err(|e| e.to_string())
        .and_then(|text| AssetManifest::from_str(&text).map_err(|e| e.to_string()))
    {
        Ok(manifest) => manifest,
        Err(error) => {
            return Some(vec![report::line(
                "files",
                "asset_id",
                format!("assets/{}/asset.toml: {error}", inputs.role.asset_id),
            )]);
        }
    };
    let mut lines = Vec::new();
    let drafted = asset_toml(&inputs.facts, &inputs.role);
    if let Ok(drafted) = AssetManifest::from_str(&drafted)
        && let (Some(old), Some(new)) = (&manifest.vehicle, &drafted.vehicle)
    {
        let old_words = format!("{:?}", (old.vehicle_class, old.vehicle_family, old.seats, old.body_class));
        let new_words = format!("{:?}", (new.vehicle_class, new.vehicle_family, new.seats, new.body_class));
        if old_words != new_words {
            lines.push(report::line(
                "role",
                "vehicle",
                format!("the asset has {old_words}; the role and sidecar give {new_words}"),
            ));
        }
        let train = |v: &crate::assets::VehicleData| format!("{:?}", (v.tow, v.eye, &v.towed));
        if train(old) != train(new) {
            lines.push(report::line(
                "role",
                "towed",
                format!("the asset has tow, eye, towed {}; the role and sidecar give {}", train(old), train(new)),
            ));
        }
    }
    let published: BTreeMap<String, String> = inputs
        .facts
        .hashed_files()
        .split_last()
        .map(|(_, files)| files.to_vec())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(file, digest)| {
            let path = directory.join(file);
            let actual = crate::assets::archive::sha256(&path).unwrap_or_default();
            (actual != digest).then(|| (file.to_owned(), actual))
        })
        .collect();
    for (file, actual) in published {
        lines.push(report::line(
            "files",
            "geometry",
            if actual.is_empty() {
                format!("{file} is not in the asset; redraft the model")
            } else {
                format!("{file} differs from the sidecar's: the model changed since the draft")
            },
        ));
    }
    Some(lines)
}

/// The vehicle acceptance check: the asset as the scanner loads it, with no warning naming it.
pub fn check(mods: &Path, pack_id: &str, asset_id: &str) -> super::acceptance::Outcome {
    let mut outcome = super::acceptance::Outcome::default();
    let scan = crate::assets::scan_pack_dir(mods);
    let manifest = mods.join(pack_id).join("assets").join(asset_id).join("asset.toml");
    let name = format!("'{}'", manifest.display());
    outcome.failures.extend(scan.warnings.into_iter().filter(|warning| warning.contains(&name)));
    let loaded = scan
        .packs
        .iter()
        .filter(|pack| pack.pack.pack_id == pack_id)
        .flat_map(|pack| &pack.assets)
        .any(|(asset, _)| asset.asset_id == asset_id && asset.vehicle.is_some());
    if !loaded && outcome.failures.is_empty() {
        outcome
            .failures
            .push(format!("{pack_id}:{asset_id} is not loaded as a vehicle by the pack scanner"));
    }
    outcome
}

/// The role as the ledger records it.
pub fn ledger_role(role: &VehicleRole) -> Value {
    json!(role)
}

#[cfg(any(test, feature = "test-support"))]
pub mod fixtures;
#[cfg(test)]
pub(crate) mod tests;
