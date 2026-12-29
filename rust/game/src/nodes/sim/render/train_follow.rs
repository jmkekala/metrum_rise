// SPDX-License-Identifier: GPL-3.0-or-later

//! The drawn train (`RENDER-101`): the dolly and trailer that follow a drawn truck.
//!
//! Presentation state only, like [`super::car_visual`]: never saved and never read by the
//! simulation, for which a truck and trailer is one agent (`TRAFFIC-50`). The agents' frame job
//! calls [`TrainFollow::follow`] once the frame's cars are smoothed, solved and recorded.
//!
//! **The follow.** Each follower keeps one point `P`, on its own axle at the height of its `eye`.
//! With `H` the leader's tow point in the world and `L` the follower's length from eye to axle:
//! `nose = normalize(H - P)`, `P = H - nose * L`. The follower stands at `P` less the eye's height
//! along its up, its up the truck's made square to its nose. The trailer then follows the dolly's
//! tow point the same way. That gives the inward cut of a real trailer, on lanes, connectors, lane
//! changes, gate turns and yard ways alike, without a ground solve: the points trail the truck's
//! grounded hitch. A step lags by half its angle: on a circle of radius `R` stepped by `a` radians
//! the axle runs on `r² + 2 L r sin(a/2) = R² - L²`, not on `sqrt(R² - L²)`. A truck first drawn, one
//! whose hitch jumped past the smoother's snap distance and one whose points coincide have their
//! followers straight behind.
//!
//! **Rows.** A follower is a row of its own look's bucket at the truck's tier, with the truck's
//! roll, lamp bits and look word and no steer, so uploads, the draw fade and the shadow twins treat
//! it as a car. No pick draws a towed model ([`super::vehicle_catalogue`]), so these buckets
//! never hold a car.
//!
//! **Rest.** A follower bucket is written again only in a frame that changed a truck bucket
//! feeding it. A truck whose hitch and up are last time's bit for bit keeps its followers' poses,
//! so a resting train is redrawn unchanged beside a moving one, and not at all alone.
//!
//! **Cost.** One test a frame while no truck of a train is drawn. Else O(leader looks × tiers) plus,
//! for each drawn train of a bucket to write, one map lookup, two row writes and, unless it
//! rests, two normalisations. Buffers and the map keep their storage: steady frames do not
//! allocate.

use super::car_visual::{CarVisualSmoother, ROW, SNAP_DISTANCE_M, write_pose};
use super::vehicle_catalogue::TIERS;
use crate::assets::MAX_TOWED;
use glam::{Mat3, Vec3};
use std::collections::HashMap;
use std::sync::Arc;

/// Floats of a row's transform.
const POSE: usize = 12;

/// A truck's look with the looks it tows. Points are in the turned frame (nose at `-Z`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Train {
    /// The truck's look.
    pub(crate) look: u8,
    /// Where the first follower is pinned.
    pub(crate) tow: Vec3,
    /// The followers, nearest first, 1 to [`MAX_TOWED`].
    pub(crate) followers: Vec<Follower>,
}

/// One towed look.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Follower {
    pub(crate) look: u8,
    /// Where it is pinned; its `-z` is the follow length.
    pub(crate) eye: Vec3,
    /// Where the next follower is pinned; unused on the last.
    pub(crate) tow: Vec3,
}

/// The bucket key of `look` at `tier`.
pub(crate) fn bucket_key(look: u8, tier: usize) -> u8 {
    look * TIERS as u8 + tier as u8
}

/// The trains of the drawn trucks between frames, keyed by the truck's render id.
#[derive(Default)]
pub(crate) struct TrainFollow {
    // The catalogue's trains while the snapshot draws a truck of one, and those `kept` is of.
    trains: Option<Arc<Vec<Train>>>,
    followed: Option<Arc<Vec<Train>>>,
    kept: HashMap<i64, Kept, foldhash::fast::FixedState>,
    // By truck bucket key: the frame its trucks were last followed in.
    visited: Vec<u64>,
    frame: u64,
    #[cfg(test)]
    counts: Counts,
}

// One drawn train.
#[derive(Clone, Copy)]
struct Kept {
    // The truck's tow point and up its followers were drawn for.
    hitch: Vec3,
    up: Vec3,
    points: [Vec3; MAX_TOWED],
    poses: [[f32; POSE]; MAX_TOWED],
    // The truck bucket and frame it was followed in: drawn while that is the bucket's last.
    bucket: u8,
    frame: u64,
}

// What the follow did, for the cost test.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Counts {
    normalisations: usize,
    row_writes: usize,
    lookups: usize,
}

impl TrainFollow {
    /// Sets the trains the frame's truck buckets may hold; `None` when none of their trucks is
    /// drawn (the snapshot's `car_trains`). O(1).
    pub(crate) fn set_trains(&mut self, trains: Option<Arc<Vec<Train>>>) {
        self.trains = trains;
    }

    /// Draws the followers of every truck `cars` drew this frame into their looks' buckets
    /// (module docs for the rule and the cost). Runs after the frame's cars are recorded and
    /// before the buckets not drawn are dropped ([`CarVisualSmoother::finish_frame_with`]).
    pub(crate) fn follow(&mut self, cars: &mut CarVisualSmoother) {
        let Some(trains) = self.trains.clone() else {
            // Every train is gone: O(1) once the map is empty.
            self.kept.clear();
            self.followed = None;
            return;
        };
        self.frame += 1;
        // Other trains than the kept poses are of (packs loaded): all start straight again.
        let renewed = !self.followed.as_ref().is_some_and(|old| Arc::ptr_eq(old, &trains));
        if renewed {
            self.kept.clear();
            self.followed = Some(Arc::clone(&trains));
        }
        let mut write = [false; 256];
        let mut any = false;
        for (train, key, tier) in buckets(&trains) {
            let moved = renewed || cars.bucket_moved(key);
            any |= moved;
            for follower in &train.followers {
                let towed = bucket_key(follower.look, tier);
                if cars.draws(key) {
                    cars.keep_towed(towed);
                }
                if moved && !write[usize::from(towed)] {
                    write[usize::from(towed)] = true;
                    cars.clear_towed(towed);
                }
            }
        }
        if !any {
            return;
        }
        for (train, key, tier) in buckets(&trains) {
            let rows = std::array::from_fn(|k| {
                train
                    .followers
                    .get(k)
                    .map(|follower| bucket_key(follower.look, tier))
                    .filter(|&towed| write[usize::from(towed)])
            });
            if cars.draws(key) && rows != [None; MAX_TOWED] {
                self.follow_bucket(cars, train, key, rows);
            }
        }
        for key in (0..=u8::MAX).filter(|&key| write[usize::from(key)]) {
            cars.upload_towed(key);
        }
        let visited = &self.visited;
        self.kept.retain(|_, train| {
            train.frame == visited[usize::from(train.bucket)] && cars.draws(train.bucket)
        });
    }

    // Follows every truck of bucket `key` and appends its followers' rows to the buckets `rows`.
    fn follow_bucket(
        &mut self,
        cars: &mut CarVisualSmoother,
        train: &Train,
        key: u8,
        rows: [Option<u8>; MAX_TOWED],
    ) {
        if self.visited.len() <= usize::from(key) {
            self.visited.resize(usize::from(key) + 1, 0);
        }
        self.visited[usize::from(key)] = self.frame;
        let mut index = 0;
        while let Some((id, truck)) = cars.drawn_row(key, index) {
            index += 1;
            let kept = self.follow_truck(train, key, id, &truck);
            for (pose, towed) in kept.poses.iter().zip(rows) {
                let Some(towed) = towed else { continue };
                let mut row = [0.0; ROW];
                row[..POSE].copy_from_slice(pose);
                // No steer; the truck's roll, lamp bits and look word.
                row[POSE + 1..].copy_from_slice(&truck[POSE + 1..]);
                cars.push_towed(towed, &row);
                #[cfg(test)]
                {
                    self.counts.row_writes += 1;
                }
            }
        }
    }

    // The train of truck `id` drawn as `truck`, moved on when its hitch or up changed.
    fn follow_truck(&mut self, train: &Train, key: u8, id: i64, truck: &[f32; ROW]) -> Kept {
        let axis = |k: usize| Vec3::new(truck[k], truck[k + 4], truck[k + 8]);
        let (up, back) = (axis(1), axis(2));
        let hitch = axis(3) + axis(0) * train.tow.x + up * train.tow.y + back * train.tow.z;
        #[cfg(test)]
        {
            self.counts.lookups += 1;
        }
        let mut first_seen = false;
        let kept = self.kept.entry(id).or_insert_with(|| {
            first_seen = true;
            Kept {
                hitch,
                up,
                points: [hitch; MAX_TOWED],
                poses: [[0.0; POSE]; MAX_TOWED],
                bucket: key,
                frame: 0,
            }
        });
        (kept.bucket, kept.frame) = (key, self.frame);
        if !first_seen && same_point(kept.hitch, hitch) && same_point(kept.up, up) {
            return *kept;
        }
        // Written so that a hitch that was not finite counts as a jump.
        let near = kept.hitch.distance_squared(hitch) <= SNAP_DISTANCE_M * SNAP_DISTANCE_M;
        let straight = first_seen || !near;
        (kept.hitch, kept.up) = (hitch, up);
        let (mut tow, mut nose) = (hitch, -back);
        for (k, follower) in train.followers.iter().enumerate() {
            if !straight {
                nose = (tow - kept.points[k]).try_normalize().unwrap_or(nose);
                #[cfg(test)]
                {
                    self.counts.normalisations += 1;
                }
            }
            let point = tow + nose * follower.eye.z;
            let up = squared(up, nose);
            let origin = point - up * follower.eye.y;
            let basis = Mat3::from_cols(nose.cross(up), up, -nose);
            write_pose(&mut kept.poses[k], origin, basis);
            kept.points[k] = point;
            tow = origin + basis * follower.tow;
        }
        *kept
    }
}

// Every truck bucket of `trains`: its train, key and tier.
fn buckets(trains: &[Train]) -> impl Iterator<Item = (&Train, u8, usize)> {
    trains
        .iter()
        .flat_map(|train| (0..TIERS).map(move |tier| (train, bucket_key(train.look, tier), tier)))
}

fn same_point(a: Vec3, b: Vec3) -> bool {
    a.to_array().map(f32::to_bits) == b.to_array().map(f32::to_bits)
}

// Unit `up` made square to unit `nose`, unit again to 1e-6 up to 10 degrees between the two
// vehicles' pitch and to 0.2 % at 30. The length it loses is the cosine of that angle, so
// two Newton steps for the inverse length restore it without a root.
fn squared(up: Vec3, nose: Vec3) -> Vec3 {
    let step = |v: Vec3| v * (0.5 * (3.0 - v.length_squared()));
    step(step(up - nose * up.dot(nose)))
}

#[cfg(test)]
mod tests;
