// SPDX-License-Identifier: GPL-3.0-or-later

//! Exact road-removal inverses and relationship-index locality without gameplay setup.

use super::*;
use crate::simulation::network::graph::SidewalkSides;

fn geometry(edge_idx: usize, origin: Vector2) -> ParcelGeometry {
    ParcelGeometry {
        edge_idx,
        side: 1,
        frontage_center_t: 0.5,
        frontage_m: 10.0,
        depth_m: 10.0,
        front_center: origin + Vector2::new(5.0, 0.0),
        center: origin + Vector2::new(5.0, 5.0),
        tangent: Vector2::new(1.0, 0.0),
        normal: Vector2::new(0.0, 1.0),
        corners: [
            origin,
            origin + Vector2::new(10.0, 0.0),
            origin + Vector2::new(10.0, 10.0),
            origin + Vector2::new(0.0, 10.0),
        ],
        aabb_min: origin,
        aabb_max: origin + Vector2::new(10.0, 10.0),
        corner_roads: Default::default(),
    }
}

fn assert_indices(store: &ParcelStore) {
    let mut rebuilt = ParcelStore::default();
    for parcel in store.parcels() {
        assert!(rebuilt.restore_local(parcel.clone()));
    }
    assert_eq!(store.id_to_index, rebuilt.id_to_index);
    assert_eq!(store.chunk_index, rebuilt.chunk_index);
    assert_eq!(store.authored_count, rebuilt.authored_count);
    for edge in store
        .parcels()
        .iter()
        .map(ZoningParcel::edge_idx)
        .collect::<HashSet<_>>()
    {
        let expected: Vec<_> = store
            .parcels()
            .iter()
            .enumerate()
            .filter(|(_, p)| removed_with_road(p, edge))
            .map(|(i, p)| (i, p.id()))
            .collect();
        let actual: Vec<_> = store
            .capture_attached_to_edge(edge, SidewalkSides::BOTH)
            .iter()
            .map(|(i, p)| (*i, p.id()))
            .collect();
        assert_eq!(actual, expected);
    }
    for parcel in store.parcels() {
        assert_eq!(
            store.find_at_point(parcel.center()),
            rebuilt.find_at_point(parcel.center())
        );
    }
}

#[test]
fn authored_summary_tracks_cell_classification_load_removal_and_restore() {
    use crate::simulation::zoning::cells::{CellFrontage, CellKey};

    let mut store = ParcelStore::default();
    let cell = store.insert_new(geometry(0, Vector2::ZERO), 1);
    let authored = ParcelId::from_raw(42);
    store.insert_loaded(authored, geometry(1, Vector2::new(30.0, 0.0)), 1);
    let lot = CellLot::new(
        CellKey {
            grid: 1,
            x: 0,
            y: 0,
        },
        1,
        1,
        CellFrontage::MinY,
    )
    .unwrap();
    store.set_cell_lot(cell, lot);
    store.set_cell_lot(cell, lot);
    assert_eq!(store.authored_count, 1);
    assert_indices(&store);

    let removed = store.remove_local(authored).unwrap();
    assert!(!store.has_authored_parcels());
    assert!(store.restore_local(removed));
    assert!(store.has_authored_parcels());
    let removed_cell = store.remove_local(cell).unwrap();
    assert!(store.has_authored_parcels());
    assert!(store.restore_local(removed_cell));
    assert_indices(&store);
    store.remove_ids(&HashSet::from([authored]), |_| {});
    assert!(!store.has_authored_parcels());
    assert_indices(&store);
    store.insert_new(geometry(2, Vector2::new(60.0, 0.0)), 1);
    store.clear();
    assert!(!store.has_authored_parcels());
}

#[test]
fn every_road_removal_subset_restores_dense_order_and_local_indices() {
    for mask in 0_u16..256 {
        let mut store = ParcelStore::default();
        let ids: Vec<_> = (0..8).map(|i| ParcelId::from_raw(100 - i * 7)).collect();
        for (i, &id) in ids.iter().enumerate() {
            let edge = if mask & (1 << i) != 0 { 7 } else { 11 };
            // Equal rectangles expose storage-order picking independently of id order.
            store.insert_loaded(id, geometry(edge, Vector2::ZERO), 1);
            if i % 2 == 0 {
                assert!(store.set_occupied_building(id, i));
            }
        }
        let captured = store.capture_attached_to_edge(7, SidewalkSides::BOTH);
        assert_eq!(captured.len(), mask.count_ones() as usize);
        assert_eq!(store.remove_attached_to_edge(7, SidewalkSides::BOTH, |_| {}), captured.len());
        assert_indices(&store);
        assert!(store.capture_attached_to_edge(7, SidewalkSides::BOTH).is_empty());
        assert!(store.can_restore_removed(ids.len(), &captured));
        store.restore_removed(ids.len(), captured);
        assert_eq!(
            store
                .parcels()
                .iter()
                .map(ZoningParcel::id)
                .collect::<Vec<_>>(),
            ids
        );
        for (i, parcel) in store.parcels().iter().enumerate() {
            assert_eq!(parcel.occupied_building(), (i % 2 == 0).then_some(i));
        }
        assert_indices(&store);
    }
}

#[test]
fn attachment_replacement_local_removal_and_bulk_cleanup_keep_query_views() {
    let mut store = ParcelStore::default();
    let ids: Vec<_> = (0..5)
        .map(|_| store.insert_new(geometry(7, Vector2::ZERO), 1))
        .collect();
    let mut changed = geometry(19, Vector2::new(12000.0, -8000.0));
    assert!(store.replace_geometry(ids[1], changed));
    assert_eq!(store.capture_attached_to_edge(19, SidewalkSides::BOTH)[0].1.id(), ids[1]);
    assert_indices(&store);
    // A relationship change in the same spatial chunks must update its index too.
    changed.edge_idx = 23;
    assert!(store.replace_geometry(ids[1], changed));
    assert!(store.capture_attached_to_edge(19, SidewalkSides::BOTH).is_empty());
    assert_indices(&store);
    let removed = store.remove_local(ids[0]).unwrap();
    assert_indices(&store);
    assert!(store.restore_local(removed));
    assert_indices(&store);
    assert_eq!(
        store.remove_ids(&HashSet::from([ids[2], ids[3]]), |_| {}),
        2
    );
    assert_indices(&store);
    store.clear();
    assert!(store.capture_attached_to_edge(7, SidewalkSides::BOTH).is_empty());
    assert!(store.capture_attached_to_edge(23, SidewalkSides::BOTH).is_empty());
    store.insert_new(geometry(19, Vector2::ZERO), 1);
    assert_indices(&store);
}

#[test]
#[ignore = "matched release road-parcel capture/removal/undo; background setup excluded"]
fn benchmark_road_parcel_removal_locality() {
    use std::hint::black_box;
    use std::time::Instant;

    for count in [0, 1_024, 10_000, 100_000] {
        let mut store = ParcelStore::default();
        let local: Vec<_> = (0..6)
            .map(|i| store.insert_new(geometry(7, Vector2::new(i as f32 * 20.0, 0.0)), 1))
            .collect();
        for i in 0..count {
            let point = Vector2::new(
                2000.0 + (i % 128) as f32 * 20.0,
                2000.0 + (i / 128) as f32 * 20.0,
            );
            store.insert_new(geometry(100 + i / 32, point), 1);
        }
        let run = |store: &mut ParcelStore| {
            let before = store.parcels().len();
            let undo = store.capture_attached_to_edge(7, SidewalkSides::BOTH);
            assert_eq!(undo.len(), 6);
            assert_eq!(
                store.remove_attached_to_edge(7, SidewalkSides::BOTH, |parcel| {
                    black_box(parcel.corners());
                }),
                6
            );
            assert!(store.can_restore_removed(before, &undo));
            store.restore_removed(before, undo);
        };
        for _ in 0..4 {
            run(&mut store);
        }
        let mut samples = [0.0_f64; 15];
        for sample in &mut samples {
            let start = Instant::now();
            for _ in 0..8 {
                run(black_box(&mut store));
            }
            *sample = start.elapsed().as_secs_f64() * 1e6 / 8.0;
        }
        samples.sort_unstable_by(f64::total_cmp);
        assert_eq!(store.parcels().len(), count + 6);
        assert_eq!(
            store.parcels()[..6]
                .iter()
                .map(ZoningParcel::id)
                .collect::<Vec<_>>(),
            local
        );
        assert_indices(&store);
        println!(
            "background_parcels={count} local_parcels=6 removal_undo_us={:.3}",
            samples[7]
        );
    }
}

// A cell-lot plan's view of the store answers as the store would after its calls, and the
// replay of its recorded calls leaves the store exactly as making them directly does
// (`ROAD-68` open question 21 (b)), across chunk lines and with an id burnt by a removal.
#[test]
fn a_planned_change_list_replays_to_the_directly_changed_store() {
    use crate::simulation::zoning::cells::{CellFrontage, CellKey};

    let lot = |x| {
        CellLot::new(CellKey { grid: 1, x, y: 0 }, 1, 1, CellFrontage::MinY).unwrap()
    };
    let mut base = ParcelStore::default();
    let kept = base.insert_new(geometry(0, Vector2::new(500.0, 0.0)), 1);
    let retired = base.insert_new(geometry(0, Vector2::new(520.0, 0.0)), 1);
    let moved = base.insert_new(geometry(0, Vector2::new(540.0, 0.0)), 1);
    for (id, x) in [(kept, 0), (retired, 2), (moved, 4)] {
        base.set_cell_lot(id, lot(x));
    }
    let mut direct = base.clone();
    let mut planned = PlannedParcels::new(&base);
    let reattached = ParcelGeometry {
        edge_idx: 3,
        side: -1,
        ..geometry(0, Vector2::new(540.0, 0.0))
    };
    direct.remove_local(retired);
    planned.remove_local(retired);
    direct.replace_geometry(moved, reattached);
    planned.replace_geometry(moved, reattached);
    let created = geometry(1, Vector2::new(515.0, 20.0));
    let burnt = direct.insert_new(created, 2);
    assert_eq!(planned.insert_new(created, 2), burnt);
    direct.remove_local(burnt);
    planned.remove_local(burnt);
    let new = direct.insert_new(created, 2);
    assert_eq!(planned.insert_new(created, 2), new);
    direct.set_cell_lot(new, lot(8));
    planned.set_cell_lot(new, lot(8));

    let (min, max) = (Vector2::new(490.0, -10.0), Vector2::new(560.0, 40.0));
    let (mut seen, mut expected) = (Vec::new(), Vec::new());
    planned.visit_in_bounds(min, max, |p| seen.push((p.id(), p.edge_idx(), p.cell_lot())));
    direct.visit_in_bounds(min, max, |p| expected.push((p.id(), p.edge_idx(), p.cell_lot())));
    seen.sort_unstable_by_key(|entry| entry.0);
    expected.sort_unstable_by_key(|entry| entry.0);
    assert_eq!(seen, expected);
    for id in [kept, retired, moved, burnt, new] {
        assert_eq!(
            planned.get(id).map(|p| (p.edge_idx(), p.cell_lot())),
            direct.get(id).map(|p| (p.edge_idx(), p.cell_lot()))
        );
    }
    for origin in [
        Vector2::new(505.0, 5.0),
        Vector2::new(525.0, 5.0),
        Vector2::new(512.0, 25.0),
    ] {
        let probe = geometry(9, origin);
        assert_eq!(
            planned.overlaps_existing(&probe),
            direct.overlaps_existing(&probe)
        );
    }

    let changes = planned.into_changes();
    let mut replayed = base.clone();
    replayed.apply_planned(changes);
    assert_eq!(replayed.id_to_index, direct.id_to_index);
    assert_eq!(replayed.chunk_index, direct.chunk_index);
    assert_eq!(replayed.edge_index, direct.edge_index);
    assert_eq!(replayed.edge_slots, direct.edge_slots);
    assert_eq!(replayed.authored_count, direct.authored_count);
    assert_eq!(replayed.chunk_revisions, direct.chunk_revisions);
    assert_eq!(replayed.overlay_revision, direct.overlay_revision);
    assert_eq!(replayed.layout_revision, direct.layout_revision);
    assert_eq!(replayed.next_id, direct.next_id);
    let fields = |store: &ParcelStore| -> Vec<_> {
        store
            .parcels()
            .iter()
            .map(|p| (p.id(), p.edge_idx(), p.side(), p.cell_lot(), p.corners()))
            .collect()
    };
    assert_eq!(fields(&replayed), fields(&direct));
}

// A plan finds its changed parcels by their present bounds only: a parcel moved across a chunk
// line is visited and overlapped where it now lies, once, and no longer where it was.
#[test]
fn a_plan_reads_its_changed_parcels_where_they_now_lie() {
    let base = ParcelStore::default();
    let mut direct = base.clone();
    let mut planned = PlannedParcels::new(&base);
    let moved = planned.insert_new(geometry(0, Vector2::new(495.0, 0.0)), 1);
    assert_eq!(direct.insert_new(geometry(0, Vector2::new(495.0, 0.0)), 1), moved);
    let there = geometry(0, Vector2::new(530.0, 0.0));
    planned.replace_geometry(moved, there);
    direct.replace_geometry(moved, there);
    for (min, max) in [
        (Vector2::new(480.0, -5.0), Vector2::new(508.0, 20.0)),
        (Vector2::new(520.0, -5.0), Vector2::new(560.0, 20.0)),
        (Vector2::new(480.0, -5.0), Vector2::new(1100.0, 20.0)),
    ] {
        let (mut seen, mut expected) = (Vec::new(), Vec::new());
        planned.visit_in_bounds(min, max, |p| seen.push(p.id()));
        direct.visit_in_bounds(min, max, |p| expected.push(p.id()));
        assert_eq!(seen, expected);
    }
    for origin in [Vector2::new(497.0, 2.0), Vector2::new(533.0, 2.0)] {
        let probe = geometry(9, origin);
        assert_eq!(
            planned.overlaps_existing(&probe),
            direct.overlaps_existing(&probe)
        );
    }
}
