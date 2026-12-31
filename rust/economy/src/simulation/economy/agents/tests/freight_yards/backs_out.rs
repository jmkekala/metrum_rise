// SPDX-License-Identifier: GPL-3.0-or-later

//! Docks left in reverse, then forward to another gate (`PARK-61`), on the minimal straight road:
//! a truck backs out of its bay to where its way turns round, stops there and drives forward to
//! the exit; it keeps its stretch when it is planned again; two of them leave one behind the
//! other; and nobody waits behind such a bay.

use super::drive_through_fixtures::{EXIT_OFFSET, publish_backing_out};
use super::*;
use crate::simulation::parking::DockWay;

// The grocery with `docks` docks left in reverse.
fn yard_backing_out(docks: usize) -> (Yard, Vec<DockWay>) {
    let mut yard = yard(0);
    let ways = publish_backing_out(&mut yard, 1, docks);
    (yard, ways)
}

// The two stretches of `way`: back to where reversing ends, and forward from there to the exit.
fn stretches(way: &DockWay) -> [Vec<Vector2>; 2] {
    let points: Vec<_> = way.route_out.as_slice().iter().map(|&[x, z]| Vector2::new(x, z)).collect();
    let turn = usize::from(way.back_to);
    [points[..=turn].to_vec(), points[turn..].to_vec()]
}

fn off(line: &[Vector2], p: Vector2) -> f32 {
    line.windows(2)
        .map(|w| {
            let ab = w[1] - w[0];
            p.distance_to(w[0] + ab * ((p - w[0]).dot(ab) / ab.length_squared()).clamp(0.0, 1.0))
        })
        .fold(f32::INFINITY, f32::min)
}

fn reversed(yard: &Yard, i: usize) -> bool {
    yard.parking.yard_pose_reversed(&yard.agents.agents.parking_trip[i])
}

// It backs along the bay to the very point where reversing ends, drawn reversed until there and
// never after, then drives the rest forward and joins the road at the exit. A plan dropped in the
// middle of either stretch stops it there, and it goes on along the same stretch.
#[test]
fn a_truck_backs_out_stops_and_leaves_forward_by_the_exit() {
    for dropped in [None, Some(false), Some(true)] {
        let (mut yard, ways) = yard_backing_out(1);
        let [back, on] = stretches(&ways[0]);
        let carrier = yard.dispatch(0);
        yard.tick_until(|y| y.phase(carrier) == ParkingTripPhase::AtDock);
        let dock = yard.dock(0);
        assert!(!yard.parking.dock_leaves_forward(dock));
        assert!(!reversed(&yard, carrier), "it stands nose first");
        assert!(yard.check(0));
        assert!((attach_point(&yard, carrier).x - (GATE_X + EXIT_OFFSET)).abs() < 0.5);
        let (mut stopped, mut drops, mut ticks) = (false, dropped, 0);
        while yard.phase(carrier) == ParkingTripPhase::PullOut {
            let (from, was) = (at(&yard, carrier), yard.agents.agents.parking_trip[carrier]);
            assert_eq!(reversed(&yard, carrier), !was.backed_out);
            let halfway = if was.backed_out { on[7] } else { back[0].lerp(back[1], 0.5) };
            if drops == Some(was.backed_out) && from.distance_to(halfway) < 0.5 {
                drops = None;
                yard.agents.agents.access_flags[carrier] = 0;
                yard.tick();
                assert_eq!(at(&yard, carrier), from, "it stopped");
                assert_eq!(yard.agents.agents.parking_trip[carrier].backed_out, was.backed_out);
                continue;
            }
            yard.tick();
            let now = at(&yard, carrier);
            assert!(now.distance_to(from) <= 0.1 * crate::config::FREIGHT_YARD_SPEED_MS + 1e-4);
            if yard.phase(carrier) != ParkingTripPhase::PullOut {
                break;
            }
            assert!(yard.holds(carrier, dock));
            let backed_out = yard.agents.agents.parking_trip[carrier].backed_out;
            if backed_out && !was.backed_out {
                assert_eq!(now, back[1], "it stops where reversing ends");
                stopped = true;
            } else if backed_out {
                // On its way forward, or past the exit on its way to the lane.
                assert!(off(&on, now) < 0.05 || now.y < on[on.len() - 1].y, "{now:?}");
            } else {
                assert!(off(&back, now) < 1e-3 && now.y < from.y, "{from:?} -> {now:?}");
            }
            ticks += 1;
            assert!(ticks < 6_000, "it stands for good at {now:?}");
        }
        assert!(stopped && drops.is_none());
        assert!(idle(yard.agents.agents.parking_trip[carrier]));
        yard.tick_until(|y| y.at_kerb(carrier, 0));
        assert!(!yard.check(0));
        assert_eq!(yard.status(0), ShipmentStatus::Fulfilled);
    }
}

// Two bays side by side sent off in the same tick, while a third truck comes in: one backs out
// alone, the other once the first is a body and 1 m from its own way back; the two are never
// within a body length of each other. The third finds a dock when the first has left. It never
// waits on the way in, where the bays are backed out of, but at the kerb. All three get away, and
// every product is the same at 1 and 8 workers.
#[test]
fn two_trucks_back_out_one_after_the_other_and_a_third_waits_at_the_kerb() {
    let run = |workers: usize| {
        let pool = rayon::ThreadPoolBuilder::new().num_threads(workers).build().unwrap();
        pool.install(|| {
            let (mut yard, _) = yard_backing_out(2);
            let trucks = [yard.dispatch(0), yard.dispatch(1)];
            yard.tick_until(|y| trucks.iter().all(|&i| y.phase(i) == ParkingTripPhase::AtDock));
            let third = yard.dispatch(2);
            yard.tick_until(|y| y.phase(third) == ParkingTripPhase::AtKerb);
            assert!(yard.agents.agents.parking_trip[third].destination.is_none(), "not on the way in");
            assert!(yard.check(0) && yard.check(1));
            let starts = trucks.map(|i| at(&yard, i));
            let mut trace = Vec::new();
            let mut waited = false;
            yard.tick_until(|y| {
                trace.push([trucks[0], trucks[1], third].map(|i| {
                    let p = at(y, i);
                    (p.x.to_bits(), p.y.to_bits(), format!("{:?}", y.agents.agents.parking_trip[i]))
                }));
                let pulling = trucks.map(|i| y.phase(i) == ParkingTripPhase::PullOut);
                let moved = [0, 1].map(|k| pulling[k] && at(y, trucks[k]).distance_to(starts[k]) > 0.01);
                waited |= pulling[0] && pulling[1] && moved[0] != moved[1];
                if moved[0] && moved[1] {
                    let apart = at(y, trucks[0]).distance_to(at(y, trucks[1]));
                    assert!(apart >= crate::config::TRUCK_BODY_LENGTH_M, "{apart:.2} m apart");
                }
                !pulling[0] && !pulling[1] && y.phase(third) == ParkingTripPhase::AtDock
            });
            assert!(waited, "one waited in its dock while the other backed out");
            assert!(yard.check(2));
            yard.tick_until(|y| [trucks[0], trucks[1], third].iter().all(|&i| y.at_kerb(i, 0)));
            trace
        })
    };
    let serial = run(1);
    assert!(run(8) == serial, "the same at 8 workers");
}
