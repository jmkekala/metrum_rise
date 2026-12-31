// SPDX-License-Identifier: GPL-3.0-or-later

//! What an agent is, below the package that moves it: its constants, ages and schooling.

pub mod ages;
pub mod determinism;

pub use ages::NO_BIRTH_DAY;
use crate::simulation::buildings::allocator::Building;
use crate::simulation::core::handles::Handle;
use crate::simulation::economy::definitions::{EDUCATION_TIERS, EducationTier, TierCounts};
use determinism::stable_index;

/// Child resident: consumes household resources but does not work or shop.
pub const AGE_CHILD: u8 = 0;
/// Adult resident: can work, shop, and anchor a household.
pub const AGE_ADULT: u8 = 1;
/// Elder resident: can shop and anchor a household, but does not work.
pub const AGE_ELDER: u8 = 2;

/// The most adults of one household.
pub const MAX_ADULTS_PER_HOUSEHOLD: u16 = 2;
/// The most elders of one household.
pub const MAX_ELDERS_PER_HOUSEHOLD: u16 = 2;
const SECOND_ADULT_PERCENT: usize = 55;
const ONE_ELDER_PERCENT: usize = 17;
const TWO_ELDER_PERCENT: usize = 8;

/// The schooling an arriving family's adults bring, in member order (`ECON-35`), two bits an
/// adult: the one byte an admission and its carrier keep until the family forms.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AdultSchooling(u8);

impl AdultSchooling {
    /// No adult has a schooling.
    #[cfg(any(test, feature = "test-support"))]
    pub const NONE: Self = Self(0);

    /// The schooling of at most [`MAX_ADULTS_PER_HOUSEHOLD`] adults.
    pub fn new(tiers: impl Iterator<Item = EducationTier>) -> Self {
        Self(tiers.enumerate().fold(0, |bits, (adult, tier)| bits | (tier as u8) << (2 * adult)))
    }

    /// The byte saved, and kept in a carrier's column.
    pub fn bits(self) -> u8 {
        self.0
    }

    /// [`Self::bits`] back; `None` for a byte no `adults` adults have.
    pub fn from_bits(bits: u8, adults: u16) -> Option<Self> {
        let held = (0..4).all(|adult| {
            let tier = usize::from(bits >> (2 * adult) & 3);
            tier < EDUCATION_TIERS && (tier == 0 || adult < adults)
        });
        held.then_some(Self(bits))
    }

    /// Adult `adult`'s; none past the adults it was made of.
    pub fn tier(self, adult: u16) -> EducationTier {
        EducationTier::from_u8(self.0.checked_shr(2 * u32::from(adult)).unwrap_or(0) & 3)
    }
}

/// Members of a household by age group, and its adults' schooling as it arrives.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct HouseholdAgeComposition {
    /// Children.
    pub child_count: u16,
    /// Adults of working age.
    pub adult_count: u16,
    /// Elders.
    pub elder_count: u16,
    /// The schooling the adults bring with them.
    pub schooling: AdultSchooling,
}

impl HouseholdAgeComposition {
    /// Its adults by schooling. O(adults).
    pub fn adults_by_tier(self) -> TierCounts {
        let mut adults = [0; EDUCATION_TIERS];
        for adult in 0..self.adult_count {
            adults[self.schooling.tier(adult) as usize] += 1;
        }
        adults
    }

    /// Returns the stable adult/elder/child ordering within this approved household.
    pub fn member_age_group(self, member_index: u16) -> u8 {
        if member_index < self.adult_count {
            AGE_ADULT
        } else if member_index < self.adult_count.saturating_add(self.elder_count) {
            AGE_ELDER
        } else {
            AGE_CHILD
        }
    }
}

/// Agent is at home or travelling to a home stop.
pub const ACTIVITY_HOME: u8 = 0;
/// Agent is at work or travelling to a work stop.
pub const ACTIVITY_WORK: u8 = 1;
/// Agent owns a shopping trip (through home delivery acknowledgement) or another visit.
pub const ACTIVITY_SHOPPING: u8 = 2;
/// Pupil or student is at its school or travelling there (`ECON-78`).
pub const ACTIVITY_SCHOOL: u8 = 3;
/// Patient is in its bed at a hospital or travelling there (`CIV-04`).
pub const ACTIVITY_CARE: u8 = 4;

/// Agent is inside a building and hidden until the next trip trigger fires.
pub const TRANSIT_IN_BUILDING: u8 = 0;
/// Agent is traversing the short local segment from the building entry point to the network.
pub const TRANSIT_ACCESS_EGRESS: u8 = 1;
/// Agent is traversing the live lane/path network.
pub const TRANSIT_NETWORK: u8 = 2;
/// Agent is traversing the short local segment from the network into the destination building.
pub const TRANSIT_ACCESS_INGRESS: u8 = 3;
/// Border-spawn transport state used by household arrival carriers and exceptional/manual arrivals.
pub const TRANSIT_IMMIGRATING: u8 = 4;
/// Agent is traversing a bezier curve through a road intersection (lane-change phase).
pub const TRANSIT_INTERSECTION: u8 = 5;

/// Returns whether an agent in `transit` should be rendered in the live world.
pub fn transit_is_visible(transit: u8) -> bool {
    matches!(
        transit,
        TRANSIT_ACCESS_EGRESS
            | TRANSIT_NETWORK
            | TRANSIT_ACCESS_INGRESS
            | TRANSIT_IMMIGRATING
            | TRANSIT_INTERSECTION
    )
}

/// Trip-plan bit: the `planned_*` scalars contain a valid authoritative access/network plan.
pub const ACCESS_PLAN_VALID: u8 = 0x01;
/// Trip-plan bit: the node-path portion is zero-hop because attach and detach nodes match.
pub const ACCESS_ZERO_HOP_NODE_PATH: u8 = 0x02;
/// Trip-plan bit: the current path came from a validated flow-field fast path.
pub const ACCESS_PATH_FROM_FLOW_FIELD: u8 = 0x04;
/// Trip-plan bit: the trip originated from a border-node immigration spawn, not a building egress.
pub const ACCESS_IMMIGRATION_ORIGIN: u8 = 0x08;
/// Trip-plan bit: the network leg ends at a border freight terminal instead of a building ingress.
pub const ACCESS_FREIGHT_BORDER_DESTINATION: u8 = 0x10;
/// Lane-attach bit: a vehicle with no lane stands at `planned_attach_lane_id` /
/// `planned_attach_lane_d` and steps onto that lane once the attach slot is clear and claimed,
/// like an egress car at its handoff (`TRAFFIC-11`). Plan clears keep it with its attach point.
pub const ACCESS_LANE_ATTACH_PENDING: u8 = 0x20;
/// Stranded bit (`ROAD-74`): a walker with no route to its destination nor home waits at the end
/// of its lane, its path cleared and its exit lane unset, and plans home again on the
/// backoff in `network_replan_failures` and `next_replan_time` (5 s, 30 s, then every 2 min).
/// Set with [`ACCESS_PLAN_VALID`]; a new route or any plan clear drops it.
pub const ACCESS_WALK_STRANDED: u8 = 0x40;
/// Sidewalk-walk bit (`TRAFFIC-19`): a walker off every sidewalk (its road removed under it)
/// walks across the ground at walking pace to `planned_attach_lane_id` at
/// `planned_attach_lane_d` on `current_edge`, the nearest sidewalk point within
/// `OFF_NETWORK_WALK_MAX_M`, and steps onto that lane there. Kept through plan clears, as the
/// car's lane-attach hold is; a road edit drops it and the walker looks again from where it
/// stands.
pub const ACCESS_WALK_TO_SIDEWALK: u8 = 0x80;

/// Whether an access plan is a walk across a yard (`PARK-40` round W3): a parking walk between a
/// place and its own building's door with no network part, walked in
/// [`TRANSIT_ACCESS_INGRESS`] from its start. Its plan is valid with no other flag and no lane
/// at either end, which no network plan has. O(1).
pub fn yard_walk_plan(flags: u8, attach_lane: u32, detach_lane: u32) -> bool {
    flags == ACCESS_PLAN_VALID && attach_lane == u32::MAX && detach_lane == u32::MAX
}

// Transit Modes
/// Agent is walking on foot (sidewalks/crosswalks).
pub const MODE_WALK: u8 = 0;
/// Agent is driving a private car (road edges).
pub const MODE_CAR: u8 = 1;
/// Agent is cycling (sidewalks or road edges).
pub const MODE_BIKE: u8 = 2;
/// Agent is a passenger on a bus.
pub const MODE_BUS_PASSENGER: u8 = 3;
/// Agent is a passenger on a train/metro.
pub const MODE_TRAIN_PASSENGER: u8 = 4;
/// Agent is a passenger in a taxi.
pub const MODE_TAXI_PASSENGER: u8 = 5;
/// Agent is a passenger on a ship/ferry.
pub const MODE_SHIP_PASSENGER: u8 = 6;

// Vehicle types: 0 to 3 are cars (which model draws a car is the renderer's pick, `RENDER-65`).
/// Delivery freight truck used by physical shipment carriers.
pub const VEHICLE_FREIGHT_DELIVERY: u8 = 4;
/// Delivery van: the carrier of a shipment light enough for one (`CarrierClass::for_load`).
pub const VEHICLE_FREIGHT_VAN: u8 = 5;
/// Truck and trailer: the carrier of a resource whose economy entry names it
/// (`CarrierClass::Combination`, `TRAFFIC-50`). Its lane distance is the truck's centre.
pub const VEHICLE_FREIGHT_COMBINATION: u8 = 6;
/// The same truck and trailer drawn with closed bulk bodies, for a resource whose economy entry
/// says `carrier = "bulk_combination"` (`ECON-51`). Every rule asks [`is_combination`], so the
/// two differ in the picture alone.
pub const VEHICLE_FREIGHT_BULK_COMBINATION: u8 = 7;
/// A cemetery's hearse (`ECON-74`): a delivery van in every rule and in its lane length, on a
/// fetch of the graveyards ([`fetch_trip`]) instead of a shipment.
pub const VEHICLE_HEARSE: u8 = 8;
/// A forest harvester standing in a cut (`ECON-82`): only drawn, never an agent's type.
pub const VEHICLE_HARVESTER: u8 = 9;
/// A forwarder standing in a cut (`ECON-82`): only drawn, never an agent's type.
pub const VEHICLE_FORWARDER: u8 = 10;
/// A waste station's garbage truck (`TRAFFIC-61`): a box truck in every rule and in its lane
/// length, on a round ([`service_trip`]) instead of a shipment.
pub const VEHICLE_GARBAGE_TRUCK: u8 = 11;
/// A depot's street sweeper (`TRAFFIC-61`): a delivery van in its lane length and in every rule but
/// two, its [`top_speed`] and that it stops at its own side's kerb alone; on a round
/// ([`service_trip`]) instead of a shipment.
pub const VEHICLE_SWEEPER: u8 = 12;
/// A hospital's ambulance (`CIV-04`): a delivery van in every rule but its speed
/// ([`on_call`]) and in its lane length, on a fetch of its hospital ([`fetch_trip`]) instead of a
/// shipment.
pub const VEHICLE_AMBULANCE: u8 = 13;
/// How fast a street sweeper drives, m/s.
pub const SWEEPER_SPEED_MS: f32 = 6.0;

/// The most a vehicle type drives on any road, m/s, unbounded for all but a sweeper. One compare.
#[inline(always)]
pub fn top_speed(vehicle_type: u8) -> f32 {
    if vehicle_type == VEHICLE_SWEEPER { SWEEPER_SPEED_MS } else { f32::INFINITY }
}

/// How many times a road's limit a vehicle [`on_call`] drives (`CIV-04`).
pub const ON_CALL_SPEED_FACTOR: f32 = 1.4;

/// Whether a vehicle type drives on a call, up to [`ON_CALL_SPEED_FACTOR`] times a road's limit: an
/// ambulance, which is an agent only while it is out. One compare.
#[inline(always)]
pub fn on_call(vehicle_type: u8) -> bool {
    vehicle_type == VEHICLE_AMBULANCE
}

// The bit of a carrier's `freight_shipment_id` that marks a hearse or an ambulance: shipment ids
// count up from zero and never reach it, and with it set the id still fits a save's signed column.
const FETCH_TRIP: u64 = 1 << 62;

/// The `freight_shipment_id` of a hearse of the cemetery `base` (`ECON-74`) or an ambulance of the
/// hospital `base` (`CIV-04`): every rule that asks only whether a vehicle is a carrier reads it as
/// one, and no shipment has it.
pub fn fetch_trip(base: Handle<Building>) -> u64 {
    debug_assert!(base.to_bits() < FETCH_TRIP, "a billion building slots");
    FETCH_TRIP | base.to_bits()
}

/// The cemetery or hospital whose hearse or ambulance has the `freight_shipment_id` `trip`, or none
/// for a shipment's carrier and for any other agent. O(1).
pub fn fetch_base(trip: u64) -> Option<Handle<Building>> {
    (trip >> 62 == 1).then(|| Handle::from_bits(trip & !FETCH_TRIP))
}

// The bit of a carrier's `freight_shipment_id` that marks one of the city's own vehicles out on
// its round, below the hearse's: a hearse's id never has it, as a building's slot stays below it.
const SERVICE_TRIP: u64 = 1 << 61;

/// The `freight_shipment_id` of a vehicle on a round from the building `base` (`TRAFFIC-61`), as
/// [`fetch_trip`]'s is a hearse's.
pub fn service_trip(base: Handle<Building>) -> u64 {
    debug_assert!(base.to_bits() < SERVICE_TRIP, "half a billion building slots");
    SERVICE_TRIP | base.to_bits()
}

/// The base of the vehicle on a round that has the `freight_shipment_id` `trip`, or none for any
/// other agent. O(1).
#[inline]
pub fn service_base(trip: u64) -> Option<Handle<Building>> {
    (trip >> 61 == 1).then(|| Handle::from_bits(trip & !SERVICE_TRIP))
}

/// Whether a vehicle type belongs to one bay of its building, drawn there while it is at home, and
/// goes back into that very bay: a hearse, a garbage truck, a sweeper or an ambulance. O(1).
#[inline(always)]
pub fn has_own_bay(vehicle_type: u8) -> bool {
    matches!(
        vehicle_type,
        VEHICLE_HEARSE | VEHICLE_GARBAGE_TRUCK | VEHICLE_SWEEPER | VEHICLE_AMBULANCE
    )
}

/// The identity the hearse of the loading bay `anchor` of the cemetery `cemetery` (handle bits)
/// is drawn by (`ECON-74`), the ambulance of a hospital's (`CIV-04`) or the garbage truck of a waste
/// station's (`TRAFFIC-61`), driving and standing in its bay alike; bit 62, a parking car's, is
/// clear. O(1).
pub fn hearse_identity(cemetery: u64, anchor: u32) -> u64 {
    (cemetery ^ (u64::from(anchor) << 40)) & !(1 << 62)
}

/// Whether a vehicle type is a carrier: a shipment's truck or van, a hearse or a garbage truck. All use the same
/// docks, gates, kerb stops and waiting places; only the lane length and the drawn model differ.
#[inline(always)]
pub fn is_freight_carrier(vehicle_type: u8) -> bool {
    vehicle_type >= VEHICLE_FREIGHT_DELIVERY
}

/// Whether a vehicle type is a 25 m truck and trailer (`TRAFFIC-50`), whatever it carries. One
/// range test.
#[inline(always)]
pub fn is_combination(vehicle_type: u8) -> bool {
    matches!(vehicle_type, VEHICLE_FREIGHT_COMBINATION | VEHICLE_FREIGHT_BULK_COMBINATION)
}

/// What a vehicle type adds to the day's traffic of a road it drives onto, by how loud it is
/// (`CIV-02`): a car 1, a van, a hearse, an ambulance or a sweeper 3, a box truck or a garbage truck 6,
/// a truck and trailer 10.
#[inline]
pub fn traffic_weight(vehicle_type: u8) -> u32 {
    match vehicle_type {
        VEHICLE_FREIGHT_VAN | VEHICLE_HEARSE | VEHICLE_SWEEPER | VEHICLE_AMBULANCE => 3,
        VEHICLE_FREIGHT_DELIVERY | VEHICLE_GARBAGE_TRUCK => 6,
        VEHICLE_FREIGHT_COMBINATION | VEHICLE_FREIGHT_BULK_COMBINATION => 10,
        _ => 1,
    }
}

/// Returns whether an age group may hold a workplace.
pub fn age_group_can_work(age_group: u8) -> bool {
    age_group == AGE_ADULT
}

/// Returns whether an age group may carry household shopping trips.
pub fn age_group_can_shop(age_group: u8) -> bool {
    matches!(age_group, AGE_ADULT | AGE_ELDER)
}

/// Deterministically chooses one member's age group for a newly admitted household.
#[cfg(any(test, feature = "test-support"))]
pub fn household_member_age_group(
    home_building: usize,
    household_id: usize,
    member_index: u16,
    household_size: u16,
) -> u8 {
    household_age_composition(home_building, household_id, household_size)
        .member_age_group(member_index)
}

/// The deterministic ages of the applicant household `household_id` at home `home_building`; its
/// adults have no schooling here (`applicant_offer` draws it).
pub fn household_age_composition(
    home_building: usize,
    household_id: usize,
    household_size: u16,
) -> HouseholdAgeComposition {
    let size = household_size.max(1);
    let seed = (home_building as u64)
        .wrapping_mul(0xA24B_AED4_963E_E407)
        .wrapping_add((household_id as u64).wrapping_mul(0x9FB2_1C65_1E98_DF25))
        .wrapping_add(u64::from(size).wrapping_mul(0x1656_67B1_9E37_79F9));

    if size == 1 {
        return if stable_index(seed, 5) == 0 {
            HouseholdAgeComposition {
                elder_count: 1,
                ..Default::default()
            }
        } else {
            HouseholdAgeComposition {
                adult_count: 1,
                ..Default::default()
            }
        };
    }

    let mut adult_count = 1u16;
    if size > 1 && stable_index(seed ^ 0xD1B5_4A32_D192_ED03, 100) < SECOND_ADULT_PERCENT {
        adult_count = adult_count.saturating_add(1);
    }
    adult_count = adult_count.min(MAX_ADULTS_PER_HOUSEHOLD).min(size);

    let remaining_after_adults = size.saturating_sub(adult_count);
    let max_elders = remaining_after_adults.min(MAX_ELDERS_PER_HOUSEHOLD);
    let elder_roll = stable_index(seed ^ 0x94D0_49BB_1331_11EB, 100);
    let elder_count = if max_elders >= 2
        && elder_roll < TWO_ELDER_PERCENT
        && size.saturating_sub(adult_count) >= 2
    {
        2
    } else if max_elders >= 1 && elder_roll < TWO_ELDER_PERCENT + ONE_ELDER_PERCENT {
        1
    } else {
        0
    };

    HouseholdAgeComposition {
        child_count: size.saturating_sub(adult_count).saturating_sub(elder_count),
        adult_count,
        elder_count,
        ..Default::default()
    }
}

#[cfg(test)]
mod age_composition_tests {
    use super::*;

    #[test]
    fn household_age_composition_respects_adult_and_elder_caps() {
        for home_building in 0..64 {
            for household_id in 0..64 {
                for size in 1..16 {
                    let composition = household_age_composition(home_building, household_id, size);
                    assert!(composition.adult_count <= MAX_ADULTS_PER_HOUSEHOLD);
                    assert!(composition.elder_count <= MAX_ELDERS_PER_HOUSEHOLD);
                    assert_eq!(
                        composition
                            .child_count
                            .saturating_add(composition.adult_count)
                            .saturating_add(composition.elder_count),
                        size
                    );
                }
            }
        }
    }

    #[test]
    fn household_age_composition_keeps_children_with_adults() {
        for home_building in 0..64 {
            for household_id in 0..64 {
                for size in 1..16 {
                    let composition = household_age_composition(home_building, household_id, size);
                    if composition.child_count > 0 {
                        assert!(composition.adult_count > 0);
                    }
                    if size == 1 {
                        assert_eq!(composition.child_count, 0);
                    }
                }
            }
        }
    }

    #[test]
    fn household_member_age_group_matches_composition() {
        for size in 1..16 {
            let composition = household_age_composition(7, 11, size);
            let mut seen = HouseholdAgeComposition::default();
            for member_index in 0..size {
                match household_member_age_group(7, 11, member_index, size) {
                    AGE_CHILD => seen.child_count = seen.child_count.saturating_add(1),
                    AGE_ADULT => seen.adult_count = seen.adult_count.saturating_add(1),
                    AGE_ELDER => seen.elder_count = seen.elder_count.saturating_add(1),
                    _ => unreachable!(),
                }
            }
            assert_eq!(seen, composition);
        }
    }
}
