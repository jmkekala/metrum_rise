// SPDX-License-Identifier: GPL-3.0-or-later

//! Building asset schema and frontage compatibility rules.

use super::{AnchorType, AssetManifest};
use serde::{Deserialize, Serialize};

const ANCHOR_FORWARD_UNIT_EPS: f32 = 0.02;
const DEFAULT_BUILDING_FRONTAGE_FORWARD: [f32; 3] = [0.0, 0.0, 1.0];

// ── Zone / land-use ───────────────────────────────────────────────────────────

/// Land-use category for a zoned building asset.
///
/// Maps onto [`crate::simulation::zoning::ZoneType`] during registry step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ZoneClass {
    /// Residential housing.
    Residential,
    /// Retail and services.
    Commercial,
    /// Manufacturing and logistics.
    Industrial,
    /// Office employment reserved for a later explicit extension.
    Office,
    /// Mixed residential/commercial use reserved for a later explicit extension.
    Mixed,
}

/// Placement contract for one building asset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlacementMode {
    /// Ordinary private building that participates in painted zoning legality and growth.
    ZonedPrivate,
    /// Explicitly placed building that stays outside painted zoning legality.
    Explicit,
}

// ── Building ──────────────────────────────────────────────────────────────────

/// Class-specific data for a building asset.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuildingData {
    /// Linear HDR window emission strength, 0..=10; zero disables window emission.
    #[serde(default = "BuildingData::default_window_brightness")]
    pub window_brightness: f32,
    /// Optional coordinated texture schemes shared by all parts and LODs.
    #[serde(default)]
    pub appearance: Option<super::BuildingAppearance>,
    /// How this building enters the world.
    #[serde(default = "default_placement_mode")]
    pub placement_mode: PlacementMode,
    /// Land-use category this building satisfies when placed through painted zoning.
    pub zone_type: Option<ZoneClass>,
    /// Density tier for painted-zoning legality.
    pub density: Option<String>,
    /// Footprint width in zoning cells (along the road).
    pub lot_width_cells: u16,
    /// Footprint depth in zoning cells (away from the road).
    pub lot_depth_cells: u16,
    /// Asset-local direction of the road-facing building frontage.
    ///
    /// Older manifests may omit this; in that case the main entrance anchor forward is used as
    /// the legacy frontage direction.
    #[serde(default)]
    pub frontage_forward: Option<[f32; 3]>,
    /// A retired key of the old zoning (`PARCEL-12`): parsed so older manifests load, read by
    /// nothing.
    pub min_zone_width_cells: Option<u16>,
    /// A retired key of the old zoning (`PARCEL-12`): parsed so older manifests load, read by
    /// nothing.
    pub min_zone_depth_cells: Option<u16>,
    /// Growth tier within the asset family identified by `asset_set`.
    /// `1` = base tier (default). Buildings without `asset_set` ignore this field.
    #[serde(default = "default_level")]
    pub level: u8,
    /// Maximum number of households this building can house. Required for residential zones.
    pub household_capacity: Option<u32>,
    /// Direct worker capacity for assets without an authored economy profile.
    ///
    /// When `economy_profile` is present, the profile's worker capacity is authoritative.
    pub worker_capacity: Option<u32>,
    /// Target floor area per household in square meters.
    pub flat_size_m2: Option<f32>,
    /// Service tier label used by demand weighting (e.g. `"standard"`, `"premium"`).
    pub service_class: Option<String>,
    /// Reference to an authored economy profile defined in the exported economy catalog.
    pub economy_profile: Option<String>,
    /// Resource extraction contract for explicitly placed extractor buildings.
    pub extractor: Option<BuildingExtractorData>,
    /// Renewable field-production contract for explicitly placed agricultural buildings.
    pub field: Option<BuildingFieldData>,
    /// An explicitly placed processor that a private owner runs as a grown factory is run
    /// (`ECON-66`). Read where the player places a building; the placed one is known by its zone
    /// and its profile's kind.
    #[serde(default)]
    pub private_business: bool,
    /// Hedge a spawned building lines its yard with; none when omitted.
    #[serde(default)]
    pub yard_hedge: Option<super::YardHedge>,
    /// Lawn areas a spawned building plants with trees or shrubs; none when omitted.
    #[serde(default)]
    pub yard_planting: Vec<super::YardPlanting>,
    /// The set of lot props the building takes on a generated plot beside its recipe's own
    /// (`PARCEL-92`, `[[prop.yard.use]]` `set`); only the recipe's when omitted.
    #[serde(default)]
    pub yard_set: Option<String>,
    /// Beds of the lot filled with rows of graves (`[[building.grave_beds]]`, `PARCEL-98`); none
    /// when omitted. Only a placed building's ([`PlacementMode::Explicit`]).
    #[serde(default)]
    pub grave_beds: Vec<super::GraveBed>,
    /// The bed of a log landing's lot on which its stock stands as stacks of logs
    /// (`[building.pile_bed]`, `ECON-82`); none when omitted. Only a placed building's whose
    /// profile harvests forest.
    #[serde(default)]
    pub pile_bed: Option<super::PileBed>,
    /// The strip along the front of a lot with a pile bed on which a truck called to the building
    /// stands, off its lane (`[building.pull_over]`, `ECON-82`); none when omitted: it stops at
    /// the kerb.
    #[serde(default)]
    pub pull_over: Option<super::PullOver>,
    /// A retired key of the old zoning (`ZONE-15`, retired by `PARCEL-12`): the lot side that
    /// fronted a corner asset's side street. Parsed so older manifests load and read only where
    /// the asset is registered, to keep such an asset out of growth
    /// (`AssetEntry::retired_corner_side`).
    #[serde(default)]
    pub corner_side: Option<CornerSide>,
}

/// The side of a corner asset's lot that fronts its side street (`ZONE-15`), seen from the
/// front street facing the building.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CornerSide {
    /// The side street runs along the lot's right side (asset +X for a +Z frontage).
    Right,
    /// The side street runs along the lot's left side (asset -X for a +Z frontage).
    Left,
}

impl CornerSide {
    /// The manifest's key for this side, `"right"` or `"left"`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Right => "right",
            Self::Left => "left",
        }
    }

    /// The outward axis of this side's lot edge for a front street whose outward axis is
    /// `front` (`[x, z]`): the frontage turned a quarter right, `[f.z, -f.x]`, for `right`.
    pub fn side_axis(self, front: [f32; 2]) -> [f32; 2] {
        match self {
            Self::Right => [front[1], -front[0]],
            Self::Left => [-front[1], front[0]],
        }
    }
}

/// Authored extraction behavior for one explicit industry building.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuildingExtractorData {
    /// Authored resource id this building extracts, such as `"coal"`.
    pub resource: String,
    /// Extraction area ownership mode. Version one supports `"player_polygon"`.
    pub area_mode: String,
}

/// Authored field-production behavior for one explicit agricultural building.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuildingFieldData {
    /// Authored resource id this building grows, such as `"grain"`.
    pub resource: String,
    /// Field area ownership mode. Version one supports `"player_polygon"`.
    pub area_mode: String,
}

fn default_placement_mode() -> PlacementMode {
    PlacementMode::ZonedPrivate
}

fn default_level() -> u8 {
    1
}

/// Whether a building of `households` dwellings is a home (`RENDER-108`): its yard has soft
/// paving edges without a kerb and no white bay lines, where every other lot keeps both. O(1).
pub fn is_home(residential: bool, households: u32) -> bool {
    residential && households == 1
}

impl BuildingData {
    /// Reference brightness for assets that do not author window lighting.
    pub const fn default_window_brightness() -> f32 {
        3.0
    }

    /// Interior area used by farms whose manifests omit farmhouse sizing.
    pub const DEFAULT_FARMHOUSE_AREA_M2: f32 = 120.0;

    /// Identifies explicit farms independently of authored zoning or housing capacity.
    pub(crate) fn is_field_producer(&self) -> bool {
        self.placement_mode == PlacementMode::Explicit
            && self
                .field
                .as_ref()
                .is_some_and(|field| !field.resource.trim().is_empty())
    }

    /// Farms provide one family home, a log landing, known by its pile bed, none (`ECON-82`);
    /// other buildings use their authored household slots.
    pub fn effective_household_capacity(&self) -> u32 {
        if self.pile_bed.is_some() {
            0
        } else if self.is_field_producer() {
            1
        } else {
            self.household_capacity.unwrap_or(0)
        }
    }

    /// Whether the building is a home as its yard is drawn: residential, of one dwelling
    /// ([`is_home`]).
    pub fn is_home(&self) -> bool {
        is_home(
            self.zone_type == Some(ZoneClass::Residential),
            self.effective_household_capacity(),
        )
    }

    /// Resolves farmhouse sizing while preserving an explicitly authored living area.
    pub(crate) fn effective_flat_size_m2(&self) -> f32 {
        self.flat_size_m2.unwrap_or_else(|| {
            if self.is_field_producer() {
                Self::DEFAULT_FARMHOUSE_AREA_M2
            } else {
                0.0
            }
        })
    }

    /// Returns `true` when this building participates in painted zoning.
    pub fn is_zoned_private(&self) -> bool {
        self.placement_mode == PlacementMode::ZonedPrivate
    }

    /// Returns the authored zoning density key when present.
    pub fn density_key(&self) -> Option<&str> {
        self.density.as_deref()
    }
}

/// The plan axis `[x, z]` of a frontage `forward`, each part -1, 0 or 1; `None` for one that is
/// not cardinal. O(1).
pub(crate) fn cardinal_axis([x, _, z]: [f32; 3]) -> Option<[f32; 2]> {
    let cardinal = |v: f32| {
        if v.abs() >= 1.0 - ANCHOR_FORWARD_UNIT_EPS {
            Some(v.signum())
        } else if v.abs() <= ANCHOR_FORWARD_UNIT_EPS {
            Some(0.0)
        } else {
            None
        }
    };
    Some([cardinal(x)?, cardinal(z)?])
}

impl AssetManifest {
    /// Whether the asset is a home ([`BuildingData::is_home`]). O(1).
    pub fn is_home(&self) -> bool {
        self.building.as_ref().is_some_and(BuildingData::is_home)
    }

    /// Returns the building frontage direction, with legacy driveway/entrance fallbacks.
    pub fn building_frontage_forward(&self) -> [f32; 3] {
        self.building
            .as_ref()
            .and_then(|building| building.frontage_forward)
            .or_else(|| self.legacy_driveway_frontage_forward())
            .or_else(|| {
                self.anchors
                    .iter()
                    .find(|anchor| {
                        anchor.anchor_type == AnchorType::Entrance && anchor.name == "main"
                    })
                    .map(|anchor| anchor.forward)
            })
            .unwrap_or(DEFAULT_BUILDING_FRONTAGE_FORWARD)
    }

    fn legacy_driveway_frontage_forward(&self) -> Option<[f32; 3]> {
        self.anchors
            .iter()
            .find(|anchor| anchor.anchor_type == AnchorType::Driveway)
            .and_then(|anchor| {
                let [x, _, z] = anchor.forward;
                let horizontal_len = (x * x + z * z).sqrt();
                (horizontal_len > ANCHOR_FORWARD_UNIT_EPS)
                    .then(|| [-x / horizontal_len, 0.0, -z / horizontal_len])
            })
    }

    /// The lot's front edge, facing the street, in asset-local `[x, z]`: its outward unit
    /// normal (the frontage) and its distance from the lot centre. `None` for a non-building and
    /// for a frontage that is not cardinal. O(1).
    pub fn front_edge(&self) -> Option<([f32; 2], f32)> {
        let building = self.building.as_ref()?;
        let outward = cardinal_axis(self.building_frontage_forward())?;
        let half = [
            f32::from(building.lot_width_cells) * 5.0,
            f32::from(building.lot_depth_cells) * 5.0,
        ];
        Some((outward, outward[0].abs() * half[0] + outward[1].abs() * half[1]))
    }

    /// Whether `position` lies on the lot's front edge ([`Self::front_edge`]), within `eps`
    /// metres. O(1).
    pub(crate) fn on_front_edge(&self, position: [f32; 3], eps: f32) -> bool {
        self.front_edge().is_some_and(|(n, d)| {
            (n[0] * position[0] + n[1] * position[2] - d).abs() <= eps
        })
    }
}
