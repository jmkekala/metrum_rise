// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `box_split::tests` that other test modules use too.

use crate::simulation::parcels::slab_check;
use crate::simulation::parcels::check::check_parcels;
use crate::simulation::parcels::fixtures::{RawBlock, TestBlock, TestProfile};
use crate::simulation::parcels::generate::{
    Rng, built_still_inside, edit_block, generated_block, pick_built,
};
use crate::simulation::parcels::types::{Block, BuiltParcel, Parcel, Profile};
use rayon::prelude::*;
use std::fmt::Write;

/// The three box-split profiles the prototype's results are recorded for.
pub(crate) const BOX_PROFILES: [TestProfile; 3] =
    [TestProfile::City, TestProfile::Industry, TestProfile::Shops];

// A result as both checks and the hash read it: the free parcels, then the built ones.
pub(crate) fn with_built(mut free: Vec<Parcel>, built: &[BuiltParcel]) -> Vec<Parcel> {
    free.extend(built.iter().map(Parcel::built));
    free
}

// Both checks on one result; a fault is described in the returned text.
pub(crate) fn both_checks(
    block: &Block,
    profile: &Profile,
    parcels: &[Parcel],
) -> Result<(), String> {
    let v = check_parcels(block, profile, parcels);
    if v.total() != 0 {
        return Err(format!("the checker: {v:?}"));
    }
    let s = slab_check::check_block(block.outline(), parcels.iter().map(|p| &p.polygon[..]));
    if !s.is_clean() {
        return Err(format!("the separate check: {s:?}"));
    }
    Ok(())
}

/// The three built cases of a test block, in the order of the stored columns.
pub(crate) const BUILT_CASES: [&str; 3] = ["kept", "moved", "unstreeted"];

/// Seed of the draw that picks the built third; the profile's column number is added.
pub(crate) const BUILT_SEED: u64 = 0xB017;

/// Seed of the draws that pick the edits; the edit's number is added.
pub(crate) const EDIT_SEED: u64 = 0xED17;

/// How many draws are tried for an edit of the wanted kind before the case is left out.
pub(crate) const EDIT_DRAWS: u64 = 64;

pub(crate) struct BuiltCase {
    // the block's outline, kinds and labels after the edit (or as stored, for "kept")
    pub raw: RawBlock,
    // the built parcels that are still inside the land
    pub built: Vec<BuiltParcel>,
}

// The built cases of test block number `index` for one profile, from its free parcels:
//
// - "kept": a third of the parcels built (the generator's draw), nothing else changed;
// - "moved": the same built parcels, and the first edit of the generator's stream that moves
//   an outline vertex;
// - "unstreeted": the same, and the first edit that turns a street edge into no street.
//
// After an edit the built parcels the edit cuts into are dropped, as the game would refuse
// such an edit. A case whose edit does not come up in 64 draws is `None` (a block without a
// street edge has no "unstreeted" case).
pub(crate) fn built_cases(
    index: usize,
    tb: &TestBlock,
    tp: TestProfile,
    free: &[Parcel],
) -> [Option<BuiltCase>; 3] {
    let mut r = Rng::for_case(BUILT_SEED + tp as u64, index as u64);
    let built = pick_built(&mut r, free);
    let edited = |kind: u64| {
        (0..EDIT_DRAWS).find_map(|draw| {
            let mut r = Rng::for_case(EDIT_SEED + kind, index as u64 * EDIT_DRAWS + draw);
            let raw = edit_block(&mut r, &tb.raw);
            let wanted = if kind == 0 {
                raw.outline != tb.raw.outline
            } else {
                raw.kinds != tb.raw.kinds
            };
            wanted.then(|| BuiltCase {
                built: built_still_inside(&raw, built.clone()),
                raw,
            })
        })
    };
    [
        Some(BuiltCase {
            raw: tb.raw.clone(),
            built: built.clone(),
        }),
        edited(0),
        edited(1),
    ]
}

/// The prototype's result on one built case: free parcels, the hash of the free parcels
/// followed by the built ones, and how many built parcels the case carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BuiltExpected {
    pub parcels: u32,
    pub hash: u64,
    pub built: u32,
}

// One case for the prototype, as one line: number, name, profile, case, then "outline" with
// x y kind label per vertex and one "built" list per built parcel. A scratch tool turns such
// lines into the prototype's fixtures.
pub(crate) fn write_case(
    text: &mut String,
    head: std::fmt::Arguments,
    raw: &RawBlock,
    built: &[BuiltParcel],
) {
    use std::fmt::Write;
    let _ = write!(text, "{head} outline");
    for i in 0..raw.outline.len() {
        let p = raw.outline[i];
        let _ = write!(
            text,
            " {} {} {} {}",
            p[0], p[1], raw.kinds[i] as u8, raw.labels[i]
        );
    }
    for b in built {
        text.push_str(" built");
        for p in &b.polygon {
            let _ = write!(text, " {} {}", p[0], p[1]);
        }
    }
    text.push('\n');
}

// One generated case, as the prototype ran it: the block cut free; a third of the parcels
// built; an edit; the built parcels the edit cuts into dropped; and a second cut when anything
// is built or the edit changed the block. `cut` is called for each cut with the block as
// written, its built parcels and the cut's letter (`a` free, `b` built and edited), and returns
// the free parcels. Returns the count of built parcels carried over the edit, or `None` when
// the generator gave the case up.
pub(crate) fn generated_case(
    seed: u64,
    case: u64,
    mut cut: impl FnMut(&RawBlock, &[BuiltParcel], char) -> Vec<Parcel>,
) -> Option<usize> {
    let mut r = Rng::for_case(seed, case);
    let raw = generated_block(&mut r)?;
    let free = cut(&raw, &[], 'a');
    let built = pick_built(&mut r, &free);
    let edited = edit_block(&mut r, &raw);
    let built = built_still_inside(&edited, built);
    if !built.is_empty() || edited.outline != raw.outline || edited.kinds != raw.kinds {
        cut(&edited, &built, 'b');
    }
    Some(built.len())
}

// The same block written from vertex `rot` on, the other way round when `reverse`, with other
// side labels.
pub(crate) fn rewritten(raw: &RawBlock, rot: usize, reverse: bool, salt: i32) -> RawBlock {
    let n = raw.outline.len();
    let mut out = raw.clone();
    for j in 0..n {
        // vertex j of the reversed ring is vertex n - 1 - j; its edge j is edge n - 2 - j
        let (v, e) = if reverse {
            ((2 * n - 1 - j - rot % n) % n, (3 * n - 2 - j - rot % n) % n)
        } else {
            ((j + rot) % n, (j + rot) % n)
        };
        out.outline[j] = raw.outline[v];
        out.kinds[j] = raw.kinds[e];
        out.labels[j] = if raw.labels[e] < 0 {
            -1
        } else {
            raw.labels[e] * 7 + salt
        };
    }
    out
}
