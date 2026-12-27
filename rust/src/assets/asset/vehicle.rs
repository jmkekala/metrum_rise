// SPDX-License-Identifier: GPL-3.0-or-later

//! Vehicle asset schema (`TOOLS-41`, docs/vehicles.md "The `[vehicle]` pack class"): the model
//! contract's facts a pack asset carries, copied from the facts sidecar by the vehicle draft,
//! and the checks a pack load makes on them. O(wheels + lamps + paints) per asset, at load only.

use crate::assets::ManifestError;
use serde::Deserialize;

/// Broad gameplay category for a vehicle asset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VehicleClass {
    /// Ordinary civilian traffic.
    Civil,
    /// Police / law-enforcement.
    Police,
    /// Fire / emergency.
    Fire,
    /// Ambulance / medical.
    Ambulance,
    /// Maintenance, utility, or delivery.
    Utility,
    /// Public transit bus.
    Bus,
}

/// Physical form factor of a vehicle asset. Nothing in the simulation reads it; the renderer
/// asks only whether it is a hearse.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VehicleFamily {
    /// Passenger car with a separate boot.
    Sedan,
    /// Passenger car with a hatch.
    Hatchback,
    /// Passenger car with a long roof and a tailgate.
    Estate,
    /// Sport-utility vehicle or crossover.
    Suv,
    /// Van or minivan.
    Van,
    /// Truck, lorry, or heavy goods vehicle.
    Truck,
    /// Bus.
    Bus,
    /// A funeral director's hearse, of the `van` body class: a cemetery's hearses draw it and no
    /// other vehicle does (`ECON-74`).
    Hearse,
}

/// The size class a vehicle is parked and queued as (docs/vehicles.md "Body classes"): every
/// model of a class must fit the class box, so models never change simulation results.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BodyClass {
    /// 4.50 × 1.80 × 1.95 m.
    Car,
    /// 6.00 × 2.10 × 2.70 m.
    Van,
    /// 8.00 × 2.55 × 3.80 m.
    Truck,
    /// 12.00 × 2.55 × 3.20 m.
    Bus,
    /// 10.00 × 2.55 × 4.20 m: the leader of a timber train.
    TimberTruck,
    /// 4.80 × 2.55 × 1.50 m: the front bogie and drawbar of a timber or peat trailer.
    TimberDolly,
    /// 12.90 × 2.55 × 4.20 m: a timber trailer's body, on its dolly.
    TimberTrailer,
    /// 10.00 × 2.55 × 4.20 m: the leader of a peat train.
    PeatTruck,
    /// 12.90 × 2.55 × 4.20 m: a peat trailer's body, on its dolly.
    PeatTrailer,
    /// 5.85 × 3.65 × 3.35 m: off the roads only.
    Tractor,
    /// 9.15 × 4.05 × 4.50 m: a tractor's peat harvester wagon.
    HarvesterWagon,
    /// 9.05 × 3.45 × 3.45 m: off the roads only.
    WheelLoader,
    /// 7.48 × 2.90 × 3.90 m: a forest machine that fells, off the roads only.
    Harvester,
    /// 9.98 × 2.90 × 3.91 m: a forest machine that carries logs, off the roads only.
    Forwarder,
}

impl BodyClass {
    /// How many body classes there are.
    pub const COUNT: usize = 14;

    /// The class box, length × width (without mirrors) × height, metres.
    pub fn box_m(self) -> [f32; 3] {
        self.rules().box_m
    }

    /// The class's row of [`CLASS_RULES`].
    pub(crate) fn rules(self) -> &'static ClassRules {
        &CLASS_RULES[self as usize]
    }
}

/// What the facts sidecar states about the load box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CargoRule {
    /// A load box or `null`; a load box names its door.
    Optional,
    /// A load box that names its door.
    Stated,
    /// A load box with this `door`, `None` for `null`.
    Door(Option<&'static str>),
    /// `null`.
    Null,
}

/// Which doors a class has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DoorRule {
    /// None listed, or both front doors and any others.
    FrontPairIfListed,
    /// Any.
    Any,
    /// Just these, in list order.
    Exactly(&'static [(DoorRow, DoorSide)]),
}

/// One moving part a class's facts sidecar lists under `joints`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct JointRule {
    /// The part id, the `R` byte of its vertices.
    pub(crate) part: u8,
    /// Just the parts that move with it, `None` for any of the wheels.
    pub(crate) carries: Option<&'static [u8]>,
}

/// What a body class's facts sidecar and pack asset must hold (docs/vehicles.md "Body classes").
#[derive(Debug)]
pub(crate) struct ClassRules {
    /// The row's class, at the index `class as usize`.
    pub(crate) class: BodyClass,
    /// The class box, length × width × height, metres.
    pub(crate) box_m: [f32; 3],
    /// Whether it states the point where it is pinned to its leader.
    pub(crate) eye: bool,
    /// Whether it states the point where a follower is pinned to it.
    pub(crate) tow: bool,
    pub(crate) cargo: CargoRule,
    pub(crate) doors: DoorRule,
    /// Lamp groups it must have.
    pub(crate) lamps: &'static [LampGroup],
    /// Whether it must have `tail_brake`, or `tail` and `brake`.
    pub(crate) tail_brake: bool,
    /// One more lamp group it must have, with the refusal's words.
    pub(crate) own_lamp: Option<(LampGroup, &'static str)>,
    /// Whether it may have work lamps.
    pub(crate) work_lamps: bool,
    /// Whether a driver sits in it: 1 or more seats, else none.
    pub(crate) driven: bool,
    /// Its moving parts in list order; none has no `joints`, any a version 5 sidecar.
    pub(crate) joints: &'static [JointRule],
}

const FRONT_DOORS: &[(DoorRow, DoorSide)] =
    &[(DoorRow::Front, DoorSide::Left), (DoorRow::Front, DoorSide::Right)];
const REAR_CARGO_DOOR: (DoorRow, DoorSide) = (DoorRow::Cargo, DoorSide::Rear);

/// Lamp groups every driven vehicle carries (besides tail and brake).
const DRIVEN_LAMPS: &[LampGroup] = &[
    LampGroup::IndicatorLeft,
    LampGroup::IndicatorRight,
    LampGroup::Reverse,
    LampGroup::LowBeam,
    LampGroup::HighBeam,
    LampGroup::Daytime,
];
const TRAILER_LAMPS: &[LampGroup] =
    &[LampGroup::IndicatorLeft, LampGroup::IndicatorRight, LampGroup::Marker];

/// Front frame, lifting arms, bucket.
const LOADER_JOINTS: &[JointRule] = &[
    JointRule { part: 10, carries: None },
    JointRule { part: 11, carries: None },
    JointRule { part: 12, carries: None },
];
/// Rear frame on its four wheels, then the crane: slewing post, two booms, the tool.
const HARVESTER_JOINTS: &[JointRule] = &forest_joints(&[5, 6, 7, 8]);
/// The harvester's, with the load on the rear frame.
const FORWARDER_JOINTS: &[JointRule] = &forest_joints(&[5, 6, 7, 8, 9]);

const fn forest_joints(rear_frame: &'static [u8]) -> [JointRule; 5] {
    const fn crane(part: u8) -> JointRule {
        JointRule { part, carries: Some(&[]) }
    }
    [JointRule { part: 15, carries: Some(rear_frame) }, crane(16), crane(17), crane(18), crane(19)]
}

const CAR_RULES: ClassRules = ClassRules {
    class: BodyClass::Car,
    box_m: [4.50, 1.80, 1.95],
    eye: false,
    tow: false,
    cargo: CargoRule::Optional,
    doors: DoorRule::FrontPairIfListed,
    lamps: DRIVEN_LAMPS,
    tail_brake: true,
    own_lamp: Some((LampGroup::Brake, "a car needs its high-mounted brake lamp (group brake)")),
    work_lamps: false,
    driven: true,
    joints: &[],
};
const TRUCK_RULES: ClassRules = ClassRules {
    class: BodyClass::Truck,
    box_m: [8.00, 2.55, 3.80],
    cargo: CargoRule::Stated,
    own_lamp: Some((LampGroup::Marker, "a truck needs its marker lamps")),
    ..CAR_RULES
};
const TIMBER_TRUCK_RULES: ClassRules = ClassRules {
    class: BodyClass::TimberTruck,
    box_m: [10.00, 2.55, 4.20],
    tow: true,
    cargo: CargoRule::Door(None),
    doors: DoorRule::Exactly(FRONT_DOORS),
    ..TRUCK_RULES
};
const TIMBER_TRAILER_RULES: ClassRules = ClassRules {
    class: BodyClass::TimberTrailer,
    box_m: [12.90, 2.55, 4.20],
    eye: true,
    tow: false,
    cargo: CargoRule::Door(None),
    doors: DoorRule::Exactly(&[]),
    lamps: TRAILER_LAMPS,
    tail_brake: true,
    own_lamp: None,
    work_lamps: false,
    driven: false,
    joints: &[],
};
const TRACTOR_RULES: ClassRules = ClassRules {
    class: BodyClass::Tractor,
    box_m: [5.85, 3.65, 3.35],
    tow: true,
    cargo: CargoRule::Null,
    doors: DoorRule::Exactly(FRONT_DOORS),
    own_lamp: None,
    work_lamps: true,
    ..CAR_RULES
};
const WHEEL_LOADER_RULES: ClassRules = ClassRules {
    class: BodyClass::WheelLoader,
    box_m: [9.05, 3.45, 3.45],
    tow: false,
    doors: DoorRule::Exactly(&[FRONT_DOORS[0]]),
    joints: LOADER_JOINTS,
    ..TRACTOR_RULES
};

/// The rules of every body class, by `BodyClass as usize`: the one table the sidecar reader and
/// the pack check read.
const CLASS_RULES: [ClassRules; BodyClass::COUNT] = [
    CAR_RULES,
    ClassRules {
        class: BodyClass::Van,
        box_m: [6.00, 2.10, 2.70],
        cargo: CargoRule::Stated,
        own_lamp: None,
        ..CAR_RULES
    },
    TRUCK_RULES,
    ClassRules {
        class: BodyClass::Bus,
        box_m: [12.00, 2.55, 3.20],
        cargo: CargoRule::Stated,
        doors: DoorRule::Any,
        own_lamp: None,
        ..CAR_RULES
    },
    TIMBER_TRUCK_RULES,
    ClassRules {
        class: BodyClass::TimberDolly,
        box_m: [4.80, 2.55, 1.50],
        tow: true,
        cargo: CargoRule::Null,
        lamps: &[LampGroup::Marker],
        tail_brake: false,
        ..TIMBER_TRAILER_RULES
    },
    TIMBER_TRAILER_RULES,
    ClassRules {
        class: BodyClass::PeatTruck,
        cargo: CargoRule::Door(Some("rear")),
        doors: DoorRule::Exactly(&[FRONT_DOORS[0], FRONT_DOORS[1], REAR_CARGO_DOOR]),
        ..TIMBER_TRUCK_RULES
    },
    ClassRules {
        class: BodyClass::PeatTrailer,
        cargo: CargoRule::Door(Some("rear")),
        doors: DoorRule::Exactly(&[REAR_CARGO_DOOR]),
        ..TIMBER_TRAILER_RULES
    },
    TRACTOR_RULES,
    ClassRules {
        class: BodyClass::HarvesterWagon,
        box_m: [9.15, 4.05, 4.50],
        cargo: CargoRule::Null,
        lamps: &[LampGroup::IndicatorLeft, LampGroup::IndicatorRight],
        ..TIMBER_TRAILER_RULES
    },
    WHEEL_LOADER_RULES,
    ClassRules {
        class: BodyClass::Harvester,
        box_m: [7.48, 2.90, 3.90],
        joints: HARVESTER_JOINTS,
        ..WHEEL_LOADER_RULES
    },
    ClassRules {
        class: BodyClass::Forwarder,
        box_m: [9.98, 2.90, 3.91],
        cargo: CargoRule::Door(None),
        joints: FORWARDER_JOINTS,
        ..WHEEL_LOADER_RULES
    },
];

// Every row stands at its class's index.
const _: () = {
    let mut index = 0;
    while index < BodyClass::COUNT {
        assert!(CLASS_RULES[index].class as usize == index);
        index += 1;
    }
};

/// A wheel's side, or a lamp's: always the driver's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// The driver's left, `+X` in the model frame.
    Left,
    /// The driver's right, `-X`.
    Right,
    /// On the centre line (a single lens).
    Centre,
}

/// The side a door opens on (docs/vehicles.md "Doors"): the driver's left or right, or the rear.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DoorSide {
    /// The driver's left, `+X` in the model frame.
    Left,
    /// The driver's right, `-X`.
    Right,
    /// The rear plane (a tailgate or rear load door).
    Rear,
}

/// The row a door serves: listed front row first, then rear row, then cargo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DoorRow {
    /// The driver's and front passenger's doors.
    Front,
    /// Rear passenger doors.
    Rear,
    /// A load door or tailgate, on the rear or a side; no person uses it.
    Cargo,
}

/// One door (`[[vehicle.doors]]`, sidecar version 3, `TOOLS-43`): a painted seam of the body.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VehicleDoor {
    /// The side it opens on.
    pub side: DoorSide,
    /// The row it serves.
    pub row: DoorRow,
    /// The opening's centre on the door skin at ground level (`y = 0`), model frame, metres. The
    /// game adds its own outward offset for where a person stands.
    pub centre: [f32; 3],
    /// The opening's width along the body, metres.
    pub width_m: f32,
}

/// Lamp groups and their vertex surface ids (docs/vehicles.md "Lamps").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LampGroup {
    /// 1: rear position lamp, lit with the lights.
    Tail,
    /// 2: brake lamp.
    Brake,
    /// 3: a rear lens that is both tail and brake.
    TailBrake,
    /// 4: left indicator.
    IndicatorLeft,
    /// 5: right indicator.
    IndicatorRight,
    /// 6: reversing lamp.
    Reverse,
    /// 7: dipped headlamp.
    LowBeam,
    /// 8: main beam.
    HighBeam,
    /// 9: daytime running lamp.
    Daytime,
    /// 10: front fog lamp (reserved).
    FogFront,
    /// 11: rear fog lamp (reserved).
    FogRear,
    /// 12: plate lamp (reserved).
    Plate,
    /// 13: roof beacon (reserved).
    Beacon,
    /// 14: taxi sign or destination board (reserved).
    Sign,
    /// 15: outline marker of a truck or bus (reserved).
    Marker,
    /// 16: work lamp on an off-road machine's cab roof (reserved).
    Work,
}

impl LampGroup {
    /// The group's surface id, the `G` byte of its faces.
    pub fn id(self) -> u8 {
        self as u8 + 1
    }
}

/// Where a lens faces, from its facing's main axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LampPosition {
    /// Faces forward.
    Front,
    /// Faces backward.
    Rear,
    /// Faces sideways.
    Side,
    /// Faces up.
    Roof,
}

/// A lens's lit colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LampColour {
    /// White.
    White,
    /// Amber.
    Amber,
    /// Red.
    Red,
    /// Blue: an emergency vehicle's beacon.
    Blue,
}

/// One wheel part (`[[vehicle.wheels]]`), in sidecar order: front axle first, left first.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VehicleWheel {
    /// The wheel's part id, the `R` byte of its vertices (1 to 8).
    pub part: u8,
    /// The driver's side.
    pub side: Side,
    /// Wheel centre in the model frame (`+Y` up, nose at `+Z`), metres; `y` equals the radius.
    pub centre: [f32; 3],
    /// Radius, metres.
    pub radius_m: f32,
    /// Tread width, metres (both tyres of a twin wheel).
    pub width_m: f32,
    /// Whether the game steers it about `Y` through its centre.
    pub steer: bool,
    /// Twin tyres on one part.
    #[serde(default)]
    pub twin: bool,
}

/// One lens (`[[vehicle.lamps]]`), a lamp group's connected faces measured from `LOD0`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VehicleLamp {
    /// The lamp group.
    pub group: LampGroup,
    /// The group's id, repeated as the sidecar states it; must match `group`.
    pub lamp: u8,
    /// The driver's side, or the centre line.
    pub side: Side,
    /// Which way the lens faces.
    pub position: LampPosition,
    /// The lit colour.
    pub colour: LampColour,
    /// Lens centre in the model frame, metres.
    pub centre: [f32; 3],
    /// Unit outward normal of the lens surface: not a beam direction.
    pub facing: [f32; 3],
    /// Lens size along up × facing, metres.
    pub width_m: f32,
    /// Lens size across it, metres.
    pub height_m: f32,
}

/// One albedo variant (`[[vehicle.variants]]`): another albedo on the same geometry.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VehicleVariant {
    /// Variant name, lowercase letters, digits and underscores (`plain`, `haulier`).
    pub name: String,
    /// The albedo texture, relative to the asset folder.
    pub albedo: String,
    /// Whether painted faces take the vehicle's paint colour; a livery that paints its panels
    /// itself is `false` and is drawn with white paint.
    pub paint: bool,
}

/// The model the player drives, seen from a few metres (`[vehicle.closeup]`): the same body in the
/// same frame with the same ids, in more detail and with see-through glass as a second surface.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VehicleCloseup {
    /// The mesh, relative to the asset folder.
    pub file: String,
    /// Its albedo; the glass surface takes its opacity from the alpha.
    pub albedo: String,
    /// Its occlusion-roughness-metallic map.
    pub orm: String,
    /// Its emission map.
    pub emission: String,
}

/// One paint of the palette (`[[vehicle.paints]]`).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VehiclePaint {
    /// sRGB colour, each channel 0 to 1.
    pub colour: [f32; 3],
    /// Share among the paints; positive.
    pub weight: f32,
}

/// Most paints a model may list: the paint index is six bits of the instance's look word.
pub const MAX_PAINTS: usize = 64;
/// Most wheel parts a model may have.
pub const MAX_WHEELS: usize = 8;
/// Tiers every vehicle has (`LOD0` to `LOD3`).
pub const VEHICLE_TIERS: usize = 4;
/// What a dimension may exceed its class box by: rounding in the sidecar only.
const BOX_TOLERANCE_M: f32 = 0.005;
/// A wheel's centre height may differ from its radius by this much (contract: 1 mm).
const GROUND_TOLERANCE_M: f32 = 0.001;
/// Most vehicles a leader may tow.
pub(crate) const MAX_TOWED: usize = 2;
/// What the heights of a `tow` and the `eye` pinned to it may differ by.
const COUPLING_TOLERANCE_M: f32 = 0.02;

/// Class-specific data for a vehicle asset (`[vehicle]`).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VehicleData {
    /// Gameplay category.
    pub vehicle_class: VehicleClass,
    /// Physical form factor; descriptive only but for a hearse.
    pub vehicle_family: VehicleFamily,
    /// The size class the simulation parks and queues it as.
    pub body_class: BodyClass,
    /// Body length bumper to bumper, metres.
    pub length_m: f32,
    /// Body width without mirrors, metres.
    pub width_m: f32,
    /// Height from the ground, metres.
    pub height_m: f32,
    /// Share of this model among the models of its body class. 0 keeps it out of ordinary traffic.
    #[serde(default = "unit_weight")]
    pub spawn_weight: f32,
    /// Seats, driver included: a value of the pack asset, not of the model. 0 on a towed class.
    pub seats: u8,
    /// Where a follower's `eye` is pinned, model frame, metres; `x` is 0. On the classes that tow.
    #[serde(default)]
    pub tow: Option<[f32; 3]>,
    /// Where it is pinned to its leader's `tow`, model frame, metres; `x` is 0. On the towed
    /// classes.
    #[serde(default)]
    pub eye: Option<[f32; 3]>,
    /// The asset ids of what it tows, nearest first: vehicles of the same pack, at most two.
    #[serde(default)]
    pub towed: Vec<String>,
    /// The occlusion-roughness-metallic map, relative to the asset folder.
    pub orm: String,
    /// The emission map: lit lenses and the cabin picture on glass.
    pub emission: String,
    /// The optional normal map.
    #[serde(default)]
    pub normal: Option<String>,
    /// Albedo variants; the first is the default.
    pub variants: Vec<VehicleVariant>,
    /// The paint palette; empty takes the body class's default palette.
    #[serde(default)]
    pub paints: Vec<VehiclePaint>,
    /// Wheel parts in part order.
    pub wheels: Vec<VehicleWheel>,
    /// Lenses, one entry each.
    pub lamps: Vec<VehicleLamp>,
    /// Doors in list order (front row, rear row, cargo; left before right); empty for a model
    /// drafted from a version 2 sidecar. The renderer and tools read them; the simulation keeps
    /// its own per-class door points (`simulation::parking::doors`).
    #[serde(default)]
    pub doors: Vec<VehicleDoor>,
    /// The model for the one the player drives; without it, the first tier.
    #[serde(default)]
    pub closeup: Option<VehicleCloseup>,
}

fn unit_weight() -> f32 {
    1.0
}

impl VehicleData {
    /// Every texture the asset references, relative to its folder.
    pub fn textures(&self) -> impl Iterator<Item = &str> {
        [Some(self.orm.as_str()), Some(self.emission.as_str()), self.normal.as_deref()]
            .into_iter()
            .flatten()
            .chain(self.variants.iter().map(|v| v.albedo.as_str()))
            .chain(self.closeup.iter().flat_map(|c| [&c.albedo, &c.orm, &c.emission].map(String::as_str)))
    }

    /// The pack-load checks: the class box, wheels resting on the ground in part order, the
    /// required lamp groups, variants and paints. `lods` is the asset's `[[lods]]`.
    pub(crate) fn validate(&self, asset_id: &str, lods: usize) -> Result<(), ManifestError> {
        let fail = |message: String| {
            Err(ManifestError::Validation(format!(
                "asset_id '{asset_id}': vehicle {message}"
            )))
        };
        let size = [self.length_m, self.width_m, self.height_m];
        let limit = self.body_class.box_m();
        if size.iter().any(|v| !v.is_finite() || *v <= 0.0) {
            return fail("dimensions must be finite and positive".into());
        }
        if size.iter().zip(limit).any(|(v, l)| *v > l + BOX_TOLERANCE_M) {
            return fail(format!(
                "{:?} × {:?} × {:?} m does not fit the {:?} box {limit:?}",
                self.length_m, self.width_m, self.height_m, self.body_class
            ));
        }
        if self.vehicle_family == VehicleFamily::Hearse && self.body_class != BodyClass::Van {
            return fail(format!("a hearse is of the van class, not {:?}", self.body_class));
        }
        if lods != VEHICLE_TIERS {
            return fail(format!("needs {VEHICLE_TIERS} [[lods]], LOD0 to LOD3; has {lods}"));
        }
        if !(self.spawn_weight.is_finite() && self.spawn_weight >= 0.0) {
            return fail("spawn_weight must be 0 or more".into());
        }
        if self.body_class.rules().driven != (self.seats > 0) {
            return fail(if self.seats == 0 {
                "seats must be 1 or more".into()
            } else {
                format!("seats must be 0 for a {:?}", self.body_class)
            });
        }
        self.validate_coupling().or_else(fail)?;
        self.validate_wheels().or_else(fail)?;
        self.validate_lamps().or_else(fail)?;
        self.validate_doors().or_else(fail)?;
        if self.variants.is_empty() {
            return fail("needs at least one [[vehicle.variants]] entry".into());
        }
        for (index, variant) in self.variants.iter().enumerate() {
            let name = &variant.name;
            if name.is_empty()
                || !name.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
                || self.variants[..index].iter().any(|v| &v.name == name)
            {
                return fail(format!("variant name '{name}' is invalid or repeated"));
            }
        }
        if self.paints.len() > MAX_PAINTS {
            return fail(format!("lists {} paints; at most {MAX_PAINTS}", self.paints.len()));
        }
        if self.paints.iter().any(|paint| {
            !(paint.weight.is_finite() && paint.weight > 0.0)
                || paint.colour.iter().any(|c| !(0.0..=1.0).contains(c))
        }) {
            return fail("paints need channels 0 to 1 and a positive weight".into());
        }
        Ok(())
    }

    // The coupling points its class has and no other, on the centre line; `towed` only with a `tow`.
    fn validate_coupling(&self) -> Result<(), String> {
        let rules = self.body_class.rules();
        check_coupling_point("eye", self.eye, rules.eye)
            .and_then(|()| check_coupling_point("tow", self.tow, rules.tow))
            .map_err(|error| format!("{error} for a {:?}", self.body_class))?;
        if self.towed.len() > MAX_TOWED || (self.tow.is_none() && !self.towed.is_empty()) {
            return Err(format!("towed lists at most {MAX_TOWED} vehicles, and only with a tow point"));
        }
        Ok(())
    }

    /// The check of a `towed` list across a pack: `find` gives the pack's vehicle of an asset id.
    /// Each follower exists and is pinned by its `eye` to the `tow` of the vehicle ahead, their
    /// heights within 2 cm. O(towed), at most two lookups.
    pub(crate) fn validate_towed<'a>(
        &'a self,
        find: impl Fn(&str) -> Option<&'a VehicleData>,
    ) -> Result<(), String> {
        let mut ahead = self;
        for id in &self.towed {
            let follower = find(id).ok_or_else(|| format!("towed '{id}' is not a vehicle of this pack"))?;
            let tow = ahead.tow.ok_or_else(|| format!("towed '{id}' follows a vehicle without a tow point"))?;
            let eye = follower.eye.ok_or_else(|| format!("towed '{id}' has no eye point"))?;
            if (tow[1] - eye[1]).abs() > COUPLING_TOLERANCE_M {
                return Err(format!(
                    "towed '{id}' has its eye at {} m, the tow point ahead is at {} m",
                    eye[1], tow[1]
                ));
            }
            ahead = follower;
        }
        Ok(())
    }

    // At least four wheels, parts 1, 2, ... in order, each resting on the ground.
    fn validate_wheels(&self) -> Result<(), String> {
        if !(4..=MAX_WHEELS).contains(&self.wheels.len()) {
            return Err(format!("needs 4 to {MAX_WHEELS} wheels; has {}", self.wheels.len()));
        }
        for (index, wheel) in self.wheels.iter().enumerate() {
            if usize::from(wheel.part) != index + 1 {
                return Err(format!("wheel {index} must be part {}", index + 1));
            }
            if !(wheel.radius_m.is_finite() && wheel.radius_m > 0.0 && wheel.width_m > 0.0)
                || wheel.centre.iter().any(|v| !v.is_finite())
                || (wheel.centre[1] - wheel.radius_m).abs() > GROUND_TOLERANCE_M
            {
                return Err(format!(
                    "wheel part {} must rest on the ground: centre height equal to its radius",
                    wheel.part
                ));
            }
        }
        Ok(())
    }

    // Doors (docs/vehicles.md "Doors"): on the ground, in list order, a rear side only for a cargo
    // door, side doors on their own side, the class's own doors ([`DoorRule`]) and every row
    // present on both sides mirrored within 1 mm.
    fn validate_doors(&self) -> Result<(), String> {
        for door in &self.doors {
            let [x, y, _] = door.centre;
            if door.centre.iter().any(|v| !v.is_finite())
                || y.abs() > GROUND_TOLERANCE_M
                || !(door.width_m.is_finite() && door.width_m > 0.0)
            {
                return Err(format!(
                    "door {:?} {:?} needs a finite centre on the ground and a positive width",
                    door.side, door.row
                ));
            }
            let own_side = match door.side {
                DoorSide::Left => x > 0.0,
                DoorSide::Right => x < 0.0,
                DoorSide::Rear => door.row == DoorRow::Cargo,
            };
            if !own_side {
                return Err(format!(
                    "door {:?} {:?} is not on its side (left +X, right -X, rear only for cargo)",
                    door.side, door.row
                ));
            }
        }
        if self.doors.windows(2).any(|pair| (pair[0].row, pair[0].side) >= (pair[1].row, pair[1].side)) {
            return Err("doors must be listed front, rear, cargo, left before right, once each".into());
        }
        let find = |row: DoorRow, side: DoorSide| {
            self.doors.iter().find(|door| door.row == row && door.side == side)
        };
        match self.body_class.rules().doors {
            DoorRule::FrontPairIfListed => {
                if !self.doors.is_empty() && FRONT_DOORS.iter().any(|&(row, side)| find(row, side).is_none()) {
                    return Err("needs both front doors".into());
                }
            }
            DoorRule::Any => {}
            DoorRule::Exactly(doors) => {
                if !self.doors.iter().map(|door| (door.row, door.side)).eq(doors.iter().copied()) {
                    return Err(format!("doors of a {:?} must be just {doors:?}", self.body_class));
                }
            }
        }
        for row in [DoorRow::Front, DoorRow::Rear, DoorRow::Cargo] {
            if let (Some(left), Some(right)) = (find(row, DoorSide::Left), find(row, DoorSide::Right)) {
                let mirrored = [-right.centre[0], right.centre[1], right.centre[2]];
                if left.centre.iter().zip(mirrored).any(|(a, b)| (a - b).abs() > GROUND_TOLERANCE_M) {
                    return Err(format!("{row:?} doors must mirror in X within 1 mm"));
                }
            }
        }
        Ok(())
    }

    // Ids agree with groups; every lens is finite; the required groups are present.
    fn validate_lamps(&self) -> Result<(), String> {
        for lamp in &self.lamps {
            if lamp.lamp != lamp.group.id() {
                return Err(format!(
                    "lamp {:?} must have id {}, not {}",
                    lamp.group,
                    lamp.group.id(),
                    lamp.lamp
                ));
            }
            let [x, y, z] = lamp.facing;
            if lamp.centre.iter().chain(&lamp.facing).any(|v| !v.is_finite())
                || ((x * x + y * y + z * z).sqrt() - 1.0).abs() > 0.01
            {
                return Err(format!("lamp {:?} needs a finite centre and a unit facing", lamp.group));
            }
        }
        let rules = self.body_class.rules();
        let has = |group: LampGroup| self.lamps.iter().any(|lamp| lamp.group == group);
        let rear = has(LampGroup::TailBrake) || (has(LampGroup::Tail) && has(LampGroup::Brake));
        if let Some(missing) = rules.lamps.iter().find(|&&group| !has(group)) {
            return Err(format!("misses the required lamp group {missing:?}"));
        }
        if rules.tail_brake && !rear {
            return Err("needs tail_brake lenses, or tail and brake lenses".into());
        }
        if let Some((_, words)) = rules.own_lamp.filter(|&(group, _)| !has(group)) {
            return Err(words.into());
        }
        if !rules.work_lamps && has(LampGroup::Work) {
            return Err(format!("work lamps are not for a {:?}", self.body_class));
        }
        Ok(())
    }
}

/// Refuses a coupling point that is missing where its class has one, stated where it has none,
/// not finite, or off the centre line.
pub(crate) fn check_coupling_point(
    name: &str,
    point: Option<[f32; 3]>,
    wanted: bool,
) -> Result<(), String> {
    match point {
        None if wanted => Err(format!("coupling point {name} is required")),
        Some(_) if !wanted => Err(format!("coupling point {name} is not allowed")),
        Some(p) if p[0] != 0.0 || p.iter().any(|v| !v.is_finite()) => {
            Err(format!("coupling point {name} must be finite with x 0"))
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_four_classes_keep_their_boxes() {
        let boxes = [BodyClass::Car, BodyClass::Van, BodyClass::Truck, BodyClass::Bus].map(BodyClass::box_m);
        assert_eq!(
            boxes,
            [[4.50, 1.80, 1.95], [6.00, 2.10, 2.70], [8.00, 2.55, 3.80], [12.00, 2.55, 3.20]]
        );
    }
}
