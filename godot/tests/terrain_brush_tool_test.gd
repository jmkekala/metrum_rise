# SPDX-License-Identifier: GPL-3.0-or-later

## Exercises the gameplay brush through the input manager in an isolated Godot test profile.
extends SceneTree

const TerrainBrushTool := preload("res://scripts/tools/terrain_brush_tool.gd")
const TestPacks := preload("res://tests/test_packs.gd")

var _failures := 0

func _initialize() -> void:
	call_deferred("_run")

func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures += 1
		push_error(message)

func _key(code: Key) -> InputEventKey:
	var event := InputEventKey.new()
	event.keycode = code
	event.pressed = true
	return event

func _mouse(button: MouseButton, pressed: bool, position: Vector2) -> InputEventMouseButton:
	var event := InputEventMouseButton.new()
	event.button_index = button
	event.pressed = pressed
	event.position = position
	return event

# Blocking waits for the core on the main thread since the last take, over every call site.
func _core_waits(sim: SimulationNode) -> int:
	var waits := 0
	var stats: Dictionary = sim.take_core_lock_stats()
	for site: String in stats:
		waits += (stats[site] as PackedInt64Array)[2]
	return waits

func _expect_height(sim: SimulationNode, expected: float, message: String) -> void:
	var deadline := Time.get_ticks_msec() + 2000
	while not is_equal_approx(sim.get_height_at(Vector2.ZERO), expected) and Time.get_ticks_msec() < deadline:
		await process_frame
	_expect(is_equal_approx(sim.get_height_at(Vector2.ZERO), expected), message)

# Global parameters are write-only in a running game. A rendered probe reads the values
# the shader actually receives without calling the editor-only getter.
func _disc_probe() -> SubViewport:
	var viewport := SubViewport.new()
	viewport.size = Vector2i(4, 4)
	viewport.render_target_update_mode = SubViewport.UPDATE_ALWAYS
	root.add_child(viewport)
	var card := ColorRect.new()
	card.size = Vector2(4, 4)
	var shader := Shader.new()
	shader.code = """
shader_type canvas_item;
global uniform bool terrain_brush_enabled;
global uniform vec4 terrain_brush_cursor;
void fragment() {
	COLOR = vec4(float(terrain_brush_enabled), float(terrain_brush_cursor.z > 0.0), 0.0, 1.0);
}
"""
	var material := ShaderMaterial.new()
	material.shader = shader
	card.material = material
	viewport.add_child(card)
	return viewport

# The live change of a held stroke as the yard items' shaders read it (`TERRAIN-74`): one pixel a
# point, the shared lookup's value in millimetres plus 64 m over three bytes.
const CHANGE_POINTS := [Vector2.ZERO, Vector2(8.0, 3.0), Vector2(-14.0, 9.0), Vector2(22.0, -17.0),
	Vector2(300.0, 300.0)]

func _change_probe() -> SubViewport:
	var viewport := SubViewport.new()
	viewport.size = Vector2i(CHANGE_POINTS.size(), 1)
	viewport.render_target_update_mode = SubViewport.UPDATE_ALWAYS
	root.add_child(viewport)
	var card := ColorRect.new()
	card.size = Vector2(viewport.size)
	var shader := Shader.new()
	shader.code = """
shader_type canvas_item;
#include "res://scripts/shaders/terrain_stroke_change.gdshaderinc"
uniform vec2 points[8];
void fragment() {
	float change = terrain_stroke_change_at(points[int(FRAGCOORD.x)]);
	uint q = uint(clamp(round((change + 64.0) * 1000.0), 0.0, 16777215.0));
	COLOR = vec4(float(q & 255u), float((q >> 8u) & 255u), float((q >> 16u) & 255u), 255.0) / 255.0;
}
"""
	var material := ShaderMaterial.new()
	material.shader = shader
	var points := PackedVector2Array(CHANGE_POINTS)
	points.resize(8)
	material.set_shader_parameter("points", points)
	card.material = material
	viewport.add_child(card)
	return viewport

func _probed_changes(probe: SubViewport) -> PackedFloat32Array:
	await RenderingServer.frame_post_draw
	var image := probe.get_texture().get_image()
	var changes := PackedFloat32Array()
	for i in CHANGE_POINTS.size():
		var pixel := image.get_pixel(i, 0)
		var q := roundi(pixel.r * 255.0) + (roundi(pixel.g * 255.0) << 8) + (roundi(pixel.b * 255.0) << 16)
		changes.append(q * 0.001 - 64.0)
	return changes

# The ends of a live change that no patch's commit brings (`TERRAIN-81`), each forced: after
# them the items' lookup reads no change. Lost, an end left the stroke's whole change on for good.
func _lost_live_change_ends(terrain: Node, probe: SubViewport) -> void:
	_expect(terrain._stroke_change_live.is_empty(), "No patch should draw live heights between strokes")
	# A stroke none of whose patches is drawn, as on ground that is not resident yet: its change
	# arrives without live heights. One raised sample at the far point, away from the brush.
	var far := CHANGE_POINTS.size() - 1
	var rows := PackedFloat32Array([0.0, 0.0, 0.0, 0.0, 0.5, 0.0, 0.0, 0.0, 0.0])
	var change := {"origin": CHANGE_POINTS[far] - Vector2(2.0, 2.0), "cell_m": 2.0,
		"size": Vector2i(3, 3), "bytes": rows.to_byte_array()}
	terrain.apply_game_terrain_change(change)
	var held: PackedFloat32Array = await _probed_changes(probe)
	_expect(absf(held[far] - 0.5) < 0.001, "The forced stroke should show its change while held: %.4f" % held[far])
	terrain.finish_game_terrain_heights()
	var ended: PackedFloat32Array = await _probed_changes(probe)
	_expect(ended[far] == 0.0,
		"A stroke with no patch drawing live heights should end its change at release: %.4f" % ended[far])
	# A rebuild (a load) between a release and its payloads: the patch that draws live heights
	# goes, and no commit of its comes. A resident patch takes live heights of its own size
	# (zeros: it is freed before a frame draws them) and the same change, with no stroke in the
	# simulation: a held one would move the ground under payload requests still in flight.
	var deadline := Time.get_ticks_msec() + 20000
	while terrain.patches.is_empty() and Time.get_ticks_msec() < deadline:
		await process_frame
	_expect(not terrain.patches.is_empty(), "A terrain patch should become resident")
	if terrain.patches.is_empty():
		return
	var key: Vector2i = terrain.patches.keys()[0]
	var texture: Texture2D = terrain.get_patch_height_texture(key)
	var size := Vector2i(texture.get_width(), texture.get_height())
	var heights := PackedByteArray()
	heights.resize(size.x * size.y * 4)
	terrain.apply_game_terrain_heights([{"key": key, "size": size, "bytes": heights}])
	terrain.apply_game_terrain_change(change)
	terrain.finish_game_terrain_heights()
	_expect(not terrain._stroke_change_live.is_empty(), "The released patch should wait for its payload")
	terrain.rebuild_from_simulation_state()
	var rebuilt: PackedFloat32Array = await _probed_changes(probe)
	_expect(rebuilt[far] == 0.0, "A rebuilt terrain should keep no live change: %.4f" % rebuilt[far])

# The drawn height of the building part nearest `at` (XZ) in the LOD batches, or NAN. The
# dummy renderer keeps no MultiMesh buffers, so only a rendered run reads one.
func _drawn_building_y(buildings: Node, at: Vector2) -> float:
	var best := INF
	var y := NAN
	for identity: Dictionary in buildings.lod_renderer.drawn_batches():
		# Twelve transform floats and four window parameters per instance.
		var buffer := RenderingServer.multimesh_get_buffer(identity.multimesh)
		for index in mini(int(identity.count), buffer.size() / 16):
			var row := index * 16
			var distance := Vector2(buffer[row + 3], buffer[row + 11]).distance_to(at)
			if distance < best:
				best = distance
				y = buffer[row + 7]
	return y if best < 8.0 else NAN

# Buildings follow their street with Roads follow (`TERRAIN-75`), on the generated street across
# a 10 % slope with a house on each side: the pads are protected with Roads follow off ("Building
# and paved yard kept") and free with it on; a Lower on the street with Roads follow re-seats
# both houses at release, and the drawn house stands at its new height.
func _street_follow(scene: Node, manager: Node, camera: CameraNode, sim: SimulationNode, tool: Node) -> void:
	var fixture := OS.get_environment("METRUM_TERRAIN_BRUSH_FIXTURE")
	_expect(FileAccess.file_exists(fixture), "METRUM_TERRAIN_BRUSH_FIXTURE must name the street save, got '%s'" % fixture)
	if not FileAccess.file_exists(fixture):
		return
	var rows: Dictionary = JSON.parse_string(FileAccess.get_file_as_string(fixture + ".json"))
	# The window has its focus back after the focus loss above; the test drives the brush's
	# frames itself, as its reopening above restarted the tool's own.
	manager._camera_window_focused = true
	tool.set_process(false)
	var warnings := sim.load_asset_packs(TestPacks.mods_root(), PackedStringArray(["kuopio-test", "parking", "vehicles"]))
	_expect(warnings.is_empty(), "The test packs load: " + warnings)
	_expect(sim.load_game(fixture), "The street fixture must load")
	manager.set_simulation_speed(0.0)
	# The renderers that read the world rebuild from the loaded one, as a load from the menu
	# does; the building packs stay the test packs loaded above.
	manager.terrain_node.rebuild_from_simulation_state()
	manager.water_node.rebuild_from_simulation_state()
	scene.get_node("Vegetation").rebuild_from_simulation_state()
	var buildings: Node = scene.get_node("Buildings")
	buildings.lod_renderer.reload_resources()
	var houses: Array = rows["houses"]
	var centre := Vector2(houses[0]["centre"][0], houses[0]["centre"][1])
	var pads: Array[Vector2] = []
	var floors := PackedFloat32Array()
	for house: Dictionary in houses:
		pads.append(Vector2(house["pad"][0], house["pad"][1]))
		floors.append(sim.get_world_surface_height(pads[-1]))
		_expect(absf(floors[-1] - float(house["support"])) < 1e-3, "A pad reads its support height")
	_expect_ramps_join(sim, houses, "Before the stroke")
	camera.focus_on(Vector3(centre.x, floors[0], 0.0), 60.0)
	var street := Vector3(centre.x, sim.get_world_surface_height(Vector2(centre.x, 0.0)), 0.0)
	await process_frame
	var cursor := camera.unproject_position(street)
	var hit: Variant = tool._probe(cursor, true)
	_expect(hit is Vector3 and Vector2((hit as Vector3).x, (hit as Vector3).z).distance_to(Vector2(centre.x, 0.0)) < 1.0,
		"The cursor should hit the street in front of the houses")
	if not hit is Vector3:
		return
	# The disc covers both pads and the street.
	# The hover preview answers nothing while the simulation thread holds the core and the tool
	# keeps its last status; its next frame asks again, so the test drives the frames until the
	# status turns or 20 s passed.
	tool.set_roads_follow(false)
	var preview_deadline := Time.get_ticks_msec() + 20000
	tool._show_preview(hit, cursor)
	while (tool._status & 2) == 0 and Time.get_ticks_msec() < preview_deadline:
		await process_frame
		tool._show_preview(hit, cursor)
	_expect((tool._status & 2) != 0 and tool._label.text.contains("building and paved yard kept"),
		"With Roads follow off the pads are kept: %d '%s'" % [tool._status, tool._label.text])
	tool.set_roads_follow(true)
	tool._show_preview(hit, cursor)
	while (tool._status & 2) != 0 and Time.get_ticks_msec() < preview_deadline:
		await process_frame
		tool._show_preview(hit, cursor)
	_expect((tool._status & 2) == 0, "With Roads follow on a following street's pads are free: %d" % tool._status)
	var rendered := DisplayServer.get_name() != "headless"
	var drawn := NAN
	if rendered:
		var deadline := Time.get_ticks_msec() + 20000
		while is_nan(drawn) and Time.get_ticks_msec() < deadline:
			await process_frame
			drawn = _drawn_building_y(buildings, centre)
		_expect(not is_nan(drawn), "The house is drawn")
	tool.select_mode(tool.Mode.LOWER)
	tool.strength_index = 1
	tool._notice = ""
	manager._unhandled_input(_mouse(MOUSE_BUTTON_LEFT, true, cursor))
	_expect(tool.stroke_button == MOUSE_BUTTON_LEFT, "The press on the street should start a Lower")
	# Half a second of digging in frames of 1/60 s, whatever the frames really take: a stroke digs by their
	# length, and long ones (pipelines still compiling) dug deeper than the houses follow.
	for frame in 30:
		tool._last_sample_us = Time.get_ticks_usec() - 16667
		tool._stroke_frame(cursor)
		await process_frame
	manager._input(_mouse(MOUSE_BUTTON_LEFT, false, cursor))
	_expect(tool.stroke_button == MOUSE_BUTTON_NONE and tool._notice.is_empty(),
		"The Lower with Roads follow should stand: '%s'" % tool._notice)
	# The pads read their new height once the site change is published.
	var sunk := func() -> bool:
		for i in pads.size():
			if sim.get_world_surface_height(pads[i]) > floors[i] - 0.25:
				return false
		return true
	var settle := Time.get_ticks_msec() + 5000
	while not sunk.call() and Time.get_ticks_msec() < settle:
		await process_frame
	for i in pads.size():
		var now := sim.get_world_surface_height(pads[i])
		_expect(now < floors[i] - 0.25, "House %d should sink with its street: %.3f -> %.3f (street %.3f -> %.3f)" % [
			i, floors[i], now, street.y, sim.get_world_surface_height(Vector2(centre.x, 0.0))])
	# The release leaves street, ramp and pad joined (`TERRAIN-78`).
	_expect_ramps_join(sim, houses, "After the Lower")
	if rendered and not is_nan(drawn):
		# The house is drawn at the new height once the building's revision reaches the batches.
		var expected := drawn + sim.get_world_surface_height(pads[0]) - floors[0]
		var deadline := Time.get_ticks_msec() + 20000
		var after := drawn
		while absf(after - expected) > 1e-3 and Time.get_ticks_msec() < deadline:
			await process_frame
			after = _drawn_building_y(buildings, centre)
		_expect(absf(after - expected) < 1e-3, "The house is drawn at its new height: %.3f, expected %.3f" % [after, expected])
	tool.set_roads_follow(false)
	tool.strength_index = 0

# Each house's ramp runs straight from its pad's edge to the road's edge (`TERRAIN-78`): the point
# halfway along it stands halfway between the two ends' heights.
func _expect_ramps_join(sim: SimulationNode, houses: Array, when: String) -> void:
	for house: Dictionary in houses:
		var point := Vector2(house["ramp"][0], house["ramp"][1])
		var pad := sim.get_world_surface_height(Vector2(house["ramp_pad"][0], house["ramp_pad"][1]))
		var road := sim.get_world_surface_height(Vector2(house["ramp_road"][0], house["ramp_road"][1]))
		var height := sim.get_world_surface_height(point)
		_expect(absf(height - 0.5 * (pad + road)) < 0.01,
			"%s the ramp at %s stands halfway between its pad and its road: %.3f (pad %.3f, road %.3f)" % [
				when, point, height, pad, road])

func _run() -> void:
	DirAccess.make_dir_recursive_absolute(ProjectSettings.globalize_path("user://mods"))
	var scene: Node = load("res://scenes/Main.tscn").instantiate()
	scene.set_script(null)
	root.add_child(scene)
	current_scene = scene
	var manager: Node = scene.get_node("InputManager")
	var camera: CameraNode = scene.get_node("CameraNode")
	var sim: SimulationNode = scene.get_node("SimulationNode")
	manager.set_simulation_speed(0.0)
	camera.focus_on(Vector3.ZERO, 100.0)
	await process_frame
	manager._unhandled_input(_key(KEY_Y))
	var tool: Node = manager.terrain_brush
	var disc_probe := _disc_probe() if DisplayServer.get_name() != "headless" else null
	var change_probe := _change_probe() if disc_probe != null else null
	_expect(tool.active, "Y should activate the gameplay brush")
	tool.set_process(false)

	var cursor := camera.unproject_position(Vector3(0, sim.get_height_at(Vector2.ZERO), 0))
	var wheel := _mouse(MOUSE_BUTTON_WHEEL_UP, true, cursor)
	wheel.shift_pressed = true
	for next in [tool.Mode.LOWER, tool.Mode.FLATTEN, tool.Mode.SMOOTH, tool.Mode.RAMP, tool.Mode.RAISE]:
		manager._input(wheel)
		_expect(tool.mode == next, "Shift-wheel should cycle and wrap the terrain mode")
	tool.select_mode(tool.Mode.SMOOTH)
	manager._input(_mouse(MOUSE_BUTTON_RIGHT, true, cursor))
	manager._unhandled_input(_mouse(MOUSE_BUTTON_RIGHT, true, cursor))
	_expect(tool.mode == tool.Mode.SMOOTH and tool.stroke_button == MOUSE_BUTTON_NONE,
		"Right-click should do nothing in Smooth")
	# Escape puts the pick down in every mode and leaves the Terrain panel open (`UI-21`); Y takes it
	# up again as it was.
	var menu: Node = manager.main_ui.build_menu
	for left in [tool.Mode.SMOOTH, tool.Mode.RAMP, tool.Mode.RAISE]:
		tool.select_mode(left)
		if left == tool.Mode.RAMP:
			tool._anchor_count = 1
		manager._unhandled_input(_key(KEY_ESCAPE))
		_expect(not tool.active and manager.current_tool == manager.Tool.NONE,
			"One Escape should put the brush down in mode %d" % left)
		_expect(tool._anchor_count == 0, "Escape should clear placed ramp anchors")
		_expect(menu.open == "terrain", "Escape should leave the Terrain panel open: '%s'" % menu.open)
		manager._unhandled_input(_key(KEY_Y))
		_expect(tool.active and tool.mode == left, "Y should take the brush up again in mode %d" % left)
	tool.set_process(false)
	wheel.shift_pressed = false
	wheel.ctrl_pressed = true
	manager._input(wheel)
	_expect(tool.diameter_m == 70.0, "Ctrl-wheel should increase diameter by 10 m")
	var strength_key := _key(KEY_G)
	manager._unhandled_input(strength_key)
	_expect(tool.strength_index == 2, "G should step to Strong")
	manager._unhandled_input(strength_key)
	_expect(tool.strength_index == 0, "G should wrap to Gentle")

	for at in [Vector2.ZERO, Vector2(60.0, -20.0)]:
		var point := Vector3(at.x, sim.get_height_at(at), at.y)
		var mouse := camera.unproject_position(point)
		var hit: Variant = tool._probe(mouse, true)
		_expect(hit is Vector3, "The cursor ray should hit the source terrain")
		if hit is Vector3:
			tool._show_preview(hit, mouse)
			var disc: Vector4 = tool._cursor
			_expect(Vector2(disc.x, disc.y).distance_to(at) < 0.25 and disc.z == 35.0,
				"The disc centre should follow the terrain hit at the selected radius")
			tool._settings_left = 1.0
			tool._show_preview(hit, mouse)
			_expect(tool._panel.visible and tool._label.text.begins_with("Raise"),
				"Changing the strength should show the mode and strength")
			tool._settings_left = 0.0
			tool._show_preview(hit, mouse)
			_expect(not tool._panel.visible or not tool._protection_text.is_empty(),
				"With nothing to say the panel should stay away")
			_expect(tool._amount.visible and tool._amount.text == "70 m",
				"The number over the brush should be its size: %s" % tool._amount.text)
	if disc_probe != null:
		await RenderingServer.frame_post_draw
		var enabled := disc_probe.get_texture().get_image().get_pixel(1, 1)
		_expect(enabled.r > 0.9 and enabled.g > 0.9, "The shader should receive an enabled footprint")

	_expect(not tool.roads_follow, "Roads follow should be off by default")
	tool.set_roads_follow(true)
	tool._show_preview(Vector3.ZERO, cursor)
	_expect(tool.roads_follow and tool._label.text.contains("Roads follow"), "The label should show Roads follow")
	tool.set_roads_follow(false)
	tool._show_preview(Vector3.ZERO, cursor)
	_expect(not tool._label.text.contains("Roads follow"), "Roads follow should switch off")
	tool.select_mode(tool.Mode.RAMP)
	tool._anchor_a = Vector3(-20, -0.00001, 0)
	tool._anchor_b = Vector3(20, -0.00002, 0)
	tool._anchor_count = 2
	tool._show_preview(Vector3.ZERO, cursor)
	_expect(not tool._label.text.contains("-0.0") and not tool._label.text.contains("·"),
		"Ramp heights and grade must round away negative zero without dot separators")
	_expect(tool._anchor_labels[0].visible and tool._anchor_labels[0].text == "A"
		and tool._anchor_labels[1].visible and tool._anchor_labels[1].text == "B",
		"Both road-style handles should have matching endpoint letters")
	tool.interrupt()
	_expect(not tool._handles[0].visible and not tool._anchor_labels[1].visible,
		"Interrupt should hide both endpoint handles and letters")
	tool.select_mode(tool.Mode.FLATTEN)
	tool._flatten_height = -0.00001
	tool._update_label(Vector3.ZERO)
	_expect(not tool._label.text.contains("-0.0"), "Flatten should round away negative zero too")
	tool.select_mode(tool.Mode.RAISE)
	var initial_height := sim.get_height_at(Vector2.ZERO)
	var before := PackedFloat32Array()
	for point: Vector2 in CHANGE_POINTS:
		before.append(sim.get_height_at(point))
	# Main-thread core locks per frame (`CODE-26`): hovering waits for the core never, a held
	# stroke's frame once.
	sim.set_core_lock_stats(true)
	for frame in 4:
		tool._frame(cursor)
	_expect(_core_waits(sim) == 0, "A hover frame must not wait for the simulation core")
	manager._unhandled_input(_mouse(MOUSE_BUTTON_LEFT, true, cursor))
	_expect(tool.stroke_button == MOUSE_BUTTON_LEFT, "World press should start a stroke")
	sim.take_core_lock_stats()
	for frame in 4:
		var stepped: Dictionary = tool._stroke_frame(cursor)
		_expect(stepped.get("hit") is Vector3 and stepped.get("preview", PackedFloat32Array()).size() == 5,
			"A stroke frame should return the live hit and the preview")
		_expect(frame > 0 or not (stepped.get("patches", []) as Array).is_empty(),
			"The first stroke frame should hand over the changed live heights")
	_expect(_core_waits(sim) == 4, "A stroke frame must wait for the simulation core exactly once")
	sim.set_core_lock_stats(false)
	if change_probe != null:
		# Mid-stroke, the items' lookup reads the live ground's change from the press (`TERRAIN-74`):
		# what a hedge, a parked car or a bay line adds at its origin.
		# A whole frame's step, so the centre has risen a measurable amount.
		await process_frame
		tool._stroke_frame(cursor)
		var probed: PackedFloat32Array = await _probed_changes(change_probe)
		var worst := 0.0
		for i in CHANGE_POINTS.size():
			# The live ground under the point (a held stroke's raycast reads the edited heights;
			# the published surface keeps the pre-stroke ones until release).
			var point: Vector2 = CHANGE_POINTS[i]
			var live: Variant = sim.game_terrain_brush_hit(Vector3(point.x, 2000.0, point.y), Vector3.DOWN, true)
			if live is Vector3:
				worst = maxf(worst, absf(probed[i] - ((live as Vector3).y - before[i])))
		_expect(probed[0] > 0.01, "The held Raise should lift the centre in the items' lookup: %.3f" % probed[0])
		_expect(worst < 0.05, "The items' lookup should follow the live ground within 5 cm: %.4f" % worst)
		_expect(probed[CHANGE_POINTS.size() - 1] == 0.0, "Off the stroke the lookup reads no change")
	tool._last_sample_us -= 200_000
	tool._stroke_frame(cursor)
	tool._show_preview(Vector3.ZERO, cursor)
	_expect(tool._cursor.w == 2.0 and tool._preview_enabled, "The disc should show the active stroke")
	_expect(tool._amount.text.begins_with("+") and tool._amount.text != "+0.0 m",
		"While held the number should be the metres raised: %s" % tool._amount.text)
	manager._input(_mouse(MOUSE_BUTTON_LEFT, false, cursor))
	_expect(tool.stroke_button == MOUSE_BUTTON_NONE, "Release should end the stroke")
	var raised := sim.get_height_at(Vector2.ZERO)
	_expect(raised > initial_height, "The released stroke should raise the ground")
	if change_probe != null:
		# The committed payloads carry the change from then on: once the live patches have
		# committed, the lookup reads none.
		var deadline := Time.get_ticks_msec() + 20000
		var settled: PackedFloat32Array = await _probed_changes(change_probe)
		while settled[0] != 0.0 and Time.get_ticks_msec() < deadline:
			settled = await _probed_changes(change_probe)
		_expect(settled[0] == 0.0, "The committed terrain should end the live change: %.4f" % settled[0])
	var history := _key(KEY_Z)
	history.ctrl_pressed = true
	manager._unhandled_input(history)
	await _expect_height(sim, initial_height, "Ctrl+Z should undo the entire stroke")
	history.shift_pressed = true
	manager._unhandled_input(history)
	await _expect_height(sim, raised, "Ctrl+Shift+Z should redo the entire stroke")

	manager._unhandled_input(_mouse(MOUSE_BUTTON_LEFT, true, cursor))
	_expect(tool.stroke_button == MOUSE_BUTTON_LEFT, "A second press should start a new stroke")
	manager._unhandled_input(_key(KEY_R))
	_expect(tool.stroke_button == MOUSE_BUTTON_NONE and not tool.active, "Tool switch should end the stroke")
	_expect(tool._cursor == Vector4.ZERO and not tool._preview_enabled and not tool._panel.visible
		and not tool._amount.visible,
		"Tool switch should clear the disc globals")
	if disc_probe != null:
		await RenderingServer.frame_post_draw
		var disabled := disc_probe.get_texture().get_image().get_pixel(1, 1)
		_expect(disabled.r < 0.1 and disabled.g < 0.1, "The shader should receive a cleared footprint")
	manager._unhandled_input(_key(KEY_Y))
	_expect(tool.diameter_m == 70.0 and tool.strength_index == 0, "Brush settings should survive tool switches")
	manager._unhandled_input(_mouse(MOUSE_BUTTON_RIGHT, true, cursor))
	_expect(tool.stroke_button == MOUSE_BUTTON_RIGHT and tool._stroke_mode == tool.Mode.LOWER,
		"Right mouse should invert Raise")
	manager._on_camera_focus_exited()
	_expect(tool.stroke_button == MOUSE_BUTTON_NONE, "Focus loss should close the stroke")
	# Last on the blank world: the rebuild in it asks for every patch again, and the street
	# fixture's load below rebuilds the terrain anyway.
	if change_probe != null:
		await _lost_live_change_ends(manager.terrain_node, change_probe)
	await _street_follow(scene, manager, camera, sim, tool)
	tool.select_mode(tool.Mode.SMOOTH)
	scene.queue_free()
	await process_frame
	var reopened := TerrainBrushTool.new()
	_expect(reopened.mode == TerrainBrushTool.Mode.SMOOTH and reopened.diameter_m == 70.0
		and reopened.strength_index == 0, "Brush settings should survive rebuilding the game scene")
	reopened.free()
	if _failures == 0:
		print("terrain_brush_tool_test: PASS")
	quit(int(_failures != 0))
