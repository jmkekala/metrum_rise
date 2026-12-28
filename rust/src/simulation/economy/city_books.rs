// SPDX-License-Identifier: GPL-3.0-or-later

//! The city's saved money books and queued spawns, below the simulation core that runs them.

use crate::simulation::economy::definitions::load_runtime_economy_tuning;
use crate::simulation::zoning::ZoneType;
use crate::simulation::economy::demand::{DemandSpawnAction, SpawnPermit};

/// Player-controlled city service funding policies.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CityServicePolicy {
    /// Electricity service funding ratio in `0.0..=1.0`.
    pub(crate) electricity_funding: f32,
}

impl Default for CityServicePolicy {
    fn default() -> Self {
        Self {
            electricity_funding: 1.0,
        }
    }
}

/// Completed daily accounting buckets shown by the Economy Overview.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct DailyBudgetLedgerEntry {
    /// Operational day index this completed entry represents.
    pub(crate) day_index: u32,
    /// Total city income recorded for the day.
    pub(crate) income: f64,
    /// Total city expenses recorded for the day.
    pub(crate) expenses: f64,
    /// Net cashflow for the day.
    pub(crate) net: f64,
    /// Treasury balance after the daily ledger closed.
    pub(crate) treasury: f64,
    /// Combined tax income bucket.
    pub(crate) tax_income: f64,
    /// Wage income tax collected from household gross wages.
    pub(crate) income_tax: f64,
    /// Household purchase VAT collected from store shopping.
    pub(crate) household_vat: f64,
    /// Business profit tax collected from positive private operating-budget growth.
    pub(crate) business_profit_tax: f64,
    /// Daily private property tax collected during the day.
    pub(crate) property_tax: f64,
    /// Residential property tax collected during the day.
    pub(crate) residential_property_tax: f64,
    /// Commercial property tax collected during the day.
    pub(crate) commercial_property_tax: f64,
    /// Industrial property tax collected during the day.
    pub(crate) industrial_property_tax: f64,
    /// Local utility and service revenue collected by city-owned providers.
    pub(crate) utility_service_revenue: f64,
    /// Total household transfer expense paid from the treasury.
    pub(crate) benefits: f64,
    /// Unemployment benefit expense paid from the treasury.
    pub(crate) unemployment_benefits: f64,
    /// Pension expense paid from the treasury.
    pub(crate) pensions: f64,
    /// Child-support expense paid from the treasury.
    pub(crate) child_support: f64,
    /// Food aid baskets paid from the treasury, VAT included (`ECON-62`).
    pub(crate) food_aid: f64,
    /// City-owned service payroll expense.
    pub(crate) city_wages: f64,
    /// Treasury-funded service input and fuel purchase expense.
    pub(crate) fuel_input_purchases: f64,
    /// City-paid OWA fallback expense.
    pub(crate) imports_owa: f64,
    /// Construction, road upkeep, and internal service operating costs.
    pub(crate) construction_service_costs: f64,
    /// Electricity units produced during the day.
    pub(crate) power_produced: f64,
    /// Electricity units consumed from local producers during the day.
    pub(crate) power_consumed: f64,
    /// Electricity demand not served by local producers during the day.
    pub(crate) power_unmet: f64,
    /// Local electricity coverage ratio in `0.0..=1.0`.
    pub(crate) power_coverage: f64,
    /// Fuel kg, coal and peat together, held by city power providers at the latest dispatch.
    pub(crate) coal_inventory: f64,
    /// Fuel kg, coal and peat together, burned by city power providers during the day.
    pub(crate) coal_consumed: f64,
    /// City fuel/input cost attributable to electricity providers.
    pub(crate) electricity_fuel_cost: f64,
    /// City payroll cost attributable to electricity providers.
    pub(crate) electricity_wage_cost: f64,
    /// Local electricity revenue collected from consumers.
    pub(crate) electricity_revenue: f64,
    /// Electricity cash flow after input purchases, payroll and utility upkeep.
    pub(crate) electricity_net: f64,
    /// Bills for all electricity delivered citywide, including imported power and unpaid usage.
    pub(crate) electricity_consumption_cost: f64,
}

/// City-level fiscal ledger, separate from household budgets and building budgets.
///
/// The balance may go negative: deficits are an explicit fiscal state rather than
/// a blocked operation. Future debt/credit systems may add consequences later.
pub struct CityTreasury {
    /// Current balance in currency units. May be negative.
    pub balance: f64,
    /// Running total of all infrastructure build costs since game start.
    pub lifetime_build_cost: f64,
    /// Running total of all collected tax revenue since game start.
    pub lifetime_tax_revenue: f64,
    /// Road upkeep deducted in the most recent daily settlement.
    pub last_daily_upkeep: f64,
    /// Income tax collected in the most recently finalized fiscal day.
    pub last_daily_income_tax: f64,
    /// Household VAT collected in the most recently finalized fiscal day.
    pub last_daily_household_vat: f64,
    /// Business profit tax collected in the most recently finalized fiscal day.
    pub last_daily_business_profit_tax: f64,
    /// Property tax collected in the most recently finalized fiscal day.
    pub last_daily_property_tax: f64,
    /// Residential property tax collected in the most recently finalized fiscal day.
    pub last_daily_residential_property_tax: f64,
    /// Commercial property tax collected in the most recently finalized fiscal day.
    pub last_daily_commercial_property_tax: f64,
    /// Industrial property tax collected in the most recently finalized fiscal day.
    pub last_daily_industrial_property_tax: f64,
    /// Income tax collected since the last daily fiscal finalization.
    pub pending_income_tax: f64,
    /// Household VAT collected since the last daily fiscal finalization.
    pub pending_household_vat: f64,
    /// Business profit tax collected since the last daily fiscal finalization.
    pub pending_business_profit_tax: f64,
    /// Property tax collected since the last daily fiscal finalization.
    pub pending_property_tax: f64,
    /// Residential property tax collected since the last daily fiscal finalization.
    pub pending_residential_property_tax: f64,
    /// Commercial property tax collected since the last daily fiscal finalization.
    pub pending_commercial_property_tax: f64,
    /// Industrial property tax collected since the last daily fiscal finalization.
    pub pending_industrial_property_tax: f64,
    /// `lifetime_build_cost` when the last daily budget ledger entry was recorded; the next
    /// entry's construction cost is the difference. Saved (format 120, `SAVE-09`): a load that
    /// took the loaded lifetime cost dropped the day's construction before the save from its
    /// ledger.
    pub ledger_build_cost: f64,
}

impl Default for CityTreasury {
    /// Starts a new fiscal ledger with the validated authored treasury balance.
    fn default() -> Self {
        let tuning = load_runtime_economy_tuning()
            .unwrap_or_else(|err| panic!("could not load built-in economy runtime tuning: {err}"));
        Self::new(tuning.startup_treasury_balance)
    }
}

impl CityTreasury {
    /// Initialises the treasury with the given startup balance.
    pub(crate) fn new(startup_balance: f64) -> Self {
        Self {
            balance: startup_balance,
            lifetime_build_cost: 0.0,
            lifetime_tax_revenue: 0.0,
            last_daily_upkeep: 0.0,
            last_daily_income_tax: 0.0,
            last_daily_household_vat: 0.0,
            last_daily_business_profit_tax: 0.0,
            last_daily_property_tax: 0.0,
            last_daily_residential_property_tax: 0.0,
            last_daily_commercial_property_tax: 0.0,
            last_daily_industrial_property_tax: 0.0,
            pending_income_tax: 0.0,
            pending_household_vat: 0.0,
            pending_business_profit_tax: 0.0,
            pending_property_tax: 0.0,
            pending_residential_property_tax: 0.0,
            pending_commercial_property_tax: 0.0,
            pending_industrial_property_tax: 0.0,
            ledger_build_cost: 0.0,
        }
    }

    /// Deducts an infrastructure build cost from the treasury. Balance may go negative.
    pub(crate) fn deduct_build_cost(&mut self, amount: f64) {
        self.balance -= amount;
        crate::debug::money::record(crate::debug::money::MoneyFlow::Construction, -amount);
        self.lifetime_build_cost += amount;
    }

    /// Reverses an infrastructure build cost: a placement cancelled before final commitment, or
    /// an undone road edit's charge (decision U5, `ROAD-112` round F).
    pub(crate) fn refund_build_cost(&mut self, amount: f64) {
        self.balance += amount;
        crate::debug::money::record(crate::debug::money::MoneyFlow::Construction, amount);
        self.lifetime_build_cost = (self.lifetime_build_cost - amount).max(0.0);
    }

    /// Settles one day's infrastructure upkeep cost. Balance may go negative.
    pub(crate) fn settle_daily_upkeep(&mut self, amount: f64) {
        self.balance -= amount;
        crate::debug::money::record(crate::debug::money::MoneyFlow::RoadUpkeep, -amount);
        self.last_daily_upkeep = amount;
    }

    /// Records wage income tax withheld from household income.
    pub(crate) fn collect_income_tax(&mut self, amount: f64) {
        self.record_tax(amount, TaxBucket::Income);
    }

    /// Records VAT collected from household shopping purchases.
    pub(crate) fn collect_household_vat(&mut self, amount: f64) {
        self.record_tax(amount, TaxBucket::HouseholdVat);
    }

    /// Records tax collected from positive daily business profit.
    pub(crate) fn collect_business_profit_tax(&mut self, amount: f64) {
        self.record_tax(amount, TaxBucket::BusinessProfit);
    }

    /// Records daily property tax by zone.
    pub(crate) fn collect_property_tax_for_zone(&mut self, zone_type: ZoneType, amount: f64) {
        if amount <= 0.0 {
            return;
        }
        self.record_tax(amount, TaxBucket::Property);
        match zone_type {
            ZoneType::Residential => self.pending_residential_property_tax += amount,
            ZoneType::Commercial => self.pending_commercial_property_tax += amount,
            ZoneType::Industrial => self.pending_industrial_property_tax += amount,
            _ => {}
        }
    }

    /// Rolls the current pending fiscal window into daily reporting buckets.
    pub(crate) fn finalize_daily_tax_window(&mut self) {
        self.last_daily_income_tax = self.pending_income_tax;
        self.last_daily_household_vat = self.pending_household_vat;
        self.last_daily_business_profit_tax = self.pending_business_profit_tax;
        self.last_daily_property_tax = self.pending_property_tax;
        self.last_daily_residential_property_tax = self.pending_residential_property_tax;
        self.last_daily_commercial_property_tax = self.pending_commercial_property_tax;
        self.last_daily_industrial_property_tax = self.pending_industrial_property_tax;
        self.pending_income_tax = 0.0;
        self.pending_household_vat = 0.0;
        self.pending_business_profit_tax = 0.0;
        self.pending_property_tax = 0.0;
        self.pending_residential_property_tax = 0.0;
        self.pending_commercial_property_tax = 0.0;
        self.pending_industrial_property_tax = 0.0;
    }

    fn record_tax(&mut self, amount: f64, bucket: TaxBucket) {
        if amount <= 0.0 {
            return;
        }
        self.balance += amount;
        self.lifetime_tax_revenue += amount;
        match bucket {
            TaxBucket::Income => self.pending_income_tax += amount,
            TaxBucket::HouseholdVat => self.pending_household_vat += amount,
            TaxBucket::BusinessProfit => self.pending_business_profit_tax += amount,
            TaxBucket::Property => self.pending_property_tax += amount,
        }
    }
}

#[derive(Clone, Copy)]
enum TaxBucket {
    Income,
    HouseholdVat,
    BusinessProfit,
    Property,
}

/// Demand-planned private building spawn delayed to a later authored minute.
#[derive(Clone, Debug)]
pub(crate) struct PendingDemandSpawnAction {
    /// Stable id named by the spawn's construction-start event.
    pub(crate) id: u64,
    /// Absolute authored minute when this spawn may be released.
    pub(crate) due_minute: u64,
    /// Demand bucket that selected this spawn.
    pub(crate) zone_type: ZoneType,
    /// Final parcel and asset placement request.
    pub(crate) action: DemandSpawnAction,
    /// Operational day when demand originally planned the spawn.
    pub(crate) planned_day_index: u32,
    /// Minute of day when demand originally planned the spawn.
    pub(crate) planned_minute_of_day: u16,
    /// A commercial or industrial spawn's permit from the latest planning slot's construction
    /// epoch (`SIM-02-I`): it starts only with a granted one and waits on a voided one. Saved.
    pub(crate) permit: SpawnPermit,
    /// Whether the latest planning slot counted this home's applicants (its queued project was
    /// active, not a later duplicate of a parcel or on a parcel no longer available): a counted
    /// home that fails to place voids the granted business permits (`SIM-02-I`). Saved, so a
    /// loaded game decides as the planning slot did.
    pub(crate) counted: bool,
}
