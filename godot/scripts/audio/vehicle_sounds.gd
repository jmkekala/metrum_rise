# SPDX-License-Identifier: GPL-3.0-or-later

## Engine sound for the vehicles nearest the listener (`SOUND-01`), a child of
## agents.gd beside the headlights and fed the same drawn car buffers.
##
## Rust method called: nearest_agent_rows().
## A fixed pool shares `world.car` and `world.truck` across the nearest drawn vehicles. The
## catalogue identifies trucks. A voice follows the nearest vehicle of the same kind to its
## last position. New arrivals take free voices. Departing vehicles fade out. A
## voice's pitch and level follow its car's speed, so a car pulling away rises and a queue idles
## low. The pool hears within a radius that grows with the camera distance and falls silent
## once the camera is high enough that single cars no longer matter, while the city is paused,
## and when the agent frame stops feeding it.
extends Node3D

const POOL_SIZE := 8
const UPDATE_INTERVAL_S := 0.05
## A row of nearest_agent_rows: the 16-float drawn row, then the bucket key.
const ROW := 17
## Ground radius under a vertical orbit. The query also includes the distance to the ground.
const RADIUS_SHARE := 0.8
const RADIUS_BOUNDS_M := Vector2(60.0, 250.0)
## Camera distances over which the engines fade out.
const SILENT_FROM_M := Vector2(350.0, 800.0)
## Without an update for this long (the agent frame stopped) the voices fade out.
const STALE_S := 0.3
## A car is taken for a voice's own when it is this close to where the voice's car would be.
const MATCH_M := 6.0
## Engine attenuation is in metres from the eye, independent of orbit pitch and zoom.
const ENGINE_UNIT_M := 12.0
## Speed (m/s) at which the pitch and level reach their top.
const TOP_SPEED := 22.0
const PITCH_RANGE := Vector2(0.8, 1.5)
const LEVEL_RANGE := Vector2(0.35, 1.0)
const FADE_S := 0.35
const CAR := "world.car"
const TRUCK := "world.truck"

class Voice:
	var player: AudioStreamPlayer3D
	var position := Vector3.ZERO
	var speed := 0.0
	var has_car := false
	var is_truck := false
	var base_db := 0.0
	var gain := 0.0
	var target := 0.0

var _voices: Array[Voice] = []
var _elapsed := UPDATE_INTERVAL_S
var _truck_buckets := PackedByteArray()
var _car_stream: AudioStream
var _truck_stream: AudioStream
var _sound: Node
var _last_update_us := 0

func _ready() -> void:
	_sound = get_node_or_null("/root/Sound")
	if _sound == null:
		return
	_sound.bank_reloaded.connect(_on_bank_reloaded)
	_on_bank_reloaded(PackedStringArray())
	for i in POOL_SIZE:
		var voice := Voice.new()
		voice.player = AudioStreamPlayer3D.new()
		voice.player.name = "Car%d" % i
		voice.player.attenuation_model = AudioStreamPlayer3D.ATTENUATION_INVERSE_DISTANCE
		voice.player.doppler_tracking = AudioStreamPlayer3D.DOPPLER_TRACKING_DISABLED
		voice.player.unit_size = ENGINE_UNIT_M
		voice.player.max_distance = SILENT_FROM_M.y
		add_child(voice.player)
		_voices.append(voice)

func _exit_tree() -> void:
	for voice in _voices:
		voice.player.stop()
		voice.player.stream = null

## Bucket keys change with the catalogue. All detail tiers of one look share an engine.
func set_models(looks: Array, tiers: int) -> void:
	_truck_buckets.resize(looks.size() * tiers)
	for look in looks.size():
		for tier in tiers:
			_truck_buckets[look * tiers + tier] = int(looks[look]["is_truck"])

func _is_truck(rows: PackedFloat32Array, c: int) -> bool:
	var bucket := int(rows[c * ROW + ROW - 1])
	return bucket >= 0 and bucket < _truck_buckets.size() and _truck_buckets[bucket] != 0

## One step of the pool, from agents.gd's frame with its drawn car buffers.
func update(simulation_node: Object, car_buffers: Dictionary) -> void:
	if _sound == null:
		return
	var now := Time.get_ticks_usec()
	_elapsed += clampf((now - _last_update_us) / 1_000_000.0, 0.0, 0.25) if _last_update_us > 0 else 0.0
	_last_update_us = now
	if _elapsed < UPDATE_INTERVAL_S:
		return
	var step := _elapsed
	_elapsed = 0.0
	var distance: float = _sound.camera_distance()
	if distance < SILENT_FROM_M.y and not _sound.simulation_paused():
		var ground := clampf(distance * RADIUS_SHARE, RADIUS_BOUNDS_M.x, RADIUS_BOUNDS_M.y)
		var radius := sqrt(distance * distance + ground * ground)
		var rows: PackedFloat32Array = simulation_node.nearest_agent_rows(
			car_buffers, _sound.listener_position(), radius, POOL_SIZE)
		_follow(rows, step)
	_place()

func _process(delta: float) -> void:
	if _sound == null:
		return
	var distance: float = _sound.camera_distance()
	var running: bool = not _sound.simulation_paused() \
		and (Time.get_ticks_usec() - _last_update_us) / 1_000_000.0 < STALE_S
	var audible := 1.0 - smoothstep(SILENT_FROM_M.x, SILENT_FROM_M.y, distance) if running else 0.0
	_mix(delta, audible)

# Gives each car (ROW floats: the 3x4 transform, its origin at 3, 7, 11, the custom data, the
# bucket key) a voice: the one whose car was nearest it, or a free one.
func _follow(rows: PackedFloat32Array, step: float) -> void:
	var taken := {}
	var fresh: Array[int] = []
	for c in rows.size() / ROW:
		var at := _origin(rows, c)
		var truck := _is_truck(rows, c)
		var best := -1
		var best_d := INF
		for v in _voices.size():
			var voice := _voices[v]
			if not voice.has_car or voice.is_truck != truck or taken.has(v):
				continue
			var d := voice.position.distance_to(at)
			if d < MATCH_M + voice.speed * step * 1.5 and d < best_d:
				best = v
				best_d = d
		if best < 0:
			fresh.append(c)
			continue
		taken[best] = true
		var voice := _voices[best]
		voice.speed = lerpf(voice.speed, best_d / maxf(step, 0.001), 0.5)
		voice.position = at
	for v in _voices.size():
		if not taken.has(v):
			_voices[v].has_car = false
	for c in fresh:
		for v in _voices.size():
			var voice := _voices[v]
			if taken.has(v) or voice.has_car:
				continue
			taken[v] = true
			voice.has_car = true
			voice.is_truck = _is_truck(rows, c)
			_bind_engine(voice)
			voice.position = _origin(rows, c)
			voice.speed = TOP_SPEED * 0.4
			voice.gain = 0.0
			break

static func _origin(rows: PackedFloat32Array, c: int) -> Vector3:
	return Vector3(rows[c * ROW + 3], rows[c * ROW + 7], rows[c * ROW + 11])

func _place() -> void:
	for voice in _voices:
		voice.player.global_position = voice.position
		var pace := clampf(voice.speed / TOP_SPEED, 0.0, 1.0)
		voice.player.pitch_scale = lerpf(PITCH_RANGE.x, PITCH_RANGE.y, pace)
		voice.target = lerpf(LEVEL_RANGE.x, LEVEL_RANGE.y, pace) if voice.has_car else 0.0

func _mix(delta: float, audible: float) -> void:
	var blend := 1.0 - exp(-delta / FADE_S)
	for voice in _voices:
		voice.gain = lerpf(voice.gain, voice.target * audible, blend)
		var player := voice.player
		if voice.gain < 0.002 and (not voice.has_car or audible <= 0.0):
			if player.playing:
				player.stop()
			continue
		# A close pass must never undo the speed, pause or distance fade.
		player.volume_db = voice.base_db + linear_to_db(maxf(voice.gain, 0.0001))
		player.max_db = player.volume_db
		if not player.playing:
			if player.stream == null:
				continue
			# Each voice starts at its own point of the loop, so the cars never drone in unison.
			player.play(randf() * player.stream.get_length())

# Resolve the stream and mix settings on assignment or reload, outside the per-frame mix.
# A workshop without a truck loop still has the shared car engine.
func _bind_engine(voice: Voice) -> void:
	var truck := voice.is_truck and _truck_stream != null
	var stream := _truck_stream if truck else _car_stream
	var id := TRUCK if truck else CAR
	if voice.player.stream != stream:
		voice.player.stop()
		voice.player.stream = stream
	if stream != null:
		var settings: Dictionary = _sound.bank.events[id].settings
		voice.player.bus = settings.bus
		voice.base_db = settings.volume_db

func _on_bank_reloaded(changed: PackedStringArray) -> void:
	if not changed.is_empty() and not changed.has(CAR) and not changed.has(TRUCK):
		return
	if changed.is_empty() or changed.has(CAR):
		_car_stream = _sound.loop_stream(CAR)
	if changed.is_empty() or changed.has(TRUCK):
		_truck_stream = _sound.loop_stream(TRUCK)
	for voice in _voices:
		_bind_engine(voice)
