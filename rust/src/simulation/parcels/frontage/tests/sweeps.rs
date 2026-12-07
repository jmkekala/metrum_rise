// SPDX-License-Identifier: GPL-3.0-or-later

//! The sweeps of section 20.12 as tests (bars F1-2, F1-4 and F1-7): patterns of stretches on
//! every side of the test blocks, the generated blocks and the block maker's blocks, each cut
//! checked by `cut_and_check`; a sample in the default suite, the whole sweeps ignored and run
//! once in release.

use super::*;
use crate::simulation::parcels::blocks::{OVERLAY_SHIFT_BOUND_UM, RoadBlocks};
use crate::simulation::parcels::book::free_parcel_key;
use crate::simulation::parcels::check::frontage_flags;
use crate::simulation::parcels::fixtures::{RawBlock, generated_key};
use crate::simulation::parcels::generate::{Rng, generated_block};
use crate::simulation::parcels::geom::{dot, len2, sub};
use crate::simulation::parcels::types::BuiltParcel;
use rayon::prelude::*;

// A run of one cut: its side, where it starts and ends along it.
type Run = (usize, i64, i64);

/// A pattern: for a side's index and length, its stretches `(start, end, cut index)`.
pub(super) type Pattern = fn(usize, i64) -> Vec<(i64, i64, usize)>;

/// The sweeps: a name and a pattern, each cut index naming [`CUT_USES`]' land use.
pub(super) const PATTERNS: [(&str, Pattern); 9] = [
    ("houses, the middle half of every side", |_, l| {
        vec![(l / 4, 3 * l / 4, 0)]
    }),
    ("shops, the middle half of every side", |_, l| {
        vec![(l / 4, 3 * l / 4, 2)]
    }),
    ("city, the middle half of every side", |_, l| {
        vec![(l / 4, 3 * l / 4, 1)]
    }),
    ("alternate sides, houses and shops", |s, l| {
        vec![(0, l, 2 * (s % 2))]
    }),
    ("alternate sides, city and industry", |s, l| {
        vec![(0, l, 1 + 2 * (s % 2))]
    }),
    ("three cuts, side by side", |s, l| vec![(0, l, s % 3)]),
    ("four cuts, side by side", |s, l| vec![(0, l, s % 4)]),
    ("four cuts on the quarters of every side", |s, l| {
        (0..4usize)
            .map(|k| (k as i64 * l / 4, (k as i64 + 1) * l / 4, (k + s) % 4))
            .collect()
    }),
    ("ends at every tenth of a side, cuts in turn", |s, l| {
        (0..10usize)
            .map(|k| {
                (
                    k as i64 * l / 10,
                    (k as i64 + 1) * l / 10,
                    [0, 2, 1, 3][(k + s) % 4],
                )
            })
            .collect()
    }),
];

/// The zoning of `block` by `pattern`.
pub(super) fn zoning_by(block: &RoadBlock, pattern: Pattern) -> BlockZoning {
    let normal = Block::new(&block.input).unwrap();
    let lengths = side_lengths(&normal);
    let mut z = BlockZoning::unzoned(lengths.len());
    for (side, &l) in lengths.iter().enumerate() {
        for (start, end, k) in pattern(side, l) {
            if end > start {
                z.sides[side].push(Zoned {
                    start,
                    end,
                    value: LineValue::Land(CUT_USES[k]),
                });
            }
        }
    }
    z
}

/// What bar F1-4 measures: free parcels with frontage on curb that is not zoned with their cut,
/// and how far any free parcel lies beyond the side lines at its run's ends (the perpendicular
/// to the curb at an end inside a side), in millimetres.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Beyond {
    pub(super) on_unzoned: u64,
    pub(super) strips_mm: f64,
    pub(super) box_mm: f64,
}

impl Beyond {
    pub(super) fn add(&mut self, o: &Beyond) {
        self.on_unzoned += o.on_unzoned;
        self.strips_mm = self.strips_mm.max(o.strips_mm);
        self.box_mm = self.box_mm.max(o.box_mm);
    }
}

// The place of `p` along edge `e` of `whole`, in millimetres along its side.
fn along(whole: &Block, starts: &[i64], e: usize, p: Point) -> i64 {
    let (a, b) = whole.edge(e);
    let d = sub(b, a);
    let l = i128::from(super::super::matching::edge_length(whole, e));
    let t = dot(sub(p, a), d).clamp(0, len2(d));
    starts[e] + ((2 * t * l + len2(d)) / (2 * len2(d))) as i64
}

/// Bar F1-4 on one cut: each free parcel's frontage by geometry against the block's own street
/// edges lies on curb zoned with its cut (within 2 mm at the ends); and every vertex of the
/// parcel lies on the run's side of the perpendicular at each end of its run that is inside a
/// side, the greatest overshoot kept apart for the strips and the box split.
pub(super) fn beyond(block: &RoadBlock, zoning: &BlockZoning, cut: &FrontageCut) -> Beyond {
    let whole = Block::new(&block.input).unwrap();
    let starts = edge_starts(&whole);
    let lengths = side_lengths(&whole);
    let n = whole.outline().len();
    let mut out = Beyond::default();
    let mut flags = Vec::new();
    for i in 0..cut.free as usize {
        let p = &cut.parcels[i];
        let c = cut.cut_of(i).unwrap();
        let runs: Vec<Run> = (zoning.sides.iter().enumerate())
            .flat_map(|(s, z)| {
                z.iter()
                    .filter(|z| z.value.land_use().is_some_and(|u| c.holds(u)))
                    .map(move |z| (s, z.start, z.end))
            })
            .collect();
        // runs of one cut: neighbouring pieces joined
        let mut joined: Vec<Run> = Vec::new();
        for r in runs {
            match joined.last_mut() {
                Some(last) if last.0 == r.0 && last.2 == r.1 => last.2 = r.2,
                _ => joined.push(r),
            }
        }
        frontage_flags(&whole, &p.polygon, &mut flags);
        let v = p.polygon.len();
        // each frontage edge: its side, where it lies along it, and the run that holds it
        let mut edges: Vec<(usize, i64, i64, Option<Run>)> = Vec::new();
        for k in (0..v).filter(|&k| flags[k]) {
            let (x0, x1) = (p.polygon[k], p.polygon[(k + 1) % v]);
            let Some(e) = (0..n).find(|&e| {
                let (a, b) = whole.edge(e);
                whole.edge_kinds()[e] == EdgeKind::Street
                    && dot(sub(x1, x0), sub(b, a)) > 0
                    && [x0, x1].iter().all(|&x| {
                        let c = crate::simulation::parcels::geom::cross(sub(b, a), sub(x, a));
                        c >= 0 && c * c <= 2 * len2(sub(b, a))
                    })
            }) else {
                continue;
            };
            let s = whole.edge_sides()[e] as usize;
            let (s0, s1) = (along(&whole, &starts, e, x0), along(&whole, &starts, e, x1));
            let run = (joined.iter()).find(|r| r.0 == s && r.1 - 2 <= s0 && s1 <= r.2 + 2);
            edges.push((s, s0, s1, run.copied()));
        }
        // the parcel's run: the one holding its longest frontage edge; an edge on the same
        // side outside every run of the cut fronts on unzoned curb (an edge along another
        // side's curb at a corner is the strips' slide along a wall, section 20.3, example 6)
        let Some(&(_, _, _, Some((s, r0, r1)))) = (edges.iter())
            .filter(|x| x.3.is_some())
            .max_by_key(|x| x.2 - x.1)
        else {
            continue;
        };
        out.on_unzoned += (edges.iter()).filter(|x| x.0 == s && x.3.is_none()).count() as u64;
        // each end of the run inside its side: the end's point and the edge's direction there
        let side = whole.sides()[s];
        for (end, inward) in [(r0, 1i128), (r1, -1i128)] {
            if end <= 0 || end >= lengths[s] {
                continue;
            }
            let Some(e) = (0..side.edge_count as usize)
                .map(|k| (side.first_edge as usize + k) % n)
                .find(|&e| {
                    starts[e] <= end
                        && end <= starts[e] + super::super::matching::edge_length(&whole, e)
                })
            else {
                continue;
            };
            let (a, b) = whole.edge(e);
            let d = sub(b, a);
            let l = super::super::matching::edge_length(&whole, e);
            let t = (end - starts[e]) as f64 / l.max(1) as f64;
            let at = [a[0] as f64 + d[0] as f64 * t, a[1] as f64 + d[1] as f64 * t];
            let length = (len2(d) as f64).sqrt();
            let worst = (p.polygon.iter())
                .map(|q| {
                    let along =
                        (q[0] as f64 - at[0]) * d[0] as f64 + (q[1] as f64 - at[1]) * d[1] as f64;
                    -(inward as f64) * along / length
                })
                .fold(0.0f64, f64::max);
            let slot = match p.kind {
                ParcelKind::Strip | ParcelKind::DeadEnd => &mut out.strips_mm,
                _ => &mut out.box_mm,
            };
            *slot = slot.max(worst);
        }
    }
    out
}

/// Every third free parcel of `cut` built: `block` with them as built parcels.
pub(super) fn with_a_third_built(block: &RoadBlock, cut: &FrontageCut) -> RoadBlock {
    let mut built = block.clone();
    built.input.built.extend(
        (cut.parcels[..cut.free as usize].iter().step_by(3)).map(|p| BuiltParcel {
            polygon: p.polygon.clone(),
        }),
    );
    built
}

/// One sweep over `blocks`: each pattern, then the rezoning with a third built (the block zoned
/// whole for houses and cut, every third parcel built, then zoned by `rezone`). Prints one line
/// per pattern and returns the tallies and F1-4's measure summed.
pub(super) fn sweep(
    name: &str,
    blocks: &[RoadBlock],
    patterns: &[(&str, Pattern)],
    rezone: &[(&str, Pattern)],
) -> (Tally, Beyond) {
    let (mut all, mut far) = (Tally::default(), Beyond::default());
    let mut run = |label: String, made: Vec<(Tally, Beyond, u64)>| {
        let (mut t, mut b, mut built) = (Tally::default(), Beyond::default(), 0);
        for (x, y, z) in &made {
            t.add(x);
            b.add(y);
            built += z;
        }
        eprintln!(
            "F1_SWEEP {name}: {label}{}: {} | F1-4: on unzoned curb {}, beyond the run's end: strips {:.1} mm, box split {:.1} mm",
            if built > 0 {
                format!(" ({built} built)")
            } else {
                String::new()
            },
            t.line(),
            b.on_unzoned,
            b.strips_mm,
            b.box_mm
        );
        all.add(&t);
        far.add(&b);
    };
    for &(label, pattern) in patterns {
        let made: Vec<(Tally, Beyond, u64)> = crate::thread_pools::install(|| {
            (blocks.par_iter())
                .map(|block| {
                    let z = zoning_by(block, pattern);
                    let mut t = Tally::default();
                    let b = cut_and_check(block, &z, &mut t)
                        .map(|cut| beyond(block, &z, &cut))
                        .unwrap_or_default();
                    (t, b, 0)
                })
                .collect()
        });
        run(label.to_string(), made);
    }
    for &(label, pattern) in rezone {
        let made: Vec<(Tally, Beyond, u64)> = crate::thread_pools::install(|| {
            (blocks.par_iter())
                .map(|block| {
                    let houses = zoning_by(block, |_, l| vec![(0, l, 0)]);
                    let mut t = Tally::default();
                    let Some(first) = cut_block(block, &houses) else {
                        return (t, Beyond::default(), 0);
                    };
                    let built = with_a_third_built(block, &first);
                    let count = (built.input.built.len() - block.input.built.len()) as u64;
                    let z = zoning_by(&built, pattern);
                    let b = cut_and_check(&built, &z, &mut t)
                        .map(|cut| beyond(&built, &z, &cut))
                        .unwrap_or_default();
                    (t, b, count)
                })
                .collect()
        });
        run(format!("rezoned with a third built, {label}"), made);
    }
    (all, far)
}

/// The test blocks, those the split accepts, as closed blocks at the origin.
pub(super) fn test_blocks() -> Vec<RoadBlock> {
    test_road_blocks().into_iter().map(|(_, b)| b).collect()
}

/// `count` generated blocks of section 13, item 3 (seed 13), as closed blocks at the origin.
pub(super) fn generated(count: u64) -> Vec<RoadBlock> {
    (0..count)
        .filter_map(|case| {
            let raw: RawBlock = generated_block(&mut Rng::for_case(13, case))?;
            Some(closed_at(&raw.to_block(generated_key()).ok()?, [0, 0]))
        })
        .collect()
}

/// The block maker's blocks of the layouts, and of the city and Kuopio when their variables
/// are set (`game_block_sets`).
pub(super) fn game_blocks() -> Vec<(String, RoadBlocks)> {
    crate::simulation::parcels::blocks::tests::reach::game_block_sets()
}

// The default suite's sample (bars F1-2, F1-4): every 20th test block, two patterns and a
// rezoning, the checks clean.
#[test]
fn a_sample_of_the_sweeps_is_clean() {
    let blocks: Vec<RoadBlock> = test_blocks().into_iter().step_by(20).collect();
    let pick = |name: &str| PATTERNS.iter().copied().find(|p| p.0 == name).unwrap();
    let alternate = pick("alternate sides, houses and shops");
    let (t, b) = sweep("sample of the test blocks", &blocks, &[alternate], &[]);
    assert_eq!(t.faults(), 0, "{}", t.line());
    assert_eq!(b.on_unzoned, 0);
    let tenths = pick("ends at every tenth of a side, cuts in turn");
    let (t, _) = sweep("sample of the test blocks", &blocks, &[tenths], &[]);
    assert_eq!(t.faults(), 0, "{}", t.line());
    assert!(t.parcels.iter().all(|&p| p > 0), "{}", t.line());
    assert!(t.shift_um <= OVERLAY_SHIFT_BOUND_UM, "{}", t.line());
    let (t, b) = sweep("sample of the test blocks", &blocks, &[], &[alternate]);
    assert_eq!(t.faults(), 0, "{}", t.line());
    assert_eq!(b.on_unzoned, 0);
}

// Bar F1-4 on the block of the worked examples: a stretch inside each side, of each cut; no
// parcel fronts on unzoned curb, and none lies beyond the perpendicular to the curb at its
// stretch's ends by more than the lattice rounding (2 mm): the strips end at standing walls
// square to the curb, the box split's reach ends square.
#[test]
fn only_the_marked_stretch_is_parcelled() {
    let block = closed_at(&rounded_block(160_000, 120_000), [0, 0]);
    // sides west, south, north, east
    let z = zoning(
        4,
        &[
            (0, 10_000, 90_000, LineValue::Land(CUT_USES[3])),
            (1, 30_000, 100_000, LineValue::Land(CUT_USES[0])),
            (2, 40_000, 120_000, LineValue::Land(CUT_USES[1])),
            (3, 20_000, 80_000, LineValue::Land(CUT_USES[2])),
        ],
    );
    let mut t = Tally::default();
    let cut = cut_and_check(&block, &z, &mut t).unwrap();
    assert_eq!(t.faults(), 0, "{}", t.line());
    assert!(t.parcels.iter().all(|&p| p > 0), "{}", t.line());
    let b = beyond(&block, &z, &cut);
    assert_eq!(b.on_unzoned, 0);
    assert!(b.strips_mm <= 2.0 && b.box_mm <= 2.0, "{b:?}");
}

// Bar F1-7: the same blocks cut on one worker and on eight, in two orders, give the same
// parcels and keys; an outline turned, reversed and its sides relabelled gives the same cut.
#[test]
fn the_cut_does_not_depend_on_order_workers_or_writing() {
    let blocks: Vec<RoadBlock> = test_blocks().into_iter().step_by(25).collect();
    let pattern = PATTERNS[8].1;
    let cut_all = |threads: usize, reversed: bool| {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        let mut order: Vec<usize> = (0..blocks.len()).collect();
        if reversed {
            order.reverse();
        }
        let mut cuts: Vec<(usize, Option<FrontageCut>)> = pool.install(|| {
            (order.par_iter())
                .map(|&i| (i, cut_block(&blocks[i], &zoning_by(&blocks[i], pattern))))
                .collect()
        });
        cuts.sort_by_key(|c| c.0);
        cuts
    };
    let one = cut_all(1, false);
    assert_eq!(one, cut_all(8, true));
    let keys = |block: &RoadBlock, cut: &FrontageCut| -> Vec<u64> {
        (cut.parcels[..cut.free as usize].iter())
            .map(|p| free_parcel_key(block.input.key, &p.polygon))
            .collect()
    };
    for (i, block) in blocks.iter().enumerate() {
        let z = zoning_by(block, pattern);
        let Some(cut) = &one[i].1 else {
            continue;
        };
        for variant in rewritten(&block.input) {
            let other = RoadBlock {
                input: variant,
                ..block.clone()
            };
            let again = cut_block(&other, &z).expect("the same cut");
            assert_eq!(&again, cut);
            assert_eq!(keys(&other, &again), keys(block, cut));
        }
    }
}

// The input written three other ways: turned to start at another vertex; turned and written
// clockwise; and with its sides listed in reverse order.
fn rewritten(input: &BlockInput) -> Vec<BlockInput> {
    let n = input.outline.len();
    let turn = |k: usize| {
        let mut x = input.clone();
        x.outline.rotate_left(k);
        x.edge_kind.rotate_left(k);
        x.edge_side.rotate_left(k);
        x
    };
    let turned = turn(n / 3);
    let mut reversed = turn(n / 2);
    // clockwise: vertex i becomes vertex n - 1 - i, edge j edge n - 2 - j, and each side's
    // keys change places
    reversed.outline.reverse();
    let kinds = reversed.edge_kind.clone();
    let sides = reversed.edge_side.clone();
    for j in 0..n {
        reversed.edge_kind[j] = kinds[(2 * n - 2 - j) % n];
        reversed.edge_side[j] = sides[(2 * n - 2 - j) % n];
    }
    for s in &mut reversed.sides {
        std::mem::swap(&mut s.start_key, &mut s.end_key);
    }
    let mut relabelled = input.clone();
    let count = relabelled.sides.len() as u32;
    relabelled.sides.reverse();
    for s in &mut relabelled.edge_side {
        if *s != NO_SIDE {
            *s = count - 1 - *s;
        }
    }
    vec![turned, reversed, relabelled]
}

// The full sweeps of section 20.12 (bar F1-2), in release: the test blocks, the generated
// blocks, the block maker's layouts (with the town with bends), and the benchmark city and the
// Kuopio reference save when `PARCEL_CITY_ROADS` and `PARCEL_KUOPIO` are set.
#[test]
#[ignore = "the full sweeps; run once in release"]
fn the_sweeps_of_section_20_12() {
    let rezone = [PATTERNS[3], PATTERNS[6], PATTERNS[8]];
    let mut sets: Vec<(String, Vec<RoadBlock>)> = vec![
        ("the 299 test blocks".to_string(), test_blocks()),
        ("1,000 generated blocks".to_string(), generated(1_000)),
    ];
    sets.extend(game_blocks().into_iter().map(|(n, b)| (n, b.blocks)));
    let (mut all, mut far) = (Tally::default(), Beyond::default());
    for (name, blocks) in &sets {
        let (t, b) = sweep(name, blocks, &PATTERNS, &rezone);
        all.add(&t);
        far.add(&b);
    }
    eprintln!("F1_SWEEP all: {}", all.line());
    assert_eq!(all.faults(), 0, "{}", all.line());
    assert!(all.shift_um <= OVERLAY_SHIFT_BOUND_UM, "{}", all.line());
    assert_eq!(far.on_unzoned, 0);
}

// The reach rule of section 3.10 alone with built parcels (bar F1b-3): every test block and
// every block of the game's sets cut for houses, every third parcel built, then the reach
// rule's roots for shops, each root checked with the built parcels it holds. Counted: roots
// holding a built parcel only in part (the hole cut of section 3.6 ran through one, or the
// rounding at the curb left a fraction of a millimetre of one out, before round F1b), faults
// of the kernel's check, and blocks given whole with built parcels whose roots without them
// were made (the roots could not be made).
#[test]
#[ignore = "the reach rule with built parcels on every set; run once in release"]
fn the_reach_rule_with_a_third_built() {
    use crate::simulation::parcels::blocks::split_blocks;
    use crate::simulation::parcels::types::{Profile, SplitMethod};
    let mut sets: Vec<(String, Vec<RoadBlock>)> = vec![("the 299 test blocks".to_string(), test_blocks())];
    sets.extend(game_blocks().into_iter().map(|(n, b)| (n, b.blocks)));
    let (mut all_partial, mut all_faults, mut all_failed) = (0, 0, 0);
    for (name, blocks) in &sets {
        let counts: Vec<[usize; 5]> = crate::thread_pools::install(|| {
            (blocks.par_iter())
                .map(|block| {
                    let houses = zoning_by(block, |_, l| vec![(0, l, 0)]);
                    let Some(first) = cut_block(block, &houses) else {
                        return [0; 5];
                    };
                    let with = with_a_third_built(block, &first);
                    let given = split_blocks(&with, SplitMethod::BoxSplit);
                    let without = split_blocks(block, SplitMethod::BoxSplit);
                    let whole = |g: &[Block], b: &RoadBlock| {
                        g.len() == 1 && g[0].outline() == Block::new(&b.input).unwrap().outline()
                    };
                    let failed = usize::from(whole(&given, &with) && !whole(&without, block));
                    let (mut partial, mut faults) = (0, 0);
                    for g in &given {
                        partial += (g.built().iter())
                            .filter(|b| !inside_land(g.outline(), &b.polygon))
                            .count();
                        let mut list = crate::simulation::parcels::split_block(g, &Profile::SHOPS);
                        list.extend(g.built().iter().map(Parcel::built));
                        let v = check_parcels(g, &Profile::SHOPS, &list);
                        if v.total() > 0 {
                            faults += 1;
                            eprintln!("F1_REACH_BUILT fault {:016x}: {v:?}", block.input.key);
                        }
                    }
                    [with.input.built.len(), given.len(), partial, faults, failed]
                })
                .collect()
        });
        let sum = |k: usize| counts.iter().map(|c| c[k]).sum::<usize>();
        eprintln!(
            "F1_REACH_BUILT {name}, shops, {} built: {} blocks given, {} built parcels held in part, {} with a fault, {} blocks whose roots could not be made",
            sum(0),
            sum(1),
            sum(2),
            sum(3),
            sum(4)
        );
        all_partial += sum(2);
        all_faults += sum(3);
        all_failed += sum(4);
    }
    assert_eq!((all_partial, all_faults, all_failed), (0, 0, 0));
}

// The smallest failing case of section 20.4's "no overlap between cuts" that round F1's sweeps
// found (bar F1b-1): a survey block zoned on the quarters of every side with four cuts. With the
// 2 mm seam of section 3.5 the overlay moved the crossing of the shops' land's rear with the
// seam's hull of a houses parcel's rear 2.3 mm along that rear, from (35049.7, 111017.8) onto
// the crossing with the parcel's own edge at (35052, 111018), and a shops parcel shared 50 mm2
// with the houses parcel. With the take-out seam no two cuts share area, and no part moved
// farther than the bound.
#[test]
fn two_cuts_share_area_on_one_survey_block() {
    let block = (test_blocks().into_iter())
        .find(|b| b.input.key == 0x253a_4ba9_5c1c_159f)
        .unwrap();
    let mut t = Tally::default();
    cut_and_check(&block, &zoning_by(&block, PATTERNS[7].1), &mut t);
    assert_eq!(t.faults(), 0, "{}", t.line());
    assert!(t.shift_um <= OVERLAY_SHIFT_BOUND_UM, "{}", t.line());
}


// Round F1c's two pinned blocks with a third built (bars F1c-1 and F1c-3): the test block whose
// rezoning on four cuts side by side shared area beside a kept built parcel in round F1b (a
// crossing on the built parcel's edge, rounded towards the houses parcel along that edge), now
// clean; and a test block whose hole no line clear of the built parcels cut, now cut with a
// divided built parcel joined whole to one piece, its roots holding every built parcel whole and
// the kernel's check clean.
#[test]
fn the_pinned_blocks_with_a_third_built() {
    use crate::simulation::parcels::blocks::split_blocks;
    use crate::simulation::parcels::types::{Profile, SplitMethod};
    let blocks = test_blocks();
    let find = |key: u64| blocks.iter().find(|b| b.input.key == key).unwrap();
    let houses = |b: &RoadBlock| {
        let z = zoning_by(b, |_, l| vec![(0, l, 0)]);
        with_a_third_built(b, &cut_block(b, &z).unwrap())
    };
    let shared = houses(find(0xcad6_2d0b_6816_680f));
    let mut t = Tally::default();
    cut_and_check(&shared, &zoning_by(&shared, PATTERNS[6].1), &mut t);
    assert_eq!(t.faults(), 0, "{}", t.line());
    let holed = find(0x2b24_3f64_0ef0_963c);
    let with = houses(holed);
    let given = split_blocks(&with, SplitMethod::BoxSplit);
    let whole = Block::new(&with.input).unwrap();
    assert!(given.len() > 1 || given[0].outline() != whole.outline());
    for g in &given {
        assert!(g.built().iter().all(|b| inside_land(g.outline(), &b.polygon)));
        let mut list = crate::simulation::parcels::split_block(g, &Profile::SHOPS);
        list.extend(g.built().iter().map(Parcel::built));
        assert_eq!(check_parcels(g, &Profile::SHOPS, &list).total(), 0);
    }
}
