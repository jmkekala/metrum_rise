# SPDX-License-Identifier: GPL-3.0-or-later

## The zoning tool in the game scene (`PARCEL-09`, rounds X0 and F3, `docs/parcels.md` 19.18 and
## 20.6), by events through the input routing on a town of four blocks: Z opens Zoning with the
## cell tool; a click on the palette's paint tile runs the zoning tool in its place, with the
## zoned-land overlay and the parcel outlines shown; tiles of its controls pick the control and the
## value; a drag along a street side (its parcels previewed in the outlines while the button is
## held, cleared at the release), a Block click and a second drag zone through the bridge; Ctrl+Z
## takes the last drag back and Ctrl+Shift+Z zones it again; R in the middle of a drag cancels it,
## ends the zoning tool and hides both drawings; then Zoning's cell tool fills cells as before; the
## debug console's `paint` opens the zoning tool and gives Zoning back to the cell tool. Idle
## frames with the tool not chosen, and with it chosen and the pointer still, ask, fetch, cut and
## upload nothing. Headless.
extends SceneTree

const TIMEOUT_MS := 30000

var _failures := 0
var _main: Node
var _simulation: Node
var _input: Node
var _ui: Node
var _camera: Camera3D
var _tool: Node3D
var _overlay: Node3D
var _outlines: Node3D
var _committed: Array[Dictionary] = []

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
	_overlay = _main.get_node_or_null("ParcelPaintOverlay")
	_outlines = _main.get_node_or_null("ParcelOutlines")
	_expect(_tool != null and _overlay != null and _outlines != null, "the scene holds PaintTool, ParcelPaintOverlay and ParcelOutlines")
	if _tool == null or _overlay == null or _outlines == null:
		_finish()
		return
	_tool.committed.connect(func(result: Dictionary): _committed.append(result))
	_expect(_simulation.create_blank_world(512.0, 512.0, 8.0, 0.0), "the blank world loads")
	_input._refresh_after_world_load()
	_input.set_simulation_speed(0.0)
	var deadline := Time.get_ticks_msec() + TIMEOUT_MS
	while not _input.is_world_ready() and Time.get_ticks_msec() < deadline:
		await process_frame
	_expect(_input.is_world_ready(), "the world is handed over")
	# The paint's colours as the palette lists them and as the ground's tint gets them (X0-3: one
	# definition, the same bytes as before it).
	var colours: Array = []
	for entry in _simulation.paint_values():
		colours.append(entry["color"])
	print("parcel_paint_palette_test colours: values %s, palette %s" % [var_to_bytes(colours).hex_encode(), _simulation.get_parcel_paint_palette().hex_encode()])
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
	await _test_idle_unchosen()
	await _test_paint()
	await _test_cancel_on_tool_change()
	await _test_cells_after()
	_test_console()
	_finish()

func _finish() -> void:
	_input._cancel_active_tool()
	_main.queue_free()
	await process_frame
	if _failures == 0:
		print("parcel_paint_palette_test: PASS")
	quit(0 if _failures == 0 else 1)

func _frames(count: int) -> void:
	for frame in count:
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

func _key(keycode: Key, ctrl := false, shift := false) -> void:
	for pressed in [true, false]:
		var event := InputEventKey.new()
		event.keycode = keycode
		event.pressed = pressed
		event.ctrl_pressed = ctrl
		event.shift_pressed = shift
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

# A click on a tile of the interface at its middle.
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
	_move(at)
	_expect(Rect2(Vector2.ZERO, Vector2(root.size)).has_point(at), "the town point %s is on the screen at %s" % [world, at])
	_expect(root.gui_get_hovered_control() == null, "the town point %s lies under no control: %s" % [world, root.gui_get_hovered_control()])
	return at

# Presses at the first point, moves through the others with the button held, a frame each;
# releases at the last when `release`. Returns the drag's longest stretch in metres.
func _drag(points: Array, release := true) -> float:
	var at := _screen(points[0])
	_button(at, true)
	await process_frame
	var longest := float(_tool.preview.get("length_m", 0.0))
	for point in points.slice(1):
		_move(_screen(point), true)
		await process_frame
		longest = maxf(longest, float(_tool.preview.get("length_m", 0.0)))
	if release:
		_button(_screen(points[-1]), false)
		await process_frame
	return longest

# Frames until the outlines show the drag's previewed parcels (the tool polls Rust while the
# answer is pending; round FT's rule), under the deadline.
func _await_preview_shown() -> bool:
	var deadline := Time.get_ticks_msec() + TIMEOUT_MS
	while Time.get_ticks_msec() < deadline:
		if not _outlines.preview_chunks().is_empty() and not bool(_tool.preview.get("pending", true)):
			return true
		await process_frame
	print("parcel_paint_palette_test preview: tool %s, processing %s, cuts %d, shows %d, uploads %d" % [_tool.preview.keys(), _tool.is_processing(), _simulation.get_zone_previews(), _outlines.preview_shows, _outlines.preview_uploads])
	return false

# --- The paint raster's chunk revisions, from the bridge ---

func _paint_states() -> PackedInt64Array:
	var packed := PackedInt32Array()
	for key: Vector2i in _overlay._ring:
		packed.append(key.x)
		packed.append(key.y)
	var deadline := Time.get_ticks_msec() + TIMEOUT_MS
	while Time.get_ticks_msec() < deadline:
		var result: Dictionary = _simulation.try_get_parcel_paint_chunk_states(packed)
		if not bool(result.get("busy", true)):
			return result.states
		await process_frame
	_expect(false, "the paint's chunk revisions are read")
	return PackedInt64Array()

func _await_states(expected: PackedInt64Array) -> bool:
	var deadline := Time.get_ticks_msec() + TIMEOUT_MS
	while Time.get_ticks_msec() < deadline:
		if await _paint_states() == expected:
			return true
		await process_frame
	return false

# Frames until both drawings have nothing left to fetch, then two more.
func _settle() -> void:
	var deadline := Time.get_ticks_msec() + TIMEOUT_MS
	var frame := 0
	while Time.get_ticks_msec() < deadline:
		await process_frame
		frame += 1
		if _overlay._pending.is_empty() and _outlines._pending.is_empty() and frame > 4:
			break
	await _frames(2)

func _counters() -> Array:
	return [_overlay.uploads, _overlay.fetches, _overlay.state_queries, _overlay.table_uploads,
		_outlines.uploads, _outlines.fetches, _outlines.state_queries]

# --- The steps ---

# X0-5: with the paint tool not chosen the drawings ask, fetch and upload nothing, also while
# Zoning's cell tool runs (cells and paint are never drawn together).
func _test_idle_unchosen() -> void:
	var before := _counters()
	await _frames(30)
	_expect(_counters() == before and before == [0, 0, 0, 0, 0, 0, 0], "idle without the paint tool: nothing asked or uploaded: %s then %s" % [before, _counters()])
	_expect(not _overlay.shown and not _outlines.shown and not _tool.active, "the paint tool and its drawings start off")
	await _key(KEY_Z)
	_expect(_input.current_tool == _input.Tool.ZONING and _input.zoning_tool.active and _ui.zoning_combined_hbox.visible, "Z opens Zoning with the cell tool")
	_expect(not _input.is_land_paint() and not _overlay.shown and not _outlines.shown, "the cell tool shows no paint")
	await _frames(30)
	_expect(_counters() == before, "the cell tool's frames ask the paint's drawings nothing: %s" % [_counters()])
	_expect(not _tool.is_processing() and not _tool.is_physics_processing(), "the paint tool has no frame work")
	# Bars X1-3 and F3-6: no drag preview is cut or drawn with the zoning tool not chosen.
	_expect(_outlines.preview_shows == 0 and _outlines.preview_uploads == 0 and _simulation.get_zone_previews() == 0, "no drag preview without the zoning tool: %d, %d, %d" % [_outlines.preview_shows, _outlines.preview_uploads, _simulation.get_zone_previews()])

func _test_paint() -> void:
	var view: Node = _ui.zoning_combined_hbox
	_expect(view.paint_button.is_visible_in_tree() and not view.paint_controls.is_visible_in_tree(), "the paint tile shows beside the cell tools, its controls hidden")
	await _click(view.paint_button)
	_expect(_input.is_land_paint() and _input.current_tool == _input.Tool.ZONING, "the paint tile runs the paint tool as the Zoning tool")
	# The cells' overlay fades out over a few frames; it is no longer asked for.
	_expect(_tool.active and not _input.zoning_tool.active and _input.zoning_overlay._tool_active_target == 0.0, "the paint tool replaces the cell tool and the cells' overlay")
	_expect(_overlay.shown and _outlines.shown, "both drawings are shown")
	_expect(view.paint_button.button_pressed and view.paint_controls.is_visible_in_tree() and not view.cell_controls.is_visible_in_tree(), "the tile is marked, its controls replace the cell controls")
	await _frames(3)
	_expect(not _overlay._ring.is_empty(), "the paint overlay follows the zoning ring")
	var unpainted := await _paint_states()

	# A drag with shops along the south curb of block SW (z = -95), pressed on the street.
	await _click(view.paint_controls._controls.button(0))
	await _click(view.paint_controls._values.button(4))
	_expect(_tool.control == 0 and _tool.value == 4, "tiles of the controls pick Street and shops: %d, %d" % [_tool.control, _tool.value])
	var counts := _counters()
	var previewed := await _drag([Vector2(-100, -97), Vector2(-80, -97), Vector2(-60, -97), Vector2(-40, -97)], false)
	_expect(previewed > 50.0 and bool(_tool.preview.get("active", false)) and bool(_tool.preview.get("long_enough", false)), "the drag measures its stretch: %.1f m" % previewed)
	_expect(await _await_preview_shown(), "the drag's parcels are previewed in the outlines")
	_expect(_outlines.curb_mesh() != null, "the stretch is drawn along the curb")
	_button(_screen(Vector2(-40, -97)), false)
	await process_frame
	_expect(_committed.size() == 1 and int(_committed[-1].get("written", 0)) == 1, "the release zones the stretch through the bridge: %s" % [_committed])
	_expect(_tool.preview.is_empty() and _outlines.preview_chunks().is_empty() and _outlines.curb_mesh() == null, "the release clears the preview")
	await _settle()
	var after := _counters()
	_expect(after[0] > counts[0] and after[4] > counts[4], "the stretch's zoned land and parcels are drawn: %s then %s" % [counts, after])
	var cuts: int = _simulation.get_zone_previews()
	await _frames(30)
	_expect(_counters() == after and _simulation.get_zone_previews() == cuts, "idle with the zoning tool: nothing asked, cut or uploaded: %s then %s" % [after, _counters()])
	_expect(not _tool.is_processing(), "the zoning tool has no frame work with the pointer still")

	# A Block click with industry.
	await _click(view.paint_controls._controls.button(1))
	await _click(view.paint_controls._values.button(7))
	await _drag([Vector2(60, 50)])
	_expect(_committed.size() == 2 and int(_committed[-1].get("written", 0)) > 0, "the Block click zones the block's sides: %s" % [_committed])

	# A drag along the south curb of block SE, residential, pressed 7 m inside the block.
	await _click(view.paint_controls._controls.button(0))
	await _click(view.paint_controls._values.button(1))
	var before_stroke := await _paint_states()
	previewed = await _drag([Vector2(20, -88), Vector2(50, -88), Vector2(80, -88), Vector2(100, -88)])
	_expect(previewed > 50.0 and _committed.size() == 3 and int(_committed[-1].get("written", 0)) == 1, "the drag zones houses along the street: %.1f m, %s" % [previewed, _committed])
	var after_stroke := await _paint_states()
	_expect(after_stroke != before_stroke and before_stroke != unpainted, "the paint's revisions follow the gestures")

	# The shared undo and the terrain strokes' redo, by their shortcuts.
	await _key(KEY_Z, true)
	_expect(_input.is_land_paint(), "Ctrl+Z keeps the zoning tool")
	_expect(await _await_states(before_stroke), "Ctrl+Z takes the drag back")
	await _key(KEY_Z, true, true)
	_expect(await _await_states(after_stroke), "Ctrl+Shift+Z zones it again")
	await _settle()

# X0-1: another tool chosen in the middle of a drag cancels the gesture and hides the drawings.
func _test_cancel_on_tool_change() -> void:
	var view: Node = _ui.zoning_combined_hbox
	await _click(view.paint_controls._controls.button(0))
	var before := await _paint_states()
	var commits := _committed.size()
	var previewed := await _drag([Vector2(-100, 7), Vector2(-60, 7), Vector2(-30, 7)], false)
	_expect(previewed > 0.0 and await _await_preview_shown(), "a drag along block NW's curb previews: %.1f m" % previewed)
	await _key(KEY_R)
	_expect(_input.current_tool == _input.Tool.ROAD and not _input.is_land_paint(), "R picks the road tool and ends the zoning tool")
	_expect(not _tool.active and _tool.preview.is_empty() and _outlines.preview_chunks().is_empty(), "the drag is cancelled and its preview cleared")
	_expect(not _overlay.shown and not _outlines.shown, "both drawings are hidden")
	_expect(not view.paint_button.button_pressed and not view.paint_controls.visible and view.cell_controls.get_parent().visible, "the tile is unmarked, the cell controls back")
	_button(_screen(Vector2(-30, 7)), false)
	await _frames(2)
	_expect(_committed.size() == commits and await _paint_states() == before, "the release after it writes nothing")
	_expect(not _outlines.visible, "the outlines are not drawn")
	var counts := _counters()
	await _frames(30)
	_expect(_counters() == counts, "hidden again, the drawings ask and upload nothing: %s then %s" % [counts, _counters()])
	await _key(KEY_ESCAPE)
	_expect(_input.current_tool == _input.Tool.NONE, "Esc ends the road tool")

# X0-2: Zoning's cell tool, by Z and its tiles, fills cells as before.
func _test_cells_after() -> void:
	var view: Node = _ui.zoning_combined_hbox
	if view.visible:
		await _key(KEY_ESCAPE)
	await _key(KEY_Z)
	_expect(_input.current_tool == _input.Tool.ZONING and _input.zoning_tool.active and not _input.is_land_paint(), "Z gives Zoning's cell tool, not the paint")
	_expect(not _overlay.shown and _input.zoning_overlay.is_overlay_requested(), "the cells' overlay is requested, the paint's is not")
	await _key(KEY_1)
	var profile: int = _input.zoning_tool.current_profile_runtime_id
	_expect(profile != 0, "1 picks a residential profile")
	await _click(view.cell_controls._shape.button(2))
	_expect(_input.zoning_tool.cell_shape == 2, "the Fill tile picks the cell fill")
	var point := Vector2(-60, 60)
	var deadline := Time.get_ticks_msec() + TIMEOUT_MS
	var ready := false
	while Time.get_ticks_msec() < deadline and not ready:
		ready = bool(_simulation.get_zoning_cells_preview_packed(2, PackedVector2Array([point]), 20.0, profile).get("valid", false))
		await process_frame
	_expect(ready, "the block's cells are generated")
	var paint := await _paint_states()
	var cells: PackedInt64Array = _simulation.get_zoning_cell_dependencies()
	await _drag([point])
	var changed := false
	deadline = Time.get_ticks_msec() + TIMEOUT_MS
	while Time.get_ticks_msec() < deadline and not changed:
		var now: PackedInt64Array = _simulation.get_zoning_cell_dependencies()
		for index in range(mini(now.size(), cells.size())):
			# Index 8 is the rebuildable cache epoch, as the cell tool reads it.
			if index != 8 and now[index] != cells[index]:
				changed = true
		await process_frame
	_expect(changed, "the cell fill commits")
	_expect(await _paint_states() == paint, "the cell fill leaves the paint as it was")
	_expect(not _overlay.shown, "the paint is still not drawn")

# The debug console's `paint`: a second way in, through the palette.
func _test_console() -> void:
	var paint := load("res://scripts/tools/paint_tool.gd")
	paint.toggle(_main)
	_expect(_input.is_land_paint() and _tool.active and _overlay.shown and _ui.zoning_combined_hbox.visible, "the console's paint runs the paint tool in the Zoning palette")
	paint.toggle(_main)
	_expect(not _input.is_land_paint() and _input.current_tool == _input.Tool.ZONING and _input.zoning_tool.active and not _overlay.shown, "paint again gives Zoning back to the cell tool")
