// SPDX-License-Identifier: GPL-3.0-or-later

//! Finite household customer quantities and recurring spending reservations.

use super::definitions::{
    EconomyProfileRuntimeKind, HOME_LEVELS, RuntimeEconomyCatalog, RuntimeEconomyTuning,
};
use super::fiscal::CityFiscalPolicy;
use super::households::{Household, consumer_basket_cost, visit_consumer_budgets_in};
use crate::simulation::buildings::allocator::BuildingAllocator;
use rayon::prelude::*;

pub(crate) mod business;
mod contested;
mod revalidation;
mod routing;
pub(crate) use routing::{ConsumerMarket, DirectConsumerQuoteKey, RefreshInputs, RefreshState};

#[derive(Clone, Copy, Debug)]
struct Category {
    resource: u16,
    units_per_resident: f64,
    // Lowest home class that buys it, and its share of the basket of each home class it is in.
    home_class_min: usize,
    budget_share: [f64; HOME_LEVELS],
}

#[derive(Clone, Copy, Debug, Default)]
struct Funds {
    units: f64,
    gross_spending: f64,
}

#[derive(Clone, Copy, Debug)]
struct Claim {
    slot: usize,
    previous: Funds,
    // The account's census-held funds before the quote (`ECON-36`): a contested claim moves
    // part of them to `funds`, and a rejection restores both.
    previous_held: Funds,
    acquired: Funds,
}

/// A consumer budget walk between census slices (`SIM-02-K`): whether every row so far matched
/// the previous book, the next household not yet written and the walk's running treasury.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct BudgetWalk {
    unchanged: bool,
    next_household: usize,
    treasury: f64,
}

#[derive(Clone, Copy, Debug)]
struct Receipt {
    slot: usize,
    acquired: Funds,
    next: usize,
}

/// Reusable per-family consumer accounts of the daily goods budgets; another family's money
/// never funds a claim, and a family's savings only fill its budget up to its members' whole
/// basket while they last for days ahead (`ECON-73`). Resource categories retain their authored basket spending shares.
#[derive(Clone, Debug, Default)]
pub(crate) struct ConsumerBudgets {
    categories: Vec<Category>,
    previous_categories: Vec<Category>,
    category_by_resource: Vec<usize>,
    // Members, home class and gross spending of each housed family.
    households: Vec<(u16, u8, f64)>,
    funds: Vec<Funds>,
    // Census products per account beside `funds` (`ECON-36`): the claim pass that first
    // claimed the account in the census that wrote the book (`u8::MAX` for a whole claim of
    // the staffing sweeps) and the funds its accepted census claims hold. Only the census's
    // household quote accepts write them; nothing reads them but class masks and the tools.
    tags: Vec<u8>,
    held: Vec<Funds>,
    // The claim pass count of the census that wrote `tags`.
    claim_passes: u8,
    // What the open pass's contest rounds moved off the accounts' census receipts.
    contested: contested::Contested,
    staged: Vec<Claim>,
    staged_slots: Vec<usize>,
    committed: Vec<Receipt>,
    owners: Vec<usize>,
    free_receipt: usize,
    releasing_owner: Option<usize>,
    affordable_residents: f64,
    // Residents of housed families with a wageless adult whose basket these budgets do not pay
    // for: the shopping that adult's wage will fund (`ECON-28`).
    unfunded_wageless_residents: f64,
    revalidation: revalidation::Revalidation,
    #[cfg(any(test, feature = "test-support"))]
    discard_receipt_estimate: bool,
}

// The row of a household without members or a home.
const NO_FAMILY: (u16, u8, f64) = (0, 0, 0.0);

fn same_row(a: (u16, u8, f64), b: (u16, u8, f64)) -> bool {
    (a.0, a.1, a.2.to_bits()) == (b.0, b.1, b.2.to_bits())
}

// Whether a family has an adult whose wage its budget does not count: one without a job, or
// all of them when no wage is counted (hired since the family last counted its wages at its
// hourly phase, or unpaid). Its basket's unfunded part is shopping a wage will fund. O(1).
fn has_wageless_adult(household: &Household) -> bool {
    household.adult_count > household.employed_adults
        || (household.adult_count > 0 && household.gross_daily_wages <= 0.0)
}

impl ConsumerBudgets {
    /// Withdraws the census while retaining reusable allocations for the next refresh.
    pub(crate) fn clear(&mut self) {
        debug_assert!(!self.revalidation.is_active());
        self.households.clear();
        self.funds.clear();
        self.tags.clear();
        self.held.clear();
        self.claim_passes = 0;
        self.contested.clear();
        self.staged.clear();
        self.staged_slots.clear();
        self.committed.clear();
        self.free_receipt = usize::MAX;
        self.owners.clear();
        self.releasing_owner = None;
        self.affordable_residents = 0.0;
        self.unfunded_wageless_residents = 0.0;
    }

    /// Prepares the families' daily budgets in O(households * consumer categories +
    /// authored profile ports). Benefit claims are ordered; independent category accounts
    /// are filled with Rayon. All quote/journal storage is reserved before any claims.
    #[cfg(test)]
    pub(crate) fn reset(
        &mut self,
        households: &[Household],
        allocator: &BuildingAllocator,
        catalog: &RuntimeEconomyCatalog,
        tuning: &RuntimeEconomyTuning,
        policy: &CityFiscalPolicy,
        treasury: f64,
    ) {
        self.prepare_budgets(households, allocator, catalog, tuning, policy, treasury);
        self.reset_claims();
    }

    // Refresh immutable account inputs before deciding whether an accepted book can survive.
    // The existing ordered benefit traversal compares each row, including skipped families.
    #[cfg(test)]
    fn prepare_budgets(
        &mut self,
        households: &[Household],
        allocator: &BuildingAllocator,
        catalog: &RuntimeEconomyCatalog,
        tuning: &RuntimeEconomyTuning,
        policy: &CityFiscalPolicy,
        treasury: f64,
    ) -> bool {
        let mut walk = self.begin_budgets(households.len(), catalog, treasury);
        self.walk_budgets(
            &mut walk,
            households,
            0..households.len(),
            allocator,
            catalog,
            tuning,
            policy,
        );
        self.finish_budgets(&walk)
    }

    // The walk's start: the basket's categories and their comparison with the previous book.
    // O(profile ports). Walking every household range in order, then finishing, prepares the
    // budgets as one walk does (`SIM-02-K`).
    fn begin_budgets(
        &mut self,
        households: usize,
        catalog: &RuntimeEconomyCatalog,
        treasury: f64,
    ) -> BudgetWalk {
        debug_assert!(!self.revalidation.is_active());
        self.previous_categories.clone_from(&self.categories);
        self.categories.clear();
        self.categories.reserve(catalog.resource_count());
        self.category_by_resource
            .resize(catalog.resource_count() + 1, usize::MAX);
        self.category_by_resource.fill(usize::MAX);
        for profile in catalog.all_profiles() {
            if profile.kind != EconomyProfileRuntimeKind::DemandSink {
                continue;
            }
            for input in &profile.inputs {
                let resource = input.resource_runtime_id;
                let slot = &mut self.category_by_resource[resource as usize];
                if *slot == usize::MAX {
                    *slot = self.categories.len();
                    self.categories.push(Category {
                        resource,
                        units_per_resident: 0.0,
                        home_class_min: catalog.home_class_min(resource),
                        budget_share: [0.0; HOME_LEVELS],
                    });
                }
                self.categories[*slot].units_per_resident +=
                    f64::from(profile.consumption_rate_per_resident);
            }
        }
        let net_baskets = consumer_basket_cost(catalog, 0.0);
        for category in &mut self.categories {
            let price = f64::from(
                catalog
                    .unit_price_for_resource(category.resource)
                    .unwrap_or(0.0),
            );
            for (class, &net_basket) in net_baskets.iter().enumerate() {
                if class >= category.home_class_min && net_basket > 0.0 {
                    category.budget_share[class] =
                        category.units_per_resident * price / net_basket;
                }
            }
        }
        let unchanged = self.households.len() == households
            && self.categories.len() == self.previous_categories.len()
            && self
                .categories
                .iter()
                .zip(&self.previous_categories)
                .all(|(a, b)| {
                    a.resource == b.resource
                        && a.units_per_resident.to_bits() == b.units_per_resident.to_bits()
                        && a.home_class_min == b.home_class_min
                        && a.budget_share.map(f64::to_bits) == b.budget_share.map(f64::to_bits)
                });
        self.households.resize(households, NO_FAMILY);
        self.affordable_residents = 0.0;
        self.unfunded_wageless_residents = 0.0;
        BudgetWalk {
            unchanged,
            next_household: 0,
            treasury: treasury.max(0.0),
        }
    }

    // Writes the budgets of `range`, the walk's next households, comparing each row with the
    // previous book. O(range + profile ports), allocation-free.
    #[allow(clippy::too_many_arguments)]
    fn walk_budgets(
        &mut self,
        walk: &mut BudgetWalk,
        households: &[Household],
        range: std::ops::Range<usize>,
        allocator: &BuildingAllocator,
        catalog: &RuntimeEconomyCatalog,
        tuning: &RuntimeEconomyTuning,
        policy: &CityFiscalPolicy,
    ) {
        let gross_baskets = consumer_basket_cost(catalog, policy.household_vat_rate);
        let BudgetWalk {
            unchanged,
            next_household,
            treasury,
        } = walk;
        visit_consumer_budgets_in(
            households,
            range,
            allocator,
            catalog,
            tuning,
            policy,
            treasury,
            |index, members, home_class, spending| {
                for previous in &mut self.households[*next_household..index] {
                    *unchanged &= same_row(*previous, NO_FAMILY);
                    *previous = NO_FAMILY;
                }
                let row = (members, home_class as u8, spending);
                *unchanged &= same_row(self.households[index], row);
                self.households[index] = row;
                *next_household = index + 1;
                let gross_basket = gross_baskets[home_class];
                let affordable = if gross_basket > 0.0 {
                    (spending / gross_basket).min(f64::from(members))
                } else {
                    f64::from(members)
                };
                self.affordable_residents += affordable;
                if has_wageless_adult(&households[index]) {
                    self.unfunded_wageless_residents += f64::from(members) - affordable;
                }
            },
        );
    }

    // Clears the rows after the last housed family and returns whether every row matched.
    fn finish_budgets(&mut self, walk: &BudgetWalk) -> bool {
        let mut unchanged = walk.unchanged;
        for previous in &mut self.households[walk.next_household..] {
            unchanged &= same_row(*previous, NO_FAMILY);
            *previous = NO_FAMILY;
        }
        unchanged
    }

    #[cfg(test)]
    fn reset_claims(&mut self) {
        self.begin_reset_claims();
        self.reset_claim_funds(0..self.households.len());
    }

    /// Gives this copy of `live` the capacity of the claim staging a census refills
    /// (`SIM-02-K`, [`crate::utils::storage::reserve_capacity`]). O(1) without growth.
    pub(crate) fn reserve_like(&mut self, live: &Self) {
        crate::utils::storage::reserve_capacity(&mut self.staged, live.staged.capacity());
    }

    // The claims' reset without the accounts (`SIM-02-K`): the account rows' length and the
    // receipt books. Then `reset_claim_funds` over every household range. O(owners).
    fn begin_reset_claims(&mut self) {
        debug_assert!(!self.revalidation.is_active());
        let count = self.categories.len();
        self.funds
            .resize(self.households.len() * count, Funds::default());
        self.tags.resize(self.funds.len(), 0);
        self.held.resize(self.funds.len(), Funds::default());
        self.claim_passes = 0;
        self.contested.clear();
        self.staged.clear();
        self.staged.reserve(self.funds.len());
        self.staged_slots.resize(self.funds.len(), usize::MAX);
        self.staged_slots.fill(usize::MAX);
        self.committed.clear();
        self.owners.fill(usize::MAX);
        self.free_receipt = usize::MAX;
        self.releasing_owner = None;
    }

    // Returns the accounts of households `range` to their prepared budgets, holding no census
    // claim (`ECON-36`). A category above the family's home class gets an empty account, which no
    // ring index holds; the last category its class buys takes the remainder.
    // O(range × K) in parallel.
    fn reset_claim_funds(&mut self, range: std::ops::Range<usize>) {
        let count = self.categories.len();
        if count > 0 {
            let slots = range.start * count..range.end * count;
            let last_by_class: [_; HOME_LEVELS] = std::array::from_fn(|class| {
                self.categories
                    .iter()
                    .rposition(|category| category.home_class_min <= class)
            });
            crate::thread_pools::install(|| {
                self.tags[slots.clone()].par_iter_mut().for_each(|tag| *tag = 0);
                self.held[slots.clone()]
                    .par_iter_mut()
                    .for_each(|held| *held = Funds::default());
                self.funds[slots]
                    .par_chunks_mut(count)
                    .zip(&self.households[range])
                    .for_each(|(accounts, &(members, home_class, spending))| {
                        let home_class = usize::from(home_class);
                        let last = last_by_class[home_class];
                        let mut remainder = spending;
                        for (index, (account, category)) in
                            accounts.iter_mut().zip(&self.categories).enumerate()
                        {
                            if home_class < category.home_class_min {
                                *account = Funds::default();
                                continue;
                            }
                            let budget = if Some(index) == last {
                                remainder
                            } else {
                                (spending * category.budget_share[home_class]).min(remainder)
                            };
                            remainder -= budget;
                            *account = Funds {
                                // Match the physical f32 consumption product before keeping
                                // an f64 reservation ledger. Promoting the authored rate first
                                // can turn 1000 * 0.1 into 100.00000149 and an extra employee.
                                units: f64::from(
                                    f32::from(members) * category.units_per_resident as f32,
                                ),
                                gross_spending: budget,
                            };
                        }
                    });
            });
        }
    }

    fn prepare_owners(&mut self, owners: usize, output_ports: usize) {
        // Owner rows follow the city, with spare capacity (`SIM-02-K`).
        crate::utils::storage::resize_rows(&mut self.owners, owners, usize::MAX);
        // Warm-start estimate only. Every commit preflights reusable cells: census commits
        // grow exactly, and enclosing proofs grow between attempts and replay.
        #[cfg(any(test, feature = "test-support"))]
        if self.discard_receipt_estimate {
            // Retained census claims stay intact; only spare cells are dropped.
            self.committed.shrink_to_fit();
            return;
        }
        // With spare capacity, which also sizes the receipt journals (`SIM-02-K`).
        let additional = crate::utils::storage::spare_capacity(
            self.committed.len() + 2 * (self.funds.len() + output_ports),
            self.committed.capacity(),
        ) - self.committed.len();
        crate::utils::storage::reserve_cleared(&mut self.committed, additional);
    }

    // Test forks of the live book; planning lends it instead.
    #[cfg(test)]
    fn copy_reservations_from(&mut self, source: &Self) {
        debug_assert!(source.staged.is_empty());
        debug_assert!(!self.revalidation.is_active() && !source.revalidation.is_active());
        self.categories.clone_from(&source.categories);
        self.category_by_resource
            .clone_from(&source.category_by_resource);
        self.households.clone_from(&source.households);
        self.funds.clone_from(&source.funds);
        self.tags.clone_from(&source.tags);
        self.held.clone_from(&source.held);
        self.claim_passes = source.claim_passes;
        self.contested.clone_from(&source.contested);
        self.staged.clear();
        self.staged.reserve(self.funds.len());
        self.staged_slots.clone_from(&source.staged_slots);
        self.committed.clone_from(&source.committed);
        self.committed.reserve(
            source
                .committed
                .capacity()
                .saturating_sub(self.committed.len()),
        );
        self.owners.clone_from(&source.owners);
        self.free_receipt = source.free_receipt;
        self.releasing_owner = None;
        self.affordable_residents = source.affordable_residents;
        self.unfunded_wageless_residents = source.unfunded_wageless_residents;
    }

    fn stage(&mut self, slot: usize) -> usize {
        self.journal_funds(slot);
        if self.staged_slots[slot] == usize::MAX {
            self.staged_slots[slot] = self.staged.len();
            self.staged.push(Claim {
                slot,
                previous: self.funds[slot],
                previous_held: self.held[slot],
                acquired: Funds::default(),
            });
        }
        self.staged_slots[slot]
    }

    fn release_owner(&mut self, owner: usize) {
        debug_assert!(self.staged.is_empty());
        self.releasing_owner = Some(owner);
        let mut index = self.owners.get(owner).copied().unwrap_or(usize::MAX);
        while index != usize::MAX {
            let receipt = self.committed[index];
            self.stage(receipt.slot);
            // A receipt gives back its whole quantity less what contests moved off the account
            // this pass (`ECON-36`), so contested budget is not brought back twice; each moved
            // unit is withheld from one release. What it gives back leaves `held`, so a contest
            // cannot move it again. Without a contest the release is exact for every receipt.
            let mut back = receipt.acquired;
            let moved = self.contested.get(receipt.slot);
            if moved.units > 0.0 || moved.gross_spending > 0.0 {
                let kept = Funds {
                    units: moved.units.min(back.units),
                    gross_spending: moved.gross_spending.min(back.gross_spending),
                };
                back.units -= kept.units;
                back.gross_spending -= kept.gross_spending;
                self.contested.set(
                    receipt.slot,
                    Funds {
                        units: moved.units - kept.units,
                        gross_spending: moved.gross_spending - kept.gross_spending,
                    },
                );
            }
            let held = &mut self.held[receipt.slot];
            held.units = (held.units - back.units).max(0.0);
            held.gross_spending = (held.gross_spending - back.gross_spending).max(0.0);
            self.funds[receipt.slot].units += back.units;
            self.funds[receipt.slot].gross_spending += back.gross_spending;
            index = receipt.next;
        }
    }

    fn accept_for(&mut self, owner: usize) {
        debug_assert!(
            self.releasing_owner
                .is_none_or(|released| released == owner)
        );
        debug_assert!(self.owners[owner] == usize::MAX || self.releasing_owner == Some(owner));
        self.retire(owner);
        // Prepending in reverse preserves the original household/category quote order.
        for staged in (0..self.staged.len()).rev() {
            let claim = self.staged[staged];
            if claim.acquired.units > 0.0 {
                let receipt = Receipt {
                    slot: claim.slot,
                    acquired: claim.acquired,
                    next: self.owners[owner],
                };
                let index = if self.free_receipt == usize::MAX {
                    let index = self.committed.len();
                    assert!(
                        index < self.committed.capacity(),
                        "household receipts require capacity preflight"
                    );
                    self.committed.push(receipt);
                    index
                } else {
                    let index = self.free_receipt;
                    self.journal_receipt(index);
                    self.free_receipt = self.committed[index].next;
                    self.committed[index] = receipt;
                    index
                };
                self.owners[owner] = index;
            }
        }
        self.releasing_owner = None;
        self.accept();
    }

    // A top-up's commit (`ECON-22`): the staged claims are appended after the owner's accepted
    // receipts, which stay, so the owner's receipts keep quote order. O(owner's receipts +
    // staged claims).
    fn accept_adding_for(&mut self, owner: usize) {
        debug_assert!(self.releasing_owner.is_none());
        self.journal_owner(owner);
        let mut tail = usize::MAX;
        let mut index = self.owners[owner];
        while index != usize::MAX {
            tail = index;
            index = self.committed[index].next;
        }
        for staged in 0..self.staged.len() {
            let claim = self.staged[staged];
            if claim.acquired.units <= 0.0 {
                continue;
            }
            let receipt = Receipt {
                slot: claim.slot,
                acquired: claim.acquired,
                next: usize::MAX,
            };
            let index = if self.free_receipt == usize::MAX {
                let index = self.committed.len();
                assert!(
                    index < self.committed.capacity(),
                    "household receipts require capacity preflight"
                );
                self.committed.push(receipt);
                index
            } else {
                let index = self.free_receipt;
                self.journal_receipt(index);
                self.free_receipt = self.committed[index].next;
                self.committed[index] = receipt;
                index
            };
            if tail == usize::MAX {
                self.owners[owner] = index;
            } else {
                self.journal_receipt(tail);
                self.committed[tail].next = index;
            }
            tail = index;
        }
        self.accept();
    }

    // The capacity a top-up's commit needs: its staged claims less the free cells, since
    // the owner's receipts stay. O(staged claims + free cells used).
    fn check_add_capacity(&self) -> Result<(), usize> {
        let mut missing = self
            .staged
            .iter()
            .filter(|claim| claim.acquired.units > 0.0)
            .count();
        let mut index = self.free_receipt;
        while index != usize::MAX && missing > 0 {
            missing -= 1;
            index = self.committed[index].next;
        }
        let required = self.committed.len() + missing;
        if required > self.committed.capacity() {
            Err(required)
        } else {
            Ok(())
        }
    }

    fn check_accept_capacity(&self, owner: usize) -> Result<(), usize> {
        let mut missing = self
            .staged
            .iter()
            .filter(|claim| claim.acquired.units > 0.0)
            .count();
        for first in [self.owners[owner], self.free_receipt] {
            let mut index = first;
            while index != usize::MAX && missing > 0 {
                missing -= 1;
                index = self.committed[index].next;
            }
        }
        let required = self.committed.len() + missing;
        if required > self.committed.capacity() {
            Err(required)
        } else {
            Ok(())
        }
    }

    fn reserve_receipts(&mut self, required: usize) {
        debug_assert!(!self.revalidation.is_active());
        self.committed
            .reserve(required.saturating_sub(self.committed.len()));
        self.revalidation.follow_receipts(self.committed.capacity());
    }

    fn retire(&mut self, owner: usize) {
        self.journal_owner(owner);
        let mut index = self.owners[owner];
        while index != usize::MAX {
            let next = self.committed[index].next;
            self.journal_receipt(index);
            self.committed[index].next = self.free_receipt;
            self.free_receipt = index;
            index = next;
        }
        self.owners[owner] = usize::MAX;
    }

    fn reserved_units(&self, owner: usize, resource: u16) -> f64 {
        let Some(&category) = self.category_by_resource.get(resource as usize) else {
            return 0.0;
        };
        if category == usize::MAX {
            return 0.0;
        }
        let mut units = 0.0;
        let mut index = self.owners.get(owner).copied().unwrap_or(usize::MAX);
        while index != usize::MAX {
            let receipt = self.committed[index];
            if receipt.slot % self.categories.len() == category {
                units += receipt.acquired.units;
            }
            index = receipt.next;
        }
        units
    }

    /// Residents whose whole basket the budgets pay for, from the same walk: a diagnostic
    /// total. O(1).
    pub(crate) fn affordable_residents(&self) -> f64 {
        self.affordable_residents
    }

    /// Residents of housed families with a wageless adult whose basket the budgets do not pay
    /// for, from the same walk (`ECON-28`). O(1).
    pub(crate) fn unfunded_wageless_residents(&self) -> f64 {
        self.unfunded_wageless_residents
    }

    fn slot(&self, household: usize, resource: u16) -> Option<usize> {
        let &category = self.category_by_resource.get(resource as usize)?;
        (household < self.households.len() && category != usize::MAX)
            .then(|| household * self.categories.len() + category)
    }

    /// Units this particular family can still buy at the actual tax-inclusive unit price.
    /// This is financial eligibility only; the caller must also prove both directed trips.
    /// O(1), with no scan or allocation.
    pub(crate) fn available(&self, household: usize, resource: u16, gross_unit_price: f32) -> f64 {
        if !gross_unit_price.is_finite() || gross_unit_price <= 0.0 {
            return 0.0;
        }
        self.slot(household, resource).map_or(0.0, |slot| {
            let account = self.funds[slot];
            account
                .units
                .min(account.gross_spending / f64::from(gross_unit_price))
        })
    }

    /// Stages a reached family's finite quantity and spending claim. Repeated visits to
    /// the same account retain one original receipt, bounding journal storage by accounts.
    /// O(1); accepted net seller revenue is units times the seller's price excluding VAT.
    pub(crate) fn claim(
        &mut self,
        household: usize,
        resource: u16,
        requested: f64,
        gross_unit_price: f32,
    ) -> f64 {
        let units = requested
            .max(0.0)
            .min(self.available(household, resource, gross_unit_price));
        if units <= 0.0 {
            return 0.0;
        }
        let slot = self.slot(household, resource).unwrap();
        let claim = self.stage(slot);
        let account = &mut self.funds[slot];
        let previous_spending = account.gross_spending;
        let spending_limit = account.gross_spending / f64::from(gross_unit_price);
        account.units -= units;
        account.gross_spending = if units >= spending_limit {
            // The quote exhausted this exact budget bound. Do not leave multiplication
            // roundoff indexed as another buyer with a fractional-cent residual budget.
            0.0
        } else {
            (account.gross_spending - units * f64::from(gross_unit_price)).max(0.0)
        };
        self.staged[claim].acquired.units += units;
        self.staged[claim].acquired.gross_spending += previous_spending - account.gross_spending;
        units
    }

    // The units of `household`'s account for `resource` a store proven in contest round
    // `round` may take from its census claimer (`ECON-36`): the held funds' units at
    // `gross_unit_price`, when the census first claimed the account in a later round. O(1).
    fn contestable(&self, household: usize, resource: u16, round: u8, gross_unit_price: f32) -> f64 {
        self.slot(household, resource).map_or(0.0, |slot| {
            let held = self.held[slot];
            if held.units <= 0.0 || self.tags[slot] <= round {
                return 0.0;
            }
            held.units
                .min(held.gross_spending / f64::from(gross_unit_price))
        })
    }

    // A contested claim (`ECON-36`): at most `requested` of the units [`Self::contestable`]
    // gives move from the account's held funds to its free funds and are claimed there, so a
    // rejection, the revalidation and the pass restore both bit for bit (the journals keep the
    // held funds beside the free ones). O(1).
    fn claim_contested(
        &mut self,
        household: usize,
        resource: u16,
        round: u8,
        requested: f64,
        gross_unit_price: f32,
    ) -> f64 {
        let take = requested
            .max(0.0)
            .min(self.contestable(household, resource, round, gross_unit_price));
        if take <= 0.0 {
            return 0.0;
        }
        let slot = self.slot(household, resource).unwrap();
        self.stage(slot);
        let held = &mut self.held[slot];
        let spending = (take * f64::from(gross_unit_price)).min(held.gross_spending);
        held.units = (held.units - take).max(0.0);
        held.gross_spending = (held.gross_spending - spending).max(0.0);
        let moved = self.contested.get(slot);
        self.contested.set(
            slot,
            Funds {
                units: moved.units + take,
                gross_spending: moved.gross_spending + spending,
            },
        );
        self.funds[slot].units += take;
        self.funds[slot].gross_spending += spending;
        self.claim(household, resource, take, gross_unit_price)
    }

    /// Commits a completely funded operation's customers in O(touched accounts).
    pub(crate) fn accept(&mut self) {
        if let Some(owner) = self.releasing_owner.take() {
            self.retire(owner);
        }
        for claim in &self.staged {
            self.staged_slots[claim.slot] = usize::MAX;
        }
        self.staged.clear();
        self.contested.accept_quote();
        self.releasing_owner = None;
    }

    /// Restores exact pre-quote quantities and spending in O(touched accounts), including
    /// failed staffing probes and repeated claims against one family/category account.
    pub(crate) fn reject(&mut self) {
        while let Some(claim) = self.staged.pop() {
            self.funds[claim.slot] = claim.previous;
            self.held[claim.slot] = claim.previous_held;
            self.staged_slots[claim.slot] = usize::MAX;
        }
        self.contested.reject_quote();
        self.releasing_owner = None;
    }

    // Tags the staged claims of a census household quote about to be accepted (`ECON-36`): an
    // account that holds no census claim yet takes `pass`, and each claim adds what it
    // acquired to the account's held funds. Call before the accept clears the staging.
    // O(staged claims).
    fn tag_staged(&mut self, pass: u8) {
        for claim in &self.staged {
            if claim.acquired.units <= 0.0 {
                continue;
            }
            let held = &mut self.held[claim.slot];
            if held.units == 0.0 {
                self.tags[claim.slot] = pass;
            }
            held.units += claim.acquired.units;
            held.gross_spending += claim.acquired.gross_spending;
        }
    }

    // The class of account `slot` for the class masks (`ECON-36`): bit `min(tag, 63)` while
    // it holds a census claim, else none. O(1).
    fn class_mask(&self, slot: usize) -> u64 {
        match self.held.get(slot) {
            Some(held) if held.units > 0.0 => 1 << self.tags[slot].min(63),
            _ => 0,
        }
    }

    // The publication's debug check (`ECON-36`): each account's held funds equal the sum of
    // its receipts, so the census released no accepted household receipt. The sums differ
    // from the held running totals only in addition order, hence the relative tolerance.
    // O(slots + receipts), debug builds only.
    #[cfg(debug_assertions)]
    fn check_held(&self) {
        let mut receipts = vec![Funds::default(); self.held.len()];
        for &first in &self.owners {
            let mut index = first;
            while index != usize::MAX {
                let receipt = self.committed[index];
                receipts[receipt.slot].units += receipt.acquired.units;
                receipts[receipt.slot].gross_spending += receipt.acquired.gross_spending;
                index = receipt.next;
            }
        }
        let close = |a: f64, b: f64| (a - b).abs() <= 1e-9 * a.abs().max(b.abs()).max(1.0);
        for (slot, (held, sum)) in self.held.iter().zip(&receipts).enumerate() {
            assert!(
                close(held.units, sum.units) && close(held.gross_spending, sum.gross_spending),
                "census held funds {held:?} differ from the receipts {sum:?} of account {slot}"
            );
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
crate::exact_hash_fields! {
    Category { resource, units_per_resident, home_class_min, budget_share }
    Funds { units, gross_spending }
    Receipt { slot, acquired, next }
}
