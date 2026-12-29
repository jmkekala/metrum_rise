// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `turns` that other test modules use too.

use crate::simulation::parcels::blocks::WorldFrame;
#[cfg(test)]
use crate::simulation::parcels::blocks::RoadBlock;
use crate::simulation::parcels::frontage::lines::{FrontageLine, FrontageLines, LineValue};
#[cfg(test)]
use crate::simulation::parcels::types::Point;

// Frontage lines written as `metrum-rise frontage lines 1`, then a row `l id value count x z
// ...` (world millimetres) a line, under their ids, on `world`.
pub fn parse_lines(text: &str, world: WorldFrame) -> FrontageLines {
    let mut rows = text.lines();
    assert_eq!(rows.next(), Some("metrum-rise frontage lines 1"));
    let rows: Vec<Vec<i64>> = rows
        .map(|row| {
            (row.split_whitespace().skip(1))
                .map(|t| t.parse().unwrap())
                .collect()
        })
        .collect();
    let next = rows.iter().map(|r| r[0] as u64 + 1).max().unwrap_or(1);
    let mut lines = FrontageLines::with_counter(world, next);
    for r in rows {
        let points = (0..r[2] as usize)
            .map(|i| [r[3 + 2 * i], r[4 + 2 * i]])
            .collect();
        let value = LineValue::from_code(r[1] as u8).unwrap();
        (lines.restore(FrontageLine {
            id: r[0] as u64,
            value,
            points,
            depth: None,
        }))
        .unwrap();
    }
    lines
}

#[cfg(test)]
pub(crate) fn at(block: &RoadBlock, x: f64, z: f64) -> Point {
    [
        (x * 1000.0).round() as i64 - block.origin[0],
        (z * 1000.0).round() as i64 - block.origin[1],
    ]
}
