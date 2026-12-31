// SPDX-License-Identifier: GPL-3.0-or-later

//! The vehicle catalogue (`RENDER-65`, docs/vehicles.md "Renderer"): the `[vehicle]` assets of
//! the loaded packs as the renderer draws them. Presentation only: the simulation never reads it,
//! and nothing of it is saved.
//!
//! - **Models** are sorted by qualified asset id, those outside ordinary traffic last, and each **look** is one model in one albedo
//!   variant. A car's drawn bucket is `look * 4 + tier`, so a `u8` key holds [`MAX_LOOKS`].
//! - **Which look and paint a vehicle gets** is a stable hash of its identity inside its body
//!   class ([`VehicleCatalogue::pick`]): the simulation's vehicle type says only car, delivery
//!   van or freight truck ([`drawn_class`]).
//!   Moving and parked cars call the same function with the same identity, so a car keeps its
//!   look across the handoff. Another pack reshuffles the looks and changes no simulation result.
//! - **Tiers** switch at the asset's `[[lods]]` starts, read once here; the snapshot compares a
//!   car's squared distance to them, one comparison chain per posed car ([`Self::tier`]).
//! - **The runtime frame**: cars point their local `-Z` along travel, so every model is turned
//!   half a turn about `Y` at load (`x` and `z` negated); the facts handed out here are in that
//!   turned frame. The contract's frame has the nose at `+Z`.
//!
//! Built when packs load: O(vehicle assets × (wheels + lamps + paints)) plus O(assets log assets)
//! for the order. A pick is O(models of the class + paints) with no allocation.

use crate::assets::{
    AssetRegistry, BodyClass, LampGroup, VehicleClass, VehicleData, VehicleFamily, VehicleLamp,
};
use crate::nodes::sim::render::train_follow::{Follower, Train, bucket_key};
use crate::nodes::sim::render::vehicle_ground::VehicleGroundSupport;
use glam::Vec3;
use godot::prelude::Vector3;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use crate::simulation::economy::agents::{
    VEHICLE_AMBULANCE, VEHICLE_FORWARDER, VEHICLE_HARVESTER, VEHICLE_HEARSE, VEHICLE_GARBAGE_TRUCK,
    VEHICLE_SWEEPER, fetch_base, hearse_identity,
};

/// Looks a `u8` bucket key holds at four tiers each.
pub(crate) const MAX_LOOKS: usize = 64;
/// Tiers a model has.
pub(crate) const TIERS: usize = crate::assets::VEHICLE_TIERS;
/// The instance's lamp bit (`custom.z`) for "lights on" (driving): the shader lights tail, low
/// beam and marker lenses by it at night. The brake, indicator and reverse bits are
/// [`super::vehicle_signals`]'s (`RENDER-66`); high beam stays zero (`RENDER-67`).
pub(crate) const LAMP_LIGHTS_ON: u32 = 1;
/// The beacon of one of the city's own vehicles at work: an ambulance's blue, any other's yellow.
pub(crate) const LAMP_BEACON: u32 = 64;
/// The instance's bit beside the lamps' that hides the model's `load` part (`RENDER-101`): a
/// truck and trailer on its way back empty.
pub(crate) const LOAD_HIDDEN: u32 = 128;

/// One drawable model.
pub(crate) struct CatalogueModel {
    /// `pack_id:asset_id`.
    pub(crate) id: String,
    /// The asset's folder.
    pub(crate) directory: String,
    /// Length, width and height, metres.
    pub(crate) size: [f32; 3],
    /// Tier files, relative to the folder, `LOD0` first.
    pub(crate) tiers: [String; TIERS],
    // Squared tier starts from LOD1 on, metres².
    tier_starts_sq: [f32; TIERS - 1],
    /// Tier starts, metres, `LOD0` (0) first.
    pub(crate) tier_starts_m: [f32; TIERS],
    /// The asset's facts (wheels and lenses in the contract frame).
    pub(crate) data: VehicleData,
    /// Palette in linear colour, at most 64.
    pub(crate) palette: Vec<[f32; 3]>,
    /// The steering and the fixed axle along the nose (`RENDER-66`), `None` without both.
    pub(crate) axles: Option<Axles>,
    /// The radius the wheels roll with, metres: the first wheel's (the pilot pair's wheels are
    /// all one size); 0 without wheels.
    pub(crate) wheel_radius_m: f32,
    /// Where a follower's `eye` is pinned, in the turned frame.
    pub(crate) tow: Option<[f32; 3]>,
    /// Where it is pinned to its leader's `tow`, in the turned frame; every towed class has one.
    pub(crate) eye: Option<[f32; 3]>,
    /// The models it tows, nearest first; empty when one of them has no model here.
    pub(crate) towed: Vec<u8>,
    // Palette weights.
    paint: Weights,
    // The number of albedo variants.
    variants: Divisor,
    first_look: u8,
}

/// Where a model's axles sit along its length, metres from the body centre toward the nose
/// (the contract frame's `z`): the mean of the steering wheels' centres and of the others'.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Axles {
    pub(crate) front_m: f32,
    pub(crate) rear_m: f32,
}

impl Axles {
    // From a model's wheels; `None` unless some steer and some do not, front ahead of rear.
    fn of(wheels: &[crate::assets::VehicleWheel]) -> Option<Self> {
        let mean = |steer: bool| {
            let (sum, count) = wheels
                .iter()
                .filter(|wheel| wheel.steer == steer)
                .fold((0.0, 0), |(sum, count), wheel| (sum + wheel.centre[2], count + 1));
            (count > 0).then(|| sum / count as f32)
        };
        let (front_m, rear_m) = (mean(true)?, mean(false)?);
        (front_m > rear_m).then_some(Self { front_m, rear_m })
    }

    /// Front axle to rear axle, metres.
    pub(crate) fn wheelbase_m(self) -> f32 {
        self.front_m - self.rear_m
    }
}

/// One model in one albedo variant.
pub(crate) struct Look {
    pub(crate) model: u8,
    pub(crate) variant: u8,
}

/// What a vehicle is drawn as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DrawnVehicle {
    pub(crate) look: u8,
    pub(crate) model: u8,
    pub(crate) paint: u8,
    /// The indicator blink's phase offset, 0 to 15.
    pub(crate) blink: u8,
}

impl DrawnVehicle {
    /// The instance custom data's look word (`custom.w`): 6 paint bits, then 4 blink bits, 10 bits
    /// in all. The Compatibility renderer keeps custom data as half floats (`RENDER-70`), exact
    /// only for whole numbers to 2048, so the lamp bits travel apart in `custom.z`.
    pub(crate) fn word(self) -> f32 {
        (u32::from(self.paint) & 63 | u32::from(self.blink & 15) << 6) as f32
    }

    /// The instance's custom data as the snapshot gives it: the front wheels' steer target
    /// (`RENDER-66`), a zero the frame job replaces with the wheels' roll, the 8 lamp bits, the
    /// look word.
    pub(crate) fn custom(self, steer: f32, lamps: u32) -> [f32; 4] {
        [steer, 0.0, (lamps & 0xff) as f32, self.word()]
    }
}

/// Weights are kept as whole parts of this, so a pick is exact integer arithmetic.
const WEIGHT_SCALE: f64 = 1_000_000.0;

/// The drawable models and looks of the loaded packs.
#[derive(Default)]
pub(crate) struct VehicleCatalogue {
    /// Counts catalogue rebuilds: a renderer whose meshes are of another revision rebuilds them.
    pub(crate) revision: u64,
    pub(crate) models: Vec<CatalogueModel>,
    pub(crate) looks: Vec<Look>,
    // The looks that tow others (`RENDER-101`).
    trains: Arc<Vec<Train>>,
    // Per body class (index `BodyClass as usize`): spawn weights and model indices.
    classes: [ClassModels; BodyClass::COUNT],
    // The hearses (`VehicleFamily::Hearse`), in no body class's list: only a hearse draws them.
    hearses: ClassModels,
    // The garbage truck's model ([`GARBAGE_TRUCK`]), where a pack has it.
    garbage_truck: Option<u8>,
    // What a street sweeper draws, if it is there.
    sweeper: Option<u8>,
    // The first model of the vehicle class `ambulance`, if a pack has one.
    ambulance: Option<u8>,
}

// A body class's models and their spawn weights.
#[derive(Default)]
struct ClassModels {
    weights: Weights,
    models: Vec<u8>,
}

// Weights as cumulative whole parts of `WEIGHT_SCALE`, with their total as a `Divisor`.
#[derive(Default)]
struct Weights {
    cumulative: Vec<u64>,
    total: Divisor,
}

impl Weights {
    fn push(&mut self, weight: f32) {
        let sum = self.cumulative.last().map_or(0, |&sum| sum) + weight_parts(weight);
        self.cumulative.push(sum);
        self.total = Divisor::new(sum);
    }

    // The index whose cumulative range holds `hash` modulo the total. O(entries), a handful.
    fn pick(&self, hash: u64) -> usize {
        let point = self.total.rem(hash);
        self.cumulative
            .iter()
            .take_while(|&&sum| sum <= point)
            .count()
    }
}

// `x % d` for a divisor fixed when packs load, exactly, without a hardware division: a pick runs
// for every drawn and every rebuilt parked car each frame. With `m = (2^64 - 1) / d` the
// quotient estimate `x m / 2^64` is never above `x / d` and less than three below it, so the
// remainder needs at most two corrections.
#[derive(Clone, Copy, Debug)]
struct Divisor {
    d: u64,
    m: u64,
}

impl Divisor {
    // The divisor `d`, 1 for 0.
    fn new(d: u64) -> Self {
        let d = d.max(1);
        Self { d, m: u64::MAX / d }
    }

    // `x % d`. O(1).
    fn rem(self, x: u64) -> u64 {
        let q = ((u128::from(x) * u128::from(self.m)) >> 64) as u64;
        let mut r = x - q * self.d;
        while r >= self.d {
            r -= self.d;
        }
        r
    }
}

impl Default for Divisor {
    fn default() -> Self {
        Self::new(1)
    }
}

impl VehicleCatalogue {
    /// The catalogue of every vehicle asset in `registry`, by qualified id. A model whose looks
    /// would pass [`MAX_LOOKS`] is left out (and logged).
    pub(crate) fn from_registry(registry: &AssetRegistry) -> Self {
        let mut ids: Vec<&str> = registry
            .qualified_ids()
            .filter(|id| registry.get(id).is_some_and(|e| e.manifest.vehicle.is_some()))
            .collect();
        // Those that never drive by themselves come last, so the first look is an ordinary car.
        ids.sort_unstable_by_key(|id| {
            let vehicle = registry.get(id).and_then(|e| e.manifest.vehicle.as_ref());
            (vehicle.is_some_and(|v| v.spawn_weight == 0.0), *id)
        });
        let mut catalogue = Self::default();
        for id in ids {
            let entry = registry.get(id).expect("listed above");
            let data = entry.manifest.vehicle.clone().expect("a vehicle");
            if catalogue.looks.len() + data.variants.len() > MAX_LOOKS {
                crate::debug_log!("init", "vehicle {id} left out: more than {MAX_LOOKS} looks");
                continue;
            }
            let model = catalogue.models.len() as u8;
            let lods = &entry.manifest.lods;
            let tiers = std::array::from_fn(|tier| lods[tier].file.clone());
            let tier_starts_m: [f32; TIERS] = std::array::from_fn(|tier| lods[tier].distance_min_m);
            let first_look = catalogue.looks.len() as u8;
            for variant in 0..data.variants.len() {
                catalogue.looks.push(Look {
                    model,
                    variant: variant as u8,
                });
            }
            let palette = if data.paints.is_empty() {
                default_palette(data.body_class)
            } else {
                data.paints.iter().map(|p| (p.colour, p.weight)).collect()
            };
            if data.spawn_weight > 0.0 {
                let class = if data.vehicle_family == VehicleFamily::Hearse {
                    &mut catalogue.hearses
                } else {
                    &mut catalogue.classes[data.body_class as usize]
                };
                class.weights.push(data.spawn_weight);
                class.models.push(model);
            }
            if id.ends_with(GARBAGE_TRUCK) {
                catalogue.garbage_truck.get_or_insert(model);
            }
            if id.ends_with(SWEEPER) {
                catalogue.sweeper.get_or_insert(model);
            }
            if data.vehicle_class == VehicleClass::Ambulance {
                catalogue.ambulance.get_or_insert(model);
            }
            let mut paint = Weights::default();
            palette.iter().for_each(|&(_, weight)| paint.push(weight));
            catalogue.models.push(CatalogueModel {
                id: id.to_owned(),
                directory: entry.asset_dir.clone(),
                size: [data.length_m, data.width_m, data.height_m],
                tiers,
                tier_starts_sq: std::array::from_fn(|t| tier_starts_m[t + 1] * tier_starts_m[t + 1]),
                tier_starts_m,
                paint,
                variants: Divisor::new(data.variants.len() as u64),
                palette: palette.iter().map(|&(c, _)| c.map(srgb_to_linear)).collect(),
                axles: Axles::of(&data.wheels),
                wheel_radius_m: data.wheels.first().map_or(0.0, |wheel| wheel.radius_m),
                tow: data.tow.map(turned),
                eye: data.eye.map(turned),
                towed: Vec::new(),
                data,
                first_look,
            });
        }
        catalogue.resolve_towed();
        catalogue
    }

    // Each leader's `towed` asset ids, of its own pack, as model indices. O(models x towed), once a load.
    fn resolve_towed(&mut self) {
        for index in 0..self.models.len() {
            let model = &self.models[index];
            let Some((pack, _)) = model.id.split_once(':') else {
                continue;
            };
            let find = |asset: &String| {
                let id = format!("{pack}:{asset}");
                self.models.iter().position(|m| m.id == id).map(|found| found as u8)
            };
            let towed: Option<Vec<u8>> = model.data.towed.iter().map(find).collect();
            self.models[index].towed = towed.unwrap_or_default();
        }
        self.trains = Arc::new((0..self.looks.len()).filter_map(|look| self.train(look)).collect());
    }

    // What look `look` tows: each follower in the truck's albedo variant, or its last.
    fn train(&self, look: usize) -> Option<Train> {
        let Look { model, variant } = self.looks[look];
        let leader = &self.models[usize::from(model)];
        let followers = leader.towed.iter().map(|&towed| {
            let unit = &self.models[usize::from(towed)];
            let last = unit.data.variants.len() as u8 - 1;
            Some(Follower {
                look: unit.first_look + variant.min(last),
                eye: Vec3::from_array(unit.eye?),
                tow: unit.tow.map_or(Vec3::ZERO, Vec3::from_array),
            })
        });
        let followers: Vec<Follower> = followers.collect::<Option<_>>()?;
        (!followers.is_empty()).then_some(Train {
            look: look as u8,
            tow: Vec3::from_array(leader.tow?),
            followers,
        })
    }

    /// The trains, when a truck of one is among the drawn cars `ids` (by bucket key); else
    /// `None`, and the frame job draws no follower. O(leader looks × tiers), no allocation.
    pub(crate) fn trains_drawn(&self, ids: &HashMap<u8, Vec<i64>>) -> Option<Arc<Vec<Train>>> {
        let drawn = |train: &Train| {
            (0..TIERS).any(|tier| {
                ids.get(&bucket_key(train.look, tier)).is_some_and(|ids| !ids.is_empty())
            })
        };
        self.trains.iter().any(drawn).then(|| Arc::clone(&self.trains))
    }

    /// The look and paint of a vehicle drawn as `class`: a truck draws from the truck class (then
    /// van, then car, whichever has models), a van from van (then car, then truck, whose body would
    /// reach into its neighbours in a van's place), a car from car, then van, then truck. A timber
    /// truck falls back to a truck's order and a peat truck to a timber truck's; the towed and the
    /// off-road classes are never drawn by a pick. `None` with no model at all.
    pub(crate) fn pick(&self, class: BodyClass, identity: u64) -> Option<DrawnVehicle> {
        let hash = mix(identity);
        self.drawn(self.pick_model(class, hash)?, hash)
    }

    /// The look and paint of a simulated vehicle of `vehicle_type` ([`drawn_class`],
    /// [`Self::pick`]): a hearse draws from the hearse models, and as a van without one, a garbage
    /// truck its own model or a truck, a sweeper or an ambulance its own or a van; no other vehicle draws them. A
    /// forest machine draws its own class or nothing. O(models of the class + paints).
    pub(crate) fn pick_type(&self, vehicle_type: u8, identity: u64) -> Option<DrawnVehicle> {
        let hash = mix(identity);
        self.drawn(self.type_model(vehicle_type, hash)?, hash)
    }

    /// The model [`Self::pick_type`] gives a vehicle, alone (a parked car's ground support).
    /// O(models of the class).
    pub(crate) fn model_type(&self, vehicle_type: u8, identity: u64) -> Option<u8> {
        self.type_model(vehicle_type, mix(identity))
    }

    fn type_model(&self, vehicle_type: u8, hash: u64) -> Option<u8> {
        if vehicle_type == VEHICLE_HEARSE && !self.hearses.models.is_empty() {
            return Some(self.hearses.models[self.hearses.weights.pick(hash)]);
        }
        if vehicle_type == VEHICLE_GARBAGE_TRUCK && self.garbage_truck.is_some() {
            return self.garbage_truck;
        }
        if vehicle_type == VEHICLE_SWEEPER && self.sweeper.is_some() {
            return self.sweeper;
        }
        if vehicle_type == VEHICLE_AMBULANCE && self.ambulance.is_some() {
            return self.ambulance;
        }
        self.pick_model(drawn_class(vehicle_type), hash)
    }

    // `model`'s variant, paint and blink by an identity's first mix.
    fn drawn(&self, model: u8, hash: u64) -> Option<DrawnVehicle> {
        let entry = &self.models[usize::from(model)];
        let variant = entry.variants.rem(hash >> 24) as u8;
        // The paint from a second mix, so it does not follow the model's or variant's pick.
        let paint = entry.paint.pick(mix(hash)) as u8;
        Some(DrawnVehicle {
            look: entry.first_look + variant,
            model,
            paint,
            blink: (hash >> 60) as u8,
        })
    }

    /// The model [`Self::pick`] gives a vehicle, alone. O(models of the class).
    #[cfg(test)]
    pub(crate) fn model(&self, class: BodyClass, identity: u64) -> Option<u8> {
        self.pick_model(class, mix(identity))
    }

    // The model of the first class `class` draws from that has one, by the identity's first mix.
    fn pick_model(&self, class: BodyClass, hash: u64) -> Option<u8> {
        use BodyClass::*;
        let order: &[BodyClass] = match class {
            Car => &[Car, Van, Truck],
            Van => &[Van, Car, Truck],
            // Nothing simulated is drawn as a bus.
            Truck | Bus => &[Truck, Van, Car],
            TimberTruck => &[TimberTruck, Truck, Van, Car],
            PeatTruck => &[PeatTruck, TimberTruck, Truck, Van, Car],
            Harvester => &[Harvester],
            Forwarder => &[Forwarder],
            TimberDolly | TimberTrailer | PeatTrailer | Tractor | HarvesterWagon | WheelLoader => &[],
        };
        let class = order
            .iter()
            .map(|&class| &self.classes[class as usize])
            .find(|class| !class.models.is_empty())?;
        Some(class.models[class.weights.pick(hash)])
    }

    /// The tier of a car of `model` at squared distance `distance_sq` from the eye.
    pub(crate) fn tier(&self, model: u8, distance_sq: f32) -> u8 {
        self.models
            .get(usize::from(model))
            .map_or(0, |m| m.tier_starts_sq.iter().filter(|&&start| distance_sq >= start).count() as u8)
    }

    /// Fills `radii` with each bucket key's wheel radius, metres (`RENDER-66`): O(looks × tiers),
    /// at most 256, with no allocation once `radii` has grown.
    pub(crate) fn fill_wheel_radii(&self, radii: &mut Vec<f32>) {
        radii.clear();
        radii.extend(self.looks.iter().flat_map(|look| {
            [self.models[usize::from(look.model)].wheel_radius_m; TIERS]
        }));
    }

    /// Each model's ground support from its wheel facts (`RENDER-65`): the plan box and the
    /// a 3 × 3 grid over every wheel's contact patch (both tread edges and the middle, under the
    /// centre and a quarter radius ahead and behind, which covers the flat bottom of a 16-sided
    /// tyre and the gap of a twin), in the turned frame. With no
    /// model, the procedural fallback car's.
    pub(crate) fn ground_supports(&self) -> Vec<VehicleGroundSupport> {
        if self.models.is_empty() {
            return vec![VehicleGroundSupport::default()];
        }
        self.models
            .iter()
            .map(|model| {
                let [length, width, _] = model.size;
                let (x, z) = (width * 0.5, length * 0.5);
                let contacts: Vec<Vector3> = model
                    .data
                    .wheels
                    .iter()
                    .flat_map(|wheel| {
                        let [cx, _, cz] = turned(wheel.centre);
                        let patch = 0.25 * wheel.radius_m;
                        [-1.0, 0.0, 1.0]
                            .into_iter()
                            .flat_map(|end| [-0.5, 0.0, 0.5].map(|side| (side, end)))
                            .map(move |(side, end)| {
                            Vector3::new(
                                (cx + side * wheel.width_m).clamp(-x, x),
                                0.0,
                                (cz + end * patch).clamp(-z, z),
                            )
                        })
                    })
                    .collect();
                VehicleGroundSupport::new([-x, -z, x, z], &contacts).unwrap_or_default()
            })
            .collect()
    }
}

impl CatalogueModel {
    /// The right-hand lens of `groups` (the first group that has one) facing most along
    /// `forward` (+1 the nose, -1 the tail), in the turned frame. Found by group and facing:
    /// a lens's `position` alone does not say a wrap-round lamp faces forward.
    pub(crate) fn lamp(&self, groups: &[LampGroup], forward: f32) -> Option<Vector3> {
        groups.iter().find_map(|&group| {
            self.lenses(group)
                .filter(|lamp| lamp.centre[0] < 0.0)
                .max_by(|a, b| (a.facing[2] * forward).total_cmp(&(b.facing[2] * forward)))
                .filter(|lamp| lamp.facing[2] * forward > 0.0)
                .map(|lamp| Vector3::from_array(turned(lamp.centre)))
        })
    }

    fn lenses(&self, group: LampGroup) -> impl Iterator<Item = &VehicleLamp> {
        self.data.lamps.iter().filter(move |lamp| lamp.group == group)
    }

    /// The asset folder's file `relative`.
    pub(crate) fn file(&self, relative: &str) -> String {
        Path::new(&self.directory).join(relative).to_string_lossy().into_owned()
    }
}

/// A contract-frame point in the runtime's turned frame (half a turn about `Y`).
pub(crate) fn turned([x, y, z]: [f32; 3]) -> [f32; 3] {
    [-x, y, -z]
}

/// The asset a garbage truck draws.
const GARBAGE_TRUCK: &str = "vehicle.utility.garbage_truck_18t";
/// The asset a street sweeper draws.
const SWEEPER: &str = "vehicle.utility.katuharja";

/// The body class a simulated vehicle type is drawn as. O(1).
fn drawn_class(vehicle_type: u8) -> BodyClass {
    use crate::simulation::economy::agents::{
        VEHICLE_FREIGHT_BULK_COMBINATION, VEHICLE_FREIGHT_COMBINATION,
        VEHICLE_FREIGHT_DELIVERY, VEHICLE_FREIGHT_VAN,
    };
    match vehicle_type {
        VEHICLE_FREIGHT_BULK_COMBINATION => BodyClass::PeatTruck,
        VEHICLE_FREIGHT_COMBINATION => BodyClass::TimberTruck,
        VEHICLE_FREIGHT_DELIVERY | VEHICLE_GARBAGE_TRUCK => BodyClass::Truck,
        // A hearse, a sweeper or an ambulance, without a model of its own
        // ([`VehicleCatalogue::pick_type`]), as a van.
        VEHICLE_FREIGHT_VAN | VEHICLE_HEARSE | VEHICLE_SWEEPER | VEHICLE_AMBULANCE => BodyClass::Van,
        VEHICLE_HARVESTER => BodyClass::Harvester,
        VEHICLE_FORWARDER => BodyClass::Forwarder,
        _ => BodyClass::Car,
    }
}

// splitmix64's finaliser: identities that differ in one bit pick independently.
fn mix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

fn weight_parts(weight: f32) -> u64 {
    ((f64::from(weight) * WEIGHT_SCALE).round() as u64).max(1)
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

// The palette a model gets when its asset lists none (sRGB, weight): car colours by rough share
// on Nordic roads; trucks mostly white fleet bodies.
fn default_palette(class: BodyClass) -> Vec<([f32; 3], f32)> {
    match class {
        BodyClass::Car | BodyClass::Van => vec![
            ([0.92, 0.92, 0.91], 24.0),
            ([0.06, 0.06, 0.07], 18.0),
            ([0.26, 0.27, 0.29], 14.0),
            ([0.63, 0.65, 0.67], 14.0),
            ([0.12, 0.24, 0.47], 10.0),
            ([0.55, 0.07, 0.07], 7.0),
            ([0.10, 0.26, 0.18], 4.0),
            ([0.71, 0.63, 0.50], 3.0),
            ([0.45, 0.58, 0.72], 3.0),
            ([0.31, 0.21, 0.14], 2.0),
            ([0.85, 0.55, 0.10], 1.0),
        ],
        _ => vec![
            ([0.92, 0.92, 0.91], 50.0),
            ([0.62, 0.08, 0.07], 12.0),
            ([0.10, 0.22, 0.48], 12.0),
            ([0.24, 0.25, 0.27], 10.0),
            ([0.90, 0.70, 0.10], 8.0),
            ([0.12, 0.34, 0.20], 8.0),
        ],
    }
}

#[cfg(test)]
mod tests;

use crate::nodes::sim::render::vehicle_signals::CarPath;

impl crate::nodes::sim::core::SimCore {
    /// Replaces the catalogue from the asset registry and the ground supports with its models'
    /// (each parked pose follows). O(vehicle assets + bays), when packs load.
    pub(crate) fn rebuild_vehicle_catalogue(&mut self) {
        let revision = self.vehicle_catalogue.revision + 1;
        self.vehicle_catalogue = VehicleCatalogue::from_registry(&self.allocator.registry);
        self.vehicle_catalogue.revision = revision;
        self.vehicle_ground_support = self.vehicle_catalogue.ground_supports();
        self.parking.invalidate_all_ground();
        self.vehicle_ground_generation += 1;
    }

    /// Agent `i`'s car bucket (`look * 4 + tier`) and instance custom data, the tier for a squared
    /// distance `distance_sq` to the eye (`None`: the nearest tier), its lamps and steer target
    /// from `path`, how the snapshot posed it (`RENDER-66`, [`SimCore::car_signals`]), and a truck
    /// and trailer's empty bit ([`LOAD_HIDDEN`]). A car with
    /// a parking vehicle is named by it, as its parked pose is, so it keeps its look across the
    /// handoff; a hearse, an ambulance or a garbage truck by its own bay likewise (`ECON-74`); any other by its render id. Bucket 0 with no model at all (the procedural
    /// fallback). O(1) plus the signals' lane samples (and a combination's shipment lookup).
    pub(crate) fn drawn_car(
        &self,
        i: usize,
        distance_sq: Option<f32>,
        path: CarPath,
    ) -> (u8, [f32; 4]) {
        // A drop-off car is not the household car its row names (`PARK-34`).
        let trip = &self.agents.parking_trip[i];
        let identity = self
            .parking
            .vehicle_visual(trip.vehicle)
            .filter(|_| !trip.drop_off)
            .map(|(_, _, identity)| identity)
            .or_else(|| self.fetcher_of_bay(i).or_else(|| self.service_of_bay(i)))
            .unwrap_or(self.agents.render_id[i]);
        let vehicle_type = self.agents.vehicle_type[i];
        let Some(drawn) = self.vehicle_catalogue.pick_type(vehicle_type, identity) else {
            let (lamps, _) = self.car_signals(i, None, 0, distance_sq, path);
            return (0, [0.0, 0.0, lamps as f32, 0.0]);
        };
        let tier = distance_sq.map_or(0, |d| self.vehicle_catalogue.tier(drawn.model, d));
        let axles = self.vehicle_catalogue.models[usize::from(drawn.model)].axles;
        let (lamps, steer) = self.car_signals(i, axles, tier, distance_sq, path);
        let custom = drawn.custom(steer, lamps | self.load_hidden(i) | if self.has_beacon_on(i) { LAMP_BEACON } else { 0 });
        (drawn.look * TIERS as u8 + tier, custom)
    }

    // The identity a hearse or an ambulance `i` stands parked in its bay by, or none for any other
    // vehicle: one compare. O(log bases + vehicles out of its own) for one of them.
    fn fetcher_of_bay(&self, i: usize) -> Option<u64> {
        let base = fetch_base(self.agents.freight_shipment_id[i])?;
        let building = self.allocator.building_handles.resolve(base)?;
        let vehicle = self.agents.handles.handle(i);
        let bay = if self.agents.vehicle_type[i] == VEHICLE_AMBULANCE {
            self.households.hospitals.bay_of(building, vehicle)
        } else {
            self.households.graveyards.bay_of(building, vehicle)
        };
        Some(hearse_identity(base.to_bits(), bay?))
    }

    // `LOAD_HIDDEN` for a truck and trailer whose shipment is delivered, on its way back, else 0.
    // A closed bulk body has no load part and shows no difference; the timber pair that stands in
    // for a missing one does. One compare for every other vehicle; O(log shipments), no allocation.
    fn load_hidden(&self, i: usize) -> u32 {
        use crate::simulation::economy::agents::is_combination;
        use crate::simulation::economy::logistics::ShipmentStatus;
        if !is_combination(self.agents.vehicle_type[i]) {
            return 0;
        }
        let empty = self
            .logistics
            .shipment_index(self.agents.freight_shipment_id[i])
            .is_some_and(|k| self.logistics.shipments[k].status == ShipmentStatus::Returning);
        if empty { LOAD_HIDDEN } else { 0 }
    }

    /// The model (ground support profile) bucket `key` draws. O(1).
    pub(crate) fn vehicle_bucket_model(&self, key: u8) -> u8 {
        self.vehicle_catalogue
            .looks
            .get(usize::from(key) / TIERS)
            .map_or(0, |look| look.model)
    }
}

/// The catalogue as the parked chunks ask it (`RENDER-65`): a parked car is drawn as the look its
/// identity picks, posed by that look's model, with every lamp bit zero, and its load hidden when
/// it stands empty.
pub(crate) struct CatalogueLooks<'a>(pub(crate) &'a VehicleCatalogue);

impl crate::simulation::parking::ParkedLooks for CatalogueLooks<'_> {
    fn look(&self, model: u8, _colour: u8, identity: u64, empty: bool) -> (u8, u8, [f32; 4]) {
        let load = if empty { LOAD_HIDDEN } else { 0 };
        self.0
            .pick_type(model, identity)
            .map_or((0, 0, [0.0; 4]), |drawn| (drawn.look, drawn.model, drawn.custom(0.0, load)))
    }

    fn ground_model(&self, model: u8, _colour: u8, identity: u64) -> u8 {
        self.0.model_type(model, identity).unwrap_or(0)
    }
}
