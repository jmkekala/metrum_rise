// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the garden planting's rule (`docs/parcels.md` section 21.34) by coordinates: the
//! shares of the house's value, every garden of the props' sweep (every house of the Kuopio pack
//! in every plot form on plain parcels, the props planned first) checked by a checker of its own,
//! twenty equal parcels side by side, a refusal of the planting taking the next try, and the
//! scratch. The sweep's lands and props are the props' tests' own (`yard_props/tests.rs`).

use super::super::yard_props::fixtures::{KINDS, land};
use super::super::yard_props::{YardPlan, YardScratch, house_yard};
use super::super::{HousePlot, PlotForm};
use super::*;
use crate::simulation::parcels::place::SavedSite;

// The garden of one house as the game plans it: the props first (`house_yard`, flat ground),
// then the garden on the same frame, `plant` the planting's callback. With the props' plan. No
// edge fronts a street (the plan of the round P13y).
fn garden_of(
    plots: &HousePlot,
    world: &[Point],
    saved: &SavedSite,
    form: PlotForm,
    scratch: &mut YardScratch,
    plant: impl FnMut(GardenKind, Point, u32) -> Result<(), u8>,
) -> (YardPlan, GardenPlan) {
    garden_fronting(plots, world, saved, form, &[], scratch, plant)
}

// `garden_of` with the world polygon's frontage `front` (edge `i` from vertex `i`), as the game
// reads it (`border::frontage_of`) and turns it into the frame.
fn garden_fronting(
    plots: &HousePlot,
    world: &[Point],
    saved: &SavedSite,
    form: PlotForm,
    front: &[bool],
    scratch: &mut YardScratch,
    plant: impl FnMut(GardenKind, Point, u32) -> Result<(), u8>,
) -> (YardPlan, GardenPlan) {
    let mut props = YardPlan::default();
    house_yard(
        world, saved, plots, form, &KINDS, |_| Some(0), scratch, &mut props,
    );
    scratch.set_front(front);
    let inputs = GardenInputs::of(
        scratch,
        plots.layout(form).building(),
        &props,
        saved,
        form.byte(),
    );
    let mut garden = GardenPlan::default();
    plan_garden(&inputs, plant, &mut garden);
    (props, garden)
}

// An independent check of a garden by points in `f64`: each stem behind the front face, inside
// the parcel at least its kind's distance from every edge, from every paved box, the building's
// box, the props' grown footprints and the plants before it; a row's bushes 1,600 apart on one
// line 1,500 inside an edge of the parcel. The faults found.
fn faults(inputs: &GardenInputs<'_>, plan: &GardenPlan) -> Vec<String> {
    let f = |p: Point| [p[0] as f64, p[1] as f64];
    let to_segment = |p: [f64; 2], a: [f64; 2], b: [f64; 2]| {
        let (e, q) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
        let t = ((q[0] * e[0] + q[1] * e[1]) / (e[0] * e[0] + e[1] * e[1])).clamp(0.0, 1.0);
        (q[0] - t * e[0]).hypot(q[1] - t * e[1])
    };
    let to_box = |p: [f64; 2], r: [i64; 4]| {
        let da = (r[0] as f64 - p[0]).max(p[0] - r[2] as f64).max(0.0);
        let db = (r[1] as f64 - p[1]).max(p[1] - r[3] as f64).max(0.0);
        da.hypot(db)
    };
    let inside = |p: [f64; 2], ring: &[Point]| {
        let mut inside = false;
        for i in 0..ring.len() {
            let (a, b) = (f(ring[i]), f(ring[(i + 1) % ring.len()]));
            if (a[1] > p[1]) != (b[1] > p[1]) {
                let x = a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
                inside ^= p[0] < x;
            }
        }
        inside
    };
    let mut out = Vec::new();
    let n = inputs.polygon.len();
    let placed: Vec<&GardenPlant> = plan.placed().collect();
    for (i, g) in placed.iter().enumerate() {
        let c = match g.kind {
            GardenKind::Tree => TREE,
            GardenKind::Apple => APPLE,
            GardenKind::Currant => CURRANT,
        };
        let p = f(g.at);
        let mut fault = |what: &str| out.push(format!("{:?} {i} at {:?}: {what}", g.kind, g.at));
        if p[1] < inputs.building[1] as f64 {
            fault("in front of the house");
        }
        let fronts = |k: usize| inputs.front.get(k) == Some(&true);
        let short = (0..n).any(|k| {
            let d = to_segment(p, f(inputs.polygon[k]), f(inputs.polygon[(k + 1) % n]));
            d < (if fronts(k) { c.street } else { c.edge }) as f64 - 0.5
        });
        if !inside(p, inputs.polygon) || short {
            fault("off the parcel's inset");
        }
        if inputs.paving.iter().any(|&r| to_box(p, r) < c.paving as f64) {
            fault("near paving");
        }
        if to_box(p, inputs.building) < c.building as f64 {
            fault("near the building");
        }
        for q in inputs.props.iter().flatten() {
            let d = (0..4)
                .map(|k| to_segment(p, f(q[k]), f(q[(k + 1) % 4])))
                .fold(f64::MAX, f64::min);
            if inside(p, q) || d < c.prop as f64 {
                fault("near a prop");
            }
        }
        for h in &placed[..i] {
            let d = (p[0] - h.at[0] as f64).hypot(p[1] - h.at[1] as f64);
            let least = match (g.kind, h.kind) {
                (_, GardenKind::Tree) => c.tree,
                (_, GardenKind::Apple) => c.apple,
                (GardenKind::Currant, GardenKind::Currant) => ROW_PITCH_MM - 2,
                _ => 0,
            };
            if d < least as f64 {
                fault("near a plant before it");
            }
        }
    }
    // the row: consecutive bushes 1,600 apart (the rounding's 2 mm), on a line 1,500 inside an
    // edge it runs with (2,000 inside one that fronts a street)
    let row: Vec<[f64; 2]> = (plan.plants[3..].iter().flatten()).map(|g| f(g.at)).collect();
    for w in row.windows(2) {
        let d = (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]);
        if (d - ROW_PITCH_MM as f64).abs() > 2.0 {
            out.push(format!("row's pitch {d}"));
        }
    }
    if row.len() >= 2 {
        let on_an_edge = (0..n).any(|k| {
            let (a, b) = (f(inputs.polygon[k]), f(inputs.polygon[(k + 1) % n]));
            let e = [b[0] - a[0], b[1] - a[1]];
            let l = e[0].hypot(e[1]);
            let inset = if inputs.front.get(k) == Some(&true) {
                ROW_STREET_INSET_MM
            } else {
                ROW_INSET_MM
            };
            row.iter().all(|p| {
                let left = (e[0] * (p[1] - a[1]) - e[1] * (p[0] - a[0])) / l;
                let t = (e[0] * (p[0] - a[0]) + e[1] * (p[1] - a[1])) / l;
                (left - inset as f64).abs() <= 1.0 && (-1.0..=l + 1.0).contains(&t)
            })
        });
        if !on_an_edge {
            out.push(format!("row not on its inset of an edge: {row:?}"));
        }
    }
    out
}

/// The shares over 100,000 values (the user's design, 2026-12-10, for review): a large tree 15 in
/// 100, apple trees 30 one and 20 two, a currant row 50 (two, three or four bushes alike), each
/// within half a point; about 79 in 100 wished some planting.
#[test]
fn the_garden_shares_are_those_of_the_design_by_the_houses_value() {
    let (mut tree, mut apples, mut bushes, mut any) = (0usize, [0usize; 3], [0usize; 5], 0usize);
    for i in 0..100_000u64 {
        let [t, a, b] = wanted(mix(i));
        tree += usize::from(t);
        apples[usize::from(a)] += 1;
        bushes[usize::from(b)] += 1;
        any += usize::from(t + a + b > 0);
    }
    eprintln!(
        "P13Y shares of 100,000 values: tree {tree}, apples 0/1/2 {apples:?}, bushes 0..4 {bushes:?}, \
         wished any {any}"
    );
    let near = |got: usize, want: usize| (got as i64 - want as i64).abs() <= 500;
    assert!(near(tree, 15_000) && near(apples[1], 30_000) && near(apples[2], 20_000));
    assert!(near(bushes[0], 50_000) && bushes[1] == 0);
    assert!((2..=4).all(|k| near(bushes[k], 16_667)), "{bushes:?}");
    assert!(near(any, 78_750), "{any}");
}

/// Bar P13y-1's checker by coordinates: every house of the pack in every plot form on plain
/// parcels of four sizes and two keys (2,560 houses), the props planned first: no plant in front
/// of the house, off its parcel's inset, on or near paving, in its clearance of the building, a
/// prop or a plant before it; the row straight, 1,600 apart, 1,500 inside an edge (zero faults).
/// The counts printed: wished and placed by kind, tries, refusals, houses with nothing at all.
#[test]
fn every_garden_plant_stands_behind_the_house_inside_its_inset_and_clear() {
    let mut scratch = YardScratch::default();
    let mut all = Vec::new();
    let (mut houses, mut wished, mut placed) = (0usize, [[0usize; 5]; 3], [[0usize; 5]; 3]);
    let (mut tries, mut refused, mut tried) = ([[0usize; 3]; 4], [0usize; 6], Vec::new());
    let (mut bare_wished, mut bare) = (0usize, 0usize);
    for row in crate::simulation::parcels::plot::fixtures::PACK {
        for (w, d) in [
            (24_000, 40_000),
            (28_000, 50_000),
            (35_000, 60_000),
            (22_000, 32_000),
        ] {
            for key in [0x5EED, 0xBEEF] {
                let Some((plots, world, saved)) = land(row.0, w, d, key) else {
                    continue;
                };
                for i in 0..PlotForm::COUNT {
                    let form = PlotForm::of_index(i);
                    let (props, plan) =
                        garden_of(&plots, &world, &saved, form, &mut scratch, |_, _, _| Ok(()));
                    let inputs = GardenInputs::of(
                        &scratch,
                        plots.layout(form).building(),
                        &props,
                        &saved,
                        form.byte(),
                    );
                    all.extend(
                        (faults(&inputs, &plan).into_iter())
                            .map(|f| format!("{} {w}x{d} {i}: {f}", row.0)),
                    );
                    houses += 1;
                    let counts = [
                        usize::from(plan.plants[0].is_some()),
                        plan.plants[1..3].iter().flatten().count(),
                        plan.plants[3..].iter().flatten().count(),
                    ];
                    for k in 0..3 {
                        wished[k][usize::from(plan.wanted[k])] += 1;
                        placed[k][counts[k]] += 1;
                    }
                    let wishes = [
                        plan.wanted[0] > 0,
                        plan.wanted[1] > 0,
                        plan.wanted[1] > 1,
                        plan.wanted[2] > 0,
                    ];
                    for (slot, wish) in wishes.into_iter().enumerate() {
                        if !wish {
                            continue;
                        }
                        tried.push(plan.tried[slot]);
                        let stood = match slot {
                            3 => plan.plants[3],
                            s => plan.plants[s],
                        };
                        tries[slot][match stood {
                            Some(g) if g.try_index == 0 => 0,
                            Some(_) => 1,
                            None => 2,
                        }] += 1;
                    }
                    for (r, c) in refused.iter_mut().zip(plan.refused) {
                        *r += usize::from(c);
                    }
                    let props_wished = props.wanted > 0;
                    let props_stood = props.props.iter().any(Option::is_some);
                    bare_wished += usize::from(!props_wished && plan.wanted == [0; 3]);
                    bare += usize::from(!props_stood && plan.placed().next().is_none());
                }
            }
        }
    }
    tried.sort_unstable();
    eprintln!(
        "P13Y plain parcels: houses {houses}; wished (tree 0/1, apples 0/1/2, bushes 0..4) \
         {wished:?}; placed {placed:?}; tries first/later/none (tree, apple 1, apple 2, row) \
         {tries:?}; refused (parcel, paving, building, prop, plant, planting) {refused:?}; tries \
         a plant median {} greatest {}; nothing wished {bare_wished}, nothing standing {bare}",
        tried[tried.len() / 2],
        tried[tried.len() - 1]
    );
    assert!(
        all.is_empty(),
        "{} faults, first {:?}",
        all.len(),
        all.first()
    );
    assert!(houses >= 2_000);
    assert!(placed[0][1] > 0 && placed[1][2] > 0 && (2..=4).all(|k| placed[2][k] > 0));
}

/// Bar P13y-1: twenty houses of one asset on twenty equal parcels side by side (each 24 by 45 m):
/// no two neighbours with the same garden unless neither has one; the distinct gardens counted.
#[test]
fn twenty_equal_parcels_side_by_side_do_not_repeat_their_neighbours_garden() {
    use crate::simulation::parcels::place::Plot;
    use crate::simulation::parcels::rect::RectScratch;
    use crate::simulation::parcels::types::BlockInput;
    let mut scratch = YardScratch::default();
    let form = PlotForm::of_index(0);
    let origin = [1_000_000, 2_000_000];
    let mut seen: Vec<Vec<(GardenKind, Point)>> = Vec::new();
    for k in 0..20i64 {
        let w = 24_000;
        let polygon = vec![
            [k * w, 0],
            [(k + 1) * w, 0],
            [(k + 1) * w, 45_000],
            [k * w, 45_000],
        ];
        let front = vec![true, false, false, false];
        let plot = Plot {
            origin,
            polygon: &polygon,
            front: &front,
        };
        let inputs = crate::simulation::parcels::plot::fixtures::house("house_1");
        let on = super::super::plot_on(
            &plot,
            &BlockInput::default(),
            0x5EED,
            3,
            &inputs,
            &mut RectScratch::default(),
        )
        .expect("the house fits");
        let world: Vec<Point> = (polygon.iter())
            .map(|p| [p[0] + origin[0], p[1] + origin[1]])
            .collect();
        let plots = HousePlot::of_inputs(inputs);
        let (_, plan) = garden_of(
            &plots,
            &world,
            &on.placed.saved,
            form,
            &mut scratch,
            |_, _, _| Ok(()),
        );
        seen.push(plan.placed().map(|g| (g.kind, g.at)).collect());
    }
    let mut distinct: Vec<&Vec<(GardenKind, Point)>> = seen.iter().filter(|s| !s.is_empty()).collect();
    distinct.sort_by_key(|s| format!("{s:?}"));
    distinct.dedup();
    let gardens = seen.iter().filter(|s| !s.is_empty()).count();
    eprintln!(
        "P13Y street of 20: gardens {gardens}, distinct {}, plants {}",
        distinct.len(),
        seen.iter().map(Vec::len).sum::<usize>()
    );
    for k in 1..20 {
        assert!(seen[k].is_empty() || seen[k] != seen[k - 1], "neighbours {k}");
    }
    assert_eq!(distinct.len(), gardens, "every garden its own");
    assert!(gardens >= 10, "{gardens}");
}

/// A place the planting refuses is the next try's: refusing the large tree's first places moves
/// it to a later try, each refusal counted by its code.
#[test]
fn a_place_the_planting_refuses_takes_the_next_try() {
    let mut scratch = YardScratch::default();
    let form = PlotForm::of_index(0);
    let mut found = 0;
    // the value follows the saved rectangle: plots of several sizes
    for k in 0..64i64 {
        let (w, d) = (24_000 + 1_000 * (k % 8), 40_000 + 2_500 * (k / 8));
        let Some((plots, world, saved)) = land("house_1", w, d, 0x5EED) else {
            continue;
        };
        let (_, free) = garden_of(&plots, &world, &saved, form, &mut scratch, |_, _, _| Ok(()));
        let Some(tree) = free.plants[0] else {
            continue;
        };
        let mut refusals = 0;
        let (_, plan) = garden_of(&plots, &world, &saved, form, &mut scratch, |kind, _, _| {
            if kind == GardenKind::Tree && refusals < 1 {
                refusals += 1;
                return Err(5);
            }
            Ok(())
        });
        assert_eq!(plan.planting[5], 1);
        assert_eq!(plan.refused[GardenRefusal::Planting as usize], 1);
        // none left standing only when no later try's place stands
        if let Some(moved) = plan.plants[0] {
            assert!(moved.try_index > tree.try_index);
            found += 1;
        }
    }
    assert!(found > 0);
}

/// Bar P13y-5: the garden's plan allocates nothing once the scratch has grown (every house of the
/// pack in every form on two parcels, twice: the same plans, the buffers unmoved); the tries a
/// plant at most `POSES`.
#[test]
fn the_garden_plan_allocates_nothing_once_its_scratch_has_grown() {
    let lands: Vec<_> = (crate::simulation::parcels::plot::fixtures::PACK.iter())
        .flat_map(|row| [land(row.0, 28_000, 50_000, 7), land(row.0, 35_000, 60_000, 9)])
        .flatten()
        .collect();
    let mut scratch = YardScratch::default();
    let pass = |scratch: &mut YardScratch| {
        let mut got = Vec::new();
        for (plots, world, saved) in &lands {
            for i in 0..PlotForm::COUNT {
                let form = PlotForm::of_index(i);
                got.push(garden_of(plots, world, saved, form, scratch, |_, _, _| Ok(())).1);
            }
        }
        got
    };
    let first = pass(&mut scratch);
    let marks = scratch.buffer_marks();
    assert_eq!(pass(&mut scratch), first);
    assert_eq!(scratch.buffer_marks(), marks);
    assert!(first.iter().any(|p| p.placed().next().is_some()));
    assert!(first.iter().all(|p| p.tried.iter().all(|&t| usize::from(t) <= POSES)));
}

/// Bar V41c-3 (round V41c, the first garden members planted): the garden plans of every house of
/// the pack in every form on the plain parcels of the sweep, the planting accepting every place,
/// as fingerprinted at the round's branch point (`cac21cb91`): the members' pick, turn and scale
/// read no draw the plan reads, and a parcel with no frontage beside its front edge plans as before.
#[test]
fn the_garden_plans_are_those_of_the_branch_point() {
    use super::super::yard_props::fingerprint;
    let mut scratch = YardScratch::default();
    let mut plans = Vec::new();
    for row in crate::simulation::parcels::plot::fixtures::PACK {
        for (w, d) in [
            (24_000, 40_000),
            (28_000, 50_000),
            (35_000, 60_000),
            (22_000, 32_000),
        ] {
            for key in [0x5EED, 0xBEEF] {
                let Some((plots, world, saved)) = land(row.0, w, d, key) else {
                    continue;
                };
                for i in 0..PlotForm::COUNT {
                    let form = PlotForm::of_index(i);
                    plans.push(garden_of(&plots, &world, &saved, form, &mut scratch, |_, _, _| Ok(())).1);
                }
            }
        }
    }
    let got = fingerprint(&plans);
    eprintln!("V41C garden plans of {} houses: fingerprint {got:#x}", plans.len());
    assert_eq!(got, GARDENS_AT_BRANCH_POINT);
}

// The fingerprint of `the_garden_plans_are_those_of_the_branch_point` at `cac21cb91`.
const GARDENS_AT_BRANCH_POINT: u64 = 0x7f90_db7a_3ce7_9be1;

// The bushes of `plan` whose disc (800) meets the body of a hedge on the parcel's border: 600 mm
// deep, standing `border::STREET_INSET_MM` (750) inside an edge that fronts a street (its body
// reaching 1,050 in) and on the line of any other edge (300 in). By points in `f64`.
fn bushes_in_hedges(inputs: &GardenInputs<'_>, plan: &GardenPlan) -> usize {
    use super::super::border::{HEDGE_HALF_WIDTH_MM, STREET_INSET_MM};
    let n = inputs.polygon.len();
    let f = |p: Point| [p[0] as f64, p[1] as f64];
    (plan.plants[3..].iter().flatten())
        .filter(|g| {
            (0..n).any(|k| {
                let (a, b, p) = (f(inputs.polygon[k]), f(inputs.polygon[(k + 1) % n]), f(g.at));
                let e = [b[0] - a[0], b[1] - a[1]];
                let l = e[0].hypot(e[1]);
                let t = (e[0] * (p[0] - a[0]) + e[1] * (p[1] - a[1])) / l;
                let left = (e[0] * (p[1] - a[1]) - e[1] * (p[0] - a[0])) / l;
                let reach = if inputs.front.get(k) == Some(&true) {
                    STREET_INSET_MM + HEDGE_HALF_WIDTH_MM
                } else {
                    HEDGE_HALF_WIDTH_MM
                };
                (0.0..=l).contains(&t) && left < (reach + 800) as f64
            })
        })
        .count()
}

/// Bar V41c-3 and item 5 (round V41c): every house of the pack in every form on corner parcels
/// (the plain rectangles of the sweep with their second edge a street too) and on the sweep's
/// own parcels (the street on the front edge alone), planned with the frontage and without it
/// (round P13y's plan): the trees and the apple trees equal; a row that stood along or near a
/// street edge moves, counted; with the frontage no bush's disc meets a hedge's body (0), the
/// overlaps without it counted; the checker's faults zero.
#[test]
fn a_row_off_a_street_edge_keeps_clear_of_its_hedge() {
    use crate::simulation::parcels::place::Plot;
    use crate::simulation::parcels::rect::RectScratch;
    use crate::simulation::parcels::types::BlockInput;
    let mut scratch = YardScratch::default();
    let (mut houses, mut moved, mut faulted) = ([0usize; 2], [0usize; 2], Vec::new());
    let (mut overlaps, mut overlaps_before) = ([0usize; 2], [0usize; 2]);
    for (set, front) in [[true, false, false, false], [true, true, false, false]].iter().enumerate() {
        for row in crate::simulation::parcels::plot::fixtures::PACK {
            for (w, d) in [
                (24_000, 40_000),
                (28_000, 50_000),
                (35_000, 60_000),
                (22_000, 32_000),
            ] {
                for key in [0x5EED, 0xBEEF] {
                    let polygon = vec![[0, 0], [w, 0], [w, d], [0, d]];
                    let origin = [3_000_000, 4_000_000];
                    let plot = Plot { origin, polygon: &polygon, front };
                    let inputs = crate::simulation::parcels::plot::fixtures::house(row.0);
                    let Ok(on) = super::super::plot_on(
                        &plot,
                        &BlockInput::default(),
                        key,
                        3,
                        &inputs,
                        &mut RectScratch::default(),
                    ) else {
                        continue;
                    };
                    let world: Vec<Point> =
                        polygon.iter().map(|p| [p[0] + origin[0], p[1] + origin[1]]).collect();
                    let plots = HousePlot::of_inputs(inputs);
                    let saved = on.placed.saved;
                    for i in 0..PlotForm::COUNT {
                        let form = PlotForm::of_index(i);
                        let ok = |_: GardenKind, _: Point, _: u32| Ok(());
                        let (_, before) = garden_fronting(&plots, &world, &saved, form, &[], &mut scratch, ok);
                        let (props, after) = garden_fronting(&plots, &world, &saved, form, front, &mut scratch, ok);
                        let inputs = GardenInputs::of(&scratch, plots.layout(form).building(), &props, &saved, form.byte());
                        // against the hedge as the game lays it, with the frontage: the plan before and after
                        overlaps_before[set] += bushes_in_hedges(&inputs, &before);
                        overlaps[set] += bushes_in_hedges(&inputs, &after);
                        houses[set] += 1;
                        assert_eq!(before.plants[..3], after.plants[..3], "the trees stay");
                        moved[set] += usize::from(before.plants[3..] != after.plants[3..]);
                        faulted.extend(faults(&inputs, &after).into_iter().map(|f| format!("{} {w}x{d} {i}: {f}", row.0)));
                    }
                }
            }
        }
    }
    eprintln!(
        "V41C street edges (front only, corner): houses {houses:?}; rows moved {moved:?}; bushes in \
         a hedge's body before {overlaps_before:?}, after {overlaps:?}"
    );
    assert!(faulted.is_empty(), "{} faults, first {:?}", faulted.len(), faulted.first());
    assert_eq!(overlaps, [0, 0], "no bush's disc in a hedge's body");
    assert!(houses[1] > 1_000 && moved[1] > 0 && overlaps_before[1] > 0);
}

/// Item 4 (round V41c): each apple tree's real crown (garden.json's: the old tree 5.32 m across,
/// the leaning 5.07 m, the young 3.75 m; a radius of half that at scale 1, 1.10 times it at the
/// planting's greatest scale) against the plan's distances on the sweep (the planting accepting
/// every place), as if every apple tree were that member: houses whose two apple trees' crowns
/// overlap, whose apple crown reaches over the building's box, over the parcel's edge (a
/// neighbour's land or the street) or over a currant bush's crown (the mature bush's), with the
/// greatest overlap of each, at scale 1 and at 1.10. The leaning tree's crown stands 1.75 m off
/// its trunk, which the room and the plan's distances stand on: it is counted on its trunk and
/// at its reach (the radius plus that offset, the crown leaning towards the neighbour). And the
/// members the planting's draws name on the sweep (`yard_planting.rs`' shares: an apple tree's
/// draw of 100, the old tree below 50, the leaning below 75, the young above; a row's of 4, the
/// young bush at 3). Counts only, for review: no distance changes.
#[test]
fn the_apple_trees_real_crown_against_the_plans_distances() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../godot/assets/models/vegetation/garden/garden.json");
    let document: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let facts = |name: &str| {
        let member = document["members"].as_array().unwrap().iter().find(|m| m["name"] == name).unwrap();
        let crown = &member["crown"];
        let at = |k: &str| crown[k].as_f64().unwrap();
        let centre = |i: usize| crown["centre"][i].as_f64().unwrap();
        (at("width_x_m").max(at("width_z_m")) * 500.0, centre(0).hypot(centre(2)) * 1000.0)
    };
    let (bush, _) = facts("punaherukka");
    let (leaning, offset) = facts("omenapuu_kalteva");
    // the crowns' radii, mm: the old tree, the leaning on its trunk and at its reach, the young
    let crowns = [facts("omenapuu_vanha").0, leaning, leaning + offset, facts("omenapuu_nuori").0];
    let mut scratch = YardScratch::default();
    // per crown, per scale: [apples apart, over the building, over an edge, over a bush]: houses,
    // greatest mm
    let mut found = [[[(0usize, 0f64); 4]; 2]; 4];
    let (mut houses_with_apples, mut apples_by_member, mut rows_by_member) = (0, [0usize; 3], [0usize; 2]);
    for row in crate::simulation::parcels::plot::fixtures::PACK {
        for (w, d) in [
            (24_000, 40_000),
            (28_000, 50_000),
            (35_000, 60_000),
            (22_000, 32_000),
        ] {
            for key in [0x5EED, 0xBEEF] {
                let Some((plots, world, saved)) = land(row.0, w, d, key) else {
                    continue;
                };
                for i in 0..PlotForm::COUNT {
                    let form = PlotForm::of_index(i);
                    let (props, plan) = garden_of(&plots, &world, &saved, form, &mut scratch, |_, _, _| Ok(()));
                    let inputs = GardenInputs::of(&scratch, plots.layout(form).building(), &props, &saved, form.byte());
                    if plan.plants[3].is_some() {
                        rows_by_member[usize::from(row_pick(inputs.value) % 4 == 3)] += 1;
                    }
                    for g in plan.plants[1..3].iter().flatten() {
                        apples_by_member[match g.pick % 100 {
                            0..50 => 0,
                            50..75 => 1,
                            _ => 2,
                        }] += 1;
                    }
                    let apples: Vec<[f64; 2]> = (plan.plants[1..3].iter().flatten())
                        .map(|g| [g.at[0] as f64, g.at[1] as f64])
                        .collect();
                    if apples.is_empty() {
                        continue;
                    }
                    houses_with_apples += 1;
                    let n = inputs.polygon.len();
                    let f = |p: Point| [p[0] as f64, p[1] as f64];
                    let to_segment = |p: [f64; 2], a: [f64; 2], b: [f64; 2]| {
                        let (e, q) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
                        let t = ((q[0] * e[0] + q[1] * e[1]) / (e[0] * e[0] + e[1] * e[1])).clamp(0.0, 1.0);
                        (q[0] - t * e[0]).hypot(q[1] - t * e[1])
                    };
                    let r = inputs.building;
                    let to_box = |p: [f64; 2]| {
                        let da = (r[0] as f64 - p[0]).max(p[0] - r[2] as f64).max(0.0);
                        let db = (r[1] as f64 - p[1]).max(p[1] - r[3] as f64).max(0.0);
                        da.hypot(db)
                    };
                    for (m, crown) in crowns.into_iter().enumerate() {
                        for (s, scale) in [1.0, 1.10].into_iter().enumerate() {
                            let c = crown * scale;
                            let mut over = [0f64; 4];
                            if let [a, b] = apples[..] {
                                over[0] = 2.0 * c - (a[0] - b[0]).hypot(a[1] - b[1]);
                            }
                            for a in &apples {
                                over[1] = over[1].max(c - to_box(*a));
                                let edge = (0..n)
                                    .map(|k| to_segment(*a, f(inputs.polygon[k]), f(inputs.polygon[(k + 1) % n])))
                                    .fold(f64::MAX, f64::min);
                                over[2] = over[2].max(c - edge);
                                for g in plan.plants[3..].iter().flatten() {
                                    let d = (a[0] - g.at[0] as f64).hypot(a[1] - g.at[1] as f64);
                                    over[3] = over[3].max(c + bush - d);
                                }
                            }
                            for (k, o) in over.into_iter().enumerate() {
                                if o > 0.0 {
                                    found[m][s][k].0 += 1;
                                    found[m][s][k].1 = found[m][s][k].1.max(o);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    for (m, name) in ["old", "leaning on its trunk", "leaning at its reach", "young"].into_iter().enumerate() {
        eprintln!(
            "V41C {name} apple crown {:.0} mm on {houses_with_apples} houses with apple trees: (houses, \
             greatest mm) two crowns, over the building's box, over the parcel's edge, over a bush: \
             scale 1 {:?}, scale 1.10 {:?}",
            crowns[m], found[m][0], found[m][1]
        );
    }
    eprintln!(
        "V41C members by the draws on the sweep: apple trees old, leaning, young {apples_by_member:?}; \
         rows mature, young {rows_by_member:?}"
    );
    assert!(houses_with_apples > 0);
}
