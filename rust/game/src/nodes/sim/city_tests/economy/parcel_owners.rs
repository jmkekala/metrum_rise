// SPDX-License-Identifier: GPL-3.0-or-later

//! `simulation::economy::demand::supply::parcel_owners::tests` in a whole city.

use crate::nodes::sim::city_tests::parcel_book::fixtures::{fill, grid_city};
use crate::simulation::economy::demand::supply::parcel_owners::ParcelOwners;
use crate::simulation::economy::demand::supply::parcel_owners::fixtures::slots;
use crate::simulation::parcels::frontage::LineValue;
use crate::simulation::parcels::land_use::LandUse;

/// Risk 2 of section 19.11: a free parcel's owner does not depend on any storage order, keeps
/// its slot while its key stands, a slot let go is taken again least first, and the log
/// names exactly the slots whose key or land use changed.
#[test]
fn free_parcels_keep_their_owners_and_the_log_names_the_changes() {
    let mut core = grid_city();
    let mut owners = ParcelOwners::default();
    let mut changed = Vec::new();
    owners.sync(None);
    owners.sync(Some(&core.parcels));
    assert_eq!((owners.len(), owners.revision()), (0, 0));
    // one block painted: its keys take slots 0.. in ascending key order
    fill(
        &mut core,
        LineValue::Land(LandUse::ResidentialLow),
        -100.0,
        -100.0,
    );
    owners.sync(Some(&core.parcels));
    let first = slots(&owners);
    let n = first.len();
    assert!(n > 0);
    assert_eq!(owners.revision(), 1);
    assert!(owners.changes_since(0, &mut changed));
    assert_eq!(changed, (0..n).collect::<Vec<_>>());
    let mut by_key: Vec<_> = first.iter().map(|(&k, &s)| (k, s)).collect();
    by_key.sort_unstable();
    assert!(
        by_key.windows(2).all(|w| w[0].1 < w[1].1),
        "ascending keys, ascending slots"
    );
    // nothing changed: nothing logged
    owners.sync(Some(&core.parcels));
    assert_eq!(owners.revision(), 1);
    // a second block: the first's slots stand, the new keys follow them
    fill(&mut core, LineValue::Land(LandUse::ResidentialLow), 0.0, 0.0);
    owners.sync(Some(&core.parcels));
    let second = slots(&owners);
    for (key, slot) in &first {
        assert_eq!(second.get(key), Some(slot));
    }
    assert!(owners.changes_since(1, &mut changed));
    assert_eq!(changed, (n..second.len()).collect::<Vec<_>>());
    // the first block unpainted: its slots are let go and logged, the second's stand
    fill(&mut core, LineValue::Erase, -100.0, -100.0);
    owners.sync(Some(&core.parcels));
    assert!(owners.changes_since(2, &mut changed));
    assert_eq!(changed, (0..n).collect::<Vec<_>>());
    for (key, slot) in &second {
        if first.contains_key(key) {
            assert_eq!(owners.slot(*key), None);
            assert_eq!(owners.key(*slot), None);
        } else {
            assert_eq!(owners.slot(*key), Some(*slot));
        }
    }
    // painted again for shops: the new keys take the slots let go, least first
    fill(
        &mut core,
        LineValue::Land(LandUse::CommercialLow),
        -100.0,
        -100.0,
    );
    owners.sync(Some(&core.parcels));
    let shops: Vec<usize> = (slots(&owners).into_iter())
        .filter(|(key, _)| !second.contains_key(key))
        .map(|(_, slot)| slot)
        .collect();
    let least = (0..shops.len().min(n)).collect::<Vec<_>>();
    let mut taken = shops.clone();
    taken.sort_unstable();
    assert_eq!(&taken[..least.len()], &least[..]);
    assert!(owners.len() >= second.len());
    assert!(shops.iter().all(|&s| {
        owners
            .key(s)
            .is_some_and(|(_, u)| u == LandUse::CommercialLow)
    }));
}

/// Round S1 (`docs/parcels.md` section 19.6): slots saved and put back give, at their next
/// sync, the slots the running table gives at its own, whatever came and went between; a
/// held table does not sync.
#[test]
fn saved_slots_put_back_sync_as_the_running_table() {
    let mut core = grid_city();
    let mut owners = ParcelOwners::default();
    let houses = LineValue::Land(LandUse::ResidentialLow);
    fill(&mut core, houses, -100.0, -100.0);
    fill(&mut core, houses, 0.0, 0.0);
    owners.sync(Some(&core.parcels));
    // the first block erased: its slots are let go and spare
    fill(&mut core, LineValue::Erase, -100.0, -100.0);
    owners.sync(Some(&core.parcels));
    let saved = owners.saved();
    assert!(saved.held.len() < saved.len);
    let mut restored = ParcelOwners::restore(&saved);
    assert_eq!(restored.saved(), saved);
    // the book changes before either syncs: one block erased, two painted for shops
    fill(&mut core, LineValue::Erase, 0.0, 0.0);
    fill(&mut core, LineValue::Land(LandUse::CommercialLow), 100.0, 100.0);
    fill(&mut core, LineValue::Land(LandUse::CommercialLow), -100.0, 0.0);
    restored.hold(true);
    restored.sync(Some(&core.parcels));
    assert_eq!(restored.saved(), saved, "held: no sync");
    restored.hold(false);
    owners.sync(Some(&core.parcels));
    restored.sync(Some(&core.parcels));
    assert_eq!(restored.saved(), owners.saved());
    assert_eq!(slots(&restored), slots(&owners));
    // and on from there alike
    fill(&mut core, houses, 100.0, 100.0);
    owners.sync(Some(&core.parcels));
    restored.sync(Some(&core.parcels));
    assert_eq!(restored.saved(), owners.saved());
}
