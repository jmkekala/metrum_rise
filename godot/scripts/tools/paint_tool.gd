# SPDX-License-Identifier: GPL-3.0-or-later

## Zoning tool (`PARCEL-09`, `docs/parcels.md` section 20.6, round F3): pointer events to the
## zoning bridge and nothing else. Two controls: Street (the default: the press takes the street
## side nearest it, the drag zones the stretch of curb between the press and the pointer, a click
## recolours a parcel within its cut) and Block (a click inside a block zones each of its sides).
## The value is a code of `paint_values` (0 erase, 1 to 9 the land uses, 10 keep empty; 11, park,
## is refused by Rust with its reason). Every pointer move goes to Rust, which answers with the
## stretch, its curb line and whether the release would write (`SimulationNode.paint_begin`); the
## release commits it as one undo step. Escape, right-click, a change of control or value, a
## release over the interface and the tool's deactivation cancel. Rust decides every line, end,
## snap and parcel; the script keeps only the last answer and hands it on (`preview_changed`).
##
## The live preview: while the answer says `pending`, the tool asks Rust each frame for the parcels
## the release would give (`paint_preview`) until they land, and hands them on through
## `parcels_previewed`; the outlines draw them in place of the standing ones. A move the hover
## could not place (a held core) is asked again each frame until it is placed (`docs/debug.md`,
## round FT). With the pointer still and nothing pending the tool asks nothing.
##
## The pointer's rest (round X1, `docs/parcels.md` 19.27): with no drag, a pointer that stays still
## for `REST_S` emits `hover_changed` with the ground point (the controls then say why a parcel
## there stays empty) and the next move `hover_changed(null)`. One one-shot timer, restarted by
## each move.
##
## The Zoning palette's paint tile runs it (round X0, `docs/parcels.md` 19.18): the input manager
## makes it, with the zoned-land overlay and the parcel outlines, and runs it as the Zoning tool.
## The debug console's `paint` command is a second way in (`toggle`).
##
## Rust methods called: paint_begin(), paint_move(), paint_commit(), paint_cancel(),
## paint_preview(), hover_world_surface(), intersect_world_surface()
extends Node3D

## The drag's last answer from Rust; empty when no drag runs.
signal preview_changed(answer: Dictionary)
## The parcels the release would give landed: `paint_preview`'s result (`chunks`, `meshes`).
signal parcels_previewed(laid: Dictionary)
## A release: `paint_commit`'s result (`written`, `click`, `reason`).
signal committed(result: Dictionary)
## The pointer rested with no drag: the ground point under it as (x, z), or null when it moves
## on after a rest (or rests off the ground).
signal hover_changed(at: Variant)

## Seconds the pointer must stay still with no drag before the reason a parcel stays empty is
## asked: to tune in play.
const REST_S := 0.3

## The controls, in the bridge's codes.
enum DragControl { STREET, BLOCK }

var simulation_node: Node
var active := false: set = set_active
var control: int = DragControl.STREET: set = set_control
## A value code of `paint_values`.
var value := 1: set = set_value
var preview: Dictionary = {}
var _dragging := false
# The drag's last ground point, for a release off the ground.
var _last_at: Variant = null
# A preview cut in flight or waiting in Rust; a move the hover could not place yet.
var _pending := false
var _move_waiting := false
var _rest := Timer.new()
var _hovering := false

func _ready() -> void:
	if simulation_node == null:
		simulation_node = get_node_or_null("../SimulationNode")
	_rest.one_shot = true
	_rest.wait_time = REST_S
	_rest.timeout.connect(_on_rest)
	add_child(_rest)
	set_process(false)

func set_active(enabled: bool) -> void:
	if not enabled:
		cancel()
		_end_rest()
	active = enabled

func set_control(code: int) -> void:
	if code != control:
		cancel()
	control = code

func set_value(code: int) -> void:
	if code != value:
		cancel()
	value = code

## Ends a drag in progress without an edit.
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
		_end_rest()
		var answer: Dictionary = simulation_node.paint_begin(control, value, at)
		_dragging = bool(answer.get("active", false))
		_last_at = at
		_publish(answer)
		get_viewport().set_input_as_handled()

func _input(event: InputEvent) -> void:
	if not active:
		return
	if event is InputEventMouseMotion and not _dragging:
		_restart_rest()
	if not _dragging:
		return
	if event is InputEventMouseMotion:
		_move()
	elif event is InputEventKey and event.pressed and event.keycode == KEY_ESCAPE:
		cancel()
	elif event is InputEventMouseButton:
		if event.button_index == MOUSE_BUTTON_RIGHT and event.pressed:
			cancel()
		elif event.button_index == MOUSE_BUTTON_LEFT and not event.pressed:
			# A release over a control still ends the drag, without an edit.
			if get_viewport().gui_get_hovered_control() != null:
				cancel()
			else:
				_finish()

# The pointer's ground point to Rust; a held core answers the hover with false, and the move is
# asked again on the next frame.
func _move() -> void:
	var at = _mouse_world_pos()
	_move_waiting = at is bool
	if at is Vector2:
		_last_at = at
		_publish(simulation_node.paint_move(at))
	_update_processing()

func _process(_delta: float) -> void:
	if _move_waiting and _dragging:
		_move()
	if _pending:
		var laid: Dictionary = simulation_node.paint_preview()
		_pending = bool(laid.get("pending", false))
		# the answer's `pending` follows the poll, for whoever reads the last answer
		preview["pending"] = _pending
		if bool(laid.get("ready", false)):
			parcels_previewed.emit(laid)
	_update_processing()

func _update_processing() -> void:
	set_process((_move_waiting and _dragging) or _pending)

func _finish() -> void:
	var at = _mouse_world_pos(true)
	if not (at is Vector2):
		at = _last_at
	_dragging = false
	_move_waiting = false
	var result: Dictionary = {"written": 0, "click": false, "reason": ""}
	if at is Vector2:
		result = simulation_node.paint_commit(at)
	else:
		simulation_node.paint_cancel()
	_publish({})
	committed.emit(result)

func _publish(answer: Dictionary) -> void:
	preview = answer
	_pending = bool(answer.get("pending", false))
	_update_processing()
	preview_changed.emit(answer)

# The pointer moved with no drag: a rest shown ends, and the wait starts again.
func _restart_rest() -> void:
	_end_rest()
	_rest.start(REST_S)

func _end_rest() -> void:
	_rest.stop()
	if _hovering:
		_hovering = false
		hover_changed.emit(null)

func _on_rest() -> void:
	if not active or _dragging:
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

## The debug console's `paint`: opens Zoning with the zoning tool in `scene`'s palette, or gives
## Zoning back to its cell tool when the zoning tool runs; returns what it did.
static func toggle(scene: Node) -> String:
	var ui: Node = scene.get_node_or_null("MainUI") if scene != null else null
	if ui == null or not ui.has_method("toggle_land_paint"):
		return "Paint needs a running game."
	if not ui.toggle_land_paint():
		return "Paint tool off: Zoning's cell tool again."
	return "Zoning tool on: press by a street and drag along it. Escape or right-click cancels; Ctrl+Z undoes."
