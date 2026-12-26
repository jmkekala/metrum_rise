// SPDX-License-Identifier: GPL-3.0-or-later

//! `{"op":"work_area"}` (`ECON-51` round PT-4b): the field of a farm, or the extraction area of a
//! mine on ground its deposit is painted under first, drawn and committed as the player's polygon
//! tool commits it; `"roads": true` takes the gravel roads offered with a far forest area
//! (`ECON-82` round F5) as the click does.

use super::Outcome;
use crate::nodes::sim::core::SimCore;
use crate::simulation::resources::DepositKind;
use godot::prelude::Vector2;
use serde_json::{Value, json};

// How far past the polygon's corners its deposit is painted, metres, and how rich (percent).
const DEPOSIT_MARGIN_M: f32 = 20.0;
const DEPOSIT_RICHNESS: f32 = 100.0;

/// Draws `polygon` (world metres) as the work area of `building`; a refusal ends the scene with
/// its reason. With `roads` the gravel roads offered with it are built first, if any are.
pub(super) fn draw(
    core: &mut SimCore,
    building: usize,
    polygon: &[[f32; 2]],
    roads: bool,
) -> Outcome<Value> {
    let asset = core.allocator.buildings[building].asset_id.clone();
    let area: Vec<_> = polygon.iter().map(|&[x, z]| Vector2::new(x, z)).collect();
    let resource = core.allocator.registry.extractor_resource(&asset).map(str::to_owned);
    let offer = if roads { core.offer_forest_roads(building, &area) } else { None };
    let area_m2 = if let Some(offer) = &offer {
        core.commit_forest_area_with_roads(building, area, offer).map(|(site, _)| site.area_m2)
    } else if let Some(resource) = &resource {
        let kind = DepositKind::from_resource_id(resource)
            .ok_or_else(|| format!("work_area: {asset} extracts {resource}, which has no deposit"))?;
        let centre = area.iter().fold(Vector2::ZERO, |sum, &point| sum + point) / area.len() as f32;
        let reach = area.iter().map(|point| point.distance_to(centre)).fold(0.0, f32::max);
        core.paint_world_deposit_internal(kind, centre, reach + DEPOSIT_MARGIN_M, DEPOSIT_RICHNESS);
        core.commit_extractor_polygon_internal(building, area).map(|site| site.area_m2)
    } else {
        core.commit_field_polygon_internal(building, area).map(|site| site.area_m2)
    }
    .map_err(|why| format!("work_area of {asset}: {why}"))?;
    core.build_snapshot();
    let mut row = json!({"op": "work_area", "asset": asset, "resource": resource, "area_m2": area_m2});
    if let Some(offer) = &offer {
        row["roads"] = offer.roads.iter().map(|road| json!(road.length_m)).collect();
        row["offer"] = json!(offer.text());
    }
    Ok(row)
}
