// SPDX-License-Identifier: GPL-3.0-or-later

//! Background simulation command processing and fixed-rate thread loop.

use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use super::frame::{
    FRAME_DT_S, FrameStepReport, crash_summary_from_core, record_crash_phase_for_core,
    run_sim_phase,
};
use super::road_commit::RoadCommitRequest;
use super::road_preview::RoadPreview;
use super::road_tool_context::{RoadToolPublication, RoadToolShared};
use super::snapshot::RenderSnapshot;
use super::state::SimCore;
use super::turnstile::CoreTurnstile;
use crate::debug::{CrashCommand, CrashSimSnapshot};
use crate::nodes::sim::editing::BulldozeTarget;

/// Commands sent from the Godot main thread to the sim background thread.
pub(crate) enum SimCommand {
    /// Update the simulation speed multiplier.
    SetSpeed(f32),
    /// Move the weather to a chosen scenario over a duration in speed-scaled seconds; the
    /// schedule stops.
    SetWeather(crate::simulation::core::weather::WeatherScenario, f64),
    /// Hand the weather to the seeded schedule, or take it away.
    SetWeatherAutomatic(bool),
    /// Update the camera world-space AABB used for agent frustum culling.
    /// Values: (x_min, x_max, z_min, z_max) in world units, padded by ~200 m.
    SetCameraAabb {
        /// Padded world-space XZ bounds.
        bounds: (f32, f32, f32, f32),
        /// Camera XZ, absent only before a renderer has a valid camera.
        camera: Option<godot::prelude::Vector2>,
        /// Camera eye the agents' draw distances measure from, absent as `camera` is.
        eye: Option<godot::prelude::Vector3>,
    },
    /// Show or hide the zoning cell overlay; shown overlays regenerate edited chunks eagerly.
    SetCellOverlayVisible(bool),
    /// Prepare one visible cell chunk using current authority, including while paused.
    PrepareCellChunk {
        /// World-zero spatial chunk address.
        chunk: (i32, i32),
        /// Global terrain payload epoch, advanced by world replacement and loading.
        world_generation: u64,
        /// Releases the bridge's single outstanding request after completion or stale rejection.
        completion: std::sync::mpsc::SyncSender<()>,
    },
    /// Place a new road segment.  Executed in the sim thread so the main thread
    /// never blocks on the expensive lane-rebuild and zoning-obstruction passes.
    AddRoad {
        /// World-space polyline points.
        points: Vec<godot::prelude::Vector3>,
        /// Forward lane count.
        fwd_lanes: i32,
        /// Backward lane count.
        bkw_lanes: i32,
        /// Whether authored endpoints may snap to nearby existing road nodes.
        snap_to_existing_roads: bool,
        /// The stroke's profile at submission (`ROAD-112` round H; the tunnel intent of `ROAD-61`).
        profile: crate::simulation::network::road_edit::RoadProfile,
        /// The road tool's median at submission (`ROAD-80`).
        median: Option<crate::simulation::network::graph::RoadMedian>,
        /// The road tool's kerbside parking at submission (`PARK-05`).
        parking: crate::simulation::network::graph::RoadParking,
        /// The road tool's road-type attributes at submission (`ROAD-101`).
        attributes: crate::simulation::network::road_types::RoadAttributes,
        /// Optional pockets on the new stroke approaches.
        pockets: crate::simulation::network::road_types::RoadTypePockets,
        /// Dispatch timestamp for queue latency, independent of core mutex contention.
        enqueued_at: Instant,
        /// Single nonblocking acknowledgment after acceptance/rollback and query publication.
        completion: std::sync::mpsc::SyncSender<super::road_commit::RoadCommitAck>,
        /// The road tool's synchronous preview of this stroke (`ROAD-68-E`).
        preview: Option<Arc<RoadPreview>>,
    },
    /// Place several road strokes as one transaction and one undo step (`ROAD-112` round F).
    AddRoadBatch {
        /// The strokes in commit order.
        request: super::road_batch::RoadBatchRequest,
        /// Dispatch timestamp for queue latency, independent of core mutex contention.
        enqueued_at: Instant,
        /// Single nonblocking acknowledgment after acceptance/refusal and query publication.
        completion: std::sync::mpsc::SyncSender<super::road_commit::RoadCommitAck>,
    },
    /// Undo the latest authoring operation entirely on the simulation thread; `answer` gets what
    /// it did (round X1: a refusal's reason is shown to the player).
    Undo {
        /// Single nonblocking answer once the undo ran.
        answer: std::sync::mpsc::SyncSender<crate::nodes::sim::undo::UndoOutcome>,
    },
    /// Reapply the latest undone gameplay terrain stroke or paint gesture; `answer` as for undo.
    RedoTerrain {
        /// Single nonblocking answer once the redo ran.
        answer: std::sync::mpsc::SyncSender<crate::nodes::sim::undo::UndoOutcome>,
    },
    /// Delete one previously resolved building or road target on the simulation thread.
    Bulldoze {
        /// Immutable target token captured while the cursor still referenced the object.
        target: BulldozeTarget,
    },
    /// Test hook (`CODE-25`): hold the core, as a long frame would, until another thread waits
    /// for it or `longest` has passed.
    HoldCore {
        /// The longest hold.
        longest: Duration,
        /// Signalled once the core is held.
        held: std::sync::mpsc::SyncSender<()>,
    },
    /// End the thread after the commands queued before this one; the node joins it next.
    Stop,
}

impl SimCore {
    /// Publishes an edit's dirty roadbed pieces to their consumers: the pieces compile and
    /// publish their terrain changes, the changed road chunks are emitted for the render
    /// generation the edit marked, and the road tool's view follows. Parallel rebuilds run in the
    /// shared pool, as every phase under the core lock does (CODE-17); the lock stays on the
    /// caller's thread (`SIM-01`). `O(dirty pieces + changed chunks)`.
    pub(crate) fn finalize_network_render_products(&mut self) -> Option<RoadToolPublication> {
        crate::thread_pools::install(|| {
            self.rebuild_network_surface_terrain_internal();
            self.precompute_road_mesh_data();
            self.publish_road_tool_view()
        })
    }
}

fn record_crash_command_for_core(core: &SimCore, command: CrashCommand) {
    if crate::debug::is_crash_diagnostics_enabled() {
        crate::debug::record_crash_command(command, crash_summary_from_core(core));
    }
}

/// Background simulation thread loop.
///
/// Movement runs at ~60 Hz; queued edits wake the thread independently of that cadence.
/// Movement ticks and structural edits own the core mutex while they execute. Render-facing APIs consume
/// immutable snapshots or use nonblocking acquisition, and snapshot publication occurs
/// after releasing the core mutex. Every acquisition passes `turnstile`, so a thread already
/// waiting for the core gets it before the next frame or edit (`CODE-25`).
pub(crate) fn run_sim_thread(
    core: Arc<Mutex<SimCore>>,
    turnstile: Arc<CoreTurnstile>,
    snapshot: Arc<RwLock<RenderSnapshot>>,
    road_tool: Arc<RoadToolShared>,
    cmd_rx: std::sync::mpsc::Receiver<SimCommand>,
) {
    let target = Duration::from_micros(16_667); // ~60 Hz
    let mut recycled_snapshot = Some(RenderSnapshot::default());
    let mut next_tick = Instant::now();
    let mut ready_command = None;
    // Coalesced controls survive wakes until the next tick or structural-edit snapshot.
    let mut pending_speed = None;
    let mut pending_camera_aabb = None;
    let mut pending_cell_overlay_visible = None;
    let mut pending_weather = None;
    let mut pending_weather_automatic = None;
    let mut adoption_completion: Option<crate::simulation::core::pure_job::JobCompletion> = None;
    // A commit's deferred cell-lot plan, which the next frame adopts (`ROAD-68-G` part 7).
    let mut lots_completion: Option<crate::simulation::core::pure_job::JobCompletion> = None;
    // A commit's parcel book job, adopted with the lots (`PARCEL-06` round W1).
    let mut parcels_completion: Option<crate::simulation::core::pure_job::JobCompletion> = None;

    loop {
        let frame_start = Instant::now();

        // Drain all pending commands — non-blocking.
        let command_start = Instant::now();
        let mut commands_processed = 0_usize;
        let mut set_speed_commands = 0_usize;
        let mut camera_aabb_commands = 0_usize;
        let mut add_road_commands = 0_usize;
        let mut undo_commands = 0_usize;
        let mut bulldoze_commands = 0_usize;
        let mut should_quit = false;
        loop {
            // The command that interrupted the wait must precede newer queued commands.
            match ready_command
                .take()
                .map(Ok)
                .unwrap_or_else(|| cmd_rx.try_recv())
            {
                Ok(SimCommand::SetSpeed(s)) => {
                    commands_processed += 1;
                    set_speed_commands += 1;
                    pending_speed = Some(s);
                }
                Ok(SimCommand::SetCameraAabb {
                    bounds,
                    camera,
                    eye,
                }) => {
                    commands_processed += 1;
                    camera_aabb_commands += 1;
                    pending_camera_aabb = Some((bounds, camera, eye));
                }
                Ok(SimCommand::SetCellOverlayVisible(visible)) => {
                    commands_processed += 1;
                    pending_cell_overlay_visible = Some(visible);
                }
                Ok(SimCommand::SetWeather(scenario, duration_s)) => {
                    commands_processed += 1;
                    pending_weather = Some((scenario, duration_s));
                    pending_weather_automatic = None;
                }
                Ok(SimCommand::SetWeatherAutomatic(automatic)) => {
                    commands_processed += 1;
                    pending_weather_automatic = Some(automatic);
                }
                Ok(SimCommand::PrepareCellChunk {
                    chunk,
                    world_generation,
                    completion,
                }) => {
                    commands_processed += 1;
                    {
                        let mut core = turnstile
                            .take(&core)
                            .expect("simulation core lock poisoned");
                        record_crash_phase_for_core(&core, "cell chunk preparation");
                        run_sim_phase("cell chunk preparation", || {
                            core.prepare_requested_cell_chunk(chunk, world_generation);
                        });
                    }
                    let _ = completion.try_send(());
                }
                Ok(command @ (SimCommand::Undo { .. } | SimCommand::RedoTerrain { .. })) => {
                    commands_processed += 1;
                    undo_commands += 1;
                    let road_snapshot = {
                        let mut core = turnstile
                            .take(&core)
                            .expect("simulation core lock poisoned");
                        record_crash_command_for_core(&core, CrashCommand::Undo);
                        record_crash_phase_for_core(&core, "undo command");
                        let generation_before = core.road_tool_surface_generation;
                        let (outcome, answer) = match command {
                            SimCommand::Undo { answer } => (core.undo_with_outcome(), answer),
                            SimCommand::RedoTerrain { answer } => {
                                (core.redo_with_outcome(), answer)
                            }
                            _ => unreachable!("matched above"),
                        };
                        let _ = answer.try_send(outcome);
                        if outcome != crate::nodes::sim::undo::UndoOutcome::Done {
                            None
                        } else if core.road_tool_surface_generation != generation_before {
                            record_crash_phase_for_core(&core, "undo network finalize");
                            core.finalize_network_render_products()
                        } else {
                            None
                        }
                    };
                    if let Some(query_snapshot) = road_snapshot {
                        road_tool.publish(query_snapshot);
                    }
                }
                Ok(SimCommand::Bulldoze { target }) => {
                    commands_processed += 1;
                    bulldoze_commands += 1;
                    let road_snapshot = {
                        let mut core = turnstile
                            .take(&core)
                            .expect("simulation core lock poisoned");
                        record_crash_command_for_core(&core, CrashCommand::Bulldoze);
                        record_crash_phase_for_core(&core, "bulldoze command");
                        let road_deleted = core
                            .bulldoze_prepared_target_internal(target)
                            .unwrap_or(false);
                        if road_deleted {
                            record_crash_phase_for_core(&core, "bulldoze network finalize");
                            core.finalize_network_render_products()
                        } else {
                            None
                        }
                    };
                    if let Some(query_snapshot) = road_snapshot {
                        road_tool.publish(query_snapshot);
                    }
                }
                Ok(SimCommand::HoldCore { longest, held }) => {
                    commands_processed += 1;
                    let start = Instant::now();
                    let _core = turnstile
                        .take(&core)
                        .expect("simulation core lock poisoned");
                    let _ = held.try_send(());
                    while !turnstile.has_waiter() && start.elapsed() < longest {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                }
                Ok(SimCommand::AddRoad {
                    points,
                    fwd_lanes,
                    bkw_lanes,
                    snap_to_existing_roads,
                    profile,
                    median,
                    parking,
                    attributes,
                    pockets,
                    enqueued_at,
                    completion,
                    preview,
                }) => {
                    commands_processed += 1;
                    add_road_commands += 1;
                    let road_total = Instant::now();
                    let mut edit_metrics =
                        crate::nodes::sim::benchmark::road_edit::RoadEditMetrics {
                            queue_wait_ms: enqueued_at.elapsed().as_secs_f64() * 1000.0,
                            ..Default::default()
                        };
                    let crash_geometry = crate::debug::CrashRoadGeometry::from_points(&points);
                    let lock_wait_start = Instant::now();
                    let road_lock_wait_ms;
                    let outcome = {
                        let mut c = turnstile
                            .take(&core)
                            .expect("simulation core lock poisoned");
                        road_lock_wait_ms = lock_wait_start.elapsed().as_secs_f64() * 1000.0;
                        edit_metrics.lock_wait_ms = road_lock_wait_ms;
                        record_crash_command_for_core(
                            &c,
                            CrashCommand::AddRoad {
                                point_count: points.len(),
                                fwd_lanes,
                                bkw_lanes,
                                snap_to_existing_roads,
                                geometry: crash_geometry,
                            },
                        );
                        let outcome = c.commit_road_with_pockets(
                            RoadCommitRequest {
                                points,
                                fwd_lanes,
                                bkw_lanes,
                                snap_to_existing_roads,
                                profile,
                                median,
                                parking,
                                attributes,
                                preview,
                            },
                            pockets,
                            road_total,
                            edit_metrics,
                        );
                        lots_completion = c.cell_lot_completion();
                        parcels_completion = c.parcel_book_completion();
                        outcome
                    };
                    if let Some(query_snapshot) = outcome.road_snapshot {
                        road_tool.publish(query_snapshot);
                    }
                    if crate::debug::Channel::Perf.enabled() {
                        crate::debug_log!(
                            "perf",
                            "add_road_command total_ms={:.3} lock_wait_ms={:.3} add_internal_ms={:.3} finalize_ms={:.3} surface_and_terrain_ms={:.3} mesh_ms={:.3} snapshot_ms={:.3}",
                            road_total.elapsed().as_secs_f64() * 1000.0,
                            road_lock_wait_ms,
                            outcome.add_internal_ms,
                            outcome.finalize_ms,
                            outcome.surface_ms,
                            outcome.mesh_ms,
                            outcome.snapshot_ms
                        );
                    }
                    let _ = completion.try_send(super::road_commit::RoadCommitAck {
                        committed: outcome.committed,
                        reason: outcome.rejection_reason,
                        detail: outcome.rejection,
                        generation: outcome.generation,
                        refused_stroke: None,
                        pocket_refusals: outcome.pocket_refusals,
                    });
                }
                Ok(SimCommand::AddRoadBatch {
                    request,
                    enqueued_at,
                    completion,
                }) => {
                    commands_processed += 1;
                    add_road_commands += 1;
                    let road_total = Instant::now();
                    let mut edit_metrics =
                        crate::nodes::sim::benchmark::road_edit::RoadEditMetrics {
                            queue_wait_ms: enqueued_at.elapsed().as_secs_f64() * 1000.0,
                            ..Default::default()
                        };
                    let points: Vec<_> = request
                        .strokes
                        .iter()
                        .flat_map(|stroke| stroke.points.iter().copied())
                        .collect();
                    let lock_wait_start = Instant::now();
                    let batch = {
                        let mut c = turnstile
                            .take(&core)
                            .expect("simulation core lock poisoned");
                        edit_metrics.lock_wait_ms =
                            lock_wait_start.elapsed().as_secs_f64() * 1000.0;
                        let first = request.strokes.first();
                        record_crash_command_for_core(
                            &c,
                            CrashCommand::AddRoad {
                                point_count: points.len(),
                                fwd_lanes: first.map_or(0, |stroke| stroke.fwd_lanes),
                                bkw_lanes: first.map_or(0, |stroke| stroke.bkw_lanes),
                                snap_to_existing_roads: first
                                    .is_some_and(|stroke| stroke.snap_to_existing_roads),
                                geometry: crate::debug::CrashRoadGeometry::from_points(&points),
                            },
                        );
                        let batch = c.commit_road_batch(request, road_total, edit_metrics);
                        lots_completion = c.cell_lot_completion();
                        parcels_completion = c.parcel_book_completion();
                        batch
                    };
                    let outcome = batch.outcome;
                    if let Some(query_snapshot) = outcome.road_snapshot {
                        road_tool.publish(query_snapshot);
                    }
                    let _ = completion.try_send(super::road_commit::RoadCommitAck {
                        committed: outcome.committed,
                        reason: outcome.rejection_reason,
                        detail: outcome.rejection,
                        generation: outcome.generation,
                        refused_stroke: batch.refused_stroke,
                        pocket_refusals: outcome.pocket_refusals,
                    });
                }
                Ok(SimCommand::Stop) | Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    should_quit = true;
                    break;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
            }
        }
        let command_ms = command_start.elapsed().as_secs_f64() * 1000.0;
        if should_quit {
            crate::debug::suspend_hang_watchdog();
            return;
        }

        let now = Instant::now();
        // `ROAD-68-G` part 8 (`docs/roads.md` question 58): a commit that deferred its lot plan
        // ends this frame with its edit snapshot, and the tick that adopts the plan comes a
        // frame later rather than at once behind the commit, so the plan has that frame to
        // finish. That tick is the routing hold's, which advances nothing.
        if add_road_commands > 0 && lots_completion.is_some() {
            postpone_sim_tick(&mut next_tick, now, target);
        }
        let tick_due = begin_due_sim_tick(&mut next_tick, now, target);
        let edit_snapshot_due = add_road_commands + undo_commands + bulldoze_commands > 0;
        if !tick_due && !edit_snapshot_due {
            // O(1), allocation-free scheduling on the existing channel. Authoring commands wake
            // immediately, but neither wakeups nor expensive edits create extra movement ticks.
            ready_command = match cmd_rx.recv_timeout(next_tick.saturating_duration_since(now)) {
                Ok(command) => Some(command),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => None,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    crate::debug::suspend_hang_watchdog();
                    return;
                }
            };
            continue;
        }

        // D7 (`ROAD-68-G`): a routing rebuild still running at its adoption frame is waited
        // for here, outside the core lock and the pool, so Godot's acknowledgements and editor
        // calls never queue behind it; the adoption frame then installs the finished result at
        // once.
        if tick_due && let Some(completion) = adoption_completion.take() {
            completion.wait();
        }
        // `ROAD-68-G` part 7: so is a commit's deferred lot plan, which the frame adopts first.
        if tick_due && let Some(completion) = lots_completion.take() {
            completion.wait();
        }
        // And the parcel book's job (`PARCEL-06` round W1). It does not move the tick: it is
        // short beside the lot plan, and the frame waits for it either way.
        if tick_due && let Some(completion) = parcels_completion.take() {
            completion.wait();
        }

        let perf_enabled = crate::debug::Channel::Perf.enabled();
        let lock_wait_ms: f64;
        let mut step = FrameStepReport::default();
        let snapshot_ms: f64;
        let cell_prepare_ms: f64;
        let lock_held_ms: f64;
        let agent_count: i32;
        let pathfind_count: u32;
        let crash_frame_summary: Option<CrashSimSnapshot>;
        let adopted_view;
        let road_tool_land;

        // Tick and build snapshot inside one lock acquisition.
        let new_snapshot = {
            let lock_wait_start = Instant::now();
            let mut core = turnstile
                .take(&core)
                .expect("simulation core lock poisoned");
            lock_wait_ms = lock_wait_start.elapsed().as_secs_f64() * 1000.0;
            let lock_held_start = Instant::now();
            if let Some(speed) = pending_speed.take() {
                core.time.speed_multiplier = speed;
                record_crash_command_for_core(&core, CrashCommand::SetSpeed { speed });
            }
            if let Some((camera_aabb, camera, eye)) = pending_camera_aabb.take() {
                core.camera_aabb = camera_aabb;
                core.render_camera_position = camera;
                core.agent_draw_eye = eye;
                record_crash_command_for_core(
                    &core,
                    CrashCommand::SetCameraAabb {
                        x_min: camera_aabb.0,
                        x_max: camera_aabb.1,
                        z_min: camera_aabb.2,
                        z_max: camera_aabb.3,
                    },
                );
            }
            if let Some(visible) = pending_cell_overlay_visible.take() {
                core.cell_overlay_visible = visible;
            }
            if let Some((scenario, duration_s)) = pending_weather.take() {
                core.weather.choose(scenario, duration_s);
            }
            if let Some(automatic) = pending_weather_automatic.take() {
                core.weather.set_automatic(automatic);
            }
            record_crash_phase_for_core(&core, "sim frame");

            // Publish completed edits immediately, even between movement deadlines. Otherwise
            // network/terrain dirty flags would put the removed queue delay back on the renderer.
            if tick_due {
                step = core.step_frame(FRAME_DT_S);
                adoption_completion = core.transit_network.cch_adoption_completion();
            }
            adopted_view = core.take_adopted_road_tool_view();
            // The land the road tool's hover preview takes, when the frame or an edit changed
            // it (`ZONE-09`).
            road_tool_land = core.refresh_road_tool_land();

            // Edits and ticks publish with their shown cell chunks already regenerated.
            let cell_prepare_start = Instant::now();
            record_crash_phase_for_core(&core, "stale cell chunk preparation");
            run_sim_phase("stale cell chunk preparation", || {
                core.prepare_stale_cell_chunks_internal()
            });
            cell_prepare_ms = cell_prepare_start.elapsed().as_secs_f64() * 1000.0;

            let snapshot_start = Instant::now();
            let available_snapshot = recycled_snapshot.take().unwrap_or_default();
            record_crash_phase_for_core(&core, "snapshot build");
            let snapshot = run_sim_phase("snapshot build", || {
                core.build_snapshot_reusing(available_snapshot)
            });
            snapshot_ms = snapshot_start.elapsed().as_secs_f64() * 1000.0;
            lock_held_ms = lock_held_start.elapsed().as_secs_f64() * 1000.0;
            agent_count = snapshot.agent_count;
            pathfind_count = snapshot.pathfind_count;
            crash_frame_summary = crate::debug::is_crash_diagnostics_enabled()
                .then(|| crash_summary_from_core(&core));
            snapshot
        };

        // The road tool's view of adopted cell lots, published outside the core lock; an edit's
        // newer view published since supersedes it.
        if let Some(publication) = adopted_view {
            road_tool.publish(publication);
        }
        if let Some(land) = road_tool_land {
            road_tool.publish_land(land);
        }

        // Write snapshot — outside the sim lock so render reads are non-blocking.
        let snapshot_write_start = Instant::now();
        let previous_snapshot = new_snapshot.install(&snapshot);
        recycled_snapshot = Some(previous_snapshot);
        let snapshot_write_ms = snapshot_write_start.elapsed().as_secs_f64() * 1000.0;
        let active_ms = frame_start.elapsed().as_secs_f64() * 1000.0;
        if let Some(summary) = crash_frame_summary {
            crate::debug::record_crash_frame(
                summary,
                active_ms,
                command_ms,
                lock_wait_ms,
                lock_held_ms,
                snapshot_ms,
                snapshot_write_ms,
                step.elapsed_minutes,
                step.pending_spawns_executed,
                step.hourly_ticks,
                step.daily_ticks,
                commands_processed,
            );
        }
        let unaccounted_ms =
            (active_ms - command_ms - lock_wait_ms - lock_held_ms - snapshot_write_ms).max(0.0);
        if perf_enabled && (active_ms >= 8.0 || command_ms >= 8.0 || step.elapsed_minutes > 0) {
            crate::debug_log!(
                "perf",
                "sim_frame active_ms={:.3} command_ms={:.3} lock_wait_ms={:.3} lock_held_ms={:.3} pathing_ms={:.3} agent_ms={:.3} minute_ms={:.3} pending_spawn_ms={:.3} hourly_ms={:.3} daily_ms={:.3} lots_wait_ms={:.3} lots_install_ms={:.3} lots_plan_install_ms={:.3} lots_reattach_ms={:.3} lots_repair_ms={:.3} lots_publish_ms={:.3} cell_prepare_ms={:.3} snapshot_ms={:.3} snapshot_write_ms={:.3} unaccounted_ms={:.3} elapsed_minutes={} pending_spawns={} hourly_ticks={} daily_ticks={} agents={} pathfinds={} commands={} set_speed_cmds={} camera_aabb_cmds={} add_road_cmds={} undo_cmds={} bulldoze_cmds={}",
                active_ms,
                command_ms,
                lock_wait_ms,
                lock_held_ms,
                step.pathing_ms,
                step.agent_ms,
                step.minute_ms,
                step.pending_spawn_ms,
                step.hourly_ms,
                step.daily_ms,
                step.lots_wait_ms,
                step.lots.install_ms,
                step.lots.plan_install_ms,
                step.lots.reattach_ms,
                step.lots.repair_ms,
                step.lots.publish_ms,
                cell_prepare_ms,
                snapshot_ms,
                snapshot_write_ms,
                unaccounted_ms,
                step.elapsed_minutes,
                step.pending_spawns_executed,
                step.hourly_ticks,
                step.daily_ticks,
                agent_count,
                pathfind_count,
                commands_processed,
                set_speed_commands,
                camera_aabb_commands,
                add_road_commands,
                undo_commands,
                bulldoze_commands,
            );
        }
    }
}

// Missed wall-clock deadlines never trigger catch-up bursts. Fixed simulation dt remains owned
// by the tick body; this gate only decides when that body may run again.
fn begin_due_sim_tick(next_tick: &mut Instant, now: Instant, interval: Duration) -> bool {
    if now < *next_tick {
        return false;
    }
    *next_tick = now + interval;
    true
}

// The next tick no earlier than one interval after `now`; a later deadline stays.
fn postpone_sim_tick(next_tick: &mut Instant, now: Instant, interval: Duration) {
    *next_tick = (*next_tick).max(now + interval);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_wakes_neither_advance_nor_postpone_sim_ticks() {
        let start = Instant::now();
        let interval = Duration::from_micros(16_667);
        let mut next_tick = start;
        for tick in 0..60 {
            for offset_us in [0, 1, 100, 8_000, 16_666] {
                let now = start + interval * tick + Duration::from_micros(offset_us);
                assert_eq!(
                    begin_due_sim_tick(&mut next_tick, now, interval),
                    offset_us == 0
                );
            }
        }
        assert_eq!(next_tick, start + interval * 60);
    }

    #[test]
    fn slow_road_command_does_not_create_catch_up_ticks() {
        let start = Instant::now();
        let interval = Duration::from_micros(16_667);
        let mut next_tick = start;
        assert!(begin_due_sim_tick(&mut next_tick, start, interval));
        let late = start + interval * 5;
        assert!(begin_due_sim_tick(&mut next_tick, late, interval));
        assert!(!begin_due_sim_tick(&mut next_tick, late, interval));
        assert_eq!(next_tick, late + interval);
    }

    // `ROAD-68-G` part 8: a commit that overran the deadline and deferred its lot plan is not
    // followed by a tick at once; the tick comes a frame after the commit.
    #[test]
    fn a_deferred_lot_plan_moves_the_next_tick_a_frame_past_the_commit() {
        let start = Instant::now();
        let interval = Duration::from_micros(16_667);
        let mut next_tick = start;
        assert!(begin_due_sim_tick(&mut next_tick, start, interval));
        let commit_end = start + interval + Duration::from_millis(1);
        postpone_sim_tick(&mut next_tick, commit_end, interval);
        assert!(!begin_due_sim_tick(&mut next_tick, commit_end, interval));
        assert!(begin_due_sim_tick(
            &mut next_tick,
            commit_end + interval,
            interval
        ));
    }
}
