# SPDX-License-Identifier: GPL-3.0-or-later

## Rain at the listener. The caller supplies the weather and cover each frame.
extends Node

const PREFIX := "weather.rain."
const LAYERS := ["far", "ground", "leaves", "roof"]
const SILENT := 0.002

var _sound: Node
var _rng := RandomNumberGenerator.new()
var _players: Array[AudioStreamPlayer] = []
var _base_db := Vector4.ZERO
var _levels := Vector4.ZERO
var _until_drop := 0.0


func _ready() -> void:
	_sound = get_node_or_null("/root/Sound")
	if _sound == null:
		return
	_rng.randomize()
	for layer in LAYERS:
		var player := AudioStreamPlayer.new()
		add_child(player)
		_players.append(player)
	_sound.bank_reloaded.connect(_reload)


func _exit_tree() -> void:
	for player in _players:
		player.stop()
		player.stream = null


func _reload(changed: PackedStringArray) -> void:
	for i in LAYERS.size():
		if changed.has(PREFIX + LAYERS[i]):
			_players[i].stream = null


func is_heard() -> bool:
	return _levels != Vector4.ZERO


## Cut the last shower short when the player jumps straight to its aftermath.
func stop_shower() -> void:
	if not is_heard():
		return
	_levels = Vector4.ZERO
	_until_drop = 0.0
	for player in _players:
		player.stop()
	_sound.stop("weather.rain.ground_drop")
	_sound.stop("weather.rain.leaves_drop")
	_sound.stop("weather.rain.roof_drop")


## Amount and tree cover range from zero to one. Only the distant bed reaches shelter.
func rain(delta: float, amount: float, place: String, trees: float) -> void:
	if _sound == null or (amount <= 0.0 and _levels == Vector4.ZERO):
		return
	var paused: bool = _sound.simulation_paused()
	var target := Vector4.ZERO
	if amount > 0.0 and not paused:
		match place:
			"open":
				target = Vector4(0.92 - 0.32 * trees, 1.15 - 0.92 * trees, 1.24 * trees, 0)
			"car":
				target = Vector4(0.48 - 0.18 * trees, 0, 0.38 * trees, 1.24 - 0.24 * trees)
			"under":
				target.x = 0.16
			"high":
				target.x = 0.035
		target *= amount
	# 95% of a change in half a second. Let the last shower die away more slowly.
	var rate := 14.0 if paused else (2.1 if amount <= 0.0 else 6.0)
	_levels = _levels.lerp(target, 1.0 - exp(-rate * delta))
	for i in LAYERS.size():
		var player := _players[i]
		if _levels[i] < SILENT and target[i] < SILENT:
			_levels[i] = 0.0
			if player.playing:
				player.stop()
			continue
		# The wash recedes faster than the distinct impacts in a drizzle.
		var gain := _levels[i] * sqrt(_levels[i])
		if player.stream == null:
			var id: String = PREFIX + LAYERS[i]
			player.stream = _sound.loop_stream(id)
			if player.stream == null:
				continue
			var settings: Dictionary = _sound.bank.events[id].settings
			player.bus = settings.bus
			_base_db[i] = settings.volume_db
		player.volume_db = _base_db[i] + linear_to_db(maxf(gain, 0.0001))
		if not player.playing:
			player.play(_rng.randf() * player.stream.get_length())
	if not paused:
		_drops(delta)


func _drops(delta: float) -> void:
	var near := _levels.y + _levels.z + _levels.w
	if near < 0.01:
		_until_drop = 0.0
		return
	# Count expected arrivals, so the spacing follows changes in intensity.
	var roof := 11.0 * _levels.w
	var leaves := 5.0 * _levels.z
	var total := 10.0 * _levels.y + leaves + roof
	_until_drop -= delta * total
	if _until_drop > 0.0:
		return
	_until_drop = 0.18 - 0.82 * log(maxf(_rng.randf(), 0.0001))
	var pick := _rng.randf() * total
	var id := "weather.rain.ground_drop"
	if pick < roof:
		id = "weather.rain.roof_drop"
	elif pick < roof + leaves:
		id = "weather.rain.leaves_drop"
	var level := minf(1.0, pow(near, 0.32)) * _rng.randf_range(0.44, 1.0)
	_sound.play(id, linear_to_db(level))
