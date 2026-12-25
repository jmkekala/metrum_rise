# SPDX-License-Identifier: GPL-3.0-or-later

## Road types in the game (`ROAD-101`), through Main.tscn and the player's controls: the Roads
## menu lists the built-in types in order and a custom type created through the API; each
## built-in pick picks its tool, marks its button and draws the same edge as dev's buttons
## (the same lanes and no median through `add_road_with_snap`); the custom type draws its lanes
## and median, read back from the graph; editing the type changes the next stroke only (the
## first edge keeps its layout); Road Properties changes a 1 + 1 road to the divided type and
## Ctrl+Z restores it, and refuses walkway -> road with its text; opened low, unfolding its road types
## keeps it on screen; the drawing panel has no lane
## or median rows; the Gravel Road's button beside the other built-ins shows its name, speed and
## cost, takes no number key and draws a gravel road; Road Properties offers it, sets it, keeps it over a speed edit and
## undoes it (`ROAD-148`); the row fits 1280 x 720 with thirteen custom types in its "Custom roads"
## drop-down. Attributes (`ROAD-101`): every built-in sends dev's (50 km/h, sidewalks, zoning,
## street lights); a type without sidewalks or street lights at 80 km/h draws an edge with
## neither and its speed, read back through `get_edge_cross_section`, and its tooltip and the
## picker give its speed and Rust's cost. Writes the road-type library, so it runs only in the isolated profile.
extends SceneTree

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

# `tile`'s tooltip while it shows its card, or null.
func _shown_tooltip(tile: Control) -> Node:
	for child in tile.get_children():
		if "_card" in child and is_instance_valid(child._card) and child._card.visible:
			return child
	return null

func _press_ctrl_z() -> void:
	var event := InputEventKey.new()
	event.keycode = KEY_Z
	event.ctrl_pressed = true
	event.pressed = true
	_input._unhandled_input(event)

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
	var menu = _ui.road_type_menu

	# The drawing panel keeps Tool mode, Snapping and Structure, and has no lane or median rows.
	var labels := _labels(_ui.road_options_menu, [])
	for kept in ["Tool mode", "Snapping", "Structure"]:
		_expect(labels.has(kept), "the drawing panel keeps %s: %s" % [kept, labels])
	for removed in ["Lanes forward", "Lanes backward", "Median", "Median width"]:
		_expect(not labels.has(removed), "the drawing panel has no %s row" % removed)

	# The menu lists the built-ins in order, then a custom type once the library has it.
	var builtin_ids: Array[String] = []
	for builtin in BUILTINS:
		builtin_ids.append(builtin[0])
	_expect(str(menu.listed_ids().slice(0, BUILTINS.size())) == str(builtin_ids), "the built-ins lead the row: %s" % [menu.listed_ids()])
	var rust_builtins: Array[String] = []
	for type: Dictionary in _simulation.get_road_types().get("types", []):
		if bool(type.get("builtin", false)):
			rust_builtins.append(String(type.get("id", "")))
	_expect(str(rust_builtins) == str(builtin_ids + [GRAVEL]), "Rust lists six built-ins: %s" % [rust_builtins])
	# The Gravel Road's button stands after the five in their row, alike in size; it has no digit,
	# so the tiles after it keep theirs.
	var gravel_button: Button = menu.button_for(GRAVEL)
	_expect(gravel_button != null and gravel_button.text == "Gravel Road" and menu.listed_ids().find(GRAVEL) == BUILTINS.size(),
		"the Gravel Road's button follows the built-ins: %s" % [menu.listed_ids()])
	_expect(not menu.number_tiles().has(gravel_button) and menu.number_tiles().find(menu.builder_tile()) == BUILTINS.size(),
		"the Gravel Road takes no number key")
	_expect(gravel_button.tooltip_text == "1 + 1 lanes, 40 km/h, no street lights, 11.0 m wide\n2.52 / m, upkeep 0.017 / m / day",
		"its tooltip: %s" % gravel_button.tooltip_text)
	var gravel_card_builder = gravel_button.get_meta(&"hud_tooltip_card", null)
	_expect(gravel_card_builder is Callable, "it carries the road type card")
	if gravel_card_builder is Callable:
		var gravel_card: Control = gravel_card_builder.call()
		var texts := _labels(gravel_card, [])
		_expect("Gravel Road" in texts and "2.52 / m" in texts and gravel_card.find_children("*", "Label", true, false).size() == texts.size(),
			"its card gives name and cost: %s" % [texts])
		gravel_card.free()
	for builtin in BUILTINS:
		var button: Button = menu.button_for(builtin[0])
		_expect(button != null and button.text == builtin[1], "the %s button: %s" % [builtin[1], button.text if button else "missing"])
	var created: Dictionary = _simulation.create_road_type("Menu Test Avenue", AVENUE, 50, true, true, {})
	var avenue := String(created.get("id", ""))
	_expect(not avenue.is_empty(), "the custom type is created: %s" % created)
	_expect(not menu.listed_ids().has(avenue), "the row lists the library as it was read")
	_ui.refresh_road_types()
	var popup: PopupMenu = menu.custom_menu.get_popup()
	_expect(menu.listed_ids().back() == avenue and menu.custom_ids == [avenue] and popup.get_item_text(0) == "Menu Test Avenue",
		"the Custom roads drop-down lists the custom type: %s" % [menu.listed_ids()])
	_expect(menu.custom_menu.get_index() == menu.get_child_count() - 1 and menu.button_for(avenue) == null, "the row ends with the drop-down")
	_expect(popup.get_item_text(popup.item_count - 1) == "Road builder..." and popup.is_item_separator(popup.item_count - 2),
		"the drop-down ends with a separator and Road builder...")
	var builder_requests := [0]
	menu.road_builder_requested.connect(func(): builder_requests[0] += 1)
	popup.id_pressed.emit(menu.BUILDER_ITEM)
	_expect(builder_requests[0] == 1, "Road builder... emits road_builder_requested")

	# Each built-in picks its tool, marks its button and draws dev's edge.
	var z := -200.0
	var walkway_edge := -1
	for builtin in BUILTINS:
		menu.button_for(builtin[0]).pressed.emit()
		var tool_kind = _input.Tool.WALKWAY if builtin[2] else _input.Tool.ROAD
		_expect(_input.current_tool == tool_kind, "%s picks its tool" % builtin[1])
		_expect(_tool.intent().road_type_id == builtin[0] and _tool.intent().fwd_lanes == builtin[3] and _tool.intent().bkw_lanes == builtin[4] and _tool.intent().median_style == 0,
			"%s gives dev's button arguments: %d + %d, median %d" % [builtin[1], _tool.intent().fwd_lanes, _tool.intent().bkw_lanes, _tool.intent().median_style])
		_expect(_tool.intent().speed_kmh == 50 and _tool.intent().sidewalks and _tool.intent().zoning and _tool.intent().street_lights,
			"%s sends dev's attributes: %d %s %s %s" % [builtin[1], _tool.intent().speed_kmh, _tool.intent().sidewalks, _tool.intent().zoning, _tool.intent().street_lights])
		for other in builtin_ids:
			_expect(menu.button_for(other).button_pressed == (other == builtin[0]), "%s is marked alone (%s)" % [builtin[1], other])
		_expect(not menu.custom_marked() and menu.custom_menu.text == "Custom roads", "%s leaves the drop-down unmarked" % builtin[1])
		var drawn := await _draw(z)
		var reference := await _draw_reference(z + 25.0, builtin[3], builtin[4])
		_expect(drawn >= 0 and reference >= 0 and drawn != reference, "%s: both strokes commit" % builtin[1])
		_expect(_layout(drawn) == _layout(reference), "%s draws dev's edge: %s vs %s" % [builtin[1], _layout(drawn), _layout(reference)])
		_expect(String(_simulation.get_edge_cross_section(drawn).get("road_type", "")) == builtin[0], "%s reads back as its type" % builtin[1])
		if builtin[2]:
			walkway_edge = drawn
		z += 50.0

	# The Gravel Road's button picks the Road tool and draws a gravel road of the 2-Lane Road's layout.
	# (The library refresh above rebuilt the row's buttons.)
	gravel_button = menu.button_for(GRAVEL)
	gravel_button.pressed.emit()
	_expect(_input.current_tool == _input.Tool.ROAD and gravel_button.button_pressed and _tool.intent().road_type_id == GRAVEL,
		"the Gravel Road's button picks it")
	for other in builtin_ids:
		_expect(not menu.button_for(other).button_pressed, "the Gravel Road unmarks %s" % other)
	var gravel_drawn := await _draw(z)
	var drawn_section: Dictionary = _simulation.get_edge_cross_section(gravel_drawn)
	_expect(_layout(gravel_drawn) == [1, 1, 0, 0.0, 7.0] and bool(drawn_section.get("gravel", false)) and int(drawn_section.get("speed_kmh", 0)) == 40
		and not bool(drawn_section.get("street_lights", true)) and String(drawn_section.get("road_type", "")) == GRAVEL,
		"it draws a gravel road: %s" % drawn_section)
	z += 50.0

	# The custom type draws its lanes and median; an edit changes the next stroke only.
	menu.pick(avenue)
	_expect(_input.current_tool == _input.Tool.ROAD and menu.custom_marked() and menu.custom_menu.text == "Menu Test Avenue" and popup.is_item_checked(0),
		"the custom type picks the Road tool and the drop-down shows it")
	for other in builtin_ids:
		_expect(not menu.button_for(other).button_pressed, "a custom type unmarks %s" % other)
	# Its hover card is the road card: name, speed sign, chips and cost (`ROAD-128` polish).
	var card_builder = menu.custom_menu.get_meta(&"hud_tooltip_card", null)
	_expect(card_builder is Callable, "the custom tile carries the road type card")
	if card_builder is Callable:
		var card: Control = card_builder.call()
		_expect("Menu Test Avenue" in _labels(card, []) and card.find_children("*", "HFlowContainer", true, false).size() == 1,
			"the card names the type and lists its chips")
		card.free()
	# R then 7 in one frame: the card flashed for the custom tile follows it once the freshly
	# opened row is laid out, above the tile rather than over the row.
	# The builder the drop-down's last entry opened above has the keyboard; close it as Esc would.
	_ui.road_builder.close()
	_input._toggle_tool(_input.Tool.SELECT)
	for _frame in 2:
		await process_frame
	_press(KEY_R)
	_press(KEY_7)
	for _frame in 3:
		await process_frame
	var tooltip := _shown_tooltip(menu.custom_menu)
	var tile_rect: Rect2 = menu.custom_menu.get_global_rect()
	_expect(tooltip != null and tooltip._anchor == tile_rect,
		"key 7 right after R places the card against the laid-out tile: %s, tile %s" % [tooltip._anchor if tooltip else null, tile_rect])
	_expect(_input.current_tool == _input.Tool.ROAD and menu.custom_menu.text == "Menu Test Avenue", "R then 7 picks the custom type")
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
	# edge reads them back (street lights cost nothing: the rural cost as before).
	var rural := String(_simulation.create_road_type("Menu Test Rural", RURAL, 80, true, false, {}).get("id", ""))
	_expect(not rural.is_empty(), "the rural type is created")
	_ui.refresh_road_types()
	menu.pick(rural)
	_expect(_tool.intent().road_type_id == rural and _tool.intent().speed_kmh == 80 and not _tool.intent().sidewalks and _tool.intent().zoning and not _tool.intent().street_lights,
		"the tool draws the rural type's attributes: %d %s %s %s" % [_tool.intent().speed_kmh, _tool.intent().sidewalks, _tool.intent().zoning, _tool.intent().street_lights])
	_expect(menu.custom_menu.tooltip_text == "1 + 1 lanes, 80 km/h, no sidewalks, no street lights, 8.5 m wide\nNo zoning: nothing is built along it\n19.2 / m, upkeep 0.128 / m / day",
		"its tooltip: %s" % menu.custom_menu.tooltip_text)
	var rural_edge := await _draw(z + 100.0)
	var rural_section: Dictionary = _simulation.get_edge_cross_section(rural_edge)
	_expect(not bool(rural_section.get("sidewalks", true)) and int(rural_section.get("speed_kmh", 0)) == 80 and bool(rural_section.get("zoning", false))
		and not bool(rural_section.get("street_lights", true))
		and _layout(rural_edge) == [1, 1, 0, 0.0, 7.0] and String(rural_section.get("road_type", "")) == rural,
		"the rural road has no sidewalks, no street lights and 80 km/h: %s" % rural_section)
	_expect(_simulation.delete_road_type(rural).is_empty(), "the rural type is deleted")
	_ui.refresh_road_types()
	menu.pick(avenue)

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
	window._show_change(false)
	await process_frame
	await process_frame
	window._window.position.y = screen_height - window._window.size.y - 20
	window._show_change(true)
	await process_frame
	await process_frame
	_expect(window._window.position.y + window._window.size.y <= screen_height,
		"the unfolded window stays on screen: bottom %d of %d" % [window._window.position.y + window._window.size.y, screen_height])
	root.size = unfold_screen
	var picker: OptionButton = window._type_picker
	_expect(picker.get_item_text(picker.selected) == "2-Lane Road (50 km/h, 15 / m)", "the window shows the road's type: %s" % picker.get_item_text(picker.selected))
	var avenue_index := -1
	for index in picker.item_count:
		if String(Dictionary(picker.get_item_metadata(index)).get("id", "")) == avenue:
			avenue_index = index
	_expect(avenue_index >= 0, "the picker lists the custom type")
	picker.select(avenue_index)
	picker.item_selected.emit(avenue_index)
	_expect(not window._apply_button.disabled, "the divided type can be applied: %s" % window._verdict_label.text)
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
	# The Gravel Road (`ROAD-148`): the picker offers it, Apply sets the surface, and a speed or
	# width edit, which names no surface or the road's own, keeps it. Two undos pave it again.
	_ui.show_road_properties_multi(selection)
	for index in picker.item_count:
		if String(Dictionary(picker.get_item_metadata(index)).get("id", "")) == GRAVEL:
			picker.select(index)
			picker.item_selected.emit(index)
	_expect(String(window._picked_type().get("id", "")) == GRAVEL and not window._apply_button.disabled,
		"the picker offers the Gravel Road: %s" % window._verdict_label.text)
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
	_expect(picker.get_item_text(picker.selected) == "Walkway (3.75 / m)" and not picker.disabled, "a walkway shows its type, the picker enabled: %s" % picker.get_item_text(picker.selected))
	for index in picker.item_count:
		if String(Dictionary(picker.get_item_metadata(index)).get("id", "")) == "builtin:road_2l":
			picker.select(index)
			picker.item_selected.emit(index)
	_expect(window._apply_button.disabled and window._verdict_label.text == "A walkway cannot become a road: draw a road in its place", "walkway -> road is refused: %s" % window._verdict_label.text)
	_ui.hide_road_properties()

	# The row fits a 1280 x 720 screen with twelve custom types, one with a 40-character name
	# marked: the drop-down keeps its width.
	var many: Array[String] = []
	for n in 12:
		var name := "Overflow Test Road %02d" % n if n < 11 else "Overflow Test Road With 40 Chars In Name"
		var made: Dictionary = _simulation.create_road_type(name, AVENUE_EDITED, 50, true, true, {})
		_expect(made.has("id"), "overflow type %d is created: %s" % [n, made])
		many.append(String(made.get("id", "")))
	_ui.refresh_road_types()
	menu.pick(many.back())
	var screen_size := root.size
	root.size = Vector2i(1280, 720)
	_ui.road_combined_hbox.visible = true
	_ui.get_meta("options_panel").visible = true
	_ui.get_meta("road_sep").visible = true
	for frame in 4:
		await process_frame
	var viewport_rect := root.get_visible_rect()
	var row_rect: Rect2 = _ui.road_combined_hbox.get_global_rect()
	_expect(viewport_rect.size == Vector2(1280, 720), "the screen is 1280 x 720: %s" % viewport_rect)
	for id: String in builtin_ids + [GRAVEL]:
		var tile: Rect2 = menu.button_for(id).get_global_rect()
		_expect(tile.size == menu.button_for("builtin:road_2l").size and tile.position.y == menu.button_for("builtin:road_2l").global_position.y
			and viewport_rect.encloses(tile), "the %s tile stands whole in the one row: %s" % [id, tile])
	print("road_types_test: the Roads row spans %.0f to %.0f of 1280 px" % [row_rect.position.x, row_rect.end.x])
	_expect(menu.custom_ids.size() == 13 and menu.custom_marked(), "the drop-down lists every custom type: %d" % menu.custom_ids.size())
	_expect(row_rect.position.x >= 0.0 and row_rect.end.x <= viewport_rect.size.x,
		"the Roads row fits 1280 px with 13 custom types: %s" % row_rect)
	_expect(menu.custom_menu.size.x <= menu.CUSTOM_BUTTON_WIDTH + 1.0, "a long name does not widen the drop-down: %.0f" % menu.custom_menu.size.x)
	root.size = screen_size
	for id in many:
		_expect(_simulation.delete_road_type(id).is_empty(), "overflow type %s is deleted" % id)

	_expect(_simulation.delete_road_type(avenue).is_empty(), "the fixture type is deleted")
	_ui.refresh_road_types()
	_expect(not menu.listed_ids().has(avenue), "a deleted type leaves the row")

	# The Road tool switched on with the palette closed (R) opens the drawing options with it;
	# Select, which draws nothing, hides them.
	while _ui.close_open_panel():
		pass
	_input._cancel_active_tool()
	await process_frame
	_input._toggle_tool(_input.Tool.ROAD)
	await process_frame
	_expect(_ui.road_combined_hbox.visible and _ui.get_meta("options_panel").visible,
		"the Road tool opens the palette with its drawing options")
	_input._toggle_tool(_input.Tool.SELECT)
	await process_frame
	_expect(_ui.road_combined_hbox.visible and not _ui.get_meta("options_panel").visible,
		"Select keeps the palette without the drawing options")
	_main.queue_free()
	await process_frame
	if _failures == 0:
		print("road_types_test: PASS")
	quit(_failures)
