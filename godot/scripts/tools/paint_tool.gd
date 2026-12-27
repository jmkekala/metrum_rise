# SPDX-License-Identifier: GPL-3.0-or-later

## Zoning tool (`PARCEL-09`, `docs/parcels.md` section 20.6, round F3): pointer events to the
## zoning bridge and nothing else. Two controls: Street (the default: the press takes the street
## side nearest it, the drag zones the stretch of curb between the press and the pointer, a click
## recolours a parcel within its cut) and Block (a click inside a block zones the unzoned curb
## nearest it, round F7). While Ctrl is held the Street control acts as Block (`control_in_force`):
## its hover and press are the Block's; a gesture keeps the control it was pressed with, so Ctrl
## going down or up mid-drag changes nothing. macOS reports a Ctrl+click as the right button, so
## there a right press with Ctrl held is the tool's press (`_is_tool_press`). Ctrl+Z and Ctrl+Shift+Z stay the undo's and redo's.
## The value is a code of `paint_values` (0 erase, 1 to 9 the land uses, 10 keep empty). Every
## pointer move goes to Rust, which answers with the stretch, its curb line and whether the
## release would write (`SimulationNode.paint_begin`); the release commits it as one undo step. Escape, right-click, a change of control or value, a
## release over the interface and the tool's deactivation cancel. Rust decides every line, end,
## snap and parcel; the script keeps only the last answer and hands it on (`preview_changed`).
##
## The live preview: while the answer says `pending`, the tool asks Rust each frame for the parcels
## the release would give (`paint_preview`) until they land, and hands them on through
## `parcels_previewed`; the outlines draw them in place of the standing ones. A move the hover
## could not place (a held core) is asked again each frame until it is placed (`docs/debug.md`,
## round FT). With the pointer still and nothing pending the tool asks nothing.
##
## The hover (round F4, `docs/parcels.md` 20.6): with no drag, a pointer move marks the hover as
## wanted, and the next frame asks Rust once (`paint_hover`) what a press there would take and
## which parcel lies under it. A held core (the ground query's `false` or the hover's `busy`) is
## asked again on the next frame; an answer Rust says is unchanged draws nothing; a changed one is
## handed on (`hover_drawn`) to the outlines (its curb line) and the controls (its words). A press,
## the tool's end and a change of control clear it. With the pointer still the tool asks nothing.
##
## The hover's parcels (round F8, `docs/parcels.md` 20.23): with the Block control in force, Rust
## cuts the parcels the click there gives when the hover's lines or the value changed; the answer
## says `pending`, and the tool polls `paint_preview` as for a drag and hands the parcels on
## through `parcels_previewed` (`hover` true). A press on the same place keeps them (the answer's
## `hover_kept`). The preview ends (`hover_preview_ended`) when an answer has none (the Street
## control, a refused or empty hover), over the interface, off the ground, and at a change of tool,
## control or value; the outlines ask the hover again when the book changed under it
## (`hover_again`), and Rust cuts again only if its key moved.
##
## The pointer's rest (round X1, `docs/parcels.md` 19.27): with no drag, a pointer that stays still
## for `REST_S` emits `hover_changed` with the ground point (the controls then say why a parcel
## there stays empty) and the next move `hover_changed(null)`. One one-shot timer, restarted by
## each move.
##
## It is the Zoning tool (round X0, `docs/parcels.md` 19.18; the only one since `PARCEL-12`): the
## input manager makes it, with the parcel outlines, and runs it when Zoning opens.
##
## Rust methods called: paint_begin(), paint_move(), paint_commit(), paint_cancel(),
## paint_preview(), paint_hover(), paint_hover_clear(), paint_hover_preview_end(),
## hover_world_surface(), intersect_world_surface()
extends Node3D

const SoundEvents := preload("res://scripts/audio/sound_events.gd")

## The drag's last answer from Rust; empty when no drag runs.
signal preview_changed(answer: Dictionary)
## The parcels the release would give landed: `paint_preview`'s result (`chunks`, `meshes`).
signal parcels_previewed(laid: Dictionary)
## A release: `paint_commit`'s result (`written`, `click`, `reason`).
signal committed(result: Dictionary)
## The pointer rested with no drag: the ground point under it as (x, z), or null when it moves
## on after a rest (or rests off the ground).
signal hover_changed(at: Variant)
## The hover's answer changed: `paint_hover`'s result (`status`, `curb`, `found`, `parcel`), or
## an empty Dictionary when the hover clears.
signal hover_drawn(answer: Dictionary)
## The hover's parcel preview ended without a press taking it over: the standing parcels again.
signal hover_preview_ended()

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
## The hover's last answer drawn; empty for none.
var hover: Dictionary = {}
## Hover questions asked of Rust (for tests).
var hover_queries := 0
var _dragging := false
# The button the drag was pressed with: the release must be the same one's.
var _drag_button := MOUSE_BUTTON_LEFT
## Whether the platform turns a Ctrl+click into a right-click, as macOS does (set by tests).
var ctrl_click_is_right := OS.get_name() == "macOS"
# A pointer move with no drag waits for its hover question.
var _hover_wanted := false
# The drag's last ground point, for a release off the ground.
var _last_at: Variant = null
# A preview cut in flight or waiting in Rust; a move the hover could not place yet.
var _pending := false
var _move_waiting := false
var _rest := Timer.new()
var _hovering := false
# Ctrl as the last pointer or key event gave it (round F7).
var _ctrl := false
# Rust holds a parcel preview for the hover, landed or not (round F8).
var _hover_previewing := false
# The pointer's place in the viewport as its last event gave it: the place each event happened,
# which is where the window's pointer is for a player and where a synthetic event puts it (the
# stills' pointer views, `docs/agent_tools.md` "Stills"); none until an event comes.
var _pointer: Variant = null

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
		_clear_hover()
		_end_hover_preview()
		_pointer = null
	active = enabled

func set_control(code: int) -> void:
	if code != control:
		cancel()
		_clear_hover()
		_end_hover_preview()
		# asked where the pointer is on the ground: over the interface (the tile just chosen) the
		# hover keeps its last answer and shows no parcels behind the tiles
		_hover_wanted = active and not _over_interface()
		_update_processing()
	control = code

func set_value(code: int) -> void:
	if code != value:
		cancel()
		# the hover's parcels hang on the value: asked again where the pointer is on the ground
		_end_hover_preview()
		if active and not _dragging and _pointer != null and not _over_interface():
			_hover_wanted = true
			_update_processing()
	value = code

## The control a press or a hover takes now: the chosen one, or Block while Ctrl is held with
## Street chosen (round F7). Not a choice: the chosen control and its tile stay.
func control_in_force() -> int:
	if control == DragControl.STREET and _ctrl:
		return DragControl.BLOCK
	return control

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
	if event is InputEventMouseButton and _is_tool_press(event):
		_drag_button = event.button_index
		var at = _mouse_world_pos(true)
		if at == null:
			return
		_end_rest()
		_clear_hover()
		_hover_wanted = false
		var answer: Dictionary = simulation_node.paint_begin(control_in_force(), value, at)
		_dragging = bool(answer.get("active", false))
		_last_at = at
		# a Block press on the hovered place keeps the hover's parcels as its own preview
		if _hover_previewing and not bool(answer.get("hover_kept", false)):
			hover_preview_ended.emit()
		_hover_previewing = false
		_publish(answer)
		get_viewport().set_input_as_handled()

func _input(event: InputEvent) -> void:
	if not active:
		return
	if event is InputEventMouse:
		_pointer = event.position
	if event is InputEventWithModifiers:
		_note_ctrl(event)
	if event is InputEventMouseMotion and not _dragging:
		_restart_rest()
		# over the interface the hover keeps its last answer, but not its parcels
		_hover_wanted = get_viewport().gui_get_hovered_control() == null
		if not _hover_wanted:
			_end_hover_preview()
		_update_processing()
	if not _dragging:
		return
	if event is InputEventMouseMotion:
		_move()
	elif event is InputEventKey and event.pressed and event.keycode == KEY_ESCAPE:
		# the drag's cancel takes the key: the tool stays, as a right-click leaves it
		cancel()
		get_viewport().set_input_as_handled()
	elif event is InputEventMouseButton:
		if event.button_index == MOUSE_BUTTON_RIGHT and event.pressed:
			cancel()
			get_viewport().set_input_as_handled()
		elif event.button_index == _drag_button and not event.pressed:
			# A release over a control still ends the drag, without an edit.
			if get_viewport().gui_get_hovered_control() != null:
				cancel()
			else:
				_finish()

# A press that starts a gesture: the left button, or the right with Ctrl held where the platform
# reports a Ctrl+click so.
func _is_tool_press(event: InputEventMouseButton) -> bool:
	if not event.pressed:
		return false
	return event.button_index == MOUSE_BUTTON_LEFT or (ctrl_click_is_right
		and event.button_index == MOUSE_BUTTON_RIGHT and event.ctrl_pressed)

# Ctrl's state from an event: the Ctrl key's own carries it in `pressed`, every other event in its
# modifiers. A change with no drag asks the hover again (the control in force changed); none is
# taken as handled, so Ctrl+Z still reaches the undo.
func _note_ctrl(event: InputEventWithModifiers) -> void:
	var held := event.ctrl_pressed
	if event is InputEventKey and (event as InputEventKey).keycode == KEY_CTRL:
		held = event.pressed
	if held == _ctrl:
		return
	_ctrl = held
	if control == DragControl.STREET and not _dragging:
		_hover_wanted = get_viewport().gui_get_hovered_control() == null
		_update_processing()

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
	if _hover_wanted and not _dragging and active:
		_ask_hover()
	if _pending:
		var laid: Dictionary = simulation_node.paint_preview()
		_pending = bool(laid.get("pending", false))
		# the drag's answer's `pending` follows the poll, for whoever reads the last answer
		if not preview.is_empty():
			preview["pending"] = _pending
		if bool(laid.get("ready", false)):
			parcels_previewed.emit(laid)
	_update_processing()

func _update_processing() -> void:
	set_process((_move_waiting and _dragging) or _pending or (_hover_wanted and not _dragging and active))

# One hover question: the ground point without waiting (a held core asks again next frame), then
# Rust's answer, drawn only when Rust says it changed.
func _ask_hover() -> void:
	var at = _mouse_world_pos()
	if at is bool:
		return
	if at == null:
		_hover_wanted = false
		_clear_hover()
		_end_hover_preview()
		return
	var answer: Dictionary = simulation_node.paint_hover(control_in_force(), value, at)
	hover_queries += 1
	if bool(answer.get("busy", false)):
		return
	_hover_wanted = false
	# the hover's parcels: polled while their cut is pending; Rust ended them when it has none
	var previewing := bool(answer.get("previewing", false))
	if _hover_previewing and not previewing:
		hover_preview_ended.emit()
	_hover_previewing = previewing
	if bool(answer.get("pending", false)):
		_pending = true
	if bool(answer.get("changed", false)):
		hover = answer
		hover_drawn.emit(answer)

## Asks the hover again at the next frame (round F8): the outlines call it when the book changed
## under the hover's parcel preview; Rust cuts again only if the preview's key moved.
func hover_again() -> void:
	if active and not _dragging and _pointer != null and not _over_interface():
		_hover_wanted = true
		_update_processing()

# Whether the pointer is over the interface (out of the tree: not).
func _over_interface() -> bool:
	return is_inside_tree() and get_viewport().gui_get_hovered_control() != null

# The hover's parcel preview ends: Rust drops it (its cut in flight lands for nothing) and the
# outlines show the standing parcels again.
func _end_hover_preview() -> void:
	if not _hover_previewing:
		return
	_hover_previewing = false
	if simulation_node != null:
		simulation_node.paint_hover_preview_end()
	hover_preview_ended.emit()

# The hover drawn goes, and Rust forgets it, so the next answer is drawn whatever it holds.
func _clear_hover() -> void:
	if simulation_node != null:
		simulation_node.paint_hover_clear()
	if not hover.is_empty():
		hover = {}
		hover_drawn.emit({})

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
	if int(result.get("written", 0)) > 0:
		SoundEvents.play_at_pointer("world.zone_paint")
	elif not String(result.get("reason", "")).is_empty():
		SoundEvents.play("ui.error")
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
	var mouse: Vector2 = _pointer if _pointer is Vector2 else get_viewport().get_mouse_position()
	var origin := camera.project_ray_origin(mouse)
	var direction := camera.project_ray_normal(mouse)
	var hit = (simulation_node.intersect_world_surface(origin, direction, true) if click
		else simulation_node.hover_world_surface(origin, direction))
	if hit == null or hit is bool:
		return hit
	return Vector2(hit.x, hit.z)
