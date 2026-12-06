# SPDX-License-Identifier: GPL-3.0-or-later

## The parcel paint tool (`PARCEL-09` part 2, round T1): one gesture of each kind through the
## native bridge on a town of four blocks (its last preview is what the commit writes; the same
## gesture again previews nothing; undo and redo through the simulation thread give it back and
## take it again), the twelve paint values, and the tool script's events against a recording
## stub: a release commits once; escape, right-click, a change of gesture, value or radius, a
## release over the interface and deactivation cancel without a commit.
extends SceneTree

const PaintToolScript := preload("res://scripts/tools/paint_tool.gd")
const PaintControlsScript := preload("res://scripts/ui/paint_controls.gd")

# Records the paint calls the tool makes; answers every pointer query with `hit`.
class PaintSimulationStub extends Node3D:
	var hit := Vector3(5, 0, 20)
	var calls: Array[String] = []
	var begins: Array = []

	func intersect_world_surface(_origin: Vector3, _direction: Vector3, _wait := false) -> Vector3:
		return hit

	func hover_world_surface(_origin: Vector3, _direction: Vector3) -> Vector3:
		return hit

	func paint_begin(tool: int, value: int, radius_m: float, at: Vector2) -> Dictionary:
		calls.append("begin")
		begins.append([tool, value, radius_m, at])
		return {"active": true, "count": 1}

	func paint_move(_at: Vector2) -> Dictionary:
		calls.append("move")
		return {"active": true, "count": 2}

	func paint_commit() -> int:
		calls.append("commit")
		return 2

	func paint_cancel() -> void:
		calls.append("cancel")

	func paint_values() -> Array:
		var values := []
		for code in range(12):
			values.append({"code": code, "name": str(code), "color": Color.WHITE, "icon": "zoning", "zones": code in range(1, 10), "stocked": code != 5})
		return values

var _failures := 0
var simulation: SimulationNode

func _initialize() -> void:
	call_deferred("_run")

func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures += 1
		push_error(message)

func _run() -> void:
	_test_tool_events()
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

# Presses, moves once and then ends the gesture with `finish`; returns the calls it made.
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
	tool.gesture = PaintToolScript.Gesture.STROKE
	tool.value = 11
	tool.radius_m = 35.0
	var calls := _gesture(tool, sim, func(): tool._input(_press(false)))
	_expect(calls == ["begin", "move", "move", "commit"], "A release commits once at the release point: %s" % [calls])
	_expect(sim.begins[-1] == [2, 11, 35.0, Vector2(5, 20)], "Rust receives the gesture, value, radius and (x, z): %s" % [sim.begins[-1]])
	var escape := InputEventKey.new()
	escape.keycode = KEY_ESCAPE
	escape.pressed = true
	var cancels := {
		"escape": func(): tool._input(escape),
		"right-click": func(): tool._input(_press(true, MOUSE_BUTTON_RIGHT)),
		"a change of gesture": func(): tool.gesture = PaintToolScript.Gesture.FILL,
		"a change of value": func(): tool.value = 3,
		"a change of radius": func(): tool.radius_m = 50.0,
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
	# Inactive, a press does nothing.
	tool.active = false
	sim.calls.clear()
	tool._unhandled_input(_press(true))
	_expect(sim.calls.is_empty(), "An inactive tool ignores the press")
	# The controls: gestures, the twelve values with the unstocked one greyed, the radius.
	tool.active = true
	var controls: Control = PaintControlsScript.new()
	controls.paint_tool = tool
	scene.add_child(controls)
	_expect(controls._values.get_child_count() == 12, "Twelve paint values")
	_expect(controls._values.button(5).tooltip_text != "", "A value without stock says so")
	controls._gestures.button(0).pressed.emit()
	_expect(tool.gesture == PaintToolScript.Gesture.BRUSH and controls._radius.visible, "Brush shows its radius")
	controls._values.button(9).pressed.emit()
	_expect(tool.value == 9, "A value tile selects its code")
	controls._radius.value = 70.0
	_expect(tool.radius_m == 70.0, "The radius is in metres")
	controls._gestures.button(1).pressed.emit()
	_expect(tool.gesture == PaintToolScript.Gesture.FILL and not controls._radius.visible, "Fill hides the radius")
	scene.free()

func _commit_road(a: Vector2, b: Vector2) -> bool:
	var generation := simulation.get_network_render_generation()
	simulation.add_road_with_snap(PackedVector3Array([Vector3(a.x, 0, a.y), Vector3(b.x, 0, b.y)]), 1, 1, true)
	var deadline := Time.get_ticks_msec() + 20000
	while Time.get_ticks_msec() < deadline:
		if simulation.get_network_render_generation() > generation:
			return true
		await process_frame
	_expect(false, "the town's street %s to %s must commit" % [a, b])
	return false

# Runs a gesture through the bridge and returns its last preview.
func _paint(tool: int, value: int, points: Array) -> Dictionary:
	var preview: Dictionary = simulation.paint_begin(tool, value, 20.0, points[0])
	for point in points.slice(1):
		preview = simulation.paint_move(point)
	return preview

# Waits until the same gesture previews `count` texels (an undo or redo runs on the simulation
# thread); the gesture is cancelled each time.
func _await_preview(tool: int, value: int, points: Array, count: int) -> bool:
	var deadline := Time.get_ticks_msec() + 20000
	while Time.get_ticks_msec() < deadline:
		var preview := _paint(tool, value, points)
		simulation.paint_cancel()
		if int(preview.get("count", -1)) == count:
			return true
		await process_frame
	return false

func _test_bridge() -> void:
	_expect(simulation.create_blank_world(512.0, 512.0, 8.0, 0.0), "The paint fixture loads")
	simulation.set_simulation_speed(0.0)
	for z in [-100.0, 0.0, 100.0]:
		if not await _commit_road(Vector2(-120, z), Vector2(120, z)):
			return
	for x in [-120.0, 0.0, 120.0]:
		if not await _commit_road(Vector2(x, -100), Vector2(x, 100)):
			return
	var values: Array = simulation.paint_values()
	_expect(values.size() == 12, "Twelve paint values")
	for code in range(values.size()):
		var entry: Dictionary = values[code]
		_expect(int(entry["code"]) == code and entry.has("name") and entry.has("color") and entry.has("icon") and entry.has("stocked"), "Value %d is listed whole" % code)
		_expect(bool(entry["zones"]) == (code >= 1 and code <= 9), "Value %d zones only as a land use" % code)
	var outside := simulation.paint_begin(7, 1, 20.0, Vector2(0, 0))
	_expect(not outside.get("active", true) and int(outside.get("count", -1)) == 0, "An unknown tool begins nothing")
	_expect(simulation.paint_commit() == 0, "Nothing to commit without a gesture")
	var gestures := [
		["brush", 0, 1, [Vector2(-80.3, -60.3), Vector2(-50.7, -50.1), Vector2(-20.7, -40.1)]],
		["block fill", 1, 7, [Vector2(60.3, 50.3)]],
		["stroke", 2, 2, [Vector2(60.3, -88.3), Vector2(80.1, -88.0), Vector2(100.6, -87.2)]],
	]
	for gesture in gestures:
		var name: String = gesture[0]
		var preview := _paint(gesture[1], gesture[2], gesture[3])
		var count := int(preview.get("count", 0))
		_expect(bool(preview.get("active", false)) and count > 0, "%s previews texels" % name)
		var chunks: PackedInt32Array = preview.get("chunks", PackedInt32Array())
		var texels: PackedInt32Array = preview.get("texels", PackedInt32Array())
		var codes: PackedByteArray = preview.get("values", PackedByteArray())
		_expect(texels.size() == count and codes.size() == count and chunks.size() % 4 == 0, "%s packs every texel by chunk" % name)
		var packed := 0
		for run in range(0, chunks.size(), 4):
			_expect(chunks[run + 2] == packed, "%s: the chunks' runs follow each other" % name)
			packed += chunks[run + 3]
		_expect(packed == count, "%s: the runs cover every texel" % name)
		for code in codes:
			_expect(code == gesture[2], "%s writes its value" % name)
		_expect(simulation.paint_commit() == count, "%s: the commit writes the last preview" % name)
		_expect(int(_paint(gesture[1], gesture[2], gesture[3]).get("count", -1)) == 0, "%s again changes nothing: the commit wrote every previewed texel" % name)
		simulation.paint_cancel()
		_expect(simulation.undo_action(), "%s: undo is queued" % name)
		_expect(await _await_preview(gesture[1], gesture[2], gesture[3], count), "%s: undo gives back every texel" % name)
		_expect(simulation.redo_terrain_action(), "%s: redo is queued" % name)
		_expect(await _await_preview(gesture[1], gesture[2], gesture[3], 0), "%s: redo paints them again" % name)
	# A cancelled gesture writes nothing: the same brush still previews all of its texels.
	var brush: Array = gestures[0]
	var full := int(_paint(brush[1], 4, brush[3]).get("count", 0))
	simulation.paint_cancel()
	_expect(full > 0 and simulation.paint_commit() == 0, "A cancelled gesture leaves nothing to commit")
	_expect(int(_paint(brush[1], 4, brush[3]).get("count", -1)) == full, "A cancelled gesture wrote nothing")
	simulation.paint_cancel()
