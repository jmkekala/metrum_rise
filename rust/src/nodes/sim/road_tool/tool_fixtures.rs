// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `tool_tests` that other test modules use too.

use crate::nodes::sim::core::RoadToolQuerySnapshot;
use crate::nodes::sim::road_tool::bench::neighbourhood_view;
use std::sync::OnceLock;

// One small world shared by the scripted tests: the bench neighbourhood, no background.
pub(super) fn view() -> &'static RoadToolQuerySnapshot {
    static VIEW: OnceLock<RoadToolQuerySnapshot> = OnceLock::new();
    VIEW.get_or_init(|| neighbourhood_view(false, 0, 2_048.0))
}
