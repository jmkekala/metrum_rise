// SPDX-License-Identifier: GPL-3.0-or-later

//! A proposed own route for a parking spot the lot check rejects (`TOOLS-53`, an authoring
//! helper for `PARK-26`): waypoints from a car Driveway to the spot with every bend under the
//! car's 30°, so the proof needs no turn square, each leg's corridor paved and clear of walls and
//! the other bays, as the proof reads them. It proposes; the lot check decides: the result is
//! proven by `validate_car_route` before it is returned, and nothing here runs in the game.
//!
//! The search is a lattice search over the car's position and heading (`STEP_M` legs, each
//! turning at most `MAX_TURN_STEPS` heading steps of `HEADING_STEP_DEG` from the last, best first
//! by length plus a cost per step turned, positions merged in `CELL_M` cells), every step's
//! corridor checked as the proof checks a leg. Its tightest turn, 20° a metre, is a circle of
//! 2.88 m radius, wider than the 2.5 m a car's bends are drawn with (`CAR_TURN_RADIUS_M`), so the
//! proposal asks no sharper turn of a car than the game draws. Its path of short
//! legs is then cut to the fewest waypoints whose legs are clear and whose bends stay under
//! `BEND_LIMIT_DEG` (a little under the proof's 30°, so the 0.1 mm rounding cannot tip a bend
//! over). Deterministic: ties go to the earlier state, and no state depends on a hash order.

use super::super::super::geometry::rectangle;
use super::super::route::{MIN_LEG_M, starts_at, validate_car_route};
use super::super::{AnchorBay, ProofClass, check_bay, meets_other_bay, sweep_blocked};
use super::{EditorLot, document_lot, waypoints};
use godot::prelude::Vector2;
use serde_json::{Value, json};
use std::cmp::Reverse;
use std::collections::BinaryHeap;

// One leg of the lattice path, metres.
const STEP_M: f32 = 1.0;
// The heading lattice, 36 headings around, the lot's axes among them; a leg turns at most two
// steps from the one before.
const HEADING_STEP_DEG: f32 = 10.0;
const HEADINGS: usize = 36;
const MAX_TURN_STEPS: usize = 2;
// The cell positions are merged in, metres.
const CELL_M: f32 = 0.5;
// The cost of one heading step turned, metres: straight runs win over equal-length weaving.
const TURN_COST_M: f32 = 0.35;
// The bend the cut path may keep at a waypoint, and the last leg's angle off the spot.
const BEND_LIMIT_DEG: f32 = 29.5;
// The lattice states the search expands at most, per Driveway.
const MAX_EXPANDED: usize = 400_000;

/// A proposed own route for a parking spot (`TOOLS-53`), proven by the lot check.
pub(crate) struct RouteProposal {
    /// The waypoints in drive order, rounded to 0.1 mm as an authored TOML holds them.
    pub waypoints: Vec<[f64; 2]>,
    /// The name of the car Driveway the route starts at.
    pub driveway: String,
    /// The route's length from the road connection to the stop, metres.
    pub length_m: f32,
    /// The lattice states the search expanded, over every Driveway tried.
    pub expanded: usize,
}

// The spot, its Driveways and the proof's inputs, read once.
struct Ground<'a> {
    lot: &'a EditorLot<'a>,
    slot: usize,
    bays: Vec<AnchorBay>,
    footprints: Vec<[Vector2; 4]>,
    half: Vector2,
}

impl Ground<'_> {
    // Whether a leg's corridor (the car's width, the leg plus a body length, centred on it) is
    // paved and clear of walls and the other bays, as the proof checks a leg. O(local overlay).
    fn clear(&self, a: Vector2, b: Vector2) -> bool {
        let row = ProofClass::Car.proof();
        let delta = b - a;
        let length = delta.length();
        if length < MIN_LEG_M {
            return false;
        }
        let shape = rectangle(
            (a + b) * 0.5,
            delta / length,
            row.body_width,
            length + row.body_length,
        );
        let collision = self.lot.collision(ProofClass::Car);
        sweep_blocked(row, [&shape; 3], &self.lot.support, &collision, |foot| {
            meets_other_bay(foot, self.slot, &self.footprints, &[])
        })
        .is_none()
    }

    // Whether `p` lies in the lot (waypoints are authored inside it). O(1).
    fn in_lot(&self, p: Vector2) -> bool {
        p.x.abs() <= self.half.x && p.y.abs() <= self.half.y
    }
}

/// Proposes an own route for parking spot `anchor` (`TOOLS-53`): from the car Driveway giving
/// the fewest waypoints (then the shortest route), every bend at most `BEND_LIMIT_DEG`, so no turn
/// square is needed, and every corridor paved and clear of walls and the other bays. Refused for
/// a spot the lot check already accepts, a spot rejected for itself (no route can help) and a
/// lot without a usable car Driveway; "no route found" when the search finds none. `params` is
/// the editor document's, `part_bounds` six floats per mesh part. The result is proven by the
/// lot check before it is returned. O(D × C × H × 3) corridor checks for D Driveways, C lattice
/// cells of the lot and H headings, plus O(P³) bend tests and O(P²) corridor checks to cut a path
/// of P steps; an authoring command, never per frame.
pub(crate) fn propose_car_route(
    params: &Value,
    part_bounds: &[f32],
    anchor: usize,
) -> Result<RouteProposal, String> {
    let params = document_lot(params);
    let lot = EditorLot::parse(&params, part_bounds);
    let a = lot
        .anchors
        .get(anchor)
        .ok_or("The parking spot no longer exists")?;
    if a["anchor_type"] != "parking" {
        return Err("Only a parking spot's route is proposed".into());
    }
    let own = !waypoints(a, "route_in").is_empty();
    match lot
        .car_spots()
        .into_iter()
        .find(|&(index, ..)| index == anchor)
    {
        Some((_, _, Ok(spot))) if spot.kind == "street" => {
            return Err(
                "This spot opens onto the street: a car drives straight in from the road".into(),
            );
        }
        Some((_, _, Ok(spot))) => {
            let how = if own {
                "its own route".to_owned()
            } else {
                format!("the automatic route ({})", spot.kind)
            };
            return Err(format!(
                "This spot is accepted along {how}: it needs no proposal"
            ));
        }
        Some((_, _, Err(_))) => {}
        None => return Err("The parking spot no longer exists".into()),
    }
    let parking = lot.bays("parking", |_| true);
    let slot = parking
        .iter()
        .position(|&(index, _)| index == anchor)
        .ok_or("The parking spot no longer exists")?;
    let bays: Vec<_> = parking.iter().map(|&(_, bay)| bay).collect();
    let footprints: Vec<_> = bays
        .iter()
        .map(|b| rectangle(b.pos, b.forward, b.width, b.length))
        .collect();
    let half = &params["lot_half_extents"];
    let half = Vector2::new(
        half[0].as_f64().unwrap_or(0.0) as f32,
        half[1].as_f64().unwrap_or(0.0) as f32,
    );
    let ground = Ground {
        lot: &lot,
        slot,
        bays,
        footprints,
        half,
    };
    let row = ProofClass::Car.proof();
    let has_driveway = lot.anchors.iter().any(|a| a["anchor_type"] == "driveway");
    check_bay(
        row,
        slot,
        &ground.bays,
        &ground.footprints,
        &[],
        &lot.support,
        has_driveway,
        &lot.collision(ProofClass::Car),
    )
    .map_err(|rejection| {
        format!(
            "The spot itself is rejected, so no route helps: {}",
            rejection.reason
        )
    })?;
    let gates = lot.driveway_paths(ProofClass::Car, |_| true);
    if gates.is_empty() {
        return Err(
            "Add a car Driveway at the street edge first: a spot's route starts at one".into(),
        );
    }
    let mut expanded = 0;
    let mut best: Option<(Vec<Vector2>, f32, &str)> = None;
    for &(name, path, inward, _) in &gates {
        let (found, count) = search(&ground, path, inward);
        expanded += count;
        let Some(steps) = found else { continue };
        let Some((points, length)) = cut(&ground, path, inward, &steps) else {
            continue;
        };
        if best.as_ref().is_none_or(|(kept, kept_length, _)| {
            (points.len(), length) < (kept.len(), *kept_length)
        }) {
            best = Some((points, length, name));
        }
    }
    let Some((points, length, driveway)) = best else {
        return Err(format!(
            "No route found: no way from a car Driveway to this spot keeps every bend under {BEND_LIMIT_DEG}° with its corridors paved and clear ({expanded} states searched)"
        ));
    };
    let round = |v: f32| (f64::from(v) * 10_000.0).round() / 10_000.0 + 0.0;
    let waypoints: Vec<[f64; 2]> = points.iter().map(|p| [round(p.x), round(p.y)]).collect();
    // The lot check decides: the rounded proposal is proven as the spot's own route.
    let mut proposed = params.clone();
    proposed["anchors"][anchor]["route_in"] = json!(waypoints);
    let check = EditorLot::parse(&proposed, part_bounds);
    let paths: Vec<_> = gates.iter().map(|&(_, path, ..)| path).collect();
    let inward: Vec<_> = gates.iter().map(|&(_, _, inward, _)| inward).collect();
    let own: Vec<_> = waypoints
        .iter()
        .map(|&[x, z]| Vector2::new(x as f32, z as f32))
        .collect();
    validate_car_route(
        slot,
        &ground.bays,
        &ground.footprints,
        &check.support,
        has_driveway,
        &paths,
        &inward,
        &own,
        check.collision(ProofClass::Car),
    )
    .map_err(|rejection| format!("The proposal failed the lot check: {}", rejection.reason))?;
    Ok(RouteProposal {
        waypoints,
        driveway: driveway.to_owned(),
        length_m: length,
        expanded,
    })
}

// A lattice state: where the car is, its heading index (`HEADING_STEP_DEG` steps from the
// Driveway's inward heading), the cost so far and the state it came from.
struct State {
    at: Vector2,
    heading: usize,
    cost: f32,
    parent: Option<usize>,
}

// The lattice path from the road connection of Driveway `path` to a point from which the leg
// into the stop is clear and within the limit, or `None`; and the states expanded. Best first by
// cost plus the straight distance to the stop. O(C × H × 3) corridor checks.
fn search(
    ground: &Ground,
    [connection, approach]: [Vector2; 2],
    inward: Vector2,
) -> (Option<Vec<Vector2>>, usize) {
    let row = ProofClass::Car.proof();
    let bay = ground.bays[ground.slot];
    let stop = bay.pos;
    let limit = BEND_LIMIT_DEG.to_radians().cos();
    let headings: Vec<Vector2> = (0..HEADINGS)
        .map(|k| inward.rotated((k as f32 * HEADING_STEP_DEG).to_radians()))
        .collect();
    let mouth = approach - inward * row.lead;
    let columns = (2.0 * ground.half.x / CELL_M).ceil() as usize + 1;
    let rows = (2.0 * ground.half.y / CELL_M).ceil() as usize + 1;
    let cell = |p: Vector2| {
        let x = ((p.x + ground.half.x) / CELL_M).floor() as usize;
        let z = ((p.y + ground.half.y) / CELL_M).floor() as usize;
        x.min(columns - 1) + columns * z.min(rows - 1)
    };
    let mut closed = vec![false; columns * rows * HEADINGS];
    let mut states = vec![State {
        at: connection,
        heading: 0,
        cost: 0.0,
        parent: None,
    }];
    // Ordered by the estimate's bits (non-negative floats order as their bits), then by the
    // state's index, so equal estimates expand in the order they were found.
    let mut open = BinaryHeap::new();
    open.push(Reverse((connection.distance_to(stop).to_bits(), 0usize)));
    let mut expanded = 0;
    while let Some(Reverse((_, index))) = open.pop() {
        let (at, heading, cost) = (states[index].at, states[index].heading, states[index].cost);
        if index > 0 {
            let key = cell(at) * HEADINGS + heading;
            if closed[key] {
                continue;
            }
            closed[key] = true;
            // The leg into the stop: along the spot within the limit, a slight bend here, clear.
            let last = stop - at;
            if last.length() >= MIN_LEG_M {
                let along = last.normalized();
                if along.dot(bay.forward) >= limit
                    && headings[heading].dot(along) >= limit
                    && ground.clear(at, stop)
                {
                    let mut path = vec![stop];
                    let mut walk = Some(index);
                    while let Some(i) = walk {
                        path.push(states[i].at);
                        walk = states[i].parent;
                    }
                    path.reverse();
                    return (Some(path), expanded);
                }
            }
        }
        expanded += 1;
        if expanded > MAX_EXPANDED {
            break;
        }
        // Straight on first, then each side one step, then two: equal estimates keep that order.
        for turn in (0..=2 * MAX_TURN_STEPS)
            .map(|k| k.div_ceil(2) as isize * if k % 2 == 1 { 1 } else { -1 })
        {
            let next = (heading as isize + turn).rem_euclid(HEADINGS as isize) as usize;
            let to = at + headings[next] * STEP_M;
            // Inside the lot past the Driveway's mouth: the street is no place for a waypoint.
            if !ground.in_lot(to)
                || (to - mouth).dot(inward) <= 0.0
                || closed[cell(to) * HEADINGS + next]
            {
                continue;
            }
            if !ground.clear(at, to) {
                continue;
            }
            let cost = cost + STEP_M + TURN_COST_M * turn.unsigned_abs() as f32;
            states.push(State {
                at: to,
                heading: next,
                cost,
                parent: Some(index),
            });
            open.push(Reverse((
                (cost + to.distance_to(stop)).to_bits(),
                states.len() - 1,
            )));
        }
    }
    (None, expanded)
}

// The fewest of the lattice path's points (connection first, stop last) that still make a route:
// waypoint 1 straight ahead of the Driveway, every leg clear, every bend at a kept point and the
// leg into the stop within `BEND_LIMIT_DEG`; ties go to the shorter route. Returns the inner
// points and the length. O(P³) bend tests, O(P²) corridor checks, each pair checked once.
fn cut(
    ground: &Ground,
    path: [Vector2; 2],
    inward: Vector2,
    steps: &[Vector2],
) -> Option<(Vec<Vector2>, f32)> {
    let n = steps.len();
    let forward = ground.bays[ground.slot].forward;
    let limit = BEND_LIMIT_DEG.to_radians().cos();
    let mut clear: Vec<Option<bool>> = vec![None; n * n];
    let mut leg = |i: usize, j: usize| {
        *clear[i * n + j].get_or_insert_with(|| ground.clear(steps[i], steps[j]))
    };
    // best[i * n + j]: the route reaching point j from point i: (waypoints, length, the point before i).
    let mut best: Vec<Option<(usize, f32, usize)>> = vec![None; n * n];
    for j in 1..n - 1 {
        if starts_at(path, inward, steps[j]) && leg(0, j) {
            best[j] = Some((1, steps[0].distance_to(steps[j]), 0));
        }
    }
    let heading = |i: usize, j: usize| (steps[j] - steps[i]).normalized();
    for j in 1..n - 1 {
        for i in 0..j {
            let Some((count, length, _)) = best[i * n + j] else {
                continue;
            };
            let arriving = heading(i, j);
            for l in j + 1..n {
                let leaving = heading(j, l);
                if arriving.dot(leaving) < limit || (l == n - 1 && leaving.dot(forward) < limit) {
                    continue;
                }
                let candidate = (
                    count + usize::from(l < n - 1),
                    length + steps[j].distance_to(steps[l]),
                );
                let better = best[j * n + l].is_none_or(|(c, d, _)| candidate < (c, d));
                if better && leg(j, l) {
                    best[j * n + l] = Some((candidate.0, candidate.1, i));
                }
            }
        }
    }
    let (mut i, mut j) = (1..n - 1)
        .filter_map(|j| best[j * n + n - 1].map(|(c, d, _)| ((c, d), j)))
        .min_by(|a, b| {
            a.0.partial_cmp(&b.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.1.cmp(&b.1))
        })
        .map(|(_, j)| (j, n - 1))?;
    let length = best[i * n + j].map(|(_, d, _)| d)?;
    let mut inner = Vec::new();
    while i > 0 {
        inner.push(steps[i]);
        let before = best[i * n + j].map(|(_, _, before)| before)?;
        (i, j) = (before, i);
    }
    inner.reverse();
    (inner.len() <= crate::assets::asset::validation::MAX_ROUTE_POINTS - 3)
        .then_some((inner, length))
}

#[cfg(test)]
mod tests {
    use super::*;

    // The lattice's tightest turn, `MAX_TURN_STEPS` heading steps a leg, is a circle through the
    // leg ends no tighter than the radius a car's bends are drawn with.
    #[test]
    fn the_lattices_tightest_turn_is_no_tighter_than_a_cars_drawn_bend() {
        let turn = (MAX_TURN_STEPS as f32 * HEADING_STEP_DEG).to_radians();
        let radius = STEP_M / (2.0 * (turn / 2.0).sin());
        assert!(
            radius >= crate::simulation::parking::turns::CAR_TURN_RADIUS_M,
            "{radius}"
        );
        assert_eq!(HEADINGS as f32 * HEADING_STEP_DEG, 360.0);
        assert!(MAX_TURN_STEPS as f32 * HEADING_STEP_DEG < BEND_LIMIT_DEG);
    }
}
