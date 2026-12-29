// SPDX-License-Identifier: GPL-3.0-or-later

//! Exact household-quote prefixes across matching live funding inputs and closure attempts.

use super::super::customers::{ConsumerMarket, DirectConsumerQuoteKey};
use super::*;
use crate::simulation::buildings::allocator::BuildingEntranceKey;
use std::collections::HashMap;

/// Inputs remain immutable for all closure attempts in one census. Cross-census reuse first
/// compares household accounts/access, then every seller's entrance, price and output request.
pub(super) struct Census<'a> {
    allocator: &'a BuildingAllocator,
    catalog: &'a RuntimeEconomyCatalog,
    fiscal: &'a CityFiscalPolicy,
    network: &'a TransitNetwork,
    graph: &'a RegionGraph,
}

impl<'a> Census<'a> {
    /// Binds one refresh's authoritative inputs; this contains no owned simulation state.
    pub(super) fn new(
        allocator: &'a BuildingAllocator,
        catalog: &'a RuntimeEconomyCatalog,
        fiscal: &'a CityFiscalPolicy,
        network: &'a TransitNetwork,
        graph: &'a RegionGraph,
    ) -> Self {
        Self {
            allocator,
            catalog,
            fiscal,
            network,
            graph,
        }
    }

    fn reset(&self, customers: &mut ConsumerMarket) {
        customers.reset_claims();
    }

    // One owner's claim of `asked` units per output port in `round`'s rings; `units` gets
    // what it claimed (-1 for a port households do not consume).
    fn quote(
        &self,
        owner: usize,
        round: ClaimRound,
        asked: &[f64],
        customers: &mut ConsumerMarket,
        units: &mut [f64],
    ) {
        let building = &self.allocator.buildings[owner];
        // Recorded owners were checked before quotation; the census catalog cannot change.
        let profile = self
            .catalog
            .profile_by_runtime_id(building.economy_profile_runtime_id)
            .unwrap();
        reserve_consumer_outputs(
            customers,
            units,
            asked,
            round.rings,
            owner,
            profile,
            self.fiscal,
            self.allocator,
            self.network,
            self.graph,
        );
    }
}

/// Which round of the census's household claims a quote belongs to (`ECON-22`): its pass,
/// the chunk rings it scans and whether it tops up a claim the owner already holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ClaimRound {
    /// The claim pass, `u8::MAX` outside the household-claims step.
    pub(super) pass: u8,
    /// First and last chunk ring; `None` is no cap.
    pub(super) rings: (u32, Option<u32>),
    /// Whether the owner keeps its accepted claim and asks only for the missing units.
    pub(super) top_up: bool,
}

impl ClaimRound {
    /// A whole claim with no ring cap, as the staffing sweeps quote a store.
    pub(super) const WHOLE: Self = Self {
        pass: u8::MAX,
        rings: (0, None),
        top_up: false,
    };
}

#[derive(Clone, Copy)]
struct Quote {
    owner: usize,
    round: ClaimRound,
    first: usize,
    ports: usize,
    accepted: bool,
    gross_price: u32,
    entrance: Option<BuildingEntranceKey>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct OutputRequest {
    resource: u16,
    units: u32,
}

/// Retains the preceding closure attempt's exact request/outcome sequence. An unchanged
/// prefix reads cached quantities without resetting budgets, searching routes or mutating
/// receipt trees. The first changed request or decision reconstructs its accepted prefix
/// through ordinary quotation, then records the rest normally. No hashes or tolerances.
#[derive(Clone, Default)]
pub(super) struct HouseholdQuotes {
    quotes: Vec<Quote>,
    units: Vec<f64>,
    // The units each quote asked for per port, beside `units` (`ECON-22`: a top-up asks for
    // the missing units only).
    asked: Vec<f64>,
    requests: Vec<OutputRequest>,
    scratch: Vec<f64>,
    ask: Vec<f64>,
    cursor: usize,
    replaying: bool,
    pending: bool,
    /// Test oracle that runs ordinary budget reset and quotation for every attempt.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) disabled: bool,
    /// Requests replayed without touching the retained customer book in this census.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) reused: usize,
    /// Prefix reconstructions caused by a changed request or acceptance decision.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) rebuilt: usize,
    /// Quoted prefixes reused specifically from the preceding census's final book.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) census_reused: usize,
    // Exact request keys need comparison once across censuses, not on immutable retries.
    previous_census: bool,
    // Rejected direct-only single-output questions share a result while accounts are unchanged.
    // Keys are immutable within a census; revisions replace values without growing storage.
    rejected: HashMap<DirectConsumerQuoteKey, (u64, f64)>,
    pending_key: Option<(DirectConsumerQuoteKey, u64)>,
    pending_direct: bool,
    pending_rejected_replay: bool,
    /// Cross-owner rejected queries reused in this census.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) rejected_reused: usize,
    /// Reused rejected queries subsequently reserved normally before acceptance.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) rejected_accepted: usize,
}

impl HouseholdQuotes {
    /// Prepares at most `claim_passes + 2` requests per consumer firm: one per household
    /// claim pass (`ECON-22`), current local staff and local expansion. O(passes x (consumer
    /// firms + their output ports)) storage; the rejected-question table clears once per census.
    pub(super) fn prepare(
        &mut self,
        firms: usize,
        ports: usize,
        maximum_ports: usize,
        claim_passes: usize,
        retained: bool,
    ) {
        let requests = claim_passes + 2;
        self.rejected.clear();
        // At most one rejected question per quote, and the rings are in its key.
        self.rejected.reserve(requests * firms);
        self.pending_key = None;
        self.pending_direct = false;
        self.pending_rejected_replay = false;
        if !retained {
            self.quotes.clear();
            self.units.clear();
            self.asked.clear();
            self.requests.clear();
        }
        self.quotes
            .reserve((requests * firms).saturating_sub(self.quotes.len()));
        self.units
            .reserve((requests * ports).saturating_sub(self.units.len()));
        self.asked
            .reserve((requests * ports).saturating_sub(self.asked.len()));
        self.requests
            .reserve((requests * ports).saturating_sub(self.requests.len()));
        self.scratch.resize(maximum_ports, -1.0);
        self.ask.resize(maximum_ports, -1.0);
        self.cursor = 0;
        self.replaying = retained;
        self.previous_census = retained;
        self.pending = false;
        #[cfg(any(test, feature = "test-support"))]
        {
            self.rejected_reused = 0;
            self.rejected_accepted = 0;
            self.reused = 0;
            self.rebuilt = 0;
            self.census_reused = 0;
        }
    }

    /// Drops the recorded quote sequence after the customer book was reset, so no later
    /// preparation replays it against a book that no longer holds its claims (`SIM-02-K`: a
    /// census restarted between the consumer-market refresh and setup). O(1), keeps storage.
    pub(super) fn forget(&mut self) {
        debug_assert!(!self.pending);
        self.quotes.clear();
        self.units.clear();
        self.asked.clear();
        self.requests.clear();
    }

    /// Starts an exact retry in O(1), retaining the preceding accepted household book.
    pub(super) fn restart(&mut self, customers: &mut ConsumerMarket, census: &Census<'_>) {
        debug_assert!(!self.pending);
        self.cursor = 0;
        self.replaying = true;
        self.previous_census = false;
        #[cfg(any(test, feature = "test-support"))]
        if self.disabled {
            self.quotes.clear();
            self.units.clear();
            self.asked.clear();
            self.requests.clear();
            self.replaying = false;
            census.reset(customers);
        }
        // Only test builds can request an uncached oracle; production retries retain it.
        let _ = (customers, census);
    }

    /// Stages one immutable owner's household quote in `round`: its full output, or with
    /// `held` (a top-up, `ECON-22`) the output less the units it holds; `units` gets what this
    /// quote claimed. Stable prefixes cost O(output ports); a changed request uses the
    /// ordinary exact route/account query.
    pub(super) fn reserve(
        &mut self,
        owner: usize,
        round: ClaimRound,
        held: Option<&[f64]>,
        customers: &mut ConsumerMarket,
        units: &mut [f64],
        census: &Census<'_>,
    ) {
        debug_assert_eq!(round.top_up, held.is_some());
        debug_assert!(!self.pending);
        self.pending_key = None;
        self.pending_direct = false;
        self.pending_rejected_replay = false;
        let building = &census.allocator.buildings[owner];
        let profile = census
            .catalog
            .profile_by_runtime_id(building.economy_profile_runtime_id)
            .unwrap();
        let area = output_area_scale_for_building(building, profile);
        let gross_price =
            (profile.unit_price_currency * (1.0 + census.fiscal.household_vat_rate)).to_bits();
        let entrance = census
            .allocator
            .entrances
            .get(owner)
            .map(BuildingEntranceKey::new);
        let requests = || {
            profile.outputs.iter().map(|output| OutputRequest {
                resource: output.resource_runtime_id,
                units: (profile.net_output_units_per_day(output) * area).to_bits(),
            })
        };
        let ask = &mut self.ask[..units.len()];
        for ((ask, output), port) in ask.iter_mut().zip(&profile.outputs).zip(0..) {
            let full = f64::from(profile.net_output_units_per_day(output) * area);
            *ask = held.map_or(full, |held| (full - held[port].max(0.0)).max(0.0));
        }
        if self.replaying
            && !self.quotes.get(self.cursor).is_some_and(|quote| {
                quote.owner == owner
                    && quote.round == round
                    && (!self.previous_census
                        || (quote.ports == units.len()
                            && quote.gross_price == gross_price
                            && quote.entrance == entrance
                            && requests()
                                .eq(self.requests[quote.first..quote.first + quote.ports]
                                    .iter()
                                    .copied())))
            })
        {
            self.rebuild_prefix(customers, census);
            self.truncate_prefix();
        }
        if self.replaying {
            let quote = self.quotes[self.cursor];
            units.copy_from_slice(&self.units[quote.first..quote.first + quote.ports]);
            #[cfg(any(test, feature = "test-support"))]
            {
                self.reused += 1;
                self.census_reused += usize::from(self.previous_census);
            }
        } else {
            #[cfg(any(test, feature = "test-support"))]
            let reuse_enabled = !self.disabled;
            #[cfg(not(any(test, feature = "test-support")))]
            let reuse_enabled = true;
            if reuse_enabled && profile.outputs.len() == 1 {
                let output = &profile.outputs[0];
                self.pending_key = census.allocator.entrances.get(owner).and_then(|entrance| {
                    customers
                        .direct_quote_key(
                            entrance,
                            output.resource_runtime_id,
                            self.ask[0],
                            f32::from_bits(gross_price),
                            round.rings,
                            census.network,
                            census.graph,
                        )
                        .map(|key| (key, customers.quote_revision()))
                });
            }
            if let Some((key, revision)) = self.pending_key
                && let Some(&(saved_revision, value)) = self.rejected.get(&key)
                && revision == saved_revision
            {
                units[0] = value;
                self.pending_rejected_replay = true;
                #[cfg(any(test, feature = "test-support"))]
                {
                    self.rejected_reused += 1;
                }
            } else {
                census.quote(owner, round, &self.ask[..units.len()], customers, units);
                self.pending_direct =
                    self.pending_key.is_some() && customers.last_claim_was_direct();
            }
            assert!(
                self.quotes.len() < self.quotes.capacity()
                    && self.units.len() + units.len() <= self.units.capacity()
                    && self.asked.len() + units.len() <= self.asked.capacity()
                    && self.requests.len() + units.len() <= self.requests.capacity(),
                "household quote replay requires census preparation"
            );
            self.quotes.push(Quote {
                owner,
                round,
                first: self.units.len(),
                ports: units.len(),
                accepted: false,
                gross_price,
                entrance,
            });
            self.units.extend_from_slice(units);
            self.asked.extend_from_slice(&self.ask[..units.len()]);
            self.requests.extend(requests());
        }
        self.pending = true;
    }

    /// Confirms the financing decision. A changed outcome first restores the exact preceding
    /// budget state and restages this request, so acceptance/rejection keeps normal rollback.
    pub(super) fn finish(
        &mut self,
        accepted: bool,
        customers: &mut ConsumerMarket,
        census: &Census<'_>,
    ) {
        debug_assert!(self.pending);
        let quote = self.quotes[self.cursor];
        if self.replaying && quote.accepted != accepted {
            self.rebuild_prefix(customers, census);
            census.quote(
                quote.owner,
                quote.round,
                &self.asked[quote.first..quote.first + quote.ports],
                customers,
                &mut self.scratch[..quote.ports],
            );
            debug_assert_eq!(
                &self.scratch[..quote.ports],
                &self.units[quote.first..quote.first + quote.ports]
            );
            self.quotes.truncate(self.cursor + 1);
            self.units.truncate(quote.first + quote.ports);
            self.asked.truncate(quote.first + quote.ports);
            self.requests.truncate(quote.first + quote.ports);
        }
        if !self.replaying {
            if accepted {
                if self.pending_rejected_replay {
                    // A scalar proof has no receipts. Materialize them in the original
                    // family order before publishing this owner's accepted purchases.
                    census.quote(
                        quote.owner,
                        quote.round,
                        &self.asked[quote.first..quote.first + quote.ports],
                        customers,
                        &mut self.scratch[..quote.ports],
                    );
                    debug_assert_eq!(
                        &self.scratch[..quote.ports],
                        &self.units[quote.first..quote.first + quote.ports]
                    );
                    #[cfg(any(test, feature = "test-support"))]
                    {
                        self.rejected_accepted += 1;
                    }
                }
                accept(customers, quote);
            } else if !self.pending_rejected_replay {
                customers.reject();
                if self.pending_direct
                    && let Some((key, revision)) = self.pending_key
                    && revision == customers.quote_revision()
                {
                    assert!(
                        self.rejected.len() < self.rejected.capacity()
                            || self.rejected.contains_key(&key),
                        "rejected household quotes require census preparation"
                    );
                    self.rejected
                        .insert(key, (revision, self.units[quote.first]));
                }
            }
            self.quotes[self.cursor].accepted = accepted;
        }
        self.cursor += 1;
        self.pending = false;
    }

    /// Removes any skipped trailing requests before the customer book can be published.
    pub(super) fn finish_pass(&mut self, customers: &mut ConsumerMarket, census: &Census<'_>) {
        debug_assert!(!self.pending);
        if self.replaying && self.cursor != self.quotes.len() {
            self.rebuild_prefix(customers, census);
            self.truncate_prefix();
        }
        debug_assert_eq!(self.cursor, self.quotes.len());
    }

    fn rebuild_prefix(&mut self, customers: &mut ConsumerMarket, census: &Census<'_>) {
        census.reset(customers);
        for quote in &self.quotes[..self.cursor] {
            if !quote.accepted {
                continue;
            }
            census.quote(
                quote.owner,
                quote.round,
                &self.asked[quote.first..quote.first + quote.ports],
                customers,
                &mut self.scratch[..quote.ports],
            );
            debug_assert_eq!(
                &self.scratch[..quote.ports],
                &self.units[quote.first..quote.first + quote.ports]
            );
            accept(customers, *quote);
        }
        self.replaying = false;
        #[cfg(any(test, feature = "test-support"))]
        {
            self.rebuilt += 1;
        }
    }

    fn truncate_prefix(&mut self) {
        let end = self
            .quotes
            .get(self.cursor)
            .map_or(self.units.len(), |quote| quote.first);
        self.quotes.truncate(self.cursor);
        self.units.truncate(end);
        self.asked.truncate(end);
        self.requests.truncate(end);
    }
}

// Commits a staged quote: a top-up joins the owner's held claim, a whole claim replaces it.
// Both tag the staged claims with the quote's pass first (`ECON-36`).
fn accept(customers: &mut ConsumerMarket, quote: Quote) {
    customers.tag_census_claims(quote.round.pass);
    if quote.round.top_up {
        customers.accept_adding_for(quote.owner);
    } else {
        customers.accept_growing_for(quote.owner);
    }
}
