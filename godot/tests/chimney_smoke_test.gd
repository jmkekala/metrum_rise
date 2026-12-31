# SPDX-License-Identifier: GPL-3.0-or-later

## The smoke over the chimneys (docs/economy.md "Chimney smoke", `CIV-07`). Headless, the renderer with a
## city that hands chunks over: at most two draws a chunk, a changed chunk replaces its buffer, an emptied
## one and a loaded city's old ones go, a frame without a change takes nothing. With a display (the
## Compatibility renderer): the shader's rule of the homes' hours is Rust's, over seeds, days and hours;
## the smoke is drawn, holds still with the wind's clock, and is gone at noon and out of range.
extends SceneTree

const ChimneySmoke := preload("res://scripts/renderers/chimney_smoke.gd")
const GustMap := preload("res://scripts/renderers/weather_gust_map.gd")
const Works := ChimneySmoke.Draw.WORKS
const Thin := ChimneySmoke.Draw.THIN
const KIND_WORKS := 0.0
const KIND_HOME := 1.0
const KIND_SMALL := 2.0
const KIND_GREAT := 3.0
const RULE_SIDE := 128
var _failures := 0


# A city whose smoke the test sets.
class StubCity extends Node:
	var changes := []
	var taken := 0
	func set_smoke(chunk: Vector2i, works: Array, thin: Array) -> void:
		var rows := PackedFloat32Array()
		for row: PackedFloat32Array in works + thin:
			rows.append_array(row)
		changes.append({"chunk": chunk, "buffer": rows, "works": works.size()})
	func update_chimney_smoke() -> bool:
		return not changes.is_empty()
	func take_chimney_smoke() -> Array:
		taken += 1
		var out := changes
		changes = []
		return out


func _initialize() -> void:
	call_deferred("_run")

func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures += 1
		push_error(message)

func _row(at: Vector3, width: float, seed: float, kind: float) -> PackedFloat32Array:
	return PackedFloat32Array([width, 0, 0, at.x, 0, width, 0, at.y, 0, 0, width, at.z, 1.0, 0.12, seed, kind])

func _run() -> void:
	if DisplayServer.get_name() == "headless":
		await _check_buffers()
	else:
		await _check_hours()
		await _check_picture()
	print("chimney_smoke_test: ", "OK" if _failures == 0 else "%d FAILED" % _failures)
	quit(0 if _failures == 0 else 1)

func _check_buffers() -> void:
	var city := StubCity.new()
	root.add_child(city)
	var smoke := ChimneySmoke.new(city)
	root.add_child(smoke)
	await process_frame
	_expect(smoke.get_child_count() == 0 and city.taken == 0, "nothing is drawn or taken without a change")
	var stacks := [_row(Vector3(10, 40, 10), 1.9, 0.1, KIND_WORKS), _row(Vector3(60, 90, 10), 2.4, 0.2, KIND_GREAT)]
	var flues := [_row(Vector3(90, 9, 10), 0.4, 0.3, KIND_HOME), _row(Vector3(95, 9, 10), 0.4, 0.4, KIND_SMALL),
		_row(Vector3(99, 9, 10), 0.4, 0.5, KIND_HOME)]
	var near := Vector2i(0, 0)
	var far := Vector2i(-3, 7)
	city.set_smoke(near, stacks, flues)
	city.set_smoke(far, [], flues.slice(0, 1))
	await process_frame
	var drawn: Array = smoke._chunks[near]
	_expect(smoke.get_child_count() == 3 and smoke._chunks[far][Works] == null, "a draw for each kind a chunk has")
	_expect_batch(drawn[Works], stacks, Works, 80)
	_expect_batch(drawn[Thin], flues, Thin, 20)
	await process_frame
	_expect(city.taken == 1, "a frame without a change takes nothing")
	# A changed chunk: its buffer is replaced, in the draw it has; the other chunk keeps its own.
	var batch: MultiMeshInstance3D = drawn[Thin]
	var other: MultiMeshInstance3D = smoke._chunks[far][Thin]
	city.set_smoke(near, [], flues.slice(1))
	await process_frame
	_expect(smoke.get_child_count() == 2 and smoke._chunks[near][Works] == null, "the works' draw goes with the last stack")
	_expect(smoke._chunks[near][Thin] == batch and smoke._chunks[far][Thin] == other, "a draw is kept")
	_expect_batch(batch, flues.slice(1), Thin, 20)
	# An emptied chunk.
	city.set_smoke(near, [], [])
	await process_frame
	_expect(smoke.get_child_count() == 1 and smoke._chunks.keys() == [far], "an emptied chunk goes")
	# A load: Rust hands over the old city's chunks empty with the new one's.
	city.set_smoke(far, [], [])
	city.set_smoke(Vector2i(2, 2), stacks, [])
	await process_frame
	_expect(smoke.get_child_count() == 1 and smoke._chunks.keys() == [Vector2i(2, 2)], "the old city's smoke goes")
	smoke.queue_free()
	# The game's own simulation answers the same calls.
	var sim := SimulationNode.new()
	root.add_child(sim)
	_expect(sim.create_blank_world(256.0, 256.0, 2.0, 0.0), "isolated world")
	var real := ChimneySmoke.new(sim)
	root.add_child(real)
	await process_frame
	await process_frame
	_expect(real.get_child_count() == 0 and sim.take_chimney_smoke().is_empty(), "a blank world smokes nowhere")

func _expect_batch(batch: MultiMeshInstance3D, rows: Array, draw: ChimneySmoke.Draw, corners: int) -> void:
	var expected := PackedFloat32Array()
	for row: PackedFloat32Array in rows:
		expected.append_array(row)
	_expect(batch.multimesh.instance_count == rows.size() and batch.multimesh.buffer == expected, "the chunk's own rows")
	var arrays := batch.multimesh.mesh.surface_get_arrays(0)
	_expect((arrays[Mesh.ARRAY_VERTEX] as PackedVector3Array).size() == corners, "a quad a puff")
	var gone: float = ChimneySmoke.FAR_FADE_M[draw].y
	_expect(batch.visibility_range_end > gone + 256.0 * sqrt(2.0) and batch.visibility_range_end < gone + 512.0,
		"a chunk is drawn until its last chimney is out of range")
	_expect(batch.cast_shadow == GeometryInstance3D.SHADOW_CASTING_SETTING_OFF, "smoke casts no shadow")

# Every pixel asks the shader's rule: a seed a column, an eighth of an hour and a half a row.
func _check_hours() -> void:
	var shader := Shader.new()
	shader.code = """shader_type canvas_item;
#include "res://scripts/shaders/chimney_smoke_hours.gdshaderinc"
uniform int day;
void fragment() {
	vec2 at = floor(UV * %d.0);
	float seed = (at.x * 16.0 + 5.0) / 2048.0;
	float hour = at.y * 0.1875;
	COLOR = vec4(float(home_smokes(seed, day, hour)), float(home_smoke_share(seed, day, hour) > 0.0), 0.0, 1.0);
}""" % RULE_SIDE
	var material := ShaderMaterial.new()
	material.shader = shader
	ChimneySmoke.set_hours(material)
	var viewport := SubViewport.new()
	viewport.size = Vector2i(RULE_SIDE, RULE_SIDE)
	viewport.render_target_update_mode = SubViewport.UPDATE_ALWAYS
	root.add_child(viewport)
	var paper := ColorRect.new()
	paper.size = Vector2(RULE_SIDE, RULE_SIDE)
	paper.material = material
	viewport.add_child(paper)
	for day: int in [0, 1, 2, 3, 2047]:
		material.set_shader_parameter("day", day)
		var image := await _picture(viewport)
		var smoking := 0
		var wrong := 0
		for x in RULE_SIDE:
			for y in RULE_SIDE:
				var hour := y * 0.1875
				var rule := SimulationNode.does_home_chimney_smoke((x * 16.0 + 5.0) / 2048.0, day, hour)
				var pixel := image.get_pixel(x, y)
				smoking += int(rule)
				# On the stroke of the hour the fire is only just lit.
				wrong += int((pixel.r > 0.5) != rule) + int((pixel.g > 0.5) != (rule and hour not in [6.0, 17.0]))
		_expect(wrong == 0, "the shader's hours are Rust's on day %d: %d pixels differ" % [day, wrong])
		# A third of the seeds for nine hours of 24.
		_expect(absf(smoking / float(RULE_SIDE * RULE_SIDE) - 0.125) < 0.01, "one home in three: %d" % smoking)
	viewport.free()

func _check_picture() -> void:
	root.add_child(GustMap.new())
	var sky := WorldEnvironment.new()
	sky.environment = Environment.new()
	sky.environment.background_mode = Environment.BG_COLOR
	sky.environment.background_color = Color(0.1, 0.2, 0.4)
	root.add_child(sky)
	_set_global("weather_wind_direction", Vector2(1.0, 0.0))
	_set_global("weather_clouds", Vector4.ZERO)
	_set_global("weather_sun", Vector4(0.3, 0.8, 0.5, 1.0))
	_set_global("weather_wind", Vector4(100.0, 1.0, 0.0, 0.0))
	_set_global("peat_game_day", 3)
	_set_hour(7.0)
	var city := StubCity.new()
	root.add_child(city)
	root.add_child(ChimneySmoke.new(city))
	var camera := Camera3D.new()
	camera.far = 6000.0
	root.add_child(camera)
	camera.current = true
	# A home of the days 0, 3, 6...
	city.set_smoke(Vector2i.ZERO, [], [_row(Vector3.ZERO, 0.36, 0.1, KIND_HOME)])
	var clear := Color(0.0, 0.0, 0.0)
	camera.look_at_from_position(Vector3(2, 3, 16), Vector3(2, 3, 0))
	for frame in 4:
		await process_frame
	var lit := await _picture(root)
	clear = lit.get_pixel(2, 2)
	_expect(_smoke(lit, clear) > 60, "a home smokes in the morning: %d" % _smoke(lit, clear))
	_expect((await _picture(root)).get_data() == lit.get_data(), "smoke holds still while the wind's clock does")
	_set_global("weather_wind", Vector4(101.0, 1.0, 0.0, 0.0))
	_expect((await _picture(root)).get_data() != lit.get_data(), "and moves with it")
	_set_hour(12.0)
	_expect(_smoke(await _picture(root), clear) == 0, "no home smokes at noon")
	_set_hour(7.0)
	_set_global("peat_game_day", 4)
	_expect(_smoke(await _picture(root), clear) == 0, "nor on another day")
	# A small workplace at noon, and out of range.
	_set_hour(12.0)
	city.set_smoke(Vector2i.ZERO, [], [_row(Vector3.ZERO, 0.36, 0.1, KIND_SMALL)])
	_expect(_smoke(await _picture(root), clear) > 60, "a small workplace smokes at noon")
	camera.fov = 2.0
	camera.look_at_from_position(Vector3(2, 3, 402), Vector3(2, 3, 0))
	_expect(_smoke(await _picture(root), clear) == 0, "thin smoke is gone at 400 m")
	# The works' two plumes, the great one longer; by night a dark shape before a lit sky.
	camera.fov = 25.0
	camera.look_at_from_position(Vector3(200, 60, 1000), Vector3(200, 60, 0))
	var sizes := []
	for kind: float in [KIND_WORKS, KIND_GREAT]:
		city.set_smoke(Vector2i.ZERO, [_row(Vector3.ZERO, 2.0, 0.1, kind)], [])
		sizes.append(_smoke(await _picture(root), clear))
	_expect(sizes[0] > 60 and sizes[1] > 2 * sizes[0], "the great plume is the longer: %s" % [sizes])
	_set_global("scene_window_clock", Vector2(0.0, -15.0))
	_set_global("scene_cloud_sunlight", Vector3.ZERO)
	_set_global("scene_sky_color", Color(0.1, 0.12, 0.2))
	var night := await _picture(root)
	var darker := 0
	var brighter := 0
	for y in night.get_height():
		for x in night.get_width():
			var over := night.get_pixel(x, y).get_luminance() - clear.get_luminance()
			darker += int(over < -0.02)
			brighter += int(over > 0.01)
	_expect(darker > 60 and brighter == 0, "a dark shape by night: %d darker, %d brighter" % [darker, brighter])
	camera.look_at_from_position(Vector3(200, 60, 4010), Vector3(200, 60, 0))
	_expect(_smoke(await _picture(root), clear) == 0, "a plume is gone at 4 km")

func _set_hour(hour: float) -> void:
	_set_global("scene_window_clock", Vector2(hour, 30.0))

func _set_global(global: StringName, value: Variant) -> void:
	RenderingServer.global_shader_parameter_set(global, value)

func _picture(viewport: Viewport) -> Image:
	await process_frame
	await process_frame
	await RenderingServer.frame_post_draw
	return viewport.get_texture().get_image()

# How many pixels are not the sky's.
func _smoke(image: Image, clear: Color) -> int:
	var count := 0
	for y in image.get_height():
		for x in image.get_width():
			var pixel := image.get_pixel(x, y)
			count += int(absf(pixel.r - clear.r) + absf(pixel.g - clear.g) + absf(pixel.b - clear.b) > 0.02)
	return count
