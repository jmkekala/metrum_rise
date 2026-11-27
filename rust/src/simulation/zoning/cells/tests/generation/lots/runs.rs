// SPDX-License-Identifier: GPL-3.0-or-later

//! Frontage runs (`ZONE-20`): whole runs whichever chunk asks, the exact cut and the leftover's
//! place, fixed lots and growth beside buildings.

use super::*;
use crate::simulation::zoning::ParcelId;

// A straight road from `(x, z)` along +X of `cells` 10 m columns, its +Z side painted `rows`
// rows deep with profile 1, generated over `bounds`.
pub(super) fn frontage(
    x: f32,
    z: f32,
    cells: i32,
    rows: i32,
    bounds: CellBounds,
) -> (RegionGraph, ZoningSystem) {
    let mut graph = RegionGraph::new();
    let a = node(&mut graph, x, z);
    let b = node(&mut graph, x + 10.0 * cells as f32, z);
    road(&mut graph, a, b);
    let mut zoning = ZoningSystem::new(&WorldConfig::default());
    zoning.generate_cells(&graph, bounds, |_| false);
    let (x, z) = (f64::from(x), f64::from(z));
    let selection = zoning.cells.select(
        CellSelectionShape::Marquee,
        &[
            DVec2::new(x + 5.0, z + 10.0),
            DVec2::new(
                x + 10.0 * f64::from(cells) - 5.0,
                z + 10.0 * f64::from(rows),
            ),
        ],
    );
    zoning.paint_cells(&selection, 1, |_| false).unwrap();
    assert_eq!(
        zoning.cells.saved_cells().len(),
        (cells * rows) as usize,
        "the painted strip"
    );
    (graph, zoning)
}

pub(super) fn sizes(shapes: &[(u16, u8)]) -> Vec<CellLotSize> {
    shapes
        .iter()
        .map(|&(width, depth)| CellLotSize {
            profile: 1,
            width,
            depth,
            corner: None,
        })
        .collect()
}

// Each lot's (first column from the road's start at `x`, width, depth), in id order.
pub(super) fn cut(zoning: &ZoningSystem, x: f32) -> Vec<(i32, i32, i32)> {
    let mut lots: Vec<_> = zoning
        .parcels()
        .iter()
        .map(|p| (p.id(), p.aabb_min().x, p.frontage_m(), p.depth_m()))
        .collect();
    lots.sort_unstable_by_key(|lot| lot.0);
    lots.into_iter()
        .map(|(_, min_x, width, depth)| {
            (
                ((min_x - x) / 10.0).round() as i32,
                (width / 10.0).round() as i32,
                (depth / 10.0).round() as i32,
            )
        })
        .collect()
}

#[test]
fn a_run_is_cut_flush_with_the_most_cells_and_the_fewest_lots() {
    // The screenshots' runs: three rowhouses on 12 cells (`4.png`), 6 + 5 factories on 11
    // (`5.png`), and the kiosks' 3-deep commercial strip.
    for (cells, rows, shapes, expected) in [
        (12, 2, vec![(4, 2)], vec![(0, 4, 2), (4, 4, 2), (8, 4, 2)]),
        (11, 3, vec![(5, 3), (6, 3)], vec![(0, 6, 3), (6, 5, 3)]),
        (
            11,
            3,
            vec![(1, 1), (2, 2), (3, 3), (4, 4)],
            vec![(0, 3, 3), (3, 3, 3), (6, 3, 3), (9, 2, 2)],
        ),
        (10, 3, vec![(5, 3), (6, 3)], vec![(0, 5, 3), (5, 5, 3)]),
        (
            15,
            3,
            vec![(5, 3), (6, 3)],
            vec![(0, 5, 3), (5, 5, 3), (10, 5, 3)],
        ),
        (
            16,
            3,
            vec![(5, 3), (6, 3)],
            vec![(0, 6, 3), (6, 5, 3), (11, 5, 3)],
        ),
        // Lots at both ends, the three cells left over in the middle.
        (11, 2, vec![(4, 2)], vec![(0, 4, 2), (7, 4, 2)]),
    ] {
        let (graph, mut zoning) = frontage(0.0, 0.0, cells, rows, extent());
        zoning.derive_cell_lots(&graph, extent(), &sizes(&shapes), |_, _| false);
        assert_eq!(
            cut(&zoning, 0.0),
            expected,
            "{cells} cells, sizes {shapes:?}"
        );
    }
}

#[test]
fn a_frontage_across_a_chunk_line_is_cut_alike_whichever_chunk_is_served_first() {
    let bounds = CellBounds {
        min: DVec2::new(0.0, 0.0),
        max: DVec2::new(1024.0, 512.0),
    };
    let chunk = |x: f64| CellBounds {
        min: DVec2::new(x, 0.0),
        max: DVec2::new(x + 512.0, 512.0),
    };
    let shapes = sizes(&[(3, 2)]);
    // 20 cells, 9 west of the line x = 512 and 11 east of it; six lots and two cells left over.
    let mut cuts = Vec::new();
    for order in [[0.0, 512.0], [512.0, 0.0]] {
        let (graph, mut zoning) = frontage(422.0, 200.0, 20, 2, bounds);
        for x in order {
            zoning.derive_cell_lots(&graph, chunk(x), &shapes, |_, _| false);
        }
        cuts.push(cut(&zoning, 422.0));
    }
    // Planned as the lot queue plans, with every generated cell stale: the first region's run
    // generates the cells beyond its halo before it reads them.
    let (graph, mut zoning) = frontage(422.0, 200.0, 20, 2, bounds);
    zoning.cells.invalidate_all_generated_cells();
    let mut planner = zoning.cell_lot_planner();
    planner.plan_region(&graph, chunk(0.0), &shapes, &|_| false);
    let plan = planner.finish();
    zoning.install_cell_lot_plan(plan);
    cuts.push(cut(&zoning, 422.0));
    // The same frontage away from any chunk line.
    let (graph, mut zoning) = frontage(102.0, 200.0, 20, 2, bounds);
    zoning.derive_cell_lots(&graph, chunk(0.0), &shapes, |_, _| false);
    cuts.push(cut(&zoning, 102.0));
    let expected = vec![
        (0, 3, 2),
        (3, 3, 2),
        (6, 3, 2),
        (11, 3, 2),
        (14, 3, 2),
        (17, 3, 2),
    ];
    for cut in cuts {
        assert_eq!(cut, expected);
    }
}

#[test]
fn lots_never_move_and_free_cells_around_them_are_cut_flush() {
    let shapes = sizes(&[(3, 2)]);
    let (graph, mut zoning) = frontage(0.0, 0.0, 12, 2, extent());
    // Lots at an older rule's positions: one cell in from the road's start.
    zoning.derive_cell_lots(&graph, extent(), &shapes, |corners, _| {
        let first = (CellBounds::from_points(*corners).min.x / 10.0).round() as i32;
        ![1, 4, 7].contains(&first)
    });
    let old: Vec<_> = zoning
        .parcels()
        .iter()
        .map(|p| (p.id(), p.corners()))
        .collect();
    assert_eq!(cut(&zoning, 0.0), vec![(1, 3, 2), (4, 3, 2), (7, 3, 2)]);
    let report = zoning.derive_cell_lots(&graph, extent(), &shapes, |_, _| false);
    assert!(report.created.is_empty() && report.retired.is_empty());
    let again: Vec<_> = zoning
        .parcels()
        .iter()
        .map(|p| (p.id(), p.corners()))
        .collect();
    assert_eq!(again, old);
    // A narrower size fills the free cells at both ends, flush against the fixed lots.
    zoning.derive_cell_lots(&graph, extent(), &sizes(&[(3, 2), (1, 2)]), |_, _| false);
    assert_eq!(
        cut(&zoning, 0.0),
        vec![
            (1, 3, 2),
            (4, 3, 2),
            (7, 3, 2),
            (0, 1, 2),
            (10, 1, 2),
            (11, 1, 2)
        ]
    );
}

// One lot of four cells at the low or high end of an 11-cell run, occupied or not, then the
// rest of the run cut.
fn beside(high: bool, occupied: bool) -> (ZoningSystem, ParcelId, Vec<(i32, i32, i32)>) {
    let shapes = sizes(&[(4, 2)]);
    let (graph, mut zoning) = frontage(0.0, 0.0, 11, 2, extent());
    zoning.derive_cell_lots(&graph, extent(), &shapes, |corners, _| {
        let bounds = CellBounds::from_points(*corners);
        if high {
            bounds.min.x < 69.0
        } else {
            bounds.max.x > 41.0
        }
    });
    let first = zoning.parcels()[0].id();
    if occupied {
        assert!(zoning.occupy_parcel(first.raw(), 0));
    }
    zoning.derive_cell_lots(&graph, extent(), &shapes, |_, _| false);
    let lots = cut(&zoning, 0.0);
    (zoning, first, lots)
}

#[test]
fn a_run_beside_a_building_is_cut_contiguously_from_it() {
    assert_eq!(beside(false, true).2, vec![(0, 4, 2), (4, 4, 2)]);
    assert_eq!(beside(true, true).2, vec![(7, 4, 2), (3, 4, 2)]);
    // Beside an empty lot the leftover is not pushed away: a tie, so the low end.
    assert_eq!(beside(true, false).2, vec![(7, 4, 2), (0, 4, 2)]);
}

#[test]
fn growth_prefers_the_free_lot_touching_a_building() {
    let (zoning, building, _) = beside(false, true);
    let touching = zoning
        .parcels()
        .iter()
        .find(|p| p.id() != building)
        .unwrap();
    assert!(zoning.lot_beside_building(touching));
    assert!(!zoning.lot_beside_building(zoning.parcel_by_raw_id(building.raw()).unwrap()));
    // No building at all: beside an empty lot nothing is preferred.
    let (zoning, _, _) = beside(true, false);
    assert!(
        zoning
            .parcels()
            .iter()
            .all(|p| !zoning.lot_beside_building(p))
    );
    // Started elsewhere (rule G's first case): the cell beside the building is left over, so no
    // free lot touches it.
    let (graph, mut zoning) = frontage(0.0, 0.0, 11, 2, extent());
    zoning.derive_cell_lots(&graph, extent(), &sizes(&[(4, 2)]), |corners, _| {
        CellBounds::from_points(*corners).max.x > 41.0
    });
    let building = zoning.parcels()[0].id();
    assert!(zoning.occupy_parcel(building.raw(), 0));
    zoning.derive_cell_lots(&graph, extent(), &sizes(&[(3, 2)]), |corners, _| {
        CellBounds::from_points(*corners).min.x < 49.0
    });
    assert_eq!(cut(&zoning, 0.0), vec![(0, 4, 2), (5, 3, 2), (8, 3, 2)]);
    assert!(
        zoning
            .parcels()
            .iter()
            .all(|p| !zoning.lot_beside_building(p))
    );
}

#[test]
fn the_cut_is_linear_in_the_run() {
    // Runs of 12, 48 and 192 cells (the run-length series of round P1's timing): a run longer
    // than the followed window keeps one joint per window and every window is cut whole.
    for cells in [12, 48, 192] {
        let bounds = CellBounds {
            min: DVec2::splat(-100.0),
            max: DVec2::new(2100.0, 300.0),
        };
        let (graph, mut zoning) = frontage(0.0, 0.0, cells, 2, bounds);
        let report = zoning.derive_cell_lots(&graph, bounds, &sizes(&[(4, 2)]), |_, _| false);
        assert_eq!(report.created.len(), cells as usize / 4, "{cells} cells");
    }
}

// Round P1's run-length series: one painted frontage of 12, 48 and 192 cells derived and its
// empty lots retired, setup excluded. The cut is linear in the run: a run past 64 cells is cut
// in windows, each found and cut whole.
#[test]
#[ignore = "matched release timing of the frontage run cut by run length, excluding setup"]
fn benchmark_cell_lot_run_cut() {
    use std::hint::black_box;
    use std::time::Instant;
    let bounds = CellBounds {
        min: DVec2::splat(-100.0),
        max: DVec2::new(2100.0, 300.0),
    };
    let shapes = sizes(&[(4, 2), (3, 2)]);
    for cells in [12, 48, 192] {
        let (graph, mut zoning) = frontage(0.0, 0.0, cells, 2, bounds);
        let run = |zoning: &mut ZoningSystem| {
            let report = zoning.derive_cell_lots(&graph, bounds, &shapes, |_, _| false);
            assert_eq!(report.created.len(), cells as usize / 4);
            let retired = zoning.derive_cell_lots(&graph, bounds, &[], |_, _| false);
            assert_eq!(retired.retired, report.created);
            black_box(report.candidates)
        };
        for _ in 0..16 {
            run(&mut zoning);
        }
        let mut samples = [0.0_f64; 21];
        let mut proposals = 0;
        for sample in &mut samples {
            let start = Instant::now();
            for _ in 0..16 {
                proposals = run(black_box(&mut zoning));
            }
            *sample = start.elapsed().as_secs_f64() * 1e6 / 16.0;
        }
        samples.sort_unstable_by(f64::total_cmp);
        println!(
            "run_cells={cells} proposals={proposals} derive_retire_us={:.3} per_cell_us={:.3}",
            samples[10],
            samples[10] / f64::from(cells)
        );
    }
}
