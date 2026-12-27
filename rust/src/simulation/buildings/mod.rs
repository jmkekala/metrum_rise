// SPDX-License-Identifier: GPL-3.0-or-later

//! Building placement and lifecycle. See [`allocator::BuildingAllocator`].

pub mod allocator;
pub(crate) mod bin_fill;
pub mod bins;
pub(crate) mod lot_rows;
pub(crate) mod walk_plan;
