// SPDX-License-Identifier: GPL-3.0-or-later

//! The city's garbage (`docs/vehicles.md` "Garbage collection"): where each building's bins stand,
//! by [`crate::simulation::buildings::bins`], and how full they are
//! ([`crate::simulation::buildings::bin_fill`]).
//!
//! Everybody's day of garbage goes into the bins of where they live and work once a day, in a
//! sweep over the day that no camera and no truck changes, and stays until a truck takes it. That
//! is saved, and the trucks go by it. Where the bins stand is planned when somebody first looks
//! and kept until the building or its way changes. The plan follows from what is drawn (fences,
//! hedges, trees), so neither the garbage nor the trucks read it: a building without room for all
//! its bins shows their garbage in those that stand ([`SimCore::filled_bin`]).

mod falls;

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, VecDeque};

use godot::prelude::{Vector2, Vector3};

use super::SimCore;
use crate::assets::{AnchorType, MeshPart};
use crate::assets::asset::plan_rectangle;
use crate::nodes::simulation_node::vegetation_api::yard_plants;
use crate::simulation::buildings::allocator::{LandKind, building_local_xz_pos};
use crate::simulation::buildings::bin_fill::{BinStore, FilledBin};
use crate::simulation::buildings::bins::{BinKind, Household, Yard, place_bins, shed_mown};
use crate::simulation::core::handles::Handle;
use crate::simulation::core::scheduler::SLOTS_PER_DAY;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::parcels::hash::mix;
use crate::simulation::save::garbage::SavedGarbage;
use crate::simulation::zoning::ZoneType;

/// The building that takes the garbage.
pub(super) const STATION: &str = "building.government.jateasema";
/// The ground may differ by this much under a row of bins.
const LEVEL_M: f32 = 0.2;
/// How near its middle a bin may stand to a way, a plant and a hedge's middle line.
const WAY_M: f32 = 0.7;
const PLANT_M: f32 = 0.45;
const HEDGE_M: f32 = 0.6;
/// A yard part lower than this is a mat or a marking, and bins may stand on it.
const FLAT_M: f32 = 0.1;
/// A parked car and a lorry at a dock, round the line through their middle.
const CAR_M: (f32, f32) = (2.2, 1.3);
const LORRY_M: (f32, f32) = (5.5, 2.0);
/// Plants are looked for in a square of at most this side about the middle of the land, and of
/// this side by the street for a house, whose bins stand nowhere else.
const PLANTS_M: f32 = 96.0;
const HOUSE_PLANTS_M: f32 = 40.0;
/// The most buildings waiting for a plan; those left out are asked for again.
const MOST_WANTED: usize = 512;
/// How far into a yard a drive is kept free.
const DRIVE_M: f32 = 9.0;
/// Homes in a building of low density that still make it a house.
const HOUSE_HOMES: u32 = 2;

/// A bin or shed on the ground.
#[derive(Clone, Copy, Debug)]
pub(crate) struct StandingBin {
    pub(crate) kind: BinKind,
    pub(crate) at: Vector3,
    pub(crate) yaw: f32,
}

/// Where a building's bins stand, and what it was planned from.
struct Plan {
    stamp: u64,
    kerb: Vector3,
    bins: Vec<StandingBin>,
}

impl Plan {
    // The ground kept mown about the shed, where there is one.
    fn mown(&self) -> Option<[Vector2; 4]> {
        let shed = self.bins.first().filter(|bin| bin.kind == BinKind::Shed)?;
        Some(shed_mown(Vector2::new(shed.at.x, shed.at.z), shed.yaw))
    }

    // The bins that had room, without the shed.
    fn kinds(&self) -> impl Iterator<Item = BinKind> + '_ {
        self.bins.iter().map(|bin| bin.kind).filter(|&kind| kind != BinKind::Shed)
    }
}

/// The plans of the buildings looked at and what is in the bins, by [`SimCore::building_key`].
#[derive(Default)]
pub(crate) struct GarbageBook {
    plans: HashMap<i64, Plan>,
    // A building without one has empty bins. Those of buildings that are gone go once a day.
    stores: HashMap<i64, BinStore>,
    // The buildings and households at the start of the day's sweep.
    sweep: Option<(u64, u64)>,
    // The buildings somebody asked for that have no plan.
    wanted: VecDeque<i64>,
    // Empty falls are righted after midnight when out of sight.
    waiting: Vec<(i64, usize)>,
    in_hand: Vec<(i64, usize)>,
    litter: HashMap<(i64, usize), Vec<f32>>,
}

/// The city's garbage at a time.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct GarbageOverview {
    pub(crate) bins: usize,
    pub(crate) full: usize,
    /// Those with sacks beside them.
    pub(crate) overfull: usize,
    /// The streets with overfull bins, the longest waiting first.
    pub(crate) streets: Vec<NeglectedStreet>,
}

/// A street between two crossings where garbage piles up.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct NeglectedStreet {
    /// The middle of its buildings' kerbs.
    pub(crate) at: Vector2,
    pub(crate) buildings: usize,
    /// The most days since an overfull bin there was emptied.
    pub(crate) days: u32,
}

impl SimCore {
    /// The number of building `i` for as long as it stands, its handle; negative for one so new
    /// that it has none yet. No other building ever has it, and a save keeps it.
    pub(crate) fn building_key(&self, i: usize) -> i64 {
        self.allocator.building_handles.handle(i).to_bits() as i64
    }

    /// The building of `key`, unless it is gone.
    pub(super) fn building_of(&self, key: i64) -> Option<usize> {
        self.allocator.building_handles.resolve(Handle::from_bits(key as u64))
    }

    // The bins of the building of `key` as they stand, once it has some: what is in those its plan
    // had no room for is shared among the others. The store keeps them all, as the time of the
    // plan depends on who looks.
    fn standing_bins(&self, key: i64) -> Option<Cow<'_, BinStore>> {
        let store = self.garbage.stores.get(&key)?;
        let all_stand = |plan: &Plan| store.bins.iter().map(|bin| bin.kind).eq(plan.kinds());
        let Some(plan) = self.garbage.plans.get(&key).filter(|plan| !all_stand(plan)) else {
            return Some(Cow::Borrowed(store));
        };
        let full = store.bins.iter().filter(|bin| bin.is_full()).map(|bin| bin.full_since).min();
        let mut standing = store.clone();
        standing.fit(&plan.kinds().collect::<Vec<_>>(), full.unwrap_or_else(|| self.minutes()));
        Some(Cow::Owned(standing))
    }

    // Before the player handles a bin of `key`, which may not have had its first garbage yet: from
    // now on only those that stand are filled.
    fn keep_standing_bins(&mut self, key: i64) {
        if !self.garbage.stores.contains_key(&key)
            && let Some(i) = self.building_of(key)
        {
            self.garbage_store(i);
        }
        if let Some(Cow::Owned(standing)) = self.standing_bins(key) {
            self.garbage.stores.insert(key, standing);
        }
    }

    /// The indices of the buildings with their middle in the square from `low` to `high`.
    /// O(buildings of the 512 m chunks it touches).
    pub(crate) fn buildings_in(&self, low: Vector2, high: Vector2) -> Vec<usize> {
        let chunk = |p: Vector2| RegionGraph::get_chunk_coords(Vector3::new(p.x, 0.0, p.y));
        let (from, to) = (chunk(low), chunk(high));
        let mut found = Vec::new();
        for x in from.0..=to.0 {
            for z in from.1..=to.1 {
                let indices = self.allocator.building_chunks.get(&(x, z));
                found.extend(indices.into_iter().flatten().copied().filter(|&i| {
                    let b = &self.allocator.buildings[i];
                    (low.x..high.x).contains(&b.center_x) && (low.y..high.y).contains(&b.center_y)
                }));
            }
        }
        found.sort_unstable();
        found
    }

    /// Where the kerb and the bins of building `i` are, the bins empty where it has none. Planned
    /// anew when something it was planned from changed.
    pub(crate) fn garbage_of(&mut self, i: usize) -> (i64, Vector3, &[StandingBin]) {
        let key = self.building_key(i);
        let stamp = self.garbage_stamp(i);
        if self.garbage.plans.get(&key).is_none_or(|plan| plan.stamp != stamp) {
            let (kerb, bins) = plan(self, i).unwrap_or_default();
            let new = Plan { stamp, kerb, bins };
            let mown = new.mown();
            let old = self.garbage.plans.insert(key, new);
            for k in 0..old.as_ref().map_or(0, |old| old.bins.len()) {
                self.garbage.litter.remove(&(key, k));
            }
            let before = old.and_then(|old| old.mown());
            if mown != before {
                for quad in before.into_iter().chain(mown) {
                    self.invalidate_vegetation_over(bounds(&quad));
                }
            }
        }
        let plan = &self.garbage.plans[&key];
        (key, plan.kerb, &plan.bins)
    }

    /// The ground kept mown about the sheds that reach into the square from `low` to `high`, of
    /// the buildings planned so far; a later plan restales the patches it touches.
    /// O(buildings of the 512 m chunks within [`PLANTS_M`]).
    pub(crate) fn shed_lawns(&self, low: Vector2, high: Vector2) -> Vec<[Vector2; 4]> {
        let reach = Vector2::splat(PLANTS_M);
        (self.buildings_in(low - reach, high + reach).into_iter())
            .filter_map(|i| self.garbage.plans.get(&self.building_key(i))?.mown())
            .filter(|quad| {
                let (from, to) = bounds(quad);
                from.x <= high.x && from.y <= high.y && to.x >= low.x && to.y >= low.y
            })
            .collect()
    }

    /// Whether building `i` has a plan that still holds, so that [`Self::garbage_of`] is O(1). One
    /// without gets it from [`Self::plan_wanted_garbage`] soon.
    pub(crate) fn garbage_is_planned(&mut self, i: usize) -> bool {
        let key = self.building_key(i);
        if (self.garbage.plans.get(&key)).is_some_and(|plan| plan.stamp == self.garbage_stamp(i)) {
            return true;
        }
        let wanted = &mut self.garbage.wanted;
        if wanted.len() < MOST_WANTED && !wanted.contains(&key) {
            wanted.push_back(key);
        }
        false
    }

    /// Plans the bins of the building asked for first, on the simulation's thread, as it takes
    /// some milliseconds.
    pub(super) fn plan_wanted_garbage(&mut self) {
        let Some(key) = self.garbage.wanted.pop_front() else {
            return;
        };
        self.prepare_site_queries();
        if let Some(i) = self.building_of(key) {
            self.garbage_of(i);
        }
    }

    /// For each of `across` by `across` squares of `side_m`, a power of two, from `corner`, one of
    /// its multiples, x first: a number that changes when a building there comes, goes or changes so
    /// that its bins may stand elsewhere. Needs [`Self::prepare_site_queries`]. O(buildings of the
    /// 512 m chunks they touch), once for them all.
    pub(crate) fn garbage_ground_stamps(&self, corner: Vector2, side_m: f32, across: usize) -> Vec<i64> {
        let mut stamps = vec![0_u64; across * across];
        for i in self.buildings_in(corner, corner + Vector2::splat(side_m * across as f32)) {
            let b = &self.allocator.buildings[i];
            let square = (Vector2::new(b.center_x, b.center_y) / side_m).floor() - corner / side_m;
            let stamp = &mut stamps[square.y as usize * across + square.x as usize];
            *stamp = mix(mix(*stamp ^ self.building_key(i) as u64) ^ self.garbage_stamp(i));
        }
        stamps.into_iter().map(|stamp| stamp as i64).collect()
    }

    // Changes when the plan of building `i` may.
    fn garbage_stamp(&self, i: usize) -> u64 {
        let building = &self.allocator.buildings[i];
        let mut stamp = u64::from(building.build_generation)
            ^ (u64::from(building.is_under_construction()) << 40);
        let mut add = |bits: u32| stamp = mix(stamp ^ u64::from(bits));
        if let Some(site) = self.allocator.building_sites.get(i) {
            for p in &site.lot_footprint_world {
                add(p.x.to_bits());
                add(p.y.to_bits());
            }
            add(site.surfaces.len() as u32);
        }
        if let Some(entrance) = self.allocator.entrances.get(i) {
            add(entrance.curb_pos.x.to_bits());
            add(entrance.curb_pos.y.to_bits());
        }
        add(self.allocator.walk_ways.way(i).len() as u32);
        for corner in self.yard_part_boxes(i).flatten() {
            add(corner.x.to_bits());
            add(corner.y.to_bits());
        }
        stamp
    }

    // The ground under each yard part of building `i` (`MeshPart::yard`: a bike shelter, a bench, a
    // lamp), its plan box where it stands, without the flat ones. The site's walls hold only the
    // part's footprint, a lamp's post without its hood. O(parts).
    fn yard_part_boxes(&self, i: usize) -> impl Iterator<Item = [Vector2; 4]> + '_ {
        let building = &self.allocator.buildings[i];
        let entry = self.allocator.registry.get(&building.asset_id);
        entry.into_iter().flat_map(move |entry| {
            let front = entry.manifest.building_frontage_forward();
            let stands = |part: &&MeshPart| {
                let height = part.imported_bounds.map_or(0.0, |[low, high]| high[1] - low[1]);
                part.yard && height * part.scale >= FLAT_M
            };
            (entry.manifest.mesh_parts.iter().filter(stands).filter_map(plan_rectangle)).map(
                move |[[x0, z0], [x1, z1]]| {
                    [[x0, z0], [x1, z0], [x1, z1], [x0, z1]]
                        .map(|[x, z]| building_local_xz_pos(building, [x, 0.0, z], front))
                },
            )
        })
    }

    // Bin `place` of the plan of the building of `key`, whose shed is the first where it has one.
    pub(crate) fn filled_bin(&self, key: i64, place: usize) -> Option<FilledBin> {
        self.standing_bins(key)?.bins.get(place.checked_sub(self.sheds(key))?).copied()
    }

    /// The bins of the building of `key` as the trucks count them, whether they were looked at or
    /// not; none where it has none yet.
    pub(super) fn stored_bins(&self, key: i64) -> &[FilledBin] {
        self.garbage.stores.get(&key).map_or(&[], |store| &store.bins)
    }

    /// Where building `i`'s bins are brought to a truck: the street's end of its way.
    pub(super) fn bins_kerb(&self, i: usize) -> Option<Vector2> {
        let entrance = self.allocator.entrances.get(i).filter(|e| e.edge_idx != usize::MAX)?;
        let paved = self.allocator.walk_ways.way(i);
        Some(if paved.len() > 1 { *paved.last()? } else { entrance.curb_pos })
    }

    /// A truck empties bin `k` of [`Self::stored_bins`] of the building of `key`.
    pub(super) fn truck_empties(&mut self, key: i64, k: usize) {
        let (now, sheds) = (self.minutes(), self.sheds(key));
        if let Some(store) = self.garbage.stores.get_mut(&key) {
            store.empty(k, now);
            self.garbage.litter.remove(&(key, k + sheds));
        }
    }

    fn sheds(&self, key: i64) -> usize {
        let plan = self.garbage.plans.get(&key);
        usize::from(plan.is_some_and(|p| p.bins.first().is_some_and(|b| b.kind == BinKind::Shed)))
    }

    /// Whether a helper can collect this bin, including a partial spill.
    pub(crate) fn bin_is_full(&self, key: i64, place: usize) -> bool {
        self.filled_bin(key, place).is_some_and(|bin| bin.is_ready())
    }

    /// The sacks beside bin `place` of the building of `key`, and what it fills of a truck.
    pub(crate) fn bin_sacks_and_load(&self, key: i64, place: usize) -> (u32, u32) {
        self.filled_bin(key, place).map_or((0, 0), |bin| (bin.sacks(), bin.load()))
    }

    /// Whether a city truck is to come for the bins of `key`: one has been full for `wait` minutes,
    /// or spilled for an hour.
    pub(super) fn bins_are_due(&self, key: i64, wait: u32) -> bool {
        let now = self.minutes();
        self.garbage.stores.get(&key).is_some_and(|store| store.bins.iter().any(|b| b.is_due(now, wait)))
    }

    /// The player empties bin `place` of the building of `key`.
    pub(crate) fn empty_bin(&mut self, key: i64, place: usize) {
        self.keep_standing_bins(key);
        let (now, sheds) = (self.minutes(), self.sheds(key));
        if let Some((store, k)) = self.garbage.stores.get_mut(&key).zip(place.checked_sub(sheds)) {
            store.empty(k, now);
            self.garbage.litter.remove(&(key, place));
        }
    }

    // Minutes since the first day began.
    pub(super) fn minutes(&self) -> u32 {
        self.time.day_index * 1_440 + u32::from(self.time.minute_of_day)
    }

    // The bins of building `i`, empty ones where it had none yet; `None` where it has none.
    fn garbage_store(&mut self, i: usize) -> Option<&mut BinStore> {
        let (key, now) = (self.building_key(i), self.minutes());
        if key < 0 {
            return None;
        }
        let Some(who) = household(self, i) else {
            self.garbage.stores.remove(&key);
            return None;
        };
        let empty = || BinStore::new(who, key as u64, now);
        let store = self.garbage.stores.entry(key).or_insert_with(empty);
        store.belong_to(who, key as u64, now);
        Some(store)
    }

    /// Slot `slot`'s share of the day's garbage: that of its part of the households, at home, and
    /// of the workers of its part of the buildings. Somebody moved in the sweep's order by a
    /// removal may miss a day. O((households + buildings) / slots per day), and O(buildings) once a
    /// day for those that are gone.
    pub(super) fn throw_garbage_away(&mut self, slot: u64) {
        let chunk = slot % SLOTS_PER_DAY;
        self.allocator.building_handles.register_appended(self.allocator.buildings.len());
        let live = (self.allocator.buildings.len(), self.households.households.len());
        if chunk == 0 {
            self.garbage.sweep = None;
            if self.garbage.stores.len() > live.0 {
                let handles = &self.allocator.building_handles;
                self.garbage.stores.retain(|&key, _| {
                    handles.resolve(Handle::from_bits(key as u64)).is_some()
                });
            }
        }
        let (buildings, households) =
            *self.garbage.sweep.get_or_insert((live.0 as u64, live.1 as u64));
        let part = |count: u64, live: usize| {
            let at = |chunk: u64| ((chunk * count / SLOTS_PER_DAY) as usize).min(live);
            at(chunk)..at(chunk + 1)
        };
        let now = self.minutes();
        for i in part(buildings, live.0) {
            let workers = self.allocator.buildings[i].worker_count;
            if let Some(store) = self.garbage_store(i) {
                store.throw_away(0, workers, now);
            }
        }
        for h in part(households, live.1) {
            let home = &self.households.households[h];
            let (i, residents) = (home.home_building_id, u32::from(home.member_count));
            if i < live.0
                && let Some(store) = self.garbage_store(i)
            {
                store.throw_away(residents, 0, now);
            }
        }
    }

    /// The bins as a save keeps them. O(buildings).
    pub(crate) fn saved_garbage(&self) -> SavedGarbage {
        let stores = (0..self.allocator.buildings.len())
            .filter_map(|i| Some((i, self.garbage.stores.get(&self.building_key(i))?.clone())))
            .collect();
        SavedGarbage {
            sweep: self.garbage.sweep,
            stores,
        }
    }

    /// Puts back the bins of a loaded city; those of a save without them are filled by chance.
    /// O(buildings + households).
    pub(crate) fn adopt_loaded_garbage(&mut self, saved: Option<SavedGarbage>) {
        self.garbage = GarbageBook::default();
        if let Some(saved) = saved {
            for (i, store) in &saved.stores {
                for (k, bin) in store.bins.iter().enumerate() {
                    if bin.fall.is_some_and(|f| !f.spilled()) {
                        self.garbage.waiting.push((self.building_key(*i), k));
                    }
                }
            }
            self.garbage.sweep = saved.sweep;
            self.garbage.stores = (saved.stores.into_iter())
                .map(|(i, store)| (self.building_key(i), store))
                .collect();
            return;
        }
        let mut residents = vec![0; self.allocator.buildings.len()];
        for home in &self.households.households {
            if let Some(count) = residents.get_mut(home.home_building_id) {
                *count += u32::from(home.member_count);
            }
        }
        let now = self.minutes();
        for (i, residents) in residents.into_iter().enumerate() {
            let (key, workers) = (self.building_key(i) as u64, self.allocator.buildings[i].worker_count);
            if let Some(store) = self.garbage_store(i) {
                store.fill_by_chance(key, residents, workers, now);
            }
        }
    }

    /// The bins of building `i` for its card: how many, how many are full, and the days since the
    /// longest overfull one was emptied. `None` where it has none.
    pub(crate) fn garbage_card(&mut self, i: usize) -> Option<(usize, usize, Option<u32>, bool)> {
        // It is planned if nobody looked before, as one may have no room for its bins.
        self.garbage_is_planned(i);
        let store = self.standing_bins(self.building_key(i))?;
        let full = store.bins.iter().filter(|bin| bin.is_full()).count();
        (!store.bins.is_empty()).then(|| {
            let spilled = store.bins.iter().any(FilledBin::spilled);
            (store.bins.len(), full, store.days_overfull(self.minutes()), spilled)
        })
    }

    /// Whether garbage lies beside a bin of building `i` that has been full for `days`
    /// ([`FilledBin::is_left`]), by the bins as the trucks count them, so that no camera changes a
    /// household's happiness (`CIV-03`). O(its bins).
    pub(crate) fn garbage_is_left(&self, i: usize, days: u32) -> bool {
        let now = self.minutes();
        self.stored_bins(self.building_key(i)).iter().any(|bin| bin.is_left(days, now))
    }

    /// How the city's garbage stands. O(buildings), for when somebody asks.
    pub(crate) fn garbage_overview(&self) -> GarbageOverview {
        let now = self.minutes();
        let mut overview = GarbageOverview::default();
        let mut streets: BTreeMap<usize, NeglectedStreet> = BTreeMap::new();
        for i in 0..self.allocator.buildings.len() {
            let Some(store) = self.standing_bins(self.building_key(i)) else {
                continue;
            };
            overview.bins += store.bins.len();
            overview.full += store.bins.iter().filter(|bin| bin.is_full()).count();
            overview.overfull += store.bins.iter().filter(|bin| bin.sacks() > 0).count();
            let entrance = self.allocator.entrances.get(i).filter(|e| e.edge_idx != usize::MAX);
            if let Some((days, entrance)) = store.days_overfull(now).zip(entrance) {
                let street = streets.entry(entrance.edge_idx).or_default();
                street.buildings += 1;
                street.days = street.days.max(days);
                street.at += entrance.curb_pos;
            }
        }
        overview.streets = streets.into_values().collect();
        for street in &mut overview.streets {
            street.at /= street.buildings as f32;
        }
        (overview.streets).sort_by_key(|street| std::cmp::Reverse((street.days, street.buildings)));
        overview
    }

    /// Buildings with a spill or a bin left full for `min_days` or longer: each
    /// one's index, its street's edge and the days since that bin was emptied. O(buildings).
    pub(crate) fn neglected_buildings(&self, min_days: u32) -> Vec<(usize, usize, u32)> {
        let now = self.minutes();
        let entrances = &self.allocator.entrances;
        (entrances.iter().enumerate())
            .filter(|(_, entrance)| entrance.edge_idx != usize::MAX)
            .filter_map(|(i, entrance)| {
                let store = self.standing_bins(self.building_key(i))?;
                if store.bins.iter().any(FilledBin::spilled) {
                    return Some((i, entrance.edge_idx, store.days_overfull(now).unwrap_or(0)));
                }
                let is_left = store.bins.iter().any(|bin| bin.is_left(min_days, now));
                is_left.then_some((i, entrance.edge_idx, store.days_overfull(now)?))
            })
            .collect()
    }

    /// The indices of the city's waste stations. O(buildings).
    pub(crate) fn waste_stations(&self) -> impl Iterator<Item = usize> + '_ {
        self.finished(STATION)
    }

    /// The indices of the finished buildings of `asset`, whatever pack it is from. O(buildings).
    pub(super) fn finished(&self, asset: &'static str) -> impl Iterator<Item = usize> + '_ {
        (self.allocator.buildings.iter().enumerate())
            .filter(move |(_, b)| !b.is_under_construction() && b.asset_id.ends_with(asset))
            .map(|(i, _)| i)
    }
}

fn bounds(points: &[Vector2]) -> (Vector2, Vector2) {
    points.iter().fold(
        (Vector2::splat(f32::MAX), Vector2::splat(f32::MIN)),
        |(low, high), &p| (low.coord_min(p), high.coord_max(p)),
    )
}

// Who lives or works in building `i`, or `None` for one without bins.
fn household(core: &SimCore, i: usize) -> Option<Household> {
    let building = &core.allocator.buildings[i];
    if building.is_under_construction() {
        return None;
    }
    let entry = core.allocator.registry.get(&building.asset_id)?;
    let data = entry.manifest.building.as_ref()?;
    match building.zone_type {
        ZoneType::Residential if data.density.as_deref() == Some("high") => Some(Household::Flats),
        ZoneType::Residential if data.household_capacity.unwrap_or(1) <= HOUSE_HOMES => {
            Some(Household::House)
        }
        ZoneType::Residential => Some(Household::Row),
        ZoneType::None => None,
        _ => Some(Household::Business),
    }
}

// The bins of building `i` where it stands now. O(its plants + its parts + `place_bins`).
fn plan(core: &SimCore, i: usize) -> Option<(Vector3, Vec<StandingBin>)> {
    let who = household(core, i)?;
    let building = &core.allocator.buildings[i];
    let client = core.allocator.building_sites.get(i)?;
    let entrance = core.allocator.entrances.get(i)?;
    if entrance.edge_idx == usize::MAX {
        return None;
    }
    let land: Vec<Vector2> = match building.parcel_id.kind() {
        LandKind::Built(id) => (core.parcels.built().get(id)?.polygon.iter())
            .map(|p| Vector2::new(p[0] as f32, p[1] as f32) * 0.001)
            .collect(),
        _ => client.lot_footprint_world.to_vec(),
    };
    let straight = [entrance.door_pos, entrance.curb_pos];
    let paved = core.allocator.walk_ways.way(i);
    let way = if paved.len() > 1 { paved } else { &straight };
    let mut keep_off: Vec<_> = way.windows(2).map(|p| (p[0], p[1], WAY_M)).collect();
    if let Some(site) = core.allocator.site_of(i) {
        let front = site.asset.manifest.building_frontage_forward();
        for anchor in site.anchors.iter() {
            let ([x, y, z], [fx, _, fz]) = (anchor.position, anchor.forward);
            let at = |ahead: f32| {
                building_local_xz_pos(building, [x + fx * ahead, y, z + fz * ahead], front)
            };
            let (from, to, round) = match anchor.anchor_type {
                AnchorType::Parking => (-CAR_M.0, CAR_M.0, CAR_M.1),
                AnchorType::LoadingBay | AnchorType::AmbulanceBay => {
                    (-LORRY_M.0, LORRY_M.0, LORRY_M.1)
                }
                AnchorType::LoadingDoor => (0.0, 2.0 * LORRY_M.0, LORRY_M.1),
                AnchorType::Entrance | AnchorType::ServiceDoor => (0.0, 2.0, 1.0),
                // A house's drive is paved, and paving is left free there.
                AnchorType::Driveway if who != Household::House => {
                    (0.0, DRIVE_M, anchor.width_m.unwrap_or(3.0) * 0.5 + 0.3)
                }
                AnchorType::Driveway | AnchorType::Helipad => continue,
            };
            keep_off.push((at(from), at(to), round));
        }
    }
    let (low, high) = bounds(&land);
    let span = (high.x - low.x).max(high.y - low.y).min(PLANTS_M);
    let plants = if who == Household::House {
        let middle = *way.last()? - client.front_dir * (HOUSE_PLANTS_M * 0.4);
        yard_plants(core, middle - Vector2::splat(HOUSE_PLANTS_M * 0.5), HOUSE_PLANTS_M)
    } else {
        yard_plants(core, (low + high - Vector2::splat(span)) * 0.5, span)
    };
    keep_off.extend(plants.stems.iter().map(|&at| (at, at, PLANT_M)));
    keep_off.extend(plants.hedges.iter().map(|&(a, b)| (a, b, HEDGE_M)));
    let props: Vec<_> = core.yard_part_boxes(i).collect();
    let yard = Yard {
        land: &land,
        paving: client.surfaces.iter().map(|s| &s.vertices_world[..]).collect(),
        walls: client.yard_walls().chain(props.iter().map(|quad| &quad[..])).collect(),
        keep_off,
        kerb: *way.last()?,
        out: client.front_dir.try_normalized()?,
    };
    let height = |at: Vector2| core.get_world_surface_height_internal(at);
    let key = core.building_key(i) as u64;
    let bins = place_bins(&yard, who, key, |quad| {
        if quad.iter().any(|&p| core.lot_fences.clearance.covers_point(p)) {
            return false;
        }
        let heights = quad.map(height);
        let (low, high) = (heights.iter()).fold((f32::MAX, f32::MIN), |(a, b), &h| (a.min(h), b.max(h)));
        high - low <= LEVEL_M
    });
    if bins.is_empty() {
        return None;
    }
    // The bins of a shed stand on its floor.
    let floor = (bins[0].kind == BinKind::Shed).then(|| height(bins[0].at));
    let standing = (bins.into_iter())
        .map(|bin| {
            let y = floor.unwrap_or_else(|| height(bin.at));
            StandingBin {
                kind: bin.kind,
                at: Vector3::new(bin.at.x, y, bin.at.y),
                yaw: bin.yaw,
            }
        })
        .collect();
    let kerb = *way.last()?;
    Some((Vector3::new(kerb.x, height(kerb), kerb.y), standing))
}
