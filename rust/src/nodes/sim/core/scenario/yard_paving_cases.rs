// SPDX-License-Identifier: GPL-3.0-or-later

//! The yards of shops and factories (`PARCEL-42` round YD2, `docs/parcels.md` 21.36 step 1): on
//! level ground a generated plot paves its whole land and two neighbours' lands meet on the
//! book's own vertices; on a slope a yard paves only the sides whose ground is smooth enough and
//! no paved piece holds a step steeper than the bar; a yard is resolved again when a neighbour is
//! placed or released, a road or the terrain beside it is edited, and through an undo or a redo,
//! to what a load resolves; the allocator's lands follow its swap-remove; and the yards come out
//! the same on one worker and on eight. Round YD3: the paving reaches a line with no border or a
//! fence and stops `GROUND_STRIP_MM` short of a line that carries a hedge, the land's own or a
//! neighbour's, following its neighbours' placements and releases.

mod index_follow;

use super::commit_road;
use super::generated_plot_fixtures::in_pool;
use super::parcel_save_fixtures::saved_and_loaded;
use super::*;
use crate::nodes::sim::core::street_scene::{add_street, blank_world, grow_full, plane};
use crate::simulation::buildings::allocator::paving::{
    FRONT, WHOLE, YardScratch, YardTest, resolve_yard,
};
use crate::simulation::parcels::frontage::LineValue;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::plot::{GROUND_STRIP_MM, Recipe};
use crate::simulation::terrain::graded::{GradedSurface, LatticeBlock};

// One building's yard: its index, its land (world millimetres), the sides it paved and its
// surfaces after the recipe's, in world millimetres.
#[derive(Debug, PartialEq)]
struct Yard {
    building: usize,
    land: Vec<[i64; 2]>,
    sides: u8,
    surfaces: Vec<Vec<[i64; 2]>>,
}

fn mm(v: f32) -> i64 {
    (f64::from(v) * 1000.0).round() as i64
}

// Every building with a yard, in building order.
fn yards(core: &SimCore) -> Vec<Yard> {
    (0..core.allocator.buildings.len())
        .filter_map(|building| {
            let inputs = core.allocator.yard_inputs(building)?;
            let site = &core.allocator.building_sites[building];
            let kept = site.surfaces.len() - usize::from(site.yard.surfaces);
            let surfaces = (site.surfaces[kept..].iter())
                .map(|s| s.vertices_world.iter().map(|p| [mm(p.x), mm(p.y)]).collect())
                .collect();
            Some(Yard { building, land: inputs.land.to_vec(), sides: site.yard.sides, surfaces })
        })
        .collect()
}

// What every check of the round asks after an edit is published (the book's job adopted, as
// the next frame does): no yard differs from a fresh resolve, the allocator's lands are the
// book's.
fn assert_current(core: &mut SimCore, name: &str) {
    core.adopt_book_and_seal_take();
    let stale = core.stale_yards();
    assert!(stale.is_empty(), "{name}: stale yards {stale:?}");
    assert_eq!(core.allocator.built_land_drift(&core.parcels), None, "{name}: the lands");
}

// The yards a load gives `live`: equal to the live ones.
fn assert_load_alike(live: &mut SimCore, name: &str) {
    let loaded = saved_and_loaded(live, name);
    assert_eq!(yards(live), yards(&loaded), "{name}: the yards after a load");
}

// The longest stretch of `a`'s sides lying on `b`'s (exactly collinear, overlapping), as its two
// end points; `None` under 1 m.
fn shared_stretch(a: &[[i64; 2]], b: &[[i64; 2]]) -> Option<[[i64; 2]; 2]> {
    let cross = |o: [i64; 2], p: [i64; 2], q: [i64; 2]| {
        i128::from(p[0] - o[0]) * i128::from(q[1] - o[1])
            - i128::from(p[1] - o[1]) * i128::from(q[0] - o[0])
    };
    let dot = |o: [i64; 2], p: [i64; 2], q: [i64; 2]| {
        i128::from(p[0] - o[0]) * i128::from(q[0] - o[0])
            + i128::from(p[1] - o[1]) * i128::from(q[1] - o[1])
    };
    let mut best: Option<(f64, [[i64; 2]; 2])> = None;
    for i in 0..a.len() {
        let (p, q) = (a[i], a[(i + 1) % a.len()]);
        let length2 = dot(p, q, q);
        for j in 0..b.len() {
            let (r, t) = (b[j], b[(j + 1) % b.len()]);
            if length2 == 0 || cross(p, q, r) != 0 || cross(p, q, t) != 0 {
                continue;
            }
            // the overlap of `p -> q` with `r -t` along `p -> q`: each end a point of the four
            let (sr, st) = (dot(p, q, r), dot(p, q, t));
            let (near, far) = if sr <= st { ((sr, r), (st, t)) } else { ((st, t), (sr, r)) };
            let lo = if near.0 > 0 { near } else { (0, p) };
            let hi = if far.0 < length2 { far } else { (length2, q) };
            if hi.0 <= lo.0 {
                continue;
            }
            let d = [(hi.1[0] - lo.1[0]) as f64, (hi.1[1] - lo.1[1]) as f64];
            let length = d[0].hypot(d[1]);
            if length >= 1_000.0 && best.is_none_or(|(l, _)| length > l) {
                best = Some((length, [lo.1, hi.1]));
            }
        }
    }
    best.map(|(_, ends)| ends)
}

// A corner of a polygon's box: `box_mm(p, 0)` its least `x` and `y`, `box_mm(p, 1)` its
// greatest.
fn box_mm(polygon: &[[i64; 2]], k: usize) -> [i64; 2] {
    let pick = |a: i64, b: i64| if k == 0 { a.min(b) } else { a.max(b) };
    polygon.iter().fold(polygon[0], |c, p| [pick(c[0], p[0]), pick(c[1], p[1])])
}

// The least distance, millimetres, from a vertex of the yard's paving (its surfaces after the
// recipe's) to the line `x` = `at` (world millimetres): 0 where the paving reaches a line there.
fn gap_to_x(yard: &Yard, at: i64) -> i64 {
    (yard.surfaces.iter().flatten()).map(|p| (p[0] - at).abs()).min().unwrap()
}

// A fenced factory's street line (the least `y` of its land, the street along `x`): its yard
// stops at the fence's street row, `STREET_INSET_MM` in (decided by the coordinator on
// 2026-12-12 for the user's review), and its recipe's drive still reaches the street line
// through an opening of the fence (the gate's posts on the row, the drive between them).
fn assert_street_fence(core: &SimCore, handle: u64, name: &str) {
    use crate::simulation::parcels::plot::border::STREET_INSET_MM;
    let yard = yard_of(core, handle);
    let street = box_mm(&yard.land, 0)[1];
    let nearest = (yard.surfaces.iter().flatten()).map(|p| p[1] - street).min();
    assert_eq!(nearest, Some(STREET_INSET_MM), "{name}: the yard stops at the street fence");
    let site = &core.allocator.building_sites[yard.building];
    let kept = site.surfaces.len() - usize::from(site.yard.surfaces);
    let plan = &core.lot_fences.plans[&core.allocator.buildings[yard.building].parcel_id.raw()].plan;
    let row = street + STREET_INSET_MM;
    let through = site.surfaces[..kept].iter().any(|s| {
        let v: Vec<[i64; 2]> = s.vertices_world.iter().map(|p| [mm(p.x), mm(p.y)]).collect();
        let reaches = v.iter().any(|p| (p[1] - street).abs() <= 1);
        let (lo, hi) = (box_mm(&v, 0)[0], box_mm(&v, 1)[0]);
        reaches
            && plan.openings.iter().any(|(a, b)| {
                (a[1] - row).abs() <= 2 && (b[1] - row).abs() <= 2 && a[0].min(b[0]) < hi && a[0].max(b[0]) > lo
            })
    });
    assert!(through, "{name}: the drive reaches the street through the gate");
}

// The yard of the building of `handle` (its bits).
fn yard_of(core: &SimCore, handle: u64) -> Yard {
    (yards(core).into_iter())
        .find(|y| core.allocator.building_handles.handle(y.building).to_bits() == handle)
        .expect("a yard")
}

// Two lands' shared lines: each pair of yards whose lands share a stretch, with its ends.
fn shared_lines(yards: &[Yard]) -> Vec<(usize, usize, [[i64; 2]; 2])> {
    let mut lines = Vec::new();
    for (x, a) in yards.iter().enumerate() {
        for (y, b) in yards.iter().enumerate().skip(x + 1) {
            if let Some(ends) = shared_stretch(&a.land, &b.land) {
                lines.push((x, y, ends));
            }
        }
    }
    lines
}

// The steepest step, metres, between two neighbouring lattice points (along an axis) that both
// lie inside one of `yard`'s pieces (its surfaces after the pad's), on the drawn ground.
fn steepest_paved_step(core: &SimCore, yard: &Yard) -> f64 {
    use crate::simulation::parcels::geom::{Place, point_in_polygon};
    let pieces = if yard.sides & WHOLE != 0 { &yard.surfaces[..] } else { &yard.surfaces[1..] };
    core.with_graded_surface(|surface, scratch| {
        let mut block = Box::<LatticeBlock>::default();
        let mut steepest = 0.0f64;
        for piece in pieces {
            let inside = |i: i64, j: i64| point_in_polygon(piece, [i * 500, j * 500]) == Place::Inside;
            let lo = [0, 1].map(|k| piece.iter().map(|p| p[k]).min().unwrap().div_euclid(500));
            let hi = [0, 1].map(|k| piece.iter().map(|p| p[k]).max().unwrap().div_euclid(500) + 1);
            for j in lo[1]..=hi[1] {
                for i in lo[0]..=hi[0] {
                    if !inside(i, j) {
                        continue;
                    }
                    let h = surface.ground_at_lattice([i, j], &mut block, scratch);
                    for [di, dj] in [[1, 0], [0, 1]] {
                        if inside(i + di, j + dj) {
                            let next = surface.ground_at_lattice([i + di, j + dj], &mut block, scratch);
                            steepest = steepest.max((next - h).abs());
                        }
                    }
                }
            }
        }
        steepest
    })
}

// A blank world on `gradient` with one street along x from -80 to 80 m, its north side zoned
// for shops west of the middle and for industry east of it, its south side the other way, the
// zoned land grown full.
fn grown_street(gradient: Vector2) -> SimCore {
    let mut core = blank_world(|core| plane(core, gradient));
    crate::simulation::buildings::allocator::placement::parcel_slot::fixtures::install_stock(&mut core);
    add_street(&mut core, &[Vector2::new(-80.0, 0.0), Vector2::new(80.0, 0.0)]).expect("the street");
    core.adopt_book_and_seal_take();
    for (land_use, from, to, z) in [
        (LandUse::CommercialLow, -75.0, -2.0, 12.0),
        (LandUse::IndustrialLow, 2.0, 75.0, 12.0),
        (LandUse::IndustrialLow, -75.0, -2.0, -12.0),
        (LandUse::CommercialLow, 2.0, 75.0, -12.0),
    ] {
        let at = |x: f32| [(x * 1000.0) as i64, (z * 1000.0) as i64];
        let done = core.zone_stretch(at(from), at(to), LineValue::Land(land_use));
        assert!(matches!(done, Some(Ok(_))), "{land_use:?}: {done:?}");
    }
    core.adopt_book_and_seal_take();
    let (placed, _) = grow_full(&mut core);
    assert!(placed >= 4, "the street grows: {placed}");
    core
}

// Whether the building of the yard is a shop (else a factory).
fn is_shop(core: &SimCore, yard: &Yard) -> bool {
    let site = core.allocator.site_of(yard.building).unwrap();
    Recipe::serving(site.asset) == Some(Recipe::Shop)
}

/// Rounds YD2 and YD3 on level ground: every shop and factory on a generated plot paves its
/// whole land but the strip inside a line with a hedge. A shop here stands beside shops and free
/// land only: its one surface is the book's polygon to the millimetre (so the paved area is the
/// land less the building, exactly), and two shops' lands share their line on the same integer
/// vertices, no gap and no overlap. A factory with no fence family registered lays the hedge on
/// every line, its street row included: its one surface is its land less `GROUND_STRIP_MM` inside
/// each of its sides (the street on the same integer lattice). The yards are current and a load
/// gives the same.
#[test]
fn on_level_ground_a_yard_paves_its_whole_land_on_the_books_vertices() {
    let mut core = grown_street(Vector2::ZERO);
    let found = yards(&core);
    assert!(found.len() >= 4, "shops and factories: {}", found.len());
    let (shops, factories): (Vec<&Yard>, Vec<&Yard>) = found.iter().partition(|y| is_shop(&core, y));
    assert!(!shops.is_empty() && !factories.is_empty(), "both kinds");
    for yard in &shops {
        assert_eq!(yard.sides & WHOLE, WHOLE, "{yard:?}");
        assert_eq!(yard.surfaces, vec![yard.land.clone()], "the land whole: {yard:?}");
    }
    // the street's lands are rectangles on the axes: the strip moves each side in exactly
    for yard in &factories {
        assert_eq!(yard.sides & WHOLE, WHOLE, "{yard:?}");
        let (lo, hi) = (box_mm(&yard.land, 0), box_mm(&yard.land, 1));
        let s = GROUND_STRIP_MM;
        let inset = vec![[lo[0] + s, lo[1] + s], [hi[0] - s, lo[1] + s], [hi[0] - s, hi[1] - s], [lo[0] + s, hi[1] - s]];
        assert_eq!(yard.land.len(), 4, "{yard:?}");
        assert_eq!(yard.surfaces, vec![inset], "the land less the strip: {yard:?}");
    }
    let shop_yards: Vec<Yard> = (shops.iter())
        .map(|y| Yard { building: y.building, land: y.land.clone(), sides: y.sides, surfaces: y.surfaces.clone() })
        .collect();
    let lines = shared_lines(&shop_yards);
    let found = shop_yards;
    assert!(!lines.is_empty(), "neighbouring shops");
    // the shared stretch lies exactly on both surfaces' sides (integer collinear), each end a
    // vertex of one of them
    for (a, b, ends) in lines {
        assert_eq!(shared_stretch(&found[a].surfaces[0], &found[b].surfaces[0]), Some(ends));
        for end in ends {
            assert!(found[a].surfaces[0].contains(&end) || found[b].surfaces[0].contains(&end));
        }
    }
    assert_current(&mut core, "level");
    assert_load_alike(&mut core, "yd2_level");
}

/// Round YD2 on a slope (8 % across the street): a yard paves only sides whose ground is smooth
/// enough; on every paved piece no two neighbouring lattice points of the drawn ground differ by
/// more than the slope bar's 60 mm; a side that fails is not paved; the lots stand as they do
/// without yards.
#[test]
fn on_a_slope_a_yard_paves_only_its_smooth_sides() {
    let mut core = grown_street(Vector2::new(0.0, 0.08));
    let found = yards(&core);
    assert!(!found.is_empty());
    for yard in &found {
        let inputs = core.allocator.yard_inputs(yard.building).unwrap();
        let smooth = core.with_graded_surface(|surface, _| {
            resolve_yard(surface, &inputs, YardTest::Smooth, &mut YardScratch::default()).0
        });
        assert_eq!(yard.sides & !smooth, 0, "nothing paved beyond a failing side: {yard:?}");
        let step = steepest_paved_step(&core, yard);
        assert!(step <= 0.060 + 1.0e-6, "a paved step of {step} m: {yard:?}");
    }
    assert_current(&mut core, "slope");
}

/// `PARCEL-51`: a load's yard resolve (`SimCore::resolve_all_yards`) reads every lattice point
/// through a query index of the loaded world, none by the gather reference's preparation of a
/// point alone, and lays the yards the publications laid.
#[test]
fn a_loads_yards_are_read_through_the_query_index() {
    let mut core = grown_street(Vector2::new(0.0, 0.08));
    let before = yards(&core);
    let counts = core.resolve_all_yards();
    assert!(counts.readings > 0, "the yards read their land: {counts:?}");
    assert_eq!(counts.unindexed, 0, "{counts:?}");
    assert_eq!(counts.changed, 0, "{counts:?}");
    assert_eq!(yards(&core), before);
}

/// `PARCEL-52`: a yard's resolve finds the moved pad points of each 64 m tile it reads once,
/// however many 8 m blocks of the tile it reads, when its scratch has to find them itself: on
/// the gather reference here, as in a publication while site changes wait for it.
#[test]
fn a_yard_finds_each_tiles_pad_walls_once() {
    let core = grown_street(Vector2::new(0.0, 0.08));
    let surface = GradedSurface {
        terrain: &core.heightmap,
        roadbed: &core.transit_network.roadbed,
        sites: &core.allocator,
        query_index: None,
    };
    let (mut finds, mut readings) = (0, 0);
    for yard in yards(&core) {
        let inputs = core.allocator.yard_inputs(yard.building).unwrap();
        let mut scratch = YardScratch::default();
        let (_, read, _) = resolve_yard(&surface, &inputs, YardTest::Smooth, &mut scratch);
        // the 64 m tiles the land's readings lie in: its box grown past their reach
        let (low, high) = (box_mm(&yard.land, 0), box_mm(&yard.land, 1));
        let [across, along] = [0, 1].map(|k| {
            (high[k] + 1_000).div_euclid(64_000) - (low[k] - 1_000).div_euclid(64_000) + 1
        });
        let tiles = (across * along) as u32;
        assert!(tiles <= 4, "a land of the street lies in at most four tiles: {yard:?}");
        let found = scratch.pad_wall_finds();
        assert!(found <= tiles, "{found} finds over {tiles} tiles and {read} readings: {yard:?}");
        finds += found;
        readings += read;
    }
    assert!(finds > 0 && readings > 1_000, "{finds} finds, {readings} readings");
}

/// Round YD2: a yard is resolved again, to what a load gives, when its neighbour is released and
/// the release undone (the allocator's lands through the swap-remove), when a road beside it is
/// edited and the edit undone, and when the terrain beside it is raised (one side fails, the
/// others stay paved), undone and redone.
#[test]
fn a_yard_is_resolved_again_by_its_neighbours_roads_and_terrain() {
    let mut core = grown_street(Vector2::ZERO);
    let before = yards(&core);
    // a neighbour released: its land free again, the others' yards current
    let first = before[0].building;
    assert!(core.bulldoze_building(first));
    core.adopt_book_and_seal_take();
    assert_current(&mut core, "released");
    assert_load_alike(&mut core, "yd2_released");
    assert!(core.undo_action_internal(), "the release undone");
    assert_current(&mut core, "release undone");
    assert_eq!(yards(&core).len(), before.len(), "the building back");
    // a road beside the yards and its undo
    commit_road(&mut core, (-40.0, 60.0), (40.0, 60.0));
    assert_current(&mut core, "road beside");
    assert!(core.undo_action_internal(), "the road undone");
    assert_current(&mut core, "road undone");
    // the terrain raised behind one yard (the player's raise brush, 12 m, strong, one second, 3 m
    // inside its back): its back side fails, its front stays paved
    let yard = &yards(&core)[0];
    let facing = core.allocator.yard_inputs(yard.building).unwrap().facing;
    let points: Vec<Vector2> = (yard.land.iter())
        .map(|p| Vector2::new(p[0] as f32 / 1000.0, p[1] as f32 / 1000.0))
        .collect();
    let centre = points.iter().fold(Vector2::ZERO, |s, &p| s + p) / points.len() as f32;
    let back = points.iter().map(|p| p.dot(facing)).fold(f32::INFINITY, f32::min);
    let building = yard.building;
    use crate::nodes::sim::editing::TerrainBrushMode;
    let at = centre + facing * (back + 3.0 - centre.dot(facing));
    core.begin_game_terrain_stroke(TerrainBrushMode::Raise, at, 12.0, 2.0, Vector3::ZERO, Vector3::ZERO);
    core.game_terrain_stroke_step(at, 1.0);
    assert!(core.finish_game_terrain_stroke(), "the stroke changed the ground");
    assert_current(&mut core, "terrain raised");
    let raised = core.allocator.building_sites[building].yard.sides;
    assert_eq!(raised & WHOLE, 0, "the raised side fails: {raised:#b}");
    assert_ne!(raised & FRONT, 0, "the front stays paved: {raised:#b}");
    assert_load_alike(&mut core, "yd2_raised");
    assert!(core.undo_action_internal(), "the terrain undone");
    assert_current(&mut core, "terrain undone");
    assert_eq!(core.allocator.building_sites[building].yard.sides & WHOLE, WHOLE);
    assert!(core.redo_terrain_action_internal(), "the terrain redone");
    assert_current(&mut core, "terrain redone");
    assert_eq!(core.allocator.building_sites[building].yard.sides, raised);
}

/// Round YD2: the street grown on one worker and on eight gives the same yards, bit for bit.
#[test]
fn yards_are_alike_on_one_worker_and_on_eight() {
    let one = in_pool(1, || yards(&grown_street(Vector2::new(0.0, 0.02))));
    let eight = in_pool(8, || yards(&grown_street(Vector2::new(0.0, 0.02))));
    assert_eq!(one, eight);
}

/// Round YD3, a shop beside a house across the land uses' 5 mm seam (the user, 2026-12-12): the
/// house's hedge stands on the line they share, and the shop's paving stops `GROUND_STRIP_MM`
/// short of that line only, reaching its street line and its line toward the free land east of
/// it. Built in both orders: the same yards bit for bit, each current and as a load gives them.
/// The shop alone first paves to the seam (a line toward free land); the house placed there
/// makes it retreat; the house released, it returns; the release undone, it retreats again.
#[test]
fn a_shop_stops_short_of_a_house_hedge_and_follows_the_house() {
    use super::border_fixtures::{across_the_seam, build, check_borders, mixed_street, remove};
    use crate::simulation::buildings::allocator::placement::parcel_slot::fixtures::{HOUSE, KIOSK};
    let mut states = Vec::new();
    for shop_first in [true, false] {
        let name = format!("house seam, the shop first {shop_first}");
        let mut core = mixed_street();
        let at = across_the_seam(&core);
        let (shop, house) = if shop_first {
            let shop = build(&mut core, KIOSK, at[0]);
            assert_current(&mut core, &format!("{name}: the shop alone"));
            assert_eq!(gap_to_x(&yard_of(&core, shop), 0), 0, "{name}: to the free land's line");
            (shop, build(&mut core, HOUSE, at[1]))
        } else {
            let house = build(&mut core, HOUSE, at[1]);
            (build(&mut core, KIOSK, at[0]), house)
        };
        check_borders(&core, &name);
        assert_current(&mut core, &name);
        let yard = yard_of(&core, shop);
        let (lo, hi) = (box_mm(&yard.land, 0), box_mm(&yard.land, 1));
        assert_eq!(lo[0], 0, "{name}: the shop's land at the seam");
        // the house's hedge on its line 5 mm west of the shop's, across the seam; the shop's
        // land meets the seam on a step of 5 mm, and the strip is taken from its hedged edge
        let gap = gap_to_x(&yard, 0);
        assert!((GROUND_STRIP_MM..=GROUND_STRIP_MM + 5).contains(&gap), "{name}: a strip short of the hedge: {gap} {yard:?}");
        assert_eq!(gap_to_x(&yard, hi[0]), 0, "{name}: to the line toward free land");
        let street = (yard.surfaces.iter().flatten()).map(|p| p[1]).min();
        assert_eq!(street, Some(lo[1]), "{name}: to the street line");
        assert_load_alike(&mut core, &format!("yd3_house_{shop_first}"));
        states.push(yards(&core).into_iter().map(|y| (y.land, y.sides, y.surfaces)).collect::<Vec<_>>());
        if shop_first {
            remove(&mut core, house);
            assert_current(&mut core, &format!("{name}: the house released"));
            assert_eq!(gap_to_x(&yard_of(&core, shop), 0), 0, "{name}: back to the line");
            assert!(core.undo_action_internal(), "{name}: the release undone");
            assert_current(&mut core, &format!("{name}: the release undone"));
            assert_eq!(gap_to_x(&yard_of(&core, shop), 0), gap, "{name}: short again");
            check_borders(&core, &format!("{name}: the release undone"));
        }
    }
    assert_eq!(states[0], states[1], "the same yards in both orders");
}

/// Round YD3 with the fence family registered (the user, 2026-12-12: "if factories there should
/// be fance between"): a factory beside a factory and a factory beside a shop across the seam,
/// built in both orders: one fence on the shared line, and both yards pave to it (the fence on
/// the paving's edge, `check_fences`); a factory's yard stops at its street fence and its drive
/// reaches the street through the gate; a shop beside a row house (neither lays a border): both
/// pave to their shared line. Each state current and as a load gives it; the same yards in both
/// orders.
#[test]
fn a_fenced_line_and_a_bare_line_are_paved_to() {
    use super::fence_fixtures::{check_fences, with_fence};
    use super::generated_industry_fixtures::{FACTORIES, at_the_seam, build, picked, street_zoned};
    use crate::simulation::buildings::allocator::placement::parcel_slot::fixtures::{KIOSK, ROW};
    let [machinery, food] = FACTORIES;
    // two factories side by side
    let mut states = Vec::new();
    for (first, second) in [(machinery, food), (food, machinery)] {
        let name = format!("two factories, {first} first");
        let mut core = street_zoned(&[(LandUse::IndustrialLow, -75.0, 75.0)]);
        with_fence(&mut core);
        let at = [0.0, 30.0];
        let (slot, a) = picked(&core, first, LandUse::IndustrialLow, at).expect("the first");
        let (one, _) = build(&mut core, slot, &name);
        let (slot, b) = picked(&core, second, LandUse::IndustrialLow, at).expect("the second");
        let (two, _) = build(&mut core, slot, &name);
        check_fences(&core, &name);
        assert_current(&mut core, &name);
        // the line they share: the greatest x of the western land, the least of the eastern
        let (west, east) = if box_mm(&a, 1)[0] <= box_mm(&b, 0)[0] { (one, two) } else { (two, one) };
        let line = box_mm(&yard_of(&core, west).land, 1)[0];
        assert_eq!(line, box_mm(&yard_of(&core, east).land, 0)[0], "{name}: one line");
        assert_eq!(gap_to_x(&yard_of(&core, west), line), 0, "{name}: the west yard to the fence");
        assert_eq!(gap_to_x(&yard_of(&core, east), line), 0, "{name}: the east yard to the fence");
        assert_street_fence(&core, one, &name);
        assert_street_fence(&core, two, &name);
        assert_load_alike(&mut core, &format!("yd3_factories_{}", states.len()));
        let mut found: Vec<_> = yards(&core).into_iter().map(|y| (y.land, y.sides, y.surfaces)).collect();
        found.sort();
        states.push(found);
    }
    assert_eq!(states[0], states[1], "two factories: the same yards in both orders");
    // a factory and a shop across the seam
    let mut states = Vec::new();
    for factory_first in [true, false] {
        let name = format!("shop seam, the factory first {factory_first}");
        let mut core = street_zoned(&[(LandUse::IndustrialLow, -60.0, 0.0), (LandUse::CommercialLow, 0.0, 75.0)]);
        with_fence(&mut core);
        let factory = |core: &SimCore| picked(core, machinery, LandUse::IndustrialLow, [-30.0, 30.0]).expect("a factory").0;
        let shop = |core: &SimCore| at_the_seam(core, KIOSK, LandUse::CommercialLow).expect("a shop").0;
        let (f, s) = if factory_first {
            let slot = factory(&core);
            let f = build(&mut core, slot, &name).0;
            let slot = shop(&core);
            (f, build(&mut core, slot, &name).0)
        } else {
            let slot = shop(&core);
            let s = build(&mut core, slot, &name).0;
            let slot = factory(&core);
            (build(&mut core, slot, &name).0, s)
        };
        check_fences(&core, &name);
        assert_current(&mut core, &name);
        assert_eq!(gap_to_x(&yard_of(&core, f), -5), 0, "{name}: the factory to its fence");
        assert_street_fence(&core, f, &name);
        assert_eq!(gap_to_x(&yard_of(&core, s), 0), 0, "{name}: the shop to the factory's fence");
        assert_load_alike(&mut core, &format!("yd3_shop_factory_{factory_first}"));
        states.push(yards(&core).into_iter().map(|y| (y.land, y.sides, y.surfaces)).collect::<Vec<_>>());
    }
    assert_eq!(states[0].len(), 2);
    let sorted = |mut v: Vec<_>| { v.sort(); v };
    assert_eq!(sorted(states[0].clone()), sorted(states[1].clone()), "factory and shop: both orders");
    // a shop beside a row house across the seam: no border between them
    let name = "row seam";
    let mut core = street_zoned(&[(LandUse::ResidentialMedium, -75.0, 0.0), (LandUse::CommercialLow, 0.0, 75.0)]);
    core.replace_asset_registry(crate::simulation::buildings::allocator::placement::parcel_slot::row_fixtures::row_entries());
    let (slot, _) = picked(&core, ROW, LandUse::ResidentialMedium, [-30.0, 30.0]).expect("a row");
    build(&mut core, slot, name);
    let shop = at_the_seam(&core, KIOSK, LandUse::CommercialLow).expect("a shop").0;
    let (s, _) = build(&mut core, shop, name);
    assert_current(&mut core, name);
    assert_eq!(gap_to_x(&yard_of(&core, s), 0), 0, "{name}: the shop to the row's line");
    assert_load_alike(&mut core, "yd3_row");
}

/// Round YD3, a factory in a pack with no fence family (its border the hedge) beside a shop across
/// the seam, the shop built first: the shop's paving, first to the seam, stops a strip short of
/// the factory's hedge once the factory stands, and every border holds; the shop released, the
/// factory's hedge stands on the whole line.
#[test]
fn a_shop_stops_short_of_a_factory_hedge() {
    use super::border_fixtures::check_borders;
    use super::generated_industry_fixtures::{FACTORIES, at_the_seam, build, picked, street_zoned};
    use crate::simulation::buildings::allocator::placement::parcel_slot::fixtures::KIOSK;
    let name = "hedged factory";
    let mut core = street_zoned(&[(LandUse::IndustrialLow, -60.0, 0.0), (LandUse::CommercialLow, 0.0, 75.0)]);
    let slot = at_the_seam(&core, KIOSK, LandUse::CommercialLow).expect("a shop").0;
    let (s, _) = build(&mut core, slot, name);
    assert_eq!(gap_to_x(&yard_of(&core, s), 0), 0, "{name}: the shop alone to the seam");
    let slot = picked(&core, FACTORIES[0], LandUse::IndustrialLow, [-30.0, 30.0]).expect("a factory").0;
    build(&mut core, slot, name);
    assert_current(&mut core, name);
    let gap = gap_to_x(&yard_of(&core, s), 0);
    assert!((GROUND_STRIP_MM..=GROUND_STRIP_MM + 5).contains(&gap), "{name}: short of the hedge: {gap}");
    crate::nodes::sim::core::scenario::border_fixtures::remove(&mut core, s);
    assert_current(&mut core, &format!("{name}: the shop released"));
    check_borders(&core, &format!("{name}: the shop released"));
}
