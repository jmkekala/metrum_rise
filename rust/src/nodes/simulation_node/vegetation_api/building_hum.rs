// SPDX-License-Identifier: GPL-3.0-or-later

//! Local building ambience for the camera, independent of the orbit point and city density.

use crate::simulation::buildings::allocator::{BuildingAllocator, site_footprint_contains};
use crate::simulation::zoning::ZoneType;
use godot::prelude::{Vector2, Vector3};

const FULL_M: f32 = 6.0;
const REACH_M: f32 = 36.0;
const VENT_HEIGHT_M: f32 = 2.0;

/// One gain per use. Only the strongest source of each kind matters. The 64 m site cells
/// visit each nearby site once, even across a cell boundary. O(cells + local wall edges).
pub(super) fn sample(allocator: &BuildingAllocator, eye: Vector3) -> Vector3 {
    let point = Vector2::new(eye.x, eye.z);
    let mut gain = Vector3::ZERO;
    let rect = [
        eye.x - REACH_M,
        eye.z - REACH_M,
        eye.x + REACH_M,
        eye.z + REACH_M,
    ];
    allocator.site_cells.visit(rect, |idx| {
        let building = &allocator.buildings[idx];
        let site = &allocator.building_sites[idx];
        let dy = eye.y - (site.support_height_m + VENT_HEIGHT_M);
        if dy.abs() >= REACH_M
            || building.is_under_construction()
            || building.is_deserted
            || building.broken
        {
            return;
        }
        // Large lots can put the yard or the centre far from the actual building.
        let mut walls = site.yard_walls().peekable();
        let horizontal_sq = if walls.peek().is_some() {
            walls
                .map(|wall| distance_sq(point, wall))
                .fold(f32::INFINITY, f32::min)
        } else {
            distance_sq(point, &site.footprint_world)
        };
        let distance = (horizontal_sq + dy * dy).sqrt();
        if distance >= REACH_M {
            return;
        }
        let t = ((distance - FULL_M) / (REACH_M - FULL_M)).max(0.0);
        let level = 1.0 - t * t * (3.0 - 2.0 * t);
        match building.zone_type {
            ZoneType::Residential => gain.x = gain.x.max(level),
            ZoneType::Commercial | ZoneType::Office => gain.y = gain.y.max(level),
            ZoneType::Industrial => gain.z = gain.z.max(level),
            ZoneType::Mixed => {
                let half_power = level * std::f32::consts::FRAC_1_SQRT_2;
                gain.x = gain.x.max(half_power);
                gain.y = gain.y.max(half_power);
            }
            // Explicit industrial and utility buildings have no zoning profile.
            ZoneType::None => {
                let id = &building.asset_id;
                if allocator.registry.is_industry_area_asset(id)
                    || matches!(
                        allocator.registry.service_class(id),
                        Some("power" | "water" | "waste")
                    )
                {
                    gain.z = gain.z.max(level);
                }
            }
        }
    });
    gain / gain.length().max(1.0)
}

/// Where the lived-in homes with a lot within `reach` of `at` stand, for the sounds of their yards.
/// O(cells + sites near).
pub(super) fn homes_round(allocator: &BuildingAllocator, at: Vector2, reach: f32) -> Vec<Vector3> {
    let mut homes = Vec::new();
    let rect = [at.x - reach, at.y - reach, at.x + reach, at.y + reach];
    allocator.site_cells.visit(rect, |idx| {
        let building = &allocator.buildings[idx];
        let centre = Vector2::new(building.center_x, building.center_y);
        if matches!(building.zone_type, ZoneType::Residential | ZoneType::Mixed)
            && building.occupancy > 0
            && !building.is_under_construction()
            && centre.distance_to(at) < reach
        {
            let height = allocator.building_sites[idx].support_height_m + VENT_HEIGHT_M;
            homes.push(Vector3::new(centre.x, height, centre.y));
        }
    });
    homes
}

fn distance_sq(point: Vector2, polygon: &[Vector2]) -> f32 {
    let Some(mut start) = polygon.last().copied() else {
        return f32::INFINITY;
    };
    if site_footprint_contains(polygon, point) {
        return 0.0;
    }
    let mut best = f32::INFINITY;
    for &end in polygon {
        let edge = end - start;
        let t = (point - start).dot(edge) / edge.length_squared().max(f32::EPSILON);
        best = best.min(point.distance_squared_to(start + edge * t.clamp(0.0, 1.0)));
        start = end;
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::buildings::allocator::indexed_test_building;

    #[test]
    fn hum_follows_nearby_walls_in_three_dimensions() {
        let mut city = BuildingAllocator::new();
        let mut building = indexed_test_building(String::new(), ZoneType::Residential, 0);
        building.center_x = 64.0;
        building.support_height_m = 8.0;
        city.buildings.push(building);
        city.prepare_building_site_query_index(10.0);
        let eye = Vector3::new(64.0, 10.0, 0.0);
        assert_eq!(sample(&city, eye), Vector3::RIGHT);
        assert_eq!(sample(&city, eye + Vector3::UP * 21.0).x, 0.5);
        assert_eq!(sample(&city, eye + Vector3::UP * REACH_M), Vector3::ZERO);
        assert!(sample(&city, eye - Vector3::RIGHT * 37.0).x > 0.0);
        assert_eq!(sample(&city, eye - Vector3::RIGHT * 65.0), Vector3::ZERO);
        city.buildings[0].construction_complete_slot = 100;
        assert_eq!(sample(&city, eye), Vector3::ZERO);
        city.buildings[0].construction_complete_slot = 0;
        city.buildings[0].is_deserted = true;
        assert_eq!(sample(&city, eye), Vector3::ZERO);
    }

    #[test]
    fn homes_round_a_point_are_the_ones_lived_in() {
        let mut city = BuildingAllocator::new();
        for (index, x) in [0.0, 60.0, 500.0].into_iter().enumerate() {
            let mut home = indexed_test_building(String::new(), ZoneType::Residential, index as i32);
            home.center_x = x;
            home.occupancy = 2;
            city.buildings.push(home);
        }
        city.prepare_building_site_query_index(10.0);
        let near = |city: &BuildingAllocator| homes_round(city, Vector2::ZERO, 80.0).len();
        assert_eq!(near(&city), 2);
        city.buildings[0].occupancy = 0;
        city.buildings[1].zone_type = ZoneType::Commercial;
        assert_eq!(near(&city), 0);
    }

    #[test]
    fn hum_blends_uses_without_stacking_neighbours() {
        let mut city = BuildingAllocator::new();
        for index in 0..2 {
            let mut building = indexed_test_building(String::new(), ZoneType::Commercial, index);
            building.width_cells = 1;
            city.buildings.push(building);
        }
        city.prepare_building_site_query_index(10.0);
        let eye = Vector3::new(8.0, 2.0, 0.0);
        assert_eq!(sample(&city, eye), Vector3::UP);
        city.buildings[0].zone_type = ZoneType::Industrial;
        city.buildings[1].zone_type = ZoneType::Office;
        let mixed_block = sample(&city, eye);
        assert_eq!(mixed_block.x, 0.0);
        assert_eq!(mixed_block.y, mixed_block.z);
        assert!((mixed_block.length() - 1.0).abs() < 1e-5);
        city.buildings[0].zone_type = ZoneType::Mixed;
        city.buildings[1].is_deserted = true;
        let mixed_use = sample(&city, eye);
        assert_eq!(mixed_use.x, mixed_use.y);
        assert_eq!(mixed_use.z, 0.0);
        assert!((mixed_use.length() - 1.0).abs() < 1e-5);
    }
}
