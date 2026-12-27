# SPDX-License-Identifier: GPL-3.0-or-later

## Footsteps and the odd human sound for the walkers nearest the listener (`SOUND-01`), a child
## of agents.gd fed its drawn walker buffers.
##
## Rust methods called: nearest_agent_rows(), get_step_ground().
## Up to POOL_SIZE walkers nearest the camera are followed. A walker's drawn walk cycle
## (its phase, custom data x, 0 to 1) has two steps, at phase 0 and 0.5; each time a followed
## walker's phase passes one, the step of the ground there plays (`step_event`), so the steps keep time with
## the legs and a standing walker makes none. Walkers carry no id here, so each update a walker
## is taken for the one followed nearest where it was. Now and then (RANDOM_VOICE_S apart) one
## of them yawns, sighs or coughs (`world.walker_voice`). Everything is heard only close up
## (SILENT_FROM_M of camera distance) and falls silent while the city is paused.
extends Node

const POOL_SIZE := 10
## Walker buckets on foot, one per figure (agents.gd `walker_mmis`).
const FIGURE_COUNT := 4
const UPDATE_INTERVAL_S := 1.0 / 30.0
const ROW := 17
const PHASE_AT := 12
## Actual distance to a pedestrian, in metres. A shallow view can look far past them.
const SILENT_FROM_M := Vector2(12.0, 45.0)
## A walker is taken for a followed one when it is this close to where that one was.
const MATCH_M := 1.5
## A phase jump larger than this is a new walker or a skipped frame, not steps.
const MAX_PHASE_STEP := 0.45
## Seconds between two walker voices, drawn at random between these.
const RANDOM_VOICE_S := Vector2(20.0, 60.0)
const STEP_EVENT := "world.footstep"
## A foot this far under water splashes.
const WET_M := 0.04
const VOICE_EVENT := "world.walker_voice"

var _sound: Node
var _followed: Array[Dictionary] = []    # {position: Vector3, phase: float}
var _elapsed := UPDATE_INTERVAL_S
var _last_update_us := 0
var _voice_in_s := 0.0
var _rng := RandomNumberGenerator.new()

func _ready() -> void:
	_sound = get_node_or_null("/root/Sound")
	_rng.randomize()
	_voice_in_s = _rng.randf_range(RANDOM_VOICE_S.x, RANDOM_VOICE_S.y)

## One step, from agents.gd's frame with its drawn walker buffers.
func update(simulation_node: Object, walker_buffers: Dictionary) -> void:
	if _sound == null:
		return
	var now := Time.get_ticks_usec()
	var delta := clampf((now - _last_update_us) / 1_000_000.0, 0.0, 0.25) if _last_update_us > 0 else 0.0
	_last_update_us = now
	_elapsed += delta
	if _elapsed < UPDATE_INTERVAL_S:
		return
	var step := _elapsed
	_elapsed = 0.0
	var height: float = _sound.camera_height()
	if height >= SILENT_FROM_M.y or _sound.simulation_paused():
		_followed.clear()
		return
	var eye: Vector3 = _sound.listener_position()
	# Only those on foot: cyclists take no steps (their buckets come after the figures').
	var on_foot := {}
	for bucket: int in walker_buffers:
		if bucket < FIGURE_COUNT:
			on_foot[bucket] = walker_buffers[bucket]
	var rows: PackedFloat32Array = simulation_node.nearest_agent_rows(
		on_foot, eye, SILENT_FROM_M.y, POOL_SIZE)
	for at in steps(rows):
		_play_near(step_event(simulation_node, at, false), at, eye, height)
	_voice_in_s -= step
	if _voice_in_s <= 0.0 and not _followed.is_empty():
		_voice_in_s = _rng.randf_range(RANDOM_VOICE_S.x, RANDOM_VOICE_S.y)
		var who: Dictionary = _followed[_rng.randi() % _followed.size()]
		_play_near(VOICE_EVENT, who.position + Vector3(0.0, 1.6, 0.0), eye, height)

## The step heard at `at`. The soil is named for the forest it would carry, in the open too, so only
## `in_stand` (among trees) is it the forest floor; every other open ground is soft as grass.
static func step_event(simulation_node: Object, at: Vector3, in_stand: bool) -> String:
	if not simulation_node.has_method("get_step_ground"):
		return STEP_EVENT
	if simulation_node.has_method("get_camera_water_surface_at"):
		var water: float = simulation_node.get_camera_water_surface_at(Vector2(at.x, at.z))
		if is_finite(water) and water - at.y > WET_M:
			return STEP_EVENT + "_water"
	var kind: String = simulation_node.get_step_ground(at)
	if kind == "road" or kind == "gravel":
		return STEP_EVENT + ("_gravel" if kind == "gravel" else "")
	return STEP_EVENT + ("_forest" if in_stand and kind.ends_with("_forest") else "_grass")

func _play_near(id: String, at: Vector3, eye: Vector3, height: float) -> void:
	var distance := maxf(height, eye.distance_to(at))
	var gain := 1.0 - smoothstep(SILENT_FROM_M.x, SILENT_FROM_M.y, distance)
	if gain > 0.0001:
		_sound.play_at(id, at, linear_to_db(gain), SILENT_FROM_M.x)

## Follows the walkers in `rows` (ROW floats each) and returns where a step fell since the last
## update: one per step phase (0 or 0.5) a followed walker's phase passed.
func steps(rows: PackedFloat32Array) -> Array[Vector3]:
	var out: Array[Vector3] = []
	var next: Array[Dictionary] = []
	var taken := {}
	for w in rows.size() / ROW:
		var at := Vector3(rows[w * ROW + 3], rows[w * ROW + 7], rows[w * ROW + 11])
		var phase := fposmod(rows[w * ROW + PHASE_AT], 1.0)
		var best := -1
		var best_d := MATCH_M
		for f in _followed.size():
			if taken.has(f):
				continue
			var d: float = _followed[f].position.distance_to(at)
			if d < best_d:
				best = f
				best_d = d
		if best >= 0:
			taken[best] = true
			var was: float = _followed[best].phase
			var moved := fposmod(phase - was, 1.0)
			if moved > 0.0 and moved <= MAX_PHASE_STEP:
				# Steps at phase 0 and 0.5: count the half cycles passed.
				if floori((was + moved) * 2.0) > floori(was * 2.0):
					out.append(at)
		next.append({"position": at, "phase": phase})
	_followed = next
	return out
