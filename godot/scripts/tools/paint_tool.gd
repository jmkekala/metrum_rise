# SPDX-License-Identifier: GPL-3.0-or-later

## Parcel paint tool (`PARCEL-09` part 2, `docs/parcels.md` section 19.7): pointer events to the
## paint bridge and nothing else. The press begins a gesture (brush, block fill or stroke along a
## road side) with the chosen paint value and brush radius, each pointer move moves it, the
## release commits it as one undo step. Escape, right-click, a change of gesture, value or radius,
## a release over the interface and the tool's deactivation cancel it. Rust decides every texel;
## the script keeps only the last preview Rust returned (packed by chunk, see
## `SimulationNode.paint_begin`) and hands it on through `preview_changed` for drawing.
##
## The pointer's rest (round X1, `docs/parcels.md` 19.27): while a gesture runs, a pointer that
## stays still for `REST_S` emits `rest_changed(true)` (the outlines then show the parcels the
## paint would zone), and its next move, the commit or a cancel `rest_changed(false)`; with no
## gesture, a rest emits `hover_changed` with the ground point (the controls then say why a parcel
## there stays empty) and the next move `hover_changed(null)`. One one-shot timer, restarted by
## each move: a pointer that moves faster than the rest time, or stays still once rested, costs
## nothing a frame.
##
## The Zoning palette's paint tile runs it (round X0, `docs/parcels.md` 19.18): the input manager
## makes it, with the paint overlay and the parcel outlines fed from `preview_changed`, and runs it
## as the Zoning tool. The debug console's `paint` command is a second way in (`toggle`).
##
## Rust methods called: paint_begin(), paint_move(), paint_commit(), paint_cancel(),
## hover_world_surface(), intersect_world_surface()
extends Node3D

## The last preview Rust returned; empty when no gesture runs.
signal preview_changed(preview: Dictionary)
## A gesture's release: the texels it wrote, 0 for none, -1 when Rust refused it.
signal committed(texels: int)
## The pointer rested during a gesture (true), or moved on, committed or cancelled after it (false).
signal rest_changed(resting: bool)
## The pointer rested with no gesture: the ground point under it as (x, z), or null when it moves
## on after a rest (or rests off the ground).
signal hover_changed(at: Variant)

## Seconds the pointer must stay still before the parcels of the land being painted are shown, and
## before the reason a parcel stays empty is asked: the visual choice of 19.12 question 3 (paint
## live, parcels at rest), to tune in play.
const REST_S := 0.3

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
var _rest := Timer.new()
# Whether a rest was announced and not yet ended: during a gesture (`rest_changed`), or with none
# (`hover_changed`).
var _resting := false
var _hovering := false

func _ready() -> void:
	if simulation_node == null:
		simulation_node = get_node_or_null("../SimulationNode")
	_rest.one_shot = true
	_rest.wait_time = REST_S
	_rest.timeout.connect(_on_rest)
	add_child(_rest)

func set_active(enabled: bool) -> void:
	if not enabled:
		cancel()
		_end_rest()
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
	if not active:
		return
	if event is InputEventMouseMotion:
		_restart_rest()
	if not _dragging:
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
	# A press starts the wait for a rest; a commit or a cancel ends a rest.
	if bool(payload.get("active", false)):
		_restart_rest()
	else:
		_end_rest()

# The pointer moved (or a gesture began): a rest shown ends, and the wait starts again.
func _restart_rest() -> void:
	_end_rest()
	_rest.start(REST_S)

func _end_rest() -> void:
	_rest.stop()
	if _resting:
		_resting = false
		rest_changed.emit(false)
	if _hovering:
		_hovering = false
		hover_changed.emit(null)

func _on_rest() -> void:
	if not active:
		return
	if _dragging:
		_resting = true
		rest_changed.emit(true)
		return
	# A rest comes once, so its pointer waits for the core as the reason query after it does: a
	# held core's `false` would end the rest with nothing said until the pointer moved again.
	var at = _mouse_world_pos(true)
	_hovering = at is Vector2
	if _hovering:
		hover_changed.emit(at)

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

## The debug console's `paint`: opens Zoning with the paint tool in `scene`'s palette, or gives
## Zoning back to its cell tool when the paint tool runs; returns what it did.
static func toggle(scene: Node) -> String:
	var ui: Node = scene.get_node_or_null("MainUI") if scene != null else null
	if ui == null or not ui.has_method("toggle_land_paint"):
		return "Paint needs a running game."
	if not ui.toggle_land_paint():
		return "Paint tool off: Zoning's cell tool again."
	return "Paint tool on: press and drag on the ground. Escape or right-click cancels; Ctrl+Z undoes."
