# SPDX-License-Identifier: GPL-3.0-or-later

## Parcel paint tool (`PARCEL-09` part 2, `docs/parcels.md` section 19.7): pointer events to the
## paint bridge and nothing else. The press begins a gesture (brush, block fill or stroke along a
## road side) with the chosen paint value and brush radius, each pointer move moves it, the
## release commits it as one undo step. Escape, right-click, a change of gesture, value or radius,
## a release over the interface and the tool's deactivation cancel it. Rust decides every texel;
## the script keeps only the last preview Rust returned (packed by chunk, see
## `SimulationNode.paint_begin`) and hands it on through `preview_changed` for drawing.
##
## Until the palette offers it (round X0) the debug console's `paint` command starts and stops it
## with its controls (`toggle`).
##
## Rust methods called: paint_begin(), paint_move(), paint_commit(), paint_cancel(),
## hover_world_surface(), intersect_world_surface()
extends Node3D

## The last preview Rust returned; empty when no gesture runs.
signal preview_changed(preview: Dictionary)
## A gesture's release: the texels it wrote, 0 for none, -1 when Rust refused it.
signal committed(texels: int)

## The gestures, in the bridge's codes.
enum Gesture { BRUSH, FILL, STROKE }

var simulation_node: Node
var active := false: set = set_active
var gesture: int = Gesture.BRUSH: set = set_gesture
## A paint code of `paint_values` (0 erase, 1 to 9 the land uses, 10 keep empty, 11 park).
var value := 1: set = set_value
var radius_m := 20.0: set = set_radius_m
var preview: Dictionary = {}
var _dragging := false

func _ready() -> void:
	if simulation_node == null:
		simulation_node = get_node_or_null("../SimulationNode")

func set_active(enabled: bool) -> void:
	if not enabled:
		cancel()
	active = enabled

func set_gesture(code: int) -> void:
	if code != gesture:
		cancel()
	gesture = code

func set_value(code: int) -> void:
	if code != value:
		cancel()
	value = code

func set_radius_m(metres: float) -> void:
	if metres != radius_m:
		cancel()
	radius_m = metres

## Ends a gesture in progress without an edit.
func cancel() -> void:
	if not _dragging and preview.is_empty():
		return
	_dragging = false
	if simulation_node != null:
		simulation_node.paint_cancel()
	_publish({})

func _unhandled_input(event: InputEvent) -> void:
	if not active:
		return
	if event is InputEventMouseButton and event.button_index == MOUSE_BUTTON_LEFT and event.pressed:
		var at = _mouse_world_pos(true)
		if at == null:
			return
		var payload: Dictionary = simulation_node.paint_begin(gesture, value, radius_m, at)
		_dragging = bool(payload.get("active", false))
		_publish(payload)
		get_viewport().set_input_as_handled()

func _input(event: InputEvent) -> void:
	if not active or not _dragging:
		return
	if event is InputEventMouseMotion:
		var at = _mouse_world_pos()
		# Busy or off the ground: the next move draws the way from the last point.
		if at is Vector2:
			_publish(simulation_node.paint_move(at))
	elif event is InputEventKey and event.pressed and event.keycode == KEY_ESCAPE:
		cancel()
	elif event is InputEventMouseButton:
		if event.button_index == MOUSE_BUTTON_RIGHT and event.pressed:
			cancel()
		elif event.button_index == MOUSE_BUTTON_LEFT and not event.pressed:
			# A release over a control still ends the gesture, without an edit.
			if get_viewport().gui_get_hovered_control() != null:
				cancel()
			else:
				_finish()

func _finish() -> void:
	var at = _mouse_world_pos(true)
	if at is Vector2:
		simulation_node.paint_move(at)
	_dragging = false
	var written: int = simulation_node.paint_commit()
	_publish({})
	committed.emit(written)

func _publish(payload: Dictionary) -> void:
	preview = payload
	preview_changed.emit(payload)

# The ground point under the pointer as (x, z), null for none. The click's query waits for the
# core; the hover's answers false while the simulation thread holds it.
func _mouse_world_pos(click := false) -> Variant:
	var camera := get_viewport().get_camera_3d()
	if camera == null:
		return null
	var mouse := get_viewport().get_mouse_position()
	var origin := camera.project_ray_origin(mouse)
	var direction := camera.project_ray_normal(mouse)
	var hit = (simulation_node.intersect_world_surface(origin, direction, true) if click
		else simulation_node.hover_world_surface(origin, direction))
	if hit == null or hit is bool:
		return hit
	return Vector2(hit.x, hit.z)

## Starts the tool with its controls under `scene` (beside its SimulationNode), or stops it when
## it runs; returns what it did. The debug console's `paint` command calls it until the palette
## offers the tool (round X0).
static func toggle(scene: Node) -> String:
	if scene == null or scene.get_node_or_null("SimulationNode") == null:
		return "Paint needs a running game."
	var running := scene.get_node_or_null("PaintTool")
	if running != null:
		running.active = false
		running.queue_free()
		return "Paint tool off."
	var tool: Node3D = load("res://scripts/tools/paint_tool.gd").new()
	tool.name = "PaintTool"
	tool.simulation_node = scene.get_node("SimulationNode")
	scene.add_child(tool)
	var layer := CanvasLayer.new()
	tool.add_child(layer)
	var controls: Control = load("res://scripts/ui/paint_controls.gd").new()
	controls.paint_tool = tool
	var shell := preload("res://scripts/ui/hud_icons.gd").shell(controls)
	shell.set_anchors_and_offsets_preset(Control.PRESET_CENTER_TOP, Control.PRESET_MODE_MINSIZE, 72)
	layer.add_child(shell)
	tool.active = true
	return "Paint tool on: press and drag on the ground. Escape or right-click cancels; Ctrl+Z undoes."
