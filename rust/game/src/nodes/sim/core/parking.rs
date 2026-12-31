// SPDX-License-Identifier: GPL-3.0-or-later

//! Local physical parking publication at existing road and site edit boundaries.

use super::SimCore;
use crate::assets::AnchorType;
use crate::simulation::buildings::allocator::{Building, RimEnd};
use crate::simulation::core::handles::Handle;
use crate::simulation::economy::agents::{VEHICLE_AMBULANCE, VEHICLE_HEARSE};
use crate::simulation::network::types::EdgeClass;
use crate::simulation::parking::validation::is_combination_class;
use crate::simulation::parking::kerb::{KerbBlocker, kerb_bays, kerb_blockers};
use crate::simulation::parking::{
    Bay, DockWay, ParkedPublication, ParkingSystem, PlaceSource, holds_parking, paint,
};
use crate::simulation::parking::lots::{
    LotProof, dock_anchor_count, has_freight_anchors, lot_bays, lot_proof,
};
use rayon::prelude::*;
use std::borrow::Cow;

// Test builds: whether this thread is inside a road edit's take, whose removals publish their
// sites before the edit's refresh of the doors its graph change reaches (`PARCEL-10` round R1b),
// or inside a whole road commit, whose site publication runs before its entrance rebuild and
// whose doors the frame's publication heals (`PARK-46`, `PARCEL-12` round D-LOC-2).
#[cfg(all(test, debug_assertions))]
thread_local! {
    static PARKING_AUDIT_PAUSED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Test builds: pauses (or resumes) the parking catchment audit on this thread and returns
/// whether it was paused, for a road edit's take between its graph change and its own refresh,
/// and for a road commit from its start to its end; the tests audit every door once the edit
/// (for a commit, the frame's publication after it) has finished. O(1).
#[cfg(all(test, debug_assertions))]
pub(crate) fn pause_parking_audit(paused: bool) -> bool {
    PARKING_AUDIT_PAUSED.with(|cell| cell.replace(paused))
}
use std::collections::{BTreeMap, BTreeSet, HashMap};

impl SimCore {
    /// O(affected edges' geometry + local candidates × lot validation), never a city-wide supply rebuild.
    pub(crate) fn reconcile_parking_frontages(&mut self, edges: &BTreeSet<usize>) {
        if edges.is_empty() {
            return;
        }
        let mut edges = edges.clone();
        edges.extend(self.parking.take_deferred_frontages());
        let points = self.reconcile_parking_supply(&edges);
        self.rebuild_parking_candidates_near(&points);
    }

    /// [`Self::reconcile_parking_frontages`] left to the next frame, for a commit: its routing
    /// hold (`docs/roads.md` D7) means no simulation phase runs before that frame. So no phase
    /// reads supply or a list in between, and the doors see the entrances that frame adopts.
    /// A save, and any publication before that frame, reconciles them first. O(edges).
    pub(crate) fn defer_parking_frontages(&mut self, edges: &BTreeSet<usize>) {
        self.parking.defer_frontages(edges);
    }

    /// Publishes the edges a commit deferred. O(1) without one.
    pub(crate) fn publish_deferred_parking_frontages(&mut self) {
        let edges = self.parking.take_deferred_frontages();
        self.reconcile_parking_frontages(&edges);
    }

    // The supply of `edges` and the buildings along them; the points doors must follow.
    fn reconcile_parking_supply(&mut self, edges: &BTreeSet<usize>) -> Vec<[f32; 2]> {
        if self.allocator.building_sites.len() != self.allocator.buildings.len() {
            self.allocator
                .rebuild_building_site_clients(self.config.zone_cell_m);
        }
        // The site-cell index is maintained by site lifecycle helpers. Parking never rebuilds
        // the economy's zone/vacancy index, whose order affects admission.
        let mut buildings = Vec::new();
        for &edge in edges {
            if let Some(record) = self.region_graph.get_edge(edge) {
                // The lots round a turning circle at one of its ends (`ROAD-149`) lie along the
                // disc, farther out than any beside the road.
                for rim in RimEnd::ends(&self.region_graph, record) {
                    let reach = godot::prelude::Vector2::splat(rim.reach_m() + 8.0);
                    let (min, max) = (rim.centre - reach, rim.centre + reach);
                    (self.allocator.site_cells)
                        .visit([min.x, min.y, max.x, max.y], |i| buildings.push(i));
                }
                for pair in record.physical_geometry.windows(2) {
                    self.allocator.site_cells.visit(
                        [
                            pair[0].x.min(pair[1].x) - 8.0,
                            pair[0].z.min(pair[1].z) - 8.0,
                            pair[0].x.max(pair[1].x) + 8.0,
                            pair[0].z.max(pair[1].z) + 8.0,
                        ],
                        |i| buildings.push(i),
                    );
                }
            }
        }
        buildings.sort_unstable();
        buildings.dedup();
        let lots: Vec<_> = crate::thread_pools::install(|| {
            buildings
                .into_par_iter()
                .filter_map(|index| {
                    let handle = self.allocator.building_handles.handle(index);
                    if handle.is_none() {
                        return None;
                    }
                    let (lot, blockers) = self.site_lot(index);
                    Some((handle, lot, blockers))
                })
                .collect()
        });
        // Geometry is independent; live occupancy reconciliation commits in source order.
        let mut points = Vec::new();
        let mut kerb_edges = edges.clone();
        for (handle, lot, blockers) in lots {
            let LotProof { bays, issues, docks, dock_issues, dock_ways, tail_in, car_ways } = lot;
            self.parking
                .set_kerb_blockers(handle.to_bits(), blockers, &mut kerb_edges);
            points.extend(self.parking.source_points(handle.to_bits()));
            points.extend(bays.iter().map(|(_, b)| [b.position[0], b.position[2]]));
            if let Some(b) = self.allocator.building_handles.resolve(handle) {
                if let Some(e) = self.allocator.entrances.get(b).filter(|_| self.holds_parking(b)) {
                    points.push([e.door_pos.x, e.door_pos.y]);
                }
            } else {
                self.parking.remove_destination_candidates(handle.to_bits());
            }
            self.parking
                .replace_building(handle.to_bits(), &bays, &car_ways);
            if issues.is_empty() {
                self.parking.diagnostics.remove(&handle.to_bits());
            } else {
                self.parking.diagnostics.insert(handle.to_bits(), issues);
            }
            self.publish_docks(
                handle.to_bits(),
                &docks,
                &dock_ways,
                &tail_in,
                dock_issues,
            );
        }
        points.extend(
            edges
                .iter()
                .filter_map(|&edge| self.region_graph.get_edge(edge))
                .flat_map(|edge| {
                    edge.physical_geometry.windows(2).flat_map(|w| {
                        let steps = (w[0].distance_to(w[1]) / 200.0).ceil().max(1.0) as usize;
                        (0..=steps).map(move |i| {
                            let p = w[0].lerp(w[1], i as f32 / steps as f32);
                            [p.x, p.z]
                        })
                    })
                }),
        );
        self.reconcile_kerb_parking(&kerb_edges, &mut points);
        points
    }

    // Both parking lanes of each edge, against the blockers already published for it. Geometry
    // runs in parallel; custody reconciles in edge order. O(edges' sections + bays × blockers).
    fn reconcile_kerb_parking(&mut self, edges: &BTreeSet<usize>, points: &mut Vec<[f32; 2]>) {
        let jobs: Vec<_> = edges
            .iter()
            .map(|&edge| (edge, self.parking.edge_kerb_blockers(edge)))
            .collect();
        let bays: Vec<_> = crate::thread_pools::install(|| {
            jobs.into_par_iter()
                .map(|(edge, blockers)| {
                    let bays = kerb_bays(
                        edge,
                        &self.region_graph,
                        &self.transit_network.roadbed,
                        &blockers,
                    );
                    (edge, bays)
                })
                .collect()
        });
        for (edge, bays) in bays {
            points.extend(self.parking.kerb_points(edge));
            points.extend(
                bays.iter()
                    .flatten()
                    .map(|b| [b.position[0], b.position[2]]),
            );
            self.parking.replace_kerb(edge, &bays);
        }
    }

    // Building `index`'s lot: the bays it offers as supply and its docks, their validation
    // issues, and the kerb blockers of its whole layout. A site under construction offers no
    // bay and no dock, and its door holds no list until completion publishes them (`PERF-25`,
    // the user's decision of 2026-11-16); its driveways and bay entries keep the kerb clear from
    // the start, so completion moves no kerbside bay. O(`lot_proof`).
    fn site_lot(&self, index: usize) -> (LotProof, Vec<KerbBlocker>) {
        let mut lot = lot_proof(
            &self.allocator,
            index,
            &self.region_graph,
            &self.transit_network.roadbed,
        );
        let blockers = kerb_blockers(&self.allocator, index, &self.region_graph, &lot.bays);
        if !self.holds_parking(index) {
            lot.bays.clear();
            lot.car_ways.clear();
            lot.docks.clear();
            lot.dock_ways.clear();
            lot.tail_in.clear();
        }
        (lot, blockers)
    }

    // Publishes one building's docks and their rejections, then their access and its freight
    // gate (`PARK-19`). Docks are no supply: nothing here touches a chunk, a list or a count.
    // O(the building's dock rows + one entrance derivation).
    fn publish_docks(
        &mut self,
        handle: u64,
        docks: &[(u32, Bay)],
        ways: &[(u32, DockWay)],
        tail_in: &[u32],
        issues: Vec<String>,
    ) {
        // A carrier that has left a dock does not clear its holder (`PARK-20`): clear those
        // first, so a dock that stops proving is removed rather than kept for nobody.
        let agents = &self.agents;
        self.parking
            .clear_left_dock_holders(handle, |holder, dock| agents.holds_freight_dock(holder, dock));
        self.parking.replace_docks(handle, docks, ways, tail_in);
        if issues.is_empty() {
            self.parking.dock_diagnostics.remove(&handle);
        } else {
            self.parking.dock_diagnostics.insert(handle, issues);
        }
        self.parking.refresh_dock_access(
            handle,
            &self.allocator,
            &self.transit_network,
            &self.region_graph,
        );
        let base = Handle::from_bits(handle);
        if let Some(building) = self.allocator.building_handles.resolve(base) {
            // A cemetery's hearses have their bays among them (`ECON-74`), a hospital's ambulances
            // theirs (`CIV-04`).
            (self.households.graveyards).docks_published(building, &mut self.agents, &self.parking);
            (self.households.hospitals)
                .docks_published(building, base, &mut self.agents, &self.parking);
            self.service_docks_published(handle);
        }
        self.derive_dock_classes(handle);
        let before = self.allocator.freight_gates.get(&handle).map(|g| g.arrive.curb_pos);
        self.rebuild_freight_gate(handle);
        let after = self.allocator.freight_gates.get(&handle).map(|g| g.arrive.curb_pos);
        if before.is_some() && before != after {
            self.replan_carriers_bound_for_gate(handle);
        }
        // An exit gate that moves or goes needs no pass (`PARK-21`): a truck leaving one of the
        // building's docks drives its own row's way out, which a held row keeps
        // (`replace_docks`), from a plan made at that way's end; one turned back later in a row
        // whose exit is no longer the building's plans from the dock (`FreightGate::elsewhere`).
    }

    // Building `handle`'s freight gate moved or went (`PARK-20`): every carrier on the road with
    // a plan to its old lane point, or backing out of a dock bound for it, loses its plan and
    // plans again, to the new gate or the door (`replan_entrance`; a pull-out from its dock,
    // `yard.rs`). One standing at the old gate or already in the yard goes on: the gate commit
    // reads the current gate, and a dock's route is its own. One pass over the shipments, only
    // when a dock building's gate changes. O(shipments).
    fn replan_carriers_bound_for_gate(&mut self, handle: u64) {
        use crate::simulation::economy::agents::{TRANSIT_INTERSECTION, TRANSIT_NETWORK};
        use crate::simulation::parking::ParkingTripPhase;
        for shipment in &self.logistics.shipments {
            let Some(i) = self.agents.resolve_agent(shipment.carrier) else {
                continue;
            };
            let trip = self.agents.agents.parking_trip[i];
            let transit = self.agents.agents.transit[i];
            let bound = trip.freight_gate
                && trip.target == handle
                && match trip.phase {
                    ParkingTripPhase::None => {
                        transit == TRANSIT_NETWORK || transit == TRANSIT_INTERSECTION
                    }
                    ParkingTripPhase::PullOut => true,
                    _ => false,
                };
            if bound {
                self.agents
                    .clear_route_plan_after_road_edit(i, &self.transit_network.lane_system);
            }
        }
    }

    // The class of each of building `handle`'s dock rows from its loading bay's anchor (`PARK-49`):
    // no save holds it. O(its dock rows).
    fn derive_dock_classes(&mut self, handle: u64) {
        let building = self.allocator.building_handles.resolve(Handle::from_bits(handle));
        let site = building.and_then(|b| self.allocator.site_of(b));
        self.parking.set_dock_classes(handle, |anchor| {
            (site.as_ref().and_then(|site| site.anchors.get(anchor as usize)))
                .is_some_and(|bay| is_combination_class(bay.vehicle_class.as_deref()))
        });
    }

    // Building `handle`'s freight gate from its dock rows: the gate its first dock's route
    // starts at, entered at that road connection, and left at its way out's end (`PARK-21`), or
    // at the same connection for docks a truck backs out of; its door the building's. No record
    // without an active dock. O(its dock rows + two entrance derivations).
    pub(crate) fn rebuild_freight_gate(&mut self, handle: u64) {
        let building = self
            .allocator
            .building_handles
            .resolve(Handle::from_bits(handle));
        let first = self.parking.building_docks(handle).next();
        let kerbs = first.and_then(|dock| {
            Some((self.parking.dock_kerb(dock)?, self.parking.dock_departure_kerb(dock)?))
        });
        let gate = building.zip(kerbs).and_then(|(b, (arrive, leave))| {
            let door = self.allocator.entrances.get(b)?.door_pos;
            let building = &self.allocator.buildings[b];
            let road = (building.edge_idx, building.side);
            let access = |[x, z]: [f32; 2], (edge, side): (usize, i8)| {
                crate::simulation::buildings::allocator::BuildingAllocator::parking_access_at(
                    door,
                    godot::prelude::Vector2::new(x, z),
                    edge,
                    side,
                    &self.region_graph,
                    &self.transit_network.lane_system,
                )
            };
            // Every dock of a building leaves by one gate (the proof's rule); a retired row a
            // truck still holds may not.
            let elsewhere = self
                .parking
                .building_dock_rows(handle)
                .filter(|&dock| self.parking.dock_departure_kerb(dock) != Some(leave))
                .map(|dock| dock.to_bits())
                .collect();
            Some(crate::simulation::buildings::allocator::FreightGate {
                arrive: access(arrive, road),
                leave: access(leave, road),
                combination: (self.parking.building_docks(handle))
                    .any(|dock| self.parking.dock_takes_combination(dock)),
                elsewhere,
            })
        });
        match gate {
            Some(gate) => self.allocator.freight_gates.insert(handle, gate),
            None => self.allocator.freight_gates.remove(&handle),
        };
    }

    /// The kerb blockers a load leaves out (`PARK-15`): they are derived and unsaved, and every
    /// kerb re-lay reads an edge's blockers whole, so without them the next site edit beside a
    /// parking lane laid its kerb from the edited building's blockers alone. Rebuilds those of
    /// every building on a road with a parking lane, from the same `site_lot` the edits use, so
    /// each such road holds the unbroken game's blockers. A road without one lays no kerb: the
    /// edit that adds its lane revalidates the buildings along it first (8 m of its geometry,
    /// as in the unbroken game). Lays no bay: the saved kerbs stand on these blockers already.
    /// O(buildings + those buildings × lot validation), parallel, load only.
    pub(crate) fn rebuild_loaded_kerb_blockers(&mut self) {
        let kerbed = |index: usize| {
            let edge = self.allocator.buildings[index].edge_idx;
            self.region_graph
                .get_edge(edge)
                .is_some_and(|e| !e.deleted && (e.parking.left || e.parking.right))
        };
        let blockers: Vec<_> = crate::thread_pools::install(|| {
            (0..self.allocator.buildings.len())
                .into_par_iter()
                .filter(|&i| kerbed(i))
                .map(|i| (self.allocator.building_handles.handle(i), self.site_lot(i).1))
                .collect()
        });
        let mut laid = BTreeSet::new();
        for (handle, blockers) in blockers {
            self.parking
                .set_kerb_blockers(handle.to_bits(), blockers, &mut laid);
        }
    }

    /// Clears every dock holder whose truck has left (`PARK-20`), as a publication of every dock
    /// building's lot would: a left holder counts as none, and a lot keeps it until its next
    /// publication. The settled save runs it, so a load's first publication, which reconciles
    /// every lot, finds none to clear and the loaded game holds what the running one does
    /// (`SAVE-17`). O(dock buildings log them + their dock rows), save boundary only.
    pub(crate) fn clear_every_left_dock_holder(&mut self) {
        let agents = &self.agents;
        for building in self.parking.dock_buildings() {
            self.parking
                .clear_left_dock_holders(building, |holder, dock| {
                    agents.holds_freight_dock(holder, dock)
                });
        }
    }

    /// The docks' derived state after a load (`PARK-19`): the save holds its dock rows, whose
    /// access, classes (`PARK-49`) and freight gates are rebuilt here, O(docks + their buildings' entrance
    /// derivations).
    pub(crate) fn restore_loaded_docks(&mut self) {
        for handle in self.parking.dock_buildings() {
            self.parking.refresh_dock_access(
                handle,
                &self.allocator,
                &self.transit_network,
                &self.region_graph,
            );
            self.derive_dock_classes(handle);
            self.rebuild_freight_gate(handle);
        }
    }

    fn holds_parking(&self, index: usize) -> bool {
        holds_parking(&self.allocator.buildings[index])
    }

    /// The reasons building `index`'s lot layout was rejected, as the building inspector shows
    /// them (`parking_rejected`); empty for a valid lot or a building without one. The live map
    /// holds those of every lot an edit validated; a load leaves it empty (`PARK-17`), so a lot
    /// it lacks is validated here when its supply shows a rejection. O(its anchors), plus one lot
    /// validation for such a lot.
    pub(crate) fn parking_rejections(&self, index: usize) -> Cow<'_, [String]> {
        let handle = self.allocator.building_handles.handle(index).to_bits();
        match self.parking.diagnostics.get(&handle) {
            Some(issues) => Cow::Borrowed(issues),
            None => Cow::Owned(self.unrecorded_rejections(index, handle)),
        }
    }

    /// Building `index`'s docks as the building inspector shows them beside its parking
    /// (`PARK-19`): the docks it publishes, the loading bays a truck may stop at, and each
    /// rejected loading bay's reason. `None` for an asset without a freight Driveway, whose
    /// loading bays are never proven. As [`Self::parking_rejections`], a lot the live map lacks
    /// (a load keeps no reason) is validated here when it publishes fewer docks than it has
    /// such bays. O(its anchors and docks), plus one lot validation for such a lot.
    pub(crate) fn dock_lines(&self, index: usize) -> Option<(usize, usize, Cow<'_, [String]>)> {
        let parts = self.allocator.site_of(index)?;
        let anchors = &parts.anchors[..];
        if !has_freight_anchors(anchors) {
            return None;
        }
        let handle = self.allocator.building_handles.handle(index).to_bits();
        let bays = dock_anchor_count(anchors);
        let usable = self.parking.building_docks(handle).count();
        let reasons = match self.parking.dock_diagnostics.get(&handle) {
            Some(issues) => Cow::Borrowed(issues.as_slice()),
            None if usable < bays => Cow::Owned(
                lot_proof(
                    &self.allocator,
                    index,
                    &self.region_graph,
                    &self.transit_network.roadbed,
                )
                .dock_issues,
            ),
            None => Cow::Borrowed(&[][..]),
        };
        Some((usable, bays, reasons))
    }

    /// How each of building `index`'s published docks is driven, one inspector line per dock
    /// in anchor order (`PARK-21`): a drive-through names its exit, a dock backed out of says so,
    /// and so does one backed into (`PARK-23`). A dock a truck and trailer may use says so
    /// (`PARK-49`); while one drives in the city, a building none of whose docks takes it says
    /// where it stops.
    /// Empty for a building without docks. O(its docks).
    pub(crate) fn dock_drive_lines(&self, index: usize) -> Vec<String> {
        let Some(parts) = self.allocator.site_of(index) else {
            return Vec::new();
        };
        let handle = self.allocator.building_handles.handle(index).to_bits();
        let mut takes_combination = false;
        let mut lines: Vec<_> = self
            .parking
            .building_docks(handle)
            .filter_map(|dock| {
                let bay = parts.anchors.get(self.parking.dock_anchor(dock)? as usize)?;
                let name = if bay.name.is_empty() { "loading bay" } else { bay.name.as_str() };
                let drive = match bay.exit.as_deref().filter(|_| self.parking.dock_leaves_forward(dock)) {
                    Some(exit) => format!("{name}: drive-through, leaves forward by '{exit}'"),
                    None if self.parking.dock_backs_to(dock) > 0 => {
                        let exit = bay.exit.as_deref().unwrap_or_default();
                        format!("{name}: backs out, then leaves forward by '{exit}'")
                    }
                    None if self.parking.dock_backs_in(dock) => {
                        format!("{name}: backs in, leaves forward through its gate")
                    }
                    None => format!("{name}: backs out through its gate"),
                };
                let combination = self.parking.dock_takes_combination(dock);
                takes_combination |= combination;
                Some(if combination { format!("{drive}; takes a truck and trailer") } else { drive })
            })
            .collect();
        if self.agents.combinations > 0 && !lines.is_empty() && !takes_combination {
            lines.push("no loading bay takes a truck and trailer: it stops at the kerb".to_owned());
        }
        lines
    }

    /// Every rejected lot's reasons as the parking panel lists them, `building <index>: <reason>`
    /// in building-handle order, the lots the live map lacks validated as in
    /// [`Self::parking_rejections`]. O(buildings' parking anchors), plus one lot validation per
    /// such lot, parallel: a typed debug command, never a frame's work.
    pub(crate) fn parking_rejection_lines(&self) -> Vec<String> {
        let unrecorded: Vec<_> = crate::thread_pools::install(|| {
            (0..self.allocator.buildings.len())
                .into_par_iter()
                .filter_map(|index| {
                    let handle = self.allocator.building_handles.handle(index).to_bits();
                    if self.parking.diagnostics.contains_key(&handle) {
                        return None;
                    }
                    let issues = self.unrecorded_rejections(index, handle);
                    (!issues.is_empty()).then_some((handle, issues))
                })
                .collect()
        });
        let mut lots: BTreeMap<u64, &[String]> = self
            .parking
            .diagnostics
            .iter()
            .map(|(&handle, issues)| (handle, issues.as_slice()))
            .collect();
        lots.extend(unrecorded.iter().map(|(handle, issues)| (*handle, issues.as_slice())));
        lots.into_iter()
            .flat_map(|(building, issues)| {
                let id = self
                    .allocator
                    .building_handles
                    .resolve(Handle::from_bits(building))
                    .map_or(-1, |index| index as i64);
                issues.iter().map(move |issue| format!("building {id}: {issue}"))
            })
            .collect()
    }

    // The rejection reasons of a lot the live map lacks: a load keeps none (rebuilding them all
    // would cost about a tenth of the load, as most stock lots reject an anchor, `PARK-07`), so
    // they come from the saved supply. Each parking anchor of a validated lot publishes one bay
    // or adds one issue (the walkway check: one issue, no bay), and only that validation
    // activates a building's place, so an operational building with an active place for every
    // parking anchor had no issue, and one with fewer is validated again for its reasons. A site
    // under construction publishes no bay whatever its lot (`holds_parking`), so a site with
    // parking anchors is validated. O(the asset's anchors), plus one lot validation.
    fn unrecorded_rejections(&self, index: usize, handle: u64) -> Vec<String> {
        let anchors = self.allocator.site_of(index).map_or(0, |parts| {
            let anchors = parts.anchors.iter();
            anchors.filter(|a| a.anchor_type == AnchorType::Parking).count()
        });
        let published =
            self.holds_parking(index) && self.parking.building_place_count(handle) >= anchors;
        if anchors == 0 || published {
            return Vec::new();
        }
        lot_bays(
            &self.allocator,
            index,
            &self.region_graph,
            &self.transit_network.roadbed,
        )
        .1
    }

    /// O(changed buildings × lot validation), consuming the allocator's
    /// stable-handle site journal. Removed handles remove their old source lists even after swaps.
    pub(crate) fn publish_parking_sites(&mut self) {
        let mut changes = std::mem::take(&mut self.allocator.parking_site_changes);
        if changes.is_empty() {
            self.allocator.parking_site_changes = changes;
            return;
        }
        self.publish_deferred_parking_frontages();
        changes.sort_unstable();
        changes.dedup();
        let lots: Vec<_> = crate::thread_pools::install(|| {
            changes
                .par_iter()
                .map(|&handle| {
                    let Some(i) = self.allocator.building_handles.resolve(handle) else {
                        return (handle, LotProof::default(), Vec::new());
                    };
                    let (lot, blockers) = self.site_lot(i);
                    (handle, lot, blockers)
                })
                .collect()
        });
        let mut points = Vec::new();
        let mut hosts = Vec::with_capacity(lots.len());
        let mut kerb_edges = BTreeSet::new();
        for (handle, lot, blockers) in lots {
            let LotProof { bays, issues, docks, dock_issues, dock_ways, tail_in, car_ways } = lot;
            hosts.push(handle.to_bits());
            self.parking
                .set_kerb_blockers(handle.to_bits(), blockers, &mut kerb_edges);
            points.extend(self.parking.source_points(handle.to_bits()));
            points.extend(bays.iter().map(|(_, b)| [b.position[0], b.position[2]]));
            if let Some(b) = self.allocator.building_handles.resolve(handle) {
                if let Some(e) = self.allocator.entrances.get(b).filter(|_| self.holds_parking(b)) {
                    points.push([e.door_pos.x, e.door_pos.y]);
                }
            } else {
                self.parking.remove_destination_candidates(handle.to_bits());
            }
            self.parking
                .replace_building(handle.to_bits(), &bays, &car_ways);
            if issues.is_empty() {
                self.parking.diagnostics.remove(&handle.to_bits());
            } else {
                self.parking.diagnostics.insert(handle.to_bits(), issues);
            }
            self.publish_docks(
                handle.to_bits(),
                &docks,
                &dock_ways,
                &tail_in,
                dock_issues,
            );
        }
        self.reconcile_kerb_parking(&kerb_edges, &mut points);
        self.publish_site_catchments(&hosts, &points);
        changes.clear();
        self.allocator.parking_site_changes = changes;
    }

    // A site edit's doors: the changed buildings' own, and those the changed bays can reach,
    // which `points` covers. Stale routing takes the full rebuild, which owns the wait for it.
    // O(`publish_place_changes`).
    fn publish_site_catchments(&mut self, hosts: &[u64], points: &[[f32; 2]]) {
        if !self.transit_network.cch_current() {
            self.rebuild_parking_candidates_near(points);
            return;
        }
        self.parking
            .refresh_retired_access(&self.transit_network, &self.region_graph);
        let near = self.doors_near(points);
        let mut own: Vec<_> = hosts
            .iter()
            .filter_map(|&host| self.allocator.building_handles.resolve(Handle::from_bits(host)))
            .filter(|&b| self.holds_parking(b))
            .collect();
        own.sort_unstable();
        self.households
            .destination_topology
            .refresh(&self.transit_network, &self.region_graph);
        let doors = self.parking.publish_place_changes(
            &own,
            hosts,
            &near,
            &self.allocator,
            &self.transit_network,
            &self.region_graph,
            self.households.destination_topology.car(),
        );
        for door in doors {
            self.parking.rehouse_near(door);
        }
        #[cfg(all(test, debug_assertions))]
        self.audit_parking_catchments(&near);
    }

    // Test builds: the doors an edit reached, sampled, and a sample of every other door, against
    // a rebuild from scratch. Beyond the neighbourhood is where rebuilding too little shows. Not
    // while a road edit's take removes buildings on built parcels between its graph change and
    // its own refresh, nor inside a road commit (`pause_parking_audit`): the doors its roads
    // reach are stale until then.
    #[cfg(all(test, debug_assertions))]
    fn audit_parking_catchments(&mut self, near: &[usize]) {
        if PARKING_AUDIT_PAUSED.with(std::cell::Cell::get) {
            return;
        }
        const SAMPLE: usize = 12;
        let every = |doors: usize| doors.div_ceil(SAMPLE).max(1);
        let mut doors: Vec<_> = near.iter().copied().step_by(every(near.len())).collect();
        doors.extend((0..self.allocator.buildings.len()).step_by(every(self.allocator.buildings.len())));
        doors.sort_unstable();
        doors.dedup();
        self.audit_parking_doors(&doors);
    }

    /// Test builds: every door's list against a rebuild from scratch. O(doors × their search).
    #[cfg(test)]
    pub(crate) fn audit_every_parking_catchment(&mut self) {
        let doors: Vec<_> = (0..self.allocator.buildings.len()).collect();
        self.audit_parking_doors(&doors);
    }

    #[cfg(test)]
    fn audit_parking_doors(&mut self, doors: &[usize]) {
        let components = self.transit_network.cch_current().then(|| {
            self.households
                .destination_topology
                .refresh(&self.transit_network, &self.region_graph);
            self.households.destination_topology.car()
        });
        crate::thread_pools::install(|| {
            self.parking.audit_candidates(
                doors,
                &self.allocator,
                &self.transit_network,
                &self.region_graph,
                components,
            );
        });
    }
}

// Draws a parked vehicle of `vehicle_type` in each dock of `base` whose bay, by its anchor, has its
// vehicle `at_home`, and none in the others. O(bays x vehicles out).
fn show_at_home(
    parking: &mut ParkingSystem,
    base: Handle<Building>,
    vehicle_type: u8,
    at_home: impl Fn(u32) -> bool,
) {
    let docks: Vec<_> = parking.building_docks(base.to_bits()).collect();
    for dock in docks {
        let stands = parking.dock_anchor(dock).is_some_and(&at_home);
        parking.set_dock_parked(dock, stands.then_some(vehicle_type));
    }
}

impl SimCore {
    /// The sim thread's end of a step: answers the renderer, rebuilds dirty parked chunks and
    /// returns the publication for the snapshot being built, whose moving cars come from the
    /// same custody state, in `parked`, the half of the snapshot being rebuilt. O(1) when nothing
    /// is dirty. Allocation-free once each dirty chunk has been rebuilt twice, unless a chunk has
    /// more cars than ever before.
    pub(crate) fn publish_parked_chunks(&mut self, parked: &mut ParkedPublication) {
        self.parking.release_snapshot(parked);
        self.parking.take_renderer_answers();
        self.build_parked_chunks();
        *parked = self.parking.publication();
    }

    /// Shows the graves (`PARCEL-98`) and the hearses at home (`ECON-74`) of each cemetery marked
    /// since the last snapshot: its first [`shown_rows`](crate::assets::asset::shown_rows) grave
    /// rows, and a parked hearse in each of its docks whose hearse is not out. The one place that
    /// decides either; a count or a dock that stays as it was marks no row. O(1) with none marked,
    /// else O(log yards) and O(bays × hearses out) a cemetery marked. The log landings' piles go
    /// with them ([`Self::show_changed_piles`]), and the machines in their forest areas
    /// ([`Self::show_forest_machines`]), the garbage trucks and sweepers at home
    /// ([`Self::show_services_at_home`]) and, as the hearses, the ambulances of each hospital marked
    /// (`CIV-04`).
    pub(crate) fn show_changed_yards(&mut self) {
        self.show_changed_piles();
        self.show_forest_machines();
        self.show_services_at_home();
        while let Some(cemetery) = self.households.graveyards.take_changed() {
            let building = self.allocator.building_handles.resolve(cemetery);
            let Some(yard) = building.and_then(|index| self.households.graveyards.yard(index)) else {
                continue;
            };
            if let Some(key) = self.allocator.yard_key(yard.building) {
                let shown = crate::assets::asset::shown_rows(
                    yard.used(),
                    yard.open_fetches() as u32,
                    self.lot_fences.graves.get(&key.0).map_or(0, |plot| plot.plan.rows.len()),
                );
                self.lot_fences.set_graves_shown(key, shown);
            }
            show_at_home(&mut self.parking, cemetery, VEHICLE_HEARSE, |bay| yard.hearse_at_home(bay));
        }
        while let Some(hospital) = self.households.hospitals.take_changed() {
            let building = self.allocator.building_handles.resolve(hospital);
            if let Some(row) = building.and_then(|index| self.households.hospitals.row(index)) {
                show_at_home(&mut self.parking, hospital, VEHICLE_AMBULANCE, |bay| row.ambulance_at_home(bay));
            }
        }
    }

    // Shows the stacks of each log landing noted since the last snapshot (`ECON-82`,
    // `allocator/log_piles.rs`): as many as its stock of its profile's outputs fills
    // (`shown_stacks`). O(1) with none noted and for each noted.
    fn show_changed_piles(&mut self) {
        while let Some(landing) = self.allocator.changed_piles.pop() {
            let Some(index) = self.allocator.building_handles.resolve(landing) else {
                continue;
            };
            let Some(key) = self.allocator.yard_key(index) else {
                continue;
            };
            let Some(plot) = self.lot_fences.graves.get(&key.0) else {
                continue;
            };
            let (shown, last_low) =
                crate::assets::asset::shown_stacks(self.output_stock(index), plot.plan.low.len());
            if !plot.plan.low.is_empty() {
                self.lot_fences.set_stacks_shown(key, shown, last_low);
            }
        }
    }

    /// The building's stock of its profile's outputs, in their units. O(outputs).
    pub(crate) fn output_stock(&self, index: usize) -> f32 {
        crate::simulation::economy::households::building_total_output_inventory(
            self.demand.runtime_catalog(),
            &self.allocator.buildings[index],
        )
    }

    /// Rebuilds the bay paint (`PARK-30`) of the next marked buildings (a snapshot's share, see
    /// [`ParkingSystem::take_paint_dirty`]; every one after a load or a ground reset), on the
    /// visible surface, in parallel over the buildings, then republishes their chunks. Reads the
    /// live ground, so it runs where the site index is ready. O(the taken buildings' places log
    /// them + their gathers and height reads + their chunks' buildings); nothing when none is
    /// marked.
    ///
    /// [`ParkingSystem::take_paint_dirty`]: crate::simulation::parking::ParkingSystem::take_paint_dirty
    pub(crate) fn build_lot_paint(&mut self) {
        if !self.parking.has_paint_dirty() {
            return;
        }
        let dirty = self.parking.take_paint_dirty();
        let built = self.paint_buildings(dirty);
        self.parking.install_paint(built);
    }

    /// The rebuilt paint rows of `buildings`, in parallel over them, on the visible surface: one
    /// graded gather over each building's lines, whose height reads are then bitwise those of
    /// [`GradedSurface::surface_height_at`] at a fraction of a point query's preparation each.
    /// O(their places log them + one gather each + their lines' height reads).
    ///
    /// [`GradedSurface::surface_height_at`]: crate::simulation::terrain::graded::GradedSurface::surface_height_at
    pub(crate) fn paint_buildings(&self, buildings: Vec<u64>) -> Vec<paint::BuiltPaint> {
        crate::thread_pools::install(|| {
            buildings
                .into_par_iter()
                .map(|building| {
                    // No line is painted on gravel (`RENDER-107`) or on a home's yard
                    // (`RENDER-108`). O(surface corners) a place.
                    let index = self.allocator.building_handles.resolve(Handle::from_bits(building));
                    let site = index.and_then(|index| self.allocator.building_sites.get(index));
                    let home = index.is_some_and(|index| {
                        let asset = &self.allocator.buildings[index].asset_id;
                        self.allocator.registry.get(asset).is_some_and(|e| e.manifest.is_home())
                    });
                    let (lines, chunk) = self.parking.paint_lines(building, |[x, z]| {
                        !home && !site.is_some_and(|s| s.gravel_at(godot::prelude::Vector2::new(x, z)))
                    });
                    let mut rows = Vec::with_capacity(lines.len() * paint::STRIDE);
                    if let Some(([x, z], reach)) = paint::gather_square(&lines) {
                        self.with_graded_surface(|surface, scratch| {
                            surface.gather_near(x, z, reach, scratch);
                            let height = |x: f32, z: f32| {
                                surface.surface_height_near(f64::from(x), f64::from(z), scratch)
                                    as f32
                            };
                            paint::paint_rows(&lines, height, &mut rows);
                        });
                        self.mark_paint_on_pads(&mut rows);
                    }
                    (building, chunk, rows)
                })
                .collect()
        })
    }

    // Lines standing on a building's pad keep their height under a held terrain stroke: their
    // instance's y axis (the quad's normal; the unit quad is flat, so it shapes nothing but the
    // normal's length, which shading normalises) is doubled, and the lot paint's vertex shader
    // adds the stroke's live change only to lines with a unit y axis (`TERRAIN-74`,
    // `road_marking.gdshader`). O(lines × sites at each), with the paint's rebuild.
    pub(super) fn mark_paint_on_pads(&self, rows: &mut [f32]) {
        for row in rows.as_chunks_mut::<{ paint::STRIDE }>().0 {
            let at = godot::prelude::Vector2::new(row[3], row[11]);
            if self.allocator.any_site_hold_at(at) {
                for k in [1, 5, 9] {
                    row[k] *= paint::PAD_LINE_NORMAL_SCALE;
                }
            }
        }
    }

    /// Rebuilds dirty parked chunks from the cached poses; a place without a pose for its car's
    /// model takes the existing vehicle-contact solve once. Reads the live ground, so it runs
    /// where the site index is ready. O(dirty chunks' parked cars log them + new poses × Q).
    pub(crate) fn build_parked_chunks(&mut self) {
        if !self.parking.has_dirty_chunks() {
            return;
        }
        let mut jobs = self.parking.take_dirty_jobs();
        let looks = crate::nodes::sim::render::vehicle_catalogue::CatalogueLooks(&self.vehicle_catalogue);
        self.parking
            .solve_dirty_chunks(&mut jobs, &looks, |model, source, pos, heading| {
                (
                    self.parked_ground_pose(model, source, pos, heading),
                    self.parked_follows_stroke(source, pos),
                )
            });
        self.parking.install_dirty_chunks(jobs);
    }

    // Whether a parked car's drawn height follows a held terrain stroke's live change
    // (`TERRAIN-74`): a lot bay's or dock's car standing off every building's pad, whose ground
    // the stroke may reshape. A kerb bay's car stands on its street and a car on a pad (under a
    // passage) on the pad, which no stroke moves. With its pose, once a solve: O(sites at the
    // bay).
    pub(super) fn parked_follows_stroke(
        &self,
        source: impl Into<Option<PlaceSource>>,
        pos: [f32; 3],
    ) -> bool {
        !matches!(source.into(), Some(PlaceSource::Kerb { .. }))
            && !self
                .allocator
                .any_site_hold_at(godot::prelude::Vector2::new(pos[0], pos[2]))
    }

    // A parked car's row-major instance pose, on its own street or lot. A bay on a bridge or in
    // a tunnel keeps to its own level; every other bay, and a car on no place, stands on the
    // ground. O(contacts).
    pub(super) fn parked_ground_pose(
        &self,
        model: u8,
        source: impl Into<Option<PlaceSource>>,
        pos: [f32; 3],
        heading: f32,
    ) -> [f32; 12] {
        let (s, c) = heading.sin_cos();
        let on_structure = matches!(source.into(), Some(PlaceSource::Kerb { edge, .. })
            if self.region_graph.get_edge(edge as usize)
                .is_some_and(|edge| edge.class != EdgeClass::Standard));
        let (y, basis) = self.vehicle_parked_pose(
            model,
            godot::prelude::Vector2::new(pos[0], pos[2]),
            godot::prelude::Vector3::new(s, 0.0, c),
            on_structure.then_some(pos[1]),
        );
        let [x_axis, y_axis, z_axis] = basis;
        [
            x_axis.x, y_axis.x, z_axis.x, pos[0], x_axis.y, y_axis.y, z_axis.y, y, x_axis.z,
            y_axis.z, z_axis.z, pos[2],
        ]
    }

    /// Forgets the parked poses within `reach` of each changed rectangle, plus the longest car's
    /// contacts. The graded edit journal's records call this, for every change of the ground a
    /// parked car stands on that they see, and counts the change for the drawn moving cars
    /// ([`SimCore::vehicle_ground_generation`]). O(rectangles × their chunks' places).
    pub(crate) fn invalidate_parked_ground(
        &mut self,
        changed: impl IntoIterator<Item = [f64; 4]>,
        reach: f64,
    ) {
        self.vehicle_ground_generation += 1;
        let reach = reach + f64::from(self.vehicle_contact_reach_m());
        for [min_x, min_z, max_x, max_z] in changed {
            self.parking
                .invalidate_ground([min_x - reach, min_z - reach, max_x + reach, max_z + reach]);
        }
    }
}

impl SimCore {
    /// Consumes household lifecycle events, never scans sleeping households or cars. O(events
    /// + affected members + local catchment entries); allocations are lifecycle preparation.
    pub(crate) fn publish_parking_households(&mut self) {
        use crate::simulation::zoning::profiles::{ZoneDensity, load_builtin_profile_registry};
        let mut events = std::mem::take(&mut self.households.parking_changes);
        if events.is_empty() {
            self.households.parking_changes = events;
            return;
        }
        let profiles = load_builtin_profile_registry().expect("built-in zoning profiles");
        for &handle in &events {
            let owner = handle.to_bits();
            let Some(h) = self.households.handles.resolve(handle) else {
                self.parking.remove_household_car(owner);
                continue;
            };
            let home_id = self.households.households[h].home_building_id;
            let members: Vec<_> = self.agents.household_members(h).collect();
            let arrival = members.iter().copied().find(|&i| self.agents.parking_trip[i].arrival_ownership);
            if let Some(carrier) = arrival {
                // An arrival keeps the car decided at its border, also one whose home went on
                // its way in and arrives unhoused (`ECON-29`).
                self.parking.adopt_arrival_car(owner, self.agents.parking_trip[carrier].vehicle);
                self.agents.agents.parking_trip[carrier].arrival_ownership = false;
            } else {
                let Some(home) = self.allocator.buildings.get(home_id) else {
                    continue;
                };
                let density = profiles
                    .density_for_runtime_id(home.zone_profile_runtime_id)
                    .unwrap_or(ZoneDensity::Low);
                self.parking.assign_household(owner, density, [home.center_x, home.center_y]);
                let home_handle = self.allocator.building_handles.handle(home_id).to_bits();
                self.parking.park_new_car(self.parking.household_car(owner), home_handle);
            }
            let car = self.parking.household_car(owner);
            self.parking.custody_changes.push(car);
            for member in members {
                self.agents.agents.parking_trip[member].vehicle = car;
            }
        }
        events.clear();
        self.households.parking_changes = events;
    }

    /// Rewrites `has_car` for the holders of every car whose custody changed since the last
    /// tick, the one point it may change: the economy reads it between ticks. O(changes ×
    /// household members); the list keeps its storage.
    pub(crate) fn publish_parking_custody(&mut self) {
        let mut changed = std::mem::take(&mut self.parking.custody_changes);
        for car in changed.drain(..) {
            if let Some(owner) = self.parking.vehicle_owner(car) {
                let household = self
                    .households
                    .handles
                    .resolve(crate::simulation::core::handles::Handle::from_bits(owner));
                self.agents.refresh_car_holders(car, household, &self.parking);
            }
        }
        self.parking.custody_changes = changed;
        #[cfg(all(test, debug_assertions))]
        self.agents.audit_has_car(&self.parking);
    }

    /// Rebuilds only door catchments through the maintained site-cell index around changed
    /// supply/doors. O(local chunk buildings + local bounded searches), independent of background.
    pub(crate) fn rebuild_parking_candidates_near(&mut self, points: &[[f32; 2]]) {
        self.parking
            .refresh_retired_access(&self.transit_network, &self.region_graph);
        let buildings = self.doors_near(points);
        // Only homes whose reachable places changed have new supply; added bays woke their
        // own chunks in `replace_source`.
        for door in self.publish_parking_catchments(&buildings) {
            self.parking.rehouse_near(door);
        }
        #[cfg(all(test, debug_assertions))]
        self.audit_parking_catchments(&buildings);
    }

    // Sorted doors within 512 m of a point: the buildings round each occupied chunk's points, then
    // each door against the points of the chunks it touches. O(points + local doors × local points
    // in the worst case, usually the first), parallel by door, independent of the rest of the city.
    fn doors_near(&self, points: &[[f32; 2]]) -> Vec<usize> {
        const REACH_M: f32 = 512.0;
        let chunk = |[x, z]: [f32; 2]| ((x / REACH_M).floor() as i32, (z / REACH_M).floor() as i32);
        let mut cells: HashMap<(i32, i32), Vec<[f32; 2]>> = HashMap::new();
        for &point in points {
            cells.entry(chunk(point)).or_default().push(point);
        }
        let mut buildings = Vec::new();
        for points in cells.values() {
            let mut bounds = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
            for &[x, z] in points {
                bounds = [bounds[0].min(x), bounds[1].min(z), bounds[2].max(x), bounds[3].max(z)];
            }
            self.allocator.site_cells.visit(
                [
                    bounds[0] - REACH_M,
                    bounds[1] - REACH_M,
                    bounds[2] + REACH_M,
                    bounds[3] + REACH_M,
                ],
                |b| buildings.push(b),
            );
        }
        buildings.sort_unstable();
        buildings.dedup();
        crate::thread_pools::install(|| {
            buildings
                .into_par_iter()
                .filter(|&b| {
                    let Some(door) = self.allocator.entrances.get(b) else {
                        return false;
                    };
                    let door = [door.door_pos.x, door.door_pos.y];
                    let (x, z) = chunk(door);
                    (z - 1..=z + 1).any(|z| {
                        (x - 1..=x + 1).any(|x| {
                            cells.get(&(x, z)).is_some_and(|points| {
                                points.iter().any(|point| {
                                    (door[0] - point[0]).hypot(door[1] - point[1]) <= REACH_M
                                })
                            })
                        })
                    })
                })
                .collect()
        })
    }
}

impl SimCore {
    /// Drains explicit retry requests into the saved timing wheel; no polling timer.
    /// 30 s for unavailable routes, next eligible slot for requested route-buffer preparation.
    /// O(retries × log scheduled events), outside agent movement.
    pub(crate) fn schedule_parking_retries(&mut self) {
        let mut requests = std::mem::take(&mut self.agents.parking_retries);
        for (agent, seconds) in requests.drain(..) {
            if let Some(i) = self.agents.resolve_agent(agent) {
                let needed = self.agents.agents.parking_trip[i].route_capacity as usize;
                let route = &mut self.agents.agents.current_path[i];
                if needed > route.capacity() {
                    route.reserve(needed - route.len());
                }
            }
            let slots = (f64::from(seconds)
                * crate::simulation::core::scheduler::SLOTS_PER_MINUTE as f64
                / self.time.seconds_per_minute())
            .ceil()
            .max(1.0) as u64;
            self.schedule_trip(
                self.time.absolute_slot() + slots,
                super::trips::TripEvent::ParkingRetry { agent },
            );
        }
        self.agents.parking_retries = requests;
    }
}

impl SimCore {
    /// Rebuilds physical route-buffer capacity from the saved deterministic preparation budget.
    /// O(agents + prepared nodes), load only. Allocator spare capacity cannot alter departures.
    pub(crate) fn prepare_loaded_parking_routes(&mut self) {
        self.logistics.prepare_parking_borders(&self.transit_network, &self.region_graph);
        crate::thread_pools::install(|| {
            self.agents
                .agents
                .current_path
                .par_iter_mut()
                .zip(self.agents.agents.parking_trip.par_iter())
                .for_each(|(path, trip)| {
                    trip.prepare_route_buffer(path);
                });
        });
    }
}

impl SimCore {
    /// Explicit capture/test command: admits one adult at an authored fixture home using
    /// household, membership and occupancy mutators. O(local candidate scan + one household).
    /// Ordinary gameplay never calls this constructor.
    pub(crate) fn debug_add_parking_commuter(
        &mut self,
        home: usize,
        target: usize,
    ) -> Option<usize> {
        use crate::simulation::economy::agents::HouseholdAgeComposition;
        use crate::simulation::economy::definitions::{
            load_runtime_economy_catalog, load_runtime_economy_tuning,
        };
        if home >= self.allocator.buildings.len()
            || target >= self.allocator.buildings.len()
            || self.allocator.buildings[home].occupancy >= self.allocator.household_capacity(home)
        {
            return None;
        }
        let door = self.allocator.entrances.get(home)?.door_pos;
        let catalog = load_runtime_economy_catalog().ok()?;
        let tuning = load_runtime_economy_tuning().ok()?;
        self.allocator.claim_vacancy(home);
        let household = self.households.admit_immigrant_household(
            &catalog,
            &tuning,
            home,
            1,
            HouseholdAgeComposition {
                adult_count: 1,
                ..Default::default()
            },
        );
        let agent = self.agents.spawn_housed_agent(home, door.x, door.y);
        self.agents.assign_household_id(agent, household);
        self.publish_parking_households();
        self.parking.seed_fixture_car(self.agents.parking_trip[agent].vehicle,
            self.allocator.building_handles.handle(home).to_bits());
        self.agents.request_parking_fixture_trip(agent, target);
        Some(agent)
    }
}

impl SimCore {
    /// Schedules explicit fixture commutes so different ordinary itinerary legs can be
    /// inspected at one clock. O(fixture agents × Q), command-only; no gameplay mode override.
    pub(crate) fn debug_schedule_parking_capture(&mut self, minute: u16, returning: bool) -> usize {
        use crate::simulation::core::scheduler::SLOTS_PER_MINUTE;
        use crate::simulation::economy::agents::tick::quote_parking_leg;
        use crate::simulation::economy::agents::{MODE_CAR, TRANSIT_IN_BUILDING};
        let until = (f64::from(minute.saturating_sub(self.time.minute_of_day))
            * self.time.seconds_per_minute()
            - self.time.time_elapsed)
            .max(0.0) as f32;
        let mut count = 0;
        for i in 0..self.agents.len() {
            if self.agents.transit[i] != TRANSIT_IN_BUILDING {
                continue;
            }
            let target = if returning {
                self.agents.home_building[i]
            } else {
                self.agents.planned_target_building[i]
            };
            let origin = self.agents.current_building[i];
            if origin == target || target >= self.allocator.buildings.len() {
                continue;
            }
            let trip = self.agents.parking_trip[i];
            let Some(source) = self.parking.vehicle_place(trip.vehicle) else {
                continue;
            };
            let origin_handle = self.allocator.building_handles.handle(origin).to_bits();
            let target_handle = self.allocator.building_handles.handle(target).to_bits();
            let Some(walk) = self.parking.walk_to_car_seconds(origin_handle, source) else {
                continue;
            };
            let Some(candidate) = self.parking.first_free_candidate(target_handle) else {
                continue;
            };
            let Some(a) = self.parking.place_entrance(
                source,
                &self.allocator,
                &self.transit_network,
                &self.region_graph,
            ) else {
                continue;
            };
            let Some(b) = self.parking.place_entrance(
                candidate.place,
                &self.allocator,
                &self.transit_network,
                &self.region_graph,
            ) else {
                continue;
            };
            let out = self.parking.maneuver_seconds(source);
            let ingress = self.parking.maneuver_seconds(candidate.place);
            let Some(drive) = quote_parking_leg(
                MODE_CAR,
                &a,
                &b,
                [out, ingress],
                &self.transit_network,
                &self.region_graph,
                &self.agents.pathfind_count,
                None,
            ) else {
                continue;
            };
            let age = match i % 6 {
                0 => walk + drive.seconds() + candidate.walk_s + 20.0,
                1 => walk * 0.5,
                2 => walk + out * 0.5,
                3 => walk + out + (drive.seconds() - out - ingress).max(0.0) * 0.5,
                4 => walk + drive.seconds() + 8.0,
                _ => walk + drive.seconds() + 4.0,
            };
            if !self.agents.request_parking_fixture_trip(i, target) {
                continue;
            }
            let slots = ((until - age).max(0.0) as f64 / self.time.seconds_per_minute()
                * SLOTS_PER_MINUTE as f64)
                .ceil() as u64;
            let agent = self.agents.agent_handle(i);
            self.schedule_trip(
                self.time.absolute_slot() + slots.max(1),
                super::trips::TripEvent::ParkingRetry { agent },
            );
            count += 1;
        }
        count
    }

    /// Advances only an explicit isolated capture fixture through the normal simulation.
    /// Work is proportional to requested simulated time; never used by ordinary UI flows.
    pub(crate) fn debug_advance_parking_capture(&mut self, minute: u16) {
        self.time.speed_multiplier = 32.0;
        while self.time.minute_of_day < minute {
            self.step_frame(1.0 / 60.0);
        }
        self.time.speed_multiplier = 0.0;
    }
}

impl SimCore {
    /// Resets the clock only for an empty, explicitly requested capture fixture.
    pub(crate) fn debug_reset_parking_capture_clock(&mut self) {
        if self.agents.is_empty() {
            self.time.minute_of_day = 0;
            self.time.time_elapsed = 0.0;
            self.align_events_to_clock();
        }
    }
}

impl SimCore {
    /// Publishes specified door catchments with the existing economy component index when
    /// routing is current. O(local searches), plus the shared topology's existing one-time
    /// O(nodes + edges) refresh after routing adoption; no new connectivity/spatial index.
    /// Returns the doors whose reachable places changed.
    pub(crate) fn publish_parking_catchments(&mut self, buildings: &[usize]) -> Vec<[f32; 2]> {
        let car_components = if self.transit_network.cch_current() {
            self.households
                .destination_topology
                .refresh(&self.transit_network, &self.region_graph);
            Some(self.households.destination_topology.car())
        } else {
            None
        };
        self.parking.rebuild_candidates(
            buildings,
            &self.allocator,
            &self.transit_network,
            &self.region_graph,
            car_components,
        )
    }

    /// Settles the cars and drivers the edits since the last tick displaced (`TRAFFIC-66`), once
    /// their routing is installed; the tick does it otherwise. O(1) with none.
    pub(crate) fn settle_displaced_cars(&mut self) {
        if self.transit_network.cch_current() {
            self.agents.settle_displaced_cars(
                &mut self.parking,
                &self.allocator,
                &self.transit_network,
                &self.region_graph,
            );
        }
    }

    /// Finishes only deferred local metadata at routing publication. O(1) without pending
    /// edits; otherwise O(local candidates log candidates), plus the shared topology refresh.
    pub(crate) fn complete_parking_economy_publication(&mut self) {
        if !self.parking.economy_refresh_pending() || !self.transit_network.cch_current() {
            return;
        }
        self.households
            .destination_topology
            .refresh(&self.transit_network, &self.region_graph);
        self.parking.refresh_economy_metadata(
            &self.allocator,
            &self.transit_network,
            &self.region_graph,
            self.households.destination_topology.car(),
        );
    }
}

impl SimCore {
    /// Queues edited/released home chunks, O(E log S). The existing logistics topology cache
    /// refreshes once per graph revision here (O(nodes + edges)), outside delivery events.
    pub(crate) fn schedule_stored_parking_arrivals(&mut self) {
        if self.parking.release_events.is_empty() { return; }
        self.logistics.prepare_parking_borders(&self.transit_network, &self.region_graph);
        let mut events = std::mem::take(&mut self.parking.release_events);
        events.sort_unstable();
        for chunk in events.drain(..) {
            self.schedule_trip(self.time.absolute_slot() + 1,
                super::trips::TripEvent::StoredCarArrival { chunk });
        }
        self.parking.release_events = events;
    }

    /// Considers at most eight waiting cars per event in stable handle order. Per event:
    /// O(8 × (9 log W + k + BQ) + log S), W local waiting cars, k cached home candidates,
    /// B connected borders, Q one exact route, S scheduled events. No city population scan.
    pub(super) fn run_stored_parking_arrivals(&mut self, chunk: (i32, i32), slot: u64) {
        for _ in 0..8 {
            let Some(car) = self.parking.next_stored_car(chunk) else {
                self.parking.finish_supply_event(chunk);
                return;
            };
            self.agents.start_stored_car_arrival(car, self.logistics.parking_borders(),
                &mut self.parking, &self.allocator, &self.transit_network, &self.region_graph);
        }
        self.schedule_trip(slot + 1, super::trips::TripEvent::StoredCarArrival { chunk });
    }
}

impl SimCore {
    /// Isolated capture command: one approved household of `members` (two adults, then
    /// children), with no car when `carless`, enters through the ordinary paced departure event
    /// at the next slot. O(shared topology refresh + one household carrier).
    pub(crate) fn debug_add_parking_move_in(
        &mut self,
        home: usize,
        members: u16,
        carless: bool,
    ) -> Option<usize> {
        use crate::simulation::economy::agents::HouseholdAgeComposition;
        if home >= self.allocator.buildings.len()
            || self.allocator.buildings[home].occupancy >= self.allocator.household_capacity(home) {
            return None;
        }
        self.logistics.prepare_parking_borders(&self.transit_network, &self.region_graph);
        let border = *self.logistics.parking_borders().first()?;
        let pos = self.region_graph.node(border).pos;
        self.allocator.claim_vacancy(home);
        let members = members.max(1);
        let adults = members.min(2);
        let composition = HouseholdAgeComposition {
            adult_count: adults,
            elder_count: 0,
            child_count: members - adults,
            ..Default::default()
        };
        let i = self.agents.spawn_household_arrival_carrier(home, members, composition, border, pos.x, pos.z);
        // Decided now, as no car: the departure keeps a decision once made.
        self.agents.agents.parking_trip[i].arrival_ownership |= carless;
        let carrier = self.agents.agent_handle(i);
        self.schedule_trip(self.time.absolute_slot() + 1,
            super::trips::TripEvent::ArrivalDeparture { carrier });
        Some(i)
    }
}
