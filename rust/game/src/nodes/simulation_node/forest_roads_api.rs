// SPDX-License-Identifier: GPL-3.0-or-later

//! The industry tool's side of the roads offered with a forest area (`ECON-82` round F5): the
//! offer is asked for at a corner's release and worked out on the simulation thread, polled here,
//! drawn as the road tool draws a draft, and built with the area by the click that closes it.

use super::*;
use crate::nodes::sim::core::{ForestRoadOffer, ForestRoadsAnswer, ForestRoadsRequest};
use crate::nodes::sim::road_tool::batch::{push_ghost_edges, push_ghost_ribbon_of};
use crate::nodes::sim::road_tool::draw::Ghost;
use std::sync::Arc;
use std::sync::mpsc::Receiver;

/// The offer under way, and the one standing.
#[derive(Default)]
pub(crate) struct ForestRoadsBridge {
    request_id: i64,
    pending: Option<Receiver<ForestRoadsAnswer>>,
    // An offer that arrived while the simulation thread held the core.
    arrived: Option<Arc<ForestRoadOffer>>,
    // The offer last handed out: what the click builds.
    shown: Option<Arc<ForestRoadOffer>>,
    building: usize,
}

#[godot_api(secondary)]
impl SimulationNode {
    /// Asks which gravel roads would bring the forest area `polygon_points` of `building_id`
    /// within reach of a road; the answer is [`Self::take_forest_roads_offer`]'s, by the returned
    /// id. A later request replaces an earlier one. 0 for an invalid building.
    #[func]
    pub fn request_forest_roads_offer(
        &mut self,
        building_id: i32,
        polygon_points: PackedVector2Array,
    ) -> i64 {
        self.drop_forest_roads_offer();
        self.send_forest_roads(building_id, &polygon_points, ForestRoadsRequest::Offer)
    }

    /// The offer `request_id` asked for: nil while it is worked out, `{}` when there is none to
    /// make (the area's own quote says why, or needs no road), else what
    /// [`Self::get_industry_area_quote`] gives for the area, with `roads_text` (what is built and
    /// for how much, or why it cannot be), `can_build`, `road_count` and `took_ms`. The roads are
    /// drawn from then on, until the offer is dropped, built or replaced.
    #[func]
    pub fn take_forest_roads_offer(&mut self, request_id: i64) -> Variant {
        let none = VarDictionary::new().to_variant();
        if request_id != self.forest_roads.request_id {
            return none;
        }
        if self.forest_roads.arrived.is_none() {
            use std::sync::mpsc::TryRecvError;
            match self.forest_roads.pending.as_ref().map(Receiver::try_recv) {
                Some(Err(TryRecvError::Empty)) => return Variant::nil(),
                Some(Ok(ForestRoadsAnswer::Offer(Some(offer)))) => {
                    self.forest_roads.arrived = Some(offer);
                    self.forest_roads.pending = None;
                }
                _ => {
                    self.forest_roads.pending = None;
                    return none;
                }
            }
        }
        let dict = {
            let Some(core) = self.try_lock_core() else {
                return Variant::nil();
            };
            let offer = self.forest_roads.arrived.as_ref().expect("an offer arrived");
            let building = self.forest_roads.building;
            let mut dict = Self::work_area_quote_dict(
                &core,
                building,
                &offer.area,
                offer.area_cost,
                offer.utilities_per_day,
            );
            dict.set("roads_text", offer.text().as_str());
            dict.set("can_build", offer.can_build());
            dict.set("road_count", offer.roads.len() as i64);
            dict.set("took_ms", offer.took_ms);
            dict
        };
        self.forest_roads.shown = self.forest_roads.arrived.take();
        self.draw_forest_roads();
        dict.to_variant()
    }

    /// Drops the offer and its drawing.
    #[func]
    pub fn drop_forest_roads_offer(&mut self) {
        self.forest_roads.pending = None;
        self.forest_roads.arrived = None;
        if self.forest_roads.shown.take().is_some()
            && let Some(draw) = &mut self.road_tool_session.draw
        {
            draw.clear_ghost();
        }
    }

    /// Builds the offered roads and the forest area `polygon_points` of `building_id`, or
    /// neither; the answer is [`Self::take_forest_area_result`]'s, by the returned id. 0 without a
    /// standing offer. Undo takes the roads back as one step; the area stays.
    #[func]
    pub fn build_forest_area_with_roads(
        &mut self,
        building_id: i32,
        polygon_points: PackedVector2Array,
    ) -> i64 {
        let Some(offer) = self.forest_roads.shown.clone() else {
            return 0;
        };
        self.send_forest_roads(building_id, &polygon_points, ForestRoadsRequest::Build(offer))
    }

    /// The answer to a build: nil while it runs, then `ok`, and `building_id` and `area_m2` or
    /// the refusal as `error`, after which nothing has changed.
    #[func]
    pub fn take_forest_area_result(&mut self, request_id: i64) -> Variant {
        use std::sync::mpsc::TryRecvError;
        let refused = |why: &str| vdict! { "ok": false, "error": why }.to_variant();
        if request_id != self.forest_roads.request_id {
            return refused("a later request replaced this one");
        }
        let answer = match self.forest_roads.pending.as_ref().map(Receiver::try_recv) {
            Some(Err(TryRecvError::Empty)) => return Variant::nil(),
            Some(Ok(answer)) => Some(answer),
            _ => None,
        };
        self.forest_roads.pending = None;
        match answer {
            Some(ForestRoadsAnswer::Built(Ok(site))) => {
                self.drop_forest_roads_offer();
                vdict! {
                    "ok": true,
                    "building_id": site.building_idx as i64,
                    "area_m2": f64::from(site.area_m2),
                }
                .to_variant()
            }
            Some(ForestRoadsAnswer::Built(Err(why))) => refused(&why),
            _ => refused("the simulation did not answer"),
        }
    }
}

impl SimulationNode {
    fn send_forest_roads(
        &mut self,
        building_id: i32,
        polygon_points: &PackedVector2Array,
        request: ForestRoadsRequest,
    ) -> i64 {
        let Ok(building) = usize::try_from(building_id) else {
            return 0;
        };
        let (answer, pending) = std::sync::mpsc::sync_channel(1);
        let bridge = &mut self.forest_roads;
        bridge.request_id = bridge.request_id.wrapping_add(1).max(1);
        bridge.pending = Some(pending);
        bridge.building = building;
        let polygon = polygon_points.to_vec();
        let _ = self.cmd_tx.send(SimCommand::ForestRoads { building, polygon, request, answer });
        self.forest_roads.request_id
    }

    // The standing offer's roads as the road tool's draft: a ribbon each, by its verdict.
    fn draw_forest_roads(&mut self) {
        let (Some(offer), Some(draw)) =
            (&self.forest_roads.shown, &mut self.road_tool_session.draw)
        else {
            return;
        };
        let mut ghost = Ghost::default();
        for road in &offer.roads {
            let half_width_m = ForestRoadOffer::road_half_width_m();
            ghost.starts.push(ghost.ribbon.len() as u32);
            push_ghost_ribbon_of(&road.points, half_width_m, &mut ghost.ribbon);
            push_ghost_edges(&road.points, half_width_m, &mut ghost.edges, &mut ghost.edge_starts);
            ghost.valid.push(road.refusal.is_none());
        }
        draw.draw_ghost(&ghost);
    }
}
