// SPDX-License-Identifier: GPL-3.0-or-later

//! The steel fence on an industrial plot's border in the running game (`PARCEL-13` round P13v,
//! `docs/parcels.md` section 21.3, step 8), by coordinates: both factories of the frozen pack
//! with the fence test pack registered (`godot/tests/mods/verkkoaita-fence`), on a street zoned
//! for industry (each on the joined plot the book gives it) and beside a house across the land
//! uses' seam, built and removed in both orders: the chain closed but for the openings, every
//! scale within the family's range, one post at every joint, no bay on paving, on a road or off
//! its plot, one border on every shared line; the plans the same after a save and a load and
//! after an asset reload; planned only at the border's events. Without the fence pack every
//! hedge stands as before (bar P13v-3: the suites of rounds P13d to P13u, unchanged).

use super::border_fixtures::{check_borders, hedges, reload};
use super::generated_industry_fixtures::{
    FACTORIES, at_the_seam, build, picked, shares, street_zoned,
};
use super::save_fixtures::save_and_load;
use super::*;
use crate::nodes::sim::core::lot_fences::FENCE_STRIDE;
use crate::simulation::parcels::land_use::LandUse;
use super::fence_fixtures::{
    FENCE_PACK, FenceCounts, check_fences, fenced, m, to_segment, with_fence,
};

// Builds every one of `slots` in order, checking borders and fences; their handles.
fn build_all(
    core: &mut SimCore,
    slots: Vec<crate::simulation::buildings::allocator::ParcelSlot>,
    name: &str,
) -> Vec<u64> {
    (slots.into_iter().enumerate())
        .map(|(k, slot)| {
            let (handle, _) = build(core, slot, &format!("{name} built {k}"));
            let counts = check_fences(core, &format!("{name} built {k}"));
            eprintln!("P13V fence {name} built {k}: {counts:?}");
            handle
        })
        .collect()
}

fn remove(core: &mut SimCore, handle: u64, name: &str) {
    let index = (0..core.allocator.buildings.len())
        .find(|&i| core.allocator.building_handles.handle(i).to_bits() == handle)
        .expect("standing");
    assert!(core.bulldoze_building(index));
    core.adopt_book_and_seal_take();
    core.publish_pending_building_site_changes();
    check_borders(core, name);
    check_fences(core, name);
}

// Every plan of the core, by parcel: comparable across a save and a load or a reload.
fn plans(core: &SimCore) -> Vec<(u64, crate::simulation::parcels::plot::fence::FencePlan)> {
    let mut out: Vec<_> = (core.lot_fences.plans.iter())
        .map(|(&k, p)| (k, p.plan.clone()))
        .collect();
    out.sort_by_key(|p| p.0);
    out
}

/// Bars P13v-1, P13v-2 and P13v-4: both factories side by side on a street zoned for industry,
/// in both orders, each on the joined plot the book gives it: each fenced all round but for its
/// openings, the line they share fenced once (by the lower id), whoever stood first; the
/// plans the same after a save and a load, after an asset reload, and an idle publication plans
/// nothing; removed in both orders the other's fence takes the line back.
#[test]
fn two_factories_share_one_fence_in_every_order() {
    let [machinery, food] = FACTORIES;
    let at = [0.0, 30.0];
    for (first, second) in [(machinery, food), (food, machinery)] {
        let name = format!(
            "{} then {}",
            first.rsplit('.').next().unwrap(),
            second.rsplit('.').next().unwrap()
        );
        let mut core = street_zoned(&[(LandUse::IndustrialLow, -75.0, 75.0)]);
        with_fence(&mut core);
        let (slot, a) = picked(&core, first, LandUse::IndustrialLow, at).expect("the first");
        let handles_a = build_all(&mut core, vec![slot], &format!("{name} a"));
        let (slot, b) = picked(&core, second, LandUse::IndustrialLow, at).expect("the second");
        assert!(shares(&a, &b), "{name}: the plots share a line");
        let handles_b = build_all(&mut core, vec![slot], &format!("{name} b"));
        assert_eq!(
            hedges(&core).1.len(),
            0,
            "{name}: no hedge on a fenced street"
        );
        let counts = check_fences(&core, &name);
        eprintln!("P13V fence {name} both: {counts:?}");
        // the shared line once: no two bays of different plots overlap along one line
        let all = fenced(&core);
        assert_eq!(all.len(), 2);
        let instances: usize = all
            .iter()
            .map(|f| f.2.plan.posts.len() + f.2.plan.bays.len())
            .sum();
        for bay in &all[1].2.plan.bays {
            let mid = m([(bay.from[0] + bay.to[0]) / 2, (bay.from[1] + bay.to[1]) / 2]);
            assert!(
                !all[0]
                    .2
                    .plan
                    .bays
                    .iter()
                    .any(|o| to_segment(mid, m(o.from), m(o.to)) < 0.05),
                "{name}: two fences at {mid:?}"
            );
        }
        // idle: nothing planned, nothing marked, nothing republished (the store's revision; the
        // work counters are the process's, shared with the tests running beside this one)
        core.build_lot_fences();
        let (kept, revision) = (plans(&core), core.lot_fences.publication().revision);
        core.publish_pending_building_site_changes();
        assert!(
            core.allocator.pending_yards.is_empty() && !core.lot_fences.has_dirty(),
            "{name}: idle"
        );
        core.build_lot_fences();
        assert_eq!(
            (plans(&core), core.lot_fences.publication().revision),
            (kept, revision),
            "{name}: idle"
        );
        // the rows published: every plot's in its chunk
        core.build_lot_fences();
        let publication = core.lot_fences.publication();
        let floats: usize = publication.chunks.values().map(|c| c.len()).sum();
        assert_eq!(floats % FENCE_STRIDE, 0);
        assert!(
            floats / FENCE_STRIDE >= instances,
            "{name}: {floats} floats for {instances}"
        );
        // a save and a load: the same plans
        let path = std::env::temp_dir().join(format!(
            "metrum-p13v-{}-{}.sqlite",
            name.replace(' ', "-"),
            std::process::id()
        ));
        let mut loaded = save_and_load(&mut core, &path);
        std::fs::remove_file(path).unwrap();
        loaded.publish_pending_building_site_changes();
        assert_eq!(
            plans(&loaded),
            plans(&core),
            "{name}: the plans after a load"
        );
        // an asset reload: the same plans
        let kept = plans(&core);
        reload(&mut core);
        assert_eq!(plans(&core), kept, "{name}: the plans after a reload");
        check_fences(&core, &format!("{name} reloaded"));
        // removed in both orders: the one left lays the whole line again
        let (one, two) = if first == machinery {
            (handles_a[0], handles_b[0])
        } else {
            (handles_b[0], handles_a[0])
        };
        let mut again = core;
        remove(&mut again, one, &format!("{name} removed one"));
        assert_eq!(fenced(&again).len(), 1);
        let left = check_fences(&again, &format!("{name} one left"));
        eprintln!("P13V fence {name} one left: {left:?}");
        remove(&mut again, two, &format!("{name} removed two"));
        assert!(again.lot_fences.plans.is_empty(), "{name}: no fence left");
    }
}

/// Bar P13v-2: a factory beside a house across the land uses' seam, built in both orders: the
/// fence holds the line they share, the house lays no hedge on it; the factory removed, the
/// house's hedge takes the line back; the house removed and rebuilt beside the fence, it lays
/// none there again.
#[test]
fn a_factory_beside_a_house_holds_the_line_in_both_orders() {
    use crate::simulation::buildings::allocator::placement::parcel_slot::fixtures::HOUSE;
    let machinery = FACTORIES[0];
    let zoned = || {
        let mut core = street_zoned(&[
            (LandUse::IndustrialLow, -60.0, 0.0),
            (LandUse::ResidentialLow, 0.0, 75.0),
        ]);
        with_fence(&mut core);
        core
    };
    let industry = [-30.0, 30.0];
    for factory_first in [true, false] {
        let name = format!("house seam, the factory first {factory_first}");
        let mut core = zoned();
        let (factory, plot) =
            picked(&core, machinery, LandUse::IndustrialLow, industry).expect("the factory's plot");
        let (house, at_seam) =
            at_the_seam(&core, HOUSE, LandUse::ResidentialLow).expect("a house beside it");
        let _ = (plot, at_seam);
        let handles = if factory_first {
            let f = build_all(&mut core, vec![factory], &name)[0];
            let (house, _) =
                at_the_seam(&core, HOUSE, LandUse::ResidentialLow).expect("the house again");
            let h = build_all(&mut core, vec![house], &name)[0];
            [f, h]
        } else {
            let h = build_all(&mut core, vec![house], &name)[0];
            let (factory, _) = picked(&core, machinery, LandUse::IndustrialLow, industry)
                .expect("the factory again");
            let f = build_all(&mut core, vec![factory], &name)[0];
            [f, h]
        };
        let hedge_with = hedges(&core).1.len();
        // the house removed and built again beside the fence
        remove(&mut core, handles[1], &format!("{name}: the house removed"));
        let (house, _) =
            at_the_seam(&core, HOUSE, LandUse::ResidentialLow).expect("the house again");
        let h = build_all(&mut core, vec![house], &format!("{name}: the house again"))[0];
        // its own border again (its form may differ: a module more or less), none on the seam
        eprintln!(
            "P13V fence {name}: house hedge {hedge_with}, again {}",
            hedges(&core).1.len()
        );
        // the factory removed: the house's border is laid again, the seam's line closed
        remove(
            &mut core,
            handles[0],
            &format!("{name}: the factory removed"),
        );
        assert!(core.lot_fences.plans.is_empty());
        remove(&mut core, h, &format!("{name}: the house removed"));
        assert_eq!(hedges(&core).1.len(), 0, "{name}: nothing left");
    }
}

/// Round P13w's precedence (the fence over the hedge over none): a factory beside a row house,
/// built in both orders and removed in both: the factory's fence closes every line, the one it
/// shares with the row included, and no hedge stands anywhere (the row lays none).
#[test]
fn a_factory_beside_a_row_house_fences_the_line_in_every_order() {
    use crate::simulation::buildings::allocator::placement::parcel_slot::fixtures::ROW;
    let machinery = FACTORIES[0];
    for factory_first in [true, false] {
        for factory_removed_first in [true, false] {
            let name = format!(
                "row seam, the factory first {factory_first}, removed first {factory_removed_first}"
            );
            let mut core = street_zoned(&[
                (LandUse::IndustrialLow, -60.0, 0.0),
                (LandUse::ResidentialMedium, 0.0, 75.0),
            ]);
            core.replace_asset_registry(crate::simulation::buildings::allocator::placement::parcel_slot::row_fixtures::row_entries());
            with_fence(&mut core);
            let factory = |core: &SimCore| {
                picked(core, machinery, LandUse::IndustrialLow, [-30.0, 30.0]).expect("a factory")
            };
            let row = |core: &SimCore| {
                picked(core, ROW, LandUse::ResidentialMedium, [30.0, 30.0]).expect("a row")
            };
            let (f, r) = if factory_first {
                let slot = factory(&core).0;
                let f = build_all(&mut core, vec![slot], &name)[0];
                let slot = row(&core).0;
                (f, build_all(&mut core, vec![slot], &name)[0])
            } else {
                let slot = row(&core).0;
                let r = build_all(&mut core, vec![slot], &name)[0];
                let slot = factory(&core).0;
                (build_all(&mut core, vec![slot], &name)[0], r)
            };
            assert_eq!(fenced(&core).len(), 1, "{name}: one fence");
            assert!(hedges(&core).1.is_empty(), "{name}: no hedge");
            let order = if factory_removed_first { [f, r] } else { [r, f] };
            for (k, handle) in order.into_iter().enumerate() {
                remove(&mut core, handle, &format!("{name}: removed {k}"));
                assert!(hedges(&core).1.is_empty(), "{name}: no hedge after removal {k}");
            }
            assert!(core.lot_fences.plans.is_empty(), "{name}: no fence left");
        }
    }
}

/// Round BG2 (the user, 2026-12-12: commercial plots have no hedge or fence): a factory beside a
/// shop across the land uses' 5 mm seam, built in both orders and removed in both: the factory's
/// fence closes every line, the one it shares with the shop included, once; no hedge stands
/// anywhere (the shop lays none).
#[test]
fn a_factory_beside_a_shop_fences_the_line_in_every_order() {
    use crate::simulation::buildings::allocator::placement::parcel_slot::fixtures::KIOSK;
    let machinery = FACTORIES[0];
    for factory_first in [true, false] {
        for factory_removed_first in [true, false] {
            let name = format!(
                "shop seam, the factory first {factory_first}, removed first {factory_removed_first}"
            );
            let mut core = street_zoned(&[
                (LandUse::IndustrialLow, -60.0, 0.0),
                (LandUse::CommercialLow, 0.0, 75.0),
            ]);
            with_fence(&mut core);
            let factory = |core: &SimCore| {
                picked(core, machinery, LandUse::IndustrialLow, [-30.0, 30.0]).expect("a factory")
            };
            let shop = |core: &SimCore| {
                at_the_seam(core, KIOSK, LandUse::CommercialLow).expect("a shop at the seam")
            };
            let (f, s) = if factory_first {
                let slot = factory(&core).0;
                let f = build_all(&mut core, vec![slot], &name)[0];
                let slot = shop(&core).0;
                (f, build_all(&mut core, vec![slot], &name)[0])
            } else {
                let slot = shop(&core).0;
                let s = build_all(&mut core, vec![slot], &name)[0];
                let slot = factory(&core).0;
                (build_all(&mut core, vec![slot], &name)[0], s)
            };
            assert_eq!(fenced(&core).len(), 1, "{name}: one fence");
            assert!(hedges(&core).1.is_empty(), "{name}: no hedge");
            let order = if factory_removed_first { [f, s] } else { [s, f] };
            for (k, handle) in order.into_iter().enumerate() {
                remove(&mut core, handle, &format!("{name}: removed {k}"));
                assert!(hedges(&core).1.is_empty(), "{name}: no hedge after removal {k}");
            }
            assert!(core.lot_fences.plans.is_empty(), "{name}: no fence left");
        }
    }
}

/// Bar P13w-6 on the user's pack copy (round P13w): the Kuopio pack copy with the seven fence
/// pieces drafted by `metrum-asset line-draft` (version 0.3.3) registered alone, each on a street
/// zoned for its land use: its machinery factory fenced (the family found, every check of the
/// fence), its house hedged, its row house bare. Reads the copy's folder from `P13W_PACK`;
/// writes nothing.
#[test]
#[ignore = "PARCEL-13 P13w: reads the pack copy"]
fn the_pack_copy_fences_a_factory_hedges_a_house_and_leaves_a_row_house_bare() {
    // the buildings as the editor's export writes them (each part's bounds from its model), the
    // fence pieces as the game's scanner reads them
    let copy = std::path::PathBuf::from(std::env::var("P13W_PACK").expect("P13W_PACK"));
    let mut warnings = Vec::new();
    let scanned = crate::assets::scanner::scan_pack(&copy, &mut warnings).expect("the copy scans");
    assert!(warnings.is_empty(), "{warnings:?}");
    let buildings = crate::assets::cli::plot::pack_entries_of(&copy, |id| id.starts_with("building.")).unwrap();
    let mut entries = buildings.clone();
    for (manifest, dir) in scanned.assets {
        if manifest.prop_line().is_some() {
            entries.push(("kuopio".to_owned(), manifest, dir));
        }
    }
    assert_eq!(entries.len() - buildings.len(), 7, "the seven fence pieces");
    let with = |land: LandUse| {
        let mut core = street_zoned(&[(land, -75.0, 75.0)]);
        core.replace_asset_registry(entries.clone());
        assert!(core.allocator.registry.fence_family().is_some(), "the copy's fence family");
        core
    };
    let mut factory = with(LandUse::IndustrialLow);
    let (slot, _) = picked(
        &factory,
        "kuopio:building.industrial.machinery_factory_1",
        LandUse::IndustrialLow,
        [0.0, 30.0],
    )
    .expect("a factory");
    build_all(&mut factory, vec![slot], "copy: the factory");
    assert_eq!(fenced(&factory).len(), 1, "the factory fenced");
    assert!(hedges(&factory).1.is_empty(), "no hedge by the factory");
    for (land, asset, hedged) in [
        (LandUse::ResidentialLow, "kuopio:building.residential.house_1", true),
        (LandUse::ResidentialMedium, "kuopio:building.residential.rowhouse_1", false),
    ] {
        let mut core = with(land);
        let (slot, _) = picked(&core, asset, land, [0.0, 30.0]).expect(asset);
        build_all(&mut core, vec![slot], asset);
        assert!(fenced(&core).is_empty(), "{asset}: no fence");
        assert_eq!(!hedges(&core).1.is_empty(), hedged, "{asset}: hedged {hedged}");
    }
}

/// Bar P13v-3: without a fence family registered, a factory keeps its hedge: no plan is made,
/// nothing is published, and the hedge stands as round P13d lays it.
#[test]
fn without_a_fence_family_a_factory_keeps_its_hedge() {
    let mut core = street_zoned(&[(LandUse::IndustrialLow, -75.0, 75.0)]);
    let (slot, _) =
        picked(&core, FACTORIES[0], LandUse::IndustrialLow, [0.0, 30.0]).expect("a plot");
    build_all(&mut core, vec![slot], "no fence");
    assert!(core.lot_fences.plans.is_empty() && !core.lot_fences.has_dirty());
    assert!(!hedges(&core).1.is_empty(), "the hedge stands");
    core.build_lot_fences();
    assert!(core.lot_fences.publication().chunks.is_empty());
}

// A blank world sloping `slope`, a loop of streets through `corners` (each side one stroke),
// the block inside painted for low industry, the stock and the fence pack registered.
fn block_world(slope: Vector2, corners: &[(f32, f32)], inside: (f32, f32)) -> SimCore {
    use crate::nodes::sim::core::street_scene::{add_street, blank_world, plane};
    use crate::simulation::parcels::frontage::LineValue;
    let mut core = blank_world(|c| plane(c, slope));
    crate::simulation::buildings::allocator::placement::parcel_slot::fixtures::install_stock(&mut core);
    for k in 0..corners.len() {
        let (a, b) = (corners[k], corners[(k + 1) % corners.len()]);
        add_street(&mut core, &[Vector2::new(a.0, a.1), Vector2::new(b.0, b.1)]).expect("a street");
    }
    core.adopt_book_and_seal_take();
    crate::simulation::parcels::book::fixtures::fill(
        &mut core,
        LineValue::Land(LandUse::IndustrialLow),
        inside.0,
        inside.1,
    );
    core.adopt_book_and_seal_take();
    with_fence(&mut core);
    core
}

// Fills the block holding `at` with factories, the two of the pack in turn (the other when one
// no longer fits), each on the plot the book gives it, checking the borders and the fences after
// each; the handles and the counts at the end.
fn fill_with_factories(core: &mut SimCore, at: [f32; 2], name: &str) -> (Vec<u64>, FenceCounts) {
    let mut handles = Vec::new();
    for k in 0..8 {
        let slot = (0..2).find_map(|j| {
            picked(core, FACTORIES[(k + j) % 2], LandUse::IndustrialLow, at).map(|(s, _)| s)
        });
        let Some(slot) = slot else {
            break;
        };
        handles.extend(build_all(core, vec![slot], &format!("{name} {k}")));
    }
    let counts = check_fences(core, name);
    (handles, counts)
}

// The fenced plots' street corners: (convex, concave) vertices between two frontage edges of a
// metre or more turning more than 30 degrees, counted over the polygons.
fn street_corners(core: &SimCore) -> (usize, usize) {
    let (mut convex, mut concave) = (0, 0);
    for (id, _, plot) in fenced(core) {
        let polygon = &core.parcels.built().get(id).unwrap().polygon;
        let n = polygon.len();
        // the long frontage edges' directions, in polygon order
        let dirs: Vec<[f64; 2]> = (0..n)
            .filter(|&i| plot.front[i])
            .map(|i| {
                let (a, b) = (polygon[i], polygon[(i + 1) % n]);
                [(b[0] - a[0]) as f64, (b[1] - a[1]) as f64]
            })
            .filter(|d| d[0].hypot(d[1]) >= 1_000.0)
            .collect();
        for w in dirs.windows(2) {
            let (a, b) = (w[0], w[1]);
            let cos = (a[0] * b[0] + a[1] * b[1]) / (a[0].hypot(a[1]) * b[0].hypot(b[1]));
            if cos < 30f64.to_radians().cos() {
                if a[0] * b[1] - a[1] * b[0] > 0.0 {
                    convex += 1;
                } else {
                    concave += 1;
                }
            }
        }
    }
    (convex, concave)
}

// Every fenced plot's rows as published: (bays, steepest shear, sheared to the greatest, leaves
// laid, leaves planned) over the city.
fn row_numbers(core: &mut SimCore) -> (usize, f32, usize, usize, usize) {
    use crate::nodes::sim::core::lot_fences::{PIECE_BAY, PIECE_GATE, PIECE_HALF};
    while core.lot_fences.has_dirty() {
        core.build_lot_fences();
    }
    let (mut bays, mut steepest, mut stepped, mut leaves) = (0, 0f32, 0, 0);
    for chunk in core.lot_fences.publication().chunks.values() {
        for row in chunk.rows().chunks(FENCE_STRIDE) {
            let piece = row[12];
            if piece == PIECE_BAY || piece == PIECE_HALF {
                bays += 1;
                let shear = (row[4] / row[0].hypot(row[8])).abs();
                steepest = steepest.max(shear);
                stepped += usize::from(shear >= 0.15 - 1e-4);
            } else if piece >= PIECE_GATE {
                leaves += 1;
            }
        }
    }
    let planned = fenced(core).iter().map(|f| f.2.plan.gates.len()).sum();
    (bays, steepest, stepped, leaves, planned)
}

// The block of the corner fixture: a 220 by 140 m loop of streets.
const CORNER_LOOP: [(f32, f32); 4] = [
    (-110.0, -70.0),
    (110.0, -70.0),
    (110.0, 70.0),
    (-110.0, 70.0),
];
// The bend fixture: an L-shaped loop whose inner corner at (0, 0) is the outside of the road's
// bend for the land beside it (the return bulging into the block).
const BEND_LOOP: [(f32, f32); 6] = [
    (-110.0, -80.0),
    (110.0, -80.0),
    (110.0, 80.0),
    (0.0, 80.0),
    (0.0, 0.0),
    (-110.0, 0.0),
];

/// Bar P13v-1 on a corner block, the outside of a bend and a hillside, both factories filling
/// each block on the plots the book gives them: every fence closed but for its openings and its
/// short pieces, every scale in range, every post once, no bay on paving, a road or off its plot
/// (`check_fences` after every build); the corners and the concave meetings counted; on the
/// hillside the rows' shear and the leaves the level test lays. The hillside is the bend's
/// block since round S1 (`docs/parcels.md` 20.24, fixes D and E): the corner block's industry
/// cut changed, and the first plot the book gives on it is a corner plot whose setback ramp is
/// too steep on the slope, so no factory stood there.
#[test]
fn factories_fence_a_corner_a_bend_and_a_hillside() {
    for (name, slope, corners, inside) in [
        ("corner", Vector2::ZERO, &CORNER_LOOP[..], (0.0, 0.0)),
        ("bend", Vector2::ZERO, &BEND_LOOP[..], (60.0, -40.0)),
        (
            "hillside",
            Vector2::new(0.05, 0.03),
            &BEND_LOOP[..],
            (60.0, -40.0),
        ),
    ] {
        let mut core = block_world(slope, corners, inside);
        let (handles, counts) = fill_with_factories(&mut core, [inside.0, inside.1], name);
        let (convex, concave) = street_corners(&core);
        let (bays, steepest, stepped, leaves, planned) = row_numbers(&mut core);
        eprintln!(
            "P13V fixture {name}: {} factories, {counts:?}; street corners convex {convex}, \
             concave {concave}; rows: {bays} bays, steepest shear {steepest:.3}, {stepped} at the \
             greatest, leaves {leaves} of {planned}",
            handles.len()
        );
        assert!(handles.len() >= 2, "{name}: factories on the block");
        assert_eq!(bays, counts.bays + counts.halves, "{name}: a row a bay");
        assert!(steepest <= 0.15 + 1e-4, "{name}: shear {steepest}");
        match name {
            "corner" => assert!(convex >= 1, "{name}: a fenced corner"),
            "bend" => assert!(
                concave >= 1,
                "{name}: a fenced plot round the bend's outside"
            ),
            _ => assert!(
                leaves < planned,
                "{name}: the level test refuses a leaf on the slope"
            ),
        }
        if name != "hillside" {
            assert_eq!(
                leaves, planned,
                "{name}: every planned leaf stands on the flat"
            );
        }
    }
}

// The rows of every chunk, as bits, and the store's revision.
// Each chunk's rows as bits.
type ChunkBits = Vec<((i32, i32), Vec<u32>)>;

fn published(core: &SimCore) -> (u64, ChunkBits) {
    let publication = core.lot_fences.publication();
    let rows = (publication.chunks.iter())
        .map(|(&k, c)| (k, c.rows().iter().map(|v| v.to_bits()).collect()))
        .collect();
    (publication.revision, rows)
}

/// The fences' plans, rows and revision alike on one worker and on eight: the bend's block on
/// the hillside filled with factories, the rows built (the corner block's since round S1 holds no
/// factory on the slope, `factories_fence_a_corner_a_bend_and_a_hillside`).
#[test]
fn the_fences_are_alike_on_one_worker_and_on_eight() {
    let run = || {
        let mut core = block_world(Vector2::new(0.05, 0.03), &BEND_LOOP, (60.0, -40.0));
        fill_with_factories(&mut core, [60.0, -40.0], "workers");
        while core.lot_fences.has_dirty() {
            core.build_lot_fences();
        }
        (plans(&core), published(&core))
    };
    let one = crate::nodes::sim::core::scenario::generated_plot_fixtures::in_pool(1, run);
    let eight = crate::nodes::sim::core::scenario::generated_plot_fixtures::in_pool(8, run);
    assert!(!one.0.is_empty());
    assert_eq!(one, eight, "1 and 8 workers");
}

/// A parcel save made without the fence family (as before round P13v), loaded with it: its
/// factories fenced after the load (their hedges gone, the borders beside them laid again), the
/// plans equal to those of the same factories built with the fence family from the start; and
/// with no fence family the load plans nothing.
#[test]
fn a_save_made_without_the_fence_loads_fenced() {
    let at = [0.0, 0.0];
    let world = |fence: bool| {
        let mut core = block_world(Vector2::ZERO, &CORNER_LOOP, (0.0, 0.0));
        if !fence {
            // the stock alone: unregister the fence by registering the stock again from nothing
            let registry = &core.allocator.registry;
            let entries: Vec<_> = (registry.qualified_ids())
                .filter(|id| !id.starts_with("verkkoaita-fence:"))
                .map(|id| {
                    let e = registry.get(id).unwrap();
                    (e.pack_id.clone(), e.manifest.clone(), e.asset_dir.clone())
                })
                .collect();
            core.replace_asset_registry(entries);
        }
        core
    };
    let mut old = world(false);
    assert!(old.allocator.registry.fence_family().is_none());
    for k in 0..3 {
        let Some((slot, _)) = picked(&old, FACTORIES[k % 2], LandUse::IndustrialLow, at) else {
            break;
        };
        build(&mut old, slot, &format!("old {k}"));
    }
    assert!(old.lot_fences.plans.is_empty() && !hedges(&old).1.is_empty());
    let path = std::env::temp_dir().join(format!("metrum-p13v-old-{}.sqlite", std::process::id()));
    crate::nodes::sim::core::scenario::save_fixtures::save(&mut old, &path);
    // loaded with the stock and the fence pack
    let mut loaded = super::GrowthScenario::starter_town();
    let mut entries: Vec<_> = {
        let registry = &old.allocator.registry;
        (registry.qualified_ids())
            .map(|id| {
                let e = registry.get(id).unwrap();
                (e.pack_id.clone(), e.manifest.clone(), e.asset_dir.clone())
            })
            .collect()
    };
    for (_, text) in FENCE_PACK {
        entries.push((
            "verkkoaita-fence".into(),
            text.parse().unwrap(),
            String::new(),
        ));
    }
    loaded.core.replace_asset_registry(entries);
    loaded
        .core
        .load_game_internal(path.to_str().unwrap())
        .unwrap();
    // and without the fence pack: nothing queued, nothing planned
    let mut plain = super::GrowthScenario::starter_town();
    plain.core.replace_asset_registry({
        let registry = &old.allocator.registry;
        (registry.qualified_ids())
            .map(|id| {
                let e = registry.get(id).unwrap();
                (e.pack_id.clone(), e.manifest.clone(), e.asset_dir.clone())
            })
            .collect::<Vec<_>>()
    });
    plain
        .core
        .load_game_internal(path.to_str().unwrap())
        .unwrap();
    std::fs::remove_file(&path).unwrap();
    assert!(
        plain.core.allocator.pending_yards.is_empty(),
        "no fence family: nothing queued"
    );
    let mut loaded = loaded.core;
    loaded.publish_pending_building_site_changes();
    check_borders(&loaded, "loaded fenced");
    let counts = check_fences(&loaded, "loaded fenced");
    // fresh: the same factories built with the fence family from the start
    let mut fresh = world(true);
    for k in 0..3 {
        let Some((slot, _)) = picked(&fresh, FACTORIES[k % 2], LandUse::IndustrialLow, at) else {
            break;
        };
        build(&mut fresh, slot, &format!("fresh {k}"));
    }
    eprintln!(
        "P13V old save loaded fenced: {counts:?}; hedge modules {} (fresh {})",
        hedges(&loaded).1.len(),
        hedges(&fresh).1.len()
    );
    assert!(!loaded.lot_fences.plans.is_empty());
    assert_eq!(
        plans(&loaded),
        plans(&fresh),
        "loaded fenced = built fenced"
    );
    assert_eq!(
        hedges(&loaded).1.len(),
        hedges(&fresh).1.len(),
        "the same hedge left"
    );
}
