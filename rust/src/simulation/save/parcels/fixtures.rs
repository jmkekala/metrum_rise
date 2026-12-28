// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `parcels::tests` that other test modules use too.

use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::economy::demand::SavedParcelOwners;
use crate::simulation::parcels::blocks::WorldFrame;
use crate::simulation::parcels::book::ParcelBook;
use crate::simulation::parcels::frontage::LineValue;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::save::SaveLoadResult;
use crate::simulation::save::parcels::{SavedParcels, load, save};
use crate::simulation::save::schema::SCHEMA;
use rusqlite::Connection;

// The tables of `book` and `owners`, written and read again on the world `world`.
pub(crate) fn round_trip(
    book: &ParcelBook,
    owners: &SavedParcelOwners,
    world: &WorldFrame,
) -> SaveLoadResult<SavedParcels> {
    let mut conn = Connection::open_in_memory()?;
    conn.execute_batch(SCHEMA)?;
    let tx = conn.transaction()?;
    save(&tx, book, owners, &BuildingAllocator::new())?;
    tx.commit()?;
    load(&conn, world)
}

pub(crate) const HOUSES: LineValue = LineValue::Land(LandUse::ResidentialLow);
