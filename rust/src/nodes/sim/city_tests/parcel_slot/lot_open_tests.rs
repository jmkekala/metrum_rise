// SPDX-License-Identifier: GPL-3.0-or-later

//! A parcel cut at a landing on zoned open land (`PARCEL-28` on `PARCEL-39`'s land,
//! `docs/parcels.md` section 20.32, "As built: round PF5", item 3): shops painted along a street
//! of open land, under rule 7's bound and on a zoning over it. A kiosk's spawn lands on a lot cut
//! of its free parcel and the rest comes back as free parcels; the lot is covered by the zoned
//! curb's shapes (rule PF1-b), so its step runs no window; released, the lots join again in
//! either order; a refused trial takes the whole parcel. The book equals the book from nothing
//! after each step.

use crate::nodes::sim::city_tests::parcel_book::fixtures::{check, try_commit, zone};
use crate::nodes::sim::city_tests::parcel_book::open_fixtures::{open_town, zone_over_the_bound};
use crate::nodes::sim::city_tests::parcel_slot::fixtures::{install_stock, painted_town};
use crate::nodes::sim::city_tests::parcel_slot::growth_fixtures::execute;
use crate::nodes::sim::core::SimCore;
use crate::simulation::buildings::allocator::{LandId, LandKind};
use crate::simulation::buildings::allocator::placement::parcel_slot::fixtures::{
    FOOD, HOUSE, KIOSK, MACHINERY, ROW,
};
use crate::simulation::buildings::allocator::placement::parcel_slot::growth::landing_plot;
use crate::simulation::economy::demand::DemandSpawnAction;
use crate::simulation::parcels::book::{BuiltRecord, PlotToBuild};
use crate::simulation::parcels::frontage::LineValue;
use crate::simulation::parcels::geom::twice_area;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::lot::LotScratch;
use crate::simulation::parcels::rect::RectScratch;
use crate::simulation::parcels::types::Point;

// The open town's main street runs along z = 100 m; its north side's land 8 m off the centre.
const NORTH_Z: f32 = 108.0;

// The plot `asset` lands on from the free land `key` now.
fn plot_of(core: &SimCore, key: u64, asset: &str) -> Option<PlotToBuild> {
    let land_use = core.parcels.free_parcel(key)?.land_use?;
    let need = crate::simulation::buildings::allocator::placement::parcel_slot::parcel_need(core.allocator.registry.get(asset)?, land_use)?;
    let (mut lot, mut rect) = (LotScratch::default(), RectScratch::default());
    landing_plot(&core.parcels, key, &need, &core.region_graph, &mut lot, &mut rect)
}

fn spawn(key: u64) -> DemandSpawnAction {
    spawn_of(key, KIOSK)
}

fn spawn_of(key: u64, asset: &str) -> DemandSpawnAction {
    DemandSpawnAction {
        parcel_id: LandId::free(key),
        asset_id: asset.to_owned(),
    }
}

// Every open entry's free parcels (polygons in the block's frame) and keys, by block key.
type Free = Vec<(u64, Vec<Vec<Point>>, Vec<u64>)>;

fn free(core: &SimCore) -> Free {
    let book = &core.parcels;
    (book.open_blocks().iter())
        .filter_map(|(key, _)| {
            let entry = book.free_block(key)?;
            let parcels = entry.free_parcels().iter().map(|p| p.polygon.clone()).collect();
            Some((key, parcels, entry.keys.clone()))
        })
        .collect()
}

// The free shop parcels of open land, by key, with the kiosk's plot on each that is a lot.
fn lots(core: &SimCore) -> Vec<(u64, PlotToBuild)> {
    let book = &core.parcels;
    let mut out = Vec::new();
    for (key, _) in book.open_blocks().iter() {
        let Some(entry) = book.free_block(key) else {
            continue;
        };
        for i in 0..entry.free_parcels().len() {
            if entry.cut.land_use[i] != Some(LandUse::CommercialLow) {
                continue;
            }
            if let Some(plot) = plot_of(core, entry.keys[i], KIOSK)
                && plot.rest.is_some()
            {
                out.push((entry.keys[i], plot));
            }
        }
    }
    out
}

fn built_id(core: &SimCore, index: usize) -> u64 {
    match core.allocator.buildings[index].parcel_id.kind() {
        LandKind::Built(id) => id,
        land => panic!("a building on a parcel stands on a built parcel, not {land:?}"),
    }
}

// The open town with the stock, shops painted along `from`..`to` on the north side of the main
// street (or over the bound on its south side), and industry beside them.
fn shops_town(over: bool) -> SimCore {
    let mut core = open_town();
    install_stock(&mut core);
    let shops = LineValue::Land(LandUse::CommercialLow);
    if over {
        zone_over_the_bound(&mut core, shops);
    } else {
        assert!(zone(&mut core, shops, (-400.0, NORTH_Z), (-150.0, NORTH_Z)));
    }
    let industry = LineValue::Land(LandUse::IndustrialLow);
    assert!(zone(&mut core, industry, (200.0, NORTH_Z), (450.0, NORTH_Z)));
    core.adopt_book_and_seal_take();
    check(&mut core, "painted");
    core
}

/// Item 3 of round PF5: a kiosk lands on a lot cut of a free parcel of zoned open land, under
/// the bound and on a zoning over it; the rest comes back as free parcels; the lot is covered,
/// so no window runs; a second landing cuts the rest again where a lot fits; released in either
/// order the lots give the free cut back; a refused trial takes the whole parcel.
#[test]
fn a_kiosk_lands_on_a_lot_cut_of_a_free_parcel_of_open_land() {
    for (over, reverse) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut core = shops_town(over);
        let before = free(&core);
        let found = lots(&core);
        assert!(!found.is_empty(), "over {over}: a shop parcel of open land wide enough for a lot");
        let (key, plot) = found[0].clone();
        let (counters, land) = (core.parcels.zoned_counters(), core.parcels.land_counters());
        let first = execute(&mut core, &spawn(key)).expect("a kiosk on a lot");
        let id = built_id(&core, first);
        let o = plot.origin;
        let world: Vec<Point> = plot.polygon.iter().map(|p| [p[0] + o[0], p[1] + o[1]]).collect();
        assert_eq!(core.parcels.built().get(id).unwrap().polygon, world, "the lot");
        let now = core.parcels.land_counters();
        assert_eq!((now.lots - land.lots, now.lots_refused - land.lots_refused), (1, 0));
        assert!(core.parcels.store().built_covered(core.parcels.lines(), &world));
        assert_eq!(core.parcels.zoned_counters(), counters, "over {over}: the lot runs no window");
        check(&mut core, "the first lot");
        // the rest is free parcels of its block
        let rest = plot.rest.clone().unwrap();
        let entry = core.parcels.free_block(plot.block).expect("the lot's block");
        assert!(
            entry.free_parcels().iter().any(|p| p.polygon == rest),
            "over {over}: the rest is a free parcel"
        );
        // a second landing on the rest, where it is a lot again
        let second = lots(&core)
            .into_iter()
            .find(|(_, p)| p.block == plot.block)
            .and_then(|(k, _)| execute(&mut core, &spawn(k)).ok());
        if second.is_some() {
            check(&mut core, "the second lot");
        }
        // released in either order: the free cut as before any landing
        let handles: Vec<_> = (std::iter::once(first).chain(second))
            .map(|i| core.allocator.building_handles.handle(i))
            .collect();
        let order: Vec<_> = if reverse {
            handles.iter().rev().collect()
        } else {
            handles.iter().collect()
        };
        for handle in order {
            let index = core.allocator.building_handles.resolve(*handle).unwrap();
            assert!(core.bulldoze_building(index), "removed");
            core.adopt_book_and_seal_take();
            check(&mut core, "a lot released");
        }
        assert_eq!(free(&core), before, "over {over}, reverse {reverse}: the free cut given back");
        // a refused trial: the whole parcel
        core.parcels.hooks.refuse_lots = true;
        let whole = core.parcels.free_parcel_to_build(key).unwrap();
        let index = execute(&mut core, &spawn(key)).expect("placed whole");
        let o = whole.origin;
        let polygon: Vec<Point> =
            (whole.polygon.iter()).map(|p| [p[0] + o[0], p[1] + o[1]]).collect();
        assert_eq!(core.parcels.built().get(built_id(&core, index)).unwrap().polygon, polygon);
        check(&mut core, "the whole parcel");
    }
}

// The free industry parcels of open land on which `asset` lands on a lot, by key, in the open
// entries' order, with its plot.
fn industry_lots(core: &SimCore, asset: &str) -> Vec<(u64, PlotToBuild)> {
    let book = &core.parcels;
    let mut out = Vec::new();
    for (key, _) in book.open_blocks().iter() {
        let Some(entry) = book.free_block(key) else {
            continue;
        };
        for i in 0..entry.free_parcels().len() {
            if entry.cut.land_use[i] != Some(LandUse::IndustrialLow) {
                continue;
            }
            if let Some(plot) = plot_of(core, entry.keys[i], asset)
                && plot.rest.is_some()
            {
                out.push((entry.keys[i], plot));
            }
        }
    }
    out
}

// The open town with the stock and industry zoned along 600 m of the main street's north side.
fn industry_town() -> SimCore {
    let mut core = open_town();
    install_stock(&mut core);
    let industry = LineValue::Land(LandUse::IndustrialLow);
    assert!(zone(&mut core, industry, (-750.0, NORTH_Z), (-150.0, NORTH_Z)));
    core.adopt_book_and_seal_take();
    check(&mut core, "painted");
    core
}

/// Round UN2 (`PARCEL-42`, `docs/parcels.md` 20.33): with the industry grain sized for the
/// largest factory, 600 m of zoned industry frontage on open land holds two of the largest
/// factory side by side, each on a lot cut of a free parcel (no join), the rest a free parcel
/// of its block; the smallest factory takes a lot of the widest parcel and its rest, a free
/// parcel, holds a second one. Released in either order, the free cut comes back. The book
/// equals the book from nothing after every step.
#[test]
fn two_factories_land_side_by_side_on_lots_of_the_industry_grain() {
    for (asset, reverse) in [(FOOD, false), (FOOD, true), (MACHINERY, false), (MACHINERY, true)] {
        let mut core = industry_town();
        let before = free(&core);
        let mut placed = Vec::new();
        let mut rest_of_first: Option<(u64, Vec<Point>)> = None;
        while placed.len() < 2 {
            // the first rest's own landing first, then the lots with the largest rest first; the
            // first whose placement stands (a lot may still be refused, e.g. its drive at a
            // junction)
            let mut found = industry_lots(&core, asset);
            found.sort_by_key(|(_, p)| {
                std::cmp::Reverse(twice_area(p.rest.as_deref().unwrap_or(&[])))
            });
            let on_rest = (rest_of_first.as_ref())
                .and_then(|(block, rest)| {
                    let entry = core.parcels.free_block(*block)?;
                    let at = entry.free_parcels().iter().position(|p| p.polygon == *rest)?;
                    let key = entry.keys[at];
                    Some((key, plot_of(&core, key, asset)?))
                });
            let land = core.parcels.land_counters();
            let Some((index, plot)) = (on_rest.into_iter().chain(found))
                .find_map(|(key, plot)| {
                    execute(&mut core, &spawn_of(key, asset)).ok().map(|i| (i, plot))
                })
            else {
                break;
            };
            let now = core.parcels.land_counters();
            let lot = plot.rest.is_some();
            assert_eq!(now.lots - land.lots, u64::from(lot), "{asset}: a lot where one is cut");
            let o = plot.origin;
            let world: Vec<Point> =
                plot.polygon.iter().map(|p| [p[0] + o[0], p[1] + o[1]]).collect();
            let built = core.parcels.built().get(built_id(&core, index)).unwrap();
            assert_eq!(built.polygon, world, "{asset}: its plot");
            if let Some(rest) = plot.rest.clone() {
                let entry = core.parcels.free_block(plot.block).expect("the lot's block");
                assert!(
                    entry.free_parcels().iter().any(|p| p.polygon == rest),
                    "{asset}: the rest is a free parcel"
                );
                rest_of_first.get_or_insert((plot.block, rest));
            }
            check(&mut core, "a factory landed");
            placed.push((core.allocator.building_handles.handle(index), plot));
        }
        assert_eq!(placed.len(), 2, "{asset}: two factories side by side");
        let first_rest = &rest_of_first.as_ref().expect("the first on a lot").1;
        if asset == FOOD {
            assert!(placed.iter().all(|(_, p)| p.rest.is_some()), "both on lots");
        } else {
            assert!(rest_holds(&placed[1].1, first_rest), "the second stands on the first's rest");
        }
        let order: Vec<_> =
            if reverse { placed.iter().rev().collect() } else { placed.iter().collect() };
        for (handle, _) in order {
            let index = core.allocator.building_handles.resolve(*handle).unwrap();
            assert!(core.bulldoze_building(index), "removed");
            core.adopt_book_and_seal_take();
            check(&mut core, "a factory's land released");
        }
        assert_eq!(free(&core), before, "{asset}, reverse {reverse}: the free cut given back");
    }
}

// Whether `plot` (a lot found on a free parcel) lies on the free parcel `rest` of the same
// block (both in the block's frame): its polygon inside the rest's box.
fn rest_holds(plot: &PlotToBuild, rest: &[Point]) -> bool {
    let (lo, hi) = rest.iter().fold(([i64::MAX; 2], [i64::MIN; 2]), |(lo, hi), p| {
        ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])])
    });
    (plot.polygon.iter())
        .all(|p| (lo[0]..=hi[0]).contains(&p[0]) && (lo[1]..=hi[1]).contains(&p[1]))
}

// A small seeded generator (a linear congruential step): the sequence is fixed by its seed.
struct Seeded(u64);

impl Seeded {
    fn next(&mut self, n: u64) -> u64 {
        self.0 = (self.0.wrapping_mul(6_364_136_223_846_793_005))
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % n
    }
}

// The free parcels of open land of every land use, by key, with their land use.
fn open_free(core: &SimCore) -> Vec<(u64, LandUse)> {
    let book = &core.parcels;
    let mut out = Vec::new();
    for (key, _) in book.open_blocks().iter() {
        let Some(entry) = book.free_block(key) else {
            continue;
        };
        for i in 0..entry.free_parcels().len() {
            if let Some(u) = entry.cut.land_use[i] {
                out.push((entry.keys[i], u));
            }
        }
    }
    out
}

// What the sequence keeps between steps.
struct Kept {
    // how many of `step`'s land uses the strokes paint (3: houses, shops, industry; 4: and row
    // houses)
    uses: u64,
    // a side street drawn by the last step, to undo
    drawn: bool,
    // built records on land no zoned curb lays, with their slots
    away: Vec<(u64, i64)>,
    // landings by growth that cut a lot, by class: houses, row houses, shops, factories
    lots: [u32; 4],
}

// The stock's building of each class the sequence lands, with its index in `Kept::lots`.
fn class_of(land_use: LandUse) -> (&'static str, usize) {
    match land_use {
        LandUse::ResidentialMedium => (ROW, 1),
        LandUse::CommercialLow => (KIOSK, 2),
        LandUse::IndustrialLow => (MACHINERY, 3),
        _ => (HOUSE, 0),
    }
}

// One step of the seeded sequence on the open town with stock; returns its name and whether it
// placed or released a building by growth.
fn step(core: &mut SimCore, rng: &mut Seeded, kept: &mut Kept) -> String {
    core.adopt_book_and_seal_take();
    let x = -700.0 + rng.next(1400) as f32;
    let z = if rng.next(2) == 0 { NORTH_Z } else { 92.0 };
    if std::mem::take(&mut kept.drawn) {
        let done = core.undo_action_internal();
        core.finalize_network_render_products();
        return format!("the side street undone ({done})");
    }
    let uses = [
        LandUse::ResidentialLow,
        LandUse::CommercialLow,
        LandUse::IndustrialLow,
        LandUse::ResidentialMedium,
    ];
    match rng.next(12) {
        0..=2 => {
            let value = LineValue::Land(uses[rng.next(kept.uses) as usize]);
            let length = 40.0 + rng.next(300) as f32;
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
            // a side street through the zoned land and its houses, undone by the next step
            let far = if z > 100.0 { 220.0 } else { -20.0 };
            let refused = try_commit(core, (x, 100.0), (x, far));
            kept.drawn = refused.is_none();
            format!("a side street at {x} to z {far} (refused: {refused:?})")
        }
        7..=9 => {
            let free = open_free(core);
            if free.is_empty() {
                return "no free parcel".to_owned();
            }
            let (key, land_use) = free[rng.next(free.len() as u64) as usize];
            let (asset, class) = class_of(land_use);
            let lots = core.parcels.land_counters().lots;
            let placed = execute(core, &spawn_of(key, asset));
            if core.parcels.land_counters().lots > lots {
                kept.lots[class] += 1;
            }
            format!("{asset} on {key:#x} ({placed:?})")
        }
        10 => {
            let n = core.allocator.buildings.len();
            if n == 0 {
                return "no building".to_owned();
            }
            let index = rng.next(n as u64) as usize;
            let done = core.bulldoze_building(index);
            format!("building {index} removed ({done})")
        }
        _ => {
            let book = &mut core.parcels;
            if rng.next(2) == 0 && !kept.away.is_empty() {
                let (id, _) = kept.away.remove(0);
                format!("away record {id} released ({:?})", book.release_built(id).is_some())
            } else {
                // land no zoned curb lays, in a row of 20 m slots 200 m beyond the side streets'
                // far ends (both sides of the cell line x = 0): not covered
                let slot = rng.next(70) as i64 - 35;
                if kept.away.iter().any(|&(_, s)| s == slot) {
                    return format!("away slot {slot} taken");
                }
                let (x0, z0) = (slot * 20_000, 420_000);
                let (x1, z1) = (x0 + 15_000, z0 + 15_000);
                let polygon = vec![[x0, z0], [x1, z0], [x1, z1], [x0, z1]];
                let id = book.add_built(BuiltRecord {
                    polygon,
                    land_use: LandUse::ResidentialLow,
                    build_generation: 0,
                });
                kept.away.push((id, slot));
                format!("away record {id} at {x0}, {z0}")
            }
        }
    }
}

/// Item 4 of round PF5: a seeded sequence of 200 edits on the open town with the frozen pack's
/// stock (a zoning of houses over the bound, parted at the cell lines, and shops under it across
/// the line x = 0): strokes of houses, shops and industry on both sides of the main street and
/// across the cell lines, erases, undo and redo, side streets through the zoned land and its
/// buildings undone (takes with houses and their restore), buildings placed by growth on every
/// class's lot where one fits (houses, kiosks and factories; covered), buildings removed, and
/// built records on land no zoned curb lays (not covered) placed and released. The open entries
/// and every entry equal the book from nothing after every edit (and inside every update in the
/// debug test build). Round UN3 (20.33) runs a second seed whose strokes paint row houses too,
/// so lots of houses, row houses, shops and factories are cut and released in any order.
#[test]
fn a_seeded_sequence_with_buildings_lots_and_takes_keeps_the_book_from_nothing() {
    let mut all = [0; 4];
    for (seed, uses) in [(0x5EED_0C1A_2026_1212, 3), (0x5EED_0C1A_2026_1213, 4)] {
        let mut core = open_town();
        install_stock(&mut core);
        zone_over_the_bound(&mut core, LineValue::Land(LandUse::ResidentialLow));
        let shops = LineValue::Land(LandUse::CommercialLow);
        assert!(zone(&mut core, shops, (-150.0, NORTH_Z), (80.0, NORTH_Z)));
        check(&mut core, "zoned");
        let mut rng = Seeded(seed);
        let mut kept = Kept { uses, drawn: false, away: Vec::new(), lots: [0; 4] };
        let start = core.parcels.land_counters();
        let (lots, built) = (start.lots, start.built_added);
        let mut names = Vec::new();
        for r in 0..200 {
            let name = step(&mut core, &mut rng, &mut kept);
            check(&mut core, &format!("{r}: {name}"));
            names.push(name);
        }
        let land = core.parcels.land_counters();
        let covered = core.parcels.zoned_counters().covered;
        assert!(land.lots > lots, "lots were cut: {names:?}");
        assert!(land.built_added - built > 5, "buildings were placed");
        assert!(land.built_released > 0, "buildings were released");
        assert!(covered > 0, "covered built land was read");
        for (a, k) in all.iter_mut().zip(kept.lots) {
            *a += k;
        }
    }
    let painted = painted_sequence();
    eprintln!("landings on lots (houses, row houses, shops, factories): open {all:?}, {painted:?}");
    assert!(all[2] > 0 && all[3] > 0, "shops and factories landed on lots: {all:?}");
    assert!(painted[0] > 0, "houses landed on lots: {painted:?}");
}

// The painted town's grid of 100 m blocks (streets at -150, -50, 50 and 150 m): its block
// centres.
const CENTRES: [f32; 3] = [-100.0, 0.0, 100.0];

// The free parcels of every block of the painted town's grid, by key, with their land use.
fn grid_free(core: &SimCore) -> Vec<(u64, LandUse)> {
    let book = &core.parcels;
    let mut out = Vec::new();
    for x in CENTRES {
        for z in CENTRES {
            let p = [(x * 1000.0) as i64, (z * 1000.0) as i64];
            let Some(entry) = book.block_at(p).and_then(|(key, _)| book.free_block(key)) else {
                continue;
            };
            for i in 0..entry.free_parcels().len() {
                if let Some(u) = entry.cut.land_use[i] {
                    out.push((entry.keys[i], u));
                }
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

// Round UN3: 200 seeded edits on the painted town (whose house blocks hold parcels wide enough
// for a house's lot): blocks zoned with every land use or erased, undo, houses, row houses,
// kiosks and factories placed by growth on lots where one fits, buildings removed in any order.
// The book equals the book from nothing after every edit. No road edit: a street through a
// block of this town crosses built parcels behind their houses, which `PARCEL-43` fails with or
// without lots (`a_street_through_built_parcels_keeps_the_raster_from_nothing`); the open
// town's runs above carry road edits and takes. Returns the landings that cut a lot, by class.
fn painted_sequence() -> [u32; 4] {
    let mut core = painted_town();
    check(&mut core, "painted");
    let uses = [
        LandUse::ResidentialLow,
        LandUse::ResidentialMedium,
        LandUse::CommercialLow,
        LandUse::IndustrialLow,
    ];
    let (mut rng, mut lots) = (Seeded(0x5EED_0C1A_2026_1214), [0; 4]);
    let start = core.parcels.land_counters();
    let mut names = Vec::new();
    for r in 0..200 {
        core.adopt_book_and_seal_take();
        let x = CENTRES[rng.next(3) as usize];
        let z = CENTRES[rng.next(3) as usize];
        let name = match rng.next(9) {
            0 => {
                let value = match rng.next(5) {
                    4 => LineValue::Erase,
                    k => LineValue::Land(uses[k as usize]),
                };
                let p = [(x * 1000.0) as i64, (z * 1000.0) as i64];
                format!("{value:?} on ({x}, {z}) ({:?})", core.zone_block_at(p, value))
            }
            1 => format!("undo ({})", core.undo_action_internal()),
            2..=6 => {
                let free = grid_free(&core);
                if free.is_empty() {
                    "no free parcel".to_owned()
                } else {
                    let (key, land_use) = free[rng.next(free.len() as u64) as usize];
                    let (asset, class) = class_of(land_use);
                    let before = core.parcels.land_counters().lots;
                    let placed = execute(&mut core, &spawn_of(key, asset));
                    if core.parcels.land_counters().lots > before {
                        lots[class] += 1;
                    }
                    format!("{asset} on {key:#x} ({placed:?})")
                }
            }
            _ => {
                let n = core.allocator.buildings.len();
                if n == 0 {
                    "no building".to_owned()
                } else {
                    let index = rng.next(n as u64) as usize;
                    format!("building {index} removed ({})", core.bulldoze_building(index))
                }
            }
        };
        check(&mut core, &format!("painted {r}: {name}"));
        names.push(name);
    }
    let land = core.parcels.land_counters();
    assert!(land.built_added - start.built_added > 5, "buildings were placed: {names:?}");
    assert!(land.built_released > start.built_released, "buildings were released");
    lots
}



/// A street through built parcels behind their houses (`PARCEL-43`, found by round UN3's
/// painted sequence): every free house parcel of the painted town's house block built whole (no
/// lot), then a street across the block 24 m in from its east curb, through the backs of the
/// east row's parcels, and a built parcel of one new block only released (as a take does with
/// a house the street hits). Each built parcel the street crosses lies in both new blocks and
/// both entries paint it; the release cuts one block again, whose clear wipes the other's
/// texels: the zoned-land raster differs from one written from nothing (the free cut and the
/// keys do not).
#[test]
#[ignore = "PARCEL-43: a built parcel in two blocks is painted by both entries"]
fn a_street_through_built_parcels_keeps_the_raster_from_nothing() {
    let mut core = painted_town();
    let block = core.parcels.block_at([-100_000, -100_000]).unwrap().0;
    let entry = core.parcels.free_block(block).unwrap();
    let o = entry.origin;
    let houses: Vec<Vec<Point>> = (entry.free_parcels().iter().zip(&entry.cut.land_use))
        .filter(|(_, u)| **u == Some(LandUse::ResidentialLow))
        .map(|(p, _)| p.polygon.iter().map(|q| [q[0] + o[0], q[1] + o[1]]).collect())
        .collect();
    assert!(houses.len() > 4, "the house block's parcels");
    let mut ids = Vec::new();
    for polygon in houses {
        let land_use = LandUse::ResidentialLow;
        ids.push(core.parcels.add_built(BuiltRecord { polygon, land_use, build_generation: 0 }));
        check(&mut core, "a parcel built whole");
    }
    assert_eq!(try_commit(&mut core, (-79.0, -150.0), (-79.0, -50.0)), None, "the street");
    core.adopt_book_and_seal_take();
    check(&mut core, "the street");
    let book = &core.parcels;
    let blocks = |id| book.blocks_of_built(&book.built().get(id).unwrap().polygon).len();
    let crossed = ids.iter().filter(|&&id| blocks(id) > 1).count();
    let lone = *ids.iter().find(|&&id| blocks(id) == 1).expect("a parcel of one block");
    assert!(crossed > 0, "the street crosses built parcels");
    assert!(core.parcels.release_built(lone).is_some(), "released");
    check(&mut core, "a parcel of one block released");
}
