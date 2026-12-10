// SPDX-License-Identifier: GPL-3.0-or-later

//! A road edit's undo over the buildings on built parcels it took (`PARCEL-31`,
//! `docs/parcels.md` section 19.25): the undo gives back the building, its parcel, its yard and
//! its household, the city equal to the one before the edit (round G3's comparison, the yards,
//! the book's hash, the raster's and every hedge module standing).

use super::super::border_cases::{Hedges, build, hedges};
use super::super::generated_plot_cases::in_pool;
use super::super::save_cases::save_and_load;
use super::*;

// The city as the undo must give it back: round R1's parts and every hedge module standing.
fn whole(core: &mut SimCore) -> (Vec<String>, Hedges) {
    (city(core), hedges(core))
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
    core.adopt_pending_cell_lots();
    let block = crate::simulation::parcels::book::tests::block_at(core, near[0] as f32, near[1] as f32);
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

// Builds a house on the free parcel at `at`, settles it two days, moves a family in; its
// handle's bits, its built id and its yard key.
fn lived_in_house(core: &mut SimCore, at: [f64; 2]) -> (u64, u64, (u64, u32)) {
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
    assert_eq!(book_hash(core), book_hash(&mut loaded), "{name}: the book after a load");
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
    crate::simulation::parcels::book::tests::check(&mut core, "after the stub's undo");
    let after = whole(&mut core);
    eprintln!(
        "PARCEL31 stroke: yard after the undo {:?} modules, before {}",
        core.vegetation_edits.yard_record(key)[0].map(|laid| laid.len()),
        before.1.1.len()
    );
    assert_same(&after.0, &before.0, "the stub's undo");
    assert_hedges(&after.1, &before.1, "the stub's undo");
    assert_eq!(holdings(&core, first, id, key), [true; 4], "given back");
    assert_attached(&mut core, "after the stub's undo");
    saved_and_loaded(&mut core, "stroke");
    city(&mut core)
}
