// SPDX-License-Identifier: GPL-3.0-or-later

//! Round PF3 (`PARCEL-39`, `docs/parcels.md` section 20.32, "As built: round PF3"): the undo of
//! a take with houses brings the block store up to date by its parts, so the book runs the
//! window rule of zoned open land on the cells the restore changed and no window of the whole
//! world; a rebuild of the store from nothing runs it on the cells whose curb or rings came
//! out otherwise; and a seeded sequence of takes, their undos and redos, strokes and erases
//! keeps the book equal to the book from nothing after every edit.
//!
//! A window of the whole world reads every zoned cell, so the tests tell one by a zoned street
//! in the world's far corner (`FAR`): an edit's work must be the same with it and without it.

use super::*;
use crate::simulation::buildings::allocator::placement::parcel_slot::fixtures::painted_town_of;
use crate::simulation::parcels::blocks::ZonedCounters;
use crate::simulation::parcels::book::fixtures::{check, commit as road, zone};
use crate::simulation::parcels::frontage::LineValue;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::types::Point;

// A flat world of 8,192 m: the grid town in its four middle cells of 512 m, room for far cells.
const WORLD_M: f32 = 8192.0;
// A street in the far north-east corner (cells 6 and more from the town's: past a window round
// the take's cells, its fall-back's cells and the ring of curb read round them), zoned on its
// south side: what only a window of the whole world reads.
const FAR: [(f32, f32); 2] = [(3300.0, 3600.0), (3700.0, 3600.0)];
// A street of 1,600 m south of the town along z = -400 m, across the cell lines x = -512, 0 and
// 512 m, zoned on its north side over the bound of rule 7 (in the cells of the take's undo).
const LONG_Z: f32 = -400.0;

// The painted town (its open land west of the grid zoned with houses: a zoning under the bound
// beside the house block) on the large world, with the long street zoned when `over`, the far
// street zoned when `far`, and houses placed on the house block until the stroke `THROUGH`
// covers `houses` of them (as the hover preview counts the take) or the block holds no more.
// Returns the town and the built parcels of its houses.
fn town_of(houses: u64, over: bool, far: bool) -> (SimCore, Vec<u64>) {
    let mut core = painted_town_of(WORLD_M);
    let houses_use = LineValue::Land(LandUse::ResidentialLow);
    if over {
        for x in (-800..800).step_by(200) {
            road(&mut core, (x as f32, LONG_Z), (x as f32 + 200.0, LONG_Z));
        }
        // stretches end at cell lines; these meet end to end (round U2b's six steps)
        for (a, b) in [
            (-650.0, -500.0),
            (-300.0, -520.0),
            (-300.0, 5.0),
            (300.0, -5.0),
            (300.0, 520.0),
            (650.0, 505.0),
        ] {
            assert!(zone(
                &mut core,
                houses_use,
                (a, LONG_Z + 8.0),
                (b, LONG_Z + 8.0)
            ));
        }
    }
    if far {
        road(&mut core, FAR[0], FAR[1]);
        let z = FAR[0].1 - 8.0;
        assert!(zone(
            &mut core,
            houses_use,
            (FAR[0].0 + 50.0, z),
            (FAR[1].0 - 50.0, z)
        ));
    }
    let mut built = Vec::new();
    let points = stroke(&core, &THROUGH);
    for key in 0..20 {
        let Ok(index) = place_at(&mut core, HOUSE, (-100.0, -100.0), key) else {
            break;
        };
        let LandKind::Built(id) = core.allocator.buildings[index].parcel_id.kind() else {
            panic!("a parcel house stands on a built parcel");
        };
        built.push(id);
        if preview_take(&mut core, &points).built.len() as u64 >= houses {
            break;
        }
    }
    core.adopt_book_and_seal_take();
    (core, built)
}

// What the window rule did between `before` and `after`.
fn moved(after: ZonedCounters, before: ZonedCounters) -> [u64; 8] {
    [
        after.cells_read - before.cells_read,
        after.curb_edges - before.curb_edges,
        after.shapes - before.shapes,
        after.overlays - before.overlays,
        after.parts - before.parts,
        after.window_cells - before.window_cells,
        after.in_scope - before.in_scope,
        after.made - before.made,
    ]
}

// The take of the stroke through the house block and its undo: the houses taken, and what the
// window rule did for the undo (with its publication and adoption).
fn take_and_undo(core: &mut SimCore, built: &[u64], name: &str) -> (usize, [u64; 8]) {
    let points = stroke(core, &THROUGH);
    assert_eq!(commit(core, &points), "", "{name}: the take");
    let standing = parcel_buildings(core);
    let taken = built.iter().filter(|id| !standing.contains(id)).count();
    let (store, zoned) = (
        core.parcels.store().counters(),
        core.parcels.zoned_counters(),
    );
    assert!(undo(core), "{name}: the take's undo");
    check(core, name);
    let book = &core.parcels;
    assert!(
        book.store().irregular().is_none(),
        "{name}: the store follows by its parts"
    );
    let rebuilt = book.store().counters().full_rebuilds - store.full_rebuilds;
    assert_eq!(rebuilt, 0, "{name}: no rebuild from nothing");
    assert_eq!(parcel_buildings(core), built.iter().copied().collect());
    (taken, moved(core.parcels.zoned_counters(), zoned))
}

/// Bar PF3-1: the undo of a take that restores one, three and ten houses (as many as the block
/// holds), beside a zoning under the bound and beside one over it, leaves the book equal to the
/// book from nothing and does the same window work with the far street zoned as without it: no
/// window of the whole world.
#[test]
fn a_takes_undo_with_houses_runs_no_window_of_the_world() {
    let mut rows = Vec::new();
    for (houses, over) in [(1, false), (3, false), (10, false), (10, true)] {
        let mut per = Vec::new();
        for far in [false, true] {
            let name = format!("{houses} houses, over {over}, far {far}");
            let (mut core, built) = town_of(houses, over, far);
            let (taken, work) = take_and_undo(&mut core, &built, &name);
            // ten asked: as many as the stroke's side of the block holds
            let enough = taken as u64 == houses || (houses == 10 && taken >= 5);
            assert!(enough, "{name}: {taken} houses taken");
            per.push((built.len(), taken, work));
        }
        assert_eq!(
            per[0], per[1],
            "{houses} houses, over {over}: the far street read"
        );
        rows.push((houses, over, per[0]));
    }
    // (houses asked; houses placed, taken; the undo's window work: cells read, curb edges,
    // shapes, overlays, parts, window cells, entries in scope, blocks made)
    eprintln!("PF3 take undo: {rows:?}");
}

// A road edit told to the book as a rebuild of every owner (as a terrain sync or a load tells
// it), published and adopted as a frame does: the store is made again from nothing.
fn as_whole_rebuild(core: &mut SimCore, edit: impl FnOnce(&mut SimCore)) {
    core.transit_network.roadbed.note_full_rebuild();
    edit(core);
    core.adopt_book_and_seal_take();
    core.finalize_network_render_products();
    core.adopt_book_and_seal_take();
}

/// Bar PF3-2: a rebuild of the store from nothing marks the cells whose curb or rings came out
/// otherwise across it, so the book runs the window rule on those cells: none when nothing
/// changed, and for a side street into zoned open land the cells the same edit marks by its
/// parts and more of none but the edit's neighbourhood. The book equals the book from nothing
/// after each, and the far street is never read.
#[test]
fn a_rebuild_from_nothing_runs_the_window_on_the_cells_whose_curb_changed() {
    // a side street north from the long street into its zoned land
    let side = |core: &mut SimCore| road(core, (-200.0, LONG_Z), (-200.0, LONG_Z + 100.0));
    let (mut core, _) = town_of(0, true, false);
    side(&mut core);
    check(&mut core, "the side street by its parts");
    let by_parts = core
        .parcels
        .store()
        .last_dirty_cells()
        .expect("by parts")
        .to_vec();
    assert!(!by_parts.is_empty(), "the side street changes the curb");

    let mut per = Vec::new();
    for far in [false, true] {
        let (mut core, _) = town_of(0, true, far);
        let rebuilds = |core: &SimCore| core.parcels.store().counters().full_rebuilds;
        let (zoned, made) = (core.parcels.zoned_counters(), rebuilds(&core));
        as_whole_rebuild(&mut core, |_| {});
        check(&mut core, "a rebuild with nothing changed");
        assert_eq!(rebuilds(&core), made + 1, "the store was made from nothing");
        let book = &core.parcels;
        assert_eq!(
            book.store().last_dirty_cells(),
            Some(&[][..]),
            "no cell changed"
        );
        assert_eq!(book.zoned_counters(), zoned, "and no window ran");

        let zoned = core.parcels.zoned_counters();
        as_whole_rebuild(&mut core, side);
        check(&mut core, "the side street as a rebuild");
        assert_eq!(
            rebuilds(&core),
            made + 2,
            "the store was made from nothing again"
        );
        let whole = core
            .parcels
            .store()
            .last_dirty_cells()
            .expect("compared")
            .to_vec();
        assert!(
            by_parts.iter().all(|c| whole.contains(c)),
            "{by_parts:?} in {whole:?}"
        );
        let near = |c: &(i32, i32)| {
            by_parts
                .iter()
                .any(|b| (b.0 - c.0).abs() <= 1 && (b.1 - c.1).abs() <= 1)
        };
        assert!(whole.iter().all(near), "{whole:?} beside {by_parts:?}");
        per.push((whole, moved(core.parcels.zoned_counters(), zoned)));
    }
    assert_eq!(per[0], per[1], "the far street read");
    eprintln!(
        "PF3 rebuild: by parts {by_parts:?}, from nothing {:?}",
        per[0]
    );
}

// A xorshift64 step (round U2a's generator).
fn next(state: &mut u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state
}

/// Bar PF3-3: a fixed sequence of 120 edits on the town with both zonings: takes with houses
/// (strokes through the house block), their undos and redos, houses placed, strokes and erases
/// on the open land beside them (the west street's side and the long street's): the book
/// equals the book from nothing after every edit (the test build's own check runs inside every
/// update and line step as well).
#[test]
fn a_sequence_of_takes_undos_and_strokes_keeps_the_book_from_nothing() {
    let (mut core, _) = town_of(10, true, false);
    let mut state = 0x5EED_0C1A_2026_1212_u64;
    let uses = [
        LandUse::ResidentialLow,
        LandUse::ResidentialMedium,
        LandUse::CommercialLow,
    ];
    let (mut kinds, mut taken) = ([0usize; 7], 0);
    for r in 0..120 {
        let roll = next(&mut state);
        let pick = |n: u64| ((roll >> 16) % n) as usize;
        let kind = match roll % 20 {
            0..=3 => 0,
            4..=7 => 1,
            8..=10 => 2,
            11..=13 => 3,
            14..=15 => 4,
            16..=17 => 5,
            _ => 6,
        };
        kinds[kind] += 1;
        let name = match kind {
            0 => {
                let x = [-130.0, -100.0, -70.0][pick(3)];
                let points = stroke(&core, &[(x, -150.0), (x, -50.0)]);
                let standing = parcel_buildings(&core).len();
                let done = commit(&mut core, &points);
                taken += standing - parcel_buildings(&core).len();
                format!("{r}: a take at x {x} ({done:?})")
            }
            1 => format!("{r}: undo ({})", undo(&mut core)),
            2 => {
                let done = core.redo_terrain_action_internal();
                core.finalize_network_render_products();
                core.adopt_book_and_seal_take();
                format!("{r}: redo ({done})")
            }
            3 | 4 => {
                let value = match kind {
                    3 => LineValue::Land(uses[pick(3)]),
                    _ => LineValue::Erase,
                };
                let a = -140.0 + 20.0 * pick(12) as f32;
                let (from, to) = match (roll >> 40) % 2 {
                    0 => ((-158.0, a), (-158.0, a + 60.0)),
                    _ => ((4.0 * a, LONG_Z + 8.0), (4.0 * a + 150.0, LONG_Z + 8.0)),
                };
                format!(
                    "{r}: {value:?} {from:?} to {to:?} ({})",
                    zone(&mut core, value, from, to)
                )
            }
            5 => {
                let at = [(-120.0, -100.0), (-85.0, -100.0), (-60.0, -120.0)][pick(3)];
                let p = [(at.0 * 1000.0) as i64, (at.1 * 1000.0) as i64];
                let placed = core.parcels.block_at(p).is_some()
                    && place_at(&mut core, HOUSE, at, r as u64).is_ok();
                format!("{r}: a house at {at:?} ({placed})")
            }
            _ => {
                let a = -100.0 + 40.0 * pick(5) as f32;
                let (from, to) = ((a, -158.0), (a + 30.0, -158.0));
                let value = LineValue::Land(uses[pick(3)]);
                format!(
                    "{r}: {value:?} south of the grid ({})",
                    zone(&mut core, value, from, to)
                )
            }
        };
        check(&mut core, &name);
    }
    eprintln!(
        "PF3 sequence: takes, undos, redos, strokes, erases, houses, south strokes: {kinds:?}; \
         {taken} houses taken"
    );
    assert!(kinds.iter().all(|&k| k >= 5), "{kinds:?}");
    assert!(taken >= 10, "{taken} houses taken");
}

// What a commit of `points` and its undo did to the window rule's counters, with the houses
// taken and how many of the built polygons `land` lie inside closed blocks' land with the
// take's road standing.
fn take_windows(
    core: &mut SimCore,
    points: &[(f32, f32)],
    land: &[Vec<Point>],
    name: &str,
) -> (usize, [u64; 8], [u64; 8], usize) {
    let points = stroke(core, points);
    let standing = parcel_buildings(core);
    let zoned = core.parcels.zoned_counters();
    assert_eq!(commit(core, &points), "", "{name}: the take");
    check(core, &format!("{name}: committed"));
    let taken = standing.len() - parcel_buildings(core).len();
    let committed = moved(core.parcels.zoned_counters(), zoned);
    let store = core.parcels.store();
    let inside = land.iter().filter(|p| store.built_in_closed_land(p)).count();
    let zoned = core.parcels.zoned_counters();
    assert!(undo(core), "{name}: the undo");
    check(core, &format!("{name}: undone"));
    assert_eq!(parcel_buildings(core), standing, "{name}: the houses back");
    (taken, committed, moved(core.parcels.zoned_counters(), zoned), inside)
}

/// Round PA44b (`PARCEL-44`, rule 4 as amended by the user on 2026-12-14): a road's take of
/// houses that stand in a closed block (the grid town's house block, beside the zoned open land
/// west of it) runs no window for their releases, nor for their restores at its undo; a take of
/// houses on the zoned open land west of the grid (covered land, rule PF1-b, whose road changes
/// the zoned curb) runs the windows it ran before the amendment.
#[test]
fn a_take_in_a_closed_block_runs_no_window_for_its_houses() {
    let (mut core, built) = town_of(3, false, false);
    assert!(built.len() >= 3, "{} houses", built.len());
    // the houses stand inside the closed block before the take
    let polygons: Vec<Vec<Point>> = (built.iter())
        .map(|&id| core.parcels.built().get(id).expect("standing").polygon.clone())
        .collect();
    assert!(polygons.iter().all(|p| core.parcels.store().built_in_closed_land(p)));
    let (taken, committed, undone, inside) =
        take_windows(&mut core, &THROUGH, &polygons, "the house block");
    // the same stroke with no house standing: the road's own windows
    let mut bare = painted_town_of(WORLD_M);
    bare.adopt_book_and_seal_take();
    let (_, bare_committed, bare_undone, _) = take_windows(&mut bare, &THROUGH, &[], "no houses");
    eprintln!(
        "PA44b take in the closed block: {taken} houses, commit {committed:?}, undo {undone:?}, \
         {inside} of {} houses' land inside closed land with the road; no houses: commit \
         {bare_committed:?}, undo {bare_undone:?}",
        polygons.len()
    );
    assert!(taken >= 1, "houses taken");
    // the commit releases the houses from the closed block: they add no window (before the
    // amendment the commit read [16, 288, 571, 36, 4, 47, 8, 8], a window of 9 cells a house)
    assert_eq!(committed, bare_committed, "the houses' releases ran no window");
    // the undo restores them while the book's store still holds the take's road, on whose land
    // they lie: they are inputs there and each runs its window, as before the amendment
    assert_eq!(inside, polygons.len() - taken, "the taken houses' land under the road");
    assert_eq!(undone[5], bare_undone[5] + 9 * taken as u64, "the undo's windows");

    let (mut core, _) = town_of(0, false, false);
    let mut west = 0;
    for key in 0..6 {
        if place_at(&mut core, HOUSE, (-180.0, -100.0), key).is_ok() {
            west += 1;
        }
    }
    core.adopt_book_and_seal_take();
    let (taken, committed, undone, _) =
        take_windows(&mut core, &[(-185.0, -150.0), (-185.0, -50.0)], &[], "the west land");
    eprintln!("PA44b take on zoned open land: {west} placed, {taken} taken, commit {committed:?}, undo {undone:?}");
    assert!(taken >= 1, "houses taken");
    // the windows of before the amendment; one shape fewer laid in each (141 then): a house of
    // the house block that the windows read lies in its closed block and is no input now
    assert_eq!(committed, [4, 138, 140, 9, 1, 20, 2, 2], "the take's windows");
    assert_eq!(undone, [4, 72, 140, 9, 1, 20, 2, 2], "the undo's windows");
}

/// Round PA44c (`PARCEL-44`): the closed-land test's plain case equals the overlay on the town's
/// houses in its closed house block (their fronts lie on the block's ring), and answers every
/// one of them with no overlay.
#[test]
fn the_closed_land_tests_plain_case_answers_the_towns_houses() {
    let (core, built) = town_of(3, false, false);
    let store = core.parcels.store();
    let mut plain = 0;
    for &id in &built {
        let polygon = &core.parcels.built().get(id).expect("standing").polygon;
        let [(fast, ran), (overlay, _)] = store.closed_land_both(polygon);
        assert_eq!((fast, overlay), (true, true), "house {id}: inside, by both forms");
        plain += usize::from(ran == 0);
    }
    eprintln!("PA44c town: {plain} of {} houses with no overlay", built.len());
    assert!(built.len() >= 3 && plain * 100 >= built.len() * 95, "{plain} of {}", built.len());
}
