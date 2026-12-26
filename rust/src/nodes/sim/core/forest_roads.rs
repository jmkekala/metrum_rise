// SPDX-License-Identifier: GPL-3.0-or-later

//! The gravel roads offered with a forest area (`ECON-82` round F5, `docs/economy.md` "Roads for a
//! far area"): an area whose only fault is ground out of reach of a road is quoted with the roads
//! that would reach it (`ForestGround::spurs`), each judged as the road tool judges a stroke
//! ([`SimCore::judge_road_batch`]), and one click builds them with the area.
//!
//! **All or nothing without a transaction of its own.** The area is checked in full with the
//! offered roads counted as laid, then the roads commit as one road batch, which refuses whole,
//! then the area, which nothing can refuse any more. The batch is one undo step, as any; an area
//! has none.
//!
//! Runs on the simulation thread when the player sets a corner and at the click, never by the
//! tick. `O(the area's survey + the roads' local work)`.

use super::road_batch::{JudgedStroke, RoadBatchRequest};
use super::road_commit::RoadCommitRequest;
use super::road_tool_context::RoadToolPublication;
use super::state::SimCore;
use crate::nodes::sim::editing::WorkAreaPreview;
use crate::nodes::sim::road_tool::intent::type_spec;
use crate::nodes::sim::road_tool::wording::money;
use crate::simulation::agriculture::{FieldSiteSummary, PolygonFootprint, Spur};
use crate::simulation::network::graph::RoadParking;
use crate::simulation::network::road_edit::RoadProfile;
use crate::simulation::network::road_types::{BUILTIN_ROAD_TYPES, RoadAttributes, RoadType};
use crate::simulation::work_area::WorkAreaKind;
use godot::prelude::{Vector2, Vector3};
use std::sync::Arc;
use std::time::Instant;

/// The road type the offered roads are built in.
const OFFERED_ROAD_TYPE: &str = "builtin:gravel";

/// The roads that would bring a forest area within reach of a road, and what they and the area
/// cost.
#[derive(Debug)]
pub(crate) struct ForestRoadOffer {
    /// The area as it would be committed.
    pub(crate) area: WorkAreaPreview,
    /// The opening price of the area.
    pub(crate) area_cost: f64,
    /// The area's imported utilities a day.
    pub(crate) utilities_per_day: f32,
    /// The roads in the order they are laid, each with its verdict.
    pub(crate) roads: Vec<JudgedStroke>,
    /// What the calculation took, milliseconds.
    pub(crate) took_ms: f64,
    strokes: Vec<Spur>,
}

/// What the industry tool asks the simulation thread for, about the area drawn from a building.
pub(crate) enum ForestRoadsRequest {
    /// The roads to offer with it.
    Offer,
    /// To build it with the roads offered.
    Build(Arc<ForestRoadOffer>),
}

/// The answer to a [`ForestRoadsRequest`].
pub(crate) enum ForestRoadsAnswer {
    /// The offer, if there is one to make.
    Offer(Option<Arc<ForestRoadOffer>>),
    /// The committed area, or why neither it nor a road was built.
    Built(Result<FieldSiteSummary, String>),
}

impl ForestRoadOffer {
    /// Whether every road can be built.
    pub(crate) fn can_build(&self) -> bool {
        self.roads.iter().all(|road| road.refusal.is_none())
    }

    /// Half the width of an offered road, its sidewalks included.
    pub(crate) fn road_half_width_m() -> f32 {
        let attributes = offered_road_attributes();
        attributes.carriageway_width_m(1, 1, None, RoadParking::NONE) * 0.5
            + attributes.corridor_side_m(false)
    }

    /// What the roads cost to build.
    pub(crate) fn build_cost(&self) -> f64 {
        self.roads.iter().map(|road| road.build_cost).sum()
    }

    /// What is built and for how much, or why it cannot be, for the price label.
    pub(crate) fn text(&self) -> String {
        if let Some(refusal) = self.roads.iter().find_map(|road| road.refusal.as_ref()) {
            return format!(
                "A gravel road this area needs cannot be built here: {}",
                refusal.text
            );
        }
        let sum = |of: fn(&JudgedStroke) -> f64| self.roads.iter().map(of).sum::<f64>();
        format!(
            "Builds {:.0} m of gravel road: {}, upkeep {} a day",
            sum(|road| road.length_m),
            money(self.build_cost()),
            money(sum(|road| road.upkeep_per_day)),
        )
    }

    // Whether both offer the same roads, at the same price, and the same area.
    fn same_as(&self, other: &Self) -> bool {
        self.strokes == other.strokes
            && self.roads == other.roads
            && self.area_cost == other.area_cost
            && (self.area.area_m2, self.area.productive_m2)
                == (other.area.area_m2, other.area.productive_m2)
            && self.area.take == other.area.take
    }
}

impl SimCore {
    /// The roads to offer with `polygon` as the forest area of `building_idx`: `None` for an area
    /// that needs none, that has another fault, or that the most roads the rule lays
    /// (`ForestGround::spurs`) do not bring within reach; its
    /// quote then says what it always did. Changes nothing.
    pub(crate) fn offer_forest_roads(
        &mut self,
        building_idx: usize,
        polygon: &[Vector2],
    ) -> Option<ForestRoadOffer> {
        let start = Instant::now();
        if self.work_area_kind(building_idx) != WorkAreaKind::Forest {
            return None;
        }
        self.adopt_book_and_seal_take();
        let area = self.preview_work_area_with(building_idx, polygon, None).ok()?;
        let (area_cost, utilities_per_day) = self
            .industry_area_quote_internal(building_idx, area.area_m2, area.productive_m2)
            .ok()?;
        let footprint = PolygonFootprint::new(polygon);
        let strokes = self.field_ground(Some(&[])).forest.spurs(&footprint)?;
        // The rule of the reach counts treeless ground as well, for which no road is laid.
        let left_ha =
            self.field_ground(Some(&strokes)).forest.hectares_out_of_reach(&footprint);
        if strokes.is_empty() || left_ha > 0.0 {
            return None;
        }
        let requests = self.spur_requests(&strokes);
        let roads = crate::thread_pools::install(|| self.judge_road_batch(&requests));
        Some(ForestRoadOffer {
            area,
            area_cost,
            utilities_per_day,
            roads,
            took_ms: start.elapsed().as_secs_f64() * 1000.0,
            strokes,
        })
    }

    /// Builds the roads of `shown` and then the forest area, or neither: refused where the offer
    /// is no longer what the player saw, a road cannot be built or the city's money does not
    /// cover the roads and the area. The area, and the roads' publication for the road tool.
    pub(crate) fn commit_forest_area_with_roads(
        &mut self,
        building_idx: usize,
        polygon: Vec<Vector2>,
        shown: &ForestRoadOffer,
    ) -> Result<(FieldSiteSummary, Option<RoadToolPublication>), String> {
        let offer = (self.offer_forest_roads(building_idx, &polygon))
            .filter(|offer| offer.same_as(shown))
            .ok_or("the land or the roads here have changed; look at the offer again")?;
        if !offer.can_build() {
            return Err(offer.text());
        }
        let cost = offer.build_cost() + offer.area_cost;
        if !self.benchmark_mode && self.treasury.balance < cost {
            return Err(format!(
                "too little money: the roads and the area cost {}, the city has {}",
                money(cost),
                money(self.treasury.balance)
            ));
        }
        let request = RoadBatchRequest {
            strokes: self.spur_requests(&offer.strokes),
            preview: None,
        };
        let batch = self.commit_road_batch(request, Instant::now(), Default::default());
        if !batch.outcome.committed {
            return Err(batch.outcome.rejection);
        }
        match self.commit_field_polygon_internal(building_idx, polygon) {
            Ok(site) => Ok((site, batch.outcome.road_snapshot)),
            Err(why) => {
                debug_assert!(false, "an area checked with its roads commits: {why}");
                self.undo_action_internal();
                Err(why)
            }
        }
    }

    // The strokes a player would draw along `spurs` with the Gravel Road.
    pub(super) fn spur_requests(&self, spurs: &[Spur]) -> Vec<RoadCommitRequest> {
        let attributes = offered_road_attributes();
        (spurs.iter())
            .map(|spur| RoadCommitRequest {
                points: [spur.from, spur.to]
                    .map(|at| Vector3::new(at.x, self.get_world_surface_height_internal(at), at.y))
                    .to_vec(),
                fwd_lanes: 1,
                bkw_lanes: 1,
                snap_to_existing_roads: true,
                profile: RoadProfile::FollowGround,
                median: None,
                parking: RoadParking::NONE,
                attributes,
                preview: None,
            })
            .collect()
    }
}

fn offered_road_attributes() -> RoadAttributes {
    (BUILTIN_ROAD_TYPES.iter())
        .find(|builtin| builtin.id == OFFERED_ROAD_TYPE)
        .and_then(|builtin| type_spec(&RoadType::from_builtin(builtin)).ok())
        .expect("the gravel road is built in")
        .attributes
}
