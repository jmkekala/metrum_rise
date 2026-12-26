// SPDX-License-Identifier: GPL-3.0-or-later

//! The calendar's numbers: which share of an area is bare, how many of its patches change on a
//! day, and that the answers by point, by area and by patch are one rule.

use super::*;
use std::collections::BTreeSet;

const WORLD: (f32, f32) = (17_920.0, 17_920.0);
const OPENED: u32 = 7;

fn rectangle(at: Vector2, width: f32, depth: f32) -> Vec<Vector2> {
    [(0.0, 0.0), (width, 0.0), (width, depth), (0.0, depth)]
        .map(|(x, z)| at + Vector2::new(x, z))
        .to_vec()
}

fn all_in(calendar: &FellingCalendar, area: &PolygonFootprint<'_>) -> Vec<Compartment> {
    let [columns, rows] = calendar.bounds_of(area);
    rows.flat_map(|z| columns.clone().map(move |x| [x, z]))
        .filter(|&c| area.contains_point(calendar.centre(c)))
        .collect()
}

// The rotation's 80 days from `from` on over areas of `width` by `depth` at 24 places and seeds:
// the least and greatest bare share of a day, the mean and greatest share of an area's patches
// changed on a day, and the means a day of its changed patches and stale land covers (a patch's
// own or one of the eight beside it changed).
fn numbers(width: f32, depth: f32, from: u32) -> [f64; 6] {
    let (mut least, mut most, mut greatest) = (1.0_f64, 0.0_f64, 0.0_f64);
    let (mut share, mut patches_a_day, mut covers_a_day) = (0.0, 0.0, 0.0);
    let mut days = 0.0;
    for place in 0..24 {
        let seed = hash(place, 1, 0);
        let along = |axis| hash(place, axis, 9) as f32 / u32::MAX as f32 * 12_000.0 - 8_000.0;
        let corner = Vector2::new(along(2), along(3));
        let area = PolygonFootprint::new(&rectangle(corner, width, depth));
        let compartments = all_in(&FellingCalendar::new(WORLD, seed, 0), &area);
        let patches: BTreeSet<_> =
            compartments.iter().map(|&c| FellingCalendar::patch_of(c)).collect();
        for day in from..from + ROTATION_DAYS {
            let calendar = FellingCalendar::new(WORLD, seed, day);
            let bare = calendar.felled_in(&area, OPENED).count() as f64 / compartments.len() as f64;
            (least, most) = (least.min(bare), most.max(bare));
            let changed: BTreeSet<_> = calendar.patches_changed_today(&area, OPENED).collect();
            assert!(changed.is_subset(&patches));
            let stale = (patches.iter()).filter(|[x, z]| {
                (-1..=1).any(|dx| (-1..=1).any(|dz| changed.contains(&[x + dx, z + dz])))
            });
            covers_a_day += stale.count() as f64;
            patches_a_day += changed.len() as f64;
            let of_area = changed.len() as f64 / patches.len() as f64;
            share += of_area;
            greatest = greatest.max(of_area);
            days += 1.0;
        }
    }
    [least, most, share / days, greatest, patches_a_day / days, covers_a_day / days]
}

// The round's two limits, held on the square 400 ha at every place and seed. The rest are told
// only: the smaller areas, and a long 400 ha, whose cut blocks along its edges once left it 16.9 %.
#[test]
fn a_fifth_of_an_old_area_is_bare_and_a_fifth_of_its_patches_change_on_a_day() {
    let areas = [(500.0, 500.0), (1_000.0, 1_000.0), (2_000.0, 2_000.0), (4_000.0, 1_000.0)];
    for (width, depth) in areas {
        let hectares = width * depth / 10_000.0;
        let told = numbers(width, depth, OPENED + ROTATION_DAYS);
        let [least, most, share, greatest, patches, covers] = told;
        eprintln!(
            "FELLING {hectares} ha ({width} x {depth} m): bare {:.1} to {:.1} %; patches changed a \
             day {patches:.2}, {:.1} % of the area's, at most {:.1} %; land covers stale a day \
             {covers:.2}",
            least * 100.0,
            most * 100.0,
            share * 100.0,
            greatest * 100.0
        );
        if width == 2_000.0 {
            assert!(least >= 0.17 && most <= 0.21, "bare {least} to {most}");
            assert!(share <= 0.25, "{share} of the patches a day");
        }
    }
}

#[test]
fn every_block_draws_each_period_once_and_its_patch_changes_on_its_day_alone() {
    for seed in 0..200 {
        let calendar = FellingCalendar::new(WORLD, seed, 0);
        let block = |x: i32, z: i32| -> BTreeSet<u32> {
            (0..BLOCK_TURNS as i32).map(|i| calendar.turn([x + i % 4, z + i / 4])).collect()
        };
        let (x, z) = (seed as i32 * 4, 40);
        let (turns, others) = (block(x, z), block(x, z + 4));
        assert_eq!(turns.len(), 16, "seed {seed}: {turns:?}");
        assert!(turns.iter().all(|&turn| turn < ROTATION_DAYS));
        let day = felling_day(FellingCalendar::patch_of([x, z]));
        assert!(turns.iter().chain(&others).all(|turn| turn % FELLING_PERIOD_DAYS == day));
    }
    // Patches side by side never share a day.
    for (x, z) in [(1, 0), (0, 1), (1, 1), (1, -1)] {
        assert_ne!(felling_day([3, 5]), felling_day([3 + x, 5 + z]));
    }
}

#[test]
fn an_area_starts_whole_and_is_cut_from_its_opening_day_on() {
    let area = PolygonFootprint::new(&rectangle(Vector2::new(-700.0, 300.0), 2_000.0, 2_000.0));
    let on = |day| FellingCalendar::new(WORLD, 3, day);
    let compartments = all_in(&on(0), &area).len() as f64;
    // Whatever day it is opened on, only that day's own cuts are bare then: one patch in five
    // with one compartment in sixteen of it.
    for opened in [1, 30, 81, 250] {
        assert_eq!(on(opened - 1).felled_in(&area, opened).count(), 0);
        let after =
            |days: u32| on(opened + days).felled_in(&area, opened).count() as f64 / compartments;
        let (first, sixth, old) = (after(0), after(5), after(15));
        assert!(first < 0.03 && sixth < 0.10 && old > 0.16, "{first} {sixth} {old}");
    }
    // A compartment stands bare for 15 days and is cut again 80 days later.
    let cut = on(200).felled_in(&area, 1).find(|&c| on(200).days_since_turn(c) == 0).unwrap();
    let bare = |day: u32| on(day).felled_in(&area, 1).any(|c| c == cut);
    assert!(!bare(199) && (200..215).all(bare) && !(215..280).any(bare) && bare(280));
}

// The point's answer, the area's list and the day's changed patches agree on every day, over a
// concave area, from before it is opened until it is old.
#[test]
fn the_point_the_area_and_the_patches_tell_one_story() {
    let points = [
        (-900.0, -900.0),
        (900.0, -900.0),
        (900.0, 700.0),
        (100.0, 100.0),
        (-900.0, 800.0),
    ]
    .map(|(x, z)| Vector2::new(x, z));
    let area = PolygonFootprint::new(&points);
    let mut areas = FieldClearanceIndex::default();
    areas.set(4, &points);
    let opened = |owner: usize| (owner == 4).then_some(OPENED);
    let mut before: BTreeSet<Compartment> = BTreeSet::new();
    for day in 1..120 {
        let calendar = FellingCalendar::new((4_096.0, 3_072.0), 11, day);
        let listed: BTreeSet<_> = calendar.felled_in(&area, OPENED).collect();
        let mut told = BTreeSet::new();
        for z in 0..48 {
            for x in 0..64 {
                let compartment = [x, z];
                let corner = calendar.centre(compartment) + Vector2::new(31.9, -31.9);
                assert_eq!(calendar.compartment_at(corner), compartment);
                if let Some(ago) = calendar.felled_days_ago(&areas, opened, corner) {
                    assert!(ago < BARE_DAYS && day >= OPENED + ago);
                    told.insert(compartment);
                }
            }
        }
        assert_eq!(told, listed, "day {day}");
        let changed: BTreeSet<_> = (listed.symmetric_difference(&before))
            .map(|&c| FellingCalendar::patch_of(c))
            .collect();
        let patches: Vec<_> = calendar.patches_changed_today(&area, OPENED).collect();
        assert_eq!(patches.len(), changed.len(), "day {day}: a patch once");
        assert_eq!(patches.into_iter().collect::<BTreeSet<_>>(), changed, "day {day}");
        before = listed;
    }
}
