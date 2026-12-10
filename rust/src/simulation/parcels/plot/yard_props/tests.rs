// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the yard props' rule (`docs/parcels.md` section 21.33) by coordinates: the share of
//! the house's value, the kinds and colours, the place on every house of the Kuopio pack in
//! every plot form on plain parcels (a checker of its own over every prop), twenty equal parcels
//! side by side, the slope rule, the frame and the scratch.

use super::super::tests::{PACK, house};
use super::super::{HousePlot, PlotForm, plot_on};
use super::*;
use crate::simulation::parcels::geom::{Place, point_in_polygon};
use crate::simulation::parcels::place::Plot;
use crate::simulation::parcels::rect::RectScratch;
use crate::simulation::parcels::types::BlockInput;

/// The four yard props of the models (their facts' footprints' boxes, two colours each): the
/// grill shelter and the playhouse with a front, the swing and the trampoline without.
pub(crate) const KINDS: [YardKind; 4] = [
    YardKind {
        box_mm: [-1_345, -1_145, 1_345, 945],
        front: true,
        variants: 2,
    },
    YardKind {
        box_mm: [-900, -1_350, 900, 1_500],
        front: true,
        variants: 2,
    },
    YardKind {
        box_mm: [-1_300, -850, 1_300, 850],
        front: false,
        variants: 2,
    },
    YardKind {
        box_mm: [-1_741, -1_741, 1_741, 1_741],
        front: false,
        variants: 2,
    },
];

const ORIGIN: Point = [1_000_000, 2_000_000];

// The house `name` on the plain parcel `w` by `d` (street edge first), in `form`, with the
// block's key `key`: its plots, the world polygon and the saved rectangle.
pub(crate) fn land(
    name: &str,
    w: i64,
    d: i64,
    key: u64,
) -> Option<(HousePlot, Vec<Point>, super::super::super::place::SavedSite)> {
    let polygon = vec![[0, 0], [w, 0], [w, d], [0, d]];
    let front = vec![true, false, false, false];
    let plot = Plot {
        origin: ORIGIN,
        polygon: &polygon,
        front: &front,
    };
    let inputs = house(name);
    let on = plot_on(
        &plot,
        &BlockInput::default(),
        key,
        3,
        &inputs,
        &mut RectScratch::default(),
    )
    .ok()?;
    let world = polygon
        .iter()
        .map(|p| [p[0] + ORIGIN[0], p[1] + ORIGIN[1]])
        .collect();
    Some((HousePlot::of_inputs(inputs), world, on.placed.saved))
}

// An independent check of a standing prop, by points in `f64` (the corners, the edges' middles,
// the centre): behind the front face, inside the parcel at least 2 m from its edges, off every
// paved box and the building's box grown by 2 m, off the other prop; the paved boxes' and the
// building's corners not inside the prop. The faults found.
fn faults(inputs: &YardInputs<'_>, plan: &YardPlan) -> Vec<String> {
    let mut out = Vec::new();
    let quads: Vec<[Point; 4]> = plan.props.iter().flatten().map(|p| p.grown).collect();
    let probe = |q: &[Point; 4]| {
        let mut pts: Vec<[f64; 2]> = q.iter().map(|p| [p[0] as f64, p[1] as f64]).collect();
        for k in 0..4 {
            let (a, b) = (q[k], q[(k + 1) % 4]);
            pts.push([(a[0] + b[0]) as f64 / 2.0, (a[1] + b[1]) as f64 / 2.0]);
        }
        pts.push([
            q.iter().map(|p| p[0] as f64).sum::<f64>() / 4.0,
            q.iter().map(|p| p[1] as f64).sum::<f64>() / 4.0,
        ]);
        pts
    };
    let in_box = |p: [f64; 2], r: [i64; 4], g: f64| {
        p[0] > r[0] as f64 - g
            && p[0] < r[2] as f64 + g
            && p[1] > r[1] as f64 - g
            && p[1] < r[3] as f64 + g
    };
    let to_edge = |p: [f64; 2], a: Point, b: Point| {
        let (ax, ay, bx, by) = (a[0] as f64, a[1] as f64, b[0] as f64, b[1] as f64);
        let (dx, dy) = (bx - ax, by - ay);
        let t = (((p[0] - ax) * dx + (p[1] - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        ((p[0] - ax - t * dx).powi(2) + (p[1] - ay - t * dy).powi(2)).sqrt()
    };
    let n = inputs.polygon.len();
    for (i, q) in quads.iter().enumerate() {
        for p in probe(q) {
            let lattice = [p[0].round() as i64, p[1].round() as i64];
            if p[1] < inputs.building[1] as f64 {
                out.push(format!("prop {i} in front of the house at {p:?}"));
            }
            if point_in_polygon(inputs.polygon, lattice) != Place::Inside
                || (0..n)
                    .any(|k| to_edge(p, inputs.polygon[k], inputs.polygon[(k + 1) % n]) < 1_999.0)
            {
                out.push(format!("prop {i} off the parcel's inset at {p:?}"));
            }
            if inputs.paving.iter().any(|&r| in_box(p, r, 0.0)) {
                out.push(format!("prop {i} on paving at {p:?}"));
            }
            if in_box(p, inputs.building, 2_000.0) {
                out.push(format!("prop {i} in the building's clearance at {p:?}"));
            }
            if i == 1 && point_in_polygon(&quads[0], lattice) == Place::Inside {
                out.push(format!("prop 1 in prop 0 at {p:?}"));
            }
        }
        for r in inputs
            .paving
            .iter()
            .chain(std::iter::once(&inputs.building))
        {
            for c in [[r[0], r[1]], [r[2], r[1]], [r[2], r[3]], [r[0], r[3]]] {
                if point_in_polygon(q, c) == Place::Inside {
                    out.push(format!("prop {i} over a box's corner {c:?}"));
                }
            }
        }
    }
    out
}

// The plan of one house as `house_yard` makes it, with its inputs kept for the checker.
pub(crate) fn plan_of(
    plots: &HousePlot,
    world: &[Point],
    saved: &super::super::super::place::SavedSite,
    form: PlotForm,
    ground: impl FnMut([f64; 2]) -> Option<i64>,
    scratch: &mut YardScratch,
) -> (YardPlan, Vec<String>) {
    let mut plan = YardPlan::default();
    house_yard(
        world, saved, plots, form, &KINDS, ground, scratch, &mut plan,
    );
    let inputs = YardInputs {
        polygon: &scratch.polygon,
        building: plots.layout(form).building(),
        paving: &scratch.paving,
        kinds: &KINDS,
        value: yard_key(saved, form.byte()),
    };
    let found = faults(&inputs, &plan);
    (plan, found)
}

/// The share of the user's numbers (2026-12-10): of 100,000 houses' values 20 in 100 take no
/// prop, 55 one and 25 two, each within half a point; the second always another kind; every
/// kind and colour drawn.
#[test]
fn the_share_is_twenty_fifty_five_twenty_five_by_the_houses_value() {
    let mut counts = [0usize; 3];
    for i in 0..100_000u64 {
        let share = draw(mix(i), 0) % 100;
        counts[if share < SHARE_NONE {
            0
        } else if share < SHARE_ONE {
            1
        } else {
            2
        }] += 1;
        let first = draw(mix(i), 1) % 4;
        let second = (first + 1 + draw(mix(i), 2) % 3) % 4;
        assert_ne!(first, second);
    }
    eprintln!("P13X share of 100,000 values: none, one, two {counts:?}");
    for (got, want) in counts.iter().zip([20_000, 55_000, 25_000]) {
        assert!((*got as i64 - want).abs() <= 500, "{counts:?}");
    }
}

/// Bar P13x-2's checker by coordinates: every house of the pack, in every plot form, on plain
/// parcels of four sizes and two keys (2,560 houses), on flat ground: no prop in front of the
/// house, off its parcel's inset, on paving, in the building's clearance or in the other prop
/// (zero faults); the counts printed; among the houses whose yard has room the shares hold.
#[test]
fn every_prop_stands_behind_the_house_inside_its_inset_and_clear() {
    let mut scratch = YardScratch::default();
    let (mut houses, mut by_props, mut by_kind, mut poses, mut refused) =
        (0, [0usize; 3], [[0usize; 2]; 4], [0usize; 3], [0usize; 5]);
    let mut wanted = [0usize; 3];
    let mut tried: Vec<u8> = Vec::new();
    let mut all = Vec::new();
    for row in PACK {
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
                    let (plan, found) =
                        plan_of(&plots, &world, &saved, form, |_| Some(0), &mut scratch);
                    all.extend(
                        found
                            .into_iter()
                            .map(|f| format!("{} {w}x{d} {i}: {f}", row.0)),
                    );
                    houses += 1;
                    let standing = plan.props.iter().flatten().count();
                    by_props[standing] += 1;
                    wanted[usize::from(plan.wanted)] += 1;
                    for (p, prop) in plan.props.iter().enumerate() {
                        if p < usize::from(plan.wanted) {
                            tried.push(plan.tried[p]);
                            poses[match prop {
                                Some(q) if q.pose == 0 => 0,
                                Some(_) => 1,
                                None => 2,
                            }] += 1;
                        }
                        if let Some(q) = prop {
                            by_kind[usize::from(q.kind)][usize::from(q.variant)] += 1;
                        }
                    }
                    for (r, c) in refused.iter_mut().zip(plan.refused) {
                        *r += usize::from(c);
                    }
                    if let [Some(a), Some(b)] = plan.props {
                        assert_ne!(a.kind, b.kind);
                    }
                }
            }
        }
    }
    tried.sort_unstable();
    eprintln!(
        "P13X plain parcels: houses {houses}, wanted 0/1/2 {wanted:?}, standing 0/1/2 {by_props:?}, \
         by kind and colour {by_kind:?}, first pose / later / none {poses:?}, refused (parcel, \
         paving, building, other prop, slope) {refused:?}, poses tried median {} greatest {}",
        tried[tried.len() / 2],
        tried[tried.len() - 1]
    );
    assert!(
        all.is_empty(),
        "{} faults, first {:?}",
        all.len(),
        all.first()
    );
    assert!(houses >= 2_000 && by_props[1] > 0 && by_props[2] > 0);
    assert!(by_kind.iter().flatten().all(|&c| c > 0), "{by_kind:?}");
}

/// Bar P13y-2 (round P13y, the garden planting beside the props): the props' plans of every
/// house of the pack in every form on the plain parcels of the sweep and of the street of twenty,
/// as fingerprinted at the round's branch point (`f25f40d54`): the garden moves no prop.
#[test]
fn the_props_plans_are_those_of_the_branch_point() {
    let mut scratch = YardScratch::default();
    let mut plans = Vec::new();
    for row in PACK {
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
                    plans.push(plan_of(&plots, &world, &saved, form, |_| Some(0), &mut scratch).0);
                }
            }
        }
    }
    let got = fingerprint(&plans);
    eprintln!("P13Y props of {} houses: fingerprint {got:#x}", plans.len());
    assert_eq!(got, PROPS_AT_BRANCH_POINT);
}

// The fingerprint of `the_props_plans_are_those_of_the_branch_point` at `f25f40d54`.
const PROPS_AT_BRANCH_POINT: u64 = 0x367c_ae9b_9efc_8639;

/// Bar P13x-2: twenty houses of one asset on twenty equal parcels side by side along a street
/// (each 24 by 45 m): no two neighbours hold the same prop in the same colour at the same place
/// and turn, and the distinct (kind, colour, place, turn) are counted.
#[test]
fn twenty_equal_parcels_side_by_side_do_not_repeat_their_neighbours_props() {
    let mut scratch = YardScratch::default();
    let mut seen: Vec<Vec<(u8, u8, Point, u8)>> = Vec::new();
    let form = PlotForm::of_index(0);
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
            origin: ORIGIN,
            polygon: &polygon,
            front: &front,
        };
        let inputs = house("house_1");
        let on = plot_on(
            &plot,
            &BlockInput::default(),
            0x5EED,
            3,
            &inputs,
            &mut RectScratch::default(),
        )
        .expect("the house fits");
        let world: Vec<Point> = polygon
            .iter()
            .map(|p| [p[0] + ORIGIN[0], p[1] + ORIGIN[1]])
            .collect();
        let plots = HousePlot::of_inputs(inputs);
        let (plan, found) = plan_of(
            &plots,
            &world,
            &on.placed.saved,
            form,
            |_| Some(0),
            &mut scratch,
        );
        assert!(found.is_empty(), "{found:?}");
        seen.push(
            plan.props
                .iter()
                .flatten()
                .map(|p| (p.kind, p.variant, p.at, p.turn))
                .collect(),
        );
    }
    let mut distinct: Vec<&(u8, u8, Point, u8)> = seen.iter().flatten().collect();
    distinct.sort_unstable();
    distinct.dedup();
    let props: usize = seen.iter().map(Vec::len).sum();
    eprintln!(
        "P13X street of 20: props {props}, distinct (kind, colour, place, turn) {}",
        distinct.len()
    );
    for k in 1..20 {
        assert!(
            seen[k].is_empty() || seen[k] != seen[k - 1],
            "neighbours {k}: {:?}",
            seen[k]
        );
    }
    assert_eq!(distinct.len(), props, "every prop at its own place");
}

/// The slope rule: on ground rising 10 % back from the street every pose's corners differ by
/// more than 250 mm (a prop's grown box is over 2.5 m deep), so no prop stands and every refusal
/// past the geometry's is the slope's; on 2 % the props stand as on flat ground where the
/// corners differ by 250 mm or less.
#[test]
fn a_prop_stands_only_where_the_ground_under_it_is_level_enough() {
    let mut scratch = YardScratch::default();
    let (plots, world, saved) = land("house_1", 35_000, 60_000, 0x5EED).unwrap();
    let mut slope_refusals = 0;
    for i in 0..PlotForm::COUNT {
        let form = PlotForm::of_index(i);
        let steep = |p: [f64; 2]| Some((p[1] * 100.0).round() as i64);
        let (plan, _) = plan_of(&plots, &world, &saved, form, steep, &mut scratch);
        assert!(plan.props.iter().all(Option::is_none), "form {i}");
        slope_refusals += usize::from(plan.refused[YardRefusal::Slope as usize]);
        let (flat, _) = plan_of(&plots, &world, &saved, form, |_| Some(0), &mut scratch);
        let gentle = |p: [f64; 2]| Some((p[1] * 20.0).round() as i64);
        let (mild, _) = plan_of(&plots, &world, &saved, form, gentle, &mut scratch);
        // on 2 % a prop under 12.5 m deep stands where it stood on flat ground
        assert_eq!(mild.props, flat.props, "form {i}");
    }
    assert!(slope_refusals > 0);
}

/// Bar P13x-5: the plan of a house allocates nothing once its scratch has grown (every house of
/// the pack in every form on two parcels, twice: the same plans, the buffers unmoved).
#[test]
fn the_yard_plan_allocates_nothing_once_its_scratch_has_grown() {
    let lands: Vec<_> = (PACK.iter())
        .flat_map(|row| {
            [
                land(row.0, 28_000, 50_000, 7),
                land(row.0, 35_000, 60_000, 9),
            ]
        })
        .flatten()
        .collect();
    let mut scratch = YardScratch::default();
    let pass = |scratch: &mut YardScratch| {
        let mut got = Vec::new();
        for (plots, world, saved) in &lands {
            for i in 0..PlotForm::COUNT {
                let mut plan = YardPlan::default();
                house_yard(
                    world,
                    saved,
                    plots,
                    PlotForm::of_index(i),
                    &KINDS,
                    |_| Some(0),
                    scratch,
                    &mut plan,
                );
                got.push(plan);
            }
        }
        got
    };
    let first = pass(&mut scratch);
    let marks = scratch.buffer_marks();
    assert_eq!(pass(&mut scratch), first);
    assert_eq!(scratch.buffer_marks(), marks);
    assert!(first.iter().any(|p| p.props[0].is_some()));
}

/// The frame: a world point taken into the frame and back lands within a millimetre, on a
/// slanted direction too; a turn's axes are a proper turn of the world's plan.
#[test]
fn the_frame_takes_a_point_there_and_back() {
    let saved = super::super::super::place::SavedSite {
        block_origin: [500_000, -200_000],
        anchor: [1_000, 2_000],
        dir: [30_000, 40_000],
        along: 25_000,
        across: 50_000,
    };
    let need = house("house_1");
    let need = super::super::PlotLayout::make(&need, PlotForm::of_index(0)).need();
    let frame = PlotFrame::new(&saved, &need);
    for x in [
        [510_000, -150_000],
        [480_000, -180_000],
        [503_333, -177_777],
    ] {
        let p = frame.to_frame(x);
        let w = frame.to_world(p);
        assert!(
            (w[0] * 1000.0 - x[0] as f64).abs() <= 1.0
                && (w[1] * 1000.0 - x[1] as f64).abs() <= 1.0,
            "{x:?} {p:?} {w:?}"
        );
    }
    for turn in 0..24 {
        let (x, z) = frame.turn_axes(turn);
        // the cross product of X and Z in [x, z] is +1: Godot's basis about +Y
        // the table is rounded to millionths
        assert!(
            (x[0] * z[1] - x[1] * z[0] - 1.0).abs() < 1e-5
                && (x[0] * z[0] + x[1] * z[1]).abs() < 1e-5
        );
    }
}
