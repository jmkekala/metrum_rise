# SPDX-License-Identifier: GPL-3.0-or-later

## The paint tool's rests (`PARCEL-09` part 2, round X1, `docs/parcels.md` 19.27), by pointer events
## through the input routing on a town of four blocks in the game scene. The parcels of the land
## being painted, once the pointer rests: a brush drag that turns a block's majority, a block fill
## and a stroke along a road side, each held still mid-gesture, show in place of the standing
## outlines the very mesh the commit then lays (bar X1-1); a move and a cancel bring the standing
## meshes back as they were. Idle (bar X1-3): nothing is planned while the pointer moves faster than the rest
## time, nothing more once the preview is shown and the pointer stays, nothing with the tool not
## chosen. Headless.
extends SceneTree

const TIMEOUT_MS := 30000

var _failures := 0
var _main: Node
var _simulation: Node
var _input: Node
var _ui: Node
var _camera: Camera3D
var _tool: Node3D
var _outlines: Node3D
var _view: Node

func _initialize() -> void:
	call_deferred("_run")

func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures += 1
		push_error(message)

func _run() -> void:
	# The headless window is 64 by 64: the game's size, so the palette and the town fit on it.
	root.size = Vector2i(1920, 1080)
	_main = load("res://scenes/Main.tscn").instantiate()
	# Own scene startup without the menu launch flow.
	_main.set_script(null)
	root.add_child(_main)
	current_scene = _main
	await process_frame
	await process_frame
	_simulation = _main.get_node("SimulationNode")
	_input = _main.get_node("InputManager")
	_ui = _main.get_node("MainUI")
	_camera = _main.get_node("CameraNode")
	_tool = _main.get_node_or_null("PaintTool")
	_outlines = _main.get_node_or_null("ParcelOutlines")
	_expect(_tool != null and _outlines != null and _outlines.paint_tool == _tool, "the outlines follow the scene's paint tool")
	if _tool == null or _outlines == null:
		_finish()
		return
	_expect(_simulation.create_blank_world(512.0, 512.0, 8.0, 0.0), "the blank world loads")
	_input._refresh_after_world_load()
	_input.set_simulation_speed(0.0)
	var deadline := Time.get_ticks_msec() + TIMEOUT_MS
	while not _input.is_world_ready() and Time.get_ticks_msec() < deadline:
		await process_frame
	_expect(_input.is_world_ready(), "the world is handed over")
	for z in [-100.0, 0.0, 100.0]:
		if not await _commit_road(Vector2(-120, z), Vector2(120, z)):
			_finish()
			return
	for x in [-120.0, 0.0, 120.0]:
		if not await _commit_road(Vector2(x, -100), Vector2(x, 100)):
			_finish()
			return
	_camera.focus_on(Vector3.ZERO, 150.0)
	await _frames(3)
	await _test_rest_preview()
	await _test_idle_unchosen()
	_finish()

func _finish() -> void:
	_input._cancel_active_tool()
	_main.queue_free()
	await process_frame
	if _failures == 0:
		print("parcel_paint_rest_test: PASS")
	quit(0 if _failures == 0 else 1)

func _frames(count: int) -> void:
	for frame in count:
		await process_frame

# Frames for `seconds` of wall time.
func _wait(seconds: float) -> void:
	var until := Time.get_ticks_msec() + int(seconds * 1000.0)
	while Time.get_ticks_msec() < until:
		await process_frame

func _commit_road(a: Vector2, b: Vector2) -> bool:
	var generation: int = _simulation.get_network_render_generation()
	_simulation.add_road_with_snap(PackedVector3Array([Vector3(a.x, 0, a.y), Vector3(b.x, 0, b.y)]), 1, 1, true)
	var deadline := Time.get_ticks_msec() + TIMEOUT_MS
	while Time.get_ticks_msec() < deadline:
		if _simulation.get_network_render_generation() > generation:
			return true
		await process_frame
	_expect(false, "the town's street %s to %s commits" % [a, b])
	return false

# --- Events, as a window delivers them: through Input, dispatched at once ---

func _send(event: InputEvent) -> void:
	Input.parse_input_event(event)
	Input.flush_buffered_events()

func _key(keycode: Key) -> void:
	for pressed in [true, false]:
		var event := InputEventKey.new()
		event.keycode = keycode
		event.pressed = pressed
		_send(event)
	await process_frame

func _move(at: Vector2, held := false) -> void:
	var event := InputEventMouseMotion.new()
	event.position = at
	event.global_position = at
	event.button_mask = MOUSE_BUTTON_MASK_LEFT if held else 0
	_send(event)

func _button(at: Vector2, pressed: bool) -> void:
	var event := InputEventMouseButton.new()
	event.button_index = MOUSE_BUTTON_LEFT
	event.pressed = pressed
	event.position = at
	event.global_position = at
	event.button_mask = MOUSE_BUTTON_MASK_LEFT if pressed else 0
	_send(event)

func _click(control: Control) -> void:
	await process_frame
	var at: Vector2 = root.get_final_transform() * (control.get_global_transform_with_canvas() * (control.size * 0.5))
	_move(at)
	await process_frame
	_button(at, true)
	_button(at, false)
	await process_frame

# The screen point of a world point of the town, over no control.
func _screen(world: Vector2) -> Vector2:
	var at := _camera.unproject_position(Vector3(world.x, _simulation.get_height_at(world), world.y))
	_expect(Rect2(Vector2.ZERO, Vector2(root.size)).has_point(at), "the town point %s is on the screen at %s" % [world, at])
	return at

# Presses at the first point and moves through the others with the button held, a frame each:
# far faster than the rest time.
func _press_and_drag(points: Array) -> void:
	var at := _screen(points[0])
	_move(at)
	_button(at, true)
	await process_frame
	for point in points.slice(1):
		_move(_screen(point), true)
		await process_frame

func _release(world: Vector2) -> void:
	_button(_screen(world), false)
	await process_frame

# Frames until the outlines have nothing left to lay, then two more.
func _settle() -> void:
	var deadline := Time.get_ticks_msec() + TIMEOUT_MS
	var frame := 0
	while Time.get_ticks_msec() < deadline:
		await process_frame
		frame += 1
		if _outlines._pending.is_empty() and frame > 4:
			break
	await _frames(2)

func _rest_counters() -> Array:
	return [_outlines.rest_starts, _outlines.rest_uploads, _simulation.get_parcel_rest_plans()]

# Waits, the pointer still, until the rest preview lands; returns its chunks.
func _await_rest() -> Array:
	var deadline := Time.get_ticks_msec() + TIMEOUT_MS
	while Time.get_ticks_msec() < deadline and _outlines.rest_chunks().is_empty():
		await process_frame
	return _outlines.rest_chunks()

# A mesh's arrays as one comparable value.
func _arrays(mesh: Mesh) -> Array:
	return mesh.surface_get_arrays(0) if mesh != null and mesh.get_surface_count() > 0 else []

# --- The steps ---

func _test_rest_preview() -> void:
	await _key(KEY_Z)
	_view = _ui.zoning_combined_hbox
	await _click(_view.paint_button)
	_expect(_input.is_land_paint() and _tool.active and _outlines.shown, "the paint tool runs, its outlines shown")
	# block NE (x 0 to 120, z -100 to 0) and block SW filled with houses: standing outlines
	await _click(_view.paint_controls._gestures.button(1))
	await _click(_view.paint_controls._values.button(1))
	for at in [Vector2(60, -50), Vector2(-60, 50)]:
		await _press_and_drag([at])
		await _release(at)
	await _settle()
	_expect(_outlines.resident_chunks() > 0, "the houses' outlines stand")
	var idle := _rest_counters()

	# A brush of industry, 45 m, across block NE's middle: moved a frame a step, no rest.
	await _click(_view.paint_controls._gestures.button(0))
	await _click(_view.paint_controls._values.button(7))
	_view.paint_controls._radius.value = 45.0
	await _press_and_drag([Vector2(20, -50), Vector2(40, -50), Vector2(60, -50), Vector2(80, -50), Vector2(100, -50)])
	_expect(_rest_counters() == idle, "a pointer moving faster than the rest time plans nothing: %s then %s" % [idle, _rest_counters()])
	await _rest_and_commit("the brush that turns block NE to industry", Vector2(100, -50))

	# A block fill of block NW with shops, held still before the release.
	await _click(_view.paint_controls._gestures.button(1))
	await _click(_view.paint_controls._values.button(4))
	await _press_and_drag([Vector2(-60, -50)])
	await _rest_and_commit("the block fill of block NW", Vector2(-60, -50))

	# A stroke along block SE's south curb, residential medium.
	await _click(_view.paint_controls._gestures.button(2))
	await _click(_view.paint_controls._values.button(2))
	await _press_and_drag([Vector2(20, 88), Vector2(60, 88), Vector2(100, 88)])
	await _rest_and_commit("the stroke along block SE", Vector2(100, 88))

	# A cancel brings the standing outlines back as they were.
	await _click(_view.paint_controls._gestures.button(1))
	await _click(_view.paint_controls._values.button(0))
	await _press_and_drag([Vector2(60, -50)])
	var standing := {}
	for key: Vector2i in _outlines._meshes:
		standing[key] = _outlines._meshes[key].mesh
	var chunks := await _await_rest()
	_expect(not chunks.is_empty(), "the erasing fill's rest preview is shown")
	# the pointer moves on: the standing outlines come back; at the next rest the preview again
	_move(_screen(Vector2(62, -50)), true)
	await process_frame
	_expect(_outlines.rest_chunks().is_empty(), "a move ends the rest preview")
	for key: Vector2i in standing:
		_expect(_outlines._meshes[key].visible and _outlines._meshes[key].mesh == standing[key], "chunk %s: the move shows its standing outlines as they were" % key)
	var starts: int = _outlines.rest_starts
	chunks = await _await_rest()
	_expect(not chunks.is_empty() and _outlines.rest_starts == starts + 1, "the next rest previews again")
	for key: Vector2i in chunks:
		_expect(_outlines._meshes.has(key) and not _outlines._meshes[key].visible, "chunk %s: its standing outlines are hidden under the preview" % key)
	await _key(KEY_ESCAPE)
	_expect(_outlines.rest_chunks().is_empty(), "Escape ends the rest preview")
	for key: Vector2i in standing:
		_expect(_outlines._meshes.has(key) and _outlines._meshes[key].visible and _outlines._meshes[key].mesh == standing[key], "chunk %s: the cancel shows its standing outlines as they were" % key)
	await _release(Vector2(60, -50))

# Holds the pointer still mid-gesture until the rest preview lands; then, still, nothing more is
# planned or drawn; the release commits, and every previewed chunk's standing mesh, once laid,
# equals the preview's.
func _rest_and_commit(what: String, at: Vector2) -> void:
	var before := _rest_counters()
	var chunks := await _await_rest()
	_expect(not chunks.is_empty(), "%s: the pointer rests and the parcels are previewed" % what)
	var shown := _rest_counters()
	_expect(shown[0] == before[0] + 1 and shown[2] == before[2] + 1 and shown[1] == before[1] + chunks.size(), "%s: one plan, one mesh a chunk: %s then %s" % [what, before, shown])
	var previewed := {}
	var vertices := 0
	for key: Vector2i in chunks:
		previewed[key] = _arrays(_outlines.drawn_mesh(key))
		if not previewed[key].is_empty():
			vertices += (previewed[key][Mesh.ARRAY_VERTEX] as PackedVector3Array).size()
	print("parcel_paint_rest_test %s: chunks %s, %d outline vertices, counters %s" % [what, chunks, vertices, shown])
	await _wait(1.0)
	_expect(_rest_counters() == shown, "%s: the pointer still after the preview plans and draws nothing more: %s then %s" % [what, shown, _rest_counters()])
	await _release(at)
	_expect(_outlines.rest_chunks().is_empty(), "%s: the commit ends the rest preview" % what)
	await _settle()
	for key: Vector2i in previewed:
		var laid := _arrays(_outlines.drawn_mesh(key))
		_expect(laid == previewed[key], "%s: chunk %s, the commit lays the mesh the rest previewed (%d and %d arrays)" % [what, key, laid.size(), previewed[key].size()])

# Bar X1-3: with the paint tool not chosen, a still and a moving pointer plan nothing.
func _test_idle_unchosen() -> void:
	await _key(KEY_ESCAPE)
	_expect(not _tool.active and not _outlines.shown, "Escape ends the paint tool")
	var idle := _rest_counters()
	_move(_screen(Vector2(60, 50)))
	await _wait(1.0)
	_move(_screen(Vector2(-60, 50)), true)
	await _wait(1.0)
	_expect(_rest_counters() == idle, "the paint tool not chosen: nothing planned or drawn: %s then %s" % [idle, _rest_counters()])
