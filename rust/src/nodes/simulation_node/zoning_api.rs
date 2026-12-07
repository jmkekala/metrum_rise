// SPDX-License-Identifier: GPL-3.0-or-later

//! Zoning and service-building Godot API methods.

use super::network_api::road_tool;
use crate::nodes::sim::core::SERVICE_BUILD_COST_PER_LOT_CELL;
use crate::simulation::agriculture::FIELD_POLYGON_LINK_DISTANCE_M;
use crate::simulation::buildings::allocator::ExplicitPlacementKind;
use crate::simulation::extraction::EXTRACTOR_POLYGON_LINK_DISTANCE_M;

use super::*;

#[godot_api(secondary)]
impl SimulationNode {
    /// Exports the authoritative lot and blocking site when a field tool opens.
    pub(super) fn set_production_plot_boundaries(
        core: &SimCore,
        building_id: usize,
        dict: &mut VarDictionary,
    ) {
        if let Some(site) = core.allocator.building_sites.get(building_id) {
            for (key, polygon) in [
                ("plot_corners", site.lot_footprint_world.as_slice()),
                ("building_site_corners", site.footprint_world.as_slice()),
            ] {
                let corners = PackedVector3Array::from_iter(
                    polygon
                        .iter()
                        .map(|point| Vector3::new(point.x, site.support_height_m + 0.25, point.y)),
                );
                dict.set(key, corners);
            }
        }
    }

    /// Returns available zoning profiles for tool palettes and asset editing.
    #[func]
    pub fn get_zone_profiles(&self) -> VarArray {
        let core = self.lock_core();
        let mut arr = VarArray::new();
        for profile in core.zoning.profiles.profiles() {
            let mut dict = VarDictionary::new();
            dict.set("id", GString::from(profile.id.as_str()));
            dict.set("runtime_id", i64::from(profile.runtime_id));
            dict.set("display_name", GString::from(profile.display_name.as_str()));
            dict.set("ui_order", i64::from(profile.ui_order));
            dict.set("zone_type", GString::from(profile.zone_type.as_str()));
            dict.set("density", GString::from(profile.density.as_str()));
            dict.set(
                "ui_color",
                GString::from(
                    format!(
                        "#{:02X}{:02X}{:02X}",
                        profile.ui_color_rgb[0], profile.ui_color_rgb[1], profile.ui_color_rgb[2]
                    )
                    .as_str(),
                ),
            );
            dict.set("ui_icon", GString::from(profile.ui_icon.as_str()));
            dict.set(
                "ui_description",
                GString::from(profile.ui_description.as_str()),
            );
            arr.push(&dict.to_variant());
        }
        arr
    }

    /// Returns the runtime ids, ascending, of the zoning profiles the enabled packs have a
    /// building for; a profile left out never grows one. Computed when the packs load; `O(P)`.
    #[func]
    pub fn get_stocked_zone_profile_ids(&self) -> PackedInt32Array {
        let core = self.lock_core();
        PackedInt32Array::from_iter(core.stocked_zone_profiles.iter().map(|&id| i32::from(id)))
    }

    fn service_placement_error_message(
        rejection: ExplicitServicePlacementRejection,
    ) -> &'static str {
        match rejection {
            ExplicitServicePlacementRejection::AssetUnavailable => "service asset unavailable",
            ExplicitServicePlacementRejection::NotServiceBuilding => {
                "selected asset is not an explicit service building"
            }
            ExplicitServicePlacementRejection::NotIndustryBuilding => {
                "selected asset is not an explicit industry building"
            }
            ExplicitServicePlacementRejection::UtilityProfileUnavailable => {
                "service building has no supported utility profile"
            }
            ExplicitServicePlacementRejection::ExtractorProfileUnavailable => {
                "industry building has no supported extractor profile"
            }
            ExplicitServicePlacementRejection::FieldProfileUnavailable => {
                "industry building has no supported field profile"
            }
            ExplicitServicePlacementRejection::RoadFrontageUnavailable => {
                "no nearby road frontage can fit this building"
            }
            ExplicitServicePlacementRejection::NoSidewalk => {
                "buildings need a sidewalk on their side of the road"
            }
            ExplicitServicePlacementRejection::NoCarAccess => {
                "parking needs a road cars can drive on, not a walkway"
            }
            ExplicitServicePlacementRejection::DrivewayRoadSurfaceMissing => {
                "driveway cannot resolve road surface height"
            }
            ExplicitServicePlacementRejection::DrivewayConnectionMissing => {
                "driveway anchors do not connect to the frontage road"
            }
            ExplicitServicePlacementRejection::FrontageRoadSurfaceMissing => {
                "frontage road surface height is unavailable"
            }
            ExplicitServicePlacementRejection::NeighborSiteHeightConflict => {
                "building site height conflicts with a neighbor"
            }
            ExplicitServicePlacementRejection::SiteSupportTieInInvalid => {
                "building site cannot tie into surrounding terrain"
            }
            ExplicitServicePlacementRejection::SetbackRampTooSteep => {
                "the drive across the setback would be too steep"
            }
            ExplicitServicePlacementRejection::DrivewayAtJunction => {
                crate::simulation::parking::KERB_CUT_IN_JUNCTION
            }
            ExplicitServicePlacementRejection::SiteOverlap => {
                "building lot overlaps a placed building's lot"
            }
            ExplicitServicePlacementRejection::RoadOverlap => {
                "building footprint overlaps an existing road"
            }
            ExplicitServicePlacementRejection::FieldOverlap => {
                "building lot overlaps a farm field"
            }
            ExplicitServicePlacementRejection::ExtractionAreaOverlap => {
                "building lot overlaps a mine's extraction area"
            }
        }
    }

    fn industry_placement_error_message(
        rejection: ExplicitServicePlacementRejection,
    ) -> &'static str {
        match rejection {
            ExplicitServicePlacementRejection::AssetUnavailable => "industry asset unavailable",
            ExplicitServicePlacementRejection::NotIndustryBuilding => {
                "selected asset is not an explicit industry building"
            }
            ExplicitServicePlacementRejection::ExtractorProfileUnavailable => {
                "industry building has no supported extractor profile"
            }
            ExplicitServicePlacementRejection::FieldProfileUnavailable => {
                "industry building has no supported field profile"
            }
            ExplicitServicePlacementRejection::NotServiceBuilding => {
                "selected asset is not an explicit service building"
            }
            ExplicitServicePlacementRejection::UtilityProfileUnavailable => {
                "service building has no supported utility profile"
            }
            ExplicitServicePlacementRejection::RoadFrontageUnavailable => {
                "no nearby road frontage can fit this building"
            }
            ExplicitServicePlacementRejection::NoSidewalk => {
                "buildings need a sidewalk on their side of the road"
            }
            ExplicitServicePlacementRejection::NoCarAccess => {
                "parking needs a road cars can drive on, not a walkway"
            }
            ExplicitServicePlacementRejection::DrivewayRoadSurfaceMissing => {
                "driveway cannot resolve road surface height"
            }
            ExplicitServicePlacementRejection::DrivewayConnectionMissing => {
                "driveway anchors do not connect to the frontage road"
            }
            ExplicitServicePlacementRejection::FrontageRoadSurfaceMissing => {
                "frontage road surface height is unavailable"
            }
            ExplicitServicePlacementRejection::NeighborSiteHeightConflict => {
                "building site height conflicts with a neighbor"
            }
            ExplicitServicePlacementRejection::SiteSupportTieInInvalid => {
                "building site cannot tie into surrounding terrain"
            }
            ExplicitServicePlacementRejection::SetbackRampTooSteep => {
                "the drive across the setback would be too steep"
            }
            ExplicitServicePlacementRejection::DrivewayAtJunction => {
                crate::simulation::parking::KERB_CUT_IN_JUNCTION
            }
            ExplicitServicePlacementRejection::SiteOverlap => {
                "building lot overlaps a placed building's lot"
            }
            ExplicitServicePlacementRejection::RoadOverlap => {
                "building footprint overlaps an existing road"
            }
            ExplicitServicePlacementRejection::FieldOverlap => {
                "building lot overlaps a farm field"
            }
            ExplicitServicePlacementRejection::ExtractionAreaOverlap => {
                "building lot overlaps a mine's extraction area"
            }
        }
    }

    fn empty_service_preview_dict(error: &str) -> VarDictionary {
        let mut dict = VarDictionary::new();
        dict.set("valid", false);
        dict.set("error", GString::from(error));
        dict.set("corners", PackedVector3Array::new());
        dict.set("center_x", 0.0f64);
        dict.set("center_z", 0.0f64);
        dict.set("support_height_m", 0.0f64);
        dict.set("facing_dir", Vector2::ZERO);
        dict.set("part_transforms", PackedFloat32Array::new());
        dict.set("build_cost", 0.0f64);
        dict
    }

    // The two explicit building hovers' dictionary: the pose, ghost parts, price, first refusal
    // and the take of a valid placement (`ZONE-11`); `pending` while the core is held.
    fn explicit_placement_preview_dict(
        &self,
        kind: ExplicitPlacementKind,
        asset_id: GString,
        world_x: f32,
        world_z: f32,
    ) -> VarDictionary {
        let message = match kind {
            ExplicitPlacementKind::Service => Self::service_placement_error_message,
            ExplicitPlacementKind::Industry => Self::industry_placement_error_message,
        };
        let asset_id = asset_id.to_string();
        if asset_id.is_empty() {
            return Self::empty_service_preview_dict(match kind {
                ExplicitPlacementKind::Service => "no service building selected",
                ExplicitPlacementKind::Industry => "no industry building selected",
            });
        }
        let Some(mut core) = self.try_lock_core() else {
            return vdict! { "pending": true };
        };
        let build_cost = Self::explicit_building_build_cost(&core, &asset_id);
        let hover =
            match kind {
                ExplicitPlacementKind::Service => core
                    .get_service_building_placement_preview_internal(&asset_id, world_x, world_z),
                ExplicitPlacementKind::Industry => core
                    .get_industry_building_placement_preview_internal(&asset_id, world_x, world_z),
            };
        let mut dict = match hover {
            Ok(hover) => {
                let preview = hover.preview;
                let part_transforms = core.get_service_building_preview_part_transforms_internal(
                    &asset_id,
                    preview.center_2d,
                    preview.support_height_m,
                    preview.facing_dir,
                );
                let corners = PackedVector3Array::from_iter(preview.corners.iter().map(|corner| {
                    Vector3::new(corner.x, preview.support_height_m + 0.08, corner.y)
                }));
                let (parcels, lines) = road_tool::core_parcel_highlight(&core, &hover.take);
                vdict! {
                    "valid": preview.valid,
                    "error": GString::from(preview.rejection.map(message).unwrap_or("")),
                    "corners": corners,
                    "center_x": f64::from(preview.center_2d.x),
                    "center_z": f64::from(preview.center_2d.y),
                    "support_height_m": f64::from(preview.support_height_m),
                    "facing_dir": preview.facing_dir,
                    "part_transforms": part_transforms,
                    "demolish_count": hover.take.buildings.len() as i64,
                    "demolish_lots": road_tool::core_lot_outlines(&core, &hover.take),
                    "demolish_parcels": parcels,
                    "demolish_parcel_lines": lines,
                }
            }
            Err(rejection) => Self::empty_service_preview_dict(message(rejection)),
        };
        dict.set("build_cost", build_cost);
        dict
    }

    fn explicit_building_build_cost(core: &SimCore, asset_id: &str) -> f64 {
        core.allocator
            .registry
            .get(asset_id)
            .and_then(|entry| entry.manifest.building.as_ref())
            .map(|building| {
                f64::from(building.lot_width_cells)
                    * f64::from(building.lot_depth_cells)
                    * SERVICE_BUILD_COST_PER_LOT_CELL
            })
            .unwrap_or(0.0)
    }

    /// Returns explicit service-building assets available for the Services toolbar, each with
    /// its manifest `icon` when it names one.
    #[func]
    pub fn get_service_building_assets(&self) -> VarArray {
        let core = self.lock_core();
        let catalog = core.demand.runtime_catalog();
        let mut ids = core
            .allocator
            .registry
            .qualified_ids()
            .filter(|asset_id| core.allocator.registry.is_city_service_asset(asset_id))
            .collect::<Vec<_>>();
        ids.sort_unstable();

        let mut arr = VarArray::new();
        for asset_id in ids {
            let Some(entry) = core.allocator.registry.get(asset_id) else {
                continue;
            };
            let Some(building) = entry.manifest.building.as_ref() else {
                continue;
            };
            let Some(service_class) = core.allocator.registry.service_class(asset_id) else {
                continue;
            };
            let worker_capacity = core
                .allocator
                .worker_capacity_for_asset_with_catalog(asset_id, catalog)
                .unwrap_or(0);

            let mut dict = VarDictionary::new();
            dict.set("asset_id", GString::from(asset_id));
            dict.set(
                "display_name",
                GString::from(entry.manifest.display_name.as_str()),
            );
            dict.set("service_class", GString::from(service_class));
            if let Some(icon) = &entry.manifest.icon {
                dict.set("icon", GString::from(icon.as_str()));
            }
            dict.set("lot_width_cells", i64::from(building.lot_width_cells));
            dict.set("lot_depth_cells", i64::from(building.lot_depth_cells));
            dict.set("worker_capacity", i64::from(worker_capacity));
            arr.push(&dict.to_variant());
        }
        arr
    }

    /// Returns explicit industry area building assets for the Industry toolbar.
    #[func]
    pub fn get_industry_building_assets(&self) -> VarArray {
        let core = self.lock_core();
        let catalog = core.demand.runtime_catalog();
        let mut ids = core
            .allocator
            .registry
            .qualified_ids()
            .filter(|asset_id| core.allocator.registry.is_industry_area_asset(asset_id))
            .collect::<Vec<_>>();
        ids.sort_unstable();

        let mut arr = VarArray::new();
        for asset_id in ids {
            let Some(entry) = core.allocator.registry.get(asset_id) else {
                continue;
            };
            let Some(building) = entry.manifest.building.as_ref() else {
                continue;
            };
            let (area_kind, resource_id) =
                if let Some(resource_id) = core.allocator.registry.extractor_resource(asset_id) {
                    ("extractor", resource_id)
                } else if let Some(resource_id) = core.allocator.registry.field_resource(asset_id) {
                    ("field", resource_id)
                } else {
                    continue;
                };
            let polygon_link_distance_m = if area_kind == "field" {
                FIELD_POLYGON_LINK_DISTANCE_M
            } else {
                EXTRACTOR_POLYGON_LINK_DISTANCE_M
            };
            let worker_capacity = core
                .allocator
                .worker_capacity_for_asset_with_catalog(asset_id, catalog)
                .unwrap_or(0);

            let mut dict = VarDictionary::new();
            dict.set("asset_id", GString::from(asset_id));
            dict.set(
                "display_name",
                GString::from(entry.manifest.display_name.as_str()),
            );
            dict.set("area_kind", GString::from(area_kind));
            dict.set("resource_id", GString::from(resource_id));
            dict.set(
                "polygon_link_distance_m",
                f64::from(polygon_link_distance_m),
            );
            dict.set("lot_width_cells", i64::from(building.lot_width_cells));
            dict.set("lot_depth_cells", i64::from(building.lot_depth_cells));
            dict.set("worker_capacity", i64::from(worker_capacity));
            arr.push(&dict.to_variant());
        }
        arr
    }

    /// Returns a road-frontage snapped footprint preview for one service building asset, with
    /// `demolish_count` and `demolish_lots` (four corners per lot, as the road preview's) for the
    /// zoned land a valid placement takes (`ZONE-11`). A hover: `{"pending": true}` at once
    /// while the simulation thread holds the core, and the tool keeps its last preview
    /// (`CODE-25`).
    #[func]
    pub fn get_service_building_placement_preview(
        &self,
        asset_id: GString,
        world_x: f32,
        world_z: f32,
    ) -> VarDictionary {
        self.explicit_placement_preview_dict(
            ExplicitPlacementKind::Service,
            asset_id,
            world_x,
            world_z,
        )
    }

    /// Places one explicit service building and returns an empty string on success.
    #[func]
    pub fn place_service_building(
        &mut self,
        asset_id: GString,
        world_x: f32,
        world_z: f32,
    ) -> GString {
        let asset_id = asset_id.to_string();
        if asset_id.is_empty() {
            return GString::from("no service building selected");
        }
        let result = {
            let mut core = self.lock_core();
            core.place_service_building_internal(&asset_id, world_x, world_z)
        };
        match result {
            Ok(_) => {
                self.refresh_snapshot_from_core();
                GString::new()
            }
            Err(rejection) => GString::from(Self::service_placement_error_message(rejection)),
        }
    }

    /// Returns a road-frontage snapped footprint preview for one industry building asset, as
    /// [`Self::get_service_building_placement_preview`] does.
    #[func]
    pub fn get_industry_building_placement_preview(
        &self,
        asset_id: GString,
        world_x: f32,
        world_z: f32,
    ) -> VarDictionary {
        self.explicit_placement_preview_dict(
            ExplicitPlacementKind::Industry,
            asset_id,
            world_x,
            world_z,
        )
    }

    /// Places one explicit industry building and returns placement metadata on success.
    #[func]
    pub fn place_industry_building(
        &mut self,
        asset_id: GString,
        world_x: f32,
        world_z: f32,
    ) -> VarDictionary {
        let mut dict = VarDictionary::new();
        let asset_id = asset_id.to_string();
        if asset_id.is_empty() {
            dict.set("ok", false);
            dict.set("error", GString::from("no industry building selected"));
            dict.set("building_id", -1_i64);
            return dict;
        }
        let result = {
            let mut core = self.lock_core();
            core.place_industry_building_internal(&asset_id, world_x, world_z)
        };
        match result {
            Ok(building_id) => {
                {
                    let core = self.lock_core();
                    Self::set_production_plot_boundaries(&core, building_id, &mut dict);
                }
                self.refresh_snapshot_from_core();
                dict.set("ok", true);
                dict.set("error", GString::new());
                dict.set("building_id", building_id as i64);
                let (area_kind, polygon_link_distance_m) = {
                    let core = self.lock_core();
                    if let Some(building) = core.allocator.buildings.get(building_id) {
                        if core
                            .allocator
                            .registry
                            .field_resource(&building.asset_id)
                            .is_some()
                        {
                            ("field", FIELD_POLYGON_LINK_DISTANCE_M)
                        } else {
                            ("extractor", EXTRACTOR_POLYGON_LINK_DISTANCE_M)
                        }
                    } else {
                        ("extractor", EXTRACTOR_POLYGON_LINK_DISTANCE_M)
                    }
                };
                dict.set("area_kind", GString::from(area_kind));
                dict.set(
                    "polygon_link_distance_m",
                    f64::from(polygon_link_distance_m),
                );
            }
            Err(rejection) => {
                dict.set("ok", false);
                dict.set(
                    "error",
                    GString::from(Self::industry_placement_error_message(rejection)),
                );
                dict.set("building_id", -1_i64);
            }
        }
        dict
    }

    /// Commits or replaces an extractor polygon for one placed industry building; `building_id`
    /// is the mine's index after the commit, which the land it takes may move (`ZONE-11`).
    #[func]
    pub fn commit_extractor_polygon(
        &mut self,
        building_id: i32,
        polygon_points: PackedVector2Array,
    ) -> VarDictionary {
        let mut dict = VarDictionary::new();
        if building_id < 0 {
            dict.set("ok", false);
            dict.set("error", GString::from("invalid extractor building id"));
            dict.set("area_m2", 0.0f64);
            dict.set("total_reserve_units", 0.0f64);
            dict.set("remaining_reserve_units", 0.0f64);
            return dict;
        }
        let polygon = polygon_points.as_slice().to_vec();
        let result = {
            let mut core = self.lock_core();
            core.commit_extractor_polygon_internal(building_id as usize, polygon)
        };
        match result {
            Ok(summary) => {
                self.refresh_snapshot_from_core();
                dict.set("ok", true);
                dict.set("error", GString::new());
                dict.set("area_m2", f64::from(summary.area_m2));
                dict.set(
                    "total_reserve_units",
                    f64::from(summary.total_reserve_units),
                );
                dict.set(
                    "remaining_reserve_units",
                    f64::from(summary.remaining_reserve_units),
                );
                dict.set("building_id", summary.building_idx as i64);
            }
            Err(err) => {
                dict.set("ok", false);
                dict.set("error", GString::from(err.as_str()));
                dict.set("area_m2", 0.0f64);
                dict.set("total_reserve_units", 0.0f64);
                dict.set("remaining_reserve_units", 0.0f64);
            }
        }
        dict
    }

    /// Commits or replaces a field polygon for one placed agricultural building; `building_id`
    /// is the farm's index after the commit, which the land it takes may move (`ZONE-11`).
    #[func]
    pub fn commit_field_polygon(
        &mut self,
        building_id: i32,
        polygon_points: PackedVector2Array,
    ) -> VarDictionary {
        let mut dict = VarDictionary::new();
        if building_id < 0 {
            dict.set("ok", false);
            dict.set("error", GString::from("invalid field building id"));
            dict.set("area_m2", 0.0f64);
            return dict;
        }
        let polygon = polygon_points.as_slice().to_vec();
        let result = {
            let mut core = self.lock_core();
            core.commit_field_polygon_internal(building_id as usize, polygon)
        };
        match result {
            Ok(summary) => {
                self.refresh_snapshot_from_core();
                dict.set("ok", true);
                dict.set("error", GString::new());
                dict.set("area_m2", f64::from(summary.area_m2));
                dict.set("building_id", summary.building_idx as i64);
            }
            Err(err) => {
                dict.set("ok", false);
                dict.set("error", GString::from(err.as_str()));
                dict.set("area_m2", 0.0f64);
            }
        }
        dict
    }

    /// Quotes area construction and imported daily utilities without committing the polygon,
    /// validated as its commit will validate it, with `demolish_count` and `demolish_lots` for
    /// the zoned land it takes (`ZONE-11`). A hover: `{"pending": true}` while the simulation
    /// thread holds the core.
    #[func]
    pub fn get_industry_area_quote(
        &self,
        building_id: i32,
        polygon_points: PackedVector2Array,
    ) -> VarDictionary {
        let Some(mut core) = self.try_lock_core() else {
            return vdict! { "pending": true };
        };
        Self::work_area_preview_dict(&mut core, building_id, &polygon_points)
    }

    /// Checks a field drag without changing its committed polygon or economic state, as
    /// [`Self::get_industry_area_quote`] does, with `area_m2`.
    #[func]
    pub fn validate_field_polygon(
        &self,
        building_id: i32,
        polygon_points: PackedVector2Array,
    ) -> VarDictionary {
        let Some(mut core) = self.try_lock_core() else {
            return vdict! {
                "ok": false,
                "pending": true,
                "error": "Simulation busy; release to validate this move.",
            };
        };
        Self::work_area_preview_dict(&mut core, building_id, &polygon_points)
    }

    // A field's or extraction area's hover dictionary: `ok` with the area, its cost, its
    // imported utilities and its take, else the commit's refusal as `error`.
    fn work_area_preview_dict(
        core: &mut SimCore,
        building_id: i32,
        polygon_points: &PackedVector2Array,
    ) -> VarDictionary {
        let preview = usize::try_from(building_id)
            .map_err(|_| "invalid industry building id".to_owned())
            .and_then(|idx| {
                let preview = core.preview_work_area_internal(idx, polygon_points.as_slice())?;
                let (cost, utilities) = core.industry_area_quote_internal(idx, preview.area_m2)?;
                Ok((preview, cost, utilities))
            });
        match preview {
            Ok((preview, cost, utilities)) => {
                let (parcels, lines) = road_tool::core_parcel_highlight(core, &preview.take);
                vdict! {
                    "ok": true,
                    "area_m2": f64::from(preview.area_m2),
                    "area_hectares": f64::from(preview.area_m2) / 10_000.0,
                    "build_cost": cost,
                    "imported_utilities_per_day": f64::from(utilities),
                    "demolish_count": preview.take.buildings.len() as i64,
                    "demolish_lots": road_tool::core_lot_outlines(core, &preview.take),
                    "demolish_parcels": parcels,
                    "demolish_parcel_lines": lines,
                }
            }
            Err(error) => vdict! {
                "ok": false,
                "error": GString::from(error.as_str()),
            },
        }
    }

    /// Commits one vertex drag if the farm and previous polygon still match the edit session;
    /// `building_id` is the farm's index after it, which the land it takes may move (`ZONE-11`).
    #[func]
    pub fn resize_field_polygon(
        &mut self,
        building_id: i32,
        expected_center: Vector2,
        expected_polygon: PackedVector2Array,
        polygon_points: PackedVector2Array,
    ) -> VarDictionary {
        let mut dict = VarDictionary::new();
        let Ok(idx) = usize::try_from(building_id) else {
            dict.set("ok", false);
            dict.set("error", "invalid field building id");
            return dict;
        };
        {
            let mut core = self.lock_core();
            match core.resize_field_polygon_internal(
                idx,
                expected_center,
                expected_polygon.as_slice(),
                polygon_points.as_slice().to_vec(),
            ) {
                Ok(summary) => {
                    // The take may have moved the farm (`ZONE-11`).
                    let idx = summary.building_idx;
                    dict.set("ok", true);
                    dict.set("building_id", idx as i64);
                    dict.set("center_x", expected_center.x);
                    dict.set("center_z", expected_center.y);
                    dict.set("field_has_site", true);
                    dict.set("field_area_m2", f64::from(summary.area_m2));
                    dict.set("field_polygon", polygon_points);
                    let building = &core.allocator.buildings[idx];
                    dict.set("worker_count", building.worker_count as i64);
                    let catalog = core.demand.runtime_catalog();
                    dict.set(
                        "worker_capacity",
                        core.allocator.worker_capacity_with_catalog(idx, catalog) as i64,
                    );
                    if let Some(profile) =
                        catalog.profile_by_runtime_id(building.economy_profile_runtime_id)
                    {
                        let factors =
                            crate::simulation::economy::households::building_operation_factors(
                                catalog, building, profile,
                            );
                        dict.set(
                            "business_active_worker_capacity",
                            factors.active_worker_capacity as i64,
                        );
                        dict.set(
                            "business_production_ratio",
                            f64::from(factors.throughput_factor),
                        );
                    }
                }
                Err(error) => {
                    dict.set("ok", false);
                    dict.set("error", GString::from(error.as_str()));
                    return dict;
                }
            }
        }
        // Field overlays read their own revision; the compact response refreshes the inspector.
        // Avoid rebuilding a city-wide agent/render snapshot after every vertex release.
        dict
    }

    /// Removes a pending unfinalized industry placement.
    #[func]
    pub fn cancel_pending_industry_building(&mut self, building_id: i32) -> bool {
        if building_id < 0 {
            return false;
        }
        let removed = {
            let mut core = self.lock_core();
            core.cancel_pending_industry_building_internal(building_id as usize)
        };
        if removed {
            self.refresh_snapshot_from_core();
        }
        removed
    }

    /// Returns the deterministic bulldoze target under one world-space point. A per-frame hover
    /// query: unless `wait`, while the simulation thread holds the core (a tick or an edit) it
    /// answers at once with `busy` set and no target, and the hover asks again next frame
    /// (`CODE-20`).
    #[func]
    pub fn get_bulldoze_target_at(
        &self,
        world_x: f32,
        world_z: f32,
        #[opt(default = false)] wait: bool,
    ) -> VarDictionary {
        match self.lock_core_if(wait) {
            Some(mut core) => core.get_bulldoze_target_at_internal(world_x, world_z),
            None => {
                let mut dict = VarDictionary::new();
                dict.set("valid", false);
                dict.set("deleted", false);
                dict.set("busy", true);
                dict
            }
        }
    }

    /// Queues one building or road deletion on the simulation thread. Unless `wait`, while the
    /// simulation thread holds the core it queues nothing and answers `busy` (reason
    /// `simulation busy`).
    #[func]
    pub fn bulldoze_at(
        &mut self,
        world_x: f32,
        world_z: f32,
        #[opt(default = false)] wait: bool,
    ) -> VarDictionary {
        let prepared = {
            let Some(mut core) = self.lock_core_if(wait) else {
                let mut payload = VarDictionary::new();
                payload.set("valid", false);
                payload.set("deleted", false);
                payload.set("queued", false);
                payload.set("busy", true);
                payload.set("reason", GString::from("simulation busy"));
                return payload;
            };
            core.prepare_bulldoze_command_internal(world_x, world_z)
        };
        let Some((target, mut payload)) = prepared else {
            let mut payload = VarDictionary::new();
            payload.set("valid", false);
            payload.set("deleted", false);
            payload.set("queued", false);
            payload.set("reason", GString::from("nothing targetable"));
            return payload;
        };
        if self.cmd_tx.send(SimCommand::Bulldoze { target }).is_err() {
            payload.set("queued", false);
            payload.set("reason", GString::from("simulation thread unavailable"));
            return payload;
        }
        payload.set("queued", true);
        self.lock_terrain_patch_payload_jobs().abandon();
        payload
    }

    /// Creates or rezones a road-aligned zoning parcel at one world-space point.
    #[func]
    pub fn apply_zoning_parcel_at(
        &mut self,
        world_x: f32,
        world_z: f32,
        target_profile_runtime_id: i32,
        frontage_cells: i32,
        depth_cells: i32,
    ) -> bool {
        let Ok(runtime_id) = u16::try_from(target_profile_runtime_id) else {
            return false;
        };
        let mut core = self.lock_core();
        let core = &mut *core;
        prepare_zoning_site_queries(core);
        let Some((frontage_m, depth_m)) =
            zoning_parcel_cell_dimensions(&core.config, frontage_cells, depth_cells)
        else {
            return false;
        };
        let geometry = if let Some(geometry) = core.zoning.parcel_geometry_at(world_x, world_z) {
            geometry
        } else {
            let Ok(geometry) = core.zoning.preview_parcel_at(
                world_x,
                world_z,
                frontage_m,
                depth_m,
                &core.region_graph,
            ) else {
                return false;
            };
            geometry
        };
        if zoning_geometry_feasibility(core, &geometry, runtime_id).is_err() {
            return false;
        }
        let result = core.zoning.place_or_rezone_parcel_at(
            world_x,
            world_z,
            runtime_id,
            frontage_m,
            depth_m,
            &core.region_graph,
        );
        match result {
            Ok(_) => {
                core.allocator.dirty = true;
                true
            }
            Err(_) => false,
        }
    }

    /// Returns preview geometry for a road-aligned zoning parcel.
    #[func]
    pub fn get_zoning_parcel_preview(
        &self,
        world_x: f32,
        world_z: f32,
        target_profile_runtime_id: i32,
        frontage_cells: i32,
        depth_cells: i32,
    ) -> VarDictionary {
        let mut core = self.lock_core();
        // A preview readies only the site part of a stale zone index (`ALLOC-05`).
        core.prepare_site_and_road_reads();
        let Ok(runtime_id) = u16::try_from(target_profile_runtime_id) else {
            return VarDictionary::new();
        };
        let Some((frontage_m, depth_m)) =
            zoning_parcel_cell_dimensions(&core.config, frontage_cells, depth_cells)
        else {
            return VarDictionary::new();
        };
        if let Some(geometry) = core.zoning.parcel_geometry_at(world_x, world_z) {
            if core
                .allocator
                .parcel_geometry_overlaps_explicit_site(&geometry, core.config.zone_cell_m)
            {
                return VarDictionary::new();
            }
            return zoning_parcel_geometry_dict(&core, &geometry, runtime_id, false, 0);
        }
        let Ok(geometry) = core.zoning.preview_parcel_at(
            world_x,
            world_z,
            frontage_m,
            depth_m,
            &core.region_graph,
        ) else {
            return VarDictionary::new();
        };
        if core
            .allocator
            .parcel_geometry_overlaps_explicit_site(&geometry, core.config.zone_cell_m)
        {
            return VarDictionary::new();
        }
        zoning_parcel_geometry_dict(&core, &geometry, runtime_id, false, 0)
    }

    /// Returns true when one world-space point is inside an authored zoning parcel.
    #[func]
    pub fn has_zoning_parcel_at(&self, world_x: f32, world_z: f32) -> bool {
        self.lock_core().zoning.has_parcel_at(world_x, world_z)
    }

    /// Returns the parcel profile id at a world-space point, or `-1` when no parcel is present.
    #[func]
    pub fn get_zoning_parcel_profile_runtime_id_at(&self, world_x: f32, world_z: f32) -> i32 {
        self.lock_core()
            .zoning
            .parcel_profile_runtime_id_at(world_x, world_z)
            .map(i32::from)
            .unwrap_or(-1)
    }

    /// Returns preview geometry for legal parcels in a road-side parcel drag run.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub fn get_zoning_parcel_drag_preview(
        &self,
        start_x: f32,
        start_z: f32,
        end_x: f32,
        end_z: f32,
        target_profile_runtime_id: i32,
        frontage_cells: i32,
        depth_cells: i32,
        gap_m: f32,
    ) -> VarArray {
        let mut core = self.lock_core();
        // A preview readies only the site part of a stale zone index (`ALLOC-05`).
        core.prepare_site_and_road_reads();
        let Ok(runtime_id) = u16::try_from(target_profile_runtime_id) else {
            return VarArray::new();
        };
        let Some((frontage_m, depth_m)) =
            zoning_parcel_cell_dimensions(&core.config, frontage_cells, depth_cells)
        else {
            return VarArray::new();
        };
        let Ok(geometries) = core.zoning.preview_parcel_run_at(
            start_x,
            start_z,
            end_x,
            end_z,
            frontage_m,
            depth_m,
            gap_m,
            &core.region_graph,
        ) else {
            return VarArray::new();
        };
        zoning_parcel_geometries_array(&core, &geometries, runtime_id)
    }

    /// Returns the road segment under the zoning cursor, or `-1` outside road corridors.
    #[func]
    pub fn get_zoning_road_at(&self, world_x: f32, world_z: f32) -> i64 {
        let core = self.lock_core();
        core.zoning
            .road_edge_at(world_x, world_z, &core.region_graph)
            .map(|edge| edge as i64)
            .unwrap_or(-1)
    }

    /// Returns both-side road zoning geometry with the same site feasibility as commit.
    #[func]
    pub fn get_zoning_road_preview_packed(
        &self,
        edge_idx: i64,
        target_profile_runtime_id: i32,
        frontage_cells: i32,
        depth_cells: i32,
        gap_m: f32,
    ) -> VarDictionary {
        let mut core = self.lock_core();
        // A preview readies only the site part of a stale zone index (`ALLOC-05`).
        core.prepare_site_and_road_reads();
        let (Ok(edge_idx), Ok(runtime_id)) = (
            usize::try_from(edge_idx),
            u16::try_from(target_profile_runtime_id),
        ) else {
            return VarDictionary::new();
        };
        let Some((frontage_m, depth_m)) =
            zoning_parcel_cell_dimensions(&core.config, frontage_cells, depth_cells)
        else {
            return VarDictionary::new();
        };
        match core.zoning.preview_parcels_on_road(
            edge_idx,
            frontage_m,
            depth_m,
            gap_m,
            &core.region_graph,
        ) {
            Ok(geometries) => zoning_parcel_geometries_packed_dict(&core, &geometries, runtime_id),
            Err(_) => {
                let mut payload = VarDictionary::new();
                payload.set("reason", "No available zoning lots on this road");
                payload
            }
        }
    }

    /// Immediately zones the valid lots on both sides of the road currently under the cursor.
    /// Re-picks and validates under one lock so a stale hover cannot commit an old edge ID.
    #[func]
    pub fn apply_zoning_road_at(
        &mut self,
        world_x: f32,
        world_z: f32,
        target_profile_runtime_id: i32,
        frontage_cells: i32,
        depth_cells: i32,
        gap_m: f32,
    ) -> bool {
        let Ok(runtime_id) = u16::try_from(target_profile_runtime_id) else {
            return false;
        };
        let mut core = self.lock_core();
        let core = &mut *core;
        prepare_zoning_site_queries(core);
        let Some(edge_idx) = core
            .zoning
            .road_edge_at(world_x, world_z, &core.region_graph)
        else {
            return false;
        };
        let Some((frontage_m, depth_m)) =
            zoning_parcel_cell_dimensions(&core.config, frontage_cells, depth_cells)
        else {
            return false;
        };
        let Ok(geometries) = core.zoning.preview_parcels_on_road(
            edge_idx,
            frontage_m,
            depth_m,
            gap_m,
            &core.region_graph,
        ) else {
            return false;
        };
        let geometries = zoning_buildable_geometries(core, geometries, runtime_id);
        match core
            .zoning
            .place_prevalidated_parcel_geometries(geometries, runtime_id)
        {
            Ok(ids) if !ids.is_empty() => {
                core.allocator.dirty = true;
                true
            }
            _ => false,
        }
    }

    /// Returns packed preview geometry for legal parcels in a road-side parcel drag run.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub fn get_zoning_parcel_drag_preview_packed(
        &self,
        start_x: f32,
        start_z: f32,
        end_x: f32,
        end_z: f32,
        target_profile_runtime_id: i32,
        frontage_cells: i32,
        depth_cells: i32,
        gap_m: f32,
    ) -> VarDictionary {
        let mut core = self.lock_core();
        // A preview readies only the site part of a stale zone index (`ALLOC-05`).
        core.prepare_site_and_road_reads();
        let Ok(runtime_id) = u16::try_from(target_profile_runtime_id) else {
            return VarDictionary::new();
        };
        let Some((frontage_m, depth_m)) =
            zoning_parcel_cell_dimensions(&core.config, frontage_cells, depth_cells)
        else {
            return VarDictionary::new();
        };
        let Ok(geometries) = core.zoning.preview_parcel_run_at(
            start_x,
            start_z,
            end_x,
            end_z,
            frontage_m,
            depth_m,
            gap_m,
            &core.region_graph,
        ) else {
            return VarDictionary::new();
        };
        if geometries.is_empty() {
            return VarDictionary::new();
        }
        zoning_parcel_geometries_packed_dict(&core, &geometries, runtime_id)
    }

    /// Returns packed preview geometry for existing parcels touched by a zoning paint stroke.
    #[func]
    pub fn get_zoning_parcel_rezone_drag_preview_packed(
        &self,
        start_x: f32,
        start_z: f32,
        end_x: f32,
        end_z: f32,
        target_profile_runtime_id: i32,
    ) -> VarDictionary {
        let mut core = self.lock_core();
        // A preview readies only the site part of a stale zone index (`ALLOC-05`).
        core.prepare_site_and_road_reads();
        let Ok(runtime_id) = u16::try_from(target_profile_runtime_id) else {
            return VarDictionary::new();
        };
        if core
            .zoning
            .profiles
            .profile_by_runtime_id(runtime_id)
            .is_none()
            && runtime_id != 0
        {
            return VarDictionary::new();
        }
        let geometries = core
            .zoning
            .preview_rezone_stroke(start_x, start_z, end_x, end_z);
        if geometries.is_empty() {
            return VarDictionary::new();
        }
        zoning_parcel_geometries_packed_dict(&core, &geometries, runtime_id)
    }

    /// Creates legal parcels in a road-side parcel drag run.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub fn apply_zoning_parcel_drag(
        &mut self,
        start_x: f32,
        start_z: f32,
        end_x: f32,
        end_z: f32,
        target_profile_runtime_id: i32,
        frontage_cells: i32,
        depth_cells: i32,
        gap_m: f32,
    ) -> bool {
        let Ok(runtime_id) = u16::try_from(target_profile_runtime_id) else {
            return false;
        };
        let mut core = self.lock_core();
        let core = &mut *core;
        prepare_zoning_site_queries(core);
        let Some((frontage_m, depth_m)) =
            zoning_parcel_cell_dimensions(&core.config, frontage_cells, depth_cells)
        else {
            return false;
        };
        let Ok(geometries) = core.zoning.preview_parcel_run_at(
            start_x,
            start_z,
            end_x,
            end_z,
            frontage_m,
            depth_m,
            gap_m,
            &core.region_graph,
        ) else {
            return false;
        };
        let geometries = zoning_buildable_geometries(core, geometries, runtime_id);
        let result = core
            .zoning
            .place_prevalidated_parcel_geometries(geometries, runtime_id);
        match result {
            Ok(ids) if !ids.is_empty() => {
                core.allocator.dirty = true;
                true
            }
            _ => false,
        }
    }

    /// Rezones every existing parcel touched by a world-space zoning paint stroke.
    #[func]
    pub fn apply_zoning_parcel_rezone_drag(
        &mut self,
        start_x: f32,
        start_z: f32,
        end_x: f32,
        end_z: f32,
        target_profile_runtime_id: i32,
    ) -> bool {
        let Ok(runtime_id) = u16::try_from(target_profile_runtime_id) else {
            return false;
        };
        let mut core = self.lock_core();
        let core = &mut *core;
        prepare_zoning_site_queries(core);
        let geometries = core
            .zoning
            .preview_rezone_stroke(start_x, start_z, end_x, end_z);
        let geometries = zoning_buildable_geometries(core, geometries, runtime_id);
        if geometries.is_empty() {
            return false;
        }
        let result = core
            .zoning
            .rezone_prevalidated_parcel_geometries(&geometries, runtime_id);
        match result {
            Ok(ids) if !ids.is_empty() => {
                core.allocator.dirty = true;
                true
            }
            _ => false,
        }
    }

    /// Returns exact dependency epochs for invalidating retained zoning previews.
    #[func]
    pub fn get_zoning_site_dependencies(&self) -> PackedInt64Array {
        let core = self.lock_core();
        [
            core.road_tool_surface_generation,
            core.heightmap.source_generation(),
            core.heightmap.source_generation(),
            core.transit_network.roadbed.generation(),
            core.allocator.building_ref_revision(),
            core.allocator.registry.revision(),
            core.zoning.overlay_revision(),
            core.zoning.overlay_occupancy_revision(),
        ]
        .into_iter()
        .map(|v| v as i64)
        .collect()
    }

    /// Returns committed zoning parcels for the Godot overlay mesh.
    #[func]
    pub fn get_zoning_parcels_overlay(&self) -> VarArray {
        let core = self.lock_core();
        let mut arr = VarArray::new();
        for parcel in core.zoning.parcels() {
            let geometry = crate::simulation::zoning::ParcelGeometry {
                edge_idx: parcel.edge_idx(),
                side: parcel.side(),
                frontage_center_t: parcel.frontage_center_t(),
                frontage_m: parcel.frontage_m(),
                depth_m: parcel.depth_m(),
                front_center: parcel.front_center(),
                center: parcel.center(),
                tangent: parcel.tangent(),
                normal: parcel.normal(),
                corners: parcel.corners(),
                aabb_min: parcel.aabb_min(),
                aabb_max: parcel.aabb_max(),
                corner_roads: Default::default(),
            };
            let dict = zoning_parcel_geometry_dict(
                &core,
                &geometry,
                parcel.zone_profile_runtime_id(),
                parcel.occupied_building().is_some(),
                parcel.id().raw(),
            );
            arr.push(&dict.to_variant());
        }
        arr
    }

    /// Returns the revision that changes whenever zoning overlay geometry or profiles change.
    #[func]
    pub fn get_zoning_overlay_revision(&self) -> i64 {
        let revision = self.snapshot.read().unwrap().zoning_overlay_revision;
        i64::try_from(revision).unwrap_or(i64::MAX)
    }

    /// Returns the revision that changes whenever zoning occupancy affects overlay coloring.
    #[func]
    pub fn get_zoning_overlay_occupancy_revision(&self) -> i64 {
        let revision = self
            .snapshot
            .read()
            .unwrap()
            .zoning_overlay_occupancy_revision;
        i64::try_from(revision).unwrap_or(i64::MAX)
    }

    /// Returns committed zoning parcel buffers without waiting when the simulation is busy.
    #[func]
    pub fn try_get_zoning_parcels_overlay_packed(&self) -> VarDictionary {
        let mut dict = VarDictionary::new();
        dict.set("busy", true);
        let Some(mut core) = self.try_lock_core() else {
            return dict;
        };
        // The corners stand on the graded surface, which reads the site index.
        core.prepare_site_queries();
        let revision = core.zoning.overlay_revision();
        let occupancy_revision = core.zoning.overlay_occupancy_revision();
        let parcel_count = core.zoning.parcels().len();
        let mut triangle_vertices = PackedVector3Array::new();
        let mut triangle_colors = PackedColorArray::new();
        let mut line_vertices = PackedVector3Array::new();
        let mut line_colors = PackedColorArray::new();

        for parcel in core.zoning.parcels() {
            let geometry = crate::simulation::zoning::ParcelGeometry {
                edge_idx: parcel.edge_idx(),
                side: parcel.side(),
                frontage_center_t: parcel.frontage_center_t(),
                frontage_m: parcel.frontage_m(),
                depth_m: parcel.depth_m(),
                front_center: parcel.front_center(),
                center: parcel.center(),
                tangent: parcel.tangent(),
                normal: parcel.normal(),
                corners: parcel.corners(),
                aabb_min: parcel.aabb_min(),
                aabb_max: parcel.aabb_max(),
                corner_roads: Default::default(),
            };
            let corners = zoning_parcel_surface_corners(&core, &geometry);
            let color = zoning_parcel_color(
                &core,
                parcel.zone_profile_runtime_id(),
                parcel.occupied_building().is_some(),
            );
            for corner_idx in [0_usize, 1, 2, 0, 2, 3] {
                triangle_vertices.push(corners[corner_idx]);
                triangle_colors.push(color);
            }
            let line_color = Color::from_rgba(color.r, color.g, color.b, 0.9);
            for corner_idx in 0..4 {
                line_vertices.push(corners[corner_idx]);
                line_vertices.push(corners[(corner_idx + 1) % 4]);
                line_colors.push(line_color);
                line_colors.push(line_color);
            }
        }

        dict.set("busy", false);
        dict.set("revision", i64::try_from(revision).unwrap_or(i64::MAX));
        dict.set(
            "occupancy_revision",
            i64::try_from(occupancy_revision).unwrap_or(i64::MAX),
        );
        dict.set(
            "parcel_count",
            i64::try_from(parcel_count).unwrap_or(i64::MAX),
        );
        dict.set("triangle_vertices", triangle_vertices);
        dict.set("triangle_colors", triangle_colors);
        dict.set("line_vertices", line_vertices);
        dict.set("line_colors", line_colors);
        dict
    }
}
