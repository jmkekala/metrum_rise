// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `placing` that other test modules use too.

use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::core::street_scene::plane;
use crate::nodes::sim::core::tests::test_core;
use crate::nodes::sim::core::tests::road_crosswalks_fixtures::products;
use crate::nodes::sim::core::tests::road_gravel_fixtures::{attributes_of, plain};
use crate::nodes::sim::core::tests::road_over_zoning::preview_fixtures::tool_context;
use crate::nodes::sim::core::tests::road_over_zoning_fixtures::parcel_land_state;
use crate::nodes::sim::core::tests::road_roundabouts_fixtures::graph_state;
use crate::nodes::sim::core::tests::road_turning_circles::node_at;
use crate::simulation::network::roundabouts::{RoundaboutRequest, RoundaboutSite};
use crate::simulation::network::turning_circles::circle_lines;
use godot::prelude::Vector2;

// The state a refused edit and an undone one leave as it was: the graph, the pieces with their
// lanes, the land with its buildings and the money.
pub(super) fn state(core: &mut SimCore) -> (String, String, Vec<String>, u64) {
    let land = parcel_land_state(core);
    (graph_state(core), products(core), land, core.treasury.balance.to_bits())
}

pub(super) fn same_state(core: &mut SimCore, before: &(String, String, Vec<String>, u64), what: &str) {
    let now = state(core);
    assert!(now.0 == before.0, "{what}: the graph\n{}\n{}", now.0, before.0);
    if now.1 != before.1 {
        let mut lines = now.1.lines().zip(before.1.lines()).enumerate();
        let (at, (now, was)) = lines.find(|(_, (now, was))| now != was).unwrap_or_default();
        let from = now.bytes().zip(was.bytes()).take_while(|(a, b)| a == b).count().max(60) - 60;
        let cut = |text: &str| text.chars().skip(from).take(300).collect::<String>();
        panic!("{what}: the pieces and lanes, line {at}:\n{}\n{}", cut(now), cut(was));
    }
    assert_eq!(now.2, before.2, "{what}: the land");
    assert_eq!(f64::from_bits(now.3), f64::from_bits(before.3), "{what}: the money");
}

// Places a circle: `""`, or the refusal's reason. The live preview, the road tool's hover and the
// commit give one verdict; the previews and a refusal change nothing; an accepted one costs what
// the verdict says on one undo record.
pub(super) fn place(core: &mut SimCore, node: u32, diameter_m: f32) -> String {
    let before = state(core);
    let live = core.preview_turning_circle_internal(node, diameter_m);
    let mut context = tool_context(core);
    let hover = (context.road_edit_site().try_turning_circle(node, diameter_m))
        .map(|tried| tried.verdict());
    same_state(core, &before, "a preview changes nothing");
    let undo_records = core.undo_stack.len();
    let applied = core.place_roundabout_internal(RoundaboutRequest {
        site: RoundaboutSite::End(node),
        diameter_m,
    });
    match (live, hover) {
        (Ok(live), Ok(hover)) => {
            assert!(applied, "the preview accepted it: {:?}", core.last_road_rejection);
            assert_eq!((live.cost, &live.rim, &live.walk), (hover.cost, &hover.rim, &hover.walk));
            assert_eq!(live.take.buildings.len(), hover.take.buildings.len());
            assert_eq!(live.rim.first(), live.rim.last(), "a closed outline");
            let built = circle_lines(&core.region_graph, node);
            assert_eq!([live.rim, live.walk], built, "the preview's outline is the built one's");
            assert_eq!(core.undo_stack.len(), undo_records + 1, "one undo record");
            assert!(live.cost > 0.0);
            let charged = f64::from_bits(before.3) - core.treasury.balance;
            let cost = if core.benchmark_mode { 0.0 } else { live.cost };
            assert!((charged - cost).abs() < 1.0e-6, "charged {charged} of {cost}");
            String::new()
        }
        (Err(live), Err(hover)) => {
            assert!(!applied, "the preview refused it: {}", live.reason);
            let committed = core.last_road_rejection.clone().expect("a reason");
            assert_eq!((&live.reason, &live.reason), (&hover.reason, &committed.reason));
            assert_eq!(live.detail, committed.detail);
            same_state(core, &before, &live.reason);
            live.reason
        }
        (live, hover) => panic!("two verdicts: {live:?} and {hover:?}"),
    }
}

// Publishes the last edit as the game does after each: the parcel book's job first, whose late
// end nothing in the pool may wait for.
pub(super) fn publish(core: &mut SimCore) {
    core.adopt_book_and_seal_take();
    core.finalize_network_render_products();
}

// The block on a plane of `gradient`, its side street of the type `side`.
pub(super) fn block_with_a_side_street_of(side: &str, gradient: Vector2) -> (SimCore, u32) {
    let mut core = test_core();
    if gradient != Vector2::ZERO {
        plane(&mut core, gradient);
    }
    core.benchmark_mode = false;
    core.treasury.balance = 1.0e9;
    let paved = attributes_of("builtin:road_2l");
    for points in [
        [(-120.0, 0.0), (120.0, 0.0)],
        [(120.0, 0.0), (120.0, 200.0)],
        [(120.0, 200.0), (-120.0, 200.0)],
        [(-120.0, 200.0), (-120.0, 0.0)],
    ] {
        plain(&mut core, &points, paved);
    }
    plain(&mut core, &[(0.0, 0.0), (0.0, 80.0)], attributes_of(side));
    let node = node_at(&core, (0.0, 80.0));
    (core, node)
}
