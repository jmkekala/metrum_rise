// SPDX-License-Identifier: GPL-3.0-or-later

//! The metres walked along each road and over the junctions at its ends (`ROAD-154`): what a
//! route on foot adds up beside its cost, so that a commuter's plan knows how much of its way is
//! crossings. Derived from the walking lanes, never saved: a lane build writes the roads whose
//! lanes and connectors it built, from the graph alone, so a loaded city has the same bits, and
//! every routing rebuild reads them from its graph.

use super::data::RegionGraph;

/// One road's part of a way on foot, metres.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct FootMetres {
    /// Along the road's walking lanes, between its two junctions.
    pub(crate) lane_m: f32,
    /// Over the junction at the start and at the end node to another of its roads: the mean over
    /// the walking lanes that arrive there and over the roads they reach. 0 where the walk ends.
    pub(crate) junction_m: [f32; 2],
}

impl RegionGraph {
    /// Road `edge`'s metres on foot; its length without junctions where no walking lanes are
    /// built. O(1).
    pub(crate) fn foot_metres(&self, edge: usize) -> FootMetres {
        let built = self.foot_metres.get(edge).copied().flatten();
        built.unwrap_or_else(|| FootMetres {
            lane_m: self.edges.get(edge).map_or(0.0, |edge| edge.physical_length),
            junction_m: [0.0; 2],
        })
    }

    /// The metres over the junction at `node`, one of road `edge`'s ends. O(1).
    pub(crate) fn foot_junction_m(&self, edge: usize, node: u32) -> f32 {
        let end = usize::from(self.edge(edge).start_node != node);
        self.foot_metres(edge).junction_m[end]
    }

    /// Records the length of road `edge`'s built walking lanes, `None` without any; its junctions
    /// are measured after it. O(1), amortized.
    pub(in crate::simulation::network) fn set_foot_lane_m(
        &mut self,
        edge: usize,
        lane_m: Option<f32>,
    ) {
        if self.foot_metres.len() <= edge {
            self.foot_metres.resize(self.edges.len(), None);
        }
        self.foot_metres[edge] = lane_m.map(|lane_m| FootMetres {
            lane_m,
            junction_m: [0.0; 2],
        });
    }

    /// Records the metres over the junction at the start (0) or end (1) of road `edge`; nothing
    /// for a road without walking lanes. O(1).
    pub(in crate::simulation::network) fn set_foot_junction_m(
        &mut self,
        edge: usize,
        end: usize,
        junction_m: f32,
    ) {
        if let Some(Some(metres)) = self.foot_metres.get_mut(edge) {
            metres.junction_m[end] = junction_m;
        }
    }
}
