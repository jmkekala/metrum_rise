// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `reach` that other test modules use too.

use crate::simulation::parcels::{slab_check, split_block};
use crate::simulation::parcels::blocks::{BlockLand, RoadBlock, RoadBlocks};
#[cfg(test)]
use crate::simulation::parcels::blocks::lattice;
use crate::simulation::parcels::blocks::reach::{ReachCounters, roots_of, split_input};
use crate::simulation::parcels::blocks::tests::closed_blocks;
use crate::simulation::parcels::blocks::tests::split_fixtures::BOX_PROFILES;
use crate::simulation::parcels::check::check_parcels;
use crate::simulation::parcels::fixtures::RECORDED_INDUSTRY;
use crate::simulation::parcels::geom::{inside_land, is_simple, polygons_overlap, twice_area};
use crate::simulation::parcels::hash::block_hash;
use crate::simulation::parcels::types::{Block, BlockInput, EdgeKind, Parcel, Point, StreetSide};
#[cfg(test)]
use crate::simulation::parcels::types::BuiltParcel;
use std::borrow::Cow;

// The building depth the reach rule's tests give a thin hole to the root with: industry's, the
// box split's deepest rectangle in force (round S1, fix E).
pub(super) const THIN: i64 = RECORDED_INDUSTRY.rect_depth;

// The distance in millimetres from `p` to the segment from `a` to `b`.
fn distance(p: Point, a: Point, b: Point) -> f64 {
    let (px, py) = (p[0] as f64, p[1] as f64);
    let (ax, ay, dx, dy) = (
        a[0] as f64,
        a[1] as f64,
        (b[0] - a[0]) as f64,
        (b[1] - a[1]) as f64,
    );
    let l2 = dx * dx + dy * dy;
    let t = if l2 == 0.0 {
        0.0
    } else {
        (((px - ax) * dx + (py - ay) * dy) / l2).clamp(0.0, 1.0)
    };
    (px - ax - t * dx).hypot(py - ay - t * dy)
}

// How far `p` (in the block's frame) lies from the nearest street edge or curb return of the
// block, in millimetres.
pub(super) fn depth_of(block: &RoadBlock, p: Point) -> f64 {
    let outline = &block.input.outline;
    let n = outline.len();
    (0..n)
        .filter(|&e| block.input.edge_kind[e] != EdgeKind::Land)
        .map(|e| distance(p, outline[e], outline[(e + 1) % n]))
        .fold(f64::MAX, f64::min)
}

// The greatest depth of the vertices of `parcels`, in millimetres.
pub(super) fn deepest(block: &RoadBlock, parcels: &[Parcel]) -> f64 {
    parcels
        .iter()
        .flat_map(|p| p.polygon.iter())
        .map(|&v| depth_of(block, v))
        .fold(0.0, f64::max)
}

// What every set of roots must satisfy (bar C2-3): each passes the split's own check in its
// normal form and its exact test of a simple polygon, lies inside its block, has a street edge
// and its block's origin; no two overlap; their keys are distinct and none is the block's.
pub(super) fn check_roots(block: &RoadBlock, roots: &[RoadBlock]) {
    let mut keys: Vec<u64> = roots.iter().map(|r| r.input.key).collect();
    keys.push(block.input.key);
    keys.sort_unstable();
    keys.dedup();
    assert_eq!(keys.len(), roots.len() + 1, "distinct keys");
    for (index, root) in roots.iter().enumerate() {
        let normal = Block::new(&root.input).expect("the split accepts the root");
        assert_eq!(normal.outline(), &root.input.outline[..], "normal form");
        assert!(is_simple(&root.input.outline) && twice_area(&root.input.outline) > 0);
        assert!(root.input.edge_kind.contains(&EdgeKind::Street));
        assert_eq!((root.land, root.origin), (BlockLand::Closed, block.origin));
        assert!(
            inside_land(&block.input.outline, &root.input.outline),
            "the root lies in its block"
        );
        for other in &roots[index + 1..] {
            assert!(!polygons_overlap(&root.input.outline, &other.input.outline));
        }
    }
    // every end of a side of the block ends a side of exactly one root, with its own key; a
    // side that a root's hole cut parts ends at the cut in two roots, with keys of the cut
    for side in &block.input.sides {
        let starts = (roots.iter().flat_map(|r| &r.input.sides))
            .filter(|s| (s.start_key, s.dead_end) == (side.start_key, side.dead_end))
            .count();
        let ends = (roots.iter().flat_map(|r| &r.input.sides))
            .filter(|s| (s.end_key, s.dead_end) == (side.end_key, side.dead_end))
            .count();
        // a closed side has no end: a cut parts it at both of its new ends
        if side.start_key != side.end_key {
            assert_eq!((starts, ends), (1, 1));
        }
    }
}

// The best of five runs of `run`, in microseconds.
pub(super) fn best_us(mut run: impl FnMut()) -> f64 {
    (0..5)
        .map(|_| {
            let started = std::time::Instant::now();
            run();
            started.elapsed().as_secs_f64() * 1e6
        })
        .fold(f64::MAX, f64::min)
}

/// The reach rule's record on a list of blocks (bars C2-2 and C2-6): how many closed blocks the
/// early exit gave whole, the overlay found whole and the rule trimmed, the roots; per box
/// profile the parcels and the greatest depth before (every block whole) and after, the faults
/// of both checks on every block the split is given, and blocks given whole whose parcels
/// differ from before; the roots' cost on one thread. Prints one `PARCEL06_REACH` line and
/// returns the count of faults.
pub fn record_reach(name: &str, blocks: &RoadBlocks) -> usize {
    let closed = closed_blocks(blocks);
    let mut counters = ReachCounters::default();
    let mut vertices = 0;
    for block in &closed {
        if let Some(roots) = roots_of(block, THIN, &mut counters) {
            check_roots(block, &roots);
            vertices += block.input.outline.len();
        }
    }
    let all_us = best_us(|| {
        for block in &closed {
            std::hint::black_box(roots_of(block, THIN, &mut ReachCounters::default()));
        }
    });
    let trimmed: Vec<&&RoadBlock> = (closed.iter())
        .filter(|b| matches!(split_input(b, &RECORDED_INDUSTRY), Cow::Owned(_)))
        .collect();
    let trimmed_us = best_us(|| {
        for block in &trimmed {
            std::hint::black_box(roots_of(block, THIN, &mut ReachCounters::default()));
        }
    });
    let mut faults = 0;
    let mut profiles = serde_json::Map::new();
    for (profile_name, profile) in BOX_PROFILES {
        let (mut before, mut after, mut changed) = (0, 0, 0);
        let (mut deep_before, mut deep_after) = (0.0f64, 0.0f64);
        for block in &blocks.blocks {
            let whole = split_block(&Block::new(&block.input).unwrap(), &profile);
            let mut cut = Vec::new();
            let given = split_input(block, &profile);
            for input in given.iter() {
                let b = Block::new(&input.input).unwrap();
                let parcels = split_block(&b, &profile);
                let v = check_parcels(&b, &profile, &parcels);
                let s =
                    slab_check::check_block(b.outline(), parcels.iter().map(|p| &p.polygon[..]));
                if v.total() + s.overlapping_pairs + s.outside + s.invalid > 0 {
                    faults += 1;
                    eprintln!(
                        "PARCEL06_REACH_FAULT {name} {profile_name} key {:016x}: {v:?} {s:?}",
                        input.input.key
                    );
                }
                cut.extend(parcels);
            }
            if matches!(given, Cow::Borrowed(_)) && block_hash(&cut) != block_hash(&whole) {
                changed += 1;
            }
            if block.land == BlockLand::Closed {
                deep_before = deep_before.max(deepest(block, &whole));
                deep_after = deep_after.max(deepest(block, &cut));
            }
            before += whole.len();
            after += cut.len();
        }
        profiles.insert(
            profile_name.to_string(),
            serde_json::json!({
                "parcels_before": before,
                "parcels_after": after,
                "closed_deepest_m_before": deep_before / 1e3,
                "closed_deepest_m_after": deep_after / 1e3,
                "given_whole_with_other_parcels": changed,
            }),
        );
    }
    eprintln!(
        "PARCEL06_REACH {}",
        serde_json::json!({
            "name": name,
            "blocks": blocks.blocks.len(),
            "closed": closed.len(),
            "early_exits": counters.early_exits,
            "whole_by_overlay": counters.whole,
            "trimmed": counters.trimmed,
            "roots": counters.roots,
            "failed": counters.failed,
            "overlays": counters.overlays,
            "trimmed_blocks_vertices": vertices,
            "roots_of_every_closed_block_us": all_us,
            "roots_of_the_trimmed_blocks_us": trimmed_us,
            "faults": faults,
            "profiles": profiles,
        })
    );
    faults
}

#[cfg(test)]
// A built parcel as a rectangle of world metres, in the block's frame.
pub(super) fn built(block: &RoadBlock, x0: f64, z0: f64, x1: f64, z1: f64) -> BuiltParcel {
    let at = |x: f64, z: f64| [lattice(x) - block.origin[0], lattice(z) - block.origin[1]];
    BuiltParcel {
        polygon: vec![at(x0, z0), at(x1, z0), at(x1, z1), at(x0, z1)],
    }
}

/// A block of the split as a closed block of the block maker at the origin: the test blocks.
pub fn closed_at_origin(block: &Block) -> RoadBlock {
    RoadBlock {
        land: BlockLand::Closed,
        origin: [0, 0],
        input: input_of(block),
    }
}

/// The input a normalised block was made from, in its normal form.
fn input_of(block: &Block) -> BlockInput {
    BlockInput {
        corners: Vec::new(),
        key: block.key(),
        outline: block.outline().to_vec(),
        edge_kind: block.edge_kinds().to_vec(),
        edge_side: block.edge_sides().to_vec(),
        sides: (block.sides().iter())
            .map(|s| StreetSide {
                start_key: s.start_key,
                end_key: s.end_key,
                dead_end: s.dead_end,
                rim: s.rim,
            })
            .collect(),
        built: block.built().to_vec(),
    }
}
