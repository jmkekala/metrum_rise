// SPDX-License-Identifier: GPL-3.0-or-later

//! The census's household claims in rounds of rising ring (`ECON-22`): the ring cap of each
//! pass, each store's stage between passes, and the financing a refused top-up restores.
//!
//! Pass `p` caps the chunk rings a store claims from at 0, 1, 2, then doubling, while the cap
//! is below the household indices' extent; one last pass has no cap. A store with no
//! accepted claim claims its whole output from ring 0 to the cap; a store holding a partial
//! claim keeps it and claims only the missing units from the rings past the cap of its last
//! accepted claim (from ring 0 in the pass with no cap). A store is done once it is full,
//! or once financing refused a claim at full output. Nothing here is saved: a census in
//! progress is recomputed whole on load.

use super::import_memo::ImportMemo;
use super::import_plan::Row;

// Stage bytes: no accepted claim, done, and from `HELD` on a partial claim last accepted in
// pass `byte - HELD`.
const OPEN: u8 = 0;
const DONE: u8 = 1;
const HELD: u8 = 2;

/// A store's stage between claim passes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stage {
    /// No accepted claim: the next pass claims the whole output.
    Open,
    /// Full, refused at full output, or not a consumer store: no more passes.
    Done,
    /// A partial claim, last accepted in this pass.
    Held(usize),
}

// The cap of capped pass `pass`: 0, 1, 2, 4, 8, ...
fn cap_value(pass: usize) -> u32 {
    if pass < 2 {
        pass as u32
    } else {
        1_u32.checked_shl(pass as u32 - 1).unwrap_or(u32::MAX)
    }
}

/// The number of claim passes for a household index `extent` chunks wide: the caps below
/// the extent, then one with none. At most log2(extent) + 3. O(log extent).
pub(super) fn passes(extent: u32) -> usize {
    (0..).take_while(|&pass| cap_value(pass) < extent).count() + 1
}

/// The first and last chunk ring of a claim in `pass` of `passes` by a store at `stage`
/// (`None`: no cap).
pub(super) fn rings(pass: usize, passes: usize, stage: Stage) -> (u32, Option<u32>) {
    let cap = (pass + 1 < passes).then(|| cap_value(pass));
    match (stage, cap) {
        (Stage::Held(last), Some(_)) => (cap_value(last) + 1, cap),
        _ => (0, cap),
    }
}

/// The chunk rings of contest round `round` of a census of `passes` claim passes (`ECON-36`):
/// those a store with no accepted claim claims from in that pass. O(1).
pub(crate) fn contest_rings(round: usize, passes: usize) -> (u32, Option<u32>) {
    rings(round, passes, Stage::Open)
}

/// The financing a store held before a top-up, restored when financing refuses the top-up.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Kept {
    /// Funded workers.
    pub(super) capacity: u32,
    /// Funded activity.
    pub(super) activity: f32,
    /// Financial headroom.
    pub(super) headroom: [f64; 2],
    /// The import-only staffing proof row.
    pub(super) row: Row,
    /// The import-only staffing memo.
    pub(super) memo: ImportMemo,
}

/// Per-census scratch of the claim rounds; storage is kept between censuses.
#[derive(Clone, Default)]
pub(super) struct ClaimRounds {
    stages: Vec<u8>,
    /// A top-up's held units per output port.
    pub(super) held: Vec<f64>,
    /// The import memo's units before a top-up.
    pub(super) memo_units: Vec<f64>,
    /// The import plan's share bits before a top-up.
    pub(super) shares: Vec<u32>,
    /// The financing before the current top-up.
    pub(super) kept: Kept,
}

impl ClaimRounds {
    /// Sizes the per-store scratch for a census: O(maximum output ports).
    pub(super) fn prepare(&mut self, maximum_ports: usize) {
        self.held.resize(maximum_ports, -1.0);
        self.memo_units.resize(maximum_ports, 0.0);
        self.shares.resize(maximum_ports, 0);
    }

    /// Starts the step, in every closure pass: every store open. O(buildings), no
    /// allocation once grown.
    pub(super) fn begin(&mut self, buildings: usize) {
        self.stages.clear();
        self.stages.resize(buildings, OPEN);
    }

    /// The stage of building `index`.
    pub(super) fn stage(&self, index: usize) -> Stage {
        match self.stages[index] {
            OPEN => Stage::Open,
            DONE => Stage::Done,
            byte => Stage::Held(usize::from(byte - HELD)),
        }
    }

    /// Ends building `index`'s passes.
    pub(super) fn set_done(&mut self, index: usize) {
        self.stages[index] = DONE;
    }

    /// Records a partial claim accepted in `pass`.
    pub(super) fn set_held(&mut self, index: usize, pass: usize) {
        self.stages[index] = HELD + u8::try_from(pass).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caps_double_to_the_extent_then_one_pass_has_none() {
        assert_eq!(passes(0), 1);
        assert_eq!(passes(1), 2);
        assert_eq!(passes(3), 4);
        // An 18 km city: 0, 1, 2, 4, 8, 16, 32 and the pass with no cap.
        assert_eq!(passes(36), 8);
        let caps: Vec<_> = (0..8).map(|pass| rings(pass, 8, Stage::Open).1).collect();
        assert_eq!(
            caps,
            [0, 1, 2, 4, 8, 16, 32]
                .map(Some)
                .into_iter()
                .chain([None])
                .collect::<Vec<_>>()
        );
        // A top-up scans past its last accepted cap; with no cap it starts at ring 0.
        assert_eq!(rings(4, 8, Stage::Held(2)), (3, Some(8)));
        assert_eq!(rings(7, 8, Stage::Held(2)), (0, None));
    }
}
