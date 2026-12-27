// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the lot props' rule (`docs/parcels.md` section 21.37) by coordinates, with the test
//! pack's manifests (`godot/tests/mods/lot-props`): every shop of the Kuopio pack in every form
//! on plain and cut parcels, each prop checked by a checker of its own; every shop, factory and
//! row house of the frozen packs with its yard lamps (`PARCEL-94`) by the same checker; the level,
//! the share and the rank's fallback; the slope; the twelve a plot; the scratch.

use super::super::shops::{ShopInputs, ShopPlot};
use super::super::shops::tests::{PACK, on, overlaps, pack_shop, rectangle, street_first};
use super::super::yard_props::TURNS;
use super::super::{PlotForm, Recipe};
use super::*;
use crate::assets::{AssetRegistry, SiteSurfaceMaterial};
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
fn land(shop: ShopInputs, polygon: &[Point]) -> (AssetPlots, Vec<Point>, SavedSite) {
    let placed = on(polygon, &street_first(polygon.len()), &shop).expect("the shop fits").placed;
    let world = polygon.iter().map(|p| [p[0] + 1_000_000, p[1] + 2_000_000]).collect();
    (AssetPlots::Shop(ShopPlot::of_inputs(shop)), world, placed.saved)
}

fn shop_layout(plots: &AssetPlots, form: PlotForm) -> Option<&ShopLayout> {
    match LotLayout::of(plots, PlotChoice::from_byte(form.byte())?)? {
        LotLayout::Shop(layout) => Some(layout),
        _ => None,
    }
}

// The forms the asset takes.
fn forms(plots: &AssetPlots) -> Vec<PlotForm> {
    (0..PlotForm::COUNT)
        .map(PlotForm::of_index)
        .filter(|form| LotLayout::of(plots, PlotChoice::from_byte(form.byte()).unwrap()).is_some())
        .collect()
}

// What a layout keeps clear and its places: the aisles and a cross aisle, the dock lanes, a
// factory's turning yards and bays, the building; a shop's front path over its whole width.
fn kept_clear(layout: LotLayout<'_>) -> (Vec<[i64; 4]>, Vec<[i64; 4]>) {
    let (mut ways, places): (Vec<[i64; 4]>, Vec<[i64; 4]>) = match layout {
        LotLayout::Shop(l) => {
            let fs = l.court()[3];
            let mut ways = vec![[0, fs - WALK_WIDTH_MM, l.need().width, fs], l.building()];
            ways.extend([l.lane(), l.right_lane(), l.cross_aisle()].into_iter().flatten());
            ways.extend((0..l.aisles()).map(|g| l.aisle(g)));
            (ways, (0..l.places()).map(|p| l.place(p).0).collect())
        }
        LotLayout::Industry(l) => {
            let mut ways: Vec<_> = (0..l.aisles()).map(|g| l.aisle(g)).collect();
            ways.extend(l.cross_aisle());
            for dock in l.docks() {
                ways.extend([Some(dock.lane), dock.yard, Some(dock.bay)].into_iter().flatten());
            }
            ways.push(l.building());
            (ways, (0..l.places()).map(|p| l.place(p).0).collect())
        }
        LotLayout::Row(l) => {
            let mut ways: Vec<_> = (0..l.aisles()).map(|g| l.aisle(g)).collect();
            ways.extend([l.front_path(), l.building()]);
            (ways, (0..l.places()).map(|p| l.place(p).0).collect())
        }
    };
    ways.retain(|w| w[0] < w[2] && w[1] < w[3]);
    (ways, places)
}

// The checker, apart from the plan's own tests: the faults of `plan` on `layout`. A prop stands
// at a quarter turn, its front where its slot says; its footprint inside the parcel, off every
// aisle, lane, turning yard, bay, front path and porch and at most 200 mm into a place, at its
// head; on bare ground its box grown by 500 mm off every paved surface and off the building,
// inside the parcel 2 m from its edges, and off every other prop's.
fn faults(layout: LotLayout<'_>, scratch: &YardScratch, registry: &AssetRegistry, plan: &LotPlan) -> Vec<String> {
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
    let (ways, places) = kept_clear(layout);
    let props: Vec<(LotSlot, YardProp)> = plan.props.iter().flatten().copied().collect();
    if props.len() != plan.count {
        out.push("the count is not the props'".into());
    }
    for (i, (slot, prop)) in props.iter().enumerate() {
        let foot = boxed(prop, 0);
        let front = match slot {
            LotSlot::Island => [TO_HIGH_A, TO_LOW_A].contains(&prop.turn),
            LotSlot::CourtSide | LotSlot::DockSide => prop.turn == TO_BUILDING,
            LotSlot::DriveMouth | LotSlot::StreetCorner => prop.turn == TO_STREET,
        };
        if !front {
            out.push(format!("{slot:?} {i} faces {}", prop.turn));
        }
        if ways.iter().any(|&w| overlaps(foot, w)) {
            out.push(format!("{slot:?} {i} on a way {foot:?}"));
        }
        for c in [[foot[0], foot[1]], [foot[2], foot[1]], [foot[2], foot[3]], [foot[0], foot[3]]] {
            if !inside_by(&scratch.polygon, &[c; 4], 0) {
                out.push(format!("{slot:?} {i} outside the parcel {c:?}"));
            }
        }
        for (p, r) in places.iter().enumerate() {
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
        if paved(*slot) {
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
    (plots, world, saved): &(AssetPlots, Vec<Point>, SavedSite),
    form: PlotForm,
    wants: LotWants<'_>,
    ground: impl FnMut([f64; 2]) -> Option<i64>,
    scratch: &mut YardScratch,
) -> LotPlan {
    let mut plan = LotPlan::default();
    let choice = PlotChoice::from_byte(form.byte()).unwrap();
    lot_yard(world, saved, plots, choice, wants, ground, scratch, &mut plan).expect("the form");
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
    let (mut plots_seen, mut by_slot, mut refused) = (0, [0usize; 5], [0usize; 7]);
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
                let layout = LotLayout::Shop(shop_layout(&site.0, form).unwrap());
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
         street corner, dock side) {by_slot:?}, left out (level, share, room, parcel, paving, slope, full) \
         {refused:?}; props a plot {by_shop:?}"
    );
    assert!(all.is_empty(), "{} faults, first {:?}", all.len(), all.first());
    assert!(by_slot[..4].iter().all(|&n| n > 0) && by_slot[4] == 0, "{by_slot:?}");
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
    let layout = LotLayout::Shop(shop_layout(&site.0, form).unwrap());
    let mut scratch = YardScratch::default();
    let plan = plan_on(&site, form, wants(&registry, "grocery", 1), |_| Some(0), &mut scratch);
    assert_eq!(faults(layout, &scratch, &registry, &plan), Vec::<String>::new());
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
        plan_lot_props(&inputs, |slot| layout.rooms(slot), |_| Some(0), &mut plan);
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

/// The yard lamps of factories and row houses as a pack states them (`PARCEL-94`), beside the test
/// pack's lamps of the shops: a single car park lamp and the 12 m mast by its docks in the `industry`
/// set, the low lamp in the `row` set.
pub(crate) fn with_yard_lamps(registry: &mut AssetRegistry) {
    let prop = |name: &str, bounds: [f32; 3], half: f32, lamp: &str, uses: &[(&str, &str, u8, u8)]| {
        let rows: String = (uses.iter())
            .map(|(set, slot, count, rank)| {
                format!("[[prop.yard.use]]\nset = \"{set}\"\nslot = \"{slot}\"\ncount = {count}\nrank = {rank}\n")
            })
            .collect();
        format!(
            "asset_id = \"prop.yard.{name}\"\ndisplay_name = \"{name}\"\ntags = [\"yard\"]\n\
             [[lods]]\nfile = \"{name}_0.glb\"\ndistance_min_m = 0.0\n\
             [[lods]]\nfile = \"{name}_1.glb\"\ndistance_min_m = 30.0\n\
             [[lods]]\nfile = \"{name}_2.glb\"\ndistance_min_m = 100.0\n[prop]\ncategory = \"yard\"\n\
             bounding_size_m = {bounds:?}\nsnap_mode = \"free\"\n\
             terrain_behavior = \"conform_to_surface\"\n[prop.yard]\n\
             footprint = [[-{half}, -{half}], [{half}, -{half}], [{half}, {half}], [-{half}, {half}]]\n\
             front = true\nvariants = [\"grey\"]\nlamp = {lamp}\n{rows}"
        )
    };
    let arm = "{ height_m = 6.0, offset_m = 0.75 }";
    for text in [
        prop("pysakointivalaisin_yksivartinen", [0.35, 6.11, 1.15], 0.175, arm, &[("industry", "island", 1, 0)]),
        prop("pihavalaisin_hattu", [0.58, 3.5, 0.58], 0.054, "{ height_m = 3.3 }", &[("row", "island", 1, 0)]),
        prop("pihavalomasto_kolme_valoa", [2.82, 12.15, 1.04], 0.3, "{ height_m = 12.0 }", &[("industry", "dock_side", 2, 0)]),
    ] {
        registry.register("lamps", text.parse().unwrap(), String::new());
    }
}

// The checker over every shop, factory and row house of `registry` in every form it takes, on its
// smallest parcel for that form, a larger one and one with a cut back corner, with the lot props of
// its own sets: the plots, those with a lamp, the lamps by slot, the faults, by recipe.
type Sweep = std::collections::BTreeMap<&'static str, (usize, usize, [usize; 5], Vec<String>)>;
fn lamp_sweep(registry: &AssetRegistry) -> Sweep {
    let lamps: Vec<bool> = (registry.yard_prop_ids())
        .map(|id| registry.get(id).unwrap().manifest.prop_yard().unwrap().lamp.is_some())
        .collect();
    let (mut out, mut scratch) = (Sweep::new(), YardScratch::default());
    for id in registry.qualified_ids() {
        let entry = registry.get(id).unwrap();
        let Some(plots) = &entry.plots else { continue };
        let plots = plots.as_ref().unwrap_or_else(|why| panic!("{id}: {why:?}"));
        if plots.recipe() == Recipe::House {
            continue;
        }
        let set = plots.recipe().lot_set();
        let building = entry.manifest.building.as_ref().unwrap();
        let own = building.yard_set.as_deref().filter(|name| *name != set);
        let rows = [registry.lot_uses(set), own.map_or(&[], |own| registry.lot_uses(own))];
        let (plots_seen, lit, by_slot, all) = out.entry(set).or_default();
        for form in forms(plots) {
            let choice = PlotChoice::from_byte(form.byte()).unwrap();
            let layout = LotLayout::of(plots, choice).unwrap();
            // the land holds the first rung too, whose rectangle the plot is found by
            let (w, d) = (layout.need().width, layout.need().depth.max(plots.need().depth));
            let cut = vec![[0, 0], [w + 9_000, 0], [w + 9_000, d + 9_000], [6_000, d + 9_000], [0, d]];
            for polygon in [rectangle(w, d), rectangle(w + 16_000, d + 4_000), cut] {
                let front = street_first(polygon.len());
                let plot = super::super::shops::tests::plot(&polygon, &front);
                let on = plots.plot_on(&plot, &Default::default(), 7, 1, &mut Default::default());
                let saved = on.unwrap_or_else(|| panic!("{id} {form:?}")).placed.saved;
                let world: Vec<Point> = polygon.iter().map(|p| [p[0] + 1_000_000, p[1] + 2_000_000]).collect();
                let wants = LotWants { rows, level: building.level };
                let pass = |scratch: &mut YardScratch| {
                    let mut plan = LotPlan::default();
                    lot_yard(&world, &saved, plots, choice, wants, |_| Some(0), scratch, &mut plan)
                        .unwrap_or_else(|| panic!("{id} {form:?}"));
                    plan
                };
                let plan = pass(&mut scratch);
                let marks = scratch.buffer_marks();
                assert_eq!(pass(&mut scratch), plan, "{id} {form:?}");
                assert_eq!(scratch.buffer_marks(), marks, "{id} {form:?}");
                let mut found = faults(layout, &scratch, registry, &plan);
                // the foot ways: the site's concrete, the paths to the other doors with it
                let site = plots.site(choice).unwrap();
                assert_eq!(site.surfaces.len(), scratch.paving.len());
                let mut standing = 0;
                for (slot, prop) in plan.props.iter().flatten().filter(|p| lamps[usize::from(p.1.kind)]) {
                    standing += 1;
                    by_slot[*slot as usize] += 1;
                    let foot = prop.grown;
                    let foot = [
                        foot.iter().map(|c| c[0]).min().unwrap() + GROWN_MM,
                        foot.iter().map(|c| c[1]).min().unwrap() + GROWN_MM,
                        foot.iter().map(|c| c[0]).max().unwrap() - GROWN_MM,
                        foot.iter().map(|c| c[1]).max().unwrap() - GROWN_MM,
                    ];
                    for (surface, r) in site.surfaces.iter().zip(&scratch.paving) {
                        if surface.material == SiteSurfaceMaterial::Concrete && overlaps(foot, *r) {
                            found.push(format!("{slot:?} on a foot way"));
                        }
                    }
                    // off the street's line, where a fence's gate leaves slide
                    if foot[1] < 1_000 {
                        found.push(format!("{slot:?} at the gate line {foot:?}"));
                    }
                }
                *plots_seen += 1;
                *lit += usize::from(standing > 0);
                all.extend(found.into_iter().map(|f| format!("{id} {form:?}: {f}")));
            }
        }
    }
    out
}

// The factory fixture takes the bay's entry, while the room tests specify the door at its far end.
fn factory_at_door((door, forward): ([f32; 2], [f32; 2])) -> crate::assets::AssetEntry {
    let length = BAY_LENGTH_MM as f32 / 1000.0;
    let entry = std::array::from_fn(|i| door[i] - length * forward[i]);
    let factory = super::super::industry::tests::factory_entry(&[(entry, forward)]);
    assert_eq!(factory.manifest.loading_doors(length).next().unwrap().point, door);
    factory
}

/// Every shop, factory and row house of the frozen packs has a yard lamp in every form it takes,
/// each clear by the checker; a factory's docks each a mast. With the test pack's rows alone the
/// shops' stand and no other.
#[test]
fn every_zoned_shop_factory_and_row_house_stands_a_clear_yard_lamp() {
    let mut registry = registry();
    for (pack, manifest, dir) in crate::nodes::sim::core::street_scene::town_entries_with_kiosk().unwrap() {
        registry.register(&pack, manifest, dir);
    }
    for door in [([15.0, 0.0], [-1.0, 0.0]), ([-15.0, 0.0], [1.0, 0.0]), ([-10.0, 10.0], [0.0, -1.0])] {
        let entry = factory_at_door(door);
        registry.register(&format!("dock{}", registry.qualified_ids().count()), entry.manifest, String::new());
    }
    for (set, (plots, lit, ..)) in lamp_sweep(&registry) {
        eprintln!("PARCEL-94 {set}: {plots} plots, {lit} with a lamp before");
        assert_eq!(lit, if set == "shop" { plots } else { 0 }, "{set}");
    }
    with_yard_lamps(&mut registry);
    let sweep = lamp_sweep(&registry);
    for (set, (plots, lit, by_slot, all)) in &sweep {
        eprintln!("PARCEL-94 {set}: {plots} plots, {lit} with a lamp, by slot {by_slot:?}, {} faults", all.len());
        assert!(all.is_empty(), "{set}: {} faults, first {:?}", all.len(), all.first());
        assert_eq!(plots, lit, "{set}");
    }
    assert!(sweep.keys().copied().eq(["industry", "row", "shop"]), "{:?}", sweep.keys());
    assert!(sweep["industry"].2[LotSlot::DockSide as usize] > 0);
}

/// The dock side's room and a row's head lines by coordinates: beside a side dock's lane away from
/// the court, its back on the turning yard's street side; beside a front dock's lane, its back where
/// the bay starts; a row's first line the one by its doors, whichever end its court stands at.
#[test]
fn the_dock_side_and_the_rows_lines_by_coordinates() {
    let room = |door: ([f32; 2], [f32; 2])| {
        let entry = factory_at_door(door);
        let Some(Ok(plots)) = &entry.plots else { panic!("no plot") };
        let layout = LotLayout::of(plots, PlotChoice::NONE).unwrap();
        let LotLayout::Industry(factory) = layout else { panic!("no factory") };
        let rooms: Vec<Room> = layout.rooms(LotSlot::DockSide).iter().copied().collect();
        assert_eq!((rooms.len(), rooms[0].turn), (1, TO_BUILDING));
        assert!([LotSlot::DriveMouth, LotSlot::CourtSide, LotSlot::StreetCorner]
            .iter()
            .all(|&slot| layout.rooms(slot).iter().next().is_none()));
        (rooms[0].rect, factory.docks().next().unwrap())
    };
    let (rect, dock) = room(([15.0, 0.0], [-1.0, 0.0]));
    let yard = dock.yard.unwrap();
    assert_eq!(rect, [dock.lane[2], yard[1] - 1_975, yard[2], yard[1]]);
    let (rect, dock) = room(([-15.0, 0.0], [1.0, 0.0]));
    let yard = dock.yard.unwrap();
    assert_eq!(rect, [yard[0], yard[1] - 1_975, dock.lane[0], yard[1]]);
    let (rect, dock) = room(([-10.0, 10.0], [0.0, -1.0]));
    assert_eq!(rect, [dock.lane[0] - 1_975, dock.bay[1] - 1_975, dock.lane[0], dock.bay[1]]);

    let entries = crate::nodes::sim::core::street_scene::town_entries_with_kiosk().unwrap();
    let mut registry = AssetRegistry::default();
    for (pack, manifest, dir) in entries {
        registry.register(&pack, manifest, dir);
    }
    let entry = registry.get("kuopio-test:building.residential.rowhouse_1").unwrap();
    let Some(Ok(plots)) = &entry.plots else { panic!("no plot") };
    for side in [DriveSide::Right, DriveSide::Left] {
        let layout = LotLayout::of(plots, PlotChoice::side(side)).unwrap();
        let LotLayout::Row(row) = layout else { panic!("no row") };
        let [a0, _, a1, _] = row.court();
        let at: Vec<i64> = (layout.rooms(LotSlot::Island).iter())
            .map(|room| (room.rect[0] + room.rect[2]) / 2)
            .collect();
        assert_eq!(at, if side == DriveSide::Right { [a0, a1] } else { [a1, a0] });
    }
}

/// The table of `PARCEL-94` on the pack at `PLOT_PACK`, its props' own rows.
#[test]
#[ignore = "PARCEL-94 yard lamps of the zoned buildings of the pack at PLOT_PACK"]
fn yard_lamps_of_a_pack() {
    let registry = super::super::shops::price::pack_registry();
    for (set, (plots, lit, by_slot, all)) in lamp_sweep(&registry) {
        eprintln!(
            "PARCEL-94 {set}: {plots} plots, {lit} with a lamp, lamps by slot (island, drive mouth, \
             court side, street corner, dock side) {by_slot:?}, {} faults {:?}",
            all.len(),
            all.first()
        );
        assert!(all.is_empty());
    }
}
