# SPDX-License-Identifier: GPL-3.0-or-later

## Road types in the game (`ROAD-101`), through Main.tscn and the player's controls: the Roads
## menu lists the built-in types in order and a custom type created through the API; each
## built-in pick picks its tool and draws the same edge as dev's buttons
## (the same lanes and no median through `add_road_with_snap`); the custom type draws its lanes
## and median, read back from the graph; editing the type changes the next stroke only (the
## first edge keeps its layout); Road Properties changes a 1 + 1 road to the divided type and
## Ctrl+Z restores it, and refuses walkway -> road with its text; opened low, unfolding its road types
## keeps it on screen; the Gravel Road and the Country Road stand among the built-ins (`ROAD-148`); the panel fits 1280 x 720
## with thirteen custom types. Attributes (`ROAD-101`): every built-in sends dev's (50 km/h, sidewalks, zoning,
## street lights); a type without sidewalks or street lights at 80 km/h draws an edge with
## neither and its speed, read back through `get_edge_cross_section`, and its tooltip and the
## picker give its speed and Rust's cost. Writes the road-type library, so it runs only in the isolated profile.
extends SceneTree

const RoadTypeText = preload("res://scripts/ui/road_type_text.gd")
const TIMEOUT_MS := 60000
const BUILTINS := [
	# id, name, Walkway tool, dev's button lanes (fwd, bkw)
	["builtin:walkway", "Walkway", true, 0, 0],
	["builtin:road_2l", "2-Lane Road", false, 1, 1],
	["builtin:road_4l", "4-Lane Road", false, 2, 2],
	["builtin:one_way_1l", "One-Way 1L", false, 1, 0],
	["builtin:one_way_2l", "One-Way 2L", false, 2, 0],
]
# The sixth built-in (`ROAD-148`): a gravel surface at 40 km/h without street lights.
const GRAVEL := "builtin:gravel"
# The seventh (`ROAD-152`): 80 km/h with no sidewalks, lights or lots, so marker posts stand along it.
const COUNTRY := "builtin:country"
const AVENUE := [
	{"kind": "sidewalk"}, {"kind": "car_lane", "forward": false}, {"kind": "car_lane", "forward": false},
	{"kind": "median", "style": 2, "width_m": 3.0},
	{"kind": "car_lane", "forward": true}, {"kind": "car_lane", "forward": true}, {"kind": "sidewalk"},
]
const RURAL := [{"kind": "car_lane", "forward": false}, {"kind": "car_lane", "forward": true}]
const AVENUE_EDITED := [
	{"kind": "sidewalk"}, {"kind": "car_lane", "forward": false},
	{"kind": "median", "style": 1, "width_m": 1.5},
	{"kind": "car_lane", "forward": true}, {"kind": "sidewalk"},
]

var _failures := 0
var _main: Node
var _simulation: Node
var _input: Node
var _tool: Node
var _ui: Node

func _initialize() -> void:
	call_deferred("_run")

func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures += 1
		push_error(message)

func _ground(x: float, z: float) -> Vector3:
	return Vector3(x, _simulation.get_world_surface_height(Vector2(x, z)), z)

# Waits for the render generation to pass `generation`; false after the timeout.
func _await_generation(generation: int) -> bool:
	var deadline := Time.get_ticks_msec() + TIMEOUT_MS
	while Time.get_ticks_msec() < deadline:
		if _simulation.get_network_render_generation() > generation:
			return true
		await process_frame
	return false

# One straight stroke along z = `z` through the road tool, as a click would commit it; returns
# the drawn edge (-1 when it did not commit).
func _draw(z: float) -> int:
	var points := PackedVector3Array([_ground(-100.0, z), _ground(100.0, z)])
	var generation: int = _simulation.get_network_render_generation()
	_tool._begin_stroke(points[0])
	_tool.set_scripted_pointer(true, points[-1])
	_tool._process(1.0 / 60.0)
	_expect(bool(_tool._preview.get("is_valid", false)), "the stroke at z %.0f previews: %s" % [z, _tool._preview.get("invalid_reason", "")])
	_expect(_tool._commit_segment(points[-1]), "the click at z %.0f queues the road" % z)
	var deadline := Time.get_ticks_msec() + TIMEOUT_MS
	while _tool._commit_request_id > 0 and Time.get_ticks_msec() < deadline:
		await process_frame
	_tool.cancel_road()
	_tool.set_scripted_pointer(false)
	_expect(await _await_generation(generation), "the stroke at z %.0f publishes" % z)
	return _simulation.get_hovered_edge(0.0, z)

# The same stroke with dev's literal button arguments, straight to Rust, with no median.
func _draw_reference(z: float, fwd: int, bkw: int) -> int:
	var points := PackedVector3Array([_ground(-100.0, z), _ground(100.0, z)])
	var generation: int = _simulation.get_network_render_generation()
	_simulation.set_road_tool_median(0, 0.0)
	_simulation.add_road_with_snap(points, fwd, bkw, true)
	_expect(await _await_generation(generation), "the reference stroke at z %.0f publishes" % z)
	return _simulation.get_hovered_edge(0.0, z)

# The edge's cross-section as compared between strokes (the road_type key aside).
func _layout(edge: int) -> Array:
	var section: Dictionary = _simulation.get_edge_cross_section(edge)
	return [int(section.get("fwd_lanes", -1)), int(section.get("bkw_lanes", -1)),
		int(section.get("median_style", -1)), float(section.get("median_width", -1.0)),
		float(section.get("width", -1.0))]

func _labels(node: Node, into: Array) -> Array:
	if node is Label:
		into.append(node.text)
	for child in node.get_children():
		_labels(child, into)
	return into

func _press(keycode: int) -> void:
	var event := InputEventKey.new()
	event.keycode = keycode
	event.pressed = true
	_input._unhandled_input(event)

# The road types the Roads category's list `id` has, in order.
func _listed(id: String) -> Array:
	var ids := []
	for list: Dictionary in _ui.build_menu.roads.lists():
		if list["id"] == id:
			for item: Dictionary in _ui.build_menu.roads.items_of(list):
				if item["key"].begins_with("type:"):
					ids.append(item["key"].trim_prefix("type:"))
	return ids

func _type(id: String) -> Dictionary:
	for type: Dictionary in _simulation.get_road_types()["types"]:
		if type["id"] == id:
			return type
	return {}

func _press_ctrl_z() -> void:
	var event := InputEventKey.new()
	event.keycode = KEY_Z
	event.ctrl_pressed = true
	event.pressed = true
	_input._unhandled_input(event)

# Opens the road's list of types and presses the tile of type `id`; false without one.
func _choose_type(window, id: String) -> bool:
	window._open_types()
	for i in window._types.size():
		if window._types[i].id == id:
			window._type_grid.get_child(i).pressed.emit()
			return true
	return false

func _run() -> void:
	# The test writes user://road_types.json: never in a real profile.
	if not OS.get_user_data_dir().to_lower().contains("godot-tests"):
		push_error("road_types_test must run in the isolated profile from ./run.sh --test")
		quit(1)
		return
	_main = load("res://scenes/Main.tscn").instantiate()
	# Own scene startup without the menu launch flow.
	_main.set_script(null)
	root.add_child(_main)
	current_scene = _main
	await process_frame
	await process_frame
	_simulation = _main.get_node("SimulationNode")
	_input = _main.get_node("InputManager")
	_tool = _main.get_node("RoadTool")
	_ui = _main.get_node("MainUI")
	_expect(_simulation.create_blank_world(512.0, 512.0, 8.0, 0.0), "the blank world must load")
	_input._refresh_after_world_load()
	_input.set_simulation_speed(0.0)
	var ready_deadline := Time.get_ticks_msec() + TIMEOUT_MS
	while not _input._world_ready and Time.get_ticks_msec() < ready_deadline:
		await process_frame
	_expect(_input._world_ready, "the world must become ready for input")
	var menu: Node = _ui.build_menu
	await process_frame

	# The menu lists the built-ins in order, then a custom type once the library has it.
	var builtin_ids: Array[String] = []
	for builtin in BUILTINS:
		builtin_ids.append(builtin[0])
	_expect(_listed("all") == builtin_ids + [GRAVEL, COUNTRY], "the built-ins in order, the Country Road last: %s" % [_listed("all")])
	for builtin in BUILTINS:
		_expect(menu.roads.item("type:" + builtin[0])["name"] == builtin[1], "the %s tile" % builtin[1])
	var created: Dictionary = _simulation.create_road_type("Menu Test Avenue", AVENUE, 50, true, true, {})
	var avenue := String(created.get("id", ""))
	_expect(not avenue.is_empty(), "the custom type is created: %s" % created)
	_expect(not _listed("all").has(avenue), "the menu lists the library as it was read")
	_ui.refresh_road_types()
	_expect(_listed("all") == builtin_ids + [GRAVEL, COUNTRY, avenue] and _listed("own") == [avenue], "the custom type follows, and is among the player's own: %s" % [_listed("all")])

	# Each built-in picks its tool, marks its button and draws dev's edge.
	var z := -200.0
	var walkway_edge := -1
	for builtin in BUILTINS:
		menu.pick_in("roads", "type:" + builtin[0])
		var tool_kind = _input.Tool.WALKWAY if builtin[2] else _input.Tool.ROAD
		_expect(_input.current_tool == tool_kind, "%s picks its tool" % builtin[1])
		_expect(_tool.intent().road_type_id == builtin[0] and _tool.intent().fwd_lanes == builtin[3] and _tool.intent().bkw_lanes == builtin[4] and _tool.intent().median_style == 0,
			"%s gives dev's button arguments: %d + %d, median %d" % [builtin[1], _tool.intent().fwd_lanes, _tool.intent().bkw_lanes, _tool.intent().median_style])
		_expect(_tool.intent().speed_kmh == 50 and _tool.intent().sidewalks and _tool.intent().zoning and _tool.intent().street_lights,
			"%s sends dev's attributes: %d %s %s %s" % [builtin[1], _tool.intent().speed_kmh, _tool.intent().sidewalks, _tool.intent().zoning, _tool.intent().street_lights])
		_expect(menu.roads.current() == "type:" + builtin[0], "%s is the picked type" % builtin[1])
		var drawn := await _draw(z)
		var reference := await _draw_reference(z + 25.0, builtin[3], builtin[4])
		_expect(drawn >= 0 and reference >= 0 and drawn != reference, "%s: both strokes commit" % builtin[1])
		_expect(_layout(drawn) == _layout(reference), "%s draws dev's edge: %s vs %s" % [builtin[1], _layout(drawn), _layout(reference)])
		_expect(String(_simulation.get_edge_cross_section(drawn).get("road_type", "")) == builtin[0], "%s reads back as its type" % builtin[1])
		if builtin[2]:
			walkway_edge = drawn
		z += 50.0

	# The Gravel Road's tile picks the Road tool and draws a gravel road of the 2-Lane Road's layout.
	menu.pick_in("roads", "type:" + GRAVEL)
	_expect(_input.current_tool == _input.Tool.ROAD and menu.roads.current() == "type:" + GRAVEL and _tool.intent().road_type_id == GRAVEL,
		"the Gravel Road's tile picks it")
	var gravel_drawn := await _draw(z)
	var drawn_section: Dictionary = _simulation.get_edge_cross_section(gravel_drawn)
	_expect(_layout(gravel_drawn) == [1, 1, 0, 0.0, 7.0] and bool(drawn_section.get("gravel", false)) and int(drawn_section.get("speed_kmh", 0)) == 40
		and not bool(drawn_section.get("street_lights", true)) and String(drawn_section.get("road_type", "")) == GRAVEL,
		"it draws a gravel road: %s" % drawn_section)
	z += 50.0
	menu.pick_in("roads", "type:" + COUNTRY)
	drawn_section = _simulation.get_edge_cross_section(await _draw(z - 25.0))
	_expect(int(drawn_section.get("speed_kmh", 0)) == 80 and not bool(drawn_section.get("street_lights", true))
		and String(drawn_section.get("road_type", "")) == COUNTRY, "the Country Road's tile draws a country road: %s" % drawn_section)

	# The custom type draws its lanes and median; an edit changes the next stroke only.
	menu.pick_in("roads", "type:" + avenue)
	_expect(_input.current_tool == _input.Tool.ROAD and menu.roads.current() == "type:" + avenue, "the custom type picks the Road tool")
	# Its hover card is the road card: name, speed sign, chips and cost (`ROAD-128` polish).
	var card: Control = menu.roads.item("type:" + avenue)["card"].call()
	_expect("Menu Test Avenue" in _labels(card, []) and card.find_children("*", "HFlowContainer", true, false).size() == 1,
		"the card names the type and lists its chips")
	card.free()
	var first := await _draw(z)
	_expect(_layout(first) == [2, 2, 2, 3.0, 17.0], "the custom type draws 2 + 2 with a 3 m grass median: %s" % [_layout(first)])
	_expect(String(_simulation.get_edge_cross_section(first).get("road_type", "")) == avenue, "the road reads back as the custom type")
	_expect(_simulation.update_road_type(avenue, "Menu Test Avenue", AVENUE_EDITED, 50, true, true, {}).is_empty(), "the custom type is edited")
	_ui.refresh_road_types()
	_expect(_tool.intent().road_type_id == avenue and _tool.intent().fwd_lanes == 1 and _tool.intent().median_style == 1, "the tool draws the edited type: %d + %d, median %d" % [_tool.intent().fwd_lanes, _tool.intent().bkw_lanes, _tool.intent().median_style])
	var second := await _draw(z + 50.0)
	_expect(_layout(second) == [1, 1, 1, 1.5, 8.5], "the second stroke has the new layout: %s" % [_layout(second)])
	_expect(_layout(first) == [2, 2, 2, 3.0, 17.0], "the first edge keeps its layout: %s" % [_layout(first)])
	_expect(String(_simulation.get_edge_cross_section(first).get("road_type", "")) == "", "the first edge is a layout no type has now")

	# A type without sidewalks or street lights at 80 km/h: the tool sends its attributes, the
	# edge reads them back (street lights cost nothing: the rural cost as before). It is the Country
	# Road's layout, and of equal types a road reads as the first.
	var rural := String(_simulation.create_road_type("Menu Test Rural", RURAL, 80, true, false, {}).get("id", ""))
	_expect(not rural.is_empty(), "the rural type is created")
	_ui.refresh_road_types()
	menu.pick_in("roads", "type:" + rural)
	_expect(_tool.intent().road_type_id == rural and _tool.intent().speed_kmh == 80 and not _tool.intent().sidewalks and _tool.intent().zoning and not _tool.intent().street_lights,
		"the tool draws the rural type's attributes: %d %s %s %s" % [_tool.intent().speed_kmh, _tool.intent().sidewalks, _tool.intent().zoning, _tool.intent().street_lights])
	_expect(RoadTypeText.tooltip(_type(rural)) == "1 + 1 lanes, 80 km/h, no sidewalks, no street lights, 8.5 m wide\nNo zoning: nothing is built along it\n19.2 / m, upkeep 0.128 / m / day",
		"its tooltip: %s" % RoadTypeText.tooltip(_type(rural)))
	var rural_edge := await _draw(z + 100.0)
	var rural_section: Dictionary = _simulation.get_edge_cross_section(rural_edge)
	_expect(not bool(rural_section.get("sidewalks", true)) and int(rural_section.get("speed_kmh", 0)) == 80 and bool(rural_section.get("zoning", false))
		and not bool(rural_section.get("street_lights", true))
		and _layout(rural_edge) == [1, 1, 0, 0.0, 7.0] and String(rural_section.get("road_type", "")) == COUNTRY,
		"the rural road has no sidewalks, no street lights and 80 km/h: %s" % rural_section)
	_expect(_simulation.delete_road_type(rural).is_empty(), "the rural type is deleted")
	_ui.refresh_road_types()
	menu.pick_in("roads", "type:" + avenue)

	# Road Properties: the 2-Lane Road becomes the divided type; Ctrl+Z restores it.
	_input._toggle_tool(_input.Tool.SELECT)
	var road: int = _simulation.get_hovered_edge(0.0, -150.0)
	_expect(_layout(road) == [1, 1, 0, 0.0, 7.0], "the 2-Lane Road is 1 + 1: %s" % [_layout(road)])
	var selection: Array[int] = [road]
	_input.select_tool.selected_edges = selection
	_ui.show_road_properties_multi(selection)
	var window = _ui.road_properties_panel
	# Opened low on a 1280 x 720 screen, unfolding the road types grows the window, and it moves up
	# to stay on screen.
	var unfold_screen := root.size
	root.size = Vector2i(1280, 720)
	var screen_height := 720
	window._cancel_type()
	await process_frame
	await process_frame
	window._window.position.y = screen_height - window._window.size.y - 20
	window._open_types()
	await process_frame
	await process_frame
	_expect(window._window.position.y + window._window.size.y <= screen_height,
		"the unfolded window stays on screen: bottom %d of %d" % [window._window.position.y + window._window.size.y, screen_height])
	root.size = unfold_screen
	_expect(window._name_label.text == "2-Lane Road" and window._choice.get("id", "") == "builtin:road_2l", "the window shows the road's type: %s" % window._name_label.text)
	_expect(_choose_type(window, avenue), "the list has the custom type")
	_expect(not window._apply_button.disabled, "the divided type can be applied: %s" % window._verdict)
	var generation: int = _simulation.get_network_render_generation()
	window._apply_button.pressed.emit()
	_expect(_layout(road) == [1, 1, 1, 1.5, 8.5], "Apply gives the road the divided type: %s" % [_layout(road)])
	_expect(await _await_generation(generation), "the type change publishes")
	# A focused tool window keeps the HUD keys (InputManager._ui_has_modal_popup): the player's
	# Ctrl+Z reaches the game once the window is closed or the map has focus. Road Properties
	# never takes the keyboard, so the Road Builder opened above must close first.
	_ui.road_builder.close()
	_ui.hide_road_properties()
	generation = _simulation.get_network_render_generation()
	_press_ctrl_z()
	_expect(await _await_generation(generation), "Ctrl+Z publishes")
	_expect(_layout(road) == [1, 1, 0, 0.0, 7.0], "Ctrl+Z restores the 2-Lane Road: %s" % [_layout(road)])
	# The Gravel Road (`ROAD-148`): the list offers it, Apply sets the surface, and a speed or
	# width edit, which names no surface or the road's own, keeps it. Two undos pave it again.
	_ui.show_road_properties_multi(selection)
	_expect(_choose_type(window, GRAVEL) and window._choice.get("id", "") == GRAVEL and not window._apply_button.disabled,
		"the list offers the Gravel Road: %s" % window._verdict)
	generation = _simulation.get_network_render_generation()
	window._apply_button.pressed.emit()
	_expect(await _await_generation(generation), "the gravel publishes")
	var gravel_section: Dictionary = _simulation.get_edge_cross_section(road)
	_expect(bool(gravel_section.get("gravel", false)) and String(gravel_section.get("road_type", "")) == GRAVEL,
		"the road is a Gravel Road: %s" % gravel_section)
	generation = _simulation.get_network_render_generation()
	_expect(int(_input.select_tool.set_selected_edge_speed(30).get("refused", -1)) == 0, "its speed changes")
	_expect(await _await_generation(generation), "the speed publishes")
	gravel_section = _simulation.get_edge_cross_section(road)
	_expect(bool(gravel_section.get("gravel", false)) and int(gravel_section.get("speed_kmh", 0)) == 30, "at 30 km/h it is still gravel: %s" % gravel_section)
	_ui.hide_road_properties()
	for undo in 2:
		generation = _simulation.get_network_render_generation()
		_press_ctrl_z()
		_expect(await _await_generation(generation), "undo %d of the gravel publishes" % undo)
	gravel_section = _simulation.get_edge_cross_section(road)
	_expect(not bool(gravel_section.get("gravel", true)) and String(gravel_section.get("road_type", "")) == "builtin:road_2l",
		"the undos restore the 2-Lane Road: %s" % gravel_section)
	# Walkway -> road is refused with its text.
	var walkway_selection: Array[int] = [walkway_edge]
	_input.select_tool.selected_edges = walkway_selection
	_ui.show_road_properties_multi(walkway_selection)
	_expect(window._name_label.text == "Walkway", "a walkway shows its type: %s" % window._name_label.text)
	_expect(_choose_type(window, "builtin:road_2l"), "the list has the 2-Lane Road")
	_expect(window._apply_button.disabled and _labels(window._window, []).has("A walkway cannot become a road: draw a road in its place"), "walkway -> road is refused: %s" % window._verdict)
	_ui.hide_road_properties()

	# The panel fits a 1280 x 720 screen with twelve custom types, one with a 40-character name.
	var many: Array[String] = []
	for n in 12:
		var name := "Overflow Test Road %02d" % n if n < 11 else "Overflow Test Road With 40 Chars In Name"
		var made: Dictionary = _simulation.create_road_type(name, AVENUE_EDITED, 50, true, true, {})
		_expect(made.has("id"), "overflow type %d is created: %s" % [n, made])
		many.append(String(made.get("id", "")))
	_ui.refresh_road_types()
	menu.pick_in("roads", "type:" + many.back())
	menu.show_all()
	var screen_size := root.size
	root.size = Vector2i(1280, 720)
	for frame in 4:
		await process_frame
	var viewport_rect := root.get_visible_rect()
	_expect(viewport_rect.size == Vector2(1280, 720), "the screen is 1280 x 720: %s" % viewport_rect)
	_expect(_listed("own").size() == 13, "every custom type is listed: %d" % _listed("own").size())
	_expect(menu.panel.visible and viewport_rect.encloses(menu.panel.get_global_rect()), "the panel fits the screen: %s" % menu.panel.get_global_rect())
	menu.panel.row("Your road types").pressed.emit()
	for frame in 4:
		await process_frame
	_expect(menu.panel.tile("type:" + many.back()).chosen and viewport_rect.encloses(menu.panel.get_global_rect()), "and with the long name in the player's own list")
	root.size = screen_size
	for id in many:
		_expect(_simulation.delete_road_type(id).is_empty(), "overflow type %s is deleted" % id)

	_expect(_simulation.delete_road_type(avenue).is_empty(), "the fixture type is deleted")
	_ui.refresh_road_types()
	_expect(not _listed("all").has(avenue), "a deleted type leaves the menu")
	_main.queue_free()
	await process_frame
	if _failures == 0:
		print("road_types_test: PASS")
	quit(_failures)
