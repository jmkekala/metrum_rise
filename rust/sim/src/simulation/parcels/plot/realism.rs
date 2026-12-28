// SPDX-License-Identifier: GPL-3.0-or-later

//! How generated house plots measure up on the benchmark city (`PARCEL-13` round P13d,
//! `docs/parcels.md` section 21.15): every free parcel of the city's house land built with a
//! level-1 house of the pack whose recipe it holds, and the distances and shares a planner
//! reads: between neighbouring houses' walls, from a house to its side and rear lines and to the
//! street line, the parcel's shares under the building, under paving and left green, and the
//! hedge's length a house. Numbers only. An ignored record on the Kuopio pack (`PLOT_PACK`) and
//! the city's roads (`PARCEL_BLOCKS_CITY`), beside the price list. Test support only.

use super::super::blocks::split_input;
use super::super::check::frontage_flags;
use super::super::geom::twice_area;
use super::super::hash::{mix, point_key};
use super::super::land_use::ProfileName;
use super::super::place::Plot;
use super::super::price_list_fixtures::city_blocks;
use super::super::rect::RectScratch;
use super::super::split_block;
use super::super::types::{Block, ParcelKind, Point};
use super::border::{BorderScratch, Neighbour, STREET_INSET_MM, border_stretches};
use super::price_fixtures::{PackHouse, pack_houses};
use super::{PlotLayout, plot_on};
use rayon::prelude::*;

type P = [f64; 2];

// One house on its parcel, in its block's frame, metres.
struct Placed {
    polygon: Vec<Point>,
    front: Vec<bool>,
    // the building box's corners
    walls: [P; 4],
    // the street's direction (the frame's), a unit vector
    street: P,
    parcel_m2: f64,
    building_m2: f64,
    paving_m2: f64,
    // the paving that crosses the street row: the setback surfaces' widths along the street, and
    // how many there are
    openings_m: f64,
    crossings: usize,
    // the front gap the layout stands at (round P13s: its street's line within its depth's
    // room; no slope here)
    gap_m: f64,
}

fn m(p: Point) -> P {
    [p[0] as f64 / 1000.0, p[1] as f64 / 1000.0]
}

fn to_segment(p: P, a: P, b: P) -> f64 {
    let (d, q) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
    let l2 = d[0] * d[0] + d[1] * d[1];
    let t = if l2 > 0.0 {
        ((q[0] * d[0] + q[1] * d[1]) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    ((q[0] - d[0] * t).powi(2) + (q[1] - d[1] * t).powi(2)).sqrt()
}

// The least distance between a convex quadrilateral and a segment that do not cross.
fn box_to_segment(walls: &[P; 4], a: P, b: P) -> f64 {
    let mut d = f64::INFINITY;
    for i in 0..4 {
        let (c, e) = (walls[i], walls[(i + 1) % 4]);
        d = d
            .min(to_segment(c, a, b))
            .min(to_segment(a, c, e))
            .min(to_segment(b, c, e));
    }
    d
}

fn box_to_box(x: &[P; 4], y: &[P; 4]) -> f64 {
    (0..4)
        .map(|i| box_to_segment(x, y[i], y[(i + 1) % 4]))
        .fold(f64::INFINITY, f64::min)
}

// The layout's point `[a, b]` (R's frame, millimetres) in the block's frame, metres: `a` runs
// against the frame's direction from R's high end, `b` into the land (section 18.1).
fn block_point(on: &super::PlotOnLand, at: [i64; 2]) -> P {
    let r = &on.placed.rect;
    let (dx, dy) = (r.dir[0] as f64, r.dir[1] as f64);
    let l = (dx * dx + dy * dy).sqrt();
    let t = (r.along + r.width) as f64 - at[0] as f64 * l;
    let h = r.across as f64 + at[1] as f64 * l;
    let x = r.anchor[0] as f64 + (t * dx - h * dy) / (l * l);
    let y = r.anchor[1] as f64 + (t * dy + h * dx) / (l * l);
    [x / 1000.0, y / 1000.0]
}

fn inside(p: P, ring: &[P]) -> bool {
    let mut odd = false;
    for i in 0..ring.len() {
        let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < a[0] + (p[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1])
        {
            odd = !odd;
        }
    }
    odd
}

// Every free parcel of one block cut with the houses' profile in force, built with the level-1
// house its key's hash picks among those whose recipe it holds.
fn place_block(block: &Block, houses: &[&PackHouse]) -> Vec<Placed> {
    let profile = ProfileName::Houses.in_force();
    let mut scratch = RectScratch::default();
    let streets = crate::simulation::parcels::plot::fixtures::streets_of(block);
    let mut out = Vec::new();
    for p in split_block(block, &profile) {
        if p.kind == ParcelKind::Built {
            continue;
        }
        let mut front = Vec::new();
        frontage_flags(block, &p.polygon, &mut front);
        let plot = Plot {
            origin: [0, 0],
            polygon: &p.polygon,
            front: &front,
        };
        let key = point_key(p.polygon[0]);
        let fits: Vec<(usize, super::PlotOnLand)> = (houses.iter().enumerate())
            .filter_map(|(h, house)| {
                let on = plot_on(&plot, &streets, key, 0, &house.inputs, &mut scratch).ok()?;
                Some((h, on))
            })
            .collect();
        if fits.is_empty() {
            continue;
        }
        let (h, on) = &fits[(mix(key) % fits.len() as u64) as usize];
        let layout: &PlotLayout = &on.layout;
        let [a0, b0, a1, b1] = layout.building();
        let walls = [[a0, b0], [a1, b0], [a1, b1], [a0, b1]].map(|q| block_point(on, q));
        let ring: Vec<P> = p.polygon.iter().map(|&q| m(q)).collect();
        assert!(
            walls.iter().all(|&w| inside(w, &ring)),
            "{}: the building inside its parcel",
            houses[*h].id
        );
        let mut surfaces = Vec::new();
        layout.surfaces(&mut surfaces);
        let area = |r: [i64; 4]| (r[2] - r[0]) as f64 * (r[3] - r[1]) as f64 / 1e6;
        let r = &on.placed.rect;
        let l = ((r.dir[0] as f64).powi(2) + (r.dir[1] as f64).powi(2)).sqrt();
        out.push(Placed {
            parcel_m2: twice_area(&p.polygon) as f64 / 2e6,
            building_m2: area(layout.building()),
            paving_m2: surfaces.iter().map(|s| area(s.rect)).sum(),
            openings_m: (surfaces.iter())
                .filter(|s| s.setback)
                .map(|s| (s.rect[2] - s.rect[0]) as f64 / 1000.0)
                .sum(),
            crossings: surfaces.iter().filter(|s| s.setback).count(),
            gap_m: layout.gap() as f64 / 1000.0,
            street: [r.dir[0] as f64 / l, r.dir[1] as f64 / l],
            polygon: p.polygon.clone(),
            front,
            walls,
        });
    }
    out
}

// The direction (a unit vector) of a stretch two parcels share: an edge of each on one line,
// both ends within the lattice rounding (`cross^2 <= 2 |e|^2`, the border's test), running
// opposite ways and overlapping; `None` when they share none. `O(n k)`.
fn shared_dir(a: &[Point], b: &[Point]) -> Option<P> {
    let (n, k) = (a.len(), b.len());
    for i in 0..n {
        let (p, q) = (a[i], a[(i + 1) % n]);
        let e = [(q[0] - p[0]) as i128, (q[1] - p[1]) as i128];
        let l2 = e[0] * e[0] + e[1] * e[1];
        if l2 == 0 {
            continue;
        }
        let on = |c: Point| {
            let d = [(c[0] - p[0]) as i128, (c[1] - p[1]) as i128];
            let x = e[0] * d[1] - e[1] * d[0];
            (x * x <= 2 * l2).then_some(e[0] * d[0] + e[1] * d[1])
        };
        for j in 0..k {
            let (c, d) = (b[j], b[(j + 1) % k]);
            let f = [(d[0] - c[0]) as i128, (d[1] - c[1]) as i128];
            if e[0] * f[0] + e[1] * f[1] >= 0 {
                continue;
            }
            if let (Some(tc), Some(td)) = (on(c), on(d))
                && tc.min(td).max(0) < tc.max(td).min(l2)
            {
                let l = (l2 as f64).sqrt();
                return Some([e[0] as f64 / l, e[1] as f64 / l]);
            }
        }
    }
    None
}

fn len(a: Point, b: Point) -> i64 {
    (((b[0] - a[0]) as f64).hypot((b[1] - a[1]) as f64)).round() as i64
}

// One block's numbers: wall-to-wall distances of neighbouring houses, each house's nearer and
// farther side line, rear line and street line, its shares and its hedge.
#[derive(Default)]
struct Numbers {
    between: Vec<f64>,
    behind: Vec<f64>,
    side_near: Vec<f64>,
    side_far: Vec<f64>,
    rear: Vec<f64>,
    street: Vec<f64>,
    building: Vec<f64>,
    paving: Vec<f64>,
    green: Vec<f64>,
    hedge: Vec<f64>,
    gap: Vec<f64>,
}

impl Numbers {
    fn add(mut self, o: Numbers) -> Numbers {
        for (x, y) in [
            (&mut self.between, o.between),
            (&mut self.behind, o.behind),
            (&mut self.side_near, o.side_near),
            (&mut self.side_far, o.side_far),
            (&mut self.rear, o.rear),
            (&mut self.street, o.street),
            (&mut self.building, o.building),
            (&mut self.paving, o.paving),
            (&mut self.green, o.green),
            (&mut self.hedge, o.hedge),
            (&mut self.gap, o.gap),
        ] {
            x.extend(y);
        }
        self
    }
}

fn measure(placed: &[Placed]) -> Numbers {
    let mut n = Numbers::default();
    let (mut scratch, mut out) = (BorderScratch::default(), Vec::new());
    // every house built, in the cut's order: the ids of the lower-id rule
    let polygons: Vec<Neighbour<'_>> = (placed.iter().enumerate())
        .map(|(i, p)| Neighbour {
            id: i as u64,
            polygon: &p.polygon,
            fenced: false,
        })
        .collect();
    for (i, p) in placed.iter().enumerate() {
        n.gap.push(p.gap_m);
        // neighbours side by side share a line across the street's direction; back to back,
        // one along it
        for q in &placed[i + 1..] {
            if let Some(d) = shared_dir(&p.polygon, &q.polygon) {
                let walls = box_to_box(&p.walls, &q.walls);
                if (d[0] * p.street[0] + d[1] * p.street[1]).abs() < 0.5 {
                    n.between.push(walls);
                } else {
                    n.behind.push(walls);
                }
            }
        }
        let k = p.polygon.len();
        let (mut sides, mut rear, mut street) = (Vec::new(), f64::INFINITY, f64::INFINITY);
        for e in 0..k {
            let (a, b) = (m(p.polygon[e]), m(p.polygon[(e + 1) % k]));
            let d = box_to_segment(&p.walls, a, b);
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let cos = (dx * p.street[0] + dy * p.street[1]).abs() / dx.hypot(dy);
            // the street the house fronts runs with the frame; a corner's side street across it
            if p.front[e] {
                if cos >= 0.5 {
                    street = street.min(d);
                }
                continue;
            }
            if cos < 0.5 {
                sides.push(d);
            } else {
                rear = rear.min(d);
            }
        }
        if !sides.is_empty() {
            n.side_near
                .push(sides.iter().copied().fold(f64::INFINITY, f64::min));
            n.side_far.push(sides.iter().copied().fold(0.0, f64::max));
        }
        if rear.is_finite() {
            n.rear.push(rear);
        }
        if street.is_finite() {
            n.street.push(street);
        }
        n.building.push(p.building_m2 / p.parcel_m2);
        n.paving.push(p.paving_m2 / p.parcel_m2);
        n.green
            .push(1.0 - (p.building_m2 + p.paving_m2) / p.parcel_m2);
        // the hedge: its own stretches less the street row's openings at the paving, each the
        // paving's width and the cut's 0.6 m at each side
        border_stretches(
            &p.polygon,
            &p.front,
            i as u64,
            &polygons,
            &mut scratch,
            &mut out,
        );
        let laid: f64 = out.iter().map(|s| len(s.from, s.to) as f64 / 1000.0).sum();
        n.hedge.push(laid - p.openings_m - 1.2 * p.crossings as f64);
    }
    n
}

fn summary(name: &str, v: &mut [f64]) {
    v.sort_by(f64::total_cmp);
    let q = |f: f64| v[((v.len() - 1) as f64 * f).round() as usize];
    let under = |x: f64| v.iter().filter(|&&d| d < x).count() as f64 / v.len() as f64 * 100.0;
    eprintln!(
        "P13D_REALISM {name}: n {} least {:.2} q10 {:.2} median {:.2} q90 {:.2} most {:.2} under_4m {:.1} % under_8m {:.1} %",
        v.len(),
        v[0],
        q(0.1),
        q(0.5),
        q(0.9),
        v[v.len() - 1],
        under(4.0),
        under(8.0)
    );
}

/// The realism record of generated house plots (round P13d): on the benchmark city's blocks
/// cut with the houses' profile in force, every free parcel built with a level-1 house of the
/// pack whose recipe it holds (picked by a hash of the parcel's key among them), the distances
/// and shares of section 21.15's table. Numbers only, no verdict.
///
/// `PLOT_PACK=$HOME/.../mods/kuopio PARCEL_BLOCKS_CITY=$ARTIFACTS/city30k.roads $TEST_BINARY
/// --exact --ignored --nocapture simulation::parcels::plot::realism::generated_house_plot_realism_record`
#[test]
#[ignore = "a record on the Kuopio pack (PLOT_PACK) and the benchmark city's roads \
            (PARCEL_BLOCKS_CITY)"]
fn generated_house_plot_realism_record() {
    let all = pack_houses();
    let houses: Vec<&PackHouse> = all.iter().filter(|h| !h.id.contains("_level_2")).collect();
    let profile = ProfileName::Houses.in_force();
    let roads = city_blocks("P13D_CITY");
    let blocks: Vec<Block> = (roads.iter())
        .flat_map(|rb| {
            split_input(rb, &profile)
                .iter()
                .filter_map(|input| Block::new(&input.input).ok())
                .collect::<Vec<_>>()
        })
        .collect();
    let mut n = blocks
        .par_iter()
        .map(|b| measure(&place_block(b, &houses)))
        .reduce(Numbers::default, Numbers::add);
    eprintln!(
        "P13D_REALISM houses {} (street row {} mm in)",
        n.building.len(),
        STREET_INSET_MM
    );
    summary("wall to wall, neighbours side by side (m)", &mut n.between);
    summary("wall to wall, neighbours back to back (m)", &mut n.behind);
    summary("nearer side line (m)", &mut n.side_near);
    summary("farther side line (m)", &mut n.side_far);
    summary("rear line (m)", &mut n.rear);
    summary("street line to front wall (m)", &mut n.street);
    summary("share under the building", &mut n.building);
    summary("share under paving", &mut n.paving);
    summary("share left green", &mut n.green);
    summary("hedge a house (m)", &mut n.hedge);
    let at = |g: f64| n.gap.iter().filter(|&&x| x == g).count();
    eprintln!(
        "P13S_REALISM front gaps (the street's line within the depth's room): 6 m {}, 8 m {}, \
         10 m {}, 12 m {}",
        at(6.0),
        at(8.0),
        at(10.0),
        at(12.0)
    );
}
