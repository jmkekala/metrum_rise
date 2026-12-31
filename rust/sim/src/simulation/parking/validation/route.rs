// SPDX-License-Identifier: GPL-3.0-or-later

//! The dock proof with drive-through routes (`PARK-21`): a loading bay may name an exit gate and
//! carry waypoints, and then its way in and its way out are polylines proven leg by leg.
//!
//! A way in is the arrival gate's road connection, its approach (one lead inside the gate), the
//! waypoints (or, without any, the derived aisle one lead before the bay) and the stop at the
//! bay's centre. A way out is the stop, the waypoints, the exit gate's approach and its road
//! connection. Each way is proven by these rules, in this order, and the first that fails is the
//! rejection, naming the leg or bend:
//!
//! 1. at most `MAX_ROUTE_POINTS` points;
//! 2. no leg shorter than `MIN_LEG_M`;
//! 3. the leg into the stop, and the leg out of it, run along the bay's direction within the
//!    class's bend limit (15° for a truck): a truck stands in its bay and leaves it forward, or
//!    backs out of it (below);
//! 4. simple: no two legs that do not share a point come within `MIN_LEG_M` of each other (the
//!    tick finds a truck's leg from its position); the way in and the way out may cross;
//! 5. every leg's corridor (the body's width, the leg plus one body length, centred on the leg)
//!    is paved, clear of the class's structures (passages cut) and of every other bay;
//! 6. at every inner point where the way bends by more than the class's limit, the class's turn
//!    envelope (a square of the body's diagonal, squared to the bay) is paved and clear the same
//!    way. A through route's stop is an inner point of the drive: the bend from the last leg in
//!    to the first leg out is checked there too.
//!
//! A way out whose first leg runs back out of the bay, within the bend limit, starts in reverse
//! (`PARK-61`): the truck backs along it to the way's first bend of more than 90°, where it stops,
//! and drives forward from there. It has the rules above, each leg of either stretch, and two more:
//! it must turn round so before the exit gate, and there the truck keeps its heading within the
//! bend limit, for a standing truck cannot turn. Rule 4 holds for each stretch by itself: the tick
//! knows which one a truck drives (`ParkingTrip::backed_out`).
//!
//! A dock without an exit and without waypoints is proven by the stage A rule
//! (`validate_bay`) unchanged.
//!
//! A `combination` dock (`PARK-49`) is proven by the rules above with its own row and, in place of
//! rule 6, by its row's `long_drive`: it names an exit; both gates are at least the row's width;
//! the way in runs along the bay, within the bend limit, for the last 22 m before the stop; no
//! point of the drive, the stop included, bends by more than the limit; and every bend turns on
//! at least 12 m. Its 9 m corridor narrows to 3.5 m between walls where the drive runs straight
//! (`PARK-50`, `straight`).
//!
//! A car place's own route (`PARK-26`, `validate_car_route`) is proven by the same rules with the
//! car's sizes (30° bends): the road connection of a car Driveway, the waypoints, the stop. It has
//! no approach and no way out; its waypoint 1 must lie inside the lot straight ahead of the
//! Driveway it starts from.

use super::super::geometry::rectangle;
use super::{
    AnchorBay, HITS_STRUCTURE, LongDrive, ProofClass, Rejection, VehicleProof, check_bay, drive_rejection, meets_other_bay,
    sweep_blocked, turns_at, validate_bay,
};
use crate::assets::asset::validation::MAX_ROUTE_POINTS;
use godot::prelude::Vector2;

mod straight;
use straight::Drive;

// The shortest leg a route may have, and the closest two of its legs that share no point may
// come: the tick's tolerance for finding a truck's leg from its position is 5 cm.
pub(super) const MIN_LEG_M: f32 = 0.1;

// How far below the least radius a bend may measure (`PARK-49`): waypoints are authored to 0.1 mm
// and proven in the world as `f32`, whose step 20 km from the origin moves the radius a 2.7 m
// chord gives by up to 6 cm.
const RADIUS_TOLERANCE_M: f32 = 0.1;

/// A loading bay's authored drive in the proof's frame (`PARK-21`).
pub struct DockWayInput {
    /// The class the bay is proven for ([`ProofClass::of_dock`]).
    pub class: ProofClass,
    /// Waypoints between the arrival gate's approach and the stop.
    pub route_in: Vec<Vector2>,
    /// Waypoints between the stop and the exit gate's approach.
    pub route_out: Vec<Vector2>,
    /// The exit gate: none named, its index in the usable gates, or the name it gives when no
    /// usable gate has it.
    pub exit: Option<Result<usize, String>>,
    /// The lot's passages high enough for the class, for a truck and trailer's paving (`PARK-50`).
    pub passages: Vec<[Vector2; 4]>,
}

impl Default for DockWayInput {
    fn default() -> Self {
        Self {
            class: ProofClass::Freight,
            route_in: Vec::new(),
            route_out: Vec::new(),
            exit: None,
            passages: Vec::new(),
        }
    }
}

impl DockWayInput {
    // Whether the bay carries anything of stage B, or is one a truck and trailer drives through;
    // without, the stage A proof stands. O(1).
    fn authored(&self) -> bool {
        self.class.proof().long_drive.is_some()
            || self.exit.is_some()
            || !self.route_in.is_empty()
            || !self.route_out.is_empty()
    }
}

/// A proven dock: the row's four points (gate connection, approach, the point before the stop,
/// the stop), its whole way in and way out when authored (`PARK-21`; both empty for a stage A
/// dock, the way out empty for one that backs out), and the gates it arrives and leaves by.
/// `back_to` is the point of `route_out` at which reversing ends (`PARK-61`), 0 for a way out
/// driven forward from the stop.
pub struct ProvenDock {
    pub path: [Vector2; 4],
    pub route_in: Vec<Vector2>,
    pub route_out: Vec<Vector2>,
    pub back_to: usize,
    pub arrive: usize,
    pub leave: usize,
}

/// The dock proof of loading bay `slot` through gate `only`, or through the first of `gates`
/// that proves it when `None`. Stage A's proof for a truck's bay without an exit or waypoints; the
/// module's rules for one with them. `gates` are the usable freight gates' road connections and
/// approaches, `widths` their widths, which a `combination` bay's row may refuse. O(gates × (points² + points × local overlay work)), points
/// at most `MAX_ROUTE_POINTS`; an edit or load boundary.
#[allow(clippy::too_many_arguments)]
pub fn validate_dock(
    slot: usize,
    bays: &[AnchorBay],
    footprints: &[[Vector2; 4]],
    others: &[[Vector2; 4]],
    support: &[Vec<[f64; 2]>],
    has_gate: bool,
    gates: &[[Vector2; 2]],
    widths: &[f32],
    only: Option<usize>,
    way: &DockWayInput,
    collision: impl Fn(&[Vector2]) -> bool,
) -> Result<ProvenDock, Rejection> {
    let (offset, tried) = match only {
        Some(gate) => (gate, &gates[gate..=gate]),
        None => (0, gates),
    };
    if !way.authored() {
        let (path, gate) = validate_bay(
            way.class,
            slot,
            bays,
            footprints,
            others,
            support,
            has_gate,
            tried,
            None,
            None,
            collision,
        )?;
        // A dock never opens onto the street, so its route always names a gate.
        let gate = gate.map_or(offset, |gate| offset + gate);
        return Ok(ProvenDock {
            path,
            route_in: Vec::new(),
            route_out: Vec::new(),
            back_to: 0,
            arrive: gate,
            leave: gate,
        });
    }
    let row = way.class.proof();
    let bay = &bays[slot];
    // Every usable gate is wide enough for a truck; a truck and trailer may find none.
    let wide = |gate: usize| widths[gate] >= row.min_gate;
    let has_gate = has_gate && (gates.is_empty() || (0..gates.len()).any(wide));
    check_bay(
        row, slot, bays, footprints, others, support, has_gate, &collision,
    )?;
    let narrow = |gate: usize, part: &str, leg: [Vector2; 2]| Rejection {
        leg: Some(leg),
        ..format!(
            "{part} passes a {} m gate: a {} needs a freight Driveway at least {} m wide",
            widths[gate], row.noun, row.min_gate
        )
        .into()
    };
    let exit = match &way.exit {
        None if row.long_drive.is_some() => {
            return Err(format!(
                "a {} never backs, so it needs an exit: name a second freight Driveway at least {} m wide",
                row.noun, row.min_gate
            )
            .into());
        }
        None => None,
        Some(Ok(gate)) => Some(*gate),
        Some(Err(name)) => {
            return Err(format!(
                "its exit '{name}' is not a usable gate: name a freight Driveway at least {} m wide on the street edge, pointing into the lot",
                row.min_gate
            )
            .into());
        }
    };
    let blocked = |feet: [&[Vector2]; 3]| {
        sweep_blocked(row, feet, support, &collision, |foot| {
            meets_other_bay(foot, slot, footprints, others)
        })
    };
    let derived = way.route_in.is_empty();
    let aisle = bay.pos - bay.forward * (bay.length * 0.5 + row.lead);
    let middle = if derived {
        std::slice::from_ref(&aisle)
    } else {
        &way.route_in[..]
    };
    // The way out as the whole drive of a truck and trailer needs it, before the way in is proven.
    let leave = exit.map(|exit| {
        let [connection, approach] = gates[exit];
        let mut route = Vec::with_capacity(way.route_out.len() + 3);
        route.push(bay.pos);
        route.extend_from_slice(&way.route_out);
        route.extend([approach, connection]);
        (exit, route)
    });
    let drive = |route_in: &[Vector2]| {
        let (long, (_, route_out)) = (row.long_drive.as_ref()?, leave.as_ref()?);
        Some(Drive::new(&long.straight_run, route_in, route_out, &way.passages))
    };
    let mut first = None;
    let mut proven = None;
    for (gate, &[connection, approach]) in tried.iter().enumerate() {
        if !wide(offset + gate) {
            let leg = [connection, approach];
            first.get_or_insert_with(|| narrow(offset + gate, "the way in from the Driveway", leg));
            continue;
        }
        let mut route = Vec::with_capacity(middle.len() + 3);
        route.extend([connection, approach]);
        route.extend_from_slice(middle);
        route.push(bay.pos);
        match prove_way(row, Way::In { derived }, &route, bay.forward, drive(&route).as_ref(), &blocked) {
            Ok(()) => {
                proven = Some((offset + gate, route));
                break;
            }
            Err(rejection) => {
                first.get_or_insert(rejection);
            }
        }
    }
    let Some((arrive, route_in)) = proven else {
        return Err(first.unwrap_or_else(|| {
            "the Driveway must sit at the street edge and point into the lot".into()
        }));
    };
    let n = route_in.len();
    let through = drive(&route_in);
    let mut back_to = 0;
    let route_out = match leave {
        None => Vec::new(),
        Some((exit, route)) => {
            let [connection, approach] = gates[exit];
            if !wide(exit) {
                let leg = [approach, connection];
                return Err(narrow(exit, "the way out through the exit Driveway", leg));
            }
            back_to = reversing_end(row, &route, bay.forward)?;
            prove_way(row, Way::Out { back_to }, &route, bay.forward, through.as_ref(), &blocked)?;
            // The stop is an inner point of the drive through: the truck keeps its heading
            // there unless the envelope proves the change; a truck and trailer keeps it.
            if let Some(long) = &row.long_drive {
                let points = [route_in[n - 2], bay.pos, route[1]];
                if let Some(rejection) = refused_bend(row, long, "the turn through the spot", points) {
                    return Err(rejection);
                }
            } else if turns_at(route_in[n - 2], bay.pos, ahead_of_stop(&route, back_to), row.straight_through_cos) {
                let shape = rectangle(bay.pos, bay.forward, row.turn_envelope, row.turn_envelope);
                if let Some(cause) = blocked([&shape; 3]) {
                    let part = "the turn through the spot";
                    return Err(drive_rejection(row, "out", part, cause, shape, true));
                }
            }
            route
        }
    };
    Ok(ProvenDock {
        path: [route_in[0], route_in[1], route_in[n - 2], route_in[n - 1]],
        leave: exit.unwrap_or(arrive),
        route_in,
        route_out,
        back_to,
        arrive,
    })
}

// The point of way out `route` at which reversing ends (`PARK-61`): its first bend of more than
// 90°, for one whose first leg runs back out of the bay within the class's bend limit; 0 for any
// other, driven forward (rule 3 judges its first leg), and for a truck and trailer, which never
// backs. An error when it turns round nowhere: no vehicle backs through the exit gate. O(points).
fn reversing_end(row: &VehicleProof, route: &[Vector2], forward: Vector2) -> Result<usize, Rejection> {
    let backs = (route[0] - route[1]).normalized().dot(forward) >= row.straight_through_cos;
    if !backs || row.long_drive.is_some() {
        return Ok(0);
    }
    let n = route.len();
    (1..n - 1)
        .find(|&j| (route[j] - route[j - 1]).dot(route[j + 1] - route[j]) < 0.0)
        .ok_or_else(|| Rejection {
            leg: Some([route[n - 2], route[n - 1]]),
            ..format!(
                "the way out runs backward all the way to the street: a {} backs out of its spot, stops and drives forward through the exit Driveway, so put a waypoint where it stops and lead the way back from there",
                row.noun
            )
            .into()
        })
}

// A point ahead of the vehicle at its stop, for the bend from the way in to the way out `route`:
// the way out's next point, or, backing out along it, that point mirrored in the stop. O(1).
fn ahead_of_stop(route: &[Vector2], back_to: usize) -> Vector2 {
    if back_to == 0 { route[1] } else { mirrored(route[1], route[0]) }
}

// Point `p` mirrored in `centre`. O(1).
fn mirrored(p: Vector2, centre: Vector2) -> Vector2 {
    centre + (centre - p)
}

/// What every rejection of a car place's own route ends with (`PARK-26`): no other route is
/// tried for it.
pub(in crate::simulation::parking) const OWN_ROUTE_HINT: &str =
    "This spot follows its own route: move its waypoints, or choose Back to automatic";

/// The proof of car place `slot`'s own route (`PARK-26`): the road connection of a usable car
/// Driveway, the waypoints `route_in`, the stop. `paths` are the usable car Driveways' road
/// connections and approaches, `inward` their unit inward headings. The route starts at a
/// Driveway whose mouth (one lead before its approach) waypoint 1 lies past, along its inward
/// heading, and whose road connection it lies within the car's 30° of straight ahead of; of the
/// Driveways it so starts at, the first in `paths` order that proves the route by the module's
/// rules is its gate. It ends at the stop, its last leg within 30° of the place's direction. No
/// other route is tried: a failure rejects the place with the reason, the route it was tried
/// along and [`OWN_ROUTE_HINT`]. Returns the whole route and its gate's index in `paths`.
/// O(gates × (points² + points × local overlay work)), points at most `MAX_ROUTE_POINTS`; an
/// edit or load boundary.
#[allow(clippy::too_many_arguments)]
pub fn validate_car_route(
    slot: usize,
    bays: &[AnchorBay],
    footprints: &[[Vector2; 4]],
    support: &[Vec<[f64; 2]>],
    has_driveway: bool,
    paths: &[[Vector2; 2]],
    inward: &[Vector2],
    route_in: &[Vector2],
    collision: impl Fn(&[Vector2]) -> bool,
) -> Result<(Vec<Vector2>, usize), Rejection> {
    let row = ProofClass::Car.proof();
    let bay = &bays[slot];
    check_bay(
        row, slot, bays, footprints, &[], support, has_driveway, &collision,
    )?;
    let blocked = |feet: [&[Vector2]; 3]| {
        sweep_blocked(row, feet, support, &collision, |foot| {
            meets_other_bay(foot, slot, footprints, &[])
        })
    };
    let whole = |connection: Vector2| {
        let mut route = Vec::with_capacity(route_in.len() + 2);
        route.push(connection);
        route.extend_from_slice(route_in);
        route.push(bay.pos);
        route
    };
    let mut failed = None;
    for (gate, (&path, &inward)) in paths.iter().zip(inward).enumerate() {
        if !starts_at(path, inward, route_in[0]) {
            continue;
        }
        let [connection, _] = path;
        let route = whole(connection);
        match prove_way(row, Way::Car, &route, bay.forward, None, &blocked) {
            Ok(()) => return Ok((route, gate)),
            Err(rejection) => {
                failed.get_or_insert(Rejection {
                    route: Some(route),
                    ..rejection
                });
            }
        }
    }
    let rejection = failed.unwrap_or_else(|| {
        let reason = format!(
            "its own route starts at no Driveway: put waypoint 1 inside the lot straight ahead of a car Driveway that points into the lot (within {}° of the Driveway's direction)",
            row.bend_limit_deg
        );
        // Drawn from the first usable Driveway, its first leg the one that fails.
        let route = paths.first().map(|&[connection, _]| whole(connection));
        Rejection {
            reason,
            shape: None,
            leg: route.as_ref().map(|route| [route[0], route[1]]),
            route,
        }
    });
    Err(Rejection {
        reason: format!("{}. {OWN_ROUTE_HINT}", rejection.reason),
        ..rejection
    })
}

/// Whether a car place's own route whose waypoint 1 is `first` starts at the car Driveway with
/// road connection and approach `path` and unit inward heading `inward` (`PARK-26`): `first` lies
/// inside the lot past the Driveway's mouth, one lead before its approach, and within the car's
/// bend limit of straight ahead of its road connection. O(1).
pub(in crate::simulation::parking) fn starts_at(
    [connection, approach]: [Vector2; 2],
    inward: Vector2,
    first: Vector2,
) -> bool {
    let row = ProofClass::Car.proof();
    let mouth = approach - inward * row.lead;
    let lead = first - connection;
    (first - mouth).dot(inward) > 0.0
        && lead.length_squared() >= 1e-8
        && lead.normalized().dot(inward) >= row.straight_through_cos
}

/// A proven car route as the place row holds it (`PARK-26`): its four `path` points (the route
/// itself; for three points, the leg into the spot split at its middle, the same line) and the
/// whole route when it is longer, for the long-way pool (`PARK-25`). O(points).
pub fn car_row_path(
    route: &[Vector2],
) -> ([Vector2; 4], Option<&[Vector2]>) {
    if let [connection, waypoint, stop] = *route {
        return ([connection, waypoint, (waypoint + stop) * 0.5, stop], None);
    }
    let n = route.len();
    let path = [route[0], route[1], route[n - 2], route[n - 1]];
    (path, (n > 4).then_some(route))
}

/// One arrival gate and one departure gate per building (`PARK-19`, `PARK-21`): the first dock
/// takes the first gate, in anchor order, that `prove` proves its way in through, and leaves by
/// its exit, or by that gate when it names none; every later dock must arrive through that gate
/// and leave by that departure gate. A later dock that only another arrival gate proves is
/// rejected as differing, as is one that leaves by another gate. `prove(slot, only)` is the dock
/// proof of dock `slot` through gate `only`, or through the first gate that proves it when
/// `None`. Shared by the placed lot and the asset editor. O(docks × gates) proofs, two per later
/// dock that fails.
pub fn dock_ways(
    docks: usize,
    prove: impl Fn(usize, Option<usize>) -> Result<ProvenDock, Rejection>,
) -> Vec<Result<ProvenDock, Rejection>> {
    let mut building = None;
    (0..docks)
        .map(|slot| match building {
            None => prove(slot, None).inspect(|dock| building = Some((dock.arrive, dock.leave))),
            Some((arrive, leave)) => prove(slot, Some(arrive))
                .map_err(|rejection| {
                    if prove(slot, None).is_ok() {
                        "its Driveway differs from the building's first loading bay's".into()
                    } else {
                        rejection
                    }
                })
                .and_then(|dock| {
                    if dock.leave == leave {
                        Ok(dock)
                    } else {
                        Err("its exit differs from the building's first loading bay's: every loading bay of a building leaves by the same Driveway".into())
                    }
                }),
        })
        .collect()
}

/// The turn envelopes a proven drive-through needs, as its proof checked them, for the editor's
/// drawing (`PARK-21`): the class's square at every inner point of either way bending more than
/// the class's limit, and at the stop when the drive turns there. Empty for a stage A dock.
/// O(points).
pub(in crate::simulation::parking) fn drive_envelopes(
    dock: &ProvenDock,
    forward: Vector2,
) -> Vec<[Vector2; 4]> {
    let row = ProofClass::Freight.proof();
    // Where a truck stops backing it keeps its heading (`PARK-61`): no envelope.
    let bends = |points: &[Vector2], back_to: usize| {
        (1..points.len().saturating_sub(1))
            .filter(|&j| j != back_to && turns_at(points[j - 1], points[j], points[j + 1], row.straight_through_cos))
            .map(|j| points[j])
            .collect::<Vec<_>>()
    };
    let mut corners = bends(&dock.route_in, 0);
    corners.extend(bends(&dock.route_out, dock.back_to));
    let n = dock.route_in.len();
    if n >= 2
        && dock.route_out.len() >= 2
        && turns_at(
            dock.route_in[n - 2],
            dock.route_in[n - 1],
            ahead_of_stop(&dock.route_out, dock.back_to),
            row.straight_through_cos,
        )
    {
        corners.push(dock.route_in[n - 1]);
    }
    corners
        .into_iter()
        .map(|p| rectangle(p, forward, row.turn_envelope, row.turn_envelope))
        .collect()
}

/// The waypoints of a turn the asset editor's arc helper lays (`PARK-21`): from `start`,
/// heading `heading`, an arc of `radius` metres turning `angle_deg` degrees to the left (as a
/// driver sees it, `+Y` up) or the right, as chords whose ends lie on the circle. A chord turns
/// by `angle / chords`, the first and the last half that against the straight before and after,
/// and `chords = floor(angle / limit) + 1` keeps every bend under the class's limit `limit_deg`,
/// as the proof requires: for a truck's 15°, 13 chords for a half circle and 7 for a quarter
/// turn; for a car's 30° (`PARK-26`), 7 and 4. Points are rounded to 0.1 mm, as an authored TOML
/// holds them; the rounding moves a bend by far less than the margin left under the limit.
/// Returns the chord ends after `start`, at most `MAX_ROUTE_POINTS`. O(chords).
pub fn arc_waypoints(
    start: Vector2,
    heading: Vector2,
    radius: f32,
    angle_deg: f32,
    left: bool,
    limit_deg: u32,
) -> Result<Vec<Vector2>, String> {
    if !(radius.is_finite() && radius > 0.0 && angle_deg.is_finite() && angle_deg > 0.0 && angle_deg <= 360.0) {
        return Err("An arc needs a radius above 0 m and an angle above 0° and up to 360°".into());
    }
    if heading.length_squared() < 1e-8 {
        return Err("The arc's start has no heading: move its waypoint off the point before it".into());
    }
    let h = heading.normalized();
    // Toward the centre: a driver facing `h` with `+Y` up has `(-h.z, h.x)` on the right.
    let n = if left { Vector2::new(h.y, -h.x) } else { Vector2::new(-h.y, h.x) };
    let chords = (angle_deg / limit_deg as f32).floor() as usize + 1;
    if chords > MAX_ROUTE_POINTS - 3 {
        return Err(format!("A way holds at most {} waypoints", MAX_ROUTE_POINTS - 3));
    }
    let step = angle_deg.to_radians() / chords as f32;
    let round = |v: f32| (v * 10_000.0).round() / 10_000.0;
    Ok((1..=chords)
        .map(|k| {
            let phi = step * k as f32;
            // On the circle through `start` tangent to `h`: c - n r cos φ + h r sin φ, c = start + n r.
            let p = start + n * (radius * (1.0 - phi.cos())) + h * (radius * phi.sin());
            Vector2::new(round(p.x), round(p.y))
        })
        .collect())
}

#[derive(Clone, Copy)]
pub(super) enum Way {
    // A way in; `derived` when its one middle point is the aisle, not an authored waypoint.
    In { derived: bool },
    // A way out, reversing to its point `back_to` (`PARK-61`; 0: forward all the way).
    Out { back_to: usize },
    // A car place's own way in (`PARK-26`): the road connection, waypoints 1 to n - 2, the stop.
    Car,
}

impl Way {
    fn word(self) -> &'static str {
        match self {
            Self::In { .. } | Self::Car => "in",
            Self::Out { .. } => "out",
        }
    }

    // The words for leg `i` (point i to point i + 1) of a way of `n` points. O(1).
    fn leg(self, i: usize, n: usize) -> String {
        match self {
            Self::Car if i == 0 => "the way in from the Driveway to waypoint 1".into(),
            Self::Car if i == n - 2 => format!("the way into the spot from waypoint {i}"),
            Self::Car => format!("the way in from waypoint {i} to waypoint {}", i + 1),
            Self::In { .. } if i == 0 => "the way in from the Driveway".into(),
            Self::In { derived: true } if i == 1 => "the way to the front of the spot".into(),
            Self::In { derived: true } => "the way into the spot".into(),
            Self::In { .. } if i == n - 2 => {
                format!("the way into the spot from waypoint {}", n - 3)
            }
            Self::In { .. } if i == 1 => {
                "the way in from the Driveway's approach to waypoint 1".into()
            }
            Self::In { .. } => format!("the way in from waypoint {} to waypoint {i}", i - 1),
            Self::Out { .. } if i == n - 2 => "the way out through the exit Driveway".into(),
            Self::Out { back_to } if i < back_to && i == 0 => {
                "the way out in reverse from the spot to waypoint 1".into()
            }
            Self::Out { back_to } if i < back_to => {
                format!("the way out in reverse from waypoint {i} to waypoint {}", i + 1)
            }
            Self::Out { .. } if i == 0 && n == 3 => {
                "the way out from the spot to the exit Driveway".into()
            }
            Self::Out { .. } if i == 0 => "the way out from the spot to waypoint 1".into(),
            Self::Out { .. } if i == n - 3 => {
                format!("the way out from waypoint {i} to the exit Driveway")
            }
            Self::Out { .. } => format!("the way out from waypoint {i} to waypoint {}", i + 1),
        }
    }

    // The words for the bend at inner point `j` of a way of `n` points. O(1).
    fn bend(self, j: usize, n: usize) -> String {
        match self {
            Self::Car => format!("the bend at waypoint {j}"),
            Self::In { .. } if j == 1 => "the turn off the Driveway".into(),
            Self::In { derived: true } => "the turn into the spot".into(),
            Self::In { .. } => format!("the bend at waypoint {} of the way in", j - 1),
            Self::Out { .. } if j == n - 2 => "the turn onto the exit Driveway".into(),
            Self::Out { back_to } if j < back_to => {
                format!("the bend at waypoint {j} of the way out, in reverse,")
            }
            Self::Out { .. } => format!("the bend at waypoint {j} of the way out"),
        }
    }
}

// Proves one way by the module's rules 1 to 6; `drive` is the whole drive it is part of, for a truck
// and trailer's. O(points² + points × local overlay work), points³ with `drive`.
pub(super) fn prove_way(
    row: &VehicleProof,
    way: Way,
    points: &[Vector2],
    forward: Vector2,
    drive: Option<&Drive>,
    blocked: &impl Fn([&[Vector2]; 3]) -> Option<&'static str>,
) -> Result<(), Rejection> {
    let n = points.len();
    let word = way.word();
    if n > MAX_ROUTE_POINTS {
        let (ends, waypoints) = match way {
            Way::Car => ("road connection", MAX_ROUTE_POINTS - 2),
            _ => ("road connection and approach", MAX_ROUTE_POINTS - 3),
        };
        return Err(format!(
            "the way {word} has {n} points: at most {MAX_ROUTE_POINTS}, its Driveway's {ends} and the spot with at most {waypoints} waypoints"
        )
        .into());
    }
    let on_leg = |rejection: Rejection, i: usize| Rejection {
        leg: Some([points[i], points[i + 1]]),
        ..rejection
    };
    if let Some(i) = (0..n - 1).find(|&i| points[i].distance_to(points[i + 1]) < MIN_LEG_M) {
        let reason = format!(
            "{} is shorter than {MIN_LEG_M} m: remove one of its ends",
            way.leg(i, n)
        );
        return Err(on_leg(reason.into(), i));
    }
    let back_to = if let Way::Out { back_to } = way { back_to } else { 0 };
    // The leg at the bay, and the heading it must keep: into the stop for a way in, out of it
    // for a way out, both along the bay. A way out in reverse runs back along it by its own
    // definition (`reversing_end`).
    let (at_bay, heading) = match way {
        Way::In { .. } | Way::Car => (n - 2, points[n - 1] - points[n - 2]),
        Way::Out { .. } if back_to > 0 => (0, points[0] - points[1]),
        Way::Out { .. } => (0, points[1] - points[0]),
    };
    let off = heading.normalized().dot(forward);
    if off < row.straight_through_cos {
        let degrees = off.clamp(-1.0, 1.0).acos().to_degrees().round();
        let noun = row.noun;
        let fix = match way {
            Way::In { .. } | Way::Car => format!(
                "a {noun} drives into its spot along it, so put the last waypoint in line behind the spot"
            ),
            Way::Out { .. } if row.long_drive.is_none() => format!(
                "a {noun} leaves its spot along it, so put the first waypoint in line ahead of the spot, or behind it to back out"
            ),
            Way::Out { .. } => format!(
                "a {noun} leaves its spot driving forward, so put the first waypoint in line ahead of the spot"
            ),
        };
        let reason = format!(
            "{} runs {degrees}° off the spot's direction: {fix} (within {}°)",
            way.leg(at_bay, n),
            row.bend_limit_deg
        );
        return Err(on_leg(reason.into(), at_bay));
    }
    if let Some(long) = &row.long_drive {
        if let Way::In { .. } = way {
            check_straight_in(row, long, points, forward, |i| way.leg(i, n))?;
        }
        for j in 1..n - 1 {
            let bend = [points[j - 1], points[j], points[j + 1]];
            if let Some(rejection) = refused_bend(row, long, &way.bend(j, n), bend) {
                return Err(rejection);
            }
        }
    }
    if back_to > 0 {
        // It stops here and drives on: a standing vehicle keeps its heading (`PARK-61`).
        let [before, stop, after] = [points[back_to - 1], points[back_to], points[back_to + 1]];
        if turns_at(mirrored(before, stop), stop, after, row.straight_through_cos) {
            let degrees = (before - stop).angle_to(after - stop).abs().to_degrees().round();
            let reason = format!(
                "{} leaves waypoint {back_to} {degrees}° off the way a {} faces when it has backed there: it drives forward from where it stops, so turn it before or after that waypoint (within {}°)",
                way.leg(back_to, n),
                row.noun,
                row.bend_limit_deg
            );
            return Err(on_leg(reason.into(), back_to));
        }
    }
    for a in 0..n - 1 {
        for b in a + 2..n - 1 {
            // The stretch in reverse and the one forward may cross each other.
            if a < back_to && b >= back_to {
                continue;
            }
            if segment_gap(points[a], points[a + 1], points[b], points[b + 1]) < MIN_LEG_M {
                // A car has no way out to cross.
                let rule = match way {
                    Way::Car => "a way may not cross or touch itself",
                    _ => "a way may not cross or touch itself; the way in and the way out may cross each other",
                };
                let reason = format!(
                    "the way {word} touches itself: {} comes within {MIN_LEG_M} m of {} ({rule})",
                    way.leg(b, n),
                    way.leg(a, n)
                );
                return Err(on_leg(reason.into(), b));
            }
        }
    }
    if let Some(drive) = drive {
        // Every bend is within the limit (`refused_bend`), so the strips are all there is.
        let mut start = if let Way::Out { .. } = way { drive.stop() } else { 0.0 };
        for i in 0..n - 1 {
            for [paving, walls, bays] in drive.strips(row, points[i], points[i + 1], start) {
                if let Some(cause) = blocked([&paving, &walls, &bays]) {
                    let shape = match cause {
                        HITS_STRUCTURE => walls,
                        _ if cause == row.crosses_bay => bays,
                        _ => paving,
                    };
                    return Err(drive_rejection(row, word, &way.leg(i, n), cause, shape, false));
                }
            }
            start += points[i].distance_to(points[i + 1]);
        }
        return Ok(());
    }
    let corridors = (0..n - 1).map(|i| {
        let delta = points[i + 1] - points[i];
        let shape = rectangle(
            (points[i] + points[i + 1]) * 0.5,
            delta.normalized(),
            row.body_width,
            delta.length() + row.body_length,
        );
        (way.leg(i, n), shape, false)
    });
    // Squared to the bay, as stage A squares its envelopes.
    let bends = (1..n - 1)
        .filter(|&j| {
            (back_to == 0 || j != back_to) && turns_at(
                points[j - 1],
                points[j],
                points[j + 1],
                row.straight_through_cos,
            )
        })
        .map(|j| {
            let shape = rectangle(points[j], forward, row.turn_envelope, row.turn_envelope);
            (way.bend(j, n), shape, true)
        });
    for (part, shape, bend) in corridors.chain(bends) {
        if let Some(cause) = blocked([&shape; 3]) {
            return Err(drive_rejection(row, word, &part, cause, shape, bend));
        }
    }
    Ok(())
}

// A truck and trailer's way in (`PARK-49`): every leg any part of which lies within the row's
// straight run of the stop runs along the bay within the bend limit. The last leg is rule 3's.
// `leg` names a leg. O(points).
fn check_straight_in(
    row: &VehicleProof,
    long: &LongDrive,
    points: &[Vector2],
    forward: Vector2,
    leg: impl Fn(usize) -> String,
) -> Result<(), Rejection> {
    let n = points.len();
    let mut before_stop = 0.0;
    for i in (0..n - 1).rev() {
        // A millimetre of slack for a run authored to end exactly at its least length.
        if before_stop >= long.straight_before_stop - 1e-3 {
            break;
        }
        let along = points[i + 1] - points[i];
        let off = along.normalized().dot(forward);
        if off < row.straight_through_cos {
            let degrees = off.clamp(-1.0, 1.0).acos().to_degrees().round();
            return Err(Rejection {
                leg: Some([points[i], points[i + 1]]),
                ..format!(
                    "{} runs {degrees}° off the spot's direction {before_stop:.1} m before the stop: a {} drives the last {} m along its spot (within {}°)",
                    leg(i), row.noun, long.straight_before_stop, row.bend_limit_deg
                )
                .into()
            });
        }
        before_stop += along.length();
    }
    Ok(())
}

// Why a truck and trailer cannot take the bend at `corner` (`PARK-49`), named `part`, its leg the
// one after the bend: it bends by more than the row's limit, or its shorter leg as a chord turns
// on less than the least radius. `None` for one it takes. O(1).
fn refused_bend(
    row: &VehicleProof,
    long: &LongDrive,
    part: &str,
    [before, corner, after]: [Vector2; 3],
) -> Option<Rejection> {
    let (a, b) = (corner - before, after - corner);
    let bend = a.cross(b).atan2(a.dot(b)).abs();
    let noun = row.noun;
    let reason = if turns_at(before, corner, after, row.straight_through_cos) {
        format!(
            "{part} bends by {:.0}°: a {noun} bends by at most {}° at each point, as chords of an arc of at least {} m radius",
            bend.to_degrees(),
            row.bend_limit_deg,
            long.min_radius
        )
    } else {
        let radius = a.length().min(b.length()) / (2.0 * (bend * 0.5).sin());
        if radius >= long.min_radius - RADIUS_TOLERANCE_M {
            return None;
        }
        format!(
            "{part} turns on a {radius:.1} m radius: a {noun} needs at least {} m (the shorter leg as a chord of the arc)",
            long.min_radius
        )
    };
    Some(Rejection {
        leg: Some([corner, after]),
        ..reason.into()
    })
}

// The shortest distance between segments a0-a1 and b0-b1: zero when they cross. O(1).
fn segment_gap(a0: Vector2, a1: Vector2, b0: Vector2, b1: Vector2) -> f32 {
    let cross = |o: Vector2, p: Vector2, q: Vector2| (p - o).cross(q - o);
    let (d1, d2) = (cross(b0, b1, a0), cross(b0, b1, a1));
    let (d3, d4) = (cross(a0, a1, b0), cross(a0, a1, b1));
    if d1 * d2 < 0.0 && d3 * d4 < 0.0 {
        return 0.0;
    }
    let to_segment = |p: Vector2, s0: Vector2, s1: Vector2| {
        let along = s1 - s0;
        let length = along.length_squared();
        let t = if length <= 1e-12 {
            0.0
        } else {
            ((p - s0).dot(along) / length).clamp(0.0, 1.0)
        };
        p.distance_to(s0 + along * t)
    };
    to_segment(a0, b0, b1)
        .min(to_segment(a1, b0, b1))
        .min(to_segment(b0, a0, a1))
        .min(to_segment(b1, a0, a1))
}

#[cfg(test)]
mod tests;
