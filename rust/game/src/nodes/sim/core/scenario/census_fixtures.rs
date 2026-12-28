// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `census_cases` that other test modules use too.

use crate::nodes::sim::core::frame::FRAME_DT_S;
use crate::nodes::sim::core::scenario::GrowthScenario;
use crate::nodes::sim::core::state::SimCore;
use crate::simulation::economy::hiring::JobFunding;

// A town busy with homes, businesses and freight on the road.
pub(super) fn busy_town() -> GrowthScenario {
    busy(GrowthScenario::starter_town())
}

// `scenario` run until it is busy with homes, businesses and freight on the road.
fn busy(mut scenario: GrowthScenario) -> GrowthScenario {
    scenario.run_days(8);
    let in_transit = |core: &SimCore| {
        core.logistics
            .shipments
            .iter()
            .any(|shipment| shipment.status.reserves_cargo())
    };
    let end = scenario.day() + 2;
    while !in_transit(&scenario.core) && scenario.day() < end {
        scenario.core.step_frame(FRAME_DT_S);
    }
    let core = &scenario.core;
    assert!(core.allocator.buildings.len() > 10 && core.households.households.len() > 10);
    assert!(in_transit(core));
    scenario
}

// The census's outputs and books, bit for bit.
pub(super) fn assert_same_census(left: &JobFunding, right: &JobFunding, label: &str) {
    left.assert_same_operations_for_test(right);
    assert_eq!(left.service_capacities, right.service_capacities, "{label}");
    assert_eq!(left.freight_capital, right.freight_capital, "{label}");
    assert_eq!(
        left.census_book_fingerprints_for_test(),
        right.census_book_fingerprints_for_test(),
        "{label}"
    );
}

// Whether the planning slots and the permit epoch lend the published census's books at the
// clock's minute, as `has_current_input_supply` decides it (`SIM-02-I`): books valid for the
// live city's key, priced for the hour's freight phase and quoted for its connected borders.
pub(super) fn published_books_lent(core: &SimCore) -> bool {
    let mut borders = Vec::new();
    crate::simulation::economy::logistics::collect_connected_border_nodes(
        &core.region_graph,
        &mut borders,
    );
    core.households.job_funding.has_current_input_supply(
        core.households.census_key(&core.transit_network),
        &borders,
        crate::simulation::economy::logistics::freight_price_phase(
            core.demand.runtime_tuning(),
            core.time.minute_of_day,
        ),
    )
}

// The census the hour's first slot published, which the hour's later planning slots, permit
// epoch, workforce reset and project reservations read (`SIM-02-I`): a game loaded before the
// hour's actions slot lends its books exactly when the saved game does, and lent books are the
// same books, funded jobs and activity, with the same buildings seen complete. Books not lent
// are read by nobody before the next publication replaces them.
pub(super) fn assert_same_published_census(source: &SimCore, loaded: &SimCore) {
    let lent = published_books_lent(source);
    assert_eq!(
        lent,
        published_books_lent(loaded),
        "published census validity"
    );
    if lent {
        let (a, b) = (
            &source.households.job_funding,
            &loaded.households.job_funding,
        );
        assert_same_census(a, b, "published census");
        // One word past the buildings covers every bit either census set.
        let rows = source
            .allocator
            .buildings
            .len()
            .max(loaded.allocator.buildings.len())
            + 64;
        assert!(
            (0..rows).all(|index| a.saw_operating(index) == b.saw_operating(index)),
            "the published census saw the same buildings complete"
        );
    }
}
