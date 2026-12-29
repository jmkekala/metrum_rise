// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared asset-local parking proofs; frontage connections are supplied only by the city.

use super::geometry::{covered, overlaps, rectangle};
use crate::assets::asset::{MeshPart, passage::passage_rectangle};
use crate::config::{CAR_BODY_LENGTH_M, TRUCK_BODY_LENGTH_M};
use godot::prelude::Vector2;

mod drive_lines;
pub mod editor;
mod route;
pub use drive_lines::DriveLines;
pub use editor::{car_route_to_pin, document_mesh_parts, editor_lot_payload, route_arc};
pub(crate) use editor::{RouteProposal, document_lot, propose_car_route};
#[cfg(any(test, feature = "test-support"))]
pub use editor::editor_lot_edges;
pub use route::{DockWayInput, car_row_path, dock_ways, validate_car_route, validate_dock};
#[cfg(any(test, feature = "test-support"))]
pub use route::arc_waypoints;
#[cfg(any(test, feature = "test-support"))]
pub use editor::{editor_params, editor_payload};

/// A bay as an asset's anchor authors it, which the proofs test.
#[derive(Clone, Copy)]
pub struct AnchorBay {
    /// Centre, in the asset's metres.
    pub pos: Vector2,
    /// Unit direction from the entry to the head.
    pub forward: Vector2,
    /// Width, metres.
    pub width: f32,
    /// Length, metres.
    pub length: f32,
}

const SUPPORT_TOLERANCE_M: f32 = 0.05;

/// Whether a driveway facing `forward` leads into a lot whose street side faces `outward`, within
/// about 26 degrees.
pub fn driveway_points_inward(forward: Vector2, outward: Vector2) -> bool {
    forward.dot(-outward) >= 0.9
}

/// Why a Driveway serves no bay when its kerb cut reaches into a junction (`ZONE-15`), in the
/// placed game's lot proof and the asset editor's lot check alike.
pub const KERB_CUT_IN_JUNCTION: &str =
    "its kerb cut reaches into the junction: a Driveway lies wholly between the junction mouths";

/// Whether a kerb cut `width_m` wide centred at `station_m` along `edge` lies wholly on the road's
/// span between its two junction mouths (`start_clip`, `end_clip`), on whichever street it
/// serves (`ZONE-15`): cars turning in never stop in the junction. A cut touching a mouth is
/// clear, within [`KERB_CUT_MOUTH_SLACK_M`]. O(1).
pub fn kerb_cut_clear_of_junctions(
    edge: &crate::simulation::network::graph::Edge,
    station_m: f32,
    width_m: f32,
) -> bool {
    let half = width_m * 0.5 - KERB_CUT_MOUTH_SLACK_M;
    station_m - half >= edge.start_clip && station_m + half <= edge.physical_length - edge.end_clip
}

// The float slack of the junction rule (`ZONE-23`): a cut authored to end exactly at a mouth
// computes a few micrometres past it (the dump's lots touching a mouth: 4 to 8 um).
const KERB_CUT_MOUTH_SLACK_M: f32 = 1e-3;

// How far a bay's entry edge may sit from the lot's street edge and still count as reached
// straight from the street.
const STREET_EDGE_TOLERANCE_M: f32 = 0.6;
// Where a car stops on the street before turning straight into a street-edge bay.
const STREET_APPROACH_M: f32 = 2.5;

/// The vehicle classes a lot proves a route for (`PARK-19`): cars to parking bays, freight to
/// loading bays. Indexes the class table and a site's structure sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProofClass {
    /// A resident's car: every `driveway`, every `parking` anchor.
    Car = 0,
    /// A freight carrier: `freight` driveways of at least the row's gate width (gates) and
    /// `loading_bay` anchors only.
    Freight = 1,
    /// A truck and trailer (`PARK-49`): a `loading_bay` of class `combination`, driven through
    /// from one `freight` driveway of at least the row's gate width to another.
    Combination = 2,
}

/// One row of the class table: the body a route is proven for and the room it needs.
pub struct VehicleProof {
    /// The body's width: every corridor's width.
    pub body_width: f32,
    /// The body's length: a corridor runs half of it past each end of its leg.
    pub body_length: f32,
    /// Side of the square the body needs to change heading at a corner: its diagonal, rounded up.
    pub turn_envelope: f32,
    /// How far inside a gate the approach lies, and how far before a bay's entry edge the aisle.
    pub lead: f32,
    /// A corner whose legs' unit headings have a dot product below this needs an envelope;
    /// through a slighter bend the two corridors, each extended half a body past the corner,
    /// already cover the body's sweep.
    pub straight_through_cos: f32,
    /// The bend `straight_through_cos` admits, in whole degrees: for the words of a rejection
    /// and the chords of an authored arc (`PARK-21`, `PARK-26`).
    pub bend_limit_deg: u32,
    /// Whether the turn off the street always needs an envelope at the approach. A car's does;
    /// a truck's is made on the road through a gate of at least `min_gate` and is not proven in
    /// the lot (owner decision 3).
    pub turn_at_gate: bool,
    /// The smallest bay (width, length).
    pub min_bay: [f32; 2],
    /// The narrowest driveway the class may use.
    pub min_gate: f32,
    /// The clear height a passage needs to open its part for this class.
    pub clear_height: f32,
    /// What a body that neither backs nor turns on the spot needs of its whole drive: a sharper
    /// bend is refused, never proven by an envelope. `None` for the car and the rigid truck.
    pub long_drive: Option<LongDrive>,
    // Words for the rejections: the vehicle, the envelope's room and its distance from a lot
    // edge, the missing driveway, a bay in a structure, and the other bays a bay may not meet.
    noun: &'static str,
    turn_room: &'static str,
    edge_room: &'static str,
    no_driveway: &'static str,
    in_structure: &'static str,
    overlaps_bay: &'static str,
    crosses_bay: &'static str,
}

/// The drive a truck and trailer needs through a lot (`PARK-49`), beside an exit gate and bends
/// within its row's limit.
pub struct LongDrive {
    /// The least radius each bend turns on: the shorter of its two legs taken as a chord,
    /// `chord / (2 sin(bend / 2))`.
    pub min_radius: f32,
    /// How far before the stop the way in must already run along the bay, within the bend limit:
    /// the trailer follows straight into its place.
    pub straight_before_stop: f32,
    /// Where the drive needs less room between walls.
    pub straight_run: StraightRun,
}

/// Where a truck and trailer has run straight for so long that its trailer follows in line, and
/// what it needs there between walls (`PARK-50`).
pub struct StraightRun {
    /// The strip's width there, against walls only.
    pub strip_width: f32,
    /// How far before the place a bend still counts.
    pub run_in: f32,
    /// How far after the place a bend already counts.
    pub run_out: f32,
    /// What the bends that count may add up to, in degrees.
    pub max_bend_deg: f32,
    /// How much of the lot's first and last metres the turn off and on to the street is drawn over:
    /// `COMBINATION_GATE_RADIUS_M`.
    pub gate_turn: f32,
}

impl ProofClass {
    /// Every class, in table order.
    pub const ALL: [Self; 3] = [Self::Car, Self::Freight, Self::Combination];

    /// The class a loading bay is proven for, by its `vehicle_class`: `combination`, else a
    /// truck's. O(1).
    pub fn of_dock(class: Option<&str>) -> Self {
        if is_combination_class(class) { Self::Combination } else { Self::Freight }
    }

    /// This class's row of the table. O(1).
    pub const fn proof(self) -> &'static VehicleProof {
        &CLASS_TABLE[self as usize]
    }
}

// The car row is the numbers the car proof used before the table, bit for bit. The freight
// body is a rigid truck (owner decision 1): its envelope is its diagonal, √(2.6² + 8.0²) = 8.41,
// rounded up as 4.85 is for the car; turning 15° about its centre an 8 m body leaves the two
// corridors by under 4 cm, against 14 cm at 30°, hence the tighter bend.
// The body lengths are the classes' lengths in a lane too (`TRAFFIC-38`, `config.rs`).
// The combination row (`PARK-49`) proves the line of the 25 m train's truck, not its length: on
// turns of 12 m its trailer cuts 4.3 m inside that line, so a 9 m corridor, a truck's 10 m at a
// time, holds the whole train. Its approach lies where the truck's does, so one gate serves both.
const CLASS_TABLE: [VehicleProof; 3] = [
    VehicleProof {
        body_width: 1.8,
        body_length: CAR_BODY_LENGTH_M,
        turn_envelope: 4.85,
        lead: 2.5,
        straight_through_cos: 0.866,
        bend_limit_deg: 30,
        turn_at_gate: true,
        min_bay: [1.8, 4.5],
        min_gate: 1.8,
        clear_height: 2.0,
        long_drive: None,
        noun: "car",
        turn_room: "5 m by 5 m",
        edge_room: "2.5 m",
        no_driveway: "needs a Driveway point, or put the spot's front edge on the street edge pointing into the lot",
        in_structure: "overlaps the building or another structure",
        overlaps_bay: "overlaps another parking spot",
        crosses_bay: "crosses another parking spot",
    },
    VehicleProof {
        body_width: 2.6,
        body_length: TRUCK_BODY_LENGTH_M,
        turn_envelope: 8.45,
        lead: 4.25,
        // cos 15°.
        straight_through_cos: 0.965_926,
        bend_limit_deg: 15,
        turn_at_gate: false,
        min_bay: [3.0, 8.0],
        min_gate: 4.0,
        clear_height: 4.0,
        long_drive: None,
        noun: "truck",
        turn_room: "8.5 m by 8.5 m",
        edge_room: "4.25 m",
        // A dock always needs a gate; freight never uses a car Driveway (owner decision 11).
        no_driveway: "needs a freight Driveway at least 4 m wide: trucks use no car Driveway",
        in_structure: "inside the building: mark the lane as a Passage on its mesh part",
        overlaps_bay: "overlaps a parking spot or another loading bay",
        crosses_bay: "crosses a parking spot or another loading bay",
    },
    VehicleProof {
        body_width: 9.0,
        body_length: 10.0,
        // No turn square: `long_drive` refuses every bend past the limit.
        turn_envelope: 0.0,
        lead: 4.25,
        // cos 15°.
        straight_through_cos: 0.965_926,
        bend_limit_deg: 15,
        turn_at_gate: false,
        min_bay: [3.0, 10.0],
        min_gate: 16.0,
        clear_height: 4.5,
        long_drive: Some(LongDrive {
            min_radius: 12.0,
            straight_before_stop: 22.0,
            // The drawn train (`RENDER-101`) after a turn of 12 m: its trailer's axles lie 6.1 m
            // beside the straight when its turntable comes on to it and close on it by e every
            // 8.7 m, so that its tail, 11.3 m behind the turntable, is inside the strip 15.5 m
            // on, and 18.5 m on at 1.6 m a frame (32x). 9.5 m more (8.7 ln 3) leave a third of
            // what the strip allows it, the rest for bends of 2°: 28 m. The next bend swings the
            // tail out: its 11.3 m and the 4.6 m of the truck's tow behind its centre, 16 m.
            straight_run: StraightRun {
                strip_width: 3.5,
                run_in: 28.0,
                run_out: 16.0,
                max_bend_deg: 2.0,
                gate_turn: 10.0,
            },
        }),
        noun: "truck and trailer",
        turn_room: "",
        edge_room: "",
        no_driveway: "needs a freight Driveway at least 16 m wide: a truck and trailer turns in through no narrower gate",
        in_structure: "inside the building: mark the lane as a Passage at least 4.5 m high on its mesh part",
        overlaps_bay: "overlaps a parking spot or another loading bay",
        crosses_bay: "crosses a parking spot or another loading bay",
    },
];

/// Why a bay is rejected, with the local shape that failed when one did, so the editor can
/// draw it, or the leg of an authored way the reason names (`PARK-21`: too short, off the bay's
/// direction, touching its way), and the route a car bay was last tried along: a drive-line
/// candidate (`PARK-24`) or its own route (`PARK-26`).
pub struct Rejection {
    /// The reason, for the player.
    pub reason: String,
    /// The shape that failed.
    pub shape: Option<[Vector2; 4]>,
    /// The leg of an authored way the reason names.
    pub leg: Option<[Vector2; 2]>,
    /// The route a car bay was last tried along.
    pub route: Option<Vec<Vector2>>,
}

impl From<&str> for Rejection {
    fn from(reason: &str) -> Self {
        reason.to_owned().into()
    }
}

impl From<String> for Rejection {
    fn from(reason: String) -> Self {
        Self {
            reason,
            shape: None,
            leg: None,
            route: None,
        }
    }
}

// Whether the path bends at `corner` enough to need a turning envelope. A zero-length side
// has no heading, so it counts as a turn. O(1).
fn turns_at(before: Vector2, corner: Vector2, after: Vector2, straight_through_cos: f32) -> bool {
    let a = corner - before;
    let b = after - corner;
    a.length_squared() < 1e-8
        || b.length_squared() < 1e-8
        || a.normalized().dot(b.normalized()) < straight_through_cos
}

/// Whether a bay, in asset-local coordinates, opens straight onto the street: its entry edge
/// lies on the lot's frontage edge and it points into the lot. Such a bay needs no Driveway.
/// `half_extents` are the lot's half width (x) and half depth (z). O(1).
pub fn opens_onto_street(
    entry: Vector2,
    forward: Vector2,
    outward: Vector2,
    half_extents: Vector2,
) -> bool {
    let edge = outward.x.abs() * half_extents.x + outward.y.abs() * half_extents.y;
    driveway_points_inward(forward, outward)
        && (entry.dot(outward) - edge).abs() <= STREET_EDGE_TOLERANCE_M
}

/// O(bays + local polygon/overlay work) per tested sweep; only authoring/edit boundaries.
/// `bays` and `footprints` are the class's own bays (parking spots for cars, loading bays for
/// freight) and `others` the footprints of any other bays its routes may not meet (for freight
/// the parking spots; none for cars). `street` is the road connection for a bay that opens onto
/// the street, if any; `paths` are the class's usable driveways' road connections and approaches.
/// A car bay whose straight path fails through every driveway is routed along `lines` when given
/// (`PARK-24`, `drive_lines`): absent for freight and for a lot pinned to the straight path.
/// Returns the route and the index in `paths` of the driveway it proves through (`None` for a
/// street bay).
#[allow(clippy::too_many_arguments)]
pub fn validate_bay(
    class: ProofClass,
    slot: usize,
    bays: &[AnchorBay],
    footprints: &[[Vector2; 4]],
    others: &[[Vector2; 4]],
    support: &[Vec<[f64; 2]>],
    has_driveway: bool,
    paths: &[[Vector2; 2]],
    street: Option<Vector2>,
    lines: Option<DriveLines>,
    collision: impl Fn(&[Vector2]) -> bool,
) -> Result<([Vector2; 4], Option<usize>), Rejection> {
    let row = class.proof();
    let bay = &bays[slot];
    check_bay(
        row,
        slot,
        bays,
        footprints,
        others,
        support,
        has_driveway || street.is_some(),
        &collision,
    )?;
    if let Some(connection) = street {
        // The car turns in from the street and drives straight onto the bay.
        let entry = bay.pos - bay.forward * (bay.length * 0.5);
        return Ok((
            [
                connection,
                entry - bay.forward * STREET_APPROACH_M,
                entry,
                bay.pos,
            ],
            None,
        ));
    }
    let blocked = |feet: [&[Vector2]; 3]| {
        sweep_blocked(row, feet, support, &collision, |foot| {
            meets_other_bay(foot, slot, footprints, others)
        })
    };
    let mut first = None;
    for (gate, &[connection, approach]) in paths.iter().enumerate() {
        let aisle = bay.pos - bay.forward * (bay.length * 0.5 + row.lead);
        let path = [connection, approach, aisle, bay.pos];
        let legs = [
            "the way in from the Driveway",
            "the way to the front of the spot",
            "the way into the spot",
        ];
        let corridors = path.windows(2).zip(legs).filter_map(|(pair, leg)| {
            let delta = pair[1] - pair[0];
            (delta.length_squared() >= 1e-8).then(|| {
                let shape = rectangle(
                    (pair[0] + pair[1]) * 0.5,
                    delta.normalized(),
                    row.body_width,
                    delta.length() + row.body_length,
                );
                (leg, shape)
            })
        });
        // Full turning envelopes prove the orientation change where the path bends: for a car
        // always at the Driveway, where it leaves the street, and elsewhere unless the path is
        // straight through by the class's bend limit.
        let turns = [
            (connection, approach, aisle, "the turn off the Driveway"),
            (approach, aisle, bay.pos, "the turn into the spot"),
        ]
        .into_iter()
        .filter(|&(before, corner, after, _)| {
            (row.turn_at_gate && corner == approach)
                || turns_at(before, corner, after, row.straight_through_cos)
        })
        // Squared to the spot, which lies square to its lot, so a turned lot keeps its envelope.
        .map(|(_, corner, _, part)| {
            let shape = rectangle(corner, bay.forward, row.turn_envelope, row.turn_envelope);
            (part, shape)
        });
        let failure = corridors
            .chain(turns)
            .find_map(|(part, shape)| blocked([&shape; 3]).map(|cause| (part, cause, shape)));
        match failure {
            None => return Ok((path, Some(gate))),
            Some(failure) => {
                first.get_or_insert(failure);
            }
        }
    }
    let Some((part, cause, shape)) = first else {
        return Err("the Driveway must sit at the street edge and point into the lot".into());
    };
    // Only where the straight path fails, so every bay it proves keeps its path bit for bit. A
    // lot pinned to the straight path keeps the straight path's rejection word for word.
    let Some(lines) = lines else {
        return Err(drive_rejection(row, "in", part, cause, shape, false));
    };
    match drive_lines::shortest_route(row, bay, paths, lines, &blocked) {
        Ok((path, gate)) => Ok((path, Some(gate))),
        Err(tried) => Err(drive_lines::no_way(row, part, cause, shape, tried)),
    }
}

// A route's failing leg or bend as a rejection: what blocks it and the room it needs. The
// stage A labels keep their words (`PARK-19`); a drive-through's legs and bends (`PARK-21`) say
// what a corridor or an envelope needs. `way` is "in" or "out". O(1).
fn drive_rejection(
    row: &VehicleProof,
    way: &str,
    part: &str,
    cause: &str,
    shape: [Vector2; 4],
    bend: bool,
) -> Rejection {
    let (noun, width, lead) = (row.noun, row.body_width, row.lead);
    let room = match part {
        "the turn off the Driveway" => format!(
            "a {noun} needs about {} of clear paving just inside the Driveway to turn, so keep the Driveway about {} from the lot's side edges",
            row.turn_room, row.edge_room
        ),
        "the turn into the spot" => format!(
            "a {noun} needs about {} of clear paving in front of the spot to turn in",
            row.turn_room
        ),
        "the way to the front of the spot" => format!(
            "a {noun} drives straight from just inside the Driveway to about {lead} m in front of the spot, on a {width} m strip of clear paving reaching half a {noun} length past both ends"
        ),
        "the way in from the Driveway" | "the way into the spot" => {
            format!("the way needs about {width} m of clear paving")
        }
        _ if bend => format!(
            "a {noun} needs about {} of clear paving to change direction by more than {}°: bend by at most that much at each point, as chords of an arc, or give it the room",
            row.turn_room,
            row.bend_limit_deg
        ),
        _ if row.long_drive.is_some() => format!(
            "a {noun} needs a {width} m strip of clear paving along it, {} m high, reaching {} m past both ends{}",
            row.clear_height,
            row.body_length * 0.5,
            row.long_drive.as_ref().map_or(String::new(), |long| {
                let run = &long.straight_run;
                format!(
                    "; between walls {} m do where it has run straight for {} m and runs straight on for {} m",
                    run.strip_width, run.run_in, run.run_out
                )
            })
        ),
        _ => format!(
            "a {noun} needs a {width} m strip of clear paving along it, reaching half a {noun} length ({} m) past both ends",
            row.body_length * 0.5
        ),
    };
    Rejection {
        reason: format!("no room to drive {way}: {part} {cause} ({room})"),
        shape: Some(shape),
        leg: None,
        route: None,
    }
}

// The bay itself, before any route (`PARK-19`): something to reach it from (a Driveway, or the
// street for a car bay on the street edge), its size, clear of structures and of the other bays,
// and on paving. O(bays + local polygon overlay work).
#[allow(clippy::too_many_arguments)]
fn check_bay(
    row: &VehicleProof,
    slot: usize,
    bays: &[AnchorBay],
    footprints: &[[Vector2; 4]],
    others: &[[Vector2; 4]],
    support: &[Vec<[f64; 2]>],
    reachable: bool,
    collision: &impl Fn(&[Vector2]) -> bool,
) -> Result<(), Rejection> {
    let bay = &bays[slot];
    if !reachable {
        return Err(row.no_driveway.into());
    }
    let [min_width, min_length] = row.min_bay;
    if bay.width < min_width || bay.length < min_length || bay.forward.length_squared() < 0.99 {
        return Err(format!(
            "too small for a {}: make it at least {min_width} m wide and {min_length} m long",
            row.noun
        )
        .into());
    }
    if collision(&footprints[slot]) {
        return Err(row.in_structure.into());
    }
    // Authored surfaces stop a few centimetres short of the lot edge they were drawn to, and
    // bays painted side by side share an edge that rounding may push a hair into the next.
    let inset = rectangle(
        bay.pos,
        bay.forward,
        bay.width - SUPPORT_TOLERANCE_M * 2.0,
        bay.length - SUPPORT_TOLERANCE_M * 2.0,
    );
    if meets_other_bay(&inset, slot, footprints, others) {
        return Err(row.overlaps_bay.into());
    }
    if !covered(&inset, support) {
        return Err(
            "not fully on asphalt or concrete: move the whole spot onto a paved yard surface"
                .into(),
        );
    }
    Ok(())
}

// Whether `foot` meets a bay of the class other than `slot`, or one of `others`. O(bays).
fn meets_other_bay(
    foot: &[Vector2],
    slot: usize,
    footprints: &[[Vector2; 4]],
    others: &[[Vector2; 4]],
) -> bool {
    footprints
        .iter()
        .enumerate()
        .any(|(other, b)| other != slot && overlaps(foot, b))
        || others.iter().any(|b| overlaps(foot, b))
}

// The cause `sweep_blocked` gives for a wall.
const HITS_STRUCTURE: &str = "hits the building or another structure";

// What blocks a swept shape of the class, if anything: unpaved ground first, then a structure,
// then another bay. The shape is given for each of the three in turn, the same one but for a truck
// and trailer on a straight run (`PARK-50`). O(local polygon overlay work + bays).
fn sweep_blocked(
    row: &VehicleProof,
    [paving, walls, bays]: [&[Vector2]; 3],
    support: &[Vec<[f64; 2]>],
    collision: &impl Fn(&[Vector2]) -> bool,
    other_bay: impl Fn(&[Vector2]) -> bool,
) -> Option<&'static str> {
    if !covered(paving, support) {
        Some("leaves the paved yard")
    } else if collision(walls) {
        Some(HITS_STRUCTURE)
    } else if other_bay(bays) {
        Some(row.crosses_bay)
    } else {
        None
    }
}

/// The ground of every passage of `parts` clear for `class`, without the eaves margins that cut its
/// walls, as four asset-local corners each. O(passages).
pub fn lot_passages(
    parts: &[MeshPart],
    class: ProofClass,
) -> impl Iterator<Item = [[f32; 2]; 4]> + '_ {
    parts.iter().flat_map(move |part| {
        part.passages
            .iter()
            .filter(move |passage| passage.clear_height_m >= class.proof().clear_height)
            .filter_map(move |passage| passage_rectangle(part, passage, false))
            .map(|[a, b]| [a, [b[0], a[1]], b, [a[0], b[1]]])
    })
}

/// A Driveway admits freight by its `vehicle_class` alone (owner decision 11). O(1).
pub fn is_freight_class(class: Option<&str>) -> bool {
    class.map(str::trim) == Some("freight")
}

/// Whether a truck may stop at a loading bay: its class is `freight` or absent, or
/// `combination`, whose dock a truck or a van uses as any other (`PARK-49`). O(1).
pub fn is_dock_class(class: Option<&str>) -> bool {
    class.is_none_or(|class| class.trim() == "freight") || is_combination_class(class)
}

/// Whether a loading bay is one a truck and trailer may use (`PARK-49`): its class is
/// `combination`. O(1).
pub fn is_combination_class(class: Option<&str>) -> bool {
    class.map(str::trim) == Some("combination")
}

#[cfg(test)]
mod tests {
    use super::super::geometry::precise;
    use super::*;

    // The junction rule's slack (`ZONE-23`), on the dump's numbers: `b28`'s 6 m cut ends 4 um
    // past its end mouth by float rounding and is clear; 1 cm past is not, nor is `b22`'s cut
    // 3 m into its start junction.
    #[test]
    fn a_kerb_cut_touching_the_mouth_is_clear_of_the_junction() {
        let edge = crate::simulation::network::graph::Edge {
            physical_length: 60.0,
            start_clip: 10.000_004,
            end_clip: 7.000_000_5,
            ..Default::default()
        };
        assert!(kerb_cut_clear_of_junctions(&edge, 50.000_004, 6.0));
        assert!(!kerb_cut_clear_of_junctions(&edge, 50.01, 6.0));
        assert!(kerb_cut_clear_of_junctions(&edge, 13.0, 6.0));
        assert!(!kerb_cut_clear_of_junctions(&edge, 10.000_004, 6.0));
    }
    // A loading bay at `x`, its entry edge on z = 0 facing +z, reached from a gate at
    // (0, -20) facing +z, on a yard paved 40 m square, with one wall box. The dock proof as
    // `lot_proof` runs it, without a city: the gate's road connection a metre outside it.
    fn freight_route(x: f32, wall: [Vector2; 4]) -> Result<([Vector2; 4], Option<usize>), Rejection> {
        let forward = Vector2::new(0.0, 1.0);
        let dock = AnchorBay {
            pos: Vector2::new(x, 4.0),
            forward,
            width: 3.5,
            length: 8.0,
        };
        let footprints = [rectangle(dock.pos, forward, dock.width, dock.length)];
        let yard = precise(&rectangle(Vector2::ZERO, forward, 40.0, 50.0));
        let gate = Vector2::new(0.0, -20.0);
        let lead = ProofClass::Freight.proof().lead;
        validate_bay(
            ProofClass::Freight,
            0,
            &[dock],
            &footprints,
            &[],
            &[yard],
            true,
            &[[gate - forward, gate + forward * lead]],
            None,
            None,
            |foot| overlaps(foot, &wall),
        )
    }

    #[test]
    fn a_straight_freight_route_needs_no_envelope_and_a_bend_over_15_degrees_does() {
        // Clear of every corridor, inside the 8.45 m square at the approach (0, -15.75).
        let wall = rectangle(Vector2::new(-3.6, -15.5), Vector2::new(0.0, 1.0), 1.2, 5.0);
        let (path, gate) = freight_route(0.0, wall).unwrap_or_else(|r| panic!("{}", r.reason));
        assert_eq!(gate, Some(0));
        assert_eq!(path[1], Vector2::new(0.0, -15.75));
        assert_eq!(path[2], Vector2::new(0.0, -4.25), "the aisle is one truck lead before the bay");
        // 3 m across over 11.5 m bends by 14.6°: still straight through for a truck.
        assert!(freight_route(3.0, wall).is_ok());
        // 4 m across bends by 19.2°: the turn off the Driveway needs its square and hits the wall.
        let rejection = freight_route(4.0, wall).expect_err("a bend needs an envelope");
        assert_eq!(
            rejection.reason,
            "no room to drive in: the turn off the Driveway hits the building or another structure (a truck needs about 8.5 m by 8.5 m of clear paving just inside the Driveway to turn, so keep the Driveway about 4.25 m from the lot's side edges)"
        );
        let shape = rejection.shape.expect("the failing square");
        assert!((shape[0].distance_to(shape[1]) - 8.45).abs() < 1e-4, "{shape:?}");
        assert!((shape[1].distance_to(shape[2]) - 8.45).abs() < 1e-4, "{shape:?}");
    }

    #[test]
    fn a_dock_needs_a_gate_room_for_a_truck_and_a_lane_through_its_building() {
        let forward = Vector2::new(0.0, 1.0);
        let small = AnchorBay {
            pos: Vector2::new(0.0, 4.0),
            forward,
            width: 2.9,
            length: 8.0,
        };
        let footprints = [rectangle(small.pos, forward, small.width, small.length)];
        let prove = |bay: AnchorBay, has_gate, wall: &[Vector2]| {
            validate_bay(
                ProofClass::Freight,
                0,
                &[bay],
                &footprints,
                &[],
                &[],
                has_gate,
                &[],
                None,
                None,
                |foot| overlaps(foot, wall),
            )
            .err()
            .map(|r| r.reason)
        };
        let nowhere = rectangle(Vector2::new(100.0, 100.0), forward, 1.0, 1.0);
        assert_eq!(
            prove(AnchorBay { ..small }, false, &nowhere).as_deref(),
            Some("needs a freight Driveway at least 4 m wide: trucks use no car Driveway")
        );
        assert_eq!(
            prove(AnchorBay { ..small }, true, &nowhere).as_deref(),
            Some("too small for a truck: make it at least 3 m wide and 8 m long")
        );
        let bunker = rectangle(Vector2::new(0.0, 4.0), forward, 12.0, 16.0);
        assert_eq!(
            prove(AnchorBay { width: 3.5, ..small }, true, &bunker).as_deref(),
            Some("inside the building: mark the lane as a Passage on its mesh part")
        );
    }
}
