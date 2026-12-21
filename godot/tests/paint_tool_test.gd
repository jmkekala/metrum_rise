# SPDX-License-Identifier: GPL-3.0-or-later

## The zoning tool (`PARCEL-09`, rounds T1 and F3, `docs/parcels.md` 20.6): the drag, the Block
## click and the click through the native bridge on a town of four blocks (each answer drawn as
## Rust gives it: the stretch's length and curb line, whether the release writes, the parcels
## previewed once the poll lands; the release zones; undo and redo through the simulation thread
## take it back and zone it again; a short stretch and a click across cuts are refused with
## Rust's words; code 11, the paint's removed park, and codes 8 and 9, the retired industrial
## medium and high (`PARCEL-82`), begin nothing), the nine values (round F4),
## and the tool script's events against a recording stub: a release commits once at the release
## point; escape, right-click, a change of control or value, a
## release over the interface and deactivation cancel without a commit; a held core's move is
## asked again on the next frame, and a pending preview is polled until it lands.
extends SceneTree

const PaintToolScript := preload("res://scripts/tools/paint_tool.gd")
const PaintControlsScript := preload("res://scripts/ui/paint_controls.gd")
const TIMEOUT_MS := 20000

# Records the zoning calls the tool makes; answers every pointer query with `hit` (`false`, a
# held core, while `busy` counts down).
class PaintSimulationStub extends Node3D:
	var hit := Vector3(5, 0, 20)
	var busy := 0
	var pending := 0
	var calls: Array[String] = []
	var begins: Array = []
	var commits: Array = []

	func intersect_world_surface(_origin: Vector3, _direction: Vector3, _wait := false) -> Vector3:
		return hit

	func hover_world_surface(_origin: Vector3, _direction: Vector3) -> Variant:
		if busy > 0:
			busy -= 1
			return false
		return hit

	func paint_begin(control: int, value: int, at: Vector2) -> Dictionary:
		calls.append("begin")
		begins.append([control, value, at])
		return {"active": true, "pending": false}

	func paint_move(_at: Vector2) -> Dictionary:
		calls.append("move")
		return {"active": true, "pending": pending > 0}

	func paint_preview() -> Dictionary:
		calls.append("preview")
		pending -= 1
		return {"ready": pending == 0, "pending": pending > 0, "chunks": PackedInt32Array(), "meshes": []}

	func paint_commit(at: Vector2) -> Dictionary:
		calls.append("commit")
		commits.append(at)
		return {"written": 1, "click": false, "reason": ""}

	func paint_cancel() -> void:
		calls.append("cancel")

	# The hover's questions, counted apart from the drag's calls.
	var hovers := 0

	func paint_hover(_control: int, _value: int, _at: Vector2) -> Dictionary:
		hovers += 1
		return {"busy": false, "changed": false}

	func paint_hover_clear() -> void:
		pass

	func paint_hover_preview_end() -> void:
		calls.append("hover_preview_end")

	# Rust's order: the seven land uses, keep empty, erase.
	func paint_values() -> Array:
		var values := []
		for code in [1, 2, 3, 4, 5, 6, 7, 10, 0]:
			values.append({"code": code, "name": str(code), "color": Color.WHITE, "icon": "zoning", "tooltip": "tip %d" % code, "zones": code in range(1, 8), "stocked": code != 5})
		return values

	func paint_control_tiles() -> Array:
		return [{"code": 0, "icon": "road", "name": "Street", "tooltip": "drag"}, {"code": 1, "icon": "fill", "name": "Block", "tooltip": "click"}]

var _failures := 0
var simulation: SimulationNode

func _initialize() -> void:
	call_deferred("_run")

func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures += 1
		push_error(message)

func _run() -> void:
	await _test_tool_events()
	simulation = SimulationNode.new()
	root.add_child(simulation)
	await _test_bridge()
	simulation.free()
	if _failures == 0:
		print("paint_tool_test: PASS")
	quit(0 if _failures == 0 else 1)

func _press(pressed: bool, button := MOUSE_BUTTON_LEFT) -> InputEventMouseButton:
	var event := InputEventMouseButton.new()
	event.button_index = button
	event.pressed = pressed
	return event

# Presses, moves once and then ends the drag with `finish`; returns the calls it made.
func _gesture(tool: Node3D, sim: PaintSimulationStub, finish: Callable) -> Array[String]:
	sim.calls.clear()
	tool._unhandled_input(_press(true))
	tool._input(InputEventMouseMotion.new())
	finish.call()
	return sim.calls.duplicate()

func _test_tool_events() -> void:
	var scene := Node3D.new()
	root.add_child(scene)
	var sim := PaintSimulationStub.new()
	sim.name = "SimulationNode"
	scene.add_child(sim)
	var camera := Camera3D.new()
	scene.add_child(camera)
	camera.position = Vector3(0, 100, 100)
	camera.look_at(Vector3.ZERO)
	camera.current = true
	var tool: Node3D = PaintToolScript.new()
	scene.add_child(tool)
	_expect(tool.simulation_node == sim, "The tool finds the SimulationNode beside it")
	tool.active = true
	tool.control = PaintToolScript.DragControl.BLOCK
	tool.value = 10
	var calls := _gesture(tool, sim, func(): tool._input(_press(false)))
	_expect(calls == ["begin", "move", "commit"], "A release commits once at the release point: %s" % [calls])
	_expect(sim.begins[-1] == [1, 10, Vector2(5, 20)], "Rust receives the control, value and (x, z): %s" % [sim.begins[-1]])
	_expect(sim.commits[-1] == Vector2(5, 20), "Rust receives the release point: %s" % [sim.commits[-1]])
	var escape := InputEventKey.new()
	escape.keycode = KEY_ESCAPE
	escape.pressed = true
	var cancels := {
		"escape": func(): tool._input(escape),
		"right-click": func(): tool._input(_press(true, MOUSE_BUTTON_RIGHT)),
		"a change of control": func(): tool.control = PaintToolScript.DragControl.STREET,
		"a change of value": func(): tool.value = 3,
		"deactivation": func(): tool.active = false,
	}
	for name in cancels:
		tool.active = true
		calls = _gesture(tool, sim, cancels[name])
		_expect(calls == ["begin", "move", "cancel"], "%s cancels without a commit: %s" % [name, calls])
		sim.calls.clear()
		tool._input(_press(false))
		_expect(sim.calls.is_empty(), "%s: the release after it does nothing: %s" % [name, sim.calls])
	# A release over the interface: a control under the pointer.
	tool.active = true
	var panel := Panel.new()
	panel.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	var layer := CanvasLayer.new()
	scene.add_child(layer)
	layer.add_child(panel)
	var over := InputEventMouseMotion.new()
	over.position = Vector2(20, 20)
	over.global_position = over.position
	calls = _gesture(tool, sim, func():
		root.push_input(over)
		tool._input(_press(false)))
	_expect(root.gui_get_hovered_control() == panel, "The fixture's pointer is over the panel")
	_expect(calls.has("cancel") and not calls.has("commit"), "A release over the interface cancels: %s" % [calls])
	layer.free()
	# Round FT's rule in the tool: a move while the core is held is asked again on the next frames
	# until the hover answers; a pending preview is polled until it lands; then nothing a frame.
	tool._unhandled_input(_press(true))
	sim.calls.clear()
	sim.busy = 2
	sim.pending = 2
	tool._input(InputEventMouseMotion.new())
	_expect(sim.calls.is_empty() and tool.is_processing(), "A held core's move waits for the next frame: %s" % [sim.calls])
	var deadline := Time.get_ticks_msec() + TIMEOUT_MS
	while tool.is_processing() and Time.get_ticks_msec() < deadline:
		await process_frame
	_expect(sim.calls.has("move") and sim.calls.count("preview") == 2, "The move is asked again and the preview polled until it lands: %s" % [sim.calls])
	sim.calls.clear()
	for frame in range(5):
		await process_frame
	_expect(sim.calls.is_empty() and not tool.is_processing(), "Nothing a frame once settled: %s" % [sim.calls])
	tool.cancel()
	# Inactive, a press does nothing.
	tool.active = false
	sim.calls.clear()
	tool._unhandled_input(_press(true))
	_expect(sim.calls.is_empty(), "An inactive tool ignores the press")
	# The controls: Street and Block, the nine values in Rust's order with the unstocked one
	# greyed, and Rust's tooltips.
	tool.active = true
	var controls: Control = PaintControlsScript.new()
	controls.paint_tool = tool
	scene.add_child(controls)
	_expect(controls._values.get_child_count() == 9 and controls.value_codes() == [1, 2, 3, 4, 5, 6, 7, 10, 0], "Nine values in Rust's order: %s" % [controls.value_codes()])
	_expect(controls.value_tile(3).tooltip_text == "tip 3" and controls.control_tile(1).tooltip_text == "click", "The tooltips are Rust's")
	_expect(controls.value_tile(5).tooltip_text != "", "A value without stock says so")
	controls._controls.button(1).pressed.emit()
	_expect(tool.control == PaintToolScript.DragControl.BLOCK, "The Block tile picks the Block control")
	controls.value_tile(7).pressed.emit()
	_expect(tool.value == 7, "A value tile selects its code")
	controls._controls.button(0).pressed.emit()
	_expect(tool.control == PaintToolScript.DragControl.STREET, "The Street tile picks the drag")
	scene.free()

func _commit_road(a: Vector2, b: Vector2) -> bool:
	var generation := simulation.get_network_render_generation()
	simulation.add_road_with_snap(PackedVector3Array([Vector3(a.x, 0, a.y), Vector3(b.x, 0, b.y)]), 1, 1, true)
	var deadline := Time.get_ticks_msec() + TIMEOUT_MS
	while Time.get_ticks_msec() < deadline:
		if simulation.get_network_render_generation() > generation:
			return true
		await process_frame
	_expect(false, "the town's street %s to %s must commit" % [a, b])
	return false

# The zoned free parcels of land use `code` the town's four chunks draw; the read answers busy
# while the simulation thread holds the core, and is asked again.
func _zoned(code: int) -> int:
	var count := 0
	for chunk in [Vector2i(-1, -1), Vector2i(0, -1), Vector2i(-1, 0), Vector2i(0, 0)]:
		var drawn := {}
		var deadline := Time.get_ticks_msec() + TIMEOUT_MS
		while Time.get_ticks_msec() < deadline:
			drawn = simulation.try_get_parcels_in_chunk(chunk.x, chunk.y)
			if not bool(drawn.get("busy", true)):
				break
			await process_frame
		var uses: PackedByteArray = drawn.get("land_uses", PackedByteArray())
		var built: PackedByteArray = drawn.get("built", PackedByteArray())
		for i in range(uses.size()):
			if built[i] == 0 and uses[i] == code:
				count += 1
	return count

# Waits until the town holds `count` free parcels of land use `code` (an undo or redo runs on the
# simulation thread).
func _await_zoned(code: int, count: int) -> bool:
	var deadline := Time.get_ticks_msec() + TIMEOUT_MS
	while Time.get_ticks_msec() < deadline:
		if await _zoned(code) == count:
			return true
		await process_frame
	return false

# A drag through the bridge: the press at the first point, a move to each other; returns the last
# answer. The preview is polled until it lands, under the deadline; `landed` gets its result.
func _drag(control: int, value: int, points: Array, landed: Array) -> Dictionary:
	var answer: Dictionary = simulation.paint_begin(control, value, points[0])
	for point in points.slice(1):
		answer = simulation.paint_move(point)
	var deadline := Time.get_ticks_msec() + TIMEOUT_MS
	var pending := bool(answer.get("pending", false))
	while pending and Time.get_ticks_msec() < deadline:
		var laid: Dictionary = simulation.paint_preview()
		pending = bool(laid.get("pending", false))
		if bool(laid.get("ready", false)):
			landed.append(laid)
		await process_frame
	_expect(not pending, "the drag's preview lands before the deadline")
	return answer

func _test_bridge() -> void:
	_expect(simulation.create_blank_world(512.0, 512.0, 8.0, 0.0), "The zoning fixture loads")
	simulation.set_simulation_speed(0.0)
	for z in [-100.0, 0.0, 100.0]:
		if not await _commit_road(Vector2(-120, z), Vector2(120, z)):
			return
	for x in [-120.0, 0.0, 120.0]:
		if not await _commit_road(Vector2(x, -100), Vector2(x, 100)):
			return
	# Round F4: the tool's nine values in Rust's order, no park; each with a tooltip.
	var values: Array = simulation.paint_values()
	var codes := []
	for entry in values:
		var code := int(entry["code"])
		codes.append(code)
		_expect(entry.has("name") and entry.has("color") and entry.has("icon") and entry.has("stocked") and str(entry.get("tooltip", "")) != "", "Value %d is listed whole" % code)
		_expect(bool(entry["zones"]) == (code >= 1 and code <= 7), "Value %d zones only as a land use" % code)
	_expect(codes == [1, 2, 3, 4, 5, 6, 7, 10, 0], "Nine values, the land uses, keep empty, erase; no park, no industrial medium or high: %s" % [codes])
	var tiles: Array = simulation.paint_control_tiles()
	_expect(tiles.size() == 2 and str(tiles[0]["name"]) == "Street" and str(tiles[1]["name"]) == "Block" and str(tiles[0]["tooltip"]) != "" and str(tiles[1]["tooltip"]) != "", "Two control tiles with Rust's tooltips")
	var outside: Dictionary = simulation.paint_begin(7, 1, Vector2(0, 0))
	_expect(not bool(outside.get("active", true)), "An unknown control begins nothing")
	_expect(int(simulation.paint_commit(Vector2(0, 0)).get("written", -1)) == 0, "Nothing to commit without a drag")
	# code 11 was the paint's park (round F5 removed it): an unknown value, as any other
	var eleven: Dictionary = simulation.paint_begin(0, 11, Vector2(-60, -97))
	_expect(not bool(eleven.get("active", true)), "An unknown value (11, the park's old code) begins nothing")
	# codes 8 and 9 were industrial medium and high (`PARCEL-82` retired them): unknown values
	for retired in [8, 9]:
		var answer_retired: Dictionary = simulation.paint_begin(0, retired, Vector2(-60, -97))
		_expect(not bool(answer_retired.get("active", true)), "A retired value (%d) begins nothing" % retired)

	# A drag of shops along block SW's south curb (z = -95), pressed on the street.
	var landed := []
	var answer := await _drag(0, 4, [Vector2(-100, -97), Vector2(-80, -97), Vector2(-50, -97)], landed)
	var curb: Dictionary = answer.get("curb", {})
	_expect(bool(answer.get("active", false)) and absf(float(answer.get("length_m", 0.0)) - 50.0) < 1.0 and bool(answer.get("long_enough", false)) and int(answer.get("lines", 0)) == 1, "The drag answers its 50 m stretch: %s" % [answer.get("length_m")])
	_expect(not (curb.get("indices", PackedInt32Array()) as PackedInt32Array).is_empty(), "The stretch's curb line is laid on the ground")
	_expect(not landed.is_empty() and not (landed[-1].get("chunks", PackedInt32Array()) as PackedInt32Array).is_empty(), "The drag's parcels are previewed")
	var shops_before := await _zoned(4)
	var result: Dictionary = simulation.paint_commit(Vector2(-50, -97))
	_expect(int(result.get("written", 0)) == 1 and not bool(result.get("click", true)), "The release zones the stretch: %s" % [result])
	var shops := await _zoned(4)
	_expect(shops > shops_before, "Shop parcels along the stretch: %d" % shops)
	_expect(simulation.undo_action(), "The drag's undo is queued")
	_expect(await _await_zoned(4, shops_before), "Undo takes the stretch back")
	_expect(simulation.redo_terrain_action(), "The drag's redo is queued")
	_expect(await _await_zoned(4, shops), "Redo zones it again")

	# A Block click of industry in block NE (x 0 to 120, z -100 to 0).
	answer = await _drag(1, 7, [Vector2(60, -50)], landed)
	_expect(bool(answer.get("active", false)) and int(answer.get("lines", 0)) >= 1, "The Block press holds the block's lines: %s" % [answer.get("lines")])
	result = simulation.paint_commit(Vector2(60, -50))
	_expect(int(result.get("written", 0)) >= 1, "The Block click zones the block's sides: %s" % [result])
	_expect(await _zoned(7) > 0, "Industry parcels in block NE")

	# A click across cuts on a shop parcel: nothing, and the words.
	answer = await _drag(0, 7, [Vector2(-75, -80)], landed)
	result = simulation.paint_commit(Vector2(-75, -80))
	_expect(int(result.get("written", -1)) == 0 and bool(result.get("click", false)) and str(result.get("reason", "")) != "", "A click across cuts says to drag: %s" % [result])
	_expect(await _zoned(4) == shops, "The click wrote nothing")

	# A stretch of shops shorter than their least width: refused with its words.
	answer = await _drag(0, 4, [Vector2(-100, 7), Vector2(-90, 7)], landed)
	_expect(not bool(answer.get("long_enough", true)) and float(answer.get("least_m", 0.0)) > 20.0, "A 10 m stretch of shops is short of %.2f m" % float(answer.get("least_m", 0.0)))
	result = simulation.paint_commit(Vector2(-90, 7))
	_expect(int(result.get("written", -1)) == 0 and str(result.get("reason", "")) != "", "The short stretch is refused with its words: %s" % [result])

	# A cancelled drag writes nothing.
	answer = await _drag(0, 1, [Vector2(-100, 7), Vector2(-30, 7)], landed)
	simulation.paint_cancel()
	_expect(int(simulation.paint_commit(Vector2(-30, 7)).get("written", -1)) == 0, "A cancelled drag leaves nothing to commit")
	_expect(await _zoned(1) == 0, "A cancelled drag wrote nothing")
