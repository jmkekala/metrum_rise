// SPDX-License-Identifier: GPL-3.0-or-later

//! Relationship-index locality without gameplay setup.

use super::*;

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
    let mut rebuilt = store.clone();
    rebuilt.rebuild_indices();
    assert_eq!(store.id_to_index, rebuilt.id_to_index);
    assert_eq!(store.chunk_index, rebuilt.chunk_index);
    for edge in store
        .parcels()
        .iter()
        .map(ZoningParcel::edge_idx)
        .collect::<HashSet<_>>()
    {
        let expected: HashSet<_> = store
            .parcels()
            .iter()
            .filter(|p| p.edge_idx() == edge)
            .map(ZoningParcel::id)
            .collect();
        let actual: HashSet<_> = store.ids_on_edge(edge).iter().copied().collect();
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
fn attachment_replacement_local_removal_and_bulk_cleanup_keep_query_views() {
    let mut store = ParcelStore::default();
    let ids: Vec<_> = (0..5)
        .map(|_| store.insert_new(geometry(7, Vector2::ZERO), 1))
        .collect();
    let mut changed = geometry(19, Vector2::new(12000.0, -8000.0));
    assert!(store.replace_geometry(ids[1], changed));
    assert_eq!(store.ids_on_edge(19), &[ids[1]]);
    assert_indices(&store);
    // A relationship change in the same spatial chunks must update its index too.
    changed.edge_idx = 23;
    assert!(store.replace_geometry(ids[1], changed));
    assert!(store.ids_on_edge(19).is_empty());
    assert_indices(&store);
    assert_eq!(
        store.remove_ids(&HashSet::from([ids[2], ids[3]]), |_| {}),
        2
    );
    assert_indices(&store);
    store.clear();
    assert!(store.ids_on_edge(7).is_empty());
    assert!(store.ids_on_edge(23).is_empty());
    store.insert_new(geometry(19, Vector2::ZERO), 1);
    assert_indices(&store);
}
