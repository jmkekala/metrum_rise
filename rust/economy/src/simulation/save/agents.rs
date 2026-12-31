// SPDX-License-Identifier: GPL-3.0-or-later

//! Agent SoA and path serialization.

mod lanes;
pub(super) use lanes::{place_lanes_at_saved_ids, restore_lane_references};

use crate::config::DEFAULT_URBAN_ROAD_SPEED_MS;
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::economy::agents::tick::{CROSSING_GAVE_UP, NO_JOIN_HOLD};
use crate::simulation::economy::agents::walker_gait::loaded_pedestrian_type;
use crate::simulation::economy::definitions::EducationTier;
use crate::simulation::economy::agents::{
    ACCESS_FREIGHT_BORDER_DESTINATION, ACCESS_IMMIGRATION_ORIGIN, ACCESS_PLAN_VALID,
    ACTIVITY_HOME,
    ACCESS_WALK_STRANDED, ACCESS_WALK_TO_SIDEWALK, AGE_CHILD, AGE_ELDER, AdultSchooling, Agent, AgentSystem,
    MODE_CAR, MODE_WALK, TRANSIT_ACCESS_EGRESS, TRANSIT_ACCESS_INGRESS, TRANSIT_IMMIGRATING,
    TRANSIT_INTERSECTION, TRANSIT_IN_BUILDING, TRANSIT_NETWORK, age_group_can_work,
};
use crate::simulation::network::TransitNetwork;
use crate::simulation::network::graph::RegionGraph;
use rusqlite::{Connection, Transaction, params};
use std::collections::HashMap;

use super::{SaveLoadError, SaveLoadResult, SnapshotMaps};
use super::{
    db_to_optional_u32, db_to_optional_u64, db_to_optional_usize, i64_to_u8, i64_to_u16,
    i64_to_u32, i64_to_usize, optional_building_to_db, optional_edge_to_db, optional_node_to_db,
    optional_u64_to_db, usize_to_i64,
};

pub(super) struct LoadedAgentRecord {
    pub home_building: usize,
    pub household_id: usize,
    pub age_group: u8,
    pub birth_day: i32,
    pub education: u8,
    pub schooling: u8,
    pub job_level: u8,
    pub ill: u8,
    pub pending_household_size: u16,
    /// Approved incoming adult count.
    pub pending_household_adults: u16,
    /// Approved incoming elder count.
    pub pending_household_elders: u16,
    /// Approved incoming adults' schooling.
    pub pending_household_schooling: u8,
    pub freight_shipment_id: u64,
    pub work_building: usize,
    pub school_building: usize,
    pub school_asks: bool,
    pub care_building: usize,
    pub current_building: usize,
    pub target_building: usize,
    pub freight_target_border_node: u32,
    pub current_node: u32,
    pub planned_attach_node: u32,
    pub planned_detach_node: u32,
    pub planned_attach_lane_id: u32,
    pub planned_detach_lane_id: u32,
    pub planned_attach_lane_d: f32,
    pub planned_detach_lane_d: f32,
    pub access_flags: u8,
    pub next_replan_time: f32,
    pub current_edge: usize,
    pub current_lane_id: i64,
    pub lane_distance: f32,
    pub pos_x: f32,
    pub pos_y: f32,
    pub activity: u8,
    pub transit: u8,
    pub transit_mode: u8,
    pub cycling: bool,
    pub journey_start_time: f32,
    pub schedule_seed: u32,
    pub cached_commute_minutes: u16,
    pub next_commute_refresh_time: f32,
    pub next_departure_day: u32,
    pub next_departure_minute: u16,
    pub next_departure_origin_building: usize,
    pub next_departure_target_building: usize,
    pub next_departure_activity: u8,
    pub cached_schedule_work_building: usize,
    pub cached_work_profile_index: u16,
    pub has_car: bool,
    pub parking_trip: crate::simulation::parking::ParkingTrip,
    pub vehicle_type: u8,
    pub current_path_index: usize,
    pub current_path: Vec<u32>,
    pub pedestrian_type: u8,
    pub walk_phase: f32,
}

// Set in the saved transit mode of a trip on foot taken by bicycle (`ROAD-153`). Saves from
// before cycling never have it: everyone in them walks.
const CYCLING_MODE_BIT: u8 = 2;

pub(super) fn save_agents(
    tx: &Transaction,
    agents: &AgentSystem,
    graph: &RegionGraph,
    network: &TransitNetwork,
    maps: &SnapshotMaps,
) -> SaveLoadResult<()> {
    lanes::save_lane_references(tx, graph, network, maps)?;
    let mut stmt = tx.prepare("INSERT INTO agents(agent_id, home_building, household_id, age_group, pending_household_size, freight_shipment_id, work_building, current_building, target_building, freight_target_border_node, current_node, planned_attach_node, planned_detach_node, planned_attach_lane_id, planned_detach_lane_id, planned_attach_lane_d, planned_detach_lane_d, access_flags, next_replan_time, current_edge, current_lane_id, lane_distance, pos_x, pos_y, activity, transit, transit_mode, journey_start_time, schedule_seed, cached_commute_minutes, next_commute_refresh_time, next_departure_day, next_departure_minute, next_departure_origin_building, next_departure_target_building, next_departure_activity, cached_schedule_work_building, cached_work_profile_index, has_car, vehicle_type, current_path_index, pending_household_adults, pending_household_elders, speed, planned_target_building, planned_activity, network_replan_failures, lane_change_from_lane_id, lane_change_start_d, lane_change_length_m, overtake_blocked_time_s, overtake_cooldown_s, job_lock_until_day, consecutive_unpaid_days, parking_trip, birth_day, education, schooling, job_level, pending_household_schooling, school_building, school_asks, ill, care_building) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29, ?30, ?31, ?32, ?33, ?34, ?35, ?36, ?37, ?38, ?39, ?40, ?41, ?42, ?43, ?44, ?45, ?46, ?47, ?48, ?49, ?50, ?51, ?52, ?53, ?54, ?55, ?56, ?57, ?58, ?59, ?60, ?61, ?62, ?63, ?64)")?;
    let mut crossing_stmt = tx.prepare(
        "INSERT INTO agent_crossings(agent_id, lane_id, wait_s) VALUES (?1, ?2, ?3)",
    )?;
    let mut path_stmt = tx.prepare(
        "INSERT INTO agent_path_nodes(agent_id, step_index, node_id) VALUES (?1, ?2, ?3)",
    )?;

    for i in 0..agents.len() {
        if agents.current_lane_id[i] != usize::MAX {
            lanes::validate_current_lane(
                agents,
                i,
                agents.current_lane_id[i],
                graph,
                &network.lane_system,
            )?;
        }
        // Node ids are saved as they are (`SAVE-11`).
        let span = optional_node_to_db(graph, agents.planned_attach_node[i])?;
        let spdn = optional_node_to_db(graph, agents.planned_detach_node[i])?;

        stmt.execute(params![
            usize_to_i64(i)?,
            optional_building_to_db(agents.home_building[i], maps)?,
            if agents.household_id[i] == usize::MAX {
                -1_i64
            } else {
                usize_to_i64(agents.household_id[i])?
            },
            i64::from(agents.age_group[i]),
            i64::from(agents.pending_household_size[i]),
            optional_u64_to_db(agents.freight_shipment_id[i])?,
            optional_building_to_db(agents.work_building[i], maps)?,
            optional_building_to_db(agents.current_building[i], maps)?,
            optional_building_to_db(agents.target_building[i], maps)?,
            optional_node_to_db(graph, agents.freight_target_border_node[i])?,
            optional_node_to_db(graph, agents.current_node[i])?,
            if span == super::NONE_REF { i64::from(u32::MAX) } else { span },
            if spdn == super::NONE_REF { i64::from(u32::MAX) } else { spdn },
            i64::from(agents.planned_attach_lane_id[i]),
            i64::from(agents.planned_detach_lane_id[i]),
            agents.planned_attach_lane_d[i],
            agents.planned_detach_lane_d[i],
            i64::from(agents.access_flags[i]),
            agents.next_replan_time[i],
            optional_edge_to_db(agents.current_edge[i], maps).map_err(|_| {
                SaveLoadError::custom(format!(
                    "missing edge map: agent row {i} names edge {}, which is not in the saved \
                     network",
                    agents.current_edge[i]
                ))
            })?,
            if agents.current_lane_id[i] != usize::MAX {
                Some(usize_to_i64(agents.current_lane_id[i])?)
            } else {
                Some(-1)
            },
            agents.lane_distance[i],
            agents.pos_x[i],
            agents.pos_y[i],
            i64::from(agents.activity[i]),
            i64::from(agents.transit[i]),
            i64::from(
                agents.transit_mode[i]
                    | if agents.cycling[i] {
                        CYCLING_MODE_BIT
                    } else {
                        0
                    }
            ),
            agents.journey_start_time[i],
            i64::from(agents.schedule_seed[i]),
            i64::from(agents.cached_commute_minutes[i]),
            agents.next_commute_refresh_time[i],
            i64::from(agents.next_departure_day[i]),
            i64::from(agents.next_departure_minute[i]),
            optional_building_to_db(agents.next_departure_origin_building[i], maps)?,
            optional_building_to_db(agents.next_departure_target_building[i], maps)?,
            i64::from(agents.next_departure_activity[i]),
            optional_building_to_db(agents.cached_schedule_work_building[i], maps)?,
            i64::from(agents.cached_work_profile_index[i]),
            agents.has_car[i],
            i64::from(agents.vehicle_type[i]),
            usize_to_i64(agents.current_path_index[i])?,
            i64::from(agents.pending_household_adults[i]),
            i64::from(agents.pending_household_elders[i]),
            agents.speed[i],
            optional_building_to_db(agents.planned_target_building[i], maps)?,
            i64::from(agents.planned_activity[i]),
            i64::from(agents.network_replan_failures[i]),
            i64::from(agents.lane_change_from_lane_id[i]),
            agents.lane_change_start_d[i],
            agents.lane_change_length_m[i],
            agents.overtake_blocked_time_s[i],
            agents.overtake_cooldown_s[i],
            i64::from(agents.job_lock_until_day[i]),
            i64::from(agents.consecutive_unpaid_days[i]),
            serde_json::to_string(&agents.parking_trip[i]).map_err(|e| SaveLoadError::custom(e.to_string()))?,
            agents.birth_day[i],
            i64::from(agents.education[i]),
            i64::from(agents.schooling[i]),
            i64::from(agents.job_level[i]),
            i64::from(agents.pending_household_schooling[i]),
            optional_building_to_db(agents.school_building[i], maps)?,
            agents.school_asks[i],
            i64::from(agents.ill[i]),
            optional_building_to_db(agents.care_building[i], maps)?,
        ])?;

        // Only a vehicle crossing its road, or waiting to, has a row (`PARK-32`).
        if agents.crossing_lane[i] != u32::MAX || agents.crossing_wait_s[i] != 0.0 {
            crossing_stmt.execute(params![
                usize_to_i64(i)?,
                i64::from(agents.crossing_lane[i]),
                agents.crossing_wait_s[i]
            ])?;
        }
        for (idx, &nid) in agents.current_path[i].iter().enumerate() {
            path_stmt.execute(params![
                usize_to_i64(i)?,
                usize_to_i64(idx)?,
                optional_node_to_db(graph, nid)?
            ])?;
        }
    }
    Ok(())
}

pub(super) fn load_agents(
    conn: &Connection,
    sim_time: f32,
) -> SaveLoadResult<AgentSystem> {
    let mut car_paths = HashMap::new();
    {
        let mut stmt = conn.prepare("SELECT agent_id, step_index, node_id FROM agent_path_nodes ORDER BY agent_id, step_index")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let aid = i64_to_usize(row.get(0)?)?;
            let path = car_paths.entry(aid).or_insert_with(Vec::new);
            if i64_to_usize(row.get(1)?)? != path.len() {
                return Err(SaveLoadError::custom("non-contiguous agent path steps"));
            }
            path.push(i64_to_u32(row.get(2)?)?);
        }
    }

    let mut agents = AgentSystem::new();
    agents.sim_time = sim_time;
    {
        let mut stmt = conn.prepare("SELECT agent_id, home_building, household_id, age_group, pending_household_size, freight_shipment_id, work_building, current_building, target_building, freight_target_border_node, current_node, planned_attach_node, planned_detach_node, planned_attach_lane_id, planned_detach_lane_id, planned_attach_lane_d, planned_detach_lane_d, access_flags, next_replan_time, current_edge, current_lane_id, lane_distance, pos_x, pos_y, activity, transit, transit_mode, journey_start_time, schedule_seed, cached_commute_minutes, next_commute_refresh_time, next_departure_day, next_departure_minute, next_departure_origin_building, next_departure_target_building, next_departure_activity, cached_schedule_work_building, cached_work_profile_index, has_car, vehicle_type, current_path_index, pending_household_adults, pending_household_elders, speed, planned_target_building, planned_activity, network_replan_failures, lane_change_from_lane_id, lane_change_start_d, lane_change_length_m, overtake_blocked_time_s, overtake_cooldown_s, job_lock_until_day, consecutive_unpaid_days, parking_trip, birth_day, education, schooling, job_level, pending_household_schooling, school_building, school_asks, ill, care_building FROM agents ORDER BY agent_id")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let aid = i64_to_usize(row.get(0)?)?;
            if aid != agents.len() {
                return Err(SaveLoadError::custom("non-contiguous agent ids"));
            }
            let pending_size = i64_to_u16(row.get(4)?)?;
            let (pending_adults, pending_elders) =
                (i64_to_u16(row.get(41)?)?, i64_to_u16(row.get(42)?)?);
            let pending_schooling = i64_to_u8(row.get(59)?)?;
            if pending_size > 0
                && (u32::from(pending_adults) + u32::from(pending_elders) > u32::from(pending_size)
                    || pending_adults + pending_elders == 0
                    || pending_adults
                        > crate::simulation::economy::agents::MAX_ADULTS_PER_HOUSEHOLD
                    || pending_elders
                        > crate::simulation::economy::agents::MAX_ELDERS_PER_HOUSEHOLD
                    || AdultSchooling::from_bits(pending_schooling, pending_adults).is_none())
            {
                return Err(SaveLoadError::custom(
                    "invalid pending household composition",
                ));
            }
            push_loaded_agent(
                &mut agents,
                LoadedAgentRecord {
                    home_building: db_to_optional_usize(row.get(1)?)?,
                    household_id: db_to_optional_usize(row.get(2)?)?,
                    age_group: i64_to_u8(row.get(3)?)?,
                    birth_day: row.get(55)?,
                    education: i64_to_u8(row.get(56)?)?,
                    schooling: i64_to_u8(row.get(57)?)?,
                    job_level: i64_to_u8(row.get(58)?)?,
                    ill: i64_to_u8(row.get(62)?)?,
                    pending_household_size: pending_size,
                    pending_household_adults: pending_adults,
                    pending_household_elders: pending_elders,
                    pending_household_schooling: pending_schooling,
                    freight_shipment_id: db_to_optional_u64(row.get(5)?)?,
                    work_building: db_to_optional_usize(row.get(6)?)?,
                    school_building: db_to_optional_usize(row.get(60)?)?,
                    school_asks: row.get(61)?,
                    care_building: db_to_optional_usize(row.get(63)?)?,
                    current_building: db_to_optional_usize(row.get(7)?)?,
                    target_building: db_to_optional_usize(row.get(8)?)?,
                    freight_target_border_node: db_to_optional_u32(row.get(9)?)?,
                    current_node: db_to_optional_u32(row.get(10)?)?,
                    planned_attach_node: i64_to_u32(row.get(11)?)?,
                    planned_detach_node: i64_to_u32(row.get(12)?)?,
                    planned_attach_lane_id: i64_to_u32(row.get(13)?)?,
                    planned_detach_lane_id: i64_to_u32(row.get(14)?)?,
                    planned_attach_lane_d: row.get(15)?,
                    planned_detach_lane_d: row.get(16)?,
                    access_flags: i64_to_u8(row.get(17)?)?,
                    next_replan_time: row.get(18)?,
                    current_edge: db_to_optional_usize(row.get(19)?)?,
                    current_lane_id: row.get(20)?,
                    lane_distance: row.get(21)?,
                    pos_x: row.get(22)?,
                    pos_y: row.get(23)?,
                    activity: i64_to_u8(row.get(24)?)?,
                    transit: i64_to_u8(row.get(25)?)?,
                    transit_mode: i64_to_u8(row.get(26)?)? & !CYCLING_MODE_BIT,
                    cycling: i64_to_u8(row.get(26)?)? == MODE_WALK | CYCLING_MODE_BIT,
                    journey_start_time: row.get(27)?,
                    schedule_seed: i64_to_u32(row.get(28)?)?,
                    cached_commute_minutes: i64_to_u16(row.get(29)?)?,
                    next_commute_refresh_time: row.get(30)?,
                    next_departure_day: i64_to_u32(row.get(31)?)?,
                    next_departure_minute: i64_to_u16(row.get(32)?)?,
                    next_departure_origin_building: db_to_optional_usize(row.get(33)?)?,
                    next_departure_target_building: db_to_optional_usize(row.get(34)?)?,
                    next_departure_activity: i64_to_u8(row.get(35)?)?,
                    cached_schedule_work_building: db_to_optional_usize(row.get(36)?)?,
                    cached_work_profile_index: i64_to_u16(row.get(37)?)?,
                    has_car: row.get(38)?,
                    parking_trip: serde_json::from_str(&row.get::<_, String>(54)?).map_err(|e| SaveLoadError::custom(e.to_string()))?,
                    vehicle_type: i64_to_u8(row.get(39)?)?,
                    current_path_index: i64_to_usize(row.get(40)?)?,
                    current_path: car_paths.remove(&aid).unwrap_or_default(),
                    pedestrian_type: loaded_pedestrian_type(i64_to_u32(row.get(28)?)?),
                    walk_phase: 0.0,
                },
            );
            agents.speed[aid] = row.get(43)?;
            agents.planned_target_building[aid] = db_to_optional_usize(row.get(44)?)?;
            agents.planned_activity[aid] = i64_to_u8(row.get(45)?)?;
            agents.network_replan_failures[aid] = i64_to_u8(row.get(46)?)?;
            agents.lane_change_from_lane_id[aid] = i64_to_u32(row.get(47)?)?;
            agents.lane_change_start_d[aid] = row.get(48)?;
            agents.lane_change_length_m[aid] = row.get(49)?;
            agents.overtake_blocked_time_s[aid] = row.get(50)?;
            agents.overtake_cooldown_s[aid] = row.get(51)?;
            agents.job_lock_until_day[aid] = i64_to_u32(row.get(52)?)?;
            agents.consecutive_unpaid_days[aid] = i64_to_u8(row.get(53)?)?;
            for value in [
                agents.speed[aid],
                agents.lane_change_start_d[aid],
                agents.lane_change_length_m[aid],
                agents.overtake_blocked_time_s[aid],
                agents.overtake_cooldown_s[aid],
            ] {
                if !value.is_finite() || value < 0.0 {
                    return Err(SaveLoadError::custom("invalid agent continuation state"));
                }
            }
        }
    }
    if !car_paths.is_empty() {
        return Err(SaveLoadError::custom("orphan agent path nodes"));
    }
    let mut stmt = conn.prepare("SELECT agent_id, lane_id, wait_s FROM agent_crossings ORDER BY agent_id")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let aid = i64_to_usize(row.get(0)?)?;
        let wait_s: f32 = row.get(2)?;
        // A wait, or the mark of a car that gave up a crossing on its leg (`PARK-32`).
        let wait_valid = wait_s.is_finite() && (wait_s >= 0.0 || wait_s == CROSSING_GAVE_UP);
        if aid >= agents.len() || !wait_valid {
            return Err(SaveLoadError::custom("invalid agent crossing"));
        }
        agents.crossing_lane[aid] = i64_to_u32(row.get(1)?)?;
        agents.crossing_wait_s[aid] = wait_s;
    }
    Ok(agents)
}

pub(super) fn push_loaded_agent(agents: &mut AgentSystem, rec: LoadedAgentRecord) {
    let render_id = agents.allocate_render_id();
    agents.agents.push(Agent {
        home_building: rec.home_building,
        household_id: rec.household_id,
        age_group: rec.age_group,
        birth_day: rec.birth_day,
        education: rec.education,
        schooling: rec.schooling,
        job_level: rec.job_level,
        ill: rec.ill,
        pending_household_size: rec.pending_household_size,
        pending_household_adults: rec.pending_household_adults,
        pending_household_elders: rec.pending_household_elders,
        pending_household_schooling: rec.pending_household_schooling,
        freight_shipment_id: rec.freight_shipment_id,
        work_building: rec.work_building,
        school_building: rec.school_building,
        school_asks: rec.school_asks,
        care_building: rec.care_building,
        pos_x: rec.pos_x,
        pos_y: rec.pos_y,
        render_id,
        activity: rec.activity,
        transit: rec.transit,
        journey_start_time: rec.journey_start_time,
        schedule_seed: rec.schedule_seed,
        cached_commute_minutes: rec.cached_commute_minutes,
        next_commute_refresh_time: rec.next_commute_refresh_time,
        next_departure_day: rec.next_departure_day,
        next_departure_minute: rec.next_departure_minute,
        next_departure_origin_building: rec.next_departure_origin_building,
        next_departure_target_building: rec.next_departure_target_building,
        next_departure_activity: rec.next_departure_activity,
        cached_schedule_work_building: rec.cached_schedule_work_building,
        cached_work_profile_index: rec.cached_work_profile_index,
        current_building: rec.current_building,
        target_building: rec.target_building,
        planned_target_building: usize::MAX,
        freight_target_border_node: rec.freight_target_border_node,
        current_node: rec.current_node,
        planned_attach_node: rec.planned_attach_node,
        planned_detach_node: rec.planned_detach_node,
        planned_attach_lane_id: rec.planned_attach_lane_id,
        planned_detach_lane_id: rec.planned_detach_lane_id,
        planned_attach_lane_d: rec.planned_attach_lane_d,
        planned_detach_lane_d: rec.planned_detach_lane_d,
        access_flags: rec.access_flags,
        next_replan_time: rec.next_replan_time,
        network_replan_failures: 0,
        current_edge: rec.current_edge,
        current_lane_id: rec.current_lane_id as usize,
        lane_distance: rec.lane_distance,
        lane_change_from_lane_id: u32::MAX,
        lane_change_start_d: 0.0,
        lane_change_length_m: 0.0,
        crossing_lane: u32::MAX,
        crossing_wait_s: 0.0,
        overtake_blocked_time_s: 0.0,
        overtake_cooldown_s: 0.0,
        speed: if rec.transit_mode == MODE_CAR {
            DEFAULT_URBAN_ROAD_SPEED_MS
        } else {
            4.0
        },
        transit_mode: rec.transit_mode,
        planned_activity: 0,
        current_path: rec.current_path,
        current_path_index: rec.current_path_index,
        walk_lanes: Vec::new(),
        has_car: rec.has_car,
        parking_trip: rec.parking_trip,
        vehicle_type: rec.vehicle_type,
        pedestrian_type: rec.pedestrian_type,
        cycling: rec.cycling,
        walk_phase: rec.walk_phase,
        // Legacy saves lack these counters; current-format rows restore them after insertion.
        job_lock_until_day: 0,
        consecutive_unpaid_days: 0,
    });
}

pub(super) fn validate_loaded_agents(
    agents: &mut AgentSystem,
    graph: &RegionGraph,
    allocator: &BuildingAllocator,
) -> SaveLoadResult<()> {
    for i in 0..agents.len() {
        if agents.current_node[i] != u32::MAX
            && (agents.current_node[i] as usize) >= graph.node_count()
        {
            return Err(SaveLoadError::custom(format!("agent {} has bad node", i)));
        }
        if agents.freight_target_border_node[i] != u32::MAX
            && (agents.freight_target_border_node[i] as usize) >= graph.node_count()
        {
            return Err(SaveLoadError::custom(format!(
                "agent {} has bad freight border node",
                i
            )));
        }
        if agents.age_group[i] > AGE_ELDER {
            return Err(SaveLoadError::custom(format!(
                "agent {} has bad age group",
                i
            )));
        }
        if agents.home_building[i] != usize::MAX
            && agents.home_building[i] >= allocator.buildings.len()
        {
            agents.home_building[i] = usize::MAX;
        }
        // A carrier with no home is a family whose home a demolition took on its way in, in a
        // save from before `ECON-29`; the load makes it the unhoused household the running game
        // now makes of it (`unhouse_homeless_arrival_carriers`), so its size is kept.
        if agents.pending_household_size[i] > 0 && agents.household_id[i] != usize::MAX {
            agents.pending_household_size[i] = 0;
        }
        if agents.work_building[i] != usize::MAX
            && agents.work_building[i] >= allocator.buildings.len()
        {
            agents.work_building[i] = usize::MAX;
            agents.job_level[i] = 0;
        }
        if agents.work_building[i] != usize::MAX && !age_group_can_work(agents.age_group[i]) {
            return Err(SaveLoadError::custom(format!(
                "agent {} has non-adult work assignment",
                i
            )));
        }
        // Only a child or a student, who is in the child group, has a place at a school (`ECON-78`).
        if agents.school_building[i] != usize::MAX
            && (agents.school_building[i] >= allocator.buildings.len()
                || agents.age_group[i] != AGE_CHILD)
        {
            return Err(SaveLoadError::custom(format!("agent {i} has an invalid school")));
        }
        // Only an ill resident has a bed (`CIV-04`).
        if agents.care_building[i] != usize::MAX
            && (agents.care_building[i] >= allocator.buildings.len() || agents.ill[i] == 0)
        {
            return Err(SaveLoadError::custom(format!("agent {i} has an invalid hospital")));
        }
        let mut clear = false;
        if agents.current_building[i] != usize::MAX
            && agents.current_building[i] >= allocator.buildings.len()
        {
            agents.current_building[i] = usize::MAX;
            clear = true;
        }
        if agents.target_building[i] != usize::MAX
            && agents.target_building[i] >= allocator.buildings.len()
        {
            agents.target_building[i] = usize::MAX;
            clear = true;
        }
        // A failed route retains its old cursor while waiting to retry, and a walker with no
        // trip left keeps its lane with the cursor one past its path. The empty path makes it
        // inactive; preserving it keeps an ordinary continuation bit-identical.
        if agents.current_path_index[i] > agents.current_path[i].len()
            && !loaded_empty_network_path_has_replan_context(agents, i, graph)
            && !loaded_walker_kept_at_path_end(agents, i)
        {
            clear = true;
        }
        if agents.current_path[i]
            .iter()
            .any(|&nid| (nid as usize) >= graph.node_count())
        {
            clear = true;
        }
        let mut invalid_plan = !agents.next_replan_time[i].is_finite()
            || !agents.planned_attach_lane_d[i].is_finite()
            || agents.planned_attach_lane_d[i] < 0.0
            || !agents.planned_detach_lane_d[i].is_finite()
            || agents.planned_detach_lane_d[i] < 0.0;
        if invalid_plan {
            clear_agent_access_plan(agents, i);
        }
        if agents.access_flags[i] & ACCESS_PLAN_VALID == 0 {
            if preserve_loaded_network_retry_state(agents, i, graph)
                || loaded_departure_backoff(agents, i)
                || loaded_cut_off_backoff(agents, i)
            {
                clear_loaded_access_plan_fields(agents, i);
            } else {
                clear_agent_access_plan(agents, i);
            }
        } else {
            let attach_ok = if matches!(
                agents.transit[i],
                TRANSIT_NETWORK | TRANSIT_INTERSECTION | TRANSIT_ACCESS_INGRESS
            ) {
                // A network replan has no building-origin attachment to restore.
                true
            } else if agents.access_flags[i] & ACCESS_IMMIGRATION_ORIGIN != 0 {
                agents.planned_attach_node[i] < graph.node_count() as u32
                    && agents.planned_attach_lane_id[i] == u32::MAX
            } else {
                agents.planned_attach_node[i] < graph.node_count() as u32
                    && agents.planned_attach_lane_id[i] != u32::MAX
            };
            let freight_border_destination =
                agents.access_flags[i] & ACCESS_FREIGHT_BORDER_DESTINATION != 0;
            // A stranded walker on the road has no exit lane until its next home plan.
            let stranded = agents.access_flags[i] & ACCESS_WALK_STRANDED != 0;
            let stranded_ok = !stranded
                || (agents.transit_mode[i] == MODE_WALK
                    && matches!(agents.transit[i], TRANSIT_NETWORK | TRANSIT_INTERSECTION));
            let detach_ok = if stranded {
                agents.planned_detach_lane_id[i] == u32::MAX
            } else if freight_border_destination {
                agents.planned_detach_node[i] < graph.node_count() as u32
                    && agents.planned_detach_lane_id[i] == u32::MAX
            } else {
                agents.planned_detach_node[i] < graph.node_count() as u32
                    && agents.planned_detach_lane_id[i] != u32::MAX
            };
            // 0x80, `ACCESS_WALK_TO_SIDEWALK`, never comes with a valid plan.
            if !loaded_yard_walk(agents, i)
                && (!attach_ok
                    || !detach_ok
                    || !stranded_ok
                    || (agents.access_flags[i] & ACCESS_WALK_TO_SIDEWALK) != 0)
            {
                clear_agent_access_plan(agents, i);
                invalid_plan = true;
            }
        }
        if (agents.lane_distance[i] < 0.0 && !waits_to_join_without_hold(agents, i))
            || !agents.lane_distance[i].is_finite()
        {
            clear = true;
        }
        if agents.current_edge[i] != usize::MAX
            && (agents.current_edge[i] >= graph.edge_count()
                || graph.edge(agents.current_edge[i]).deleted)
        {
            clear = true;
        }
        if clear {
            clear_agent_travel_state(agents, i);
        }
        if clear || invalid_plan {
            send_invalid_row_home(agents, i, graph, allocator);
        }
        free_resident_left_by_its_building(agents, i, allocator);
    }
    Ok(())
}

// A resident with a home who stands in no building with no trip walks home from where it stands,
// by the rules of a walker off every sidewalk (`stand_on_sidewalk`): a game from before
// `TRAFFIC-63` left the people inside a building that rezoning removed so, for good, since a
// departure is planned only inside a building. No running game holds one, so a load still equals
// the game that ran on. O(1).
fn free_resident_left_by_its_building(
    agents: &mut AgentSystem,
    i: usize,
    allocator: &BuildingAllocator,
) {
    let home = agents.home_building[i];
    if agents.transit[i] != TRANSIT_IN_BUILDING
        || agents.current_building[i] != usize::MAX
        || agents.target_building[i] != usize::MAX
        || home >= allocator.buildings.len()
        || agents.household_id[i] == usize::MAX
        || agents.parking_trip[i].phase != crate::simulation::parking::ParkingTripPhase::None
    {
        return;
    }
    clear_agent_travel_state(agents, i);
    agents.current_node[i] = u32::MAX;
    agents.next_replan_time[i] = 0.0;
    agents.target_building[i] = home;
    agents.planned_target_building[i] = usize::MAX;
    agents.activity[i] = ACTIVITY_HOME;
    agents.planned_activity[i] = ACTIVITY_HOME;
    agents.journey_start_time[i] = agents.sim_time;
    agents.transit_mode[i] = MODE_WALK;
    agents.transit[i] = TRANSIT_NETWORK;
}

// A car or truck at its access mouth waiting to join its lane with no place held there keeps
// `NO_JOIN_HOLD` in its `lane_distance` (`TRAFFIC-45`), the running game's state: clearing it
// sent the vehicle into its destination (`SAVE-19`). Off the road only.
/// Counts every building's workers by the level of the job they hold (`ECON-35`), which the save
/// keeps with the agents only. O(agents).
pub(super) fn count_workers_by_level(agents: &AgentSystem, allocator: &mut BuildingAllocator) {
    for (i, &work) in agents.work_building.iter().enumerate() {
        let Some(building) = allocator.buildings.get_mut(work) else {
            continue;
        };
        let level = EducationTier::from_u8(agents.job_level[i]);
        if let Some(schooled) = (level as usize).checked_sub(1) {
            building.schooled_workers[schooled] += 1;
        }
    }
}

fn waits_to_join_without_hold(agents: &AgentSystem, i: usize) -> bool {
    agents.transit[i] == TRANSIT_ACCESS_EGRESS
        && agents.current_lane_id[i] == usize::MAX
        && agents.lane_distance[i] == NO_JOIN_HOLD
}

fn loaded_empty_network_path_has_replan_context(
    agents: &AgentSystem,
    i: usize,
    graph: &RegionGraph,
) -> bool {
    matches!(agents.transit[i], TRANSIT_NETWORK | TRANSIT_INTERSECTION)
        && agents.current_lane_id[i] == usize::MAX
        && agents.current_path[i].is_empty()
        && agents.current_node[i] < graph.node_count() as u32
        && agents.current_edge[i] < graph.edge_count()
        && !graph.edge(agents.current_edge[i]).deleted
}

// A walker whose path ends short of its exit with no plan keeps its road lane and waits at its
// end (`TRAFFIC-19`, `handle_lane_end`): the lane end has moved its cursor one past the path. Not
// a stale route: clearing it took the walker off the sidewalk, and the orphan repair then sent it
// home, which the running game does not (`PERF-13`).
fn loaded_walker_kept_at_path_end(agents: &AgentSystem, i: usize) -> bool {
    agents.transit_mode[i] == MODE_WALK
        && agents.transit[i] == TRANSIT_NETWORK
        && agents.current_lane_id[i] != usize::MAX
        && agents.access_flags[i] & ACCESS_PLAN_VALID == 0
        && agents.current_path_index[i] == agents.current_path[i].len() + 1
}

// An agent indoors with no plan whose last departure failed waits out `BUILDING_REPLAN_DELAY_S`
// (`next_replan_time`) before it plans again, a retry timer the running game keeps. Not plan
// state: zeroing it made a game loaded mid-backoff retry at once.
fn loaded_departure_backoff(agents: &AgentSystem, i: usize) -> bool {
    agents.transit[i] == TRANSIT_IN_BUILDING
        && agents.access_flags[i] & ACCESS_PLAN_VALID == 0
        && agents.next_replan_time[i] > 0.0
}

// A car whose drive to its bay was cut off waits out its backoff at, or on its way to, a lane's
// end with no plan (`TRAFFIC-34`), over the rest of a junction too (`TRAFFIC-57`); its step is
// retry state the running game keeps.
fn loaded_cut_off_backoff(agents: &AgentSystem, i: usize) -> bool {
    matches!(agents.transit[i], TRANSIT_NETWORK | TRANSIT_INTERSECTION)
        && agents.parking_trip[i].phase == crate::simulation::parking::ParkingTripPhase::Drive
        && agents.network_replan_failures[i] > 0
}

fn preserve_loaded_network_retry_state(
    agents: &AgentSystem,
    i: usize,
    graph: &RegionGraph,
) -> bool {
    loaded_empty_network_path_has_replan_context(agents, i, graph)
        && (agents.next_replan_time[i] > 0.0 || agents.network_replan_failures[i] > 0)
}

// A network row the save could not restore, its travel state dropped, goes on towards its home.
// Only a row with invalid saved references comes here: a load repairs no state the running game
// keeps, which would make a loaded game differ from the one that kept running (`TRAFFIC-29`).
fn send_invalid_row_home(
    agents: &mut AgentSystem,
    i: usize,
    graph: &RegionGraph,
    allocator: &BuildingAllocator,
) {
    if !matches!(agents.transit[i], TRANSIT_NETWORK | TRANSIT_INTERSECTION)
        || agents.current_lane_id[i] != usize::MAX
        || !agents.current_path[i].is_empty()
        || agents.access_flags[i] & ACCESS_PLAN_VALID != 0
        || agents.agents.pending_lane_attach(i).is_some()
        || agents.agents.sidewalk_walk(i).is_some()
    {
        return;
    }

    let fallback = if agents.home_building[i] < allocator.buildings.len() {
        agents.home_building[i]
    } else if agents.work_building[i] < allocator.buildings.len() {
        agents.work_building[i]
    } else {
        usize::MAX
    };
    let target = if agents.target_building[i] < allocator.buildings.len() {
        agents.target_building[i]
    } else if fallback != usize::MAX {
        fallback
    } else {
        return;
    };

    clear_agent_access_plan(agents, i);
    agents.current_path[i].clear();
    agents.current_path_index[i] = 0;
    agents.target_building[i] = target;
    agents.next_replan_time[i] = 0.0;
    agents.network_replan_failures[i] = 0;
    agents.speed[i] = 0.0;
    agents.lane_change_from_lane_id[i] = u32::MAX;
    agents.lane_change_start_d[i] = 0.0;
    agents.lane_change_length_m[i] = 0.0;
    agents.overtake_blocked_time_s[i] = 0.0;
    agents.overtake_cooldown_s[i] = 0.0;
    if agents.current_node[i] < graph.node_count() as u32 {
        // The movement pass replans from the node and keeps the economy's next plan, as it
        // does for the same state in a running game, walkers too: a road edit that rebuilds
        // the junction lane a walker is crossing leaves it at the node without an edge, and
        // the replan starts from the node (`replan_start`). Sending it to its destination
        // instead made a loaded game diverge from the one that kept running.
        agents.current_building[i] = usize::MAX;
        agents.transit[i] = TRANSIT_NETWORK;
    } else {
        agents.current_building[i] = target;
        agents.target_building[i] = usize::MAX;
        agents.planned_target_building[i] = usize::MAX;
        if let Some(entrance) = allocator.entrances.get(target) {
            agents.pos_x[i] = entrance.door_pos.x;
            agents.pos_y[i] = entrance.door_pos.y;
        }
        agents.current_node[i] = u32::MAX;
        agents.current_edge[i] = usize::MAX;
        agents.current_lane_id[i] = usize::MAX;
        agents.lane_distance[i] = 0.0;
        agents.transit[i] = TRANSIT_IN_BUILDING;
    }
}

fn clear_agent_travel_state(agents: &mut AgentSystem, i: usize) {
    agents.current_path[i].clear();
    agents.current_path_index[i] = 0;
    agents.current_edge[i] = usize::MAX;
    agents.current_lane_id[i] = usize::MAX;
    agents.lane_distance[i] = 0.0;
    clear_agent_access_plan(agents, i);
    // Intersection and every other moving state return to the plain network state.
    if agents.transit[i] != TRANSIT_IN_BUILDING && agents.transit[i] != TRANSIT_IMMIGRATING {
        agents.transit[i] = TRANSIT_NETWORK;
    }
}

fn clear_agent_access_plan(agents: &mut AgentSystem, i: usize) {
    clear_loaded_access_plan_fields(agents, i);
    // A departure hold is not a retry delay: the agent still waits for its saved event.
    if !agents.departure_held(i) {
        agents.next_replan_time[i] = 0.0;
    }
    agents.network_replan_failures[i] = 0;
}

// A car held at its attach point keeps standing there (`TRAFFIC-11`), and a walker walking to a
// sidewalk keeps walking there (`TRAFFIC-19`), as plan clears in a running game keep them.
fn clear_loaded_access_plan_fields(agents: &mut AgentSystem, i: usize) {
    let pending_attach = agents.agents.pending_lane_attach(i);
    let sidewalk_walk = agents.agents.sidewalk_walk(i);
    agents.planned_attach_node[i] = u32::MAX;
    agents.planned_detach_node[i] = u32::MAX;
    agents.planned_attach_lane_id[i] = u32::MAX;
    agents.planned_detach_lane_id[i] = u32::MAX;
    agents.planned_attach_lane_d[i] = 0.0;
    agents.planned_detach_lane_d[i] = 0.0;
    agents.access_flags[i] = 0;
    agents.agents.keep_pending_lane_attach(i, pending_attach);
    agents.agents.keep_sidewalk_walk(i, sidewalk_walk);
}

pub(super) fn validate_loaded_planned_lane_ids(agents: &mut AgentSystem, lane_count: usize) {
    for i in 0..agents.len() {
        // A walk to a lane that does not exist is dropped; the walker looks for its sidewalk
        // again where it stands.
        if agents
            .agents
            .sidewalk_walk(i)
            .is_some_and(|(lane, _)| lane as usize >= lane_count)
        {
            agents.access_flags[i] &= !ACCESS_WALK_TO_SIDEWALK;
            agents.planned_attach_lane_id[i] = u32::MAX;
            agents.planned_attach_lane_d[i] = 0.0;
        }
        if agents.access_flags[i] & ACCESS_PLAN_VALID == 0 {
            if preserve_loaded_network_retry_state_without_graph(agents, i)
                || loaded_departure_backoff(agents, i)
                || loaded_cut_off_backoff(agents, i)
            {
                clear_loaded_access_plan_fields(agents, i);
            } else {
                clear_agent_access_plan(agents, i);
            }
            continue;
        }

        let attach_ok = if matches!(
            agents.transit[i],
            TRANSIT_NETWORK | TRANSIT_INTERSECTION | TRANSIT_ACCESS_INGRESS
        ) {
            true
        } else if agents.access_flags[i] & ACCESS_IMMIGRATION_ORIGIN != 0 {
            agents.planned_attach_lane_id[i] == u32::MAX
        } else {
            agents.planned_attach_lane_id[i] != u32::MAX
                && (agents.planned_attach_lane_id[i] as usize) < lane_count
        };
        // A border destination and a stranded walker (`ROAD-74`) have no exit lane.
        let detach_ok = if agents.access_flags[i]
            & (ACCESS_FREIGHT_BORDER_DESTINATION | ACCESS_WALK_STRANDED)
            != 0
        {
            agents.planned_detach_lane_id[i] == u32::MAX
        } else {
            agents.planned_detach_lane_id[i] != u32::MAX
                && (agents.planned_detach_lane_id[i] as usize) < lane_count
        };

        if !loaded_yard_walk(agents, i) && (!attach_ok || !detach_ok) {
            clear_agent_access_plan(agents, i);
        }
    }
}

// A walker on a walk across the yard (`PARK-40` round W3): its plan has no lane at either end,
// and it walks its place's yard way, derived at load, between the place and the door. O(1).
fn loaded_yard_walk(agents: &AgentSystem, i: usize) -> bool {
    use crate::simulation::parking::ParkingTripPhase;
    agents.transit[i] == TRANSIT_ACCESS_INGRESS
        && agents.transit_mode[i] == MODE_WALK
        && matches!(
            agents.parking_trip[i].phase,
            ParkingTripPhase::WalkToCar | ParkingTripPhase::WalkToDoor
        )
        && crate::simulation::economy::agents::yard_walk_plan(
            agents.access_flags[i],
            agents.planned_attach_lane_id[i],
            agents.planned_detach_lane_id[i],
        )
}

fn preserve_loaded_network_retry_state_without_graph(agents: &AgentSystem, i: usize) -> bool {
    matches!(agents.transit[i], TRANSIT_NETWORK | TRANSIT_INTERSECTION)
        && agents.current_lane_id[i] == usize::MAX
        && agents.current_path[i].is_empty()
        && (agents.next_replan_time[i] > 0.0 || agents.network_replan_failures[i] > 0)
}
