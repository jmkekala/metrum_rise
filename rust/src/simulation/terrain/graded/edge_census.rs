// SPDX-License-Identifier: GPL-3.0-or-later

//! `TERRAIN-79` census (diagnostics, never timed): per baked tile at a level, hashes of its
//! products split by what the edge rule may change, its behind-the-road flag and the worst rise
//! of its drawn terrain over the road top along the seams the mask may take, as JSON lines, so
//! two builds' records compare tile by tile.

use super::grade::CAP_M;
use super::sample::BaseWindow;
use super::tile::lattice;
use super::*;
use crate::simulation::network::roadbed::RoadbedSystem;
use crate::simulation::terrain::TerrainSystem;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Write;

/// The terrain of `triangle` (`[x, z, height]` vertices) less the seam's height at the two ends
/// of the part of the seam `a`-`b` (heights `h`) inside it (Cyrus-Beck clipping), `None` where
/// the seam misses it.
pub(super) fn gaps_in(
    triangle: &[[f64; 3]; 3],
    a: [f64; 2],
    b: [f64; 2],
    h: [f64; 2],
) -> [Option<f64>; 2] {
    let area = |p: [f64; 2], q: [f64; 2], r: [f64; 2]| {
        (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0])
    };
    let corner = |k: usize| [triangle[k][0], triangle[k][1]];
    let total = area(corner(0), corner(1), corner(2));
    if total == 0.0 {
        return [None, None];
    }
    let (mut lo, mut hi) = (0.0_f64, 1.0_f64);
    for k in 0..3 {
        let (p, q) = (corner(k), corner((k + 1) % 3));
        let at = |x: [f64; 2]| total.signum() * area(p, q, x);
        let (start, slope) = (at(a), at(b) - at(a));
        if slope == 0.0 {
            if start < 0.0 {
                return [None, None];
            }
            continue;
        }
        let t = -start / slope;
        if slope > 0.0 {
            lo = lo.max(t);
        } else {
            hi = hi.min(t);
        }
        if lo > hi {
            return [None, None];
        }
    }
    [lo, hi].map(|t| {
        let x = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
        let w1 = area(corner(2), corner(0), x) / total;
        let w2 = area(corner(0), corner(1), x) / total;
        let terrain = (1.0 - w1 - w2) * triangle[0][2] + w1 * triangle[1][2] + w2 * triangle[2][2];
        Some(terrain - (h[0] + (h[1] - h[0]) * t))
    })
}

// The worst rise of the drawn terrain over the road top along the candidate seams of the
// tile's own squares (their corners' named rows and extra candidates, as the flag reads them),
// `-inf` without one.
fn worst_rise(
    payload: &TilePayload,
    xs: &[f64],
    zs: &[f64],
    height: impl Fn(usize, usize) -> f64,
) -> f64 {
    let width = xs.len();
    let origin = payload.tile.origin();
    let mut worst = f64::NEG_INFINITY;
    for j in 1..zs.len() - 2 {
        for i in 1..width - 2 {
            let point = (j * width + i) as u32;
            let corners = [(i, j), (i + 1, j), (i, j + 1), (i + 1, j + 1)];
            let named = corners.map(|(i, j)| payload.texels[j * width + i][2]);
            let listed = payload
                .square_extras
                .binary_search_by_key(&point, |&(at, _)| at)
                .ok()
                .map(|at| payload.square_extras[at].1 as usize);
            let (first, count) =
                listed.map_or((0, 0), |first| (first, payload.extras[first][0] as usize));
            let extras = (1..=count).map(|k| payload.extras[first + k / 4][k % 4]);
            let vertices =
                corners.map(|(i, j)| [xs[i] - origin[0], zs[j] - origin[1], height(i, j)]);
            let triangles = [
                [vertices[0], vertices[1], vertices[3]],
                [vertices[0], vertices[3], vertices[2]],
            ];
            for row in named.into_iter().filter(|&row| row >= 0.0).chain(extras) {
                let [ax, az, bx, bz] = payload.seams[row as usize].map(f64::from);
                let h = payload.seam_heights[row as usize].map(f64::from);
                for triangle in &triangles {
                    for gap in gaps_in(triangle, [ax, az], [bx, bz], h)
                        .into_iter()
                        .flatten()
                    {
                        worst = worst.max(gap);
                    }
                }
            }
        }
    }
    worst
}

fn hash(value: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

/// Appends one JSON line per tile within the cap of a grounded road seam, baked at each of
/// `levels`, to `out`: `uncovered` hashes every channel of the texels no road covers,
/// `covered_rest` the covered texels' other channels, `covered_delta` their deltas, `rows` the
/// seam, edge and extra rows and flags, `walls` the wall faces; with the behind flag, the worst
/// rise and the covered texel count.
pub(crate) fn edge_census(
    label: &str,
    terrain: &TerrainSystem,
    roadbed: &RoadbedSystem,
    sites: &impl SiteSource,
    levels: &[Level],
    out: &mut impl Write,
) {
    let (mut pieces, mut segments) = (Vec::new(), Vec::new());
    roadbed.grounded_seams_in_bounds([-1.0e7, -1.0e7, 1.0e7, 1.0e7], &mut pieces, &mut segments);
    let mut tiles = Vec::new();
    for [a, b] in &segments {
        let grow = CAP_M + 1.0;
        let first = TileKey::at(a.x.min(b.x) - grow, a.z.min(b.z) - grow);
        let last = TileKey::at(a.x.max(b.x) + grow, a.z.max(b.z) + grow);
        for x in first.x..=last.x {
            for z in first.z..=last.z {
                tiles.push(TileKey { x, z });
            }
        }
    }
    tiles.sort_unstable();
    tiles.dedup();
    let (mut payloads, mut xs, mut zs) = (Vec::new(), Vec::new(), Vec::new());
    let mut base = BaseWindow::default();
    for &level in levels {
        for batch in tiles.chunks(64) {
            bake_tiles(terrain, roadbed, sites, batch, level, &mut payloads).expect("tiles bake");
            for payload in &payloads {
                lattice(terrain, payload.tile, level, &mut xs, &mut zs);
                base.fill(terrain, [xs[0], zs[0], xs[xs.len() - 1], zs[zs.len() - 1]]);
                let width = xs.len();
                let drawn = |i: usize, j: usize| {
                    base.at(xs[i], zs[j]) + f64::from(payload.texels[j * width + i][0])
                };
                let bits = |texel: &[f32; 4]| texel.map(f32::to_bits);
                let covered = |texel: &&[f32; 4]| texel[1].is_sign_negative();
                let uncovered = hash(
                    payload
                        .texels
                        .iter()
                        .filter(|t| !covered(t))
                        .map(bits)
                        .collect::<Vec<_>>(),
                );
                let covered_rest = hash(
                    (payload.texels.iter().filter(covered))
                        .map(|t| [t[1], t[2], t[3]].map(f32::to_bits))
                        .collect::<Vec<_>>(),
                );
                let covered_delta = hash(
                    (payload.texels.iter().filter(covered))
                        .map(|t| t[0].to_bits())
                        .collect::<Vec<_>>(),
                );
                let rows = hash((
                    payload
                        .seams
                        .iter()
                        .map(|s| s.map(f32::to_bits))
                        .collect::<Vec<_>>(),
                    payload
                        .seam_heights
                        .iter()
                        .map(|s| s.map(f32::to_bits))
                        .collect::<Vec<_>>(),
                    payload
                        .edges
                        .iter()
                        .map(|s| s.map(f32::to_bits))
                        .collect::<Vec<_>>(),
                    payload
                        .extras
                        .iter()
                        .map(|s| s.map(f32::to_bits))
                        .collect::<Vec<_>>(),
                    &payload.square_extras,
                    payload.graded,
                ));
                let walls = hash(format!("{:?}", payload.walls));
                let rise = worst_rise(payload, &xs, &zs, drawn);
                let line = serde_json::json!({
                    "case": label,
                    "level": format!("{level:?}"),
                    "tile": [payload.tile.x, payload.tile.z],
                    "uncovered": uncovered.to_string(),
                    "covered_rest": covered_rest.to_string(),
                    "covered_delta": covered_delta.to_string(),
                    "rows": rows.to_string(),
                    "walls": walls.to_string(),
                    "behind": payload.behind,
                    "rise": if rise.is_finite() { Some(rise) } else { None },
                    "covered": payload.texels.iter().filter(covered).count(),
                });
                writeln!(out, "{line}").expect("census line written");
            }
        }
    }
}

// The reference fixtures at every level, to `METRUM_EDGE_CENSUS` (appended).
#[test]
#[ignore = "manual TERRAIN-79 census: METRUM_EDGE_CENSUS=<file>"]
fn edge_census_of_the_reference_fixtures() {
    let path = std::env::var("METRUM_EDGE_CENSUS").expect("METRUM_EDGE_CENSUS");
    let mut out = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .expect("census file");
    for (name, graph, terrain) in super::tests::fixtures() {
        let roadbed = super::tests::compiled(&graph);
        edge_census(
            name,
            &terrain,
            &roadbed,
            &NoSites,
            &super::tests::LEVELS,
            &mut out,
        );
    }
}
