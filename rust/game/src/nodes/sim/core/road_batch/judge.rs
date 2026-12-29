// SPDX-License-Identifier: GPL-3.0-or-later

//! The batch's dry run asked for a verdict on every stroke (`ECON-82` round F5, the roads offered
//! with a forest area): the same planning, checks, pieces and land judgement as the commit's
//! ([`SimCore::dry_run_stroke`]), but a refused stroke is put back and the ones after it are
//! judged without it, and a stroke that would take zoned land is refused. Nothing is committed:
//! the graph is put back and the roadbed is only ever copied.

use super::super::road_commit::RoadCommitRequest;
use super::super::road_edit_plan::{CoreLand, RoadLandTake};
use super::super::road_rejection::RoadRejection;
use super::super::state::SimCore;
use super::DryRunParts;
use crate::nodes::sim::editing::charged_length_m;
use crate::nodes::sim::road_tool::outcome::validation_facts;
use crate::nodes::sim::road_tool::wording::reason_text;
use crate::simulation::network::road_types::cost::{build_per_m, stroke_weight, upkeep_per_m_day};
use crate::simulation::network::roadbed::PieceMesh;
use crate::simulation::network::turning_circles::EndedCircle;
use godot::prelude::Vector3;

/// A stroke of a batch as the road tool would build it, or why it would not.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct JudgedStroke {
    /// The prepared points: what the tool draws.
    pub(crate) points: Vec<Vector3>,
    /// Their length, metres.
    pub(crate) length_m: f64,
    /// What the commit charges for it.
    pub(crate) build_cost: f64,
    /// Its upkeep a day.
    pub(crate) upkeep_per_day: f64,
    /// Why it cannot be built.
    pub(crate) refusal: Option<StrokeRefusal>,
}

/// A judged stroke's refusal.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct StrokeRefusal {
    /// The stable reason key.
    pub(crate) reason: String,
    /// The road tool's words for it.
    pub(crate) text: String,
}

impl SimCore {
    /// Every stroke's verdict, in the batch's order, each on the graph the accepted ones before it
    /// leave (module documentation). Adopt the parcel book and ready the site index first. `O(sum
    /// of the strokes' plan, local records and closure pieces)`.
    pub(crate) fn judge_road_batch(&mut self, strokes: &[RoadCommitRequest]) -> Vec<JudgedStroke> {
        let mut roadbed = self.transit_network.roadbed.snapshot();
        let mut checkpoints = Vec::with_capacity(strokes.len());
        let mut parts = DryRunParts::default();
        let mut judged = Vec::with_capacity(strokes.len());
        for stroke in strokes {
            let plan = self.plan_batch_stroke(stroke, &roadbed);
            let prepared = plan.prepared();
            let lanes = [stroke.fwd_lanes, stroke.bkw_lanes].map(|n| n.clamp(0, 255) as u8);
            let weight = stroke_weight(
                (lanes[0], lanes[1]),
                stroke.median,
                stroke.parking,
                stroke.attributes,
                prepared.class,
            );
            let length_m = charged_length_m(&prepared.points);
            let points = prepared.points.clone();
            let facts = validation_facts(plan.validation());
            let (kept, laid) = (roadbed.snapshot(), checkpoints.len());
            let verdict = self.dry_run_stroke(
                stroke,
                Some((plan, None)),
                &mut roadbed,
                &mut checkpoints,
                &mut parts,
                true,
            );
            if verdict.is_err() {
                for checkpoint in checkpoints.drain(laid..).rev() {
                    self.region_graph.restore_undo_delta_local(&checkpoint);
                }
                roadbed = kept;
            }
            judged.push(JudgedStroke {
                points,
                length_m,
                build_cost: length_m * build_per_m(weight),
                upkeep_per_day: length_m * upkeep_per_m_day(weight),
                refusal: verdict.err().map(|rejection| StrokeRefusal {
                    text: reason_text(&rejection.reason, &facts).unwrap_or(rejection.detail),
                    reason: rejection.reason,
                }),
            });
        }
        for checkpoint in checkpoints.iter().rev() {
            self.region_graph.restore_undo_delta_local(checkpoint);
        }
        judged
    }
}

// The refusal of a stroke whose new pieces cover a zoned lot, built or free, or which ends the
// circles `ended` with a building round one.
pub(super) fn zoned_land_refusal(
    core: &SimCore,
    installed: &[&PieceMesh],
    before: &[&PieceMesh],
    ended: &[EndedCircle],
) -> Option<RoadRejection> {
    let take = RoadLandTake::in_core_judged(core, installed, before)
        .with_rims(&CoreLand::of(core), &core.region_graph, ended);
    let (reason, detail) = if !take.is_empty() {
        ("offered_road_takes_building", "the road would demolish a building")
    } else if CoreLand::of(core).free_parcel_covered(installed, before) {
        ("offered_road_takes_zoned_land", "the road would cover zoned land")
    } else {
        return None;
    };
    Some(RoadRejection::new(reason, detail))
}
