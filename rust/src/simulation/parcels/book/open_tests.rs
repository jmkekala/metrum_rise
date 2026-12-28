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
use crate::nodes::sim::core::SimCore;
use crate::simulation::economy::city_books::CityTreasury;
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
    core.adopt_book_and_seal_take();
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
    core.adopt_book_and_seal_take();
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

// One step of the seeded sequence, its strokes zoning one of `uses`; returns its name.
fn step(core: &mut SimCore, rng: &mut Seeded, kept: &mut Kept, uses: &[LandUse]) -> String {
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
            core.adopt_book_and_seal_take();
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
    core.adopt_book_and_seal_take();
    let book = &core.parcels;
    (book.open_blocks().zoned(), book.contents().free.blocks().clone())
}

// Runs `steps` steps of the seeded sequence, zoning `uses`, on the open town after a zoning
// over the bound, checking the book after every one (`check`: the open entries against the
// window rule from nothing, the cache against cuts from nothing; debug test builds check inside
// every update too). Returns the state at the end.
fn run_sequence(
    steps: usize,
    seed: u64,
    uses: &[LandUse],
) -> (ZonedBlocks, BTreeMap<u64, FreeBlock>) {
    let mut core = open_town();
    zone_over_the_bound(&mut core, LineValue::Land(LandUse::ResidentialLow));
    check(&mut core, "over the bound");
    assert!(
        !core.parcels.open_blocks().zoned().parted.is_empty(),
        "the zoning over the bound is parted"
    );
    let (mut rng, mut kept) = (Seeded(seed), Kept::default());
    for r in 0..steps {
        let name = step(&mut core, &mut rng, &mut kept, uses);
        check(&mut core, &format!("{r}: {name}"));
    }
    state(&mut core)
}

/// U2b-2: a seeded sequence of edits through the game's paths keeps the open entries and the
/// cache equal to the book from nothing after every edit, with zonings under and over the
/// bound; on one worker and on eight the book ends the same bit for bit. The second seed zones
/// houses and apartments only: two strips cuts side by side (`PARCEL-86`).
#[test]
fn a_seeded_sequence_keeps_the_open_book_from_nothing_on_one_and_eight_workers() {
    let rows = [LandUse::ResidentialLow, LandUse::ResidentialHigh];
    for (seed, uses) in [(7, &LandUse::ALL[..]), (11, &rows[..])] {
        let on = |workers: usize| {
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(workers)
                .build()
                .expect("a worker pool");
            pool.install(|| run_sequence(80, seed, uses))
        };
        let (one, eight) = (on(1), on(8));
        assert!(!one.0.blocks.is_empty() && !one.1.is_empty());
        assert!(one == eight, "one worker and eight give the same book");
    }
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
        let next_id = book.built().next_id();
        let left_out =
            again.restore_saved(book.lines().clone(), built, next_id, releases, &|_| None);
        assert!(left_out.is_empty());
        again.cut_loaded();
        (again.open_blocks().zoned(), again.contents().free.blocks().clone())
    };
    forward.adopt_book_and_seal_take();
    assert!(load(&forward) == before, "saved and loaded");
    assert!(load(&forward) == before, "loaded twice");
}

// The free parcels of every open entry, in key order: each one's polygon in world millimetres
// and its land use, as a placement records it.
fn open_free_parcels(core: &mut SimCore) -> Vec<(Vec<Point>, LandUse)> {
    core.adopt_book_and_seal_take();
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

/// `PARCEL-103`: a load finds the road of a lot on open land that is deeper than the apron (a
/// service station's 72 m): its front corners lie on the curb and its rear ones past the apron's
/// depth, so no corner alone tells. A lot of the same size on the street, or out of every road's
/// reach, is still left out.
#[test]
fn a_lot_deeper_than_the_apron_loads_on_open_land() {
    let mut core = open_town();
    assert!(zone(&mut core, LineValue::Land(LandUse::CommercialLow), (-190.0, NORTH_Z), (-20.0, NORTH_Z)));
    let curb = open_free_parcels(&mut core).iter().flat_map(|(p, _)| p.iter().map(|q| q[1])).min();
    let curb = curb.expect("a free parcel");
    let book = &core.parcels;
    let left_out = |z: i64| {
        let lot = vec![[-180_000, z], [-115_000, z], [-115_000, z + 72_000], [-180_000, z + 72_000]];
        assert!(lot.iter().all(|&q| book.store().open_land_at(q, APRON_DEPTH_MM) != Some(true)), "{z}");
        let built = vec![SavedBuilt {
            id: 0,
            record: BuiltRecord {
                polygon: lot,
                land_use: LandUse::CommercialLow,
                build_generation: 0,
            },
            site: None,
        }];
        ParcelBook::from_roads(*book.world(), &core.region_graph, &core.transit_network.roadbed)
            .restore_saved(book.lines().clone(), built, 1, Default::default(), &|_| None)
    };
    assert_eq!(left_out(curb), []);
    assert_eq!(left_out(curb + APRON_DEPTH_MM + 60_000), [(0, BuiltLeftOut::NoBlock)]);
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

/// `PARCEL-86` (`docs/parcels.md` section 20.34): houses and apartments, two strips cuts, side by
/// side on one street of the open town and at its other side: every free parcel built and
/// released, and every pair of neighbouring free parcels of the apartments built as one and
/// released, keep the book equal to the book from nothing after each, and the released land is
/// the free cut again.
#[test]
fn houses_beside_apartments_built_and_released_keep_the_book_from_nothing() {
    use crate::simulation::parcels::joined::PlotRequest;
    let mut core = open_town();
    let (houses, homes) = (LandUse::ResidentialLow, LandUse::ResidentialHigh);
    for (land_use, z, from, to) in [
        (houses, NORTH_Z, -300.0, -170.0),
        (homes, NORTH_Z, -170.0, -10.0),
        (homes, SOUTH_Z, -260.0, -10.0),
        (houses, SOUTH_Z, 10.0, 160.0),
    ] {
        assert!(zone(&mut core, LineValue::Land(land_use), (from, z), (to, z)));
    }
    check(&mut core, "zoned");
    let mut lands = open_free_parcels(&mut core);
    let of = |lands: &[(Vec<Point>, LandUse)], u| lands.iter().filter(|l| l.1 == u).count();
    let singles = (of(&lands, houses), of(&lands, homes));
    assert!(singles.0 > 8 && singles.1 > 8, "{singles:?} free parcels");
    let book = &core.parcels;
    for (key, _) in book.open_blocks().iter() {
        let request = PlotRequest::for_rect(50_000, 30_000, key);
        for next in book.plot_order(key, &request, homes).into_iter().flatten() {
            if next.plot.parcels.len() > 1 {
                lands.push((book.to_world(key, &next.plot.polygon).unwrap(), homes));
            }
        }
    }
    assert!(lands.len() > singles.0 + singles.1 + 8, "pairs of apartments' parcels");
    let none = state(&mut core);
    for (n, (polygon, land_use)) in lands.iter().enumerate() {
        let build_generation = core.parcels.built().releases(0);
        let id = core.parcels.add_built(BuiltRecord {
            polygon: polygon.clone(),
            land_use: *land_use,
            build_generation,
        });
        check(&mut core, &format!("land {n} built"));
        assert!(core.parcels.release_built(id).is_some());
        check(&mut core, &format!("land {n} released"));
        assert!(state(&mut core) == none, "land {n}: the free cut again");
    }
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


// Round PA44b's fixture (`PARCEL-44`): a closed square block of 200 m turned 0.5 rad, centred at
// (-200, -300) m, and a street 40 m outside its south side, parallel to it and not joined to it,
// zoned with houses on its side facing the block for 80 m. The zoned shapes reach across the
// block's road into the block; the zoning's end line crosses it at an angle. Returns the core
// and the map from the block's frame (along the side, across it) to the world in metres.
fn closed_block_beside_zoning() -> (SimCore, impl Fn(f32, f32) -> (f32, f32)) {
    let mut core = SimCore {
        treasury: CityTreasury::new(1.0e9),
        ..SimCore::new(WorldConfig::new(2048.0, 2048.0, 40.0, 10.0))
    };
    core.benchmark_mode = false;
    core.precompute_road_mesh_data();
    let (c, t) = ((-200.0f32, -300.0f32), 0.5f32);
    let (u, v) = ((t.cos(), t.sin()), (-t.sin(), t.cos()));
    let at = move |s: f32, w: f32| (c.0 + s * u.0 + w * v.0, c.1 + s * u.1 + w * v.1);
    let corners = [at(-100.0, -100.0), at(100.0, -100.0), at(100.0, 100.0), at(-100.0, 100.0)];
    for i in 0..4 {
        commit(&mut core, corners[i], corners[(i + 1) % 4]);
    }
    commit(&mut core, at(-80.0, -140.0), at(80.0, -140.0));
    core.adopt_book_and_seal_take();
    let houses = LineValue::Land(LandUse::ResidentialLow);
    assert!(zone(&mut core, houses, at(-50.0, -132.0), at(30.0, -132.0)));
    check(&mut core, "zoned");
    (core, at)
}

// An axis-aligned probe of 8.04 by 5.884 m about the point `(x, z)` m, world millimetres.
fn probe((x, z): (f32, f32)) -> Vec<Point> {
    let (x, z) = ((x * 1000.0) as i64, (z * 1000.0) as i64);
    vec![[x - 4_123, z - 3_071], [x + 3_917, z - 3_071], [x + 3_917, z + 2_813], [x - 4_123, z + 2_813]]
}

// The open blocks from nothing (blocks, parted keys, defects) with the built land `built`.
fn from_nothing(core: &SimCore, built: &[Vec<Point>]) -> ZonedBlocks {
    let book = &core.parcels;
    ZonedBlocks {
        counters: Default::default(),
        ..book.store().zoned_blocks(book.lines(), built)
    }
}

// Built land `polygon` added, released and restored as a built parcel, then told and cleared as
// taken land (id 0, owner 7), the book checked against the book from nothing after each step;
// returns the window cells each step ran.
fn built_steps(core: &mut SimCore, polygon: &[Point], name: &str) -> [u64; 5] {
    let cells = |core: &SimCore| core.parcels.zoned_counters().window_cells;
    let mut ran = [0; 5];
    let before = cells(core);
    let record = BuiltRecord {
        polygon: polygon.to_vec(),
        land_use: LandUse::ResidentialLow,
        build_generation: 0,
    };
    let id = core.parcels.add_built(record);
    ran[0] = cells(core) - before;
    check(core, &format!("{name}: built"));
    let before = cells(core);
    let record = core.parcels.release_built(id).expect("standing");
    ran[1] = cells(core) - before;
    check(core, &format!("{name}: released"));
    let before = cells(core);
    core.parcels.restore_built(id, record, None, None);
    ran[2] = cells(core) - before;
    check(core, &format!("{name}: restored"));
    assert!(core.parcels.release_built(id).is_some());
    let before = cells(core);
    core.parcels.set_taken_land(7, vec![polygon.to_vec()]);
    ran[3] = cells(core) - before;
    check(core, &format!("{name}: taken"));
    let before = cells(core);
    core.parcels.set_taken_land(7, Vec::new());
    ran[4] = cells(core) - before;
    check(core, &format!("{name}: taken land cleared"));
    ran
}

/// Rule 4 as amended by the user on 2026-12-14 (round PA44b, `PARCEL-44`): built land inside
/// closed blocks' land is no input of rules 5 to 7. Round PA44a's counterexample: of 120 probes
/// near the zoning's end line in the closed block across the road, those inside the block give
/// the open blocks from nothing they give without them (before the amendment 11 of them moved a
/// corner by 1 mm); those that reach out of it onto its road may differ and stay inputs. In the
/// book a probe inside runs no window when built, released, restored and told as taken land
/// (id 0), and the book equals the book from nothing after each; one that reaches onto the road
/// runs the window.
#[test]
fn built_land_inside_a_closed_block_is_no_input_of_the_zoned_land() {
    let (mut core, at) = closed_block_beside_zoning();
    let none = from_nothing(&core, &[]);
    assert_eq!((none.blocks.len(), none.defects.len()), (1, 0), "the zoned block");
    let (mut inside, mut outside, mut differ, mut covered) = (Vec::new(), Vec::new(), 0, 0);
    for k in 0..40 {
        let s = 20.0 + k as f32 * 0.537;
        for w in [-92.0f32, -88.0, -84.0] {
            let polygon = probe(at(s, w));
            let book = &core.parcels;
            // wholly within the zoned shapes: no input by rule PF1-b already
            if book.store().built_covered(book.lines(), &polygon) {
                covered += 1;
                continue;
            }
            if book.store().built_in_closed_land(&polygon) {
                assert_eq!(from_nothing(&core, std::slice::from_ref(&polygon)), none, "{s} {w}: inside");
                inside.push(polygon);
            } else {
                differ += usize::from(from_nothing(&core, std::slice::from_ref(&polygon)) != none);
                outside.push(polygon);
            }
        }
    }
    eprintln!(
        "PA44b probes: {covered} covered, {} inside, {} outside, {differ} of them differ",
        inside.len(),
        outside.len()
    );
    assert!(inside.len() >= 11 && !outside.is_empty(), "{} inside", inside.len());
    for (n, polygon) in inside.iter().enumerate().step_by(9) {
        let ran = built_steps(&mut core, polygon, &format!("inside probe {n}"));
        assert_eq!(ran, [0; 5], "inside probe {n}: no window");
    }
    let ran = built_steps(&mut core, &outside[0], "a probe onto the road");
    assert!(ran.iter().all(|&c| c > 0), "a probe onto the road: the window runs {ran:?}");
}

/// Round PA44b's border cases: a triangle with one edge on an edge of the closed block's outline
/// and its third vertex at the block's middle is inside (the polygon less the block's land leaves
/// nothing); a rectangle from inside the block across its road onto the zoned open land is not,
/// and its window runs. Both keep the book from nothing.
#[test]
fn built_land_on_a_closed_blocks_border_and_across_its_road() {
    let (mut core, at) = closed_block_beside_zoning();
    let blocks = core.parcels.store().road_blocks();
    let closed = (blocks.blocks.iter())
        .find(|b| b.land == crate::simulation::parcels::blocks::BlockLand::Closed)
        .expect("the closed block");
    let world: Vec<Point> = (closed.input.outline.iter())
        .map(|q| [q[0] + closed.origin[0], q[1] + closed.origin[1]])
        .collect();
    let n = world.len() as i64;
    let middle = [
        world.iter().map(|p| p[0]).sum::<i64>() / n,
        world.iter().map(|p| p[1]).sum::<i64>() / n,
    ];
    let triangle = vec![world[0], world[1], middle];
    assert!(core.parcels.store().built_in_closed_land(&triangle), "on the border: inside");
    assert_eq!(from_nothing(&core, std::slice::from_ref(&triangle)), from_nothing(&core, &[]));
    assert_eq!(built_steps(&mut core, &triangle, "on the border"), [0; 5]);

    // past the zoning's end (at 30 m along the side), so not covered by its shapes
    let (a, b, c, d) = (at(40.0, -85.0), at(50.0, -85.0), at(50.0, -120.0), at(40.0, -120.0));
    let mm = |(x, z): (f32, f32)| [(x * 1000.0) as i64, (z * 1000.0) as i64];
    let across = vec![mm(a), mm(d), mm(c), mm(b)];
    assert!(!core.parcels.store().built_in_closed_land(&across), "across the road: not inside");
    let ran = built_steps(&mut core, &across, "across the road");
    assert!(ran.iter().all(|&c| c > 0), "across the road: the window runs {ran:?}");
}

/// Round PA44b, rule 6: a closed block in the hole of a part of zoned land with no zoned curb
/// holds no part. A street zoned on its north side, a road 20 m north of it, and north of that
/// road a small square loop (a closed block) that the zoned shapes reach round: the zoned land
/// across the road is a ring round the loop with no zoned curb, dropped by rule 6. A building in
/// the loop's block lies in that ring's hole; it is no input, and the blocks from nothing are the
/// same with it.
#[test]
fn a_closed_block_in_a_parts_hole_holds_no_part() {
    let mut core = SimCore {
        treasury: CityTreasury::new(1.0e9),
        ..SimCore::new(WorldConfig::new(2048.0, 2048.0, 40.0, 10.0))
    };
    core.benchmark_mode = false;
    core.precompute_road_mesh_data();
    commit(&mut core, (-400.0, -300.0), (-100.0, -300.0));
    commit(&mut core, (-400.0, -280.0), (-100.0, -280.0));
    let corners = [(-260.0, -266.0), (-240.0, -266.0), (-240.0, -246.0), (-260.0, -246.0)];
    for i in 0..4 {
        commit(&mut core, corners[i], corners[(i + 1) % 4]);
    }
    core.adopt_book_and_seal_take();
    let houses = LineValue::Land(LandUse::ResidentialLow);
    assert!(zone(&mut core, houses, (-330.0, -292.0), (-170.0, -292.0)));
    check(&mut core, "zoned");
    let closed = core.parcels.store().road_blocks();
    let closed = (closed.blocks.iter())
        .filter(|b| b.land == crate::simulation::parcels::blocks::BlockLand::Closed)
        .count();
    assert_eq!(closed, 1, "the loop's block");
    let house = vec![[-252_000, -258_000], [-248_000, -258_000], [-248_000, -254_000], [-252_000, -254_000]];
    assert!(core.parcels.store().built_in_closed_land(&house));
    let book = &core.parcels;
    let made = book.store().zoned_blocks(book.lines(), &[]);
    eprintln!("PA44b hole: {} blocks, {} defects, {:?}", made.blocks.len(), made.defects.len(), made.counters);
    // the land between the street and the road, and the ring round the loop, dropped
    assert_eq!((made.blocks.len(), made.counters.dropped), (1, 1), "one block, the ring dropped");
    let none = from_nothing(&core, &[]);
    assert_eq!(from_nothing(&core, std::slice::from_ref(&house)), none);
    assert_eq!(built_steps(&mut core, &house, "in the hole"), [0; 5]);
}
