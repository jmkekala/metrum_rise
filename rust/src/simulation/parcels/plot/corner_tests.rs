// SPDX-License-Identifier: GPL-3.0-or-later

//! A plot stands along one street (`PARCEL-13` round P13u, `docs/parcels.md` section 21.3 step
//! 1): the corner house of the user's save of 2026-12-09 by its coordinates, and the street ends
//! of every recipe's setback paving on a curved street.

use super::border::{BorderScratch, BorderStretch, border_stretches};
use super::layout::PlotSurface;
use super::tests::house;
use super::*;
use crate::assets::asset::PlotNeed;
use crate::simulation::parcels::place::SavedSite;
use crate::simulation::parcels::types::Point;

/// The corner parcel of building 14 (`house_1_right`) of the user's save of 2026-12-09, in its
/// block's frame (the block's origin `(-2560000, 8704000)` taken from the world millimetres of
/// the save's `parcel_built` row 14). Its frontage is one run of 19 edges: the street edge of
/// 16.3 m, a curb return in 17 chords turning right round the outside of the road's bend, and
/// 2.3 m of the street beyond it; then the side line shared with building 8's parcel, the arc at
/// the back and the side line shared with building 13's.
#[rustfmt::skip]
pub(super) const DUMP_CORNER: [Point; 40] = [
    [533918, 439915], [550209, 440833], [550702, 440839], [551193, 440800],
    [551678, 440718], [552155, 440593], [552618, 440426], [553064, 440217],
    [553490, 439970], [553893, 439686], [554268, 439367], [554613, 439015],
    [554925, 438634], [555202, 438227], [555441, 437796], [555641, 437346],
    [555800, 436880], [555916, 436401], [555989, 435914], [556231, 433604],
    [596014, 437767], [595679, 440963], [595211, 444088], [594247, 448069],
    [592920, 451956], [591277, 455652], [589298, 459223], [586996, 462605],
    [584429, 465739], [581566, 468660], [578424, 471334], [575085, 473686],
    [571618, 475697], [567923, 477428], [564035, 478831], [560099, 479862],
    [556120, 480535], [552045, 480858], [548839, 480819], [531666, 479851],
];

/// The save's frontage of [`DUMP_CORNER`]: edges 0 to 18.
pub(super) fn dump_front() -> Vec<bool> {
    (0..DUMP_CORNER.len()).map(|i| i < 19).collect()
}

// The point `[a, b]` of R's layout frame (millimetres) in the block's frame, millimetres: `a`
// runs against the frame's direction from R's high end, `b` into the land (section 18.1).
pub(super) fn block_point(rect: &FoundRect, at: [f64; 2]) -> [f64; 2] {
    let (ux, uy) = (rect.dir[0] as f64, rect.dir[1] as f64);
    let l2 = ux * ux + uy * uy;
    let l = l2.sqrt();
    let t = (rect.along + rect.width) as f64 - at[0] * l;
    let h = rect.across as f64 + at[1] * l;
    [
        rect.anchor[0] as f64 + (t * ux - h * uy) / l2,
        rect.anchor[1] as f64 + (t * uy + h * ux) / l2,
    ]
}

// The block point `p` in R's layout frame `[a, b]`, millimetres: the inverse of `block_point`.
fn frame_point(rect: &FoundRect, p: [f64; 2]) -> [f64; 2] {
    let (ux, uy) = (rect.dir[0] as f64, rect.dir[1] as f64);
    let l = (ux * ux + uy * uy).sqrt();
    let (dx, dy) = (p[0] - rect.anchor[0] as f64, p[1] - rect.anchor[1] as f64);
    let (t, h) = (ux * dx + uy * dy, ux * dy - uy * dx);
    [
        ((rect.along + rect.width) as f64 - t) / l,
        (h - rect.across as f64) / l,
    ]
}

// The distance from `p` to the rectangle `[a0, b0, a1, b1]`, millimetres.
fn to_rect(p: [f64; 2], r: [i64; 4]) -> f64 {
    let dx = (r[0] as f64 - p[0]).max(p[0] - r[2] as f64).max(0.0);
    let dy = (r[1] as f64 - p[1]).max(p[1] - r[3] as f64).max(0.0);
    dx.hypot(dy)
}

// The distance from `p` to the segment `a b`, millimetres.
pub(super) fn to_segment(p: [f64; 2], a: Point, b: Point) -> f64 {
    let (a, b) = ([a[0] as f64, a[1] as f64], [b[0] as f64, b[1] as f64]);
    let d = [b[0] - a[0], b[1] - a[1]];
    let q = [p[0] - a[0], p[1] - a[1]];
    let l2 = d[0] * d[0] + d[1] * d[1];
    let s = if l2 > 0.0 {
        ((q[0] * d[0] + q[1] * d[1]) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (q[0] - d[0] * s).hypot(q[1] - d[1] * s)
}

// The openings of the street rows: the stretches of each street row, sampled every 250 mm as
// the yard's cut samples it (`cut_row`), within 600 mm of the layout's paving or the building's
// box (`near_paving_or_walls`); each opening as its first and last near sample, block
// millimetres.
fn openings(on: &PlotOnLand, stretches: &[BorderStretch]) -> Vec<([f64; 2], [f64; 2])> {
    let mut surfaces = Vec::new();
    on.layout.surfaces(&mut surfaces);
    let mut rects: Vec<[i64; 4]> = surfaces.iter().map(|s: &PlotSurface| s.rect).collect();
    rects.push(on.layout.building());
    let mut out = Vec::new();
    for s in stretches.iter().filter(|s| s.street) {
        let (from, to) = (s.from.map(|v| v as f64), s.to.map(|v| v as f64));
        let length = (to[0] - from[0]).hypot(to[1] - from[1]);
        let steps = (length / 250.0).floor() as usize;
        let mut open: Option<([f64; 2], [f64; 2])> = None;
        for k in 0..=steps {
            let f = (k as f64 * 250.0) / length;
            let p = [
                from[0] + (to[0] - from[0]) * f,
                from[1] + (to[1] - from[1]) * f,
            ];
            let q = frame_point(&on.placed.rect, p);
            let near = rects.iter().any(|&r| to_rect(q, r) <= 600.0);
            match (near, &mut open) {
                (true, Some(o)) => o.1 = p,
                (true, None) => open = Some((p, p)),
                (false, Some(_)) => out.extend(open.take()),
                (false, None) => {}
            }
        }
        out.extend(open);
    }
    out
}

/// Bar P13u-1 (round P13u): the corner house of the user's save of 2026-12-09 stands square to
/// its street. Before the round `R` stood on the chord of the run round the street's bend,
/// `(22313, -6311)` from the run's first vertex, 15.8 degrees off the street and 5.616 m above
/// the chord; its Driveway stood 3.8 m short of the street and the street row passed in front
/// of it with no opening. Now the run turns (its curb return's last chords and the 2.3 m beyond
/// run more than 26.57 degrees off its chord), so only its edge of 16.3 m is a frame: `R` stands
/// on that edge's line, its Driveway's mouth on the street edge, and the street row is open at
/// the drive and nowhere else; the rows on either side of the return meet in one corner.
#[test]
fn the_dump_corner_house_stands_square_to_its_street() {
    let front = dump_front();
    let plot = Plot {
        origin: [-2_560_000, 8_704_000],
        polygon: &DUMP_CORNER,
        front: &front,
    };
    let streets = crate::simulation::parcels::types::BlockInput::default();
    let house = house("house_1_right");
    let on = plot_on(&plot, &streets, 0, 0, &house, &mut RectScratch::default())
        .expect("the house takes the corner parcel");
    let rect = on.placed.rect;
    // the frame is the 16.3 m street edge, from its first vertex, on its line
    assert_eq!(rect.anchor, DUMP_CORNER[0]);
    assert_eq!(rect.dir, [16_291, 918]);
    assert_eq!(rect.across, 0);
    // the Driveway's mouth lies on the street edge, within its extent
    let (mouth, _) = on.layout.driveway();
    let mouth = block_point(&rect, mouth.map(|v| v as f64));
    let off = to_segment(mouth, DUMP_CORNER[0], DUMP_CORNER[1]);
    assert!(
        off < 1.0,
        "the Driveway's mouth {mouth:?} lies {off} mm off the street edge"
    );
    // the border: the street rows and their openings
    let mut stretches = Vec::new();
    border_stretches(
        &DUMP_CORNER,
        &front,
        14,
        &[],
        &mut BorderScratch::default(),
        &mut stretches,
    );
    let street: Vec<&BorderStretch> = stretches.iter().filter(|s| s.street).collect();
    // the row 750 mm inside the 16.3 m edge runs on to meet the row inside the 2.3 m edge at
    // the corner of their lines: the concave return holds no gap
    assert_eq!(street.len(), 2, "{street:?}");
    assert_eq!(street[0].to, street[1].from);
    let open = openings(&on, &stretches);
    assert_eq!(open.len(), 1, "{open:?}");
    let (a, b) = open[0];
    let along = |p: [f64; 2]| {
        let e = [16_291.0, 918.0];
        ((p[0] - DUMP_CORNER[0][0] as f64) * e[0] + (p[1] - DUMP_CORNER[0][1] as f64) * e[1])
            / e[0].hypot(e[1])
    };
    assert!(
        along(a) <= along(mouth) && along(mouth) <= along(b),
        "{open:?} {mouth:?}"
    );
    // the guard: the drive's paving ends on the street edge (to the millimetre the block point
    // is rounded to)
    let need = on.layout.need();
    assert!(street_end_gap(&plot, &rect, &need, &on.layout.to_site(&house)) <= 1);
    // the plot as the save holds it (its rectangle and form byte 4: the drive right, its own
    // walk, the gap 8 m) has its drive's street end 3,825 mm short of the street at the
    // Driveway's mouth and 4,315 mm at its far corner, which the guard refuses
    let form = PlotForm::from_byte(4).expect("a form");
    let saved_layout = PlotLayout::make(&house, form);
    let saved = SavedSite {
        block_origin: plot.origin,
        anchor: DUMP_CORNER[0],
        dir: [22_313, -6_311],
        along: 24_444_337,
        across: 130_221_921,
    };
    let saved_need = saved_layout.need();
    let gap = street_end_gap(
        &plot,
        &saved.rect(&saved_need),
        &saved_need,
        &saved_layout.to_site(&house),
    );
    assert_eq!(gap, 4_315);
    assert!(gap > STREET_END_REACH_MM);
    // the save's frame is the chord of a run that turns, the new one's is not
    let world: Vec<Point> = (DUMP_CORNER.iter())
        .map(|p| [p[0] + plot.origin[0], p[1] + plot.origin[1]])
        .collect();
    assert!(!frame_on_one_street(&world, &saved));
    assert!(frame_on_one_street(&world, &on.placed.saved));
}

// Whether the rectangle `saved` stands on a frame the round P13u rule gives on the plot
// `polygon` (world millimetres): the frame's anchor is a vertex of it, and its direction is
// either the edge from it or the chord from it to a later vertex over edges none of which turns
// against the chord (`rect_fit_room`'s test).
fn frame_on_one_street(polygon: &[Point], saved: &SavedSite) -> bool {
    let n = polygon.len();
    let anchor = [
        saved.anchor[0] + saved.block_origin[0],
        saved.anchor[1] + saved.block_origin[1],
    ];
    let Some(k) = polygon.iter().position(|&p| p == anchor) else {
        return false;
    };
    let Some(len) = (1..n).find(|&len| sub(polygon[(k + len) % n], anchor) == saved.dir) else {
        return false;
    };
    len == 1 || !crate::simulation::parcels::rect::run_turns(polygon, k, len, saved.dir)
}

/// One list's counts of the sweep (round P13u, bars P13u-2): generated plots found, those on a
/// corner parcel (some frontage edge turns against the longest one by section 20.2's rule 1),
/// those whose frame is the chord of a run that turns (the tilted plot of the user's save:
/// `frame_on_one_street` false), those whose frame is not along a frontage edge of 5 m or more
/// within 26.57 degrees (`dot > 0`, `2 |cross| <= dot`), the frames on a run with no edge of
/// 5 m (a curved street sampled in short chords), and the
/// Driveways and setback street ends further than [`STREET_END_REACH_MM`] from the street edge,
/// with the farthest of each, millimetres.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Sweep {
    pub(crate) plots: u64,
    pub(crate) corner: u64,
    pub(crate) turning_chord: u64,
    pub(crate) not_along: u64,
    pub(crate) corner_not_along: u64,
    pub(crate) no_long_edge: u64,
    pub(crate) driveway_over: u64,
    pub(crate) street_end_over: u64,
    pub(crate) worst_driveway: i64,
    pub(crate) worst_street_end: i64,
}

impl Sweep {
    pub(crate) fn add(self, o: Sweep) -> Sweep {
        Sweep {
            plots: self.plots + o.plots,
            corner: self.corner + o.corner,
            turning_chord: self.turning_chord + o.turning_chord,
            not_along: self.not_along + o.not_along,
            corner_not_along: self.corner_not_along + o.corner_not_along,
            no_long_edge: self.no_long_edge + o.no_long_edge,
            driveway_over: self.driveway_over + o.driveway_over,
            street_end_over: self.street_end_over + o.street_end_over,
            worst_driveway: self.worst_driveway.max(o.worst_driveway),
            worst_street_end: self.worst_street_end.max(o.worst_street_end),
        }
    }
}

// The asset-local point `[x, z]` (metres) of `need`'s layout, in the block's frame, millimetres.
fn local_to_block(rect: &FoundRect, need: &PlotNeed, p: [f32; 2]) -> [f64; 2] {
    let [fx, fz] = need.front.map(f64::from);
    let [x, z] = p.map(|c| f64::from(c) * 1000.0);
    let a = x * fz - z * fx + need.origin[0] as f64;
    let b = -x * fx - z * fz + need.origin[1] as f64;
    block_point(rect, [a, b])
}

/// The sweep's measure of `plots` on `plot` (its first rung, as growth's legality test finds
/// it), added to `out`; nothing when the recipe does not take the plot.
pub(crate) fn sweep_plot(
    plot: &Plot<'_>,
    plots: &AssetPlots,
    streets: &crate::simulation::parcels::types::BlockInput,
    key: u64,
    scratch: &mut RectScratch,
    out: &mut Sweep,
) {
    use crate::assets::AnchorType;
    use crate::simulation::parcels::geom::len2;
    let Some(on) = plots.plot_on(plot, streets, key, 0, scratch) else {
        return;
    };
    let (Some(site), Some(need)) = (plots.site(on.choice), plots.layout_need(on.choice)) else {
        return;
    };
    let rect = on.placed.rect;
    let (n, u) = (plot.polygon.len(), rect.dir);
    let edge = |i: usize| sub(plot.polygon[(i + 1) % n], plot.polygon[i]);
    let front: Vec<usize> = (0..n).filter(|&i| plot.front[i]).collect();
    let longest = front.iter().copied().max_by_key(|&i| len2(edge(i)));
    let corner = longest.is_some_and(|l| {
        front.iter().any(|&i| {
            let (k, c) = (dot(edge(l), edge(i)), cross(edge(l), edge(i)));
            k <= 0 || c.abs() > k
        })
    });
    let long = |i: &&usize| len2(edge(**i)) >= 25_000_000;
    let along = front.iter().filter(long).any(|&i| {
        let (k, c) = (dot(u, edge(i)), cross(u, edge(i)));
        k > 0 && 2 * c.abs() <= k
    });
    let gap = |p: [f64; 2]| -> i64 {
        (front.iter())
            .map(|&i| to_segment(p, plot.polygon[i], plot.polygon[(i + 1) % n]).ceil() as i64)
            .min()
            .unwrap_or(i64::MAX)
    };
    let driveway = (site.anchors.iter())
        .filter(|anchor| anchor.anchor_type == AnchorType::Driveway)
        .map(|anchor| {
            gap(local_to_block(
                &rect,
                &need,
                [anchor.position[0], anchor.position[2]],
            ))
        })
        .max()
        .unwrap_or(0);
    let street_end = street_end_gap(plot, &rect, &need, site);
    out.plots += 1;
    out.corner += u64::from(corner);
    let frame = SavedSite {
        block_origin: [0, 0],
        anchor: rect.anchor,
        dir: u,
        along: 0,
        across: 0,
    };
    out.turning_chord += u64::from(!frame_on_one_street(plot.polygon, &frame));
    out.not_along += u64::from(!along);
    out.corner_not_along += u64::from(corner && !along);
    out.no_long_edge += u64::from(!front.iter().any(|i| long(&i)));
    out.driveway_over += u64::from(driveway > STREET_END_REACH_MM);
    out.street_end_over += u64::from(street_end > STREET_END_REACH_MM);
    out.worst_driveway = out.worst_driveway.max(driveway);
    out.worst_street_end = out.worst_street_end.max(street_end);
}

// The pack at `PLOT_PACK` registered as the game registers it (each part's bounds from its
// first level of detail), so every asset carries its generated plots.
fn pack_registry() -> crate::assets::AssetRegistry {
    use crate::assets::authoring::glb_bounds::glb_bounds;
    use crate::assets::scanner::scan_pack;
    use std::path::Path;
    let pack = std::env::var_os("PLOT_PACK").expect("PLOT_PACK names the Kuopio pack's folder");
    let mut warnings = Vec::new();
    let scanned = scan_pack(Path::new(&pack), &mut warnings).expect("a pack");
    let mut registry = crate::assets::AssetRegistry::new();
    for (mut manifest, dir) in scanned.assets {
        for part in &mut manifest.mesh_parts {
            let lod = Path::new(&dir).join(&part.lods[0].file);
            part.imported_bounds = Some(glb_bounds(&lod).expect("the model's bounds"));
        }
        registry.register(&scanned.pack.pack_id, manifest, dir);
    }
    registry
}

/// Bar P13u-2's sweep on the benchmark city's blocks (round P13u): every level-1 asset of the
/// pack with generated plots, on every free parcel of every block cut with its recipe's profile
/// in force (`PLOT_PACK`, `PARCEL_BLOCKS_CITY`). Run by hand, `--ignored --nocapture`.
#[test]
#[ignore = "a record on the Kuopio pack (PLOT_PACK) and the benchmark city's roads \
            (PARCEL_BLOCKS_CITY)"]
fn one_street_sweep_on_the_benchmark_city() {
    use crate::simulation::parcels::blocks::split_input;
    use crate::simulation::parcels::check::frontage_flags;
    use crate::simulation::parcels::hash::point_key;
    use crate::simulation::parcels::land_use::ProfileName;
    use crate::simulation::parcels::price_list::city_blocks;
    use crate::simulation::parcels::split_block;
    use crate::simulation::parcels::types::{Block, ParcelKind};
    use rayon::prelude::*;
    let registry = pack_registry();
    let roads = city_blocks("P13U_CITY");
    for (recipe, profile) in [
        (Recipe::House, ProfileName::Houses),
        (Recipe::Row, ProfileName::Houses),
        (Recipe::Shop, ProfileName::Shops),
        (Recipe::Industry, ProfileName::Industry),
    ] {
        let profile = profile.in_force();
        let assets: Vec<(&str, &AssetPlots)> = (registry.qualified_ids())
            .filter_map(|id| {
                let entry = registry.get(id)?;
                let level = entry.manifest.building.as_ref()?.level;
                let plots = entry.plots.as_ref()?.as_ref().ok()?;
                (level == 1 && plots.recipe() == recipe).then_some((id, &**plots))
            })
            .collect();
        let city: Vec<(Block, Point)> = (roads.iter())
            .flat_map(|rb| {
                split_input(rb, &profile)
                    .iter()
                    .filter_map(|input| Block::new(&input.input).ok())
                    .map(|b| (b, rb.origin))
                    .collect::<Vec<_>>()
            })
            .collect();
        let mut lists: Vec<(&str, Vec<(Block, Point)>)> = vec![("city", city)];
        let curved = crate::simulation::parcels::fixtures::test_block("in_r060_s1");
        let curved = curved
            .raw
            .to_block_with_guessed_dead_ends(curved.key, &profile);
        lists.push((
            "in_r060_s1",
            vec![(curved.expect("the curved test block"), [0, 0])],
        ));
        for (name, outside) in [("bend30_inside", false), ("bend30_outside", true)] {
            lists.push((name, vec![(bend_block(30_000, outside), [0, 0])]));
        }
        for (list, blocks) in &lists {
            let sweep = blocks
                .par_iter()
                .map(|(block, origin)| {
                    let streets = super::tests::streets_of(block);
                    let (mut out, mut scratch, mut front) =
                        (Sweep::default(), RectScratch::default(), Vec::new());
                    for p in split_block(block, &profile) {
                        if p.kind == ParcelKind::Built {
                            continue;
                        }
                        frontage_flags(block, &p.polygon, &mut front);
                        let plot = Plot {
                            origin: *origin,
                            polygon: &p.polygon,
                            front: &front,
                        };
                        let key = point_key(p.polygon[0]);
                        for (_, plots) in &assets {
                            sweep_plot(&plot, plots, &streets, key, &mut scratch, &mut out);
                        }
                    }
                    out
                })
                .reduce(Sweep::default, Sweep::add);
            eprintln!(
                "P13U_SWEEP {list} {recipe:?} assets {} {sweep:?}",
                assets.len()
            );
        }
    }
}

/// A block on a road's bend of `radius` millimetres (round P13u's tight bend): the street along
/// `y = 0` from `x = -100 m`, a quarter circle sampled in 2 m chords, then along `x = radius`
/// down to `y = -100 m` (the land outside the bend, wrapping round it), or (`outside` false) the
/// land inside a rounded block corner: the street down `x = 0`, the quarter circle round the
/// corner, then along `y = 0`. One street side all round the bend, as a road's
/// bend gives it (section 3.8: the side runs on through a bend); the rest land.
pub(crate) fn bend_block(radius: i64, outside: bool) -> crate::simulation::parcels::types::Block {
    use crate::simulation::parcels::types::{Block, BlockInput, EdgeKind, NO_SIDE, StreetSide};
    let r = radius as f64;
    let steps = ((std::f64::consts::FRAC_PI_2 * r) / 2_000.0).ceil() as usize;
    let arc = |k: usize| {
        let a = std::f64::consts::FRAC_PI_2 * k as f64 / steps as f64;
        (a.sin(), a.cos())
    };
    let mut street: Vec<Point> = Vec::new();
    let mut land: Vec<Point> = Vec::new();
    if outside {
        // centre (0, -r): from (0, 0) round to (r, -r), turning right
        street.push([-100_000, 0]);
        for k in 0..=steps {
            let (s, c) = arc(k);
            street.push([(r * s).round() as i64, (-r + r * c).round() as i64]);
        }
        street.push([radius, -100_000 - radius]);
        land.extend([
            [100_000 + radius, -100_000 - radius],
            [100_000 + radius, 100_000],
            [-100_000, 100_000],
        ]);
    } else {
        // centre (r, r): from (100 m + r, 0) back along y = 0, round to (0, r), turning left
        street.push([radius, 0]);
        for k in 1..=steps {
            let (s, c) = arc(k);
            street.push([(r - r * s).round() as i64, (r - r * c).round() as i64]);
        }
        street.push([0, 100_000 + radius]);
        street.insert(0, [100_000 + radius, 0]);
        // counter-clockwise: down the street along x = 0, round the corner, along y = 0
        street.reverse();
        land.push([100_000 + radius, 100_000 + radius]);
    }
    let outline: Vec<Point> = street.iter().chain(land.iter()).copied().collect();
    let n = outline.len();
    let streets = street.len() - 1;
    let input = BlockInput {
        corners: Vec::new(),
        key: 0xBE4D + outside as u64,
        outline,
        edge_kind: (0..n)
            .map(|i| {
                if i < streets {
                    EdgeKind::Street
                } else {
                    EdgeKind::Land
                }
            })
            .collect(),
        edge_side: (0..n)
            .map(|i| if i < streets { 0 } else { NO_SIDE })
            .collect(),
        sides: vec![StreetSide {
            start_key: 0xB1,
            end_key: 0xB2,
            dead_end: false,
            rim: None,
        }],
        built: Vec::new(),
    };
    Block::new(&input).expect("a valid bend block")
}
