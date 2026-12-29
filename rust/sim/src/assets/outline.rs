// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared raster outlines for model footprints and construction lifts.

use std::collections::BTreeMap;

/// The size and place of a raster of square cells over a model's plan.
pub struct Grid {
    /// Cells along x.
    pub nx: i32,
    /// Cells along z.
    pub nz: i32,
    /// Plan position of the grid's first corner, metres.
    pub origin: [f32; 2],
}

impl Grid {
    /// Index of cell `(x, z)` in row order, or `None` outside the grid.
    pub fn at(&self, x: i32, z: i32) -> Option<usize> {
        (x >= 0 && z >= 0 && x < self.nx && z < self.nz).then(|| (z * self.nx + x) as usize)
    }

    /// Number of cells.
    pub fn cells(&self) -> usize {
        (self.nx * self.nz) as usize
    }

    // `cells` grown by the disc `offsets`.
    pub(crate) fn dilate(&self, cells: &[bool], offsets: &[(i32, i32)]) -> Vec<bool> {
        let mut out = vec![false; cells.len()];
        for z in 0..self.nz {
            for x in 0..self.nx {
                if cells[(z * self.nx + x) as usize] {
                    for &(dx, dz) in offsets {
                        if let Some(i) = self.at(x + dx, z + dz) {
                            out[i] = true;
                        }
                    }
                }
            }
        }
        out
    }

    /// The cells reachable from `seeds` through cells `open`, four-connected.
    pub fn flood(&self, open: &[bool], seeds: impl IntoIterator<Item = (i32, i32)>) -> Vec<bool> {
        let mut seen = vec![false; open.len()];
        let mut stack: Vec<(i32, i32)> = Vec::new();
        for (x, z) in seeds {
            if let Some(i) = self.at(x, z).filter(|&i| open[i] && !seen[i]) {
                seen[i] = true;
                stack.push((x, z));
            }
        }
        while let Some((x, z)) = stack.pop() {
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                if let Some(i) = self.at(x + dx, z + dz).filter(|&i| open[i] && !seen[i]) {
                    seen[i] = true;
                    stack.push((x + dx, z + dz));
                }
            }
        }
        seen
    }

    /// Directed rings with filled cells on the left.
    pub fn loops(&self, piece: &[bool]) -> Vec<Vec<(i32, i32)>> {
        let filled = |x: i32, z: i32| self.at(x, z).is_some_and(|i| piece[i]);
        // Directed boundary edges keyed by their start corner.
        let mut edges: BTreeMap<(i32, i32), Vec<(i32, i32)>> = BTreeMap::new();
        for z in 0..self.nz {
            for x in 0..self.nx {
                if !filled(x, z) {
                    continue;
                }
                for (nb, from, to) in [
                    ((x, z - 1), (x, z), (x + 1, z)),
                    ((x + 1, z), (x + 1, z), (x + 1, z + 1)),
                    ((x, z + 1), (x + 1, z + 1), (x, z + 1)),
                    ((x - 1, z), (x, z + 1), (x, z)),
                ] {
                    if !filled(nb.0, nb.1) {
                        edges.entry(from).or_default().push(to);
                    }
                }
            }
        }
        let mut loops: Vec<Vec<(i32, i32)>> = Vec::new();
        while let Some((&start, _)) = edges.iter().next() {
            let mut ring = vec![start];
            let mut at = start;
            let mut heading = (1, 0);
            while let Some(outs) = edges.get_mut(&at) {
                // At a corner where two cells only touch, turn left first: each loop stays simple.
                let left = (-heading.1, heading.0);
                let pick = outs
                    .iter()
                    .position(|&to| (to.0 - at.0, to.1 - at.1) == left)
                    .unwrap_or(0);
                let to = outs.remove(pick);
                if outs.is_empty() {
                    edges.remove(&at);
                }
                heading = (to.0 - at.0, to.1 - at.1);
                at = to;
                if at == start {
                    break;
                }
                ring.push(at);
            }
            loops.push(ring);
        }
        loops
    }
}

/// Douglas-Peucker on a closed ring: split at its first point and the point farthest from it,
/// each half simplified to `tolerance`.
pub fn simplify(ring: &[[f32; 2]], tolerance: f32) -> Vec<[f32; 2]> {
    let far = (1..ring.len())
        .max_by(|&a, &b| {
            let d = |i: usize| (ring[i][0] - ring[0][0]).hypot(ring[i][1] - ring[0][1]);
            d(a).total_cmp(&d(b)).then(b.cmp(&a))
        })
        .unwrap_or(0);
    let mut out = Vec::new();
    let mut closed: Vec<[f32; 2]> = ring.to_vec();
    closed.push(ring[0]);
    keep(&closed[..=far], tolerance, &mut out);
    out.pop();
    keep(&closed[far..], tolerance, &mut out);
    out.pop();
    out
}

// The points of the open line `line` within `tolerance`, its first and last kept, into `out`.
fn keep(line: &[[f32; 2]], tolerance: f32, out: &mut Vec<[f32; 2]>) {
    let (a, b) = (line[0], line[line.len() - 1]);
    let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
    let length = dx.hypot(dz);
    let distance = |p: [f32; 2]| {
        if length > 0.0 {
            ((p[0] - a[0]) * dz - (p[1] - a[1]) * dx).abs() / length
        } else {
            (p[0] - a[0]).hypot(p[1] - a[1])
        }
    };
    let worst = (1..line.len().saturating_sub(1))
        .max_by(|&i, &j| distance(line[i]).total_cmp(&distance(line[j])).then(j.cmp(&i)));
    match worst {
        Some(i) if distance(line[i]) > tolerance => {
            keep(&line[..=i], tolerance, out);
            out.pop();
            keep(&line[i..], tolerance, out);
        }
        _ => {
            out.push(a);
            out.push(b);
        }
    }
}
