// SPDX-License-Identifier: GPL-3.0-or-later

//! Turn pockets and the roads' curb frames (`ROAD-95` round R5d1): removing a piece of a
//! pocketed road saves a city that loads (`SAVE-05`). The cells generated around pockets went
//! with the cells' generation (`PARCEL-12` round Z1h).

use super::*;

// A four-way crossing at the origin of two 400 m roads of `lanes` + `lanes` lanes: one west to
// east, one north to south turned `skew_deg` off square (the user's dump crosses at about
// 90.45 degrees, so its two roads take independent grid bases). Returns the core and the node.
pub(super) fn four_way(lanes: i32, skew_deg: f64) -> (SimCore, u32) {
    let mut core = test_core();
    core.treasury.balance = 1.0e7;
    let (sin, cos) = skew_deg.to_radians().sin_cos();
    let north = Vector3::new((-200.0 * sin) as f32, 0.0, (-200.0 * cos) as f32);
    for points in [
        vec![
            Vector3::new(-200.0, 0.0, 0.0),
            Vector3::new(200.0, 0.0, 0.0),
        ],
        vec![north, -north],
    ] {
        assert!(core.add_road_internal(points, lanes, lanes).committed);
    }
    core.precompute_road_mesh_data();
    let node = (0..core.region_graph.node_count() as u32)
        .find(|&node| live_arms(&core, node).len() == 4)
        .expect("the crossing");
    (core, node)
}

// The pocket edge and base piece a pocket edit left at the arm `towards`.
fn pieces(core: &SimCore, arm: usize, end: EdgeEnd) -> (usize, usize) {
    let state = core
        .get_road_pocket_internal(arm as i32, end)
        .expect("a pocket");
    let pocket = core.region_graph.edge(state.edge);
    let transition = if pocket.start_node == state.junction {
        pocket.end_node
    } else {
        pocket.start_node
    };
    let base = live_arms(core, transition)
        .into_iter()
        .find(|&edge| edge != state.edge)
        .expect("the base piece");
    (state.edge, base)
}

// The parcel book's land near every road (`PARCEL-12` round p12-P1-5, where the cells stood):
// the block store's curbs, loops, rings and indices (`BlockStore::state`, section 3 of
// `docs/parcels.md`), after the road tool's publication (the game's per-frame one) and an
// adoption.
fn book_land(core: &mut SimCore) -> String {
    core.adopt_book_and_seal_take();
    core.finalize_network_render_products();
    core.adopt_book_and_seal_take();
    core.parcels.store().state()
}

// Saves `core`, loads the save into a fresh core and returns the loaded book's land
// ([`book_land`]), or the load's error.
fn book_after_a_save_and_load(core: &mut SimCore) -> Result<String, String> {
    let path = temp_save_path("pocket_partner");
    core.save_game_settled(path.to_str().unwrap(), None)
        .map_err(|err| format!("save: {err}"))?;
    let mut loaded = test_core();
    let result = loaded.load_game_internal(path.to_str().unwrap());
    let _ = std::fs::remove_file(&path);
    result.map_err(|err| format!("load: {err}"))?;
    Ok(book_land(&mut loaded))
}

// A city and the pieces of its pocketed road, each with its case name.
type PocketedRoad = (SimCore, Vec<(&'static str, usize)>);

// The four-way's west arm with a right pocket, and its pocket edge and base piece.
fn pocketed_arm() -> PocketedRoad {
    let (mut core, node) = four_way(1, 0.0);
    let (west, end) = arm_end(&core, node, Vector3::new(-200.0, 0.0, 0.0));
    assert_eq!(
        pocket_edit(&mut core, request(west, end, (false, true), 60.0)),
        ""
    );
    let (pocket, base) = pieces(&core, west, end);
    (core, vec![("arm's pocket", pocket), ("arm's base", base)])
}

// A road between two crossings with a right pocket at each end, and its three pieces: one
// frontage line.
fn pocketed_middle_road() -> PocketedRoad {
    let mut core = test_core();
    core.treasury.balance = 1.0e7;
    for points in [
        [(-150.0, 0.0), (150.0, 0.0)],
        [(-150.0, -100.0), (-150.0, 100.0)],
        [(150.0, -100.0), (150.0, 100.0)],
    ] {
        let points = points.map(|(x, z)| Vector3::new(x, 0.0, z)).to_vec();
        assert!(core.add_road_internal(points, 1, 1).committed);
    }
    core.precompute_road_mesh_data();
    let mut found = Vec::new();
    for (x, name) in [(-150.0, "west pocket"), (150.0, "east pocket")] {
        let node = core
            .region_graph
            .find_node_within(Vector3::new(x, 0.0, 0.0), 0.5)
            .unwrap();
        let (road, end) = arm_end(&core, node, Vector3::ZERO);
        assert_eq!(
            pocket_edit(&mut core, request(road, end, (false, true), 60.0)),
            ""
        );
        found.push((name, pieces(&core, road, end).0));
    }
    let west = core.region_graph.edge(found[0].1);
    let transition = if live_arms(&core, west.start_node).len() == 2 {
        west.start_node
    } else {
        west.end_node
    };
    let middle = live_arms(&core, transition)
        .into_iter()
        .find(|&edge| edge != found[0].1)
        .unwrap();
    found.insert(1, ("middle piece", middle));
    (core, found)
}

// `SAVE-05`, found on the player's Kuopio save: bulldozing a turn pocket's partner piece left
// the pocket edge's road grid alignment naming the pair's line, so the game saved without error
// and the load refused it ("invalid or duplicate road grid alignment"). The removal refreshed
// the alignments while the bulldozed road still stood. Each removal of a piece of a pocketed
// line (an arm's pocket edge or base piece; any piece of a road with a pocket at each end) now
// saves a city that loads with its live cells, and its undo gives the frames back and saves too.
// On parcels (`PARCEL-12` round p12-P1-5) the land read is the book's curbs and loops
// ([`book_land`]) where the cells and their frames stood.
#[test]
fn removing_a_piece_of_a_pocketed_road_saves_a_city_that_loads() {
    for setup in [pocketed_arm as fn() -> PocketedRoad, pocketed_middle_road] {
        for index in 0..setup().1.len() {
            let (mut core, pieces) = setup();
            let (case, piece) = pieces[index];
            let before = book_land(&mut core);
            assert!(core.bulldoze_road_edge_for_test(piece), "{case}");
            let live = book_land(&mut core);
            let loaded = book_after_a_save_and_load(&mut core)
                .unwrap_or_else(|err| panic!("{case}: {err}"));
            assert!(loaded == live, "{case}: the loaded land differs");
            assert!(core.undo_action_internal(), "{case}: undo");
            let undone = book_land(&mut core);
            assert_eq!(undone, before, "{case}: undo");
            let loaded = book_after_a_save_and_load(&mut core)
                .unwrap_or_else(|err| panic!("{case}: undo: {err}"));
            assert!(
                loaded == undone,
                "{case}: undo: the loaded land differs"
            );
        }
    }
}
