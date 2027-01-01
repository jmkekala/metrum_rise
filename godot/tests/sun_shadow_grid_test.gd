# SPDX-License-Identifier: GPL-3.0-or-later
# The sun turns and the shadow texels keep their place on the ground (sun_shadow_grid.gd), and a light
# at rest over a still camera lays them out anew once its settings or the ground change (`PERF-53`).
extends SceneTree

const Grid := preload("res://scripts/core/sun_shadow_grid.gd")
const Lighting := preload("res://scripts/core/scene_lighting.gd")


class Ground extends Node:
	var height := 0.0

	func get_world_surface_height(_at: Vector2) -> float:
		return height

	# A clock that stands still.
	func get_weather_clouds() -> Vector4:
		return Vector4.ZERO

	func get_weather_wind() -> Vector4:
		return Vector4(0.0, 1.0, 0.0, 0.0)

	func get_weather_wind_direction() -> Vector2:
		return Vector2.RIGHT

	func get_weather_high_clouds(_day: int) -> Vector4:
		return Vector4.ZERO

var failures := 0


func expect(ok: bool, what: String) -> void:
	if not ok:
		failures += 1
		printerr("FAIL: ", what)


func _initialize() -> void:
	await process_frame
	var sun := DirectionalLight3D.new()
	sun.light_angular_distance = 0.55
	sun.directional_shadow_max_distance = 420.0
	root.add_child(sun)
	var camera := Camera3D.new()
	camera.far = 4000.0
	root.add_child(camera)
	camera.current = true
	for mode in [DirectionalLight3D.SHADOW_PARALLEL_4_SPLITS, DirectionalLight3D.SHADOW_PARALLEL_2_SPLITS]:
		sun.directional_shadow_mode = mode
		sun.directional_shadow_blend_splits = mode == DirectionalLight3D.SHADOW_PARALLEL_4_SPLITS
		for height: float in [3.0, 120.0]:
			_follow_sun(sun, camera, height)
	sun.free()
	await _rest(camera)
	print("sun shadow grid: %s" % ("PASS" if failures == 0 else "%d failures" % failures))
	quit(mini(failures, 1))


func _rest(camera: Camera3D) -> void:
	var scene := Node3D.new()
	var ground := Ground.new()
	ground.name = "SimulationNode"
	scene.add_child(ground)
	var sun := DirectionalLight3D.new()
	sun.name = "DirectionalLight3D"
	scene.add_child(sun)
	var world := WorldEnvironment.new()
	world.name = "WorldEnvironment"
	scene.add_child(world)
	var lighting: Node = Lighting.new()
	lighting._pinned_day_fraction = 0.5
	scene.add_child(lighting)
	root.add_child(scene)
	lighting.pin_hour_of_day(12.0)
	camera.position = Vector3(1100.0, 60.0, 1400.0)
	for frame in 30:
		await process_frame
	sun.directional_shadow_split_1 = 0.5
	await process_frame
	await process_frame
	expect(sun.directional_shadow_split_1 == 0.5, "a light at rest lays nothing out")
	ground.height = 50.0
	await process_frame
	await process_frame
	var near := sun.directional_shadow_split_1
	expect(near != 0.5, "ground that rises under the camera lays the cascades out anew")
	sun.directional_shadow_mode = DirectionalLight3D.SHADOW_PARALLEL_2_SPLITS
	await process_frame
	await process_frame
	expect(sun.directional_shadow_split_1 != near, "another shadow mode lays the cascades out anew")
	scene.free()


func _follow_sun(sun: DirectionalLight3D, camera: Camera3D, height: float) -> void:
	var grid := Grid.new()
	camera.position = Vector3(1100.0, height, 1400.0)
	camera.rotation = Vector3(-0.3, 0.7, 0.0)
	grid.fit(sun, camera, height)
	var texels := grid._texels
	var count := 4 if sun.directional_shadow_mode == DirectionalLight3D.SHADOW_PARALLEL_4_SPLITS else 2
	expect(texels.size() == count, "a texel size per cascade")
	for i in count - 1:
		var ratio := texels[i + 1] / texels[i]
		expect(absf(ratio - roundf(ratio)) < 0.001 and ratio > 1.5, "cascade %d is a whole multiple (%.4f)" % [i + 1, ratio])
	expect(sun.directional_shadow_split_1 > 0.01 and (count == 2 or
		(sun.directional_shadow_split_1 < sun.directional_shadow_split_2
		and sun.directional_shadow_split_2 < sun.directional_shadow_split_3
		and sun.directional_shadow_split_3 < 1.0)), "the cascades follow each other")
	var focus := Grid.focus_of(camera, height)
	var held := grid.turn(_sun_at(0.0), focus)
	var lag := 0.0
	var slid := 0.0
	var turns := 0
	for frame in range(1, 600):
		# A minute of the day a second, 30 frames a second.
		var target := _sun_at(frame * 0.0044 / 30.0)
		var now := grid.turn(target, focus)
		lag = maxf(lag, now.z.angle_to(target))
		if now != held:
			turns += 1
			for axis: Vector2 in [Vector2(held.x.dot(focus), now.x.dot(focus)), Vector2(held.y.dot(focus), now.y.dot(focus))]:
				var moved := (axis.y - axis.x) / texels[0]
				slid = maxf(slid, absf(moved - roundf(moved)))
			held = now
	print("%d cascades from %.0f m: %d turns, lag %.4f rad, slid %.3f texels" % [count, height, turns, lag, slid])
	expect(turns > 20, "the light follows the sun")
	expect(lag < Grid.MAX_STEP_RAD * 2.0, "it stays close to the sun")
	expect(slid < 0.12, "the texels keep their place")


func _sun_at(angle: float) -> Vector3:
	return Vector3(0.6, 0.55, 0.2).normalized().rotated(Vector3(0.1, 0.85, 0.3).normalized(), angle)
