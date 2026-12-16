// SPDX-License-Identifier: GPL-3.0-or-later

//! The entrance repair on candidates (`PARCEL-65` round P65-B1, `docs/parcels.md` section
//! 18.2; round P65-B2 for the building callers): each road edit over the painted, grown grid town through the game's entry, its undo
//! and the edit applied again (the game has no road redo), leaves every building on a built
//! parcel at its derivation and the entrance cache equal to a rebuild (`assert_attached`)
//! without a whole attachment pass (`SimCore::rebuild_building_entrances_internal`).

use super::*;

// The whole attachment passes run so far (`work_for_test`'s fourth slot).
fn passes(core: &SimCore) -> u64 {
    core.allocator.work_for_test[3]
}

fn south_street(core: &SimCore) -> usize {
    crate::simulation::parcels::book::tests::edge_between(core, (-150.0, -150.0), (-50.0, -150.0))
}

fn node_near(core: &SimCore, (x, z): (f32, f32)) -> u32 {
    let y = core.heightmap.sample_height_world(x, z);
    core.region_graph
        .find_node_within(Vector3::new(x, y, z), 2.0)
        .expect("a junction there")
}

// One step: `edit` through the game's entry (true when applied), published as a frame
// publishes it; after it every attachment and entrance stands at its derivation, and no whole
// attachment pass ran (an undo that gives buildings back included, round P65-B2).
fn step(core: &mut SimCore, name: &str, edit: impl FnOnce(&mut SimCore) -> bool) {
    let before = passes(core);
    assert!(
        edit(core),
        "{name}: applied: {:?}",
        core.last_road_rejection
    );
    core.finalize_network_render_products();
    core.adopt_pending_cell_lots();
    assert_eq!(passes(core) - before, 0, "{name}: no whole attachment pass");
    assert_attached(core, name);
}

// A kind of edit: applied, undone, applied again, undone, each a step; the town is left as it
// was found.
fn kind(core: &mut SimCore, name: &str, mut apply: impl FnMut(&mut SimCore) -> bool) {
    step(core, name, &mut apply);
    step(core, &format!("{name}'s undo"), |core| {
        core.undo_action_internal()
    });
    step(core, &format!("{name} again"), &mut apply);
    step(core, &format!("{name}'s second undo"), |core| {
        core.undo_action_internal()
    });
}

// Sets the south street's lanes to `lanes` each way through Road Properties.
fn south_lanes(core: &mut SimCore, lanes: u8) -> bool {
    let south = south_street(core);
    let attributes = RoadAttributes::of_edge(core.region_graph.edge(south));
    core.set_edge_cross_section_internal(
        south as i32,
        lanes,
        lanes,
        None,
        RoadParking::NONE,
        attributes,
    )
}

/// The table of `PARCEL-65`'s road callers (C1 with C1a to C1d, C4, C5, C6, C7, C9): a stroke,
/// a widening, a narrowing, a pocket, a ring placed and removed, a class change, a crossing
/// toggle, a zebra, a lane connection set and cleared and a road bulldoze, each with its undo
/// and applied again, then the frontage access and the no-build flag on and off (edits
/// without an undo record). After each, no whole attachment pass, and every building on a
/// built parcel and every entrance stands at its derivation.
#[test]
fn road_edits_repair_entrances_on_candidates_without_a_whole_pass() {
    use crate::simulation::network::pockets::PocketRequest;
    use crate::simulation::network::roadbed::EdgeEnd;
    use crate::simulation::network::roundabouts::{RoundaboutRequest, RoundaboutSite};
    let (mut core, lot, _) = town(10);
    // the road tool's view taken once, as the game's first frame takes it
    core.finalize_network_render_products();
    core.adopt_pending_cell_lots();
    let core = &mut core;

    kind(core, "stroke", |core| {
        let through = stroke(core, &THROUGH);
        commit(core, &through).is_empty()
    });
    kind(core, "widening", |core| south_lanes(core, 2));
    step(core, "widening for the narrowing", |core| {
        south_lanes(core, 2)
    });
    kind(core, "narrowing", |core| south_lanes(core, 1));
    step(core, "the widening's undo", |core| {
        core.undo_action_internal()
    });

    let pocket = |core: &SimCore, left: bool| {
        let edge = south_street(core);
        let node = node_near(core, (-50.0, -150.0));
        let at_end = core
            .region_graph
            .get_valid_node(core.region_graph.edge(edge).end_node)
            == node;
        PocketRequest {
            edge,
            end: if at_end { EdgeEnd::End } else { EdgeEnd::Start },
            left,
            right: !left,
            body_m: 40.0,
        }
    };
    let left = [true, false]
        .into_iter()
        .find(|&left| {
            core.preview_road_pocket_internal(pocket(core, left))
                .is_ok()
        })
        .expect("a pocket the junction takes");
    kind(core, "pocket", |core| {
        let request = pocket(core, left);
        core.set_road_pocket_internal(request)
    });

    // a ring that takes no lot's house, which no undo gives back
    let ring = |core: &SimCore, at: (f32, f32)| RoundaboutRequest {
        site: RoundaboutSite::Junction(node_near(core, at)),
        diameter_m: 60.0,
    };
    let at = [
        (-150.0, -150.0),
        (-50.0, -150.0),
        (-150.0, -50.0),
        (-50.0, -50.0),
    ]
    .into_iter()
    .find(|&at| {
        core.preview_roundabout_internal(ring(core, at))
            .is_ok_and(|verdict| verdict.take.buildings.len() == verdict.take.built.len())
    })
    .expect("a ring at a corner of the house block");
    kind(core, "ring placed", |core| {
        let request = ring(core, at);
        core.place_roundabout_internal(request)
    });
    step(core, "a ring for its removal", |core| {
        let request = ring(core, at);
        core.place_roundabout_internal(request)
    });
    kind(core, "ring removed", |core| {
        let edge = (0..core.region_graph.edge_count())
            .find(|&e| {
                let edge = core.region_graph.edge(e);
                !edge.deleted && edge.roundabout.is_some()
            })
            .expect("a ring edge");
        core.bulldoze_road_edge_for_test(edge)
    });
    step(core, "the ring's undo", |core| core.undo_action_internal());

    let node = node_near(core, (-50.0, -150.0));
    let arm = south_street(core) as i32;
    let enabled = [false, true]
        .into_iter()
        .find(|&enabled| {
            core.preview_crosswalk_override_internal(node, arm, enabled)
                .is_none()
        })
        .expect("a toggle the junction takes");
    kind(core, "crossing toggle", |core| {
        let node = node_near(core, (-50.0, -150.0));
        let arm = south_street(core) as i32;
        core.set_crosswalk_override_internal(node, arm, enabled)
    });

    kind(core, "zebra", |core| {
        let y = core.heightmap.sample_height_world(-120.0, -150.0);
        core.edit_zebra(Vector3::new(-120.0, y, -150.0)).is_ok()
    });

    let east = |core: &SimCore| {
        crate::simulation::parcels::book::tests::edge_between(core, (-50.0, -150.0), (-50.0, -50.0))
    };
    kind(core, "lane connection set", |core| {
        let (node, south, east) = (
            node_near(core, (-50.0, -150.0)),
            south_street(core),
            east(core),
        );
        core.set_lane_connection_internal(node, south as i32, 0, east as i32, 0);
        true
    });
    step(core, "a lane connection to clear", |core| {
        let (node, south, east) = (
            node_near(core, (-50.0, -150.0)),
            south_street(core),
            east(core),
        );
        core.set_lane_connection_internal(node, south as i32, 0, east as i32, 0);
        true
    });
    kind(core, "lane connection cleared", |core| {
        let (node, south) = (node_near(core, (-50.0, -150.0)), south_street(core));
        core.clear_lane_source_internal(node, south as i32, 0);
        true
    });
    step(core, "the lane connection's undo", |core| {
        core.undo_action_internal()
    });

    const SIDE: [(f32, f32); 2] = [(-100.0, -200.0), (-100.0, -150.0)];
    step(core, "a side street for the bulldoze", |core| {
        let side = stroke(core, &SIDE);
        commit(core, &side).is_empty()
    });
    kind(core, "road bulldoze", |core| {
        let side = crate::simulation::parcels::book::tests::edge_between(
            core,
            (-100.0, -200.0),
            (-100.0, -150.0),
        );
        core.bulldoze_road_edge_for_test(side)
    });
    // a bridge on the side street, which no building fronts (a bridge over houses would leave
    // them on a road that takes none, whatever the repair), its junction laid out again
    kind(core, "class change", |core| {
        let side = crate::simulation::parcels::book::tests::edge_between(
            core,
            (-100.0, -200.0),
            (-100.0, -150.0),
        );
        core.set_edge_class_internal(side as i32, 1)
    });
    step(core, "the side street's undo", |core| {
        core.undo_action_internal()
    });

    // edits without an undo record: on, then off
    for (name, access) in [("frontage access on", 1), ("frontage access off", 0)] {
        step(core, name, |core| {
            let south = south_street(core);
            core.set_vehicle_frontage_access_internal(south as i32, access);
            true
        });
    }
    for (name, enabled) in [("no-build flag on", true), ("no-build flag off", false)] {
        step(core, name, |core| {
            let south = south_street(core);
            core.set_no_building_spawn_internal(south as i32, enabled);
            true
        });
    }
    assert!(index_of(core, lot).is_some(), "the lot's house stands");
    eprintln!("PARCEL_65 table: whole attachment passes {}", passes(core));
}

// A building on a built parcel of the town, by its index.
fn a_parcel_house(core: &SimCore) -> usize {
    (0..core.allocator.buildings.len())
        .find(|&index| {
            matches!(
                core.allocator.buildings[index].parcel_id.kind(),
                crate::simulation::buildings::allocator::LandKind::Built(_)
            )
        })
        .expect("a house on a built parcel")
}

// A building bulldoze, undone and applied again, a step each.
// An undo gives the building back to its dense slot, `index`, with a new handle.
fn bulldoze_kind(core: &mut SimCore, name: &str, index: usize) {
    let bulldoze = |core: &mut SimCore| core.bulldoze_building(index);
    step(core, &format!("{name} bulldozed"), bulldoze);
    step(core, &format!("{name} bulldoze's undo"), |core| {
        core.undo_action_internal()
    });
    step(core, &format!("{name} bulldozed again"), bulldoze);
    step(core, &format!("{name} bulldoze's second undo"), |core| {
        core.undo_action_internal()
    });
}

/// The table of `PARCEL-65`'s building callers (C3, C8, C10 at its bulldoze's undo): an
/// explicit placement (the game has no undo for it), the bulldoze of that building, of a house
/// on a built parcel and of the zoning lot's house, each with its undo and applied again. After
/// each, no whole attachment pass, and every building on a built parcel and every entrance
/// stands at its derivation.
#[test]
fn building_edits_repair_entrances_on_candidates_without_a_whole_pass() {
    let (mut core, lot, _) = town(10);
    core.finalize_network_render_products();
    core.adopt_pending_cell_lots();
    let core = &mut core;
    let id = crate::nodes::sim::core::tests::parking::register_lot(core);

    // a lot on the town's frontage: the first point the placement takes
    let mut placed = None;
    step(core, "explicit placement", |core| {
        for (x, z) in [
            (-200.0, -100.0),
            (-100.0, -230.0),
            (0.0, -150.0),
            (-100.0, 40.0),
            (-230.0, -150.0),
        ] {
            if let Ok(index) = core.place_service_building_internal(&id, x, z) {
                placed = Some(index);
                return true;
            }
        }
        false
    });
    core.publish_pending_building_site_changes();
    let placed = placed.expect("a placed lot");
    bulldoze_kind(core, "the placed lot", placed);
    let house = a_parcel_house(core);
    bulldoze_kind(core, "a parcel house", house);
    let lot = index_of(core, lot).expect("the lot's house stands");
    bulldoze_kind(core, "the zoning lot's house", lot);
    eprintln!("PARCEL_65 building table: whole attachment passes {}", passes(core));
}
