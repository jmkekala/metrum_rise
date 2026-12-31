// SPDX-License-Identifier: GPL-3.0-or-later

//! Structural and semantic asset manifest validation.

use super::{
    Anchor, AnchorType, AssetManifest, BuildingData, LodEntry, MAIN_ENTRANCE, MeshPart,
    PlacementMode, SiteSurface, ZoneClass,
};
use crate::assets::{ManifestError, is_valid_asset_id};

/// Side of a zoning cell in metres, the grid that asset lots are measured in.
pub const ZONE_CELL_M: f32 = 10.0;
const ANCHOR_FORWARD_UNIT_EPS: f32 = 0.02;
const ANCHOR_LOT_EPS_M: f32 = 0.001;
pub(crate) const ANCHOR_FRONTAGE_EDGE_EPS_M: f32 = 0.05;
// How near a setback surface's farthest vertex must come to the lot's front line (`BUILD-05`):
// the site's paving run-on rule (`LOT_LINE_EPS_M`, `allocator/site/derive.rs`).
const SETBACK_FRONT_EPS_M: f32 = 0.25;
/// The shortest setback drive or walk (`BUILD-05`): a marked surface must reach at least this
/// far behind the lot's front line. On a shorter one the pad's front lies in the 2 m front
/// tie-in strip, or the eased ramp's grade changes too fast at the cap (`2 c / L` over 0.5 m).
pub(crate) const SETBACK_MIN_RUN_M: f32 = 3.0;

/// The most points a loading bay's way in or way out holds (`PARK-21`): its gate's road
/// connection and approach and the stop, and at most 21 waypoints between them. The tick walks
/// it with the lane point before it, so a truck's access path has at most 25 points.
pub const MAX_ROUTE_POINTS: usize = 24;

impl AssetManifest {
    /// Validates structural and semantic constraints.
    ///
    /// Checks that:
    /// - `asset_id` is valid dot-separated kebab segments.
    /// - Exactly one class section is populated.
    /// - `display_name` is non-empty.
    /// - Building lot dimensions are non-zero when present.
    /// - A vehicle fits its body class box and carries its wheels, lamps and four tiers.
    pub fn validate(&self) -> Result<(), ManifestError> {
        if !is_valid_asset_id(&self.asset_id) {
            return Err(ManifestError::Validation(format!(
                "invalid asset_id '{}': must be dot-separated segments of lowercase \
                 letters, digits, and underscores",
                self.asset_id
            )));
        }
        if self.display_name.is_empty() {
            return Err(ManifestError::Validation(format!(
                "asset_id '{}': display_name must not be empty",
                self.asset_id
            )));
        }

        if let Some(icon) = &self.icon
            && (icon.contains('.') || !is_valid_asset_id(icon))
        {
            return Err(ManifestError::Validation(format!(
                "asset_id '{}': icon '{icon}' must be lowercase letters, digits and underscores",
                self.asset_id
            )));
        }

        // Enforce exactly one class section.
        let _ = self.class()?;

        for anchor in &self.anchors {
            validate_anchor_common(&self.asset_id, anchor)?;
            validate_anchor_route(&self.asset_id, &self.anchors, anchor)?;
        }

        if let Some(b) = &self.building {
            if !b.window_brightness.is_finite() || !(0.0..=10.0).contains(&b.window_brightness) {
                return Err(ManifestError::Validation(
                    "window_brightness must be finite and between 0 and 10".into(),
                ));
            }
            if let Some(appearance) = &b.appearance {
                appearance
                    .validate(&self.mesh_parts)
                    .map_err(ManifestError::Validation)?;
            }
            if !self.lods.is_empty() {
                return Err(ManifestError::Validation(format!(
                    "asset_id '{}': building assets use [[mesh_parts]] with [[mesh_parts.lods]]; top-level [[lods]] is not valid",
                    self.asset_id
                )));
            }
            validate_building_mesh_parts(&self.asset_id, &self.mesh_parts)?;
            if b.lot_width_cells == 0 || b.lot_depth_cells == 0 {
                return Err(ManifestError::Validation(format!(
                    "asset_id '{}': lot_width_cells and lot_depth_cells must be > 0",
                    self.asset_id
                )));
            }
            if b.level == 0 {
                return Err(ManifestError::Validation(format!(
                    "asset_id '{}': level must be >= 1",
                    self.asset_id
                )));
            }
            if let Some(area) = b.flat_size_m2
                && (!area.is_finite() || area < 0.0)
            {
                return Err(ManifestError::Validation(format!(
                    "asset_id '{}': flat_size_m2 must be finite and >= 0",
                    self.asset_id
                )));
            }
            if let Some(frontage_forward) = b.frontage_forward {
                validate_building_frontage_forward(&self.asset_id, frontage_forward)?;
            }
            let frontage_forward = self.building_frontage_forward();
            if b.private_business
                && (b.placement_mode != PlacementMode::Explicit
                    || b.economy_profile.is_none()
                    || b.extractor.is_some()
                    || b.field.is_some()
                    || b.service_class.is_some()
                    || self.asset_set.is_some())
            {
                return Err(ManifestError::Validation(format!(
                    "asset_id '{}': private_business requires placement_mode = \"explicit\" and economy_profile, without extractor, field, service_class or asset_set",
                    self.asset_id
                )));
            }
            match b.placement_mode {
                PlacementMode::ZonedPrivate => {
                    if b.extractor.is_some() || b.field.is_some() {
                        return Err(ManifestError::Validation(format!(
                            "asset_id '{}': extractor and field metadata require explicit placement",
                            self.asset_id
                        )));
                    }
                    let Some(zone_type) = b.zone_type else {
                        return Err(ManifestError::Validation(format!(
                            "asset_id '{}': zoned_private buildings require zone_type",
                            self.asset_id
                        )));
                    };
                    let Some(density) = b.density_key() else {
                        return Err(ManifestError::Validation(format!(
                            "asset_id '{}': zoned_private buildings require density",
                            self.asset_id
                        )));
                    };
                    if density.trim().is_empty() {
                        return Err(ManifestError::Validation(format!(
                            "asset_id '{}': density must not be empty",
                            self.asset_id
                        )));
                    }
                    match zone_type {
                        ZoneClass::Residential => {
                            if b.household_capacity.is_none() {
                                return Err(ManifestError::Validation(format!(
                                    "asset_id '{}': residential zoned_private buildings require household_capacity",
                                    self.asset_id
                                )));
                            }
                            if b.worker_capacity.is_some() {
                                return Err(ManifestError::Validation(format!(
                                    "asset_id '{}': residential zoned_private buildings must not use worker_capacity",
                                    self.asset_id
                                )));
                            }
                        }
                        ZoneClass::Commercial | ZoneClass::Industrial => {
                            // `PARCEL-82`: industry has one land use, at low density
                            if zone_type == ZoneClass::Industrial && density != "low" {
                                return Err(ManifestError::Validation(format!(
                                    "asset_id '{}': industrial zoned_private buildings must use density \"low\" (industry has one land use), not \"{density}\"",
                                    self.asset_id
                                )));
                            }
                            if b.worker_capacity.is_none() && b.economy_profile.is_none() {
                                return Err(ManifestError::Validation(format!(
                                    "asset_id '{}': commercial and industrial zoned_private buildings require worker_capacity or economy_profile",
                                    self.asset_id
                                )));
                            }
                        }
                        ZoneClass::Office | ZoneClass::Mixed => {
                            return Err(ManifestError::Validation(format!(
                                "asset_id '{}': office and mixed are reserved future extensions outside the baseline shipped building contract",
                                self.asset_id
                            )));
                        }
                    }
                }
                PlacementMode::Explicit => {
                    if b.zone_type.is_some() || b.density.is_some() {
                        return Err(ManifestError::Validation(format!(
                            "asset_id '{}': explicit buildings must not declare zone_type or density",
                            self.asset_id
                        )));
                    }
                    if b.extractor.is_some() && b.field.is_some() {
                        return Err(ManifestError::Validation(format!(
                            "asset_id '{}': explicit buildings cannot declare both extractor and field metadata",
                            self.asset_id
                        )));
                    }
                    if let Some(extractor) = &b.extractor {
                        if extractor.resource.trim().is_empty() {
                            return Err(ManifestError::Validation(format!(
                                "asset_id '{}': building.extractor.resource must not be empty",
                                self.asset_id
                            )));
                        }
                        if extractor.area_mode.trim() != "player_polygon" {
                            return Err(ManifestError::Validation(format!(
                                "asset_id '{}': building.extractor.area_mode must be \"player_polygon\"",
                                self.asset_id
                            )));
                        }
                        if b.economy_profile.is_none() {
                            return Err(ManifestError::Validation(format!(
                                "asset_id '{}': extractor buildings require economy_profile",
                                self.asset_id
                            )));
                        }
                    }
                    if let Some(field) = &b.field {
                        if field.resource.trim().is_empty() {
                            return Err(ManifestError::Validation(format!(
                                "asset_id '{}': building.field.resource must not be empty",
                                self.asset_id
                            )));
                        }
                        if field.area_mode.trim() != "player_polygon" {
                            return Err(ManifestError::Validation(format!(
                                "asset_id '{}': building.field.area_mode must be \"player_polygon\"",
                                self.asset_id
                            )));
                        }
                        if b.economy_profile.is_none() {
                            return Err(ManifestError::Validation(format!(
                                "asset_id '{}': field buildings require economy_profile",
                                self.asset_id
                            )));
                        }
                    }
                }
            }

            let mut main_entrance_count = 0usize;
            for anchor in &self.anchors {
                validate_building_anchor_position(&self.asset_id, b, anchor)?;
                match anchor.anchor_type {
                    AnchorType::Entrance if anchor.name == MAIN_ENTRANCE => {
                        main_entrance_count += 1;
                    }
                    AnchorType::Entrance => validate_dwelling_entrance(self, b, anchor)?,
                    AnchorType::LoadingDoor => validate_loading_door(&self.asset_id, anchor)?,
                    AnchorType::ServiceDoor => validate_service_door(self, anchor)?,
                    AnchorType::Helipad => validate_positive_anchor_field(
                        &self.asset_id,
                        anchor,
                        "length_m",
                        anchor.length_m,
                    )?,
                    AnchorType::AmbulanceBay => {
                        let has = |kind| self.anchors.iter().any(|a| a.anchor_type == kind);
                        if !has(AnchorType::Driveway) || !has(AnchorType::ServiceDoor) {
                            return Err(ManifestError::Validation(format!(
                                "asset_id '{}': ambulance_bay anchor '{}' needs a driveway to come in by and a service_door to unload at",
                                self.asset_id, anchor.name
                            )));
                        }
                    }
                    AnchorType::Driveway => {
                        validate_positive_anchor_field(
                            &self.asset_id,
                            anchor,
                            "width_m",
                            anchor.width_m,
                        )?;
                        validate_building_driveway_frontage_edge(
                            self,
                            b,
                            anchor,
                            frontage_forward,
                        )?;
                        validate_building_site_anchor_footprint(&self.asset_id, b, anchor)?;
                    }
                    AnchorType::Parking | AnchorType::LoadingBay => {
                        validate_positive_anchor_field(
                            &self.asset_id,
                            anchor,
                            "width_m",
                            anchor.width_m,
                        )?;
                        validate_positive_anchor_field(
                            &self.asset_id,
                            anchor,
                            "length_m",
                            anchor.length_m,
                        )?;
                        validate_building_site_anchor_footprint(&self.asset_id, b, anchor)?;
                    }
                }
            }
            if main_entrance_count != 1 {
                return Err(ManifestError::Validation(format!(
                    "asset_id '{}': building assets require exactly one [[anchors]] entry with type = \"entrance\" and name = \"main\"",
                    self.asset_id
                )));
            }
            for surface in &self.site_surfaces {
                validate_building_site_surface(self, b, surface)?;
            }
            if b.yard_set.as_deref().is_some_and(|set| !super::id_ok(set)) {
                return Err(ManifestError::Validation(format!(
                    "asset_id '{}': yard_set must be an id of lowercase letters, digits and underscores",
                    self.asset_id
                )));
            }
            b.validate_grave_beds(self)?;
            b.validate_pile_bed(self)?;
            b.validate_pull_over(self)?;
            for area in &b.yard_planting {
                validate_lot_polygon(
                    &self.asset_id,
                    b,
                    "yard planting area",
                    &area.name,
                    &area.vertices,
                )?;
            }
        } else if !self.mesh_parts.is_empty() {
            return Err(ManifestError::Validation(format!(
                "asset_id '{}': [[mesh_parts]] is only valid for building assets",
                self.asset_id
            )));
        } else if !self.site_surfaces.is_empty() {
            return Err(ManifestError::Validation(format!(
                "asset_id '{}': [[site_surfaces]] is only valid for building assets",
                self.asset_id
            )));
        }

        if self.building.is_none() && !self.lods.is_empty() {
            validate_lods(&self.asset_id, None, &self.lods)?;
        }
        if let Some(vehicle) = &self.vehicle {
            vehicle.validate(&self.asset_id, self.lods.len())?;
            validate_vehicle_tiers(&self.asset_id, &self.lods)?;
        }
        if let Some(prop) = &self.prop
            && prop
                .bounding_size_m
                .iter()
                .any(|dimension| !dimension.is_finite() || *dimension < 0.0)
        {
            return Err(ManifestError::Validation(format!(
                "asset_id '{}': prop bounds must be finite and nonnegative",
                self.asset_id
            )));
        }
        if let Some(line) = self.prop_line() {
            line.validate(&self.asset_id)?;
        }
        if let Some(prop) = &self.prop
            && let Some(yard) = &prop.yard
        {
            if prop.line.is_some() {
                return Err(ManifestError::Validation(format!(
                    "asset_id '{}': a prop is a line piece or a yard prop, not both",
                    self.asset_id
                )));
            }
            yard.validate(&self.asset_id, prop.bounding_size_m)?;
        }
        if let Some(prop) = &self.prop
            && let Some(row) = &prop.grave_row
        {
            if prop.line.is_some() || prop.yard.is_some() {
                return Err(ManifestError::Validation(format!(
                    "asset_id '{}': a grave row is no line piece and no yard prop",
                    self.asset_id
                )));
            }
            row.validate(&self.asset_id, prop.bounding_size_m)?;
        }
        if let Some(prop) = &self.prop
            && let Some(stack) = &prop.log_stack
        {
            if prop.line.is_some() || prop.yard.is_some() || prop.grave_row.is_some() {
                return Err(ManifestError::Validation(format!(
                    "asset_id '{}': a log stack is no line piece, no yard prop and no grave row",
                    self.asset_id
                )));
            }
            stack.validate(&self.asset_id, prop.bounding_size_m)?;
        }

        Ok(())
    }
}

// An entrance other than the main one (`PARCEL-13` round P13f): one a dwelling, on a building of
// several dwellings, named, its name unique among the entrances, and no more entrances than
// households, the main one among them. The main entrance stays the one `entrance` named `main`,
// so `main_entrance_anchor` answers as before for every asset. O(anchors).
fn validate_dwelling_entrance(
    manifest: &AssetManifest,
    building: &BuildingData,
    anchor: &Anchor,
) -> Result<(), ManifestError> {
    let fail = |message: String| {
        Err(ManifestError::Validation(format!(
            "asset_id '{}': entrance anchor '{}' {message}",
            manifest.asset_id, anchor.name
        )))
    };
    let households = building.effective_household_capacity();
    if households < 2 {
        return fail(format!(
            "is not allowed: a building states one entrance, named \"{MAIN_ENTRANCE}\", unless it holds several dwellings (one entrance a dwelling); use type = \"driveway\", \"parking\", \"loading_bay\" or \"loading_door\" for other access points"
        ));
    }
    if anchor.name.trim().is_empty() {
        return fail("needs a name: each dwelling's entrance is named".into());
    }
    let named = (manifest.entrances()).filter(|a| a.name.trim() == anchor.name.trim()).count();
    if named > 1 {
        return fail(format!("is named by {named} entrances; give each its own name"));
    }
    let entrances = manifest.entrances().count();
    if entrances > households as usize {
        return fail(format!(
            "is one of {entrances} entrances on a building of {households} households: at most one a dwelling"
        ));
    }
    if anchor.width_m.is_some() || anchor.length_m.is_some() || anchor.vehicle_class.is_some() {
        return fail("has a width, length or vehicle_class, which a dwelling's entrance does not carry".into());
    }
    Ok(())
}

/// The narrowest loading door: the freight class's body (`parking/validation.rs` `CLASS_TABLE`),
/// whose tail stands at the door.
pub(crate) fn min_loading_door_width_m() -> f32 {
    crate::simulation::parking::validation::ProofClass::Freight.proof().body_width
}

// A loading door (`PARCEL-13` round P13f): a horizontal forward out of its wall, a width a truck's
// tail fits ([`min_loading_door_width_m`]), class `freight` or none, and nothing of a bay (its
// length, routes, exit and stand belong to the dock the recipe makes; `validate_anchor_route`
// refuses the routes, exit and stand). On the wall within `DOOR_WALL_TOLERANCE_M` needs the
// model's bounds: the asset tool's check and the draft's acceptance test it. O(1).
fn validate_loading_door(asset_id: &str, anchor: &Anchor) -> Result<(), ManifestError> {
    let fail = |message: String| {
        Err(ManifestError::Validation(format!(
            "asset_id '{asset_id}': loading_door anchor '{}' {message}",
            anchor.name
        )))
    };
    let least = min_loading_door_width_m();
    match anchor.width_m {
        Some(width) if width.is_finite() && width >= least => {}
        width => {
            return fail(format!(
                "has width_m {width:?}: a loading door needs a width of at least {least} m, the freight body's"
            ));
        }
    }
    if anchor.forward[1].abs() > ANCHOR_FORWARD_UNIT_EPS {
        return fail("must face horizontally out of its wall".into());
    }
    if anchor.length_m.is_some() {
        return fail("has a length_m: a loading door is a door; the recipe makes its dock".into());
    }
    if (anchor.vehicle_class.as_deref()).is_some_and(|class| class.trim() != "freight") {
        return fail("has a vehicle_class other than freight".into());
    }
    Ok(())
}

// A service door (`PARCEL-13` round P13m): a walked door of the ground storey other than an
// entrance, named (unique among the service doors), facing horizontally out of its wall, with
// nothing but its point and facing (no width, length, class or street; `validate_anchor_route`
// refuses the routes, exit and stand). On the wall within `DOOR_WALL_TOLERANCE_M` needs the
// model's bounds: the asset tool's check and the draft's acceptance test it. O(anchors).
fn validate_service_door(manifest: &AssetManifest, anchor: &Anchor) -> Result<(), ManifestError> {
    let fail = |message: String| {
        Err(ManifestError::Validation(format!(
            "asset_id '{}': service_door anchor '{}' {message}",
            manifest.asset_id, anchor.name
        )))
    };
    if anchor.name.trim().is_empty() {
        return fail("needs a name: each service door is named".into());
    }
    let named = (manifest.anchors.iter())
        .filter(|a| a.anchor_type == AnchorType::ServiceDoor && a.name.trim() == anchor.name.trim())
        .count();
    if named > 1 {
        return fail(format!("is named by {named} service doors; give each its own name"));
    }
    if anchor.forward[1].abs() > ANCHOR_FORWARD_UNIT_EPS {
        return fail("must face horizontally out of its wall".into());
    }
    if anchor.width_m.is_some() || anchor.length_m.is_some() || anchor.vehicle_class.is_some() {
        return fail("has a width, length or vehicle_class, which a service door does not carry".into());
    }
    Ok(())
}

fn validate_positive_anchor_field(
    asset_id: &str,
    anchor: &Anchor,
    field_name: &str,
    value: Option<f32>,
) -> Result<(), ManifestError> {
    let Some(value) = value else {
        return Err(ManifestError::Validation(format!(
            "asset_id '{}': anchor '{}' with type = \"{:?}\" requires positive {}",
            asset_id, anchor.name, anchor.anchor_type, field_name
        )));
    };
    if !value.is_finite() || value <= 0.0 {
        return Err(ManifestError::Validation(format!(
            "asset_id '{}': anchor '{}' has invalid {} {}; expected a positive finite value",
            asset_id, anchor.name, field_name, value
        )));
    }
    Ok(())
}

fn validate_anchor_common(asset_id: &str, anchor: &Anchor) -> Result<(), ManifestError> {
    validate_finite_vec3(
        asset_id,
        "anchor",
        &anchor.name,
        "position",
        anchor.position,
    )?;
    validate_anchor_forward(asset_id, anchor)?;
    if let Some(vehicle_class) = anchor.vehicle_class.as_deref() {
        validate_anchor_vehicle_class(asset_id, anchor, vehicle_class)?;
    }
    super::door_steps::validate(asset_id, anchor)
}

// A loading bay's drive-through fields (`PARK-21`): only a loading bay carries them (a parking
// spot its own `route_in` alone, `PARK-26`), its
// waypoints are finite and fit a route of `MAX_ROUTE_POINTS`, `route_out` needs an `exit`, and
// the exit names exactly one Driveway of the asset. Whether that Driveway is a gate and the
// route proves is the lot proof's to say. A stand (`PARK-23`) is a loading bay's too, and a bay
// a truck backs into names no exit: the truck leaves it forward by the way it backed in, so it
// cannot also leave through the bay's far end. O(anchors + waypoints).
fn validate_anchor_route(
    asset_id: &str,
    anchors: &[Anchor],
    anchor: &Anchor,
) -> Result<(), ManifestError> {
    let fail = |message: String| {
        Err(ManifestError::Validation(format!(
            "asset_id '{asset_id}': anchor '{}' {message}",
            anchor.name
        )))
    };
    if anchor.stand.is_some() && anchor.anchor_type != AnchorType::LoadingBay {
        return fail("has a stand, which only a loading_bay may carry".into());
    }
    if anchor.backs_in() && anchor.exit.is_some() {
        return fail(
            "has stand = \"tail_in\" and an exit: a truck that backs into its bay leaves it forward the way it came in, so the bay names no exit"
                .into(),
        );
    }
    let authored = anchor.exit.is_some() || !anchor.route_in.is_empty() || !anchor.route_out.is_empty();
    if !authored {
        return Ok(());
    }
    // A parking spot may carry its own way in (`PARK-26`); a car leaves along it, by no exit.
    if anchor.anchor_type == AnchorType::Parking {
        if anchor.exit.is_some() || !anchor.route_out.is_empty() {
            return fail(
                "has exit or route_out, which only a loading_bay may carry: a car leaves its spot along its route_in"
                    .into(),
            );
        }
    } else if anchor.anchor_type != AnchorType::LoadingBay {
        return fail("has exit, route_in or route_out, which only a loading_bay may carry".into());
    }
    let most = MAX_ROUTE_POINTS - 3;
    for (key, route) in [("route_in", &anchor.route_in), ("route_out", &anchor.route_out)] {
        if route.iter().flatten().any(|v| !v.is_finite()) {
            return fail(format!("has a {key} waypoint that is not finite"));
        }
        if route.len() > most {
            return fail(format!(
                "has {} {key} waypoints; at most {most} fit a route of {MAX_ROUTE_POINTS} points with its gate and stop",
                route.len()
            ));
        }
    }
    match anchor.exit.as_deref().map(str::trim) {
        None if !anchor.route_out.is_empty() => {
            fail("has route_out without an exit; name the Driveway it leaves by".into())
        }
        None => Ok(()),
        Some("") => fail("has an empty exit; name the Driveway it leaves by".into()),
        Some(exit) => {
            let named = anchors
                .iter()
                .filter(|a| a.anchor_type == AnchorType::Driveway && a.name.trim() == exit)
                .count();
            match named {
                1 => Ok(()),
                0 => fail(format!("exit '{exit}' names no Driveway of the asset")),
                _ => fail(format!("exit '{exit}' names {named} Driveways; give each Driveway its own name")),
            }
        }
    }
}

fn validate_finite_vec3(
    asset_id: &str,
    owner_kind: &str,
    owner_name: &str,
    field_name: &str,
    value: [f32; 3],
) -> Result<(), ManifestError> {
    if value.iter().any(|component| !component.is_finite()) {
        return Err(ManifestError::Validation(format!(
            "asset_id '{}': {} '{}' has invalid {} {:?}; expected finite values",
            asset_id, owner_kind, owner_name, field_name, value
        )));
    }
    Ok(())
}

fn validate_anchor_forward(asset_id: &str, anchor: &Anchor) -> Result<(), ManifestError> {
    validate_finite_vec3(asset_id, "anchor", &anchor.name, "forward", anchor.forward)?;
    let [x, y, z] = anchor.forward;
    let length = (x * x + y * y + z * z).sqrt();
    if length <= ANCHOR_FORWARD_UNIT_EPS || (length - 1.0).abs() > ANCHOR_FORWARD_UNIT_EPS {
        return Err(ManifestError::Validation(format!(
            "asset_id '{}': anchor '{}' forward {:?} must be a non-zero unit vector",
            asset_id, anchor.name, anchor.forward
        )));
    }
    Ok(())
}

fn validate_building_frontage_forward(
    asset_id: &str,
    forward: [f32; 3],
) -> Result<(), ManifestError> {
    if forward.iter().any(|component| !component.is_finite()) {
        return Err(ManifestError::Validation(format!(
            "asset_id '{}': building frontage_forward {:?} must contain finite values",
            asset_id, forward
        )));
    }
    let [x, y, z] = forward;
    let length = (x * x + y * y + z * z).sqrt();
    let horizontal_length = (x * x + z * z).sqrt();
    if length <= ANCHOR_FORWARD_UNIT_EPS
        || (length - 1.0).abs() > ANCHOR_FORWARD_UNIT_EPS
        || horizontal_length <= ANCHOR_FORWARD_UNIT_EPS
        || y.abs() > ANCHOR_FORWARD_UNIT_EPS
    {
        return Err(ManifestError::Validation(format!(
            "asset_id '{}': building frontage_forward {:?} must be a horizontal unit vector",
            asset_id, forward
        )));
    }
    Ok(())
}

fn validate_anchor_vehicle_class(
    asset_id: &str,
    anchor: &Anchor,
    vehicle_class: &str,
) -> Result<(), ManifestError> {
    match vehicle_class.trim() {
        "car" | "freight" | "service" => Ok(()),
        // A dock a truck and trailer drives through (`PARK-49`); its gates are `freight`.
        "combination" if anchor.anchor_type == AnchorType::LoadingBay => Ok(()),
        "combination" => Err(ManifestError::Validation(format!(
            "asset_id '{}': anchor '{}' has vehicle_class 'combination', which only a loading_bay may carry",
            asset_id, anchor.name
        ))),
        other => Err(ManifestError::Validation(format!(
            "asset_id '{}': anchor '{}' has invalid vehicle_class '{}'; expected car, freight, service, or combination for a loading_bay",
            asset_id, anchor.name, other
        ))),
    }
}

fn validate_building_anchor_position(
    asset_id: &str,
    building: &BuildingData,
    anchor: &Anchor,
) -> Result<(), ManifestError> {
    let half_width = f32::from(building.lot_width_cells) * ZONE_CELL_M * 0.5;
    let half_depth = f32::from(building.lot_depth_cells) * ZONE_CELL_M * 0.5;
    let [x, _, z] = anchor.position;
    if x.abs() > half_width + ANCHOR_LOT_EPS_M || z.abs() > half_depth + ANCHOR_LOT_EPS_M {
        return Err(ManifestError::Validation(format!(
            "asset_id '{}': anchor '{}' position [{}, {}, {}] is outside the building lot bounds +/-{}m x +/-{}m",
            asset_id,
            anchor.name,
            anchor.position[0],
            anchor.position[1],
            anchor.position[2],
            half_width,
            half_depth
        )));
    }
    Ok(())
}

/// The plan rectangle `[x, z]` a driveway, parking or loading anchor claims, in asset-local
/// metres: its width across `forward`, its length along it from the anchor position. `None`
/// for other anchors and for a forward without a horizontal part. Constant work.
pub fn site_anchor_footprint(anchor: &Anchor) -> Option<[[f32; 2]; 4]> {
    let (anchor_width, anchor_length) = match anchor.anchor_type {
        AnchorType::Driveway => driveway_extent(anchor.width_m.unwrap_or(0.0)),
        AnchorType::Parking | AnchorType::LoadingBay => (
            anchor.width_m.unwrap_or(0.0),
            anchor.length_m.unwrap_or(0.0),
        ),
        _ => return None,
    };
    anchor_rectangle(anchor.position, anchor.forward, anchor_width, anchor_length)
}

/// The width and length a Driveway of authored width `width` claims: the length 1.4 widths, at
/// least 1.5 m. O(1).
pub(crate) fn driveway_extent(width: f32) -> (f32, f32) {
    (width, (width * 1.4).max(1.5))
}

/// The plan rectangle `[x, z]` of `width` across `forward` and `length` along it from
/// `position`, asset-local; `None` for a forward without a horizontal part. O(1).
pub(crate) fn anchor_rectangle(
    position: [f32; 3],
    forward: [f32; 3],
    anchor_width: f32,
    anchor_length: f32,
) -> Option<[[f32; 2]; 4]> {
    let [forward_x, _, forward_z] = forward;
    let horizontal_len = (forward_x * forward_x + forward_z * forward_z).sqrt();
    if horizontal_len <= ANCHOR_FORWARD_UNIT_EPS {
        return None;
    }
    let fwd_x = forward_x / horizontal_len;
    let fwd_z = forward_z / horizontal_len;
    let side_x = -fwd_z;
    let side_z = fwd_x;
    let half_anchor_width = anchor_width * 0.5;
    let offsets = [
        (-side_x * half_anchor_width, -side_z * half_anchor_width),
        (side_x * half_anchor_width, side_z * half_anchor_width),
        (
            side_x * half_anchor_width + fwd_x * anchor_length,
            side_z * half_anchor_width + fwd_z * anchor_length,
        ),
        (
            -side_x * half_anchor_width + fwd_x * anchor_length,
            -side_z * half_anchor_width + fwd_z * anchor_length,
        ),
    ];
    Some(offsets.map(|(offset_x, offset_z)| [position[0] + offset_x, position[2] + offset_z]))
}

fn validate_building_site_anchor_footprint(
    asset_id: &str,
    building: &BuildingData,
    anchor: &Anchor,
) -> Result<(), ManifestError> {
    if !matches!(
        anchor.anchor_type,
        AnchorType::Driveway | AnchorType::Parking | AnchorType::LoadingBay
    ) {
        return Ok(());
    }
    let Some(corners) = site_anchor_footprint(anchor) else {
        return Err(ManifestError::Validation(format!(
            "asset_id '{}': anchor '{}' with type = \"{:?}\" must have a horizontal forward direction",
            asset_id, anchor.name, anchor.anchor_type
        )));
    };
    let half_lot_width = f32::from(building.lot_width_cells) * ZONE_CELL_M * 0.5;
    let half_lot_depth = f32::from(building.lot_depth_cells) * ZONE_CELL_M * 0.5;
    for [x, z] in corners {
        if x.abs() > half_lot_width + ANCHOR_LOT_EPS_M
            || z.abs() > half_lot_depth + ANCHOR_LOT_EPS_M
        {
            return Err(ManifestError::Validation(format!(
                "asset_id '{}': anchor '{}' site footprint for type = \"{:?}\" crosses the building lot bounds +/-{}m x +/-{}m",
                asset_id, anchor.name, anchor.anchor_type, half_lot_width, half_lot_depth
            )));
        }
    }
    Ok(())
}

// A Driveway lies on the lot's frontage edge, pointing into the lot.
fn validate_building_driveway_frontage_edge(
    manifest: &AssetManifest,
    building: &BuildingData,
    anchor: &Anchor,
    frontage_forward: [f32; 3],
) -> Result<(), ManifestError> {
    let asset_id = manifest.asset_id.as_str();
    let half_lot_width = f32::from(building.lot_width_cells) * ZONE_CELL_M * 0.5;
    let half_lot_depth = f32::from(building.lot_depth_cells) * ZONE_CELL_M * 0.5;
    let Some((edge_axis_x, outward_sign)) = building_cardinal_frontage_axis(frontage_forward)
    else {
        return Err(ManifestError::Validation(format!(
            "asset_id '{}': driveway anchors require cardinal building frontage_forward, got {:?}",
            asset_id, frontage_forward
        )));
    };
    if !manifest.on_front_edge(anchor.position, ANCHOR_FRONTAGE_EDGE_EPS_M) {
        let edge_distance = if edge_axis_x {
            half_lot_width
        } else {
            half_lot_depth
        };
        return Err(ManifestError::Validation(format!(
            "asset_id '{}': driveway anchor '{}' must lie on the road-facing frontage edge at {}={}m",
            asset_id,
            anchor.name,
            if edge_axis_x { "x" } else { "z" },
            outward_sign * edge_distance
        )));
    }
    let [forward_x, _, forward_z] = anchor.forward;
    let horizontal_len = (forward_x * forward_x + forward_z * forward_z).sqrt();
    let inward_dot = manifest.front_edge().map_or(0.0, |(outward, _)| {
        -(forward_x * outward[0] + forward_z * outward[1]) / horizontal_len
    });
    if horizontal_len <= ANCHOR_FORWARD_UNIT_EPS || inward_dot < 1.0 - ANCHOR_FORWARD_UNIT_EPS {
        return Err(ManifestError::Validation(format!(
            "asset_id '{}': driveway anchor '{}' must point inward from the frontage edge",
            asset_id, anchor.name
        )));
    }
    Ok(())
}

fn building_cardinal_frontage_axis(frontage_forward: [f32; 3]) -> Option<(bool, f32)> {
    let [x, _, z] = frontage_forward;
    if x.abs() >= 1.0 - ANCHOR_FORWARD_UNIT_EPS && z.abs() <= ANCHOR_FORWARD_UNIT_EPS {
        return Some((true, if x >= 0.0 { 1.0 } else { -1.0 }));
    }
    if z.abs() >= 1.0 - ANCHOR_FORWARD_UNIT_EPS && x.abs() <= ANCHOR_FORWARD_UNIT_EPS {
        return Some((false, if z >= 0.0 { 1.0 } else { -1.0 }));
    }
    None
}

// A lot polygon; a setback surface (`BUILD-05`) also reaches the lot's front line within
// `SETBACK_FRONT_EPS_M`, so its ramp starts at the road and its paving runs on to it.
fn validate_building_site_surface(
    manifest: &AssetManifest,
    building: &BuildingData,
    surface: &SiteSurface,
) -> Result<(), ManifestError> {
    let asset_id = manifest.asset_id.as_str();
    validate_lot_polygon(
        asset_id,
        building,
        "site surface",
        &surface.name,
        &surface.vertices,
    )?;
    if !surface.setback {
        return Ok(());
    }
    // Each vertex's distance behind the front line: the nearest must lie on it, the farthest
    // at least `SETBACK_MIN_RUN_M` behind it.
    let (nearest, farthest) = manifest
        .front_edge()
        .map(|(n, d)| {
            surface.vertices.iter().fold((f32::MAX, f32::MIN), |(near, far), v| {
                let behind = d - (n[0] * v[0] + n[1] * v[1]);
                (near.min(behind), far.max(behind))
            })
        })
        .unwrap_or((f32::MAX, f32::MIN));
    if nearest > SETBACK_FRONT_EPS_M {
        return Err(ManifestError::Validation(format!(
            "asset_id '{asset_id}': setback surface '{}' must reach the lot's front line",
            surface.name
        )));
    }
    if farthest < SETBACK_MIN_RUN_M - ANCHOR_LOT_EPS_M {
        return Err(ManifestError::Validation(format!(
            "asset_id '{asset_id}': setback surface '{}' reaches only {farthest:.2} m behind the lot's front line: a setback drive or walk needs at least {SETBACK_MIN_RUN_M} m, leave a shorter one unmarked",
            surface.name
        )));
    }
    Ok(())
}

// A polygon on the building's lot: at least three finite vertices inside the lot, a non-zero
// area and no self-intersection. `what` names it in messages.
fn validate_lot_polygon(
    asset_id: &str,
    building: &BuildingData,
    what: &str,
    name: &str,
    vertices: &[[f32; 2]],
) -> Result<(), ManifestError> {
    if vertices.len() < 3 {
        return Err(ManifestError::Validation(format!(
            "asset_id '{}': {what} '{}' must contain at least three vertices",
            asset_id, name
        )));
    }
    let half_lot_width = f32::from(building.lot_width_cells) * ZONE_CELL_M * 0.5;
    let half_lot_depth = f32::from(building.lot_depth_cells) * ZONE_CELL_M * 0.5;

    for (vertex_index, [x, z]) in vertices.iter().copied().enumerate() {
        if !x.is_finite() || !z.is_finite() {
            return Err(ManifestError::Validation(format!(
                "asset_id '{}': {what} '{}' vertex {} has invalid coordinate [{}, {}]; expected finite values",
                asset_id, name, vertex_index, x, z
            )));
        }
        if x.abs() > half_lot_width + ANCHOR_LOT_EPS_M
            || z.abs() > half_lot_depth + ANCHOR_LOT_EPS_M
        {
            return Err(ManifestError::Validation(format!(
                "asset_id '{}': {what} '{}' vertex {} crosses the building lot bounds +/-{}m x +/-{}m",
                asset_id, name, vertex_index, half_lot_width, half_lot_depth
            )));
        }
    }

    if super::geometry::signed_area(vertices).abs() <= 0.001 {
        return Err(ManifestError::Validation(format!(
            "asset_id '{}': {what} '{}' has zero or near-zero polygon area",
            asset_id, name
        )));
    }

    if super::geometry::self_intersects(vertices) {
        return Err(ManifestError::Validation(format!(
            "asset_id '{}': {what} '{}' polygon self-intersects",
            asset_id, name
        )));
    }

    Ok(())
}
fn validate_building_mesh_parts(
    asset_id: &str,
    mesh_parts: &[MeshPart],
) -> Result<(), ManifestError> {
    if mesh_parts.is_empty() {
        return Err(ManifestError::Validation(format!(
            "asset_id '{asset_id}': building assets require at least one [[mesh_parts]] entry"
        )));
    }

    let mut names: Vec<&str> = Vec::with_capacity(mesh_parts.len());
    for (part_index, part) in mesh_parts.iter().enumerate() {
        let name = part.name.trim();
        if name.is_empty() {
            return Err(ManifestError::Validation(format!(
                "asset_id '{asset_id}': mesh part {part_index} name must not be empty"
            )));
        }
        if names.contains(&name) {
            return Err(ManifestError::Validation(format!(
                "asset_id '{asset_id}': duplicate mesh part name '{name}'"
            )));
        }
        names.push(name);
        for (field, value) in [
            ("position", part.position),
            ("rotation_degrees", part.rotation_degrees),
            ("pivot_offset", part.pivot_offset.unwrap_or([0.0; 3])),
        ] {
            validate_finite_vec3(asset_id, "mesh part", name, field, value)?;
        }
        if part.scale <= 0.0 || !part.scale.is_finite() {
            return Err(ManifestError::Validation(format!(
                "asset_id '{asset_id}': mesh part '{name}' scale must be finite and > 0"
            )));
        }
        if part.rotation_degrees[0].abs() > 1e-4 || part.rotation_degrees[2].abs() > 1e-4 {
            return Err(ManifestError::Validation(format!(
                "asset_id '{asset_id}': mesh part '{name}' only supports Y rotation in the building renderer"
            )));
        }
        validate_lods(asset_id, Some(name), &part.lods)?;
        validate_passages(asset_id, part)?;
        validate_chimneys(asset_id, part)?;
        super::walls::check_footprint_shape(part)
            .and_then(|()| part.check_lamp())
            .map_err(|e| ManifestError::Validation(format!("asset_id '{asset_id}': {e}")))?;
    }

    Ok(())
}

// A passage needs a unique name, a finite unit forward that the part's rotation turns along a
// lot axis, and finite positive sizes; its bounds are checked once the part's are imported
// (`passage::check_passages_in_bounds`). O(P²) names for P passages of the part.
fn validate_passages(asset_id: &str, part: &MeshPart) -> Result<(), ManifestError> {
    let fail = |passage: &str, problem: &str| {
        Err(ManifestError::Validation(format!(
            "asset_id '{asset_id}': mesh part '{}' passage '{passage}' {problem}",
            part.name
        )))
    };
    for (index, passage) in part.passages.iter().enumerate() {
        let name = passage.name.trim();
        if name.is_empty() {
            return fail(&index.to_string(), "needs a name");
        }
        if part.passages[..index].iter().any(|p| p.name.trim() == name) {
            return fail(name, "has the name of another passage of the part");
        }
        for (field, value) in [("position", passage.position), ("forward", passage.forward)] {
            validate_finite_vec3(asset_id, "passage", name, field, value)?;
        }
        let [x, y, z] = passage.forward;
        let length = (x * x + y * y + z * z).sqrt();
        if (length - 1.0).abs() > ANCHOR_FORWARD_UNIT_EPS || y.abs() > ANCHOR_FORWARD_UNIT_EPS {
            return fail(name, "needs a level unit forward");
        }
        if super::passage::lot_axis_forward(part, passage).is_none() {
            return fail(
                name,
                "must run along a lot axis: its forward, turned by the part's rotation, along X or Z",
            );
        }
        for (field, value) in [
            ("width_m", passage.width_m),
            ("length_m", passage.length_m),
            ("clear_height_m", passage.clear_height_m),
        ] {
            if !value.is_finite() || value <= 0.0 {
                return fail(name, &format!("{field} must be finite and > 0"));
            }
        }
    }
    Ok(())
}

// A chimney needs a unique name, a finite top above the ground and a finite positive width; its
// bounds are checked once the part's are imported (`chimney::check_chimneys_in_bounds`). O(C²)
// names for C chimneys of the part.
fn validate_chimneys(asset_id: &str, part: &MeshPart) -> Result<(), ManifestError> {
    for (index, chimney) in part.chimneys.iter().enumerate() {
        let name = chimney.name.trim();
        let problem = if name.is_empty() {
            "needs a name"
        } else if part.chimneys[..index].iter().any(|c| c.name.trim() == name) {
            "has the name of another chimney of the part"
        } else if !chimney.top.iter().all(|v| v.is_finite()) || chimney.top[1] <= 0.0 {
            "needs a finite top above the ground"
        } else if !chimney.width_m.is_finite() || chimney.width_m <= 0.0 {
            "width_m must be finite and > 0"
        } else {
            continue;
        };
        return Err(ManifestError::Validation(format!(
            "asset_id '{asset_id}': mesh part '{}' chimney '{name}' {problem}",
            part.name
        )));
    }
    Ok(())
}

// A vehicle's four tiers switch at their `distance_min_m`, one band after the other: LOD0 from 0,
// each band ending where the next begins, LOD3 to the draw distance (no `distance_max_m`).
fn validate_vehicle_tiers(asset_id: &str, lods: &[LodEntry]) -> Result<(), ManifestError> {
    let contiguous = lods.first().is_some_and(|lod| lod.distance_min_m == 0.0)
        && lods.windows(2).all(|pair| pair[0].distance_max_m == Some(pair[1].distance_min_m))
        && lods.last().is_some_and(|lod| lod.distance_max_m.is_none());
    if contiguous {
        Ok(())
    } else {
        Err(ManifestError::Validation(format!(
            "asset_id '{asset_id}': a vehicle's tiers must start at 0 m, each ending where the next \
             begins, the last without distance_max_m"
        )))
    }
}

pub(crate) fn validate_lods(
    asset_id: &str,
    part_name: Option<&str>,
    lods: &[LodEntry],
) -> Result<(), ManifestError> {
    if lods.is_empty() {
        let owner = part_name
            .map(|name| format!("mesh part '{name}'"))
            .unwrap_or_else(|| "asset".to_owned());
        return Err(ManifestError::Validation(format!(
            "asset_id '{asset_id}': {owner} requires at least one LOD entry"
        )));
    }

    let mut previous_min = -f32::INFINITY;
    for (lod_index, lod) in lods.iter().enumerate() {
        if lod.file.trim().is_empty() {
            return Err(ManifestError::Validation(format!(
                "asset_id '{asset_id}': LOD {lod_index} file must not be empty"
            )));
        }
        if !lod.distance_min_m.is_finite() || lod.distance_min_m < 0.0 {
            return Err(ManifestError::Validation(format!(
                "asset_id '{asset_id}': LOD {lod_index} distance_min_m must be finite and >= 0"
            )));
        }
        if lod.distance_min_m < previous_min {
            return Err(ManifestError::Validation(format!(
                "asset_id '{asset_id}': LOD entries must be ordered by distance_min_m"
            )));
        }
        if let Some(max) = lod.distance_max_m
            && (!max.is_finite() || max <= lod.distance_min_m)
        {
            return Err(ManifestError::Validation(format!(
                "asset_id '{asset_id}': LOD {lod_index} distance_max_m must be finite and greater than distance_min_m"
            )));
        }
        previous_min = lod.distance_min_m;
    }

    Ok(())
}
