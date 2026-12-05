// SPDX-License-Identifier: GPL-3.0-or-later

//! Large land (`docs/parcels.md` section 3.5): not built yet.

use super::chains::Gathered;
use super::loops::Traced;
use super::{Defect, RoadBlock, WorldFrame};

/// The blocks of large land: none yet.
pub(super) fn large_land(
    _traced: &Traced,
    _gathered: &Gathered,
    _world: &WorldFrame,
) -> (Vec<RoadBlock>, Vec<Defect>) {
    (Vec::new(), Vec::new())
}
