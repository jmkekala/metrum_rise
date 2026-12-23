// SPDX-License-Identifier: GPL-3.0-or-later

//! The garden planting of houses on generated plots in the running game (`PARCEL-13` round P13y,
//! `docs/parcels.md` sections 21.3 step 9 and 21.34), with the yard props' test pack registered
//! (the garden keeps clear of the props): the painted town grown a day, its counts, no wild plant
//! inside a garden plant's room and no plant on a prop; the gardens the same after an asset
//! reload and after a save and a load, a removal taking its garden and its undo planting the same
//! set, no other house's garden changed; a player's cut kept over a save and a load; one worker
//! and eight alike; a town without houses saved as before.

use super::border_cases::{ModuleKey, reload};
use super::generated_plot_cases::in_pool;
use super::save_cases::{save, save_and_load};
use super::yard_prop_cases::{houses, town};
use super::*;
use crate::simulation::vegetation::edits::{AuthoredPlant, VegetationCell};
use crate::nodes::simulation_node::vegetation_api::{
    garden_plan, is_hedge, plants_on_props, wild_in_gardens, wild_trees_in, with_gardens_off,
    yard_plan_of,
};

/// Every yard planting record (the gardens' and authored yards' areas) and every authored plant
/// standing that is not a hedge module, sorted.
pub(super) type Gardens = (Vec<((u64, u32), Vec<ModuleKey>)>, Vec<ModuleKey>);

fn plant_key(cell: VegetationCell, p: &AuthoredPlant) -> ModuleKey {
    (
        [cell.layer as i32, cell.x, cell.z],
        [p.x, p.z, p.yaw, p.scale].map(|v| (v + 0.0).to_bits()),
        p.species,
        p.variant,
    )
}

/// The town's gardens as a save keeps them: the records and the authored plants standing.
pub(super) fn gardens(core: &SimCore) -> Gardens {
    let records = (core.vegetation_edits.yard_planting())
        .map(|(&key, laid)| (key, laid.iter().map(|(c, p)| plant_key(*c, p)).collect()))
        .collect();
    let mut standing = Vec::new();
    for cell in core.vegetation_edits.sorted_cells() {
        for plant in core.vegetation_edits.cell(cell).1 {
            if !is_hedge(plant) {
                standing.push(plant_key(cell, plant));
            }
        }
    }
    standing.sort_unstable();
    (records, standing)
}

// `g` without the record of `key` and the plants it holds.
fn without(g: &Gardens, key: (u64, u32)) -> Gardens {
    let held: Vec<ModuleKey> = (g.0.iter())
        .filter(|(k, _)| *k == key)
        .flat_map(|(_, laid)| laid.iter().copied())
        .collect();
    (
        g.0.iter().filter(|(k, _)| *k != key).cloned().collect(),
        g.1.iter().filter(|p| !held.contains(p)).copied().collect(),
    )
}

/// What a town's gardens are: round P13y's counts of item 6.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct GardenCounts {
    houses: usize,
    // wished: the large tree 0/1, apple trees 0..2, bushes 0..4
    wished: [[usize; 5]; 3],
    // placed: the large tree 0/1, apple trees 0..2 and bushes 0..4, each planted (round V41c)
    placed: [[usize; 5]; 3],
    // tries first, later, none: the large tree, the first and second apple tree, the row
    tries: [[usize; 3]; 4],
    // the plan's refusals (parcel, paving, building, prop, plant, planting)
    refused: [usize; 6],
    // the planting's own by code (0 a wild plant in the room, 2 off the map, 3 water, 4 uneven,
    // 5 a built surface, 6 the tree setback, 7 occupied)
    planting: [usize; 8],
    // tries a wished plant or row: median and greatest
    tried: [u8; 2],
    // houses wished no prop and no garden plant; standing with neither
    nothing_wished: usize,
    nothing_standing: usize,
}

fn garden_counts(core: &mut SimCore) -> GardenCounts {
    let mut c = GardenCounts::default();
    let mut tried = Vec::new();
    for (index, _) in houses(core) {
        let b = &core.allocator.buildings[index];
        let key = (b.parcel_id.raw(), b.build_generation);
        let plan = garden_plan(core, key).expect("a house's garden planned");
        c.houses += 1;
        let placed = [
            usize::from(plan.plants[0].is_some()),
            plan.plants[1..3].iter().flatten().count(),
            plan.plants[3..].iter().flatten().count(),
        ];
        for k in 0..3 {
            c.wished[k][usize::from(plan.wanted[k])] += 1;
            c.placed[k][placed[k]] += 1;
        }
        let wishes = [
            plan.wanted[0] > 0,
            plan.wanted[1] > 0,
            plan.wanted[1] > 1,
            plan.wanted[2] > 0,
        ];
        for (slot, wish) in wishes.into_iter().enumerate() {
            if wish {
                tried.push(plan.tried[slot]);
                c.tries[slot][match plan.plants[slot] {
                    Some(g) if g.try_index == 0 => 0,
                    Some(_) => 1,
                    None => 2,
                }] += 1;
            }
        }
        for (r, n) in c.refused.iter_mut().zip(plan.refused) {
            *r += usize::from(n);
        }
        for (r, n) in c.planting.iter_mut().zip(plan.planting) {
            *r += usize::from(n);
        }
        let props = yard_plan_of(core, key).unwrap_or_default();
        c.nothing_wished += usize::from(props.wanted == 0 && plan.wanted == [0; 3]);
        c.nothing_standing += usize::from(
            props.props.iter().all(Option::is_none) && plan.placed().next().is_none(),
        );
    }
    tried.sort_unstable();
    c.tried = [
        tried.get(tried.len() / 2).copied().unwrap_or(0),
        tried.last().copied().unwrap_or(0),
    ];
    c
}

/// The garden plants standing by bush variant (the members, round V41c) and the currant bushes
/// whose disc (800 mm) meets the body of a hedge module standing anywhere: a box 1 m along the
/// module's +X (`(cos, -sin)` of its yaw on the ground) by 0.6 m (`HEDGE_HALF_WIDTH_MM` each
/// side), at its scale. By points; the town's few hundred modules a bush.
fn members_and_hedges(core: &SimCore) -> (std::collections::BTreeMap<u8, usize>, usize) {
    use crate::simulation::parcels::plot::border::HEDGE_HALF_WIDTH_MM;
    use crate::simulation::vegetation::edits::garden_member;
    let mut hedges = Vec::new();
    for cell in core.vegetation_edits.sorted_cells() {
        hedges.extend(core.vegetation_edits.cell(cell).1.iter().filter(|p| is_hedge(p)).copied());
    }
    let (mut members, mut in_hedges) = (std::collections::BTreeMap::new(), 0);
    for (_, laid) in core.vegetation_edits.yard_planting() {
        for (cell, plant) in laid {
            let Some(member) = garden_member(plant.species, plant.variant) else {
                continue;
            };
            if !core.vegetation_edits.cell(*cell).1.contains(plant) {
                continue;
            }
            *members.entry(plant.variant).or_insert(0) += 1;
            if !member.name.starts_with("punaherukka") {
                continue;
            }
            in_hedges += usize::from(hedges.iter().any(|h| {
                let (u, d) = ([h.yaw.cos(), -h.yaw.sin()], [plant.x - h.x, plant.z - h.z]);
                let along = (u[0] * d[0] + u[1] * d[1]).abs() - 0.5 * h.scale;
                let across = (u[1] * d[0] - u[0] * d[1]).abs() - HEDGE_HALF_WIDTH_MM as f32 / 1000.0 * h.scale;
                along.max(0.0).hypot(across.max(0.0)) < 0.8
            }));
        }
    }
    (members, in_hedges)
}

// The box, metres, of every built parcel of the book.
fn town_box(core: &SimCore) -> (Vector2, Vector2) {
    let book = core.parcels.built();
    let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for (_, id) in houses(core) {
        for p in &book.get(id).unwrap().polygon {
            let (x, z) = (p[0] as f32 / 1000.0, p[1] as f32 / 1000.0);
            b = [b[0].min(x), b[1].min(z), b[2].max(x), b[3].max(z)];
        }
    }
    (Vector2::new(b[0], b[1]), Vector2::new(b[2], b[3]))
}

/// Bars P13y-3 and P13y-4 on the painted town grown a day with the yard props' pack: the counts;
/// no wild plant's stem inside a garden plant's room and no plant on a prop; the gardens the same
/// after an asset reload and a save and a load; a house's removal takes its garden and changes no
/// other house's, its undo plants the same set; a player's cut of a garden plant stays cut over a
/// save and a load (its record keeps it, as an authored yard's does).
#[test]
fn the_painted_town_plants_its_gardens_and_keeps_them_on_every_path() {
    let (mut town, _) = town(24, true);
    let core = &mut town.core;
    let counts = garden_counts(core);
    let [standing, wild] = wild_in_gardens(core);
    let on_props = plants_on_props(core);
    let (lo, hi) = town_box(core);
    let (members, in_hedges) = members_and_hedges(core);
    eprintln!(
        "P13Y town: {counts:?}; garden plants standing {standing}, with a wild plant in the room \
         {wild}; plants on props {on_props}; wild trees in the houses' box {}; V41C members \
         standing by variant {members:?}; bushes in a hedge's body {in_hedges}",
        wild_trees_in(core, lo, hi)
    );
    assert!(counts.houses > 0 && standing > 0, "{counts:?}");
    assert_eq!(wild, 0, "no wild plant inside a garden plant's room");
    assert_eq!(on_props, 0, "no plant on a prop");
    assert_eq!(in_hedges, 0, "no currant bush's disc in a hedge's body");
    let before = gardens(core);
    // an asset reload plants every house's garden again: the same
    reload(core);
    assert!(gardens(core) == before, "the reload");
    // a save and a load: the same records and plants, nothing planted again
    let path = std::env::temp_dir().join(format!("metrum-p13y-garden-{}.sqlite", std::process::id()));
    let mut loaded = save_and_load(core, &path);
    std::fs::remove_file(&path).unwrap();
    loaded.adopt_book_and_seal_take();
    loaded.publish_pending_building_site_changes();
    assert!(gardens(&loaded) == before, "the load");
    // a house with a garden removed: its plants go, no other house's change; the undo (a placement
    // beside its neighbours) plants the same set and changes no other
    let (index, key) = (houses(core).into_iter())
        .map(|(i, _)| {
            let b = &core.allocator.buildings[i];
            (i, (b.parcel_id.raw(), b.build_generation))
        })
        .find(|(_, k)| before.0.iter().any(|(r, _)| r == k))
        .expect("a house with a garden planted");
    let rest = without(&before, key);
    assert!(core.bulldoze_building(index));
    core.adopt_book_and_seal_take();
    core.publish_pending_building_site_changes();
    assert!(gardens(core) == rest, "the removal takes its garden alone");
    assert!(core.undo_action_internal(), "the undo");
    core.adopt_book_and_seal_take();
    core.publish_pending_building_site_changes();
    assert!(gardens(core) == before, "the undo plants the same set");
    // the player cuts a garden plant: it stays cut over a save and a load
    let (cell, plant) = core.vegetation_edits.yard_planting().find(|(k, _)| **k == key).unwrap().1[0];
    assert_eq!(core.vegetation_edits.remove_added(cell, |p| (*p == plant).then_some(0)), 1);
    let cut = gardens(core);
    let mut loaded = save_and_load(core, &path);
    std::fs::remove_file(&path).unwrap();
    loaded.adopt_book_and_seal_take();
    loaded.publish_pending_building_site_changes();
    assert!(gardens(&loaded) == cut, "the cut kept");
    assert!(!loaded.vegetation_edits.cell(cell).1.contains(&plant));
}

/// Bar P13y-3: the gardens alike on one worker and on eight; a town without houses saves byte
/// for byte as with no garden planting at all.
#[test]
fn the_gardens_run_alike_on_any_pool_and_a_town_without_houses_saves_as_before() {
    let run = || {
        let (town, _) = town(24, true);
        gardens(&town.core)
    };
    let one = in_pool(1, run);
    assert!(one == in_pool(8, run), "1 and 8 workers");
    assert!(!one.0.is_empty());
    // the painted town before it grows: painted, cut, no house
    let bare = |off: bool| {
        let path = std::env::temp_dir().join(format!(
            "metrum-p13y-bare-{off}-{}.sqlite",
            std::process::id()
        ));
        let saved = |path: &std::path::Path| {
            let (mut town, _) = town(0, true);
            assert!(houses(&town.core).is_empty());
            save(&mut town.core, path);
        };
        if off {
            with_gardens_off(|| saved(&path));
        } else {
            saved(&path);
        }
        let bytes = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        bytes
    };
    assert!(bare(false) == bare(true), "a town without houses");
}

/// Bar V41c-3 (round V41c): the painted town's garden plans, house by house, against the round's
/// branch point (`cac21cb91`): the large trees and their tries bit for bit (the fingerprint); the
/// apple trees and the rows listed where the members' own planting tests or a street edge's
/// inset moved them (`docs/parcels.md` 21.35).
#[test]
fn the_towns_gardens_are_those_of_the_branch_point() {
    use crate::simulation::parcels::plot::yard_props::fingerprint;
    let (town, _) = town(24, true);
    let core = &town.core;
    let mut trees = Vec::new();
    for (index, _) in houses(core) {
        let b = &core.allocator.buildings[index];
        let key = (b.parcel_id.raw(), b.build_generation);
        let plan = garden_plan(core, key).expect("a house's garden planned");
        eprintln!("V41C town garden {key:?}: {plan:?}");
        trees.push((key, plan.plants[0], plan.tried[0]));
    }
    let got = fingerprint(&trees);
    eprintln!("V41C town large trees: fingerprint {got:#x}");
    assert_eq!(got, TOWN_TREES_AT_BRANCH_POINT);
}

// The fingerprint of `the_towns_gardens_are_those_of_the_branch_point`'s large trees at `cac21cb91`,
// recorded again by round U2b (`PARCEL-39`, 20.32: the town's zoned land is the book's blocks of
// open land, so its houses stand on parcels cut otherwise; it was `0x6686_b68a_0e7e_5b4f`), and
// by round UN2 (`PARCEL-42`: the industry grain is sized for the largest factory, so the town's
// factories stand on lots of larger parcels and it grows otherwise; it was
// `0x51b4_53b3_6c21_2e3a`), and by round P45 (`PARCEL-45`: the trial allows the take-out's seam,
// so three factory lots refused before now land and the town grows otherwise; it was
// `0x181f_ec03_3526_f715`), and by round p12-F1 (`PARCEL-12`: the starter town on parcels has
// cross streets of 400 m half length, so it grows otherwise; it was `0x5bcd_c70d_16dc_07d7`),
// and for the larger factory crews (`ECON-44`: the town houses more workers, 22 row houses instead of 3
// after the day; with the old crews and recipes the old value returns; it was
// `0x78e9_152e_9d76_bc30`).
const TOWN_TREES_AT_BRANCH_POINT: u64 = 0x73b8_67cc_f2d5_792d;
