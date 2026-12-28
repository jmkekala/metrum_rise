# SPDX-License-Identifier: GPL-3.0-or-later

## Road-space seeds, weather clock and the player's gutter contacts.
extends SceneTree

const Lighting := preload("res://scripts/core/scene_lighting.gd")
const Puddles := preload("res://scripts/tools/puddles.gd")
const Road := preload("res://assets/materials/road_asphalt.gdshader")

class Street extends RefCounted:
	func get_gutter(at: Vector2, nearest: bool) -> Vector4:
		if nearest:
			return Vector4.ZERO if at.length() <= 25.0 else Vector4.INF
		return Vector4(at.x, at.y, 0.27593994140625, 0.31756591796875)

var failed := false


func check(ok: bool, label: String) -> void:
	if not ok:
		push_error(label)
		failed = true


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	# fr_hash rounded to binary32 after each operation, including the cell multiplier.
	check(SimulationNode.gutter_seeds(0) == Vector2(0.27593994140625, 0.31756591796875), "first grate")
	check(SimulationNode.gutter_seeds(1) == Vector2(0.6675453186035156, 0.85443115234375), "missing grate")
	check(SimulationNode.gutter_seeds(23) == Vector2(0.090087890625, 0.509246826171875), "right gutter")
	check(SimulationNode.gutter_seeds(107) == Vector2(0.90924072265625, 0.724853515625), "long road")
	check(not Road.get_shader_uniform_list().is_empty(), "asphalt shader")
	var weather := Lighting.new()
	var water := Puddles.new()
	water.simulation = Street.new()
	weather._apply_rain(0, 0, Vector2.ZERO, Color.WHITE)
	check(water.depth_at(Vector2.ZERO) == 0, "dry")
	for second in range(1, 151):
		weather._apply_rain(1, second, Vector2.ZERO, Color.WHITE)
		if second == 75:
			weather._apply_rain(0, second, Vector2.ZERO, Color.WHITE)
			check(is_equal_approx(Lighting.gutter_fill, 0.5), "half full while paused")
	check(water.depth_at(Vector2(0, 0.24)) > 0.99, "at bars")
	check(water.depth_at(Vector2(0, -0.01)) == 0 and water.depth_at(Vector2(0, 1.5)) == 0, "kerb and lane")
	check(water.depth_at(Vector2(2, 0.24)) == 0, "end")
	for second in range(151, 391):
		weather._apply_rain(0, second, Vector2.ZERO, Color.WHITE)
	check(weather._wet < 0.001 and is_equal_approx(Lighting.gutter_fill, 0.5), "slow recession")
	var splash := preload("res://scripts/tools/puddle_splash.gd").new()
	root.add_child(splash)
	check(not splash.Spray.get_shader_uniform_list().is_empty(), "spray shader")
	splash.water = water
	var hits := [0]
	splash.splashed.connect(func(_at: Vector3, side: Vector3, strength: float) -> void:
		check(side.is_normalized() and strength > 0 and strength <= 1, "fan direction and strength")
		hits[0] += 1)
	var wheels := PackedVector3Array([Vector3(0, 0, 0.24), Vector3(0, 0, 1.8),
		Vector3(-3, 0, 0.24), Vector3(-3, 0, 1.8)])
	for step in 4:
		splash.pass_through(0.016, wheels, Vector3.RIGHT * 12, false)
		for i in wheels.size():
			wheels[i].x += 1
	check(hits[0] == 1 and splash._sheet.visible_instance_count > 0, "one splash across axles")
	splash._process(2)
	check(not splash.is_processing(), "idle after landing")
	var scooter := PackedVector3Array([Vector3.ZERO, Vector3.LEFT])
	splash.pass_through(0.016, scooter, Vector3.ZERO, false)
	check(not splash.is_processing(), "stationary scooter")
	splash.pass_through(0.016, scooter, Vector3.RIGHT * 2, false)
	check(splash._sheet.visible_instance_count == 16, "both scooter wheels spray both sides")
	splash.free()
	var sounds := preload("res://scripts/audio/drive_sounds.gd").new()
	root.add_child(sounds)
	sounds.gutter(1, water, Vector3.ZERO, 1, false)
	check(sounds._drain.playing and sounds._drain.stream.get_length() >= 20, "drain loop")
	var outside := sounds._drain.volume_db
	sounds.gutter(1, water, Vector3.ZERO, 1, true)
	check(sounds._drain.volume_db < outside - 18, "car muffles water")
	sounds.gutter(1, water, Vector3.RIGHT * 13, 1, false)
	check(not sounds._drain.playing, "out of earshot")
	sounds.begin()
	sounds.splash(1, false)
	sounds.splash(1, true)
	check(sounds._sound.is_playing("world.drive.puddle_car"), "car sound")
	check(sounds._sound.is_playing("world.drive.puddle_scooter"), "scooter sound")
	sounds._sound.stop()
	sounds.end()
	await create_timer(0.35).timeout
	sounds.free()
	weather.free()
	var sim := SimulationNode.new()
	root.add_child(sim)
	check(sim.create_blank_world(512, 512, 8, 0), "world")
	sim.set_simulation_speed(0)
	water.simulation = sim
	check(water.nearest_drain(Vector2.ZERO) == Vector3.INF, "no road")
	sim.set_road_tool_attributes(50, 3, true, true)
	var line := PackedVector3Array([Vector3(-210, 0, 0), Vector3(210, 0, 0)])
	var generation := sim.get_network_render_generation()
	sim.add_road_with_snap(line, 1, 1, false)
	var deadline := Time.get_ticks_msec() + 20000
	while sim.get_network_render_generation() == generation and Time.get_ticks_msec() < deadline:
		await process_frame
	check(sim.get_network_render_generation() > generation, "published road")
	var found := false
	for x in range(-200, 201, 10):
		var grate := water.nearest_drain(Vector2(x, 0))
		if grate.is_finite():
			check(absf(absf(grate.z) - 3.26) < 0.01, "gutter inset")
			if water.depth_at(Vector2(grate.x, grate.z)) > 0.4:
				found = true
				break
	check(found, "published UVs round trip through a filled grate")
	check(water.nearest_drain(Vector2(0, 30)) == Vector3.INF, "25 m cutoff")
	sim.free()
	quit(int(failed))
