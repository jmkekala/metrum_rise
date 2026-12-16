// SPDX-License-Identifier: GPL-3.0-or-later

//! Road attachment projection and the run-spacing solver.

mod projection;
mod run;

pub(crate) use projection::project_point_to_edge;
pub(crate) use run::next_non_overlapping_run_geometry_with;
