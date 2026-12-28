// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `curb_tests` that other test modules use too.

use crate::nodes::sim::core::SimCore;
use crate::simulation::parcels::blocks::ZonedBlocks;
use crate::simulation::parcels::book::{FreeBlock, ParcelBook, SavedBuilt};

// The book as a save keeps it and loads it again: the lines, the built parcels and their
// release counts, cut on load.
pub(super) fn loaded(core: &SimCore) -> (ZonedBlocks, std::collections::BTreeMap<u64, FreeBlock>) {
    let book = &core.parcels;
    let built = (book.built().iter())
        .map(|(id, record)| SavedBuilt {
            id,
            record: record.clone(),
            site: book.built().site(id).cloned(),
        })
        .collect();
    let releases = book.built().release_counts().collect();
    let mut again = ParcelBook::from_roads(
        *book.world(),
        &core.region_graph,
        &core.transit_network.roadbed,
    );
    let left_out = again.restore_saved(
        book.lines().clone(),
        built,
        book.built().next_id(),
        releases,
        &|_| None,
    );
    assert!(left_out.is_empty());
    again.cut_loaded();
    (again.open_blocks().zoned(), entries(&again))
}

// The book's entries, closed and open, by key.
pub(super) fn entries(book: &ParcelBook) -> std::collections::BTreeMap<u64, FreeBlock> {
    book.painted_blocks()
        .map(|(key, entry)| (key, entry.clone()))
        .collect()
}
