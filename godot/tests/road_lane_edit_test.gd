# SPDX-License-Identifier: GPL-3.0-or-later

## The Road Properties window's road-type picker against the native bridge (`ROAD-101`,
## `ROAD-80`): the picker shows the selected road's type (or "Custom road"); a pick shows
## Rust's verdict beside Apply (a refusal disables it, with its text: road -> walkway, walkway ->
## road, a one-way median); Apply changes the road in place to the 4-Lane Road (14 m) or a
## divided custom type created through the API (10 m with a 3 m grass median), publishes a new
## render generation, and undo restores it. The window's default size holds every row. The
## median controls kept for the road builder step within the style's range. Attributes
## (`ROAD-101`): the picker gives each type's speed and Rust's cost; Apply shows the cost
## difference; a 100 km/h type without sidewalks and zoning applies to the 1 + 1 road (speed,
## sidewalks and zoning read back, the no-build overlay refreshed) and Ctrl+Z restores it; a
## verdict that demolishes buildings asks first ("This cannot be undone"): Cancel leaves the road,
## Apply changes it. Street lights (`ROAD-101` RB3e): a 2-Lane Road type without them applies in
## place at no cost, reads back unlit as that type, and
## Ctrl+Z lights it again. The speed limit (sign row): the picker shows the road's 50; two steps
## to 70 settle into one in-place edit that keeps the lanes and type's other parts, and one undo
## brings back 50. Writes the road-type library, so it runs only in the isolated profile.
extends SceneTree

const SelectTool := preload("res://scripts/tools/select_tool.gd")
const RoadPropertiesWindow := preload("res://scripts/ui/road_properties_window.gd")
const MedianControls := preload("res://scripts/ui/median_controls.gd")
var _failures := 0
var simulation: SimulationNode

# The select tool's zoning overlay: counts the no-build refreshes.
class OverlayStub extends Node3D:
	var refreshed := 0
	func mark_no_build_dirty() -> void:
		refreshed += 1
	func _rebuild_no_build_overlay() -> void:
		pass

class UiStub extends Node:
	func hide_road_properties() -> void:
		pass
	func show_road_properties_multi(_edges: Array[int], _point: Vector2) -> void:
		pass
	func show_junction_window(_node: int, _point: Vector2) -> void:
		pass
	func hide_junction_window() -> void:
		pass

func _initialize() -> void:
	call_deferred("_run")

func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures += 1
		push_error(message)

func _ground_point(x: float, z: float) -> Vector3:
	return Vector3(x, simulation.get_world_surface_height(Vector2(x, z)), z)

# Waits for the render generation to pass `generation`; false after 20 s.
func _await_generation(generation: int) -> bool:
	var deadline := Time.get_ticks_msec() + 20000
	while Time.get_ticks_msec() < deadline:
		if simulation.get_network_render_generation() > generation:
			return true
		await process_frame
	return false

func _commit(points: PackedVector3Array, fwd: int = 1, bkw: int = 1) -> bool:
	var generation := simulation.get_network_render_generation()
	simulation.add_road_with_snap(points, fwd, bkw, true)
	var done := await _await_generation(generation)
	_expect(done, "fixture road must commit")
	return done

# Picks type `id` in the window's picker as the player would; false when it is not listed.
func _pick(window: Node, id: String) -> bool:
	if not window._change_box.visible:
		window._change_button.pressed.emit()
	for tile in window._type_grid.get_children():
		if tile.get_child(0).section.id == id:
			tile.pressed.emit()
			return true
	_expect(false, "the picker lists %s" % id)
	return false

func _picked_text(window: Node) -> String:
	return window._name_label.text

# Undoes the last edit as Ctrl+Z does and waits for its publication.
func _undo(what: String) -> void:
	var generation := simulation.get_network_render_generation()
	_expect(simulation.undo_action(), "%s: undo is queued" % what)
	_expect(await _await_generation(generation), "%s: undo publishes a new render generation" % what)

func _lanes(edge: int) -> Vector2i:
	var section: Dictionary = simulation.get_edge_cross_section(edge)
	return Vector2i(int(section.get("fwd_lanes", -1)), int(section.get("bkw_lanes", -1)))

func _run() -> void:
	# The test writes user://road_types.json: never in a real profile.
	if not OS.get_user_data_dir().to_lower().contains("godot-tests"):
		push_error("road_lane_edit_test must run in the isolated profile from ./run.sh --test")
		quit(1)
		return
	var scene := Node3D.new()
	root.add_child(scene)
	simulation = SimulationNode.new()
	simulation.name = "SimulationNode"
	scene.add_child(simulation)
	_expect(simulation.create_blank_world(512.0, 512.0, 8.0, 0.0), "fixture world must load")
	simulation.set_simulation_speed(0.0)
	_expect(simulation.set_road_tool_attributes(50, 3, true, true, Vector2(2.0, 2.0)).is_empty(),
		"the fixture draws the built-in two-lane road")
	if not await _commit(PackedVector3Array([_ground_point(-60.0, 0.0), _ground_point(60.0, 0.0)])) \
			or not await _commit(PackedVector3Array([_ground_point(0.0, 0.0), _ground_point(0.0, 60.0)])) \
			or not await _commit(PackedVector3Array([_ground_point(-60.0, -80.0), _ground_point(60.0, -80.0)]), 0, 0):
		_finish(scene)
		return
	var created: Dictionary = simulation.create_road_type("Lane Edit Boulevard", [
		{"kind": "sidewalk"}, {"kind": "car_lane", "forward": false},
		{"kind": "median", "style": 2, "width_m": 3.0},
		{"kind": "car_lane", "forward": true}, {"kind": "sidewalk"}], 50, true, true, {})
	var boulevard := String(created.get("id", ""))
	_expect(not boulevard.is_empty(), "the divided type is created: %s" % created)
	var ui := UiStub.new()
	ui.name = "MainUI"
	scene.add_child(ui)
	var overlay := OverlayStub.new()
	overlay.name = "ZoningOverlay"
	scene.add_child(overlay)
	var tool = SelectTool.new()
	scene.add_child(tool)
	tool.set_process(false)
	tool.active = true
	var edge: int = simulation.get_hovered_edge(0.0, 40.0)
	_expect(edge >= 0, "the side road is found")
	var selection: Array[int] = [edge]
	tool.selected_edges = selection
	var window = RoadPropertiesWindow.new()
	window.setup(simulation, tool)
	scene.add_child(window)
	window.show_for_edges(selection)
	await process_frame
	_expect(_picked_text(window) == "2-Lane Road", "the picker shows the 1 + 1 road's type: %s" % _picked_text(window))
	_expect(window._plan.section.fwd_lanes == 1 and window._plan.section.bkw_lanes == 1, "The drawing has both lanes")
	var content: Control = window._window.get_child(0)
	_expect(content.get_combined_minimum_size().x == window.UIStyle.scaled_px(360), "The sheet fits its 340 px width")
	_expect(window._plan.size.y == window.UIStyle.scaled_px(112), "The plan is 112 px high")
	_expect(window._parts.sheet.size.x == window.UIStyle.scaled_px(340)
		and absf(window._parts.sheet.size.y - window.UIStyle.scaled_px(442)) < 6,
		"The normal sheet fits the settings: %s" % window._parts.sheet.size)
	_expect(window._buildings.button_pressed, "Buildings are allowed")
	window._buildings.button_pressed = false
	_expect(simulation.get_no_building_spawn(edge), "Switching off forbids buildings")
	window._buildings.button_pressed = true
	_expect(not simulation.get_no_building_spawn(edge), "Switching on restores buildings")
	_expect(window._apply_button.disabled, "nothing to apply before a change")

	# The left stepper changes only its width. Undo restores the built-in's two 2 m widths.
	window._sidewalk_steppers[0]._plus.pressed.emit()
	var wider: Dictionary = simulation.get_edge_cross_section(edge)
	_expect(wider.get("sidewalk_left_m", 0.0) == 2.5 and wider.get("sidewalk_right_m", 0.0) == 2.0,
		"road properties changes one side")
	_expect(simulation.set_edge_cross_section(edge, 1, 1, 0, 0.0, 0, 60, 3, true, true),
		"the ordinary in-place edit can leave the widths implicit")
	var speed_only: Dictionary = simulation.get_edge_cross_section(edge)
	_expect(speed_only.get("sidewalk_left_m", 0.0) == 2.5 and speed_only.get("sidewalk_right_m", 0.0) == 2.0,
		"an edit with omitted widths preserves both sides")
	await _undo("the speed-only change")
	await _undo("the left sidewalk width")
	window.show_for_edges(selection)
	_expect(window._sidewalk_steppers[0]._width_m == 2.0 and window._sidewalk_steppers[1]._width_m == 2.0,
		"road properties shows the restored widths")

	# A road cannot become a walkway: Rust refuses and Apply stays off.
	_pick(window, "builtin:walkway")
	await process_frame
	await process_frame
	_expect(window._warning_label.is_visible_in_tree() and window._warning_label.size.y >= 30,
		"The refusal has a full yellow row")
	_expect(window._apply_button.disabled, "a refused change cannot be applied")
	_expect(window._warning_label.text == "A road cannot become a walkway", "the refusal's text: %s" % window._warning_label.text)

	# The 4-Lane Road: accepted, applied, published.
	_pick(window, "builtin:road_4l")
	_expect(not window._apply_button.disabled, "an accepted change can be applied")
	_expect(not window._warning_label.visible and window._choice_name.text == "4-Lane Road"
		and window._figures.text.ends_with(" m wide, 50 km/h"), "The choice shows width and speed")
	_expect(window._plan.section.fwd_lanes == 2 and _lanes(edge) == Vector2i(1, 1), "Only the preview widens")
	await process_frame
	await process_frame
	var art: Control = window._type_grid.get_child(0).get_child(0)
	_expect(art.size.x >= window.UIStyle.scaled_px(60) and art.size.y == window.UIStyle.scaled_px(58),
		"The tile has room for a plan: %s" % art.size)
	_expect(window._type_grid.columns == 4 and not window._settings.visible, "The grid replaces the settings")
	window._cancel_button.pressed.emit()
	_expect(window._settings.visible and window._plan.section.fwd_lanes == 1 and window._apply_button.disabled,
		"Cancel restores the drawing and settings")
	_pick(window, "builtin:road_4l")
	var widening := roundi(float(window._verdict.get("cost_delta", 0.0)))
	_expect(widening > 0 and window._apply_button.text == "Apply (+%s)" % window.UIStyle.thousands(widening),
		"Apply shows the cost difference: %s" % window._apply_button.text)
	var generation := simulation.get_network_render_generation()
	window._apply_button.pressed.emit()
	_expect(_lanes(edge) == Vector2i(2, 2), "Apply widens the road: %s" % _lanes(edge))
	_expect(is_equal_approx(float(simulation.get_edge_cross_section(edge).get("width", 0.0)), 14.0), "a 2 + 2 road is 14 m wide")
	_expect(simulation.get_network_render_generation() > generation, "the edit publishes a new render generation")
	_expect(_picked_text(window) == "4-Lane Road" and window._apply_button.disabled and window._apply_button.text == "Apply",
		"the window shows the applied road: %s" % _picked_text(window))
	await _undo("the 4-Lane Road")
	_expect(_lanes(edge) == Vector2i(1, 1), "undo restores 1 + 1 lanes: %s" % _lanes(edge))

	# The divided custom type in place: a 3 m grass median, applied, then undone.
	window.show_for_edges(selection)
	_pick(window, boulevard)
	_expect(window._plan.section.median_width == 3.0 and window._plan.section.median_style == 2, "The preview has the grass median")
	generation = simulation.get_network_render_generation()
	window._apply_button.pressed.emit()
	var section: Dictionary = simulation.get_edge_cross_section(edge)
	_expect(int(section.get("median_style", -1)) == 2 and is_equal_approx(float(section.get("median_width", 0.0)), 3.0), "Apply gives the road its median: %s" % section)
	_expect(is_equal_approx(float(section.get("width", 0.0)), 10.0), "a 1 + 1 road with a 3 m median is 10 m wide")
	_expect(String(section.get("road_type", "")) == boulevard, "the road reads back as the custom type: %s" % section.get("road_type", ""))
	_expect(simulation.get_network_render_generation() > generation, "the median edit publishes")
	_expect(_picked_text(window) == "Lane Edit Boulevard", "the picker shows the custom type: %s" % _picked_text(window))
	# One way with the median: no type can ask for it (the layout check refuses it), and the
	# in-place check still refuses it with its reason.
	_expect(simulation.check_road_layout([{"kind": "sidewalk"}, {"kind": "median", "style": 2, "width_m": 3.0},
		{"kind": "car_lane", "forward": true}, {"kind": "sidewalk"}], 50, true, true, {}).get("invalid_reason", "") != "", "a one-way median layout is refused")
	window.show_verdict(tool.preview_selected_edge_cross_section(1, 0, 2, 3.0, 0, 50, 3, true, true))
	_expect(window._apply_button.disabled, "a one-way median cannot be applied")
	_expect(window._warning_label.text == "A median needs lanes in both directions", "the one-way refusal: %s" % window._warning_label.text)
	await _undo("the median")
	_expect(int(simulation.get_edge_cross_section(edge).get("median_style", -1)) == 0, "undo removes the median")

	# A layout no type has shows as "Custom road", which cannot be picked.
	_expect(simulation.set_edge_cross_section(edge, 3, 1, 0, 0.0, 0, 50, 3, true, true), "a 3 + 1 layout is set in place")
	window.show_for_edges(selection)
	_expect(_picked_text(window) == window.CUSTOM_LAYOUT, "A custom road has no matching type")
	_expect(window._plan.section.fwd_lanes == 3 and window._plan.section.bkw_lanes == 1, "The custom drawing has 3 + 1 lanes")
	await _undo("the custom layout")

	# Kerbside parking (`PARK-05`): the Right box adds a parking lane in place, keeping the lanes.
	window.show_for_edges(selection)
	var right_box: Button = window._parking_checks[window.PARKING_RIGHT]
	_expect(not right_box.button_pressed, "a plain road has no parking lane")
	generation = simulation.get_network_render_generation()
	right_box.button_pressed = true
	section = simulation.get_edge_cross_section(edge)
	_expect(int(section.get("parking", 0)) == window.PARKING_RIGHT and _lanes(edge) == Vector2i(1, 1), "the Right box parks the right kerb: %s" % section)
	_expect(is_equal_approx(float(section.get("width", 0.0)), 9.5), "a 1 + 1 road with a parking lane is 9.5 m wide")
	_expect(right_box.button_pressed and simulation.get_network_render_generation() > generation, "the box stays ticked and the edit publishes")
	await _undo("the parking lane")
	_expect(int(simulation.get_edge_cross_section(edge).get("parking", -1)) == 0, "undo removes the parking lane")

	# Cycling (`ROAD-150`): a 2 m sidewalk refuses it with the reason; a 3.5 m one takes it.
	var cycling_left: Button = window._cycling_checks[0]
	_expect(cycling_left.is_visible_in_tree() and not cycling_left.button_pressed, "a road offers cycling per side")
	cycling_left.button_pressed = true
	_expect(window._warning_label.visible and window._warning_label.text == "Cycling needs a width of at least 3.5 m",
		"a narrow sidewalk says why: %s" % window._warning_label.text)
	_expect(not cycling_left.button_pressed, "the refused switch goes back")
	window._sidewalk_steppers[0].changed.emit(3.5)
	cycling_left.button_pressed = true
	section = simulation.get_edge_cross_section(edge)
	_expect(int(section.get("cycling", 0)) == 1 and cycling_left.button_pressed, "the left sidewalk has cycling: %s" % section)
	_expect(window._plan.section.cycling == 1, "The drawing shows cycling on the left")
	await _undo("cycling")
	_expect(int(simulation.get_edge_cross_section(edge).get("cycling", -1)) == 0, "undo removes cycling")
	await _undo("the sidewalk width")

	# A walkway has it on one side at a time.
	var path: int = simulation.get_hovered_edge(0.0, -80.0)
	var paths: Array[int] = [path]
	tool.selected_edges = paths
	window.show_for_edges(paths)
	window._footpath_stepper.changed.emit(4.0)
	window._cycling_checks[1].button_pressed = true
	_expect(int(simulation.get_edge_cross_section(path).get("cycling", 0)) == 2, "the walkway is split")
	_expect(window._name_label.text == "Walking and cycling path", "and named: %s" % window._name_label.text)
	cycling_left.button_pressed = true
	_expect(int(simulation.get_edge_cross_section(path).get("cycling", 0)) == 1
		and not window._cycling_checks[1].button_pressed, "the other side takes it over")
	for step in ["the side", "the split", "the walkway width"]:
		await _undo(step)
	tool.selected_edges = selection
	window.show_for_edges(selection)

	# The speed limit's sign: two quick steps settle into one edit, undone at once.
	window.show_for_edges(selection)
	_expect(window._speed_row.visible and int(window._speed_picker.value) == 50, "the sign shows 50: %s" % window._speed_picker.value)
	generation = simulation.get_network_render_generation()
	window._speed_picker._step_by(1)
	window._speed_picker._step_by(1)
	_expect(int(simulation.get_edge_cross_section(edge).get("speed_kmh", 0)) == 50, "the steps wait for the picker to rest")
	window._speed_timer.stop()
	window._apply_speed()
	section = simulation.get_edge_cross_section(edge)
	_expect(int(section.get("speed_kmh", 0)) == 70 and _lanes(edge) == Vector2i(1, 1) and int(section.get("sidewalks", 0)) == 3,
		"the sign sets only the speed: %s" % section)
	_expect(simulation.get_network_render_generation() > generation and int(window._speed_picker.value) == 70, "the edit publishes and the sign keeps 70")
	await _undo("the speed limit")
	_expect(int(simulation.get_edge_cross_section(edge).get("speed_kmh", 0)) == 50, "one undo brings back 50")

	# A road with one sidewalk (`ROAD-107`): the box keeps its sidewalk sides, and a side without
	# a sidewalk refuses the parking lane (D4) with its reason.
	_expect(simulation.set_edge_cross_section(edge, 1, 1, 0, 0.0, 0, 50, 1, true, true), "the road gets one sidewalk, on the left")
	window.show_for_edges(selection)
	var parked_left: Dictionary = tool.set_selected_edge_parking_side(window.PARKING_LEFT, true)
	section = simulation.get_edge_cross_section(edge)
	_expect(int(parked_left.get("refused", -1)) == 0 and int(section.get("parking", 0)) == window.PARKING_LEFT, "the sidewalk side parks: %s" % section)
	_expect(int(section.get("sidewalks", 0)) == 1, "a parking lane keeps the road's one sidewalk: %s" % section)
	var parked_right: Dictionary = tool.set_selected_edge_parking_side(window.PARKING_RIGHT, true)
	var refusal: Dictionary = parked_right.get("verdict", {})
	_expect(int(parked_right.get("refused", 0)) == 1 and String(refusal.get("invalid_reason", "")) == "layout_parking_needs_sidewalk", "the shoulder side is refused: %s" % parked_right)
	_expect(int(simulation.get_edge_cross_section(edge).get("parking", 0)) == window.PARKING_LEFT, "a refused side changes nothing")
	await _undo("the one-sided parking lane")
	await _undo("the one sidewalk")
	_expect(int(simulation.get_edge_cross_section(edge).get("sidewalks", 0)) == 3, "undo restores both sidewalks")

	# A 100 km/h type without sidewalks or zoning in place: nothing to demolish, applied at once.
	var rural := String(simulation.create_road_type("Lane Edit Rural", [
		{"kind": "car_lane", "forward": false}, {"kind": "car_lane", "forward": true}], 100, false, true, {}).get("id", ""))
	_expect(not rural.is_empty(), "the rural type is created")
	window.show_for_edges(selection)
	_pick(window, rural)
	var dialog: ConfirmationDialog = window._demolish_dialog
	_expect(not window._apply_button.disabled and window.demolition_text().is_empty(), "no buildings: no question")
	_expect(window._plan.section.sidewalks == 0 and window._figures.text.ends_with("100 km/h"), "Rural preview")
	var refreshed: int = overlay.refreshed
	window._apply_button.pressed.emit()
	section = simulation.get_edge_cross_section(edge)
	_expect(not dialog.visible and int(section.get("speed_kmh", 0)) == 100 and not bool(section.get("sidewalks", true))
		and not bool(section.get("zoning", true)) and String(section.get("road_type", "")) == rural, "Apply makes it rural: %s" % section)
	_expect(overlay.refreshed > refreshed and not window._buildings.button_pressed, "zoning off refreshes the overlay and the checkbox")
	_expect(window._buildings.disabled, "a road with no sidewalk disables the buildings switch")
	_expect(_picked_text(window) == "Lane Edit Rural", "the picker shows the rural type: %s" % _picked_text(window))
	await _undo("the rural type")
	window._refresh()
	_expect(not window._buildings.disabled, "sidewalks back: the box works")
	section = simulation.get_edge_cross_section(edge)
	_expect(int(section.get("speed_kmh", 0)) == 50 and bool(section.get("sidewalks", false)) and bool(section.get("zoning", false)),
		"undo restores 50 km/h, sidewalks and zoning: %s" % section)

	# A verdict that demolishes buildings asks first. Rust's count is its own test
	# (`zoning_off_in_place_removes_the_roads_parcels_and_buildings`); here the window's answer to it.
	window.show_for_edges(selection)
	_pick(window, rural)
	var demolishing: Dictionary = window._verdict.duplicate()
	demolishing.buildings_removed = 3
	demolishing.demolition_permanent = true
	window.show_verdict(demolishing)
	window._apply_button.pressed.emit()
	await process_frame
	_expect(dialog.visible and dialog.dialog_text == "Apply removes 3 buildings. This cannot be undone.", "Apply asks: %s" % dialog.dialog_text)
	dialog.canceled.emit()
	dialog.hide()
	_expect(int(simulation.get_edge_cross_section(edge).get("speed_kmh", 0)) == 50, "Cancel leaves the road as it was")
	window._apply_button.pressed.emit()
	await process_frame
	_expect(dialog.visible, "Apply asks again")
	dialog.confirmed.emit()
	dialog.hide()
	_expect(int(simulation.get_edge_cross_section(edge).get("speed_kmh", 0)) == 100, "the confirmed Apply changes the road")
	await _undo("the confirmed rural type")
	_expect(simulation.delete_road_type(rural).is_empty(), "the rural type is deleted")

	# Street lights off in place: the same lanes, speed and sidewalks, no cost, undo lights it.
	var unlit := String(simulation.create_road_type("Lane Edit Unlit", [{"kind": "sidewalk"},
		{"kind": "car_lane", "forward": false}, {"kind": "car_lane", "forward": true}, {"kind": "sidewalk"}],
		50, true, false, {}).get("id", ""))
	_expect(not unlit.is_empty(), "the unlit type is created")
	window.show_for_edges(selection)
	_expect(_picked_text(window).begins_with("2-Lane Road"), "the road is a 2-Lane Road: %s" % _picked_text(window))
	_pick(window, unlit)
	_expect(not window._apply_button.disabled and window._apply_button.text == "Apply"
		and not window._plan.section.street_lights, "Lights off costs nothing")
	window._apply_button.pressed.emit()
	section = simulation.get_edge_cross_section(edge)
	_expect(not bool(section.get("street_lights", true)) and bool(section.get("sidewalks", false)) and int(section.get("speed_kmh", 0)) == 50
		and bool(section.get("zoning", false)) and String(section.get("road_type", "")) == unlit, "Apply turns its lights off: %s" % section)
	await _undo("the unlit type")
	section = simulation.get_edge_cross_section(edge)
	_expect(bool(section.get("street_lights", false)) and String(section.get("road_type", "")) == "builtin:road_2l",
		"undo lights it again: %s" % section)
	_expect(simulation.delete_road_type(unlit).is_empty(), "the unlit type is deleted")

	# One side (`ROAD-107`): the type is matched by its sides, picked and undone; a road no type
	# has reads "Custom road", and nothing makes it two-sided but a picked type.
	var left_only := String(simulation.create_road_type("Lane Edit Left", [{"kind": "sidewalk"},
		{"kind": "car_lane", "forward": false}, {"kind": "car_lane", "forward": true}], 50, true, true, {}).get("id", ""))
	_expect(not left_only.is_empty(), "the left-only type is created")
	window.show_for_edges(selection)
	_pick(window, left_only)
	_expect(not window._apply_button.disabled and window._plan.section.sidewalks == 1, "The preview has one sidewalk")
	window._apply_button.pressed.emit()
	section = simulation.get_edge_cross_section(edge)
	_expect(int(section.get("sidewalks", -1)) == 1 and String(section.get("road_type", "")) == left_only, "Apply removes one side: %s" % section)
	_expect(_picked_text(window) == "Lane Edit Left" and window._sidewalk_steppers[1]._width_m == 0,
		"The right sidewalk is absent")
	_expect(simulation.delete_road_type(left_only).is_empty(), "the left-only type is deleted")
	window.show_for_edges(selection)
	_expect(_picked_text(window) == window.CUSTOM_LAYOUT, "no type has its sides: %s" % _picked_text(window))
	_expect(int(simulation.get_edge_cross_section(edge).get("sidewalks", -1)) == 1, "showing it changes nothing")
	_pick(window, "builtin:road_2l")
	_expect(not window._apply_button.disabled and window._plan.section.sidewalks == 3, "The 2-Lane Road adds the side back")
	window._apply_button.pressed.emit()
	_expect(int(simulation.get_edge_cross_section(edge).get("sidewalks", -1)) == 3, "Apply adds the right side")
	await _undo("the added side")
	_expect(int(simulation.get_edge_cross_section(edge).get("sidewalks", -1)) == 1, "undo takes it off")
	await _undo("the removed side")
	_expect(int(simulation.get_edge_cross_section(edge).get("sidewalks", -1)) == 3, "undo restores both sides")

	# A walkway keeps the picker enabled so the refusal shows.
	var walkway: int = simulation.get_hovered_edge(0.0, -80.0)
	_expect(walkway >= 0 and _lanes(walkway) == Vector2i(0, 0), "the walkway is found")
	var walkway_selection: Array[int] = [walkway]
	tool.selected_edges = walkway_selection
	window.show_for_edges(walkway_selection)
	_expect(_picked_text(window) == "Walkway" and not window._change_button.disabled, "A walkway can open the type list")
	_expect(window._footpath_row.visible and not window._sidewalk_row.visible, "the walkway shows its own width stepper")
	window._footpath_stepper._plus.pressed.emit()
	_expect(simulation.get_edge_width(walkway) == 2.5, "the walkway widens to 2.5 m")
	await _undo("walkway width")
	_expect(simulation.get_edge_width(walkway) == 2.0, "undo restores the walkway width")
	window.show_for_edges(walkway_selection)
	_pick(window, "builtin:road_2l")
	_expect(window._apply_button.disabled, "a walkway cannot become a road")
	_expect(window._warning_label.text == "A walkway cannot become a road: draw a road in its place", "the walkway refusal: %s" % window._warning_label.text)
	window._cancel_button.pressed.emit()
	_expect(not window._parking_row.visible and not window._speed_row.visible, "Walkways have no parking or speed controls")
	var mixed: Array[int] = [edge, walkway]
	window.show_for_edges(mixed)
	_expect(window._name_label.text == "2 roads" and not window._plan.visible and not window._cycling_row.visible
		and not window._sidewalk_row.visible and not window._footpath_row.visible, "Mixed roads hide the drawing and single-road rows")

	# Looking across the corner puts the two drawn left kerbs on opposite screen sides.
	var camera := Camera3D.new()
	scene.add_child(camera)
	camera.look_at_from_position(Vector3(40, 60, -40), Vector3.ZERO)
	camera.make_current()
	var across := simulation.get_hovered_edge(-30.0, 0.0)
	var group: Array[int] = [edge, across]
	tool.selected_edges = group
	window.show_for_edges(group, camera.unproject_position(Vector3.ZERO))
	_expect(window._plan.visible and not window._sidewalk_row.visible, "Matching roads share a plan")
	window._parking_checks[1].button_pressed = true
	_expect(simulation.get_edge_cross_section(edge).parking == 1 and simulation.get_edge_cross_section(across).parking == 2,
		"Group parking maps each visible kerb to its own side bit")
	_expect(window._parking_checks[1].button_pressed, "The group reads back the same visible side")
	await _undo("the second kerb")
	await _undo("the first kerb")

	# The median controls the road builder reuses step within the style's range.
	var controls := MedianControls.new()
	controls.median_styles = simulation.get_median_styles()
	scene.add_child(controls)
	var seen: Array = []
	controls.changed.connect(func(style: int, width: float): seen.append([style, width]))
	controls.set_median(0, 0.0)
	_expect(seen.is_empty(), "set_median shows without emitting")
	_expect(controls._width_buttons[1].disabled, "no width to step without a median")
	controls._style_buttons[1].pressed.emit()
	controls._width_buttons[1].pressed.emit()
	controls._width_buttons[1].pressed.emit()
	_expect(seen.back() == [1, 2.0], "painted steps up to its 2 m limit: %s" % [seen.back()])

	_expect(simulation.delete_road_type(boulevard).is_empty(), "the fixture type is deleted")
	tool.active = false
	_finish(scene)

func _finish(scene: Node) -> void:
	scene.free()
	if _failures == 0:
		print("road_lane_edit_test: PASS")
	quit(_failures)
