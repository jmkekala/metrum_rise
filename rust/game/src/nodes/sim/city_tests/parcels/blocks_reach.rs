// SPDX-License-Identifier: GPL-3.0-or-later

//! `simulation::parcels::blocks::tests::reach` in a whole city.

use crate::nodes::sim::city_tests::parcels::blocks_reach_fixtures::game_block_sets;
use crate::simulation::parcels::slab_check;
use crate::simulation::parcels::blocks::RoadBlock;
use crate::simulation::parcels::blocks::reach::{split_input, split_road_block};
use crate::simulation::parcels::blocks::tests::reach_fixtures::closed_at_origin;
use crate::simulation::parcels::blocks::tests::split_fixtures::BOX_PROFILES;
use crate::simulation::parcels::fixtures::RECORDED_INDUSTRY;
use crate::simulation::parcels::geom::inside_land;
use crate::simulation::parcels::hash::block_hash;
use crate::simulation::parcels::types::Point;
use std::borrow::Cow;

#[test]
#[ignore = "a record: PARCEL_REACH_RECORD names the file written, PARCEL_REACH_BEFORE one to compare"]
fn the_reach_rules_products_recorded() {
    use std::fmt::Write as _;
    let mut sets: Vec<(String, Vec<RoadBlock>)> = vec![(
        "test blocks".to_string(),
        (crate::simulation::parcels::fixtures::test_blocks().iter())
            .filter_map(|tb| tb.block().ok())
            .map(|b| closed_at_origin(&b))
            .collect(),
    )];
    sets.extend(game_block_sets().into_iter().map(|(n, b)| (n, b.blocks)));
    let mut text = String::new();
    for (set, blocks) in &sets {
        let (mut parcels, mut outside) = ([0usize; 3], [0usize; 3]);
        for (index, block) in blocks.iter().enumerate() {
            let land = block.input.outline.clone();
            let roots = match split_input(block, &RECORDED_INDUSTRY) {
                Cow::Owned(roots) => roots,
                Cow::Borrowed(_) => Vec::new(),
            };
            let mut vertices = String::new();
            for root in &roots {
                for p in &root.input.outline {
                    let _ = write!(vertices, "{},{};", p[0], p[1]);
                }
                vertices.push('|');
            }
            for (k, (name, profile)) in BOX_PROFILES.iter().enumerate() {
                let cut = split_road_block(block, profile);
                parcels[k] += cut.len();
                for p in cut.iter().filter(|p| !inside_land(&land, &p.polygon)) {
                    outside[k] += 1;
                    eprintln!(
                        "F1_REACH_OUTSIDE {set} block {index} {name}: {:.1} mm2 outside, parcel {:?}, roots {vertices}, land {land:?}",
                        slab_check::area_outside(&land, &p.polygon),
                        p.polygon
                    );
                }
                let _ = writeln!(
                    text,
                    "{set}\t{index}\t{name}\t{:016x}\t{:016x}\t{}\t{vertices}",
                    block.input.key,
                    block_hash(&cut),
                    cut.len()
                );
            }
        }
        eprintln!("F1_REACH {set}: parcels {parcels:?}, outside the block's land {outside:?}");
    }
    if let Ok(path) = std::env::var("PARCEL_REACH_RECORD") {
        std::fs::write(&path, &text).expect("the record written");
    }
    let Ok(path) = std::env::var("PARCEL_REACH_BEFORE") else {
        return;
    };
    let before = std::fs::read_to_string(&path).expect("the record before");
    let (mut same, mut moved) = (0, 0);
    for (old, new) in before.lines().zip(text.lines()) {
        let (o, n): (Vec<&str>, Vec<&str>) = (old.split('\t').collect(), new.split('\t').collect());
        assert_eq!(o[..4], n[..4], "the same blocks in the same order");
        if o[4] == n[4] {
            same += 1;
            continue;
        }
        moved += 1;
        let points = |s: &str| -> Vec<Vec<Point>> {
            (s.split('|').filter(|r| !r.is_empty()))
                .map(|r| {
                    (r.split(';').filter(|p| !p.is_empty()))
                        .map(|p| {
                            let (x, y) = p.split_once(',').unwrap();
                            [x.parse().unwrap(), y.parse().unwrap()]
                        })
                        .collect()
                })
                .collect()
        };
        let (a, b) = (points(o[6]), points(n[6]));
        let shift = if a.len() == b.len() && a.iter().zip(&b).all(|(x, y)| x.len() == y.len()) {
            let d = (a.iter().flatten().zip(b.iter().flatten()))
                .map(|(p, q)| (((p[0] - q[0]).pow(2) + (p[1] - q[1]).pow(2)) as f64).sqrt())
                .fold(0.0f64, f64::max);
            format!("greatest root vertex shift {d:.2} mm")
        } else {
            "the roots' vertex counts differ".to_string()
        };
        eprintln!(
            "F1_REACH_MOVED {} block {} {} key {}: parcels {} -> {}, {shift}",
            n[0], n[1], n[2], n[3], o[5], n[5]
        );
    }
    eprintln!("F1_REACH_COMPARED same {same}, moved {moved}");
}
