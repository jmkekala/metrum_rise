# SPDX-License-Identifier: GPL-3.0-or-later

## The zoning drag's live preview (`PARCEL-09` rounds X1 and F3, `docs/parcels.md` 20.6), by
## pointer events through the input routing on a town of four blocks in the game scene. The parcels
## of the land being zoned, while the button is held: a drag of industry across houses (a rezoning
## across cuts), a Block click of shops and a drag of residential medium along a street side each
## show in place of the standing outlines the very mesh the release then lays (bar F3-1); a move
## that leaves no stretch and a cancel bring the standing meshes back as they were. Idle (bar
## F3-6): once the preview landed and the pointer stays, nothing more is cut or drawn; nothing with
## the tool not chosen. Headless.
##
## The hover's parcels (round F8, `docs/parcels.md` 20.23): with the Block control (or Street with
## Ctrl held) the parcels a click gives show on the hover, before any click, marked quieter; one
## cut per changed lines and value; gone over the interface, off every block, with the Street
## control and at a zoning step that refuses the place; cut again at an undo under them; a press
## on the hovered place keeps them with no second cut and the release lays them (bars F8-1 to
## F8-5).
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
	await _test_hover_preview()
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

func _key(keycode: Key, ctrl := false) -> void:
	for pressed in [true, false]:
		var event := InputEventKey.new()
		event.keycode = keycode
		event.pressed = pressed
		event.ctrl_pressed = ctrl
		_send(event)
	await process_frame

func _move(at: Vector2, held := false, ctrl := false) -> void:
	var event := InputEventMouseMotion.new()
	event.position = at
	event.global_position = at
	event.button_mask = MOUSE_BUTTON_MASK_LEFT if held else 0
	event.ctrl_pressed = ctrl
	_send(event)

# The Ctrl key alone going down or up, a frame after it.
func _ctrl(down: bool) -> void:
	var event := InputEventKey.new()
	event.keycode = KEY_CTRL
	event.pressed = down
	event.ctrl_pressed = down
	_send(event)
	await process_frame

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

# A land use of the open Zoning panel, or Street and Block where they are now: on the strip once a
# land use is picked, else in the panel.
func _pick(key: String) -> void:
	var menu: Node = _ui.build_menu
	if menu.strip.visible and key.begins_with("control:"):
		await _click(menu.zoning.controls.button(int(key.get_slice(":", 1))))
	else:
		if menu.strip.visible:
			await _click(menu.strip.show_all)
			await process_frame
		await _click(menu.panel.tile(key))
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
	_expect(_outlines.shown, "the outlines are shown")
	# block NE (x 0 to 120, z -100 to 0) and block SW zoned with houses by Block clicks
	await _pick("control:1")
	await _pick("value:1")
	for at in [Vector2(60, -50), Vector2(-60, 50)]:
		await _press_and_drag([at])
		await _release(at)
	await _settle()
	_expect(_outlines.resident_chunks() > 0, "the houses' outlines stand")

	# A drag of industry along block NE's south curb (z = -95), pressed on the street.
	await _pick("control:0")
	await _pick("value:7")
	await _press_and_drag([Vector2(15, -97), Vector2(40, -97), Vector2(60, -97), Vector2(80, -97)])
	await _preview_and_commit("the drag that rezones block NE's south curb to industry", Vector2(80, -97))

	# A Block click of block NW with shops, held still before the release.
	await _pick("control:1")
	await _pick("value:4")
	await _press_and_drag([Vector2(-60, -50)])
	await _preview_and_commit("the Block click of block NW", Vector2(-60, -50))

	# A drag along block SE's north curb (z = 95), residential medium, pressed inside the block.
	await _pick("control:0")
	await _pick("value:2")
	await _press_and_drag([Vector2(20, 88), Vector2(60, 88), Vector2(100, 88)])
	await _preview_and_commit("the drag along block SE", Vector2(100, 88))

	# A move back to the press and a cancel bring the standing outlines back as they were.
	await _pick("value:0")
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
	var said: String = _ui.build_menu.zoning.status_text()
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

# Frames until the tool has no frame work left and the outlines show the hover's parcels when
# `shown` (none when not), under the deadline; `cuts` the cut count to reach first (-1: any).
func _await_hover_preview(shown: bool, cuts := -1) -> bool:
	var deadline := Time.get_ticks_msec() + TIMEOUT_MS
	await process_frame
	while Time.get_ticks_msec() < deadline:
		if not _tool.is_processing() and _outlines.preview_is_hover() == shown and (cuts < 0 or _simulation.get_zone_previews() == cuts):
			return true
		await process_frame
	return false

# The pointer to world point `at` with no button held, `ctrl` as given.
func _hover(at: Vector2, ctrl := false) -> void:
	_move(_screen(at), false, ctrl)
	await process_frame

# A mesh's surfaces as one comparable value, the hover's quieter marks taken off (look 17 is look
# 0's frame, a fill's land use flagged with 16 more): what the release lays for the same parcels.
func _unmarked(mesh: Mesh) -> Array:
	var surfaces := []
	if mesh == null:
		return surfaces
	for surface in mesh.get_surface_count():
		var arrays := mesh.surface_get_arrays(surface)
		var fill: bool = arrays[Mesh.ARRAY_TEX_UV] == null
		var custom := PackedFloat32Array(arrays[Mesh.ARRAY_CUSTOM0])
		for i in custom.size():
			if fill and custom[i] >= 16.0:
				custom[i] -= 16.0
			elif not fill and custom[i] >= 17.0 and custom[i] < 18.0:
				custom[i] -= 17.0
		arrays[Mesh.ARRAY_CUSTOM0] = custom
		surfaces.append(arrays)
	return surfaces

# How many of a mesh's vertices carry the hover's marks (look 17, a flagged fill).
func _marks(mesh: Mesh) -> int:
	var count := 0
	if mesh == null:
		return count
	for surface in mesh.get_surface_count():
		var arrays := mesh.surface_get_arrays(surface)
		var fill: bool = arrays[Mesh.ARRAY_TEX_UV] == null
		for value in PackedFloat32Array(arrays[Mesh.ARRAY_CUSTOM0]):
			if (fill and value >= 16.0) or (not fill and value >= 17.0 and value < 18.0):
				count += 1
	return count

func _standing_shown(what: String) -> void:
	_expect(_outlines.preview_chunks().is_empty(), "%s: no preview shown" % what)
	for key: Vector2i in _outlines._meshes:
		_expect(_outlines._meshes[key].visible, "%s: chunk %s shows its standing parcels" % [what, key])

# Round F8 on block SE (x 0 to 120, z 0 to 100), whose curb by z = 95 holds the residential
# medium stretch of x 20 to 100 from the step before: a hover at (60, 10) is nearest its unzoned
# curb by z = 5, whose run is the rest of the block.
func _test_hover_preview() -> void:
	var at := Vector2(60, 10)
	await _pick("control:1")
	await _pick("value:4")
	# F8-1: the hover alone shows the click's parcels, marked quieter
	var cuts: int = _simulation.get_zone_previews()
	await _hover(at)
	_expect(await _await_hover_preview(true, cuts + 1), "the Block hover shows the click's parcels without a click: %d cuts" % (_simulation.get_zone_previews() - cuts))
	_expect(_tool.preview.is_empty() and not _tool._dragging, "no drag runs")
	var chunks: Array = _outlines.preview_chunks()
	var marked := 0
	for key: Vector2i in chunks:
		marked += _marks(_outlines.drawn_mesh(key))
		_expect(_outlines._meshes.has(key) and not _outlines._meshes[key].visible, "chunk %s: its standing parcels are hidden under the hover's" % key)
	_expect(marked > 0, "the hover's parcels carry the quieter marks: %d vertices" % marked)
	var frame: Array = _outlines.look_of(17)
	_expect((frame[0] as Color).a < (_outlines.look_of(0)[0] as Color).a, "look 17 is drawn quieter than a standing parcel's frame: %s" % [frame])
	# F8-2: a pointer within the run and a still pointer cut nothing more
	cuts = _simulation.get_zone_previews()
	for x in [70.0, 80.0, 90.0]:
		await _hover(Vector2(x, 10))
	await _await_hover_preview(true)
	await _wait(1.0)
	_expect(_simulation.get_zone_previews() == cuts and _outlines.preview_is_hover(), "a pointer along the run and a still one cut nothing more: %d then %d" % [cuts, _simulation.get_zone_previews()])
	# F8-3: over the interface the parcels go; back on the block they are cut again
	var tile: Control = _ui.build_menu.strip.show_all
	var over: Vector2 = root.get_final_transform() * (tile.get_global_transform_with_canvas() * (tile.size * 0.5))
	for i in 2:
		_move(over)
		await process_frame
	_expect(await _await_hover_preview(false), "over the interface the hover's parcels go")
	_standing_shown("over the interface")
	await _hover(at)
	_expect(await _await_hover_preview(true, cuts + 1), "back on the block they are cut again, once")
	# off every block (the street between blocks SE and NE): gone
	await _hover(Vector2(60, 0))
	_expect(await _await_hover_preview(false), "off every block the hover's parcels go")
	_standing_shown("off every block")
	# the Street control: none; Ctrl held with it: the Block's, then gone at Ctrl up
	await _pick("control:0")
	cuts = _simulation.get_zone_previews()
	await _hover(at)
	await _await_hover_preview(false)
	_expect(_simulation.get_zone_previews() == cuts and not _outlines.preview_is_hover(), "the Street control's hover cuts nothing")
	await _ctrl(true)
	await _hover(at, true)
	_expect(await _await_hover_preview(true, cuts + 1), "Ctrl with the Street control shows the Block's parcels: %d cuts" % (_simulation.get_zone_previews() - cuts))
	await _ctrl(false)
	_expect(await _await_hover_preview(false, cuts + 1), "Ctrl up: the Street control again, the parcels gone")
	_standing_shown("Ctrl up")
	# the Block control again; an undo under the hover (the residential medium stretch goes): the
	# block's revision moves, the hover is asked again and its parcels cut again
	await _pick("control:1")
	cuts = _simulation.get_zone_previews()
	await _hover(at)
	_expect(await _await_hover_preview(true, cuts + 1), "the Block hover again")
	var before: Array = []
	for key: Vector2i in _outlines.preview_chunks():
		before.append(_unmarked(_outlines.drawn_mesh(key)))
	await _key(KEY_Z, true)
	_expect(await _await_hover_preview(true, cuts + 2), "an undo under the hover cuts its parcels again: %d cuts" % (_simulation.get_zone_previews() - cuts))
	var after: Array = []
	for key: Vector2i in _outlines.preview_chunks():
		after.append(_unmarked(_outlines.drawn_mesh(key)))
	_expect(after != before, "the parcels after the undo are the whole block's")
	# a zoning step on the block (houses, the whole of it): the hovered place is zoned, so the
	# hover refuses and its parcels go
	_expect(_simulation.debug_parcel_paint_fill(Vector2(60, 90), 1) > 0, "the block is zoned with houses")
	_expect(await _await_hover_preview(false), "a zoning step under the hover: its parcels go")
	_standing_shown("a zoning step")
	_expect(_ui.build_menu.zoning.status_text().contains("zoned already"), "the hover says the place is zoned: '%s'" % _ui.build_menu.zoning.status_text())
	await _settle()
	await _key(KEY_Z, true)
	await _settle()
	# F8-4: the hover's parcels, then a press and release on the place: no second cut, and the
	# release lays what the hover showed
	cuts = _simulation.get_zone_previews()
	await _hover(Vector2(61, 10))
	_expect(await _await_hover_preview(true, cuts + 1), "the hover on the empty block")
	var previewed := {}
	for key: Vector2i in _outlines.preview_chunks():
		previewed[key] = _unmarked(_outlines.drawn_mesh(key))
	var counters := _preview_counters()
	_button(_screen(Vector2(61, 10)), true)
	await process_frame
	_expect(bool(_tool.preview.get("hover_kept", false)) and _outlines.preview_chunks().size() == previewed.size() and not _outlines.preview_is_hover(), "the press keeps the hover's parcels as its preview: %s" % [_tool.preview.keys()])
	_expect(not _outlines._marks_dimmed, "the kept parcels are drawn as the drag's preview, undimmed")
	await _frames(3)
	_expect(_simulation.get_zone_previews() == cuts + 1, "the press cuts nothing more: %d" % (_simulation.get_zone_previews() - cuts))
	await _release(Vector2(61, 10))
	_expect(_outlines.preview_chunks().is_empty() and _outlines._marks_dimmed, "the release ends the preview")
	await _settle()
	for key: Vector2i in previewed:
		var laid := _unmarked(_outlines.drawn_mesh(key))
		_expect(laid == previewed[key], "chunk %s: the release lays the parcels the hover showed (%d and %d surfaces)" % [key, laid.size(), previewed[key].size()])
	_expect(_preview_counters()[2] == counters[2], "no cut from the press to the release")

# Bars X1-3 and F3-6: with the zoning tool not chosen, a still and a moving pointer cut nothing.
func _test_idle_unchosen() -> void:
	await _key(KEY_ESCAPE)
	await _key(KEY_ESCAPE)
	_expect(not _tool.active and not _outlines.shown, "Escape ends the zoning tool")
	var idle := _preview_counters()
	_move(_screen(Vector2(60, 50)))
	await _wait(1.0)
	_move(_screen(Vector2(-60, 50)), true)
	await _wait(1.0)
	_expect(_preview_counters() == idle, "the zoning tool not chosen: nothing cut or drawn: %s then %s" % [idle, _preview_counters()])
