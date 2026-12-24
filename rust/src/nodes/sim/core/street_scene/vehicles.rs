// SPDX-License-Identifier: GPL-3.0-or-later

//! Vehicles set on a street scene's buildings (`PARK-41`): a freight truck dispatched from one
//! building to another, as the dock tests dispatch one: a loaded shipment the logistics system
//! sends on its way, so the truck starts in the source's dock (or at its kerb stop) and drives
//! the game's own plan. Shared with the `metrum-game` tool's staging (`TOOLS-54`). Nothing in
//! the game calls this module.

use super::super::SimCore;
use crate::simulation::economy::agents::AgentHandle;
use crate::simulation::economy::definitions::load_runtime_economy_catalog;
use crate::simulation::economy::logistics::{
    CarrierClass, Shipment, ShipmentEndpoint, ShipmentStatus,
};

/// [`dispatch_load`] with packaged food.
#[cfg(test)]
pub(crate) fn dispatch_truck(
    core: &mut SimCore,
    source: usize,
    destination: usize,
    class: CarrierClass,
) -> Option<usize> {
    dispatch_load(core, source, destination, class, "packaged_food")
}

/// A carrier of class `class` with a loaded shipment of the resource named `resource` from building
/// `source` to building `destination`, dispatched now through [`dispatch_shipment`]: the game's
/// carrier spawn and plan. Returns the carrier agent; `None` when the logistics system refuses it (no route).
///
/// [`dispatch_shipment`]: crate::simulation::economy::logistics::ShipmentSystem::dispatch_shipment
pub(crate) fn dispatch_load(
    core: &mut SimCore,
    source: usize,
    destination: usize,
    class: CarrierClass,
    resource: &str,
) -> Option<usize> {
    // The scene's last road edit may still be building its routes: without them only a drive that
    // needs no turn on the way is planned (`PARK-49`: a truck and trailer often goes round).
    core.transit_network.settle_cch();
    let catalog = load_runtime_economy_catalog().ok()?;
    let id = core.logistics.next_shipment_id;
    core.logistics.shipments.push(Shipment {
        id,
        resource_runtime_id: catalog.resource_runtime_id_for_id(resource)?,
        amount: 40.0,
        source: ShipmentEndpoint::Building(source),
        destination: ShipmentEndpoint::Building(destination),
        carrier_class: class,
        status: ShipmentStatus::InTransit,
        carrier: AgentHandle::NONE,
        total_cost: 600.0,
        freight_cost: 50.0,
        eta_hours: 1,
        leg_started_hour: 0,
        trip_event_slot: 0,
        cargo_loaded: true,
    });
    core.logistics.next_shipment_id = id + 1;
    let mut treasury = 0.0;
    let sent = core.logistics.dispatch_shipment(
        id,
        &mut core.allocator,
        &mut core.agents,
        &mut core.parking,
        &core.transit_network,
        &core.region_graph,
        &mut treasury,
    );
    let index = core.logistics.shipment_index(id)?;
    sent.then(|| {
        core.agents
            .resolve_agent(core.logistics.shipments[index].carrier)
    })
    .flatten()
}
