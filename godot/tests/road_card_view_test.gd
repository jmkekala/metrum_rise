# SPDX-License-Identifier: GPL-3.0-or-later

## Screen-side edits and hover at both ends of a road, including a bend and a held drag.
extends SceneTree

const RoadWindow = preload("res://scripts/ui/road_properties_window.gd")
var _failed := false

class Road extends Node:
	var points := PackedVector3Array([Vector3(0, 0, 10), Vector3(0, 0, -10)])
	var section := {"editable": true, "fwd_lanes": 1, "bkw_lanes": 0, "width": 3.5,
		"sidewalks": 3, "sidewalk_left_m": 3.5, "sidewalk_right_m": 4.0, "cycling": 1, "parking": 0}
	var lit := 0

	func get_edge_geometry_3d(_edge: int) -> PackedVector3Array:
		return points
	func get_edge_cross_section(_edge: int) -> Dictionary:
		return section.duplicate()
	func get_road_types() -> Dictionary:
		return {"sidewalk_widths": {"min_m": 1.5, "max_m": 6.0, "step_m": 0.5}}
	func get_lane_width() -> float:
		return 3.5
	func get_edge_class(_edge: int) -> int:
		return 0
	func get_no_building_spawn(_edge: int) -> bool:
		return false
	func get_height_at(_at: Vector2) -> float:
		return 0.0
	func light_side(bit: int) -> void:
		lit = bit
	func set_selected_edge_parking_side(bit: int, on: bool) -> Dictionary:
		section.parking = bit if on else 0
		section.width = 6.0 if on else 3.5
		return {}
	func preview_selected_edge_cross_section(..._args: Array) -> Dictionary:
		return {"is_valid": true}
	func set_selected_edge_cross_section(...args: Array) -> int:
		section.sidewalk_left_m = args[9][0]
		section.sidewalk_right_m = args[9][1]
		section.cycling = args[11]
		return 0

func _initialize() -> void:
	call_deferred("_run")

func _expect(ok: bool, message: String) -> void:
	if not ok:
		_failed = true
		push_error(message)

func _mouse(down: bool) -> void:
	var event := InputEventMouseButton.new()
	event.button_index = MOUSE_BUTTON_RIGHT
	event.pressed = down
	event.button_mask = MOUSE_BUTTON_MASK_RIGHT if down else 0
	Input.parse_input_event(event)
	Input.flush_buffered_events()

func _run() -> void:
	root.gui_embed_subwindows = true
	var scene := Node3D.new()
	root.add_child(scene)
	var road := Road.new()
	scene.add_child(road)
	var camera := Camera3D.new()
	scene.add_child(camera)
	camera.make_current()
	var card := RoadWindow.new()
	card.setup(road, road)
	scene.add_child(card)
	var initial := road.section.duplicate()
	for opposite: bool in [false, true]:
		road.section = initial.duplicate()
		camera.look_at_from_position(Vector3(0, 24, -25 if opposite else 25), Vector3.ZERO)
		card.show_for_edges([0], camera.unproject_position(Vector3.ZERO))
		await process_frame
		_expect(card._plan.flipped == opposite, "The drawing follows the camera on opening")
		for side in 2:
			var bit := 1 << (1 - side if opposite else side)
			var width: String = "sidewalk_left_m" if bit == 1 else "sidewalk_right_m"
			var stepper := card._sidewalk_steppers[side]
			var cycle := card._cycling_checks[side]
			var park: Button = card._parking_checks[1 << side]
			_expect(stepper._width_m == initial[width] and cycle.button_pressed == (bit == 1), "Read the visible kerb")
			for control in [stepper, cycle, park]:
				control.mouse_entered.emit()
				_expect(road.lit == bit, "Hover lights the visible kerb")
				control.mouse_exited.emit()
				_expect(road.lit == 0, "Leaving clears the highlight")
			stepper._plus.pressed.emit()
			_expect(road.section[width] == initial[width] + 0.5, "Widen the visible kerb")
			var before := int(road.section.cycling)
			cycle.button_pressed = not cycle.button_pressed
			_expect(road.section.cycling == (before ^ bit), "Toggle cycling on the visible kerb")
			park.button_pressed = true
			_expect(road.section.parking == bit, "Park on the visible kerb")
			park.button_pressed = false
	var sun := RoadWindow.SceneLighting.current_sun_elevation_deg
	RoadWindow.SceneLighting.current_sun_elevation_deg = 1.0
	card._process(0)
	_expect(card._night and card._speed_picker.track_ink == RoadWindow.Card.NIGHT.text,
		"The sign track follows the sheet at night")
	RoadWindow.SceneLighting.current_sun_elevation_deg = sun
	camera.rotation.y = deg_to_rad(87)
	card._process(0)
	_expect(card._plan.flipped, "Stay reversed just past side-on")
	_mouse(true)
	_expect(Input.is_mouse_button_pressed(MOUSE_BUTTON_RIGHT), "The mouse button is down")
	camera.rotation.y = 0
	card._process(0)
	_expect(card._plan.flipped, "A held button prevents reversal")
	_mouse(false)
	card._process(0)
	_expect(not card._plan.flipped, "Reconsider the same angle after release")
	camera.rotation.y = deg_to_rad(93)
	card._process(0)
	_expect(not card._plan.flipped, "Stay forward just past side-on")
	road.points.append_array(PackedVector3Array([Vector3(12, 0, -10), Vector3(12, 0, 10)]))
	camera.look_at_from_position(Vector3(6, 30, 30), Vector3(6, 0, 0))
	card.show_for_edges([0], camera.unproject_position(Vector3(12, 0, 0)))
	_expect(card._plan.flipped, "The return leg of the bend points towards the viewer")
	card.show_for_edges([0], camera.unproject_position(Vector3.ZERO))
	_expect(not card._plan.flipped, "The first leg points away")
	scene.free()
	quit(1 if _failed else 0)
