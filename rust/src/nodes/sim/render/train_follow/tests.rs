// SPDX-License-Identifier: GPL-3.0-or-later

//! The drawn train: the follow against its closed form, the coupling, rest, uploads and storage.

use super::*;
use crate::nodes::sim::core::RenderSnapshot;
use crate::nodes::sim::render::agent_frame::{AgentFrame, FrameView, snapshot_with_cars};
use std::collections::BTreeMap;

// The timber units' coupling points in the turned frame.
const TRUCK_TOW: Vec3 = Vec3::new(0.0, 0.9, 4.6);
const DOLLY: Follower = Follower {
    look: 1,
    eye: Vec3::new(0.0, 0.9, -3.6),
    tow: Vec3::new(0.0, 1.25, 0.0),
};
const TRAILER: Follower = Follower {
    look: 2,
    eye: Vec3::new(0.0, 1.25, -8.7),
    tow: Vec3::ZERO,
};

fn train(look: u8, tow: Vec3, followers: &[Follower]) -> Train {
    Train { look, tow, followers: followers.to_vec() }
}

fn timber() -> Train {
    train(0, TRUCK_TOW, &[DOLLY, TRAILER])
}

// A truck's row at `origin` heading `yaw` about +Y from -Z, with custom data to carry over.
fn row(origin: Vec3, yaw: f32) -> [f32; ROW] {
    let mut row = [0.0; ROW];
    write_pose(&mut row[..POSE], origin, Mat3::from_rotation_y(yaw));
    row[POSE..].copy_from_slice(&[0.3, 1.5, 129.0, 77.0]);
    row
}

fn nose(pose: &[f32]) -> Vec3 {
    -Vec3::new(pose[2], pose[6], pose[10])
}

fn origin(pose: &[f32]) -> Vec3 {
    Vec3::new(pose[3], pose[7], pose[11])
}

// The followers' poses after truck 1 is drawn as `truck`.
fn step(follow: &mut TrainFollow, train: &Train, truck: &[f32; ROW]) -> [[f32; POSE]; MAX_TOWED] {
    follow.follow_truck(train, 0, 1, truck).poses
}

// A truck on a circle of radius `r` about the origin, at angle `a` from +X toward -Z, heading along
// the tangent as `a` rises.
fn on_circle(r: f64, a: f64) -> [f32; ROW] {
    let at = Vec3::new((r * a.cos()) as f32, 0.0, (-r * a.sin()) as f32);
    row(at, a as f32)
}

// The radius a follower of length `l` settles on behind a hitch on radius `r` stepped by `turn`
// radians: `x² + 2 l x sin(turn / 2) = r² - l²`.
fn settled(r: f64, l: f64, turn: f64) -> f64 {
    let s = l * (turn / 2.0).sin();
    (s * s + r * r - l * l).sqrt() - s
}

#[test]
fn on_a_circle_the_followers_settle_on_the_closed_form() {
    const R: f64 = 12.0;
    let radius = |pose: &[f32]| f64::from(origin(pose).x.hypot(origin(pose).z));
    // The hitch itself on the circle; each length alone, then the dolly with the trailer.
    for followers in [&[DOLLY][..], &[TRAILER], &[DOLLY, TRAILER]] {
        let train = train(0, Vec3::ZERO, followers);
        for along in [0.001, 0.05, 0.2] {
            let turn = along / R;
            let mut follow = TrainFollow::default();
            let mut poses = [[0.0; POSE]; MAX_TOWED];
            for k in 0..(150.0 / along) as usize {
                poses = step(&mut follow, &train, &on_circle(R, k as f64 * turn));
            }
            let (mut discrete, mut ideal) = (R, R);
            for (follower, pose) in followers.iter().zip(&poses) {
                let l = f64::from(-follower.eye.z);
                discrete = settled(discrete, l, turn);
                ideal = (ideal * ideal - l * l).sqrt();
                let drawn = radius(pose);
                assert!((drawn - discrete).abs() < 1e-3, "{along} m, {l} m: {drawn} {discrete}");
                if along == 0.001 {
                    assert!((drawn - ideal).abs() < 1e-3, "{l} m: {drawn}, ideal {ideal}");
                }
            }
        }
    }
}

// First seen, the followers stand straight behind at the coupling points' distances, on the
// truck's ground; they stay so along a straight road, also up a grade.
#[test]
fn straight_ahead_the_train_is_coupled_as_the_points_say() {
    let train = timber();
    for (yaw, pitch) in [(0.0f32, 0.0f32), (0.9, 0.0), (-2.2, 0.08)] {
        let turn = Mat3::from_rotation_y(yaw) * Mat3::from_rotation_x(pitch);
        let ahead = -turn.z_axis;
        let start = Vec3::new(310.0, 12.0, -140.0);
        let mut follow = TrainFollow::default();
        for k in 0..=150 {
            let at = start + ahead * (0.2 * k as f32);
            let mut truck = row(at, 0.0);
            write_pose(&mut truck[..POSE], at, turn);
            let poses = step(&mut follow, &train, &truck);
            // 4.6 m to the hitch, 3.6 to the turntable, 8.7 to the rear axles.
            for (pose, behind) in poses.iter().zip([8.2, 16.9]) {
                assert!(origin(pose).distance(at - ahead * behind) < 1e-3, "frame {k}");
                assert!(nose(pose).distance(ahead) < 1e-3);
            }
        }
    }
}

// Every joint stays closed and every row a rotation, over a winding, hilly way.
#[test]
fn the_joints_stay_closed_on_a_winding_hilly_way() {
    let train = timber();
    let mut follow = TrainFollow::default();
    let (mut at, mut heading) = (Vec3::new(-60.0, 3.0, 25.0), 0.0f32);
    for k in 0..4000 {
        let phase = k as f32 * 0.004;
        heading += 0.012 * phase.sin();
        let turn = Mat3::from_rotation_y(heading)
            * Mat3::from_rotation_x(0.12 * (1.7 * phase).cos())
            * Mat3::from_rotation_z(0.05 * (2.3 * phase).sin());
        at -= turn.z_axis * 0.15;
        let mut truck = row(at, 0.0);
        write_pose(&mut truck[..POSE], at, turn);
        let poses = step(&mut follow, &train, &truck);
        let mut pinned = at + turn * train.tow;
        for (pose, unit) in poses.iter().zip(&train.followers) {
            let axis = |c: usize| Vec3::new(pose[c], pose[c + 4], pose[c + 8]);
            let basis = Mat3::from_cols(axis(0), axis(1), axis(2));
            let slip = (origin(pose) + basis * unit.eye).distance(pinned);
            assert!(slip < 1e-3, "frame {k}: {slip} m");
            let square = basis.transpose() * basis;
            assert!(square.abs_diff_eq(Mat3::IDENTITY, 1e-4), "frame {k}: {square}");
            assert!(basis.determinant() > 0.0);
            pinned = origin(pose) + basis * unit.tow;
        }
    }
    let tilt = |degrees: f32| {
        let (sin, cos) = degrees.to_radians().sin_cos();
        (squared(Vec3::Y, Vec3::new(0.0, sin, cos)).length() - 1.0).abs()
    };
    assert!(tilt(10.0) < 1e-6 && tilt(30.0) < 2e-3, "{} {}", tilt(10.0), tilt(30.0));
}

#[test]
fn a_jump_past_the_snap_distance_straightens_the_train() {
    let train = timber();
    let straight = |poses: &[[f32; POSE]; 2], yaw: f32| {
        let ahead = Mat3::from_rotation_y(yaw) * Vec3::NEG_Z;
        poses.iter().all(|pose| nose(pose).distance(ahead) < 1e-5)
    };
    let far = SNAP_DISTANCE_M + 1.0;
    for (jump, snaps) in [(far, true), (5.0, false)] {
        let mut follow = TrainFollow::default();
        assert!(straight(&step(&mut follow, &train, &row(Vec3::ZERO, 0.0)), 0.0));
        let poses = step(&mut follow, &train, &row(Vec3::new(jump, 0.0, 0.0), 1.0));
        assert_eq!(straight(&poses, 1.0), snaps, "{jump} m");
    }
    // A row that is no pose spoils nothing after it.
    let mut follow = TrainFollow::default();
    step(&mut follow, &train, &row(Vec3::splat(f32::NAN), 0.0));
    assert!(straight(&step(&mut follow, &train, &row(Vec3::ZERO, 0.4)), 0.4));
    // The tow point exactly on the kept point has no direction: behind the leader.
    let short = self::train(0, Vec3::ZERO, &[TRAILER]);
    let mut follow = TrainFollow::default();
    step(&mut follow, &short, &row(Vec3::ZERO, 0.0));
    let poses = step(&mut follow, &short, &row(Vec3::new(0.0, 0.0, 8.7), 0.4));
    assert!(nose(&poses[0]).distance(Mat3::from_rotation_y(0.4) * Vec3::NEG_Z) < 1e-5);
}

// A snapshot of trucks (look, tier, render id, row) with `trains`.
fn snapshot(trains: &Arc<Vec<Train>>, trucks: &[(u8, usize, i64, [f32; ROW])]) -> RenderSnapshot {
    let mut buckets = BTreeMap::new();
    let mut custom = BTreeMap::<u8, Vec<f32>>::new();
    for (look, tier, id, truck) in trucks {
        let key = bucket_key(*look, *tier);
        let bucket = buckets.entry(key).or_insert_with(|| (key, vec![], vec![], vec![]));
        bucket.1.extend_from_slice(&truck[..POSE]);
        bucket.2.push(*id);
        bucket.3.push(0);
        custom.entry(key).or_default().extend_from_slice(&truck[POSE..]);
    }
    let mut snapshot = snapshot_with_cars(&buckets.into_values().collect::<Vec<_>>());
    snapshot.car_custom = custom.into_iter().collect();
    snapshot.car_trains = (!trucks.is_empty()).then(|| Arc::clone(trains));
    snapshot
}

fn draw(frame: &mut AgentFrame, snapshot: &RenderSnapshot) {
    frame.take_snapshot(snapshot);
    frame.view = FrameView { alpha: 0.4, watch: -1, ..FrameView::default() };
    frame.smooth_cars();
    frame.finish();
}

fn bits(rows: &[f32]) -> Vec<u32> {
    rows.iter().map(|v| v.to_bits()).collect()
}

fn changed(frame: &AgentFrame) -> Vec<u8> {
    let mut keys = frame.smoother.changed().to_vec();
    keys.sort_unstable();
    keys
}

#[test]
fn the_followers_are_rows_of_their_looks_buckets_at_the_trucks_tier() {
    let trains = Arc::new(vec![timber()]);
    let mut frame = AgentFrame::default();
    let truck = row(Vec3::ZERO, 0.0);
    draw(&mut frame, &snapshot(&trains, &[(0, 1, 7, truck)]));
    // Three buckets at tier 1: the truck's, and two more.
    assert_eq!(changed(&frame), [1, 5, 9]);
    for key in [5, 9] {
        let drawn = frame.smoother.drawn_bucket(key);
        assert_eq!(drawn.len(), ROW);
        // No steer; the roll, lamp bits (the load hidden) and look word are the truck's.
        assert_eq!(drawn[POSE], 0.0);
        assert_eq!(drawn[POSE + 1..], frame.smoother.drawn_bucket(1)[POSE + 1..]);
        assert_eq!(drawn[POSE + 2..], [129.0, 77.0]);
    }
    // Another tier, turned a little: its buckets move there and the train bends on, not straight.
    draw(&mut frame, &snapshot(&trains, &[(0, 2, 7, row(Vec3::new(0.0, 0.0, -0.3), 0.3))]));
    assert_eq!(changed(&frame), [2, 6, 10]);
    let mut left = frame.smoother.left().to_vec();
    left.sort_unstable();
    assert_eq!(left, [1, 5, 9]);
    let ahead = nose(frame.smoother.drawn_bucket(2));
    assert!(nose(frame.smoother.drawn_bucket(10)).distance(ahead) > 0.05);
    assert_eq!(frame.trains.kept.len(), 1);
    // No truck drawn: nothing kept, nothing drawn.
    draw(&mut frame, &snapshot(&trains, &[]));
    assert!(changed(&frame).is_empty() && frame.trains.kept.is_empty());
    assert_eq!(frame.smoother.left().len(), 3);
    draw(&mut frame, &snapshot(&trains, &[]));
    assert!(frame.smoother.left().is_empty());
}

#[test]
fn a_resting_train_is_neither_followed_nor_uploaded_again() {
    let trains = Arc::new(vec![timber()]);
    let mut frame = AgentFrame::default();
    draw(&mut frame, &snapshot(&trains, &[(0, 0, 1, row(Vec3::ZERO, 0.0))]));
    let bent = (0, 0, 1, row(Vec3::new(1.0, 0.0, -4.0), 0.5));
    let resting = snapshot(&trains, &[bent]);
    for _ in 0..200 {
        draw(&mut frame, &resting);
    }
    let (counts, rows) = (frame.trains.counts, [4, 8].map(|k| bits(frame.smoother.drawn_bucket(k))));
    for _ in 0..100 {
        draw(&mut frame, &resting);
        assert!(changed(&frame).is_empty() && frame.smoother.left().is_empty());
        assert!(!frame.casters_changed);
    }
    assert_eq!(frame.trains.counts, counts);
    // Beside a moving train its rows are copied, not followed: two normalisations a frame, the
    // other's.
    for k in 0..100 {
        let other = (0, 0, 2, row(Vec3::new(40.0, 0.0, -0.2 * k as f32), 0.0));
        draw(&mut frame, &snapshot(&trains, &[bent, other]));
        assert_eq!(changed(&frame), [0, 4, 8]);
        for (key, rested) in [4, 8].into_iter().zip(&rows) {
            assert_eq!(&bits(&frame.smoother.drawn_bucket(key)[..ROW]), rested);
        }
    }
    let after = frame.trains.counts;
    // The other's first frame is straight, without a normalisation.
    assert_eq!(after.normalisations - counts.normalisations, 2 * 99);
    assert_eq!(after.lookups - counts.lookups, 2 * 100);
}

#[test]
fn a_moving_train_costs_two_normalisations_two_rows_and_a_lookup_and_no_storage() {
    const TRUCKS: usize = 40;
    let trains = Arc::new(vec![timber()]);
    let mut frame = AgentFrame::default();
    let at = |k: usize| -> Vec<_> {
        (0..TRUCKS)
            .map(|truck| {
                let a = 0.004 * k as f64 + truck as f64;
                (0, truck % 2, truck as i64, on_circle(30.0 + 9.0 * truck as f64, a))
            })
            .collect()
    };
    let storage = |frame: &AgentFrame| {
        (frame.smoother.storage(), frame.trains.kept.capacity(), frame.trains.visited.capacity())
    };
    for k in 0..20 {
        draw(&mut frame, &snapshot(&trains, &at(k)));
    }
    let (held, counts) = (storage(&frame), frame.trains.counts);
    for k in 20..1020 {
        draw(&mut frame, &snapshot(&trains, &at(k)));
        assert_eq!(changed(&frame), [0, 1, 4, 5, 8, 9]);
    }
    assert_eq!(storage(&frame), held);
    let trucks = 1000 * TRUCKS;
    assert_eq!(
        frame.trains.counts,
        Counts {
            normalisations: counts.normalisations + 2 * trucks,
            row_writes: counts.row_writes + 2 * trucks,
            lookups: counts.lookups + trucks,
        }
    );
}

// Two trucks' looks share the dolly: when one moves, the dollies are written again with the other's
// unchanged, and the other's own trailer is not touched.
#[test]
fn trains_that_share_a_dolly_write_only_the_buckets_a_moved_truck_feeds() {
    let peat = Follower { look: 4, ..TRAILER };
    let trains = Arc::new(vec![timber(), train(3, TRUCK_TOW, &[DOLLY, peat])]);
    let mut frame = AgentFrame::default();
    let standing = (3, 0, 9, row(Vec3::new(50.0, 0.0, 0.0), 1.0));
    let mut kept = Vec::new();
    for k in 0..50 {
        let truck = (0, 0, 1, row(Vec3::new(0.0, 0.0, -0.2 * k as f32), 0.0));
        draw(&mut frame, &snapshot(&trains, &[truck, standing]));
        let dolly = bits(&frame.smoother.drawn_bucket(4)[ROW..]);
        if k == 0 {
            assert_eq!(changed(&frame), [0, 4, 8, 12, 16]);
        } else {
            assert_eq!(changed(&frame), [0, 4, 8], "frame {k}");
            assert_eq!(dolly, kept);
        }
        kept = dolly;
    }
    // The standing one leaves: its trailer's bucket goes, its dolly's row too.
    draw(&mut frame, &snapshot(&trains, &[(0, 0, 1, row(Vec3::new(0.0, 0.0, -9.8), 0.0))]));
    assert_eq!(frame.smoother.drawn_bucket(4).len(), ROW);
    let mut left = frame.smoother.left().to_vec();
    left.sort_unstable();
    assert_eq!(left, [12, 16]);
    assert_eq!(frame.trains.kept.len(), 1);
}

// Another catalogue's key for the followers' bucket: the cars drawn there replace their rows, also
// when there is none.
#[test]
fn a_followers_bucket_that_becomes_a_cars_is_drawn_anew() {
    let trains = Arc::new(vec![timber()]);
    for cars in 0..2 {
        let mut frame = AgentFrame::default();
        draw(&mut frame, &snapshot(&trains, &[(0, 0, 1, row(Vec3::ZERO, 0.0))]));
        let mut other = snapshot(&trains, &[(1, 0, 5, row(Vec3::ONE, 0.0))][..cars]);
        other.car_trains = None;
        other.car_transforms.entry(4).or_default();
        other.car_custom.entry(4).or_default();
        other.car_render_ids.entry(4).or_default();
        other.car_ground_flags.entry(4).or_default();
        draw(&mut frame, &other);
        assert_eq!(frame.smoother.drawn_bucket(4).len(), cars * ROW);
        assert_eq!(changed(&frame), [4]);
        draw(&mut frame, &other);
        assert!(changed(&frame).is_empty());
    }
}

/// `RENDER-101`'s frame bar: what 1,000 moving trains add to the frame job's car part, its
/// smoothing and recording, over the same 1,000 trucks alone. Median of 600 frames each, taken in
/// turn on one thread. Prints `TRAIN_FRAME_US`.
#[test]
#[ignore = "frame job time of 1,000 drawn trains; release"]
fn a_thousand_drawn_trains_in_the_frame_job() {
    let trains = Arc::new(vec![timber()]);
    let mut frames = [AgentFrame::default(), AgentFrame::default()];
    let mut times = [Vec::new(), Vec::new()];
    for k in 0..620 {
        let trucks: Vec<_> = (0..1000)
            .map(|truck| {
                let a = 0.002 * f64::from(k) + f64::from(truck);
                (0, truck as usize % 4, i64::from(truck), on_circle(30.0 + f64::from(truck), a))
            })
            .collect();
        for (side, frame) in frames.iter_mut().enumerate() {
            let mut snapshot = snapshot(&trains, &trucks);
            if side == 0 {
                snapshot.car_trains = None;
            }
            frame.take_snapshot(&snapshot);
            frame.view = FrameView { alpha: 0.4, watch: -1, ..FrameView::default() };
            let started = std::time::Instant::now();
            frame.smooth_cars();
            frame.finish();
            times[side].push(started.elapsed().as_nanos() as f64 / 1000.0);
        }
    }
    let [alone, trains] = times.map(|mut times| {
        times.drain(..20);
        times.sort_by(f64::total_cmp);
        times[times.len() / 2]
    });
    eprintln!("TRAIN_FRAME_US alone {alone:.1} trains {trains:.1} added {:.1}", trains - alone);
}
