# SPDX-License-Identifier: GPL-3.0-or-later

## Native terrain/water diagnostics must describe the bytes uploaded by each renderer.
extends SceneTree

const TerrainRenderer := preload("res://scripts/renderers/terrain.gd")
const RenderDebug := preload("res://scripts/renderers/render_debug.gd")
const WaterRenderer := preload("res://scripts/renderers/water.gd")
var _failures := 0

func _initialize() -> void:
	call_deferred("_run")

func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures += 1
		push_error(message)

func _run() -> void:
	_check_geometry_debug()
	var simulation := SimulationNode.new()
	root.add_child(simulation)
	_expect(simulation.create_blank_world(128.0, 128.0, 8.0, 0.0), "water fixture must create a blank world")
	simulation.begin_world_open_water_fill_preview(Vector2.ZERO, 5.0)
	_expect(simulation.commit_world_open_water_fill_preview(), "water fixture must commit the authored fill")
	var key := Vector2i.ZERO
	var payload := await _payload(simulation.take_water_patch_payload.bind(key))
	_expect(not payload.is_empty(), "native water payload must arrive")
	if not payload.is_empty():
		var renderer := WaterRenderer.new()
		renderer.simulation_node = simulation
		var expected_count := int(payload["texture_width"]) * int(payload["texture_height"])
		var stats: Dictionary = renderer._water_patch_depth_stats(payload)
		_expect(int(stats["nonzero"]) == expected_count, "depth diagnostics must count the native byte payload")
		_expect(is_equal_approx(float(stats["min"]), 5.0) and is_equal_approx(float(stats["max"]), 5.0), "depth diagnostics must preserve authored depth")
		_expect(is_equal_approx(float(stats["sum"]), expected_count * 5.0), "depth diagnostics must sum the native byte payload")
		_expect(renderer._water_patch_depth_sample_count(payload) == expected_count, "depth sample count must match the uploaded payload")
		var baseline: Dictionary = {}
		var deadline := Time.get_ticks_msec() + 5000
		while baseline.is_empty() and Time.get_ticks_msec() < deadline:
			baseline = simulation.get_water_patch_debug(key.x, key.y)
			if baseline.is_empty():
				await process_frame
		_expect(int(baseline.get("baseline_nonzero", -1)) == expected_count, "live baseline must match the captured water depth")
		_expect(not baseline.has("visible_nonzero"), "one authored water layer must have one set of source statistics")
		# A built patch keeps its payload's metadata and the texture its samples went to (`TERRAIN-41` B2).
		var depth := Image.create_from_data(int(payload["texture_width"]), int(payload["texture_height"]),
			false, Image.FORMAT_RF, payload["depth_bytes"])
		renderer.patches[key] = {"last_patch_data": renderer._payload_metadata(payload),
			"depth_texture": ImageTexture.create_from_image(depth)}
		var text := ""
		deadline = Time.get_ticks_msec() + 5000
		while Time.get_ticks_msec() < deadline:
			text = "\n".join(renderer.road_geometry_debug_patch_lines(PackedInt32Array([key.x, key.y])))
			if not text.contains("baseline_nonzero=-1/"):
				break
			await process_frame
		_expect(text.contains("depth_nonzero=%d/%d" % [expected_count, expected_count]), "formatted water diagnostics must report the uploaded depth")
		_expect(text.contains("baseline_nonzero=%d/%d" % [expected_count, expected_count]), "formatted water diagnostics must retain the current source comparison")
		renderer.free()
	await _check_terrain_payload(simulation)
	simulation.queue_free()
	await process_frame
	print("Surface patch debug tests: %d failures" % _failures)
	quit(0 if _failures == 0 else 1)

func _check_terrain_payload(simulation: SimulationNode) -> void:
	_expect(simulation.create_blank_world(128.0, 128.0, 8.0, -50.0), "terrain fixture must create a nonzero world")
	var payload := await _payload(simulation.take_terrain_patch_payload.bind(Vector2i.ZERO, -1))
	_expect(not payload.is_empty(), "native terrain payload must arrive")
	if not payload.is_empty():
		var renderer := TerrainRenderer.new()
		var count := int(payload["texture_width"]) * int(payload["texture_height"])
		var stats: Dictionary = renderer._terrain_patch_height_stats(payload)
		_expect(int(stats["nonzero"]) == count, "terrain statistics must count the native byte payload")
		_expect(is_equal_approx(float(stats["min"]), -50.0) and is_equal_approx(float(stats["max"]), -50.0), "terrain diagnostics must preserve signed height")
		_expect(is_equal_approx(float(stats["sum"]), count * -50.0), "terrain diagnostics must sum the uploaded samples")
		_expect(float(payload["highest_m"]) == -50.0, "the payload names its highest point, which the lakes' mirrors read")
		_expect(not payload.has("height_data"), "terrain exports must have one authoritative height buffer")
		var heights := Image.create_from_data(int(payload["texture_width"]), int(payload["texture_height"]),
			false, Image.FORMAT_RF, payload["height_bytes"])
		renderer.patches[Vector2i.ZERO] = {"last_patch_data": TerrainRenderer._payload_metadata(payload),
			"height_texture": ImageTexture.create_from_image(heights)}
		var lines: Array[String] = renderer.road_geometry_debug_patch_lines(PackedInt32Array([0, 0]))
		_expect("\n".join(lines).contains("height_min=-50.000"), "formatted terrain diagnostics must report native heights")
		renderer.free()

# What `take` gives once the payload jobs have built it: a patch without one is asked for.
func _payload(take: Callable) -> Dictionary:
	var payload: Dictionary = take.call()
	var deadline := Time.get_ticks_msec() + 5000
	while payload.is_empty() and Time.get_ticks_msec() < deadline:
		await process_frame
		payload = take.call()
	return payload

func _check_geometry_debug() -> void:
	var mesh := ArrayMesh.new()
	for count in [3, 6]:
		var vertices := PackedVector3Array()
		for index in count:
			vertices.append(Vector3(index % 3, 0, (index + 1) % 3))
		var arrays := []
		arrays.resize(Mesh.ARRAY_MAX)
		arrays[Mesh.ARRAY_VERTEX] = vertices
		mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	_expect(RenderDebug.mesh_label(mesh) == "ArrayMesh surfaces=2 vertices=9", "mesh diagnostics must count all surfaces")
	_expect(RenderDebug.mesh_label(null) == "null", "absent mesh diagnostics must remain explicit")
	_expect(RenderDebug.mesh_label(BoxMesh.new()) == "BoxMesh", "primitive meshes must retain their class label")
