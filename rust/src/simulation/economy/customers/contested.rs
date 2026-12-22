// SPDX-License-Identifier: GPL-3.0-or-later

//! What contest rounds took from census receipts in the open planning pass (`ECON-36`).
//!
//! A contested claim moves part of an account's census-held funds to another store, while the
//! receipt that held them still names its whole quantity. This ledger keeps the moved part, so
//! that a later release of such a receipt in the same pass gives back only the rest. It is empty
//! outside a pass and in every pass without a contest.

use super::Funds;
use std::collections::HashMap;

/// The funds moved off each contested account this pass, with an undo log whose marks follow the
/// quote and the revalidation around it. Storage is reused between passes.
#[derive(Clone, Debug, Default)]
pub(super) struct Contested {
    // Looked up by account only, never iterated: its order reaches no result.
    moved: HashMap<usize, Funds, foldhash::fast::FixedState>,
    // Each change's account and the funds it replaced, oldest first.
    log: Vec<(usize, Funds)>,
    // The log's length at the open quote's start and at the open revalidation's start.
    quote: usize,
    revalidation: usize,
}

impl Contested {
    /// The funds contests moved off account `slot` this pass, less what releases have already
    /// withheld for them. Amortized O(1); no lookup in a pass without a contest.
    pub(super) fn get(&self, slot: usize) -> Funds {
        if self.moved.is_empty() {
            return Funds::default();
        }
        self.moved.get(&slot).copied().unwrap_or_default()
    }

    /// Replaces account `slot`'s moved funds. Amortized O(1).
    pub(super) fn set(&mut self, slot: usize, funds: Funds) {
        self.log.push((slot, self.get(slot)));
        self.moved.insert(slot, funds);
    }

    /// Whether no contest has moved funds this pass.
    pub(super) fn is_empty(&self) -> bool {
        self.moved.is_empty()
    }

    /// Keeps the open quote's changes.
    pub(super) fn accept_quote(&mut self) {
        self.quote = self.log.len();
    }

    /// Undoes the open quote's changes, in O(changes).
    pub(super) fn reject_quote(&mut self) {
        self.undo(self.quote);
    }

    /// Marks the start of an enclosing operation.
    pub(super) fn begin_revalidation(&mut self) {
        self.revalidation = self.log.len();
    }

    /// Undoes every change since [`Self::begin_revalidation`], in O(changes).
    pub(super) fn reject_revalidation(&mut self) {
        self.undo(self.revalidation);
        self.quote = self.revalidation;
    }

    /// Forgets the pass's contests, whose accounts the caller restores or rewrites.
    pub(super) fn clear(&mut self) {
        self.moved.clear();
        self.log.clear();
        self.quote = 0;
        self.revalidation = 0;
    }

    fn undo(&mut self, mark: usize) {
        for (slot, funds) in self.log.drain(mark..).rev() {
            self.moved.insert(slot, funds);
        }
    }
}
