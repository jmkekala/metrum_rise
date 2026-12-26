// SPDX-License-Identifier: GPL-3.0-or-later

//! The yard props of houses on generated plots in the running game (`PARCEL-13` round P13x,
//! `docs/parcels.md` sections 21.3 step 9 and 21.33), with the yard props' test pack registered
//! (`godot/tests/mods/yard-props`): the painted town grown a day, every prop checked in the world
//! by an independent `f64` checker (behind its house, inside its parcel 2 m from every edge, off
//! the house's box grown 2 m and off the other prop), no plant on a grown footprint; the props
//! the same after a save and a load, an asset reload, a neighbour's removal, a removal and its
//! undo, on one worker and on eight; and nothing they add to the town's growth or its save. The
//! slope rule on a hillside block of houses.

use super::border_cases::reload;
use super::generated_industry_cases::picked;
use super::generated_plot_cases::in_pool;
use super::parcel_cases::{hour_hash, run_hours};
use super::save_cases::{save, save_and_load};
use super::*;
use crate::assets::AssetManifest;
use crate::nodes::sim::core::lot_fences::{FENCE_STRIDE, YARD_PIECE_BASE};
use crate::simulation::buildings::allocator::{LandId, LandKind};
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::plot::AssetPlots;
use crate::simulation::parcels::plot::GROUND_STRIP_MM;
use crate::simulation::parcels::plot::yard_props::{BUILDING_CLEAR_MM, YardPlan};

macro_rules! yard_pack {
    ($($id:literal),* $(,)?) => {
        [$(($id, include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../godot/tests/mods/yard-props/assets/",
            $id,
            "/asset.toml"
        )))),*]
    };
}

// The yard props' test pack's manifests.
const YARD_PACK: [(&str, &str); 4] = yard_pack!(
    "prop.yard.grillikatos",
    "prop.yard.leikkimokki",
    "prop.yard.pihakeinu",
    "prop.yard.trampoliini",
);

/// Registers the yard props' test pack beside the core's assets.
pub(super) fn with_yard_props(core: &mut SimCore) {
    for (_, text) in YARD_PACK {
        let manifest: AssetManifest = text.parse().unwrap();
        core.allocator
            .registry
            .register("yard-props", manifest, String::new());
    }
    assert_eq!(core.allocator.registry.yard_prop_ids().count(), 4);
}

// Every house's props by parcel: (parcel, generation, plan), comparable across a save and a
// load, a reload or another pool.
pub(super) fn props(core: &SimCore) -> Vec<(u64, u32, YardPlan)> {
    let mut out: Vec<_> = (core.lot_fences.yards.iter())
        .map(|(&k, y)| (k, y.generation, y.plan))
        .collect();
    out.sort_by_key(|p| p.0);
    out
}

// The yard props' rows of every chunk, as bits, sorted (the rows built first).
pub(super) fn prop_rows(core: &mut SimCore) -> Vec<Vec<u32>> {
    while core.lot_fences.has_dirty() {
        core.build_lot_fences();
    }
    let mut rows: Vec<Vec<u32>> = (core.lot_fences.publication().chunks.values())
        .flat_map(|c| {
            (c.rows().chunks(FENCE_STRIDE))
                .filter(|r| r[12] >= YARD_PIECE_BASE)
                .map(|r| r.iter().map(|v| v.to_bits()).collect())
                .collect::<Vec<_>>()
        })
        .collect();
    rows.sort();
    rows
}

/// What a town's yard props are: the item-10 counts of round P13x.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct YardCounts {
    /// Houses on generated plots of the house recipe.
    pub houses: usize,
    /// Houses with 0, 1 and 2 props standing.
    pub standing: [usize; 3],
    /// Houses the share asked 0, 1 and 2 of.
    pub wanted: [usize; 3],
    /// Props by kind (the registry's order) and variant.
    pub by_kind: [[usize; 2]; 4],
    /// Props standing at their first pose, at a later one, and wanted props that found none.
    pub poses: [usize; 3],
    /// Refusals by cause (`YardRefusal`).
    pub refused: [usize; 5],
    /// Poses tried a wanted prop: the median and the greatest.
    pub tried: [u8; 2],
    /// Faults the world checker found.
    pub faults: usize,
    /// Houses whose kept props differ from their plan made again now (the ground moved).
    pub stale: usize,
}

// The houses on generated plots of the house recipe: (index, built id).
pub(super) fn houses(core: &SimCore) -> Vec<(usize, u64)> {
    (0..core.allocator.buildings.len())
        .filter_map(|i| {
            let b = &core.allocator.buildings[i];
            let LandKind::Built(id) = LandId::from_raw(b.parcel_id.raw()).kind() else {
                return None;
            };
            let site = core.allocator.site_of(i)?;
            let plots = site.asset.plots.as_ref()?.as_ref().ok()?;
            (site.is_generated() && matches!(**plots, AssetPlots::House(_))).then_some((i, id))
        })
        .collect()
}

// The projections of a convex quad on `axis`.
fn project(q: &[[f64; 2]; 4], axis: [f64; 2]) -> (f64, f64) {
    q.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| {
        let d = p[0] * axis[0] + p[1] * axis[1];
        (lo.min(d), hi.max(d))
    })
}

// Whether two convex quads share area (no edge normal of either separates them, a millimetre's
// slack for the corners' rounding).
fn overlap(a: &[[f64; 2]; 4], b: &[[f64; 2]; 4]) -> bool {
    for q in [a, b] {
        for i in 0..4 {
            let (p, r) = (q[i], q[(i + 1) % 4]);
            let axis = [p[1] - r[1], r[0] - p[0]];
            let len = axis[0].hypot(axis[1]);
            let axis = [axis[0] / len, axis[1] / len];
            let ((a0, a1), (b0, b1)) = (project(a, axis), project(b, axis));
            if a1 <= b0 + 0.001 || b1 <= a0 + 0.001 {
                return false;
            }
        }
    }
    true
}

// Whether `p` lies inside the ring (crossings of a ray along +x).
fn inside_ring(p: [f64; 2], ring: &[[f64; 2]]) -> bool {
    let n = ring.len();
    let mut inside = false;
    for i in 0..n {
        let (a, b) = (ring[i], ring[(i + 1) % n]);
        if (a[1] > p[1]) != (b[1] > p[1]) {
            let x = a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
            inside ^= p[0] < x;
        }
    }
    inside
}

// The least distance, metres, from `p` to the segment `a b`.
fn to_segment(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (e, q) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
    let t = ((q[0] * e[0] + q[1] * e[1]) / (e[0] * e[0] + e[1] * e[1])).clamp(0.0, 1.0);
    (q[0] - t * e[0]).hypot(q[1] - t * e[1])
}

/// The town's counts, every prop checked in the world: its grown footprint's corners inside the
/// parcel's polygon and at least `GROUND_STRIP_MM` from its every edge (and the edges from its
/// corners), off the house's box grown `BUILDING_CLEAR_MM` and off the other prop (a millimetre's
/// slack for the corners' rounding).
pub(super) fn yard_counts(core: &mut SimCore) -> YardCounts {
    use crate::nodes::simulation_node::vegetation_api::{inside_quad, yard_plan_of};
    let mut c = YardCounts::default();
    let mut tried = Vec::new();
    let strip = GROUND_STRIP_MM as f64 / 1000.0 - 0.001;
    for (index, id) in houses(core) {
        c.houses += 1;
        let b = &core.allocator.buildings[index];
        let key = (b.parcel_id.raw(), b.build_generation);
        // the plan made again on the ground as it is now: the kept one when props stand (a
        // differing one counted stale: the ground moved under it since), else the refused counts
        let Some(plan) = yard_plan_of(core, key) else {
            c.standing[0] += 1;
            continue;
        };
        let b = &core.allocator.buildings[index];
        let kept = core
            .lot_fences
            .yards
            .get(&key.0)
            .filter(|y| y.generation == key.1);
        let replanned = plan.props.iter().any(Option::is_some).then_some(plan);
        c.stale += usize::from(kept.map(|y| y.plan) != replanned);
        let plan = kept.map_or(plan, |y| y.plan);
        let standing: Vec<_> = plan.props.iter().flatten().copied().collect();
        c.standing[standing.len()] += 1;
        c.wanted[usize::from(plan.wanted)] += 1;
        for p in 0..usize::from(plan.wanted) {
            tried.push(plan.tried[p]);
            match plan.props[p] {
                Some(prop) if prop.pose == 0 => c.poses[0] += 1,
                Some(_) => c.poses[1] += 1,
                None => c.poses[2] += 1,
            }
        }
        for (k, r) in plan.refused.iter().enumerate() {
            c.refused[k] += usize::from(*r);
        }
        let Some(yard) = kept else {
            continue;
        };
        let polygon: Vec<[f64; 2]> = (core.parcels.built().get(id).unwrap().polygon.iter())
            .map(|p| [p[0] as f64 / 1000.0, p[1] as f64 / 1000.0])
            .collect();
        let site = core.allocator.site_of(index).unwrap();
        let AssetPlots::House(house) = &**site.asset.plots.as_ref().unwrap().as_ref().unwrap()
        else {
            unreachable!()
        };
        let form = b.plot_choice.unwrap().form().unwrap();
        let r = house.layout(form).building();
        let g = BUILDING_CLEAR_MM;
        let building = [
            [r[0] - g, r[1] - g],
            [r[2] + g, r[1] - g],
            [r[2] + g, r[3] + g],
            [r[0] - g, r[3] + g],
        ]
        .map(|p| yard.frame.to_world(p));
        let quads: Vec<[[f64; 2]; 4]> = (standing.iter())
            .map(|p| p.grown.map(|q| yard.frame.to_world(q)))
            .collect();
        for (k, (prop, quad)) in standing.iter().zip(&quads).enumerate() {
            c.by_kind[usize::from(prop.kind)][usize::from(prop.variant)] += 1;
            let n = polygon.len();
            let inside = quad.iter().all(|&q| {
                inside_ring(q, &polygon)
                    && (0..n).all(|i| to_segment(q, polygon[i], polygon[(i + 1) % n]) >= strip)
            }) && polygon.iter().all(|&v| {
                !inside_quad(quad, v)
                    && (0..4).all(|i| to_segment(v, quad[i], quad[(i + 1) % 4]) >= strip)
            });
            let clear = !overlap(quad, &building) && (k == 0 || !overlap(quad, &quads[0]));
            c.faults += usize::from(!inside || !clear);
        }
    }
    tried.sort_unstable();
    c.tried = [
        tried.get(tried.len() / 2).copied().unwrap_or(0),
        tried.last().copied().unwrap_or(0),
    ];
    c
}

// The painted town grown `hours` hours, with the yard props' pack or not.
pub(super) fn town(hours: u32, yard: bool) -> (GrowthScenario, Vec<u64>) {
    let mut town = GrowthScenario::starter_town();
    if yard {
        with_yard_props(&mut town.core);
    }
    let mut hashes = Vec::new();
    run_hours(
        &mut town,
        hours,
        |_| {},
        |core, _| {
            core.adopt_book_and_seal_take();
            hashes.push(hour_hash(core));
        },
    );
    town.core.adopt_book_and_seal_take();
    town.core.publish_pending_building_site_changes();
    (town, hashes)
}

/// Bars P13x-2, P13x-3 and P13x-4 on the painted town grown a day with the yard props' pack:
/// every prop passes the world checker, no plant stands on a grown footprint; the props and their
/// rows the same after an asset reload and after a save and a load; a neighbour's removal changes
/// no other house's props, and a removal's undo gives the house its props back.
#[test]
fn the_painted_town_lays_its_yard_props_and_rebuilds_them_on_every_path() {
    let (mut town, _) = town(24, true);
    let core = &mut town.core;
    let counts = yard_counts(core);
    let plants = crate::nodes::simulation_node::vegetation_api::plants_on_props(core);
    eprintln!("P13X town: {counts:?}; plants on grown footprints {plants}");
    assert!(
        counts.houses > 0 && counts.standing[1] + counts.standing[2] > 0,
        "{counts:?}"
    );
    assert_eq!(counts.faults, 0, "{counts:?}");
    assert_eq!(plants, 0, "no plant on a prop");
    let (before, rows) = (props(core), prop_rows(core));
    // an asset reload plans every house's props again: the same
    reload(core);
    assert_eq!(props(core), before, "the reload");
    assert_eq!(prop_rows(core), rows, "the reload's rows");
    // a save and a load: the same props and rows, planned from the loaded plots
    let path = std::env::temp_dir().join(format!("metrum-p13x-yard-{}.sqlite", std::process::id()));
    let mut loaded = save_and_load(core, &path);
    std::fs::remove_file(&path).unwrap();
    loaded.adopt_book_and_seal_take();
    loaded.publish_pending_building_site_changes();
    assert_eq!(props(&loaded), before, "the load");
    assert_eq!(prop_rows(&mut loaded), rows, "the load's rows");
    // a house with props removed: its props go, no other house's change; its undo gives them back
    let (index, key) = (houses(core).into_iter())
        .map(|(i, _)| (i, core.allocator.buildings[i].parcel_id.raw()))
        .find(|(_, k)| core.lot_fences.yards.contains_key(k))
        .expect("a house with props");
    let others =
        |core: &SimCore| -> Vec<_> { props(core).into_iter().filter(|p| p.0 != key).collect() };
    let rest = others(core);
    let plan = core.lot_fences.yards[&key].plan;
    assert!(core.bulldoze_building(index));
    core.adopt_book_and_seal_take();
    core.publish_pending_building_site_changes();
    assert!(
        !core.lot_fences.yards.contains_key(&key),
        "the removal takes its props"
    );
    assert_eq!(others(core), rest, "a neighbour's removal");
    assert!(core.undo_action_internal(), "the undo");
    core.adopt_book_and_seal_take();
    core.publish_pending_building_site_changes();
    let back = core.lot_fences.yards.get(&key).map(|y| y.plan);
    assert_eq!(back, Some(plan), "the undo gives its props back");
    assert_eq!(others(core), rest, "the undo");
    assert_eq!(yard_counts(core).faults, 0);
}

/// Bar P13x-3: the props add nothing to the town's growth or its save (each hour's city the same
/// with the pack and without, the saves byte for byte), and their plans and rows are alike on one
/// worker and on eight. Since round P13y the hours and the saves are compared with no garden
/// planted: a garden keeps clear of the props and is a yard's planting record, which the hour's
/// hash and the save hold, so with it they differ by its plants.
#[test]
fn the_yard_props_change_no_growth_and_no_save_and_run_alike_on_any_pool() {
    use crate::nodes::simulation_node::vegetation_api::with_gardens_off;
    let run = |yard: bool| {
        let (mut town, hashes) = town(24, yard);
        let path = std::env::temp_dir().join(format!(
            "metrum-p13x-save-{yard}-{:?}-{}.sqlite",
            std::thread::current().id(),
            std::process::id()
        ));
        save(&mut town.core, &path);
        let bytes = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        (hashes, bytes, props(&town.core), prop_rows(&mut town.core))
    };
    let one = in_pool(1, || run(true));
    let eight = in_pool(8, || run(true));
    let bare = in_pool(8, || with_gardens_off(|| run(false)));
    let propped = in_pool(8, || with_gardens_off(|| run(true)));
    eprintln!(
        "P13X workers: {} houses with props, {} prop rows; save {} bytes",
        one.2.len(),
        one.3.len(),
        one.1.len()
    );
    assert!(!one.2.is_empty());
    assert_eq!((&one.2, &one.3), (&eight.2, &eight.3), "1 and 8 workers");
    assert_eq!(propped.0, bare.0, "each hour's city with the props and without");
    assert!(
        propped.1 == bare.1,
        "the save with the props and without, byte for byte"
    );
    assert!(
        bare.2.is_empty() && bare.3.is_empty(),
        "no yard prop registered, none laid"
    );
}

// A block of houses on ground sloping `slope`, filled with houses on the plots the book gives
// (placed as `generated_industry_cases::build` does, without its border check: the block's
// corner plot meets a hedge gap of the border's own, with or without the props); the houses
// built, the counts and the steepest ground under a standing prop's grown corners, metres.
fn hillside(slope: Vector2) -> (usize, YardCounts, f32) {
    use crate::nodes::sim::core::street_scene::{add_street, blank_world, plane};
    use crate::simulation::buildings::allocator::parcel_slot_tests::HOUSE;
    use crate::simulation::parcels::frontage::LineValue;
    let mut core = blank_world(|c| plane(c, slope));
    crate::simulation::buildings::allocator::parcel_slot_tests::install_stock(&mut core);
    let corners = [
        (-110.0, -70.0),
        (110.0, -70.0),
        (110.0, 70.0),
        (-110.0, 70.0),
    ];
    for k in 0..4 {
        let (a, b): ((f32, f32), (f32, f32)) = (corners[k], corners[(k + 1) % 4]);
        add_street(&mut core, &[Vector2::new(a.0, a.1), Vector2::new(b.0, b.1)]).expect("a street");
    }
    core.adopt_book_and_seal_take();
    crate::simulation::parcels::book::tests::fill(
        &mut core,
        LineValue::Land(LandUse::ResidentialLow),
        0.0,
        0.0,
    );
    core.adopt_book_and_seal_take();
    with_yard_props(&mut core);
    let mut built = 0;
    for _ in 0..40 {
        let Some((slot, _)) = picked(&core, HOUSE, LandUse::ResidentialLow, [0.0, 0.0]) else {
            break;
        };
        core.allocator.place_on_parcel(
            &mut core.parcels,
            slot,
            core.demand.runtime_catalog(),
            core.demand.runtime_tuning(),
        );
        core.adopt_book_and_seal_take();
        core.publish_pending_building_site_changes();
        built += 1;
    }
    let counts = yard_counts(&mut core);
    let mut steepest = 0f32;
    for yard in core.lot_fences.yards.values() {
        for prop in yard.plan.props.iter().flatten() {
            let h = prop.grown.map(|c| {
                let [x, z] = yard.frame.to_world(c);
                core.get_world_surface_height_internal(Vector2::new(x as f32, z as f32))
            });
            let (lo, hi) = h
                .iter()
                .fold((f32::MAX, f32::MIN), |(lo, hi), &v| (lo.min(v), hi.max(v)));
            steepest = steepest.max(hi - lo);
        }
    }
    (built, counts, steepest)
}

/// Bar P13x-4, the slope rule, on two blocks of houses: on a gentle slope (3 % along, 2 %
/// across) props stand, and under every one the visible ground at its grown footprint's corners
/// differs by at most 0.25 m; on a steep one (6 % and 5 %) the slope refuses poses. Every prop
/// passes the world checker on both.
#[test]
fn on_a_hillside_a_prop_stands_only_where_its_ground_is_level_enough() {
    for (name, slope, stands) in [
        ("gentle", Vector2::new(0.03, 0.02), true),
        ("steep", Vector2::new(0.06, 0.05), false),
    ] {
        let (built, counts, steepest) = hillside(slope);
        eprintln!(
            "P13X hillside {name}: {built} houses, {counts:?}; steepest ground under a prop {steepest:.3} m"
        );
        assert!(built >= 4, "{name}: houses on the hillside");
        if stands {
            assert!(
                counts.standing[1] + counts.standing[2] > 0,
                "{name}: props stand: {counts:?}"
            );
        } else {
            assert!(
                counts.refused[4] > 0,
                "{name}: the slope refuses poses: {counts:?}"
            );
        }
        assert!(steepest <= 0.25 + 0.002, "{name}: {steepest}");
        assert_eq!(counts.faults, 0, "{name}: {counts:?}");
    }
}

/// Bar P13y-2 (round P13y): the props of the painted town grown a day and of the gentle hillside,
/// their plans and the painted town's rows bit for bit, as fingerprinted at the round's branch
/// point (`f25f40d54`): the garden planted beside them moves no prop.
#[test]
fn the_towns_props_are_those_of_the_branch_point() {
    use crate::simulation::parcels::plot::yard_props::fingerprint;
    let (mut town, _) = town(24, true);
    let got = [
        fingerprint(&props(&town.core)),
        fingerprint(&prop_rows(&mut town.core)),
        fingerprint(&hillside(Vector2::new(0.03, 0.02)).1),
    ];
    eprintln!("P13Y town props, rows, hillside: {got:#x?}");
    assert_eq!(got, TOWN_PROPS_AT_BRANCH_POINT);
}

// The fingerprints of `the_towns_props_are_those_of_the_branch_point` at `f25f40d54`, the
// hillside's recorded again by round B4 (`PARCEL-23`): its block's four corners are bends of 90
// degrees, street corners under the tight turn's rule (`docs/parcels.md` 3.9), so its houses
// stand on parcels cut otherwise and their props' counts move (it was `0xf0ac_5327_5203_abef`);
// the painted town's props and rows do not move. Round U2b (`PARCEL-39`, 20.32) recorded the
// painted town's again: its houses stand on the parcels of its zoned blocks of open land (they
// were `0x9ebe_0a32_8cf7_a3a5` and `0x3b5d_dc7b_3979_742d`); the hillside's does not move.
// Round BG2 (`PARCEL-39`, 20.32) recorded the hillside's again: its block's corner houses face
// their longer frontage (it was `0x815c_8642_c1f6_3a46`); the painted town's do not move.
// Round UN2 (`PARCEL-42`) recorded the painted town's again: the industry grain is sized for the
// largest factory, so its factories stand on lots of larger parcels and the town grows otherwise
// (they were `0xf7bd_3a40_939b_cdf9` and `0x1f0f_cde1_ee22_4267`); the hillside's does not move.
// Round P45 (`PARCEL-45`) recorded the painted town's again: the trial allows the take-out's seam,
// so three factory lots refused before now land and the town grows otherwise (they were
// `0x1cf3_1e50_4a12_a533` and `0x1c7a_f942_e0fe_f1b9`); the hillside's does not move. Round
// p12-F1 (`PARCEL-12`) recorded the painted town's again: the starter town on parcels has cross
// streets of 400 m half length, so it grows otherwise (they were `0x973b_e501_506d_822a` and
// `0x8919_1aa7_2e0b_91b6`); the hillside's does not move. `ECON-44`'s larger factory crews moved
// the painted town's again: it houses more workers, 22 row houses instead of 3 after the day; with the old
// crews and recipes the old values return (they were `0x39de_9ebb_8c95_1506` and
// `0x8650_77d2_5ea0_fb0f`); the hillside's does not move.
const TOWN_PROPS_AT_BRANCH_POINT: [u64; 3] = [
    0x608c_44f3_ecf7_56da,
    0x9a7e_0e9d_3a30_feb1,
    0xe072_8a15_349c_86d0,
];

/// Bar P13x-7: the user's pack copy (its folder in `P13X_PACK`, the Kuopio copy with the four yard
/// props) registers its yard props, read from the copy, into the painted town grown a day: the
/// same props as the test pack's (the manifests are the same drafts). Ignored: reads the copy.
#[test]
#[ignore = "PARCEL-13 P13x: reads the pack copy"]
fn the_pack_copy_lays_the_same_yard_props_in_the_painted_town() {
    let pack = std::path::PathBuf::from(std::env::var("P13X_PACK").expect("P13X_PACK"));
    let (expected, _) = town(24, true);
    let mut town = GrowthScenario::starter_town();
    for (id, _) in YARD_PACK {
        let text =
            std::fs::read_to_string(pack.join("assets").join(id).join("asset.toml")).unwrap();
        let manifest: AssetManifest = text.parse().unwrap();
        town.core
            .allocator
            .registry
            .register("yard-props", manifest, String::new());
    }
    assert_eq!(town.core.allocator.registry.yard_prop_ids().count(), 4);
    run_hours(
        &mut town,
        24,
        |_| {},
        |core, _| {
            core.adopt_book_and_seal_take();
        },
    );
    town.core.adopt_book_and_seal_take();
    town.core.publish_pending_building_site_changes();
    let counts = yard_counts(&mut town.core);
    eprintln!("P13X pack copy: {counts:?}");
    assert_eq!(props(&town.core), props(&expected.core), "the copy's props");
    assert_eq!(counts.faults, 0);
}
