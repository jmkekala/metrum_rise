// SPDX-License-Identifier: GPL-3.0-or-later

//! Parcel rectangle and stroke overlap tests.

use super::bounds::geometry_for_parcel;
use crate::simulation::zoning::parcels::{OVERLAP_EPSILON_M, ParcelGeometry, ZoningParcel};
use godot::prelude::Vector2;

pub(crate) fn geometries_overlap(a: &ParcelGeometry, b: &ParcelGeometry) -> bool {
    rectangles_overlap_on_axes(
        &a.corners,
        &b.corners,
        [a.tangent, a.normal, b.tangent, b.normal],
    )
}

pub(crate) fn point_inside_parcel(point: Vector2, parcel: &ZoningParcel) -> bool {
    let rel = point - parcel.center();
    let along = rel.dot(parcel.tangent());
    let depth = rel.dot(parcel.normal());
    along.abs() <= parcel.frontage_m() * 0.5 + OVERLAP_EPSILON_M
        && depth.abs() <= parcel.depth_m() * 0.5 + OVERLAP_EPSILON_M
}

pub(crate) fn rectangles_overlap_geometry(
    geometry: &ParcelGeometry,
    parcel: &ZoningParcel,
) -> bool {
    let parcel_geometry = geometry_for_parcel(parcel);
    geometries_overlap(geometry, &parcel_geometry)
}

pub(super) fn rectangles_overlap_on_axes(
    a_corners: &[Vector2; 4],
    b_corners: &[Vector2; 4],
    axes: [Vector2; 4],
) -> bool {
    axes.into_iter().all(|axis| {
        let (a_min, a_max) = project_corners(a_corners, axis);
        let (b_min, b_max) = project_corners(b_corners, axis);
        a_max > b_min + OVERLAP_EPSILON_M && b_max > a_min + OVERLAP_EPSILON_M
    })
}

fn project_corners(corners: &[Vector2; 4], axis: Vector2) -> (f32, f32) {
    let mut min = f32::INFINITY;
    let mut max = f32::NEG_INFINITY;
    for corner in corners {
        let projected = corner.dot(axis);
        min = min.min(projected);
        max = max.max(projected);
    }
    (min, max)
}
