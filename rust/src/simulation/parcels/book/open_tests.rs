// SPDX-License-Identifier: GPL-3.0-or-later

//! The book's zoned blocks of open land through the game's own paths (`PARCEL-39` round U2b,
//! `docs/parcels.md` section 20.32, "As built: round U2b", bar U2b-2): after every edit of a
//! seeded sequence (line steps under and over the bound, their undo and redo, road commits
//! through zoned land and their undo, built parcels placed, released and put back) the open
//! entries equal the window rule from nothing and the cache equals cuts from nothing; the book
//! is the same whatever the order of the lines, the worker count, or a save and load.

use super::free::FreeBlock;
use super::tests::{check, commit, try_commit};
use super::*;
use crate::nodes::sim::core::{CityTreasury, SimCore};
use crate::simulation::core::config::WorldConfig;
use crate::simulation::parcels::blocks::ZonedBlocks;
use crate::simulation::parcels::frontage::LineValue;

// The main street of the open town: along z = 100 m from x = -800 to 800 m, across the world
// cell lines x = -512, 0 and 512 m.
const STREET_Z: f32 = 100.0;
// A place on the street's north and south land, 8 m from its centre line.
const NORTH_Z: f32 = STREET_Z + 8.0;
const SOUTH_Z: f32 = STREET_Z - 8.0;

/// The game's core on a flat world of 2,048 m (cell lines at -1,024, -512, 0, 512 and 1,024 m)
/// with one street of 1,600 m along z = 100 m, committed in pieces of 200 m, and a side street
/// north from it at x = 100 m: all of it open land, no closed block.
pub(crate) fn open_town() -> SimCore {
    let mut core = SimCore {
        treasury: CityTreasury::new(1.0e9),
        ..SimCore::new(WorldConfig::new(2048.0, 2048.0, 40.0, 10.0))
    };
    core.benchmark_mode = false;
    core.precompute_road_mesh_data();
    for x in (-800..800).step_by(200) {
        commit(&mut core, (x as f32, STREET_Z), (x as f32 + 200.0, STREET_Z));
    }
    commit(&mut core, (100.0, STREET_Z), (100.0, STREET_Z + 200.0));
    core.adopt_pending_cell_lots();
    core
}

// One line step through the game's path (`SimCore::zone_stretch`): the stretch of the street
// side nearest `from`, from `from`'s place on it to `to`'s. False when nothing was zoned.
fn zone(core: &mut SimCore, value: LineValue, from: (f32, f32), to: (f32, f32)) -> bool {
    super::tests::zone(core, value, from, to)
}

/// The south side of the main street zoned from x = -650 to 650 m in six steps that meet end to
/// end (a stretch whose far point lies past a cell line ends where its large land's side ends,
/// on the line): one zoning of 1,300 m, over the bound of rule 7.
pub(crate) fn zone_over_the_bound(core: &mut SimCore, value: LineValue) {
    for (a, b) in [
        (-650.0, -500.0),
        (-300.0, -520.0),
        (-300.0, 5.0),
        (300.0, -5.0),
        (300.0, 520.0),
        (650.0, 505.0),
    ] {
        assert!(zone(core, value, (a, SOUTH_Z), (b, SOUTH_Z)), "{a} to {b}");
    }
}

// A built parcel on the first zoned free parcel of the block that can hold parcels at
// `(x, z)`, as a placement records it. `None` where no zoned free parcel lies.
fn build_at(core: &mut SimCore, x: f32, z: f32) -> Option<u64> {
    core.adopt_pending_cell_lots();
    let at = [(x * 1000.0) as i64, (z * 1000.0) as i64];
    let book = &mut core.parcels;
    let (key, _) = book.block_at(at)?;
    let entry = book.free_block(key)?;
    let i = (0..entry.cut.free as usize).find(|&i| entry.cut.land_use[i].is_some())?;
    let (polygon, land_use) = (entry.cut.parcels[i].polygon.clone(), entry.cut.land_use[i]?);
    let polygon = book.to_world(key, &polygon)?;
    let build_generation = book.built().releases(key);
    Some(book.add_built(BuiltRecord {
        polygon,
        land_use,
        build_generation,
    }))
}

// A small seeded generator (a linear congruential step): the sequence is fixed by its seed.
struct Seeded(u64);

impl Seeded {
    fn next(&mut self, n: u64) -> u64 {
        self.0 = (self.0.wrapping_mul(6_364_136_223_846_793_005)).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % n
    }
}

// What the sequence keeps between steps.
#[derive(Default)]
struct Kept {
    built: Vec<u64>,
    released: Vec<(u64, BuiltRecord)>,
    // a side street drawn by the last step, to undo
    drawn: bool,
}

// One step of the seeded sequence; returns its name.
fn step(core: &mut SimCore, rng: &mut Seeded, kept: &mut Kept) -> String {
    let uses = LandUse::ALL;
    let x = -700.0 + rng.next(1400) as f32;
    let z = if rng.next(2) == 0 { NORTH_Z } else { SOUTH_Z };
    if std::mem::take(&mut kept.drawn) {
        let done = core.undo_action_internal();
        core.finalize_network_render_products();
        return format!("the side street undone ({done})");
    }
    match rng.next(9) {
        0..=2 => {
            let value = LineValue::Land(uses[rng.next(uses.len() as u64) as usize]);
            let length = 30.0 + rng.next(220) as f32;
            let done = zone(core, value, (x, z), (x + length, z));
            format!("{value:?} from {x} along {length} at z {z} ({done})")
        }
        3 => {
            let done = zone(core, LineValue::Erase, (x, z), (x + 40.0, z));
            format!("erase from {x} at z {z} ({done})")
        }
        4 => format!("undo ({})", core.undo_action_internal()),
        5 => format!("redo ({})", core.redo_terrain_action_internal()),
        6 => {
            // a side street through the zoned land, undone by the next step
            let far = if z > STREET_Z { STREET_Z + 120.0 } else { STREET_Z - 120.0 };
            let refused = try_commit(core, (x, STREET_Z), (x, far));
            kept.drawn = refused.is_none();
            format!("a side street at {x} to z {far} (refused: {refused:?})")
        }
        7 => {
            let id = build_at(core, x, z);
            kept.built.extend(id);
            format!("a built parcel at {x} ({id:?})")
        }
        _ => {
            core.adopt_pending_cell_lots();
            if rng.next(2) == 0 && !kept.built.is_empty() {
                let id = kept.built.remove(0);
                let record = core.parcels.release_built(id).expect("a built parcel stands");
                kept.released.push((id, record));
                format!("built parcel {id} released")
            } else if let Some((id, record)) = kept.released.pop() {
                core.parcels.restore_built(id, record, None, None);
                kept.built.push(id);
                format!("built parcel {id} put back")
            } else {
                "nothing to release".to_owned()
            }
        }
    }
}

// The book's state compared bit for bit: the open blocks (blocks, parted keys, defects) and
// every entry of the cache.
fn state(core: &mut SimCore) -> (ZonedBlocks, BTreeMap<u64, FreeBlock>) {
    core.adopt_pending_cell_lots();
    let book = &core.parcels;
    (book.open_blocks().zoned(), book.contents().free.blocks().clone())
}

// Runs `steps` steps of the seeded sequence on the open town after a zoning over the bound,
// checking the book after every one (`check`: the open entries against the window rule from
// nothing, the cache against cuts from nothing; debug test builds check inside every update
// too). Returns the state at the end.
fn run_sequence(steps: usize, seed: u64) -> (ZonedBlocks, BTreeMap<u64, FreeBlock>) {
    let mut core = open_town();
    zone_over_the_bound(&mut core, LineValue::Land(LandUse::ResidentialLow));
    check(&mut core, "over the bound");
    assert!(
        !core.parcels.open_blocks().zoned().parted.is_empty(),
        "the zoning over the bound is parted"
    );
    let (mut rng, mut kept) = (Seeded(seed), Kept::default());
    for r in 0..steps {
        let name = step(&mut core, &mut rng, &mut kept);
        check(&mut core, &format!("{r}: {name}"));
    }
    state(&mut core)
}

/// U2b-2: a seeded sequence of edits through the game's paths keeps the open entries and the
/// cache equal to the book from nothing after every edit, with zonings under and over the
/// bound; on one worker and on eight the book ends the same bit for bit.
#[test]
fn a_seeded_sequence_keeps_the_open_book_from_nothing_on_one_and_eight_workers() {
    let on = |workers: usize| {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(workers)
            .build()
            .expect("a worker pool");
        pool.install(|| run_sequence(80, 7))
    };
    let (one, eight) = (on(1), on(8));
    assert!(!one.0.blocks.is_empty() && !one.1.is_empty());
    assert!(one == eight, "one worker and eight give the same book");
}

/// U2b-2, determinism: the same lines written in any order give the same open blocks and the
/// same cut entries (the lines' ids aside); the book saved and loaded (twice) is the book.
#[test]
fn the_open_book_is_the_same_in_any_line_order_and_after_a_save_and_load() {
    let houses = LineValue::Land(LandUse::ResidentialLow);
    let shops = LineValue::Land(LandUse::CommercialLow);
    let strokes = [
        (houses, (-300.0, NORTH_Z), (-120.0, NORTH_Z)),
        (shops, (-100.0, NORTH_Z), (60.0, NORTH_Z)),
        (houses, (-40.0, SOUTH_Z), (200.0, SOUTH_Z)),
        (shops, (130.0, NORTH_Z), (400.0, NORTH_Z)),
    ];
    let town = |order: &[usize]| {
        let mut core = open_town();
        for &i in order {
            let (value, from, to) = strokes[i];
            assert!(zone(&mut core, value, from, to));
        }
        core
    };
    // the cut entries without their zonings, which name the lines by id
    let cuts = |core: &mut SimCore| {
        let (open, free) = state(core);
        let free: Vec<_> = (free.into_iter())
            .map(|(k, e)| (k, e.origin, e.cut, e.keys, e.open))
            .collect();
        (open, free)
    };
    let mut forward = town(&[0, 1, 2, 3]);
    let mut backward = town(&[3, 2, 1, 0]);
    let want = cuts(&mut forward);
    assert!(!want.0.blocks.is_empty() && !want.1.is_empty());
    assert!(cuts(&mut backward) == want, "the lines in any order");

    // a built parcel on the open land, then the book saved and loaded twice
    assert!(build_at(&mut forward, -200.0, NORTH_Z).is_some());
    let before = state(&mut forward);
    let load = |core: &SimCore| {
        let book = &core.parcels;
        let built = (book.built().iter())
            .map(|(id, record)| SavedBuilt {
                id,
                record: record.clone(),
                site: book.built().site(id).cloned(),
            })
            .collect();
        let releases = book.built().release_counts().collect();
        let mut again =
            ParcelBook::from_roads(*book.world(), &core.region_graph, &core.transit_network.roadbed);
        let left_out =
            again.restore_saved(book.lines().clone(), built, book.built().next_id(), releases);
        assert!(left_out.is_empty());
        again.cut_loaded();
        (again.open_blocks().zoned(), again.contents().free.blocks().clone())
    };
    forward.adopt_pending_cell_lots();
    assert!(load(&forward) == before, "saved and loaded");
    assert!(load(&forward) == before, "loaded twice");
}

// The free parcels of every open entry, in key order: each one's polygon in world millimetres
// and its land use, as a placement records it.
fn open_free_parcels(core: &mut SimCore) -> Vec<(Vec<Point>, LandUse)> {
    core.adopt_pending_cell_lots();
    let book = &core.parcels;
    let mut out = Vec::new();
    for (key, _) in book.open_blocks().iter() {
        let Some(entry) = book.free_block(key) else {
            continue;
        };
        for i in 0..entry.cut.free as usize {
            if let (Some(land_use), Some(polygon)) = (
                entry.cut.land_use[i],
                book.to_world(key, &entry.cut.parcels[i].polygon),
            ) {
                out.push((polygon, land_use));
            }
        }
    }
    out
}

/// Round PF2, rule PF1-a (`docs/parcels.md` section 20.32, "As built: round PF2"): the edit of
/// built land is its polygon's box. Round PF1's census on the open town: every free parcel of
/// every open entry (a zoning over the bound, parted at the cell lines x = -512, 0 and 512 m;
/// one under it across the line x = 0) built in turn and released again, and a built record on
/// land no zoned curb lays, placed and released; the book equals the book from nothing after
/// each (`check_free` inside every edit in debug test builds, and `check`). A building placed
/// reads fewer window cells than with the region grown by `G` and the curb edges.
#[test]
fn every_free_parcel_built_and_released_keeps_the_book_from_nothing() {
    let mut core = open_town();
    zone_over_the_bound(&mut core, LineValue::Land(LandUse::ResidentialLow));
    let shops = LineValue::Land(LandUse::CommercialLow);
    assert!(zone(&mut core, shops, (-150.0, NORTH_Z), (80.0, NORTH_Z)));
    check(&mut core, "zoned");
    let parcels = open_free_parcels(&mut core);
    assert!(parcels.len() > 40, "{} free parcels", parcels.len());
    let across = |p: &[Point]| {
        let (lo, hi) = (p.iter().map(|q| q[0]).min(), p.iter().map(|q| q[0]).max());
        lo.zip(hi).is_some_and(|(lo, hi)| lo < 0 && hi > 0)
    };
    assert!(parcels.iter().any(|(p, _)| across(p)), "a parcel across the line x = 0");
    let lot = |x: i64, z: i64| vec![[x, z], [x + 20_000, z], [x + 20_000, z + 20_000], [x, z + 20_000]];
    let away = (lot(300_000, 400_000), LandUse::ResidentialLow);
    let (mut cells, mut grown) = (Vec::new(), Vec::new());
    for (n, (polygon, land_use)) in parcels.iter().chain([&away]).enumerate() {
        let book = &mut core.parcels;
        let build_generation = book.built().releases(0);
        let id = book.add_built(BuiltRecord {
            polygon: polygon.clone(),
            land_use: *land_use,
            build_generation,
        });
        // the window of this building against the region of a line step's box
        let contents = book.contents();
        let b = polygon_box(polygon);
        let window = |edit: ZonedEdit| {
            let (store, lines, built) = (&contents.store, &contents.lines, &contents.built);
            open::window(store, lines, built, &contents.open, &edit).counters.window_cells
        };
        cells.push(window(ZonedEdit {
            built: vec![b],
            ..ZonedEdit::default()
        }));
        grown.push(window(ZonedEdit {
            boxes: vec![b],
            ..ZonedEdit::default()
        }));
        check(&mut core, &format!("parcel {n} built"));
        assert!(core.parcels.release_built(id).is_some());
        check(&mut core, &format!("parcel {n} released"));
    }
    let sum = |v: &[u64]| v.iter().sum::<u64>();
    assert!(cells.iter().zip(&grown).all(|(c, g)| c <= g), "{cells:?} {grown:?}");
    assert_eq!((sum(&cells), sum(&grown), cells.len()), (1620, 2742, 63), "window cells");
}

/// Round PF5, rule PF1-b (`docs/parcels.md` section 20.32, "As built: round PF5"): a built parcel
/// the zoned curb's shapes cover lays no shape, so building and releasing it changes no zoned
/// block and runs no window. Round PF1's census on the open town (a zoning over the bound parted
/// at the cell lines, one under it across the line x = 0): every free parcel of every open entry
/// built and released, each covered, the window counters unmoved and the book from nothing after
/// each; a record on land no zoned curb lays is not covered and runs the window; a standing built
/// parcel uncovered by an erase of its line lays its shape and is covered again by a stroke, the
/// book from nothing after each.
#[test]
fn covered_buildings_change_no_block_and_run_no_window() {
    let mut core = open_town();
    zone_over_the_bound(&mut core, LineValue::Land(LandUse::ResidentialLow));
    let shops = LineValue::Land(LandUse::CommercialLow);
    assert!(zone(&mut core, shops, (-150.0, NORTH_Z), (80.0, NORTH_Z)));
    check(&mut core, "zoned");
    let parcels = open_free_parcels(&mut core);
    let mut covered = 0;
    for (n, (polygon, land_use)) in parcels.iter().enumerate() {
        let book = &mut core.parcels;
        assert!(book.store().built_covered(book.lines(), polygon), "parcel {n} covered");
        let open = book.open_blocks().zoned();
        let counters = book.zoned_counters();
        let build_generation = book.built().releases(0);
        let id = book.add_built(BuiltRecord {
            polygon: polygon.clone(),
            land_use: *land_use,
            build_generation,
        });
        assert_eq!(book.zoned_counters(), counters, "parcel {n} built: no window");
        assert!(book.open_blocks().zoned() == open, "parcel {n} built: no block changes");
        check(&mut core, &format!("parcel {n} built"));
        assert!(core.parcels.release_built(id).is_some());
        assert_eq!(core.parcels.zoned_counters(), counters, "parcel {n} released: no window");
        check(&mut core, &format!("parcel {n} released"));
        covered += 1;
    }
    assert!(covered > 40, "{covered} parcels");

    // land no zoned curb lays: not covered, its shape laid, the window run
    let away = vec![[300_000, 400_000], [320_000, 400_000], [320_000, 420_000], [300_000, 420_000]];
    let book = &mut core.parcels;
    assert!(!book.store().built_covered(book.lines(), &away));
    let cells = book.zoned_counters().window_cells;
    let id = book.add_built(BuiltRecord {
        polygon: away,
        land_use: LandUse::ResidentialLow,
        build_generation: 0,
    });
    assert!(core.parcels.zoned_counters().window_cells > cells, "the window ran");
    check(&mut core, "away built");
    assert!(core.parcels.release_built(id).is_some());
    check(&mut core, "away released");

    // a standing built parcel on the shops' land, its line erased and painted again
    let (polygon, land_use) = (parcels.iter())
        .find(|(_, u)| *u == LandUse::CommercialLow)
        .cloned()
        .expect("a shop parcel");
    let build_generation = core.parcels.built().releases(0);
    core.parcels.add_built(BuiltRecord {
        polygon: polygon.clone(),
        land_use,
        build_generation,
    });
    check(&mut core, "a shop built");
    assert!(zone(&mut core, LineValue::Erase, (-160.0, NORTH_Z), (90.0, NORTH_Z)));
    check(&mut core, "its line erased");
    let book = &core.parcels;
    assert!(!book.store().built_covered(book.lines(), &polygon), "uncovered by the erase");
    assert!(zone(&mut core, shops, (-150.0, NORTH_Z), (80.0, NORTH_Z)));
    check(&mut core, "painted again");
    let book = &core.parcels;
    assert!(book.store().built_covered(book.lines(), &polygon), "covered again");
}
