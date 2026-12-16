// SPDX-License-Identifier: GPL-3.0-or-later

//! Run-spacing solver shared by the restore path's curved-run fill.

mod spacing;

pub(crate) use spacing::next_non_overlapping_run_geometry_with;
