// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of simulation modules that need a whole city ([`super::core::SimCore`]), and their fixtures.
//! They stand above the simulation, which knows nothing of `nodes`; a module's own tests stay with it.

pub(crate) mod assets;
pub(crate) mod buildings;
pub(crate) mod economy;
pub(crate) mod parcel_book;
pub(crate) mod parcel_slot;
pub(crate) mod parcels;
pub(crate) mod save;
