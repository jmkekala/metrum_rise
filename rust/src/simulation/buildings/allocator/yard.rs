// SPDX-License-Identifier: GPL-3.0-or-later

//! Yard events: the hedge rows and planting areas a placed building's asset asks for, and the
//! buildings removed.
//!
//! The allocator only plans and queues; SimCore lays and removes the plants, because they are
//! vegetation edits and the allocator does not own vegetation.

use super::{BuildingAllocator, Site};
use super::entrance::{building_local_xz_basis, building_local_xz_pos};
use crate::assets::asset::{
    AnchorType, LotEdge, YardHedgeKind, YardLot, YardPlantKind, cut_row, cut_row_least,
    plan_yard_hedge, structure_footprint,
};
use crate::simulation::parcels::plot::Recipe;
use crate::simulation::parcels::plot::border::BorderStretch;
use crate::simulation::parcels::plot::fence::{FenceDriveway, FencePiece};
use crate::simulation::network::roadbed::SIDEWALK_CORNER_RADIUS_M;
use crate::simulation::zoning::ZoningSystem;
use godot::prelude::Vector2;

/// Stable identity of a zoned building's yard, on a lot or on a built parcel: its land's raw
/// [`LandId`](super::LandId) and that land's build generation, as the yard tables save them.
/// Building indices are swap-removed, so they cannot name what a yard hedge belongs to.
pub(crate) type YardKey = (u64, u32);

/// One planned hedge row in world metres, with whether each end may join a hedge it meets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct YardHedgeRowWorld {
    pub(crate) from: Vector2,
    pub(crate) to: Vector2,
    pub(crate) join_from: bool,
    pub(crate) join_to: bool,
}

/// One planting area in its lot's frame: `polygon` is asset-local `[x, z]`, and a local point
/// lands in the world at `origin + basis_x * x + basis_z * z`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct YardPlantingArea {
    pub(crate) plants: YardPlantKind,
    pub(crate) polygon: Vec<[f32; 2]>,
    pub(crate) origin: Vector2,
    pub(crate) basis_x: Vector2,
    pub(crate) basis_z: Vector2,
}

/// A yard change SimCore applies after the allocator step that made it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum YardEvent {
    /// A building was placed whose asset lines its yard with `hedge` along `rows` and plants
    /// `planting`; either may be absent.
    Placed {
        key: YardKey,
        hedge: Option<YardHedgeKind>,
        rows: Vec<YardHedgeRowWorld>,
        planting: Vec<YardPlantingArea>,
    },
    /// A house on a generated plot was placed, restored, or its plot changed: its hedge is laid
    /// on its built parcel's border (`docs/parcels.md` section 21.3, step 8), planned when the
    /// yards are published, where the parcel book is read.
    Border(YardKey),
    /// The fence of the industrial plot of the key is planned again, as it stands, with no
    /// neighbour's border laid again: a load (`PARCEL-13` round P13v; fences are not saved).
    Fence(YardKey),
    /// The yard props of the house on the generated plot of the key are planned again, as it
    /// stands: a load (`PARCEL-13` round P13x; props are not saved).
    Props(YardKey),
    /// A zoned building was removed.
    Removed(YardKey),
}

// How deep beyond a lot line a road must reach for the line to border it: a road's sidewalk back
// edge lies on the line of the lattice it laid, so any positive depth finds it there.
const STREET_SIDE_PROBE_M: f32 = 0.5;

// How far apart the front corners of two lots may stand and still share a side line: the wedge
// a curve leaves between rigid lots opens at most this wide at the street.
const SHARED_SIDE_FRONT_GAP_M: f32 = 4.0;
// Side lines turned further apart than this belong to lots on different streets, not a curve.
const SHARED_SIDE_MAX_TURN_COS: f32 = 0.866;
// How close a row end must lie to a lot line to count as standing on it; rows are planned in
// the asset's frame and moved into the world, so this only absorbs f32 rounding.
const ON_LOT_LINE_M: f32 = 0.05;

/// A lot side line and the line it shares with the neighbouring lot across a curve's wedge.
/// Lots are rigid rectangles, so on a curve two neighbours' side lines splay apart; each yard
/// moves its hedge onto the wedge's centre line instead, so both lay one hedge there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SharedLotSide {
    /// The lot's own side line, from its front corner to its rear corner.
    front: Vector2,
    rear: Vector2,
    /// The shared line: it starts midway between the two front corners and runs midway between
    /// the two side directions.
    shared_front: Vector2,
    shared_dir: Vector2,
}

/// The side lines of parcel `parcel_id` that a neighbouring lot across a curve shares, from the
/// parcel index. Lots on a straight street share their side lines already and come back
/// unchanged. Deterministic: both lots of a pair compute the same shared line, as the midpoint
/// and the direction sum are symmetric. O(parcels in the lot's chunks).
pub(crate) fn shared_lot_sides(zoning: &ZoningSystem, parcel_id: u64) -> Vec<SharedLotSide> {
    let Some(lot) = zoning.parcel_by_raw_id(parcel_id) else {
        return Vec::new();
    };
    // Corners run front-left, front-right, rear-right, rear-left.
    let sides = |c: [Vector2; 4]| [(c[0], c[3]), (c[1], c[2])];
    let pad = Vector2::splat(SHARED_SIDE_FRONT_GAP_M);
    let mut shared = Vec::new();
    for (front, rear) in sides(lot.corners()) {
        let Some(dir) = (rear - front).try_normalized() else {
            continue;
        };
        let outward = (front - lot.center()).dot(dir.orthogonal()).signum() * dir.orthogonal();
        let mut best: Option<(f32, u64, Vector2, Vector2)> = None;
        zoning
            .parcels
            .visit_in_bounds(front - pad, front + pad, |other| {
                if other.id().raw() == parcel_id || (other.center() - front).dot(outward) <= 0.0 {
                    return;
                }
                for (other_front, other_rear) in sides(other.corners()) {
                    let gap = other_front.distance_to(front);
                    let Some(other_dir) = (other_rear - other_front).try_normalized() else {
                        continue;
                    };
                    let key = (gap, other.id().raw());
                    if gap <= SHARED_SIDE_FRONT_GAP_M
                        && dir.dot(other_dir) >= SHARED_SIDE_MAX_TURN_COS
                        && best.is_none_or(|(g, id, _, _)| key < (g, id))
                    {
                        best = Some((gap, other.id().raw(), other_front, other_dir));
                    }
                }
            });
        let Some((_, _, other_front, other_dir)) = best else {
            continue;
        };
        let Some(shared_dir) = (dir + other_dir).try_normalized() else {
            continue;
        };
        shared.push(SharedLotSide {
            front,
            rear,
            shared_front: (front + other_front) * 0.5,
            shared_dir,
        });
    }
    shared
}

/// Moves a yard's hedge rows onto the side lines it shares (see [`SharedLotSide`]). A row along
/// a side moves onto the shared line at the same depth from the street; a row ending on a side
/// runs on, or stops short, to meet the shared line. Rows off the lot lines stay as planned.
/// O(rows * sides).
pub(crate) fn fit_rows_to_shared_sides(rows: &mut [YardHedgeRowWorld], sides: &[SharedLotSide]) {
    for side in sides {
        let Some(dir) = (side.rear - side.front).try_normalized() else {
            continue;
        };
        let on_side = |p: Vector2| (p - side.front).dot(dir.orthogonal()).abs() <= ON_LOT_LINE_M;
        for row in rows.iter_mut() {
            let (from_on, to_on) = (on_side(row.from), on_side(row.to));
            if from_on && to_on {
                let shared =
                    |p: Vector2| side.shared_front + side.shared_dir * (p - side.front).dot(dir);
                row.from = shared(row.from);
                row.to = shared(row.to);
                continue;
            }
            let meet = |end: Vector2, other: Vector2| {
                let along = end - other;
                let denom = along.cross(side.shared_dir);
                if denom.abs() <= f32::EPSILON {
                    return end;
                }
                other + along * ((side.shared_front - other).cross(side.shared_dir) / denom)
            };
            if from_on && row.join_from {
                row.from = meet(row.from, row.to);
            } else if to_on && row.join_to {
                row.to = meet(row.to, row.from);
            }
        }
    }
}

// A site's paving as asset-local polygons and its parts' plan boxes.
type YardShapes = (Vec<Vec<[f32; 2]>>, Vec<[[f32; 2]; 2]>);

// What a hedge row keeps off: the site's paving and its parts' plan boxes. O(surface vertices +
// parts).
fn yard_shapes(site: &Site<'_>) -> YardShapes {
    let surfaces = (site.surfaces.iter())
        .map(|surface| surface.vertices.clone())
        .collect();
    let structures = (site.asset.manifest.mesh_parts.iter())
        .filter_map(structure_footprint)
        .collect();
    (surfaces, structures)
}

impl BuildingAllocator {
    /// Queues the yard of the building at `building_idx`, if its asset authors a hedge or
    /// planting areas and it stands on land of its own: a zoning lot, or a built parcel, whose
    /// yard is laid from its placing rectangle and pose as a lot's (`docs/parcels.md` section
    /// 18.4). A house on a generated plot queues its border instead (`YardEvent::Border`, 21.3
    /// step 8), whatever its asset authors. O(rows * samples * surface and wall vertices + area vertices) from the asset's own
    /// geometry.
    pub(crate) fn queue_yard(&mut self, building_idx: usize, zone_cell_m: f32) {
        let Some(building) = self.buildings.get(building_idx) else {
            return;
        };
        let Some(site) = self.sites().site_of(building) else {
            return;
        };
        if building.parcel_id.is_none() {
            return;
        }
        // A generated plot lays no yard of its asset: its hedge stands on its parcel's border
        // (none for a row house, round P13w: `lay_border` lays nothing there).
        if site.is_generated() {
            let key = (building.parcel_id.raw(), building.build_generation);
            self.pending_yards.push(YardEvent::Border(key));
            return;
        }
        if site.yard_hedge.is_none() && site.yard_planting.is_empty() {
            return;
        }
        let frontage = site.asset.manifest.building_frontage_forward();
        // The lot's street sides beyond its front are found against the roads when the yard is
        // laid (`publish_yards`), which plans the rows again for a corner lot.
        let rows = self.yard_hedge_rows(building_idx, zone_cell_m, &[]);
        let (basis_x, basis_z) = building_local_xz_basis(building.facing_dir, frontage);
        let origin = Vector2::new(building.center_x, building.center_y);
        let planting = site
            .yard_planting
            .iter()
            .map(|area| YardPlantingArea {
                plants: area.plants,
                polygon: area.vertices.clone(),
                origin,
                basis_x,
                basis_z,
            })
            .collect();
        let event = YardEvent::Placed {
            key: (building.parcel_id.raw(), building.build_generation),
            hedge: site.yard_hedge.as_ref().map(|yard| yard.hedge),
            rows,
            planting,
        };
        self.pending_yards.push(event);
    }

    // The building at `building_idx` with its site, if the site has a yard hedge.
    fn yard_hedge_of(&self, building_idx: usize) -> Option<(&super::Building, Site<'_>)> {
        let building = self.buildings.get(building_idx)?;
        let site = self.sites().site_of(building)?;
        site.yard_hedge.is_some().then_some((building, site))
    }

    /// The yard hedge rows of the building at `building_idx` in world metres, the rows of
    /// `street_edges` inset as the front row is (`ZONE-16`); none when its asset authors no
    /// hedge. O(rows * samples * surface and wall vertices).
    pub(crate) fn yard_hedge_rows(
        &self,
        building_idx: usize,
        zone_cell_m: f32,
        street_edges: &[LotEdge],
    ) -> Vec<YardHedgeRowWorld> {
        let Some((building, site)) = self.yard_hedge_of(building_idx) else {
            return Vec::new();
        };
        let Some(yard) = site.yard_hedge.as_deref() else {
            return Vec::new();
        };
        let manifest = &site.asset.manifest;
        let frontage = manifest.building_frontage_forward();
        let (surfaces, structures) = yard_shapes(&site);
        // The footprint's walls (`BUILD-06` F3), derived once at registration.
        let walls = site.asset.walls.as_deref().filter(|walls| walls.has_footprint());
        let outer_rings: Vec<&[[f32; 2]]> = walls.iter().flat_map(|w| w.outer_rings()).collect();
        let solids: Vec<&[[f32; 2]]> = walls.iter().flat_map(|w| w.solids()).collect();
        let entrance = site
            .anchors
            .iter()
            .find(|anchor| anchor.anchor_type == AnchorType::Entrance && anchor.name == "main")
            .map(|anchor| [anchor.position[0], anchor.position[2]]);
        // The hedge plan's lot is centred on the origin (`YardLot`): an authored site's is.
        let [half_width_m, half_depth_m] = site.lot(zone_cell_m).half_size();
        let lot = YardLot {
            half_width_m,
            half_depth_m,
            frontage: [frontage[0], frontage[2]],
            surfaces: &surfaces,
            entrance,
            structures: &structures,
            outer_rings: &outer_rings,
            solids: &solids,
            street_edges,
        };
        let world = |p: [f32; 2]| building_local_xz_pos(building, [p[0], 0.0, p[1]], frontage);
        plan_yard_hedge(&lot, &yard.edges)
            .into_iter()
            .map(|row| YardHedgeRowWorld {
                from: world(row.from),
                to: world(row.to),
                join_from: row.join_from,
                join_to: row.join_to,
            })
            .collect()
    }

    /// The border rows of the house at `building_idx` on its generated plot (`docs/parcels.md`
    /// section 21.3, step 8): each stretch of `stretches` (world millimetres, from
    /// [`border_stretches`](crate::simulation::parcels::plot::border::border_stretches)) in
    /// world metres, cut where it comes within 0.6 m of the site's paving or the building's
    /// walls, the authored yard's sampled test (`cut_row`), so the drive's opening follows.
    /// A join flag stays only at a stretch's own end. `O(L / 0.25 x V)` for the rows' length
    /// `L` and the paving's and walls' `V` vertices.
    pub(crate) fn border_rows(
        &self,
        building_idx: usize,
        stretches: &[BorderStretch],
    ) -> Vec<YardHedgeRowWorld> {
        let mut rows = Vec::new();
        self.border_cuts(building_idx, stretches, None, |_, from, to, join_from, join_to| {
            rows.push(YardHedgeRowWorld {
                from,
                to,
                join_from,
                join_to,
            })
        });
        rows
    }

    /// The fence's pieces of the plot at `building_idx` (round P13v): [`Self::border_rows`]'
    /// cut on `stretches`, every open piece kept however short, each in millimetres on its
    /// stretch (the stretch's own ends exact, a cut's end its offset along the stretch rounded
    /// to the millimetre), in order. `O(L / 0.25 x V)`.
    pub(crate) fn fence_pieces(&self, building_idx: usize, stretches: &[BorderStretch]) -> Vec<FencePiece> {
        let mut pieces = Vec::new();
        let mut cuts = Vec::new();
        self.border_cuts(building_idx, stretches, Some(&mut cuts), |_, _, _, _, _| {});
        for (line, s0, s1) in cuts {
            let stretch = &stretches[line];
            let e = [stretch.to[0] - stretch.from[0], stretch.to[1] - stretch.from[1]];
            let length = ((e[0] as f64).powi(2) + (e[1] as f64).powi(2)).sqrt();
            let point = |s: f32, end: [i64; 2]| {
                let t = f64::from(s) * 1000.0 / length;
                if t >= 1.0 - 1e-9 {
                    return end;
                }
                [
                    stretch.from[0] + (e[0] as f64 * t).round() as i64,
                    stretch.from[1] + (e[1] as f64 * t).round() as i64,
                ]
            };
            let from = if s0 <= 0.0 { stretch.from } else { point(s0, stretch.to) };
            pieces.push(FencePiece {
                from,
                to: point(s1, stretch.to),
                line,
            });
        }
        pieces
    }

    /// The site's Driveways of the building at `building_idx` in world millimetres as the fence
    /// reads them (round P13v): point, forward (a thousandth of a metre a unit) and width.
    /// O(anchors).
    pub(crate) fn fence_driveways(&self, building_idx: usize) -> Vec<FenceDriveway> {
        let Some(building) = self.buildings.get(building_idx) else {
            return Vec::new();
        };
        let Some(site) = self.sites().site_of(building) else {
            return Vec::new();
        };
        let frontage = site.asset.manifest.building_frontage_forward();
        let mm = |v: f32| (f64::from(v) * 1000.0).round() as i64;
        (site.anchors.iter())
            .filter(|a| a.anchor_type == AnchorType::Driveway)
            .filter_map(|a| {
                let at = building_local_xz_pos(building, a.position, frontage);
                let ahead = building_local_xz_pos(
                    building,
                    [a.position[0] + a.forward[0], 0.0, a.position[2] + a.forward[2]],
                    frontage,
                );
                Some(FenceDriveway {
                    at: [mm(at.x), mm(at.y)],
                    forward: [mm(ahead.x - at.x), mm(ahead.y - at.y)],
                    width: mm(a.width_m?),
                })
            })
            .collect()
    }

    // The cut of `stretches` on the site of the building at `building_idx`: each open piece to
    // `emit` with its stretch's index, its world ends and its join flags; with `cuts`, every
    // piece however short also recorded there as (stretch, start, end) metres along it, and
    // `cut_row`'s least piece otherwise.
    fn border_cuts(
        &self,
        building_idx: usize,
        stretches: &[BorderStretch],
        mut cuts: Option<&mut Vec<(usize, f32, f32)>>,
        mut emit: impl FnMut(usize, Vector2, Vector2, bool, bool),
    ) {
        let Some(building) = self.buildings.get(building_idx) else {
            return;
        };
        let Some(site) = self.sites().site_of(building) else {
            return;
        };
        let frontage = site.asset.manifest.building_frontage_forward();
        let (surfaces, structures) = yard_shapes(&site);
        let walls = site.asset.walls.as_deref().filter(|walls| walls.has_footprint());
        let outer_rings: Vec<&[[f32; 2]]> = walls.iter().flat_map(|w| w.outer_rings()).collect();
        let solids: Vec<&[[f32; 2]]> = walls.iter().flat_map(|w| w.solids()).collect();
        // Only the paving and walls are read: the lot's size, frontage and entrance are not.
        let lot = YardLot {
            half_width_m: 0.0,
            half_depth_m: 0.0,
            frontage: [frontage[0], frontage[2]],
            surfaces: &surfaces,
            entrance: None,
            structures: &structures,
            outer_rings: &outer_rings,
            solids: &solids,
            street_edges: &[],
        };
        let (basis_x, basis_z) = building_local_xz_basis(building.facing_dir, frontage);
        let origin = Vector2::new(building.center_x, building.center_y);
        // The basis is orthonormal, so a world point's asset-local one is its two projections.
        let local = |p: Vector2| [(p - origin).dot(basis_x), (p - origin).dot(basis_z)];
        let metres = |p: [i64; 2]| {
            Vector2::new((p[0] as f64 / 1000.0) as f32, (p[1] as f64 / 1000.0) as f32)
        };
        for (index, stretch) in stretches.iter().enumerate() {
            let (from, to) = (metres(stretch.from), metres(stretch.to));
            let span = to - from;
            let length = span.length();
            if length <= 0.0 {
                continue;
            }
            let along = span / length;
            let point = |s: f32| from + along * s;
            let blocked = |s| lot.near_paving_or_walls(local(point(s)));
            let corners = [stretch.join_from, stretch.join_to];
            match cuts.as_deref_mut() {
                Some(cuts) => cut_row_least(length, 1.0e-3, blocked, corners, |s0, s1, _, _| {
                    // a piece reaching the stretch's end keeps its exact end
                    cuts.push((index, s0, if s1 >= length { f32::INFINITY } else { s1 }))
                }),
                None => cut_row(length, blocked, corners, |s0, s1, join_from, join_to| {
                    emit(index, point(s0), point(s1), join_from, join_to)
                }),
            }
        }
    }

    /// The hedged edges of the lot of the building at `building_idx`, other than its front,
    /// that border a road (`ZONE-16`): a corner lot's street side. `meets_road` is asked about
    /// the strip just outside each such lot line as four world XZ corners, kept clear of the
    /// line's corners by the sidewalk's corner radius so the front road's rounding at a corner
    /// does not count. O(hedged edges) calls of `meets_road`.
    pub(crate) fn yard_street_edges(
        &self,
        building_idx: usize,
        zone_cell_m: f32,
        mut meets_road: impl FnMut(&[[f64; 2]; 4]) -> bool,
    ) -> Vec<LotEdge> {
        let Some((building, site)) = self.yard_hedge_of(building_idx) else {
            return Vec::new();
        };
        let Some(yard) = site.yard_hedge.as_deref() else {
            return Vec::new();
        };
        let frontage = site.asset.manifest.building_frontage_forward();
        let [half_width_m, half_depth_m] = site.lot(zone_cell_m).half_size();
        let lot = YardLot {
            half_width_m,
            half_depth_m,
            frontage: [frontage[0], frontage[2]],
            surfaces: &[],
            entrance: None,
            structures: &[],
            outer_rings: &[],
            solids: &[],
            street_edges: &[],
        };
        [LotEdge::Back, LotEdge::Left, LotEdge::Right]
            .into_iter()
            .filter(|edge| yard.edges.contains(edge))
            .filter(|&edge| {
                let strip = lot
                    .outside_strip(edge, STREET_SIDE_PROBE_M, SIDEWALK_CORNER_RADIUS_M as f32)
                    .map(|p| {
                        let world = building_local_xz_pos(building, [p[0], 0.0, p[1]], frontage);
                        [f64::from(world.x), f64::from(world.y)]
                    });
                meets_road(&strip)
            })
            .collect()
    }

    /// Queues at a load the borders of the buildings on generated plots whose border is not the
    /// hedge (`docs/parcels.md` section 21.3, step 8):
    ///
    /// - the fence, while a fence family is registered (`PARCEL-13` round P13v): fences are not
    ///   saved. A plot whose yard record holds a hedge (`has_hedge`: a save made without the fence
    ///   family) lays its border again (its removal, then its border, so the hedge goes and the
    ///   borders beside it leave the line); any other plans its fence alone (`YardEvent::Fence`),
    ///   with no neighbour's border laid again;
    /// - none (round P13w, the row houses; round BG2, the shops): a plot whose record holds a
    ///   hedge (a save made before) has it removed, whole, and the borders it stood beside laid
    ///   again, so they take the lines it held (`YardEvent::Removed` of a standing bare plot).
    ///
    /// And the yard props of every house on a generated plot of the house recipe, while a yard
    /// prop is registered (`PARCEL-13` round P13x, `YardEvent::Props`): props are not saved.
    ///
    /// O(buildings).
    pub(crate) fn queue_loaded_borders(&mut self, has_hedge: impl Fn(YardKey) -> bool) {
        use crate::simulation::parcels::plot::BorderKind;
        let fenced = self.registry.fence_family().is_some();
        let propped = self.registry.yard_prop_ids().next().is_some();
        let mut events = Vec::new();
        for building in &self.buildings {
            let Some(site) = self.sites().site_of(building) else {
                continue;
            };
            let plots = (site.asset.plots.as_ref())
                .and_then(|plots| plots.as_ref().ok())
                .filter(|_| site.is_generated());
            let border = plots.map(|plots| plots.recipe().border());
            let key = (building.parcel_id.raw(), building.build_generation);
            if propped && plots.is_some_and(|plots| plots.recipe() == Recipe::House) {
                events.push(YardEvent::Props(key));
            }
            match border {
                Some(BorderKind::Fence) if fenced => {
                    if has_hedge(key) {
                        events.push(YardEvent::Removed(key));
                        events.push(YardEvent::Border(key));
                    } else {
                        events.push(YardEvent::Fence(key));
                    }
                }
                Some(BorderKind::Bare) if has_hedge(key) => events.push(YardEvent::Removed(key)),
                _ => {}
            }
        }
        self.pending_yards.extend(events);
    }

    /// Queues the border of the building at `building_idx` on its generated plot to be laid
    /// again (its removal, then its border, as a level change does): a road edit moved the
    /// frontage its border was laid with (`docs/parcels.md` section 21.3, step 8, round P13k),
    /// or a road edit's undo gave the building back on roads it restores after (`PARCEL-31`;
    /// any yard, an authored one laid again as placed), or a removal's undo gave it back
    /// (`PARCEL-53`: the entrance rebuild may have queued its border already). `O(1)`.
    pub(crate) fn queue_border_again(&mut self, building_idx: usize, zone_cell_m: f32) {
        self.queue_yard_removal(building_idx);
        self.queue_yard(building_idx, zone_cell_m);
    }

    // Queues the removal of a zoned building's yard. SimCore ignores a yard it laid no hedge for.
    pub(super) fn queue_yard_removal(&mut self, building_idx: usize) {
        if let Some(building) = self.buildings.get(building_idx)
            && !building.parcel_id.is_none()
        {
            let key = (building.parcel_id.raw(), building.build_generation);
            self.pending_yards.push(YardEvent::Removed(key));
        }
    }
}
