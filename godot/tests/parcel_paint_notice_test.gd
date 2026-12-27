# SPDX-License-Identifier: GPL-3.0-or-later

## What the paint tool tells the player (`PARCEL-09` part 2, round X1, `docs/parcels.md` 19.27), by
## events through the input routing in the game scene, on the parcel town of round R1b's demolition
## fixture (`METRUM_ROAD_DEMOLITION_FIXTURE` with its spec in `<fixture>.json`,
## `record_road_demolition_fixture`, its only save since round DF; houses on built parcels,
## painted blocks of six land uses), and on round T3's street town (a street on a flat blank world,
## the land north of it painted with houses, the frozen test pack loaded). A refused undo (bar X1-4): a road through the house block takes
## the houses on its parcels and Ctrl+Z takes it back with no word; half of it drawn again and a
## building taken meanwhile by the no-build flag (which keeps no undo record), Ctrl+Z is refused
## and the notice says why, once; a building bulldozed and another taken so, Ctrl+Z is refused with
## the bulldoze's reason. The reason line (bar X1-5): with the paint tool
## chosen, the pointer resting on each zoned free parcel shows the reason Rust gives for it, nothing
## for one that can be built, and nothing once the pointer moves on. Headless.
extends SceneTree

const TestPacks := preload("res://tests/test_packs.gd")
const TIMEOUT_MS := 30000

var _failures := 0
var _main: Node
var _simulation: Node
var _input: Node
var _ui: Node
var _camera: Camera3D
var _tool: Node3D
var _notice: CanvasLayer
var _spec: Dictionary
var _fixture := ""

func _initialize() -> void:
	call_deferred("_run")

func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures += 1
		push_error(message)

func _run() -> void:
	root.size = Vector2i(1920, 1080)
	var fixture := OS.get_environment("METRUM_ROAD_DEMOLITION_FIXTURE")
	_expect(FileAccess.file_exists(fixture), "METRUM_ROAD_DEMOLITION_FIXTURE must name the parcel town, got '%s'" % fixture)
	var spec = JSON.parse_string(FileAccess.get_file_as_string(fixture + ".json"))
	_expect(spec is Dictionary and spec.has("parcel_stroke"), "the parcel town's spec must load")
	if _failures > 0:
		quit(1)
		return
	_spec = spec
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
	_notice = _input.undo_notice
	_expect(_tool != null and _notice != null, "the scene holds the paint tool and the undo notice")
	# Round T3's street town: a street on a flat blank world, the land north of it painted with
	# houses by the paint tool.
	_expect(_simulation.create_blank_world(512.0, 512.0, 8.0, 0.0), "the blank world loads")
	await _hand_over()
	# the frozen test pack (`TOOLS-57`): the land uses' buildings, for the reason line
	_expect(_simulation.load_asset_packs(TestPacks.mods_root(), PackedStringArray(["kuopio-test"])).is_empty(), "the frozen test pack loads")
	_simulation.add_road_with_snap(PackedVector3Array([Vector3(-80, 0, 0), Vector3(80, 0, 0)]), 1, 1, true)
	var deadline := Time.get_ticks_msec() + TIMEOUT_MS
	while _simulation.get_network_render_generation() == 0 and Time.get_ticks_msec() < deadline:
		await process_frame
	await _frames(5)
	await _test_reason_line()
	await _key(KEY_ESCAPE)
	_fixture = fixture
	await _load_town()
	await _test_refused_undo()
	await _load_town()
	await _test_redo_ended()
	_finish()

func _load_town() -> void:
	_expect(_simulation.load_game(_fixture), "the parcel town loads")
	await _hand_over()

func _hand_over() -> void:
	_input._refresh_after_world_load()
	_input.set_simulation_speed(0.0)
	var deadline := Time.get_ticks_msec() + TIMEOUT_MS
	while not _input.is_world_ready() and Time.get_ticks_msec() < deadline:
		await process_frame
	_expect(_input.is_world_ready(), "the world is handed over")
	_input.set_simulation_speed(0.0)

func _finish() -> void:
	_input._cancel_active_tool()
	_main.queue_free()
	await process_frame
	if _failures == 0:
		print("parcel_paint_notice_test: PASS")
	quit(0 if _failures == 0 else 1)

func _frames(count: int) -> void:
	for frame in count:
		await process_frame

func _wait(seconds: float) -> void:
	var until := Time.get_ticks_msec() + int(seconds * 1000.0)
	while Time.get_ticks_msec() < until:
		await process_frame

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

func _move(at: Vector2) -> void:
	var event := InputEventMouseMotion.new()
	event.position = at
	event.global_position = at
	_send(event)

func _click(control: Control) -> void:
	await process_frame
	var at: Vector2 = root.get_final_transform() * (control.get_global_transform_with_canvas() * (control.size * 0.5))
	_move(at)
	await process_frame
	for pressed in [true, false]:
		var event := InputEventMouseButton.new()
		event.button_index = MOUSE_BUTTON_LEFT
		event.pressed = pressed
		event.position = at
		event.global_position = at
		event.button_mask = MOUSE_BUTTON_MASK_LEFT if pressed else 0
		_send(event)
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

func _buildings() -> int:
	return int(_simulation.get_road_benchmark_state()["buildings"])

# The spec's road through the house block, or its first half (which leaves houses standing).
func _stroke(half: bool) -> PackedVector3Array:
	var ends: Array = _spec["parcel_stroke"]
	var a := Vector3(ends[0][0], ends[0][1], ends[0][2])
	var b := Vector3(ends[-1][0], ends[-1][1], ends[-1][2])
	return PackedVector3Array([a, a.lerp(b, 0.5) if half else b])

# Draws the road; true once it took houses on parcels (all the spec counts, for the whole road).
func _commit_stroke(half := false) -> bool:
	var before := _buildings()
	_simulation.add_road_with_snap(_stroke(half), 1, 1, true)
	var deadline := Time.get_ticks_msec() + TIMEOUT_MS
	while Time.get_ticks_msec() < deadline:
		await process_frame
		var taken := before - _buildings()
		if taken > 0 and (half or taken == int(_spec["parcel_count"])):
			await _frames(3)
			return true
	_expect(false, "the road takes houses on parcels: %d then %d" % [before, _buildings()])
	return false

# Ctrl+Z through the input routing; returns once the undo's answer was read.
func _undo() -> void:
	await _key(KEY_Z, true)
	var deadline := Time.get_ticks_msec() + TIMEOUT_MS
	while _notice.is_processing() and Time.get_ticks_msec() < deadline:
		await process_frame
	await _frames(2)

# The city changes outside the undo history, as growth changes it while the player plays: the
# no-build flag (which keeps no undo record) set on one street after another until a building
# standing beside one goes with it.
func _flag_until_a_building_goes() -> void:
	var before := _buildings()
	for edge in range(256):
		_simulation.set_no_building_spawn(edge, true)
		if _buildings() < before:
			return
	_expect(false, "the no-build flag takes a building among %d" % before)

# `UI-18`: a road edit has no redo, and its undo ends the redo history: Ctrl+Shift+Z after it
# says so on the notice instead of doing nothing silently.
func _test_redo_ended() -> void:
	var start := _buildings()
	if not await _commit_stroke():
		return
	var shown: int = _notice.shown_count
	await _undo()
	_expect(_buildings() == start and _notice.shown_count == shown, "the road's undo is accepted and shows nothing")
	await _key(KEY_Z, true, true)
	var deadline := Time.get_ticks_msec() + TIMEOUT_MS
	while _notice.is_processing() and Time.get_ticks_msec() < deadline:
		await process_frame
	await _frames(2)
	_expect(_notice.shown_count == shown + 1 and _notice.text().begins_with("Nothing to redo"), "a redo after a road's undo says the history ended: %d, '%s'" % [_notice.shown_count - shown, _notice.text()])
	_expect(_buildings() == start, "and changes nothing: %d of %d" % [_buildings(), start])
	print("parcel_paint_notice_test redo ended: '%s'" % _notice.text())

# Bar X1-4.
func _test_refused_undo() -> void:
	var start := _buildings()
	if not await _commit_stroke():
		return
	await _undo()
	_expect(_buildings() == start, "an accepted undo gives the houses back: %d of %d" % [_buildings(), start])
	_expect(_notice.shown_count == 0 and _notice.text() == "", "an accepted undo shows nothing: '%s'" % _notice.text())

	if not await _commit_stroke(true):
		return
	_flag_until_a_building_goes()
	var taken := _buildings()
	print("parcel_paint_notice_test road take: %d buildings left" % taken)
	await _undo()
	_expect(_buildings() == taken, "the refused undo changes nothing: %d, %d" % [_buildings(), taken])
	_expect(_notice.shown_count == 1, "the refusal is told once: %d" % _notice.shown_count)
	_expect(_notice.text().begins_with("Cannot undo") and _notice.text().contains("the road took"), "the road take's reason: '%s'" % _notice.text())
	print("parcel_paint_notice_test road take: '%s'" % _notice.text())
	await _frames(30)
	_expect(_notice.shown_count == 1 and not _notice.is_processing(), "told once, then nothing a frame")

	# The town again: a house on a parcel bulldozed, then another building taken by the flag: the
	# bulldoze's undo is refused.
	await _load_town()
	var house: Vector2 = await _a_house()
	_expect(house != Vector2.INF, "a house stands on a built parcel: %d buildings" % _buildings())
	if house == Vector2.INF:
		return
	var before := _buildings()
	var bulldozed: Dictionary = _simulation.bulldoze_at(house.x, house.y, true)
	_expect(bool(bulldozed.get("queued", false)), "the house's bulldoze is queued: %s" % bulldozed)
	var deadline := Time.get_ticks_msec() + TIMEOUT_MS
	while _buildings() == before and Time.get_ticks_msec() < deadline:
		await process_frame
	_flag_until_a_building_goes()
	var left := _buildings()
	await _undo()
	_expect(_buildings() == left, "the refused undo leaves the house gone: %d, %d" % [_buildings(), left])
	_expect(_notice.shown_count == 2 and _notice.text().contains("since the building was removed"), "the bulldoze's reason: %d, '%s'" % [_notice.shown_count, _notice.text()])
	print("parcel_paint_notice_test bulldoze: '%s'" % _notice.text())
	await _wait(_notice.HOLD_S + 0.5)
	_expect(_notice.text() == "", "the notice goes after its hold")

# A point of a house standing on a built parcel, found by the built parcels the chunks draw and
# the building picked on a 2 m grid over each one's box; `Vector2.INF` for none. A chunk read the
# held core answered busy is asked again on the next frame.
func _a_house() -> Vector2:
	for chunk in [Vector2i(-1, -1), Vector2i(0, -1), Vector2i(-1, 0), Vector2i(0, 0)]:
		var drawn: Dictionary = {}
		var deadline := Time.get_ticks_msec() + TIMEOUT_MS
		while Time.get_ticks_msec() < deadline:
			drawn = _simulation.try_get_parcels_in_chunk(chunk.x, chunk.y)
			if not bool(drawn.get("busy", true)):
				break
			await process_frame
		_expect(not bool(drawn.get("busy", true)), "the parcels of chunk %s are read" % chunk)
		var points: PackedVector2Array = drawn.get("points", PackedVector2Array())
		var starts: PackedInt32Array = drawn.get("starts", PackedInt32Array())
		var built: PackedByteArray = drawn.get("built", PackedByteArray())
		for i in range(starts.size()):
			if built[i] == 0:
				continue
			var end := starts[i + 1] if i + 1 < starts.size() else points.size()
			var box := Rect2(points[starts[i]], Vector2.ZERO)
			for k in range(starts[i], end):
				box = box.expand(points[k])
			for x in range(int(box.position.x), int(box.end.x), 2):
				for z in range(int(box.position.y), int(box.end.y), 2):
					if _simulation.pick_building_at(float(x), float(z)) != null:
						return Vector2(x, z)
	return Vector2.INF

# A point inside polygon `index` of a chunk's parcels: its vertices' mean, which lies inside the
# convex parcels; checked against the polygon by Rust's answer (`found`).
func _inside(points: PackedVector2Array, first: int, end: int) -> Vector2:
	var sum := Vector2.ZERO
	for i in range(first, end):
		sum += points[i]
	return sum / float(end - first)

# Bar X1-5.
func _test_reason_line() -> void:
	await _key(KEY_Z)
	var controls: Node = _ui.build_menu.zoning
	_camera.focus_on(Vector3(0, 0, 30), 160.0)
	await _frames(3)
	await _pick("control:1")
	# row houses (code 2): they leave parcels no building takes alone, so both kinds of line are
	# shown; houses take a generated plot (`PARCEL-13` round P13c) on every house parcel of this
	# land, and since round UN2 (`PARCEL-42`) the industry grain is sized for the largest
	# factory, so a factory takes its parcel alone here too (code 7 before)
	await _pick("value:2")
	var fill := _camera.unproject_position(Vector3(40, _simulation.get_height_at(Vector2(40, 30)), 30))
	_move(fill)
	for pressed in [true, false]:
		var event := InputEventMouseButton.new()
		event.button_index = MOUSE_BUTTON_LEFT
		event.pressed = pressed
		event.position = fill
		event.global_position = fill
		event.button_mask = MOUSE_BUTTON_MASK_LEFT if pressed else 0
		_send(event)
		await process_frame
	# the zoned free parcels the chunks draw
	var parcels := []
	for chunk in [Vector2i(-1, -1), Vector2i(0, -1), Vector2i(-1, 0), Vector2i(0, 0)]:
		var drawn: Dictionary = {}
		var deadline := Time.get_ticks_msec() + TIMEOUT_MS
		while Time.get_ticks_msec() < deadline:
			drawn = _simulation.try_get_parcels_in_chunk(chunk.x, chunk.y)
			if not bool(drawn.get("busy", true)):
				break
			await process_frame
		var points: PackedVector2Array = drawn.get("points", PackedVector2Array())
		var starts: PackedInt32Array = drawn.get("starts", PackedInt32Array())
		var uses: PackedByteArray = drawn.get("land_uses", PackedByteArray())
		var built: PackedByteArray = drawn.get("built", PackedByteArray())
		for i in range(starts.size()):
			if built[i] == 0 and uses[i] != 0:
				var end := starts[i + 1] if i + 1 < starts.size() else points.size()
				parcels.append(_inside(points, starts[i], end))
	_expect(parcels.size() > 3, "zoned free parcels north of the street: %d" % parcels.size())
	var shown := 0
	var empty := 0
	var off := 0
	var queries: int = controls.reason_queries
	for at: Vector2 in parcels:
		var screen := _camera.unproject_position(Vector3(at.x, _simulation.get_height_at(at), at.y))
		if not Rect2(Vector2(0, 200), Vector2(root.size) - Vector2(0, 400)).has_point(screen):
			off += 1
			continue
		_move(screen)
		# The motion lands on the next frame and restarts the rest; the rest then asks why.
		await process_frame
		var rest_deadline := Time.get_ticks_msec() + TIMEOUT_MS
		while not _tool._hovering and Time.get_ticks_msec() < rest_deadline:
			await process_frame
		_expect(_tool._hovering, "the rest at %s comes within %d ms" % [at, TIMEOUT_MS])
		var answer: Dictionary = _simulation.paint_refusal_at(at)
		if not bool(answer.get("found", false)):
			continue
		_expect(controls.reason_text() == str(answer["reason"]), "the line at %s is Rust's reason: '%s', '%s' (%s)" % [at, controls.reason_text(), answer["reason"], answer["refusal"]])
		if controls.reason_text() == "":
			empty += 1
		else:
			shown += 1
			print("parcel_paint_notice_test reason at %s: '%s' (%s, %.2f ms)" % [at, controls.reason_text(), answer["refusal"], answer["ms"]])
		_move(screen + Vector2(40, 0))
		await process_frame
		_expect(controls.reason_text() == "", "the line goes when the pointer moves on")
	print("parcel_paint_notice_test reason line: %d parcels, %d off the screen, %d with a reason, %d buildable, %d asked" % [parcels.size(), off, shown, empty, controls.reason_queries - queries])
	_expect(shown > 0, "a parcel no building takes shows its reason")
	_expect(empty > 0, "a parcel that can be built shows nothing")
	await _wait(_tool.REST_S + 0.2)
	var asked: int = controls.reason_queries
	await _wait(1.0)
	_expect(controls.reason_queries == asked, "a still pointer asks once a rest: %d then %d" % [asked, controls.reason_queries])
	# A rest while the simulation thread holds the core still asks why: its pointer waits for the
	# core (round FT; a busy hover read as no ground used to end the rest with nothing said).
	_expect(_simulation.debug_hold_core(20000), "the simulation thread holds the core")
	_tool._on_rest()
	_expect(controls.reason_queries == asked + 1, "a rest on a held core still asks why: %d then %d" % [asked, controls.reason_queries])
