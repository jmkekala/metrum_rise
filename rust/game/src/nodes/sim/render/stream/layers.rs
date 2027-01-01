// SPDX-License-Identifier: GPL-3.0-or-later

//! The streaming core's layers: per renderer, the state that decides what it draws, its
//! product-to-install mapping and the display rules that are its own (`docs/terrain.md`
//! "Streaming core" 5.6). The graded tiles ([`graded`]) are the first; the vegetation patches
//! ([`vegetation`]) install through the backend's pools (`RENDER-32-E`), and so do the building
//! LOD batches ([`buildings`], `RENDER-32-L`). The terrain and water patches ([`terrain`],
//! `RENDER-32-M`) decide here and install through the scripts' pooled nodes; so do a load's road
//! chunks ([`roads`], `RENDER-32-P`), through the road tool's own commit.

/// The backdrop's data: the whole map at the 64 m lattice, heights, water and land cover
/// (`TERRAIN-41` D1).
pub(crate) mod backdrop;
/// The moving agents' shadow-only twins within the shadow range's reach (`RENDER-15`, R47).
pub(crate) mod agent_casters;
/// Building LOD batches drawn through the backend's pools (`RENDER-32-L`).
pub(crate) mod buildings;
/// The forest floor's chunks around the camera, drawn through the backend's pools (`RENDER-161`).
pub(crate) mod floor;
pub(crate) mod graded;
/// Parked car chunks drawn through the backend's pools (`RENDER-32-P`).
pub(crate) mod parked;
/// Road chunk hydration at a load, nearest first under a budget (`RENDER-32-P`).
pub(crate) mod roads;
/// Terrain and water patch residency, levels of detail and prewarm (`RENDER-32-M`).
pub(crate) mod terrain;
/// The zoning ground masks' resident chunks on a 2 km ring (`RENDER-32-P`).
pub(crate) mod zoning;
/// Vegetation patches installed through the backend's pools (`RENDER-32-E`).
pub(crate) mod vegetation;
