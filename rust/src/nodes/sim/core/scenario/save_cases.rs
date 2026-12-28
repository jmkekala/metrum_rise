// SPDX-License-Identifier: GPL-3.0-or-later

//! Save determinism (`ROAD-68-K16`): a save is a function of the city and the save time it is
//! given, so a played town saves the same bytes twice, and the game loaded from that save saves
//! them again.

use super::GrowthScenario;
use super::census_fixtures::busy_town;
use crate::nodes::sim::core::SimCore;
use std::path::PathBuf;
use super::save_fixtures::{assert_same_bytes, differing_tables, run_alike, save, save_and_load};

#[test]
fn a_town_saves_the_same_bytes_twice_and_after_a_load() {
    let path = |name: &str| -> PathBuf {
        std::env::temp_dir().join(format!(
            "metrum-save-bytes-{name}-{}.sqlite",
            std::process::id()
        ))
    };
    let (first, second, reloaded) = (path("first"), path("second"), path("reloaded"));
    // Eight days of play: households, jobs, shipments in transit, lanes and their connections
    // at every junction of the town's streets.
    let mut town = busy_town();
    // Every resident has a birth day in the save, no vehicle or carrier has (`ECON-69`).
    let agents = &town.core.agents;
    for i in 0..agents.len() {
        let resident = agents.household_id[i] != usize::MAX;
        assert_eq!(agents.birth_day[i] != i32::MIN, resident, "agent {i}");
    }
    save(&mut town.core, &first);
    save(&mut town.core, &second);
    assert_same_bytes(&first, &second, "a second save of the town");
    let mut loaded = GrowthScenario::starter_town();
    loaded
        .core
        .load_game_internal(first.to_str().unwrap())
        .unwrap();
    // A load pauses the game; the town was saved running.
    loaded.core.time.speed_multiplier = town.core.time.speed_multiplier;
    save(&mut loaded.core, &reloaded);
    assert_same_bytes(&first, &reloaded, "the save of the game loaded from it");
    for path in [first, second, reloaded] {
        std::fs::remove_file(path).unwrap();
    }
}

// `SAVE-06`: bulldozing a town's only border road while freight is on its way in and out cuts
// the border's trade. Its shipments settle at the edit as a removed building's do: an import
// in transit refunds its buyer, a loaded export's cargo goes back to its source, the carriers
// leave and closed shipments drop, so no shipment names the border node, which the save no
// longer keeps. The town saves and loads, and the loaded game's freight runs on as the live
// game's; an undo brings the road back, trade over it resumes and the town saves and loads
// again. Before, closed and open shipments kept the border node and every save failed with
// "missing shipment border-node mapping" once no agent stood on the node.
#[test]
fn bulldozing_the_border_road_settles_its_freight_and_the_town_saves() {
    use super::super::frame::FRAME_DT_S;
    use crate::simulation::economy::logistics::{Shipment, ShipmentEndpoint, ShipmentStatus};
    use crate::simulation::network::types::NodeType;

    let path = |name: &str| -> PathBuf {
        std::env::temp_dir().join(format!(
            "metrum-save06-{name}-{}.sqlite",
            std::process::id()
        ))
    };
    let mut town = busy_town();
    let core = &mut town.core;
    // A side road splits the trunk 400 m short of the town, so the border's road fronts no
    // building: a building on a removed road keeps its edge (`SAVE-07`).
    super::commit_road(core, (-600.0, -60.0), (-600.0, 60.0));
    let graph = &core.region_graph;
    let border = (0..graph.node_count() as u32)
        .find(|&node| {
            graph.node(node).node_type == NodeType::Border
                && graph.node_has_live_incident_edge(node)
        })
        .unwrap();
    let at_border = ShipmentEndpoint::OwaBorder(border);
    let names_border =
        |shipment: &Shipment| shipment.source == at_border || shipment.destination == at_border;
    // An open shipment into (`inbound`) or out of the town over the border; `loaded` asks for
    // one whose cargo is under way.
    let open = |core: &SimCore, inbound: bool, loaded: bool| {
        core.logistics.shipments.iter().any(|shipment| {
            shipment.status.is_open()
                && (!loaded
                    || shipment.status == ShipmentStatus::InTransit && shipment.cargo_loaded)
                && if inbound {
                    shipment.source == at_border
                } else {
                    shipment.destination == at_border
                }
        })
    };
    let end = core.time.day_index + 3;
    let both = |core: &SimCore| open(core, true, true) && open(core, false, true);
    while !both(core) && core.time.day_index < end {
        core.step_frame(FRAME_DT_S);
    }
    assert!(both(core), "imports and exports under way");
    let graph = &core.region_graph;
    let road: Vec<usize> = graph
        .node_adjacency(border)
        .iter()
        .copied()
        .filter(|&edge| !graph.edge(edge).deleted)
        .collect();
    assert_eq!(road.len(), 1, "one road reaches the border");
    assert!(
        core.allocator
            .buildings
            .iter()
            .all(|building| building.edge_idx != road[0]),
        "no building fronts the border's road"
    );

    // What the settlement owes: each import buyer's reserved payment, each loaded export's cargo.
    let touched: Vec<Shipment> = core
        .logistics
        .shipments
        .iter()
        .filter(|shipment| names_border(shipment))
        .cloned()
        .collect();
    let mut owed_budget = std::collections::BTreeMap::<usize, f64>::new();
    let mut owed_cargo = std::collections::BTreeMap::<(usize, u16), f64>::new();
    for shipment in &touched {
        match (shipment.source, shipment.destination) {
            (ShipmentEndpoint::OwaBorder(_), ShipmentEndpoint::Building(buyer))
                if shipment.status == ShipmentStatus::InTransit =>
            {
                *owed_budget.entry(buyer).or_default() += f64::from(shipment.total_cost);
            }
            (ShipmentEndpoint::Building(seller), ShipmentEndpoint::OwaBorder(_))
                if shipment.status == ShipmentStatus::InTransit && shipment.cargo_loaded =>
            {
                *owed_cargo
                    .entry((seller, shipment.resource_runtime_id))
                    .or_default() += f64::from(shipment.amount);
            }
            _ => {}
        }
    }
    let allocator = &core.allocator;
    assert!(
        owed_budget
            .keys()
            .all(|&buyer| !allocator.is_city_service_building(&allocator.buildings[buyer])),
        "the buyers pay from their own budgets"
    );
    let budget =
        |core: &SimCore, buyer: usize| f64::from(core.allocator.buildings[buyer].operating_budget);
    let cargo = |core: &SimCore, (seller, resource): (usize, u16)| {
        f64::from(core.allocator.buildings[seller].inventory_units(resource))
    };
    let budgets: Vec<f64> = owed_budget
        .keys()
        .map(|&buyer| budget(core, buyer))
        .collect();
    let cargoes: Vec<f64> = owed_cargo.keys().map(|&key| cargo(core, key)).collect();
    let buildings = core.allocator.buildings.len();

    assert!(core.bulldoze_road_edge_for_test(road[0]));
    assert!(!core.region_graph.node_has_live_incident_edge(border));
    assert_eq!(core.allocator.buildings.len(), buildings);
    let names_no_cut_border = |core: &SimCore| {
        let left: Vec<u64> = core
            .logistics
            .shipments
            .iter()
            .filter(|shipment| names_border(shipment))
            .map(|shipment| shipment.id)
            .collect();
        assert!(left.is_empty(), "shipments naming the cut border: {left:?}");
    };
    names_no_cut_border(core);
    assert!(
        (0..core.agents.len()).all(|i| touched
            .iter()
            .all(|shipment| !core.agents.freight_carrier_matches(i, shipment.id))),
        "the settled shipments' carriers left"
    );
    for ((&buyer, &owed), before) in owed_budget.iter().zip(budgets) {
        assert!(
            (budget(core, buyer) - before - owed).abs() < 1e-2,
            "buyer {buyer} is refunded {owed}"
        );
    }
    for ((&key, &owed), before) in owed_cargo.iter().zip(cargoes) {
        assert!(
            (cargo(core, key) - before - owed).abs() < 1e-3,
            "seller {key:?} has its {owed} back"
        );
    }

    // The town saves at once and after it ran on. The game loaded from the first save runs its
    // freight as the live game does, frame by frame, and both save the same freight rows. (The
    // whole state does not continue alike after this edit: `SAVE-11`.)
    let (cut, ran, reloaded) = (path("cut"), path("ran"), path("reloaded"));
    save(core, &cut);
    let mut loaded = GrowthScenario::starter_town();
    loaded
        .core
        .load_game_internal(cut.to_str().unwrap())
        .unwrap();
    loaded.core.time.speed_multiplier = core.time.speed_multiplier;
    type Freight = (Vec<String>, Vec<(usize, u16, u16, bool)>, u64, u64);
    let freight = |core: &SimCore| -> Freight {
        let logistics = &core.logistics;
        (
            logistics
                .shipments
                .iter()
                .map(|shipment| format!("{shipment:?}"))
                .collect(),
            logistics
                .request_failures
                .iter()
                .map(|(key, failure)| {
                    let (building, resource) =
                        (key.destination_building_id, key.resource_runtime_id);
                    (building, resource, failure.failures, failure.terminal)
                })
                .collect(),
            logistics.next_shipment_id,
            core.treasury.balance.to_bits(),
        )
    };
    for frame in 0..600 {
        core.step_frame(FRAME_DT_S);
        loaded.core.step_frame(FRAME_DT_S);
        assert_eq!(
            freight(core),
            freight(&loaded.core),
            "frame {frame} after the load"
        );
    }
    names_no_cut_border(core);
    save(core, &ran);
    save(&mut loaded.core, &reloaded);
    let freight_tables = differing_tables(&ran, &reloaded);
    assert!(
        ["shipments", "freight_request_failures", "freight_requests"]
            .iter()
            .all(|table| !freight_tables.iter().any(|differing| differing == table)),
        "{freight_tables:?}"
    );

    // Undo brings the road back; imports cross the border again and the town saves and loads.
    assert!(core.undo_action_internal());
    assert!(core.region_graph.node_has_live_incident_edge(border));
    let end = core.time.day_index + 2;
    while !open(core, true, false) && core.time.day_index < end {
        core.step_frame(FRAME_DT_S);
    }
    assert!(open(core, true, false), "imports cross the restored border");
    let restored = path("restored");
    save(core, &restored);
    GrowthScenario::starter_town()
        .core
        .load_game_internal(restored.to_str().unwrap())
        .unwrap();
    for path in [cut, ran, reloaded, restored] {
        std::fs::remove_file(path).unwrap();
    }
}

// `ROAD-122`: undoing a border connection cuts the border's trade as removing its road does
// (`SAVE-06`): the shipments naming it settle in the undo, none names it while the town runs on,
// and the town saves and loads. The town's own connection was made in its setup, under later
// records; the test makes it again on top of the history, with its freight under way.
#[test]
fn undoing_a_border_connection_settles_its_freight_and_the_town_saves() {
    use super::super::frame::FRAME_DT_S;
    use crate::simulation::economy::logistics::ShipmentEndpoint;
    use crate::simulation::network::types::NodeType;

    let mut town = busy_town();
    let core = &mut town.core;
    let graph = &core.region_graph;
    let border = (0..graph.node_count() as u32)
        .find(|&node| {
            graph.node(node).node_type == NodeType::Border
                && graph.node_has_live_incident_edge(node)
        })
        .unwrap();
    let at_border = ShipmentEndpoint::OwaBorder(border);
    let named = |core: &SimCore| {
        core.logistics
            .shipments
            .iter()
            .filter(|shipment| shipment.source == at_border || shipment.destination == at_border)
            .count()
    };
    let end = core.time.day_index + 3;
    while named(core) == 0 && core.time.day_index < end {
        core.step_frame(FRAME_DT_S);
    }
    assert!(named(core) > 0, "freight crosses the border");
    core.region_graph.set_node_type(border, NodeType::Junction);
    core.set_border_connection_internal(border as i32);
    assert_eq!(core.region_graph.node(border).node_type, NodeType::Border);
    assert!(named(core) > 0, "the connection settles nothing");

    assert!(core.undo_action_internal());
    assert_eq!(core.region_graph.node(border).node_type, NodeType::Junction);
    assert_eq!(named(core), 0, "the undo settles the border's freight");
    for _ in 0..600 {
        core.step_frame(FRAME_DT_S);
    }
    assert_eq!(named(core), 0, "no new freight crosses the former border");
    let path = std::env::temp_dir().join(format!(
        "metrum-road122-border-undo-{}.sqlite",
        std::process::id()
    ));
    save(core, &path);
    GrowthScenario::starter_town()
        .core
        .load_game_internal(path.to_str().unwrap())
        .unwrap();
    std::fs::remove_file(path).unwrap();
}

// The saved request failures as rows: building, resource, failures, terminal.
fn request_failures(core: &SimCore) -> Vec<(usize, u16, u16, bool)> {
    core.logistics
        .request_failures
        .iter()
        .map(|(key, failure)| {
            let (building, resource) = (key.destination_building_id, key.resource_runtime_id);
            (building, resource, failure.failures, failure.terminal)
        })
        .collect()
}

// `SAVE-08`: a town whose border road is gone fails freight requests; a save keeps the failures
// and whether the freight route cache was valid, so the game loaded from it keeps them through
// its first route refresh (the load's own), as the running game does until a real routing
// change, and saves them again. Before, the load restored no cache revisions, so its first
// refresh took the load for a topology change and cleared the failures.
#[test]
fn freight_request_failures_survive_a_save_and_load() {
    use super::super::frame::FRAME_DT_S;
    use crate::simulation::network::types::NodeType;

    let path = |name: &str| -> PathBuf {
        std::env::temp_dir().join(format!(
            "metrum-save08-{name}-{}.sqlite",
            std::process::id()
        ))
    };
    let mut town = busy_town();
    let core = &mut town.core;
    // The border road keeps no building (`SAVE-07`).
    super::commit_road(core, (-600.0, -60.0), (-600.0, 60.0));
    let graph = &core.region_graph;
    let border = (0..graph.node_count() as u32)
        .find(|&node| {
            graph.node(node).node_type == NodeType::Border
                && graph.node_has_live_incident_edge(node)
        })
        .unwrap();
    let road = graph
        .node_adjacency(border)
        .iter()
        .copied()
        .find(|&edge| !graph.edge(edge).deleted)
        .unwrap();
    assert!(core.bulldoze_road_edge_for_test(road));
    let end = core.time.day_index + 2;
    while core.logistics.request_failures.is_empty() && core.time.day_index < end {
        core.step_frame(FRAME_DT_S);
    }
    let failures = request_failures(core);
    assert!(!failures.is_empty(), "a request failed without a border");
    assert_ne!(
        core.logistics
            .route_cache_validity(&core.allocator, &core.transit_network),
        0,
        "the running game's next refresh keeps its failures"
    );

    let (saved, resaved) = (path("saved"), path("resaved"));
    save(core, &saved);
    let mut loaded = GrowthScenario::starter_town();
    loaded
        .core
        .load_game_internal(saved.to_str().unwrap())
        .unwrap();
    loaded.core.time.speed_multiplier = core.time.speed_multiplier;
    assert_eq!(request_failures(&loaded.core), failures, "at the load");
    save(&mut loaded.core, &resaved);
    let differing = differing_tables(&saved, &resaved);
    assert!(
        !differing
            .iter()
            .any(|table| table == "freight_request_failures"),
        "{differing:?}"
    );
    // Both games' freight refreshes keep the failures alike while their routing is unchanged.
    for frame in 0..120 {
        core.step_frame(FRAME_DT_S);
        loaded.core.step_frame(FRAME_DT_S);
        assert_eq!(
            request_failures(&loaded.core),
            request_failures(core),
            "frame {frame} after the load"
        );
    }
    for path in [saved, resaved] {
        std::fs::remove_file(path).unwrap();
    }
}

// `SAVE-09`: the day's construction before a save and the buildings' daily input telemetry,
// which the census copies, continue in the game loaded from it: the next ledger entry charges the
// same construction and every building keeps its day's input values. Before, the load took the
// loaded lifetime build cost as the ledger's baseline and zeroed the telemetry.
#[test]
fn the_days_construction_and_input_telemetry_survive_a_save_and_load() {
    let path = |name: &str| -> PathBuf {
        std::env::temp_dir().join(format!(
            "metrum-save09-{name}-{}.sqlite",
            std::process::id()
        ))
    };
    let mut town = busy_town();
    let core = &mut town.core;
    super::commit_road(core, (-600.0, -60.0), (-600.0, 60.0));
    assert!(
        core.treasury.lifetime_build_cost > core.treasury.ledger_build_cost,
        "the road is the day's construction"
    );
    let telemetry = |core: &SimCore| -> Vec<(u32, u32)> {
        core.allocator
            .buildings
            .iter()
            .map(|building| {
                (
                    building.daily_owa_input_value.to_bits(),
                    building.daily_local_input_value.to_bits(),
                )
            })
            .collect()
    };
    let inputs = telemetry(core);
    assert!(
        inputs.iter().any(|&(owa, local)| owa != 0 || local != 0),
        "the day's input purchases"
    );

    let saved = path("saved");
    save(core, &saved);
    let mut loaded = GrowthScenario::starter_town();
    loaded
        .core
        .load_game_internal(saved.to_str().unwrap())
        .unwrap();
    assert_eq!(
        loaded.core.treasury.ledger_build_cost.to_bits(),
        core.treasury.ledger_build_cost.to_bits()
    );
    assert_eq!(telemetry(&loaded.core), inputs);
    // The next entry, as the day's close records it.
    let day = core.time.day_index;
    let construction = |core: &mut SimCore| {
        core.record_daily_budget_ledger(day);
        core.budget_history
            .back()
            .unwrap()
            .construction_service_costs
    };
    let running = construction(core);
    assert_eq!(construction(&mut loaded.core).to_bits(), running.to_bits());

    std::fs::remove_file(saved).unwrap();
}

// A save of an older format is refused with its format and the game's named (`SAVE-14`): saves
// load only at the current format. The refusal leaves the running city as it was, and the Load
// list greys the save out with the same message.
#[test]
fn an_older_save_is_refused_with_its_format_named() {
    use crate::simulation::save::refusal::RefusalKind;
    use crate::simulation::save::schema::SAVE_VERSION;

    let saved = std::env::temp_dir().join(format!("metrum-save14-{}.sqlite", std::process::id()));
    let mut town = GrowthScenario::starter_town();
    save(&mut town.core, &saved);
    rusqlite::Connection::open(&saved)
        .unwrap()
        .execute("UPDATE save_meta SET version = 126", [])
        .unwrap();
    let mut running = GrowthScenario::starter_town();
    let buildings = running.core.allocator.buildings.len();
    let error = running
        .core
        .load_game_internal(saved.to_str().unwrap())
        .unwrap_err();
    let message = format!(
        "This save is from an older version of the game (format 126) and cannot be loaded; \
         this version reads format {SAVE_VERSION}."
    );
    assert_eq!(error, message);
    assert_eq!(running.core.allocator.buildings.len(), buildings);
    let refused = crate::simulation::save::check_save(&saved).unwrap_err();
    assert_eq!((refused.kind, refused.message), (RefusalKind::Older, message));
    std::fs::remove_file(saved).unwrap();
}

// `SAVE-11` (round S2): node, edge and lane ids are saved state, so a game saved after road
// edits loads with the running game's ids exactly and continues as it. The busy starter town
// takes the edits that renumbered a load before: a commit that splits the trunk's border piece,
// the bulldozing of the lowest road (the border road, leaving the lowest node without a road),
// an in-place class change and its undo, and a new road connected to the world's edge. The
// loaded network equals the running one in memory, and both games then run two game hours
// with every agent alike each frame and byte-equal saves every 300 frames. Before, the save
// compacted nodes and edges and a load numbered lanes anew: the loaded game's walkers broke
// ties on other ids (`SAVE-09`) and its saves wrote other lane ids.
#[test]
fn a_town_continues_across_a_save_after_road_edits_as_the_running_game() {
    use crate::simulation::network::types::NodeType;
    use godot::prelude::Vector3;

    let mut town = busy_town();
    let core = &mut town.core;
    let (nodes, edges) = (core.region_graph.node_count(), core.region_graph.edge_count());
    // A street across the trunk's border piece splits it.
    super::commit_road(core, (-600.0, -60.0), (-600.0, 60.0));
    let graph = &core.region_graph;
    let border = (0..graph.node_count() as u32)
        .find(|&node| {
            graph.node(node).node_type == NodeType::Border && graph.node_has_live_incident_edge(node)
        })
        .unwrap();
    let road = graph
        .node_adjacency(border)
        .iter()
        .copied()
        .find(|&edge| !graph.edge(edge).deleted)
        .unwrap();
    assert_eq!((border, road), (0, 0), "the lowest node and edge");
    assert!(core.bulldoze_road_edge_for_test(road));
    assert!(!core.region_graph.node_has_live_incident_edge(border));
    // An in-place class change on the new street's north half, then its undo.
    let north = core.get_hovered_edge_internal(-600.0, 40.0);
    assert!(north >= 0);
    assert!(core.set_edge_class_internal(north, 1));
    assert!(core.undo_action_internal());
    // A new road to the world's north edge, connected there.
    let (_, half_z) = core.heightmap.half_world_extents();
    let edge_z = half_z - 1.0;
    super::commit_road(core, (-600.0, 60.0), (-600.0, edge_z));
    let y = core.heightmap.sample_height_world(-600.0, edge_z);
    let end = core.check_border_candidate_internal(Vector3::new(-600.0, y, edge_z));
    assert!(end >= 0, "the new road ends at the world's edge");
    core.set_border_connection_internal(end as i32);
    let graph = &core.region_graph;
    assert!(graph.node_count() > nodes && graph.edge_count() > edges);
    let lanes = &core.transit_network.lane_system;
    assert!(
        lanes
            .lanes
            .iter()
            .any(|lane| lane.edge_id == usize::MAX && lane.node_id == usize::MAX),
        "the edits retired lanes"
    );

    let path = std::env::temp_dir().join(format!("metrum-save11-town-{}.sqlite", std::process::id()));
    let mut loaded = save_and_load(core, &path);
    std::fs::remove_file(path).unwrap();
    let start = core.time.absolute_slot();
    run_alike(core, &mut loaded, 2 * 7_200, "town");
    let hours = (core.time.absolute_slot() - start) as f64
        / crate::simulation::core::scheduler::SLOTS_PER_HOUR as f64;
    assert!(hours >= 2.0, "{hours} game hours");
}
