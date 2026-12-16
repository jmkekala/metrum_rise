// SPDX-License-Identifier: GPL-3.0-or-later

//! Public anchor bays with fixed driveway–aisle–bay swept-footprint proofs.

use super::{
    Bay, DockRoute, DockWay,
    geometry::{precise, rectangle, structure_collision},
    validation::{
        AnchorBay, DockWayInput, DriveLines, KERB_CUT_IN_JUNCTION, ProofClass, car_row_path,
        dock_ways, driveway_points_inward, is_dock_class, is_freight_class,
        kerb_cut_clear_of_junctions, opens_onto_street, validate_bay, validate_car_route,
        validate_dock,
    },
};
use crate::assets::{Anchor, AnchorStreet, AnchorType};
use crate::assets::asset::validation::{ANCHOR_FRONTAGE_EDGE_EPS_M, ZONE_CELL_M};
use crate::simulation::buildings::allocator::{BuildingAllocator, Site, building_local_xz_basis};
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::roadbed::RoadbedSystem;
use crate::simulation::network::types::TransitFlags;
use godot::prelude::Vector2;

/// A building's lot as its anchors prove it (`PARK-19`): the car bays, the docks and the
/// reasons each rejected anchor gives.
#[derive(Default)]
pub(crate) struct LotProof {
    /// One place per valid parking anchor, by anchor index.
    pub bays: Vec<(u32, Bay)>,
    /// One reason per rejected parking anchor, or the lot's one reason.
    pub issues: Vec<String>,
    /// One dock per valid loading bay, by anchor index, all through the building's one gate:
    /// the gate its first dock proves through.
    pub docks: Vec<(u32, Bay)>,
    /// One reason per rejected loading bay. Empty for an asset without a freight Driveway,
    /// whose loading bays are not validated at all.
    pub dock_issues: Vec<String>,
    /// The authored drive of each dock that has one (`PARK-21`), by anchor index.
    pub dock_ways: Vec<(u32, DockWay)>,
    /// The docks a truck backs into (`PARK-23`), by anchor index, ascending.
    pub tail_in: Vec<u32>,
    /// The whole way of each place whose own route (`PARK-26`) is longer than its row's four
    /// `path` points, by anchor index: the long ways `replace_building` stores (`PARK-25`).
    pub car_ways: Vec<(u32, DockRoute)>,
    /// The bays and docks reached from a corner building's side street (`ZONE-15`), by anchor
    /// index, ascending: their Driveway lies on the side street's lot edge, or they open onto it.
    pub side_street: Vec<u32>,
}

/// The street a Driveway serves (`ZONE-15`): the lot edge it lies on, the front street for one
/// on no edge (an asset validation refuses). O(1).
pub(crate) fn driveway_street(manifest: &crate::assets::AssetManifest, driveway: &Anchor) -> AnchorStreet {
    manifest
        .lot_edge_street(driveway.position, ANCHOR_FRONTAGE_EDGE_EPS_M)
        .unwrap_or(AnchorStreet::Front)
}

/// Whether `driveway` of `site` obeys the junction rule, its kerb cut wholly between the
/// junction mouths: every Driveway of a generated plot's site, whose drive its recipe lays
/// (`PARCEL-47`, `ZONE-19`), every Driveway of a corner asset, whose lot is built to the
/// junction (`ZONE-15`), and every freight Driveway, whose dock a truck cannot reach from the
/// junction (`ZONE-23`). An authored asset's car Driveway keeps its lot as before (`ZONE-19`).
/// The one test placement (`placement_driveway_at_junction`) and the lot proof both read. O(1).
pub(crate) fn obeys_junction_rule(site: &Site<'_>, driveway: &Anchor) -> bool {
    site.is_generated()
        || site.asset.manifest.building.as_ref().is_some_and(|b| b.corner_side.is_some())
        || is_freight_driveway(driveway)
}

/// [`lot_proof`]'s car half, for the callers that read no dock. Same bound.
pub(crate) fn lot_bays(
    allocator: &BuildingAllocator,
    index: usize,
    graph: &RegionGraph,
    roads: &RoadbedSystem,
) -> (Vec<(u32, Bay)>, Vec<String>) {
    let proof = lot_proof(allocator, index, graph, roads);
    (proof.bays, proof.issues)
}

/// Whether `anchors` hold a freight Driveway and a loading bay a truck may stop at: the assets
/// whose lots `lot_proof` proves docks for. O(anchors).
pub(crate) fn has_freight_anchors(anchors: &[Anchor]) -> bool {
    anchors.iter().any(is_freight_driveway) && anchors.iter().any(is_dock_anchor)
}

/// How many loading bays of `anchors` a truck may stop at: the docks a building of the asset
/// could publish, as the inspector counts them. O(anchors).
pub(crate) fn dock_anchor_count(anchors: &[Anchor]) -> usize {
    anchors.iter().filter(|a| is_dock_anchor(a)).count()
}

// A Driveway that admits freight: a gate once it is wide enough (owner decision 11: freight
// never uses a `car` Driveway). O(1).
fn is_freight_driveway(anchor: &Anchor) -> bool {
    anchor.anchor_type == AnchorType::Driveway && is_freight_class(anchor.vehicle_class.as_deref())
}

// A loading bay a truck may stop at: its class is `freight` or absent. O(1).
fn is_dock_anchor(anchor: &Anchor) -> bool {
    anchor.anchor_type == AnchorType::LoadingBay && is_dock_class(anchor.vehicle_class.as_deref())
}

/// One place per valid parking anchor and one dock per valid loading bay, at asset/edit
/// boundaries only. For A bays and docks, D driveways, S support vertices and L local
/// structure vertices: O(A² D + A D (S + L + K overlay cost)), K only AABB-overlapping
/// support/structure contours per tested footprint. Bay, sweep and turn checks share this
/// filter; disjoint support never runs an overlay. Unsupported sweeps return diagnostics and
/// publish no bay. Loading bays are validated only when the asset has a freight Driveway, so
/// an asset without one costs what it did before docks. No work depends on the city's total
/// building count.
pub(crate) fn lot_proof(
    allocator: &BuildingAllocator,
    index: usize,
    graph: &RegionGraph,
    roads: &RoadbedSystem,
) -> LotProof {
    let building = &allocator.buildings[index];
    // The building's site (`PARCEL-13` round P13b): its anchors and streets; `site` below is
    // its derived client, placed in the world.
    let Some(parts) = allocator.site_of(index) else {
        return LotProof::default();
    };
    let Some(site) = allocator.building_sites.get(index) else {
        return LotProof::default();
    };
    let anchors = &parts.anchors[..];
    let has_parking = anchors.iter().any(|a| a.anchor_type == AnchorType::Parking);
    let has_freight = has_freight_anchors(anchors);
    if !has_parking && !has_freight {
        return LotProof::default();
    }
    // Cars reach every bay from the frontage edge; a walkway carries none. Placement refuses a
    // parking lot there; this covers any other building with bays on a walkway, a lot whose
    // street became one, and saves from before the refusal. Trucks are no different.
    if graph
        .get_edge(building.edge_idx)
        .is_some_and(|edge| edge.allowed_types & TransitFlags::CAR == 0)
    {
        let reason = "parking needs a road cars can drive on, not a walkway";
        let issue = vec![format!("{}: {reason}", building.asset_id)];
        return LotProof {
            issues: if has_parking { issue.clone() } else { Vec::new() },
            dock_issues: if has_freight { issue } else { Vec::new() },
            ..LotProof::default()
        };
    }
    let frontage = parts.asset.manifest.building_frontage_forward();
    let local_outward = Vector2::new(frontage[0], frontage[2]).normalized();
    let (bx, bz) = building_local_xz_basis(building.facing_dir, frontage);
    let center = Vector2::new(building.center_x, building.center_y);
    let position = |p: [f32; 3]| center + bx * p[0] + bz * p[2];
    let direction = |p: [f32; 3]| (bx * p[0] + bz * p[2]).normalized();
    // The anchor marks the bay's entry edge and the bay runs along `forward`, as asset
    // validation and the editor draw it; bay geometry below is centred.
    let centred = |(i, a): (usize, &Anchor)| {
        let forward = direction(a.forward);
        let length = a.length_m.unwrap_or(5.0);
        (
            i as u32,
            position(a.position) + forward * (length * 0.5),
            forward,
            a.width_m.unwrap_or(2.5),
            length,
        )
    };
    let bays: Vec<_> = anchors
        .iter()
        .enumerate()
        .filter(|(_, a)| a.anchor_type == AnchorType::Parking)
        .map(centred)
        .collect();
    let footprints: Vec<_> = bays
        .iter()
        .map(|(_, p, f, w, l)| rectangle(*p, *f, *w, *l))
        .collect();
    let mut support: Vec<_> = site
        .surfaces
        .iter()
        .map(|s| precise(&s.vertices_world))
        .collect();
    // Driveway access may cross its frontage's sidewalk/carriageway, never another building;
    // a corner building's side-street access crosses the side street's (`ZONE-15`), whose span
    // joins the support only for an asset that can reach it.
    let side_access = building
        .side_road
        .filter(|_| parts.street_edge(AnchorStreet::Side).is_some());
    let spans = std::iter::once(building.edge_idx).chain(side_access.map(|road| road.edge_idx()));
    for span in spans.filter_map(|edge| roads.span_piece(edge)) {
        let mesh = span.mesh();
        support.extend(mesh.triangles().iter().map(|tri| {
            tri.iter()
                .map(|&i| {
                    let p = mesh.positions()[i as usize];
                    [p.x, p.z]
                })
                .collect()
        }));
    }
    // A street's outward direction: the frontage's, or the side street's lot side.
    let street_outward = |street: AnchorStreet| match street {
        AnchorStreet::Front => Some(building.facing_dir),
        AnchorStreet::Side => parts
            .street_edge(street)
            .map(|([x, z], _)| direction([x, 0.0, z])),
    };
    // A Driveway's road, its length and the Driveway's station on it, and whether its kerb cut
    // lies clear of the junctions where the junction rule applies to it.
    let driveway_station = |driveway: &Anchor, start: Vector2| {
        let (edge_idx, side) = building.street_road(parts.driveway_street(driveway))?;
        let edge = graph
            .get_edge(edge_idx)
            .filter(|e| !e.deleted && e.allowed_types & TransitFlags::CAR != 0)?;
        let station =
            BuildingAllocator::project_point_to_polyline_s(&edge.physical_geometry, start);
        let clear = !obeys_junction_rule(&parts, driveway)
            || kerb_cut_clear_of_junctions(edge, station, driveway.width_m.unwrap_or(3.0));
        Some((edge_idx, side, edge.physical_length, station, clear))
    };
    let geometry = |list: &[(u32, Vector2, Vector2, f32, f32)]| -> Vec<_> {
        list.iter()
            .map(|&(_, pos, forward, width, length)| AnchorBay {
                pos,
                forward,
                width,
                length,
            })
            .collect()
    };
    // A Driveway's road connection and its approach one lead inside it, when it is at least
    // the class's gate width and points into the lot from a live frontage.
    let driveway_path = |driveway: &Anchor, class: ProofClass| {
        let row = class.proof();
        if driveway.width_m.unwrap_or(3.0) < row.min_gate {
            return None;
        }
        let start = position(driveway.position);
        let inward = direction(driveway.forward);
        let street = parts.driveway_street(driveway);
        if !driveway_points_inward(inward, street_outward(street)?) {
            return None;
        }
        let (edge_idx, side, length, station, clear) = driveway_station(driveway, start)?;
        if !clear {
            return None;
        }
        let connection = BuildingAllocator::claimed_road_side_connection_pos(
            graph,
            edge_idx,
            side,
            station / length,
        )?;
        // Placement already validates frontage support; repeat its exact connection proof.
        roads.height_at(connection.x, connection.y)?;
        let approach = start + inward * row.lead;
        Some(([connection, approach], street))
    };
    // The Driveways whose kerb cut reaches into a junction: one reason each, for the inspector
    // and the asset editor alike.
    let junction_issues: Vec<String> = anchors
        .iter()
        .filter(|a| a.anchor_type == AnchorType::Driveway)
        .filter(|a| driveway_station(a, position(a.position)).is_some_and(|(.., clear)| !clear))
        .map(|a| format!("{} driveway '{}': {KERB_CUT_IN_JUNCTION}", building.asset_id, a.name))
        .collect();
    let place = |anchor: u32, path: [Vector2; 4], pos: Vector2, forward: Vector2, width, length| {
        (
            anchor,
            Bay {
                identity: [0, u64::from(anchor)],
                position: [pos.x, site.support_height_m + 0.02, pos.y],
                path: path.map(|p| [p.x, p.y]),
                heading: (-forward.x).atan2(-forward.y),
                width,
                length,
            },
        )
    };
    let mut proof = LotProof::default();
    if has_parking {
        proof.issues.extend(junction_issues.iter().cloned());
    }
    if has_freight {
        proof.dock_issues.extend(junction_issues.iter().cloned());
    }
    let car_geometry = geometry(&bays);
    // The usable Driveways' road connections and approaches, with each one's inward heading for
    // its gate line (`PARK-24`) and the street it serves (`ZONE-15`).
    let ((paths, streets), inward): ((Vec<_>, Vec<_>), Vec<_>) = anchors
        .iter()
        .filter(|a| a.anchor_type == AnchorType::Driveway)
        .filter_map(|driveway| {
            Some((driveway_path(driveway, ProofClass::Car)?, direction(driveway.forward)))
        })
        .unzip();
    let lines = Some(DriveLines {
        inward: &inward,
        axes: [bx.normalized(), bz.normalized()],
    });
    let has_driveway = anchors.iter().any(|a| a.anchor_type == AnchorType::Driveway);
    for (slot, &(anchor, pos, forward, width, length)) in bays.iter().enumerate() {
        let fail = |reason: &str| {
            format!(
                "{} parking anchor {}: {}",
                building.asset_id, anchor, reason
            )
        };
        let local = &anchors[anchor as usize];
        // A place with its own route (`PARK-26`) is proven along it alone.
        if !local.route_in.is_empty() {
            let route_in: Vec<_> = local
                .route_in
                .iter()
                .map(|&[x, z]| position([x, 0.0, z]))
                .collect();
            let checked = validate_car_route(
                slot,
                &car_geometry,
                &footprints,
                &support,
                has_driveway,
                &paths,
                &inward,
                &route_in,
                |foot| structure_collision(allocator, ProofClass::Car, foot),
            );
            match checked {
                Ok((route, gate)) => {
                    if streets[gate] == AnchorStreet::Side {
                        proof.side_street.push(anchor);
                    }
                    let (path, way) = car_row_path(&route);
                    if let Some(way) = way {
                        let points: Vec<_> = way.iter().map(|p| [p.x, p.y]).collect();
                        let way = DockRoute::new(&points).expect("a proven way fits its row");
                        proof.car_ways.push((anchor, way));
                    }
                    proof.bays.push(place(anchor, path, pos, forward, width, length));
                }
                Err(rejection) => proof.issues.push(fail(&rejection.reason)),
            }
            continue;
        }
        // A bay whose entry edge is the lot's street edge is reached straight from the road.
        let local_forward = Vector2::new(local.forward[0], local.forward[2]).normalized();
        let local_entry = Vector2::new(local.position[0], local.position[2]);
        let half_extents = Vector2::new(
            f32::from(building.width_cells),
            f32::from(building.depth_cells),
        ) * (ZONE_CELL_M * 0.5);
        // On a corner building it may open onto the side street instead (`ZONE-15`).
        let opens = |street: AnchorStreet| {
            let outward = match street {
                AnchorStreet::Front => local_outward,
                AnchorStreet::Side => {
                    let ([x, z], _) = parts.street_edge(street)?;
                    Vector2::new(x, z)
                }
            };
            opens_onto_street(local_entry, local_forward, outward, half_extents).then_some(street)
        };
        // A generated plot's places stand back on its drive, never on the street line
        // (`docs/parcels.md` section 21.3, step 5): none opens onto the street.
        let entered = if parts.is_generated() {
            None
        } else {
            opens(AnchorStreet::Front).or_else(|| opens(AnchorStreet::Side))
        };
        let street = entered.and_then(|street| {
            let (edge_idx, side) = building.street_road(street)?;
            let entry = pos - forward * (length * 0.5);
            let edge = graph.get_edge(edge_idx).filter(|e| !e.deleted)?;
            let station =
                BuildingAllocator::project_point_to_polyline_s(&edge.physical_geometry, entry);
            let connection = BuildingAllocator::claimed_road_side_connection_pos(
                graph,
                edge_idx,
                side,
                station / edge.physical_length,
            )?;
            roads.height_at(connection.x, connection.y)?;
            Some(connection)
        });
        let checked = validate_bay(
            ProofClass::Car,
            slot,
            &car_geometry,
            &footprints,
            &[],
            &support,
            has_driveway,
            &paths,
            street,
            lines,
            |foot| structure_collision(allocator, ProofClass::Car, foot),
        );
        match checked {
            Ok((path, gate)) => {
                if gate.map_or(entered, |gate| Some(streets[gate])) == Some(AnchorStreet::Side) {
                    proof.side_street.push(anchor);
                }
                proof.bays.push(place(anchor, path, pos, forward, width, length));
            }
            Err(rejection) => proof.issues.push(fail(&rejection.reason)),
        }
    }
    if has_freight {
        let docks: Vec<_> = anchors
            .iter()
            .enumerate()
            .filter(|(_, a)| is_dock_anchor(a))
            .map(centred)
            .collect();
        let dock_geometry = geometry(&docks);
        let dock_footprints: Vec<_> = docks
            .iter()
            .map(|(_, p, f, w, l)| rectangle(*p, *f, *w, *l))
            .collect();
        let freight = ProofClass::Freight;
        // The usable gates with their names, for the exits that name them (`PARK-21`).
        let (names, (gates, gate_streets)): (Vec<_>, (Vec<_>, Vec<_>)) = anchors
            .iter()
            .filter(|a| is_freight_driveway(a))
            .filter_map(|gate| Some((gate.name.trim(), driveway_path(gate, freight)?)))
            .unzip();
        let has_gate = anchors.iter().any(|a| {
            is_freight_driveway(a) && a.width_m.unwrap_or(3.0) >= freight.proof().min_gate
        });
        let lot_point = |[x, z]: [f32; 2]| position([x, 0.0, z]);
        let ways: Vec<_> = docks
            .iter()
            .map(|&(anchor, ..)| {
                let anchor = &anchors[anchor as usize];
                DockWayInput {
                    route_in: anchor.route_in.iter().copied().map(lot_point).collect(),
                    route_out: anchor.route_out.iter().copied().map(lot_point).collect(),
                    exit: anchor.exit.as_deref().map(|exit| {
                        let exit = exit.trim();
                        names.iter().position(|&name| name == exit).ok_or_else(|| exit.to_owned())
                    }),
                }
            })
            .collect();
        // A dock never opens onto the street, and its routes also keep off the parking spots.
        let prove = |slot: usize, only: Option<usize>| {
            validate_dock(
                slot,
                &dock_geometry,
                &dock_footprints,
                &footprints,
                &support,
                has_gate,
                &gates,
                only,
                &ways[slot],
                |foot| structure_collision(allocator, freight, foot),
            )
        };
        let routes = dock_ways(docks.len(), prove);
        for (&(anchor, pos, forward, width, length), route) in docks.iter().zip(routes) {
            match route {
                Ok(dock) => {
                    if gate_streets[dock.arrive] == AnchorStreet::Side {
                        proof.side_street.push(anchor);
                    }
                    if !dock.route_in.is_empty() {
                        let points = |route: &[Vector2]| {
                            let points: Vec<_> = route.iter().map(|p| [p.x, p.y]).collect();
                            DockRoute::new(&points).expect("a proven way fits its row")
                        };
                        let way = DockWay {
                            route_in: points(&dock.route_in),
                            route_out: points(&dock.route_out),
                        };
                        proof.dock_ways.push((anchor, way));
                    }
                    proof.docks.push(place(anchor, dock.path, pos, forward, width, length));
                    if anchors[anchor as usize].backs_in() {
                        proof.tail_in.push(anchor);
                    }
                }
                Err(rejection) => proof.dock_issues.push(format!(
                    "{} loading bay {}: {}",
                    building.asset_id, anchor, rejection.reason
                )),
            }
        }
    }
    proof.side_street.sort_unstable();
    proof
}
