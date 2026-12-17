// SPDX-License-Identifier: GPL-3.0-or-later

//! Round P77-D's prototype (`PARCEL-77`; test builds only): what a landing on a joined plot
//! reads when it takes a lot of it, per plot of a block's order; the free parcels of a block as
//! rows; and the sweep of every free parcel's pose with the fit's leg switch
//! (`parcels::rect::P77_LEG`) off and on. Nothing in the game or the tools calls it.

use super::growth::{joined_request, landing_pose};
use super::{ParcelNeed, ParcelPose, ParcelSlotRejection, parcel_need, parcel_pose, plot_of};
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::economy::definitions::RuntimeEconomyCatalog;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::parcels::blocks::RoadBlock;
use crate::simulation::parcels::book::{ParcelBook, PlotToBuild};
use crate::simulation::parcels::check::{frontage_flags, frontage_length};
use crate::simulation::parcels::frontage::Cut;
use crate::simulation::parcels::geom::{dot, len2, twice_area};
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::lot::{LotScratch, P77_NEXT, P77_TIGHT, landing_lot};
use crate::simulation::parcels::rect::{P77_LEG, RectScratch};
use crate::simulation::parcels::types::{Block, Point};
use crate::simulation::zoning::ZoningProfileRegistry;
use std::collections::BTreeMap;

/// Sets the prototype's switches from the bits of `variant`: 1 the fit's leg, 2 the lot's tight
/// test, 4 the pose's next place. 0 is the game as it stands.
pub(crate) fn p77_set(variant: u8) {
    P77_LEG.with(|c| c.set(variant & 1 != 0));
    P77_TIGHT.with(|c| c.set(variant & 2 != 0));
    P77_NEXT.with(|c| c.set(variant & 4 != 0));
}

// The variants the sweep compares with the game as it stands.
const VARIANTS: [u8; 4] = [1, 2, 4, 3];

fn m2(polygon: &[Point]) -> f64 {
    twice_area(polygon) as f64 / 2.0e6
}

// What two reads of a pose are compared by.
type Read = (bool, Result<(u32, u32, u32, u32, usize, i8), String>);

fn read_of(on_lot: bool, pose: Result<ParcelPose, ParcelSlotRejection>) -> Read {
    let pose = pose
        .map(|p| {
            let bits = [p.center.x, p.center.y, p.facing.x, p.facing.y].map(f32::to_bits);
            (bits[0], bits[1], bits[2], bits[3], p.edge_idx, p.side)
        })
        .map_err(|e| format!("{e:?}"));
    (on_lot, pose)
}

// The landing's pose of `need` on the single free parcel `plot`, with the leg switch `leg`.
#[allow(clippy::too_many_arguments)]
fn single_read(
    leg: u8,
    need: &ParcelNeed<'_>,
    plot: &PlotToBuild,
    block: &RoadBlock,
    given: &Block,
    graph: &RegionGraph,
    lot: &mut LotScratch,
    scratch: &mut RectScratch,
) -> Read {
    p77_set(leg);
    let land = (plot.key, plot.generation);
    let (on_lot, pose) =
        landing_pose(need, &plot_of(plot), land, block, given, plot.land_use, graph, lot, scratch);
    p77_set(0);
    read_of(on_lot, pose)
}

// The first plot of the block's order for `need` whose pose stands, with the leg switch `leg`:
// its parcels' places, its area and the pose.
fn walk_read(
    leg: u8,
    book: &ParcelBook,
    (key, land_use, block): (u64, LandUse, &RoadBlock),
    need: &ParcelNeed<'_>,
    graph: &RegionGraph,
    scratch: &mut RectScratch,
) -> Option<(Vec<u32>, i128, Read)> {
    p77_set(leg);
    let request = joined_request(need, key);
    let found = book.plot_order(key, &request, land_use).and_then(|order| {
        order.filter(|o| o.name.is_some()).find_map(|o| {
            let plot = book.plot_to_build(key, &o.plot, land_use)?;
            let land = (plot.key, plot.generation);
            let pose = parcel_pose(need, &plot_of(&plot), land, block, graph, scratch).ok()?;
            Some((plot.parcels.clone(), twice_area(&plot.polygon), read_of(false, Ok(pose))))
        })
    });
    p77_set(0);
    found
}

#[derive(Default)]
struct Counts {
    pairs: u64,
    stands: u64,
    on_lot: u64,
    driveway: u64,
    no_fit: u64,
    other: u64,
    // per variant: same, moved, new, lost, refusal
    single: [[u64; 5]; 4],
    walks: u64,
    walk_today: u64,
    twice_today: i128,
    // per variant: found, moved, and the land found
    walk: [[u64; 2]; 4],
    twice: [i128; 4],
}

impl BuildingAllocator {
    /// [`p77_set`] for a caller outside the placement.
    pub(crate) fn p77_switches(variant: u8) {
        p77_set(variant);
    }

    /// The free parcels of the painted block `block_key` as rows (key, land use, area,
    /// vertices, street frontage) with their sum, and the cut itself (keys and polygons).
    pub(crate) fn p77_free_rows(
        book: &ParcelBook,
        block_key: u64,
    ) -> (Vec<String>, Vec<(u64, Vec<Point>)>) {
        let (mut rows, mut cut) = (Vec::new(), Vec::new());
        let (Some(entry), Some(block)) = (book.free_block(block_key), book.block(block_key))
        else {
            return (rows, cut);
        };
        let Ok(whole) = Block::new(&block.input) else {
            return (rows, cut);
        };
        let mut front = Vec::new();
        let mut sum = 0i128;
        for (i, (parcel, &key)) in entry.free_parcels().iter().zip(&entry.keys).enumerate() {
            let given = entry.cut.given_block(i).unwrap_or(&whole);
            frontage_flags(given, &parcel.polygon, &mut front);
            sum += twice_area(&parcel.polygon);
            rows.push(format!(
                "free place={i} key={key} use={:?} area_m2={:.1} vertices={} front_mm={}",
                entry.cut.land_use[i],
                m2(&parcel.polygon),
                parcel.polygon.len(),
                frontage_length(&parcel.polygon, &front),
            ));
            cut.push((key, parcel.polygon.clone()));
        }
        rows.push(format!("free parcels={} area_m2={:.1}", cut.len(), sum as f64 / 2.0e6));
        (rows, cut)
    }

    /// Per plot of the block's order for `asset` (`ParcelBook::plot_order`, under the switches
    /// as they stand): the lot function's answer on the plot's polygon, the pose on the whole
    /// plot, and the landing's pose on the lot with how far the lot runs beyond the building's
    /// rectangle along its frame. Then the pick of the walk the round proposes: the name of the
    /// first plot whose lot stands (`true`), else of the first whose whole pose stands.
    pub(crate) fn p77_lot_rows(
        &self,
        book: &ParcelBook,
        graph: &RegionGraph,
        (block_key, land_use, asset): (u64, LandUse, &str),
    ) -> (Vec<String>, Option<(u64, bool)>) {
        let mut out = Vec::new();
        let need = (self.registry.get(asset)).and_then(|e| parcel_need(e, land_use));
        let (Some(need), Some(entry), Some(block)) =
            (need, book.free_block(block_key), book.block(block_key))
        else {
            return (out, None);
        };
        let Ok(whole) = Block::new(&block.input) else {
            return (out, None);
        };
        let request = joined_request(&need, block_key);
        let Some(order) = book.plot_order(block_key, &request, land_use) else {
            return (out, None);
        };
        let profile = Cut::of(land_use).profile();
        let r = need.rect();
        let (mut lot, mut scratch) = (LotScratch::default(), RectScratch::default());
        let (mut pick_lot, mut pick_whole) = (None, None);
        for (at, ordered) in order.enumerate() {
            let name = ordered.name.and_then(|i| entry.keys.get(i as usize).copied());
            let Some(plot) = book.plot_to_build(block_key, &ordered.plot, land_use) else {
                continue;
            };
            let given = (plot.parcels.first())
                .and_then(|&p| entry.cut.given_block(p as usize))
                .unwrap_or(&whole);
            let on = plot_of(&plot);
            let land = (plot.key, plot.generation);
            let mut line = format!(
                "order={at} name={name:?} parcels={} area_m2={:.1} front_mm={}",
                plot.parcels.len(),
                m2(&plot.polygon),
                frontage_length(&plot.polygon, &plot.front),
            );
            let need_mm = (r.width, r.depth);
            let cut = landing_lot(given, &plot.polygon, &plot.front, &profile, need_mm, &mut lot);
            line += &match cut {
                Ok(high) => format!(
                    " lot=ok high={high} lot_m2={:.1} lot_vertices={} lot_front_mm={} rest_m2={:.1} \
                     rest_vertices={}",
                    m2(&lot.lot),
                    lot.lot.len(),
                    frontage_length(&lot.lot, &lot.lot_front),
                    m2(&lot.rest),
                    lot.rest.len(),
                ),
                Err(why) => format!(" lot={why:?}"),
            };
            let whole_pose = parcel_pose(&need, &on, land, block, graph, &mut scratch);
            line += &match &whole_pose {
                Ok(p) => format!(" whole_pose=ok@[{:.1},{:.1}]", p.center.x, p.center.y),
                Err(e) => format!(" whole_pose={e:?}"),
            };
            let (on_lot, pose) = landing_pose(
                &need, &on, land, block, given, land_use, graph, &mut lot, &mut scratch,
            );
            match (on_lot, &pose) {
                (true, Ok(pose)) => {
                    let rect = &pose.placed.rect;
                    let len = (len2(rect.dir) as f64).sqrt();
                    let base = dot(rect.dir, rect.anchor);
                    let (lo, hi) = (lot.lot.iter()).fold((i128::MAX, i128::MIN), |(lo, hi), &p| {
                        let t = dot(rect.dir, p) - base;
                        (lo.min(t), hi.max(t))
                    });
                    line += &format!(
                        " lot_pose=ok@[{:.1},{:.1}] beyond_low_mm={:.0} beyond_high_mm={:.0}",
                        pose.center.x,
                        pose.center.y,
                        (rect.along - lo) as f64 / len,
                        (hi - rect.along - rect.width) as f64 / len,
                    );
                    pick_lot = pick_lot.or(name.map(|k| (k, true)));
                }
                _ => line += " lot_pose=none",
            }
            if whole_pose.is_ok() {
                pick_whole = pick_whole.or(name.map(|k| (k, false)));
            }
            out.push(line);
        }
        (out, pick_lot.or(pick_whole))
    }

    /// The sweep: for every painted block, every zoned free parcel and every distinct need of
    /// its land use's assets, the landing's pose (`landing_pose`) with the leg switch off and
    /// on, counted per land use (stands, on a lot, the refusals; the same, moved, new, lost);
    /// and per need that fits no single parcel of its block, the first plot of the order
    /// whose pose stands, off and on. The first rows that differ are listed.
    pub(crate) fn p77_pose_sweep(
        &self,
        book: &ParcelBook,
        graph: &RegionGraph,
        profiles: &ZoningProfileRegistry,
        catalog: &RuntimeEconomyCatalog,
    ) -> Vec<String> {
        let by_profile = self.spawn_asset_candidates_by_profile(profiles, catalog);
        let mut counts: BTreeMap<String, Counts> = BTreeMap::new();
        let mut listed = Vec::new();
        let (mut lot, mut scratch) = (LotScratch::default(), RectScratch::default());
        let blocks: Vec<u64> = book.painted_blocks().map(|(k, _)| k).collect();
        // round P77-L1's proof: hashes of every read with the switches off, in sweep order,
        // all of them and the single parcels' alone
        let (mut today, mut singles) = (0u64, 0u64);
        let fold = |h: &mut u64, r: String| {
            *h = crate::simulation::parcels::hash::mix(
                *h ^ crate::simulation::parcels::hash::fnv1a(r.as_bytes()),
            )
        };
        for key in blocks {
            let (Some(entry), Some(block)) = (book.free_block(key), book.block(key)) else {
                continue;
            };
            let Ok(whole) = Block::new(&block.input) else {
                continue;
            };
            let free = entry.cut.free as usize;
            for land_use in LandUse::ALL {
                if !entry.cut.land_use[..free].contains(&Some(land_use)) {
                    continue;
                }
                let (zone_type, density) = land_use.zoning();
                let Some(candidates) = (profiles.runtime_id_for_zone_density(zone_type, density))
                    .and_then(|profile| by_profile.get(&profile))
                else {
                    continue;
                };
                let mut needs: Vec<(ParcelNeed<'_>, &str)> = Vec::new();
                for c in &candidates.candidates {
                    let id = c.qualified_id.as_str();
                    let need = (self.registry.get(id)).and_then(|e| parcel_need(e, land_use));
                    if let Some(need) = need
                        && !c.params.retired_corner_side
                        && !needs.iter().any(|(n, _)| n.key() == need.key())
                    {
                        needs.push((need, id));
                    }
                }
                let n = counts.entry(format!("{land_use:?}")).or_default();
                for (need, asset) in &needs {
                    let mut fits = false;
                    for i in (0..free).filter(|&i| entry.cut.land_use[i] == Some(land_use)) {
                        let Some(plot) = book.free_parcel_to_build(entry.keys[i]) else {
                            continue;
                        };
                        let given = entry.cut.given_block(i).unwrap_or(&whole);
                        let mut read = |v| {
                            single_read(v, need, &plot, block, given, graph, &mut lot, &mut scratch)
                        };
                        let a = read(0);
                        fold(&mut today, format!("{a:?}"));
                        fold(&mut singles, format!("{a:?}"));
                        let stood = |r: &Read| r.1.is_ok() || r.1.as_ref().is_err_and(|e| e != "NoFit");
                        fits |= stood(&a);
                        n.pairs += 1;
                        match &a.1 {
                            Ok(_) => n.stands += 1,
                            Err(e) if e == "DrivewayOffStreet" => n.driveway += 1,
                            Err(e) if e == "NoFit" => n.no_fit += 1,
                            Err(_) => n.other += 1,
                        }
                        n.on_lot += u64::from(a.0 && a.1.is_ok());
                        for (vi, v) in VARIANTS.into_iter().enumerate() {
                            let b = read(v);
                            let what = match (&a.1, &b.1) {
                                _ if a == b => 0,
                                (Ok(_), Ok(_)) => 1,
                                (Err(_), Ok(_)) => 2,
                                (Ok(_), Err(_)) => 3,
                                (Err(_), Err(_)) => 4,
                            };
                            n.single[vi][what] += 1;
                            if what != 0 && listed.len() < 60 {
                                listed.push(format!(
                                    "variant={v} {} block={key} parcel={} use={land_use:?} \
                                     asset={asset} area_m2={:.1} vertices={} today=({},{:?}) \
                                     variant=({},{:?})",
                                    ["same", "moved", "new", "lost", "refusal"][what],
                                    entry.keys[i],
                                    m2(&plot.polygon),
                                    plot.polygon.len(),
                                    a.0,
                                    a.1.as_ref().map(|_| "ok"),
                                    b.0,
                                    b.1.as_ref().map(|_| "ok"),
                                ));
                            }
                        }
                    }
                    if fits {
                        continue;
                    }
                    let to = (key, land_use, block);
                    let a = walk_read(0, book, to, need, graph, &mut scratch);
                    fold(&mut today, format!("{a:?}"));
                    n.walks += 1;
                    n.walk_today += u64::from(a.is_some());
                    n.twice_today += a.as_ref().map_or(0, |a| a.1);
                    let show = |w: &Option<(Vec<u32>, i128, Read)>| match w {
                        Some((parcels, twice, _)) => {
                            format!("{} parcels {:.1} m2", parcels.len(), *twice as f64 / 2.0e6)
                        }
                        None => "none".to_owned(),
                    };
                    for (vi, v) in VARIANTS.into_iter().enumerate() {
                        let b = walk_read(v, book, to, need, graph, &mut scratch);
                        n.walk[vi][0] += u64::from(b.is_some());
                        n.twice[vi] += b.as_ref().map_or(0, |b| b.1);
                        if a != b {
                            n.walk[vi][1] += 1;
                            if listed.len() < 60 {
                                listed.push(format!(
                                    "variant={v} walk block={key} use={land_use:?} asset={asset} \
                                     today=[{}] variant=[{}]",
                                    show(&a),
                                    show(&b),
                                ));
                            }
                        }
                    }
                }
            }
        }
        let mut out: Vec<String> = (counts.iter())
            .map(|(name, n)| {
                format!(
                    "use={name} pairs={} stands={} on_lot={} driveway={} no_fit={} other={} | \
                     variants {VARIANTS:?} (same, moved, new, lost, refusal)={:?} | walks={} \
                     found_today={} land_today_m2={:.0} variants (found, moved)={:?} land_m2={:?}",
                    n.pairs,
                    n.stands,
                    n.on_lot,
                    n.driveway,
                    n.no_fit,
                    n.other,
                    n.single,
                    n.walks,
                    n.walk_today,
                    n.twice_today as f64 / 2.0e6,
                    n.walk,
                    n.twice.map(|t| (t as f64 / 2.0e6).round()),
                )
            })
            .collect();
        out.push(format!("today's reads hash={today:#018x} single parcels' hash={singles:#018x}"));
        out.extend(listed);
        out
    }
}

// The sweep on the painted town (the game's fixture of the parcel placement tests).
#[test]
#[ignore = "round P77-D's record"]
fn p77_sweep_of_the_painted_town() {
    let mut core = super::tests::painted_town();
    core.adopt_book_and_seal_take();
    let rows = core.allocator.p77_pose_sweep(
        &core.parcels,
        &core.region_graph,
        &core.zone_profiles,
        core.demand.runtime_catalog(),
    );
    rows.iter().for_each(|row| eprintln!("P77S town {row}"));
}
