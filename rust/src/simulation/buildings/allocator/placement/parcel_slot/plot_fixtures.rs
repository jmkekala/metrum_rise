// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `plot_tests` that other test modules use too.

use crate::simulation::buildings::allocator::LotRect;
use crate::simulation::parcels::plot::DriveSide;

// Whether `p` lies in `lot` within a millimetre.
pub(crate) fn in_lot(lot: LotRect, p: [f32; 2]) -> bool {
    (0..2).all(|c| p[c] >= lot.min[c] - 1e-3 && p[c] <= lot.max[c] + 1e-3)
}

/// [`junction_scene`]'s T: a stem from the origin to `+z`, across the street from the land.
pub(crate) const T_STEM: (f32, f32, f32) = (0.0, 0.0, 150.0);

// The other drive side.
pub(crate) fn other(side: DriveSide) -> DriveSide {
    match side {
        DriveSide::Right => DriveSide::Left,
        DriveSide::Left => DriveSide::Right,
    }
}
