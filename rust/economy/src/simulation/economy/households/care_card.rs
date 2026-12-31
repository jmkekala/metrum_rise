// SPDX-License-Identifier: GPL-3.0-or-later

//! What the player reads about illness (`CIV-04`,
//! `docs/economy.md#illness-and-hospitals-civ-04`): a hospital's patients and ambulances and why
//! nobody is healed there, how an ill resident is looked after, and what the city lacks. Reads only.

use super::care::hospital_has_staff;
use super::data::HouseholdSystem;
use super::metrics::economy_profile_for_building;
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::economy::agents::AgentSystem;
use crate::simulation::economy::definitions::RuntimeEconomyCatalog;
use crate::simulation::parking::ParkingSystem;

// From so many ill without a bed on, a city without a hospital is told that it needs one.
const FIRST_HOSPITAL_ILL: u32 = 100;

/// Whether the patients of a hospital are healed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HospitalState {
    /// It has no patient, and so no job either.
    NoPatients,
    /// Fewer than half of the jobs its patients fund are held: nobody is healed.
    TooFewStaff,
    /// They are.
    Open,
}

impl HospitalState {
    /// The name the inspector chooses its words by.
    pub fn id(self) -> &'static str {
        match self {
            Self::NoPatients => "no_patients",
            Self::TooFewStaff => "too_few_staff",
            Self::Open => "open",
        }
    }
}

/// One hospital as its inspector shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HospitalCard {
    /// Its beds.
    pub beds: u32,
    /// The beds held, those of patients on their way among them.
    pub patients: u32,
    /// Its ambulances, one for each loading bay.
    pub ambulances: u32,
    /// Those that are not in their bay.
    pub ambulances_out: u32,
    /// Patients no ambulance is out for yet.
    pub waiting: u32,
    /// Whether its patients are healed.
    pub state: HospitalState,
}

/// How an ill resident is looked after.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CareState {
    /// It has no hospital bed and is in its home.
    AtHome,
    /// It has no hospital bed and is elsewhere.
    WithoutCare,
    /// It has a bed and an ambulance is called for it.
    AwaitsAmbulance,
    /// It has a bed and travels there itself.
    OnTheWay,
    /// It lies in its bed.
    InBed,
}

impl CareState {
    /// The name the person's card chooses its words by.
    pub fn id(self) -> &'static str {
        match self {
            Self::AtHome => "at_home",
            Self::WithoutCare => "without_care",
            Self::AwaitsAmbulance => "awaits_ambulance",
            Self::OnTheWay => "on_the_way",
            Self::InBed => "in_bed",
        }
    }

    /// The state of resident `agent_idx`, `None` for one who is well. O(1).
    pub fn of(agent_idx: usize, agents: &AgentSystem) -> Option<Self> {
        if agents.ill_day(agent_idx) == 0 {
            return None;
        }
        let home = agents.home_building[agent_idx];
        Some(if agents.care_building[agent_idx] == usize::MAX {
            if home != usize::MAX && agents.is_inside(agent_idx, home) {
                Self::AtHome
            } else {
                Self::WithoutCare
            }
        } else if agents.ambulance_called(agent_idx) {
            Self::AwaitsAmbulance
        } else if agents.is_in_bed(agent_idx) {
            Self::InBed
        } else {
            Self::OnTheWay
        })
    }
}

impl HouseholdSystem {
    /// The hospital `building` for its inspector, `None` for any other building. O(log hospitals +
    /// its bays + its open fetches).
    pub fn hospital_card(
        &self,
        building: usize,
        allocator: &BuildingAllocator,
        catalog: &RuntimeEconomyCatalog,
        parking: &ParkingSystem,
    ) -> Option<HospitalCard> {
        let hospital = allocator.buildings.get(building)?;
        let beds = economy_profile_for_building(catalog, hospital)?.hospital.as_ref()?.beds;
        let rows = self.hospitals.rows();
        let fetches = (rows.binary_search_by_key(&building, |row| row.building))
            .map_or(&[][..], |at| rows[at].fetches());
        let waiting = fetches.iter().filter(|fetch| fetch.vehicle.is_none()).count();
        let bays = parking.building_docks(allocator.building_handles.handle(building).to_bits());
        let state = if hospital.patients == 0 {
            HospitalState::NoPatients
        } else if hospital_has_staff(catalog, hospital) == Some(false) {
            HospitalState::TooFewStaff
        } else {
            HospitalState::Open
        };
        Some(HospitalCard {
            beds,
            patients: hospital.patients,
            ambulances: bays.count() as u32,
            ambulances_out: (fetches.len() - waiting) as u32,
            waiting: waiting as u32,
            state,
        })
    }

    /// Yesterday's ill the city warns of: those who had no bed at their daily phase, 0 while a city
    /// without a hospital has fewer than a hundred, and those who had waited for an ambulance for a
    /// day, 0 without a hospital. O(1).
    pub fn care_warnings(&self) -> [u32; 2] {
        let has_hospital = !self.hospitals.rows().is_empty();
        let ill = self.last_day_totals.ill_without_bed;
        let warns = has_hospital || ill >= FIRST_HOSPITAL_ILL;
        [
            if warns { ill } else { 0 },
            if has_hospital { self.hospitals.waited_a_day[1] } else { 0 },
        ]
    }
}
