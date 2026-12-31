// SPDX-License-Identifier: GPL-3.0-or-later

//! The taxi of drive mode (`docs/vehicles.md` "Jobs"): who could be driven, the road there, and
//! hiding who sits in the car.
//!
//! It only reads the simulation. A passenger keeps walking to their destination in it, undrawn.
//! Every call answers `false` while the simulation thread holds the core, so a frame never waits.

use super::*;
use crate::assets::{Anchor, AnchorType, AssetManifest};
use crate::simulation::buildings::allocator::{
    Building, BuildingSiteClient, building_local_xz_pos, site_footprint_contains,
};
use crate::simulation::economy::agents::{
    MODE_WALK, TRANSIT_IN_BUILDING, TRANSIT_NETWORK, transit_is_visible,
};
use crate::simulation::network::graph::{Edge, RegionGraph};
use crate::simulation::network::types::TransitFlags;
use crate::simulation::zoning::ZoneType;

/// How far from a point its road may be.
const ROAD_REACH_M: f32 = 80.0;
/// How far a walker on its pavement is from a road's middle.
pub(super) const PAVEMENT_REACH_M: f32 = 14.0;
/// How far from the carriageway someone waits.
const FROM_KERB_M: f32 = 1.1;
/// A helipad this near a hospital's middle serves it.
const PAD_REACH_M: f32 = 150.0;
/// The grid a yard's paving is measured on, and the least worth sweeping.
const YARD_STEP_M: f32 = 1.0;
const YARD_LEAST_M2: f32 = 120.0;
/// Prices the way to and from the junctions against the route's seconds.
const TOWN_SPEED_MPS: f32 = 13.0;

#[godot_api(secondary)]
impl SimulationNode {
    /// Up to `max_count` people within `radius_m` of `near` with at least `min_trip_m` to go as the
    /// crow flies: first those walking somewhere, then those at home or work who could go to the
    /// other, placed on the pavement before their door; each nearest first: `id` (the render ID),
    /// `walks` (whether they are out),
    /// `way` (from the kerb at their destination to its door, the way its walkers take), `place` (its
    /// asset's name), `home` (`own`, `other` or empty: a home, and theirs), `stop` (the lane beside them), `kerb` (the carriageway's edge there), and to draw them `type` (the walker bucket)
    /// and `row` (its 16 floats).
    /// `O(agents)`, for a few calls a second.
    #[func]
    pub fn get_taxi_fares(
        &self,
        near: Vector3,
        radius_m: f32,
        min_trip_m: f32,
        max_count: i64,
    ) -> Variant {
        let Some(mut core) = self.try_lock_core() else {
            return false.to_variant();
        };
        core.prepare_site_queries();
        let agents = &core.agents;
        let door_of = |building: usize| Some(core.allocator.entrances.get(building)?.door_pos);
        let near = Vector2::new(near.x, near.z);
        let mut found: Vec<(bool, f32, usize, usize)> = (0..agents.len())
            .filter_map(|i| {
                let inside = agents.transit[i] == TRANSIT_IN_BUILDING;
                let (at, door, to) = if inside {
                    let (home, work) = (agents.home_building[i], agents.work_building[i]);
                    let to = if agents.current_building[i] == home {
                        work
                    } else {
                        home
                    };
                    (door_of(agents.current_building[i])?, door_of(to)?, to)
                } else if agents.transit_mode[i] == MODE_WALK
                    && agents.transit[i] == TRANSIT_NETWORK
                {
                    let at = Vector2::new(agents.pos_x[i], agents.pos_y[i]);
                    let to = agents.target_building[i];
                    (at, door_of(to)?, to)
                } else {
                    return None;
                };
                let far = at.distance_to(near);
                (far <= radius_m
                    && at.distance_to(door) >= min_trip_m
                    && !core.taxi_riders.contains(&(agents.render_id[i] as i64)))
                .then_some((inside, far, i, to))
            })
            .collect();
        found.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)));
        found
            .into_iter()
            .filter_map(|(inside, _, i, to)| {
                let (key, mut row) = core.walker_row(i)?;
                let mut at = Vector3::new(row[3], row[7], row[11]);
                if inside {
                    let from = core.allocator.entrances.get(agents.current_building[i])?;
                    at = Vector3::new(from.curb_pos.x, 0.0, from.curb_pos.y);
                }
                let reach_m = if inside {
                    ROAD_REACH_M
                } else {
                    PAVEMENT_REACH_M
                };
                // One on a path away from the roads cannot be picked up.
                let road = nearest_road(&core.region_graph, at, reach_m)?;
                let aside = Vector3::new(at.x - road.at.x, 0.0, at.z - road.at.z);
                let aside = if aside.length() > 0.1 {
                    aside.normalized()
                } else {
                    Vector3::ZERO
                };
                if inside {
                    // They wait on the pavement before their door.
                    let kerb = road.at + aside * (road.edge.width * 0.5 + FROM_KERB_M);
                    let y = core.get_world_surface_height_internal(Vector2::new(kerb.x, kerb.z));
                    (row[3], row[7], row[11]) = (kerb.x, y, kerb.z);
                }
                let building = core.allocator.buildings.get(to)?;
                let home = if to == agents.home_building[i] {
                    "own"
                } else if building.zone_type == ZoneType::Residential {
                    "other"
                } else {
                    ""
                };
                Some(vdict! {
                    "id": agents.render_id[i] as i64,
                    "walks": !inside,
                    "way": way_in(&core, to)?,
                    "place": place_of(&core, building),
                    "home": home,
                    "stop": road.at + aside * (road.edge.width * 0.25),
                    "kerb": road.at + aside * (road.edge.width * 0.5),
                    "type": i64::from(key),
                    "row": PackedFloat32Array::from(row.as_slice()),
                })
            })
            .take(usize::try_from(max_count).unwrap_or(0))
            .collect::<Array<VarDictionary>>()
            .to_variant()
    }

    /// Places within `radius_m` of `near` that goods could go from or to: of the homes lived in, the
    /// shops and the industry up to `per_zone` each, spread evenly over the distance, nearest first.
    /// Each has `id` (its index now), `zone` (`residential`, `commercial` or `industrial`), `place`
    /// (its asset's name), `way` (from the kerb to its door) and `stop` (the lane beside it).
    /// `O(buildings)`, for when the player asks.
    #[func]
    pub fn get_delivery_places(&self, near: Vector3, radius_m: f32, per_zone: i64) -> Variant {
        let Some(mut core) = self.try_lock_core() else {
            return false.to_variant();
        };
        core.prepare_site_queries();
        let near = Vector2::new(near.x, near.z);
        let per_zone = usize::try_from(per_zone).unwrap_or(0);
        let mut places = Array::<VarDictionary>::new();
        for (zone, name) in [
            (ZoneType::Residential, "residential"),
            (ZoneType::Commercial, "commercial"),
            (ZoneType::Industrial, "industrial"),
        ] {
            let mut found: Vec<(f32, usize)> = core
                .allocator
                .buildings
                .iter()
                .enumerate()
                .filter(|(_, b)| b.zone_type == zone && !b.is_under_construction())
                .filter(|(_, b)| zone != ZoneType::Residential || b.occupancy > 0)
                .map(|(i, b)| (near.distance_to(Vector2::new(b.center_x, b.center_y)), i))
                .filter(|(far, _)| *far <= radius_m)
                .collect();
            found.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            let count = found.len().min(per_zone);
            for k in 0..count {
                let i = found[k * found.len() / count].1;
                if let Some(place) = place_by_road(&core, i, name) {
                    places.push(&place);
                }
            }
        }
        places.to_variant()
    }

    /// Hospitals and industry within `radius_m` of `near` with a paved yard to sweep, nearest first,
    /// at most `most`: places as [`Self::get_delivery_places`] gives them (a hospital's `zone` is
    /// `healthcare`), with `spots`, the paving's points on a grid of `YARD_STEP_M` outside the
    /// walls. Yards under `YARD_LEAST_M2` are left out. `O(buildings log buildings + yard area)`,
    /// for when the player asks.
    #[func]
    pub fn get_yards_to_sweep(&self, near: Vector3, radius_m: f32, most: i64) -> Variant {
        let Some(mut core) = self.try_lock_core() else {
            return false.to_variant();
        };
        core.prepare_site_queries();
        let near = Vector2::new(near.x, near.z);
        let mut found: Vec<(f32, usize, &str)> = (core.allocator.buildings.iter().enumerate())
            .filter(|(_, b)| !b.is_under_construction())
            .filter_map(|(i, b)| {
                let zone = if b.zone_type == ZoneType::Industrial {
                    "industrial"
                } else {
                    is_hospital(&core, b).then_some("healthcare")?
                };
                let far = near.distance_to(Vector2::new(b.center_x, b.center_y));
                (far <= radius_m).then_some((far, i, zone))
            })
            .collect();
        found.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let least = (YARD_LEAST_M2 / (YARD_STEP_M * YARD_STEP_M)) as usize;
        (found.into_iter())
            .filter_map(|(_, i, zone)| {
                let spots = yard_spots(core.allocator.building_sites.get(i)?);
                if spots.len() < least {
                    return None;
                }
                let mut place = place_by_road(&core, i, zone)?;
                place.set("spots", PackedVector2Array::from(spots));
                Some(place)
            })
            .take(usize::try_from(most).unwrap_or(0))
            .collect::<Array<VarDictionary>>()
            .to_variant()
    }

    /// The hospital nearest `near`, as [`Self::get_delivery_places`] gives a place, with `zone`
    /// `healthcare`, `pads` and `yard`; empty in a city without one that can be driven to. The pads are
    /// where a helicopter can bring someone: its own decks, then those of buildings within
    /// `PAD_REACH_M`, nearest first, each its middle and the door people leave it by. `yard` is the way of
    /// an ambulance in its yard, as [`ambulance_yard`] gives it, or empty. `O(buildings
    /// log buildings)`, for when the player asks.
    #[func]
    pub fn get_nearest_hospital(&self, near: Vector3) -> Variant {
        let Some(mut core) = self.try_lock_core() else {
            return false.to_variant();
        };
        core.prepare_site_queries();
        let near = Vector2::new(near.x, near.z);
        let mut found: Vec<(f32, usize)> = core
            .allocator
            .buildings
            .iter()
            .enumerate()
            .filter(|(_, b)| !b.is_under_construction() && is_hospital(&core, b))
            .map(|(i, b)| (near.distance_to(Vector2::new(b.center_x, b.center_y)), i))
            .collect();
        found.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        found
            .into_iter()
            .find_map(|(_, i)| {
                let mut place = place_by_road(&core, i, "healthcare")?;
                place.set("pads", pads_of(&core, i));
                let hospital = &core.allocator.buildings[i];
                let entry = core.allocator.registry.get(&hospital.asset_id);
                let yard = entry.and_then(|entry| ambulance_yard(hospital, &entry.manifest));
                let yard = yard.as_ref().map_or(&[][..], |yard| &yard[..]);
                place.set("yard", PackedVector3Array::from(yard));
                Some(place)
            })
            .unwrap_or_default()
            .to_variant()
    }

    /// The quickest drive from the road beside `from` to the road beside `to`: `points` in the
    /// right-hand lanes, `length_m`, and `to_kerb_m`, from their end to the kerb, or empty without one. `O(route search + its points)`.
    #[func]
    pub fn get_taxi_route(&self, from: Vector3, to: Vector3) -> Variant {
        let Some(mut core) = self.try_lock_core() else {
            return false.to_variant();
        };
        core.transit_network.install_pending_cch();
        let Some(points) = drive_route(&core.region_graph, from, to, |a, b| {
            core.transit_network
                .cch_graph
                .find_path(
                    a,
                    b,
                    usize::MAX,
                    usize::MAX,
                    &core.region_graph,
                    TransitFlags::CAR,
                )
                .map(|(cost, _, path)| (cost, path))
        }) else {
            return VarDictionary::new().to_variant();
        };
        // From the lane it ends in to the kerb on the right.
        let to_kerb_m = nearest_road(&core.region_graph, to, ROAD_REACH_M).map_or(0.0, |road| {
            let two_way = road.edge.fwd_lanes > 0 && road.edge.bkw_lanes > 0;
            road.edge.width * if two_way { 0.25 } else { 0.5 }
        });
        vdict! {
            "length_m": length_of(&points),
            "to_kerb_m": to_kerb_m,
            "points": PackedVector3Array::from(points.as_slice()),
        }
        .to_variant()
    }

    /// Leaves the walkers with the render IDs `riders` undrawn from the next snapshot, and shows
    /// those of the last call again. Returns the riders still walking. `O(agents · riders)`.
    #[func]
    pub fn set_taxi_riders(&self, riders: PackedInt64Array) -> Variant {
        let Some(mut core) = self.try_lock_core() else {
            return false.to_variant();
        };
        core.taxi_riders = riders.to_vec();
        if core.taxi_riders.is_empty() {
            return PackedInt64Array::new().to_variant();
        }
        let agents = &core.agents;
        (0..agents.len())
            .filter(|&i| {
                agents.transit_mode[i] == MODE_WALK
                    && transit_is_visible(agents.transit[i])
                    && core.taxi_riders.contains(&(agents.render_id[i] as i64))
            })
            .map(|i| agents.render_id[i] as i64)
            .collect::<PackedInt64Array>()
            .to_variant()
    }
}

// The way walkers take into a building, kerb first and door last, on the ground: its paved way, or
// the straight line where it has none.
fn way_in(core: &SimCore, building: usize) -> Option<PackedVector3Array> {
    let entrance = core.allocator.entrances.get(building)?;
    if entrance.edge_idx == usize::MAX {
        return None;
    }
    let paved = core.allocator.walk_ways.way(building);
    let straight = [entrance.door_pos, entrance.curb_pos];
    let way = if paved.len() > 1 { paved } else { &straight };
    Some(
        way.iter()
            .rev()
            .map(|&at| Vector3::new(at.x, core.get_world_surface_height_internal(at), at.y))
            .collect(),
    )
}

// A place the player drives to: building `i` of `zone` with its way in and the lane beside it.
pub(super) fn place_by_road(core: &SimCore, i: usize, zone: &str) -> Option<VarDictionary> {
    let way = way_in(core, i)?;
    let kerb = way[0];
    let road = nearest_road(&core.region_graph, kerb, PAVEMENT_REACH_M)?;
    let aside = Vector3::new(kerb.x - road.at.x, 0.0, kerb.z - road.at.z);
    let aside = aside.try_normalized().unwrap_or(Vector3::ZERO);
    Some(vdict! {
        "id": i as i64,
        "zone": zone,
        "place": place_of(core, &core.allocator.buildings[i]),
        "way": way,
        "stop": road.at + aside * (road.edge.width * 0.25),
    })
}

fn is_hospital(core: &SimCore, building: &Building) -> bool {
    let entry = core.allocator.registry.get(&building.asset_id);
    let data = entry.and_then(|entry| entry.manifest.building.as_ref());
    data.is_some_and(|data| data.service_class.as_deref() == Some("healthcare"))
}

// The points of the grid of YARD_STEP_M on the paving of `site`, outside its walls.
fn yard_spots(site: &BuildingSiteClient) -> Vec<Vector2> {
    let paving = || site.surfaces.iter().map(|surface| &surface.vertices_world[..]);
    let Some(first) = paving().flatten().next().copied() else {
        return Vec::new();
    };
    let (low, high) = (paving().flatten()).fold((first, first), |(low, high), p| {
        (low.coord_min(*p), high.coord_max(*p))
    });
    let (low, high) = (low / YARD_STEP_M, high / YARD_STEP_M);
    let mut spots = Vec::new();
    for z in low.y.ceil() as i32..=high.y.floor() as i32 {
        for x in low.x.ceil() as i32..=high.x.floor() as i32 {
            let at = Vector2::new(x as f32, z as f32) * YARD_STEP_M;
            if paving().any(|surface| site_footprint_contains(surface, at))
                && !site.yard_walls().any(|wall| site_footprint_contains(wall, at))
            {
                spots.push(at);
            }
        }
    }
    spots
}

// The landing decks that serve hospital `i`: pairs of the deck's middle and its door.
fn pads_of(core: &SimCore, i: usize) -> PackedVector3Array {
    let buildings = &core.allocator.buildings;
    let middle = |b: &Building| Vector2::new(b.center_x, b.center_y);
    let here = middle(&buildings[i]);
    let mut near: Vec<(f32, usize)> = (buildings.iter().enumerate())
        .filter(|(_, b)| !b.is_under_construction())
        .map(|(k, b)| (here.distance_to(middle(b)), k))
        .filter(|(far, k)| *k == i || *far <= PAD_REACH_M)
        .collect();
    near.sort_unstable_by(|a, b| (a.1 != i).cmp(&(b.1 != i)).then(a.0.total_cmp(&b.0)));
    let mut pads = PackedVector3Array::new();
    for (_, k) in near {
        let Some(entry) = core.allocator.registry.get(&buildings[k].asset_id) else {
            continue;
        };
        for (deck, door) in landing_decks(&buildings[k], &entry.manifest) {
            pads.push(deck);
            pads.push(door);
        }
    }
    pads
}

// Each helipad of `building` in the world: its middle and the door its anchor points to.
fn landing_decks<'a>(
    building: &'a Building,
    manifest: &'a AssetManifest,
) -> impl Iterator<Item = (Vector3, Vector3)> + 'a {
    let front = manifest.building_frontage_forward();
    (manifest.anchors.iter())
        .filter(|anchor| anchor.anchor_type == AnchorType::Helipad)
        .map(move |anchor| {
            let y = building.support_height_m + anchor.position[1];
            let world = |local: [f32; 3]| {
                let at = building_local_xz_pos(building, local, front);
                Vector3::new(at.x, y, at.y)
            };
            let way = anchor.length_m.unwrap_or(0.0);
            let door = [0, 1, 2].map(|axis| anchor.position[axis] + anchor.forward[axis] * way);
            (world(anchor.position), world(door))
        })
}

/// The way of an ambulance in `building`'s yard, in the world: the driveway's gate, where it stops,
/// and the door, first from before it and then on its sill. None without a bay, a driveway and a
/// service door.
fn ambulance_yard(building: &Building, manifest: &AssetManifest) -> Option<[Vector3; 4]> {
    let of = |kind: AnchorType| (manifest.anchors.iter()).filter(move |a| a.anchor_type == kind);
    let bay = of(AnchorType::AmbulanceBay).next()?;
    let flat = |at: [f32; 3]| Vector2::new(at[0], at[2]);
    let (stop, nose) = (flat(bay.position), flat(bay.forward).normalized_or_zero());
    // Behind it, and most nearly in line.
    let gate = of(AnchorType::Driveway)
        .map(|gate| (gate, flat(gate.position) - stop))
        .filter(|(_, way)| way.dot(nose) < 0.0)
        .min_by(|a, b| nose.cross(a.1).abs().total_cmp(&nose.cross(b.1).abs()))?
        .0;
    let rear = stop - nose * 5.0;
    let door = of(AnchorType::ServiceDoor).min_by(|a, b| {
        let far = |door: &Anchor| flat(door.position).distance_to(rear);
        far(a).total_cmp(&far(b))
    })?;
    let front = manifest.building_frontage_forward();
    let world = |local: [f32; 3]| {
        let at = building_local_xz_pos(building, local, front);
        Vector3::new(at.x, building.support_height_m + local[1], at.y)
    };
    let before = [0, 1, 2].map(|axis| door.position[axis] + door.forward[axis] * 1.5);
    Some([gate.position, bay.position, before, door.position].map(world))
}

fn place_of<'a>(core: &'a SimCore, building: &Building) -> &'a str {
    core.allocator.registry.display_name(&building.asset_id)
}

// `line`, driven along `edge` from its first point, moved to the middle of the right-hand side.
fn in_lane(edge: &Edge, line: Vec<Vector3>) -> Vec<Vector3> {
    if edge.fwd_lanes == 0 || edge.bkw_lanes == 0 {
        return line;
    }
    (0..line.len())
        .map(|i| {
            let way = line[(i + 1).min(line.len() - 1)] - line[i.saturating_sub(1)];
            let flat = way.x.hypot(way.z);
            if flat < 1e-3 {
                return line[i];
            }
            line[i] + Vector3::new(-way.z, 0.0, way.x) * (edge.width * 0.25 / flat)
        })
        .collect()
}

fn length_of(points: &[Vector3]) -> f32 {
    points
        .windows(2)
        .map(|pair| pair[0].distance_to(pair[1]))
        .sum()
}

// A place on a road: the edge, the segment of its line and the point on it.
pub(super) struct OnRoad<'a> {
    id: usize,
    pub(super) edge: &'a Edge,
    segment: usize,
    pub(super) at: Vector3,
}

impl OnRoad<'_> {
    // The line from here to the edge's end, or back to its start.
    fn leave(&self, forward: bool) -> Vec<Vector3> {
        let line = &self.edge.physical_geometry;
        let mut out = vec![self.at];
        if forward {
            out.extend_from_slice(&line[self.segment + 1..]);
        } else {
            out.extend(line[..=self.segment].iter().rev());
        }
        in_lane(self.edge, out)
    }

    // The line from the edge's start to here, or back from its end.
    fn reach(&self, forward: bool) -> Vec<Vector3> {
        let line = &self.edge.physical_geometry;
        let mut out = if forward {
            line[..=self.segment].to_vec()
        } else {
            line[self.segment + 1..].iter().rev().copied().collect()
        };
        out.push(self.at);
        in_lane(self.edge, out)
    }

    fn end(&self, forward: bool) -> u32 {
        if forward {
            self.edge.end_node
        } else {
            self.edge.start_node
        }
    }

    fn open(&self, forward: bool) -> bool {
        (if forward {
            self.edge.fwd_lanes
        } else {
            self.edge.bkw_lanes
        }) > 0
    }
}

pub(super) fn nearest_road(graph: &RegionGraph, to: Vector3, reach_m: f32) -> Option<OnRoad<'_>> {
    let reach = Vector3::new(reach_m, 0.0, reach_m);
    let mut best: Option<(f32, OnRoad)> = None;
    graph.visit_edges_near_aabb(to - reach, to + reach, |id| {
        let edge = graph.edge(id);
        if edge.deleted || edge.allowed_types & TransitFlags::CAR == 0 {
            return;
        }
        for (segment, pair) in edge.physical_geometry.windows(2).enumerate() {
            let (a, b) = (pair[0], pair[1]);
            let (way, off) = (b - a, to - a);
            let length_sq = way.x * way.x + way.z * way.z;
            let share = if length_sq > 0.0 {
                ((off.x * way.x + off.z * way.z) / length_sq).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let at = a + way * share;
            let far = (at.x - to.x).hypot(at.z - to.z);
            if far <= reach_m && best.as_ref().is_none_or(|(least, _)| far < *least) {
                best = Some((
                    far,
                    OnRoad {
                        id,
                        edge,
                        segment,
                        at,
                    },
                ));
            }
        }
    });
    best.map(|(_, road)| road)
}

// The points of the quickest drive; `find` gives the seconds and nodes between two nodes.
fn drive_route(
    graph: &RegionGraph,
    from: Vector3,
    to: Vector3,
    find: impl Fn(u32, u32) -> Option<(f32, Vec<u32>)>,
) -> Option<Vec<Vector3>> {
    let (start, stop) = (
        nearest_road(graph, from, ROAD_REACH_M)?,
        nearest_road(graph, to, ROAD_REACH_M)?,
    );
    let mut best: Option<(f32, Vec<Vector3>)> = None;
    let mut consider = |cost: f32, points: Vec<Vector3>| {
        if best.as_ref().is_none_or(|(least, _)| cost < *least) {
            best = Some((cost, points));
        }
    };
    if start.id == stop.id {
        let line = &start.edge.physical_geometry;
        let (low, high) = (
            start.segment.min(stop.segment),
            start.segment.max(stop.segment),
        );
        let mut between = line[low + 1..=high].to_vec();
        if stop.segment < start.segment {
            between.reverse();
        }
        between.insert(0, start.at);
        between.push(stop.at);
        consider(
            length_of(&between) / TOWN_SPEED_MPS,
            in_lane(start.edge, between),
        );
    }
    for leaving in [true, false].into_iter().filter(|&way| start.open(way)) {
        // It arrives through one end and so drives towards the other.
        for through in [true, false].into_iter().filter(|&end| stop.open(!end)) {
            let (a, b) = (start.end(leaving), stop.end(through));
            let Some((seconds, path)) = (if a == b {
                Some((0.0, vec![a]))
            } else {
                find(a, b)
            }) else {
                continue;
            };
            let mut points = start.leave(leaving);
            let mut arrive = stop.reach(!through);
            let ends_m = length_of(&points) + length_of(&arrive);
            for pair in path.windows(2) {
                let Some(edge) = graph.get_edge_between_nodes(pair[0], pair[1]) else {
                    continue;
                };
                let edge = graph.edge(edge);
                let mut line = edge.physical_geometry.clone();
                if edge.start_node != pair[0] {
                    line.reverse();
                }
                points.append(&mut in_lane(edge, line));
            }
            points.append(&mut arrive);
            consider(seconds + ends_m / TOWN_SPEED_MPS, points);
        }
    }
    let mut points = best?.1;
    points.dedup_by(|b, a| a.distance_to(*b) < 0.05);
    Some(points)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::network::types::NodeType;

    // A road east from the origin and one north from its end, 100 m each.
    fn corner() -> RegionGraph {
        let sample = crate::nodes::simulation_node::fixtures::test_snap_graph();
        let mut graph = RegionGraph::new();
        let at = [
            Vector3::ZERO,
            Vector3::new(100.0, 0.0, 0.0),
            Vector3::new(100.0, 0.0, -100.0),
        ];
        let nodes = at.map(|pos| graph.add_node(pos, NodeType::Junction));
        for i in 0..2 {
            let line = vec![at[i], at[i + 1]];
            graph.add_edge(Edge {
                start_node: nodes[i],
                end_node: nodes[i + 1],
                physical_length: 100.0,
                geometry: line.clone(),
                physical_geometry: line,
                ..sample.edge(0).clone()
            });
        }
        graph
    }

    #[test]
    fn a_drive_keeps_right_round_the_corner_to_the_door() {
        let graph = corner();
        let (from, to) = (
            Vector3::new(20.0, 0.0, 6.0),
            Vector3::new(108.0, 0.0, -60.0),
        );
        let drive = |from, to| drive_route(&graph, from, to, |_, _| None).unwrap();
        let there = drive(from, to);
        assert!(
            there[0].distance_to(Vector3::new(20.0, 0.0, 1.75)) < 0.01,
            "{there:?}"
        );
        let last = there[there.len() - 1];
        assert!(
            last.distance_to(Vector3::new(101.75, 0.0, -60.0)) < 0.01,
            "{there:?}"
        );
        assert!((length_of(&there) - 140.0).abs() < 5.0, "{there:?}");
        // The way back runs in the other lanes, and one along a single road goes straight.
        assert!((drive(to, from)[0].x - 98.25).abs() < 0.01);
        assert!((length_of(&drive(from, Vector3::new(70.0, 0.0, -6.0))) - 50.0).abs() < 0.01);
        assert!(drive_route(&graph, Vector3::new(0.0, 0.0, 900.0), to, |_, _| None).is_none());
    }

    // The hospital's roof deck turns and rises with the building; its door is the way's end.
    #[test]
    fn a_landing_deck_stands_where_the_building_does() {
        let manifest = AssetManifest::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../godot/bootstrap/mods/healthcare/assets/building.healthcare.sairaala_ela/asset.toml"
        )))
        .unwrap();
        manifest.validate().unwrap();
        // It runs as the city's hospital, with a bay for each of four ambulances (`CIV-04`).
        let building = manifest.building.as_ref().unwrap();
        assert_eq!(building.economy_profile.as_deref(), Some("hospital_city"));
        let bays = manifest.anchors.iter().filter(|a| a.anchor_type == AnchorType::LoadingBay);
        assert_eq!(bays.count(), 4);
        let mut hospital = crate::simulation::buildings::allocator::indexed_test_building(
            manifest.asset_id.clone(),
            ZoneType::None,
            0,
        );
        (
            hospital.center_x,
            hospital.center_y,
            hospital.support_height_m,
        ) = (500.0, 300.0, 12.0);
        let decks = |b: &Building| landing_decks(b, &manifest).collect::<Vec<_>>();
        let near = |a: Vector3, b: Vector3| a.distance_to(b) < 0.01;
        let ahead = decks(&hospital);
        assert_eq!(ahead.len(), 1);
        assert!(
            near(ahead[0].0, Vector3::new(475.0, 39.05, 289.0)),
            "{ahead:?}"
        );
        assert!(
            near(ahead[0].1, Vector3::new(493.0, 39.05, 289.0)),
            "{ahead:?}"
        );
        hospital.facing_dir = Vector2::new(0.0, -1.0);
        let back = decks(&hospital);
        assert!(
            near(back[0].0, Vector3::new(525.0, 39.05, 311.0)),
            "{back:?}"
        );
        assert!(
            near(back[0].1, Vector3::new(507.0, 39.05, 311.0)),
            "{back:?}"
        );
        // The ambulance comes in by the gate behind its bay and unloads at the emergency door.
        let yard = ambulance_yard(&hospital, &manifest).unwrap();
        let places = [
            (478.0, 270.0),
            (477.5, 311.0),
            (481.5, 304.6),
            (483.0, 304.6),
        ];
        for (at, (x, z)) in yard.into_iter().zip(places) {
            assert!(near(at, Vector3::new(x, 12.0, z)), "{yard:?}");
        }
    }
}
