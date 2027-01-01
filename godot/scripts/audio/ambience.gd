# SPDX-License-Identifier: GPL-3.0-or-later

## The ambience mixer (`SOUND-01`): looping layers whose levels follow what is around the
## camera and how far it is zoomed out. A child of `Sound`.
##
## Every looping event under `ambience/<place>/<layer>` is a layer. The place says what it
## follows: `forest`, `water` and `city` the share of forest, water and buildings in the square
## around the focus (`SimulationNode.get_ambience_sample`), `water` out where it holds almost nothing
## else, `trees` the forest's share too, heard already from a few trees, and `open` what is left:
## fields and meadows. `shore` follows the metres from the focus to the closest water and is heard from its side
## (`SimulationNode.get_water_near`). `homes`, `shops` and `industry` use
## distance from the active camera to nearby walls (`SimulationNode.get_building_hum`).
## `sky` follows the camera's height alone.
## The layer says how it follows the zoom: `far` layers come in as the camera pulls back, `sky`
## layers are there only high up, and every other layer is a near layer that fades as the
## camera pulls back. A `birds` layer is a near layer silent at night and in the rain. The rain has its own mixer (rain_sounds.gd), told here where it is heard. A layer's level is its event's volume_db plus the mix's gain, eased over
## EASE_S so a pan or a zoom never jumps. Layers play only while a world is loaded.
extends Node

const RainSounds := preload("res://scripts/audio/rain_sounds.gd")
const HomeSounds := preload("res://scripts/audio/home_sounds.gd")
## The eye this far over the ground hears the rain from above, and this far under it from a tunnel.
const RAIN_HIGH_M := 160.0
const RAIN_UNDER_M := 1.0

## How each kind of layer follows the camera distance; every ramp follows the distance's
## logarithm. Near layers fade out between NEAR_FADE_M. Far layers come in over FAR_IN_M, and
## like the sky, fade out over HIGH_FADE_M: far enough out the world goes quiet, as if leaving
## the air. The sky is a faint hush that is there only while the camera is high.
const NEAR_FADE_M := Vector2(100.0, 1500.0)
const FAR_IN_M := Vector2(250.0, 1500.0)
const SKY_IN_M := Vector2(400.0, 2000.0)
const HIGH_FADE_M := Vector2(3500.0, 15000.0)
const SKY_LEVEL := 0.5
## The local mix follows the eye faster than the wide landscape follows the focus.
const HUM_INTERVAL_S := 0.125
const HUM_EASE_S := 0.55
const HUM_HOLD_S := 0.5
## Place -> index of its share in the ground sample.
const PLACE_SAMPLE := {"forest": 0, "water": 1, "shore": 1, "city": 2, "trees": 0, "homes": 3, "shops": 4, "industry": 5}
## The zoom shown by the console runs from 0 at ZOOM_SPAN_M.x to 1 at ZOOM_SPAN_M.y.
const ZOOM_SPAN_M := Vector2(100.0, 40000.0)
const SAMPLE_INTERVAL_S := 0.5
## The square sampled around the focus grows with the distance, within these bounds.
const MIN_SPAN_M := 200.0
const MAX_SPAN_M := 1024.0
const EASE_S := 1.5
## The shore is heard this far from the focus, and farther by this share of the camera's distance.
const SHORE_REACH_M := 35.0
const SHORE_REACH_BY_VIEW := 0.6
## Water in this share of the ways around sounds in full, a pond or a brook in fewer for less.
const SHORE_WHOLE := 0.4
const SHORE_INTERVAL_S := 0.15
## Over the same ground the water is asked for only so often, for a lake dug or drained meanwhile.
const SHORE_AGAIN_S := 2.0
## How far to one side the shore goes at most, and the metres at which it is there.
const SHORE_PAN := 0.7
const SHORE_PAN_FROM_M := 8.0
const SHORE_BUS := "AmbienceShore"
const SILENT_DB := -80.0
## A place's level against its share of the ground: a thin forest is already clearly heard.
const COVER_CURVE := 0.5
## A smaller change of a layer's volume is not passed on.
const HEARD_DB := 0.01
## Trees are heard in full from this share of the ground, and make way for the forest's own air after it.
const TREES_WHOLE := 0.12
## Open water is heard from this share of the ground to that one, and the shore less by as much.
const OPEN_WATER := Vector2(0.55, 0.95)
## Birds fall quiet as the sun goes from the first height to the second, in degrees.
const BIRDS_SUN_DEG := Vector2(3.0, -4.0)

var _sound: Node
var _players := {}            # id -> AudioStreamPlayer
var _layers := {}             # id -> its place, its layer and its place's sample (PLACE_SAMPLE, or -1)
var _targets := {}            # id -> target gain, linear
var _gains := {}              # id -> current gain, linear
var _sample := PackedFloat32Array([0.0, 0.0, 0.0, 0.0, 0.0, 0.0])
var _sample_elapsed := SAMPLE_INTERVAL_S
var _hum_elapsed := HUM_INTERVAL_S
var _hum_age := 0.0
var _needs_ground := false
var _needs_hum := false
var _zoom := 0.0
var _distance := 100.0
var _active := false
var _rain: RainSounds
var _homes: HomeSounds
var _hour := 12.0
var _sun_deg := 90.0
var _raining := 0.0
var _height := 0.0
var _birds := 1.0
var _birds_hushed := 0.0
var _shore := 0.0
var _shore_side := 0.0
var _shore_elapsed := SHORE_INTERVAL_S
# The closest water as last asked for, where that was (the focus and the reach) and how long ago.
var _water := Vector4(0.0, 0.0, -1.0, 0.0)
var _water_at := Vector3.INF
var _water_age := 0.0
var _panner: AudioEffectPanner
# How much of the mix a louder sound hides, and how much it was told to this frame.
var _drowned := 0.0
var _drown_target := 0.0

func setup(sound: Node) -> void:
	_sound = sound
	process_mode = Node.PROCESS_MODE_ALWAYS
	_sound.bank_reloaded.connect(_on_bank_reloaded)
	_rain = RainSounds.new()
	add_child(_rain)
	_homes = HomeSounds.new()
	_homes.setup(sound)
	add_child(_homes)

## A sound by the listener hides this share of the ambience, 0 to 1. Told every frame it lasts.
func drown(share: float) -> void:
	_drown_target = maxf(_drown_target, clampf(share, 0.0, 1.0))

## The share of the ground round the view that is forest, 0 to 1.
func woods() -> float:
	return clampf(_sample[0], 0.0, 1.0)

## Whoever drives past the birds loses this share of their song, 0 to 1. Told every frame it lasts.
func hush_birds(share: float) -> void:
	_birds_hushed = clampf(share, 0.0, 1.0)

## Ground cover and nearby building gains, zoom in [0, 1] (0 near, 1 far) and each
## layer's current gain in dB, for the console and the playground.
func state() -> Dictionary:
	var gains := {}
	for id in _gains.keys():
		gains[id] = linear_to_db(maxf(_gains[id], 0.00001)) if _gains[id] > 0.0 else -INF
	return {"active": _active, "sample": _sample, "zoom": _zoom, "distance": _distance, "gains": gains}

func _process(delta: float) -> void:
	var simulation := _simulation()
	var camera := get_viewport().get_camera_3d() if get_viewport() != null else null
	var world := simulation != null and camera != null and camera.has_method("get_view_state")
	if world != _active:
		_active = world
		if _active:
			_rebuild_layers(PackedStringArray())
		else:
			_stop_layers()
	if not _active:
		_rain.rain(delta, 0.0, "open", 0.0)
		return
	_hear_rain(delta, simulation, camera.global_position)
	_homes.live(delta, simulation, camera.global_position, _height, _hour, _sun_deg, _raining > 0.0 or _drowned > 0.5)
	var view: PackedFloat32Array = camera.get_view_state()
	var distance := maxf(view[5], 1.0) if view.size() >= 6 else NEAR_FADE_M.x
	var focus := Vector2(view[0], view[2]) if view.size() >= 3 else Vector2.ZERO
	_distance = distance
	_zoom = _rise(distance, ZOOM_SPAN_M)
	_sample_elapsed += delta
	if (_needs_ground or _rain.is_heard()) and _sample_elapsed >= SAMPLE_INTERVAL_S:
		_sample_elapsed = 0.0
		var span := clampf(distance * 1.5, MIN_SPAN_M, MAX_SPAN_M)
		var fresh: PackedFloat32Array = simulation.get_ambience_sample(focus, span)
		# Empty while the simulation holds the core: the last sample stays.
		if fresh.size() >= 3:
			for i in 3:
				_sample[i] = fresh[i]
	_shore_elapsed += delta
	if _panner != null and _shore_elapsed >= SHORE_INTERVAL_S:
		_shore_elapsed = 0.0
		var reach := SHORE_REACH_M + distance * SHORE_REACH_BY_VIEW
		var right := Vector2(camera.global_basis.x.x, camera.global_basis.x.z).normalized()
		_water_age += SHORE_INTERVAL_S
		if _water_at != Vector3(focus.x, focus.y, reach) or _water_age >= SHORE_AGAIN_S:
			_water_at = Vector3(focus.x, focus.y, reach)
			_water_age = 0.0
			_water = simulation.get_water_near(focus, reach)
		_hear_shore(_water, reach, right)
	if _needs_hum:
		_hum_elapsed += delta
		_hum_age += delta
		if _hum_elapsed >= HUM_INTERVAL_S:
			_hum_elapsed = 0.0
			var levels: Vector3 = simulation.get_building_hum(camera.global_position)
			# Keep a recent sample across a busy tick, but never leave a hum stuck on.
			if levels.x >= 0.0:
				_hum_age = 0.0
				for i in 3:
					_sample[3 + i] = levels[i]
			elif _hum_age >= HUM_HOLD_S:
				for i in 3:
					_sample[3 + i] = 0.0
	_mix(delta)

# The closest water: x and y its direction, z its metres, w its share of the ways around.
func _hear_shore(water: Vector4, reach: float, right: Vector2) -> void:
	_shore = shore_level(water.z, reach, water.w)
	_shore_side = Vector2(water.x, water.y).dot(right) * clampf(water.z / SHORE_PAN_FROM_M, 0.0, 1.0) * SHORE_PAN

func _hear_rain(delta: float, simulation: Node, eye: Vector3) -> void:
	var lighting := simulation.get_node_or_null("../SceneLighting")
	_height = eye.y - simulation.get_world_surface_height(Vector2(eye.x, eye.z))
	_raining = 0.0
	if lighting != null:
		_hour = lighting.current_hour
		_sun_deg = lighting.current_sun_elevation_deg
		_raining = 0.0 if lighting.after_rain else lighting.rain
		_birds = birds_level(lighting.current_sample().sun_elevation_deg,
			_raining)
	if lighting != null and lighting.after_rain:
		_rain.stop_shower()
		return
	var amount: float = lighting.rain if lighting != null else 0.0
	var place := "open"
	if amount > 0.0:
		var input := simulation.get_node_or_null("../InputManager")
		if _height < -RAIN_UNDER_M:
			place = "under"
		elif _height > RAIN_HIGH_M:
			place = "high"
		elif input != null and input.drive_mode != null and input.drive_mode.is_inside():
			place = "car"
	_rain.rain(delta, amount, place, clampf(_sample[0], 0.0, 1.0))

func _mix(delta: float) -> void:
	var high := 1.0 - _rise(_distance, HIGH_FADE_M)
	var near := 1.0 - _rise(_distance, NEAR_FADE_M)
	var far := _rise(_distance, FAR_IN_M) * high
	var sky := SKY_LEVEL * _rise(_distance, SKY_IN_M) * high
	var blend := 1.0 - exp(-delta * 3.0 / EASE_S)
	var hum_blend := 1.0 - exp(-delta * 3.0 / HUM_EASE_S)
	_drowned = lerpf(_drowned, _drown_target, hum_blend)
	_drown_target = 0.0
	var birds := _birds * (1.0 - _birds_hushed)
	_birds_hushed = 0.0
	for id: String in _players:
		var place: String = _layers[id][0]
		var layer: String = _layers[id][1]
		var index: int = _layers[id][2]
		var local := index >= 3
		var target: float
		if local:
			# These are already distance-attenuated linear gains, independent of orbit zoom.
			target = _sample[index]
		elif place == "sky":
			target = sky
		else:
			var cover := cover_level(place, _sample[index]) if index >= 0 else 1.0
			if place == "open":
				cover = cover_level(place, 1.0 - _sample[0] - _sample[1] - _sample[2])
			elif place == "shore":
				cover = _shore * (1.0 - cover_level("water", _sample[index]))
			target = cover * (far if layer == "far" else near) * (birds if layer == "birds" else 1.0)
		_targets[id] = target
		var gain := lerpf(_gains.get(id, 0.0), target, hum_blend if local or place == "shore" else blend)
		_gains[id] = gain
		var player: AudioStreamPlayer = _players[id]
		var base: float = _sound.bank.events[id].settings.volume_db
		var volume := base + linear_to_db(gain * (1.0 - _drowned)) if gain > 0.0001 else SILENT_DB
		if absf(player.volume_db - volume) > HEARD_DB:
			player.volume_db = volume
		if local and player.stream_paused != (gain <= 0.0001):
			player.stream_paused = gain <= 0.0001

	if _panner != null:
		_panner.pan = lerpf(_panner.pan, _shore_side, hum_blend)

## How loud the shore is `metres` from the closest water, with water in `share` of the ways around.
static func shore_level(metres: float, reach: float, share: float) -> float:
	if metres < 0.0 or metres >= reach:
		return 0.0
	return pow(1.0 - metres / reach, 2.0) * sqrt(clampf(share / SHORE_WHOLE, 0.0, 1.0))

## How loud a place is for its share of the ground.
static func cover_level(place: String, share: float) -> float:
	share = clampf(share, 0.0, 1.0)
	if place == "water":
		return smoothstep(OPEN_WATER.x, OPEN_WATER.y, share)
	if place == "trees":
		return sqrt(minf(share / TREES_WHOLE, 1.0)) * (1.0 - share)
	return pow(share, COVER_CURVE)

## How much the birds sing under a sun this high, in rain from 0 to 1.
static func birds_level(sun_deg: float, rain: float) -> float:
	return smoothstep(BIRDS_SUN_DEG.y, BIRDS_SUN_DEG.x, sun_deg) * (1.0 - clampf(rain * 2.0, 0.0, 1.0))

## 0 at or below range.x, 1 at or above range.y, smooth between on the distance's logarithm.
static func _rise(distance: float, range_m: Vector2) -> float:
	return smoothstep(log(range_m.x), log(range_m.y), log(maxf(distance, 0.001)))

func _on_bank_reloaded(changed: PackedStringArray) -> void:
	if _active:
		_rebuild_layers(changed)

## Starts a player for every looping ambience event, and restarts the ones in `changed` (all
## of them when it is empty) with their current file.
func _rebuild_layers(changed: PackedStringArray) -> void:
	var wanted := {}
	for id: String in _sound.bank.ids():
		var event: Dictionary = _sound.bank.events[id]
		if id.begins_with("ambience.") and event.settings.loop:
			wanted[id] = event
	for id in _players.keys():
		if not wanted.has(id) or changed.is_empty() or changed.has(id):
			_players[id].queue_free()
			_players.erase(id)
			_layers.erase(id)
			if not wanted.has(id):
				_gains.erase(id)
				_targets.erase(id)
	_needs_ground = false
	_needs_hum = false
	for id: String in wanted.keys():
		var index: int = PLACE_SAMPLE.get(id.get_slice(".", 1), -1)
		_needs_ground = _needs_ground or (index >= 0 and index < 3) or id.begins_with("ambience.open.")
		_needs_hum = _needs_hum or index >= 3
		if _players.has(id):
			continue
		var stream: AudioStream = _sound.loop_stream(id)
		if stream == null:
			continue
		var player := AudioStreamPlayer.new()
		player.name = "Ambience_" + id.replace(".", "_")
		player.stream = stream
		player.bus = wanted[id].settings.bus
		if id.begins_with("ambience.shore."):
			player.bus = _shore_bus(player.bus)
		player.volume_db = SILENT_DB
		add_child(player)
		# Each layer starts at a different point of its loop, so layers cut from one recording
		# never line up.
		player.play(randf() * stream.get_length())
		_players[id] = player
		_layers[id] = [id.get_slice(".", 1), id.get_slice(".", 2), index]

# The loops are stereo, so the shore gets a bus of its own that leans to the water's side.
func _shore_bus(into: StringName) -> StringName:
	var index := AudioServer.get_bus_index(SHORE_BUS)
	if index < 0:
		index = AudioServer.bus_count
		AudioServer.add_bus(index)
		AudioServer.set_bus_name(index, SHORE_BUS)
		AudioServer.add_bus_effect(index, AudioEffectPanner.new())
	AudioServer.set_bus_send(index, into)
	_panner = AudioServer.get_bus_effect(index, 0)
	return SHORE_BUS

func _stop_layers() -> void:
	for player: AudioStreamPlayer in _players.values():
		player.stop()
		player.stream = null
		player.queue_free()
	_players.clear()
	_layers.clear()
	_gains.clear()
	_targets.clear()
	_sample.fill(0.0)
	_shore = 0.0
	_water_at = Vector3.INF
	_sample_elapsed = SAMPLE_INTERVAL_S
	_hum_elapsed = HUM_INTERVAL_S
	_hum_age = 0.0

func _exit_tree() -> void:
	_stop_layers()

func _simulation() -> Node:
	var scene := get_tree().current_scene if get_tree() != null else null
	if scene == null:
		return null
	var simulation := scene.get_node_or_null("SimulationNode")
	return simulation if simulation != null and simulation.has_method("get_ambience_sample") else null
