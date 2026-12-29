// SPDX-License-Identifier: GPL-3.0-or-later

//! A road edit's undo over the buildings on built parcels it removed or took (`PARCEL-31`,
//! `docs/parcels.md` section 19.25): a street's removal takes the building on a built parcel
//! that fronts that street alone, and its undo gives back the building, its parcel, its yard and
//! its household, the city equal to the one before the removal (round G3's comparison, the
//! yards, the book's hash, the raster's, every hedge module standing and the yard props, round
//! P13x's, with their test pack registered: their plans and their drawn rows; round P13y's
//! gardens: every planting record and authored plant standing).

use super::super::border_fixtures::{Hedges, build, hedges};
use super::super::generated_plot_fixtures::in_pool;
use super::super::save_fixtures::save_and_load;
use super::super::garden_fixtures::{Gardens, gardens};
use super::super::yard_prop_fixtures::{prop_rows, props, with_yard_props};
use crate::simulation::parcels::plot::yard_props::YardPlan;
use super::*;
use crate::nodes::sim::city_tests::parcel_book::fixtures::{
    commit as commit_road_between, edge_between, fill,
};
use crate::simulation::parcels::frontage::LineValue;
use crate::simulation::parcels::land_use::LandUse;

// The yard props: each house's plan and the drawn rows (round P13x; derived, never saved).
type Props = (Vec<(u64, u32, YardPlan)>, Vec<Vec<u32>>);

// The city as the undo must give it back: round R1's parts, every hedge module standing, the
// yard props and the gardens.
fn whole(core: &mut SimCore) -> (Vec<String>, Hedges, Props, Gardens) {
    (city(core), hedges(core), (props(core), prop_rows(core)), gardens(core))
}

// The hedges equal: every yard's record and every module standing, naming the first record or
// module that differs.
fn assert_hedges(a: &Hedges, b: &Hedges, name: &str) {
    let record = (a.0.iter().zip(&b.0)).find(|(x, y)| x != y);
    let module = (a.1.iter().zip(&b.1)).find(|(x, y)| x != y);
    assert!(
        a == b,
        "{name}: the hedges: records {} and {}, first differing {:?}; modules {} and {}, first differing {module:?}",
        a.0.len(),
        b.0.len(),
        record.map(|(x, y)| (x.0, x.1.len(), y.0, y.1.len())),
        a.1.len(),
        b.1.len(),
    );
}

// `text` with the lane ids an entrance names (`foot_lane_fwd: 18`) written as `_`.
fn lanes_masked(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = ["foot_lane_fwd: ", "foot_lane_bkw: ", "car_lane_fwd: ", "car_lane_bkw: "]
        .iter()
        .filter_map(|field| rest.find(field).map(|i| (i, field.len())))
        .min()
    {
        let (head, tail) = rest.split_at(at.0 + at.1);
        out.push_str(head);
        out.push('_');
        rest = tail.trim_start_matches(|c: char| c.is_ascii_digit());
    }
    out.push_str(rest);
    out
}

// What the player has of the house of `handle`: whether it stands, its built parcel in the book,
// its yard's record, its household.
fn holdings(core: &SimCore, _handle: u64, built: u64, key: (u64, u32)) -> [bool; 4] {
    // the house given back has a new handle: it is found by its built parcel
    let index = (core.allocator.parcel_buildings.get(&built))
        .and_then(|&handle| core.allocator.building_handles.resolve(handle));
    [
        index.is_some(),
        core.parcels.built().get(built).is_some(),
        core.vegetation_edits.yard_record(key)[0].is_some(),
        index.is_some_and(|i| core.households.households.iter().any(|h| h.home_building_id == i)),
    ]
}

// The vertex mean, metres, of the free parcel of the block holding `near` whose vertex mean
// lies nearest it: a point inside a parcel of the box split's rectangles.
fn free_parcel_near(core: &mut SimCore, near: [f64; 2]) -> [f64; 2] {
    core.adopt_book_and_seal_take();
    let block = crate::nodes::sim::city_tests::parcel_book::fixtures::block_at(core, near[0] as f32, near[1] as f32);
    let entry = core.parcels.free_block(block).expect("a cut block");
    let o = entry.origin;
    let means = (entry.free_parcels().iter()).map(|p| {
        let n = p.polygon.len() as f64;
        let sum = (p.polygon.iter()).fold([0.0, 0.0], |s, q| [s[0] + q[0] as f64, s[1] + q[1] as f64]);
        [(sum[0] / n + o[0] as f64) / 1000.0, (sum[1] / n + o[1] as f64) / 1000.0]
    });
    means
        .min_by(|a, b| {
            let d = |m: &[f64; 2]| (m[0] - near[0]).hypot(m[1] - near[1]);
            d(a).total_cmp(&d(b))
        })
        .expect("a free parcel")
}

// Registers the yard props' test pack, then builds a house on the free parcel at `at`, settles
// it two days, moves a family in; its handle's bits, its built id and its yard key.
fn lived_in_house(core: &mut SimCore, at: [f64; 2]) -> (u64, u64, (u64, u32)) {
    with_yard_props(core);
    let handle = build(core, HOUSE, at);
    run_days(core, 2);
    let index = index_of(core, handle).expect("the house stands");
    move_in(core, index);
    let b = &core.allocator.buildings[index];
    let LandKind::Built(id) = b.parcel_id.kind() else {
        panic!("a house on a built parcel");
    };
    (handle, id, (b.parcel_id.raw(), b.build_generation))
}

// After an undo: a save and a load give the same yards, hedges and built parcels.
fn saved_and_loaded(core: &mut SimCore, name: &str) {
    let path = std::env::temp_dir().join(format!(
        "metrum-parcel31-{name}-{}-{}.sqlite",
        std::process::id(),
        rayon::current_num_threads()
    ));
    let mut loaded = save_and_load(core, &path);
    std::fs::remove_file(path).unwrap();
    assert!(hedges(core) == hedges(&loaded), "{name}: the hedges after a load");
    // the props planned from the loaded plots, as round P13x's load test reads them
    loaded.adopt_book_and_seal_take();
    loaded.publish_pending_building_site_changes();
    assert!(
        (props(core), prop_rows(core)) == (props(&loaded), prop_rows(&mut loaded)),
        "{name}: the yard props after a load"
    );
    assert_eq!(book_hash(core), book_hash(&mut loaded), "{name}: the book after a load");
    assert!(gardens(core) == gardens(&loaded), "{name}: the gardens after a load");
}

// The street from `a` to `b` bulldozed as the player does, published as a frame does; then
// what the player lost, and the removal's undo giving back the city of `before`.
fn remove_and_undo(
    core: &mut SimCore,
    (a, b): ((f32, f32), (f32, f32)),
    (handle, id, key): (u64, u64, (u64, u32)),
    name: &str,
) -> [bool; 4] {
    let before = whole(core);
    assert_eq!(holdings(core, handle, id, key), [true; 4], "{name}: lived in");
    let street = edge_between(core, a, b);
    assert!(core.bulldoze_road_edge_for_test(street), "{name}: removed");
    core.finalize_network_render_products();
    core.adopt_book_and_seal_take();
    let lost = holdings(core, handle, id, key);
    // (the one street's removal leaves no road to route from)
    if !core.allocator.parcel_buildings.is_empty() {
        assert_attached(core, &format!("{name}: after the removal"));
    }
    assert!(undo(core), "{name}: the removal's undo");
    crate::nodes::sim::city_tests::parcel_book::fixtures::check(core, &format!("{name}: after the undo"));
    let after = whole(core);
    // A removal's undo builds the street's lanes again under new lane ids (today's road undo):
    // the entrances' lanes are compared by their other fields.
    let masked = |parts: &[String]| parts.iter().map(|part| lanes_masked(part)).collect::<Vec<_>>();
    assert_same(&masked(&after.0), &masked(&before.0), &format!("{name}: the removal's undo"));
    assert_hedges(&after.1, &before.1, name);
    eprintln!("PARCEL31 {name}: yard props {:?} rows {}", before.2.0, before.2.1.len());
    assert!(after.2 == before.2, "{name}: the yard props");
    eprintln!("PARCEL31 {name}: gardens {} records, {} plants", before.3.0.len(), before.3.1.len());
    assert!(after.3 == before.3, "{name}: the gardens");
    assert_eq!(holdings(core, handle, id, key), [true; 4], "{name}: given back");
    assert_attached(core, &format!("{name}: after the undo"));
    saved_and_loaded(core, name);
    lost
}

/// The smallest case: one street, its south side zoned for houses, one house on it. The
/// street's removal takes the house (it fronts no road left); the undo gives back the city of
/// before: the house where it stood, its parcel under its id and polygon, its yard, its
/// household.
#[test]
fn a_streets_removal_and_its_undo_give_back_the_house_on_a_parcel_of_that_street_alone() {
    let one = in_pool(1, one_street);
    assert_eq!(in_pool(8, one_street), one, "one worker or eight");
}

fn one_street() -> Vec<String> {
    let mut core = SimCore {
        treasury: crate::simulation::economy::city_books::CityTreasury::new(1.0e9),
        ..SimCore::new(crate::simulation::core::config::WorldConfig::new(
            1024.0, 1024.0, 40.0, 10.0,
        ))
    };
    core.benchmark_mode = false;
    core.precompute_road_mesh_data();
    commit_road_between(&mut core, (-100.0, 0.0), (100.0, 0.0));
    core.adopt_book_and_seal_take();
    crate::nodes::sim::city_tests::parcel_slot::fixtures::install_stock(&mut core);
    fill(&mut core, LineValue::Land(LandUse::ResidentialLow), 0.0, -20.0);
    core.adopt_book_and_seal_take();
    let at = free_parcel_near(&mut core, [0.0, -20.0]);
    let house = lived_in_house(&mut core, at);
    let lost = remove_and_undo(&mut core, ((-100.0, 0.0), (100.0, 0.0)), house, "one street");
    eprintln!("PARCEL31 one street: after the removal [standing, parcel, yard, household] {lost:?}");
    assert_eq!(lost, [false; 4], "the removal takes the house");
    city(&mut core)
}

/// The same in a block: the painted large land west of the grid town, a house on its parcel
/// nearest (-160, -100), which fronts the west street alone, its side lines other parcels, no
/// other road within the attachment's reach. The west street's removal beside it takes it; the
/// undo gives back the city of before.
#[test]
fn a_streets_removal_and_its_undo_give_back_a_house_in_a_block_on_that_street_alone() {
    let one = in_pool(1, in_a_block);
    assert_eq!(in_pool(8, in_a_block), one, "one worker or eight");
}

fn in_a_block() -> Vec<String> {
    let mut core = painted_town();
    let at = free_parcel_near(&mut core, [-160.0, -100.0]);
    let house = lived_in_house(&mut core, at);
    let lost = remove_and_undo(&mut core, ((-150.0, -150.0), (-150.0, -50.0)), house, "a block");
    eprintln!("PARCEL31 a block: after the removal [standing, parcel, yard, household] {lost:?}");
    assert_eq!(lost, [false; 4], "the removal takes the house");
    city(&mut core)
}

/// A stroke's undo gives back the yard of a house it took: the house on the grid town's house
/// block parcel nearest (-120, -93), which fronts the west street; a stub from the west street
/// covers it. Before `PARCEL-31` the undo laid its border on the stub's blocks, where its
/// frontage edge, which the stub's mouth crosses, is no street edge, and no frontage change laid
/// it again on the restored roads (171 modules where 161 stood). The undo gives back the city of
/// before, its yard and every hedge module included.
#[test]
fn a_strokes_undo_gives_back_the_yard_of_the_house_it_took() {
    let one = in_pool(1, stroke_and_undo);
    assert_eq!(in_pool(8, stroke_and_undo), one, "one worker or eight");
}

fn stroke_and_undo() -> Vec<String> {
    let mut core = painted_town();
    let at = free_parcel_near(&mut core, [-120.0, -93.0]);
    let (first, id, key) = lived_in_house(&mut core, at);
    let before = whole(&mut core);
    assert_eq!(holdings(&core, first, id, key), [true; 4], "lived in");
    let (x, z) = (at[0] as f32, at[1] as f32);
    let stub = stroke(&core, &[(-150.0, z), (x - 5.0, z)]);
    assert_eq!(commit(&mut core, &stub), "", "the stub");
    assert_eq!(
        holdings(&core, first, id, key),
        [false; 4],
        "the stub takes the house"
    );
    assert!(undo(&mut core), "the stub's undo");
    crate::nodes::sim::city_tests::parcel_book::fixtures::check(&mut core, "after the stub's undo");
    let after = whole(&mut core);
    eprintln!(
        "PARCEL31 stroke: yard after the undo {:?} modules, before {}",
        core.vegetation_edits.yard_record(key)[0].map(|laid| laid.len()),
        before.1.1.len()
    );
    assert_same(&after.0, &before.0, "the stub's undo");
    assert_hedges(&after.1, &before.1, "the stub's undo");
    eprintln!("PARCEL31 stroke: yard props {:?} rows {}", before.2.0, before.2.1.len());
    assert!(after.2 == before.2, "the stub's undo: the yard props");
    assert_eq!(holdings(&core, first, id, key), [true; 4], "given back");
    assert_attached(&mut core, "after the stub's undo");
    saved_and_loaded(&mut core, "stroke");
    city(&mut core)
}
