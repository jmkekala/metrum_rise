# SPDX-License-Identifier: GPL-3.0-or-later

## Vehicle mixer checks and optional headless recordings through the World bus.
extends SceneTree

const Sounds := preload("res://scripts/audio/drive_sounds.gd")
const Obstacles := preload("res://scripts/tools/drive_obstacles.gd")
const Gears := preload("res://scripts/tools/drive_gears.gd")
const Helicopter := preload("res://scripts/tools/helicopter_body.gd")


class Car extends Node3D:
	const MAX_TURN_RATE := 1.9
	var simulation_node := self
	var speed := 0.0
	var heading := 0.0
	var car_position := Vector3.ZERO
	var yaw_rate := 0.0
	var _braking := false
	var on_gravel := false
	var water := -INF
	var top := 0.0
	var ground := "meadow"

	func skid() -> float: return 0.0
	func sideways() -> float: return 0.0
	func camera_reach() -> float: return 1.0
	func get_world_surface_height(_at: Vector2) -> float: return top
	func get_camera_water_surface_at(_at: Vector2) -> float: return water
	func get_hovered_edge(_x: float, _z: float) -> int: return 1
	func get_drive_ground(_at: Vector3) -> String: return ground


var failures := 0
var sounds := Sounds.new()
var car := Car.new()
var obstacles := Obstacles.new()
var gears := Gears.new()


func _initialize() -> void:
	_run.call_deferred()


# Trees on a square grid, with both verges cleared.
func _forest(spacing: int) -> void:
	obstacles._trees.clear()
	for x in range(-32, 64, spacing):
		if abs(x) <= 10:
			continue
		for z in range(-32, 64, spacing):
			var key := obstacles._key(Vector2(x, z))
			obstacles._trees[key] = obstacles._trees.get(key, 0) + 1


func _expect(ok: bool, what: String) -> void:
	if not ok:
		failures += 1
		printerr("FAIL ", what)


func _check() -> void:
	sounds.begin()
	sounds.follow(2.0, car, gears, obstacles, false)
	var field := sounds._reverb.wet
	car.water = 0.0
	sounds.follow(2.0, car, gears, obstacles, false)
	var lake := sounds._reverb.wet
	car.water = -INF
	_forest(10)
	sounds.follow(2.0, car, gears, obstacles, false)
	var sparse := sounds._reverb.wet
	_forest(7)
	sounds.follow(2.0, car, gears, obstacles, false)
	var dense := sounds._reverb.wet
	_expect(sounds._open.w > 0.9 and sounds._delay.tap1_level_db < -70, "trees beyond clear verges, no slap")
	_expect(field < lake and lake < sparse and sparse < dense, "tail follows surroundings")
	car.top = 6.0
	sounds.follow(0.13, car, gears, obstacles, false)
	_expect(sounds._tunnel > 0 and sounds._tunnel < 1, "tunnel glides in")
	var events: Array[String] = []
	sounds._sound.event_played.connect(func(id: String, _path: String) -> void: events.append(id))
	for i in 4:
		sounds.ride(0.02, 6.9, 1.0, 0.3, true)
	_expect(events.count("world.drive.bell") == 1 and events.count("world.drive.small_scrub") == 1, "one per gesture")
	var pitch: float = sounds._beds.hub.player.pitch_scale
	sounds.ride(0.02, 11.6, -1.0, 0.0, false)
	_expect(sounds._beds.hub.target == 0 and sounds._beds.regen.target > 0 and sounds._beds.regen.player.pitch_scale > pitch, "regeneration follows wheel")
	sounds.scooter_kerb(0.1)
	sounds.cut_tree(2.0)
	sounds.cut_tree(17.0)
	_expect(events.has("world.drive.small_kerb") and events.has("world.drive.cut_0") and not events.has("world.drive.cut_3"), "kerb and one cut")
	_check_wash()
	sounds.end()
	sounds.ride(0.02, 4.0, 1.0, 0.0, true)
	_expect(events.count("world.drive.bell") == 1, "silent after end")


# What a low rotor beats, by the ground under it and the height, and what it hides.
func _check_wash() -> void:
	car.top = 0.0
	car.water = -INF
	var machine := Helicopter.new(car, obstacles)
	machine.rotor = 1.0
	machine.load = 1.0
	machine.blows = 1.0
	machine.at = Vector3(0.0, 2.0, 0.0)
	var shares := sounds.wash_shares(1.0, machine)
	_expect(shares.grass > 0.99 and shares.water == 0.0 and shares.ground == 0.0 and shares.trees == 0.0, "low over a meadow")
	machine.at.y = 20.0
	_expect(sounds.wash_shares(0.0, machine).grass < 0.6, "fainter from higher")
	machine.at.y = 2.0
	car.water = 0.5
	for i in Sounds.WASH_WAYS:
		shares = sounds.wash_shares(1.0, machine)
	_expect(shares.water > 0.99 and shares.grass == 0.0, "low over a lake")
	var ambience: Node = sounds._sound.ambience
	for i in 40:
		sounds.fly(0.1, machine, 1.0)
		ambience._mix(0.1)
	_expect(ambience._drowned > 0.9, "a rotor hides the birds and the shore")
	sounds.fly(0.1, machine, 1.0)
	_expect(sounds._beds.heli_rotor.target > 0.9, "the rotor is in front")
	for i in 40:
		ambience._mix(0.1)
	_expect(ambience._drowned < 0.05, "and gives them back")
	machine.blows = 0.0
	_expect(sounds.wash_shares(1.0, machine).water == 0.0, "nothing from high up")
	machine.free()


func _run() -> void:
	root.add_child(sounds)
	gears.shifted.connect(sounds.shifted)
	var folder := OS.get_environment("RIDE_LISTEN")
	if folder != "":
		for scene in ["open", "forest", "blocks", "scooter", "helicopter"]:
			await _record(folder, scene)
	else:
		_check()
		# Let the two bell strikes and their decay finish before freeing the bank.
		while sounds._sound.is_playing("world.drive.bell"):
			await process_frame
		await create_timer(0.35).timeout
	car.free()
	print("ride_sound_test: ", "PASS" if failures == 0 else "FAIL")
	quit(failures)


func _record(folder: String, scene: String) -> void:
	obstacles._trees.clear()
	obstacles._walls.clear()
	if scene == "forest":
		_forest(7)
	if scene == "blocks":
		for z in range(-24, 25):
			for x in [-4, 3]:
				obstacles._walls[Vector2i(x, z)] = PackedVector3Array()
	seed(8123)
	sounds._sound._rng.seed = 123
	sounds._sound._last_variant.clear()
	gears.reset()
	sounds.begin()
	var capture := AudioEffectCapture.new()
	capture.buffer_length = 2.0
	var bus := AudioServer.get_bus_index("World")
	AudioServer.add_bus_effect(bus, capture)
	var rate := int(AudioServer.get_mix_rate())
	var pcm := PackedVector2Array()
	var machine := Helicopter.new(car, obstacles)
	machine.rotor = 1.0
	machine.load = 0.55
	var last := 0.0
	while pcm.size() < rate * 12:
		var t := float(pcm.size()) / rate
		var dt := t - last
		if scene == "scooter":
			var speed := minf(6.94, maxf(0.0, t - 0.4) * 2.6) + clampf((t - 5.2) * 4.2, 0.0, 4.73)
			speed = maxf(0.0, speed - maxf(0.0, t - 8.0) * 5.5)
			var pull := 1.0 if t < 3.1 or (t >= 5.2 and t < 6.35) else 0.23
			sounds.ride(dt, speed, -1.0 if t >= 8.0 else pull, 0.3 if t > 8.4 else 0.0, t > 4 and t < 4.5)
			if last < 7.3 and t >= 7.3:
				sounds.scooter_kerb(0.09)
		elif scene == "helicopter":
			sounds.fly(dt, machine, 1.0)
			for i in 3:
				var when := 1.5 + 3.4 * i
				if last < when and t >= when:
					sounds.cut_tree([2.5, 8.0, 16.0][i])
		else:
			car.speed = clampf((t - 0.8) / 5.2, 0.0, 1.0) * 100.0 / 3.6
			var pedal := 1.0 if t > 0.8 and t < 6.0 else (0.24 if t >= 6.6 and t < 10.5 else 0.0)
			gears.advance(dt, car.speed, pedal, 0.0, false)
			sounds.follow(dt, car, gears, obstacles, false)
			sounds.warn(dt, "car_horn", scene != "open" and t > 8.0 and t < 8.45, false)
			if scene != "open" and last < 9.6 and t >= 9.6:
				sounds.hit(3.0)
		if t >= 11.0:
			sounds.end()
		last = t
		await create_timer(0.012).timeout
		pcm.append_array(capture.get_buffer(capture.get_frames_available()))
	machine.free()
	AudioServer.remove_bus_effect(bus, AudioServer.get_bus_effect_count(bus) - 1)
	var wav := AudioStreamWAV.new()
	wav.format = AudioStreamWAV.FORMAT_16_BITS
	wav.stereo = true
	wav.mix_rate = rate
	var data := PackedByteArray()
	data.resize(pcm.size() * 4)
	for i in pcm.size():
		data.encode_s16(i * 4, clampi(roundi(pcm[i].x * 32767), -32767, 32767))
		data.encode_s16(i * 4 + 2, clampi(roundi(pcm[i].y * 32767), -32767, 32767))
	wav.data = data
	_expect(wav.save_to_wav(folder + scene + ".wav") == OK, scene + " saved")
	_expect(capture.get_discarded_frames() == 0, scene + " captured without gaps")
