// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared asset manifest model and prop schema.

use super::{BuildingData, CharacterData, VehicleData};
use crate::assets::ManifestError;
use serde::{Deserialize, Serialize};
use serde::de::IgnoredAny;

/// One LOD tier entry inside an asset manifest.
///
/// LOD tiers must be listed in ascending distance order (nearest first = LOD0).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LodEntry {
    /// Path to the `.glb` file for this tier, relative to the asset folder.
    pub file: String,
    /// Minimum camera distance (inclusive) at which this tier is active, in metres.
    pub distance_min_m: f32,
    /// Maximum camera distance (exclusive) at which this tier is active, in metres.
    /// `None` means this tier remains active until the asset is culled.
    pub distance_max_m: Option<f32>,
}

/// One renderable building mesh part.
///
/// A building may be authored from multiple mesh files. Each part has its own local
/// transform relative to the building placement origin and owns the LOD list for that
/// part. Runtime rendering still batches by asset part through MultiMesh instances.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeshPart {
    /// Imported LOD0 bounds in mesh-root coordinates, before the authored part transform.
    /// Populated at pack load, never deserialized from unverified manifest data.
    #[serde(skip)]
    pub imported_bounds: Option<[[f32; 3]; 2]>,
    /// Short editor label for this mesh part.
    pub name: String,
    /// Local-space position `[x, y, z]` relative to the building placement origin.
    #[serde(default = "default_vec3_zero")]
    pub position: [f32; 3],
    /// Local-space Euler rotation in degrees. Building rendering currently supports Y only.
    #[serde(default = "default_vec3_zero")]
    pub rotation_degrees: [f32; 3],
    /// Uniform scale for this part.
    #[serde(default = "default_mesh_part_scale")]
    pub scale: f32,
    /// Optional mesh pivot correction applied after this part's local scale/rotation.
    #[serde(default)]
    pub pivot_offset: Option<[f32; 3]>,
    /// LOD tiers for this specific mesh part, nearest-first.
    #[serde(default)]
    pub lods: Vec<LodEntry>,
    /// Openings a vehicle drives into or through (`[[mesh_parts.passages]]`, `PARK-19`): each
    /// opens the part's structure rectangle for the vehicle classes whose clear height it meets.
    #[serde(default)]
    pub passages: Vec<Passage>,
    /// The openings that face up and may smoke (`[[mesh_parts.chimneys]]`, `CIV-07`), as the
    /// model's sidecar lists them; the smoke drawn over them is all that reads them.
    #[serde(default)]
    pub chimneys: Vec<Chimney>,
    /// The part's walls at ground level (`BUILD-06`): simple rings of `[x, z]` points, part-local
    /// (mesh-root coordinates, as passages are), each wound positively, 3 to
    /// [`super::walls::FOOTPRINT_MAX_POINTS`] points, inside the part's imported bounds. The
    /// first is the model's outer wall (its sidecar's `footprint`); others are free solids the
    /// author adds (pillars, a bin). Empty: the part's plan box is its wall.
    #[serde(default)]
    pub footprint: Vec<Vec<[f32; 2]>>,
    /// A yard prop standing on an authored lot (`PARCEL-92`: a waste shelter, a lamp): the part
    /// is left out of the building's level pad and of its recipe's building box, and stands
    /// upright on the ground under its pivot. Its walls, box and hedge clearance stay the lot's.
    #[serde(default)]
    pub yard: bool,
    /// The lamp of a yard prop that is one (`PARCEL-101`), as `[prop.yard]` states it: metres of
    /// the model, before the part's scale. Its heads light the ground with the street lamps.
    #[serde(default)]
    pub lamp: Option<super::YardLamp>,
}

/// What a chimney is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChimneyKind {
    /// A stack of a works or a plant.
    Factory,
    /// A home's flue.
    House,
    /// A ventilation opening that could be taken for a chimney.
    Vent,
}

/// One opening that faces up, part-local (mesh-root coordinates, as passages are).
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Chimney {
    /// Unique within the part, the same after every rebuild of the model.
    pub name: String,
    /// What the opening belongs to.
    pub kind: ChimneyKind,
    /// Centre of the opening on the plane of the rim's top.
    pub top: [f32; 3],
    /// Diameter of the largest circle that fits in the opening.
    pub width_m: f32,
}

/// One opening in a mesh part that a vehicle drives into, or through when `through`.
///
/// Its rectangle, `width_m` across and `length_m` deep from the mouth along `forward`, is cut
/// from the part's structure rectangle for every vehicle class whose clear height it meets,
/// lengthened by [`PASSAGE_EAVES_MARGIN_M`] in front of the mouth and behind the far end when
/// `through`, so the eaves the part's bounds include do not close it.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Passage {
    /// Short editor label, unique within the part.
    pub name: String,
    /// Centre of the mouth at ground level, part-local (mesh-root coordinates, before the part's
    /// own transform).
    pub position: [f32; 3],
    /// Unit direction into the part, part-local; turned by the part's rotation it must run
    /// along a lot axis.
    pub forward: [f32; 3],
    /// Clear width in metres.
    pub width_m: f32,
    /// Depth from the mouth in metres.
    pub length_m: f32,
    /// Clear height in metres; a class whose own clear height exceeds it is not let through.
    pub clear_height_m: f32,
    /// Whether the far end is open too.
    #[serde(default)]
    pub through: bool,
}

// How far a lamp's head may stand outside its part's imported bounds, metres: the drafts' rounding.
const LAMP_BOUNDS_TOLERANCE_M: f32 = 0.01;

/// How far a passage's cut runs past its open ends, clearing the eaves the part's bounds hold.
pub const PASSAGE_EAVES_MARGIN_M: f32 = 1.0;

impl MeshPart {
    /// Shared with rendered instances and structural support. Match Godot's positive-Y yaw:
    /// +X rotates toward -Z; the pivot correction is scaled and rotated before translation.
    pub fn local_transform(&self) -> glam::Affine3A {
        let basis = glam::Mat3::from_rotation_y(self.rotation_degrees[1].to_radians())
            * self.scale.max(0.001);
        glam::Affine3A::from_mat3_translation(
            basis,
            glam::Vec3::from_array(self.position)
                + basis * glam::Vec3::from_array(self.pivot_offset.unwrap_or([0.0; 3])),
        )
    }

    /// The plan rectangle `[min, max]` (`[x, z]`) of mesh-root `bounds` through this part's
    /// transform: the eight corners transformed, as the editor's native AABB transform does.
    pub fn plan_bounds(&self, bounds: [[f32; 3]; 2]) -> [[f32; 2]; 2] {
        let transform = self.local_transform();
        let mut plan = [[f32::INFINITY; 2], [f32::NEG_INFINITY; 2]];
        for corner in 0..8 {
            let point = transform.transform_point3(glam::Vec3::new(
                bounds[corner & 1][0],
                bounds[(corner >> 1) & 1][1],
                bounds[(corner >> 2) & 1][2],
            ));
            for (axis, value) in [point.x, point.z].into_iter().enumerate() {
                plan[0][axis] = plan[0][axis].min(value);
                plan[1][axis] = plan[1][axis].max(value);
            }
        }
        plan
    }

    /// The part's lamp at the part's scale (`PARCEL-101`); `None` for a part that lights nothing.
    /// O(1).
    pub fn yard_lamp(&self) -> Option<super::YardLamp> {
        let scale = self.scale.max(0.001);
        (self.lamp.filter(|_| self.yard)).map(|lamp| super::YardLamp {
            height_m: lamp.height_m * scale,
            offset_m: lamp.offset_m * scale,
            count: lamp.count,
        })
    }

    /// Refuses a lamp on a part that is no yard prop, one a yard prop may not state, and, once the
    /// part's bounds are imported, a head outside them (`PARCEL-101`). O(heads).
    pub fn check_lamp(&self) -> Result<(), String> {
        let Some(lamp) = self.lamp else {
            return Ok(());
        };
        let fail = |wrong: &str| Err(format!("mesh part '{}' {wrong}", self.name));
        let Some(scaled) = self.yard_lamp() else {
            return fail("lamp needs yard = true: only a prop of the lot lights the ground");
        };
        let size = (self.imported_bounds).map(|[lo, hi]| [0, 1, 2].map(|i| (hi[i] - lo[i]) * self.scale));
        if let Some(wrong) = scaled.wrong(size.unwrap_or([super::yard_prop::YARD_PROP_MAX_M; 3])) {
            return fail(wrong);
        }
        if let Some([lo, hi]) = self.imported_bounds
            && !lamp.within(lo, hi, LAMP_BOUNDS_TOLERANCE_M)
        {
            return fail("lamp has a head outside the model's bounds");
        }
        Ok(())
    }

    /// Creates a default-position building mesh part with one LOD0 mesh file.
    pub fn single_lod0(name: impl Into<String>, file: impl Into<String>) -> Self {
        Self {
            imported_bounds: None,
            name: name.into(),
            position: [0.0, 0.0, 0.0],
            rotation_degrees: [0.0, 0.0, 0.0],
            scale: 1.0,
            pivot_offset: None,
            lods: vec![LodEntry {
                file: file.into(),
                distance_min_m: 0.0,
                distance_max_m: None,
            }],
            passages: Vec::new(),
            chimneys: Vec::new(),
            footprint: Vec::new(),
            yard: false,
            lamp: None,
        }
    }
}

fn default_vec3_zero() -> [f32; 3] {
    [0.0, 0.0, 0.0]
}

fn default_mesh_part_scale() -> f32 {
    1.0
}

/// Attachment point or interaction hotspot on an asset.
///
/// All asset classes use the same `[[anchors]]` array-of-tables shape.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Anchor {
    /// Role of this anchor in the simulation and editor.
    #[serde(rename = "type")]
    pub anchor_type: AnchorType,
    /// Optional short identifier for this anchor within the asset (e.g. `"main"`, `"rear"`).
    #[serde(default)]
    pub name: String,
    /// Local-space position `[x, y, z]` relative to the asset's placement origin.
    pub position: [f32; 3],
    /// Local-space forward direction unit vector `[x, y, z]`.
    pub forward: [f32; 3],
    /// Optional usable/access width in metres for entrances, driveways, parking, or loading bays.
    #[serde(default)]
    pub width_m: Option<f32>,
    /// Optional usable/access length in metres for parking or loading bays.
    #[serde(default)]
    pub length_m: Option<f32>,
    /// Optional vehicle class accepted by this anchor, such as `"car"` or `"freight"`.
    #[serde(default)]
    pub vehicle_class: Option<String>,
    /// A loading bay's exit gate (`PARK-21`): the name of the freight Driveway a truck leaves
    /// by, driving forward from the stop along `route_out`, or first in reverse when that way
    /// starts back out of the bay (`PARK-61`). Absent: it leaves by its arrival gate, backing
    /// out along the way it came in.
    #[serde(default)]
    pub exit: Option<String>,
    /// A loading bay's waypoints `[x, z]` (asset-local metres) between its arrival gate's
    /// approach and the stop. Empty: the derived way in (approach, aisle, stop). On a parking
    /// spot (`PARK-26`), its own route's waypoints between a car Driveway's road connection and
    /// the stop; empty: the automatic route.
    #[serde(default)]
    pub route_in: Vec<[f32; 2]>,
    /// A loading bay's waypoints `[x, z]` between the stop and its exit gate's approach; only
    /// with an `exit`. Empty with an exit: straight from the stop to the exit's approach.
    #[serde(default)]
    pub route_out: Vec<[f32; 2]>,
    /// How a truck stands in a loading bay (`PARK-23`). Absent: `nose_in`.
    #[serde(default)]
    pub stand: Option<BayStand>,
    /// A retired key (`PARCEL-12` round ZA1b): the street a corner asset's main entrance opened
    /// onto (`ZONE-15`). Still parsed, so packs written before its removal keep loading, and
    /// read by nothing: every anchor serves the front street.
    #[serde(default)]
    pub street: Option<AnchorStreet>,
    /// The steps before an entrance (`RENDER-149`): `[distance_m, height_m]` from the door out,
    /// the height of the walked surface above the ground, straight between the points and 0 from
    /// the last one on. Measured from the model at every export
    /// ([`crate::assets::authoring::door_steps`]); absent without steps. Only where a person is
    /// drawn reads it.
    #[serde(default)]
    pub steps: Vec<[f32; 2]>,
}

impl Anchor {
    /// Whether a truck backs into this loading bay, tail to the bay's far end (`PARK-23`).
    pub fn backs_in(&self) -> bool {
        self.stand == Some(BayStand::TailIn)
    }
}

/// The values of an anchor's retired `street` key (`ZONE-15`, retired by `PARCEL-12` round
/// ZA1b): the front street a building faces, or a corner lot's side street.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnchorStreet {
    /// The street the building fronts.
    Front,
    /// The side street of a corner asset.
    Side,
}

/// How a truck stands in a loading bay (`PARK-23`). Either way it travels the same proven way in
/// and back out along it; only which end leads changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BayStand {
    /// Drives in forward, stands nose to the bay's far end and backs out: the default.
    NoseIn,
    /// Backs in from the gate, stands tail to the bay's far end (a loading door) and leaves
    /// forward by the way it came. A bay a truck backs into names no exit.
    TailIn,
}

/// Recognised anchor roles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnchorType {
    /// Main pedestrian entrance / road-facing access point on a building.
    Entrance,
    /// Vehicle connector pinned to the road-facing lot edge and pointing into the lot.
    Driveway,
    /// Vehicle parking position inside a building lot.
    Parking,
    /// Freight or service vehicle stop position inside a building lot.
    LoadingBay,
    /// A door a truck is loaded at (`PARCEL-13` round P13f, `docs/parcels.md` section 21.5): at
    /// ground level on the building's wall, `forward` out of the wall, `width_m` its clear width.
    /// The building's own, read by a generated plot's recipe, which makes the dock in front of
    /// it; no lot stop of its own (an authored site keeps its `loading_bay`).
    LoadingDoor,
    /// A walked door of the ground storey other than an entrance (`PARCEL-13` round P13m,
    /// `docs/parcels.md` section 21.5): a house's back or side door, a shop's staff door, a row
    /// house's door to its garden; the model's facts' `service` doors. At ground level on the
    /// building's wall, `forward` out of the wall, named. A generated plot's recipe paves a path
    /// to it; walkers keep the main entrance, so it has no way of its own.
    ServiceDoor,
    /// Where a helicopter touches down, on a deck of the building's own (`docs/vehicles.md`
    /// "Medical flights"): the deck's middle at its height, `forward` and `length_m` the way
    /// from there to the door people leave it by. Read by the helicopter's jobs only.
    Helipad,
    /// Where an ambulance stops to unload, inside the lot (`docs/vehicles.md` "Medical flights"):
    /// the middle of the vehicle on the ground, `forward` the way its nose points. It drives in by
    /// the driveway behind it and the patient goes in by the service door nearest its rear. Read by
    /// the ambulance's jobs only.
    AmbulanceBay,
}

/// Material for an authored building yard surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SiteSurfaceMaterial {
    /// Dark paved surface, commonly used for authored vehicle aprons and parking pads.
    Asphalt,
    /// Light hard surface, commonly used for authored walkways and service pads.
    Concrete,
    /// Crushed rock: a placed site's asphalt where its street is gravel (`RENDER-107`,
    /// `allocator/site/gravel.rs`). Derived there and never authored: no manifest names it.
    #[serde(skip)]
    Gravel,
    /// A parking lot's asphalt (`docs/buildings.md` "Parking lot paving"). No manifest names it:
    /// the game lays it where a parking lot's manifest says asphalt.
    #[serde(skip)]
    LotAsphalt,
}

/// The edge a site surface gets where it meets bare ground (`RENDER-83`): the generated stone
/// along its outline, inside the polygon (`allocator/site/edging.rs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SiteSurfaceEdge {
    /// A raised kerb, the road kerb's 0.15 m width and 0.12 m height; the default for asphalt.
    Kerb,
    /// A row of stone 2 cm proud of the paving; the default for concrete.
    Flush,
    /// No edge.
    None,
}

/// One authored polygon ground-treatment surface inside a building lot.
///
/// Runtime includes the yard interior in the level support pad, retaining graded lot-edge tie-ins
/// (a [`Self::setback`] surface excepted). This region partitions those shared support/terrain
/// triangles by material.
/// Gameplay must not render it as a loose terrain overlay.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SiteSurface {
    /// Visual material used by the asset-editor preview and live site client.
    pub material: SiteSurfaceMaterial,
    /// Optional editor label for this surface.
    #[serde(default)]
    pub name: String,
    // `y_m`, a retired key: the asset editor's preview height, which gameplay never read. It is
    // still accepted, and ignored, so packs written before its removal keep loading.
    #[serde(default, rename = "y_m")]
    _retired_y_m: IgnoredAny,
    /// Local-space `[x, z]` polygon vertices, in winding order, relative to the asset origin.
    pub vertices: Vec<[f32; 2]>,
    /// The edge along its outline where it meets bare ground; absent takes the material's
    /// default ([`Self::edge_kind`]).
    #[serde(default)]
    pub edge: Option<SiteSurfaceEdge>,
    /// A drive or walk across a lawn setback (`BUILD-05`): paving on graded ground, not part of
    /// the level pad. Placement lays it on an eased ramp from the pad's front edge to the road
    /// within the setback grade cap. It must reach the lot's front line and at least 3 m behind
    /// it (`SETBACK_MIN_RUN_M`). Absent is `false`.
    #[serde(default)]
    pub setback: bool,
}

impl SiteSurfaceMaterial {
    /// The edge a surface of the material gets unless one is authored (`RENDER-83`, decision
    /// D1): a kerb round asphalt, a flush row round concrete, none round gravel.
    pub fn default_edge(self) -> SiteSurfaceEdge {
        match self {
            Self::Asphalt | Self::LotAsphalt => SiteSurfaceEdge::Kerb,
            Self::Concrete => SiteSurfaceEdge::Flush,
            Self::Gravel => SiteSurfaceEdge::None,
        }
    }
}

impl SiteSurfaceEdge {
    /// The manifest's name of the kind: `kerb`, `flush` or `none`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Kerb => "kerb",
            Self::Flush => "flush",
            Self::None => "none",
        }
    }
}

// The material of every paved piece of a generated plot (`docs/parcels.md` section 21.2): the
// asphalt the sidewalks are drawn in (`WorldMaterials.site_asphalt_material`), for now the one
// default; an authored site keeps the materials its manifest states.
const GENERATED_PAVING: SiteSurfaceMaterial = SiteSurfaceMaterial::Asphalt;

impl SiteSurface {
    /// The surface's edge: the authored one, else its material's
    /// ([`SiteSurfaceMaterial::default_edge`]).
    pub fn edge_kind(&self) -> SiteSurfaceEdge {
        self.edge.unwrap_or(self.material.default_edge())
    }

    /// A surface made by code rather than read from a manifest: a generated plot's paving
    /// (`docs/parcels.md` section 21.3). Every piece is laid in [`GENERATED_PAVING`], so a yard
    /// is one material that meets the sidewalk without a change of look; `class` is the
    /// recipe's kind of piece and picks only the edge, the default of that material (a kerb
    /// round a drive or court, a flush row round a walk or path). O(1).
    pub(crate) fn generated(
        class: SiteSurfaceMaterial,
        name: &str,
        vertices: Vec<[f32; 2]>,
        setback: bool,
    ) -> SiteSurface {
        SiteSurface {
            material: GENERATED_PAVING,
            name: name.to_owned(),
            _retired_y_m: IgnoredAny,
            vertices,
            edge: Some(class.default_edge()),
            setback,
        }
    }
}

/// Placement grid behaviour for a prop asset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnapMode {
    /// No snapping — placed at exact cursor position.
    Free,
    /// Snaps to the environment grid.
    Grid,
    /// Snaps to road edge or pavement edge.
    Edge,
    /// Snaps to an arbitrary mesh surface.
    Surface,
}

/// Terrain interaction behaviour for a prop asset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TerrainBehavior {
    /// Asset sits flat on a levelled ground patch.
    FlatGround,
    /// Asset conforms its base to the terrain slope.
    ConformToSurface,
    /// Asset hangs downward from a surface (e.g. stalactites, overhead signs).
    HangFromSurface,
}

/// Class-specific data for a prop or environment detail asset.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PropData {
    /// Logical category used by the content browser (e.g. `"street_furniture"`, `"foliage"`).
    pub category: String,
    /// Axis-aligned bounding box `[width_m, height_m, depth_m]` used for placement guides.
    pub bounding_size_m: [f32; 3],
    /// How the prop snaps to the world when placed.
    pub snap_mode: SnapMode,
    /// How the prop interacts with terrain geometry.
    pub terrain_behavior: TerrainBehavior,
    /// The prop's place in a line (`[prop.line]`, `PARCEL-13` round P13v): a fence's bay, post
    /// or gate. Absent for a free-standing prop.
    #[serde(default)]
    pub line: Option<super::line::PropLine>,
    /// The prop's place in a house's back yard (`[prop.yard]`, `PARCEL-13` round P13x): a grill
    /// shelter, a playhouse, a swing, a trampoline. Absent for every other prop.
    #[serde(default)]
    pub yard: Option<super::yard_prop::PropYard>,
    /// A row of graves (`[prop.grave_row]`, `PARCEL-98`) that fills a cemetery's beds
    /// ([`super::GraveBed`]). Absent for every other prop.
    #[serde(default)]
    pub grave_row: Option<super::grave_row::PropGraveRow>,
    /// A stack of logs (`[prop.log_stack]`, `ECON-82`) that fills a log landing's pile bed
    /// ([`super::PileBed`]). Absent for every other prop.
    #[serde(default)]
    pub log_stack: Option<super::pile_bed::PropLogStack>,
}

// ── Top-level AssetManifest ───────────────────────────────────────────────────

/// The resolved asset class after validating that exactly one class table is present.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssetClass {
    /// Building.
    Building,
    /// Prop or environment detail.
    Prop,
    /// Traffic vehicle.
    Vehicle,
    /// Pedestrian character source asset.
    Character,
}

/// Per-asset manifest deserialized from `asset.toml`.
///
/// Shared fields appear at the top level. Class-specific data lives in one of the
/// optional subsections (`building`, `prop`, `vehicle`, `character`). Exactly one
/// subsection must be populated; [`AssetManifest::validate`] enforces this.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetManifest {
    /// Stable dot-separated identifier within the pack (e.g. `"building.residential.lowrise_corner"`).
    /// Combined with the pack's `pack_id` to form the globally unique `pack_id:asset_id`.
    pub asset_id: String,
    /// Human-readable name shown in the asset browser and content manager.
    pub display_name: String,
    /// Optional grouping label for related assets within a pack (e.g. `"lowrise_residential"`).
    pub asset_set: Option<String>,
    /// Search tags for the content browser.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Path to the thumbnail image relative to the asset folder. Generated by the editor.
    pub thumbnail: Option<String>,
    /// The game's HUD icon (`assets/ui/icons/<icon>.svg`) on the asset's build-menu tile, so
    /// assets of one service class tell themselves apart; without it the tile shows the class
    /// icon. Lowercase letters, digits and underscores.
    #[serde(default)]
    pub icon: Option<String>,
    /// LOD tier list for non-building assets.
    ///
    /// Building assets use [`MeshPart::lods`] instead so multi-structure assets can
    /// share one building contract without top-level mesh metadata.
    /// Listed nearest-first (LOD0 is the highest-detail tier).
    #[serde(default)]
    pub lods: Vec<LodEntry>,
    /// Building-only mesh parts. Empty for props, vehicles, and characters.
    #[serde(default)]
    pub mesh_parts: Vec<MeshPart>,
    /// Anchor points for entrance, service, prop sockets, wheels, and lights.
    #[serde(default)]
    pub anchors: Vec<Anchor>,
    /// Building-only authored visual yard surfaces.
    #[serde(default)]
    pub site_surfaces: Vec<SiteSurface>,

    // ── Class-specific subsections (exactly one must be Some after parsing) ──
    /// Populated when this is a building asset.
    pub building: Option<BuildingData>,
    /// Populated when this is a prop or environment detail asset.
    pub prop: Option<PropData>,
    /// Populated when this is a vehicle asset.
    pub vehicle: Option<VehicleData>,
    /// Populated when this is a character source asset.
    pub character: Option<CharacterData>,
}

impl AssetManifest {
    /// Parses and validates one `asset.toml` manifest.
    #[allow(clippy::should_implement_trait)]
    pub fn from_str(source: &str) -> Result<Self, ManifestError> {
        source.parse()
    }

    /// Returns the resolved [`AssetClass`], or `Err` if more than one class section
    /// is populated (use [`AssetManifest::validate`] to check the full manifest first).
    pub fn class(&self) -> Result<AssetClass, ManifestError> {
        match (
            self.building.is_some(),
            self.prop.is_some(),
            self.vehicle.is_some(),
            self.character.is_some(),
        ) {
            (true, false, false, false) => Ok(AssetClass::Building),
            (false, true, false, false) => Ok(AssetClass::Prop),
            (false, false, true, false) => Ok(AssetClass::Vehicle),
            (false, false, false, true) => Ok(AssetClass::Character),
            _ => Err(ManifestError::Validation(format!(
                "asset_id '{}': exactly one class section required \
                 ([building], [prop], [vehicle], or [character])",
                self.asset_id
            ))),
        }
    }

    /// Returns the fully-qualified asset ID `"pack_id:asset_id"`.
    pub fn qualified_id(&self, pack_id: &str) -> String {
        format!("{}:{}", pack_id, self.asset_id)
    }
}

impl std::str::FromStr for AssetManifest {
    type Err = ManifestError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        // `[windows]` is checked here and read where it is used (`AssetWindows`). Any other
        // manifest parses straight from its text, so that errors name their line.
        let mut table = toml::from_str::<toml::Table>(s)?;
        let windows = super::windows::AssetWindows::take(&mut table)?;
        let manifest: Self = match windows {
            Some(_) => table.try_into()?,
            None => toml::from_str(s)?,
        };
        manifest.validate()?;
        if windows.is_some() && manifest.building.is_none() {
            return Err(ManifestError::Validation(format!(
                "asset_id '{}': only a building has [windows]",
                manifest.asset_id
            )));
        }
        Ok(manifest)
    }
}
