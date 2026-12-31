// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared authoring preflight and manifest serialization for staged asset publication.
//!
//! JSON metadata is validated and round-tripped through [`AssetManifest`]. Filesystem
//! publication belongs exclusively to `assets::authoring::files`; this module only reads packs.

use crate::assets::asset::{
    AnchorType, Chimney, ChimneyKind, GraveLines, LotEdge, Passage, PlacementMode, SiteSurfaceMaterial, YardHedgeKind,
    cemetery_rule, is_hearse_bay, landing_rule,
    YardPlantKind,
};
use crate::assets::pack::toml_string;
use crate::assets::{AssetManifest, PackManifest};
use crate::debug_log;
use crate::simulation::economy::graveyards::CEMETERY_SERVICE_CLASS;
use crate::simulation::economy::schools::{
    EDUCATION_SERVICE_CLASS, HEALTHCARE_SERVICE_CLASS, hospital_rule, school_rule,
};
use crate::simulation::economy::definitions::{
    EconomyProfileRuntimeKind, load_runtime_economy_catalog,
};
use crate::simulation::zoning::load_builtin_profile_registry;
use serde::de::IgnoredAny;
use serde::{Deserialize, Deserializer};
use std::path::Path;

// ── Input structs (JSON from GDScript) ───────────────────────────────────────

/// LOD entry sent from the building importer form.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LodParams {
    /// Path to the `.glb` file for this LOD level, relative to the pack directory.
    pub file: String,
    /// Minimum camera distance (m) at which this LOD is used.
    pub distance_min_m: f32,
    /// Maximum camera distance (m) at which this LOD is used; `None` means no upper limit.
    #[serde(default)]
    pub distance_max_m: Option<f32>,
}

/// Anchor point entry sent from the building importer form.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnchorParams {
    /// Semantic type of this anchor (e.g. `"entrance"`, `"driveway"`).
    pub anchor_type: String,
    /// Optional identifier for this anchor within the asset (e.g. `"main"`).
    #[serde(default)]
    pub name: String,
    /// World-space position of the anchor relative to the asset origin.
    pub position: [f32; 3],
    /// Forward direction vector of the anchor in asset-local space.
    pub forward: [f32; 3],
    /// Optional usable/access width in metres.
    #[serde(default)]
    pub width_m: Option<f32>,
    /// Optional usable/access length in metres.
    #[serde(default)]
    pub length_m: Option<f32>,
    /// Optional vehicle class accepted by this anchor.
    #[serde(default)]
    pub vehicle_class: Option<String>,
    /// A loading bay's exit gate, by its Driveway's name (`PARK-21`).
    #[serde(default)]
    pub exit: Option<String>,
    /// A loading bay's waypoints `[x, z]` between its arrival gate and the stop.
    #[serde(default)]
    pub route_in: Vec<[f32; 2]>,
    /// A loading bay's waypoints `[x, z]` between the stop and its exit gate.
    #[serde(default)]
    pub route_out: Vec<[f32; 2]>,
    /// How a truck stands in a loading bay, `"nose_in"` or `"tail_in"` (`PARK-23`); the
    /// manifest's validation refuses any other value.
    #[serde(default)]
    pub stand: Option<String>,
    /// Retired (`PARCEL-12`): accepted when a document still holds it, never written.
    #[serde(default)]
    pub street: Option<serde_json::Value>,
    /// The steps before an entrance (`RENDER-149`): what the document held is replaced by the
    /// measurement at every export (`assets::authoring::door_steps`).
    #[serde(default)]
    pub steps: Vec<[f32; 2]>,
}

/// Visual yard surface entry sent from the building importer form.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SiteSurfaceParams {
    /// Surface material key such as `"asphalt"` or `"concrete"`, or a plant kind (`"trees"`,
    /// `"bushes"`, `"mixed"`, `"flowers"`, `"small_trees"`) for a yard planting area, which the editor keeps
    /// among the surfaces and export writes as `[[building.yard_planting]]` instead.
    pub material: String,
    /// Optional editor label for this surface.
    #[serde(default)]
    pub name: String,
    // `y_m`, a retired key the editor no longer sends: still accepted, and ignored, so drafts
    // saved before its removal keep exporting.
    #[serde(default, rename = "y_m")]
    _retired_y_m: IgnoredAny,
    /// Local `[x, z]` polygon vertices in winding order.
    pub vertices: Vec<[f32; 2]>,
    /// The edge where it meets bare ground (`RENDER-83`): `"kerb"`, `"flush"` or `"none"`;
    /// absent (or empty) takes the material's default and writes no key.
    #[serde(default)]
    pub edge: Option<String>,
    /// A drive or walk across a lawn setback (`BUILD-05`): kept out of the level pad; only
    /// `true` writes the key.
    #[serde(default)]
    pub setback: bool,
}

/// One renderable mesh part sent from the building importer form.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeshPartParams {
    /// Editor label for this mesh part.
    pub name: String,
    /// Local position relative to the building placement origin.
    #[serde(default)]
    pub position: [f32; 3],
    /// Local Euler rotation in degrees. Building runtime supports Y rotation.
    #[serde(default)]
    pub rotation_degrees: [f32; 3],
    /// Uniform part scale.
    #[serde(default = "default_part_scale")]
    pub scale: f32,
    /// Optional pivot correction for this part.
    #[serde(default)]
    pub pivot_offset: Option<[f32; 3]>,
    /// LOD entries ordered from highest to lowest detail.
    #[serde(default)]
    pub lods: Vec<LodParams>,
    /// Openings a vehicle drives into or through (`PARK-19`), exported as
    /// `[[mesh_parts.passages]]` and validated with the manifest.
    #[serde(default)]
    pub passages: Vec<Passage>,
    /// The openings that may smoke (`CIV-07`), exported as `[[mesh_parts.chimneys]]` and
    /// validated with the manifest.
    #[serde(default)]
    pub chimneys: Vec<Chimney>,
    /// The part's wall rings (`BUILD-06`), part-local `[x, z]`, exported as `footprint` and
    /// validated with the manifest; empty: the part's box is its wall.
    #[serde(default)]
    pub footprint: Vec<Vec<[f32; 2]>>,
    /// A yard prop of the lot (`PARCEL-92`): out of the level pad, on the ground under it; only
    /// `true` writes the key.
    #[serde(default)]
    pub yard: bool,
    /// The yard prop's lamp (`PARCEL-101`), exported as `lamp` and validated with the manifest.
    #[serde(default)]
    pub lamp: Option<crate::assets::asset::YardLamp>,
}

/// Flat JSON payload sent by the building importer form.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExportParams {
    /// Saved asset-wide HDR window emission strength, independent of preview multipliers.
    #[serde(default = "crate::assets::asset::BuildingData::default_window_brightness")]
    pub window_brightness: f32,
    /// What is seen behind the windows (`[windows] interior`); omitted: automatic.
    #[serde(default)]
    pub interior: Option<String>,
    /// Coordinated building appearance metadata; omitted for source-only materials.
    #[serde(default)]
    pub appearance: Option<crate::assets::asset::BuildingAppearance>,
    /// Pack identifier string (e.g. `"kenney"`).
    pub pack_id: String,
    /// Human-readable pack name shown in the pack manager.
    pub pack_name: String,
    /// Author credit shown in the pack manager.
    pub pack_author: String,
    /// Semver version string for the pack (default `"0.1.0"`).
    #[serde(default = "default_version")]
    pub pack_version: String,
    /// SPDX licence identifier for the pack. Empty when unset: none is assumed for the author.
    #[serde(default)]
    pub pack_license: String,

    /// Asset class tag (`"building"` for Step 5; extended in Step 6).
    pub asset_class: String,
    /// Asset identifier string (e.g. `"building.residential.house_a"`).
    pub asset_id: String,
    /// Human-readable name shown in the asset browser.
    pub display_name: String,
    /// Existing or generated thumbnail relative to the asset directory.
    #[serde(default)]
    pub thumbnail: Option<String>,
    /// The asset's build-menu icon, kept as authored (`AssetManifest::icon`).
    #[serde(default)]
    pub icon: Option<String>,
    /// Optional grouping set within the pack (e.g. `"suburban"`).
    #[serde(default)]
    pub asset_set: Option<String>,
    /// Free-form search tags.
    #[serde(default)]
    pub tags: Vec<String>,

    /// Zone type the building belongs to (e.g. `"residential"`).
    #[serde(default)]
    pub zone_type: Option<String>,
    /// Density hint (e.g. `"low"`, `"medium"`, `"high"`).
    #[serde(default)]
    pub density: Option<String>,
    /// How this building enters the world.
    #[serde(default = "default_placement_mode")]
    pub placement_mode: String,
    /// Footprint width in 10 m zone cells along the road frontage.
    #[serde(default, deserialize_with = "whole_number")]
    pub lot_width_cells: u16,
    /// Footprint depth in 10 m zone cells away from the road.
    #[serde(default, deserialize_with = "whole_number")]
    pub lot_depth_cells: u16,
    /// Asset-local direction of the road-facing frontage.
    #[serde(default = "default_frontage_forward")]
    pub frontage_forward: [f32; 3],
    /// Retired (`PARCEL-12`): a document or draft that still holds the key is accepted and the
    /// export never writes it.
    #[serde(default)]
    pub min_zone_width_cells: Option<serde_json::Value>,
    /// Retired like `min_zone_width_cells`.
    #[serde(default)]
    pub min_zone_depth_cells: Option<serde_json::Value>,
    /// Retired like `min_zone_width_cells`.
    #[serde(default)]
    pub corner_side: Option<serde_json::Value>,
    /// The set of lot props the building takes beside its recipe's own (`PARCEL-92`).
    #[serde(default)]
    pub yard_set: Option<String>,
    /// Beds of the lot filled with rows of graves (`PARCEL-98`), as the manifest states them.
    #[serde(default)]
    pub grave_beds: Vec<crate::assets::asset::GraveBed>,
    /// The bed a log landing's stock stands on (`ECON-82`), as the manifest states it.
    #[serde(default)]
    pub pile_bed: Option<crate::assets::asset::PileBed>,
    /// The strip a truck called to a log landing stands on (`ECON-82`), as the manifest states it.
    #[serde(default)]
    pub pull_over: Option<crate::assets::asset::PullOver>,
    /// Development level (1 = lowest density / newest; higher = denser / upgraded).
    #[serde(default = "default_level", deserialize_with = "whole_number")]
    pub level: u8,
    /// Maximum number of households this building can house.
    #[serde(default, deserialize_with = "optional_whole_number")]
    pub household_capacity: Option<u32>,
    /// Direct worker capacity used only when no economy profile is selected.
    #[serde(default, deserialize_with = "optional_whole_number")]
    pub worker_capacity: Option<u32>,
    /// Target floor area per household in square meters.
    #[serde(default)]
    pub flat_size_m2: Option<f32>,
    /// Service class tag for civic buildings (e.g. `"fire_station"`).
    #[serde(default)]
    pub service_class: Option<String>,
    /// Reference to an authored economy profile selected from the current economy catalog.
    #[serde(default)]
    pub economy_profile: Option<String>,
    /// Whether the player places it and a private owner runs it (`ECON-66`); only `true` is
    /// written.
    #[serde(default)]
    pub private_business: Option<bool>,
    /// Optional resource id extracted by this explicit industry building.
    #[serde(default)]
    pub extractor_resource: Option<String>,
    /// Optional extraction area mode. Version one supports `"player_polygon"`.
    #[serde(default)]
    pub extractor_area_mode: Option<String>,
    /// Optional resource id grown by this explicit agricultural building.
    #[serde(default)]
    pub field_resource: Option<String>,
    /// Optional field area mode. Version one supports `"player_polygon"`.
    #[serde(default)]
    pub field_area_mode: Option<String>,
    /// Hedge a spawned building lines its yard with: `"clipped"`, or an old size name (`"low"`,
    /// `"medium"`, `"tall"`) for the same hedge. Absent or `"none"` exports no yard hedge.
    #[serde(default)]
    pub yard_hedge: Option<String>,
    /// Lot edges the yard hedge lines (`"front"`, `"back"`, `"left"`, `"right"`); all four when
    /// absent.
    #[serde(default)]
    pub yard_hedge_edges: Option<Vec<String>>,

    /// Building mesh parts. Each part owns its own LOD entries.
    #[serde(default)]
    pub mesh_parts: Vec<MeshPartParams>,
    /// Named anchor points (frontage, entrances, etc.).
    #[serde(default)]
    pub anchors: Vec<AnchorParams>,
    /// Authored visual yard surfaces.
    #[serde(default)]
    pub site_surfaces: Vec<SiteSurfaceParams>,
}

fn whole_number<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: TryFrom<u64> + TryFrom<i64>,
{
    crate::simulation::economy::definitions::deserialize_unsigned_from_number(
        deserializer,
        std::any::type_name::<T>(),
    )
}

fn optional_whole_number<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: TryFrom<u64> + TryFrom<i64>,
{
    Option::<serde_json::Value>::deserialize(deserializer)?
        .map(|value| whole_number(value).map_err(serde::de::Error::custom))
        .transpose()
}

fn default_version() -> String {
    "0.1.0".to_owned()
}
fn default_level() -> u8 {
    1
}

fn default_frontage_forward() -> [f32; 3] {
    [0.0, 0.0, 1.0]
}

fn default_part_scale() -> f32 {
    1.0
}

fn default_placement_mode() -> String {
    "zoned_private".to_owned()
}

// ── TOML generation ───────────────────────────────────────────────────────────

fn build_pack_toml(p: &ExportParams) -> String {
    crate::assets::pack::manifest_toml(
        &p.pack_id,
        &p.pack_name,
        &p.pack_version,
        &p.pack_author,
        &p.pack_license,
    )
}

fn build_asset_toml(p: &ExportParams) -> Result<String, String> {
    let mut out = String::new();
    out.push_str(&format!("asset_id = {}\n", toml_string(&p.asset_id)));
    out.push_str(&format!(
        "display_name = {}\n",
        toml_string(&p.display_name)
    ));
    if let Some(thumbnail) = &p.thumbnail {
        out.push_str(&format!("thumbnail = {}\n", toml_string(thumbnail)));
    }
    if let Some(icon) = &p.icon {
        out.push_str(&format!("icon = {}\n", toml_string(icon)));
    }

    if let Some(set) = &p.asset_set
        && !set.is_empty()
    {
        out.push_str(&format!("asset_set = {}\n", toml_string(set)));
    }

    if !p.tags.is_empty() {
        let tag_list = p
            .tags
            .iter()
            .map(|t| toml_string(t))
            .collect::<Vec<_>>()
            .join(", ");
        out.push_str(&format!("tags = [{tag_list}]\n"));
    }

    out.push('\n');

    match p.asset_class.as_str() {
        "building" => {
            out.push_str("[building]\n");
            out.push_str(&format!("window_brightness = {}\n", p.window_brightness));
            let placement_mode = p.placement_mode.trim();
            let zone = p.zone_type.as_deref().unwrap_or("residential");
            out.push_str(&format!("placement_mode = \"{placement_mode}\"\n"));
            if placement_mode == "zoned_private" {
                out.push_str(&format!("zone_type = {}\n", toml_string(zone)));
                let density = p.density.as_deref().unwrap_or("low");
                out.push_str(&format!("density = {}\n", toml_string(density)));
            }
            out.push_str(&format!("lot_width_cells = {}\n", p.lot_width_cells));
            out.push_str(&format!("lot_depth_cells = {}\n", p.lot_depth_cells));
            let [fx, fy, fz] = p.frontage_forward;
            out.push_str(&format!("frontage_forward = [{fx}, {fy}, {fz}]\n"));
            out.push_str(&format!("level = {}\n", p.level));
            // Export authored values, not effective runtime defaults. Hidden/dormant
            // fields may only be cleared by an explicit, confirmed editor command.
            if let Some(h) = p.household_capacity {
                out.push_str(&format!("household_capacity = {h}\n"));
            }
            // Not dormant under a profile: the bound profile supplies the workers and no type the
            // asset can hold with one reads its own number, so it is dropped (`TOOLS-38`).
            if let Some(w) = p.worker_capacity
                && non_empty_optional_string(&p.economy_profile).is_none()
            {
                out.push_str(&format!("worker_capacity = {w}\n"));
            }
            if let Some(f) = p.flat_size_m2 {
                out.push_str(&format!("flat_size_m2 = {f}\n"));
            }
            if let Some(sc) = &p.service_class
                && !sc.is_empty()
                && sc != "none"
            {
                out.push_str(&format!("service_class = {}\n", toml_string(sc)));
            }
            if let Some(ep) = &p.economy_profile
                && !ep.is_empty()
            {
                out.push_str(&format!("economy_profile = {}\n", toml_string(ep)));
            }
            if let Some(set) = non_empty_optional_string(&p.yard_set) {
                out.push_str(&format!("yard_set = {}\n", toml_string(set)));
            }
            if p.private_business == Some(true) {
                out.push_str("private_business = true\n");
            }
            if let Some(resource) = non_empty_optional_string(&p.extractor_resource) {
                let area_mode =
                    non_empty_optional_string(&p.extractor_area_mode).unwrap_or("player_polygon");
                out.push_str("\n[building.extractor]\n");
                out.push_str(&format!("resource = {}\n", toml_string(resource)));
                out.push_str(&format!("area_mode = {}\n", toml_string(area_mode)));
            }
            if let Some(resource) = non_empty_optional_string(&p.field_resource) {
                let area_mode =
                    non_empty_optional_string(&p.field_area_mode).unwrap_or("player_polygon");
                out.push_str("\n[building.field]\n");
                out.push_str(&format!("resource = {}\n", toml_string(resource)));
                out.push_str(&format!("area_mode = {}\n", toml_string(area_mode)));
            }
            if let Some(hedge) = p.yard_hedge.as_deref().and_then(YardHedgeKind::from_name) {
                out.push_str("\n[building.yard_hedge]\n");
                out.push_str(&format!("hedge = {}\n", toml_string(hedge.name())));
                if let Some(edges) = &p.yard_hedge_edges {
                    let edges: Vec<_> = LotEdge::ALL
                        .into_iter()
                        .filter(|edge| edges.iter().any(|name| name == edge.name()))
                        .map(|edge| toml_string(edge.name()))
                        .collect();
                    out.push_str(&format!("edges = [{}]\n", edges.join(", ")));
                }
            }
            for area in &p.site_surfaces {
                let Some(plants) = YardPlantKind::from_name(&area.material) else {
                    continue;
                };
                out.push_str("\n[[building.yard_planting]]\n");
                out.push_str(&format!("plants = {}\n", toml_string(plants.name())));
                if !area.name.is_empty() {
                    out.push_str(&format!("name = {}\n", toml_string(&area.name)));
                }
                out.push_str(&format!("vertices = {}\n", toml_polygon(&area.vertices)));
            }
            for bed in &p.grave_beds {
                let rows: Vec<_> = bed.rows.iter().map(|id| toml_string(id)).collect();
                let lines = match bed.lines {
                    GraveLines::X => "x",
                    GraveLines::Z => "z",
                };
                let ([x0, z0], [x1, z1]) = (bed.min, bed.max);
                out.push_str(&format!(
                    "\n[[building.grave_beds]]\nmin = [{x0}, {z0}]\nmax = [{x1}, {z1}]\nlines = \"{lines}\"\nrows = [{}]\n",
                    rows.join(", ")
                ));
                if bed.service_way_m != 0.0 {
                    out.push_str(&format!("service_way_m = {}\n", bed.service_way_m));
                }
            }
            if let Some(bed) = &p.pile_bed {
                let ([x0, z0], [x1, z1]) = (bed.min, bed.max);
                out.push_str(&format!(
                    "\n[building.pile_bed]\nmin = [{x0}, {z0}]\nmax = [{x1}, {z1}]\nstack = {}\nlow = {}\n",
                    toml_string(&bed.stack),
                    toml_string(&bed.low)
                ));
            }
            if let Some(strip) = &p.pull_over {
                let ([x0, z0], [x1, z1]) = (strip.min, strip.max);
                out.push_str(&format!(
                    "\n[building.pull_over]\nmin = [{x0}, {z0}]\nmax = [{x1}, {z1}]\n"
                ));
            }
        }
        other => {
            // Future: prop, vehicle. Return an error-shaped string that the caller detects.
            out.push_str(&format!("# unsupported asset_class: {other}\n"));
        }
    }

    for part in &p.mesh_parts {
        out.push_str("\n[[mesh_parts]]\n");
        out.push_str(&format!("name = {}\n", toml_string(&part.name)));
        let [x, y, z] = part.position;
        out.push_str(&format!("position = [{x}, {y}, {z}]\n"));
        let [rx, ry, rz] = part.rotation_degrees;
        out.push_str(&format!("rotation_degrees = [{rx}, {ry}, {rz}]\n"));
        out.push_str(&format!("scale = {}\n", part.scale));
        if let Some([px, py, pz]) = part.pivot_offset {
            out.push_str(&format!("pivot_offset = [{px}, {py}, {pz}]\n"));
        }
        if part.yard {
            out.push_str("yard = true\n");
        }
        if let Some(lamp) = part.lamp {
            out.push_str(&format!(
                "lamp = {{ height_m = {}, offset_m = {}, count = {} }}\n",
                lamp.height_m, lamp.offset_m, lamp.count
            ));
        }
        // One ring a line; only a part with a footprint carries the key (`BUILD-06`).
        if !part.footprint.is_empty() {
            out.push_str("footprint = [\n");
            for ring in &part.footprint {
                out.push_str(&format!("    {},\n", toml_polygon(ring)));
            }
            out.push_str("]\n");
        }
        for lod in &part.lods {
            out.push_str("\n[[mesh_parts.lods]]\n");
            out.push_str(&format!("file = {}\n", toml_string(&lod.file)));
            out.push_str(&format!("distance_min_m = {}\n", lod.distance_min_m));
            if let Some(max) = lod.distance_max_m {
                out.push_str(&format!("distance_max_m = {max}\n"));
            }
        }
        for passage in &part.passages {
            out.push_str("\n[[mesh_parts.passages]]\n");
            out.push_str(&format!("name = {}\n", toml_string(&passage.name)));
            let [x, y, z] = passage.position;
            out.push_str(&format!("position = [{x}, {y}, {z}]\n"));
            let [fx, fy, fz] = passage.forward;
            out.push_str(&format!("forward = [{fx}, {fy}, {fz}]\n"));
            out.push_str(&format!("width_m = {}\n", passage.width_m));
            out.push_str(&format!("length_m = {}\n", passage.length_m));
            out.push_str(&format!("clear_height_m = {}\n", passage.clear_height_m));
            out.push_str(&format!("through = {}\n", passage.through));
        }
        for chimney in &part.chimneys {
            out.push_str("\n[[mesh_parts.chimneys]]\n");
            out.push_str(&format!("name = {}\n", toml_string(&chimney.name)));
            let kind = match chimney.kind {
                ChimneyKind::Factory => "factory",
                ChimneyKind::House => "house",
                ChimneyKind::Vent => "vent",
            };
            out.push_str(&format!("kind = \"{kind}\"\n"));
            let [x, y, z] = chimney.top;
            out.push_str(&format!("top = [{x}, {y}, {z}]\n"));
            out.push_str(&format!("width_m = {}\n", chimney.width_m));
        }
    }

    for anchor in &p.anchors {
        out.push_str("\n[[anchors]]\n");
        out.push_str(&format!("type = {}\n", toml_string(&anchor.anchor_type)));
        if !anchor.name.is_empty() {
            out.push_str(&format!("name = {}\n", toml_string(&anchor.name)));
        }
        let [x, y, z] = anchor.position;
        out.push_str(&format!("position = [{x}, {y}, {z}]\n"));
        let [fx, fy, fz] = anchor.forward;
        out.push_str(&format!("forward = [{fx}, {fy}, {fz}]\n"));
        if let Some(width) = anchor.width_m {
            out.push_str(&format!("width_m = {width}\n"));
        }
        if let Some(length) = anchor.length_m {
            out.push_str(&format!("length_m = {length}\n"));
        }
        if let Some(vehicle_class) = &anchor.vehicle_class
            && !vehicle_class.is_empty()
        {
            out.push_str(&format!("vehicle_class = {}\n", toml_string(vehicle_class)));
        }
        // A loading bay's drive-through (`PARK-21`), written only when authored.
        if let Some(exit) = &anchor.exit
            && !exit.trim().is_empty()
        {
            out.push_str(&format!("exit = {}\n", toml_string(exit)));
        }
        for (key, route) in [("route_in", &anchor.route_in), ("route_out", &anchor.route_out)] {
            if !route.is_empty() {
                out.push_str(&format!("{key} = {}\n", toml_polygon(route)));
            }
        }
        if let Some(stand) = &anchor.stand
            && !stand.trim().is_empty()
        {
            out.push_str(&format!("stand = {}\n", toml_string(stand.trim())));
        }
        if !anchor.steps.is_empty() {
            out.push_str(&format!("steps = {}\n", toml_polygon(&anchor.steps)));
        }
    }

    for surface in &p.site_surfaces {
        if YardPlantKind::from_name(&surface.material).is_some() {
            continue;
        }
        out.push_str("\n[[site_surfaces]]\n");
        out.push_str(&format!("material = {}\n", toml_string(&surface.material)));
        if !surface.name.is_empty() {
            out.push_str(&format!("name = {}\n", toml_string(&surface.name)));
        }
        if let Some(edge) = non_empty_optional_string(&surface.edge) {
            out.push_str(&format!("edge = {}\n", toml_string(edge)));
        }
        if surface.setback {
            out.push_str("setback = true\n");
        }
        out.push_str(&format!("vertices = {}\n", toml_polygon(&surface.vertices)));
    }

    if let Some(appearance) = &p.appearance {
        // Serialize the nested contract through serde, retaining proper TOML escaping.
        let table = std::collections::BTreeMap::from([(
            "building",
            std::collections::BTreeMap::from([("appearance", appearance)]),
        )]);
        let encoded = toml::to_string(&table).map_err(|error| error.to_string())?;
        out.push('\n');
        out.push_str(&encoded);
    }
    if let Some(interior) = &p.interior {
        out.push_str(&format!("\n[windows]\ninterior = {}\n", toml_string(interior)));
    }
    Ok(out)
}

fn validate_against_builtin_zoning(params: &ExportParams) -> Result<(), String> {
    let registry = load_builtin_profile_registry()?;
    let zone_type = params.zone_type.as_deref().unwrap_or("residential");
    let density = params.density.as_deref().unwrap_or("low");
    let matches_any_profile = registry.profiles().iter().any(|profile| {
        profile.zone_type.as_str() == zone_type && profile.density.as_str() == density
    });
    if !matches_any_profile {
        return Err(format!(
            "unsupported zoned building legality '{} + {}' for the baseline shipped zoning profiles; office and mixed remain future extensions",
            zone_type, density
        ));
    }
    Ok(())
}

fn anchor_type_key(anchor_type: AnchorType) -> &'static str {
    match anchor_type {
        AnchorType::Entrance => "entrance",
        AnchorType::Driveway => "driveway",
        AnchorType::Parking => "parking",
        AnchorType::LoadingBay => "loading_bay",
        AnchorType::LoadingDoor => "loading_door",
        AnchorType::ServiceDoor => "service_door",
        AnchorType::Helipad => "helipad",
        AnchorType::AmbulanceBay => "ambulance_bay",
    }
}

fn site_surface_material_key(material: SiteSurfaceMaterial) -> &'static str {
    match material {
        SiteSurfaceMaterial::Asphalt | SiteSurfaceMaterial::LotAsphalt => "asphalt",
        SiteSurfaceMaterial::Concrete => "concrete",
        SiteSurfaceMaterial::Gravel => "gravel",
    }
}

fn parse_placement_mode(value: &str) -> Result<PlacementMode, String> {
    match value.trim() {
        "zoned_private" => Ok(PlacementMode::ZonedPrivate),
        "explicit" => Ok(PlacementMode::Explicit),
        _ => Err(format!("unsupported placement_mode '{}'", value.trim())),
    }
}

fn non_empty_optional_string(value: &Option<String>) -> Option<&str> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

fn non_none_service_class(value: &Option<String>) -> Option<&str> {
    non_empty_optional_string(value).filter(|value| *value != "none")
}

fn validate_service_class(service_class: &str) -> Result<(), String> {
    match service_class.trim() {
        "police" | "fire" | "healthcare" | "education" | "power" | "water" | "waste"
        | "transit" | "parks" | "government" | "cemetery" => Ok(()),
        other => Err(format!(
            "unsupported service_class '{}'; expected one of police, fire, healthcare, education, power, water, waste, transit, parks, government, cemetery",
            other
        )),
    }
}

fn expected_utility_service_for_class(service_class: &str) -> Option<&'static str> {
    match service_class.trim() {
        "power" => Some("power"),
        "water" => Some("water"),
        "waste" => Some("sewage"),
        _ => None,
    }
}

fn is_utility_service_class(service_class: &str) -> bool {
    expected_utility_service_for_class(service_class).is_some()
}

fn validate_utility_profile_matches_service(
    economy_profile: &str,
    service_class: &str,
) -> Result<(), String> {
    let Some(expected_service) = expected_utility_service_for_class(service_class) else {
        return Ok(());
    };
    let catalog = load_runtime_economy_catalog()
        .map_err(|err| format!("could not load economy catalog for utility validation: {err}"))?;
    let profile = catalog
        .all_profiles()
        .iter()
        .find(|profile| profile.id == economy_profile)
        .ok_or_else(|| {
            format!(
                "utility economy_profile '{economy_profile}' is missing from the runtime catalog"
            )
        })?;
    if !matches!(
        profile.kind,
        EconomyProfileRuntimeKind::UtilityProducer | EconomyProfileRuntimeKind::UtilityProcessor
    ) {
        return Err(format!(
            "utility economy_profile '{}' must be a utility producer or processor",
            economy_profile
        ));
    }
    if profile.utility_service.as_deref() != Some(expected_service) {
        return Err(format!(
            "utility economy_profile '{}' does not provide the '{}' service",
            economy_profile, expected_service
        ));
    }
    Ok(())
}

fn validate_extractor_profile_matches_resource(
    economy_profile: &str,
    resource_id: &str,
) -> Result<(), String> {
    let resource_id = resource_id.trim();
    if resource_id.is_empty() {
        return Err("extractor_resource must not be empty".to_owned());
    }
    let catalog = load_runtime_economy_catalog()
        .map_err(|err| format!("could not load economy catalog for extractor validation: {err}"))?;
    let profile = catalog
        .all_profiles()
        .iter()
        .find(|profile| profile.id == economy_profile)
        .ok_or_else(|| {
            format!(
                "extractor economy_profile '{economy_profile}' is missing from the runtime catalog"
            )
        })?;
    if profile.kind != EconomyProfileRuntimeKind::Extractor {
        return Err(format!(
            "extractor economy_profile '{}' must have kind = \"extractor\"",
            economy_profile
        ));
    }
    let Some(resource_runtime_id) = catalog.resource_runtime_id_for_id(resource_id) else {
        return Err(format!(
            "extractor resource '{}' is missing from the runtime catalog",
            resource_id
        ));
    };
    if profile.output_port(resource_runtime_id).is_none() {
        return Err(format!(
            "extractor economy_profile '{}' must output resource '{}'",
            economy_profile, resource_id
        ));
    }
    if profile.worker_capacity == 0 {
        return Err(format!(
            "extractor economy_profile '{}' must have worker_capacity > 0",
            economy_profile
        ));
    }
    Ok(())
}

fn validate_field_profile_matches_resource(
    economy_profile: &str,
    resource_id: &str,
) -> Result<(), String> {
    let resource_id = resource_id.trim();
    if resource_id.is_empty() {
        return Err("field_resource must not be empty".to_owned());
    }
    let catalog = load_runtime_economy_catalog()
        .map_err(|err| format!("could not load economy catalog for field validation: {err}"))?;
    let profile = catalog
        .all_profiles()
        .iter()
        .find(|profile| profile.id == economy_profile)
        .ok_or_else(|| {
            format!("field economy_profile '{economy_profile}' is missing from the runtime catalog")
        })?;
    if profile.kind != EconomyProfileRuntimeKind::FieldProducer {
        return Err(format!(
            "field economy_profile '{}' must have kind = \"field_producer\"",
            economy_profile
        ));
    }
    let Some(resource_runtime_id) = catalog.resource_runtime_id_for_id(resource_id) else {
        return Err(format!(
            "field resource '{}' is missing from the runtime catalog",
            resource_id
        ));
    };
    if profile.output_port(resource_runtime_id).is_none() {
        return Err(format!(
            "field economy_profile '{}' must output resource '{}'",
            economy_profile, resource_id
        ));
    }
    if profile.worker_capacity == 0 {
        return Err(format!(
            "field economy_profile '{}' must have worker_capacity > 0",
            economy_profile
        ));
    }
    Ok(())
}

// The cemetery's rule (`ECON-74`, `cemetery_rule`), the school's (`ECON-78`, `school_rule`) and the
// hospital's (`CIV-04`, `hospital_rule`) on an explicit building. O(catalog + anchors).
fn validate_city_service(
    params: &ExportParams,
    service_class: Option<&str>,
    economy_profile: Option<&str>,
) -> Result<(), String> {
    let profile = match economy_profile {
        Some(id) => (load_runtime_economy_catalog()?.profile_for_id(id))
            .filter(|profile| profile.runtime_supported)
            .map(|profile| (profile.kind, profile.worker_capacity)),
        None => None,
    };
    let bay = (params.anchors.iter()).any(|a| {
        a.anchor_type == anchor_type_key(AnchorType::LoadingBay)
            && is_hearse_bay(AnchorType::LoadingBay, a.vehicle_class.as_deref())
    });
    cemetery_rule(service_class, profile, !params.grave_beds.is_empty(), bay)
        .map_err(|fault| fault.message().to_owned())?;
    let kind = profile.map(|profile| profile.0);
    school_rule(service_class, kind).map_err(|fault| fault.message().to_owned())?;
    hospital_rule(service_class, kind).map_err(|fault| fault.message().to_owned())
}

fn validate_building_export_contract(params: &ExportParams) -> Result<(), String> {
    let placement_mode = parse_placement_mode(&params.placement_mode)?;
    let service_class = non_none_service_class(&params.service_class);
    let economy_profile = non_empty_optional_string(&params.economy_profile);
    let extractor_resource = non_empty_optional_string(&params.extractor_resource);
    let extractor_area_mode =
        non_empty_optional_string(&params.extractor_area_mode).unwrap_or("player_polygon");
    let field_resource = non_empty_optional_string(&params.field_resource);
    let field_area_mode =
        non_empty_optional_string(&params.field_area_mode).unwrap_or("player_polygon");
    for (resource, mode, name) in [
        (extractor_resource, &params.extractor_area_mode, "extractor"),
        (field_resource, &params.field_area_mode, "field"),
    ] {
        if resource.is_none() && non_empty_optional_string(mode).is_some() {
            return Err(format!("{name}_area_mode requires {name}_resource"));
        }
    }
    if let Some(service_class) = service_class {
        validate_service_class(service_class)?;
    }
    if extractor_resource.is_some() && extractor_area_mode != "player_polygon" {
        return Err(
            "extractor_area_mode must be \"player_polygon\" for extractor buildings".to_owned(),
        );
    }
    if field_resource.is_some() && field_area_mode != "player_polygon" {
        return Err("field_area_mode must be \"player_polygon\" for field buildings".to_owned());
    }
    if extractor_resource.is_some() && field_resource.is_some() {
        return Err("buildings cannot export both extractor and field metadata".to_owned());
    }
    if params.lot_width_cells == 0 || params.lot_depth_cells == 0 {
        return Err("lot_width_cells and lot_depth_cells must be > 0".to_owned());
    }
    if params.mesh_parts.is_empty() {
        return Err("building exports require at least one mesh part".to_owned());
    }

    match placement_mode {
        PlacementMode::ZonedPrivate => {
            let zone_type = non_empty_optional_string(&params.zone_type)
                .ok_or_else(|| "zoned_private buildings require zone_type".to_owned())?;
            let _density = non_empty_optional_string(&params.density)
                .ok_or_else(|| "zoned_private buildings require density".to_owned())?;
            if service_class.is_some() {
                return Err(
                    "zoned_private buildings must not export service_class; use explicit placement for service or utility assets"
                        .to_owned(),
                );
            }
            if extractor_resource.is_some() || field_resource.is_some() {
                return Err(
                    "zoned_private buildings must not export extractor or field metadata; use explicit placement for industry assets"
                        .to_owned(),
                );
            }
            validate_against_builtin_zoning(params)?;
            match zone_type {
                "residential" => {
                    if economy_profile.is_some() {
                        return Err("residential buildings must not export economy_profile".into());
                    }
                    if params.household_capacity.unwrap_or(0) == 0 {
                        return Err(
                            "residential zoned_private buildings require household_capacity"
                                .to_owned(),
                        );
                    }
                    if params.worker_capacity.unwrap_or(0) > 0 {
                        return Err(
                            "residential zoned_private buildings must not use worker_capacity"
                                .to_owned(),
                        );
                    }
                }
                "commercial" | "industrial" => {
                    // Without one it never spawns (`asset_placement_params`), and the profile
                    // supplies its workers.
                    let Some(id) = economy_profile else {
                        return Err(
                            "commercial and industrial zoned_private buildings require economy_profile"
                                .to_owned(),
                        );
                    };
                    let catalog = load_runtime_economy_catalog()?;
                    let data = serde_json::json!({
                        "asset_class": "building", "placement_mode": "zoned_private", "zone_type": zone_type,
                    });
                    if !catalog.profile_for_id(id).is_some_and(|profile| {
                        crate::assets::authoring::profile_matches(&data, profile, &catalog)
                    }) {
                        return Err(format!(
                            "economy_profile '{id}' is not an executable {zone_type} profile"
                        ));
                    }
                }
                other => {
                    return Err(format!(
                        "unsupported zoned_private zone_type '{}' for the baseline contract",
                        other
                    ));
                }
            }
        }
        PlacementMode::Explicit => {
            if non_empty_optional_string(&params.zone_type).is_some()
                || non_empty_optional_string(&params.density).is_some()
            {
                return Err("explicit buildings must not export zone_type or density".to_owned());
            }
            validate_city_service(params, service_class, economy_profile)?;
            let harvests_forest = match economy_profile {
                Some(id) => (load_runtime_economy_catalog()?.profile_for_id(id))
                    .is_some_and(|profile| profile.harvests_forest),
                None => false,
            };
            landing_rule(harvests_forest, params.pile_bed.is_some())?;
            if params.private_business == Some(true) {
                // The manifest's own validation refuses the key beside an extractor, a field, a
                // service class or an upgrade family.
                let Some(id) = economy_profile else {
                    return Err("placed industry requires economy_profile".to_owned());
                };
                let catalog = load_runtime_economy_catalog()?;
                if !(catalog.profile_for_id(id))
                    .is_some_and(|profile| profile.runtime_supported && profile.can_run_placed())
                {
                    return Err(format!(
                        "economy_profile '{id}' is not a processor with workers, inputs, outputs and both timing profiles"
                    ));
                }
            } else if economy_profile.is_some()
                && extractor_resource.is_none()
                && field_resource.is_none()
                && !service_class.is_some_and(is_utility_service_class)
                && !matches!(
                    service_class,
                    Some(CEMETERY_SERVICE_CLASS | EDUCATION_SERVICE_CLASS | HEALTHCARE_SERVICE_CLASS)
                )
            {
                return Err(
                    "economy_profile requires an extractor, farm, placed industry or utility building contract"
                        .into(),
                );
            }
            if let Some(service_class) = service_class
                && is_utility_service_class(service_class)
            {
                let Some(economy_profile) = economy_profile else {
                    return Err(
                        "explicit utility service buildings require economy_profile".to_owned()
                    );
                };
                validate_utility_profile_matches_service(economy_profile, service_class)?;
            }
            if let Some(resource_id) = extractor_resource {
                if service_class.is_some() {
                    return Err(
                        "extractor buildings must not export service_class; use the Industry toolbar"
                            .to_owned(),
                    );
                }
                let Some(economy_profile) = economy_profile else {
                    return Err("extractor buildings require economy_profile".to_owned());
                };
                validate_extractor_profile_matches_resource(economy_profile, resource_id)?;
            }
            if let Some(resource_id) = field_resource {
                if service_class.is_some() {
                    return Err(
                        "field buildings must not export service_class; use the Industry toolbar"
                            .to_owned(),
                    );
                }
                let Some(economy_profile) = economy_profile else {
                    return Err("field buildings require economy_profile".to_owned());
                };
                validate_field_profile_matches_resource(economy_profile, resource_id)?;
            }
        }
    }

    Ok(())
}

// ── Public helpers called from SimulationNode ─────────────────────────────────

/// Validate a draft's runtime metadata without writing files or requiring a live city.
/// Mesh dependency existence is checked separately by the editor's packaging service.
pub(crate) fn validate_asset_params_internal(params_json: &str) -> String {
    let params: ExportParams = match serde_json::from_str(params_json) {
        Ok(params) => params,
        Err(error) => return format!("JSON parse error: {error}"),
    };
    validated_tomls(&params).err().unwrap_or_default()
}

/// The validated `asset.toml` and `pack.toml` texts of a building export, or why it is refused.
pub fn validated_tomls(params: &ExportParams) -> Result<(String, String), String> {
    if params.asset_class != "building" {
        return Err(format!(
            "unsupported asset_class '{}' (building authoring only)",
            params.asset_class
        ));
    }
    validate_building_export_contract(params)?;
    let asset_toml = build_asset_toml(params)?;
    asset_toml
        .parse::<AssetManifest>()
        .map_err(|error| format!("validation error: {error}"))?;
    let pack_toml = build_pack_toml(params);
    PackManifest::from_str(&pack_toml)
        .map_err(|error| format!("pack validation error: {error}"))?;
    Ok((asset_toml, pack_toml))
}

/// Returns a JSON object describing the manifest for an already-registered asset,
/// suitable for repopulating the importer form. Returns `""` if not found.
pub fn get_asset_manifest_json_internal(
    registry: &crate::assets::AssetRegistry,
    qualified_id: &str,
) -> String {
    let Some(entry) = registry.get(qualified_id) else {
        debug_log!(
            "asset-editor",
            "get_asset_manifest_json: '{}' not found",
            qualified_id
        );
        return String::new();
    };
    debug_log!(
        "asset-editor",
        "get_asset_manifest_json: loading '{}'",
        qualified_id
    );
    let mut params = manifest_document(&entry.pack_id, &entry.manifest);
    crate::assets::asset::AssetWindows::of_asset(&entry.asset_dir).write_params(&mut params);
    serde_json::to_string(&params).unwrap_or_default()
}

/// The editor document's `params` for manifest `m` of pack `pack_id`: what the editor opens
/// (`get_asset_manifest_json`) and the asset command-line tool edits and checks. The manifest does
/// not hold `[windows]`: both add it (`AssetWindows::write_params`). O(manifest).
pub fn manifest_document(pack_id: &str, m: &AssetManifest) -> serde_json::Value {
    let mut obj = serde_json::json!({
        "pack_id": pack_id,
        "asset_id": m.asset_id,
        "display_name": m.display_name,
        "thumbnail": m.thumbnail,
        "icon": m.icon,
        "asset_set": m.asset_set,
        "tags": m.tags,
        "asset_class": m.class().map(|c| format!("{c:?}").to_lowercase()).unwrap_or_default(),
        "mesh_parts": m.mesh_parts.iter().map(|part| {
            let mut entry = serde_json::json!({
            "name": part.name,
            "position": part.position,
            "rotation_degrees": part.rotation_degrees,
            "scale": part.scale,
            "pivot_offset": part.pivot_offset,
            "lods": part.lods.iter().map(|l| serde_json::json!({
                "file": l.file,
                "distance_min_m": l.distance_min_m,
                "distance_max_m": l.distance_max_m,
            })).collect::<Vec<_>>(),
            });
            // Only a part with a footprint, a yard mark, a lamp or passages carries the key, so
            // other documents stay as they were.
            if part.yard {
                entry["yard"] = serde_json::json!(true);
            }
            if let Some(lamp) = part.lamp {
                entry["lamp"] = serde_json::json!(lamp);
            }
            if !part.footprint.is_empty() {
                entry["footprint"] = serde_json::json!(part.footprint);
            }
            if !part.passages.is_empty() {
                entry["passages"] = part.passages.iter().map(|p| serde_json::json!({
                    "name": p.name,
                    "position": p.position,
                    "forward": p.forward,
                    "width_m": p.width_m,
                    "length_m": p.length_m,
                    "clear_height_m": p.clear_height_m,
                    "through": p.through,
                })).collect();
            }
            if !part.chimneys.is_empty() {
                entry["chimneys"] = serde_json::json!(part.chimneys);
            }
            entry
        }).collect::<Vec<_>>(),
        "anchors": m.anchors.iter().map(|a| {
            let mut entry = serde_json::json!({
                "anchor_type": anchor_type_key(a.anchor_type),
                "name": a.name,
                "position": a.position,
                "forward": a.forward,
                "width_m": a.width_m,
                "length_m": a.length_m,
                "vehicle_class": a.vehicle_class.as_deref(),
            });
            // Only a loading bay with a drive-through carries the keys (`PARK-21`), so other
            // documents stay as they were.
            if let Some(exit) = &a.exit {
                entry["exit"] = serde_json::json!(exit);
            }
            for (key, route) in [("route_in", &a.route_in), ("route_out", &a.route_out)] {
                if !route.is_empty() {
                    entry[key] = serde_json::json!(route);
                }
            }
            // A bay a truck backs into says so (`PARK-23`); the default stand is left out.
            if a.backs_in() {
                entry["stand"] = serde_json::json!("tail_in");
            }
            if !a.steps.is_empty() {
                entry["steps"] = serde_json::json!(a.steps);
            }
            entry
        }).collect::<Vec<_>>(),
        "site_surfaces": m.site_surfaces.iter().map(|s| {
            let mut entry = serde_json::json!({
                "material": site_surface_material_key(s.material),
                "name": s.name,
                "vertices": s.vertices,
            });
            // Only an authored edge carries the key (`RENDER-83`), so other documents stay as
            // they were.
            if let Some(edge) = s.edge {
                entry["edge"] = serde_json::json!(edge.name());
            }
            // Likewise only a setback surface carries its mark (`BUILD-05`).
            if s.setback {
                entry["setback"] = serde_json::json!(true);
            }
            entry
        }).collect::<Vec<_>>(),
    });

    if let Some(b) = &m.building {
        obj["window_brightness"] = serde_json::json!(b.window_brightness);
        obj["appearance"] = serde_json::json!(b.appearance);
        obj["placement_mode"] = serde_json::json!(match b.placement_mode {
            PlacementMode::ZonedPrivate => "zoned_private",
            PlacementMode::Explicit => "explicit",
        });
        obj["zone_type"] = match b.zone_type {
            Some(zone_type) => serde_json::json!(format!("{:?}", zone_type).to_lowercase()),
            None => serde_json::Value::Null,
        };
        obj["density"] = match b.density_key() {
            Some(density) => serde_json::json!(density),
            None => serde_json::Value::Null,
        };
        obj["lot_width_cells"] = serde_json::json!(b.lot_width_cells);
        obj["lot_depth_cells"] = serde_json::json!(b.lot_depth_cells);
        obj["frontage_forward"] = serde_json::json!(m.building_frontage_forward());
        obj["level"] = serde_json::json!(b.level);
        obj["household_capacity"] = serde_json::json!(b.household_capacity);
        obj["flat_size_m2"] = serde_json::json!(b.flat_size_m2);
        obj["worker_capacity"] = serde_json::json!(b.worker_capacity);
        obj["service_class"] = serde_json::json!(b.service_class.as_deref().unwrap_or("none"));
        obj["economy_profile"] = serde_json::json!(b.economy_profile);
        // only a building that names a set carries the key, so other documents stay as they were
        if let Some(set) = &b.yard_set {
            obj["yard_set"] = serde_json::json!(set);
        }
        // only a cemetery carries the key (`PARCEL-98`)
        if !b.grave_beds.is_empty() {
            obj["grave_beds"] = serde_json::json!(b.grave_beds);
        }
        // only a log landing carries the key (`ECON-82`)
        if let Some(bed) = &b.pile_bed {
            obj["pile_bed"] = serde_json::json!(bed);
        }
        if let Some(strip) = &b.pull_over {
            obj["pull_over"] = serde_json::json!(strip);
        }
        // Only a placed business carries the key, so other documents stay as they were.
        if b.private_business {
            obj["private_business"] = serde_json::json!(true);
        }
        obj["extractor_resource"] = serde_json::json!(
            b.extractor
                .as_ref()
                .map(|extractor| extractor.resource.as_str())
        );
        obj["extractor_area_mode"] = serde_json::json!(
            b.extractor
                .as_ref()
                .map(|extractor| extractor.area_mode.as_str())
        );
        obj["field_resource"] =
            serde_json::json!(b.field.as_ref().map(|field| field.resource.as_str()));
        obj["field_area_mode"] =
            serde_json::json!(b.field.as_ref().map(|field| field.area_mode.as_str()));
        obj["yard_hedge"] = serde_json::json!(
            b.yard_hedge
                .as_ref()
                .map_or("none", |yard| yard.hedge.name())
        );
        // Planting areas go back among the surfaces, as the editor keeps them.
        if let Some(surfaces) = obj["site_surfaces"].as_array_mut() {
            surfaces.extend(b.yard_planting.iter().map(|area| {
                serde_json::json!({
                    "material": area.plants.name(),
                    "name": area.name,
                    "vertices": area.vertices,
                })
            }));
        }
        obj["yard_hedge_edges"] = serde_json::json!(b.yard_hedge.as_ref().map_or_else(
            || {
                LotEdge::ALL
                    .iter()
                    .map(|edge| edge.name())
                    .collect::<Vec<_>>()
            },
            |yard| yard.edges.iter().map(|edge| edge.name()).collect()
        ));
    }
    obj
}

// A `[[x, z], ...]` TOML array.
fn toml_polygon(vertices: &[[f32; 2]]) -> String {
    let points: Vec<_> = vertices
        .iter()
        .map(|[x, z]| format!("[{x}, {z}]"))
        .collect();
    format!("[{}]", points.join(", "))
}

/// Reads `<pack_dir>/pack.toml` and returns a JSON object with pack metadata,
/// or `""` if the file is missing or fails to parse.
pub fn get_pack_manifest_json_internal(pack_dir: &str) -> String {
    let path = Path::new(pack_dir).join("pack.toml");
    let toml_str = match std::fs::read_to_string(&path) {
        Ok(s) => s,
        Err(_) => {
            debug_log!(
                "asset-editor",
                "get_pack_manifest_json: no pack.toml at {}",
                path.display()
            );
            return String::new();
        }
    };
    let pack = match PackManifest::from_str(&toml_str) {
        Ok(p) => p,
        Err(e) => {
            debug_log!("asset-editor", "get_pack_manifest_json: parse error: {e}");
            return String::new();
        }
    };
    let obj = serde_json::json!({
        "pack_id":      pack.pack_id,
        "display_name": pack.display_name,
        "author":       pack.author,
        "version":      pack.version,
        "license":      pack.license,
    });
    serde_json::to_string(&obj).unwrap_or_default()
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn one_mesh_part_json() -> serde_json::Value {
        serde_json::json!([{
            "name": "main",
            "position": [0.0, 0.0, 0.0],
            "rotation_degrees": [0.0, 0.0, 0.0],
            "scale": 1.0,
            "lods": [{"file": "lod0.glb", "distance_min_m": 0.0}]
        }])
    }

    fn minimal_building_json(asset_id: &str) -> String {
        serde_json::json!({
            "pack_id": "test-pack",
            "pack_name": "Test Pack",
            "pack_author": "Tester",
            "asset_class": "building",
            "asset_id": asset_id,
            "display_name": "Test House",
            "placement_mode": "zoned_private",
            "zone_type": "residential",
            "density": "low",
            "lot_width_cells": 2,
            "lot_depth_cells": 2,
            "level": 1,
            "household_capacity": 6,
            "mesh_parts": one_mesh_part_json(),
            "anchors": [{
                "anchor_type": "entrance",
                "name": "main",
                "position": [0.0, 0.0, 2.0],
                "forward": [0.0, 0.0, 1.0]
            }]
        })
        .to_string()
    }

    #[test]
    fn godot_whole_number_json_is_lossless_but_fractions_and_overflow_fail() {
        let mut data: serde_json::Value =
            serde_json::from_str(&minimal_building_json("building.residential.numeric")).unwrap();
        for key in [
            "lot_width_cells",
            "lot_depth_cells",
            "level",
            "household_capacity",
        ] {
            data[key] = serde_json::json!(data[key].as_f64().unwrap());
        }
        assert!(validate_asset_params_internal(&data.to_string()).is_empty());
        data["household_capacity"] = serde_json::json!(1.5);
        assert!(validate_asset_params_internal(&data.to_string()).contains("whole number"));
        data["household_capacity"] = serde_json::json!(4294967296.0);
        assert!(validate_asset_params_internal(&data.to_string()).contains("range"));
        data["household_capacity"] = serde_json::Value::Null;
        let params: ExportParams = serde_json::from_value(data).unwrap();
        assert_eq!(params.household_capacity, None);
    }

    #[test]
    fn window_brightness_defaults_validates_and_round_trips() {
        let mut data: serde_json::Value =
            serde_json::from_str(&minimal_building_json("building.residential.windows")).unwrap();
        let params: ExportParams = serde_json::from_value(data.clone()).unwrap();
        assert_eq!(params.window_brightness, 3.0);
        for brightness in [0.0, 2.75, 10.0] {
            data["window_brightness"] = serde_json::json!(brightness);
            let params: ExportParams = serde_json::from_value(data.clone()).unwrap();
            let (toml, _) = validated_tomls(&params).unwrap();
            let manifest = AssetManifest::from_str(&toml).unwrap();
            assert_eq!(
                manifest.building.as_ref().unwrap().window_brightness,
                brightness
            );
            let mut registry = crate::assets::registry::AssetRegistry::new();
            registry.register("test-pack", manifest, String::new());
            let loaded: serde_json::Value =
                serde_json::from_str(&get_asset_manifest_json_internal(
                    &registry,
                    "test-pack:building.residential.windows",
                ))
                .unwrap();
            assert_eq!(loaded["window_brightness"], brightness);
        }
        for brightness in [-0.1, 10.1] {
            data["window_brightness"] = serde_json::json!(brightness);
            assert!(
                validate_asset_params_internal(&data.to_string()).contains("window_brightness")
            );
        }
    }

    #[test]
    fn the_word_behind_the_windows_round_trips_through_the_asset_folder() {
        let mut data: serde_json::Value =
            serde_json::from_str(&minimal_building_json("building.residential.windows")).unwrap();
        let plain: ExportParams = serde_json::from_value(data.clone()).unwrap();
        assert!(!validated_tomls(&plain).unwrap().0.contains("[windows]"));
        let folder = std::env::temp_dir().join(format!("metrum-windows-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for word in crate::assets::asset::windows::INTERIORS {
            data["interior"] = serde_json::json!(word);
            let params: ExportParams = serde_json::from_value(data.clone()).unwrap();
            let (toml, _) = validated_tomls(&params).unwrap();
            std::fs::write(folder.join("asset.toml"), &toml).unwrap();
            let mut registry = crate::assets::registry::AssetRegistry::new();
            registry.register(
                "test-pack",
                AssetManifest::from_str(&toml).unwrap(),
                folder.to_string_lossy().into_owned(),
            );
            let loaded: serde_json::Value =
                serde_json::from_str(&get_asset_manifest_json_internal(
                    &registry,
                    "test-pack:building.residential.windows",
                ))
                .unwrap();
            assert_eq!(loaded["interior"], word);
        }
        std::fs::remove_file(folder.join("asset.toml")).unwrap();
        std::fs::remove_dir(&folder).unwrap();
        data["interior"] = serde_json::json!("castle");
        assert!(validate_asset_params_internal(&data.to_string()).contains("'castle' is not known"));
    }

    // `BUILD-05`: a setback surface's mark exports, loads and opens again; an unmarked one
    // writes no key.
    #[test]
    fn a_setback_surface_mark_round_trips() {
        let mut data: serde_json::Value =
            serde_json::from_str(&minimal_building_json("building.residential.setback")).unwrap();
        // To the front line of the 2-cell-deep lot.
        let walk = [[-1.0, 0.0], [1.0, 0.0], [1.0, 10.0], [-1.0, 10.0]];
        let square = [[-2.0, -2.0], [2.0, -2.0], [2.0, 2.0], [-2.0, 2.0]];
        data["site_surfaces"] = serde_json::json!([
            {"material": "concrete", "setback": true, "vertices": walk},
            {"material": "asphalt", "vertices": square},
        ]);
        let params: ExportParams = serde_json::from_value(data).unwrap();
        let (toml, _) = validated_tomls(&params).unwrap();
        assert_eq!(toml.matches("setback = true").count(), 1, "{toml}");
        let manifest = AssetManifest::from_str(&toml).unwrap();
        let marks: Vec<_> = manifest.site_surfaces.iter().map(|s| s.setback).collect();
        assert_eq!(marks, [true, false]);
        let mut registry = crate::assets::registry::AssetRegistry::new();
        registry.register("test-pack", manifest, String::new());
        let loaded: serde_json::Value = serde_json::from_str(&get_asset_manifest_json_internal(
            &registry,
            "test-pack:building.residential.setback",
        ))
        .unwrap();
        assert_eq!(loaded["site_surfaces"][0]["setback"], true);
        assert!(loaded["site_surfaces"][1].get("setback").is_none());
    }

    // `RENDER-83`: an authored paving edge exports, loads and opens again; an absent one writes
    // no key and opens without one.
    #[test]
    fn a_site_surface_edge_round_trips() {
        let mut data: serde_json::Value =
            serde_json::from_str(&minimal_building_json("building.residential.edged")).unwrap();
        let square = [[-2.0, -2.0], [2.0, -2.0], [2.0, 2.0], [-2.0, 2.0]];
        data["site_surfaces"] = serde_json::json!([
            {"material": "asphalt", "edge": "flush", "vertices": square},
            {"material": "concrete", "vertices": square},
        ]);
        let params: ExportParams = serde_json::from_value(data).unwrap();
        let (toml, _) = validated_tomls(&params).unwrap();
        assert_eq!(toml.matches("edge = ").count(), 1, "{toml}");
        let manifest = AssetManifest::from_str(&toml).unwrap();
        let edges: Vec<_> = manifest.site_surfaces.iter().map(|s| s.edge).collect();
        assert_eq!(edges, [Some(crate::assets::SiteSurfaceEdge::Flush), None]);
        let mut registry = crate::assets::registry::AssetRegistry::new();
        registry.register("test-pack", manifest, String::new());
        let loaded: serde_json::Value = serde_json::from_str(&get_asset_manifest_json_internal(
            &registry,
            "test-pack:building.residential.edged",
        ))
        .unwrap();
        assert_eq!(loaded["site_surfaces"][0]["edge"], "flush");
        assert!(loaded["site_surfaces"][1].get("edge").is_none());
    }

    // The retired `y_m` paving height: a manifest an older editor wrote with it still loads, the
    // editor's load JSON leaves it out, and the export is that manifest without the key, byte
    // for byte; a draft saved before the removal, still sending it, exports the same.
    #[test]
    fn a_retired_site_surface_height_loads_and_exports_without_it() {
        let mut data: serde_json::Value =
            serde_json::from_str(&minimal_building_json("building.residential.raised")).unwrap();
        let square = [[-2.0, -2.0], [2.0, -2.0], [2.0, 2.0], [-2.0, 2.0]];
        data["site_surfaces"] =
            serde_json::json!([{"material": "asphalt", "name": "yard", "vertices": square}]);
        let params: ExportParams = serde_json::from_value(data.clone()).unwrap();
        let (toml, _) = validated_tomls(&params).unwrap();
        assert!(!toml.contains("y_m"), "{toml}");
        let old = toml.replace("name = \"yard\"\n", "name = \"yard\"\ny_m = 25.0\n");
        assert_ne!(old, toml);
        let mut registry = crate::assets::registry::AssetRegistry::new();
        registry.register("test-pack", AssetManifest::from_str(&old).unwrap(), String::new());
        let loaded: serde_json::Value = serde_json::from_str(&get_asset_manifest_json_internal(
            &registry,
            "test-pack:building.residential.raised",
        ))
        .unwrap();
        assert!(loaded["site_surfaces"][0].get("y_m").is_none(), "{loaded}");
        let mut again = data.clone();
        again["site_surfaces"] = loaded["site_surfaces"].clone();
        let again: ExportParams = serde_json::from_value(again).unwrap();
        assert_eq!(validated_tomls(&again).unwrap().0, toml);
        data["site_surfaces"][0]["y_m"] = serde_json::json!(25.0);
        let draft: ExportParams = serde_json::from_value(data).unwrap();
        assert_eq!(validated_tomls(&draft).unwrap().0, toml);
    }

    #[test]
    fn round_trip_keeps_the_menu_icon_and_refuses_a_bad_name() {
        let mut data: serde_json::Value =
            serde_json::from_str(&minimal_building_json("building.parking.lot")).unwrap();
        data["icon"] = serde_json::json!("parking_lot");
        let params: ExportParams = serde_json::from_value(data.clone()).unwrap();
        let (toml, _) = validated_tomls(&params).unwrap();
        let manifest = AssetManifest::from_str(&toml).unwrap();
        assert_eq!(manifest.icon.as_deref(), Some("parking_lot"));
        let mut registry = crate::assets::registry::AssetRegistry::new();
        registry.register("test-pack", manifest, String::new());
        let loaded: serde_json::Value = serde_json::from_str(&get_asset_manifest_json_internal(
            &registry,
            "test-pack:building.parking.lot",
        ))
        .unwrap();
        assert_eq!(loaded["icon"], "parking_lot");
        data["icon"] = serde_json::json!("../lot.svg");
        assert!(validate_asset_params_internal(&data.to_string()).contains("icon"));
    }

    // A passage survives the editor's load JSON, its export and the manifest parse (`PARK-19`),
    // and a bad one is a validation issue, not a silent drop.
    #[test]
    fn round_trip_keeps_passages_and_refuses_a_bad_one() {
        let mut data: serde_json::Value =
            serde_json::from_str(&minimal_building_json("building.industrial.yard")).unwrap();
        let lane = serde_json::json!({"name": "lane", "position": [-1.9, 0.0, 8.125],
            "forward": [0.0, 0.0, -1.0], "width_m": 5.0, "length_m": 16.25,
            "clear_height_m": 4.6, "through": true});
        data["mesh_parts"][0]["passages"] = serde_json::json!([lane]);
        let params: ExportParams = serde_json::from_value(data.clone()).unwrap();
        let (toml, _) = validated_tomls(&params).unwrap();
        let manifest = AssetManifest::from_str(&toml).unwrap();
        let passage = &manifest.mesh_parts[0].passages[0];
        assert_eq!(
            (passage.position, passage.length_m, passage.through),
            ([-1.9, 0.0, 8.125], 16.25, true)
        );
        let mut registry = crate::assets::registry::AssetRegistry::new();
        registry.register("test-pack", manifest, String::new());
        let loaded: serde_json::Value = serde_json::from_str(&get_asset_manifest_json_internal(
            &registry,
            "test-pack:building.industrial.yard",
        ))
        .unwrap();
        assert_eq!(loaded["mesh_parts"][0]["passages"][0]["name"], lane["name"]);
        // Loaded as the editor loads it and exported again, the TOML is the same.
        let mut again = data.clone();
        again["mesh_parts"] = loaded["mesh_parts"].clone();
        let again: ExportParams = serde_json::from_value(again).unwrap();
        assert_eq!(validated_tomls(&again).unwrap().0, toml);
        data["mesh_parts"][0]["passages"][0]["forward"] = serde_json::json!([0.6, 0.0, 0.8]);
        assert!(validate_asset_params_internal(&data.to_string()).contains("lot axis"));
    }

    // As passages: chimneys go to the TOML, come back in the editor's load JSON and export the
    // same again (`CIV-07`); a part without them writes nothing.
    #[test]
    fn round_trip_keeps_chimneys_and_writes_none_without_them() {
        let mut data: serde_json::Value =
            serde_json::from_str(&minimal_building_json("building.industrial.stack")).unwrap();
        let params: ExportParams = serde_json::from_value(data.clone()).unwrap();
        assert!(!validated_tomls(&params).unwrap().0.contains("chimneys"));
        data["mesh_parts"][0]["chimneys"] = serde_json::json!([
            {"name": "ridge", "kind": "house", "top": [0.9, 9.5625, -0.4], "width_m": 0.26}
        ]);
        let params: ExportParams = serde_json::from_value(data.clone()).unwrap();
        let (toml, _) = validated_tomls(&params).unwrap();
        let manifest = AssetManifest::from_str(&toml).unwrap();
        assert_eq!(manifest.mesh_parts[0].chimneys, params.mesh_parts[0].chimneys);
        let mut registry = crate::assets::registry::AssetRegistry::new();
        registry.register("test-pack", manifest, String::new());
        let loaded: serde_json::Value = serde_json::from_str(&get_asset_manifest_json_internal(
            &registry,
            "test-pack:building.industrial.stack",
        ))
        .unwrap();
        let mut again = data.clone();
        again["mesh_parts"] = loaded["mesh_parts"].clone();
        let again: ExportParams = serde_json::from_value(again).unwrap();
        assert_eq!(validated_tomls(&again).unwrap().0, toml);
        data["mesh_parts"][0]["chimneys"][0]["width_m"] = serde_json::json!(0.0);
        assert!(validate_asset_params_internal(&data.to_string()).contains("width_m"));
    }

    // `PARK-21`: a loading bay's exit and waypoints go to the TOML, come back in the editor's
    // load JSON, export the same again, and a route without its exit is a validation issue.
    #[test]
    fn round_trip_keeps_a_loading_bays_drive_through() {
        let mut data: serde_json::Value =
            serde_json::from_str(&minimal_building_json("building.industrial.drive")).unwrap();
        data["anchors"].as_array_mut().unwrap().extend([
            serde_json::json!({"anchor_type": "driveway", "name": "out", "position": [5.0, 0.0, 10.0],
                "forward": [0.0, 0.0, -1.0], "width_m": 6.0, "vehicle_class": "freight"}),
            serde_json::json!({"anchor_type": "loading_bay", "name": "bay", "position": [-5.0, 0.0, 4.0],
                "forward": [0.0, 0.0, -1.0], "width_m": 3.5, "length_m": 8.0, "vehicle_class": "freight",
                "exit": "out", "route_in": [[-5.0, 6.5]], "route_out": [[-5.0, -8.0], [5.0, -8.0]]}),
        ]);
        let params: ExportParams = serde_json::from_value(data.clone()).unwrap();
        let (toml, _) = validated_tomls(&params).unwrap();
        assert!(toml.contains("exit = \"out\"\nroute_in = [[-5, 6.5]]\nroute_out = [[-5, -8], [5, -8]]\n"), "{toml}");
        let manifest = AssetManifest::from_str(&toml).unwrap();
        let bay = &manifest.anchors[2];
        assert_eq!((bay.exit.as_deref(), bay.route_out.len()), (Some("out"), 2));
        let mut registry = crate::assets::registry::AssetRegistry::new();
        registry.register("test-pack", manifest, String::new());
        let loaded: serde_json::Value = serde_json::from_str(&get_asset_manifest_json_internal(
            &registry,
            "test-pack:building.industrial.drive",
        ))
        .unwrap();
        assert_eq!(loaded["anchors"][2]["route_in"], data["anchors"][2]["route_in"]);
        assert!(loaded["anchors"][1].get("exit").is_none(), "a Driveway carries no route keys");
        let mut again = data.clone();
        again["anchors"] = loaded["anchors"].clone();
        let again: ExportParams = serde_json::from_value(again).unwrap();
        assert_eq!(validated_tomls(&again).unwrap().0, toml);
        data["anchors"][2].as_object_mut().unwrap().remove("exit");
        assert!(validate_asset_params_internal(&data.to_string()).contains("route_out without an exit"));
    }

    // `PARCEL-13` round P13f: a dwelling's entrance and a loading door go to the TOML, come back
    // in the editor's load JSON and export the same again; the main entrance is still the one.
    #[test]
    fn round_trip_keeps_dwelling_entrances_and_loading_doors() {
        let mut data: serde_json::Value =
            serde_json::from_str(&minimal_building_json("building.residential.doors")).unwrap();
        data["anchors"].as_array_mut().unwrap().extend([
            serde_json::json!({"anchor_type": "entrance", "name": "unit_2", "position": [4.0, 0.0, 2.0],
                "forward": [0.0, 0.0, 1.0]}),
            serde_json::json!({"anchor_type": "loading_door", "name": "goods", "position": [-5.0, 0.0, 0.0],
                "forward": [-1.0, 0.0, 0.0], "width_m": 3.2}),
        ]);
        let params: ExportParams = serde_json::from_value(data.clone()).unwrap();
        let (toml, _) = validated_tomls(&params).unwrap();
        assert!(toml.contains("type = \"loading_door\"\nname = \"goods\"\nposition = [-5, 0, 0]\nforward = [-1, 0, 0]\nwidth_m = 3.2\n"), "{toml}");
        let manifest = AssetManifest::from_str(&toml).unwrap();
        assert_eq!(manifest.entrances().count(), 2);
        let main = crate::simulation::buildings::allocator::main_entrance_anchor(&manifest.anchors);
        assert_eq!(main.map(|a| a.position), Some([0.0, 0.0, 2.0]));
        assert_eq!(manifest.anchors[2].anchor_type, AnchorType::LoadingDoor);
        let mut registry = crate::assets::registry::AssetRegistry::new();
        registry.register("test-pack", manifest, String::new());
        let loaded: serde_json::Value = serde_json::from_str(&get_asset_manifest_json_internal(
            &registry,
            "test-pack:building.residential.doors",
        ))
        .unwrap();
        assert_eq!(loaded["anchors"][2]["anchor_type"], "loading_door");
        let mut again = data.clone();
        again["anchors"] = loaded["anchors"].clone();
        let again: ExportParams = serde_json::from_value(again).unwrap();
        assert_eq!(validated_tomls(&again).unwrap().0, toml);
        // A seventh entrance on six households, and a loading door narrower than a truck.
        let mut seven = data.clone();
        for k in 0..6 {
            seven["anchors"].as_array_mut().unwrap().push(serde_json::json!({"anchor_type": "entrance",
                "name": format!("u{k}"), "position": [0.0, 0.0, 1.0], "forward": [0.0, 0.0, 1.0]}));
        }
        assert!(validate_asset_params_internal(&seven.to_string()).contains("at most one a dwelling"));
        data["anchors"][2]["width_m"] = serde_json::json!(2.0);
        assert!(validate_asset_params_internal(&data.to_string()).contains("a loading door needs a width"));
        data["household_capacity"] = serde_json::json!(1);
        assert!(validate_asset_params_internal(&data.to_string()).contains("several dwellings"));
    }

    // `PARK-23`: a loading bay a truck backs into goes to the TOML as `stand = "tail_in"`, comes
    // back in the editor's load JSON and exports the same again; an unknown stand, a stand on
    // another anchor and a backed-into bay with an exit are validation issues.
    #[test]
    fn round_trip_keeps_a_loading_bays_stand() {
        let mut data: serde_json::Value =
            serde_json::from_str(&minimal_building_json("building.industrial.door")).unwrap();
        data["anchors"].as_array_mut().unwrap().push(serde_json::json!({
            "anchor_type": "loading_bay", "name": "door", "position": [-5.0, 0.0, 4.0],
            "forward": [0.0, 0.0, -1.0], "width_m": 3.5, "length_m": 8.0,
            "vehicle_class": "freight", "stand": "tail_in"}));
        let params: ExportParams = serde_json::from_value(data.clone()).unwrap();
        let (toml, _) = validated_tomls(&params).unwrap();
        assert!(toml.contains("vehicle_class = \"freight\"\nstand = \"tail_in\"\n"), "{toml}");
        let manifest = AssetManifest::from_str(&toml).unwrap();
        assert!(manifest.anchors[1].backs_in());
        assert!(!manifest.anchors[0].backs_in());
        let mut registry = crate::assets::registry::AssetRegistry::new();
        registry.register("test-pack", manifest, String::new());
        let loaded: serde_json::Value = serde_json::from_str(&get_asset_manifest_json_internal(
            &registry,
            "test-pack:building.industrial.door",
        ))
        .unwrap();
        assert_eq!(loaded["anchors"][1]["stand"], "tail_in");
        assert!(loaded["anchors"][0].get("stand").is_none(), "only a bay backed into says so");
        let mut again = data.clone();
        again["anchors"] = loaded["anchors"].clone();
        let again: ExportParams = serde_json::from_value(again).unwrap();
        assert_eq!(validated_tomls(&again).unwrap().0, toml);
        let issue = |edit: &dyn Fn(&mut serde_json::Value)| {
            let mut data = data.clone();
            edit(&mut data);
            validate_asset_params_internal(&data.to_string())
        };
        assert!(issue(&|d| d["anchors"][1]["stand"] = "sideways".into()).contains("unknown variant `sideways`"));
        assert!(issue(&|d| d["anchors"][0]["stand"] = "nose_in".into()).contains("only a loading_bay"));
        let exit = issue(&|d| {
            d["anchors"][1]["exit"] = "door".into();
        });
        assert!(exit.contains("leaves it forward the way it came in"), "{exit}");
    }

    // `PARCEL-12` decisions 3 and 6: a manifest that still declares the retired keys
    // (`corner_side`, `min_zone_*_cells`, an entrance's `street`) loads, opens in the editor
    // without them, and its export does not write them.
    #[test]
    fn an_old_manifest_opens_and_exports_without_the_retired_keys() {
        let plain: ExportParams =
            serde_json::from_str(&minimal_building_json("building.residential.old")).unwrap();
        let (toml, _) = validated_tomls(&plain).unwrap();
        let old = toml
            .replace(
                "level = 1\n",
                "level = 1\ncorner_side = \"right\"\nmin_zone_width_cells = 2\nmin_zone_depth_cells = 3\n",
            )
            .replace("\nforward = [0, 0, 1]\n", "\nforward = [0, 0, 1]\nstreet = \"side\"\n");
        assert!(old.contains("corner_side") && old.contains("street ="), "{old}");
        let mut registry = crate::assets::registry::AssetRegistry::new();
        registry.register("test-pack", AssetManifest::from_str(&old).unwrap(), String::new());
        let opened: serde_json::Value = serde_json::from_str(&get_asset_manifest_json_internal(
            &registry,
            "test-pack:building.residential.old",
        ))
        .unwrap();
        assert!(opened.get("corner_side").is_none() && opened.get("min_zone_width_cells").is_none());
        assert!(opened["anchors"][0].get("street").is_none());
        let mut again: serde_json::Value =
            serde_json::from_str(&minimal_building_json("building.residential.old")).unwrap();
        again["anchors"] = opened["anchors"].clone();
        let again: ExportParams = serde_json::from_value(again).unwrap();
        let exported = validated_tomls(&again).unwrap().0;
        assert!(
            !exported.contains("corner_side")
                && !exported.contains("min_zone_")
                && !exported.contains("street ="),
            "{exported}"
        );
        // A document or draft that still holds the keys is accepted and exports without them.
        let mut held: serde_json::Value =
            serde_json::from_str(&minimal_building_json("building.residential.old")).unwrap();
        held["corner_side"] = "right".into();
        held["min_zone_width_cells"] = serde_json::Value::Null;
        held["anchors"][0]["street"] = "side".into();
        let held: ExportParams = serde_json::from_value(held).unwrap();
        assert_eq!(validated_tomls(&held).unwrap().0, toml);
    }

    // `PARK-26`: a parking spot's own route goes to the TOML as `route_in`, comes back in the
    // editor's load JSON and exports byte for byte the same; a way out, an exit or a stand on a
    // parking spot is a validation issue.
    #[test]
    fn round_trip_keeps_a_parking_spots_own_route() {
        let mut data: serde_json::Value =
            serde_json::from_str(&minimal_building_json("building.residential.own_route")).unwrap();
        data["anchors"].as_array_mut().unwrap().push(serde_json::json!({
            "anchor_type": "parking", "name": "spot", "position": [-5.0, 0.0, 4.0],
            "forward": [0.0, 0.0, -1.0], "width_m": 2.5, "length_m": 5.0,
            "vehicle_class": "car", "route_in": [[-10.75, 11.5], [-5.0, 6.55]]}));
        let params: ExportParams = serde_json::from_value(data.clone()).unwrap();
        let (toml, _) = validated_tomls(&params).unwrap();
        assert!(toml.contains("vehicle_class = \"car\"\nroute_in = [[-10.75, 11.5], [-5, 6.55]]\n"), "{toml}");
        let manifest = AssetManifest::from_str(&toml).unwrap();
        assert_eq!(manifest.anchors[1].route_in, vec![[-10.75, 11.5], [-5.0, 6.55]]);
        let mut registry = crate::assets::registry::AssetRegistry::new();
        registry.register("test-pack", manifest, String::new());
        let loaded: serde_json::Value = serde_json::from_str(&get_asset_manifest_json_internal(
            &registry,
            "test-pack:building.residential.own_route",
        ))
        .unwrap();
        // The load JSON holds the f32 the manifest stores; the TOML writes it back the same.
        assert_eq!(loaded["anchors"][1]["route_in"][1][1].as_f64().map(|v| v as f32), Some(6.55));
        assert!(loaded["anchors"][0].get("route_in").is_none(), "only the spot carries a route");
        let mut again = data.clone();
        again["anchors"] = loaded["anchors"].clone();
        let again: ExportParams = serde_json::from_value(again).unwrap();
        assert_eq!(validated_tomls(&again).unwrap().0, toml);
        let issue = |key: &str, value: serde_json::Value| {
            let mut data = data.clone();
            data["anchors"][1][key] = value;
            validate_asset_params_internal(&data.to_string())
        };
        assert!(issue("route_out", serde_json::json!([[0.0, 0.0]])).contains("a car leaves its spot along its route_in"));
        assert!(issue("exit", serde_json::json!("gate")).contains("a car leaves its spot along its route_in"));
        assert!(issue("stand", serde_json::json!("tail_in")).contains("only a loading_bay"));
    }

    #[test]
    fn round_trip_preserves_thumbnail_small_pivot_and_precise_area() {
        let mut data: serde_json::Value =
            serde_json::from_str(&minimal_building_json("building.residential.precise")).unwrap();
        data["thumbnail"] = serde_json::json!("preview.png");
        data["appearance"] = serde_json::json!({
            "default_scheme": "red", "spawn": "random_scheme",
            "schemes": [{"id": "red", "name": "Red", "overrides": [{
                "part": "main", "materials": ["walls"], "albedo": "red.png"
            }]}]
        });
        data["flat_size_m2"] = serde_json::json!(60.125);
        data["mesh_parts"][0]["pivot_offset"] = serde_json::json!([0.00001, 0.0, 0.0]);
        let params: ExportParams = serde_json::from_value(data).unwrap();
        let (toml, _) = validated_tomls(&params).unwrap();
        let manifest = AssetManifest::from_str(&toml).unwrap();
        assert_eq!(
            manifest.building.as_ref().unwrap().appearance,
            params.appearance
        );
        assert_eq!(manifest.thumbnail.as_deref(), Some("preview.png"));
        assert_eq!(
            manifest.building.as_ref().unwrap().flat_size_m2,
            Some(60.125)
        );
        assert_eq!(
            manifest.mesh_parts[0].pivot_offset,
            Some([0.00001, 0.0, 0.0])
        );
        let mut registry = crate::assets::registry::AssetRegistry::new();
        registry.register("test-pack", manifest, String::new());
        let loaded: serde_json::Value = serde_json::from_str(&get_asset_manifest_json_internal(
            &registry,
            "test-pack:building.residential.precise",
        ))
        .unwrap();
        assert_eq!(loaded["thumbnail"], "preview.png");
        assert_eq!(loaded["flat_size_m2"], 60.125);
    }

    #[test]
    fn preflight_uses_export_validation_without_writing() {
        let source = minimal_building_json("building.residential.preflight");
        assert!(validate_asset_params_internal(&source).is_empty());
        let mut invalid: serde_json::Value = serde_json::from_str(&source).unwrap();
        invalid["anchors"] = serde_json::json!([]);
        assert!(validate_asset_params_internal(&invalid.to_string()).contains("entrance"));
    }

    #[test]
    fn export_rejects_unknown_placement_and_orphaned_area_metadata() {
        let source: serde_json::Value =
            serde_json::from_str(&minimal_building_json("building.residential.strict")).unwrap();
        for mode in ["", "future_placement", "zoned_prvate"] {
            let mut data = source.clone();
            data["placement_mode"] = serde_json::json!(mode);
            assert!(validate_asset_params_internal(&data.to_string()).contains("placement_mode"));
        }
        for kind in ["extractor", "field"] {
            let mut data = source.clone();
            data[format!("{kind}_area_mode")] = serde_json::json!("player_polygon");
            assert!(
                validate_asset_params_internal(&data.to_string())
                    .contains(&format!("{kind}_area_mode requires {kind}_resource"))
            );
        }
    }

    #[test]
    fn export_preserves_dormant_anchor_dimensions() {
        let mut data: serde_json::Value =
            serde_json::from_str(&minimal_building_json("building.residential.dimensions"))
                .unwrap();
        data["anchors"][0]["width_m"] = serde_json::json!(0.0);
        data["anchors"][0]["length_m"] = serde_json::json!(-1.0);
        let params: ExportParams = serde_json::from_value(data).unwrap();
        let (toml, _) = validated_tomls(&params).unwrap();
        let manifest = AssetManifest::from_str(&toml).unwrap();
        assert_eq!(manifest.anchors[0].width_m, Some(0.0));
        assert_eq!(manifest.anchors[0].length_m, Some(-1.0));
    }

    #[test]
    fn publication_rejects_profiles_hidden_by_authoring_type() {
        let mut data: serde_json::Value =
            serde_json::from_str(&minimal_building_json("building.residential.profile")).unwrap();
        data["economy_profile"] = serde_json::json!("grocery_basic");
        assert!(validate_asset_params_internal(&data.to_string()).contains("economy_profile"));
        data["placement_mode"] = serde_json::json!("explicit");
        data["zone_type"] = serde_json::Value::Null;
        data["density"] = serde_json::Value::Null;
        for service in [None, Some("police")] {
            data["service_class"] = serde_json::json!(service);
            assert!(validate_asset_params_internal(&data.to_string()).contains("economy_profile"));
        }
    }

    // `CIV-04`: the class healthcare and a hospital's profile are exported together only.
    #[test]
    fn export_takes_a_hospital_only_with_a_hospital_profile() {
        let mut data: serde_json::Value =
            serde_json::from_str(&minimal_building_json("building.healthcare.hospital")).unwrap();
        data["placement_mode"] = serde_json::json!("explicit");
        for key in ["zone_type", "density", "household_capacity"] {
            data[key] = serde_json::Value::Null;
        }
        let no_profile = "a hospital needs an economy profile of the kind hospital";
        for (service, profile, says) in [
            ("healthcare", None, no_profile),
            ("healthcare", Some("water_plant_basic"), no_profile),
            ("parks", Some("hospital_city"), "a hospital profile needs service_class healthcare"),
            ("healthcare", Some("hospital_city"), ""),
        ] {
            data["service_class"] = serde_json::json!(service);
            data["economy_profile"] = serde_json::json!(profile);
            assert_eq!(validate_asset_params_internal(&data.to_string()), says, "{service} {profile:?}");
        }
    }

    #[test]
    fn commercial_export_rejects_extraction_profiles() {
        let mut data: serde_json::Value =
            serde_json::from_str(&minimal_building_json("building.commercial.shop")).unwrap();
        data["zone_type"] = serde_json::json!("commercial");
        data["household_capacity"] = serde_json::Value::Null;
        data["economy_profile"] = serde_json::json!("coal_mine_basic");
        assert!(
            validate_asset_params_internal(&data.to_string())
                .contains("not an executable commercial profile")
        );
        data["economy_profile"] = serde_json::json!("grocery_basic");
        assert!(validate_asset_params_internal(&data.to_string()).is_empty());
    }

    #[test]
    fn export_writes_frontage_forward_separately_from_entrance_forward() {
        let json = serde_json::json!({
            "pack_id": "test-pack",
            "pack_name": "Test Pack",
            "pack_author": "Tester",
            "asset_class": "building",
            "asset_id": "building.residential.frontage_split",
            "display_name": "Frontage Split",
            "placement_mode": "zoned_private",
            "zone_type": "residential",
            "density": "low",
            "lot_width_cells": 2,
            "lot_depth_cells": 2,
            "frontage_forward": [1.0, 0.0, 0.0],
            "level": 1,
            "household_capacity": 6,
            "mesh_parts": one_mesh_part_json(),
            "anchors": [{
                "anchor_type": "entrance",
                "name": "main",
                "position": [0.0, 0.0, 2.0],
                "forward": [0.0, 0.0, -1.0]
            }]
        })
        .to_string();

        let result = validate_asset_params_internal(&json);
        assert!(result.is_empty(), "expected success, got: {result}");

        let asset_toml = validated_tomls(&serde_json::from_str(&json).unwrap())
            .unwrap()
            .0;
        assert!(asset_toml.contains("frontage_forward = [1, 0, 0]"));
        assert!(asset_toml.contains("forward = [0, 0, -1]"));
    }

    #[test]
    fn a_yard_hedge_exports_and_reads_back_with_its_edges() {
        let mut data: serde_json::Value =
            serde_json::from_str(&minimal_building_json("building.residential.hedged")).unwrap();
        data["yard_hedge"] = serde_json::json!("medium");
        data["yard_hedge_edges"] = serde_json::json!(["left", "front"]);
        let params: ExportParams = serde_json::from_value(data.clone()).unwrap();
        let manifest = AssetManifest::from_str(&build_asset_toml(&params).unwrap()).unwrap();
        let yard = manifest
            .building
            .as_ref()
            .unwrap()
            .yard_hedge
            .clone()
            .unwrap();
        assert_eq!(yard.hedge, YardHedgeKind::Clipped);
        // Written in manifest order, whatever order the editor listed them in.
        assert_eq!(yard.edges, vec![LotEdge::Front, LotEdge::Left]);
        // "none" exports no hedge at all.
        data["yard_hedge"] = serde_json::json!("none");
        let params: ExportParams = serde_json::from_value(data).unwrap();
        let manifest = AssetManifest::from_str(&build_asset_toml(&params).unwrap()).unwrap();
        assert!(manifest.building.unwrap().yard_hedge.is_none());
    }

    #[test]
    fn a_yard_part_and_a_yard_set_export_only_when_set() {
        let mut data: serde_json::Value =
            serde_json::from_str(&minimal_building_json("building.commercial.marked")).unwrap();
        let toml = |data: &serde_json::Value| {
            build_asset_toml(&serde_json::from_value(data.clone()).unwrap()).unwrap()
        };
        let plain = toml(&data);
        assert!(!plain.contains("yard = true") && !plain.contains("yard_set"));
        data["yard_set"] = serde_json::json!("grocery");
        data["mesh_parts"][0]["yard"] = serde_json::json!(true);
        let manifest = AssetManifest::from_str(&toml(&data)).unwrap();
        assert!(manifest.mesh_parts[0].yard);
        assert_eq!(manifest.building.unwrap().yard_set.as_deref(), Some("grocery"));
    }

    /// `PARCEL-101`: a yard part's lamp goes through the document and the export and comes back; a
    /// lamp on a part that is no yard prop, or one a yard prop may not state, is refused.
    #[test]
    fn a_yard_parts_lamp_exports_validates_and_reads_back() {
        let mut data: serde_json::Value =
            serde_json::from_str(&minimal_building_json("building.commercial.lit")).unwrap();
        let toml = |data: &serde_json::Value| {
            build_asset_toml(&serde_json::from_value(data.clone()).unwrap()).unwrap()
        };
        assert!(!toml(&data).contains("lamp"));
        let part = |data: &mut serde_json::Value, key: &str, value: serde_json::Value| {
            data["mesh_parts"][0][key] = value;
        };
        let stated = serde_json::json!({"height_m": 3.3, "offset_m": 0.75, "count": 2});
        part(&mut data, "yard", true.into());
        part(&mut data, "lamp", stated);
        let text = toml(&data);
        assert!(text.contains("lamp = { height_m = 3.3, offset_m = 0.75, count = 2 }\n"), "{text}");
        let manifest = AssetManifest::from_str(&text).unwrap();
        let lamp = manifest.mesh_parts[0].yard_lamp().unwrap();
        assert_eq!((lamp.height_m, lamp.offset_m, lamp.count), (3.3, 0.75, 2));
        let mut document = data.clone();
        document["mesh_parts"] = manifest_document("p", &manifest)["mesh_parts"].clone();
        assert_eq!(toml(&document), text, "read back");
        // the editor's own numbers are floats: the same file; a broken count is refused
        part(&mut data, "lamp", serde_json::json!({"height_m": 3.3, "offset_m": 0.75, "count": 2.0}));
        assert_eq!(toml(&data), text, "float count");
        let mut broken = data.clone();
        part(&mut broken, "lamp", serde_json::json!({"height_m": 3.3, "count": 1.5}));
        assert!(serde_json::from_value::<ExportParams>(broken).is_err());
        // half the size: half the lamp
        part(&mut data, "scale", 0.5.into());
        let half = AssetManifest::from_str(&toml(&data)).unwrap().mesh_parts[0].yard_lamp().unwrap();
        assert_eq!((half.height_m, half.offset_m), (1.65, 0.375));
        part(&mut data, "scale", 1.into());

        let refused = |data: &serde_json::Value| {
            AssetManifest::from_str(&toml(data)).unwrap_err().to_string()
        };
        for (lamp, wrong) in [
            (serde_json::json!({"height_m": 12.5}), "height_m must be above 0, at most 12 m"),
            (serde_json::json!({"height_m": 3.0, "count": 5}), "count must be 1 to 4"),
            (serde_json::json!({"height_m": 3.0, "count": 2}), "several heads needs their offset_m"),
            (serde_json::json!({"height_m": 3.0, "offset_m": 14.0}), "offset_m must be 0 or more"),
        ] {
            part(&mut data, "lamp", lamp);
            let error = refused(&data);
            assert!(error.contains(wrong), "{error}");
        }
        part(&mut data, "lamp", serde_json::json!({"height_m": 3.0}));
        assert!(AssetManifest::from_str(&toml(&data)).is_ok());
        part(&mut data, "yard", false.into());
        let error = refused(&data);
        assert!(error.contains("lamp needs yard = true"), "{error}");
    }

    /// `PARCEL-98`: a cemetery's beds go through the document and the export and come back bit for
    /// bit; a bed off the lot, on its front strip, over another or on a zoned building is refused.
    #[test]
    fn grave_beds_export_validate_and_read_back() {
        let mut data: serde_json::Value =
            serde_json::from_str(&minimal_building_json("building.civic.churchyard")).unwrap();
        data["placement_mode"] = serde_json::json!("explicit");
        for key in ["zone_type", "density", "household_capacity"] {
            data.as_object_mut().unwrap().remove(key);
        }
        let toml = |data: &serde_json::Value| {
            build_asset_toml(&serde_json::from_value(data.clone()).unwrap()).unwrap()
        };
        assert!(!toml(&data).contains("grave_beds"));
        let bed = |min: [f32; 2], max: [f32; 2]| {
            serde_json::json!({"min": min, "max": max, "lines": "z", "rows": ["prop.grave.a"], "service_way_m": 0.3})
        };
        data["grave_beds"] = serde_json::json!([bed([-9.7, -9.9], [-1.1, 3.3]), bed([-1.1, -9.9], [9.0, 0.0])]);
        let manifest = AssetManifest::from_str(&toml(&data)).unwrap();
        let beds = manifest.building.as_ref().unwrap().grave_beds.clone();
        assert_eq!((beds.len(), beds[0].min, beds[0].max[1], beds[1].service_way_m), (2, [-9.7, -9.9], 3.3, 0.3));
        let again = manifest_document("pack", &manifest)["grave_beds"].clone();
        assert_eq!(serde_json::from_value::<Vec<crate::assets::asset::GraveBed>>(again).unwrap(), beds);
        for (beds, says) in [
            (vec![bed([-10.1, -9.0], [0.0, 0.0])], "inside the lot"),
            (vec![bed([-9.0, -9.0], [0.0, 9.5])], "front line"),
            (vec![bed([-9.0, -9.0], [0.0, 0.0]), bed([-0.1, -9.0], [9.0, 0.0])], "overlaps"),
            (vec![bed([0.0, 0.0], [0.0, 5.0])], "min below"),
        ] {
            data["grave_beds"] = serde_json::json!(beds);
            let error = AssetManifest::from_str(&toml(&data)).unwrap_err().to_string();
            assert!(error.contains(says), "{error}");
        }
        let mut zoned: serde_json::Value =
            serde_json::from_str(&minimal_building_json("building.residential.graves")).unwrap();
        zoned["grave_beds"] = serde_json::json!([bed([-9.0, -9.0], [0.0, 0.0])]);
        let error = AssetManifest::from_str(&toml(&zoned)).unwrap_err().to_string();
        assert!(error.contains("the player places"), "{error}");
    }

    #[test]
    fn yard_planting_areas_export_validate_and_read_back() {
        let mut data: serde_json::Value =
            serde_json::from_str(&minimal_building_json("building.residential.planted")).unwrap();
        // The editor keeps planting areas among the surfaces under their plant kind.
        data["site_surfaces"] = serde_json::json!([
            {"material": "trees", "name": "back", "vertices": [[-8.0, -9.0], [8.0, -9.0], [8.0, -4.0]]},
            {"material": "asphalt", "vertices": [[0.0, 0.0], [2.0, 0.0], [2.0, 2.0]]},
        ]);
        let params: ExportParams = serde_json::from_value(data.clone()).unwrap();
        let manifest = AssetManifest::from_str(&build_asset_toml(&params).unwrap()).unwrap();
        let areas = &manifest.building.as_ref().unwrap().yard_planting;
        assert_eq!(areas.len(), 1);
        assert_eq!(areas[0].plants, YardPlantKind::Trees);
        assert_eq!(
            areas[0].vertices,
            vec![[-8.0, -9.0], [8.0, -9.0], [8.0, -4.0]]
        );
        assert_eq!(
            manifest.site_surfaces.len(),
            1,
            "a planting area is not paving"
        );
        assert!(validate_asset_params_internal(&data.to_string()).is_empty());
        // An area outside the lot fails validation as a surface would.
        data["site_surfaces"] = serde_json::json!([{"material": "bushes", "vertices": [[0.0, 0.0], [30.0, 0.0], [0.0, 3.0]]}]);
        assert!(!validate_asset_params_internal(&data.to_string()).is_empty());
    }

    #[test]
    fn export_escapes_toml_strings() {
        let json = serde_json::json!({
            "pack_id": "test-pack",
            "pack_name": "Test \"Pack\"",
            "pack_author": "Line\nAuthor",
            "asset_class": "building",
            "asset_id": "building.residential.escaped_house",
            "display_name": "Quoted \"House\"",
            "tags": ["quoted \"tag\"", "line\nbreak"],
            "placement_mode": "zoned_private",
            "zone_type": "residential",
            "density": "low",
            "lot_width_cells": 2,
            "lot_depth_cells": 2,
            "level": 1,
            "household_capacity": 6,
            "mesh_parts": one_mesh_part_json(),
            "anchors": [
                {
                    "anchor_type": "entrance",
                    "name": "main",
                    "position": [0.0, 0.0, 2.0],
                    "forward": [0.0, 0.0, 1.0]
                },
                {
                    "anchor_type": "parking",
                    "name": "bay \"north\"\n",
                    "position": [0.0, 0.0, 0.0],
                    "forward": [0.0, 0.0, 1.0],
                    "width_m": 2.5,
                    "length_m": 5.0,
                    "vehicle_class": "car"
                }
            ]
        })
        .to_string();

        let result = validate_asset_params_internal(&json);
        assert!(result.is_empty(), "expected success, got: {result}");

        let asset_toml = validated_tomls(&serde_json::from_str(&json).unwrap())
            .unwrap()
            .0;
        assert!(asset_toml.contains("name = \"bay \\\"north\\\"\\n\""));
        assert!(asset_toml.contains("vehicle_class = \"car\""));
        asset_toml
            .parse::<AssetManifest>()
            .expect("escaped TOML should round-trip");
    }

    #[test]
    fn export_rejects_unknown_json_fields() {
        let mut json: serde_json::Value = serde_json::from_str(&minimal_building_json(
            "building.residential.unknown_fields",
        ))
        .unwrap();
        json["legacy_field"] = serde_json::json!(true);

        let result = validate_asset_params_internal(&json.to_string());
        assert!(
            result.contains("unknown field"),
            "expected unknown-field parse error, got: {result}"
        );
    }

    #[test]
    fn export_rejects_invalid_asset_id() {
        let json = serde_json::json!({
            "pack_id": "test-pack",
            "pack_name": "Test Pack",
            "pack_author": "Tester",
            "asset_class": "building",
            "asset_id": "Bad.ID",
            "display_name": "Bad",
            "placement_mode": "zoned_private",
            "zone_type": "residential",
            "density": "low",
            "lot_width_cells": 2,
            "lot_depth_cells": 2,
            "mesh_parts": one_mesh_part_json()
        })
        .to_string();

        let result = validate_asset_params_internal(&json);
        assert!(!result.is_empty(), "expected validation error");
    }

    #[test]
    fn export_rejects_zero_lot_cells() {
        let json = serde_json::json!({
            "pack_id": "test-pack",
            "pack_name": "Test Pack",
            "pack_author": "Tester",
            "asset_class": "building",
            "asset_id": "building.residential.house",
            "display_name": "House",
            "placement_mode": "zoned_private",
            "zone_type": "residential",
            "density": "low",
            "lot_width_cells": 0,
            "lot_depth_cells": 2,
            "mesh_parts": one_mesh_part_json()
        })
        .to_string();

        let result = validate_asset_params_internal(&json);
        assert!(
            !result.is_empty(),
            "expected validation error for zero lot cells"
        );
    }

    // `ECON-66`: the export writes and re-reads the placed business's key, only when it is set,
    // and refuses it without a processor's profile or beside another role.
    #[test]
    fn a_placed_business_exports_its_key_on_a_processors_profile() {
        let document = serde_json::json!({
            "pack_id": "test-pack", "pack_name": "Test Pack", "pack_author": "Tester",
            "asset_class": "building", "asset_id": "building.industrial.mill",
            "display_name": "Mill", "placement_mode": "explicit", "private_business": true,
            "lot_width_cells": 8, "lot_depth_cells": 7,
            "economy_profile": "food_processor_basic",
            "mesh_parts": one_mesh_part_json(),
            "anchors": [{
                "anchor_type": "entrance", "name": "main",
                "position": [0.0, 0.0, 0.5], "forward": [0.0, 0.0, 1.0]
            }]
        });
        let toml = |document: &serde_json::Value| {
            let params = serde_json::from_value(document.clone()).unwrap();
            validated_tomls(&params).map(|(asset, _)| asset)
        };
        let written = toml(&document).unwrap();
        assert!(written.contains("private_business = true\n"), "{written}");
        let manifest: AssetManifest = written.parse().unwrap();
        assert!(manifest.building.as_ref().unwrap().private_business);
        let mut reopened = manifest_document("test-pack", &manifest);
        // the pack's own fields are read from its manifest
        for key in ["pack_name", "pack_author"] {
            reopened[key] = document[key].clone();
        }
        assert_eq!(reopened["private_business"], true);
        assert_eq!(toml(&reopened).unwrap(), written);

        let with = |key: &str, value: serde_json::Value| {
            let mut changed = document.clone();
            changed[key] = value;
            toml(&changed).unwrap_err()
        };
        let null = serde_json::Value::Null;
        assert!(with("economy_profile", null).contains("requires economy_profile"));
        for profile in ["grocery_basic", "coal_mine_basic", "no_such_profile"] {
            let error = with("economy_profile", serde_json::json!(profile));
            assert!(error.contains("is not a processor"), "{profile}: {error}");
        }
        let error = with("service_class", serde_json::json!("fire"));
        assert!(error.contains("private_business requires"), "{error}");
        let error = with("private_business", serde_json::json!(false));
        assert!(error.contains("economy_profile requires"), "{error}");
        let mut plain = document.clone();
        for key in ["private_business", "economy_profile"] {
            plain[key] = serde_json::Value::Null;
        }
        assert!(!toml(&plain).unwrap().contains("private_business"));
    }

    #[test]
    fn export_writes_economy_profile_when_selected() {
        let json = serde_json::json!({
            "pack_id": "test-pack",
            "pack_name": "Test Pack",
            "pack_author": "Tester",
            "asset_class": "building",
            "asset_id": "building.commercial.grocery_test",
            "display_name": "Grocery Test",
            "placement_mode": "zoned_private",
            "zone_type": "commercial",
            "density": "low",
            "lot_width_cells": 2,
            "lot_depth_cells": 2,
            "household_capacity": 3,
            "flat_size_m2": 60.0,
            "worker_capacity": 8,
            "economy_profile": "grocery_basic",
            "mesh_parts": one_mesh_part_json(),
            "anchors": [{
                "anchor_type": "entrance",
                "name": "main",
                "position": [0.0, 0.0, 0.5],
                "forward": [0.0, 0.0, 1.0]
            }]
        })
        .to_string();

        let result = validate_asset_params_internal(&json);
        assert!(result.is_empty(), "expected success, got: {result}");

        let asset_toml = validated_tomls(&serde_json::from_str(&json).unwrap())
            .unwrap()
            .0;
        assert!(asset_toml.contains("economy_profile = \"grocery_basic\""));
        assert!(!asset_toml.contains("worker_capacity"));
        assert!(asset_toml.contains("household_capacity = 3"));
        assert!(asset_toml.contains("flat_size_m2 = 60"));
    }

    #[test]
    fn farm_export_preserves_authored_fields_while_runtime_houses_one_family() {
        for area in [None, Some(180.0)] {
            let mut json: serde_json::Value =
                serde_json::from_str(&minimal_building_json("building.farm")).unwrap();
            json["placement_mode"] = serde_json::json!("explicit");
            json["zone_type"] = serde_json::Value::Null;
            json["density"] = serde_json::Value::Null;
            json["economy_profile"] = serde_json::json!("grain_farm_basic");
            json["field_resource"] = serde_json::json!("grain");
            json["household_capacity"] = serde_json::json!(9);
            json["flat_size_m2"] = serde_json::json!(area);
            let params: ExportParams = serde_json::from_value(json).unwrap();
            validate_building_export_contract(&params).unwrap();
            let manifest = AssetManifest::from_str(&build_asset_toml(&params).unwrap()).unwrap();
            let building = manifest.building.as_ref().unwrap();
            assert_eq!(building.household_capacity, Some(9));
            assert_eq!(building.flat_size_m2, area);
            let mut registry = crate::assets::registry::AssetRegistry::new();
            registry.register("test-pack", manifest, String::new());
            let id = "test-pack:building.farm";
            let resolved_area =
                area.unwrap_or(crate::assets::asset::BuildingData::DEFAULT_FARMHOUSE_AREA_M2);
            assert_eq!(registry.household_capacity(id), 1);
            assert_eq!(registry.flat_size_m2(id), resolved_area);
            let imported: serde_json::Value =
                serde_json::from_str(&get_asset_manifest_json_internal(&registry, id)).unwrap();
            assert_eq!(imported["household_capacity"], 9);
            assert_eq!(imported["flat_size_m2"], serde_json::json!(area));
        }
    }

    #[test]
    fn export_accepts_profile_bound_zoned_employment_without_worker_capacity() {
        let json = serde_json::json!({
            "pack_id": "test-pack",
            "pack_name": "Test Pack",
            "pack_author": "Tester",
            "asset_class": "building",
            "asset_id": "building.industrial.profile_capacity",
            "display_name": "Profile Capacity",
            "placement_mode": "zoned_private",
            "zone_type": "industrial",
            "density": "low",
            "lot_width_cells": 2,
            "lot_depth_cells": 2,
            "economy_profile": "food_processor_basic",
            "mesh_parts": one_mesh_part_json(),
            "anchors": [{
                "anchor_type": "entrance",
                "name": "main",
                "position": [0.0, 0.0, 0.5],
                "forward": [0.0, 0.0, 1.0]
            }]
        })
        .to_string();

        let result = validate_asset_params_internal(&json);
        assert!(result.is_empty(), "expected success, got: {result}");

        let asset_toml = validated_tomls(&serde_json::from_str(&json).unwrap())
            .unwrap()
            .0;
        assert!(asset_toml.contains("economy_profile = \"food_processor_basic\""));
        assert!(!asset_toml.contains("worker_capacity"));
    }

    // The exported document must pass the same filter as the editor's profile list (ECON-85).
    #[test]
    fn industrial_export_accepts_household_services_but_no_office_or_goods_store() {
        let mut hall: serde_json::Value =
            serde_json::from_str(&minimal_building_json("building.industrial.hall")).unwrap();
        hall["zone_type"] = serde_json::json!("industrial");
        hall["household_capacity"] = serde_json::Value::Null;
        for id in ["car_repair_small", "personal_service_small"] {
            hall["economy_profile"] = serde_json::json!(id);
            let result = validate_asset_params_internal(&hall.to_string());
            assert!(result.is_empty(), "{id}: {result}");
        }
        for id in ["office_small", "grocery_basic", "grocery_kiosk", "fuel_station_small"] {
            hall["economy_profile"] = serde_json::json!(id);
            let result = validate_asset_params_internal(&hall.to_string());
            assert!(result.contains("not an executable industrial profile"), "{id}: {result}");
        }
    }

    // `TOOLS-38`: a profile supplies the workers, so a profiled building exports without the
    // asset's own number and a manifest that still carries it loads with the same workers; a
    // zoned workplace needs its profile; a building without one keeps its authored number.
    #[test]
    fn worker_capacity_is_exported_only_for_a_building_without_a_profile() {
        let catalog = crate::simulation::economy::definitions::load_runtime_economy_catalog()
            .unwrap();
        let mut allocator = crate::simulation::buildings::allocator::BuildingAllocator::new();
        let mut workplace: serde_json::Value =
            serde_json::from_str(&minimal_building_json("building.industrial.mill")).unwrap();
        workplace["zone_type"] = serde_json::json!("industrial");
        workplace["household_capacity"] = serde_json::Value::Null;
        workplace["economy_profile"] = serde_json::json!("food_processor_basic");
        for own in [None, Some(1)] {
            workplace["worker_capacity"] = serde_json::json!(own);
            let params: ExportParams = serde_json::from_value(workplace.clone()).unwrap();
            let asset_toml = validated_tomls(&params).unwrap().0;
            assert!(!asset_toml.contains("worker_capacity"), "{asset_toml}");
            // The owner's grocery, pharmacy and factory still carry `worker_capacity = 1`.
            let old_toml = asset_toml.replace("level = 1\n", "level = 1\nworker_capacity = 1\n");
            for text in [&asset_toml, &old_toml] {
                let manifest = AssetManifest::from_str(text).unwrap();
                allocator.registry.register("test-pack", manifest, String::new());
                assert_eq!(
                    allocator.worker_capacity_for_asset_with_catalog(
                        "test-pack:building.industrial.mill",
                        &catalog
                    ),
                    Some(24)
                );
            }
        }
        workplace["economy_profile"] = serde_json::Value::Null;
        workplace["worker_capacity"] = serde_json::json!(4);
        let result = validate_asset_params_internal(&workplace.to_string());
        assert!(
            result.contains("zoned_private buildings require economy_profile"),
            "{result}"
        );
        let mut station: serde_json::Value =
            serde_json::from_str(&minimal_building_json("building.service.station")).unwrap();
        station["placement_mode"] = serde_json::json!("explicit");
        station["zone_type"] = serde_json::Value::Null;
        station["density"] = serde_json::Value::Null;
        station["household_capacity"] = serde_json::Value::Null;
        station["service_class"] = serde_json::json!("police");
        station["worker_capacity"] = serde_json::json!(3);
        let params: ExportParams = serde_json::from_value(station).unwrap();
        let manifest = AssetManifest::from_str(&validated_tomls(&params).unwrap().0).unwrap();
        allocator.registry.register("test-pack", manifest, String::new());
        assert_eq!(
            allocator
                .worker_capacity_for_asset_with_catalog("test-pack:building.service.station", &catalog),
            Some(3)
        );
    }

    #[test]
    fn export_rejects_zoned_service_class() {
        let json = serde_json::json!({
            "pack_id": "test-pack",
            "pack_name": "Test Pack",
            "pack_author": "Tester",
            "asset_class": "building",
            "asset_id": "building.residential.invalid_service",
            "display_name": "Invalid Service",
            "placement_mode": "zoned_private",
            "zone_type": "residential",
            "density": "low",
            "lot_width_cells": 2,
            "lot_depth_cells": 2,
            "household_capacity": 2,
            "service_class": "fire",
            "mesh_parts": one_mesh_part_json(),
            "anchors": [{
                "anchor_type": "entrance",
                "name": "main",
                "position": [0.0, 0.0, 0.5],
                "forward": [0.0, 0.0, 1.0]
            }]
        })
        .to_string();

        let result = validate_asset_params_internal(&json);
        assert!(
            result.contains("zoned_private buildings must not export service_class"),
            "expected service-class validation error, got: {result}"
        );
    }

    #[test]
    fn export_rejects_utility_without_economy_profile() {
        let json = serde_json::json!({
            "pack_id": "test-pack",
            "pack_name": "Test Pack",
            "pack_author": "Tester",
            "asset_class": "building",
            "asset_id": "building.power.invalid",
            "display_name": "Invalid Power Plant",
            "placement_mode": "explicit",
            "lot_width_cells": 3,
            "lot_depth_cells": 4,
            "worker_capacity": 4,
            "service_class": "power",
            "mesh_parts": one_mesh_part_json(),
            "anchors": [{
                "anchor_type": "entrance",
                "name": "main",
                "position": [0.0, 0.0, 0.5],
                "forward": [0.0, 0.0, 1.0]
            }]
        })
        .to_string();

        let result = validate_asset_params_internal(&json);
        assert!(
            result.contains("explicit utility service buildings require economy_profile"),
            "expected utility profile validation error, got: {result}"
        );
    }

    #[test]
    fn export_rejects_invalid_service_class() {
        let json = serde_json::json!({
            "pack_id": "test-pack",
            "pack_name": "Test Pack",
            "pack_author": "Tester",
            "asset_class": "building",
            "asset_id": "building.service.invalid",
            "display_name": "Invalid Service",
            "placement_mode": "explicit",
            "lot_width_cells": 3,
            "lot_depth_cells": 4,
            "worker_capacity": 4,
            "service_class": "sewage",
            "economy_profile": "wastewater_treatment_basic",
            "mesh_parts": one_mesh_part_json(),
            "anchors": [{
                "anchor_type": "entrance",
                "name": "main",
                "position": [0.0, 0.0, 0.5],
                "forward": [0.0, 0.0, 1.0]
            }]
        })
        .to_string();

        let result = validate_asset_params_internal(&json);
        assert!(
            result.contains("unsupported service_class 'sewage'"),
            "expected service-class enum validation error, got: {result}"
        );
    }

    #[test]
    fn export_rejects_utility_profile_for_wrong_service() {
        let json = serde_json::json!({
            "pack_id": "test-pack",
            "pack_name": "Test Pack",
            "pack_author": "Tester",
            "asset_class": "building",
            "asset_id": "building.power.wrong_profile",
            "display_name": "Wrong Utility Profile",
            "placement_mode": "explicit",
            "lot_width_cells": 3,
            "lot_depth_cells": 4,
            "worker_capacity": 4,
            "service_class": "power",
            "economy_profile": "water_plant_basic",
            "mesh_parts": one_mesh_part_json(),
            "anchors": [{
                "anchor_type": "entrance",
                "name": "main",
                "position": [0.0, 0.0, 0.5],
                "forward": [0.0, 0.0, 1.0]
            }]
        })
        .to_string();

        let result = validate_asset_params_internal(&json);
        assert!(
            result.contains("does not provide the 'power' service"),
            "expected utility service mismatch error, got: {result}"
        );
    }

    #[test]
    fn export_writes_explicit_utility_profile() {
        let json = serde_json::json!({
            "pack_id": "test-pack",
            "pack_name": "Test Pack",
            "pack_author": "Tester",
            "asset_class": "building",
            "asset_id": "building.power.plant_test",
            "display_name": "Power Plant Test",
            "placement_mode": "explicit",
            "lot_width_cells": 3,
            "lot_depth_cells": 4,
            "worker_capacity": 4,
            "service_class": "power",
            "economy_profile": "power_plant_basic",
            "mesh_parts": one_mesh_part_json(),
            "anchors": [{
                "anchor_type": "entrance",
                "name": "main",
                "position": [0.0, 0.0, 0.5],
                "forward": [0.0, 0.0, 1.0]
            }]
        })
        .to_string();

        let result = validate_asset_params_internal(&json);
        assert!(result.is_empty(), "expected success, got: {result}");

        let asset_toml = validated_tomls(&serde_json::from_str(&json).unwrap())
            .unwrap()
            .0;
        assert!(asset_toml.contains("placement_mode = \"explicit\""));
        assert!(asset_toml.contains("service_class = \"power\""));
        assert!(asset_toml.contains("economy_profile = \"power_plant_basic\""));
    }
}
