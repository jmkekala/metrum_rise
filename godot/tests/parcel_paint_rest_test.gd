# SPDX-License-Identifier: GPL-3.0-or-later

## The zoning drag's live preview (`PARCEL-09` rounds X1 and F3, `docs/parcels.md` 20.6), by
## pointer events through the input routing on a town of four blocks in the game scene. The parcels
## of the land being zoned, while the button is held: a drag of industry across houses (a rezoning
## across cuts), a Block click of shops and a drag of residential medium along a street side each
## show in place of the standing outlines the very mesh the release then lays (bar F3-1); a move
## that leaves no stretch and a cancel bring the standing meshes back as they were. Idle (bar
## F3-6): once the preview landed and the pointer stays, nothing more is cut or drawn; nothing with
## the tool not chosen. Headless.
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
# The last landed preview's answer (`parcels_previewed`).
var _last_preview := {}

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
	if _tool != null:
		_tool.parcels_previewed.connect(func(laid: Dictionary): _last_preview = laid)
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

func _preview_counters() -> Array:
	return [_outlines.preview_shows, _outlines.preview_uploads, _simulation.get_zone_previews()]

# Waits, the pointer still, until the tool's preview has landed in the outlines and no newer cut
# is pending (round FT's rule: the tool asks Rust each frame meanwhile); returns its chunks.
func _await_preview() -> Array:
	var deadline := Time.get_ticks_msec() + TIMEOUT_MS
	while Time.get_ticks_msec() < deadline:
		if bool(_tool.preview.get("active", false)) and not bool(_tool.preview.get("pending", true)) and not _tool.is_processing():
			return _outlines.preview_chunks()
		await process_frame
	_expect(false, "the drag's preview settles before the deadline: %s" % [_tool.preview.keys()])
	return []

# A mesh's arrays as one comparable value.
func _arrays(mesh: Mesh) -> Array:
	return mesh.surface_get_arrays(0) if mesh != null and mesh.get_surface_count() > 0 else []

# --- The steps ---

func _test_rest_preview() -> void:
	await _key(KEY_Z)
	_view = _ui.zoning_combined_hbox
	await _click(_view.paint_button)
	_expect(_input.is_land_paint() and _tool.active and _outlines.shown, "the zoning tool runs, its outlines shown")
	# block NE (x 0 to 120, z -100 to 0) and block SW zoned with houses by Block clicks
	await _click(_view.paint_controls._controls.button(1))
	await _click(_view.paint_controls.value_tile(1))
	for at in [Vector2(60, -50), Vector2(-60, 50)]:
		await _press_and_drag([at])
		await _release(at)
	await _settle()
	_expect(_outlines.resident_chunks() > 0, "the houses' outlines stand")

	# A drag of industry along block NE's south curb (z = -95), pressed on the street.
	await _click(_view.paint_controls._controls.button(0))
	await _click(_view.paint_controls.value_tile(7))
	await _press_and_drag([Vector2(15, -97), Vector2(40, -97), Vector2(60, -97), Vector2(80, -97)])
	await _preview_and_commit("the drag that rezones block NE's south curb to industry", Vector2(80, -97))

	# A Block click of block NW with shops, held still before the release.
	await _click(_view.paint_controls._controls.button(1))
	await _click(_view.paint_controls.value_tile(4))
	await _press_and_drag([Vector2(-60, -50)])
	await _preview_and_commit("the Block click of block NW", Vector2(-60, -50))

	# A drag along block SE's north curb (z = 95), residential medium, pressed inside the block.
	await _click(_view.paint_controls._controls.button(0))
	await _click(_view.paint_controls.value_tile(2))
	await _press_and_drag([Vector2(20, 88), Vector2(60, 88), Vector2(100, 88)])
	await _preview_and_commit("the drag along block SE", Vector2(100, 88))

	# A move back to the press and a cancel bring the standing outlines back as they were.
	await _click(_view.paint_controls.value_tile(0))
	var standing := {}
	for key: Vector2i in _outlines._meshes:
		standing[key] = _outlines._meshes[key].mesh
	await _press_and_drag([Vector2(30, -97), Vector2(70, -97)])
	var chunks := await _await_preview()
	_expect(not chunks.is_empty(), "the erasing drag's preview is shown")
	for key: Vector2i in chunks:
		_expect(_outlines._meshes.has(key) and not _outlines._meshes[key].visible, "chunk %s: its standing outlines are hidden under the preview" % key)
	_move(_screen(Vector2(30, -97)), true)
	await process_frame
	await _await_preview()
	_expect(_outlines.preview_chunks().is_empty(), "a move that leaves no stretch shows no preview")
	for key: Vector2i in standing:
		_expect(_outlines._meshes[key].visible and _outlines._meshes[key].mesh == standing[key], "chunk %s: the move shows its standing outlines as they were" % key)
	_move(_screen(Vector2(70, -97)), true)
	await process_frame
	chunks = await _await_preview()
	_expect(not chunks.is_empty(), "the stretch drawn again previews again")
	await _key(KEY_ESCAPE)
	_expect(_outlines.preview_chunks().is_empty() and _outlines.curb_mesh() == null, "Escape ends the preview")
	for key: Vector2i in standing:
		_expect(_outlines._meshes.has(key) and _outlines._meshes[key].visible and _outlines._meshes[key].mesh == standing[key], "chunk %s: the cancel shows its standing outlines as they were" % key)
	await _release(Vector2(70, -97))

# Holds the pointer still mid-drag until the preview lands; then, still, nothing more is cut or
# drawn; the release commits, and every previewed chunk's standing mesh, once laid, equals the
# preview's.
func _preview_and_commit(what: String, at: Vector2) -> void:
	var chunks := await _await_preview()
	_expect(not chunks.is_empty(), "%s: the parcels are previewed while the button is held" % what)
	var said: String = _view.paint_controls.status_text()
	_expect(said != "" and said == str(_last_preview.get("status", "")), "%s: the status line shows the landed preview's words: '%s'" % [what, said])
	var shown := _preview_counters()
	var previewed := {}
	var vertices := 0
	for key: Vector2i in chunks:
		previewed[key] = _arrays(_outlines.drawn_mesh(key))
		if not previewed[key].is_empty():
			vertices += (previewed[key][Mesh.ARRAY_VERTEX] as PackedVector3Array).size()
	print("parcel_paint_rest_test %s: chunks %s, %d outline vertices, counters %s" % [what, chunks, vertices, shown])
	await _wait(1.0)
	_expect(_preview_counters() == shown, "%s: the pointer still after the preview cuts and draws nothing more: %s then %s" % [what, shown, _preview_counters()])
	await _release(at)
	_expect(_outlines.preview_chunks().is_empty(), "%s: the release ends the preview" % what)
	await _settle()
	for key: Vector2i in previewed:
		var laid := _arrays(_outlines.drawn_mesh(key))
		_expect(laid == previewed[key], "%s: chunk %s, the release lays the mesh the drag previewed (%d and %d arrays)" % [what, key, laid.size(), previewed[key].size()])

# Bars X1-3 and F3-6: with the zoning tool not chosen, a still and a moving pointer cut nothing.
func _test_idle_unchosen() -> void:
	await _key(KEY_ESCAPE)
	_expect(not _tool.active and not _outlines.shown, "Escape ends the zoning tool")
	var idle := _preview_counters()
	_move(_screen(Vector2(60, 50)))
	await _wait(1.0)
	_move(_screen(Vector2(-60, 50)), true)
	await _wait(1.0)
	_expect(_preview_counters() == idle, "the zoning tool not chosen: nothing cut or drawn: %s then %s" % [idle, _preview_counters()])
