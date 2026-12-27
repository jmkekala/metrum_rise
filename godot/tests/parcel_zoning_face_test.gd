# SPDX-License-Identifier: GPL-3.0-or-later

## The zoning tool's face in the game scene (`PARCEL-09` round F4, `docs/parcels.md` 20.6 and
## 20.8), by pointer and key events on a town of four blocks: the tiles (nine values in Rust's
## order with Rust's tooltips, no park, Street and Block); the hover's curb line and words, the
## same run asked again drawing nothing, a parcel's land use under the pointer, nothing within
## reach said and drawn as nothing; the curb lines of standing zoning in each value's look, of keep
## empty, their change at a release and at undo; a too-short stretch's words during the drag and at
## the release; the snap's mark; Escape and right-click leaving no line on the ground; the value
## and control kept when the tool is left and chosen again; and idle frames, with the tool on and
## the pointer still and with it off, that ask, cut and upload nothing; round F7's Ctrl with the
## Street control, which hovers and clicks as Block, keeps a Street drag a Street drag, and
## leaves Ctrl+Z the undo. Every answer is waited for until settled (`docs/debug.md`). Headless.
extends SceneTree

const TIMEOUT_MS := 30000
# The bridge's value codes and the curb look of a value (`CURB_LOOK_BASE + code`).
const SHOPS := 4
const INDUSTRY := 7
const KEEP_EMPTY := 10
const CURB_LOOK_BASE := 4
const SNAP_LOOK := 15
const HOVER_LOOK := 4
const STRETCH_LOOK := 3
const SHORT_LOOK := 16

var _failures := 0
var _main: Node
var _simulation: Node
var _input: Node
var _ui: Node
var _camera: Camera3D
var _tool: Node3D
var _outlines: Node3D
var _committed: Array[Dictionary] = []

func _initialize() -> void:
	call_deferred("_run")

func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures += 1
		push_error(message)

func _run() -> void:
	root.size = Vector2i(1920, 1080)
	_main = load("res://scenes/Main.tscn").instantiate()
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
	_expect(_tool != null and _outlines != null, "the scene holds PaintTool and ParcelOutlines")
	if _tool == null or _outlines == null:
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
	await _test_idle_off()
	await _test_tiles()
	await _test_hover()
	await _test_curbs_and_words()
	await _test_cancels()
	await _test_ctrl_block()
	await _test_kept_choice()
	_finish()

func _finish() -> void:
	_input._cancel_active_tool()
	_main.queue_free()
	await process_frame
	if _failures == 0:
		print("parcel_zoning_face_test: PASS")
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

# --- Events, as a window delivers them ---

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

func _button(at: Vector2, pressed: bool, index := MOUSE_BUTTON_LEFT, ctrl := false) -> void:
	var event := InputEventMouseButton.new()
	event.button_index = index
	event.pressed = pressed
	event.ctrl_pressed = ctrl
	event.position = at
	event.global_position = at
	event.button_mask = (MOUSE_BUTTON_MASK_LEFT if index == MOUSE_BUTTON_LEFT else MOUSE_BUTTON_MASK_RIGHT) if pressed else 0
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

func _screen(world: Vector2) -> Vector2:
	var at := _camera.unproject_position(Vector3(world.x, _simulation.get_height_at(world), world.y))
	_expect(Rect2(Vector2.ZERO, Vector2(root.size)).has_point(at), "the town point %s is on the screen at %s" % [world, at])
	return at

# Presses at the first point and moves through the others with the button held, a frame each;
# releases at the last when `release`.
func _drag(points: Array, release := true) -> void:
	var at := _screen(points[0])
	_move(at)
	_button(at, true)
	await process_frame
	for point in points.slice(1):
		_move(_screen(point), true)
		await process_frame
	await _settle_tool()
	if release:
		_button(_screen(points[-1]), false)
		await process_frame

# Frames until the tool has no frame work left (its hover asked, its moves placed, its preview
# landed), under the deadline.
func _settle_tool() -> bool:
	var deadline := Time.get_ticks_msec() + TIMEOUT_MS
	await process_frame
	while _tool.is_processing() and Time.get_ticks_msec() < deadline:
		await process_frame
	_expect(not _tool.is_processing(), "the zoning tool settles")
	return not _tool.is_processing()

# Frames until the simulation thread has run the queued undo: the notice polls its answer and
# stops when it has come. A hover asked before that reads the land as it was before the undo.
func _settle_undo() -> void:
	var deadline := Time.get_ticks_msec() + TIMEOUT_MS
	await process_frame
	while _input.undo_notice.is_processing() and Time.get_ticks_msec() < deadline:
		await process_frame
	_expect(not _input.undo_notice.is_processing(), "the queued undo is run")

# The pointer moved to a ground point with no button held, the hover settled.
func _hover_at(world: Vector2) -> void:
	_move(_screen(world))
	await _settle_tool()

# Frames until the outlines have nothing left to lay.
func _settle_outlines() -> void:
	var deadline := Time.get_ticks_msec() + TIMEOUT_MS
	var frame := 0
	while Time.get_ticks_msec() < deadline:
		await process_frame
		frame += 1
		if _outlines.settled() and frame > 4:
			break
	await _frames(2)

# The looks in a mesh's arrays (Rust's `custom0`), each once.
func _looks(arrays: Dictionary) -> Array:
	var found := {}
	for look in (arrays.get("custom0", PackedFloat32Array()) as PackedFloat32Array):
		found[int(look)] = true
	return found.keys()

# The looks chunk `chunk` draws, read from Rust (the arrays the outlines upload), asked again
# while busy.
func _chunk_looks(chunk: Vector2i) -> Array:
	var deadline := Time.get_ticks_msec() + TIMEOUT_MS
	while Time.get_ticks_msec() < deadline:
		var drawn: Dictionary = _simulation.try_get_parcels_in_chunk(chunk.x, chunk.y)
		if not bool(drawn.get("busy", true)):
			return _looks(drawn)
		await process_frame
	_expect(false, "chunk %s is read" % chunk)
	return []

func _await_chunk_look(chunk: Vector2i, look: int, present: bool) -> bool:
	var deadline := Time.get_ticks_msec() + TIMEOUT_MS
	while Time.get_ticks_msec() < deadline:
		if (look in await _chunk_looks(chunk)) == present:
			return true
		await process_frame
	return false

func _counters() -> Array:
	return [_tool.hover_queries, _outlines.hover_uploads, _outlines.uploads, _outlines.fetches,
		_outlines.state_queries, _outlines.preview_uploads, _simulation.get_zone_previews(),
		_simulation.get_paint_hover_counts()]

# --- The steps ---

# Idle with the zoning tool off: the hover and the curb lines ask and upload nothing.
func _test_idle_off() -> void:
	var before := _counters()
	await _frames(120)
	_expect(_counters() == before, "idle with the tool off over 120 frames: nothing asked, cut or uploaded: %s then %s" % [before, _counters()])

# Step 3: the tiles as Rust lists them.
func _test_tiles() -> void:
	await _key(KEY_Z)
	await process_frame
	var panel: Node = _ui.build_menu.panel
	_expect(_outlines.shown and not _tool.active, "Z shows the parcels and paints nothing yet")
	var keys: Array = panel.tiles.map(func(tile: Button) -> String: return tile.item["key"])
	_expect(keys == ["control:0", "control:1", "value:1", "value:2", "value:3", "value:4", "value:5", "value:6", "value:7", "value:10", "value:0"],
		"Street, Block, the seven land uses, keep empty, erase: %s" % [keys])
	for entry: Dictionary in _simulation.paint_values():
		var item: Dictionary = panel.tile("value:%d" % int(entry["code"])).item
		_expect(item["strip_name"] == str(entry["name"]), "value %d has Rust's name on the strip" % int(entry["code"]))
	for tile: Dictionary in _simulation.paint_control_tiles():
		_expect(panel.tile("control:%d" % int(tile["code"])).item["name"] == str(tile["name"]), "control %d has Rust's name" % int(tile["code"]))
	await _pick("control:0")
	await _pick("value:%d" % SHOPS)
	_expect(_tool.control == 0 and _tool.value == SHOPS, "the tiles pick Street and shops")

# Step 1: the hover, by pointer moves with no button held.
func _test_hover() -> void:
	var controls: Node = _ui.build_menu.zoning
	await _hover_at(Vector2(-60, -98))
	_expect(not _tool.hover.is_empty() and bool(_tool.hover.get("found", false)) and _outlines.hover_mesh() != null, "the hover draws the run a press there takes: %s" % [_tool.hover.keys()])
	_expect(HOVER_LOOK in _looks(_tool.hover.get("curb", {})), "the hover's line is in its own look")
	# along the same run on the street: the same answer, nothing laid or uploaded
	var uploads: int = _outlines.hover_uploads
	await _hover_at(Vector2(-50, -98))
	await _hover_at(Vector2(-40, -98))
	_expect(_outlines.hover_uploads == uploads, "a pointer along one run uploads once: %d then %d" % [uploads, _outlines.hover_uploads])
	# Block: the block's lines
	await _pick("control:1")
	await _hover_at(Vector2(-60, -50))
	_expect(bool(_tool.hover.get("found", false)) and _outlines.hover_mesh() != null, "the Block hover draws the block's sides")
	await _pick("control:0")
	# idle with the tool on and the pointer still
	await _hover_at(Vector2(-60, -98))
	var before := _counters()
	await _frames(120)
	_expect(_counters() == before, "idle with the tool on and the pointer still over 120 frames: nothing asked, cut or uploaded: %s then %s" % [before, _counters()])
	_expect(not _tool.is_processing(), "the zoning tool has no frame work")
	# nothing within reach: said, and nothing drawn
	_camera.focus_on(Vector3(-190, 0, -170), 120.0)
	await _frames(3)
	await _hover_at(Vector2(-200, -180))
	_expect(not bool(_tool.hover.get("found", true)) and _outlines.hover_mesh() == null and controls.status_text() != "", "far from every street the hover draws nothing and says why: '%s'" % controls.status_text())
	_camera.focus_on(Vector3.ZERO, 150.0)
	await _frames(3)

# Steps 2 and 4: curb lines of standing zoning and of keep empty, their change at a release and
# at undo; the words during a drag and at its release; the snap's mark; the parcel under the
# pointer.
func _test_curbs_and_words() -> void:
	var controls: Node = _ui.build_menu.zoning
	var shops_look := CURB_LOOK_BASE + SHOPS
	var sw := Vector2i(-1, -1)
	_expect(not (shops_look in await _chunk_looks(sw)), "no shops' curb line before the drag")
	# a short stretch: the words with the least length, then the release's
	await _drag([Vector2(-100, -98), Vector2(-90, -98)], false)
	_expect(controls.status_text().contains("of at least"), "a short stretch says its least length: '%s'" % controls.status_text())
	# round V1: drawn in its own look (the stretch dashed) before the words say it
	var short_looks := _looks(_tool.preview.get("curb", {}))
	_expect(SHORT_LOOK in short_looks and not (STRETCH_LOOK in short_looks), "a short stretch is drawn in its own look: %s" % [short_looks])
	_button(_screen(Vector2(-90, -98)), false)
	await process_frame
	_expect(int(_committed[-1].get("written", -1)) == 0 and str(_committed[-1].get("line", "")).contains("too short") and controls.status_text() == str(_committed[-1]["line"]), "the release says it was too short: %s" % [_committed[-1]])
	# a drag to the run's end: its mark, then the release's parcels and curb line
	await _drag([Vector2(-100, -98), Vector2(-60, -98), Vector2(-2, -98)], false)
	var curb: Dictionary = _tool.preview.get("curb", {})
	_expect(int(_tool.preview.get("snaps", 0)) >= 1 and SNAP_LOOK in _looks(curb), "the snapped end is marked: %d" % int(_tool.preview.get("snaps", 0)))
	_button(_screen(Vector2(-2, -98)), false)
	await process_frame
	var line := str(_committed[-1].get("line", ""))
	_expect(int(_committed[-1].get("written", 0)) == 1 and int(_committed[-1].get("parcels", 0)) >= 1 and line.contains("parcel"), "the release says how many parcels: %s" % [_committed[-1]])
	_expect(await _await_chunk_look(sw, shops_look, true), "the zoned stretch draws its curb line in the shops' look")
	await _settle_outlines()
	# the parcel under the pointer and its words
	await _hover_at(Vector2(-70, -80))
	_expect(bool(_tool.hover.get("parcel", false)) and controls.status_text().ends_with("free"), "the hover names the parcel under the pointer: '%s'" % controls.status_text())
	# keep empty on block NE's south side: its own dashed look, and gone again at undo
	var ne := Vector2i(0, 0)
	var kept_look := CURB_LOOK_BASE + KEEP_EMPTY
	await _pick("value:%d" % KEEP_EMPTY)
	await _drag([Vector2(20, 3), Vector2(90, 3)])
	_expect(str(_committed[-1].get("line", "")).begins_with("Kept"), "keep empty says so: %s" % [_committed[-1]])
	_expect(await _await_chunk_look(ne, kept_look, true), "keep empty draws its curb line in its own look")
	await _settle_outlines()
	await _key(KEY_Z, true)
	_expect(await _await_chunk_look(ne, kept_look, false), "undo takes the keep-empty line away")
	await _pick("value:%d" % SHOPS)

# Step 4: Escape and right-click cancel with no line left on the ground.
func _test_cancels() -> void:
	for how in ["escape", "right-click"]:
		var commits := _committed.size()
		await _drag([Vector2(20, 98), Vector2(90, 98)], false)
		_expect(_outlines.curb_mesh() != null, "%s: the stretch is drawn" % how)
		if how == "escape":
			await _key(KEY_ESCAPE)
		else:
			_button(_screen(Vector2(90, 98)), true, MOUSE_BUTTON_RIGHT)
			_button(_screen(Vector2(90, 98)), false, MOUSE_BUTTON_RIGHT)
			await process_frame
		_expect(_tool.preview.is_empty() and _outlines.curb_mesh() == null and _outlines.preview_chunks().is_empty(), "%s cancels with no line left on the ground" % how)
		_button(_screen(Vector2(90, 98)), false)
		await process_frame
		_expect(_committed.size() == commits, "%s: the release after it writes nothing" % how)
		_expect(_input.is_land_paint(), "%s keeps the zoning tool" % how)

# The Ctrl key alone going down or up, a frame after it.
func _ctrl(down: bool) -> void:
	var event := InputEventKey.new()
	event.keycode = KEY_CTRL
	event.pressed = down
	event.ctrl_pressed = down
	_send(event)
	await process_frame

# Whether two curb meshes of Rust's answers hold the same vertices.
func _same_curb(a: Dictionary, b: Dictionary) -> bool:
	var va: PackedVector3Array = a.get("vertices", PackedVector3Array())
	var vb: PackedVector3Array = b.get("vertices", PackedVector3Array())
	return not va.is_empty() and va == vb

# Round F7: with the Street control chosen, Ctrl held makes the hover and the click the Block
# control's (the tile unchanged); Ctrl+Z still undoes and starts nothing; Ctrl going down during
# a Street drag leaves it a Street drag; Ctrl up gives the Street control back at the next event.
# Block SE (x 0 to 120, z -100 to 0) is unzoned here.
func _test_ctrl_block() -> void:
	var controls: Node = _ui.build_menu.zoning
	var at := Vector2(60, -90)
	await _pick("control:1")
	await _hover_at(at)
	var block_curb: Dictionary = _tool.hover.get("curb", {})
	_expect(bool(_tool.hover.get("found", false)) and not block_curb.is_empty(), "the Block hover at %s draws the block's curb" % at)
	await _pick("control:0")
	await _hover_at(at)
	var street_curb: Dictionary = _tool.hover.get("curb", {})
	_expect(not _same_curb(street_curb, block_curb), "the Street hover there is the run, not the block")
	# Ctrl held: the hover is the Block hover, the tile stays Street
	await _ctrl(true)
	_move(_screen(at), false, true)
	await _settle_tool()
	_expect(_tool.control == 0 and controls.controls.selected == 0 and _tool.control_in_force() == 1, "Ctrl puts Block in force and changes no tile")
	_expect(_same_curb(_tool.hover.get("curb", {}), block_curb), "the Ctrl hover is the Block hover")
	# a Ctrl click zones the block; Ctrl+Z takes it back and starts nothing
	var commits := _committed.size()
	_button(_screen(at), true, MOUSE_BUTTON_LEFT, true)
	await process_frame
	_expect(int(_tool.preview.get("control", -1)) == 1, "a Ctrl press is a Block press: %s" % [_tool.preview.get("control")])
	_button(_screen(at), false, MOUSE_BUTTON_LEFT, true)
	await process_frame
	_expect(_committed.size() == commits + 1, "the Ctrl click releases")
	var by_ctrl: Dictionary = _committed[-1]
	_expect(int(by_ctrl.get("written", 0)) >= 1 and str(by_ctrl.get("line", "")).contains("whole block"), "the Ctrl click zones the whole empty block: %s" % [by_ctrl])
	await _settle_outlines()
	_move(_screen(at), false, true)
	await _settle_tool()
	_expect(controls.status_text().contains("zoned already"), "a second Ctrl click there would write nothing, and the hover says so: '%s'" % controls.status_text())
	await _key(KEY_Z, true)
	await _settle_undo()
	await _settle_tool()
	_expect(_committed.size() == commits + 1 and _tool.preview.is_empty(), "Ctrl+Z starts no gesture")
	_move(_screen(at), false, true)
	await _settle_tool()
	_expect(_same_curb(_tool.hover.get("curb", {}), block_curb), "Ctrl+Z undid the Ctrl click: the block is whole again")
	# macOS sends a Ctrl+click as the right button: it zones the same, whichever way Ctrl goes up,
	# and leaves the tool running
	_tool.ctrl_click_is_right = true
	_button(_screen(at), true, MOUSE_BUTTON_RIGHT, true)
	await process_frame
	_button(_screen(at), false, MOUSE_BUTTON_RIGHT, false)
	await process_frame
	_expect(_committed.size() == commits + 2 and int(_committed[-1].get("written", -1)) == int(by_ctrl.get("written", -2)), "a macOS Ctrl click zones what a Ctrl click does: %s" % [_committed[-1]])
	_expect(_tool.active, "a macOS Ctrl click keeps the Zoning tool")
	commits += 1
	await _settle_outlines()
	await _key(KEY_Z, true)
	await _settle_undo()
	await _settle_tool()
	_move(_screen(at), false, true)
	await _settle_tool()
	# the Block control's click there zones what the Ctrl click zoned
	await _ctrl(false)
	await _pick("control:1")
	_move(_screen(at))
	_button(_screen(at), true)
	await process_frame
	_button(_screen(at), false)
	await process_frame
	var by_block: Dictionary = _committed[-1]
	_expect(_committed.size() == commits + 2 and int(by_block.get("written", -1)) == int(by_ctrl.get("written", -2)) and str(by_block.get("line", "")) == str(by_ctrl.get("line", "")), "the Block click zones what the Ctrl click zoned: %s and %s" % [by_block, by_ctrl])
	await _settle_outlines()
	await _key(KEY_Z, true)
	await _settle_undo()
	await _settle_tool()
	# Ctrl up: the Street control's hover again at the next pointer event
	await _pick("control:0")
	await _ctrl(false)
	await _hover_at(at)
	_expect(_tool.control_in_force() == 0 and _same_curb(_tool.hover.get("curb", {}), street_curb), "Ctrl up: the Street hover again")
	# Ctrl going down during a Street drag leaves it a Street drag
	var a := _screen(Vector2(20, -98))
	_move(a)
	_button(a, true)
	await process_frame
	await _ctrl(true)
	_move(_screen(Vector2(100, -98)), true, true)
	await process_frame
	await _settle_tool()
	_expect(int(_tool.preview.get("control", -1)) == 0 and float(_tool.preview.get("length_m", 0.0)) > 50.0, "Ctrl during a drag keeps the Street drag: %s" % [_tool.preview.get("control")])
	_button(_screen(Vector2(100, -98)), false, MOUSE_BUTTON_LEFT, true)
	await process_frame
	_expect(int(_committed[-1].get("written", 0)) == 1 and not str(_committed[-1].get("line", "")).contains("block"), "the drag writes its one stretch: %s" % [_committed[-1]])
	await _settle_outlines()
	await _key(KEY_Z, true)
	await _settle_undo()
	await _ctrl(false)
	await _settle_tool()

# Step 3: the chosen value and control survive leaving the tool and choosing it again.
func _test_kept_choice() -> void:
	await _pick("control:1")
	await _pick("value:%d" % INDUSTRY)
	await _key(KEY_R)
	_expect(not _input.is_land_paint() and not _tool.active and _outlines.hover_mesh() == null, "R leaves the zoning tool and its hover")
	await _key(KEY_ESCAPE)
	await _key(KEY_Z)
	await process_frame
	_expect(_tool.control == 1 and _tool.value == INDUSTRY, "the control and value are kept: %d, %d" % [_tool.control, _tool.value])
	_expect(_ui.build_menu.panel.tile("control:1").chosen, "the control's tile is marked")
