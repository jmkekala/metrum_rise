// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the lot props' rule (`docs/parcels.md` section 21.37) by coordinates, with the test
//! pack's manifests (`godot/tests/mods/lot-props`): every shop of the Kuopio pack in every form
//! on plain and cut parcels, each prop checked by a checker of its own; the level, the share and
//! the rank's fallback; the slope; the twelve a plot; the scratch.

use super::super::shops::ShopInputs;
use super::super::shops::tests::{PACK, on, overlaps, pack_shop, rectangle, street_first};
use super::super::yard_props::TURNS;
use super::*;
use crate::assets::AssetRegistry;
use crate::simulation::parcels::place::SavedSite;

/// The lot props' test pack registered alone: prop indices from 0.
fn registry() -> AssetRegistry {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../godot/tests/mods/lot-props/assets");
    let mut registry = AssetRegistry::default();
    for folder in std::fs::read_dir(dir).unwrap() {
        let text = std::fs::read_to_string(folder.unwrap().path().join("asset.toml")).unwrap();
        registry.register("lot-props", text.parse().unwrap(), String::new());
    }
    registry
}

fn wants<'a>(registry: &'a AssetRegistry, own: &str, level: u8) -> LotWants<'a> {
    LotWants { rows: [registry.lot_uses("shop"), registry.lot_uses(own)], level }
}

// A shop on `polygon` (street edge first): its plots, the world polygon and the saved rectangle.
fn land(shop: ShopInputs, polygon: &[Point]) -> (ShopPlot, Vec<Point>, SavedSite) {
    let placed = on(polygon, &street_first(polygon.len()), &shop).expect("the shop fits").placed;
    let world = polygon.iter().map(|p| [p[0] + 1_000_000, p[1] + 2_000_000]).collect();
    (ShopPlot::of_inputs(shop), world, placed.saved)
}

fn forms(plots: &ShopPlot) -> Vec<PlotForm> {
    (0..PlotForm::COUNT)
        .map(PlotForm::of_index)
        .filter(|&form| plots.layout_of(form).is_some())
        .collect()
}

// The checker, apart from the plan's own tests: the faults of `plan` on `layout`. A prop stands
// at a quarter turn, its front where its slot says; its footprint off every aisle, lane, front
// path and porch and at most 200 mm into a place, at its head; on bare ground its box grown by
// 500 mm off every paved surface and off the building, inside the parcel 2 m from its edges, and
// off every other prop's.
fn faults(layout: &ShopLayout, scratch: &YardScratch, registry: &AssetRegistry, plan: &LotPlan) -> Vec<String> {
    let mut out = Vec::new();
    let kinds: Vec<YardKind> = (registry.yard_prop_ids())
        .map(|id| registry.get(id).unwrap().manifest.prop_yard().unwrap().kind())
        .collect();
    let boxed = |prop: &YardProp, g: i64| {
        let [x0, z0, x1, z1] = kinds[usize::from(prop.kind)].box_mm;
        let [c, s] = TURNS[usize::from(prop.turn)].map(|v| v / 1_000_000);
        let (mut lo, mut hi) = ([i64::MAX; 2], [i64::MIN; 2]);
        for (x, z) in [(x0 - g, z0 - g), (x1 + g, z1 + g)] {
            let p = [prop.at[0] - x * s + z * c, prop.at[1] + x * c + z * s];
            lo = [lo[0].min(p[0]), lo[1].min(p[1])];
            hi = [hi[0].max(p[0]), hi[1].max(p[1])];
        }
        [lo[0], lo[1], hi[0], hi[1]]
    };
    let mut ways: Vec<[i64; 4]> = (0..layout.aisles()).map(|g| layout.aisle(g)).collect();
    ways.extend([layout.lane(), layout.right_lane(), layout.cross_aisle()].into_iter().flatten());
    let fs = layout.court()[3];
    ways.push([0, fs - WALK_WIDTH_MM, layout.need().width, fs]);
    ways.push(layout.building());
    let props: Vec<(LotSlot, YardProp)> = plan.props.iter().flatten().copied().collect();
    if props.len() != plan.count {
        out.push("the count is not the props'".into());
    }
    for (i, (slot, prop)) in props.iter().enumerate() {
        let foot = boxed(prop, 0);
        let front = match slot {
            LotSlot::Island => [TO_HIGH_A, TO_LOW_A].contains(&prop.turn),
            LotSlot::CourtSide => prop.turn == TO_BUILDING,
            LotSlot::DriveMouth | LotSlot::StreetCorner => prop.turn == TO_STREET,
        };
        if !front {
            out.push(format!("{slot:?} {i} faces {}", prop.turn));
        }
        if ways.iter().any(|&w| overlaps(foot, w)) {
            out.push(format!("{slot:?} {i} on a way {foot:?}"));
        }
        for p in 0..layout.places() {
            let (r, _) = layout.place(p);
            let into = (foot[2].min(r[2]) - foot[0].max(r[0])).min(foot[3].min(r[3]) - foot[1].max(r[1]));
            if into > 0 && (*slot != LotSlot::Island || foot[2].min(r[2]) - foot[0].max(r[0]) > 200) {
                out.push(format!("{slot:?} {i} {into} into place {p}"));
            }
        }
        let grown = boxed(prop, 500);
        for (j, (_, other)) in props.iter().enumerate().skip(i + 1) {
            if overlaps(grown, boxed(other, 0)) || overlaps(foot, boxed(other, 500)) {
                out.push(format!("{slot:?} {i} within 500 of {j}"));
            }
        }
        if *slot == LotSlot::Island {
            continue;
        }
        if scratch.paving.iter().any(|&r| overlaps(grown, r)) {
            out.push(format!("{slot:?} {i} on paving {grown:?}"));
        }
        // inside a convex parcel, 2 m from every edge: each corner's distance to each edge's line
        let n = scratch.polygon.len();
        for c in [[grown[0], grown[1]], [grown[2], grown[1]], [grown[2], grown[3]], [grown[0], grown[3]]] {
            for k in 0..n {
                let (a, b) = (scratch.polygon[k], scratch.polygon[(k + 1) % n]);
                let (ex, ey) = ((b[0] - a[0]) as f64, (b[1] - a[1]) as f64);
                let d = (ex * (c[1] - a[1]) as f64 - ey * (c[0] - a[0]) as f64) / ex.hypot(ey);
                if d < 1_999.0 {
                    out.push(format!("{slot:?} {i} {d} mm inside edge {k}"));
                }
            }
        }
    }
    out
}

fn plan_on(
    (plots, world, saved): &(ShopPlot, Vec<Point>, SavedSite),
    form: PlotForm,
    wants: LotWants<'_>,
    ground: impl FnMut([f64; 2]) -> Option<i64>,
    scratch: &mut YardScratch,
) -> LotPlan {
    let mut plan = LotPlan::default();
    shop_yard(world, saved, plots, form, wants, ground, scratch, &mut plan).expect("the form");
    plan
}

/// The registry's rows: each set's sorted by slot, rank and asset; a lot prop is no house's; the
/// indices follow the houses' props when those come after; a replaced manifest is read again.
#[test]
fn the_registry_sorts_each_sets_rows_and_keeps_lot_props_out_of_the_houses_pool() {
    let mut registry = registry();
    let rows = |r: &AssetRegistry, set: &str| -> Vec<(LotSlot, u8, String)> {
        let ids: Vec<&str> = r.yard_prop_ids().collect();
        (r.lot_uses(set).iter())
            .map(|u| (u.slot, u.rank, ids[usize::from(u.prop)].rsplit('.').next().unwrap().into()))
            .collect()
    };
    let shop = rows(&registry, "shop");
    let named = |slot, rank, id: &str| (slot, rank, id.to_string());
    assert_eq!(
        shop,
        [
            named(LotSlot::Island, 0, "pysakointivalaisin_kaksivartinen"),
            named(LotSlot::Island, 1, "pysakointivalaisin_yksivartinen"),
            named(LotSlot::DriveMouth, 0, "postilaatikkorivi_kahdeksan"),
            named(LotSlot::CourtSide, 0, "jateastia_660l_pari"),
        ]
    );
    let grocery = rows(&registry, "grocery");
    assert_eq!(
        grocery,
        [
            named(LotSlot::StreetCorner, 0, "kierratyspiste_nelja"),
            named(LotSlot::StreetCorner, 1, "keraysastia_kartonki"),
            named(LotSlot::StreetCorner, 1, "keraysastia_metalli"),
        ]
    );
    assert!(registry.lot_uses("steel").is_empty());
    let mut kinds = Vec::new();
    registry.yard_kinds(&mut kinds);
    assert!(kinds.is_empty() && registry.holds_yard_props() == (false, true));
    let swing = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../godot/tests/mods/yard-props/assets/prop.yard.pihakeinu/asset.toml"
    ));
    registry.register("yard-props", swing.parse().unwrap(), String::new());
    registry.yard_kinds(&mut kinds);
    assert_eq!((kinds.len(), registry.holds_yard_props()), (1, (true, true)));
    assert_eq!(registry.yard_prop_ids().next(), Some("yard-props:prop.yard.pihakeinu"));
    assert_eq!((rows(&registry, "shop"), rows(&registry, "grocery")), (shop, grocery));
    // the swing made a lot prop: out of the houses' pool, in its set
    let lot = format!("{swing}\n[[prop.yard.use]]\nset = \"swings\"\nslot = \"court_side\"\n");
    registry.register("yard-props", lot.parse().unwrap(), String::new());
    assert_eq!(registry.holds_yard_props(), (false, true));
    assert_eq!(rows(&registry, "swings").len(), 1);
}

/// The checker over every shop of the pack in every form it takes, on its smallest parcel, a
/// larger one and one with a cut back corner, taking the shop's and the grocery's sets: 0
/// faults; every slot used; the counts printed.
#[test]
fn every_lot_prop_stands_clear_on_every_shop_in_every_form() {
    let registry = registry();
    let (mut plots_seen, mut by_slot, mut refused) = (0, [0usize; 4], [0usize; 7]);
    let mut by_shop: Vec<(&str, usize)> = Vec::new();
    let mut scratch = YardScratch::default();
    let mut all = Vec::new();
    for (i, row) in PACK.iter().enumerate() {
        let need = ShopLayout::make(&pack_shop(i)).need();
        let (w, d) = (need.width, need.depth + 20_000);
        let cut = vec![[0, 0], [w + 9_000, 0], [w + 9_000, d], [6_000, d], [0, d - 9_000]];
        for polygon in [rectangle(w, d), rectangle(w + 16_000, d), cut] {
            let site = land(pack_shop(i), &polygon);
            for form in forms(&site.0) {
                let wants = wants(&registry, "grocery", 1);
                let plan = plan_on(&site, form, wants, |_| Some(0), &mut scratch);
                let layout = site.0.layout_of(form).unwrap();
                all.extend(
                    (faults(layout, &scratch, &registry, &plan).into_iter())
                        .map(|f| format!("{} {form:?}: {f}", row.0)),
                );
                plots_seen += 1;
                for (slot, _) in plan.props.iter().flatten() {
                    by_slot[*slot as usize] += 1;
                }
                for (sum, n) in refused.iter_mut().zip(plan.refused) {
                    *sum += usize::from(n);
                }
                by_shop.push((row.0, plan.count));
            }
        }
    }
    by_shop.dedup();
    eprintln!(
        "PARCEL-92 shops: {plots_seen} plots, standing by slot (island, drive mouth, court side, \
         street corner) {by_slot:?}, left out (level, share, room, parcel, paving, slope, full) \
         {refused:?}; props a plot {by_shop:?}"
    );
    assert!(all.is_empty(), "{} faults, first {:?}", all.len(), all.first());
    assert!(by_slot.iter().all(|&n| n > 0), "{by_slot:?}");
}

/// The grocery's plot by coordinates: a double lamp on the head line its second and third
/// columns share, a single one on the first column's outer line facing in; the row of four finds
/// no room beside the lane, a single container does.
#[test]
fn the_grocerys_props_by_coordinates() {
    let registry = registry();
    let i = PACK.iter().position(|row| row.0 == "grocery_store_1").unwrap();
    let need = ShopLayout::make(&pack_shop(i)).need();
    let site = land(pack_shop(i), &rectangle(need.width, need.depth));
    let form = PlotForm::of_index(0);
    let mut scratch = YardScratch::default();
    let plan = plan_on(&site, form, wants(&registry, "grocery", 3), |_| Some(0), &mut scratch);
    let ids: Vec<&str> = registry.yard_prop_ids().collect();
    let got: Vec<(LotSlot, &str, Point, u8)> = (plan.props.iter().flatten())
        .map(|(slot, p)| (*slot, ids[usize::from(p.kind)].rsplit('.').next().unwrap(), p.at, p.turn))
        .collect();
    assert_eq!(
        got,
        [
            (LotSlot::Island, "pysakointivalaisin_kaksivartinen", [25_850, 10_000], TO_HIGH_A),
            (LotSlot::Island, "pysakointivalaisin_yksivartinen", [9_850, 10_000], TO_HIGH_A),
            (LotSlot::StreetCorner, "keraysastia_kartonki", [3_250, 3_180], TO_STREET),
        ]
    );
}

/// The rows' data on a wide shop with its court in the middle, whose side boxes hold the row of
/// four: it stands, not the singles first; a level the row does not take, the share over 2,000
/// plots within three points of its 50, and the draws of two rows apart.
#[test]
fn the_level_the_share_and_the_rank_choose_the_props() {
    let registry = registry();
    let shop = || ShopInputs::of([-20_000, 0], [20_000, 12_000], [0, 0], 4, None);
    let need = ShopLayout::make(&shop()).need();
    let site = land(shop(), &rectangle(need.width, need.depth));
    let form = PlotForm::of_index(0);
    let layout = *site.0.layout_of(form).unwrap();
    let mut scratch = YardScratch::default();
    let plan = plan_on(&site, form, wants(&registry, "grocery", 1), |_| Some(0), &mut scratch);
    assert_eq!(faults(&layout, &scratch, &registry, &plan), Vec::<String>::new());
    let ids: Vec<&str> = registry.yard_prop_ids().collect();
    let corner: Vec<&str> = (plan.props.iter().flatten())
        .filter(|(slot, _)| *slot == LotSlot::StreetCorner)
        .map(|(_, p)| ids[usize::from(p.kind)].rsplit('.').next().unwrap())
        .collect();
    assert_eq!(corner[0], "kierratyspiste_nelja", "{corner:?}");
    let mail = |level: u8, value: u64| {
        let inputs = LotInputs {
            polygon: &scratch.polygon,
            paving: &scratch.paving,
            wants: wants(&registry, "", level),
            value,
        };
        let mut plan = LotPlan::default();
        plan_lot_props(&inputs, |slot| shop_rooms(&layout, slot), |_| Some(0), &mut plan);
        plan.props.iter().flatten().filter(|(slot, _)| *slot == LotSlot::DriveMouth).count()
    };
    let took = (0..2_000).filter(|&v| mail(2, mix(v)) > 0).count();
    eprintln!("PARCEL-92 share: {took} of 2,000 plots take a row of share 50");
    assert!((940..=1_060).contains(&took), "{took}");
    assert!((0..50).all(|v| mail(3, mix(v)) == 0), "level 3 is not the row's");
}

/// The slope rule and the cap: on ground rising 30 % along the street nothing stands (each
/// refusal the slope's, past the rooms'), on 1 % all that stand on level ground; rows asking for
/// more than twelve leave the rest out as `Full`.
#[test]
fn the_slope_and_the_cap_leave_props_out() {
    let registry = registry();
    let shop = || ShopInputs::of([-20_000, 0], [20_000, 12_000], [0, 0], 15, None);
    let need = ShopLayout::make(&shop()).need();
    let site = land(shop(), &rectangle(need.width, need.depth));
    let form = PlotForm::of_index(0);
    let mut scratch = YardScratch::default();
    let on_slope = |permille: f64, scratch: &mut YardScratch| {
        let ground = move |p: [f64; 2]| Some((p[0] * permille).round() as i64);
        plan_on(&site, form, wants(&registry, "grocery", 1), ground, scratch)
    };
    let (flat, mild, steep) =
        (on_slope(0.0, &mut scratch), on_slope(10.0, &mut scratch), on_slope(300.0, &mut scratch));
    assert!(flat.count > 0);
    assert_eq!(mild.props, flat.props);
    assert_eq!(steep.count, 0);
    assert!(steep.refused[LotRefusal::Slope as usize] > 0);
    let single = registry.lot_uses("grocery")[2];
    let many = [LotUse { count: 20, ..single }];
    let wants = LotWants { rows: [&many, &[]], level: 1 };
    let roomy = |slot| match slot {
        LotSlot::StreetCorner => {
            let mut rooms = Rooms::default();
            rooms.push([2_000, 2_000, 60_000, 6_000], TO_STREET);
            rooms
        }
        _ => Rooms::default(),
    };
    let land = rectangle(62_000, 40_000);
    let inputs = LotInputs { polygon: &land, paving: &[], wants, value: 7 };
    let mut plan = LotPlan::default();
    plan_lot_props(&inputs, roomy, |_| Some(0), &mut plan);
    assert_eq!((plan.count, plan.refused[LotRefusal::Full as usize]), (LOT_PROPS_MAX, 8));
}

/// The plan allocates nothing once its scratch has grown (every shop of the pack in every form,
/// twice: the same plans, the buffers unmoved; the plan itself is a fixed array).
#[test]
fn the_lot_plan_allocates_nothing_once_its_scratch_has_grown() {
    let registry = registry();
    let lands: Vec<_> = (0..PACK.len())
        .map(|i| {
            let need = ShopLayout::make(&pack_shop(i)).need();
            land(pack_shop(i), &rectangle(need.width + 4_000, need.depth + 20_000))
        })
        .collect();
    let mut scratch = YardScratch::default();
    let pass = |scratch: &mut YardScratch| -> Vec<LotPlan> {
        (lands.iter())
            .flat_map(|site| forms(&site.0).into_iter().map(move |form| (site, form)))
            .map(|(site, form)| plan_on(site, form, wants(&registry, "grocery", 1), |_| Some(0), scratch))
            .collect()
    };
    let first = pass(&mut scratch);
    let marks = scratch.buffer_marks();
    assert_eq!(pass(&mut scratch), first);
    assert_eq!(scratch.buffer_marks(), marks);
    assert!(first.iter().any(|plan| plan.count > 0));
}
