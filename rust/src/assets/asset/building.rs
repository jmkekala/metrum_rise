// SPDX-License-Identifier: GPL-3.0-or-later

//! Building asset schema and frontage compatibility rules.

use super::{AnchorStreet, AnchorType, AssetManifest};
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
    /// Minimum zoned width accepted for this building. Defaults to `lot_width_cells`.
    pub min_zone_width_cells: Option<u16>,
    /// Minimum zoned depth accepted for this building. Defaults to `lot_depth_cells`.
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
    /// Hedge a spawned building lines its yard with; none when omitted.
    #[serde(default)]
    pub yard_hedge: Option<super::YardHedge>,
    /// Lawn areas a spawned building plants with trees or shrubs; none when omitted.
    #[serde(default)]
    pub yard_planting: Vec<super::YardPlanting>,
    /// How cars reach this lot's parking places (`PARK-24`): absent routes a place along the lot's
    /// drive lines when its straight path fails. Temporary: only the test pack sets it, to keep
    /// the populated fixtures still until the `PARK-07` rebaseline removes it.
    #[serde(default)]
    pub car_routes: Option<CarRoutes>,
    /// The lot side fronting a side street when this is a corner asset (`ZONE-15`): seen from
    /// the front street facing the building, `right` is asset +X when the frontage is +Z.
    /// Absent for an ordinary asset; zoned-private only. A corner asset grows only on a corner
    /// lot of exactly its size with a road on that side; it is never mirrored.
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

    /// The side named `name` (`"right"` or `"left"`), or `None`.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "right" => Some(Self::Right),
            "left" => Some(Self::Left),
            _ => None,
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

/// A pin on how cars reach a lot's parking places (`PARK-24`). Temporary, with
/// [`BuildingData::car_routes`]: removed at the `PARK-07` rebaseline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CarRoutes {
    /// Only the straight path from a Driveway (or the street for a street-edge place), as before
    /// `PARK-24`: a place it does not prove stays rejected.
    Direct,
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

impl BuildingData {
    /// Reference brightness for assets that do not author window lighting.
    pub const fn default_window_brightness() -> f32 {
        3.0
    }

    /// Interior area used by farms whose manifests omit farmhouse sizing.
    pub(crate) const DEFAULT_FARMHOUSE_AREA_M2: f32 = 120.0;

    /// Identifies explicit farms independently of authored zoning or housing capacity.
    pub(crate) fn is_field_producer(&self) -> bool {
        self.placement_mode == PlacementMode::Explicit
            && self
                .field
                .as_ref()
                .is_some_and(|field| !field.resource.trim().is_empty())
    }

    /// Farms provide one family home; other buildings use their authored household slots.
    pub(crate) fn effective_household_capacity(&self) -> u32 {
        if self.is_field_producer() {
            1
        } else {
            self.household_capacity.unwrap_or(0)
        }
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

    /// Returns the minimum zoned width for this building.
    pub fn effective_min_zone_width_cells(&self) -> u16 {
        self.min_zone_width_cells.unwrap_or(self.lot_width_cells)
    }

    /// Returns the minimum zoned depth for this building.
    pub fn effective_min_zone_depth_cells(&self) -> u16 {
        self.min_zone_depth_cells.unwrap_or(self.lot_depth_cells)
    }
}

impl AssetManifest {
    /// Returns the building frontage direction, with legacy driveway/entrance fallbacks.
    pub(crate) fn building_frontage_forward(&self) -> [f32; 3] {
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

    /// The lot edge facing `street` (`ZONE-15`), in asset-local `[x, z]`: its outward unit
    /// normal and its distance from the lot centre. The front street's edge is the frontage
    /// edge; a corner asset's side street's edge is the lot side on its `corner_side` (the
    /// frontage turned a quarter right, `[f.z, -f.x]`, for `right`). `None` for a side street
    /// of an ordinary asset, for a non-building and for a frontage that is not cardinal. O(1).
    pub(crate) fn street_edge(&self, street: AnchorStreet) -> Option<([f32; 2], f32)> {
        let building = self.building.as_ref()?;
        let [x, _, z] = self.building_frontage_forward();
        let cardinal = |v: f32| {
            if v.abs() >= 1.0 - ANCHOR_FORWARD_UNIT_EPS {
                Some(v.signum())
            } else if v.abs() <= ANCHOR_FORWARD_UNIT_EPS {
                Some(0.0)
            } else {
                None
            }
        };
        let front = [cardinal(x)?, cardinal(z)?];
        let outward = match street {
            AnchorStreet::Front => front,
            AnchorStreet::Side => building.corner_side?.side_axis(front),
        };
        let half = [
            f32::from(building.lot_width_cells) * 5.0,
            f32::from(building.lot_depth_cells) * 5.0,
        ];
        Some((outward, outward[0].abs() * half[0] + outward[1].abs() * half[1]))
    }

    /// The street whose lot edge `position` lies on (`ZONE-15`), within `eps` metres: the front
    /// street first, then a corner asset's side street. `None` off both edges. O(1).
    pub(crate) fn lot_edge_street(&self, position: [f32; 3], eps: f32) -> Option<AnchorStreet> {
        [AnchorStreet::Front, AnchorStreet::Side]
            .into_iter()
            .find(|&street| {
                self.street_edge(street).is_some_and(|(n, d)| {
                    (n[0] * position[0] + n[1] * position[2] - d).abs() <= eps
                })
            })
    }
}
