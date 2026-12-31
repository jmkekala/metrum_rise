// SPDX-License-Identifier: GPL-3.0-or-later

//! Zoning and service-building Godot API methods.

use super::network_api::road_tool;
use crate::assets::registry::AssetEntry;
use crate::nodes::sim::editing::WorkAreaPreview;
use crate::simulation::agriculture::FIELD_POLYGON_LINK_DISTANCE_M;
use crate::simulation::buildings::allocator::ExplicitPlacementKind;
use crate::simulation::extraction::EXTRACTOR_POLYGON_LINK_DISTANCE_M;
use std::path::Path;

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
        for profile in core.zone_profiles.profiles() {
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
            ExplicitServicePlacementRejection::Cemetery(fault) => fault.message(),
            ExplicitServicePlacementRejection::School(fault) => fault.message(),
            ExplicitServicePlacementRejection::Hospital(fault) => fault.message(),
            ExplicitServicePlacementRejection::LogLanding(message) => message,
            ExplicitServicePlacementRejection::ExtractorProfileUnavailable => {
                "industry building has no supported extractor profile"
            }
            ExplicitServicePlacementRejection::FieldProfileUnavailable => {
                "industry building has no supported field profile"
            }
            ExplicitServicePlacementRejection::ProcessorProfileUnavailable => {
                "industry building has no supported processor profile"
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
                "the driveway would open into a junction"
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
            ExplicitServicePlacementRejection::ForestAreaOverlap => {
                "building lot overlaps a forest area"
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
            ExplicitServicePlacementRejection::Cemetery(fault) => fault.message(),
            ExplicitServicePlacementRejection::School(fault) => fault.message(),
            ExplicitServicePlacementRejection::Hospital(fault) => fault.message(),
            ExplicitServicePlacementRejection::LogLanding(message) => message,
            ExplicitServicePlacementRejection::ExtractorProfileUnavailable => {
                "industry building has no supported extractor profile"
            }
            ExplicitServicePlacementRejection::FieldProfileUnavailable => {
                "industry building has no supported field profile"
            }
            ExplicitServicePlacementRejection::ProcessorProfileUnavailable => {
                "industry building has no supported processor profile"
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
                "the driveway would open into a junction"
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
            ExplicitServicePlacementRejection::ForestAreaOverlap => {
                "building lot overlaps a forest area"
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
        dict.set("warnings", PackedStringArray::new());
        dict
    }

    // The two explicit building hovers' dictionary: the pose, ghost parts, price, first refusal,
    // and the take (`ZONE-11`) and notes (`ECON-66`) of a valid placement; `pending` while the
    // core is held.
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
        let build_cost = core.explicit_building_build_cost(&asset_id);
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
                let warnings =
                    PackedStringArray::from_iter(hover.warnings.iter().map(GString::from));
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
                    "demolish_parcels": parcels,
                    "demolish_parcel_lines": lines,
                    "warnings": warnings,
                }
            }
            Err(rejection) => Self::empty_service_preview_dict(message(rejection)),
        };
        dict.set("build_cost", build_cost);
        dict
    }

    // What a build menu tile shows of an asset beside its name: `build_cost` (the placement
    // preview's) and, when the asset has a picture, `thumbnail`, its file's path.
    fn set_menu_tile_fields(
        core: &SimCore,
        dict: &mut VarDictionary,
        asset_id: &str,
        entry: &AssetEntry,
    ) {
        dict.set(
            "build_cost",
            core.explicit_building_build_cost(asset_id),
        );
        if let Some(thumbnail) = &entry.manifest.thumbnail {
            let path = Path::new(&entry.asset_dir).join(thumbnail);
            dict.set("thumbnail", GString::from(path.to_string_lossy().as_ref()));
        }
    }

    /// Returns the service buildings of the build menu, each with its price, its picture's path
    /// (`thumbnail`) when it has one and its manifest `icon` when it names one.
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
            Self::set_menu_tile_fields(&core, &mut dict, asset_id, entry);
            arr.push(&dict.to_variant());
        }
        arr
    }

    /// Returns the farms, mines and placed businesses of the build menu, each with the building's own price (its
    /// field or pit is paid by area) and its picture's path (`thumbnail`) when it has one.
    /// `area_kind` names the area drawn after placing; the placed businesses' (`ECON-66`) is `"none"`
    /// and they carry no `resource_id`.
    #[func]
    pub fn get_industry_building_assets(&self) -> VarArray {
        let core = self.lock_core();
        let catalog = core.demand.runtime_catalog();
        let mut ids = core
            .allocator
            .registry
            .qualified_ids()
            .filter_map(|id| Some((id, core.allocator.registry.industry_area_kind(id)?)))
            .collect::<Vec<_>>();
        ids.sort_unstable();

        let mut arr = VarArray::new();
        for (asset_id, (area_kind, resource_id)) in ids {
            let Some(entry) = core.allocator.registry.get(asset_id) else {
                continue;
            };
            let Some(building) = entry.manifest.building.as_ref() else {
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
            dict.set("area_kind", GString::from(area_kind));
            if !resource_id.is_empty() {
                dict.set("resource_id", GString::from(resource_id));
            }
            dict.set(
                "polygon_link_distance_m",
                f64::from(Self::polygon_link_distance_m(area_kind)),
            );
            dict.set("lot_width_cells", i64::from(building.lot_width_cells));
            dict.set("lot_depth_cells", i64::from(building.lot_depth_cells));
            dict.set("worker_capacity", i64::from(worker_capacity));
            Self::set_menu_tile_fields(&core, &mut dict, asset_id, entry);
            arr.push(&dict.to_variant());
        }
        arr
    }

    /// Returns a road-frontage snapped footprint preview for one service building asset, with
    /// `demolish_count`, `demolish_parcels` and `demolish_parcel_lines` (as the road preview's)
    /// for the zoned land a valid placement takes (`ZONE-11`). A hover: `{"pending": true}` at once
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

    // How far from the building's lot the first point of an area of `area_kind`
    // (`AssetRegistry::industry_area_kind`) may lie.
    fn polygon_link_distance_m(area_kind: &str) -> f32 {
        match area_kind {
            "none" => 0.0,
            "field" => FIELD_POLYGON_LINK_DISTANCE_M,
            _ => EXTRACTOR_POLYGON_LINK_DISTANCE_M,
        }
    }

    /// Places one explicit industry building and returns placement metadata on success; its
    /// `area_kind` is `"none"` for a placed business, which has no area to draw.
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
                let area_kind = (self.lock_core().allocator.registry)
                    .industry_area_kind(&asset_id)
                    .map_or("extractor", |(area_kind, _)| area_kind);
                dict.set("area_kind", GString::from(area_kind));
                dict.set(
                    "polygon_link_distance_m",
                    f64::from(Self::polygon_link_distance_m(area_kind)),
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
    /// validated as its commit will validate it, with `demolish_count`, `demolish_parcels` and
    /// `demolish_parcel_lines` for the zoned land it takes (`ZONE-11`). A hover:
    /// `{"pending": true}` while the simulation thread holds the core.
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
    // imported utilities, its take and a forest area's `forest_summary` (empty for every other
    // area), else the commit's refusal as `error`.
    fn work_area_preview_dict(
        core: &mut SimCore,
        building_id: i32,
        polygon_points: &PackedVector2Array,
    ) -> VarDictionary {
        let preview = usize::try_from(building_id)
            .map_err(|_| "invalid industry building id".to_owned())
            .and_then(|idx| {
                let preview = core.preview_work_area_internal(idx, polygon_points.as_slice())?;
                let (area, productive) = (preview.area_m2, preview.productive_m2);
                let (cost, utilities) = core.industry_area_quote_internal(idx, area, productive)?;
                Ok((idx, preview, cost, utilities))
            });
        match preview {
            Ok((idx, preview, cost, utilities)) => {
                Self::work_area_quote_dict(core, idx, &preview, cost, utilities)
            }
            Err(error) => vdict! {
                "ok": false,
                "error": GString::from(error.as_str()),
            },
        }
    }

    // An accepted area's quote, `ok` ([`Self::work_area_preview_dict`]).
    pub(super) fn work_area_quote_dict(
        core: &SimCore,
        building_idx: usize,
        preview: &WorkAreaPreview,
        cost: f64,
        utilities: f32,
    ) -> VarDictionary {
        let (area, productive) = (preview.area_m2, preview.productive_m2);
        let forest = core.forest_area_summary(building_idx, area, productive).unwrap_or_default();
        let (parcels, lines) = road_tool::core_parcel_highlight(core, &preview.take);
        vdict! {
            "ok": true,
            "area_m2": f64::from(area),
            "area_hectares": f64::from(area) / 10_000.0,
            "build_cost": cost,
            "imported_utilities_per_day": f64::from(utilities),
            "forest_summary": GString::from(forest.as_str()),
            "demolish_count": preview.take.buildings.len() as i64,
            "demolish_parcels": parcels,
            "demolish_parcel_lines": lines,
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
                    if let Some(forest) = core.agriculture.site_for_building(idx).and_then(|site| {
                        core.forest_area_summary(idx, site.area_m2, site.productive_m2)
                    }) {
                        dict.set("forest_summary", GString::from(forest.as_str()));
                    }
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

    /// Returns the deterministic bulldoze target under one world-space point; for a turning circle
    /// with buildings round it also `demolish_count`, `demolish_parcels` and
    /// `demolish_parcel_lines` (as the road preview's), which go with it. A per-frame hover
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
            Some(mut core) => {
                let (mut dict, take) = core.get_bulldoze_target_at_internal(world_x, world_z);
                if !take.is_empty() {
                    let (parcels, lines) = road_tool::core_parcel_highlight(&core, &take);
                    dict.set("demolish_count", take.buildings.len() as i64);
                    dict.set("demolish_parcels", parcels);
                    dict.set("demolish_parcel_lines", lines);
                }
                dict
            }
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
}
